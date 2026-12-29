package app.tive

import android.graphics.Bitmap
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonPrimitive

/**
 * One part of what a plugin shows. A plugin only says which parts there are; how they look and move is decided here, so
 * that all of them are at home in the app. One that is the same as before is not drawn again.
 */
@Immutable
data class Part(val of: JsonObject) {
    val type get() = text("type")
    val id get() = this["id"]?.let(::said)
    val grow get() = flag("grow")

    operator fun get(key: String): JsonElement? = of[key]?.takeUnless { it is JsonNull }
    fun text(key: String) = (this[key] as? JsonPrimitive)?.contentOrNull.orEmpty()
    fun some(key: String) = text(key).ifEmpty { null }
    fun flag(key: String) = (this[key] as? JsonPrimitive)?.booleanOrNull == true
    fun number(key: String) = (this[key] as? JsonPrimitive)?.doubleOrNull
    fun part(key: String) = (this[key] as? JsonObject)?.let(::Part)
    fun list(key: String): List<JsonElement> = (this[key] as? JsonArray).orEmpty()
    fun parts(key: String) = list(key).mapNotNull { (it as? JsonObject)?.let(::Part) }

    /** What is in it, without the gaps that a condition leaves. A mere text is one too. */
    val children get() = list("children").mapNotNull {
        when (it) {
            is JsonObject -> Part(it)
            is JsonPrimitive -> if (it.isString) Part(JsonObject(mapOf("type" to JsonPrimitive("text"), "text" to it))) else null
            else -> null
        }
    }

    /** Whether something in it takes the height that is left, which has to be known above it. */
    val grows: Boolean get() = when (type) {
        "board", "split" -> true
        "column" -> grow || children.any { it.grows }
        // In a row, a column that grows does so sideways.
        "row" -> children.any { child -> if (child.type == "column") child.children.any { it.grows } else child.grows }
        "list", "table", "code", "diff", "picture", "drawing", "block" -> grow
        else -> false
    }
}

fun said(value: JsonElement?): String = when (value) {
    null, JsonNull -> ""
    is JsonPrimitive -> value.content
    else -> value.toString()
}

@Composable
fun tone(name: String): Color? = when (name) {
    "" -> null
    "muted" -> colors.muted
    "accent" -> colors.accent
    "good" -> colors.added
    "bad" -> colors.removed
    "busy" -> colors.working
    else -> TINTS[name]?.let { (dark, light) -> Color(if (colors.dark) dark else light) }
}

/** What a view remembers here while it is open: where one was, and what was typed. */
class Held(val store: Store, val nav: Navigator, val view: String) {
    val lists = HashMap<String, LazyListState>()
    val folded = mutableStateMapOf<String, Boolean>()

    /** Toggles, choices and fields of forms, which are only told when the form is. */
    val values = mutableStateMapOf<String, JsonElement>()

    fun list(key: String) = lists.getOrPut(key) { LazyListState() }

    var hideKeyboard: () -> Unit = {}

    fun act(action: JsonElement?, value: JsonElement? = null) {
        if (action != null) store.request("view_event", "view" to JsonPrimitive(view), "action" to action, "value" to (value ?: JsonNull))
    }

    fun menu(title: String, items: List<Part>, pick: (Part) -> Unit = { act(it["do"]) }) {
        if (items.isNotEmpty()) nav.sheet = Sheet.Menu(title, items, pick)
    }
}

val LocalHeld = staticCompositionLocalOf<Held> { error("only in a view") }

/** Set in a form, whose inputs wait for it. */
val LocalInForm = staticCompositionLocalOf { false }

@Composable
fun ViewTree(held: Held, tree: Part, inside: Boolean = false) = CompositionLocalProvider(LocalHeld provides held) {
    val focus = LocalFocusManager.current
    SideEffect { held.hideKeyboard = { focus.clearFocus() } }
    val edges = Modifier.fillMaxSize().padding(horizontal = 14.dp)
    if (inside) return@CompositionLocalProvider if (tree.grows) PartView(tree, "", edges.padding(vertical = 10.dp))
    else Column(edges.verticalScroll(rememberScrollState()).padding(vertical = 10.dp)) { PartView(tree, "", Modifier.fillMaxWidth()) }
    if (tree.grows) PartView(tree, "", edges.padding(bottom = 8.dp).navigationBarsPadding())
    else Column(edges.verticalScroll(rememberScrollState()).padding(bottom = 32.dp).navigationBarsPadding()) { PartView(tree, "", Modifier.fillMaxWidth()) }
}

