package app.tive

import android.content.ClipData
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

/** What an agent may do: id, name, and what it means. */
val ACCESS = listOf(
    Triple("ask", "Ask first", "Before every edit and command"),
    Triple("edits", "Allow edits", "Asks before running commands"),
    Triple("full", "Full access", "Never asks"),
)

/** `/Users/me/dev/x` is `~/dev/x`. */
private fun shortPath(path: String) = path.replace(Regex("^/(Users|home)/[^/]+"), "~")

@Composable
fun Sheets(store: Store, nav: Navigator, pickers: Pickers, sheet: Sheet) {
    val close = { nav.sheet = null }
    when (sheet) {
        Sheet.Models -> Models(store, nav, close)
        is Sheet.Sending -> Column(Modifier.padding(8.dp)) {
            SheetTitle(if (store.meta.busy) "While it works" else "Send it")
            if (store.meta.busy) {
                Option("Steer it now", "It reads this after the step it is on", "arrow-up", store.steers) { close(); sheet.pick("now") }
                Option("When it is done", "This waits until then", "clock", !store.steers) { close(); sheet.pick("later") }
            } else Option("To this agent", icon = "send") { close(); sheet.pick("now") }
            Option("Give it to another agent", "Both work at once", "parallel") { close(); sheet.pick("beside") }
            if (draft.files.isEmpty()) Option("Give it to several agents", "Each in a copy; you keep the best", "board") { sheet.pick("compare") }
        }
        Sheet.Keys -> KeysSheet(store)
        Sheet.NewAgent -> NewAgentSheet(store)
        is Sheet.Share -> ShareSheet(store, sheet.intent, close)
        Sheet.Computers -> ComputersSheet(store, nav, close)
        Sheet.TerminalText -> TerminalTextSheet(store)
        Sheet.Open -> OpenSheet(store, nav, close)
        is Sheet.Arrange -> ArrangeSheet(store, nav, sheet.block, close)
        is Sheet.Tab -> TabSheet(store, sheet.at, close)
        Sheet.Issues -> IssuesSheet(store, close)
        Sheet.Compare -> CompareSheet(store, close)
        is Sheet.Server -> ServerSheet(store, sheet.name, close)
        Sheet.Skills -> SkillsSheet(store)
        Sheet.Accounts -> AccountsSheet(store, nav, close)
        is Sheet.Looks -> LooksSheet(store, sheet.dark, close)
        is Sheet.Prompts -> PromptsSheet(store, sheet.fresh, close)
        Sheet.Add -> Add(store, nav, pickers, close)
        Sheet.Folders -> Folders(store, close)
        Sheet.Usage -> UsageSheet(store, close)
        Sheet.Dictation -> DictationSheet(store)
        is Sheet.Chat -> ChatMenu(store, sheet.session, { nav.finding = true }, close)
        is Sheet.Said -> SaidMenu(store, sheet.message, nav, close)
        is Sheet.Project -> ProjectMenu(store, sheet.folder, close)
        is Sheet.Queued -> QueuedMenu(store, sheet.message, close)
        is Sheet.Live -> LiveSheet(store, sheet.page, close)
        is Sheet.Menu -> MenuSheet(sheet, close)
    }
}

/** A message that waits until the agent is done. */
@Composable
private fun QueuedMenu(store: Store, queued: Queued, close: () -> Unit) = Column(Modifier.padding(8.dp)) {
    val id = "message" to JsonPrimitive(queued.id)
    SheetTitle(queued.text.ifEmpty { "Files" }.lineSequence().first())
    if (store.meta.busy) Option("Steer with it now", "The agent reads it after the step it is on", "arrow-up") { store.command("send_queued", id); close() }
    else Option("Send it", icon = "arrow-up") { store.command("send_queued", id); close() }
    Option("Give it to another agent", "Both work at once, in the same files", "parallel") { store.command("start_beside", id); close() }
    Option("Another agent, in a copy", "So that they do not change the same files", "branch") {
        store.command("start_beside", id, "copy" to JsonPrimitive(true))
        close()
    }
    Option("Edit", icon = "edit") {
        store.command("unqueue", id)
        draft.put((queued.text + "\n" + draft.text).trim())
        close()
    }
    Option("Remove", icon = "trash") { store.command("unqueue", id); close() }
}

