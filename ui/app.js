const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const { getCurrentWindow } = window.__TAURI__.window;

const appWindow = getCurrentWindow();

const state = {
  settings: null,
  profiles: [],
  telemetry: null,
  diagnostics: null,
  speedtests: [],
  logs: [],
  coreLogTail: "",
  sortFastest: false,
  searchTerm: "",
  chartDl: Array(60).fill(0),
  chartUl: Array(60).fill(0),
  peakDlMbps: 0,
  peakUlMbps: 0,
  lastChartPushMs: 0,
  deleteTargetId: null,
  uptimeTimer: null,
  pollTimer: null,
  pingingIds: new Set(),
  lastRenderedPhase: null,
  lastRenderedProfileId: null,
};

function getPingVisual(latencyMs, isMeasuring = false) {
  if (isMeasuring) return { text: "... ms", cls: "ping-testing" };
  if (latencyMs != null) {
    const cls = latencyMs < 120 ? "ping-good" : latencyMs < 260 ? "ping-mid" : "ping-bad";
    return { text: `${latencyMs} ms`, cls };
  }
  return { text: "-- ms", cls: "" };
}

function $(id) {
  return document.getElementById(id);
}

function showToast(message, kind = "ok") {
  const stack = $("toast-container");
  const el = document.createElement("div");
  el.className = `toast ${kind}`;
  el.textContent = message;
  stack.appendChild(el);
  setTimeout(() => {
    el.remove();
  }, 3800);
}

function formatMbps(bps) {
  return (bps * 8) / 1_000_000;
}

function formatBytesPerSec(bps) {
  if (bps < 1024) return `${bps} B/s`;
  if (bps < 1024 * 1024) return `${(bps / 1024).toFixed(1)} KB/s`;
  return `${(bps / (1024 * 1024)).toFixed(2)} MB/s`;
}

function formatTotalBytes(bytes) {
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

function formatDuration(epochSec) {
  if (!epochSec) return "00:00:00";
  const now = Math.floor(Date.now() / 1000);
  const diff = Math.max(0, now - epochSec);
  const h = String(Math.floor(diff / 3600)).padStart(2, "0");
  const m = String(Math.floor((diff % 3600) / 60)).padStart(2, "0");
  const s = String(diff % 60).padStart(2, "0");
  return `${h}:${m}:${s}`;
}

function escapeHtml(str) {
  return String(str ?? "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function applyTheme(themeId) {
  const valid = ["ocean_cyber", "midnight_purple", "emerald_matrix", "crimson_stealth", "arctic_slate"];
  const chosen = valid.includes(themeId) ? themeId : "ocean_cyber";
  document.documentElement.setAttribute("data-theme", chosen);
  document.querySelectorAll("#theme-picker-grid .theme-card").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.themeId === chosen);
  });
}

function getActiveServerContext() {
  const t = state.telemetry;
  const isConn = t?.phase === "connected";
  const prof = state.profiles.find((p) => p.id === (t?.profile_id || state.settings?.selected_profile_id));
  if (isConn && prof) {
    return `Server: ${prof.name} (${prof.server}:${prof.port})`;
  }
  if (prof) {
    return `Selected: ${prof.name} (${prof.server}:${prof.port}) • Disconnected`;
  }
  return "Direct ISP (No VPN Connected)";
}

// Navigation
function switchView(viewName) {
  document.querySelectorAll(".nav-item").forEach((btn) => {
    const active = btn.dataset.view === viewName;
    btn.classList.toggle("active", active);
    if (active) btn.setAttribute("aria-current", "page");
    else btn.removeAttribute("aria-current");
  });
  document.querySelectorAll(".view").forEach((sec) => {
    const active = sec.id === `view-${viewName}`;
    sec.hidden = !active;
    sec.classList.toggle("active", active);
  });
  if (viewName === "monitor") {
    refreshMonitor();
  } else if (viewName === "speedtest" && $("st-stage-label")?.textContent === "READY") {
    $("st-exit-info").textContent = getActiveServerContext();
  }
}

// Telemetry Rendering + Chart
function pushChartSample(dlBps, ulBps) {
  const now = Date.now();
  if (now - state.lastChartPushMs < 850) return;
  state.lastChartPushMs = now;

  const dlMbps = formatMbps(dlBps);
  const ulMbps = formatMbps(ulBps);
  state.chartDl.push(dlMbps);
  state.chartUl.push(ulMbps);
  if (state.chartDl.length > 60) state.chartDl.shift();
  if (state.chartUl.length > 60) state.chartUl.shift();

  if (dlMbps > state.peakDlMbps) state.peakDlMbps = dlMbps;
  if (ulMbps > state.peakUlMbps) state.peakUlMbps = ulMbps;

  $("chart-peak-label").textContent = `Peak: ${state.peakDlMbps.toFixed(2)} Mbps ↓ / ${state.peakUlMbps.toFixed(2)} Mbps ↑`;
  renderChart();
}

function buildChartPath(values, maxVal, width, height) {
  const n = values.length;
  const stepX = width / (n - 1);
  const pts = values.map((v, i) => {
    const x = i * stepX;
    const norm = Math.min(1, v / maxVal);
    const y = height - 4 - norm * (height - 20);
    return [x, y];
  });
  const line = pts.map((p, i) => `${i === 0 ? "M" : "L"}${p[0].toFixed(1)},${p[1].toFixed(1)}`).join(" ");
  const area = `${line} L${width},${height} L0,${height} Z`;
  return { line, area };
}

function renderChart() {
  const hasTraffic = state.chartDl.some((v) => v > 0) || state.chartUl.some((v) => v > 0);
  if (!hasTraffic) {
    $("line-dl").setAttribute("d", "");
    $("area-dl").setAttribute("d", "");
    $("line-ul").setAttribute("d", "");
    $("area-ul").setAttribute("d", "");
    return;
  }
  const maxVal = Math.max(0.5, ...state.chartDl, ...state.chartUl) * 1.15;
  const dl = buildChartPath(state.chartDl, maxVal, 800, 180);
  const ul = buildChartPath(state.chartUl, maxVal, 800, 180);
  $("line-dl").setAttribute("d", dl.line);
  $("area-dl").setAttribute("d", dl.area);
  $("line-ul").setAttribute("d", ul.line);
  $("area-ul").setAttribute("d", ul.area);
}

