import SwiftUI

struct ToolsPage: View {
    @Environment(Navigator.self) private var nav

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                RoundButton("back", "Back to the chat", size: 44, onTap: nav.leave)
                MarkTabs(all: Tool.allCases, chosen: nav.tool.id, icon: \.icon, name: \.title) { one in withAnimation(nav.still ? nil : .glide) { nav.tool = one } }
                Spacer()
            }.padding(.horizontal, 6)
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

/// Tabs that are only a mark, except for the chosen one, which says its name.
struct MarkTabs<Tab: Identifiable>: View {
    let all: [Tab], chosen: Tab.ID?, icon: (Tab) -> String, name: (Tab) -> String
    var faint: (Tab) -> Bool = { _ in false }
    let onChoose: (Tab) -> Void
    @Namespace private var room

    var body: some View {
        HStack(spacing: 2) {
            ForEach(all) { one in
                let on = one.id == chosen
                HStack(spacing: 7) {
                    Icon(icon(one), 18, on ? .ink : faint(one) ? .faint : .muted)
                    if on { Text(name(one)).type(14.5, .ink, .medium).lineLimit(1).fixedSize() }
                }.padding(.horizontal, on ? 12 : 13).frame(height: 34)
                    .background { if on { Pane(lit: .row, corner: 11).matchedGeometryEffect(id: "chosen", in: room) } }
                    // Touched over more than is drawn.
                    .frame(height: 46).tap(name(one)) { onChoose(one) }.accessibilityAddTraits(on ? .isSelected : [])
            }
        }.animation(.glide, value: chosen)
    }
}

/// Several things open in one tool, and a button for another.
struct TabStrip<Tab: Identifiable>: View {
    let all: [Tab], chosen: Tab.ID?, name: (Tab) -> String, closing: String
    let onChoose: (Tab) -> Void, onClose: (Tab) -> Void, onNew: () -> Void
    @Namespace private var room

    var body: some View {
        HStack(spacing: 0) {
            // The button stays beside the last tab until there are too many.
            ViewThatFits(in: .horizontal) {
                tabs
                ScrollViewReader { reader in
                    ScrollView(.horizontal, showsIndicators: false) { tabs }
                        .onChange(of: chosen, initial: true) { if let chosen { withAnimation(.glide) { reader.scrollTo(chosen) } } }
                }
            }.animation(.glide, value: all.map(\.id)).animation(.glide, value: chosen)
            Icon("plus", 16, .soft).frame(width: 44, height: 40).tap("New tab", shrink: 0.9, onTap: onNew)
        }.frame(height: 40)
    }

    private var tabs: some View {
        HStack(spacing: 0) {
            ForEach(all) { one in
                let isChosen = one.id == chosen
                HStack(spacing: 0) {
                    Text(name(one)).type(13, isChosen ? .ink : .muted, .medium).lineLimit(1).frame(maxWidth: 140).fixedSize()
                    if isChosen { Icon("close", 10, .muted).frame(width: 30, height: 30).tap(closing) { onClose(one) } }
                }.padding(.leading, 12).padding(.trailing, isChosen ? 2 : 12).frame(height: 30)
                    .background { if isChosen { Pane(lit: .quiet, corner: 10).matchedGeometryEffect(id: "chosen", in: room) } }
                    .frame(height: 40).tap { onChoose(one) }.id(one.id)
            }
        }.padding(.horizontal, 12)
    }
}
