import CoreText
import SwiftUI

/// The colors of terminals.
struct Look: Identifiable, Equatable {
    let name: String, background: UInt32, foreground: UInt32, cursor: UInt32, selection: UInt32, ansi: [UInt32]
    var id: String { name }
    /// As good as the core needs to know it.
    var isDark: Bool { (background >> 16 & 255) * 299 + (background >> 8 & 255) * 587 + (background & 255) * 114 < 118_000 }

    init?(_ j: J) {
        func color(_ j: J) -> UInt32 { UInt32(clamping: j.int) }
        ansi = j["ansi"].list.map(color)
        guard ansi.count == 16 else { return nil }
        name = j["name"].str; background = color(j["background"]); foreground = color(j["foreground"]); cursor = color(j["cursor"]); selection = color(j["selection"])
    }
}

/// Fonts that were brought, which are files here.
let fontFolder: URL = {
    let folder = URL.applicationSupportDirectory.appending(path: "Fonts")
    try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    for file in (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? [] { CTFontManagerRegisterFontsForURL(file as CFURL, .process, nil) }
    return folder
}()

/// The name that a font calls itself, by its file.
private func fontName(_ file: URL) -> String? {
    let all = CTFontManagerCreateFontDescriptorsFromURL(file as CFURL) as? [CTFontDescriptor]
    return all?.first.flatMap { CTFontDescriptorCopyAttribute($0, kCTFontNameAttribute) as? String }
}

func terminalFont(_ name: String, _ size: CGFloat) -> UIFont {
    _ = fontFolder
    return (name.isEmpty ? nil : UIFont(name: name, size: size)) ?? .monospacedSystemFont(ofSize: size, weight: .regular)
}

/// What the text of terminals looks like on this phone, and what it is written with.
struct TerminalTextSheet: View {
    @Environment(Store.self) private var store
    @Environment(\.colorScheme) private var scheme
    @State private var brought: [URL] = []
    @State private var bringing = false

    var body: some View {
        @Bindable var prefs = store.prefs
        let look = scheme == .dark ? store.lookDark : store.lookLight
        ScrollView {
            VStack(spacing: 0) {
                SheetTitle("Text in terminals")
                // As it will be.
                HStack(alignment: .bottom, spacing: 0) {
                    Text("$ cargo test\nrunning 12 tests\n0O 1lI {} => ok ").font(Font(terminalFont(prefs.terminalFont, prefs.terminalText))).lineSpacing(prefs.terminalText * (prefs.terminalLine - 1.2))
                        .foregroundStyle(look.map { Color($0.foreground) } ?? .ink)
                    let shape = prefs.terminalCursor
                    TimelineView(.periodic(from: .now, by: 0.56)) { time in
                        Rectangle().fill(look.map { Color($0.cursor) } ?? .accent)
                            .frame(width: shape == "beam" ? 2 : prefs.terminalText * 0.6, height: shape == "line" ? 2 : prefs.terminalText * 1.3)
                            .opacity(prefs.terminalBlinks && Int(time.date.timeIntervalSinceReferenceDate / 0.56) % 2 == 0 ? 0 : 1)
                    }
                    Spacer()
                }.padding(14).background(look.map { Color($0.background) } ?? .code, in: RoundedRectangle(cornerRadius: 14, style: .continuous)).padding(6)
                step("Size", prefs.terminalText.formatted(), 7, 24, 0.5, $prefs.terminalText)
                step("Between lines", String(format: "%.2f", prefs.terminalLine), 1, 2, 0.06, $prefs.terminalLine)
                VStack(alignment: .leading, spacing: 8) {
                    Text("Cursor").type(16)
                    let shapes = ["", "block", "beam", "line"]
                    Choices(names: ["As it asks", "Block", "Beam", "Line"], chosen: shapes.firstIndex(of: prefs.terminalCursor) ?? 0) { prefs.terminalCursor = shapes[$0] }
                }.frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 14).padding(.vertical, 8)
                Toggle(isOn: $prefs.terminalBlinks) { Text("The cursor blinks").type(16) }.tint(.accent).padding(.horizontal, 14).frame(minHeight: 52)
                ForEach([("", "The usual one"), ("Menlo-Regular", "Menlo"), ("CourierNewPSMT", "Courier New")], id: \.0) { id, name in
                    Option(name, chosen: prefs.terminalFont == id) { prefs.terminalFont = id }
                }
                ForEach(brought, id: \.self) { file in
                    let name = fontName(file) ?? ""
                    HStack(spacing: 0) {
                        Option(file.deletingPathExtension().lastPathComponent, chosen: prefs.terminalFont == name) { prefs.terminalFont = name }
                        RoundButton("trash", "Remove \(name)", size: 36, glyph: 15, color: .faint) {
                            CTFontManagerUnregisterFontsForURL(file as CFURL, .process, nil)
                            try? FileManager.default.removeItem(at: file)
                            if prefs.terminalFont == name { prefs.terminalFont = "" }
                            list()
                        }
                    }
                }
                Option("Bring a font", "A .ttf or .otf file, best one whose letters are all as wide", icon: "plus") { bringing = true }
            }.padding(.horizontal, 8).padding(.top, 24)
        }
        .presentationDragIndicator(.visible).modifier(SheetBack()).onAppear(perform: list)
        .fileImporter(isPresented: $bringing, allowedContentTypes: [.font]) { result in if let file = try? result.get() { bring(file) } }
    }

    private func list() { brought = ((try? FileManager.default.contentsOfDirectory(at: fontFolder, includingPropertiesForKeys: nil)) ?? []).sorted { $0.path < $1.path } }

    /// Keeps a copy of a font file, if it is one.
    private func bring(_ file: URL) {
        let opened = file.startAccessingSecurityScopedResource()
        defer { if opened { file.stopAccessingSecurityScopedResource() } }
        let copy = fontFolder.appending(path: file.lastPathComponent)
        try? FileManager.default.removeItem(at: copy)
        guard (try? FileManager.default.copyItem(at: file, to: copy)) != nil, let name = fontName(copy), CTFontManagerRegisterFontsForURL(copy as CFURL, .process, nil) || UIFont(name: name, size: 12) != nil else {
            try? FileManager.default.removeItem(at: copy)
            store.toast = "That is no font that a phone can read"
            return
        }
        store.prefs.terminalFont = name
        list()
    }

    private func step(_ title: String, _ value: String, _ least: Double, _ most: Double, _ by: Double, _ to: Binding<Double>) -> some View {
        HStack(spacing: 0) {
            Text(title).type(16).frame(maxWidth: .infinity, alignment: .leading)
            RoundButton("minimize", "\(title), less", size: 36, glyph: 15, lit: .quiet) { to.wrappedValue = max(to.wrappedValue - by, least) }
            Text(value).type(15, .soft).frame(minWidth: 42)
            RoundButton("plus", "\(title), more", size: 36, glyph: 15, lit: .quiet) { to.wrappedValue = min(to.wrappedValue + by, most) }
        }.padding(.leading, 14).frame(minHeight: 52)
    }
}

