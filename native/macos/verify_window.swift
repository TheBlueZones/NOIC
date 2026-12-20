// Launch the unmodified executable from the final archive. Read window metadata only, never other apps' pixels.
import AppKit
import CoreGraphics
import WebKit

enum Failure: String, Error {
    case launch = "The installed app did not start"
    case window = "The app did not show a normal window"
    case service = "No matching local service appeared in the temporary profile"
    case memory = "Could not measure the launched app or local service"
    case page = "The WebKit landing page and composer did not become usable"
}

@MainActor
func waitUntil(_ seconds: TimeInterval, _ ready: () -> Bool) -> Bool {
    let end = ProcessInfo.processInfo.systemUptime + seconds
    while ProcessInfo.processInfo.systemUptime < end {
        if ready() { return true }
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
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

struct LocalService {
    let url: URL
    let pid: pid_t
}

func service(_ path: URL, version: String) -> LocalService? {
    guard let data = try? Data(contentsOf: path),
          let state = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
          state["version"] as? String == version,
          let pid = state["pid"] as? NSNumber, pid.int32Value > 1,
          let value = state["url"] as? String, let token = state["token"] as? String, !token.isEmpty,
          let url = URL(string: value), let port = url.port, (1...65535).contains(port),
          value == "http://127.0.0.1:\(port)/?token=\(token)"
    else { return nil }
    return LocalService(url: url, pid: pid.int32Value)
}

func request(_ path: String, _ url: URL) -> URLRequest? {
    guard let parts = URLComponents(url: url, resolvingAgainstBaseURL: false),
          let token = parts.queryItems?.first(where: { $0.name == "token" })?.value,
          let endpoint = URL(string: path, relativeTo: url)?.absoluteURL else { return nil }
    var req = URLRequest(url: endpoint, timeoutInterval: 8)
    req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
    return req
}

func probe(_ service: LocalService, _ session: URLSession, _ version: String) -> DispatchSemaphore? {
    guard let req = request("/api/state?no_project=1", service.url) else { return nil }
    let ready = DispatchSemaphore(value: 0)
    session.dataTask(with: req) { data, response, error in
        guard error == nil, (response as? HTTPURLResponse)?.statusCode == 200, let data = data,
              let state = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              state["version"] as? String == version else { return }
        ready.signal()
    }.resume()
    return ready
}

// Read only the two PIDs belonging to this private launch. ps reports Darwin resident sizes in KiB.
func residentKiB(_ pid: pid_t) throws -> Int {
    let tool = Process()
    let pipe = Pipe()
    tool.executableURL = URL(fileURLWithPath: "/bin/ps")
    tool.arguments = ["-p", String(pid), "-o", "rss="]
    tool.standardOutput = pipe
    tool.standardError = FileHandle.nullDevice
    try tool.run()
    let data = pipe.fileHandleForReading.readDataToEndOfFile()
    tool.waitUntilExit()
    guard tool.terminationStatus == 0, let line = String(data: data, encoding: .utf8),
          let rss = Int(line.trimmingCharacters(in: .whitespacesAndNewlines)), rss > 0 else { throw Failure.memory }
    return rss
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
    guard var req = request("/api/shutdown", url) else { return }
    let session = URLSession(configuration: .ephemeral)
    defer { session.invalidateAndCancel() }
    req.httpMethod = "POST"
    req.httpBody = Data("{}".utf8)
    req.setValue("application/json", forHTTPHeaderField: "Content-Type")
    let done = DispatchSemaphore(value: 0)
    session.dataTask(with: req) { _, _, _ in done.signal() }.resume()
    _ = done.wait(timeout: .now() + 4)
}

@MainActor
func checkInstalledApp(_ app: URL, version: String, script: String) throws -> [String: Int] {
    let fm = FileManager.default
    let root = fm.temporaryDirectory.appendingPathComponent("NOIC-" + UUID().uuidString, isDirectory: true)
    let profile = root.appendingPathComponent("profile", isDirectory: true)
    try fm.createDirectory(at: profile, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
    defer { try? fm.removeItem(at: root) }
    let executable = app.appendingPathComponent("Contents/MacOS/noic-desktop")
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
    let start = ProcessInfo.processInfo.systemUptime
    func elapsedMs() -> Int {
        return max(1, Int(((ProcessInfo.processInfo.systemUptime - start) * 1000).rounded()))
    }
    try child.run()
    let state = profile.appendingPathComponent("web.json")
    defer {
        if child.isRunning { child.terminate() }
        if !waitUntil(3, { !child.isRunning }) { kill(child.processIdentifier, SIGKILL) }
        if let local = service(state, version: version) { shutdownService(local.url) }
    }
    // Start both clocks at process launch. The service can answer before the first visible window.
    let session = URLSession(configuration: .ephemeral)
    defer { session.invalidateAndCancel() }
    var ready: DispatchSemaphore?
    var windowMs: Int?
    var serviceMs: Int?
    _ = waitUntil(30) {
        if !child.isRunning { return true }
        if ready == nil, let local = service(state, version: version) {
            ready = probe(local, session, version)
        }
        if serviceMs == nil, let signal = ready, signal.wait(timeout: .now()) == .success {
            serviceMs = elapsedMs()
        }
        if windowMs == nil, visibleWindow(child.processIdentifier) { windowMs = elapsedMs() }
        return serviceMs != nil && windowMs != nil
    }
    guard child.isRunning else { throw Failure.launch }
    guard let visible = windowMs else { throw Failure.window }
    guard let responding = serviceMs, let local = service(state, version: version) else { throw Failure.service }
    // Measure the app before the separate test web view allocates any pages.
    _ = waitUntil(2) { !child.isRunning }
    guard child.isRunning else { throw Failure.launch }
    let appRss = try residentKiB(child.processIdentifier)
    let serviceRss = try residentKiB(local.pid)
    try checkPage(local.url, script: script)
    guard child.isRunning && visibleWindow(child.processIdentifier) else { throw Failure.window }
    return ["windowMs": visible, "serviceMs": responding, "appRssKiB": appRss, "serviceRssKiB": serviceRss]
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
            let url = URL(fileURLWithPath: args[1], isDirectory: true)
            guard let version = Bundle(url: url)?.infoDictionary?["CFBundleShortVersionString"] as? String
            else { throw Failure.launch }
            var samples: [[String: Int]] = []
            for _ in 0..<3 {
                samples.append(try checkInstalledApp(url, version: version, script: script))
            }
            let proof: [String: Any] = ["version": version, "profile": "empty", "appKit": true,
                                        "webKit": true, "samples": samples]
            try JSONSerialization.data(withJSONObject: proof).write(to: URL(fileURLWithPath: args[3]), options: .atomic)
            print("Installed app window and WebKit composer passed in an empty profile.")
        } catch {
            let safe = (error as? Failure)?.rawValue ?? "Failed to run the installed app check"
            print("::error title=NOIC macOS window::\(safe)")
            exit(1)
        }
    }
}
