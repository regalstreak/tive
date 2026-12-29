import SwiftUI

extension AttributedString {
    /// Does something to what lies between two places, counted in UTF-16.
    fileprivate mutating func style(_ from: Int, _ to: Int, of text: String, _ change: (inout AttributedSubstring) -> Void) {
        let units = text.utf16
        let (from, to) = (min(max(from, 0), units.count), min(max(to, 0), units.count))
        guard from < to, let start = AttributedString.Index(units.index(units.startIndex, offsetBy: from), within: self),
              let end = AttributedString.Index(units.index(units.startIndex, offsetBy: to), within: self) else { return }
        change(&self[start..<end])
    }
}

private func rich(_ block: Block, _ size: CGFloat, project: String) -> AttributedString {
    var out = AttributedString(block.text)
    let units = block.text.utf16
    for span in block.spans {
        out.style(span.start, span.end, of: block.text) { part in
            var font = Font.system(size: size, weight: span.style.contains("b") ? .semibold : .regular)
            if span.style.contains("c") {
                font = .system(size: size * 0.9, design: .monospaced)
                part.backgroundColor = .active
            }
            if span.style.contains("i") { font = font.italic() }
            if !span.style.isEmpty { part.font = font }
            if span.style.contains("s") { part.strikethroughStyle = .single }
            let said = String(units.dropFirst(span.start).prefix(max(0, span.end - span.start))) ?? ""
            if let link = span.link, let file = fileLinked(link, project: project) {
                part.link = inner("file", file, "")
                part.foregroundColor = .accent
            } else if let link = span.link {
                part.link = inner("follow", link, said)
                part.foregroundColor = .accent
            } else if span.style.contains("c"), let file = fileNamed(said, project: project) {
                part.link = inner("file", file, "")
                part.foregroundColor = .accent
            }
        }
    }
    return out
}

/// Links come back to us, and are looked at before anything is opened.
private func inner(_ kind: String, _ to: String, _ said: String) -> URL? {
    var url = URLComponents()
    (url.scheme, url.host) = ("tive-inner", kind)
    url.queryItems = [URLQueryItem(name: "to", value: to), URLQueryItem(name: "said", value: said)]
    return url.url
}

/// Follows what is tapped in a chat.
struct Following: ViewModifier {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav

    func body(content: Content) -> some View {
        content.environment(\.openURL, OpenURLAction { url in
            let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems
            let to = items?.first?.value ?? ""
            switch url.host() {
            case "file" where url.scheme == "tive-inner": if !store.look(to) && !store.openByPlugin(to) { store.readFile(to); nav.show(.files) }
            case "follow" where url.scheme == "tive-inner": store.follow(to, said: items?.last?.value ?? "")
            default: break
            }
            return .handled
        })
    }
}

func coloured(_ text: String, _ tokens: [Span]) -> AttributedString {
    var out = AttributedString(text)
    for token in tokens {
        guard let color = inks[token.style] else { continue }
        out.style(token.start, token.end, of: text) { $0.foregroundColor = color }
    }
    return out
}

private let inks: [String: Color] = {
    func ink(_ hue: Double, _ saturation: Double, _ less: Double = 0) -> Color {
        func hsl(_ light: Double) -> Color {
            let chroma = saturation * min(light, 1 - light), bright = light + chroma
            return Color(hue: hue / 360, saturation: bright == 0 ? 0 : 2 * (1 - light / bright), brightness: bright)
        }
        return Color(hsl(0.74 - less), hsl(0.40 - less))
    }
    return ["k": ink(317, 0.62), "t": ink(180, 0.48, 0.04), "f": ink(216, 0.72), "s": ink(18, 0.68), "n": ink(43, 0.62, 0.04), "c": .faint]
}()

struct BlockView: View {
    @Environment(Store.self) private var store
    @ScaledMetric(relativeTo: .body) private var scale = 1.0
    let block: Block
    /// The message it is in.
    var of = ""

    private func text(_ block: Block, _ size: CGFloat, _ color: Color = .ink, _ weight: Font.Weight = .regular) -> some View {
        Text(rich(block, size * scale, project: store.meta.cwd ?? "")).type(size, color, weight).tint(.accent).lineSpacing(size * 0.3)
            .fixedSize(horizontal: false, vertical: true).modifier(Fresh(length: block.text.count))
    }

