import QuickLook
import SwiftUI

/// A text field holds all of it at once, which phones are slow at.
private let editable = 120_000

struct FilesPage: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @State private var query = ""
    /// Says so when the computer stays out of reach.
    @State private var late = false

    private struct Row: Identifiable { let id: String, entry: Entry, depth: Int }

    var body: some View {
        // The files stay below, so that the way back leads to the same place.
        ZStack {
            tree.opacity(store.file == nil ? 1 : 0).offset(x: store.file == nil ? 0 : -14).allowsHitTesting(store.file == nil).accessibilityHidden(store.file != nil)
            if let file = store.file { FilePage(file: file).id(file.path).transition(.opacity.combined(with: .offset(x: 14))) }
        }
        .animation(.glide, value: store.file?.path)
        .onChange(of: [store.open, "\(store.connected)", "\(String(describing: store.meta.changes))"], initial: true) {
            store.listFolder("")
            store.openFolders.forEach(store.listFolder)
            if let file = store.file { store.readFile(file.path) }
        }
    }

    private var tree: some View {
        VStack(spacing: 0) {
            Search(query: $query, hint: "Find a file").padding(.horizontal, 14).padding(.vertical, 4)
            ScrollView {
                // Nothing is listed until the first folder arrives; offline that may be never.
                if store.folders[""] == nil {
                    if late && !store.connected { offline } else { Working().padding(40) }
                } else {
                    LazyVStack(spacing: 0) { ForEach(rows) { row in view(row).transition(.opacity) } }.padding(.horizontal, 8).padding(.bottom, 40)
                        // What was found moves with every letter.
                        .animation(query.isEmpty ? .glide : nil, value: rows.map(\.id))
                }
            }.scrollDismissesKeyboard(.immediately)
        }.onChange(of: query) { if !query.allSatisfy(\.isWhitespace) { store.command("files", ["query": query.trimmingCharacters(in: .whitespaces)]) } }
        .task(id: store.connected) {
            late = false
            try? await Task.sleep(for: .seconds(3.5))
            if !Task.isCancelled { late = true }
        }
    }

    private var offline: some View {
        VStack(spacing: 8) {
            Text("Cannot reach your computer").type(17, .ink, .medium)
            Text("Is it awake and online?").type(15, .muted).multilineTextAlignment(.center)
            Pill("Try again", height: 36) { store.wake() }
        }.padding(40).frame(maxWidth: .infinity)
    }

    private func view(_ row: Row) -> some View {
        HStack(spacing: 9) {
            let isOpen = store.openFolders.contains(row.id)
            if row.entry.isDir { Arrow(open: isOpen, size: 12) } else { Color.clear.frame(width: 12, height: 12) }
            Group { if row.entry.isDir { Icon(isOpen ? "folder-open" : "folder", 18) } else { FileIcon(row.id) } }.opacity(row.entry.ignored ? 0.5 : 1)
            Text(fileName(row.entry.name)).type(15, row.entry.ignored ? .faint : .ink).lineLimit(1).layoutPriority(1)
            // Found files say where they are, after their name.
            Text(folderName(row.entry.name)).type(13, .faint).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
        }.padding(.leading, 10 + 18 * CGFloat(row.depth)).padding(.trailing, 10).frame(minHeight: 44)
            .press(onHold: { store.draft.put("\(store.draft.text)@\(row.id) "); nav.leave() }) {
                if !row.entry.isDir {
                    let beside = rows.filter { !$0.entry.isDir && folderName($0.id) == folderName(row.id) }.map(\.id)
                    if !store.look(row.id, among: beside) && !store.openByPlugin(row.id) { store.readFile(row.id) }
                } else if store.openFolders.remove(row.id) == nil { store.openFolders.insert(row.id); store.listFolder(row.id) }
            }
    }

    private var rows: [Row] {
        if !query.allSatisfy(\.isWhitespace) { return store.files.paths.map { Row(id: $0, entry: Entry(name: $0, isDir: false, ignored: false), depth: 0) } }
        var rows: [Row] = []
        func add(_ folder: String, _ depth: Int) {
            for entry in store.folders[folder] ?? [] {
                let path = folder.isEmpty ? entry.name : folder + "/" + entry.name
                rows.append(Row(id: path, entry: entry, depth: depth))
                if store.openFolders.contains(path) { add(path, depth + 1) }
            }
        }
        add("", 0)
        return rows
    }
}