@Composable
fun SheetTitle(text: String) {
    val edge = Modifier.padding(start = 14.dp, end = 14.dp, top = 2.dp, bottom = 10.dp).semantics { heading() }
    Txt(text, edge, size = 20.sp, weight = FontWeight.SemiBold, lines = 1)
}

@Composable
fun Option(
    name: String, detail: String = "", icon: String? = null, chosen: Boolean = false, tint: Color? = null, onTap: () -> Unit,
) = Row(
    Modifier.fillMaxWidth()
        .press(RoundedCornerShape(16.dp), onTap = onTap).semantics { selected = chosen }.heightIn(min = 50.dp)
        .padding(horizontal = 14.dp, vertical = 9.dp),
    Arrangement.spacedBy(14.dp), Alignment.CenterVertically,
) {
    if (icon != null) Icon(icon, size = 20.dp, color = tint ?: colors.soft)
    Column(Modifier.weight(1f)) {
        Txt(name, size = 16.sp, weight = if (chosen) FontWeight.Medium else FontWeight.Normal, lines = 1, color = tint ?: colors.text)
        if (detail.isNotEmpty()) Txt(detail, size = 13.5.sp, color = colors.muted, lines = 1)
    }
    if (chosen) Icon("check", size = 20.dp, color = colors.accent)
}

/** How the agent of this chat works: how long it thinks, and what it may do without asking. */
@Composable
private fun Ways(store: Store) = Column(Modifier.fillMaxWidth().padding(top = 8.dp, bottom = 10.dp), Arrangement.spacedBy(12.dp)) {
    val meta = store.meta
    val offered = store.agents.firstOrNull { it.id == meta.agent }?.thinkingLevels.orEmpty()
    val usual = if (meta.agent == "pi") listOf("off", "low", "medium", "high") else emptyList()
    val levels = listOf("off", "minimal", "low", "medium", "high", "xhigh", "max")
        .filter { meta.thinkingLevels?.contains(it) ?: (it in usual || it in offered || it == meta.thinkingLevel) }
    if (levels.isNotEmpty()) Way("Thinking", levels.map { level -> level.replaceFirstChar { it.uppercase() } }, levels.indexOf(meta.thinkingLevel)) {
        store.feel(Feel.Step)
        if (meta.agent != "pi") store.prefs.remember(meta.agent) { kept -> kept.copy(thinking = levels[it]) }
        store.command("set_thinking", "level" to JsonPrimitive(levels[it]))
    }
    val access = ACCESS.indexOfFirst { it.first == meta.access }
    if (access >= 0) Way("Access", ACCESS.map { it.second }, access, ACCESS[access].third) {
        store.feel(Feel.Step)
        store.prefs.remember(meta.agent) { kept -> kept.copy(access = ACCESS[it].first) }
        store.command("set_access", "access" to JsonPrimitive(ACCESS[it].first))
    }
}

@Composable
private fun Way(title: String, names: List<String>, chosen: Int, detail: String = "", onChoose: (Int) -> Unit) = Column(verticalArrangement = Arrangement.spacedBy(7.dp)) {
    Row(Modifier.padding(horizontal = 14.dp), Arrangement.spacedBy(8.dp)) {
        Txt(title, size = 13.5.sp, color = colors.soft, weight = FontWeight.Medium)
        if (detail.isNotEmpty()) Txt(detail, size = 13.5.sp, color = colors.faint, lines = 1)
    }
    Box(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 8.dp)) { Choices(names, chosen, onChoose) }
}