function renderTelemetry() {
  const t = state.telemetry;
  if (!t) return;

  const isTun = t.routing_mode === "tun";
  $("admin-banner").hidden = !(isTun && !t.is_admin);

  const warnBanner = $("tunnel-warning-banner");
  if (warnBanner) {
    warnBanner.hidden = !t.tunnel_warning;
    if (t.tunnel_warning) $("tunnel-warning-text").textContent = t.tunnel_warning;
  }

  const adminPill = $("btn-admin-pill");
  if (t.is_admin) {
    adminPill.className = "status-chip chip-ok";
    $("admin-pill-text").textContent = "Shield Ready";
  } else {
    adminPill.className = "status-chip chip-warn";
    $("admin-pill-text").textContent = "Standard Mode";
  }
  const minToTray = state.settings?.minimize_to_tray !== false;
  if ($("bg-guard-text")) {
    $("bg-guard-text").textContent = minToTray ? "Background: Tray Guard" : "Background: Window Only";
  }
  if ($("sidebar-bg")) {
    $("sidebar-bg").textContent = minToTray ? "Tray ON" : "Standard";
  }

  const btnPower = $("btn-power");
  const powerLabel = $("power-label");
  const badge = $("conn-badge");
  const badgeText = $("conn-badge-text");

  btnPower.className = `power-btn state-${t.phase}`;
  if (t.phase === "connected") {
    powerLabel.textContent = "PROTECTED";
    badge.className = "conn-badge badge-on";
    badgeText.textContent = "Connected & Encrypted";
    btnPower.setAttribute("aria-label", "Disconnect VPN");
  } else if (t.phase === "connecting") {
    powerLabel.textContent = "STARTING";
    badge.className = "conn-badge badge-busy";
    badgeText.textContent = "Connecting...";
  } else if (t.phase === "reconnecting") {
    powerLabel.textContent = "GUARDING";
    badge.className = "conn-badge badge-busy";
    badgeText.textContent = "Reconnecting (Kill Switch Active)";
  } else if (t.phase === "disconnecting") {
    powerLabel.textContent = "STOPPING";
    badge.className = "conn-badge badge-off";
    badgeText.textContent = "Disconnecting...";
  } else {
    powerLabel.textContent = "CONNECT";
    badge.className = "conn-badge badge-off";
    badgeText.textContent = "Disconnected";
    btnPower.setAttribute("aria-label", "Connect VPN");
  }

  $("mode-badge").textContent = isTun ? "Full-System Shield" : "System Proxy";
  $("sidebar-mode").textContent = isTun ? "Full System" : "Proxy";
  $("sidebar-ks").textContent = t.kill_switch_active ? "Locked" : "Always On";

  const targetProfileId =
    t.phase === "disconnected"
      ? state.settings?.selected_profile_id || t.profile_id
      : t.profile_id || state.settings?.selected_profile_id;
  const activeProf = state.profiles.find((p) => p.id === targetProfileId) || null;
  if (activeProf) {
    $("hero-profile-name").textContent = activeProf.name;
    $("hero-subtitle").textContent = `${activeProf.protocol.toUpperCase()} • ${activeProf.server}:${activeProf.port}${activeProf.sni ? ` • SNI: ${activeProf.sni}` : ""}`;
  } else {
    $("hero-profile-name").textContent = "No Config Selected";
    $("hero-subtitle").textContent = "Import a VLESS, VMess, Trojan, Shadowsocks, Hysteria2, TUIC or WireGuard config.";
  }

  $("meta-uptime").textContent = formatDuration(t.connected_since_epoch);
  $("meta-exit-ip").textContent = t.exit_ip || "--.--.--.--";
  const heroPing = getPingVisual(
    t.ping_ms,
    t.phase === "connecting" || t.phase === "reconnecting" || (t.phase === "connected" && t.ping_ms == null)
  );
  const metaPingEl = $("meta-ping");
  if (metaPingEl) {
    metaPingEl.textContent = heroPing.text;
    metaPingEl.className = heroPing.cls;
  }
  $("meta-drops").textContent = String(t.reconnect_count || 0);

  if (t.phase === "connected" && t.profile_id && t.ping_ms != null) {
    const pill = document.querySelector(`[data-ping-pill="${t.profile_id}"]`);
    if (pill) {
      pill.textContent = heroPing.text;
      pill.className = `ping-pill ${heroPing.cls}`;
    }
  }

  const dlMbps = formatMbps(t.down_bps || 0);
  const ulMbps = formatMbps(t.up_bps || 0);
  $("dl-speed-main").textContent = dlMbps.toFixed(2);
  $("ul-speed-main").textContent = ulMbps.toFixed(2);
  $("dl-rate-bytes").textContent = formatBytesPerSec(t.down_bps || 0);
  $("ul-rate-bytes").textContent = formatBytesPerSec(t.up_bps || 0);
  $("dl-total").textContent = formatTotalBytes(t.total_down_bytes || 0);
  $("ul-total").textContent = formatTotalBytes(t.total_up_bytes || 0);
  $("active-conns-count").textContent = String(t.active_connections || 0);
  $("tun-state-text").textContent = t.tun_interface_up ? "Active" : "Standby";
  $("dns-state-text").textContent = state.settings?.dns_leak_shield ? "Protected" : "Off";

  if (t.phase === "connected") {
    pushChartSample(t.down_bps || 0, t.up_bps || 0);
  }

  if (t.phase !== state.lastRenderedPhase || (t.profile_id || null) !== state.lastRenderedProfileId) {
    renderProfiles();
  }
}

function renderProfiles() {
  $("nav-profile-count").textContent = String(state.profiles.length);

  // Quick selector on Dashboard
  const sel = $("quick-profile-select");
  const curId = state.settings?.selected_profile_id || "";
  sel.innerHTML = "";
  if (state.profiles.length === 0) {
    const opt = document.createElement("option");
    opt.value = "";
    opt.textContent = "No configs imported yet";
    sel.appendChild(opt);
  } else {
    state.profiles.forEach((p) => {
      const opt = document.createElement("option");
      opt.value = p.id;
      const isLiveOpt = state.telemetry?.phase === "connected" && state.telemetry?.profile_id === p.id;
      const optMs = isLiveOpt && state.telemetry?.ping_ms != null ? state.telemetry.ping_ms : p.latency_ms;
      const lat = optMs != null ? ` (${optMs} ms)` : "";
      opt.textContent = `[${p.protocol.toUpperCase()}] ${p.name}${lat}`;
      if (p.id === curId) opt.selected = true;
      sel.appendChild(opt);
    });
  }

  // Profiles list
  const q = state.searchTerm.trim().toLowerCase();
  let items = state.profiles.filter((p) => {
    if (!q) return true;
    return (
      p.name.toLowerCase().includes(q) ||
      p.server.toLowerCase().includes(q) ||
      p.protocol.toLowerCase().includes(q) ||
      (p.sni || "").toLowerCase().includes(q)
    );
  });

  if (state.sortFastest) {
    items = [...items].sort((a, b) => (a.latency_ms ?? 99999) - (b.latency_ms ?? 99999));
  }

  const container = $("profiles-list");
  if (items.length === 0) {
    container.innerHTML = `<div class="card empty-cell">No server configs match. Click <strong>+ Add Config</strong> or <strong>Paste Clipboard</strong> to add your config.</div>`;
    return;
  }

  const phaseNow = state.telemetry?.phase || "disconnected";
  state.lastRenderedPhase = phaseNow;
  state.lastRenderedProfileId = state.telemetry?.profile_id || null;
  const connectedId = phaseNow === "connected" ? state.telemetry.profile_id : null;
  const connectingId = (phaseNow === "connecting" || phaseNow === "reconnecting") ? state.telemetry.profile_id : null;
  container.innerHTML = items
    .map((p) => {
      const isSelected = p.id === curId;
      const isActive = p.id === connectedId;
      const isBusy = p.id === connectingId;
      const udpOk = p.protocol !== "ssh";
      const liveLatency = isActive && state.telemetry?.ping_ms != null ? state.telemetry.ping_ms : p.latency_ms;
      const { cls: pingClass, text: pingTxt } = getPingVisual(
        liveLatency,
        state.pingingIds.has(p.id) || (isBusy && liveLatency == null)
      );
      const badgeHtml = isActive
        ? `<span class="sel-tag sel-active">Active</span>`
        : isBusy
        ? `<span class="sel-tag">Connecting...</span>`
        : isSelected
        ? `<span class="sel-tag">Selected</span>`
        : "";
      const btnLabel = isActive ? "Disconnect" : isBusy ? "Starting..." : "Connect";
      const btnClass = isActive ? "btn-secondary btn-sm" : "btn-primary btn-sm";
      return `
      <article class="profile-card ${isSelected ? "is-selected" : ""} ${isActive ? "is-active" : ""}" data-card-id="${p.id}">
        <div class="profile-info">
          <div class="profile-top">
            <span class="proto-tag">${escapeHtml(p.protocol.toUpperCase())}</span>
            <span class="${udpOk ? "udp-tag" : "tcp-tag"}">${udpOk ? "TCP + UDP" : "TCP Only"}</span>
            <span class="profile-name">${escapeHtml(p.name)}</span>
            ${badgeHtml}
          </div>
          <div class="profile-sub">${escapeHtml(p.server)}:${p.port} ${p.transport ? `• ${escapeHtml(p.transport)}` : ""} ${p.sni ? `• SNI: ${escapeHtml(p.sni)}` : ""} • ${escapeHtml(p.source_group)}</div>
        </div>
        <div class="profile-actions">
          <span class="ping-pill ${pingClass}" data-ping-pill="${p.id}">${pingTxt}</span>
          <button type="button" class="${btnClass}" data-act="connect" data-id="${p.id}" ${isBusy ? "disabled" : ""}>${btnLabel}</button>
          <button type="button" class="btn-secondary btn-sm" data-act="edit" data-id="${p.id}">Tune</button>
          <button type="button" class="btn-danger btn-sm" data-act="delete" data-id="${p.id}">Del</button>
        </div>
      </article>`;
    })
    .join("");
}

