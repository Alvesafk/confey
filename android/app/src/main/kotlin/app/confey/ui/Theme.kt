// SPDX-License-Identifier: GPL-3.0-or-later

package app.confey.ui

import android.content.res.AssetManager
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import app.confey.R

/** Cards put pill buttons (20dp radius) 12dp inside their edge, so 32dp keeps the curves concentric. */
private val ConfeyShapes = Shapes(
    extraSmall = RoundedCornerShape(8.dp),
    small = RoundedCornerShape(12.dp),
    medium = RoundedCornerShape(32.dp),
    large = RoundedCornerShape(32.dp),
    extraLarge = RoundedCornerShape(32.dp),
)

/** The Confey look. There is deliberately no light or dynamic variant. */
@Composable
fun ConfeyTheme(content: @Composable () -> Unit) {
    val assets = LocalContext.current.assets
    val typography = remember(assets) { confeyTypography(assets) }
    MaterialTheme(colorScheme = confeyColors(), typography = typography, shapes = ConfeyShapes, content = content)
}

@Composable
private fun confeyColors(): ColorScheme {
    val orange = colorResource(R.color.confey_orange)
    val graphite = colorResource(R.color.confey_graphite)
    val elevated = colorResource(R.color.confey_elevated)
    val ivory = colorResource(R.color.confey_ivory)
    val warmGray = colorResource(R.color.confey_warm_gray)
    val gray = colorResource(R.color.confey_gray)
    val raised = colorResource(R.color.confey_raised)
    val divider = colorResource(R.color.confey_divider)
    // Orange is the only accent, so the secondary and tertiary roles stay neutral.
    return darkColorScheme(
        primary = orange,
        onPrimary = graphite,
        primaryContainer = raised,
        onPrimaryContainer = ivory,
        inversePrimary = orange,
        secondary = warmGray,
        onSecondary = graphite,
        secondaryContainer = raised,
        onSecondaryContainer = ivory,
        tertiary = warmGray,
        onTertiary = graphite,
        tertiaryContainer = raised,
        onTertiaryContainer = ivory,
        background = graphite,
        onBackground = ivory,
        surface = graphite,
        onSurface = ivory,
        surfaceVariant = raised,
        onSurfaceVariant = warmGray,
        surfaceTint = elevated,
        inverseSurface = ivory,
        inverseOnSurface = graphite,
        error = colorResource(R.color.confey_error),
        onError = graphite,
        errorContainer = colorResource(R.color.confey_error_container),
        onErrorContainer = ivory,
        outline = gray,
        outlineVariant = divider,
        scrim = Color.Black,
        surfaceBright = raised,
        surfaceDim = graphite,
        surfaceContainerLowest = graphite,
        surfaceContainerLow = elevated,
        surfaceContainer = elevated,
        surfaceContainerHigh = elevated,
        surfaceContainerHighest = elevated,
    )
}

private fun confeyTypography(assets: AssetManager): Typography {
    val nunito = FontFamily(
        Font("Nunito-Bold.ttf", assets, FontWeight.Bold),
        Font("Nunito-ExtraBold.ttf", assets, FontWeight.ExtraBold),
    )
    val inter = FontFamily(
        Font("Inter-Regular.ttf", assets, FontWeight.Normal),
        Font("Inter-Medium.ttf", assets, FontWeight.Medium),
    )
    fun TextStyle.display() = copy(fontFamily = nunito, fontWeight = FontWeight.ExtraBold)
    fun TextStyle.title() = copy(fontFamily = nunito, fontWeight = FontWeight.Bold)
    fun TextStyle.text() = copy(fontFamily = inter)
    return with(Typography()) {
        copy(
            displayLarge = displayLarge.display(),
            displayMedium = displayMedium.display(),
            displaySmall = displaySmall.display(),
            headlineLarge = headlineLarge.display(),
            headlineMedium = headlineMedium.title(),
            headlineSmall = headlineSmall.title(),
            titleLarge = titleLarge.title(),
            titleMedium = titleMedium.title(),
            titleSmall = titleSmall.title(),
            bodyLarge = bodyLarge.text(),
            bodyMedium = bodyMedium.text(),
            bodySmall = bodySmall.text(),
            labelLarge = labelLarge.text(),
            labelMedium = labelMedium.text(),
            labelSmall = labelSmall.text(),
        )
    }
}
