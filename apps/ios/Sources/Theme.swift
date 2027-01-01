import SwiftUI

extension Color {
    init(_ hex: UInt32, _ alpha: Double = 1) {
        self.init(.sRGB, red: Double(hex >> 16 & 255) / 255, green: Double(hex >> 8 & 255) / 255, blue: Double(hex & 255) / 255, opacity: alpha)
    }

    init(_ dark: Color, _ light: Color) {
        let (dark, light) = (UIColor(dark), UIColor(light))
        self.init(uiColor: UIColor { $0.userInterfaceStyle == .light ? light : dark })
    }

    // The same as in the other apps.
    static let canvas = Color(Color(0x000000), Color(0xFFFFFF))
    static let frame = Color(Color(0x0A0A0B), Color(0xF4F4F6))
    static let popover = Color(Color(0x141416), Color(0xFFFFFF))
    static let ink = Color(Color(0xEDEDF0), Color(0x1D1D1F))
    static let soft = Color(Color(0xB8B8BE), Color(0x48484D))
    static let muted = Color(Color(0x8E8E96), Color(0x6E6E73))
    static let faint = Color(Color(0x65656C), Color(0x9A9AA0))
    static let hairline = Color(Color(0xFFFFFF, 0.11), Color(0x000000, 0.08))
    static let raised = Color(Color(0x1A1A1C), Color(0xF2F2F4))
    static let code = Color(Color(0x0C0C0E), Color(0xF6F6F8))
    static let hover = Color(Color(0xFFFFFF, 0.05), Color(0x000000, 0.04))
    static let active = Color(Color(0xFFFFFF, 0.10), Color(0x000000, 0.08))
    static let tint = Color(Color(0x000000, 0.55), Color(0xFFFFFF, 0.35))
    static let accent = Color(Color(0x3B93FF), Color(0x0A6CFF))
    static let working = Color(Color(0xE0A368), Color(0xB86E2C))
    static let added = Color(Color(0x5FD38D), Color(0x1A8F4C))
    static let removed = Color(Color(0xFF7B7B), Color(0xD1383D))
}

extension Animation {
    /// The one spring of all apps: critically damped, there in about a fifth of a second.
    static let glide = Animation.interpolatingSpring(mass: 1, stiffness: 28 * 28, damping: 2 * 28)
    /// For what crosses half the screen, which is a blur any faster.
    static let calm = Animation.interpolatingSpring(mass: 1, stiffness: 20.5 * 20.5, damping: 2 * 20.5)
}

extension View {
    func type(_ size: CGFloat = 15, _ color: Color = .ink, _ weight: Font.Weight = .regular, mono: Bool = false) -> some View {
        modifier(Type(size: size, color: color, weight: weight, mono: mono))
    }

    /// Real glass where there is some.
    @ViewBuilder
    func glass(_ shape: some Shape) -> some View {
        if #available(iOS 26, *) {
            // Black rather than grey, as on the Mac.
            glassEffect(.regular.tint(Color.tint).interactive(), in: shape)
        } else {
            background(.ultraThinMaterial, in: shape).overlay(shape.stroke(Color.hairline))
        }
    }

    /// The button that sends: a drop of black glass, lit from above. Without anything to send it is clear.
    func bead(_ full: Bool = true) -> some View {
        let body = full ? [Color(0x2E2E31), Color(0x0A0A0C), Color(0x050506)] : [Color(0x8E8E96, 0.1)]
        let light = full ? 1.0 : 0.3
        // From the upper left to the lower right, bright at both ends.
        let rim = [(0.72, 0.0), (0.12, 0.4), (0.1, 0.7), (0.36, 1.0)].map { Gradient.Stop(color: .white.opacity($0.0 * light), location: $0.1) }
        return background(LinearGradient(colors: body, startPoint: .top, endPoint: .bottom), in: Circle())
            .overlay(Circle().strokeBorder(LinearGradient(stops: rim, startPoint: .topLeading, endPoint: .bottomTrailing), lineWidth: 1))
    }

    /// A row that lights up under a finger.
    func press(_ corner: CGFloat = 12, onHold: (() -> Void)? = nil, onTap: @escaping () -> Void) -> some View {
        modifier(Tappable(shrink: 1, corner: corner, label: nil, onHold: onHold, onTap: onTap))
    }

    /// Gives way a little under a finger.
    func tap(_ label: String? = nil, shrink: CGFloat = 0.97, felt: Bool = true, onHold: (() -> Void)? = nil, onTap: @escaping () -> Void) -> some View {
        modifier(Tappable(shrink: shrink, corner: nil, label: label, felt: felt, onHold: onHold, onTap: onTap))
    }

    /// No wider than is good to read, in the middle of what is there. For iPads, and phones on their side.
    func column(_ most: CGFloat = 780) -> some View { frame(maxWidth: most).frame(maxWidth: .infinity) }

    /// Fades in and rises a little when it is first there.
    func appears() -> some View { transition(.opacity.combined(with: .offset(y: 10))) }
}

