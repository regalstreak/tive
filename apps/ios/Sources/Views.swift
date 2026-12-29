import SwiftUI

/// Views of plugins, and what there is to open.
struct ViewsPage: View {
    @Environment(Store.self) private var store

    var body: some View {
        @Bindable var store = store
        let views = store.ownViews, chosen = store.view
        VStack(spacing: 0) {
            if !views.isEmpty {
                TabStrip(all: views, chosen: chosen?.id, name: \.title, closing: "Close this view", onChoose: { store.chooseView($0.id) }, onClose: { view in
                    let at = views.firstIndex(of: view) ?? 0
                    store.chooseView((at + 1 < views.count ? views[at + 1] : at > 0 ? views[at - 1] : nil)?.id)
                    store.closeView(view.id, view.title)
                }, onNew: { store.chooseView(nil) }).frame(maxWidth: .infinity, alignment: .leading).padding(.bottom, 4)
            }
            Group { if let chosen { One(view: chosen).id(chosen.id) } else { Launcher() } }.transition(.opacity).frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .animation(.glide, value: chosen?.id)
        .onChange(of: store.connected, initial: true) { if store.connected { store.request("plugin_gallery", ["look": true]) } }
        .sheet(item: $store.sharing) { Sharing(file: $0).presentationDetents([.medium, .large]) }
    }
}

private struct One: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    let view: PluginView

    var body: some View {
        VStack(spacing: 0) {
            if let rests = store.plugins.first(where: { $0.id == view.plugin && ($0.state == "new" || $0.state == "off") }) { resting(rests) } else { works }
        }
        // The computer only sends what someone sees.
        .onChange(of: store.current, initial: true) { store.watch(view.id) }
        .onDisappear { store.watch(nil, instead: view.id) }
    }

    /// Nothing of it runs: the user has not allowed it, or switched it off.
    private func resting(_ plugin: Plugin) -> some View {
        ScrollView {
            if plugin.state == "new" {
                PluginRow(icon: plugin.icon, title: plugin.name, detail: plugin.question, whole: true) { Pill("Allow", primary: true, height: 38) { store.request("plugin_set", plugin.allowed) } }
            } else {
                PluginRow(icon: plugin.icon, title: plugin.name, detail: "It is switched off") { Pill("Switch on", height: 38) { store.request("plugin_set", ["plugin": plugin.id, "on": true]) } }
            }
        }.padding(8)
    }

    private var works: some View {
        VStack(spacing: 0) {
            if let problem = view.problem { broken(problem) }
            // What it offers as a whole.
            if let menu = store.trees[view.id]?.parts("menu"), !menu.isEmpty {
                RoundButton("more", "What it offers", size: 34, glyph: 17) { store.held(view.id, nav).menu(view.title, menu) }.frame(maxWidth: .infinity, alignment: .trailing).padding(.trailing, 6)
            }
            if let tree = store.trees[view.id] {
                // Something in it that is wider than the screen must not move the page.
                Color.clear.overlay(alignment: .topLeading) { ViewTree(tree: tree).environment(store.held(view.id, nav)) }.clipped()
            } else if view.problem == nil {
                Group { if store.connected { Working() } else { Offline() } }.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else { Spacer() }
        }
    }

    private func broken(_ why: String) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(why).type(13.5, .removed).lineLimit(7).textSelection(.enabled)
            HStack(spacing: 8) {
                Pill("Start again", height: 38) { store.request("plugin_restart", ["plugin": view.plugin]) }
                if store.plugins.contains(where: { $0.id == view.plugin && $0.folder != nil }) {
                    Pill("Have it fixed", height: 38) { store.compose("Fix the Tive block “\(view.plugin)”: \(why)"); nav.leave() }
                }
            }
        }.padding(14).frame(maxWidth: .infinity, alignment: .leading).lit(.card, 16).padding(.horizontal, 14).padding(.vertical, 6)
    }
}

private struct Offline: View {
    @Environment(Store.self) private var store

    var body: some View {
        VStack(spacing: 8) {
            Text("Cannot reach your computer").type(17, .ink, .medium)
            Text("Is it awake and online?").type(15, .muted)
            Pill("Try again", height: 36) { store.wake() }
        }.padding(40)
    }
}

struct PluginRow<End: View>: View {
    let icon: String, title: String, detail: String
    /// What is said has to be read, so none of it is cut off.
    var whole = false
    @ViewBuilder let end: End

    var body: some View {
        HStack(spacing: 14) {
            Icon(icons[icon] == nil ? "puzzle" : icon, 20, .ink).frame(width: 42, height: 42).lit(.button, 13)
            VStack(alignment: .leading, spacing: 1) {
                Text(title).type(16, .ink, .medium).lineLimit(1)
                if !detail.isEmpty { Text(detail).type(13.5, .muted).lineLimit(whole ? nil : 6).fixedSize(horizontal: false, vertical: true) }
            }.frame(maxWidth: .infinity, alignment: .leading)
            end
        }.padding(.horizontal, 10).padding(.vertical, 9)
    }
}