/** Agents along the top, the models of the one chosen below, and at the foot how it works. */
@Composable
private fun Models(store: Store, nav: Navigator, close: () -> Unit) {
    var agent by remember { mutableStateOf(store.meta.agent) }
    var query by remember { mutableStateOf("") }
    Column(Modifier.fillMaxHeight(0.86f).padding(horizontal = 8.dp)) {
        MarkTabs(
            store.agents, store.agents.firstOrNull { it.id == agent }, { "agent-${it.id}" }, { it.name },
            Modifier.horizontalScroll(rememberScrollState()).padding(bottom = 6.dp), { it.problem != null }, { it.id },
        ) { agent = it.id; query = "" }
        // The models of the next agent come in from its side.
        Swap(agent, Modifier.weight(1f), at = { id -> store.agents.indexOfFirst { it.id == id } }) { shown -> Offered(store, shown, query, { query = it }, close) }
        // Of this chat, so not beside the models of another agent.
        if (agent == store.meta.agent) {
            Rule()
            Ways(store)
            AccountLine(store, nav)
        }
    }
}

@Composable
private fun Offered(store: Store, agent: String, query: String, onQuery: (String) -> Unit, close: () -> Unit) {
    val offered = store.agents.firstOrNull { it.id == agent }
    Column(Modifier.fillMaxSize()) {
        val problem = offered?.problem
        if (problem != null) {
            Column(Modifier.padding(14.dp), Arrangement.spacedBy(14.dp)) {
                Txt(problem.replace("in a terminal", "on your computer"), color = colors.muted)
                Pill("Check again") {
                    store.request("models", "refresh" to JsonPrimitive(true))
                    store.toast = "Asking your agents again…"
                }
            }
            return@Column
        }
        Search(query, hint = "Search models", onChange = onQuery)
        if (agent != store.meta.agent && store.messages.isNotEmpty()) {
            val edge = Modifier.padding(start = 14.dp, end = 14.dp, top = 10.dp)
            Txt("Starts a new chat that is told what was said in this one", edge, size = 13.sp, color = colors.muted)
        }
        val now = store.meta.model
        fun chosen(model: Model) = model.modelId == now?.modelId && model.provider == now.provider
        val words = query.lowercase().split(' ').filter { it.isNotEmpty() }
        val models = offered?.models.orEmpty()
            .filter { model -> words.all { it in model.label.lowercase() || it in model.provider.lowercase() } }
            .sortedByDescending { chosen(it) }
        val list = rememberLazyListState()
        LazyColumn(Modifier.padding(top = 6.dp).dismissKeyboardOnScroll(list), list) {
            items(models, { "${it.provider}/${it.modelId}" }) { model ->
                val detail = if (model.provider == model.agent) "" else model.provider
                Option(model.label.substringAfterLast(": "), detail, chosen = chosen(model)) { store.choose(model); close() }
            }
        }
    }
}

@Composable
private fun Add(store: Store, nav: Navigator, pickers: Pickers, close: () -> Unit) {
    var query by remember { mutableStateOf("") }
    val commands = store.agents.firstOrNull { it.id == store.meta.agent }?.commands.orEmpty()
    Column(Modifier.padding(horizontal = 8.dp)) {
        Row(Modifier.padding(6.dp).fillMaxWidth(), Arrangement.spacedBy(10.dp)) {
            val ways = listOf(
                Triple("Photos", "image", pickers.photos),
                Triple("Camera", "camera", pickers.camera),
                Triple("Files", "file", pickers.files),
            )
            ways.forEach { (name, icon, pick) ->
                Column(
                    Modifier.weight(1f).tap { close(); pick() }.lit(Lit.Quiet, RoundedCornerShape(18.dp))
                        .padding(vertical = 17.dp),
                    Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally,
                ) {
                    Icon(icon, size = 23.dp, color = colors.text)
                    Txt(name, size = 13.5.sp, color = colors.soft)
                }
            }
        }
        Recents(store, close)
        Option("Mention a file", "Type @ and part of its name", "at") {
            val typed = draft.text.trimEnd()
            draft.put(if (typed.isEmpty()) "@" else "$typed @")
            close()
        }
        Option("Talk", "Speak, and hear the answers, without hands", "volume") { store.voice.wantsTalk = true; close() }
        Option("Saved prompts", if (store.prompts.isEmpty()) "To say again what you often say" else "", "star") { nav.sheet = Sheet.Prompts() }
        Option("Work on an issue", "From the project on GitHub", "target") { nav.sheet = Sheet.Issues }
        Option("Work in another folder", icon = "folder") { nav.sheet = Sheet.Folders }
        if (commands.isEmpty()) return@Column
        Search(query, Modifier.padding(6.dp), "Search skills and commands") { query = it }
        fun isSkill(command: Command) = command.name.startsWith("skill:") || command.source == "skill"
        val wanted = query.lowercase()
        val found = commands.filter { wanted in it.name.lowercase() || wanted in it.description.lowercase() }
            .sortedBy { !isSkill(it) }
        val list = rememberLazyListState()
        LazyColumn(Modifier.heightIn(max = 340.dp).dismissKeyboardOnScroll(list), list) {
            items(found, { it.name }) { command ->
                val icon = if (isSkill(command)) "spark" else "terminal"
                Option(command.name.removePrefix("skill:"), command.description.lineSequence().first(), icon) {
                    draft.put("/${command.name} ${draft.text}".trimEnd() + " ")
                    close()
                }
            }
        }
    }
}

