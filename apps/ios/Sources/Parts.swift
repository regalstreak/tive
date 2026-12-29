import SwiftUI

/// One part of what a plugin shows. A plugin only says which parts there are; how they look and move is decided here, so
/// that all of them are at home in the app.
struct Part {
    let j: J

    init(_ j: J) { self.j = j }
    init(_ fields: [String: Any]) { j = J(fields) }

    var type: String { j["type"].str }
    var id: String? { j["id"].isThere ? said(j["id"]) : nil }
    var grow: Bool { j["grow"].flag }

    subscript(_ key: String) -> J { j[key] }
    func text(_ key: String) -> String { j[key].str }
    /// The same, or nothing when it is empty.
    func some(_ key: String) -> String? { j[key].text.flatMap { $0.isEmpty ? nil : $0 } }
    func part(_ key: String) -> Part? { j[key].any is [String: Any] ? Part(j[key]) : nil }
    func parts(_ key: String) -> [Part] { j[key].list.filter { $0.any is [String: Any] }.map(Part.init) }

    /// What is in it, without the gaps that a condition leaves. A mere text is one too.
    var children: [Part] {
        j["children"].list.compactMap { child in
            if child.any is [String: Any] { return Part(child) }
            return child.text.map { Part(["type": "text", "text": $0]) }
        }
    }

    /// Whether something in it takes the height that is left, which has to be known above it.
    var grows: Bool {
        switch type {
        case "board", "split": true
        case "column": grow || children.contains(where: \.grows)
        // In a row, a column that grows does so sideways.
        case "row": children.contains { $0.type == "column" ? $0.children.contains(where: \.grows) : $0.grows }
        case "list", "table", "code", "diff", "picture", "drawing", "block": grow
        default: false
        }
    }

    func gap(_ usual: CGFloat) -> CGFloat {
        switch text("gap") {
        case "none": 0
        case "small": 7
        case "medium": 12
        case "large": 24
        default: usual
        }
    }
}

func said(_ j: J) -> String {
    if let text = j.text { return text }
    guard let any = j.any else { return "" }
    if let number = any as? NSNumber { return CFGetTypeID(number) == CFBooleanGetTypeID() ? (number.boolValue ? "true" : "false") : "\(number)" }
    return (try? JSONSerialization.data(withJSONObject: any)).map { String(decoding: $0, as: UTF8.self) } ?? ""
}

func tone(_ name: String) -> Color? {
    switch name {
    case "": nil
    case "muted": .muted
    case "accent": .accent
    case "good": .added
    case "bad": .removed
    case "busy": .working
    default: tints[name].map { Color(Color($0.0), Color($0.1)) }
    }
}

/// What a view remembers here while it is open: what is folded, and what was typed.
@Observable final class Held {
    @ObservationIgnored unowned let store: Store
    @ObservationIgnored let nav: Navigator
    let view: String
    var folded: [String: Bool] = [:]
    /// Toggles, choices and fields of forms, which are only told when the form is.
    var values: [String: Any] = [:]
    /// How many letters fit into each column of a table. They only become wider.
    @ObservationIgnored var letters: [String: [Int]] = [:]

    init(_ store: Store, _ nav: Navigator, _ view: String) { (self.store, self.nav, self.view) = (store, nav, view) }

    func act(_ action: J, _ value: Any? = nil) {
        guard let action = action.any else { return }
        store.request("view_event", ["view": view, "action": action, "value": value])
    }

    func menu(_ title: String, _ items: [Part], _ pick: ((Part) -> Void)? = nil) {
        if !items.isEmpty { nav.sheet = .menu(ItemMenu(title: title, items: items, pick: pick ?? { [self] in act($0["do"]) })) }
    }
}

/// What an item offers, from the bottom.
struct ItemMenu {
    let id = UUID().uuidString, title: String, items: [Part], pick: (Part) -> Void
}

