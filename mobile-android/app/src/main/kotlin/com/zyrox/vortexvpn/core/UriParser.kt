package com.zyrox.vortexvpn.core

import com.zyrox.vortexvpn.data.ProtocolKind
import com.zyrox.vortexvpn.data.VpnProfile
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put
import java.net.URI
import java.net.URLDecoder
import java.nio.charset.StandardCharsets
import java.util.Base64
import java.util.UUID

object UriParser {
    private val jsonParser = Json { ignoreUnknownKeys = true; isLenient = true }

    fun normalizeVlessFlow(raw: String?): String? {
        val clean = raw?.trim().orEmpty()
        if (clean.isEmpty()) return null
        return when (clean.lowercase()) {
            "none", "null", "0", "false" -> null
            "xtls-rprx-vision", "xtls-rprx-vision-udp443" -> clean
            else -> clean
        }
    }

    fun decodeBase64Flexible(input: String): ByteArray? {
        val clean = input.trim().filterNot { it.isWhitespace() }
        if (clean.isEmpty()) return null
        val padded = when (clean.length % 4) {
            2 -> "$clean=="
            3 -> "$clean="
            else -> clean
        }
        return runCatching { Base64.getDecoder().decode(padded) }
            .recoverCatching { Base64.getUrlDecoder().decode(padded) }
            .getOrNull()
    }

    fun parseImportText(rawText: String, sourceGroup: String = "Imported"): Result<List<VpnProfile>> {
        val trimmed = rawText.trim()
        if (trimmed.isEmpty()) {
            return Result.failure(IllegalArgumentException("Config input is empty"))
        }

        // 1. Check WireGuard INI .conf
        if (trimmed.contains("[Interface]", ignoreCase = true) && trimmed.contains("[Peer]", ignoreCase = true)) {
            return parseWireGuardConf(trimmed, sourceGroup).map { listOf(it) }
        }

        // 2. Check Raw JSON (full Xray config or single outbound object)
        if (trimmed.startsWith("{") || trimmed.startsWith("[")) {
            val parsedJson = parseRawJsonConfigs(trimmed, sourceGroup)
            if (parsedJson != null && parsedJson.isNotEmpty()) {
                return Result.success(parsedJson)
            }
        }

        // 3. Check Base64 subscription blob containing lines of URIs
        if (!trimmed.contains("://")) {
            decodeBase64Flexible(trimmed)?.let { bytes ->
                val decoded = String(bytes, StandardCharsets.UTF_8)
                if (decoded.contains("://")) {
                    return parseLineByLine(decoded, sourceGroup)
                }
            }
        }

        // 4. Parse line by line URIs
        return parseLineByLine(trimmed, sourceGroup)
    }

    private fun parseLineByLine(text: String, sourceGroup: String): Result<List<VpnProfile>> {
        val profiles = mutableListOf<VpnProfile>()
        val errors = mutableListOf<String>()

        for (rawLine in text.lines()) {
            val line = rawLine.trim()
            if (line.isEmpty() || line.startsWith("#") || line.startsWith("//")) continue
            val res = when {
                line.startsWith("vless://", ignoreCase = true) -> parseVless(line, sourceGroup)
                line.startsWith("vmess://", ignoreCase = true) -> parseVmess(line, sourceGroup)
                line.startsWith("trojan://", ignoreCase = true) -> parseTrojan(line, sourceGroup)
                line.startsWith("ss://", ignoreCase = true) -> parseShadowsocks(line, sourceGroup)
                line.startsWith("wireguard://", ignoreCase = true) || line.startsWith("wg://", ignoreCase = true) ->
                    parseWireGuardUri(line, sourceGroup)
                else -> continue
            }
            res.onSuccess { profiles.add(it) }
                .onFailure { errors.add(it.message ?: "Parse error") }
        }

        return if (profiles.isNotEmpty()) {
            Result.success(profiles)
        } else {
            val msg = errors.firstOrNull()
                ?: "No supported VPN configs found (supports vless://, vmess://, trojan://, ss://, wireguard://, WireGuard .conf, Xray JSON)"
            Result.failure(IllegalArgumentException(msg))
        }
    }