/** The folder to ask for if a chat is to have no project. */
const val NO_PROJECT = "scratch:"

/** Where a chat works: on which computer, and in which folder there. */
@Composable
private fun Folders(store: Store, close: () -> Unit) {
    var query by remember { mutableStateOf("") }
    var browses by remember(store.current) { mutableStateOf(false) }
    // A chat stays where it started; another folder means another chat.
    fun choose(folder: String) {
        val fresh = store.messages.isEmpty() && store.open != null
        // Out of no project into one. The agent is told what was said.
        val free = "/scratch/20" in store.meta.cwd.orEmpty() && folder != NO_PROJECT
        if (fresh) store.command("set_cwd", "cwd" to JsonPrimitive(folder))
        else if (free) store.command("move_chat", "cwd" to JsonPrimitive(folder))
        else store.newChat(folder)
        close()
    }
    Column(Modifier.fillMaxHeight(0.8f).padding(horizontal = 8.dp)) {
        SheetTitle("Work in")
        if (store.computers.size > 1) {
            Box(Modifier.horizontalScroll(rememberScrollState()).padding(start = 8.dp, end = 8.dp, bottom = 8.dp)) {
                Choices(store.computers.map { it.name }, store.computers.indexOfFirst { it.id == store.current }) { store.newChatOn(store.computers[it].id) }
            }
        }
        Swap(browses, Modifier.weight(1f), at = { if (it) 1 else 0 }) { shown ->
            if (shown) Browse(store, { browses = false }, ::choose) else Known(store, query, { query = it }, { browses = true }, ::choose)
        }
    }
}

/** The folders that have chats already. */
@Composable
private fun Known(store: Store, query: String, onQuery: (String) -> Unit, onBrowse: () -> Unit, choose: (String) -> Unit) = Column {
    val all = (listOf(store.defaultCwd) + store.sessions.map { it.folder }).distinct()
    val folders = all.filter { it.isNotEmpty() && "/." !in it && query.lowercase() in it.lowercase() }
    Search(query, Modifier.padding(6.dp), "Search folders, or type a path", onChange = onQuery)
    val typed = query.trim().takeIf { it.startsWith("/") }
    val list = rememberLazyListState()
    LazyColumn(Modifier.dismissKeyboardOnScroll(list), list) {
        if (query.isBlank()) {
            item { Option("Browse or create a folder", "Anywhere on this computer", "folder", onTap = onBrowse) }
            item { Option("No project", "An empty folder of its own", "spark") { choose(NO_PROJECT) } }
        }
        if (typed != null) item { Option(projectName(typed), typed, "folder") { choose(typed) } }
        items(folders, { it }) { folder ->
            Row(
                Modifier.fillMaxWidth().press { choose(folder) }.padding(horizontal = 14.dp, vertical = 9.dp),
                Arrangement.spacedBy(13.dp), Alignment.CenterVertically,
            ) {
                ProjectTile(folder, store.prefs, 30.dp)
                Column(Modifier.weight(1f)) {
                    Txt(projectName(folder), size = 16.sp, lines = 1)
                    Txt(shortPath(folder), size = 13.sp, color = colors.muted, lines = 1)
                }
                if (folder == store.meta.folder) Icon("check", size = 20.dp, color = colors.accent)
            }
        }
    }
}

