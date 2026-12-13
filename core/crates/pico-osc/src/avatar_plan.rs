use std::collections::{BTreeMap, HashMap};

use pico_engine::ue::{UeFrame, UE_SPECS};
use rosc::{OscMessage, OscType};
use serde_json::Value;

const KNOWN_PREFIXES: [&str; 3] = [
    "/avatar/parameters/FT/v2/",
    "/avatar/parameters/v2/",
    "/avatar/parameters/",
];

const BIT_SUFFIXES: [(u8, &str); 5] = [(1, "1"), (2, "2"), (4, "4"), (8, "8"), (16, "16")];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamEncoding {
    Float {
        address: String,
    },
    BinaryBool {
        prefix: String,
        bits: Vec<(u8, String)>,
        negative_address: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct PlannedParam {
    pub ue_name: String,
    pub osc_prefix: String,
    pub encoding: ParamEncoding,
}

impl PlannedParam {
    pub fn is_binary_bool(&self) -> bool {
        matches!(self.encoding, ParamEncoding::BinaryBool { .. })
    }

    pub fn bit_width(&self) -> u32 {
        match &self.encoding {
            ParamEncoding::Float { .. } => 0,
            ParamEncoding::BinaryBool { bits, .. } => bits.len() as u32,
        }
    }

    pub fn has_negative(&self) -> bool {
        match &self.encoding {
            ParamEncoding::Float { .. } => false,
            ParamEncoding::BinaryBool {
                negative_address, ..
            } => negative_address.is_some(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct AvatarOscPlan {
    pub params: Vec<PlannedParam>,
}

impl AvatarOscPlan {
    pub fn from_oscquery_json(root: &Value, allow_binary_bool: bool) -> Self {
        Self::from_oscquery_json_with_leaf_count(root, allow_binary_bool).0
    }

    pub fn from_oscquery_json_with_leaf_count(
        root: &Value,
        allow_binary_bool: bool,
    ) -> (Self, usize) {
        let mut flat: HashMap<String, String> = HashMap::new();
        collect_oscquery_leaves(root, &mut flat);
        let leaf_count = flat.len();
        (
            Self::from_parameter_map(&flat, allow_binary_bool),
            leaf_count,
        )
    }

    pub fn from_parameter_map(
        params_map: &HashMap<String, String>,
        allow_binary_bool: bool,
    ) -> Self {
        struct Candidate {
            prefix: String,
            prefix_rank: usize,
            float_addr: Option<String>,
            bits: BTreeMap<u8, String>,
            neg_addr: Option<String>,
        }

        impl Candidate {
            fn new() -> Self {
                Self {
                    prefix: String::new(),
                    prefix_rank: usize::MAX,
                    float_addr: None,
                    bits: BTreeMap::new(),
                    neg_addr: None,
                }
            }

            fn claim(&mut self, rank: usize, prefix: &str) -> bool {
                if rank < self.prefix_rank {
                    *self = Self::new();
                    self.prefix = prefix.to_string();
                    self.prefix_rank = rank;
                }
                rank == self.prefix_rank
            }
        }

        fn claim<'a>(
            candidates: &'a mut BTreeMap<String, Candidate>,
            name: &str,
            rank: usize,
            prefix: &str,
        ) -> Option<&'a mut Candidate> {
            let entry = candidates
                .entry(name.to_string())
                .or_insert_with(Candidate::new);
            entry.claim(rank, prefix).then_some(entry)
        }

        let probe_frame = UeFrame::default();
        let mut candidates: BTreeMap<String, Candidate> = BTreeMap::new();

        for (full_path, osc_type) in params_map {
            let Some((rank, prefix, remainder)) = split_known_prefix(full_path) else {
                continue;
            };
            let is_float = osc_type.contains('f');
            let is_bool =
                osc_type.contains('T') || osc_type.contains('F') || osc_type.contains('b');

            if is_float && probe_frame.eval_vrcft_param(remainder).is_some() {
                if let Some(c) = claim(&mut candidates, remainder, rank, prefix) {
                    c.float_addr = Some(full_path.clone());
                }
                continue;
            }

            if allow_binary_bool && is_bool {
                if let Some(base) = remainder.strip_suffix("Negative") {
                    if probe_frame.eval_vrcft_param(base).is_some() {
                        if let Some(c) = claim(&mut candidates, base, rank, prefix) {
                            c.neg_addr = Some(full_path.clone());
                        }
                        continue;
                    }
                }
                for &(mask, suffix) in &BIT_SUFFIXES {
                    if let Some(base) = remainder.strip_suffix(suffix) {
                        if probe_frame.eval_vrcft_param(base).is_some() {
                            if let Some(c) = claim(&mut candidates, base, rank, prefix) {
                                c.bits.insert(mask, full_path.clone());
                            }
                            break;
                        }
                    }
                }
            }
        }

        let mut planned = Vec::with_capacity(candidates.len() * 2);
        for (ue_name, cand) in candidates {
            if let Some(addr) = cand.float_addr {
                planned.push(PlannedParam {
                    ue_name: ue_name.clone(),
                    osc_prefix: cand.prefix.clone(),
                    encoding: ParamEncoding::Float { address: addr },
                });
            }
            if !cand.bits.is_empty() {
                planned.push(PlannedParam {
                    ue_name,
                    osc_prefix: cand.prefix.clone(),
                    encoding: ParamEncoding::BinaryBool {
                        prefix: cand.prefix,
                        bits: cand.bits.into_iter().collect(),
                        negative_address: cand.neg_addr,
                    },
                });
            }
        }

        Self { params: planned }
    }

    pub fn default_v2_float_fallback() -> Self {
        let mut params: Vec<PlannedParam> = UE_SPECS
            .iter()
            .map(|s| PlannedParam {
                ue_name: s.osc_v2_name.to_string(),
                osc_prefix: "/avatar/parameters/FT/v2/".to_string(),
                encoding: ParamEncoding::Float {
                    address: format!("/avatar/parameters/FT/v2/{}", s.osc_v2_name),
                },
            })
            .collect();

        for extra in [
            "EyeX",
            "EyeY",
            "EyeLidLeft",
            "EyeLidRight",
            "EyeLidExpandedSqueezeLeft",
            "EyeLidExpandedSqueezeRight",
            "SmileSadLeft",
            "SmileSadRight",
            "BrowExpressionLeft",
            "BrowExpressionRight",
            "JawX",
            "MouthX",
        ] {
            params.push(PlannedParam {
                ue_name: extra.to_string(),
                osc_prefix: "/avatar/parameters/FT/v2/".to_string(),
                encoding: ParamEncoding::Float {
                    address: format!("/avatar/parameters/FT/v2/{extra}"),
                },
            });
        }
        Self { params }
    }

    pub fn driven_channel_ids(&self) -> Vec<u32> {
        let mut names: Vec<&str> = self.params.iter().map(|p| p.ue_name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        let mut ids: Vec<u32> = names
            .into_iter()
            .flat_map(UeFrame::vrcft_param_sources)
            .map(|u| u.id() as u32)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    pub fn counts(&self) -> (u32, u32) {
        let mut floats = 0u32;
        let mut binaries = 0u32;
        for p in &self.params {
            if p.is_binary_bool() {
                binaries += 1;
            } else {
                floats += 1;
            }
        }
        (floats, binaries)
    }
}

#[derive(Debug, Default)]
pub struct DiffOscEncoder {
    last_floats: HashMap<String, f32>,
    last_bools: HashMap<String, bool>,
    float_epsilon: f32,
}

impl DiffOscEncoder {
    pub fn new(float_epsilon: f32) -> Self {
        Self {
            last_floats: HashMap::new(),
            last_bools: HashMap::new(),
            float_epsilon: float_epsilon.max(1e-5),
        }
    }

    pub fn reset(&mut self) {
        self.last_floats.clear();
        self.last_bools.clear();
    }

    pub fn encode_frame(
        &mut self,
        plan: &AvatarOscPlan,
        frame: &UeFrame,
        force_full: bool,
        out: &mut Vec<OscMessage>,
    ) {
        for p in &plan.params {
            let Some(val) = frame.eval_vrcft_param(&p.ue_name) else {
                continue;
            };
            match &p.encoding {
                ParamEncoding::Float { address } => {
                    let send = force_full
                        || self
                            .last_floats
                            .get(address)
                            .map(|&prev| (prev - val).abs() >= self.float_epsilon)
                            .unwrap_or(true);
                    if send {
                        self.last_floats.insert(address.clone(), val);
                        out.push(OscMessage {
                            addr: address.clone(),
                            args: vec![OscType::Float(val)],
                        });
                    }
                }
                ParamEncoding::BinaryBool {
                    bits,
                    negative_address,
                    ..
                } => {
                    let (neg, quant) = quantize_binary(val, bits, negative_address.is_some());
                    if let Some(neg_addr) = negative_address {
                        self.emit_bool_if_changed(neg_addr, neg, force_full, out);
                    }
                    for (mask, addr) in bits {
                        let bit_on = (quant & (*mask as u32)) != 0;
                        self.emit_bool_if_changed(addr, bit_on, force_full, out);
                    }
                }
            }
        }
    }

    pub fn encode_vrc_native_eye(
        &mut self,
        left_x: f32,
        left_y: f32,
        right_x: f32,
        right_y: f32,
        avg_closed: f32,
        h_fov_deg: f32,
        v_fov_deg: f32,
        out: &mut Vec<OscMessage>,
    ) {
        let l_pitch = (-left_y * v_fov_deg).clamp(-89.0, 89.0);
        let l_yaw = (left_x * h_fov_deg).clamp(-89.0, 89.0);
        let r_pitch = (-right_y * v_fov_deg).clamp(-89.0, 89.0);
        let r_yaw = (right_x * h_fov_deg).clamp(-89.0, 89.0);

        out.push(OscMessage {
            addr: "/tracking/eye/LeftRightPitchYaw".to_string(),
            args: vec![
                OscType::Float(l_pitch),
                OscType::Float(l_yaw),
                OscType::Float(r_pitch),
                OscType::Float(r_yaw),
            ],
        });
        out.push(OscMessage {
            addr: "/tracking/eye/EyesClosedAmount".to_string(),
            args: vec![OscType::Float(avg_closed.clamp(0.0, 1.0))],
        });
    }

    fn emit_bool_if_changed(
        &mut self,
        addr: &str,
        value: bool,
        force_full: bool,
        out: &mut Vec<OscMessage>,
    ) {
        let send = force_full
            || self
                .last_bools
                .get(addr)
                .map(|&prev| prev != value)
                .unwrap_or(true);
        if send {
            self.last_bools.insert(addr.to_string(), value);
            out.push(OscMessage {
                addr: addr.to_string(),
                args: vec![OscType::Bool(value)],
            });
        }
    }
}

pub fn quantize_binary(value: f32, bits: &[(u8, String)], signed: bool) -> (bool, u32) {
    let max_mask: u32 = bits.iter().map(|(m, _)| *m as u32).sum();
    if max_mask == 0 {
        return (false, 0);
    }
    let (neg, mag) = if signed {
        (value < 0.0, value.abs().clamp(0.0, 1.0))
    } else {
        (false, value.clamp(0.0, 1.0))
    };
    let quant = (mag * max_mask as f32).round() as u32;
    (neg && quant > 0, quant.min(max_mask))
}

fn split_known_prefix(path: &str) -> Option<(usize, &'static str, &str)> {
    for (rank, &prefix) in KNOWN_PREFIXES.iter().enumerate() {
        if let Some(rest) = path.strip_prefix(prefix) {
            if !rest.is_empty() && !rest.contains('/') {
                return Some((rank, prefix, rest));
            }
        }
    }
    None
}

fn collect_oscquery_leaves(node: &Value, out: &mut HashMap<String, String>) {
    if let (Some(full_path), Some(ty)) = (
        node.get("FULL_PATH").and_then(Value::as_str),
        node.get("TYPE").and_then(Value::as_str),
    ) {
        out.insert(full_path.to_string(), ty.to_string());
    }
    if let Some(contents) = node.get("CONTENTS").and_then(Value::as_object) {
        for child in contents.values() {
            collect_oscquery_leaves(child, out);
        }
    }
}
