use crate::models::UpdateCheckResult;
use crate::storage::PortablePaths;
use crate::windows_net;
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const TRUSTED_RELEASE_API: &str =
    "https://api.github.com/repos/thenudasahas2008/VortexVPN-PC/releases/latest";
pub const TRUSTED_RELEASE_PREFIX: &str =
    "https://github.com/thenudasahas2008/VortexVPN-PC/releases/download/";

pub fn is_trusted_release_url(url: &str) -> bool {
    let trimmed = url.trim();
    trimmed.starts_with(TRUSTED_RELEASE_PREFIX)
        && !trimmed.contains("..")
        && !trimmed.chars().any(char::is_whitespace)
}

fn extract_asset_sha256(v: &Value) -> Option<String> {
    v["assets"].as_array()?.iter().find_map(|a| {
        let name = a["name"].as_str()?;
        if !(name.starts_with("VortexVPN-Setup-") && name.ends_with(".exe")) {
            return None;
        }
        let raw = a["digest"].as_str()?.trim();
        let hex = raw.strip_prefix("sha256:").unwrap_or(raw).trim().to_lowercase();
        if hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            Some(hex)
        } else {
            None
        }
    })
}

pub async fn fetch_latest_verified_release(
    proxy_port: Option<u16>,
) -> Result<(String, String, Option<String>), String> {
    let client = build_updater_client(12, 15, proxy_port)?;
    let resp = client
        .get(TRUSTED_RELEASE_API)
        .send()
        .await
        .map_err(|e| format!("Failed checking GitHub Releases: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("GitHub API HTTP {}", resp.status()));
    }
    let v = resp
        .json::<Value>()
        .await
        .map_err(|e| format!("Invalid GitHub API response: {e}"))?;
    let (ver, dl, _, _) =
        extract_remote_release_info(&v).ok_or("No valid Windows setup asset in latest release")?;
    if !is_trusted_release_url(&dl) {
        return Err("Blocked untrusted release download URL".into());
    }
    let sha = extract_asset_sha256(&v);
    Ok((ver, dl, sha))
}

fn verify_file_sha256(path: &Path, expected_hex: &str) -> Result<(), String> {
    let p_esc = path.to_string_lossy().replace('\'', "''");
    let cmd = format!("(Get-FileHash -LiteralPath '{p_esc}' -Algorithm SHA256).Hash");
    let out = Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("SHA-256 verification error: {e}"))?;
    if !out.status.success() {
        return Err("Failed computing SHA-256 hash of downloaded installer".into());
    }
    let actual = String::from_utf8_lossy(&out.stdout).trim().to_lowercase();
    let expected = expected_hex.trim().to_lowercase();
    if actual != expected {
        return Err(format!(
            "Installer integrity check failed (SHA-256 mismatch: expected {}, got {})",
            &expected[..expected.len().min(12)],
            &actual[..actual.len().min(12)]
        ));
    }
    Ok(())
}

pub fn parse_semver_tuple(raw: &str) -> (u32, u32, u32) {
    let cleaned = raw
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', ' ', '+'])
        .next()
        .unwrap_or("");
    let mut parts = cleaned.split('.').filter_map(|p| p.parse::<u32>().ok());
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    parse_semver_tuple(candidate) > parse_semver_tuple(current)
}

fn build_updater_client(
    connect_secs: u64,
    read_secs: u64,
    proxy_port: Option<u16>,
) -> Result<reqwest::Client, String> {
    let mut b = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(connect_secs))
        .read_timeout(Duration::from_secs(read_secs))
        .user_agent("VortexVPN-Updater/1.0");
    if let Some(p) = proxy_port {
        if let Ok(px) = reqwest::Proxy::all(format!("http://127.0.0.1:{p}")) {
            b = b.proxy(px);
        }
    }
    b.build().map_err(|e| format!("HTTP client error: {e}"))
}

