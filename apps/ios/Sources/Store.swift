import SwiftUI
import UIKit
import WidgetKit

/// Text for the message of a chat, which may not be open yet: that one, or any but the one that was.
struct Handed: Equatable {
    let text: String, to: String?, before: String?
    func isFor(_ open: String) -> Bool { to.map { $0 == open } ?? (open != before) }
}

struct Offer: Equatable { let id = UUID(), text: String }

/// What a chat has to say for itself, most urgent first.
enum Mark: Int { case blocked, working, unseen }

/// Everything on screen, kept by what the core tells. Only touched on the main thread.
@Observable final class Store {
    private(set) var computers: [Computer] = []
    private(set) var current: String?
    private(set) var connected = false

    /// What is on screen may be old, and something newer is on its way.
    private(set) var behind = false

    /// Why this phone was turned away, until something else is tried.
    private(set) var refused: String?
    /// The computers that are not looked at, and what needs the user there.
    private(set) var others: [OtherComputer] = []
    /// Who needs the user, works, is done or was put away, by id.
    private(set) var roster: [[String]] = []
    private(set) var accounts: [Account] = []
    /// The agents that can have more than one.
    private(set) var withAccounts = ["claude", "codex"]
    private(set) var agents: [Agent] = []
    private(set) var defaultCwd = ""
    private(set) var sessions: [Session] = []
    private(set) var schedules: [Schedule] = []
    private(set) var prompts: [SavedPrompt] = []
    /// Open ones of the project; nil while they are asked for.
    var issues: [Issue]?
    private(set) var issuesProblem: String?
    /// Nil until it was asked for.
    private(set) var kit: Kit?
    private(set) var updates: [Update] = []
    private(set) var plans: [Plan] = []
    /// What all chats cost in the last 30 days, in dollars.
    private(set) var month = 0.0
    /// On changed lines of the open chat, until they are sent to the agent.
    private(set) var comments: [LineComment] = []
    /// What is said while the agent works reaches it at once. The same on all devices.
    var steers = true
    /// What all devices tell, and from when to when they tell nothing, in minutes after midnight.
    private(set) var tellsNeeds = true
    /// Which devices tell of it: all, computers, phones or none.
    private(set) var doneOn = "all"
    private(set) var needsOn = "all"
    private(set) var tellsDone = true
    private(set) var oneDevice = true
    private(set) var quiet: [Int]?
    /// The colors of terminals in the dark and in the light, if not the usual ones; and all there are, once asked for.
    private(set) var lookDark: Look?
    private(set) var lookLight: Look?
    private(set) var looks: [Look]?

    private(set) var open: String?
    private(set) var loading = false
    private(set) var meta = Meta()
    /// Said here, and not confirmed by the computer yet.
    private(set) var unsent = 0
    /// A new chat was asked for, and has no id yet.
    @ObservationIgnored private var creating = false
    /// Agents that could be added; nil until they were asked for.
    private(set) var registry: [ListedAgent]?
    private(set) var registryProblem: String?
    private(set) var messages: [Message] = []
    private(set) var earlier = 0

    /// Chats that finished while nobody was looking.
    var unseen: Set<String> = []
    private(set) var pictures: [String: String] = [:]
    @ObservationIgnored private var asked: Set<String> = []
    @ObservationIgnored private var knowsComputers = false

    /// How often a notification led to a chat, which is then what should be on screen.
    private(set) var called = 0
    /// The widget was tapped, which opens all agents.
    var wantsAgents = false
    var toast: String?
    /// Text of another app, for the message of the chat that was chosen for it.
    var handed: Handed?
    /// The folder being looked into for a new chat. What went wrong leaves it as it was.
    var listing: Listing?
    var listingProblem: String?
    /// What can be undone, for as long as `toast` still says it.
    var undo: (text: String, act: () -> Void)?
    /// Nil until the computer was asked.
    private(set) var speech: Speech?
    @ObservationIgnored private(set) lazy var voice = Voice(self)
    let aloud = Aloud()
    let songs = Songs()
    /// What the message box does with what is in it.
    @ObservationIgnored var sendDraft: () -> Void = {}
    /// The same, but when the agent is done, or at once.
    @ObservationIgnored var sendDraftAs: (Bool) -> Void = { _ in }

    /// What a program in the terminal wants on the clipboard.
    var offered: Offer?
    var questions: [Question] = []
    private(set) var files: (query: String, paths: [String]) = ("", [])
    private(set) var found: (query: String, chats: [Found]) = ("", [])

    private(set) var standing: Standing?
    private(set) var turnOnly = false
    /// The pull request of the branch, as it was told, and why it could not be.
    private(set) var pull: PullRequest?
    @ObservationIgnored private var pullGiven: Any?
    private(set) var pullAsked = false
    private(set) var pullProblem: String?
    private(set) var diffs: [String: [DiffLine]] = [:]
    /// The pictures of people who committed something, by their address.
    private(set) var faces: [String: UIImage] = [:]
    private(set) var gitBusy = false
    var past: Past?

    private(set) var shells: [Shell] = []
    /// What the agent of the open chat started.
    private(set) var blocks: [Started] = []
    /// The last step back, in words, as long as it can be taken back.
    private(set) var undone: String?
    private(set) var going: Going?
    /// The agents that a message of the open chat started, by its id.
    private(set) var started: [String: [Started]] = [:]
    private(set) var parent: Parent?
    private(set) var openNow = OpenNow()
    private(set) var savedTabs: [SavedTab] = []
    private(set) var pages: [LivePage] = []
    var sight: Sight?
    private(set) var plugins: [Plugin] = []
    /// Those of ours that one can get.
    private(set) var gallery: [Plugin] = []
    @ObservationIgnored private var openers: Set<String> = []
    private(set) var views: [PluginView] = []
    /// What views show, and rows of their long lists by where they start.
    private(set) var trees: [String: Part] = [:]
    private(set) var rows: [String: [Int: [J]]] = [:]
    @ObservationIgnored private var held: [String: Held] = [:]
    /// By folder; without one, it is what there is to open. Until one chooses, it is the view that was opened last.
    private var chosenView: [String: String?] = [:]
    @ObservationIgnored private var watched: String?
    /// How often something wanted to be on screen.
    private(set) var viewsCalled = 0
    private(set) var shellsCalled = 0
    private(set) var filesCalled = 0
    private(set) var pagesCalled = 0
    private(set) var composeCalled = 0
    /// For other apps, from a list.
    var sharing: URL?
    private(set) var screen: Screen?
    var chosenShell: [String: String] = [:]

    /// What is in the folders of the project that were looked into, by path.
    private(set) var folders: [String: [Entry]] = [:]
    var openFolders: Set<String> = []
    var file: Opened?
    private(set) var servers: [Server]?
    /// A page of the computer that the browser is to open.
    var wantsPage: String?

    /// What was searched for in the open chat, and which messages say it.
    private(set) var matches: (query: String, at: [Int]) = ("", [])

