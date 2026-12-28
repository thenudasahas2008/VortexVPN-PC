use crate::models::{AppSettings, SpeedTestResult, VpnProfile};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static PORTABLE_PATHS: OnceLock<PortablePaths> = OnceLock::new();

#[derive(Debug, Clone)]
pub struct PortablePaths {
    pub root_dir: PathBuf,
    pub core_dir: PathBuf,
    pub data_dir: PathBuf,
    pub webview_dir: PathBuf,
    pub sing_box_exe: PathBuf,
    pub wintun_dll: PathBuf,
    pub profiles_file: PathBuf,
    pub settings_file: PathBuf,
    pub speedtests_file: PathBuf,
    pub active_config_file: PathBuf,
    pub core_log_file: PathBuf,
    pub cache_db_file: PathBuf,
}

fn find_portable_root() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent().map(|p| p.to_path_buf());
        for _ in 0..5 {
            if let Some(dir) = cur {
                if dir.join("core").join("sing-box.exe").exists()
                    || (dir.join("src-tauri").is_dir() && dir.join("ui").is_dir())
                {
                    return dir;
                }
                cur = dir.parent().map(|p| p.to_path_buf());
            } else {
                break;
            }
        }
        if let Some(parent) = exe.parent() {
            return parent.to_path_buf();
        }
    }
    let fallback = PathBuf::from(r"C:\Users\ZYROX\Music\VPN APP");
    if fallback.exists() {
        return fallback;
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

impl PortablePaths {
    pub fn get() -> &'static Self {
        PORTABLE_PATHS.get_or_init(|| {
            let root_dir = find_portable_root();
            let core_dir = root_dir.join("core");
            let is_installed = root_dir.join("installed.flag").exists()
                || root_dir
                    .to_string_lossy()
                    .to_lowercase()
                    .contains("\\program files");

            let data_dir = if is_installed {
                std::env::var_os("LOCALAPPDATA")
                    .map(PathBuf::from)
                    .map(|p| p.join("VortexVPN").join("data"))
                    .unwrap_or_else(|| root_dir.join("data"))
            } else {
                root_dir.join("data")
            };
            let webview_dir = data_dir.join("webview");

            let _ = fs::create_dir_all(&data_dir);
            let _ = fs::create_dir_all(&webview_dir);

            Self {
                sing_box_exe: core_dir.join("sing-box.exe"),
                wintun_dll: core_dir.join("wintun.dll"),
                profiles_file: data_dir.join("profiles.json"),
                settings_file: data_dir.join("settings.json"),
                speedtests_file: data_dir.join("speedtests.json"),
                active_config_file: data_dir.join("active-config.json"),
                core_log_file: data_dir.join("sing-box.log"),
                cache_db_file: data_dir.join("cache.db"),
                root_dir,
                core_dir,
                data_dir,
                webview_dir,
            }
        })
    }
}

fn read_json_or_default<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
        Err(_) => T::default(),
    }
}

fn write_json_atomic<T: serde::Serialize + ?Sized>(path: &Path, val: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating dir: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_string_pretty(val).map_err(|e| format!("Serialize error: {e}"))?;
    fs::write(&tmp, data).map_err(|e| format!("Write error: {e}"))?;
    fs::rename(&tmp, path).or_else(|_| {
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path)
    }).map_err(|e| format!("Save error: {e}"))
}

pub fn load_settings() -> AppSettings {
    let paths = PortablePaths::get();
    let mut s: AppSettings = read_json_or_default(&paths.settings_file);
    // One-time migration to wire-matched 1500 MTU + fast TCP-over-VLESS DNS for peak upload & download speed
    if !s.fast_defaults_v37 {
        if s.mtu == 1400 || s.mtu == 4096 {
            s.mtu = 1500;
        }
        s.strict_route = true;
        if matches!(s.dns_preset, crate::models::DnsPreset::CloudflareDoh) {
            s.dns_preset = crate::models::DnsPreset::Cloudflare;
        }
        s.fast_defaults_v37 = true;
        let _ = save_settings(&s);
    }
    s
}

pub fn save_settings(settings: &AppSettings) -> Result<(), String> {
    let paths = PortablePaths::get();
    write_json_atomic(&paths.settings_file, settings)
}

pub fn load_profiles() -> Vec<VpnProfile> {
    let paths = PortablePaths::get();
    read_json_or_default(&paths.profiles_file)
}

pub fn save_profiles(profiles: &[VpnProfile]) -> Result<(), String> {
    let paths = PortablePaths::get();
    write_json_atomic(&paths.profiles_file, profiles)
}

pub fn load_speedtests() -> Vec<SpeedTestResult> {
    let paths = PortablePaths::get();
    read_json_or_default(&paths.speedtests_file)
}

pub fn save_speedtests(results: &[SpeedTestResult]) -> Result<(), String> {
    let paths = PortablePaths::get();
    write_json_atomic(&paths.speedtests_file, results)
}
