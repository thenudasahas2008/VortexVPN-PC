use crate::models::{RoutingMode, SiteCheckResult, SpeedTestProgress, SpeedTestResult};
use chrono::Utc;
use futures_util::stream;
use futures_util::StreamExt;
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

fn build_stream_client(via_proxy_port: Option<u16>, http1_only: bool) -> Result<reqwest::Client, String> {
    let mut b = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .connect_timeout(Duration::from_secs(6))
        .tcp_nodelay(true)
        .user_agent("VortexVPN-SpeedTest/1.0");
    if http1_only {
        b = b.http1_only();
    }
    if let Some(p) = via_proxy_port {
        let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{p}"))
            .map_err(|e| format!("Proxy client error: {e}"))?;
        b = b.proxy(proxy);
    }
    b.build().map_err(|e| format!("HTTP client error: {e}"))
}

fn rolling_window_mbps(samples: &mut VecDeque<(Instant, u64)>, now: Instant, total_bytes: u64) -> f64 {
    samples.push_back((now, total_bytes));
    while samples.len() > 2 && now.duration_since(samples[0].0) > Duration::from_millis(900) {
        samples.pop_front();
    }
    if let (Some(first), Some(last)) = (samples.front(), samples.back()) {
        let dt = last.0.duration_since(first.0).as_secs_f64();
        if dt >= 0.12 {
            let db = last.1.saturating_sub(first.1);
            return (db as f64 * 8.0) / (dt * 1_000_000.0);
        }
    }
    0.0
}