    private fun parseRawJsonConfigs(text: String, sourceGroup: String): List<VpnProfile>? {
        val root = runCatching { jsonParser.parseToJsonElement(text) }.getOrNull() ?: return null
        val list = mutableListOf<VpnProfile>()
        if (root is JsonObject) {
            val outbounds = root["outbounds"] as? JsonArray
            if (outbounds != null) {
                for ((idx, el) in outbounds.withIndex()) {
                    val ob = el as? JsonObject ?: continue
                    val proto = ob["protocol"]?.jsonPrimitive?.contentOrNull?.lowercase() ?: continue
                    if (proto in setOf("freedom", "blackhole", "dns", "loopback")) continue
                    list.add(profileFromXrayOutbound(ob, "Xray Node ${idx + 1}", text, sourceGroup))
                }
            } else if (root["protocol"] != null) {
                list.add(profileFromXrayOutbound(root, "Custom Xray Node", text, sourceGroup))
            }
        }
        return list.takeIf { it.isNotEmpty() }
    }

    private fun profileFromXrayOutbound(
        ob: JsonObject,
        defaultName: String,
        rawUri: String,
        sourceGroup: String
    ): VpnProfile {
        val protoStr = ob["protocol"]?.jsonPrimitive?.contentOrNull?.lowercase().orEmpty()
        val protocol = when (protoStr) {
            "vless" -> ProtocolKind.VLESS
            "vmess" -> ProtocolKind.VMESS
            "trojan" -> ProtocolKind.TROJAN
            "shadowsocks" -> ProtocolKind.SHADOWSOCKS
            "wireguard" -> ProtocolKind.WIREGUARD
            else -> ProtocolKind.CUSTOM_RAW
        }
        val (server, port) = extractServerPort(ob, protocol)
        val stream = ob["streamSettings"] as? JsonObject
        val transport = stream?.get("network")?.jsonPrimitive?.contentOrNull
        val tls = stream?.get("tlsSettings") as? JsonObject
        val reality = stream?.get("realitySettings") as? JsonObject
        val sni = tls?.get("serverName")?.jsonPrimitive?.contentOrNull
            ?: reality?.get("serverName")?.jsonPrimitive?.contentOrNull
        val fp = tls?.get("fingerprint")?.jsonPrimitive?.contentOrNull
            ?: reality?.get("fingerprint")?.jsonPrimitive?.contentOrNull
        val allowInsecure = tls?.get("allowInsecure")?.jsonPrimitive?.contentOrNull?.toBooleanStrictOrNull() ?: false
        val name = ob["tag"]?.jsonPrimitive?.contentOrNull?.takeIf { it.isNotBlank() && it != "proxy" } ?: defaultName

        return VpnProfile(
            id = UUID.randomUUID().toString(),
            name = name,
            protocol = protocol,
            server = server,
            port = port,
            rawUri = rawUri,
            outboundJson = ob.toString(),
            sni = sni,
            transport = transport,
            utlsFingerprint = fp,
            allowInsecure = allowInsecure,
            sourceGroup = sourceGroup,
            createdAt = java.time.Instant.now().toString()
        )
    }