private struct FilePage: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    let file: Opened
    @State private var writing: String?
    /// The first and last chosen line.
    @State private var chosen: (Int, Int)?
    /// As it was when the writing began: what is on disk may move on.
    @State private var before = 0
    @State private var shown: URL?
    @State private var getting = false
    /// Looks at what a page is written as.
    @State private var source = false
    /// A changed text that was asked to be thrown away once.
    @State private var sure = false

    var body: some View {
        VStack(spacing: 0) {
            head
            if writing != nil {
                TextEditor(text: Binding { writing ?? "" } set: { writing = $0 }).type(13, mono: true).scrollContentBackground(.hidden).tint(.accent)
                    .autocorrectionDisabled().textInputAutocapitalization(.never).keyboardType(.asciiCapable).padding(.horizontal, 12)
            } else if let problem = file.problem { note("Cannot show it: \(problem)") } else if let data = file.data {
                if let bytes = Data(base64Encoded: data, options: .ignoreUnknownCharacters), let image = UIImage(data: bytes) {
                    Image(uiImage: image).resizable().scaledToFit().padding(16).frame(maxWidth: .infinity, maxHeight: .infinity).accessibilityLabel(file.path)
                } else { note("The picture is damaged") }
            } else if !file.blocks.isEmpty && !source {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 12) { ForEach(file.blocks.indices, id: \.self) { BlockView(block: file.blocks[$0]) } }
                        .padding(.horizontal, 20).padding(.top, 10).padding(.bottom, 60)
                }.appears()
            } else if file.text != nil { Code(lines: file.lines, chosen: chosen, wanted: store.wantedLine.map { $0 - 1 }, onFound: { store.wantedLine = nil; chosen = ($0, $0) }, onChoose: choose) } else if file.modified == 0 {
                Working().frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                VStack(spacing: 14) {
                    FileIcon(file.path, 52)
                    Text("Cannot be shown here · \(megabytes(file.size))").type(15, .muted)
                    Pill(save == nil ? "Save to Files" : save?.saved == nil ? "Stop" : "Open", primary: save == nil || save?.saved != nil, onTap: act)
                    // The system can show more than we do: documents, tables, slides, models.
                    Pill(getting ? "Getting it…" : "Have a look", enabled: !getting) {
                        getting = true
                        Task {
                            do { shown = try await store.saves.copy(store.thing(file.path)) } catch { store.toast = "Could not get it: \(error.localizedDescription)" }
                            getting = false
                        }
                    }
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }.quickLookPreview($shown)
            // A line that is named is one of the source.
            .onAppear { if store.wantedLine != nil { source = true } }
    }

    private var save: Save? { store.saves.of(store.thing(file.path)) }

    private func act() {
        guard let save else { return store.saves.start(store.thing(file.path)) }
        if let saved = save.saved { shown = saved } else { store.saves.cancel(save) }
    }

    private var head: some View {
        HStack(spacing: 6) {
            RoundButton(writing != nil ? "close" : "back", writing != nil ? "Discard the changes" : "Back to the files") {
                if writing == nil { store.file = nil; return }
                // A changed text is not thrown away by a stray tap.
                if writing == file.text || sure { writing = nil; sure = false; return }
                sure = true
                store.toast = "Tap again to discard the changes"
            }
            FileIcon(file.path)
            VStack(alignment: .leading, spacing: 1) {
                Text(fileName(file.path)).type(15, .ink, .medium).lineLimit(1)
                if !under.isEmpty { Text(under).type(12.5, save == nil ? .faint : .accent).lineLimit(1) }
            }.frame(maxWidth: .infinity, alignment: .leading)
            if let written = writing {
                Pill("Save", primary: true, height: 36) {
                    store.command("write_file", ["path": file.path, "text": written, "modified": before])
                    writing = nil
                }
            } else {
                if !file.blocks.isEmpty { RoundButton(source ? "file-text" : "code", source ? "Show as a page" : "Show the source") { source.toggle(); chosen = nil } }
                if file.modified != 0 {
                    let (icon, label) = save == nil ? ("download", "Save to Files") : save?.saved == nil ? ("close", "Stop saving") : ("open", "Open")
                    RoundButton(icon, label, onTap: act)
                }
                if let text = file.text, text.utf8.count < editable { RoundButton("edit", "Edit") { before = file.modified; writing = text } }
                Pill("Add", height: 36, onTap: add)
            }
        }.padding(.leading, 6).padding(.trailing, 12)
    }

    private var under: String {
        guard let save else { return folderName(file.path) }
        if save.saved != nil { return "In Files, under Tive" }
        return save.size == 0 ? "Saving…" : "Saving \(save.got * 100 / save.size)% of \(megabytes(save.size))"
    }

    private func choose(_ line: Int, _ extends: Bool) {
        store.feel(.step)
        if extends, let now = chosen { chosen = (now.0, line) } else if let now = chosen, now == (line, line) { chosen = nil } else { chosen = (line, line) }
    }

    private func add() {
        if let chosen, file.text != nil {
            let (first, last) = (min(chosen.0, chosen.1), min(max(chosen.0, chosen.1), file.lines.count - 1))
            let place = first == last ? "line \(first + 1)" : "lines \(first + 1)–\(last + 1)"
            store.draft.quote("From `\(file.path)`, \(place):", (file.path as NSString).pathExtension, file.lines[first...last].map(\.text).joined(separator: "\n"))
        } else {
            store.draft.put("\(store.draft.text)@\(file.path) ")
        }
        store.file = nil
        nav.leave()
    }

    private func note(_ text: String) -> some View { Text(text).type(15, .muted).multilineTextAlignment(.center).padding(32).frame(maxWidth: .infinity, maxHeight: .infinity) }
}

