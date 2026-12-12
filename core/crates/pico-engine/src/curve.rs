use crate::config::{CurveType, EffectiveTuning};

#[inline]
pub fn apply_transfer(input: f32, tuning: &EffectiveTuning, bipolar: bool) -> f32 {
    let clamped_in = if bipolar {
        input.clamp(-1.0, 1.0)
    } else {
        input.clamp(0.0, 1.0)
    };

    let sign = if clamped_in < 0.0 { -1.0 } else { 1.0 };
    let mag = clamped_in.abs();

    let dz = tuning.deadzone;
    let after_dz = if mag <= dz || dz >= 0.999 {
        0.0
    } else {
        ((mag - dz) / (1.0 - dz)).clamp(0.0, 1.0)
    };

    let after_curve = match tuning.curve.curve_type {
        CurveType::Linear => after_dz,
        CurveType::Gamma => after_dz.powf(tuning.curve.gamma),
        CurveType::SCurve => {
            let smooth = after_dz * after_dz * (3.0 - 2.0 * after_dz);
            after_dz + (smooth - after_dz) * tuning.curve.s_strength
        }
    };

    let y = (sign * after_curve) * tuning.gain + tuning.offset;
    y.clamp(tuning.clamp_min, tuning.clamp_max)
}
