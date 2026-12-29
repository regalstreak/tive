import Photos
import SwiftUI

extension Store {
    /// Puts what another app shared into the message of a chat; nil is a new one.
    func take(_ shared: Shared, into sid: String?) {
        let before = open
        if let sid { open(sid) } else { newChat() }
        handed = Handed(text: shared.text, to: sid, before: before)
        var left = shared.files.count
        if left == 0 { return shared.forget() }
        for file in shared.files { attach(file) { left -= 1; if left == 0 { shared.forget() } } }
    }

    /// Adds a file to the message. What an agent cannot be shown goes to the computer as it is, for it to work with.
    func attach(_ file: URL, _ onDone: @escaping () -> Void = {}) {
        DispatchQueue.global(qos: .userInitiated).async { [self] in
            let made = outgoingFile(at: file)
            DispatchQueue.main.async { [self] in
                if let made { draft.files.append(made); return onDone() }
                send([file]) { [self] paths in
                    let before = draft.text.trimmingCharacters(in: .whitespacesAndNewlines)
                    draft.put(((before.isEmpty ? "" : before + " ") + paths.map { "`\($0)`" }.joined(separator: " ")) + " ")
                    onDone()
                }
            }
        }
    }
}

/// Where something that another app shared is to go.
struct ShareSheet: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    let shared: Shared
    @State private var query = ""
    @State private var isTaken = false

    var body: some View {
        let wanted = query.trimmingCharacters(in: .whitespaces).lowercased()
        let chats = store.sessions.filter { $0.by == nil && !$0.isDraft && !$0.archived && (wanted.isEmpty || $0.title.lowercased().contains(wanted) || projectName($0.folder).lowercased().contains(wanted)) }
            .sorted { ($0.sid == store.open ? .infinity : $0.mtime) > ($1.sid == store.open ? .infinity : $1.mtime) }.prefix(40)
        let files = shared.files.count
        let what = [files == 0 ? nil : files == 1 ? "1 file" : "\(files) files", shared.text.isEmpty ? nil : plain(shared.text.replacing("\n", with: " "), 90)].compactMap(\.self)
        VStack(spacing: 0) {
            SheetTitle("Add to a message")
            if !what.isEmpty { Text(what.joined(separator: ", ")).type(14, .muted).lineLimit(2).frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 14).padding(.bottom, 8) }
            Search(query: $query).padding(6)
            ScrollView {
                LazyVStack(spacing: 0) {
                    if wanted.isEmpty { Option("New chat", projectName(store.meta.folder.isEmpty ? store.defaultCwd : store.meta.folder), icon: "compose") { go(nil) } }
                    ForEach(chats) { chat in
                        HStack(spacing: 13) {
                            ProjectTile(folder: chat.folder)
                            Text(chat.title).type(16).lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                            Text(chat.sid == store.open ? "open" : ago(chat.mtime)).type(12.5, .faint)
                        }.padding(.horizontal, 14).frame(minHeight: 48).press { go(chat.sid) }
                    }
                }
            }.scrollDismissesKeyboard(.immediately)
        }.padding(.horizontal, 8).padding(.top, 24).presentationDragIndicator(.visible).modifier(SheetBack())
            // Put away without a chat, it is not wanted any more, and must not come back.
            .onDisappear { if !isTaken { shared.forget() } }
    }

    private func go(_ sid: String?) {
        isTaken = true
        nav.sheet = nil
        nav.leave()
        nav.showSidebar(false)
        store.take(shared, into: sid)
    }
}

/// The latest pictures and screenshots, one tap away, for whoever allowed that.
struct Recents: View {
    @Environment(Store.self) private var store
    let close: () -> Void
    @State private var may = PHPhotoLibrary.authorizationStatus(for: .readWrite)
    @State private var all: [PHAsset] = []

    var body: some View {
        SwiftUI.Group {
            if may == .authorized || may == .limited {
                if !all.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) { ForEach(all, id: \.localIdentifier) { one in Thumb(asset: one) { add(one) } } }.padding(.horizontal, 6)
                    }.padding(.vertical, 6)
                }
            } else {
                Option("Show my latest pictures here", "Screenshots too. They stay on this phone until you tap one.", icon: "image") {
                    PHPhotoLibrary.requestAuthorization(for: .readWrite) { now in
                        DispatchQueue.main.async {
                            may = now
                            if now == .denied { store.toast = "Allow photos for Tive in your phone's settings, or tap Photos" }
                        }
                    }
                }
            }
        }.onChange(of: may, initial: true) { if may == .authorized || may == .limited { all = Self.latest() } }
    }

    private static func latest() -> [PHAsset] {
        let wanted = PHFetchOptions()
        wanted.sortDescriptors = [NSSortDescriptor(key: "creationDate", ascending: false)]
        wanted.fetchLimit = 16
        let found = PHAsset.fetchAssets(with: .image, options: wanted)
        return found.objects(at: IndexSet(0..<found.count))
    }

    private func add(_ asset: PHAsset) {
        close()
        let how = PHImageRequestOptions()
        (how.isNetworkAccessAllowed, how.deliveryMode) = (true, .highQualityFormat)
        PHImageManager.default().requestImageDataAndOrientation(for: asset, options: how) { [store] data, _, _, _ in
            DispatchQueue.global(qos: .userInitiated).async {
                let file = data.flatMap { outgoing("picture.jpg", $0) }
                DispatchQueue.main.async { if let file { store.draft.files.append(file) } else { store.toast = "That picture could not be read" } }
            }
        }
    }

    private struct Thumb: View {
        let asset: PHAsset, onTap: () -> Void
        @State private var image: UIImage?

        var body: some View {
            Color.raised.frame(width: 84, height: 84)
                .overlay { if let image { Image(uiImage: image).resizable().scaledToFill() } }
                .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous)).tap("Add this picture", onTap: onTap)
                .task {
                    PHImageManager.default().requestImage(for: asset, targetSize: CGSize(width: 252, height: 252), contentMode: .aspectFill, options: nil) { found, _ in if let found { image = found } }
                }
        }
    }
}