/// Tap a line to choose it, and hold another to choose all between.
private struct Code: View {
    let lines: [Opened.Line], chosen: (Int, Int)?
    /// Such as the line that an error in a terminal names.
    let wanted: Int?, onFound: (Int) -> Void, onChoose: (Int, Bool) -> Void
    @ScaledMetric(relativeTo: .body) private var scale = 1.0

    var body: some View {
        let lit = chosen.map { min($0.0, $0.1)...max($0.0, $0.1) }
        let gutter = CGFloat(max("\(lines.count)".count, 2)) * 8 + 18
        // All lines go sideways together, so there has to be room for the longest.
        let longest = CGFloat(min(lines.map(\.text.count).max() ?? 0, 2000)) * 7.8 * scale + 40
        GeometryReader { room in
            ScrollViewReader { reader in
            ScrollView([.vertical, .horizontal]) {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(lines.indices, id: \.self) { ix in
                        HStack(alignment: .firstTextBaseline, spacing: 0) {
                            Text("\(ix + 1)").type(12, .faint, mono: true).lineLimit(1).frame(width: gutter * scale, alignment: .trailing).padding(.trailing, 10)
                            Text(coloured(lines[ix].text.isEmpty ? " " : lines[ix].text, lines[ix].tokens)).type(12.5, .soft, mono: true).lineLimit(1).fixedSize()
                            Spacer(minLength: 0)
                        }
                        .padding(.vertical, 2).background(lit?.contains(ix) == true ? Color.accent.opacity(0.22) : .clear).contentShape(Rectangle())
                        .onTapGesture { onChoose(ix, false) }.onLongPressGesture { onChoose(ix, true) }
                    }
                }.frame(width: max(longest + gutter, room.size.width), alignment: .leading).frame(minHeight: room.size.height, alignment: .top).padding(.top, 6).padding(.bottom, 60)
            }.defaultScrollAnchor(.topLeading)
                .onChange(of: wanted, initial: true) {
                    guard let wanted, !lines.isEmpty else { return }
                    let line = min(max(wanted, 0), lines.count - 1)
                    DispatchQueue.main.async { reader.scrollTo(line, anchor: UnitPoint(x: 0, y: 0.3)); onFound(line) }
                }
            }
        }
    }
}