    private fun extractServerPort(ob: JsonObject, protocol: ProtocolKind): Pair<String, Int> {
        val settings = ob["settings"] as? JsonObject ?: return "custom" to 443
        return when (protocol) {
            ProtocolKind.VLESS, ProtocolKind.VMESS -> {
                val first = (settings["vnext"] as? JsonArray)?.firstOrNull() as? JsonObject
                val addr = first?.get("address")?.jsonPrimitive?.contentOrNull ?: "custom"
                val port = first?.get("port")?.jsonPrimitive?.intOrNull ?: 443
                addr to port
            }
            ProtocolKind.TROJAN, ProtocolKind.SHADOWSOCKS -> {
                val first = (settings["servers"] as? JsonArray)?.firstOrNull() as? JsonObject
                val addr = first?.get("address")?.jsonPrimitive?.contentOrNull ?: "custom"
                val port = first?.get("port")?.jsonPrimitive?.intOrNull ?: 443
                addr to port
            }
            ProtocolKind.WIREGUARD -> {
                val first = (settings["peers"] as? JsonArray)?.firstOrNull() as? JsonObject
                val ep = first?.get("endpoint")?.jsonPrimitive?.contentOrNull ?: "custom:51820"
                splitHostPort(ep, 51820)
            }
            ProtocolKind.CUSTOM_RAW -> "custom" to 443
        }
    }

    private fun parseVless(uriStr: String, sourceGroup: String): Result<VpnProfile> = runCatching {
        val uri = parseSafeUri(uriStr)
        val uuid = percentDecode(uri.rawUserInfo ?: "")
            .takeIf { it.isNotBlank() } ?: error("VLESS URI missing UUID")
        val server = cleanHost(uri.host) ?: error("VLESS URI missing server host")
        val port = if (uri.port > 0) uri.port else 443
        val q = queryMap(uri.rawQuery)
        val name = decodeFragment(uri.rawFragment, "VLESS $server:$port")

        val security = q["security"]?.lowercase() ?: if (q.containsKey("sni")) "tls" else "none"
        val sni = q["sni"]?.takeIf { it.isNotBlank() }
        val fp = q["fp"]?.takeIf { it.isNotBlank() } ?: "chrome"
        val alpn = q["alpn"]?.takeIf { it.isNotBlank() }
        val allowInsecure = q["allowinsecure"] in setOf("1", "true") || q["insecure"] in setOf("1", "true")
        val pbk = q["pbk"]?.takeIf { it.isNotBlank() }
        val sid = q["sid"]?.takeIf { it.isNotBlank() }
        val encryption = q["encryption"]?.takeIf { it.isNotBlank() } ?: "none"
        val transportKind = (q["type"] ?: q["net"] ?: "tcp").lowercase()
        val hostHdr = q["host"]?.takeIf { it.isNotBlank() }
        val rawPath = q["path"]?.takeIf { it.isNotBlank() }
        val svc = q["servicename"]?.takeIf { it.isNotBlank() }
        val mode = q["mode"]?.takeIf { it.isNotBlank() }
        val flow = normalizeVlessFlow(q["flow"])

        val outbound = buildJsonObject {
            put("tag", "proxy")
            put("protocol", "vless")
            put("settings", buildJsonObject {
                put("vnext", buildJsonArray {
                    add(buildJsonObject {
                        put("address", server)
                        put("port", port)
                        put("users", buildJsonArray {
                            add(buildJsonObject {
                                put("id", uuid)
                                put("encryption", encryption)
                                if (flow != null) put("flow", flow)
                            })
                        })
                    })
                })
            })
            put("streamSettings", buildXrayStreamSettings(
                network = transportKind,
                security = security,
                sni = sni,
                fp = fp,
                alpn = alpn,
                allowInsecure = allowInsecure,
                pbk = pbk,
                sid = sid,
                hostHeader = hostHdr,
                path = rawPath ?: svc,
                mode = mode
            ))
        }

        VpnProfile(
            id = UUID.randomUUID().toString(),
            name = name,
            protocol = ProtocolKind.VLESS,
            server = server,
            port = port,
            rawUri = uriStr,
            outboundJson = outbound.toString(),
            sni = sni,
            hostHeader = hostHdr,
            path = rawPath ?: svc,
            transport = transportKind,
            utlsFingerprint = fp,
            allowInsecure = allowInsecure,
            sourceGroup = sourceGroup,
            createdAt = java.time.Instant.now().toString()
        )
    }

