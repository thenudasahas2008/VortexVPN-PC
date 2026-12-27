package com.zyrox.vortexvpn.core

import com.zyrox.vortexvpn.data.SiteCheckResult
import com.zyrox.vortexvpn.data.SpeedTestProgress
import com.zyrox.vortexvpn.data.SpeedTestResult
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import java.io.InputStream
import java.net.HttpURLConnection
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.Socket
import java.net.URL
import java.util.ArrayDeque
import java.util.UUID
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import kotlin.math.abs
import kotlin.math.roundToLong

object SpeedTestEngine {
    private val json = Json { ignoreUnknownKeys = true }
    private const val UA = "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 Chrome/134.0.0.0 Mobile Safari/537.36"

    private fun buildProxy(viaVpn: Boolean, httpPort: Int): Proxy =
        if (viaVpn) Proxy(Proxy.Type.HTTP, InetSocketAddress("127.0.0.1", httpPort))
        else Proxy.NO_PROXY

    private fun openConn(urlStr: String, proxy: Proxy, timeoutMs: Int = 8000): HttpURLConnection {
        val conn = URL(urlStr).openConnection(proxy) as HttpURLConnection
        conn.connectTimeout = timeoutMs
        conn.readTimeout = timeoutMs
        conn.useCaches = false
        conn.setRequestProperty("User-Agent", UA)
        return conn
    }

    suspend fun pingServerTcp(host: String, port: Int): Int? = withContext(Dispatchers.IO) {
        val h = host.trim()
        if (h.isEmpty() || h == "custom" || port <= 0) return@withContext null
        var best: Int? = null
        repeat(2) {
            runCatching {
                val t0 = System.nanoTime()
                Socket().use { sock ->
                    sock.connect(InetSocketAddress(h, port), 2500)
                }
                val ms = ((System.nanoTime() - t0) / 1_000_000L).toInt().coerceAtLeast(1)
                if (best == null || ms < best!!) best = ms
            }
        }
        best
    }

    suspend fun fetchGeoIp(viaVpn: Boolean, httpPort: Int): Triple<String, String, String> = withContext(Dispatchers.IO) {
        val proxy = buildProxy(viaVpn, httpPort)
        runCatching {
            val conn = openConn("https://ipwho.is/", proxy, 5000)
            val code = conn.responseCode
            val body = conn.inputStream.bufferedReader().readText()
            conn.disconnect()
            if (code in 200..299) {
                val obj = json.parseToJsonElement(body).jsonObject
                if (obj["success"]?.jsonPrimitive?.booleanOrNull == true) {
                    val ip = obj["ip"]?.jsonPrimitive?.contentOrNull ?: "Unknown"
                    val country = obj["country"]?.jsonPrimitive?.contentOrNull ?: "Unknown"
                    val connObj = obj["connection"]?.jsonObject
                    val isp = connObj?.get("isp")?.jsonPrimitive?.contentOrNull
                        ?: connObj?.get("org")?.jsonPrimitive?.contentOrNull
                        ?: "Unknown"
                    return@withContext Triple(ip, country, isp)
                }
            }
        }

        runCatching {
            val conn = openConn("https://1.1.1.1/cdn-cgi/trace", proxy, 5000)
            val body = conn.inputStream.bufferedReader().readText()
            conn.disconnect()
            var ip = "Unknown"
            var loc = "Unknown"
            for (line in body.lines()) {
                if (line.startsWith("ip=")) ip = line.removePrefix("ip=").trim()
                if (line.startsWith("loc=")) loc = line.removePrefix("loc=").trim()
            }
            if (ip != "Unknown") return@withContext Triple(ip, loc, "Cloudflare Trace")
        }

        Triple("Unavailable", "-", "-")
    }

