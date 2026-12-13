use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use pico_engine::config::ProfileConfig;
use pico_ipc::proto;
use serde::{Deserialize, Serialize};
use tracing::warn;
use uuid::Uuid;

pub const APP_DATA_DIR_NAME: &str = "pico-face-adapter";
pub const SETTINGS_SCHEMA_VERSION: u32 = 1;
const RECENT_AVATAR_LIMIT: usize = 20;

fn default_settings_schema() -> u32 {
    SETTINGS_SCHEMA_VERSION
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default = "default_settings_schema")]
    pub schema_version: u32,
    pub auto_start_on_login: bool,
    pub osc_auto_discover: bool,
    pub osc_manual_host: String,
    pub osc_manual_port: u16,
    pub osc_send_rate_hz: u32,
    pub emit_vrc_native_eye_osc: bool,
    pub osc_binary_bool_enabled: bool,
    pub default_profile_id: String,
    pub ui_theme: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            auto_start_on_login: false,
            osc_auto_discover: true,
            osc_manual_host: "127.0.0.1".to_string(),
            osc_manual_port: 9000,
            osc_send_rate_hz: 60,
            emit_vrc_native_eye_osc: false,
            osc_binary_bool_enabled: true,
            default_profile_id: "default".to_string(),
            ui_theme: "system".to_string(),
        }
    }
}

impl AppSettings {
    pub fn to_proto(&self) -> proto::AppSettingsData {
        proto::AppSettingsData {
            auto_start_on_login: self.auto_start_on_login,
            osc_auto_discover: self.osc_auto_discover,
            osc_manual_host: self.osc_manual_host.clone(),
            osc_manual_port: self.osc_manual_port as u32,
            osc_send_rate_hz: self.osc_send_rate_hz,
            emit_vrc_native_eye_osc: self.emit_vrc_native_eye_osc,
            osc_binary_bool_enabled: self.osc_binary_bool_enabled,
            default_profile_id: self.default_profile_id.clone(),
            ui_theme: self.ui_theme.clone(),
        }
    }

