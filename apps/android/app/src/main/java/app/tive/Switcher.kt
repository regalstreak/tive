package app.tive

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonPrimitive

/** What a tool shows, as a layout calls it. */
private fun Navigator.now(store: Store): String = when (tool) {
    Tool.Changes -> "changes"
    Tool.Files -> "files"
    Tool.Browser -> "browser"
    Tool.Terminal -> store.shell?.let { "terminal:${it.id}" } ?: "terminal"
    Tool.Plugins -> store.view?.let { "view:${it.id}" } ?: "plugins"
}

/** Everything one can swipe through beside the chat: the tools that are always there, and what is open. */
private fun Store.inARow(): List<String> {
    val open = openNow.all.filter { it.kind == "terminal" || it.kind == "view" }.map { it.id }
    return (listOf("changes", "files", "browser") + open).distinct()
}

/** The next thing that is open, or the one before. */
fun Navigator.step(store: Store, by: Int) {
    val all = store.inARow()
    val at = all.indexOf(now(store))
    // From a tool with nothing open in it, on to where its things would be.
    val next = if (at < 0) (if (by > 0) all.first() else all.last()) else all[(at + by).mod(all.size)]
    store.feel(Feel.Step)
    go(store, next)
}

/** Shows a block of the project, whatever it is. */
fun Navigator.go(store: Store, id: String) {
    val key = id.substringAfter(':')
    when (id.substringBefore(':')) {
        "chat" -> place = null
        "changes", "pull" -> show(Tool.Changes)
        "files" -> show(Tool.Files)
        "browser" -> show(Tool.Browser)
        "page" -> {
            store.openNow.all.firstOrNull { it.id == id }?.address?.let { store.wantsPage = it }
            show(Tool.Browser)
        }
        // It works, and there is nothing to show of it.
        "quiet" -> {}
        "terminal" -> {
            if (':' in id) store.meta.cwd?.let { store.chosenShell[it] = key }
            show(Tool.Terminal)
        }
        "plugins" -> show(Tool.Plugins)
        "view" -> store.showView(key)
        "live" -> sheet = Sheet.Live(key)
        "sid" -> {
            place = null
            store.open(key)
        }
    }
}

/** How many things are open, as the tabs of a browser are counted. Only there when there is something to switch to. */
@Composable
fun Opened(store: Store, nav: Navigator) {
    val count = store.openNow.all.count { it.kind != "tool" && it.kind != "chat" }
    if (count == 0) return
    Box(Modifier.tap(label = "$count open, show all", shrink = 0.9f) { nav.sheet = Sheet.Open }.size(48.dp), Alignment.Center) {
        Box(Modifier.sizeIn(minWidth = 22.dp, minHeight = 22.dp).border(1.6.dp, colors.soft, RoundedCornerShape(7.dp)).padding(horizontal = 4.dp), Alignment.Center) {
            Txt("$count", size = 12.sp, color = colors.soft, weight = FontWeight.SemiBold, lines = 1)
        }
    }
}

@Composable
private fun Group(text: String, end: @Composable () -> Unit = {}) = Row(
    Modifier.fillMaxWidth().padding(start = 14.dp, top = 8.dp).heightIn(min = 34.dp), verticalAlignment = Alignment.CenterVertically,
) {
    Txt(text, Modifier.weight(1f).semantics { heading() }, size = 13.5.sp, color = colors.muted, weight = FontWeight.Medium, lines = 1)
    end()
}

@Composable
private fun OpenRow(store: Store, nav: Navigator, block: OpenBlock, isShown: Boolean, close: () -> Unit) = Row(
    Modifier.fillMaxWidth().then(if (isShown) Modifier.lit(Lit.Row, RoundedCornerShape(14.dp)) else Modifier)
        .press(RoundedCornerShape(14.dp), onHold = { if (block.kind != "quiet") nav.sheet = Sheet.Arrange(block) }) { if (block.kind != "quiet") { close(); nav.go(store, block.id) } }
        .heightIn(min = 50.dp).padding(start = 14.dp),
    Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
) {
    Icon(block.icon, size = 19.dp, color = if (isShown) colors.text else colors.soft)
    Txt(if (block.kind == "sid") tidyTitle(block.title) else block.title, Modifier.weight(1f), size = 16.sp, lines = 1)
    when {
        block.state == "working" -> Working(dot = 4.dp)
        block.state == "waiting" || block.rang -> Dot(colors.working, label = "Needs you")
        block.state == "failed" -> Dot(colors.removed, label = "Failed")
        block.state == "done" -> Dot(colors.added, label = "Done")
    }
    // As a button too, since nobody can see that a row can be held.
    if (block.kind !in listOf("sid", "live", "quiet")) RoundButton("more", "More for ${block.title}", size = 38.dp, glyph = 17.dp, color = colors.faint) {
        nav.sheet = Sheet.Arrange(block)
    } else if (block.kind != "sid") RoundButton("close", "Close ${block.title}", size = 38.dp, glyph = 13.dp, color = colors.faint) {
        if (block.kind == "live") store.request("page_close", "page" to JsonPrimitive(block.key))
        else store.request("block_close", "block" to JsonPrimitive(block.key))
    } else Spacer(Modifier.width(14.dp))
}

