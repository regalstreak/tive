package app.tive

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import kotlinx.serialization.json.JsonPrimitive

private val TURN = "scope" to JsonPrimitive("turn")

/** Files, their diffs, and the one next step from here to a pull request. */
@Composable
fun ChangesPage(store: Store) {
    LaunchedEffect(Unit) { store.refreshChanges() }
    val open = remember { mutableStateMapOf<String, Boolean>() }
    val list = rememberLazyListState()
    // What was tapped once to be undone; everything if empty.
    var sure by remember { mutableStateOf<String?>(null) }
    val standing = store.standing
    val files = standing?.files.orEmpty()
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
        Box(Modifier.padding(start = 14.dp, bottom = 6.dp)) {
            Choices(listOf("Not committed", "Last turn"), if (store.turnOnly) 1 else 0) {
                store.showScope(it == 1)
                open.clear()
                sure = null
            }
        }
        if (files.isEmpty()) {
            Empty(store, standing, Modifier.weight(1f))
        } else {
            Row(
                Modifier.heightIn(min = 38.dp).padding(start = 20.dp, end = 12.dp),
                Arrangement.spacedBy(9.dp), Alignment.CenterVertically,
            ) {
                Txt(if (files.size == 1) "1 file" else "${files.size} files", size = 14.sp, color = colors.muted)
                Counts(files.sumOf { it.additions }, files.sumOf { it.deletions })
                Gap()
                if (store.turnOnly) {
                    val asks = sure == ""
                    val text = if (asks) "Tap again to undo all" else "Undo turn"
                    Txt(text, Modifier.tap { undo("") }.padding(10.dp), size = 14.sp, color = if (asks) colors.removed else colors.soft)
                }
            }
            LazyColumn(Modifier.weight(1f).padding(horizontal = 8.dp).dismissKeyboardOnScroll(list), list) {
                files.forEach { file ->
                    val isOpen = open[file.path] == true
                    item(file.path) {
                        FileRow(
                            Modifier.animateItem(glide(), glide(), glide()),
                            file, isOpen, sure == file.path, { undo(file.path) }) {
                            sure = null
                            if (isOpen) {
                                open.remove(file.path)
                            } else {
                                open[file.path] = true
                                if (file.path !in store.diffs) store.loadDiff(file.path)
                            }
                        }
                    }
                    val lines = store.diffs[file.path]
                    when {
                        !isOpen -> {}
                        file.binary -> item("${file.path} note") { Note("Not text, so there is nothing to show", Modifier.animateItem(glide(), glide(), glide())) }
                        lines == null -> item("${file.path} note") { Box(Modifier.animateItem(glide(), glide(), glide()).padding(20.dp)) { Working() } }
                        lines.isEmpty() -> item("${file.path} note") { Note("Only its name or permissions changed", Modifier.animateItem(glide(), glide(), glide())) }
                        else -> items(lines.size, { "${file.path} $it" }) { DiffRow(lines[it], Modifier.animateItem(glide(), glide(), glide())) }
                    }
                }
            }
        }
        if (standing?.isRepo == true) Foot(store, standing)
    }
}

/** One of a few, side by side. */
@Composable
fun Choices(names: List<String>, chosen: Int, onChoose: (Int) -> Unit) {
    val slide = remember { Slide() }
    slide.Follow(chosen)
    Row(Modifier.clip(RoundedCornerShape(11.dp)).background(colors.raised).padding(3.dp).then(slide.behind(colors.active, 9.dp))) {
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
private fun FileRow(modifier: Modifier, file: ChangedFile, open: Boolean, sure: Boolean, onUndo: () -> Unit, onTap: () -> Unit) = Row(
    modifier.fillMaxWidth().press(onTap = onTap).padding(start = 12.dp, end = 4.dp),
    Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
) {
    Arrow(open, 13.dp)
    FileIcon(file.path)
    Column(Modifier.weight(1f).padding(vertical = 9.dp)) {
        val color = if (file.status == "added") colors.added else if (file.status == "deleted") colors.removed else colors.text
        Txt(file.path.substringAfterLast('/'), size = 15.5.sp, color = color, lines = 1)
        val folder = file.oldPath?.let { "was ${it.substringAfterLast('/')}" } ?: file.path.substringBeforeLast('/', "")
        if (folder.isNotEmpty()) Txt(folder, size = 12.5.sp, color = colors.faint, lines = 1)
    }
    if (sure) {
        Txt("Tap again to undo", Modifier.tap(onTap = onUndo).padding(10.dp), size = 14.sp, color = colors.removed)
    } else {
        Counts(file.additions, file.deletions)
        RoundButton("undo", "Undo changes to this file", glyph = 16.dp, color = colors.faint, onTap = onUndo)
    }
}

@Composable
private fun DiffRow(line: DiffLine, modifier: Modifier) {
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
        standing.files.isNotEmpty() -> if (store.turnOnly) null else "commit"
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
        Modifier.fillMaxWidth().background(colors.canvas).navigationBarsPadding().imePadding()
            .padding(horizontal = 16.dp, vertical = 10.dp),
        Arrangement.spacedBy(10.dp),
    ) {
        if (next == "commit" || next == "pull_request") {
            Field(message, if (next == "commit") "Commit message" else "Title") { message = it }
        }
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Icon("branch", size = 17.dp)
            Txt(standing.branch ?: "No branch", Modifier.weight(1f), size = 14.sp, color = colors.muted, lines = 1)
            val free = !store.gitBusy
            if (next == "merge" && standing.remote != null) Pill("Pull request", enabled = free) { propose() }
            if (next != null) {
                Pill(if (free) STEPS.getValue(next) else "Working…", primary = true, enabled = free) {
                    when (next) {
                        "commit" -> store.git("commit", "message" to text)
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
