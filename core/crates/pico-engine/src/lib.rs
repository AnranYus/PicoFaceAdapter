pub mod config;
pub mod curve;
pub mod eye;
pub mod filter;
pub mod pipeline;
pub mod ue;

#[inline]
pub(crate) fn finite_clamp(v: f32, fallback: f32, lo: f32, hi: f32) -> f32 {
    (if v.is_finite() { v } else { fallback }).clamp(lo, hi)
}

#[cfg(test)]
mod tests {
    use pico_protocol::channels::PicoChannel;
    use pico_protocol::eye::{RawEyeFrame, Vec3};
    use pico_protocol::udp_face::RawFaceFrame;

    use crate::config::{
        CurveConfig, CurveType, GazeSyncMode, OneEuroConfig, ProfileConfig, PupilMappingMode,
        TuningLayer,
    };
    use crate::curve::apply_transfer;
    use crate::pipeline::TrackingPipeline;
    use crate::ue::{FaceRegion, UnifiedExpression as U, UE_SPECS};

    #[test]
    fn ue_spec_symmetry_is_bidirectional() {
        for spec in &UE_SPECS {
            assert_eq!(spec.id, UE_SPECS[spec.id].id);
            if let Some(pair) = spec.symmetry_pair {
                assert_eq!(
                    pair.spec().symmetry_pair,
                    Some(U::from_id(spec.id).unwrap()),
                    "asymmetric pair on {}",
                    spec.name
                );
            }
        }
    }

    #[test]
    fn three_tier_inheritance_and_symmetry_link() {
        let mut prof = ProfileConfig::default();
        prof.global_tuning.gain = 1.0;

        let mouth_region = TuningLayer {
            override_enabled: true,
            gain: 1.5,
            ..Default::default()
        };
        prof.region_tunings.insert(FaceRegion::Mouth, mouth_region);

        let eff_smile = prof.resolve_effective_tuning(U::MouthSmileLeft.spec());
        assert!((eff_smile.gain - 1.5).abs() < 1e-6);

        let ch = TuningLayer {
            override_enabled: true,
            gain: 2.0,
            ..Default::default()
        };
        prof.set_channel_tuning(U::MouthSmileLeft.id() as u32, ch);

        assert!((prof.resolve_effective_tuning(U::MouthSmileLeft.spec()).gain - 2.0).abs() < 1e-6);
        assert!(
            (prof
                .resolve_effective_tuning(U::MouthSmileRight.spec())
                .gain
                - 2.0)
                .abs()
                < 1e-6
        );

        let inherited = TuningLayer {
            override_enabled: false,
            ..Default::default()
        };
        prof.set_channel_tuning(U::MouthSmileLeft.id() as u32, inherited);
        assert!(prof.channel_tunings.is_empty());
    }

    #[test]
    fn transfer_function_deadzone_and_bipolar_gamma() {
        let mut prof = ProfileConfig::default();
        prof.global_tuning.deadzone = 0.2;
        prof.global_tuning.curve = CurveConfig {
            curve_type: CurveType::Gamma,
            gamma: 2.0,
            s_strength: 0.0,
        };
        prof.global_tuning.gain = 1.0;
        let eff = prof.resolve_effective_tuning(U::EyeLeftX.spec());

        assert_eq!(apply_transfer(0.15, &eff, true), 0.0);
        assert_eq!(apply_transfer(-0.15, &eff, true), 0.0);
        assert!((apply_transfer(0.6, &eff, true) - 0.25).abs() < 1e-5);
        assert!((apply_transfer(-0.6, &eff, true) + 0.25).abs() < 1e-5);
    }

    #[test]
    fn blink_freeze_and_pupil_dropout_hold() {
        let mut pipe = TrackingPipeline::new();
        let mut prof = ProfileConfig::default();
        prof.global_tuning.smoothing = OneEuroConfig {
            enabled: false,
            ..Default::default()
        };
        prof.eye_tuning.sync_mode = GazeSyncMode::Independent;
        prof.eye_tuning.pupil_mode = PupilMappingMode::ManualRange;
        prof.eye_tuning.pupil_manual_min_mm = 2.0;
        prof.eye_tuning.pupil_manual_max_mm = 5.0;

        let mut face = RawFaceFrame::default();
        let mut eye = RawEyeFrame {
            has_pico: true,
            left_pose_status: 0x9a4,
            right_pose_status: 0x9a4,
            combined_pose_status: 0x603,
            left_gaze_vec: Vec3::new(0.3, 0.0, -0.9539),
            right_gaze_vec: Vec3::new(0.3, 0.0, -0.9539),
            combined_gaze_vec: Vec3::new(0.3, 0.0, -0.9539),
            left_openness: 1.0,
            right_openness: 1.0,
            left_pupil_mm: 3.5,
            right_pupil_mm: 3.5,
            ..Default::default()
        };

        let (f1, _) = pipe.process(Some(&face), Some(&eye), &prof, 1_000_000_000);
        assert!(f1.eye.left_x > 0.4);
        assert!((f1.eye.pupil_norm - 0.5).abs() < 1e-4);
        assert!(!f1.eye.blink_frozen);

        face.set(PicoChannel::EyeBlinkL, 1.0);
        face.set(PicoChannel::EyeBlinkR, 1.0);
        eye.left_openness = 0.0;
        eye.right_openness = 0.0;
        eye.left_pose_status = 0;
        eye.right_pose_status = 0;
        eye.combined_pose_status = 0;
        eye.left_pupil_mm = 0.0;
        eye.right_pupil_mm = 0.0;

        let (f2, _) = pipe.process(Some(&face), Some(&eye), &prof, 1_011_000_000);
        assert!(f2.eye.blink_frozen);
        assert!((f2.eye.left_x - f1.eye.left_x).abs() < 1e-4);
        assert!((f2.eye.pupil_norm - 0.5).abs() < 1e-4);
    }

