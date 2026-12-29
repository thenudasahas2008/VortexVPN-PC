use crate::config_builder::build_sing_box_config_with_interface;
use crate::models::{
    ActiveConnInfo, AppSettings, ConnectionPhase, ProfilePingResult, RoutingMode, TelemetrySnapshot,
    VpnProfile,
};
use crate::storage::PortablePaths;
use crate::windows_net;
use chrono::Utc;
use futures_util::StreamExt;
use serde_json::Value;
use std::fs;
use std::net::Ipv4Addr;
use std::os::windows::process::CommandExt;
use std::process::Stdio;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};
use tokio::net::TcpStream;
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, RwLock};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use uuid::Uuid;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct CoreState {
    pub settings: RwLock<AppSettings>,
    pub profiles: RwLock<Vec<VpnProfile>>,
    pub telemetry: RwLock<TelemetrySnapshot>,
    pub active_conns: RwLock<Vec<ActiveConnInfo>>,
    pub logs: RwLock<Vec<String>>,
    desired_connected: RwLock<bool>,
    active_profile: RwLock<Option<VpnProfile>>,
    child: Mutex<Option<Child>>,
    clash_secret: String,
    active_mixed_port: RwLock<u16>,
    active_clash_port: RwLock<u16>,
    session_generation: Mutex<u64>,
    http_client: reqwest::Client,
    last_ws_traffic_at: Mutex<Option<Instant>>,
    prev_conn_totals: Mutex<Option<(Instant, u64, u64)>>,
    session_base_down: Mutex<u64>,
    session_base_up: Mutex<u64>,
    cur_core_down: Mutex<u64>,
    cur_core_up: Mutex<u64>,
    connect_op_lock: Mutex<()>,
    cached_server_ips: RwLock<std::collections::HashMap<String, Vec<Ipv4Addr>>>,
    pub speedtest_cancel: Arc<AtomicBool>,
}

