use crate::models::{ProtocolKind, VpnProfile};
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine;
use chrono::Utc;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use url::Url;
use uuid::Uuid;

pub fn decode_base64_flexible(input: &str) -> Option<Vec<u8>> {
    let clean: String = input.trim().chars().filter(|c| !c.is_whitespace()).collect();
    if clean.is_empty() {
        return None;
    }
    STANDARD
        .decode(&clean)
        .or_else(|_| STANDARD_NO_PAD.decode(&clean))
        .or_else(|_| URL_SAFE.decode(&clean))
        .or_else(|_| URL_SAFE_NO_PAD.decode(&clean))
        .ok()
}

fn percent_decode(s: &str) -> String {
    url::form_urlencoded::parse(s.as_bytes())
        .map(|(k, v)| if v.is_empty() { k.into_owned() } else { format!("{k}={v}") })
        .collect::<Vec<_>>()
        .join("&")
}

fn decode_fragment(raw: Option<&str>) -> String {
    match raw {
        Some(f) if !f.is_empty() => {
            let plus_safe = f.replace('+', "%2B");
            let dec = url::form_urlencoded::parse(format!("v={plus_safe}").as_bytes())
                .next()
                .map(|(_, v)| v.into_owned())
                .unwrap_or_else(|| f.to_string());
            let trimmed = dec.trim();
            if trimmed.is_empty() {
                "Imported Node".to_string()
            } else {
                trimmed.to_string()
            }
        }
        _ => "Imported Node".to_string(),
    }
}

fn query_map(url: &Url) -> HashMap<String, String> {
    url.query_pairs()
        .map(|(k, v)| (k.to_lowercase(), v.into_owned()))
        .collect()
}

fn build_tls_object(
    enabled: bool,
    sni: Option<String>,
    fp: Option<String>,
    alpn: Option<String>,
    allow_insecure: bool,
    reality_pbk: Option<String>,
    reality_sid: Option<String>,
) -> Option<Value> {
    if !enabled {
        return None;
    }
    let mut tls = Map::new();
    tls.insert("enabled".into(), Value::Bool(true));
    if let Some(s) = sni.filter(|x| !x.trim().is_empty()) {
        tls.insert("server_name".into(), Value::String(s.trim().to_string()));
    }
    if allow_insecure {
        tls.insert("insecure".into(), Value::Bool(true));
    }
    if let Some(a) = alpn.filter(|x| !x.trim().is_empty()) {
        let list: Vec<Value> = a
            .split(',')
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .map(|p| Value::String(p.to_string()))
            .collect();
        if !list.is_empty() {
            tls.insert("alpn".into(), Value::Array(list));
        }
    }
    if let Some(f) = fp.filter(|x| !x.trim().is_empty() && x != "none") {
        tls.insert(
            "utls".into(),
            json!({ "enabled": true, "fingerprint": f.trim() }),
        );
    }
    if let Some(pbk) = reality_pbk.filter(|x| !x.trim().is_empty()) {
        let mut r = Map::new();
        r.insert("enabled".into(), Value::Bool(true));
        r.insert("public_key".into(), Value::String(pbk.trim().to_string()));
        if let Some(sid) = reality_sid.filter(|x| !x.trim().is_empty()) {
            r.insert("short_id".into(), Value::String(sid.trim().to_string()));
        }
        tls.insert("reality".into(), Value::Object(r));
        if !tls.contains_key("utls") {
            tls.insert(
                "utls".into(),
                json!({ "enabled": true, "fingerprint": "chrome" }),
            );
        }
    }
    Some(Value::Object(tls))
}

pub fn normalize_vless_flow(raw: &str) -> Option<String> {
    let f = raw.trim().to_lowercase();
    if f.is_empty() || f == "none" || f == "null" || f == "disabled" {
        return None;
    }
    if f.starts_with("xtls-rprx-vision") {
        return Some("xtls-rprx-vision".to_string());
    }
    None
}

fn split_ws_early_data(raw_path: &str) -> (String, Option<u64>) {
    if let Some((before, after)) = raw_path.split_once("?ed=") {
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(ed) = digits.parse::<u64>() {
            let clean_path = if before.is_empty() { "/" } else { before };
            return (clean_path.to_string(), Some(ed));
        }
    }
    let clean = if raw_path.is_empty() { "/" } else { raw_path };
    (clean.to_string(), None)
}

