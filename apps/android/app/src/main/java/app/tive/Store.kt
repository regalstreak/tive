package app.tive

import androidx.compose.runtime.derivedStateOf
import android.app.Application
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshots.Snapshot
import androidx.core.content.edit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.floatOrNull
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull

/** What waits to be sent with a message. */
class Outgoing(val name: String, val mime: String, val data: String, val isText: Boolean, val preview: ByteArray?)

class Offer(val text: String)

/** Text for the message of a chat, which may not be open yet: that one, or any but the one that was. */
class Handed(val text: String, private val to: String?, private val before: String?) {
    fun isFor(open: String?) = open != null && if (to != null) open == to else open != before
}

/** Everything on screen, kept by what the core tells. Only touched on the main thread. */
class Store(val context: Context) {
    var computers by mutableStateOf(emptyList<Computer>())
    var current by mutableStateOf<String?>(null)
    var connected by mutableStateOf(false)

    /** What is on screen may be old, and something newer is on its way. */
    var behind by mutableStateOf(false)

    /** Why this phone was turned away, until something else is tried. */
    var refused by mutableStateOf<String?>(null)
    /** The computers that are not looked at, and what needs the user there. */
    var others by mutableStateOf(emptyList<OtherComputer>())
    var agents by mutableStateOf(emptyList<Agent>())
    var defaultCwd by mutableStateOf("")
    var sessions by mutableStateOf(emptyList<Session>())
    var schedules by mutableStateOf(emptyList<Schedule>())

    var open by mutableStateOf<String?>(null)
    var loading by mutableStateOf(false)
    var meta by mutableStateOf(Meta())
    /** Said here, and not confirmed by the computer yet. */
    var unsent by mutableStateOf(0)
    /** A new chat was asked for, and has no id yet. */
    private var creating = false
    /** Agents that could be added; null until they were asked for. */
    var registry by mutableStateOf<List<ListedAgent>?>(null)
    var registryProblem by mutableStateOf<String?>(null)
    val messages = mutableStateListOf<Message>()
    var earlier by mutableStateOf(0)

    /** Chats that finished while nobody was looking. */
    val unseen = mutableStateMapOf<String, Boolean>()
    val pictures = mutableStateMapOf<String, String>()
    private val asked = mutableSetOf<String>()

    private var knowsComputers = false

    /** How often a notification led to a chat, which is then what should be on screen. */
    var called by mutableIntStateOf(0)

    /** The widget was tapped, which opens all agents. */
    var wantsAgents by mutableStateOf(false)
    var toast by mutableStateOf<String?>(null)

    /** Text of another app, for the message of the chat that was chosen for it. */
    var handed by mutableStateOf<Handed?>(null)

    /** What can be undone, for as long as `toast` still says it. */
    var undo by mutableStateOf<Undo?>(null)

    /** Null until the computer was asked. */
    var speech by mutableStateOf<Speech?>(null)
    val voice = Voice(context, this)
    val aloud = Aloud(context) { toast = "This phone has no voice to read with. You can choose one in its settings" }

    /** What the message box does with what is in it. */
    var sendDraft: () -> Unit = {}

    /** What a program in the terminal wants on the clipboard. */
    var offered by mutableStateOf<Offer?>(null)
    val questions = mutableStateListOf<Question>()
    var files by mutableStateOf<Pair<String, List<String>>>("" to emptyList())
    var found by mutableStateOf<Pair<String, List<Found>>>("" to emptyList())

    var standing by mutableStateOf<Standing?>(null)
    var turnOnly by mutableStateOf(false)
    val diffs = mutableStateMapOf<String, List<DiffLine>>()
    /** The pictures of people who committed something, by their address. */
    val faces = mutableStateMapOf<String, androidx.compose.ui.graphics.ImageBitmap>()
    var gitBusy by mutableStateOf(false)
    var past by mutableStateOf<Past?>(null)

    var shells by mutableStateOf(emptyList<Shell>())
    /** What the agent of the open chat started. */
    var blocks by mutableStateOf(emptyList<Started>())
    /** The last step back, in words, as long as it can be taken back. */
    var undone by mutableStateOf<String?>(null)
    var going by mutableStateOf<Going?>(null)
    /** The agents that a message of the open chat started, by its id. */
    var started by mutableStateOf(emptyMap<String, List<Started>>())
    var parent by mutableStateOf<Parent?>(null)
    var openNow by mutableStateOf(OpenNow())
    var savedTabs by mutableStateOf(emptyList<SavedTab>())
    var pages by mutableStateOf(emptyList<LivePage>())
    var sight by mutableStateOf<Sight?>(null)
    var plugins by mutableStateOf(emptyList<Plugin>())

    /** Those of ours that one can get. */
    var gallery by mutableStateOf(emptyList<Plugin>())
    private var openers = emptyMap<String, String>()
    var views by mutableStateOf(emptyList<PluginView>())

    /** What views show, and rows of their long lists by where they start. */
    val trees = mutableStateMapOf<String, Part>()
    val rows = mutableStateMapOf<String, Map<Int, List<JsonElement>>>()
    val held = HashMap<String, Held>()

    /** By folder; null is what there is to open. Until one chooses, it is the view that was opened last. */
    private val chosenView = mutableStateMapOf<String, String?>()

    /** How often something wanted to be on screen. */
    var viewsCalled by mutableIntStateOf(0)
    var shellsCalled by mutableIntStateOf(0)
    var filesCalled by mutableIntStateOf(0)
    var pagesCalled by mutableIntStateOf(0)
    var composeCalled by mutableIntStateOf(0)
    var screen by mutableStateOf<Screen?>(null)
    val chosenShell = mutableStateMapOf<String, String>()

    /** What is in the folders of the project that were looked into, by path. */
    val folders = mutableStateMapOf<String, List<Entry>>()
    val openFolders = mutableStateMapOf<String, Boolean>()

    /** The folder being looked into for a new chat. What went wrong leaves it as it was. */
    var listing by mutableStateOf<Listing?>(null)
    var listingProblem by mutableStateOf<String?>(null)
    var file by mutableStateOf<Opened?>(null)

    /** On all of the screen, over everything. */
    var viewing by mutableStateOf<Viewing?>(null)
    var servers by mutableStateOf<List<Server>?>(null)

    /** What was searched for in the open chat, and which messages say it. */
    var matches by mutableStateOf<Pair<String, List<Int>>>("" to emptyList())

    /** What is said while the agent works reaches it at once. The same on all devices. */
    /** What helps to find out what is wrong, to be copied once it is here. */
    var report by mutableStateOf<String?>(null)
    var steers by mutableStateOf(true)
    /** What all devices tell, and from when to when they tell nothing, in minutes after midnight. */
    var tellsNeeds by mutableStateOf(true)
    /** Which devices tell of it: all, computers, phones or none. */
    var doneOn by mutableStateOf("all")
    var needsOn by mutableStateOf("all")
    var tellsDone by mutableStateOf(true)
    var oneDevice by mutableStateOf(true)
    var quiet by mutableStateOf<List<Int>?>(null)
    /** The colors of terminals in the dark and in the light, if not the usual ones; and all there are, once asked for. */
    var lookDark by mutableStateOf<TerminalLook?>(null)
    var lookLight by mutableStateOf<TerminalLook?>(null)
    var looks by mutableStateOf<List<TerminalLook>?>(null)
    var prompts by mutableStateOf<List<SavedPrompt>>(emptyList())
    /** Open ones of the project; null while they are asked for. */
    var issues by mutableStateOf<List<Issue>?>(null)
    var issuesProblem by mutableStateOf<String?>(null)
    /** Null until it was asked for. */
    var kit by mutableStateOf<Kit?>(null)
    var accounts by mutableStateOf(emptyList<Account>())
    /** The agents that can have more than one. */
    var withAccounts by mutableStateOf(emptyList<String>())
    /** Who needs the user, works, is done or was put away, by id. */
    var roster by mutableStateOf(emptyList<List<String>>())
    var updates by mutableStateOf<List<Update>>(emptyList())
    var plans by mutableStateOf<List<Plan>>(emptyList())
    /** What all chats cost in the last 30 days, in dollars. */
    var month by mutableStateOf(0.0)
    /** On changed lines of the open chat, until they are sent to the agent. */
    var comments by mutableStateOf<List<LineComment>>(emptyList())

