// Rehearse's runner on an iOS simulator or a wired iPhone: the screen's tree,
// touches and typing through XCUITest, for what an app's own driver can't
// reach (the system's alerts, an app with no driver in it, a web view's page).
//
// One test that serves until it is told to stop, or ended: it listens on
// its device's loopback at the port it is given, and answers one JSON line
// per request after the first line, the run's token. A simulator shares the
// Mac's loopback; an iPhone's is reached over the cable, through the Mac's
// usbmuxd. The port and the token come in its environment, never its arguments:
// xcodebuild hands it `TEST_RUNNER_REHEARSE_PORT` as `REHEARSE_PORT`.
//
// Rectangles and points are in the screen's pixels, as Rehearse's drivers
// give them; XCUITest's are in points.

import CoreLocation
import Foundation
import UIKit
import XCTest

final class RehearseRunner: XCTestCase {
    func testServe() throws {
        let env = ProcessInfo.processInfo.environment
        guard let port = env["REHEARSE_PORT"].flatMap({ UInt16($0) }),
              let token = env["REHEARSE_TOKEN"], !token.isEmpty
        else {
            XCTFail("no REHEARSE_PORT or REHEARSE_TOKEN")
            return
        }
        let server = Server(token: token)
        try server.listen(port: port)
        let thread = Thread { server.serve() }
        thread.start()
        while !server.stopped {
            _ = RunLoop.current.run(mode: .default, before: Date(timeIntervalSinceNow: 0.2))
        }
    }
}

struct Failure: Error {
    let message: String
}

final class Server {
    let token: String
    private var fd: Int32 = -1
    private let state = NSLock()
    private var done = false
    var stopped: Bool {
        state.lock()
        defer { state.unlock() }
        return done
    }

    private let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
    /// The apps the last tree was asked of: where typing goes.
    private var apps: [String] = []
    private var scale: Double { Double(UIScreen.main.scale) }

    init(token: String) {
        self.token = token
    }

