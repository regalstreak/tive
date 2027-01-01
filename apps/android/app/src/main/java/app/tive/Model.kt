package app.tive

import androidx.compose.runtime.Immutable
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement

val json = Json {
    ignoreUnknownKeys = true
    coerceInputValues = true
    explicitNulls = false
}

@Serializable
data class Computer(val id: String, val name: String)

/** One that is not looked at, with the chats there that need the user, work, or have news. */
@Immutable
@Serializable
data class OtherComputer(
    val id: String = "", val name: String = "", val connected: Boolean = false, val sessions: List<Session> = emptyList(),
    val roster: List<List<String>>? = null,
)

@Immutable
@Serializable
data class Session(
    val sid: String,
    val name: String? = null,
    val preview: String? = null,
    val mtime: Double = 0.0,
    val cwd: String? = null,
    val busy: Boolean = false,
    val blocked: Boolean = false,
    val activity: String = "",
    val agent: String = "pi",
    val pinned: Boolean = false,
    val archived: Boolean = false,
    /** Something was said in it that nobody read, on any device. */
    val unread: Boolean = false,
    /** It makes no noise. */
    val muted: Boolean = false,
    val later: Later? = null,
    val project: String? = null,
    val worktree: String? = null,
    /** The chat above it in the list, which started it. */
    val by: String? = null,
    /** How many agents work for it right now. */
    val helpers: Int = 0,
    /** What it asks, when it waits for the user. */
    val dialog: Dialog? = null,
    /** Since when it works, in milliseconds, how it ended in a few words, and what it changed. */
    val since: Long = 0,
    val outcome: String = "",
    val changes: Totals? = null,
) {
    val folder get() = project ?: cwd ?: ""
    val title get() = tidyTitle((name ?: preview ?: "").lineSequence().firstOrNull { it.isNotBlank() } ?: "New chat")
    val isDraft get() = name == null && preview == null
}

private val BLANK = Regex("""\{\{([^{}\n]{1,60})\}\}""")

/** One to be used again. What is `{{like this}}` in it is asked for. */
@Immutable
/** An open issue of the project. */
@Serializable
data class Issue(
    val number: Long = 0, val title: String = "", val by: String = "", val labels: List<String> = emptyList(),
    val at: Long? = null, val task: String = "",
)

@Serializable
data class LineComment(
    val path: String = "", val line: Int = 0, val removed: Boolean = false, val code: String = "", val text: String = "",
)

@Serializable
data class SavedPrompt(val id: String = "", val name: String = "", val text: String = "") {
    val blanks get() = BLANK.findAll(text).map { it.groupValues[1].trim() }.distinct().toList()

    fun filled(words: Map<String, String>) = BLANK.replace(text) { words[it.groupValues[1].trim()]?.trim().orEmpty() }
}

/** Put away until then, in milliseconds, or else until it is done. */
@Immutable
@Serializable
data class Later(val until: Long? = null)

@Immutable
@Serializable
data class Model(val agent: String = "pi", val provider: String = "", val modelId: String = "", val label: String = "") {
    /** "Anthropic: Claude Opus 5 (latest)" is just "Opus 5" once chosen. */
    val short
        get() = label.substringAfterLast(": ").substringBefore(" (").removePrefix("Claude ")
}

@Immutable
@Serializable
data class Command(val name: String = "", val description: String = "", val source: String = "")

@Immutable
@Serializable
data class Agent(
    val id: String = "",
    val name: String = "",
    val models: List<Model> = emptyList(),
    val thinkingLevels: List<String> = emptyList(),
    val commands: List<Command> = emptyList(),
    val defaultModel: Model? = null,
    val problem: String? = null,
    /** By the user, who can remove it again. */
    val added: Boolean = false,
)

/** The pull request of a branch. */
@Immutable
@Serializable
data class PullRequest(
    val number: Long = 0, val title: String = "", val url: String = "",
    /** `open`, `draft`, `merged` or `closed`. */
    val state: String = "",
    val base: String = "", val head: String = "", val additions: Int = 0, val deletions: Int = 0,
    val checks: List<Check> = emptyList(), val failed: Int = 0, val running: Int = 0,
    /** `approved`, `changes`, `waiting` or `none`. */
    val review: String = "",
    val comments: List<Comment> = emptyList(), val earlier: Int = 0,
    /** Why it cannot be merged. */
    val blocks: String? = null,
    val conflicts: Boolean = false,
) {
    val isOpen get() = state == "open" || state == "draft"
    val checksSay get() = listOf("failed", "running", "passed", "skipped").mapNotNull { state ->
        checks.count { it.state == state }.takeIf { it > 0 }?.let { "$it $state" }
    }.joinToString(", ")
    val reviewSays get() = when (review) {
        "approved" -> "Approved"
        "changes" -> "Changes were asked for"
        "waiting" -> "Waiting for a review"
        else -> "No review yet"
    }
}

