package app.tive

import android.content.ClipData
import android.content.Intent
import androidx.activity.compose.BackHandler
import androidx.compose.animation.Crossfade
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.chrisbanes.haze.hazeSource
import dev.chrisbanes.haze.rememberHazeState
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonPrimitive

/** Steps shown as they are; longer stretches of work fold. */
private const val FOLD = 3

/** One thing in the list: something said, or a stretch of work. */
private sealed interface Item {
    val key: String
    /** It is the first that comes after a prompt. */
    val head: Boolean

    data class Said(val message: Message, override val head: Boolean) : Item {
        override val key get() = message.id
    }

    data class Work(val steps: List<Message>, val live: Boolean, override val head: Boolean) : Item {
        override val key get() = "work ${steps.first().id}"
    }
}

private fun items(messages: List<Message>, busy: Boolean, started: Map<String, List<Started>>): List<Item> {
    val out = mutableListOf<Item>()
    var steps = mutableListOf<Message>()
    // Whoever answers says so once, at the start.
    var asked = false
    var head = false
    fun close(live: Boolean) {
        if (steps.isNotEmpty()) out += Item.Work(steps, live, head).also { head = false }
        steps = mutableListOf()
    }
    for (message in messages) {
        val isPrompt = message.role == "user" && message.notice == null
        if (asked && !isPrompt) head = true
        asked = isPrompt
        if (message.isActivity && message.id !in started) {
            steps += message
        } else {
            close(false)
            out += Item.Said(message, head)
            head = false
        }
    }
    close(busy)
    return out
}

@Composable
fun ChatPage(store: Store, nav: Navigator, onSidebar: () -> Unit) {
    val list = rememberLazyListState()
    val scope = rememberCoroutineScope()
    val density = LocalDensity.current
    var below by remember { mutableIntStateOf(0) }
    val items by remember { derivedStateOf { items(store.messages, store.meta.busy, store.started).asReversed() } }
    val open = remember(store.open) { mutableStateMapOf<String, Boolean>() }

    // Newest first and upside down, so that the end stays put while it grows.
    val steady = remember(store.open) { Steady(list, scope) }
    val atEnd by remember(steady) { derivedStateOf { steady.atEnd } }
    LaunchedEffect(list.isScrollInProgress) { if (!list.isScrollInProgress) steady.following = atEnd }
    LaunchedEffect(items.size, store.open) { if (steady.following) list.scrollToItem(0) }
    // Saying something is a reason to look at the end again.
    val last = items.firstOrNull()
    LaunchedEffect(last?.key) { 
        if (last is Item.Said && last.message.role == "user") {
            steady.following = true
            list.animateScrollToItem(0)
        }
    }
    val nearTop by remember {
        derivedStateOf { (list.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0) > items.size - 12 }
    }
    LaunchedEffect(nearTop, store.earlier) { if (nearTop && store.earlier > 0) store.loadEarlier() }

    val isNew = store.messages.isEmpty() && !store.loading
    val beneath = rememberHazeState()
    Box(Modifier.fillMaxSize(), Alignment.TopCenter) {
        if (isNew && store.defaultCwd.isEmpty()) {
            // Never connected yet.
            Box(Modifier.fillMaxSize(), Alignment.Center) { if (store.refused == null) Working() }
        } else if (isNew) {
            Box(Modifier.hazeSource(beneath)) { Welcome(store, nav, with(density) { below.toDp() }) }
        } else if (store.messages.isEmpty()) {
            // A chat that is being opened; its messages are on their way.
            Box(Modifier.fillMaxSize(), Alignment.Center) { Working() }
        } else {
            val top = WindowInsets.statusBars.asPaddingValues().calculateTopPadding() + 64.dp
            LazyColumn(
                Modifier.readable().fillMaxHeight().hazeSource(beneath), list, reverseLayout = true, verticalArrangement = Arrangement.Top,
                contentPadding = PaddingValues(18.dp, top, 18.dp, with(density) { below.toDp() } + 10.dp),
            ) {
                item("tail") { Tail(store) }
                items(items, { it.key }) { item ->
                    Column {
                    if (item.head) Head(store, (item as? Item.Said)?.message?.agent ?: (item as? Item.Work)?.steps?.first()?.agent)
                    when (item) {
                        is Item.Said -> {
                            // Also for its last lines, and the buttons below it.
                            val writing = item.message.streaming
                            var wrote by remember { mutableStateOf(writing) }
                            if (writing) wrote = true
                            Grows(item.key, steady, smooth = wrote) {
                                CompositionLocalProvider(LocalWriting provides writing) { Said(store, nav, item.message) }
                            }
                        }
                        is Item.Work -> Work(item, open, steady) { path ->
                            store.readFile(path.removePrefix(store.meta.cwd.orEmpty()).removePrefix("/"))
                            nav.show(Tool.Files)
                        }
                    }
                    }
                }
                if (store.earlier > 0) {
                    item("earlier") { Box(Modifier.fillMaxWidth().padding(16.dp), Alignment.Center) { Working() } }
                }
            }
        }
        Header(store, nav, isNew, items, list, onSidebar)
        CompositionLocalProvider(LocalBeneath provides beneath) {
            Column(Modifier.align(Alignment.BottomCenter)) {
                if (!atEnd && !isNew) {
                    Box(Modifier.fillMaxWidth().padding(bottom = 4.dp), Alignment.Center) {
                        RoundButton("arrow-down", "To the end", Modifier.glass(CircleShape)) {
                            steady.following = true
                            scope.launch { list.animateScrollToItem(0) }
                        }
                    }
                }
                // Only this makes room below the chat: the button comes and goes.
                Box(Modifier.onSizeChanged { below = it.height }) { Composer(store, nav) }
            }
        }
    }
}