    /** A page of the computer that the browser is to open. */
    var wantsPage by mutableStateOf<String?>(null)

    val prefs = Prefs(context)
    val notices = Notices(context)
    val saves = Saves(context, this)
    val songs = Songs(context, this)
    val feeling = Feeling()

    /** When the agent was told to stop, which is no news then. */
    private var stopped = 0L

    /** The app is on screen. */
    var visible = false
        set(value) {
            field = value
            isInFront = value
        }
    var isInFront by mutableStateOf(false)
        private set
    private val main = Handler(Looper.getMainLooper())

    fun start() {
        val name = Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME) ?: Build.MODEL
        Native.start(context, context.filesDir.path, name) { updates ->
            // Parsed here, off the main thread, which only puts it in place.
            val parsed = json.parseToJsonElement(updates).jsonArray.mapNotNull { prepare(it.jsonObject) }
            main.post { Snapshot.withMutableSnapshot { parsed.forEach { it() } } }
        }
        changeBar()
    }

    private inline fun <reified T> JsonObject.read(key: String): T? =
        this[key]?.takeUnless { it is JsonNull }?.let { runCatching { json.decodeFromJsonElement<T>(it) }.getOrNull() }

    private fun JsonObject.text(key: String) = this[key]?.jsonPrimitive?.contentOrNull
    private fun JsonObject.flag(key: String) = this[key]?.jsonPrimitive?.booleanOrNull == true
    private fun JsonObject.long(key: String) = this[key]?.jsonPrimitive?.longOrNull ?: 0L
    private fun JsonObject.number(key: String) = this[key]?.jsonPrimitive?.intOrNull ?: 0

    /** Reads an update and returns what to do with it. */
    private fun prepare(update: JsonObject): (() -> Unit)? = when (update.text("t")) {
        "computers" -> {
            val list = update.read<List<Computer>>("computers").orEmpty();
            {
                if (current != null && current != update.text("current")) {
                    saves.cancelAll()
                    speech = null
                    listing = null
                    listingProblem = null
                    trees.clear()
                    rows.clear()
                    held.clear()
                    plugins = emptyList()
                    views = emptyList()
                }
                // The first list is of those from before.
                if (knowsComputers && list.size > computers.size) feel(Feel.Yes)
                knowsComputers = true
                computers = list
                current = update.text("current")
                countSoon()
            }
        }
        "others" -> {
            val list = update.read<List<OtherComputer>>("computers").orEmpty();
            {
                others = list
                countSoon()
                prefs.giveColors(list.flatMap { it.sessions }.map { it.folder })
            }
        }
        "status" -> {
            val list = update.read<List<Agent>>("agents").orEmpty();
            {
                connected = update.flag("connected")
                if (connected) refused = null
                if (list.isNotEmpty()) agents = list
                defaultCwd = update.text("defaultCwd").orEmpty()
            }
        }
        "behind" -> {
            val next = update.flag("behind")
            Log.i("Tive", if (next) "catching up" else "up to date");
            { behind = next }
        }
        "refused" -> ({ refused = update.text("why"); connected = false })
        "lost" -> {
            Log.i("Tive", "not connected: ${update.text("why")}");
            {
                connected = false
                voice.interrupted()
            }
        }
        "sessions" -> {
            val running = update.read<List<Started>>("blocks").orEmpty()
            val agents = update.read<Map<String, List<Started>>>("started").orEmpty()
            val list = update.read<List<Session>>("sessions").orEmpty()
            val order = update.read<List<List<String>>>("roster").orEmpty();
            {
                roster = order
                blocks = running
                started = agents
                // Read on another device.
                sessions.filter { it.unread }.forEach { before ->
                    if (list.any { it.sid == before.sid && !it.unread && !it.blocked }) {
                        unseen.remove(before.sid)
                        notices.clear(before.sid)
                    }
                }
                sessions = list
                prefs.giveColors(list.map { it.folder })
                offerChats(context, list)
                openFirst()
                answeredWhileAway(list)
                followWork()
                countSoon()
                list.filter { it.blocked }.forEach(::waited)
            }
        }
        "settings" -> {
            val (needs, done, hours) = Triple(update.flag("tellsNeeds"), update.flag("tellsDone"), update.read<List<Int>>("quiet"))
            val one = update.flag("oneDevice")
            val places = update.text("doneOn").orEmpty() to update.text("needsOn").orEmpty()
            val (now, dark, light) = Triple(update.flag("steers"), update.read<TerminalLook>("lookDark"), update.read<TerminalLook>("lookLight"));
            { steers = now; lookDark = dark; lookLight = light; tellsNeeds = needs; tellsDone = done; quiet = hours; oneDevice = one; doneOn = places.first; needsOn = places.second }
        }
        "report" -> {
            val text = update.text("text").orEmpty();
            { report = text }
        }
        "looks" -> {
            val list = update.read<List<TerminalLook>>("looks").orEmpty();
            { looks = list }
        }
        "issues" -> {
            val list = update.read<List<Issue>>("issues").orEmpty()
            val problem = update.text("problem");
            { issues = list; issuesProblem = problem }
        }
        "updates" -> {
            val list = update.read<List<Update>>("updates").orEmpty();
            { updates = list }
        }
        "accounts" -> {
            val list = update.read<List<Account>>("accounts").orEmpty()
            val can = update.read<List<String>>("agents").orEmpty();
            { accounts = list; withAccounts = can }
        }
        "kit" -> {
            val next = update.read<Kit>("kit");
            {
                kit = next
                next?.failed?.let { failed -> toast = failed.entries.joinToString("\n") { (agent, why) -> "${agents.firstOrNull { it.id == agent }?.name ?: agent}: $why" } }
            }
        }
        "usage" -> {
            val list = update.read<List<Plan>>("plans").orEmpty()
            val cost = update.read<Double>("month") ?: 0.0;
            { plans = list; month = cost }
        }
        "comments" -> {
            val list = update.read<List<LineComment>>("comments").orEmpty();
            { comments = list }
        }
        "prompts" -> {
            val list = update.read<List<SavedPrompt>>("prompts").orEmpty();
            { prompts = list }
        }
        "schedules" -> {
            val list = update.read<List<Schedule>>("schedules").orEmpty();
            { schedules = list }
        }
        "meta" -> {
            val running = update.read<List<Started>>("blocks").orEmpty();
            val agents = update.read<Map<String, List<Started>>>("started").orEmpty()
            val above = update.read<Parent>("parent")
            val asks = update.read<Going>("going")
            val next = update.read<Meta>("meta") ?: Meta();
            {
                val before = meta
                val isSame = open == update.text("open") && !loading
                open = update.text("open")
                loading = update.flag("loading")
                unsent = update.number("unsent")
                creating = update.flag("creating")
                meta = next
                blocks = running
                started = agents
                parent = above
                undone = update.text("undone")
                going = asks
                if (isSame && next.dialog != null && next.dialog.id != before.dialog?.id) feel(Feel.Asked)
                if (standing != null && before.changes != next.changes) refreshChanges()
            }
        }
        "reset" -> {
            val list = update.read<List<Message>>("messages").orEmpty();
            {
                if (open != update.text("open")) {
                    standing = null
                    diffs.clear()
                    pictures.clear()
                    songs.stop()
                    asked.clear()
                    folders.clear()
                    openFolders.clear()
                    file = null
                    servers = null
                    matches = "" to emptyList()
                }
                open = update.text("open")
                loading = update.flag("loading")
                earlier = update.number("earlier")
                messages.clear()
                messages.addAll(list)
            }
        }
        "insert" -> {
            val list = update.read<List<Message>>("messages").orEmpty();
            {
                messages.addAll(update.number("at").coerceAtMost(messages.size), list)
                earlier = update.number("earlier")
            }
        }
        "update" -> {
            val next = update.read<Message>("message");
            { if (next != null && update.number("at") in messages.indices) messages[update.number("at")] = next }
        }
        // More of an answer that is being written.
        "write" -> {
            val blocks = update.read<List<Block>>("blocks").orEmpty();
            {
                messages.getOrNull(update.number("at"))?.let { message ->
                    val text = message.text.ifBlank { "…" }
                    messages[update.number("at")] =
                        message.copy(text = text, streaming = true, blocks = message.blocks.take(update.number("from")) + blocks)
                }
            }
        }
        "remove" -> ({ if (update.number("at") in messages.indices) messages.removeAt(update.number("at")) })
        "terminals" -> {
            val started = update.read<List<Started>>("blocks").orEmpty();
            val list = update.read<List<Shell>>("terminals").orEmpty();
            {
                shells = list
                blocks = started
            }
        }
        "registry" -> {
            val list = update.read<List<ListedAgent>>("agents").orEmpty()
            val why = update.text("problem");
            { registry = list; registryProblem = why }
        }
        "layout" -> {
            val next = json.decodeFromJsonElement<OpenNow>(update);
            { openNow = next }
        }
        "saved_tabs" -> {
            val list = update.read<List<SavedTab>>("tabs").orEmpty();
            { savedTabs = list }
        }
        "terminal_closed" -> {
            val (id, name) = update.text("terminal").orEmpty() to update.text("name").orEmpty();
            {
                toast = "Closed ${plain(name, 60)}"
                undo = Undo(toast.orEmpty()) { request("terminal_reopen", "terminal" to JsonPrimitive(id)) }
            }
        }
        // A program in a terminal has something to tell. It reaches the lock screen only if the user allowed that on a computer.
        "program_says" -> {
            val (id, name, said) = Triple(update.text("terminal").orEmpty(), update.text("name").orEmpty(), update.text("text").orEmpty());
            {
                if (visible) { if (screen?.terminal != id) toast = "${plain(name, 40)} says: ${plain(said, 200)}" }
                else if (prefs.stay && update.flag("allowed")) notices.program(id, plain(name, 60), plain(said, 300), prefs.lock)
            }
        }
        "terminal_started" -> ({ meta.cwd?.let { chosenShell[it] = update.text("terminal").orEmpty() } })
        "pages" -> {
            val started = update.read<List<Started>>("blocks").orEmpty()
            val list = update.read<List<LivePage>>("pages").orEmpty();
            {
                blocks = started
                pages = list
            }
        }
        "page" -> {
            val bytes = android.util.Base64.decode(update.text("data").orEmpty(), 0)
            val image = android.graphics.BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
            fun side(key: String) = update[key]?.jsonPrimitive?.floatOrNull ?: 1f
            val seen = image?.let { Sight(update.text("page").orEmpty(), it, side("width"), side("height")) };
            { if (seen != null) sight = seen }
        }
        "screen" -> {
            val next = json.decodeFromJsonElement<Screen>(update);
            { screen = next }
        }
        "copied" -> {
            val text = update.text("text").orEmpty();
            {
                when {
                    text.isEmpty() -> {}
                    prefs.programsCopy -> {
                        copy(text)
                        toast = "Copied by a program: ${plain(text)}"
                    }
                    else -> offered = Offer(text)
                }
            }
        }
        "reach" -> {
            val id = update["id"]?.jsonPrimitive?.longOrNull ?: 0;
            { askToReach(id, update.text("site").orEmpty(), update.number("port")) }
        }
        "reach_over" -> ({ questions.removeAll { it.kind == Question.Kind.Reach } })
        "folder" -> {
            val list = update.read<List<Entry>>("entries");
            { if (list == null) folders.remove(update.text("path")) else folders[update.text("path").orEmpty()] = list }
        }
        "listing" -> {
            val next = json.decodeFromJsonElement<Listing>(update);
            {
                listingProblem = next.problem
                if (next.path != null) listing = next
            }
        }
        "file" -> {
            val next = json.decodeFromJsonElement<Opened>(update);
            { if (file?.path == next.path) file = next }
        }
        "file_saved" -> {
            val next = json.decodeFromJsonElement<Opened>(update);
            {
                toast = next.problem?.let { "Not saved: $it" } ?: "Saved"
                feel(if (next.problem == null) Feel.Yes else Feel.No)
                if (next.problem == null) readFile(next.path)
            }
        }
        "servers" -> {
            val list = update.read<List<Server>>("servers").orEmpty();
            { servers = list }
        }
        "plugins" -> {
            val list = update.read<List<Plugin>>("plugins").orEmpty()
            val more = update.read<List<Plugin>>("gallery").orEmpty()
            val who = update.read<Map<String, String>>("openers").orEmpty();
            {
                plugins = list
                gallery = more
                openers = who
            }
        }
        "views" -> {
            val started = update.read<List<Started>>("blocks").orEmpty()
            val list = update.read<List<PluginView>>("views").orEmpty();
            {
                blocks = started
                views = list
                (trees.keys - list.map { it.id }.toSet()).forEach { gone ->
                    trees.remove(gone)
                    held.remove(gone)
                    rows.keys.removeAll { it.startsWith("$gone/") }
                }
            }
        }
        "view" -> {
            val tree = (update["tree"] as? JsonObject)?.let(::Part);
            { if (tree != null) trees[update.text("view").orEmpty()] = tree }
        }
        "rows" -> {
            val some = (update["rows"] as? JsonArray).orEmpty().toList()
            val key = "${update.text("view")}/${update["list"]?.jsonPrimitive?.contentOrNull.orEmpty()}";
            {
                // As many as one could look at; the furthest go first.
                val from = update.number("from")
                val all = rows[key].orEmpty() + (from to some)
                rows[key] = if (all.size <= 40) all else all - all.keys.maxBy { kotlin.math.abs(it - from) }
            }
        }
        "plugin" -> update["frame"]?.jsonObject?.let { frame -> { pluginSaid(frame) } }
        "matches" -> {
            val at = update.read<List<Int>>("at").orEmpty();
            { matches = update.text("query").orEmpty() to at }
        }
        "speech" -> {
            val next = update.read<Speech>("speech");
            { speech = next }
        }
        "transcribed" -> ({ voice.written(update.text("id"), update.text("text"), update.text("problem"), sendDraft) })
        // What was asked there can be asked in another way.
        "went_back" -> ({ if (draft.text.isBlank()) draft.put(update.text("text").orEmpty()) })
        "shown" -> ({ shown(update) })
        "toast" -> ({ toast = update.text("text"); gitBusy = false })
        "files" -> {
            val list = update.read<List<String>>("files").orEmpty();
            { files = update.text("query").orEmpty() to list }
        }
        "found" -> {
            val list = update.read<List<Found>>("chats").orEmpty();
            { found = update.text("query").orEmpty() to list }
        }
        "blob" -> {
            val (blob, data) = update.text("blob").orEmpty() to update.text("data").orEmpty();
            {
                pictures[blob] = data
                wanted.remove(blob)?.complete(data)
            }
        }
        "done" -> ({ finished(update.text("sid").orEmpty(), update.text("title"), update.text("snippet")) })
        "git" -> update["frame"]?.jsonObject?.let { frame -> git(frame) }
        else -> null
    }

    private fun git(frame: JsonObject): () -> Unit = when (frame.text("type")) {
        "changes" -> {
            val next = json.decodeFromJsonElement<Standing>(frame);
            {
                if ((frame.text("scope") == "turn") == turnOnly) {
                    val changed = standing?.files.orEmpty().filter { old -> next.files.none { it.copy(staged = old.staged) == old } }
                    changed.forEach { diffs.remove(it.path) }
                    standing = next
                    gitBusy = false
                    frame.text("note")?.let { toast = it }
                    // What was done may be in there now.
                    if (past != null) askPast()
                }
            }
        }
        "git_log" -> {
            val next = json.decodeFromJsonElement<Past>(frame)
            val skip = frame.text("skip")?.toIntOrNull() ?: 0;
            {
                if (skip <= (past?.commits?.size ?: 0)) past = next.copy(commits = past?.commits.orEmpty().take(skip) + next.commits)
                // Older bridges do not say whose address it is, and know no pictures.
                if (next.commits.any { it.email.isNotEmpty() && it.email !in faces }) command("faces", "skip" to JsonPrimitive(skip))
            }
        }
        "faces" -> {
            val found = frame["people"]?.jsonArray.orEmpty().mapNotNull { one ->
                val person = one.jsonObject
                val bytes = person.text("picture")?.let { runCatching { android.util.Base64.decode(it, android.util.Base64.DEFAULT) }.getOrNull() }
                val image = bytes?.let { android.graphics.BitmapFactory.decodeByteArray(it, 0, it.size)?.asImageBitmap() }
                if (image == null) null else person.text("email").orEmpty() to image
            };
            { faces.putAll(found) }
        }
        "diff" -> {
            val path = frame.text("path").orEmpty()
            val answer = Native.call(call("diff", "diff" to JsonPrimitive(frame.text("diff").orEmpty()), "path" to JsonPrimitive(path)))
            val lines = json.decodeFromString<List<DiffLine>>(answer);
            { diffs[path] = lines }
        }
        "pull" -> {
            val next = frame["pull"]?.takeIf { it is JsonObject }?.let { json.decodeFromJsonElement<PullRequest>(it) }
            val given = (frame["pull"] as? JsonObject);
            {
                pull = next
                pullGiven = given
                pullAsked = true
                pullProblem = null
                gitBusy = false
                frame.text("note")?.let { toast = it }
            }
        }
        "error" -> ({
            gitBusy = false
            if (frame.text("cmd") == "pull") {
                pullAsked = true
                pullProblem = frame.text("message")
            }
        })
        "pull_request" -> ({ gitBusy = false; frame.text("url")?.let(::webLink)?.let { openLink(context, it) } })
        "merged" -> ({ gitBusy = false; toast = "Merged into ${frame.text("into")}"; refreshChanges() })
        else -> ({ gitBusy = false })
    }

    fun onMain(work: () -> Unit) {
        main.post(work)
    }

    /** Asks to be woken when an agent is done, if that is wanted. */
    fun registerPush() {
        if (!prefs.stay) {
            prefs.pushes = false
            return tell("push")
        }
        var answered = false
        Push.address { token ->
            answered = true
            prefs.pushes = token != null
            tell("push", "token" to text(token))
        }
        // Google is not always there to answer, and a phone that waits for it
        // would hear nothing at all: the connection itself keeps telling then.
        main.postDelayed({
            if (!answered) {
                prefs.pushes = false
                tell("push")
            }
        }, 8_000)
    }

    /** Chats that were told of because they wait, by the question that was told. */
    private val told = mutableMapOf<String, String>()

    /** A question that the phone was told of, and that is not asked any more. */
    private fun answeredWhileAway(list: List<Session>) {
        val asking = list.filter { it.blocked }.map { it.sid }.toSet()
        (told.keys - asking).forEach { sid ->
            notices.clear(sid)
            told.remove(sid)
            unseen.remove(sid)
        }
    }

    /** A chat that waits for the user, told without the app on screen. */
    private fun waited(row: Session) {
        if (visible || !prefs.stay || row.muted || !tells(needsOn)) return
        // The answers it offers can come a moment after it starts to wait.
        val asked = row.dialog?.id.orEmpty()
        if (told[row.sid] == asked) return
        told[row.sid] = asked
        unseen[row.sid] = true
        notices.finished(row.sid, row.title, row.activity.ifBlank { "Needs you" }, prefs.lock, null, row.dialog)
    }

    // --- the widget ---

    private val tellCount = Runnable { count() }

    private fun countSoon() {
        main.removeCallbacks(tellCount)
        main.postDelayed(tellCount, 700)
    }

    /** Hands the widget what is known here, of the computers that are connected. */
    fun count() {
        if (!knowsComputers || !Widget.isThere(context)) return
        val now = System.currentTimeMillis()
        fun of(roster: List<List<String>>) = Count(roster.getOrNull(0).orEmpty().size, roster.getOrNull(1).orEmpty().size, now)
        // Off screen the others are not followed, so what is known of them is old.
        val known = others.filter { visible && it.connected && it.roster != null }.associate { it.id to of(it.roster.orEmpty()) }.toMutableMap()
        current?.takeIf { connected && !behind }?.let { known[it] = of(roster) }
        Widget.keep(context, known, computers)
    }

    /** What was found by asking all computers, without opening anything. */
    fun counted(known: Map<String, Count>) {
        if (knowsComputers) Widget.keep(context, known, computers)
    }

    /** Asks all computers. Takes a while, so not on the main thread. */
    fun glance(): Map<String, Count>? = runCatching {
        val now = System.currentTimeMillis()
        json.parseToJsonElement(Native.call(call("glance"))).jsonArray.associate {
            val one = it.jsonObject
            one.text("id").orEmpty() to Count(one.number("needs"), one.number("works"), now)
        }
    }.getOrNull()

    /** Since when each chat works, as far as this phone knows. */
    private val workingSince = mutableMapOf<String, Long>()

    private fun works() = sessions.filter { it.busy && !it.blocked && it.by == null }

    fun workingNotice(): android.app.Notification? =
        if (!prefs.progress) null else notices.working(works(), { workingSince[it.sid] ?: System.currentTimeMillis() }, prefs.lock)

    private var workTold = 0L
    private var idleSince = 0L
    private val tellWork: Runnable = Runnable {
        workTold = SystemClock.elapsedRealtime()
        if (visible || !Keep.runs) return@Runnable
        val notice = workingNotice()
        // It only stayed connected to say what works.
        if (notice == null && (!prefs.stay || prefs.pushes)) {
            // Not at once: what waits in a queue comes next, and from here nothing can start again.
            if (idleSince > 0 && SystemClock.elapsedRealtime() - idleSince > 5_000) Keep.stop(context) else tellSoon(3_000)
            return@Runnable
        }
        notices.keeps(notice)
    }

    /** What works changed; said at most once a second. */
    private fun followWork() {
        val now = System.currentTimeMillis()
        val busy = works().map { it.sid }.toSet()
        workingSince.keys.retainAll(busy)
        busy.forEach { workingSince.getOrPut(it) { now } }
        idleSince = if (busy.isNotEmpty()) 0L else if (idleSince > 0) idleSince else SystemClock.elapsedRealtime()
        if (!visible && Keep.runs) tellSoon((1_000 - (SystemClock.elapsedRealtime() - workTold)).coerceAtLeast(0))
    }

    private fun tellSoon(wait: Long) {
        main.removeCallbacks(tellWork)
        main.postDelayed(tellWork, wait)
    }

    /** Whether the connection is to stay once the app leaves the screen. */
    val keeps get() = computers.isNotEmpty() && ((prefs.stay && !prefs.pushes) || (prefs.progress && works().isNotEmpty()))

    /** The app left the screen: what waits there now is told of. */
    fun away() {
        sessions.filter { it.blocked }.forEach { row ->
            told.remove(row.sid)
            waited(row)
        }
    }

    /** An answer that was given on a notification, which no screen waits for. */
    fun answerOnNotice(said: Said): String? {
        val asked = call("answer", "sid" to text(said.sid), "dialog" to text(said.dialog), "value" to text(said.value), "text" to text(said.text), "computer" to text(said.computer))
        val answer = json.parseToJsonElement(Native.call(asked)) as? JsonObject
        return if (answer?.get("ok")?.jsonPrimitive?.booleanOrNull == true) null else answer?.text("why").orEmpty()
    }

    /** A question that was answered where the notification was. */
    fun forgetAsked(sid: String) = onMain {
        unseen.remove(sid)
        told.remove(sid)
    }

    /** A computer says that an agent is done or waits. */
    fun pushed(sealed: String) {
        val notice = json.parseToJsonElement(Native.call(call("open_seal", "sealed" to text(sealed)))) as? JsonObject ?: return
        val sid = notice.text("sid") ?: return
        Refresh.soon(context)
        if (visible || !prefs.stay) return
        unseen[sid] = true
        val said = notice.text("text").orEmpty()
        val shown = if (notice.flag("blocked")) "Needs you: $said".removeSuffix(": ") else said
        val title = tidyTitle(notice.text("title").orEmpty().ifEmpty { "Chat" })
        val dialog = (notice["dialog"] as? JsonObject)?.takeIf { it["id"] != null && it["id"] !is JsonNull }
        val asked = dialog?.let { runCatching { json.decodeFromJsonElement<Dialog>(it) }.getOrNull() }
        if (notice.flag("blocked")) told[sid] = asked?.id.orEmpty()
        notices.finished(sid, title, shown, prefs.lock, notice.text("computer"), asked)
    }

    /** From a notification, which can be about another computer. */
    fun open(sid: String, computer: String?) {
        if (computer != null && computer != current && computers.any { it.id == computer }) select(computer)
        open(sid)
    }

    /** Whether phones are to say something now; pushes are held back by the computer itself. */
    private fun tells(on: String): Boolean {
        val now = java.time.LocalTime.now().let { it.hour * 60 + it.minute }
        val isQuiet = quiet?.let { (from, to) -> if (from <= to) now in from until to else now >= from || now < to } ?: false
        return on != "computers" && on != "none" && !isQuiet
    }

    private fun finished(sid: String, title: String?, snippet: String?) {
        if (visible && open == sid) {
            if (SystemClock.elapsedRealtime() - stopped > 5_000) feel(Feel.Done)
            return
        }
        unseen[sid] = true
        // A push says it as well when the app is closed; both are one notification.
        if (!visible && prefs.stay && tells(doneOn)) notices.finished(sid, tidyTitle(title.orEmpty().ifEmpty { "Chat" }), snippet.orEmpty(), prefs.lock)
    }

    /** At the start, the chat of last time, or the latest one. */
    fun openFirst() {
        // Opening it is reading it, on all devices, and the app also starts to refresh the widget or for a push.
        if (!visible) return
        if (open != null || loading || creating || messages.isNotEmpty()) return
        val wanted = prefs.lastChat
        val listed = sessions.filter { !it.isDraft && !it.archived }
        (listed.firstOrNull { it.sid == wanted } ?: listed.firstOrNull())?.let { open(it.sid) }
    }

    // --- what the user does ---

    private fun call(what: String, vararg fields: Pair<String, JsonElement?>) = buildJsonObject {
        put("do", JsonPrimitive(what))
        fields.forEach { (key, value) -> value?.let { put(key, it) } }
    }.toString()

    private fun tell(what: String, vararg fields: Pair<String, JsonElement?>) {
        Native.call(call(what, *fields))
    }

    private fun text(value: String?) = value?.let { JsonPrimitive(it) }

    /** What a link of a computer says; `known` is its name if it is connected already. */
    @kotlinx.serialization.Serializable
    class PairLink(val name: String, val key: String, val known: String? = null)

    fun readLink(link: String): PairLink? =
        runCatching { json.decodeFromString<PairLink>(Native.call(call("read_link", "link" to text(link)))) }.getOrNull()

    /** Only after the user agreed, as it leaves the computer of now. */
    fun pair(link: String): String? {
        refused = null
        val answer = json.parseToJsonElement(Native.call(call("pair", "link" to text(link)))) as? JsonObject
        return answer?.text("error")
    }

    /** Only for who has the phone in hand. */
    fun feel(what: Feel) {
        if (visible && prefs.vibrates) feeling.feel(what)
    }

    fun stop() {
        stopped = SystemClock.elapsedRealtime()
        feel(Feel.Stopped)
        command("abort")
    }

    fun answer(question: Question, yes: Boolean) {
        // It can still be tapped while it goes.
        if (questions.remove(question)) if (yes) question.onYes() else question.onNo()
    }

    fun reach(id: Long, allow: Boolean) = tell("reach", "id" to JsonPrimitive(id), "allow" to JsonPrimitive(allow))

    fun select(id: String) = tell("select", "id" to text(id))

    fun forget(id: String) = tell("forget", "id" to text(id))

    var savesPower by mutableStateOf(false)

    fun wake() {
        savesPower = context.getSystemService(android.os.PowerManager::class.java).isPowerSaveMode
        tell("calm", "on" to JsonPrimitive(savesPower))
        tell("wake", "seen" to JsonPrimitive(visible))
    }

    /** Remembers what is on screen for the next start. */
    fun keep() = tell("keep")

    fun open(sid: String) {
        prefs.lastChat = sid
        unseen.remove(sid)
        notices.clear(sid)
        tell("open", "sid" to text(sid))
    }

    /** How often a new chat was asked for here. */
    var newCalled by mutableIntStateOf(0)

    fun newChat(folder: String? = null) {
        newCalled++
        tell("new", *start(folder ?: meta.folder.ifEmpty { defaultCwd }))
    }

    /** Goes to another computer and begins a chat there. What is typed comes along. */
    fun newChatOn(computer: String) {
        if (computer == current) return
        val text = draft.text.takeIf { messages.isEmpty() && it.isNotBlank() } ?: handed?.text
        if (text != null) {
            handed = Handed(text, null, open)
            draft.put("")
        }
        newCalled++
        tell("select", "id" to text(computer), "new" to JsonObject(start(null).mapNotNull { (key, value) -> value?.let { key to it } }.toMap()))
    }

    /** The agent used last, set up as it was. */
    private fun start(folder: String?): Array<Pair<String, JsonElement?>> {
        val agent = agents.firstOrNull { it.id == prefs.agent && it.problem == null }?.id ?: "pi"
        val choices = prefs.choices(agent)
        return arrayOf(
            "cwd" to text(folder),
            "agent" to text(agent),
            "model" to choices.model?.let { json.encodeToJsonElement(Model.serializer(), it) },
            "thinking" to text(choices.thinking),
            "access" to text(choices.access ?: if (agent == "pi") "full" else "edits"),
        )
    }

    fun send(message: String, outgoing: List<Outgoing>, whenDone: Boolean? = null) {
        feel(Feel.Sent)
        // A computer without any chats: what is said there starts the first one.
        if (open == null && !creating) newChat()
        tell("send", "text" to text(message), "attachments" to wire(outgoing), "whenDone" to whenDone?.let { JsonPrimitive(it) })
    }

    private fun wire(outgoing: List<Outgoing>) = JsonArray(outgoing.map {
        buildJsonObject {
            put("name", JsonPrimitive(it.name))
            put("mimeType", JsonPrimitive(it.mime))
            put("data", JsonPrimitive(it.data))
            put("isText", JsonPrimitive(it.isText))
        }
    })

    /** Goes on with all of a chat in a new one. */
    fun branchChat(sid: String) {
        tell("branch_chat", "sid" to text(sid))
        called++
        toast = "A branch: the original chat stays as it is"
    }

    fun lookInto(folder: String) {
        listingProblem = null
        request("list_dir", "path" to text(folder))
    }

    fun makeFolder(parent: String, name: String) {
        listingProblem = null
        request("make_dir", "path" to text(parent), "name" to text(name))
    }

    fun branch(message: String, edit: Boolean) = tell("branch", "message" to text(message), "edit" to JsonPrimitive(edit))

    /** Reads an answer out, or stops doing so. */
    fun readAloud(message: String) {
        if (aloud.reads == message) return aloud.stop()
        val said = json.parseToJsonElement(Native.call(call("spoken", "message" to text(message)))) as? JsonPrimitive
        said?.contentOrNull?.let { aloud.say(it, message) }
    }

    /** What comes next while the user talks with the agent: that, a text for it, and what goes on. */
    fun talk(step: String, level: Float? = null, writes: Boolean = false, speaks: Boolean = false): Triple<String, String?, String> {
        val asked = call("talk", "step" to text(step), "level" to level?.let { JsonPrimitive(it) }, "writes" to JsonPrimitive(writes), "speaks" to JsonPrimitive(speaks))
        val next = json.parseToJsonElement(Native.call(asked)) as? JsonObject ?: return Triple("end", null, "")
        return Triple(next.text("next").orEmpty(), next.text("text"), next.text("doing").orEmpty())
    }

    /** Asks what going back to before a message would do. */
    fun askBack(message: String) = tell("ask_back", "message" to text(message))

    fun goBack(message: String, chat: Boolean, files: Boolean) =
        tell("go_back", "message" to text(message), "chat" to JsonPrimitive(chat), "files" to JsonPrimitive(files))

    fun stay() = tell("stay")

    /** Says a message in another way. What came of the first is put aside. */
    fun sayAgain(message: String, text: String, outgoing: List<Outgoing>, files: Boolean) = tell(
        "say_again", "message" to text(message), "text" to text(text),
        "attachments" to wire(outgoing), "files" to JsonPrimitive(files),
    )

    fun loadEarlier() = tell("earlier")

    /** A command about the open chat. */
    fun command(kind: String, vararg fields: Pair<String, JsonElement?>) {
        val given = buildJsonObject { fields.forEach { (key, value) -> value?.let { put(key, it) } } }
        tell("command", "kind" to text(kind), "fields" to given)
    }

    /** A command that is not about the open chat. */
    fun request(kind: String, vararg fields: Pair<String, JsonElement?>) {
        val given = buildJsonObject {
            put("type", JsonPrimitive(kind))
            fields.forEach { (key, value) -> value?.let { put(key, it) } }
        }
        tell("request", "command" to given)
    }

    fun choose(model: Model) {
        prefs.agent = model.agent
        if (model.agent != "pi") prefs.remember(model.agent) { it.copy(model = model) }
        val name = agents.firstOrNull { it.id == model.agent }?.name ?: "It"
        if (meta.agent != model.agent && messages.isNotEmpty()) toast = "$name goes on from here, and knows what was said"
        command(
            "set_model",
            "agent" to text(model.agent),
            "provider" to text(model.provider),
            "modelId" to text(model.modelId),
            "label" to text(model.label),
        )
    }

    fun answer(value: String?) {
        val dialog = meta.dialog ?: return
        val reply = if (value == null) "cancelled" to JsonPrimitive(true) else "value" to JsonPrimitive(value)
        feel(if (value == null || refuses(value)) Feel.No else Feel.Yes)
        val confirmed = if (dialog.method == "confirm" && value != null) JsonPrimitive(value == "Allow") else null
        command("ui_response", "id" to text(dialog.id), reply, "confirmed" to confirmed)
    }

    /** For the bridge alone: it is no answer that the agent gets. */
    fun giveSecret(value: String) {
        if (value.isBlank()) return
        feel(Feel.Yes)
        tell("give_secret", "value" to text(value))
    }

    /** An answer to what an agent asks that this chat started. */
    fun answer(agent: Started, option: String) {
        val dialog = agent.dialog ?: return
        feel(if (refuses(option)) Feel.No else Feel.Yes)
        val said = if (dialog.method == "confirm") "confirmed" to JsonPrimitive(option == "Allow") else "value" to JsonPrimitive(option)
        request("ui_response", "sid" to text(agent.id), "id" to text(dialog.id), said)
    }

    /** An answer to what is asked in a chat that is not open, also on another computer. It only counts for that question. */
    fun answer(session: Session, computer: String?, option: String) {
        val dialog = session.dialog ?: return
        feel(if (refuses(option)) Feel.No else Feel.Yes)
        kotlin.concurrent.thread {
            val why = answerOnNotice(Said(session.sid, dialog.id, option, computer = computer ?: current))
            if (why != null) onMain { toast = if (why == "unreachable") "That computer cannot be reached" else why.replaceFirstChar { it.uppercase() } }
        }
    }

    fun picture(blob: String) {
        if (blob.isNotEmpty() && asked.add(blob)) command("blob", "blob" to text(blob), "most" to JsonPrimitive(1100))
    }

    private val wanted = java.util.concurrent.ConcurrentHashMap<String, CompletableDeferred<String>>()

    /** A picture of the chat as large as it is. */
    suspend fun bytes(blob: String): ByteArray? {
        val data = CompletableDeferred<String>()
        wanted[blob] = data
        command("blob", "blob" to text(blob), "most" to JsonPrimitive(4000))
        val got = withTimeoutOrNull(20_000) { data.await() } ?: pictures[blob]
        return got?.takeIf { it.isNotEmpty() }?.let { android.util.Base64.decode(it, android.util.Base64.DEFAULT) }
    }

    // --- files, wherever they are ---

    /** A path of the project, as a whole one. */
    fun thing(path: String) = Thing(if (isWhole(path)) path else "${meta.cwd.orEmpty().trimEnd('/')}/$path")

    /** Where players and downloads find it. With `side`, a picture of it that is no larger than that. Can take a moment. */
    fun address(thing: Thing, side: Int? = null): String? {
        val asked = call("address", "path" to text(thing.path), "entry" to text(thing.entry), "thumb" to text(side?.toString()))
        return (json.parseToJsonElement(Native.call(asked)) as? JsonObject)?.text("address")
    }

    /** Shows it on all of the screen, if it is of that kind. `among` are those one can swipe to from there. */
    fun look(path: String, among: List<String> = emptyList()): Boolean {
        if (lookOf(path) == null) return false
        val all = among.filter { lookOf(it) != null }.ifEmpty { listOf(path) }
        viewing = Viewing(all.map(::thing), all.indexOf(path).coerceAtLeast(0))
        return true
    }

    // --- plugins ---

    /** Those of this project, and of this chat wherever it works. */
    val ownViews get() = views.filter { it.folder == place || (it.by != null && it.by == open) || it.id == chosenView[place] }
    private val place get() = meta.cwd ?: defaultCwd
    val view get() = if (place in chosenView) ownViews.firstOrNull { it.id == chosenView[place] } else ownViews.lastOrNull()

    /** Closes a view of a plugin; for a minute it can come back. */
    fun closeView(id: String, title: String) {
        request("view_close", "view" to JsonPrimitive(id))
        toast = "Closed ${plain(title, 60)}"
        undo = Undo(toast.orEmpty()) { request("view_reopen", "view" to JsonPrimitive(id)); chooseView(id) }
    }

    fun chooseView(id: String?) {
        chosenView[place] = id
    }

    fun showView(id: String) {
        chosenView[place] = id
        viewsCalled++
    }

    /** With `instead`, only if that is what is looked at. */
    fun watch(view: String?, instead: String? = null) {
        if (instead != null && looked != instead) return
        looked = view
        look()
    }
    private var looked: String? = null

    /** Views that lie in the one looked at, and how often. */
    private val alsoLooked = HashMap<String, Int>()

    fun watchInside(view: String, on: Boolean) {
        val times = (alsoLooked[view] ?: 0) + if (on) 1 else -1
        if (times > 0) alsoLooked[view] = times else alsoLooked.remove(view)
        look()
    }

    private fun look() = tell("look", "view" to text(looked), "also" to JsonArray(alsoLooked.keys.map(::JsonPrimitive)))

    fun want(view: String, list: String, from: Int, to: Int) =
        tell("want", "view" to text(view), "list" to text(list), "from" to JsonPrimitive(from), "to" to JsonPrimitive(to))

    /** Shows a file by the plugin that is there for such files. */
    fun openByPlugin(path: String): Boolean {
        val name = path.substringAfterLast('/').lowercase()
        val isShown = path.endsWith('/') || name.indices.any { name[it] == '.' && name.substring(it + 1) in openers }
        if (isShown) command("open_file", "path" to text(path))
        return isShown
    }

    fun showFile(path: String) {
        if (look(path)) return
        readFile(path)
        filesCalled++
    }

    /** Something was opened on the computer, or by its command, for whoever is at this phone. */
    private fun shown(update: JsonObject) {
        // What an agent shows goes to its own chat, and not over another one.
        if (!update.text("sid").isNullOrEmpty() && update.text("sid") != open) return
        update.text("address")?.let {
            wantsPage = it
            pagesCalled++
        }
        update.text("path")?.let(::showFile)
    }

    private fun pluginSaid(frame: JsonObject) {
        // What an agent shows goes to its own chat, and not over another one.
        if (frame.flag("show") && frame.text("sid") != open) return
        // One that is a program shows in a terminal.
        val shell = frame.text("terminal")
        if (shell != null) {
            meta.cwd?.let { chosenShell[it] = shell }
            shellsCalled++
            return
        }
        when (frame.text("type")) {
            "view_opened" -> showView(frame.text("view") ?: return)
            "file_opened" -> {
                val path = frame.text("path").orEmpty()
                val shown = frame.text("view")
                if (shown != null) showView(shown) else showFile(path)
            }
            "view_says" -> when (frame.text("do")) {
                "toast" -> toast = frame.text("text")
                "copy" -> {
                    copy(frame.text("text").orEmpty())
                    toast = "Copied"
                }
                "link" -> webLink(frame.text("url").orEmpty())?.let { openLink(context, it) }
                "compose" -> {
                    val before = draft.text.let { if (it.isEmpty() || it.last().isWhitespace()) it else "$it\n" }
                    draft.put(before + frame.text("text").orEmpty())
                    composeCalled++
                }
            }
        }
    }

    /** Puts files of this phone on the computer, for a plugin to do something with. */
    fun sendFiles(uris: List<android.net.Uri>, onSent: (List<String>) -> Unit) {
        val what = if (uris.size == 1) "1 file" else "${uris.size} files"
        toast = "Sending $what…"
        picking.launch {
            val there = withContext(Dispatchers.IO) { runCatching { uris.map { sendFile(it) } } }
            there.onSuccess {
                toast = "Sent $what"
                onSent(it)
            }.onFailure { toast = "Not sent: ${it.message}" }
        }
    }

    private fun sendFile(uri: android.net.Uri): String {
        val resolver = context.contentResolver
        val columns = arrayOf(android.provider.OpenableColumns.DISPLAY_NAME, android.provider.OpenableColumns.SIZE)
        val (name, size) = resolver.query(uri, columns, null, null, null)?.use { if (it.moveToFirst()) it.getString(0) to (if (it.isNull(1)) -1L else it.getLong(1)) else null }
            ?: ("file" to -1L)
        val address = (json.parseToJsonElement(Native.call(call("address", "path" to text(""), "dropped" to text(name)))) as? JsonObject)?.text("address")
        val asked = java.net.URL(address ?: error("your computer cannot be reached")).openConnection() as java.net.HttpURLConnection
        try {
            asked.requestMethod = "PUT"
            asked.doOutput = true
            val from = resolver.openInputStream(uri) ?: error("it cannot be read")
            from.use { stream ->
                // Some do not say how large they are.
                if (size >= 0) asked.setFixedLengthStreamingMode(size)
                val whole = if (size < 0) stream.readBytes().also { asked.setFixedLengthStreamingMode(it.size) } else null
                asked.outputStream.use { to -> if (whole != null) to.write(whole) else stream.copyTo(to) }
            }
            val answer = (if (asked.responseCode < 400) asked.inputStream else asked.errorStream).use { it.readBytes().decodeToString() }
            val said = json.parseToJsonElement(answer).jsonObject
            return said.text("path") ?: error(said.text("error") ?: "it broke off")
        } finally {
            asked.disconnect()
        }
    }

    // --- next to the chat ---

    /** Changes where a block is on the computers; every device follows. */
    fun arrange(what: String, block: String? = null, vararg more: Pair<String, JsonElement?>) =
        command("layout_op", "op" to text(what), "block" to text(block), *more)

    fun closeShell(id: String) {
        val own = ownShells
        val at = own.indexOfFirst { it.id == id }
        if (id == shell?.id) (own.getOrNull(at + 1) ?: own.getOrNull(at - 1))?.let { chosenShell[it.folder] = it.id }
        request("terminal_close", "terminal" to JsonPrimitive(id), "undo" to JsonPrimitive(true))
    }

    /** Terminals of the open chat's folder, and the one to show. */
    /** The projects in which a terminal is open, also those whose terminal is in a copy. */
    val withTerminal by derivedStateOf {
        shells.filter { it.job?.hasEnded != true }.map { shell ->
            sessions.firstOrNull { it.cwd == shell.folder }?.folder ?: shell.folder
        }.map { if (projectName(it) == "Scratch") "" else it }.toSet()
    }
    val ownShells get() = shells.filter { it.folder == meta.cwd }
    val shell get() = ownShells.let { own -> own.firstOrNull { it.id == chosenShell[meta.cwd] } ?: own.firstOrNull() }

    fun terminal(what: String, vararg fields: Pair<String, JsonElement?>) = tell("terminal_$what", *fields)

    /** What a finger does there, and what came of it. */
    private fun touch(what: String, vararg fields: Pair<String, JsonElement?>) = Native.call(call("terminal_$what", *fields))
    private fun at(line: Int, column: Int) = arrayOf<Pair<String, JsonElement?>>("line" to JsonPrimitive(line), "column" to JsonPrimitive(column.coerceAtLeast(0)))

    fun pick(line: Int, column: Int) = touch("pick", *at(line, column)) == "true"

    /** Whether the end that is held is the first one now. */
    fun stretch(line: Int, column: Int, first: Boolean) = touch("stretch", *at(line, column), "first" to JsonPrimitive(first)) == "true"

    val picked: String? get() = json.decodeFromString<String?>(touch("picked"))

    /** What came of a search, such as "3 of 12". */
    fun seek(query: String) = json.decodeFromString<String?>(touch("seek", "query" to text(query))).orEmpty()
    fun seekOn(back: Boolean) = json.decodeFromString<String?>(touch("seek_on", "back" to JsonPrimitive(back))).orEmpty()
    fun leadAt(line: Int, column: Int): Lead? = json.decodeFromString<Lead?>(touch("lead", *at(line, column)))

    private var barState by mutableStateOf<KeyBar?>(null)

    /** The keys above the keyboard. */
    val bar: KeyBar get() = barState ?: KeyBar()

    fun changeBar(change: JsonObject? = null) {
        barState = json.decodeFromString(Native.call(call("keys", "change" to change)))
    }

    fun terminalText(): String = json.decodeFromString(Native.call(call("terminal_text")))

    fun listFolder(path: String) = command("list_files", "path" to text(path))

    /** The line to go to in the file that is opened, from 1. */
    var wantedLine by mutableStateOf<Int?>(null)

    fun readFile(path: String, line: Int? = null) {
        if (line != null || file?.path != path) wantedLine = line
        if (file?.path != path) file = Opened(path)
        command("read_file", "path" to text(path), "byAddress" to JsonPrimitive(true))
    }

    /** Makes a port of the computer one of this phone. Can take a moment. `foreign` if a website is why. */
    fun forward(port: Int, foreign: Boolean = false): Int? {
        val asked = call("forward", "port" to JsonPrimitive(port), "foreign" to JsonPrimitive(foreign))
        val answer = json.parseToJsonElement(Native.call(asked)) as? JsonObject
        return answer?.get("port")?.jsonPrimitive?.intOrNull
    }

    fun stopForwarding() = tell("stop_forwarding")

    fun find(query: String) {
        if (query.isBlank()) matches = "" to emptyList() else command("find", "query" to text(query.trim()))
    }

    fun loadBackTo(at: Int) = tell("back_to", "at" to JsonPrimitive(at))

    fun copy(text: String) =
        context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Tive", text))

    // --- changes ---

    /** The pull request of the branch, as it was told, and why it could not be. */
    var pull by mutableStateOf<PullRequest?>(null)
    private var pullGiven: JsonObject? = null
    var pullAsked by mutableStateOf(false)
    var pullProblem by mutableStateOf<String?>(null)

    fun askPull() = command("pull")

    /** For the agent to see to: checks, comments or conflicts. */
    fun pullTask(about: String) {
        command("pull_task", "about" to text(about), "pull" to pullGiven)
        toast = "Handed to the agent"
    }

    fun askPast(skip: Int = 0) = command("git_log", "skip" to JsonPrimitive(skip))

    fun conflictTask() {
        command("conflict_task")
        toast = "Handed to the agent"
    }

    fun refreshChanges() = command("changes", "scope" to if (turnOnly) text("turn") else null)

    fun showScope(turn: Boolean) {
        if (turnOnly == turn) return
        turnOnly = turn
        diffs.clear()
        standing = null
        refreshChanges()
    }

    fun loadDiff(path: String) =
        command("diff", "path" to text(path), "scope" to if (turnOnly) text("turn") else null)

    fun git(kind: String, vararg fields: Pair<String, JsonElement?>) {
        gitBusy = true
        command(kind, *fields)
    }
}

