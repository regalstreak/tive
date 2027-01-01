import SwiftUI

/// Steps shown as they are; longer stretches of work fold.
private let foldAt = 3

/// One thing in the list: something said, or a stretch of work.
private enum Item: Identifiable {
    case said(Message)
    case work([Message], live: Bool)

    var id: String {
        switch self {
        case .said(let message): message.id
        case .work(let steps, _): "work " + steps[0].id
        }
    }

    /// Also itself.
    func has(_ id: String) -> Bool {
        if id == self.id { return true }
        switch self {
        case .said(let message): return message.id == id
        case .work(let steps, _): return steps.contains { $0.id == id }
        }
    }

    var first: Message? {
        switch self {
        case .said(let message): message
        case .work(let steps, _): steps.first
        }
    }

    static func all(_ messages: [Message], busy: Bool, started: [String: [Started]]) -> [Item] {
        var out: [Item] = [], steps: [Message] = []
        for message in messages {
            if message.isActivity && started[message.id] == nil { steps.append(message); continue }
            if !steps.isEmpty { out.append(.work(steps, live: false)); steps = [] }
            out.append(.said(message))
        }
        if !steps.isEmpty { out.append(.work(steps, live: busy)) }
        return out
    }

    /// Whoever answers says so once, before the first that comes after a prompt.
    static func heads(_ messages: [Message]) -> Set<String> {
        let isPrompt = { (message: Message) in message.role == "user" && message.notice == nil }
        return Set(zip(messages, messages.dropFirst()).filter { isPrompt($0) && !isPrompt($1) }.map { $1.id })
    }
}

struct ChatPage: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav

    var body: some View {
        let isNew = store.messages.isEmpty && !store.loading
        // Not a group: that would make a new message box, without the keyboard, for each of these.
        ZStack {
            if isNew && store.defaultCwd.isEmpty {
                // Never connected yet.
                VStack { if store.refused == nil { Working() } }.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if isNew {
                Welcome().frame(maxWidth: .infinity, maxHeight: .infinity).contentShape(Rectangle()).onTapGesture { putKeyboardAway() }
            } else {
                Talk().id(store.open)
            }
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            VStack(spacing: 0) {
                Header(isNew: isNew)
                Lost()
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) { Composer() }
        .modifier(Following())
    }
}

/// What was said and done, with its end in sight as it grows, unless someone looks elsewhere.
private struct Talk: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @State private var place = ScrollPosition(edge: .bottom)
    @State private var following = true
    @State private var atEnd = true
    @State private var held = false
    @State private var keeper = Keeper()
    @State private var isNear = false
    @State private var opened: Set<String> = []

    var body: some View {
        let items = Item.all(store.messages, busy: store.meta.busy, started: store.started), heads = Item.heads(store.messages)
        ScrollView {
            // Not a lazy one, but see `Kept`: that only guesses how high things are, and at times shows a place where nothing is.
            VStack(alignment: .leading, spacing: 0) {
                if store.earlier > 0 { Working().frame(maxWidth: .infinity).padding(16) }
                ForEach(items) { item in
                    Kept {
                        if heads.contains(where: item.has) { Head(own: item.first?.agent) }
                        switch item {
                        case .said(let message) where store.started[message.id] != nil: Agents(message: message.id)
                        case .said(let message): Said(message: message).equatable().environment(\.writing, message.streaming).modifier(Written(streaming: message.streaming))
                        case .work(let steps, let live): Work(id: item.id, steps: steps, live: live, opened: opened.filter(item.has), onToggle: toggle).equatable()
                        }
                    }
                }
                Tail().padding(.horizontal, 18).padding(.bottom, 10).column().id("tail")
            }.scrollTargetLayout().background { Finder { keeper.watch($0) } }
        }
        .scrollPosition($place)
        .defaultScrollAnchor(.bottom, for: .initialOffset)
        .defaultScrollAnchor(.top, for: .alignment)
        // What is opened opens downwards.
        .defaultScrollAnchor(following ? .bottom : .top, for: .sizeChanges)
        .scrollDismissesKeyboard(.interactively)
        .onScrollGeometryChange(for: Bool.self) { room in
            room.contentSize.height + room.contentInsets.bottom - room.visibleRect.maxY < 80
        } action: { _, now in
            atEnd = now
        }
        .onScrollGeometryChange(for: Bool.self) { $0.visibleRect.minY < 1500 } action: { _, near in isNear = near; if near { loadEarlier() } }
        // Not by a finger, as VoiceOver scrolls. What only grew is back at the end at once.
        .task(id: atEnd) {
            if atEnd { return }
            try? await Task.sleep(for: .milliseconds(500))
            if !Task.isCancelled && !atEnd { following = false }
        }
        .onScrollPhaseChange { _, phase in
            if phase == .interacting { following = false; held = false }
            if phase == .idle && !held { following = atEnd }
        }
        .onChange(of: store.earlier) { Task { try? await Task.sleep(for: .milliseconds(250)); keeper.prepending = false; if isNear { loadEarlier() } } }
        // Saying something is a reason to look at the end again.
        .onChange(of: store.messages.last?.id) { if store.messages.last?.role == "user" { goToEnd() } }
        .overlay(alignment: .bottom) {
            if !atEnd && !following {
                Icon("arrow-down", 20, .soft).frame(width: 40, height: 40).glass(Circle()).tap("To the end", onTap: goToEnd)
                    .padding(.bottom, 6).transition(.opacity.combined(with: .scale(scale: 0.8)))
            }
        }
        .animation(.glide, value: atEnd || following)
        .safeAreaInset(edge: .top, spacing: 0) { if nav.finding { FindBar { go(to: $0, items) } } }
    }

    private func loadEarlier() {
        if store.earlier == 0 || keeper.prepending { return }
        keeper.prepending = true
        let was = store.earlier
        store.loadEarlier()
        // An answer that never comes must not wedge the chat: let a later scroll ask again.
        Task {
            try? await Task.sleep(for: .seconds(4))
            if !Task.isCancelled && store.earlier == was { keeper.prepending = false }
        }
    }

    private func goToEnd() {
        (following, held) = (true, false)
        withAnimation(.glide) { place.scrollTo(edge: .bottom) }
    }

    /// Opened by hand, it is what is now looked at.
    private func toggle(_ id: String) {
        (following, held) = (false, true)
        // The list has to know of it before anything grows.
        DispatchQueue.main.async {
            withAnimation(.glide) { if opened.remove(id) == nil { opened.insert(id) } }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { if held { held = false; following = atEnd } }
        }
    }

    private func go(to message: String, _ items: [Item]) {
        guard let item = items.first(where: { $0.has(message) }) else { return }
        (following, held) = (false, true)
        withAnimation(.glide) { place.scrollTo(id: item.id, anchor: .top) }
    }
}