function renderSettings() {
  const s = state.settings;
  if (!s) return;
  applyTheme(s.ui_theme || "ocean_cyber");
  $("set-routing-mode").value = s.routing_mode;
  $("set-tun-stack").value = s.tun_stack;
  $("set-mtu").value = String(s.mtu);
  $("set-strict-route").checked = s.strict_route;
  $("set-fullcone-nat").checked = s.endpoint_independent_nat;
  $("set-block-ipv6").checked = s.block_ipv6;
  $("set-kill-switch").checked = s.kill_switch;
  $("set-auto-reconnect").checked = s.auto_reconnect;
  $("set-dns-shield").checked = s.dns_leak_shield;
  $("set-dns-preset").value = s.dns_preset;
  $("set-custom-dns").value = s.custom_dns || "";
  $("custom-dns-wrap").hidden = s.dns_preset !== "custom";
  $("set-optimize-quic").checked = s.optimize_web_quic !== false;
  $("set-auto-sni-insecure").checked = s.auto_sni_insecure !== false;
  $("set-tls-fragment").checked = !!s.tls_fragment;
  $("set-mux").checked = s.enable_mux;
  $("set-min-tray").checked = s.minimize_to_tray;
  $("set-trim-ram").checked = s.trim_ram_on_minimize;
  $("set-priority-domains").value = (s.priority_vpn_domains || []).join("\n");
  $("set-bypass-domains").value = (s.direct_bypass_domains || []).join("\n");

  if (state.diagnostics) {
    if ($("brand-version-badge") && state.diagnostics.app_version) {
      $("brand-version-badge").textContent = `v${state.diagnostics.app_version}`;
    }
    if ($("update-status-box") && state.diagnostics.app_version && $("update-status-box").textContent.includes("Ready to check GitHub Releases")) {
      $("update-status-box").textContent = `App v${state.diagnostics.app_version} • Ready to check GitHub Releases.`;
    }
    $("diag-root").textContent = state.diagnostics.portable_root;
    $("diag-data").textContent = state.diagnostics.data_dir;
    $("diag-core").textContent = state.diagnostics.core_version;
    $("sidebar-core").textContent = state.diagnostics.core_exists ? "Ready" : "Missing";
  }
}

function renderSpeedtestHistory() {
  const body = $("st-history-body");
  if (!state.speedtests || state.speedtests.length === 0) {
    body.innerHTML = `<tr><td colspan="7" class="empty-cell">No speed tests recorded yet.</td></tr>`;
    return;
  }
  body.innerHTML = state.speedtests
    .map((r) => {
      const dt = new Date(r.timestamp);
      const timeStr = isNaN(dt.getTime()) ? r.timestamp : dt.toLocaleTimeString();
      return `
      <tr>
        <td>${escapeHtml(timeStr)}</td>
        <td>${escapeHtml(r.profile_name)}</td>
        <td>${r.ping_ms.toFixed(1)} ms</td>
        <td>${r.jitter_ms.toFixed(1)} ms</td>
        <td class="dl-color"><strong>${r.download_mbps.toFixed(2)} Mbps</strong></td>
        <td class="ul-color"><strong>${r.upload_mbps.toFixed(2)} Mbps</strong></td>
        <td>${escapeHtml(r.exit_ip)} (${escapeHtml(r.country)})</td>
      </tr>`;
    })
    .join("");
}

async function refreshMonitor() {
  try {
    const [conns, logs] = await Promise.all([
      invoke("get_active_connections"),
      invoke("get_logs"),
    ]);
    $("conn-table-count").textContent = String(conns.length);
    const body = $("active-conns-body");
    if (conns.length === 0) {
      body.innerHTML = `<tr><td colspan="5" class="empty-cell">No active flows captured yet.</td></tr>`;
    } else {
      body.innerHTML = conns
        .map(
          (c) => `
        <tr>
          <td>${escapeHtml(c.process)}</td>
          <td>${escapeHtml(c.network)}</td>
          <td>${escapeHtml(c.destination)}</td>
          <td class="dl-color">${formatTotalBytes(c.download_bytes)}</td>
          <td class="ul-color">${formatTotalBytes(c.upload_bytes)}</td>
        </tr>`
        )
        .join("");
    }
    $("app-log-pre").textContent = (logs.app_logs || []).join("\n") || "No events yet.";
    $("core-log-pre").textContent = logs.core_log_tail || "Core log is empty.";
  } catch (_) {}
}

let connectTransitionBusy = false;
async function handleConnectToggle(explicitProfileId = null) {
  if (connectTransitionBusy) return;
  const phase = state.telemetry?.phase || "disconnected";
  const activeId = state.telemetry?.profile_id || null;
  if ((!explicitProfileId || (explicitProfileId === activeId && phase === "connected")) &&
      (phase === "connected" || phase === "connecting" || phase === "reconnecting")) {
    connectTransitionBusy = true;
    if (state.telemetry) {
      state.telemetry.phase = "disconnecting";
      state.telemetry.up_bps = 0;
      state.telemetry.down_bps = 0;
    }
    renderTelemetry();
    renderProfiles();
    try {
      state.telemetry = await invoke("disconnect_vpn");
      renderTelemetry();
      renderProfiles();
      showToast("Disconnected safely");
    } catch (e) {
      showToast(String(e), "err");
    } finally {
      connectTransitionBusy = false;
      renderProfiles();
    }
    return;
  }

  const pid = explicitProfileId || $("quick-profile-select").value || state.settings?.selected_profile_id;
  if (!pid) {
    showToast("Please import and select a config first", "err");
    switchView("profiles");
    return;
  }

  // Instant optimistic feedback so card & button highlight without lag while core starts
  connectTransitionBusy = true;
  if (state.settings) state.settings.selected_profile_id = pid;
  if (state.telemetry) {
    state.telemetry.phase = "connecting";
    state.telemetry.profile_id = pid;
  }
  renderProfiles();
  renderTelemetry();

  try {
    state.chartDl = Array(60).fill(0);
    state.chartUl = Array(60).fill(0);
    state.peakDlMbps = 0;
    state.peakUlMbps = 0;
    state.telemetry = await invoke("connect_vpn", { profileId: pid });
    renderTelemetry();
    renderProfiles();
    showToast("Tunnel connected");
  } catch (err) {
    const msg = String(err);
    renderTelemetry();
    renderProfiles();
    if (msg.includes("ADMIN_REQUIRED_FOR_TUN")) {
      showToast("Requesting system protection permission...", "ok");
      try {
        await invoke("relaunch_as_admin", { connectProfileId: pid });
      } catch (e2) {
        showToast(String(e2), "err");
      }
    } else {
      showToast(msg, "err");
    }
  } finally {
    connectTransitionBusy = false;
    renderProfiles();
  }
}