    private fun parseVmess(uriStr: String, sourceGroup: String): Result<VpnProfile> = runCatching {
        val body = uriStr.trim().substringAfter("://")
        val bytes = decodeBase64Flexible(body) ?: error("Invalid VMess base64 payload")
        val obj = jsonParser.parseToJsonElement(String(bytes, StandardCharsets.UTF_8)).jsonObject

        val server = obj["add"]?.jsonPrimitive?.contentOrNull?.trim()
            ?.takeIf { it.isNotEmpty() } ?: error("VMess JSON missing 'add'")
        val port = obj["port"]?.jsonPrimitive?.intOrNull
            ?: obj["port"]?.jsonPrimitive?.contentOrNull?.toIntOrNull()
            ?: error("VMess JSON missing valid 'port'")
        val uuid = obj["id"]?.jsonPrimitive?.contentOrNull?.trim()
            ?.takeIf { it.isNotEmpty() } ?: error("VMess JSON missing 'id'")
        val aid = obj["aid"]?.jsonPrimitive?.intOrNull
            ?: obj["aid"]?.jsonPrimitive?.contentOrNull?.toIntOrNull()
            ?: 0
        val scy = obj["scy"]?.jsonPrimitive?.contentOrNull?.takeIf { it.isNotBlank() } ?: "auto"
        val net = obj["net"]?.jsonPrimitive?.contentOrNull?.lowercase()?.takeIf { it.isNotBlank() } ?: "tcp"
        val host = obj["host"]?.jsonPrimitive?.contentOrNull?.trim()?.takeIf { it.isNotEmpty() }
        val path = obj["path"]?.jsonPrimitive?.contentOrNull?.trim()?.takeIf { it.isNotEmpty() }
        val tlsRaw = obj["tls"]?.jsonPrimitive?.contentOrNull?.lowercase() ?: ""
        val security = if (tlsRaw == "tls") "tls" else "none"
        val sni = obj["sni"]?.jsonPrimitive?.contentOrNull?.trim()?.takeIf { it.isNotEmpty() } ?: host
        val fp = obj["fp"]?.jsonPrimitive?.contentOrNull?.trim()?.takeIf { it.isNotEmpty() } ?: "chrome"
        val alpn = obj["alpn"]?.jsonPrimitive?.contentOrNull?.trim()?.takeIf { it.isNotEmpty() }
        val allowInsecure = obj["skip-cert-verify"]?.jsonPrimitive?.contentOrNull?.toBooleanStrictOrNull() == true ||
            obj["allowInsecure"]?.jsonPrimitive?.contentOrNull?.toBooleanStrictOrNull() == true
        val name = obj["ps"]?.jsonPrimitive?.contentOrNull?.trim()?.takeIf { it.isNotEmpty() }
            ?: "VMess $server:$port"

        val outbound = buildJsonObject {
            put("tag", "proxy")
            put("protocol", "vmess")
            put("settings", buildJsonObject {
                put("vnext", buildJsonArray {
                    add(buildJsonObject {
                        put("address", server)
                        put("port", port)
                        put("users", buildJsonArray {
                            add(buildJsonObject {
                                put("id", uuid)
                                put("alterId", aid)
                                put("security", scy)
                            })
                        })
                    })
                })
            })
            put("streamSettings", buildXrayStreamSettings(
                network = net,
                security = security,
                sni = sni,
                fp = fp,
                alpn = alpn,
                allowInsecure = allowInsecure,
                pbk = null,
                sid = null,
                hostHeader = host,
                path = path,
                mode = obj["type"]?.jsonPrimitive?.contentOrNull
            ))
        }

        VpnProfile(
            id = UUID.randomUUID().toString(),
            name = name,
            protocol = ProtocolKind.VMESS,
            server = server,
            port = port,
            rawUri = uriStr,
            outboundJson = outbound.toString(),
            sni = sni,
            hostHeader = host,
            path = path,
            transport = net,
            utlsFingerprint = fp,
            allowInsecure = allowInsecure,
            sourceGroup = sourceGroup,
            createdAt = java.time.Instant.now().toString()
        )
    }