@Composable
fun PartView(part: Part, at: String, modifier: Modifier = Modifier) {
    val key = part.id?.let { "#$it" } ?: at
    val held = LocalHeld.current
    when (part.type) {
        "column" -> Column(
            modifier.then(if (part.flag("pad")) Modifier.padding(12.dp) else Modifier), Arrangement.spacedBy(gap(part, 12.dp)),
        ) { Stack(part, key) }
        "row" -> Line(part, key, modifier)
        "card" -> Box(modifier.fillMaxWidth().then(part["do"]?.let { Modifier.tap(shrink = 0.985f) { held.act(it) } } ?: Modifier).lit(Lit.Card, RoundedCornerShape(18.dp))) {
            Column(Modifier.padding(15.dp), Arrangement.spacedBy(9.dp)) {
                part.some("title")?.let { Txt(it, weight = FontWeight.Medium, size = 16.sp) }
                Stack(part, key)
            }
        }
        "section" -> Section(part, key, modifier)
        "form" -> Form(part, key, modifier)
        "split" -> Split(part, key, modifier)
        "tabs" -> Tabs(part, modifier)
        "divider" -> Rule()
        "space" -> Spacer(modifier)
        "text" -> Words(part, modifier)
        "markdown" -> Column(modifier, Arrangement.spacedBy(10.dp)) {
            val blocks = remember(part) { part.list("blocks").mapNotNull { runCatching { json.decodeFromJsonElement<Block>(it) }.getOrNull() } }
            blocks.forEach { BlockView(it) }
        }
        "code", "diff" -> Written(part, key, modifier)
        "picture" -> Shown(part, modifier)
        "media" -> Film(part, modifier)
        "icon" -> Icon(part.text("name").ifEmpty { "puzzle" }, modifier, (part.number("size") ?: 18.0).dp, tone(part.text("tone")) ?: colors.soft)
        "badge" -> Badge(part, modifier)
        "progress" -> Progress(part, modifier)
        "chart" -> Chart(part, modifier)
        "facts" -> Facts(part, modifier)
        "empty" -> Empty(part, key, modifier)
        "button" -> PartButton(part, modifier)
        "input", "search" -> Input(part, key, modifier)
        "toggle" -> Switch(part, key, modifier)
        "choice" -> Choice(part, key, modifier)
        "list" -> Things(part, key, modifier)
        "table" -> Grid(part, key, modifier)
        "board" -> Board(part, key, modifier)
        "drawing" -> DrawingPart(part, modifier)
        "block" -> Box(if (part.grow) modifier.fillMaxSize() else modifier.fillMaxWidth().height((part.number("height") ?: 260.0).dp)) {
            HeldInside(part, Modifier.fillMaxSize().lit(Lit.Card, RoundedCornerShape(16.dp)).clip(RoundedCornerShape(16.dp)))
        }
        // From a newer kit, or a mistake that is in the log.
        else -> {}
    }
}

private fun gap(part: Part, usual: Dp) = when (part.text("gap")) {
    "none" -> 0.dp
    "small" -> 7.dp
    "medium" -> 12.dp
    "large" -> 24.dp
    else -> usual
}

/** What lies one below the other. */
@Composable
fun ColumnScope.Stack(part: Part, at: String) = part.children.forEachIndexed { ix, child ->
    key(child.id ?: ix) {
        // As wide as they are, at the start.
        val short = child.type in setOf("button", "badge", "icon") || (child.type == "choice" && child["label"] == null)
        PartView(child, "$at/$ix", if (child.grows) Modifier.weight(1f).fillMaxWidth() else if (short) Modifier else Modifier.fillMaxWidth())
    }
}

