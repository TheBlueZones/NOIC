// Launch the unmodified executable from the final archive. Read window metadata only, never other apps' pixels.
import AppKit
import CoreGraphics
import WebKit

enum Failure: String, Error {
    case launch = "The installed app did not start"
    case window = "The app did not show a normal window"
    case service = "No matching local service appeared in the temporary profile"
    case page = "The WebKit landing page and composer did not become usable"
}

@MainActor
func waitUntil(_ seconds: TimeInterval, _ ready: () -> Bool) -> Bool {
    let end = Date(timeIntervalSinceNow: seconds)
    while Date() < end {
        if ready() { return true }
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.1))
    }
    return ready()
}

@MainActor
func visibleWindow(_ pid: pid_t) -> Bool {
    guard let app = NSRunningApplication(processIdentifier: pid), app.isFinishedLaunching,
          let info = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as? [[String: Any]]
    else { return false }
    return info.contains { item in
        guard let owner = item[kCGWindowOwnerPID as String] as? NSNumber, owner.int32Value == pid,
              let layer = item[kCGWindowLayer as String] as? NSNumber, layer.intValue == 0,
              let box = item[kCGWindowBounds as String] as? [String: NSNumber],
              let width = box["Width"], let height = box["Height"] else { return false }
        return width.intValue >= 720 && height.intValue >= 480
    }
}

func service(_ path: URL, version: String) -> URL? {
    guard let data = try? Data(contentsOf: path),
          let state = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
          state["version"] as? String == version,
          let value = state["url"] as? String, let token = state["token"] as? String, !token.isEmpty,
          let url = URL(string: value), let port = url.port, (1...65535).contains(port),
          value == "http://127.0.0.1:\(port)/?token=\(token)"
    else { return nil }
    return url
}

@MainActor
func checkPage(_ url: URL, script: String) throws {
    let configuration = WKWebViewConfiguration()
    configuration.websiteDataStore = .nonPersistent()
    let size = NSRect(x: 0, y: 0, width: 1040, height: 720)
    let page = WKWebView(frame: size, configuration: configuration)
    let window = NSWindow(contentRect: size, styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    window.contentView = page
    window.center()
    window.makeKeyAndOrderFront(nil)
    defer {
        page.stopLoading()
        window.close()
    }
    page.load(URLRequest(url: url))
    var passed = false
    var pending = false
    let ready = waitUntil(30) {
        if !passed && !pending && !page.isLoading && page.url?.host == "127.0.0.1" && page.url?.port == url.port {
            pending = true
            page.evaluateJavaScript(script) { result, error in
                passed = error == nil && (result as? Bool == true)
                pending = false
            }
        }
        return passed
    }
    guard ready else { throw Failure.page }
}

func shutdownService(_ url: URL) {
    guard let parts = URLComponents(url: url, resolvingAgainstBaseURL: false),
          let token = parts.queryItems?.first(where: { $0.name == "token" })?.value,
          let endpoint = URL(string: "/api/shutdown", relativeTo: url)?.absoluteURL else { return }
    let session = URLSession(configuration: .ephemeral)
    defer { session.invalidateAndCancel() }
    var request = URLRequest(url: endpoint, timeoutInterval: 3)
    request.httpMethod = "POST"
    request.httpBody = Data("{}".utf8)
    request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
    let done = DispatchSemaphore(value: 0)
    session.dataTask(with: request) { _, _, _ in done.signal() }.resume()
    _ = done.wait(timeout: .now() + 4)
}

@MainActor
func checkInstalledApp(_ app: URL, script: String) throws -> String {
    let fm = FileManager.default
    let root = fm.temporaryDirectory.appendingPathComponent("NOIC-" + UUID().uuidString, isDirectory: true)
    let profile = root.appendingPathComponent("profile", isDirectory: true)
    try fm.createDirectory(at: profile, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
    defer { try? fm.removeItem(at: root) }
    let executable = app.appendingPathComponent("Contents/MacOS/noic-desktop")
    guard let version = Bundle(url: app)?.infoDictionary?["CFBundleShortVersionString"] as? String
    else { throw Failure.launch }
    let child = Process()
    child.executableURL = executable
    child.currentDirectoryURL = root
    child.environment = [
        "PATH": "/usr/bin:/bin", "HOME": root.path, "NOIC_HOME": profile.path, "NO_PROXY": "*",
        "TMPDIR": root.path, "LANG": "en_US.UTF-8", "NOIC_WEB_IDLE_S": "30"
    ]
    child.standardInput = FileHandle.nullDevice
    child.standardOutput = FileHandle.nullDevice
    child.standardError = FileHandle.nullDevice
    try child.run()
    let state = profile.appendingPathComponent("web.json")
    defer {
        if child.isRunning { child.terminate() }
        if !waitUntil(3, { !child.isRunning }) { kill(child.processIdentifier, SIGKILL) }
        if let url = service(state, version: version) { shutdownService(url) }
    }
    guard waitUntil(30, { !child.isRunning || visibleWindow(child.processIdentifier) }) else { throw Failure.window }
    guard child.isRunning else { throw Failure.launch }
    guard waitUntil(30, { service(state, version: version) != nil }),
          let url = service(state, version: version) else { throw Failure.service }
    try checkPage(url, script: script)
    guard child.isRunning && visibleWindow(child.processIdentifier) else { throw Failure.window }
    return version
}

@main
struct InstalledWindowCheck {
    @MainActor
    static func main() {
        do {
            let args = CommandLine.arguments
            guard args.count == 4 else { throw Failure.launch }
            let app = NSApplication.shared
            app.setActivationPolicy(.accessory)
            app.finishLaunching()
            let script = try String(contentsOfFile: args[2], encoding: .utf8)
            let version = try checkInstalledApp(URL(fileURLWithPath: args[1], isDirectory: true), script: script)
            let proof: [String: Any] = ["version": version, "profile": "empty", "appKit": true, "webKit": true]
            try JSONSerialization.data(withJSONObject: proof).write(to: URL(fileURLWithPath: args[3]), options: .atomic)
            print("Installed app window and WebKit composer passed in an empty profile.")
        } catch {
            let safe = (error as? Failure)?.rawValue ?? "Failed to run the installed app check"
            print("::error title=NOIC macOS window::\(safe)")
            exit(1)
        }
    }
}
