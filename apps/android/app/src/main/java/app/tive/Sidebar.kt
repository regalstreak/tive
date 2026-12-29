package app.tive

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.snapshotFlow
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonPrimitive

private const val PER_PROJECT = 5
private const val RECENT = 7 * 86_400_000.0

/** What a chat has to say for itself, most urgent first. */
enum class Mark { Blocked, Working, Unseen }

fun Store.markOf(session: Session): Mark? = when {
    session.blocked -> Mark.Blocked
    session.busy -> Mark.Working
    session.unread || unseen[session.sid] == true -> Mark.Unseen
    else -> null
}

private sealed interface Row {
    val key: String

    data class Label(val text: String) : Row {
        override val key get() = "label $text"
    }

    data class Project(val folder: String, val folded: Boolean, val more: Int?, val mark: Mark?) : Row {
        override val key get() = "project $folder"
    }

    /** With its project in front when it stands away from it. */
    data class Chat(val session: Session, val away: Boolean, val snippet: String? = null) : Row {
        override val key get() = session.sid
    }

    /** A chat of a computer that is not looked at. */
    data class There(val computer: OtherComputer, val session: Session) : Row {
        override val key get() = "there ${session.sid}"
    }

    /** Something else than a chat: what is open, a file, or a thing one can do. */
    data class Go(val id: String, val name: String, val detail: String, val icon: String, val act: () -> Unit) : Row {
        override val key get() = "go $id"
    }

    data class Rest(val name: String, val count: Int) : Row {
        override val key get() = "rest $name"
    }
}