extension EnvironmentValues {
    /// Set in a form, whose inputs wait for it.
    @Entry var inForm = false
}

struct ViewTree: View {
    let tree: Part

    var body: some View {
        if tree.grows {
            PartView(part: tree, at: "").frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).padding(.horizontal, 14).padding(.bottom, 4)
        } else {
            ScrollView { PartView(part: tree, at: "").frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 14).padding(.bottom, 32) }
                .scrollDismissesKeyboard(.interactively)
        }
    }
}

struct PartView: View {
    @Environment(Held.self) private var held
    let part: Part, at: String

    var body: some View {
        let key = part.id.map { "#" + $0 } ?? at
        switch part.type {
        case "column": Stack(part: part, at: key).padding(part["pad"].flag ? 12 : 0)
        case "row": Beside(part: part, at: key).padding(part["pad"].flag ? 12 : 0)
        case "card": card(key)
        case "section": PartSection(part: part, at: key)
        case "form": PartForm(part: part, at: key)
        case "split": Split(part: part, at: key)
        case "tabs": Tabs(part: part)
        case "divider": Rule()
        case "space": Spacer(minLength: 0)
        case "text": words
        case "markdown":
            let blocks = part["blocks"].list.map(Block.init)
            VStack(alignment: .leading, spacing: 10) { ForEach(blocks.indices, id: \.self) { BlockView(block: blocks[$0]) } }
        case "code", "diff": Written(part: part)
        case "picture": Shown(part: part)
        case "media": Film(part: part)
        case "icon": Icon(icons[part.text("name")] == nil ? "puzzle" : part.text("name"), part["size"].number.map { CGFloat($0) } ?? 18, tone(part.text("tone")) ?? .soft)
        case "badge": Badge(part: part)
        case "progress": progress
        case "chart": Chart(part: part)
        case "facts": facts
        case "empty": empty(key)
        case "button": PartButton(part: part)
        case "input", "search": Input(part: part, at: key)
        case "toggle": PartSwitch(part: part, at: key)
        case "choice": Choice(part: part, at: key)
        case "list": Things(part: part, at: key)
        case "table": PartTable(part: part, at: key)
        case "board": Board(part: part)
        case "drawing": DrawingPart(part: part)
        case "block": HeldInside(of: part).frame(height: part.grow ? nil : part["height"].number.map { CGFloat($0) } ?? 260).frame(maxWidth: .infinity).lit(.card, 16).clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        // From a newer kit, or a mistake that is in the log.
        default: EmptyView()
        }
    }

    @ViewBuilder private func card(_ key: String) -> some View {
        let inner = VStack(alignment: .leading, spacing: 9) {
            if let title = part.some("title") { Text(title).type(16, .ink, .medium) }
            Stack(part: part, at: key)
        }.padding(15).frame(maxWidth: .infinity, alignment: .leading).lit(.card, 18)
        if part["do"].isThere { inner.tap(shrink: 0.985) { held.act(part["do"]) } } else { inner }
    }

    private var words: some View {
        let (size, weight): (CGFloat, Font.Weight) = switch part.text("size") {
        case "small": (13.5, .regular)
        case "heading": (18, .semibold)
        case "title": (23, .semibold)
        case "large": (34, .semibold)
        default: (15.5, .regular)
        }
        let side: TextAlignment = part.text("align") == "center" ? .center : part.text("align") == "end" ? .trailing : .leading
        return Text(said(part["text"])).type(size, tone(part.text("tone")) ?? .ink, part["strong"].flag ? .semibold : weight, mono: part["mono"].flag)
            .lineLimit(part["lines"].number.map { Int($0) }).multilineTextAlignment(side)
            .frame(maxWidth: side == .leading ? nil : .infinity, alignment: side == .center ? .center : side == .trailing ? .trailing : .leading)
            .accessibilityAddTraits(["heading", "title"].contains(part.text("size")) ? .isHeader : [])
    }

