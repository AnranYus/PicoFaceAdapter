pub mod codec;
pub mod convert;
pub mod security;

pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/pico_adapter.ipc.rs"));
}

#[cfg(test)]
mod tests {
    use pico_engine::config::ProfileConfig;

    use crate::codec::{read_envelope, write_envelope};
    use crate::convert::{build_channel_catalog, profile_from_proto, profile_to_proto};
    use crate::proto;

    #[test]
    fn profile_proto_roundtrip() {
        let orig = ProfileConfig::default();
        let wire = profile_to_proto(&orig);
        let back = profile_from_proto(&wire);
        assert_eq!(orig, back);
    }

    #[test]
    fn empty_profile_id_is_preserved_for_the_store_to_assign() {
        let mut wire = profile_to_proto(&ProfileConfig::default());
        wire.id.clear();
        assert_eq!(profile_from_proto(&wire).id, "");
    }

    #[test]
    fn non_finite_wire_floats_are_replaced_at_the_boundary() {
        let mut wire = profile_to_proto(&ProfileConfig::default());
        let g = wire.global_tuning.as_mut().unwrap();
        g.clamp_min = f32::NAN;
        g.gain = f32::INFINITY;
        g.smoothing.as_mut().unwrap().beta = f32::NAN;
        let e = wire.eye_tuning.as_mut().unwrap();
        e.blink_freeze_enter = f32::NAN;
        e.horizontal_fov_deg = f32::NEG_INFINITY;

        let back = profile_from_proto(&wire);
        assert_eq!(back.global_tuning.clamp_min, -1.0);
        assert_eq!(back.global_tuning.gain, 1.0);
        assert!(back.global_tuning.smoothing.beta.is_finite());
        assert!(back.eye_tuning.blink_freeze_enter.is_finite());
        assert!(back.eye_tuning.horizontal_fov_deg.is_finite());
    }

    #[test]
    fn catalog_matches_engine_and_protocol_counts() {
        let cat = build_channel_catalog();
        assert_eq!(cat.unified_channels.len(), pico_engine::ue::UE_COUNT);
        assert_eq!(
            cat.pico_raw_channels.len(),
            pico_protocol::constants::PICO_CHANNEL_COUNT
        );
    }

    #[tokio::test]
    async fn length_prefixed_envelope_roundtrip() {
        let env = proto::IpcEnvelope {
            request_id: 42,
            body: Some(proto::ipc_envelope::Body::Request(proto::Request {
                payload: Some(proto::request::Payload::GetDaemonStatus(
                    proto::GetDaemonStatusReq {},
                )),
            })),
        };
        let mut buf = Vec::new();
        write_envelope(&mut buf, &env).await.unwrap();
        let mut cursor = std::io::Cursor::new(buf);
        let decoded = read_envelope(&mut cursor).await.unwrap().unwrap();
        assert_eq!(decoded.request_id, 42);
    }
}