    let prefs = Prefs()
    let draft = Draft()
    @ObservationIgnored private(set) lazy var saves = Saves(self)

    /// When the agent was told to stop, which is no news then.
    @ObservationIgnored private var stopped = Date.distantPast

    /// The app is on screen.
    @ObservationIgnored var visible = false

    var agent: Agent? { agents.first { $0.id == meta.agent } }
    var computer: Computer? { computers.first { $0.id == current } }

    func start() {
        var folder = URL.applicationSupportDirectory.appending(path: "Tive")
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // The key that lets this phone in must not travel with a backup.
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
        Core.start(folder: folder.path, name: UIDevice.current.name) { [weak self] updates in
            guard let self else { return }
            // Read here, off the main thread, which only puts it in place.
            let steps = J.parse(updates).list.compactMap(self.prepare)
            DispatchQueue.main.async { steps.forEach { $0() } }
        }
        changeBar()
    }

    /// Reads an update and returns what to do with it.
    private func prepare(_ u: J) -> (() -> Void)? {
        switch u["t"].str {
        case "computers":
            let list = u["computers"].list.map(Computer.init), next = u["current"].text
            return { [self] in
                if current != nil && current != next { saves.cancelAll(); speech = nil; listing = nil; listingProblem = nil; trees = [:]; rows = [:]; held = [:]; plugins = []; views = [] }
                // The first list is of those from before.
                if knowsComputers && list.count > computers.count { feel(.yes) }
                knowsComputers = true
                computers = list
                current = next
                countSoon()
            }
        case "others":
            let list = u["computers"].list.map(OtherComputer.init)
            return { [self] in
                if list != others { others = list }
                countSoon()
                prefs.giveColors(list.flatMap(\.sessions).map(\.folder))
            }
        case "status":
            let list = u["agents"].list.map(Agent.init), now = u["connected"].flag, cwd = u["defaultCwd"].str
            return { [self] in
                connected = now
                if now { refused = nil }
                if !list.isEmpty && list != agents { agents = list }
                defaultCwd = cwd
            }
        case "behind": return { [self] in behind = u["behind"].flag }
        case "refused": return { [self] in refused = u["why"].text; connected = false }
        case "lost": return { [self] in connected = false; voice.interrupted() }
        case "speech":
            let next = Speech(u["speech"])
            return { [self] in speech = next }
        case "transcribed":
            let (id, text, why) = (u["id"].str, u["text"].text, u["problem"].text)
            return { [self] in voice.written(id, text, why) }
        case "sessions":
            let list = u["sessions"].list.map(Session.init), running = u["blocks"].list.map(Started.init), agents = Self.agents(u)
            let order = u["roster"].list.map { $0.list.map(\.str) }
            return { [self] in
                if order != roster { roster = order }
                countSoon()
                if running != blocks { blocks = running }
                if agents != started { started = agents }
                // Read on another device.
                for before in sessions where before.unread && list.contains(where: { $0.sid == before.sid && !$0.unread && !$0.blocked }) {
                    unseen.remove(before.sid)
                    Notices.clear(before.sid)
                }
                if list != sessions { sessions = list }
                prefs.giveColors(list.map(\.folder))
                openFirst()
                for row in list where row.blocked { waited(row) }
                for sid in told.keys.filter({ asked in !list.contains { $0.sid == asked && $0.blocked } }) {
                    Notices.clear(sid)
                    told.removeValue(forKey: sid)
                    unseen.remove(sid)
                }
            }
        case "settings":
            let now = u["steers"].flag, dark = Look(u["lookDark"]), light = Look(u["lookLight"])
            let one = u["oneDevice"].flag, needs = u["tellsNeeds"].flag, done = u["tellsDone"].flag, hours = u["quiet"].isThere ? u["quiet"].list.map(\.int) : nil
            return { [self] in (steers, lookDark, lookLight) = (now, dark, light); (tellsNeeds, tellsDone, quiet, oneDevice) = (needs, done, hours, one); (doneOn, needsOn) = (u["doneOn"].str, u["needsOn"].str) }
        case "report":
            let text = u["text"].str
            return { [self] in UIPasteboard.general.string = text; toast = "Copied. Read it before you send it to someone" }
        case "looks":
            let list = u["looks"].list.compactMap(Look.init)
            return { [self] in looks = list }
        case "issues":
            let list = u["issues"].list.map(Issue.init), problem = u["problem"].text
            return { [self] in (issues, issuesProblem) = (list, problem) }
        case "updates":
            let list = u["updates"].list.map { Update(agent: $0["agent"].str, state: $0["state"].str, says: $0["says"].str) }
            return { [self] in updates = list }
        case "accounts":
            let list = u["accounts"].list.map { Account(id: $0["id"].str, agent: $0["agent"].str, name: $0["name"].str) }, can = u["agents"].list.map(\.str)
            return { [self] in (accounts, withAccounts) = (list, can) }
        case "kit":
            let next = Kit(u["kit"])
            return { [self] in
                kit = next
                if !next.failed.isEmpty { toast = next.failed.map { failed in "\(agents.first { $0.id == failed.agent }?.name ?? failed.agent): \(failed.why)" }.joined(separator: "\n") }
            }
        case "usage":
            let list = u["plans"].list.map { plan in
                let names = ["Week", "5 hours", "Month"].map { ($0, plan["paces"][$0].text) }
                return Plan(agent: plan["agent"].str, name: plan["name"].str, left: plan["left"].text, paces: Dictionary(uniqueKeysWithValues: names.compactMap { name, pace in pace.map { (name, $0) } }))
            }
            let cost = u["month"].number ?? 0
            return { [self] in (plans, month) = (list, cost) }
        case "comments":
            let list = u["comments"].list.map(LineComment.init)
            return { [self] in comments = list }
        case "prompts":
            let list = u["prompts"].list.map(SavedPrompt.init)
            return { [self] in prompts = list }
        case "schedules":
            let list = u["schedules"].list.map(Schedule.init)
            return { [self] in schedules = list }
        case "meta":
            let running = u["blocks"].list.map(Started.init), agents = Self.agents(u)
            let above = Parent(u["parent"]), back = u["undone"].text, asks = Going(u["going"])
            let next = Meta(u["meta"]), sid = u["open"].text, loads = u["loading"].flag
            return { [self] in
                let before = meta, isSame = open == sid && !loading
                (open, loading) = (sid, loads)
                unsent = u["unsent"].int
                creating = u["creating"].flag
                if next != meta { meta = next }
                if running != blocks { blocks = running }
                if agents != started { started = agents }
                if above != parent { parent = above }
                if back != undone { undone = back }
                if asks != going { going = asks }
                if isSame, let dialog = next.dialog, dialog.id != before.dialog?.id { feel(.asked) }
                if standing != nil && before.changes != next.changes { refreshChanges() }
            }
        case "reset":
            let list = u["messages"].list.map(Message.init), sid = u["open"].text
            return { [self] in
                if open != sid {
                    standing = nil; diffs = [:]; pictures = [:]; songs.stop(); asked = []; folders = [:]; openFolders = []; file = nil; servers = nil; matches = ("", [])
                }
                (open, loading, earlier, messages) = (sid, u["loading"].flag, u["earlier"].int, list)
            }
        case "insert":
            let list = u["messages"].list.map(Message.init)
            return { [self] in
                messages.insert(contentsOf: list, at: min(u["at"].int, messages.count))
                earlier = u["earlier"].int
            }
        case "update":
            let next = Message(u["message"]), at = u["at"].int
            return { [self] in if messages.indices.contains(at) { messages[at] = next } }
        // More of an answer that is being written.
        case "write":
            let blocks = u["blocks"].list.map(Block.init), at = u["at"].int, from = u["from"].int
            return { [self] in if messages.indices.contains(at) { messages[at].write(blocks, from: from) } }
        case "remove": return { [self] in if messages.indices.contains(u["at"].int) { messages.remove(at: u["at"].int) } }
        case "terminals":
            let started = u["blocks"].list.map(Started.init)
            let list = u["terminals"].list.map(Shell.init)
            return { [self] in (shells, blocks) = (list, started) }
        case "registry":
            let list = u["agents"].list.map(ListedAgent.init), why = u["problem"].text
            return { [self] in (registry, registryProblem) = (list, why) }
        case "layout":
            let next = OpenNow(u)
            return { [self] in if next != openNow { openNow = next } }
        case "saved_tabs":
            let list = u["tabs"].list.map { SavedTab(name: $0["name"].str, runs: $0["runs"].list.map(\.str)) }
            return { [self] in savedTabs = list }
        case "terminal_closed":
            let id = u["terminal"].str, text = "Closed \(plain(u["name"].str, 60))"
            return { [self] in
                toast = text
                undo = (text, { [weak self] in self?.request("terminal_reopen", ["terminal": id]) })
            }
        // A program in a terminal has something to tell. It reaches the lock screen only if the user allowed that on a computer.
        case "program_says":
            let id = u["terminal"].str, name = plain(u["name"].str, 40), said = plain(u["text"].str, 300), allowed = u["allowed"].flag
            return { [self] in
                if visible { if screen?.terminal != id { toast = "\(name) says: \(said)" } } else if prefs.stay && allowed { Notices.program(id, name, said, locked: prefs.lock) }
            }
        case "terminal_started": return { [self] in if let cwd = meta.cwd { chosenShell[cwd] = u["terminal"].str } }
        case "pages":
            let started = u["blocks"].list.map(Started.init), list = u["pages"].list.map(LivePage.init)
            return { [self] in (blocks, pages) = (started, list) }
        case "page":
            guard let bytes = Data(base64Encoded: u["data"].str), let image = UIImage(data: bytes)?.preparingForDisplay() else { return {} }
            let size = CGSize(width: max(u["width"].number ?? 1, 1), height: max(u["height"].number ?? 1, 1)), page = u["page"].str
            return { [self] in sight = Sight(page: page, image: image, size: size) }
        case "screen":
            let next = Screen(u)
            return { [self] in screen = next }
        case "copied":
            let text = u["text"].str
            return { [self] in
                if text.isEmpty { return }
                if prefs.programsCopy {
                    copy(text)
                    toast = "Copied by a program: \(plain(text))"
                } else {
                    offered = Offer(text: text)
                }
            }
        case "reach": return { [self] in askToReach(u["id"].int, u["site"].str, u["port"].int) }
        case "reach_over": return { [self] in questions.filter { $0.kind == .reach }.forEach { answer($0, false) } }
        case "folder":
            let list = u["entries"].isThere ? u["entries"].list.map { Entry(name: $0["name"].str, isDir: $0["isDir"].flag, ignored: $0["ignored"].flag) } : nil
            return { [self] in folders[u["path"].str] = list }
        case "listing":
            let problem = u["problem"].text, up = u["up"].text
            let next = u["path"].text.map { Listing(path: $0, up: up, folders: u["folders"].list.map { .init(name: $0["name"].str, path: $0["path"].str) }) }
            return { [self] in
                listingProblem = problem
                if let next { listing = next }
            }
        case "file":
            let next = Opened(u)
            return { [self] in if file?.path == next.path { file = next } }
        case "file_saved":
            return { [self] in
                let problem = u["problem"].text
                toast = problem.map { "Not saved: \($0)" } ?? "Saved"
                feel(problem == nil ? .yes : .no)
                if problem == nil { readFile(u["path"].str) }
            }
        case "servers":
            let list = u["servers"].list.map { Server(port: $0["port"].int, name: $0["name"].str, ours: $0["ours"].flag) }
            return { [self] in servers = list }
        case "plugins":
            let list = u["plugins"].list.map(Plugin.init), more = u["gallery"].list.map(Plugin.init), kinds = Set((u["openers"].any as? [String: Any] ?? [:]).keys)
            return { [self] in (plugins, gallery, openers) = (list, more, kinds) }
        case "views":
            let started = u["blocks"].list.map(Started.init), list = u["views"].list.map(PluginView.init)
            return { [self] in
                if started != blocks { blocks = started }
                if list != views { views = list }
                for gone in trees.keys where !list.contains(where: { $0.id == gone }) {
                    trees[gone] = nil
                    held[gone] = nil
                    for key in rows.keys where key.hasPrefix(gone + "/") { rows[key] = nil }
                }
            }
        case "view": return { [self] in trees[u["view"].str] = Part(u["tree"]) }
        case "rows":
            let list = u["rows"].list, key = "\(u["view"].str)/\(said(u["list"]))", from = u["from"].int
            return { [self] in
                rows[key, default: [:]][from] = list
                // As many as one could look at; the furthest go first.
                if let all = rows[key], all.count > 40, let far = all.keys.max(by: { abs($0 - from) < abs($1 - from) }) { rows[key]?[far] = nil }
            }
        case "plugin": return { [self] in pluginSaid(u["frame"]) }
        case "matches": return { [self] in matches = (u["query"].str, u["at"].list.map(\.int)) }
        // What was asked there can be asked in another way.
        case "went_back": return { [self] in if draft.text.allSatisfy(\.isWhitespace) { draft.put(u["text"].str) } }
        case "shown": return { [self] in shown(u) }
        case "toast": return { [self] in toast = u["text"].text; gitBusy = false }
        case "files": return { [self] in files = (u["query"].str, u["files"].list.map(\.str)) }
        case "found":
            let list = u["chats"].list.map { Found(sid: $0["sid"].str, snippet: $0["snippet"].str) }
            return { [self] in found = (u["query"].str, list) }
        case "blob":
            let (blob, data) = (u["blob"].str, u["data"].str)
            return { [self] in
                pictures[blob] = data
                wanted.removeValue(forKey: blob)?.forEach { $0.resume(returning: data) }
            }
        case "done": return { [self] in finished(u["sid"].str, u["title"].str, u["snippet"].str) }
        case "git": return git(u["frame"])
        default: return nil
        }
    }