@Composable
private fun Header(
    store: Store, nav: Navigator, isNew: Boolean, items: List<Item>, list: LazyListState, onSidebar: () -> Unit,
) {
    val meta = store.meta
    Column {
        val fade = Brush.verticalGradient(0.84f to colors.canvas, 1f to colors.canvas.copy(alpha = 0f))
        Row(
            Modifier.fillMaxWidth().background(fade).statusBarsPadding()
                .padding(start = 8.dp, end = 10.dp, top = 6.dp, bottom = 18.dp),
            Arrangement.spacedBy(4.dp), Alignment.CenterVertically,
        ) {
            val urgent = store.sessions.any { it.sid != store.open && store.markOf(it) in listOf(Mark.Blocked, Mark.Unseen) }
            Box {
                RoundButton("sidebar", "Chats", size = 38.dp, glyph = 19.dp, color = colors.text, lit = Lit.Quiet, onTap = onSidebar)
                if (urgent) Box(Modifier.align(Alignment.TopEnd).padding(7.dp)) { Dot(colors.working, label = "A chat needs you") }
            }
            // What is quick needs no telling.
            var behind by remember { mutableStateOf(false) }
            LaunchedEffect(store.behind) {
                if (store.behind) delay(300)
                behind = store.behind
            }
            if (isNew) {
                if (behind && store.defaultCwd.isNotEmpty()) CatchingUp(Modifier.padding(start = 4.dp))
                Gap()
            } else {
                Column(
                    Modifier.weight(1f).tap(shrink = 1f, label = "Chat menu") {
                        store.sessions.firstOrNull { it.sid == store.open }?.let { nav.sheet = Sheet.Chat(it) }
                    }.padding(horizontal = 4.dp),
                ) {
                    Txt(tidyTitle(meta.name ?: meta.preview ?: "New chat"), weight = FontWeight.SemiBold, lines = 1)
                    Crossfade(behind, animationSpec = glide()) { late ->
                        if (late) return@Crossfade CatchingUp()
                        Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
                            ProjectTile(meta.folder, store.prefs, 14.dp)
                            Txt(projectName(meta.folder), size = 12.5.sp, color = colors.muted, lines = 1)
                            meta.worktree?.branch?.let {
                                Icon("branch", Modifier.padding(start = 4.dp), 12.dp, colors.faint)
                                Txt(it.removePrefix("tive/"), size = 12.5.sp, color = colors.faint, lines = 1)
                            }
                        }
                    }
                }
                meta.usage?.share?.let { share ->
                    Box(Modifier.tap(label = "Context") { nav.sheet = Sheet.Usage }.padding(10.dp)) {
                        Ring(share, 18.dp, if (share > 0.8f) colors.working else colors.muted)
                    }
                }
                val changes = meta.changes
                if (changes != null && changes.files > 0) {
                    Box(
                        Modifier.tap(label = "Changes") { nav.show(Tool.Changes) }.heightIn(min = 34.dp)
                            .lit(Lit.Quiet, CircleShape).padding(horizontal = 12.dp),
                        Alignment.Center,
                    ) { Counts(changes.additions, changes.deletions) }
                }
                RoundButton("panel", "Files, browser and terminal", size = 38.dp, glyph = 19.dp, color = colors.text, lit = Lit.Quiet) { nav.show(nav.tool) }
            }
        }
        Lost(store, nav)
        if (nav.finding && !isNew) FindBar(store, nav, items, list)
    }
}

