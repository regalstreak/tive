import SwiftUI

struct PartButton: View {
    @Environment(Held.self) private var held
    let part: Part
    @State private var asks = false

    var body: some View {
        let question = part.some("confirm"), enabled = !part["disabled"].flag, primary = part["primary"].flag && !asks
        let label = asks ? question ?? "" : part.text("label"), quiet = part.text("tone") == "muted" && !asks
        let color: Color = asks ? .removed : primary ? .white : tone(part.text("tone")) ?? .ink
        let icon = part.some("icon").map { icons[$0] == nil ? "puzzle" : $0 }
        Group {
            if label.isEmpty {
                RoundButton(icon ?? "puzzle", part.id ?? "Button", glyph: 19, color: color) { tap(question) }
            } else {
                let words = HStack(spacing: 8) {
                    if let icon, !asks { Icon(icon, 17, color) }
                    Text(label).type(15, color, .medium).lineLimit(1)
                }.padding(.horizontal, quiet ? 6 : 16).frame(height: 42)
                Group { if quiet { words } else if primary { words.lit(Color.accent, 14) } else { words.lit(.quiet, 14) } }.tap { tap(question) }
            }
        }
        .fixedSize().disabled(!enabled).opacity(enabled ? 1 : 0.45)
        .task(id: asks) {
            guard asks else { return }
            try? await Task.sleep(for: .seconds(5))
            if !Task.isCancelled { asks = false }
        }
    }

    private func tap(_ question: String?) {
        if question != nil && !asks { return asks = true }
        asks = false
        held.act(part["do"])
    }
}

/// Keeps a choice until the form is sent, or tells it at once.
private struct Chosen {
    let held: Held, part: Part, at: String, inForm: Bool

    var value: J { inForm ? held.values[at].map { J($0) } ?? part["value"] : part["value"] }
    func choose(_ value: Any) { if inForm { held.values[at] = value } else { held.act(part["do"], value) } }
}

struct PartSwitch: View {
    @Environment(Held.self) private var held
    @Environment(\.inForm) private var inForm
    let part: Part, at: String

    var body: some View {
        let chosen = Chosen(held: held, part: part, at: at, inForm: inForm)
        Toggle(isOn: Binding { chosen.value.flag } set: { chosen.choose($0) }) {
            VStack(alignment: .leading, spacing: 1) {
                Text(part.text("label")).type(15.5)
                if let detail = part.some("detail") { Text(detail).type(13.5, .muted) }
            }
        }.tint(.accent).disabled(part["disabled"].flag).frame(minHeight: 40).onDisappear { held.values[at] = nil }
    }
}

struct Choice: View {
    @Environment(Held.self) private var held
    @Environment(\.inForm) private var inForm
    let part: Part, at: String

    var body: some View {
        let chosen = Chosen(held: held, part: part, at: at, inForm: inForm), now = said(chosen.value)
        let options = part["options"].list.map { $0.any is [String: Any] ? (id: $0["id"], title: $0["title"].str) : (id: $0, title: said($0)) }
        HStack(spacing: 12) {
            if let label = part.some("label") { Text(label).type(15.5).frame(maxWidth: .infinity, alignment: .leading) }
            if options.count <= 4 && options.reduce(0, { $0 + $1.title.count + 3 }) < 34 {
                Choices(names: options.map(\.title), chosen: options.firstIndex { said($0.id) == now } ?? -1) { chosen.choose(options[$0].id.any ?? NSNull()) }
            } else {
                HStack(spacing: 8) {
                    Text(options.first { said($0.id) == now }?.title ?? "Choose").type(14.5).lineLimit(1)
                    Icon("down", 13)
                }.padding(.leading, 14).padding(.trailing, 11).frame(height: 40).lit(.quiet, 13).tap {
                    let items = options.map { Part(["title": $0.title, "value": $0.id.any ?? NSNull(), "chosen": said($0.id) == now]) }
                    held.menu(part.some("label") ?? "Choose", items) { chosen.choose($0["value"].any ?? NSNull()) }
                }
            }
        }.onDisappear { if inForm { held.values[at] = nil } }
    }
}