pub async fn check_updates(
    _local_dir: &str,
    manifest_url: &str,
    current_core_version: &str,
    proxy_port: Option<u16>,
) -> UpdateCheckResult {
    let app_version = env!("CARGO_PKG_VERSION").to_string();

    let client = build_updater_client(12, 15, proxy_port).unwrap_or_default();

    // Check remote GitHub Releases (thenudasahas2008/VortexVPN-PC)
    let m_url = if manifest_url.trim().is_empty() {
        "https://api.github.com/repos/thenudasahas2008/VortexVPN-PC/releases/latest"
    } else {
        manifest_url.trim()
    };

    let remote_info = if m_url.starts_with("http://") || m_url.starts_with("https://") {
        match client.get(m_url).send().await {
            Ok(resp) => match resp.json::<Value>().await {
                Ok(v) => extract_remote_release_info(&v),
                Err(_) => None,
            },
            Err(_) => None,
        }
    } else {
        None
    };

    let mut remote_app_version = None;
    let mut remote_app_url = None;
    let mut remote_app_size_bytes = None;
    let mut remote_app_available = false;
    let mut release_notes = None;
    if let Some((ver, dl, notes, sz)) = remote_info {
        remote_app_available = is_newer_version(&ver, &app_version);
        remote_app_version = Some(ver);
        remote_app_url = Some(dl);
        remote_app_size_bytes = sz;
        release_notes = notes;
    }

    let cur_core_num = current_core_version
        .split_whitespace()
        .find(|tok| tok.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .unwrap_or(current_core_version);

    UpdateCheckResult {
        app_version,
        core_version: cur_core_num.to_string(),
        local_installer_path: None,
        local_installer_version: None,
        local_installer_size_bytes: None,
        local_update_available: false,
        remote_app_version,
        remote_app_url,
        remote_app_size_bytes,
        remote_app_available,
        release_notes,
        latest_core_version: None,
        latest_core_url: None,
        latest_core_size_bytes: None,
        core_update_available: false,
    }
}

fn extract_remote_release_info(v: &Value) -> Option<(String, String, Option<String>, Option<u64>)> {
    let ver = v["version"]
        .as_str()
        .or_else(|| v["tag_name"].as_str())?
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    let asset_match = v["assets"].as_array().and_then(|arr| {
        arr.iter().find_map(|a| {
            let n = a["name"].as_str()?;
            if n.starts_with("VortexVPN-Setup-") && n.ends_with(".exe") {
                Some((
                    a["browser_download_url"].as_str().map(|s| s.to_string())?,
                    a["size"].as_u64(),
                ))
            } else {
                None
            }
        })
    });
    let (asset_dl, asset_sz) = match asset_match {
        Some((u, s)) => (Some(u), s),
        None => (None, None),
    };
    // GitHub API JSON returns an API metadata URL under `v["url"]`; always prefer explicit asset/download URLs first.
    let dl = v["download_url"]
        .as_str()
        .map(|s| s.to_string())
        .or(asset_dl)
        .or_else(|| {
            v["url"]
                .as_str()
                .filter(|u| !u.contains("api.github.com/repos/"))
                .map(|s| s.to_string())
        })?;
    let sz = asset_sz.or_else(|| v["size"].as_u64());
    let notes = v["body"]
        .as_str()
        .or_else(|| v["notes"].as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Some((ver, dl, notes, sz))
}

pub async fn download_remote_installer(
    app: &AppHandle,
    url: &str,
    dest_dir: &str,
    proxy_port: Option<u16>,
    expected_sha256: Option<&str>,
) -> Result<String, String> {
    if !is_trusted_release_url(url) {
        return Err("Blocked untrusted installer URL (must be official VortexVPN GitHub Release)".into());
    }
    let dir = PathBuf::from(dest_dir.trim());
    fs::create_dir_all(&dir).map_err(|e| format!("Failed creating installer dir: {e}"))?;
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
                let _ = fs::remove_file(&p);
            }
        }
    }
    let out_path = dir.join(format!("VortexVPN-Setup-{}.exe", chrono::Utc::now().timestamp_millis()));

    let _ = app.emit(
        "vpn://update-progress",
        json!({
            "stage": "connecting",
            "percent": 0,
            "downloaded_bytes": 0,
            "total_bytes": 0,
            "speed_mbps": 0.0
        }),
    );

    let client = build_updater_client(15, 30, proxy_port)?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Download failed with HTTP {}", resp.status()));
    }

    let total_bytes = resp.content_length().unwrap_or(0);
    let mut stream = resp.bytes_stream();
    let mut buf: Vec<u8> = if total_bytes > 0 {
        Vec::with_capacity(total_bytes as usize)
    } else {
        Vec::with_capacity(24 * 1024 * 1024)
    };

    let started = Instant::now();
    let mut last_emit = Instant::now();
    let mut downloaded: u64 = 0;

    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| format!("Read stream error: {e}"))?;
        downloaded += chunk.len() as u64;
        buf.extend_from_slice(&chunk);

        if last_emit.elapsed() >= Duration::from_millis(75) || (total_bytes > 0 && downloaded >= total_bytes) {
            let secs = started.elapsed().as_secs_f64().max(0.05);
            let speed_mbps = (downloaded as f64 * 8.0) / (secs * 1_000_000.0);
            let pct = if total_bytes > 0 {
                ((downloaded.saturating_mul(100)) / total_bytes).min(99) as u8
            } else {
                ((downloaded / (256 * 1024)).min(95)) as u8
            };
            let _ = app.emit(
                "vpn://update-progress",
                json!({
                    "stage": "downloading",
                    "percent": pct,
                    "downloaded_bytes": downloaded,
                    "total_bytes": total_bytes,
                    "speed_mbps": speed_mbps
                }),
            );
            last_emit = Instant::now();
        }
    }

    if buf.len() < 1024 || &buf[..2] != b"MZ" {
        return Err("Downloaded file is not a valid Windows executable".into());
    }

    let _ = app.emit(
        "vpn://update-progress",
        json!({
            "stage": "verifying",
            "percent": 100,
            "downloaded_bytes": downloaded,
            "total_bytes": total_bytes.max(downloaded),
            "speed_mbps": 0.0
        }),
    );

    let mut file = fs::File::create(&out_path).map_err(|e| format!("Write error: {e}"))?;
    file.write_all(&buf).map_err(|e| format!("Write error: {e}"))?;
    file.flush().map_err(|e| format!("Flush error: {e}"))?;
    drop(file);

    if let Some(expected_hex) = expected_sha256 {
        if let Err(err) = verify_file_sha256(&out_path, expected_hex) {
            let _ = fs::remove_file(&out_path);
            return Err(err);
        }
    }

    let _ = app.emit(
        "vpn://update-progress",
        json!({
            "stage": "launching",
            "percent": 100,
            "downloaded_bytes": downloaded,
            "total_bytes": total_bytes.max(downloaded),
            "speed_mbps": 0.0
        }),
    );

    Ok(out_path.to_string_lossy().to_string())
}

