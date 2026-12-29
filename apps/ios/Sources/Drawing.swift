import SwiftUI

// Free drawing, as `tive-core/src/drawing.rs` has it for computers: where things are is worked out the same way.

/// A finger covers this much, so what is this near is meant as well.
private let near: CGFloat = 14
private let edge: CGFloat = 16

private struct Shape: Identifiable {
    let of: Part, kind: String, id: String, corner: CGPoint, points: [CGPoint], thick: CGFloat, closed: Bool, area: CGRect

    init(_ of: Part, _ ix: Int) {
        func get(_ key: String) -> CGFloat? { of[key].number.map { CGFloat($0) } }
        self.of = of
        kind = of.text("shape")
        id = of.id.map { "#" + $0 } ?? "\(ix)"
        let corner = CGPoint(x: get("x") ?? 0, y: get("y") ?? 0)
        self.corner = corner
        let flat = of["points"].list.compactMap { $0.number.map { CGFloat($0) } }
        points = stride(from: 0, to: flat.count - flat.count % 2, by: 2).map { CGPoint(x: flat[$0] + corner.x, y: flat[$0 + 1] + corner.y) }
        thick = min(max(get("thick") ?? (kind == "line" ? 2 : 1), 0), 200)
        closed = of["closed"].flag
        switch kind {
        case "line":
            area = points.dropFirst().reduce(points.first.map { CGRect(origin: $0, size: .zero) } ?? .zero) { $0.union(CGRect(origin: $1, size: .zero)) }
        case "icon":
            area = CGRect(origin: corner, size: CGSize(width: get("size") ?? 20, height: get("size") ?? 20))
        case "text":
            // Nobody has measured it yet: about as wide as most letters are.
            let size = get("size") ?? 14, lines = of.text("text").components(separatedBy: "\n").map { CGFloat($0.count) }
            let wide = get("w") ?? (lines.max() ?? 0) * size * 0.56
            let high = lines.reduce(0) { $0 + max(($1 * size * 0.56 / max(wide, 1)).rounded(.up), 1) } * size * 1.35
            area = CGRect(origin: corner, size: CGSize(width: wide, height: get("h") ?? high))
        default:
            area = CGRect(origin: corner, size: CGSize(width: max(get("w") ?? 100, 0), height: max(get("h") ?? 100, 0)))
        }
    }

    var menu: [Part] { of.parts("menu") }
    var drags: Bool { of["drag"].flag }
    var sizes: Bool { of["resize"].flag && kind != "line" && kind != "icon" }
    var does: Bool { of["do"].isThere }
    var acts: Bool { does || drags || !menu.isEmpty }
    var name: String { of.some("name") ?? of.some("text") ?? of.text("title") }

    func isAt(_ at: CGPoint, _ near: CGFloat) -> Bool {
        guard area.insetBy(dx: -near - thick / 2, dy: -near - thick / 2).contains(at) else { return false }
        if kind == "circle" {
            let x = (at.x - area.midX) / max(area.width / 2 + near, 0.1), y = (at.y - area.midY) / max(area.height / 2 + near, 0.1)
            return x * x + y * y <= 1
        }
        guard kind == "line" else { return true }
        var pieces = Array(zip(points, points.dropFirst()))
        if closed, let first = points.first, let last = points.last { pieces.append((last, first)) }
        if pieces.contains(where: { away(at, $0, $1) <= near + thick / 2 }) { return true }
        return closed && of.some("fill") != nil && traced(points, smooth: false, closed: true).contains(at)
    }
}

private func away(_ at: CGPoint, _ a: CGPoint, _ b: CGPoint) -> CGFloat {
    let x = b.x - a.x, y = b.y - a.y, long = x * x + y * y
    let share = long == 0 ? 0 : min(max(((at.x - a.x) * x + (at.y - a.y) * y) / long, 0), 1)
    return hypot(at.x - a.x - share * x, at.y - a.y - share * y)
}