/** Any folder of the computer, and new ones. */
@Composable
private fun Browse(store: Store, onBack: () -> Unit, choose: (String) -> Unit) = Column {
    var naming by remember { mutableStateOf<String?>(null) }
    val listing = store.listing
    val path = listing?.path
    LaunchedEffect(store.connected) {
        if (!store.connected || store.listing != null) return@LaunchedEffect
        // Beside the project of now, where the next one tends to be.
        val project = store.meta.folder.takeIf { it.startsWith("/") && "/scratch/20" !in it && it != store.defaultCwd }
        store.lookInto(project?.trimEnd('/')?.substringBeforeLast('/')?.ifEmpty { "/" } ?: store.defaultCwd)
    }
    LaunchedEffect(path) { naming = null }
    BackHandler { if (naming != null) naming = null else if (listing?.up != null) store.lookInto(listing.up) else onBack() }
    Row(Modifier.padding(horizontal = 4.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
        RoundButton("back", "Folders with chats") { onBack() }
        Txt(path?.let(::shortPath).orEmpty(), Modifier.weight(1f), size = 14.sp, color = colors.muted, lines = 1)
        if (path != null) RoundButton("folder-plus", "New folder") { store.listingProblem = null; naming = if (naming == null) "" else null }
    }
    val name = naming
    if (name != null && path != null) {
        val focus = remember { FocusRequester() }
        LaunchedEffect(Unit) { focus.requestFocus() }
        val make = { if (name.isNotBlank()) store.makeFolder(path, name.trim()) }
        Row(Modifier.padding(horizontal = 8.dp, vertical = 6.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Field(name, "Name of the new folder", Modifier.weight(1f).focusRequester(focus), onDone = make) { naming = it }
            Pill("Create", primary = true, enabled = name.isNotBlank(), onTap = make)
        }
    }
    store.listingProblem?.let { Txt(it, Modifier.padding(horizontal = 14.dp, vertical = 8.dp), size = 14.sp, color = colors.working) }
    if (listing == null || path == null) {
        Box(Modifier.fillMaxWidth().weight(1f), Alignment.Center) {
            val computer = store.computers.firstOrNull { it.id == store.current }?.name ?: "your computer"
            if (!store.connected) Txt("Connecting to $computer…", color = colors.muted) else if (store.listingProblem == null) Working()
        }
        return@Column
    }
    val list = remember(path) { androidx.compose.foundation.lazy.LazyListState() }
    LazyColumn(Modifier.weight(1f).dismissKeyboardOnScroll(list), list) {
        listing.up?.let { up -> item { Option("Up", shortPath(up), "up") { store.lookInto(up) } } }
        items(listing.folders, { it.path }) { folder -> Option(folder.name, icon = "folder") { store.lookInto(folder.path) } }
        if (listing.folders.isEmpty()) item { Txt("No folders in here", Modifier.padding(14.dp), size = 14.sp, color = colors.faint) }
    }
    Pill("Work in ${projectName(path).ifEmpty { path }}", Modifier.fillMaxWidth().padding(8.dp), primary = true) { choose(path) }
}

private fun thousands(count: Long?) = when {
    count == null -> "?"
    count < 1000 -> "$count"
    count < 1_000_000 -> "${(count + 500) / 1000}k"
    else -> "%.1fM".format(count / 1e6).replace(".0M", "M")
}

@Composable
private fun UsageSheet(store: Store, close: () -> Unit) {
    val usage = store.meta.usage ?: return
    val share = usage.share ?: 0f
    Column(Modifier.padding(start = 22.dp, end = 22.dp, bottom = 16.dp), Arrangement.spacedBy(14.dp)) {
        Txt("Context", size = 18.sp, weight = FontWeight.SemiBold)
        val color = if (share > 0.8f) colors.working else colors.accent
        Box(Modifier.fillMaxWidth().height(7.dp).clip(CircleShape).background(colors.active)) {
            Box(Modifier.fillMaxWidth(share.coerceAtLeast(0.015f)).fillMaxHeight().clip(CircleShape).background(color))
        }
        val cost = usage.cost?.takeIf { it > 0 }?.let { if (it < 0.01) "under $0.01" else "$%.2f".format(it) }
        val lines = listOf(
            "Used" to "${thousands(usage.used)} of ${thousands(usage.size)}",
            "Left" to "${((1 - share) * 100).toInt()}%",
            "Cost" to cost,
        )
        lines.forEach { (name, value) -> if (value != null) Row { Txt(name, color = colors.muted); Gap(); Txt(value) } }
        Txt("Your plan", Modifier.padding(top = 6.dp), size = 18.sp, weight = FontWeight.SemiBold)
        store.meta.limits.forEach { limit ->
            Column(verticalArrangement = Arrangement.spacedBy(7.dp)) {
                Row { Txt(limit.name, color = colors.muted); Gap(); Txt("${(limit.used * 100).toInt()}% used") }
                Box(Modifier.fillMaxWidth().height(7.dp).clip(CircleShape).background(colors.active)) {
                    val full = if (limit.used > 0.8f) colors.working else colors.accent
                    Box(Modifier.fillMaxWidth(limit.used.coerceIn(0.015f, 1f)).fillMaxHeight().clip(CircleShape).background(full))
                }
                val pace = store.plans.firstOrNull { it.agent == store.meta.agent }?.paces?.get(limit.name)
                limit.startsOver?.let { Txt(listOfNotNull(it, pace).joinToString(", "), size = 13.sp, color = colors.faint) }
            }
        }
        if (store.meta.limits.isEmpty()) {
            val agent = store.agents.firstOrNull { it.id == store.meta.agent }?.name ?: "The agent"
            Txt("$agent does not say how much is left", color = colors.muted)
        }
        store.plans.filter { it.agent != store.meta.agent }.forEach { plan ->
            plan.left?.let { Row { Txt(plan.name, color = colors.muted); Gap(); Txt(it) } }
        }
        if (store.month > 0) Row { Txt("All chats, 30 days", color = colors.muted); Gap(); Txt("$%.2f".format(store.month)) }
        Pill("Compact", Modifier.fillMaxWidth(), enabled = !store.meta.busy) { store.command("compact"); close() }
        Txt("Sums the conversation up to make room", size = 13.sp, color = colors.faint)
    }
}

@Composable
private fun rememberCopy(): (String) -> Unit {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    return { text -> scope.launch { clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("Tive", text))) } }
}