    @ViewBuilder private var progress: some View {
        if let share = part["value"].number {
            VStack(alignment: .leading, spacing: 7) {
                if let label = part.some("label") { Text(label).type(13.5, .muted) }
                GeometryReader { room in
                    Capsule().fill(Color.active).overlay(alignment: .leading) {
                        Capsule().fill(tone(part.text("tone")) ?? .accent).frame(width: room.size.width * min(max(share, 0), 1))
                    }
                }.frame(height: 6).animation(.glide, value: share)
            }
        } else {
            VStack(spacing: 12) {
                Working()
                if let label = part.some("label") { Text(label).type(13.5, .muted) }
            }.padding(.vertical, 20).frame(maxWidth: .infinity)
        }
    }

    private var facts: some View {
        let items = part.parts("items")
        return VStack(alignment: .leading, spacing: 9) {
            ForEach(items.indices, id: \.self) { ix in
                let item = items[ix], acts = item["do"].isThere
                let row = HStack(alignment: .firstTextBaseline, spacing: 14) {
                    Text(said(item["label"])).type(15, .muted).lineLimit(2).frame(width: 110, alignment: .leading)
                    Text(said(item["value"])).type(15, tone(item.text("tone")) ?? (acts ? .accent : .ink), mono: item["mono"].flag).frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
                }
                if acts { row.tap { held.act(item["do"]) } } else { row }
            }
        }
    }

    private func empty(_ key: String) -> some View {
        VStack(spacing: 6) {
            if let icon = part.some("icon") { Icon(icons[icon] == nil ? "puzzle" : icon, 27, .soft).frame(width: 60, height: 60).lit(.button, 19).padding(.bottom, 10) }
            Text(part.text("title")).type(17, .ink, .medium).multilineTextAlignment(.center)
            if let detail = part.some("detail") { Text(detail).type(15, .muted).multilineTextAlignment(.center) }
            if let action = part.part("action") { PartView(part: action, at: key + "/action").padding(.top, 14) }
        }.padding(.horizontal, 24).padding(.vertical, 48).frame(maxWidth: .infinity)
    }
}

private struct Child: Identifiable {
    let id: String, part: Part, at: String
}

private func children(_ part: Part, _ at: String) -> [Child] {
    var seen: Set<String> = []
    return part.children.enumerated().map { ix, child in
        // Two with the same name would be mistaken for one.
        let name = child.id.flatMap { seen.insert($0).inserted ? "#" + $0 : nil } ?? "at \(ix)"
        return Child(id: name, part: child, at: "\(at)/\(ix)")
    }
}

/// What lies one below the other.
struct Stack: View {
    let part: Part, at: String
    var without = ""

    var body: some View {
        VStack(alignment: .leading, spacing: part.gap(12)) {
            ForEach(children(part, at).filter { $0.part.type != without || without.isEmpty }) { child in
                let short = ["button", "badge", "icon"].contains(child.part.type) || (child.part.type == "choice" && !child.part["label"].isThere)
                PartView(part: child.part, at: child.at)
                    .frame(maxWidth: short ? nil : .infinity, maxHeight: child.part.grows ? .infinity : nil, alignment: .topLeading)
            }
        }
    }
}

private struct Beside: View {
    let part: Part, at: String

    var body: some View {
        let all = children(part, at), gap = part.gap(9), align = part.text("align")
        if part["wrap"].flag {
            Flow(gap: gap) { ForEach(all) { PartView(part: $0.part, at: $0.at) } }
        } else {
            HStack(alignment: align == "start" ? .top : .center, spacing: gap) {
                if align == "end" { Spacer(minLength: 0) }
                ForEach(all) { child in
                    let wide = child.part.grow || child.part.grows || ["search", "input"].contains(child.part.type)
                    PartView(part: child.part, at: child.at)
                        .frame(maxWidth: wide ? .infinity : nil, maxHeight: child.part.grows ? .infinity : nil, alignment: .leading)
                        // Texts give way to what is beside them, rather than push that out.
                        .layoutPriority(child.part.type == "text" || child.part.type == "column" ? 0 : wide || child.part.type == "space" ? -1 : 1)
                    if align == "between" && child.id != all.last?.id { Spacer(minLength: 0) }
                }
            }.frame(maxWidth: .infinity, alignment: align == "center" ? .center : .leading)
        }
    }
}