    private func git(_ frame: J) -> () -> Void {
        switch frame["type"].str {
        case "changes":
            let next = Standing(frame), turn = frame["scope"].str == "turn"
            return { [self] in
                guard turn == turnOnly else { return }
                for old in standing?.files ?? [] where !next.files.contains(where: { var same = $0; same.staged = old.staged; return same == old }) { diffs[old.path] = nil }
                // What was done may be in there now.
                if past != nil { askPast() }
                standing = next
                gitBusy = false
                if let note = frame["note"].text { toast = note }
            }
        case "diff":
            let path = frame["path"].str
            let lines = Core.call("diff", ["diff": frame["diff"].str, "path": path]).list.map(DiffLine.init)
            return { [self] in diffs[path] = lines }
        case "pull":
            let next = PullRequest(frame["pull"]), given = frame["pull"].any
            return { [self] in
                (pull, pullGiven, pullAsked, pullProblem, gitBusy) = (next, given, true, nil, false)
                if let note = frame["note"].text { toast = note }
            }
        case "error":
            return { [self] in
                gitBusy = false
                if frame["cmd"].str == "pull" { (pullAsked, pullProblem) = (true, frame["message"].text) }
            }
        case "pull_request":
            return { [self] in
                gitBusy = false
                if let link = WebLink(frame["url"].str) { UIApplication.shared.open(link.url) }
            }
        case "git_log":
            let next = Past(commits: frame["commits"].list.map(Commit.init), stashes: frame["stashes"].list.map(Commit.init), more: frame["more"].flag), skip = frame["skip"].int
            return { [self] in
                let before = past?.commits ?? []
                if skip <= before.count { past = Past(commits: before.prefix(skip) + next.commits, stashes: next.stashes, more: next.more) }
                // Older bridges do not say whose address it is, and know no pictures.
                if next.commits.contains(where: { !$0.email.isEmpty && faces[$0.email] == nil }) { command("faces", ["skip": skip]) }
            }
        case "faces":
            var found: [String: UIImage] = [:]
            for one in frame["people"].list {
                if let bytes = Data(base64Encoded: one["picture"].str), let image = UIImage(data: bytes) { found[one["email"].str] = image }
            }
            return { [self] in withAnimation { faces.merge(found) { $1 } } }
        case "merged": return { [self] in gitBusy = false; toast = "Merged into \(frame["into"].str)"; refreshChanges() }
        default: return { [self] in gitBusy = false }
        }
    }

