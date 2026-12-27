package com.zyrox.vortexvpn.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.BatteryChargingFull
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.ContentCopy
import androidx.compose.material.icons.rounded.ContentPaste
import androidx.compose.material.icons.rounded.DeleteOutline
import androidx.compose.material.icons.rounded.FolderOpen
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material.icons.rounded.Language
import androidx.compose.material.icons.rounded.Link
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Speed
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.zyrox.vortexvpn.data.AppSettings
import com.zyrox.vortexvpn.data.ConnectionPhase
import com.zyrox.vortexvpn.data.DnsPreset
import com.zyrox.vortexvpn.data.VpnProfile
import com.zyrox.vortexvpn.ui.theme.VortexColors
import kotlinx.coroutines.delay
import java.util.Locale

@Composable
fun DashboardScreen(
    vm: VortexViewModel,
    onRequestConnect: (String?) -> Unit,
    onOpenImport: () -> Unit,
    onOpenConfigs: () -> Unit,
    onRequestIgnoreBattery: () -> Unit
) {
    val telemetry by vm.telemetry.collectAsState()
    val profiles by vm.profiles.collectAsState()
    val settings by vm.settings.collectAsState()
    val samples by vm.chartSamples.collectAsState()

    var nowMs by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(telemetry.connectedSinceEpochMs) {
        while (telemetry.connectedSinceEpochMs != null) {
            nowMs = System.currentTimeMillis()
            delay(1000)
        }
    }

    val selectedProf = profiles.firstOrNull {
        it.id == (telemetry.profileId ?: settings.selectedProfileId)
    } ?: profiles.firstOrNull()

    var pickerExpanded by remember { mutableStateOf(false) }
    val isActiveSession = telemetry.phase != ConnectionPhase.DISCONNECTED

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        if (!vm.isBatteryOptimizationIgnored()) {
            item {
                VortexCard(borderColor = VortexColors.Amber.copy(alpha = 0.55f)) {
                    Row(
                        modifier = Modifier.padding(12.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Icon(
                            Icons.Rounded.BatteryChargingFull,
                            contentDescription = null,
                            tint = VortexColors.Amber,
                            modifier = Modifier.size(22.dp)
                        )
                        Spacer(Modifier.width(10.dp))
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                "Keep VPN Active Over Calls & Recents",
                                color = VortexColors.TextPrimary,
                                fontSize = 13.sp,
                                fontWeight = FontWeight.SemiBold
                            )
                            Text(
                                "Allow unrestricted background battery so calls & swipe never stop VPN.",
                                color = VortexColors.TextSecondary,
                                fontSize = 11.sp
                            )
                        }
                        TextButton(onClick = onRequestIgnoreBattery) {
                            Text("Allow", color = VortexColors.Amber, fontWeight = FontWeight.Bold)
                        }
                    }
                }
            }
        }

        if (!telemetry.tunnelWarning.isNullOrBlank()) {
            item {
                VortexCard(borderColor = VortexColors.Amber.copy(alpha = 0.6f)) {
                    Text(
                        text = telemetry.tunnelWarning.orEmpty(),
                        color = VortexColors.Amber,
                        fontSize = 12.sp,
                        modifier = Modifier.padding(12.dp)
                    )
                }
            }
        }

        if (!telemetry.lastError.isNullOrBlank()) {
            item {
                VortexCard(borderColor = VortexColors.Coral.copy(alpha = 0.6f)) {
                    Text(
                        text = telemetry.lastError.orEmpty(),
                        color = VortexColors.Coral,
                        fontSize = 12.sp,
                        modifier = Modifier.padding(12.dp)
                    )
                }
            }
        }

        // Hero Connect Card
        item {
            VortexCard {
                Column(
                    modifier = Modifier.padding(16.dp),
                    horizontalAlignment = Alignment.CenterHorizontally
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        StatusBadgePill(phase = telemetry.phase)
                        Box(
                            modifier = Modifier
                                .clip(RoundedCornerShape(999.dp))
                                .background(VortexColors.BgCardAlt)
                                .padding(horizontal = 10.dp, vertical = 4.dp)
                        ) {
                            Text(
                                text = "Lock: App-Only Disconnect",
                                color = VortexColors.Cyan,
                                fontSize = 10.5.sp,
                                fontWeight = FontWeight.Medium
                            )
                        }
                    }

                    Spacer(Modifier.height(10.dp))

                    VortexPowerButton(
                        phase = telemetry.phase,
                        onClick = {
                            if (isActiveSession) {
                                vm.disconnectFromAppOnly()
                            } else {
                                onRequestConnect(selectedProf?.id)
                            }
                        }
                    )

                    Spacer(Modifier.height(10.dp))
                    Text(
                        text = selectedProf?.name ?: "No Config Selected",
                        color = VortexColors.TextPrimary,
                        fontSize = 18.sp,
                        fontWeight = FontWeight.Bold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    Text(
                        text = if (selectedProf != null) {
                            buildString {
                                append("${selectedProf.protocol.label} • ${selectedProf.server}:${selectedProf.port}")
                                if (!selectedProf.sni.isNullOrBlank()) append(" • SNI: ${selectedProf.sni}")
                            }
                        } else {
                            "Import VLESS, VMess, Trojan, Shadowsocks or WireGuard config."
                        },
                        color = VortexColors.TextSecondary,
                        fontSize = 11.5.sp,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis
                    )

                    Spacer(Modifier.height(14.dp))

                    // Config Picker + Quick Import
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Box(modifier = Modifier.weight(1f)) {
                            OutlinedButton(
                                onClick = { if (profiles.isNotEmpty()) pickerExpanded = true else onOpenConfigs() },
                                modifier = Modifier.fillMaxWidth(),
                                shape = RoundedCornerShape(12.dp),
                                border = BorderStroke(1.dp, VortexColors.Border)
                            ) {
                                Text(
                                    text = selectedProf?.let { "[${it.protocol.label}] ${it.name}" }
                                        ?: "Select Config",
                                    color = VortexColors.TextPrimary,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.weight(1f)
                                )
                                Icon(Icons.Rounded.KeyboardArrowDown, contentDescription = null, tint = VortexColors.TextSecondary)
                            }
                            DropdownMenu(
                                expanded = pickerExpanded,
                                onDismissRequest = { pickerExpanded = false },
                                modifier = Modifier.background(VortexColors.BgCardAlt)
                            ) {
                                profiles.forEach { p ->
                                    DropdownMenuItem(
                                        text = {
                                            val lat = p.latencyMs?.let { " (${it}ms)" } ?: ""
                                            Text("[${p.protocol.label}] ${p.name}$lat", color = VortexColors.TextPrimary)
                                        },
                                        onClick = {
                                            pickerExpanded = false
                                            vm.selectProfile(p.id)
                                            if (isActiveSession) onRequestConnect(p.id)
                                        }
                                    )
                                }
                            }
                        }

                        Button(
                            onClick = onOpenImport,
                            shape = RoundedCornerShape(12.dp),
                            colors = ButtonDefaults.buttonColors(containerColor = VortexColors.BgCardAlt)
                        ) {
                            Text("+ Import", color = VortexColors.Cyan, fontWeight = FontWeight.SemiBold)
                        }
                    }

                    Spacer(Modifier.height(12.dp))

                    // Meta 2x2 Grid
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        MetaTile("Session Time", formatDuration(telemetry.connectedSinceEpochMs, nowMs), Modifier.weight(1f))
                        MetaTile("Exit IP", telemetry.exitIp ?: "--.--.--.--", Modifier.weight(1f))
                    }
                    Spacer(Modifier.height(8.dp))
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        MetaTile("Ping", telemetry.pingMs?.let { "$it ms" } ?: "-- ms", Modifier.weight(1f))
                        MetaTile(
                            "Carrier / Calls",
                            "${telemetry.underlyingNetworkLabel} (${telemetry.networkTransitionsSurvived})",
                            Modifier.weight(1f)
                        )
                    }
                }
            }
        }

        // Live Speed Cards
        item {
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                SpeedStatCard(
                    title = "Download",
                    bps = telemetry.downBps,
                    totalBytes = telemetry.totalDownBytes,
                    accent = VortexColors.Cyan,
                    arrow = "↓",
                    modifier = Modifier.weight(1f)
                )
                SpeedStatCard(
                    title = "Upload",
                    bps = telemetry.upBps,
                    totalBytes = telemetry.totalUpBytes,
                    accent = VortexColors.Emerald,
                    arrow = "↑",
                    modifier = Modifier.weight(1f)
                )
            }
        }

        // Real-Time Chart
        item {
            ThroughputChartCard(samples = samples)
        }

        // Always-On Protection Summary Card (clean mobile wording)
        item {
            VortexCard {
                Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    AlwaysOnRow("Zero-Leak Kill Switch & IPv6 Shield")
                    AlwaysOnRow("Recents Swipe & Call-Resilient Lock")
                    AlwaysOnRow("Unfiltered High-Speed DNS Shield")
                }
            }
        }
    }
}

