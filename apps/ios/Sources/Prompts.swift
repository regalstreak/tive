import SwiftUI

/// What one often says: to use, with its blanks filled in, and to change. With `fresh`, that text becomes a new one.
struct PromptsSheet: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    let fresh: String?
    @State private var editing: SavedPrompt?
    @State private var using: SavedPrompt?
    @State private var words: [String: String] = [:]

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 12) {
                if let one = editing ?? fresh.map(SavedPrompt.init(text:)) { edit(one) } else if let using { fill(using) } else { list }
            }.padding(.horizontal, 14).padding(.top, 24)
        }.presentationDragIndicator(.visible).modifier(SheetBack())
    }

    @ViewBuilder private var list: some View {
        Text("Saved prompts").type(20, .ink, .semibold)
        if store.prompts.isEmpty { Text("Write {{like this}} where something else goes each time, and you are asked for it.").type(15, .muted) }
        ForEach(store.prompts) { one in
            HStack(spacing: 0) {
                Option(one.name, one.text == one.name ? "" : one.text.replacing(/\s+/, with: " ")) { if one.blanks.isEmpty { use(one.text) } else { using = one } }
                RoundButton("edit", "Change \(one.name)", size: 44, glyph: 16, color: .faint) { editing = one }
            }.padding(.horizontal, -14)
        }
        Option("New prompt", icon: "plus") { editing = SavedPrompt(text: store.draft.text) }.padding(.horizontal, -14)
    }

    @ViewBuilder private func edit(_ one: SavedPrompt) -> some View {
        let now = Binding { editing ?? one } set: { editing = $0 }
        Text(one.id.isEmpty ? "New prompt" : "Change prompt").type(20, .ink, .semibold)
        Field(value: now.name, hint: "Name")
        Field(value: now.text, hint: "What to say, with {{blanks}}", single: false)
        HStack(spacing: 10) {
            if !one.id.isEmpty { Pill("Remove", wide: true) { store.request("prompt_remove", ["prompt": one.id]); done() } }
            Pill("Save", primary: true, wide: true, enabled: !now.wrappedValue.text.allSatisfy(\.isWhitespace)) {
                let prompt = now.wrappedValue
                store.request("prompt_save", ["prompt": ["id": prompt.id, "name": prompt.name, "text": prompt.text]])
                done()
            }
        }
    }

    @ViewBuilder private func fill(_ one: SavedPrompt) -> some View {
        Text(one.name).type(20, .ink, .semibold).lineLimit(1)
        ForEach(one.blanks, id: \.self) { blank in
            Field(value: Binding { words[blank] ?? "" } set: { words[blank] = $0 }, hint: blank, single: false)
        }
        Pill("Use it", primary: true, wide: true, enabled: one.blanks.allSatisfy { !(words[$0] ?? "").isEmpty }) { use(one.filled(words)) }
    }

    private func done() { if fresh != nil { dismiss() } else { editing = nil } }

    private func use(_ text: String) {
        let typed = store.draft.text.trimmingCharacters(in: .whitespacesAndNewlines)
        store.draft.put(typed.isEmpty ? text : typed + "\n\n" + text)
        dismiss()
    }
}