    pub fn from_proto(p: &proto::AppSettingsData) -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            auto_start_on_login: p.auto_start_on_login,
            osc_auto_discover: p.osc_auto_discover,
            osc_manual_host: if p.osc_manual_host.is_empty() {
                "127.0.0.1".to_string()
            } else {
                p.osc_manual_host.clone()
            },
            osc_manual_port: p.osc_manual_port.clamp(1, u16::MAX as u32) as u16,
            osc_send_rate_hz: p.osc_send_rate_hz.clamp(10, 120),
            emit_vrc_native_eye_osc: p.emit_vrc_native_eye_osc,
            osc_binary_bool_enabled: p.osc_binary_bool_enabled,
            default_profile_id: if p.default_profile_id.is_empty() {
                "default".to_string()
            } else {
                p.default_profile_id.clone()
            },
            ui_theme: if p.ui_theme.is_empty() {
                "system".to_string()
            } else {
                p.ui_theme.clone()
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AvatarBindingEntry {
    pub avatar_id: String,
    pub profile_id: String,
    pub display_label: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AvatarBindingsStore {
    pub bindings: BTreeMap<String, AvatarBindingEntry>,
    pub recent_avatar_ids: VecDeque<String>,
}

pub struct ConfigStore {
    root_dir: PathBuf,
    profiles_dir: PathBuf,
    pub settings: AppSettings,
    pub profiles: BTreeMap<String, ProfileConfig>,
    pub avatars: AvatarBindingsStore,
}

impl ConfigStore {
    pub fn load_default() -> Result<Self> {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        Self::load_at(base.join(APP_DATA_DIR_NAME))
    }

    pub fn load_at(root_dir: PathBuf) -> Result<Self> {
        let profiles_dir = root_dir.join("profiles");
        fs::create_dir_all(&profiles_dir)?;
        fs::create_dir_all(root_dir.join("logs"))?;

        let settings: AppSettings = load_json_or_quarantine(&root_dir.join("settings.json"));
        let avatars: AvatarBindingsStore =
            load_json_or_quarantine(&root_dir.join("avatar_bindings.json"));

        let mut profiles = BTreeMap::new();
        if let Ok(entries) = fs::read_dir(&profiles_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) != Some("json") {
                    continue;
                }
                let parsed = fs::read_to_string(&path)
                    .map_err(anyhow::Error::from)
                    .and_then(|text| Ok(serde_json::from_str::<ProfileConfig>(&text)?));
                match parsed {
                    Ok(prof) => {
                        profiles.insert(prof.id.clone(), prof);
                    }
                    Err(e) => quarantine(&path, &e),
                }
            }
        }

        let mut store = Self {
            root_dir,
            profiles_dir,
            settings,
            profiles,
            avatars,
        };

        if !store.profiles.contains_key("default") {
            let def = ProfileConfig::default();
            store.save_profile(def)?;
        }
        Ok(store)
    }

    pub fn save_settings(&mut self, settings: AppSettings) -> Result<()> {
        self.settings = settings;
        write_json_atomic(&self.root_dir.join("settings.json"), &self.settings)
    }

    pub fn apply_autostart(&self) -> Result<()> {
        apply_autostart_registry(self.settings.auto_start_on_login)
    }

    pub fn remember_active_profile(&mut self, id: &str) -> Result<()> {
        if self.settings.default_profile_id == id {
            return Ok(());
        }
        self.settings.default_profile_id = id.to_string();
        write_json_atomic(&self.root_dir.join("settings.json"), &self.settings)
    }

    pub fn save_profile(&mut self, mut profile: ProfileConfig) -> Result<ProfileConfig> {
        if profile.id.trim().is_empty() {
            profile.id = Uuid::new_v4().to_string();
        }
        profile.prune_inherited_layers();
        let safe_id = sanitize_id(&profile.id);
        profile.id = safe_id.clone();
        let path = self.profiles_dir.join(format!("{safe_id}.json"));
        write_json_atomic(&path, &profile)?;
        self.profiles.insert(safe_id, profile.clone());
        Ok(profile)
    }

    pub fn delete_profile(&mut self, id: &str) -> Result<()> {
        if id == "default" {
            anyhow::bail!("cannot delete built-in default profile");
        }
        let safe_id = sanitize_id(id);
        self.profiles.remove(&safe_id);
        let path = self.profiles_dir.join(format!("{safe_id}.json"));
        if path.exists() {
            fs::remove_file(path)?;
        }
        for b in self.avatars.bindings.values_mut() {
            if b.profile_id == safe_id {
                b.profile_id.clear();
            }
        }
        self.avatars
            .bindings
            .retain(|_, b| !b.profile_id.is_empty() || !b.display_label.is_empty());
        self.save_avatars()?;
        Ok(())
    }

    pub fn import_profile_json(&mut self, json_str: &str) -> Result<ProfileConfig> {
        let mut prof: ProfileConfig =
            serde_json::from_str(json_str).context("invalid profile JSON")?;
        if prof.id.is_empty() || prof.id == "default" || self.profiles.contains_key(&prof.id) {
            prof.id = Uuid::new_v4().to_string();
        }
        self.save_profile(prof)
    }

    pub fn export_profile_json(&self, id: &str) -> Result<String> {
        let prof = self
            .profiles
            .get(id)
            .with_context(|| format!("profile '{id}' not found"))?;
        Ok(serde_json::to_string_pretty(prof)?)
    }

    pub fn record_recent_avatar(&mut self, avatar_id: &str) -> Result<()> {
        if avatar_id.is_empty() {
            return Ok(());
        }
        self.avatars.recent_avatar_ids.retain(|x| x != avatar_id);
        self.avatars
            .recent_avatar_ids
            .push_front(avatar_id.to_string());
        while self.avatars.recent_avatar_ids.len() > RECENT_AVATAR_LIMIT {
            self.avatars.recent_avatar_ids.pop_back();
        }
        self.save_avatars()
    }

    pub fn set_avatar_binding(
        &mut self,
        avatar_id: String,
        profile_id: String,
        display_label: String,
    ) -> Result<()> {
        if profile_id.is_empty() && display_label.is_empty() {
            self.avatars.bindings.remove(&avatar_id);
        } else {
            self.avatars.bindings.insert(
                avatar_id.clone(),
                AvatarBindingEntry {
                    avatar_id,
                    profile_id,
                    display_label,
                },
            );
        }
        self.save_avatars()
    }

    pub fn bound_profile_for_avatar(&self, avatar_id: &str) -> Option<&str> {
        self.avatars
            .bindings
            .get(avatar_id)
            .map(|b| b.profile_id.as_str())
            .filter(|id| !id.is_empty())
    }

    pub fn save_avatars(&self) -> Result<()> {
        write_json_atomic(&self.root_dir.join("avatar_bindings.json"), &self.avatars)
    }
}

fn sanitize_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if cleaned.is_empty() {
        Uuid::new_v4().to_string()
    } else {
        cleaned
    }
}

fn load_json_or_quarantine<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    if !path.is_file() {
        return T::default();
    }
    let parsed = fs::read_to_string(path)
        .map_err(anyhow::Error::from)
        .and_then(|text| Ok(serde_json::from_str(&text)?));
    match parsed {
        Ok(v) => v,
        Err(e) => {
            quarantine(path, &e);
            T::default()
        }
    }
}

fn quarantine(path: &Path, err: &anyhow::Error) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut target = path.as_os_str().to_owned();
    target.push(format!(".corrupt-{secs}"));
    let target = PathBuf::from(target);
    match fs::rename(path, &target) {
        Ok(()) => warn!(
            file = %path.display(),
            kept_as = %target.display(),
            "Could not load config file ({err:#}); using defaults and keeping the original"
        ),
        Err(e) => warn!(
            file = %path.display(),
            "Could not load config file ({err:#}) nor move it aside ({e})"
        ),
    }
}

