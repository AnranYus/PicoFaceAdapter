use pico_protocol::channels::PicoChannel;
use pico_protocol::eye::{RawEyeFrame, Vec3};
use pico_protocol::udp_face::RawFaceFrame;

use crate::config::{
    EyeTuningConfig, EyelidSourceMode, GazeSourceMode, GazeSyncMode, PupilMappingMode,
};
use crate::finite_clamp;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveGazeSource {
    #[default]
    None,
    Native3D,
    Udp29765,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    #[inline]
    pub fn clamp_unit(self) -> Self {
        Self::new(self.x.clamp(-1.0, 1.0), self.y.clamp(-1.0, 1.0))
    }

    #[inline]
    pub fn lerp(self, target: Self, t: f32) -> Self {
        Self::new(lerp(self.x, target.x, t), lerp(self.y, target.y, t))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GazeTriplet {
    pub left: Vec2,
    pub right: Vec2,
    pub combined: Vec2,
}

impl GazeTriplet {
    #[inline]
    fn lerp(self, target: Self, t: f32) -> Self {
        Self {
            left: self.left.lerp(target.left, t),
            right: self.right.lerp(target.right, t),
            combined: self.combined.lerp(target.combined, t),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct EyeOutput {
    pub active_source: ActiveGazeSource,
    pub native_valid: bool,
    pub left_pose_status: i32,
    pub right_pose_status: i32,
    pub combined_pose_status: i32,

    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
    pub combined_x: f32,
    pub combined_y: f32,

    pub left_closed: f32,
    pub right_closed: f32,
    pub left_openness: f32,
    pub right_openness: f32,
    pub blink_frozen: bool,

    pub left_pupil_mm: f32,
    pub right_pupil_mm: f32,
    pub pupil_auto_min_mm: f32,
    pub pupil_auto_max_mm: f32,
    pub pupil_norm: f32,

    pub ipd_hardware_mm: f32,
    pub ipd_live_mm: f32,
}

#[derive(Debug, Clone)]
struct GazeZeroCalibrator {
    remaining_secs: f32,
    sum_yaw: f32,
    sum_pitch: f32,
    samples: u32,
}

impl GazeZeroCalibrator {
    fn new(sample_ms: u32) -> Self {
        Self {
            remaining_secs: (sample_ms.clamp(100, 5000) as f32) / 1000.0,
            sum_yaw: 0.0,
            sum_pitch: 0.0,
            samples: 0,
        }
    }

    fn step(&mut self, yaw: f32, pitch: f32, valid: bool, dt: f32) -> Option<Option<(f32, f32)>> {
        if valid {
            self.sum_yaw += yaw;
            self.sum_pitch += pitch;
            self.samples += 1;
        }
        self.remaining_secs -= dt;
        if self.remaining_secs <= 0.0 {
            let result = (self.samples > 0).then(|| {
                (
                    self.sum_yaw / self.samples as f32,
                    self.sum_pitch / self.samples as f32,
                )
            });
            Some(result)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Default)]
struct BlinkFreezeLatch {
    frozen: bool,
    frozen_gaze: GazeTriplet,
    unfreeze_elapsed_secs: f32,
    unfreeze_active: bool,
}

impl BlinkFreezeLatch {
    fn apply(
        &mut self,
        gaze: GazeTriplet,
        avg_closed: f32,
        gaze_valid: bool,
        cfg: &EyeTuningConfig,
        dt: f32,
    ) -> (GazeTriplet, bool) {
        if !cfg.blink_freeze_enabled {
            self.frozen = false;
            self.unfreeze_active = false;
            return (gaze, false);
        }

        let enter_thr = finite_clamp(cfg.blink_freeze_enter, 0.65, 0.2, 0.99);
        let exit_thr = finite_clamp(cfg.blink_freeze_exit, 0.45, 0.05, enter_thr);
        let unfreeze_ms = finite_clamp(cfg.blink_unfreeze_ms, 60.0, 0.0, 300.0);

        if !self.frozen {
            if avg_closed >= enter_thr || !gaze_valid {
                self.frozen = true;
                self.unfreeze_active = false;
            } else {
                self.frozen_gaze = gaze;
            }
        } else if avg_closed <= exit_thr && gaze_valid {
            self.frozen = false;
            self.unfreeze_active = unfreeze_ms > 1.0;
            self.unfreeze_elapsed_secs = 0.0;
        }

        let out = if self.frozen {
            self.frozen_gaze
        } else if self.unfreeze_active {
            self.unfreeze_elapsed_secs += dt;
            let ramp = (self.unfreeze_elapsed_secs / (unfreeze_ms / 1000.0)).clamp(0.0, 1.0);
            if ramp >= 1.0 {
                self.unfreeze_active = false;
            }
            self.frozen_gaze.lerp(gaze, ramp)
        } else {
            gaze
        };

        (out, self.frozen)
    }
}

#[derive(Debug, Clone)]
struct PupilDilationTracker {
    auto_min_mm: f32,
    auto_max_mm: f32,
    auto_initialized: bool,
    last_valid_mm: f32,
    dropout_secs: f32,
}

impl Default for PupilDilationTracker {
    fn default() -> Self {
        Self {
            auto_min_mm: 2.5,
            auto_max_mm: 4.5,
            auto_initialized: false,
            last_valid_mm: 3.5,
            dropout_secs: 0.0,
        }
    }
}

impl PupilDilationTracker {
    fn reset_auto(&mut self) {
        self.auto_initialized = false;
        self.auto_min_mm = 2.5;
        self.auto_max_mm = 4.5;
    }

    fn update(&mut self, eye: Option<&RawEyeFrame>, cfg: &EyeTuningConfig, dt: f32) -> f32 {
        let sampled_mm = eye.and_then(|e| sample_gated_pupil_mm(e, cfg.pupil_average_lr));

        let effective_mm = if let Some(mm) = sampled_mm {
            self.last_valid_mm = mm;
            self.dropout_secs = 0.0;
            self.update_auto_bounds(mm, dt);
            mm
        } else {
            self.dropout_secs += dt;
            if self.dropout_secs <= finite_clamp(cfg.pupil_dropout_hold_secs, 3.0, 0.0, 10.0) {
                self.last_valid_mm
            } else {
                let neutral = 0.5 * (cfg.pupil_manual_min_mm + cfg.pupil_manual_max_mm);
                self.last_valid_mm = lerp(self.last_valid_mm, neutral, (dt * 0.5).min(1.0));
                self.last_valid_mm
            }
        };

        match cfg.pupil_mode {
            PupilMappingMode::AutoCalibrate => self.map_auto(effective_mm, cfg),
            PupilMappingMode::ManualRange => map_manual(effective_mm, cfg),
            PupilMappingMode::FixedOverride => cfg.pupil_fixed_value.clamp(0.0, 1.0),
            PupilMappingMode::BiasScale => (self.map_auto(effective_mm, cfg)
                * finite_clamp(cfg.pupil_scale, 1.0, 0.0, 3.0)
                + finite_clamp(cfg.pupil_bias, 0.0, -1.0, 1.0))
            .clamp(0.0, 1.0),
        }
    }

    fn update_auto_bounds(&mut self, mm: f32, dt: f32) {
        if !self.auto_initialized {
            self.auto_initialized = true;
            self.auto_min_mm = (mm - 0.3).max(1.5);
            self.auto_max_mm = (mm + 0.3).min(7.5);
            return;
        }
        if mm < self.auto_min_mm {
            self.auto_min_mm = mm.max(1.5);
        } else {
            self.auto_min_mm += (mm - self.auto_min_mm) * 0.0005 * dt;
        }
        if mm > self.auto_max_mm {
            self.auto_max_mm = mm.min(7.5);
        } else {
            self.auto_max_mm -= (self.auto_max_mm - mm) * 0.0005 * dt;
        }
    }

    fn map_auto(&self, mm: f32, cfg: &EyeTuningConfig) -> f32 {
        let min_span = cfg.pupil_auto_min_span_mm.clamp(0.2, 4.0);
        let span = (self.auto_max_mm - self.auto_min_mm).max(min_span);
        let center = 0.5 * (self.auto_min_mm + self.auto_max_mm);
        let lo = center - 0.5 * span;
        ((mm - lo) / span).clamp(0.0, 1.0)
    }
}

fn sample_gated_pupil_mm(e: &RawEyeFrame, average_lr: bool) -> Option<f32> {
    if !e.has_pico {
        return None;
    }
    let l_ok = e.left_pose_status != 0 && e.left_pupil_mm > 0.5;
    let r_ok = e.right_pose_status != 0 && e.right_pupil_mm > 0.5;
    match (l_ok, r_ok) {
        (true, true) => Some(if average_lr {
            0.5 * (e.left_pupil_mm + e.right_pupil_mm)
        } else {
            e.left_pupil_mm
        }),
        (true, false) => Some(e.left_pupil_mm),
        (false, true) => Some(e.right_pupil_mm),
        (false, false) => None,
    }
}

fn map_manual(mm: f32, cfg: &EyeTuningConfig) -> f32 {
    let lo = finite_clamp(cfg.pupil_manual_min_mm, 2.2, 1.0, 7.0);
    let hi = finite_clamp(cfg.pupil_manual_max_mm, 5.0, lo + 0.1, 8.0);
    ((mm - lo) / (hi - lo)).clamp(0.0, 1.0)
}

#[derive(Debug, Clone, Default)]
pub struct EyeProcessor {
    blink_latch: BlinkFreezeLatch,
    pupil: PupilDilationTracker,
    ipd_hardware_mm: f32,
    ipd_live_mm: f32,
    calibrator: Option<GazeZeroCalibrator>,
}

impl EyeProcessor {
    pub fn update_hardware_ipd_mm(&mut self, mm: f32) {
        if mm.is_finite() && (45.0..=85.0).contains(&mm) {
            self.ipd_hardware_mm = mm;
        }
    }

    pub fn start_gaze_zero_calibration(&mut self, sample_ms: u32) {
        self.calibrator = Some(GazeZeroCalibrator::new(sample_ms));
    }

    pub fn reset_pupil_auto_calibration(&mut self) {
        self.pupil.reset_auto();
    }

    pub fn last_valid_pupil_mm(&self) -> f32 {
        self.pupil.last_valid_mm
    }

    pub fn process(
        &mut self,
        face: Option<&RawFaceFrame>,
        eye: Option<&RawEyeFrame>,
        cfg: &EyeTuningConfig,
        dt_secs: f32,
    ) -> (EyeOutput, Option<(f32, f32)>) {
        let dt = dt_secs.clamp(1e-4, 0.25);
        let mut out = EyeOutput::default();

        if let Some(e) = eye {
            out.left_pose_status = e.left_pose_status;
            out.right_pose_status = e.right_pose_status;
            out.combined_pose_status = e.combined_pose_status;
            out.left_openness = e.left_openness;
            out.right_openness = e.right_openness;
            out.left_pupil_mm = e.left_pupil_mm;
            out.right_pupil_mm = e.right_pupil_mm;
            if let Some(live_mm) = e.live_ipd_mm() {
                self.ipd_live_mm = if self.ipd_live_mm == 0.0 {
                    live_mm
                } else {
                    lerp(self.ipd_live_mm, live_mm, 0.1)
                };
            }
        }
        out.ipd_hardware_mm = self.ipd_hardware_mm;
        out.ipd_live_mm = self.ipd_live_mm;

        let (closed_l, closed_r) = fuse_eyelids(face, eye, cfg);
        out.left_closed = closed_l;
        out.right_closed = closed_r;
        if !eye.map(|e| e.has_pico).unwrap_or(false) {
            out.left_openness = 1.0 - closed_l;
            out.right_openness = 1.0 - closed_r;
        }

        let (source, raw_gaze, gaze_valid, finished_cal) = self.resolve_gaze(face, eye, cfg, dt);
        out.active_source = source;
        out.native_valid = source == ActiveGazeSource::Native3D && gaze_valid;

        let synced = apply_sync_and_convergence(raw_gaze, cfg);

        let avg_closed = 0.5 * (closed_l + closed_r);
        let (final_gaze, frozen) = self
            .blink_latch
            .apply(synced, avg_closed, gaze_valid, cfg, dt);

        out.blink_frozen = frozen;
        out.left_x = final_gaze.left.x;
        out.left_y = final_gaze.left.y;
        out.right_x = final_gaze.right.x;
        out.right_y = final_gaze.right.y;
        out.combined_x = final_gaze.combined.x;
        out.combined_y = final_gaze.combined.y;

        out.pupil_norm = self.pupil.update(eye, cfg, dt);
        out.pupil_auto_min_mm = self.pupil.auto_min_mm;
        out.pupil_auto_max_mm = self.pupil.auto_max_mm;

        (out, finished_cal)
    }

    fn resolve_gaze(
        &mut self,
        face: Option<&RawFaceFrame>,
        eye: Option<&RawEyeFrame>,
        cfg: &EyeTuningConfig,
        dt: f32,
    ) -> (ActiveGazeSource, GazeTriplet, bool, Option<(f32, f32)>) {
        let native_ok = eye
            .map(|e| {
                e.has_pico
                    && (e.left_pose_status != 0
                        || e.right_pose_status != 0
                        || e.combined_pose_status != 0)
            })
            .unwrap_or(false);

        let use_native = match cfg.source_mode {
            GazeSourceMode::Auto | GazeSourceMode::NativeOnly => native_ok,
            GazeSourceMode::UdpOnly => false,
        };

        if use_native {
            let e = eye.unwrap();
            let (lyaw, lpitch, l_ok) = if e.left_pose_status != 0 {
                vec3_to_yaw_pitch(e.left_gaze_vec)
            } else {
                (0.0, 0.0, false)
            };
            let (ryaw, rpitch, r_ok) = if e.right_pose_status != 0 {
                vec3_to_yaw_pitch(e.right_gaze_vec)
            } else {
                (0.0, 0.0, false)
            };
            let (cyaw, cpitch, c_ok) = if e.combined_pose_status != 0 {
                vec3_to_yaw_pitch(e.combined_gaze_vec)
            } else if l_ok && r_ok {
                (0.5 * (lyaw + ryaw), 0.5 * (lpitch + rpitch), true)
            } else if l_ok {
                (lyaw, lpitch, true)
            } else if r_ok {
                (ryaw, rpitch, true)
            } else {
                (0.0, 0.0, false)
            };

            let mut finished_cal = None;
            if let Some(cal) = self.calibrator.as_mut() {
                if let Some(done) = cal.step(cyaw, cpitch, c_ok, dt) {
                    finished_cal = done;
                    self.calibrator = None;
                }
            }

            let combined = normalize_angles(cyaw, cpitch, cfg);
            let left = if l_ok {
                normalize_angles(lyaw, lpitch, cfg)
            } else {
                combined
            };
            let right = if r_ok {
                normalize_angles(ryaw, rpitch, cfg)
            } else {
                combined
            };

            (
                ActiveGazeSource::Native3D,
                GazeTriplet {
                    left,
                    right,
                    combined,
                },
                c_ok,
                finished_cal,
            )
        } else if cfg.source_mode != GazeSourceMode::NativeOnly {
            if let Some(f) = face {
                let gaze = gaze_from_udp_blendshapes(f, cfg);
                (ActiveGazeSource::Udp29765, gaze, true, None)
            } else {
                (ActiveGazeSource::None, GazeTriplet::default(), false, None)
            }
        } else {
            (ActiveGazeSource::None, GazeTriplet::default(), false, None)
        }
    }
}

fn fuse_eyelids(
    face: Option<&RawFaceFrame>,
    eye: Option<&RawEyeFrame>,
    cfg: &EyeTuningConfig,
) -> (f32, f32) {
    let udp_l = face
        .map(|f| f.get(PicoChannel::EyeBlinkL).clamp(0.0, 1.0))
        .unwrap_or(0.0);
    let udp_r = face
        .map(|f| f.get(PicoChannel::EyeBlinkR).clamp(0.0, 1.0))
        .unwrap_or(0.0);

    let Some(e) = eye.filter(|e| e.has_pico) else {
        return (udp_l, udp_r);
    };

    let native_l = (1.0 - e.left_openness).clamp(0.0, 1.0);
    let native_r = (1.0 - e.right_openness).clamp(0.0, 1.0);

    match cfg.eyelid_mode {
        EyelidSourceMode::UdpOnly => (udp_l, udp_r),
        EyelidSourceMode::NativeOnly => (native_l, native_r),
        EyelidSourceMode::Blended => {
            let w = cfg.eyelid_native_weight.clamp(0.0, 1.0);
            (
                lerp(udp_l, native_l, w).clamp(0.0, 1.0),
                lerp(udp_r, native_r, w).clamp(0.0, 1.0),
            )
        }
    }
}

fn normalize_angles(yaw: f32, pitch: f32, cfg: &EyeTuningConfig) -> Vec2 {
    let h_fov = cfg.horizontal_fov_deg.clamp(5.0, 85.0).to_radians();
    let v_fov = cfg.vertical_fov_deg.clamp(5.0, 85.0).to_radians();
    let mut x = ((yaw - cfg.zero_yaw_offset_rad) / h_fov) * gaze_gain(cfg.yaw_gain);
    let mut y = ((pitch - cfg.zero_pitch_offset_rad) / v_fov) * gaze_gain(cfg.pitch_gain);
    if cfg.invert_x {
        x = -x;
    }
    if cfg.invert_y {
        y = -y;
    }
    Vec2::new(x, y).clamp_unit()
}

fn gaze_gain(v: f32) -> f32 {
    finite_clamp(v, 1.0, 0.0, 3.0)
}

fn gaze_from_udp_blendshapes(f: &RawFaceFrame, cfg: &EyeTuningConfig) -> GazeTriplet {
    let yaw_gain = gaze_gain(cfg.yaw_gain);
    let pitch_gain = gaze_gain(cfg.pitch_gain);
    let mut lx = (f.get(PicoChannel::EyeLookInL) - f.get(PicoChannel::EyeLookOutL)) * yaw_gain;
    let mut ly = (f.get(PicoChannel::EyeLookUpL) - f.get(PicoChannel::EyeLookDownL)) * pitch_gain;
    let mut rx = (f.get(PicoChannel::EyeLookOutR) - f.get(PicoChannel::EyeLookInR)) * yaw_gain;
    let mut ry = (f.get(PicoChannel::EyeLookUpR) - f.get(PicoChannel::EyeLookDownR)) * pitch_gain;
    if cfg.invert_x {
        lx = -lx;
        rx = -rx;
    }
    if cfg.invert_y {
        ly = -ly;
        ry = -ry;
    }
    let left = Vec2::new(lx, ly).clamp_unit();
    let right = Vec2::new(rx, ry).clamp_unit();
    let combined = Vec2::new(0.5 * (left.x + right.x), 0.5 * (left.y + right.y));
    GazeTriplet {
        left,
        right,
        combined,
    }
}

fn apply_sync_and_convergence(mut g: GazeTriplet, cfg: &EyeTuningConfig) -> GazeTriplet {
    let mid_x = 0.5 * (g.left.x + g.right.x);
    let half_diff_x = 0.5 * (g.left.x - g.right.x) * cfg.convergence_gain.clamp(0.0, 2.0);
    g.left.x = (mid_x + half_diff_x).clamp(-1.0, 1.0);
    g.right.x = (mid_x - half_diff_x).clamp(-1.0, 1.0);

    match cfg.sync_mode {
        GazeSyncMode::Independent => g,
        GazeSyncMode::Hard => GazeTriplet {
            left: g.combined,
            right: g.combined,
            combined: g.combined,
        },
        GazeSyncMode::Soft => {
            let blend = cfg.soft_sync_blend.clamp(0.0, 1.0);
            GazeTriplet {
                left: g.combined.lerp(g.left, blend).clamp_unit(),
                right: g.combined.lerp(g.right, blend).clamp_unit(),
                combined: g.combined,
            }
        }
    }
}

#[inline]
fn vec3_to_yaw_pitch(v: Vec3) -> (f32, f32, bool) {
    let len = v.length();
    if !v.is_finite() || len < 1e-4 {
        return (0.0, 0.0, false);
    }
    let nx = v.x / len;
    let ny = v.y / len;
    let nz = v.z / len;
    let yaw = nx.atan2(-nz);
    let pitch = ny.atan2((nx * nx + nz * nz).sqrt());
    (yaw, pitch, true)
}

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