/// Follows the size of text that the phone is set to.
private struct Type: ViewModifier {
    @ScaledMetric(relativeTo: .body) private var scale = 1.0
    let size: CGFloat, color: Color, weight: Font.Weight, mono: Bool

    func body(content: Content) -> some View {
        content.font(.system(size: size * scale, weight: weight, design: mono ? .monospaced : .default)).foregroundStyle(color)
    }
}

private struct Tappable: ViewModifier {
    let shrink: CGFloat, corner: CGFloat?, label: String?
    /// Not for what does nothing when tapped.
    var felt = true
    let onHold: (() -> Void)?, onTap: () -> Void
    @State private var held = false
    @Environment(Store.self) private var store: Store?

    func body(content: Content) -> some View {
        let button = Button { if held { held = false } else { onTap(); if felt { store?.feel(.tap) } } } label: { content.contentShape(Rectangle()) }
            .buttonStyle(Giving(shrink: shrink, corner: corner, onPress: { held = false }))
        if let onHold {
            // No timer clears `held`: the button's own action does, when the finger leaves, so a hold never also taps.
            named(button.simultaneousGesture(LongPressGesture(minimumDuration: 0.45).onEnded { _ in
                held = true
                store?.feel(.hold)
                onHold()
            }))
        } else {
            named(button)
        }
    }

    @ViewBuilder private func named(_ view: some View) -> some View {
        if let label { view.accessibilityLabel(label) } else { view }
    }
}

private struct Giving: ButtonStyle {
    let shrink: CGFloat, corner: CGFloat?
    /// A press always starts with nothing held, also after a hold whose finger left the row.
    var onPress: (() -> Void)?

    func makeBody(configuration: Configuration) -> some View {
        let down = configuration.isPressed
        configuration.label
            .background { if let corner { RoundedRectangle(cornerRadius: corner).fill(down ? Color.active : .clear) } }
            .scaleEffect(down ? shrink : 1).opacity(down && corner == nil ? 0.75 : 1)
            .animation(.glide, value: down)
            .onChange(of: down) { _, now in if now { onPress?() } }
    }
}

/// The marks of agents are among the icons, as `agent-codex`.
struct Icon: View {
    let name: String, size: CGFloat, color: Color

    init(_ name: String, _ size: CGFloat = 18, _ color: Color = .muted) { (self.name, self.size, self.color) = (name, size, color) }

    var body: some View {
        Outline(name: name).stroke(color, style: StrokeStyle(lineWidth: size * 1.8 / 24, lineCap: .round, lineJoin: .round))
            .frame(width: size, height: size).accessibilityHidden(true)
    }
}

/// The icon of a kind of file, in its colour.
struct FileIcon: View {
    let path: String, size: CGFloat

    init(_ path: String, _ size: CGFloat = 18) { (self.path, self.size) = (path, size) }