/** What is shown may be old, until the computer has answered. */
@Composable
private fun CatchingUp(modifier: Modifier = Modifier) =
    Row(modifier, Arrangement.spacedBy(7.dp), Alignment.CenterVertically) {
        Working(dot = 3.5.dp)
        Txt("Catching up", size = 12.5.sp, color = colors.muted, lines = 1)
    }

/** Steps through the messages that say something, latest first. */
@Composable
private fun FindBar(store: Store, nav: Navigator, items: List<Item>, list: LazyListState) {
    var query by remember(store.open) { mutableStateOf("") }
    val found = store.matches.second
    var at by remember(store.matches) { mutableIntStateOf(found.size - 1) }
    LaunchedEffect(query) {
        delay(200)
        store.find(query)
    }
    // Loading what is not here yet changes how many are, and so tries again.
    LaunchedEffect(at, store.matches, store.earlier) {
        val wanted = found.getOrNull(at) ?: return@LaunchedEffect
        if (wanted < store.earlier) return@LaunchedEffect store.loadBackTo(wanted)
        val id = store.messages.getOrNull(wanted - store.earlier)?.id ?: return@LaunchedEffect
        val row = items.indexOfFirst { item ->
            when (item) {
                is Item.Said -> item.message.id == id
                is Item.Work -> item.steps.any { it.id == id }
            }
        }
        if (row >= 0) list.animateScrollToItem(row + 1, -list.layoutInfo.viewportSize.height / 3)
    }
    fun close() {
        nav.finding = false
        store.find("")
    }
    BackHandler { close() }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Row(
        Modifier.padding(horizontal = 12.dp).fillMaxWidth().lit(Lit.Menu, RoundedCornerShape(18.dp)).padding(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Search(query, Modifier.weight(1f), "Find in chat", focus) { query = it }
        if (query.isNotBlank()) {
            val count = if (found.isEmpty()) "None" else "${found.size - at}/${found.size}"
            Txt(count, Modifier.padding(start = 10.dp), size = 13.sp, color = colors.muted)
        }
        RoundButton("up", "Earlier", size = 38.dp, glyph = 17.dp) { if (at > 0) at-- }
        RoundButton("down", "Later", size = 38.dp, glyph = 17.dp) { if (at < found.size - 1) at++ }
        RoundButton("close", "Close", size = 38.dp, glyph = 16.dp) { close() }
    }
}

/** Says so when the computer cannot be reached, once that is more than a blink. */
@Composable
private fun Lost(store: Store, nav: Navigator) {
    val refused = store.refused
    var late by remember { mutableStateOf(false) }
    var tried by remember { mutableIntStateOf(0) }
    LaunchedEffect(store.connected, tried) {
        late = false
        delay(3500)
        late = true
    }
    if (refused == null && (store.connected || !late)) return
    val shape = RoundedCornerShape(16.dp)
    Row(
        Modifier.padding(horizontal = 16.dp).fillMaxWidth().lit(Lit.Card, shape).padding(14.dp),
        Arrangement.spacedBy(12.dp), Alignment.CenterVertically,
    ) {
        Dot(colors.working)
        Column(Modifier.weight(1f)) {
            val title = if (refused != null) "Not let in" else "Cannot reach your computer"
            Txt(title, size = 14.sp, weight = FontWeight.Medium)
            Txt(refused ?: "Is it awake and online? Trying again…", size = 13.sp, color = colors.muted)
        }
        if (refused != null) Pill("Pair", height = 36.dp) { nav.place = Place.Pair }
        else Pill("Try again", height = 36.dp) { store.wake(); tried++ }
    }
}

@Composable
fun Counts(added: Int, removed: Int) = Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
    if (added > 0) Txt("+$added", size = 13.sp, color = colors.added)
    if (removed > 0) Txt("−$removed", size = 13.sp, color = colors.removed)
}