fn build_transport_object(
    net_type: Option<&str>,
    host: Option<&str>,
    path: Option<&str>,
    service_name: Option<&str>,
) -> Option<Value> {
    let kind = net_type.unwrap_or("tcp").trim().to_lowercase();
    match kind.as_str() {
        "ws" | "websocket" => {
            let mut t = Map::new();
            t.insert("type".into(), Value::String("ws".into()));
            let (clean_path, ed) = split_ws_early_data(path.unwrap_or("/"));
            t.insert("path".into(), Value::String(clean_path));
            if let Some(max_ed) = ed.filter(|&v| v > 0) {
                t.insert("max_early_data".into(), Value::Number(max_ed.into()));
                t.insert(
                    "early_data_header_name".into(),
                    Value::String("Sec-WebSocket-Protocol".into()),
                );
            }
            if let Some(h) = host.filter(|h| !h.trim().is_empty()) {
                t.insert("headers".into(), json!({ "Host": h.trim() }));
            }
            Some(Value::Object(t))
        }
        "httpupgrade" => {
            let mut t = Map::new();
            t.insert("type".into(), Value::String("httpupgrade".into()));
            t.insert(
                "path".into(),
                Value::String(path.filter(|p| !p.is_empty()).unwrap_or("/").to_string()),
            );
            if let Some(h) = host.filter(|h| !h.trim().is_empty()) {
                t.insert("host".into(), Value::String(h.trim().to_string()));
            }
            Some(Value::Object(t))
        }
        "grpc" => {
            let mut t = Map::new();
            t.insert("type".into(), Value::String("grpc".into()));
            let svc = service_name
                .or(path)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("GunService");
            t.insert("service_name".into(), Value::String(svc.trim().to_string()));
            Some(Value::Object(t))
        }
        "h2" | "http" => {
            let mut t = Map::new();
            t.insert("type".into(), Value::String("http".into()));
            if let Some(h) = host.filter(|h| !h.trim().is_empty()) {
                let hosts: Vec<Value> = h
                    .split(',')
                    .map(|x| x.trim())
                    .filter(|x| !x.is_empty())
                    .map(|x| Value::String(x.to_string()))
                    .collect();
                if !hosts.is_empty() {
                    t.insert("host".into(), Value::Array(hosts));
                }
            }
            if let Some(p) = path.filter(|p| !p.trim().is_empty()) {
                t.insert("path".into(), Value::String(p.trim().to_string()));
            }
            Some(Value::Object(t))
        }
        _ => None,
    }
}

fn new_profile(
    name: String,
    protocol: ProtocolKind,
    server: String,
    port: u16,
    raw_uri: String,
    outbound_json: Value,
    sni: Option<String>,
    host_header: Option<String>,
    path: Option<String>,
    transport: Option<String>,
    utls_fingerprint: Option<String>,
    allow_insecure: bool,
    source_group: &str,
) -> VpnProfile {
    VpnProfile {
        id: Uuid::new_v4().to_string(),
        name,
        protocol,
        server,
        port,
        raw_uri,
        outbound_json,
        sni,
        host_header,
        path,
        transport,
        utls_fingerprint,
        allow_insecure,
        latency_ms: None,
        last_tested_at: None,
        source_group: source_group.to_string(),
        created_at: Utc::now().to_rfc3339(),
    }
}

