package app.tive

import androidx.compose.foundation.border
import androidx.compose.runtime.Composable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.unit.dp
import dev.chrisbanes.haze.ExperimentalHazeApi
import dev.chrisbanes.haze.HazeInputScale
import dev.chrisbanes.haze.HazeState
import dev.chrisbanes.haze.HazeStyle
import dev.chrisbanes.haze.HazeTint
import dev.chrisbanes.haze.hazeEffect

/** What passes beneath the glass. */
val LocalBeneath = staticCompositionLocalOf<HazeState?> { null }

/** Glass has no outline, but its rim catches light, most of it at the top. */
@Composable
fun rim(): Brush {
    val (top, side) = if (colors.dark) 0.24f to 0.05f else 0.95f to 0.5f
    return Brush.verticalGradient(0f to Color.White.copy(alpha = top), 0.55f to Color.White.copy(alpha = side), 1f to Color.White.copy(alpha = side))
}

/** Blurs what is beneath, and tints it so that what is written on it can be read. Before Android 12 it only tints. */
@OptIn(ExperimentalHazeApi::class)
@Composable
fun Modifier.glass(shape: Shape): Modifier {
    val tint = if (colors.dark) Color(0xFF111113).copy(alpha = 0.45f) else Color(0xFFFAFAFB).copy(alpha = 0.6f)
    val style = HazeStyle(
        backgroundColor = colors.canvas, tint = HazeTint(tint), blurRadius = 12.dp, noiseFactor = 0f,
        fallbackTint = HazeTint(colors.popover.copy(alpha = 0.94f)),
    )
    val soft = Color.Black.copy(alpha = if (colors.dark) 0.5f else 0.22f)
    return shadow(14.dp, shape, clip = false, ambientColor = soft, spotColor = soft).clip(shape)
        // Nobody sees that what is blurred was half as large, and it is much less work.
        .hazeEffect(LocalBeneath.current, style) { inputScale = HazeInputScale.Fixed(0.5f) }.border(1.dp, rim(), shape)
}