/** One store for the app and its service. */
class TiveApp : Application() {
    lateinit var store: Store

    override fun onCreate() {
        super.onCreate()
        Push.start(this)
        store = Store(this)
        store.start()
        store.registerPush()
    }
}

/** What is remembered on this phone. */
class Prefs(context: Context) {
    @kotlinx.serialization.Serializable
    data class Choices(val model: Model? = null, val thinking: String? = null, val access: String? = null)

    private val stored = context.getSharedPreferences("tive", Context.MODE_PRIVATE)

    var lastChat: String?
        get() = stored.getString("lastChat", null)
        set(value) = stored.edit { putString("lastChat", value) }

    /** The agent used last, which new chats start with. */
    var agent: String
        get() = stored.getString("agent", "pi")!!
        set(value) = stored.edit { putString("agent", value) }

    private var appearanceState by mutableStateOf(stored.getString("appearance", "dark")!!)
    var appearance: String
        get() = appearanceState
        set(value) {
            appearanceState = value
            stored.edit { putString("appearance", value) }
        }

    private var terminalState by mutableStateOf(stored.getFloat("terminal text", 12.5f))
    var terminalText: Float
        get() = terminalState
        set(value) {
            terminalState = value
            stored.edit { putFloat("terminal text", value) }
        }

    private var shareState by mutableFloatStateOf(stored.getFloat("chat share", 0.46f))

