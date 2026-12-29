package app.tive

import androidx.compose.animation.core.Animatable
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.input.pointer.PointerEventTimeoutCancellationException
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.changedToDown
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.roundToInt

// Free drawing, as `tive-core/src/drawing.rs` has it for computers: where things are is worked out the same way.

/** A finger covers this much, so what is this near is meant as well. */
private const val NEAR = 14f
private const val EDGE = 16f

private class Shape(val of: Part, ix: Int) {
    val kind = of.text("shape")
    val key = of.id?.let { "#$it" } ?: "$ix"
    val x = of.number("x")?.toFloat() ?: 0f
    val y = of.number("y")?.toFloat() ?: 0f
    val points: List<Offset> = of.list("points").mapNotNull { (it as? JsonPrimitive)?.doubleOrNull?.toFloat() }
        .chunked(2).filter { it.size == 2 }.map { (px, py) -> Offset(px + x, py + y) }
    val thick = (of.number("thick")?.toFloat() ?: if (kind == "line") 2f else 1f).coerceIn(0f, 200f)
    val closed = of.flag("closed")
    val menu = of.parts("menu")
    val drags = of.flag("drag")
    val sizes = of.flag("resize") && kind != "line" && kind != "icon"
    val acts = of["do"].let { it != null && (it as? JsonPrimitive)?.booleanOrNull != false } || drags || menu.isNotEmpty()
    val name = listOf("name", "text", "title").firstNotNullOfOrNull { of.some(it) }
    val area: Rect = when (kind) {
        "line" -> if (points.isEmpty()) Rect.Zero else Rect(points.minOf { it.x }, points.minOf { it.y }, points.maxOf { it.x }, points.maxOf { it.y })
        "icon" -> Rect(Offset(x, y), Size(of.number("size")?.toFloat() ?: 20f, of.number("size")?.toFloat() ?: 20f))
        "text" -> {
            // Nobody has measured it yet: about as wide as most letters are.
            val size = of.number("size")?.toFloat() ?: 14f
            val lines = of.text("text").lines()
            val wide = of.number("w")?.toFloat() ?: (lines.maxOf { it.length } * size * 0.56f)
            val high = lines.sumOf { kotlin.math.ceil(it.length * size * 0.56 / wide.coerceAtLeast(1f)).coerceAtLeast(1.0) }.toFloat() * size * 1.35f
            Rect(Offset(x, y), Size(wide, of.number("h")?.toFloat() ?: high))
        }
        else -> Rect(Offset(x, y), Size((of.number("w")?.toFloat() ?: 100f).coerceAtLeast(0f), (of.number("h")?.toFloat() ?: 100f).coerceAtLeast(0f)))
    }

    fun isAt(at: Offset, near: Float): Boolean {
        if (!area.inflate(near + thick / 2).contains(at)) return false
        if (kind == "circle") {
            val (dx, dy) = at - area.center
            return sq(dx / (area.width / 2 + near)) + sq(dy / (area.height / 2 + near)) <= 1
        }
        if (kind != "line") return true
        val ends = if (closed && points.size > 1) listOf(points.last() to points.first()) else emptyList()
        return (points.zipWithNext() + ends).any { (a, b) -> away(at, a, b) <= near + thick / 2 } || (closed && of.some("fill") != null && surrounds(at))
    }

    private fun surrounds(at: Offset): Boolean {
        var inside = false
        var before = points.lastIndex
        for (ix in points.indices) {
            val (a, b) = points[ix] to points[before]
            if ((a.y > at.y) != (b.y > at.y) && at.x < (b.x - a.x) * (at.y - a.y) / (b.y - a.y) + a.x) inside = !inside
            before = ix
        }
        return inside
    }
}

private fun sq(number: Float) = number * number

private fun away(at: Offset, a: Offset, b: Offset): Float {
    val to = b - a
    val long = to.getDistanceSquared()
    val share = if (long == 0f) 0f else (((at.x - a.x) * to.x + (at.y - a.y) * to.y) / long).coerceIn(0f, 1f)
    return (at - a - to * share).getDistance()
}