fn parse_vless(uri: &str, source_group: &str) -> Result<VpnProfile, String> {
    let url = Url::parse(uri).map_err(|e| format!("Invalid VLESS URI: {e}"))?;
    let uuid = url.username().trim().to_string();
    if uuid.is_empty() {
        return Err("VLESS URI missing UUID".into());
    }
    let server = url.host_str().ok_or("VLESS URI missing host")?.trim_matches(['[', ']']).to_string();
    let port = url.port().unwrap_or(443);
    let q = query_map(&url);
    let name = decode_fragment(url.fragment());

    let sec = q.get("security").map(|s| s.to_lowercase()).unwrap_or_else(|| "none".into());
    let tls_on = sec == "tls" || sec == "reality";
    let sni = q.get("sni").cloned().or_else(|| q.get("peer").cloned());
    let fp = q.get("fp").cloned();
    let alpn = q.get("alpn").cloned();
    let allow_insecure = matches!(q.get("allowinsecure").map(|s| s.as_str()), Some("1" | "true"));
    let pbk = q.get("pbk").cloned();
    let sid = q.get("sid").cloned();
    let transport_kind = q.get("type").map(|s| s.to_lowercase()).unwrap_or_else(|| "tcp".into());
    let host_hdr = q.get("host").cloned();
    let path = q.get("path").cloned();
    let svc = q.get("servicename").cloned();
    let flow = q.get("flow").and_then(|s| normalize_vless_flow(s));

    let mut out = Map::new();
    out.insert("type".into(), Value::String("vless".into()));
    out.insert("tag".into(), Value::String("proxy".into()));
    out.insert("server".into(), Value::String(server.clone()));
    out.insert("server_port".into(), Value::Number(port.into()));
    out.insert("uuid".into(), Value::String(uuid));
    if let Some(f) = flow {
        out.insert("flow".into(), Value::String(f));
    }
    if let Some(tls) = build_tls_object(tls_on, sni.clone(), fp.clone(), alpn, allow_insecure, pbk, sid) {
        out.insert("tls".into(), tls);
    }
    if let Some(tr) = build_transport_object(Some(&transport_kind), host_hdr.as_deref(), path.as_deref(), svc.as_deref()) {
        out.insert("transport".into(), tr);
    }

    Ok(new_profile(
        name,
        ProtocolKind::Vless,
        server,
        port,
        uri.to_string(),
        Value::Object(out),
        sni,
        host_hdr,
        path.or(svc),
        Some(transport_kind),
        fp,
        allow_insecure,
        source_group,
    ))
}

fn parse_vmess(uri: &str, source_group: &str) -> Result<VpnProfile, String> {
    let body = uri.trim().strip_prefix("vmess://").ok_or("Not a vmess URI")?;
    if let Some(bytes) = decode_base64_flexible(body) {
        if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
            let server = v["add"].as_str().ok_or("VMess JSON missing 'add'")?.trim().to_string();
            let port: u16 = v["port"]
                .as_u64()
                .map(|n| n as u16)
                .or_else(|| v["port"].as_str().and_then(|s| s.parse().ok()))
                .ok_or("VMess JSON missing valid 'port'")?;
            let uuid = v["id"].as_str().ok_or("VMess JSON missing 'id'")?.trim().to_string();
            let alter_id = v["aid"]
                .as_u64()
                .or_else(|| v["aid"].as_str().and_then(|s| s.parse().ok()))
                .unwrap_or(0);
            let security = v["scy"].as_str().filter(|s| !s.is_empty()).unwrap_or("auto");
            let net = v["net"].as_str().unwrap_or("tcp").to_lowercase();
            let host = v["host"].as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            let path = v["path"].as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            let tls_on = v["tls"].as_str().map(|s| s.eq_ignore_ascii_case("tls")).unwrap_or(false);
            let sni = v["sni"]
                .as_str()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .or_else(|| host.clone());
            let fp = v["fp"].as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            let alpn = v["alpn"].as_str().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
            let allow_insecure = v["skip-cert-verify"].as_bool().unwrap_or(false)
                || v["allowInsecure"].as_bool().unwrap_or(false);
            let name = v["ps"]
                .as_str()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("VMess {server}:{port}"));

            let mut out = Map::new();
            out.insert("type".into(), Value::String("vmess".into()));
            out.insert("tag".into(), Value::String("proxy".into()));
            out.insert("server".into(), Value::String(server.clone()));
            out.insert("server_port".into(), Value::Number(port.into()));
            out.insert("uuid".into(), Value::String(uuid));
            out.insert("security".into(), Value::String(security.to_string()));
            out.insert("alter_id".into(), Value::Number(alter_id.into()));

            if let Some(tls) = build_tls_object(tls_on, sni.clone(), fp.clone(), alpn, allow_insecure, None, None) {
                out.insert("tls".into(), tls);
            }
            if let Some(tr) = build_transport_object(Some(&net), host.as_deref(), path.as_deref(), None) {
                out.insert("transport".into(), tr);
            }

            return Ok(new_profile(
                name,
                ProtocolKind::Vmess,
                server,
                port,
                uri.to_string(),
                Value::Object(out),
                sni,
                host,
                path,
                Some(net),
                fp,
                allow_insecure,
                source_group,
            ));
        }
    }

    // Fallback URI style vmess://uuid@host:port?...#name
    let url = Url::parse(uri).map_err(|e| format!("Invalid VMess URI: {e}"))?;
    let uuid = url.username().trim().to_string();
    let server = url.host_str().ok_or("VMess URI missing host")?.to_string();
    let port = url.port().unwrap_or(443);
    let q = query_map(&url);
    let name = decode_fragment(url.fragment());
    let tls_on = matches!(q.get("tls").or(q.get("security")).map(|s| s.as_str()), Some("tls" | "1" | "true"));
    let sni = q.get("sni").cloned();
    let fp = q.get("fp").cloned();
    let net = q.get("type").or(q.get("net")).map(|s| s.to_lowercase()).unwrap_or_else(|| "tcp".into());
    let host = q.get("host").cloned();
    let path = q.get("path").cloned();
    let allow_insecure = matches!(q.get("allowinsecure").map(|s| s.as_str()), Some("1" | "true"));

    let mut out = Map::new();
    out.insert("type".into(), Value::String("vmess".into()));
    out.insert("tag".into(), Value::String("proxy".into()));
    out.insert("server".into(), Value::String(server.clone()));
    out.insert("server_port".into(), Value::Number(port.into()));
    out.insert("uuid".into(), Value::String(uuid));
    out.insert("security".into(), Value::String("auto".into()));
    out.insert("alter_id".into(), Value::Number(0.into()));
    if let Some(tls) = build_tls_object(tls_on, sni.clone(), fp.clone(), q.get("alpn").cloned(), allow_insecure, None, None) {
        out.insert("tls".into(), tls);
    }
    if let Some(tr) = build_transport_object(Some(&net), host.as_deref(), path.as_deref(), None) {
        out.insert("transport".into(), tr);
    }

    Ok(new_profile(
        name,
        ProtocolKind::Vmess,
        server,
        port,
        uri.to_string(),
        Value::Object(out),
        sni,
        host,
        path,
        Some(net),
        fp,
        allow_insecure,
        source_group,
    ))
}