/// One after the other, on as many lines as it takes.
struct Flow: Layout {
    let gap: CGFloat

    private func place(_ subviews: Subviews, _ wide: CGFloat) -> (at: [CGPoint], size: CGSize) {
        var at: [CGPoint] = [], x: CGFloat = 0, y: CGFloat = 0, line: CGFloat = 0, most: CGFloat = 0
        for view in subviews {
            let size = view.sizeThatFits(.unspecified)
            if x > 0 && x + size.width > wide { (x, y, line) = (0, y + line + gap, 0) }
            at.append(CGPoint(x: x, y: y))
            x += size.width + gap
            line = max(line, size.height)
            most = max(most, x - gap)
        }
        return (at, CGSize(width: min(most, wide), height: y + line))
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize { place(subviews, proposal.width ?? .infinity).size }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        for (view, at) in zip(subviews, place(subviews, bounds.width).at) { view.place(at: CGPoint(x: bounds.minX + at.x, y: bounds.minY + at.y), proposal: .unspecified) }
    }
}

private struct PartSection: View {
    @Environment(Held.self) private var held
    let part: Part, at: String

    var body: some View {
        let folds = part["folded"].isThere, folded = folds && held.folded[at] ?? part["folded"].flag
        VStack(alignment: .leading, spacing: 8) {
            let head = HStack(spacing: 8) {
                if folds { Arrow(open: !folded, size: 12) }
                Text(part.text("title")).type(14, .muted, .medium).lineLimit(1).accessibilityAddTraits(.isHeader)
                Text(part.text("detail")).type(13, .faint).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                if let action = part.part("action") { PartView(part: action, at: at + "/action") }
            }.frame(minHeight: 32)
            if folds { head.press { withAnimation(.glide) { held.folded[at] = !folded } } } else { head }
            if !folded { Stack(part: part, at: at) }
        }
    }
}

/// A list, and what is chosen in it: side by side where there is room, or else one after the other.
private struct Split: View {
    @Environment(Held.self) private var held
    let part: Part, at: String

    var body: some View {
        GeometryReader { room in
            let detail = part.part("detail"), wide = room.size.width >= 640
            if let detail, wide {
                let share = min(max(part["ratio"].number ?? 0.5, 0.2), 0.8)
                HStack(spacing: 0) {
                    list.frame(width: room.size.width * share - 12)
                    Color.hairline.frame(width: 1).padding(.horizontal, 12)
                    whole(detail).overlay(alignment: .topTrailing) { RoundButton("close", "Close", glyph: 15) { held.act(part["back"]) } }
                }
            } else {
                // The list stays below, so that the way back leads to the same place.
                ZStack(alignment: .topLeading) {
                    list.opacity(detail == nil ? 1 : 0).offset(x: detail == nil ? 0 : -14).allowsHitTesting(detail == nil).accessibilityHidden(detail != nil)
                    if let detail {
                        VStack(alignment: .leading, spacing: 0) {
                            RoundButton("back", "Back to the list") { held.act(part["back"]) }.offset(x: -10)
                            whole(detail)
                        }.transition(.opacity.combined(with: .offset(x: 14)))
                    }
                }.animation(.glide, value: detail == nil)
            }
        }
    }

    @ViewBuilder private var list: some View {
        if let list = part.part("list") { PartView(part: list, at: at + "/list").frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading) }
    }

    @ViewBuilder private func whole(_ detail: Part) -> some View {
        let inner = PartView(part: detail, at: at + "/detail")
        if detail.grows { inner.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading) }
        else { ScrollView { inner.frame(maxWidth: .infinity, alignment: .leading).padding(.bottom, 24) } }
    }
}