    /// From a notification, which can be about another computer.
    func show(_ sid: String, of computer: String?) {
        if let computer, computer != current, computers.contains(where: { $0.id == computer }) { select(computer) }
        open(sid)
        called += 1
    }

    /// Chats that were told of because they wait, by the question that was told.
    private var told = [String: String]()

    /// A chat that waits for the user, told without the app on screen.
    private func waited(_ row: Session) {
        if visible || !prefs.stay || row.muted || !tells(needsOn) { return }
        // The answers it offers can come a moment after it starts to wait.
        let asked = row.dialog?.id ?? ""
        if told[row.sid] == asked { return }
        told[row.sid] = asked
        unseen.insert(row.sid)
        Notices.finished(row.sid, row.title, row.activity.isEmpty ? "Needs you" : row.activity,
                         locked: prefs.lock, computer: current, dialog: row.dialog)
    }

    /// The app left the screen: what waits there now is told of.
    func away() {
        for row in sessions where row.blocked {
            told.removeValue(forKey: row.sid)
            waited(row)
        }
    }

    /// An answer tapped or typed on a notification, before a chat is looked at.
    func answerOnNotice(_ said: Notices.Said, done: @escaping () -> Void) {
        DispatchQueue.global(qos: .userInitiated).async {
            let answer = Core.call("answer", ["sid": said.sid, "dialog": said.dialog, "value": said.value, "text": said.text, "computer": said.computer])
            let why = answer["ok"].flag ? nil : answer["why"].text
            DispatchQueue.main.async {
                Notices.told(said, why)
                done()
            }
        }
    }

    /// Whether phones are to say something now; pushes are held back by the computer itself.
    private func tells(_ on: String) -> Bool {
        let time = Calendar.current.dateComponents([.hour, .minute], from: .now), now = (time.hour ?? 0) * 60 + (time.minute ?? 0)
        let isQuiet = quiet.map { $0.count == 2 && ($0[0] <= $0[1] ? now >= $0[0] && now < $0[1] : now >= $0[0] || now < $0[1]) } ?? false
        return on != "computers" && on != "none" && !isQuiet
    }

    private func finished(_ sid: String, _ title: String, _ snippet: String) {
        if visible && open == sid {
            if stopped.timeIntervalSinceNow < -5 { feel(.done) }
            return
        }
        unseen.insert(sid)
        if !visible && prefs.stay && tells(doneOn) {
            Notices.finished(sid, tidyTitle(title.isEmpty ? "Chat" : title), snippet, locked: prefs.lock,
                             computer: current, dialog: nil)
        }
    }

    // MARK: The widget

    @ObservationIgnored private var counting: DispatchWorkItem?
    @ObservationIgnored private var drawn = [String: [Int]]()

