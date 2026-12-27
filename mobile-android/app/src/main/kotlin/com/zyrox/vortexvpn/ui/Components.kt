package com.zyrox.vortexvpn.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.PowerSettingsNew
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.zyrox.vortexvpn.data.ConnectionPhase
import com.zyrox.vortexvpn.ui.theme.VortexColors
import com.zyrox.vortexvpn.vpn.ThroughputSample
import java.util.Locale
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.sin

@Composable
fun VortexCard(
    modifier: Modifier = Modifier,
    borderColor: Color = VortexColors.Border,
    content: @Composable () -> Unit
) {
    Card(
        modifier = modifier.fillMaxWidth(),
        shape = RoundedCornerShape(18.dp),
        colors = CardDefaults.cardColors(containerColor = VortexColors.BgCard),
        border = BorderStroke(1.dp, borderColor)
    ) {
        content()
    }
}

@Composable
fun VortexPowerButton(
    phase: ConnectionPhase,
    onClick: () -> Unit,
    modifier: Modifier = Modifier
) {
    val ringColor by animateColorAsState(
        targetValue = when (phase) {
            ConnectionPhase.CONNECTED -> VortexColors.Emerald
            ConnectionPhase.CONNECTING, ConnectionPhase.RECONNECTING -> VortexColors.Amber
            ConnectionPhase.DISCONNECTING -> VortexColors.Coral
            ConnectionPhase.DISCONNECTED -> VortexColors.Cyan
        },
        label = "ringColor"
    )

    val inf = rememberInfiniteTransition(label = "pulse")
    val pulseAlpha by inf.animateFloat(
        initialValue = 0.14f,
        targetValue = if (phase == ConnectionPhase.CONNECTED || phase == ConnectionPhase.CONNECTING || phase == ConnectionPhase.RECONNECTING) 0.42f else 0.18f,
        animationSpec = infiniteRepeatable(tween(1500, easing = FastOutSlowInEasing), RepeatMode.Reverse),
        label = "pulseAlpha"
    )

    val label = when (phase) {
        ConnectionPhase.CONNECTED -> "PROTECTED"
        ConnectionPhase.CONNECTING -> "STARTING"
        ConnectionPhase.RECONNECTING -> "GUARDING"
        ConnectionPhase.DISCONNECTING -> "STOPPING"
        ConnectionPhase.DISCONNECTED -> "CONNECT"
    }

    Box(
        modifier = modifier
            .size(146.dp)
            .clip(CircleShape)
            .clickable(onClick = onClick),
        contentAlignment = Alignment.Center
    ) {
        Canvas(modifier = Modifier.fillMaxSize()) {
            drawCircle(
                brush = Brush.radialGradient(
                    colors = listOf(ringColor.copy(alpha = pulseAlpha), Color.Transparent),
                    center = center,
                    radius = size.minDimension / 2f
                )
            )
            val stroke = 5.dp.toPx()
            val inset = 10.dp.toPx()
            drawArc(
                color = ringColor.copy(alpha = 0.22f),
                startAngle = 0f,
                sweepAngle = 360f,
                useCenter = false,
                topLeft = Offset(inset, inset),
                size = Size(size.width - inset * 2, size.height - inset * 2),
                style = Stroke(stroke)
            )
            drawArc(
                color = ringColor,
                startAngle = -90f,
                sweepAngle = if (phase == ConnectionPhase.DISCONNECTED) 240f else 360f,
                useCenter = false,
                topLeft = Offset(inset, inset),
                size = Size(size.width - inset * 2, size.height - inset * 2),
                style = Stroke(stroke, cap = StrokeCap.Round)
            )
        }

        Column(
            modifier = Modifier
                .size(112.dp)
                .clip(CircleShape)
                .background(VortexColors.BgCardAlt),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center
        ) {
            Icon(
                imageVector = Icons.Rounded.PowerSettingsNew,
                contentDescription = label,
                tint = ringColor,
                modifier = Modifier.size(34.dp)
            )
            Spacer(modifier = Modifier.height(4.dp))
            Text(
                text = label,
                color = ringColor,
                fontSize = 11.sp,
                fontWeight = FontWeight.Bold,
                letterSpacing = 1.sp
            )
        }
    }
}