fn parse_trojan(uri: &str, source_group: &str) -> Result<VpnProfile, String> {
    let url = Url::parse(uri).map_err(|e| format!("Invalid Trojan URI: {e}"))?;
    let password = percent_decode(url.username());
    if password.is_empty() {
        return Err("Trojan URI missing password".into());
    }
    let server = url.host_str().ok_or("Trojan URI missing host")?.trim_matches(['[', ']']).to_string();
    let port = url.port().unwrap_or(443);
    let q = query_map(&url);
    let name = decode_fragment(url.fragment());

    let sec = q.get("security").map(|s| s.to_lowercase()).unwrap_or_else(|| "tls".into());
    let tls_on = sec != "none";
    let sni = q.get("sni").cloned().or_else(|| q.get("peer").cloned());
    let fp = q.get("fp").cloned();
    let alpn = q.get("alpn").cloned();
    let allow_insecure = matches!(q.get("allowinsecure").map(|s| s.as_str()), Some("1" | "true"));
    let pbk = q.get("pbk").cloned();
    let sid = q.get("sid").cloned();
    let transport_kind = q.get("type").map(|s| s.to_lowercase()).unwrap_or_else(|| "tcp".into());
    let host = q.get("host").cloned();
    let path = q.get("path").cloned();
    let svc = q.get("servicename").cloned();

    let mut out = Map::new();
    out.insert("type".into(), Value::String("trojan".into()));
    out.insert("tag".into(), Value::String("proxy".into()));
    out.insert("server".into(), Value::String(server.clone()));
    out.insert("server_port".into(), Value::Number(port.into()));
    out.insert("password".into(), Value::String(password));
    if let Some(tls) = build_tls_object(tls_on, sni.clone(), fp.clone(), alpn, allow_insecure, pbk, sid) {
        out.insert("tls".into(), tls);
    }
    if let Some(tr) = build_transport_object(Some(&transport_kind), host.as_deref(), path.as_deref(), svc.as_deref()) {
        out.insert("transport".into(), tr);
    }

    Ok(new_profile(
        name,
        ProtocolKind::Trojan,
        server,
        port,
        uri.to_string(),
        Value::Object(out),
        sni,
        host,
        path.or(svc),
        Some(transport_kind),
        fp,
        allow_insecure,
        source_group,
    ))
}

