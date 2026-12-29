import SwiftUI

// Charts. The core has worked out what is where, from 0 to 1; this paints it.

/// Slices, lines, bars and dots, and what stands beside them.
struct Chart: View {
    @Environment(Held.self) private var held
    let part: Part
    @State private var pointed: Int?

    var body: some View {
        if let plot = part.part("plot") {
            Group {
                if plot["total"].isThere { Slices(plot: plot) }
                else if plot["is_plain"].flag { Plot(plot: plot, now: nil).frame(height: part["height"].number.map { CGFloat($0) } ?? 36) }
                else { full(plot) }
            }
            .frame(maxWidth: .infinity).accessibilityElement(children: .ignore).accessibilityLabel(part.text("spoken"))
        }
    }

    @ViewBuilder private func full(_ plot: Part) -> some View {
        let stops = plot.parts("stops"), now = pointed.flatMap { stops.indices.contains($0) ? stops[$0] : nil }
        let high = part["height"].number.map { CGFloat($0) } ?? 160, scale = words(plot, "scale"), below = words(plot, "below"), legend = plot.parts("legend")
        VStack(alignment: .leading, spacing: 7) {
            // What is pointed at takes the place of the names, so that no finger covers it.
            if now != nil || !legend.isEmpty {
                Flow(gap: 14) {
                    if let now {
                        if let label = now.some("label") { Text(label).type(12.5, .ink).fontWeight(.semibold) }
                        let says = now.parts("says")
                        ForEach(says.indices, id: \.self) { Name(of: says[$0], value: says[$0].text("value")) }
                    } else { ForEach(legend.indices, id: \.self) { Name(of: legend[$0], value: nil) } }
                }
            }
            HStack(alignment: .top, spacing: 9) {
                VStack(spacing: 7) {
                    GeometryReader { room in
                        Plot(plot: plot, now: now, isDots: part.text("kind") == "dots").contentShape(Rectangle())
                            .onTapGesture { at in
                                let ix = nearest(stops, at, room.size)
                                pointed = pointed == ix ? nil : ix
                                if let ix, part["do"].isThere { held.act(part["do"], stops[ix]["index"].any) }
                            }
                            .gesture(DragGesture(minimumDistance: 14).onChanged { if abs($0.translation.width) > abs($0.translation.height) || pointed != nil { pointed = nearest(stops, $0.location, room.size) } }.onEnded { _ in pointed = nil })
                            .overlay(alignment: .topLeading) { marks(plot, high) }
                    }.frame(height: high)
                    if !below.isEmpty {
                        GeometryReader { room in
                            ForEach(below.indices, id: \.self) { ix in
                                let wide = room.size.width / CGFloat(below.count), at = below[ix].0 * room.size.width
                                let isFirst = at < wide / 2, isLast = at > room.size.width - wide / 2
                                Text(below[ix].1).type(11.5, .faint).lineLimit(1).frame(width: wide, alignment: isFirst ? .leading : isLast ? .trailing : .center)
                                    .position(x: min(max(at, wide / 2), room.size.width - wide / 2), y: 8)
                            }
                        }.frame(height: 16)
                    }
                }
                ZStack(alignment: .topTrailing) {
                    ForEach(scale.indices, id: \.self) { ix in Text(scale[ix].1).type(11.5, .faint).fixedSize().frame(height: 14).offset(y: scale[ix].0 * high - 7) }
                }.frame(height: high, alignment: .topTrailing)
            }
        }.padding(.vertical, 6)
    }

    private func words(_ plot: Part, _ key: String) -> [(CGFloat, String)] {
        plot[key].list.map { (CGFloat($0.list.first?.number ?? 0), $0.list.last.map(said) ?? "") }
    }

    private func marks(_ plot: Part, _ high: CGFloat) -> some View {
        let all = plot.parts("marks")
        return ZStack(alignment: .topLeading) {
            ForEach(all.indices, id: \.self) { ix in
                let y = CGFloat(all[ix]["y"].number ?? 0) * high
                Text(all[ix].text("label")).type(11.5, tone(all[ix].text("tint")) ?? .muted).lineLimit(1).offset(x: 4, y: y < 18 ? y + 2 : y - 17)
            }
        }.allowsHitTesting(false)
    }

    private func nearest(_ stops: [Part], _ at: CGPoint, _ size: CGSize) -> Int? {
        let isDots = part.text("kind") == "dots"
        func far(_ stop: Part) -> CGFloat {
            let up = isDots ? CGFloat(stop.parts("says").first?["y"].number ?? 0) - at.y / size.height : 0
            return hypot(CGFloat(stop["at"].number ?? 0) - at.x / size.width, up)
        }
        return stops.indices.min { far(stops[$0]) < far(stops[$1]) }
    }
}