private func find(_ shapes: [Shape], _ at: CGPoint, _ zoom: CGFloat, _ fits: (Shape) -> Bool) -> Shape? {
    shapes.last { fits($0) && $0.isAt(at, 0) } ?? shapes.last { fits($0) && $0.isAt(at, near / zoom) }
}

/// Where one looks from: this place of the ground is in the corner, that much larger.
private struct Camera: Equatable {
    var x: CGFloat = 0, y: CGFloat = 0, zoom: CGFloat = 1

    init() {}

    init(_ part: Part, _ shapes: [Shape], _ room: CGSize) {
        let said = part["view"].list.compactMap { $0.number.map { CGFloat($0) } }
        var area = CGRect.zero, most: CGFloat = 16
        if said.count == 4 { area = CGRect(x: said[0], y: said[1], width: said[2], height: said[3]) } else {
            guard let first = shapes.first else { return }
            area = shapes.reduce(first.area) { $0.union($1.area.insetBy(dx: -$1.thick / 2, dy: -$1.thick / 2)) }
            most = 1
        }
        zoom = min(max(min((room.width - 2 * edge) / max(area.width, 1), (room.height - 2 * edge) / max(area.height, 1), most), 0.05), 16)
        (x, y) = (area.midX - room.width / 2 / zoom, area.midY - room.height / 2 / zoom)
    }

    func ground(_ at: CGPoint) -> CGPoint { CGPoint(x: at.x / zoom + x, y: at.y / zoom + y) }
    func screen(_ at: CGPoint) -> CGPoint { CGPoint(x: (at.x - x) * zoom, y: (at.y - y) * zoom) }
    func screen(_ area: CGRect) -> CGRect { CGRect(origin: screen(area.origin), size: CGSize(width: area.width * zoom, height: area.height * zoom)) }

    /// So much larger, with what was at one place of the screen at another now.
    func moved(from: CGPoint, to: CGPoint, by: CGFloat) -> Camera {
        let ground = ground(from)
        var next = self
        next.zoom = min(max(zoom * by, 0.05), 16)
        (next.x, next.y) = (ground.x - to.x / next.zoom, ground.y - to.y / next.zoom)
        return next
    }
}

private func ink(_ name: String) -> Color? {
    switch name {
    case "", "none": nil
    case "text": .ink
    case "line": .ink.opacity(0.18)
    case "raised": .raised
    case "page": .canvas
    case "white": .white
    case "black": .black
    default: tone(name)
    }
}

private func rounded(_ number: CGFloat) -> Double { (Double(number) * 10).rounded() / 10 }

/// A line drawn by hand, without the points that nobody would miss.
private func simpler(_ points: [CGPoint], _ slack: CGFloat) -> [CGPoint] {
    guard points.count > 2, let first = points.first, let last = points.last else { return points }
    let far = points.indices.dropFirst().dropLast().map { (away(points[$0], first, last), $0) }.max { $0.0 < $1.0 }!
    if far.0 <= slack { return [first, last] }
    return simpler(Array(points[...far.1]), slack).dropLast() + simpler(Array(points[far.1...]), slack)
}

private func traced(_ points: [CGPoint], smooth: Bool, closed: Bool) -> Path {
    Path { path in
        guard let first = points.first, let last = points.last else { return }
        path.move(to: first)
        if points.count == 1 { path.addLine(to: CGPoint(x: first.x + 0.1, y: first.y + 0.1)) }
        if smooth && points.count > 2 {
            for (a, b) in zip(points.dropFirst(), points.dropFirst(2)) { path.addQuadCurve(to: CGPoint(x: (a.x + b.x) / 2, y: (a.y + b.y) / 2), control: a) }
            path.addLine(to: last)
        } else { points.dropFirst().forEach { path.addLine(to: $0) } }
        if closed { path.closeSubpath() }
    }
}

private struct Moved: Equatable {
    var id: String, sizes: Bool, by: CGSize

