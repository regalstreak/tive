import SwiftUI

/// Something from outside wants what only the user can allow. Anything but `yes` is a no.
struct Question: Identifiable {
    enum Kind { case pair, reach, save, link }
    struct Fact { let name: String, value: String, exact: Bool }

    let id = UUID(), title: String, detail: String, yes: String
    var no = "Cancel"
    /// What there is to know: what it is, and whether it is an address or a key.
    var facts: [Fact] = []
    let kind: Kind
    var onNo: () -> Void = {}
    let onYes: () -> Void
}

/// Over everything, one after the other. Not there while the app is locked.
struct Questions: ViewModifier {
    @Environment(Store.self) private var store

    func body(content: Content) -> some View {
        content.overlay {
            // Not a sheet of the system, which could not come over another one.
            if let question = store.questions.first {
                ZStack(alignment: .bottom) {
                    Color.black.opacity(0.55).ignoresSafeArea().onTapGesture { store.answer(question, false) }.accessibilityHidden(true)
                    QuestionView(question: question).id(question.id).transition(.move(edge: .bottom).combined(with: .opacity))
                }.transition(.opacity).accessibilityAddTraits(.isModal)
            }
        }.animation(.glide, value: store.questions.first?.id)
    }
}

private struct QuestionView: View {
    @Environment(Store.self) private var store
    let question: Question
    @State private var ready = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(question.title).type(18, .ink, .semibold)
            if !question.facts.isEmpty {
                Card {
                    ForEach(question.facts.indices, id: \.self) { ix in
                        let fact = question.facts[ix]
                        if ix > 0 { Rule(inset: 16) }
                        VStack(alignment: .leading, spacing: 1) {
                            Text(fact.name).type(13.5, .muted)
                            Text(fact.value).type(fact.exact ? 15 : 16, mono: fact.exact)
                        }.padding(.horizontal, 16).padding(.vertical, 11)
                    }
                }
            }
            if !question.detail.isEmpty { Text(question.detail).type(15, .muted) }
            HStack(spacing: 10) {
                Pill(question.no, wide: true) { store.answer(question, false) }
                Pill(question.yes, primary: true, wide: true, enabled: ready) { store.answer(question, true) }
            }.padding(.top, 4)
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(22).frame(maxWidth: 520).background(Color.popover, in: RoundedRectangle(cornerRadius: 34, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 34, style: .continuous).strokeBorder(Color.hairline)).padding(8)
        // There long enough to be meant by a tap.
        .task { try? await Task.sleep(for: .seconds(0.7)); ready = true }
        .onAppear { putKeyboardAway() }
    }
}

extension Store {
    /// Says why not, or asks whether to connect to the computer of a link.
    func askToPair(_ link: String, onDone: @escaping () -> Void = {}) -> String? {
        guard let read = readLink(link) else { return "That is not a code of Tive" }
        let name = plain(read.name, 60), now = computer?.name
        var facts = [Question.Fact(name: "It calls itself", value: name.isEmpty ? "Computer" : name, exact: false), .init(name: "Its key starts with", value: read.key, exact: true)]
        if let known = read.known { facts.append(.init(name: "This phone knows it as", value: plain(known, 60), exact: false)) }
        let warning = "What you write in Tive, with your files and pictures, goes to it. Connect only if you just made this code yourself, on a computer of yours."
        let leaves = read.known == nil ? now.map { " This phone then leaves \(plain($0, 60)), which stays in the settings." } ?? "" : ""
        // A newer code takes the place of one that nobody answered.
        questions.removeAll { $0.kind == .pair }
        questions.append(Question(title: "Connect to this computer?", detail: warning + leaves, yes: "Connect", facts: facts, kind: .pair) { [self] in
            if let problem = pair(link) { toast = problem } else { onDone() }
        })
        return nil
    }

    /// A page of the browser wants to get at the computer.
    func askToReach(_ id: Int, _ site: String, _ port: Int) {
        let detail = "Whatever answers at that port will do what the website asks, and the website can read the answers. Your choice counts until you leave the browser."
        let title = "\(siteName(site)) wants to reach localhost:\(port) on your computer"
        questions.append(Question(title: title, detail: detail, yes: "Allow", no: "Don’t allow", kind: .reach, onNo: { [self] in reach(id, false) }) { [self] in reach(id, true) })
    }

    /// Opens a link in the browser of the phone, but not without a word if it does not say where it leads.
    func follow(_ link: String, said: String) {
        guard let web = WebLink(link) else { toast = "Tive opens only links to websites"; return }
        if web.isSaid(by: said) { return UIApplication.shared.open(web.url) }
        let facts = [Question.Fact(name: "Leads to", value: plain(link, 600), exact: true)]
        questions.removeAll { $0.kind == .link }
        questions.append(Question(title: "Open \(web.host)?", detail: "", yes: "Open", facts: facts, kind: .link) { UIApplication.shared.open(web.url) })
    }
}
