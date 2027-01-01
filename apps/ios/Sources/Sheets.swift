import SwiftUI

let access: [(id: String, name: String, detail: String)] = [
    ("ask", "Ask first", "Before every edit and command"), ("edits", "Allow edits", "Asks before running commands"), ("full", "Full access", "Never asks"),
]

struct Sheets: ViewModifier {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav

    func body(content: Content) -> some View {
        @Bindable var nav = nav
        content.sheet(item: $nav.sheet) { sheet in
            Group {
                switch sheet {
                case .models: Models().presentationDetents([.fraction(0.86)])
                case .sending: Sending().modifier(Fitted())
                case .server(let name): ServerSheet(known: name).presentationDetents([.medium, .large])
                case .looks(let dark): LooksSheet(dark: dark).presentationDetents([.large])
                case .skills: SkillsSheet().presentationDetents([.medium, .large])
                case .accounts: AccountsSheet().modifier(Fitted())
                case .compare: Compare().modifier(Fitted())
                case .share(let shared): ShareSheet(shared: shared).presentationDetents([.fraction(0.8), .large])
                case .computers: ComputersSheet().modifier(Fitted())
                case .newAgent: NewAgentSheet().presentationDetents([.large])
                case .keys: KeysSheet().presentationDetents([.large])
                case .terminalText: TerminalTextSheet().presentationDetents([.large])
                case .open: OpenSheet().presentationDetents([.medium, .large])
                case .arrange(let block): ArrangeSheet(asked: block).modifier(Fitted())
                case .tab(let at): TabSheet(at: at).modifier(Fitted())
                case .issues: IssuesSheet().presentationDetents([.medium, .large])
                case .prompts(let fresh): PromptsSheet(fresh: fresh).presentationDetents([.medium, .large])
                case .folders: Folders().presentationDetents([.fraction(0.7), .large])
                case .add: Add().presentationDetents(store.agent?.commands.isEmpty == false ? [.fraction(0.8), .large] : [.height(516)])
                case .usage: UsageSheet().modifier(Fitted())
                case .dictation: DictationSheet().modifier(Fitted())
                case .chat(let session): ChatMenu(session: session).modifier(Fitted())
                case .said(let message): SaidMenu(message: message).modifier(Fitted())
                case .project(let folder): ProjectMenu(folder: folder).modifier(Fitted())
                case .queued(let message): QueuedMenu(queued: message).modifier(Fitted())
                case .live(let page): LiveSheet(id: page).presentationDetents([.fraction(0.9)])
                case .menu(let menu): MenuSheet(menu: menu).modifier(Fitted())
                }
            }
            .environment(store).environment(nav).preferredColorScheme(store.prefs.scheme)
        }
    }
}

/// As high as what is in it.
struct Fitted: ViewModifier {
    @State private var height: CGFloat = 300

    func body(content: Content) -> some View {
        ScrollView { content.padding(.top, 24).padding(.bottom, 8).onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 } }
            .scrollBounceBehavior(.basedOnSize).presentationDetents([.height(height)]).presentationDragIndicator(.visible)
            .modifier(SheetBack())
    }
}

/// Glass where the system has it, and else as in the other apps.
struct SheetBack: ViewModifier {
    func body(content: Content) -> some View {
        if #available(iOS 26, *) { content.background { Color(Color(0x000000, 0.55), Color(0xFFFFFF, 0.72)).ignoresSafeArea() } } else { content.presentationBackground(Color.popover).presentationCornerRadius(28) }
    }
}

struct SheetTitle: View {
    let text: String

    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text).type(20, .ink, .semibold).lineLimit(1).padding(EdgeInsets(top: 2, leading: 14, bottom: 10, trailing: 14))
            .frame(maxWidth: .infinity, alignment: .leading).accessibilityAddTraits(.isHeader)
    }
}

struct Option: View {
    let name: String
    var detail = "", icon: String?, chosen = false, tint: Color?
    let onTap: () -> Void

