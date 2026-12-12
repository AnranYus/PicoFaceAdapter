use std::time::Duration;

use pico_protocol::constants::UDP_FACE_BIND_ADDR;
use pico_protocol::rate::RateCounter;
use pico_protocol::udp_face::{parse_udp_face_packet, RawFaceFrame};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

const BIND_RETRY_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Debug, Clone)]
pub enum UdpSourceEvent {
    Frame { frame: Box<RawFaceFrame>, hz: f32 },
    Idle,
    BindFailed(String),
    BindRecovered,
}

pub async fn spawn_udp_face_source(
    tx: mpsc::UnboundedSender<UdpSourceEvent>,
    cancel: CancellationToken,
) {
    tokio::spawn(async move {
        let Some(socket) = bind_with_retry(&tx, &cancel).await else {
            return;
        };

        let mut buf = [0u8; 2048];
        let mut rate = RateCounter::default();
        let mut active = false;

        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                res = tokio::time::timeout(Duration::from_millis(600), socket.recv_from(&mut buf)) => {
                    match res {
                        Ok(Ok((n, _))) => {
                            if let Ok(frame) = parse_udp_face_packet(&buf[..n]) {
                                active = true;
                                let hz = rate.tick();
                                let _ = tx.send(UdpSourceEvent::Frame { frame: Box::new(frame), hz });
                            }
                        }
                        Ok(Err(e)) => {
                            warn!("UDP face recv error: {e}");
                        }
                        Err(_) => {
                            if active {
                                active = false;
                                rate.reset();
                                let _ = tx.send(UdpSourceEvent::Idle);
                            }
                        }
                    }
                }
            }
        }
    });
}

async fn bind_with_retry(
    tx: &mpsc::UnboundedSender<UdpSourceEvent>,
    cancel: &CancellationToken,
) -> Option<UdpSocket> {
    let mut reported = false;
    loop {
        match UdpSocket::bind(UDP_FACE_BIND_ADDR).await {
            Ok(s) => {
                info!(
                    addr = UDP_FACE_BIND_ADDR,
                    "Listening for PICO UDP face tracking"
                );
                if reported {
                    let _ = tx.send(UdpSourceEvent::BindRecovered);
                }
                return Some(s);
            }
            Err(e) => {
                if !reported {
                    warn!(
                        addr = UDP_FACE_BIND_ADDR,
                        "Failed to bind UDP face socket (is another face tracking app running?): {e}; retrying"
                    );
                    let _ = tx.send(UdpSourceEvent::BindFailed(e.to_string()));
                    reported = true;
                }
                tokio::select! {
                    _ = cancel.cancelled() => return None,
                    _ = tokio::time::sleep(BIND_RETRY_INTERVAL) => {}
                }
            }
        }
    }
}