    private fun parseTrojan(uriStr: String, sourceGroup: String): Result<VpnProfile> = runCatching {
        val uri = parseSafeUri(uriStr)
        val password = percentDecode(uri.rawUserInfo ?: "")
            .takeIf { it.isNotBlank() } ?: error("Trojan URI missing password")
        val server = cleanHost(uri.host) ?: error("Trojan URI missing server")
        val port = if (uri.port > 0) uri.port else 443
        val q = queryMap(uri.rawQuery)
        val name = decodeFragment(uri.rawFragment, "Trojan $server:$port")
        val security = q["security"]?.lowercase() ?: "tls"
        val sni = q["sni"]?.takeIf { it.isNotBlank() } ?: q["peer"]?.takeIf { it.isNotBlank() }
        val fp = q["fp"]?.takeIf { it.isNotBlank() } ?: "chrome"
        val alpn = q["alpn"]?.takeIf { it.isNotBlank() }
        val allowInsecure = q["allowinsecure"] in setOf("1", "true") || q["insecure"] in setOf("1", "true")
        val transportKind = (q["type"] ?: "tcp").lowercase()
        val hostHdr = q["host"]?.takeIf { it.isNotBlank() }
        val rawPath = q["path"]?.takeIf { it.isNotBlank() } ?: q["servicename"]?.takeIf { it.isNotBlank() }

        val outbound = buildJsonObject {
            put("tag", "proxy")
            put("protocol", "trojan")
            put("settings", buildJsonObject {
                put("servers", buildJsonArray {
                    add(buildJsonObject {
                        put("address", server)
                        put("port", port)
                        put("password", password)
                    })
                })
            })
            put("streamSettings", buildXrayStreamSettings(
                network = transportKind,
                security = security,
                sni = sni,
                fp = fp,
                alpn = alpn,
                allowInsecure = allowInsecure,
                pbk = q["pbk"],
                sid = q["sid"],
                hostHeader = hostHdr,
                path = rawPath,
                mode = q["mode"]
            ))
        }

        VpnProfile(
            id = UUID.randomUUID().toString(),
            name = name,
            protocol = ProtocolKind.TROJAN,
            server = server,
            port = port,
            rawUri = uriStr,
            outboundJson = outbound.toString(),
            sni = sni,
            hostHeader = hostHdr,
            path = rawPath,
            transport = transportKind,
            utlsFingerprint = fp,
            allowInsecure = allowInsecure,
            sourceGroup = sourceGroup,
            createdAt = java.time.Instant.now().toString()
        )
    }

