import SwiftUI

extension Navigator {
    /// What a tool shows, as a layout calls it.
    func now(_ store: Store) -> String {
        switch tool {
        case .changes: "changes"
        case .files: "files"
        case .browser: "browser"
        case .terminal: store.shell.map { "terminal:" + $0.id } ?? "terminal"
        case .plugins: store.view.map { "view:" + $0.id } ?? "plugins"
        }
    }

    /// The next thing that is open, or the one before: the tools that are always there, and what is open.
    func step(_ store: Store, _ by: Int) {
        var all = ["changes", "files", "browser"]
        for one in store.openNow.all where (one.kind == "terminal" || one.kind == "view") && !all.contains(one.id) { all.append(one.id) }
        store.feel(.step)
        // From a tool with nothing open in it, on to where its things would be.
        guard let at = all.firstIndex(of: now(store)) else { return go(store, by > 0 ? all[0] : all[all.count - 1]) }
        go(store, all[(at + by + all.count) % all.count])
    }

    /// Shows a block of the project, whatever it is.
    func go(_ store: Store, _ id: String) {
        let parts = id.split(separator: ":", maxSplits: 1).map(String.init), key = parts.count > 1 ? parts[1] : ""
        switch parts[0] {
        case "chat": leave()
        case "changes", "pull": show(.changes)
        case "files": show(.files)
        case "browser": show(.browser)
        case "page":
            if let one = store.openNow.all.first(where: { $0.id == id }), !one.address.isEmpty { store.wantsPage = one.address }
            show(.browser)
        case "terminal":
            if !key.isEmpty, let cwd = store.meta.cwd { store.chosenShell[cwd] = key }
            show(.terminal)
        case "plugins": show(.plugins)
        case "view": store.showView(key)
        case "live": sheet = .live(key)
        case "sid": leave(); store.open(key)
        default: break
        }
    }
}

/// How many things are open, as the tabs of a browser are counted. Only there when there is something to switch to.
struct OpenCount: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav

    var body: some View {
        let count = store.openNow.all.count { $0.kind != "tool" && $0.kind != "chat" }
        if count > 0 {
            Text("\(count)").type(12, .soft, .semibold).padding(.horizontal, 4).frame(minWidth: 22, minHeight: 22)
                .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).strokeBorder(Color.soft, lineWidth: 1.6))
                .frame(width: 46, height: 46).tap("\(count) open, show all", shrink: 0.9) { nav.sheet = .open }
        }
    }
}

private struct Group: View {
    let text: String
    var onMore: (() -> Void)?

    var body: some View {
        HStack {
            Text(text).type(13.5, .muted, .medium).lineLimit(1).accessibilityAddTraits(.isHeader)
            Spacer()
            if let onMore { RoundButton("more", "More for this tab", size: 34, glyph: 16, color: .faint, onTap: onMore) }
        }.padding(.leading, 14).padding(.top, 8).frame(minHeight: 34)
    }
}

private struct OpenRow: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    let block: OpenBlock, isShown: Bool

    var body: some View {
        HStack(spacing: 0) {
            HStack(spacing: 14) {
                Icon(block.icon, 19, isShown ? .ink : .soft)
                Text(block.kind == "sid" ? tidyTitle(block.title) : block.title).type(16).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                if block.state == "working" { Working(dot: 4) } else if block.state == "waiting" || block.rang { Dot(.working).accessibilityLabel("Needs you") } else if block.state == "failed" { Dot(.removed).accessibilityLabel("Failed") } else if block.state == "done" { Dot(.added).accessibilityLabel("Done") }
            }.padding(.leading, 14).padding(.trailing, block.kind == "sid" ? 14 : 4).frame(minHeight: 50)
                .press(14, onHold: { more() }) { if block.kind != "quiet" { nav.sheet = nil; nav.go(store, block.id) } }
            // As a button too, since nobody can see that a row can be held.
            if block.kind == "live" || block.kind == "quiet" { RoundButton("close", "Close \(block.title)", size: 38, glyph: 13, color: .faint) { if block.kind == "live" { store.request("page_close", ["page": block.key]) } else { store.request("block_close", ["block": block.key]) } } } else if block.kind != "sid" { RoundButton("more", "More for \(block.title)", size: 38, glyph: 17, color: .faint, onTap: more) }
        }.background { if isShown { Pane(lit: .row, corner: 14) } }
    }

    private func more() { if !["sid", "live", "quiet"].contains(block.kind) { nav.sheet = .arrange(block) } }
}

