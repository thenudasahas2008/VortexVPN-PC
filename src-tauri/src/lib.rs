mod config_builder;
mod core_manager;
mod models;
mod parser;
mod speedtest;
mod storage;
mod updater;
mod windows_net;

use crate::core_manager::{read_core_log_tail, CoreState};
use crate::models::{
    ActiveConnInfo, AppSettings, ConnectionPhase, ProfilePingResult, RoutingMode, SiteCheckResult,
    SpeedTestResult, SystemDiagnostics, TelemetrySnapshot, UpdateCheckResult, VpnProfile,
};
use crate::storage::PortablePaths;
use serde::Serialize;
use std::os::windows::process::CommandExt;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};

const TRAY_ICON_CONN: &[u8] = include_bytes!("../icons/tray_connected.png");
const TRAY_ICON_DISC: &[u8] = include_bytes!("../icons/tray_disconnected.png");
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

struct SharedCore(Arc<CoreState>);
struct MutexHolder(std::sync::Mutex<Option<windows_net::SingleInstanceGuard>>);

#[derive(Serialize)]
struct BootstrapPayload {
    settings: AppSettings,
    profiles: Vec<VpnProfile>,
    telemetry: TelemetrySnapshot,
    diagnostics: SystemDiagnostics,
    speedtests: Vec<SpeedTestResult>,
    logs: Vec<String>,
    core_log_tail: String,
}

#[derive(Serialize)]
struct LogsPayload {
    app_logs: Vec<String>,
    core_log_tail: String,
}

fn collect_diagnostics() -> SystemDiagnostics {
    let paths = PortablePaths::get();
    let core_exists = paths.sing_box_exe.exists();
    let wintun_exists = paths.wintun_dll.exists();
    let core_version = if core_exists {
        std::process::Command::new(&paths.sing_box_exe)
            .arg("version")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
            .unwrap_or_else(|| "Unknown".into())
    } else {
        "Missing".into()
    };

    SystemDiagnostics {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        is_admin: windows_net::is_elevated(),
        core_exists,
        wintun_exists,
        core_version,
        kill_switch_rules_present: windows_net::kill_switch_rules_present(),
        system_proxy_enabled: windows_net::is_system_proxy_enabled(),
        portable_root: paths.root_dir.to_string_lossy().to_string(),
        data_dir: paths.data_dir.to_string_lossy().to_string(),
    }
}

fn update_tray_visuals(app: &AppHandle, connected: bool, label: &str) {
    if let Some(tray) = app.tray_by_id("main-tray") {
        let icon_bytes = if connected { TRAY_ICON_CONN } else { TRAY_ICON_DISC };
        if let Ok(img) = Image::from_bytes(icon_bytes) {
            let _ = tray.set_icon(Some(img));
        }
        let tip = if connected {
            format!("VortexVPN - Protected ({label})")
        } else {
            "VortexVPN - Disconnected".to_string()
        };
        let _ = tray.set_tooltip(Some(tip));
    }
}

fn restore_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

#[tauri::command]
async fn get_bootstrap_state(core: State<'_, SharedCore>) -> Result<BootstrapPayload, String> {
    let settings = core.0.settings.read().await.clone();
    let profiles = core.0.profiles.read().await.clone();
    let mut telemetry = core.0.telemetry.read().await.clone();
    telemetry.is_admin = windows_net::is_elevated();
    telemetry.process_ram_mb = windows_net::get_process_ram_mb();
    let logs = core.0.logs.read().await.clone();
    let speedtests = storage::load_speedtests();
    let diagnostics = tokio::task::spawn_blocking(collect_diagnostics)
        .await
        .map_err(|e| format!("Diagnostics error: {e}"))?;
    let core_log_tail = read_core_log_tail(60);

    Ok(BootstrapPayload {
        settings,
        profiles,
        telemetry,
        diagnostics,
        speedtests,
        logs,
        core_log_tail,
    })
}

#[tauri::command]
async fn get_diagnostics() -> Result<SystemDiagnostics, String> {
    Ok(collect_diagnostics())
}