@Immutable
@Serializable
data class Check(val name: String = "", val of: String? = null, val state: String = "", val url: String? = null)

@Immutable
@Serializable
data class Comment(
    val by: String? = null, val text: String = "", val at: Double? = null, val path: String? = null, val line: Int? = null, val url: String? = null,
)

/** What going back to before a message would do, in words. */
@Immutable
@Serializable
data class Going(val message: String = "", val files: Int = 0, val says: String = "", val stays: String? = null)

@Immutable
@Serializable
data class ShownFile(val path: String = "", val size: Long = 0)

/** How much of a plan is used, from 0 to 1, and when that starts over. */
/** The MCP servers and skills of all agents. `can` are those whose servers can be changed. */
@Serializable
data class Kit(
    val servers: List<ToolServer> = emptyList(), val skills: List<Skill> = emptyList(), val can: List<String> = emptyList(),
    /** Those a skill can be given to. */
    val canSkills: List<String> = emptyList(),
    val problems: Map<String, String> = emptyMap(), val failed: Map<String, String>? = null,
)

/** One of several accounts of an agent. */
@Serializable
data class Account(val id: String = "", val agent: String = "", val name: String = "")

@Serializable
data class ToolServer(val name: String = "", val says: String = "", val agents: List<String> = emptyList())

@Serializable
data class Skill(val name: String = "", val about: String = "", val agents: List<String> = emptyList(), val shared: Boolean = false)

/** The colors of terminals. */
@Immutable
@Serializable
data class TerminalLook(
    val name: String = "", val background: Int = 0, val foreground: Int = 0, val cursor: Int = 0, val selection: Int = 0,
    val ansi: List<Int> = emptyList(),
) {
    /** As good as the core needs to know it. */
    val isDark get() = (background shr 16 and 255) * 299 + (background shr 8 and 255) * 587 + (background and 255) * 114 < 118_000
}

/** The last update of an agent: `running`, `updated`, `current`, `failed` or `by hand`, and that as a sentence. */
@Serializable
data class Update(val agent: String = "", val name: String = "", val state: String = "", val says: String = "")

/** What is left of the plan of an agent, and by limit whether that lasts. */
@Serializable
data class Plan(val agent: String = "", val name: String = "", val left: String? = null, val paces: Map<String, String> = emptyMap())

@Serializable
data class Limit(val name: String = "", val used: Float = 0f, val resetsAt: Long? = null) {
    val startsOver: String? get() {
        val minutes = ((resetsAt ?: return null) - System.currentTimeMillis()).coerceAtLeast(0) / 60_000
        val (count, unit) = when {
            minutes < 60 -> minutes.coerceAtLeast(1) to "minute"
            minutes < 2880 -> (minutes + 30) / 60 to "hour"
            else -> (minutes + 720) / 1440 to "day"
        }
        return "Starts over in $count $unit${if (count == 1L) "" else "s"}"
    }
}

@Serializable
data class Dialog(
    val id: String = "",
    val method: String = "",
    val title: String = "",
    val message: String = "",
    val options: List<String> = emptyList(),
    val prefill: String = "",
)

@Serializable
data class Usage(val used: Long? = null, val size: Long? = null, val cost: Double? = null) {
    val share get() = if (used != null && size != null && size > 0) (used.toFloat() / size).coerceAtMost(1f) else null
}

@Serializable
data class Totals(val files: Int = 0, val additions: Int = 0, val deletions: Int = 0)

@Serializable
data class Queued(val id: String = "", val text: String = "", val attachments: Int = 0)

@Serializable
data class Worktree(val branch: String? = null, val project: String = "")

@Immutable
@Serializable
data class Meta(
    val cwd: String? = null,
    val name: String? = null,
    val preview: String? = null,
    val model: Model? = null,
    val thinkingLevel: String? = null,
    /** Those its model has, once the agent has said so. */
    val thinkingLevels: List<String>? = null,
    val busy: Boolean = false,
    val note: String? = null,
    val dialog: Dialog? = null,
    val attached: Boolean = false,
    val agent: String = "pi",
    val access: String? = null,
    /** Of its agent, if not the usual one. */
    val account: String? = null,
    val usage: Usage? = null,
    /** Of the plan of its agent; empty if that does not say. */
    val limits: List<Limit> = emptyList(),
    /** By the id of a prompt that was said in several ways: which of how many. */
    val versions: Map<String, List<Int>>? = null,
    val carriedFrom: String? = null,
    val changes: Totals? = null,
    val queue: List<Queued> = emptyList(),
    val worktree: Worktree? = null,
    /** Its agent is told what happens to the pull request. */
    val watchesPull: Boolean = false,
    val problem: Problem? = null,
) {
    val folder get() = worktree?.project?.ifEmpty { null } ?: cwd ?: ""
}