@Composable
private fun Line(part: Part, at: String, modifier: Modifier) {
    val gap = gap(part, 9.dp)
    val pad = if (part.flag("pad")) Modifier.padding(12.dp) else Modifier
    if (part.flag("wrap")) {
        FlowRow(modifier.then(pad), Arrangement.spacedBy(gap), Arrangement.spacedBy(gap)) {
            part.children.forEachIndexed { ix, child -> key(child.id ?: ix) { PartView(child, "$at/$ix") } }
        }
        return
    }
    val across = when (part.text("align")) {
        "center" -> Arrangement.spacedBy(gap, Alignment.CenterHorizontally)
        "end" -> Arrangement.spacedBy(gap, Alignment.End)
        "between" -> Arrangement.SpaceBetween
        else -> Arrangement.spacedBy(gap)
    }
    val high = if (part.text("align") == "start") Alignment.Top else Alignment.CenterVertically
    val all = part.children.withIndex().toList()
    val apart = all.indexOfFirst { it.value.type == "space" }
    Row(modifier.then(pad), across, high) {
        if (apart < 0) return@Row Beside(all, at)
        // What is before the gap has all the room that what comes after it leaves.
        Row(Modifier.weight(1f), Arrangement.spacedBy(gap), high) { Beside(all.take(apart), at) }
        Row(Modifier, Arrangement.spacedBy(gap), high) { Beside(all.drop(apart + 1), at) }
    }
}

@Composable
private fun RowScope.Beside(all: List<IndexedValue<Part>>, at: String) = all.forEach { (ix, child) ->
    key(child.id ?: ix) {
        val room = when {
            child.grow || child.grows || child.type in setOf("space", "search", "input") -> Modifier.weight(1f)
            // Gives way to what is beside it, rather than push that out.
            child.type == "text" || child.type == "column" -> Modifier.weight(1f, fill = false)
            else -> Modifier
        }
        PartView(child, "$at/$ix", room)
    }
}

@Composable
private fun Section(part: Part, at: String, modifier: Modifier) {
    val held = LocalHeld.current
    val folds = part["folded"] != null
    val folded = folds && held.folded[at] ?: part.flag("folded")
    Column(modifier, Arrangement.spacedBy(8.dp)) {
        Row(
            Modifier.fillMaxWidth().then(if (folds) Modifier.press { held.folded[at] = !folded } else Modifier).heightIn(min = 32.dp),
            Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
        ) {
            if (folds) Arrow(!folded)
            Txt(part.text("title"), Modifier.semantics { heading() }, size = 14.sp, color = colors.muted, weight = FontWeight.Medium, lines = 1)
            Txt(part.text("detail"), Modifier.weight(1f), size = 13.sp, color = colors.faint, lines = 1)
            part.part("action")?.let { PartView(it, "$at/action") }
        }
        if (!folded) Stack(part, at)
    }
}

/** A list, and what is chosen in it: side by side where there is room, or else one after the other. */
@Composable
private fun Split(part: Part, at: String, modifier: Modifier) = BoxWithConstraints(modifier.fillMaxSize()) {
    val held = LocalHeld.current
    val detail = part.part("detail")
    val list = part.part("list") ?: return@BoxWithConstraints
    val back = { held.act(part["back"]) }
    if (maxWidth >= 640.dp && detail != null) {
        val share = (part.number("ratio") ?: 0.5).coerceIn(0.2, 0.8).toFloat()
        BackHandler(onBack = back)
        Row(Modifier.fillMaxSize()) {
            PartView(list, "$at/list", Modifier.weight(share).fillMaxHeight())
            Box(Modifier.padding(horizontal = 12.dp).width(1.dp).fillMaxHeight().background(colors.hairline))
            Box(Modifier.weight(1f - share).fillMaxHeight()) {
                Whole(detail, "$at/detail")
                RoundButton("close", "Close", Modifier.align(Alignment.TopEnd), glyph = 15.dp, onTap = back)
            }
        }
        return@BoxWithConstraints
    }
    Swap(detail, Modifier.fillMaxSize(), key = { it != null }, at = { if (it == null) 0 else 1 }) { shown ->
        if (shown == null) PartView(list, "$at/list", Modifier.fillMaxSize())
        else Column(Modifier.fillMaxSize()) {
            BackHandler(onBack = back)
            RoundButton("back", "Back to the list", Modifier.offset(x = (-10).dp), onTap = back)
            Box(Modifier.weight(1f)) { Whole(shown, "$at/detail") }
        }
    }
}