@Composable
fun ThroughputChartCard(samples: List<ThroughputSample>) {
    val peakDl = samples.maxOfOrNull { it.dlMbps } ?: 0.0
    val peakUl = samples.maxOfOrNull { it.ulMbps } ?: 0.0

    VortexCard {
        Column(modifier = Modifier.padding(14.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Column {
                    Text(
                        text = "Real-Time Throughput (60s)",
                        color = VortexColors.TextPrimary,
                        fontSize = 14.sp,
                        fontWeight = FontWeight.SemiBold
                    )
                    Text(
                        text = String.format(Locale.US, "Peak: %.2f Mbps ↓ / %.2f Mbps ↑", peakDl, peakUl),
                        color = VortexColors.TextMuted,
                        fontSize = 11.sp
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    LegendDot("DL", VortexColors.Cyan)
                    LegendDot("UL", VortexColors.Emerald)
                }
            }
            Spacer(modifier = Modifier.height(10.dp))
            Canvas(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(120.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .background(VortexColors.BgInput)
            ) {
                val gridLines = 3
                for (i in 1..gridLines) {
                    val y = size.height * (i / 4f)
                    drawLine(
                        color = VortexColors.Border.copy(alpha = 0.45f),
                        start = Offset(0f, y),
                        end = Offset(size.width, y),
                        strokeWidth = 1f
                    )
                }
                if (samples.size < 2) return@Canvas
                val maxVal = max(0.5, max(peakDl, peakUl) * 1.18)
                val hasTraffic = samples.any { it.dlMbps > 0.0 || it.ulMbps > 0.0 }
                if (!hasTraffic) return@Canvas

                drawSeries(samples.map { it.dlMbps }, maxVal, VortexColors.Cyan)
                drawSeries(samples.map { it.ulMbps }, maxVal, VortexColors.Emerald)
            }
        }
    }
}

private fun androidx.compose.ui.graphics.drawscope.DrawScope.drawSeries(
    values: List<Double>,
    maxVal: Double,
    color: Color
) {
    val stepX = size.width / (values.size - 1).coerceAtLeast(1)
    val linePath = Path()
    val areaPath = Path()

    values.forEachIndexed { i, v ->
        val x = i * stepX
        val norm = (v / maxVal).coerceIn(0.0, 1.0).toFloat()
        val y = size.height - 6f - norm * (size.height - 18f)
        if (i == 0) {
            linePath.moveTo(x, y)
            areaPath.moveTo(x, size.height)
            areaPath.lineTo(x, y)
        } else {
            linePath.lineTo(x, y)
            areaPath.lineTo(x, y)
        }
    }
    areaPath.lineTo(size.width, size.height)
    areaPath.close()

    drawPath(
        path = areaPath,
        brush = Brush.verticalGradient(listOf(color.copy(alpha = 0.25f), Color.Transparent))
    )
    drawPath(
        path = linePath,
        color = color,
        style = Stroke(width = 2.5.dp.toPx(), cap = StrokeCap.Round)
    )
}

@Composable
private fun LegendDot(label: String, color: Color) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        Box(modifier = Modifier.size(8.dp).clip(CircleShape).background(color))
        Text(text = label, color = VortexColors.TextSecondary, fontSize = 11.sp)
    }
}

private val OOKLA_STOPS = doubleArrayOf(0.0, 5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0, 1000.0)

fun ooklaRatio(mbps: Double): Float {
    if (mbps <= 0.0) return 0f
    if (mbps >= 1000.0) return 1f
    for (i in 0 until OOKLA_STOPS.size - 1) {
        val a = OOKLA_STOPS[i]
        val b = OOKLA_STOPS[i + 1]
        if (mbps <= b) {
            val seg = (mbps - a) / (b - a)
            return ((i + seg) / (OOKLA_STOPS.size - 1)).toFloat()
        }
    }
    return 1f
}