private fun find(shapes: List<Shape>, at: Offset, zoom: Float, fits: (Shape) -> Boolean) =
    shapes.lastOrNull { fits(it) && it.isAt(at, 0f) } ?: shapes.lastOrNull { fits(it) && it.isAt(at, NEAR / zoom) }

/** Where one looks from, in points: this place of the ground is in the corner, that much larger. */
private data class Camera(val x: Float, val y: Float, val zoom: Float) {
    fun ground(at: Offset) = Offset(at.x / zoom + x, at.y / zoom + y)
    fun screen(at: Offset) = Offset((at.x - x) * zoom, (at.y - y) * zoom)
    fun screen(area: Rect) = Rect(screen(area.topLeft), area.size * zoom)

    fun moved(pan: Offset, around: Offset, by: Float): Camera {
        val ground = ground(around)
        val zoom = (zoom * by).coerceIn(0.05f, 16f)
        return Camera(ground.x - (around.x + pan.x) / zoom, ground.y - (around.y + pan.y) / zoom, zoom)
    }

    companion object {
        fun first(part: Part, shapes: List<Shape>, room: Size): Camera {
            val said = part.list("view").mapNotNull { (it as? JsonPrimitive)?.doubleOrNull?.toFloat() }
            val (area, most) = if (said.size == 4) Rect(Offset(said[0], said[1]), Size(said[2], said[3])) to 16f
            else (shapes.map { it.area.inflate(it.thick / 2) }.reduceOrNull { a, b -> Rect(minOf(a.left, b.left), minOf(a.top, b.top), maxOf(a.right, b.right), maxOf(a.bottom, b.bottom)) }
                ?: return Camera(0f, 0f, 1f)) to 1f
            val zoom = minOf((room.width - 2 * EDGE) / area.width.coerceAtLeast(1f), (room.height - 2 * EDGE) / area.height.coerceAtLeast(1f), most).coerceIn(0.05f, 16f)
            return Camera(area.center.x - room.width / 2 / zoom, area.center.y - room.height / 2 / zoom, zoom)
        }
    }
}

private sealed interface Hold {
    data class Moved(val key: String, val sizes: Boolean, val by: Offset) : Hold
    data class Made(val points: List<Offset>) : Hold
}

@Composable
private fun ink(name: String): Color? = when (name) {
    "", "none" -> null
    "text" -> colors.text
    "line" -> colors.text.copy(alpha = 0.18f)
    "raised" -> colors.raised
    "page" -> colors.canvas
    "white" -> Color.White
    "black" -> Color.Black
    else -> tone(name)
}

private val INKS = listOf(
    "text", "line", "raised", "page", "white", "black", "muted", "accent", "good", "bad", "busy", "blue", "sky", "green", "yellow", "orange", "red",
    "pink", "purple", "grey",
)

private fun rounded(number: Float) = JsonPrimitive((number * 10).roundToInt() / 10.0)

/** A line drawn by hand, without the points that nobody would miss. */
private fun simpler(points: List<Offset>, slack: Float): List<Offset> {
    if (points.size < 3) return points
    val (far, ix) = (1 until points.lastIndex).map { away(points[it], points.first(), points.last()) to it }.maxBy { it.first }
    if (far <= slack) return listOf(points.first(), points.last())
    return simpler(points.subList(0, ix + 1), slack).dropLast(1) + simpler(points.subList(ix, points.size), slack)
}