@Composable
private fun Welcome(store: Store, nav: Navigator, below: Dp) = Column(
    Modifier.fillMaxSize().padding(bottom = below).padding(horizontal = 28.dp),
    Arrangement.Center, Alignment.CenterHorizontally,
) {
    val meta = store.meta
    val from = meta.carriedFrom
    if (from != null) {
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
            Txt("Go on with", size = 25.sp, weight = FontWeight.Medium)
            Icon("agent-${meta.agent}", size = 24.dp, color = colors.text)
            val agent = store.agents.firstOrNull { it.id == meta.agent }?.name.orEmpty()
            Txt(agent, size = 25.sp, weight = FontWeight.Medium)
        }
        val detail = "It will be told what was said in “${tidyTitle(from)}”"
        Txt(detail, Modifier.padding(top = 8.dp), size = 14.sp, color = colors.muted, align = TextAlign.Center)
        return@Column
    }
    Txt("What should we build in", size = 25.sp, weight = FontWeight.Medium, align = TextAlign.Center)
    Row(
        Modifier.tap(label = "Choose a folder") { nav.sheet = Sheet.Folders }.padding(8.dp),
        Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
    ) {
        val folder = meta.folder.ifEmpty { store.defaultCwd }
        ProjectTile(folder, store.prefs, 28.dp)
        Txt(projectName(folder), Modifier.weight(1f, fill = false), size = 25.sp, color = colors.muted, weight = FontWeight.Medium, lines = 1)
        Icon("down", size = 16.dp)
    }
    if (store.computers.size > 1) {
        Row(
            Modifier.tap(label = "Choose a computer") { nav.sheet = Sheet.Folders }.heightIn(min = 34.dp).padding(horizontal = 14.dp),
            Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
        ) {
            Icon("laptop", size = 15.dp, color = colors.muted)
            Txt("on ${store.computers.firstOrNull { it.id == store.current }?.name.orEmpty()}", size = 14.sp, color = colors.muted, lines = 1)
        }
    }
    if (meta.changes != null) {
        val copy = meta.worktree != null
        val color = if (copy) colors.text else colors.muted
        Row(
            Modifier.padding(top = 8.dp).tap { store.command("set_worktree", "on" to JsonPrimitive(!copy)) }.heightIn(min = 34.dp)
                .then(if (copy) Modifier.lit(Lit.Row, CircleShape) else Modifier).padding(horizontal = 14.dp),
            Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
        ) {
            Icon("branch", size = 15.dp, color = color)
            Txt(if (copy) "Works in its own copy" else "Works in the project", size = 14.sp, color = color)
        }
    }
}

