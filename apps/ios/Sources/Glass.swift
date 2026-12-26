import SwiftUI

/// What the app is made of: near-black glass, with light on its rim that comes from above. The same as in the other apps.
enum Lit {
    /// Floats above everything.
    case menu
    /// Lies on the page.
    case card
    /// Can be typed into, and is lit while it is.
    case well, typing
    /// The one that is chosen, among others.
    case chosen
    /// Chosen within something that is glass already.
    case row
    /// Can be pressed.
    case button

    fileprivate typealias Side = (top: Color, bottom: Color, bright: Double, dim: Double)

    fileprivate var dark: Side {
        switch self {
        case .menu: (Color(0x161618), Color(0x0B0B0D), 0.22, 0.07)
        case .card: (Color(0x111113), Color(0x09090B), 0.16, 0.055)
        case .well: (Color(0x111113), Color(0x08080A), 0.17, 0.055)
        case .typing: (Color(0x141416), Color(0x0A0A0B), 0.36, 0.13)
        case .chosen: (Color(0x1F1F22), Color(0x0E0E10), 0.27, 0.06)
        case .row: (Color(0xFFFFFF, 0.105), Color(0xFFFFFF, 0.06), 0.10, 0.02)
        case .button: (Color(0x1C1C1F), Color(0x101012), 0.20, 0.06)
        }
    }

    fileprivate var light: Side {
        switch self {
        case .menu: (Color(0xFFFFFF), Color(0xFBFBFC), 0.07, 0.11)
        case .card: (Color(0xFFFFFF), Color(0xFAFAFB), 0.06, 0.10)
        case .well: (Color(0xFCFCFD), Color(0xFFFFFF), 0.11, 0.08)
        case .typing: (Color(0xFFFFFF), Color(0xFFFFFF), 0.26, 0.20)
        case .chosen: (Color(0xFFFFFF), Color(0xF7F7F9), 0.05, 0.11)
        case .row: (Color(0x000000, 0.045), Color(0x000000, 0.06), 0.02, 0.03)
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
                .overlay(shape.strokeBorder(LinearGradient(stops: stops, startPoint: .top, endPoint: UnitPoint(x: 0.5, y: reach)), lineWidth: 1))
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