    /** How much of a wide screen the chat has, with something beside it. */
    var chatShare: Float
        get() = shareState
        set(value) {
            shareState = value.coerceIn(0.3f, 0.7f)
            stored.edit { putFloat("chat share", shareState) }
        }

    /** A font of the phone, or a file that was brought; the usual one if empty. */
    private var fontState by mutableStateOf(stored.getString("terminal font", "")!!)
    var terminalFont: String
        get() = fontState
        set(value) {
            fontState = value
            stored.edit { putString("terminal font", value) }
        }

    /** How far lines are apart, by the size of the text. */
    private var lineState by mutableFloatStateOf(stored.getFloat("terminal line", 1.32f))
    var terminalLine: Float
        get() = lineState
        set(value) {
            lineState = value.coerceIn(1f, 2f)
            stored.edit { putFloat("terminal line", lineState) }
        }

    /** `block`, `beam` or `line`; as the program wants it if empty. */
    private var cursorState by mutableStateOf(stored.getString("terminal cursor", "")!!)
    var terminalCursor: String
        get() = cursorState
        set(value) {
            cursorState = value
            stored.edit { putString("terminal cursor", value) }
        }

    /** How bold, how far apart letters are, how thick a beam is, and how well colors of programs have to be read. */
    private var terminalWeightState by mutableFloatStateOf(stored.getFloat("terminal weight", 400f))
    var terminalWeight: Float
        get() = terminalWeightState
        set(value) {
            terminalWeightState = value.coerceIn(300f, 700f)
            stored.edit { putFloat("terminal weight", terminalWeightState) }
        }