@Composable
private fun Said(store: Store, nav: Navigator, message: Message) {
    if (message.notice != null) {
        Row(Modifier.fillMaxWidth().padding(vertical = 10.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Icon("check", size = 14.dp, color = colors.faint)
            Txt(message.notice, size = 13.sp, color = colors.faint, lines = 1)
        }
        return
    }
    store.started[message.id]?.let { agents ->
        Column(Modifier.fillMaxWidth().padding(vertical = 8.dp), Arrangement.spacedBy(8.dp)) {
            agents.forEach { key(it.id) { Agent(store, message, it) } }
        }
        return
    }
    if (message.shows.isNotEmpty()) {
        Column(Modifier.fillMaxWidth().padding(vertical = 8.dp), Arrangement.spacedBy(8.dp)) {
            message.shows.forEach { FileCard(store, nav, it) }
        }
        return
    }
    if (message.role == "user") {
        Column(Modifier.fillMaxWidth().padding(top = 22.dp, bottom = 14.dp), Arrangement.spacedBy(8.dp), Alignment.End) {
            message.files.forEach { Picture(store, it) }
            if (message.text.isNotEmpty()) {
                Box(
                    Modifier.widthIn(max = 320.dp).tap(shrink = 0.985f, onHold = { nav.sheet = Sheet.Said(message) }, felt = false) {}
                        .lit(Lit.Row, RoundedCornerShape(18.dp))
                        .padding(horizontal = 15.dp, vertical = 10.dp),
                ) { Txt(message.text, size = 16.sp) }
            }
            // One that was said in several ways leads to the others.
            store.meta.versions?.get(message.id)?.let { (at, count) ->
                Row(Modifier.offset(x = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                    fun go(to: Int) = store.command("version", "message" to JsonPrimitive(message.id), "to" to JsonPrimitive(to))
                    RoundButton("back", "What came of it before", size = 34.dp, glyph = 14.dp, color = if (at > 1) colors.soft else colors.faint) { if (at > 1) go(at - 1) }
                    Txt("$at of $count", size = 13.sp, color = colors.muted)
                    RoundButton("right", "What came of it after", size = 34.dp, glyph = 14.dp, color = if (at < count) colors.soft else colors.faint) { if (at < count) go(at + 1) }
                }
            }
        }
        return
    }
    if (message.made) {
        Column(Modifier.fillMaxWidth().padding(vertical = 8.dp), Arrangement.spacedBy(8.dp)) {
            message.files.forEach { Picture(store, it, message.result) }
        }
        return
    }
    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
        SelectionContainer {
            Column {
                message.blocks.forEachIndexed { ix, block ->
                    val together = block.kind == "item" && message.blocks.getOrNull(ix - 1)?.kind == "item"
                    val gap = if (ix == 0) 0.dp else if (together) 5.dp else 13.dp
                    Box(Modifier.padding(top = gap)) { BlockView(block, message.id) }
                }
            }
        }
        if (!message.streaming) {
            val clipboard = LocalClipboard.current
            val scope = rememberCoroutineScope()
            Row(Modifier.offset(x = (-10).dp).padding(top = 2.dp)) {
                RoundButton("copy", "Copy", size = 36.dp, glyph = 16.dp, color = colors.faint) {
                    scope.launch { clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("Tive", message.text))) }
                }
                val reads = store.aloud.reads == message.id
                RoundButton(if (reads) "stop" else "volume", if (reads) "Stop reading" else "Read aloud", size = 36.dp, glyph = 16.dp, color = colors.faint) {
                    store.readAloud(message.id)
                }
                RoundButton("fork", "Branch from here", size = 36.dp, glyph = 16.dp, color = colors.faint) {
                    store.branch(message.id, false)
                    store.toast = "A branch: the original chat stays as it is"
                }
            }
        }
    }
}

/** A file for the user, wherever they are. Nothing opens by itself. */
@Composable
private fun FileCard(store: Store, nav: Navigator, file: ShownFile) {
    val context = LocalContext.current
    val thing = store.thing(file.path)
    val save = store.saves.of(thing)
    fun open() {
        if (store.look(file.path)) return
        store.readFile(file.path.removePrefix(store.meta.cwd.orEmpty()).removePrefix("/"))
        nav.show(Tool.Files)
    }
    Column(
        Modifier.fillMaxWidth().tap(shrink = 0.985f, label = "Open ${thing.name}") { open() }
            .lit(Lit.Card, RoundedCornerShape(16.dp)).padding(12.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(40.dp).clip(RoundedCornerShape(12.dp)).background(colors.active), Alignment.Center) {
                FileIcon(thing.name, size = 20.dp)
            }
            Column(Modifier.weight(1f)) {
                Txt(thing.name, size = 15.sp, weight = FontWeight.Medium, lines = 1)
                val under = when {
                    save?.saved != null -> "In Downloads"
                    save != null && save.size > 0 -> "Saving ${save.got * 100 / save.size}%"
                    save != null -> "Saving…"
                    else -> megabytes(file.size)
                }
                Txt(under, size = 13.sp, color = if (save == null) colors.faint else colors.accent, lines = 1)
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Pill("Open", Modifier.weight(1f), height = 40.dp) { open() }
            Pill("Save", Modifier.weight(1f), height = 40.dp, enabled = save == null) { store.saves.start(thing) }
            Pill("Share", Modifier.weight(1f), height = 40.dp) { store.saves.hand(context, thing, true) }
        }
    }
}

