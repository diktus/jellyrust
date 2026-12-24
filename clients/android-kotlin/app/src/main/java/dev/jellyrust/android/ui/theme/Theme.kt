package dev.jellyrust.android.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

private val JellyRustDarkColors = darkColorScheme(
    primary = Color(0xFFE59A3C),
    onPrimary = Color(0xFF141008),
    background = Color(0xFF0D0F12),
    onBackground = Color(0xFFF2EFE9),
    surface = Color(0xFF151920),
    onSurface = Color(0xFFF2EFE9),
    surfaceVariant = Color(0xFF1C222B),
    onSurfaceVariant = Color(0xFF9AA3B2),
    error = Color(0xFFE05D5D),
)

@Composable
fun JellyRustTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = JellyRustDarkColors,
        content = content,
    )
}