    private var terminalSpacingState by mutableFloatStateOf(stored.getFloat("terminal spacing", 0f))
    var terminalSpacing: Float
        get() = terminalSpacingState
        set(value) {
            terminalSpacingState = value.coerceIn(-1f, 3f)
            stored.edit { putFloat("terminal spacing", terminalSpacingState) }
        }

    private var terminalThickState by mutableFloatStateOf(stored.getFloat("terminal thick", 2f))
    var terminalThick: Float
        get() = terminalThickState
        set(value) {
            terminalThickState = value.coerceIn(1f, 5f)
            stored.edit { putFloat("terminal thick", terminalThickState) }
        }

    private var terminalContrastState by mutableFloatStateOf(stored.getFloat("terminal contrast", 3f))
    var terminalContrast: Float
        get() = terminalContrastState
        set(value) {
            terminalContrastState = value.coerceIn(1f, 10f)
            stored.edit { putFloat("terminal contrast", terminalContrastState) }
        }

    private var terminalLigaturesState by mutableStateOf(stored.getBoolean("terminal ligatures", true))
    var terminalLigatures: Boolean
        get() = terminalLigaturesState
        set(value) {
            terminalLigaturesState = value
            stored.edit { putBoolean("terminal ligatures", terminalLigaturesState) }
        }

