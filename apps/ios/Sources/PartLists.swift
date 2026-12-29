import SwiftUI

/// Rows of a list, whether all of them were sent or only those in sight.
private struct Rows {
    static let piece = 100
    let count: Int, sent: [J]?, pieces: [Int: [J]]?

    init(_ part: Part, _ key: String, _ held: Held) {
        sent = part[key].any is [Any] ? part[key].list : nil
        count = sent?.count ?? part["count"].int
        pieces = sent == nil ? held.store.rows["\(held.view)/\(part.id ?? "")"] : nil
    }

    subscript(_ ix: Int) -> J? {
        if let sent { return ix < sent.count ? sent[ix] : nil }
        let piece = pieces?[ix / Self.piece * Self.piece], at = ix % Self.piece
        return piece.flatMap { at < $0.count ? $0[at] : nil }
    }
}

/// Asks for rows as they come into sight, and again once there is another version of them.
private struct Wanting: ViewModifier {
    @Environment(Held.self) private var held
    let part: Part, isLong: Bool
    @Binding var near: Int

    func body(content: Content) -> some View {
        content.onChange(of: "\(near / 25) \(said(part["version"])) \(part["count"].int) \(held.store.connected)", initial: true) {
            if isLong && part["count"].int > 0 { held.store.want(held.view, part.id ?? "", max(0, near / 25 * 25 - 40), near / 25 * 25 + 65) }
        }
    }
}

extension Held {
    /// What a tap on a row does: its own, or that of the list with its id.
    fileprivate func press(_ part: Part, _ row: J, _ ix: Int) -> (() -> Void)? {
        let own = row["do"].isThere, action = own ? row["do"] : part["do"]
        if !action.isThere { return nil }
        return { [self] in
            putKeyboardAway()
            act(action, own ? nil : row["id"].any ?? ix)
        }
    }

    fileprivate func menu(of item: Part) -> (() -> Void)? {
        // On a phone, a file of a list can also be taken along.
        let isFile = item["drag"].isThere && item["file"].isThere
        let ways = [("save", "Save to this iPhone", "download"), ("share", "Share", "share")]
        let menu = item.parts("menu") + (isFile ? ways.map { Part(["own": $0.0, "title": $0.1, "icon": $0.2]) } : [])
        if menu.isEmpty { return nil }
        return { [self] in
            self.menu(item.text("title"), menu) { [self] pick in
                let thing = Thing(path: item.text("drag"))
                switch pick.text("own") {
                case "save": store.saves.start(thing)
                case "share": store.share(thing)
                default: act(pick["do"])
                }
            }
        }
    }
}

struct Things: View {
    @Environment(Held.self) private var held
    let part: Part, at: String
    @State private var near = 0
    @State private var sending = false

    var body: some View {
        let rows = Rows(part, "items", held), names = names(rows)
        Group {
            if rows.count == 0 {
                Text(part.some("empty") ?? "Nothing here").type(15, .faint).multilineTextAlignment(.center).padding(.horizontal, 24).padding(.vertical, 34)
                    .frame(maxWidth: .infinity, maxHeight: part.grow ? .infinity : nil, alignment: .top)
            } else if !part.grow && rows.sent != nil && rows.count <= 40 {
                VStack(spacing: 0) { ForEach(names, id: \.name) { row($0.ix, rows) } }.animation(.glide, value: names.map(\.name))
            } else {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        if rows.sent != nil { ForEach(names, id: \.name) { row($0.ix, rows) } } else { ForEach(0..<rows.count, id: \.self) { ix in row(ix, rows).onAppear { near = ix } } }
                    }.padding(.bottom, part["drop"].isThere ? 72 : 12).animation(rows.count < 400 ? .glide : nil, value: names.map(\.name))
                }.scrollDismissesKeyboard(.immediately).frame(maxHeight: part.grow ? .infinity : min(CGFloat(rows.count) * 52, 560))
            }
        }
        .modifier(Wanting(part: part, isLong: rows.sent == nil, near: $near))
        .overlay(alignment: .bottomTrailing) {
            // Files of this phone, for whatever takes files that are dropped on it.
            if part["drop"].isThere {
                Icon("arrow-up", 22, .white).frame(width: 52, height: 52).bead().tap("Send files of this phone here", shrink: 0.9) { sending = true }.padding(6)
            }
        }
        .fileImporter(isPresented: $sending, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            guard let files = try? result.get(), !files.isEmpty else { return }
            held.store.send(files) { held.act(part["drop"], $0) }
        }
    }

    /// Two with the same name would be mistaken for one.
    private func names(_ rows: Rows) -> [(name: String, ix: Int)] {
        var seen: Set<String> = []
        return (rows.sent ?? []).enumerated().map { ix, row in
            let id = said(row["id"])
            return (!id.isEmpty && seen.insert(id).inserted ? id : "at \(ix)", ix)
        }
    }

    @ViewBuilder private func row(_ ix: Int, _ rows: Rows) -> some View {
        if let row = rows[ix] { Item(part: part, item: Part(row), ix: ix) } else {
            // On its way.
            Capsule().fill(Color.hover).frame(width: CGFloat(120 + 37 * (ix % 5)), height: 10).frame(maxWidth: .infinity, minHeight: 52, alignment: .leading).padding(.horizontal, 10)
        }
    }
}