    var body: some View {
        switch block.kind {
        case "p": text(block, 16)
        case "h": text(block, [23, 20, 18, 16][min(max(block.level, 1), 4) - 1], .ink, .semibold).padding(.top, 6).accessibilityAddTraits(.isHeader)
        case "item":
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(block.marker).type(16, .soft).frame(minWidth: 16, alignment: .leading)
                text(block, 16)
            }.padding(.leading, CGFloat(block.depth) * 18)
        case "quote":
            text(block, 16, .soft).padding(.leading, 15).overlay(alignment: .leading) { Capsule().fill(Color.active).frame(width: 3) }
        case "code":
            Card {
                HStack {
                    Text(block.language.isEmpty ? "code" : block.language).type(12, .faint)
                    Spacer()
                    RoundButton("copy", "Copy code", size: 36, glyph: 15, color: .faint) { store.copy(block.text) }
                }.padding(.leading, 14).padding(.trailing, 4)
                ScrollView(.horizontal, showsIndicators: false) {
                    Text(coloured(block.text.trimmingCharacters(in: .newlines), block.tokens)).type(13, mono: true).lineSpacing(4)
                        .fixedSize().padding([.horizontal, .bottom], 14)
                }
            }
        case "table": Card { ScrollView(.horizontal, showsIndicators: false) { table } }
        case "picture": Picture(file: block.file, about: block.text)
        case "sound": Song(of: of, path: block.path, about: block.text)
        case "rule": Rule().padding(.vertical, 6)
        default: EmptyView()
        }
    }

    private var table: some View {
        Grid(alignment: .topLeading, horizontalSpacing: 0, verticalSpacing: 0) {
            ForEach(block.rows.indices, id: \.self) { ix in
                if ix > 0 { Rule().gridCellUnsizedAxes(.horizontal) }
                GridRow {
                    ForEach(block.rows[ix].indices, id: \.self) { column in
                        let most = min(max(CGFloat(block.rows.map { $0.count > column ? $0[column].text.count : 0 }.max() ?? 0) * 8 + 26, 60), 220)
                        text(block.rows[ix][column], 14, .ink, ix == 0 ? .semibold : .regular).padding(.horizontal, 13).padding(.vertical, 9)
                            .frame(width: most * scale, alignment: .leading)
                    }
                }
            }
        }
    }
}

struct Picture: View {
    @Environment(Store.self) private var store
    let file: Attached, about: String
    @State private var image: UIImage?
    /// Gone, or damaged.
    @State private var isMissing = false
    /// Or a row that comes back would first be as high as without it.
    nonisolated(unsafe) private static let known = NSCache<NSString, UIImage>()

    init(file: Attached, about: String = "") {
        self.file = file
        self.about = about
        _image = State(initialValue: Self.known.object(forKey: file.blob as NSString))
    }

    var body: some View {
        if isMissing || file.isText || !file.mime.hasPrefix("image") {
            HStack(spacing: 8) {
                FileIcon(file.name, 16)
                Text(file.name).type(14, .soft).lineLimit(1)
            }.padding(.horizontal, 12).padding(.vertical, 9).lit(.card, 14)
        } else {
            let data = file.data.isEmpty ? store.pictures[file.blob] : file.data
            Group {
                if let image {
                    let scale = min(280 / image.size.width, 340 / image.size.height, 1)
                    Image(uiImage: image).resizable().frame(width: image.size.width * scale, height: image.size.height * scale)
                        .clipShape(RoundedRectangle(cornerRadius: 18)).tap(about.isEmpty ? "Picture" : about, shrink: 0.98) { look() }
                } else {
                    RoundedRectangle(cornerRadius: 18).fill(Color.raised).frame(width: 200, height: 140)
                }
            }.task(id: data?.count) {
                if image != nil { return }
                guard let data else { return store.picture(file.blob) }
                image = await decode(data)
                isMissing = image == nil && !Task.isCancelled
                if let image, !file.blob.isEmpty { Self.known.setObject(image, forKey: file.blob as NSString) }
            }
        }
    }
}

extension Picture {
    private func look() {
        if file.blob.isEmpty { return }
        // One that an agent named is a file of the computer; the others are only in the chat.
        let parts = file.blob.split(separator: "/", maxSplits: 2, omittingEmptySubsequences: false)
        let thing = parts.count == 3 && parts[0] == "picture" ? store.thing(String(parts[2])) : Thing(blob: file.blob, called: file.name.isEmpty ? "Picture.png" : file.name)
        store.viewing = Viewing(all: [thing], at: 0)
    }
}

/// No larger than it is shown: a screenshot is some 10 MB as it is.
func decode(_ data: String, most: CGFloat = 1000) async -> UIImage? {
    await Task.detached {
        guard let bytes = Data(base64Encoded: data, options: .ignoreUnknownCharacters) else { return nil }
        return shrunk(bytes, most: most)
    }.value
}

/// Turned the way it was held as well.
func shrunk(_ bytes: Data, most: CGFloat) -> UIImage? {
    let options = [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true, kCGImageSourceThumbnailMaxPixelSize: most] as CFDictionary
    guard let source = CGImageSourceCreateWithData(bytes as CFData, nil), let image = CGImageSourceCreateThumbnailAtIndex(source, 0, options) else { return nil }
    return UIImage(cgImage: image)
}
