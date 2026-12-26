import SwiftUI

/// Files, their diffs, and the one next step from here to a pull request.
struct ChangesPage: View {
    @Environment(Store.self) private var store
    @State private var opened: Set<String> = []
    /// What was tapped once to be undone; everything if empty.
    @State private var sure: String?
    /// Says so when the computer stays out of reach.
    @State private var late = false

    var body: some View {
        let files = store.standing?.files ?? []
        VStack(spacing: 0) {
            Choices(names: ["Not committed", "Last turn"], chosen: store.turnOnly ? 1 : 0) { store.showScope($0 == 1); opened = []; sure = nil }
                .frame(maxWidth: .infinity, alignment: .leading).padding(.leading, 14).padding(.bottom, 6)
            if files.isEmpty { empty } else {
                HStack(spacing: 9) {
                    Text(files.count == 1 ? "1 file" : "\(files.count) files").type(14, .muted)
                    Counts(added: files.reduce(0) { $0 + $1.additions }, removed: files.reduce(0) { $0 + $1.deletions })
                    Spacer()
                    if store.turnOnly { Text(sure == "" ? "Tap again to undo all" : "Undo turn").type(14, sure == "" ? .removed : .soft).padding(10).tap { undo("") } }
                }.padding(.leading, 20).padding(.trailing, 12).frame(minHeight: 38)
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(files) { file in
                            row(file)
                            if opened.contains(file.path) { diff(file).transition(.opacity) }
                        }
                    }.padding(.horizontal, 8).animation(.glide, value: files.map(\.path)).animation(.glide, value: store.diffs.count)
                }.scrollDismissesKeyboard(.immediately)
            }
            if let standing = store.standing, standing.isRepo { Foot(standing: standing) }
        }.onAppear(perform: store.refreshChanges)
        .task(id: store.connected) {
            late = false
            try? await Task.sleep(for: .seconds(3.5))
            if !Task.isCancelled { late = true }
        }
    }

    private func undo(_ path: String) {
        if sure != path { sure = path; return }
        sure = nil
        let file = path.isEmpty ? nil : path
        if store.turnOnly { store.git("undo_turn", ["path": file, "scope": "turn"]) } else { store.git("discard", ["path": file]) }
    }

    @ViewBuilder private var empty: some View {
        VStack(spacing: 4) {
            if let standing = store.standing {
                let (title, detail) = !standing.isRepo ? ("No git here", "Run git init in this folder to see and undo changes")
                    : store.turnOnly ? ("Nothing", "The last turn changed no files") : ("All committed", "Changes show up here as they are made")
                Text(title).type(17, .ink, .medium)
                Text(detail).type(15, .muted).multilineTextAlignment(.center)
            } else if late && !store.connected {
                Text("Cannot reach your computer").type(17, .ink, .medium)
                Text("Is it awake and online?").type(15, .muted).multilineTextAlignment(.center)
                Pill("Try again", height: 36) { store.wake() }.padding(.top, 6)
            } else { Working() }
        }.padding(32).frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func row(_ file: ChangedFile) -> some View {
        let isOpen = opened.contains(file.path)
        return HStack(spacing: 10) {
            HStack(spacing: 10) {
                Arrow(open: isOpen, size: 13)
                FileIcon(file.path)
                VStack(alignment: .leading, spacing: 1) {
                    Text(fileName(file.path)).type(15.5, file.status == "added" ? .added : file.status == "deleted" ? .removed : .ink).lineLimit(1)
                    let folder = file.oldPath.map { "was \(fileName($0))" } ?? folderName(file.path)
                    if !folder.isEmpty { Text(folder).type(12.5, .faint).lineLimit(1) }
                }.frame(maxWidth: .infinity, alignment: .leading)
            }.padding(.leading, 12).padding(.vertical, 9).press {
                sure = nil
                if isOpen { withAnimation(.glide) { _ = opened.remove(file.path) } } else {
                    withAnimation(.glide) { _ = opened.insert(file.path) }
                    if store.diffs[file.path] == nil { store.loadDiff(file.path) }
                }
            }
            if sure == file.path { Text("Tap again to undo").type(14, .removed).padding(10).tap { undo(file.path) } } else {
                Counts(added: file.additions, removed: file.deletions)
                RoundButton("undo", "Undo changes to this file", glyph: 16, color: .faint) { undo(file.path) }
            }
        }.padding(.trailing, 4)
    }

    @ViewBuilder private func diff(_ file: ChangedFile) -> some View {
        if file.binary { note("Not text, so there is nothing to show") } else if let lines = store.diffs[file.path] {
            if lines.isEmpty { note("Only its name or permissions changed") }
            ForEach(lines.indices, id: \.self) { DiffRow(line: lines[$0]) }
        } else { Working().padding(20) }
    }

    private func note(_ text: String) -> some View { Text(text).type(14, .faint).padding(EdgeInsets(top: 6, leading: 34, bottom: 12, trailing: 0)) }
}

