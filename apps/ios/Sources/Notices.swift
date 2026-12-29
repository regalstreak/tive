import UserNotifications

/// Says when an agent is done or waits, and takes an answer where it is.
enum Notices {
    /// What an answer of a notification is about, kept with it.
    struct Said {
        let sid: String
        /// The question that was asked, so that one that is closed is not answered.
        let dialog: String?
        /// One of its answers, tapped.
        let value: String?
        /// What was typed, which is the next message when nothing is asked.
        let text: String?
        let title: String
        let computer: String?
        let locked: Bool

        var about: [String: Any] {
            ["sid": sid, "dialog": dialog ?? "", "value": value ?? "", "title": title,
             "computer": computer ?? "", "locked": locked]
        }

        init(_ about: [AnyHashable: Any]) {
            sid = about["sid"] as? String ?? ""
            dialog = (about["dialog"] as? String).flatMap { $0.isEmpty ? nil : $0 }
            value = (about["value"] as? String).flatMap { $0.isEmpty ? nil : $0 }
            title = about["title"] as? String ?? ""
            computer = (about["computer"] as? String).flatMap { $0.isEmpty ? nil : $0 }
            locked = about["locked"] as? Bool ?? false
            text = nil
        }

        init(sid: String, dialog: String?, value: String?, text: String?, title: String, computer: String?, locked: Bool) {
            self.sid = sid
            self.dialog = dialog
            self.value = value
            self.text = text
            self.title = title
            self.computer = computer
            self.locked = locked
        }
    }

    /// The one that a notification of Tive is made of, which is its answers.
    static let key = "tive"
    /// The one for what is typed there.
    static let typed = "tive-typing"

    static func ask(_ onAnswer: @escaping (Bool) -> Void) {
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { granted, _ in
            DispatchQueue.main.async { onAnswer(granted) }
        }
    }

    /// `locked` if Tive asks who it is, which nobody could tell from what is said here.
    static func finished(_ sid: String, _ title: String, _ text: String, locked: Bool, computer: String?, dialog: Dialog?) {
        let said = Said(sid: sid, dialog: dialog?.id, value: nil, text: nil, title: title, computer: computer, locked: locked)
        let content = UNMutableNotificationContent()
        content.title = locked ? "Tive" : title
        content.body = locked ? "An agent is done or needs you" : text
        content.sound = .default
        content.userInfo = said.about
        // Its answers would say what was asked.
        content.categoryIdentifier = category(locked ? nil : dialog, locked: locked)
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: sid, content: content, trigger: nil))
    }

    private nonisolated(unsafe) static var known: [UNNotificationCategory] = []

    /// Somewhere to answer from: what the agent offers, and words of one's own.
    private static func category(_ dialog: Dialog?, locked: Bool) -> String {
        let name = dialog.map { "ask-\($0.id)" } ?? (locked ? key + "-locked" : key)
        // With Tive locked, nothing is answered before the phone is unlocked.
        let options: UNNotificationActionOptions = locked ? [.authenticationRequired] : []
        var actions: [UNNotificationAction]
        if let dialog, dialog.method != "input", !dialog.options.isEmpty {
            actions = dialog.options.prefix(3).map { option in
                UNNotificationAction(identifier: option, title: option, options: options)
            }
        } else {
            actions = []
        }
        actions.append(UNTextInputNotificationAction(
            identifier: typed, title: dialog == nil ? "Reply" : "Answer",
            options: options, textInputButtonTitle: "Send", textInputPlaceholder: "Say something",
        ))
        let found = UNNotificationCategory(identifier: name, actions: actions, intentIdentifiers: [], options: [])
        // Those of the ones that are still there stay, or they would lose their answers.
        known.removeAll { $0.identifier == name }
        known = known.suffix(30) + [found]
        UNUserNotificationCenter.current().setNotificationCategories(Set(known))
        return name
    }

    /// What a program in a terminal has to say.
    static func program(_ terminal: String, _ name: String, _ text: String, locked: Bool) {
        let content = UNMutableNotificationContent()
        (content.title, content.body) = locked ? ("Tive", "A program in a terminal has news") : (name, text)
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: "terminal " + terminal, content: content, trigger: nil))
    }

    /// What came of an answer: `why` when it did not get through.
    static func told(_ said: Said, _ why: String?) {
        let content = UNMutableNotificationContent()
        content.title = said.title.isEmpty ? "Tive" : said.title
        content.body = switch why {
        case nil: said.value ?? "Sent"
        case "unreachable": "Your computer could not be reached"
        case let why?: "Not sent: \(why)"
        }
        content.userInfo = said.about
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: said.sid, content: content, trigger: nil))
    }

    static func clear(_ sid: String) { UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: [sid]) }
    static func clearAll() { UNUserNotificationCenter.current().removeAllDeliveredNotifications() }
}
