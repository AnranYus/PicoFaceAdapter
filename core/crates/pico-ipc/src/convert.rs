use std::collections::BTreeMap;

use pico_engine::config::{
    CurveConfig, CurveType, EyeTuningConfig, EyelidSourceMode, GazeSourceMode, GazeSyncMode,
    OneEuroConfig, ProfileConfig, PupilMappingMode, TuningLayer, PROFILE_SCHEMA_VERSION,
};
use pico_engine::eye::{ActiveGazeSource, EyeOutput};
use pico_engine::ue::{FaceRegion, UE_SPECS};
use pico_protocol::channels::PICO_CHANNELS;

use crate::proto;

#[inline]
pub fn ok_response(payload: proto::response::Payload) -> proto::Response {
    proto::Response {
        ok: true,
        error_code: String::new(),
        error_message: String::new(),
        payload: Some(payload),
    }
}

#[inline]
pub fn ok_empty_response() -> proto::Response {
    ok_response(proto::response::Payload::Empty(proto::EmptyResp {}))
}

#[inline]
pub fn err_response(code: &str, msg: &str) -> proto::Response {
    proto::Response {
        ok: false,
        error_code: code.to_string(),
        error_message: msg.to_string(),
        payload: None,
    }
}

pub fn active_gaze_source_to_proto(src: ActiveGazeSource) -> proto::ActiveGazeSourceKind {
    match src {
        ActiveGazeSource::None => proto::ActiveGazeSourceKind::ActiveGazeNone,
        ActiveGazeSource::Native3D => proto::ActiveGazeSourceKind::ActiveGazeNative3d,
        ActiveGazeSource::Udp29765 => proto::ActiveGazeSourceKind::ActiveGazeUdp29765,
    }
}

pub fn eye_output_to_proto(eye: &EyeOutput) -> proto::EyeTelemetry {
    proto::EyeTelemetry {
        native_valid: eye.native_valid,
        left_pose_status: eye.left_pose_status,
        right_pose_status: eye.right_pose_status,
        combined_pose_status: eye.combined_pose_status,
        left_gaze_x: eye.left_x,
        left_gaze_y: eye.left_y,
        right_gaze_x: eye.right_x,
        right_gaze_y: eye.right_y,
        combined_gaze_x: eye.combined_x,
        combined_gaze_y: eye.combined_y,
        left_pupil_mm: eye.left_pupil_mm,
        right_pupil_mm: eye.right_pupil_mm,
        pupil_auto_min_mm: eye.pupil_auto_min_mm,
        pupil_auto_max_mm: eye.pupil_auto_max_mm,
        tuned_pupil_norm: eye.pupil_norm,
        left_openness: eye.left_openness,
        right_openness: eye.right_openness,
        blink_frozen: eye.blink_frozen,
        ipd_hardware_mm: eye.ipd_hardware_mm,
        ipd_live_mm: eye.ipd_live_mm,
    }
}

pub fn build_channel_catalog() -> proto::ChannelCatalog {
    let unified_channels = UE_SPECS
        .iter()
        .map(|s| proto::ChannelDescriptor {
            id: s.id as u32,
            name: s.name.to_string(),
            osc_v2_name: s.osc_v2_name.to_string(),
            region: region_to_proto(s.region) as i32,
            bipolar: s.bipolar,
            symmetry_pair_id: s.symmetry_pair.map(|p| p.id() as i32).unwrap_or(-1),
        })
        .collect();

    let pico_raw_channels = PICO_CHANNELS
        .iter()
        .map(|c| proto::RawBlendshapeDescriptor {
            index: c.index as u32,
            name: c.name.to_string(),
            is_viseme: c.is_viseme,
        })
        .collect();

    proto::ChannelCatalog {
        unified_channels,
        pico_raw_channels,
    }
}

pub fn region_to_proto(r: FaceRegion) -> proto::FaceRegion {
    match r {
        FaceRegion::Eyes => proto::FaceRegion::RegionEyes,
        FaceRegion::Brows => proto::FaceRegion::RegionBrows,
        FaceRegion::Cheeks => proto::FaceRegion::RegionCheeks,
        FaceRegion::Nose => proto::FaceRegion::RegionNose,
        FaceRegion::Mouth => proto::FaceRegion::RegionMouth,
        FaceRegion::Jaw => proto::FaceRegion::RegionJaw,
        FaceRegion::Tongue => proto::FaceRegion::RegionTongue,
    }
}

