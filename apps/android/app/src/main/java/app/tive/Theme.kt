package app.tive

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.SpringSpec
import androidx.compose.animation.core.spring
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextLayoutResult
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay

/** The Mac app's colours. */
@Immutable
data class Colors(
    val dark: Boolean,
    val canvas: Color,
    val frame: Color,
    val popover: Color,
    /** What rises from the bottom. */
    val sheet: Color,
    val text: Color,
    val soft: Color,
    val muted: Color,
    val faint: Color,
    val hairline: Color,
    val raised: Color,
    val code: Color,
    val hover: Color,
    val active: Color,
    val accent: Color,
    val working: Color,
    val added: Color,
    val removed: Color,
)

val Dark = Colors(
    dark = true, canvas = Color.Black, frame = Color(0xFF0A0A0B), popover = Color(0xFF141416), sheet = Color(0xFF19191C),
    text = Color(0xFFEDEDF0), soft = Color(0xFFB8B8BE), muted = Color(0xFF8E8E96), faint = Color(0xFF65656C),
    hairline = Color(0x1CFFFFFF), raised = Color(0xFF1A1A1C), code = Color(0xFF0C0C0E), hover = Color(0x0DFFFFFF),
    active = Color(0x1AFFFFFF), accent = Color(0xFF3B93FF), working = Color(0xFFE0A368), added = Color(0xFF5FD38D),
    removed = Color(0xFFFF7B7B),
)

private val Light = Colors(
    dark = false, canvas = Color.White, frame = Color(0xFFF4F4F6), popover = Color.White, sheet = Color.White, text = Color(0xFF1D1D1F),
    soft = Color(0xFF48484D), muted = Color(0xFF6E6E73), faint = Color(0xFF9A9AA0), hairline = Color(0x14000000),
    raised = Color(0xFFF2F2F4), code = Color(0xFFF6F6F8), hover = Color(0x0A000000), active = Color(0x14000000),
    accent = Color(0xFF0A6CFF), working = Color(0xFFB86E2C), added = Color(0xFF1A8F4C), removed = Color(0xFFD1383D),
)

val LocalColors = staticCompositionLocalOf { Dark }
val colors @Composable get() = LocalColors.current

@Composable
fun TiveTheme(appearance: String, content: @Composable () -> Unit) {
    val dark = when (appearance) {
        "dark" -> true
        "light" -> false
        else -> isSystemInDarkTheme()
    }
    CompositionLocalProvider(LocalColors provides if (dark) Dark else Light, content = content)
}

/** The Mac app's one spring: critically damped, there in about a fifth of a second. */
fun <T> glide(): SpringSpec<T> = spring(dampingRatio = Spring.DampingRatioNoBouncy, stiffness = 28f * 28f)

/** Something between 0 and 1. However hard it is thrown, it goes no further. */
fun bounded(start: Float) = Animatable(start).apply { updateBounds(0f, 1f) }

val Mono = FontFamily.Monospace

/** On a tablet or a foldable, no wider than is good to read. Put it first, and centre it in the parent. */
fun Modifier.readable() = widthIn(max = 780.dp)

@Composable
fun Txt(
    text: String,
    modifier: Modifier = Modifier,
    size: TextUnit = 15.sp,
    color: Color = colors.text,
    weight: FontWeight = FontWeight.Normal,
    lines: Int = Int.MAX_VALUE,
    align: TextAlign = TextAlign.Start,
    family: FontFamily = FontFamily.Default,
    height: TextUnit = 1.4.em,
) = Txt(AnnotatedString(text), modifier, size, color, weight, lines, align, family, height)

@Composable
fun Txt(
    text: AnnotatedString,
    modifier: Modifier = Modifier,
    size: TextUnit = 15.sp,
    color: Color = colors.text,
    weight: FontWeight = FontWeight.Normal,
    lines: Int = Int.MAX_VALUE,
    align: TextAlign = TextAlign.Start,
    family: FontFamily = FontFamily.Default,
    height: TextUnit = 1.4.em,
    onLayout: ((TextLayoutResult) -> Unit)? = null,
) = BasicText(
    text,
    modifier,
    TextStyle(color = color, fontSize = size, fontWeight = weight, textAlign = align, fontFamily = family, lineHeight = height),
    onTextLayout = onLayout,
    maxLines = lines,
    overflow = TextOverflow.Ellipsis,
)

private val paths = HashMap<String, Path>()

/** On a ground of 24 by 24. */
fun iconPath(name: String) = paths.getOrPut(name) { PathParser().parsePathString(ICONS[name] ?: ICONS.getValue("terminal")).toPath() }