    var body: some View {
        let name = (path as NSString).lastPathComponent.lowercased()
        // The whole name says more than its ending, and a longer ending more than a shorter one.
        let endings = name.indices.filter { name[$0] == "." }.map { String(name[name.index(after: $0)...]) }
        let kind = ([name] + endings).lazy.compactMap { fileKinds[$0] }.first ?? ("file", "grey")
        let (dark, light) = tints[kind.tint]!
        Icon(kind.icon, size, Color(Color(dark), Color(light)))
    }
}

/// Points to the right, and turns down for what is open.
struct Arrow: View {
    let open: Bool, size: CGFloat

    var body: some View { Icon("right", size, .faint).rotationEffect(.degrees(open ? 90 : 0)).animation(.glide, value: open) }
}

struct Outline: Shape {
    let name: String
    nonisolated(unsafe) private static let known = NSCache<NSString, UIBezierPath>()

    func path(in rect: CGRect) -> Path {
        let drawn = Self.known.object(forKey: name as NSString) ?? {
            let made = UIBezierPath(cgPath: SvgPath(icons[name] ?? icons["terminal"]!).path.cgPath)
            Self.known.setObject(made, forKey: name as NSString)
            return made
        }()
        return Path(drawn.cgPath).applying(CGAffineTransform(scaleX: rect.width / 24, y: rect.height / 24))
    }
}

/// Reads the little language that outlines are written in.
struct SvgPath {
    private(set) var path = Path()
    private var rest: Substring
    private var at = CGPoint.zero

    init(_ text: String) {
        rest = Substring(text)
        var start = CGPoint.zero, handle: CGPoint?, command: Character = "M"
        while skip() {
            if rest.first!.isLetter { command = rest.removeFirst() }
            let near = command.isLowercase
            var next: CGPoint?
            switch command.uppercased() {
            case "M":
                at = point(near); start = at
                path.move(to: at)
                command = near ? "l" : "L"
            case "L": at = point(near); path.addLine(to: at)
            case "H": at.x = number() + (near ? at.x : 0); path.addLine(to: at)
            case "V": at.y = number() + (near ? at.y : 0); path.addLine(to: at)
            case "C", "S":
                let first = command.uppercased() == "C" ? point(near) : handle.map { CGPoint(x: 2 * at.x - $0.x, y: 2 * at.y - $0.y) } ?? at
                let second = point(near)
                at = point(near); next = second
                path.addCurve(to: at, control1: first, control2: second)
            case "A":
                let (rx, ry, _) = (number(), number(), number())
                let (large, sweep) = (flag(), flag())
                let to = point(near)
                arc(rx, ry, large, sweep, to)
                at = to
            case "Z": path.closeSubpath(); at = start
            default: return
            }
            handle = next
        }
    }

    private mutating func skip() -> Bool {
        rest = rest.drop { $0 == " " || $0 == "," }
        return !rest.isEmpty
    }

    private mutating func flag() -> Bool { _ = skip(); return !rest.isEmpty && rest.removeFirst() == "1" }

    private mutating func number() -> CGFloat {
        _ = skip()
        var text = "", dotted = false
        while let next = rest.first {
            if next == "-" ? !text.isEmpty : next == "." ? dotted : !next.isNumber { break }
            dotted = dotted || next == "."
            text.append(rest.removeFirst())
        }
        // Nothing that is a number would keep it here for ever.
        if text.isEmpty { rest = "" }
        return CGFloat(Double(text) ?? 0)
    }

    private mutating func point(_ near: Bool) -> CGPoint {
        let (x, y) = (number(), number())
        return near ? CGPoint(x: at.x + x, y: at.y + y) : CGPoint(x: x, y: y)
    }

