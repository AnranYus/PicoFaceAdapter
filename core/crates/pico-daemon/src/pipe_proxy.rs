#![cfg(windows)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pico_ipc::security::win::{create_named_pipe_server, PipeAccessScope};
use pico_protocol::constants::{
    EVENT_DEVICE_POSE, EVENT_EYE_TRACKING_DATA, EVENT_IPD_CHANGED, PICO_CONNECT_PIPE,
    PICO_PIPE_BUFFER_BYTES, PICO_PROXY_PIPE,
};
use pico_protocol::eye::{extract_eye_frame, extract_hardware_ipd_mm, RawEyeFrame};
use pico_protocol::pipe_frame::{
    build_change_eye_tracking_frame, event_type_str, PipeFrame, PipeFrameDecoder,
};
use pico_protocol::rate::RateCounter;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient, NamedPipeServer};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};
use windows_sys::Win32::Foundation::ERROR_PIPE_BUSY;

#[derive(Debug, Clone)]
pub enum PipeProxyEvent {
    SteamVrConnected(bool),
    EyeFrame { frame: RawEyeFrame, hz: f32 },
    EyeIdle,
    HardwareIpdMm(f32),
}

pub fn spawn_pipe_proxy(tx: mpsc::UnboundedSender<PipeProxyEvent>, cancel: CancellationToken) {
    tokio::spawn(async move {
        let mut first = true;
        loop {
            if cancel.is_cancelled() {
                break;
            }
            let server = match create_named_pipe_server(
                PICO_PROXY_PIPE,
                first,
                PICO_PIPE_BUFFER_BYTES,
                PICO_PIPE_BUFFER_BYTES,
                PipeAccessScope::InteractiveAndElevated,
            ) {
                Ok(s) => {
                    first = false;
                    s
                }
                Err(e) => {
                    warn!("Failed to create proxy pipe {PICO_PROXY_PIPE}: {e}");
                    tokio::select! {
                        _ = cancel.cancelled() => break,
                        _ = tokio::time::sleep(Duration::from_secs(2)) => continue,
                    }
                }
            };

            info!(
                pipe = PICO_PROXY_PIPE,
                "Waiting for SteamVR driver_pico.dll connection"
            );
            let connected = tokio::select! {
                _ = cancel.cancelled() => break,
                res = server.connect() => res,
            };

            if let Err(e) = connected {
                warn!("Proxy pipe accept error: {e}");
                continue;
            }

            info!("SteamVR connected to proxy pipe; bridging to {PICO_CONNECT_PIPE}");
            let _ = tx.send(PipeProxyEvent::SteamVrConnected(true));
            if let Err(e) = bridge_session(server, tx.clone(), cancel.clone()).await {
                warn!("Proxy session ended: {e}");
            } else {
                info!("Proxy session closed cleanly");
            }
            let _ = tx.send(PipeProxyEvent::EyeIdle);
            let _ = tx.send(PipeProxyEvent::SteamVrConnected(false));
        }
    });
}

