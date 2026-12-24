import Foundation

/// A file of the computer on its way to this phone, where the Files app shows it under Tive.
@Observable final class Save {
    let sid: String, path: String
    var got = 0
    var size = 0
    /// Where it is, once all of it is there.
    var saved: URL?
    @ObservationIgnored var partial: URL?
    @ObservationIgnored var handle: FileHandle?
    @ObservationIgnored var modified = 0

    var name: String {
        let name = plain(fileName(path), 120)
        return name.hasPrefix(".") ? "_" + name : name
    }

    init(sid: String, path: String) { (self.sid, self.path) = (sid, path) }
}

/// Files come in parts, each asked for when the one before is written, so a lost connection loses nothing.
@Observable final class Saves {
    /// By chat and path.
    private(set) var all: [String: Save] = [:]
    @ObservationIgnored private unowned let store: Store

    init(_ store: Store) { self.store = store }

    func of(_ path: String) -> Save? { all[(store.open ?? "") + "\n" + path] }

    func start(_ path: String) {
        guard let sid = store.open else { return }
        if let save = of(path), save.saved == nil { return }
        let save = Save(sid: sid, path: path)
        all[sid + "\n" + path] = save
        ask(save)
    }

    private func ask(_ save: Save) { store.request("fetch_file", ["sid": save.sid, "path": save.path, "from": save.got]) }

    /// After a new connection, which knows nothing of what was asked over the last.
    func goOn() { all.values.filter { $0.saved == nil }.forEach(ask) }

    func take(_ sid: String, _ path: String, from: Int, size: Int, modified: Int, _ data: Data?, _ problem: String?) {
        guard let save = all[sid + "\n" + path], save.saved == nil else { return }
        guard let data, problem == nil else { return stop(save, problem ?? "it could not be read") }
        // Asked for twice, around a lost connection.
        if from != save.got { return }
        if from > 0 && modified != save.modified { return stop(save, "it changed meanwhile") }
        if data.isEmpty && from < size { return stop(save, "it could not be read") }
        do {
            if from == 0 {
                try? save.handle?.close()
                let partial = URL.temporaryDirectory.appending(path: UUID().uuidString)
                FileManager.default.createFile(atPath: partial.path, contents: nil)
                (save.partial, save.handle, save.modified) = (partial, try FileHandle(forWritingTo: partial), modified)
            }
            try save.handle?.write(contentsOf: data)
            (save.size, save.got) = (size, from + data.count)
            if save.got < size { return ask(save) }
            try save.handle?.close()
            let place = Self.free(save.name)
            try FileManager.default.moveItem(at: save.partial!, to: place)
            save.saved = place
            store.toast = "Saved \(save.name) to Files"
            store.feel(.yes)
        } catch { stop(save, "there may be no room for it") }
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

    private func stop(_ save: Save, _ why: String?) {
        try? save.handle?.close()
        if let partial = save.partial { try? FileManager.default.removeItem(at: partial) }
        all[save.sid + "\n" + save.path] = nil
        guard let why else { return }
        store.toast = "Could not save \(save.name): \(why)"
        store.feel(.no)
    }

    func cancel(_ save: Save) { stop(save, nil) }

    /// They belong to the computer that was left.
    func cancelAll() { all.values.filter { $0.saved == nil }.forEach(cancel) }
}