@Composable
private fun StatusBadgePill(phase: ConnectionPhase) {
    val (color, label) = when (phase) {
        ConnectionPhase.CONNECTED -> VortexColors.Emerald to "Connected & Encrypted"
        ConnectionPhase.CONNECTING -> VortexColors.Amber to "Connecting..."
        ConnectionPhase.RECONNECTING -> VortexColors.Amber to "Recovering Tunnel..."
        ConnectionPhase.DISCONNECTING -> VortexColors.Coral to "Disconnecting..."
        ConnectionPhase.DISCONNECTED -> VortexColors.TextSecondary to "Disconnected"
    }
    Row(
        modifier = Modifier
            .clip(RoundedCornerShape(999.dp))
            .background(color.copy(alpha = 0.14f))
            .padding(horizontal = 10.dp, vertical = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        Box(modifier = Modifier.size(7.dp).clip(CircleShape).background(color))
        Text(label, color = color, fontSize = 11.sp, fontWeight = FontWeight.SemiBold)
    }
}

@Composable
private fun MetaTile(label: String, value: String, modifier: Modifier = Modifier) {
    Column(
        modifier = modifier
            .clip(RoundedCornerShape(10.dp))
            .background(VortexColors.BgInput)
            .padding(horizontal = 10.dp, vertical = 8.dp)
    ) {
        Text(label, color = VortexColors.TextMuted, fontSize = 10.5.sp)
        Spacer(Modifier.height(2.dp))
        Text(value, color = VortexColors.TextPrimary, fontSize = 12.5.sp, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun SpeedStatCard(
    title: String,
    bps: Long,
    totalBytes: Long,
    accent: Color,
    arrow: String,
    modifier: Modifier = Modifier
) {
    val mbps = (bps * 8.0) / 1_000_000.0
    VortexCard(modifier = modifier) {
        Column(modifier = Modifier.padding(12.dp)) {
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                Text(title, color = VortexColors.TextSecondary, fontSize = 11.5.sp)
                Text(arrow, color = accent, fontSize = 13.sp, fontWeight = FontWeight.Bold)
            }
            Spacer(Modifier.height(4.dp))
            Row(verticalAlignment = Alignment.Bottom) {
                Text(
                    text = String.format(Locale.US, "%.2f", mbps),
                    color = accent,
                    fontSize = 23.sp,
                    fontWeight = FontWeight.Bold
                )
                Spacer(Modifier.width(4.dp))
                Text("Mbps", color = VortexColors.TextMuted, fontSize = 11.sp, modifier = Modifier.padding(bottom = 3.dp))
            }
            Spacer(Modifier.height(4.dp))
            Text(
                text = "${formatBytesPerSec(bps)} • ${formatTotalBytes(totalBytes)}",
                color = VortexColors.TextMuted,
                fontSize = 10.5.sp,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        }
    }
}

@Composable
private fun AlwaysOnRow(title: String) {
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(title, color = VortexColors.TextSecondary, fontSize = 12.sp)
        Row(
            modifier = Modifier
                .clip(RoundedCornerShape(999.dp))
                .background(VortexColors.Emerald.copy(alpha = 0.14f))
                .padding(horizontal = 8.dp, vertical = 3.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp)
        ) {
            Icon(Icons.Rounded.CheckCircle, contentDescription = null, tint = VortexColors.Emerald, modifier = Modifier.size(12.dp))
            Text("Always On", color = VortexColors.Emerald, fontSize = 10.5.sp, fontWeight = FontWeight.SemiBold)
        }
    }
}

@Composable
fun ConfigsScreen(
    vm: VortexViewModel,
    onRequestConnect: (String) -> Unit,
    onOpenImport: () -> Unit,
    onOpenSub: () -> Unit
) {
    val profiles by vm.profiles.collectAsState()
    val settings by vm.settings.collectAsState()
    val telemetry by vm.telemetry.collectAsState()
    val isPinging by vm.isPingingAll.collectAsState()

    var search by remember { mutableStateOf("") }
    var sortFastest by remember { mutableStateOf(false) }
    var tuneTarget by remember { mutableStateOf<VpnProfile?>(null) }
    var deleteTarget by remember { mutableStateOf<VpnProfile?>(null) }

    val filePicker = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri: Uri? ->
        if (uri != null) vm.importFromFileUri(uri)
    }

    val filtered = remember(profiles, search, sortFastest) {
        val q = search.trim().lowercase()
        val list = profiles.filter { p ->
            q.isEmpty() ||
                p.name.lowercase().contains(q) ||
                p.server.lowercase().contains(q) ||
                p.protocol.label.lowercase().contains(q) ||
                (p.sni ?: "").lowercase().contains(q)
        }
        if (sortFastest) list.sortedBy { it.latencyMs ?: 99_999 } else list
    }

    val activeId = if (telemetry.phase == ConnectionPhase.CONNECTED) telemetry.profileId else null

    Column(modifier = Modifier.fillMaxSize().padding(14.dp)) {
        // Horizontal quick action bar
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            Button(
                onClick = { vm.importFromClipboard() },
                colors = ButtonDefaults.buttonColors(containerColor = VortexColors.Cyan, contentColor = Color(0xFF04121A)),
                shape = RoundedCornerShape(12.dp)
            ) {
                Icon(Icons.Rounded.ContentPaste, contentDescription = null, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(5.dp))
                Text("Paste", fontWeight = FontWeight.Bold)
            }
            OutlinedButton(
                onClick = onOpenImport,
                shape = RoundedCornerShape(12.dp),
                border = BorderStroke(1.dp, VortexColors.Border)
            ) {
                Icon(Icons.Rounded.Add, contentDescription = null, tint = VortexColors.Cyan, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(4.dp))
                Text("Add Config", color = VortexColors.TextPrimary)
            }
            OutlinedButton(
                onClick = onOpenSub,
                shape = RoundedCornerShape(12.dp),
                border = BorderStroke(1.dp, VortexColors.Border)
            ) {
                Icon(Icons.Rounded.Link, contentDescription = null, tint = VortexColors.Cyan, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(4.dp))
                Text("Sub URL", color = VortexColors.TextPrimary)
            }
            OutlinedButton(
                onClick = { filePicker.launch("*/*") },
                shape = RoundedCornerShape(12.dp),
                border = BorderStroke(1.dp, VortexColors.Border)
            ) {
                Icon(Icons.Rounded.FolderOpen, contentDescription = null, tint = VortexColors.Cyan, modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(4.dp))
                Text("File", color = VortexColors.TextPrimary)
            }
        }

        Spacer(Modifier.height(10.dp))

        OutlinedTextField(
            value = search,
            onValueChange = { search = it },
            placeholder = { Text("Search name, host, protocol, SNI...", color = VortexColors.TextMuted) },
            leadingIcon = { Icon(Icons.Rounded.Search, contentDescription = null, tint = VortexColors.TextMuted) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(12.dp),
            colors = vortexInputColors()
        )

        Spacer(Modifier.height(8.dp))

        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(
                onClick = { vm.pingAllNodes() },
                enabled = !isPinging && profiles.isNotEmpty(),
                modifier = Modifier.weight(1f),
                shape = RoundedCornerShape(10.dp),
                border = BorderStroke(1.dp, VortexColors.Border)
            ) {
                Text(if (isPinging) "Pinging..." else "Ping All Nodes", color = VortexColors.TextPrimary, fontSize = 12.sp)
            }
            FilterChip(
                selected = sortFastest,
                onClick = { sortFastest = !sortFastest },
                label = { Text("Fastest First", fontSize = 12.sp) },
                colors = FilterChipDefaults.filterChipColors(
                    selectedContainerColor = VortexColors.Cyan.copy(alpha = 0.2f),
                    selectedLabelColor = VortexColors.Cyan
                )
            )
        }

        Spacer(Modifier.height(10.dp))

        if (filtered.isEmpty()) {
            VortexCard {
                Column(modifier = Modifier.padding(18.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                    Text("No server configs yet", color = VortexColors.TextPrimary, fontWeight = FontWeight.SemiBold)
                    Spacer(Modifier.height(4.dp))
                    Text(
                        "Tap Paste or Add Config to import vless://, vmess://, trojan://, ss://, WireGuard .conf or JSON.",
                        color = VortexColors.TextSecondary,
                        fontSize = 12.sp
                    )
                }
            }
        } else {
            LazyColumn(
                modifier = Modifier.fillMaxSize(),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                items(filtered, key = { it.id }) { prof ->
                    val isSelected = prof.id == settings.selectedProfileId
                    val isActive = prof.id == activeId
                    VortexCard(
                        borderColor = when {
                            isActive -> VortexColors.Emerald
                            isSelected -> VortexColors.Cyan.copy(alpha = 0.65f)
                            else -> VortexColors.Border
                        }
                    ) {
                        Column(modifier = Modifier.padding(12.dp)) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.SpaceBetween,
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                    modifier = Modifier.weight(1f)
                                ) {
                                    TagPill(prof.protocol.label, VortexColors.Cyan)
                                    Text(
                                        prof.name,
                                        color = VortexColors.TextPrimary,
                                        fontWeight = FontWeight.Bold,
                                        fontSize = 14.sp,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                }
                                val pingColor = when {
                                    prof.latencyMs == null -> VortexColors.TextMuted
                                    prof.latencyMs < 120 -> VortexColors.Emerald
                                    prof.latencyMs < 260 -> VortexColors.Amber
                                    else -> VortexColors.Coral
                                }
                                Text(
                                    text = prof.latencyMs?.let { "$it ms" } ?: "-- ms",
                                    color = pingColor,
                                    fontSize = 12.sp,
                                    fontWeight = FontWeight.SemiBold
                                )
                            }

                            Spacer(Modifier.height(4.dp))
                            Text(
                                text = buildString {
                                    append("${prof.server}:${prof.port}")
                                    if (!prof.transport.isNullOrBlank()) append(" • ${prof.transport}")
                                    if (!prof.sni.isNullOrBlank()) append(" • SNI: ${prof.sni}")
                                },
                                color = VortexColors.TextSecondary,
                                fontSize = 11.5.sp,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )

                            Spacer(Modifier.height(10.dp))
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Button(
                                    onClick = { onRequestConnect(prof.id) },
                                    modifier = Modifier.weight(1f),
                                    shape = RoundedCornerShape(10.dp),
                                    colors = ButtonDefaults.buttonColors(
                                        containerColor = if (isActive) VortexColors.Emerald else VortexColors.Cyan,
                                        contentColor = Color(0xFF04121A)
                                    )
                                ) {
                                    Text(if (isActive) "Active" else "Connect", fontWeight = FontWeight.Bold, fontSize = 12.sp)
                                }
                                OutlinedButton(
                                    onClick = { tuneTarget = prof },
                                    shape = RoundedCornerShape(10.dp),
                                    border = BorderStroke(1.dp, VortexColors.Border)
                                ) {
                                    Icon(Icons.Rounded.Tune, contentDescription = "Tune", tint = VortexColors.TextPrimary, modifier = Modifier.size(16.dp))
                                    Spacer(Modifier.width(4.dp))
                                    Text("Tune", color = VortexColors.TextPrimary, fontSize = 12.sp)
                                }
                                IconButton(onClick = { deleteTarget = prof }) {
                                    Icon(Icons.Rounded.DeleteOutline, contentDescription = "Delete", tint = VortexColors.Coral)
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    tuneTarget?.let { target ->
        TuneProfileDialog(
            profile = target,
            onDismiss = { tuneTarget = null },
            onSave = { updated ->
                vm.updateProfile(updated)
                tuneTarget = null
            }
        )
    }

    deleteTarget?.let { target ->
        AlertDialog(
            onDismissRequest = { deleteTarget = null },
            containerColor = VortexColors.BgCard,
            title = { Text("Delete Config", color = VortexColors.TextPrimary) },
            text = { Text("Remove \"${target.name}\"?", color = VortexColors.TextSecondary) },
            confirmButton = {
                TextButton(onClick = {
                    vm.deleteProfile(target.id)
                    deleteTarget = null
                }) { Text("Delete", color = VortexColors.Coral) }
            },
            dismissButton = {
                TextButton(onClick = { deleteTarget = null }) { Text("Cancel", color = VortexColors.TextSecondary) }
            }
        )
    }
}

@Composable
fun SpeedTestScreen(vm: VortexViewModel) {
    val progress by vm.speedTestProgress.collectAsState()
    val history by vm.speedTests.collectAsState()
    val isRunning by vm.isRunningSpeedTest.collectAsState()

    val waveSamples = remember { mutableStateListOf<Double>() }
    var lastStage by remember { mutableStateOf("") }

    LaunchedEffect(progress) {
        if (progress.stage != lastStage) {
            waveSamples.clear()
            lastStage = progress.stage
        }
        if (progress.stage == "download") {
            waveSamples.add(progress.downloadMbps)
            if (waveSamples.size > 45) waveSamples.removeAt(0)
        } else if (progress.stage == "upload") {
            waveSamples.add(progress.uploadMbps)
            if (waveSamples.size > 45) waveSamples.removeAt(0)
        }
    }

    val latest = history.firstOrNull()
    val dialMbps = when (progress.stage) {
        "upload" -> progress.uploadMbps
        "download" -> progress.downloadMbps
        "done" -> progress.downloadMbps
        else -> latest?.downloadMbps ?: 0.0
    }
    val dialStage = if (isRunning) progress.stage else if (latest != null) "ready" else "idle"

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        item {
            VortexCard {
                Column(
                    modifier = Modifier.padding(14.dp),
                    horizontalAlignment = Alignment.CenterHorizontally
                ) {
                    OoklaSpeedometerGauge(
                        mbps = dialMbps,
                        stage = dialStage,
                        waveSamples = waveSamples.toList()
                    )

                    if (isRunning) {
                        LinearProgressIndicator(
                            progress = { (progress.progressPct / 100f).coerceIn(0f, 1f) },
                            modifier = Modifier.fillMaxWidth().height(6.dp).clip(CircleShape),
                            color = if (progress.stage == "upload") VortexColors.Emerald else VortexColors.Cyan,
                            trackColor = VortexColors.BgInput
                        )
                        Spacer(Modifier.height(10.dp))
                    }

                    Button(
                        onClick = {
                            waveSamples.clear()
                            vm.runSpeedTest()
                        },
                        enabled = !isRunning,
                        modifier = Modifier.fillMaxWidth().height(46.dp),
                        shape = RoundedCornerShape(12.dp),
                        colors = ButtonDefaults.buttonColors(
                            containerColor = VortexColors.Cyan,
                            contentColor = Color(0xFF04121A)
                        )
                    ) {
                        Icon(Icons.Rounded.Speed, contentDescription = null)
                        Spacer(Modifier.width(8.dp))
                        Text(if (isRunning) "Testing Tunnel..." else "GO • Start Speed Test", fontWeight = FontWeight.Bold)
                    }

                    Spacer(Modifier.height(12.dp))
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        val pingVal = if (progress.pingMs > 0) progress.pingMs else latest?.pingMs ?: 0.0
                        val jitVal = if (progress.jitterMs > 0) progress.jitterMs else latest?.jitterMs ?: 0.0
                        MetaTile("Ping", if (pingVal > 0) String.format(Locale.US, "%.1f ms", pingVal) else "-- ms", Modifier.weight(1f))
                        MetaTile("Jitter", if (jitVal > 0) String.format(Locale.US, "%.1f ms", jitVal) else "-- ms", Modifier.weight(1f))
                    }
                    Spacer(Modifier.height(8.dp))
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        val dlVal = if (progress.downloadMbps > 0) progress.downloadMbps else latest?.downloadMbps ?: 0.0
                        val ulVal = if (progress.uploadMbps > 0) progress.uploadMbps else latest?.uploadMbps ?: 0.0
                        MetaTile("Download", if (dlVal > 0) String.format(Locale.US, "%.2f Mbps", dlVal) else "-- Mbps", Modifier.weight(1f))
                        MetaTile("Upload", if (ulVal > 0) String.format(Locale.US, "%.2f Mbps", ulVal) else "-- Mbps", Modifier.weight(1f))
                    }
                    if (latest != null) {
                        Spacer(Modifier.height(8.dp))
                        Text(
                            text = "${latest.exitIp} • ${latest.country} • ${latest.isp} (${if (latest.viaVpn) "Via VPN" else "Direct"})",
                            color = VortexColors.TextSecondary,
                            fontSize = 11.sp
                        )
                    }
                }
            }
        }

        if (history.isNotEmpty()) {
            item {
                Text("Recent Tests", color = VortexColors.TextPrimary, fontWeight = FontWeight.SemiBold, fontSize = 14.sp)
            }
            items(history, key = { it.id }) { item ->
                VortexCard {
                    Row(
                        modifier = Modifier.padding(12.dp).fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(item.profileName, color = VortexColors.TextPrimary, fontWeight = FontWeight.SemiBold, fontSize = 13.sp)
                            Text(
                                "${item.exitIp} (${item.country}) • Ping ${String.format(Locale.US, "%.0f", item.pingMs)}ms",
                                color = VortexColors.TextSecondary,
                                fontSize = 11.sp
                            )
                        }
                        Column(horizontalAlignment = Alignment.End) {
                            Text(String.format(Locale.US, "↓ %.2f Mbps", item.downloadMbps), color = VortexColors.Cyan, fontWeight = FontWeight.Bold, fontSize = 12.5.sp)
                            Text(String.format(Locale.US, "↑ %.2f Mbps", item.uploadMbps), color = VortexColors.Emerald, fontWeight = FontWeight.Bold, fontSize = 12.5.sp)
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun MonitorScreen(vm: VortexViewModel) {
    val logs by vm.logs.collectAsState()
    val siteRes by vm.siteCheckResult.collectAsState()
    val isChecking by vm.isCheckingSite.collectAsState()
    val ctx = LocalContext.current

    var siteInput by remember { mutableStateOf("online-fix.me") }

    Column(modifier = Modifier.fillMaxSize().padding(14.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        VortexCard {
            Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Website Reachability & Speed Check", color = VortexColors.TextPrimary, fontWeight = FontWeight.SemiBold, fontSize = 14.sp)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    OutlinedTextField(
                        value = siteInput,
                        onValueChange = { siteInput = it },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                        shape = RoundedCornerShape(10.dp),
                        leadingIcon = { Icon(Icons.Rounded.Language, contentDescription = null, tint = VortexColors.Cyan) },
                        colors = vortexInputColors()
                    )
                    Button(
                        onClick = { vm.checkSite(siteInput) },
                        enabled = !isChecking,
                        shape = RoundedCornerShape(10.dp),
                        colors = ButtonDefaults.buttonColors(containerColor = VortexColors.Emerald, contentColor = Color(0xFF031A11))
                    ) {
                        Text(if (isChecking) "..." else "Test", fontWeight = FontWeight.Bold)
                    }
                }
                siteRes?.let { r ->
                    val col = if (r.ok) VortexColors.Emerald else VortexColors.Coral
                    Text(
                        text = "${if (r.viaVpn) "[Via VPN]" else "[Direct]"} ${r.detail}",
                        color = col,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium
                    )
                }
            }
        }

        VortexCard(modifier = Modifier.weight(1f)) {
            Column(modifier = Modifier.padding(14.dp).fillMaxSize()) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text("Live Service & Core Logs", color = VortexColors.TextPrimary, fontWeight = FontWeight.SemiBold, fontSize = 14.sp)
                    TextButton(onClick = {
                        val cm = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                        cm?.setPrimaryClip(ClipData.newPlainText("VortexVPN Logs", logs.joinToString("\n")))
                    }) {
                        Icon(Icons.Rounded.ContentCopy, contentDescription = null, tint = VortexColors.Cyan, modifier = Modifier.size(15.dp))
                        Spacer(Modifier.width(4.dp))
                        Text("Copy", color = VortexColors.Cyan)
                    }
                }
                Spacer(Modifier.height(6.dp))
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .clip(RoundedCornerShape(10.dp))
                        .background(VortexColors.BgInput)
                        .padding(10.dp)
                        .verticalScroll(rememberScrollState())
                ) {
                    Text(
                        text = if (logs.isEmpty()) "No events captured yet." else logs.joinToString("\n"),
                        color = VortexColors.TextSecondary,
                        fontSize = 11.sp,
                        fontFamily = FontFamily.Monospace
                    )
                }
            }
        }
    }
}

@Composable
fun SettingsScreen(
    vm: VortexViewModel,
    onRequestIgnoreBattery: () -> Unit
) {
    val saved by vm.settings.collectAsState()
    val updateInfo by vm.updateInfo.collectAsState()
    val isCheckingUpdates by vm.isCheckingUpdates.collectAsState()
    val isDownloadingUpdate by vm.isDownloadingUpdate.collectAsState()
    val updateDownloadPct by vm.updateDownloadPct.collectAsState()
    var draft by remember(saved) { mutableStateOf(saved) }
    var mtuText by remember(saved.mtu) { mutableStateOf(saved.mtu.toString()) }
    var priorityText by remember(saved.priorityVpnDomains) { mutableStateOf(saved.priorityVpnDomains.joinToString("\n")) }
    var bypassText by remember(saved.directBypassDomains) { mutableStateOf(saved.directBypassDomains.joinToString("\n")) }
    var dnsDropdown by remember { mutableStateOf(false) }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        VortexCard {
            Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("App Updates (GitHub Releases)", color = VortexColors.TextPrimary, fontWeight = FontWeight.SemiBold, fontSize = 14.sp)
                val verStr = vm.getCurrentVersionName()
                val statusText = when {
                    isDownloadingUpdate -> "Downloading APK... $updateDownloadPct%"
                    updateInfo?.updateAvailable == true -> "New update v${updateInfo?.latestVersion} available (current v$verStr)"
                    updateInfo != null -> "Up to date (v$verStr • latest GitHub v${updateInfo?.latestVersion ?: verStr})"
                    else -> "Installed v$verStr • Auto-checks thenudasahas2008/VortexVPN-Mobile"
                }
                Text(statusText, color = if (updateInfo?.updateAvailable == true) VortexColors.Emerald else VortexColors.TextSecondary, fontSize = 12.sp)
                if (isDownloadingUpdate) {
                    LinearProgressIndicator(
                        progress = { (updateDownloadPct / 100f).coerceIn(0f, 1f) },
                        modifier = Modifier.fillMaxWidth().height(6.dp).clip(CircleShape),
                        color = VortexColors.Cyan,
                        trackColor = VortexColors.BgInput
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(
                        onClick = { vm.checkForUpdates(silent = false, openPopupIfAvailable = true) },
                        enabled = !isCheckingUpdates && !isDownloadingUpdate,
                        shape = RoundedCornerShape(10.dp),
                        border = BorderStroke(1.dp, VortexColors.Border)
                    ) {
                        Text(if (isCheckingUpdates) "Checking..." else "Check Updates", color = VortexColors.TextPrimary, fontSize = 12.sp)
                    }
                    if (updateInfo?.updateAvailable == true) {
                        Button(
                            onClick = { vm.downloadAndInstallUpdate() },
                            enabled = !isDownloadingUpdate,
                            shape = RoundedCornerShape(10.dp),
                            colors = ButtonDefaults.buttonColors(containerColor = VortexColors.Emerald, contentColor = Color(0xFF031A11))
                        ) {
                            Text(if (isDownloadingUpdate) "Downloading..." else "Download & Install", fontWeight = FontWeight.Bold, fontSize = 12.sp)
                        }
                    }
                }
            }
        }

        VortexCard {
            Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Background & Call Resilience", color = VortexColors.TextPrimary, fontWeight = FontWeight.SemiBold, fontSize = 14.sp)
                Text(
                    "VortexVPN stays connected when swiped from Recents and holds across incoming phone calls. Disabling OEM battery optimization prevents Android from throttling background tunnels.",
                    color = VortexColors.TextSecondary,
                    fontSize = 11.5.sp
                )
                Button(
                    onClick = onRequestIgnoreBattery,
                    shape = RoundedCornerShape(10.dp),
                    colors = ButtonDefaults.buttonColors(containerColor = VortexColors.BgCardAlt)
                ) {
                    Text(
                        text = if (vm.isBatteryOptimizationIgnored()) "Battery Restriction: Unrestricted ✓" else "Allow Unrestricted Background Use",
                        color = if (vm.isBatteryOptimizationIgnored()) VortexColors.Emerald else VortexColors.Amber,
                        fontSize = 12.sp
                    )
                }
            }
        }

        VortexCard {
            Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("Speed, SNI & Shield Settings", color = VortexColors.TextPrimary, fontWeight = FontWeight.SemiBold, fontSize = 14.sp)

                SettingToggleRow("Optimize Web & Cloudflare (Block QUIC)", draft.optimizeWebQuic) {
                    draft = draft.copy(optimizeWebQuic = it)
                }
                SettingToggleRow("Auto-Fix Spoofed SNI Cert Mismatch", draft.autoSniInsecure) {
                    draft = draft.copy(autoSniInsecure = it)
                }
                SettingToggleRow("IPv6 Leak Shield (Block IPv6 Leaks)", draft.blockIpv6) {
                    draft = draft.copy(blockIpv6 = it)
                }
                SettingToggleRow("TLS Fragment (Anti-DPI Bypass)", draft.tlsFragment) {
                    draft = draft.copy(tlsFragment = it)
                }
                SettingToggleRow("Enable Mux Multi-Stream", draft.enableMux) {
                    draft = draft.copy(enableMux = it)
                }

                Box {
                    OutlinedButton(
                        onClick = { dnsDropdown = true },
                        modifier = Modifier.fillMaxWidth(),
                        shape = RoundedCornerShape(10.dp),
                        border = BorderStroke(1.dp, VortexColors.Border)
                    ) {
                        Text("DNS: ${draft.dnsPreset.label}", color = VortexColors.TextPrimary, modifier = Modifier.weight(1f))
                        Icon(Icons.Rounded.KeyboardArrowDown, contentDescription = null, tint = VortexColors.TextSecondary)
                    }
                    DropdownMenu(
                        expanded = dnsDropdown,
                        onDismissRequest = { dnsDropdown = false },
                        modifier = Modifier.background(VortexColors.BgCardAlt)
                    ) {
                        DnsPreset.entries.forEach { preset ->
                            DropdownMenuItem(
                                text = { Text(preset.label, color = VortexColors.TextPrimary) },
                                onClick = {
                                    draft = draft.copy(dnsPreset = preset)
                                    dnsDropdown = false
                                }
                            )
                        }
                    }
                }

                if (draft.dnsPreset == DnsPreset.CUSTOM) {
                    OutlinedTextField(
                        value = draft.customDns,
                        onValueChange = { draft = draft.copy(customDns = it) },
                        label = { Text("Custom DNS IP") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                        colors = vortexInputColors()
                    )
                }

                OutlinedTextField(
                    value = mtuText,
                    onValueChange = { mtuText = it.filter(Char::isDigit) },
                    label = { Text("Virtual Frame MTU (8500 Recommended — Instant 4G/5G/Wi-Fi Speed)") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    modifier = Modifier.fillMaxWidth(),
                    colors = vortexInputColors()
                )

                OutlinedTextField(
                    value = priorityText,
                    onValueChange = { priorityText = it },
                    label = { Text("Priority VPN Domains (Press Enter for new line — e.g. online-fix.me)") },
                    minLines = 3,
                    maxLines = 6,
                    modifier = Modifier.fillMaxWidth(),
                    colors = vortexInputColors()
                )

                OutlinedTextField(
                    value = bypassText,
                    onValueChange = { bypassText = it },
                    label = { Text("Direct Bypass Domains (Optional — Enter for new line)") },
                    minLines = 2,
                    maxLines = 5,
                    modifier = Modifier.fillMaxWidth(),
                    colors = vortexInputColors()
                )

                Button(
                    onClick = {
                        val parsedMtu = (mtuText.toIntOrNull() ?: 8500).coerceIn(1280, 9000)
                        val prio = priorityText.split('\n', ',').map { it.trim() }.filter { it.isNotEmpty() }
                        val byp = bypassText.split('\n', ',').map { it.trim() }.filter { it.isNotEmpty() }
                        vm.saveSettings(
                            draft.copy(
                                mtu = parsedMtu,
                                priorityVpnDomains = prio,
                                directBypassDomains = byp
                            )
                        )
                    },
                    modifier = Modifier.fillMaxWidth().height(46.dp),
                    shape = RoundedCornerShape(12.dp),
                    colors = ButtonDefaults.buttonColors(containerColor = VortexColors.Cyan, contentColor = Color(0xFF04121A))
                ) {
                    Text("Save & Apply Mobile Settings", fontWeight = FontWeight.Bold)
                }
            }
        }
    }
}

@Composable
private fun SettingToggleRow(label: String, checked: Boolean, onCheckedChange: (Boolean) -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable { onCheckedChange(!checked) }
            .padding(vertical = 4.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(label, color = VortexColors.TextPrimary, fontSize = 12.5.sp, modifier = Modifier.weight(1f))
        Switch(
            checked = checked,
            onCheckedChange = onCheckedChange,
            colors = SwitchDefaults.colors(
                checkedThumbColor = Color(0xFF04121A),
                checkedTrackColor = VortexColors.Emerald
            )
        )
    }
}

@Composable
fun ImportConfigDialog(onDismiss: () -> Unit, onImport: (String, String) -> Unit) {
    var text by remember { mutableStateOf("") }
    var group by remember { mutableStateOf("Imported") }
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = VortexColors.BgCard,
        title = { Text("Import VPN Config", color = VortexColors.TextPrimary) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = group,
                    onValueChange = { group = it },
                    label = { Text("Group Name") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                    colors = vortexInputColors()
                )
                OutlinedTextField(
                    value = text,
                    onValueChange = { text = it },
                    label = { Text("Paste URI, WireGuard .conf, or JSON") },
                    minLines = 4,
                    maxLines = 7,
                    modifier = Modifier.fillMaxWidth(),
                    colors = vortexInputColors()
                )
            }
        },
        confirmButton = {
            Button(
                onClick = { onImport(text, group) },
                colors = ButtonDefaults.buttonColors(containerColor = VortexColors.Cyan, contentColor = Color(0xFF04121A))
            ) { Text("Import", fontWeight = FontWeight.Bold) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel", color = VortexColors.TextSecondary) }
        }
    )
}

@Composable
fun SubscriptionDialog(onDismiss: () -> Unit, onImportUrl: (String, String) -> Unit) {
    var url by remember { mutableStateOf("") }
    var group by remember { mutableStateOf("Subscription") }
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = VortexColors.BgCard,
        title = { Text("Import Subscription URL", color = VortexColors.TextPrimary) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = url,
                    onValueChange = { url = it },
                    label = { Text("https://...") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                    colors = vortexInputColors()
                )
                OutlinedTextField(
                    value = group,
                    onValueChange = { group = it },
                    label = { Text("Group Label") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                    colors = vortexInputColors()
                )
            }
        },
        confirmButton = {
            Button(
                onClick = { onImportUrl(url, group) },
                colors = ButtonDefaults.buttonColors(containerColor = VortexColors.Cyan, contentColor = Color(0xFF04121A))
            ) { Text("Fetch & Import", fontWeight = FontWeight.Bold) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel", color = VortexColors.TextSecondary) }
        }
    )
}

@Composable
fun TuneProfileDialog(profile: VpnProfile, onDismiss: () -> Unit, onSave: (VpnProfile) -> Unit) {
    var name by remember { mutableStateOf(profile.name) }
    var server by remember { mutableStateOf(profile.server) }
    var port by remember { mutableStateOf(profile.port.toString()) }
    var sni by remember { mutableStateOf(profile.sni ?: "") }
    var hostHdr by remember { mutableStateOf(profile.hostHeader ?: "") }
    var transport by remember { mutableStateOf(profile.transport ?: "tcp") }
    var path by remember { mutableStateOf(profile.path ?: "") }
    var fp by remember { mutableStateOf(profile.utlsFingerprint ?: "chrome") }
    var allowInsecure by remember { mutableStateOf(profile.allowInsecure) }

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = VortexColors.BgCard,
        title = { Text("Tune Node (${profile.protocol.label})", color = VortexColors.TextPrimary) },
        text = {
            Column(
                modifier = Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                OutlinedTextField(value = name, onValueChange = { name = it }, label = { Text("Name") }, singleLine = true, colors = vortexInputColors())
                OutlinedTextField(value = server, onValueChange = { server = it }, label = { Text("Server / IP") }, singleLine = true, colors = vortexInputColors())
                OutlinedTextField(
                    value = port,
                    onValueChange = { port = it.filter(Char::isDigit) },
                    label = { Text("Port") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    colors = vortexInputColors()
                )
                OutlinedTextField(value = sni, onValueChange = { sni = it }, label = { Text("SNI (e.g. fast.com)") }, singleLine = true, colors = vortexInputColors())
                OutlinedTextField(value = hostHdr, onValueChange = { hostHdr = it }, label = { Text("Host Header") }, singleLine = true, colors = vortexInputColors())
                OutlinedTextField(value = transport, onValueChange = { transport = it }, label = { Text("Transport (tcp/ws/grpc/xhttp)") }, singleLine = true, colors = vortexInputColors())
                OutlinedTextField(value = path, onValueChange = { path = it }, label = { Text("Path / ServiceName") }, singleLine = true, colors = vortexInputColors())
                OutlinedTextField(value = fp, onValueChange = { fp = it }, label = { Text("uTLS Fingerprint (chrome/firefox/none)") }, singleLine = true, colors = vortexInputColors())
                SettingToggleRow("Allow Insecure TLS", allowInsecure) { allowInsecure = it }
            }
        },
        confirmButton = {
            Button(
                onClick = {
                    onSave(
                        profile.copy(
                            name = name.trim().ifEmpty { profile.name },
                            server = server.trim().ifEmpty { profile.server },
                            port = port.toIntOrNull() ?: profile.port,
                            sni = sni.trim().takeIf { it.isNotEmpty() },
                            hostHeader = hostHdr.trim().takeIf { it.isNotEmpty() },
                            transport = transport.trim().lowercase().takeIf { it.isNotEmpty() },
                            path = path.trim().takeIf { it.isNotEmpty() },
                            utlsFingerprint = fp.trim().takeIf { it.isNotEmpty() },
                            allowInsecure = allowInsecure
                        )
                    )
                },
                colors = ButtonDefaults.buttonColors(containerColor = VortexColors.Cyan, contentColor = Color(0xFF04121A))
            ) { Text("Save", fontWeight = FontWeight.Bold) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel", color = VortexColors.TextSecondary) }
        }
    )
}

@Composable
private fun TagPill(text: String, color: Color) {
    Box(
        modifier = Modifier
            .clip(RoundedCornerShape(6.dp))
            .background(color.copy(alpha = 0.16f))
            .padding(horizontal = 6.dp, vertical = 2.dp)
    ) {
        Text(text, color = color, fontSize = 10.sp, fontWeight = FontWeight.Bold)
    }
}

@Composable
private fun vortexInputColors() = OutlinedTextFieldDefaults.colors(
    focusedTextColor = VortexColors.TextPrimary,
    unfocusedTextColor = VortexColors.TextPrimary,
    focusedBorderColor = VortexColors.Cyan,
    unfocusedBorderColor = VortexColors.Border,
    focusedContainerColor = VortexColors.BgInput,
    unfocusedContainerColor = VortexColors.BgInput,
    focusedLabelColor = VortexColors.Cyan,
    unfocusedLabelColor = VortexColors.TextSecondary
)

private fun formatDuration(sinceMs: Long?, nowMs: Long): String {
    if (sinceMs == null) return "00:00:00"
    val diffSec = ((nowMs - sinceMs) / 1000L).coerceAtLeast(0L)
    val h = diffSec / 3600L
    val m = (diffSec % 3600L) / 60L
    val s = diffSec % 60L
    return String.format(Locale.US, "%02d:%02d:%02d", h, m, s)
}

private fun formatBytesPerSec(bps: Long): String = when {
    bps < 1024L -> "$bps B/s"
    bps < 1024L * 1024L -> String.format(Locale.US, "%.1f KB/s", bps / 1024.0)
    else -> String.format(Locale.US, "%.2f MB/s", bps / (1024.0 * 1024.0))
}

private fun formatTotalBytes(bytes: Long): String = when {
    bytes < 1024L * 1024L -> String.format(Locale.US, "%.1f KB", bytes / 1024.0)
    bytes < 1024L * 1024L * 1024L -> String.format(Locale.US, "%.2f MB", bytes / (1024.0 * 1024.0))
    else -> String.format(Locale.US, "%.2f GB", bytes / (1024.0 * 1024.0 * 1024.0))
}
