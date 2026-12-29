package app.tive

import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.gestures.waitForUpOrCancellation
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.zIndex
import kotlin.math.abs
import kotlin.math.roundToLong
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** Ctrl, Alt and Shift for the next key: 0 not held, 1 for one key, 2 until tapped again. */
class HeldKeys {
    var control by mutableIntStateOf(0)
    var alt by mutableIntStateOf(0)
    var shift by mutableIntStateOf(0)

    fun of(id: String) = when (id) { "control" -> control; "alt" -> alt; else -> shift }

    fun set(id: String, to: Int) = when (id) { "control" -> control = to; "alt" -> alt = to; else -> shift = to }

    fun used() {
        if (control == 1) control = 0
        if (alt == 1) alt = 0
        if (shift == 1) shift = 0
    }
}

/** Held, it goes on until it is let go, as on a keyboard. */
private fun Modifier.repeats(wait: Long, every: Long, onTap: () -> Unit) = composed {
    val again by rememberUpdatedState(onTap)
    pointerInput(wait, every) {
        awaitEachGesture {
            awaitFirstDown(requireUnconsumed = false)
            var pause = wait
            while (true) {
                val up = withTimeoutOrNull(pause) { waitForUpOrCancellation(PointerEventPass.Initial); true }
                if (up == true) break
                again()
                pause = every
            }
        }
    }
}

@Composable
private fun Cap(text: String, modifier: Modifier = Modifier, state: Int = 0) = Box(
    modifier.heightIn(min = 40.dp).widthIn(min = 44.dp)
        .then(RoundedCornerShape(12.dp).let { if (state > 0) Modifier.lit(colors.accent, it) else Modifier.lit(Lit.Quiet, it) }).padding(horizontal = 11.dp),
    Alignment.Center,
) {
    Txt(text, size = 14.sp, color = if (state > 0) Color.White else colors.soft, weight = FontWeight.Medium, lines = 1)
    // Held for more than one key.
    if (state == 2) Box(Modifier.align(Alignment.BottomCenter).padding(bottom = 5.dp).size(14.dp, 2.dp).lit(Color.White, RoundedCornerShape(1.dp)))
}

/** The arrows as a stick: pulled to a side it goes that way, the further the faster. */
@Composable
private fun Stick(store: Store, every: Long, onKey: (String) -> Unit) {
    val press by rememberUpdatedState(onKey)
    var pull by remember { mutableStateOf(Offset.Zero) }
    var held by remember { mutableStateOf(false) }
    val density = LocalDensity.current
    val (least, most) = with(density) { 9.dp.toPx() to 60.dp.toPx() }
    val way = when {
        !held || pull.getDistance() < least -> null
        abs(pull.x) > abs(pull.y) -> if (pull.x > 0) "right" else "left"
        else -> if (pull.y > 0) "down" else "up"
    }
    LaunchedEffect(way) {
        if (way == null) return@LaunchedEffect
        store.feel(Feel.Step)
        press(way)
        delay(260)
        while (true) {
            press(way)
            // Up and down are lines, which one wants to count.
            val slow = if (way == "up" || way == "down") 3.2f else 2.4f
            val share = ((pull.getDistance() - least) / (most - least)).coerceIn(0f, 1f)
            delay((every * (slow - (slow - 0.8f) * share)).roundToLong())
        }
    }
    Box(
        Modifier.size(56.dp, 40.dp).lit(if (held) Lit.Row else Lit.Quiet, RoundedCornerShape(20.dp)).tap(label = "Stick for the arrows: pull it to a side", shrink = 1f, felt = false) {}
            .pointerInput(Unit) {
                awaitEachGesture {
                    val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                    down.consume()
                    held = true
                    pull = Offset.Zero
                    try {
                        while (true) {
                            val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: break
                            pull += change.positionChange()
                            // The row would scroll along otherwise.
                            change.consume()
                            if (!change.pressed) break
                        }
                    } finally {
                        held = false
                        pull = Offset.Zero
                    }
                }
            },
        Alignment.Center,
    ) {
        val (dx, dy) = with(density) { pull.x.coerceIn(-12.dp.toPx(), 12.dp.toPx()) to pull.y.coerceIn(-7.dp.toPx(), 7.dp.toPx()) }
        Box(Modifier.graphicsLayer { translationX = dx; translationY = dy }) { Icon("move", size = 18.dp, color = if (held) colors.text else colors.soft) }
    }
}

