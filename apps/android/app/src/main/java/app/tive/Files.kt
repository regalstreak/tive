package app.tive

import android.graphics.BitmapFactory
import android.util.Base64
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonPrimitive

/** A text field holds all of it at once, which phones are slow at. */
private const val EDITABLE = 120_000

private fun join(folder: String, name: String) = if (folder.isEmpty()) name else "$folder/$name"

/** Puts something into the message as a block of code. */
fun quote(intro: String, language: String, text: String) {
    var fence = "```"
    while (fence in text) fence += "`"
    val before = draft.text.trimEnd().let { if (it.isEmpty()) "" else "$it\n\n" }
    draft.put("$before$intro\n$fence$language\n${text.trimEnd()}\n$fence\n")
}

@Composable
fun FilesPage(store: Store, nav: Navigator) {
    val open = store.openFolders
    // Out here, so that the way back from a file leads to the same place.
    val place = rememberLazyListState()
    var query by remember { mutableStateOf("") }
    LaunchedEffect(store.open, store.connected, store.meta.changes) {
        store.listFolder("")
        open.keys.forEach { store.listFolder(it) }
        store.file?.let { store.readFile(it.path) }
    }
    LaunchedEffect(query) { if (query.isNotBlank()) store.command("files", "query" to JsonPrimitive(query.trim())) }
    Swap(store.file, Modifier.fillMaxSize(), key = { it?.path }, at = { if (it == null) 0 else 1 }) { file ->
        if (file != null) FilePage(store, nav, file) else Tree(store, nav, open, place, query) { query = it }
    }
}

@Composable
private fun Tree(
    store: Store, nav: Navigator, open: MutableMap<String, Boolean>, place: LazyListState, query: String, onQuery: (String) -> Unit,
) {
    val rows = remember(query, store.files, store.folders.toMap(), open.toMap()) {
        if (query.isNotBlank()) {
            store.files.second.map { Triple(it, Entry(it), 0) }
        } else {
            buildList {
                fun add(folder: String, depth: Int) {
                    for (entry in store.folders[folder].orEmpty()) {
                        val path = join(folder, entry.name)
                        add(Triple(path, entry, depth))
                        if (open[path] == true) add(path, depth + 1)
                    }
                }
                add("", 0)
            }
        }
    }
    Column(Modifier.fillMaxSize().imePadding()) {
        Search(query, Modifier.padding(horizontal = 14.dp, vertical = 4.dp), "Find a file", onChange = onQuery)
        // Nothing has arrived: either it is on its way, or the computer is out of reach.
        if (query.isBlank() && store.folders[""] == null) {
            if (store.connected) Box(Modifier.weight(1f).fillMaxWidth(), Alignment.Center) { Working() }
            else Offline(store, Modifier.weight(1f))
            return@Column
        }
        LazyColumn(Modifier.weight(1f).dismissKeyboardOnScroll(place), place, contentPadding = PaddingValues(8.dp, 4.dp, 8.dp, 40.dp)) {
            items(rows, { it.first }) { (path, entry, depth) ->
                val moves = if (query.isBlank()) Modifier.animateItem(glide(), glide(), glide()) else Modifier
                Row(
                    moves.fillMaxWidth().press(onHold = { draft.put("${draft.text}@$path "); nav.place = null }) {
                        if (!entry.isDir) {
                            val beside = { rows.filter { !it.second.isDir && it.first.substringBeforeLast('/', "") == path.substringBeforeLast('/', "") }.map { it.first } }
                            if (!store.look(path, beside()) && !store.openByPlugin(path)) store.readFile(path)
                        } else if (open.remove(path) == null) {
                            open[path] = true
                            store.listFolder(path)
                        }
                    }.heightIn(min = 44.dp).padding(start = (10 + 18 * depth).dp, end = 10.dp),
                    Arrangement.spacedBy(9.dp), Alignment.CenterVertically,
                ) {
                    val isOpen = open[path] == true
                    val faded = Modifier.alpha(if (entry.ignored) 0.5f else 1f)
                    if (entry.isDir) Arrow(isOpen) else Spacer(Modifier.width(12.dp))
                    if (entry.isDir) Icon(if (isOpen) "folder-open" else "folder", faded, 18.dp) else FileIcon(path, faded, 18.dp)
                    // Found files say where they are, after their name.
                    val folder = entry.name.substringBeforeLast('/', "")
                    val color = if (entry.ignored) colors.faint else colors.text
                    Txt(entry.name.substringAfterLast('/'), Modifier.weight(1f, fill = false), size = 15.sp, color = color, lines = 1)
                    if (folder.isNotEmpty()) Txt(folder, Modifier.weight(1f, fill = false), size = 13.sp, color = colors.faint, lines = 1)
                }
            }
        }
    }
}

