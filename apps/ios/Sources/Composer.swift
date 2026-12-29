import SwiftUI

/// What is being written, for the message box and the sheet behind its `+`.
@Observable final class Draft {
    var text = ""
    /// Where the cursor is, in UTF-16. At the end when nothing is said.
    var at: Int?
    var files: [Outgoing] = []

    func put(_ text: String) {
        self.text = text
        at = nil
    }

    private var cursor: String.Index {
        guard let at, at <= text.utf16.count else { return text.endIndex }
        return String.Index(utf16Offset: at, in: text)
    }

    /// The word up to the cursor.
    var word: String {
        let before = text[..<cursor]
        return String(before[(before.lastIndex(where: \.isWhitespace).map(before.index(after:)) ?? before.startIndex)...])
    }

    func replaceWord(_ with: String) {
        let end = cursor, start = text.index(end, offsetBy: -word.count)
        put(text.replacingCharacters(in: start..<end, with: with))
    }

    /// Puts something into the message as a block of code.
    func quote(_ intro: String, _ language: String, _ quoted: String) {
        var fence = "```"
        while quoted.contains(fence) { fence += "`" }
        let before = text.trimmingCharacters(in: .whitespacesAndNewlines)
        put((before.isEmpty ? "" : before + "\n\n") + "\(intro)\n\(fence)\(language)\n\(quoted.trimmingCharacters(in: .newlines))\n\(fence)\n")
    }
}