@Composable
private fun ChatMenu(
    store: Store, session: Session, onFind: () -> Unit, close: () -> Unit,
) = Column(Modifier.padding(horizontal = 8.dp)) {
    var renaming by remember { mutableStateOf<String?>(null) }
    var choosing by remember { mutableStateOf(false) }
    val copy = rememberCopy()
    val sid = "sid" to JsonPrimitive(session.sid)
    fun mark(what: String, on: Boolean) {
        store.request("mark", sid, what to JsonPrimitive(on))
        close()
    }
    SheetTitle(session.title)
    val name = renaming
    if (name != null) {
        Column(Modifier.padding(8.dp), Arrangement.spacedBy(12.dp)) {
            Field(name, "Name") { renaming = it }
            Pill("Rename", Modifier.fillMaxWidth(), primary = true, enabled = name.isNotBlank()) {
                store.request("set_session_name", sid, "name" to JsonPrimitive(name.trim()))
                close()
            }
        }
        return@Column
    }
    if (choosing) {
        fun until(time: Long?) {
            store.request("mark", sid, "later" to JsonObject(if (time == null) emptyMap() else mapOf("until" to JsonPrimitive(time))))
            close()
        }
        if (session.busy) Option("When it is done", icon = "check") { until(null) }
        laterTimes().forEach { (name, time) -> Option(name, comesBack(Later(time)), "clock") { until(time) } }
        return@Column
    }
    val isUnread = session.unread || store.unseen[session.sid] == true
    Option(if (isUnread) "Mark as read" else "Mark as unread", icon = "mail") {
        if (isUnread) store.unseen.remove(session.sid)
        mark("unread", !isUnread)
    }
    if (session.later != null) Option("Bring back now", icon = "undo") { mark("later", false) }
    else Option("Later", "Out of the list until then", "clock") { choosing = true }
    Option(if (session.muted) "Unmute" else "Mute", if (session.muted) "" else "No notifications from it", if (session.muted) "volume" else "mute") {
        mark("muted", !session.muted)
    }
    Option(if (session.pinned) "Unpin" else "Pin", icon = "pin") { mark("pinned", !session.pinned) }
    Option("Rename", icon = "edit") { renaming = session.title }
    Option("Branch into a new chat", "This one stays as it is", "fork") { close(); store.branchChat(session.sid) }
    if (session.sid == store.open) {
        Option("Find in chat", icon = "search") { onFind(); close() }
        Option("Copy the last answer", icon = "copy") {
            copy(store.messages.lastOrNull { it.role == "assistant" && it.text.isNotBlank() }?.text.orEmpty())
            close()
        }
    }
    if (session.worktree != null) {
        Option("Remove its copy of the project", "Kept while it has anything that is nowhere else", "trash") {
            store.request("remove_worktree", sid)
            close()
        }
    }
    Option(if (session.archived) "Unarchive" else "Archive", icon = "archive") { mark("archived", !session.archived) }
}

