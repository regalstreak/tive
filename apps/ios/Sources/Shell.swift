import SwiftUI

/// The tabs of the Mac app's side panel.
enum Tool: Int, CaseIterable, Identifiable {
    case changes, files, browser, terminal, plugins
    var id: Int { rawValue }
    var icon: String { ["changes", "folder", "globe", "terminal", "puzzle"][rawValue] }
    var title: String { ["Changes", "Files", "Browser", "Terminal", "Blocks"][rawValue] }
}

/// Full pages that slide over the chat.
enum Place: Equatable { case tools, settings, schedules, agents, pair }

/// What rises from the bottom.
enum Sheet: Identifiable {
    case models, sending, prompts(String?), issues, compare, server(String?), skills, looks(Bool), add, folders, usage, dictation, chat(Session), said(Message), project(String), queued(Queued), live(String), menu(ItemMenu)
    /// Everything that is open in the project, what one can do with a block, and with a tab.
    case open, arrange(OpenBlock), tab(Int)
    /// The keys above the keyboard, and what text in a terminal looks like.
    case keys, terminalText, newAgent
    /// Those one can go to.
    case computers, accounts
    /// Something of another app, for a chat to be chosen.
    case share(Shared)

    var id: String {
        switch self {
        case .chat(let session): "chat " + session.sid
        case .said(let message): "said " + message.id
        case .project(let folder): "project " + folder
        case .queued(let message): "queued " + message.id
        case .live(let page): "live " + page
        case .menu(let menu): "menu " + menu.id
        case .share(let shared): "share " + shared.id
        case .arrange(let block): "arrange " + block.id
        default: "\(self)"
        }
    }
}

@Observable final class Navigator {
    var place: Place?
    var sheet: Sheet?
    /// The tool last looked at, which a swipe brings back.
    var tool = Tool.changes
    /// Searching in the open chat.
    var finding = false
    /// The earlier message being written again.
    var editing: Message?
    var sidebar = false
    var locked = false
    var covered = false
    /// Nothing slides when the phone is asked to keep still; the view sets it.
    var still = false
    /// What adds files to a message, which outlives the sheet that asks for it.
    var picking: Picking?

    func show(_ tool: Tool) {
        self.tool = tool
        withAnimation(still ? nil : .glide) { place = .tools }
    }

    func leave() { withAnimation(still ? nil : .glide) { place = nil } }
    func showSidebar(_ on: Bool) { withAnimation(still ? nil : .glide) { sidebar = on } }
}

/// What a sheet lies on: a little smaller while it is there, with nothing around it. The system does so only for sheets as high as the screen.
private struct StepsBack: ViewModifier {
    let away: Bool

    init(for sheet: Bool) { away = sheet }

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: away ? 34 : 0, style: .continuous)
        content
            .background(Color.canvas.ignoresSafeArea())
            .mask { shape.ignoresSafeArea() }
            .scaleEffect(away ? 0.925 : 1)
            .background(Color.canvas.ignoresSafeArea())
            .animation(.calm, value: away)
    }
}