struct Composer: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @State private var sid: String?
    @State private var focused = false
    /// What the agent did to files since goes back as well.
    @State private var undoesFiles = false

    var body: some View {
        let draft = store.draft
        let meta = store.meta, empty = draft.text.allSatisfy(\.isWhitespace) && draft.files.isEmpty
        VStack(spacing: 8) {
            Suggestions(word: draft.word)
            Running(nav: nav)
            Waiting()
            if nav.editing != nil {
                let changed = store.going?.files ?? 0
                Strip(icon: "edit", text: changed == 0 ? "The replies after it are put aside" : "Also undo \(changed) \(changed == 1 ? "file" : "files")") {
                    HStack(spacing: 4) {
                        if changed > 0 { Toggle("Also undo files", isOn: $undoesFiles).labelsHidden().tint(.accent).scaleEffect(0.8) }
                        RoundButton("close", "Stop editing", size: 36, glyph: 15) { nav.editing = nil; undoesFiles = false; store.stay(); draft.put("") }
                    }
                }
            }
            if let undone = store.undone {
                Strip(icon: "undo", text: undone) { Pill("Bring back", height: 34) { store.command("bring_back") } }
            }
            if let going = store.going, nav.editing == nil { GoingBack(going: going) }
            VStack(spacing: 0) {
                if !draft.files.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) { ForEach(draft.files) { file in Chip(file: file) { draft.files.removeAll { $0.id == file.id } } } }
                            .padding(EdgeInsets(top: 14, leading: 14, bottom: 0, trailing: 14))
                    }
                }
                if store.voice.stage != nil || store.voice.talks != nil { VoiceBar().transition(.opacity) } else {
                Box(tall: focused || !draft.files.isEmpty || !draft.text.isEmpty ? 1 : 0) {
                    MessageField(draft: draft, focused: $focused, corrects: store.prefs.corrects) { pictures in
                        for picture in pictures { add { outgoing("Pasted image", picture) } }
                    }
                    RoundButton("plus", "Add to the message", size: 42, glyph: 21) { nav.sheet = .add }
                    choice(meta.model?.short ?? "Model", .soft, .medium) { nav.sheet = .models }
                    HStack(spacing: 0) {
                        let ways = [meta.thinkingLevel?.capitalized, access.first { $0.id == meta.access }?.name].compactMap(\.self)
                        if !ways.isEmpty { choice(ways.joined(separator: " · ")) { nav.sheet = .models } }
                        Spacer(minLength: 0)
                    }.frame(height: 44)
                    HStack(spacing: 0) {
                    RoundButton("mic", "Dictate", size: 40, glyph: 19) { store.voice.start(nav) }
                    end(empty: empty)
                    }
                }
                }
            }
            .contentShape(RoundedRectangle(cornerRadius: 28)).onTapGesture { if store.voice.stage == nil { focused = true } }
            .glass(RoundedRectangle(cornerRadius: 28, style: .continuous))
        }
        .padding(EdgeInsets(top: 14, leading: 12, bottom: 8, trailing: 12)).column()
        .background {
            // What passes beneath can still be seen, and ends at the edge of the screen.
            LinearGradient(colors: [.canvas.opacity(0), .canvas.opacity(0.85)], startPoint: .top, endPoint: .bottom).ignoresSafeArea().allowsHitTesting(false)
        }
        .animation(.glide, value: store.voice.stage)
        .onAppear { store.sendDraft = send; store.sendDraftAs = { send(whenDone: $0) } }
        .onChange(of: store.speech) { if store.speech != nil && store.voice.isWanted { store.voice.isWanted = false; store.voice.start(nav) } }
        .onChange(of: store.voice.wantsTalk) { if store.voice.wantsTalk { store.voice.start(nav) } }
        .animation(.glide, value: focused).animation(.glide, value: draft.text.isEmpty).animation(.glide, value: draft.files.count)
        .animation(.glide, value: nav.editing?.id).animation(.glide, value: meta.queue).animation(.glide, value: store.blocks)
        // Every chat keeps what was typed in it.
        .onChange(of: store.open, initial: true) { _, next in
            guard let next, next != sid else { return }
            if let sid { store.prefs.keepDraft(sid, draft.text); nav.editing = nil }
            draft.put(store.prefs.draft(next))
            sid = next
        }
        .modifier(Taking(sid: $sid, focused: $focused))
        .onChange(of: draft.text) { before, now in if before.isEmpty && now.count == 1 { store.command("warm") } }
        .task(id: draft.text) {
            guard (try? await Task.sleep(for: .seconds(0.7))) != nil, let sid, sid == store.open else { return }
            store.prefs.keepDraft(sid, draft.text)
        }
        .onChange(of: draft.word) { _, word in if word.hasPrefix("@") { store.command("files", ["query": String(word.dropFirst())]) } }
        .onChange(of: nav.editing?.id) { if let message = nav.editing { draft.put(message.text); focused = true } }
        // Dragging the keyboard away leaves the box tall unless focus follows it.
        .task {
            for await _ in NotificationCenter.default.notifications(named: UIResponder.keyboardWillHideNotification) { focused = false }
        }
    }

    private func choice(_ text: String, _ color: Color = .muted, _ weight: Font.Weight = .regular, onTap: @escaping () -> Void) -> some View {
        Text(text).type(14, color, weight).lineLimit(1).padding(.horizontal, 7).padding(.vertical, 11).tap(onTap: onTap)
    }

    private func add(_ read: @escaping () -> Outgoing?) {
        DispatchQueue.global(qos: .userInitiated).async {
            let file = read()
            DispatchQueue.main.async { if let file { store.draft.files.append(file) } else { store.toast = "That picture could not be read" } }
        }
    }

    /// Sends what is typed, or stops the agent when nothing is.
    @ViewBuilder private func end(empty: Bool) -> some View {
        if empty && store.meta.busy {
            RoundedRectangle(cornerRadius: 3).fill(.white).frame(width: 13, height: 13).frame(width: 40, height: 40)
                .bead().tap("Stop", shrink: 0.9) { store.stop() }
        } else {
            Icon("send", 20, empty ? .muted : .white).frame(width: 40, height: 40).bead(!empty)
                .tap("Send", shrink: 0.9, onHold: { if !empty { nav.sheet = .sending } }) { send(whenDone: nil) }
        }
    }

    private func send() { send(whenDone: nil) }

    private func send(whenDone: Bool?) {
        let draft = store.draft, text = draft.text.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.isEmpty && draft.files.isEmpty { return }
        if let message = nav.editing { store.sayAgain(message.id, text, draft.files, files: undoesFiles) } else { store.send(text, draft.files, whenDone: whenDone) }
        nav.editing = nil
        undoesFiles = false
        if let sid { store.prefs.keepDraft(sid, "") }
        draft.put("")
        draft.files = []
        if !store.prefs.keyboardStays { focused = false }
    }
}