fn requires_tunnel_reload(old: &AppSettings, new: &AppSettings) -> bool {
    old.routing_mode != new.routing_mode
        || old.tun_stack != new.tun_stack
        || old.mtu != new.mtu
        || old.strict_route != new.strict_route
        || old.endpoint_independent_nat != new.endpoint_independent_nat
        || old.block_ipv6 != new.block_ipv6
        || old.kill_switch != new.kill_switch
        || old.auto_reconnect != new.auto_reconnect
        || old.reconnect_interval_secs != new.reconnect_interval_secs
        || old.dns_leak_shield != new.dns_leak_shield
        || old.dns_preset != new.dns_preset
        || old.custom_dns != new.custom_dns
        || old.enable_mux != new.enable_mux
        || old.tcp_keepalive_secs != new.tcp_keepalive_secs
        || old.optimize_web_quic != new.optimize_web_quic
        || old.auto_sni_insecure != new.auto_sni_insecure
        || old.tls_fragment != new.tls_fragment
        || old.priority_vpn_domains != new.priority_vpn_domains
        || old.direct_bypass_domains != new.direct_bypass_domains
        || old.mixed_port != new.mixed_port
        || old.clash_api_port != new.clash_api_port
}

#[tauri::command]
async fn save_settings(
    app: AppHandle,
    core: State<'_, SharedCore>,
    mut settings: AppSettings,
) -> Result<AppSettings, String> {
    settings.fast_defaults_v37 = true;
    storage::save_settings(&settings)?;
    let needs_reload = {
        let mut s = core.0.settings.write().await;
        let changed = requires_tunnel_reload(&s, &settings);
        *s = settings.clone();
        changed
    };
    {
        let mut t = core.0.telemetry.write().await;
        if matches!(t.phase, ConnectionPhase::Disconnected) {
            t.routing_mode = settings.routing_mode;
        }
    }
    if needs_reload {
        let reloaded = core.0.reload_if_connected(&app).await.unwrap_or(false);
        if !reloaded {
            core.0.emit_telemetry(&app).await;
        }
    } else {
        core.0.emit_telemetry(&app).await;
    }
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_changes_do_not_trigger_tunnel_reload() {
        let base = AppSettings::default();
        let mut ui_only = base.clone();
        ui_only.ui_theme = "midnight_purple".into();
        ui_only.minimize_to_tray = !base.minimize_to_tray;
        ui_only.trim_ram_on_minimize = !base.trim_ram_on_minimize;
        ui_only.selected_profile_id = Some("abc".into());
        assert!(!requires_tunnel_reload(&base, &ui_only));

        let mut net_change = base.clone();
        net_change.priority_vpn_domains.push("example.com".into());
        assert!(requires_tunnel_reload(&base, &net_change));
    }

    #[test]
    fn frontend_js_has_valid_syntax() {
        let js_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ui/app.js");
        let src = std::fs::read_to_string(&js_path).expect("read ui/app.js");
        assert!(!src.contains("let mut "), "Invalid Rust-style 'let mut' found in ui/app.js");
        if let Ok(out) = std::process::Command::new("node")
            .arg("--check")
            .arg(&js_path)
            .output()
        {
            assert!(
                out.status.success(),
                "node --check failed on ui/app.js: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
}

#[tauri::command]
async fn select_profile(
    core: State<'_, SharedCore>,
    profile_id: String,
) -> Result<AppSettings, String> {
    let mut s = core.0.settings.write().await;
    s.selected_profile_id = Some(profile_id);
    storage::save_settings(&s)?;
    Ok(s.clone())
}

#[tauri::command]
async fn import_configs(
    app: AppHandle,
    core: State<'_, SharedCore>,
    raw_text: String,
    group_name: Option<String>,
) -> Result<Vec<VpnProfile>, String> {
    let grp = group_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Imported".to_string());
    let imported = parser::parse_import_text(&raw_text, &grp)?;
    let count = imported.len();
    let imported_ids: Vec<String> = imported.iter().map(|p| p.id.clone()).collect();

    let all_profiles = {
        let mut guard = core.0.profiles.write().await;
        guard.extend(imported);
        storage::save_profiles(&guard)?;
        guard.clone()
    };

    // Auto-select first imported profile if none selected
    {
        let mut s = core.0.settings.write().await;
        if s.selected_profile_id.is_none() {
            if let Some(first) = all_profiles.first() {
                s.selected_profile_id = Some(first.id.clone());
                let _ = storage::save_settings(&s);
            }
        }
    }

    // Automatically measure ping for newly imported nodes (NetMod-style live ms badge)
    let core_ping = Arc::clone(&core.0);
    let app_ping = app.clone();
    tauri::async_runtime::spawn(async move {
        let results = core_ping.ping_profiles_by_ids(&imported_ids).await;
        if !results.is_empty() {
            let _ = app_ping.emit("vpn://profiles-pinged", results);
        }
    });

    core.0
        .push_log(Some(&app), format!("Imported {count} config profile(s) into '{grp}'"))
        .await;
    Ok(all_profiles)
}

#[tauri::command]
async fn import_subscription_url(
    app: AppHandle,
    core: State<'_, SharedCore>,
    url: String,
    group_name: Option<String>,
) -> Result<Vec<VpnProfile>, String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err("Subscription URL must start with http:// or https://".into());
    }
    let proxy_port = active_proxy_port(&core.0).await;
    let mut b = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(12))
        .read_timeout(std::time::Duration::from_secs(15))
        .user_agent("VortexVPN/1.0");
    if let Some(p) = proxy_port {
        if let Ok(px) = reqwest::Proxy::all(format!("http://127.0.0.1:{p}")) {
            b = b.proxy(px);
        }
    }
    let client = b.build().map_err(|e| format!("HTTP error: {e}"))?;
    let resp = client
        .get(trimmed)
        .send()
        .await
        .map_err(|e| format!("Failed fetching subscription: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Subscription HTTP status {}", resp.status()));
    }
    let body = resp
        .text()
        .await
        .map_err(|e| format!("Failed reading subscription body: {e}"))?;
    let grp = group_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Subscription".to_string());
    import_configs(app, core, body, Some(grp)).await
}