private struct Item: View {
    @Environment(Held.self) private var held
    let part: Part, item: Part, ix: Int

    var body: some View {
        let press = held.press(part, item.j, ix), menu = held.menu(of: item)
        let isChosen = part["chosen"].isThere && said(part["chosen"]) == said(item["id"]), done = item["done"].any == nil ? nil : item["done"].flag
        let row = HStack(spacing: 11) {
            if let done {
                Icon(done ? "check-circle" : "circle", 21, done ? .accent : .faint).frame(width: 34, height: 44).tap(done ? "Done" : "Not done", shrink: 0.8) { held.act(item["onDone"], !done) }
            }
            if item["turn"].isThere {
                // It unfolds by itself, whatever pressing the row does.
                Arrow(open: item["open"].flag, size: 13).frame(width: 28, height: 44).tap(item["open"].flag ? "Fold" : "Unfold", shrink: 0.8) { held.act(item["turn"]) }
            } else if item["open"].isThere { Arrow(open: item["open"].flag, size: 13) } else if item["depth"].isThere { Color.clear.frame(width: 13, height: 13) }
            sign
            VStack(alignment: .leading, spacing: 1) {
                Text(item.text("title")).type(15.5, item["dim"].flag || done == true ? .faint : .ink).lineLimit(2).strikethrough(done == true, color: .faint)
                if let detail = item.some("detail") { Text(detail).type(13, .muted).lineLimit(1) }
            }.frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 7)
            switch item.text("state") {
            case "working": Working()
            case "waiting": Dot(.working).accessibilityLabel("Waits")
            case "failed": Dot(.removed).accessibilityLabel("Failed")
            case "done": Dot(.added).accessibilityLabel("Done")
            default: EmptyView()
            }
            Marked(badge: item["badge"])
            if let note = item.some("note") { Text(note).type(13, .faint).lineLimit(1).fixedSize() }
            if let menu { Icon("more", 17, .faint).frame(width: 36, height: 44).tap("What can be done with it", onTap: menu) } else { Color.clear.frame(width: 6, height: 1) }
        }
        .padding(.leading, 8 + 17 * (item["depth"].number ?? 0)).frame(minHeight: 50).contentShape(Rectangle())
        .background { if isChosen { Pane(lit: .row, corner: 13) } }
        if press != nil || menu != nil { row.press(13, onHold: menu) { (press ?? menu)?() } } else { row }
    }

    @ViewBuilder private var sign: some View {
        if let picture = item.some("picture") {
            Small(path: picture, entry: nil, side: 160) { image, gone in
                Group {
                    if let image { Image(uiImage: image).resizable().scaledToFill() } else if gone { FileIcon(picture) } else { Color.raised }
                }.frame(width: 40, height: 40).clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
            }
        } else if let file = item.some("file") { FileIcon(file, 20) } else if let icon = item.some("icon") {
            Icon(icons[icon] == nil ? "puzzle" : icon, 20, tone(item.text("tone")) ?? .muted)
        }
    }
}

