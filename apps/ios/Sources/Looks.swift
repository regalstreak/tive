import SwiftUI

/// The colors of terminals.
struct Look: Identifiable, Equatable {
    let name: String, background: UInt32, foreground: UInt32, cursor: UInt32, ansi: [UInt32]
    var id: String { name }
    /// As good as the core needs to know it.
    var isDark: Bool { (background >> 16 & 255) * 299 + (background >> 8 & 255) * 587 + (background & 255) * 114 < 118_000 }

    init?(_ j: J) {
        func color(_ j: J) -> UInt32 { UInt32(clamping: j.int) }
        ansi = j["ansi"].list.map(color)
        guard ansi.count == 16 else { return nil }
        name = j["name"].str; background = color(j["background"]); foreground = color(j["foreground"]); cursor = color(j["cursor"])
    }
}

/// Colors for terminals. They are the same on all devices.
struct LooksSheet: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    let dark: Bool
    @State private var query = ""

    var body: some View {
        let used = dark ? store.lookDark : store.lookLight
        VStack(spacing: 0) {
            SheetTitle(dark ? "Terminal in the dark" : "Terminal in the light")
            Search(query: $query, hint: "Search themes").padding(6)
            if let all = store.looks {
                ScrollView {
                    LazyVStack(spacing: 0) {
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
    }

    private func use(_ name: String?) {
        store.request("look_use", ["name": name, "dark": dark])
        dismiss()
    }
}