/** The same list as on the Mac: pinned, then projects by their latest chat. */
@Composable
fun Sidebar(store: Store, nav: Navigator, onOpened: () -> Unit) {
    var query by remember { mutableStateOf("") }
    val focus = LocalFocusManager.current
    var filter by remember { mutableStateOf<Mark?>(null) }
    var older by remember { mutableStateOf(false) }
    var archived by remember { mutableStateOf(false) }
    var later by remember { mutableStateOf(false) }
    val unfolded = remember { mutableStateMapOf<String, Boolean>() }

    LaunchedEffect(query) {
        if (query.trim().length > 1) {
            delay(180)
            store.request("search", "query" to JsonPrimitive(query.trim()))
            store.command("files", "query" to JsonPrimitive(query.trim()))
        }
    }
    val rows by remember {
        derivedStateOf { rows(store, query.trim(), filter, older, archived, later, unfolded) + goes(store, nav, query.trim(), onOpened) }
    }
    // Those that a chat started show in that one.
    val away = store.others.flatMap { it.sessions }
    val waiting = store.sessions.count { it.by == null && store.markOf(it) == Mark.Blocked } + away.count { it.blocked }
    val working = store.sessions.count { it.by == null && store.markOf(it) == Mark.Working } + away.count { it.busy && !it.blocked }
    if (filter == Mark.Blocked && waiting == 0 || filter == Mark.Working && working == 0) filter = null

    Column(Modifier.fillMaxHeight().statusBarsPadding().navigationBarsPadding()) {
        Row(Modifier.padding(start = 20.dp, end = 12.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Txt("Tive", size = 24.sp, weight = FontWeight.SemiBold)
            Gap()
            RoundButton("compose", "New chat", size = 38.dp, glyph = 19.dp, color = colors.text, lit = Lit.Quiet) {
                store.newChat()
                onOpened()
            }
        }
        Search(query, Modifier.padding(start = 14.dp, end = 14.dp, top = 8.dp, bottom = 4.dp), "Go to anything") { query = it }
        if (query.isEmpty() && waiting + working > 0) {
            Row(Modifier.padding(start = 14.dp), Arrangement.spacedBy(8.dp)) {
                if (waiting > 0) {
                    Count(if (waiting == 1) "1 needs you" else "$waiting need you", Mark.Blocked, filter == Mark.Blocked) {
                        filter = if (filter == Mark.Blocked) null else Mark.Blocked
                    }
                }
                if (working > 0) {
                    Count("$working working", Mark.Working, filter == Mark.Working) {
                        filter = if (filter == Mark.Working) null else Mark.Working
                    }
                }
            }
        }
        val list = rememberLazyListState()
        list.staysAtTop(rows.firstOrNull()?.key)
        LazyColumn(Modifier.weight(1f).goesUnder(list, colors.frame).padding(horizontal = 8.dp).dismissKeyboardOnScroll(list), list) {
            items(rows, { it.key }) { row ->
                Box(Modifier.animateItem(placementSpec = glide(), fadeInSpec = glide(), fadeOutSpec = glide())) {
                    when (row) {
                        is Row.Label -> Txt(
                            row.text, Modifier.padding(start = 12.dp, top = if (row == rows.first()) 8.dp else 16.dp, bottom = 6.dp),
                            size = 13.sp, color = colors.muted, weight = FontWeight.Medium,
                        )
                        is Row.Project -> ProjectRow(store, nav, row, row == rows.first(), unfolded) { store.newChat(row.folder); onOpened() }
                        is Row.Chat -> ChatRow(store, nav, row) { focus.clearFocus(); store.open(row.session.sid); query = ""; onOpened() }
                        is Row.There -> ChatRow(store, nav, Row.Chat(row.session, true), onHold = {}) {
                            focus.clearFocus()
                            query = ""
                            store.open(row.session.sid, row.computer.id)
                            onOpened()
                        }
                        is Row.Go -> Option(row.name, row.detail, row.icon) { focus.clearFocus(); query = ""; row.act() }
                        is Row.Rest -> Txt(
                            when {
                                row.name == "later" -> if (later) "Hide those for later" else "${row.count} for later"
                                row.name == "older" -> if (older) "Hide older projects" else "${row.count} older projects"
                                archived -> "Hide archived"
                                else -> "${row.count} archived"
                            },
                            Modifier.fillMaxWidth()
                                .press {
                                    when (row.name) {
                                        "later" -> later = !later
                                        "older" -> older = !older
                                        else -> archived = !archived
                                    }
                                }
                                .padding(horizontal = 12.dp, vertical = 12.dp),
                            size = 13.sp, color = colors.muted, weight = FontWeight.Medium,
                        )
                    }
                }
            }
            if (rows.isEmpty()) {
                item {
                    val text = when {
                        query.isNotEmpty() -> "Nothing found"
                        !store.connected -> "Connecting to your computer…"
                        else -> "No chats yet"
                    }
                    Txt(text, Modifier.padding(12.dp), color = colors.muted)
                    if (query.isEmpty() && !store.connected) Row(
                        Modifier.padding(horizontal = 12.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
                    ) {
                        Working()
                        Pill("Try again", height = 36.dp) { store.wake() }
                    }
                }
            }
        }
        Row(Modifier.padding(horizontal = 10.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            RoundButton("settings", "Settings", size = 44.dp) { nav.place = Place.Settings }
            RoundButton("clock", "Schedules", size = 44.dp) { nav.place = Place.Schedules }
            RoundButton("board", "All agents", size = 44.dp) { nav.place = Place.Agents }
            Gap()
            val computer = store.computers.firstOrNull { it.id == store.current }?.name
            if (computer != null) {
                Row(
                    Modifier.tap(label = "$computer, all computers") { nav.sheet = Sheet.Computers }.padding(8.dp),
                    Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
                ) {
                    Dot(if (store.connected) colors.added else colors.working)
                    Txt(computer, Modifier.widthIn(max = 150.dp), size = 13.sp, color = colors.muted, lines = 1)
                }
            }
        }
    }
}

/** What comes in above the first row is seen, unless someone scrolled away from there. A list would stay with the row it showed. */
@Composable
private fun LazyListState.staysAtTop(first: String?) {
    var isTop by remember { mutableStateOf(true) }
    LaunchedEffect(this) {
        snapshotFlow { isScrollInProgress to (firstVisibleItemIndex == 0 && firstVisibleItemScrollOffset == 0) }
            .collect { (byHand, atTop) -> if (byHand || atTop) isTop = atTop }
    }
    LaunchedEffect(first) { if (isTop) scrollToItem(0) }
}

private fun rows(
    store: Store, query: String, filter: Mark?, older: Boolean, archived: Boolean, later: Boolean, unfolded: Map<String, Boolean>,
): List<Row> {
    val all = store.sessions.filter { it.by == null && (!it.isDraft || it.sid == store.open) }
    if (query.isNotEmpty()) {
        val words = query.lowercase().split(' ').filter { it.isNotEmpty() }
        fun rank(session: Session): Int? {
            val title = session.title.lowercase()
            val folder = projectName(session.folder).lowercase()
            fun begins(text: String, word: String) = Regex("(^|[^\\p{L}\\p{N}])" + Regex.escape(word)).containsMatchIn(text)
            return when {
                title.startsWith(query.lowercase()) -> 0
                words.all { begins(title, it) } -> 1
                words.all { begins(title, it) || begins(folder, it) } -> 2
                words.all { it in title || it in folder } -> 3
                else -> null
            }
        }
        val named = all.mapNotNull { session -> rank(session)?.let { it to session } }.sortedBy { it.first }.map { it.second }
        val (asked, found) = store.found
        val ids = named.map { it.sid }.toSet()
        val heard = if (asked != query) emptyList() else found.filter { it.sid !in ids }.mapNotNull { hit ->
            all.firstOrNull { it.sid == hit.sid }?.let { Row.Chat(it, true, hit.snippet) }
        }
        return named.take(60).map { Row.Chat(it, true) } +
            if (heard.isEmpty()) emptyList() else listOf(Row.Label("In messages")) + heard
    }
    // What the other computers have to say, by computer.
    fun there(keep: (Session) -> Boolean) = store.others.flatMap { computer ->
        val some = computer.sessions.filter(keep)
        if (some.isEmpty()) emptyList() else listOf(Row.Label("On ${computer.name}")) + some.map { Row.There(computer, it) }
    }
    if (filter != null) return all.filter { store.markOf(it) == filter }.map { Row.Chat(it, true) } + there { (filter == Mark.Blocked) == it.blocked }
    fun matters(session: Session) = session.sid == store.open || store.markOf(session) != null
    val (put, stays) = all.partition { it.later != null && it.sid != store.open && !it.blocked }
    val (away, here) = stays.partition { it.archived && !matters(it) }
    val (pinned, others) = here.partition { it.pinned }
    val rows = mutableListOf<Row>()
    if (pinned.isNotEmpty()) {
        rows += Row.Label("Pinned")
        rows += pinned.map { Row.Chat(it, true) }
    }
    rows += there { true }
    val now = System.currentTimeMillis()
    fun recent(session: Session) = now - session.mtime < RECENT
    var hidden = 0
    val late = mutableListOf<Row>()
    for ((folder, chats) in others.groupBy { if (projectName(it.folder) == "Scratch") "" else it.folder }) {
        val lately = chats.any { recent(it) || matters(it) }
        if (!lately) {
            hidden++
            if (!older) continue
        }
        val into = if (lately) rows else late
        val folded = store.prefs.folded[folder] == true
        val brief = chats.filterIndexed { ix, chat -> matters(chat) || (ix < PER_PROJECT && (recent(chat) || !lately)) }
        val whole = unfolded[folder] == true
        val more = if (brief.size < chats.size && !folded) (if (whole) 0 else chats.size - brief.size) else null
        into += Row.Project(folder, folded, more, if (folded) chats.mapNotNull { store.markOf(it) }.minOrNull() else null)
        if (!folded) into += (if (whole) chats else brief).map { Row.Chat(it, false) }
    }
    if (hidden > 0) rows += Row.Rest("older", hidden)
    rows += late
    if (put.isNotEmpty()) {
        rows += Row.Rest("later", put.size)
        if (later) rows += put.map { Row.Chat(it, true) }
    }
    if (away.isNotEmpty()) {
        rows += Row.Rest("archived", away.size)
        if (archived) rows += away.map { Row.Chat(it, true) }
    }
    return rows
}

/** What a search leads to beside chats: what is open in the project, its files, and what one can do. */
private fun goes(store: Store, nav: Navigator, query: String, onOpened: () -> Unit): List<Row> {
    if (query.isEmpty()) return emptyList()
    val words = query.lowercase().split(' ').filter { it.isNotEmpty() }
    fun fits(text: String) = words.all { word -> text.lowercase().split(' ', '/', ':', '.', '-').any { it.startsWith(word) } }
    fun here(act: () -> Unit) = { onOpened(); act() }
    val open = store.openNow.all.filter { it.kind != "sid" && it.kind != "chat" && fits(it.title) }.distinctBy { it.id }
        .map { Row.Go("open ${it.id}", it.title, "Open in ${projectName(store.meta.folder)}", it.icon, here { nav.go(store, it.id) }) }
    val acts = listOfNotNull(
        Row.Go("new chat", "New chat", "", "compose", here { store.newChat() }),
        Row.Go("new terminal", "New terminal", "", "terminal", here { store.command("terminal_new"); nav.show(Tool.Terminal) }),
        Row.Go("changes", "Changes", "What is not committed, and pull requests", "changes", here { nav.show(Tool.Changes) }),
        Row.Go("files", "Files", "", "folder", here { nav.show(Tool.Files) }),
        Row.Go("browser", "Browser", "", "globe", here { nav.show(Tool.Browser) }),
        Row.Go("plugins", "Open a block", "", "puzzle", here { store.chooseView(null); nav.show(Tool.Plugins) }),
        Row.Go("models", "Model, thinking and access", "Of this chat", "sliders", here { nav.sheet = Sheet.Models }),
        Row.Go("usage", "Usage and context", "What is left of your plans", "pie", here { nav.sheet = Sheet.Usage }).takeIf { store.meta.usage != null },
        Row.Go("prompts", "Saved prompts", "", "star", here { nav.sheet = Sheet.Prompts() }),
        Row.Go("issues", "Issues from GitHub", "", "target", here { nav.sheet = Sheet.Issues }),
        Row.Go("folder", "Work in another folder", "", "folder", here { nav.sheet = Sheet.Folders }),
        Row.Go("agents", "All agents", "Who needs you, works or is done", "board") { nav.place = Place.Agents },
        Row.Go("account", "Account of the agent", "Another sign-in, such as one for work", "user", here { nav.sheet = Sheet.Accounts }).takeIf { store.meta.agent in ACCOUNTED },
        Row.Go("schedules", "Schedules", "", "clock") { nav.place = Place.Schedules },
        Row.Go("settings", "Settings", "", "settings") { nav.place = Place.Settings },
        Row.Go("computers", "Computers", "Go to another one, or connect one", "laptop") { nav.sheet = Sheet.Computers },
        Row.Go("agent", "Add an agent", "", "plus") { nav.sheet = Sheet.NewAgent },
        Row.Go("keys", "Keys above the keyboard", "In terminals", "keyboard") { nav.sheet = Sheet.Keys },
        Row.Go("text", "Text and cursor of terminals", "", "terminal") { nav.sheet = Sheet.TerminalText },
        Row.Go("theme", "Theme of terminals", "", "eye") { nav.sheet = Sheet.Looks(store.lookLight == null || store.lookDark != null) },
        Row.Go("dictation", "Dictation", "What writes down what you say", "mic") { nav.sheet = Sheet.Dictation },
    ).filter { fits("${it.name} ${it.detail}") }
    val files = if (store.files.first != query) emptyList() else store.files.second.take(6).map { path ->
        Row.Go("file $path", path.substringAfterLast('/'), path.substringBeforeLast('/', ""), "file", here {
            if (!store.look(path) && !store.openByPlugin(path)) { store.readFile(path); nav.show(Tool.Files) }
        })
    }
    fun part(name: String, all: List<Row>) = if (all.isEmpty()) emptyList() else listOf(Row.Label(name)) + all
    return part("Open", open) + part("Go to", acts) + part("Files", files)
}

@Composable
fun Search(
    query: String, modifier: Modifier = Modifier, hint: String = "Search chats", focus: FocusRequester? = null, onChange: (String) -> Unit,
) {
    var typing by remember { mutableStateOf(false) }
    Row(
    modifier.fillMaxWidth().height(40.dp).onFocusChanged { typing = it.hasFocus }.lit(if (typing) Lit.Typing else Lit.Well, CircleShape)
        .padding(start = 14.dp, end = 2.dp),
    Arrangement.spacedBy(9.dp), Alignment.CenterVertically,
) {
    Icon("search", size = 16.dp, color = colors.faint)
    Box(Modifier.weight(1f)) {
        if (query.isEmpty()) Txt(hint, color = colors.faint, size = 15.sp)
        BasicTextField(
            query, onChange,
            Modifier.fillMaxWidth().then(if (focus != null) Modifier.focusRequester(focus) else Modifier)
                .semantics { contentDescription = hint },
            singleLine = true,
            textStyle = TextStyle(color = colors.text, fontSize = 15.sp), cursorBrush = SolidColor(colors.accent),
            // A search box neither corrects nor capitalises, and its key says so.
            keyboardOptions = KeyboardOptions(
                autoCorrectEnabled = false, capitalization = KeyboardCapitalization.None, imeAction = ImeAction.Search,
            ),
        )
    }
    if (query.isNotEmpty()) RoundButton("close", "Clear", size = 36.dp, glyph = 16.dp) { onChange("") }
    }
}

@Composable
private fun Count(text: String, mark: Mark, on: Boolean, onTap: () -> Unit) = Row(
    Modifier.tap(onTap = onTap).heightIn(min = 48.dp).padding(vertical = 8.dp).heightIn(min = 32.dp).lit(if (on) Lit.Row else Lit.Quiet, CircleShape)
        .padding(horizontal = 12.dp),
    Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
) {
    MarkView(mark)
    Txt(text, size = 13.sp, color = if (on) colors.text else colors.soft)
}

@Composable
private fun ProjectRow(
    store: Store, nav: Navigator, row: Row.Project, isFirst: Boolean, unfolded: MutableMap<String, Boolean>, onNew: () -> Unit,
) = Row(
    Modifier.padding(top = if (isFirst) 0.dp else 10.dp).fillMaxWidth()
        .press(onHold = { nav.sheet = Sheet.Project(row.folder) }) { store.prefs.fold(row.folder) }
        .padding(start = 12.dp),
    Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
) {
    ProjectTile(row.folder, store.prefs, more = row.folder in store.withTerminal)
    Row(Modifier.weight(1f), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
        val name = Modifier.weight(1f, fill = false)
        Txt(projectName(row.folder), name, size = 14.sp, color = colors.soft, weight = FontWeight.Medium, lines = 1)
        if (row.folded) Icon("right", size = 13.dp, color = colors.faint)
    }
    row.mark?.let { MarkView(it) }
    if (row.more != null) {
        Txt(
            if (row.more == 0) "Less" else "${row.more} more",
            Modifier.tap { if (row.more == 0) unfolded.remove(row.folder) else unfolded[row.folder] = true }.padding(6.dp),
            size = 13.sp, color = colors.faint,
        )
    }
    RoundButton("plus", "New chat in ${projectName(row.folder)}", size = 40.dp, glyph = 17.dp, color = colors.muted, onTap = onNew)
}

@Composable
private fun ChatRow(store: Store, nav: Navigator, row: Row.Chat, onHold: () -> Unit = { nav.sheet = Sheet.Chat(row.session) }, onTap: () -> Unit) {
    val session = row.session
    val mark = store.markOf(session)
    val isOpen = store.open == session.sid
    val shape = RoundedCornerShape(12.dp)
    Row(
        Modifier.fillMaxWidth()
            .then(if (isOpen) Modifier.lit(Lit.Row, shape) else Modifier)
            .press(shape, onHold = onHold, onTap = onTap)
            .heightIn(min = 42.dp)
            .padding(horizontal = 14.dp, vertical = 8.dp),
        Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
    ) {
        if (row.away) ProjectTile(session.folder, store.prefs)
        Column(Modifier.weight(1f)) {
            Txt(session.title, weight = if (isOpen) FontWeight.Medium else FontWeight.Normal, color = if (isOpen || mark != null) colors.text else colors.soft, lines = 1)
            val detail = row.snippet ?: doing(session).takeIf { mark == Mark.Blocked || mark == Mark.Working }
            if (detail != null) {
                Txt(detail, size = 12.5.sp, color = if (mark == Mark.Blocked) colors.soft else colors.faint, lines = 1)
            }
        }
        if (session.helpers > 0) {
            Row(horizontalArrangement = Arrangement.spacedBy(3.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon("parallel", size = 14.dp, color = colors.muted)
                Txt("${session.helpers}", size = 12.5.sp, color = colors.muted)
            }
        }
        if (session.muted) Icon("mute", size = 14.dp, color = colors.faint)
        if (session.worktree != null) Icon("branch", size = 14.dp, color = colors.faint)
        if (session.agent != "pi") Icon("agent-${session.agent}", size = 14.dp, color = colors.faint)
        if (mark != null) MarkView(mark) else Txt(session.later?.let(::comesBack) ?: ago(session.mtime), size = 12.5.sp, color = colors.faint)
    }
}

@Composable
fun MarkView(mark: Mark) = when (mark) {
    Mark.Blocked -> Dot(colors.working, label = "Needs you")
    Mark.Working -> Working(dot = 4.dp)
    Mark.Unseen -> Dot(colors.accent, label = "New")
}

/** The computers of this phone: which one is looked at, and what the others have to say. */
@Composable
fun ComputersSheet(store: Store, nav: Navigator, close: () -> Unit) = Column(Modifier.padding(horizontal = 8.dp)) {
    SheetTitle("Computers")
    store.computers.forEach { computer ->
        val other = store.others.firstOrNull { it.id == computer.id }
        val isHere = computer.id == store.current
        val waits = other?.sessions.orEmpty().count { it.blocked }
        val works = other?.sessions.orEmpty().count { it.busy && !it.blocked }
        val news = other?.sessions.orEmpty().count { it.unread && !it.blocked && !it.busy }
        val says = listOfNotNull(
            if (isHere) (if (store.connected) "Connected" else "Connecting…") else if (other?.connected != true) "Cannot be reached right now" else null,
            if (waits > 0) "$waits need${if (waits == 1) "s" else ""} you" else null, if (works > 0) "$works working" else null,
            if (news > 0) "$news new" else null,
        ).joinToString(" · ").ifEmpty { "Nothing to do there" }
        Option(computer.name, says, "laptop", isHere) {
            if (!isHere) store.select(computer.id)
            close()
        }
    }
    Option("Connect another computer", icon = "plus") { close(); nav.place = Place.Pair }
    Option("Settings", icon = "settings") { close(); nav.place = Place.Settings }
}

/** Commands tend to start by going somewhere, which says nothing about what they do. */
fun doing(session: Session): String {
    var rest = session.activity.trim()
    while (rest.startsWith("cd ") || rest.startsWith("export ")) {
        val cut = Regex("&&|;|\n").find(rest) ?: return "Running a command"
        rest = rest.substring(cut.range.last + 1).trim()
    }
    return rest.ifEmpty { "Working" }
}
