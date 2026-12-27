# VortexVPN PC (Windows)

**VortexVPN PC** is a lightweight, ultra-fast Rust + Tauri v2 full-system Windows VPN client powered by `sing-box` + `Wintun`.

## Download & Install (Windows 10 / 11 64-bit)
1. Go to the **[Latest Releases Page](https://github.com/thenudasahas2008/VortexVPN-PC/releases/latest)**.
2. Download **`VortexVPN-Setup-1.0.28.exe`**.
3. Run the installer, click **Next -> Install**, and launch **VortexVPN** (can be uninstalled cleanly anytime from Windows Control Panel / Settings).

> **Automatic Updates:** VortexVPN PC automatically checks this repository's GitHub Releases on startup and pops up a one-click **Install Update Now** prompt whenever a new version is published. You can also check anytime under **Settings -> Check for Updates**.

## Key Features
- **Full-System Zero-Leak Shield:** Captures all Windows apps, games (Steam, Xbox/store networking), download managers (IDM), and browsers via Wintun with always-on Kill Switch, DNS Leak Shield (`1.1.1.1`), and IPv6 leak blocking.
- **Instant Full-Speed Throughput:** Jumbo `4096` virtual TUN frame MTU + `60ms` fast sniff + warn-level logging for immediate saturation on Steam, IDM, and large CDN downloads/uploads.
- **Site Unblock & Speed Optimization:** Blocks browser QUIC (`UDP:443`) for fast HTTP/2 Cloudflare loading (`online-fix.me` preconfigured, multi-line domain rules with instant **Save & Apply**).
- **All Protocols Supported:** `VLESS` (Reality / Vision / WS / gRPC / TCP), `VMess`, `Trojan`, `Shadowsocks`, `Hysteria2`, `TUIC`, `WireGuard (.conf)`, `SSH`, raw `sing-box` JSON & Subscription links.
- **Ookla-Style 270° Speedometer:** Built-in multi-mirror Speed Test (Cloudflare + OVH + HTTP upload fallback) and live 60-second Download/Upload Mbps chart.

## Related Repository
- **Android Mobile Edition:** [VortexVPN-Mobile](https://github.com/thenudasahas2008/VortexVPN-Mobile)

## Build from Source
Requirements: Rust toolchain, Windows SDK, NSIS (optional for setup `.exe`), and `sing-box.exe` + `wintun.dll` in `core/`.
```powershell
cd src-tauri
cargo test
cargo build --release
```
