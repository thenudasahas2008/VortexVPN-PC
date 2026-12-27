use crate::models::{AppSettings, DnsPreset, ProtocolKind, RoutingMode, VpnProfile};
use crate::storage::PortablePaths;
use serde_json::{json, Map, Value};

fn dns_server_url(settings: &AppSettings) -> (&'static str, String) {
    match settings.dns_preset {
        DnsPreset::Cloudflare => ("tcp", "1.1.1.1".to_string()),
        DnsPreset::CloudflareDoh => ("https", "1.1.1.1".to_string()),
        DnsPreset::Google => ("tcp", "8.8.8.8".to_string()),
        DnsPreset::Quad9 => ("https", "9.9.9.9".to_string()),
        DnsPreset::AdGuard => ("https", "94.140.14.14".to_string()),
        DnsPreset::Custom => {
            let trimmed = settings.custom_dns.trim();
            if trimmed.starts_with("https://") {
                ("https", trimmed.to_string())
            } else if trimmed.is_empty() {
                ("tcp", "1.1.1.1".to_string())
            } else {
                ("tcp", trimmed.to_string())
            }
        }
    }
}

fn direct_dns_ip(settings: &AppSettings) -> String {
    match settings.dns_preset {
        DnsPreset::Cloudflare | DnsPreset::CloudflareDoh => "1.1.1.1".to_string(),
        DnsPreset::Google => "8.8.8.8".to_string(),
        DnsPreset::Quad9 => "9.9.9.9".to_string(),
        DnsPreset::AdGuard => "94.140.14.14".to_string(),
        DnsPreset::Custom => {
            let s = settings.custom_dns.trim();
            if s.parse::<std::net::IpAddr>().is_ok() {
                s.to_string()
            } else {
                "1.1.1.1".to_string()
            }
        }
    }
}

fn normalize_domain_list(domains: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in domains {
        let mut s = raw.trim().to_lowercase();
        if s.is_empty() {
            continue;
        }
        if let Some(rest) = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")) {
            s = rest.to_string();
        }
        if let Some((host, _)) = s.split_once('/') {
            s = host.to_string();
        }
        if let Some((host, _)) = s.split_once(':') {
            s = host.to_string();
        }
        let cleaned = s.trim_start_matches("*.").trim_matches('.').to_string();
        if !cleaned.is_empty() && cleaned.contains('.') && !out.contains(&cleaned) {
            out.push(cleaned);
        }
    }
    out
}