    private func countSoon() {
        counting?.cancel()
        let next = DispatchWorkItem { [weak self] in self?.count() }
        counting = next
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.7, execute: next)
    }

    /// Hands the widget what is known here, of the computers that are connected.
    func count(leaving: Bool = false) {
        if leaving { drawn = [:] }
        var known = [String: [[String]]]()
        // Off screen the others are not followed, so what is known of them is old.
        for other in others where visible && other.connected && !other.roster.isEmpty { known[other.id] = other.roster }
        if let current, connected, !behind { known[current] = roster }
        counted(known.mapValues { ($0.first?.count ?? 0, $0.dropFirst().first?.count ?? 0) })
    }

    private func counted(_ known: [String: (Int, Int)]) {
        if !knowsComputers { return }
        let before = AgentCounts.read()
        var next = AgentCounts()
        for computer in computers {
            if let (needs, works) = known[computer.id] { next.all[computer.id] = AgentCount(name: computer.name, needs: needs, works: works, at: .now) }
            else if let kept = before.all[computer.id] { next.all[computer.id] = kept }
        }
        next.write()
        // The system lets an app do this only so often: not for the time alone, but when the app is left.
        let numbers = next.all.mapValues { [$0.needs, $0.works] }
        if visible && numbers == drawn { return }
        drawn = numbers
        WidgetCenter.shared.reloadAllTimelines()
    }

    /// Asks all computers, without opening anything.
    func refreshCounts() async {
        let found = await Task.detached { Core.call("glance").list.map { ($0["id"].str, ($0["needs"].int, $0["works"].int)) } }.value
        await MainActor.run { counted(Dictionary(found) { $1 }) }
    }

    /// At the start, the chat of last time, or the latest one.
    func openFirst() {
        // Opening it is reading it, on all devices, and the app also starts to refresh the widget.
        if !visible { return }
        if open != nil || loading || creating || !messages.isEmpty { return }
        let listed = sessions.filter { !$0.isDraft && !$0.archived }
        if let first = listed.first(where: { $0.sid == prefs.lastChat }) ?? listed.first { open(first.sid) }
    }

    func markOf(_ session: Session) -> Mark? {
        session.blocked ? .blocked : session.busy ? .working : session.unread || unseen.contains(session.sid) ? .unseen : nil
    }

    // MARK: What the user does

    struct PairLink { let name: String, key: String, known: String? }

    func readLink(_ link: String) -> PairLink? {
        let read = Core.call("read_link", ["link": link])
        guard let name = read["name"].text, let key = read["key"].text else { return nil }
        return PairLink(name: name, key: key, known: read["known"].text)
    }

    /// Only after the user agreed, as it leaves the computer of now.
    func pair(_ link: String) -> String? {
        refused = nil
        return Core.call("pair", ["link": link])["error"].text
    }

    /// Only for who has the phone in hand.
    func feel(_ what: Feel) { if visible && prefs.vibrates { what.play() } }

    func stop() {
        stopped = .now
        feel(.stopped)
        command("abort")
    }

    func answer(_ question: Question, _ yes: Bool) {
        // It can still be tapped while it goes.
        guard let at = questions.firstIndex(where: { $0.id == question.id }) else { return }
        questions.remove(at: at)
        yes ? question.onYes() : question.onNo()
    }

    func reach(_ id: Int, _ allow: Bool) { Core.call("reach", ["id": id, "allow": allow]) }
    func select(_ id: String) { refused = nil; Core.call("select", ["id": id]) }
    func forget(_ id: String) { Core.call("forget", ["id": id]) }
    func wake() {
        Core.call("calm", ["on": ProcessInfo.processInfo.isLowPowerModeEnabled])
        Core.call("wake", ["seen": visible])
    }

    /// Remembers what is on screen for the next start.
    func keep() { Core.call("keep") }

    func open(_ sid: String) {
        prefs.lastChat = sid
        unseen.remove(sid)
        Notices.clear(sid)
        Core.call("open", ["sid": sid])
    }

    /// How often a new chat was asked for here.
    private(set) var newCalled = 0

    func newChat(_ folder: String? = nil) {
        newCalled += 1
        Core.call("new", start(folder ?? (meta.folder.isEmpty ? defaultCwd : meta.folder)))
    }

    /// Goes to another computer and begins a chat there. What is typed comes along.
    func newChatOn(_ computer: String) {
        if computer == current { return }
        let typed = messages.isEmpty && !draft.text.allSatisfy(\.isWhitespace) ? draft.text : handed?.text
        if let typed {
            handed = Handed(text: typed, to: nil, before: open)
            draft.put("")
        }
        newCalled += 1
        refused = nil
        Core.call("select", ["id": computer, "new": start(nil).compactMapValues { $0 }])
    }

    /// The agent used last, set up as it was.
    private func start(_ folder: String?) -> [String: Any?] {
        let agent = agents.first { $0.id == prefs.agent && $0.problem == nil }?.id ?? "pi"
        let choices = prefs.choices(agent)
        return [
            "cwd": folder, "agent": agent, "model": choices["model"],
            "thinking": choices["thinking"], "access": choices["access"] ?? (agent == "pi" ? "full" : "edits"),
        ]
    }

    func send(_ message: String, _ outgoing: [Outgoing], whenDone: Bool? = nil) {
        feel(.sent)
        // A computer without any chats: what is said there starts the first one.
        if open == nil && !creating { newChat() }
        var said: [String: Any] = ["text": message, "attachments": wire(outgoing)]
        if let whenDone { said["whenDone"] = whenDone }
        Core.call("send", said)
    }

    private func wire(_ outgoing: [Outgoing]) -> [[String: Any]] {
        outgoing.map { ["name": $0.name, "mimeType": $0.mime, "data": $0.data, "isText": $0.isText] }
    }

    /// Asks what going back to before a message would do.
    func askBack(_ message: String) { Core.call("ask_back", ["message": message]) }
    func goBack(_ message: String, chat: Bool, files: Bool) { Core.call("go_back", ["message": message, "chat": chat, "files": files]) }
    func stay() { Core.call("stay") }

    /// Says a message in another way. What came of the first is put aside.
    func sayAgain(_ message: String, _ text: String, _ outgoing: [Outgoing], files: Bool) {
        feel(.sent)
        Core.call("say_again", ["message": message, "text": text, "attachments": wire(outgoing), "files": files])
    }

    /// Goes on with all of a chat in a new one.
    func branchChat(_ sid: String) {
        Core.call("branch_chat", ["sid": sid])
        toast = "A branch: the original chat stays as it is"
    }

    func lookInto(_ folder: String) { listingProblem = nil; request("list_dir", ["path": folder]) }
    func makeFolder(_ parent: String, _ name: String) { listingProblem = nil; request("make_dir", ["path": parent, "name": name]) }

    func branch(_ message: String, edit: Bool) { Core.call("branch", ["message": message, "edit": edit]) }
    func loadEarlier() { Core.call("earlier") }

    /// A command about the open chat.
    func command(_ kind: String, _ fields: [String: Any?] = [:]) {
        Core.call("command", ["kind": kind, "fields": fields.compactMapValues { $0 }])
    }

    /// A command that is not about the open chat.
    func request(_ kind: String, _ fields: [String: Any?] = [:]) {
        var command: [String: Any] = fields.compactMapValues { $0 }
        command["type"] = kind
        Core.call("request", ["command": command])
    }

    func choose(_ model: Model) {
        prefs.agent = model.agent
        if model.agent != "pi" { prefs.remember(model.agent, "model", model.fields) }
        if meta.agent != model.agent && !messages.isEmpty {
            toast = "\(agents.first { $0.id == model.agent }?.name ?? "It") goes on from here, and knows what was said"
        }
        command("set_model", model.fields)
    }

    private static func agents(_ u: J) -> [String: [Started]] {
        (u["started"].any as? [String: Any] ?? [:]).mapValues { J($0).list.map(Started.init) }
    }

    /// An answer to what an agent asks that this chat started.
    func answer(_ agent: Started, _ option: String) {
        guard let dialog = agent.dialog else { return }
        feel(refuses(option) ? .no : .yes)
        let confirms = dialog.method == "confirm"
        request("ui_response", ["sid": agent.id, "id": dialog.id, "value": confirms ? nil : option, "confirmed": confirms ? option == "Allow" : nil])
    }

    /// An answer to what is asked in a chat that is not open, also on another computer. It only counts for that question.
    func answer(_ session: Session, of computer: String?, _ option: String) {
        guard let dialog = session.dialog else { return }
        feel(refuses(option) ? .no : .yes)
        let computer = computer ?? current
        DispatchQueue.global(qos: .userInitiated).async {
            let answer = Core.call("answer", ["sid": session.sid, "dialog": dialog.id, "value": option, "computer": computer])
            if answer["ok"].flag { return }
            let why = answer["why"].str
            DispatchQueue.main.async { [self] in toast = why == "unreachable" ? "That computer cannot be reached" : why.prefix(1).uppercased() + why.dropFirst() }
        }
    }

    /// For the bridge alone: it is no answer that the agent gets.
    func giveSecret(_ value: String) {
        guard !value.trimmingCharacters(in: .whitespaces).isEmpty else { return }
        feel(.yes)
        Core.call("give_secret", ["value": value])
    }

    func answer(_ value: String?) {
        guard let dialog = meta.dialog else { return }
        feel(value.map(refuses) ?? true ? .no : .yes)
        command("ui_response", [
            "id": dialog.id, "value": value, "cancelled": value == nil ? true : nil,
            "confirmed": dialog.method == "confirm" ? value.map { $0 == "Allow" } : nil,
        ])
    }

    func askPast(_ skip: Int = 0) { command("git_log", ["skip": skip]) }
    func conflictTask() { command("conflict_task", [:]); toast = "Handed to the agent" }

    func picture(_ blob: String) { if !blob.isEmpty && asked.insert(blob).inserted { command("blob", ["blob": blob, "most": 1100]) } }

    func find(_ query: String) {
        let query = query.trimmingCharacters(in: .whitespaces)
        if query.isEmpty { matches = ("", []) } else { command("find", ["query": query]) }
    }

    func loadBackTo(_ at: Int) { Core.call("back_to", ["at": at]) }
    func copy(_ text: String) {
        guard !text.isEmpty else { return }
        UIPasteboard.general.string = text
        toast = "Copied"
        feel(.step)
    }

    @ObservationIgnored private var wanted: [String: [CheckedContinuation<String, Never>]] = [:]

    /// A picture of the chat as large as it is.
    @MainActor func bytes(_ blob: String) async -> Data? {
        let data = await withCheckedContinuation { got in
            wanted[blob, default: []].append(got)
            command("blob", ["blob": blob, "most": 4000])
            DispatchQueue.main.asyncAfter(deadline: .now() + 20) { [weak self] in
                self?.wanted.removeValue(forKey: blob)?.forEach { $0.resume(returning: "") }
            }
        }
        return data.isEmpty ? nil : Data(base64Encoded: data, options: .ignoreUnknownCharacters)
    }

    // MARK: Files, wherever they are

    /// A path of the project, as a whole one.
    func thing(_ path: String) -> Thing {
        var folder = meta.cwd ?? ""
        while folder.hasSuffix("/") { folder.removeLast() }
        return Thing(path: isWhole(path) ? path : folder + "/" + path)
    }

    /// Where players and downloads find it. With `side`, a picture of it that is no larger than that.
    func address(_ thing: Thing, side: Int? = nil) async -> URL? {
        let fields: [String: Any?] = ["path": thing.path, "entry": thing.entry, "thumb": side.map(String.init)]
        // Can take a moment.
        return await Task.detached { Core.call("address", fields)["address"].text.flatMap(URL.init(string:)) }.value
    }

    /// On all of the screen, over everything.
    var viewing: Viewing? { didSet { if viewing != nil { songs.hold() } } }

    func showFile(_ path: String) {
        if look(path) { return }
        readFile(path)
        filesCalled += 1
    }

    /// Shows it on all of the screen, if it is of that kind. `among` are those one can swipe to from there.
    func look(_ path: String, among: [String] = []) -> Bool {
        if sortOf(path) == nil { return false }
        let some = among.filter { sortOf($0) != nil }, all = some.isEmpty ? [path] : some
        viewing = Viewing(all: all.map(thing), at: all.firstIndex(of: path) ?? 0)
        return true
    }

    // MARK: Plugins

    private var place: String { meta.cwd ?? defaultCwd }
    /// Those of this project, and of this chat wherever it works.
    var ownViews: [PluginView] { views.filter { $0.folder == place || ($0.by != nil && $0.by == open) || $0.id == chosenView[place] ?? nil } }
    var view: PluginView? {
        guard let chosen = chosenView[place] else { return ownViews.last }
        return ownViews.first { $0.id == chosen }
    }

    /// Closes a view of a plugin; for a minute it can come back.
    func closeView(_ id: String, _ title: String) {
        request("view_close", ["view": id])
        let text = "Closed \(plain(title, 60))"
        toast = text
        undo = (text, { [weak self] in self?.request("view_reopen", ["view": id]); self?.chooseView(id) })
    }

    func chooseView(_ id: String?) { chosenView.updateValue(id, forKey: place) }

    func showView(_ id: String) {
        chooseView(id)
        viewsCalled += 1
    }

    func held(_ view: String, _ nav: Navigator) -> Held {
        if let known = held[view] { return known }
        let made = Held(self, nav, view)
        held[view] = made
        return made
    }

    /// With `instead`, only if that is what is looked at.
    func watch(_ view: String?, instead: String? = nil) {
        if instead != nil && watched != instead { return }
        watched = view
        look()
    }

    /// Views that lie in the one looked at, and how often.
    @ObservationIgnored private var inside: [String: Int] = [:]

    func watchInside(_ view: String, _ on: Bool) {
        let times = (inside[view] ?? 0) + (on ? 1 : -1)
        inside[view] = times > 0 ? times : nil
        look()
    }

    private func look() { Core.call("look", ["view": watched, "also": Array(inside.keys)]) }

    func want(_ view: String, _ list: String, _ from: Int, _ to: Int) { Core.call("want", ["view": view, "list": list, "from": from, "to": to]) }

    /// Shows a file by the plugin that is there for such files.
    func openByPlugin(_ path: String) -> Bool {
        let name = fileName(path).lowercased()
        let isShown = path.hasSuffix("/") || name.indices.contains { name[$0] == "." && openers.contains(String(name[name.index(after: $0)...])) }
        if isShown { command("open_file", ["path": path]) }
        return isShown
    }

    /// Adds to the message, for the user to finish and send.
    func compose(_ text: String) {
        let before = draft.text
        draft.put((before.isEmpty || before.last?.isWhitespace == true ? before : before + "\n") + text)
    }

    /// Reads an answer out, or stops doing so.
    func readAloud(_ message: String) {
        if aloud.reads == message { return aloud.stop() }
        if let said = Core.call("spoken", ["message": message]).text { songs.hold(); aloud.say(said, of: message) }
    }

    /// Something was opened on the computer, or by its command, for whoever is at this phone.
    private func shown(_ update: J) {
        // What an agent shows goes to its own chat, and not over another one.
        if let sid = update["sid"].text, !sid.isEmpty, sid != open { return }
        if let address = update["address"].text { wantsPage = address; pagesCalled += 1 }
        if let path = update["path"].text, !look(path) { readFile(path); filesCalled += 1 }
    }

    private func pluginSaid(_ frame: J) {
        // What an agent shows goes to its own chat, and not over another one.
        if frame["show"].flag && frame["sid"].text != open { return }
        // One that is a program shows in a terminal.
        if let shell = frame["terminal"].text {
            if let cwd = meta.cwd { chosenShell[cwd] = shell }
            shellsCalled += 1
            return
        }
        switch frame["type"].str {
        case "view_opened": showView(frame["view"].str)
        case "file_opened":
            if let view = frame["view"].text { showView(view) } else { showFile(frame["path"].str) }
        case "view_says":
            switch frame["do"].str {
            case "toast": toast = frame["text"].text
            case "copy": copy(frame["text"].str)
            case "link": if let link = WebLink(frame["url"].str) { UIApplication.shared.open(link.url) }
            case "compose": compose(frame["text"].str); composeCalled += 1
            default: break
            }
        default: break
        }
    }

    func share(_ thing: Thing) {
        toast = "Getting \(thing.name)…"
        Task { @MainActor in
            do { sharing = try await saves.copy(thing) } catch { toast = "Could not get \(thing.name): \(error.localizedDescription)" }
        }
    }

    /// Puts files of this phone on the computer, for a plugin to do something with.
    func send(_ files: [URL], _ onSent: @escaping ([String]) -> Void) {
        let what = files.count == 1 ? "1 file" : "\(files.count) files"
        toast = "Sending \(what)…"
        Task { @MainActor in
            do {
                var there: [String] = []
                for file in files { there.append(try await Self.send(file)) }
                toast = "Sent \(what)"
                onSent(there)
            } catch { toast = "Not sent: \(error.localizedDescription)" }
        }
    }

    private static func send(_ file: URL) async throws -> String {
        let opened = file.startAccessingSecurityScopedResource()
        defer { if opened { file.stopAccessingSecurityScopedResource() } }
        let name = file.lastPathComponent
        let address = await Task.detached { Core.call("address", ["path": "", "dropped": name])["address"].text.flatMap(URL.init(string:)) }.value
        guard let address else { throw Unreadable("your computer cannot be reached") }
        var asked = URLRequest(url: address, timeoutInterval: 120)
        asked.httpMethod = "PUT"
        let (bytes, _) = try await URLSession.shared.upload(for: asked, fromFile: file)
        let said = J.parse(String(decoding: bytes, as: UTF8.self))
        guard let path = said["path"].text else { throw Unreadable(said["error"].text ?? "it broke off") }
        return path
    }

    // MARK: Next to the chat

    /// Terminals of the open chat's folder, and the one to show.
    /// The projects in which a terminal is open, also those whose terminal is in a copy.
    var withTerminal: Set<String> {
        Set(shells.filter { !$0.isOver }.map { shell in
            let folder = sessions.first { $0.cwd == shell.folder }?.folder ?? shell.folder
            return projectName(folder) == "Scratch" ? "" : folder
        })
    }
    var ownShells: [Shell] { shells.filter { $0.folder == meta.cwd } }
    var shell: Shell? {
        let own = ownShells
        return own.first { $0.id == chosenShell[$0.folder] } ?? own.first
    }

    /// Changes where a block is on the computers; every device follows.
    func arrange(_ what: String, _ block: String? = nil, _ more: [String: Any] = [:]) {
        var fields: [String: Any?] = more
        fields["op"] = what
        fields["block"] = block
        command("layout_op", fields)
    }

    func closeShell(_ id: String) {
        let own = ownShells, at = own.firstIndex { $0.id == id } ?? 0
        if id == shell?.id, let next = own.indices.contains(at + 1) ? own[at + 1] : at > 0 ? own[at - 1] : nil { chosenShell[next.folder] = next.id }
        request("terminal_close", ["terminal": id, "undo": true])
    }

    func terminal(_ what: String, _ fields: [String: Any?] = [:]) { Core.call("terminal_" + what, fields) }
    /// Where a finger does something, and what came of it.
    func pick(_ line: Int, _ column: Int) { Core.call("terminal_pick", ["line": line, "column": max(column, 0)]) }
    /// Whether the end that is held is the first one now.
    func stretch(_ line: Int, _ column: Int, _ first: Bool) -> Bool { Core.call("terminal_stretch", ["line": line, "column": max(column, 0), "first": first]).flag }
    var picked: String? { Core.call("terminal_picked").text }
    /// What came of a search, such as "3 of 12".
    func seek(_ query: String) -> String { Core.call("terminal_seek", ["query": query]).str }
    func seekOn(back: Bool) -> String { Core.call("terminal_seek_on", ["back": back]).str }
    /// What leads somewhere there: an address, or a file.
    func lead(_ line: Int, _ column: Int) -> J { Core.call("terminal_lead", ["line": line, "column": max(column, 0)]) }

    /// The keys above the keyboard.
    private(set) var bar = KeyBar(J(nil))
    func changeBar(_ change: [String: Any]? = nil) { bar = KeyBar(Core.call("keys", ["change": change])) }

    func terminalText() -> String { Core.call("terminal_text").str }
    func listFolder(_ path: String) { command("list_files", ["path": path]) }

    /// The line to go to in the file that is opened, from 1.
    var wantedLine: Int?

    func readFile(_ path: String, line: Int? = nil) {
        if line != nil || file?.path != path { wantedLine = line }
        if file?.path != path { file = Opened(path: path) }
        command("read_file", ["path": path, "byAddress": true])
    }

    /// Makes a port of the computer one of this phone. Can take a moment, so not on the main thread.
    static func forward(_ port: Int, foreign: Bool = false) -> Int? {
        Core.call("forward", ["port": port, "foreign": foreign])["port"].number.map { Int($0) }
    }

    func stopForwarding() { Core.call("stop_forwarding") }

    // MARK: Changes

    private var scope: String? { turnOnly ? "turn" : nil }
    func askPull() { command("pull") }
    func forgetPull() { (pull, pullGiven, pullAsked, pullProblem) = (nil, nil, false, nil) }

    /// For the agent to see to: checks, comments or conflicts.
    func pullTask(_ about: String) {
        command("pull_task", ["about": about, "pull": pullGiven])
        toast = "Handed to the agent"
    }

    func refreshChanges() { command("changes", ["scope": scope]) }
    func loadDiff(_ path: String) { command("diff", ["path": path, "scope": scope]) }

    func showScope(_ turn: Bool) {
        if turnOnly == turn { return }
        (turnOnly, diffs, standing) = (turn, [:], nil)
        refreshChanges()
    }

    func git(_ kind: String, _ fields: [String: Any?] = [:]) {
        gitBusy = true
        command(kind, fields)
    }
}

