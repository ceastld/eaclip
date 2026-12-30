// QA only. Run the bundled fixture, with its real GPUI history view. Never
// take a desktop image or fall back to the active/frontmost window.
import AppKit
import CoreGraphics
import Metal

func checkHistory(in root: URL) throws {
    guard let device = MTLCreateSystemDefaultDevice() else {
        print("::notice::No Metal device on this runner. No GPUI history frame was rendered.")
        return
    }
    print("GPUI history renderer: \(device.name)")
    let binary = root.appendingPathComponent("EaClip Dev.app/Contents/MacOS/cliphost-gpui")
    for (theme, query) in [("light", ""), ("dark", "快速复制")] {
        let report = root.appendingPathComponent("history-\(theme).json")
        let output = root.appendingPathComponent("history-\(theme).png")
        let app = Process()
        app.executableURL = binary
        app.arguments = ["--fixture", "--snapshot", "--theme", theme, "--language", "zh-CN",
                         "--query", query, "--width", "440", "--height", "680",
                         "--report", report.path, "--exit-after-ms", "9000"]
        try app.run()
        defer {
            if app.isRunning { app.terminate() }
            app.waitUntilExit()
        }
        var window: UInt32?
        for _ in 0..<42 {
            Thread.sleep(forTimeInterval: 0.15)
            guard app.isRunning else { break }
            guard let data = try? Data(contentsOf: report),
                  let info = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  info["mode"] as? String == "fixture", info["nativeHostStarted"] as? Bool == false,
                  info["snapshot"] as? Bool == true, info["query"] as? String == query,
                  (info["rowsBuilt"] as? Int ?? 0) > 0,
                  (info["rowBounds"] as? [Any])?.isEmpty == false,
                  (info["elapsedMs"] as? Double ?? 0) >= 1200 else { continue }
            let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements],
                                                  kCGNullWindowID) as? [[String: Any]] ?? []
            let owned = list.filter { row in
                guard row[kCGWindowOwnerPID as String] as? Int32 == app.processIdentifier,
                      row[kCGWindowLayer as String] as? Int == 0,
                      let rect = row[kCGWindowBounds as String] as? [String: Any],
                      let width = rect["Width"] as? Double, let height = rect["Height"] as? Double
                else { return false }
                return abs(width - 440) <= 2 && abs(height - 680) <= 2
            }
            if owned.count == 1, let number = owned[0][kCGWindowNumber as String] as? UInt32, number > 0 {
                window = number
                break
            }
        }
        guard let window, app.isRunning else {
            print("::warning::No unique rendered GPUI fixture window. Skipped \(theme) frame.")
            continue
        }
        let capture = Process()
        capture.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
        capture.arguments = ["-x", "-o", "-l\(window)", output.path]
        try capture.run()
        capture.waitUntilExit()
        guard capture.terminationStatus == 0, app.isRunning,
              let png = try? Data(contentsOf: output), let bitmap = NSBitmapImageRep(data: png),
              bitmap.pixelsWide >= 430, bitmap.pixelsHigh >= 670 else {
            print("::warning::The runner could not capture the isolated \(theme) fixture.")
            continue
        }
        let frames = root.appendingPathComponent("mac-history")
        try FileManager.default.createDirectory(at: frames, withIntermediateDirectories: true)
        try FileManager.default.moveItem(at: output, to: frames.appendingPathComponent(output.lastPathComponent))
        print("GPUI history fixture \(theme): \(bitmap.pixelsWide) × \(bitmap.pixelsHigh)")
    }
}

if ProcessInfo.processInfo.environment["GITHUB_ACTIONS"] == "true",
   let temp = ProcessInfo.processInfo.environment["RUNNER_TEMP"] {
    try checkHistory(in: URL(fileURLWithPath: temp, isDirectory: true))
}
