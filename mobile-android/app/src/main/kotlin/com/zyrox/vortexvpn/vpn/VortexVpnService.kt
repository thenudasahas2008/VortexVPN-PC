package com.zyrox.vortexvpn.vpn

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.VpnService
import android.os.Build
import android.os.ParcelFileDescriptor
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import com.zyrox.vortexvpn.MainActivity
import com.zyrox.vortexvpn.R
import com.zyrox.vortexvpn.core.SpeedTestEngine
import com.zyrox.vortexvpn.core.XrayConfigBuilder
import com.zyrox.vortexvpn.data.AppSettings
import com.zyrox.vortexvpn.data.ConnectionPhase
import com.zyrox.vortexvpn.data.DnsPreset
import com.zyrox.vortexvpn.data.ProfileStore
import com.zyrox.vortexvpn.data.TelemetrySnapshot
import com.zyrox.vortexvpn.data.VpnProfile
import hev.htproxy.TProxyService
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import libv2ray.CoreCallbackHandler
import libv2ray.CoreController
import libv2ray.Libv2ray
import java.io.File
import java.util.Locale

class VortexVpnService : VpnService() {

    companion object {
        const val ACTION_CONNECT = "com.zyrox.vortexvpn.ACTION_CONNECT"
        const val ACTION_DISCONNECT = "com.zyrox.vortexvpn.ACTION_DISCONNECT"
        const val EXTRA_PROFILE_ID = "extra_profile_id"

        private const val CHANNEL_ID = "vortexvpn_shield_channel"
        private const val NOTIF_ID = 7071

        fun startConnect(context: Context, profileId: String) {
            val intent = Intent(context, VortexVpnService::class.java).apply {
                action = ACTION_CONNECT
                putExtra(EXTRA_PROFILE_ID, profileId)
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                context.startForegroundService(intent)
            } else {
                context.startService(intent)
            }
        }

        fun requestDisconnect(context: Context) {
            val intent = Intent(context, VortexVpnService::class.java).apply {
                action = ACTION_DISCONNECT
            }
            context.startService(intent)
        }
    }

    private val serviceScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var monitorJob: Job? = null
    private var tunFd: ParcelFileDescriptor? = null
    private var coreController: CoreController? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var networkCallback: ConnectivityManager.NetworkCallback? = null

    @Volatile
    private var userRequestedDisconnect = false

    @Volatile
    private var activeProfile: VpnProfile? = null

    @Volatile
    private var activeSettings: AppSettings = AppSettings()