    suspend fun checkSiteAccess(target: String, viaVpn: Boolean, httpPort: Int): SiteCheckResult =
        withContext(Dispatchers.IO) {
            val trimmed = target.trim()
            val url = if (trimmed.startsWith("http://") || trimmed.startsWith("https://")) trimmed else "https://$trimmed/"
            val proxy = buildProxy(viaVpn, httpPort)
            val t0 = System.nanoTime()
            runCatching {
                val conn = openConn(url, proxy, 10000).apply {
                    instanceFollowRedirects = true
                    requestMethod = "GET"
                }
                val code = conn.responseCode
                val ms = ((System.nanoTime() - t0) / 1_000_000L).toInt().coerceAtLeast(1)
                conn.disconnect()
                val ok = code in 100..399
                val detail = when {
                    ok -> "Reachable ($code) in $ms ms"
                    code == 403 || code == 503 -> "HTTP $code (Cloudflare/WAF challenge on exit IP) in $ms ms"
                    else -> "HTTP $code in $ms ms"
                }
                SiteCheckResult(url = url, statusCode = code, latencyMs = ms, ok = ok, viaVpn = viaVpn, detail = detail)
            }.getOrElse { err ->
                val ms = ((System.nanoTime() - t0) / 1_000_000L).toInt().coerceAtLeast(1)
                SiteCheckResult(url = url, statusCode = 0, latencyMs = ms, ok = false, viaVpn = viaVpn, detail = err.message ?: "Request failed")
            }
        }

    suspend fun fetchSubscription(url: String, viaVpn: Boolean, httpPort: Int): Result<String> =
        withContext(Dispatchers.IO) {
            runCatching {
                val conn = openConn(url.trim(), buildProxy(viaVpn, httpPort), 12000)
                val code = conn.responseCode
                if (code !in 200..299) error("Subscription returned HTTP $code")
                val text = conn.inputStream.bufferedReader().readText()
                conn.disconnect()
                text
            }
        }