/// What is added above pushes nothing, also while the list still glides, which SwiftUI knows no way for.
private final class Keeper {
    var prepending = false
    private weak var list: UIScrollView?
    private var watching: NSKeyValueObservation?

    func watch(_ list: UIScrollView) {
        if self.list === list { return }
        self.list = list
        watching = list.observe(\.contentSize, options: [.old, .new]) { [weak self] list, change in
            guard let self, prepending, let old = change.oldValue?.height, let new = change.newValue?.height, new > old else { return }
            list.contentOffset.y += new - old
        }
    }
}

/// Finds the scroller that it is in.
private struct Finder: UIViewRepresentable {
    let onFound: (UIScrollView) -> Void

    func makeUIView(context: Context) -> Seeker { Seeker() }
    func updateUIView(_ view: Seeker, context: Context) { view.onFound = onFound }

    final class Seeker: UIView {
        var onFound: (UIScrollView) -> Void = { _ in }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            isUserInteractionEnabled = false
            var up = superview
            while let now = up {
                if let list = now as? UIScrollView { return DispatchQueue.main.async { self.onFound(list) } }
                up = now.superview
            }
        }
    }
}

/// Glides as it is written, up to the buttons that come at its end.
private struct Written: ViewModifier {
    let streaming: Bool
    @State private var was = false

    func body(content: Content) -> some View {
        content.modifier(Grows(on: streaming || was)).onChange(of: streaming, initial: true) {
            if streaming { was = true } else if was { Task { try? await Task.sleep(for: .milliseconds(500)); was = false } }
        }
    }
}