@Immutable
@Serializable
data class Block(
    @SerialName("k") val kind: String,
    val text: String = "",
    /** `[start, end, letters, link]` */
    val spans: List<List<JsonElement>> = emptyList(),
    val level: Int = 0,
    val depth: Int = 0,
    val marker: String = "",
    val language: String = "",
    /** `[start, end, letter]` */
    val tokens: List<List<JsonElement>> = emptyList(),
    val rows: List<List<Block>> = emptyList(),
    /** A picture on the Mac that the reply shows. */
    val file: Attached? = null,
    /** Of a sound there. */
    val path: String = "",
)

@Immutable
@Serializable
data class Attached(
    val name: String = "",
    val mime: String = "",
    val blob: String = "",
    val isText: Boolean = false,
    val data: String = "",
)

@Immutable
@Serializable
data class Message(
    val id: String,
    val role: String,
    val text: String = "",
    val thinking: String = "",
    val streaming: Boolean = false,
    val blocks: List<Block> = emptyList(),
    val files: List<Attached> = emptyList(),
    val tool: String? = null,
    val path: String? = null,
    val command: String? = null,
    val diff: String = "",
    val result: String = "",
    val added: Int = 0,
    val removed: Int = 0,
    /** A tool that made a picture: an answer of its own. */
    val made: Boolean = false,
    /** Who said it, in a chat that went from one agent to another. */
    val agent: String? = null,
    /** Files that a tool put here for the user. */
    val shows: List<ShownFile> = emptyList(),
    /** A tool that has other agents do something. */
    val starts: Boolean = false,
    /** What Tive told the agent by itself, in one line. */
    val notice: String? = null,
) {
    /** Work on the way to an answer, rather than something said. */
    val isActivity get() = (role == "tool" && !made && shows.isEmpty()) || (role == "assistant" && text.isBlank())
}

@Immutable
@Serializable
data class DiffLine(
    val kind: String,
    val number: Int = 0,
    val text: String = "",
    val tokens: List<List<JsonElement>> = emptyList(),
)

@Immutable
@Serializable
data class ChangedFile(
    val path: String = "",
    val oldPath: String? = null,
    val status: String = "",
    val additions: Int = 0,
    val deletions: Int = 0,
    val binary: Boolean = false,
    /** Chosen for the next commit: `all` of it, or `some`. */
    val staged: String? = null,
)

@Immutable
@Serializable
data class Standing(
    val isRepo: Boolean = false,
    val branch: String? = null,
    val upstream: String? = null,
    val defaultBranch: String? = null,
    val remote: String? = null,
    val ahead: Int = 0,
    val ownCommits: Int = 0,
    val files: List<ChangedFile> = emptyList(),
    /** How many files are chosen for the next commit. */
    val staged: Int = 0,
    /** What git is in the middle of, such as a merge. */
    val unfinished: String? = null,
) {
    val conflicts get() = files.count { it.status == "conflict" }
}

@Immutable
@Serializable
data class Commit(
    val id: String = "", val short: String = "", val title: String = "", val by: String = "", val email: String = "",
    val at: Double = 0.0, val pushed: Boolean? = null, val branch: String = "",
)

/** What was committed, and what was put aside. */
@Immutable
@Serializable
data class Past(val commits: List<Commit> = emptyList(), val stashes: List<Commit> = emptyList(), val more: Boolean = false)

@Immutable
@Serializable
data class Schedule(
    val id: String = "",
    val name: String = "",
    val prompt: String = "",
    val cron: String = "",
    val cadenceLabel: String = "",
    val cwd: String? = null,
    val enabled: Boolean = true,
    val nextRunAt: Double? = null,
    val lastRunAt: Double? = null,
    val lastStatus: String? = null,
    val lastSid: String? = null,
)

