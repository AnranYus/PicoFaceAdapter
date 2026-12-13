use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Instant;

use pico_driver_mgr::{
    DriverStatus, SteamVrDriverManager, DRIVER_DLL_REL_PATH, DRIVER_FOLDER_NAME,
};
use pico_engine::config::ProfileConfig;
use pico_engine::eye::ActiveGazeSource;
use pico_engine::pipeline::{ProcessedFrame, TrackingPipeline};
use pico_ipc::convert::{active_gaze_source_to_proto, eye_output_to_proto};
use pico_ipc::proto;
use pico_osc::service::{OscEvent, OscService, OscServiceConfig};
use pico_protocol::eye::RawEyeFrame;
use pico_protocol::udp_face::RawFaceFrame;
use tokio::sync::{broadcast, Mutex, RwLock};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::store::{AppSettings, ConfigStore};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownRefused {
    SteamVrActive,
}

pub struct RuntimeMetrics {
    pub started_at: Instant,
    pub pico_udp_active: bool,
    pub pico_udp_hz: f32,
    pub pico_udp_error: Option<String>,
    pub steamvr_connected: bool,
    pub native_eye_active: bool,
    pub native_eye_hz: f32,
    pub active_gaze_source: ActiveGazeSource,
    pub latest_face: Option<RawFaceFrame>,
    pub latest_eye: Option<RawEyeFrame>,
    pub last_processed: ProcessedFrame,
}

impl Default for RuntimeMetrics {
    fn default() -> Self {
        Self {
            started_at: Instant::now(),
            pico_udp_active: false,
            pico_udp_hz: 0.0,
            pico_udp_error: None,
            steamvr_connected: false,
            native_eye_active: false,
            native_eye_hz: 0.0,
            active_gaze_source: ActiveGazeSource::None,
            latest_face: None,
            latest_eye: None,
            last_processed: ProcessedFrame::default(),
        }
    }
}

pub struct DaemonState {
    pub tracking_enabled: AtomicBool,
    pub telemetry_subscribers: AtomicU32,
    pub store: RwLock<ConfigStore>,
    pub active_profile: RwLock<Arc<ProfileConfig>>,
    profile_update: Mutex<()>,
    pub pipeline: RwLock<TrackingPipeline>,
    pub metrics: RwLock<RuntimeMetrics>,
    pub osc: OscService,
    pub driver_mgr: SteamVrDriverManager,
    pub events_tx: broadcast::Sender<proto::ServerEvent>,
    pub cancel: CancellationToken,
}

impl DaemonState {
    pub fn new(
        store: ConfigStore,
        active_profile: ProfileConfig,
        osc: OscService,
        driver_mgr: SteamVrDriverManager,
        events_tx: broadcast::Sender<proto::ServerEvent>,
        cancel: CancellationToken,
    ) -> Self {
        Self {
            tracking_enabled: AtomicBool::new(true),
            telemetry_subscribers: AtomicU32::new(0),
            store: RwLock::new(store),
            active_profile: RwLock::new(Arc::new(active_profile)),
            profile_update: Mutex::new(()),
            pipeline: RwLock::new(TrackingPipeline::new()),
            metrics: RwLock::new(RuntimeMetrics::default()),
            osc,
            driver_mgr,
            events_tx,
            cancel,
        }
    }

    pub fn resolve_driver_manager() -> SteamVrDriverManager {
        let local_app_data = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let driver_dir = local_app_data
            .join("pico-face-adapter")
            .join("steamvr-driver")
            .join(DRIVER_FOLDER_NAME);

        SteamVrDriverManager::default_for_current_user(driver_dir.clone()).unwrap_or_else(|_| {
            SteamVrDriverManager::with_paths(
                local_app_data.join("openvr").join("openvrpaths.vrpath"),
                driver_dir,
            )
        })
    }

    pub fn stage_bundled_driver_dll(mgr: &SteamVrDriverManager) {
        let Some(candidate) = std::env::current_exe()
            .ok()
            .and_then(|exe| {
                exe.parent()
                    .map(|d| d.join("driver_pico_pipe_redirect.dll"))
            })
            .filter(|p| p.is_file())
        else {
            return;
        };
        if let Err(e) = mgr.ensure_manifest_assets() {
            warn!("Failed to write SteamVR driver manifest: {e}");
            return;
        }
        let dest = mgr.driver_dir().join(DRIVER_DLL_REL_PATH);
        if let Err(e) = std::fs::copy(&candidate, &dest) {
            warn!(dest = %dest.display(), "Failed to stage bundled driver DLL: {e}");
        }
    }

    pub async fn set_tracking_enabled(&self, enabled: bool) {
        self.tracking_enabled.store(enabled, Ordering::Release);
        let msg = if enabled {
            "Tracking resumed"
        } else {
            "Tracking paused"
        };
        self.emit_state_changed(proto::StateChangeKind::StateChangeTracking, msg)
            .await;
    }

