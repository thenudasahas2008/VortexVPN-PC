use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutingMode {
    Tun,
    SystemProxy,
}

impl Default for RoutingMode {
    fn default() -> Self {
        Self::Tun
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunStack {
    Mixed,
    System,
    Gvisor,
}

impl Default for TunStack {
    fn default() -> Self {
        Self::Mixed
    }
}

impl TunStack {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Mixed => "mixed",
            Self::System => "system",
            Self::Gvisor => "gvisor",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DnsPreset {
    Cloudflare,
    CloudflareDoh,
    Google,
    Quad9,
    AdGuard,
    Custom,
}

impl Default for DnsPreset {
    fn default() -> Self {
        Self::Cloudflare
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub routing_mode: RoutingMode,
    pub tun_stack: TunStack,
    pub mtu: u16,
    pub strict_route: bool,
    pub endpoint_independent_nat: bool,
    pub block_ipv6: bool,
    pub kill_switch: bool,
    pub auto_reconnect: bool,
    pub reconnect_interval_secs: u64,
    pub dns_leak_shield: bool,
    pub dns_preset: DnsPreset,
    pub custom_dns: String,
    pub enable_mux: bool,
    pub tcp_keepalive_secs: u64,
    pub minimize_to_tray: bool,
    pub trim_ram_on_minimize: bool,
    pub optimize_web_quic: bool,
    pub auto_sni_insecure: bool,
    pub tls_fragment: bool,
    pub priority_vpn_domains: Vec<String>,
    pub direct_bypass_domains: Vec<String>,
    pub local_installer_dir: String,
    pub update_manifest_url: String,
    pub ui_theme: String,
    pub selected_profile_id: Option<String>,
    pub mixed_port: u16,
    pub clash_api_port: u16,
    #[serde(default)]
    pub fast_defaults_v37: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            routing_mode: RoutingMode::Tun,
            tun_stack: TunStack::Mixed,
            mtu: 1500,
            strict_route: true,
            endpoint_independent_nat: true,
            block_ipv6: true,
            kill_switch: true,
            auto_reconnect: true,
            reconnect_interval_secs: 2,
            dns_leak_shield: true,
            dns_preset: DnsPreset::Cloudflare,
            custom_dns: "1.1.1.1".to_string(),
            enable_mux: false,
            tcp_keepalive_secs: 15,
            minimize_to_tray: true,
            trim_ram_on_minimize: true,
            optimize_web_quic: true,
            auto_sni_insecure: true,
            tls_fragment: false,
            priority_vpn_domains: vec!["online-fix.me".to_string()],
            direct_bypass_domains: Vec::new(),
            local_installer_dir: r"C:\Users\ZYROX\Music\VortexVPN Installer".to_string(),
            update_manifest_url: String::new(),
            ui_theme: "ocean_cyber".to_string(),
            selected_profile_id: None,
            mixed_port: 10808,
            clash_api_port: 19090,
            fast_defaults_v37: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtocolKind {
    Vless,
    Vmess,
    Trojan,
    Shadowsocks,
    Hysteria2,
    Tuic,
    WireGuard,
    Ssh,
    CustomRaw,
}

impl ProtocolKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Vless => "VLESS",
            Self::Vmess => "VMess",
            Self::Trojan => "Trojan",
            Self::Shadowsocks => "Shadowsocks",
            Self::Hysteria2 => "Hysteria2",
            Self::Tuic => "TUIC",
            Self::WireGuard => "WireGuard",
            Self::Ssh => "SSH",
            Self::CustomRaw => "Custom JSON",
        }
    }

    pub fn supports_udp(&self) -> bool {
        !matches!(self, Self::Ssh)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VpnProfile {
    pub id: String,
    pub name: String,
    pub protocol: ProtocolKind,
    pub server: String,
    pub port: u16,
    pub raw_uri: String,
    pub outbound_json: Value,
    pub sni: Option<String>,
    pub host_header: Option<String>,
    pub path: Option<String>,
    pub transport: Option<String>,
    pub utls_fingerprint: Option<String>,
    pub allow_insecure: bool,
    pub latency_ms: Option<u32>,
    pub last_tested_at: Option<String>,
    pub source_group: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionPhase {
    Disconnected,
    Connecting,
    Connected,
    Reconnecting,
    Disconnecting,
}

impl Default for ConnectionPhase {
    fn default() -> Self {
        Self::Disconnected
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TelemetrySnapshot {
    pub phase: ConnectionPhase,
    pub profile_id: Option<String>,
    pub profile_name: Option<String>,
    pub protocol: Option<String>,
    pub routing_mode: RoutingMode,
    pub is_admin: bool,
    pub kill_switch_active: bool,
    pub up_bps: u64,
    pub down_bps: u64,
    pub total_up_bytes: u64,
    pub total_down_bytes: u64,
    pub active_connections: usize,
    pub ping_ms: Option<u32>,
    pub connected_since_epoch: Option<u64>,
    pub reconnect_count: u64,
    pub last_error: Option<String>,
    pub tunnel_warning: Option<String>,
    pub exit_ip: Option<String>,
    pub tun_interface_up: bool,
    pub process_ram_mb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveConnInfo {
    pub id: String,
    pub process: String,
    pub network: String,
    pub destination: String,
    pub rule: String,
    pub upload_bytes: u64,
    pub download_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeedTestProgress {
    pub stage: String,
    pub progress_pct: u8,
    pub ping_ms: f64,
    pub jitter_ms: f64,
    pub download_mbps: f64,
    pub upload_mbps: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpeedTestResult {
    pub id: String,
    pub timestamp: String,
    pub via_vpn: bool,
    pub profile_name: String,
    pub ping_ms: f64,
    pub jitter_ms: f64,
    pub download_mbps: f64,
    pub upload_mbps: f64,
    pub exit_ip: String,
    pub country: String,
    pub isp: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SiteCheckResult {
    pub url: String,
    pub status_code: u16,
    pub latency_ms: u32,
    pub ok: bool,
    pub via_vpn: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub app_version: String,
    pub core_version: String,
    pub local_installer_path: Option<String>,
    pub local_installer_version: Option<String>,
    pub local_installer_size_bytes: Option<u64>,
    pub local_update_available: bool,
    pub remote_app_version: Option<String>,
    pub remote_app_url: Option<String>,
    pub remote_app_size_bytes: Option<u64>,
    pub remote_app_available: bool,
    pub release_notes: Option<String>,
    pub latest_core_version: Option<String>,
    pub latest_core_url: Option<String>,
    pub latest_core_size_bytes: Option<u64>,
    pub core_update_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfilePingResult {
    pub id: String,
    pub latency_ms: Option<u32>,
    pub tested_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemDiagnostics {
    pub app_version: String,
    pub is_admin: bool,
    pub core_exists: bool,
    pub wintun_exists: bool,
    pub core_version: String,
    pub kill_switch_rules_present: bool,
    pub system_proxy_enabled: bool,
    pub portable_root: String,
    pub data_dir: String,
}
