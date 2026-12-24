import Foundation

/// The core, written in Rust and shared with the other apps. See `crates/tive-mobile`.
enum Core {
    private static let queue = DispatchQueue(label: "tive.updates", qos: .userInitiated)
    nonisolated(unsafe) private static var listener: ((String) -> Void)?

    /// `listener` gets a JSON array of what changed, in order, and not on the main thread.
    static func start(folder: String, name: String, listener: @escaping (String) -> Void) {
        self.listener = listener
        tive_start(folder, name) { updates in
            guard let updates else { return }
            let text = String(cString: updates)
            Core.queue.async { Core.listener?(text) }
        }
    }

    @discardableResult
    static func call(_ what: String, _ fields: [String: Any?] = [:]) -> J {
        var call: [String: Any] = fields.compactMapValues { $0 }
        call["do"] = what
        guard let data = try? JSONSerialization.data(withJSONObject: call), let answer = tive_call(String(decoding: data, as: UTF8.self)) else {
            return J(nil)
        }
        defer { tive_free(answer) }
        return J.parse(String(cString: answer))
    }
}

/// JSON to read from. Whatever is not there is empty.
struct J {
    let any: Any?

    init(_ any: Any?) { self.any = any is NSNull ? nil : any }

    static func parse(_ text: String) -> J {
        J(try? JSONSerialization.jsonObject(with: Data(text.utf8), options: .fragmentsAllowed))
    }

    subscript(_ key: String) -> J { J((any as? [String: Any])?[key]) }
    subscript(_ index: Int) -> J { J((any as? [Any]).flatMap { index < $0.count ? $0[index] : nil }) }

    var text: String? { any as? String }
    var str: String { text ?? "" }
    var number: Double? { (any as? NSNumber)?.doubleValue }
    var int: Int { (any as? NSNumber)?.intValue ?? 0 }
    var flag: Bool { (any as? NSNumber)?.boolValue ?? false }
    var list: [J] { (any as? [Any])?.map { J($0) } ?? [] }
    var isThere: Bool { any != nil }
}