/** Who answers. */
@Composable
private fun Head(store: Store, agent: String?) = Row(
    Modifier.padding(top = 2.dp, bottom = 6.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
) {
    val id = agent ?: store.meta.agent
    Icon("agent-$id", size = 16.dp, color = colors.soft)
    Txt(store.agents.firstOrNull { it.id == id }?.name ?: id, size = 13.5.sp, color = colors.muted, weight = FontWeight.Medium)
}

/** An agent that this chat started: what it does and asks, and the pictures it made. */
@Composable
private fun Agent(store: Store, message: Message, agent: Started) = Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
    val shape = RoundedCornerShape(16.dp)
    val asks = agent.dialog?.takeIf { agent.state == "waiting" }
    val isCode = agent.verb.startsWith("wants")
    Column(
        Modifier.fillMaxWidth().tap(shrink = 0.985f, label = "Open what ${agent.name} does") { store.open(agent.id) }
            .lit(Lit.Card, shape).padding(12.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(36.dp).clip(RoundedCornerShape(11.dp)).background(colors.active), Alignment.Center) {
                val color = when (agent.state) { "waiting" -> colors.working; "failed" -> colors.removed; else -> colors.soft }
                Icon("agent-${agent.agent}", size = 18.dp, color = color)
            }
            Column(Modifier.weight(1f), Arrangement.spacedBy(1.dp)) {
                Row(horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                    Txt(agent.name, size = 15.sp, weight = FontWeight.SemiBold, lines = 1)
                    Txt(agent.verb, size = 15.sp, color = colors.muted, lines = 1)
                }
                Txt(agent.about, size = if (isCode) 13.sp else 14.5.sp, lines = if (isCode) 3 else 1, family = if (isCode) Mono else FontFamily.Default)
                if (!isCode && agent.made.isEmpty() && agent.detail.isNotBlank()) {
                    Txt(agent.detail.replace('\n', ' '), size = 13.sp, color = colors.faint, lines = 1)
                }
            }
            if (agent.state == "working") {
                var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
                LaunchedEffect(Unit) { while (true) { delay(1000); now = System.currentTimeMillis() } }
                val seconds = ((now - agent.since) / 1000).coerceAtLeast(0)
                val time = if (seconds < 60) "${seconds}s" else "${seconds / 60}m ${seconds % 60}s"
                Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(5.dp)) {
                    if (agent.since > 0) Txt(time, size = 12.5.sp, color = colors.faint)
                    Working(dot = 4.dp)
                }
            }
            if (agent.runs) {
                RoundButton("stop", "Stop it", size = 36.dp, glyph = 15.dp) {
                    store.command("block_close", "block" to JsonPrimitive(agent.id))
                }
            }
        }
        if (asks != null) {
            val options = if (asks.method == "confirm") listOf("Allow", "Deny") else asks.options
            options.forEachIndexed { ix, option ->
                Pill(option, Modifier.fillMaxWidth(), primary = ix == 0) { store.answer(agent, option) }
            }
        }
        if (agent.state == "failed") {
            Pill("Try again", Modifier.fillMaxWidth()) {
                val again = arrayOf("block" to JsonPrimitive(agent.id), "text" to JsonPrimitive("Try again."), "tells" to JsonPrimitive(true))
                store.command("block_tell", *again)
            }
        }
    }
    agent.made.forEach { path ->
        Picture(store, Attached(path.substringAfterLast('/'), "image/*", "picture/${message.id}/$path"), agent.title)
    }
}

// --- work on the way to an answer ---

private fun kindOf(step: Message) = when (step.tool) {
    null -> "thought"
    "bash" -> "ran"
    "read" -> "read"
    "edit", "write" -> "edited"
    "grep", "find", "ls" -> "searched"
    else -> "used"
}

