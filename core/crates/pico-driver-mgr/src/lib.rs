use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

pub const DRIVER_FOLDER_NAME: &str = "pico_pipe_redirect";
pub const DRIVER_DLL_REL_PATH: &str = "bin/win64/driver_pico_pipe_redirect.dll";

pub const DEFAULT_DRIVER_MANIFEST: &str = r#"{
  "alwaysActivate": true,
  "name": "pico_pipe_redirect",
  "directory": "",
  "resourceOnly": false,
  "redirectsDisplay": true,
  "hmd_presence": ["*.*"]
}
"#;

pub const DEFAULT_VR_SETTINGS: &str = r#"{
  "driver_pico_pipe_redirect": {
    "enable": true,
    "loadPriority": 2000
  }
}
"#;

#[derive(Debug, thiserror::Error)]
pub enum DriverMgrError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid openvrpaths.vrpath JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("LOCALAPPDATA environment variable unavailable")]
    NoLocalAppData,
    #[error("driver DLL missing at {0}")]
    DriverDllMissing(PathBuf),
}

#[derive(Debug, Clone)]
pub struct DriverStatus {
    pub installed_in_openvr: bool,
    pub dll_present: bool,
    pub backup_exists: bool,
    pub driver_dir: PathBuf,
    pub openvrpaths_file: PathBuf,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct SteamVrDriverManager {
    openvrpaths_file: PathBuf,
    driver_dir: PathBuf,
}

impl SteamVrDriverManager {
    pub fn with_paths(openvrpaths_file: PathBuf, driver_dir: PathBuf) -> Self {
        Self {
            openvrpaths_file,
            driver_dir,
        }
    }

    pub fn default_for_current_user(driver_dir: PathBuf) -> Result<Self, DriverMgrError> {
        let local_app_data =
            std::env::var_os("LOCALAPPDATA").ok_or(DriverMgrError::NoLocalAppData)?;
        let openvrpaths_file = PathBuf::from(local_app_data)
            .join("openvr")
            .join("openvrpaths.vrpath");
        Ok(Self {
            openvrpaths_file,
            driver_dir,
        })
    }

    pub fn driver_dir(&self) -> &Path {
        &self.driver_dir
    }

    pub fn ensure_manifest_assets(&self) -> Result<(), DriverMgrError> {
        fs::create_dir_all(self.driver_dir.join("resources").join("settings"))?;
        fs::create_dir_all(self.driver_dir.join("bin").join("win64"))?;
        let manifest_path = self.driver_dir.join("driver.vrdrivermanifest");
        if !manifest_path.exists() {
            fs::write(&manifest_path, DEFAULT_DRIVER_MANIFEST)?;
        }
        let settings_path = self
            .driver_dir
            .join("resources")
            .join("settings")
            .join("default.vrsettings");
        if !settings_path.exists() {
            fs::write(&settings_path, DEFAULT_VR_SETTINGS)?;
        }
        Ok(())
    }

    pub fn check(&self) -> Result<DriverStatus, DriverMgrError> {
        let dll_path = self.driver_dir.join(DRIVER_DLL_REL_PATH);
        let dll_present = dll_path.is_file();
        let backup_exists = self.backup_path().is_file();

        if !self.openvrpaths_file.is_file() {
            return Ok(DriverStatus {
                installed_in_openvr: false,
                dll_present,
                backup_exists,
                driver_dir: self.driver_dir.clone(),
                openvrpaths_file: self.openvrpaths_file.clone(),
                detail: "SteamVR openvrpaths.vrpath not found (run SteamVR at least once)".into(),
            });
        }

        let doc = self.read_vrpath()?;
        let target_norm = normalize_path(&self.driver_dir);
        let installed = doc
            .get("external_drivers")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .any(|p| normalize_path(Path::new(p)) == target_norm)
            })
            .unwrap_or(false);

        let detail = match (installed, dll_present) {
            (true, true) => "Installed and ready (active on next SteamVR launch)".into(),
            (true, false) => "Registered in SteamVR but driver DLL is missing".into(),
            (false, true) => "Driver DLL ready; not yet registered in SteamVR".into(),
            (false, false) => "Not installed and driver DLL missing".into(),
        };