impl CoreState {
    pub fn new(settings: AppSettings, profiles: Vec<VpnProfile>) -> Self {
        let is_admin = windows_net::is_elevated();
        let initial = TelemetrySnapshot {
            phase: ConnectionPhase::Disconnected,
            routing_mode: settings.routing_mode,
            is_admin,
            process_ram_mb: windows_net::get_process_ram_mb(),
            ..Default::default()
        };
        let http_client = reqwest::Client::builder()
            .no_proxy()
            .pool_max_idle_per_host(2)
            .timeout(Duration::from_secs(7))
            .build()
            .unwrap_or_default();

        let initial_mixed = settings.mixed_port;
        let initial_clash = settings.clash_api_port;
        Self {
            settings: RwLock::new(settings),
            profiles: RwLock::new(profiles),
            telemetry: RwLock::new(initial),
            active_conns: RwLock::new(Vec::new()),
            logs: RwLock::new(Vec::new()),
            desired_connected: RwLock::new(false),
            active_profile: RwLock::new(None),
            child: Mutex::new(None),
            clash_secret: Uuid::new_v4().to_string(),
            active_mixed_port: RwLock::new(initial_mixed),
            active_clash_port: RwLock::new(initial_clash),
            session_generation: Mutex::new(0),
            http_client,
            last_ws_traffic_at: Mutex::new(None),
            prev_conn_totals: Mutex::new(None),
            session_base_down: Mutex::new(0),
            session_base_up: Mutex::new(0),
            cur_core_down: Mutex::new(0),
            cur_core_up: Mutex::new(0),
            connect_op_lock: Mutex::new(()),
            cached_server_ips: RwLock::new(std::collections::HashMap::new()),
            speedtest_cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub async fn active_mixed_port(&self) -> u16 {
        *self.active_mixed_port.read().await
    }

    pub async fn push_log(&self, app: Option<&AppHandle>, msg: impl Into<String>) {
        let line = format!("[{}] {}", Utc::now().format("%H:%M:%S"), msg.into());
        {
            let mut logs = self.logs.write().await;
            logs.push(line.clone());
            if logs.len() > 250 {
                let excess = logs.len() - 250;
                logs.drain(0..excess);
            }
        }
        if let Some(a) = app {
            let _ = a.emit("vpn://log", line);
        }
    }

    pub async fn emit_telemetry(&self, app: &AppHandle) {
        let snap = {
            let mut t = self.telemetry.write().await;
            t.is_admin = windows_net::is_elevated();
            t.process_ram_mb = windows_net::get_process_ram_mb();
            t.clone()
        };
        let _ = app.emit("vpn://telemetry", snap);
    }

    pub async fn connect(self: &Arc<Self>, app: AppHandle, profile_id: String) -> Result<(), String> {
        let _op_guard = self.connect_op_lock.lock().await;
        let paths = PortablePaths::get();
        if !paths.sing_box_exe.exists() {
            return Err("Core engine missing: core/sing-box.exe not found".into());
        }

        let profile = {
            let list = self.profiles.read().await;
            list.iter()
                .find(|p| p.id == profile_id)
                .cloned()
                .ok_or("Selected profile not found")?
        };
        let settings = self.settings.read().await.clone();

        if settings.routing_mode == RoutingMode::Tun && !windows_net::is_elevated() {
            return Err("ADMIN_REQUIRED_FOR_TUN".into());
        }

        // Stop any existing session before starting a fresh one
        self.stop_process_only().await;
        *self.session_base_down.lock().await = 0;
        *self.session_base_up.lock().await = 0;
        *self.cur_core_down.lock().await = 0;
        *self.cur_core_up.lock().await = 0;
        *self.last_ws_traffic_at.lock().await = None;
        *self.prev_conn_totals.lock().await = None;

        let gen = {
            let mut g = self.session_generation.lock().await;
            *g += 1;
            *g
        };

        *self.desired_connected.write().await = true;
        *self.active_profile.write().await = Some(profile.clone());

        {
            let mut t = self.telemetry.write().await;
            t.phase = ConnectionPhase::Connecting;
            t.profile_id = Some(profile.id.clone());
            t.profile_name = Some(profile.name.clone());
            t.protocol = Some(profile.protocol.label().to_string());
            t.routing_mode = settings.routing_mode;
            t.last_error = None;
            t.tunnel_warning = None;
            t.up_bps = 0;
            t.down_bps = 0;
            t.total_up_bytes = 0;
            t.total_down_bytes = 0;
            t.ping_ms = None;
            t.exit_ip = None;
            t.reconnect_count = 0;
        }
        self.emit_telemetry(&app).await;
        self.push_log(
            Some(&app),
            format!(
                "Starting {} ({}) in {:?} mode...",
                profile.name,
                profile.protocol.label(),
                settings.routing_mode
            ),
        )
        .await;
        if settings.routing_mode == RoutingMode::Tun && !profile.protocol.supports_udp() {
            self.push_log(
                Some(&app),
                "Note: SSH carries TCP only; full UDP apps require VLESS, VMess, Trojan, HY2, TUIC or WireGuard",
            )
            .await;
        }

        if let Err(err) = self.spawn_tunnel(&app, &profile, &settings).await {
            *self.desired_connected.write().await = false;
            windows_net::set_vpn_keep_awake(false);
            windows_net::clear_kill_switch();
            let active_mixed = self.active_mixed_port().await;
            let _ = windows_net::set_system_proxy(false, active_mixed);
            {
                let mut t = self.telemetry.write().await;
                t.phase = ConnectionPhase::Disconnected;
                t.kill_switch_active = false;
                t.tun_interface_up = false;
                t.last_error = if err == "Disconnected by user" {
                    None
                } else {
                    Some(err.clone())
                };
            }
            self.emit_telemetry(&app).await;
            if err == "Disconnected by user" {
                self.push_log(Some(&app), "Connect cancelled cleanly by user").await;
                return Ok(());
            }
            self.push_log(Some(&app), format!("Connect failed: {err}")).await;
            return Err(err);
        }

        windows_net::set_vpn_keep_awake(true);

        // Spawn background guardian + live telemetry stream for this session generation
        let state_bg = Arc::clone(self);
        let app_bg = app.clone();
        tokio::spawn(async move {
            state_bg.run_session_guardian(app_bg, gen).await;
        });

        Ok(())
    }

    async fn spawn_tunnel(
        &self,
        app: &AppHandle,
        profile: &VpnProfile,
        settings: &AppSettings,
    ) -> Result<(), String> {
        let paths = PortablePaths::get();

        // Resolve VPN server IPv4 BEFORE firewall Kill Switch locks non-TUN interfaces;
        // fall back to cached IPv4s if DNS TTL expired (~1h) while Kill Switch is armed during reconnect.
        let server_ips: Vec<Ipv4Addr> = if !profile.server.trim().is_empty() && profile.server != "custom" {
            let cache_key = format!("{}:{}", profile.server.trim(), profile.port);
            let ips = windows_net::resolve_server_ipv4s(&profile.server, profile.port);
            if !ips.is_empty() {
                self.cached_server_ips.write().await.insert(cache_key, ips.clone());
                ips
            } else if let Some(cached) = self.cached_server_ips.read().await.get(&cache_key).cloned() {
                self.push_log(
                    Some(app),
                    format!("Using cached server IPv4 for '{}' during reconnect", profile.server.trim()),
                )
                .await;
                cached
            } else {
                return Err(format!(
                    "Could not resolve server IPv4 for '{}'. Check your internet connection.",
                    profile.server.trim()
                ));
            }
        } else {
            Vec::new()
        };
        let pinned_ip = if server_ips.len() > 1 {
            let mut best: Option<(u32, Ipv4Addr)> = None;
            for &ip in &server_ips {
                let rtt = measure_tcp_rtt(&ip.to_string(), profile.port).await.unwrap_or(99_999);
                if best.is_none_or(|(b_rtt, _)| rtt < b_rtt) {
                    best = Some((rtt, ip));
                }
            }
            best.map(|(_, ip)| ip.to_string())
        } else {
            server_ips.first().map(|ip| ip.to_string())
        };
        if let Some(ref ip) = pinned_ip {
            self.push_log(Some(app), format!("Resolved node {} -> {}", profile.server, ip))
                .await;
        }

        // Single-shot preflight: kills orphan core, clears competing firewall rules & probes physical/VPN adapters
        let core_exe_clone = paths.sing_box_exe.clone();
        let preflight = tokio::task::spawn_blocking(move || windows_net::run_connect_preflight(&core_exe_clone))
            .await
            .ok();
        if !*self.desired_connected.read().await {
            return Err("Disconnected by user".into());
        }
        let _ = fs::remove_file(&paths.cache_db_file);

        let physical_iface = preflight.as_ref().and_then(|p| p.physical_iface.clone());
        let competing = preflight.as_ref().map(|p| p.competing_adapters.clone()).unwrap_or_default();
        let cleared_fw = preflight.as_ref().map(|p| p.cleared_fw_rules).unwrap_or(0);

        if cleared_fw > 0 {
            self.push_log(
                Some(app),
                format!("Cleared {cleared_fw} blocking X-Tunnel firewall rule(s) so VortexVPN can connect cleanly"),
            )
            .await;
        }

        let mixed_port = pick_available_port(settings.mixed_port, None);
        let clash_port = pick_available_port(settings.clash_api_port, Some(mixed_port));
        *self.active_mixed_port.write().await = mixed_port;
        *self.active_clash_port.write().await = clash_port;

        let mut effective_settings = settings.clone();
        effective_settings.mixed_port = mixed_port;
        effective_settings.clash_api_port = clash_port;
        if mixed_port != settings.mixed_port || clash_port != settings.clash_api_port {
            self.push_log(
                Some(app),
                format!(
                    "Local port {} was busy; automatically switched to free port {} (API {})",
                    settings.mixed_port, mixed_port, clash_port
                ),
            )
            .await;
        }

        let effective_default_iface = if competing.is_empty() {
            None
        } else {
            physical_iface.as_deref()
        };
        if let Some(iface) = effective_default_iface {
            self.push_log(
                Some(app),
                format!("Locked outbound traffic to physical interface: {iface} (competing adapter detected)"),
            )
            .await;
        }
        if !competing.is_empty() {
            self.push_log(
                Some(app),
                format!(
                    "Notice: Another VPN adapter is active ({}) - close it if routes conflict",
                    competing.join(", ")
                ),
            )
            .await;
        }

        let cfg = build_sing_box_config_with_interface(
            profile,
            &effective_settings,
            &self.clash_secret,
            Some(effective_settings.routing_mode),
            pinned_ip.as_deref(),
            effective_default_iface,
        )?;
        let cfg_text =
            serde_json::to_string_pretty(&cfg).map_err(|e| format!("Config JSON error: {e}"))?;
        fs::write(&paths.active_config_file, &cfg_text)
            .map_err(|e| format!("Failed writing active-config.json: {e}"))?;

        // Validate config with sing-box check before spawning (retry briefly on Windows Defender/handle os error 32)
        let mut check_res = None;
        for attempt in 0..8u8 {
            match std::process::Command::new(&paths.sing_box_exe)
                .args(["check", "-c", &paths.active_config_file.to_string_lossy()])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
            {
                Ok(out) => {
                    check_res = Some(Ok(out));
                    break;
                }
                Err(e) if e.raw_os_error() == Some(32) && attempt < 7 => {
                    if attempt == 2 {
                        let _ = std::process::Command::new("taskkill.exe")
                            .args(["/F", "/IM", "sing-box.exe"])
                            .creation_flags(CREATE_NO_WINDOW)
                            .output();
                    }
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
                Err(e) => {
                    check_res = Some(Err(format!("Failed running sing-box check: {e}")));
                    break;
                }
            }
        }
        let check = check_res.unwrap_or_else(|| Err("Failed running sing-box check: timeout".into()))?;
        if !check.status.success() {
            let err_txt = strip_ansi_codes(&format!(
                "{} {}",
                String::from_utf8_lossy(&check.stdout),
                String::from_utf8_lossy(&check.stderr)
            ));
            return Err(format!("Config validation failed: {}", err_txt.trim()));
        }

        // Clear old log file to keep disk compact
        let _ = fs::write(&paths.core_log_file, "");

        // Apply Kill Switch before starting TUN if enabled and elevated
        let mut ks_active = false;
        if effective_settings.routing_mode == RoutingMode::Tun && effective_settings.kill_switch {
            if windows_net::is_elevated() {
                match windows_net::apply_kill_switch(&server_ips) {
                    Ok(_) => {
                        ks_active = true;
                        self.push_log(Some(app), "Kill Switch armed (0-byte direct leak protection)")
                            .await;
                    }
                    Err(e) => {
                        self.push_log(Some(app), format!("Kill Switch warning: {e}")).await;
                    }
                }
            }
        }

        // Preserve accumulated totals before restarting core
        {
            let cd = std::mem::take(&mut *self.cur_core_down.lock().await);
            let cu = std::mem::take(&mut *self.cur_core_up.lock().await);
            *self.session_base_down.lock().await += cd;
            *self.session_base_up.lock().await += cu;
            *self.prev_conn_totals.lock().await = None;
        }

        // Capture stderr of sing-box to diagnose any unexpected exit without losing core logs
        let stderr_path = paths.data_dir.join("sing-box-stderr.log");

        // Start sing-box with ABOVE_NORMAL_PRIORITY_CLASS (0x8000); retry cleanly if AV/handle briefly locks sing-box.exe (os error 32)
        let mut child_opt = None;
        let mut last_spawn_err = String::new();
        for attempt in 0..10u8 {
            let stderr_cfg = fs::File::create(&stderr_path)
                .map(Stdio::from)
                .unwrap_or_else(|_| Stdio::null());
            match Command::new(&paths.sing_box_exe)
                .args([
                    "run",
                    "-c",
                    &paths.active_config_file.to_string_lossy(),
                    "-D",
                    &paths.core_dir.to_string_lossy(),
                ])
                .env("GOGC", "200")
                .creation_flags(CREATE_NO_WINDOW | 0x0000_8000)
                .stdout(Stdio::null())
                .stderr(stderr_cfg)
                .spawn()
            {
                Ok(c) => {
                    child_opt = Some(c);
                    break;
                }
                Err(e) if e.raw_os_error() == Some(32) && attempt < 9 => {
                    last_spawn_err = e.to_string();
                    if attempt == 2 || attempt == 5 {
                        let _ = std::process::Command::new("taskkill.exe")
                            .args(["/F", "/IM", "sing-box.exe"])
                            .creation_flags(CREATE_NO_WINDOW)
                            .output();
                    }
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
                Err(e) => {
                    return Err(format!("Failed starting sing-box.exe: {e}"));
                }
            }
        }
        let mut child = child_opt
            .ok_or_else(|| format!("Failed starting sing-box.exe: {last_spawn_err}"))?;

        // Wait up to 6s for Clash API readiness & verify process stayed alive
        let api_url = format!("http://127.0.0.1:{clash_port}/version");
        let mut ready = false;
        for _ in 0..30 {
            if !*self.desired_connected.read().await {
                let _ = child.kill().await;
                let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
                return Err("Disconnected by user".into());
            }
            if let Ok(Some(status)) = child.try_wait() {
                let tail = read_core_log_tail(12);
                return Err(format!("sing-box exited early ({status}). {tail}"));
            }
            if let Ok(resp) = self
                .http_client
                .get(&api_url)
                .header("Authorization", format!("Bearer {}", self.clash_secret))
                .send()
                .await
            {
                if resp.status().is_success() {
                    ready = true;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }

        if !ready || !*self.desired_connected.read().await {
            let _ = child.kill().await;
            let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
            if !*self.desired_connected.read().await {
                return Err("Disconnected by user".into());
            }
            let tail = read_core_log_tail(12);
            return Err(format!("Tunnel core timed out initializing. {tail}"));
        }

        *self.child.lock().await = Some(child);

        if effective_settings.routing_mode == RoutingMode::SystemProxy {
            windows_net::set_system_proxy(true, mixed_port)?;
            self.push_log(
                Some(app),
                format!("System Proxy enabled on 127.0.0.1:{mixed_port}"),
            )
            .await;
        } else {
            windows_net::flush_dns();
            if windows_net::is_elevated() {
                static UWP_DONE: std::sync::OnceLock<()> = std::sync::OnceLock::new();
                if UWP_DONE.set(()).is_ok() {
                    tokio::task::spawn_blocking(|| {
                        let _ = windows_net::fix_xbox_uwp_loopback();
                    });
                }
            }
        }

        let now_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let tun_up = settings.routing_mode == RoutingMode::Tun;
        let conflict_warning = if competing.is_empty() {
            None
        } else {
            Some(format!(
                "Another VPN ({}) is running and hijacking Windows routes! Close it or Discord, games & browsers will stall.",
                competing.join(", ")
            ))
        };

        {
            let mut t = self.telemetry.write().await;
            t.phase = ConnectionPhase::Connected;
            t.kill_switch_active = ks_active;
            t.tun_interface_up = tun_up;
            t.connected_since_epoch = Some(now_epoch);
            t.last_error = None;
            t.tunnel_warning = conflict_warning;
        }
        self.emit_telemetry(app).await;
        self.push_log(Some(app), "Tunnel connected and active").await;

        Ok(())
    }

    async fn stop_process_only(&self) {
        let mut guard = self.child.lock().await;
        if let Some(mut c) = guard.take() {
            let _ = c.kill().await;
            let _ = tokio::time::timeout(Duration::from_secs(2), c.wait()).await;
        }
    }

    /// Briefly pauses sing-box during an in-place core binary update while keeping Kill Switch armed
    /// and never transitioning telemetry to Disconnected.
    pub async fn pause_for_binary_swap(&self, app: &AppHandle) {
        let _op_guard = self.connect_op_lock.lock().await;
        {
            let mut g = self.session_generation.lock().await;
            *g += 1;
        }
        {
            let mut t = self.telemetry.write().await;
            t.phase = ConnectionPhase::Reconnecting;
            t.up_bps = 0;
            t.down_bps = 0;
        }
        self.emit_telemetry(app).await;
        self.push_log(Some(app), "Swapping core binary seamlessly (Kill Switch remains armed)...")
            .await;
        self.stop_process_only().await;
    }

    pub async fn resume_after_binary_swap(self: &Arc<Self>, app: &AppHandle, profile_id: String) -> Result<(), String> {
        let _op_guard = self.connect_op_lock.lock().await;
        let profile = {
            let list = self.profiles.read().await;
            list.iter()
                .find(|p| p.id == profile_id)
                .cloned()
                .ok_or("Active profile not found after core update")?
        };
        let settings = self.settings.read().await.clone();
        let gen = {
            let mut g = self.session_generation.lock().await;
            *g += 1;
            *g
        };
        *self.desired_connected.write().await = true;
        *self.active_profile.write().await = Some(profile.clone());

        self.spawn_tunnel(app, &profile, &settings).await?;

        let state_bg = Arc::clone(self);
        let app_bg = app.clone();
        tokio::spawn(async move {
            state_bg.run_session_guardian(app_bg, gen).await;
        });
        Ok(())
    }

    pub async fn disconnect(&self, app: Option<&AppHandle>) -> Result<(), String> {
        // Cancel any in-flight connect/reconnect immediately so guardian & spawn_tunnel abort cleanly
        *self.desired_connected.write().await = false;
        {
            let mut g = self.session_generation.lock().await;
            *g += 1;
        }
        {
            let mut t = self.telemetry.write().await;
            t.phase = ConnectionPhase::Disconnecting;
            t.up_bps = 0;
            t.down_bps = 0;
        }
        if let Some(a) = app {
            self.emit_telemetry(a).await;
        }

        self.stop_process_only().await;
        let _op_guard =
            tokio::time::timeout(Duration::from_secs(4), self.connect_op_lock.lock())
                .await
                .ok();
        self.stop_process_only().await;

        *self.session_base_down.lock().await = 0;
        *self.session_base_up.lock().await = 0;
        *self.cur_core_down.lock().await = 0;
        *self.cur_core_up.lock().await = 0;
        *self.last_ws_traffic_at.lock().await = None;
        *self.prev_conn_totals.lock().await = None;

        let active_mixed = self.active_mixed_port().await;
        let _ = tokio::task::spawn_blocking(move || {
            windows_net::set_vpn_keep_awake(false);
            windows_net::clear_kill_switch();
            let _ = windows_net::set_system_proxy(false, active_mixed);
            windows_net::flush_dns();
        })
        .await;

        {
            let mut t = self.telemetry.write().await;
            t.phase = ConnectionPhase::Disconnected;
            t.profile_id = None;
            t.kill_switch_active = false;
            t.tun_interface_up = false;
            t.up_bps = 0;
            t.down_bps = 0;
            t.active_connections = 0;
            t.ping_ms = None;
            t.tunnel_warning = None;
            t.connected_since_epoch = None;
            t.exit_ip = None;
        }
        *self.active_profile.write().await = None;
        *self.active_conns.write().await = Vec::new();
        if let Some(a) = app {
            self.emit_telemetry(a).await;
            self.push_log(Some(a), "Disconnected cleanly; firewall & proxy restored")
                .await;
        }
        Ok(())
    }

    async fn run_session_guardian(self: Arc<Self>, app: AppHandle, gen: u64) {
        let secret = self.clash_secret.clone();

        // Spawn WebSocket live traffic reader task
        let state_ws = Arc::clone(&self);
        let app_ws = app.clone();
        tokio::spawn(async move {
            state_ws.traffic_ws_loop(app_ws, gen, secret).await;
        });

        // Probe exit IP cleanly once tunnel settles
        let state_ip = Arc::clone(&self);
        let app_ip = app.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(800)).await;
            if *state_ip.session_generation.lock().await != gen {
                return;
            }
            let mode = state_ip.settings.read().await.routing_mode;
            let mixed_port = state_ip.active_mixed_port().await;
            if let Some(ip) = probe_exit_ip(mode, mixed_port).await {
                if *state_ip.session_generation.lock().await == gen {
                    state_ip.telemetry.write().await.exit_ip = Some(ip);
                    state_ip.emit_telemetry(&app_ip).await;
                }
            }
        });

            // Immediate end-to-end tunnel probe at startup + early warmup retry so Ping pill lights up fast
        let state_probe = Arc::clone(&self);
        let app_probe = app.clone();
        tokio::spawn(async move {
            for delay_ms in [280u64, 950u64] {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                if *state_probe.session_generation.lock().await != gen
                    || !*state_probe.desired_connected.read().await
                {
                    return;
                }
                let clash_port = *state_probe.active_clash_port.read().await;
                let ok = state_probe.poll_proxy_delay(clash_port).await;
                state_probe.emit_telemetry(&app_probe).await;
                if ok {
                    return;
                }
            }
        });

        let mut tick: u64 = 0;
        let mut stale_health_streak: u32 = 0;
        let mut last_observed_down_bytes: u64 = 0;
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;

            if *self.session_generation.lock().await != gen || !*self.desired_connected.read().await {
                break;
            }

            // Check if sing-box process died unexpectedly
            let crash_status = {
                let mut guard = self.child.lock().await;
                match guard.as_mut() {
                    Some(c) => match c.try_wait() {
                        Ok(Some(st)) => Some(format!("{st}")),
                        Ok(None) => None,
                        Err(e) => Some(format!("wait error: {e}")),
                    },
                    None => Some("no child process".into()),
                }
            };

            if let Some(status_txt) = crash_status {
                stale_health_streak = 0;
                last_observed_down_bytes = 0;
                let settings = self.settings.read().await.clone();
                if !settings.auto_reconnect {
                    self.push_log(Some(&app), format!("Core stopped ({status_txt}); auto-reconnect is disabled"))
                        .await;
                    let _ = self.disconnect(Some(&app)).await;
                    break;
                }

                let tail = read_core_log_tail(6);
                let tail_one_line = tail.lines().rev().take(2).collect::<Vec<_>>().join(" | ");

                // Keep Kill Switch armed during Reconnecting so 0 bytes leak!
                {
                    let mut t = self.telemetry.write().await;
                    t.phase = ConnectionPhase::Reconnecting;
                    t.up_bps = 0;
                    t.down_bps = 0;
                    t.reconnect_count += 1;
                }
                self.emit_telemetry(&app).await;
                self.push_log(
                    Some(&app),
                    format!(
                        "Tunnel dropped ({status_txt}). {} Reconnecting in {}s...",
                        if tail_one_line.is_empty() { String::new() } else { format!("Reason: {tail_one_line}.") },
                        settings.reconnect_interval_secs
                    ),
                )
                .await;

                tokio::time::sleep(Duration::from_secs(settings.reconnect_interval_secs.max(1))).await;
                if *self.session_generation.lock().await != gen || !*self.desired_connected.read().await {
                    break;
                }
                if let Some(profile) = self.active_profile.read().await.clone() {
                    let _op_guard = self.connect_op_lock.lock().await;
                    if *self.session_generation.lock().await != gen || !*self.desired_connected.read().await {
                        break;
                    }
                    if let Err(e) = self.spawn_tunnel(&app, &profile, &settings).await {
                        self.push_log(Some(&app), format!("Reconnect attempt failed: {e}"))
                            .await;
                    } else {
                        windows_net::flush_dns();
                    }
                }
                continue;
            }

            // Poll active connections every 1s (also drives fallback speed calculation).
            // Only count DOWNLOAD bytes (actual data returned by the remote server) as proof of life
            // so upload-only DNS/SYN retry loops (e.g. 0 KB down / 1.7 KB up) never mask a dead tunnel.
            tick += 1;
            let clash_port = *self.active_clash_port.read().await;
            self.poll_connections(clash_port).await;
            if tick % 5 == 0 {
                let cur_down = *self.cur_core_down.lock().await;
                let down_flowing = cur_down > last_observed_down_bytes;
                last_observed_down_bytes = cur_down;

                if down_flowing {
                    stale_health_streak = 0;
                    if tick % 15 == 0 {
                        let _ = self.poll_proxy_delay(clash_port).await;
                    }
                } else {
                    let healthy = self.poll_proxy_delay(clash_port).await;
                    if healthy {
                        stale_health_streak = 0;
                    } else {
                        stale_health_streak += 1;
                        let settings = self.settings.read().await.clone();
                        if stale_health_streak >= 6 && settings.auto_reconnect {
                            stale_health_streak = 0;
                            last_observed_down_bytes = 0;
                            {
                                let mut t = self.telemetry.write().await;
                                t.phase = ConnectionPhase::Reconnecting;
                                t.up_bps = 0;
                                t.down_bps = 0;
                                t.reconnect_count += 1;
                            }
                            self.emit_telemetry(&app).await;
                            self.push_log(
                                Some(&app),
                                "Tunnel unresponsive (silent stall detected) - recycling core cleanly...",
                            )
                            .await;
                            let _op_guard = self.connect_op_lock.lock().await;
                            if *self.session_generation.lock().await != gen || !*self.desired_connected.read().await {
                                break;
                            }
                            self.stop_process_only().await;
                            if let Some(profile) = self.active_profile.read().await.clone() {
                                if let Err(e) = self.spawn_tunnel(&app, &profile, &settings).await {
                                    self.push_log(Some(&app), format!("Auto-recovery failed: {e}"))
                                        .await;
                                } else {
                                    windows_net::flush_dns();
                                }
                            }
                            continue;
                        }
                    }
                }
                if tick % 15 == 0 {
                    let mode = self.settings.read().await.routing_mode;
                    if mode == RoutingMode::Tun {
                        let up = tokio::task::spawn_blocking(windows_net::is_tun_interface_up)
                            .await
                            .unwrap_or(false);
                        self.telemetry.write().await.tun_interface_up = up;
                    }
                }
            }
            self.emit_telemetry(&app).await;
        }
    }

    async fn traffic_ws_loop(
        self: Arc<Self>,
        app: AppHandle,
        gen: u64,
        secret: String,
    ) {
        loop {
            if *self.session_generation.lock().await != gen || !*self.desired_connected.read().await {
                break;
            }
            let clash_port = *self.active_clash_port.read().await;
            let ws_url = format!("ws://127.0.0.1:{clash_port}/traffic");
            let Ok(mut req) = ws_url.into_client_request() else {
                break;
            };
            if let Ok(hv) = HeaderValue::from_str(&format!("Bearer {secret}")) {
                req.headers_mut().insert("Authorization", hv);
            }
            match tokio_tungstenite::connect_async(req).await {
                Ok((mut ws, _)) => {
                    while let Some(Ok(msg)) = ws.next().await {
                        if *self.session_generation.lock().await != gen
                            || !*self.desired_connected.read().await
                        {
                            return;
                        }
                        if let Ok(txt) = msg.into_text() {
                            if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                                let up = v["up"].as_u64().unwrap_or(0);
                                let down = v["down"].as_u64().unwrap_or(0);
                                *self.last_ws_traffic_at.lock().await = Some(Instant::now());
                                let mut t = self.telemetry.write().await;
                                t.up_bps = up;
                                t.down_bps = down;
                                let snap = t.clone();
                                drop(t);
                                let _ = app.emit("vpn://telemetry", snap);
                            }
                        }
                    }
                }
                Err(_) => {}
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    async fn poll_connections(&self, clash_port: u16) {
        let url = format!("http://127.0.0.1:{clash_port}/connections");
        let Ok(resp) = self
            .http_client
            .get(&url)
            .header("Authorization", format!("Bearer {}", self.clash_secret))
            .send()
            .await
        else {
            return;
        };
        let Ok(v) = resp.json::<Value>().await else {
            return;
        };
        let mut list = Vec::new();
        let dl_total = v["downloadTotal"].as_u64();
        let ul_total = v["uploadTotal"].as_u64();
        if let Some(arr) = v["connections"].as_array() {
            for item in arr.iter().take(80) {
                let meta = &item["metadata"];
                let host = meta["host"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .or_else(|| meta["destinationIP"].as_str())
                    .unwrap_or("-");
                let port = meta["destinationPort"].as_str().unwrap_or("");
                let dst = if port.is_empty() {
                    host.to_string()
                } else {
                    format!("{host}:{port}")
                };
                let proc_name = meta["processPath"]
                    .as_str()
                    .and_then(|p| p.rsplit(['\\', '/']).next())
                    .filter(|s| !s.is_empty())
                    .unwrap_or("system");
                list.push(ActiveConnInfo {
                    id: item["id"].as_str().unwrap_or("").to_string(),
                    process: proc_name.to_string(),
                    network: meta["network"].as_str().unwrap_or("tcp").to_uppercase(),
                    destination: dst,
                    rule: item["rule"].as_str().unwrap_or("final").to_string(),
                    upload_bytes: item["upload"].as_u64().unwrap_or(0),
                    download_bytes: item["download"].as_u64().unwrap_or(0),
                });
            }
            let ws_stale = {
                let g = self.last_ws_traffic_at.lock().await;
                g.is_none_or(|t| t.elapsed() > Duration::from_millis(1600))
            };
            let now = Instant::now();
            let (fallback_down, fallback_up) = {
                let mut prev = self.prev_conn_totals.lock().await;
                let cur_d = dl_total.unwrap_or(0);
                let cur_u = ul_total.unwrap_or(0);
                let rates = if let Some((pt, pd, pu)) = *prev {
                    let dt = now.duration_since(pt).as_secs_f64();
                    if dt >= 0.4 {
                        (
                            (cur_d.saturating_sub(pd) as f64 / dt).round() as u64,
                            (cur_u.saturating_sub(pu) as f64 / dt).round() as u64,
                        )
                    } else {
                        (0, 0)
                    }
                } else {
                    (0, 0)
                };
                if dl_total.is_some() || ul_total.is_some() {
                    *prev = Some((now, cur_d, cur_u));
                }
                rates
            };

            let base_d = *self.session_base_down.lock().await;
            let base_u = *self.session_base_up.lock().await;
            if let Some(d) = dl_total {
                *self.cur_core_down.lock().await = d;
            }
            if let Some(u) = ul_total {
                *self.cur_core_up.lock().await = u;
            }
            let cur_d = *self.cur_core_down.lock().await;
            let cur_u = *self.cur_core_up.lock().await;

            let mut t = self.telemetry.write().await;
            t.active_connections = arr.len();
            if ws_stale {
                t.down_bps = fallback_down;
                t.up_bps = fallback_up;
            }
            t.total_down_bytes = base_d + cur_d;
            t.total_up_bytes = base_u + cur_u;
        }
        *self.active_conns.write().await = list;
    }

    async fn poll_proxy_delay(&self, clash_port: u16) -> bool {
        let probe_urls = [
            "https://www.gstatic.com/generate_204",
            "https://cp.cloudflare.com/generate_204",
        ];
        for probe in probe_urls {
            let url = format!(
                "http://127.0.0.1:{clash_port}/proxies/proxy/delay?timeout=3500&url={probe}"
            );
            let resp = self
                .http_client
                .get(&url)
                .header("Authorization", format!("Bearer {}", self.clash_secret))
                .send()
                .await;

            if let Ok(r) = resp {
                if let Ok(v) = r.json::<Value>().await {
                    if let Some(delay) = v["delay"].as_u64() {
                        let mut t = self.telemetry.write().await;
                        t.ping_ms = Some(delay as u32);
                        t.tunnel_warning = None;
                        return true;
                    }
                }
            }
        }

        // Check core log for genuine handshake/TLS failures when delay probe fails,
        // ignoring normal per-stream remote resets (wsarecv / closed network connection).
        let tail = read_core_log_tail(20);
        if let Some(err_line) = tail.lines().rev().find(|l| {
            l.contains("ERROR")
                && !l.contains("wsarecv:")
                && !l.contains("use of closed network connection")
                && !l.contains("context canceled")
                && !l.contains(": EOF")
        }) {
            let summary = if err_line.contains("forbidden by its access permissions") {
                "Outbound socket blocked by Windows Firewall / leftover X-Tunnel Kill Switch - quit X-Tunnel or click Emergency Reset in Settings"
            } else if err_line.contains("x509:") {
                "TLS certificate mismatch with SNI - check Allow Insecure / Auto-SNI setting"
            } else if err_line.contains("connection refused") {
                "VPN server refused connection (port closed or server down)"
            } else if err_line.contains("i/o timeout") || err_line.contains("deadline exceeded") {
                "VPN server timed out - check internet or try another server"
            } else {
                err_line
            };
            self.telemetry.write().await.tunnel_warning = Some(summary.to_string());
        }
        false
    }

    pub async fn reload_if_connected(self: &Arc<Self>, app: &AppHandle) -> Result<bool, String> {
        let should_reload = *self.desired_connected.read().await;
        let active_id = self.active_profile.read().await.as_ref().map(|p| p.id.clone());
        if should_reload {
            if let Some(pid) = active_id {
                self.push_log(Some(app), "Applying updated rules/settings to active tunnel...")
                    .await;
                self.connect(app.clone(), pid).await?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub async fn ping_all_profiles(&self) -> Vec<ProfilePingResult> {
        let list = self.profiles.read().await.clone();
        self.ping_profile_subset(list).await
    }

    pub async fn ping_profiles_by_ids(&self, ids: &[String]) -> Vec<ProfilePingResult> {
        if ids.is_empty() {
            return Vec::new();
        }
        let id_set: std::collections::HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
        let targets: Vec<VpnProfile> = self
            .profiles
            .read()
            .await
            .iter()
            .filter(|p| id_set.contains(p.id.as_str()))
            .cloned()
            .collect();
        self.ping_profile_subset(targets).await
    }

    async fn ping_profile_subset(&self, targets: Vec<VpnProfile>) -> Vec<ProfilePingResult> {
        if targets.is_empty() {
            return Vec::new();
        }
        let mut handles = Vec::with_capacity(targets.len());
        for p in targets {
            handles.push(tokio::spawn(async move {
                let rtt = measure_tcp_rtt(&p.server, p.port).await;
                ProfilePingResult {
                    id: p.id,
                    latency_ms: rtt,
                    tested_at: Utc::now().to_rfc3339(),
                }
            }));
        }
        let mut results = Vec::new();
        for h in handles {
            if let Ok(r) = h.await {
                results.push(r);
            }
        }
        let mut guard = self.profiles.write().await;
        for r in &results {
            if let Some(p) = guard.iter_mut().find(|x| x.id == r.id) {
                p.latency_ms = r.latency_ms;
                p.last_tested_at = Some(r.tested_at.clone());
            }
        }
        let _ = crate::storage::save_profiles(&guard);
        results
    }
}

async fn probe_exit_ip(mode: RoutingMode, mixed_port: u16) -> Option<String> {
    let mut builder = reqwest::Client::builder().timeout(Duration::from_secs(5));
    if mode == RoutingMode::SystemProxy {
        if let Ok(proxy) = reqwest::Proxy::all(format!("http://127.0.0.1:{mixed_port}")) {
            builder = builder.proxy(proxy);
        }
    }
    let client = builder.build().ok()?;
    if let Ok(resp) = client.get("https://1.1.1.1/cdn-cgi/trace").send().await {
        if let Ok(txt) = resp.text().await {
            for line in txt.lines() {
                if let Some(ip) = line.strip_prefix("ip=") {
                    return Some(ip.trim().to_string());
                }
            }
        }
    }
    None
}

async fn measure_tcp_rtt(host: &str, port: u16) -> Option<u32> {
    if host.trim().is_empty() || host == "custom" || port == 0 {
        return None;
    }
    let target = format!("{}:{port}", host.trim());
    let first_start = Instant::now();
    let Ok(Ok(_)) = tokio::time::timeout(Duration::from_millis(1500), TcpStream::connect(&target)).await else {
        return None;
    };
    let mut best = first_start.elapsed().as_millis().max(1) as u32;
    let second_start = Instant::now();
    if let Ok(Ok(_)) = tokio::time::timeout(Duration::from_millis(1200), TcpStream::connect(&target)).await {
        let second = second_start.elapsed().as_millis().max(1) as u32;
        if second < best {
            best = second;
        }
    }
    Some(best)
}

fn strip_ansi_codes(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(&nc) = chars.peek() {
                    chars.next();
                    if nc.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn read_file_tail_bounded(path: &std::path::Path, max_bytes: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = fs::File::open(path) else {
        return String::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len > max_bytes {
        let _ = f.seek(SeekFrom::Start(len - max_bytes));
    }
    let mut buf = Vec::with_capacity(len.min(max_bytes) as usize);
    let _ = f.read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

pub fn read_core_log_tail(max_lines: usize) -> String {
    let paths = PortablePaths::get();
    let stderr_path = paths.data_dir.join("sing-box-stderr.log");
    let stderr_txt = read_file_tail_bounded(&stderr_path, 32 * 1024);
    let log_txt = read_file_tail_bounded(&paths.core_log_file, 64 * 1024);
    let mut lines: Vec<&str> = log_txt.lines().collect();
    if !stderr_txt.trim().is_empty() {
        lines.extend(stderr_txt.lines());
    }
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join("\n")
}

fn pick_available_port(preferred: u16, exclude: Option<u16>) -> u16 {
    if preferred > 0
        && exclude != Some(preferred)
        && std::net::TcpListener::bind(("127.0.0.1", preferred)).is_ok()
    {
        return preferred;
    }
    for _ in 0..4 {
        if let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", 0)) {
            if let Ok(addr) = listener.local_addr() {
                if exclude != Some(addr.port()) {
                    return addr.port();
                }
            }
        }
    }
    preferred
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pick_available_port_avoids_occupied_port() {
        let busy = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let occupied_port = busy.local_addr().unwrap().port();
        let chosen = pick_available_port(occupied_port, None);
        assert_ne!(chosen, occupied_port);
        assert_ne!(chosen, 0);
    }
}
