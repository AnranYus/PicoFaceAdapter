use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pico_engine::pipeline::ProcessedFrame;
use pico_engine::ue::UnifiedExpression as U;
use pico_protocol::rate::{RateCounter, RateGate};
use rosc::{OscBundle, OscMessage, OscPacket, OscTime, OscType};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, RwLock};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::avatar_configs::{lookup_avatar_name, vrchat_osc_dir};
use crate::avatar_plan::{AvatarOscPlan, DiffOscEncoder, PlannedParam};
use crate::oscquery::{
    discover_local_vrchat_oscquery, fetch_avatar_snapshot, spawn_mdns_discovery,
    spawn_oscquery_http_server, DiscoveredVrChat, OscQueryError,
};

const MAX_MSGS_PER_BUNDLE: usize = 24;

const FULL_RESYNC_INTERVAL: Duration = Duration::from_secs(5);

const NATIVE_EYE_CHANNELS: [U; 6] = [
    U::EyeLeftX,
    U::EyeLeftY,
    U::EyeRightX,
    U::EyeRightY,
    U::EyeClosedLeft,
    U::EyeClosedRight,
];

async fn lookup_name(avatar_id: &str) -> String {
    let id = avatar_id.to_string();
    tokio::task::spawn_blocking(move || {
        vrchat_osc_dir()
            .and_then(|dir| lookup_avatar_name(&dir, &id))
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default()
}

#[derive(Debug, Clone)]
pub struct OscServiceConfig {
    pub auto_discover: bool,
    pub manual_host: String,
    pub manual_port: u16,
    pub send_rate_hz: u32,
    pub emit_vrc_native_eye_osc: bool,
    pub binary_bool_enabled: bool,
    pub horizontal_fov_deg: f32,
    pub vertical_fov_deg: f32,
}

impl Default for OscServiceConfig {
    fn default() -> Self {
        Self {
            auto_discover: true,
            manual_host: "127.0.0.1".to_string(),
            manual_port: 9000,
            send_rate_hz: 60,
            emit_vrc_native_eye_osc: false,
            binary_bool_enabled: true,
            horizontal_fov_deg: 35.0,
            vertical_fov_deg: 28.0,
        }
    }
}

fn send_period(rate_hz: u32) -> Duration {
    Duration::from_secs_f64(1.0 / rate_hz.clamp(10, 120) as f64)
}

#[derive(Debug, Clone)]
pub enum OscEvent {
    VrChatDiscovered { host: String, osc_port: u16 },
    AvatarChanged { avatar_id: String },
    PlanUpdated { float_count: u32, binary_count: u32 },
}

#[derive(Debug, Clone, Default)]
pub struct OscDiagnosticsSnapshot {
    pub oscquery_running: bool,
    pub local_osc_port: u16,
    pub local_oscquery_port: u16,
    pub vrchat_discovered: bool,
    pub vrchat_osc_host: String,
    pub vrchat_osc_port: u16,
    pub current_avatar_id: String,
    pub current_avatar_name: String,
    pub bundles_sent_total: u64,
    pub messages_sent_total: u64,
    pub osc_tx_hz: f32,
    pub matched_params: Vec<PlannedParam>,
    pub driven_channel_ids: Vec<u32>,
}

struct SharedOscState {
    config: OscServiceConfig,
    target_host: String,
    target_port: u16,
    vrchat_oscquery: Option<(String, u16)>,
    plan: AvatarOscPlan,
    last_param_leaf_count: usize,
    pending_plan_refresh: bool,
    encoder: DiffOscEncoder,
    force_full_next: bool,
    diagnostics: OscDiagnosticsSnapshot,
    send_gate: RateGate,
    next_full_sync: Instant,
    tx_rate: RateCounter,
}

#[derive(Clone)]
pub struct OscService {
    socket: Arc<UdpSocket>,
    state: Arc<RwLock<SharedOscState>>,
    tx_hz_bits: Arc<AtomicU32>,
    event_tx: mpsc::UnboundedSender<OscEvent>,
}

impl OscService {
    pub async fn start(
        config: OscServiceConfig,
        event_tx: mpsc::UnboundedSender<OscEvent>,
        cancel: CancellationToken,
    ) -> std::io::Result<Self> {
        let socket = Arc::new(UdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).await?);
        let local_osc_port = socket.local_addr()?.port();

        let (oscquery_running, local_http_port) =
            match spawn_oscquery_http_server(local_osc_port, cancel.clone()).await {
                Ok(p) => (true, p),
                Err(e) => {
                    warn!("Failed to start OSCQuery HTTP server: {e}");
                    (false, 0)
                }
            };

        let init_host = config.manual_host.clone();
        let init_port = config.manual_port;
        let fallback_plan = AvatarOscPlan::default_v2_float_fallback();

        let diagnostics = OscDiagnosticsSnapshot {
            oscquery_running,
            local_osc_port,
            local_oscquery_port: local_http_port,
            vrchat_discovered: false,
            vrchat_osc_host: init_host.clone(),
            vrchat_osc_port: init_port,
            matched_params: fallback_plan.params.clone(),
            driven_channel_ids: fallback_plan.driven_channel_ids(),
            ..Default::default()
        };

        let state = Arc::new(RwLock::new(SharedOscState {
            config: config.clone(),
            target_host: init_host,
            target_port: init_port,
            vrchat_oscquery: None,
            plan: fallback_plan,
            last_param_leaf_count: 0,
            pending_plan_refresh: true,
            encoder: DiffOscEncoder::new(0.002),
            force_full_next: true,
            diagnostics,
            send_gate: RateGate::new(send_period(config.send_rate_hz)),
            next_full_sync: Instant::now(),
            tx_rate: RateCounter::default(),
        }));

        let service = Self {
            socket: socket.clone(),
            state: state.clone(),
            tx_hz_bits: Arc::new(AtomicU32::new(0)),
            event_tx: event_tx.clone(),
        };

        if oscquery_running {
            let (disc_tx, mut disc_rx) = mpsc::unbounded_channel::<DiscoveredVrChat>();
            if let Err(e) =
                spawn_mdns_discovery(local_osc_port, local_http_port, disc_tx, cancel.clone())
            {
                warn!("mDNS discovery unavailable: {e}");
            } else {
                let svc_disc = service.clone();
                let cancel_disc = cancel.clone();
                tokio::spawn(async move {
                    loop {
                        tokio::select! {
                            _ = cancel_disc.cancelled() => break,
                            Some(info) = disc_rx.recv() => {
                                svc_disc.on_vrchat_discovered(info).await;
                            }
                        }
                    }
                });
            }
        }

        let svc_poll = service.clone();
        let cancel_poll = cancel.clone();
        tokio::spawn(async move {
            let mut delay = Duration::from_millis(400);
            loop {
                tokio::select! {
                    _ = cancel_poll.cancelled() => break,
                    _ = tokio::time::sleep(delay) => {}
                }
                delay = Duration::from_secs(2);

                let current_oq = svc_poll.state.read().await.vrchat_oscquery.clone();
                if let Some((host, port)) = current_oq {
                    svc_poll.sync_avatar_from_oscquery(&host, port, false).await;
                } else if let Ok(Some(found)) =
                    tokio::task::spawn_blocking(discover_local_vrchat_oscquery).await
                {
                    svc_poll.on_vrchat_discovered(found).await;
                }
            }
        });

        let svc_rx = service.clone();
        let cancel_rx = cancel.clone();
        tokio::spawn(async move {
            let mut buf = [0u8; 4096];
            loop {
                tokio::select! {
                    _ = cancel_rx.cancelled() => break,
                    res = socket.recv_from(&mut buf) => {
                        let Ok((n, _)) = res else { continue; };
                        if let Ok((_, pkt)) = rosc::decoder::decode_udp(&buf[..n]) {
                            svc_rx.handle_incoming_packet(pkt).await;
                        }
                    }
                }
            }
        });

        Ok(service)
    }

    pub async fn update_config(&self, cfg: OscServiceConfig) {
        let mut st = self.state.write().await;
        let binary_changed = st.config.binary_bool_enabled != cfg.binary_bool_enabled;
        st.config = cfg.clone();
        if !cfg.auto_discover || !st.diagnostics.vrchat_discovered {
            st.target_host = cfg.manual_host;
            st.target_port = cfg.manual_port;
            st.diagnostics.vrchat_osc_host = st.target_host.clone();
            st.diagnostics.vrchat_osc_port = st.target_port;
        }
        let oq = st.vrchat_oscquery.clone();
        drop(st);

        if binary_changed {
            if let Some((h, p)) = oq {
                self.sync_avatar_from_oscquery(&h, p, true).await;
            }
        }
    }

    #[inline]
    pub fn tx_hz(&self) -> f32 {
        f32::from_bits(self.tx_hz_bits.load(Ordering::Relaxed))
    }

    pub async fn diagnostics(&self) -> OscDiagnosticsSnapshot {
        let st = self.state.read().await;
        let mut d = st.diagnostics.clone();
        if st.config.emit_vrc_native_eye_osc {
            d.driven_channel_ids
                .extend(NATIVE_EYE_CHANNELS.iter().map(|u| u.id() as u32));
            d.driven_channel_ids.sort_unstable();
            d.driven_channel_ids.dedup();
        }
        d
    }

    pub async fn send_frame(&self, frame: &ProcessedFrame) {
        let mut st = self.state.write().await;
        let period = send_period(st.config.send_rate_hz);
        st.send_gate.set_period(period);
        let now = Instant::now();
        if !st.send_gate.ready(now) {
            return;
        }

        let force = st.force_full_next || now >= st.next_full_sync;
        st.force_full_next = false;
        if force {
            st.next_full_sync = now + FULL_RESYNC_INTERVAL;
        }

        let mut msgs: Vec<OscMessage> = Vec::with_capacity(64);
        {
            let SharedOscState {
                ref plan,
                ref mut encoder,
                ref config,
                ..
            } = *st;
            encoder.encode_frame(plan, &frame.tuned_ue, force, &mut msgs);
            if config.emit_vrc_native_eye_osc {
                let t = &frame.tuned_ue;
                let avg_closed = 0.5 * (t.get(U::EyeClosedLeft) + t.get(U::EyeClosedRight));
                encoder.encode_vrc_native_eye(
                    t.get(U::EyeLeftX),
                    t.get(U::EyeLeftY),
                    t.get(U::EyeRightX),
                    t.get(U::EyeRightY),
                    avg_closed,
                    config.horizontal_fov_deg,
                    config.vertical_fov_deg,
                    &mut msgs,
                );
            }
        }

        if msgs.is_empty() {
            let hz = st.tx_rate.decay();
            st.diagnostics.osc_tx_hz = hz;
            self.tx_hz_bits.store(hz.to_bits(), Ordering::Relaxed);
            return;
        }

        let target = format!("{}:{}", st.target_host, st.target_port);
        let msg_count = msgs.len() as u64;
        let bundle_count = msgs.len().div_ceil(MAX_MSGS_PER_BUNDLE) as u64;

        st.diagnostics.bundles_sent_total += bundle_count;
        st.diagnostics.messages_sent_total += msg_count;
        let hz = st.tx_rate.tick();
        st.diagnostics.osc_tx_hz = hz;
        self.tx_hz_bits.store(hz.to_bits(), Ordering::Relaxed);
        drop(st);

        let mut iter = msgs.into_iter();
        loop {
            let chunk: Vec<OscPacket> = iter
                .by_ref()
                .take(MAX_MSGS_PER_BUNDLE)
                .map(OscPacket::Message)
                .collect();
            if chunk.is_empty() {
                break;
            }
            let bundle = OscPacket::Bundle(OscBundle {
                timetag: OscTime {
                    seconds: 0,
                    fractional: 1,
                },
                content: chunk,
            });
            if let Ok(bytes) = rosc::encoder::encode(&bundle) {
                let _ = self.socket.send_to(&bytes, &target).await;
            }
        }
    }

    async fn on_vrchat_discovered(&self, info: DiscoveredVrChat) {
        {
            let mut st = self.state.write().await;
            st.vrchat_oscquery = Some((info.oscquery_host.clone(), info.oscquery_port));
            st.diagnostics.vrchat_discovered = true;
            st.pending_plan_refresh = true;
            if st.config.auto_discover {
                st.target_host = info.osc_host.clone();
                st.target_port = info.osc_port;
                st.diagnostics.vrchat_osc_host = info.osc_host.clone();
                st.diagnostics.vrchat_osc_port = info.osc_port;
            }
        }
        let _ = self.event_tx.send(OscEvent::VrChatDiscovered {
            host: info.osc_host,
            osc_port: info.osc_port,
        });
        self.sync_avatar_from_oscquery(&info.oscquery_host, info.oscquery_port, true)
            .await;
    }

    async fn handle_avatar_switched(&self, avatar_id: String, wait_before_query: bool) {
        info!(%avatar_id, "VRChat switched avatar");
        let name = lookup_name(&avatar_id).await;
        let oq = {
            let mut st = self.state.write().await;
            st.diagnostics.current_avatar_id = avatar_id.clone();
            st.diagnostics.current_avatar_name = name;
            st.pending_plan_refresh = true;
            st.encoder.reset();
            st.force_full_next = true;
            st.vrchat_oscquery.clone()
        };
        let _ = self.event_tx.send(OscEvent::AvatarChanged { avatar_id });
        if let Some((host, port)) = oq {
            let svc = self.clone();
            tokio::spawn(async move {
                if wait_before_query {
                    tokio::time::sleep(Duration::from_millis(400)).await;
                }
                svc.sync_avatar_from_oscquery(&host, port, true).await;
            });
        }
    }

    async fn handle_incoming_packet(&self, pkt: OscPacket) {
        match pkt {
            OscPacket::Message(m) => {
                if m.addr == "/avatar/change" {
                    if let Some(OscType::String(avatar_id)) = m.args.first() {
                        self.handle_avatar_switched(avatar_id.clone(), true).await;
                    }
                }
            }
            OscPacket::Bundle(b) => {
                for p in b.content {
                    Box::pin(self.handle_incoming_packet(p)).await;
                }
            }
        }
    }

    async fn sync_avatar_from_oscquery(&self, host: &str, port: u16, force_rebuild: bool) {
        match fetch_avatar_snapshot(host, port).await {
            Ok(snap) => {
                let (allow_binary, prev_avatar, prev_leaves, prev_pending, prev_empty) = {
                    let st = self.state.read().await;
                    (
                        st.config.binary_bool_enabled,
                        st.diagnostics.current_avatar_id.clone(),
                        st.last_param_leaf_count,
                        st.pending_plan_refresh,
                        st.plan.params.is_empty(),
                    )
                };

                let avatar_changed = match &snap.avatar_id {
                    Some(id) if !id.is_empty() && id != &prev_avatar => Some(id.clone()),
                    _ => None,
                };

                let Some(params_node) = snap.parameters_node else {
                    self.state.write().await.pending_plan_refresh = true;
                    return;
                };

                let (plan, leaf_count) =
                    AvatarOscPlan::from_oscquery_json_with_leaf_count(&params_node, allow_binary);

                if leaf_count == 0 {
                    self.state.write().await.pending_plan_refresh = true;
                    return;
                }

                let needs_update = force_rebuild
                    || prev_pending
                    || prev_empty
                    || avatar_changed.is_some()
                    || leaf_count != prev_leaves;

                if let Some(new_id) = avatar_changed {
                    info!(avatar_id = %new_id, "Detected VRChat avatar via OSCQuery snapshot");
                    let name = lookup_name(&new_id).await;
                    {
                        let mut st = self.state.write().await;
                        st.diagnostics.current_avatar_id = new_id.clone();
                        st.diagnostics.current_avatar_name = name;
                    }
                    let _ = self
                        .event_tx
                        .send(OscEvent::AvatarChanged { avatar_id: new_id });
                }

                if needs_update {
                    let (floats, binaries) = plan.counts();
                    info!(
                        floats,
                        binaries, leaf_count, "Updated VRChat avatar OSC parameter plan"
                    );
                    let unnamed = {
                        let st = self.state.read().await;
                        let d = &st.diagnostics;
                        (!d.current_avatar_id.is_empty() && d.current_avatar_name.is_empty())
                            .then(|| d.current_avatar_id.clone())
                    };
                    let found_name = match unnamed {
                        Some(id) => Some((lookup_name(&id).await, id)),
                        None => None,
                    };
                    let driven = plan.driven_channel_ids();
                    {
                        let mut st = self.state.write().await;
                        if let Some((name, id)) = found_name {
                            if st.diagnostics.current_avatar_id == id {
                                st.diagnostics.current_avatar_name = name;
                            }
                        }
                        st.diagnostics.driven_channel_ids = driven;
                        st.diagnostics.matched_params = plan.params.clone();
                        st.plan = plan;
                        st.last_param_leaf_count = leaf_count;
                        st.pending_plan_refresh = false;
                        st.encoder.reset();
                        st.force_full_next = true;
                    }
                    let _ = self.event_tx.send(OscEvent::PlanUpdated {
                        float_count: floats,
                        binary_count: binaries,
                    });
                }
            }
            Err(OscQueryError::ConnectionFailed(e)) => {
                warn!("VRChat OSCQuery connection lost ({e}); will re-discover");
                let mut st = self.state.write().await;
                st.vrchat_oscquery = None;
                st.diagnostics.vrchat_discovered = false;
                st.pending_plan_refresh = true;
            }
            Err(OscQueryError::HttpStatus(404)) => {
                self.state.write().await.pending_plan_refresh = true;
            }
            Err(e) => {
                warn!("Transient OSCQuery /avatar error ({e}); will retry");
                self.state.write().await.pending_plan_refresh = true;
            }
        }
    }
}
