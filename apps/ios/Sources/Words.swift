import Foundation

private let preamble = [
    "hey", "hi", "ok", "okay", "cool", "so", "please", "pls", "can you", "can u", "can we", "could you", "could we",
    "lets", "let's", "i want to", "i want you to", "i need to", "we need to", "help me",
]

/// "hey can you please fix the tests" is about fixing the tests, as in the other apps.
func tidyTitle(_ title: String) -> String {
    for scheme in ["https://", "http://"] where title.hasPrefix(scheme) {
        let link = String(title.dropFirst(scheme.count))
        return link.hasPrefix("www.") ? String(link.dropFirst(4)) : link
    }
    let whole = title.trimmingCharacters(in: .whitespaces)
    var rest = Substring(whole)
    while let words = preamble.first(where: { words in
        guard rest.lowercased().hasPrefix(words), let next = rest.dropFirst(words.count).first else { return false }
        return next == " " || next == ","
    }) {
        rest = rest.dropFirst(words.count).drop { $0 == " " || $0 == "," }
    }
    if rest.split(separator: " ").count < 2 { rest = Substring(whole) }
    return rest.prefix(1).uppercased() + rest.dropFirst()
}

/// Folders that tools make for one-off chats belong together.
func projectName(_ path: String) -> String {
    if path.isEmpty || path.contains("/.") { return "Scratch" }
    // Also as Windows writes them.
    return path.split { $0 == "/" || $0 == "\\" }.last.map(String.init) ?? path
}

func shortPath(_ path: String) -> String {
    path.replacing(/^\/(Users|home)\/[^\/]+/, with: "~", maxReplacements: 1)
}

func fileName(_ path: String) -> String { path.split(separator: "/").last.map(String.init) ?? path }

func folderName(_ path: String) -> String { path.split(separator: "/").dropLast().joined(separator: "/") }

func ago(_ mtime: Double) -> String {
    let minutes = Int((Date.now.timeIntervalSince1970 * 1000 - mtime) / 60_000)
    switch minutes {
    case ...0: return "now"
    case ..<60: return "\(minutes)m"
    case ..<1440: return "\(minutes / 60)h"
    case ..<10080: return "\(minutes / 1440)d"
    default: return "\(minutes / 10080)w"
    }
}

func megabytes(_ bytes: Int) -> String {
    switch bytes {
    case ..<1_000: "\(bytes) bytes"
    case ..<1_000_000: "\(bytes / 1_000) KB"
    default: String(format: "%.1f MB", Double(bytes) / 1_000_000)
    }
}

/// Only what can be seen, in the order it is in. For names that others chose.
func plain(_ text: String, _ most: Int = 80) -> String {
    let hidden: Set<Unicode.GeneralCategory> = [.control, .format, .lineSeparator, .paragraphSeparator, .privateUse]
    let line = text.replacing(/[\r\n\t]+/, with: " ")
    var seen = String.UnicodeScalarView()
    seen.append(contentsOf: line.unicodeScalars.filter { !hidden.contains($0.properties.generalCategory) })
    let clean = String(seen).trimmingCharacters(in: .whitespaces)
    return clean.count <= most ? clean : clean.prefix(most) + "…"
}

/// `https://a.example` is `a.example`, but what is not encrypted says so.
func siteName(_ origin: String) -> String {
    let name = plain(origin.hasPrefix("https://") ? String(origin.dropFirst(8)) : origin, 300)
    return name.isEmpty ? "A website" : name
}

/// An address of the web, and whose it is.
struct WebLink {
    let url: URL, host: String, isPlain: Bool