fn parse_ss(uri: &str, source_group: &str) -> Result<VpnProfile, String> {
    let raw = uri.trim().strip_prefix("ss://").ok_or("Not ss://")?;
    let (without_frag, frag) = match raw.split_once('#') {
        Some((a, b)) => (a, Some(b)),
        None => (raw, None),
    };
    let name = decode_fragment(frag);
    let main_part = without_frag.split('?').next().unwrap_or(without_frag);

    let (method, password, server, port) = if let Some((userinfo, hostport)) = main_part.split_once('@') {
        let (m, p) = if userinfo.contains(':') {
            let (m, p) = userinfo.split_once(':').unwrap();
            (m.to_string(), percent_decode(p))
        } else {
            let decoded = decode_base64_flexible(userinfo).ok_or("Invalid base64 userinfo in ss://")?;
            let text = String::from_utf8(decoded).map_err(|_| "Non-UTF8 userinfo in ss://")?;
            let (m, p) = text.split_once(':').ok_or("Malformed method:password in ss://")?;
            (m.to_string(), p.to_string())
        };
        let (h, pt) = split_host_port(hostport)?;
        (m, p, h, pt)
    } else {
        let decoded = decode_base64_flexible(main_part).ok_or("Invalid legacy base64 ss://")?;
        let text = String::from_utf8(decoded).map_err(|_| "Non-UTF8 legacy ss://")?;
        let (mp, hp) = text.rsplit_once('@').ok_or("Malformed legacy ss://")?;
        let (m, p) = mp.split_once(':').ok_or("Malformed method:password in legacy ss://")?;
        let (h, pt) = split_host_port(hp)?;
        (m.to_string(), p.to_string(), h, pt)
    };

    let out = json!({
        "type": "shadowsocks",
        "tag": "proxy",
        "server": server,
        "server_port": port,
        "method": method,
        "password": password
    });

    Ok(new_profile(
        name,
        ProtocolKind::Shadowsocks,
        server,
        port,
        uri.to_string(),
        out,
        None,
        None,
        None,
        Some("tcp".into()),
        None,
        false,
        source_group,
    ))
}

fn parse_hysteria2(uri: &str, source_group: &str) -> Result<VpnProfile, String> {
    let normalized = if uri.starts_with("hy2://") {
        format!("hysteria2://{}", &uri[6..])
    } else {
        uri.to_string()
    };
    let url = Url::parse(&normalized).map_err(|e| format!("Invalid Hysteria2 URI: {e}"))?;
    let auth = percent_decode(url.username());
    let server = url.host_str().ok_or("Hysteria2 missing host")?.trim_matches(['[', ']']).to_string();
    let port = url.port().unwrap_or(443);
    let q = query_map(&url);
    let name = decode_fragment(url.fragment());
    let sni = q.get("sni").cloned().or_else(|| q.get("peer").cloned());
    let allow_insecure = matches!(q.get("insecure").or(q.get("allowinsecure")).map(|s| s.as_str()), Some("1" | "true"));

    let mut out = Map::new();
    out.insert("type".into(), Value::String("hysteria2".into()));
    out.insert("tag".into(), Value::String("proxy".into()));
    out.insert("server".into(), Value::String(server.clone()));
    out.insert("server_port".into(), Value::Number(port.into()));
    out.insert("password".into(), Value::String(auth));
    if let Some(obfs) = q.get("obfs").filter(|o| *o == "salamander") {
        if let Some(opw) = q.get("obfs-password") {
            out.insert("obfs".into(), json!({ "type": obfs, "password": opw }));
        }
    }
    if let Some(tls) = build_tls_object(true, sni.clone(), None, None, allow_insecure, None, None) {
        out.insert("tls".into(), tls);
    }

    Ok(new_profile(
        name,
        ProtocolKind::Hysteria2,
        server,
        port,
        uri.to_string(),
        Value::Object(out),
        sni,
        None,
        None,
        Some("quic".into()),
        None,
        allow_insecure,
        source_group,
    ))
}