    init(_ name: String, _ detail: String = "", icon: String? = nil, chosen: Bool = false, tint: Color? = nil, onTap: @escaping () -> Void) {
        (self.name, self.detail, self.icon, self.chosen, self.tint, self.onTap) = (name, detail, icon, chosen, tint, onTap)
    }

    var body: some View {
        HStack(spacing: 14) {
            if let icon { Icon(icon, 20, tint ?? .soft) }
            VStack(alignment: .leading, spacing: 1) {
                Text(name).type(16, tint ?? .ink, chosen ? .medium : .regular).lineLimit(1)
                if !detail.isEmpty { Text(detail).type(13.5, .muted).lineLimit(1) }
            }.frame(maxWidth: .infinity, alignment: .leading)
            if chosen { Icon("check", 20, .accent) }
        }
        .padding(.horizontal, 14).padding(.vertical, 9).frame(minHeight: 50).press(14, onTap: onTap)
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }
}

/// Which agents do what is typed, each in a copy of the project. The user keeps the best.
private struct Compare: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var chosen: [String] = []

    var body: some View {
        VStack(spacing: 0) {
            SheetTitle("Give it to several agents")
            Text("Each works in a copy of the project. You keep the best one.").type(15, .muted).padding(.horizontal, 14).padding(.vertical, 4)
            ForEach(store.agents.filter { $0.problem == nil }) { agent in
                Option(agent.name, icon: "agent-\(agent.id)", chosen: chosen.contains(agent.id)) {
                    if let at = chosen.firstIndex(of: agent.id) { chosen.remove(at: at) } else { chosen.append(agent.id) }
                }
            }
            Pill(chosen.count < 2 ? "Choose at least two" : "Start \(chosen.count) agents", primary: true, wide: true, enabled: chosen.count > 1) {
                store.command("compare", ["text": store.draft.text, "agents": chosen.map { ["agent": $0] }])
                store.draft.put("")
                dismiss()
            }.padding(8)
        }.padding(.horizontal, 8)
    }
}

/// The ways to say something while the agent works.
private struct Sending: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            SheetTitle(store.meta.busy ? "While it works" : "Send it")
            if store.meta.busy {
                Option("Steer it now", "It reads this after the step it is on", icon: "arrow-up", chosen: store.steers) { say(false) }
                Option("When it is done", "This waits until then", icon: "clock", chosen: !store.steers) { say(true) }
            } else { Option("To this agent", icon: "send") { say(false) } }
            Option("Give it to another agent", "Both work at once", icon: "parallel") { store.draft.put("/parallel " + store.draft.text); say(false) }
            if store.draft.files.isEmpty { Option("Give it to several agents", "Each in a copy; you keep the best", icon: "board") { nav.sheet = .compare } }
        }.padding(.horizontal, 8)
    }

    private func say(_ whenDone: Bool) { dismiss(); store.sendDraftAs(whenDone) }
}

/// A message that waits until the agent is done.
private struct QueuedMenu: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    let queued: Queued

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SheetTitle(queued.text.isEmpty ? "Files" : String(queued.text.prefix { !$0.isNewline }))
            if store.meta.busy {
                Option("Steer with it now", "The agent reads it after the step it is on", icon: "arrow-up") { tell("send_queued") }
            } else { Option("Send it", icon: "arrow-up") { tell("send_queued") } }
            Option("Give it to another agent", "Both work at once, in the same files", icon: "parallel") { tell("start_beside") }
            Option("Another agent, in a copy", "So that they do not change the same files", icon: "branch") { tell("start_beside", ["copy": true]) }
            Option("Edit", icon: "edit") {
                store.draft.put((queued.text + "\n" + store.draft.text).trimmingCharacters(in: .whitespacesAndNewlines))
                tell("unqueue")
            }
            Option("Remove", icon: "trash") { tell("unqueue") }
        }.padding(.horizontal, 8)
    }

    private func tell(_ kind: String, _ more: [String: Any?] = [:]) {
        store.command(kind, more.merging(["message": queued.id]) { $1 })
        dismiss()
    }
}