    func after(_ area: CGRect) -> CGRect {
        sizes ? CGRect(x: area.minX, y: area.minY, width: max(area.width + by.width, 8), height: max(area.height + by.height, 8)) : area.offsetBy(dx: by.width, dy: by.height)
    }
}

/// How far shapes that moved are on their way, from 0 to 1.
private struct Gliding<Content: View>: View, Animatable {
    var share: CGFloat
    @ViewBuilder let content: (CGFloat) -> Content
    var animatableData: CGFloat { get { share } set { share = newValue } }
    var body: some View { content(share) }
}

struct DrawingPart: View {
    @Environment(Held.self) private var held
    let part: Part
    @State private var own: Camera?
    @State private var moved: Moved?
    /// Let go there, until the plugin says where it belongs.
    @State private var dropped: Moved?
    @State private var line: [CGPoint] = []
    @State private var pinched: (camera: Camera, at: CGPoint)?
    @State private var start: Camera?
    @State private var from: [String: CGRect] = [:]
    @State private var last: [String: CGRect] = [:]
    @State private var share: CGFloat = 1
    /// The keyboard takes room away, but what is typed into stays as large, and in sight.
    @State private var types = false
    @State private var full = CGSize.zero
    @State private var earlier = CGSize.zero
    @State private var since = Date.distantPast
    @State private var touched: CGPoint?

    private func look(_ shapes: [Shape], _ room: CGSize) -> Camera {
        var camera = own ?? Camera(part, shapes, types && full != .zero ? full : room)
        guard types, let touched, camera.screen(touched).y > room.height - 40 else { return camera }
        camera.y = touched.y - room.height * 0.6 / camera.zoom
        return camera
    }