/// Downloads and validates the core ZIP archive while keeping any active VPN tunnel connected.
pub async fn download_core_archive(
    app: &AppHandle,
    url: &str,
    proxy_port: Option<u16>,
) -> Result<PathBuf, String> {
    let paths = PortablePaths::get();
    if paths
        .root_dir
        .to_string_lossy()
        .to_lowercase()
        .contains("\\program files")
        && !windows_net::is_elevated()
    {
        return Err("Run VortexVPN as Administrator to update core inside Program Files".into());
    }

    let _ = app.emit(
        "vpn://update-progress",
        json!({
            "stage": "connecting",
            "percent": 0,
            "downloaded_bytes": 0,
            "total_bytes": 0,
            "speed_mbps": 0.0
        }),
    );

    let client = build_updater_client(15, 30, proxy_port)?;
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Core download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Core download HTTP {}", resp.status()));
    }
    let total_bytes = resp.content_length().unwrap_or(0);
    let mut stream = resp.bytes_stream();
    let mut bytes: Vec<u8> = if total_bytes > 0 {
        Vec::with_capacity(total_bytes as usize)
    } else {
        Vec::with_capacity(16 * 1024 * 1024)
    };
    let started = Instant::now();
    let mut last_emit = Instant::now();
    let mut downloaded: u64 = 0;

    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| format!("Read error: {e}"))?;
        downloaded += chunk.len() as u64;
        bytes.extend_from_slice(&chunk);
        if last_emit.elapsed() >= Duration::from_millis(75) || (total_bytes > 0 && downloaded >= total_bytes) {
            let secs = started.elapsed().as_secs_f64().max(0.05);
            let speed_mbps = (downloaded as f64 * 8.0) / (secs * 1_000_000.0);
            let pct = if total_bytes > 0 {
                ((downloaded.saturating_mul(100)) / total_bytes).min(99) as u8
            } else {
                ((downloaded / (256 * 1024)).min(95)) as u8
            };
            let _ = app.emit(
                "vpn://update-progress",
                json!({
                    "stage": "downloading",
                    "percent": pct,
                    "downloaded_bytes": downloaded,
                    "total_bytes": total_bytes,
                    "speed_mbps": speed_mbps
                }),
            );
            last_emit = Instant::now();
        }
    }

    if bytes.len() < 1024 || &bytes[..2] != b"PK" {
        return Err("Downloaded core archive is incomplete or invalid".into());
    }

    let _ = app.emit(
        "vpn://update-progress",
        json!({
            "stage": "verifying",
            "percent": 100,
            "downloaded_bytes": downloaded,
            "total_bytes": total_bytes.max(downloaded),
            "speed_mbps": 0.0
        }),
    );

    let zip_path = paths.data_dir.join("_core_update.zip");
    fs::write(&zip_path, &bytes).map_err(|e| format!("Failed saving core archive: {e}"))?;
    Ok(zip_path)
}