@Composable
private fun FilePage(store: Store, nav: Navigator, file: Opened) {
    var writing by remember(file.path) { mutableStateOf<String?>(null) }
    // The first and last chosen line.
    var chosen by remember(file.path) { mutableStateOf<Pair<Int, Int>?>(null) }
    // As it was when the writing began: what is on disk may move on.
    var before by remember(file.path) { mutableStateOf(file) }
    // A line that is named is one of the source.
    var source by remember(file.path) { mutableStateOf(store.wantedLine != null) }
    val isPage = file.blocks.isNotEmpty() && !source
    val context = LocalContext.current
    val thing = store.thing(file.path)
    val save = store.saves.of(thing)
    val act = {
        when {
            save == null -> store.saves.start(thing)
            save.saved == null -> store.saves.cancel(save)
            else -> store.saves.show(context, save)
        }
    }
    // What was typed and not saved is only thrown away when asked twice.
    var sure by remember { mutableStateOf(false) }
    fun leave() {
        val typed = writing
        if (typed == null) store.file = null
        else if (sure || typed == before.text) {
            writing = null
            sure = false
        } else {
            sure = true
            store.toast = "Tap again to discard the changes"
        }
    }
    LaunchedEffect(writing) { sure = false }
    BackHandler { leave() }
    Column(Modifier.fillMaxSize().imePadding()) {
        Row(
            Modifier.fillMaxWidth().padding(start = 6.dp, end = 12.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
        ) {
            RoundButton(if (writing != null) "close" else "back", if (writing != null) "Discard the changes" else "Back to the files") { leave() }
            FileIcon(file.path)
            Column(Modifier.weight(1f)) {
                Txt(file.path.substringAfterLast('/'), weight = FontWeight.Medium, lines = 1)
                val folder = file.path.substringBeforeLast('/', "")
                val under = when {
                    save == null -> folder
                    save.saved != null -> "In Downloads"
                    save.size == 0L -> "Saving…"
                    else -> "Saving ${save.got * 100 / save.size}% of ${megabytes(save.size)}"
                }
                if (under.isNotEmpty()) Txt(under, size = 12.5.sp, color = if (save == null) colors.faint else colors.accent, lines = 1)
            }
            val text = file.text
            val written = writing
            if (written != null) {
                Pill("Save", primary = true, height = 36.dp) {
                    store.command(
                        "write_file", "path" to JsonPrimitive(file.path), "text" to JsonPrimitive(written),
                        "modified" to JsonPrimitive(before.modified),
                    )
                    writing = null
                }
            } else {
                if (file.blocks.isNotEmpty()) {
                    RoundButton(if (source) "file-text" else "code", if (source) "Show as a page" else "Show the source") {
                        source = !source
                        chosen = null
                    }
                }
                if (file.modified != 0L) {
                    val (icon, label) = when {
                        save == null -> "download" to "Save to Downloads"
                        save.saved == null -> "close" to "Stop saving"
                        else -> "open" to "Open"
                    }
                    RoundButton(icon, label) { act() }
                }
                if (text != null && text.length < EDITABLE) {
                    Pill("Edit", height = 36.dp) {
                        before = file
                        writing = text
                    }
                }
                Pill("Add", height = 36.dp) {
                    val lines = chosen
                    if (lines == null || text == null) {
                        draft.put("${draft.text}@${file.path} ")
                    } else {
                        val (first, last) = minOf(lines.first, lines.second) to maxOf(lines.first, lines.second)
                        val place = if (first == last) "line ${first + 1}" else "lines ${first + 1}–${last + 1}"
                        val part = text.lines().subList(first, (last + 1).coerceAtMost(text.lines().size)).joinToString("\n")
                        quote("From `${file.path}`, $place:", file.path.substringAfterLast('.', ""), part)
                    }
                    store.file = null
                    nav.place = null
                }
            }
        }
        val written = writing
        when {
            written != null -> Writing(written) { writing = it }
            file.problem != null -> Note("Cannot show it: ${file.problem}")
            file.data != null -> {
                val image = remember(file.data) {
                    val bytes = Base64.decode(file.data, Base64.DEFAULT)
                    BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
                }
                if (image == null) Note("The picture is damaged") else Image(image, file.path, Modifier.fillMaxSize().padding(16.dp))
            }
            isPage -> SelectionContainer {
                LazyColumn(
                    Modifier.fillMaxSize().appears(), contentPadding = PaddingValues(20.dp, 10.dp, 20.dp, 60.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) { items(file.blocks) { BlockView(it) } }
            }
            file.text != null -> Code(file, store.wantedLine?.minus(1), { store.wantedLine = null; chosen = it to it }) { line, extends ->
                store.feel(Feel.Step)
                val now = chosen
                chosen = if (extends && now != null) now.first to line else if (now == line to line) null else line to line
            }
            file.modified == 0L -> Box(Modifier.fillMaxSize(), Alignment.Center) { Working() }
            else -> Column(Modifier.fillMaxSize().padding(32.dp), Arrangement.spacedBy(14.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
                FileIcon(file.path, size = 52.dp)
                Txt("Cannot be shown here · ${megabytes(file.size)}", color = colors.muted, align = TextAlign.Center)
                val label = if (save == null) "Save to Downloads" else if (save.saved == null) "Stop" else "Open"
                Pill(label, primary = save == null || save.saved != null) { act() }
                Pill("Open in another app") { store.saves.hand(context, thing, false) }
            }
        }
        SideEffect { Chosen.value = chosen }
    }
}

/** Which lines are lit; apart, so that choosing does not draw the page again. */
private val Chosen = mutableStateOf<Pair<Int, Int>?>(null)

@Composable
private fun Note(text: String) = Box(Modifier.fillMaxSize().padding(32.dp), Alignment.Center) {
    Txt(text, color = colors.muted, align = TextAlign.Center)
}

/** Tap a line to choose it, and hold another to choose all between. */
@Composable
private fun Code(file: Opened, wanted: Int?, onFound: (Int) -> Unit, onChoose: (Int, Boolean) -> Unit) {
    val side = rememberScrollState()
    // All lines go sideways together, so each has room for the longest: with room
    // of its own, a short one would stop before the others.
    val measurer = rememberTextMeasurer()
    val width = with(LocalDensity.current) {
        remember(file.lines, this) {
            val texts = file.lines.map { it.jsonArray[0].jsonPrimitive.content }
            val style = TextStyle(fontSize = 12.5.sp, fontFamily = Mono)
            // Some letters are wider than others in the count.
            val longest = texts.sortedByDescending { it.length }.take(8)
            longest.maxOfOrNull { measurer.measure(it.take(4000), style, softWrap = false).size.width }?.toDp() ?: 0.dp
        }
    }
    val gutter = (file.lines.size.toString().length.coerceAtLeast(2) * 8 + 18).dp
    val lit = Chosen.value?.let { (a, b) -> minOf(a, b)..maxOf(a, b) }
    val list = rememberLazyListState()
    // Such as the line that an error in a terminal names.
    LaunchedEffect(wanted, file.lines.size) {
        if (wanted == null || file.lines.isEmpty()) return@LaunchedEffect
        val line = wanted.coerceIn(file.lines.indices)
        list.scrollToItem((line - 6).coerceAtLeast(0))
        onFound(line)
    }
    LazyColumn(Modifier.fillMaxSize().appears(), list, contentPadding = PaddingValues(top = 6.dp, bottom = 60.dp)) {
        items(file.lines.size, { it }) { ix ->
            val (text, tokens) = file.lines[ix].jsonArray
            Row(
                Modifier.fillMaxWidth().background(if (lit != null && ix in lit) colors.accent.copy(alpha = 0.22f) else Color.Transparent)
                    .pointerInput(ix) { detectTapGestures(onLongPress = { onChoose(ix, true) }) { onChoose(ix, false) } },
            ) {
                Txt(
                    "${ix + 1}", Modifier.width(gutter).padding(end = 10.dp), size = 12.sp, family = Mono, color = colors.faint,
                    align = TextAlign.End, height = 1.6.em,
                )
                Box(Modifier.weight(1f).horizontalScroll(side)) {
                    @Suppress("UNCHECKED_CAST")
                    val colored = coloured(text.jsonPrimitive.content.ifEmpty { " " }, tokens.jsonArray as List<List<JsonElement>>)
                    Txt(colored, Modifier.widthIn(min = width + 24.dp).padding(end = 24.dp), size = 12.5.sp, family = Mono, color = colors.soft, height = 1.53.em)
                }
            }
        }
    }
}

@Composable
private fun Writing(text: String, onChange: (String) -> Unit) = Box(
    Modifier.fillMaxSize().verticalScroll(rememberScrollState()).horizontalScroll(rememberScrollState()).padding(16.dp),
) {
    BasicTextField(
        text, onChange, Modifier.widthIn(min = 340.dp).heightIn(min = 400.dp),
        textStyle = TextStyle(color = colors.text, fontSize = 13.sp, fontFamily = Mono, lineHeight = 1.5.em),
        cursorBrush = SolidColor(colors.accent),
        keyboardOptions = KeyboardOptions(KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii),
    )
}
