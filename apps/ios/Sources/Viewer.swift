import AVKit
import PDFKit
import SwiftUI

/// How something is looked at on all of the screen.
enum Sort { case picture, film, sound, pages }

func sortOf(_ name: String) -> Sort? {
    switch (name as NSString).pathExtension.lowercased() {
    case "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "heic", "heif", "avif", "tif", "tiff", "svg", "psd", "icns": .picture
    case "mp4", "m4v", "mov", "webm", "mkv", "avi": .film
    case "mp3", "m4a", "aac", "wav", "flac", "ogg", "oga", "opus", "aiff", "aif": .sound
    case "pdf": .pages
    default: nil
    }
}

/// What is looked at, and what is beside it.
struct Viewing: Identifiable {
    let id = UUID(), all: [Thing], at: Int
}

/// Over everything: pictures, films, sounds and pages of the computer. A finger pulls it down to put it away.
struct Viewer: View {
    @Environment(Store.self) private var store
    let viewing: Viewing
    @State private var at: Int
    @State private var bare = false
    @State private var pulled: CGFloat = 0
    @State private var closer = false

    init(_ viewing: Viewing) {
        self.viewing = viewing
        _at = State(initialValue: viewing.at)
    }

    var body: some View {
        let away: CGFloat = min(max(pulled / 320, 0), 1)
        ZStack(alignment: .top) {
            Color.black.opacity(Double(1.0 - 0.7 * away)).ignoresSafeArea()
            TabView(selection: $at) {
                ForEach(viewing.all.indices, id: \.self) { ix in
                    page(viewing.all[ix], isHere: ix == at).tag(ix).ignoresSafeArea()
                }
            }
            .tabViewStyle(.page(indexDisplayMode: .never)).ignoresSafeArea()
            .offset(y: max(pulled, 0)).scaleEffect(CGFloat(1.0 - 0.12 * away))
            .simultaneousGesture(DragGesture(minimumDistance: 16).onChanged { drag in
                let by = drag.translation
                if closer || (pulled == 0 && by.height < abs(by.width) * 1.3) { return }
                pulled = by.height
            }.onEnded { drag in
                if pulled > 120 || (pulled > 0 && drag.predictedEndTranslation.height > 420) { store.viewing = nil } else { withAnimation(.glide) { pulled = 0 } }
            }, including: sortOf(viewing.all[at].name) == .pages ? .subviews : .all)
            if !bare && away == 0 { Head(thing: viewing.all[at], count: viewing.all.count > 1 ? "\(at + 1) of \(viewing.all.count)" : nil).transition(.opacity) }
        }
        .animation(.glide, value: bare).presentationBackground(.clear).environment(\.colorScheme, .dark).statusBarHidden(bare)
    }

    @ViewBuilder private func page(_ thing: Thing, isHere: Bool) -> some View {
        switch sortOf(thing.name) {
        case .film, .sound: Film(thing: thing, isHere: isHere)
        case .pages: Pages(thing: thing) { bare.toggle() }
        default: Shot(thing: thing, isHere: isHere, onTap: { bare.toggle() }, onCloser: { closer = $0 })
        }
    }
}

/// What it is, and what can be done with it.
private struct Head: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    let thing: Thing, count: String?
    @State private var sharing: URL?
    @State private var getting = false

    var body: some View {
        let save = store.saves.of(thing)
        HStack(spacing: 2) {
            RoundButton("close", "Close", glyph: 18, color: .white) { store.viewing = nil }
            VStack(alignment: .leading, spacing: 1) {
                Text(thing.name).type(15, .white, .medium).lineLimit(1)
                if let under = under(save) { Text(under).type(12.5, save == nil ? .muted : .accent).lineLimit(1) }
            }.frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 4)
            // By its path, as an agent looks at it on the computer.
            if thing.blob == nil && thing.entry == nil {
                RoundButton("send", "Add to the message", color: .white) {
                    store.draft.put("\(store.draft.text)@\(thing.path) ")
                    store.viewing = nil
                    nav.leave()
                }
            }
            if getting { Working().frame(width: 40, height: 40) } else {
                RoundButton("share", "Share", color: .white) {
                    getting = true
                    Task {
                        do { sharing = try await store.saves.copy(thing) } catch { store.toast = "Could not get \(thing.name): \(error.localizedDescription)" }
                        getting = false
                    }
                }
            }
            let (icon, label) = save == nil ? ("download", "Save to Files") : save?.saved == nil ? ("close", "Stop saving") : ("check", "It is in Files, under Tive")
            RoundButton(icon, label, color: .white) {
                guard let save else { return store.saves.start(thing) }
                if save.saved == nil { store.saves.cancel(save) }
            }
        }
        .padding(.horizontal, 6).padding(.bottom, 18)
        .background { LinearGradient(colors: [.black.opacity(0.75), .clear], startPoint: .top, endPoint: .bottom).ignoresSafeArea() }
        .sheet(item: $sharing) { Sharing(file: $0).presentationDetents([.medium, .large]) }
    }

    private func under(_ save: Save?) -> String? {
        guard let save else { return count }
        if save.saved != nil { return "In Files, under Tive" }
        return save.size == 0 ? "Saving…" : "Saving \(save.got * 100 / save.size)% of \(megabytes(save.size))"
    }
}