/// Replaces `sing-box.exe` from an already-downloaded `_core_update.zip` archive.
pub fn install_downloaded_core_archive(zip_path: &Path) -> Result<String, String> {
    let paths = PortablePaths::get();
    let tmp_dir = paths.data_dir.join("_core_tmp");
    let _ = fs::remove_dir_all(&tmp_dir);

    // Release any lingering sing-box.exe file lock before replacing binary
    let _ = Command::new("taskkill.exe")
        .args(["/F", "/IM", "sing-box.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    std::thread::sleep(Duration::from_millis(350));

    let old_backup = paths.sing_box_exe.with_extension("exe.old");
    let _ = fs::remove_file(&old_backup);
    if paths.sing_box_exe.exists() {
        let _ = fs::rename(&paths.sing_box_exe, &old_backup);
    }

    let zip_esc = zip_path.to_string_lossy().replace('\'', "''");
    let tmp_esc = tmp_dir.to_string_lossy().replace('\'', "''");
    let dst_esc = paths.sing_box_exe.to_string_lossy().replace('\'', "''");
    let ps = format!(
        "Expand-Archive -LiteralPath '{zip_esc}' -DestinationPath '{tmp_esc}' -Force; \
         $exe = Get-ChildItem -LiteralPath '{tmp_esc}' -Recurse -Filter 'sing-box.exe' | Select-Object -First 1; \
         if (-not $exe) {{ throw 'sing-box.exe missing in archive' }}; \
         Copy-Item -LiteralPath $exe.FullName -Destination '{dst_esc}' -Force"
    );

    let out = Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Extract error: {e}"))?;

    let _ = fs::remove_file(zip_path);
    let _ = fs::remove_dir_all(&tmp_dir);
    let _ = fs::remove_file(&old_backup);

    if !out.status.success() {
        return Err(format!(
            "Failed updating sing-box.exe: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    let ver_out = Command::new(&paths.sing_box_exe)
        .arg("version")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
        .unwrap_or_else(|| "Updated".into());

    Ok(format!("Core updated successfully: {ver_out}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_cleanly() {
        assert!(is_newer_version("1.0.1", "1.0.0"));
        assert!(is_newer_version("v1.15.0", "sing-box version 1.14.11"));
        assert!(!is_newer_version("1.0.1", "1.0.1"));
        assert!(!is_newer_version("1.14.10", "1.14.11"));
    }

    #[test]
    fn prefers_github_release_exe_asset_over_api_url() {
        let gh_payload = serde_json::json!({
            "url": "https://api.github.com/repos/thenudasahas2008/VortexVPN-PC/releases/951063405",
            "tag_name": "v1.0.13",
            "body": "Release notes",
            "assets": [{
                "name": "VortexVPN-Setup-1.0.13.exe",
                "size": 21172468u64,
                "browser_download_url": "https://github.com/thenudasahas2008/VortexVPN-PC/releases/download/v1.0.13/VortexVPN-Setup-1.0.13.exe"
            }]
        });
        let (ver, dl, notes, sz) = extract_remote_release_info(&gh_payload).unwrap();
        assert_eq!(ver, "1.0.13");
        assert_eq!(
            dl,
            "https://github.com/thenudasahas2008/VortexVPN-PC/releases/download/v1.0.13/VortexVPN-Setup-1.0.13.exe"
        );
        assert_eq!(notes.as_deref(), Some("Release notes"));
        assert_eq!(sz, Some(21172468));
    }

    #[test]
    fn validates_trusted_github_release_urls_and_sha256_digest() {
        assert!(is_trusted_release_url(
            "https://github.com/thenudasahas2008/VortexVPN-PC/releases/download/v1.0.46/VortexVPN-Setup-1.0.46.exe"
        ));
        assert!(!is_trusted_release_url("https://evil.example.com/setup.exe"));
        assert!(!is_trusted_release_url("http://github.com/thenudasahas2008/VortexVPN-PC/releases/download/v1.0.46/VortexVPN-Setup-1.0.46.exe"));
        assert!(!is_trusted_release_url("https://github.com/thenudasahas2008/VortexVPN-PC/releases/download/../other/VortexVPN-Setup-1.0.46.exe"));

        let payload = serde_json::json!({
            "assets": [{
                "name": "VortexVPN-Setup-1.0.46.exe",
                "digest": "sha256:b92c4609ddcdb27b02cbe94533466828d668acdf6af7ef61ea5894c510880613"
            }]
        });
        assert_eq!(
            extract_asset_sha256(&payload).as_deref(),
            Some("b92c4609ddcdb27b02cbe94533466828d668acdf6af7ef61ea5894c510880613")
        );
    }
}