/// What is remembered on this phone.
@Observable final class Prefs {
    @ObservationIgnored private let stored = UserDefaults.standard

    var lastChat: String? { didSet { stored.set(lastChat, forKey: "lastChat") } }
    /// The agent used last, which new chats start with.
    var agent: String { didSet { stored.set(agent, forKey: "agent") } }
    var appearance: String { didSet { stored.set(appearance, forKey: "appearance") } }
    /// Says when an agent is done while the app is in the background.
    var stay: Bool { didSet { stored.set(stay, forKey: "stay") } }
    /// Asks for a face, a finger or the code of the phone.
    var lock: Bool { didSet { stored.set(lock, forKey: "lock") } }
    /// How much of a wide screen the chat has, with something beside it.
    var chatShare: Double { didSet { stored.set(chatShare, forKey: "chat share") } }
    var vibrates: Bool { didSet { stored.set(vibrates, forKey: "vibrates") } }
    /// Programs in a terminal put things on the clipboard without asking.
    var programsCopy: Bool { didSet { stored.set(programsCopy, forKey: "programsCopy") } }
    /// The keyboard corrects what is written to an agent, comes by itself, and stays once something was sent.
    var corrects: Bool { didSet { stored.set(corrects, forKey: "corrects") } }
    var keyboardOpens: Bool { didSet { stored.set(keyboardOpens, forKey: "keyboard opens") } }
    /// The model that listens to this phone alone, if it is not that of all devices.
    var ownModel: String? { didSet { stored.set(ownModel, forKey: "own model") } }
    var keyboardStays: Bool { didSet { stored.set(keyboardStays, forKey: "keyboard stays") } }
    /// The text of terminals: a font by its name, the usual one if empty; its size; how far lines are apart; `block`, `beam` or `line`.
    var terminalFont: String { didSet { stored.set(terminalFont, forKey: "terminal font") } }
    var terminalText: Double { didSet { stored.set(terminalText, forKey: "terminal text") } }
    var terminalLine: Double { didSet { stored.set(terminalLine, forKey: "terminal line") } }
    var terminalCursor: String { didSet { stored.set(terminalCursor, forKey: "terminal cursor") } }
    /// How bold, how far apart letters are, how thick a beam is, how well colors of programs have to be read, and ligatures.
    var terminalWeight: Double { didSet { stored.set(terminalWeight, forKey: "terminal weight") } }
    var terminalSpacing: Double { didSet { stored.set(terminalSpacing, forKey: "terminal spacing") } }
    var terminalThick: Double { didSet { stored.set(terminalThick, forKey: "terminal thick") } }
    var terminalContrast: Double { didSet { stored.set(terminalContrast, forKey: "terminal contrast") } }
    var terminalLigatures: Bool { didSet { stored.set(terminalLigatures, forKey: "terminal ligatures") } }
    var terminalBlinks: Bool { didSet { stored.set(terminalBlinks, forKey: "terminal blinks") } }
    private(set) var folded: Set<String>
    private(set) var colors: [String: Int]