private struct Marked: View {
    let badge: J

    var body: some View { if badge.any is [String: Any] { Badge(part: Part(badge)) } else if badge.isThere { Badge(part: Part(["text": said(badge)])) } }
}

struct PartTable: View {
    @Environment(Held.self) private var held
    let part: Part, at: String
    @State private var near = 0
    private static let high: CGFloat = 40

    /// What stands in a cell, and how.
    private func cell(_ row: J?, _ ix: Int) -> (text: String, how: Part?) {
        guard let row else { return ("", nil) }
        let cell = row.any is [Any] ? row[ix] : row["cells"][ix]
        return cell.any is [String: Any] ? (said(cell["text"]), Part(cell)) : (said(cell), nil)
    }

    private func letters(_ columns: [Part], _ rows: Rows) -> [Int] {
        let key = at + columns.map { $0.text("title") }.joined(separator: "\n")
        var letters = held.letters[key] ?? columns.map { max($0.text("title").count + (part["sort"].isThere ? 3 : 1), $0["width"].int, 4) }
        for ix in max(0, near - 30)..<max(1, min(near + 30, rows.count)) { for nth in columns.indices { letters[nth] = max(letters[nth], min(cell(rows[ix], nth).text.count, 40)) } }
        held.letters[key] = letters
        return letters
    }

    var body: some View {
        let rows = Rows(part, "rows", held), columns = part["columns"].list.map { $0.any is [String: Any] ? Part($0) : Part(["title": said($0)]) }
        let letters = letters(columns, rows), own = letters.reduce(0) { $0 + CGFloat($1) * 8 + 24 }
        GeometryReader { room in
            let whole = max(own, room.size.width)
            // What is left over goes to the first one with words in it: numbers stay together.
            let roomy = columns.firstIndex { $0.text("align") != "end" && !$0["mono"].flag } ?? columns.count - 1
            let wide = letters.indices.map { CGFloat(letters[$0]) * 8 + 24 + ($0 == roomy ? whole - own : 0) }
            ScrollView(.horizontal, showsIndicators: false) {
                VStack(spacing: 0) {
                    HStack(spacing: 0) { ForEach(columns.indices, id: \.self) { head(columns[$0], wide[$0]) } }.frame(height: Self.high)
                    Rule()
                    if rows.count == 0 { Text(part.some("empty") ?? "No rows").type(15, .faint).padding(24).frame(width: room.size.width) }
                    ScrollView {
                        LazyVStack(spacing: 0) { ForEach(0..<rows.count, id: \.self) { ix in line(ix, rows[ix], columns, wide).onAppear { near = ix } } }
                    }.scrollDismissesKeyboard(.immediately)
                }.frame(width: whole)
            }
        }
        // Without a height, there would be none in a page that scrolls.
        .frame(height: part.grow ? nil : min(CGFloat(max(rows.count, 2)) * Self.high + Self.high + 2, 480)).lit(.card, 16)
        .modifier(Wanting(part: part, isLong: rows.sent == nil, near: $near))
    }

    @ViewBuilder private func head(_ column: Part, _ wide: CGFloat) -> some View {
        let sorted = column.some("sorted"), side: Alignment = column.text("align") == "end" ? .trailing : .leading
        let title = HStack(spacing: 4) {
            Text(column.text("title")).type(13, sorted == nil ? .muted : .ink, .medium).lineLimit(1)
            if let sorted { Icon(sorted == "down" ? "arrow-down" : "arrow-up", 12) }
        }.padding(.horizontal, 12).frame(width: wide, height: Self.high, alignment: side)
        if part["sort"].isThere { title.tap { held.act(part["sort"], column["id"].any ?? column.text("title")) } } else { title }
    }