    private fun parseShadowsocks(uriStr: String, sourceGroup: String): Result<VpnProfile> = runCatching {
        val noPrefix = uriStr.trim().substringAfter("://")
        val fragSplit = noPrefix.split("#", limit = 2)
        val mainAndQuery = fragSplit[0]
        val frag = fragSplit.getOrNull(1)

        val resolvedStr = if (mainAndQuery.contains("@")) {
            val parts = mainAndQuery.split("@", limit = 2)
            val userPart = parts[0]
            val userResolved = if (!userPart.contains(":")) {
                decodeBase64Flexible(userPart)?.let { String(it, StandardCharsets.UTF_8) } ?: userPart
            } else userPart
            "ss://$userResolved@${parts[1]}" + (frag?.let { "#$it" } ?: "")
        } else {
            val baseOnly = mainAndQuery.substringBefore("?")
            val decoded = decodeBase64Flexible(baseOnly)?.let { String(it, StandardCharsets.UTF_8) }
                ?: error("Invalid Shadowsocks base64 URI")
            "ss://$decoded" + (frag?.let { "#$it" } ?: "")
        }

        val uri = parseSafeUri(resolvedStr)
        val userInfo = percentDecode(uri.rawUserInfo ?: "")
        val method = userInfo.substringBefore(":")
        val password = userInfo.substringAfter(":", "")
        if (method.isEmpty()) error("Shadowsocks URI missing cipher method")
        val server = cleanHost(uri.host) ?: error("Shadowsocks URI missing server")
        val port = if (uri.port > 0) uri.port else 8388
        val name = decodeFragment(uri.rawFragment, "SS $server:$port")

        val outbound = buildJsonObject {
            put("tag", "proxy")
            put("protocol", "shadowsocks")
            put("settings", buildJsonObject {
                put("servers", buildJsonArray {
                    add(buildJsonObject {
                        put("address", server)
                        put("port", port)
                        put("method", method)
                        put("password", password)
                    })
                })
            })
            put("streamSettings", buildJsonObject {
                put("network", "tcp")
            })
        }

        VpnProfile(
            id = UUID.randomUUID().toString(),
            name = name,
            protocol = ProtocolKind.SHADOWSOCKS,
            server = server,
            port = port,
            rawUri = uriStr,
            outboundJson = outbound.toString(),
            transport = "tcp",
            sourceGroup = sourceGroup,
            createdAt = java.time.Instant.now().toString()
        )
    }

    private fun parseWireGuardUri(uriStr: String, sourceGroup: String): Result<VpnProfile> = runCatching {
        val normalized = if (uriStr.startsWith("wg://", ignoreCase = true)) {
            "wireguard://${uriStr.substring(5)}"
        } else uriStr
        val uri = parseSafeUri(normalized)
        val privKey = percentDecode(uri.rawUserInfo ?: "").takeIf { it.isNotBlank() }
            ?: error("WireGuard URI missing private key")
        val server = cleanHost(uri.host) ?: error("WireGuard URI missing endpoint")
        val port = if (uri.port > 0) uri.port else 51820
        val q = queryMap(uri.rawQuery)
        val pubKey = q["publickey"] ?: error("WireGuard URI missing publickey")
        val psk = q["presharedkey"]
        val addresses = (q["address"] ?: "10.0.0.2/32")
            .split(",").map { it.trim() }.filter { it.isNotEmpty() }
        val mtu = q["mtu"]?.toIntOrNull() ?: 1420
        val reserved = q["reserved"]?.split(",")?.mapNotNull { it.trim().toIntOrNull() }
        val name = decodeFragment(uri.rawFragment, "WireGuard $server:$port")

        buildWireGuardProfile(
            name = name,
            server = server,
            port = port,
            privKey = privKey,
            pubKey = pubKey,
            psk = psk,
            addresses = addresses,
            mtu = mtu,
            reserved = reserved,
            rawUri = uriStr,
            sourceGroup = sourceGroup
        )
    }

    fun parseWireGuardConf(text: String, sourceGroup: String): Result<VpnProfile> = runCatching {
        var privKey = ""
        var addresses = listOf("10.0.0.2/32")
        var pubKey = ""
        var psk: String? = null
        var endpoint = ""
        var mtu = 1420

        for (rawLine in text.lines()) {
            val line = rawLine.substringBefore("#").trim()
            if (line.isEmpty() || line.startsWith("[")) continue
            val idx = line.indexOf('=')
            if (idx <= 0) continue
            val k = line.substring(0, idx).trim().lowercase()
            val v = line.substring(idx + 1).trim()
            when (k) {
                "privatekey" -> privKey = v
                "address" -> addresses = v.split(",").map { it.trim() }.filter { it.isNotEmpty() }
                "publickey" -> pubKey = v
                "presharedkey" -> psk = v.takeIf { it.isNotEmpty() }
                "endpoint" -> endpoint = v
                "mtu" -> mtu = v.toIntOrNull() ?: 1420
            }
        }
        if (privKey.isEmpty() || pubKey.isEmpty() || endpoint.isEmpty()) {
            error("WireGuard config missing PrivateKey, PublicKey, or Endpoint")
        }
        val (server, port) = splitHostPort(endpoint, 51820)
        buildWireGuardProfile(
            name = "WireGuard $server",
            server = server,
            port = port,
            privKey = privKey,
            pubKey = pubKey,
            psk = psk,
            addresses = addresses,
            mtu = mtu,
            reserved = null,
            rawUri = text,
            sourceGroup = sourceGroup
        )
    }