fn parse_tuic(uri: &str, source_group: &str) -> Result<VpnProfile, String> {
    let url = Url::parse(uri).map_err(|e| format!("Invalid TUIC URI: {e}"))?;
    let uuid = url.username().to_string();
    let password = url.password().map(percent_decode).unwrap_or_default();
    let server = url.host_str().ok_or("TUIC missing host")?.trim_matches(['[', ']']).to_string();
    let port = url.port().unwrap_or(443);
    let q = query_map(&url);
    let name = decode_fragment(url.fragment());
    let sni = q.get("sni").cloned();
    let allow_insecure = matches!(q.get("allowinsecure").or(q.get("allow_insecure")).map(|s| s.as_str()), Some("1" | "true"));
    let cc = q.get("congestion_control").cloned().unwrap_or_else(|| "bbr".into());
    let udp_mode = q.get("udp_relay_mode").cloned().unwrap_or_else(|| "native".into());
    let alpn = q.get("alpn").cloned();

    let mut out = Map::new();
    out.insert("type".into(), Value::String("tuic".into()));
    out.insert("tag".into(), Value::String("proxy".into()));
    out.insert("server".into(), Value::String(server.clone()));
    out.insert("server_port".into(), Value::Number(port.into()));
    out.insert("uuid".into(), Value::String(uuid));
    out.insert("password".into(), Value::String(password));
    out.insert("congestion_control".into(), Value::String(cc));
    out.insert("udp_relay_mode".into(), Value::String(udp_mode));
    if let Some(tls) = build_tls_object(true, sni.clone(), None, alpn, allow_insecure, None, None) {
        out.insert("tls".into(), tls);
    }

    Ok(new_profile(
        name,
        ProtocolKind::Tuic,
        server,
        port,
        uri.to_string(),
        Value::Object(out),
        sni,
        None,
        None,
        Some("quic".into()),
        None,
        allow_insecure,
        source_group,
    ))
}

fn parse_ssh(uri: &str, source_group: &str) -> Result<VpnProfile, String> {
    let url = Url::parse(uri).map_err(|e| format!("Invalid SSH URI: {e}"))?;
    let user = percent_decode(url.username());
    let password = url.password().map(percent_decode).unwrap_or_default();
    let server = url.host_str().ok_or("SSH missing host")?.trim_matches(['[', ']']).to_string();
    let port = url.port().unwrap_or(22);
    let name = decode_fragment(url.fragment());

    let mut out = Map::new();
    out.insert("type".into(), Value::String("ssh".into()));
    out.insert("tag".into(), Value::String("proxy".into()));
    out.insert("server".into(), Value::String(server.clone()));
    out.insert("server_port".into(), Value::Number(port.into()));
    if !user.is_empty() {
        out.insert("user".into(), Value::String(user));
    }
    if !password.is_empty() {
        out.insert("password".into(), Value::String(password));
    }

    Ok(new_profile(
        name,
        ProtocolKind::Ssh,
        server,
        port,
        uri.to_string(),
        Value::Object(out),
        None,
        None,
        None,
        Some("tcp".into()),
        None,
        false,
        source_group,
    ))
}

