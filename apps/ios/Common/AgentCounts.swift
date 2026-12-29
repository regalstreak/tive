import Foundation

/// How many agents of a computer need the user and work, and when that was so.
struct AgentCount: Codable, Equatable { var name: String, needs: Int, works: Int, at: Date }

/// What the app leaves for the widget on the home screen, which cannot ask the computers itself.
struct AgentCounts: Codable, Equatable {
    var all: [String: AgentCount] = [:]

    var needs: Int { all.values.reduce(0) { $0 + $1.needs } }
    var works: Int { all.values.reduce(0) { $0 + $1.works } }
    var latest: Date? { all.values.map(\.at).max() }
    /// One that was not reached for longer than the others.
    var missed: AgentCount? {
        guard let latest, let oldest = all.values.min(by: { $0.at < $1.at }), latest.timeIntervalSince(oldest.at) >= 45 * 60 else { return nil }
        return oldest
    }

    private static var file: URL? { FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: Shared.group)?.appending(path: "counts.json") }

    static func read() -> AgentCounts {
        guard let file, let data = try? Data(contentsOf: file) else { return AgentCounts() }
        return (try? JSONDecoder().decode(AgentCounts.self, from: data)) ?? AgentCounts()
    }

    func write() {
        guard let file = Self.file, let data = try? JSONEncoder().encode(self) else { return }
        // Also while the phone is locked, as it is refreshed then.
        try? data.write(to: file, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }
}
