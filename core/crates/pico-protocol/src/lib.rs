pub mod channels;
pub mod constants;
pub mod eye;
pub mod pipe_frame;
pub mod rate;
pub mod udp_face;

pub mod ps_rpc {
    include!(concat!(env!("OUT_DIR"), "/ps_rpc.rs"));
}

#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    #[error("invalid UDP face packet length: {0}")]
    InvalidUdpLength(usize),
    #[error("invalid UDP face packet magic: 0x{0:04x}")]
    InvalidMagic(u16),
    #[error("unsupported UDP face packet version: {0}")]
    UnsupportedVersion(u8),
    #[error("invalid pipe frame payload length: {0}")]
    InvalidPipePayloadLength(usize),
    #[error("protobuf decode error: {0}")]
    Protobuf(#[from] prost::DecodeError),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channels::{PicoChannel, PICO_CHANNELS};
    use crate::constants::{
        EVENT_CHANGE_EYE_TRACKING_STATE, EVENT_EYE_TRACKING_DATA, EVENT_IPD_CHANGED,
        PICO_CHANNEL_COUNT,
    };
    use crate::eye::{extract_eye_frame, extract_hardware_ipd_mm};
    use crate::pipe_frame::{
        build_change_eye_tracking_frame, encode_notify_event, event_type_str, PipeFrameDecoder,
    };
    use crate::udp_face::{encode_udp_face_packet, parse_udp_face_packet, RawFaceFrame};
    use prost::Message;

    #[test]
    fn channel_table_integrity() {
        assert_eq!(PICO_CHANNELS.len(), PICO_CHANNEL_COUNT);
        for (i, spec) in PICO_CHANNELS.iter().enumerate() {
            assert_eq!(spec.index, i);
            assert_eq!(spec.is_viseme, i >= 52);
        }
        assert_eq!(PicoChannel::EyeBlinkL.index(), 28);
        assert_eq!(PicoChannel::EyeBlinkR.index(), 38);
        assert_eq!(PicoChannel::TongueOut.index(), 51);
        assert_eq!(PicoChannel::VisemePP.index(), 52);
        assert_eq!(PicoChannel::VisemeSil.index(), 71);
    }

    #[test]
    fn udp_face_roundtrip_and_validation() {
        let mut frame = RawFaceFrame {
            timestamp_ns: 123_456_789_000,
            sim_mode: 1,
            flags: constants::UDP_FACE_DEFAULT_FLAGS,
            weights: [0.0; PICO_CHANNEL_COUNT],
        };
        frame.set(PicoChannel::JawOpen, 0.72);
        frame.set(PicoChannel::EyeBlinkL, 0.95);
        frame.set(PicoChannel::TongueOut, 0.33);
        frame.set(PicoChannel::VisemePP, 0.5);

        let raw = encode_udp_face_packet(&frame);
        assert_eq!(raw.len(), 912);
        assert_eq!(&raw[0..2], &[0x00, 0x33]);

        let parsed = parse_udp_face_packet(&raw).expect("valid packet");
        assert_eq!(parsed.timestamp_ns, 123_456_789_000);
        assert!((parsed.get(PicoChannel::JawOpen) - 0.72).abs() < 1e-6);
        assert!((parsed.get(PicoChannel::EyeBlinkL) - 0.95).abs() < 1e-6);
        assert!((parsed.get(PicoChannel::VisemePP) - 0.5).abs() < 1e-6);

        let mut bad_magic = raw;
        bad_magic[0] = 0xFF;
        assert!(matches!(
            parse_udp_face_packet(&bad_magic),
            Err(ProtocolError::InvalidMagic(_))
        ));
    }

    #[test]
    fn change_eye_tracking_frame_matches_verified_40_bytes() {
        let wire = build_change_eye_tracking_frame(true);
        assert_eq!(wire.len(), 40);
        assert_eq!(&wire[0..5], &[0x00, 0x00, 0x00, 0x00, 0x23]);
        assert_eq!(&wire[5..7], &[0x27, 0xD3]);

        let mut dec = PipeFrameDecoder::new();
        dec.push(&wire[..3]);
        assert!(dec.next_frame().unwrap().is_none());
        dec.push(&wire[3..21]);
        assert!(dec.next_frame().unwrap().is_none());
        dec.push(&wire[21..]);
        let frame = dec.next_frame().unwrap().expect("complete frame");
        let ev = frame.decode_notify_event().unwrap().expect("notify event");
        assert_eq!(event_type_str(&ev), EVENT_CHANGE_EYE_TRACKING_STATE);
        let inner = ps_rpc::ChangeEyeTrackingStateEvent::decode(ev.contents.as_slice()).unwrap();
        assert!(inner.enable_flag);
    }

    #[test]
    fn eye_tracking_data_extract_and_ipd_units() {
        let ev = ps_rpc::EyeTrackingDataEvent {
            timestamp_ns: 999_000_000,
            et_khr_available: true,
            et_khr: Some(ps_rpc::EyeTrackingDataKhr {
                position: Some(ps_rpc::Vector {
                    x: 0.05,
                    y: 1.08,
                    z: 0.04,
                }),
                rotation: Some(ps_rpc::Quaternion {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    w: 1.0,
                }),
            }),
            et_pico_available: true,
            et_pico: Some(ps_rpc::EyeTrackingDataPico {
                left_eye_pose_status: 0x9a4,
                right_eye_pose_status: 0x9a4,
                combined_eye_pose_status: 0x603,
                left_eye_gaze_position: Some(ps_rpc::Vector {
                    x: -0.033,
                    y: 0.003,
                    z: 0.002,
                }),
                right_eye_gaze_position: Some(ps_rpc::Vector {
                    x: 0.036,
                    y: 0.004,
                    z: 0.007,
                }),
                left_eye_gaze_vector: Some(ps_rpc::Vector {
                    x: 0.011,
                    y: -0.052,
                    z: -0.999,
                }),
                right_eye_gaze_vector: Some(ps_rpc::Vector {
                    x: -0.011,
                    y: -0.045,
                    z: -0.999,
                }),
                combined_eye_gaze_vector: Some(ps_rpc::Vector {
                    x: 0.0,
                    y: -0.048,
                    z: -0.999,
                }),
                left_eye_openness: 1.0,
                right_eye_openness: 0.98,
                left_eye_pupil_dilation: 3.45,
                right_eye_pupil_dilation: 3.51,
                ..Default::default()
            }),
            gaze_data: None,
        };

        let bytes = ev.encode_to_vec();
        let wire = encode_notify_event(EVENT_EYE_TRACKING_DATA, &bytes);
        let mut dec = PipeFrameDecoder::new();
        dec.push(&wire);
        let frame = dec.next_frame().unwrap().unwrap();
        let decoded_ev = frame.decode_notify_event().unwrap().unwrap();
        assert_eq!(event_type_str(&decoded_ev), EVENT_EYE_TRACKING_DATA);

        let eye = extract_eye_frame(&decoded_ev.contents).unwrap();
        assert!(eye.has_pico && eye.has_khr);
        assert!((eye.left_pupil_mm - 3.45).abs() < 1e-5);
        let ipd = eye.live_ipd_mm().expect("valid IPD");
        assert!((ipd - 69.188).abs() < 0.2, "ipd={ipd}");
    }

    #[test]
    fn passive_ipd_event_extraction() {
        let mut payload = vec![0x0D];
        payload.extend_from_slice(&0.06919f32.to_le_bytes());
        let mm = extract_hardware_ipd_mm(EVENT_IPD_CHANGED, &payload).expect("parsed ipd");
        assert!((mm - 69.19).abs() < 0.01);
    }
}