    /// The way the standard describes it, for ellipses that are not turned.
    private mutating func arc(_ rx0: CGFloat, _ ry0: CGFloat, _ large: Bool, _ sweep: Bool, _ to: CGPoint) {
        var (rx, ry) = (abs(rx0), abs(ry0))
        guard rx > 0, ry > 0, at != to else { return path.addLine(to: to) }
        let (x, y) = ((at.x - to.x) / 2, (at.y - to.y) / 2)
        let grow = x * x / (rx * rx) + y * y / (ry * ry)
        if grow > 1 { rx *= grow.squareRoot(); ry *= grow.squareRoot() }
        let (a, b) = (rx * rx * y * y, ry * ry * x * x)
        let by = max(0, (rx * rx * ry * ry - a - b) / (a + b)).squareRoot() * (large == sweep ? -1 : 1)
        let (cx, cy) = (by * rx * y / ry, -by * ry * x / rx)
        let middle = CGPoint(x: cx + (at.x + to.x) / 2, y: cy + (at.y + to.y) / 2)
        let from = atan2((y - cy) / ry, (x - cx) / rx), end = atan2((-y - cy) / ry, (-x - cx) / rx)
        var turn = end - from
        if sweep && turn < 0 { turn += 2 * .pi } else if !sweep && turn > 0 { turn -= 2 * .pi }
        let place = CGAffineTransform(translationX: middle.x, y: middle.y).scaledBy(x: rx, y: ry)
        path.addRelativeArc(center: .zero, radius: 1, startAngle: .radians(from), delta: .radians(turn), transform: place)
    }
}

struct RoundButton: View {
    let icon: String, label: String
    var size: CGFloat = 40, glyph: CGFloat = 20, background = Color.clear, color = Color.soft, lit: Lit?
    let onTap: () -> Void

    init(_ icon: String, _ label: String, size: CGFloat = 40, glyph: CGFloat = 20, background: Color = .clear, color: Color = .soft, lit: Lit? = nil, onTap: @escaping () -> Void) {
        (self.icon, self.label, self.size, self.glyph, self.background, self.color, self.lit, self.onTap) = (icon, label, size, glyph, background, color, lit, onTap)
    }

    var body: some View {
        Icon(icon, glyph, color).frame(width: size, height: size).background(background, in: Circle())
            .background { if let lit { Pane(lit: lit, corner: size / 2) } }
            // A finger needs 44 points even where the mark is smaller.
            .frame(width: max(size, 44), height: max(size, 44)).tap(label, shrink: 0.9, onTap: onTap)
    }
}

struct Pill: View {
    let text: String
    var primary = false, wide = false, enabled = true, height: CGFloat = 44
    let onTap: () -> Void

    init(_ text: String, primary: Bool = false, wide: Bool = false, enabled: Bool = true, height: CGFloat = 44, onTap: @escaping () -> Void) {
        (self.text, self.primary, self.wide, self.enabled, self.height, self.onTap) = (text, primary, wide, enabled, height, onTap)
    }

    var body: some View {
        Text(text).type(15, primary ? .white : .ink, .medium).lineLimit(1)
            .padding(.horizontal, 18).frame(maxWidth: wide ? .infinity : nil).frame(height: height)
            .modifier(Pressable(primary: primary))
            .tap(onTap: onTap).disabled(!enabled).opacity(enabled ? 1 : 0.5)
    }
}

private struct Pressable: ViewModifier {
    let primary: Bool

    @ViewBuilder func body(content: Content) -> some View { if primary { content.lit(Color.accent, 14) } else { content.lit(.quiet, 14) } }
}

/// Three dots that light up in turn, in few steps so that they cost little.
struct Working: View {
    var dot: CGFloat = 5

    var body: some View {
        TimelineView(.periodic(from: .now, by: 0.1)) { time in
            let step = Double(Int(time.date.timeIntervalSinceReferenceDate * 10) % 12) / 12
            HStack(spacing: dot * 0.75) {
                ForEach(0..<3, id: \.self) { ix in
                    Circle().fill(Color.ink.opacity(0.28 + 0.62 * max(0, sin((step - Double(ix) * 0.16) * 2 * .pi)))).frame(width: dot, height: dot)
                }
            }
        }.accessibilityElement().accessibilityLabel("Working")
    }
}

/// How something is, in one colour: a small lamp, lit from above like all else.
struct Dot: View {
    let color: Color
    var size: CGFloat = 7

    init(_ color: Color, _ size: CGFloat = 7) { (self.color, self.size) = (color, size) }