extension URL: @retroactive Identifiable { public var id: String { absoluteString } }

/// The sheet of the system, for other apps and people.
struct Sharing: UIViewControllerRepresentable {
    let file: URL
    func makeUIViewController(context: Context) -> UIActivityViewController { UIActivityViewController(activityItems: [file], applicationActivities: nil) }
    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}

private struct Failed: View {
    let why: String, onAgain: () -> Void

    var body: some View {
        VStack(spacing: 14) {
            Text(why).type(15, .soft).multilineTextAlignment(.center)
            Pill("Try again", height: 40, onTap: onAgain)
        }.padding(32).frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

// MARK: Pictures

private struct Shot: View {
    @Environment(Store.self) private var store
    let thing: Thing, isHere: Bool, onTap: () -> Void, onCloser: (Bool) -> Void
    @State private var image: UIImage?
    @State private var why: String?
    @State private var again = 0

    var body: some View {
        ZStack {
            if let image { Closer(image: image, isHere: isHere, onTap: onTap, onCloser: onCloser).ignoresSafeArea().accessibilityLabel(thing.name).accessibilityAddTraits(.isImage) }
            else if let why { Failed(why: why) { again += 1 } } else { Working() }
        }.frame(maxWidth: .infinity, maxHeight: .infinity).task(id: again) { await load() }
    }

    private func load() async {
        why = nil
        if let blob = thing.blob {
            if let bytes = await store.bytes(blob) { image = await drawn(bytes) }
        } else {
            // A small one is there at once, and one of a kind that phones do not know is drawn by the computer.
            if image == nil, let small = await fetched(1400) { image = small }
            if let full = await fetched(nil) { image = full }
        }
        if image == nil && !Task.isCancelled { why = store.connected ? "It cannot be shown here" : "Your computer cannot be reached" }
    }

    private func fetched(_ side: Int?) async -> UIImage? {
        guard let address = await store.address(thing, side: side), let (bytes, answer) = try? await URLSession.shared.data(from: address),
              (answer as? HTTPURLResponse)?.statusCode == 200 else { return nil }
        return await drawn(bytes)
    }

    private func drawn(_ bytes: Data) async -> UIImage? {
        await Task.detached {
            guard let source = CGImageSourceCreateWithData(bytes as CFData, nil) else { return nil }
            let count = CGImageSourceGetCount(source)
            // One that moves goes on doing so.
            if count > 1 && count < 400, CGImageSourceGetType(source).map({ $0 as String }) == "com.compuserve.gif" {
                var length = 0.0
                let frames = (0..<count).compactMap { ix -> UIImage? in
                    let about = CGImageSourceCopyPropertiesAtIndex(source, ix, nil) as? [CFString: Any]
                    let gif = about?[kCGImagePropertyGIFDictionary] as? [CFString: Any]
                    length += max(gif?[kCGImagePropertyGIFUnclampedDelayTime] as? Double ?? 0.1, 0.02)
                    return CGImageSourceCreateImageAtIndex(source, ix, nil).map(UIImage.init)
                }
                return UIImage.animatedImage(with: frames, duration: length)
            }
            return shrunk(bytes, most: 4096)
        }.value
    }
}

/// Two fingers bring it closer, and two taps as well.
private struct Closer: UIViewRepresentable {
    let image: UIImage, isHere: Bool, onTap: () -> Void, onCloser: (Bool) -> Void

    final class Scroller: UIScrollView {
        let picture = UIImageView()

        override func layoutSubviews() {
            super.layoutSubviews()
            guard let size = picture.image?.size, size.width > 0, bounds.width > 0 else { return }
            if zoomScale == minimumZoomScale {
                let fit = min(bounds.width / size.width, bounds.height / size.height)
                let wanted = CGSize(width: size.width * fit, height: size.height * fit)
                if picture.bounds.size != wanted { picture.frame = CGRect(origin: .zero, size: wanted); contentSize = wanted }
            }
            let gap = CGSize(width: max(bounds.width - contentSize.width, 0) / 2, height: max(bounds.height - contentSize.height, 0) / 2)
            contentInset = UIEdgeInsets(top: gap.height, left: gap.width, bottom: gap.height, right: gap.width)
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> Scroller {
        let view = Scroller()
        (view.minimumZoomScale, view.maximumZoomScale) = (1, 8)
        (view.showsVerticalScrollIndicator, view.showsHorizontalScrollIndicator) = (false, false)
        view.contentInsetAdjustmentBehavior = .never
        view.delegate = context.coordinator
        view.picture.contentMode = .scaleToFill
        view.addSubview(view.picture)
        let twice = UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.twice))
        twice.numberOfTapsRequired = 2
        let once = UITapGestureRecognizer(target: context.coordinator, action: #selector(Coordinator.once))
        once.require(toFail: twice)
        view.addGestureRecognizer(twice)
        view.addGestureRecognizer(once)
        return view
    }

    func updateUIView(_ view: Scroller, context: Context) {
        (context.coordinator.onTap, context.coordinator.onCloser) = (onTap, onCloser)
        if view.picture.image !== image { view.picture.image = image; view.setNeedsLayout() }
        if !isHere && view.zoomScale != 1 { view.setZoomScale(1, animated: false) }
    }

    final class Coordinator: NSObject, UIScrollViewDelegate {
        var onTap = {}, onCloser: (Bool) -> Void = { _ in }

        func viewForZooming(in view: UIScrollView) -> UIView? { (view as? Scroller)?.picture }
        func scrollViewDidZoom(_ view: UIScrollView) { view.setNeedsLayout() }
        func scrollViewDidEndZooming(_ view: UIScrollView, with _: UIView?, atScale scale: CGFloat) { onCloser(scale > 1.01) }

        @objc func once() { onTap() }

        @objc func twice(_ tap: UITapGestureRecognizer) {
            guard let view = tap.view as? Scroller else { return }
            if view.zoomScale > 1.05 { return view.setZoomScale(1, animated: true) }
            let at = tap.location(in: view.picture), size = CGSize(width: view.bounds.width / 2.6, height: view.bounds.height / 2.6)
            view.zoom(to: CGRect(x: at.x - size.width / 2, y: at.y - size.height / 2, width: size.width, height: size.height), animated: true)
        }
    }
}

// MARK: Films and sounds

/// With the player of the system, which has all that people know from it: full screen, speed, a small window over other apps.
/// They come in parts as they are played, so even a long one starts at once.
private struct Film: View {
    @Environment(Store.self) private var store
    let thing: Thing, isHere: Bool
    @State private var player: AVPlayer?
    @State private var why: String?
    @State private var again = 0

    var body: some View {
        ZStack {
            if let why { Failed(why: why) { again += 1 } } else if let player {
                System(player: player, picture: sortOf(thing.name) == .sound ? thing.name : nil).padding(.top, 96).padding(.bottom, 24)
            } else { Working() }
        }
        .task(id: again) {
            why = nil
            guard let address = await store.address(thing) else { return why = "Your computer cannot be reached" }
            try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
            let next = AVPlayer(url: address)
            player = next
            if isHere { next.play() }
            // It says nothing by itself when it cannot.
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(400))
                if next.currentItem?.status == .failed {
                    why = !store.connected ? "Your computer cannot be reached" : "This phone cannot play this kind. Share it to an app that can"
                    player = nil
                    return
                }
                if next.currentItem?.status == .readyToPlay { return }
            }
        }
        .onChange(of: isHere) { if isHere { player?.play() } else { player?.pause() } }
        .onDisappear { player?.pause() }
    }
}

private struct System: UIViewControllerRepresentable {
    let player: AVPlayer, picture: String?

