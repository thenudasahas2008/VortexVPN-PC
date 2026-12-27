package com.zyrox.vortexvpn.core

import com.zyrox.vortexvpn.data.AppSettings
import com.zyrox.vortexvpn.data.ProtocolKind
import com.zyrox.vortexvpn.data.VpnProfile
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

object XrayConfigBuilder {
    private val json = Json { prettyPrint = true; ignoreUnknownKeys = true; isLenient = true }

    fun normalizeDomains(rawList: List<String>): List<String> {
        val out = LinkedHashSet<String>()
        for (raw in rawList) {
            var s = raw.trim().lowercase()
            if (s.isEmpty()) continue
            s = s.removePrefix("https://").removePrefix("http://")
            s = s.substringBefore("/").substringBefore(":")
            s = s.removePrefix("*.").trim('.')
            if (s.contains('.')) out.add(s)
        }
        return out.toList()
    }

    fun applyOverrides(profile: VpnProfile, settings: AppSettings): JsonObject {
        val base = runCatching {
            json.parseToJsonElement(profile.outboundJson).jsonObject
        }.getOrElse {
            return buildJsonObject { put("tag", "proxy"); put("protocol", "freedom") }
        }

        val rootMap = base.toMutableMap()
        rootMap["tag"] = JsonPrimitive("proxy")

        val srvTrim = profile.server.trim()
        val settingsObj = (rootMap["settings"] as? JsonObject)?.toMutableMap()

        if (profile.protocol == ProtocolKind.WIREGUARD && settingsObj != null) {
            val peers = (settingsObj["peers"] as? JsonArray)?.mapIndexed { idx, el ->
                if (idx == 0 && el is JsonObject && srvTrim.isNotEmpty() && profile.port > 0) {
                    val pm = el.toMutableMap()
                    pm["endpoint"] = JsonPrimitive("$srvTrim:${profile.port}")
                    JsonObject(pm)
                } else el
            }
            if (peers != null) settingsObj["peers"] = JsonArray(peers)
            rootMap["settings"] = JsonObject(settingsObj)
            return JsonObject(rootMap)
        }

        // Update server/port and strip invalid VLESS flow=none even on saved profiles
        if (settingsObj != null) {
            when (profile.protocol) {
                ProtocolKind.VLESS, ProtocolKind.VMESS -> {
                    val vnext = (settingsObj["vnext"] as? JsonArray)?.mapIndexed { idx, el ->
                        if (idx == 0 && el is JsonObject) {
                            val nm = el.toMutableMap()
                            if (srvTrim.isNotEmpty() && srvTrim != "custom") nm["address"] = JsonPrimitive(srvTrim)
                            if (profile.port > 0) nm["port"] = JsonPrimitive(profile.port)
                            if (profile.protocol == ProtocolKind.VLESS) {
                                val users = (nm["users"] as? JsonArray)?.mapIndexed { uIdx, uEl ->
                                    if (uIdx == 0 && uEl is JsonObject) {
                                        val um = uEl.toMutableMap()
                                        if (um["encryption"] == null) um["encryption"] = JsonPrimitive("none")
                                        val rawFlow = um["flow"]?.jsonPrimitive?.contentOrNull
                                        val cleanFlow = UriParser.normalizeVlessFlow(rawFlow)
                                        if (cleanFlow != null) um["flow"] = JsonPrimitive(cleanFlow) else um.remove("flow")
                                        JsonObject(um)
                                    } else uEl
                                }
                                if (users != null) nm["users"] = JsonArray(users)
                            }
                            JsonObject(nm)
                        } else el
                    }
                    if (vnext != null) settingsObj["vnext"] = JsonArray(vnext)
                }
                ProtocolKind.TROJAN, ProtocolKind.SHADOWSOCKS -> {
                    val servers = (settingsObj["servers"] as? JsonArray)?.mapIndexed { idx, el ->
                        if (idx == 0 && el is JsonObject) {
                            val sm = el.toMutableMap()
                            if (srvTrim.isNotEmpty() && srvTrim != "custom") sm["address"] = JsonPrimitive(srvTrim)
                            if (profile.port > 0) sm["port"] = JsonPrimitive(profile.port)
                            JsonObject(sm)
                        } else el
                    }
                    if (servers != null) settingsObj["servers"] = JsonArray(servers)
                }
                else -> {}
            }
            rootMap["settings"] = JsonObject(settingsObj)
        }

        // Apply TLS/Reality/Transport overrides
        val existingStream = (rootMap["streamSettings"] as? JsonObject)?.toMutableMap() ?: mutableMapOf()
        val existingSec = existingStream["security"]?.jsonPrimitive?.contentOrNull ?: "none"
        val isReality = existingSec == "reality" || existingStream.containsKey("realitySettings")
        val existingTls = (existingStream["tlsSettings"] as? JsonObject)?.toMutableMap()

        val overrideSni = profile.sni?.trim()?.takeIf { it.isNotEmpty() }
        val fp = profile.utlsFingerprint?.trim()?.takeIf { it.isNotEmpty() }

        if (isReality) {
            val rm = (existingStream["realitySettings"] as? JsonObject)?.toMutableMap() ?: mutableMapOf()
            if (overrideSni != null) rm["serverName"] = JsonPrimitive(overrideSni)
            if (fp != null && fp != "none") rm["fingerprint"] = JsonPrimitive(fp)
            existingStream["realitySettings"] = JsonObject(rm)
        } else if (existingSec == "tls" || overrideSni != null || existingTls != null) {
            val tm = existingTls ?: mutableMapOf()
            if (overrideSni != null) tm["serverName"] = JsonPrimitive(overrideSni)
            val activeSni = tm["serverName"]?.jsonPrimitive?.contentOrNull?.trim().orEmpty()
            val sniMismatch = activeSni.isNotEmpty() && srvTrim.isNotEmpty() && !activeSni.equals(srvTrim, ignoreCase = true)
            val insecure = profile.allowInsecure || (settings.autoSniInsecure && sniMismatch)
            tm["allowInsecure"] = JsonPrimitive(insecure)
            if (fp != null) {
                if (fp == "none") tm.remove("fingerprint") else tm["fingerprint"] = JsonPrimitive(fp)
            }
            existingStream["security"] = JsonPrimitive("tls")
            existingStream["tlsSettings"] = JsonObject(tm)
        }

        val trType = profile.transport?.trim()?.lowercase()
        if (!trType.isNullOrEmpty() && trType in setOf("tcp", "ws", "httpupgrade", "xhttp", "grpc", "http")) {
            existingStream["network"] = JsonPrimitive(trType)
            when (trType) {
                "ws" -> {
                    val wm = (existingStream["wsSettings"] as? JsonObject)?.toMutableMap() ?: mutableMapOf()
                    UriParser.stripEarlyDataParam(profile.path)?.let { wm["path"] = JsonPrimitive(it) }
                    if (!wm.containsKey("path")) wm["path"] = JsonPrimitive("/")
                    profile.hostHeader?.trim()?.takeIf { it.isNotEmpty() }?.let { wm["host"] = JsonPrimitive(it) }
                    existingStream["wsSettings"] = JsonObject(wm)
                }
                "httpupgrade" -> {
                    val hm = (existingStream["httpupgradeSettings"] as? JsonObject)?.toMutableMap() ?: mutableMapOf()
                    UriParser.stripEarlyDataParam(profile.path)?.let { hm["path"] = JsonPrimitive(it) }
                    profile.hostHeader?.trim()?.takeIf { it.isNotEmpty() }?.let { hm["host"] = JsonPrimitive(it) }
                    existingStream["httpupgradeSettings"] = JsonObject(hm)
                }
                "xhttp" -> {
                    val xm = (existingStream["xhttpSettings"] as? JsonObject)?.toMutableMap() ?: mutableMapOf()
                    UriParser.stripEarlyDataParam(profile.path)?.let { xm["path"] = JsonPrimitive(it) }
                    profile.hostHeader?.trim()?.takeIf { it.isNotEmpty() }?.let { xm["host"] = JsonPrimitive(it) }
                    existingStream["xhttpSettings"] = JsonObject(xm)
                }
                "grpc" -> {
                    val gm = (existingStream["grpcSettings"] as? JsonObject)?.toMutableMap() ?: mutableMapOf()
                    profile.path?.trim()?.takeIf { it.isNotEmpty() }?.let {
                        gm["serviceName"] = JsonPrimitive(it.trimStart('/'))
                    }
                    existingStream["grpcSettings"] = JsonObject(gm)
                }
                "http" -> {
                    val hm = (existingStream["httpSettings"] as? JsonObject)?.toMutableMap() ?: mutableMapOf()
                    profile.path?.trim()?.takeIf { it.isNotEmpty() }?.let { hm["path"] = JsonPrimitive(it) }
                    profile.hostHeader?.trim()?.takeIf { it.isNotEmpty() }?.let {
                        hm["host"] = buildJsonArray { add(JsonPrimitive(it)) }
                    }
                    existingStream["httpSettings"] = JsonObject(hm)
                }
            }
        }

        // Socket optimization: TCP KeepAlive + optional TLS Fragment dialer
        val sockopt = (existingStream["sockopt"] as? JsonObject)?.toMutableMap() ?: mutableMapOf()
        sockopt["tcpKeepAliveInterval"] = JsonPrimitive(settings.tcpKeepAliveSecs.coerceAtLeast(10))
        sockopt["tcpNoDelay"] = JsonPrimitive(true)
        if (settings.tlsFragment && !isReality) {
            sockopt["dialerProxy"] = JsonPrimitive("fragment")
        } else {
            sockopt.remove("dialerProxy")
        }
        existingStream["sockopt"] = JsonObject(sockopt)
        rootMap["streamSettings"] = JsonObject(existingStream)

        // Optional Mux (only when no VLESS flow is present)
        val hasVlessFlow = profile.protocol == ProtocolKind.VLESS &&
            profile.outboundJson.contains("xtls-rprx-vision", ignoreCase = true)
        if (settings.enableMux && !hasVlessFlow && profile.protocol != ProtocolKind.WIREGUARD) {
            rootMap["mux"] = buildJsonObject {
                put("enabled", true)
                put("concurrency", 4)
            }
        } else {
            rootMap.remove("mux")
        }

        return JsonObject(rootMap)
    }