/// Something in the list. Far from the screen, only its exact height is left of it, so that long chats cost little.
private struct Kept<Content: View>: View {
    @ViewBuilder let content: Content
    @State private var size = CGSize.zero
    @State private var width: CGFloat = 0
    @State private var isNear = true

    var body: some View {
        Group {
            // Turned to its side, the phone makes it another height.
            if isNear || size.height == 0 || size.width != width {
                VStack(alignment: .leading, spacing: 0) { content }.frame(maxWidth: .infinity, alignment: .leading)
                    .onGeometryChange(for: CGSize.self) { $0.size } action: { size = $0; width = $0.width }
            } else {
                Color.clear.frame(maxWidth: .infinity).frame(height: size.height).onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            }
        }
        .padding(.horizontal, 18).column()
        .onGeometryChange(for: Bool.self) { room in
            let spot = room.frame(in: .scrollView)
            return spot.maxY > -1800 && spot.minY < 2700
        } action: { isNear = $0 }
    }
}

private struct Header: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @State private var behind = false
    let isNew: Bool

    var body: some View {
        let meta = store.meta
        HStack(spacing: 4) {
            RoundButton("sidebar", "Chats", size: 38, glyph: 19, color: .ink, lit: .quiet) { nav.showSidebar(true) }
                .overlay(alignment: .topTrailing) {
                    let urgent = store.sessions.contains { $0.sid != store.open && [.blocked, .unseen].contains(store.markOf($0)) }
                    if urgent { Dot(.working).padding(5).allowsHitTesting(false) }
                }
            if isNew {
                if behind && !store.defaultCwd.isEmpty { catchingUp }
                Spacer()
            } else {
                VStack(alignment: .leading, spacing: 1) {
                    Text(meta.title).type(15, .ink, .semibold).lineLimit(1)
                    if behind { catchingUp } else {
                        HStack(spacing: 5) {
                            ProjectTile(folder: meta.folder, size: 14)
                            Text(projectName(meta.folder)).type(12.5, .muted).lineLimit(1)
                            if let branch = meta.branch {
                                Icon("branch", 12, .faint)
                                Text(branch.replacing("tive/", with: "", maxReplacements: 1)).type(12.5, .faint).lineLimit(1)
                            }
                        }
                    }
                }.frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 4)
                    .tap(shrink: 1) { if let session = store.sessions.first(where: { $0.sid == store.open }) { nav.sheet = .chat(session) } }
                    .accessibilityHint("Chat menu").accessibilityIdentifier("chat-menu")
                if let share = meta.usage?.share {
                    Ring(share: share, color: share > 0.8 ? .working : .muted).frame(width: 44, height: 44).tap("Context") { nav.sheet = .usage }
                }
                if let changes = meta.changes, changes.files > 0 {
                    Counts(added: changes.additions, removed: changes.deletions).padding(.horizontal, 12).frame(height: 34)
                        .lit(.quiet, 17).frame(height: 44).tap("Changes") { nav.show(.changes) }
                }
                RoundButton("panel", "Files, browser and terminal", size: 38, glyph: 19, color: .ink, lit: .quiet) { nav.show(nav.tool) }
            }
        }
        .padding(EdgeInsets(top: 2, leading: 8, bottom: 14, trailing: 10))
        .background {
            LinearGradient(stops: [.init(color: .canvas, location: 0.88), .init(color: .canvas.opacity(0), location: 1)], startPoint: .top, endPoint: .bottom)
                .ignoresSafeArea(edges: .top)
        }
        // What is quick needs no telling.
        .task(id: store.behind) {
            if store.behind { try? await Task.sleep(for: .milliseconds(300)) }
            if !Task.isCancelled { withAnimation(.glide) { behind = store.behind } }
        }
    }

    /// What is shown may be old, until the computer has answered.
    private var catchingUp: some View {
        HStack(spacing: 7) {
            Working(dot: 3.5)
            Text("Catching up").type(12.5, .muted)
        }
    }
}