@Composable
fun OoklaSpeedometerGauge(
    mbps: Double,
    stage: String,
    waveSamples: List<Double>,
    modifier: Modifier = Modifier
) {
    val ratio by animateFloatAsState(
        targetValue = ooklaRatio(mbps),
        animationSpec = tween(220, easing = FastOutSlowInEasing),
        label = "gaugeRatio"
    )
    val isUpload = stage.equals("upload", ignoreCase = true)
    val activeColor = if (isUpload) VortexColors.Emerald else VortexColors.Cyan

    Box(
        modifier = modifier
            .fillMaxWidth()
            .height(250.dp),
        contentAlignment = Alignment.Center
    ) {
        Canvas(modifier = Modifier.size(250.dp)) {
            val cx = size.width / 2f
            val cy = size.height * 0.53f
            val radius = size.minDimension * 0.39f
            val stroke = 14.dp.toPx()
            val arcTopLeft = Offset(cx - radius, cy - radius)
            val arcSize = Size(radius * 2f, radius * 2f)

            // 270° Track (-225° -> +45° Android sweep coordinates)
            drawArc(
                color = Color(0xFF152238),
                startAngle = 135f,
                sweepAngle = 270f,
                useCenter = false,
                topLeft = arcTopLeft,
                size = arcSize,
                style = Stroke(width = stroke, cap = StrokeCap.Round)
            )

            if (ratio > 0.002f) {
                drawArc(
                    brush = Brush.sweepGradient(
                        0.0f to activeColor.copy(alpha = 0.7f),
                        0.5f to activeColor,
                        1.0f to if (isUpload) VortexColors.Cyan else VortexColors.Emerald
                    ),
                    startAngle = 135f,
                    sweepAngle = 270f * ratio,
                    useCenter = false,
                    topLeft = arcTopLeft,
                    size = arcSize,
                    style = Stroke(width = stroke, cap = StrokeCap.Round)
                )
            }

            // Ookla scale ticks + labels
            val labelPaint = android.graphics.Paint().apply {
                color = android.graphics.Color.parseColor("#94A3B8")
                textSize = 10.sp.toPx()
                textAlign = android.graphics.Paint.Align.CENTER
                isAntiAlias = true
            }
            for (idx in OOKLA_STOPS.indices) {
                val frac = idx.toFloat() / (OOKLA_STOPS.size - 1)
                val deg = 135f + frac * 270f
                val rad = deg * (PI / 180.0)
                val rIn = radius - 14.dp.toPx()
                val rOut = radius - 8.dp.toPx()
                val rTxt = radius - 26.dp.toPx()
                drawLine(
                    color = Color(0xFF475569),
                    start = Offset(cx + (cos(rad) * rIn).toFloat(), cy + (sin(rad) * rIn).toFloat()),
                    end = Offset(cx + (cos(rad) * rOut).toFloat(), cy + (sin(rad) * rOut).toFloat()),
                    strokeWidth = 1.6.dp.toPx()
                )
                drawContext.canvas.nativeCanvas.drawText(
                    OOKLA_STOPS[idx].toInt().toString(),
                    cx + (cos(rad) * rTxt).toFloat(),
                    cy + (sin(rad) * rTxt).toFloat() + 4.dp.toPx(),
                    labelPaint
                )
            }

            // Needle
            val needleDeg = 135f + ratio * 270f
            val needleRad = needleDeg * (PI / 180.0)
            val tipR = radius - 18.dp.toPx()
            drawLine(
                color = activeColor,
                start = Offset(cx, cy),
                end = Offset(cx + (cos(needleRad) * tipR).toFloat(), cy + (sin(needleRad) * tipR).toFloat()),
                strokeWidth = 3.dp.toPx(),
                cap = StrokeCap.Round
            )
            drawCircle(color = activeColor, radius = 6.dp.toPx(), center = Offset(cx, cy))

            // Sparkline wave bottom
            if (waveSamples.size > 1) {
                val maxWave = max(5.0, (waveSamples.maxOrNull() ?: 5.0) * 1.15)
                val waveWidth = 110.dp.toPx()
                val startX = cx - waveWidth / 2f
                val baseY = cy + radius * 0.72f
                val p = Path()
                waveSamples.forEachIndexed { i, v ->
                    val wx = startX + (i.toFloat() / (waveSamples.size - 1)) * waveWidth
                    val wy = baseY - ((v / maxWave).coerceIn(0.0, 1.0).toFloat() * 18.dp.toPx())
                    if (i == 0) p.moveTo(wx, wy) else p.lineTo(wx, wy)
                }
                drawPath(p, color = activeColor, style = Stroke(2.dp.toPx(), cap = StrokeCap.Round))
            }
        }

        Column(
            horizontalAlignment = Alignment.CenterHorizontally,
            modifier = Modifier.padding(top = 56.dp)
        ) {
            Text(
                text = stage.uppercase(Locale.US),
                color = VortexColors.TextSecondary,
                fontSize = 11.sp,
                fontWeight = FontWeight.SemiBold,
                letterSpacing = 1.sp
            )
            Text(
                text = String.format(Locale.US, "%.2f", mbps),
                color = VortexColors.TextPrimary,
                fontSize = 30.sp,
                fontWeight = FontWeight.Bold
            )
            Text(
                text = "Mbps",
                color = VortexColors.TextMuted,
                fontSize = 12.sp
            )
        }
    }
}
