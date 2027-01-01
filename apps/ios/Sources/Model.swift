import UIKit

struct Computer: Identifiable, Equatable {
    let id: String, name: String

    init(_ j: J) { id = j["id"].str; name = j["name"].str }
}

/// One that is not looked at, with the chats there that need the user, work, or have news.
struct OtherComputer: Identifiable, Equatable {
    let id: String, name: String, connected: Bool, sessions: [Session], roster: [[String]]

    init(_ j: J) {
        id = j["id"].str; name = j["name"].str; connected = j["connected"].flag; sessions = j["sessions"].list.map(Session.init)
        roster = j["roster"].list.map { $0.list.map(\.str) }
    }
}

struct Session: Identifiable, Equatable {
    var sid: String, name: String?, preview: String?, mtime: Double, cwd: String?, busy: Bool, blocked: Bool
    var activity: String, agent: String, pinned: Bool, archived: Bool, project: String?, worktree: String?
    /// Something was said in it that nobody read, on any device; it makes no noise; it is put away until later.
    var unread: Bool, muted: Bool, later: Later?
    /// The chat above it in the list, which started it.
    var by: String?
    /// How many agents work for it right now.
    var helpers: Int
    /// What it asks, when it waits for the user.
    var dialog: Dialog?
    /// Since when it works, in milliseconds, how it ended in a few words, and what it changed.
    var since: Double, outcome: String, changes: Totals?

    /// Worked out once, as lists ask for it again and again.
    let title: String
    var id: String { sid }
    var folder: String { project ?? cwd ?? "" }
    var isDraft: Bool { name == nil && preview == nil }

    init(_ j: J) {
        sid = j["sid"].str; name = j["name"].text; preview = j["preview"].text; mtime = j["mtime"].number ?? 0
        cwd = j["cwd"].text; busy = j["busy"].flag; blocked = j["blocked"].flag; activity = j["activity"].str
        agent = j["agent"].text ?? "pi"; pinned = j["pinned"].flag; archived = j["archived"].flag
        project = j["project"].text; worktree = j["worktree"].text; by = j["by"].text; helpers = j["helpers"].int
        unread = j["unread"].flag; muted = j["muted"].flag; later = Later(j["later"])
        dialog = Dialog(j["dialog"]); since = j["since"].number ?? 0; outcome = j["outcome"].str
        let c = j["changes"]
        if c.isThere { changes = Totals(files: c["files"].int, additions: c["additions"].int, deletions: c["deletions"].int) }
        let said = (name ?? preview ?? "").split(whereSeparator: \.isNewline).first { !$0.allSatisfy(\.isWhitespace) }
        title = tidyTitle(said.map(String.init) ?? "New chat")
    }
}

/// One of several accounts of an agent.
struct Account: Identifiable, Equatable { let id: String, agent: String, name: String }

/// One to be used again. What is `{{like this}}` in it is asked for.
struct SavedPrompt: Identifiable, Equatable, Hashable {
    var id = "", name = "", text = ""

    init(text: String) { self.text = text }

    init(_ j: J) { id = j["id"].str; name = j["name"].str; text = j["text"].str }

    var blanks: [String] {
        var seen: [String] = []
        for match in text.matches(of: /\{\{([^{}\n]{1,60})\}\}/) {
            let name = match.1.trimmingCharacters(in: .whitespaces)
            if !seen.contains(name) { seen.append(name) }
        }
        return seen
    }

    func filled(_ words: [String: String]) -> String {
        text.replacing(/\{\{([^{}\n]{1,60})\}\}/) { words[$0.1.trimmingCharacters(in: .whitespaces)] ?? "" }
    }
}

/// Put away until then, or else until it is done.
struct Later: Equatable {
    var until: Date?

    init?(_ j: J) {
        guard j.isThere else { return nil }
        until = j["until"].number.map { Date(timeIntervalSince1970: $0 / 1000) }
    }

    /// Such as "18:00", "Mon 09:00", or that it waits for its agent.
    var says: String { until.map(Self.says) ?? "when done" }

    static func says(_ at: Date) -> String {
        let time = at.formatted(date: .omitted, time: .shortened)
        return Calendar.current.isDateInToday(at) ? time : at.formatted(.dateTime.weekday(.abbreviated)) + " " + time
    }

