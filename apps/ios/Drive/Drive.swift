import XCTest

/// Plays the steps in `/tmp/tive-steps`, one per line, on the app as it is running. For looking at it while working on it.
final class Drive: XCTestCase {
    func testSteps() throws {
        guard let steps = try? String(contentsOfFile: "/tmp/tive-steps", encoding: .utf8) else { throw XCTSkip("no steps") }
        continueAfterFailure = true
        var app = XCUIApplication(bundleIdentifier: "app.tive.Tive")
        app.activate()
        var said = ""
        func find(_ label: String) -> XCUIElement? {
            for match in [NSPredicate(format: "label == %@ OR identifier == %@", label, label), NSPredicate(format: "label BEGINSWITH %@", label), NSPredicate(format: "label CONTAINS %@", label)] {
                let all = app.descendants(matching: .any).matching(match).allElementsBoundByIndex.filter { $0.frame.width > 0 && $0.frame.minX > -5 && $0.frame.minX < app.frame.width }
                if let last = all.last(where: \.isHittable) ?? all.last { return last }
            }
            return nil
        }
        func spot(_ x: Double, _ y: Double) -> XCUICoordinate { app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: x, dy: y)) }
        for step in steps.split(separator: "\n") {
            let parts = step.split(separator: " ", maxSplits: 1), rest = parts.count > 1 ? String(parts[1]) : ""
            let n = rest.split(separator: " ").compactMap { Double($0) }
            switch parts[0] {
            case "tap": if let found = find(rest) { found.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap() } else { said += "not there: \(rest)\n" }
            case "hold": find(rest)?.press(forDuration: 0.8)
            case "at": spot(n[0], n[1]).tap()
            case "press": spot(n[0], n[1]).press(forDuration: n.count > 2 ? n[2] : 1)
            case "type": app.typeText(rest.replacingOccurrences(of: "\\n", with: "\n"))
            case "swipe": spot(n[0], n[1]).press(forDuration: 0.02, thenDragTo: spot(n[2], n[3]), withVelocity: XCUIGestureVelocity(n.count > 4 ? n[4] : 800), thenHoldForDuration: n.count > 5 ? n[5] : 0)
            // Two fingers on a drawing, apart by so much: `pinch 2.0 Canvas`.
            case "pinch": app.otherElements[rest.split(separator: " ").last.map(String.init) ?? ""].firstMatch.pinch(withScale: n.first ?? 2, velocity: (n.first ?? 2) < 1 ? -1 : 1)
            case "wait": Thread.sleep(forTimeInterval: n.first ?? 1)
            case "where": said += "\(rest): \(find(rest).map { "\($0.frame)" } ?? "none")\n"
            case "tree": said += app.debugDescription + "\n"
            case "shot": try app.screenshot().pngRepresentation.write(to: URL(filePath: rest))
            case "copy": UIPasteboard.general.image = UIImage(contentsOfFile: rest)
            case "springboard": XCUIApplication(bundleIdentifier: "com.apple.springboard").buttons[rest].tap()
            // Scrolls until it can be seen.
            case "reach":
                for _ in 0..<14 {
                    if let there = find(rest), there.frame.minY > 130, there.frame.maxY < app.frame.height - 60 { break }
                    let up = (find(rest)?.frame.minY ?? 900) < 130
                    spot(200, up ? 350 : 600).press(forDuration: 0.05, thenDragTo: spot(200, up ? 600 : 350), withVelocity: 600, thenHoldForDuration: 0.2)
                }
            // Goes on in another app, such as com.apple.mobilesafari.
            case "in": app = XCUIApplication(bundleIdentifier: rest); app.activate()
            // Wide enough for two at once, as an iPad is.
            case "turn": XCUIDevice.shared.orientation = rest == "back" ? .portrait : .landscapeLeft
            case "home": XCUIDevice.shared.press(.home)
            case "open": app.open(URL(string: rest)!)
            default: said += "what is \(step)?\n"
            }
        }
        try said.write(toFile: "/tmp/tive-said", atomically: true, encoding: .utf8)
    }
}