/// Colors for terminals. They are the same on all devices.
struct LooksSheet: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    let dark: Bool
    @State private var query = ""
    @State private var bringing = false

    var body: some View {
        let used = dark ? store.lookDark : store.lookLight
        VStack(spacing: 0) {
            SheetTitle(dark ? "Terminal in the dark" : "Terminal in the light")
            Search(query: $query, hint: "Search themes").padding(6)
            if let all = store.looks {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        if query.isEmpty { Option("Bring a theme", "A file of Ghostty, iTerm or VS Code", icon: "plus") { bringing = true } }
                        if query.isEmpty { Option("Tive", "The usual colours", chosen: used == nil) { use(nil) } }
                        ForEach(all.filter { $0.isDark == dark && (query.isEmpty || $0.name.localizedCaseInsensitiveContains(query)) }) { look in
                            HStack(spacing: 13) {
                                HStack(spacing: 4) { ForEach(1..<7, id: \.self) { Circle().fill(Color(look.ansi[$0])).frame(width: 9, height: 9) } }
                                    .padding(.horizontal, 9).padding(.vertical, 10).background(Color(look.background), in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                                Text(look.name).type(16).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                                if used?.name == look.name { Icon("check", 20, .accent) }
                            }.padding(.horizontal, 14).padding(.vertical, 8).press { use(look.name) }
                        }
                    }
                }.scrollDismissesKeyboard(.immediately)
            } else { Working().padding(32); Spacer() }
        }.padding(.horizontal, 8).padding(.top, 24).presentationDragIndicator(.visible).modifier(SheetBack()).task { store.request("looks") }
            .fileImporter(isPresented: $bringing, allowedContentTypes: [.item]) { result in
                guard let file = try? result.get() else { return }
                let opened = file.startAccessingSecurityScopedResource()
                defer { if opened { file.stopAccessingSecurityScopedResource() } }
                guard let text = try? String(contentsOf: file, encoding: .utf8), text.utf8.count < 512 * 1024 else { store.toast = "That is no theme"; return }
                store.request("look_import", ["name": file.lastPathComponent, "text": text])
            }
    }

    private func use(_ name: String?) {
        store.request("look_use", ["name": name, "dark": dark])
        dismiss()
    }
}