@Serializable
data class Started(
    val id: String = "", val kind: String = "", val title: String = "", val detail: String = "",
    /** working, waiting for an answer, done or failed. */
    val state: String = "", val agent: String = "", val branch: String? = null,
    /** Of an agent: a sentence about it, what it asks, since when it works, and the pictures it made. */
    val name: String = "", val verb: String = "", val about: String = "",
    val dialog: Dialog? = null, val since: Long = 0, val made: List<String> = emptyList(),
    /** It did the same as others in a copy, so what it did can be kept; and how much that is. */
    val keeps: Boolean = false, val changes: Totals? = null,
) {
    val runs get() = state == "working" || state == "waiting"
    val isChat get() = kind == "chat"
}

/** A page in the computer's own browser, which agents use. */
@Immutable
@Serializable
data class LivePage(
    val id: String = "", val address: String = "", val title: String = "", val loading: Boolean = false,
    val problem: String? = null, val back: Boolean = false,
)

/** A view of a plugin that is open, whether someone looks at it or not. */
@Immutable
@Serializable
data class PluginView(
    val id: String = "", val plugin: String = "", val title: String = "", val state: String = "", val note: String = "",
    val folder: String = "", val by: String? = null, val problem: String? = null,
)

@Immutable
@Serializable
data class PluginKind(val name: String = "", val title: String = "", val icon: String = "", val hidden: Boolean = false)

@Immutable
@Serializable
data class Plugin(
    val id: String = "", val name: String = "", val description: String = "", val icon: String = "", val by: String = "",
    /** `on`, `off`, `new` until the user allows it, or `broken`. */
    val state: String = "",
    val folder: String? = null, val project: String? = null, val problem: String? = null, val views: List<PluginKind> = emptyList(),
    /** What it may do: in words, and as it goes back with the user's yes. */
    val asks: String = "It can do all that you can.", val may: JsonElement? = null,
    /** Where it was got, if not from Tive, and whether there is something newer there. */
    val from: String? = null, val newer: Boolean = false,
)

/** What such a page looks like now, and the size it has for itself. */
class Sight(val page: String, val image: androidx.compose.ui.graphics.ImageBitmap, val width: Float, val height: Float)

/** The chat that started the open one. */
@Immutable
@Serializable
data class Parent(val sid: String = "", val title: String = "")

/** Why the last turn ended early, and what can be done. */
@Immutable
@Serializable
data class Problem(val title: String = "", val advice: String = "", val detail: String = "")

@Immutable
@Serializable
data class Shell(
    val id: String = "", val folder: String = "", val number: Int = 1, val name: String? = null, val job: Job? = null,
    /** What the program in it calls itself, and whether it rang and nobody typed there since. */
    val title: String? = null, val rang: Boolean = false,
    /** Where its shell is, if that is not where it began. */
    val at: String? = null, val ports: List<Int> = emptyList(),
) {
    val label get() = (if (rang) "• " else "") + ports.take(2).joinToString("") { ":$it " } + (name ?: title ?: at?.trimEnd('/')?.substringAfterLast('/') ?: if (number == 1) "Terminal" else "Terminal $number")

    /** A command, unlike a shell, can be over while its terminal still shows it. */
    @Immutable
    @Serializable
    data class Job(@SerialName("has_ended") val hasEnded: Boolean = false)
}

/** What a terminal shows. A run is `[line, column, text, color, looks]`, a fill `[line, from, to, color]`. */
@Immutable
@Serializable
data class Screen(
    val terminal: String = "",
    val columns: Int = 0,
    val lines: Int = 0,
    val cursor: List<Int>? = null,
    val runs: List<List<JsonElement>> = emptyList(),
    val fills: List<List<Int>> = emptyList(),
    /** Where what is picked starts and ends, each `[line, column]`, which can be out of sight. */
    val picked: List<List<Int>>? = null,
    /** How many lines it is scrolled back, and how many there are. */
    val back: Int = 0,
    val kept: Int = 0,
    /** A program has all of the screen, and nothing is kept of it. */
    val full: Boolean = false,
)

/** One in the row above the keyboard. See `keys.rs`. */
@Immutable
@Serializable
data class BarKey(
    val id: String = "", val name: String = "", val sign: String = "", val key: String = "", val text: String = "",
    val control: Boolean = false, val alt: Boolean = false, val shift: Boolean = false, val kind: String = "",
    val repeats: Boolean = false, val own: Boolean = false,
)

@Immutable
@Serializable
data class KeyBar(
    val shown: List<BarKey> = emptyList(), val others: List<BarKey> = emptyList(), val signs: Boolean = false,
    val speed: Int = 1, val wait: Long = 420, val every: Long = 60, val isUsual: Boolean = true,
)