@Composable
private fun Whole(part: Part, at: String) =
    if (part.grows) PartView(part, at, Modifier.fillMaxSize())
    else Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) { PartView(part, at, Modifier.fillMaxWidth()) }

@Composable
private fun Tabs(part: Part, modifier: Modifier) {
    val held = LocalHeld.current
    val options = part.parts("options")
    val slide = remember { Slide() }
    slide.Follow(said(part["value"] ?: options.firstOrNull()?.get("id")))
    Row(modifier.horizontalScroll(rememberScrollState()).then(slide.behind(Lit.Row.look, 11.dp)), Arrangement.spacedBy(2.dp)) {
        options.forEach { option ->
            val id = said(option["id"])
            val on = id == said(part["value"] ?: options.first()["id"])
            Box(Modifier.tap { held.act(part["do"], option["id"]) }.height(44.dp), Alignment.Center) {
                Row(slide.place(id).height(34.dp).padding(horizontal = 12.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
                    val color = if (on) colors.text else colors.muted
                    option.some("icon")?.let { Icon(it, size = 16.dp, color = color) }
                    Txt(option.text("title"), size = 14.5.sp, weight = FontWeight.Medium, color = color, lines = 1)
                    option["badge"]?.let { Txt(said(it), size = 12.5.sp, color = colors.faint, lines = 1) }
                }
            }
        }
    }
}

// --- to read ---

@Composable
private fun Words(part: Part, modifier: Modifier) {
    val (size, weight) = when (part.text("size")) {
        "small" -> 13.5.sp to FontWeight.Normal
        "heading" -> 18.sp to FontWeight.SemiBold
        "title" -> 23.sp to FontWeight.SemiBold
        "large" -> 34.sp to FontWeight.SemiBold
        else -> 15.5.sp to FontWeight.Normal
    }
    val align = when (part.text("align")) { "center" -> TextAlign.Center; "end" -> TextAlign.End; else -> TextAlign.Start }
    Txt(
        said(part["text"]), modifier, size, tone(part.text("tone")) ?: colors.text, if (part.flag("strong")) FontWeight.SemiBold else weight,
        part.number("lines")?.toInt() ?: Int.MAX_VALUE, align, if (part.flag("mono")) Mono else FontFamily.Default,
    )
}

/** Also what stands in a list: a text, or one with a tone. */
@Composable
fun Badge(part: Part, modifier: Modifier = Modifier) {
    val color = tone(part.text("tone"))
    Row(
        modifier.clip(RoundedCornerShape(7.dp)).background(color?.copy(alpha = 0.16f) ?: colors.active).padding(horizontal = 8.dp, vertical = 3.dp),
        Arrangement.spacedBy(5.dp), Alignment.CenterVertically,
    ) {
        part.some("icon")?.let { Icon(it, size = 12.dp, color = color ?: colors.muted) }
        Txt(said(part["text"]), Modifier.widthIn(max = 220.dp), size = 12.5.sp, weight = FontWeight.Medium, color = color ?: colors.soft, lines = 1)
    }
}

@Composable
private fun Progress(part: Part, modifier: Modifier) {
    val label = part.some("label")
    val share = part.number("value")?.toFloat()?.coerceIn(0f, 1f)
    if (share == null) {
        Column(modifier.padding(vertical = 20.dp), Arrangement.spacedBy(12.dp), Alignment.CenterHorizontally) {
            Working()
            if (label != null) Txt(label, size = 13.5.sp, color = colors.muted)
        }
        return
    }
    Column(modifier, Arrangement.spacedBy(7.dp)) {
        if (label != null) Txt(label, size = 13.5.sp, color = colors.muted)
        Box(Modifier.fillMaxWidth().height(6.dp).clip(CircleShape).background(colors.active)) {
            Box(Modifier.fillMaxWidth(share).fillMaxHeight().clip(CircleShape).background(tone(part.text("tone")) ?: colors.accent))
        }
    }
}

@Composable
private fun Facts(part: Part, modifier: Modifier) {
    val held = LocalHeld.current
    Column(modifier, Arrangement.spacedBy(9.dp)) {
        part.parts("items").forEach { item ->
            val action = item["do"]
            Row(if (action != null) Modifier.tap { held.act(action) } else Modifier, Arrangement.spacedBy(14.dp)) {
                Txt(said(item["label"]), Modifier.width(110.dp), color = colors.muted, lines = 2)
                val color = tone(item.text("tone")) ?: if (action != null) colors.accent else colors.text
                Txt(said(item["value"]), Modifier.weight(1f), color = color, family = if (item.flag("mono")) Mono else FontFamily.Default)
            }
        }
    }
}

@Composable
private fun Empty(part: Part, at: String, modifier: Modifier) = Column(
    modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 48.dp), Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally,
) {
    part.some("icon")?.let {
        Box(Modifier.padding(bottom = 10.dp).size(60.dp).lit(Lit.Button, RoundedCornerShape(19.dp)), Alignment.Center) { Icon(it, size = 27.dp, color = colors.soft) }
    }
    Txt(part.text("title"), size = 17.sp, weight = FontWeight.Medium, align = TextAlign.Center)
    part.some("detail")?.let { Txt(it, color = colors.muted, align = TextAlign.Center) }
    part.part("action")?.let { Box(Modifier.padding(top = 14.dp)) { PartView(it, "$at/action") } }
}