async fn bridge_session(
    steamvr_pipe: NamedPipeServer,
    event_tx: mpsc::UnboundedSender<PipeProxyEvent>,
    cancel: CancellationToken,
) -> std::io::Result<()> {
    let pico_client = open_pico_pipe().await?;

    let (mut svr_rd, mut svr_wr) = tokio::io::split(steamvr_pipe);
    let (mut pico_rd, mut pico_wr) = tokio::io::split(pico_client);

    let (up_tx, mut up_rx) = mpsc::channel::<Vec<u8>>(256);

    let session_cancel = cancel.child_token();
    let pico_eye_upgraded = Arc::new(AtomicBool::new(false));
    let injection_started = Arc::new(AtomicBool::new(false));

    let c_up_wr = session_cancel.clone();
    let up_writer_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = c_up_wr.cancelled() => break,
                msg = up_rx.recv() => {
                    let Some(bytes) = msg else { break; };
                    if pico_wr.write_all(&bytes).await.is_err() {
                        break;
                    }
                }
            }
        }
        c_up_wr.cancel();
    });

    let c_svr_rd = session_cancel.clone();
    let up_tx_svr = up_tx.clone();
    let svr_reader_task = tokio::spawn(async move {
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            tokio::select! {
                _ = c_svr_rd.cancelled() => break,
                res = svr_rd.read(&mut buf) => {
                    match res {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if up_tx_svr.send(buf[..n].to_vec()).await.is_err() {
                                break;
                            }
                        }
                    }
                }
            }
        }
        c_svr_rd.cancel();
    });

    let c_pico_rd = session_cancel.clone();
    let up_tx_inj = up_tx.clone();
    let pico_eye_flag = pico_eye_upgraded.clone();
    let inj_flag = injection_started.clone();
    let ev_tx = event_tx.clone();
    let pico_reader_task = tokio::spawn(async move {
        let mut buf = vec![0u8; 128 * 1024];
        let mut out = Vec::with_capacity(128 * 1024);
        let mut filter = DownstreamFilter::default();
        let mut sniffed = Sniffed::default();
        let mut eye_rate = RateCounter::default();
        let mut eye_active = false;
        let mut last_eye_at = Instant::now();
        let mut idle_check = tokio::time::interval(Duration::from_millis(300));

        loop {
            tokio::select! {
                _ = c_pico_rd.cancelled() => break,
                _ = idle_check.tick() => {
                    if eye_active && last_eye_at.elapsed() >= Duration::from_millis(600) {
                        eye_active = false;
                        eye_rate.reset();
                        let _ = ev_tx.send(PipeProxyEvent::EyeIdle);
                        pico_eye_flag.store(false, Ordering::Release);
                        inj_flag.store(false, Ordering::Release);
                    }
                }
                res = pico_rd.read(&mut buf) => {
                    let n = match res {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    out.clear();
                    filter.process(&buf[..n], &mut out, &mut sniffed);

                    if std::mem::take(&mut sniffed.device_pose) && !inj_flag.swap(true, Ordering::AcqRel) {
                        spawn_eye_enable_injector(
                            up_tx_inj.clone(),
                            pico_eye_flag.clone(),
                            c_pico_rd.clone(),
                        );
                    }
                    for eye in sniffed.eye_frames.drain(..) {
                        if eye.has_pico {
                            pico_eye_flag.store(true, Ordering::Release);
                        }
                        eye_active = true;
                        last_eye_at = Instant::now();
                        let hz = eye_rate.tick();
                        let _ = ev_tx.send(PipeProxyEvent::EyeFrame { frame: eye, hz });
                    }
                    if let Some(mm) = sniffed.hardware_ipd_mm.take() {
                        debug!(ipd_mm = mm, "Sniffed hardware IpdChangedEvent");
                        let _ = ev_tx.send(PipeProxyEvent::HardwareIpdMm(mm));
                    }

                    if !out.is_empty() && svr_wr.write_all(&out).await.is_err() {
                        break;
                    }
                }
            }
        }
        c_pico_rd.cancel();
    });

    let _ = tokio::join!(up_writer_task, svr_reader_task, pico_reader_task);
    Ok(())
}

#[derive(Debug, Default)]
struct Sniffed {
    device_pose: bool,
    eye_frames: Vec<RawEyeFrame>,
    hardware_ipd_mm: Option<f32>,
}

#[derive(Debug, Default)]
struct DownstreamFilter {
    decoder: PipeFrameDecoder,
    passthrough: bool,
}

