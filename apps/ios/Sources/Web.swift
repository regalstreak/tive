import SwiftUI
import UniformTypeIdentifiers
import WebKit

// Many sites send whoever says to be part of an app a page for phones of long ago, or do not let them log in.
private let safari = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1"

/// Lets the browser in at the ports of the computer, and is said to nobody else: see `guard.rs`.
private let withKey = safari + " Tive/" + Core.call("browser_key").str

private func isOfComputer(_ url: URL?) -> Bool { url?.scheme == "http" && ["localhost", "127.0.0.1"].contains(url?.host()) }

/// A page of the browser. Its view is there while the browser is, once it was looked at.
@Observable final class WebTab: NSObject, Identifiable, WKNavigationDelegate, WKUIDelegate, WKDownloadDelegate {
    let id = UUID()
    fileprivate(set) var web: WKWebView?
    /// As on the computer.
    fileprivate(set) var address = ""
    private(set) var title = ""
    private(set) var canGoBack = false
    private(set) var progress = 1.0
    /// Why the page is not there, in words.
    private(set) var problem: String?
    /// Its first page can be seen.
    private(set) var painted = false

    @ObservationIgnored fileprivate weak var opener: WebTab?
    @ObservationIgnored private let store: Store
    @ObservationIgnored private unowned let tabs: WebTabs
    @ObservationIgnored private var watching: [NSKeyValueObservation] = []
    /// Ports that could not be the same here as there.
    @ObservationIgnored private var moved: [Int: Int] = [:]
    /// Where it was let go to last, also if nothing of it was shown: it may only send elsewhere.
    @ObservationIgnored private var last: URL?
    /// The port of the computer that was on screen last.
    @ObservationIgnored private var home: Int?
    /// Until when a tap counts as asking for a download.
    @ObservationIgnored private var tapped = Date.distantPast
    @ObservationIgnored private var saving: [ObjectIdentifier: (URL, String)] = [:]
    /// Holds a page's file picker until it answers.
    @ObservationIgnored private var panel: Panel?

    var name: String { title.isEmpty ? URL(string: address)?.host() ?? "New tab" : title }

    fileprivate init(_ store: Store, _ tabs: WebTabs) { (self.store, self.tabs) = (store, tabs) }

    fileprivate func make(_ configuration: WKWebViewConfiguration? = nil) -> WKWebView {
        if let web { return web }
        let configuration = configuration ?? {
            let made = WKWebViewConfiguration()
            made.allowsInlineMediaPlayback = true
            return made
        }()
        let made = WKWebView(frame: .zero, configuration: configuration)
        (made.navigationDelegate, made.uiDelegate, made.allowsBackForwardNavigationGestures) = (self, self, false)
        (made.isOpaque, made.backgroundColor, made.underPageBackgroundColor) = (false, .clear, UIColor(.canvas))
        watching = [
            made.observe(\.estimatedProgress) { [weak self] web, _ in self?.progress = web.estimatedProgress },
            made.observe(\.title) { [weak self] web, _ in self?.look(web) }, made.observe(\.url) { [weak self] web, _ in self?.look(web) },
            made.observe(\.canGoBack) { [weak self] web, _ in self?.canGoBack = web.canGoBack },
        ]
        made.customUserAgent = safari
        web = made
        return made
    }

    fileprivate func end() {
        watching = []
        web?.stopLoading()
        (web, canGoBack, painted, progress) = (nil, false, false, 1)
    }

    /// And back to how it is called there, for showing it.
    private func there(_ url: URL) -> String {
        guard isOfComputer(url), let port = moved[url.port ?? 80], var parts = URLComponents(url: url, resolvingAgainstBaseURL: false) else { return url.absoluteString }
        parts.port = port
        return parts.string ?? url.absoluteString
    }

    private func look(_ web: WKWebView) {
        guard problem == nil, let url = web.url, url.scheme?.hasPrefix("http") == true else { return }
        // Until it is there, an address is only wanted, and may belong to somebody else.
        if !web.isLoading || painted { address = there(url) }
        title = web.title ?? ""
    }