    var body: some View {
        let shapes = part.parts("items").enumerated().map { Shape($1, $0) }
        GeometryReader { room in
            let camera = look(shapes, room.size)
            Gliding(share: share) { share in content(shapes, camera, room.size, share) }
                .contentShape(Rectangle())
                .gesture(drag(shapes, camera), including: takes(shapes) ? .all : .subviews)
                .simultaneousGesture(pinch(camera), including: moves ? .all : .subviews)
                .simultaneousGesture(SpatialTapGesture().onEnded { touched = camera.ground($0.location) })
                .onChange(of: room.size, initial: true) { if !types { (earlier, full, since) = (full, room.size, .now) } }
                .overlay(alignment: .bottomTrailing) {
                    // Back to all of it, once one has moved away.
                    if moves && own != nil { RoundButton("grow", "See all of it", glyph: 17, lit: .button) { own = nil }.padding(8) }
                }
        }
        .frame(height: part.grow ? nil : part["height"].number.map { CGFloat($0) } ?? 300)
        .clipShape(RoundedRectangle(cornerRadius: part.grow ? 0 : 14, style: .continuous))
        .accessibilityElement(children: .contain).accessibilityLabel(part.text("name"))
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in
            // Room can be made for it before it is told of.
            if !types && since.timeIntervalSinceNow > -0.5 && earlier.width == full.width && earlier.height > full.height { full = earlier }
            types = true
        }
        .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardDidHideNotification)) { _ in types = false }
        .onChange(of: shapes.map(\.area), initial: true) {
            dropped = nil
            from = last
            last = shapes.count > 400 ? [:] : Dictionary(shapes.filter { $0.of.id != nil }.map { ($0.id, $0.area) }) { a, _ in a }
            share = 0
            withAnimation(.glide) { share = 1 }
        }
    }

    private var moves: Bool { part["moves"].isThere ? part["moves"].flag : part.grow }
    private var tool: String { part.text("tool") }
    private func takes(_ shapes: [Shape]) -> Bool { moves || !tool.isEmpty || part["do"].isThere || shapes.contains(where: \.acts) }

    private func place(_ shape: Shape, _ share: CGFloat) -> CGRect {
        if let held = [moved, dropped].compactMap({ $0 }).first(where: { $0.id == shape.id }) { return held.after(shape.area) }
        guard share < 1, let old = from[shape.id] else { return shape.area }
        func mid(_ a: CGFloat, _ b: CGFloat) -> CGFloat { a + (b - a) * share }
        return CGRect(x: mid(old.minX, shape.area.minX), y: mid(old.minY, shape.area.minY), width: mid(old.width, shape.area.width), height: mid(old.height, shape.area.height))
    }

    @ViewBuilder private func content(_ shapes: [Shape], _ camera: Camera, _ room: CGSize, _ share: CGFloat) -> some View {
        let sight = CGRect(origin: .zero, size: room).insetBy(dx: -40, dy: -40)
        let seen = shapes.filter { camera.screen(place($0, share)).insetBy(dx: -$0.thick * camera.zoom - 1, dy: -$0.thick * camera.zoom - 1).intersects(sight) }
        // Between what is painted lie blocks and pictures: what comes after one lies above it.
        let runs = seen.reduce(into: [[Shape]]()) { runs, shape in
            let apart = shape.kind == "block" || shape.kind == "picture"
            if apart || runs.isEmpty || runs.last!.last.map({ $0.kind == "block" || $0.kind == "picture" }) == true { runs.append([shape]) } else { runs[runs.count - 1].append(shape) }
        }
        ZStack(alignment: .topLeading) {
            if let grid = part.some("grid") { Canvas { context, size in ground(context, size, camera, lines: grid == "lines") } }
            ForEach(runs, id: \.first!.id) { run in
                let first = run[0], area = camera.screen(place(first, share))
                if first.kind == "block" {
                    HeldBlock(of: first.of, size: first.area.size, zoom: camera.zoom).frame(width: area.width, height: area.height).offset(x: area.minX, y: area.minY)
                } else if first.kind == "picture" {
                    Small(path: first.of.text("path"), entry: first.of.some("entry"), side: 1000) { image, _ in
                        if let image { Color.clear.overlay { Image(uiImage: image).resizable().scaledToFill() } } else { Color.raised }
                    }
                    .frame(width: area.width, height: area.height).clipShape(RoundedRectangle(cornerRadius: CGFloat(first.of["round"].number ?? 0) * camera.zoom, style: .continuous))
                    .opacity(1 - (first.of["fade"].number ?? 0)).offset(x: area.minX, y: area.minY).allowsHitTesting(false).accessibilityLabel(first.name)
                } else {
                    Canvas { context, _ in for shape in run { paint(context, shape, camera, place(shape, share)) } }.allowsHitTesting(false)
                }
            }
            Canvas { context, _ in
                let chosen = part["chosen"].any is [Any] ? part["chosen"].list.map(said) : [said(part["chosen"])]
                for shape in seen where shape.of.id.map({ chosen.contains($0) }) == true {
                    let area = camera.screen(place(shape, share)).insetBy(dx: -3, dy: -3)
                    context.stroke(Path(roundedRect: area, cornerRadius: 8), with: .color(.accent), lineWidth: 2)
                    if shape.sizes { context.fill(Path(ellipseIn: CGRect(x: area.maxX - 6, y: area.maxY - 6, width: 12, height: 12)), with: .color(.accent)) }
                }
                ghost(context, line.map(camera.screen), camera.zoom)
            }.allowsHitTesting(false)
            // What can be tapped, for whoever has the screen read out.
            ForEach(seen.filter { $0.does && $0.kind != "block" }.prefix(100)) { shape in
                let area = camera.screen(shape.area)
                Color.clear.frame(width: max(area.width, 1), height: max(area.height, 1)).offset(x: area.minX, y: area.minY).allowsHitTesting(false)
                    .accessibilityElement().accessibilityLabel(shape.name).accessibilityAddTraits(.isButton)
                    .accessibilityAction { held.act(shape.of["do"], shape.of["id"].any) }
            }
        }.frame(width: room.width, height: room.height, alignment: .topLeading)
    }

    // MARK: By hand

    private func pinch(_ camera: Camera) -> some Gesture {
        MagnifyGesture(minimumScaleDelta: 0.02).onChanged { now in
            if pinched == nil { (pinched, moved, line) = ((camera, now.startLocation), nil, []) }
            if let pinched { own = pinched.camera.moved(from: pinched.at, to: pinched.at, by: now.magnification) }
        }.onEnded { _ in pinched = nil }
    }

    private func drag(_ shapes: [Shape], _ camera: Camera) -> some Gesture {
        DragGesture(minimumDistance: 0).onChanged { now in
            guard pinched == nil else { return }
            let look = start ?? camera
            if start == nil { start = camera }
            guard hypot(now.translation.width, now.translation.height) > 8 || moved != nil || line.count > 1 else { return }
            let by = CGSize(width: now.translation.width / look.zoom, height: now.translation.height / look.zoom)
            let at = look.ground(now.startLocation)
            // Not the corner of one, when the finger lies on another.
            let under = shapes.last { $0.acts && $0.isAt(at, 0) }
            let corner = shapes.last { $0.sizes && (under == nil || under?.id == $0.id) && hypot($0.area.maxX - at.x, $0.area.maxY - at.y) < 20 / look.zoom }
            if let taken = corner ?? find(shapes, at, look.zoom, \.acts).flatMap({ $0.drags ? $0 : nil }) {
                if moved == nil { held.store.feel(.tap) }
                moved = Moved(id: taken.id, sizes: corner != nil, by: by)
            } else if !tool.isEmpty {
                if line.isEmpty { line = [at] }
                line.append(look.ground(now.location))
            } else if moves { own = look.moved(from: now.startLocation, to: now.location, by: 1) }
        }.onEnded { now in
            let look = start ?? camera, wasMoved = moved, made = line
            (start, moved, line) = (nil, nil, [])
            guard pinched == nil else { return }
            let at = look.ground(now.startLocation)
            if let wasMoved, let shape = shapes.first(where: { $0.id == wasMoved.id }) { return letGo(shape, wasMoved, shapes, at, look.zoom) }
            if made.count > 1 { return make(made, look.zoom) }
            guard hypot(now.translation.width, now.translation.height) <= 8 else { return }
            let shape = find(shapes, at, look.zoom) { $0.acts || $0.of.id != nil }
            if tool == "pen" && shape?.does != true { return make([at], look.zoom) }
            let point: [String: Any] = ["x": rounded(at.x), "y": rounded(at.y)]
            if let shape, shape.does { held.act(shape.of["do"], shape.of["id"].any) }
            // A tap is as good as a hold where a tap does nothing else.
            else if let shape, !shape.menu.isEmpty { held.menu(shape.name, shape.menu) }
            else if let id = shape?.of["id"].any { held.act(part["do"], point.merging(["id": id]) { a, _ in a }) }
            else { held.act(part["do"], point) }
        }
    }

    private func letGo(_ shape: Shape, _ moved: Moved, _ shapes: [Shape], _ at: CGPoint, _ zoom: CGFloat) {
        let area = moved.after(shape.area), action = part[moved.sizes ? "size" : "move"]
        if action.isThere {
            dropped = moved
            Task { try? await Task.sleep(for: .seconds(1.2)); if dropped == moved { withAnimation(.glide) { dropped = nil } } }
        }
        held.store.feel(.tap)
        var told: [String: Any] = ["id": shape.of["id"].any ?? NSNull()]
        if moved.sizes {
            told.merge(["x": rounded(shape.corner.x), "y": rounded(shape.corner.y), "w": rounded(area.width), "h": rounded(area.height)]) { a, _ in a }
        } else {
            let below = find(shapes, CGPoint(x: at.x + moved.by.width, y: at.y + moved.by.height), zoom) { $0.id != shape.id && $0.of.id != nil }
            told.merge(["x": rounded(shape.corner.x + moved.by.width), "y": rounded(shape.corner.y + moved.by.height), "on": below?.of["id"].any ?? NSNull()]) { a, _ in a }
        }
        held.act(action, told)
    }

    private func make(_ points: [CGPoint], _ zoom: CGFloat) {
        guard let first = points.first, let last = points.last else { return }
        func flat(_ all: [CGPoint]) -> [Double] { all.flatMap { [rounded($0.x), rounded($0.y)] } }
        if tool == "pen" { return held.act(part["made"], ["tool": tool, "points": flat(simpler(points, 0.7 / zoom))]) }
        if hypot(last.x - first.x, last.y - first.y) * zoom < 6 { return }
        if tool == "line" { return held.act(part["made"], ["tool": tool, "points": flat([first, last])]) }
        held.act(part["made"], ["tool": tool, "x": rounded(min(first.x, last.x)), "y": rounded(min(first.y, last.y)), "w": rounded(abs(last.x - first.x)), "h": rounded(abs(last.y - first.y))])
    }

    // MARK: To paint

    private func ghost(_ context: GraphicsContext, _ points: [CGPoint], _ zoom: CGFloat) {
        guard let first = points.first, let last = points.last, points.count > 1 else { return }
        switch tool {
        case "pen": context.stroke(traced(points, smooth: true, closed: false), with: .color(.ink), style: StrokeStyle(lineWidth: max(2 * zoom, 1), lineCap: .round, lineJoin: .round))
        case "line": context.stroke(traced([first, last], smooth: false, closed: false), with: .color(.accent), lineWidth: 2)
        default:
            let area = Path(roundedRect: CGRect(x: min(first.x, last.x), y: min(first.y, last.y), width: abs(last.x - first.x), height: abs(last.y - first.y)), cornerRadius: 4)
            context.fill(area, with: .color(.accent.opacity(0.1)))
            context.stroke(area, with: .color(.accent), lineWidth: 1.5)
        }
    }

    private func ground(_ context: GraphicsContext, _ size: CGSize, _ camera: Camera, lines: Bool) {
        var step: CGFloat = 24
        while step * camera.zoom < 14 { step *= 2 }
        while step * camera.zoom > 48 { step /= 2 }
        step *= camera.zoom
        func first(_ corner: CGFloat) -> CGFloat { let left = (-corner * camera.zoom).truncatingRemainder(dividingBy: step); return left < 0 ? left + step : left }
        let marks = Path { path in
            for x in stride(from: first(camera.x), to: size.width, by: step) {
                if lines { path.addRect(CGRect(x: x, y: 0, width: 1, height: size.height)) } else {
                    for y in stride(from: first(camera.y), to: size.height, by: step) { path.addEllipse(in: CGRect(x: x - 1, y: y - 1, width: 2, height: 2)) }
                }
            }
            if lines { for y in stride(from: first(camera.y), to: size.height, by: step) { path.addRect(CGRect(x: 0, y: y, width: size.width, height: 1)) } }
        }
        context.fill(marks, with: .color(.ink.opacity(lines ? 0.05 : 0.13)))
    }

    private func paint(_ all: GraphicsContext, _ shape: Shape, _ camera: Camera, _ place: CGRect) {
        let of = shape.of, area = camera.screen(place), zoom = camera.zoom, isBox = shape.kind == "rect" || shape.kind == "circle"
        var context = all
        context.opacity = 1 - min(max(of["fade"].number ?? 0, 0), 1)
        let plain = isBox && !of["fill"].isThere && !of["line"].isThere, soft = of["soft"].flag
        let fill = plain ? Color.raised : ink(of.text("fill")), line = plain ? ink("line") : ink(of.text("line"))
        let thick = shape.thick > 0 ? max(shape.thick * zoom, 0.75) : 0
        switch shape.kind {
        case "rect", "circle":
            let round = min(CGFloat(of["round"].number ?? 0) * zoom, min(area.width, area.height) / 2)
            func outline(_ area: CGRect) -> Path { shape.kind == "circle" ? Path(ellipseIn: area) : Path(roundedRect: area, cornerRadius: round) }
            if let fill { context.fill(outline(area), with: .color(fill.opacity(soft ? 0.18 : 1))) }
            // The line lies within, as it does on a computer.
            if let line, thick > 0 { context.stroke(outline(area.insetBy(dx: min(thick, area.width) / 2, dy: min(thick, area.height) / 2)), with: .color(line), lineWidth: thick) }
            if let text = of.some("text") {
                let usual: Color = plain || fill == nil ? .ink : soft ? fill! : isBright(fill!, context) ? .black.opacity(0.86) : .white
                words(context, of, text, area, ink(of.text("tone")) ?? usual, zoom, centred: true)
            }
        case "text": words(context, of, of.text("text"), area, ink(of.text("tone")) ?? .ink, zoom, centred: false)
        case "line":
            let old = camera.screen(shape.area).origin, by = CGPoint(x: area.minX - old.x, y: area.minY - old.y)
            let points = shape.points.map { let at = camera.screen($0); return CGPoint(x: at.x + by.x, y: at.y + by.y) }
            let path = traced(points, smooth: of["smooth"].flag, closed: shape.closed), color = line ?? .ink, dash = of["dash"].flag
            if shape.closed, let fill { context.fill(path, with: .color(fill.opacity(soft ? 0.18 : 1))) }
            context.stroke(path, with: .color(color), style: StrokeStyle(lineWidth: thick, lineCap: dash ? .butt : .round, lineJoin: .round, dash: dash ? [thick * 3, thick * 2.5] : []))
            let ends = of.text("arrow")
            if points.count > 1 && ["end", "both"].contains(ends) { arrow(context, points[points.count - 2], points[points.count - 1], thick, color) }
            if points.count > 1 && ["start", "both"].contains(ends) { arrow(context, points[1], points[0], thick, color) }
        case "icon":
            let icon = of.text("icon"), path = Outline(name: icons[icon] == nil ? "puzzle" : icon).path(in: CGRect(origin: .zero, size: area.size))
            context.stroke(path.offsetBy(dx: area.minX, dy: area.minY), with: .color(ink(of.text("tone")) ?? .soft), style: StrokeStyle(lineWidth: area.width * 1.8 / 24, lineCap: .round, lineJoin: .round))
        default: break
        }
    }

    private func isBright(_ color: Color, _ context: GraphicsContext) -> Bool {
        let rgb = color.resolve(in: context.environment)
        return 0.299 * rgb.red + 0.587 * rgb.green + 0.114 * rgb.blue > 0.58
    }

    private func arrow(_ context: GraphicsContext, _ from: CGPoint, _ to: CGPoint, _ thick: CGFloat, _ color: Color) {
        let long = max(hypot(to.x - from.x, to.y - from.y), 0.001), x = (to.x - from.x) / long, y = (to.y - from.y) / long, reach = 5 + thick * 2.6
        let back = CGPoint(x: to.x - x * reach, y: to.y - y * reach), side = reach * 0.55
        let head = [CGPoint(x: to.x + x * thick, y: to.y + y * thick), CGPoint(x: back.x - y * side, y: back.y + x * side), CGPoint(x: back.x + y * side, y: back.y - x * side)]
        context.fill(traced(head, smooth: false, closed: true), with: .color(color))
    }

    private func words(_ context: GraphicsContext, _ of: Part, _ text: String, _ area: CGRect, _ color: Color, _ zoom: CGFloat, centred: Bool) {
        let points = min(max(CGFloat(of["size"].number ?? 14), 1), 400) * zoom
        if points < 2.5 || text.isEmpty { return }
        let made = context.resolve(Text(text).font(.system(size: points, weight: of["strong"].flag ? .semibold : .regular, design: of["mono"].flag ? .monospaced : .default)).foregroundStyle(color))
        let wraps = centred || of["w"].isThere, inset = centred ? 4 * zoom : 0
        let size = made.measure(in: CGSize(width: wraps ? max(area.width - inset * 2, 1) : .infinity, height: .infinity))
        let align = of.some("align") ?? (centred ? "center" : "start")
        let x = align == "center" ? area.midX - size.width / 2 : align == "end" ? area.maxX - inset - size.width : area.minX + inset
        context.draw(made, in: CGRect(x: x, y: centred ? area.midY - size.height / 2 : area.minY, width: size.width, height: size.height))
    }
}