/// How the agent of this chat works: how long it thinks, and what it may do without asking.
private struct Ways: View {
    @Environment(Store.self) private var store

    var body: some View {
        let meta = store.meta
        let offered = meta.thinkingLevels ?? (store.agent?.thinkingLevels ?? []) + (meta.agent == "pi" ? ["off", "low", "medium", "high"] : []) + [meta.thinkingLevel ?? ""]
        let levels = ["off", "minimal", "low", "medium", "high", "xhigh", "max"].filter(offered.contains)
        VStack(alignment: .leading, spacing: 12) {
            if !levels.isEmpty {
                way("Thinking", levels.map(\.capitalized), levels.firstIndex { $0 == meta.thinkingLevel } ?? -1) { ix in
                    if meta.agent != "pi" { store.prefs.remember(meta.agent, "thinking", levels[ix]) }
                    store.command("set_thinking", ["level": levels[ix]])
                }
            }
            if let now = access.firstIndex(where: { $0.id == meta.access }) {
                way("Access", access.map(\.name), now, access[now].detail) { ix in
                    store.prefs.remember(meta.agent, "access", access[ix].id)
                    store.command("set_access", ["access": access[ix].id])
                }
            }
        }.frame(maxWidth: .infinity, alignment: .leading).padding(.top, 10).padding(.bottom, 8)
    }

    private func way(_ title: String, _ names: [String], _ chosen: Int, _ detail: String = "", choose: @escaping (Int) -> Void) -> some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack(spacing: 8) {
                Text(title).type(13.5, .soft, .medium)
                if !detail.isEmpty { Text(detail).type(13.5, .faint).lineLimit(1) }
            }.padding(.horizontal, 14)
            ScrollView(.horizontal, showsIndicators: false) {
                Choices(names: names, chosen: chosen) { ix in store.feel(.step); choose(ix) }.padding(.horizontal, 8)
            }
        }
    }
}

/// Agents along the top, the models of the one chosen below, and at the foot how it works.
private struct Models: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var picked: String?
    @State private var query = ""
    /// Where the models of the next agent come in from.
    @State private var side: CGFloat = 1

    var body: some View {
        let agent = picked ?? store.meta.agent, offered = store.agents.first { $0.id == agent }
        VStack(alignment: .leading, spacing: 0) {
            ScrollView(.horizontal, showsIndicators: false) {
                MarkTabs(all: store.agents, chosen: agent, icon: { "agent-" + $0.id }, name: \.name, faint: { $0.problem != nil }) { next in
                    let at = { id in store.agents.firstIndex { $0.id == id } ?? 0 }
                    side = at(next.id) < at(agent) ? -1 : 1
                    withAnimation(.glide) { picked = next.id; query = "" }
                }
            }.padding(.bottom, 6)
            ZStack(alignment: .top) {
                offers(offered, agent).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).id(agent)
                    .transition(.asymmetric(insertion: .offset(x: 14 * side).combined(with: .opacity), removal: .offset(x: -14 * side).combined(with: .opacity)))
            }
            // Of this chat, so not beside the models of another agent.
            if agent == store.meta.agent {
                Divider()
                Ways()
                AccountLine()
            }
        }.padding(.horizontal, 8).padding(.top, 24).presentationDragIndicator(.visible).modifier(SheetBack())
    }

    private func offers(_ offered: Agent?, _ agent: String) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            if let problem = offered?.problem {
                VStack(alignment: .leading, spacing: 14) {
                    Text(problem.replacing("in a terminal", with: "on your computer")).type(15, .muted)
                    Pill("Check again") { store.request("models", ["refresh": true]); store.toast = "Asking your agents again…" }
                }.padding(14)
                Spacer()
            } else {
                Search(query: $query, hint: "Search models")
                if agent != store.meta.agent && !store.messages.isEmpty {
                    Text("Starts a new chat that is told what was said in this one").type(13, .muted).padding(.horizontal, 14).padding(.top, 10)
                }
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(models(offered)) { model in
                            Option(model.label.components(separatedBy: ": ").last ?? model.label, model.provider == model.agent ? "" : model.provider, chosen: isChosen(model)) {
                                store.choose(model)
                                dismiss()
                            }
                        }
                    }.padding(.top, 6)
                }.scrollDismissesKeyboard(.immediately)
            }
        }
    }

    private func isChosen(_ model: Model) -> Bool { model.id == store.meta.model?.id }

    private func models(_ agent: Agent?) -> [Model] {
        let words = query.lowercased().split(separator: " ")
        let found = (agent?.models ?? []).filter { model in words.allSatisfy { model.label.lowercased().contains($0) || model.provider.lowercased().contains($0) } }
        return found.filter(isChosen) + found.filter { !isChosen($0) }
    }
}

