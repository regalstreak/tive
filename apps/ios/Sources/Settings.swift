import SwiftUI

struct Heading: View {
    let text: String

    var body: some View {
        Text(text).type(14, .muted, .medium).padding(EdgeInsets(top: 24, leading: 6, bottom: 9, trailing: 0)).accessibilityAddTraits(.isHeader)
    }
}

struct Line<End: View>: View {
    let title: String
    var detail = "", icon: String?, dim = false, onTap: (() -> Void)?
    @ViewBuilder let end: End

    var body: some View {
        let row = HStack(spacing: 13) {
            if let icon { Icon(icon, 19, dim ? .muted : .ink).frame(width: 36, height: 36).lit(.button, 11) }
            VStack(alignment: .leading, spacing: 1) {
                Text(title).type(16, dim ? .soft : .ink)
                if !detail.isEmpty { Text(detail).type(13.5, .muted) }
            }.frame(maxWidth: .infinity, alignment: .leading)
            end
        }.padding(.horizontal, 16).padding(.vertical, 10).frame(minHeight: 60)
        if let onTap { row.press(0, onTap: onTap) } else { row }
    }
}

private struct Switch: View {
    let title: String, detail: String
    @Binding var on: Bool

    var body: some View {
        Toggle(isOn: $on) {
            VStack(alignment: .leading, spacing: 1) {
                Text(title).type(16)
                Text(detail).type(13.5, .muted)
            }
        }.tint(.accent).padding(.horizontal, 16).padding(.vertical, 10).frame(minHeight: 60)
    }
}

struct SettingsPage: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @State private var leaving: String?

    var body: some View {
        @Bindable var prefs = store.prefs
        VStack(spacing: 0) {
            PageHead(title: "Settings", onBack: nav.leave) {}
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    Heading(text: "Computers")
                    computers
                    Heading(text: "New chats start with")
                    Card {
                        ForEach(store.agents) { agent in
                            let ready = agent.problem == nil
                            if agent.id != store.agents.first?.id { Rule(inset: 65) }
                            let update = store.updates.first { $0.agent == agent.id }?.says
                            Line(title: agent.name, detail: update ?? (ready ? "\(agent.models.count) models" : "Not ready on your computer"), icon: "agent-" + agent.id, dim: !ready, onTap: ready ? { prefs.agent = agent.id } : nil) {
                                if agent.added {
                                    RoundButton("trash", "Remove \(agent.name)", glyph: 17, color: .faint) {
                                        store.questions.append(Question(title: "Remove \(agent.name)?", detail: "Its chats stay.", yes: "Remove", kind: .link) { store.request("agent_remove", ["agent": agent.id]) })
                                    }
                                }
                                if prefs.agent == agent.id { Icon("check", 20, .accent) }
                                else if !ready { Pill("Check again", height: 34) { store.request("models", ["refresh": true]); store.toast = "Asking your agents again…" } }
                            }
                        }
                        if !store.agents.isEmpty {
                            Rule(inset: 16)
                            Line(title: "Add an agent", detail: "Any that speaks ACP, from the list or by its command", onTap: { nav.sheet = .newAgent }) {}
                            Rule(inset: 16)
                            let busy = store.updates.contains { $0.state == "running" }
                            Line(title: busy ? "Updating…" : "Update all agents", detail: "Each on your computer, by its own command", onTap: busy ? nil : { store.request("agents_update") }) {}
                        }
                        if store.agents.isEmpty { Line(title: "Not connected", detail: "Your agents show up here once it is") {} }
                    }
                    KitSettings()
                    Heading(text: "Notices, on all your devices")
                    Card {
                        let hours = store.quiet ?? [22 * 60, 7 * 60]
                        let clock = { (at: Int) in String(format: "%d:%02d", at / 60, at % 60) }
                        Where(title: "When an agent needs me", on: store.needsOn) { store.request("settings_set", ["needsOn": $0]) }
                        Rule(inset: 16)
                        Where(title: "When an agent is done", on: store.doneOn) { store.request("settings_set", ["doneOn": $0]) }
                        Rule(inset: 16)
                        Switch(title: "Only the device I am at", detail: "Phones hear of it three minutes later, if you have not looked by then", on: Binding { store.oneDevice } set: { store.request("settings_set", ["oneDevice": $0]) })
                        Rule(inset: 16)
                        Switch(title: "Quiet hours", detail: "Nothing is told from \(clock(hours[0])) to \(clock(hours[1]))", on: Binding { store.quiet != nil } set: { store.request("settings_set", ["quiet": $0 ? hours as Any : NSNull()]) })
                    }
                    Heading(text: "Dictation")
                    Card {
                        let speech = store.speech, model = speech?.models.first { $0.id == (prefs.ownModel ?? speech?.model) }
                        Line(title: model?.name ?? "Not chosen yet", detail: model.map { "\($0.place), for \(prefs.ownModel == nil ? "all your devices" : "this phone")" } ?? "What turns your words into text", icon: "mic", onTap: { nav.sheet = .dictation }) { Icon("right", 15, .faint) }
                    }.onChange(of: store.connected, initial: true) { if store.connected { store.request("speech") } }
                    if !store.plugins.isEmpty {
                        Heading(text: "Blocks of your own")
                        PluginSettings()
                    }
                    Heading(text: "This phone")
                    Card {
                        Switch(title: "Tell me when an agent is done", detail: "For a short while after you leave Tive, as iOS then puts it to sleep", on: Binding { prefs.stay } set: { on in
                            prefs.stay = on
                            if on { Notices.ask { if !$0 { prefs.stay = false; store.toast = "Allow notifications for Tive in your phone's settings" } } }
                        })
                        Rule(inset: 16)
                        Switch(title: "Lock Tive", detail: "Asks for your face, finger or code. Whoever opens Tive can use your computer. Notifications then leave out what was said.", on: Binding { prefs.lock } set: { on in
                            if !canLock() { store.toast = "Set a code on your phone first"; return }
                            // Off only for who could open it.
                            askWhoItIs {
                                prefs.lock = on
                                // What is there already says too much.
                                if on { Notices.clearAll() }
                            }
                        })
                        Rule(inset: 16)
                        Line(title: "While an agent works", detail: store.steers ? "What you send steers it, after the step it is on. Hold Send for other ways." : "What you send waits until it is done. Hold Send for other ways.") {
                            Choices(names: ["Steer", "Wait"], chosen: store.steers ? 0 : 1) { ix in
                                store.steers = ix == 0
                                store.request("settings_set", ["steers": ix == 0])
                            }
                        }
                        Rule(inset: 16)
                        Switch(title: "Vibration", detail: "When an agent is done or asks, and for what you send, answer and swipe", on: Binding { prefs.vibrates } set: { prefs.vibrates = $0; store.feel(.yes) })
                        Rule(inset: 16)
                        let looks = ["system", "light", "dark"]
                        Line(title: "Appearance") { Choices(names: ["Auto", "Light", "Dark"], chosen: looks.firstIndex(of: prefs.appearance) ?? 0) { prefs.appearance = looks[$0] } }
                    }
                    KeyboardSettings()
                    Card { Line(title: "Something is wrong?", detail: "Copy a report: no keys, and nothing from your chats", onTap: { store.request("report") }) {} }.padding(.top, 18)
                    let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
                    Text("Tive \(version). Connects straight to your computer when it can, and is always encrypted.").type(13, .faint).padding(.horizontal, 6).padding(.vertical, 18)
                }.padding(.horizontal, 16).padding(.bottom, 24).column()
            }
        }
    }

    private var computers: some View {
        Card {
            ForEach(store.computers) { computer in
                let isCurrent = computer.id == store.current, asks = leaving == computer.id
                let detail = asks ? "Tap again to forget it" : !isCurrent ? "Tap to switch" : store.refused ?? (store.connected ? "Connected" : "Connecting…")
                Line(title: computer.name, detail: detail, icon: "laptop", dim: !isCurrent, onTap: isCurrent ? nil : { store.select(computer.id) }) {
                    if isCurrent { Dot(store.connected ? .added : .working, 8) }
                    RoundButton("trash", "Forget \(computer.name)", glyph: 17, color: asks ? .removed : .faint) {
                        if asks { store.forget(computer.id) } else { leaving = computer.id }
                    }
                }
                Rule(inset: 65)
            }
            Line(title: "Connect another computer", icon: "plus", onTap: { withAnimation(nav.still ? nil : .glide) { nav.place = .pair } }) {}
        }
    }
}