    @ViewBuilder private func line(_ ix: Int, _ row: J?, _ columns: [Part], _ wide: [CGFloat]) -> some View {
        let isChosen = row != nil && part["chosen"].isThere && said(part["chosen"]) == (row!["id"].isThere ? said(row!["id"]) : "\(ix)")
        let menu = row.map { Part($0).parts("menu") } ?? []
        let line = HStack(spacing: 0) {
            ForEach(columns.indices, id: \.self) { nth in
                let (text, how) = cell(row, nth), color = how.flatMap { tone($0.text("tone")) } ?? .soft
                HStack(spacing: 6) {
                    if let icon = how?.some("icon") { Icon(icon, 14, color) }
                    Text(text.replacing("\n", with: " ")).type(13.5, color, how?["strong"].flag == true ? .medium : .regular, mono: columns[nth]["mono"].flag).lineLimit(1)
                }.padding(.horizontal, 12).frame(width: wide[nth], height: Self.high, alignment: columns[nth].text("align") == "end" ? .trailing : .leading)
            }
        }.background(isChosen ? Color.accent.opacity(0.2) : ix % 2 == 1 ? .hover : .clear)
        let press = row.flatMap { held.press(part, $0, ix) }
        if press != nil || !menu.isEmpty { line.press(0, onHold: menu.isEmpty ? nil : { held.menu("", menu) }) { press?() } } else { line }
    }
}

/// Columns that one swipes through. A card goes to another by its menu.
struct Board: View {
    @Environment(Held.self) private var held
    let part: Part

    var body: some View {
        let columns = part.parts("columns")
        GeometryReader { room in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 10) {
                    ForEach(columns.indices, id: \.self) { nth in column(columns[nth], columns).frame(width: min(room.size.width * 0.86, 330)) }
                }.scrollTargetLayout()
            }.scrollTargetBehavior(.viewAligned)
        }
    }

    private func column(_ column: Part, _ columns: [Part]) -> some View {
        let cards = column.parts("items")
        return VStack(spacing: 0) {
            HStack(spacing: 9) {
                Dot(tone(column.text("tone")) ?? .muted, 8)
                Text(column.text("title")).type(15, .ink, .medium).lineLimit(1)
                Text("\(cards.count)").type(15, .faint)
                Spacer(minLength: 0)
                if part["add"].isThere { RoundButton("plus", "Add to \(column.text("title"))", glyph: 17) { held.act(part["add"], column["id"].any) } }
            }.padding(.leading, 15).padding(.trailing, 4).frame(height: 48)
            ScrollView {
                LazyVStack(spacing: 8) { ForEach(cards.indices, id: \.self) { card(cards[$0], $0, column, columns) } }.padding(.horizontal, 9).padding(.bottom, 12)
            }
        }.frame(maxHeight: .infinity, alignment: .top).background(Color.hover, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
    }

    private func card(_ card: Part, _ ix: Int, _ column: Part, _ columns: [Part]) -> some View {
        let others = part["move"].isThere ? columns.filter { $0.id != column.id } : []
        let menu = others.map { Part(["title": "Move to \($0.text("title"))", "icon": "right", "to": $0["id"].any ?? ""]) } + card.parts("menu")
        let open = {
            held.menu(card.text("title"), menu) { pick in
                if let to = pick["to"].any { held.act(part["move"], ["id": card["id"].any ?? "", "to": to, "at": 0]) } else { held.act(pick["do"]) }
            }
        }
        return VStack(alignment: .leading, spacing: 5) {
            HStack(alignment: .top, spacing: 0) {
                Text(card.text("title")).type(15.5).padding(.top, 11).frame(maxWidth: .infinity, alignment: .leading)
                if !menu.isEmpty { RoundButton("more", "Move it, and more", size: 32, glyph: 17, color: .faint, onTap: open) }
            }
            if let detail = card.some("detail") { Text(detail).type(13.5, .muted).lineLimit(4).padding(.trailing, 10) }
            if card["badge"].isThere || card["note"].isThere {
                HStack(spacing: 8) { Marked(badge: card["badge"]); if let note = card.some("note") { Text(note).type(13, .faint).lineLimit(1) } }
            }
        }.padding(.leading, 14).padding(.trailing, 2).padding(.bottom, 12).lit(.card, 15)
            .tap(shrink: 0.98, onHold: open) { (held.press(part, card.j, ix) ?? open)() }
    }
}
