import SwiftUI
import UniformTypeIdentifiers

/// Ctrl, Alt and Shift for the next key: 0 not held, 1 for one key, 2 until tapped again.
@Observable final class HeldKeys {
    var control = 0
    var alt = 0
    var shift = 0

    subscript(_ id: String) -> Int {
        get { id == "control" ? control : id == "alt" ? alt : shift }
        set { if id == "control" { control = newValue } else if id == "alt" { alt = newValue } else { shift = newValue } }
    }

    func used() {
        if control == 1 { control = 0 }
        if alt == 1 { alt = 0 }
        if shift == 1 { shift = 0 }
    }
}

private struct Cap: View {
    let text: String
    var state = 0

    init(_ text: String, _ state: Int = 0) { (self.text, self.state) = (text, state) }

    var body: some View {
        Text(text).type(14, state > 0 ? .white : .soft, .medium).lineLimit(1).fixedSize().padding(.horizontal, 11).frame(minWidth: 44).frame(height: 40)
            .background { if state > 0 { Color.clear.lit(Color.accent, 12) } else { Pane(lit: .quiet, corner: 12) } }
            // Held for more than one key.
            .overlay(alignment: .bottom) { if state == 2 { Capsule().fill(.white).frame(width: 14, height: 2).padding(.bottom, 5) } }
    }
}

/// Held, it goes on until it is let go, as on a keyboard.
private struct Repeats: ViewModifier {
    let wait: Double, every: Double, act: () -> Void
    @State private var timer: Timer?
    @GestureState private var isDown = false

    func body(content: Content) -> some View {
        content.simultaneousGesture(DragGesture(minimumDistance: 0).updating($isDown) { _, down, _ in down = true }.onChanged { if hypot($0.translation.width, $0.translation.height) > 12 { stop() } })
            .onChange(of: isDown) { _, down in
                stop()
                if down {
                    timer = .scheduledTimer(withTimeInterval: wait, repeats: false) { _ in
                        act()
                        timer = .scheduledTimer(withTimeInterval: every, repeats: true) { _ in act() }
                    }
                }
            }
            .onDisappear(perform: stop)
    }

    private func stop() { timer?.invalidate(); timer = nil }
}

/// The arrows as a stick: pulled to a side it goes that way, the further the faster.
private struct Stick: View {
    @Environment(Store.self) private var store
    let every: Double, onKey: (String) -> Void
    @State private var pull = CGSize.zero
    @State private var held = false

    private var far: Double { hypot(pull.width, pull.height) }
    private var way: String? {
        if !held || far < 9 { return nil }
        return abs(pull.width) > abs(pull.height) ? (pull.width > 0 ? "right" : "left") : pull.height > 0 ? "down" : "up"
    }

    var body: some View {
        Icon("move", 18, held ? .ink : .soft).offset(x: min(max(pull.width, -12), 12), y: min(max(pull.height, -7), 7))
            .frame(width: 56, height: 40).background { Pane(lit: held ? .row : .quiet, corner: 20) }.contentShape(Rectangle())
            // The row would scroll along otherwise.
            .highPriorityGesture(DragGesture(minimumDistance: 0).onChanged { held = true; pull = $0.translation }.onEnded { _ in held = false; pull = .zero })
            .accessibilityElement().accessibilityLabel("Stick for the arrows: pull it to a side")
            .task(id: way) {
                guard let way else { return }
                store.feel(.step)
                onKey(way)
                try? await Task.sleep(for: .seconds(0.26))
                while !Task.isCancelled {
                    onKey(way)
                    // Up and down are lines, which one wants to count.
                    let slow = way == "up" || way == "down" ? 3.2 : 2.4, share = min(max((far - 9) / 51, 0), 1)
                    try? await Task.sleep(for: .seconds(every * (slow - (slow - 0.8) * share)))
                }
            }
    }
}