    private fun buildWireGuardProfile(
        name: String,
        server: String,
        port: Int,
        privKey: String,
        pubKey: String,
        psk: String?,
        addresses: List<String>,
        mtu: Int,
        reserved: List<Int>?,
        rawUri: String,
        sourceGroup: String
    ): VpnProfile {
        val outbound = buildJsonObject {
            put("tag", "proxy")
            put("protocol", "wireguard")
            put("settings", buildJsonObject {
                put("secretKey", privKey)
                put("address", buildJsonArray { addresses.forEach { add(JsonPrimitive(it)) } })
                put("mtu", mtu)
                if (!reserved.isNullOrEmpty()) {
                    put("reserved", buildJsonArray { reserved.forEach { add(JsonPrimitive(it)) } })
                }
                put("peers", buildJsonArray {
                    add(buildJsonObject {
                        put("endpoint", "$server:$port")
                        put("publicKey", pubKey)
                        if (!psk.isNullOrBlank()) put("preSharedKey", psk)
                        put("allowedIPs", buildJsonArray {
                            add(JsonPrimitive("0.0.0.0/0"))
                            add(JsonPrimitive("::/0"))
                        })
                        put("keepAlive", 25)
                    })
                })
            })
        }
        return VpnProfile(
            id = UUID.randomUUID().toString(),
            name = name,
            protocol = ProtocolKind.WIREGUARD,
            server = server,
            port = port,
            rawUri = rawUri,
            outboundJson = outbound.toString(),
            transport = "udp",
            sourceGroup = sourceGroup,
            createdAt = java.time.Instant.now().toString()
        )
    }

    fun buildXrayStreamSettings(
        network: String,
        security: String,
        sni: String?,
        fp: String?,
        alpn: String?,
        allowInsecure: Boolean,
        pbk: String?,
        sid: String?,
        hostHeader: String?,
        path: String?,
        mode: String?
    ): JsonObject = buildJsonObject {
        val net = when (network.lowercase()) {
            "websocket" -> "ws"
            "splithttp" -> "xhttp"
            "h2" -> "http"
            else -> network.lowercase().ifBlank { "tcp" }
        }
        put("network", net)

        when {
            security == "reality" || !pbk.isNullOrBlank() -> {
                put("security", "reality")
                put("realitySettings", buildJsonObject {
                    put("show", false)
                    put("fingerprint", fp ?: "chrome")
                    if (!sni.isNullOrBlank()) put("serverName", sni)
                    if (!pbk.isNullOrBlank()) put("publicKey", pbk)
                    if (!sid.isNullOrBlank()) put("shortId", sid)
                })
            }
            security == "tls" -> {
                put("security", "tls")
                put("tlsSettings", buildJsonObject {
                    if (!sni.isNullOrBlank()) put("serverName", sni)
                    put("allowInsecure", allowInsecure)
                    if (!fp.isNullOrBlank() && fp != "none") put("fingerprint", fp)
                    if (!alpn.isNullOrBlank()) {
                        put("alpn", buildJsonArray {
                            alpn.split(",").map { it.trim() }.filter { it.isNotEmpty() }.forEach {
                                add(JsonPrimitive(it))
                            }
                        })
                    }
                })
            }
            else -> put("security", "none")
        }

        when (net) {
            "ws" -> {
                // Strip ?ed= early data from path so Xray WebSocket path stays valid while clean
                val cleanPath = stripEarlyDataParam(path) ?: "/"
                put("wsSettings", buildJsonObject {
                    put("path", cleanPath)
                    if (!hostHeader.isNullOrBlank()) put("host", hostHeader)
                })
            }
            "httpupgrade" -> {
                put("httpupgradeSettings", buildJsonObject {
                    put("path", stripEarlyDataParam(path) ?: "/")
                    if (!hostHeader.isNullOrBlank()) put("host", hostHeader)
                })
            }
            "xhttp" -> {
                put("xhttpSettings", buildJsonObject {
                    put("path", stripEarlyDataParam(path) ?: "/")
                    if (!hostHeader.isNullOrBlank()) put("host", hostHeader)
                    if (!mode.isNullOrBlank()) put("mode", mode)
                })
            }
            "grpc" -> {
                put("grpcSettings", buildJsonObject {
                    put("serviceName", path?.trimStart('/') ?: "")
                    if (mode == "multi") put("multiMode", true)
                })
            }
            "http" -> {
                put("httpSettings", buildJsonObject {
                    put("path", path ?: "/")
                    if (!hostHeader.isNullOrBlank()) {
                        put("host", buildJsonArray { add(JsonPrimitive(hostHeader)) })
                    }
                })
            }
        }
    }