@Composable
private fun SaidMenu(store: Store, message: Message, nav: Navigator, close: () -> Unit) = Column(Modifier.padding(horizontal = 8.dp)) {
    val copy = rememberCopy()
    if (message.text.isNotBlank()) Option("Save to use again", icon = "star") { nav.sheet = Sheet.Prompts(message.text) }
    Option("Edit and send again", "The replies after it are put aside", "edit") {
        // Whether there are files to go back with it.
        store.askBack(message.id)
        nav.editing = message
        close()
    }
    Option("Go back to here…", "The chat, the files or both", "undo") { store.askBack(message.id); close() }
    Option("Branch into a new chat", "This one stays as it is", "fork") {
        store.branch(message.id, false)
        close()
    }
    Option("Copy", icon = "copy") { copy(message.text); close() }
}

@Composable
private fun ProjectMenu(store: Store, folder: String, close: () -> Unit) = Column(Modifier.padding(horizontal = 8.dp)) {
    Row(Modifier.padding(14.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
        ProjectTile(folder, store.prefs, 46.dp)
        Column {
            Txt(projectName(folder), size = 18.sp, weight = FontWeight.SemiBold, lines = 1)
            Txt(shortPath(folder), size = 13.sp, color = colors.muted, lines = 1)
        }
    }
    Column(Modifier.padding(horizontal = 10.dp, vertical = 6.dp), Arrangement.spacedBy(10.dp)) {
        TILES.indices.chunked(6).forEach { row ->
            Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
                row.forEach { ix ->
                    val rim = if (store.prefs.colors[folder] == ix) colors.text else Color.Transparent
                    val fill = SolidColor(tileInk(ix))
                    Box(
                        Modifier.size(46.dp).tap(label = "Colour ${ix + 1}") { store.prefs.setColor(folder, ix) }
                            .border(2.dp, rim, CircleShape).padding(5.dp).clip(CircleShape).background(fill),
                    )
                }
            }
        }
    }
    Option("New chat here", icon = "compose") { close(); store.newChat(folder); store.called++ }
}