impl DownstreamFilter {
    fn process(&mut self, data: &[u8], out: &mut Vec<u8>, sniffed: &mut Sniffed) {
        if self.passthrough {
            out.extend_from_slice(data);
            return;
        }
        self.decoder.push(data);
        loop {
            match self.decoder.next_frame() {
                Ok(Some(frame)) => {
                    if !Self::inspect(&frame, sniffed) {
                        frame.append_wire_bytes(out);
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    warn!("Undecodable PICO pipe frame ({e}); forwarding the rest of this session unmodified");
                    self.passthrough = true;
                    out.extend_from_slice(&self.decoder.take_buffered());
                    break;
                }
            }
        }
    }

    fn inspect(frame: &PipeFrame, sniffed: &mut Sniffed) -> bool {
        let Ok(Some(ev)) = frame.decode_notify_event() else {
            return false;
        };
        match event_type_str(&ev) {
            EVENT_DEVICE_POSE => {
                sniffed.device_pose = true;
                false
            }
            EVENT_EYE_TRACKING_DATA => {
                if let Ok(eye) = extract_eye_frame(&ev.contents) {
                    sniffed.eye_frames.push(eye);
                }
                true
            }
            EVENT_IPD_CHANGED => {
                if let Some(mm) = extract_hardware_ipd_mm(EVENT_IPD_CHANGED, &ev.contents) {
                    sniffed.hardware_ipd_mm = Some(mm);
                }
                false
            }
            _ => false,
        }
    }
}

async fn open_pico_pipe() -> std::io::Result<NamedPipeClient> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match ClientOptions::new().open(PICO_CONNECT_PIPE) {
            Ok(client) => return Ok(client),
            Err(e)
                if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                    && Instant::now() < deadline => {}
            Err(e) => return Err(e),
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn spawn_eye_enable_injector(
    up_tx: mpsc::Sender<Vec<u8>>,
    upgraded: Arc<AtomicBool>,
    cancel: CancellationToken,
) {
    tokio::spawn(async move {
        let enable_wire = build_change_eye_tracking_frame(true);
        for attempt in 1..=5 {
            if cancel.is_cancelled() || upgraded.load(Ordering::Acquire) {
                break;
            }
            info!(
                attempt,
                len = enable_wire.len(),
                "Injecting ChangeEyeTrackingStateEvent(true)"
            );
            if up_tx.send(enable_wire.clone()).await.is_err() {
                break;
            }
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = tokio::time::sleep(Duration::from_millis(1200)) => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use pico_protocol::pipe_frame::encode_notify_event;

    use super::*;

    fn session_bytes() -> (Vec<u8>, Vec<u8>) {
        let pose = encode_notify_event(EVENT_DEVICE_POSE, &[]);
        let eye = encode_notify_event(EVENT_EYE_TRACKING_DATA, &[]);
        let other = encode_notify_event("SomeOtherEvent", &[1, 2, 3]);
        let input = [pose.clone(), eye, other.clone()].concat();
        let expected = [pose, other].concat();
        (input, expected)
    }

    #[test]
    fn strips_eye_frames_and_forwards_the_rest_unchanged() {
        let (input, expected) = session_bytes();
        let mut filter = DownstreamFilter::default();
        let mut sniffed = Sniffed::default();
        let mut out = Vec::new();
        for b in &input {
            filter.process(std::slice::from_ref(b), &mut out, &mut sniffed);
        }
        assert_eq!(out, expected);
        assert!(sniffed.device_pose);
        assert_eq!(sniffed.eye_frames.len(), 1);
    }

    #[test]
    fn undecodable_frame_degrades_to_transparent_passthrough() {
        let (good, _) = session_bytes();
        let bad_header = [0x00, 0, 0, 0, 0];
        let mut filter = DownstreamFilter::default();
        let mut sniffed = Sniffed::default();
        let mut out = Vec::new();

        filter.process(&good[..7], &mut out, &mut sniffed);
        filter.process(
            &[&good[7..], &bad_header[..]].concat(),
            &mut out,
            &mut sniffed,
        );
        filter.process(&good, &mut out, &mut sniffed);

        assert!(filter.passthrough);
        let (_, filtered_first) = session_bytes();
        let expected = [filtered_first, bad_header.to_vec(), good].concat();
        assert_eq!(out, expected);
    }
}
