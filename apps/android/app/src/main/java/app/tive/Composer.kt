package app.tive

import android.content.Intent
import android.graphics.BitmapFactory
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.animateContentSize
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.content.MediaType
import androidx.compose.foundation.content.ReceiveContentListener
import androidx.compose.foundation.content.consume
import androidx.compose.foundation.content.contentReceiver
import androidx.compose.foundation.content.hasMediaType
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import kotlinx.coroutines.launch
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.Placeable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import androidx.compose.ui.util.lerp
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonPrimitive

/** What is being written, for the message box and the sheet behind its `+`. */
class Draft {
    val field = TextFieldState()
    val text get() = field.text.toString()
    val files = mutableStateListOf<Outgoing>()

    fun put(text: String) = field.setTextAndPlaceCursorAtEnd(text)

    /** The word up to the cursor. */
    val word get() = text.take(field.selection.start).takeLastWhile { !it.isWhitespace() }

    fun replaceWord(with: String) {
        val end = field.selection.start
        val start = end - word.length
        field.edit {
            replace(start, end, with)
            placeCursorBeforeCharAt(start + with.length)
        }
    }
}

val draft = Draft()

@OptIn(androidx.compose.foundation.ExperimentalFoundationApi::class)
@Composable
fun Composer(store: Store, nav: Navigator) {
    val context = LocalContext.current
    val meta = store.meta

    val focus = LocalFocusManager.current
    // Every chat keeps what was typed in it.
    var sid by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(store.open) {
        val next = store.open ?: return@LaunchedEffect
        if (next == sid) return@LaunchedEffect
        if (sid != null) store.prefs.keepDraft(sid, draft.text)
        draft.put(store.prefs.draft(next))
        if (sid != null) nav.editing = null
        sid = next
    }
    // What was typed belongs to a chat of the computer that was left.
    var computer by remember { mutableStateOf(store.current) }
    LaunchedEffect(store.current) {
        if (computer != null && computer != store.current && sid != null) {
            store.prefs.keepDraft(sid, draft.text)
            draft.put(store.open?.let { store.prefs.draft(it) }.orEmpty())
            sid = store.open
        }
        computer = store.current
    }
    LaunchedEffect(draft.text) {
        if (draft.text.length == 1) store.command("warm")
        delay(700)
        if (sid == store.open) store.prefs.keepDraft(sid, draft.text)
    }
    // From another app, once the chat it is for is the one on screen.
    LaunchedEffect(sid, store.open, store.handed) {
        val handed = store.handed?.takeIf { sid == store.open && it.isFor(sid) } ?: return@LaunchedEffect
        store.handed = null
        val text = handed.text
        if (text.isNotEmpty()) draft.put((draft.text + "\n" + text).trim())
    }
    val dictate = rememberDictation(store, nav)
    val word = draft.word
    LaunchedEffect(word) {
        if (word.startsWith("@")) store.command("files", "query" to JsonPrimitive(word.drop(1)))
    }
    // What the agent did to files since goes back as well.
    var undoesFiles by remember(nav.editing) { mutableStateOf(false) }
    fun stopEditing() {
        nav.editing = null
        store.stay()
        draft.put("")
    }
    BackHandler(nav.editing != null) { stopEditing() }

    fun send(whenDone: Boolean? = null) {
        val text = draft.text.trim()
        if (text.isEmpty() && draft.files.isEmpty()) return
        val again = nav.editing
        nav.editing = null
        if (again == null) store.send(text, draft.files.toList(), whenDone) else store.sayAgain(again.id, text, draft.files.toList(), undoesFiles)
        undoesFiles = false
        store.prefs.keepDraft(sid, "")
        draft.put("")
        draft.files.clear()
        if (!store.prefs.keyboardStays) focus.clearFocus()
    }

    SideEffect { store.sendDraft = { send() } }

    // Pictures come from the clipboard, from a keyboard, or are dragged here.
    val pasted = remember {
        ReceiveContentListener { content ->
            if (!content.hasMediaType(MediaType.Image)) return@ReceiveContentListener content
            content.consume { item -> item.uri?.let { picking.launch { add(context, store, it) } } != null }
        }
    }
    var focused by remember { mutableStateOf(false) }
    val field = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    // Editing an earlier message puts the text in, the caret at its end and the keyboard up.
    LaunchedEffect(nav.editing) {
        nav.editing?.let {
            draft.put(it.text)
            field.requestFocus()
            keyboard?.show()
        }
    }
    LaunchedEffect(store.newCalled) {
        if (store.newCalled > 0 && store.prefs.keyboardOpens) {
            delay(250)
            field.requestFocus()
            keyboard?.show()
        }
    }
    // Whoever puts the keyboard away is done writing for now.
    val typing = WindowInsets.ime
    val density = LocalDensity.current
    LaunchedEffect(typing, density) {
        var was = false
        snapshotFlow { typing.getBottom(density) > 0 }.collect { now ->
            if (was && !now && focused) focus.clearFocus()
            was = now
        }
    }

    // What passes beneath can still be seen, and ends at the edge of the screen.
    val fade = Brush.verticalGradient(0f to colors.canvas.copy(alpha = 0f), 1f to colors.canvas.copy(alpha = 0.85f))
    Column(
        Modifier.readable().fillMaxWidth().background(fade).navigationBarsPadding().imePadding()
            .padding(start = 12.dp, end = 12.dp, top = 14.dp, bottom = 8.dp),
    ) {
        Column(Modifier.grows(), Arrangement.spacedBy(8.dp)) {
            Suggestions(store, word) { draft.replaceWord(it) }
            Running(store, nav)
            Waiting(store, nav)
            if (nav.editing != null) {
                val changed = store.going?.files ?: 0
                val what = if (changed == 0) "The replies after it are put aside" else "Also undo $changed ${if (changed == 1) "file" else "files"}"
                Strip("edit", what) {
                    if (changed > 0) Toggle(undoesFiles, what) { undoesFiles = it }
                    RoundButton("close", "Stop editing", size = 36.dp, glyph = 15.dp) { stopEditing() }
                }
            }
            store.undone?.let { undone ->
                Strip("undo", undone) {
                    Pill("Bring back", Modifier.padding(end = 2.dp), height = 34.dp) { store.command("bring_back") }
                }
            }
            store.going?.takeIf { nav.editing == null }?.let { GoingBack(store, it) }
            Spacer(Modifier)
        }
        val style = TextStyle(color = colors.text, fontSize = 16.5.sp, lineHeight = 1.4.em)
        val measurer = rememberTextMeasurer()
        val text = draft.text
        val length = remember(text, style, density) {
            if ('\n' in text) Int.MAX_VALUE else measurer.measure(text.take(200), style, softWrap = false).size.width
        }
        // How much fits beside the buttons.
        var room by remember { mutableIntStateOf(Int.MAX_VALUE) }
        val tall = focused || draft.files.isNotEmpty() || length > room
        val body = Modifier.fillMaxWidth().glass(RoundedCornerShape(28.dp))
            .pointerInput(Unit) { detectTapGestures { field.requestFocus(); keyboard?.show() } }
        Column(body.animateContentSize(glide(), Alignment.BottomStart)) {
            if (draft.files.isNotEmpty()) {
                val row = Modifier.horizontalScroll(rememberScrollState())
                Row(row.padding(start = 14.dp, end = 14.dp, top = 14.dp), Arrangement.spacedBy(8.dp)) {
                    draft.files.toList().forEach { file -> Chip(file) { draft.files.remove(file) } }
                }
            }
            if (store.voice.stage != null || store.voice.talks != null) return@Column VoiceBar(store, nav)
            Capsule(
                tall, { room = it },
                text = {
                    Box {
                        val hint = "Message Tive"
                        if (text.isEmpty()) Txt(hint, size = 16.5.sp, color = colors.muted, lines = 1)
                        BasicTextField(
                            draft.field,
                            Modifier.fillMaxWidth().contentReceiver(pasted).focusRequester(field)
                                .onFocusChanged { focused = it.isFocused }.semantics { contentDescription = "Message" },
                            textStyle = style, cursorBrush = SolidColor(colors.accent),
                            keyboardOptions = KeyboardOptions(KeyboardCapitalization.Sentences, autoCorrectEnabled = store.prefs.corrects),
                        )
                    }
                },
                plus = { RoundButton("plus", "Add to the message", size = 42.dp, glyph = 21.dp) { nav.sheet = Sheet.Add } },
                model = { Choice(meta.model?.short ?: "Model", colors.soft, FontWeight.Medium) { nav.sheet = Sheet.Models } },
                more = {
                    val level = meta.thinkingLevel?.replaceFirstChar { it.uppercase() }
                    val access = ACCESS.firstOrNull { it.first == meta.access }?.second
                    val ways = listOfNotNull(level, access).joinToString(" · ")
                    // It is measured also when there is nothing to say.
                    Box { if (ways.isNotEmpty()) Choice(ways) { nav.sheet = Sheet.Models } }
                },
                end = {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        val empty = text.isBlank() && draft.files.isEmpty()
                        RoundButton("mic", "Dictate", size = 40.dp, glyph = 19.dp, onTap = dictate)
                        if (empty && meta.busy) {
                            Box(
                                Modifier.size(40.dp).tap(label = "Stop", shrink = 0.9f) { store.stop() }
                                    .bead(),
                                Alignment.Center,
                            ) { Box(Modifier.size(13.dp).clip(RoundedCornerShape(3.dp)).background(Color.White)) }
                        } else {
                            Box(Modifier.size(40.dp).tap(label = "Send", shrink = 0.9f, onHold = { if (!empty) nav.sheet = Sheet.Sending { way ->
                                if (way == "compare") { nav.sheet = Sheet.Compare; return@Sending }
                                if (way == "beside") draft.put("/parallel ${draft.text.trim()}")
                                send(way == "later")
                            } }) { send() }.bead(!empty), Alignment.Center) {
                                Icon("send", size = 20.dp, color = if (empty) colors.muted else Color.White)
                            }
                        }
                    }
                },
            )
        }
    }
}

