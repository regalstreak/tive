import SwiftUI

extension EnvironmentValues {
    /// Whether this is part of an answer that is being written.
    @Entry var writing = false
}

private let fade = 0.22

/// Words that were added to a text, counted from its start, and since when.
private struct Added: Equatable { let from: Int, to: Int, since: Date }

/// Draws the words that were just added less than fully.
private struct FadeIn: TextRenderer {
    let added: [Added], length: Int, now: Date

    func draw(layout: Text.Layout, in context: inout GraphicsContext) {
        let count = layout.reduce(0) { $0 + $1.reduce(0) { $0 + $1.count } }
        // Not every letter is drawn, such as the spaces at the end of a line.
        var at = length - count
        let first = added.first?.from ?? .max
        for line in layout {
            for run in line {
                if at + run.count <= first { context.draw(run); at += run.count; continue }
                for slice in run {
                    var part = context
                    if let one = added.first(where: { at >= $0.from && at < $0.to }) {
                        part.opacity = min(max(now.timeIntervalSince(one.since) / fade, 0), 1)
                    }
                    part.draw(slice)
                    at += 1
                }
            }
        }
    }
}

/// Lets what is added to a text fade in, while it is being written.
struct Fresh: ViewModifier {
    @Environment(\.writing) private var writing
    @Environment(\.accessibilityReduceMotion) private var still
    let length: Int
    @State private var added: [Added] = []
    @State private var known: Int?
    /// Words simply appear then.
    private var savesPower: Bool { ProcessInfo.processInfo.isLowPowerModeEnabled }

    func body(content: Content) -> some View {
        Group {
            if writing && !still && !savesPower {
                TimelineView(.animation(paused: added.isEmpty)) { time in
                    content.textRenderer(FadeIn(added: all, length: length, now: time.date))
                }
            } else {
                // Text that can be selected is not drawn by a renderer.
                content.textSelection(.enabled)
            }
        }
        .onChange(of: length, initial: true) { _, now in
            let before = known ?? (writing ? 0 : now)
            // What was caught up with at once is not news.
            if now > before && now - before < 240 { added.append(Added(from: before, to: now, since: .now)) }
            known = now
        }
        .task(id: length) {
            try? await Task.sleep(for: .seconds(fade + 0.05))
            if !Task.isCancelled { added = [] } else { added.removeAll { -$0.since.timeIntervalSinceNow > fade } }
        }
    }

    /// With what this very change added, which `onChange` only tells afterwards.
    private var all: [Added] {
        let before = known ?? 0
        return length > before && length - before < 240 ? added + [Added(from: before, to: length, since: .distantFuture)] : added
    }
}

/// Something that grows without a jump: its height glides after what is in it, and what is not reached yet is cut off.
struct Grows: ViewModifier {
    let on: Bool
    @State private var height: CGFloat?

    func body(content: Content) -> some View {
        content
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { next in
                if on, let height, next > height { withAnimation(.smooth(duration: 0.22)) { self.height = next } } else { height = next }
            }
            .frame(height: on ? height : nil, alignment: .top)
            .clipped(antialiased: false)
    }
}
