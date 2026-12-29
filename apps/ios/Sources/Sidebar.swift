import SwiftUI

private let perProject = 5
private let recentTime = 7 * 86_400_000.0

private struct Destination { let id: String, name: String, detail: String, icon: String, act: () -> Void }

private enum Row: Identifiable {
    case label(String)
    case project(String, folded: Bool, more: Int?, mark: Mark?)
    /// With its project in front when it stands away from it.
    case chat(Session, away: Bool, snippet: String?)
    /// Of a computer that is not looked at.
    case there(OtherComputer, Session)
    /// Something else than a chat: what is open, a file, or a thing one can do.
    case go(Destination)
    case rest(String, Int)

    var id: String {
        switch self {
        case .label(let text): "label " + text
        case .project(let folder, _, _, _): "project " + folder
        case .chat(let session, _, _): session.sid
        case .there(_, let session): "there " + session.sid
        case .go(let to): "go " + to.id
        case .rest(let name, _): "rest " + name
        }
    }
}

/// The same list as in the other apps: pinned, then projects by their latest chat.
struct Sidebar: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @State private var query = ""
    @State private var filter: Mark?
    @State private var older = false
    @State private var archived = false
    @State private var later = false
    @State private var unfolded: Set<String> = []

    var body: some View {
        let rows = rows()
        // Those that a chat started show in that one.
        let elsewhere = store.others.flatMap(\.sessions)
        let waiting = store.sessions.count { $0.by == nil && store.markOf($0) == .blocked } + elsewhere.count(where: \.blocked)
        let working = store.sessions.count { $0.by == nil && store.markOf($0) == .working } + elsewhere.count { $0.busy && !$0.blocked }
        VStack(spacing: 0) {
            HStack {
                Text("Tive").type(24, .ink, .semibold)
                Spacer()
                RoundButton("compose", "New chat", size: 38, glyph: 19, color: .ink, lit: .quiet) { store.newChat(); nav.showSidebar(false) }
            }.padding(EdgeInsets(top: 8, leading: 20, bottom: 0, trailing: 12))
            Search(query: $query, hint: "Go to anything").padding(EdgeInsets(top: 8, leading: 14, bottom: 5, trailing: 14))
            if query.isEmpty && waiting + working > 0 {
                HStack(spacing: 8) {
                    if waiting > 0 { count(waiting == 1 ? "1 needs you" : "\(waiting) need you", .blocked) }
                    if working > 0 { count("\(working) working", .working) }
                    Spacer()
                }.padding(.leading, 14)
            }
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(rows) { row in view(row, isFirst: row.id == rows.first?.id) }
                    if rows.isEmpty {
                        if query.isEmpty && !store.connected {
                            VStack(spacing: 10) {
                                Working()
                                Text("Connecting to your computer…").type(15, .muted)
                                Pill("Try again", height: 36) { store.wake() }
                            }.frame(maxWidth: .infinity).padding(20)
                        } else {
                            Text(query.isEmpty ? "No chats yet" : "Nothing found").type(15, .muted).padding(12)
                        }
                    }
                }.padding(.horizontal, 8).animation(.glide, value: rows.map(\.id))
            }.scrollDismissesKeyboard(.immediately).modifier(GoesUnder(color: .frame))
            HStack(spacing: 0) {
                RoundButton("settings", "Settings", size: 44) { show(.settings) }
                RoundButton("clock", "Schedules", size: 44) { show(.schedules) }
                RoundButton("board", "All agents", size: 44) { show(.agents) }
                Spacer()
                if let computer = store.computer {
                    HStack(spacing: 7) {
                        Dot(store.connected ? .added : .working)
                        Text(computer.name).type(13, .muted).lineLimit(1).frame(maxWidth: 150, alignment: .leading).fixedSize()
                    }.padding(8).tap("\(computer.name), all computers") { nav.sheet = .computers }
                }
            }.padding(.horizontal, 10).padding(.vertical, 4)
        }
        .task(id: query) {
            let wanted = query.trimmingCharacters(in: .whitespaces)
            guard wanted.count > 1, (try? await Task.sleep(for: .milliseconds(180))) != nil else { return }
            store.request("search", ["query": wanted])
            store.command("files", ["query": wanted])
        }
        .onChange(of: [waiting, working]) {
            if filter == .blocked && waiting == 0 || filter == .working && working == 0 { filter = nil }
        }
    }

    private func show(_ place: Place) { withAnimation(nav.still ? nil : .glide) { nav.place = place } }

    private func count(_ text: String, _ mark: Mark) -> some View {
        let on = filter == mark
        return HStack(spacing: 7) {
            MarkView(mark: mark)
            Text(text).type(13, on ? .ink : .soft)
        }.padding(.horizontal, 12).frame(height: 32)
            .lit(on ? .row : .quiet, 16)
            // Easier to hit than it looks.
            .frame(height: 44)
            .tap { filter = filter == mark ? nil : mark }
    }

    /// The keyboard would stay over what was found.
    private func leaveSearch() { query = ""; putKeyboardAway() }

    @ViewBuilder private func view(_ row: Row, isFirst: Bool) -> some View {
        switch row {
        case .label(let text): Text(text).type(13, .muted, .medium).padding(EdgeInsets(top: isFirst ? 8 : 16, leading: 12, bottom: 6, trailing: 0))
        case .project(let folder, let folded, let more, let mark): project(folder, folded, more, mark).padding(.top, isFirst ? 0 : 10)
        case .chat(let session, let away, let snippet):
            ChatRow(session: session, away: away, snippet: snippet) { store.open(session.sid); leaveSearch(); nav.showSidebar(false) }
        case .there(let computer, let session):
            ChatRow(session: session, away: true, snippet: nil, holds: false) { store.show(session.sid, of: computer.id); leaveSearch() }
        case .go(let to): Option(to.name, to.detail, icon: to.icon) { leaveSearch(); to.act() }
        case .rest(let name, let count):
            Text(name == "later" ? later ? "Hide those for later" : "\(count) for later" : name == "older" ? older ? "Hide older projects" : "\(count) older projects" : archived ? "Hide archived" : "\(count) archived")
                .type(13, .muted, .medium).padding(12).frame(maxWidth: .infinity, alignment: .leading)
                .press { switch name { case "later": later.toggle(); case "older": older.toggle(); default: archived.toggle() } }
        }
    }

    private func project(_ folder: String, _ folded: Bool, _ more: Int?, _ mark: Mark?) -> some View {
        HStack(spacing: 10) {
            HStack(spacing: 10) {
                ProjectTile(folder: folder, more: store.withTerminal.contains(folder))
                HStack(spacing: 6) {
                    Text(projectName(folder)).type(14, .soft, .medium).lineLimit(1)
                    if folded { Icon("right", 13, .faint) }
                }.frame(maxWidth: .infinity, alignment: .leading)
                if let mark { MarkView(mark: mark) }
            }.padding(.leading, 12).frame(height: 44).press(onHold: { nav.sheet = .project(folder) }) { store.prefs.fold(folder) }
                .accessibilityHint("Hold to change its colour or start a chat here")
            if let more {
                Text(more == 0 ? "Less" : "\(more) more").type(13, .faint).padding(6)
                    .tap { if more == 0 { unfolded.remove(folder) } else { unfolded.insert(folder) } }
            }
            RoundButton("plus", "New chat in \(projectName(folder))", glyph: 17, color: .muted) { store.newChat(folder); nav.showSidebar(false) }
        }
    }

    private func rows() -> [Row] {
        let all = store.sessions.filter { $0.by == nil && (!$0.isDraft || $0.sid == store.open) }
        let query = query.trimmingCharacters(in: .whitespaces)
        if !query.isEmpty { return search(query, all) + goes(query) }
        // What the other computers have to say, by computer.
        func there(_ keep: (Session) -> Bool) -> [Row] {
            store.others.flatMap { computer -> [Row] in
                let some = computer.sessions.filter(keep)
                return some.isEmpty ? [] : [.label("On \(computer.name)")] + some.map { .there(computer, $0) }
            }
        }
        if let filter { return all.filter { store.markOf($0) == filter }.map { .chat($0, away: true, snippet: nil) } + there { (filter == .blocked) == $0.blocked } }
        func matters(_ session: Session) -> Bool { session.sid == store.open || store.markOf(session) != nil }
        let now = Date.now.timeIntervalSince1970 * 1000
        func recent(_ session: Session) -> Bool { now - session.mtime < recentTime }
        func isPut(_ session: Session) -> Bool { session.later != nil && session.sid != store.open && !session.blocked }
        let put = all.filter(isPut), stays = all.filter { !isPut($0) }
        let away = stays.filter { $0.archived && !matters($0) }
        let here = stays.filter { !$0.archived || matters($0) }
        var rows: [Row] = [], late: [Row] = [], hidden = 0
        let pinned = here.filter(\.pinned)
        if !pinned.isEmpty { rows.append(.label("Pinned")) }
        rows += pinned.map { .chat($0, away: true, snippet: nil) }
        rows += there { _ in true }
        var order: [String] = [], groups: [String: [Session]] = [:]
        for session in here where !session.pinned {
            let folder = projectName(session.folder) == "Scratch" ? "" : session.folder
            if groups[folder] == nil { order.append(folder) }
            groups[folder, default: []].append(session)
        }
        for folder in order {
            let chats = groups[folder]!
            let lately = chats.contains { recent($0) || matters($0) }
            if !lately {
                hidden += 1
                if !older { continue }
            }
            let folded = store.prefs.folded.contains(folder), whole = unfolded.contains(folder)
            let brief = chats.enumerated().filter { ix, chat in matters(chat) || (ix < perProject && (recent(chat) || !lately)) }.map(\.element)
            let more = brief.count < chats.count && !folded ? (whole ? 0 : chats.count - brief.count) : nil
            let mark = folded ? chats.compactMap(store.markOf).min { $0.rawValue < $1.rawValue } : nil
            var group: [Row] = [.project(folder, folded: folded, more: more, mark: mark)]
            if !folded { group += (whole ? chats : brief).map { .chat($0, away: false, snippet: nil) } }
            if lately { rows += group } else { late += group }
        }
        if hidden > 0 { rows.append(.rest("older", hidden)) }
        rows += late
        if !put.isEmpty {
            rows.append(.rest("later", put.count))
            if later { rows += put.map { .chat($0, away: true, snippet: nil) } }
        }
        if !away.isEmpty {
            rows.append(.rest("archived", away.count))
            if archived { rows += away.map { .chat($0, away: true, snippet: nil) } }
        }
        return rows
    }

    /// What a search leads to beside chats: what is open in the project, its files, and what one can do.
    private func goes(_ query: String) -> [Row] {
        let words = query.lowercased().split(separator: " ").map(String.init)
        func fits(_ text: String) -> Bool {
            let parts = text.lowercased().split { " /:.-".contains($0) }
            return words.allSatisfy { word in parts.contains { $0.hasPrefix(word) } }
        }
        func here(_ act: @escaping () -> Void) -> () -> Void { { nav.showSidebar(false); act() } }
        var seen: Set<String> = []
        let open = store.openNow.all.filter { $0.kind != "sid" && $0.kind != "chat" && fits($0.title) && seen.insert($0.id).inserted }
            .map { one in Destination(id: "open " + one.id, name: one.title, detail: "Open in \(projectName(store.meta.folder))", icon: one.icon, act: here { nav.go(store, one.id) }) }
        var acts: [Destination] = []
        func add(_ name: String, _ detail: String, _ icon: String, _ act: @escaping () -> Void) {
            if fits(name + " " + detail) { acts.append(Destination(id: name, name: name, detail: detail, icon: icon, act: act)) }
        }
        add("New chat", "", "compose", here { store.newChat() })
        add("New terminal", "", "terminal", here { store.command("terminal_new"); nav.show(.terminal) })
        add("Changes", "What is not committed, and pull requests", "changes", here { nav.show(.changes) })
        add("Files", "", "folder", here { nav.show(.files) })
        add("Browser", "", "globe", here { nav.show(.browser) })
        add("Open a block", "", "puzzle", here { store.chooseView(nil); nav.show(.plugins) })
        add("Model, thinking and access", "Of this chat", "sliders", here { nav.sheet = .models })
        if store.meta.usage != nil { add("Usage and context", "What is left of your plans", "pie", here { nav.sheet = .usage }) }
        add("Saved prompts", "", "star", here { nav.sheet = .prompts(nil) })
        add("Issues from GitHub", "", "target", here { nav.sheet = .issues })
        add("Work in another folder", "", "folder", here { nav.sheet = .folders })
        add("All agents", "Who needs you, works or is done", "board") { show(.agents) }
        if store.withAccounts.contains(store.meta.agent) { add("Account of the agent", "Another sign-in, such as one for work", "user", here { nav.sheet = .accounts }) }
        add("Schedules", "", "clock") { show(.schedules) }
        add("Settings", "", "settings") { show(.settings) }
        add("Computers", "Go to another one, or connect one", "laptop") { nav.sheet = .computers }
        add("Add an agent", "", "plus") { nav.sheet = .newAgent }
        add("Keys above the keyboard", "In terminals", "keyboard") { nav.sheet = .keys }
        add("Text and cursor of terminals", "", "terminal") { nav.sheet = .terminalText }
        add("Theme of terminals", "", "eye") { nav.sheet = .looks(true) }
        add("Dictation", "What writes down what you say", "mic") { nav.sheet = .dictation }
        let files = store.files.query != query ? [] : store.files.paths.prefix(6).map { path in
            Destination(id: "file " + path, name: fileName(path), detail: folderName(path), icon: "file", act: here {
                if !store.look(path) && !store.openByPlugin(path) { store.readFile(path); nav.show(.files) }
            })
        }
        func part(_ name: String, _ all: [Destination]) -> [Row] { all.isEmpty ? [] : [.label(name)] + all.map { .go($0) } }
        return part("Open", open) + part("Go to", acts) + part("Files", Array(files))
    }

    private func search(_ query: String, _ all: [Session]) -> [Row] {
        let query = query.lowercased(), words = query.split(separator: " ").map(String.init)
        func begins(_ text: String, _ word: String) -> Bool {
            text.split { !$0.isLetter && !$0.isNumber }.contains { $0.hasPrefix(word) } || text.hasPrefix(word)
        }
        func rank(_ session: Session) -> Int? {
            let title = session.title.lowercased(), folder = projectName(session.folder).lowercased()
            if title.hasPrefix(query) { return 0 }
            if words.allSatisfy({ begins(title, $0) }) { return 1 }
            if words.allSatisfy({ begins(title, $0) || begins(folder, $0) }) { return 2 }
            return words.allSatisfy { title.contains($0) || folder.contains($0) } ? 3 : nil
        }
        let named = all.enumerated().compactMap { ix, session in rank(session).map { ($0, ix, session) } }
            .sorted { ($0.0, $0.1) < ($1.0, $1.1) }.map(\.2)
        let ids = Set(named.map(\.sid))
        let heard: [Row] = store.found.query.lowercased() != query ? [] : store.found.chats.compactMap { hit in
            ids.contains(hit.sid) ? nil : all.first { $0.sid == hit.sid }.map { .chat($0, away: true, snippet: hit.snippet) }
        }
        return named.prefix(60).map { .chat($0, away: true, snippet: nil) } + (heard.isEmpty ? [] : [.label("In messages")] + heard)
    }
}

