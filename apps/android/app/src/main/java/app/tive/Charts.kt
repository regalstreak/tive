package app.tive

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitHorizontalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.doubleOrNull

// Charts. The core has worked out what is where, from 0 to 1; this paints it.

private fun number(value: JsonElement?) = (value as? JsonPrimitive)?.doubleOrNull?.toFloat() ?: 0f

private fun pairs(all: List<JsonElement>) = all.mapNotNull { (it as? JsonArray)?.takeIf { pair -> pair.size == 2 } }

private fun Part.share(key: String) = number(this[key])

/** Words beside or below a chart, each with its middle at a place from 0 to 1, but none beyond the ends. */
@Composable
private fun Along(words: List<Pair<Float, String>>, modifier: Modifier, down: Boolean) = Layout(
    { words.forEach { (_, text) -> Txt(text, size = 11.5.sp, color = colors.faint, lines = 1) } }, modifier,
) { made, room ->
    val each = if (down) Constraints() else Constraints(maxWidth = room.maxWidth / words.size.coerceAtLeast(1))
    val placed = made.map { it.measure(each) }
    val wide = if (down) placed.maxOfOrNull { it.width } ?: 0 else room.maxWidth
    val high = if (down) room.maxHeight else placed.maxOfOrNull { it.height } ?: 0
    layout(wide, high) {
        placed.forEachIndexed { ix, one ->
            if (down) one.place(wide - one.width, (words[ix].first * high - one.height / 2f).toInt())
            else one.place((words[ix].first * wide - one.width / 2f).toInt().coerceIn(0, (wide - one.width).coerceAtLeast(0)), 0)
        }
    }
}

@Composable
fun Chart(part: Part, modifier: Modifier) {
    val held = LocalHeld.current
    val plot = part.part("plot") ?: return
    val spoken = part.text("spoken")
    val whole = modifier.fillMaxWidth().semantics { contentDescription = spoken }
    // The theme can only be asked here, not while painting.
    val named = (plot.parts("shapes") + plot.parts("marks") + plot.parts("legend") + plot.parts("stops").flatMap { it.parts("says") }).map { it.text("tint") }.distinct()
    val tints = named.associateWith { tone(it) ?: colors.accent }
    val hairline = colors.hairline
    if (plot["total"] != null) return Ring(plot, tints, whole)
    val plain = plot.flag("is_plain")
    val tall = (part.number("height") ?: if (plain) 36.0 else 160.0).dp
    if (plain) return Canvas(whole.height(tall)) { shapes(plot, tints) }

    val stops = remember(plot) { plot.parts("stops") }
    var pointed by remember(plot) { mutableStateOf<Int?>(null) }
    val dots = part.text("kind") == "dots"
    fun nearest(at: Offset, size: Size) = stops.indices.minByOrNull { ix ->
        val (x, y) = stops[ix].share("at") - at.x / size.width to if (dots) (stops[ix].parts("says").firstOrNull()?.share("y") ?: 0f) - at.y / size.height else 0f
        x * x + y * y
    }
    val now = pointed?.let(stops::getOrNull)
    val scale = pairs(plot.list("scale")).map { number(it[0]) to said(it[1]) }
    val below = pairs(plot.list("below")).map { number(it[0]) to said(it[1]) }
    Column(whole.padding(vertical = 6.dp), Arrangement.spacedBy(7.dp)) {
        // What is pointed at takes the place of the names, so that no finger covers it.
        FlowRow(Modifier.heightIn(min = if (plot.parts("legend").isEmpty() && stops.isEmpty()) 0.dp else 18.dp), Arrangement.spacedBy(14.dp)) {
            if (now != null) {
                now.some("label")?.let { Txt(it, size = 12.5.sp, color = colors.text, weight = FontWeight.SemiBold) }
                now.parts("says").forEach { Name(it, tints, it.text("value")) }
            } else plot.parts("legend").forEach { Name(it, tints, null) }
        }
        Row(Modifier.height(tall), Arrangement.spacedBy(9.dp)) {
            Box(Modifier.weight(1f).fillMaxHeight()) {
                val marks = plot.parts("marks")
                Canvas(Modifier.fillMaxSize().pointerInput(plot, part["do"]) {
                    awaitEachGesture {
                        val down = awaitFirstDown()
                        val room = Size(size.width.toFloat(), size.height.toFloat())
                        // Sideways it is for the chart, and else for the page that scrolls.
                        val drag = awaitHorizontalTouchSlopOrCancellation(down.id) { change, _ -> change.consume(); pointed = nearest(change.position, room) }
                        if (drag != null) {
                            horizontalDrag(drag.id) { it.consume(); pointed = nearest(it.position, room) }
                            pointed = null
                        } else if (currentEvent.changes.all { !it.pressed && !it.isConsumed }) {
                            val at = nearest(down.position, room)
                            pointed = if (pointed == at) null else at
                            if (at != null) part["do"]?.let { held.act(it, stops[at]["index"]) }
                        }
                    }
                }) {
                    val line = 1.dp.toPx()
                    scale.forEach { (y, _) -> drawRect(hairline, Offset(0f, (size.height - line) * y), Size(size.width, line)) }
                    shapes(plot, tints)
                    marks.forEach { mark ->
                        val y = mark.share("y") * size.height
                        val dash = PathEffect.dashPathEffect(floatArrayOf(5.dp.toPx(), 4.dp.toPx()))
                        drawLine(tints.getValue(mark.text("tint")), Offset(0f, y), Offset(size.width, y), line, pathEffect = dash)
                    }
                    if (now != null) {
                        val x = now.share("at") * size.width
                        if (!dots) drawRect(hairline, Offset(x, 0f), Size(line * 1.5f, size.height))
                        now.parts("says").forEach { drawCircle(tints.getValue(it.text("tint")), 5.dp.toPx(), Offset(x, it.share("y") * size.height)) }
                    }
                }
                marks.filter { it.some("label") != null }.forEach {
                    val y = tall * it.share("y")
                    Txt(it.text("label"), Modifier.offset(4.dp, if (y < 18.dp) y + 2.dp else y - 17.dp), size = 11.5.sp, color = tints.getValue(it.text("tint")), lines = 1)
                }
            }
            Along(scale, Modifier.fillMaxHeight(), down = true)
        }
        if (below.isNotEmpty()) Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(9.dp)) {
            Along(below, Modifier.weight(1f), down = false)
            // As wide as the scale above it.
            Along(scale, Modifier.height(0.dp), down = true)
        }
    }
}