@Composable
fun OpenSheet(store: Store, nav: Navigator, close: () -> Unit) {
    LaunchedEffect(Unit) { store.request("saved_tabs") }
    val now = store.openNow
    // An empty layout, as a project has that nobody arranged, is not worth a word.
    val tabs = now.tabs.withIndex().filter { it.value.blocks.isNotEmpty() || now.tabs.size > 1 }
    val shown = if (nav.place is Place.Tools) nav.now(store) else "chat:0"
    LazyColumn(Modifier.padding(horizontal = 8.dp)) {
        item { SheetTitle("Open in ${projectName(store.meta.folder)}") }
        tabs.forEach { (at, tab) ->
            if (tabs.size > 1 || tab.name.isNotEmpty()) item("tab $at") {
                Group(tab.name.ifEmpty { "Tab ${at + 1}" }) {
                    if (now.arranges) RoundButton("more", "More for this tab", size = 34.dp, glyph = 16.dp, color = colors.faint) { nav.sheet = Sheet.Tab(at) }
                }
            }
            itemsIndexed(tab.blocks, { ix, one -> "$at $ix ${one.id}" }) { _, one -> OpenRow(store, nav, one, one.id == shown, close) }
        }
        if (now.loose.isNotEmpty() && tabs.isNotEmpty()) item { Group("Also open") }
        itemsIndexed(now.loose, { ix, one -> "loose $ix ${one.id}" }) { _, one -> OpenRow(store, nav, one, one.id == shown, close) }
        item { Box(Modifier.padding(vertical = 8.dp)) { Rule() } }
        item {
            Option("New terminal", icon = "terminal") { close(); store.command("terminal_new"); nav.show(Tool.Terminal) }
            Option("Open a block of your own", icon = "puzzle") { close(); store.chooseView(null); nav.show(Tool.Plugins) }
        }
        items(store.savedTabs.size) { ix ->
            val saved = store.savedTabs[ix]
            Option(saved.name, if (saved.runs.isEmpty()) "A tab you saved" else "Starts ${saved.runs.joinToString(", ")}", "grid") {
                store.command("tab_use", "name" to JsonPrimitive(saved.name))
                store.toast = "Opened ${saved.name}"
            }
        }
    }
}

/** A few ways side by side, each a mark and a word. */
@Composable
private fun Sides(all: List<Triple<String, String, () -> Unit>>) = Row(Modifier.padding(6.dp).fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
    all.forEach { (name, icon, act) ->
        Column(
            Modifier.weight(1f).tap(label = name, onTap = act).lit(Lit.Quiet, RoundedCornerShape(16.dp)).padding(vertical = 13.dp),
            Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally,
        ) {
            Icon(icon, size = 20.dp, color = colors.text)
            Txt(name, size = 12.5.sp, color = colors.soft, lines = 1)
        }
    }
}

@Composable
private fun Naming(start: String, says: String = "Rename", done: (String) -> Unit) {
    var name by remember { mutableStateOf(start) }
    Column(Modifier.padding(8.dp), Arrangement.spacedBy(12.dp)) {
        Field(name, "Name", onDone = { done(name.trim()) }) { name = it }
        Pill(says, Modifier.fillMaxWidth(), primary = true) { done(name.trim()) }
    }
}

