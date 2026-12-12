use crate::channels::PicoChannel;
use crate::constants::{
    PICO_CHANNEL_COUNT, UDP_FACE_DEFAULT_FLAGS, UDP_FACE_HEADER_LEN, UDP_FACE_LEGACY_LEN,
    UDP_FACE_MAGIC, UDP_FACE_PACKET_LEN, UDP_FACE_VERSION,
};
use crate::ProtocolError;

#[derive(Debug, Clone)]
pub struct RawFaceFrame {
    pub timestamp_ns: i64,
    pub sim_mode: u8,
    pub flags: u32,
    pub weights: [f32; PICO_CHANNEL_COUNT],
}

impl Default for RawFaceFrame {
    fn default() -> Self {
        Self {
            timestamp_ns: 0,
            sim_mode: 1,
            flags: UDP_FACE_DEFAULT_FLAGS,
            weights: [0.0; PICO_CHANNEL_COUNT],
        }
    }
}

impl RawFaceFrame {
    #[inline]
    pub fn get(&self, ch: PicoChannel) -> f32 {
        let v = self.weights[ch.index()];
        if v.is_finite() {
            v
        } else {
            0.0
        }
    }

    #[inline]
    pub fn set(&mut self, ch: PicoChannel, value: f32) {
        self.weights[ch.index()] = value;
    }
}

pub fn parse_udp_face_packet(buf: &[u8]) -> Result<RawFaceFrame, ProtocolError> {
    match buf.len() {
        UDP_FACE_PACKET_LEN => {
            let magic = u16::from_le_bytes([buf[0], buf[1]]);
            if magic != UDP_FACE_MAGIC {
                return Err(ProtocolError::InvalidMagic(magic));
            }
            let version = buf[2];
            if version != UDP_FACE_VERSION {
                return Err(ProtocolError::UnsupportedVersion(version));
            }
            let sim_mode = buf[3];
            let flags = u32::from_le_bytes(buf[4..8].try_into().unwrap());
            let hdr_ts = i64::from_le_bytes(buf[8..16].try_into().unwrap());
            let mut frame = parse_pxr_ft_info(&buf[UDP_FACE_HEADER_LEN..])?;
            if frame.timestamp_ns == 0 {
                frame.timestamp_ns = hdr_ts;
            }
            frame.sim_mode = sim_mode;
            frame.flags = flags;
            Ok(frame)
        }
        UDP_FACE_LEGACY_LEN => parse_pxr_ft_info(buf),
        other => Err(ProtocolError::InvalidUdpLength(other)),
    }
}

fn parse_pxr_ft_info(buf: &[u8]) -> Result<RawFaceFrame, ProtocolError> {
    if buf.len() < UDP_FACE_LEGACY_LEN {
        return Err(ProtocolError::InvalidUdpLength(buf.len()));
    }
    let timestamp_ns = i64::from_le_bytes(buf[0..8].try_into().unwrap());
    let mut weights = [0.0f32; PICO_CHANNEL_COUNT];
    for (i, slot) in weights.iter_mut().enumerate() {
        let off = 8 + i * 4;
        let v = f32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
        *slot = if v.is_finite() { v } else { 0.0 };
    }
    Ok(RawFaceFrame {
        timestamp_ns,
        sim_mode: 1,
        flags: UDP_FACE_DEFAULT_FLAGS,
        weights,
    })
}

pub fn encode_udp_face_packet(frame: &RawFaceFrame) -> [u8; UDP_FACE_PACKET_LEN] {
    let mut out = [0u8; UDP_FACE_PACKET_LEN];
    out[0..2].copy_from_slice(&UDP_FACE_MAGIC.to_le_bytes());
    out[2] = UDP_FACE_VERSION;
    out[3] = frame.sim_mode;
    out[4..8].copy_from_slice(&frame.flags.to_le_bytes());
    out[8..16].copy_from_slice(&frame.timestamp_ns.to_le_bytes());
    out[16..24].copy_from_slice(&frame.timestamp_ns.to_le_bytes());
    for (i, &w) in frame.weights.iter().enumerate() {
        let off = 24 + i * 4;
        out[off..off + 4].copy_from_slice(&w.to_le_bytes());
    }
    out
}