@Composable
private fun Name(of: Part, tints: Map<String, Color>, value: String?) = Row(Modifier, Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
    Dot(tints.getValue(of.text("tint")))
    of.some("name")?.let { Txt(it, size = 12.5.sp, color = colors.muted, lines = 1) }
    if (value != null) Txt(value, size = 12.5.sp, color = colors.text, lines = 1)
}

private fun DrawScope.shapes(plot: Part, tints: Map<String, Color>) {
    val all = plot.parts("shapes")
    all.forEach { shape ->
        val color = tints.getValue(shape.text("tint"))
        when (shape.text("kind")) {
            "bar" -> {
                val wide = (shape.share("w") * size.width - 1.dp.toPx()).coerceAtLeast(1f)
                val at = Offset(shape.share("x") * size.width, shape.share("y") * size.height)
                drawRoundRect(color, at, Size(wide, (shape.share("h") * size.height).coerceAtLeast(1.dp.toPx())), CornerRadius(minOf(wide / 4, 4.dp.toPx())))
            }
            "dot" -> drawCircle(color, (if (all.size > 150) 2 else 3).dp.toPx(), Offset(shape.share("x") * size.width, shape.share("y") * size.height))
            "line", "area" -> {
                val area = shape.text("kind") == "area"
                val path = Path().apply {
                    pairs(shape.list("points")).forEachIndexed { ix, at ->
                        val (x, y) = number(at[0]) * size.width to number(at[1]) * size.height
                        if (ix == 0) moveTo(x, y) else lineTo(x, y)
                    }
                    if (area) close()
                }
                if (area) drawPath(path, color.copy(alpha = 0.2f)) else drawPath(path, color, style = Stroke(2.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
            }
        }
    }
}

/** Slices, with their names and values beside them. */
@Composable
private fun Ring(plot: Part, tints: Map<String, Color>, modifier: Modifier) = Row(modifier.padding(vertical = 6.dp), Arrangement.spacedBy(20.dp), Alignment.CenterVertically) {
    Box(Modifier.size(132.dp), Alignment.Center) {
        Canvas(Modifier.fillMaxSize()) {
            val thick = size.minDimension * 0.18f
            plot.parts("shapes").forEach {
                val (from, to) = it.share("from") * 360f to it.share("to") * 360f
                val gap = if (to - from > 359f) 0f else minOf(1.3f, (to - from) / 4)
                drawArc(tints.getValue(it.text("tint")), from + gap - 90f, to - from - 2 * gap, false, Offset(thick / 2, thick / 2), Size(size.width - thick, size.height - thick), style = Stroke(thick))
            }
        }
        Txt(plot.text("total"), size = 16.sp, color = colors.text, weight = FontWeight.SemiBold, lines = 1)
    }
    Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp)) {
        plot.parts("legend").forEach {
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                Dot(tints.getValue(it.text("tint")))
                Txt(it.text("name"), Modifier.weight(1f), size = 13.sp, color = colors.muted, lines = 1)
                Txt(it.text("value"), size = 13.sp, color = colors.text, lines = 1)
            }
        }
    }
}