/// The chat lies on top. It slides to the right off the sidebar, and to the left off the tools.
struct Main: View {
    @Environment(Store.self) private var store
    @Environment(Navigator.self) private var nav
    /// From 1, the sidebar, by way of 0, the chat, to -1, the tools: how far a finger has moved it.
    @State private var moved: CGFloat = 0
    @State private var isSideways: Bool?
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        @Bindable var nav = nav
        GeometryReader { room in
            let wide = room.size.width
            let travel = min(wide * 0.84, 360)
            // On a tablet there is room for the chat and something beside it.
            let isPair = wide >= 640 && room.size.height >= 480
            let chatWide = isPair ? (wide * store.prefs.chatShare).rounded() : 0
            if store.computers.isEmpty {
                PairPage(isFirst: true) {}.background(Color.canvas.ignoresSafeArea())
            } else {
                ZStack(alignment: .leading) {
                    let open = min(max((nav.sidebar ? 1 : 0) + (nav.place == nil ? moved : 0), 0), 1)
                    let away = nav.place == nil ? 1 + min(max(moved, -1), 0) * (nav.sidebar ? 0 : 1) : min(max(-moved, 0), 1)
                    Color.frame.ignoresSafeArea()
                    Sidebar().frame(width: travel).offset(x: -travel * 0.22 * (1 - open)).opacity(open)
                        .accessibilityHidden(!nav.sidebar)
                    let beneath = nav.place == nil || nav.place == .tools
                    let under: CGFloat = beneath ? 1.0 - away : 0.0
                    if beneath && away < 1 {
                        // It barely moves while the chat slides off it.
                        ToolsPage().frame(maxWidth: .infinity, maxHeight: .infinity).background(Color.canvas.ignoresSafeArea())
                            .padding(.leading, chatWide).offset(x: (wide - chatWide) * 0.22 * away).opacity(1.0 - 0.7 * Double(away))
                            .transition(nav.still ? .opacity : .offset(x: wide * 0.22).combined(with: .opacity))
                    }
                    chat(open, isPair ? 0 : under).frame(width: isPair ? wide + (chatWide - wide) * under : wide)
                        .offset(x: travel * open - (isPair ? 0 : wide * under)).accessibilityHidden(nav.sidebar || (nav.place != nil && !(isPair && nav.place == .tools)))
                    if isPair && nav.place == .tools { between(chatWide, wide).opacity(1 - away).offset(x: travel * open) }
                    if !beneath {
                        Color.black.opacity(0.4 * (1 - away)).ignoresSafeArea().allowsHitTesting(false)
                        page.frame(maxWidth: .infinity, maxHeight: .infinity).background(Color.canvas.ignoresSafeArea())
                            .offset(x: wide * away).transition(nav.still ? .opacity : .move(edge: .trailing))
                    }
                }
                .gesture(HorizontalPan(onMove: { move($0, travel, wide) }, onEnd: { let go = $0; letGo(go, travel, wide) }))
            }
        }
        .modifier(StepsBack(for: nav.sheet != nil && !nav.still))
        .overlay(alignment: .top) { Raised() }
        .modifier(Sheets())
        .modifier(Questions())
        .modifier(Pickers())
        .fullScreenCover(item: Binding { store.viewing } set: { store.viewing = $0 }) { Viewer($0) }
        .onChange(of: still, initial: true) { nav.still = still }
        .onChange(of: store.wantsAgents, initial: true) {
            if !store.wantsAgents { return }
            store.wantsAgents = false
            nav.sheet = nil
            nav.place = .agents
        }
        .onChange(of: store.called) {
            nav.sheet = nil
            nav.leave()
            nav.showSidebar(false)
        }
        // Something was just opened, by the user or by the agent of this chat.
        .onChange(of: store.viewsCalled) { nav.show(.plugins) }
        .onChange(of: store.shellsCalled) { nav.show(.terminal) }
        .onChange(of: store.filesCalled) { nav.show(.files) }
        .onChange(of: store.pagesCalled) { nav.show(.browser) }
        .onChange(of: store.composeCalled) { nav.leave() }
        .onChange(of: nav.sidebar) { if nav.sidebar { putKeyboardAway() } }
        .onChange(of: nav.place) { putKeyboardAway() }
    }

    /// The line between the chat and what is beside it, to be dragged.
    private func between(_ at: CGFloat, _ wide: CGFloat) -> some View {
        ZStack {
            Color.hairline.frame(width: 1).ignoresSafeArea()
            Capsule().fill(Color.faint).frame(width: 4, height: 36)
        }
        .frame(width: 28).frame(maxHeight: .infinity).contentShape(Rectangle()).offset(x: at - 14)
        .highPriorityGesture(DragGesture(minimumDistance: 1, coordinateSpace: .global).onChanged { store.prefs.chatShare = min(max($0.location.x / wide, 0.3), 0.7) })
        .accessibilityLabel("Width of the chat")
    }

    private func chat(_ open: CGFloat, _ under: CGFloat) -> some View {
        // It has no edge: what it slides over goes dark towards it. At rest there is nothing of that.
        let share = under > 0 ? under : open
        let shade = LinearGradient(colors: [.canvas, .canvas.opacity(0)], startPoint: under > 0 ? .leading : .trailing, endPoint: under > 0 ? .trailing : .leading)
        return ChatPage()
            .overlay {
                // Beside the open sidebar, the chat only brings itself back.
                if open > 0 {
                    Color.black.opacity(0.35 * open).ignoresSafeArea().contentShape(Rectangle()).onTapGesture { nav.showSidebar(false) }
                        .accessibilityLabel("Back to the chat")
                }
            }
            .background(Color.canvas.ignoresSafeArea())
            .mask { Rectangle().ignoresSafeArea() }
            .overlay(alignment: under > 0 ? .trailing : .leading) {
                shade.frame(width: 28).offset(x: under > 0 ? 28 : -28).opacity(4 * share * (1 - share)).ignoresSafeArea().allowsHitTesting(false)
            }
    }

    @ViewBuilder private var page: some View {
        switch nav.place ?? .tools {
        case .tools: EmptyView()
        case .settings: SettingsPage()
        case .schedules: SchedulesPage()
        case .agents: RosterPage()
        // Another computer is connected from the settings.
        case .pair: PairPage(isFirst: false) { nav.leave() }
        }
    }

    private func spot(_ by: CGFloat, _ travel: CGFloat, _ wide: CGFloat) -> CGFloat {
        if nav.place != nil { return min(max(by / wide, 0), 1) }
        if nav.sidebar { return min(max(by / travel, -1), 0) }
        return by > 0 ? min(by / travel, 1) : max(by / wide, -1)
    }

    /// Far enough to go there when let go.
    private func isFar(_ moved: CGFloat) -> Bool { abs(moved) > (nav.place == nil && !nav.sidebar && moved < 0 ? 0.35 : 0.5) }

    private func move(_ by: CGFloat, _ travel: CGFloat, _ wide: CGFloat) {
        if moved == 0 { putKeyboardAway() }
        let next = spot(by, travel, wide)
        // Let go of here, it does something else than a moment ago.
        if isFar(next) != isFar(moved) { store.feel(.edge) }
        moved = nav.place == nil ? next : -next
    }

    private func letGo(_ end: HorizontalPan.End, _ travel: CGFloat, _ wide: CGFloat) {
        // Pushed on from where it is in place, it makes way for the next thing that is open.
        if nav.place == .tools && !end.isCancelled && end.by < 0 && (end.by < -wide * 0.22 || end.speed < -600) { moved = 0; return nav.step(store, 1) }
        let at = spot(end.by, travel, wide)
        let goes = abs(end.speed) > 600 ? (end.speed > 0) == (at > 0) && at != 0 : isFar(at)
        withAnimation(nav.still ? nil : .glide) {
            moved = 0
            if !goes || end.isCancelled { return }
            if nav.place != nil { nav.place = nav.place == .pair ? .settings : nil } else if nav.sidebar { nav.sidebar = false } else if at > 0 { nav.sidebar = true } else { nav.place = .tools }
        }
    }
}

