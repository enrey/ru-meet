package io.github.enrey.rumeet.phone

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.ExperimentalTextApi
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight

val Lime = Color(0xFFB8FF3C)
val Ink = Color(0xFF0D0E10)

private val light = lightColorScheme(
    primary = Lime, onPrimary = Ink, primaryContainer = Color(0xFFF3FBE2), onPrimaryContainer = Ink,
    secondaryContainer = Color(0xFFE3F7BC), onSecondaryContainer = Ink,
    background = Color(0xFFF6F5F0), onBackground = Ink, surface = Color.White, onSurface = Ink,
    surfaceVariant = Color(0xFFD3D1C7), onSurfaceVariant = Color(0xFF52555C), outlineVariant = Color(0xFFDEDDD6),
    tertiaryContainer = Color(0xFFFEF08A), error = Color(0xFFB3261E), surfaceContainerLow = Color.White,
)

private val dark = darkColorScheme(
    primary = Lime, onPrimary = Ink, primaryContainer = Color(0xFF1E2A0A), onPrimaryContainer = Color(0xFFF2F0E8),
    secondaryContainer = Color(0xFF2F4210), onSecondaryContainer = Color(0xFFF2F0E8),
    background = Ink, onBackground = Color(0xFFF2F0E8), surface = Color(0xFF141619), onSurface = Color(0xFFF2F0E8),
    surfaceVariant = Color(0xFF34383F), onSurfaceVariant = Color(0xFFA6A8AE), outlineVariant = Color(0xFF282B30),
    tertiaryContainer = Color(0xFF5B5410), error = Color(0xFFFF6B62), surfaceContainerLow = Color(0xFF141619),
)

@OptIn(ExperimentalTextApi::class)
private fun font(weight: FontWeight) =
    Font(R.font.source_sans_3, weight, variationSettings = FontVariation.Settings(FontVariation.weight(weight.weight)))

private val sans = FontFamily(font(FontWeight.Normal), font(FontWeight.SemiBold), font(FontWeight.Bold))

private val type = Typography().run {
    copy(
        headlineLarge = headlineLarge.copy(fontFamily = sans, fontWeight = FontWeight.Bold),
        headlineMedium = headlineMedium.copy(fontFamily = sans, fontWeight = FontWeight.Bold),
        titleLarge = titleLarge.copy(fontFamily = sans, fontWeight = FontWeight.Bold),
        titleMedium = titleMedium.copy(fontFamily = sans, fontWeight = FontWeight.SemiBold),
        bodyLarge = bodyLarge.copy(fontFamily = sans),
        bodyMedium = bodyMedium.copy(fontFamily = sans),
        bodySmall = bodySmall.copy(fontFamily = sans),
        labelLarge = labelLarge.copy(fontFamily = sans, fontWeight = FontWeight.SemiBold),
    )
}

@Composable
fun RuMeetTheme(content: @Composable () -> Unit) {
    MaterialTheme(colorScheme = if (isSystemInDarkTheme()) dark else light, typography = type, content = content)
}
