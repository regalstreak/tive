import SwiftUI

/// An open issue of the project.
struct Issue: Identifiable, Equatable {
    var number: Int, title: String, labels: [String], at: Int?, task: String
    var id: Int { number }

    init(_ j: J) {
        number = j["number"].int; title = j["title"].str; labels = j["labels"].list.map(\.str); task = j["task"].str
        at = j["at"].isThere ? j["at"].int : nil
    }
}

/// Issues of the project: one becomes the message, to be read and changed before it is sent.
struct IssuesSheet: View {
    @Environment(Store.self) private var store
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""

    var body: some View {
        VStack(spacing: 0) {
            SheetTitle("Issues")
            if let all = store.issues {
                if all.isEmpty { Text(store.issuesProblem ?? "There are no open issues").type(15, .muted).padding(14) } else {
                    if all.count > 8 { Search(query: $query, hint: "Search issues").padding(6) }
                    ScrollView {
                        LazyVStack(spacing: 0) {
                            ForEach(all.filter { query.isEmpty || "#\($0.number) \($0.title) \($0.labels.joined(separator: " "))".localizedCaseInsensitiveContains(query) }) { one in
                                Option(one.title, (["#\(one.number)"] + one.labels).joined(separator: " · ")) {
                                    let typed = store.draft.text.trimmingCharacters(in: .whitespacesAndNewlines)
                                    store.draft.put(typed.isEmpty ? one.task : typed + "\n\n" + one.task)
                                    dismiss()
                                }
                            }
                        }
                    }
                }
            } else { Working().padding(32) }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 8).padding(.top, 16).presentationDragIndicator(.visible).modifier(SheetBack())
        .task { store.issues = nil; store.request("issues", ["sid": store.open]) }
    }
}
