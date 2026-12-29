import SwiftUI

/// The MCP servers and skills of all agents. `can` are those whose servers can be changed.
struct Kit {
    struct Server: Identifiable { let name: String, says: String, agents: [String]; var id: String { name } }
    struct Skill: Identifiable { let name: String, about: String, agents: [String], shared: Bool; var id: String { name } }
    let servers: [Server], skills: [Skill], can: [String], canSkills: [String], problems: [(agent: String, why: String)], failed: [(agent: String, why: String)]

    init(_ j: J) {
        func whys(_ j: J) -> [(agent: String, why: String)] { (j.any as? [String: Any] ?? [:]).compactMap { id, why in (why as? String).map { (id, $0) } }.sorted { $0.agent < $1.agent } }
        servers = j["servers"].list.map { Server(name: $0["name"].str, says: $0["says"].str, agents: $0["agents"].list.map(\.str)) }
        skills = j["skills"].list.map { Skill(name: $0["name"].str, about: $0["about"].str, agents: $0["agents"].list.map(\.str), shared: $0["shared"].flag) }
        can = j["can"].list.map(\.str); canSkills = j["canSkills"].list.map(\.str); problems = whys(j["problems"]); failed = whys(j["failed"])
    }
}

private extension Store {
    func names(_ ids: [String]) -> String { ids.map { id in agents.first { $0.id == id }?.name ?? id }.joined(separator: ", ") }
}

struct KitSettings: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav

    var body: some View {
        Group {
            // On something that is there before the answer is, or it would never be asked.
            Color.clear.frame(height: 0).onChange(of: store.connected, initial: true) { if store.connected { store.request("kit") } }
            if let kit = store.kit {
                Heading(text: "MCP servers and skills")
                Card {
                    ForEach(kit.servers) { server in
                        Line(title: server.name, detail: store.names(server.agents), icon: "puzzle", onTap: { nav.sheet = .server(server.name) }) { Icon("right", 15, .faint) }
                        Rule(inset: 65)
                    }
                    Line(title: "Add an MCP server", detail: "For all your agents at once", icon: "plus", onTap: { nav.sheet = .server(nil) }) { Icon("right", 15, .faint) }
                    if !kit.skills.isEmpty {
                        Rule(inset: 65)
                        Line(title: kit.skills.count == 1 ? "1 skill" : "\(kit.skills.count) skills", detail: "What your agents know how to do", icon: "spark", onTap: { nav.sheet = .skills }) { Icon("right", 15, .faint) }
                    }
                }
                ForEach(kit.problems, id: \.agent) { Text("\(store.names([$0.agent])): \($0.why)").type(13, .faint).padding(.horizontal, 6).padding(.top, 6) }
            }
        }
    }
}

/// Which agents have a server. A new one has a name, and an address or a command.
struct ServerSheet: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    let known: String?
    @State private var name = ""
    @State private var at = ""
    @State private var chosen: Set<String> = []
    @State private var sure = false

    var body: some View {
        let server = store.kit?.servers.first { $0.name == known }, can = store.kit?.can ?? []
        let removes = server != nil && chosen.isEmpty
        ScrollView {
            VStack(alignment: .leading, spacing: 10) {
                Text(known ?? "New MCP server").type(20, .ink, .semibold)
                if let server { Text(server.says).type(15, .muted).lineLimit(2) } else {
                    Field(value: $name, hint: "Name")
                    Field(value: $at, hint: "https://… or a command")
                }
                VStack(spacing: 0) {
                    ForEach(store.agents.filter { can.contains($0.id) }) { agent in
                        Option(agent.name, icon: "agent-\(agent.id)", chosen: chosen.contains(agent.id)) { chosen.formSymmetricDifference([agent.id]); sure = false }
                    }
                }.padding(.horizontal, -14)
                let isReady = server.map { chosen != Set($0.agents) } ?? (!name.isEmpty && !at.isEmpty && !chosen.isEmpty)
                Pill(server == nil ? "Add" : !removes ? "Save" : sure ? "Tap again to remove it" : "Remove it from all", primary: true, wide: true, enabled: isReady) {
                    if removes && !sure { sure = true; return }
                    var set: [String: Any?] = ["name": known ?? name.trimmingCharacters(in: .whitespaces), "agents": Array(chosen)]
                    if server == nil { set["at"] = at.trimmingCharacters(in: .whitespaces) }
                    store.request("kit_set", set)
                    dismiss()
                }
                Text("It counts for chats that start from now on").type(13, .faint)
            }.padding(.horizontal, 14).padding(.top, 24)
        }.presentationDragIndicator(.visible).modifier(SheetBack()).onAppear { chosen = Set(server?.agents ?? can) }
    }
}

struct SkillsSheet: View {
    @Environment(Store.self) private var store
    /// The one whose agents are chosen.
    @State private var open: String?

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 18) {
                Text("Skills").type(20, .ink, .semibold)
                ForEach(store.kit?.skills ?? []) { skill in
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 8) {
                            Text(skill.name).type(16).lineLimit(1)
                            Spacer(minLength: 0)
                            Text(skill.shared ? "Shared" : store.names(skill.agents)).type(13, .faint).lineLimit(1)
                        }
                        Text(skill.about).type(13.5, .muted).lineLimit(open == skill.name ? 8 : 2)
                        if open == skill.name { agents(of: skill) }
                    }.contentShape(Rectangle()).tap { withAnimation(.glide) { open = open == skill.name ? nil : skill.name } }
                }
            }.padding(.horizontal, 14).padding(.top, 24)
        }.presentationDragIndicator(.visible).modifier(SheetBack())
    }

    private func agents(of skill: Kit.Skill) -> some View {
        VStack(spacing: 0) {
            ForEach(store.agents.filter { store.kit?.canSkills.contains($0.id) ?? false }) { agent in
                let has = skill.agents.contains(agent.id)
                Option(agent.name, icon: "agent-\(agent.id)", chosen: has) {
                    // It has to lie with one of them. A toast would be under this sheet.
                    if has && skill.agents.count == 1 { return store.feel(.no) }
                    store.request("skill_set", ["name": skill.name, "agents": has ? skill.agents.filter { $0 != agent.id } : skill.agents + [agent.id]])
                }.opacity(has && skill.agents.count == 1 ? 0.6 : 1)
            }
        }.padding(.horizontal, -14)
    }
}