private struct Add: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""

    var body: some View {
        let draft = store.draft, commands = store.agent?.commands ?? []
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                way("Photos", "image", .photos)
                way("Camera", "camera", .camera)
                way("Files", "file", .files)
            }.padding(6)
            Recents { dismiss() }
            Option("Mention a file", "Type @ and part of its name", icon: "at") {
                let typed = draft.text.trimmingCharacters(in: .whitespacesAndNewlines)
                draft.put(typed.isEmpty ? "@" : typed + " @")
                dismiss()
            }
            Option("Talk", "Speak, and hear the answers, without hands", icon: "volume") { store.voice.wantsTalk = true; dismiss() }
            Option("Saved prompts", icon: "star") { nav.sheet = .prompts(nil) }
            Option("Work on an issue", "From the project on GitHub", icon: "target") { nav.sheet = .issues }
            Option("Work in another folder", icon: "folder") { nav.sheet = .folders }
            if commands.isEmpty { Spacer() } else {
                Search(query: $query, hint: "Search skills and commands").padding(6)
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(found(commands)) { command in
                            Option(command.name.hasPrefix("skill:") ? String(command.name.dropFirst(6)) : command.name, command.brief, icon: command.isSkill ? "spark" : "terminal") {
                                draft.put("/\(command.name) \(draft.text)".trimmingCharacters(in: .whitespacesAndNewlines) + " ")
                                dismiss()
                            }
                        }
                    }
                }.scrollDismissesKeyboard(.immediately)
            }
        }.padding(.horizontal, 8).padding(.top, 24).presentationDragIndicator(.visible).modifier(SheetBack())
    }

    private func found(_ commands: [Command]) -> [Command] {
        let wanted = query.lowercased()
        let found = commands.filter { wanted.isEmpty || $0.name.lowercased().contains(wanted) || $0.description.lowercased().contains(wanted) }
        return found.filter(\.isSkill) + found.filter { !$0.isSkill }
    }

    private func way(_ name: String, _ icon: String, _ picking: Picking) -> some View {
        VStack(spacing: 8) {
            Icon(icon, 23, .ink)
            Text(name).type(13.5, .soft)
        }.frame(maxWidth: .infinity).padding(.vertical, 17).lit(.quiet, 18).tap {
            dismiss()
            // Two sheets cannot come and go at once.
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.45) { nav.picking = picking }
        }
    }
}