    #[test]
    fn nan_tuning_values_never_panic_or_leak() {
        let mut prof = ProfileConfig::default();
        prof.global_tuning.clamp_min = f32::NAN;
        prof.global_tuning.clamp_max = f32::NAN;
        prof.global_tuning.gain = f32::NAN;
        prof.global_tuning.smoothing.min_cutoff = f32::NAN;
        prof.eye_tuning.blink_freeze_enter = f32::NAN;
        prof.eye_tuning.pupil_mode = PupilMappingMode::ManualRange;
        prof.eye_tuning.pupil_manual_min_mm = f32::NAN;

        let eff = prof.resolve_effective_tuning(U::JawOpen.spec());
        assert!(eff.clamp_min.is_finite() && eff.clamp_max >= eff.clamp_min);
        assert_eq!(eff.gain, 1.0);

        let mut face = RawFaceFrame::default();
        face.set(PicoChannel::JawOpen, 0.5);
        let mut pipe = TrackingPipeline::new();
        let (out, _) = pipe.process(Some(&face), None, &prof, 1_000_000_000);
        assert!(out.tuned_ue.values.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn single_nan_openness_does_not_poison_eyelids() {
        let mut prof = ProfileConfig::default();
        prof.eye_tuning.eyelid_mode = crate::config::EyelidSourceMode::NativeOnly;
        let face = RawFaceFrame::default();
        let mut eye = RawEyeFrame {
            has_pico: true,
            left_pose_status: 1,
            right_pose_status: 1,
            combined_pose_status: 1,
            left_gaze_vec: Vec3::new(0.0, 0.0, -1.0),
            right_gaze_vec: Vec3::new(0.0, 0.0, -1.0),
            combined_gaze_vec: Vec3::new(0.0, 0.0, -1.0),
            left_openness: 1.0,
            right_openness: 1.0,
            ..Default::default()
        };

        let mut pipe = TrackingPipeline::new();
        let mut t = 1_000_000_000i64;
        pipe.process(Some(&face), Some(&eye), &prof, t);
        eye.left_openness = f32::NAN;
        t += 11_111_111;
        pipe.process(Some(&face), Some(&eye), &prof, t);
        eye.left_openness = 1.0;
        let mut last = f32::NAN;
        for _ in 0..90 {
            t += 11_111_111;
            last = pipe
                .process(Some(&face), Some(&eye), &prof, t)
                .0
                .tuned_ue
                .get(U::EyeClosedLeft);
        }
        assert!(last.is_finite() && last.abs() < 0.05, "got {last}");
    }

    #[test]
    fn composite_vrcft_v2_parameters_derive_from_tuned_values() {
        let mut ue = crate::ue::UeFrame::default();
        ue.set(U::MouthSmileLeft, 0.8);
        ue.set(U::MouthFrownLeft, 0.2);
        ue.set(U::EyeClosedLeft, 0.0);
        ue.set(U::EyeWideLeft, 0.4);
        ue.set(U::JawRight, 0.6);
        ue.set(U::JawLeft, 0.1);

        assert!((ue.eval_vrcft_param("SmileSadLeft").unwrap() - 0.6).abs() < 1e-6);
        assert!((ue.eval_vrcft_param("EyeLidExpandedLeft").unwrap() - 0.85).abs() < 1e-6);
        assert!((ue.eval_vrcft_param("JawX").unwrap() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn vrcft_param_sources_cover_composites() {
        use crate::ue::UeFrame;

        assert_eq!(UeFrame::vrcft_param_sources("JawOpen"), vec![U::JawOpen]);
        assert_eq!(
            UeFrame::vrcft_param_sources("BrowExpressionLeft"),
            vec![U::BrowInnerUpLeft, U::BrowOuterUpLeft, U::BrowLowererLeft]
        );
        assert_eq!(
            UeFrame::vrcft_param_sources("EyeLidExpandedSqueezeRight"),
            vec![U::EyeClosedRight, U::EyeWideRight, U::EyeSquintRight]
        );
        assert_eq!(
            UeFrame::vrcft_param_sources("EyeX"),
            vec![U::EyeLeftX, U::EyeRightX]
        );
        assert_eq!(
            UeFrame::vrcft_param_sources("CheekPuffSuck"),
            vec![U::CheekPuffLeft, U::CheekPuffRight]
        );
        assert!(UeFrame::vrcft_param_sources("UnrelatedAvatarParam").is_empty());
    }
}