/// Another block, among shapes: laid out at its own size, and as large as the ground is looked at.
private struct HeldBlock: View {
    let of: Part, size: CGSize, zoom: CGFloat

    var body: some View {
        // From there one could not read it anyway, and it may be one of many.
        if zoom < 0.12 { Color.clear.lit(.card, 14 * zoom) } else {
            VStack(alignment: .leading, spacing: 0) {
                // By this it is taken along, as all below is used itself.
                if of.some("title") != nil || of["drag"].flag { Text(of.text("title")).type(13, .muted).lineLimit(1).padding(.horizontal, 14).padding(.vertical, 7) }
                HeldInside(of: of).frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .frame(width: size.width, height: size.height).scaleEffect(zoom, anchor: .topLeading)
            .frame(width: size.width * zoom, height: size.height * zoom, alignment: .topLeading)
            .lit(.card, 14 * zoom).clipShape(RoundedRectangle(cornerRadius: 14 * zoom, style: .continuous))
        }
    }
}

/// What is in a block that lies in another. Views are alive; the rest has a page of its own on a phone.
struct HeldInside: View {
    @Environment(Held.self) private var held
    let of: Part

    var body: some View {
        let store = held.store, pieces = of.text("block").split(separator: ":", maxSplits: 1).map(String.init)
        let kind = pieces.first ?? "", id = pieces.last ?? ""
        if kind == "view", id != held.view, store.views.contains(where: { $0.id == id }) {
            Group {
                if let tree = store.trees[id] { ViewTree(tree: tree).padding(.top, 10).environment(store.held(id, held.nav)) } else { Working().frame(maxWidth: .infinity, maxHeight: .infinity) }
            }
            .onChange(of: store.current, initial: true) { store.watchInside(id, true) }.onDisappear { store.watchInside(id, false) }
        } else {
            let shell = store.shells.first { kind == "terminal" && $0.id == id }
            let chat = store.sessions.first { kind == "chat" && $0.sid == id }
            // One in the computer's own browser is looked at there, any other is loaded here.
            let page = kind == "page" ? ["page:", "live:"].lazy.compactMap { from in store.openNow.all.first { $0.id == from + id } }.first : nil
            let opens: (() -> Void)? = if let shell { { store.chosenShell[store.meta.cwd ?? ""] = shell.id; held.nav.show(.terminal) } }
                else if chat != nil { { store.open(id); held.nav.leave() } }
                else if kind == "file" { { store.showFile(id) } }
                else if let page, page.kind == "live" || !page.address.isEmpty { { held.nav.go(store, page.id) } } else { nil }
            VStack(spacing: 5) {
                Icon(kind == "terminal" ? "terminal" : kind == "chat" ? "chat" : kind == "page" ? "globe" : kind == "file" ? "file" : "puzzle", 22, .soft)
                Text(shell?.title ?? chat?.title ?? page?.title ?? of.some("title") ?? kind.capitalized).type(14).lineLimit(1)
                Text(opens == nil ? "Is not here" : "Tap to open it").type(12.5, .faint).lineLimit(1)
            }
            .padding(12).frame(maxWidth: .infinity, maxHeight: .infinity).contentShape(Rectangle())
            .press { opens?() }
        }
    }
}
