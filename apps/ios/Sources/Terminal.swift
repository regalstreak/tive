import SwiftUI
import UniformTypeIdentifiers

// The same as in the Mac app's `terminal.rs`.
private let darkInks: [UInt32] = [
    0x3A3A3F, 0xFF7B7B, 0x5FD38D, 0xF2C55C, 0x6EA8FF, 0xC792EA, 0x5CCFE6, 0xD0D0D6, 0x6B6B73, 0xFF9A9A, 0x86E3AA, 0xFFD98A, 0x94C0FF, 0xDAB0F5, 0x8AE0F0, 0xFFFFFF,
]
private let lightInks: [UInt32] = [
    0x1D1D1F, 0xC4343A, 0x1A7F45, 0x946200, 0x0A5FD6, 0x8A3FC0, 0x0B7A8A, 0x8A8A90, 0x5A5A60, 0xD9484E, 0x23945A, 0xA87300, 0x2F7BEA, 0x9F58D2, 0x18909F, 0x3A3A3F,
]

/// Draws the screen the core keeps, and takes what a keyboard types letter by letter.
final class TerminalView: UIView, UIKeyInput, UITextInputTraits {
    /// Colors that the user chose, instead of ours.
    var look: Look? { didSet { if look != oldValue { setNeedsDisplay() } } }
    var screen: Screen? { didSet { setNeedsDisplay(); accessibilityValue = screen.map(spoken) } }
    var onSize: (Int, Int) -> Void = { _, _ in }
    var onKey: (_ name: String, _ text: String?, _ held: UIKeyModifierFlags) -> Void = { _, _, _ in }
    var onText: (String) -> Void = { _ in }
    var onScroll: (Int) -> Void = { _ in }

    // Nothing to suggest, correct or learn from.
    var autocorrectionType = UITextAutocorrectionType.no
    var autocapitalizationType = UITextAutocapitalizationType.none
    var spellCheckingType = UITextSpellCheckingType.no
    var smartQuotesType = UITextSmartQuotesType.no
    var smartDashesType = UITextSmartDashesType.no
    var smartInsertDeleteType = UITextSmartInsertDeleteType.no
    var inlinePredictionType = UITextInlinePredictionType.no
    var keyboardType = UIKeyboardType.asciiCapable
    var hasText: Bool { true }
    override var canBecomeFirstResponder: Bool { true }

    /// Of the text, by which everything else goes.
    var size: CGFloat = 12.5 {
        didSet {
            if size == oldValue { return }
            font = .monospacedSystemFont(ofSize: size, weight: .regular)
            bold = .monospacedSystemFont(ofSize: size, weight: .bold)
            cell = Self.wide(font)
            line = (size * 1.32).rounded()
            setNeedsLayout()
            setNeedsDisplay()
        }
    }
    var onPinched: (CGFloat) -> Void = { _ in }
    private var font = UIFont.monospacedSystemFont(ofSize: 12.5, weight: .regular), bold = UIFont.monospacedSystemFont(ofSize: 12.5, weight: .bold)
    private lazy var cell = Self.wide(font)
    private lazy var line = (12.5 * 1.32).rounded()
    private var pinchedFrom: CGFloat = 12.5

    private static func wide(_ font: UIFont) -> CGFloat { ("m" as NSString).size(withAttributes: [.font: font]).width }
    private let edge: CGFloat = 12
    private var scrolled: CGFloat = 0
    private var told = (0, 0)