/**
 * The message box: one row, or with `tall` the text above and its controls below.
 * Everything stays at the bottom while it grows, and glides to its other place.
 */
@Composable
private fun Capsule(
    tall: Boolean, onRoom: (Int) -> Unit, text: @Composable () -> Unit, plus: @Composable () -> Unit,
    model: @Composable () -> Unit, more: @Composable () -> Unit, end: @Composable () -> Unit,
) {
    val at by animateFloatAsState(if (tall) 1f else 0f, glide())
    Layout(listOf(text, plus, model, more, end), Modifier.fillMaxWidth()) { (texts, pluses, models, mores, ends), constraints ->
        val width = constraints.maxWidth
        val edge = 7.dp.roundToPx()
        val short = 56.dp.roundToPx()
        val inset = 19.dp.roundToPx()
        val loose = Constraints()
        val plusBox = pluses.first().measure(loose)
        val endBox = ends.first().measure(loose)
        val left = edge + plusBox.width
        val right = width - edge - endBox.width
        val narrow = 116.dp.roundToPx()
        val modelBox = models.first().measure(Constraints(maxWidth = if (tall) 170.dp.roundToPx() else narrow))
        val room = right - left - modelBox.width.coerceAtMost(narrow) - 6.dp.roundToPx()
        onRoom(room)
        val moreBox = mores.first().measure(Constraints(maxWidth = (right - left - modelBox.width).coerceAtLeast(0)))
        val space = if (tall) width - 2 * inset else room
        val textBox = texts.first().measure(Constraints(minWidth = space, maxWidth = space, maxHeight = 190.dp.roundToPx()))
        val controls = 50.dp.roundToPx()
        val height = if (tall) controls + textBox.height + 17.dp.roundToPx() else short
        layout(width, height) {
            fun put(box: Placeable, x: Int) = box.place(x, height - (short + box.height) / 2)
            put(plusBox, edge)
            put(endBox, right)
            put(modelBox, lerp(right - modelBox.width, left, at))
            if (at > 0f) moreBox.placeWithLayer(left + modelBox.width, height - (short + moreBox.height) / 2) { alpha = at }
            val up = lerp((short + textBox.height) / 2, controls + textBox.height, at)
            textBox.place(lerp(left, inset, at), height - up)
        }
    }
}

