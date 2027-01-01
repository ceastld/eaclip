// CI only. Capture exactly one verified window belonging to a fresh fixture.
// Never capture the desktop or fall back to the frontmost window.
import AppKit
import CoreGraphics
import Metal

struct ProbeFailure: Error, CustomStringConvertible {
    let description: String
    init(_ description: String) { self.description = description }
}

func ownedWindow(_ app: Process, width: Double, height: Double) -> UInt32? {
    guard app.isRunning else { return nil }
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                          kCGNullWindowID) as? [[String: Any]] ?? []
    let owned = list.filter { row in
        row[kCGWindowOwnerPID as String] as? Int32 == app.processIdentifier &&
        row[kCGWindowLayer as String] as? Int == 0
    }
    guard owned.count == 1,
          let bounds = owned[0][kCGWindowBounds as String] as? [String: Any],
          let w = bounds["Width"] as? Double, let h = bounds["Height"] as? Double,
          abs(w - width) <= 2, abs(h - height) <= 2,
          let number = owned[0][kCGWindowNumber as String] as? UInt32, number > 0 else { return nil }
    return number
}

// Catch a blank/transparent Metal surface even if the process reported a layout.
func meanBrightness(_ image: NSBitmapImageRep) throws -> Double {
    var values = [Double]()
    for y in stride(from: 4, to: image.pixelsHigh, by: max(1, image.pixelsHigh / 80)) {
        for x in stride(from: 4, to: image.pixelsWide, by: max(1, image.pixelsWide / 100)) {
            guard let pixel = image.colorAt(x: x, y: y)?.usingColorSpace(.sRGB),
                  pixel.alphaComponent > 0.5 else { continue }
            values.append(Double(pixel.redComponent + pixel.greenComponent + pixel.blueComponent) / 3)
        }
    }
    guard values.count > 1000, let low = values.min(), let high = values.max(), high-low > 0.2 else {
        throw ProbeFailure("The GPUI window did not contain a rendered interface.")
    }
    return values.reduce(0, +) / Double(values.count)
}

enum ListFrame: String {
    case source, gallery, panel
}

