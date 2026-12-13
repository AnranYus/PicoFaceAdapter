use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value;

use crate::avatar_plan::AvatarOscPlan;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvatarConfig {
    pub id: String,
    pub name: String,
    pub face_param_count: u32,
}

pub fn vrchat_osc_dir() -> Option<PathBuf> {
    let profile = std::env::var_os("USERPROFILE")?;
    let dir = PathBuf::from(profile).join(r"AppData\LocalLow\VRChat\VRChat\OSC");
    dir.is_dir().then_some(dir)
}

pub fn parse_avatar_config(text: &str, allow_binary_bool: bool) -> Option<AvatarConfig> {
    let root: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let id = root.get("id")?.as_str()?.to_string();
    if id.is_empty() {
        return None;
    }
    let name = root
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_string();
    let mut inputs: HashMap<String, String> = HashMap::new();
    for param in root
        .get("parameters")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(input) = param.get("input") else {
            continue;
        };
        let (Some(address), Some(kind)) = (
            input.get("address").and_then(Value::as_str),
            input.get("type").and_then(Value::as_str),
        ) else {
            continue;
        };
        let osc_type = match kind {
            "Float" => "f",
            "Bool" => "T",
            "Int" => "i",
            _ => continue,
        };
        inputs.insert(address.to_string(), osc_type.to_string());
    }
    let plan = AvatarOscPlan::from_parameter_map(&inputs, allow_binary_bool);
    Some(AvatarConfig {
        id,
        name,
        face_param_count: plan.params.len() as u32,
    })
}

fn config_files(osc_dir: &Path) -> Vec<(PathBuf, SystemTime)> {
    let mut files = Vec::new();
    let Ok(users) = std::fs::read_dir(osc_dir) else {
        return files;
    };
    for user in users.flatten() {
        let Ok(entries) = std::fs::read_dir(user.path().join("Avatars")) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let is_avatar = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("avtr_") && n.ends_with(".json"));
            if !is_avatar {
                continue;
            }
            let modified = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            files.push((path, modified));
        }
    }
    files.sort_by(|a, b| b.1.cmp(&a.1));
    files
}

pub fn scan_avatar_configs(osc_dir: &Path, allow_binary_bool: bool) -> Vec<AvatarConfig> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (path, _) in config_files(osc_dir) {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Some(config) = parse_avatar_config(&text, allow_binary_bool) else {
            continue;
        };
        if seen.insert(config.id.clone()) {
            out.push(config);
        }
    }
    out
}

pub fn lookup_avatar_name(osc_dir: &Path, avatar_id: &str) -> Option<String> {
    let file_name = format!("{avatar_id}.json");
    config_files(osc_dir)
        .into_iter()
        .filter(|(path, _)| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(&file_name))
        })
        .find_map(|(path, _)| {
            let text = std::fs::read_to_string(path).ok()?;
            parse_avatar_config(&text, false)
                .map(|c| c.name)
                .filter(|n| !n.is_empty())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\u{feff}{\"id\":\"avtr_1\",\"name\":\" Kitsune v3 \",\"parameters\":[\
        {\"name\":\"FT/v2/JawOpen\",\"input\":{\"address\":\"/avatar/parameters/FT/v2/JawOpen\",\"type\":\"Float\"},\"output\":{\"address\":\"/avatar/parameters/FT/v2/JawOpen\",\"type\":\"Float\"}},\
        {\"name\":\"FT/v2/BrowExpressionLeft1\",\"input\":{\"address\":\"/avatar/parameters/FT/v2/BrowExpressionLeft1\",\"type\":\"Bool\"},\"output\":{\"address\":\"/avatar/parameters/FT/v2/BrowExpressionLeft1\",\"type\":\"Bool\"}},\
        {\"name\":\"FT/v2/BrowExpressionLeft2\",\"input\":{\"address\":\"/avatar/parameters/FT/v2/BrowExpressionLeft2\",\"type\":\"Bool\"},\"output\":{\"address\":\"/avatar/parameters/FT/v2/BrowExpressionLeft2\",\"type\":\"Bool\"}},\
        {\"name\":\"HideCap\",\"input\":{\"address\":\"/avatar/parameters/HideCap\",\"type\":\"Bool\"},\"output\":{\"address\":\"/avatar/parameters/HideCap\",\"type\":\"Bool\"}},\
        {\"name\":\"FT/v2/MouthX\",\"output\":{\"address\":\"/avatar/parameters/FT/v2/MouthX\",\"type\":\"Float\"}}\
    ]}";

    #[test]
    fn parses_name_and_counts_drivable_face_params() {
        let cfg = parse_avatar_config(SAMPLE, true).expect("config");
        assert_eq!(cfg.id, "avtr_1");
        assert_eq!(cfg.name, "Kitsune v3");
        assert_eq!(cfg.face_param_count, 2);
        assert_eq!(parse_avatar_config(SAMPLE, false).unwrap().face_param_count, 1);
    }

    #[test]
    fn rejects_files_without_id() {
        assert!(parse_avatar_config("{\"name\":\"x\"}", true).is_none());
        assert!(parse_avatar_config("not json", true).is_none());
    }

    #[test]
    fn scan_prefers_newest_copy_and_lookup_finds_name() {
        let root = std::env::temp_dir().join(format!("pfa-osc-{}", std::process::id()));
        let older = root.join("usr_a").join("Avatars");
        let newer = root.join("usr_b").join("Avatars");
        std::fs::create_dir_all(&older).unwrap();
        std::fs::create_dir_all(&newer).unwrap();
        std::fs::write(older.join("avtr_1.json"), SAMPLE.replace("Kitsune v3", "Old")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(newer.join("avtr_1.json"), SAMPLE).unwrap();
        std::fs::write(newer.join("notes.txt"), "x").unwrap();

        let all = scan_avatar_configs(&root, true);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].name, "Kitsune v3");
        assert_eq!(lookup_avatar_name(&root, "avtr_1").as_deref(), Some("Kitsune v3"));
        assert_eq!(lookup_avatar_name(&root, "avtr_2"), None);

        let _ = std::fs::remove_dir_all(&root);
    }
}
