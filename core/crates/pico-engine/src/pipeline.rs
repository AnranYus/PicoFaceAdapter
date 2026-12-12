use pico_protocol::channels::PicoChannel;
use pico_protocol::eye::RawEyeFrame;
use pico_protocol::udp_face::RawFaceFrame;

use crate::config::ProfileConfig;
use crate::curve::apply_transfer;
use crate::eye::{EyeOutput, EyeProcessor};
use crate::filter::OneEuroBank;
use crate::finite_clamp;
use crate::ue::{UeFrame, UnifiedExpression as U, UE_SPECS};

#[derive(Debug, Clone, Default)]
pub struct ProcessedFrame {
    pub timestamp_ns: i64,
    pub raw_ue: UeFrame,
    pub tuned_ue: UeFrame,
    pub eye: EyeOutput,
}

#[derive(Debug, Default)]
pub struct TrackingPipeline {
    eye_proc: EyeProcessor,
    filters: OneEuroBank,
    last_ts_ns: Option<i64>,
}

impl TrackingPipeline {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn eye_processor_mut(&mut self) -> &mut EyeProcessor {
        &mut self.eye_proc
    }

    pub fn eye_processor(&self) -> &EyeProcessor {
        &self.eye_proc
    }

    pub fn reset_filters(&mut self) {
        self.filters.reset_all();
    }

    pub fn process(
        &mut self,
        face: Option<&RawFaceFrame>,
        eye: Option<&RawEyeFrame>,
        profile: &ProfileConfig,
        now_ns: i64,
    ) -> (ProcessedFrame, Option<(f32, f32)>) {
        let dt_secs = match self.last_ts_ns {
            Some(prev) if now_ns > prev => ((now_ns - prev) as f32 / 1e9).clamp(1e-4, 0.25),
            _ => 1.0 / 90.0,
        };
        self.last_ts_ns = Some(now_ns);

        let (eye_out, cal_done) = self
            .eye_proc
            .process(face, eye, &profile.eye_tuning, dt_secs);

        let raw_ue = build_raw_ue(face, &eye_out);
        let mut tuned_ue = UeFrame::default();

        for spec in &UE_SPECS {
            let eff = profile.resolve_effective_tuning(spec);
            let raw_val = raw_ue.values[spec.id];
            let shaped = apply_transfer(raw_val, &eff, spec.bipolar);
            let smoothed = self
                .filters
                .filter_channel(spec.id, shaped, dt_secs, &eff.smoothing);
            tuned_ue.values[spec.id] = finite_clamp(smoothed, 0.0, eff.clamp_min, eff.clamp_max);
        }

        let frame = ProcessedFrame {
            timestamp_ns: now_ns,
            raw_ue,
            tuned_ue,
            eye: eye_out,
        };
        (frame, cal_done)
    }
}

fn build_raw_ue(face: Option<&RawFaceFrame>, eye: &EyeOutput) -> UeFrame {
    let mut ue = UeFrame::default();

    ue.set(U::EyeLeftX, eye.left_x);
    ue.set(U::EyeLeftY, eye.left_y);
    ue.set(U::EyeRightX, eye.right_x);
    ue.set(U::EyeRightY, eye.right_y);
    ue.set(U::PupilDilation, eye.pupil_norm);
    ue.set(U::EyeClosedLeft, eye.left_closed);
    ue.set(U::EyeClosedRight, eye.right_closed);

    let Some(f) = face else {
        return ue;
    };

    let g = |ch: PicoChannel| f.get(ch).clamp(0.0, 1.0);

    ue.set(U::EyeWideLeft, g(PicoChannel::EyeWideL));
    ue.set(U::EyeWideRight, g(PicoChannel::EyeWideR));
    ue.set(U::EyeSquintLeft, g(PicoChannel::EyeSquintL));
    ue.set(U::EyeSquintRight, g(PicoChannel::EyeSquintR));

    let brow_inner = g(PicoChannel::BrowInnerUp);
    ue.set(U::BrowInnerUpLeft, brow_inner);
    ue.set(U::BrowInnerUpRight, brow_inner);
    ue.set(U::BrowOuterUpLeft, g(PicoChannel::BrowOuterUpL));
    ue.set(U::BrowOuterUpRight, g(PicoChannel::BrowOuterUpR));
    ue.set(U::BrowLowererLeft, g(PicoChannel::BrowDownL));
    ue.set(U::BrowLowererRight, g(PicoChannel::BrowDownR));

    ue.set(U::CheekSquintLeft, g(PicoChannel::CheekSquintL));
    ue.set(U::CheekSquintRight, g(PicoChannel::CheekSquintR));
    let puff = g(PicoChannel::CheekPuff);
    ue.set(U::CheekPuffLeft, puff);
    ue.set(U::CheekPuffRight, puff);
    ue.set(U::NoseSneerLeft, g(PicoChannel::NoseSneerL));
    ue.set(U::NoseSneerRight, g(PicoChannel::NoseSneerR));

    ue.set(U::JawOpen, g(PicoChannel::JawOpen));
    ue.set(U::JawForward, g(PicoChannel::JawForward));
    ue.set(U::JawLeft, g(PicoChannel::JawLeft));
    ue.set(U::JawRight, g(PicoChannel::JawRight));
    ue.set(U::MouthClosed, g(PicoChannel::MouthClose));

    ue.set(U::MouthLeft, g(PicoChannel::MouthLeft));
    ue.set(U::MouthRight, g(PicoChannel::MouthRight));
    ue.set(U::MouthSmileLeft, g(PicoChannel::MouthSmileL));
    ue.set(U::MouthSmileRight, g(PicoChannel::MouthSmileR));
    ue.set(U::MouthFrownLeft, g(PicoChannel::MouthFrownL));
    ue.set(U::MouthFrownRight, g(PicoChannel::MouthFrownR));
    ue.set(U::MouthDimpleLeft, g(PicoChannel::MouthDimpleL));
    ue.set(U::MouthDimpleRight, g(PicoChannel::MouthDimpleR));
    ue.set(U::MouthStretchLeft, g(PicoChannel::MouthStretchL));
    ue.set(U::MouthStretchRight, g(PicoChannel::MouthStretchR));
    ue.set(U::MouthPressLeft, g(PicoChannel::MouthPressL));
    ue.set(U::MouthPressRight, g(PicoChannel::MouthPressR));
    ue.set(U::MouthUpperUpLeft, g(PicoChannel::MouthUpperUpL));
    ue.set(U::MouthUpperUpRight, g(PicoChannel::MouthUpperUpR));
    ue.set(U::MouthLowerDownLeft, g(PicoChannel::MouthLowerDownL));
    ue.set(U::MouthLowerDownRight, g(PicoChannel::MouthLowerDownR));
    ue.set(U::MouthRaiserUpper, g(PicoChannel::MouthShrugUpper));
    ue.set(U::MouthRaiserLower, g(PicoChannel::MouthShrugLower));
    ue.set(U::LipSuckUpper, g(PicoChannel::MouthRollUpper));
    ue.set(U::LipSuckLower, g(PicoChannel::MouthRollLower));
    ue.set(U::LipFunnel, g(PicoChannel::MouthFunnel));
    ue.set(U::LipPucker, g(PicoChannel::MouthPucker));

    ue.set(U::TongueOut, g(PicoChannel::TongueOut));

    ue
}