#[tauri::command]
async fn update_profile(
    app: AppHandle,
    core: State<'_, SharedCore>,
    profile: VpnProfile,
) -> Result<Vec<VpnProfile>, String> {
    let updated = {
        let mut guard = core.0.profiles.write().await;
        if let Some(pos) = guard.iter().position(|p| p.id == profile.id) {
            guard[pos] = profile.clone();
        } else {
            return Err("Profile not found".into());
        }
        storage::save_profiles(&guard)?;
        guard.clone()
    };
    core.0
        .push_log(Some(&app), format!("Updated config '{}'", profile.name))
        .await;
    Ok(updated)
}

#[tauri::command]
async fn delete_profile(
    core: State<'_, SharedCore>,
    profile_id: String,
) -> Result<Vec<VpnProfile>, String> {
    let updated = {
        let mut guard = core.0.profiles.write().await;
        guard.retain(|p| p.id != profile_id);
        storage::save_profiles(&guard)?;
        guard.clone()
    };
    {
        let mut s = core.0.settings.write().await;
        if s.selected_profile_id.as_deref() == Some(&profile_id) {
            s.selected_profile_id = updated.first().map(|p| p.id.clone());
            let _ = storage::save_settings(&s);
        }
    }
    Ok(updated)
}

#[tauri::command]
async fn connect_vpn(
    app: AppHandle,
    core: State<'_, SharedCore>,
    profile_id: String,
) -> Result<TelemetrySnapshot, String> {
    {
        let mut s = core.0.settings.write().await;
        s.selected_profile_id = Some(profile_id.clone());
        let _ = storage::save_settings(&s);
    }

    let res = core.0.connect(app.clone(), profile_id).await;
    let snap = core.0.telemetry.read().await.clone();
    if let Err(e) = res {
        update_tray_visuals(&app, false, "");
        return Err(e);
    }
    let name = snap.profile_name.as_deref().unwrap_or("VPN");
    update_tray_visuals(&app, true, name);
    Ok(snap)
}