/// The keys that a phone's keyboard does not have, as the user arranged them.
struct KeyRow: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    let held: HeldKeys
    let press: (_ name: String, _ text: String?, _ control: Bool, _ shift: Bool, _ alt: Bool) -> Void
    let onKeyboard: () -> Void

    var body: some View {
        let bar = store.bar
        HStack(spacing: 0) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    ForEach(bar.shown) { key in
                        let name = bar.signs && !key.sign.isEmpty ? key.sign : key.name
                        switch key.kind {
                        case "sticky": Cap(name, held[key.id]).tap(key.name, shrink: 0.92, onHold: { held[key.id] = 2 }) { held[key.id] = held[key.id] == 0 ? 1 : 0 }
                        case "stick": Stick(every: bar.every) { press($0, nil, false, false, false) }
                        case "paste":
                            PasteKey { text in paste(text) } onPicture: { picture in
                                guard let picture, let file = outgoing("picture", picture) else { store.toast = "That picture could not be read"; return }
                                store.terminal("picture", ["mimeType": file.mime, "data": file.data])
                            }.frame(width: 62, height: 40)
                        case "keyboard": Icon("keyboard", 18, .soft).frame(width: 44, height: 40).background { Pane(lit: .quiet, corner: 12) }.tap("Keyboard", shrink: 0.92, onTap: onKeyboard)
                        default:
                            if key.repeats { Cap(name).tap(key.name, shrink: 0.92) { hit(key) }.modifier(Repeats(wait: bar.wait, every: bar.every) { hit(key) }) } else { Cap(name).tap(key.name, shrink: 0.92) { hit(key) } }
                        }
                    }
                    Icon("sliders", 17, .faint).frame(width: 44, height: 40).tap("Arrange the keys", shrink: 0.92) { nav.sheet = .keys }
                }.padding(.horizontal, 8).padding(.vertical, 7)
            }
            // Beside the keys, which scroll, so that it is always there.
            RoundButton("chat", "Add to message", lit: .quiet) { store.draft.quote("From the terminal:", "", store.terminalText()); nav.leave() }.padding(.trailing, 6)
        }
    }

    private func hit(_ key: BarKey) {
        // Words of one's own are typed as they are; a line break in them is Enter.
        if key.key.isEmpty || (key.own && !key.text.isEmpty) {
            for (ix, part) in key.text.split(separator: "\n", omittingEmptySubsequences: false).enumerated() {
                if ix > 0 { press("enter", nil, false, false, false) }
                if !part.isEmpty { store.terminal("key", ["key": "", "text": String(part)]) }
            }
        } else { press(key.key, !key.text.isEmpty ? key.text : key.key.count == 1 ? key.key : nil, key.control, key.shift, key.alt) }
    }

    private func paste(_ text: String) {
        let lines = text.trimmingCharacters(in: .newlines).split(separator: "\n", omittingEmptySubsequences: false).count
        if lines < 2 { return store.terminal("paste", ["text": text]) }
        let detail = "A terminal may run each of them at once.\n\n" + text.prefix(300)
        store.questions.append(Question(title: "Paste \(lines) lines?", detail: detail, yes: "Paste", kind: .link) { store.terminal("paste", ["text": text]) })
    }
}

/// Which keys there are above the keyboard, in which order, and those of one's own.
struct KeysSheet: View {
    @Environment(Store.self) private var store
    @State private var making: BarKey?

    var body: some View {
        let bar = store.bar
        NavigationStack {
            List {
                Section {
                    ForEach(bar.shown) { key in
                        HStack(spacing: 12) {
                            Cap(bar.signs && !key.sign.isEmpty ? key.sign : key.name).frame(minWidth: 64, alignment: .leading)
                            Text(about(key)).type(14, .muted).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                            if key.own { RoundButton("edit", "Change \(key.name)", size: 36, glyph: 15, color: .faint) { making = key } }
                        }.listRowBackground(Color.clear).listRowSeparator(.hidden).listRowInsets(EdgeInsets(top: 2, leading: 12, bottom: 2, trailing: 12))
                    }
                    .onMove { from, to in
                        var next = bar.shown
                        next.move(fromOffsets: from, toOffset: to)
                        keep(next)
                    }
                    .onDelete { gone in
                        var next = bar.shown
                        next.remove(atOffsets: gone)
                        keep(next)
                    }
                    Option("Make your own", "Words to type, or keys pressed together", icon: "plus") { making = BarKey() }.listRowBackground(Color.clear).listRowInsets(EdgeInsets()).listRowSeparator(.hidden)
                }
                Section {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 58), spacing: 6)], spacing: 6) {
                        ForEach(bar.others) { key in Cap(key.name).tap("Add \(key.name)", shrink: 0.92) { keep(bar.shown + [key]) } }
                    }.listRowBackground(Color.clear).listRowInsets(EdgeInsets(top: 4, leading: 12, bottom: 4, trailing: 12))
                } header: { Text("More").type(13.5, .muted, .medium) }
                Section {
                    Toggle(isOn: Binding { bar.signs } set: { store.changeBar(["signs": $0]) }) { Text("Signs instead of names").type(16) }.tint(.accent)
                    HStack {
                        Text("Held keys go on").type(16)
                        Spacer()
                        Choices(names: ["Slow", "Usual", "Fast"], chosen: bar.speed) { store.changeBar(["speed": $0]) }
                    }
                    if !bar.isUsual { Option("As they were at first", icon: "undo") { store.changeBar(["usual": true]) }.listRowInsets(EdgeInsets()) }
                }.listRowBackground(Color.clear)
            }
            .listStyle(.plain).scrollContentBackground(.hidden).environment(\.editMode, .constant(.active))
            .safeAreaInset(edge: .top) { SheetTitle("Keys above the keyboard").padding(.top, 24).padding(.horizontal, 8) }
            .toolbar(.hidden)
            .navigationDestination(item: $making) { MakeKey(key: $0) { making = nil } }
        }.presentationDragIndicator(.visible).modifier(SheetBack())
    }

    private func keep(_ next: [BarKey]) { store.changeBar(["shown": next.map(\.id)]) }

    private func about(_ key: BarKey) -> String {
        switch key.kind {
        case "sticky": "For one key. Hold it to lock"
        case "stick": "Arrows, by pulling"
        case "paste": "What is on the clipboard"
        case "keyboard": "Shows and hides it"
        default: key.own && !key.text.isEmpty ? "Types " + key.text.replacing("\n", with: " ⏎") : key.repeats ? "Goes on while held" : ""
        }
    }
}

