import SwiftUI

private extension Store {
    /// What is left for an account; the usual one has no id.
    func left(_ agent: String, _ account: String?) -> String { plans.first { $0.agent == (account.map { "\(agent)@\($0)" } ?? agent) }?.left ?? "" }
}

/// Which account this chat has, if there is a choice.
struct AccountLine: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav

    var body: some View {
        let agent = store.meta.agent
        Group {
            if store.withAccounts.contains(agent) {
                let now = store.accounts.first { $0.id == store.meta.account }, left = store.left(agent, now?.id)
                Option(now?.name ?? "Usual account", left.isEmpty ? "Choose another, or add one" : left, icon: "user") { nav.sheet = .accounts }
            }
        }.onChange(of: store.connected, initial: true) { if store.connected { store.request("accounts") } }
    }
}

/// The accounts of the agent of this chat. A new one is signed in to in a terminal, by the agent's own command.
struct AccountsSheet: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @State private var name: String?
    @State private var removing = false

    var body: some View {
        let id = store.meta.agent, more = store.accounts.filter { $0.agent == id }
        VStack(alignment: .leading, spacing: 0) {
            SheetTitle(removing ? "Remove an account" : "Accounts of \(store.agent?.name ?? "this agent")")
            if !store.withAccounts.contains(id) { Text("This agent has one account alone").type(15, .muted).padding(14) } else if let typed = name {
                VStack(alignment: .leading, spacing: 12) {
                    Field(value: Binding { typed } set: { name = $0 }, hint: "A short name, such as Work")
                    let fine = typed.trimmingCharacters(in: .whitespaces)
                    Pill("Add it and sign in", primary: true, wide: true, enabled: !fine.isEmpty) { signIn("account_add", ["agent": id, "name": fine]) }
                    Text("The agent asks you to sign in, in a terminal").type(13, .faint)
                }.padding(8)
            } else if removing {
                ForEach(more) { one in
                    Option(one.name, "Its sign-in goes; the chats stay", icon: "trash") { store.request("account_remove", ["account": one.id]); nav.sheet = nil }
                }
            } else {
                Option("Usual account", store.left(id, nil), icon: "user", chosen: store.meta.account == nil) { use(nil) }
                ForEach(more) { one in Option(one.name, store.left(id, one.id), icon: "user", chosen: store.meta.account == one.id) { use(one.id) } }
                Option("Add an account", icon: "plus") { name = "" }
                if let now = more.first(where: { $0.id == store.meta.account }) {
                    Option("Sign in to \(now.name) again", "In a terminal", icon: "terminal") { signIn("account_login", ["account": now.id]) }
                }
                if !more.isEmpty { Option("Remove an account…", icon: "trash") { removing = true } }
            }
        }.padding(.horizontal, 8).onChange(of: store.connected, initial: true) { if store.connected { store.request("accounts") } }
    }

    private func use(_ id: String?) {
        if id != store.meta.account {
            store.command("account_use", ["account": id])
            store.toast = "This chat goes on with it, and so do new ones of this project"
        }
        nav.sheet = nil
    }

    private func signIn(_ kind: String, _ fields: [String: Any?]) {
        store.command(kind, fields)
        nav.sheet = nil
        nav.show(.terminal)
    }
}
