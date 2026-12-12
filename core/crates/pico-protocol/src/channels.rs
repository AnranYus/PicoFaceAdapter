use crate::constants::PICO_CHANNEL_COUNT;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PicoChannelSpec {
    pub index: usize,
    pub name: &'static str,
    pub is_viseme: bool,
}

macro_rules! define_pico_channels {
    ($(($idx:expr, $variant:ident, $name:expr, $viseme:expr)),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(usize)]
        pub enum PicoChannel {
            $($variant = $idx,)*
        }

        pub const PICO_CHANNELS: [PicoChannelSpec; PICO_CHANNEL_COUNT] = [
            $(PicoChannelSpec { index: $idx, name: $name, is_viseme: $viseme },)*
        ];

        impl PicoChannel {
            #[inline]
            pub const fn index(self) -> usize {
                self as usize
            }

            #[inline]
            pub const fn name(self) -> &'static str {
                PICO_CHANNELS[self as usize].name
            }

            #[inline]
            pub const fn is_viseme(self) -> bool {
                PICO_CHANNELS[self as usize].is_viseme
            }
        }
    };
}

define_pico_channels! {
    (0,  EyeLookDownL,    "EyeLookDown_L",    false),
    (1,  NoseSneerL,      "NoseSneer_L",      false),
    (2,  EyeLookInL,      "EyeLookIn_L",      false),
    (3,  BrowInnerUp,     "BrowInnerUp",      false),
    (4,  BrowDownR,       "BrowDown_R",       false),
    (5,  MouthClose,      "MouthClose",       false),
    (6,  MouthLowerDownR, "MouthLowerDown_R", false),
    (7,  JawOpen,         "JawOpen",          false),
    (8,  MouthUpperUpR,   "MouthUpperUp_R",   false),
    (9,  MouthShrugUpper, "MouthShrugUpper",  false),
    (10, MouthFunnel,     "MouthFunnel",      false),
    (11, EyeLookInR,      "EyeLookIn_R",      false),
    (12, EyeLookDownR,    "EyeLookDown_R",    false),
    (13, NoseSneerR,      "NoseSneer_R",      false),
    (14, MouthRollUpper,  "MouthRollUpper",   false),
    (15, JawRight,        "JawRight",         false),
    (16, BrowDownL,       "BrowDown_L",       false),
    (17, MouthShrugLower, "MouthShrugLower",  false),
    (18, MouthRollLower,  "MouthRollLower",   false),
    (19, MouthSmileL,     "MouthSmile_L",     false),
    (20, MouthPressL,     "MouthPress_L",     false),
    (21, MouthSmileR,     "MouthSmile_R",     false),
    (22, MouthPressR,     "MouthPress_R",     false),
    (23, MouthDimpleR,    "MouthDimple_R",    false),
    (24, MouthLeft,       "MouthLeft",        false),
    (25, JawForward,      "JawForward",       false),
    (26, EyeSquintL,      "EyeSquint_L",      false),
    (27, MouthFrownL,     "MouthFrown_L",     false),
    (28, EyeBlinkL,       "EyeBlink_L",       false),
    (29, CheekSquintL,    "CheekSquint_L",    false),
    (30, BrowOuterUpL,    "BrowOuterUp_L",    false),
    (31, EyeLookUpL,      "EyeLookUp_L",      false),
    (32, JawLeft,         "JawLeft",          false),
    (33, MouthStretchL,   "MouthStretch_L",   false),
    (34, MouthPucker,     "MouthPucker",      false),
    (35, EyeLookUpR,      "EyeLookUp_R",      false),
    (36, BrowOuterUpR,    "BrowOuterUp_R",    false),
    (37, CheekSquintR,    "CheekSquint_R",    false),
    (38, EyeBlinkR,       "EyeBlink_R",       false),
    (39, MouthUpperUpL,   "MouthUpperUp_L",   false),
    (40, MouthFrownR,     "MouthFrown_R",     false),
    (41, EyeSquintR,      "EyeSquint_R",      false),
    (42, MouthStretchR,   "MouthStretch_R",   false),
    (43, CheekPuff,       "CheekPuff",        false),
    (44, EyeLookOutL,     "EyeLookOut_L",     false),
    (45, EyeLookOutR,     "EyeLookOut_R",     false),
    (46, EyeWideR,        "EyeWide_R",        false),
    (47, EyeWideL,        "EyeWide_L",        false),
    (48, MouthRight,      "MouthRight",       false),
    (49, MouthDimpleL,    "MouthDimple_L",    false),
    (50, MouthLowerDownL, "MouthLowerDown_L", false),
    (51, TongueOut,       "TongueOut",        false),
    (52, VisemePP,        "PP",               true),
    (53, VisemeCH,        "CH",               true),
    (54, VisemeSmallO,    "o",                true),
    (55, VisemeBigO,      "O",                true),
    (56, VisemeBigI,      "I",                true),
    (57, VisemeSmallU,    "u",                true),
    (58, VisemeRR,        "RR",               true),
    (59, VisemeXX,        "XX",               true),
    (60, VisemeAA,        "aa",               true),
    (61, VisemeSmallI,    "i",                true),
    (62, VisemeFF,        "FF",               true),
    (63, VisemeBigU,      "U",                true),
    (64, VisemeTH,        "TH",               true),
    (65, VisemeKK,        "kk",               true),
    (66, VisemeSS,        "SS",               true),
    (67, VisemeSmallE,    "e",                true),
    (68, VisemeDD,        "DD",               true),
    (69, VisemeBigE,      "E",                true),
    (70, VisemeNN,        "nn",               true),
    (71, VisemeSil,       "sil",              true),
}