private struct Name: View {
    let of: Part, value: String?

    var body: some View {
        HStack(spacing: 6) {
            Dot(tone(of.text("tint")) ?? .accent)
            if let name = of.some("name") { Text(name).type(12.5, .muted) }
            if let value { Text(value).type(12.5, .ink) }
        }
    }
}

private struct Plot: View {
    let plot: Part, now: Part?
    var isDots = false

    var body: some View {
        let shapes = plot.parts("shapes"), scale = plot["scale"].list.map { CGFloat($0.list.first?.number ?? 0) }, marks = plot.parts("marks")
        Canvas { context, size in
            func share(_ of: Part, _ key: String) -> CGFloat { CGFloat(of[key].number ?? 0) }
            func color(_ of: Part) -> GraphicsContext.Shading { .color(tone(of.text("tint")) ?? .accent) }
            func dot(_ at: CGPoint, _ wide: CGFloat) -> Path { Path(ellipseIn: CGRect(x: at.x - wide, y: at.y - wide, width: 2 * wide, height: 2 * wide)) }
            for y in scale { context.fill(Path(CGRect(x: 0, y: (size.height - 1) * y, width: size.width, height: 1)), with: .color(.hairline)) }
            for shape in shapes {
                switch shape.text("kind") {
                case "bar":
                    let wide = max(share(shape, "w") * size.width - 1, 1)
                    let bar = CGRect(x: share(shape, "x") * size.width, y: share(shape, "y") * size.height, width: wide, height: max(share(shape, "h") * size.height, 1))
                    context.fill(Path(roundedRect: bar, cornerRadius: min(wide / 4, 4)), with: color(shape))
                case "dot": context.fill(dot(CGPoint(x: share(shape, "x") * size.width, y: share(shape, "y") * size.height), shapes.count > 150 ? 2 : 3), with: color(shape))
                case "line", "area":
                    var path = Path()
                    path.addLines(shape["points"].list.map { CGPoint(x: CGFloat($0.list.first?.number ?? 0) * size.width, y: CGFloat($0.list.last?.number ?? 0) * size.height) })
                    if shape.text("kind") == "area" {
                        path.closeSubpath()
                        context.fill(path, with: .color((tone(shape.text("tint")) ?? .accent).opacity(0.2)))
                    } else { context.stroke(path, with: color(shape), style: StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round)) }
                default: break
                }
            }
            for mark in marks {
                let y = share(mark, "y") * size.height
                context.stroke(Path { $0.move(to: CGPoint(x: 0, y: y)); $0.addLine(to: CGPoint(x: size.width, y: y)) }, with: color(mark), style: StrokeStyle(lineWidth: 1, dash: [5, 4]))
            }
            if let now {
                let x = share(now, "at") * size.width
                if !isDots { context.fill(Path(CGRect(x: x, y: 0, width: 1.5, height: size.height)), with: .color(.hairline)) }
                for said in now.parts("says") { context.fill(dot(CGPoint(x: x, y: share(said, "y") * size.height), 5), with: color(said)) }
            }
        }
    }
}

/// Slices, with their names and values beside them.
private struct Slices: View {
    let plot: Part

    var body: some View {
        let slices = plot.parts("shapes"), legend = plot.parts("legend")
        HStack(spacing: 20) {
            ZStack {
                ForEach(slices.indices, id: \.self) { ix in
                    let from = slices[ix]["from"].number ?? 0, to = slices[ix]["to"].number ?? 0, gap = to - from > 0.999 ? 0 : min(0.0035, (to - from) / 4)
                    Circle().inset(by: 12).trim(from: from + gap, to: to - gap).stroke(tone(slices[ix].text("tint")) ?? .accent, lineWidth: 24).rotationEffect(.degrees(-90))
                }
                Text(plot.text("total")).type(16, .ink).fontWeight(.semibold).lineLimit(1)
            }.frame(width: 132, height: 132)
            VStack(spacing: 8) {
                ForEach(legend.indices, id: \.self) { ix in
                    HStack(spacing: 6) {
                        Dot(tone(legend[ix].text("tint")) ?? .accent)
                        Text(legend[ix].text("name")).type(13, .muted).lineLimit(1)
                        Spacer(minLength: 6)
                        Text(legend[ix].text("value")).type(13, .ink).lineLimit(1)
                    }
                }
            }
        }.padding(.vertical, 6)
    }
}
