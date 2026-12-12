use prost::encoding::{decode_key, skip_field, WireType};
use prost::Message;

use crate::constants::EVENT_IPD_CHANGED;
use crate::{ps_rpc, ProtocolError};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    #[inline]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[inline]
    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }

    #[inline]
    pub fn distance(self, other: Self) -> f32 {
        Self::new(self.x - other.x, self.y - other.y, self.z - other.z).length()
    }

    #[inline]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

impl From<Option<ps_rpc::Vector>> for Vec3 {
    fn from(v: Option<ps_rpc::Vector>) -> Self {
        match v {
            Some(v) => Self {
                x: if v.x.is_finite() { v.x } else { 0.0 },
                y: if v.y.is_finite() { v.y } else { 0.0 },
                z: if v.z.is_finite() { v.z } else { 0.0 },
            },
            None => Self::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quat {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Default for Quat {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            w: 1.0,
        }
    }
}

impl From<Option<ps_rpc::Quaternion>> for Quat {
    fn from(q: Option<ps_rpc::Quaternion>) -> Self {
        match q {
            Some(q) => Self {
                x: q.x,
                y: q.y,
                z: q.z,
                w: q.w,
            },
            None => Self::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Gaze2D {
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
}

#[derive(Debug, Clone, Default)]
pub struct RawEyeFrame {
    pub timestamp_ns: i64,
    pub has_khr: bool,
    pub has_pico: bool,
    pub has_2d: bool,

    pub left_pose_status: i32,
    pub right_pose_status: i32,
    pub combined_pose_status: i32,

    pub left_gaze_pos: Vec3,
    pub right_gaze_pos: Vec3,
    pub combined_gaze_pos: Vec3,

    pub left_gaze_vec: Vec3,
    pub right_gaze_vec: Vec3,
    pub combined_gaze_vec: Vec3,

    pub left_openness: f32,
    pub right_openness: f32,
    pub left_pupil_mm: f32,
    pub right_pupil_mm: f32,

    pub left_pupil_pos: Vec3,
    pub right_pupil_pos: Vec3,

    pub foveated_dir: Vec3,
    pub foveated_state: i32,

    pub khr_pos: Vec3,
    pub khr_rot: Quat,
    pub gaze_2d: Gaze2D,
}

impl RawEyeFrame {
    pub fn live_ipd_mm(&self) -> Option<f32> {
        if !self.has_pico || self.left_pose_status == 0 || self.right_pose_status == 0 {
            return None;
        }
        let dist = self.left_gaze_pos.distance(self.right_gaze_pos);
        if !dist.is_finite() || dist <= 0.001 {
            return None;
        }
        let mm = if dist > 1.0 { dist } else { dist * 1000.0 };
        if (40.0..=90.0).contains(&mm) {
            Some(mm)
        } else {
            None
        }
    }
}

pub fn extract_eye_frame(contents: &[u8]) -> Result<RawEyeFrame, ProtocolError> {
    let ev = ps_rpc::EyeTrackingDataEvent::decode(contents)?;
    let mut out = RawEyeFrame {
        timestamp_ns: ev.timestamp_ns,
        has_khr: ev.et_khr_available && ev.et_khr.is_some(),
        has_pico: ev.et_pico_available && ev.et_pico.is_some(),
        has_2d: ev.gaze_data.is_some(),
        ..Default::default()
    };

    if let Some(khr) = ev.et_khr {
        out.khr_pos = khr.position.into();
        out.khr_rot = khr.rotation.into();
    }

    if let Some(g2d) = ev.gaze_data {
        out.gaze_2d = Gaze2D {
            left_x: g2d.left_eye_gaze_x,
            left_y: g2d.left_eye_gaze_y,
            right_x: g2d.right_eye_gaze_x,
            right_y: g2d.right_eye_gaze_y,
        };
    }

    if let Some(p) = ev.et_pico {
        out.left_pose_status = p.left_eye_pose_status;
        out.right_pose_status = p.right_eye_pose_status;
        out.combined_pose_status = p.combined_eye_pose_status;
        out.left_gaze_pos = p.left_eye_gaze_position.into();
        out.right_gaze_pos = p.right_eye_gaze_position.into();
        out.combined_gaze_pos = p.combined_eye_gaze_position.into();
        out.left_gaze_vec = p.left_eye_gaze_vector.into();
        out.right_gaze_vec = p.right_eye_gaze_vector.into();
        out.combined_gaze_vec = p.combined_eye_gaze_vector.into();
        out.left_openness = sanitize_openness(p.left_eye_openness);
        out.right_openness = sanitize_openness(p.right_eye_openness);
        out.left_pupil_mm = if p.left_eye_pupil_dilation.is_finite() {
            p.left_eye_pupil_dilation.max(0.0)
        } else {
            0.0
        };
        out.right_pupil_mm = if p.right_eye_pupil_dilation.is_finite() {
            p.right_eye_pupil_dilation.max(0.0)
        } else {
            0.0
        };
        out.left_pupil_pos = p.left_eye_pupil_position.into();
        out.right_pupil_pos = p.right_eye_pupil_position.into();
        out.foveated_dir = p.foveated_gaze_direction.into();
        out.foveated_state = p.foveated_gaze_tracking_state;
    }

    Ok(out)
}

pub fn extract_hardware_ipd_mm(event_type: &str, mut contents: &[u8]) -> Option<f32> {
    if event_type != EVENT_IPD_CHANGED {
        return None;
    }
    let ctx = prost::encoding::DecodeContext::default();
    while !contents.is_empty() {
        let Ok((tag, wire_type)) = decode_key(&mut contents) else {
            break;
        };
        match (tag, wire_type) {
            (1..=3, WireType::ThirtyTwoBit) if contents.len() >= 4 => {
                let val = f32::from_le_bytes(contents[..4].try_into().unwrap());
                contents = &contents[4..];
                if let Some(mm) = normalize_ipd_mm(val) {
                    return Some(mm);
                }
            }
            (1..=3, WireType::SixtyFourBit) if contents.len() >= 8 => {
                let val = f64::from_le_bytes(contents[..8].try_into().unwrap()) as f32;
                contents = &contents[8..];
                if let Some(mm) = normalize_ipd_mm(val) {
                    return Some(mm);
                }
            }
            _ => {
                if skip_field(wire_type, tag, &mut contents, ctx.clone()).is_err() {
                    break;
                }
            }
        }
    }
    None
}

#[inline]
fn sanitize_openness(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

fn normalize_ipd_mm(raw: f32) -> Option<f32> {
    if !raw.is_finite() || raw <= 0.0 {
        return None;
    }
    let mm = if raw > 1.0 { raw } else { raw * 1000.0 };
    if (45.0..=85.0).contains(&mm) {
        Some(mm)
    } else {
        None
    }
}