private struct FindBar: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @State private var query = ""
    @State private var at = 0
    @FocusState private var focus: Bool
    let onFound: (String) -> Void

    var body: some View {
        let found = store.matches.at
        HStack(spacing: 0) {
            Search(query: $query, hint: "Find in chat", focus: $focus)
            if !query.isEmpty { Text(found.isEmpty ? "None" : "\(found.count - at)/\(found.count)").type(13, .muted).padding(.leading, 10) }
            RoundButton("up", "Earlier", size: 38, glyph: 17) { if at > 0 { at -= 1 } }
            RoundButton("down", "Later", size: 38, glyph: 17) { if at < found.count - 1 { at += 1 } }
            RoundButton("close", "Close", size: 38, glyph: 16) { nav.finding = false; store.find("") }
        }
        .padding(.horizontal, 12).padding(.bottom, 8).background(Color.canvas)
        .onAppear { focus = true }
        .task(id: query) { if (try? await Task.sleep(for: .milliseconds(200))) != nil { store.find(query) } }
        .onChange(of: found) { at = max(found.count - 1, 0); go() }
        .onChange(of: at) { go() }
        // Loading what is not here yet changes how many are, and so tries again.
        .onChange(of: store.earlier) { go() }
    }

    private func go() {
        let found = store.matches.at
        guard found.indices.contains(at) else { return }
        if found[at] < store.earlier { return store.loadBackTo(found[at]) }
        let ix = found[at] - store.earlier
        if store.messages.indices.contains(ix) { onFound(store.messages[ix].id) }
    }
}

/// Says so when the computer cannot be reached, once that is more than a blink.
private struct Lost: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @State private var late = false

    var body: some View {
        VStack {
            if store.refused != nil || (!store.connected && late) {
                HStack(spacing: 12) {
                    Dot(.working)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(store.refused != nil ? "Not let in" : "Cannot reach your computer").type(14, .ink, .medium)
                        Text(store.refused ?? "Is it awake and online? Trying again…").type(13, .muted)
                    }.frame(maxWidth: .infinity, alignment: .leading)
                    if store.refused != nil { Pill("Pair", height: 36) { withAnimation(nav.still ? nil : .glide) { nav.place = .pair } } }
                    else { Pill("Try again", height: 36) { store.wake() } }
                }.padding(14).lit(.card, 18)
                   .padding(.horizontal, 16).appears()
            }
        }
        .animation(.glide, value: late).animation(.glide, value: store.connected)
        .task(id: store.connected) {
            late = false
            try? await Task.sleep(for: .seconds(3.5))
            if !Task.isCancelled { late = true }
        }
    }
}

private struct Welcome: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav

    var body: some View {
        let meta = store.meta
        VStack(spacing: 8) {
            if let from = meta.carriedFrom {
                HStack(spacing: 10) {
                    Text("Go on with").type(25, .ink, .medium)
                    Icon("agent-" + meta.agent, 24, .ink)
                    Text(store.agent?.name ?? "").type(25, .ink, .medium)
                }
                Text("It will be told what was said in “\(tidyTitle(from))”").type(14, .muted).multilineTextAlignment(.center)
            } else {
                Text("What should we build in").type(25, .ink, .medium).multilineTextAlignment(.center)
                HStack(spacing: 10) {
                    ProjectTile(folder: meta.folder.isEmpty ? store.defaultCwd : meta.folder, size: 28)
                    Text(projectName(meta.folder.isEmpty ? store.defaultCwd : meta.folder)).type(25, .muted, .medium).lineLimit(1)
                    Icon("down", 16)
                }.padding(8).tap("Choose a folder") { nav.sheet = .folders }
                if store.computers.count > 1 {
                    HStack(spacing: 7) {
                        Icon("laptop", 15, .muted)
                        Text("on \(store.computers.first { $0.id == store.current }?.name ?? "")").type(14, .muted).lineLimit(1)
                    }.padding(.horizontal, 14).frame(height: 34).tap("Choose a computer") { nav.sheet = .folders }
                }
                if meta.changes != nil {
                    HStack(spacing: 7) {
                        Icon("branch", 15, meta.isCopy ? .ink : .muted)
                        Text(meta.isCopy ? "Works in its own copy" : "Works in the project").type(14, meta.isCopy ? .ink : .muted)
                    }.padding(.horizontal, 14).frame(height: 34).background { if meta.isCopy { Pane(lit: .row, corner: 17) } }
                        .tap { store.command("set_worktree", ["on": !meta.isCopy]) }
                }
            }
        }.padding(.horizontal, 28)
    }
}

private struct Said: View, Equatable {
    static func == (a: Said, b: Said) -> Bool { a.message == b.message }

    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    let message: Message