@Composable
private fun Choice(text: String, color: Color = colors.muted, weight: FontWeight = FontWeight.Normal, onTap: () -> Unit) {
    val edge = Modifier.tap(onTap = onTap).padding(horizontal = 7.dp, vertical = 11.dp).widthIn(max = 170.dp)
    Txt(text, edge, size = 14.sp, color = color, weight = weight, lines = 1)
}

@Composable
private fun Strip(icon: String, text: String, modifier: Modifier = Modifier, detail: String = "", end: @Composable () -> Unit) = Row(
    modifier.appears().fillMaxWidth().heightIn(min = 44.dp).glass(CircleShape).padding(start = 14.dp, end = 4.dp),
    Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
) {
    Icon(icon, size = 15.dp, color = colors.faint)
    Txt(text, if (detail.isEmpty()) Modifier.weight(1f) else Modifier.widthIn(max = 215.dp), size = 14.sp, color = colors.soft, lines = 1)
    if (detail.isNotEmpty()) Txt(detail, Modifier.weight(1f), size = 13.sp, color = colors.faint, lines = 1)
    end()
}

/** Asked before anything goes back. */
@Composable
private fun GoingBack(store: Store, going: Going) = Column(
    Modifier.appears().fillMaxWidth().glass(RoundedCornerShape(24.dp)).padding(16.dp), Arrangement.spacedBy(10.dp),
) {
    Txt("Go back to here?", size = 16.sp, weight = FontWeight.SemiBold)
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Txt(going.says, size = 14.sp, color = colors.muted)
        going.stays?.let { Txt(it, size = 14.sp, color = colors.faint) }
    }
    if (going.files == 0) {
        Pill("Go back", Modifier.fillMaxWidth(), primary = true) { store.goBack(going.message, chat = true, files = false) }
    } else {
        Pill("Chat and files", Modifier.fillMaxWidth(), primary = true) { store.goBack(going.message, chat = true, files = true) }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Pill("Only the chat", Modifier.weight(1f)) { store.goBack(going.message, chat = true, files = false) }
            Pill("Only the files", Modifier.weight(1f)) { store.goBack(going.message, chat = false, files = true) }
        }
    }
    Pill("Cancel", Modifier.fillMaxWidth()) { store.stay() }
}

