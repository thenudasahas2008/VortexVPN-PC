# VortexVPN PC (Windows)

**VortexVPN PC** is a lightweight, ultra-fast Rust + Tauri v2 full-system Windows VPN client powered by `sing-box` + `Wintun`.

## Download & Install (Windows 10 / 11 64-bit)
1. Go to the **[Latest Releases Page](https://github.com/thenudasahas2008/VortexVPN-PC/releases/latest)**.
2. Download **`VortexVPN-Setup-1.0.47.exe`**.
3. Run the installer, click **Next -> Install**, and launch **VortexVPN** (can be uninstalled cleanly anytime from Windows Control Panel / Settings).

> **Automatic Updates (GitHub Cloud Only):** VortexVPN PC automatically checks this repository's GitHub Releases on startup and pops up a one-click **Install Update Now** prompt whenever a new version is published. Under **Settings -> Check for Updates**, it downloads and installs strictly from GitHub Releases into `%TEMP%\VortexVPN-Updates`.

## Key Features
- **Full-System Zero-Leak Shield:** Captures all Windows apps, games (Steam, Xbox/store networking), download managers (IDM), and browsers via Wintun with always-on Kill Switch, DNS Leak Shield (`1.1.1.1` fast TCP), and IPv6 leak blocking.
- **Instant Full-Speed Throughput:** Wire-matched `1500` TUN MTU (no jumbo fragmentation), `25ms` fast protocol sniff, `GOGC=200`, `ABOVE_NORMAL_PRIORITY_CLASS`, and automatic `os error 32` sharing-lock retry guard.
- **Zero-Stall Watchdog & Instant Disconnect:** Detects upload-only blackholes (`cur_core_down` monitoring) and recovers automatically in ~30s, while Disconnect aborts pending locks immediately without blocking on PowerShell.
- **Site Unblock & Speed Optimization:** Blocks browser QUIC (`UDP:443`) for fast HTTP/2 Cloudflare loading (`online-fix.me` preconfigured, multi-line domain rules with instant **Save & Apply**).
- **All Protocols Supported:** `VLESS` (Reality / Vision / WS / gRPC / TCP), `VMess`, `Trojan`, `Shadowsocks`, `Hysteria2`, `TUIC`, `WireGuard (.conf)`, `SSH`, raw `sing-box` JSON & Subscription links.
- **Ookla-Style 270° Speedometer:** Built-in multi-mirror Speed Test (Cloudflare + OVH + HTTP upload fallback) and live 60-second Download/Upload Mbps chart.

## Recent Updates (`v1.0.37` - `v1.0.47`)
- **v1.0.47:** Security hardening - strict official GitHub HTTPS URL allowlist, mandatory SHA-256 integrity verification on downloaded updates, `%TEMP%\VortexVPN-Updates` installer path lock, and removal of unused legacy update IPC commands.
- **v1.0.46:** Replaced text `Del` button on Config cards with a clean Trash SVG icon button.
- **v1.0.45:** Fixed Dashboard hero CSS Grid layout (`minmax(0, ...)` + responsive stacking below `1020px`) so long server names in the dropdown never squish Connected status or Session Time/Ping metrics.
- **v1.0.44:** Added one-click **Copy** button on Dashboard and Config cards to copy shareable config links (`vless://`, `trojan://`, `ss://`, etc., including tuned edits) straight to clipboard.
- **v1.0.43:** Fixed frontend `ui/app.js` startup parse bug (`let mut` typo), added automated JS syntax test in `cargo test`, moved diagnostics/reset off async loop, and stopped premature page-trimming on focus loss for zero-stutter UI responsiveness.
- **v1.0.42:** Added automatic retry/cleanup on Windows `sing-box.exe` sharing-lock (`os error 32`), switched App Updater strictly to GitHub Releases only (no local folder override).
- **v1.0.41:** Simplified Updates UI to **Check for Updates** + **Update to vX.Y.Z** only (removed separate Update Core button).
- **v1.0.40:** Direct elevated installer launch + unique temp installer filenames + pre-launch release refresh.
- **v1.0.39:** Upload-only blackhole stall detection (`cur_core_down` tracking).
- **v1.0.38:** Instant non-blocking Disconnect, fast `netsh` Kill Switch cleanup, dynamic version badge.
- **v1.0.37:** Restored `1500` TUN MTU, fast TCP `1.1.1.1` DNS, `15s` dial timeout, `25ms` sniff, and `GOGC=200`.

## Related Repository
- **Android Mobile Edition:** [VortexVPN-Mobile](https://github.com/thenudasahas2008/VortexVPN-Mobile)

## Build from Source (Rebuild Everything Cleanly)
Requirements: **Rust (MSVC stable)**, **Windows 10/11 SDK**, **NSIS 3.08** (or `makensis.exe`), and `sing-box.exe` + `wintun.dll` inside `core/`.
```powershell
# 1. Run unit tests & build optimized release binary
cd src-tauri
cargo test --no-fail-fast
cargo build --release

# 2. Copy compiled binary & build Windows Setup .exe installer
cd ..
Copy-Item .\src-tauri\target\release\vortex_vpn.exe .\VortexVPN.exe -Force
makensis.exe .\installer_build\vortexvpn.nsi
```
