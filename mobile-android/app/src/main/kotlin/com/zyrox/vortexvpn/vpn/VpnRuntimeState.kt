package com.zyrox.vortexvpn.vpn

import com.zyrox.vortexvpn.data.SpeedTestProgress
import com.zyrox.vortexvpn.data.SpeedTestResult
import com.zyrox.vortexvpn.data.TelemetrySnapshot
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

data class ThroughputSample(
    val dlMbps: Double,
    val ulMbps: Double
)

object VpnRuntimeState {
    private val _telemetry = MutableStateFlow(TelemetrySnapshot())
    val telemetry: StateFlow<TelemetrySnapshot> = _telemetry.asStateFlow()

    private val _logs = MutableStateFlow<List<String>>(emptyList())
    val logs: StateFlow<List<String>> = _logs.asStateFlow()

    private val _chartSamples = MutableStateFlow(List(60) { ThroughputSample(0.0, 0.0) })
    val chartSamples: StateFlow<List<ThroughputSample>> = _chartSamples.asStateFlow()

    private val _speedTestProgress = MutableStateFlow(SpeedTestProgress())
    val speedTestProgress: StateFlow<SpeedTestProgress> = _speedTestProgress.asStateFlow()

    private val _speedTests = MutableStateFlow<List<SpeedTestResult>>(emptyList())
    val speedTests: StateFlow<List<SpeedTestResult>> = _speedTests.asStateFlow()

    private val timeFmt = SimpleDateFormat("HH:mm:ss", Locale.US)

    fun updateTelemetry(transform: (TelemetrySnapshot) -> TelemetrySnapshot) {
        _telemetry.update(transform)
    }

    fun addLog(message: String) {
        val stamp = synchronized(timeFmt) { timeFmt.format(Date()) }
        val line = "[$stamp] $message"
        _logs.update { current ->
            val next = current + line
            if (next.size > 300) next.drop(next.size - 300) else next
        }
    }

    fun pushChartSample(dlBytesPerSec: Long, ulBytesPerSec: Long) {
        val dlMbps = (dlBytesPerSec * 8.0) / 1_000_000.0
        val ulMbps = (ulBytesPerSec * 8.0) / 1_000_000.0
        _chartSamples.update { current ->
            (current + ThroughputSample(dlMbps, ulMbps)).takeLast(60)
        }
    }

    fun resetChart() {
        _chartSamples.value = List(60) { ThroughputSample(0.0, 0.0) }
    }

    fun updateSpeedTestProgress(progress: SpeedTestProgress) {
        _speedTestProgress.value = progress
    }

    fun setSpeedTests(list: List<SpeedTestResult>) {
        _speedTests.value = list
    }
}