/// Where a chat works: on which computer, and in which folder there.
private struct Folders: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @State private var browses = false

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            SheetTitle("Work in")
            if store.computers.count > 1 {
                ScrollView(.horizontal, showsIndicators: false) {
                    Choices(names: store.computers.map(\.name), chosen: store.computers.firstIndex { $0.id == store.current } ?? -1) { store.newChatOn(store.computers[$0].id) }
                        .padding(.horizontal, 8)
                }.padding(.bottom, 8)
            }
            if browses {
                Browse(onBack: { withAnimation(.glide) { browses = false } }, choose: choose).transition(.move(edge: .trailing).combined(with: .opacity))
            } else {
                known.transition(.move(edge: .leading).combined(with: .opacity))
            }
        }.padding(.horizontal, 8).padding(.top, 24).presentationDragIndicator(.visible).modifier(SheetBack())
            .onChange(of: store.current) { browses = false }
    }

    /// The folders that have chats already.
    private var known: some View {
        let typed = query.trimmingCharacters(in: .whitespaces)
        return VStack(alignment: .leading, spacing: 0) {
            Search(query: $query, hint: "Search folders, or type a path").padding(6)
            ScrollView {
                LazyVStack(spacing: 0) {
                    if typed.isEmpty {
                        Option("Browse or create a folder", "Anywhere on this computer", icon: "folder") { withAnimation(.glide) { browses = true } }
                        Option("No project", "An empty folder of its own", icon: "spark") { choose(noProject) }
                    }
                    if typed.hasPrefix("/") { Option(projectName(typed), typed, icon: "folder") { choose(typed) } }
                    ForEach(folders, id: \.self) { folder in
                        HStack(spacing: 13) {
                            ProjectTile(folder: folder, size: 30)
                            VStack(alignment: .leading, spacing: 1) {
                                Text(projectName(folder)).type(16).lineLimit(1)
                                Text(shortPath(folder)).type(13, .muted).lineLimit(1)
                            }.frame(maxWidth: .infinity, alignment: .leading)
                            if folder == store.meta.folder { Icon("check", 20, .accent) }
                        }.padding(.horizontal, 14).padding(.vertical, 9).press { choose(folder) }
                    }
                }
            }.scrollDismissesKeyboard(.immediately)
        }
    }

    private var folders: [String] {
        var seen: Set<String> = []
        return ([store.defaultCwd] + store.sessions.map(\.folder)).filter {
            !$0.isEmpty && !$0.contains("/.") && (query.isEmpty || $0.lowercased().contains(query.lowercased())) && seen.insert($0).inserted
        }
    }

    /// A chat stays where it started; another folder means another chat.
    private func choose(_ folder: String) {
        // Out of no project into one. The agent is told what was said.
        let free = (store.meta.cwd ?? "").contains("/scratch/20") && folder != noProject
        if store.messages.isEmpty && store.open != nil { store.command("set_cwd", ["cwd": folder]) } else if free { store.command("move_chat", ["cwd": folder]) } else { store.newChat(folder) }
        dismiss()
    }

    /// The folder to ask for if a chat is to have no project.
    private let noProject = "scratch:"
}

/// Any folder of the computer, and new ones.
private struct Browse: View {
    @Environment(Store.self) private var store
    let onBack: () -> Void, choose: (String) -> Void
    @State private var naming = false
    @State private var name = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 4) {
                RoundButton("back", "Folders with chats", onTap: onBack)
                Text(shortPath(store.listing?.path ?? "")).type(14, .muted).lineLimit(1).truncationMode(.head).frame(maxWidth: .infinity, alignment: .leading)
                if store.listing != nil { RoundButton("folder-plus", "New folder") { store.listingProblem = nil; name = ""; naming.toggle() } }
            }.padding(.horizontal, 4)
            if naming, let listing = store.listing {
                HStack(spacing: 8) {
                    Field(value: $name, hint: "Name of the new folder", ready: true)
                    Pill("Create", primary: true, enabled: !name.allSatisfy(\.isWhitespace)) { store.makeFolder(listing.path, name.trimmingCharacters(in: .whitespaces)) }
                }.padding(.horizontal, 8).padding(.vertical, 6)
            }
            if let problem = store.listingProblem { Text(problem).type(14, .working).padding(.horizontal, 14).padding(.vertical, 8) }
            if let listing = store.listing {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        if let up = listing.up { Option("Up", shortPath(up), icon: "up") { store.lookInto(up) } }
                        ForEach(listing.folders, id: \.path) { folder in Option(folder.name, icon: "folder") { store.lookInto(folder.path) } }
                        if listing.folders.isEmpty { Text("No folders in here").type(14, .faint).padding(14) }
                    }
                }.id(listing.path).scrollDismissesKeyboard(.immediately)
                let name = projectName(listing.path)
                Pill("Work in \(name.isEmpty ? listing.path : name)", primary: true, wide: true) { choose(listing.path) }.padding(8)
            } else {
                VStack {
                    if !store.connected {
                        Text("Connecting to \(store.computers.first { $0.id == store.current }?.name ?? "your computer")…").type(15, .muted)
                    } else if store.listingProblem == nil { Working() }
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .onChange(of: store.connected, initial: true) { begin() }
        .onChange(of: store.listing?.path) { naming = false }
    }

    /// Beside the project of now, where the next one tends to be.
    private func begin() {
        if !store.connected || store.listing != nil { return }
        let project = store.meta.folder
        if project.isEmpty || project.contains("/scratch/20") || project == store.defaultCwd || !project.hasPrefix("/") { return store.lookInto(store.defaultCwd) }
        store.lookInto((project as NSString).deletingLastPathComponent)
    }
}