    /// When a chat may come back.
    static func times(_ now: Date = .now) -> [(String, Date)] {
        let days = Calendar.current, today = days.startOfDay(for: now)
        func at(_ hour: Int, _ day: Date) -> Date { days.date(bySettingHour: hour, minute: 0, second: 0, of: day) ?? day }
        let evening = at(18, today), tomorrow = days.date(byAdding: .day, value: 1, to: today) ?? today
        let monday = days.nextDate(after: now, matching: DateComponents(hour: 9, weekday: 2), matchingPolicy: .nextTime) ?? tomorrow
        // Not an evening that is almost here.
        let tonight = now.addingTimeInterval(3600) < evening ? [("This evening", evening)] : []
        return [("In an hour", now.addingTimeInterval(3600))] + tonight + [("Tomorrow morning", at(9, tomorrow)), ("Next week", monday)]
    }
}

struct Model: Equatable, Identifiable {
    var agent = "pi", provider = "", modelId = "", label = ""
    var id: String { "\(provider)/\(modelId)" }

    /// "Anthropic: Claude Opus 5 (latest)" is just "Opus 5" once chosen.
    var short: String {
        var text = label.components(separatedBy: ": ").last ?? label
        text = text.components(separatedBy: " (").first ?? text
        return text.hasPrefix("Claude ") ? String(text.dropFirst(7)) : text
    }
    var fields: [String: Any] { ["agent": agent, "provider": provider, "modelId": modelId, "label": label] }

    init?(_ j: J) {
        guard j.isThere else { return nil }
        agent = j["agent"].text ?? "pi"; provider = j["provider"].str; modelId = j["modelId"].str; label = j["label"].str
    }
}

struct Command: Equatable, Identifiable {
    let name: String, description: String, source: String
    var id: String { name }
    var isSkill: Bool { name.hasPrefix("skill:") || source == "skill" }
    var brief: String { description.split(whereSeparator: \.isNewline).first.map(String.init) ?? "" }

    init(_ j: J) { name = j["name"].str; description = j["description"].str; source = j["source"].str }
}

struct Agent: Equatable, Identifiable {
    let id: String, name: String, models: [Model], thinkingLevels: [String], commands: [Command], problem: String?
    /// By the user, who can remove it again.
    let added: Bool

    init(_ j: J) {
        id = j["id"].str; name = j["name"].str; models = j["models"].list.compactMap(Model.init)
        thinkingLevels = j["thinkingLevels"].list.map(\.str); commands = j["commands"].list.map(Command.init)
        problem = j["problem"].text; added = j["added"].flag
    }
}

struct Dialog: Equatable {
    let id: String, method: String, title: String, message: String, options: [String], prefill: String

    init?(_ j: J) {
        guard j.isThere else { return nil }
        id = j["id"].str; method = j["method"].str; title = j["title"].str; message = j["message"].str
        options = j["options"].list.map(\.str); prefill = j["prefill"].str
    }
}

struct Usage: Equatable {
    let used: Double?, size: Double?, cost: Double?
    var share: Double? {
        guard let used, let size, size > 0 else { return nil }
        return min(used / size, 1)
    }
}

struct Totals: Equatable { let files: Int, additions: Int, deletions: Int }

/// How much of a plan is used, from 0 to 1, and when that starts over.
/// The last update of an agent: `running`, `updated`, `current`, `failed` or `by hand`, and that as a sentence.
struct Update: Equatable { let agent: String, state: String, says: String }

/// What is left of the plan of an agent, and by limit whether that lasts.
struct Plan: Equatable, Identifiable {
    let agent: String, name: String, left: String?, paces: [String: String]
    var id: String { agent }
}

struct Limit: Equatable {
    let name: String, used: Double, resetsAt: Double?

    var startsOver: String? {
        guard let resetsAt else { return nil }
        let minutes = Int(max(0, resetsAt / 1000 - Date().timeIntervalSince1970) / 60)
        let (count, unit) = minutes < 60 ? (max(1, minutes), "minute") : minutes < 2880 ? ((minutes + 30) / 60, "hour") : ((minutes + 720) / 1440, "day")
        return "Starts over in \(count) \(unit)\(count == 1 ? "" : "s")"
    }
}

