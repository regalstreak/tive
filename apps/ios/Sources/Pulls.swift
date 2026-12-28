import SwiftUI

/// The pull request of the branch: how it stands, its checks, what was said about it, and merging it.
struct PullPage: View {
    @Environment(Store.self) private var store

    var body: some View {
        Group {
            if let pull = store.pull { page(pull) } else { nothing }
        }
        .task(id: store.open) { store.askPull() }
        // While checks run, it is asked again.
        .task(id: store.pull) {
            guard let pull = store.pull, pull.running > 0, (try? await Task.sleep(for: .seconds(20))) != nil else { return }
            store.askPull()
        }
    }

    private var agent: String { store.agent?.name ?? "the agent" }

    private func visit(_ url: String?) {
        if let url, let link = WebLink(url) { UIApplication.shared.open(link.url) }
    }

    private func page(_ pull: PullRequest) -> some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 22) {
                    head(pull)
                    if pull.isOpen { watch }
                    if !pull.checks.isEmpty { checks(pull) }
                    review(pull)
                }.padding(.horizontal, 18).padding(.top, 10).padding(.bottom, 18)
            }
            if pull.isOpen { Merge(pull: pull, agent: agent).id(pull.number) }
        }
    }

    private var watch: some View {
        Toggle(isOn: Binding { store.meta.watchesPull } set: { store.request("pull_watch", ["sid": store.open, "on": $0]) }) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Keep an eye on it").type(16, .ink, .medium)
                Text("\(agent) fixes checks that fail, looks at what your team says, and resolves conflicts").type(13.5, .muted)
            }
        }.tint(.accent).padding(14).lit(.card, 16)
    }

    private func head(_ pull: PullRequest) -> some View {
        let (word, color): (String, Color) = switch pull.state {
        case "merged": ("Merged", .accent)
        case "closed": ("Closed", .removed)
        case "draft": ("Draft", .muted)
        default: ("Open", .added)
        }
        return VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .top, spacing: 6) {
                Text(pull.title).type(18, .ink, .semibold).frame(maxWidth: .infinity, alignment: .leading)
                RoundButton("open", "Open it on GitHub", size: 36, glyph: 17) { visit(pull.url) }
            }
            HStack(spacing: 8) {
                Dot(color)
                Text(verbatim: "\(word) · #\(pull.number)").type(14, .soft)
                Counts(added: pull.additions, removed: pull.deletions)
            }
            Text("\(pull.head) into \(pull.base)").type(14, .muted).lineLimit(1)
        }
    }

    private func title(_ name: String, _ says: String) -> some View {
        HStack { Text(name).type(16, .ink, .medium); Spacer(); Text(says).type(13.5, .muted).lineLimit(1) }.padding(.bottom, 4)
    }

    private func checks(_ pull: PullRequest) -> some View {
        VStack(spacing: 0) {
            title("Checks", pull.checksSay)
            ForEach(pull.checks.indices, id: \.self) { ix in
                let check = pull.checks[ix]
                HStack(spacing: 12) {
                    Group {
                        switch check.state {
                        case "failed": Icon("close", 15, .removed)
                        case "running": Working()
                        case "passed": Icon("check", 15, .added)
                        default: Icon("minimize", 15, .faint)
                        }
                    }.frame(width: 24)
                    Text(check.name).type(15, check.state == "failed" ? .ink : .soft).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                    if let of = check.of { Text(of).type(13, .faint).lineLimit(1) }
                }.frame(minHeight: 40).contentShape(Rectangle()).tap("\(check.name) \(check.state)", shrink: 0.985) { visit(check.url) }
            }
            if pull.isOpen && pull.failed > 0 {
                Pill("Let \(agent) fix it", primary: true, wide: true) { store.pullTask("checks") }.padding(.top, 10)
            }
        }
    }

    private func review(_ pull: PullRequest) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            title("Review", pull.reviewSays)
            if pull.earlier > 0 { Text("\(pull.earlier) earlier comments are on GitHub").type(13, .faint) }
            ForEach(pull.comments.indices, id: \.self) { ix in
                let said = pull.comments[ix]
                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Text(said.by).type(15, .ink, .medium).lineLimit(1)
                        Spacer()
                        if let at = said.at { Text(ago(at)).type(13, .faint) }
                    }
                    if let path = said.path { Text(said.line.map { "\(path):\($0)" } ?? path).type(12.5, .muted, mono: true).lineLimit(1) }
                    Text(said.text.split(whereSeparator: \.isNewline).filter { !$0.allSatisfy(\.isWhitespace) }.prefix(6).joined(separator: "\n")).type(14.5, .soft)
                }.padding(14).frame(maxWidth: .infinity, alignment: .leading).lit(.card, 16).tap("Comment of \(said.by)", shrink: 0.985) { visit(said.url) }
            }
            if pull.isOpen && !pull.comments.isEmpty { Pill("Let \(agent) go through them", wide: true) { store.pullTask("comments") } }
        }
    }

    private var nothing: some View {
        VStack(spacing: 6) {
            if store.pullAsked {
                let onMain = store.standing?.branch == store.standing?.defaultBranch
                Text(store.pullProblem != nil ? "Cannot ask GitHub" : onMain ? "No pull request" : "No pull request yet").type(17, .ink, .medium)
                Text(store.pullProblem ?? (onMain ? "One is made from a branch. Commit to a new one to start it" : "Commit and push this branch, and create one there"))
                    .type(15, .muted).multilineTextAlignment(.center)
                if store.pullProblem != nil { Pill("Try again", height: 38) { store.forgetPull(); store.askPull() }.padding(.top, 8) }
            } else { Working() }
        }.padding(32).frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

private struct Merge: View {
    @Environment(Store.self) private var store
    let pull: PullRequest, agent: String
    @State private var sure = false

    var body: some View {
        VStack(spacing: 8) {
            if let blocks = pull.blocks { Text(blocks).type(13.5, .muted) }
            if pull.conflicts { Pill("Let \(agent) resolve it", wide: true) { store.pullTask("conflicts") } }
            let label = store.gitBusy ? "Merging…" : sure ? "Tap again to merge into \(pull.base)" : "Merge into \(pull.base)"
            Pill(label, primary: true, wide: true, enabled: pull.blocks == nil && !store.gitBusy) {
                if sure { store.git("pull_merge", ["number": pull.number]) }
                sure.toggle()
            }
        }.padding(.horizontal, 18).padding(.vertical, 10)
    }
}
