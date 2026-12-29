import SwiftUI

/// What was put aside, to have it back, and what was committed.
struct PastPage: View {
    @Environment(Store.self) private var store

    var body: some View {
        ZStack {
            if let past = store.past {
                if past.commits.isEmpty && past.stashes.isEmpty { Text("Nothing was committed yet").type(15, .muted) } else {
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 0) {
                            ForEach(past.stashes) { one in
                                line(one.title.isEmpty ? "Changes on \(one.branch)" : one.title, "Put aside · \(ago(one.at))") {
                                    Pill("Bring back", enabled: !store.gitBusy, height: 34) { store.git("bring_out", ["commit": one.id]) }
                                }
                            }
                            ForEach(past.commits) { one in
                                line(one.title, "\(one.short) · \(one.by) · \(ago(one.at))\(one.waits ? " · not pushed" : "")") { EmptyView() }
                            }
                            if past.more { Pill("Earlier ones", height: 34) { store.askPast(past.commits.count) }.padding(.top, 8) }
                        }.padding(EdgeInsets(top: 0, leading: 20, bottom: 30, trailing: 12))
                    }
                }
            } else { Working() }
        }.frame(maxWidth: .infinity, maxHeight: .infinity).onAppear { store.askPast() }
    }

    private func line(_ title: String, _ about: String, @ViewBuilder end: () -> some View) -> some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 1) {
                Text(title).type(15).lineLimit(2)
                Text(about).type(12.5, .faint).lineLimit(1)
            }.frame(maxWidth: .infinity, alignment: .leading)
            end()
        }.padding(.vertical, 8)
    }
}

/// A merge or the like that waits for decisions, and the ways out of it.
struct Unfinished: View {
    @Environment(Store.self) private var store
    let standing: Standing
    @State private var sure = false

    var body: some View {
        let count = standing.conflicts, free = !store.gitBusy
        VStack(alignment: .leading, spacing: 10) {
            Text(count == 0 ? "This \(standing.unfinished ?? "merge") can go on" : count == 1 ? "1 file does not fit together" : "\(count) files do not fit together").type(14.5, .ink, .medium)
            HStack(spacing: 8) {
                if count > 0 { Pill("Ask the agent", primary: true, height: 36) { store.conflictTask() } }
                if count == 0, standing.unfinished != nil { Pill("Go on", primary: true, enabled: free, height: 36) { store.git("git_finish") } }
                if standing.unfinished != nil {
                    Pill(sure ? "Tap again" : "Give up", enabled: free, height: 36) {
                        if sure { store.git("git_finish", ["gives_up": true]) }
                        sure.toggle()
                    }
                }
            }
        }.padding(12).frame(maxWidth: .infinity, alignment: .leading).lit(.card, 20).padding(.horizontal, 12).padding(.vertical, 8)
    }
}

/// Whether a file goes into the next commit.
struct Tick: View {
    let staged: String?, onTap: () -> Void

    var body: some View {
        RoundedRectangle(cornerRadius: 6).fill(staged == nil ? Color.clear : .accent)
            .overlay { if let staged { Icon(staged == "all" ? "check" : "minimize", 13, .white) } else { RoundedRectangle(cornerRadius: 6).strokeBorder(Color.faint) } }
            .frame(width: 20, height: 20).padding(.leading, 10).padding(.vertical, 8).contentShape(Rectangle()).tap { onTap() }
            .accessibilityLabel(staged == nil ? "Not in the commit" : "In the commit")
    }
}
