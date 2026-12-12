#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ipc_server;
mod pipe_proxy;
mod rpc;
mod state;
mod store;
mod tray;
mod udp_source;

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use pico_ipc::proto;
use pico_osc::service::{OscEvent, OscService};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;
use tracing::{info, Level};

use crate::pipe_proxy::{spawn_pipe_proxy, PipeProxyEvent};
use crate::state::DaemonState;
use crate::store::{ConfigStore, APP_DATA_DIR_NAME};
use crate::udp_source::{spawn_udp_face_source, UdpSourceEvent};

#[tokio::main]
async fn main() -> Result<()> {
    let no_tray = std::env::args().any(|a| a == "--no-tray" || a == "--headless");
    let allow_multiple = std::env::args().any(|a| a == "--allow-multiple");

    init_logging();

    let _single_instance = if allow_multiple {
        None
    } else {
        match SingleInstanceGuard::acquire() {
            Some(guard) => Some(guard),
            None => {
                info!("Another pico-daemon instance is already running; exiting cleanly");
                return Ok(());
            }
        }
    };

    info!(version = env!("CARGO_PKG_VERSION"), "Starting pico-daemon");

    let store = ConfigStore::load_default()?;
    let active_profile = store
        .profiles
        .get(&store.settings.default_profile_id)
        .or_else(|| store.profiles.get("default"))
        .cloned()
        .unwrap_or_default();
    let osc_cfg = DaemonState::build_osc_config(&store.settings, &active_profile);

    let cancel = CancellationToken::new();
    let (osc_ev_tx, mut osc_ev_rx) = mpsc::unbounded_channel::<OscEvent>();
    let osc = OscService::start(osc_cfg, osc_ev_tx, cancel.clone()).await?;
    let driver_mgr = DaemonState::resolve_driver_manager();
    DaemonState::stage_bundled_driver_dll(&driver_mgr);
    let (events_tx, _) = broadcast::channel::<proto::ServerEvent>(128);

    let state = Arc::new(DaemonState::new(
        store,
        active_profile,
        osc,
        driver_mgr,
        events_tx,
        cancel.clone(),
    ));

    ipc_server::spawn_ipc_server(state.clone());

    let (udp_tx, mut udp_rx) = mpsc::unbounded_channel::<UdpSourceEvent>();
    spawn_udp_face_source(udp_tx, cancel.clone()).await;

    let (pipe_tx, mut pipe_rx) = mpsc::unbounded_channel::<PipeProxyEvent>();
    spawn_pipe_proxy(pipe_tx, cancel.clone());

    if !no_tray {
        tray::spawn_tray_thread(state.clone());
    }

    let cancel_sig = cancel.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            info!("Received Ctrl+C; shutting down");
            cancel_sig.cancel();
        }
    });

    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,

            Some(ev) = udp_rx.recv() => {
                match ev {
                    UdpSourceEvent::Frame { frame, hz } => {
                        let ts = if frame.timestamp_ns > 0 { frame.timestamp_ns } else { now_ns() };
                        let became_active = {
                            let mut m = state.metrics.write().await;
                            let was = m.pico_udp_active;
                            m.pico_udp_active = true;
                            m.pico_udp_hz = hz;
                            m.latest_face = Some(*frame);
                            !was
                        };
                        if became_active {
                            state
                                .emit_state_changed(
                                    proto::StateChangeKind::StateChangePicoUdp,
                                    "PICO face tracking active",
                                )
                                .await;
                        }
                        state.run_pipeline_tick(ts).await;
                    }
                    UdpSourceEvent::Idle => {
                        {
                            let mut m = state.metrics.write().await;
                            m.pico_udp_active = false;
                            m.pico_udp_hz = 0.0;
                        }
                        state
                            .emit_state_changed(
                                proto::StateChangeKind::StateChangePicoUdp,
                                "PICO face tracking idle",
                            )
                            .await;
                    }
                    UdpSourceEvent::BindFailed(err) => {
                        let msg = format!(
                            "UDP 29765 unavailable ({err}); close the other face tracking app (e.g. VRCFaceTracking)"
                        );
                        state.metrics.write().await.pico_udp_error = Some(msg.clone());
                        state
                            .emit_state_changed(proto::StateChangeKind::StateChangePicoUdp, &msg)
                            .await;
                    }
                    UdpSourceEvent::BindRecovered => {
                        state.metrics.write().await.pico_udp_error = None;
                        state
                            .emit_state_changed(
                                proto::StateChangeKind::StateChangePicoUdp,
                                "UDP 29765 bound; waiting for PICO face tracking",
                            )
                            .await;
                    }
                }
            }

            Some(ev) = pipe_rx.recv() => {
                match ev {
                    PipeProxyEvent::SteamVrConnected(connected) => {
                        {
                            let mut m = state.metrics.write().await;
                            m.steamvr_connected = connected;
                            if !connected {
                                m.native_eye_active = false;
                                m.native_eye_hz = 0.0;
                                m.latest_eye = None;
                            }
                        }
                        let msg = if connected { "SteamVR connected" } else { "SteamVR disconnected" };
                        state
                            .emit_state_changed(proto::StateChangeKind::StateChangeSteamvr, msg)
                            .await;
                    }
                    PipeProxyEvent::EyeFrame { frame, hz } => {
                        let ts = if frame.timestamp_ns > 0 { frame.timestamp_ns } else { now_ns() };
                        let (should_tick, became_active) = {
                            let mut m = state.metrics.write().await;
                            let was = m.native_eye_active;
                            m.native_eye_active = frame.has_pico;
                            m.native_eye_hz = hz;
                            m.latest_eye = Some(frame);
                            (!m.pico_udp_active, !was && m.native_eye_active)
                        };
                        if became_active {
                            state
                                .emit_state_changed(
                                    proto::StateChangeKind::StateChangeSteamvr,
                                    "Native 3D eye tracking active",
                                )
                                .await;
                        }
                        if should_tick {
                            state.run_pipeline_tick(ts).await;
                        }
                    }
                    PipeProxyEvent::EyeIdle => {
                        let was_active = {
                            let mut m = state.metrics.write().await;
                            let was = m.native_eye_active;
                            m.native_eye_active = false;
                            m.native_eye_hz = 0.0;
                            m.latest_eye = None;
                            was
                        };
                        if was_active {
                            state
                                .emit_state_changed(
                                    proto::StateChangeKind::StateChangeSteamvr,
                                    "Native 3D eye tracking idle",
                                )
                                .await;
                        }
                    }
                    PipeProxyEvent::HardwareIpdMm(mm) => {
                        state.pipeline.write().await.eye_processor_mut().update_hardware_ipd_mm(mm);
                    }
                }
            }

            Some(ev) = osc_ev_rx.recv() => {
                state.handle_osc_event(ev).await;
            }
        }
    }

    info!("pico-daemon exited cleanly");
    Ok(())
}