/** How all of them stand, as `summary` in the core says it: "1 needs you · 2 working · 1 command running". */
internal fun summary(blocks: List<Started>): String {
    val (agents, rest) = blocks.partition { it.isChat }
    val (shells, others) = rest.partition { it.kind == "terminal" }
    fun List<Started>.of(state: String) = count { it.state == state }
    fun commands(count: Int, end: String) = count to "${if (count == 1) "command" else "commands"} $end"
    val needs = agents.of("waiting") + others.of("waiting")
    return listOf(
        needs to if (needs == 1) "needs you" else "need you",
        agents.of("working") to "working", agents.of("failed") to "failed",
        commands(shells.of("working"), "running"), commands(shells.of("failed"), "failed"),
        others.of("working") to "loading", others.of("failed") to "not loaded", others.of("open") to "open",
        agents.of("done") + others.of("done") to "done", commands(shells.of("done"), "done"),
    ).filter { it.first > 0 }.take(3).joinToString(" · ") { (count, words) -> "$count $words" }
}

@Composable
private fun Mark(state: String, dot: Dp = 4.dp) {
    if (state == "working") Working(dot = dot) else if (state != "open") Dot(
        when (state) { "waiting" -> colors.working; "failed" -> colors.removed; else -> colors.added }, 6.dp, label = state,
    )
}