/** What one can do with a block. Where it is, is the same on all computers. */
@Composable
fun ArrangeSheet(store: Store, nav: Navigator, asked: OpenBlock, close: () -> Unit) = Column(Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 8.dp)) {
    var step by remember { mutableStateOf("") }
    val now = store.openNow
    val block = now.all.firstOrNull { it.id == asked.id } ?: asked
    val home = now.tabs.indexOfFirst { tab -> tab.blocks.any { it.id == block.id } }
    val beside = now.tabs.getOrNull(home)?.blocks.orEmpty().filter { it.id != block.id }
    SheetTitle(block.title)
    fun done(what: String, vararg more: Pair<String, JsonPrimitive>) {
        store.arrange(what, block.id, *more)
        close()
    }
    when (step) {
        "name" -> return@Column Naming(block.title) { name ->
            store.request("terminal_rename", "terminal" to JsonPrimitive(block.key), "name" to JsonPrimitive(name))
            close()
        }
        "tab" -> {
            now.tabs.forEachIndexed { at, tab ->
                if (at != home) Option(tab.name.ifEmpty { "Tab ${at + 1}" }, tab.blocks.joinToString(", ") { it.title }, "panel") {
                    // One that is in no tab yet has to be somewhere first.
                    if (home < 0) store.arrange("open", block.id)
                    done("move_to_tab", "at" to JsonPrimitive(at))
                }
            }
            Option("A tab of its own", icon = "plus") {
                store.arrange("tab_new")
                done("move", "at" to JsonPrimitive("edge"))
            }
            return@Column
        }
        "swap" -> {
            beside.forEach { other -> Option(other.title, icon = other.icon) { done("swap", "other" to JsonPrimitive(other.id)) } }
            return@Column
        }
    }
    Option("Show it here", icon = "phone") { close(); nav.go(store, block.id) }
    if (block.kind == "terminal") Option("Rename", icon = "edit") { step = "name" }
    if (now.arranges && block.kind != "live" && block.kind != "sid") {
        Group("On your computers")
        fun side(name: String, side: String, icon: String) = Triple(name, icon) { done(if (beside.isEmpty()) "open" else "split", "side" to JsonPrimitive(side)) }
        Sides(listOf(side("Left", "left", "back"), side("Right", "right", "right"), side("Above", "top", "up"), side("Below", "bottom", "down")))
        if (block.floats) Option("Put it beside the others", icon = "split-right") { done("split", "side" to JsonPrimitive("right")) }
        else Option("Float it above the others", icon = "open") { done("float") }
        if (home >= 0) Option(if (block.fills) "Back to its size" else "Fill the window", icon = if (block.fills) "shrink" else "grow") { done("fill") }
        if (beside.isNotEmpty()) Option("Swap with…", icon = "sort") { step = "swap" }
        Option("Move to another tab…", icon = "panel") { step = "tab" }
        if (home >= 0 && block.kind != "chat") Option("Take it off the page", if (block.kind == "tool") "" else "It stays open", "minimize") { done("close") }
    }
    when (block.kind) {
        "terminal" -> Option("End it", "It can be brought back for a minute", "close") { store.closeShell(block.key); close() }
        "view" -> Option("Close it", "It can be brought back for a minute", "close") { store.closeView(block.key, block.title); close() }
    }
}

/** What one can do with a whole tab. */
@Composable
fun TabSheet(store: Store, at: Int, close: () -> Unit) = Column(Modifier.padding(horizontal = 8.dp)) {
    val tabs = store.openNow.tabs
    val tab = tabs.getOrNull(at) ?: return@Column
    var renaming by remember { mutableStateOf<Boolean?>(null) }
    SheetTitle(tab.name.ifEmpty { "Tab ${at + 1}" })
    fun act(what: String, vararg more: Pair<String, JsonPrimitive>) {
        store.arrange(what, null, "at" to JsonPrimitive(at), *more)
        close()
    }
    when (renaming) {
        true -> return@Column Naming(tab.name) { act("tab_name", "name" to JsonPrimitive(it)) }
        // The computer keeps the tab in front.
        false -> return@Column Naming(tab.name, "Save") {
            act("tab_show")
            store.command("tab_save", "name" to JsonPrimitive(it))
        }
        null -> {}
    }
    if (at != store.openNow.active) Option("Show it on your computers", icon = "laptop") { act("tab_show") }
    Option("Rename", icon = "edit") { renaming = true }
    if (at > 0) Option("Move it forward", icon = "up") { store.arrange("tab_move", null, "from" to JsonPrimitive(at), "at" to JsonPrimitive(at - 1)); close() }
    if (at < tabs.lastIndex) Option("Move it back", icon = "down") { store.arrange("tab_move", null, "from" to JsonPrimitive(at), "at" to JsonPrimitive(at + 1)); close() }
    Option("Save it to use again", "With what its terminals run, in any project", "star") { renaming = false }
    if (tabs.size > 1) Option("Close the tab", "What is in it stays open", "close") { act("tab_close") }
}