    func visit(_ to: String) {
        guard let url = URL(string: to) else { return }
        putKeyboardAway()
        let web = make()
        (address, problem, title) = (to, nil, "")
        Task {
            let url = await here(url)
            // It may have been closed meanwhile.
            if self.web !== web { return }
            web.customUserAgent = isOfComputer(url) ? withKey : safari
            web.load(URLRequest(url: url))
        }
    }

    func again() { if problem == nil, let web { web.reload() } else { visit(address) } }

    /// While a page hangs, the reload glyph becomes a stop.
    func stop() { problem = nil; progress = 1; web?.stopLoading() }

    func back() {
        problem = nil
        web?.goBack()
    }

    /// The address to load here for one of the computer.
    private func here(_ url: URL) async -> URL {
        guard isOfComputer(url), var parts = URLComponents(url: url, resolvingAgainstBaseURL: false) else { return url }
        let port = url.port ?? 80
        // One that was moved already is an address of here.
        if moved[port] != nil { return url }
        // Pages ask other ports too, as for their data, and nobody tells us of that. So those that answer are all led here.
        let others = (store.servers ?? []).map(\.port).filter { $0 != port }
        let port_ = await Task.detached { () -> Int? in
            others.prefix(24).forEach { _ = Store.forward($0) }
            return Store.forward(port)
        }.value
        guard let found = port_ else { return url }
        if found != port { moved[found] = port }
        parts.port = found
        return parts.url ?? url
    }

    private func fail(_ error: Error, _ url: URL?) {
        let error = error as NSError
        // Another page took its place, or it became a download.
        if error.code == NSURLErrorCancelled || (error.domain == "WebKitErrorDomain" && error.code == 102) { return }
        let url = error.userInfo[NSURLErrorFailingURLErrorKey] as? URL ?? url, host = url?.host() ?? "The website"
        if let url { address = there(url) }
        problem = isOfComputer(url) ? !store.connected ? "Your computer cannot be reached right now"
            : error.code == NSURLErrorTimedOut ? "\(host) took too long to answer"
            : "Nothing answers at port \(url.flatMap { moved[$0.port ?? 80] ?? $0.port } ?? 80) of your computer. Is the server running?" : {
                switch error.code {
                case NSURLErrorNotConnectedToInternet: "This phone is offline"
                case NSURLErrorCannotFindHost, NSURLErrorDNSLookupFailed: "There is no website called \(host), or this phone is offline"
                case NSURLErrorCannotConnectToHost: "\(host) does not take the connection"
                case NSURLErrorTimedOut: "\(host) took too long to answer"
                case NSURLErrorHTTPTooManyRedirects: "\(host) keeps sending the browser in circles"
                case NSURLErrorSecureConnectionFailed: "No safe connection to \(host) could be made"
                case NSURLErrorServerCertificateHasBadDate, NSURLErrorServerCertificateNotYetValid: "Not safe: the certificate of \(host) has run out"
                case NSURLErrorServerCertificateUntrusted, NSURLErrorServerCertificateHasUnknownRoot: "Not safe: the certificate of \(host) is from nobody this phone trusts"
                default: "The connection to \(host) was lost"
                }
            }()
    }

    func webView(_ web: WKWebView, didCommit navigation: WKNavigation!) {
        (painted, problem) = (true, nil)
        // Clear only until there is a page: one that says no colour of its own is black on white, not black on ours.
        web.isOpaque = true
        if isOfComputer(web.url) { home = web.url?.port ?? 80 } else { web.customUserAgent = safari }
        look(web)
    }