pub fn apply_profile_overrides(profile: &VpnProfile, settings: &AppSettings) -> Value {
    let mut out = profile.outbound_json.clone();
    let Some(obj) = out.as_object_mut() else {
        return out;
    };

    obj.insert("tag".into(), Value::String("proxy".into()));

    if profile.protocol == ProtocolKind::WireGuard {
        if let Some(peers) = obj.get_mut("peers").and_then(|p| p.as_array_mut()) {
            if let Some(first) = peers.first_mut().and_then(|p| p.as_object_mut()) {
                if !profile.server.trim().is_empty() {
                    first.insert("address".into(), Value::String(profile.server.trim().to_string()));
                }
                if profile.port > 0 {
                    first.insert("port".into(), Value::Number(profile.port.into()));
                }
            }
        }
        return out;
    }

    if !profile.server.trim().is_empty() {
        obj.insert("server".into(), Value::String(profile.server.trim().to_string()));
    }
    if profile.port > 0 {
        obj.insert("server_port".into(), Value::Number(profile.port.into()));
    }

    // Sanitize legacy/invalid VLESS flow values (e.g. "flow": "none") even in previously saved profiles
    if let Some(raw_flow) = obj.get("flow").and_then(|v| v.as_str()).map(|s| s.to_string()) {
        match crate::parser::normalize_vless_flow(&raw_flow) {
            Some(valid) => {
                obj.insert("flow".into(), Value::String(valid));
            }
            None => {
                obj.remove("flow");
            }
        }
    }

    // Apply TLS overrides if TLS is present or SNI/fingerprint is explicitly set
    let srv_trim = profile.server.trim();
    if let Some(tls_val) = obj.get_mut("tls") {
        if let Some(tls) = tls_val.as_object_mut() {
            if let Some(sni) = profile.sni.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
                tls.insert("server_name".into(), Value::String(sni.to_string()));
            }
            let active_sni = tls
                .get("server_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let is_reality = tls.contains_key("reality");
            let sni_mismatch = !active_sni.is_empty()
                && !srv_trim.is_empty()
                && !active_sni.eq_ignore_ascii_case(srv_trim);
            let insecure = profile.allow_insecure || (!is_reality && settings.auto_sni_insecure && sni_mismatch);
            tls.insert("insecure".into(), Value::Bool(insecure));
            if settings.tls_fragment && !is_reality {
                tls.insert("fragment".into(), Value::Bool(true));
            }
            if let Some(fp) = profile.utls_fingerprint.as_ref().map(|s| s.trim()) {
                if fp == "none" || fp.is_empty() {
                    tls.remove("utls");
                } else {
                    tls.insert(
                        "utls".into(),
                        json!({ "enabled": true, "fingerprint": fp }),
                    );
                }
            }
        }
    } else if profile.sni.as_ref().is_some_and(|s| !s.trim().is_empty()) {
        let mut tls = Map::new();
        tls.insert("enabled".into(), Value::Bool(true));
        let sni_str = profile.sni.as_ref().map(|s| s.trim()).unwrap_or("");
        tls.insert("server_name".into(), Value::String(sni_str.to_string()));
        let sni_mismatch = !sni_str.is_empty()
            && !srv_trim.is_empty()
            && !sni_str.eq_ignore_ascii_case(srv_trim);
        if profile.allow_insecure || (settings.auto_sni_insecure && sni_mismatch) {
            tls.insert("insecure".into(), Value::Bool(true));
        }
        if settings.tls_fragment {
            tls.insert("fragment".into(), Value::Bool(true));
        }
        if let Some(fp) = profile.utls_fingerprint.as_ref().filter(|s| !s.is_empty() && *s != "none") {
            tls.insert("utls".into(), json!({ "enabled": true, "fingerprint": fp }));
        }
        obj.insert("tls".into(), Value::Object(tls));
    }

    // Apply transport overrides (Host header / path / transport type)
    if let Some(tr_kind) = profile.transport.as_ref().map(|s| s.trim().to_lowercase()) {
        if matches!(tr_kind.as_str(), "ws" | "httpupgrade" | "grpc" | "http") {
            let mut tr = obj
                .get("transport")
                .and_then(|v| v.as_object())
                .cloned()
                .unwrap_or_default();
            tr.insert("type".into(), Value::String(tr_kind.clone()));
            match tr_kind.as_str() {
                "ws" => {
                    if let Some(p) = profile.path.as_ref().filter(|s| !s.trim().is_empty()) {
                        tr.insert("path".into(), Value::String(p.trim().to_string()));
                    } else if !tr.contains_key("path") {
                        tr.insert("path".into(), Value::String("/".into()));
                    }
                    if let Some(h) = profile.host_header.as_ref().filter(|s| !s.trim().is_empty()) {
                        tr.insert("headers".into(), json!({ "Host": h.trim() }));
                    }
                }
                "httpupgrade" => {
                    if let Some(p) = profile.path.as_ref().filter(|s| !s.trim().is_empty()) {
                        tr.insert("path".into(), Value::String(p.trim().to_string()));
                    }
                    if let Some(h) = profile.host_header.as_ref().filter(|s| !s.trim().is_empty()) {
                        tr.insert("host".into(), Value::String(h.trim().to_string()));
                    }
                }
                "grpc" => {
                    if let Some(p) = profile.path.as_ref().filter(|s| !s.trim().is_empty()) {
                        tr.insert("service_name".into(), Value::String(p.trim().to_string()));
                    }
                }
                "http" => {
                    if let Some(p) = profile.path.as_ref().filter(|s| !s.trim().is_empty()) {
                        tr.insert("path".into(), Value::String(p.trim().to_string()));
                    }
                    if let Some(h) = profile.host_header.as_ref().filter(|s| !s.trim().is_empty()) {
                        tr.insert("host".into(), json!([h.trim()]));
                    }
                }
                _ => {}
            }
            obj.insert("transport".into(), Value::Object(tr));
        } else if tr_kind == "tcp" {
            obj.remove("transport");
        }
    }

    // Apply dial stability, TCP keepalive + UDP fragment options on proxy outbounds
    let ob_type = obj
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if matches!(
        ob_type.as_str(),
        "vless" | "vmess" | "trojan" | "shadowsocks" | "hysteria2" | "tuic"
    ) {
        obj.insert("connect_timeout".into(), Value::String("5s".into()));
        obj.insert("tcp_fast_open".into(), Value::Bool(false));
    }
    if matches!(
        ob_type.as_str(),
        "vless" | "vmess" | "trojan" | "shadowsocks"
    ) {
        let keep_secs = settings.tcp_keepalive_secs.max(5);
        obj.insert("tcp_keep_alive".into(), Value::String(format!("{keep_secs}s")));
        obj.insert("tcp_keep_alive_interval".into(), Value::String(format!("{keep_secs}s")));
        obj.insert("udp_fragment".into(), Value::Bool(true));

        let has_flow = obj.get("flow").and_then(|v| v.as_str()).is_some_and(|f| !f.is_empty());
        if settings.enable_mux && !has_flow {
            obj.insert(
                "multiplex".into(),
                json!({
                    "enabled": true,
                    "protocol": "h2mux",
                    "max_connections": 4,
                    "min_streams": 4
                }),
            );
        } else {
            obj.remove("multiplex");
        }
    }

    out
}

