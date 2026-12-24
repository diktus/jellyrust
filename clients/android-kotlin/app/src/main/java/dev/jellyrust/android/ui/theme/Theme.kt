package dev.jellyrust.android.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

object CinemaColors {
    val Canvas = Color(0xFF080A0F)
    val Surface = Color(0xFF12161F)
    val SurfaceElevated = Color(0xFF1A202D)
    val SurfaceCard = Color(0xFF151A24)
    val Border = Color(0x22FFFFFF)
    val AccentCyan = Color(0xFF00A4DC)
    val AccentCyanBright = Color(0xFF28BDF0)
    val AccentNetflixRed = Color(0xFFE50914)
    val WatchedGreen = Color(0xFF38C97A)
    val TextPrimary = Color(0xFFF5F7FA)
    val TextSecondary = Color(0xFFA6B1C2)
    val TextMuted = Color(0xFF6F7C91)
}

private val JellyRustCinemaColors = darkColorScheme(
    primary = CinemaColors.AccentCyan,
    onPrimary = Color(0xFF03141C),
    primaryContainer = Color(0xFF0B3548),
    onPrimaryContainer = Color(0xFFBBE9FF),
    secondary = Color(0xFF232C3D),
    onSecondary = CinemaColors.TextPrimary,
    background = CinemaColors.Canvas,
    onBackground = CinemaColors.TextPrimary,
    surface = CinemaColors.Surface,
    onSurface = CinemaColors.TextPrimary,
    surfaceVariant = CinemaColors.SurfaceElevated,
    onSurfaceVariant = CinemaColors.TextSecondary,
    outline = Color(0xFF2D3748),
    error = Color(0xFFEF5350),
)

private val CinemaTypography = Typography(
    headlineLarge = TextStyle(
        fontSize = 28.sp,
        lineHeight = 34.sp,
        fontWeight = FontWeight.ExtraBold,
        letterSpacing = (-0.5).sp,
    ),
    headlineMedium = TextStyle(
        fontSize = 22.sp,
        lineHeight = 28.sp,
        fontWeight = FontWeight.Bold,
        letterSpacing = (-0.3).sp,
    ),
    titleLarge = TextStyle(
        fontSize = 19.sp,
        lineHeight = 24.sp,
        fontWeight = FontWeight.Bold,
    ),
    titleMedium = TextStyle(
        fontSize = 16.sp,
        lineHeight = 22.sp,
        fontWeight = FontWeight.SemiBold,
    ),
    titleSmall = TextStyle(
        fontSize = 14.sp,
        lineHeight = 19.sp,
        fontWeight = FontWeight.SemiBold,
    ),
    bodyMedium = TextStyle(
        fontSize = 14.sp,
        lineHeight = 20.sp,
    ),
    bodySmall = TextStyle(
        fontSize = 12.sp,
        lineHeight = 16.sp,
    ),
    labelMedium = TextStyle(
        fontSize = 12.sp,
        lineHeight = 16.sp,
        fontWeight = FontWeight.SemiBold,
    ),
    labelSmall = TextStyle(
        fontSize = 11.sp,
        lineHeight = 14.sp,
        fontWeight = FontWeight.SemiBold,
    ),
)

@Composable
fun JellyRustTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = JellyRustCinemaColors,
        typography = CinemaTypography,
        content = content,
    )
}
