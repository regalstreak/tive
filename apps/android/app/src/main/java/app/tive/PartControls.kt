package app.tive

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull

@Composable
fun PartButton(part: Part, modifier: Modifier = Modifier) {
    val held = LocalHeld.current
    val question = part.some("confirm")
    var asks by remember { mutableStateOf(false) }
    LaunchedEffect(asks) { if (asks) { delay(5000); asks = false } }
    val enabled = !part.flag("disabled")
    val icon = part.some("icon")
    val label = if (asks) question.orEmpty() else part.text("label")
    val primary = part.flag("primary") && !asks
    val quiet = part.text("tone") == "muted" && !asks
    val color = if (asks) colors.removed else if (primary) Color.White else tone(part.text("tone")) ?: colors.text
    val tap = {
        if (question != null && !asks) asks = true else {
            asks = false
            held.act(part["do"])
        }
    }
    val dim = Modifier.graphicsLayer { alpha = if (enabled) 1f else 0.45f }
    if (label.isEmpty()) {
        RoundButton(icon ?: "puzzle", part.some("id") ?: "Button", modifier.then(dim), glyph = 19.dp, color = color) { if (enabled) tap() }
        return
    }
    val shape = RoundedCornerShape(14.dp)
    val look = if (quiet) Modifier else if (primary) Modifier.lit(colors.accent, shape) else Modifier.lit(Lit.Quiet, shape)
    Row(
        modifier.then(dim).tap(enabled, onTap = tap).heightIn(min = 42.dp).then(look).padding(horizontal = if (quiet) 6.dp else 16.dp),
        Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), Alignment.CenterVertically,
    ) {
        if (icon != null && !asks) Icon(icon, size = 17.dp, color = color)
        Txt(label, weight = FontWeight.Medium, color = color, lines = 1)
    }
}

/** Keeps a choice until the form is sent, or tells it at once. */
@Composable
private fun chooser(part: Part, at: String): Pair<JsonElement?, (JsonElement) -> Unit> {
    val held = LocalHeld.current
    if (!LocalInForm.current) return part["value"] to { held.act(part["do"], it) }
    DisposableEffect(at) { onDispose { held.values.remove(at) } }
    return (held.values[at] ?: part["value"]) to { held.values[at] = it }
}

@Composable
fun Switch(part: Part, at: String, modifier: Modifier) {
    val (value, choose) = chooser(part, at)
    Row(modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Txt(part.text("label"), size = 15.5.sp)
            part.some("detail")?.let { Txt(it, size = 13.5.sp, color = colors.muted) }
        }
        Toggle((value as? JsonPrimitive)?.booleanOrNull == true, part.text("label")) { if (!part.flag("disabled")) choose(JsonPrimitive(it)) }
    }
}

@Composable
fun Choice(part: Part, at: String, modifier: Modifier) {
    val held = LocalHeld.current
    val (value, choose) = chooser(part, at)
    val options = part.list("options").map { if (it is JsonObject) Part(it).let { option -> (option["id"] ?: JsonNull) to option.text("title") } else it to said(it) }
    val label = part.some("label")
    val control: @Composable () -> Unit = {
        if (options.size <= 4 && options.sumOf { it.second.length + 3 } < 34) {
            Choices(options.map { it.second }, options.indexOfFirst { it.first == value }) { choose(options[it].first) }
        } else {
            val chosen = options.firstOrNull { it.first == value }?.second ?: "Choose"
            Row(
                Modifier.tap {
                    val items = options.map { (id, title) -> Part(JsonObject(mapOf("title" to JsonPrimitive(title), "value" to id, "chosen" to JsonPrimitive(id == value)))) }
                    held.menu(label ?: "Choose", items) { choose(it["value"] ?: JsonNull) }
                }.heightIn(min = 40.dp).lit(Lit.Quiet, RoundedCornerShape(13.dp)).padding(start = 14.dp, end = 11.dp),
                Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
            ) {
                Txt(chosen, Modifier.widthIn(max = 230.dp), size = 14.5.sp, lines = 1)
                Icon("down", size = 13.dp)
            }
        }
    }
    if (label == null) Box(modifier) { control() }
    else Row(modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Txt(label, Modifier.weight(1f), size = 15.5.sp)
        control()
    }
}

