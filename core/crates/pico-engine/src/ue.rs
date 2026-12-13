use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum FaceRegion {
    Eyes = 0,
    Brows = 1,
    Cheeks = 2,
    Nose = 3,
    Mouth = 4,
    Jaw = 5,
    Tongue = 6,
}

impl FaceRegion {
    pub const ALL: [FaceRegion; 7] = [
        FaceRegion::Eyes,
        FaceRegion::Brows,
        FaceRegion::Cheeks,
        FaceRegion::Nose,
        FaceRegion::Mouth,
        FaceRegion::Jaw,
        FaceRegion::Tongue,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UeSpec {
    pub id: usize,
    pub name: &'static str,
    pub osc_v2_name: &'static str,
    pub region: FaceRegion,
    pub bipolar: bool,
    pub symmetry_pair: Option<UnifiedExpression>,
}

macro_rules! define_unified_expressions {
    ($(($idx:expr, $variant:ident, $osc:expr, $region:ident, $bipolar:expr, $pair:expr)),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(usize)]
        pub enum UnifiedExpression {
            $($variant = $idx,)*
        }

        pub const UE_COUNT: usize = 0 $(+ { let _ = $idx; 1 })*;

        pub const UE_SPECS: [UeSpec; UE_COUNT] = [
            $(
                UeSpec {
                    id: $idx,
                    name: stringify!($variant),
                    osc_v2_name: $osc,
                    region: FaceRegion::$region,
                    bipolar: $bipolar,
                    symmetry_pair: $pair,
                },
            )*
        ];

        impl UnifiedExpression {
            #[inline]
            pub const fn id(self) -> usize {
                self as usize
            }

            #[inline]
            pub const fn spec(self) -> &'static UeSpec {
                &UE_SPECS[self as usize]
            }

            pub const fn from_id(id: usize) -> Option<Self> {
                match id {
                    $($idx => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

use UnifiedExpression as U;

define_unified_expressions! {
    (0,  EyeLeftX,           "EyeLeftX",           Eyes,   true,  Some(U::EyeRightX)),
    (1,  EyeLeftY,           "EyeLeftY",           Eyes,   true,  Some(U::EyeRightY)),
    (2,  EyeRightX,          "EyeRightX",          Eyes,   true,  Some(U::EyeLeftX)),
    (3,  EyeRightY,          "EyeRightY",          Eyes,   true,  Some(U::EyeLeftY)),
    (4,  PupilDilation,      "PupilDilation",      Eyes,   false, None),
    (5,  EyeClosedLeft,      "EyeClosedLeft",      Eyes,   false, Some(U::EyeClosedRight)),
    (6,  EyeClosedRight,     "EyeClosedRight",     Eyes,   false, Some(U::EyeClosedLeft)),
    (7,  EyeWideLeft,        "EyeWideLeft",        Eyes,   false, Some(U::EyeWideRight)),
    (8,  EyeWideRight,       "EyeWideRight",       Eyes,   false, Some(U::EyeWideLeft)),
    (9,  EyeSquintLeft,      "EyeSquintLeft",      Eyes,   false, Some(U::EyeSquintRight)),
    (10, EyeSquintRight,     "EyeSquintRight",     Eyes,   false, Some(U::EyeSquintLeft)),

    (11, BrowInnerUpLeft,    "BrowInnerUpLeft",    Brows,  false, Some(U::BrowInnerUpRight)),
    (12, BrowInnerUpRight,   "BrowInnerUpRight",   Brows,  false, Some(U::BrowInnerUpLeft)),
    (13, BrowOuterUpLeft,    "BrowOuterUpLeft",    Brows,  false, Some(U::BrowOuterUpRight)),
    (14, BrowOuterUpRight,   "BrowOuterUpRight",   Brows,  false, Some(U::BrowOuterUpLeft)),
    (15, BrowLowererLeft,    "BrowLowererLeft",    Brows,  false, Some(U::BrowLowererRight)),
    (16, BrowLowererRight,   "BrowLowererRight",   Brows,  false, Some(U::BrowLowererLeft)),

    (17, CheekSquintLeft,    "CheekSquintLeft",    Cheeks, false, Some(U::CheekSquintRight)),
    (18, CheekSquintRight,   "CheekSquintRight",   Cheeks, false, Some(U::CheekSquintLeft)),
    (19, CheekPuffLeft,      "CheekPuffLeft",      Cheeks, false, Some(U::CheekPuffRight)),
    (20, CheekPuffRight,     "CheekPuffRight",     Cheeks, false, Some(U::CheekPuffLeft)),

    (21, NoseSneerLeft,      "NoseSneerLeft",      Nose,   false, Some(U::NoseSneerRight)),
    (22, NoseSneerRight,     "NoseSneerRight",     Nose,   false, Some(U::NoseSneerLeft)),

    (23, JawOpen,            "JawOpen",            Jaw,    false, None),
    (24, JawForward,         "JawForward",         Jaw,    false, None),
    (25, JawLeft,            "JawLeft",            Jaw,    false, Some(U::JawRight)),
    (26, JawRight,           "JawRight",           Jaw,    false, Some(U::JawLeft)),
    (27, MouthClosed,        "MouthClosed",        Jaw,    false, None),

    (28, MouthLeft,          "MouthLeft",          Mouth,  false, Some(U::MouthRight)),
    (29, MouthRight,         "MouthRight",         Mouth,  false, Some(U::MouthLeft)),
    (30, MouthSmileLeft,     "MouthSmileLeft",     Mouth,  false, Some(U::MouthSmileRight)),
    (31, MouthSmileRight,    "MouthSmileRight",    Mouth,  false, Some(U::MouthSmileLeft)),
    (32, MouthFrownLeft,     "MouthFrownLeft",     Mouth,  false, Some(U::MouthFrownRight)),
    (33, MouthFrownRight,    "MouthFrownRight",    Mouth,  false, Some(U::MouthFrownLeft)),
    (34, MouthDimpleLeft,    "MouthDimpleLeft",    Mouth,  false, Some(U::MouthDimpleRight)),
    (35, MouthDimpleRight,   "MouthDimpleRight",   Mouth,  false, Some(U::MouthDimpleLeft)),
    (36, MouthStretchLeft,   "MouthStretchLeft",   Mouth,  false, Some(U::MouthStretchRight)),
    (37, MouthStretchRight,  "MouthStretchRight",  Mouth,  false, Some(U::MouthStretchLeft)),
    (38, MouthPressLeft,     "MouthPressLeft",     Mouth,  false, Some(U::MouthPressRight)),
    (39, MouthPressRight,    "MouthPressRight",    Mouth,  false, Some(U::MouthPressLeft)),
    (40, MouthUpperUpLeft,   "MouthUpperUpLeft",   Mouth,  false, Some(U::MouthUpperUpRight)),
    (41, MouthUpperUpRight,  "MouthUpperUpRight",  Mouth,  false, Some(U::MouthUpperUpLeft)),
    (42, MouthLowerDownLeft, "MouthLowerDownLeft", Mouth,  false, Some(U::MouthLowerDownRight)),
    (43, MouthLowerDownRight,"MouthLowerDownRight",Mouth,  false, Some(U::MouthLowerDownLeft)),
    (44, MouthRaiserUpper,   "MouthRaiserUpper",   Mouth,  false, None),
    (45, MouthRaiserLower,   "MouthRaiserLower",   Mouth,  false, None),
    (46, LipSuckUpper,       "LipSuckUpper",       Mouth,  false, None),
    (47, LipSuckLower,       "LipSuckLower",       Mouth,  false, None),
    (48, LipFunnel,          "LipFunnel",          Mouth,  false, None),
    (49, LipPucker,          "LipPucker",          Mouth,  false, None),

    (50, TongueOut,          "TongueOut",          Tongue, false, None),
}

#[derive(Debug, Clone)]
pub struct UeFrame {
    pub values: [f32; UE_COUNT],
}

impl Default for UeFrame {
    fn default() -> Self {
        Self {
            values: [0.0; UE_COUNT],
        }
    }
}

impl UeFrame {
    #[inline]
    pub fn get(&self, ch: UnifiedExpression) -> f32 {
        self.values[ch.id()]
    }

    #[inline]
    pub fn set(&mut self, ch: UnifiedExpression, val: f32) {
        self.values[ch.id()] = val;
    }

    pub fn eval_vrcft_param(&self, param_name: &str) -> Option<f32> {
        let g = |u: UnifiedExpression| self.get(u);
        let avg = |a: UnifiedExpression, b: UnifiedExpression| 0.5 * (g(a) + g(b));

        let val = match param_name {
            "EyeLeftX" => g(U::EyeLeftX),
            "EyeLeftY" => g(U::EyeLeftY),
            "EyeRightX" => g(U::EyeRightX),
            "EyeRightY" => g(U::EyeRightY),
            "EyeX" => avg(U::EyeLeftX, U::EyeRightX),
            "EyeY" => avg(U::EyeLeftY, U::EyeRightY),

            "PupilDilation" | "EyeDilation" | "EyePupilDilation" => g(U::PupilDilation),

            "EyeClosedLeft" => g(U::EyeClosedLeft),
            "EyeClosedRight" => g(U::EyeClosedRight),
            "EyeClosed" => avg(U::EyeClosedLeft, U::EyeClosedRight),
            "EyeLidLeft" => (1.0 - g(U::EyeClosedLeft)).clamp(0.0, 1.0),
            "EyeLidRight" => (1.0 - g(U::EyeClosedRight)).clamp(0.0, 1.0),
            "EyeLid" => (1.0 - avg(U::EyeClosedLeft, U::EyeClosedRight)).clamp(0.0, 1.0),
            "EyeWideLeft" => g(U::EyeWideLeft),
            "EyeWideRight" => g(U::EyeWideRight),
            "EyeWide" => avg(U::EyeWideLeft, U::EyeWideRight),
            "EyeSquintLeft" => g(U::EyeSquintLeft),
            "EyeSquintRight" => g(U::EyeSquintRight),
            "EyeSquint" => avg(U::EyeSquintLeft, U::EyeSquintRight),
            "EyeLidExpandedLeft" => expanded_lid(g(U::EyeClosedLeft), g(U::EyeWideLeft)),
            "EyeLidExpandedRight" => expanded_lid(g(U::EyeClosedRight), g(U::EyeWideRight)),
            "EyeLidExpanded" => {
                0.5 * (expanded_lid(g(U::EyeClosedLeft), g(U::EyeWideLeft))
                    + expanded_lid(g(U::EyeClosedRight), g(U::EyeWideRight)))
            }
            "EyeLidExpandedSqueezeLeft" => {
                expanded_squeeze_lid(g(U::EyeClosedLeft), g(U::EyeWideLeft), g(U::EyeSquintLeft))
            }
            "EyeLidExpandedSqueezeRight" => expanded_squeeze_lid(
                g(U::EyeClosedRight),
                g(U::EyeWideRight),
                g(U::EyeSquintRight),
            ),
            "EyeLidExpandedSqueeze" => {
                0.5 * (expanded_squeeze_lid(
                    g(U::EyeClosedLeft),
                    g(U::EyeWideLeft),
                    g(U::EyeSquintLeft),
                ) + expanded_squeeze_lid(
                    g(U::EyeClosedRight),
                    g(U::EyeWideRight),
                    g(U::EyeSquintRight),
                ))
            }

            "BrowInnerUpLeft" => g(U::BrowInnerUpLeft),
            "BrowInnerUpRight" => g(U::BrowInnerUpRight),
            "BrowInnerUp" => avg(U::BrowInnerUpLeft, U::BrowInnerUpRight),
            "BrowOuterUpLeft" => g(U::BrowOuterUpLeft),
            "BrowOuterUpRight" => g(U::BrowOuterUpRight),
            "BrowOuterUp" => avg(U::BrowOuterUpLeft, U::BrowOuterUpRight),
            "BrowLowererLeft" | "BrowDownLeft" | "BrowPinchLeft" => g(U::BrowLowererLeft),
            "BrowLowererRight" | "BrowDownRight" | "BrowPinchRight" => g(U::BrowLowererRight),
            "BrowLowerer" | "BrowDown" => avg(U::BrowLowererLeft, U::BrowLowererRight),
            "BrowUpLeft" => 0.5 * (g(U::BrowInnerUpLeft) + g(U::BrowOuterUpLeft)),
            "BrowUpRight" => 0.5 * (g(U::BrowInnerUpRight) + g(U::BrowOuterUpRight)),
            "BrowExpressionLeft" => (0.5 * (g(U::BrowInnerUpLeft) + g(U::BrowOuterUpLeft))
                - g(U::BrowLowererLeft))
            .clamp(-1.0, 1.0),
            "BrowExpressionRight" => (0.5 * (g(U::BrowInnerUpRight) + g(U::BrowOuterUpRight))
                - g(U::BrowLowererRight))
            .clamp(-1.0, 1.0),
            "BrowExpression" => {
                let l =
                    0.5 * (g(U::BrowInnerUpLeft) + g(U::BrowOuterUpLeft)) - g(U::BrowLowererLeft);
                let r = 0.5 * (g(U::BrowInnerUpRight) + g(U::BrowOuterUpRight))
                    - g(U::BrowLowererRight);
                (0.5 * (l + r)).clamp(-1.0, 1.0)
            }

            "CheekSquintLeft" => g(U::CheekSquintLeft),
            "CheekSquintRight" => g(U::CheekSquintRight),
            "CheekSquint" => avg(U::CheekSquintLeft, U::CheekSquintRight),
            "CheekPuffLeft" | "CheekPuffSuckLeft" => g(U::CheekPuffLeft),
            "CheekPuffRight" | "CheekPuffSuckRight" => g(U::CheekPuffRight),
            "CheekPuff" | "CheekPuffSuck" => avg(U::CheekPuffLeft, U::CheekPuffRight),
            "NoseSneerLeft" => g(U::NoseSneerLeft),
            "NoseSneerRight" => g(U::NoseSneerRight),
            "NoseSneer" => avg(U::NoseSneerLeft, U::NoseSneerRight),

            "JawOpen" => g(U::JawOpen),
            "JawForward" | "JawZ" => g(U::JawForward),
            "JawLeft" => g(U::JawLeft),
            "JawRight" => g(U::JawRight),
            "JawX" => (g(U::JawRight) - g(U::JawLeft)).clamp(-1.0, 1.0),
            "MouthClosed" | "MouthClose" => g(U::MouthClosed),
            "JawOpenClosed" => (g(U::JawOpen) - g(U::MouthClosed)).clamp(-1.0, 1.0),

            "MouthLeft" | "MouthUpperLeft" | "MouthLowerLeft" => g(U::MouthLeft),
            "MouthRight" | "MouthUpperRight" | "MouthLowerRight" => g(U::MouthRight),
            "MouthX" | "MouthUpperX" | "MouthLowerX" => {
                (g(U::MouthRight) - g(U::MouthLeft)).clamp(-1.0, 1.0)
            }
            "MouthSmileLeft" | "MouthCornerPullLeft" | "MouthCornerSlantLeft" => {
                g(U::MouthSmileLeft)
            }
            "MouthSmileRight" | "MouthCornerPullRight" | "MouthCornerSlantRight" => {
                g(U::MouthSmileRight)
            }
            "MouthFrownLeft" => g(U::MouthFrownLeft),
            "MouthFrownRight" => g(U::MouthFrownRight),
            "SmileSadLeft" | "SmileFrownLeft" => {
                (g(U::MouthSmileLeft) - g(U::MouthFrownLeft)).clamp(-1.0, 1.0)
            }
            "SmileSadRight" | "SmileFrownRight" => {
                (g(U::MouthSmileRight) - g(U::MouthFrownRight)).clamp(-1.0, 1.0)
            }
            "MouthDimpleLeft" => g(U::MouthDimpleLeft),
            "MouthDimpleRight" => g(U::MouthDimpleRight),
            "MouthStretchLeft" | "MouthStretchTightenerLeft" => g(U::MouthStretchLeft),
            "MouthStretchRight" | "MouthStretchTightenerRight" => g(U::MouthStretchRight),
            "MouthPressLeft" => g(U::MouthPressLeft),
            "MouthPressRight" => g(U::MouthPressRight),
            "MouthPress" => avg(U::MouthPressLeft, U::MouthPressRight),
            "MouthUpperUpLeft" | "MouthUpperDeepenLeft" => g(U::MouthUpperUpLeft),
            "MouthUpperUpRight" | "MouthUpperDeepenRight" => g(U::MouthUpperUpRight),
            "MouthUpperUp" => avg(U::MouthUpperUpLeft, U::MouthUpperUpRight),
            "MouthLowerDownLeft" => g(U::MouthLowerDownLeft),
            "MouthLowerDownRight" => g(U::MouthLowerDownRight),
            "MouthLowerDown" => avg(U::MouthLowerDownLeft, U::MouthLowerDownRight),
            "MouthRaiserUpper" | "MouthShrugUpper" => g(U::MouthRaiserUpper),
            "MouthRaiserLower" | "MouthShrugLower" => g(U::MouthRaiserLower),
            "LipSuckUpper" | "MouthRollUpper" | "LipSuckUpperLeft" | "LipSuckUpperRight" => {
                g(U::LipSuckUpper)
            }
            "LipSuckLower" | "MouthRollLower" | "LipSuckLowerLeft" | "LipSuckLowerRight" => {
                g(U::LipSuckLower)
            }
            "LipSuck" => avg(U::LipSuckUpper, U::LipSuckLower),
            "LipFunnel"
            | "LipFunnelUpper"
            | "LipFunnelLower"
            | "LipFunnelUpperLeft"
            | "LipFunnelUpperRight"
            | "LipFunnelLowerLeft"
            | "LipFunnelLowerRight" => g(U::LipFunnel),
            "LipPucker"
            | "LipPuckerUpper"
            | "LipPuckerLower"
            | "LipPuckerUpperLeft"
            | "LipPuckerUpperRight"
            | "LipPuckerLowerLeft"
            | "LipPuckerLowerRight" => g(U::LipPucker),
            "LipFunnelPucker" => (g(U::LipFunnel) - g(U::LipPucker)).clamp(-1.0, 1.0),

            "TongueOut" => g(U::TongueOut),

            _ => return None,
        };
        Some(val)
    }

    pub fn vrcft_param_sources(param_name: &str) -> Vec<UnifiedExpression> {
        const BASELINES: [f32; 3] = [0.0, 0.2, 0.97];
        let mut sources = Vec::new();
        for spec in UE_SPECS.iter() {
            let Some(ch) = UnifiedExpression::from_id(spec.id) else {
                continue;
            };
            let probes: &[f32] = if spec.bipolar { &[0.6, -0.6] } else { &[0.6] };
            let affects = BASELINES.iter().any(|&base| {
                let mut frame = UeFrame {
                    values: [base; UE_COUNT],
                };
                let Some(reference) = frame.eval_vrcft_param(param_name) else {
                    return false;
                };
                probes.iter().any(|&probe| {
                    frame.set(ch, probe);
                    frame
                        .eval_vrcft_param(param_name)
                        .is_some_and(|v| (v - reference).abs() > 1e-6)
                })
            });
            if affects {
                sources.push(ch);
            }
        }
        sources
    }

    pub fn is_vrcft_param_signed(param_name: &str) -> bool {
        matches!(
            param_name,
            "EyeLeftX"
                | "EyeLeftY"
                | "EyeRightX"
                | "EyeRightY"
                | "EyeX"
                | "EyeY"
                | "EyeLidExpandedSqueezeLeft"
                | "EyeLidExpandedSqueezeRight"
                | "EyeLidExpandedSqueeze"
                | "BrowExpressionLeft"
                | "BrowExpressionRight"
                | "BrowExpression"
                | "JawX"
                | "JawOpenClosed"
                | "MouthX"
                | "MouthUpperX"
                | "MouthLowerX"
                | "SmileSadLeft"
                | "SmileSadRight"
                | "SmileFrownLeft"
                | "SmileFrownRight"
                | "LipFunnelPucker"
                | "CheekPuffSuckLeft"
                | "CheekPuffSuckRight"
                | "CheekPuffSuck"
        )
    }
}

#[inline]
fn expanded_lid(closed: f32, wide: f32) -> f32 {
    let open = (1.0 - closed).clamp(0.0, 1.0);
    if open >= 0.99 {
        (0.75 + 0.25 * wide.clamp(0.0, 1.0)).clamp(0.0, 1.0)
    } else {
        (0.75 * open).clamp(0.0, 0.75)
    }
}

#[inline]
fn expanded_squeeze_lid(closed: f32, wide: f32, squint: f32) -> f32 {
    let open = (1.0 - closed).clamp(0.0, 1.0);
    if open <= 0.05 {
        -(squint.clamp(0.0, 1.0))
    } else {
        expanded_lid(closed, wide)
    }
}
