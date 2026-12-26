import SwiftUI

struct ToolsPage: View {
    @Environment(Navigator.self) private var nav
    @Namespace private var room

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 3) {
                RoundButton("back", "Back to the chat", size: 44, onTap: nav.leave)
                ForEach(Tool.allCases) { one in
                    let chosen = one == nav.tool
                    HStack(spacing: 7) {
                        Icon(one.icon, 18, chosen ? .ink : .muted)
                        if chosen { Text(one.title).type(15, .ink, .medium).lineLimit(1).fixedSize() }
                    }.padding(.horizontal, 13).frame(height: 38)
                        .background { if chosen { RoundedRectangle(cornerRadius: 12).fill(Color.active).matchedGeometryEffect(id: "chosen", in: room) } }
                        .tap(one.title) { withAnimation(nav.still ? nil : .glide) { nav.tool = one } }.accessibilityAddTraits(chosen ? .isSelected : [])
                }
                Spacer()
            }.padding(EdgeInsets(top: 6, leading: 6, bottom: 8, trailing: 10))
            Group {
                switch nav.tool {
                case .changes: ChangesPage()
                case .files: FilesPage()
                case .browser: WebPage()
                case .terminal: TerminalPage()
                }
            }.frame(maxWidth: .infinity, maxHeight: .infinity).transition(.opacity)
        }
    }
}

/// Several things open in one tool, and a button for another.
struct TabStrip<Tab: Identifiable>: View {
    let all: [Tab], chosen: Tab.ID?, name: (Tab) -> String, closing: String
    let onChoose: (Tab) -> Void, onClose: (Tab) -> Void, onNew: () -> Void

    var body: some View {
        HStack(spacing: 0) {
            ScrollViewReader { reader in
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 4) {
                        ForEach(all) { one in
                            let isChosen = one.id == chosen
                            HStack(spacing: 0) {
                                Text(name(one)).type(14, isChosen ? .ink : .muted, .medium).lineLimit(1).frame(maxWidth: 130).fixedSize()
                                if isChosen { RoundButton("close", closing, size: 32, glyph: 12, color: .faint) { onClose(one) } }
                            }.padding(.leading, 12).padding(.trailing, isChosen ? 2 : 12).frame(height: 34)
                                .background(isChosen ? Color.active : .clear, in: RoundedRectangle(cornerRadius: 11)).frame(height: 44).tap { onChoose(one) }.id(one.id)
                        }
                    }
                }.onChange(of: chosen, initial: true) { if let chosen { withAnimation(.glide) { reader.scrollTo(chosen) } } }
            }.animation(.glide, value: all.map(\.id)).animation(.glide, value: chosen)
            RoundButton("plus", "New tab", size: 36, glyph: 17, onTap: onNew)
        }
    }
}