    func makeUIViewController(context: Context) -> AVPlayerViewController {
        let controller = AVPlayerViewController()
        controller.player = player
        controller.allowsPictureInPicturePlayback = true
        controller.canStartPictureInPictureAutomaticallyFromInline = true
        controller.view.backgroundColor = .clear
        if let picture, let over = controller.contentOverlayView {
            let host = UIHostingController(rootView: FileIcon(picture, 62).frame(width: 148, height: 148).lit(.card, 34).environment(\.colorScheme, .dark))
            host.view.backgroundColor = .clear
            host.view.translatesAutoresizingMaskIntoConstraints = false
            over.addSubview(host.view)
            NSLayoutConstraint.activate([host.view.centerXAnchor.constraint(equalTo: over.centerXAnchor), host.view.centerYAnchor.constraint(equalTo: over.centerYAnchor)])
        }
        return controller
    }

    func updateUIViewController(_ controller: AVPlayerViewController, context: Context) { if controller.player !== player { controller.player = player } }
}

// MARK: Pages

private struct Pages: View {
    @Environment(Store.self) private var store
    let thing: Thing, onTap: () -> Void
    @State private var book: PDFDocument?
    @State private var why: String?
    @State private var got = (0, 0)
    @State private var again = 0

    var body: some View {
        ZStack {
            if let book { Book(document: book).padding(.top, 100).onTapGesture(perform: onTap) } else if let why { Failed(why: why) { again += 1 } } else {
                VStack(spacing: 12) {
                    Working()
                    if got.1 > 0 { Text("\(got.0 * 100 / got.1)% of \(megabytes(got.1))").type(13, .muted) }
                }
            }
        }.frame(maxWidth: .infinity, maxHeight: .infinity).task(id: again) {
            why = nil
            do {
                let file = try await store.saves.copy(thing) { got = ($0, $1) }
                guard let made = PDFDocument(url: file) else { throw Unreadable("It is damaged") }
                book = made
            } catch { if !Task.isCancelled { why = error.localizedDescription } }
        }
    }
}

private struct Book: UIViewRepresentable {
    let document: PDFDocument

    func makeUIView(context: Context) -> PDFView {
        let view = PDFView()
        view.autoScales = true
        view.backgroundColor = .clear
        view.pageShadowsEnabled = false
        view.document = document
        return view
    }

    func updateUIView(_ view: PDFView, context: Context) {}
}
