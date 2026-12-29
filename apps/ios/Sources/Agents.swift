import SwiftUI

/// Agents that can be added to the computer: from the list of those that speak ACP, or by a command.
struct NewAgentSheet: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @State private var query = ""

    var body: some View {
        let typed = query.trimmingCharacters(in: .whitespaces), word = typed.lowercased()
        let found = (store.registry ?? []).filter { word.isEmpty || $0.name.lowercased().contains(word) || $0.about.lowercased().contains(word) }
        VStack(spacing: 0) {
            SheetTitle("Add an agent")
            Search(query: $query, hint: "Search, or type a command: my-agent acp").padding(6)
            ScrollView {
                LazyVStack(spacing: 0) {
                    if typed.contains(" ") || (!typed.isEmpty && store.registry != nil && found.isEmpty) {
                        Option("Add by this command", typed, icon: "terminal") {
                            let name = typed.split(separator: " ").first.map { fileName(String($0)) } ?? typed
                            ask(name, typed) { store.request("agent_add", ["command": typed]) }
                        }
                    }
                    if store.registry == nil { Working().padding(32) }
                    if let why = store.registryProblem { Text("The list could not be loaded: \(why)").type(15, .muted).padding(14) }
                    ForEach(found) { agent in row(agent) }
                }
            }.scrollDismissesKeyboard(.immediately)
        }.padding(.horizontal, 8).padding(.top, 24).presentationDragIndicator(.visible).modifier(SheetBack()).task { store.request("agent_registry") }
    }

    private func row(_ agent: ListedAgent) -> some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 1) {
                Text(agent.name).type(16).lineLimit(1)
                Text(agent.needs ?? agent.about).type(13.5, .muted).lineLimit(2)
                let under = [agent.runs, agent.license].compactMap(\.self).joined(separator: "  ·  ")
                if !under.isEmpty { Text(under).type(12.5, .faint).lineLimit(1) }
            }.frame(maxWidth: .infinity, alignment: .leading)
            if agent.added && !agent.newer { Text("Added").type(14, .muted) } else if let runs = agent.runs {
                Pill(agent.newer ? "Update" : "Add", height: 36) { ask(agent.name, runs) { store.request("agent_add", ["entry": agent.entry]) } }
            } else if let site = agent.site { Pill("Website", height: 36) { if let link = WebLink(site) { UIApplication.shared.open(link.url) } } }
        }.padding(.horizontal, 14).padding(.vertical, 10)
    }

    /// The question lies under a sheet of the system, so this one goes first.
    private func ask(_ name: String, _ runs: String, _ add: @escaping () -> Void) {
        nav.sheet = nil
        let facts = [Question.Fact(name: "It runs", value: runs, exact: true)]
        store.questions.append(Question(title: "Add \(name)?", detail: "It runs on your computer, and can do there what you let agents do.", yes: "Add", facts: facts, kind: .link, onYes: add))
    }
}