/** Code, or what changed in it. Only the lines in sight are made. */
@Composable
private fun Written(part: Part, at: String, modifier: Modifier) {
    val held = LocalHeld.current
    val isDiff = part.type == "diff"
    val lines = part.list("lines")
    val start = part.number("start")?.toInt() ?: 1
    val list = held.list(at)
    val side = rememberScrollState()
    if (part.flag("follow")) LaunchedEffect(lines.size) { if (lines.isNotEmpty()) list.scrollToItem(lines.size - 1) }
    val room = if (part.grow) modifier else modifier.heightIn(max = 460.dp)
    // All lines go sideways together, so each has room for the longest.
    val longest = remember(part) { if (isDiff) 0 else lines.maxOfOrNull { it.jsonArray[0].jsonPrimitive.content.length } ?: 0 }
    LazyColumn(room.fillMaxWidth().lit(Lit.Card, RoundedCornerShape(16.dp)), list, contentPadding = PaddingValues(vertical = 9.dp)) {
        items(lines.size) { ix ->
            if (isDiff) {
                DiffRow(remember(lines[ix]) { json.decodeFromJsonElement<DiffLine>(lines[ix]) }, Modifier)
                return@items
            }
            val (text, tokens) = lines[ix].jsonArray
            Row {
                Txt("${start + ix}", Modifier.width(40.dp).padding(end = 9.dp), size = 11.5.sp, family = Mono, color = colors.faint, align = TextAlign.End, height = 1.66.em)
                @Suppress("UNCHECKED_CAST")
                val colored = coloured(text.jsonPrimitive.content.ifEmpty { " " }, tokens.jsonArray as List<List<JsonElement>>)
                Box(Modifier.weight(1f).horizontalScroll(side)) {
                    Txt(colored, Modifier.widthIn(min = (longest * 7.8f).dp).padding(end = 16.dp), size = 12.5.sp, family = Mono, color = colors.soft, height = 1.53.em)
                }
            }
        }
    }
}

/** Small pictures of files, the last ones looked at. */
private val shots = object : LinkedHashMap<String, ImageBitmap>(64, 0.75f, true) {
    override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, ImageBitmap>) = size > 160
}

