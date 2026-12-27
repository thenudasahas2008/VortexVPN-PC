# VortexVPN — High-Speed Rust Windows & Android VPN Client

VortexVPN is a lightweight, low-RAM, full-system VPN client built with **Rust + Tauri v2 + sing-box + Wintun** for Windows PC and **Kotlin + Jetpack Compose + Xray-core + hev-socks5-tunnel** for Android.

## Features
- **Zero-Leak Full-System Protection:** Always-on Kill Switch, DNS Leak Shield (`1.1.1.1` / DoH), and IPv6 leak blocking.
- **Instant Full-Speed Throughput:** Jumbo virtual TUN frames (`MTU 4096` on PC, `8500` + `1 MB` buffer on Android), `TCP KeepAlive`, `60ms` fast sniff, and browser QUIC (`UDP:443`) optimization for fast Cloudflare and CDN downloads (`Steam`, `IDM`, browsers, `online-fix.me`).
- **Multi-Protocol Support:** `VLESS` (Vision/Reality/WS/gRPC/TCP), `VMess`, `Trojan`, `Shadowsocks`, `Hysteria2`, `TUIC`, `WireGuard (.conf)`, `SSH`, and raw JSON / Subscriptions.
- **Auto-SNI & Config Tuning:** Override Server, Port, SNI, Host Header, Transport, Path, and uTLS Fingerprint (`chrome`, `firefox`, `safari`, `randomized`) with automatic SNI certificate-mismatch handling.
- **Mobile Call & Recents Resilience (Android):** Foreground `VpnService` with `stopWithTask="false"`, `START_STICKY`, `PARTIAL_WAKE_LOCK`, and call-resilient `ConnectivityManager.NetworkCallback` so incoming calls or swiping from Recents never drop the tunnel (disconnect strictly inside the app).
- **Ookla-Style Speedometer & Multi-Mirror Speed Test:** Automatic CDN fallback across Cloudflare, OVH, and HTTP upload sinks.
