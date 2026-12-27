package com.zyrox.vortexvpn.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

object VortexColors {
    val BgRoot = Color(0xFF060A12)
    val BgCard = Color(0xFF0D1524)
    val BgCardAlt = Color(0xFF111C30)
    val BgInput = Color(0xFF080E1A)
    val Border = Color(0xFF1E2E4A)
    val Cyan = Color(0xFF22D3EE)
    val Emerald = Color(0xFF10B981)
    val Amber = Color(0xFFF59E0B)
    val Coral = Color(0xFFF43F5E)
    val TextPrimary = Color(0xFFF1F5F9)
    val TextSecondary = Color(0xFF94A3B8)
    val TextMuted = Color(0xFF64748B)
}

private val VortexDarkColors = darkColorScheme(
    primary = VortexColors.Cyan,
    onPrimary = Color(0xFF04121A),
    secondary = VortexColors.Emerald,
    onSecondary = Color(0xFF031A11),
    tertiary = VortexColors.Amber,
    background = VortexColors.BgRoot,
    onBackground = VortexColors.TextPrimary,
    surface = VortexColors.BgCard,
    onSurface = VortexColors.TextPrimary,
    surfaceVariant = VortexColors.BgCardAlt,
    onSurfaceVariant = VortexColors.TextSecondary,
    outline = VortexColors.Border,
    error = VortexColors.Coral,
    onError = Color.White
)

private val VortexTypography = Typography(
    headlineSmall = TextStyle(fontSize = 20.sp, fontWeight = FontWeight.Bold, color = VortexColors.TextPrimary),
    titleMedium = TextStyle(fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = VortexColors.TextPrimary),
    titleSmall = TextStyle(fontSize = 14.sp, fontWeight = FontWeight.SemiBold, color = VortexColors.TextPrimary),
    bodyMedium = TextStyle(fontSize = 13.sp, color = VortexColors.TextPrimary),
    bodySmall = TextStyle(fontSize = 11.5.sp, color = VortexColors.TextSecondary),
    labelMedium = TextStyle(fontSize = 11.5.sp, fontWeight = FontWeight.Medium, color = VortexColors.TextSecondary)
)

@Composable
fun VortexVPNTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = VortexDarkColors,
        typography = VortexTypography,
        content = content
    )
}