#[allow(dead_code)]
pub fn build_sing_box_config(
    profile: &VpnProfile,
    settings: &AppSettings,
    clash_secret: &str,
    mode_override: Option<RoutingMode>,
    resolved_server_ip: Option<&str>,
) -> Result<Value, String> {
    build_sing_box_config_with_interface(
        profile,
        settings,
        clash_secret,
        mode_override,
        resolved_server_ip,
        None,
    )
}

pub fn build_sing_box_config_with_interface(
    profile: &VpnProfile,
    settings: &AppSettings,
    clash_secret: &str,
    mode_override: Option<RoutingMode>,
    resolved_server_ip: Option<&str>,
    default_interface: Option<&str>,
) -> Result<Value, String> {
    let paths = PortablePaths::get();
    let mode = mode_override.unwrap_or(settings.routing_mode);

    let (dns_type, dns_addr) = dns_server_url(settings);
    let direct_ip = direct_dns_ip(settings);

    let remote_dns_obj = if dns_type == "https" && dns_addr.starts_with("https://") {
        let parsed = url::Url::parse(&dns_addr).map_err(|e| format!("Invalid DoH DNS URL: {e}"))?;
        let host = parsed.host_str().unwrap_or("1.1.1.1").to_string();
        let path = parsed.path().to_string();
        json!({
            "tag": "remote-dns",
            "type": "https",
            "server": host,
            "path": if path.is_empty() { "/dns-query".to_string() } else { path },
            "detour": "proxy"
        })
    } else if dns_type == "https" {
        json!({
            "tag": "remote-dns",
            "type": "https",
            "server": dns_addr,
            "detour": "proxy"
        })
    } else {
        json!({
            "tag": "remote-dns",
            "type": "tcp",
            "server": dns_addr,
            "detour": "proxy"
        })
    };

    let effective_mtu = match profile.protocol {
        ProtocolKind::WireGuard | ProtocolKind::Hysteria2 | ProtocolKind::Tuic => {
            settings.mtu.clamp(1280, 1420)
        }
        _ => settings.mtu.clamp(1280, 9000),
    };
    let mut inbounds = Vec::new();
    if mode == RoutingMode::Tun {
        let mut tun_addrs = vec![Value::String("172.24.0.1/30".into())];
        if !settings.block_ipv6 {
            tun_addrs.push(Value::String("fd24:dcba:9876::1/126".into()));
        }
        inbounds.push(json!({
            "type": "tun",
            "tag": "tun-in",
            "interface_name": "VortexTUN",
            "address": tun_addrs,
            "mtu": effective_mtu,
            "auto_route": true,
            "strict_route": settings.strict_route,
            "stack": settings.tun_stack.as_str(),
            "endpoint_independent_nat": settings.endpoint_independent_nat,
            "udp_timeout": "5m"
        }));
    }

    inbounds.push(json!({
        "type": "mixed",
        "tag": "mixed-in",
        "listen": "127.0.0.1",
        "listen_port": settings.mixed_port,
        "set_system_proxy": false
    }));

    let priority_domains = normalize_domain_list(&settings.priority_vpn_domains);
    let bypass_domains = normalize_domain_list(&settings.direct_bypass_domains);

    let mut route_rules = vec![
        json!({ "action": "sniff", "timeout": "100ms" }),
        json!({ "protocol": "dns", "action": "hijack-dns" }),
    ];
    if settings.optimize_web_quic {
        // Reject browser QUIC UDP:443 so Cloudflare/CDN sites use fast HTTP/2 TCP immediately
        route_rules.push(json!({ "network": "udp", "port": 443, "action": "reject" }));
    }
    if settings.block_ipv6 {
        route_rules.push(json!({ "ip_version": 6, "action": "reject" }));
    }
    route_rules.push(json!({ "ip_is_private": true, "outbound": "direct" }));
    if !priority_domains.is_empty() {
        route_rules.push(json!({ "domain_suffix": priority_domains.clone(), "outbound": "proxy" }));
    }
    if !bypass_domains.is_empty() {
        route_rules.push(json!({ "domain_suffix": bypass_domains.clone(), "outbound": "direct" }));
    }

    let mut endpoints: Vec<Value> = Vec::new();
    let mut outbounds: Vec<Value> = Vec::new();

    if profile.protocol == ProtocolKind::CustomRaw
        && profile.outbound_json.get("outbounds").and_then(|v| v.as_array()).is_some()
    {
        // Full raw sing-box JSON: inject our TUN/mixed inbounds, Clash API & portable log/cache
        let mut cfg = profile.outbound_json.clone();
        if let Some(root) = cfg.as_object_mut() {
            root.insert(
                "log".into(),
                json!({
                    "disabled": false,
                    "level": "info",
                    "output": paths.core_log_file.to_string_lossy(),
                    "timestamp": true
                }),
            );
            root.insert(
                "experimental".into(),
                json!({
                    "clash_api": {
                        "external_controller": format!("127.0.0.1:{}", settings.clash_api_port),
                        "secret": clash_secret,
                        "default_mode": "rule"
                    },
                    "cache_file": {
                        "enabled": false
                    }
                }),
            );
            root.insert("inbounds".into(), Value::Array(inbounds));
        }
        return Ok(cfg);
    } else if profile.protocol == ProtocolKind::WireGuard {
        let mut ep = apply_profile_overrides(profile, settings);
        if let Some(ip) = resolved_server_ip {
            if let Some(peers) = ep.get_mut("peers").and_then(|p| p.as_array_mut()) {
                if let Some(first) = peers.first_mut().and_then(|p| p.as_object_mut()) {
                    first.insert("address".into(), Value::String(ip.to_string()));
                }
            }
        }
        endpoints.push(ep);
        outbounds.push(json!({ "type": "direct", "tag": "direct" }));
    } else {
        let mut ob = apply_profile_overrides(profile, settings);
        if let Some(ip) = resolved_server_ip {
            if let Some(obj) = ob.as_object_mut() {
                // Preserve original hostname in tls.server_name before pinning IP
                if let Some(tls) = obj.get_mut("tls").and_then(|t| t.as_object_mut()) {
                    if !tls.contains_key("server_name") && !profile.server.trim().is_empty() {
                        tls.insert("server_name".into(), Value::String(profile.server.trim().to_string()));
                    }
                }
                obj.insert("server".into(), Value::String(ip.to_string()));
            }
        }
        outbounds.push(ob);
        outbounds.push(json!({ "type": "direct", "tag": "direct" }));
    }

    let mut config = Map::new();
    config.insert(
        "log".into(),
        json!({
            "disabled": false,
            "level": "warn",
            "output": paths.core_log_file.to_string_lossy(),
            "timestamp": true
        }),
    );
    config.insert(
        "experimental".into(),
        json!({
            "clash_api": {
                "external_controller": format!("127.0.0.1:{}", settings.clash_api_port),
                "secret": clash_secret,
                "default_mode": "rule"
            },
            "cache_file": {
                "enabled": false
            }
        }),
    );

    let dns_strategy = if settings.block_ipv6 {
        "ipv4_only"
    } else {
        "prefer_ipv4"
    };
    let dns_final = if settings.dns_leak_shield {
        "remote-dns"
    } else {
        "direct-dns"
    };
    let mut dns_rules = vec![
        json!({ "clash_mode": "direct", "server": "direct-dns" }),
        json!({ "domain_suffix": ["lan", "local", "arpa"], "server": "direct-dns" }),
    ];
    if !priority_domains.is_empty() {
        dns_rules.push(json!({
            "domain_suffix": priority_domains,
            "server": "unfiltered-dns"
        }));
    }
    if !bypass_domains.is_empty() {
        dns_rules.push(json!({
            "domain_suffix": bypass_domains,
            "server": "direct-dns"
        }));
    }
    let _ = direct_ip;
    config.insert(
        "dns".into(),
        json!({
            "servers": [
                remote_dns_obj,
                {
                    "tag": "unfiltered-dns",
                    "type": "https",
                    "server": "1.1.1.1",
                    "detour": "proxy"
                },
                {
                    "tag": "direct-dns",
                    "type": "local"
                }
            ],
            "rules": dns_rules,
            "final": dns_final,
            "strategy": dns_strategy,
            "independent_cache": true
        }),
    );

    config.insert("inbounds".into(), Value::Array(inbounds));
    if !endpoints.is_empty() {
        config.insert("endpoints".into(), Value::Array(endpoints));
    }
    config.insert("outbounds".into(), Value::Array(outbounds));
    let mut route_obj = Map::new();
    route_obj.insert("rules".into(), Value::Array(route_rules));
    route_obj.insert(
        "default_domain_resolver".into(),
        Value::String("direct-dns".into()),
    );
    route_obj.insert("final".into(), Value::String("proxy".into()));
    route_obj.insert("auto_detect_interface".into(), Value::Bool(true));
    if let Some(iface) = default_interface.map(str::trim).filter(|s| !s.is_empty()) {
        route_obj.insert(
            "default_interface".into(),
            Value::String(iface.to_string()),
        );
    }
    config.insert("route".into(), Value::Object(route_obj));

    Ok(Value::Object(config))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_import_text;

    #[test]
    fn generates_valid_tun_and_proxy_configs() {
        let uris = [
            "vless://b831381d-6324-4d53-ad4f-8cda48b30811@104.21.10.2:443?security=tls&sni=cdn.test&flow=none&type=ws&host=cdn.test&path=%2Fws%3Fed%3D2048#VLESS",
            "trojan://pass123@104.21.10.3:443?sni=tr.test&type=grpc&serviceName=grpc#Trojan",
            "ss://YWVzLTI1Ni1nY206cGFzc3dvcmQ=@104.21.10.4:8388#SS",
            "hysteria2://secret@198.51.100.5:443?sni=hy2.test&insecure=1#HY2",
            "tuic://b831381d-6324-4d53-ad4f-8cda48b30811:secret@198.51.100.6:443?sni=tuic.test#TUIC",
            "ssh://user:pass@198.51.100.7:22#SSH",
            "[Interface]\nPrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\nAddress = 10.66.66.2/32\n[Peer]\nPublicKey = BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=\nEndpoint = 198.51.100.10:51820\n",
        ];
        let mut settings = AppSettings::default();
        settings.priority_vpn_domains = vec!["https://online-fix.me/".into(), "*.steampowered.com".into()];
        settings.direct_bypass_domains = vec!["local-test.example".into()];
        settings.optimize_web_quic = true;
        let paths = PortablePaths::get();
        let has_core = paths.sing_box_exe.exists();
        for (idx, raw) in uris.iter().enumerate() {
            let prof = parse_import_text(raw, "Test").unwrap().remove(0);
            settings.routing_mode = RoutingMode::Tun;
            let cfg_tun = build_sing_box_config_with_interface(
                &prof,
                &settings,
                "sec",
                None,
                Some("1.1.1.1"),
                Some("Ethernet"),
            )
            .unwrap();
            assert_eq!(cfg_tun["inbounds"][0]["type"], "tun");
            assert_eq!(cfg_tun["inbounds"][0]["endpoint_independent_nat"], true);
            assert_eq!(cfg_tun["route"]["default_interface"], "Ethernet");
            assert_eq!(cfg_tun["route"]["rules"][2]["port"], 443);
            if idx == 0 {
                // VLESS SNI cdn.test != server 104.21.10.2 should auto-set tls.insecure = true
                assert_eq!(cfg_tun["outbounds"][0]["tls"]["insecure"], true);
            }

            if has_core {
                let tmp = paths.data_dir.join(format!("_ut_check_{idx}.json"));
                std::fs::write(&tmp, serde_json::to_string_pretty(&cfg_tun).unwrap()).unwrap();
                let out = std::process::Command::new(&paths.sing_box_exe)
                    .args(["check", "-c", &tmp.to_string_lossy()])
                    .output()
                    .unwrap();
                let _ = std::fs::remove_file(&tmp);
                assert!(
                    out.status.success(),
                    "sing-box check failed for {}: {}{}",
                    prof.name,
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
            }

            settings.routing_mode = RoutingMode::SystemProxy;
            let cfg_px = build_sing_box_config(&prof, &settings, "sec", None, None).unwrap();
            assert_eq!(cfg_px["inbounds"][0]["type"], "mixed");
        }
    }
}