    override init(frame: CGRect) {
        super.init(frame: frame)
        isOpaque = false
        contentMode = .redraw
        isAccessibilityElement = true
        accessibilityLabel = "Terminal"
        addGestureRecognizer(UITapGestureRecognizer(target: self, action: #selector(tapped)))
        addGestureRecognizer(UIPinchGestureRecognizer(target: self, action: #selector(pinched)))
        let pan = UIPanGestureRecognizer(target: self, action: #selector(panned))
        pan.maximumNumberOfTouches = 1
        pan.delegate = self
        addGestureRecognizer(pan)
    }

    required init?(coder: NSCoder) { nil }

    override func layoutSubviews() {
        super.layoutSubviews()
        let size = (max(Int((bounds.width - 2 * edge) / cell), 8), max(Int(bounds.height / line), 2))
        if size != told && bounds.height > 20 { told = size; onSize(size.0, size.1) }
    }

    @objc private func tapped() { _ = becomeFirstResponder() }

    @objc private func pinched(_ pinch: UIPinchGestureRecognizer) {
        if pinch.state == .began { pinchedFrom = size }
        // In steps, as every one lays out the whole terminal anew.
        let next = min(max((pinchedFrom * pinch.scale * 2).rounded() / 2, 7), 24)
        if next != size { size = next; onPinched(next) }
    }

    @objc private func panned(_ pan: UIPanGestureRecognizer) {
        scrolled += pan.translation(in: self).y / line
        pan.setTranslation(.zero, in: self)
        let whole = Int(scrolled)
        if whole != 0 { onScroll(whole) }
        scrolled -= CGFloat(whole)
    }

    override func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
        // Asked as well for those of the pages around it, which go sideways.
        guard let pan = recognizer as? UIPanGestureRecognizer, pan.view === self else { return true }
        let speed = pan.velocity(in: self)
        return abs(speed.y) > abs(speed.x)
    }

    @discardableResult override func becomeFirstResponder() -> Bool { defer { setNeedsDisplay() }; return super.becomeFirstResponder() }
    @discardableResult override func resignFirstResponder() -> Bool { defer { setNeedsDisplay() }; return super.resignFirstResponder() }

    private func color(_ number: Int) -> UIColor {
        switch number {
        case -1: look.map { UIColor(Color($0.foreground)) } ?? UIColor(.ink).resolvedColor(with: traitCollection)
        case -2: look.map { UIColor(Color($0.background)) } ?? UIColor(.canvas).resolvedColor(with: traitCollection)
        case 0..<16: look.map { UIColor(Color($0.ansi[number])) } ?? UIColor(Color((traitCollection.userInterfaceStyle == .light ? lightInks : darkInks)[number]))
        default: UIColor(Color(UInt32(number & 0xFFFFFF)))
        }
    }

    override func draw(_ rect: CGRect) {
        guard let screen, let canvas = UIGraphicsGetCurrentContext() else { return }
        func box(_ at: Int, _ from: Int, _ to: Int) -> CGRect { CGRect(x: edge + CGFloat(from) * cell, y: CGFloat(at) * line, width: CGFloat(to - from) * cell, height: line) }
        for fill in screen.fills {
            canvas.setFillColor(color(fill.ink).cgColor)
            canvas.fill(box(fill.line, fill.from, fill.to))
        }
        if let cursor = screen.cursor {
            var spot = box(cursor.line, cursor.column, cursor.column + 1)
            if cursor.shape == 1 { spot.size.width = 2 } else if cursor.shape == 2 { spot = CGRect(x: spot.minX, y: spot.maxY - 2, width: spot.width, height: 2) }
            canvas.setFillColor(UIColor(.accent).resolvedColor(with: traitCollection).withAlphaComponent(isFirstResponder ? 1 : 0.43).cgColor)
            canvas.fill(spot)
        }
        let up = (line - font.lineHeight) / 2
        for run in screen.runs {
            var looks: [NSAttributedString.Key: Any] = [
                .font: run.looks & 1 != 0 ? bold : font, .foregroundColor: color(run.ink).withAlphaComponent(run.looks & 8 != 0 ? 0.6 : 1), .ligature: 0,
            ]
            if run.looks & 2 != 0 { looks[.obliqueness] = 0.2 }
            if run.looks & 4 != 0 { looks[.underlineStyle] = NSUnderlineStyle.single.rawValue }
            (run.text as NSString).draw(at: CGPoint(x: edge + CGFloat(run.column) * cell, y: CGFloat(run.line) * line + up), withAttributes: looks)
        }
    }

    func insertText(_ text: String) {
        for (ix, part) in text.split(separator: "\n", omittingEmptySubsequences: false).enumerated() {
            if ix > 0 { onKey("enter", nil, []) }
            // One letter can go with Ctrl; more are what a keyboard made of a word.
            if part.count == 1 { onKey(part.lowercased(), String(part), []) } else if !part.isEmpty { onText(String(part)) }
        }
    }

    func deleteBackward() { onKey("backspace", nil, []) }

    /// The last screenful in the order it is read, for VoiceOver.
    private func spoken(_ screen: Screen) -> String {
        var lines: [Int: [(Int, String)]] = [:]
        for run in screen.runs { lines[run.line, default: []].append((run.column, run.text)) }
        let last = lines.keys.max() ?? 0, first = max(last - max(told.1, 10) + 1, 0)
        return (first...max(last, first)).compactMap { at in
            lines[at]?.sorted { $0.0 < $1.0 }.map(\.1).joined()
        }.filter { !$0.allSatisfy(\.isWhitespace) }.joined(separator: "\n")
    }

    /// A real keyboard, with its Control and arrows.
    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        let names: [UIKeyboardHIDUsage: String] = [
            .keyboardTab: "tab", .keyboardEscape: "escape", .keyboardUpArrow: "up", .keyboardDownArrow: "down", .keyboardLeftArrow: "left",
            .keyboardRightArrow: "right", .keyboardHome: "home", .keyboardEnd: "end", .keyboardPageUp: "pageup", .keyboardPageDown: "pagedown", .keyboardDeleteForward: "delete",
        ]
        var rest = presses
        for press in presses {
            guard let key = press.key, !key.modifierFlags.contains(.command) else { continue }
            if let name = names[key.keyCode] { onKey(name, nil, key.modifierFlags) } else if key.modifierFlags.contains(.control) || key.modifierFlags.contains(.alternate) {
                onKey(key.charactersIgnoringModifiers.lowercased(), key.charactersIgnoringModifiers, key.modifierFlags)
            } else { continue }
            rest.remove(press)
        }
        if !rest.isEmpty { super.pressesBegan(rest, with: event) }
    }
}

extension TerminalView: UIGestureRecognizerDelegate {}

private struct TerminalScreen: UIViewRepresentable {
    let screen: Screen?, look: Look?, onMade: (TerminalView) -> Void, change: (TerminalView) -> Void

    func makeUIView(context: Context) -> TerminalView {
        let view = TerminalView()
        DispatchQueue.main.async { onMade(view) }
        return view
    }

    func updateUIView(_ view: TerminalView, context: Context) { change(view); view.look = look; view.screen = screen }
}

struct TerminalPage: View {
    @Environment(Store.self) private var store
    @Environment(\.colorScheme) private var scheme
    private var look: Look? { scheme == .dark ? store.lookDark : store.lookLight }
    @Environment(Navigator.self) private var nav
    @State private var asked: String?
    @State private var control = false
    @State private var view: TerminalView?
    @State private var room: [Int] = []
    @AppStorage("terminal text") private var size = 12.5

    var body: some View {
        let shell = store.shell
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                TabStrip(all: store.ownShells, chosen: shell?.id, name: \.title, closing: "End this terminal", onChoose: { store.chosenShell[$0.folder] = $0.id }, onClose: close) { store.command("terminal_new") }
                Spacer(minLength: 0)
            }.padding(.trailing, 8)
            VStack(spacing: 0) {
            ZStack {
                TerminalScreen(screen: store.screen?.terminal == shell?.id ? store.screen : nil, look: look, onMade: { view = $0 }) { view in
                    view.onSize = { columns, lines in DispatchQueue.main.async { room = [columns, lines] } }
                    view.onKey = { name, text, held in key(name, text, hold: control || held.contains(.control), shift: held.contains(.shift), alt: held.contains(.alternate)) }
                    view.onText = { store.terminal("key", ["key": "", "text": $0]) }
                    view.size = size
                    view.onPinched = { size = $0 }
                    view.onScroll = { store.terminal("scroll", ["lines": $0]) }
                }
                if shell == nil { Working() }
            }.padding(.top, 4)
            HStack(spacing: 0) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    button("esc") { key("escape") }
                    button("tab") { key("tab") }
                    button("ctrl", on: control) { control.toggle() }
                    button("^C") { key("c", hold: true) }
                    ForEach([("left", "←"), ("up", "↑"), ("down", "↓"), ("right", "→")], id: \.0) { name, sign in button(sign) { key(name) } }
                    ForEach(["/", "-", "|", "~"], id: \.self) { sign in button(sign) { key(sign, sign) } }
                    PasteKey { text in paste(text) } onPicture: { picture in
                        guard let picture, let file = outgoing("picture", picture) else { store.toast = "That picture could not be read"; return }
                        store.terminal("picture", ["mimeType": file.mime, "data": file.data])
                    }.frame(width: 62, height: 40)
                }.padding(.horizontal, 8).padding(.vertical, 7)
            }
            // Beside the keys, which scroll, so that it is always there.
            RoundButton("chat", "Add to message", lit: .quiet) { store.draft.quote("From the terminal:", "", store.terminalText()); nav.leave() }.padding(.trailing, 6)
            }
            }.background((look.map { Color($0.background) } ?? .canvas).ignoresSafeArea(edges: .bottom))
        }
        // The first terminal of a project starts when someone looks for it.
        .onChange(of: [shell?.id, store.open, "\(store.connected)"], initial: true) {
            if store.shell == nil && store.connected && store.open != nil && asked != store.meta.cwd { asked = store.meta.cwd; store.command("terminal_new") }
        }
        // Told again when it shows another one.
        .onChange(of: [shell?.id ?? "", room.description], initial: true) {
            if let id = store.shell?.id, room.count == 2 { store.terminal("view", ["terminal": id, "columns": room[0], "lines": room[1]]) }
        }
        .onDisappear { store.terminal("leave") }
    }

    private func paste(_ text: String) {
        let lines = text.trimmingCharacters(in: .newlines).split(separator: "\n", omittingEmptySubsequences: false).count
        if lines < 2 { return store.terminal("paste", ["text": text]) }
        let detail = "A terminal may run each of them at once.\n\n" + text.prefix(300)
        store.questions.append(Question(title: "Paste \(lines) lines?", detail: detail, yes: "Paste", kind: .link) { store.terminal("paste", ["text": text]) })
    }

    private func close(_ one: Shell) {
        let own = store.ownShells, at = own.firstIndex(of: one) ?? 0
        if let next = own.indices.contains(at + 1) ? own[at + 1] : at > 0 ? own[at - 1] : nil { store.chosenShell[one.folder] = next.id }
        store.request("terminal_close", ["terminal": one.id, "undo": true])
    }

    private func key(_ name: String, _ text: String? = nil, hold: Bool? = nil, shift: Bool = false, alt: Bool = false) {
        store.terminal("key", ["key": name, "text": text, "control": hold ?? control, "shift": shift, "alt": alt])
        control = false
    }

    private func button(_ name: String, on: Bool = false, onTap: @escaping () -> Void) -> some View {
        Text(name).type(14, on ? .white : .soft, .medium).padding(.horizontal, 11).frame(minWidth: 44).frame(height: 40)
            .background { if on { Color.clear.lit(Color.accent, 12) } else { Pane(lit: .quiet, corner: 12) } }.tap(name, shrink: 0.92, onTap: onTap)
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
