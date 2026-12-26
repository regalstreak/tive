import SwiftUI

/// A page that an agent has open on the computer, as it is right now. A finger there does what it does here.
struct LiveSheet: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    @Environment(\.displayScale) private var scale
    let id: String
    @State private var room = CGSize.zero
    @State private var last = CGSize.zero
    @State private var typed = ""

    private var page: LivePage? { store.pages.first { $0.id == id } }

    var body: some View {
        let sight = store.sight.flatMap { $0.page == id ? $0 : nil }
        VStack(spacing: 8) {
            HStack(spacing: 0) {
                if page?.back == true { RoundButton("back", "Back") { go("back") } }
                VStack(alignment: .leading, spacing: 1) {
                    Text(page.map { $0.title.isEmpty ? "Page" : $0.title } ?? "Page").type(16).lineLimit(1)
                    Text(page?.problem ?? (page?.address ?? "").replacing(/^\w+:\/\//, with: "")).type(13, .muted).lineLimit(1)
                }.frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 8)
                if page?.loading == true { Working().padding(.trailing, 10) }
                RoundButton("reload", "Reload") { go("reload") }
            }
            ZStack {
                if let sight { Image(uiImage: sight.image).resizable().accessibilityLabel(page?.title ?? "Page") } else { Working() }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity).clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
            .onGeometryChange(for: CGSize.self) { $0.size } action: { room = $0 }
            .contentShape(Rectangle())
            .onTapGesture { at in ["move", "down", "up"].forEach { hand($0, at) } }
            .highPriorityGesture(DragGesture(minimumDistance: 8).onChanged { drag in
                let by = CGSize(width: drag.translation.width - last.width, height: drag.translation.height - last.height)
                last = drag.translation
                hand("scroll", drag.location, ["dx": -by.width, "dy": -by.height])
            }.onEnded { _ in last = .zero })
            HStack(spacing: 6) {
                Field(value: $typed, hint: "Type into the page").textInputAutocapitalization(.never).autocorrectionDisabled()
                RoundButton("send", "Type it", size: 44) {
                    tell("page_input", typed.isEmpty ? ["do": "key", "key": "enter"] : ["do": "text", "text": typed])
                    typed = ""
                }
            }
        }
        .padding(.horizontal, 10).padding(.top, 24).padding(.bottom, 8).presentationDragIndicator(.visible).modifier(SheetBack())
        .onChange(of: [room.width, room.height, store.connected ? 1 : 0], initial: true) {
            guard room.width > 0, store.connected else { return }
            tell("page_view", ["width": Int(room.width), "height": Int(room.height), "scale": min(scale, 2), "phone": true, "quality": 60])
        }
        // The next picture comes once this one is on the screen.
        .onChange(of: sight.map { ObjectIdentifier($0.image) }, initial: true) { _, now in if now != nil { tell("page_got") } }
        .onChange(of: page == nil, initial: true) { _, gone in if gone { dismiss() } }
        .onDisappear { tell("page_leave"); store.sight = nil }
    }

    private func tell(_ kind: String, _ more: [String: Any?] = [:]) { store.request(kind, more.merging(["page": id]) { $1 }) }
    private func go(_ to: String) { tell("page_go", ["to": to]) }

    private func hand(_ way: String, _ at: CGPoint, _ more: [String: Any?] = [:]) {
        guard let size = store.sight?.size, room.width > 0, room.height > 0 else { return }
        tell("page_input", more.merging(["do": way, "x": at.x / room.width * size.width, "y": at.y / room.height * size.height]) { $1 })
    }
}