private struct UsageSheet: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let usage = store.meta.usage, share = usage?.share ?? 0
        VStack(alignment: .leading, spacing: 14) {
            Text("Context").type(18, .ink, .semibold)
            bar(share)
            line("Used", "\(thousands(usage?.used)) of \(thousands(usage?.size))")
            line("Left", "\(Int((1 - share) * 100))%")
            if let cost = usage?.cost, cost > 0 { line("Cost", cost < 0.01 ? "under $0.01" : String(format: "$%.2f", cost)) }
            Text("Your plan").type(18, .ink, .semibold).padding(.top, 6)
            ForEach(store.meta.limits, id: \.name) { limit in
                VStack(alignment: .leading, spacing: 7) {
                    line(limit.name, "\(Int(limit.used * 100))% used")
                    bar(limit.used)
                    let pace = store.plans.first { $0.agent == store.agent?.id }?.paces[limit.name]
                    if let when = limit.startsOver { Text([when, pace].compactMap { $0 }.joined(separator: ", ")).type(13, .faint) }
                }
            }
            if store.meta.limits.isEmpty { Text("\(store.agent?.name ?? "The agent") does not say how much is left").type(15, .muted) }
            ForEach(store.plans.filter { $0.agent != store.agent?.id }) { plan in if let left = plan.left { line(plan.name, left) } }
            if store.month > 0 { line("All chats, 30 days", String(format: "$%.2f", store.month)) }
            Pill("Compact", wide: true, enabled: !store.meta.busy) { store.command("compact"); dismiss() }
            Text("Sums the conversation up to make room").type(13, .faint)
        }.padding(.horizontal, 22)
    }

    private func line(_ name: String, _ value: String) -> some View {
        HStack { Text(name).type(15, .muted); Spacer(); Text(value).type(15) }.accessibilityElement(children: .combine)
    }

    private func bar(_ share: Double) -> some View {
        GeometryReader { room in
            Capsule().fill(Color.active).overlay(alignment: .leading) { Capsule().fill(share > 0.8 ? Color.working : .accent).frame(width: room.size.width * min(1, max(share, 0.015))) }
        }.frame(height: 7)
    }

    private func thousands(_ count: Double?) -> String {
        guard let count else { return "?" }
        if count < 1000 { return "\(Int(count))" }
        return count < 1_000_000 ? "\(Int((count + 500) / 1000))k" : String(format: "%.1fM", count / 1e6).replacing(".0M", with: "M")
    }
}