@Composable
fun DrawingPart(part: Part, modifier: Modifier) {
    val held = LocalHeld.current
    val density = LocalDensity.current.density
    val shapes = remember(part) { part.parts("items").mapIndexed { ix, item -> Shape(item, ix) } }
    var room by remember { mutableStateOf(Size.Zero) }
    val at = part.id ?: "drawing"
    var own by remember { mutableStateOf<Camera?>(null) }
    // Until someone moves it, it shows what the plugin wants to be seen.
    // The keyboard takes room away, but what is typed into stays as large, and in sight.
    val types = WindowInsets.ime.getBottom(LocalDensity.current) > 0
    var full by remember { mutableStateOf(Size.Zero) }
    var touched by remember { mutableStateOf<Offset?>(null) }
    val camera = (own ?: Camera.first(part, shapes, if (types && full != Size.Zero) full else room)).let { look ->
        val at = touched?.takeIf { types } ?: return@let look
        if (look.screen(at).y < room.height - 40) look else look.moved(Offset(0f, room.height * 0.6f - look.screen(at).y), Offset.Zero, 1f)
    }
    var hold by remember { mutableStateOf<Hold?>(null) }
    // Let go there, until the plugin says where it belongs.
    var dropped by remember(part) { mutableStateOf<Hold.Moved?>(null) }
    if (dropped != null) LaunchedEffect(dropped) {
        kotlinx.coroutines.delay(1200)
        dropped = null
    }
    val glide = remember { Animatable(1f) }
    val before = remember { mutableStateOf<Map<String, Rect>>(emptyMap()) }
    val from = remember { HashMap<String, Rect>() }
    LaunchedEffect(shapes) {
        from.clear()
        from.putAll(before.value)
        before.value = if (shapes.size > 400) emptyMap() else shapes.filter { it.of.id != null }.associate { it.key to it.area }
        if (from.isEmpty() || from == before.value) return@LaunchedEffect
        glide.snapTo(0f)
        glide.animateTo(1f, androidx.compose.animation.core.spring(stiffness = 500f))
    }
    fun place(shape: Shape): Rect {
        val moved = (hold as? Hold.Moved)?.takeIf { it.key == shape.key } ?: dropped?.takeIf { it.key == shape.key }
        if (moved != null) return after(shape.area, moved)
        val old = from[shape.key].takeIf { glide.value < 1f } ?: return shape.area
        val share = glide.value
        fun mid(a: Float, b: Float) = a + (b - a) * share
        return Rect(mid(old.left, shape.area.left), mid(old.top, shape.area.top), mid(old.right, shape.area.right), mid(old.bottom, shape.area.bottom))
    }

    val moves = part["moves"]?.let { (it as? JsonPrimitive)?.booleanOrNull } ?: part.grow
    val tool = part.text("tool")
    val inks = HashMap<String, Color>()
    INKS.forEach { name -> ink(name)?.let { inks[name] = it } }
    val pictures = HashMap<String, ImageBitmap>()
    val sight = Rect(Offset.Zero, room).inflate(40f)
    shapes.filter { it.kind == "picture" && camera.screen(it.area).overlaps(sight) }.forEach { shape ->
        key(shape.key) { shot(shape.of.text("path"), shape.of.some("entry"), 1000).first?.let { pictures[shape.key] = it } }
    }
    val measurer = rememberTextMeasurer(256)
    val now by rememberUpdatedState(Triple(part, shapes, camera))
    val nowMoves by rememberUpdatedState(moves)

    fun act(name: String, value: JsonObject) = now.first[name]?.let { held.act(it, value) }
    fun tapped(place: Offset) {
        val (_, all, look) = now
        val ground = look.ground(place)
        val shape = find(all, ground, look.zoom) { it.acts || it.of["id"] != null }
        val point = mapOf("x" to rounded(ground.x), "y" to rounded(ground.y))
        val does = shape?.of?.get("do")
        when {
            shape != null && does != null -> held.act(does, shape.of["id"])
            shape != null && now.first["do"] == null && shape.menu.isNotEmpty() -> held.menu(shape.name.orEmpty(), shape.menu)
            shape?.of?.get("id") != null -> act("do", JsonObject(mapOf("id" to shape.of["id"]!!) + point))
            else -> act("do", JsonObject(point))
        }
    }

    val gestures = Modifier.pointerInput(density) {
        // Before what lies in here gets it.
        awaitPointerEventScope {
            while (true) awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.changedToDown() }?.let { touched = now.third.ground(it.position / density) }
        }
    }.pointerInput(tool, density) {
        awaitEachGesture {
            val down = awaitFirstDown()
            val (first, all, start) = now
            val ground = start.ground(down.position / density)
            // Not the corner of one, when the finger lies on another.
            val under = all.lastOrNull { it.acts && it.isAt(ground, 0f) }
            val corner = all.lastOrNull { it.sizes && (under == null || under == it) && (it.area.bottomRight - ground).getDistance() < 20 / start.zoom }
            val shape = corner ?: find(all, ground, start.zoom) { it.acts }
            val taken = shape?.takeIf { it == corner || it.drags }
            // What is not for us moves the page it is on.
            if (taken == null && tool.isEmpty() && !nowMoves && shape == null && first["do"] == null) return@awaitEachGesture
            var moved = false
            var fingers = 1
            var sum = Offset.Zero
            val line = mutableListOf(ground)
            val until = down.uptimeMillis + viewConfiguration.longPressTimeoutMillis
            while (true) {
                val waits = !moved && fingers == 1 && !shape?.menu.isNullOrEmpty()
                val event = try {
                    if (waits) withTimeout((until - (currentEvent.changes.firstOrNull()?.uptimeMillis ?: 0)).coerceAtLeast(1)) { awaitPointerEvent() } else awaitPointerEvent()
                } catch (_: PointerEventTimeoutCancellationException) {
                    held.store.feel(Feel.Step)
                    held.menu(shape?.name.orEmpty(), shape!!.menu)
                    // The finger is still there, and means nothing more.
                    while (awaitPointerEvent().also { all -> all.changes.forEach { it.consume() } }.changes.any { it.pressed }) Unit
                    return@awaitEachGesture
                }
                val pressed = event.changes.count { it.pressed }
                if (pressed == 0) break
                fingers = maxOf(fingers, pressed)
                val pan = event.calculatePan() / density
                sum += pan
                if (!moved && sum.getDistance() > viewConfiguration.touchSlop / density || fingers > 1) moved = true
                if (!moved) continue
                if (fingers > 1) {
                    hold = null
                    if (nowMoves && event.changes.any { it.positionChanged() }) {
                        val around = event.calculateCentroid(useCurrent = false) / density
                        own = now.third.moved(pan, around, event.calculateZoom())
                    }
                } else if (taken != null) {
                    hold = Hold.Moved(taken.key, taken == corner, (event.changes.first().position - down.position) / density / start.zoom)
                } else if (tool.isNotEmpty()) {
                    line += start.ground(event.changes.first().position / density)
                    hold = Hold.Made(line.toList())
                } else if (nowMoves) {
                    own = now.third.moved(pan, Offset.Zero, 1f)
                } else return@awaitEachGesture
                event.changes.forEach { if (it.positionChanged()) it.consume() }
            }
            val last = hold
            hold = null
            if (!moved) {
                if (tool == "pen" && shape?.of?.get("do") == null) act("made", made(tool, line, start.zoom)!!) else tapped(down.position / density)
                return@awaitEachGesture
            }
            when (last) {
                is Hold.Made -> made(tool, last.points, start.zoom)?.let { act("made", it) }
                is Hold.Moved -> {
                    val area = after(taken!!.area, last)
                    if (now.first[if (last.sizes) "size" else "move"] != null) dropped = last
                    held.store.feel(Feel.Step)
                    val id = taken.of["id"] ?: JsonNull
                    if (last.sizes) act("size", JsonObject(mapOf("id" to id, "x" to rounded(taken.x), "y" to rounded(taken.y), "w" to rounded(area.width), "h" to rounded(area.height))))
                    else {
                        val on = find(now.second, ground + last.by, start.zoom) { it.key != taken.key && it.of["id"] != null }?.of?.get("id") ?: JsonNull
                        act("move", JsonObject(mapOf("id" to id, "x" to rounded(taken.x + last.by.x), "y" to rounded(taken.y + last.by.y), "on" to on)))
                    }
                }
                null -> {}
            }
        }
    }

    val size = if (part.grow) modifier.fillMaxSize() else modifier.fillMaxWidth().height((part.number("height") ?: 300.0).dp).clip(RoundedCornerShape(14.dp))
    BoxWithConstraints(size.clipToBounds().then(gestures).semantics { part.some("name")?.let { contentDescription = it } }) {
        val here = Size(maxWidth.value, maxHeight.value)
        SideEffect { room = here; if (!types) full = here }
        if (room == Size.Zero) return@BoxWithConstraints
        val chosen = part["chosen"].let { (it as? JsonArray)?.toList() ?: listOfNotNull(it) }
        val seen = shapes.filter { camera.screen(place(it)).inflate(it.thick * camera.zoom).overlaps(sight) }
        // Between what is painted lie blocks: what comes after one lies above it.
        val runs = mutableListOf(mutableListOf<Shape>())
        seen.forEach { if (it.kind == "block") { runs += mutableListOf(it); runs += mutableListOf<Shape>() } else runs.last() += it }
        val grid = part.text("grid")
        val dots = colors.text.copy(alpha = if (grid == "lines") 0.05f else 0.13f)
        if (grid.isNotEmpty()) Canvas(Modifier.fillMaxSize()) { ground(camera, grid == "lines", dots) }
        runs.forEach { run ->
            val block = run.singleOrNull()?.takeIf { it.kind == "block" }
            if (block == null) Canvas(Modifier.fillMaxSize()) { run.forEach { paint(it, camera, place(it), inks, pictures[it.key], measurer) } }
            else key(block.key) { HeldBlock(block.of, camera.screen(place(block)), camera.zoom) }
        }
        val accent = colors.accent
        Canvas(Modifier.fillMaxSize()) {
            for (shape in seen) if (shape.of["id"] in chosen) {
                val area = camera.screen(place(shape)).inflate(3f)
                drawRoundRect(accent, area.topLeft * density, area.size * density, CornerRadius(8.dp.toPx()), Stroke(2.dp.toPx()))
                if (shape.sizes) drawCircle(accent, 6.dp.toPx(), area.bottomRight * density)
            }
            (hold as? Hold.Made)?.points?.map { camera.screen(it) * density }?.let { points ->
                when (tool) {
                    "pen" -> drawPath(trace(points, smooth = true, closed = false), inks.getValue("text"), style = Stroke((2 * camera.zoom).coerceAtLeast(1f) * density, cap = StrokeCap.Round, join = StrokeJoin.Round))
                    "line" -> drawLine(accent, points.first(), points.last(), 2.dp.toPx(), StrokeCap.Round)
                    else -> {
                        val area = Rect(points.first(), points.last()).let { Rect(minOf(it.left, it.right), minOf(it.top, it.bottom), maxOf(it.left, it.right), maxOf(it.top, it.bottom)) }
                        drawRoundRect(accent.copy(alpha = 0.1f), area.topLeft, area.size, CornerRadius(4.dp.toPx()))
                        drawRoundRect(accent, area.topLeft, area.size, CornerRadius(4.dp.toPx()), Stroke(1.5.dp.toPx()))
                    }
                }
            }
        }
        // What can be tapped, for whoever has the screen read out.
        seen.filter { it.of["do"] != null && it.kind != "block" }.take(100).forEach { shape ->
            val area = camera.screen(shape.area)
            Box(Modifier.offset(area.left.dp, area.top.dp).size(area.width.coerceAtLeast(1f).dp, area.height.coerceAtLeast(1f).dp).semantics {
                contentDescription = shape.name.orEmpty()
                role = Role.Button
                onClick { held.act(shape.of["do"], shape.of["id"]); true }
            })
        }
        // Back to all of it, once one has moved away.
        if (moves && own != null) RoundButton("grow", "See all of it", Modifier.align(Alignment.BottomEnd).padding(8.dp), glyph = 17.dp) { own = null }
    }
}