    suspend fun runSpeedTest(
        viaVpn: Boolean,
        httpPort: Int,
        profileName: String,
        onProgress: (SpeedTestProgress) -> Unit
    ): Result<SpeedTestResult> = withContext(Dispatchers.IO) {
        runCatching {
            val proxy = buildProxy(viaVpn, httpPort)

            // 1. Ping + Jitter (8 probes; probe 0 warms route/TLS)
            onProgress(SpeedTestProgress(stage = "ping", progressPct = 4))
            val pingUrls = listOf(
                "https://speed.cloudflare.com/__down?bytes=0",
                "https://cp.cloudflare.com/generate_204",
                "https://www.gstatic.com/generate_204"
            )
            var pingIdx = 0
            val rtts = mutableListOf<Double>()

            for (i in 0 until 8) {
                val t0 = System.nanoTime()
                val ok = runCatching {
                    val conn = openConn(pingUrls[pingIdx], proxy, 4500)
                    val code = conn.responseCode
                    if (code in 200..299) {
                        conn.inputStream.use { it.readBytes() }
                        true
                    } else false
                }.getOrDefault(false)

                if (ok) {
                    val ms = (System.nanoTime() - t0) / 1_000_000.0
                    if (i > 0) rtts.add(ms)
                } else if (pingIdx + 1 < pingUrls.size) {
                    pingIdx++
                }

                val avg = if (rtts.isEmpty()) 0.0 else rtts.average()
                onProgress(
                    SpeedTestProgress(
                        stage = "ping",
                        progressPct = 5 + (i + 1) * 2,
                        pingMs = avg,
                        jitterMs = calcJitter(rtts)
                    )
                )
            }
            val pingMs = if (rtts.isEmpty()) 0.0 else rtts.average()
            val jitterMs = calcJitter(rtts)

            // 2. Multi-stream Download (4 parallel HTTP/1.1 sockets, 7.5s, 1s slow-start warmup excluded)
            val dlMirrors = listOf(
                "https://speed.cloudflare.com/__down?bytes=25000000",
                "https://proof.ovh.net/files/100Mb.dat",
                "https://proof.ovh.net/files/10Mb.dat"
            )
            val dlBytes = AtomicLong(0L)
            val dlStop = AtomicBoolean(false)
            val dlStartNs = System.nanoTime()
            val dlDurationMs = 7500L

            val dlJobs = List(4) {
                async {
                    val buf = ByteArray(128 * 1024)
                    var mIdx = 0
                    while (!dlStop.get() && elapsedMs(dlStartNs) < dlDurationMs && mIdx < dlMirrors.size) {
                        val success = runCatching {
                            val conn = openConn(dlMirrors[mIdx], proxy, 9000)
                            val code = conn.responseCode
                            if (code !in 200..299) {
                                conn.disconnect()
                                false
                            } else {
                                val stream: InputStream = conn.inputStream
                                while (!dlStop.get() && elapsedMs(dlStartNs) < dlDurationMs) {
                                    val n = stream.read(buf)
                                    if (n <= 0) break
                                    dlBytes.addAndGet(n.toLong())
                                }
                                stream.close()
                                conn.disconnect()
                                true
                            }
                        }.getOrDefault(false)
                        if (!success) mIdx++
                    }
                }
            }

            val dlWindow = ArrayDeque<Pair<Long, Long>>()
            var dlWarmupPair: Pair<Long, Long>? = null
            var dlLiveMbps = 0.0
            while (elapsedMs(dlStartNs) < dlDurationMs) {
                delay(100)
                val nowNs = System.nanoTime()
                val elapsed = (nowNs - dlStartNs) / 1_000_000L
                val total = dlBytes.get()
                if (dlWarmupPair == null && elapsed >= 1000L) {
                    dlWarmupPair = nowNs to total
                }
                val live = rollingMbps(dlWindow, nowNs, total)
                if (live > 0.0) dlLiveMbps = live
                val pct = (21 + ((elapsed.toDouble() / dlDurationMs) * 37).toInt()).coerceAtMost(58)
                onProgress(
                    SpeedTestProgress(
                        stage = "download",
                        progressPct = pct,
                        pingMs = pingMs,
                        jitterMs = jitterMs,
                        downloadMbps = dlLiveMbps
                    )
                )
                if (dlJobs.all { it.isCompleted }) break
            }
            dlStop.set(true)
            dlJobs.awaitAll()

            val dlEndNs = System.nanoTime()
            val dlFinalBytes = dlBytes.get()
            val downloadMbps = dlWarmupPair?.let { (wNs, wBytes) ->
                val dt = (dlEndNs - wNs) / 1_000_000_000.0
                if (dt >= 1.0) ((dlFinalBytes - wBytes).coerceAtLeast(0L) * 8.0) / (dt * 1_000_000.0)
                else null
            } ?: run {
                val dt = ((dlEndNs - dlStartNs) / 1_000_000_000.0).coerceAtLeast(0.2)
                (dlFinalBytes * 8.0) / (dt * 1_000_000.0)
            }

            // 3. Multi-stream Streaming Upload (4 parallel HTTP sockets, 6.5s)
            val ulMirrors = listOf(
                "https://speed.cloudflare.com/__up" to 32,
                "https://httpbin.org/post" to 12,
                "https://postman-echo.com/post" to 12
            )
            val ulBytes = AtomicLong(0L)
            val ulStop = AtomicBoolean(false)
            val ulStartNs = System.nanoTime()
            val ulDurationMs = 6500L
            val uploadChunk = ByteArray(128 * 1024) { 0x5A.toByte() }

            val ulJobs = List(4) {
                async {
                    var mIdx = 0
                    while (!ulStop.get() && elapsedMs(ulStartNs) < ulDurationMs && mIdx < ulMirrors.size) {
                        val (url, maxChunks) = ulMirrors[mIdx]
                        var waveSent = 0L
                        val ok = runCatching {
                            val conn = openConn(url, proxy, 10000).apply {
                                requestMethod = "POST"
                                doOutput = true
                                setChunkedStreamingMode(128 * 1024)
                                setRequestProperty("Content-Type", "application/octet-stream")
                            }
                            conn.outputStream.use { os ->
                                var c = 0
                                while (c < maxChunks && !ulStop.get() && elapsedMs(ulStartNs) < ulDurationMs) {
                                    os.write(uploadChunk)
                                    val len = uploadChunk.size.toLong()
                                    waveSent += len
                                    ulBytes.addAndGet(len)
                                    c++
                                }
                                os.flush()
                            }
                            val code = conn.responseCode
                            conn.disconnect()
                            code in 200..299
                        }.getOrDefault(false)
                        if (!ok) {
                            ulBytes.addAndGet(-waveSent)
                            mIdx++
                        }
                    }
                }
            }

            val ulWindow = ArrayDeque<Pair<Long, Long>>()
            var ulWarmupPair: Pair<Long, Long>? = null
            var ulLiveMbps = 0.0
            while (elapsedMs(ulStartNs) < ulDurationMs) {
                delay(100)
                val nowNs = System.nanoTime()
                val elapsed = (nowNs - ulStartNs) / 1_000_000L
                val total = ulBytes.get()
                if (ulWarmupPair == null && elapsed >= 1000L) {
                    ulWarmupPair = nowNs to total
                }
                val live = rollingMbps(ulWindow, nowNs, total)
                if (live > 0.0) ulLiveMbps = live
                val pct = (60 + ((elapsed.toDouble() / ulDurationMs) * 32).toInt()).coerceAtMost(92)
                onProgress(
                    SpeedTestProgress(
                        stage = "upload",
                        progressPct = pct,
                        pingMs = pingMs,
                        jitterMs = jitterMs,
                        downloadMbps = downloadMbps,
                        uploadMbps = ulLiveMbps
                    )
                )
                if (ulJobs.all { it.isCompleted }) break
            }
            ulStop.set(true)
            ulJobs.awaitAll()

            val ulEndNs = System.nanoTime()
            val ulFinalBytes = ulBytes.get().coerceAtLeast(0L)
            val uploadMbps = ulWarmupPair?.let { (wNs, wBytes) ->
                val dt = (ulEndNs - wNs) / 1_000_000_000.0
                if (dt >= 1.0) ((ulFinalBytes - wBytes).coerceAtLeast(0L) * 8.0) / (dt * 1_000_000.0)
                else null
            } ?: run {
                val dt = ((ulEndNs - ulStartNs) / 1_000_000_000.0).coerceAtLeast(0.2)
                (ulFinalBytes * 8.0) / (dt * 1_000_000.0)
            }

            onProgress(
                SpeedTestProgress(
                    stage = "geoip",
                    progressPct = 96,
                    pingMs = pingMs,
                    jitterMs = jitterMs,
                    downloadMbps = downloadMbps,
                    uploadMbps = uploadMbps
                )
            )
            val (exitIp, country, isp) = fetchGeoIp(viaVpn, httpPort)

            val result = SpeedTestResult(
                id = UUID.randomUUID().toString(),
                timestamp = java.time.Instant.now().toString(),
                viaVpn = viaVpn,
                profileName = if (viaVpn) profileName else "Direct ISP",
                pingMs = round1(pingMs),
                jitterMs = round1(jitterMs),
                downloadMbps = round2(downloadMbps),
                uploadMbps = round2(uploadMbps),
                exitIp = exitIp,
                country = country,
                isp = isp
            )

            onProgress(
                SpeedTestProgress(
                    stage = "done",
                    progressPct = 100,
                    pingMs = result.pingMs,
                    jitterMs = result.jitterMs,
                    downloadMbps = result.downloadMbps,
                    uploadMbps = result.uploadMbps
                )
            )
            result
        }
    }

    private fun elapsedMs(startNs: Long): Long = (System.nanoTime() - startNs) / 1_000_000L

    private fun rollingMbps(window: ArrayDeque<Pair<Long, Long>>, nowNs: Long, totalBytes: Long): Double {
        window.addLast(nowNs to totalBytes)
        while (window.size > 2 && (nowNs - window.first().first) > 900_000_000L) {
            window.removeFirst()
        }
        if (window.size >= 2) {
            val (t0, b0) = window.first()
            val (t1, b1) = window.last()
            val dt = (t1 - t0) / 1_000_000_000.0
            if (dt >= 0.12) {
                return ((b1 - b0).coerceAtLeast(0L) * 8.0) / (dt * 1_000_000.0)
            }
        }
        return 0.0
    }

    private fun calcJitter(samples: List<Double>): Double {
        if (samples.size < 2) return 0.0
        var sum = 0.0
        for (i in 1 until samples.size) {
            sum += abs(samples[i] - samples[i - 1])
        }
        return sum / (samples.size - 1)
    }

    private fun round1(v: Double): Double = (v * 10.0).roundToLong() / 10.0
    private fun round2(v: Double): Double = (v * 100.0).roundToLong() / 100.0
}