    internal fun stripEarlyDataParam(path: String?): String? {
        val raw = path?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        val qIdx = raw.indexOf('?')
        if (qIdx < 0) return raw
        val base = raw.substring(0, qIdx).ifEmpty { "/" }
        val query = raw.substring(qIdx + 1)
        val kept = query.split("&").filter { param ->
            !param.lowercase().startsWith("ed=") && param.isNotEmpty()
        }
        return if (kept.isEmpty()) base else "$base?${kept.joinToString("&")}"
    }

    private fun parseSafeUri(raw: String): URI {
        val safe = raw.trim().replace(" ", "%20")
        return URI(safe)
    }

    private fun cleanHost(host: String?): String? =
        host?.trim()?.trimStart('[')?.trimEnd(']')?.takeIf { it.isNotEmpty() }

    private fun percentDecode(s: String): String =
        runCatching { URLDecoder.decode(s.replace("+", "%2B"), "UTF-8") }.getOrDefault(s)

    private fun decodeFragment(rawFrag: String?, fallback: String): String {
        if (rawFrag.isNullOrBlank()) return fallback
        return percentDecode(rawFrag).trim().ifEmpty { fallback }
    }

    private fun queryMap(rawQuery: String?): Map<String, String> {
        if (rawQuery.isNullOrBlank()) return emptyMap()
        val map = linkedMapOf<String, String>()
        for (pair in rawQuery.split("&")) {
            if (pair.isEmpty()) continue
            val idx = pair.indexOf('=')
            val k = if (idx >= 0) percentDecode(pair.substring(0, idx)).lowercase() else percentDecode(pair).lowercase()
            val v = if (idx >= 0) percentDecode(pair.substring(idx + 1)) else ""
            map[k] = v
        }
        return map
    }

    private fun splitHostPort(endpoint: String, defaultPort: Int): Pair<String, Int> {
        val ep = endpoint.trim()
        if (ep.startsWith("[")) {
            val endBracket = ep.indexOf(']')
            if (endBracket > 0) {
                val host = ep.substring(1, endBracket)
                val port = ep.substring(endBracket + 1).removePrefix(":").toIntOrNull() ?: defaultPort
                return host to port
            }
        }
        val colon = ep.lastIndexOf(':')
        return if (colon > 0) {
            val host = ep.substring(0, colon)
            val port = ep.substring(colon + 1).toIntOrNull() ?: defaultPort
            host to port
        } else {
            ep to defaultPort
        }
    }
}