        Ok(DriverStatus {
            installed_in_openvr: installed,
            dll_present,
            backup_exists,
            driver_dir: self.driver_dir.clone(),
            openvrpaths_file: self.openvrpaths_file.clone(),
            detail,
        })
    }

    pub fn install(&self) -> Result<DriverStatus, DriverMgrError> {
        self.ensure_manifest_assets()?;
        let dll_path = self.driver_dir.join(DRIVER_DLL_REL_PATH);
        if !dll_path.is_file() {
            return Err(DriverMgrError::DriverDllMissing(dll_path));
        }

        self.ensure_backup()?;
        let mut doc = if self.openvrpaths_file.is_file() {
            self.read_vrpath()?
        } else {
            if let Some(parent) = self.openvrpaths_file.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut m = Map::new();
            m.insert("external_drivers".into(), Value::Array(Vec::new()));
            Value::Object(m)
        };

        let target_str = to_vrpath_string(&self.driver_dir);
        let target_norm = normalize_path(&self.driver_dir);

        let obj = doc
            .as_object_mut()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "not an object"))?;

        let mut list: Vec<Value> = match obj.get("external_drivers") {
            Some(Value::Array(arr)) => arr
                .iter()
                .filter(|v| {
                    v.as_str()
                        .map(|s| !is_redirect_driver_entry(s, &target_norm))
                        .unwrap_or(true)
                })
                .cloned()
                .collect(),
            _ => Vec::new(),
        };

        list.insert(0, Value::String(target_str));
        obj.insert("external_drivers".into(), Value::Array(list));
        self.write_vrpath_atomic(&doc)?;

        self.check()
    }

    pub fn uninstall(&self) -> Result<DriverStatus, DriverMgrError> {
        if !self.openvrpaths_file.is_file() {
            return self.check();
        }
        let mut doc = self.read_vrpath()?;
        let target_norm = normalize_path(&self.driver_dir);
        if let Some(obj) = doc.as_object_mut() {
            if let Some(Value::Array(arr)) = obj.get("external_drivers") {
                let filtered: Vec<Value> = arr
                    .iter()
                    .filter(|v| {
                        v.as_str()
                            .map(|s| !is_redirect_driver_entry(s, &target_norm))
                            .unwrap_or(true)
                    })
                    .cloned()
                    .collect();
                if filtered.is_empty() {
                    obj.insert("external_drivers".into(), Value::Null);
                } else {
                    obj.insert("external_drivers".into(), Value::Array(filtered));
                }
                self.write_vrpath_atomic(&doc)?;
            }
        }
        self.check()
    }

    fn backup_path(&self) -> PathBuf {
        let mut p = self.openvrpaths_file.as_os_str().to_os_string();
        p.push(".pico-adapter.bak");
        PathBuf::from(p)
    }

    fn ensure_backup(&self) -> Result<(), DriverMgrError> {
        let bak = self.backup_path();
        if self.openvrpaths_file.is_file() && !bak.exists() {
            fs::copy(&self.openvrpaths_file, &bak)?;
        }
        Ok(())
    }

    fn read_vrpath(&self) -> Result<Value, DriverMgrError> {
        let text = fs::read_to_string(&self.openvrpaths_file)?;
        Ok(serde_json::from_str(&text)?)
    }

    fn write_vrpath_atomic(&self, doc: &Value) -> Result<(), DriverMgrError> {
        let tmp = self.openvrpaths_file.with_extension("vrpath.tmp");
        let content = serde_json::to_string_pretty(doc)?;
        {
            let mut f = fs::File::create(&tmp)?;
            std::io::Write::write_all(&mut f, content.as_bytes())?;
            f.sync_all()?;
        }
        fs::rename(&tmp, &self.openvrpaths_file)?;
        Ok(())
    }
}

fn to_vrpath_string(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn normalize_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

fn is_redirect_driver_entry(entry: &str, target_norm: &str) -> bool {
    let norm = normalize_path(Path::new(entry));
    norm == target_norm || norm.ends_with(&format!("/{DRIVER_FOLDER_NAME}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_backup_dedupe_and_uninstall_roundtrip() {
        let base =
            std::env::temp_dir().join(format!("pico_driver_mgr_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let driver_dir = base.join(DRIVER_FOLDER_NAME);
        let vrpath = base.join("openvrpaths.vrpath");
        fs::create_dir_all(driver_dir.join("bin/win64")).unwrap();
        fs::write(driver_dir.join(DRIVER_DLL_REL_PATH), b"MZ_FAKE").unwrap();
        fs::write(
            &vrpath,
            r#"{"external_drivers":["C:/OtherDriver","C:/Old/pico_pipe_redirect"]}"#,
        )
        .unwrap();

        let mgr = SteamVrDriverManager::with_paths(vrpath.clone(), driver_dir.clone());
        let st_before = mgr.check().unwrap();
        assert!(!st_before.installed_in_openvr);
        assert!(st_before.dll_present);

        let st_installed = mgr.install().unwrap();
        assert!(st_installed.installed_in_openvr);
        assert!(st_installed.backup_exists);
        assert!(driver_dir.join("driver.vrdrivermanifest").is_file());

        let raw = fs::read_to_string(&vrpath).unwrap();
        assert!(raw.contains("C:/OtherDriver"));
        assert!(!raw.contains("C:/Old/pico_pipe_redirect"));

        let st_removed = mgr.uninstall().unwrap();
        assert!(!st_removed.installed_in_openvr);
        let raw_after = fs::read_to_string(&vrpath).unwrap();
        assert!(raw_after.contains("C:/OtherDriver"));

        let _ = fs::remove_dir_all(&base);
    }
}