    var body: some View {
        if let notice = message.notice {
            HStack(spacing: 8) { Icon("check", 14, .faint); Text(notice).type(13, .faint).lineLimit(1) }
                .frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 10)
        } else if !message.shows.isEmpty {
            VStack(spacing: 8) { ForEach(message.shows, id: \.path) { FileCard(file: $0) } }.padding(.vertical, 8)
        } else if message.role == "user" {
            VStack(alignment: .trailing, spacing: 8) {
                ForEach(message.files.indices, id: \.self) { Picture(file: message.files[$0]) }
                if !message.text.isEmpty {
                    Text(message.text).type(16).lineSpacing(3).padding(.horizontal, 15).padding(.vertical, 10)
                        .lit(.row, 18)
                        .tap(shrink: 0.985, felt: false, onHold: { nav.sheet = .said(message) }) { putKeyboardAway() }
                        .accessibilityAction(named: "Copy or edit") { nav.sheet = .said(message) }
                }
                Versions(message: message.id)
            }.frame(maxWidth: 320, alignment: .trailing).padding(.leading, 44).frame(maxWidth: .infinity, alignment: .trailing).padding(.top, 22).padding(.bottom, 14)
        } else if message.made {
            VStack(alignment: .leading, spacing: 8) {
                ForEach(message.files.indices, id: \.self) { Picture(file: message.files[$0], about: message.result) }
            }.frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 8)
        } else {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(message.blocks.indices, id: \.self) { ix in
                    let together = ix > 0 && message.blocks[ix].kind == "item" && message.blocks[ix - 1].kind == "item"
                    BlockView(block: message.blocks[ix], of: message.id).padding(.top, ix == 0 ? 0 : together ? 5 : 13)
                }
                if !message.streaming {
                    HStack(spacing: 0) {
                        RoundButton("copy", "Copy", size: 36, glyph: 16, color: .faint) { store.copy(message.text) }
                        let reads = store.aloud.reads == message.id
                        RoundButton(reads ? "stop" : "volume", reads ? "Stop reading" : "Read aloud", size: 36, glyph: 16, color: .faint) { store.readAloud(message.id) }
                        RoundButton("fork", "Branch from here", size: 36, glyph: 16, color: .faint) {
                            store.branch(message.id, edit: false)
                            store.toast = "A branch: the original chat stays as it is"
                        }
                    }.offset(x: -10).padding(.top, 2)
                }
            }.frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 6)
        }
    }
}

/// A prompt that was said in several ways leads to the others.
private struct Versions: View {
    @Environment(Store.self) private var store
    let message: String

    var body: some View {
        if let place = store.meta.versions[message], place.count == 2 {
            let (at, count) = (place[0], place[1])
            HStack(spacing: 0) {
                RoundButton("back", "What came of it before", size: 34, glyph: 14, color: at > 1 ? .soft : .faint) { if at > 1 { go(at - 1) } }
                Text("\(at) of \(count)").type(13, .muted)
                RoundButton("right", "What came of it after", size: 34, glyph: 14, color: at < count ? .soft : .faint) { if at < count { go(at + 1) } }
            }.offset(x: 8)
        }
    }

    private func go(_ to: Int) { store.command("version", ["message": message, "to": to]) }
}

/// A file for the user, wherever they are. Nothing opens by itself.
private struct FileCard: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    let file: ShownFile
    @State private var sharing: URL?
    @State private var getting = false

    var body: some View {
        let thing = store.thing(file.path), save = store.saves.of(thing)
        VStack(spacing: 12) {
            HStack(spacing: 12) {
                FileIcon(thing.name, 20).frame(width: 40, height: 40).background(Color.active, in: .rect(cornerRadius: 12, style: .continuous))
                VStack(alignment: .leading, spacing: 1) {
                    Text(thing.name).type(15, .ink, .medium).lineLimit(1)
                    Text(under(save)).type(13, save == nil ? .faint : .accent).lineLimit(1)
                }.frame(maxWidth: .infinity, alignment: .leading)
            }
            HStack(spacing: 8) {
                Pill("Open", wide: true) { open() }
                Pill("Save", wide: true, enabled: save == nil) { store.saves.start(thing) }
                Pill("Share", wide: true, enabled: !getting) {
                    getting = true
                    Task {
                        do { sharing = try await store.saves.copy(thing) } catch { store.toast = "Could not get \(thing.name): \(error.localizedDescription)" }
                        getting = false
                    }
                }
            }
        }
        .padding(12).lit(.card, 16).tap("Open \(thing.name)", shrink: 0.985) { open() }
        .sheet(item: $sharing) { Sharing(file: $0).presentationDetents([.medium, .large]) }
    }

    private func open() {
        if store.look(file.path) { return }
        let folder = store.meta.cwd ?? ""
        store.readFile(file.path.hasPrefix(folder + "/") ? String(file.path.dropFirst(folder.count + 1)) : file.path)
        nav.show(.files)
    }

    private func under(_ save: Save?) -> String {
        guard let save else { return megabytes(file.size) }
        if save.saved != nil { return "In Files, under Tive" }
        return save.size == 0 ? "Saving…" : "Saving \(save.got * 100 / save.size)%"
    }
}