private fun summary(steps: List<Message>): String {
    val tools = steps.filter { it.tool != null }
    fun count(kind: String, verb: String, one: String, many: String): String? {
        val count = tools.count { kindOf(it) == kind }
        return if (count == 0) null else "$verb $count ${if (count == 1) one else many}"
    }
    val files = tools.filter { kindOf(it) == "edited" }.map { it.path }.distinct().size
    val parts = listOfNotNull(
        if (files > 0) "edited $files ${if (files == 1) "file" else "files"}" else null,
        count("read", "read", "file", "files"),
        count("ran", "ran", "command", "commands"),
        count("searched", "searched", "time", "times"),
        count("used", "used", "other tool", "other tools"),
    )
    return parts.joinToString(", ").ifEmpty { "Thought" }.replaceFirstChar { it.uppercase() }
}

@Composable
private fun Work(
    item: Item.Work, open: MutableMap<String, Boolean>, steady: Steady, onFile: (String) -> Unit,
) = Grows(item.key, steady, smooth = true, Modifier.fillMaxWidth()) {
    fun toggle(key: String) {
        steady.hold()
        open[key] = open[key] != true
    }
    val folds = item.steps.size > FOLD
    val isOpen = open[item.key] == true
    Column(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
        if (folds) {
            Row(
                Modifier.tap(shrink = 0.99f) { toggle(item.key) }.padding(vertical = 7.dp),
                Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
            ) {
                Txt(summary(item.steps), Modifier.weight(1f, false), size = 14.5.sp, color = colors.muted, lines = 1)
                Icon(if (isOpen) "down" else "right", size = 13.dp, color = colors.faint)
            }
        }
        val shown = if (!folds || isOpen) item.steps else if (item.live) item.steps.takeLast(2) else emptyList()
        shown.forEach { Step(it, open[it.id] == true, { toggle(it.id) }, onFile) }
    }
}

@Composable
private fun Step(step: Message, isOpen: Boolean, onToggle: () -> Unit, onFile: (String) -> Unit) {
    val (icon, name) = when (kindOf(step)) {
        "thought" -> "thought" to if (step.streaming) "Thinking" else "Thought"
        "ran" -> "terminal" to "Shell"
        "read" -> "file" to "Read"
        "edited" -> "edit" to if (step.tool == "write") "Write" else "Edit"
        "searched" -> "search" to "Search"
        else -> "tool" to step.tool.orEmpty().replace('_', ' ').replaceFirstChar { it.uppercase() }
    }
    val body = when {
        step.tool == null -> step.thinking
        step.diff.isNotEmpty() -> step.diff
        else -> step.result
    }
    val family = if (step.tool == null) FontFamily.Default else Mono
    Column {
        Row(
            Modifier.fillMaxWidth().tap(shrink = 0.99f) { onToggle() }.padding(vertical = 7.dp),
            Arrangement.spacedBy(9.dp), Alignment.CenterVertically,
        ) {
            Icon(icon, size = 16.dp, color = colors.faint)
            Txt(name, size = 14.5.sp, color = colors.muted)
            val detail = (step.command ?: step.path?.substringAfterLast('/')).orEmpty().lineSequence().first()
            Txt(detail, Modifier.weight(1f), size = 14.sp, color = colors.faint, lines = 1)
            if (isOpen && step.path != null) Txt("Open", Modifier.tap { onFile(step.path) }, size = 14.sp, color = colors.accent)
            Counts(step.added, step.removed)
        }
        if (!isOpen) return@Column
        val store = (LocalContext.current.applicationContext as TiveApp).store
        step.files.forEach { Box(Modifier.padding(vertical = 4.dp)) { Picture(store, it) } }
        if (body.isBlank()) return@Column
        Card(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
            if (step.tool == "bash" && step.command != null) {
                val edge = Modifier.padding(start = 14.dp, end = 14.dp, top = 12.dp)
                Txt(step.command, edge, size = 12.5.sp, family = Mono, color = colors.soft)
            }
            val wide = if (step.tool == null) Modifier else Modifier.horizontalScroll(rememberScrollState())
            // What a tool ran or changed can be selected, like the answer around it.
            SelectionContainer {
                Column(wide.padding(14.dp)) {
                    body.lineSequence().take(200).forEach { line ->
                        val color = when {
                            step.diff.isNotEmpty() && line.startsWith("+") -> colors.added
                            step.diff.isNotEmpty() && line.startsWith("-") -> colors.removed
                            else -> colors.muted
                        }
                        Txt(line.ifEmpty { " " }, size = if (step.tool == null) 14.sp else 12.5.sp, family = family, color = color)
                    }
                }
            }
        }
    }
}

