package app.tive

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.LinearGradientShader
import androidx.compose.ui.graphics.Shader
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.inset
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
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

/** The button that sends: a drop of black glass, lit from above. Without anything to send it is clear. */
fun Modifier.bead(full: Boolean = true): Modifier {
    val body = if (full) listOf(Color(0xFF2E2E31), Color(0xFF0A0A0C), Color(0xFF050506)) else List(2) { Color(0x1A8E8E96) }
    val light = if (full) 1f else 0.3f
    // From the upper left to the lower right, bright at both ends.
    val rim = Brush.linearGradient(
        0f to Color.White.copy(alpha = 0.72f * light), 0.4f to Color.White.copy(alpha = 0.12f * light),
        0.7f to Color.White.copy(alpha = 0.1f * light), 1f to Color.White.copy(alpha = 0.36f * light),
    )
    return clip(CircleShape).background(Brush.verticalGradient(body)).border(1.dp, rim, CircleShape)
}

/**
 * What the app is made of, the same as in the other apps: near-black glass under light from above. The message box, what
 * floats and the button to press catch most of it. What is chosen or can be pressed stands out only a little, with a
 * dim rim. What is typed into is carved in: dark inside, and the light falls on its lower lip.
 */
enum class Lit {
    /** Floats above everything. */
    Menu,
    /** Lies on the page. */
    Card,
    /** Can be typed into, and is brighter while it is. */
    Well, Typing,
    /** The one that is chosen, among others. */
    Chosen,
    /** Chosen in a list or among tabs. */
    Row,
    /** Can be pressed, beside something that matters more. */
    Quiet,
    /** Can be pressed. */
    Button,
}

class Look(val top: Color, val bottom: Color, private val bright: Color, private val dim: Color) {
    val fill = Brush.verticalGradient(listOf(top, bottom))

    /** Light falls off quickly on the way down, however far it is. */
    fun rim(density: Density) = object : ShaderBrush() {
        override fun createShader(size: Size): Shader {
            val steps = List(6) { (1f - it / 5f).let { left -> lerp(dim, bright, left * left) } }
            val reach = with(density) { 56.dp.toPx() }
            return LinearGradientShader(Offset.Zero, Offset(0f, minOf(size.height * 0.7f, reach).coerceAtLeast(1f)), steps)
        }
    }
}

private fun look(top: Long, bottom: Long, ink: Color, bright: Float, dim: Float) =
    Look(Color(top), Color(bottom), ink.copy(alpha = bright), ink.copy(alpha = dim))

private val DarkLooks = mapOf(
    Lit.Menu to look(0xFF161618, 0xFF0B0B0D, Color.White, 0.22f, 0.07f),
    Lit.Card to look(0xFF111113, 0xFF09090B, Color.White, 0.16f, 0.055f),
    Lit.Well to look(0xFF060607, 0xFF0F0F11, Color.White, 0.03f, 0.10f),
    Lit.Typing to look(0xFF08080A, 0xFF131316, Color.White, 0.09f, 0.30f),
    Lit.Chosen to look(0xFF1F1F22, 0xFF0E0E10, Color.White, 0.27f, 0.06f),
    Lit.Row to look(0x1DFFFFFF, 0x0EFFFFFF, Color.White, 0.17f, 0.05f),
    Lit.Quiet to look(0x14FFFFFF, 0x0AFFFFFF, Color.White, 0.12f, 0.04f),
    Lit.Button to look(0xFF1C1C1F, 0xFF101012, Color.White, 0.20f, 0.06f),
)
private val LightLooks = mapOf(
    Lit.Menu to look(0xFFFFFFFF, 0xFFFBFBFC, Color.Black, 0.07f, 0.11f),
    Lit.Card to look(0xFFFFFFFF, 0xFFFAFAFB, Color.Black, 0.06f, 0.10f),
    Lit.Well to look(0x10000000, 0x07000000, Color.Black, 0.11f, 0.04f),
    Lit.Typing to look(0x0C000000, 0x04000000, Color.Black, 0.28f, 0.18f),
    Lit.Chosen to look(0xFFFFFFFF, 0xFFF7F7F9, Color.Black, 0.05f, 0.11f),
    Lit.Row to look(0x0A000000, 0x12000000, Color.Black, 0.04f, 0.12f),
    Lit.Quiet to look(0x05000000, 0x0B000000, Color.Black, 0.04f, 0.09f),
    Lit.Button to look(0xFFFFFFFF, 0xFFF6F6F8, Color.Black, 0.08f, 0.15f),
)

val Lit.look @Composable get() = (if (colors.dark) DarkLooks else LightLooks).getValue(this)

@Composable
fun Modifier.lit(lit: Lit, shape: Shape): Modifier = lit(lit.look, shape)

/** The same in a colour of its own. */
@Composable
fun Modifier.lit(color: Color, shape: Shape): Modifier =
    lit(Look(lerp(color, Color.White, 0.12f), color, Color.White.copy(alpha = 0.42f), Color.White.copy(alpha = 0.06f)), shape)

@Composable
private fun Modifier.lit(look: Look, shape: Shape): Modifier {
    val density = LocalDensity.current
    val rim = remember(look, density) { look.rim(density) }
    return clip(shape).background(look.fill).border(1.dp, rim, shape)
}

/** For what moves between things that are chosen. */
fun DrawScope.drawLit(look: Look, at: Rect, corner: Float) = translate(at.left, at.top) {
    val round = CornerRadius(corner)
    drawRoundRect(look.fill, size = at.size, cornerRadius = round)
    val line = 1.dp.toPx()
    inset(line / 2) { drawRoundRect(look.rim(this@drawLit), size = Size(at.width - line, at.height - line), cornerRadius = round, style = Stroke(line)) }
}
