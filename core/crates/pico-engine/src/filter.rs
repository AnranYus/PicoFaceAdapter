use std::f32::consts::TAU;

use crate::config::OneEuroConfig;
use crate::ue::UE_COUNT;

#[derive(Debug, Clone, Copy, Default)]
pub struct OneEuroFilter {
    initialized: bool,
    x_prev: f32,
    dx_prev: f32,
}

impl OneEuroFilter {
    #[inline]
    pub fn reset(&mut self) {
        self.initialized = false;
        self.x_prev = 0.0;
        self.dx_prev = 0.0;
    }

    #[inline]
    pub fn filter(&mut self, value: f32, dt_secs: f32, cfg: &OneEuroConfig) -> f32 {
        if !value.is_finite() {
            return if self.initialized { self.x_prev } else { 0.0 };
        }
        if !cfg.enabled {
            self.x_prev = value;
            self.dx_prev = 0.0;
            self.initialized = true;
            return value;
        }
        if !self.initialized {
            self.initialized = true;
            self.x_prev = value;
            self.dx_prev = 0.0;
            return value;
        }

        let dt = dt_secs.clamp(1e-4, 0.25);
        let dx = (value - self.x_prev) / dt;
        let alpha_d = smoothing_alpha(dt, cfg.d_cutoff);
        let edx = alpha_d * dx + (1.0 - alpha_d) * self.dx_prev;

        let cutoff = cfg.min_cutoff + cfg.beta * edx.abs();
        let alpha = smoothing_alpha(dt, cutoff);
        let filtered = alpha * value + (1.0 - alpha) * self.x_prev;

        self.x_prev = filtered;
        self.dx_prev = edx;
        filtered
    }
}

#[inline]
fn smoothing_alpha(dt: f32, cutoff: f32) -> f32 {
    let tau = 1.0 / (TAU * cutoff.max(1e-4));
    1.0 / (1.0 + tau / dt)
}

#[derive(Debug, Clone)]
pub struct OneEuroBank {
    filters: [OneEuroFilter; UE_COUNT],
}

impl Default for OneEuroBank {
    fn default() -> Self {
        Self {
            filters: [OneEuroFilter::default(); UE_COUNT],
        }
    }
}

impl OneEuroBank {
    #[inline]
    pub fn filter_channel(
        &mut self,
        channel_id: usize,
        value: f32,
        dt_secs: f32,
        cfg: &OneEuroConfig,
    ) -> f32 {
        self.filters[channel_id].filter(value, dt_secs, cfg)
    }

    pub fn reset_all(&mut self) {
        for f in &mut self.filters {
            f.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_finite_sample_does_not_poison_the_filter() {
        let cfg = OneEuroConfig::default();
        let mut f = OneEuroFilter::default();
        let dt = 1.0 / 90.0;
        assert_eq!(f.filter(0.5, dt, &cfg), 0.5);
        assert_eq!(f.filter(f32::NAN, dt, &cfg), 0.5, "holds the last output");
        assert_eq!(f.filter(f32::INFINITY, dt, &cfg), 0.5);
        let mut last = 0.0;
        for _ in 0..90 {
            last = f.filter(1.0, dt, &cfg);
        }
        assert!(last.is_finite() && last > 0.9, "recovers, got {last}");
    }

    #[test]
    fn non_finite_first_sample_outputs_zero() {
        let mut f = OneEuroFilter::default();
        assert_eq!(f.filter(f32::NAN, 0.01, &OneEuroConfig::default()), 0.0);
        assert_eq!(f.filter(0.25, 0.01, &OneEuroConfig::default()), 0.25);
    }
}