struct Queued: Equatable, Identifiable { let id: String, text: String }

struct Meta: Equatable {
    var cwd: String?, name: String?, preview: String?, model: Model?, thinkingLevel: String?, busy = false, note: String?
    var dialog: Dialog?, agent = "pi", access: String?, account: String?, usage: Usage?, carriedFrom: String?, changes: Totals?
    var queue: [Queued] = [], branch: String?, isCopy = false, watchesPull = false, project = ""
    /// Those its model has, once the agent has said so.
    var thinkingLevels: [String]?
    /// Of the plan of its agent; empty if that does not say.
    var limits: [Limit] = []
    /// By the id of a prompt that was said in several ways: which of how many.
    var versions: [String: [Int]] = [:]
    /// Why the last turn ended early: a title, what can be done, what the agent said.
    var problem: [String]?

    var folder: String { project.isEmpty ? cwd ?? "" : project }
    var title: String { tidyTitle(name ?? preview ?? "New chat") }

    init() {}

    init(_ j: J) {
        cwd = j["cwd"].text; name = j["name"].text; preview = j["preview"].text; model = Model(j["model"])
        if j["thinkingLevels"].isThere { thinkingLevels = j["thinkingLevels"].list.map(\.str) }
        thinkingLevel = j["thinkingLevel"].text; busy = j["busy"].flag; note = j["note"].text; dialog = Dialog(j["dialog"])
        agent = j["agent"].text ?? "pi"; access = j["access"].text; account = j["account"].text; carriedFrom = j["carriedFrom"].text
        let u = j["usage"], c = j["changes"], w = j["worktree"]
        versions = (j["versions"].any as? [String: [Int]]) ?? [:]
        limits = j["limits"].list.map { Limit(name: $0["name"].str, used: $0["used"].number ?? 0, resetsAt: $0["resetsAt"].number) }
        if u.isThere { usage = Usage(used: u["used"].number, size: u["size"].number, cost: u["cost"].number) }
        if c.isThere { changes = Totals(files: c["files"].int, additions: c["additions"].int, deletions: c["deletions"].int) }
        queue = j["queue"].list.map { Queued(id: $0["id"].str, text: $0["text"].str) }
        let p = j["problem"]
        if p.isThere { problem = [p["title"].str, p["advice"].str, p["detail"].str] }
        watchesPull = j["watchesPull"].flag
        isCopy = w.isThere; branch = w["branch"].text; project = w["project"].str
    }
}

/// Where something in a text starts and ends, in UTF-16, and what is special there.
struct Span: Equatable { let start: Int, end: Int, style: String, link: String? }

func spans(_ j: J) -> [Span] {
    j.list.map { Span(start: $0[0].int, end: $0[1].int, style: $0[2].str, link: $0[3].text) }
}

struct Block: Equatable {
    /// A picture on the Mac that the reply shows.
    let file: Attached
    let kind: String, text: String, spans: [Span], level: Int, depth: Int, marker: String, language: String
    let tokens: [Span], rows: [[Block]]
    /// Of a sound there.
    let path: String

    init(_ j: J) {
        path = j["path"].str; file = Attached(j["file"]); kind = j["k"].str; text = j["text"].str; spans = Tive.spans(j["spans"]); level = j["level"].int; depth = j["depth"].int
        marker = j["marker"].str; language = j["language"].str; tokens = Tive.spans(j["tokens"])
        rows = j["rows"].list.map { $0.list.map(Block.init) }
    }
}

struct Attached: Equatable {
    let name: String, mime: String, blob: String, isText: Bool, data: String

    /// A picture next to the computer that a message leads to.
    init(picture path: String, of message: String) {
        name = path.split(separator: "/").last.map(String.init) ?? path
        mime = "image/*"; blob = "picture/\(message)/\(path)"; isText = false; data = ""
    }

    init(_ j: J) {
        name = j["name"].str; mime = j["mime"].str; blob = j["blob"].str; isText = j["isText"].flag; data = j["data"].str
    }
}

/// What going back to before a message would do, in words.
struct Going: Equatable {
    let message: String, files: Int, says: String, stays: String?

    init?(_ j: J) {
        if !j.isThere { return nil }
        message = j["message"].str; files = j["files"].int; says = j["says"].str; stays = j["stays"].text
    }
}