/// What there is to open, to allow and to get.
private struct Launcher: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav

    private func title(_ text: String) -> some View {
        Text(text).type(13.5, .muted, .medium).padding(EdgeInsets(top: 18, leading: 10, bottom: 5, trailing: 10)).accessibilityAddTraits(.isHeader)
    }

    var body: some View {
        let here = store.plugins.filter { $0.project == nil || $0.project == store.meta.cwd }
        let ready = here.filter { $0.state == "on" }.flatMap { plugin in plugin.views.filter { !$0.hidden }.map { (plugin, $0) } }
        let asking = here.filter { $0.state == "new" || $0.state == "broken" }
        let more = store.gallery.filter { ours in !store.plugins.contains { $0.id == ours.id } }
        if !store.connected && store.plugins.isEmpty { Offline() } else {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 0) {
                    if !asking.isEmpty { title("New") }
                    ForEach(asking) { plugin in
                        if plugin.state == "new" {
                            PluginRow(icon: plugin.icon, title: plugin.name, detail: plugin.question, whole: true) {
                                Pill("Allow", primary: true, height: 38) { store.request("plugin_set", plugin.allowed) }
                            }
                        } else {
                            PluginRow(icon: plugin.icon, title: plugin.name, detail: plugin.problem ?? "") {
                                Pill("Fix", height: 38) { store.compose("Fix the Tive block “\(plugin.id)”: \(plugin.problem ?? "")"); nav.leave() }
                            }
                        }
                    }
                    let newer = here.filter(\.newer)
                    if !newer.isEmpty { title("There is something newer") }
                    ForEach(newer) { plugin in
                        PluginRow(icon: plugin.icon, title: plugin.name, detail: plugin.from.map { "From \($0)" } ?? "") {
                            Pill("Update", height: 38) { store.request("plugin_update", ["plugin": plugin.id]) }
                        }
                    }
                    title("Open")
                    ForEach(ready.indices, id: \.self) { ix in
                        let (plugin, view) = ready[ix]
                        PluginRow(icon: view.icon.isEmpty ? plugin.icon : view.icon, title: view.title.isEmpty ? plugin.name : view.title, detail: plugin.description) {}
                            .press { store.command("view_open", ["plugin": plugin.id, "name": view.name]) }
                    }
                    PluginRow(icon: "sparkle", title: "Make your own", detail: "Say what you want to see, and an agent builds it") {}
                        .press { store.compose("Make a Tive block (see `tive block guide`) that shows "); nav.leave() }
                    if !more.isEmpty { title("More to get") }
                    ForEach(more) { plugin in
                        PluginRow(icon: plugin.icon, title: plugin.name, detail: plugin.description + (plugin.from.map { " · From \($0)" } ?? "")) { Pill("Get", height: 38) { store.request("plugin_get", ["plugin": plugin.id]) } }
                    }
                }.padding(.horizontal, 8).padding(.bottom, 40)
            }
        }
    }
}

/// In the settings.
struct PluginSettings: View {
    @Environment(Store.self) private var store

    var body: some View {
        Card {
            ForEach(store.plugins) { plugin in
                if plugin.id != store.plugins.first?.id { Rule(inset: 16) }
                PluginRow(icon: plugin.icon, title: plugin.name, detail: plugin.state == "broken" ? plugin.problem ?? "" : plugin.state == "new" ? plugin.question : plugin.description, whole: plugin.state == "new") {
                    if plugin.state == "new" { Pill("Allow", height: 36) { store.request("plugin_set", plugin.allowed) } } else {
                        Toggle(plugin.name, isOn: Binding { plugin.state == "on" } set: { store.request("plugin_set", ["plugin": plugin.id, "on": $0]) }).labelsHidden().tint(.accent)
                    }
                }.padding(.horizontal, 4)
            }
        }
    }
}

struct MenuSheet: View {
    @Environment(\.dismiss) private var dismiss
    let menu: ItemMenu
    /// The one that asked whether it is meant.
    @State private var asked: Int?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if !menu.title.isEmpty { SheetTitle(menu.title) }
            ForEach(menu.items.indices, id: \.self) { ix in
                let item = menu.items[ix], asks = asked == ix
                Option(item.text(asks ? "confirm" : "title"), item.text("detail"), icon: item.some("icon"), chosen: item["chosen"].flag, tint: item["danger"].flag || asks ? .removed : nil) {
                    if item.some("confirm") != nil && !asks { return asked = ix }
                    dismiss()
                    menu.pick(item)
                }
            }
        }.padding(.horizontal, 8)
    }
}