    fun buildConfig(profile: VpnProfile, settings: AppSettings): String {
        val primaryDns = when (settings.dnsPreset) {
            com.zyrox.vortexvpn.data.DnsPreset.CUSTOM ->
                settings.customDns.trim().takeIf { it.isNotEmpty() } ?: "1.1.1.1"
            else -> settings.dnsPreset.ip
        }
        val priorityDomains = normalizeDomains(settings.priorityVpnDomains)
        val bypassDomains = normalizeDomains(settings.directBypassDomains)
        val proxyOutbound = applyOverrides(profile, settings)

        val inbounds = buildJsonArray {
            // SOCKS5 + UDP inbound connected from hev-socks5-tunnel
            add(buildJsonObject {
                put("tag", "socks-in")
                put("port", settings.socksPort)
                put("listen", "127.0.0.1")
                put("protocol", "socks")
                put("settings", buildJsonObject {
                    put("auth", "noauth")
                    put("udp", true)
                    put("userLevel", 8)
                })
                put("sniffing", buildJsonObject {
                    put("enabled", true)
                    put("destOverride", buildJsonArray {
                        add(JsonPrimitive("http"))
                        add(JsonPrimitive("tls"))
                        add(JsonPrimitive("quic"))
                    })
                    put("routeOnly", false)
                })
            })
            // HTTP inbound used by in-app Speed Test & Site Checker (since app UID bypasses TUN)
            add(buildJsonObject {
                put("tag", "http-in")
                put("port", settings.httpPort)
                put("listen", "127.0.0.1")
                put("protocol", "http")
                put("settings", buildJsonObject { put("userLevel", 8) })
                put("sniffing", buildJsonObject {
                    put("enabled", true)
                    put("destOverride", buildJsonArray {
                        add(JsonPrimitive("http"))
                        add(JsonPrimitive("tls"))
                    })
                })
            })
        }

        val outbounds = buildJsonArray {
            add(proxyOutbound)
            if (settings.tlsFragment) {
                add(buildJsonObject {
                    put("tag", "fragment")
                    put("protocol", "freedom")
                    put("settings", buildJsonObject {
                        put("domainStrategy", "UseIPv4")
                        put("fragment", buildJsonObject {
                            put("packets", "tlshello")
                            put("length", "10-20")
                            put("interval", "10-20")
                        })
                    })
                })
            }
            add(buildJsonObject {
                put("tag", "direct")
                put("protocol", "freedom")
                put("settings", buildJsonObject {
                    put("domainStrategy", if (settings.blockIpv6) "UseIPv4" else "AsIs")
                })
            })
            add(buildJsonObject {
                put("tag", "block")
                put("protocol", "blackhole")
                put("settings", buildJsonObject {
                    put("response", buildJsonObject { put("type", "http") })
                })
            })
        }

        val dnsServers = buildJsonArray {
            if (priorityDomains.isNotEmpty()) {
                add(buildJsonObject {
                    put("address", "1.1.1.1")
                    put("domains", buildJsonArray {
                        priorityDomains.forEach { d -> add(JsonPrimitive("domain:$d")) }
                    })
                })
            }
            add(JsonPrimitive(primaryDns))
            add(JsonPrimitive("8.8.8.8"))
        }

        val rules = buildJsonArray {
            // Reject QUIC UDP:443 so Cloudflare & sites load rapidly over HTTP/2 TCP without stalls
            if (settings.optimizeWebQuic) {
                add(buildJsonObject {
                    put("type", "field")
                    put("network", "udp")
                    put("port", "443")
                    put("outboundTag", "block")
                })
            }
            if (priorityDomains.isNotEmpty()) {
                add(buildJsonObject {
                    put("type", "field")
                    put("domain", buildJsonArray {
                        priorityDomains.forEach { add(JsonPrimitive("domain:$it")) }
                    })
                    put("outboundTag", "proxy")
                })
            }
            if (bypassDomains.isNotEmpty()) {
                add(buildJsonObject {
                    put("type", "field")
                    put("domain", buildJsonArray {
                        bypassDomains.forEach { add(JsonPrimitive("domain:$it")) }
                    })
                    put("outboundTag", "direct")
                })
            }
            add(buildJsonObject {
                put("type", "field")
                put("ip", buildJsonArray { add(JsonPrimitive("geoip:private")) })
                put("outboundTag", "direct")
            })
        }

        val root = buildJsonObject {
            put("log", buildJsonObject { put("loglevel", "warning") })
            put("stats", buildJsonObject {})
            put("policy", buildJsonObject {
                put("levels", buildJsonObject {
                    put("8", buildJsonObject {
                        put("handshake", 4)
                        put("connIdle", 300)
                        put("uplinkOnly", 2)
                        put("downlinkOnly", 2)
                        put("bufferSize", 4096)
                    })
                })
                put("system", buildJsonObject {
                    put("statsOutboundUplink", true)
                    put("statsOutboundDownlink", true)
                })
            })
            put("dns", buildJsonObject {
                put("servers", dnsServers)
                put("queryStrategy", if (settings.blockIpv6) "UseIPv4" else "UseIPv4v6")
            })
            put("inbounds", inbounds)
            put("outbounds", outbounds)
            put("routing", buildJsonObject {
                put("domainStrategy", "IPIfNonMatch")
                put("rules", rules)
            })
        }

        return json.encodeToString(JsonObject.serializer(), root)
    }
}