/** What was started from this chat, agents and commands alike: one small line, and all of it behind a tap. */
@Composable
private fun Running(store: Store, nav: Navigator) {
    val above = store.parent
    // What needs the user first, and then what still works.
    val order = listOf("waiting", "working", "failed", "open", "done")
    // Agents, and below them commands and whatever else runs.
    val blocks = store.blocks.sortedWith(compareBy({ !it.isChat }, { order.indexOf(it.state) }))
    if (above == null && blocks.isEmpty()) return
    var isOpen by remember(store.open) { mutableStateOf(false) }
    // The next one to be started does not find it open.
    LaunchedEffect(blocks.isEmpty()) { if (blocks.isEmpty()) isOpen = false }
    val line = Modifier.height(34.dp).padding(horizontal = 12.dp)
    val back: @Composable (Modifier) -> Unit = { modifier ->
        if (above != null) Row(
            modifier.appears().glass(RoundedCornerShape(17.dp)).tap(label = "Back to ${above.title}") { store.open(above.sid) }.then(line),
            Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
        ) {
            Icon("back", size = 12.dp, color = colors.faint)
            Txt(tidyTitle(above.title), size = 13.sp, color = colors.soft, lines = 1)
        }
    }
    val started: @Composable () -> Unit = {
        val text = summary(blocks)
        Column(
            Modifier.appears().then(if (isOpen) Modifier.fillMaxWidth() else Modifier)
                .glass(RoundedCornerShape(if (isOpen) 20.dp else 17.dp)).animateContentSize(glide(), Alignment.BottomStart),
        ) {
            Row(
                Modifier.then(if (isOpen) Modifier.fillMaxWidth() else Modifier)
                    .tap(label = if (isOpen) "$text, show less" else "$text, show all") { isOpen = !isOpen }.then(line),
                Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
            ) {
                if (!isOpen) Mark(blocks.minBy { order.indexOf(it.state) }.state)
                Txt(text, if (isOpen) Modifier.weight(1f) else Modifier, size = 13.sp, color = colors.soft, lines = 1)
                Icon(if (isOpen) "down" else "up", size = 11.dp, color = colors.faint)
            }
            if (isOpen) Column(Modifier.heightIn(max = 228.dp).verticalScroll(rememberScrollState()).padding(bottom = 4.dp)) {
                blocks.forEachIndexed { at, block ->
                    if (at > 0 && !block.isChat && blocks[at - 1].isChat) {
                        Box(Modifier.padding(horizontal = 12.dp, vertical = 4.dp).fillMaxWidth().height(1.dp).background(colors.hairline))
                    }
                    key(block.id) { StartedRow(store, nav, block) }
                }
            }
        }
    }
    if (blocks.isEmpty()) back(Modifier)
    else if (isOpen) { back(Modifier); started() }
    else Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) { back(Modifier.weight(1f, fill = false)); started() }
}