private struct ChatMenu: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @Environment(\.dismiss) private var dismiss
    let session: Session
    @State private var renaming = false
    @State private var choosing = false
    @State private var name = ""

    var body: some View {
        VStack(spacing: 0) {
            SheetTitle(session.title)
            if renaming {
                VStack(spacing: 12) {
                    Field(value: $name, hint: "Name")
                    Pill("Rename", primary: true, wide: true, enabled: !name.allSatisfy(\.isWhitespace)) {
                        store.request("set_session_name", ["sid": session.sid, "name": name.trimmingCharacters(in: .whitespaces)])
                        dismiss()
                    }
                }.padding(8)
            } else if choosing {
                if session.busy { Option("When it is done", icon: "check") { later(nil) } }
                ForEach(Later.times(), id: \.0) { time in Option(time.0, Later.says(time.1), icon: "clock") { later(time.1) } }
            } else {
                let isUnread = store.markOf(session) == .unseen
                Option(isUnread ? "Mark as read" : "Mark as unread", icon: "mail") {
                    store.unseen.remove(session.sid)
                    mark("unread", !isUnread)
                }
                if session.later != nil { Option("Bring back now", icon: "undo") { mark("later", false) } } else {
                    Option("Later", "Out of the list until then", icon: "clock") { choosing = true }
                }
                Option(session.muted ? "Unmute" : "Mute", session.muted ? "" : "No notifications from it", icon: session.muted ? "volume" : "mute") { mark("muted", !session.muted) }
                Option(session.pinned ? "Unpin" : "Pin", icon: "pin") { mark("pinned", !session.pinned) }
                Option("Rename", icon: "edit") { name = session.title; renaming = true }
                Option("Branch into a new chat", "This one stays as it is", icon: "fork") { store.branchChat(session.sid); nav.showSidebar(false); dismiss() }
                if session.sid == store.open {
                    Option("Find in chat", icon: "search") { nav.finding = true; dismiss() }
                    // With no answer yet there is nothing to copy, so it is not offered.
                    if let answer = store.messages.last(where: { $0.role == "assistant" && !$0.isActivity }) {
                        Option("Copy the last answer", icon: "copy") { store.copy(answer.text); dismiss() }
                    }
                }
                if session.worktree != nil {
                    Option("Remove its copy of the project", "Kept while it has anything that is nowhere else", icon: "trash") {
                        store.request("remove_worktree", ["sid": session.sid])
                        dismiss()
                    }
                }
                Option(session.archived ? "Unarchive" : "Archive", icon: "archive") { mark("archived", !session.archived) }
            }
        }.padding(.horizontal, 8)
    }

    private func mark(_ what: String, _ on: Bool) {
        store.request("mark", ["sid": session.sid, what: on])
        dismiss()
    }

    private func later(_ until: Date?) {
        store.request("mark", ["sid": session.sid, "later": until.map { ["until": Int($0.timeIntervalSince1970 * 1000)] } ?? [String: Int]()])
        dismiss()
    }
}

private struct SaidMenu: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @Environment(\.dismiss) private var dismiss
    let message: Message

    var body: some View {
        VStack(spacing: 0) {
            Option("Edit and send again", "The replies after it are put aside", icon: "edit") {
                // Whether there are files to go back with it.
                store.askBack(message.id)
                nav.editing = message
                dismiss()
            }
            Option("Go back to here…", "The chat, the files or both", icon: "undo") { store.askBack(message.id); dismiss() }
            Option("Branch into a new chat", "This one stays as it is", icon: "fork") { store.branch(message.id, edit: false); dismiss() }
            Option("Copy", icon: "copy") { store.copy(message.text); dismiss() }
        }.padding(.horizontal, 8)
    }
}

private struct ProjectMenu: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @Environment(\.dismiss) private var dismiss
    let folder: String

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 14) {
                ProjectTile(folder: folder, size: 46)
                VStack(alignment: .leading) {
                    Text(projectName(folder)).type(18, .ink, .semibold).lineLimit(1)
                    Text(shortPath(folder)).type(13, .muted).lineLimit(1)
                }
                Spacer()
            }.padding(14)
            LazyVGrid(columns: Array(repeating: GridItem(), count: 6), spacing: 10) {
                ForEach(tiles.indices, id: \.self) { ix in
                    Circle().fill(tileInk(ix)).padding(5).overlay(Circle().strokeBorder(store.prefs.colors[folder] == ix ? Color.ink : .clear, lineWidth: 2))
                        .frame(width: 46, height: 46).tap("Colour \(ix + 1)") { store.prefs.setColor(folder, ix) }
                }
            }.padding(.horizontal, 10).padding(.vertical, 6)
            Option("New chat here", icon: "compose") { store.newChat(folder); nav.showSidebar(false); dismiss() }
        }.padding(.horizontal, 8)
    }
}