pub fn parse_wireguard_conf(text: &str, name_hint: &str, source_group: &str) -> Result<VpnProfile, String> {
    let mut priv_key = String::new();
    let mut addresses: Vec<String> = Vec::new();
    let mut pub_key = String::new();
    let mut psk = String::new();
    let mut endpoint = String::new();
    let mut mtu: Option<u64> = None;

    for raw_line in text.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('[') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim().to_lowercase();
            let val = v.trim();
            match key.as_str() {
                "privatekey" => priv_key = val.to_string(),
                "address" => {
                    addresses = val
                        .split(',')
                        .map(|a| a.trim().to_string())
                        .filter(|a| !a.is_empty())
                        .collect();
                }
                "publickey" => pub_key = val.to_string(),
                "presharedkey" => psk = val.to_string(),
                "endpoint" => endpoint = val.to_string(),
                "mtu" => mtu = val.parse::<u64>().ok(),
                _ => {}
            }
        }
    }

    if priv_key.is_empty() || pub_key.is_empty() || endpoint.is_empty() {
        return Err("WireGuard config missing PrivateKey, PublicKey, or Endpoint".into());
    }
    let (server, port) = split_host_port(&endpoint)?;
    if addresses.is_empty() {
        addresses.push("10.0.0.2/32".to_string());
    }

    let mut peer = Map::new();
    peer.insert("address".into(), Value::String(server.clone()));
    peer.insert("port".into(), Value::Number(port.into()));
    peer.insert("public_key".into(), Value::String(pub_key));
    if !psk.is_empty() {
        peer.insert("pre_shared_key".into(), Value::String(psk));
    }
    peer.insert("allowed_ips".into(), json!(["0.0.0.0/0", "::/0"]));

    let mut ep = Map::new();
    ep.insert("type".into(), Value::String("wireguard".into()));
    ep.insert("tag".into(), Value::String("proxy".into()));
    ep.insert("address".into(), json!(addresses));
    ep.insert("private_key".into(), Value::String(priv_key));
    ep.insert("peers".into(), Value::Array(vec![Value::Object(peer)]));
    if let Some(m) = mtu {
        ep.insert("mtu".into(), Value::Number(m.into()));
    }

    Ok(new_profile(
        name_hint.to_string(),
        ProtocolKind::WireGuard,
        server,
        port,
        text.to_string(),
        Value::Object(ep),
        None,
        None,
        None,
        Some("wireguard".into()),
        None,
        false,
        source_group,
    ))
}

fn split_host_port(hp: &str) -> Result<(String, u16), String> {
    let s = hp.trim();
    if let Some(rest) = s.strip_prefix('[') {
        let (h, p) = rest.split_once("]:").ok_or("Invalid IPv6 host:port")?;
        let port = p.parse::<u16>().map_err(|_| "Invalid port")?;
        return Ok((h.to_string(), port));
    }
    let (h, p) = s.rsplit_once(':').ok_or("Missing :port")?;
    let port = p.parse::<u16>().map_err(|_| "Invalid port")?;
    Ok((h.to_string(), port))
}

pub fn parse_json_config(raw: &str, source_group: &str) -> Result<VpnProfile, String> {
    let v: Value = serde_json::from_str(raw.trim()).map_err(|e| format!("Invalid JSON: {e}"))?;
    if let Some(outbounds) = v.get("outbounds").and_then(|o| o.as_array()) {
        let main_out = outbounds
            .iter()
            .find(|o| {
                let t = o.get("type").and_then(|x| x.as_str()).unwrap_or("");
                !matches!(t, "direct" | "block" | "dns" | "selector" | "urltest")
            })
            .cloned()
            .ok_or("No proxy outbound found inside JSON config")?;

        let server = main_out["server"].as_str().unwrap_or("custom").to_string();
        let port = main_out["server_port"].as_u64().unwrap_or(443) as u16;
        let name = main_out["tag"]
            .as_str()
            .filter(|t| !t.is_empty())
            .unwrap_or("JSON Config")
            .to_string();
        return Ok(new_profile(
            name,
            ProtocolKind::CustomRaw,
            server,
            port,
            raw.to_string(),
            v,
            None,
            None,
            None,
            Some("custom".into()),
            None,
            false,
            source_group,
        ));
    }

    if v.get("type").is_some() {
        let server = v["server"].as_str().unwrap_or("custom").to_string();
        let port = v["server_port"].as_u64().unwrap_or(443) as u16;
        let name = v["tag"]
            .as_str()
            .filter(|t| !t.is_empty())
            .unwrap_or("Outbound Config")
            .to_string();
        return Ok(new_profile(
            name,
            ProtocolKind::CustomRaw,
            server,
            port,
            raw.to_string(),
            v,
            None,
            None,
            None,
            Some("custom".into()),
            None,
            false,
            source_group,
        ));
    }

    Err("Unrecognized JSON config structure".into())
}

pub fn parse_single_line(line: &str, source_group: &str) -> Result<VpnProfile, String> {
    let trimmed = line.trim();
    let lower = trimmed.to_lowercase();
    if lower.starts_with("vless://") {
        parse_vless(trimmed, source_group)
    } else if lower.starts_with("vmess://") {
        parse_vmess(trimmed, source_group)
    } else if lower.starts_with("trojan://") {
        parse_trojan(trimmed, source_group)
    } else if lower.starts_with("ss://") {
        parse_ss(trimmed, source_group)
    } else if lower.starts_with("hysteria2://") || lower.starts_with("hy2://") {
        parse_hysteria2(trimmed, source_group)
    } else if lower.starts_with("tuic://") {
        parse_tuic(trimmed, source_group)
    } else if lower.starts_with("ssh://") {
        parse_ssh(trimmed, source_group)
    } else {
        Err("Unsupported protocol link".into())
    }
}