extension BarKey: Hashable { func hash(into hasher: inout Hasher) { hasher.combine(id) } }

private struct MakeKey: View {
    @Environment(Store.self) private var store
    @State var key: BarKey
    let done: () -> Void
    @State private var presses = false
    @State private var enter = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(key.own ? "Change it" : "Make your own").type(20, .ink, .semibold)
            Choices(names: ["Types words", "Presses keys"], chosen: presses ? 1 : 0) { presses = $0 == 1 }
            if presses {
                HStack(spacing: 6) {
                    Cap("ctrl", key.control ? 1 : 0).tap("ctrl") { key.control.toggle() }
                    Cap("alt", key.alt ? 1 : 0).tap("alt") { key.alt.toggle() }
                    Cap("shift", key.shift ? 1 : 0).tap("shift") { key.shift.toggle() }
                }
                Field(value: $key.key, hint: "A letter, or: enter, tab, up, f5…").textInputAutocapitalization(.never).autocorrectionDisabled()
            } else {
                Field(value: $key.text, hint: "Such as git status").textInputAutocapitalization(.never).autocorrectionDisabled()
                Toggle(isOn: $enter) { Text("Enter after it").type(16) }.tint(.accent)
            }
            Field(value: $key.name, hint: "What it says, if not the same")
            Pill("Save", primary: true, wide: true, enabled: presses ? !key.key.isEmpty : !key.text.isEmpty) {
                store.changeBar(["own": [
                    "id": key.id, "name": key.name, "key": presses ? key.key : "", "text": presses ? "" : key.text + (enter ? "\n" : ""),
                    "control": presses && key.control, "alt": presses && key.alt, "shift": presses && key.shift,
                ]])
                done()
            }
            if key.own { Pill("Remove", wide: true) { store.changeBar(["drop": key.id]); done() } } else { Pill("Cancel", wide: true, onTap: done) }
            Spacer()
        }.padding(.horizontal, 22).padding(.top, 24).toolbar(.hidden)
            .onAppear {
                presses = key.own && key.text.isEmpty
                enter = key.text.hasSuffix("\n")
                if enter { key.text.removeLast() }
            }
    }
}

/// The system's own button, as only that may look at the clipboard without asking each time.
private struct PasteKey: UIViewRepresentable {
    let onText: (String) -> Void
    /// Nothing if it could not be read.
    let onPicture: (Data?) -> Void

    func makeCoordinator() -> Target { Target() }

    func makeUIView(context: Context) -> UIPasteControl {
        let look = UIPasteControl.Configuration()
        look.displayMode = .labelOnly
        look.cornerStyle = .fixed
        look.cornerRadius = 11
        look.baseBackgroundColor = UIColor(Color.raised)
        look.baseForegroundColor = UIColor(Color.soft)
        let button = UIPasteControl(configuration: look)
        button.target = context.coordinator
        return button
    }

    func updateUIView(_ button: UIPasteControl, context: Context) {
        context.coordinator.onText = onText
        context.coordinator.onPicture = onPicture
    }

    final class Target: UIResponder {
        var onText: (String) -> Void = { _ in }
        var onPicture: (Data?) -> Void = { _ in }

        override var pasteConfiguration: UIPasteConfiguration? {
            get { UIPasteConfiguration(acceptableTypeIdentifiers: [UTType.image.identifier, UTType.text.identifier]) }
            set {}
        }

        override func canPaste(_ providers: [NSItemProvider]) -> Bool { true }

        override func paste(itemProviders: [NSItemProvider]) {
            for one in itemProviders {
                if one.canLoadObject(ofClass: String.self) {
                    _ = one.loadObject(ofClass: String.self) { text, _ in
                        DispatchQueue.main.async { if let text { self.onText(text) } }
                    }
                } else {
                    one.loadDataRepresentation(forTypeIdentifier: UTType.image.identifier) { picture, _ in
                        DispatchQueue.main.async { self.onPicture(picture) }
                    }
                }
            }
        }
    }
}
