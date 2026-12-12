#![cfg(windows)]

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pico_ipc::codec::{spawn_envelope_reader, write_envelope};
use pico_ipc::convert::ok_empty_response;
use pico_ipc::proto;
use pico_ipc::security::win::{create_named_pipe_server, PipeAccessScope};
use pico_protocol::constants::ADAPTER_CTL_PIPE;
use pico_protocol::rate::RateGate;
use tokio::net::windows::named_pipe::NamedPipeServer;
use tokio::sync::broadcast::error::RecvError;
use tracing::{debug, info, warn};

use crate::rpc;
use crate::state::DaemonState;

const CTL_PIPE_BUF: u32 = 256 * 1024;
const DEFAULT_TELEMETRY_HZ: u32 = 60;

pub fn spawn_ipc_server(state: Arc<DaemonState>) {
    let cancel = state.cancel.clone();
    tokio::spawn(async move {
        let mut first = true;
        loop {
            if cancel.is_cancelled() {
                break;
            }
            let server = match create_named_pipe_server(
                ADAPTER_CTL_PIPE,
                first,
                CTL_PIPE_BUF,
                CTL_PIPE_BUF,
                PipeAccessScope::CurrentUserOnly,
            ) {
                Ok(s) => {
                    first = false;
                    s
                }
                Err(e) => {
                    warn!("Failed to create control pipe {ADAPTER_CTL_PIPE}: {e}");
                    tokio::select! {
                        _ = cancel.cancelled() => break,
                        _ = tokio::time::sleep(Duration::from_secs(1)) => continue,
                    }
                }
            };

            let accepted = tokio::select! {
                _ = cancel.cancelled() => break,
                res = server.connect() => res,
            };

            if let Err(e) = accepted {
                warn!("Control pipe accept error: {e}");
                continue;
            }

            info!("GUI/IPC client connected");
            let st = state.clone();
            tokio::spawn(async move {
                handle_client(server, st).await;
                debug!("GUI/IPC client disconnected");
            });
        }
    });
}

async fn handle_client(pipe: NamedPipeServer, state: Arc<DaemonState>) {
    let (rd, mut wr) = tokio::io::split(pipe);
    let mut requests = spawn_envelope_reader(rd);
    let mut events_rx = state.events_tx.subscribe();
    let cancel = state.cancel.clone();

    let mut subscribed = false;
    let mut telemetry_gate = RateGate::from_hz(DEFAULT_TELEMETRY_HZ as f64);
    let mut include_raw_bs = true;
    let mut include_ue = true;

    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,

            req_res = requests.recv() => {
                let env = match req_res {
                    Some(Ok(env)) => env,
                    Some(Err(e)) => {
                        warn!("Dropping IPC client after a framing error: {e}");
                        break;
                    }
                    None => break,
                };
                let req_id = env.request_id;
                if let Some(proto::ipc_envelope::Body::Request(req)) = env.body {
                    let resp = if let Some(proto::request::Payload::SetTelemetrySubscription(ref sub)) = req.payload {
                        if sub.enabled && !subscribed {
                            subscribed = true;
                            state.telemetry_subscribers.fetch_add(1, Ordering::AcqRel);
                        } else if !sub.enabled && subscribed {
                            subscribed = false;
                            state.telemetry_subscribers.fetch_sub(1, Ordering::AcqRel);
                        }
                        let hz = if sub.target_hz == 0 { DEFAULT_TELEMETRY_HZ } else { sub.target_hz.clamp(5, 90) };
                        telemetry_gate.set_period(Duration::from_secs_f64(1.0 / hz as f64));
                        include_raw_bs = sub.include_raw_bs;
                        include_ue = sub.include_ue;
                        ok_empty_response()
                    } else {
                        rpc::dispatch_request(&state, req).await
                    };

                    let reply = proto::IpcEnvelope {
                        request_id: req_id,
                        body: Some(proto::ipc_envelope::Body::Response(resp)),
                    };
                    if write_envelope(&mut wr, &reply).await.is_err() {
                        break;
                    }
                }
            }

            ev_res = events_rx.recv() => {
                match ev_res {
                    Ok(mut ev) => {
                        if let Some(proto::server_event::Payload::Telemetry(ref mut tf)) = ev.payload {
                            if !subscribed || !telemetry_gate.ready(Instant::now()) {
                                continue;
                            }
                            if !include_raw_bs {
                                tf.raw_bs.clear();
                            }
                            if !include_ue {
                                tf.raw_ue.clear();
                                tf.tuned_ue.clear();
                            }
                        }
                        let msg = proto::IpcEnvelope {
                            request_id: 0,
                            body: Some(proto::ipc_envelope::Body::Event(ev)),
                        };
                        if write_envelope(&mut wr, &msg).await.is_err() {
                            break;
                        }
                    }
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => break,
                }
            }
        }
    }

    if subscribed {
        state.telemetry_subscribers.fetch_sub(1, Ordering::AcqRel);
    }
}