func captureFixture(root: URL, host: URL, workspace: Bool, theme: String,
                    clipboardOnly: Bool = false, list: ListFrame? = nil, flow: Bool = false,
                    section: String? = nil) throws -> Double {
    let session = UUID().uuidString.lowercased()
    let prefix = (section ?? list?.rawValue ?? (workspace ? "workspace" : "history")) + "-"
    let name = flow ? "flows-" + theme : (clipboardOnly ? "workspace-clipboard" : prefix + theme)
    let query = theme == "light" ? "" : "快速复制"
    let output = root.appendingPathComponent("\(session).png")
    let app = Process()
    let report: URL
    if workspace || list != nil {
        report = host.deletingLastPathComponent().appendingPathComponent(".tmp")
            .appendingPathComponent("macos-workspace-\(session)").appendingPathComponent("ready.json")
        app.executableURL = host.appendingPathComponent("target/debug/examples/macos_workspace_visual")
        let mode = (section ?? list?.rawValue).map { "--\($0)-fixture" }
            ?? (clipboardOnly ? "--clipboard-only-fixture" : "--workspace-fixture")
        app.arguments = [flow ? "--flow-fixture" : mode, theme, session]
        var environment = ProcessInfo.processInfo.environment
        environment["EACLIP_MAC_WORKSPACE_VISUAL"] = "1"
        app.environment = environment
    } else {
        report = root.appendingPathComponent("\(session).json")
        app.executableURL = root.appendingPathComponent("EaClip Dev.app/Contents/MacOS/cliphost-gpui")
        app.arguments = ["--fixture", "--snapshot", "--theme", theme, "--language", "zh-CN",
                         "--query", query, "--width", "440", "--height", "680",
                         "--report", report.path, "--exit-after-ms", "9000"]
    }
    try app.run()
    defer {
        if app.isRunning { app.terminate() }
        app.waitUntilExit()
    }
    var window: UInt32?
    var width = 440.0, height = 680.0
    let attempts = list == nil && section == nil ? 46 : 130
    for _ in 0..<attempts {
        Thread.sleep(forTimeInterval: 0.15)
        guard app.isRunning else { break }
        guard let data = try? Data(contentsOf: report),
              let info = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              info["theme"] as? String == theme, info["language"] as? String == "zh-CN" else { continue }
        if let frame = list {
            guard info["fixture"] as? String == frame.rawValue,
                  info["pid"] as? Int32 == app.processIdentifier,
                  info["session"] as? String == session, info["isolated"] as? Bool == true else {
                throw ProbeFailure("Unexpected list session for \(name).")
            }
            if frame == .panel {
                guard let w = info["width"] as? Double, (330.0...600.0).contains(w),
                      let h = info["height"] as? Double, (300.0...720.0).contains(h) else {
                    throw ProbeFailure("Unexpected panel size.")
                }
                width = w
                height = h
            }
        } else if workspace {
            guard let capture = info["capture"] as? Bool, capture != clipboardOnly else {
                throw ProbeFailure("Unexpected capture setting for \(name).")
            }
            guard info["fixture"] as? String == "macos-workspace", info["flow"] as? Bool == flow,
                  info["pid"] as? Int32 == app.processIdentifier, info["session"] as? String == session,
                  info["isolated"] as? Bool == true,
                  info["active"] as? String == (section ?? "home"), info["home"] as? Bool == true,
                  let pages = info["pages"] as? [String], pages.contains("home"), pages.contains("clip"),
                  pages.contains("shot-gallery") == capture, pages.contains("shot-pins") == capture,
                  pages.contains("shot-capture") == capture, !pages.contains("shot-save"), !pages.contains("shot-record"),
                  let w = info["width"] as? Double, let h = info["height"] as? Double,
                  (600.0...2400.0).contains(w), (400.0...1800.0).contains(h) else {
                throw ProbeFailure("\(name) did not reach the isolated GPUI workspace.")
            }
            width = w
            height = h
        } else {
            guard info["mode"] as? String == "fixture", info["nativeHostStarted"] as? Bool == false,
                  info["snapshot"] as? Bool == true, info["query"] as? String == query,
                  (info["rowsBuilt"] as? Int ?? 0) > 0,
                  (info["rowBounds"] as? [Any])?.isEmpty == false,
                  (info["elapsedMs"] as? Double ?? 0) >= 1200 else { continue }
        }
        if let candidate = ownedWindow(app, width: width, height: height) {
            window = candidate
            break
        }
    }
    guard let window, app.isRunning else {
        throw ProbeFailure("No unique rendered GPUI fixture window for \(name).")
    }
    let capture = Process()
    capture.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    capture.arguments = ["-x", "-o", "-l\(window)", output.path]
    try capture.run()
    capture.waitUntilExit()
    guard capture.terminationStatus == 0,
          ownedWindow(app, width: width, height: height) == window,
          let png = try? Data(contentsOf: output), let bitmap = NSBitmapImageRep(data: png) else {
        throw ProbeFailure("Could not capture the isolated \(name) window.")
    }
    // Keep scale and pixel arithmetic explicit for the Xcode 16 Swift compiler.
    let pixelsWide = Double(bitmap.pixelsWide)
    let pixelsHigh = Double(bitmap.pixelsHigh)
    func matchesScale(_ scale: Double) -> Bool {
        let dx: Double = pixelsWide - scale * width
        let dy: Double = pixelsHigh - scale * height
        return abs(dx) <= 4.0 && abs(dy) <= 4.0
    }
    guard matchesScale(1.0) || matchesScale(2.0) else {
        throw ProbeFailure("Unexpected pixel dimensions for the isolated \(name) window.")
    }
    let brightness = try meanBrightness(bitmap)
    let frames = root.appendingPathComponent("mac-history")
    try FileManager.default.createDirectory(at: frames, withIntermediateDirectories: true)
    try FileManager.default.moveItem(at: output, to: frames.appendingPathComponent("\(name).png"))
    print("GPUI \(name): \(bitmap.pixelsWide) × \(bitmap.pixelsHigh)")
    return brightness
}

func checkGPUI(in root: URL) throws {
    guard let device = MTLCreateSystemDefaultDevice() else {
        print("::notice::No Metal device on this runner. GPUI captures skipped.")
        return
    }
    print("GPUI renderer: \(device.name)")
    let host = URL(fileURLWithPath: FileManager.default.currentDirectoryPath, isDirectory: true)
    for workspace in [false, true] {
        let light = try captureFixture(root: root, host: host, workspace: workspace, theme: "light")
        let dark = try captureFixture(root: root, host: host, workspace: workspace, theme: "dark")
        guard light > dark + 0.1 else {
            throw ProbeFailure("Expected different light and dark GPUI surfaces.")
        }
    }
    _ = try captureFixture(root: root, host: host, workspace: true, theme: "light", clipboardOnly: true)
    for theme in ["light", "dark"] {
        _ = try captureFixture(root: root, host: host, workspace: true, theme: theme, flow: true)
    }
    for section in ["shot-gallery", "shot-pins", "shot-capture", "shot-save", "shot-record"] {
        let appearance = section == "shot-pins" || section == "shot-capture" ? "dark" : "light"
        _ = try captureFixture(root: root, host: host, workspace: true, theme: appearance, section: section)
    }
    for frame in [ListFrame.source, .gallery, .panel] {
        _ = try captureFixture(root: root, host: host, workspace: false, theme: "light", list: frame)
    }
}

if ProcessInfo.processInfo.environment["GITHUB_ACTIONS"] == "true" {
    do {
        guard let temp = ProcessInfo.processInfo.environment["RUNNER_TEMP"], temp.hasPrefix("/") else {
            throw ProbeFailure("Missing absolute RUNNER_TEMP.")
        }
        try checkGPUI(in: URL(fileURLWithPath: temp, isDirectory: true))
    } catch {
        print("::error::\(error)")
        exit(1)
    }
}