private struct ChatRow: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    let session: Session, away: Bool, snippet: String?
    /// Whether there is a menu for it.
    var holds = true
    let onTap: () -> Void

    var body: some View {
        let mark = store.markOf(session), isOpen = store.open == session.sid
        HStack(spacing: 10) {
            if away { ProjectTile(folder: session.folder) }
            VStack(alignment: .leading, spacing: 1) {
                Text(session.title).type(15, isOpen || mark != nil ? .ink : .soft, isOpen ? .medium : .regular).lineLimit(1)
                if let detail = snippet ?? (mark == .blocked || mark == .working ? doing : nil) {
                    Text(detail).type(12.5, mark == .blocked ? .soft : .faint).lineLimit(1)
                }
            }.frame(maxWidth: .infinity, alignment: .leading)
            if session.helpers > 0 { HStack(spacing: 3) { Icon("parallel", 14, .muted); Text("\(session.helpers)").type(12.5, .muted) } }
            if session.muted { Icon("mute", 14, .faint) }
            if session.worktree != nil { Icon("branch", 14, .faint) }
            if session.agent != "pi" { Icon("agent-" + session.agent, 14, .faint) }
            if let mark { MarkView(mark: mark) } else { Text(session.later?.says ?? ago(session.mtime)).type(12.5, .faint) }
        }
        .padding(.horizontal, 14).padding(.vertical, 8).frame(minHeight: 44)
        .background { if isOpen { Pane(lit: .row, corner: 12) } }
        .press(12, onHold: holds ? { nav.sheet = .chat(session) } : nil, onTap: onTap)
        .accessibilityHint("Hold for pin, rename, archive or remove")
    }

    private var doing: String { session.doing }
}