struct ShownFile: Equatable { let path: String, size: Int }

struct Message: Equatable, Identifiable {
    let id: String, role: String, text: String, thinking: String, files: [Attached]
    private(set) var streaming: Bool, blocks: [Block]
    let tool: String?, path: String?, command: String?, diff: String, result: String, added: Int, removed: Int

    /// A tool that made a picture: an answer of its own.
    let made: Bool
    /// Who said it, in a chat that went from one agent to another.
    let agent: String?
    /// Files that a tool put here for the user.
    let shows: [ShownFile]
    /// What Tive told the agent by itself, in one line.
    let notice: String?
    /// Work on the way to an answer, rather than something said.
    private(set) var isActivity: Bool

    mutating func write(_ more: [Block], from: Int) {
        blocks = blocks.prefix(from) + more
        (streaming, isActivity) = (true, false)
    }

    init(_ j: J) {
        id = j["id"].str; role = j["role"].str; text = j["text"].str; thinking = j["thinking"].str; streaming = j["streaming"].flag
        blocks = j["blocks"].list.map(Block.init); files = j["files"].list.map(Attached.init); tool = j["tool"].text
        path = j["path"].text; command = j["command"].text; diff = j["diff"].str; result = j["result"].str
        added = j["added"].int; removed = j["removed"].int
        agent = j["agent"].text
        shows = j["shows"].list.map { ShownFile(path: $0["path"].str, size: $0["size"].int) }
        made = j["made"].flag; notice = j["notice"].text
        isActivity = (role == "tool" && !made && shows.isEmpty) || (role == "assistant" && text.allSatisfy(\.isWhitespace))
    }
}

struct DiffLine {
    let kind: String, number: Int, text: String, tokens: [Span]

    init(_ j: J) { kind = j["kind"].str; number = j["number"].int; text = j["text"].str; tokens = spans(j["tokens"]) }
}

struct ChangedFile: Equatable, Identifiable {
    let path: String, oldPath: String?, status: String, additions: Int, deletions: Int, binary: Bool
    /// Chosen for the next commit: `all` of it, or `some`.
    var staged: String?
    var id: String { path }

    init(_ j: J) {
        path = j["path"].str; oldPath = j["oldPath"].text; status = j["status"].str; additions = j["additions"].int
        deletions = j["deletions"].int; binary = j["binary"].flag; staged = j["staged"].text
    }
}

/// The pull request of a branch.
struct PullRequest: Equatable {
    /// `state`: open, draft, merged or closed. `review`: approved, changes, waiting or none.
    let number: Int, title: String, url: String, state: String, base: String, head: String, additions: Int, deletions: Int
    let checks: [Check], failed: Int, running: Int, review: String, comments: [Comment], earlier: Int
    /// Why it cannot be merged.
    let blocks: String?, conflicts: Bool

    struct Check: Equatable { let name: String, of: String?, state: String, url: String? }
    struct Comment: Equatable { let by: String, text: String, at: Double?, path: String?, line: Int?, url: String? }

    init?(_ j: J) {
        if !j.isThere { return nil }
        number = j["number"].int; title = j["title"].str; url = j["url"].str; state = j["state"].str; base = j["base"].str
        head = j["head"].str; additions = j["additions"].int; deletions = j["deletions"].int
        checks = j["checks"].list.map { Check(name: $0["name"].str, of: $0["of"].text, state: $0["state"].str, url: $0["url"].text) }
        failed = j["failed"].int; running = j["running"].int; review = j["review"].str; earlier = j["earlier"].int
        comments = j["comments"].list.map {
            Comment(by: $0["by"].str, text: $0["text"].str, at: $0["at"].number, path: $0["path"].text, line: $0["line"].number.map(Int.init), url: $0["url"].text)
        }
        blocks = j["blocks"].text; conflicts = j["conflicts"].flag
    }

    var isOpen: Bool { state == "open" || state == "draft" }

    var checksSay: String {
        ["failed", "running", "passed", "skipped"].compactMap { state in
            let count = checks.count { $0.state == state }
            return count == 0 ? nil : "\(count) \(state)"
        }.joined(separator: ", ")
    }

    var reviewSays: String {
        ["approved": "Approved", "changes": "Changes were asked for", "waiting": "Waiting for a review"][review] ?? "No review yet"
    }
}