    func webView(_ web: WKWebView, didFinish navigation: WKNavigation!) { look(web) }
    func webView(_ web: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { fail(error, web.url) }
    func webView(_ web: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { fail(error, web.url) }

    /// What draws the pages ended, by itself or as memory was short.
    func webViewWebContentProcessDidTerminate(_ web: WKWebView) { problem = "It stopped working" }

    func webView(_ web: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
        guard let url = action.request.url else { return .cancel }
        if action.navigationType == .linkActivated { tapped = .now }
        if action.shouldPerformDownload { return .download }
        // Mail addresses and the like open where they belong, when tapped.
        if ["mailto", "tel", "sms"].contains(url.scheme), action.navigationType == .linkActivated { await UIApplication.shared.open(url); return .cancel }
        guard ["http", "https", "about", "blob", "data"].contains(url.scheme) else { return .cancel }
        // Without a frame it is for another tab, which gets to decide itself.
        guard action.targetFrame?.isMainFrame == true else { return .allow }
        let hasKey = web.customUserAgent == withKey
        if !isOfComputer(url) {
            if !hasKey { last = url; return .allow }
            // The key stays behind. What a form sends cannot be sent again, so there it is taken away afterwards.
            if action.request.httpMethod != "GET" { last = url; return .allow }
            web.customUserAgent = safari
            web.load(action.request)
            return .cancel
        }
        // Leads to another port of the computer, or back to it from a website.
        if !hasKey, !(await mayReach(url)) { return .cancel }
        let led = await here(url)
        if hasKey && led == url { last = url; return .allow }
        web.customUserAgent = withKey
        web.load(URLRequest(url: led))
        return .cancel
    }

    /// Whether a website may send the browser to the computer. Back to where it came from is how logins end.
    private func mayReach(_ url: URL) async -> Bool {
        let port = url.port ?? 80, from = last ?? opener?.last
        if port == home || from == nil || isOfComputer(from) { return true }
        let site = "\(from?.scheme ?? "")://\(from?.host() ?? "")"
        return await withCheckedContinuation { answer in
            let detail = "Whatever answers at that port will do what this address says: \(plain(url.absoluteString, 200))"
            store.questions.append(Question(title: "\(siteName(site)) wants to open localhost:\(port) of your computer", detail: detail, yes: "Open", no: "Don’t open", kind: .reach, onNo: { answer.resume(returning: false) }) { answer.resume(returning: true) })
        }
    }

    func webView(_ web: WKWebView, decidePolicyFor response: WKNavigationResponse) async -> WKNavigationResponsePolicy {
        let attached = (response.response as? HTTPURLResponse)?.value(forHTTPHeaderField: "Content-Disposition")?.lowercased().hasPrefix("attachment") == true
        return attached || !response.canShowMIMEType ? .download : .allow
    }

    func webView(_ web: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        // A page may open others only on a tap, which WebKit sees to.
        let tab = tabs.add(self)
        tab.moved = moved
        (tab.tapped, tapped) = (tapped, .distantPast)
        return tab.make(configuration)
    }

    func webViewDidClose(_ web: WKWebView) { tabs.close(self) }

    // MARK: What a page says and asks

    private func ask(_ message: String, _ field: String? = nil, cancel: Bool, _ done: @escaping (String?) -> Void) {
        let alert = UIAlertController(title: name, message: plain(message, 2000), preferredStyle: .alert)
        if let field { alert.addTextField { $0.text = field } }
        if cancel { alert.addAction(UIAlertAction(title: "Cancel", style: .cancel) { _ in done(nil) }) }
        alert.addAction(UIAlertAction(title: "OK", style: .default) { _ in done(alert.textFields?.first?.text ?? "") })
        var top = web?.window?.rootViewController
        while let next = top?.presentedViewController { top = next }
        // Without an answer, the page would wait for ever.
        if let top { top.present(alert, animated: true) } else { done(nil) }
    }

    func webView(_ web: WKWebView, runJavaScriptAlertPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo, completionHandler done: @escaping () -> Void) { ask(message, cancel: false) { _ in done() } }
    func webView(_ web: WKWebView, runJavaScriptConfirmPanelWithMessage message: String, initiatedByFrame frame: WKFrameInfo, completionHandler done: @escaping (Bool) -> Void) { ask(message, cancel: true) { done($0 != nil) } }
    func webView(_ web: WKWebView, runJavaScriptTextInputPanelWithPrompt prompt: String, defaultText: String?, initiatedByFrame frame: WKFrameInfo, completionHandler done: @escaping (String?) -> Void) { ask(prompt, defaultText ?? "", cancel: true, done) }

    /// An `<input type="file">` gets the phone's file picker, as on the other apps. WebKit offers this from 18.4.
    @available(iOS 18.4, *)
    func webView(_ web: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters, initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping ([URL]?) -> Void) {
        let picker = UIDocumentPickerViewController(forOpeningContentTypes: [.item], asCopy: true)
        picker.allowsMultipleSelection = parameters.allowsMultipleSelection
        let panel = Panel { [weak self] urls in self?.panel = nil; completionHandler(urls) }
        self.panel = panel
        picker.delegate = panel
        var top = web.window?.rootViewController
        while let next = top?.presentedViewController { top = next }
        if let top { top.present(picker, animated: true) } else { completionHandler(nil) }
    }

    // MARK: Downloads

    func webView(_ web: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) { download.delegate = self }
    func webView(_ web: WKWebView, navigationResponse: WKNavigationResponse, didBecome download: WKDownload) { download.delegate = self }

    func download(_ download: WKDownload, decideDestinationUsing response: URLResponse, suggestedFilename: String, completionHandler done: @escaping (URL?) -> Void) {
        let suggested = plain(suggestedFilename.replacing("/", with: "_"), 120), name = suggested.hasPrefix(".") ? "_" + suggested : suggested
        // A refusal would be saved as if it was the file.
        if let status = (response as? HTTPURLResponse)?.statusCode, !(200..<300).contains(status) { store.toast = "Could not save \(name)"; return done(nil) }
        let start = { [self] in
            let place = URL.temporaryDirectory.appending(path: UUID().uuidString)
            saving[ObjectIdentifier(download)] = (place, name)
            store.toast = "Saving \(name) to Files"
            done(place)
        }
        if saving.count >= 3 { store.toast = "\(name) was not saved: 3 downloads are still running"; return done(nil) }
        // Without a tap, a page has to ask, and does so once.
        let isMeant = tapped.timeIntervalSinceNow > -10
        tapped = .distantPast
        if isMeant { return start() }
        let from = web?.url.map { "\($0.scheme ?? "")://\($0.host() ?? "")" } ?? ""
        if tabs.refused.contains(from) || store.questions.contains(where: { $0.kind == .save }) { return done(nil) }
        let facts = [Question.Fact(name: "File", value: name, exact: false), .init(name: "From", value: plain(response.url?.host() ?? "", 300), exact: true)]
        let detail = "You did not tap anything for this. If you say no, this website cannot ask again until you leave the browser."
        store.questions.append(Question(title: "\(siteName(from)) wants to save a file", detail: detail, yes: "Save", no: "Don’t save", facts: facts, kind: .save, onNo: { [tabs] in tabs.refused.insert(from); done(nil) }, onYes: start))
    }

    func downloadDidFinish(_ download: WKDownload) {
        guard let (place, name) = saving.removeValue(forKey: ObjectIdentifier(download)) else { return }
        store.toast = (try? FileManager.default.moveItem(at: place, to: Saves.free(name))) != nil ? "Saved \(name) to Files" : "Could not save \(name)"
    }

    func download(_ download: WKDownload, didFailWithError error: Error, resumeData: Data?) {
        if let (_, name) = saving.removeValue(forKey: ObjectIdentifier(download)) { store.toast = "Could not save \(name)" }
    }
}

/// The tabs of a project. There is always one.
@Observable final class WebTabs {
    /// By folder, so that coming back is no start over; only the folders looked at last are kept.
    nonisolated(unsafe) private static var projects: [String: WebTabs] = [:]
    nonisolated(unsafe) private static var order: [String] = []

    static func of(_ folder: String, _ store: Store) -> WebTabs {
        if let known = projects[folder] {
            order.removeAll { $0 == folder }
            order.append(folder)
            return known
        }
        let made = WebTabs(store)
        projects[folder] = made
        order.removeAll { $0 == folder }
        order.append(folder)
        while order.count > 4 {
            let old = order.removeFirst()
            projects.removeValue(forKey: old)?.all.forEach { $0.end() }
        }
        return made
    }

    private(set) var all: [WebTab] = []
    var chosen: UUID?
    /// Sites that were told not to save anything by themselves, until the browser is left.
    @ObservationIgnored var refused: Set<String> = []
    @ObservationIgnored private let store: Store

    private init(_ store: Store) { self.store = store; add() }

    var tab: WebTab { all.first { $0.id == chosen } ?? all[0] }

    /// A new one, after the chosen.
    @discardableResult func add(_ opener: WebTab? = nil) -> WebTab {
        let tab = WebTab(store, self)
        tab.opener = opener
        all.insert(tab, at: all.firstIndex { $0.id == chosen }.map { $0 + 1 } ?? all.count)
        chosen = tab.id
        return tab
    }

    func close(_ tab: WebTab) {
        guard let at = all.firstIndex(where: { $0.id == tab.id }) else { return }
        tab.end()
        all.remove(at: at)
        if all.isEmpty { chosen = nil; add() }
        if chosen == tab.id { chosen = all.first { $0.id == tab.opener?.id }?.id ?? all[min(at, all.count - 1)].id }
    }

    func leave() {
        all.forEach { $0.end() }
        refused = []
        // Other apps on the phone could use the ports as well.
        store.stopForwarding()
        store.questions.filter { $0.kind == .save || $0.kind == .reach }.forEach { store.answer($0, false) }
    }
}

/// The page waits for this; it is let go of once the picker is done.
private final class Panel: NSObject, UIDocumentPickerDelegate {
    private let done: ([URL]?) -> Void

    init(_ done: @escaping ([URL]?) -> Void) { self.done = done }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) { done(urls) }
    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) { done(nil) }
}