/** The marks of agents are among the icons, as `agent-codex`. */
@Composable
fun Icon(name: String, modifier: Modifier = Modifier, size: Dp = 18.dp, color: Color = colors.muted) {
    val path = remember(name) { iconPath(name) }
    Canvas(modifier.size(size)) {
        scale(this.size.width / 24f, Offset.Zero) {
            drawPath(path, color, style = Stroke(1.8f, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
    }
}

/** The icon of a kind of file, in its colour. */
@Composable
fun FileIcon(path: String, modifier: Modifier = Modifier, size: Dp = 18.dp) {
    val (icon, tint) = remember(path) {
        val name = path.substringAfterLast('/').lowercase()
        // The whole name says more than its ending, and a longer ending more than a shorter one.
        val endings = name.indices.filter { name[it] == '.' }.map { name.substring(it + 1) }
        (listOf(name) + endings).firstNotNullOfOrNull { FILE_KINDS[it] } ?: ("file" to "grey")
    }
    val (dark, light) = TINTS.getValue(tint)
    Icon(icon, modifier, size, Color(if (colors.dark) dark else light))
}

/** Points to the right, and turns down for what is open. */
@Composable
fun Arrow(open: Boolean, size: Dp = 12.dp) {
    val turn by animateFloatAsState(if (open) 90f else 0f, glide(), label = "arrow")
    Icon("right", Modifier.graphicsLayer { rotationZ = turn }, size, colors.faint)
}

/** Gives way a little under a finger, and says nothing in ripples. */
fun Modifier.tap(
    enabled: Boolean = true,
    label: String? = null,
    shrink: Float = 0.97f,
    onHold: (() -> Unit)? = null,
    /** For what does nothing when tapped. */
    felt: Boolean = true,
    onTap: () -> Unit,
) = composed {
    val view = LocalView.current
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val amount = remember { Animatable(0f) }
    val haptic = LocalHapticFeedback.current
    LaunchedEffect(pressed) { amount.animateTo(if (pressed) 1f else 0f, glide()) }
    this
        .graphicsLayer {
            val by = 1f - (1f - shrink) * amount.value
            scaleX = by
            scaleY = by
            alpha = 1f - 0.25f * amount.value
        }
        .semantics { label?.let { contentDescription = it } }
        .combinedClickable(
            source, indication = null, enabled = enabled, role = Role.Button,
            onLongClick = onHold?.let { { haptic.performHapticFeedback(HapticFeedbackType.LongPress); it() } },
            onClick = { onTap(); if (felt) Touch.tapped(view) },
        )
}

/** A row that lights up under a finger. */
fun Modifier.press(shape: RoundedCornerShape = RoundedCornerShape(12.dp), onHold: (() -> Unit)? = null, onTap: () -> Unit) =
    composed {
        val source = remember { MutableInteractionSource() }
        val pressed by source.collectIsPressedAsState()
        val haptic = LocalHapticFeedback.current
        val view = LocalView.current
        clip(shape)
            .background(if (pressed) colors.active else Color.Transparent)
            .combinedClickable(
                source, indication = null, role = Role.Button,
                onLongClick = onHold?.let { { haptic.performHapticFeedback(HapticFeedbackType.LongPress); it() } },
                onClick = { onTap(); Touch.tapped(view) },
            )
    }

/** Keeps touches from what is behind. */
fun Modifier.solid() = composed { clickable(remember { MutableInteractionSource() }, indication = null) {} }

@Composable
fun RoundButton(
    icon: String,
    label: String,
    modifier: Modifier = Modifier,
    size: Dp = 40.dp,
    glyph: Dp = 20.dp,
    background: Color = Color.Transparent,
    color: Color = colors.soft,
    lit: Lit? = null,
    onTap: () -> Unit,
) = Box(
    // Drawn at the size asked for, but touched over at least 48dp, as Android wants.
    modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp).tap(label = label, shrink = 0.9f, onTap = onTap),
    Alignment.Center,
) { Box(Modifier.size(size).then(if (lit != null) Modifier.lit(lit, CircleShape) else Modifier.clip(CircleShape).background(background)), Alignment.Center) { Icon(icon, size = glyph, color = color) } }

@Composable
fun Pill(
    text: String,
    modifier: Modifier = Modifier,
    primary: Boolean = false,
    enabled: Boolean = true,
    color: Color? = null,
    height: Dp = 44.dp,
    onTap: () -> Unit,
) = Box(
    modifier
        .graphicsLayer { alpha = if (enabled) 1f else 0.5f }
        .tap(enabled, onTap = onTap)
        .heightIn(min = height)
        .then(RoundedCornerShape(14.dp).let { if (primary) Modifier.lit(colors.accent, it) else Modifier.lit(Lit.Quiet, it) })
        .padding(horizontal = 18.dp),
    Alignment.Center,
) { Txt(text, weight = FontWeight.Medium, color = color ?: if (primary) Color.White else colors.text, lines = 1) }

/** Three dots that light up in turn, in few steps so that they cost little. */
@Composable
fun Working(modifier: Modifier = Modifier, dot: Dp = 5.dp) {
    var step by remember { mutableIntStateOf(0) }
    LaunchedEffect(Unit) {
        while (true) {
            delay(100)
            step = (step + 1) % 12
        }
    }
    val color = colors.text
    Row(modifier.semantics { contentDescription = "Working" }, Arrangement.spacedBy(dot * 0.75f)) {
        repeat(3) { ix ->
            val height = kotlin.math.sin((step / 12f - ix * 0.16f) * 2 * Math.PI.toFloat()).coerceAtLeast(0f)
            Box(Modifier.size(dot).clip(CircleShape).background(color.copy(alpha = 0.28f + 0.62f * height)))
        }
    }
}

/** How something is, in one colour: a small lamp, lit from above like all else. */
@Composable
fun Dot(color: Color, size: Dp = 7.dp, label: String? = null) = Box(
    Modifier.size(size).then(if (label != null) Modifier.semantics { contentDescription = label } else Modifier)
        .clip(CircleShape).background(Brush.verticalGradient(listOf(lerp(color, Color.White, 0.32f), lerp(color, Color.Black, 0.2f)))),
)

/** Colours of projects, for dark and light, as on the Mac. The last is for what is none. */
val TILES = listOf(
    0xFF5AA9FF to 0xFF1F6FEB, 0xFFFFA94D to 0xFFEC6A13, 0xFF56CF78 to 0xFF1F9D45, 0xFFBF86FF to 0xFF8240E0,
    0xFFFF82AC to 0xFFE0356D, 0xFF4FCFC9 to 0xFF12908F, 0xFFFFCC4D to 0xFFD99400, 0xFFFF7D72 to 0xFFD4342C,
    0xFF8B90FF to 0xFF4D4ED6, 0xFFABD152 to 0xFF65941A, 0xFFC49B76 to 0xFF87603D, 0xFF94949E to 0xFF565660,
).map { (top, bottom) -> Color(top) to Color(bottom) }
val GREY = TILES.size - 1

/** The colour of a project as it is picked. */
@Composable
fun tileInk(ix: Int): Color {
    val (light, deep) = TILES[ix.coerceIn(0, GREY)]
    return if (colors.dark) light else deep
}

fun initials(name: String): String {
    val words = name.split(Regex("[^\\p{L}\\p{N}]+")).filter { it.isNotEmpty() }
    return words.take(2).joinToString("") { it.take(1).uppercase() }.ifEmpty { "#" }
}

/** A folder: a black card, wider than high, with a little of its colour rising from below. A brighter one shows behind it while a terminal is open there. */
@Composable
fun ProjectTile(folder: String, prefs: Prefs, size: Dp = 22.dp, more: Boolean = false) {
    val (light, deep) = TILES[(prefs.colors[folder] ?: GREY).coerceIn(0, GREY)]
    val text = initials(projectName(folder))
    val wide = size * 1.09f
    val high = size * 0.82f
    val dark = colors.dark
    val behind = size * 0.16f
    // Alone, the card is in the middle.
    val below = if (more) 0.dp else behind / 2
    Box(Modifier.size(wide, high + behind)) {
        Canvas(Modifier.fillMaxSize()) {
            val line = 1.dp.toPx()
            fun card(at: Rect, round: Float, fill: Brush, rim: Brush) {
                val corner = CornerRadius(round)
                drawRoundRect(fill, at.topLeft, at.size, corner)
                val edge = at.deflate(line / 2)
                drawRoundRect(rim, edge.topLeft, edge.size, CornerRadius(round - line / 2), style = Stroke(line))
            }
            fun falling(at: Rect, top: Color, bottom: Color, middle: Color = lerp(top, bottom, 0.5f)) = Brush.verticalGradient(listOf(top, middle, bottom), at.top, at.bottom)
            val round = high.toPx() * 0.33f
            val face = Rect(Offset(0f, (behind - below).toPx()), Size(this.size.width, high.toPx()))
            val inset = this.size.width * 0.12f
            val back = Rect(inset, 0f, this.size.width - inset, high.toPx())
            if (dark) {
                val night = Color(0xFF111113)
                if (more) card(back, round, falling(back, lerp(Color(0xFF77777E), light, 0.45f), Color(0xFF2A2A2E)), falling(back, lerp(light, Color.White, 0.5f).copy(alpha = 0.6f), Color.Transparent))
                if (more) drawRoundRect(Color.Black, face.topLeft - Offset(0f, line), face.size, CornerRadius(round))
                card(face, round, falling(face, Color(0xFF1A1A1D), lerp(night, deep, 0.34f), lerp(night, deep, 0.09f)), falling(face, Color.White.copy(alpha = 0.26f), Color.White.copy(alpha = 0.07f)))
            } else {
                if (more) card(back, round, falling(back, lerp(Color(0xFFC4C4CA), light, 0.55f), Color.White), falling(back, deep.copy(alpha = 0.35f), Color.Transparent))
                if (more) drawRoundRect(Color.White, face.topLeft - Offset(0f, line), face.size, CornerRadius(round))
                card(face, round, falling(face, Color.White, lerp(Color.White, light, 0.34f), lerp(Color.White, light, 0.1f)), falling(face, Color.Black.copy(alpha = 0.10f), Color.Black.copy(alpha = 0.18f)))
            }
        }
        Box(Modifier.align(Alignment.BottomCenter).padding(bottom = below).size(wide, high), Alignment.Center) {
            val share = if (text.length > 1) 0.5f else 0.62f
            Txt(text, size = (high.value * share).sp, color = if (dark) Color(0xFFE9E9EC) else Color(0xFF2A2A2D), weight = FontWeight.SemiBold, lines = 1)
        }
    }
}

/** A circle filled clockwise from the top. */
@Composable
fun Ring(share: Float, size: Dp = 16.dp, color: Color = colors.muted) {
    val track = colors.hairline
    Canvas(Modifier.size(size)) {
        val stroke = Stroke(2.2.dp.toPx(), cap = StrokeCap.Round)
        val inset = stroke.width / 2
        val area = Size(this.size.width - stroke.width, this.size.height - stroke.width)
        drawArc(track, 0f, 360f, false, Offset(inset, inset), area, style = stroke)
        drawArc(color, -90f, 360f * share.coerceAtLeast(0.03f), false, Offset(inset, inset), area, style = stroke)
    }
}

/** A rounded box holding rows. */
@Composable
fun Card(modifier: Modifier = Modifier, content: @Composable () -> Unit) = Box(
    modifier.lit(Lit.Card, RoundedCornerShape(20.dp)),
) { Column { content() } }

@Composable
fun Rule(inset: Dp = 0.dp) =
    Box(Modifier.padding(start = inset).fillMaxWidth().height(1.dp).background(colors.hairline))

/** A drop of the same glass as the button that sends, in a groove that fills with colour. It gives way under a finger. */
@Composable
fun Toggle(on: Boolean, label: String, onChange: (Boolean) -> Unit) {
    val source = remember { MutableInteractionSource() }
    val pressed by source.collectIsPressedAsState()
    val at by animateFloatAsState(if (on) 1f else 0f, spring(dampingRatio = 0.78f, stiffness = 520f), label = "switch")
    val wide by animateFloatAsState(if (pressed) 5f else 0f, glide(), label = "held")
    val view = LocalView.current
    val dark = colors.dark
    val groove = if (dark) Color(0xFF2A2A2E) else Color(0xFFDCDCE1)
    val accent = colors.accent
    // A switch, so that a screen reader reads whether it is on, and a touch target of 48.
    Box(
        Modifier.sizeIn(minWidth = 50.dp, minHeight = 48.dp)
            .toggleable(value = on, interactionSource = source, indication = null, role = Role.Switch) { onChange(it); Touch.switched(view, it) }
            .semantics { contentDescription = label },
        Alignment.Center,
    ) {
        Canvas(Modifier.size(48.dp, 28.dp)) {
            val share = at.coerceIn(0f, 1f)
            val round = CornerRadius(size.height / 2)
            val body = lerp(groove, accent, share)
            // Darker at the top, as light does not reach there: it is a groove, and not a thing.
            drawRoundRect(Brush.verticalGradient(listOf(lerp(body, Color.Black, 0.22f), body, lerp(body, Color.White, 0.06f))), cornerRadius = round)
            val gap = 3.dp.toPx()
            val high = size.height - 2 * gap
            val long = high + wide.dp.toPx()
            val left = gap + (size.width - 2 * gap - long) * at
            val shade = CornerRadius(high / 2)
            drawRoundRect(Color.Black.copy(alpha = 0.28f), Offset(left, gap + 1.5.dp.toPx()), Size(long, high), shade)
            val drop = if (dark) listOf(lerp(Color(0xFFD6D6DB), Color.White, share), lerp(Color(0xFFA9A9B0), Color(0xFFDDE6F2), share)) else listOf(Color.White, Color(0xFFF1F1F4))
            drawRoundRect(Brush.verticalGradient(drop, gap, gap + high), Offset(left, gap), Size(long, high), shade)
        }
    }
}

@Composable
fun RowScope.Gap() = Spacer(Modifier.weight(1f))
