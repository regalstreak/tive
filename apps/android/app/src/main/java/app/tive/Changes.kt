package app.tive

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.math.roundToInt

private val TURN = "scope" to JsonPrimitive("turn")

/** Files, their diffs, and the one next step from here to a pull request. */
@Composable
fun ChangesPage(store: Store) {
    LaunchedEffect(Unit) { store.refreshChanges() }
    val open = remember { mutableStateMapOf<String, Boolean>() }
    val list = rememberLazyListState()
    val curtain = remember { Curtain() }
    val scope = rememberCoroutineScope()
    // Opens as soon as its diff is here.
    var wanted by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(wanted, store.diffs[wanted]) {
        val path = wanted?.takeIf { it in store.diffs } ?: return@LaunchedEffect
        scope.launch { curtain.move(path, true) }
        wanted = null
    }
    // What was tapped once to be undone; everything if empty.
    var sure by remember { mutableStateOf<String?>(null) }
    val standing = store.standing
    val files = standing?.files.orEmpty()
    // Rather than files, the page about the pull request.
    var pulls by remember(store.open) { mutableStateOf(false) }
    var past by remember(store.open) { mutableStateOf(false) }
    // The comment that is being written.
    var writing by remember(store.open) { mutableStateOf<LineComment?>(null) }
    LaunchedEffect(store.open) { store.pull = null; store.pullAsked = false; store.pullProblem = null; store.past = null }
    fun undo(path: String) {
        if (sure != path) {
            sure = path
            return
        }
        sure = null
        val file = if (path.isEmpty()) null else JsonPrimitive(path)
        if (store.turnOnly) store.git("undo_turn", "path" to file, TURN) else store.git("discard", "path" to file)
    }
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(end = 20.dp), verticalAlignment = Alignment.CenterVertically) {
            val choose = { tab: Int ->
                pulls = tab == 2
                past = tab == 3
                store.past = null
                if (tab < 2) store.showScope(tab == 1)
                open.clear()
                sure = null
            }
            // Without a remote there is nobody to ask.
            val tabs = if (standing?.remote != null || pulls) listOf(0, 1, 3, 2) else listOf(0, 1, 3)
            val at = if (pulls) 2 else if (past) 3 else if (store.turnOnly) 1 else 0
            TabStrip(tabs, at, { it }, { listOf("Uncommitted", "Last turn", "Pull request", "History")[it] }, null, choose, {}, null)
            Gap()
            // The sum of it belongs to what is chosen beside it.
            if (files.isNotEmpty() && !pulls && !past) Counts(files.sumOf { it.additions }, files.sumOf { it.deletions })
        }
        val rank = if (pulls) 3 else if (past) 2 else if (store.turnOnly) 1 else 0
        Column(Modifier.weight(1f).turns(rank)) {
            if (pulls) return@Column PullPage(store)
            if (past) return@Column PastPage(store)
            if (files.isEmpty()) {
                Empty(store, standing, Modifier.weight(1f))
            } else {
                Row(
                    Modifier.heightIn(min = 40.dp).padding(start = 20.dp, end = 10.dp, top = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Txt(if (files.size == 1) "1 file" else "${files.size} files", size = 13.sp, color = colors.muted, weight = FontWeight.Medium)
                    Gap()
                    if (store.turnOnly) {
                        val asks = sure == ""
                        val text = if (asks) "Tap again to undo all" else "Undo turn"
                        Txt(text, Modifier.tap { undo("") }.padding(10.dp), size = 13.sp, color = if (asks) colors.removed else colors.soft, weight = FontWeight.Medium)
                    }
                }
                LazyColumn(Modifier.weight(1f).padding(horizontal = 8.dp).dismissKeyboardOnScroll(list), list) {
                    files.forEach { file ->
                        val isOpen = open[file.path] == true
                        val lines = store.diffs[file.path]
                        item(file.path) {
                            FileRow(
                                // What a curtain moves must not be late by a spring of its own.
                                Modifier.animateItem(glide(), if (curtain.path == null) glide() else null, glide()),
                                file, isOpen, sure == file.path, { undo(file.path) },
                                if (store.turnOnly) null else store) {
                                sure = null
                                if (isOpen) open.remove(file.path) else open[file.path] = true
                                if (file.path in store.diffs || file.binary) scope.launch { curtain.move(file.path, !isOpen) }
                                else if (isOpen) wanted = null
                                else {
                                    wanted = file.path
                                    store.loadDiff(file.path)
                                }
                            }
                        }
                        when {
                            curtain.path == file.path -> item("${file.path} curtain") {
                                Column(Modifier.fillMaxWidth().unfolded(list.layoutInfo.viewportSize.height) { curtain.share.value }) {
                                    when {
                                        file.binary -> Note(BINARY, Modifier)
                                        lines == null -> {}
                                        lines.isEmpty() -> Note(NO_LINES, Modifier)
                                        else -> lines.take(FITS).forEach { DiffRow(it, Modifier) }
                                    }
                                }
                            }
                            !isOpen -> {}
                            file.binary -> item("${file.path} note") { Note(BINARY, Modifier) }
                            lines == null || wanted == file.path -> item("${file.path} waits") { Late { Box(Modifier.padding(20.dp)) { Working() } } }
                            lines.isEmpty() -> item("${file.path} note") { Note(NO_LINES, Modifier) }
                            else -> items(lines.size, { "${file.path} $it" }) { ix ->
                                val line = lines[ix]
                                val about = LineComment(file.path, line.number, line.kind == "-", line.text)
                                val known = store.comments.find { it.isAt(about) }
                                Column {
                                    val row = if (line.kind == "~") Modifier else Modifier.tap { writing = known ?: about }
                                    DiffRow(line, row)
                                    when {
                                        line.kind == "~" -> {}
                                        writing?.isAt(about) == true -> WriteComment(known?.text.orEmpty(), { writing = null }) { text ->
                                            store.comment(about.copy(text = text))
                                            writing = null
                                        }
                                        known != null -> Commented(known) { writing = known }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if (writing == null && store.comments.isNotEmpty()) CommentBar(store)
            // The keyboard has the room while a comment is written.
            if (standing != null && !store.turnOnly && writing == null && (standing.unfinished != null || standing.conflicts > 0)) Unfinished(store, standing)
            else if (standing?.isRepo == true && writing == null) Foot(store, standing)
            else if (writing != null) Spacer(Modifier.navigationBarsPadding().imePadding())
        }
    }
}

private fun LineComment.isAt(other: LineComment) = path == other.path && line == other.line && removed == other.removed

/** Without words, the one at that line goes. */
private fun Store.comment(about: LineComment) = request("comment_set", "comment" to buildJsonObject {
    put("path", about.path)
    put("line", about.line)
    put("removed", about.removed)
    put("code", about.code)
    put("text", about.text.trim())
}, "sid" to JsonPrimitive(open.orEmpty()))

@Composable
private fun Commented(comment: LineComment, onTap: () -> Unit) = Row(
    Modifier.fillMaxWidth().padding(start = 38.dp, end = 8.dp, top = 5.dp, bottom = 5.dp)
        .lit(Lit.Card, RoundedCornerShape(13.dp)).press(onTap = onTap).padding(horizontal = 12.dp, vertical = 9.dp),
    Arrangement.spacedBy(9.dp),
) {
    Icon("chat", Modifier.padding(top = 3.dp), 14.dp, colors.faint)
    Txt(comment.text, Modifier.weight(1f), size = 14.5.sp)
}

@Composable
private fun WriteComment(before: String, onCancel: () -> Unit, onKeep: (String) -> Unit) {
    var text by remember { mutableStateOf(before) }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Column(
        Modifier.fillMaxWidth().padding(start = 12.dp, end = 8.dp, top = 6.dp, bottom = 6.dp)
            .lit(Lit.Card, RoundedCornerShape(16.dp)).padding(8.dp),
    ) {
        Box(Modifier.focusRequester(focus)) { Field(text, "What should change here?", bare = true) { text = it } }
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp, Alignment.End), Alignment.CenterVertically) {
            Pill("Cancel", height = 34.dp, onTap = onCancel)
            if (before.isNotEmpty()) Pill("Remove", height = 34.dp) { onKeep("") }
            Pill(if (before.isEmpty()) "Comment" else "Save", primary = true, enabled = text.isNotBlank(), height = 34.dp) { onKeep(text) }
        }
    }
}

/** How many wait, and sending them all at once. */
@Composable
private fun CommentBar(store: Store) {
    var sure by remember { mutableStateOf(false) }
    val sid = "sid" to JsonPrimitive(store.open.orEmpty())
    val count = store.comments.size
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp).lit(Lit.Card, RoundedCornerShape(20.dp))
            .padding(start = 14.dp, end = 7.dp, top = 7.dp, bottom = 7.dp),
        Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
    ) {
        Txt(if (count == 1) "1 comment" else "$count comments", Modifier.weight(1f), size = 14.sp, color = colors.soft, lines = 1)
        Pill(if (sure) "Tap again" else "Discard", height = 34.dp) {
            if (sure) store.request("comments_drop", sid)
            sure = !sure
        }
        Pill("Send", primary = true, height = 34.dp) { store.request("comments_send", sid, "whenDone" to JsonPrimitive(!store.steers)) }
    }
}

private const val BINARY = "Not text, so there is nothing to show"
private const val NO_LINES = "Only its name or permissions changed"

/** More lines than any phone shows at once. */
private const val FITS = 56

/** A diff on its way open or closed: what fits on the screen, uncovered from the top. The rest is only there after. */
private class Curtain {
    var path by mutableStateOf<String?>(null)
    val share = Animatable(0f)

    suspend fun move(to: String, opens: Boolean) {
        // Whoever changes their mind halfway goes on from there.
        if (path != to) share.snapTo(if (opens) 0f else 1f)
        path = to
        share.animateTo(if (opens) 1f else 0f, spring(stiffness = 420f, visibilityThreshold = 0.0005f))
        path = null
    }
}

/** Only that share of what fits in `most`, from the top. A little of it is only a hint. */
private fun Modifier.unfolded(most: Int, share: () -> Float) = clipToBounds().layout { it, room ->
    val placed = it.measure(room)
    val shown = minOf(placed.height, most) * share()
    layout(placed.width, shown.roundToInt()) {
        placed.placeWithLayer(0, 0) {
            alpha = (shown / 64.dp.toPx()).coerceAtMost(1f)
            compositingStrategy = CompositingStrategy.ModulateAlpha
        }
    }
}

/** Says that something takes long, once it does. */
@Composable
private fun Late(content: @Composable () -> Unit) {
    var late by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) { delay(300); late = true }
    if (late) content()
}

/** One of a few, side by side. */
@Composable
fun Choices(names: List<String>, chosen: Int, onChoose: (Int) -> Unit) {
    val slide = remember { Slide() }
    slide.Follow(chosen)
    Row(Modifier.lit(Lit.Card, RoundedCornerShape(13.dp)).padding(3.dp).then(slide.behind(Lit.Chosen.look, 10.dp))) {
        names.forEachIndexed { ix, name ->
            val on = ix == chosen
            Box(
                slide.place(ix).tap { onChoose(ix) }.heightIn(min = 30.dp).padding(horizontal = 12.dp),
                Alignment.Center,
            ) { Txt(name, size = 13.5.sp, color = if (on) colors.text else colors.muted, weight = FontWeight.Medium) }
        }
    }
}

@Composable
private fun Empty(store: Store, standing: Standing?, modifier: Modifier) =
    // A computer that cannot be reached is not the same as nothing to show.
    if (standing == null && !store.connected) Offline(store, modifier)
    else Column(modifier.fillMaxWidth().padding(32.dp), Arrangement.Center, Alignment.CenterHorizontally) {
        if (standing == null) {
            Working()
            return@Column
        }
        val (title, detail) = when {
            !standing.isRepo -> "No git here" to "Run git init in this folder to see and undo changes"
            store.turnOnly -> "Nothing" to "The last turn changed no files"
            else -> "All committed" to "Changes show up here as they are made"
        }
        Txt(title, size = 17.sp, weight = FontWeight.Medium)
        Txt(detail, Modifier.padding(top = 4.dp), color = colors.muted, align = TextAlign.Center)
    }

@Composable
private fun Note(text: String, modifier: Modifier) =
    Txt(text, modifier.padding(start = 34.dp, top = 6.dp, bottom = 12.dp), size = 14.sp, color = colors.faint)

@Composable
private fun FileRow(modifier: Modifier, file: ChangedFile, open: Boolean, sure: Boolean, onUndo: () -> Unit, picks: Store?, onTap: () -> Unit) = Row(
    modifier.fillMaxWidth().press(onTap = onTap).padding(start = 12.dp, end = 4.dp),
    Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
) {
    Arrow(open, 13.dp)
    val isConflict = file.status == "conflict"
    if (picks != null && !isConflict) Tick(file.staged) {
        picks.command("stage", "path" to JsonPrimitive(file.path), "on" to JsonPrimitive(file.staged != "all"))
    }
    FileIcon(file.path)
    Column(Modifier.weight(1f).padding(vertical = 9.dp)) {
        val color = if (isConflict) colors.working else if (file.status == "added") colors.added else if (file.status == "deleted") colors.removed else colors.text
        Txt(file.path.substringAfterLast('/'), size = 15.5.sp, color = color, lines = 1)
        val folder = file.oldPath?.let { "was ${it.substringAfterLast('/')}" } ?: file.path.substringBeforeLast('/', "")
        if (folder.isNotEmpty()) Txt(folder, size = 12.5.sp, color = colors.faint, lines = 1)
    }
    if (isConflict && picks != null) {
        listOf("Ours" to false, "Theirs" to true).forEach { (name, theirs) ->
            Pill(name, height = 32.dp) { picks.command("take_side", "path" to JsonPrimitive(file.path), "theirs" to JsonPrimitive(theirs)) }
        }
    } else if (sure) {
        Txt("Tap again to undo", Modifier.tap(onTap = onUndo).padding(10.dp), size = 14.sp, color = colors.removed)
    } else {
        Counts(file.additions, file.deletions)
        RoundButton("undo", "Undo changes to this file", glyph = 16.dp, color = colors.faint, onTap = onUndo)
    }
}

/** Whether a file goes into the next commit. */
@Composable
private fun Tick(staged: String?, onTap: () -> Unit) = Box(Modifier.tap(onTap = onTap).padding(vertical = 8.dp), Alignment.Center) {
    val shape = RoundedCornerShape(6.dp)
    val look = if (staged != null) Modifier.background(colors.accent, shape) else Modifier.border(1.dp, colors.faint, shape)
    Box(Modifier.size(20.dp).then(look).semantics { contentDescription = if (staged != null) "In the commit" else "Not in the commit" }, Alignment.Center) {
        if (staged != null) Icon(if (staged == "all") "check" else "minimize", size = 13.dp, color = Color.White)
    }
}

@Composable
fun DiffRow(line: DiffLine, modifier: Modifier) {
    if (line.kind == "~") {
        Row(modifier.fillMaxWidth().padding(vertical = 8.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
            Box(Modifier.weight(1f).height(1.dp).background(colors.hairline))
            Txt(if (line.number == 1) "1 line" else "${line.number} lines", size = 12.sp, color = colors.faint)
            Box(Modifier.weight(1f).height(1.dp).background(colors.hairline))
        }
        return
    }
    val mark = if (line.kind == "+") colors.added else if (line.kind == "-") colors.removed else Color.Transparent
    val tint = if (line.kind == " ") mark else mark.copy(alpha = 0.12f)
    Row(modifier.fillMaxWidth().background(tint)) {
        val gutter = Modifier.width(38.dp).padding(end = 6.dp)
        Txt("${line.number}", gutter, size = 11.5.sp, family = Mono, color = colors.faint, align = TextAlign.End, height = 1.6.em)
        Txt(line.kind.replace('-', '−'), Modifier.width(13.dp), size = 12.5.sp, family = Mono, color = mark, height = 1.5.em)
        val text = coloured(line.text.ifEmpty { " " }, line.tokens)
        Txt(text, Modifier.weight(1f).padding(end = 6.dp), size = 12.5.sp, family = Mono, color = colors.soft, height = 1.5.em)
    }
}

private val STEPS = mapOf(
    "commit" to "Commit", "push" to "Push", "merge" to "Merge",
    "pull_request" to "Create pull request", "remove_worktree" to "Remove copy",
)

@Composable
private fun Foot(store: Store, standing: Standing) {
    val meta = store.meta
    var message by remember { mutableStateOf("") }
    val copy = meta.worktree != null
    val side = standing.branch != null && standing.branch != standing.defaultBranch
    val shares = standing.remote != null && standing.branch != null
    val next = when {
        // What the last turn did is not all there is to know for a next step.
        store.turnOnly -> null
        standing.files.isNotEmpty() -> "commit"
        copy && standing.ownCommits == 0 -> "remove_worktree"
        copy -> "merge"
        shares && (standing.ahead > 0 || standing.upstream == null) -> "push"
        shares && side -> "pull_request"
        else -> null
    }
    val name = tidyTitle(meta.name ?: meta.preview ?: "")
    val title = if (name.length <= 72) name else name.take(72).substringBeforeLast(' ')
    val text = JsonPrimitive(message.trim().ifEmpty { title })
    fun propose() = store.git("pull_request", "title" to text, "body" to JsonPrimitive(""))
    Column(
        // One thing, as the message box is: what is written, where it goes, and the button.
        Modifier.fillMaxWidth().background(colors.canvas).navigationBarsPadding().imePadding()
            .padding(horizontal = 12.dp, vertical = 8.dp).lit(Lit.Card, RoundedCornerShape(22.dp)).padding(8.dp),
        Arrangement.spacedBy(6.dp),
    ) {
        if (next == "commit" || next == "pull_request") {
            Field(message, if (next == "commit") "Commit message" else "Title", bare = true) { message = it }
        }
        Row(Modifier.fillMaxWidth().padding(start = 8.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Icon("branch", size = 16.dp, color = colors.muted)
            Txt(standing.branch ?: "No branch", Modifier.weight(1f), size = 14.sp, color = colors.muted, lines = 1)
            val free = !store.gitBusy
            if (next == "merge" && standing.remote != null) Pill("Pull request", enabled = free, height = 38.dp) { propose() }
            if (next != null) {
                val chosen = next == "commit" && standing.staged > 0
                Pill(if (!free) "Working…" else if (chosen) "Commit ${standing.staged}" else STEPS.getValue(next), primary = true, enabled = free, height = 38.dp) {
                    when (next) {
                        "commit" -> store.git("commit", "message" to text, "staged" to JsonPrimitive(chosen))
                        "pull_request" -> propose()
                        "remove_worktree" -> store.request(next, "sid" to JsonPrimitive(store.open.orEmpty()))
                        else -> store.git(next)
                    }
                    message = ""
                }
            }
        }
    }
}