/// How one writes on this phone, and what terminals look like.
private struct KeyboardSettings: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav

    var body: some View {
        @Bindable var prefs = store.prefs
        Heading(text: "Keyboard")
        Card {
            Switch(title: "Correct what I write", detail: "Suggestions and corrections in the message box", on: $prefs.corrects)
            Rule(inset: 16)
            Switch(title: "Opens by itself", detail: "With a new chat, and with a terminal", on: $prefs.keyboardOpens)
            Rule(inset: 16)
            Switch(title: "Stays after sending", detail: "To say the next thing at once", on: $prefs.keyboardStays)
            Rule(inset: 16)
            Line(title: "Keys above it, in terminals", detail: "Which there are, their order, and your own", onTap: { nav.sheet = .keys }) { Icon("right", 15, .faint) }
        }
        Heading(text: "Terminal")
        Card {
            Line(title: "Text and cursor", detail: "Font, size, lines and the cursor, on this phone", onTap: { nav.sheet = .terminalText }) { Icon("right", 15, .faint) }
            Rule(inset: 16)
            Line(title: "Colours in the dark", detail: store.lookDark?.name ?? "The usual colours", onTap: { nav.sheet = .looks(true) }) { Icon("right", 15, .faint) }
            Rule(inset: 16)
            Line(title: "Colours in the light", detail: store.lookLight?.name ?? "The usual colours", onTap: { nav.sheet = .looks(false) }) { Icon("right", 15, .faint) }
            Rule(inset: 16)
            Switch(title: "Programs may copy", detail: "Lets what runs in a terminal change your clipboard. Otherwise Tive shows it and you decide.", on: $prefs.programsCopy)
        }
    }
}

/// Which devices tell of something.
private struct Where: View {
    let title: String, on: String, choose: (String) -> Void
    private let places = [("all", "All"), ("computers", "Computers"), ("phones", "Phones"), ("none", "None")]

    var body: some View {
        VStack(alignment: .leading, spacing: 9) {
            Text(title).type(16)
            Choices(names: places.map(\.1), chosen: places.firstIndex { $0.0 == on } ?? 0) { choose(places[$0].0) }
        }.padding(.horizontal, 16).padding(.vertical, 12).frame(maxWidth: .infinity, alignment: .leading)
    }
}