private struct DiffRow: View {
    let line: DiffLine

    var body: some View {
        if line.kind == "~" {
            HStack(spacing: 10) {
                Rule()
                Text(line.number == 1 ? "1 line" : "\(line.number) lines").type(12, .faint).fixedSize()
                Rule()
            }.padding(.vertical, 8)
        } else {
            let mark: Color = line.kind == "+" ? .added : line.kind == "-" ? .removed : .clear
            HStack(alignment: .firstTextBaseline, spacing: 0) {
                Text("\(line.number)").type(11.5, .faint, mono: true).frame(width: 38, alignment: .trailing).padding(.trailing, 6)
                Text(line.kind == "-" ? "−" : line.kind).type(12.5, mark, mono: true).frame(width: 13, alignment: .leading)
                Text(coloured(line.text.isEmpty ? " " : line.text, line.tokens)).type(12.5, .soft, mono: true).frame(maxWidth: .infinity, alignment: .leading).padding(.trailing, 6)
            }.padding(.vertical, 1.5).background(mark.opacity(line.kind == " " ? 0 : 0.12))
        }
    }
}

private let steps = ["commit": "Commit", "push": "Push", "merge": "Merge", "pull_request": "Create pull request", "remove_worktree": "Remove copy"]

private struct Foot: View {
    @Environment(Store.self) private var store
    let standing: Standing
    @State private var message = ""

    private var next: String? {
        let side = standing.branch != nil && standing.branch != standing.defaultBranch, shares = standing.remote != nil && standing.branch != nil
        if !standing.files.isEmpty { return store.turnOnly ? nil : "commit" }
        if store.meta.isCopy { return standing.ownCommits == 0 ? "remove_worktree" : "merge" }
        if shares && (standing.ahead > 0 || standing.upstream == nil) { return "push" }
        return shares && side ? "pull_request" : nil
    }

    private var text: String {
        let typed = message.trimmingCharacters(in: .whitespacesAndNewlines), name = store.meta.title
        if !typed.isEmpty { return typed }
        guard name.count > 72 else { return name }
        let cut = name.prefix(72), words = cut.split(separator: " ")
        // A title with no space in it keeps all 72 characters rather than becoming empty.
        return words.count > 1 ? words.dropLast().joined(separator: " ") : String(cut)
    }

    var body: some View {
        let next = next, free = !store.gitBusy
        VStack(spacing: 10) {
            if next == "commit" || next == "pull_request" { Field(value: $message, hint: next == "commit" ? "Commit message" : "Title") }
            HStack(spacing: 8) {
                Icon("branch", 17)
                Text(standing.branch ?? "No branch").type(14, .muted).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                if next == "merge" && standing.remote != nil { Pill("Pull request", enabled: free, onTap: propose) }
                if let next {
                    Pill(free ? steps[next]! : "Working…", primary: true, enabled: free) {
                        switch next {
                        case "commit": store.git("commit", ["message": text])
                        case "pull_request": propose()
                        case "remove_worktree": store.request(next, ["sid": store.open])
                        default: store.git(next)
                        }
                        message = ""
                    }
                }
            }
        }.padding(.horizontal, 16).padding(.vertical, 10)
    }

    private func propose() { store.git("pull_request", ["title": text, "body": ""]) }
}