    private var blinksState by mutableStateOf(stored.getBoolean("terminal blinks", false))
    var terminalBlinks: Boolean
        get() = blinksState
        set(value) {
            blinksState = value
            stored.edit { putBoolean("terminal blinks", value) }
        }

    private var correctsState by mutableStateOf(stored.getBoolean("corrects", true))

    /** The keyboard corrects what is written to an agent. */
    var corrects: Boolean
        get() = correctsState
        set(value) {
            correctsState = value
            stored.edit { putBoolean("corrects", value) }
        }

    private var opensState by mutableStateOf(stored.getBoolean("keyboard opens", false))

    /** The keyboard comes by itself with a new chat and with a terminal. */
    var keyboardOpens: Boolean
        get() = opensState
        set(value) {
            opensState = value
            stored.edit { putBoolean("keyboard opens", value) }
        }

    private var staysState by mutableStateOf(stored.getBoolean("keyboard stays", true))

    /** The keyboard stays once something was sent. */
    var keyboardStays: Boolean
        get() = staysState
        set(value) {
            staysState = value
            stored.edit { putBoolean("keyboard stays", value) }
        }

    private var stayState by mutableStateOf(stored.getBoolean("stay", false))

    /** Says when an agent is done while the app is in the background. */
    var stay: Boolean
        get() = stayState
        set(value) {
            stayState = value
            stored.edit { putBoolean("stay", value) }
        }