@Composable
private fun StartedRow(store: Store, nav: Navigator, block: Started) {
    val open = {
        when (block.kind) {
            "chat" -> store.open(block.id)
            "page" -> nav.sheet = Sheet.Live(block.id)
            "view" -> store.showView(block.id)
            else -> {
                store.meta.cwd?.let { store.chosenShell[it] = block.id }
                nav.show(Tool.Terminal)
            }
        }
    }
    val icon = if (block.isChat) "agent-${block.agent}" else when (block.kind) { "page" -> "globe"; "view" -> "puzzle"; else -> "terminal" }
    val detail = block.detail.replace('\n', ' ')
    Row(
        Modifier.fillMaxWidth().tap(label = "Open it", shrink = 0.99f, onTap = open).height(38.dp).padding(start = 12.dp),
        Arrangement.spacedBy(9.dp), Alignment.CenterVertically,
    ) {
        Icon(icon, size = 13.dp, color = colors.faint)
        Txt(
            if (block.isChat) tidyTitle(block.title) else block.title,
            if (detail.isEmpty()) Modifier.weight(1f) else Modifier.widthIn(max = 190.dp), size = 13.5.sp, color = colors.text, lines = 1,
        )
        if (detail.isNotEmpty()) Txt(detail, Modifier.weight(1f), size = 12.5.sp, color = colors.faint, lines = 1)
        val changes = block.changes?.takeIf { it.files > 0 }
        if (changes != null) Counts(changes.additions, changes.deletions)
        else if (block.branch != null) Icon("branch", size = 12.dp, color = colors.faint)
        if (block.keeps && changes != null) Pill("Keep", height = 28.dp) { store.command("compare_keep", "block" to JsonPrimitive(block.id)) }
        Mark(block.state)
        val ends = if (block.runs) "Stop it" else "Put it away"
        val end = Modifier.size(width = 44.dp, height = 38.dp).tap(label = ends, shrink = 0.9f) {
            store.command("block_close", "block" to JsonPrimitive(block.id))
        }
        Box(end, Alignment.Center) { Icon(if (block.runs) "stop" else "close", size = 12.dp, color = colors.muted) }
    }
}

/** Messages for when the agent is done: one small line, and all of them behind a tap. */
@Composable
private fun Waiting(store: Store, nav: Navigator) {
    val queue = store.meta.queue
    if (queue.isEmpty()) return
    var isOpen by remember(store.open) { mutableStateOf(false) }
    LaunchedEffect(queue.isEmpty()) { if (queue.isEmpty()) isOpen = false }
    val says = if (queue.size == 1) "Waiting: ${queue.first().line}" else "${queue.size} messages waiting"
    Column(
        Modifier.appears().then(if (isOpen) Modifier.fillMaxWidth() else Modifier)
            .glass(RoundedCornerShape(if (isOpen) 20.dp else 17.dp)).animateContentSize(glide(), Alignment.BottomStart),
    ) {
        Row(
            Modifier.then(if (isOpen) Modifier.fillMaxWidth() else Modifier)
                .tap(label = if (isOpen) "Show less" else "$says, show all") { isOpen = !isOpen }.height(34.dp).padding(horizontal = 12.dp),
            Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
        ) {
            Icon("clock", size = 13.dp, color = colors.faint)
            val title = if (isOpen) "Sent when it is done" else says
            Txt(title, Modifier.weight(1f, fill = isOpen), size = 13.sp, color = colors.soft, lines = 1)
            Icon(if (isOpen) "down" else "up", size = 11.dp, color = colors.faint)
        }
        if (isOpen) Column(Modifier.heightIn(max = 220.dp).verticalScroll(rememberScrollState()).padding(bottom = 6.dp)) {
            queue.forEach { queued ->
                key(queued.id) {
                    Row(
                        Modifier.fillMaxWidth().press(RoundedCornerShape(14.dp)) { nav.sheet = Sheet.Queued(queued) }.heightIn(min = 44.dp)
                            .padding(start = 12.dp, end = 6.dp),
                        Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
                    ) {
                        Txt(queued.line, Modifier.weight(1f), size = 14.sp, lines = 1)
                        Pill(if (store.meta.busy) "Steer" else "Send", height = 32.dp) {
                            store.command("send_queued", "message" to JsonPrimitive(queued.id))
                        }
                        Icon("more", size = 16.dp, color = colors.muted)
                        Spacer(Modifier.width(4.dp))
                    }
                }
            }
        }
    }
}

private val Queued.line get() = text.replace(Regex("\\s+"), " ").trim().ifEmpty { "Files" }