fn now_ns() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0)
}

struct DualLogWriter {
    file: Option<Arc<Mutex<fs::File>>>,
}

impl Write for DualLogWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = std::io::stdout().write_all(buf);
        if let Some(f) = &self.file {
            if let Ok(mut guard) = f.lock() {
                let _ = guard.write_all(buf);
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let _ = std::io::stdout().flush();
        if let Some(f) = &self.file {
            if let Ok(mut guard) = f.lock() {
                let _ = guard.flush();
            }
        }
        Ok(())
    }
}

fn init_logging() {
    let log_file = open_daemon_log_file().map(|f| Arc::new(Mutex::new(f)));
    let make_writer = move || DualLogWriter {
        file: log_file.clone(),
    };
    tracing_subscriber::fmt()
        .with_max_level(Level::INFO)
        .with_target(false)
        .with_ansi(false)
        .with_writer(make_writer)
        .init();
}

fn open_daemon_log_file() -> Option<fs::File> {
    let base = std::env::var_os("APPDATA").map(PathBuf::from)?;
    let dir = base.join(APP_DATA_DIR_NAME).join("logs");
    fs::create_dir_all(&dir).ok()?;
    let path = dir.join("daemon.log");
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 2 * 1024 * 1024 {
            let old = dir.join("daemon.log.old");
            let _ = fs::remove_file(&old);
            let _ = fs::rename(&path, &old);
        }
    }
    OpenOptions::new().create(true).append(true).open(path).ok()
}

#[cfg(windows)]
struct SingleInstanceGuard(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl SingleInstanceGuard {
    fn acquire() -> Option<Self> {
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
        use windows_sys::Win32::System::Threading::CreateMutexW;

        let name: Vec<u16> = "Local\\PicoFaceAdapterDaemonSingleInstance\0"
            .encode_utf16()
            .collect();
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
            if handle.is_null() {
                return None;
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(handle);
                return None;
            }
            Some(Self(handle))
        }
    }
}

#[cfg(windows)]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}