/// What the message box takes from elsewhere: text of another app, and the keyboard with a new chat.
private struct Taking: ViewModifier {
    @Environment(Store.self) private var store
    @Binding var sid: String?
    @Binding var focused: Bool

    func body(content: Content) -> some View {
        content
            // What was typed belongs to a chat of the computer that was left.
            .onChange(of: store.current) { before, _ in
                guard before != nil, let left = sid, left != store.open else { return }
                store.prefs.keepDraft(left, store.draft.text)
                store.draft.put(store.open.map(store.prefs.draft) ?? "")
                sid = store.open
            }
            // Once the chat it is for is the one on screen.
            .onChange(of: [sid, store.open, store.handed?.text], initial: true) {
                guard let handed = store.handed, let open = store.open, open == sid, handed.isFor(open) else { return }
                let text = handed.text
                store.handed = nil
                if !text.isEmpty { store.draft.put((store.draft.text + "\n" + text).trimmingCharacters(in: .whitespacesAndNewlines)) }
            }
            .onChange(of: store.newCalled) {
                if store.prefs.keyboardOpens { DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { focused = true } }
            }
    }
}

/// The message box: one row, or with `tall` the text above and its controls below.
/// Everything stays at the bottom while it grows, and glides to its other place.
private struct Box: Layout {
    var tall: CGFloat
    var animatableData: CGFloat {
        get { tall }
        set { tall = newValue }
    }

    private struct Plan { var height: CGFloat, spots: [(CGRect, ProposedViewSize)] }

    private func plan(_ width: CGFloat, _ views: Subviews) -> Plan {
        let edge: CGFloat = 7, short: CGFloat = 56, inset: CGFloat = 19, controls: CGFloat = 50
        let plus = views[1].sizeThatFits(.unspecified), end = views[4].sizeThatFits(.unspecified)
        let left = edge + plus.width, right = width - edge - end.width
        let model = views[2].sizeThatFits(ProposedViewSize(width: 116 + 54 * tall, height: nil))
        let more = ProposedViewSize(width: max(right - left - model.width, 0), height: 44)
        let beside = right - left - model.width - 6
        func mix(_ a: CGFloat, _ b: CGFloat) -> CGFloat { a + (b - a) * tall }
        let space = ProposedViewSize(width: max(mix(beside, width - 2 * inset), 1), height: nil)
        let text = views[0].sizeThatFits(space)
        let height = mix(max(short, text.height + 24), controls + text.height + 17)
        func low(_ size: CGSize, _ x: CGFloat) -> CGRect { CGRect(x: x, y: height - (short + size.height) / 2, width: size.width, height: size.height) }
        return Plan(height: height, spots: [
            (CGRect(x: mix(left, inset), y: height - mix((short + text.height) / 2, controls + text.height), width: space.width!, height: text.height), space),
            (low(plus, edge), .unspecified), (low(model, mix(right - model.width, left)), ProposedViewSize(model)),
            (low(CGSize(width: more.width!, height: 44), left + model.width), more), (low(end, right), .unspecified),
        ])
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? 360
        return CGSize(width: width, height: plan(width, subviews).height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (ix, (spot, size)) in plan(bounds.width, subviews).spots.enumerated() {
            // Nobody has room for it beside the text.
            let away: CGFloat = ix == 3 && tall < 0.5 ? 10_000 : 0
            subviews[ix].place(at: CGPoint(x: bounds.minX + spot.minX + away, y: bounds.minY + spot.minY), proposal: size)
        }
    }
}

private struct Strip<End: View>: View {
    let icon: String, text: String
    var detail = ""
    @ViewBuilder let end: End