    var body: some View {
        let light = LinearGradient(colors: [.white.opacity(0.32), .clear, .black.opacity(0.2)], startPoint: .top, endPoint: .bottom)
        Circle().fill(color).overlay(Circle().fill(light)).frame(width: size, height: size)
    }
}

/// Colours of projects, for dark and light, as on the Mac. The last is for what is none.
let tiles: [(Color, Color)] = [
    (0x5AA9FF, 0x1F6FEB), (0xFFA94D, 0xEC6A13), (0x56CF78, 0x1F9D45), (0xBF86FF, 0x8240E0), (0xFF82AC, 0xE0356D), (0x4FCFC9, 0x12908F),
    (0xFFCC4D, 0xD99400), (0xFF7D72, 0xD4342C), (0x8B90FF, 0x4D4ED6), (0xABD152, 0x65941A), (0xC49B76, 0x87603D), (0x94949E, 0x565660),
].map { (Color($0.0), Color($0.1)) }

/// The colour of a project as it is picked.
func tileInk(_ ix: Int) -> Color {
    let tile = tiles[min(max(ix, 0), tiles.count - 1)]
    return Color(tile.0, tile.1)
}

/// A folder: a black card, wider than high, with a little of its colour rising from below. A brighter one shows behind it while a terminal is open there.
struct ProjectTile: View {
    @Environment(Store.self) private var store
    @Environment(\.colorScheme) private var scheme
    let folder: String
    var size: CGFloat = 22
    var more = false

    var body: some View {
        let words = projectName(folder).split { !$0.isLetter && !$0.isNumber }
        let text = words.isEmpty ? "#" : words.prefix(2).map { $0.prefix(1).uppercased() }.joined()
        let (light, deep) = tiles[min(max(store.prefs.colors[folder] ?? tiles.count - 1, 0), tiles.count - 1)]
        let wide = size * 1.09, high = size * 0.82, night = Color(0x111113), dark = scheme != .light
        ZStack(alignment: .bottom) {
            if more {
                card(dark ? [Color(0x77777E).mix(with: light, by: 0.45), Color(0x2A2A2E)] : [Color(0xC4C4CA).mix(with: light, by: 0.55), .white],
                     dark ? [light.mix(with: .white, by: 0.5).opacity(0.6), .clear] : [deep.opacity(0.35), .clear])
                    .frame(width: wide * 0.76, height: high).frame(maxHeight: .infinity, alignment: .top)
                RoundedRectangle(cornerRadius: high * 0.33, style: .continuous).fill(dark ? .black : .white).frame(width: wide, height: high).offset(y: -1)
            }
            card(dark ? [Color(0x1A1A1D), night.mix(with: deep, by: 0.09), night.mix(with: deep, by: 0.34)] : [.white, Color.white.mix(with: light, by: 0.1), Color.white.mix(with: light, by: 0.34)],
                 dark ? [.white.opacity(0.26), .white.opacity(0.07)] : [.black.opacity(0.10), .black.opacity(0.18)])
                .overlay { Text(text).font(.system(size: high * (text.count > 1 ? 0.5 : 0.62), weight: .semibold)).foregroundStyle(dark ? Color(0xE9E9EC) : Color(0x2A2A2D)).lineLimit(1) }
                .frame(width: wide, height: high)
                // Alone, it is in the middle.
                .padding(.bottom, more ? 0 : size * 0.08)
        }.frame(width: wide, height: high + size * 0.16).accessibilityHidden(true)
    }

    private func card(_ fill: [Color], _ rim: [Color]) -> some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.82 * 0.33, style: .continuous)
        return shape.fill(LinearGradient(colors: fill, startPoint: .top, endPoint: .bottom))
            .overlay(shape.strokeBorder(LinearGradient(colors: rim, startPoint: .top, endPoint: .bottom), lineWidth: 1))
    }
}

/// A circle filled clockwise from the top.
struct Ring: View {
    let share: Double, color: Color