/** A picture of a file: null while it is on its way, and false if there is none. */
@Composable
fun shot(path: String, entry: String?, side: Int): Pair<ImageBitmap?, Boolean> {
    val store = LocalHeld.current.store
    val key = "$path\n${entry.orEmpty()}\n$side"
    var image by remember(key) { mutableStateOf(shots[key]) }
    var gone by remember(key) { mutableStateOf(false) }
    LaunchedEffect(key, store.connected) {
        if (image != null || !store.connected) return@LaunchedEffect
        val made = withContext(Dispatchers.IO) {
            runCatching { bitmapOf(load(store.address(Thing(path, entry), side)!!), side) }.getOrNull()
        }
        if (made == null) gone = true else {
            shots[key] = made
            image = made
        }
    }
    return image to gone
}

private fun bitmapOf(bytes: ByteArray, side: Int): ImageBitmap? =
    (decode(bytes, side) as? android.graphics.drawable.BitmapDrawable)?.bitmap?.let { if (it.config == Bitmap.Config.HARDWARE) it.copy(Bitmap.Config.ARGB_8888, false) else it }?.asImageBitmap()

@Composable
private fun Shown(part: Part, modifier: Modifier) {
    val held = LocalHeld.current
    val (path, entry) = part.text("path") to part.some("entry")
    val (image, gone) = shot(path, entry, part.number("side")?.toInt() ?: if (part.grow) 1800 else 1000)
    val open = { part["do"]?.let { held.act(it) } ?: run { held.store.viewing = Viewing(listOf(Thing(path, entry)), 0) } }
    val high = part.number("height")?.dp
    val shape = if (part.flag("round")) CircleShape else RoundedCornerShape(14.dp)
    when {
        image != null -> Box(modifier, Alignment.Center) {
            val room = if (part.grow) Modifier.fillMaxSize() else if (high != null) Modifier.fillMaxWidth().height(high) else Modifier.heightIn(max = 420.dp)
            Image(image, part.text("alt").ifEmpty { "Picture" }, Modifier.tap(shrink = 0.985f, onTap = open).then(room).clip(shape), contentScale = if (high != null) ContentScale.Crop else ContentScale.Fit)
        }
        gone -> Row(modifier.padding(vertical = 8.dp), Arrangement.spacedBy(9.dp), Alignment.CenterVertically) {
            FileIcon(path)
            Txt(part.some("alt") ?: path.substringAfterLast('/'), color = colors.faint, lines = 1)
        }
        else -> Box(modifier.fillMaxWidth().height(high ?: 160.dp).clip(shape).background(colors.raised))
    }
}

/** A film or a sound: its first picture, and a way to play it. */
@Composable
private fun Film(part: Part, modifier: Modifier) {
    val held = LocalHeld.current
    val (path, entry) = part.text("path") to part.some("entry")
    val (image, _) = shot(path, entry, 1000)
    Box(
        modifier.tap(label = "Play", shrink = 0.985f) { held.store.viewing = Viewing(listOf(Thing(path, entry)), 0) }.heightIn(min = 130.dp)
            .then(if (image == null) Modifier.fillMaxWidth().lit(Lit.Card, RoundedCornerShape(16.dp)) else Modifier),
        Alignment.Center,
    ) {
        if (image != null) Image(image, null, Modifier.heightIn(max = 380.dp).clip(RoundedCornerShape(16.dp)), contentScale = ContentScale.Fit)
        Box(Modifier.size(58.dp).bead(), Alignment.Center) { Icon("play", size = 24.dp, color = Color.White) }
    }
}

private val SERIES = listOf("blue", "green", "orange", "purple", "red", "yellow")

private fun short(value: Double, unit: String): String {
    val size = kotlin.math.abs(value)
    val number = when {
        size >= 1e9 -> "%.1fB".format(value / 1e9)
        size >= 1e6 -> "%.1fM".format(value / 1e6)
        size >= 1e4 -> "%.0fk".format(value / 1e3)
        size >= 10 || value % 1 == 0.0 -> "%.0f".format(value)
        else -> "%.2f".format(value)
    }
    return if (unit.isEmpty()) number else "$number $unit"
}

