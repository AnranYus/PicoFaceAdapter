use bytes::{Buf, Bytes, BytesMut};
use prost::Message;

use crate::constants::{
    EVENT_CHANGE_EYE_TRACKING_STATE, MAX_PIPE_PAYLOAD_LEN, NOTIFY_EVENT_PREFIX, PIPE_HEADER_LEN,
};
use crate::{ps_rpc, ProtocolError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipeFrame {
    pub channel: u8,
    pub payload: Bytes,
}

impl PipeFrame {
    pub fn to_wire_bytes(&self) -> Vec<u8> {
        encode_pipe_frame(self.channel, &self.payload)
    }

    pub fn append_wire_bytes(&self, out: &mut Vec<u8>) {
        out.reserve(PIPE_HEADER_LEN + self.payload.len());
        out.push(self.channel);
        out.extend_from_slice(&(self.payload.len() as u32).to_be_bytes());
        out.extend_from_slice(&self.payload);
    }

    pub fn decode_notify_event(&self) -> Result<Option<ps_rpc::EventMessage>, ProtocolError> {
        decode_notify_event(&self.payload)
    }
}

#[derive(Debug, Default)]
pub struct PipeFrameDecoder {
    buf: BytesMut,
}

impl PipeFrameDecoder {
    pub fn new() -> Self {
        Self {
            buf: BytesMut::with_capacity(64 * 1024),
        }
    }

    #[inline]
    pub fn push(&mut self, data: &[u8]) {
        self.buf.extend_from_slice(data);
    }

    pub fn next_frame(&mut self) -> Result<Option<PipeFrame>, ProtocolError> {
        if self.buf.len() < PIPE_HEADER_LEN {
            return Ok(None);
        }
        let channel = self.buf[0];
        let payload_len =
            u32::from_be_bytes([self.buf[1], self.buf[2], self.buf[3], self.buf[4]]) as usize;
        if payload_len == 0 || payload_len > MAX_PIPE_PAYLOAD_LEN {
            return Err(ProtocolError::InvalidPipePayloadLength(payload_len));
        }
        let total = PIPE_HEADER_LEN + payload_len;
        if self.buf.len() < total {
            return Ok(None);
        }
        self.buf.advance(PIPE_HEADER_LEN);
        let payload = self.buf.split_to(payload_len).freeze();
        Ok(Some(PipeFrame { channel, payload }))
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }

    pub fn take_buffered(&mut self) -> Bytes {
        self.buf.split().freeze()
    }
}

pub fn encode_pipe_frame(channel: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(PIPE_HEADER_LEN + payload.len());
    out.push(channel);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

pub fn decode_notify_event(payload: &[u8]) -> Result<Option<ps_rpc::EventMessage>, ProtocolError> {
    if payload.len() < 2 || payload[0..2] != NOTIFY_EVENT_PREFIX {
        return Ok(None);
    }
    let msg = ps_rpc::EventMessage::decode(&payload[2..])?;
    Ok(Some(msg))
}

pub fn encode_notify_event(event_type: &str, contents: &[u8]) -> Vec<u8> {
    let event = ps_rpc::EventMessage {
        event_id: 0,
        event_type: event_type.as_bytes().to_vec(),
        contents: contents.to_vec(),
    };
    let mut l5_l6 = Vec::with_capacity(2 + event.encoded_len());
    l5_l6.extend_from_slice(&NOTIFY_EVENT_PREFIX);
    event.encode(&mut l5_l6).expect("Vec encoding never fails");
    encode_pipe_frame(0, &l5_l6)
}

pub fn build_change_eye_tracking_frame(enable: bool) -> Vec<u8> {
    let inner = ps_rpc::ChangeEyeTrackingStateEvent {
        enable_flag: enable,
    };
    let mut inner_bytes = Vec::with_capacity(inner.encoded_len());
    inner
        .encode(&mut inner_bytes)
        .expect("Vec encoding never fails");
    encode_notify_event(EVENT_CHANGE_EYE_TRACKING_STATE, &inner_bytes)
}

#[inline]
pub fn event_type_str(msg: &ps_rpc::EventMessage) -> &str {
    std::str::from_utf8(&msg.event_type).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_error_is_sticky_but_leftover_bytes_are_recoverable() {
        let mut dec = PipeFrameDecoder::new();
        let bad = [0x00, 0, 0, 0, 0];
        let good = build_change_eye_tracking_frame(true);
        dec.push(&bad);
        dec.push(&good);
        assert!(dec.next_frame().is_err());
        assert!(dec.next_frame().is_err(), "the bad header is never skipped");

        let leftover = dec.take_buffered();
        let mut expected = bad.to_vec();
        expected.extend_from_slice(&good);
        assert_eq!(&leftover[..], &expected[..]);
        assert!(dec.next_frame().unwrap().is_none());
    }
}