    override fun onCreate() {
        super.onCreate()
        createNotificationChannel()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_DISCONNECT -> {
                userRequestedDisconnect = true
                VpnRuntimeState.addLog("Disconnect requested inside VortexVPN")
                serviceScope.launch {
                    stopTunnelAndSelf()
                }
                return START_NOT_STICKY
            }
            ACTION_CONNECT, null -> {
                userRequestedDisconnect = false
                val requestedId = intent?.getStringExtra(EXTRA_PROFILE_ID)
                promoteForeground("Starting VortexVPN Shield...", "Preparing encrypted tunnel")
                serviceScope.launch {
                    startTunnel(requestedId)
                }
                return START_STICKY
            }
            else -> return START_STICKY
        }
    }

    /**
     * Intentionally keep the VPN foreground service alive when the user swipes
     * VortexVPN away from Android's Recents screen. Only explicit in-app Disconnect stops it.
     */
    override fun onTaskRemoved(rootIntent: Intent?) {
        VpnRuntimeState.addLog("App cleared from Recents — VPN tunnel remains active")
        super.onTaskRemoved(rootIntent)
    }

    override fun onRevoke() {
        VpnRuntimeState.addLog("System revoked VPN permission")
        userRequestedDisconnect = true
        serviceScope.launch { stopTunnelAndSelf() }
        super.onRevoke()
    }

    override fun onDestroy() {
        unregisterNetworkCallback()
        releaseWakeLock()
        monitorJob?.cancel()
        runCatching { TProxyService.TProxyStopService() }
        runCatching { coreController?.stopLoop() }
        runCatching { tunFd?.close() }
        serviceScope.cancel()
        super.onDestroy()
    }

    private suspend fun startTunnel(requestedProfileId: String?) {
        val store = ProfileStore(applicationContext)
        val settings = store.loadSettings()
        val profiles = store.loadProfiles()
        val targetId = requestedProfileId ?: settings.selectedProfileId
        val profile = profiles.firstOrNull { it.id == targetId } ?: profiles.firstOrNull()

        if (profile == null) {
            VpnRuntimeState.addLog("No server profile selected")
            VpnRuntimeState.updateTelemetry {
                it.copy(
                    phase = ConnectionPhase.DISCONNECTED,
                    lastError = "No server config selected"
                )
            }
            stopTunnelAndSelf()
            return
        }

        // Tear down prior session handles cleanly without stopping the foreground service
        tearDownCoreAndTunOnly()

        activeProfile = profile
        activeSettings = settings
        VpnRuntimeState.resetChart()
        VpnRuntimeState.updateTelemetry {
            it.copy(
                phase = ConnectionPhase.CONNECTING,
                profileId = profile.id,
                profileName = profile.name,
                protocol = profile.protocol.label,
                upBps = 0L,
                downBps = 0L,
                totalUpBytes = 0L,
                totalDownBytes = 0L,
                pingMs = null,
                exitIp = null,
                tunnelWarning = null,
                lastError = null,
                networkTransitionsSurvived = 0,
                underlyingNetworkLabel = detectActiveNetworkLabel()
            )
        }
        VpnRuntimeState.addLog("Connecting ${profile.name} (${profile.protocol.label})...")
        promoteForeground("VortexVPN • Connecting", "${profile.name} • Initializing")

        runCatching {
            ensureGeoAssets()
            acquireWakeLock()
            registerCallResilientNetworkCallback()

            val envDir = File(filesDir, "xray_env").apply { mkdirs() }
            Libv2ray.initCoreEnv(envDir.absolutePath, "")

            val xrayJson = XrayConfigBuilder.buildConfig(profile, settings)
            File(envDir, "active_xray.json").writeText(xrayJson, Charsets.UTF_8)

            val mtu = settings.mtu.coerceIn(1280, 9000)
            val dnsIp = if (settings.dnsPreset == DnsPreset.CUSTOM) {
                settings.customDns.trim().takeIf { it.isNotEmpty() } ?: "1.1.1.1"
            } else settings.dnsPreset.ip

            val builder = Builder()
                .setSession("VortexVPN • ${profile.name}")
                .setMtu(mtu)
                .addAddress("10.10.10.1", 30)
                .addRoute("0.0.0.0", 0)
                .addAddress("fd00::1", 126)
                .addRoute("::/0", 0)
                .addDnsServer(dnsIp)
                .setBlocking(false)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                builder.setMetered(false)
            }
            runCatching { builder.addDisallowedApplication(packageName) }

            val established = builder.establish()
                ?: error("Android failed creating VPN interface (permission revoked or another VPN is active)")
            tunFd = established

            val controller = Libv2ray.newCoreController(object : CoreCallbackHandler {
                override fun onEmitStatus(code: Long, msg: String?): Long {
                    if (!msg.isNullOrBlank()) {
                        VpnRuntimeState.addLog("[Core] $msg")
                    }
                    return 0L
                }

                override fun shutdown(): Long = 0L
                override fun startup(): Long = 0L
            })
            coreController = controller
            controller.startLoop(xrayJson, 0)

            val yamlFile = File(envDir, "tun2socks.yml")
            val yaml = """
                tunnel:
                  name: tun0
                  mtu: $mtu
                  multi-queue: false
                  ipv4: 10.10.10.1
                  ipv6: 'fd00::1'
                socks5:
                  port: ${settings.socksPort}
                  address: 127.0.0.1
                  udp: 'udp'
                misc:
                  task-stack-size: 131072
                  tcp-buffer-size: 2097152
                  log-level: warn
            """.trimIndent()
            yamlFile.writeText(yaml, Charsets.UTF_8)

            val started = TProxyService.TProxyStartService(yamlFile.absolutePath, established.fd)
            if (!started) {
                error("Failed starting native packet tunnel engine")
            }

            delay(300)
            if (!controller.isRunning) {
                error("Tunnel core stopped during handshake — verify server & SNI settings")
            }

            val connectedAt = System.currentTimeMillis()
            VpnRuntimeState.updateTelemetry {
                it.copy(
                    phase = ConnectionPhase.CONNECTED,
                    connectedSinceEpochMs = connectedAt,
                    lastError = null
                )
            }
            VpnRuntimeState.addLog("Tunnel connected & call-resilient shield active")
            promoteForeground("VortexVPN • Protected", "${profile.name} • Tap to open")

            launchTelemetryLoops(controller, profile, settings)
        }.onFailure { err ->
            val msg = err.message ?: "Tunnel startup error"
            VpnRuntimeState.addLog("Connect failed: $msg")
            VpnRuntimeState.updateTelemetry {
                it.copy(
                    phase = ConnectionPhase.DISCONNECTED,
                    lastError = msg,
                    connectedSinceEpochMs = null
                )
            }
            stopTunnelAndSelf()
        }
    }

    private fun launchTelemetryLoops(
        controller: CoreController,
        profile: VpnProfile,
        settings: AppSettings
    ) {
        monitorJob?.cancel()
        monitorJob = serviceScope.launch {
            // 1. Initial Exit IP & delay probe
            launch {
                delay(550)
                val (exitIp, _, _) = SpeedTestEngine.fetchGeoIp(viaVpn = true, httpPort = settings.httpPort)
                if (exitIp != "Unavailable") {
                    VpnRuntimeState.updateTelemetry { it.copy(exitIp = exitIp) }
                    VpnRuntimeState.addLog("Verified VPN Exit IP: $exitIp")
                }
            }

            var prevTx = 0L
            var prevRx = 0L
            var prevTimeMs = System.currentTimeMillis()
            var tick = 0

            while (isActive && !userRequestedDisconnect) {
                delay(1000)
                if (userRequestedDisconnect) break

                // Check core health & auto-recover if OS or idle stalled it
                if (!controller.isRunning) {
                    VpnRuntimeState.addLog("Tunnel core paused — recovering automatically...")
                    VpnRuntimeState.updateTelemetry {
                        it.copy(
                            phase = ConnectionPhase.RECONNECTING,
                            upBps = 0L,
                            downBps = 0L
                        )
                    }
                    delay(1200)
                    if (!userRequestedDisconnect) {
                        startTunnel(profile.id)
                    }
                    break
                }

                // Exact TX/RX traffic bytes directly from hev-socks5-tunnel C JNI
                val stats = runCatching { TProxyService.TProxyGetStats() }.getOrNull()
                val nowMs = System.currentTimeMillis()
                val dtSec = ((nowMs - prevTimeMs).coerceAtLeast(250L)) / 1000.0
                if (stats != null && stats.size >= 4) {
                    val txBytes = stats[1].coerceAtLeast(0L) // TUN -> SOCKS5 (Upload)
                    val rxBytes = stats[3].coerceAtLeast(0L) // SOCKS5 -> TUN (Download)
                    val deltaUp = if (prevTx > 0 && txBytes >= prevTx) txBytes - prevTx else if (prevTx == 0L) txBytes else 0L
                    val deltaDown = if (prevRx > 0 && rxBytes >= prevRx) rxBytes - prevRx else if (prevRx == 0L) rxBytes else 0L
                    prevTx = txBytes
                    prevRx = rxBytes
                    prevTimeMs = nowMs

                    val upBps = (deltaUp / dtSec).toLong()
                    val downBps = (deltaDown / dtSec).toLong()
                    VpnRuntimeState.pushChartSample(downBps, upBps)
                    VpnRuntimeState.updateTelemetry {
                        it.copy(
                            upBps = upBps,
                            downBps = downBps,
                            totalUpBytes = txBytes,
                            totalDownBytes = rxBytes
                        )
                    }

                    if (tick % 2 == 0) {
                        val dlStr = formatRate(downBps)
                        val ulStr = formatRate(upBps)
                        promoteForeground("VortexVPN • ${profile.name}", "↓ $dlStr   ↑ $ulStr")
                    }
                }

                tick++
                if (tick == 1 || tick % 6 == 0) {
                    launch {
                        val delayMs = runCatching {
                            controller.measureDelay("https://cp.cloudflare.com/generate_204")
                        }.getOrDefault(-1L)
                        if (delayMs > 0) {
                            VpnRuntimeState.updateTelemetry {
                                it.copy(pingMs = delayMs.toInt(), tunnelWarning = null)
                            }
                        } else if (tick >= 6) {
                            VpnRuntimeState.updateTelemetry {
                                it.copy(tunnelWarning = "Delay probe timed out — if pages fail to load, check server or SNI")
                            }
                        }
                    }
                }
            }
        }
    }

    private fun registerCallResilientNetworkCallback() {
        unregisterNetworkCallback()
        val cm = getSystemService(ConnectivityManager::class.java) ?: return
        val req = NetworkRequest.Builder()
            .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
            .addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
            .build()

        val cb = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                val label = describeNetwork(cm, network)
                VpnRuntimeState.addLog("Network ready ($label) — keeping tunnel alive")
                VpnRuntimeState.updateTelemetry {
                    val prev = it.underlyingNetworkLabel
                    val switched = prev != "Standby" && prev != label
                    it.copy(
                        underlyingNetworkLabel = label,
                        networkTransitionsSurvived = if (switched) it.networkTransitionsSurvived + 1 else it.networkTransitionsSurvived
                    )
                }
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.LOLLIPOP_MR1) {
                    runCatching { setUnderlyingNetworks(arrayOf(network)) }
                }
            }

            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
                val label = describeCaps(caps)
                VpnRuntimeState.updateTelemetry { it.copy(underlyingNetworkLabel = label) }
            }

            override fun onLost(network: Network) {
                // During phone calls or Wi-Fi/4G handoffs, DO NOT disconnect VpnService!
                // Xray will transparently open new sockets once radio stabilizes.
                VpnRuntimeState.addLog("Underlying carrier handoff / call transition — holding VPN tunnel")
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.LOLLIPOP_MR1) {
                    runCatching { setUnderlyingNetworks(null) }
                }
            }
        }
        networkCallback = cb
        runCatching { cm.registerNetworkCallback(req, cb) }
    }

    private fun unregisterNetworkCallback() {
        val cb = networkCallback ?: return
        networkCallback = null
        val cm = getSystemService(ConnectivityManager::class.java) ?: return
        runCatching { cm.unregisterNetworkCallback(cb) }
    }

    private fun detectActiveNetworkLabel(): String {
        val cm = getSystemService(ConnectivityManager::class.java) ?: return "Online"
        val net = cm.activeNetwork ?: return "Connecting"
        return describeNetwork(cm, net)
    }

    private fun describeNetwork(cm: ConnectivityManager, network: Network): String {
        val caps = cm.getNetworkCapabilities(network) ?: return "Network"
        return describeCaps(caps)
    }

    private fun describeCaps(caps: NetworkCapabilities): String = when {
        caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "Wi-Fi"
        caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> "Mobile Data"
        caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> "Ethernet"
        else -> "Network"
    }

    private fun tearDownCoreAndTunOnly() {
        monitorJob?.cancel()
        monitorJob = null
        runCatching { TProxyService.TProxyStopService() }
        runCatching { coreController?.stopLoop() }
        coreController = null
        runCatching { tunFd?.close() }
        tunFd = null
    }

    private fun stopTunnelAndSelf() {
        unregisterNetworkCallback()
        tearDownCoreAndTunOnly()
        releaseWakeLock()
        VpnRuntimeState.updateTelemetry {
            TelemetrySnapshot(phase = ConnectionPhase.DISCONNECTED)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
            stopForeground(STOP_FOREGROUND_REMOVE)
        } else {
            @Suppress("DEPRECATION")
            stopForeground(true)
        }
        stopSelf()
    }

    private fun acquireWakeLock() {
        if (wakeLock?.isHeld == true) return
        val pm = getSystemService(PowerManager::class.java) ?: return
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "VortexVPN::TunnelWakeLock").apply {
            setReferenceCounted(false)
            acquire()
        }
    }

    private fun releaseWakeLock() {
        runCatching {
            if (wakeLock?.isHeld == true) wakeLock?.release()
        }
        wakeLock = null
    }

    private fun ensureGeoAssets() {
        val envDir = File(filesDir, "xray_env").apply { mkdirs() }
        listOf("geoip.dat", "geosite.dat").forEach { name ->
            val dst = File(envDir, name)
            if (!dst.exists() || dst.length() < 1024L) {
                runCatching {
                    assets.open(name).use { input ->
                        dst.outputStream().use { out -> input.copyTo(out) }
                    }
                }
            }
        }
    }

    private fun createNotificationChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val nm = getSystemService(NotificationManager::class.java) ?: return
            val channel = NotificationChannel(
                CHANNEL_ID,
                "VortexVPN Shield",
                NotificationManager.IMPORTANCE_LOW
            ).apply {
                description = "Keeps encrypted VPN tunnel active across calls & background usage"
                setShowBadge(false)
            }
            nm.createNotificationChannel(channel)
        }
    }

    private fun promoteForeground(title: String, text: String) {
        val openIntent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val pi = PendingIntent.getActivity(
            this,
            0,
            openIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val notif = NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notif_shield)
            .setContentTitle(title)
            .setContentText(text)
            .setContentIntent(pi)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .setCategory(Notification.CATEGORY_SERVICE)
            .build()

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE)
        } else {
            startForeground(NOTIF_ID, notif)
        }
    }

    private fun formatRate(bps: Long): String {
        val mbps = (bps * 8.0) / 1_000_000.0
        return String.format(Locale.US, "%.2f Mbps", mbps)
    }
}