    pub async fn request_shutdown(&self, force: bool) -> Result<(), ShutdownRefused> {
        if !force && self.metrics.read().await.steamvr_connected {
            return Err(ShutdownRefused::SteamVrActive);
        }
        warn!(force, "Shutdown requested");
        let c = self.cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(60)).await;
            c.cancel();
        });
        Ok(())
    }

    pub fn build_osc_config(settings: &AppSettings, profile: &ProfileConfig) -> OscServiceConfig {
        OscServiceConfig {
            auto_discover: settings.osc_auto_discover,
            manual_host: settings.osc_manual_host.clone(),
            manual_port: settings.osc_manual_port,
            send_rate_hz: settings.osc_send_rate_hz,
            emit_vrc_native_eye_osc: settings.emit_vrc_native_eye_osc,
            binary_bool_enabled: settings.osc_binary_bool_enabled,
            horizontal_fov_deg: profile.eye_tuning.horizontal_fov_deg,
            vertical_fov_deg: profile.eye_tuning.vertical_fov_deg,
        }
    }

    pub async fn run_pipeline_tick(&self, now_ns: i64) {
        if !self.tracking_enabled.load(Ordering::Acquire) {
            return;
        }

        let (face_snap, eye_snap) = {
            let m = self.metrics.read().await;
            (m.latest_face.clone(), m.latest_eye.clone())
        };

        let profile_arc = Arc::clone(&*self.active_profile.read().await);
        let (processed, cal_done) = {
            let mut pipe = self.pipeline.write().await;
            pipe.process(face_snap.as_ref(), eye_snap.as_ref(), &profile_arc, now_ns)
        };

        if let Some((yaw_rad, pitch_rad)) = cal_done {
            info!(yaw_rad, pitch_rad, "Gaze zero calibration completed");
            let updated = self
                .mutate_active_profile(true, |p| {
                    p.eye_tuning.zero_yaw_offset_rad = yaw_rad;
                    p.eye_tuning.zero_pitch_offset_rad = pitch_rad;
                })
                .await;
            if updated.is_ok() {
                self.emit_state_changed(
                    proto::StateChangeKind::StateChangeProfile,
                    "Gaze zero calibration saved",
                )
                .await;
            }
        }

        self.osc.send_frame(&processed).await;

        let push_telemetry = self.telemetry_subscribers.load(Ordering::Acquire) > 0;
        let (udp_hz, eye_hz, raw_bs_opt) = {
            let mut m = self.metrics.write().await;
            m.active_gaze_source = processed.eye.active_source;
            m.last_processed = processed.clone();
            if push_telemetry {
                (
                    m.pico_udp_hz,
                    m.native_eye_hz,
                    Some(
                        m.latest_face
                            .as_ref()
                            .map(|f| f.weights.to_vec())
                            .unwrap_or_default(),
                    ),
                )
            } else {
                (0.0, 0.0, None)
            }
        };

        if let Some(raw_bs) = raw_bs_opt {
            let frame = proto::TelemetryFrame {
                timestamp_ns: processed.timestamp_ns,
                eye: Some(eye_output_to_proto(&processed.eye)),
                raw_bs,
                raw_ue: processed.raw_ue.values.to_vec(),
                tuned_ue: processed.tuned_ue.values.to_vec(),
                pico_udp_hz: udp_hz,
                native_eye_hz: eye_hz,
                osc_tx_hz: self.osc.tx_hz(),
            };
            let _ = self.events_tx.send(proto::ServerEvent {
                payload: Some(proto::server_event::Payload::Telemetry(frame)),
            });
        }
    }

    pub async fn mutate_active_profile<F>(
        &self,
        persist: bool,
        mutate: F,
    ) -> anyhow::Result<ProfileConfig>
    where
        F: FnOnce(&mut ProfileConfig),
    {
        let _serialised = self.profile_update.lock().await;
        let (old_fov, mut next) = {
            let cur = self.active_profile.read().await;
            let fov = (
                cur.eye_tuning.horizontal_fov_deg,
                cur.eye_tuning.vertical_fov_deg,
            );
            (fov, (**cur).clone())
        };

        mutate(&mut next);
        next.prune_inherited_layers();

        let final_prof = if persist {
            self.store.write().await.save_profile(next)?
        } else {
            next
        };

        let new_fov = (
            final_prof.eye_tuning.horizontal_fov_deg,
            final_prof.eye_tuning.vertical_fov_deg,
        );
        *self.active_profile.write().await = Arc::new(final_prof.clone());

        if (new_fov.0 - old_fov.0).abs() > 1e-4 || (new_fov.1 - old_fov.1).abs() > 1e-4 {
            let settings = self.store.read().await.settings.clone();
            self.osc
                .update_config(Self::build_osc_config(&settings, &final_prof))
                .await;
        }
        Ok(final_prof)
    }

    pub async fn activate_profile(&self, profile: ProfileConfig) {
        let _serialised = self.profile_update.lock().await;
        let settings = self.store.read().await.settings.clone();
        let osc_cfg = Self::build_osc_config(&settings, &profile);
        *self.active_profile.write().await = Arc::new(profile);
        self.osc.update_config(osc_cfg).await;
    }

    pub async fn handle_osc_event(&self, ev: OscEvent) {
        match ev {
            OscEvent::AvatarChanged { avatar_id } => {
                let bound_prof = {
                    let mut st = self.store.write().await;
                    let _ = st.record_recent_avatar(&avatar_id);
                    st.bound_profile_for_avatar(&avatar_id)
                        .and_then(|pid| st.profiles.get(pid).cloned())
                };
                if let Some(prof) = bound_prof {
                    info!(avatar_id, profile = %prof.name, "Auto-switched profile for VRChat avatar");
                    self.activate_profile(prof).await;
                }
                self.emit_state_changed(
                    proto::StateChangeKind::StateChangeVrchatAvatar,
                    &format!("Avatar switched: {avatar_id}"),
                )
                .await;
            }
            OscEvent::VrChatDiscovered { host, osc_port } => {
                self.emit_state_changed(
                    proto::StateChangeKind::StateChangeVrchatAvatar,
                    &format!("Discovered VRChat OSC at {host}:{osc_port}"),
                )
                .await;
            }
            OscEvent::PlanUpdated { .. } => {
                self.emit_state_changed(
                    proto::StateChangeKind::StateChangeVrchatAvatar,
                    "Avatar OSC parameter plan updated",
                )
                .await;
            }
        }
    }

    pub async fn build_status(&self) -> proto::DaemonStatus {
        let m = {
            let m = self.metrics.read().await;
            MetricsSnapshot {
                uptime_secs: m.started_at.elapsed().as_secs(),
                pico_udp_active: m.pico_udp_active,
                pico_udp_hz: m.pico_udp_hz,
                pico_udp_error: m.pico_udp_error.clone().unwrap_or_default(),
                steamvr_connected: m.steamvr_connected,
                native_eye_active: m.native_eye_active,
                native_eye_hz: m.native_eye_hz,
                active_gaze_source: m.active_gaze_source,
                ipd_hardware_mm: m.last_processed.eye.ipd_hardware_mm,
                ipd_live_mm: m.last_processed.eye.ipd_live_mm,
            }
        };
        let prof = Arc::clone(&*self.active_profile.read().await);
        let osc = self.osc.diagnostics().await;
        let drv = self.driver_mgr.check().ok();

        let (float_cnt, bin_cnt) = osc.matched_params.iter().fold((0u32, 0u32), |(f, b), p| {
            if p.is_binary_bool() {
                (f, b + 1)
            } else {
                (f + 1, b)
            }
        });

        proto::DaemonStatus {
            version: env!("CARGO_PKG_VERSION").to_string(),
            tracking_enabled: self.tracking_enabled.load(Ordering::Acquire),
            uptime_secs: m.uptime_secs,
            pico_udp_active: m.pico_udp_active,
            pico_udp_hz: m.pico_udp_hz,
            pico_udp_error: m.pico_udp_error,
            steamvr_connected: m.steamvr_connected,
            native_eye_active: m.native_eye_active,
            native_eye_hz: m.native_eye_hz,
            active_gaze_source: active_gaze_source_to_proto(m.active_gaze_source) as i32,
            ipd_hardware_mm: m.ipd_hardware_mm,
            ipd_live_mm: m.ipd_live_mm,
            vrchat_connected: osc.vrchat_discovered,
            vrchat_osc_endpoint: format!("{}:{}", osc.vrchat_osc_host, osc.vrchat_osc_port),
            current_avatar_id: osc.current_avatar_id,
            current_avatar_name: osc.current_avatar_name,
            matched_float_params: float_cnt,
            matched_binary_params: bin_cnt,
            osc_tx_hz: osc.osc_tx_hz,
            driven_channel_ids: osc.driven_channel_ids,
            active_profile_id: prof.id.clone(),
            active_profile_name: prof.name.clone(),
            driver_status: drv.map(driver_status_to_proto),
        }
    }

    pub async fn emit_state_changed(&self, kind: proto::StateChangeKind, message: &str) {
        let status = self.build_status().await;
        let _ = self.events_tx.send(proto::ServerEvent {
            payload: Some(proto::server_event::Payload::StateChanged(
                proto::StateChangedEvent {
                    kind: kind as i32,
                    message: message.to_string(),
                    status: Some(status),
                },
            )),
        });
    }
}

struct MetricsSnapshot {
    uptime_secs: u64,
    pico_udp_active: bool,
    pico_udp_hz: f32,
    pico_udp_error: String,
    steamvr_connected: bool,
    native_eye_active: bool,
    native_eye_hz: f32,
    active_gaze_source: ActiveGazeSource,
    ipd_hardware_mm: f32,
    ipd_live_mm: f32,
}

pub fn driver_status_to_proto(st: DriverStatus) -> proto::DriverStatusInfo {
    proto::DriverStatusInfo {
        installed_in_openvr: st.installed_in_openvr,
        dll_present: st.dll_present,
        backup_exists: st.backup_exists,
        driver_dir: st.driver_dir.to_string_lossy().to_string(),
        openvrpaths_file: st.openvrpaths_file.to_string_lossy().to_string(),
        detail: st.detail,
    }
}