/// Who answers.
private struct Head: View {
    @Environment(Store.self) private var store
    let own: String?

    var body: some View {
        HStack(spacing: 8) {
            let id = own ?? store.meta.agent
            Icon("agent-" + id, 16, .soft)
            Text(store.agents.first { $0.id == id }?.name ?? id).type(13.5, .muted, .medium)
        }.frame(maxWidth: .infinity, alignment: .leading).padding(.top, 2).padding(.bottom, 6)
    }
}

/// The agents that a message started.
private struct Agents: View {
    @Environment(Store.self) private var store
    let message: String

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(store.started[message] ?? []) { AgentCard(message: message, agent: $0) }
        }.padding(.vertical, 8)
    }
}

/// An agent that this chat started: what it does and asks, and the pictures it made.
private struct AgentCard: View {
    @Environment(Store.self) private var store
    let message: String, agent: Started

    var body: some View {
        let isCode = agent.verb.hasPrefix("wants")
        VStack(alignment: .leading, spacing: 8) {
            VStack(alignment: .leading, spacing: 12) {
                HStack(spacing: 12) {
                    Icon("agent-" + agent.agent, 18, agent.state == "waiting" ? .working : agent.state == "failed" ? .removed : .soft)
                        .frame(width: 36, height: 36).background(Color.active, in: .rect(cornerRadius: 11, style: .continuous))
                    VStack(alignment: .leading, spacing: 1) {
                        HStack(spacing: 5) {
                            Text(agent.name).type(15, .ink, .semibold).lineLimit(1)
                            Text(agent.verb).type(15, .muted).lineLimit(1)
                        }
                        Text(agent.about).type(isCode ? 13 : 14.5, .ink, mono: isCode).lineLimit(isCode ? 3 : 1)
                        if !isCode && agent.made.isEmpty && !agent.detail.isEmpty {
                            Text(agent.detail.replacing("\n", with: " ")).type(13, .faint).lineLimit(1)
                        }
                    }.frame(maxWidth: .infinity, alignment: .leading)
                    if agent.state == "working" {
                        VStack(alignment: .trailing, spacing: 5) {
                            if agent.since > 0 {
                                TimelineView(.periodic(from: .now, by: 1)) { now in Text(time(now.date)).type(12.5, .faint).monospacedDigit() }
                            }
                            Working()
                        }
                    }
                    if agent.runs { RoundButton("stop", "Stop it", size: 36, glyph: 15) { store.command("block_close", ["block": agent.id]) } }
                }
                if agent.state == "waiting", let dialog = agent.dialog {
                    let options = dialog.method == "confirm" ? ["Allow", "Deny"] : dialog.options
                    ForEach(options.indices, id: \.self) { ix in
                        Pill(options[ix], primary: ix == 0, wide: true) { store.answer(agent, options[ix]) }
                    }
                }
                if agent.state == "failed" {
                    Pill("Try again", wide: true) { store.command("block_tell", ["block": agent.id, "text": "Try again.", "tells": true]) }
                }
            }
            .padding(12).lit(.card, 16).tap("Open what \(agent.name) does", shrink: 0.985) { store.open(agent.id) }
            ForEach(agent.made, id: \.self) { Picture(file: Attached(picture: $0, of: message), about: agent.title) }
        }
    }