/** Files for an `@`, commands for a `/`: what they are called, what they are, what to type. */
@Composable
private fun Suggestions(store: Store, word: String, onPick: (String) -> Unit) {
    val rows: List<Triple<String, String, String>> = when {
        word.startsWith("@") && store.files.first == word.drop(1) -> store.files.second.take(6).map {
            Triple(it.substringAfterLast('/'), it.substringBeforeLast('/', ""), "@$it ")
        }
        word.startsWith("/") && draft.text.startsWith(word) -> {
            val query = word.drop(1).lowercase()
            val commands = store.agents.firstOrNull { it.id == store.meta.agent }?.commands.orEmpty()
            commands.filter { query in it.name.lowercase() }.sortedBy { !it.name.lowercase().startsWith(query) }.take(6)
                .map { Triple("/${it.name}", it.description.lineSequence().first(), "/${it.name} ") }
        }
        else -> emptyList()
    }
    if (rows.isEmpty()) return
    Column(Modifier.appears().fillMaxWidth().glass(RoundedCornerShape(24.dp)).padding(6.dp)) {
        rows.forEach { (name, detail, whole) ->
            Row(
                Modifier.fillMaxWidth().press(RoundedCornerShape(18.dp)) { onPick(whole) }.padding(horizontal = 12.dp, vertical = 11.dp),
                Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
            ) {
                if (whole.startsWith("@")) FileIcon(name, size = 17.dp)
                Txt(name, Modifier.widthIn(max = 200.dp), weight = FontWeight.Medium, lines = 1)
                Txt(detail, size = 13.5.sp, color = colors.faint, lines = 1)
            }
        }
    }
}

@Composable
private fun Chip(file: Outgoing, onRemove: () -> Unit) = Box {
    val image = remember(file) { file.preview?.let { BitmapFactory.decodeByteArray(it, 0, it.size)?.asImageBitmap() } }
    val shape = RoundedCornerShape(14.dp)
    if (image != null) {
        Image(image, file.name, Modifier.size(64.dp).clip(shape), contentScale = ContentScale.Crop)
    } else {
        Column(
            Modifier.height(64.dp).widthIn(max = 160.dp).lit(Lit.Card, shape).padding(10.dp),
            Arrangement.SpaceBetween,
        ) {
            FileIcon(file.name, size = 17.dp)
            Txt(file.name, size = 12.5.sp, lines = 1)
        }
    }
    Box(
        // Larger to a finger than to the eye.
        Modifier.align(Alignment.TopEnd).size(44.dp).tap(label = "Remove", onTap = onRemove).padding(4.dp),
        Alignment.TopEnd,
    ) {
        Box(Modifier.size(22.dp).clip(CircleShape).background(Color.Black.copy(alpha = 0.65f)), Alignment.Center) {
            Icon("close", size = 12.dp, color = Color.White)
        }
    }
}

@Composable
fun Field(
    value: String, hint: String, modifier: Modifier = Modifier, single: Boolean = true, lines: Int = 1,
    // A search or a path wants no correcting, capitalising or return key; prose does.
    keys: KeyboardOptions = KeyboardOptions(),
    // Part of a card, which is what can be seen of it.
    bare: Boolean = false, secret: Boolean = false, onDone: (() -> Unit)? = null, onChange: (String) -> Unit,
) {
    var typing by remember { mutableStateOf(false) }
    Box(
        modifier.fillMaxWidth().onFocusChanged { typing = it.hasFocus }
            .then(if (bare) Modifier else Modifier.lit(if (typing) Lit.Typing else Lit.Well, RoundedCornerShape(12.dp)))
            .padding(horizontal = if (bare) 8.dp else 14.dp, vertical = if (bare) 7.dp else 11.dp),
    ) {
        if (value.isEmpty()) Txt(hint, color = colors.faint, size = 16.sp)
        BasicTextField(
            value, onChange, Modifier.fillMaxWidth().semantics { contentDescription = hint }, singleLine = single, minLines = lines,
            cursorBrush = SolidColor(colors.accent), keyboardOptions = keys,
            keyboardActions = if (onDone == null) KeyboardActions.Default else KeyboardActions { onDone() },
            visualTransformation = if (secret) PasswordVisualTransformation() else VisualTransformation.None,
            textStyle = TextStyle(color = colors.text, fontSize = 16.sp, lineHeight = 1.4.em),
        )
    }
}