@Composable
fun Input(part: Part, at: String, modifier: Modifier) {
    val held = LocalHeld.current
    val inForm = LocalInForm.current
    val searches = part.type == "search"
    val given = said(part["value"])
    var typed by remember(at) { mutableStateOf(given) }
    // What the plugin knows of it, by having said it or having been told.
    var known by remember(at) { mutableStateOf(given) }
    var last by remember(at) { mutableStateOf(given) }
    var typing by remember { mutableStateOf(false) }
    val live = if (searches) part["do"] else part["change"]
    LaunchedEffect(given) {
        if (given == last) return@LaunchedEffect
        last = given
        // What comes back while one types is older than what is there.
        if (!typing || live == null) {
            typed = given
            known = given
        }
    }
    if (inForm) DisposableEffect(at) { onDispose { held.values.remove(at) } }
    else if (live != null) LaunchedEffect(typed) {
        delay(180)
        if (typed != known) {
            known = typed
            held.act(live, JsonPrimitive(typed))
        }
    }
    fun change(text: String) {
        typed = text
        if (inForm) held.values[at] = JsonPrimitive(text)
    }
    fun leave(sent: Boolean) {
        val does = part["do"]
        if (inForm || searches || does == null || (!sent && typed == known)) return
        known = typed
        held.act(does, JsonPrimitive(typed))
        // One that adds something is empty again after that, as it was given.
        if (sent && given.isEmpty()) {
            typed = ""
            known = ""
        }
    }
    val focus = Modifier.onFocusChanged {
        if (typing && !it.hasFocus) leave(false)
        typing = it.hasFocus
    }
    if (searches) return Search(typed, modifier.then(focus), part.some("hint") ?: "Search") { change(it) }
    Column(modifier.then(focus), Arrangement.spacedBy(6.dp)) {
        part.some("label")?.let { Txt(it, size = 13.5.sp, color = colors.muted) }
        val lines = part.number("lines")?.toInt() ?: 1
        val secret = part.flag("secret")
        val keys = KeyboardOptions(keyboardType = if (secret) KeyboardType.Password else KeyboardType.Text, imeAction = if (lines > 1) ImeAction.Default else ImeAction.Done)
        Field(typed, part.text("hint"), single = lines == 1, lines = lines, keys = keys, secret = secret, onDone = { leave(true) }) { change(it) }
    }
}

/** What in a form has a value. */
private fun inputs(part: Part): List<Part> =
    part.children.flatMap { if (it.type in setOf("input", "toggle", "choice")) listOf(it) else inputs(it) }

@Composable
fun Form(part: Part, at: String, modifier: Modifier) {
    val held = LocalHeld.current
    // Its own buttons stand beside the one that sends.
    val (buttons, fields) = part.children.withIndex().partition { it.value.type == "button" }
    Column(modifier.fillMaxWidth().lit(Lit.Card, RoundedCornerShape(18.dp)).padding(15.dp), Arrangement.spacedBy(13.dp)) {
        CompositionLocalProvider(LocalInForm provides true) {
            fields.forEach { (ix, child) -> key(child.id ?: ix) { PartView(child, "$at/$ix", Modifier.fillMaxWidth()) } }
        }
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(9.dp, Alignment.End)) {
            buttons.forEach { (ix, child) -> key(child.id ?: ix) { PartButton(child) } }
            Pill(part.some("submit") ?: "Save", primary = true, height = 42.dp) {
                val values = inputs(part).mapNotNull { input -> input.id?.let { id -> id to (held.values["#$id"] ?: input["value"] ?: JsonNull) } }
                held.act(part["do"], JsonObject(values.toMap()))
            }
        }
    }
}