/** The keys that a phone's keyboard does not have, as the user arranged them. */
@Composable
fun KeyRow(
    store: Store, nav: Navigator, held: HeldKeys,
    press: (name: String, text: String?, control: Boolean, shift: Boolean, alt: Boolean) -> Unit, onKeyboard: () -> Unit,
) {
    val context = LocalContext.current.applicationContext
    val bar = store.bar
    fun name(key: BarKey) = if (bar.signs && key.sign.isNotEmpty()) key.sign else key.name
    fun hit(key: BarKey) {
        // Words of one's own are typed as they are; a line break in them is Enter.
        if (key.key.isEmpty() || (key.own && key.text.isNotEmpty())) key.text.split('\n').forEachIndexed { ix, part ->
            if (ix > 0) press("enter", null, false, false, false)
            if (part.isNotEmpty()) store.terminal("key", "key" to JsonPrimitive(""), "text" to JsonPrimitive(part))
        } else press(key.key, key.text.ifEmpty { key.key.takeIf { it.length == 1 } }, key.control, key.shift, key.alt)
    }
    Row(Modifier.fillMaxWidth().padding(end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Row(
            Modifier.weight(1f).horizontalScroll(rememberScrollState()).padding(horizontal = 8.dp, vertical = 7.dp),
            Arrangement.spacedBy(6.dp),
        ) {
            bar.shown.forEach { key ->
                key(key.id) {
                    when (key.kind) {
                        "sticky" -> {
                            val state = held.of(key.id)
                            Cap(name(key), Modifier.tap(label = key.name, shrink = 0.92f, onHold = { held.set(key.id, 2) }) { held.set(key.id, if (state == 0) 1 else 0) }, state)
                        }
                        "stick" -> Stick(store, bar.every) { press(it, null, false, false, false) }
                        "paste" -> Cap(name(key), Modifier.tap(label = "Paste", shrink = 0.92f) { paste(store, context) })
                        "keyboard" -> Box(Modifier.tap(label = "Keyboard", shrink = 0.92f, onTap = onKeyboard).size(44.dp, 40.dp).lit(Lit.Quiet, RoundedCornerShape(12.dp)), Alignment.Center) {
                            Icon("keyboard", size = 18.dp, color = colors.soft)
                        }
                        else -> {
                            val again = if (key.repeats) Modifier.repeats(bar.wait, bar.every) { hit(key) } else Modifier
                            Cap(name(key), again.tap(label = key.name, shrink = 0.92f, onHold = if (key.repeats) ({}) else null) { hit(key) })
                        }
                    }
                }
            }
            Box(Modifier.tap(label = "Arrange the keys", shrink = 0.92f) { nav.sheet = Sheet.Keys }.size(44.dp, 40.dp), Alignment.Center) { Icon("sliders", size = 17.dp, color = colors.faint) }
        }
        // Beside the keys, which scroll, so that it is always there.
        RoundButton("chat", "Add to message", lit = Lit.Quiet) {
            quote("From the terminal:", "", store.terminalText())
            nav.place = null
        }
    }
}

private fun paste(store: Store, context: android.content.Context) {
    val clip = context.getSystemService(android.content.ClipboardManager::class.java).primaryClip ?: return
    val item = clip.getItemAt(0)
    val picture = item.uri?.takeIf { clip.description.hasMimeType("image/*") }
    if (picture == null) {
        val text = item.coerceToText(context)?.toString() ?: return
        val paste = { store.terminal("paste", "text" to JsonPrimitive(text)) }
        val lines = text.trimEnd().lines().size
        if (lines == 1) paste()
        else store.questions += Question(
            "Paste $lines lines?", "A terminal may run each of them at once.\n\n" + text.trim().take(300), "Paste", kind = Question.Kind.Link,
        ) { paste() }
    } else picking.launch {
        val file = attach(context, picture)?.takeIf { !it.isText }
        if (file == null) store.toast = "That picture could not be read"
        else store.terminal("picture", "mimeType" to JsonPrimitive(file.mime), "data" to JsonPrimitive(file.data))
    }
}

private fun Store.changeBar(vararg fields: Pair<String, JsonElement>) = changeBar(JsonObject(fields.toMap()))

/** Which keys there are above the keyboard, in which order, and those of one's own. */
@Composable
fun KeysSheet(store: Store) {
    val bar = store.bar
    // While one is being moved, the order is only here.
    var order by remember(bar.shown) { mutableStateOf(bar.shown) }
    var making by remember { mutableStateOf<BarKey?>(null) }
    making?.let { key -> return MakeKey(store, key) { making = null } }
    fun keep(next: List<BarKey>) = store.changeBar("shown" to JsonArray(next.map { JsonPrimitive(it.id) }))
    val high = with(LocalDensity.current) { 48.dp.toPx() }
    Column(Modifier.fillMaxHeight(0.86f).verticalScroll(rememberScrollState()).padding(horizontal = 8.dp)) {
        SheetTitle("Keys above the keyboard")
        var moving by remember { mutableStateOf<String?>(null) }
        var by by remember { mutableFloatStateOf(0f) }
        order.forEach { key ->
            key(key.id) {
                val isMoving = moving == key.id
                Row(
                    Modifier.zIndex(if (isMoving) 1f else 0f).graphicsLayer { translationY = if (isMoving) by else 0f }
                        .fillMaxWidth().then(if (isMoving) Modifier.lit(Lit.Menu, RoundedCornerShape(14.dp)) else Modifier).height(48.dp).padding(start = 14.dp),
                    Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
                ) {
                    Box(Modifier.widthIn(min = 64.dp)) { Cap(if (bar.signs && key.sign.isNotEmpty()) key.sign else key.name) }
                    Txt(about(key), Modifier.weight(1f), size = 14.sp, color = colors.muted, lines = 1)
                    if (key.own) RoundButton("edit", "Change ${key.name}", size = 36.dp, glyph = 15.dp, color = colors.faint) { making = key }
                    RoundButton("minimize", "Take ${key.name} away", size = 36.dp, glyph = 15.dp, color = colors.faint) { keep(order - key) }
                    val drag = rememberDraggableState { more ->
                        by += more
                        val at = order.indexOfFirst { it.id == key.id }
                        val to = if (by > high / 2) at + 1 else if (by < -high / 2) at - 1 else at
                        if (to != at && to in order.indices) {
                            order = order.toMutableList().apply { add(to, removeAt(at)) }
                            by -= (to - at) * high
                            store.feel(Feel.Step)
                        }
                    }
                    Box(
                        Modifier.size(44.dp, 48.dp).draggable(drag, Orientation.Vertical, startDragImmediately = true, onDragStarted = { moving = key.id; by = 0f }, onDragStopped = { moving = null; by = 0f; keep(order) }),
                        Alignment.Center,
                    ) { Icon("list", size = 17.dp, color = colors.muted) }
                }
            }
        }
        Option("Make your own", "Words to type, or keys pressed together", "plus") { making = BarKey() }
        Heading("More")
        @OptIn(ExperimentalLayoutApi::class)
        FlowRow(Modifier.padding(horizontal = 6.dp), Arrangement.spacedBy(6.dp), Arrangement.spacedBy(6.dp)) {
            bar.others.forEach { key -> Cap(key.name, Modifier.tap(label = "Add ${key.name}", shrink = 0.92f) { keep(order + key) }) }
        }
        Heading("How they work")
        Row(Modifier.padding(start = 14.dp, end = 8.dp).heightIn(min = 52.dp), verticalAlignment = Alignment.CenterVertically) {
            Txt("Signs instead of names", Modifier.weight(1f), size = 16.sp)
            Toggle(bar.signs, "Signs instead of names") { store.changeBar("signs" to JsonPrimitive(it)) }
        }
        Row(Modifier.padding(start = 14.dp, end = 8.dp).heightIn(min = 52.dp), verticalAlignment = Alignment.CenterVertically) {
            Txt("Held keys go on", Modifier.weight(1f), size = 16.sp)
            Choices(listOf("Slow", "Usual", "Fast"), bar.speed) { store.changeBar("speed" to JsonPrimitive(it)) }
        }
        if (!bar.isUsual) Option("As they were at first", icon = "undo") { store.changeBar("usual" to JsonPrimitive(true)) }
    }
}

private fun about(key: BarKey) = when {
    key.kind == "sticky" -> "For one key. Hold it to lock"
    key.kind == "stick" -> "Arrows, by pulling"
    key.kind == "paste" -> "What is on the clipboard"
    key.kind == "keyboard" -> "Shows and hides it"
    key.own && key.text.isNotEmpty() -> "Types ${key.text.replace("\n", " ⏎")}"
    key.repeats -> "Goes on while held"
    else -> ""
}

@Composable
private fun MakeKey(store: Store, start: BarKey, done: () -> Unit) = Column(Modifier.padding(horizontal = 14.dp), Arrangement.spacedBy(12.dp)) {
    var presses by remember { mutableStateOf(start.key.isNotEmpty() && start.text.isEmpty() && start.own) }
    var name by remember { mutableStateOf(start.name) }
    var text by remember { mutableStateOf(start.text.removeSuffix("\n")) }
    var enter by remember { mutableStateOf(start.text.endsWith("\n")) }
    var key by remember { mutableStateOf(start.key.takeIf { start.own }.orEmpty()) }
    var held by remember { mutableStateOf(Triple(start.control, start.alt, start.shift)) }
    androidx.activity.compose.BackHandler(onBack = done)
    Txt(if (start.own) "Change it" else "Make your own", size = 20.sp, weight = FontWeight.SemiBold)
    Choices(listOf("Types words", "Presses keys"), if (presses) 1 else 0) { presses = it == 1 }
    val plain = androidx.compose.foundation.text.KeyboardOptions(androidx.compose.ui.text.input.KeyboardCapitalization.None, autoCorrectEnabled = false)
    if (presses) {
        Row(Modifier, Arrangement.spacedBy(6.dp)) {
            val (control, alt, shift) = held
            Cap("ctrl", Modifier.tap { held = held.copy(first = !control) }, if (control) 1 else 0)
            Cap("alt", Modifier.tap { held = held.copy(second = !alt) }, if (alt) 1 else 0)
            Cap("shift", Modifier.tap { held = held.copy(third = !shift) }, if (shift) 1 else 0)
        }
        Field(key, "A letter, or: enter, tab, up, f5…", keys = plain) { key = it }
    } else {
        Field(text, "Such as git status", keys = plain) { text = it }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Txt("Enter after it", Modifier.weight(1f), size = 16.sp)
            Toggle(enter, "Enter after it") { enter = it }
        }
    }
    Field(name, "What it says, if not the same") { name = it }
    val isReady = if (presses) key.isNotBlank() else text.isNotEmpty()
    Pill("Save", Modifier.fillMaxWidth(), primary = true, enabled = isReady) {
        val (control, alt, shift) = held
        store.changeBar(
            "own" to JsonObject(mapOf(
                "id" to JsonPrimitive(start.id), "name" to JsonPrimitive(name), "key" to JsonPrimitive(if (presses) key else ""),
                "text" to JsonPrimitive(if (presses) "" else text + if (enter) "\n" else ""),
                "control" to JsonPrimitive(presses && control), "alt" to JsonPrimitive(presses && alt), "shift" to JsonPrimitive(presses && shift),
            )),
        )
        done()
    }
    if (start.own) Pill("Remove", Modifier.fillMaxWidth(), color = colors.removed) {
        store.changeBar("drop" to JsonPrimitive(start.id))
        done()
    }
}