pub fn region_from_proto(v: i32) -> FaceRegion {
    match proto::FaceRegion::try_from(v).unwrap_or(proto::FaceRegion::RegionEyes) {
        proto::FaceRegion::RegionEyes => FaceRegion::Eyes,
        proto::FaceRegion::RegionBrows => FaceRegion::Brows,
        proto::FaceRegion::RegionCheeks => FaceRegion::Cheeks,
        proto::FaceRegion::RegionNose => FaceRegion::Nose,
        proto::FaceRegion::RegionMouth => FaceRegion::Mouth,
        proto::FaceRegion::RegionJaw => FaceRegion::Jaw,
        proto::FaceRegion::RegionTongue => FaceRegion::Tongue,
    }
}

pub fn tuning_layer_to_proto(t: &TuningLayer) -> proto::TuningLayer {
    proto::TuningLayer {
        override_enabled: t.override_enabled,
        deadzone: t.deadzone,
        gain: t.gain,
        offset: t.offset,
        clamp_min: t.clamp_min,
        clamp_max: t.clamp_max,
        curve: Some(proto::CurveConfig {
            curve_type: match t.curve.curve_type {
                CurveType::Linear => proto::CurveType::CurveLinear as i32,
                CurveType::Gamma => proto::CurveType::CurveGamma as i32,
                CurveType::SCurve => proto::CurveType::CurveSCurve as i32,
            },
            gamma: t.curve.gamma,
            s_strength: t.curve.s_strength,
        }),
        smoothing: Some(proto::OneEuroConfig {
            enabled: t.smoothing.enabled,
            min_cutoff: t.smoothing.min_cutoff,
            beta: t.smoothing.beta,
            d_cutoff: t.smoothing.d_cutoff,
        }),
    }
}