pub async fn run_speed_test(
    app: AppHandle,
    routing_mode: RoutingMode,
    is_connected: bool,
    mixed_port: u16,
    profile_name: String,
    cancel: Arc<AtomicBool>,
) -> Result<SpeedTestResult, String> {
    let proxy_port = if is_connected && routing_mode == RoutingMode::SystemProxy {
        Some(mixed_port)
    } else {
        None
    };

    // Dedicated client for latency probes (keep-alive reused so TLS handshake isn't repeated)
    let ping_client = build_stream_client(proxy_port, false)?;

    // 1. Ping + Jitter (8 probes; sample 0 warms TLS and is discarded)
    let _ = app.emit(
        "vpn://speedtest-progress",
        SpeedTestProgress {
            stage: "ping".into(),
            progress_pct: 4,
            ping_ms: 0.0,
            jitter_ms: 0.0,
            download_mbps: 0.0,
            upload_mbps: 0.0,
        },
    );

    let ping_urls = [
        "https://speed.cloudflare.com/__down?bytes=0",
        "https://cp.cloudflare.com/generate_204",
        "https://www.gstatic.com/generate_204",
    ];
    let mut ping_url_idx = 0usize;
    let mut rtts = Vec::new();
    for i in 0..8 {
        if cancel.load(Ordering::Relaxed) {
            return Err("SPEEDTEST_CANCELLED".into());
        }
        let t0 = Instant::now();
        let target_url = ping_urls[ping_url_idx];
        match ping_client.get(target_url).send().await {
            Ok(r) if r.status().is_success() => {
                let _ = r.bytes().await;
                let ms = t0.elapsed().as_secs_f64() * 1000.0;
                if i > 0 {
                    rtts.push(ms);
                }
            }
            _ => {
                if ping_url_idx + 1 < ping_urls.len() {
                    ping_url_idx += 1;
                }
            }
        }
        let pct = 5 + ((i + 1) * 2) as u8;
        let cur_avg = if rtts.is_empty() {
            0.0
        } else {
            rtts.iter().sum::<f64>() / rtts.len() as f64
        };
        let _ = app.emit(
            "vpn://speedtest-progress",
            SpeedTestProgress {
                stage: "ping".into(),
                progress_pct: pct,
                ping_ms: cur_avg,
                jitter_ms: calc_jitter(&rtts),
                download_mbps: 0.0,
                upload_mbps: 0.0,
            },
        );
    }
    let ping_ms = if rtts.is_empty() {
        0.0
    } else {
        rtts.iter().sum::<f64>() / rtts.len() as f64
    };
    let jitter_ms = calc_jitter(&rtts);

    // 2. Multi-connection Download (4 independent HTTP/1.1 TCP sockets, 7.5s, discard 1.0s slow-start)
    // Rotates automatically to OVH proof mirrors if Cloudflare rate-limits (HTTP 429) on shared VPN IPs.
    let dl_bytes = Arc::new(AtomicU64::new(0));
    let dl_stop = Arc::new(AtomicBool::new(false));
    let dl_start = Instant::now();
    let dl_duration = Duration::from_millis(7500);
    let warmup_cutoff = Duration::from_millis(1000);
    let dl_mirrors = Arc::new(vec![
        "https://speed.cloudflare.com/__down?bytes=25000000",
        "https://proof.ovh.net/files/100Mb.dat",
        "https://proof.ovh.net/files/10Mb.dat",
    ]);
    let mut dl_tasks = Vec::new();

    for _ in 0..4 {
        let c = build_stream_client(proxy_port, true)?;
        let counter = Arc::clone(&dl_bytes);
        let stop = Arc::clone(&dl_stop);
        let user_cancel = Arc::clone(&cancel);
        let mirrors = Arc::clone(&dl_mirrors);
        dl_tasks.push(tokio::spawn(async move {
            let mut mirror_idx = 0usize;
            while !stop.load(Ordering::Relaxed)
                && !user_cancel.load(Ordering::Relaxed)
                && dl_start.elapsed() < dl_duration
                && mirror_idx < mirrors.len()
            {
                let Ok(resp) = c.get(mirrors[mirror_idx]).send().await else {
                    mirror_idx += 1;
                    continue;
                };
                if !resp.status().is_success() {
                    mirror_idx += 1;
                    continue;
                }
                let mut stream = resp.bytes_stream();
                while let Some(Ok(chunk)) = stream.next().await {
                    counter.fetch_add(chunk.len() as u64, Ordering::Relaxed);
                    if stop.load(Ordering::Relaxed)
                        || user_cancel.load(Ordering::Relaxed)
                        || dl_start.elapsed() >= dl_duration
                    {
                        break;
                    }
                }
            }
        }));
    }

    let mut dl_window = VecDeque::new();
    let mut dl_warmup_bytes: Option<(Instant, u64)> = None;
    let mut dl_last_live = 0.0f64;

    while dl_start.elapsed() < dl_duration {
        if cancel.load(Ordering::Relaxed) {
            dl_stop.store(true, Ordering::Relaxed);
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        let now = Instant::now();
        let elapsed = now.duration_since(dl_start);
        let total = dl_bytes.load(Ordering::Relaxed);

        if dl_warmup_bytes.is_none() && elapsed >= warmup_cutoff {
            dl_warmup_bytes = Some((now, total));
        }

        let live_mbps = rolling_window_mbps(&mut dl_window, now, total);
        if live_mbps > 0.0 {
            dl_last_live = live_mbps;
        }
        let pct = (21.0 + (elapsed.as_secs_f64() / dl_duration.as_secs_f64()) * 37.0).min(58.0) as u8;
        let _ = app.emit(
            "vpn://speedtest-progress",
            SpeedTestProgress {
                stage: "download".into(),
                progress_pct: pct,
                ping_ms,
                jitter_ms,
                download_mbps: dl_last_live,
                upload_mbps: 0.0,
            },
        );
        if dl_tasks.iter().all(|t| t.is_finished()) {
            break;
        }
    }
    dl_stop.store(true, Ordering::Relaxed);
    for t in dl_tasks {
        let _ = t.await;
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("SPEEDTEST_CANCELLED".into());
    }

    let dl_end = Instant::now();
    let dl_total_final = dl_bytes.load(Ordering::Relaxed);
    let download_mbps = match dl_warmup_bytes {
        Some((w_t, w_b)) if dl_end.duration_since(w_t).as_secs_f64() >= 1.0 => {
            let dt = dl_end.duration_since(w_t).as_secs_f64();
            let db = dl_total_final.saturating_sub(w_b);
            (db as f64 * 8.0) / (dt * 1_000_000.0)
        }
        _ => {
            let dt = dl_end.duration_since(dl_start).as_secs_f64().max(0.2);
            (dl_total_final as f64 * 8.0) / (dt * 1_000_000.0)
        }
    };

    // 3. Multi-connection Streaming Upload (4 independent HTTP/1.1 TCP sockets, 6.5s)
    let ul_bytes = Arc::new(AtomicU64::new(0));
    let ul_stop = Arc::new(AtomicBool::new(false));
    let ul_start = Instant::now();
    let ul_duration = Duration::from_millis(6500);
    let chunk_data = Arc::new(vec![0x5Au8; 64 * 1024]);
    let ul_mirrors = Arc::new(vec![
        ("https://speed.cloudflare.com/__up", 32usize),
        ("https://httpbin.org/post", 12usize),
        ("https://postman-echo.com/post", 12usize),
    ]);
    let mut ul_tasks = Vec::new();

    for _ in 0..4 {
        let c = build_stream_client(proxy_port, true)?;
        let counter = Arc::clone(&ul_bytes);
        let stop = Arc::clone(&ul_stop);
        let user_cancel = Arc::clone(&cancel);
        let chunk = Arc::clone(&chunk_data);
        let mirrors = Arc::clone(&ul_mirrors);
        ul_tasks.push(tokio::spawn(async move {
            let mut mirror_idx = 0usize;
            while !stop.load(Ordering::Relaxed)
                && !user_cancel.load(Ordering::Relaxed)
                && ul_start.elapsed() < ul_duration
                && mirror_idx < mirrors.len()
            {
                let (endpoint, max_chunks) = mirrors[mirror_idx];
                let wave_bytes = Arc::new(AtomicU64::new(0));
                let cnt = Arc::clone(&counter);
                let w_cnt = Arc::clone(&wave_bytes);
                let stp = Arc::clone(&stop);
                let uc = Arc::clone(&user_cancel);
                let ch = Arc::clone(&chunk);
                let body_stream = stream::unfold(0usize, move |sent_chunks| {
                    let cnt_i = Arc::clone(&cnt);
                    let w_cnt_i = Arc::clone(&w_cnt);
                    let stp_i = Arc::clone(&stp);
                    let uc_i = Arc::clone(&uc);
                    let ch_i = Arc::clone(&ch);
                    async move {
                        if sent_chunks >= max_chunks
                            || stp_i.load(Ordering::Relaxed)
                            || uc_i.load(Ordering::Relaxed)
                            || ul_start.elapsed() >= ul_duration
                        {
                            return None;
                        }
                        let len = ch_i.len() as u64;
                        cnt_i.fetch_add(len, Ordering::Relaxed);
                        w_cnt_i.fetch_add(len, Ordering::Relaxed);
                        Some((Ok::<Vec<u8>, std::io::Error>(ch_i.as_ref().clone()), sent_chunks + 1))
                    }
                });
                let res = c
                    .post(endpoint)
                    .body(reqwest::Body::wrap_stream(body_stream))
                    .send()
                    .await;
                match res {
                    Ok(r) if r.status().is_success() => {}
                    _ => {
                        // Roll back rejected wave bytes so blocked mirrors don't inflate speed
                        let rejected = wave_bytes.load(Ordering::Relaxed);
                        let _ = counter.try_update(Ordering::Relaxed, Ordering::Relaxed, |cur| {
                            Some(cur.saturating_sub(rejected))
                        });
                        mirror_idx += 1;
                    }
                }
            }
        }));
    }

    let mut ul_window = VecDeque::new();
    let mut ul_warmup_bytes: Option<(Instant, u64)> = None;
    let mut ul_last_live = 0.0f64;

    while ul_start.elapsed() < ul_duration {
        if cancel.load(Ordering::Relaxed) {
            ul_stop.store(true, Ordering::Relaxed);
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        let now = Instant::now();
        let elapsed = now.duration_since(ul_start);
        let total = ul_bytes.load(Ordering::Relaxed);

        if ul_warmup_bytes.is_none() && elapsed >= warmup_cutoff {
            ul_warmup_bytes = Some((now, total));
        }

        let live_mbps = rolling_window_mbps(&mut ul_window, now, total);
        if live_mbps > 0.0 {
            ul_last_live = live_mbps;
        }
        let pct = (60.0 + (elapsed.as_secs_f64() / ul_duration.as_secs_f64()) * 32.0).min(92.0) as u8;
        let _ = app.emit(
            "vpn://speedtest-progress",
            SpeedTestProgress {
                stage: "upload".into(),
                progress_pct: pct,
                ping_ms,
                jitter_ms,
                download_mbps,
                upload_mbps: ul_last_live,
            },
        );
        if ul_tasks.iter().all(|t| t.is_finished()) {
            break;
        }
    }
    ul_stop.store(true, Ordering::Relaxed);
    for t in ul_tasks {
        let _ = t.await;
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("SPEEDTEST_CANCELLED".into());
    }

    let ul_end = Instant::now();
    let ul_total_final = ul_bytes.load(Ordering::Relaxed);
    let upload_mbps = match ul_warmup_bytes {
        Some((w_t, w_b)) if ul_end.duration_since(w_t).as_secs_f64() >= 1.0 => {
            let dt = ul_end.duration_since(w_t).as_secs_f64();
            let db = ul_total_final.saturating_sub(w_b);
            (db as f64 * 8.0) / (dt * 1_000_000.0)
        }
        _ => {
            let dt = ul_end.duration_since(ul_start).as_secs_f64().max(0.2);
            (ul_total_final as f64 * 8.0) / (dt * 1_000_000.0)
        }
    };

    // 4. GeoIP & Exit IP verification
    let _ = app.emit(
        "vpn://speedtest-progress",
        SpeedTestProgress {
            stage: "geoip".into(),
            progress_pct: 96,
            ping_ms,
            jitter_ms,
            download_mbps,
            upload_mbps,
        },
    );
    let (exit_ip, country, isp) = fetch_geoip(&ping_client).await;

    let result = SpeedTestResult {
        id: Uuid::new_v4().to_string(),
        timestamp: Utc::now().to_rfc3339(),
        via_vpn: is_connected,
        profile_name: if is_connected {
            profile_name
        } else {
            "Direct ISP".into()
        },
        ping_ms: (ping_ms * 10.0).round() / 10.0,
        jitter_ms: (jitter_ms * 10.0).round() / 10.0,
        download_mbps: (download_mbps * 100.0).round() / 100.0,
        upload_mbps: (upload_mbps * 100.0).round() / 100.0,
        exit_ip,
        country,
        isp,
    };

    let _ = app.emit(
        "vpn://speedtest-progress",
        SpeedTestProgress {
            stage: "done".into(),
            progress_pct: 100,
            ping_ms: result.ping_ms,
            jitter_ms: result.jitter_ms,
            download_mbps: result.download_mbps,
            upload_mbps: result.upload_mbps,
        },
    );

    Ok(result)
}

fn calc_jitter(samples: &[f64]) -> f64 {
    if samples.len() < 2 {
        return 0.0;
    }
    let diffs: Vec<f64> = samples.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
    diffs.iter().sum::<f64>() / diffs.len() as f64
}

async fn fetch_geoip(client: &reqwest::Client) -> (String, String, String) {
    if let Ok(resp) = client.get("https://ipwho.is/").send().await {
        if let Ok(v) = resp.json::<Value>().await {
            if v["success"].as_bool() == Some(true) {
                let ip = v["ip"].as_str().unwrap_or("Unknown").to_string();
                let city = v["city"].as_str().unwrap_or("").trim();
                let country = v["country"].as_str().unwrap_or("Unknown").trim();
                let loc = if !city.is_empty() && !city.eq_ignore_ascii_case(country) {
                    format!("{city}, {country}")
                } else {
                    country.to_string()
                };
                let isp = v["connection"]["isp"]
                    .as_str()
                    .or_else(|| v["connection"]["org"].as_str())
                    .unwrap_or("Unknown")
                    .to_string();
                return (ip, loc, isp);
            }
        }
    }
    if let Ok(resp) = client.get("https://ipapi.co/json/").send().await {
        if let Ok(v) = resp.json::<Value>().await {
            if let Some(ip) = v["ip"].as_str() {
                let city = v["city"].as_str().unwrap_or("").trim();
                let country = v["country_name"]
                    .as_str()
                    .or_else(|| v["country"].as_str())
                    .unwrap_or("Unknown")
                    .trim();
                let loc = if !city.is_empty() && !city.eq_ignore_ascii_case(country) {
                    format!("{city}, {country}")
                } else {
                    country.to_string()
                };
                let isp = v["org"].as_str().unwrap_or("Unknown").to_string();
                return (ip.to_string(), loc, isp);
            }
        }
    }
    if let Ok(resp) = client.get("https://1.1.1.1/cdn-cgi/trace").send().await {
        if let Ok(txt) = resp.text().await {
            let mut ip = "Unknown".to_string();
            let mut loc = "Unknown".to_string();
            for line in txt.lines() {
                if let Some(v) = line.strip_prefix("ip=") {
                    ip = v.trim().to_string();
                } else if let Some(v) = line.strip_prefix("loc=") {
                    loc = v.trim().to_string();
                }
            }
            return (ip, loc, "Cloudflare Trace".into());
        }
    }
    ("Unavailable".into(), "-".into(), "-".into())
}

pub async fn check_site_access(
    target: &str,
    routing_mode: RoutingMode,
    is_connected: bool,
    mixed_port: u16,
) -> Result<SiteCheckResult, String> {
    let trimmed = target.trim();
    let url = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}/")
    };
    let proxy_port = if is_connected && routing_mode == RoutingMode::SystemProxy {
        Some(mixed_port)
    } else {
        None
    };
    let mut b = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/134.0.0.0 Safari/537.36");
    if let Some(p) = proxy_port {
        let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{p}"))
            .map_err(|e| format!("Proxy error: {e}"))?;
        b = b.proxy(proxy);
    }
    let client = b.build().map_err(|e| format!("Client error: {e}"))?;
    let t0 = Instant::now();
    match client.get(&url).send().await {
        Ok(resp) => {
            let ms = t0.elapsed().as_millis() as u32;
            let code = resp.status().as_u16();
            let ok = code < 400;
            let detail = if ok {
                format!("Reachable ({code}) in {ms} ms")
            } else if code == 403 || code == 503 {
                format!("HTTP {code} (Cloudflare/WAF challenge on current exit IP — try another node or check DNS) in {ms} ms")
            } else {
                format!("HTTP {code} in {ms} ms")
            };
            Ok(SiteCheckResult {
                url,
                status_code: code,
                latency_ms: ms,
                ok,
                via_vpn: is_connected,
                detail,
            })
        }
        Err(e) => Ok(SiteCheckResult {
            url,
            status_code: 0,
            latency_ms: t0.elapsed().as_millis() as u32,
            ok: false,
            via_vpn: is_connected,
            detail: format!("Request error: {e}"),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculates_rolling_mbps_and_jitter() {
        let mut q = VecDeque::new();
        let t0 = Instant::now();
        assert_eq!(rolling_window_mbps(&mut q, t0, 0), 0.0);
        // 1,250,000 bytes in 0.5s = 20.0 Mbps
        let mbps = rolling_window_mbps(&mut q, t0 + Duration::from_millis(500), 1_250_000);
        assert!((mbps - 20.0).abs() < 0.05);
        assert!((calc_jitter(&[20.0, 24.0, 22.0]) - 3.0).abs() < 0.01);
    }
}