private struct WebScreen: UIViewRepresentable {
    let web: WKWebView

    func makeUIView(context: Context) -> WKWebView { web }
    func updateUIView(_ view: WKWebView, context: Context) {}
}

struct WebPage: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    @State private var typed = ""
    /// Where the next tab comes in from.
    @State private var side: CGFloat = 1
    @FocusState private var focused: Bool

    var body: some View {
        let tabs = WebTabs.of(store.meta.cwd ?? "", store), tab = tabs.tab
        VStack(spacing: 0) {
            // One page needs no tab, and the tools above already have theirs.
            if tabs.all.count > 1 { HStack(spacing: 0) {
                TabStrip(all: tabs.all, chosen: tab.id, name: \.name, closing: "Close this tab", onChoose: { next in
                    let at = { id in tabs.all.firstIndex { $0.id == id } ?? 0 }
                    side = at(next.id) < at(tab.id) ? -1 : 1
                    withAnimation(.glide) { tabs.chosen = next.id }
                }, onClose: tabs.close) { if !tab.address.isEmpty { tabs.add() } }
                Spacer(minLength: 0)
            } }
            VStack(spacing: 0) {
            HStack(spacing: 0) {
                if tab.canGoBack { RoundButton("back", "Back", onTap: tab.back) } else { Color.clear.frame(width: 8, height: 44) }
                TextField("", text: $typed, prompt: Text("Port, address or search").foregroundStyle(Color.faint)).type(15).tint(.accent).focused($focused).accessibilityLabel("Port, address or search")
                    .keyboardType(.webSearch).textInputAutocapitalization(.never).autocorrectionDisabled().submitLabel(.go).onSubmit { if let to = Tive.address(typed) { tab.visit(to) } }
                    .padding(.leading, 15).padding(.trailing, tab.web == nil ? 15 : 42).frame(height: 38).lit(focused ? .typing : .well, 19)
                    .overlay(alignment: .trailing) {
                        if tab.web != nil {
                            if tab.progress < 1 && tab.problem == nil { RoundButton("close", "Stop", glyph: 15, color: .muted, onTap: tab.stop) }
                            else { RoundButton("reload", "Reload", glyph: 17, color: .muted, onTap: tab.again) }
                        }
                    }
                if tab.web != nil {
                    RoundButton("camera", "Add a picture of it to the message") { picture(tab) }
                    if tabs.all.count == 1 { RoundButton("plus", "New tab") { tabs.add() } }
                }
            }.padding(.leading, 2).padding(.trailing, 10)
            GeometryReader { room in if tab.progress < 1 && tab.web != nil && tab.problem == nil { Color.accent.frame(width: room.size.width * tab.progress) } }.frame(height: 2).padding(.top, 6)
            ZStack {
                if let web = tab.web { WebScreen(web: web).id(tab.id)
                    .transition(.asymmetric(insertion: .offset(x: 14 * side).combined(with: .opacity), removal: .offset(x: -14 * side).combined(with: .opacity))) }
                if let problem = tab.problem { failed(problem, tab).transition(.opacity) } else if tab.address.isEmpty { servers(tab) } else if !tab.painted { Color.canvas }
            }.frame(maxHeight: .infinity).animation(.glide, value: tab.id)
            }.background(Color.canvas.ignoresSafeArea(edges: .bottom))
        }
        .onChange(of: [tab.id.uuidString, tab.address], initial: true) { if !focused { typed = tab.address } }
        .onChange(of: focused) {
            // After the tap has put the cursor somewhere.
            if focused { DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) { UIApplication.shared.sendAction(#selector(UIResponder.selectAll(_:)), to: nil, from: nil, for: nil) } } else { typed = tab.address }
        }
        .onChange(of: [store.meta.cwd ?? "", "\(store.connected)"], initial: true) { store.command("servers") }
        // A tab from before loads again once it is looked at.
        .onChange(of: [tab.id.uuidString, "\(store.connected)"], initial: true) { if store.connected && tab.web == nil && !tab.address.isEmpty && tab.problem == nil { tab.visit(tab.address) } }
        .modifier(Wanted(tabs: tabs))
        .onDisappear { tabs.leave() }
    }

    private func picture(_ tab: WebTab) {
        tab.web?.takeSnapshot(with: nil) { image, _ in
            guard let bytes = image?.pngData(), let file = outgoing("page.jpg", bytes) else { return }
            store.draft.files.append(file)
            store.draft.put((store.draft.text + " \(tab.address) ").trimmingCharacters(in: .whitespaces) + " ")
            nav.leave()
        }
    }

    private func failed(_ why: String, _ tab: WebTab) -> some View {
        VStack(spacing: 5) {
            Text("This page did not load").type(17, .ink, .medium)
            Text(why).type(15, .muted).multilineTextAlignment(.center).padding(.bottom, 15)
            Pill("Try again") { tab.visit(tab.address) }
        }.padding(32).frame(maxWidth: .infinity, maxHeight: .infinity).background(Color.canvas)
    }

    /// Instead of an empty page: what runs on the computer.
    @ViewBuilder private func servers(_ tab: WebTab) -> some View {
        let servers = store.servers ?? []
        if servers.isEmpty {
            VStack(spacing: 5) {
                if store.servers == nil { Working() } else {
                    Text("Nothing is running yet").type(17, .ink, .medium)
                    Text("Start your app, in the terminal or by asking the agent, and it shows up here").type(15, .muted).multilineTextAlignment(.center).padding(.bottom, 15)
                    Pill("Look again") { store.command("servers") }
                }
            }.padding(24).frame(maxWidth: .infinity, maxHeight: .infinity).background(Color.canvas)
        } else {
            // Those of this project first, as one of them is what was meant.
            let ours = servers.filter(\.ours), others = servers.filter { !$0.ours }
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if !ours.isEmpty { some("This project", ours, tab) }
                    if !others.isEmpty { some(ours.isEmpty ? "Running on your computer" : "Also running", others, tab) }
                }.padding(.horizontal, 8).padding(.vertical, 6)
            }.background(Color.canvas)
        }
    }

    @ViewBuilder private func some(_ title: String, _ servers: [Server], _ tab: WebTab) -> some View {
        Text(title).type(13, .muted, .medium).padding(EdgeInsets(top: 14, leading: 12, bottom: 4, trailing: 0))
        ForEach(servers) { server in
            HStack(spacing: 12) {
                Icon("globe", 18, server.ours ? .added : .faint)
                Text(verbatim: "localhost:\(server.port)").type(16)
                Spacer()
                Text(server.name).type(13.5, .faint).lineLimit(1)
            }.padding(.horizontal, 12).frame(height: 48).press { tab.visit("http://localhost:\(server.port)") }
        }
    }
}

/// Opens a page that was asked for elsewhere, such as in a terminal.
private struct Wanted: ViewModifier {
    @Environment(Store.self) private var store
    let tabs: WebTabs

    func body(content: Content) -> some View {
        content.onChange(of: store.wantsPage, initial: true) {
            guard let page = store.wantsPage else { return }
            store.wantsPage = nil
            // One that is open already is not opened again.
            let same = { (one: String) in one.hasSuffix("/") ? String(one.dropLast()) : one }
            if let known = tabs.all.first(where: { !$0.address.isEmpty && same($0.address) == same(page) }) { tabs.chosen = known.id; return }
            if !tabs.tab.address.isEmpty { tabs.add() }
            tabs.tab.visit(page)
        }
    }
}