    var body: some View {
        HStack(spacing: 10) {
            Icon(icon, 15, .faint)
            Text(text).type(14, .soft).lineLimit(1).frame(maxWidth: detail.isEmpty ? .infinity : nil, alignment: .leading).layoutPriority(1)
            if !detail.isEmpty { Text(detail).type(13, .faint).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading) }
            end
        }.padding(.leading, 14).padding(.trailing, 4).frame(height: 44).glass(Capsule()).appears()
    }
}

/// Asked before anything goes back.
private struct GoingBack: View {
    @Environment(Store.self) private var store
    let going: Going

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Go back to here?").type(16, .ink, .semibold)
            VStack(alignment: .leading, spacing: 2) {
                Text(going.says).type(14, .muted)
                if let stays = going.stays { Text(stays).type(14, .faint) }
            }
            if going.files == 0 {
                Pill("Go back", primary: true, wide: true) { store.goBack(going.message, chat: true, files: false) }
            } else {
                Pill("Chat and files", primary: true, wide: true) { store.goBack(going.message, chat: true, files: true) }
                HStack(spacing: 10) {
                    Pill("Only the chat", wide: true) { store.goBack(going.message, chat: true, files: false) }
                    Pill("Only the files", wide: true) { store.goBack(going.message, chat: false, files: true) }
                }
            }
            Pill("Cancel", wide: true) { store.stay() }
        }
        .padding(16).frame(maxWidth: .infinity, alignment: .leading).glass(RoundedRectangle(cornerRadius: 24, style: .continuous)).appears()
    }
}

/// How one of them stands.
private struct StateMark: View {
    let state: String

    var body: some View {
        if state == "working" { Working(dot: 4) } else if state != "open" {
            Dot(state == "waiting" ? .working : state == "failed" ? .removed : .added, 6).accessibilityLabel(state)
        }
    }
}

/// What was started from this chat, agents and commands alike: one small line, and all of it behind a tap.
private struct Running: View {
    @Environment(Store.self) private var store
    let nav: Navigator
    @State private var isOpen = false