private struct Tabs: View {
    @Environment(Held.self) private var held
    let part: Part
    @Namespace private var room

    var body: some View {
        let options = part.parts("options"), chosen = said(part["value"].isThere ? part["value"] : options.first?["id"] ?? J(nil))
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 2) {
                ForEach(options.indices, id: \.self) { ix in
                    let option = options[ix], on = said(option["id"]) == chosen, color: Color = on ? .ink : .muted
                    HStack(spacing: 7) {
                        if let icon = option.some("icon") { Icon(icon, 16, color) }
                        Text(option.text("title")).type(14.5, color, .medium).lineLimit(1)
                        if option["badge"].isThere { Text(said(option["badge"])).type(12.5, .faint) }
                    }.padding(.horizontal, 12).frame(height: 34)
                        .background { if on { Pane(lit: .row, corner: 11).matchedGeometryEffect(id: "chosen", in: room) } }
                        .frame(height: 44).tap { held.act(part["do"], option["id"].any) }.accessibilityAddTraits(on ? .isSelected : [])
                }
            }
        }.animation(.glide, value: chosen)
    }
}

// MARK: To read

/// Also what stands in a list: a text, or one with a tone.
struct Badge: View {
    let part: Part

    var body: some View {
        let color = tone(part.text("tone"))
        HStack(spacing: 5) {
            if let icon = part.some("icon") { Icon(icon, 12, color ?? .muted) }
            Text(said(part["text"])).type(12.5, color ?? .soft, .medium).lineLimit(1)
        }.padding(.horizontal, 8).padding(.vertical, 3).background(color?.opacity(0.16) ?? .active, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
    }
}

/// Code, or what changed in it. Only the lines in sight are made.
private struct Written: View {
    let part: Part

    var body: some View {
        let isDiff = part.type == "diff", lines = part["lines"].list, start = part["start"].number.map { Int($0) } ?? 1
        let longest = isDiff ? 0 : lines.map { $0[0].str.count }.max() ?? 0
        ScrollViewReader { reader in
            ScrollView(isDiff ? .vertical : [.vertical, .horizontal]) {
                LazyVStack(alignment: .leading, spacing: 0) {
                    ForEach(lines.indices, id: \.self) { ix in
                        if isDiff { DiffRow(line: DiffLine(lines[ix])) } else {
                            HStack(alignment: .firstTextBaseline, spacing: 9) {
                                Text("\(start + ix)").type(11.5, .faint, mono: true).frame(width: 34, alignment: .trailing)
                                let text = lines[ix][0].str
                                Text(coloured(text.isEmpty ? " " : text, spans(lines[ix][1]))).type(12.5, .soft, mono: true).fixedSize().padding(.trailing, 16)
                            }.frame(height: 20).frame(minWidth: CGFloat(longest) * 7.8 + 60, alignment: .leading)
                        }
                    }
                }.padding(.vertical, 9)
            }
            .onChange(of: lines.count, initial: true) { if part["follow"].flag && !lines.isEmpty { reader.scrollTo(lines.count - 1, anchor: .bottom) } }
        }
        .frame(maxHeight: part.grow ? .infinity : min(CGFloat(lines.count) * 21 + 18, 460)).lit(.card, 16)
    }
}

/// A small picture of a file.
struct Small<Content: View>: View {
    @Environment(Store.self) private var store
    let path: String, entry: String?, side: Int
    /// The picture, or whether there is none.
    @ViewBuilder let content: (UIImage?, Bool) -> Content
    @State private var image: UIImage?
    @State private var gone = false
    nonisolated(unsafe) private static var known: NSCache<NSString, UIImage> { shots }