struct OpenSheet: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav

    var body: some View {
        let now = store.openNow
        // An empty layout, as a project has that nobody arranged, is not worth a word.
        let tabs = Array(now.tabs.enumerated()).filter { !$0.element.blocks.isEmpty || now.tabs.count > 1 }
        let shown = nav.place == .tools ? nav.now(store) : "chat:0"
        ScrollView {
            VStack(spacing: 0) {
                SheetTitle("Open in \(projectName(store.meta.folder))")
                ForEach(tabs, id: \.offset) { at, tab in
                    if tabs.count > 1 || !tab.name.isEmpty { Group(text: tab.name.isEmpty ? "Tab \(at + 1)" : tab.name, onMore: now.arranges ? { nav.sheet = .tab(at) } : nil) }
                    ForEach(tab.blocks) { OpenRow(block: $0, isShown: $0.id == shown) }
                }
                if !now.loose.isEmpty && !tabs.isEmpty { Group(text: "Also open") }
                ForEach(now.loose) { OpenRow(block: $0, isShown: $0.id == shown) }
                Rule().padding(.vertical, 8)
                Option("New terminal", icon: "terminal") { nav.sheet = nil; store.command("terminal_new"); nav.show(.terminal) }
                Option("Open a block of your own", icon: "puzzle") { nav.sheet = nil; store.chooseView(nil); nav.show(.plugins) }
                ForEach(store.savedTabs, id: \.name) { saved in
                    Option(saved.name, saved.runs.isEmpty ? "A tab you saved" : "Starts \(saved.runs.joined(separator: ", "))", icon: "grid") {
                        store.command("tab_use", ["name": saved.name])
                        store.toast = "Opened \(saved.name)"
                    }
                }
            }.padding(.horizontal, 8).padding(.top, 24)
        }.presentationDragIndicator(.visible).modifier(SheetBack()).task { store.request("saved_tabs") }
    }
}

private struct Naming: View {
    @State var name: String
    var says = "Rename"
    let done: (String) -> Void

    var body: some View {
        VStack(spacing: 12) {
            Field(value: $name, hint: "Name").onSubmit { done(name.trimmingCharacters(in: .whitespaces)) }
            Pill(says, primary: true, wide: true) { done(name.trimmingCharacters(in: .whitespaces)) }
        }.padding(8)
    }
}

