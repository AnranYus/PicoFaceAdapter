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

pub fn sample_transfer(tuning: &EffectiveTuning, bipolar: bool, samples: usize) -> Vec<(f32, f32)> {
    let samples = samples.max(2);
    let lo = if bipolar { -1.0 } else { 0.0 };
    let step = (1.0 - lo) / (samples - 1) as f32;
    (0..samples)
        .map(|i| {
            let x = if i + 1 == samples {
                1.0
            } else {
                lo + step * i as f32
            };
            (x, apply_transfer(x, tuning, bipolar))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::TuningLayer;

    #[test]
    fn identity_layer_samples_the_diagonal() {
        let mut layer = TuningLayer::default();
        layer.smoothing.enabled = false;
        let pts = sample_transfer(&layer.effective(false), false, 5);
        assert_eq!(pts.len(), 5);
        assert_eq!(pts[0], (0.0, 0.0));
        assert_eq!(pts[4], (1.0, 1.0));
        assert!((pts[2].1 - 0.5).abs() < 1e-6);
    }

    #[test]
    fn bipolar_samples_span_both_signs_and_respect_clamp() {
        let mut layer = TuningLayer::global_default();
        layer.deadzone = 0.0;
        layer.gain = 2.0;
        layer.clamp_max = 0.5;
        let pts = sample_transfer(&layer.effective(true), true, 3);
        assert_eq!(pts[0], (-1.0, -1.0));
        assert_eq!(pts[1], (0.0, 0.0));
        assert_eq!(pts[2], (1.0, 0.5));
    }
}
