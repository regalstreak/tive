import SwiftUI

/// What the app is made of, the same as in the other apps. Only what matters most on a page is glass with light on
/// its rim: the message box, what floats, the one button to press. All else is flat, and the brighter the more it says:
/// a field is a hollow, what can be pressed a little more, and what is chosen the most.
enum Lit {
    /// Floats above everything.
    case menu
    /// Lies on the page.
    case card
    /// Can be typed into, and is brighter while it is.
    case well, typing
    /// The one that is chosen, among others.
    case chosen
    /// Chosen in a list or among tabs.
    case row
    /// Can be pressed, beside something that matters more.
    case quiet
    /// Can be pressed.
    case button

    fileprivate typealias Side = (top: Color, bottom: Color, bright: Double, dim: Double)

    private func flat(_ color: Color) -> Side { (color, color, 0, 0) }

    fileprivate var dark: Side {
        switch self {
        case .menu: (Color(0x161618), Color(0x0B0B0D), 0.22, 0.07)
        case .card: (Color(0x111113), Color(0x09090B), 0.16, 0.055)
        case .well: flat(Color(0xFFFFFF, 0.07))
        case .typing: flat(Color(0xFFFFFF, 0.11))
        case .chosen: (Color(0x1F1F22), Color(0x0E0E10), 0.27, 0.06)
        case .row: flat(Color(0xFFFFFF, 0.14))
        case .quiet: flat(Color(0xFFFFFF, 0.09))
        case .button: (Color(0x1C1C1F), Color(0x101012), 0.20, 0.06)
        }
    }

    fileprivate var light: Side {
        switch self {
        case .menu: (Color(0xFFFFFF), Color(0xFBFBFC), 0.07, 0.11)
        case .card: (Color(0xFFFFFF), Color(0xFAFAFB), 0.06, 0.10)
        case .well: flat(Color(0x000000, 0.043))
        case .typing: flat(Color(0x000000, 0.07))
        case .chosen: (Color(0xFFFFFF), Color(0xF7F7F9), 0.05, 0.11)
        case .row: flat(Color(0x000000, 0.094))
        case .quiet: flat(Color(0x000000, 0.055))
        case .button: (Color(0xFFFFFF), Color(0xF6F6F8), 0.08, 0.15)
        }
    }
}

/// A piece of it, to lie behind something.
struct Pane: View {
    @Environment(\.colorScheme) private var scheme
    let lit: Lit
    var corner: CGFloat

    var body: some View {
        let side = scheme == .light ? lit.light : lit.dark, ink: Color = scheme == .light ? .black : .white
        Slab(top: side.top, bottom: side.bottom, ink: ink, levels: (side.bright, side.dim), corner: corner)
    }
}

private struct Slab: View {
    let top: Color, bottom: Color, ink: Color, levels: (Double, Double), corner: CGFloat

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: corner, style: .continuous)
        // Light falls off quickly on the way down, however far it is.
        let stops = (0...5).map { step in
            let left = 1 - Double(step) / 5
            return Gradient.Stop(color: ink.opacity(levels.1 + (levels.0 - levels.1) * left * left), location: Double(step) / 5)
        }
        GeometryReader { room in
            let reach = min(0.7, 56 / max(room.size.height, 1))
            shape.fill(LinearGradient(colors: [top, bottom], startPoint: .top, endPoint: .bottom))
                .overlay(shape.strokeBorder(levels.0 == 0 ? LinearGradient(colors: [.clear], startPoint: .top, endPoint: .bottom) : LinearGradient(stops: stops, startPoint: .top, endPoint: UnitPoint(x: 0.5, y: reach)), lineWidth: 1))
        }.allowsHitTesting(false)
    }
}

extension View {
    func lit(_ lit: Lit, _ corner: CGFloat) -> some View {
        background { Pane(lit: lit, corner: corner) }.clipShape(RoundedRectangle(cornerRadius: corner, style: .continuous))
    }

    /// The same in a colour of its own.
    func lit(_ color: Color, _ corner: CGFloat) -> some View {
        background { Slab(top: color.mix(with: .white, by: 0.12), bottom: color, ink: .white, levels: (0.42, 0.06), corner: corner) }
    }
}

/// How far the tail of what was said by the user stands out.
let tail: CGFloat = 6

/// Round, with a tail at the lower right that points to who said it.
struct Bubble: Shape {
    func path(in room: CGRect) -> Path {
        let right = room.maxX - tail, low = room.maxY, round = min(20, room.height / 2)
        return Path { path in
            path.move(to: CGPoint(x: round, y: 0))
            path.addLine(to: CGPoint(x: right - round, y: 0))
            path.addArc(center: CGPoint(x: right - round, y: round), radius: round, startAngle: .degrees(270), endAngle: .degrees(0), clockwise: false)
            path.addLine(to: CGPoint(x: right, y: low - 13))
            // Out to the tip, and back beneath it.
            path.addCurve(to: CGPoint(x: room.maxX, y: low - 0.4), control1: CGPoint(x: right, y: low - 6), control2: CGPoint(x: right + 1.8, y: low - 2.2))
            path.addCurve(to: CGPoint(x: right - 6.4, y: low - 3.8), control1: CGPoint(x: right + 1.5, y: low + 0.2), control2: CGPoint(x: right - 3.4, y: low - 1.2))
            path.addCurve(to: CGPoint(x: right - round, y: low), control1: CGPoint(x: right - 9.6, y: low - 1.2), control2: CGPoint(x: right - 14, y: low))
            path.addLine(to: CGPoint(x: round, y: low))
            path.addArc(center: CGPoint(x: round, y: low - round), radius: round, startAngle: .degrees(90), endAngle: .degrees(180), clockwise: false)
            path.addLine(to: CGPoint(x: 0, y: round))
            path.addArc(center: CGPoint(x: round, y: round), radius: round, startAngle: .degrees(180), endAngle: .degrees(270), clockwise: false)
            path.closeSubpath()
        }
    }
}

/// A tab that opens into what is below it: round at the top, and flaring outwards where it meets the page.
struct Flared: Shape {
    func path(in room: CGRect) -> Path {
        let round: CGFloat = 10, flare: CGFloat = 9
        return Path { path in
            path.move(to: CGPoint(x: -flare, y: room.maxY))
            path.addArc(center: CGPoint(x: -flare, y: room.maxY - flare), radius: flare, startAngle: .degrees(90), endAngle: .degrees(0), clockwise: true)
            path.addArc(center: CGPoint(x: round, y: round), radius: round, startAngle: .degrees(180), endAngle: .degrees(270), clockwise: false)
            path.addArc(center: CGPoint(x: room.maxX - round, y: round), radius: round, startAngle: .degrees(270), endAngle: .degrees(0), clockwise: false)
            path.addArc(center: CGPoint(x: room.maxX + flare, y: room.maxY - flare), radius: flare, startAngle: .degrees(180), endAngle: .degrees(90), clockwise: true)
            path.closeSubpath()
        }
    }
}