    var body: some View {
        ZStack {
            Circle().stroke(Color.hairline, lineWidth: 2.2)
            Circle().trim(from: 0, to: max(share, 0.03)).stroke(color, style: StrokeStyle(lineWidth: 2.2, lineCap: .round)).rotationEffect(.degrees(-90))
        }.frame(width: 16, height: 16)
    }
}

/// A rounded box holding rows.
struct Card<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 0) { content }.frame(maxWidth: .infinity, alignment: .leading)
            .lit(.card, 20)
    }
}

struct Rule: View {
    var inset: CGFloat = 0

    var body: some View { Color.hairline.frame(height: 1).padding(.leading, inset) }
}

struct Counts: View {
    let added: Int, removed: Int

    var body: some View {
        HStack(spacing: 6) {
            if added > 0 { Text("+\(added)").type(13, .added) }
            if removed > 0 { Text("−\(removed)").type(13, .removed) }
        }.lineLimit(1).fixedSize()
    }
}

/// One of a few, side by side.
struct Choices: View {
    let names: [String], chosen: Int, onChoose: (Int) -> Void
    @Namespace private var room

    var body: some View {
        HStack(spacing: 0) {
            ForEach(names.indices, id: \.self) { ix in
                Text(names[ix]).type(13.5, ix == chosen ? .ink : .muted, .medium).lineLimit(1).padding(.horizontal, 12).frame(height: 30)
                    .background { if ix == chosen { Pane(lit: .chosen, corner: 10).matchedGeometryEffect(id: "chosen", in: room) } }
                    .tap { onChoose(ix) }
            }
        }.padding(3).lit(.card, 13).fixedSize().animation(.glide, value: chosen)
    }
}

struct Search: View {
    @Binding var query: String
    var hint = "Search chats"
    var focus: FocusState<Bool>.Binding?
    @FocusState private var own: Bool

    private var typing: Bool { focus?.wrappedValue ?? own }

    var body: some View {
        HStack(spacing: 9) {
            Icon("search", 16, .faint)
            field.type(15).tint(.accent).autocorrectionDisabled().textInputAutocapitalization(.never).submitLabel(.search).accessibilityLabel(hint)
            if !query.isEmpty { RoundButton("close", "Clear", size: 36, glyph: 16) { query = "" } }
        }.padding(.leading, 14).padding(.trailing, 2).frame(height: 40).lit(typing ? .typing : .well, 20)
    }

    @ViewBuilder private var field: some View {
        let field = TextField("", text: $query, prompt: Text(hint).foregroundStyle(Color.faint))
        if let focus { field.focused(focus) } else { field.focused($own) }
    }
}

struct Field: View {
    @Binding var value: String
    let hint: String
    /// `bare`: part of a card, which is what can be seen of it. `ready`: with the keyboard at once.
    var single = true, bare = false, secret = false, ready = false
    @FocusState private var typing: Bool

    @ViewBuilder private var field: some View {
        let prompt = Text(hint).foregroundStyle(Color.faint)
        if secret { SecureField("", text: $value, prompt: prompt).textContentType(.password) } else {
            TextField("", text: $value, prompt: prompt, axis: single ? .horizontal : .vertical)
        }
    }

    var body: some View {
        field
            .type(16).tint(.accent).lineLimit(single ? 1...1 : 3...12).accessibilityLabel(hint).focused($typing).padding(.horizontal, bare ? 8 : 14).padding(.vertical, bare ? 7 : 11)
            .background { if !bare { Pane(lit: typing ? .typing : .well, corner: 12) } }
            .onAppear { if ready { typing = true } }
    }
}

/// A page's top line.
struct PageHead<End: View>: View {
    let title: String, onBack: () -> Void
    @ViewBuilder let end: End

    var body: some View {
        HStack(spacing: 4) {
            RoundButton("back", "Back", size: 44, onTap: onBack)
            Text(title).type(18, .ink, .semibold).lineLimit(1).accessibilityAddTraits(.isHeader)
            Spacer()
            end
        }.padding(EdgeInsets(top: 6, leading: 6, bottom: 6, trailing: 10))
    }
}