fn write_json_atomic<T: Serialize>(path: &Path, val: &T) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    let content = serde_json::to_string_pretty(val)?;
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(content.as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(windows)]
fn apply_autostart_registry(enable: bool) -> Result<()> {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_SZ,
    };

    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0"
        .encode_utf16()
        .collect();
    let val_name: Vec<u16> = "PicoFaceAdapterDaemon\0".encode_utf16().collect();

    let mut hkey: HKEY = std::ptr::null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if status != 0 {
        anyhow::bail!("RegOpenKeyExW failed: {status}");
    }

    let result = if enable {
        match std::env::current_exe() {
            Ok(exe) => {
                let cmd = format!("\"{}\"", exe.display());
                let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
                let status = unsafe {
                    RegSetValueExW(
                        hkey,
                        val_name.as_ptr(),
                        0,
                        REG_SZ,
                        wide.as_ptr() as *const u8,
                        (wide.len() * 2) as u32,
                    )
                };
                if status == ERROR_SUCCESS {
                    Ok(())
                } else {
                    Err(anyhow::anyhow!("RegSetValueExW failed: {status}"))
                }
            }
            Err(e) => Err(e.into()),
        }
    } else {
        let status = unsafe { RegDeleteValueW(hkey, val_name.as_ptr()) };
        if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(anyhow::anyhow!("RegDeleteValueW failed: {status}"))
        }
    };

    unsafe {
        RegCloseKey(hkey);
    }
    result
}

#[cfg(not(windows))]
fn apply_autostart_registry(_enable: bool) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempRoot(PathBuf);

    impl TempRoot {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("pico-store-test-{}", Uuid::new_v4())))
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn has_file_starting_with(dir: &Path, prefix: &str) -> bool {
        fs::read_dir(dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with(prefix))
    }

    #[test]
    fn saving_a_profile_with_empty_id_creates_a_new_one() {
        let root = TempRoot::new();
        let mut store = ConfigStore::load_at(root.0.clone()).unwrap();
        let mut p = ProfileConfig::default();
        p.id.clear();
        p.name = "Mine".into();

        let saved = store.save_profile(p).unwrap();
        assert_ne!(saved.id, "default");
        assert_eq!(store.profiles["default"].name, "Default");
        assert_eq!(store.profiles.len(), 2);
    }

    #[test]
    fn corrupt_files_are_kept_aside_not_overwritten() {
        let root = TempRoot::new();
        fs::create_dir_all(root.0.join("profiles")).unwrap();
        fs::write(root.0.join("settings.json"), "{ not json").unwrap();
        fs::write(root.0.join("profiles").join("default.json"), "{ truncated").unwrap();

        let store = ConfigStore::load_at(root.0.clone()).unwrap();
        assert!(store.profiles.contains_key("default"));
        assert!(has_file_starting_with(&root.0, "settings.json.corrupt-"));
        assert!(has_file_starting_with(
            &root.0.join("profiles"),
            "default.json.corrupt-"
        ));
    }

    #[test]
    fn settings_from_older_versions_still_load() {
        let mut value = serde_json::to_value(AppSettings::default()).unwrap();
        value["minimize_to_tray_note"] = serde_json::Value::Bool(true);
        let settings: AppSettings = serde_json::from_value(value).unwrap();
        assert_eq!(
            settings.osc_send_rate_hz,
            AppSettings::default().osc_send_rate_hz
        );
    }

    #[test]
    fn avatar_label_survives_unbinding_and_profile_deletion() {
        let root = TempRoot::new();
        let mut store = ConfigStore::load_at(root.0.clone()).unwrap();
        let mut p = ProfileConfig::default();
        p.id.clear();
        let pid = store.save_profile(p).unwrap().id;

        store
            .set_avatar_binding("avtr_a".into(), pid.clone(), "Fox".into())
            .unwrap();
        assert_eq!(store.bound_profile_for_avatar("avtr_a"), Some(pid.as_str()));

        store.delete_profile(&pid).unwrap();
        assert_eq!(store.bound_profile_for_avatar("avtr_a"), None);
        assert_eq!(store.avatars.bindings["avtr_a"].display_label, "Fox");

        store
            .set_avatar_binding("avtr_a".into(), String::new(), String::new())
            .unwrap();
        assert!(!store.avatars.bindings.contains_key("avtr_a"));
    }

    #[test]
    fn out_of_range_port_is_clamped_not_wrapped() {
        let mut p = AppSettings::default().to_proto();
        p.osc_manual_port = 65536;
        assert_eq!(AppSettings::from_proto(&p).osc_manual_port, 65535);
        p.osc_manual_port = 0;
        assert_eq!(AppSettings::from_proto(&p).osc_manual_port, 1);
    }
}
