import Foundation

/// What another app shared, on its way from the share sheet to the app: the two can only meet in a folder.
struct Shared: Identifiable, Equatable {
    let folder: URL, text: String, files: [URL]
    var id: String { folder.lastPathComponent }

    static let group = "group." + (Bundle.main.bundleIdentifier ?? "").replacingOccurrences(of: ".Share", with: "")
    private static let words = "said.txt"

    private static var home: URL? { FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)?.appending(path: "Shared") }

    /// A new folder for what is shared now. Nil if this build has no place for it.
    static func begin() -> URL? {
        guard let folder = home?.appending(path: UUID().uuidString) else { return nil }
        return (try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)).map { folder }
    }

    /// Only now it is whole, and the app may take it.
    static func finish(_ folder: URL, _ text: String) { try? text.write(to: folder.appending(path: words), atomically: true, encoding: .utf8) }

    /// What waits for the app, oldest first.
    static func waiting() -> [Shared] {
        guard let home, let folders = try? FileManager.default.contentsOfDirectory(at: home, includingPropertiesForKeys: [.creationDateKey]) else { return [] }
        let made = { (url: URL) in (try? url.resourceValues(forKeys: [.creationDateKey]).creationDate) ?? .distantPast }
        return folders.sorted { made($0) < made($1) }.compactMap { folder in
            guard let text = try? String(contentsOf: folder.appending(path: words), encoding: .utf8) else { return nil }
            let files = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
            return Shared(folder: folder, text: text, files: files.filter { $0.lastPathComponent != words }.sorted { $0.path < $1.path })
        }
    }

    func forget() { try? FileManager.default.removeItem(at: folder) }
}