    /// None for whatever a browser would not open, or could read differently.
    init?(_ link: String) {
        if link.unicodeScalars.contains(where: { $0.properties.isWhitespace || $0.properties.generalCategory == .control }) { return nil }
        guard let match = link.wholeMatch(of: /(?i)(https?):\/\/([^\/?#\\]+)([\/?#].*)?/), let url = URL(string: link),
              let host = url.host(percentEncoded: false), !host.isEmpty else { return nil }
        let authority = String(match.2)
        let typed = (authority.components(separatedBy: "@").last ?? authority).replacing(/:\d*$/, with: "")
        self.url = url
        self.host = (url.host() ?? host).lowercased()
        // Letters of other alphabets can look like ours.
        isPlain = !authority.contains("@") && self.host == typed.lowercased()
    }

    /// Nobody reading the text of a link would expect it to lead elsewhere: it is that address, or none at all.
    func isSaid(by text: String) -> Bool {
        guard isPlain else { return false }
        if !text.contains(/(?i):\/\/|^www\.|[^\s.]\.\p{L}{2,}|@/) { return true }
        func bare(_ address: String) -> String {
            var rest = address.components(separatedBy: "://").last ?? address
            if rest.hasPrefix("www.") { rest = String(rest.dropFirst(4)) }
            if rest.hasSuffix("/") { rest = String(rest.dropLast()) }
            let end = rest.firstIndex { "/?#".contains($0) } ?? rest.endIndex
            return rest[..<end].lowercased() + rest[end...]
        }
        let parts = text.components(separatedBy: "://")
        let same = parts.count < 2 || parts[0].lowercased() == url.scheme?.lowercased()
        return same && bare(text) == bare(url.absoluteString)
    }
}

/// An answer that says no, in the words of whichever agent asked.
func refuses(_ answer: String) -> Bool {
    answer.trimmingCharacters(in: .whitespaces).prefixMatch(of: /(?i)(no|deny|don.?t|do not|reject|decline|cancel|abort|never)\b/) != nil
}

private let kinds = Set((
    "md txt pdf csv tsv json jsonl toml yaml yml xml html css scss js jsx mjs ts tsx rs py rb go java kt kts swift c h cc cpp hpp sh sql lock log "
        + "png jpg jpeg gif webp svg ico bmp tiff heic avif mp3 wav m4a flac ogg mp4 mov m4v webm mkv zip gz tgz tar apk aab dmg ipa ttf otf docx xlsx pptx "
        + "sqlite sqlite3 db"
).split(separator: " ").map(String.init))

/// The file that a piece of code names, if it looks like one: in the project, or anywhere by its whole path.
func fileNamed(_ code: String, project: String) -> String? {
    guard let match = code.wholeMatch(of: /(?:[A-Za-z]:\\)?[^\s`'"<>|*?:]*[^\s`'"<>|*?:\/]\.([A-Za-z0-9]{1,8})(:\d+(:\d+)?)?/),
          kinds.contains(match.1.lowercased()) else { return nil }
    var path = code.replacing(/:\d+(:\d+)?$/, with: "")
    for front in [project + "/", "./"] where path.hasPrefix(front) { path = String(path.dropFirst(front.count)) }
    if path.hasPrefix("//") || path.split(separator: "/").contains("..") { return nil }
    return path
}

/// The file that a link of an answer leads to, if it is one of the computer and not of the web.
func fileLinked(_ link: String, project: String) -> String? {
    var path = link.hasPrefix("file://") ? String(link.dropFirst(7)) : link
    if path.contains("://") || path.hasPrefix("#") || path.hasPrefix("mailto:") { return nil }
    path = String(path.split(separator: "#", omittingEmptySubsequences: false)[0])
    return fileNamed(path.removingPercentEncoding?.replacing(" ", with: "\u{1}") ?? path, project: project)?.replacing("\u{1}", with: " ")
}

/// Whether a path says itself where it is, wherever the project may be.
func isWhole(_ path: String) -> Bool { path.hasPrefix("/") || path.hasPrefix("~/") || path.prefixMatch(of: /[A-Za-z]:[\\\/]/) != nil }

/// As in the other apps: a port, an address, or else something to search for.
func address(_ typed: String) -> String? {
    let text = typed.trimmingCharacters(in: .whitespacesAndNewlines)
    if text.isEmpty { return nil }
    if let port = Int(text), (1...65535).contains(port) { return "http://localhost:\(port)" }
    if text.contains("://") { return text.hasPrefix("http://") || text.hasPrefix("https://") ? text : nil }
    let host = String(text.prefix { !"/:?".contains($0) })
    if host == "localhost" || host.hasSuffix(".local") || host.wholeMatch(of: /\d+(\.\d+){3}/) != nil { return "http://" + text }
    if host.contains("."), !text.contains(where: \.isWhitespace), !host.hasSuffix(".") { return "https://" + text }
    var search = URLComponents(string: "https://duckduckgo.com/")!
    search.queryItems = [URLQueryItem(name: "q", value: text)]
    return search.string
}