struct Input: View {
    @Environment(Held.self) private var held
    @Environment(\.inForm) private var inForm
    let part: Part, at: String
    @State private var typed: String
    /// What the plugin knows of it, by having said it or having been told.
    @State private var known: String
    @FocusState private var typing: Bool

    init(part: Part, at: String) {
        (self.part, self.at) = (part, at)
        _typed = State(initialValue: said(part["value"]))
        _known = State(initialValue: said(part["value"]))
    }

    private var searches: Bool { part.type == "search" }
    private var live: J { searches ? part["do"] : part["change"] }

    var body: some View {
        let given = said(part["value"]), lines = part["lines"].int, hint = part.text("hint")
        Group {
            if searches { Search(query: $typed, hint: hint.isEmpty ? "Search" : hint, focus: $typing) } else {
                VStack(alignment: .leading, spacing: 6) {
                    if let label = part.some("label") { Text(label).type(13.5, .muted) }
                    Group {
                        if part["secret"].flag { SecureField("", text: $typed, prompt: Text(hint).foregroundStyle(Color.faint)) }
                        else { TextField("", text: $typed, prompt: Text(hint).foregroundStyle(Color.faint), axis: lines > 1 ? .vertical : .horizontal) }
                    }
                    .type(16).tint(.accent).lineLimit(lines > 1 ? lines...12 : 1...1).accessibilityLabel(part.some("label") ?? hint).focused($typing).submitLabel(.done).onSubmit { leave(sent: true) }
                    .padding(.horizontal, 14).padding(.vertical, 11).lit(typing ? .typing : .well, 12)
                }
            }
        }
        .onAppear { if part["focus"].flag { typing = true } }
        .onDisappear { if inForm { held.values[at] = nil } }
        .onChange(of: given) {
            // What comes back while one types is older than what is there.
            if !typing || !live.isThere { (typed, known) = (given, given) }
        }
        .onChange(of: typing) { if !typing { leave(sent: false) } }
        .onChange(of: typed) { if inForm { held.values[at] = typed } }
        .task(id: typed) {
            if inForm || !live.isThere || typed == known { return }
            try? await Task.sleep(for: .milliseconds(180))
            if Task.isCancelled { return }
            known = typed
            held.act(live, typed)
        }
    }

    private func leave(sent: Bool) {
        if inForm || searches || !part["do"].isThere || (!sent && typed == known) { return }
        known = typed
        held.act(part["do"], typed)
        // One that adds something is empty again after that, as it was given.
        if sent && said(part["value"]).isEmpty { (typed, known) = ("", "") }
    }
}

struct PartForm: View {
    @Environment(Held.self) private var held
    let part: Part, at: String

    var body: some View {
        VStack(alignment: .leading, spacing: 13) {
            Stack(part: part, at: at, without: "button").environment(\.inForm, true)
            HStack(spacing: 9) {
                Spacer(minLength: 0)
                // Its own buttons stand beside the one that sends.
                let buttons = part.children.filter { $0.type == "button" }
                ForEach(buttons.indices, id: \.self) { PartButton(part: buttons[$0]) }
                Pill(part.some("submit") ?? "Save", primary: true, height: 42) {
                    putKeyboardAway()
                    var values: [String: Any] = [:]
                    for input in inputs(part) { if let id = input.id { values[id] = held.values["#" + id] ?? input["value"].any ?? NSNull() } }
                    held.act(part["do"], values)
                }
            }
        }.padding(15).lit(.card, 18)
    }

    /// What in a form has a value.
    private func inputs(_ part: Part) -> [Part] {
        part.children.flatMap { ["input", "toggle", "choice"].contains($0.type) ? [$0] : inputs($0) }
    }
}
