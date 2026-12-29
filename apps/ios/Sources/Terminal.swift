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
    /// What is at a place: true if a tap there did something else than to ask for the keyboard.
    var onTapped: (Int, Int) -> Bool = { _, _ in false }
    var onPick: (Int, Int) -> Void = { _, _ in }
    /// An end of what is picked is pulled there; whether it is the first one, before and after.
    var onStretch: (Int, Int, Bool) -> Bool = { _, _, first in first }
    var onPulled: (Bool) -> Void = { _ in }
    /// How long a held key waits before it goes on, and how fast it does.
    var wait = 0.42, every = 0.06

    /// `block`, `beam` or `line`, whatever the program wants, or nothing.
    var cursor = "" { didSet { if cursor != oldValue { setNeedsDisplay() } } }
    var blinks = false { didSet { if blinks != oldValue { blink() } } }
    private var isDark = false
    private var blinking: Timer?

    private func blink() {
        blinking?.invalidate()
        blinking = nil
        if isDark { isDark = false; setNeedsDisplay() }
        if blinks && isFirstResponder && window != nil {
            blinking = .scheduledTimer(withTimeInterval: 0.56, repeats: true) { [weak self] _ in self?.isDark.toggle(); self?.setNeedsDisplay() }
        }
    }

    override func didMoveToWindow() { super.didMoveToWindow(); blink(); if window == nil { letGoOfKey() } }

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
            if size != oldValue { measure() }
        }
    }
    /// By its name; the usual one if empty. And how far lines are apart, by the size of the text.
    var family = "" { didSet { if family != oldValue { measure() } } }
    var spread: CGFloat = 1.32 { didSet { if spread != oldValue { measure() } } }

    var weight = 400.0 { didSet { if weight != oldValue { measure() } } }
    /// Between letters, in points.
    var spacing: CGFloat = 0 { didSet { if spacing != oldValue { measure() } } }
    var thick: CGFloat = 2 { didSet { if thick != oldValue { setNeedsDisplay() } } }
    var ligatures = true { didSet { if ligatures != oldValue { setNeedsDisplay() } } }

    private func measure() {
        font = terminalFont(family, size, weight)
        bold = font.fontDescriptor.withSymbolicTraits(.traitBold).map { UIFont(descriptor: $0, size: size) } ?? font
        if family.isEmpty { bold = .monospacedSystemFont(ofSize: size, weight: .bold) }
        cell = max(Self.wide(font) + spacing, 2)
        line = (size * spread).rounded()
        setNeedsLayout()
        setNeedsDisplay()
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
        let hold = UILongPressGestureRecognizer(target: self, action: #selector(holding))
        hold.minimumPressDuration = 0.4
        addGestureRecognizer(hold)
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

    @objc private func tapped(_ tap: UITapGestureRecognizer) {
        let (at, column) = cell(at: tap.location(in: self))
        if !onTapped(at, column) { _ = becomeFirstResponder() }
    }

    private func cell(at spot: CGPoint) -> (Int, Int) { (Int((spot.y / line).rounded(.down)), max(Int((spot.x - edge) / cell), 0)) }

    // MARK: Picking text

    /// The end that a finger has, if any: whether it is the first.
    private var held: Bool? { didSet { if (held == nil) != (oldValue == nil) { onPulled(held != nil) } } }
    private var pulled = CGPoint.zero
    private var goingOn: Timer?
    private let knob: CGFloat = 7

    private func pull(_ spot: CGPoint) {
        pulled = spot
        let (at, column) = cell(at: spot)
        held = onStretch(at, column, held ?? false)
        // Beyond the edge, what is out of sight comes along for as long as the finger stays there.
        let isBeyond = spot.y < 0 || spot.y >= bounds.height
        if !isBeyond { goingOn?.invalidate(); goingOn = nil } else if goingOn == nil {
            goingOn = .scheduledTimer(withTimeInterval: 0.07, repeats: true) { [weak self] _ in if let self { self.pull(self.pulled) } }
        }
    }

    private func letGo() {
        goingOn?.invalidate()
        goingOn = nil
        held = nil
    }

    /// The end of what is picked that is near enough to be meant.
    private func end(near spot: CGPoint) -> Bool? {
        guard let picked = screen?.picked else { return nil }
        func far(_ end: Screen.Cell, _ more: Int) -> CGFloat {
            hypot(spot.x - (edge + CGFloat(end.column + more) * cell), spot.y - (CGFloat(end.line + 1) * line + knob))
        }
        let one = far(picked.first, 0), other = far(picked.last, 1)
        return min(one, other) > 30 ? nil : one < other
    }

    @objc private func holding(_ hold: UILongPressGestureRecognizer) {
        let spot = hold.location(in: self)
        switch hold.state {
        case .began:
            let (at, column) = cell(at: spot)
            onPick(at, column)
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
            // The same finger goes on to pick more.
            held = false
        case .changed: pull(spot)
        default: letGo()
        }
    }

    @objc private func pinched(_ pinch: UIPinchGestureRecognizer) {
        if pinch.state == .began { pinchedFrom = size }
        // In steps, as every one lays out the whole terminal anew.
        let next = min(max((pinchedFrom * pinch.scale * 2).rounded() / 2, 7), 24)
        if next != size { size = next; onPinched(next) }
    }

    @objc private func panned(_ pan: UIPanGestureRecognizer) {
        if pan.state == .began, let first = end(near: pan.location(in: self)) { held = first }
        if held != nil {
            // By a handle, the text above the finger is meant, not what the finger covers.
            let spot = pan.location(in: self)
            if pan.state == .changed { pull(CGPoint(x: spot.x, y: spot.y - line)) } else if pan.state != .began { letGo() }
            return
        }
        scrolled += pan.translation(in: self).y / line
        pan.setTranslation(.zero, in: self)
        let whole = Int(scrolled)
        if whole != 0 { onScroll(whole) }
        scrolled -= CGFloat(whole)
    }

    override func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
        // Asked as well for those of the pages around it, which go sideways.
        guard let pan = recognizer as? UIPanGestureRecognizer, pan.view === self else { return true }
        if end(near: pan.location(in: self)) != nil { return true }
        let speed = pan.velocity(in: self)
        return abs(speed.y) > abs(speed.x)
    }

    @discardableResult override func becomeFirstResponder() -> Bool { defer { setNeedsDisplay(); blink() }; return super.becomeFirstResponder() }
    @discardableResult override func resignFirstResponder() -> Bool { defer { setNeedsDisplay(); blink(); letGoOfKey() }; return super.resignFirstResponder() }

    private func color(_ number: Int) -> UIColor {
        switch number {
        case -1: look.map { UIColor(Color($0.foreground)) } ?? UIColor(.ink).resolvedColor(with: traitCollection)
        case -2: look.map { UIColor(Color($0.background)) } ?? UIColor(.canvas).resolvedColor(with: traitCollection)
        case -3: look.flatMap { $0.selection == 0 ? nil : UIColor(Color($0.selection)) } ?? UIColor(.accent).resolvedColor(with: traitCollection).withAlphaComponent(0.35)
        // Found, and the one of them that is looked at.
        case -4, -5: UIColor(red: 0.88, green: 0.64, blue: 0.41, alpha: number == -5 ? 0.8 : 0.32)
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
        if let cursor = screen.cursor, !isDark || !isFirstResponder {
            let shape = ["block": 0, "beam": 1, "line": 2][self.cursor] ?? cursor.shape
            var spot = box(cursor.line, cursor.column, cursor.column + 1)
            if shape == 1 { spot.size.width = thick } else if shape == 2 { spot = CGRect(x: spot.minX, y: spot.maxY - thick, width: spot.width, height: thick) }
            canvas.setFillColor(UIColor(.accent).resolvedColor(with: traitCollection).withAlphaComponent(isFirstResponder ? 1 : 0.43).cgColor)
            canvas.fill(spot)
        }
        let up = (line - font.lineHeight) / 2
        for run in screen.runs {
            var looks: [NSAttributedString.Key: Any] = [
                .font: run.looks & 1 != 0 ? bold : font, .foregroundColor: color(run.ink).withAlphaComponent(run.looks & 8 != 0 ? 0.6 : 1), .ligature: ligatures ? 1 : 0, .kern: spacing,
            ]
            if run.looks & 2 != 0 { looks[.obliqueness] = 0.2 }
            if run.looks & 4 != 0 { looks[.underlineStyle] = NSUnderlineStyle.single.rawValue }
            (run.text as NSString).draw(at: CGPoint(x: edge + CGFloat(run.column) * cell, y: CGFloat(run.line) * line + up), withAttributes: looks)
        }
        if let picked = screen.picked {
            canvas.setFillColor(UIColor(.accent).resolvedColor(with: traitCollection).cgColor)
            for (end, more) in [(picked.first, 0), (picked.last, 1)] where end.line >= 0 && CGFloat(end.line) * line < bounds.height {
                let x = edge + CGFloat(end.column + more) * cell, y = CGFloat(end.line + 1) * line
                canvas.fill(CGRect(x: x - 1, y: y - line, width: 2, height: line))
                canvas.fillEllipse(in: CGRect(x: x - knob, y: y - 1, width: 2 * knob, height: 2 * knob))
            }
        }
    }

    func insertText(_ text: String) {
        blink()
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
            .keyboardInsert: "insert", .keyboardF1: "f1", .keyboardF2: "f2", .keyboardF3: "f3", .keyboardF4: "f4", .keyboardF5: "f5", .keyboardF6: "f6",
            .keyboardF7: "f7", .keyboardF8: "f8", .keyboardF9: "f9", .keyboardF10: "f10", .keyboardF11: "f11", .keyboardF12: "f12",
        ]
        var rest = presses
        for press in presses {
            guard let key = press.key, !key.modifierFlags.contains(.command) else { continue }
            if let name = names[key.keyCode] { hold(press) { [weak self] in self?.onKey(name, nil, key.modifierFlags) } } else if key.modifierFlags.contains(.control) || key.modifierFlags.contains(.alternate) {
                hold(press) { [weak self] in self?.onKey(key.charactersIgnoringModifiers.lowercased(), key.charactersIgnoringModifiers, key.modifierFlags) }
            } else { continue }
            rest.remove(press)
        }
        if !rest.isEmpty { super.pressesBegan(rest, with: event) }
    }

    /// The system repeats letters by itself, but not the keys we take from it.
    private var down: UIPress?, again: Timer?

    private func hold(_ press: UIPress, _ act: @escaping () -> Void) {
        letGoOfKey()
        blink()
        act()
        down = press
        again = .scheduledTimer(withTimeInterval: wait, repeats: false) { [weak self] _ in
            guard let self else { return }
            self.again = .scheduledTimer(withTimeInterval: self.every, repeats: true) { _ in act() }
        }
    }

    private func letGoOfKey() {
        again?.invalidate()
        (again, down) = (nil, nil)
    }

    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        if let down, presses.contains(down) { letGoOfKey() }
        super.pressesEnded(presses, with: event)
    }

    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        letGoOfKey()
        super.pressesCancelled(presses, with: event)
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
    @State private var held = HeldKeys()
    @State private var view: TerminalView?
    @State private var room: [Int] = []
    @State private var finding = false
    @State private var pulls = false

    var body: some View {
        let shell = store.shell, prefs = store.prefs
        let screen = store.screen?.terminal == shell?.id ? store.screen : nil
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                TabStrip(all: store.ownShells, chosen: shell?.id, name: \.title, closing: "End this terminal", onChoose: { store.chosenShell[$0.folder] = $0.id }, onClose: { store.closeShell($0.id) }) { store.command("terminal_new") }
                Spacer(minLength: 0)
                if shell != nil { RoundButton("search", "Find in the terminal", size: 38, glyph: 16) { finding.toggle() } }
            }.padding(.trailing, 4)
            VStack(spacing: 0) {
                if finding { SeekBar { finding = false }.id(shell?.id) }
                ZStack {
                    TerminalScreen(screen: screen, look: look, onMade: { view = $0; if prefs.keyboardOpens { _ = $0.becomeFirstResponder() } }) { view in
                        view.onSize = { columns, lines in DispatchQueue.main.async { room = [columns, lines] } }
                        view.onKey = { name, text, flags in key(name, text, control: flags.contains(.control), shift: flags.contains(.shift), alt: flags.contains(.alternate)) }
                        view.onText = { store.terminal("key", ["key": "", "text": $0]) }
                        (view.family, view.spread, view.cursor, view.blinks) = (prefs.terminalFont, prefs.terminalLine, prefs.terminalCursor, prefs.terminalBlinks)
                        (view.weight, view.spacing, view.thick, view.ligatures) = (prefs.terminalWeight, prefs.terminalSpacing, prefs.terminalThick, prefs.terminalLigatures)
                        (view.wait, view.every) = (store.bar.wait, store.bar.every)
                        view.size = prefs.terminalText
                        view.onPinched = { prefs.terminalText = $0 }
                        view.onScroll = { store.terminal("scroll", ["lines": $0]) }
                        view.onTapped = tapped
                        view.onPick = { store.pick($0, $1) }
                        view.onStretch = { store.stretch($0, $1, $2) }
                        view.onPulled = { pulls = $0 }
                    }
                    if shell == nil { Working() }
                }.padding(.top, 4)
                    // What was picked, once the finger is off it.
                    .overlay(alignment: .top) { if screen?.picked != nil && !pulls { picked } }
                    .overlay(alignment: .bottomTrailing) {
                        if (screen?.back ?? 0) > 0 { RoundButton("arrow-down", "To the end", lit: .menu) { store.terminal("go", ["to": "end"]) }.padding(6).transition(.opacity) }
                    }
                KeyRow(held: held, press: { key($0, $1, control: $2, shift: $3, alt: $4) }) {
                    if let view { if view.isFirstResponder { view.resignFirstResponder() } else { view.becomeFirstResponder() } }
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
        .onChange(of: [Double(look?.background ?? (scheme == .dark ? 0 : 0xFFFFFF)), prefs.terminalContrast], initial: true) { _, now in store.terminal("clear", ["paper": Int(now[0]), "least": now[1]]) }
        .onDisappear { store.terminal("leave") }
    }

    /// Goes where what was tapped leads. False if it leads nowhere.
    private func tapped(_ line: Int, _ column: Int) -> Bool {
        // A tap beside what is picked lets go of it, and does no more.
        if store.screen?.picked != nil { store.terminal("let_go"); return true }
        let lead = store.lead(line, column)
        if let to = lead["to"].text {
            // Of the computer, not of this phone.
            if to.wholeMatch(of: /(https?:\/\/)?(localhost|127\.0\.0\.1|\[::1\])([:\/].*)?/) != nil {
                store.wantsPage = to.contains("://") ? to : "http://" + to
                nav.show(.browser)
            } else { store.follow(to, said: lead["shown"].str) }
            return true
        }
        guard let file = lead["file"].text else { return false }
        if !store.look(file) {
            var path = file
            for start in [store.meta.cwd ?? "", "/", "./"] where !start.isEmpty && path.hasPrefix(start) { path.removeFirst(start.count) }
            store.readFile(path, line: lead["line"].number.map { Int($0) })
            nav.show(.files)
        }
        return true
    }

    private func act(_ name: String, _ onTap: @escaping () -> Void) -> some View {
        Text(name).type(14.5, .ink, .medium).lineLimit(1).padding(.horizontal, 13).frame(height: 40).tap(onTap: onTap)
    }

    /// What one can do with the text that is picked.
    private var picked: some View {
        HStack(spacing: 2) {
            act("Copy") { if let text = store.picked { store.copy(text) }; store.terminal("let_go") }
            act("Add to message") {
                if let text = store.picked { store.draft.quote("From the terminal:", "", text) }
                store.terminal("let_go")
                nav.leave()
            }
            act("All") { store.terminal("pick_all") }
        }.padding(5).lit(.menu, 16).padding(8).transition(.opacity)
    }

    private func key(_ name: String, _ text: String? = nil, control: Bool = false, shift: Bool = false, alt: Bool = false) {
        store.terminal("key", ["key": name, "text": text, "control": control || held.control > 0, "shift": shift || held.shift > 0, "alt": alt || held.alt > 0])
        held.used()
    }
}

/// Looks for words in all that a terminal still has, latest first.
private struct SeekBar: View {
    @Environment(Store.self) private var store
    let close: () -> Void
    @State private var query = ""
    @State private var found = ""
    @FocusState private var typing: Bool

    var body: some View {
        HStack(spacing: 0) {
            Search(query: $query, hint: "Find in the terminal", focus: $typing)
            if !found.isEmpty { Text(found).type(13, .muted).padding(.leading, 10).fixedSize() }
            RoundButton("up", "Earlier", size: 38, glyph: 17) { found = store.seekOn(back: true) }
            RoundButton("down", "Later", size: 38, glyph: 17) { found = store.seekOn(back: false) }
            RoundButton("close", "Close", size: 38, glyph: 16, onTap: close)
        }.padding(6).lit(.menu, 18).padding(.horizontal, 10).padding(.vertical, 4)
            .onAppear { typing = true }
            .onDisappear { _ = store.seek("") }
            .task(id: query) { if (try? await Task.sleep(for: .milliseconds(150))) != nil { found = store.seek(query) } }
    }
}