#[tauri::command]
async fn disconnect_vpn(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<TelemetrySnapshot, String> {
    core.0.disconnect(Some(&app)).await?;
    update_tray_visuals(&app, false, "");
    Ok(core.0.telemetry.read().await.clone())
}

#[tauri::command]
async fn relaunch_as_admin(
    app: AppHandle,
    core: State<'_, SharedCore>,
    guard: State<'_, MutexHolder>,
    connect_profile_id: Option<String>,
) -> Result<(), String> {
    let _ = core.0.disconnect(None).await;
    if let Ok(mut g) = guard.0.lock() {
        *g = None; // Release single-instance mutex before elevated child starts
    }
    let arg = match connect_profile_id {
        Some(id) if !id.trim().is_empty() => format!("--handoff --connect {}", id.trim()),
        _ => "--handoff".to_string(),
    };
    windows_net::relaunch_elevated(&arg)?;
    app.exit(0);
    Ok(())
}

#[tauri::command]
async fn ping_all_profiles(core: State<'_, SharedCore>) -> Result<Vec<ProfilePingResult>, String> {
    Ok(core.0.ping_all_profiles().await)
}

#[tauri::command]
async fn run_speed_test_cmd(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<Vec<SpeedTestResult>, String> {
    let mode = core.0.settings.read().await.routing_mode;
    let mixed_port = core.0.active_mixed_port().await;
    let (is_connected, prof_name) = {
        let t = core.0.telemetry.read().await;
        (
            matches!(t.phase, ConnectionPhase::Connected),
            t.profile_name.clone().unwrap_or_else(|| "VPN".into()),
        )
    };

    core.0.speedtest_cancel.store(false, Ordering::Relaxed);
    let result = speedtest::run_speed_test(
        app.clone(),
        mode,
        is_connected,
        mixed_port,
        prof_name,
        Arc::clone(&core.0.speedtest_cancel),
    )
    .await?;
    let mut history = storage::load_speedtests();
    history.insert(0, result);
    if history.len() > 25 {
        history.truncate(25);
    }
    storage::save_speedtests(&history)?;
    core.0
        .push_log(
            Some(&app),
            format!(
                "Speed test done: {:.1} Mbps ↓ / {:.1} Mbps ↑ | Ping {:.0} ms",
                history[0].download_mbps, history[0].upload_mbps, history[0].ping_ms
            ),
        )
        .await;
    Ok(history)
}

#[tauri::command]
async fn cancel_speed_test_cmd(core: State<'_, SharedCore>) -> Result<(), String> {
    core.0.speedtest_cancel.store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
async fn check_site_access_cmd(
    core: State<'_, SharedCore>,
    target: String,
) -> Result<SiteCheckResult, String> {
    let mode = core.0.settings.read().await.routing_mode;
    let mixed_port = core.0.active_mixed_port().await;
    let is_connected = matches!(
        core.0.telemetry.read().await.phase,
        ConnectionPhase::Connected
    );
    speedtest::check_site_access(&target, mode, is_connected, mixed_port).await
}

#[tauri::command]
async fn read_clipboard_cmd() -> Result<String, String> {
    tokio::task::spawn_blocking(windows_net::read_clipboard_text)
        .await
        .map_err(|e| format!("Clipboard task error: {e}"))?
}

#[tauri::command]
async fn write_clipboard_cmd(text: String) -> Result<(), String> {
    tokio::task::spawn_blocking(move || windows_net::write_clipboard_text(&text))
        .await
        .map_err(|e| format!("Clipboard task error: {e}"))?
}

async fn active_proxy_port(core: &CoreState) -> Option<u16> {
    let connected = matches!(
        core.telemetry.read().await.phase,
        ConnectionPhase::Connected | ConnectionPhase::Connecting | ConnectionPhase::Reconnecting
    );
    if !connected {
        return None;
    }
    let mode = core.settings.read().await.routing_mode;
    if mode == RoutingMode::SystemProxy {
        Some(core.active_mixed_port().await)
    } else {
        None
    }
}

fn save_reconnect_marker(profile_id: Option<&str>) {
    let marker = PortablePaths::get().data_dir.join(".reconnect_after_update");
    if let Some(pid) = profile_id {
        let _ = std::fs::write(&marker, pid.as_bytes());
    } else {
        let _ = std::fs::remove_file(&marker);
    }
}

fn take_reconnect_marker() -> Option<String> {
    let marker = PortablePaths::get().data_dir.join(".reconnect_after_update");
    let pid = std::fs::read_to_string(&marker).ok()?;
    let _ = std::fs::remove_file(&marker);
    let clean = pid.trim().to_string();
    if clean.is_empty() { None } else { Some(clean) }
}

#[tauri::command]
async fn check_updates_cmd(core: State<'_, SharedCore>) -> Result<UpdateCheckResult, String> {
    let diag = collect_diagnostics();
    let (local_dir, manifest_url) = {
        let s = core.0.settings.read().await;
        (s.local_installer_dir.clone(), s.update_manifest_url.clone())
    };
    let proxy_port = active_proxy_port(&core.0).await;
    Ok(updater::check_updates(&local_dir, &manifest_url, &diag.core_version, proxy_port).await)
}

#[tauri::command]
async fn apply_local_app_update_cmd(
    app: AppHandle,
    core: State<'_, SharedCore>,
    guard: State<'_, MutexHolder>,
    installer_path: String,
) -> Result<(), String> {
    let active_pid = {
        let t = core.0.telemetry.read().await;
        if matches!(
            t.phase,
            ConnectionPhase::Connected | ConnectionPhase::Connecting | ConnectionPhase::Reconnecting
        ) {
            t.profile_id.clone()
        } else {
            None
        }
    };
    windows_net::launch_installer_update(&installer_path, true)?;
    save_reconnect_marker(active_pid.as_deref());
    let _ = core.0.disconnect(None).await;
    if let Ok(mut g) = guard.0.lock() {
        *g = None;
    }
    app.exit(0);
    Ok(())
}

#[tauri::command]
async fn apply_remote_app_update_cmd(
    app: AppHandle,
    core: State<'_, SharedCore>,
    guard: State<'_, MutexHolder>,
    download_url: String,
) -> Result<(), String> {
    let dest_dir = std::env::temp_dir()
        .join("VortexVPN-Updates")
        .to_string_lossy()
        .to_string();
    let proxy_port = active_proxy_port(&core.0).await;
    let exe_path =
        updater::download_remote_installer(&app, &download_url, &dest_dir, proxy_port).await?;
    let active_pid = {
        let t = core.0.telemetry.read().await;
        if matches!(
            t.phase,
            ConnectionPhase::Connected | ConnectionPhase::Connecting | ConnectionPhase::Reconnecting
        ) {
            t.profile_id.clone()
        } else {
            None
        }
    };
    windows_net::launch_installer_update(&exe_path, true)?;
    save_reconnect_marker(active_pid.as_deref());
    let _ = core.0.disconnect(None).await;
    if let Ok(mut g) = guard.0.lock() {
        *g = None;
    }
    app.exit(0);
    Ok(())
}

#[tauri::command]
async fn update_core_engine_cmd(
    app: AppHandle,
    core: State<'_, SharedCore>,
    download_url: String,
) -> Result<String, String> {
    // Keep VPN connected during the entire GitHub download so zero normal data is used
    let proxy_port = active_proxy_port(&core.0).await;
    let zip_path = updater::download_core_archive(&app, &download_url, proxy_port).await?;

    let (was_connected, active_pid) = {
        let t = core.0.telemetry.read().await;
        (
            matches!(
                t.phase,
                ConnectionPhase::Connected | ConnectionPhase::Connecting | ConnectionPhase::Reconnecting
            ),
            t.profile_id.clone(),
        )
    };
    if was_connected {
        core.0.pause_for_binary_swap(&app).await;
    }
    let install_res = tokio::task::spawn_blocking(move || updater::install_downloaded_core_archive(&zip_path))
        .await
        .map_err(|e| format!("Core install task failed: {e}"))?;

    if was_connected {
        if let Some(pid) = active_pid {
            if core.0.resume_after_binary_swap(&app, pid).await.is_ok() {
                let name = core
                    .0
                    .telemetry
                    .read()
                    .await
                    .profile_name
                    .clone()
                    .unwrap_or_else(|| "VPN".into());
                update_tray_visuals(&app, true, &name);
            }
        }
    }

    let msg = install_res?;
    core.0.push_log(Some(&app), msg.clone()).await;
    Ok(msg)
}

#[tauri::command]
async fn get_active_connections(core: State<'_, SharedCore>) -> Result<Vec<ActiveConnInfo>, String> {
    Ok(core.0.active_conns.read().await.clone())
}

#[tauri::command]
async fn get_logs(core: State<'_, SharedCore>) -> Result<LogsPayload, String> {
    Ok(LogsPayload {
        app_logs: core.0.logs.read().await.clone(),
        core_log_tail: read_core_log_tail(100),
    })
}

#[tauri::command]
async fn emergency_reset_network(
    app: AppHandle,
    core: State<'_, SharedCore>,
) -> Result<SystemDiagnostics, String> {
    let _ = core.0.disconnect(Some(&app)).await;
    windows_net::clear_kill_switch();
    let mixed_port = core.0.active_mixed_port().await;
    let _ = windows_net::set_system_proxy(false, mixed_port);
    windows_net::flush_dns();
    update_tray_visuals(&app, false, "");
    core.0
        .push_log(Some(&app), "Emergency network reset completed (Kill Switch & Proxy cleared)")
        .await;
    Ok(collect_diagnostics())
}

#[tauri::command]
async fn hide_to_tray(app: AppHandle, core: State<'_, SharedCore>) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
    if core.0.settings.read().await.trim_ram_on_minimize {
        tauri::async_runtime::spawn_blocking(windows_net::trim_process_memory);
    }
    Ok(())
}

#[tauri::command]
fn toggle_maximize_window(app: AppHandle) -> Result<bool, String> {
    let win = app
        .get_webview_window("main")
        .ok_or_else(|| "Main window not found".to_string())?;
    let currently_max = win.is_maximized().map_err(|e| format!("Window state error: {e}"))?;
    if currently_max {
        win.unmaximize().map_err(|e| format!("Unmaximize failed: {e}"))?;
        Ok(false)
    } else {
        win.maximize().map_err(|e| format!("Maximize failed: {e}"))?;
        Ok(true)
    }
}

#[tauri::command]
async fn quit_app(app: AppHandle, core: State<'_, SharedCore>) -> Result<(), String> {
    let _ = core.0.disconnect(None).await;
    app.exit(0);
    Ok(())
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let is_handoff = args.iter().any(|a| a == "--handoff");
    let Some(instance_guard) = windows_net::try_acquire_single_instance(is_handoff) else {
        return;
    };

    let settings = storage::load_settings();
    let profiles = storage::load_profiles();
    let core_state = Arc::new(CoreState::new(settings.clone(), profiles));

    // Recover cleanly if a previous crash left Kill Switch firewall rules or proxy active
    if windows_net::is_elevated() && windows_net::kill_switch_rules_present() {
        windows_net::clear_kill_switch();
    }
    if windows_net::is_system_proxy_enabled() {
        let _ = windows_net::set_system_proxy(false, settings.mixed_port);
    }

    // Parse optional --connect <profile_id> CLI handoff arg or post-update reconnect marker
    let auto_connect_id = args
        .windows(2)
        .find(|w| w[0] == "--connect")
        .map(|w| w[1].clone())
        .or_else(take_reconnect_marker);

    let core_for_setup = Arc::clone(&core_state);
    let core_for_close = Arc::clone(&core_state);

    tauri::Builder::default()
        .manage(SharedCore(core_state))
        .manage(MutexHolder(std::sync::Mutex::new(Some(instance_guard))))
        .invoke_handler(tauri::generate_handler![
            get_bootstrap_state,
            get_diagnostics,
            save_settings,
            select_profile,
            import_configs,
            import_subscription_url,
            update_profile,
            delete_profile,
            connect_vpn,
            disconnect_vpn,
            relaunch_as_admin,
            ping_all_profiles,
            run_speed_test_cmd,
            cancel_speed_test_cmd,
            check_site_access_cmd,
            read_clipboard_cmd,
            write_clipboard_cmd,
            check_updates_cmd,
            apply_local_app_update_cmd,
            apply_remote_app_update_cmd,
            update_core_engine_cmd,
            get_active_connections,
            get_logs,
            emergency_reset_network,
            hide_to_tray,
            toggle_maximize_window,
            quit_app,
        ])
        .setup(move |app| {
            let paths = PortablePaths::get();
            let main_win = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("VortexVPN")
                .inner_size(1100.0, 740.0)
                .min_inner_size(940.0, 640.0)
                .maximizable(true)
                .resizable(true)
                .center()
                .decorations(false)
                .data_directory(paths.webview_dir.clone())
                .build()?;

            if let Ok(icon) = Image::from_bytes(include_bytes!("../icons/icon.png")) {
                let _ = main_win.set_icon(icon);
            }

            // Build System Tray
            let show_i = MenuItem::with_id(app, "show", "Open VortexVPN", true, None::<&str>)?;
            let toggle_i =
                MenuItem::with_id(app, "toggle", "Connect / Disconnect", true, None::<&str>)?;
            let reset_i = MenuItem::with_id(
                app,
                "reset_net",
                "Emergency Reset Network",
                true,
                None::<&str>,
            )?;
            let sep = PredefinedMenuItem::separator(app)?;
            let quit_i = MenuItem::with_id(app, "quit", "Quit (Clean Disconnect)", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_i, &toggle_i, &reset_i, &sep, &quit_i])?;

            let tray_img = Image::from_bytes(TRAY_ICON_DISC)?;
            let core_menu = Arc::clone(&core_for_setup);
            TrayIconBuilder::with_id("main-tray")
                .icon(tray_img)
                .tooltip("VortexVPN - Disconnected")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        restore_main_window(tray.app_handle());
                    }
                })
                .on_menu_event(move |app, event| {
                    let core = Arc::clone(&core_menu);
                    let app_h = app.clone();
                    match event.id.as_ref() {
                        "show" => restore_main_window(&app_h),
                        "toggle" => {
                            tauri::async_runtime::spawn(async move {
                                let connected = matches!(
                                    core.telemetry.read().await.phase,
                                    ConnectionPhase::Connected | ConnectionPhase::Connecting | ConnectionPhase::Reconnecting
                                );
                                if connected {
                                    let _ = core.disconnect(Some(&app_h)).await;
                                    update_tray_visuals(&app_h, false, "");
                                } else {
                                    let pid = core.settings.read().await.selected_profile_id.clone();
                                    if let Some(id) = pid {
                                        match core.connect(app_h.clone(), id).await {
                                            Ok(_) => {
                                                let name = core
                                                    .telemetry
                                                    .read()
                                                    .await
                                                    .profile_name
                                                    .clone()
                                                    .unwrap_or_else(|| "VPN".into());
                                                update_tray_visuals(&app_h, true, &name);
                                            }
                                            Err(e) => {
                                                let _ = app_h.emit("vpn://error", e);
                                                restore_main_window(&app_h);
                                            }
                                        }
                                    } else {
                                        restore_main_window(&app_h);
                                    }
                                }
                            });
                        }
                        "reset_net" => {
                            tauri::async_runtime::spawn(async move {
                                let _ = core.disconnect(Some(&app_h)).await;
                                let port = core.active_mixed_port().await;
                                let _ = tokio::task::spawn_blocking(move || {
                                    windows_net::clear_kill_switch();
                                    let _ = windows_net::set_system_proxy(false, port);
                                    windows_net::flush_dns();
                                })
                                .await;
                                update_tray_visuals(&app_h, false, "");
                            });
                        }
                        "quit" => {
                            tauri::async_runtime::spawn(async move {
                                let _ = core.disconnect(None).await;
                                app_h.exit(0);
                            });
                        }
                        _ => {}
                    }
                })
                .build(app)?;

            // Auto-connect if launched via elevated handoff
            if let Some(pid) = auto_connect_id {
                let core_ac = Arc::clone(&core_for_setup);
                let app_ac = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(350)).await;
                    if let Ok(_) = core_ac.connect(app_ac.clone(), pid).await {
                        let name = core_ac
                            .telemetry
                            .read()
                            .await
                            .profile_name
                            .clone()
                            .unwrap_or_else(|| "VPN".into());
                        update_tray_visuals(&app_ac, true, &name);
                    }
                });
            }

            // Trim startup memory pages cleanly once WebView settles
            tauri::async_runtime::spawn(async {
                tokio::time::sleep(std::time::Duration::from_millis(1600)).await;
                windows_net::trim_process_memory();
            });

            Ok(())
        })
        .on_window_event(move |window, event| {
            let core = Arc::clone(&core_for_close);
            if let WindowEvent::CloseRequested { api, .. } = event {
                let (min_to_tray, trim_ram) = core
                    .settings
                    .try_read()
                    .map(|s| (s.minimize_to_tray, s.trim_ram_on_minimize))
                    .unwrap_or((true, true));
                if min_to_tray {
                    api.prevent_close();
                    let _ = window.hide();
                    if trim_ram {
                        tauri::async_runtime::spawn_blocking(windows_net::trim_process_memory);
                    }
                } else {
                    api.prevent_close();
                    let app_h = window.app_handle().clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = core.disconnect(None).await;
                        app_h.exit(0);
                    });
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running VortexVPN");
}
