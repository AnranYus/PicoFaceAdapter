use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::finite_clamp;
use crate::ue::{FaceRegion, UeSpec, UnifiedExpression};

pub const PROFILE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum CurveType {
    #[default]
    Linear,
    Gamma,
    SCurve,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CurveConfig {
    pub curve_type: CurveType,
    pub gamma: f32,
    pub s_strength: f32,
}

impl Default for CurveConfig {
    fn default() -> Self {
        Self {
            curve_type: CurveType::Linear,
            gamma: 1.0,
            s_strength: 0.5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OneEuroConfig {
    pub enabled: bool,
    pub min_cutoff: f32,
    pub beta: f32,
    pub d_cutoff: f32,
}

impl Default for OneEuroConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            min_cutoff: 1.8,
            beta: 0.08,
            d_cutoff: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TuningLayer {
    pub override_enabled: bool,
    pub deadzone: f32,
    pub gain: f32,
    pub offset: f32,
    pub clamp_min: f32,
    pub clamp_max: f32,
    pub curve: CurveConfig,
    pub smoothing: OneEuroConfig,
}

impl Default for TuningLayer {
    fn default() -> Self {
        Self {
            override_enabled: false,
            deadzone: 0.0,
            gain: 1.0,
            offset: 0.0,
            clamp_min: 0.0,
            clamp_max: 1.0,
            curve: CurveConfig::default(),
            smoothing: OneEuroConfig::default(),
        }
    }
}

impl TuningLayer {
    pub fn global_default() -> Self {
        Self {
            override_enabled: true,
            deadzone: 0.01,
            gain: 1.0,
            offset: 0.0,
            clamp_min: -1.0,
            clamp_max: 1.0,
            curve: CurveConfig::default(),
            smoothing: OneEuroConfig::default(),
        }
    }

    pub fn effective(&self, bipolar: bool) -> EffectiveTuning {
        let curve_def = CurveConfig::default();
        let smooth_def = OneEuroConfig::default();
        let natural_min = if bipolar { -1.0 } else { 0.0 };
        let clamp_min = finite_clamp(self.clamp_min, natural_min, natural_min, 1.0);
        let clamp_max = finite_clamp(self.clamp_max, 1.0, clamp_min, 1.0);

        EffectiveTuning {
            deadzone: finite_clamp(self.deadzone, 0.0, 0.0, 0.5),
            gain: finite_clamp(self.gain, 1.0, 0.0, 5.0),
            offset: finite_clamp(self.offset, 0.0, -1.0, 1.0),
            clamp_min,
            clamp_max,
            curve: CurveConfig {
                curve_type: self.curve.curve_type,
                gamma: finite_clamp(self.curve.gamma, curve_def.gamma, 0.1, 5.0),
                s_strength: finite_clamp(self.curve.s_strength, curve_def.s_strength, 0.0, 1.0),
            },
            smoothing: OneEuroConfig {
                enabled: self.smoothing.enabled,
                min_cutoff: finite_clamp(
                    self.smoothing.min_cutoff,
                    smooth_def.min_cutoff,
                    0.05,
                    30.0,
                ),
                beta: finite_clamp(self.smoothing.beta, smooth_def.beta, 0.0, 5.0),
                d_cutoff: finite_clamp(self.smoothing.d_cutoff, smooth_def.d_cutoff, 0.05, 30.0),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectiveTuning {
    pub deadzone: f32,
    pub gain: f32,
    pub offset: f32,
    pub clamp_min: f32,
    pub clamp_max: f32,
    pub curve: CurveConfig,
    pub smoothing: OneEuroConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GazeSourceMode {
    #[default]
    Auto,
    NativeOnly,
    UdpOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GazeSyncMode {
    Independent,
    #[default]
    Soft,
    Hard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PupilMappingMode {
    #[default]
    AutoCalibrate,
    ManualRange,
    FixedOverride,
    BiasScale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum EyelidSourceMode {
    UdpOnly,
    NativeOnly,
    #[default]
    Blended,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EyeTuningConfig {
    pub source_mode: GazeSourceMode,
    pub horizontal_fov_deg: f32,
    pub vertical_fov_deg: f32,
    pub yaw_gain: f32,
    pub pitch_gain: f32,
    pub invert_x: bool,
    pub invert_y: bool,

    pub zero_yaw_offset_rad: f32,
    pub zero_pitch_offset_rad: f32,

    pub sync_mode: GazeSyncMode,
    pub soft_sync_blend: f32,

    pub blink_freeze_enabled: bool,
    pub blink_freeze_enter: f32,
    pub blink_freeze_exit: f32,
    pub blink_unfreeze_ms: f32,

    pub pupil_mode: PupilMappingMode,
    pub pupil_manual_min_mm: f32,
    pub pupil_manual_max_mm: f32,
    pub pupil_auto_min_span_mm: f32,
    pub pupil_fixed_value: f32,
    pub pupil_bias: f32,
    pub pupil_scale: f32,
    pub pupil_average_lr: bool,
    pub pupil_dropout_hold_secs: f32,

    pub eyelid_mode: EyelidSourceMode,
    pub eyelid_native_weight: f32,

    pub convergence_gain: f32,
}

impl Default for EyeTuningConfig {
    fn default() -> Self {
        Self {
            source_mode: GazeSourceMode::Auto,
            horizontal_fov_deg: 35.0,
            vertical_fov_deg: 28.0,
            yaw_gain: 1.0,
            pitch_gain: 1.0,
            invert_x: false,
            invert_y: false,
            zero_yaw_offset_rad: 0.0,
            zero_pitch_offset_rad: 0.0,
            sync_mode: GazeSyncMode::Soft,
            soft_sync_blend: 0.45,
            blink_freeze_enabled: true,
            blink_freeze_enter: 0.65,
            blink_freeze_exit: 0.45,
            blink_unfreeze_ms: 60.0,
            pupil_mode: PupilMappingMode::AutoCalibrate,
            pupil_manual_min_mm: 2.2,
            pupil_manual_max_mm: 5.0,
            pupil_auto_min_span_mm: 0.8,
            pupil_fixed_value: 0.5,
            pupil_bias: 0.0,
            pupil_scale: 1.0,
            pupil_average_lr: true,
            pupil_dropout_hold_secs: 3.0,
            eyelid_mode: EyelidSourceMode::Blended,
            eyelid_native_weight: 0.5,
            convergence_gain: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileConfig {
    pub id: String,
    pub name: String,
    pub schema_version: u32,
    pub symmetry_link_enabled: bool,
    pub global_tuning: TuningLayer,
    pub region_tunings: BTreeMap<FaceRegion, TuningLayer>,
    pub channel_tunings: BTreeMap<u32, TuningLayer>,
    pub eye_tuning: EyeTuningConfig,
}

impl Default for ProfileConfig {
    fn default() -> Self {
        Self {
            id: "default".to_string(),
            name: "Default".to_string(),
            schema_version: PROFILE_SCHEMA_VERSION,
            symmetry_link_enabled: true,
            global_tuning: TuningLayer::global_default(),
            region_tunings: BTreeMap::new(),
            channel_tunings: BTreeMap::new(),
            eye_tuning: EyeTuningConfig::default(),
        }
    }
}

impl ProfileConfig {
    pub fn resolve_effective_tuning(&self, spec: &UeSpec) -> EffectiveTuning {
        let mut active = &self.global_tuning;
        if let Some(reg) = self.region_tunings.get(&spec.region) {
            if reg.override_enabled {
                active = reg;
            }
        }
        if let Some(ch) = self.channel_tunings.get(&(spec.id as u32)) {
            if ch.override_enabled {
                active = ch;
            }
        }
        active.effective(spec.bipolar)
    }

    pub fn set_region_tuning(&mut self, region: FaceRegion, layer: TuningLayer) {
        if layer.override_enabled {
            self.region_tunings.insert(region, layer);
        } else {
            self.region_tunings.remove(&region);
        }
    }

    pub fn set_channel_tuning(&mut self, channel_id: u32, layer: TuningLayer) {
        let apply = |map: &mut BTreeMap<u32, TuningLayer>, id: u32, l: &TuningLayer| {
            if l.override_enabled {
                map.insert(id, l.clone());
            } else {
                map.remove(&id);
            }
        };

        apply(&mut self.channel_tunings, channel_id, &layer);
        if self.symmetry_link_enabled {
            if let Some(ch) = UnifiedExpression::from_id(channel_id as usize) {
                if let Some(pair) = ch.spec().symmetry_pair {
                    apply(&mut self.channel_tunings, pair.id() as u32, &layer);
                }
            }
        }
    }

    pub fn prune_inherited_layers(&mut self) {
        self.region_tunings.retain(|_, l| l.override_enabled);
        self.channel_tunings.retain(|_, l| l.override_enabled);
    }
}