extension Session {
    /// Commands tend to start by going somewhere, which says nothing about what they do.
    var doing: String {
        var rest = activity.trimmingCharacters(in: .whitespacesAndNewlines)
        while rest.hasPrefix("cd ") || rest.hasPrefix("export ") {
            guard let cut = rest.firstRange(of: /&&|;|\n/) else { return "Running a command" }
            rest = rest[cut.upperBound...].trimmingCharacters(in: .whitespacesAndNewlines)
        }
        return rest.isEmpty ? "Working" : rest
    }
}

/// The computers of this phone: which one is looked at, and what the others have to say.
struct ComputersSheet: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav

    var body: some View {
        VStack(spacing: 0) {
            SheetTitle("Computers")
            ForEach(store.computers) { computer in
                Option(computer.name, says(computer), icon: "laptop", chosen: computer.id == store.current) {
                    if computer.id != store.current { store.select(computer.id) }
                    nav.sheet = nil
                }
            }
            Option("Connect another computer", icon: "plus") { go(.pair) }
            Option("Settings", icon: "settings") { go(.settings) }
        }.padding(.horizontal, 8)
    }

    private func go(_ place: Place) {
        nav.sheet = nil
        withAnimation(nav.still ? nil : .glide) { nav.place = place }
    }

    private func says(_ computer: Computer) -> String {
        if computer.id == store.current { return store.connected ? "Connected" : "Connecting…" }
        guard let other = store.others.first(where: { $0.id == computer.id }), other.connected else { return "Cannot be reached right now" }
        let waits = other.sessions.count(where: \.blocked), works = other.sessions.count { $0.busy && !$0.blocked }
        let news = other.sessions.count { $0.unread && !$0.blocked && !$0.busy }
        let said = [waits > 0 ? "\(waits) need\(waits == 1 ? "s" : "") you" : nil, works > 0 ? "\(works) working" : nil, news > 0 ? "\(news) new" : nil].compactMap(\.self)
        return said.isEmpty ? "Nothing to do there" : said.joined(separator: " · ")
    }
}

struct MarkView: View {
    let mark: Mark

    var body: some View {
        switch mark {
        case .blocked: Dot(.working).accessibilityLabel("Needs you")
        case .working: Working(dot: 4)
        case .unseen: Dot(.accent).accessibilityLabel("New")
        }
    }
}