@Composable
private fun Chart(part: Part, modifier: Modifier) {
    val accent = colors.accent
    val hairline = colors.hairline
    val series = part.parts("series").mapIndexed { ix, one ->
        val color = tone(one.text("tone")) ?: if (ix == 0) accent else tone(SERIES[ix % SERIES.size]) ?: accent
        Triple(one.text("name"), one.list("values").map { (it as? JsonPrimitive)?.doubleOrNull ?: 0.0 }, color)
    }
    val all = series.flatMap { it.second }
    val low = minOf(0.0, all.minOrNull() ?: 0.0)
    val high = maxOf(0.0, all.maxOrNull() ?: 0.0).let { if (it <= low) low + 1 else it }
    val count = series.maxOfOrNull { it.second.size } ?: 0
    val kind = part.text("kind")
    val tall = (part.number("height") ?: 160.0).dp
    val labels = part.list("labels").map(::said)
    Column(modifier, Arrangement.spacedBy(7.dp)) {
        if (series.count { it.first.isNotEmpty() } > 1) FlowRow(Modifier, Arrangement.spacedBy(14.dp)) {
            series.forEach { (name, _, color) ->
                Row(Modifier, Arrangement.spacedBy(6.dp), Alignment.CenterVertically) { Dot(color); Txt(name, size = 12.5.sp, color = colors.muted) }
            }
        }
        Row(Modifier.height(tall), Arrangement.spacedBy(9.dp)) {
            Canvas(Modifier.weight(1f).fillMaxHeight()) {
                fun y(value: Double) = (size.height * (1 - (value - low) / (high - low))).toFloat()
                val line = 1.dp.toPx()
                for (ix in 0..3) drawRect(hairline, Offset(0f, (size.height - line) * ix / 3), Size(size.width, line))
                series.forEachIndexed { nth, (_, values, color) ->
                    if (kind == "bar") {
                        val room = size.width / count.coerceAtLeast(1)
                        val each = (room * 0.72f / series.size).coerceIn(1f, 52.dp.toPx())
                        val start = (room - each * series.size) / 2
                        values.forEachIndexed { ix, value ->
                            val (above, below) = y(maxOf(value, 0.0)) to y(minOf(value, 0.0))
                            val wide = (each - line).coerceAtLeast(1f)
                            drawRoundRect(color, Offset(room * ix + start + each * nth, above), Size(wide, (below - above).coerceAtLeast(line)), CornerRadius(minOf(each / 4, 5.dp.toPx())))
                        }
                        return@forEachIndexed
                    }
                    if (values.isEmpty()) return@forEachIndexed
                    fun x(ix: Int) = size.width * ix / (count - 1).coerceAtLeast(1)
                    val path = Path().apply { values.forEachIndexed { ix, value -> if (ix == 0) moveTo(x(0), y(value)) else lineTo(x(ix), y(value)) } }
                    if (kind == "area") {
                        val under = Path().apply { addPath(path); lineTo(x(values.lastIndex), y(maxOf(low, 0.0))); lineTo(0f, y(maxOf(low, 0.0))); close() }
                        drawPath(under, Brush.verticalGradient(listOf(color.copy(alpha = 0.34f), color.copy(alpha = 0.04f))))
                    }
                    drawPath(path, color, style = Stroke(2.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round))
                }
            }
            Column(Modifier.fillMaxHeight(), Arrangement.SpaceBetween, Alignment.End) {
                Txt(short(high, part.text("unit")), size = 11.5.sp, color = colors.faint)
                Txt(short(low, part.text("unit")), size = 11.5.sp, color = colors.faint)
            }
        }
        val bars = kind == "bar"
        val step = ((labels.size + (if (bars) 6 else 4)) / (if (bars) 7 else 5)).coerceAtLeast(1)
        // Those of bars each below its own.
        if (labels.isNotEmpty()) Row(Modifier.fillMaxWidth().padding(end = 44.dp), if (bars) Arrangement.Start else Arrangement.SpaceBetween) {
            labels.forEachIndexed { ix, label ->
                if (bars) Txt(if (ix % step == 0) label else "", Modifier.weight(1f), size = 11.5.sp, color = colors.faint, align = TextAlign.Center, lines = 1)
                else if (ix % step == 0) Txt(label, size = 11.5.sp, color = colors.faint, lines = 1)
            }
        }
    }
}
