import BackgroundTasks
import LocalAuthentication
import Network
import SwiftUI
import UserNotifications

@main
struct TiveApp: App {
    @UIApplicationDelegateAdaptor private var delegate: Delegate
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            Root().environment(delegate.store).environment(delegate.nav)
                .preferredColorScheme(delegate.store.prefs.scheme)
                // From any website or app, and so only a question.
                .onOpenURL { url in
                    // From the widget.
                    if url.host() == "agents" { return delegate.store.wantsAgents = true }
                    if let problem = delegate.store.askToPair(url.absoluteString) { delegate.store.toast = problem }
                }
        }
        .onChange(of: phase) { _, phase in delegate.changed(phase) }
        .backgroundTask(.appRefresh(countTask)) {
            await askForCounts()
            await delegate.store.refreshCounts()
        }
    }
}

private let countTask = "app.tive.counts"

/// The system decides when, and whether at all.
@Sendable private func askForCounts() async {
    let next = BGAppRefreshTaskRequest(identifier: countTask)
    next.earliestBeginDate = .now.addingTimeInterval(30 * 60)
    try? BGTaskScheduler.shared.submit(next)
}

final class Delegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    let store = Store(), nav = Navigator()
    private let network = NWPathMonitor()
    private var left: Date?
    private var staying = UIBackgroundTaskIdentifier.invalid

    func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        nav.locked = store.prefs.lock && canLock()
        store.start()
        UNUserNotificationCenter.current().delegate = self
        // Coming back to a network is the moment to try again, not some seconds later.
        network.pathUpdateHandler = { [store] path in if path.status == .satisfied && store.visible { store.wake() } }
        network.start(queue: .main)
        return true
    }

    func changed(_ phase: ScenePhase) {
        switch phase {
        case .active:
            #if targetEnvironment(simulator)
            takeOtherSize()
            #endif
            nav.covered = false
            // What was kept from the share sheet of another app.
            if nav.sheet == nil, let shared = Shared.waiting().first { nav.sheet = .share(shared) }
            if store.visible { return }
            store.visible = true
            // A look at another app does not lock it.
            if let left, left.timeIntervalSinceNow < -60, store.prefs.lock, canLock() { nav.locked = true }
            release()
            store.wake()
            store.openFirst()
            if let open = store.open {
                store.unseen.remove(open)
                if store.sessions.contains(where: { $0.sid == open && $0.unread }) { store.request("mark", ["sid": open, "unread": false]) }
            }
        case .inactive:
            // The picture that the system takes for its list of apps says as little as the lock does.
            nav.covered = store.prefs.lock
        case .background:
            // Drawn anew in any case, as it says when this was so.
            store.count(leaving: true)
            Task { await askForCounts() }
            store.visible = false
            store.voice.leave()
            left = .now
            store.keep()
            // What waits for an answer there is worth a notification.
            store.away()
            // The system lets it go on for half a minute, in which an agent may well finish.
            staying = UIApplication.shared.beginBackgroundTask { [weak self] in self?.release() }
        @unknown default: break
        }
    }

    private func release() {
        if staying == .invalid { return }
        UIApplication.shared.endBackgroundTask(staying)
        staying = .invalid
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse, withCompletionHandler done: @escaping () -> Void) {
        let about = response.notification.request.content.userInfo
        let said = Notices.Said(about)
        // What was typed there is an answer when a question waits for words, and
        // what comes next otherwise, which the computer decides.
        let typed = (response as? UNTextInputNotificationResponse)?.userText
        let tapped = response.actionIdentifier.hasPrefix("UN") ? nil : response.actionIdentifier
        if typed != nil || tapped != nil {
            let answer = Notices.Said(sid: said.sid, dialog: said.dialog, value: typed == nil ? tapped : nil,
                                      text: typed, title: said.title, computer: said.computer, locked: said.locked)
            return store.answerOnNotice(answer, done: done)
        }
        store.show(said.sid, of: said.computer)
        done()
    }
}

/// Without a code on the phone there is nothing to ask for.
func canLock() -> Bool { LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: nil) }

func askWhoItIs(_ onKnown: @escaping () -> Void) {
    LAContext().evaluatePolicy(.deviceOwnerAuthentication, localizedReason: "Open Tive") { known, _ in
        if known { DispatchQueue.main.async(execute: onKnown) }
    }
}

/// Nothing is behind the lock that could still be typed into.
struct Root: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav

    var body: some View {
        ZStack {
            if nav.locked {
                VStack(spacing: 4) {
                    Text("Tive").type(30, .ink, .semibold)
                    Text("Locked").type(15, .muted).padding(.bottom, 20)
                    Pill("Unlock", primary: true, onTap: unlock)
                }.frame(maxWidth: .infinity, maxHeight: .infinity).background(Color.canvas).onAppear(perform: unlock)
            } else {
                Main()
            }
            if nav.covered && !nav.locked { Color.canvas.ignoresSafeArea() }
        }
    }

    private func unlock() { askWhoItIs { nav.locked = false } }
}

#if targetEnvironment(simulator)
/// In the simulator of a phone, what it looks like on a tablet: `SIMCTL_CHILD_TIVE_ROOM=820x1180 xcrun simctl launch ..`.
func takeOtherSize() {
    let asked = ProcessInfo.processInfo.environment["TIVE_ROOM"]?.split(separator: "x").compactMap { Double($0) } ?? []
    guard asked.count == 2, let window = (UIApplication.shared.connectedScenes.first as? UIWindowScene)?.windows.first else { return }
    let screen = window.screen.bounds, by = min(screen.width / asked[0], screen.height / asked[1])
    window.transform = .identity
    window.bounds = CGRect(x: 0, y: 0, width: asked[0], height: asked[1])
    window.center = CGPoint(x: screen.midX, y: screen.midY)
    window.transform = CGAffineTransform(scaleX: by, y: by)
}
#endif