private fun after(area: Rect, moved: Hold.Moved) =
    if (moved.sizes) Rect(area.topLeft, Size((area.width + moved.by.x).coerceAtLeast(8f), (area.height + moved.by.y).coerceAtLeast(8f))) else area.translate(moved.by)

private fun made(tool: String, points: List<Offset>, zoom: Float): JsonObject? {
    val (first, last) = points.first() to points.last()
    fun flat(all: List<Offset>) = JsonArray(all.flatMap { listOf<JsonElement>(rounded(it.x), rounded(it.y)) })
    val kind = "tool" to JsonPrimitive(tool)
    if (tool == "pen") return JsonObject(mapOf(kind, "points" to flat(simpler(points, 0.7f / zoom))))
    if (hypot(last.x - first.x, last.y - first.y) * zoom < 6) return null
    if (tool == "line") return JsonObject(mapOf(kind, "points" to flat(listOf(first, last))))
    return JsonObject(mapOf(kind, "x" to rounded(minOf(first.x, last.x)), "y" to rounded(minOf(first.y, last.y)), "w" to rounded(abs(last.x - first.x)), "h" to rounded(abs(last.y - first.y))))
}

private fun trace(points: List<Offset>, smooth: Boolean, closed: Boolean) = Path().apply {
    val first = points.firstOrNull() ?: return@apply
    moveTo(first.x, first.y)
    if (points.size == 1) lineTo(first.x + 0.1f, first.y + 0.1f)
    if (smooth && points.size > 2) {
        for (ix in 1 until points.lastIndex) {
            val middle = (points[ix] + points[ix + 1]) / 2f
            quadraticTo(points[ix].x, points[ix].y, middle.x, middle.y)
        }
        lineTo(points.last().x, points.last().y)
    } else points.drop(1).forEach { lineTo(it.x, it.y) }
    if (closed) close()
}