    private var progressState by mutableStateOf(stored.getBoolean("progress", false))

    /** One quiet line says what works, for as long as something does. */
    var progress: Boolean
        get() = progressState
        set(value) {
            progressState = value
            stored.edit { putBoolean("progress", value) }
        }

    /** Google wakes this phone for that. Otherwise it has to stay connected. */
    var pushes: Boolean
        get() = stored.getBoolean("pushes", false)
        set(value) = stored.edit { putBoolean("pushes", value) }

    private var lockState by mutableStateOf(stored.getBoolean("lock", false))

    /** Asks for a fingerprint, a face or the code of the phone. */
    var lock: Boolean
        get() = lockState
        set(value) {
            lockState = value
            stored.edit { putBoolean("lock", value) }
        }

    /** The model that listens to this phone alone, if it is not that of all devices. */
    private var ownModelState by mutableStateOf(stored.getString("ownModel", null))
    var ownModel: String?
        get() = ownModelState
        set(value) {
            ownModelState = value
            stored.edit { putString("ownModel", value) }
        }

    /** Dictation by the phone rather than by the computer. */
    private var ownDictationState by mutableStateOf(stored.getBoolean("ownDictation", false))
    var ownDictation: Boolean
        get() = ownDictationState
        set(value) {
            ownDictationState = value
            stored.edit { putBoolean("ownDictation", value) }
        }