    var body: some View {
        let key = "\(path)\n\(entry ?? "")\n\(side)"
        content(image, gone).task(id: key + "\(store.connected)") {
            if let kept = Self.known.object(forKey: key as NSString) { return image = kept }
            guard store.connected, let address = await store.address(Thing(path: path, entry: entry), side: side) else { return }
            if let (bytes, answer) = try? await URLSession.shared.data(from: address), (answer as? HTTPURLResponse)?.statusCode == 200,
               let made = await Task.detached(operation: { shrunk(bytes, most: CGFloat(side)) }).value {
                Self.known.setObject(made, forKey: key as NSString, cost: Int(made.size.width * made.size.height) * 4)
                image = made
            } else if !Task.isCancelled { gone = true }
        }
    }
}

nonisolated(unsafe) private let shots: NSCache<NSString, UIImage> = {
    let shots = NSCache<NSString, UIImage>()
    shots.totalCostLimit = 60 << 20
    return shots
}()

private struct Shown: View {
    @Environment(Held.self) private var held
    let part: Part

    var body: some View {
        let path = part.text("path"), entry = part.some("entry"), high = part["height"].number.map { CGFloat($0) }
        Small(path: path, entry: entry, side: part["side"].number.map { Int($0) } ?? (part.grow ? 1800 : 1000)) { image, gone in
            if let image {
                let picture = Image(uiImage: image).resizable()
                Group {
                    if let high { Color.clear.frame(height: high).overlay { picture.scaledToFill() }.clipped() }
                    else { picture.scaledToFit().frame(maxHeight: part.grow ? .infinity : min(420, image.size.height)) }
                }
                .clipShape(RoundedRectangle(cornerRadius: part["round"].flag ? 999 : 14, style: .continuous)).frame(maxWidth: .infinity)
                .tap(part.some("alt") ?? "Picture", shrink: 0.985) {
                    if part["do"].isThere { held.act(part["do"]) } else { held.store.viewing = Viewing(all: [Thing(path: path, entry: entry)], at: 0) }
                }
            } else if gone {
                HStack(spacing: 9) { FileIcon(path); Text(part.some("alt") ?? fileName(path)).type(15, .faint).lineLimit(1) }.padding(.vertical, 8)
            } else { RoundedRectangle(cornerRadius: 14).fill(Color.raised).frame(height: high ?? 160) }
        }
    }
}

/// A film or a sound: its first picture, and a way to play it.
private struct Film: View {
    @Environment(Held.self) private var held
    let part: Part

    var body: some View {
        let path = part.text("path"), entry = part.some("entry")
        Small(path: path, entry: entry, side: 1000) { image, _ in
            ZStack {
                if let image { Image(uiImage: image).resizable().scaledToFit().frame(maxHeight: 380).clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous)) }
                else { Color.clear.frame(height: 130).lit(.card, 16) }
                Icon("play", 24, .white).frame(width: 58, height: 58).bead()
            }.frame(maxWidth: .infinity).tap("Play", shrink: 0.985) { held.store.viewing = Viewing(all: [Thing(path: path, entry: entry)], at: 0) }
        }
    }
}

private struct Chart: View {
    let part: Part

    private static let hues = ["blue", "green", "orange", "purple", "red", "yellow"]

    private func short(_ value: Double) -> String {
        let size = abs(value), unit = part.text("unit")
        let number = size >= 1e9 ? String(format: "%.1fB", value / 1e9) : size >= 1e6 ? String(format: "%.1fM", value / 1e6) : size >= 1e4 ? String(format: "%.0fk", value / 1e3)
            : size >= 10 || value == value.rounded() ? String(format: "%.0f", value) : String(format: "%.2f", value)
        return unit.isEmpty ? number : "\(number) \(unit)"
    }