async function persistSettingsFromObject(nextSettings, toastText = "Settings saved") {
  try {
    state.settings = await invoke("save_settings", { settings: nextSettings });
    renderSettings();
    renderTelemetry();
    if (toastText) showToast(toastText);
  } catch (e) {
    showToast(String(e), "err");
  }
}

function openEditDialog(profileId) {
  const p = state.profiles.find((x) => x.id === profileId);
  if (!p) return;
  $("edit-id").value = p.id;
  $("edit-name").value = p.name;
  $("edit-server").value = p.server;
  $("edit-port").value = String(p.port);
  $("edit-sni").value = p.sni || "";
  $("edit-host").value = p.host_header || "";
  $("edit-transport").value = p.transport || "tcp";
  $("edit-path").value = p.path || "";
  $("edit-fp").value = p.utls_fingerprint || "chrome";
  $("edit-insecure").checked = !!p.allow_insecure;
  $("dlg-edit").showModal();
}

function setupModalCloseHandlers() {
  document.querySelectorAll("[data-close-dialog]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const dlg = $(btn.dataset.closeDialog);
      if (dlg && dlg.open) dlg.close("cancel");
    });
  });

  // Fallback for browsers missing closedby="any"
  if (!("closedBy" in HTMLDialogElement.prototype)) {
    const outside = (e, d) => {
      const r = d.getBoundingClientRect();
      return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
    };
    document.querySelectorAll('dialog[closedby="any"]').forEach((d) => {
      let downOut = false;
      d.addEventListener("pointerdown", (e) => { downOut = outside(e, d); });
      d.addEventListener("pointerup", (e) => {
        if (downOut && outside(e, d)) d.close("cancel");
      });
    });
  }

  $("dlg-confirm-delete").addEventListener("close", async () => {
    const dlg = $("dlg-confirm-delete");
    const rv = dlg.returnValue;
    dlg.returnValue = "";
    if (rv === "delete" && state.deleteTargetId) {
      try {
        state.profiles = await invoke("delete_profile", { profileId: state.deleteTargetId });
        state.deleteTargetId = null;
        renderProfiles();
        renderTelemetry();
        showToast("Config removed");
      } catch (e) {
        showToast(String(e), "err");
      }
    }
  });
}

function mergePingResults(results) {
  const map = new Map((results || []).map((r) => [r.id, r]));
  state.profiles = state.profiles.map((p) => {
    state.pingingIds.delete(p.id);
    const hit = map.get(p.id);
    return hit ? { ...p, latency_ms: hit.latency_ms, last_tested_at: hit.tested_at } : p;
  });
  renderProfiles();
  renderTelemetry();
}

function applyImportedProfilesState(profiles) {
  const prevIds = new Set(state.profiles.map((p) => p.id));
  state.profiles = profiles;
  if (state.settings && !state.settings.selected_profile_id && profiles[0]) {
    state.settings.selected_profile_id = profiles[0].id;
  }
  profiles.forEach((p) => {
    if (!prevIds.has(p.id) || p.latency_ms == null) {
      state.pingingIds.add(p.id);
    }
  });
  renderProfiles();
  renderTelemetry();
}