    init() {
        lastChat = stored.string(forKey: "lastChat")
        agent = stored.string(forKey: "agent") ?? "pi"
        appearance = stored.string(forKey: "appearance") ?? "dark"
        stay = stored.bool(forKey: "stay")
        lock = stored.bool(forKey: "lock")
        chatShare = stored.object(forKey: "chat share") as? Double ?? 0.46
        vibrates = stored.object(forKey: "vibrates") as? Bool ?? true
        programsCopy = stored.bool(forKey: "programsCopy")
        corrects = stored.object(forKey: "corrects") as? Bool ?? true
        keyboardOpens = stored.bool(forKey: "keyboard opens")
        ownModel = stored.string(forKey: "own model")
        keyboardStays = stored.object(forKey: "keyboard stays") as? Bool ?? true
        terminalFont = stored.string(forKey: "terminal font") ?? ""
        terminalText = stored.object(forKey: "terminal text") as? Double ?? 12.5
        terminalLine = stored.object(forKey: "terminal line") as? Double ?? 1.32
        terminalCursor = stored.string(forKey: "terminal cursor") ?? ""
        terminalWeight = stored.object(forKey: "terminal weight") as? Double ?? 400
        terminalSpacing = stored.object(forKey: "terminal spacing") as? Double ?? 0
        terminalThick = stored.object(forKey: "terminal thick") as? Double ?? 2
        terminalContrast = stored.object(forKey: "terminal contrast") as? Double ?? 3
        terminalLigatures = stored.object(forKey: "terminal ligatures") as? Bool ?? true
        terminalBlinks = stored.bool(forKey: "terminal blinks")
        folded = Set(stored.stringArray(forKey: "folded") ?? [])
        colors = stored.dictionary(forKey: "colors") as? [String: Int] ?? [:]
    }

