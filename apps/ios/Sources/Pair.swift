import AVFoundation
import SwiftUI

/// Points the camera at the code the Mac app shows. As the first page, it is the very first thing anyone sees.
struct PairPage: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    let isFirst: Bool, onDone: () -> Void
    @State private var allowed = AVCaptureDevice.authorizationStatus(for: .video) == .authorized
    @State private var link = ""
    @State private var problem: String?

    init(isFirst: Bool, onDone: @escaping () -> Void) { (self.isFirst, self.onDone) = (isFirst, onDone) }

    var body: some View {
        VStack(spacing: 0) {
            if !isFirst { PageHead(title: "Connect a computer", onBack: { withAnimation(nav.still ? nil : .glide) { nav.place = .settings } }) {} }
            ScrollView {
                VStack(spacing: 10) {
                    if isFirst {
                        Text("Tive").type(34, .ink, .semibold).padding(.top, 28)
                        Text("Your computer's agents, from anywhere").type(16, .muted).padding(.bottom, 14)
                    }
                    ZStack {
                        Color.raised
                        if allowed {
                            Scanner { if store.questions.isEmpty { pair($0) } }
                            RoundedRectangle(cornerRadius: 24).strokeBorder(.white.opacity(0.85), lineWidth: 3).padding(60)
                        } else {
                            Pill("Scan the code", primary: true, onTap: ask)
                        }
                    }.aspectRatio(1, contentMode: .fit).frame(maxWidth: 340).clipShape(RoundedRectangle(cornerRadius: 30, style: .continuous))
                        .overlay(RoundedRectangle(cornerRadius: 30, style: .continuous).strokeBorder(Color.hairline))
                    Text("In Tive on your computer, open Settings, then Devices, and scan the code there.").type(15, .muted).multilineTextAlignment(.center).padding(.top, 8).padding(.bottom, 12)
                    Field(value: $link, hint: "Or paste the link").textInputAutocapitalization(.never).autocorrectionDisabled()
                    if let problem { Text(problem).type(14, .removed) }
                    if !link.allSatisfy(\.isWhitespace) { Pill("Connect", primary: true, wide: true) { pair(link) } }
                }.padding(.horizontal, 28).padding(.bottom, 16).column(480)
            }.scrollDismissesKeyboard(.interactively)
        }
    }

    private func pair(_ code: String) { problem = store.askToPair(code.trimmingCharacters(in: .whitespacesAndNewlines), onDone: onDone) }

    private func ask() {
        AVCaptureDevice.requestAccess(for: .video) { granted in
            DispatchQueue.main.async {
                allowed = granted
                if !granted { store.toast = "Allow the camera in your phone's settings, or paste the link instead" }
            }
        }
    }
}

private struct Scanner: UIViewRepresentable {
    let onCode: (String) -> Void

    func makeCoordinator() -> Reader { Reader() }

    func makeUIView(context: Context) -> Preview {
        let view = Preview()
        context.coordinator.start(in: view)
        return view
    }

    func updateUIView(_ view: Preview, context: Context) { context.coordinator.onCode = onCode }

    static func dismantleUIView(_ view: Preview, coordinator: Reader) { coordinator.stop() }

    final class Preview: UIView {
        override class var layerClass: AnyClass { AVCaptureVideoPreviewLayer.self }
    }

    final class Reader: NSObject, AVCaptureMetadataOutputObjectsDelegate {
        var onCode: (String) -> Void = { _ in }
        private let session = AVCaptureSession(), queue = DispatchQueue(label: "tive.camera")
        private var last = "", seen = Date.distantPast

        func start(in view: Preview) {
            guard let camera = AVCaptureDevice.default(for: .video), let input = try? AVCaptureDeviceInput(device: camera), session.canAddInput(input) else { return }
            session.addInput(input)
            let output = AVCaptureMetadataOutput()
            guard session.canAddOutput(output) else { return }
            session.addOutput(output)
            output.setMetadataObjectsDelegate(self, queue: .main)
            output.metadataObjectTypes = [.qr]
            let layer = view.layer as! AVCaptureVideoPreviewLayer
            (layer.session, layer.videoGravity) = (session, .resizeAspectFill)
            queue.async { [session] in session.startRunning() }
        }

        func stop() { queue.async { [session] in session.stopRunning() } }

        func metadataOutput(_ output: AVCaptureMetadataOutput, didOutput objects: [AVMetadataObject], from connection: AVCaptureConnection) {
            guard let code = (objects.first as? AVMetadataMachineReadableCodeObject)?.stringValue else { return }
            // The same code stays in view for a while. Pointed at once more, it is meant again.
            if seen.timeIntervalSinceNow < -2 { last = "" }
            seen = .now
            if code == last { return }
            last = code
            onCode(code)
        }
    }
}