/// What one can do with a block. Where it is, is the same on all computers.
struct ArrangeSheet: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    let asked: OpenBlock
    @State private var step = ""

    var body: some View {
        let now = store.openNow, block = now.all.first { $0.id == asked.id } ?? asked
        let home = now.tabs.firstIndex { $0.blocks.contains { $0.id == block.id } }
        let beside = home.map { now.tabs[$0].blocks.filter { $0.id != block.id } } ?? []
        VStack(spacing: 0) {
            SheetTitle(block.title)
            switch step {
            case "name": Naming(name: block.title) { store.request("terminal_rename", ["terminal": block.key, "name": $0]); nav.sheet = nil }
            case "tab":
                ForEach(Array(now.tabs.enumerated()), id: \.offset) { at, tab in
                    if at != home {
                        Option(tab.name.isEmpty ? "Tab \(at + 1)" : tab.name, tab.blocks.map(\.title).joined(separator: ", "), icon: "panel") {
                            // One that is in no tab yet has to be somewhere first.
                            if home == nil { store.arrange("open", block.id) }
                            done("move_to_tab", ["at": at])
                        }
                    }
                }
                Option("A tab of its own", icon: "plus") { store.arrange("tab_new"); done("move", ["at": "edge"]) }
            case "swap": ForEach(beside) { other in Option(other.title, icon: other.icon) { done("swap", ["other": other.id]) } }
            default: ways(block, home, beside, now.arranges)
            }
        }.padding(.horizontal, 8)
    }

    @ViewBuilder private func ways(_ block: OpenBlock, _ home: Int?, _ beside: [OpenBlock], _ arranges: Bool) -> some View {
        Option("Show it here", icon: "phone") { nav.sheet = nil; nav.go(store, block.id) }
        if block.kind == "terminal" { Option("Rename", icon: "edit") { step = "name" } }
        if arranges {
            Group(text: "On your computers")
            HStack(spacing: 8) {
                ForEach([("Left", "left", "back"), ("Right", "right", "right"), ("Above", "top", "up"), ("Below", "bottom", "down")], id: \.0) { name, side, icon in
                    VStack(spacing: 6) { Icon(icon, 20, .ink); Text(name).type(12.5, .soft).lineLimit(1) }
                        .padding(.vertical, 13).frame(maxWidth: .infinity).lit(.quiet, 16).tap(name) { done(beside.isEmpty ? "open" : "split", ["side": side]) }
                }
            }.padding(6)
            if block.floats { Option("Put it beside the others", icon: "split-right") { done("split", ["side": "right"]) } } else { Option("Float it above the others", icon: "open") { done("float") } }
            if home != nil { Option(block.fills ? "Back to its size" : "Fill the window", icon: block.fills ? "shrink" : "grow") { done("fill") } }
            if !beside.isEmpty { Option("Swap with…", icon: "sort") { step = "swap" } }
            Option("Move to another tab…", icon: "panel") { step = "tab" }
            if home != nil && block.kind != "chat" { Option("Take it off the page", block.kind == "tool" ? "" : "It stays open", icon: "minimize") { done("close") } }
        }
        if block.kind == "terminal" { Option("End it", "It can be brought back for a minute", icon: "close") { store.closeShell(block.key); nav.sheet = nil } }
        if block.kind == "view" { Option("Close it", "It can be brought back for a minute", icon: "close") { store.closeView(block.key, block.title); nav.sheet = nil } }
    }

    private func done(_ what: String, _ more: [String: Any] = [:]) {
        store.arrange(what, asked.id, more)
        nav.sheet = nil
    }
}

/// What one can do with a whole tab.
struct TabSheet: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    let at: Int
    @State private var step = ""

    var body: some View {
        let tabs = store.openNow.tabs
        VStack(spacing: 0) {
            if tabs.indices.contains(at) {
                let tab = tabs[at]
                SheetTitle(tab.name.isEmpty ? "Tab \(at + 1)" : tab.name)
                switch step {
                case "name": Naming(name: tab.name) { act("tab_name", ["at": at, "name": $0]) }
                // The computer keeps the tab in front.
                case "save": Naming(name: tab.name, says: "Save") { act("tab_show", ["at": at]); store.command("tab_save", ["name": $0]) }
                default:
                    if at != store.openNow.active { Option("Show it on your computers", icon: "laptop") { act("tab_show", ["at": at]) } }
                    Option("Rename", icon: "edit") { step = "name" }
                    if at > 0 { Option("Move it forward", icon: "up") { act("tab_move", ["from": at, "at": at - 1]) } }
                    if at < tabs.count - 1 { Option("Move it back", icon: "down") { act("tab_move", ["from": at, "at": at + 1]) } }
                    Option("Save it to use again", "With what its terminals run, in any project", icon: "star") { step = "save" }
                    if tabs.count > 1 { Option("Close the tab", "What is in it stays open", icon: "close") { act("tab_close", ["at": at]) } }
                }
            }
        }.padding(.horizontal, 8)
    }

    private func act(_ what: String, _ more: [String: Any]) {
        store.arrange(what, nil, more)
        nav.sheet = nil
    }
}