    var body: some View {
        // What needs the user first, and then what still works.
        let order = ["waiting", "working", "failed", "open", "done"]
        let rank = { (one: Started) in (one.isChat ? 0 : 10) + (order.firstIndex(of: one.state) ?? 9) }
        // Agents, and below them commands and whatever else runs.
        let blocks = store.blocks.sorted { rank($0) < rank($1) }
        if store.parent != nil || !blocks.isEmpty {
            Group {
                if isOpen && !blocks.isEmpty {
                    VStack(alignment: .leading, spacing: 8) { back; started(blocks) }
                } else {
                    HStack(spacing: 8) { back; if !blocks.isEmpty { started(blocks) } }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            // The next one to be started does not find it open, nor does another chat.
            .onChange(of: blocks.isEmpty) { _, none in if none { isOpen = false } }
            .onChange(of: store.open) { isOpen = false }
        }
    }

    /// As `summary` in the core says it: "1 needs you · 2 working · 1 command running".
    private func summary(_ blocks: [Started]) -> String {
        let agents = blocks.filter(\.isChat), others = blocks.filter { $0.isPage || $0.isView }
        let shells = blocks.filter { !$0.isChat && !$0.isPage && !$0.isView }
        func count(_ list: [Started], _ state: String) -> Int { list.count { $0.state == state } }
        func commands(_ state: String, _ end: String) -> (Int, String) {
            let count = count(shells, state)
            return (count, "\(count == 1 ? "command" : "commands") \(end)")
        }
        let needs = count(agents, "waiting") + count(others, "waiting")
        let said: [(Int, String)] = [
            (needs, needs == 1 ? "needs you" : "need you"),
            (count(agents, "working"), "working"), (count(agents, "failed"), "failed"),
            commands("working", "running"), commands("failed", "failed"),
            (count(others, "working"), "loading"), (count(others, "failed"), "not loaded"), (count(others, "open"), "open"),
            (count(agents, "done") + count(others, "done"), "done"), commands("done", "done"),
        ]
        return said.filter { $0.0 > 0 }.prefix(3).map { "\($0.0) \($0.1)" }.joined(separator: " · ")
    }

    @ViewBuilder private var back: some View {
        if let above = store.parent {
            HStack(spacing: 7) {
                Icon("back", 12, .faint)
                Text(tidyTitle(above.title)).type(13, .soft).lineLimit(1)
            }
            .padding(.horizontal, 12).frame(height: 34).glass(Capsule()).appears()
            .tap("Back to \(above.title)") { store.open(above.sid) }
        }
    }

    private func started(_ blocks: [Started]) -> some View {
        let text = summary(blocks), isMixed = blocks.contains(where: \.isChat) && !blocks.allSatisfy(\.isChat)
        return VStack(spacing: 0) {
            HStack(spacing: 8) {
                if !isOpen { StateMark(state: ["waiting", "working", "failed", "open"].first { state in blocks.contains { $0.state == state } } ?? "done") }
                Text(text).type(13, .soft).lineLimit(1).fixedSize()
                if isOpen { Spacer(minLength: 0) }
                Icon(isOpen ? "down" : "up", 11, .faint)
            }
            .padding(.horizontal, 12).frame(height: 34).contentShape(Rectangle())
            .tap(isOpen ? "\(text), show less" : "\(text), show all") { withAnimation(.glide) { isOpen.toggle() } }
            if isOpen {
                ScrollView {
                    VStack(spacing: 0) {
                        ForEach(blocks.filter(\.isChat)) { row($0) }
                        if isMixed { Rectangle().fill(Color.hairline).frame(height: 1).padding(.horizontal, 12).padding(.vertical, 4) }
                        ForEach(blocks.filter { !$0.isChat }) { row($0) }
                    }
                }
                .scrollBounceBehavior(.basedOnSize).frame(height: min(CGFloat(blocks.count) * 38 + (isMixed ? 9 : 0), 228)).padding(.bottom, 4)
            }
        }
        .glass(RoundedRectangle(cornerRadius: isOpen ? 20 : 17, style: .continuous)).appears()
    }

    private func row(_ block: Started) -> some View {
        let detail = block.detail.replacing("\n", with: " ")
        return HStack(spacing: 9) {
            Icon(block.isChat ? "agent-\(block.agent)" : block.isPage ? "globe" : block.isView ? "puzzle" : "terminal", 13, .faint)
            Text(block.isChat ? tidyTitle(block.title) : block.title).type(13.5, .ink).lineLimit(1)
                .frame(maxWidth: detail.isEmpty ? .infinity : nil, alignment: .leading).layoutPriority(1)
            if !detail.isEmpty { Text(detail).type(12.5, .faint).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading) }
            if block.added + block.removed > 0 {
                Counts(added: block.added, removed: block.removed)
                if block.keeps { Pill("Keep", height: 28) { store.command("compare_keep", ["block": block.id]) } }
            } else if block.branch != nil { Icon("branch", 12, .faint) }
            StateMark(state: block.state)
            Icon(block.runs ? "stop" : "close", 12, .muted).frame(width: 44, height: 38).contentShape(Rectangle())
                .tap(block.runs ? "Stop it" : "Put it away", shrink: 0.9) { store.command("block_close", ["block": block.id]) }
        }
        .padding(.leading, 12).frame(height: 38).contentShape(Rectangle())
        .tap("Open it: \(block.title)") {
            if block.isChat { store.open(block.id); return }
            if block.isPage { nav.sheet = .live(block.id); return }
            if block.isView { store.showView(block.id); return }
            if let folder = store.meta.cwd { store.chosenShell[folder] = block.id }
            nav.show(.terminal)
        }
    }
}

/// Messages for when the agent is done.
private struct Waiting: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @State private var isOpen = false

