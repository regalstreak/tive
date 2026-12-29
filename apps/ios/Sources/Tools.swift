import SwiftUI

struct ToolsPage: View {
    @Environment(Navigator.self) private var nav

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                RoundButton("back", "Back to the chat", size: 44, onTap: nav.leave)
                MarkTabs(all: Tool.allCases, chosen: nav.tool.id, icon: \.icon, name: \.title, onHold: { nav.sheet = .open }) { one in withAnimation(nav.still ? nil : .glide) { nav.tool = one } }
                Spacer(minLength: 0)
                OpenCount()
            }.padding(.horizontal, 6)
            Group {
                switch nav.tool {
                case .changes: ChangesPage()
                case .files: FilesPage()
                case .browser: WebPage()
                case .terminal: TerminalPage()
                case .plugins: ViewsPage()
                }
            }.frame(maxWidth: .infinity, maxHeight: .infinity).transition(.opacity)
        }
    }
}

/// Tabs that are only a mark, except for the chosen one, which says its name.
struct MarkTabs<Tab: Identifiable>: View {
    let all: [Tab], chosen: Tab.ID?, icon: (Tab) -> String, name: (Tab) -> String
    var faint: (Tab) -> Bool = { _ in false }
    var onHold: (() -> Void)?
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
                    .frame(height: 46).tap(name(one), onHold: onHold) { onChoose(one) }.accessibilityAddTraits(on ? .isSelected : [])
            }
        }.animation(.glide, value: chosen)
    }
}

/// What there is to choose from within one tool: things that are open, which can be closed, and a button for another. Only words, as the tool itself is chosen among tabs with a mark.
struct TabStrip<Tab: Identifiable>: View {
    let all: [Tab], chosen: Tab.ID?, name: (Tab) -> String
    var closing: String?
    let onChoose: (Tab) -> Void
    var onClose: (Tab) -> Void = { _ in }
    var onNew: (() -> Void)?
    @Namespace private var room
    @Namespace private var scrolled

    var body: some View {
        HStack(spacing: 0) {
            // The button stays beside the last tab until there are too many.
            ViewThatFits(in: .horizontal) {
                tabs(room)
                ScrollViewReader { reader in
                    ScrollView(.horizontal, showsIndicators: false) { tabs(scrolled) }
                        .task(id: chosen) {
                            // One that is new has no place yet when it is chosen.
                            try? await Task.sleep(for: .milliseconds(60))
                            if let chosen, !Task.isCancelled { withAnimation(.glide) { reader.scrollTo(chosen, anchor: .center) } }
                        }
                }
            }.animation(.glide, value: all.map(\.id)).animation(.glide, value: chosen)
            if let onNew { Icon("plus", 16, .soft).frame(width: 44, height: 40).tap("New tab", shrink: 0.9, onTap: onNew) }
        }.frame(height: 40)
    }

    private func tabs(_ room: Namespace.ID) -> some View {
        HStack(spacing: 2) {
            ForEach(all) { one in
                let isChosen = one.id == chosen, closes = isChosen && closing != nil
                HStack(spacing: 0) {
                    Text(name(one)).type(13, isChosen ? .ink : .muted, .medium).lineLimit(1).frame(maxWidth: 140).fixedSize()
                    if closes, let closing { Icon("close", 10, .muted).frame(width: 30, height: 30).tap(closing) { onClose(one) } }
                }.padding(.leading, 12).padding(.trailing, closes ? 2 : 12).frame(height: 30)
                    .background { if isChosen { Pane(lit: .row, corner: 10).matchedGeometryEffect(id: "chosen", in: room) } }
                    .frame(height: 40).tap { onChoose(one) }.id(one.id).accessibilityAddTraits(isChosen ? .isSelected : [])
            }
        }.padding(.horizontal, 12)
    }
}
