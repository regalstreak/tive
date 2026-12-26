import Foundation

/// Something of the computer: a file, or one in an archive; or a picture of a chat, which is nowhere but here.
struct Thing: Hashable, Identifiable {
    var path = "", entry: String?, blob: String?, called: String?
    var id: Self { self }

    var name: String {
        let name = plain(called ?? fileName((entry ?? path).replacingOccurrences(of: "\\", with: "/")), 120)
        return name.isEmpty ? "File" : name.hasPrefix(".") ? "_" + name : name
    }
}

/// Said to whoever wanted it.
struct Unreadable: LocalizedError {
    let why: String
    init(_ why: String) { self.why = why }
    var errorDescription: String? { why }
}

/// A file of the computer on its way to this phone, where the Files app shows it under Tive.
@Observable final class Save {
    let thing: Thing
    var got = 0
    var size = 0
    /// Where it is, once all of it is there.
    var saved: URL?
    @ObservationIgnored var task: Task<Void, Never>?

    init(_ thing: Thing) { self.thing = thing }
}

/// A lost connection loses nothing: it goes on from where it was.
@Observable final class Saves {
    private(set) var all: [Thing: Save] = [:]
    @ObservationIgnored private unowned let store: Store
    /// Of each piece that is asked for.
    private static let piece = 2 << 20

    init(_ store: Store) { self.store = store }

    func of(_ thing: Thing) -> Save? { all[thing] }

    func start(_ thing: Thing) {
        if let save = all[thing], save.saved == nil { return }
        let save = Save(thing)
        all[thing] = save
        save.task = Task { @MainActor in
            do {
                let partial = try await get(thing) { (save.got, save.size) = ($0, $1) }
                let place = Self.free(thing.name)
                try FileManager.default.moveItem(at: partial, to: place)
                save.saved = place
                store.toast = "Saved \(thing.name) to Files"
                store.feel(.yes)
            } catch {
                if all[thing] === save { all[thing] = nil }
                if Task.isCancelled { return }
                store.toast = "Could not save \(thing.name): \(error.localizedDescription)"
                store.feel(.no)
            }
        }
    }

    /// All of it, however often the connection is lost on the way.
    @MainActor private func get(_ thing: Thing, onMore: @escaping (Int, Int) -> Void) async throws -> URL {
        let partial = URL.temporaryDirectory.appending(path: UUID().uuidString)
        FileManager.default.createFile(atPath: partial.path, contents: nil)
        let file = try FileHandle(forWritingTo: partial)
        defer { try? file.close() }
        do {
            if let blob = thing.blob {
                guard let bytes = await store.bytes(blob) else { throw Unreadable("it is not there any more") }
                try file.write(contentsOf: bytes)
                onMore(bytes.count, bytes.count)
                return partial
            }
            var got = 0, tag: String?, failed = 0
            while true {
                try Task.checkCancellation()
                do {
                    guard let address = await store.address(thing) else { throw URLError(.notConnectedToInternet) }
                    var asked = URLRequest(url: address, cachePolicy: .reloadIgnoringLocalAndRemoteCacheData, timeoutInterval: 40)
                    asked.setValue("bytes=\(got)-\(got + Self.piece - 1)", forHTTPHeaderField: "Range")
                    if let tag { asked.setValue(tag, forHTTPHeaderField: "If-Range") }
                    let (bytes, answer) = try await URLSession.shared.data(for: asked)
                    guard let answer = answer as? HTTPURLResponse else { throw URLError(.badServerResponse) }
                    switch answer.statusCode {
                    case 206: break
                    // Nothing in it, or it has changed since.
                    case 200: if got > 0 { try file.truncate(atOffset: 0); got = 0 }
                    case 416: return partial
                    case 404: throw Unreadable(J.parse(String(decoding: bytes, as: UTF8.self))["error"].text ?? "it could not be read")
                    default: throw URLError(.badServerResponse)
                    }
                    do { try file.write(contentsOf: bytes) } catch { throw Unreadable("there may be no room for it") }
                    (got, failed) = (got + bytes.count, 0)
                    tag = answer.value(forHTTPHeaderField: "ETag")
                    let size = answer.value(forHTTPHeaderField: "Content-Range").flatMap { Int($0.split(separator: "/").last ?? "") } ?? got
                    onMore(got, size)
                    if got >= size { return partial }
                } catch let error as URLError where error.code != .cancelled {
                    // Away for a while is no reason to give up, but no answer at all is.
                    failed = store.connected ? failed + 1 : 0
                    if failed > 4 { throw Unreadable("your computer does not send it. Is Tive up to date there?") }
                    try await Task.sleep(for: .milliseconds(700))
                }
            }
        } catch {
            try? FileManager.default.removeItem(at: partial)
            throw error
        }
    }

    /// A copy for a moment, for other apps and for what cannot be shown from afar.
    @MainActor func copy(_ thing: Thing, onMore: @escaping (Int, Int) -> Void = { _, _ in }) async throws -> URL {
        let folder = URL.temporaryDirectory.appending(path: "looked/\(UInt(bitPattern: thing.hashValue))")
        let place = folder.appending(path: thing.name.replacing("/", with: "_"))
        let partial = try await get(thing, onMore: onMore)
        try? FileManager.default.removeItem(at: folder)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try FileManager.default.moveItem(at: partial, to: place)
        return place
    }

    /// Replaces nothing that is there.
    static func free(_ name: String) -> URL {
        let folder = URL.documentsDirectory, whole = folder.appending(path: name)
        var place = whole, number = 2
        while FileManager.default.fileExists(atPath: place.path) {
            let kind = whole.pathExtension, bare = whole.deletingPathExtension().lastPathComponent
            place = folder.appending(path: "\(bare) \(number)" + (kind.isEmpty ? "" : "." + kind))
            number += 1
        }
        return place
    }

    func cancel(_ save: Save) {
        save.task?.cancel()
        all[save.thing] = nil
    }

    /// They belong to the computer that was left.
    func cancelAll() { all.values.filter { $0.saved == nil }.forEach(cancel) }
}