    var body: some View {
        let series = part.parts("series").enumerated().map { ix, one in
            (name: one.text("name"), values: one["values"].list.map { $0.number ?? 0 }, color: tone(one.text("tone")) ?? (ix == 0 ? .accent : tone(Self.hues[ix % Self.hues.count]) ?? .accent))
        }
        let all = series.flatMap(\.values), low = min(0, all.min() ?? 0), top = max(0, all.max() ?? 0), high = top <= low ? low + 1 : top
        let count = series.map(\.values.count).max() ?? 0, kind = part.text("kind"), labels = part["labels"].list.map(said)
        VStack(alignment: .leading, spacing: 7) {
            if series.filter({ !$0.name.isEmpty }).count > 1 {
                Flow(gap: 14) { ForEach(series.indices, id: \.self) { ix in HStack(spacing: 6) { Dot(series[ix].color); Text(series[ix].name).type(12.5, .muted) } } }
            }
            HStack(spacing: 9) {
                VStack(spacing: 7) {
                    Canvas { context, size in
                        func y(_ value: Double) -> CGFloat { size.height * (1 - (value - low) / (high - low)) }
                        for ix in 0...3 { context.fill(Path(CGRect(x: 0, y: (size.height - 1) * CGFloat(ix) / 3, width: size.width, height: 1)), with: .color(.hairline)) }
                        for (nth, one) in series.enumerated() {
                            if kind == "bar" {
                                let room = size.width / CGFloat(max(count, 1)), each = min(max(room * 0.72 / CGFloat(series.count), 1), 52), start = (room - each * CGFloat(series.count)) / 2
                                for (ix, value) in one.values.enumerated() {
                                    let above = y(max(value, 0)), below = y(min(value, 0))
                                    let bar = CGRect(x: room * CGFloat(ix) + start + each * CGFloat(nth), y: above, width: max(each - 1, 1), height: max(below - above, 1))
                                    context.fill(Path(roundedRect: bar, cornerRadius: min(each / 4, 5)), with: .color(one.color))
                                }
                                continue
                            }
                            var path = Path()
                            func x(_ ix: Int) -> CGFloat { size.width * CGFloat(ix) / CGFloat(max(count - 1, 1)) }
                            for (ix, value) in one.values.enumerated() { let at = CGPoint(x: x(ix), y: y(value)); if ix == 0 { path.move(to: at) } else { path.addLine(to: at) } }
                            if kind == "area" && !one.values.isEmpty {
                                var under = path
                                under.addLine(to: CGPoint(x: x(one.values.count - 1), y: y(max(low, 0)))); under.addLine(to: CGPoint(x: 0, y: y(max(low, 0)))); under.closeSubpath()
                                context.fill(under, with: .linearGradient(Gradient(colors: [one.color.opacity(0.34), one.color.opacity(0.04)]), startPoint: .zero, endPoint: CGPoint(x: 0, y: size.height)))
                            }
                            context.stroke(path, with: .color(one.color), style: StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
                        }
                    }.frame(height: part["height"].number.map { CGFloat($0) } ?? 160)
                    if !labels.isEmpty { below(labels, isBar: kind == "bar") }
                }
                VStack(alignment: .trailing) {
                    Text(short(high)).type(11.5, .faint)
                    Spacer()
                    Text(short(low)).type(11.5, .faint)
                }.padding(.bottom, labels.isEmpty ? 0 : 22).fixedSize(horizontal: true, vertical: false)
            }.fixedSize(horizontal: false, vertical: true)
        }.accessibilityElement(children: .combine)
    }

    /// Those of bars each below its own.
    private func below(_ labels: [String], isBar: Bool) -> some View {
        let step = max((labels.count + (isBar ? 6 : 4)) / (isBar ? 7 : 5), 1)
        return HStack(spacing: 0) {
            ForEach(labels.indices.filter { isBar || $0 % step == 0 }, id: \.self) { ix in
                if !isBar && ix > 0 { Spacer(minLength: 4) }
                Text(ix % step == 0 ? labels[ix] : "").type(11.5, .faint).lineLimit(1).frame(maxWidth: isBar ? .infinity : nil)
            }
        }.frame(height: 15)
    }
}
