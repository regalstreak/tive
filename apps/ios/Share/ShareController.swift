import SwiftUI
import UniformTypeIdentifiers

/// In the share sheet of other apps: keeps what is shared for Tive, which asks for the chat once it is open.
/// It does not connect to the computer itself, as the system gives it neither the time nor the memory.
@objc(ShareController) final class ShareController: UIViewController {
    private let state = ShareState()

    override func viewDidLoad() {
        super.viewDidLoad()
        let page = UIHostingController(rootView: ShareCard(state: state) { [weak self] in
            self?.extensionContext?.completeRequest(returningItems: nil)
        })
        addChild(page)
        page.view.backgroundColor = .clear
        page.view.frame = view.bounds
        page.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(page.view)
        page.didMove(toParent: self)
        Task { @MainActor in await take() }
    }

    @MainActor private func take() async {
        guard let folder = Shared.begin() else { state.says = "Tive could not keep it"; return }
        var words: [String] = [], count = 0
        for item in (extensionContext?.inputItems as? [NSExtensionItem]) ?? [] {
            for one in item.attachments ?? [] {
                // A file first: a picture can also say that it is an address.
                if let type = one.registeredTypeIdentifiers.compactMap(UTType.init).first(where: { $0.conforms(to: .data) && !$0.conforms(to: .text) && !$0.conforms(to: .url) }), await keep(one, type, folder) {
                    count += 1
                } else if one.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier), await keep(one, .fileURL, folder) { count += 1 } else if let url = try? await one.loadItem(forTypeIdentifier: UTType.url.identifier) as? URL {
                    words.append(url.absoluteString)
                } else if let text = try? await one.loadItem(forTypeIdentifier: UTType.plainText.identifier) as? String { words.append(text) }
            }
            if let said = item.attributedContentText?.string, !said.isEmpty, !words.contains(said) { words.insert(said, at: 0) }
        }
        if words.isEmpty && count == 0 { try? FileManager.default.removeItem(at: folder); state.says = "There is nothing in it that Tive can take"; return }
        Shared.finish(folder, words.joined(separator: "\n"))
        state.isKept = true
        state.says = count == 0 ? words.joined(separator: " ") : count == 1 ? "1 file" : "\(count) files"
    }

    private func keep(_ one: NSItemProvider, _ type: UTType, _ folder: URL) async -> Bool {
        await withCheckedContinuation { done in
            // The file is gone once this returns, so it is copied here.
            one.loadFileRepresentation(forTypeIdentifier: type.identifier) { file, _ in
                guard let file else { return done.resume(returning: false) }
                var to = folder.appending(path: file.lastPathComponent)
                if FileManager.default.fileExists(atPath: to.path) { to = folder.appending(path: UUID().uuidString.prefix(4) + "-" + file.lastPathComponent) }
                done.resume(returning: (try? FileManager.default.copyItem(at: file, to: to)) != nil)
            }
        }
    }
}

@Observable final class ShareState {
    var says = ""
    var isKept = false
}

private struct ShareCard: View {
    let state: ShareState, onDone: () -> Void

    var body: some View {
        VStack {
            Spacer()
            VStack(alignment: .leading, spacing: 12) {
                Text(state.isKept ? "Kept for Tive" : "Tive").font(.title3.weight(.semibold))
                if !state.says.isEmpty { Text(state.says).font(.subheadline).foregroundStyle(.secondary).lineLimit(3) }
                if state.isKept { Text("Open Tive to choose the chat it goes to.").font(.subheadline).foregroundStyle(.secondary) }
                Button(action: onDone) { Text("Done").font(.body.weight(.medium)).frame(maxWidth: .infinity).frame(height: 32) }.buttonStyle(.borderedProminent)
            }.padding(22).frame(maxWidth: 520).background(.regularMaterial, in: RoundedRectangle(cornerRadius: 30, style: .continuous)).padding(10)
        }
    }
}