async function init() {
  setupModalCloseHandlers();

// Navigation buttons
  document.querySelectorAll(".nav-item").forEach((btn) => {
    btn.addEventListener("click", () => switchView(btn.dataset.view));
  });

  // Titlebar controls
  $("btn-tray").addEventListener("click", async () => {
    await invoke("hide_to_tray");
  });
  $("btn-minimize").addEventListener("click", () => appWindow.minimize());
  const applyMaxIcon = (isMax) => {
    if ($("icon-max")) $("icon-max").hidden = !!isMax;
    if ($("icon-restore")) $("icon-restore").hidden = !isMax;
  };
  const syncMaximizeIcon = async () => {
    const isMax = await appWindow.isMaximized().catch(() => false);
    applyMaxIcon(isMax);
  };
  $("btn-maximize")?.addEventListener("click", async () => {
    try {
      const nextMax = await invoke("toggle_maximize_window");
      applyMaxIcon(nextMax);
    } catch (_) {
      await appWindow.toggleMaximize().catch(() => {});
      await syncMaximizeIcon();
    }
  });
  appWindow.onResized(syncMaximizeIcon);
  syncMaximizeIcon();
  $("btn-close").addEventListener("click", () => appWindow.close());
  $("btn-sidebar-quit").addEventListener("click", () => {
    const qBtn = $("btn-sidebar-quit");
    qBtn.disabled = true;
    qBtn.textContent = "Closing...";
    invoke("quit_app").catch(() => {
      qBtn.disabled = false;
      qBtn.textContent = "Quit & Disconnect";
    });
  });

  $("btn-admin-pill").addEventListener("click", async () => {
    if (!state.telemetry?.is_admin) {
      try {
        await invoke("relaunch_as_admin", { connectProfileId: null });
      } catch (e) {
        showToast(String(e), "err");
      }
    }
  });
  $("btn-banner-elevate").addEventListener("click", async () => {
    try {
      await invoke("relaunch_as_admin", { connectProfileId: null });
    } catch (e) {
      showToast(String(e), "err");
    }
  });
  $("btn-warning-logs")?.addEventListener("click", () => switchView("monitor"));

  // Dashboard Actions
  $("btn-power").addEventListener("click", () => handleConnectToggle());
  $("btn-quick-add").addEventListener("click", () => {
    $("imp-text").value = "";
    $("dlg-import").showModal();
  });
  $("quick-profile-select").addEventListener("change", async (e) => {
    const pid = e.target.value;
    if (!pid) return;
    try {
      state.settings = await invoke("select_profile", { profileId: pid });
      renderProfiles();
      renderTelemetry();
    } catch (err) {
      showToast(String(err), "err");
    }
  });

  // Profiles Actions
  $("btn-open-import").addEventListener("click", () => {
    $("imp-text").value = "";
    $("dlg-import").showModal();
  });
  $("btn-open-sub").addEventListener("click", () => {
    $("sub-url").value = "";
    $("dlg-sub").showModal();
  });
  $("btn-paste-clipboard").addEventListener("click", async () => {
    try {
      const txt = await invoke("read_clipboard_cmd");
      if (!txt || !txt.trim()) {
        showToast("Clipboard is empty", "err");
        return;
      }
      const updated = await invoke("import_configs", { rawText: txt, groupName: "Clipboard" });
      applyImportedProfilesState(updated);
      showToast("Imported from clipboard - measuring ping...");
    } catch (e) {
      showToast(`Clipboard import failed: ${e}`, "err");
    }
  });
  $("btn-load-file")?.addEventListener("click", () => {
    $("file-import-input")?.click();
  });
  $("file-import-input").addEventListener("change", async (e) => {
    const file = e.target.files?.[0];
    if (!file) return;
    try {
      const txt = await file.text();
      const updated = await invoke("import_configs", { rawText: txt, groupName: file.name });
      applyImportedProfilesState(updated);
      showToast(`Imported from ${file.name} - measuring ping...`);
    } catch (err) {
      showToast(String(err), "err");
    } finally {
      e.target.value = "";
    }
  });

  $("form-import").addEventListener("submit", async (e) => {
    e.preventDefault();
    const raw = $("imp-text").value;
    const grp = $("imp-group").value;
    try {
      const updated = await invoke("import_configs", { rawText: raw, groupName: grp });
      $("dlg-import").close();
      applyImportedProfilesState(updated);
      showToast("Configs imported - measuring ping...");
    } catch (err) {
      showToast(String(err), "err");
    }
  });

  $("form-sub").addEventListener("submit", async (e) => {
    e.preventDefault();
    const url = $("sub-url").value;
    const grp = $("sub-group").value;
    try {
      const updated = await invoke("import_subscription_url", { url, groupName: grp });
      $("dlg-sub").close();
      applyImportedProfilesState(updated);
      showToast("Subscription imported - measuring ping...");
    } catch (err) {
      showToast(String(err), "err");
    }
  });

  $("form-edit").addEventListener("submit", async (e) => {
    e.preventDefault();
    const id = $("edit-id").value;
    const orig = state.profiles.find((p) => p.id === id);
    if (!orig) return;
    const updated = {
      ...orig,
      name: $("edit-name").value.trim(),
      server: $("edit-server").value.trim(),
      port: Number($("edit-port").value) || orig.port,
      sni: $("edit-sni").value.trim() || null,
      host_header: $("edit-host").value.trim() || null,
      transport: $("edit-transport").value,
      path: $("edit-path").value.trim() || null,
      utls_fingerprint: $("edit-fp").value,
      allow_insecure: $("edit-insecure").checked,
    };
    try {
      state.profiles = await invoke("update_profile", { profile: updated });
      $("dlg-edit").close();
      renderProfiles();
      renderTelemetry();
      showToast("Config updated");
    } catch (err) {
      showToast(String(err), "err");
    }
  });

  $("profile-search").addEventListener("input", (e) => {
    state.searchTerm = e.target.value;
    renderProfiles();
  });

  $("btn-sort-fastest").addEventListener("click", () => {
    state.sortFastest = !state.sortFastest;
    $("btn-sort-fastest").textContent = state.sortFastest ? "Default Order" : "Sort Fastest";
    renderProfiles();
  });

  $("btn-ping-all").addEventListener("click", async () => {
    const btn = $("btn-ping-all");
    btn.disabled = true;
    btn.textContent = "Pinging...";
    state.profiles.forEach((p) => state.pingingIds.add(p.id));
    renderProfiles();
    try {
      const results = await invoke("ping_all_profiles");
      mergePingResults(results);
      showToast(`Pinged ${results.length} node(s)`);
    } catch (err) {
      state.pingingIds.clear();
      renderProfiles();
      showToast(String(err), "err");
    } finally {
      btn.disabled = false;
      btn.textContent = "Ping All Nodes";
    }
  });

  $("profiles-list").addEventListener("click", (e) => {
    const btn = e.target.closest("button[data-act]");
    if (!btn) {
      const card = e.target.closest(".profile-card[data-card-id]");
      if (card) {
        const cardId = card.dataset.cardId;
        if (cardId && state.settings && state.settings.selected_profile_id !== cardId) {
          state.settings.selected_profile_id = cardId;
          renderProfiles();
          renderTelemetry();
          invoke("select_profile", { profileId: cardId }).catch(() => {});
        }
      }
      return;
    }
    const act = btn.dataset.act;
    const id = btn.dataset.id;
    if (act === "connect") {
      handleConnectToggle(id);
    } else if (act === "edit") {
      openEditDialog(id);
    } else if (act === "delete") {
      const p = state.profiles.find((x) => x.id === id);
      state.deleteTargetId = id;
      $("dlg-del-msg").textContent = `Delete "${p ? p.name : "this config"}"?`;
      $("dlg-confirm-delete").showModal();
    }
  });

  // Speed Test (Ookla-style non-linear gauge + live wave)
  const OOKLA_STOPS = [0, 5, 10, 25, 50, 100, 250, 500, 1000];
  let gaugeTotalLen = 490;
  let stWaveSamples = [];

  function ooklaRatio(mbps) {
    if (mbps <= 0) return 0;
    if (mbps >= 1000) return 1;
    for (let i = 0; i < OOKLA_STOPS.length - 1; i++) {
      const a = OOKLA_STOPS[i];
      const b = OOKLA_STOPS[i + 1];
      if (mbps <= b) {
        const seg = (mbps - a) / (b - a);
        return (i + seg) / (OOKLA_STOPS.length - 1);
      }
    }
    return 1;
  }

  function initOoklaDial() {
    const fill = $("gauge-fill");
    if (fill && typeof fill.getTotalLength === "function") {
      gaugeTotalLen = fill.getTotalLength() || 490;
      fill.style.strokeDasharray = String(gaugeTotalLen);
      fill.style.strokeDashoffset = String(gaugeTotalLen);
    }
    const ticksG = $("ookla-ticks");
    if (ticksG) {
      ticksG.innerHTML = "";
      const cx = 150, cy = 135;
      OOKLA_STOPS.forEach((val, idx) => {
        const frac = idx / (OOKLA_STOPS.length - 1);
        const deg = -225 + frac * 270; // -225 (bottom-left) to +45 (bottom-right)
        const rad = (deg * Math.PI) / 180;
        const x1 = cx + Math.cos(rad) * 86;
        const y1 = cy + Math.sin(rad) * 86;
        const x2 = cx + Math.cos(rad) * 93;
        const y2 = cy + Math.sin(rad) * 93;
        const tx = cx + Math.cos(rad) * 74;
        const ty = cy + Math.sin(rad) * 74;
        const line = document.createElementNS("http://www.w3.org/2000/svg", "line");
        line.setAttribute("x1", x1.toFixed(1));
        line.setAttribute("y1", y1.toFixed(1));
        line.setAttribute("x2", x2.toFixed(1));
        line.setAttribute("y2", y2.toFixed(1));
        ticksG.appendChild(line);
        const txt = document.createElementNS("http://www.w3.org/2000/svg", "text");
        txt.setAttribute("x", tx.toFixed(1));
        txt.setAttribute("y", ty.toFixed(1));
        txt.textContent = String(val);
        ticksG.appendChild(txt);
      });
    }
  }

  function updateOoklaDial(mbps, stage) {
    const r = ooklaRatio(mbps);
    const fill = $("gauge-fill");
    const needle = $("ookla-needle");
    const wave = $("st-wave-path");
    if (fill) {
      fill.setAttribute("stroke", stage === "upload" ? "url(#st-arc-ul)" : "url(#st-arc-dl)");
      fill.style.strokeDashoffset = String(gaugeTotalLen * (1 - r));
    }
    if (needle) {
      const angle = -135 + r * 270;
      needle.setAttribute("transform", `rotate(${angle.toFixed(1)} 150 135)`);
    }
    if (stage === "download" || stage === "upload") {
      stWaveSamples.push(mbps);
      if (stWaveSamples.length > 50) stWaveSamples.shift();
      if (wave && stWaveSamples.length > 1) {
        const maxV = Math.max(5, ...stWaveSamples) * 1.15;
        const pts = stWaveSamples.map((v, i) => {
          const x = (i / (stWaveSamples.length - 1)) * 260;
          const y = 34 - Math.min(1, v / maxV) * 28;
          return `${i === 0 ? "M" : "L"}${x.toFixed(1)},${y.toFixed(1)}`;
        });
        wave.setAttribute("d", pts.join(" "));
        wave.setAttribute("stroke", stage === "upload" ? "#34d399" : "#22d3ee");
      }
    }
  }

  initOoklaDial();

  let speedTestRunning = false;
  function resetSpeedTestMeter(statusLabel = "READY") {
    stWaveSamples = [];
    if ($("st-wave-path")) $("st-wave-path").setAttribute("d", "");
    $("st-progress-fill").style.width = "0%";
    $("st-stage-label").textContent = statusLabel;
    $("st-live-mbps").textContent = "0.00";
    updateOoklaDial(0, "download");
    $("st-ping").textContent = "-- ms";
    $("st-jitter").textContent = "-- ms";
    $("st-download").textContent = "-- Mbps";
    $("st-upload").textContent = "-- Mbps";
    $("st-exit-info").textContent = getActiveServerContext();
  }

  $("btn-reset-speedtest")?.addEventListener("click", async () => {
    if (speedTestRunning) {
      await invoke("cancel_speed_test_cmd").catch(() => {});
    }
    resetSpeedTestMeter("READY");
  });

  $("btn-run-speedtest").addEventListener("click", async () => {
    const btn = $("btn-run-speedtest");
    if (speedTestRunning) {
      btn.disabled = true;
      btn.textContent = "Stopping...";
      await invoke("cancel_speed_test_cmd").catch(() => {});
      return;
    }

    speedTestRunning = true;
    btn.className = "btn-primary btn-stop-test";
    btn.textContent = "■ Stop Test";
    resetSpeedTestMeter("PING");
    $("st-exit-info").textContent = `${getActiveServerContext()} • Measuring speed & location...`;
    try {
      state.speedtests = await invoke("run_speed_test_cmd");
      renderSpeedtestHistory();
      const latest = state.speedtests[0];
      if (latest) {
        $("st-stage-label").textContent = "COMPLETE";
        $("st-live-mbps").textContent = latest.download_mbps.toFixed(2);
        updateOoklaDial(latest.download_mbps, "download");
        $("st-ping").textContent = `${latest.ping_ms.toFixed(1)} ms`;
        $("st-jitter").textContent = `${latest.jitter_ms.toFixed(1)} ms`;
        $("st-download").textContent = `${latest.download_mbps.toFixed(2)} Mbps (${(latest.download_mbps / 8).toFixed(1)} MB/s)`;
        $("st-upload").textContent = `${latest.upload_mbps.toFixed(2)} Mbps (${(latest.upload_mbps / 8).toFixed(1)} MB/s)`;
        $("st-exit-info").textContent = `${getActiveServerContext()} • Exit: ${latest.exit_ip} • ${latest.country} • ${latest.isp}`;
      }
      showToast("Speed test complete");
    } catch (err) {
      const msg = String(err);
      if (msg.includes("SPEEDTEST_CANCELLED")) {
        resetSpeedTestMeter("STOPPED");
        showToast("Speed test stopped");
      } else {
        $("st-stage-label").textContent = "ERROR";
        showToast(msg, "err");
      }
    } finally {
      speedTestRunning = false;
      btn.disabled = false;
      btn.className = "btn-primary";
      btn.textContent = "GO • Start Test";
    }
  });

  // Monitor & Site Checker
  $("btn-check-site").addEventListener("click", async () => {
    const target = $("site-check-input").value.trim() || "online-fix.me";
    const btn = $("btn-check-site");
    const box = $("site-check-result");
    btn.disabled = true;
    btn.textContent = "Testing...";
    box.className = "site-check-result";
    box.textContent = `Checking ${target}...`;
    try {
      const res = await invoke("check_site_access_cmd", { target });
      box.className = `site-check-result ${res.ok ? "ok" : "err"}`;
      box.textContent = `${res.via_vpn ? "[Via VPN]" : "[Direct]"} ${res.detail}`;
    } catch (err) {
      box.className = "site-check-result err";
      box.textContent = String(err);
    } finally {
      btn.disabled = false;
      btn.textContent = "Test Site";
    }
  });
  $("btn-refresh-logs").addEventListener("click", refreshMonitor);
  $("btn-copy-logs").addEventListener("click", async () => {
    try {
      await invoke("write_clipboard_cmd", {
        text: `${$("app-log-pre").textContent}\n\n${$("core-log-pre").textContent}`,
      });
      showToast("Logs copied to clipboard");
    } catch (err) {
      showToast(String(err), "err");
    }
  });

  // Settings
  document.querySelectorAll("#theme-picker-grid .theme-card").forEach((card) => {
    card.addEventListener("click", () => {
      const nextTheme = card.dataset.themeId || "ocean_cyber";
      applyTheme(nextTheme);
      if (state.settings) {
        state.settings = { ...state.settings, ui_theme: nextTheme };
        persistSettingsFromObject(state.settings, "Theme applied");
      }
    });
  });
  $("set-dns-preset").addEventListener("change", (e) => {
    $("custom-dns-wrap").hidden = e.target.value !== "custom";
  });
  const saveAllSettings = () => {
    const next = {
      ...state.settings,
      routing_mode: $("set-routing-mode").value,
      tun_stack: $("set-tun-stack").value,
      mtu: Number($("set-mtu").value) || 1500,
      strict_route: $("set-strict-route").checked,
      endpoint_independent_nat: $("set-fullcone-nat").checked,
      block_ipv6: $("set-block-ipv6").checked,
      kill_switch: $("set-kill-switch").checked,
      auto_reconnect: $("set-auto-reconnect").checked,
      dns_leak_shield: $("set-dns-shield").checked,
      dns_preset: $("set-dns-preset").value,
      custom_dns: $("set-custom-dns").value.trim() || "1.1.1.1",
      optimize_web_quic: $("set-optimize-quic").checked,
      auto_sni_insecure: $("set-auto-sni-insecure").checked,
      tls_fragment: $("set-tls-fragment").checked,
      enable_mux: $("set-mux").checked,
      minimize_to_tray: $("set-min-tray").checked,
      trim_ram_on_minimize: $("set-trim-ram").checked,
      priority_vpn_domains: $("set-priority-domains").value
        .split(/[\r\n,]+/)
        .map((x) => x.trim())
        .filter(Boolean),
      direct_bypass_domains: $("set-bypass-domains").value
        .split(/[\r\n,]+/)
        .map((x) => x.trim())
        .filter(Boolean),
    };
    persistSettingsFromObject(next);
  };
  $("btn-save-settings").addEventListener("click", saveAllSettings);
  $("btn-save-rules")?.addEventListener("click", saveAllSettings);
  $("settings-form")?.addEventListener("submit", (e) => e.preventDefault());

  // App & Core Updates (Auto-checks on startup + manual Settings check)
  let lastUpdateInfo = null;
  let pendingUpdateTotalBytes = 0;

  function formatUpdateSize(bytes) {
    const n = Number(bytes || 0);
    if (n <= 0) return "0 KB";
    if (n < 1024) return `${n} B`;
    if (n < 1024 * 1024) return `${(n / 1024).toFixed(0)} KB`;
    return `${(n / (1024 * 1024)).toFixed(2)} MB`;
  }

  async function runUpdateCheck({ silent = false, showPopupIfAvailable = false } = {}) {
    const btn = $("btn-check-updates");
    const box = $("update-status-box");
    if (!silent) {
      btn.disabled = true;
      btn.textContent = "Checking...";
      box.className = "site-check-result";
      box.textContent = "Scanning GitHub Releases, local installer & sing-box releases...";
    }
    try {
      const u = await invoke("check_updates_cmd");
      lastUpdateInfo = u;
      const appBtn = $("btn-apply-app-update");
      const coreBtn = $("btn-update-core");

      let notes = [`App v${u.app_version}`, `Core v${u.core_version}`];
      let newerVer = null;
      let newerSizeBytes = 0;
      if (u.remote_app_available && u.remote_app_url) {
        newerSizeBytes = Number(u.remote_app_size_bytes || 0);
        const szTag = newerSizeBytes > 0 ? ` (${formatUpdateSize(newerSizeBytes)})` : "";
        appBtn.hidden = false;
        appBtn.textContent = `Install Update v${u.remote_app_version}${szTag}`;
        notes.push(`GitHub Release v${u.remote_app_version}${szTag} ready`);
        newerVer = u.remote_app_version;
      } else if (u.local_update_available && u.local_installer_path) {
        newerSizeBytes = Number(u.local_installer_size_bytes || 0);
        const szTag = newerSizeBytes > 0 ? ` (${formatUpdateSize(newerSizeBytes)})` : "";
        appBtn.hidden = false;
        appBtn.textContent = `Install Update v${u.local_installer_version}${szTag}`;
        notes.push(`Local setup v${u.local_installer_version}${szTag} ready`);
        newerVer = u.local_installer_version;
      } else if (u.local_installer_path) {
        const localSz = Number(u.local_installer_size_bytes || 0);
        const szTag = localSz > 0 ? ` (${formatUpdateSize(localSz)})` : "";
        appBtn.hidden = false;
        appBtn.textContent = `Reinstall / Repair v${u.local_installer_version}${szTag}`;
        notes.push(`Local setup v${u.local_installer_version}${szTag} found (up to date)`);
      } else {
        appBtn.hidden = true;
      }

      if (u.core_update_available && u.latest_core_url) {
        const coreSz = Number(u.latest_core_size_bytes || 0);
        const cSzTag = coreSz > 0 ? ` (${formatUpdateSize(coreSz)})` : "";
        coreBtn.hidden = false;
        coreBtn.textContent = `Update Core to v${u.latest_core_version}${cSzTag}`;
        notes.push(`New core v${u.latest_core_version}${cSzTag} available`);
      } else {
        coreBtn.hidden = true;
        if (u.latest_core_version) notes.push(`Core latest (v${u.latest_core_version})`);
      }

      box.className = `site-check-result ${(u.local_update_available || u.remote_app_available || u.core_update_available) ? "ok" : ""}`;
      box.textContent = notes.join(" • ");

      if (showPopupIfAvailable && newerVer) {
        const popSzTag = newerSizeBytes > 0 ? ` (${formatUpdateSize(newerSizeBytes)})` : "";
        $("dlg-upd-summary").textContent = `VortexVPN v${newerVer}${popSzTag} is available (currently v${u.app_version}). Install now and relaunch automatically?`;
        renderFormattedReleaseNotes($("dlg-upd-notes"), u.release_notes || "Includes latest speed, stability, and UI improvements.");
        showModalUpdateError(null);
        hideUpdateProgress();
        const dlg = $("dlg-update-available");
        if (dlg && !dlg.open) dlg.showModal();
      }
    } catch (err) {
      if (!silent) {
        box.className = "site-check-result err";
        box.textContent = String(err);
      }
    } finally {
      if (!silent) {
        btn.disabled = false;
        btn.textContent = "Check for Updates";
      }
    }
  }

  function isVersionAtLeast(cand, target) {
    const parse = (v) => String(v || "0.0.0").replace(/^v/i, "").split("-")[0].split(".").map((n) => parseInt(n, 10) || 0);
    const a = parse(cand);
    const b = parse(target);
    for (let i = 0; i < 3; i++) {
      if ((a[i] || 0) !== (b[i] || 0)) return (a[i] || 0) > (b[i] || 0);
    }
    return true;
  }

  function renderFormattedReleaseNotes(container, rawText) {
    if (!container) return;
    container.textContent = "";
    const lines = String(rawText || "")
      .split(/\r?\n/)
      .map((l) => l.trim())
      .filter(Boolean);
    if (!lines.length) {
      container.hidden = true;
      return;
    }
    container.hidden = false;
    lines.forEach((rawLine) => {
      const clean = rawLine.replace(/\*\*/g, "").replace(/`/g, "");
      if (clean.startsWith("#")) {
        const heading = document.createElement("div");
        heading.className = "upd-note-heading";
        heading.textContent = clean.replace(/^#+\s*/, "");
        container.appendChild(heading);
      } else if (clean.startsWith("- ") || clean.startsWith("* ")) {
        const row = document.createElement("div");
        row.className = "upd-note-item";
        const dot = document.createElement("span");
        dot.className = "upd-note-dot";
        dot.textContent = "•";
        const txt = document.createElement("span");
        txt.textContent = clean.slice(2).trim();
        row.appendChild(dot);
        row.appendChild(txt);
        container.appendChild(row);
      } else {
        const p = document.createElement("div");
        p.textContent = clean;
        container.appendChild(p);
      }
    });
  }

  function showModalUpdateError(msg) {
    const errBox = $("upd-modal-error");
    if (!errBox) return;
    if (!msg) {
      errBox.hidden = true;
      errBox.textContent = "";
    } else {
      errBox.hidden = false;
      errBox.textContent = msg;
    }
  }

  function renderUpdateProgress(p) {
    const pct = Math.max(0, Math.min(100, Number(p?.percent ?? 0)));
    const dlBytes = Number(p?.downloaded_bytes || 0);
    const totalBytes = Number(p?.total_bytes || 0) || pendingUpdateTotalBytes;
    const dlLabel = formatUpdateSize(dlBytes);
    const totLabel = totalBytes > 0 ? formatUpdateSize(totalBytes) : null;
    const speedMbps = Number(p?.speed_mbps || 0);
    const speedTxt =
      speedMbps >= 1
        ? ` • ${speedMbps.toFixed(1)} Mbps`
        : speedMbps > 0.01
        ? ` • ${(speedMbps * 1000).toFixed(0)} Kbps`
        : "";
    const stageMap = {
      connecting: "Connecting to GitHub Release...",
      downloading: "Downloading Update Package...",
      verifying: "Verifying downloaded files...",
      launching: "Launching installer & restarting..."
    };
    const label = stageMap[p?.stage] || "Downloading update...";
    const meta = totLabel
      ? `${dlLabel} / ${totLabel}${speedTxt}`
      : `${dlLabel} downloaded${speedTxt}`;

    [
      ["upd-modal-progress", "upd-dlg-label", "upd-dlg-pct", "upd-dlg-fill", "upd-dlg-meta"],
      ["upd-settings-progress", "upd-set-label", "upd-set-pct", "upd-set-fill", "upd-set-meta"]
    ].forEach(([cardId, lblId, pctId, fillId, metaId]) => {
      const card = $(cardId);
      if (card) card.hidden = false;
      if ($(lblId)) $(lblId).textContent = label;
      if ($(pctId)) $(pctId).textContent = `${pct}%`;
      if ($(fillId)) $(fillId).style.width = `${pct}%`;
      if ($(metaId)) $(metaId).textContent = meta;
    });
  }

  function hideUpdateProgress() {
    ["upd-modal-progress", "upd-settings-progress"].forEach((id) => {
      const card = $(id);
      if (card) card.hidden = true;
    });
  }

  async function triggerInstallAppUpdate() {
    if (!lastUpdateInfo) return;
    const popBtn = $("btn-popup-install-update");
    const appBtn = $("btn-apply-app-update");
    showModalUpdateError(null);
    if (popBtn) { popBtn.disabled = true; popBtn.textContent = "Preparing Update..."; }
    if (appBtn) { appBtn.disabled = true; appBtn.textContent = "Preparing Update..."; }
    try {
      // Refresh latest local/remote paths right before launching so replaced/pruned installers never fail
      try {
        lastUpdateInfo = await invoke("check_updates_cmd");
      } catch (_) {}
      if (popBtn) popBtn.textContent = "Downloading & Installing...";
      if (appBtn) appBtn.textContent = "Downloading & Installing...";

      const hasMatchingLocal =
        lastUpdateInfo.local_update_available &&
        lastUpdateInfo.local_installer_path &&
        (!lastUpdateInfo.remote_app_available ||
          isVersionAtLeast(lastUpdateInfo.local_installer_version, lastUpdateInfo.remote_app_version));

      if (hasMatchingLocal) {
        pendingUpdateTotalBytes = Number(lastUpdateInfo.local_installer_size_bytes || 0);
        renderUpdateProgress({ stage: "launching", percent: 100, downloaded_bytes: pendingUpdateTotalBytes, total_bytes: pendingUpdateTotalBytes, speed_mbps: 0 });
        showToast("Launching local installer update & relaunching...");
        try {
          await invoke("apply_local_app_update_cmd", { installerPath: lastUpdateInfo.local_installer_path });
        } catch (localErr) {
          if (String(localErr).includes("LOCAL_INSTALLER_MISSING") && lastUpdateInfo.remote_app_url) {
            pendingUpdateTotalBytes = Number(lastUpdateInfo.remote_app_size_bytes || 0);
            renderUpdateProgress({ stage: "connecting", percent: 2, downloaded_bytes: 0, total_bytes: pendingUpdateTotalBytes, speed_mbps: 0 });
            await invoke("apply_remote_app_update_cmd", { downloadUrl: lastUpdateInfo.remote_app_url });
          } else {
            throw localErr;
          }
        }
      } else if (lastUpdateInfo.remote_app_available && lastUpdateInfo.remote_app_url) {
        pendingUpdateTotalBytes = Number(lastUpdateInfo.remote_app_size_bytes || 0);
        renderUpdateProgress({ stage: "connecting", percent: 2, downloaded_bytes: 0, total_bytes: pendingUpdateTotalBytes, speed_mbps: 0 });
        await invoke("apply_remote_app_update_cmd", { downloadUrl: lastUpdateInfo.remote_app_url });
      } else if (lastUpdateInfo.local_installer_path) {
        pendingUpdateTotalBytes = Number(lastUpdateInfo.local_installer_size_bytes || 0);
        renderUpdateProgress({ stage: "launching", percent: 100, downloaded_bytes: pendingUpdateTotalBytes, total_bytes: pendingUpdateTotalBytes, speed_mbps: 0 });
        showToast("Applying installer update & relaunching...");
        await invoke("apply_local_app_update_cmd", { installerPath: lastUpdateInfo.local_installer_path });
      }
    } catch (err) {
      pendingUpdateTotalBytes = 0;
      hideUpdateProgress();
      const errMsg = String(err);
      const dlg = $("dlg-update-available");
      if (dlg && dlg.open) {
        showModalUpdateError(errMsg);
      } else {
        showToast(errMsg, "err");
      }
      if (popBtn) { popBtn.disabled = false; popBtn.textContent = "Install Update Now"; }
      if (appBtn) { appBtn.disabled = false; appBtn.textContent = "Install App Update"; }
    }
  }

  $("btn-check-updates").addEventListener("click", () => runUpdateCheck({ silent: false, showPopupIfAvailable: true }));
  $("btn-apply-app-update").addEventListener("click", triggerInstallAppUpdate);
  $("btn-popup-install-update")?.addEventListener("click", triggerInstallAppUpdate);

  // Silent background check 1.8s after startup + every 20 minutes - pops up modal automatically if newer release exists
  setTimeout(() => {
    runUpdateCheck({ silent: true, showPopupIfAvailable: true });
  }, 1800);
  setInterval(() => {
    runUpdateCheck({ silent: true, showPopupIfAvailable: true });
  }, 20 * 60 * 1000);

  $("btn-update-core").addEventListener("click", async () => {
    if (!lastUpdateInfo?.latest_core_url) return;
    const btn = $("btn-update-core");
    const origText = btn.textContent || "Update Core";
    btn.disabled = true;
    btn.textContent = "Updating Core...";
    pendingUpdateTotalBytes = Number(lastUpdateInfo.latest_core_size_bytes || 0);
    renderUpdateProgress({ stage: "connecting", percent: 2, downloaded_bytes: 0, total_bytes: pendingUpdateTotalBytes, speed_mbps: 0 });
    try {
      const msg = await invoke("update_core_engine_cmd", { downloadUrl: lastUpdateInfo.latest_core_url });
      showToast(msg);
      $("update-status-box").textContent = msg;
      btn.hidden = true;
      state.diagnostics = await invoke("get_diagnostics");
      renderSettings();
    } catch (err) {
      btn.textContent = origText;
      showToast(String(err), "err");
    } finally {
      pendingUpdateTotalBytes = 0;
      hideUpdateProgress();
      btn.disabled = false;
    }
  });

  $("btn-emergency-reset").addEventListener("click", async () => {
    try {
      state.diagnostics = await invoke("emergency_reset_network");
      renderSettings();
      showToast("Firewall Kill Switch & System Proxy cleared");
    } catch (err) {
      showToast(String(err), "err");
    }
  });

  // Backend Live Events
  await listen("vpn://telemetry", (ev) => {
    state.telemetry = ev.payload;
    renderTelemetry();
  });
  await listen("vpn://profiles-pinged", (ev) => {
    mergePingResults(Array.isArray(ev.payload) ? ev.payload : []);
  });
  await listen("vpn://error", (ev) => {
    showToast(String(ev.payload), "err");
  });
  await listen("vpn://update-progress", (ev) => {
    renderUpdateProgress(ev.payload);
  });
  let prevStage = "";
  await listen("vpn://speedtest-progress", (ev) => {
    if (!speedTestRunning) return;
    const p = ev.payload;
    if (p.stage !== prevStage) {
      stWaveSamples = [];
      prevStage = p.stage;
    }
    $("st-stage-label").textContent = String(p.stage).toUpperCase();
    $("st-progress-fill").style.width = `${p.progress_pct}%`;
    const activeMbps = p.stage === "upload" ? p.upload_mbps : p.download_mbps;
    $("st-live-mbps").textContent = activeMbps.toFixed(2);
    updateOoklaDial(activeMbps, p.stage);
    if (p.ping_ms > 0) $("st-ping").textContent = `${p.ping_ms.toFixed(1)} ms`;
    if (p.jitter_ms > 0) $("st-jitter").textContent = `${p.jitter_ms.toFixed(1)} ms`;
    if (p.download_mbps > 0) $("st-download").textContent = `${p.download_mbps.toFixed(2)} Mbps (${(p.download_mbps / 8).toFixed(1)} MB/s)`;
    if (p.upload_mbps > 0) $("st-upload").textContent = `${p.upload_mbps.toFixed(2)} Mbps (${(p.upload_mbps / 8).toFixed(1)} MB/s)`;
  });

  // Initial Load
  const boot = await invoke("get_bootstrap_state");
  state.settings = boot.settings;
  state.profiles = boot.profiles;
  state.telemetry = boot.telemetry;
  state.diagnostics = boot.diagnostics;
  state.speedtests = boot.speedtests;
  state.logs = boot.logs;
  state.coreLogTail = boot.core_log_tail;

  renderSettings();
  renderProfiles();
  renderTelemetry();
  renderSpeedtestHistory();

  // Auto-ping any unmeasured profiles right after startup so ms badges light up like NetMod
  if (state.profiles.some((p) => p.latency_ms == null)) {
    state.profiles.filter((p) => p.latency_ms == null).forEach((p) => state.pingingIds.add(p.id));
    renderProfiles();
    invoke("ping_all_profiles")
      .then((results) => mergePingResults(results))
      .catch(() => {
        state.pingingIds.clear();
        renderProfiles();
      });
  }

  // Keep uptime clock & monitor table fresh
  state.uptimeTimer = setInterval(() => {
    if (state.telemetry?.connected_since_epoch) {
      $("meta-uptime").textContent = formatDuration(state.telemetry.connected_since_epoch);
    }
    const monitorActive = !$("view-monitor").hidden;
    if (monitorActive) refreshMonitor();
  }, 1000);
}

init().catch((err) => {
  console.error("Init failed:", err);
  showToast(`Startup error: ${err}`, "err");
});