    var scheme: ColorScheme? { appearance == "dark" ? .dark : appearance == "light" ? .light : nil }

    func fold(_ project: String) {
        if folded.remove(project) == nil { folded.insert(project) }
        stored.set(Array(folded), forKey: "folded")
    }

    func draft(_ sid: String) -> String { stored.string(forKey: "draft " + sid) ?? "" }
    func keepDraft(_ sid: String, _ text: String) {
        stored.set(text.allSatisfy(\.isWhitespace) ? nil : text, forKey: "draft " + sid)
    }

    func choices(_ agent: String) -> [String: Any] { stored.dictionary(forKey: "choices " + agent) ?? [:] }
    func remember(_ agent: String, _ key: String, _ value: Any) {
        var choices = choices(agent)
        choices[key] = value
        stored.set(choices, forKey: "choices " + agent)
    }

    /// New projects take the first colour used least, so neighbours differ.
    func giveColors(_ folders: [String]) {
        var next = colors
        let grey = tiles.count - 1
        for folder in folders where next[folder] == nil {
            next[folder] = projectName(folder) == "Scratch" ? grey : (0..<grey).min { a, b in
                next.values.filter { $0 == a }.count < next.values.filter { $0 == b }.count
            }
        }
        if next.count != colors.count { colors = next; stored.set(next, forKey: "colors") }
    }

    func setColor(_ folder: String, _ color: Int) {
        colors[folder] = color
        stored.set(colors, forKey: "colors")
    }
}

/// What can be felt: a light tick for whatever is tapped, and more for what means something.
enum Feel {
    case sent, done, asked, yes, no, stopped, edge, step, hold, tap
    nonisolated(unsafe) private static var last = Date.distantPast

    func play() {
        // What a tap did may be felt already.
        if self == .tap && -Self.last.timeIntervalSinceNow < 0.08 { return }
        Self.last = .now
        switch self {
        case .tap: UIImpactFeedbackGenerator(style: .light).impactOccurred(intensity: 0.7)
        case .sent: UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        // Two soft ones, as opposed to the firm ones of a question.
        case .done: twice(.soft, .soft)
        case .asked: twice(.medium, .rigid)
        case .yes: UINotificationFeedbackGenerator().notificationOccurred(.success)
        case .no: UINotificationFeedbackGenerator().notificationOccurred(.error)
        case .stopped, .hold: UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        case .edge: UIImpactFeedbackGenerator(style: .rigid).impactOccurred(intensity: 0.7)
        case .step: UISelectionFeedbackGenerator().selectionChanged()
        }
    }

    private func twice(_ first: UIImpactFeedbackGenerator.FeedbackStyle, _ then: UIImpactFeedbackGenerator.FeedbackStyle) {
        UIImpactFeedbackGenerator(style: first).impactOccurred()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.13) { UIImpactFeedbackGenerator(style: then).impactOccurred() }
    }
}