struct Standing {
    let isRepo: Bool, branch: String?, upstream: String?, defaultBranch: String?, remote: String?, ahead: Int, ownCommits: Int
    let files: [ChangedFile]
    /// How many files are chosen for the next commit, and what git is in the middle of.
    let staged: Int, unfinished: String?
    var conflicts: Int { files.count { $0.status == "conflict" } }

    init(_ j: J) {
        staged = j["staged"].int; unfinished = j["unfinished"].text
        isRepo = j["isRepo"].flag; branch = j["branch"].text; upstream = j["upstream"].text; defaultBranch = j["defaultBranch"].text
        remote = j["remote"].text; ahead = j["ahead"].int; ownCommits = j["ownCommits"].int; files = j["files"].list.map(ChangedFile.init)
    }
}

/// A commit, or changes that were put aside.
struct Commit: Identifiable, Equatable {
    let id: String, short: String, title: String, by: String, email: String, at: Double, waits: Bool, branch: String

    init(_ j: J) {
        id = j["id"].str; short = j["short"].str; title = j["title"].str; by = j["by"].str; email = j["email"].str; at = j["at"].number ?? 0
        waits = j["pushed"].any as? Bool == false; branch = j["branch"].str
    }
}

struct Past { var commits: [Commit], stashes: [Commit], more: Bool }

struct Schedule: Identifiable, Equatable {
    var id = "", name = "", prompt = "", cron = "", cadenceLabel = "", cwd: String?, enabled = true
    var nextRunAt: Double?, lastRunAt: Double?, lastStatus: String?, lastSid: String?

    init(cwd: String) { self.cwd = cwd }

    init(_ j: J) {
        id = j["id"].str; name = j["name"].str; prompt = j["prompt"].str; cron = j["cron"].str; cadenceLabel = j["cadenceLabel"].str
        cwd = j["cwd"].text; enabled = j["enabled"].isThere ? j["enabled"].flag : true; nextRunAt = j["nextRunAt"].number
        lastRunAt = j["lastRunAt"].number; lastStatus = j["lastStatus"].text; lastSid = j["lastSid"].text
    }
}

struct Shell: Identifiable, Equatable {
    /// `isOver`: a command, unlike a shell, can end while its terminal still shows it.
    let id: String, folder: String, number: Int, name: String?, isOver: Bool
    /// What the program in it calls itself, and whether it rang and nobody typed there since.
    let called: String?, rang: Bool, ports: [Int]
    var title: String { (rang ? "• " : "") + ports.prefix(2).map { ":\($0) " }.joined() + (name ?? called ?? (number == 1 ? "Terminal" : "Terminal \(number)")) }

    init(_ j: J) { id = j["id"].str; folder = j["folder"].str; number = j["number"].int; name = j["name"].text; isOver = j["job"]["has_ended"].flag; called = j["title"].text ?? j["at"].text.map { ($0 as NSString).lastPathComponent }; rang = j["rang"].flag; ports = j["ports"].list.map(\.int) }
}

/// Something the agent of the open chat started.
/// Something that was started from the open chat, an agent or a command.
struct Started: Identifiable, Equatable {
    /// `state`: working, waiting for an answer, done or failed.
    let id: String, title: String, detail: String, state: String, agent: String, branch: String?, isChat: Bool, isPage: Bool, isView: Bool
    /// Of an agent: a sentence about it, what it asks, since when it works, and the pictures it made.
    let name: String, verb: String, about: String, dialog: Dialog?, since: Double, made: [String]
    /// It did the same as others in a copy, so what it did can be kept; and how much that is.
    let keeps: Bool, added: Int, removed: Int
    var runs: Bool { state == "working" || state == "waiting" }

    init(_ j: J) {
        id = j["id"].str; title = j["title"].str; detail = j["detail"].str; state = j["state"].str
        name = j["name"].str; verb = j["verb"].str; about = j["about"].str; dialog = Dialog(j["dialog"])
        since = j["since"].number ?? 0; made = j["made"].list.map(\.str)
        agent = j["agent"].str; branch = j["branch"].text; isChat = j["kind"].str == "chat"; isPage = j["kind"].str == "page"
        isView = j["kind"].str == "view"
        keeps = j["keeps"].flag; added = j["changes"]["additions"].int; removed = j["changes"]["deletions"].int
    }
}