    private func time(_ now: Date) -> String {
        let seconds = max(0, Int(now.timeIntervalSince1970 - agent.since / 1000))
        return seconds < 60 ? "\(seconds)s" : "\(seconds / 60)m \(seconds % 60)s"
    }
}

// MARK: Work on the way to an answer

private func kindOf(_ step: Message) -> String {
    switch step.tool {
    case nil: "thought"
    case "bash": "ran"
    case "read": "read"
    case "edit", "write": "edited"
    case "grep", "find", "ls": "searched"
    default: "used"
    }
}

private func summary(_ steps: [Message]) -> String {
    let tools = steps.filter { $0.tool != nil }
    func count(_ kind: String, _ verb: String, _ one: String, _ many: String) -> String? {
        let count = tools.count { kindOf($0) == kind }
        return count == 0 ? nil : "\(verb) \(count) \(count == 1 ? one : many)"
    }
    let files = Set(tools.filter { kindOf($0) == "edited" }.map(\.path)).count
    let text = [
        files > 0 ? "edited \(files) \(files == 1 ? "file" : "files")" : nil, count("read", "read", "file", "files"),
        count("ran", "ran", "command", "commands"), count("searched", "searched", "time", "times"),
        count("used", "used", "other tool", "other tools"),
    ].compactMap { $0 }.joined(separator: ", ")
    return text.isEmpty ? "Thought" : text.prefix(1).uppercased() + text.dropFirst()
}

private struct Work: View, Equatable {
    static func == (a: Work, b: Work) -> Bool { a.live == b.live && a.opened == b.opened && a.steps == b.steps }

    let id: String, steps: [Message], live: Bool, opened: Set<String>, onToggle: (String) -> Void

    var body: some View {
        let folds = steps.count > foldAt, isOpen = opened.contains(id)
        let shown = !folds || isOpen ? steps[...] : live ? steps.suffix(2) : []
        VStack(alignment: .leading, spacing: 0) {
            if folds {
                HStack(spacing: 6) {
                    Text(summary(steps)).type(14.5, .muted).lineLimit(1)
                    Icon(isOpen ? "down" : "right", 13, .faint)
                }.padding(.vertical, 7).frame(maxWidth: .infinity, alignment: .leading).tap(shrink: 0.99) { onToggle(id) }
            }
            ForEach(shown) { step in Step(step: step, isOpen: opened.contains(step.id)) { onToggle(step.id) }.transition(.opacity) }
        }.padding(.vertical, 4)
    }
}

private struct Step: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    let step: Message, isOpen: Bool, onToggle: () -> Void

    var body: some View {
        let (icon, name) = look
        let detail = (step.command ?? step.path.map(fileName) ?? "").split(whereSeparator: \.isNewline).first.map(String.init) ?? ""
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 9) {
                HStack(spacing: 9) {
                    Icon(icon, 16, .faint)
                    Text(name).type(14.5, .muted).lineLimit(1).fixedSize()
                    Text(detail).type(14, .faint).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                }.padding(.vertical, 7).tap(shrink: 0.99, onTap: onToggle)
                if isOpen, let path = step.path {
                    Text("Open").type(14, .accent).tap {
                        let cwd = (store.meta.cwd ?? "") + "/"
                        let file = path.hasPrefix(cwd) ? String(path.dropFirst(cwd.count)) : path
                        if !store.look(file) { store.readFile(file); nav.show(.files) }
                    }
                }
                Counts(added: step.added, removed: step.removed)
            }
            if isOpen { ForEach(step.files.indices, id: \.self) { Picture(file: step.files[$0]).padding(.vertical, 4) } }
            if isOpen && !text.allSatisfy(\.isWhitespace) { shown.padding(.vertical, 4).transition(.opacity) }
        }.clipped()
    }

    private var look: (String, String) {
        switch kindOf(step) {
        case "thought": ("thought", step.streaming ? "Thinking" : "Thought")
        case "ran": ("terminal", "Shell")
        case "read": ("file", "Read")
        case "edited": ("edit", step.tool == "write" ? "Write" : "Edit")
        case "searched": ("search", "Search")
        default: ("tool", { $0.prefix(1).uppercased() + $0.dropFirst() }((step.tool ?? "").replacing("_", with: " ")))
        }
    }

    private var text: String { step.tool == nil ? step.thinking : step.diff.isEmpty ? step.result : step.diff }

    private var shown: some View {
        Card {
            if step.tool == "bash", let command = step.command {
                Text(command).type(12.5, .soft, mono: true).padding(EdgeInsets(top: 12, leading: 14, bottom: 0, trailing: 14))
            }
            if step.tool == nil {
                Text(text).type(14, .muted).lineSpacing(3).textSelection(.enabled).padding(14)
            } else {
                ScrollView(.horizontal, showsIndicators: false) { Text(lines).type(12.5, .muted, mono: true).lineSpacing(3).textSelection(.enabled).fixedSize().padding(14) }
            }
        }
    }

    private var lines: AttributedString {
        var out = AttributedString()
        for (ix, line) in text.split(separator: "\n", omittingEmptySubsequences: false).prefix(200).enumerated() {
            var part = AttributedString((ix > 0 ? "\n" : "") + line)
            if !step.diff.isEmpty { if line.hasPrefix("+") { part.foregroundColor = .added } else if line.hasPrefix("-") { part.foregroundColor = .removed } }
            out += part
        }
        return out
    }
}