    private var vibratesState by mutableStateOf(stored.getBoolean("vibrates", true))
    var vibrates: Boolean
        get() = vibratesState
        set(value) {
            vibratesState = value
            stored.edit { putBoolean("vibrates", value) }
        }

    private var programsCopyState by mutableStateOf(stored.getBoolean("programsCopy", false))

    /** Programs in a terminal put things on the clipboard without asking. */
    var programsCopy: Boolean
        get() = programsCopyState
        set(value) {
            programsCopyState = value
            stored.edit { putBoolean("programsCopy", value) }
        }

    val folded = mutableStateMapOf<String, Boolean>().apply {
        stored.getStringSet("folded", emptySet())!!.forEach { put(it, true) }
    }

    fun fold(project: String) {
        if (folded.remove(project) == null) folded[project] = true
        stored.edit { putStringSet("folded", folded.keys.toSet()) }
    }

    private val drafts = context.getSharedPreferences("drafts", Context.MODE_PRIVATE)

    fun draft(sid: String?) = sid?.let { drafts.getString(it, null) }.orEmpty()

    fun keepDraft(sid: String?, text: String) = drafts.edit {
        if (sid != null) if (text.isBlank()) remove(sid) else putString(sid, text)
    }

    fun choices(agent: String): Choices =
        stored.getString("choices $agent", null)?.let { runCatching { json.decodeFromString<Choices>(it) }.getOrNull() }
            ?: Choices()

    fun remember(agent: String, change: (Choices) -> Choices) = stored.edit {
        putString("choices $agent", json.encodeToString(Choices.serializer(), change(choices(agent))))
    }

    val colors = mutableStateMapOf<String, Int>().apply {
        stored.all.forEach { (key, value) -> if (key.startsWith("color ") && value is Int) put(key.drop(6), value) }
    }

    /** New projects take the first colour used least, so neighbours differ. */
    fun giveColors(folders: List<String>) {
        val fresh = folders.distinct().filter { it !in colors }
        if (fresh.isEmpty()) return
        stored.edit {
            for (folder in fresh) {
                val color = if (projectName(folder) == "Scratch") GREY else (0 until GREY).minBy { c -> colors.values.count { it == c } }
                colors[folder] = color
                putInt("color $folder", color)
            }
        }
    }

    fun setColor(folder: String, color: Int) {
        colors[folder] = color
        stored.edit { putInt("color $folder", color) }
    }
}