/// A view of a plugin that is open, whether someone looks at it or not.
struct PluginView: Identifiable, Equatable {
    let id: String, plugin: String, title: String, state: String, folder: String, by: String?, problem: String?

    init(_ j: J) {
        id = j["id"].str; plugin = j["plugin"].str; title = j["title"].str; state = j["state"].str
        folder = j["folder"].str; by = j["by"].text; problem = j["problem"].text
    }
}

struct Plugin: Identifiable {
    struct Kind { let name: String, title: String, icon: String, hidden: Bool }
    /// `state`: `on`, `off`, `new` until the user allows it, or `broken`.
    let id: String, name: String, description: String, icon: String, by: String, state: String, folder: String?, project: String?, problem: String?, views: [Kind]
    /// What it may do: in words, and as it goes back with the user's yes.
    let asks: String, may: [String]?
    /// Where it was got, if not from Tive, and whether there is something newer there.
    let from: String?, newer: Bool

    init(_ j: J) {
        from = j["from"].text; newer = j["newer"].flag
        id = j["id"].str; name = j["name"].str; description = j["description"].str; icon = j["icon"].str; by = j["by"].str; state = j["state"].str
        folder = j["folder"].text; project = j["project"].text; problem = j["problem"].text
        views = j["views"].list.map { Kind(name: $0["name"].str, title: $0["title"].str, icon: $0["icon"].str, hidden: $0["hidden"].flag) }
        asks = j["asks"].text ?? "It can do all that you can."
        may = (j["may"].any as? [Any])?.compactMap { $0 as? String }
    }

    /// What the user is asked before anything of it runs.
    var question: String { "\(asks)\(by.isEmpty ? "" : " By \(by).") \(description)" }

    var allowed: [String: Any] {
        var yes: [String: Any] = ["plugin": id, "allowed": true]
        if let may { yes["may"] = may }
        return yes
    }
}

/// A page in the computer's own browser, which agents use.
struct LivePage: Identifiable, Equatable {
    let id: String, address: String, title: String, loading: Bool, problem: String?, back: Bool

    init(_ j: J) {
        id = j["id"].str; address = j["address"].str; title = j["title"].str
        loading = j["loading"].flag; problem = j["problem"].text; back = j["back"].flag
    }
}

/// What such a page looks like now, and the size it has for itself.
struct Sight { let page: String, image: UIImage, size: CGSize }

/// An agent of the registry. `runs` is the command that runs it, unless it needs something first.
struct ListedAgent: Identifiable {
    let id: String, name: String, about: String, license: String?, site: String?, runs: String?, needs: String?, added: Bool, newer: Bool, entry: Any?

    init(_ j: J) {
        id = j["id"].str; name = j["name"].str; about = j["about"].str; license = j["license"].text; site = j["site"].text; runs = j["runs"].text
        needs = j["needs"].text; added = j["added"].flag; newer = j["newer"].flag; entry = j["entry"].any
    }
}

/// One thing that is open in the project: the chat, a tool, a terminal, a view, a page or another chat.
struct OpenBlock: Identifiable, Equatable {
    /// As a layout calls it; `live:` and `sid:` are in none.
    let id: String, kind: String, title: String, icon: String, state: String, rang: Bool, floats: Bool, fills: Bool
    /// Of a web page, if the computer says it.
    let address: String
    var key: String { id.firstIndex(of: ":").map { String(id[id.index(after: $0)...]) } ?? id }

    init(_ j: J) {
        id = j["id"].str; kind = j["kind"].str; title = j["title"].str; icon = j["icon"].str; state = j["state"].str
        rang = j["rang"].flag; floats = j["floats"].flag; fills = j["fills"].flag; address = j["address"].str
    }
}

/// What is open in the project, tab by tab as on a computer, and what is in no tab.
struct OpenNow: Equatable {
    struct Tab: Equatable { let name: String, blocks: [OpenBlock] }
    var active = 0, tabs: [Tab] = [], loose: [OpenBlock] = []
    /// The computer keeps layouts, so they can be changed from here.
    var arranges = false
    var all: [OpenBlock] { tabs.flatMap(\.blocks) + loose }