/** What the agent waits for, or a sign that it is working. */
@Composable
private fun Tail(store: Store) {
    val meta = store.meta
    val dialog = meta.dialog
    when {
        dialog != null -> Question(store, dialog)
        meta.problem != null && !meta.busy -> Trouble(store, meta.problem)
        meta.note != null -> Txt(meta.note, Modifier.padding(vertical = 10.dp), size = 14.sp, color = colors.muted)
        // It works on, or not: nobody can tell from here.
        !store.connected && store.unsent > 0 -> Row(Modifier.padding(vertical = 14.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Icon("clock", size = 14.dp, color = colors.muted)
            Txt("Sent as soon as your computer can be reached", size = 14.sp, color = colors.muted)
        }
        meta.busy && store.connected -> {
            var seconds by remember(store.open) { mutableIntStateOf(0) }
            LaunchedEffect(store.open) {
                while (true) {
                    delay(1000)
                    seconds++
                }
            }
            Row(Modifier.padding(vertical = 14.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                Working()
                val time = if (seconds < 60) "${seconds}s" else "${seconds / 60}m ${seconds % 60}s"
                if (seconds > 2) Txt(time, size = 13.sp, color = colors.faint)
            }
        }
        else -> Box(Modifier.height(1.dp))
    }
}

/** Why the last turn ended early, with a way on. */
@Composable
private fun Trouble(store: Store, problem: Problem) = Card(Modifier.appears().fillMaxWidth().padding(vertical = 10.dp)) {
    Column(Modifier.padding(16.dp), Arrangement.spacedBy(4.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(9.dp), verticalAlignment = Alignment.CenterVertically) {
            Dot(colors.removed)
            Txt(problem.title, weight = FontWeight.SemiBold)
        }
        Txt(problem.advice, size = 14.5.sp, color = colors.muted)
        if (problem.detail.isNotEmpty()) SelectionContainer { Txt(problem.detail, size = 13.sp, color = colors.faint, lines = 6) }
        Pill("Continue", Modifier.padding(top = 8.dp), height = 38.dp) { store.send("Continue", emptyList()) }
    }
}

@Composable
private fun Question(store: Store, dialog: Dialog) = Card(Modifier.fillMaxWidth().padding(vertical = 10.dp)) {
    Column(Modifier.padding(16.dp), Arrangement.spacedBy(8.dp)) {
        Txt(dialog.title, size = 16.sp, weight = FontWeight.SemiBold)
        if (dialog.message.isNotEmpty()) {
            val isCommand = dialog.title.startsWith("Run this")
            val family = if (isCommand) Mono else FontFamily.Default
            // A command is worth copying before it is allowed.
            SelectionContainer { Txt(dialog.message, size = if (isCommand) 13.5.sp else 15.sp, color = colors.soft, family = family) }
        }
        if (dialog.method == "input") {
            var text by remember(dialog.id) { mutableStateOf(dialog.prefill) }
            Field(text, "Your answer") { text = it }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Pill("Send", primary = true) { store.answer(text) }
                Pill("Cancel") { store.answer(null) }
            }
            return@Column
        }
        if (dialog.method == "secret") {
            // Not `rememberSaveable`: that is written to the disk of the phone.
            var secret by remember(dialog.id) { mutableStateOf("") }
            val keys = KeyboardOptions(keyboardType = KeyboardType.Password, autoCorrectEnabled = false, imeAction = ImeAction.Done)
            Field(secret, "Type or paste it here", keys = keys, secret = true) { secret = it }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Pill("Give", primary = true) { store.giveSecret(secret) }
                Pill("No") { store.answer("No") }
            }
            return@Column
        }
        val options = if (dialog.method == "confirm") listOf("Allow", "Deny") else dialog.options
        Column(Modifier.padding(top = 4.dp), Arrangement.spacedBy(8.dp)) {
            options.forEachIndexed { ix, option ->
                Pill(option, Modifier.fillMaxWidth(), primary = ix == 0) { store.answer(option) }
            }
        }
    }
}