private fun DrawScope.ground(camera: Camera, lines: Boolean, color: Color) {
    var step = 24f
    while (step * camera.zoom < 14) step *= 2
    while (step * camera.zoom > 48) step /= 2
    step *= camera.zoom * density
    val left = (-camera.x * camera.zoom * density).mod(step)
    val top = (-camera.y * camera.zoom * density).mod(step)
    var x = left
    while (x < size.width) {
        if (lines) drawLine(color, Offset(x, 0f), Offset(x, size.height), density) else {
            var y = top
            while (y < size.height) { drawCircle(color, density, Offset(x, y)); y += step }
        }
        x += step
    }
    var y = top
    while (lines && y < size.height) { drawLine(color, Offset(0f, y), Offset(size.width, y), density); y += step }
}

private fun DrawScope.paint(shape: Shape, camera: Camera, place: Rect, inks: Map<String, Color>, picture: ImageBitmap?, measurer: TextMeasurer) {
    val of = shape.of
    val all = camera.screen(place)
    val area = Rect(all.topLeft * density, all.size * density)
    val fade = 1f - (of.number("fade")?.toFloat() ?: 0f).coerceIn(0f, 1f)
    fun Color.faded(by: Float = 1f) = copy(alpha = alpha * fade * by)
    val box = shape.kind == "rect" || shape.kind == "circle"
    val plain = box && of["fill"] == null && of["line"] == null
    val soft = of.flag("soft")
    val fill = if (plain) inks["raised"] else inks[of.text("fill")]
    val line = if (plain) inks["line"] else inks[of.text("line")]
    val thick = if (shape.thick > 0) (shape.thick * camera.zoom).coerceAtLeast(0.75f) * density else 0f
    when (shape.kind) {
        "rect", "circle" -> {
            val least = minOf(area.width, area.height) / 2
            val round = CornerRadius(((of.number("round")?.toFloat() ?: 0f) * camera.zoom * density).coerceAtMost(least))
            // The line lies within, as it does on a computer.
            val inner = area.deflate(thick / 2)
            if (shape.kind == "circle") {
                fill?.let { drawOval(it.faded(if (soft) 0.18f else 1f), area.topLeft, area.size) }
                if (thick > 0) line?.let { drawOval(it.faded(), inner.topLeft, inner.size, style = Stroke(thick)) }
            } else {
                fill?.let { drawRoundRect(it.faded(if (soft) 0.18f else 1f), area.topLeft, area.size, round) }
                if (thick > 0) line?.let { drawRoundRect(it.faded(), inner.topLeft, inner.size, round, Stroke(thick)) }
            }
            val usual = when {
                plain || fill == null -> inks.getValue("text")
                soft -> fill
                fill.luminance() > 0.42f -> Color.Black.copy(alpha = 0.86f)
                else -> Color.White
            }
            of.some("text")?.let { words(of, it, area, (inks[of.text("tone")] ?: usual).faded(), camera.zoom, true, measurer) }
        }
        "text" -> words(of, of.text("text"), area, (inks[of.text("tone")] ?: inks.getValue("text")).faded(), camera.zoom, false, measurer)
        "line" -> {
            val by = camera.screen(place).topLeft - camera.screen(shape.area).topLeft
            val points = shape.points.map { (camera.screen(it) + by) * density }
            if (points.isEmpty()) return
            val color = (line ?: inks.getValue("text")).faded()
            val path = trace(points, of.flag("smooth"), shape.closed)
            if (shape.closed) fill?.let { drawPath(path, it.faded(if (soft) 0.18f else 1f)) }
            val dash = if (of.flag("dash")) PathEffect.dashPathEffect(floatArrayOf(thick * 3, thick * 2.5f)) else null
            drawPath(path, color, style = Stroke(thick, cap = if (dash == null) StrokeCap.Round else StrokeCap.Butt, join = StrokeJoin.Round, pathEffect = dash))
            val ends = of.text("arrow")
            if (points.size > 1 && ends in listOf("end", "both")) arrow(points[points.lastIndex - 1], points.last(), thick, color)
            if (points.size > 1 && ends in listOf("start", "both")) arrow(points[1], points[0], thick, color)
        }
        "icon" -> withTransform({ translate(area.left, area.top); scale(area.width / 24f, area.width / 24f, Offset.Zero) }) {
            drawPath(iconPath(of.text("icon")), (inks[of.text("tone")] ?: inks.getValue("muted")).faded(), style = Stroke(1.8f, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
        "picture" -> {
            val round = CornerRadius((of.number("round")?.toFloat() ?: 0f) * camera.zoom * density)
            if (picture == null) return drawRoundRect(inks.getValue("raised"), area.topLeft, area.size, CornerRadius(6 * density))
            // All of its room is covered, and what is too much is cut off.
            val scale = maxOf(area.width / picture.width, area.height / picture.height)
            val large = Size(picture.width * scale, picture.height * scale)
            val corner = area.center - Offset(large.width / 2, large.height / 2)
            clipPath(Path().apply { addRoundRect(androidx.compose.ui.geometry.RoundRect(area, round)) }) {
                drawImage(picture, dstOffset = IntOffset(corner.x.roundToInt(), corner.y.roundToInt()), dstSize = IntSize(large.width.roundToInt(), large.height.roundToInt()), alpha = fade)
            }
        }
    }
}

private fun DrawScope.arrow(from: Offset, to: Offset, thick: Float, color: Color) {
    val way = (to - from).let { it / it.getDistance().coerceAtLeast(0.001f) }
    val reach = 5 * density + thick * 2.6f
    val side = Offset(-way.y, way.x) * (reach * 0.55f)
    drawPath(Path().apply {
        val tip = to + way * thick
        val back = to - way * reach
        moveTo(tip.x, tip.y); lineTo(back.x + side.x, back.y + side.y); lineTo(back.x - side.x, back.y - side.y); close()
    }, color)
}

private fun DrawScope.words(of: Part, text: String, area: Rect, color: Color, zoom: Float, centred: Boolean, measurer: TextMeasurer) {
    val points = (of.number("size")?.toFloat() ?: 14f).coerceIn(1f, 400f) * zoom
    if (points < 2.5f || text.isEmpty()) return
    val align = when (of.text("align")) { "center" -> TextAlign.Center; "end" -> TextAlign.End; "start" -> TextAlign.Start; else -> if (centred) TextAlign.Center else TextAlign.Start }
    val edge = if (centred) 4 * zoom * density else 0f
    val wraps = centred || of["w"] != null
    val wide = (area.width - edge * 2).coerceAtLeast(1f).roundToInt()
    // Of points, whatever the phone's text size is: it has to fit what it lies in.
    val style = TextStyle(
        color = color, fontSize = (points / fontScale).sp, lineHeight = 1.35.em, textAlign = align,
        fontWeight = if (of.flag("strong")) FontWeight.SemiBold else FontWeight.Normal, fontFamily = if (of.flag("mono")) Mono else FontFamily.Default,
    )
    val made = measurer.measure(text, style, constraints = if (wraps) Constraints(minWidth = wide, maxWidth = wide) else Constraints())
    val top = if (centred) area.center.y - made.size.height / 2 else area.top
    drawText(made, topLeft = Offset(area.left + edge, top))
}

/** Another block, among shapes: laid out at its own size, and as large as the ground is looked at. */
@Composable
private fun HeldBlock(of: Part, area: Rect, zoom: Float) {
    val shape = RoundedCornerShape((14 * zoom).dp)
    Box(Modifier.offset(area.left.dp, area.top.dp).size(area.width.dp, area.height.dp).lit(Lit.Card, shape).clip(shape)) {
        // From there one could not read it anyway, and it may be one of many.
        if (zoom < 0.12f) return@Box
        Column(
            Modifier.wrapContentSize(Alignment.TopStart, unbounded = true).requiredSize((area.width / zoom).dp, (area.height / zoom).dp)
                .graphicsLayer { scaleX = zoom; scaleY = zoom; transformOrigin = TransformOrigin(0f, 0f) },
        ) {
            // By this it is taken along, as all below is used itself.
            if (of.some("title") != null || of.flag("drag")) Txt(of.text("title"), Modifier.padding(horizontal = 14.dp, vertical = 7.dp), size = 13.sp, color = colors.muted, lines = 1)
            HeldInside(of, Modifier.weight(1f).fillMaxWidth())
        }
    }
}

/** What is in a block that lies in another. Views are alive; the rest has a page of its own on a phone. */
@Composable
fun HeldInside(of: Part, modifier: Modifier) {
    val own = LocalHeld.current
    val store = own.store
    val (kind, id) = of.text("block").let { it.substringBefore(':') to it.substringAfter(':') }
    val view = store.views.firstOrNull { kind == "view" && it.id == id }
    if (view != null && id != own.view) {
        DisposableEffect(id, store.current) {
            store.watchInside(id, true)
            onDispose { store.watchInside(id, false) }
        }
        val tree = store.trees[id]
        Box(modifier, Alignment.Center) { if (tree != null) ViewTree(remember(id) { store.held.getOrPut(id) { Held(store, own.nav, id) } }, tree, inside = true) else Working() }
        return
    }
    val shell = store.shells.firstOrNull { kind == "terminal" && it.id == id }
    // One in the computer's own browser is looked at there, any other is loaded here.
    val page = if (kind == "page") listOf("page:$id", "live:$id").firstNotNullOfOrNull { of -> store.openNow.all.firstOrNull { it.id == of } } else null
    val (name, icon) = when (kind) {
        "terminal" -> (shell?.label ?: "Terminal") to "terminal"
        "page" -> (page?.title ?: of.some("title") ?: "Page") to "globe"
        "chat" -> (store.sessions.firstOrNull { it.sid == id }?.title ?: "Chat") to "chat"
        "file" -> id.substringAfterLast('/') to "file"
        else -> of.text("title") to "puzzle"
    }
    val there = shell != null || kind == "chat" || kind == "file" || page != null && (page.kind == "live" || !page.address.isNullOrEmpty())
    Column(
        modifier.tap(enabled = there, shrink = 0.985f) {
            if (shell != null) { store.chosenShell[store.meta.cwd.orEmpty()] = shell.id; own.nav.show(Tool.Terminal) } else if (kind == "file") store.showFile(id) else if (page != null) own.nav.go(store, page.id) else store.open(id)
        }.padding(12.dp),
        Arrangement.spacedBy(5.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
    ) {
        Icon(icon, size = 22.dp, color = colors.soft)
        Txt(name, size = 14.sp, lines = 1)
        Txt(if (there) "Tap to open it" else "Is not here", size = 12.5.sp, color = colors.faint, lines = 1)
    }
}
