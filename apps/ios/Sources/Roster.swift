import SwiftUI

/// A chat, and the computer it is on if that is not the one looked at.
private struct Agented: Identifiable {
    let session: Session, computer: OtherComputer?
    var id: String { (computer?.id ?? "") + " " + session.sid }
}

/// What is longer is read in the chat before it is answered.
private let short = 600

/// All agents at once, of every project and computer: who needs the user, who works, who is done.
struct RosterPage: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav

    var body: some View {
        let groups = groups()
        let heads: [(String, Color)] = [("Needs you", .working), ("Working", .accent), ("Done", .added), ("Later", .faint)]
        VStack(spacing: 0) {
            PageHead(title: "All agents", onBack: nav.leave) {}
            if groups.allSatisfy(\.isEmpty) {
                VStack(spacing: 12) {
                    Text(store.connected ? "Nothing going on. What agents do in any project shows up here." : "Cannot reach your computer").type(15, .muted).multilineTextAlignment(.center)
                    if !store.connected { Pill("Try again", height: 36) { store.wake() } }
                }.padding(36).frame(maxHeight: .infinity)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 8) {
                        ForEach(groups.indices, id: \.self) { at in
                            if !groups[at].isEmpty {
                                HStack(spacing: 8) {
                                    Dot(heads[at].1)
                                    Text(heads[at].0).type(15, .ink, .medium)
                                    Text("\(groups[at].count)").type(14, .faint)
                                }.padding(EdgeInsets(top: 14, leading: 4, bottom: 2, trailing: 0)).accessibilityElement(children: .combine).accessibilityAddTraits(.isHeader)
                                ForEach(groups[at]) { AgentCard(row: $0, at: at) }
                            }
                        }
                    }.padding(.horizontal, 16).padding(.bottom, 40).column().animation(.glide, value: groups.map { $0.map(\.id) })
                }
            }
        }
    }

    private func groups() -> [[Agented]] {
        let here = Dictionary(store.sessions.map { ($0.sid, $0) }) { first, _ in first }
        return (0..<4).map { at in
            let ours = (store.roster.indices.contains(at) ? store.roster[at] : []).compactMap { here[$0] }.map { Agented(session: $0, computer: nil) }
            let all = ours + store.others.flatMap { computer in
                (computer.roster.indices.contains(at) ? computer.roster[at] : []).compactMap { sid in computer.sessions.first { $0.sid == sid } }.map { Agented(session: $0, computer: computer) }
            }
            // As the core sorts those of one computer.
            return all.sorted { a, b in at == 0 ? a.session.mtime < b.session.mtime : at == 1 ? a.session.since > b.session.since : a.session.mtime > b.session.mtime }
        }
    }
}

private struct AgentCard: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    let row: Agented, at: Int
    /// The question that was there long enough to be meant by a tap.
    @State private var ready: String?

    var body: some View {
        let session = row.session, dialog = session.blocked ? session.dialog : nil
        let asked = dialog.map { $0.message.isEmpty ? $0.title : $0.message } ?? ""
        let isCommand = dialog.map { !$0.message.isEmpty && $0.title.hasPrefix("Run this") } ?? false
        let isLong = asked.count > short || asked.split(separator: "\n", omittingEmptySubsequences: false).count > 12
        let says = at == 0 && !asked.isEmpty ? asked : at < 2 ? session.doing : session.outcome
        // The answers lie beside what opens the chat, or VoiceOver would not find them.
        Card {
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 9) {
                    Icon("agent-" + session.agent, 16, .soft)
                    Text(session.title).type(15.5, .ink, .medium).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                    if at == 1 { Working(dot: 4) }
                }
                if let dialog, !dialog.message.isEmpty { Text(dialog.title).type(14, .soft) }
                if !says.isEmpty { Text(says).type(isCommand ? 13 : 14, .muted, mono: isCommand).lineLimit(at == 0 && !isLong ? 14 : 3) }
                HStack(spacing: 8) {
                    Text(place).type(12.5, .faint).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                    if let sum = session.changes { Counts(added: sum.additions, removed: sum.deletions) }
                    Text(session.later?.says ?? ago(session.busy && session.since > 0 ? session.since : session.mtime)).type(12.5, .faint)
                }
            }.padding(.horizontal, 14).padding(.top, 12).padding(.bottom, dialog == nil ? 12 : 8).frame(maxWidth: .infinity, alignment: .leading)
                .press(20, onHold: row.computer == nil ? { nav.sheet = .chat(session) } : nil, onTap: open)
            if let dialog {
                Group {
                    if dialog.method == "secret" || dialog.options.isEmpty { Pill("Answer", height: 38, onTap: open) } else if isLong {
                        Pill("Read it and answer", height: 38, onTap: open)
                    } else {
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 8) {
                                ForEach(dialog.options.indices, id: \.self) { ix in
                                    Pill(dialog.options[ix], primary: ix == 0, enabled: ready == dialog.id, height: 38) { store.answer(session, of: row.computer?.id, dialog.options[ix]) }
                                }
                            }
                        }.task(id: dialog.id) { try? await Task.sleep(for: .seconds(0.7)); ready = dialog.id }
                    }
                }.padding(.horizontal, 14).padding(.bottom, 12)
            }
        }
    }

    /// Whoever started it says best what it is for.
    private var place: String {
        let by = row.computer == nil ? store.sessions.first { $0.sid == row.session.by } : nil
        return [by.map { "for “\($0.title)”" } ?? projectName(row.session.folder), row.computer?.name].compactMap(\.self).joined(separator: " · ")
    }

    private func open() {
        if let computer = row.computer { return store.show(row.session.sid, of: computer.id) }
        store.open(row.session.sid)
        nav.leave()
        nav.showSidebar(false)
    }
}