    func listen(port: UInt16) throws {
        fd = socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { throw Failure(message: "socket: \(errno)") }
        var yes: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &yes, socklen_t(MemoryLayout<Int32>.size))
        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = port.bigEndian
        addr.sin_addr.s_addr = inet_addr("127.0.0.1")
        let bound = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size)) }
        }
        guard bound == 0 else { throw Failure(message: "bind to \(port): \(errno)") }
        guard Darwin.listen(fd, 4) == 0 else { throw Failure(message: "listen: \(errno)") }
    }

    /// One connection at a time, as Rehearse makes one.
    func serve() {
        while !stopped {
            let c = accept(fd, nil, nil)
            if c < 0 { continue }
            connection(c)
            close(c)
        }
    }

    private func connection(_ c: Int32) {
        var buffer = Data()
        var first = true
        var chunk = [UInt8](repeating: 0, count: 65536)
        while !stopped {
            let n = read(c, &chunk, chunk.count)
            if n <= 0 { return }
            buffer.append(chunk, count: n)
            while let nl = buffer.firstIndex(of: 10) {
                let line = String(decoding: buffer[buffer.startIndex..<nl], as: UTF8.self)
                buffer.removeSubrange(buffer.startIndex...nl)
                if first {
                    // A connection without the run's token is closed unanswered.
                    if line.trimmingCharacters(in: .whitespaces) != token { return }
                    first = false
                    continue
                }
                var answer: [String: Any] = [:]
                DispatchQueue.main.sync { answer = self.answer(line) }
                guard var out = try? JSONSerialization.data(withJSONObject: answer) else { return }
                out.append(10)
                let sent = out.withUnsafeBytes { write(c, $0.baseAddress, out.count) }
                if sent != out.count { return }
            }
        }
    }

    private func answer(_ line: String) -> [String: Any] {
        var res: [String: Any] = [:]
        do {
            guard let data = line.data(using: .utf8),
                  let req = try JSONSerialization.jsonObject(with: data) as? [String: Any]
            else { throw Failure(message: "not a JSON object") }
            res["id"] = req["id"]
            try handle(req, &res)
        } catch let f as Failure {
            res["error"] = f.message
        } catch {
            res["error"] = "\(error)"
        }
        return res
    }

    private func num(_ req: [String: Any], _ key: String) throws -> Double {
        guard let n = req[key] as? NSNumber else { throw Failure(message: "no \(key)") }
        return n.doubleValue
    }

    private func handle(_ req: [String: Any], _ res: inout [String: Any]) throws {
        let op = req["op"] as? String ?? ""
        switch op {
        case "ping":
            break
        case "stop":
            state.lock()
            done = true
            state.unlock()
        case "screen":
            let size = UIScreen.main.bounds.size
            res["width"] = Double(size.width) * scale
            res["height"] = Double(size.height) * scale
            res["scale"] = scale
        case "tree":
            apps = req["apps"] as? [String] ?? []
            res["elements"] = try tree()
        case "tap":
            at(try num(req, "x"), try num(req, "y")).tap()
        case "doubleTap":
            at(try num(req, "x"), try num(req, "y")).doubleTap()
        case "longPress":
            let ms = (req["ms"] as? NSNumber)?.doubleValue ?? 1000
            at(try num(req, "x"), try num(req, "y")).press(forDuration: ms / 1000)
        case "swipe":
            let (x1, y1, x2, y2) = (try num(req, "x1"), try num(req, "y1"), try num(req, "x2"), try num(req, "y2"))
            let ms = max((req["ms"] as? NSNumber)?.doubleValue ?? 400, 50)
            let points = hypot(x2 - x1, y2 - y1) / scale
            at(x1, y1).press(
                forDuration: 0.05,
                thenDragTo: at(x2, y2),
                withVelocity: XCUIGestureVelocity(CGFloat(max(points / (ms / 1000), 100))),
                thenHoldForDuration: 0.05
            )
        case "type":
            try focused().typeText(req["text"] as? String ?? "")
        case "setText":
            let field = try focused()
            let now = field.value as? String ?? ""
            let shown = (now.isEmpty || now == field.placeholderValue) ? 0 : now.count
            if shown > 0 {
                // The cursor to the end, then everything before it gone.
                field.coordinate(withNormalizedOffset: CGVector(dx: 0.97, dy: 0.5)).tap()
                field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: shown))
            }
            field.typeText(req["text"] as? String ?? "")
        case "erase":
            let count = max(1, min((req["count"] as? NSNumber)?.intValue ?? 1, 500))
            try focused().typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: count))
        case "key":
            try key(req["key"] as? String ?? "")
        case "resetPermission":
            // The app asks again, as it did first: on an iPhone, the one answer that can be set ahead.
            guard let bundle = req["bundle"] as? String else { throw Failure(message: "no bundle") }
            XCUIApplication(bundleIdentifier: bundle).resetAuthorizationStatus(for: try resource(req["name"] as? String ?? ""))
        case "appearance":
            if let dark = req["dark"] as? Bool {
                XCUIDevice.shared.appearance = dark ? .dark : .light
            }
            switch XCUIDevice.shared.appearance {
            case .dark: res["dark"] = true
            case .light: res["dark"] = false
            default: break
            }
        case "location":
            if let lat = req["latitude"] as? NSNumber, let lon = req["longitude"] as? NSNumber {
                XCUIDevice.shared.location = XCUILocation(
                    location: CLLocation(latitude: lat.doubleValue, longitude: lon.doubleValue))
            } else {
                XCUIDevice.shared.location = nil
            }
        case "closeAlerts":
            closeAlerts()
        case "still":
            res["still"] = still(quiet: try num(req, "quiet") / 1000, timeout: try num(req, "timeout") / 1000)
        case "screenshot":
            res["png"] = XCUIScreen.main.screenshot().pngRepresentation.base64EncodedString()
        default:
            throw Failure(message: "no op \(op)")
        }
    }

    /// Closes SpringBoard's alerts, one over the other, by the button that declines: of two the first
    /// ("Cancel", "Don't Allow"), of more the last. By its place, as its words are in any language.
    private func closeAlerts() {
        for _ in 0..<5 {
            let alert = springboard.alerts.firstMatch
            guard alert.exists else { return }
            let buttons = alert.buttons
            let count = buttons.count
            guard count > 0 else { return }
            buttons.element(boundBy: count == 2 ? 0 : count - 1).tap()
            let gone = Date(timeIntervalSinceNow: 2)
            while alert.exists && Date() < gone { Thread.sleep(forTimeInterval: 0.1) }
        }
    }

    /// Whether the screen stops moving within `timeout` seconds: nothing on it changed for `quiet`.
    /// XCUITest waits for SpringBoard alone before a touch, not for the app or a sheet over it.
    private func still(quiet: TimeInterval, timeout: TimeInterval) -> Bool {
        let end = Date(timeIntervalSinceNow: timeout)
        var last = look()
        var since = Date()
        while Date().timeIntervalSince(since) < quiet {
            if Date() >= end { return false }
            Thread.sleep(forTimeInterval: 0.05)
            let taken = Date()
            let now = look()
            if moved(from: last, to: now) { since = taken }
            last = now
        }
        return true
    }

    /// The screen, small and grey: enough to see something move.
    private func look() -> [UInt8] {
        let (width, height) = (160, 320)
        var grey = [UInt8](repeating: 0, count: width * height)
        guard let image = XCUIScreen.main.screenshot().image.cgImage else { return grey }
        grey.withUnsafeMutableBytes { bytes in
            let context = CGContext(
                data: bytes.baseAddress, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width,
                space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
            context?.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        }
        return grey
    }

    /// Whether more of the screen changed than a cursor that blinks, a clock or a small spinner does.
    private func moved(from a: [UInt8], to b: [UInt8]) -> Bool {
        var changed = 0
        for i in 0..<min(a.count, b.count) where abs(Int(a[i]) - Int(b[i])) > 8 { changed += 1 }
        return changed * 500 > a.count
    }

    /// A point on the screen, from pixels.
    private func at(_ x: Double, _ y: Double) -> XCUICoordinate {
        springboard.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: x / scale, dy: y / scale))
    }

    /// The apps in front, then SpringBoard, which shows the system's alerts over them.
    private func front() -> [XCUIApplication] {
        apps.map { XCUIApplication(bundleIdentifier: $0) }.filter { $0.state == .runningForeground } + [springboard]
    }

    /// What has the keyboard's focus, in the apps in front or the system's.
    private func focused() throws -> XCUIElement {
        let has = NSPredicate(format: "hasKeyboardFocus == true")
        for app in front().reversed() {
            let found = app.descendants(matching: .any).matching(has).firstMatch
            if found.exists { return found }
        }
        throw Failure(message: "no field has the focus")
    }

    private func resource(_ name: String) throws -> XCUIProtectedResource {
        switch name {
        case "microphone": return .microphone
        case "camera": return .camera
        case "location", "backgroundLocation": return .location
        case "contacts": return .contacts
        case "calendar": return .calendar
        case "reminders": return .reminders
        case "photos": return .photos
        case "media-library": return .mediaLibrary
        case "bluetooth": return .bluetooth
        case "homeKit": return .homeKit
        default: throw Failure(message: "no permission \(name)")
        }
    }

    private func key(_ name: String) throws {
        switch name {
        case "home":
            XCUIDevice.shared.press(.home)
        case "enter":
            try focused().typeText("\n")
        case "tab":
            try focused().typeText("\t")
        case "space":
            try focused().typeText(" ")
        case "backspace":
            try focused().typeText(XCUIKeyboardKey.delete.rawValue)
        default:
            throw Failure(message: "no key \(name)")
        }
    }

    private func tree() throws -> [[String: Any]] {
        var out: [[String: Any]] = []
        for app in front() {
            walk(try app.snapshot(), parent: 0, out: &out, depth: 0)
        }
        return out
    }

    private func walk(_ s: XCUIElementSnapshot, parent: Int, out: inout [[String: Any]], depth: Int) {
        if out.count >= 5000 || depth > 60 { return }
        let me = out.count + 1
        let f = s.frame
        var e: [String: Any] = [
            "node": me,
            "type": name(s.elementType),
            "rect": [Double(f.minX) * scale, Double(f.minY) * scale, Double(f.width) * scale, Double(f.height) * scale],
            "enabled": s.isEnabled,
            "selected": s.isSelected,
            "focused": s.hasFocus,
        ]
        if parent > 0 { e["parent"] = parent }
        if !s.identifier.isEmpty { e["id"] = s.identifier }
        if !s.label.isEmpty { e["label"] = s.label }
        if let v = s.value as? String, !v.isEmpty { e["value"] = v }
        if let v = s.value as? NSNumber { e["value"] = v.stringValue }
        if let p = s.placeholderValue, !p.isEmpty { e["placeholder"] = p }
        out.append(e)
        for c in s.children {
            walk(c, parent: me, out: &out, depth: depth + 1)
        }
    }

    private func name(_ t: XCUIElement.ElementType) -> String {
        switch t {
        case .application: return "application"
        case .window: return "window"
        case .alert: return "alert"
        case .sheet: return "sheet"
        case .button: return "button"
        case .radioButton: return "radioButton"
        case .checkBox: return "checkBox"
        case .keyboard: return "keyboard"
        case .key: return "key"
        case .navigationBar: return "navigationBar"
        case .tabBar: return "tabBar"
        case .statusBar: return "statusBar"
        case .table: return "table"
        case .cell: return "cell"
        case .collectionView: return "collectionView"
        case .scrollView: return "scrollView"
        case .slider: return "slider"
        case .switch: return "switch"
        case .toggle: return "toggle"
        case .link: return "link"
        case .image: return "image"
        case .icon: return "icon"
        case .searchField: return "searchField"
        case .staticText: return "staticText"
        case .textField: return "textField"
        case .secureTextField: return "secureTextField"
        case .textView: return "textView"
        case .webView: return "webView"
        case .segmentedControl: return "segmentedControl"
        case .picker: return "picker"
        case .pickerWheel: return "pickerWheel"
        case .stepper: return "stepper"
        case .progressIndicator: return "progressIndicator"
        case .activityIndicator: return "activityIndicator"
        case .menuItem: return "menuItem"
        case .tab: return "tab"
        default: return "other"
        }
    }
}
