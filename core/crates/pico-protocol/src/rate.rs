use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct RateCounter {
    count: u32,
    window_start: Instant,
    window_len: Duration,
    current_hz: f32,
}

impl Default for RateCounter {
    fn default() -> Self {
        Self::new(Duration::from_secs(1))
    }
}

impl RateCounter {
    pub fn new(window_len: Duration) -> Self {
        Self {
            count: 0,
            window_start: Instant::now(),
            window_len,
            current_hz: 0.0,
        }
    }

    #[inline]
    pub fn tick(&mut self) -> f32 {
        self.count += 1;
        let elapsed = self.window_start.elapsed();
        if elapsed >= self.window_len {
            self.current_hz = self.count as f32 / elapsed.as_secs_f32();
            self.count = 0;
            self.window_start = Instant::now();
        } else if self.current_hz == 0.0 && self.count >= 5 {
            self.current_hz = self.count as f32 / elapsed.as_secs_f32().max(0.05);
        }
        self.current_hz
    }

    #[inline]
    pub fn decay(&mut self) -> f32 {
        let elapsed = self.window_start.elapsed();
        if elapsed >= self.window_len {
            self.current_hz = self.count as f32 / elapsed.as_secs_f32();
            self.count = 0;
            self.window_start = Instant::now();
        }
        self.current_hz
    }

    #[inline]
    pub fn hz(&self) -> f32 {
        self.current_hz
    }

    #[inline]
    pub fn reset(&mut self) {
        self.count = 0;
        self.current_hz = 0.0;
        self.window_start = Instant::now();
    }
}

#[derive(Debug, Clone)]
pub struct RateGate {
    period: Duration,
    next_due: Option<Instant>,
}

impl RateGate {
    pub fn new(period: Duration) -> Self {
        Self {
            period,
            next_due: None,
        }
    }

    pub fn from_hz(hz: f64) -> Self {
        Self::new(Duration::from_secs_f64(1.0 / hz))
    }

    #[inline]
    pub fn period(&self) -> Duration {
        self.period
    }

    pub fn set_period(&mut self, period: Duration) {
        if period != self.period {
            self.period = period;
            self.next_due = None;
        }
    }

    pub fn ready(&mut self, now: Instant) -> bool {
        match self.next_due {
            Some(due) if now < due => false,
            Some(due) => {
                let next = due + self.period;
                self.next_due = Some(if now >= next { now + self.period } else { next });
                true
            }
            None => {
                self.next_due = Some(now + self.period);
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count_emitted(input_hz: u64, target_hz: f64, secs: u64) -> u32 {
        let start = Instant::now();
        let step = Duration::from_nanos(1_000_000_000 / input_hz);
        let mut gate = RateGate::from_hz(target_hz);
        (0..input_hz * secs)
            .filter(|&k| gate.ready(start + step * k as u32))
            .count() as u32
    }

    #[test]
    fn gate_reaches_target_rate_without_aliasing() {
        let n = count_emitted(90, 60.0, 10);
        assert!((598..=602).contains(&n), "emitted {n}");
    }

    #[test]
    fn gate_passes_everything_below_target() {
        assert_eq!(count_emitted(30, 60.0, 10), 300);
    }

    #[test]
    fn gate_does_not_burst_after_a_stall() {
        let start = Instant::now();
        let mut gate = RateGate::from_hz(60.0);
        assert!(gate.ready(start));
        let resume = start + Duration::from_secs(1);
        assert!(gate.ready(resume));
        assert!(!gate.ready(resume + Duration::from_millis(1)));
    }
}