pub fn parse_import_text(raw: &str, source_group: &str) -> Result<Vec<VpnProfile>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Empty config input".into());
    }
    if trimmed.starts_with('{') {
        return Ok(vec![parse_json_config(trimmed, source_group)?]);
    }
    if trimmed.contains("[Interface]") && trimmed.contains("[Peer]") {
        return Ok(vec![parse_wireguard_conf(trimmed, "WireGuard Tunnel", source_group)?]);
    }

    let mut profiles = Vec::new();
    for line in trimmed.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') || l.starts_with("//") {
            continue;
        }
        if let Ok(p) = parse_single_line(l, source_group) {
            profiles.push(p);
        }
    }
    if !profiles.is_empty() {
        return Ok(profiles);
    }

    // Try base64-encoded subscription blob
    if let Some(decoded) = decode_base64_flexible(trimmed) {
        if let Ok(text) = String::from_utf8(decoded) {
            for line in text.lines() {
                let l = line.trim();
                if l.is_empty() {
                    continue;
                }
                if let Ok(p) = parse_single_line(l, source_group) {
                    profiles.push(p);
                }
            }
            if !profiles.is_empty() {
                return Ok(profiles);
            }
        }
    }

    Err("No valid VLESS, VMess, Trojan, Shadowsocks, Hysteria2, TUIC, SSH, WireGuard, or JSON config found".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vless_ws_tls() {
        let uri = "vless://b831381d-6324-4d53-ad4f-8cda48b30811@104.21.10.2:443?encryption=none&security=tls&sni=cdn.example.com&fp=chrome&type=ws&host=ws.example.com&path=%2Fstream#SG%20Fast%20Node";
        let p = parse_single_line(uri, "Test").unwrap();
        assert_eq!(p.protocol, ProtocolKind::Vless);
        assert_eq!(p.name, "SG Fast Node");
        assert_eq!(p.server, "104.21.10.2");
        assert_eq!(p.port, 443);
        assert_eq!(p.sni.as_deref(), Some("cdn.example.com"));
        assert_eq!(p.host_header.as_deref(), Some("ws.example.com"));
    }

    #[test]
    fn parses_vless_flow_none_and_ws_ed() {
        let uri = "vless://b831381d-6324-4d53-ad4f-8cda48b30811@ghost.mysticmatrix.store:443?encryption=none&security=tls&sni=fast.com&flow=none&type=ws&host=fast.com&path=%2F%3Fed%3D2048#BUY";
        let p = parse_single_line(uri, "Test").unwrap();
        assert!(p.outbound_json.get("flow").is_none());
        assert_eq!(p.outbound_json["transport"]["path"], "/");
        assert_eq!(p.outbound_json["transport"]["max_early_data"], 2048);
    }

    #[test]
    fn parses_vmess_base64() {
        let payload = json!({
            "v": "2", "ps": "VMess Gaming", "add": "1.2.3.4", "port": "443",
            "id": "b831381d-6324-4d53-ad4f-8cda48b30811", "aid": "0",
            "net": "ws", "host": "sni.test", "path": "/vm", "tls": "tls"
        });
        let b64 = STANDARD.encode(payload.to_string());
        let p = parse_single_line(&format!("vmess://{b64}"), "Test").unwrap();
        assert_eq!(p.protocol, ProtocolKind::Vmess);
        assert_eq!(p.name, "VMess Gaming");
        assert_eq!(p.port, 443);
    }

    #[test]
    fn parses_wireguard_conf() {
        let conf = "[Interface]\nPrivateKey = AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\nAddress = 10.66.66.2/32\nMTU = 1380\n[Peer]\nPublicKey = BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB=\nEndpoint = 198.51.100.10:51820\n";
        let list = parse_import_text(conf, "Test").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].protocol, ProtocolKind::WireGuard);
        assert_eq!(list[0].port, 51820);
    }
}