    var body: some View {
        let queue = store.meta.queue
        if !queue.isEmpty {
            let says = queue.count == 1 ? "Waiting: \(line(queue[0]))" : "\(queue.count) messages waiting"
            VStack(spacing: 0) {
                HStack(spacing: 8) {
                    Icon("clock", 13, .faint)
                    Text(isOpen ? "Sent when it is done" : says).type(13, .soft).lineLimit(1)
                    if isOpen { Spacer(minLength: 0) }
                    Icon(isOpen ? "down" : "up", 11, .faint)
                }
                .padding(.horizontal, 12).frame(height: 34).contentShape(Rectangle())
                .tap(isOpen ? "Show less" : "\(says), show all") { withAnimation(.glide) { isOpen.toggle() } }
                if isOpen {
                    ScrollView {
                        VStack(spacing: 0) {
                            ForEach(queue) { queued in
                                HStack(spacing: 8) {
                                    Text(line(queued)).type(14).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                                    Pill(store.meta.busy ? "Steer" : "Send", height: 32) { store.command("send_queued", ["message": queued.id]) }
                                    Icon("more", 16, .muted)
                                }.padding(.leading, 12).padding(.trailing, 10).frame(height: 44).press(14) { nav.sheet = .queued(queued) }
                            }
                        }
                    }.scrollBounceBehavior(.basedOnSize).frame(height: min(CGFloat(queue.count) * 44, 220)).padding(.bottom, 6)
                }
            }
            .glass(RoundedRectangle(cornerRadius: isOpen ? 20 : 17, style: .continuous)).appears()
            .frame(maxWidth: .infinity, alignment: .leading)
            .onChange(of: store.open) { isOpen = false }
        }
    }

    private func line(_ queued: Queued) -> String {
        let text = queued.text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        return text.isEmpty ? "Files" : text
    }
}

/// Files for an `@`, commands for a `/`: what they are called, what they are, what to type.
private struct Suggestions: View {
    @Environment(Store.self) private var store
    let word: String

    var body: some View {
        let rows = rows
        if !rows.isEmpty {
            VStack(spacing: 0) {
                ForEach(rows, id: \.2) { name, detail, whole in
                    HStack(spacing: 10) {
                        if whole.hasPrefix("@") { FileIcon(name, 17) }
                        Text(name).type(15, .ink, .medium).lineLimit(1).layoutPriority(1)
                        Text(detail).type(13.5, .faint).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                    }.padding(.horizontal, 12).padding(.vertical, 11).press(18) { store.draft.replaceWord(whole) }
                }
            }.padding(6).glass(RoundedRectangle(cornerRadius: 24, style: .continuous)).appears()
        }
    }

    private var rows: [(String, String, String)] {
        if word.hasPrefix("@"), store.files.query == word.dropFirst() {
            return store.files.paths.prefix(6).map { (fileName($0), folderName($0), "@\($0) ") }
        }
        guard word.hasPrefix("/"), store.draft.text.hasPrefix(word) else { return [] }
        let query = word.dropFirst().lowercased()
        let found = (store.agent?.commands ?? []).filter { query.isEmpty || $0.name.lowercased().contains(query) }
        let first = found.filter { $0.name.lowercased().hasPrefix(query) }, then = found.filter { !$0.name.lowercased().hasPrefix(query) }
        return (first + then).prefix(6).map { ("/" + $0.name, $0.brief, "/\($0.name) ") }
    }
}

private struct Chip: View {
    let file: Outgoing, onRemove: () -> Void

    var body: some View {
        Group {
            if let image = file.preview.flatMap(UIImage.init) {
                Image(uiImage: image).resizable().scaledToFill().frame(width: 64, height: 64)
            } else {
                VStack(alignment: .leading) {
                    FileIcon(file.name, 17)
                    Spacer()
                    Text(file.name).type(12.5).lineLimit(1)
                }.padding(10).frame(height: 64).frame(maxWidth: 160).lit(.card, 14)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 14)).accessibilityLabel(file.name)
        .overlay(alignment: .topTrailing) { RoundButton("close", "Remove", size: 22, glyph: 12, background: .black.opacity(0.65), color: .white, onTap: onRemove).padding(4) }
    }
}
