pub mod avatar_configs;
pub mod avatar_plan;
pub mod oscquery;
pub mod service;

#[cfg(test)]
mod tests {
    use pico_engine::ue::{UeFrame, UnifiedExpression as U};
    use rosc::OscType;
    use serde_json::json;

    use crate::avatar_plan::{quantize_binary, AvatarOscPlan, DiffOscEncoder};

    #[test]
    fn binary_quantization_signed_and_unsigned() {
        let bits = vec![
            (1, "a1".into()),
            (2, "a2".into()),
            (4, "a4".into()),
            (8, "a8".into()),
        ];
        assert_eq!(quantize_binary(1.0, &bits, false), (false, 15));
        assert_eq!(quantize_binary(0.0, &bits, false), (false, 0));
        assert_eq!(quantize_binary(-1.0, &bits, true), (true, 15));
        assert_eq!(quantize_binary(-0.2, &bits, true), (true, 3));
        assert_eq!(quantize_binary(-0.001, &bits, true), (false, 0));
    }

    #[test]
    fn oscquery_matches_float_and_jerry_template_binary_bools() {
        let tree = json!({
            "FULL_PATH": "/avatar/parameters",
            "CONTENTS": {
                "FT": {
                    "FULL_PATH": "/avatar/parameters/FT",
                    "CONTENTS": {
                        "v2": {
                            "FULL_PATH": "/avatar/parameters/FT/v2",
                            "CONTENTS": {
                                "JawOpen": { "FULL_PATH": "/avatar/parameters/FT/v2/JawOpen", "TYPE": "f" },
                                "JawOpen1": { "FULL_PATH": "/avatar/parameters/FT/v2/JawOpen1", "TYPE": "T" },
                                "JawOpen2": { "FULL_PATH": "/avatar/parameters/FT/v2/JawOpen2", "TYPE": "T" },
                                "JawOpen4": { "FULL_PATH": "/avatar/parameters/FT/v2/JawOpen4", "TYPE": "T" },
                                "JawOpen8": { "FULL_PATH": "/avatar/parameters/FT/v2/JawOpen8", "TYPE": "T" },
                                "BrowExpression1": { "FULL_PATH": "/avatar/parameters/FT/v2/BrowExpression1", "TYPE": "T" },
                                "BrowExpression2": { "FULL_PATH": "/avatar/parameters/FT/v2/BrowExpression2", "TYPE": "T" },
                                "BrowExpressionNegative": { "FULL_PATH": "/avatar/parameters/FT/v2/BrowExpressionNegative", "TYPE": "T" },
                                "EyeX1": { "FULL_PATH": "/avatar/parameters/FT/v2/EyeX1", "TYPE": "F" },
                                "EyeX2": { "FULL_PATH": "/avatar/parameters/FT/v2/EyeX2", "TYPE": "F" },
                                "EyeX4": { "FULL_PATH": "/avatar/parameters/FT/v2/EyeX4", "TYPE": "F" },
                                "EyeX8": { "FULL_PATH": "/avatar/parameters/FT/v2/EyeX8", "TYPE": "F" },
                                "EyeX16": { "FULL_PATH": "/avatar/parameters/FT/v2/EyeX16", "TYPE": "F" },
                                "EyeXNegative": { "FULL_PATH": "/avatar/parameters/FT/v2/EyeXNegative", "TYPE": "F" },
                                "PupilDilation": { "FULL_PATH": "/avatar/parameters/FT/v2/PupilDilation", "TYPE": "f" },
                                "PupilDilation1": { "FULL_PATH": "/avatar/parameters/FT/v2/PupilDilation1", "TYPE": "T" },
                                "UnrelatedAvatarParam": { "FULL_PATH": "/avatar/parameters/FT/v2/UnrelatedAvatarParam", "TYPE": "f" }
                            }
                        }
                    }
                }
            }
        });

        let plan = AvatarOscPlan::from_oscquery_json(&tree, true);
        assert_eq!(plan.counts(), (2, 4));

        let mut frame = UeFrame::default();
        frame.set(U::JawOpen, 0.75);
        frame.set(U::PupilDilation, 0.6);
        frame.set(U::EyeLeftX, -0.5);
        frame.set(U::EyeRightX, -0.5);

        let mut enc = DiffOscEncoder::new(0.005);
        let mut msgs = Vec::new();
        enc.encode_frame(&plan, &frame, true, &mut msgs);

        assert!(msgs
            .iter()
            .any(|m| m.addr == "/avatar/parameters/FT/v2/JawOpen"));
        assert!(msgs
            .iter()
            .any(|m| m.addr == "/avatar/parameters/FT/v2/JawOpen8"
                && m.args == vec![OscType::Bool(true)]));
        assert!(msgs
            .iter()
            .any(|m| m.addr == "/avatar/parameters/FT/v2/PupilDilation1"
                && m.args == vec![OscType::Bool(true)]));
        assert!(msgs
            .iter()
            .any(|m| m.addr == "/avatar/parameters/FT/v2/EyeXNegative"
                && m.args == vec![OscType::Bool(true)]));
        assert!(msgs
            .iter()
            .any(|m| m.addr == "/avatar/parameters/FT/v2/EyeX16"
                && m.args == vec![OscType::Bool(true)]));
        assert!(msgs
            .iter()
            .any(|m| m.addr == "/avatar/parameters/FT/v2/EyeX1"
                && m.args == vec![OscType::Bool(false)]));

        msgs.clear();
        enc.encode_frame(&plan, &frame, false, &mut msgs);
        assert!(msgs.is_empty());
    }