#[inline]
fn finite(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

pub fn tuning_layer_from_proto(p: &proto::TuningLayer) -> TuningLayer {
    let curve_def = CurveConfig::default();
    let curve = p
        .curve
        .as_ref()
        .map(|c| CurveConfig {
            curve_type: match proto::CurveType::try_from(c.curve_type)
                .unwrap_or(proto::CurveType::CurveLinear)
            {
                proto::CurveType::CurveLinear => CurveType::Linear,
                proto::CurveType::CurveGamma => CurveType::Gamma,
                proto::CurveType::CurveSCurve => CurveType::SCurve,
            },
            gamma: finite(c.gamma, curve_def.gamma),
            s_strength: finite(c.s_strength, curve_def.s_strength),
        })
        .unwrap_or_default();

    let smooth_def = OneEuroConfig::default();
    let smoothing = p
        .smoothing
        .as_ref()
        .map(|s| OneEuroConfig {
            enabled: s.enabled,
            min_cutoff: finite(s.min_cutoff, smooth_def.min_cutoff),
            beta: finite(s.beta, smooth_def.beta),
            d_cutoff: finite(s.d_cutoff, smooth_def.d_cutoff),
        })
        .unwrap_or_default();

    TuningLayer {
        override_enabled: p.override_enabled,
        deadzone: finite(p.deadzone, 0.0),
        gain: finite(p.gain, 1.0),
        offset: finite(p.offset, 0.0),
        clamp_min: finite(p.clamp_min, -1.0),
        clamp_max: finite(p.clamp_max, 1.0),
        curve,
        smoothing,
    }
}

pub fn eye_tuning_to_proto(e: &EyeTuningConfig) -> proto::EyeTuningData {
    proto::EyeTuningData {
        source_mode: match e.source_mode {
            GazeSourceMode::Auto => proto::GazeSourceMode::GazeSourceAuto as i32,
            GazeSourceMode::NativeOnly => proto::GazeSourceMode::GazeSourceNativeOnly as i32,
            GazeSourceMode::UdpOnly => proto::GazeSourceMode::GazeSourceUdpOnly as i32,
        },
        horizontal_fov_deg: e.horizontal_fov_deg,
        vertical_fov_deg: e.vertical_fov_deg,
        yaw_gain: e.yaw_gain,
        pitch_gain: e.pitch_gain,
        invert_x: e.invert_x,
        invert_y: e.invert_y,
        zero_yaw_offset_rad: e.zero_yaw_offset_rad,
        zero_pitch_offset_rad: e.zero_pitch_offset_rad,
        sync_mode: match e.sync_mode {
            GazeSyncMode::Independent => proto::GazeSyncMode::GazeSyncIndependent as i32,
            GazeSyncMode::Soft => proto::GazeSyncMode::GazeSyncSoft as i32,
            GazeSyncMode::Hard => proto::GazeSyncMode::GazeSyncHard as i32,
        },
        soft_sync_blend: e.soft_sync_blend,
        blink_freeze_enabled: e.blink_freeze_enabled,
        blink_freeze_enter: e.blink_freeze_enter,
        blink_freeze_exit: e.blink_freeze_exit,
        blink_unfreeze_ms: e.blink_unfreeze_ms,
        pupil_mode: match e.pupil_mode {
            PupilMappingMode::AutoCalibrate => proto::PupilMappingMode::PupilAutoCalibrate as i32,
            PupilMappingMode::ManualRange => proto::PupilMappingMode::PupilManualRange as i32,
            PupilMappingMode::FixedOverride => proto::PupilMappingMode::PupilFixedOverride as i32,
            PupilMappingMode::BiasScale => proto::PupilMappingMode::PupilBiasScale as i32,
        },
        pupil_manual_min_mm: e.pupil_manual_min_mm,
        pupil_manual_max_mm: e.pupil_manual_max_mm,
        pupil_auto_min_span_mm: e.pupil_auto_min_span_mm,
        pupil_fixed_value: e.pupil_fixed_value,
        pupil_bias: e.pupil_bias,
        pupil_scale: e.pupil_scale,
        pupil_average_lr: e.pupil_average_lr,
        pupil_dropout_hold_secs: e.pupil_dropout_hold_secs,
        eyelid_mode: match e.eyelid_mode {
            EyelidSourceMode::UdpOnly => proto::EyelidSourceMode::EyelidUdpOnly as i32,
            EyelidSourceMode::NativeOnly => proto::EyelidSourceMode::EyelidNativeOnly as i32,
            EyelidSourceMode::Blended => proto::EyelidSourceMode::EyelidBlended as i32,
        },
        eyelid_native_weight: e.eyelid_native_weight,
        convergence_gain: e.convergence_gain,
    }
}

pub fn eye_tuning_from_proto(p: &proto::EyeTuningData) -> EyeTuningConfig {
    let d = EyeTuningConfig::default();
    EyeTuningConfig {
        source_mode: match proto::GazeSourceMode::try_from(p.source_mode)
            .unwrap_or(proto::GazeSourceMode::GazeSourceAuto)
        {
            proto::GazeSourceMode::GazeSourceAuto => GazeSourceMode::Auto,
            proto::GazeSourceMode::GazeSourceNativeOnly => GazeSourceMode::NativeOnly,
            proto::GazeSourceMode::GazeSourceUdpOnly => GazeSourceMode::UdpOnly,
        },
        horizontal_fov_deg: finite(p.horizontal_fov_deg, d.horizontal_fov_deg),
        vertical_fov_deg: finite(p.vertical_fov_deg, d.vertical_fov_deg),
        yaw_gain: finite(p.yaw_gain, d.yaw_gain),
        pitch_gain: finite(p.pitch_gain, d.pitch_gain),
        invert_x: p.invert_x,
        invert_y: p.invert_y,
        zero_yaw_offset_rad: finite(p.zero_yaw_offset_rad, d.zero_yaw_offset_rad),
        zero_pitch_offset_rad: finite(p.zero_pitch_offset_rad, d.zero_pitch_offset_rad),
        sync_mode: match proto::GazeSyncMode::try_from(p.sync_mode)
            .unwrap_or(proto::GazeSyncMode::GazeSyncSoft)
        {
            proto::GazeSyncMode::GazeSyncIndependent => GazeSyncMode::Independent,
            proto::GazeSyncMode::GazeSyncSoft => GazeSyncMode::Soft,
            proto::GazeSyncMode::GazeSyncHard => GazeSyncMode::Hard,
        },
        soft_sync_blend: finite(p.soft_sync_blend, d.soft_sync_blend),
        blink_freeze_enabled: p.blink_freeze_enabled,
        blink_freeze_enter: finite(p.blink_freeze_enter, d.blink_freeze_enter),
        blink_freeze_exit: finite(p.blink_freeze_exit, d.blink_freeze_exit),
        blink_unfreeze_ms: finite(p.blink_unfreeze_ms, d.blink_unfreeze_ms),
        pupil_mode: match proto::PupilMappingMode::try_from(p.pupil_mode)
            .unwrap_or(proto::PupilMappingMode::PupilAutoCalibrate)
        {
            proto::PupilMappingMode::PupilAutoCalibrate => PupilMappingMode::AutoCalibrate,
            proto::PupilMappingMode::PupilManualRange => PupilMappingMode::ManualRange,
            proto::PupilMappingMode::PupilFixedOverride => PupilMappingMode::FixedOverride,
            proto::PupilMappingMode::PupilBiasScale => PupilMappingMode::BiasScale,
        },
        pupil_manual_min_mm: finite(p.pupil_manual_min_mm, d.pupil_manual_min_mm),
        pupil_manual_max_mm: finite(p.pupil_manual_max_mm, d.pupil_manual_max_mm),
        pupil_auto_min_span_mm: finite(p.pupil_auto_min_span_mm, d.pupil_auto_min_span_mm),
        pupil_fixed_value: finite(p.pupil_fixed_value, d.pupil_fixed_value),
        pupil_bias: finite(p.pupil_bias, d.pupil_bias),
        pupil_scale: finite(p.pupil_scale, d.pupil_scale),
        pupil_average_lr: p.pupil_average_lr,
        pupil_dropout_hold_secs: finite(p.pupil_dropout_hold_secs, d.pupil_dropout_hold_secs),
        eyelid_mode: match proto::EyelidSourceMode::try_from(p.eyelid_mode)
            .unwrap_or(proto::EyelidSourceMode::EyelidBlended)
        {
            proto::EyelidSourceMode::EyelidUdpOnly => EyelidSourceMode::UdpOnly,
            proto::EyelidSourceMode::EyelidNativeOnly => EyelidSourceMode::NativeOnly,
            proto::EyelidSourceMode::EyelidBlended => EyelidSourceMode::Blended,
        },
        eyelid_native_weight: finite(p.eyelid_native_weight, d.eyelid_native_weight),
        convergence_gain: finite(p.convergence_gain, d.convergence_gain),
    }
}

pub fn profile_to_proto(p: &ProfileConfig) -> proto::ProfileData {
    proto::ProfileData {
        id: p.id.clone(),
        name: p.name.clone(),
        schema_version: p.schema_version,
        symmetry_link_enabled: p.symmetry_link_enabled,
        global_tuning: Some(tuning_layer_to_proto(&p.global_tuning)),
        region_tunings: p
            .region_tunings
            .iter()
            .map(|(&region, layer)| proto::RegionTuningEntry {
                region: region_to_proto(region) as i32,
                layer: Some(tuning_layer_to_proto(layer)),
            })
            .collect(),
        channel_tunings: p
            .channel_tunings
            .iter()
            .map(|(&channel_id, layer)| proto::ChannelTuningEntry {
                channel_id,
                layer: Some(tuning_layer_to_proto(layer)),
            })
            .collect(),
        eye_tuning: Some(eye_tuning_to_proto(&p.eye_tuning)),
    }
}

pub fn profile_from_proto(p: &proto::ProfileData) -> ProfileConfig {
    let mut region_tunings = BTreeMap::new();
    for entry in &p.region_tunings {
        if let Some(layer) = entry.layer.as_ref() {
            region_tunings.insert(
                region_from_proto(entry.region),
                tuning_layer_from_proto(layer),
            );
        }
    }
    let mut channel_tunings = BTreeMap::new();
    for entry in &p.channel_tunings {
        if let Some(layer) = entry.layer.as_ref() {
            channel_tunings.insert(entry.channel_id, tuning_layer_from_proto(layer));
        }
    }

    ProfileConfig {
        id: p.id.clone(),
        name: if p.name.is_empty() {
            "Untitled".to_string()
        } else {
            p.name.clone()
        },
        schema_version: if p.schema_version == 0 {
            PROFILE_SCHEMA_VERSION
        } else {
            p.schema_version
        },
        symmetry_link_enabled: p.symmetry_link_enabled,
        global_tuning: p
            .global_tuning
            .as_ref()
            .map(tuning_layer_from_proto)
            .unwrap_or_else(TuningLayer::global_default),
        region_tunings,
        channel_tunings,
        eye_tuning: p
            .eye_tuning
            .as_ref()
            .map(eye_tuning_from_proto)
            .unwrap_or_default(),
    }
}