    init() {}

    init(_ j: J) {
        active = j["active"].int; loose = j["loose"].list.map(OpenBlock.init); arranges = j["arranges"].flag
        tabs = j["tabs"].list.map { Tab(name: $0["name"].str, blocks: $0["blocks"].list.map(OpenBlock.init)) }
    }
}

/// A tab that was kept to be used again, and the commands it starts.
struct SavedTab: Equatable { let name: String, runs: [String] }

/// The chat that started the open one.
struct Parent: Equatable {
    let sid: String, title: String

    init?(_ j: J) {
        guard let sid = j["sid"].text else { return nil }
        (self.sid, title) = (sid, j["title"].str)
    }
}

/// What a terminal shows.
struct Screen {
    struct Run { let line: Int, column: Int, text: String, ink: Int, looks: Int }
    struct Fill { let line: Int, from: Int, to: Int, ink: Int }

    /// A place in it, which can be out of sight.
    struct Cell: Equatable { let line: Int, column: Int }

    let terminal: String, runs: [Run], fills: [Fill], cursor: (line: Int, column: Int, shape: Int)?
    let picked: (first: Cell, last: Cell)?
    /// How many lines it is scrolled back.
    let back: Int

    init(_ j: J) {
        terminal = j["terminal"].str
        runs = j["runs"].list.map { Run(line: $0[0].int, column: $0[1].int, text: $0[2].str, ink: $0[3].int, looks: $0[4].int) }
        fills = j["fills"].list.map { Fill(line: $0[0].int, from: $0[1].int, to: $0[2].int, ink: $0[3].int) }
        let c = j["cursor"]
        cursor = c.isThere ? (c[0].int, c[1].int, c[2].int) : nil
        let p = j["picked"]
        picked = p.isThere ? (Cell(line: p[0][0].int, column: p[0][1].int), Cell(line: p[1][0].int, column: p[1][1].int)) : nil
        back = j["back"].int
    }
}

/// One in the row above the keyboard. See `keys.rs`.
struct BarKey: Identifiable, Equatable {
    var id = "", name = "", sign = "", key = "", text = "", control = false, alt = false, shift = false, kind = "", repeats = false, own = false

    init() {}

    init(_ j: J) {
        id = j["id"].str; name = j["name"].str; sign = j["sign"].str; key = j["key"].str; text = j["text"].str; kind = j["kind"].str
        control = j["control"].flag; alt = j["alt"].flag; shift = j["shift"].flag; repeats = j["repeats"].flag; own = j["own"].flag
    }
}

struct KeyBar {
    let shown: [BarKey], others: [BarKey], signs: Bool, speed: Int, wait: Double, every: Double, isUsual: Bool

    init(_ j: J) {
        shown = j["shown"].list.map(BarKey.init); others = j["others"].list.map(BarKey.init); signs = j["signs"].flag; speed = j["speed"].int
        wait = Double(j["wait"].int) / 1000; every = Double(j["every"].int) / 1000; isUsual = j["isUsual"].flag
    }
}

/// The folders in a folder of the computer, for one to work in to be found.
struct Listing: Equatable {
    struct Folder: Equatable { let name: String, path: String }
    let path: String, up: String?, folders: [Folder]
}

struct Entry: Equatable { let name: String, isDir: Bool, ignored: Bool }

/// A file to look at: text, a picture, or why there is neither.
struct Opened {
    struct Line { let text: String, tokens: [Span] }

    var path: String, problem: String?, modified = 0, text: String?, lines: [Line] = [], blocks: [Block] = [], data: String?, size = 0

    init(path: String) { self.path = path }

    init(_ j: J) {
        path = j["path"].str; problem = j["problem"].text; modified = j["modified"].int; text = j["text"].text
        lines = j["lines"].list.map { Line(text: $0[0].str, tokens: spans($0[1])) }; data = j["data"].text; size = j["size"].int
        blocks = j["blocks"].list.map(Block.init)
    }
}

struct Server: Identifiable { let port: Int, name: String, ours: Bool; var id: Int { port } }

struct Found { let sid: String, snippet: String }

/// What waits to be sent with a message.
struct Outgoing: Identifiable { let id = UUID(), name: String, mime: String, data: String, isText: Bool, preview: Data? }