func putKeyboardAway() { UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil) }

/// Only what goes sideways, and nothing that a scroller or a page beneath has a use for.
struct HorizontalPan: UIGestureRecognizerRepresentable {
    struct End { let by: CGFloat, speed: CGFloat, isCancelled: Bool }
    let onMove: (CGFloat) -> Void, onEnd: (End) -> Void

    func makeCoordinator(converter: CoordinateSpaceConverter) -> Coordinator { Coordinator() }

    func makeUIGestureRecognizer(context: Context) -> UIPanGestureRecognizer {
        let pan = UIPanGestureRecognizer()
        pan.maximumNumberOfTouches = 1
        pan.delegate = context.coordinator
        return pan
    }

    func handleUIGestureRecognizerAction(_ pan: UIPanGestureRecognizer, context: Context) {
        let (by, speed) = (pan.translation(in: pan.view).x, pan.velocity(in: pan.view).x)
        switch pan.state {
        case .changed: onMove(by)
        case .ended, .cancelled, .failed: onEnd(End(by: by, speed: speed, isCancelled: pan.state != .ended))
        default: break
        }
    }

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        func gestureRecognizerShouldBegin(_ recognizer: UIGestureRecognizer) -> Bool {
            guard let pan = recognizer as? UIPanGestureRecognizer, let view = pan.view else { return false }
            let speed = pan.velocity(in: view)
            if abs(speed.x) < abs(speed.y) * 1.2 { return false }
            // What can itself still go that way goes first.
            var under = view.hitTest(pan.location(in: view), with: nil)
            while let now = under, now !== view {
                if let scroller = now as? UIScrollView, scroller.contentSize.width > scroller.bounds.width + 1 {
                    let end = scroller.contentSize.width - scroller.bounds.width + scroller.adjustedContentInset.right
                    if speed.x < 0 ? scroller.contentOffset.x < end - 1 : scroller.contentOffset.x > -scroller.adjustedContentInset.left + 1 { return false }
                }
                under = now.superview
            }
            return true
        }

