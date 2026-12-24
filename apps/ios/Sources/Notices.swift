import UserNotifications

/// Says when an agent is done or waits.
enum Notices {
    static func ask(_ onAnswer: @escaping (Bool) -> Void) {
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { granted, _ in
            DispatchQueue.main.async { onAnswer(granted) }
        }
    }

    /// `locked` if Tive asks who it is, which nobody could tell from what is said here.
    static func finished(_ sid: String, _ title: String, _ text: String, locked: Bool, computer: String?) {
        let content = UNMutableNotificationContent()
        content.title = locked ? "Tive" : title
        content.body = locked ? "An agent is done or needs you" : text
        content.sound = .default
        content.userInfo = ["sid": sid, "computer": computer ?? ""]
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: sid, content: content, trigger: nil))
    }

    static func clear(_ sid: String) { UNUserNotificationCenter.current().removeDeliveredNotifications(withIdentifiers: [sid]) }
    static func clearAll() { UNUserNotificationCenter.current().removeAllDeliveredNotifications() }
}