    #[test]
    fn binary_bits_never_mix_prefixes() {
        use std::collections::HashMap;

        use crate::avatar_plan::ParamEncoding;

        let map: HashMap<String, String> = [
            "/avatar/parameters/JawOpen4",
            "/avatar/parameters/JawOpen8",
            "/avatar/parameters/FT/v2/JawOpen1",
            "/avatar/parameters/FT/v2/JawOpen2",
        ]
        .into_iter()
        .map(|k| (k.to_string(), "T".to_string()))
        .collect();

        let plan = AvatarOscPlan::from_parameter_map(&map, true);
        let bits = plan
            .params
            .iter()
            .find_map(|p| match &p.encoding {
                ParamEncoding::BinaryBool { bits, .. } if p.ue_name == "JawOpen" => {
                    Some(bits.clone())
                }
                _ => None,
            })
            .expect("JawOpen binary plan");
        assert_eq!(
            bits,
            vec![
                (1, "/avatar/parameters/FT/v2/JawOpen1".to_string()),
                (2, "/avatar/parameters/FT/v2/JawOpen2".to_string()),
            ]
        );
    }

    #[tokio::test]
    #[ignore = "requires live local VRChat client running"]
    async fn live_vrchat_discovery_and_plan() {
        let info = crate::oscquery::discover_local_vrchat_oscquery()
            .expect("VRChat.exe OSCQuery must be discovered");
        println!(
            "DISCOVERED: osc={}:{}, http={}:{}",
            info.osc_host, info.osc_port, info.oscquery_host, info.oscquery_port
        );
        let snap = crate::oscquery::fetch_avatar_snapshot(&info.oscquery_host, info.oscquery_port)
            .await
            .unwrap();
        println!("AVATAR: {:?}", snap.avatar_id);
        let params_node = snap.parameters_node.expect("parameters node");
        let (plan, leaves) = AvatarOscPlan::from_oscquery_json_with_leaf_count(&params_node, true);
        let (floats, binaries) = plan.counts();
        println!("MATCHED PLAN: leaves={leaves}, floats={floats}, binaries={binaries}");
        for p in &plan.params {
            if p.is_binary_bool() {
                println!(
                    "  [BIN {}-bit{}] {}{}",
                    p.bit_width(),
                    if p.has_negative() { " signed" } else { "" },
                    p.osc_prefix,
                    p.ue_name
                );
            }
        }
        assert!(floats > 0 && binaries > 0);
    }
}