/** What is at a place in a terminal and leads somewhere: an address, or a file. */
@Serializable
data class Lead(val shown: String = "", val to: String? = null, val file: String? = null, val line: Int? = null)

@Immutable
@Serializable
data class Folder(val name: String = "", val path: String = "")

/** The folders in a folder of the computer, for one to work in to be found. */
@Immutable
@Serializable
data class Listing(val path: String? = null, val up: String? = null, val folders: List<Folder> = emptyList(), val problem: String? = null)

@Immutable
@Serializable
data class Entry(val name: String = "", val isDir: Boolean = false, val ignored: Boolean = false)

/** A file to look at: text, a picture, or why there is neither. */
@Immutable
@Serializable
data class Opened(
    val path: String = "",
    val problem: String? = null,
    val modified: Long = 0,
    val text: String? = null,
    /** `[text, tokens]` */
    val lines: List<JsonElement> = emptyList(),
    /** The same as a page, if it is written to be read as one. */
    val blocks: List<Block> = emptyList(),
    val data: String? = null,
    val size: Long = 0,
)

@Serializable
data class Server(val port: Int = 0, val name: String = "", val ours: Boolean = false)

@Immutable
@Serializable
data class Found(val sid: String = "", val snippet: String = "")

private val PREAMBLE = listOf(
    "hey", "hi", "ok", "okay", "cool", "so", "please", "pls", "can you", "can u", "can we", "could you", "could we",
    "lets", "let's", "i want to", "i want you to", "i need to", "we need to", "help me",
)

/** "hey can you please fix the tests" is about fixing the tests, as in the Mac app. */
fun tidyTitle(title: String): String {
    val link = title.removePrefix("https://").removePrefix("http://")
    if (link != title) return link.removePrefix("www.")
    var rest = title.trim()
    while (true) {
        val words = PREAMBLE.firstOrNull {
            rest.startsWith(it, ignoreCase = true) && rest.getOrNull(it.length)?.let { c -> c == ' ' || c == ',' } == true
        } ?: break
        rest = rest.drop(words.length).trimStart(' ', ',')
    }
    if (rest.split(' ').count { it.isNotBlank() } < 2) rest = title.trim()
    return rest.replaceFirstChar { it.uppercase() }
}

/** Folders that tools make for one-off chats belong together. */
fun projectName(path: String) =
    if (path.isEmpty() || "/." in path || "\\." in path) "Scratch" else path.trimEnd('/', '\\').substringAfterLast('/').substringAfterLast('\\')

fun ago(mtime: Double): String {
    val minutes = (System.currentTimeMillis() - mtime.toLong()) / 60_000
    return when {
        minutes <= 0 -> "now"
        minutes < 60 -> "${minutes}m"
        minutes < 1440 -> "${minutes / 60}h"
        minutes < 10080 -> "${minutes / 1440}d"
        else -> "${minutes / 10080}w"
    }
}

/** One thing that is open in the project: the chat, a tool, a terminal, a view, a page or another chat. */
@Immutable
@Serializable
data class OpenBlock(
    /** As a layout calls it; `live:`, `sid:` and `quiet:`, which has nothing to see, are in none. */
    val id: String = "", val kind: String = "", val title: String = "", val icon: String = "",
    val state: String = "", val rang: Boolean = false, val floats: Boolean = false, val fills: Boolean = false,
    /** Of a web page, if the computer says it. */
    val address: String? = null,
) {
    val key get() = id.substringAfter(':')
}

/** An agent of the registry. `runs` is the command that runs it, unless it needs something first. */
@Serializable
data class ListedAgent(
    val id: String = "", val name: String = "", val about: String = "", val license: String? = null, val site: String? = null,
    val runs: String? = null, val needs: String? = null, val added: Boolean = false, val newer: Boolean = false, val entry: JsonElement? = null,
)

@Immutable
@Serializable
data class OpenTab(val name: String = "", val blocks: List<OpenBlock> = emptyList())

/** What is open in the project, tab by tab as on a computer, and what is in no tab. */
@Immutable
@Serializable
data class OpenNow(
    val active: Int = 0, val tabs: List<OpenTab> = emptyList(), val loose: List<OpenBlock> = emptyList(),
    /** The computer keeps layouts, so they can be changed from here. */
    val arranges: Boolean = false,
) {
    val all get() = tabs.flatMap { it.blocks } + loose
}

/** A tab that was kept to be used again, and the commands it starts. */
@Immutable
@Serializable
data class SavedTab(val name: String = "", val runs: List<String> = emptyList())

/** Offered with the toast that says `text`. */
class Undo(val text: String, val act: () -> Unit)
