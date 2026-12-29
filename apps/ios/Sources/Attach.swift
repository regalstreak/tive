import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

enum Picking { case photos, camera, files }

/// Ways to add files to a message.
struct Pickers: ViewModifier {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @State private var photos: [PhotosPickerItem] = []

    func body(content: Content) -> some View {
        func on(_ one: Picking) -> Binding<Bool> { Binding { nav.picking == one } set: { if !$0 && nav.picking == one { nav.picking = nil } } }
        return content
            .photosPicker(isPresented: on(.photos), selection: $photos, maxSelectionCount: 6, matching: .images)
            .fileImporter(isPresented: on(.files), allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
                for url in (try? result.get()) ?? [] { store.attach(url) }
            }
            .fullScreenCover(isPresented: on(.camera)) { Camera { image in if let bytes = image.jpegData(compressionQuality: 0.95) { add { outgoing("photo.jpg", bytes) } } }.ignoresSafeArea() }
            .onChange(of: photos) {
                for photo in photos {
                    Task {
                        let bytes = try? await photo.loadTransferable(type: Data.self)
                        add { bytes.flatMap { outgoing("photo.jpg", $0) } }
                    }
                }
                if !photos.isEmpty { photos = [] }
            }
            .onChange(of: nav.picking) {
                if nav.picking == .camera && !UIImagePickerController.isSourceTypeAvailable(.camera) { nav.picking = nil; store.toast = "There is no camera here" }
            }
    }

    private func add(_ read: @escaping () -> Outgoing?) {
        DispatchQueue.global(qos: .userInitiated).async {
            let file = read()
            DispatchQueue.main.async { if let file { store.draft.files.append(file) } else { store.toast = "That file could not be read" } }
        }
    }
}

func outgoingFile(at url: URL) -> Outgoing? {
    let opened = url.startAccessingSecurityScopedResource()
    defer { if opened { url.stopAccessingSecurityScopedResource() } }
    guard let bytes = try? Data(contentsOf: url, options: .mappedIfSafe) else { return nil }
    let name = url.lastPathComponent
    if UTType(filenameExtension: url.pathExtension)?.conforms(to: .image) == true, let picture = outgoing(name, bytes) { return picture }
    if bytes.count > 512 * 1024 || bytes.contains(0) { return nil }
    return Outgoing(name: name, mime: "text/plain", data: String(decoding: bytes, as: UTF8.self), isText: true, preview: nil)
}

/// Made smaller: agents see no more in a larger one, and phones send it slowly.
func outgoing(_ name: String, _ picture: Data) -> Outgoing? {
    guard let bytes = shrunk(picture, most: 2000)?.jpegData(compressionQuality: 0.88) else { return nil }
    let bare = (name as NSString).deletingPathExtension
    return Outgoing(name: bare + ".jpg", mime: "image/jpeg", data: bytes.base64EncodedString(), isText: false, preview: shrunk(bytes, most: 240)?.jpegData(compressionQuality: 0.8))
}

private struct Camera: UIViewControllerRepresentable {
    @Environment(\.dismiss) private var dismiss
    let onTaken: (UIImage) -> Void

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIViewController(context: Context) -> UIImagePickerController {
        let camera = UIImagePickerController()
        camera.sourceType = .camera
        camera.delegate = context.coordinator
        return camera
    }

    func updateUIViewController(_ camera: UIImagePickerController, context: Context) {
        context.coordinator.onDone = { image in if let image { onTaken(image) }; dismiss() }
    }

    final class Coordinator: NSObject, UIImagePickerControllerDelegate, UINavigationControllerDelegate {
        var onDone: (UIImage?) -> Void = { _ in }

        func imagePickerController(_ picker: UIImagePickerController, didFinishPickingMediaWithInfo info: [UIImagePickerController.InfoKey: Any]) { onDone(info[.originalImage] as? UIImage) }
        func imagePickerControllerDidCancel(_ picker: UIImagePickerController) { onDone(nil) }
    }
}