/// What the agent waits for, or a sign that it is working.
private struct Tail: View {
    @Environment(Store.self) private var store
    @State private var since = Date.now

    var body: some View {
        let meta = store.meta
        Group {
            if let dialog = meta.dialog {
                Asked(dialog: dialog).id(dialog.id)
            } else if let problem = meta.problem, !meta.busy {
                Card {
                    VStack(alignment: .leading, spacing: 4) {
                        HStack(spacing: 9) { Dot(.removed); Text(problem[0]).type(16, .ink, .semibold) }
                        Text(problem[1]).type(14.5, .muted)
                        if !problem[2].isEmpty { Text(problem[2]).type(13, .faint).lineLimit(6).textSelection(.enabled) }
                        Pill("Continue", height: 38) { store.send("Continue", []) }.padding(.top, 8)
                    }.padding(16)
                }.padding(.vertical, 10).appears()
            } else if let note = meta.note {
                Text(note).type(14, .muted).padding(.vertical, 10)
            } else if !store.connected && store.unsent > 0 {
                HStack(spacing: 8) { Icon("clock", 14, .muted); Text("Sent as soon as your computer can be reached").type(14, .muted) }.padding(.vertical, 14)
            } else if meta.busy && store.connected {
                HStack(spacing: 10) {
                    Working()
                    TimelineView(.periodic(from: since, by: 1)) { time in
                        let seconds = Int(time.date.timeIntervalSince(since))
                        if seconds > 2 { Text(seconds < 60 ? "\(seconds)s" : "\(seconds / 60)m \(seconds % 60)s").type(13, .faint).monospacedDigit() }
                    }
                }.padding(.vertical, 14).onAppear { since = .now }
            } else {
                Color.clear.frame(height: 1)
            }
        }.frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct Asked: View {
    @Environment(Store.self) private var store
    let dialog: Dialog
    @State private var text = ""

    var body: some View {
        let isCommand = dialog.title.hasPrefix("Run this")
        Card {
            VStack(alignment: .leading, spacing: 8) {
                Text(dialog.title).type(16, .ink, .semibold)
                if !dialog.message.isEmpty { Text(dialog.message).type(isCommand ? 13.5 : 15, .soft, mono: isCommand).textSelection(.enabled) }
                if dialog.method == "input" {
                    Field(value: $text, hint: "Your answer")
                    HStack(spacing: 8) {
                        Pill("Send", primary: true) { store.answer(text) }
                        Pill("Cancel") { store.answer(nil) }
                    }
                } else if dialog.method == "secret" {
                    Field(value: $text, hint: "Type or paste it here", secret: true)
                    HStack(spacing: 8) {
                        Pill("Give", primary: true) { store.giveSecret(text) }
                        Pill("No") { store.answer("No") }
                    }
                } else {
                    let options = dialog.method == "confirm" ? ["Allow", "Deny"] : dialog.options
                    ForEach(options.indices, id: \.self) { ix in Pill(options[ix], primary: ix == 0, wide: true) { store.answer(options[ix]) } }
                }
            }.padding(16)
        }.padding(.vertical, 10).onAppear { text = dialog.prefill }
    }
}