        func gestureRecognizer(_ recognizer: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
            other is UIPanGestureRecognizer && other.view is UIScrollView
        }
    }
}

/// What comes down from the top, over everything, and goes when tapped.
private struct Raised: View {
    @Environment(Store.self) private var store

    var body: some View {
        VStack(spacing: 8) {
            if let text = store.toast {
                let undo = store.undo.flatMap { $0.text == text ? $0.act : nil }
                HStack(spacing: 0) {
                    Text(text).type(14).lineLimit(8).padding(.horizontal, 16).padding(.vertical, 11)
                    if let undo { Pill("Undo", height: 38) { store.undo = nil; store.toast = nil; undo() }.padding(.trailing, 8).padding(.vertical, 6) }
                }.modifier(Floating())
                    .onTapGesture { store.toast = nil }
                    .task(id: text) {
                        UIAccessibility.post(notification: .announcement, argument: text)
                        try? await Task.sleep(for: .milliseconds(3000 + text.count * 25 + (undo == nil ? 0 : 4000)))
                        if !Task.isCancelled { store.toast = nil }
                    }
            }
            if let offer = store.offered { Offered(offer: offer).id(offer.id) }
        }
        .padding(.horizontal, 20).padding(.top, 60).animation(.glide, value: store.toast).animation(.glide, value: store.offered)
    }
}

private struct Floating: ViewModifier {
    func body(content: Content) -> some View {
        content.lit(.menu, 17)
           .shadow(color: .black.opacity(0.3), radius: 16, y: 6)
            .frame(maxWidth: 480).transition(.opacity.combined(with: .offset(y: -12)))
    }
}

/// A program may not touch the clipboard by itself, but someone may want what it has.
private struct Offered: View {
    @Environment(Store.self) private var store
    let offer: Offer
    @State private var ready = false

    var body: some View {
        let lines = offer.text.trimmingCharacters(in: .newlines).split(separator: "\n", omittingEmptySubsequences: false).count
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(lines > 1 ? "A program wants to copy \(lines) lines" : "A program wants to copy").type(14)
                Text(plain(offer.text.replacing("\n", with: " ⏎ "), 200)).type(13, .muted, mono: true).lineLimit(3)
            }.frame(maxWidth: .infinity, alignment: .leading)
            Pill("Copy", primary: true, enabled: ready, height: 38) { store.copy(offer.text); store.offered = nil }
        }
        .padding(.leading, 16).padding([.trailing, .vertical], 8).modifier(Floating()).onTapGesture { store.offered = nil }
        .task {
            // Once it was there long enough to be meant by a tap.
            try? await Task.sleep(for: .seconds(0.7)); ready = true
            try? await Task.sleep(for: .seconds(12))
            if !Task.isCancelled && store.offered?.id == offer.id { store.offered = nil }
        }
    }
}
