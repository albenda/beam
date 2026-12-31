// The Mac app: a native window, menu bar item, drag and drop and notifications around the
// same engine and the same page that the other systems use.

import AppKit
import UserNotifications
import WebKit

let hebrew = Locale.preferredLanguages.first?.hasPrefix("he") ?? false

func text(_ english: String, _ hebrewText: String) -> String {
    hebrew ? hebrewText : english
}

struct Session: Decodable {
    let port: Int
    let url: URL
    let cookie: String

    static var file: URL {
        if let dir = ProcessInfo.processInfo.environment["BEAM_CONFIG_DIR"] {
            return URL(fileURLWithPath: dir).appendingPathComponent("session.json")
        }
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return support.appendingPathComponent("Beam/session.json")
    }

    static func read() -> Session? {
        guard let data = try? Data(contentsOf: file) else { return nil }
        return try? JSONDecoder().decode(Session.self, from: data)
    }
}

/// Starts the engine that ships inside the app. If one is already running it says so and exits.
final class Engine {
    private var process: Process?
    var onReady: ((Session) -> Void)?
    var onStop: (() -> Void)?

    func start() {
        let engine = Process()
        engine.executableURL = Bundle.main.bundleURL.appendingPathComponent("Contents/MacOS/beam-engine")
        engine.arguments = ["--headless"]
        engine.standardError = FileHandle.nullDevice
        let output = Pipe()
        engine.standardOutput = output

        var line = ""
        var announced = false
        output.fileHandleForReading.readabilityHandler = { [weak self] handle in
            let data = handle.availableData
            if data.isEmpty {
                handle.readabilityHandler = nil
                return
            }
            line += String(decoding: data, as: UTF8.self)
            guard !announced, line.contains("\n") else { return }
            announced = true
            DispatchQueue.main.async {
                if let session = Session.read() { self?.onReady?(session) }
            }
        }
        engine.terminationHandler = { [weak self] done in
            DispatchQueue.main.async {
                guard let self, self.process === done else { return }
                self.process = nil
                // Status 0 right away means that another copy is running and will serve us.
                if done.terminationStatus != 0 { self.onStop?() }
            }
        }
        do {
            try engine.run()
            process = engine
        } catch {
            onStop?()
        }
    }

    /// Asks the engine to quit, also one that an earlier copy of the app has started.
    func quit() {
        guard let session = Session.read(),
              let url = URL(string: "http://127.0.0.1:\(session.port)/api/action") else { return }
        var request = URLRequest(url: url, timeoutInterval: 1)
        request.httpMethod = "POST"
        request.httpBody = Data(#"{"action":"quit"}"#.utf8)
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.setValue(session.cookie, forHTTPHeaderField: "Cookie")
        let config = URLSessionConfiguration.ephemeral
        config.httpShouldSetCookies = false
        let done = DispatchSemaphore(value: 0)
        URLSession(configuration: config).dataTask(with: request) { _, _, _ in done.signal() }.resume()
        _ = done.wait(timeout: .now() + 1.2)
    }
}

/// A web view that hands over the real place of dropped and pasted files, so that even a huge
/// file is read straight from the disk.
final class BeamWebView: WKWebView {
    var onFiles: (([URL], NSPoint?) -> Void)?
    var onText: ((String) -> Void)?

    private func files(on board: NSPasteboard) -> [URL] {
        let options: [NSPasteboard.ReadingOptionKey: Any] = [.urlReadingFileURLsOnly: true]
        return board.readObjects(forClasses: [NSURL.self], options: options) as? [URL] ?? []
    }

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        _ = super.draggingEntered(sender)
        return files(on: sender.draggingPasteboard).isEmpty ? [] : .copy
    }

    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation {
        _ = super.draggingUpdated(sender)
        return files(on: sender.draggingPasteboard).isEmpty ? [] : .copy
    }

    override func prepareForDragOperation(_ sender: NSDraggingInfo) -> Bool { true }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        let dropped = files(on: sender.draggingPasteboard)
        guard !dropped.isEmpty else { return false }
        var point = convert(sender.draggingLocation, from: nil)
        if !isFlipped { point.y = bounds.height - point.y }
        onFiles?(dropped, point)
        return true
    }

    override func concludeDragOperation(_ sender: NSDraggingInfo?) {}

    func pasteClipboard() {
        let board = NSPasteboard.general
        let copied = files(on: board)
        if !copied.isEmpty {
            onFiles?(copied, nil)
            return
        }
        // A copied picture, such as a screenshot, becomes a file.
        guard let image = NSImage(pasteboard: board),
              let tiff = image.tiffRepresentation,
              let png = NSBitmapImageRep(data: tiff)?.representation(using: .png, properties: [:]) else {
            // Words open in the text sheet, where the person sees them before they go anywhere.
            if let words = board.string(forType: .string) { onText?(words) }
            return
        }
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("beam-\(UUID().uuidString)")
        let file = folder.appendingPathComponent("Screenshot-\(Int(Date().timeIntervalSince1970)).png")
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try png.write(to: file)
            onFiles?([file], nil)
        } catch {
            NSSound.beep()
        }
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate, WKNavigationDelegate,
    WKScriptMessageHandler, UNUserNotificationCenterDelegate {
    private let engine = Engine()
    private var window: NSWindow!
    private var web: BeamWebView!
    private var statusItem: NSStatusItem!
    private var session: Session?
    private var pageReady = false
    private var waitingFiles: [URL] = []
    private var engineFailures = 0
    private var quitting = false

    func applicationDidFinishLaunching(_ notification: Notification) {
        makeMenu()
        makeWindow()
        makeStatusItem()
        UNUserNotificationCenter.current().delegate = self

        engine.onReady = { [weak self] session in
            self?.session = session
            self?.pageReady = false
            self?.web.load(URLRequest(url: session.url))
        }
        engine.onStop = { [weak self] in self?.engineStopped() }
        engine.start()
        showWindow()
    }

    private func engineStopped() {
        guard !quitting else { return }
        engineFailures += 1
        if engineFailures <= 3 {
            DispatchQueue.main.asyncAfter(deadline: .now() + 1) { self.engine.start() }
            return
        }
        let alert = NSAlert()
        alert.messageText = text("Beam could not start", "Beam לא הצליח לעלות")
        alert.informativeText = text("Quit Beam and open it again.", "סוגרים את Beam ופותחים אותו שוב.")
        alert.runModal()
        NSApp.terminate(nil)
    }

    // MARK: Window

    private func makeWindow() {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.userContentController.add(self, name: "beam")
        if #available(macOS 14.0, *) {
            // Offers must still arrive while the window is closed.
            config.preferences.inactiveSchedulingPolicy = .none
        }
        web = BeamWebView(frame: .zero, configuration: config)
        web.navigationDelegate = self
        web.registerForDraggedTypes([.fileURL])
        web.onFiles = { [weak self] files, point in self?.send(files, at: point) }
        web.onText = { [weak self] words in
            guard let self, self.pageReady else { return }
            self.web.callAsyncJavaScript(
                "window.beamReceiveNativeText(words)",
                arguments: ["words": words],
                in: nil,
                in: .page
            )
        }

        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 960, height: 650),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        window.title = "Beam"
        window.minSize = NSSize(width: 680, height: 520)
        window.isReleasedWhenClosed = false
        window.contentView = web
        window.delegate = self
        window.center()
        window.setFrameAutosaveName("Beam")
    }

    @objc private func showWindow() {
        NSApp.activate(ignoringOtherApps: true)
        window.makeKeyAndOrderFront(nil)
    }

    /// Closing the window leaves Beam in the menu bar, ready to receive.
    func windowShouldClose(_ sender: NSWindow) -> Bool {
        sender.orderOut(nil)
        return false
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        showWindow()
        return true
    }

    func applicationWillTerminate(_ notification: Notification) {
        quitting = true
        engine.quit()
    }

    // MARK: Files

    /// Files dropped on the Dock icon or opened with "Open With".
    func application(_ application: NSApplication, open urls: [URL]) {
        let files = urls.filter(\.isFileURL)
        guard !files.isEmpty else { return }
        if window != nil { showWindow() }
        send(files, at: nil)
    }

    private func send(_ files: [URL], at point: NSPoint?, mode: String = "send") {
        guard pageReady else {
            waitingFiles += files
            return
        }
        var call: [String: Any] = ["paths": files.map(\.path), "mode": mode]
        if let point { call["point"] = ["x": point.x, "y": point.y] }
        web.callAsyncJavaScript(
            "window.beamReceiveNativeFiles(call.paths, call.mode, call.point)",
            arguments: ["call": call],
            in: nil,
            in: .page
        )
    }

    @objc private func chooseFiles() {
        showWindow()
        pickFiles(mode: "send", inHebrew: hebrew)
    }

    private func pickFiles(mode: String, inHebrew: Bool) {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = true
        panel.message = inHebrew ? "בחירת קבצים או תיקיות לשליחה" : "Choose files or folders to send"
        panel.prompt = inHebrew ? "בחירה" : "Choose"
        panel.beginSheetModal(for: window) { [weak self] answer in
            if answer == .OK { self?.send(panel.urls, at: nil, mode: mode) }
        }
    }

    private func pickFolder(inHebrew: Bool, from now: String) {
        let panel = NSOpenPanel()
        panel.directoryURL = URL(fileURLWithPath: now)
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.canCreateDirectories = true
        panel.message = inHebrew ? "התיקייה לקבצים שמגיעים" : "Folder for received files"
        panel.prompt = inHebrew ? "בחירה" : "Choose"
        panel.beginSheetModal(for: window) { [weak self] answer in
            guard answer == .OK, let folder = panel.url else { return }
            self?.web.callAsyncJavaScript(
                "window.beamReceiveNativeFolder(path)",
                arguments: ["path": folder.path],
                in: nil,
                in: .page
            )
        }
    }

    // MARK: Page

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        pageReady = true
        engineFailures = 0
        // The list of nearby devices needs a moment before a file can be offered to one of them.
        guard !waitingFiles.isEmpty else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) {
            let files = self.waitingFiles
            self.waitingFiles = []
            self.send(files, at: nil)
        }
    }

    func webView(
        _ webView: WKWebView,
        decidePolicyFor action: WKNavigationAction,
        decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
        let url = action.request.url
        decisionHandler(url?.host == "127.0.0.1" && url?.port == session?.port ? .allow : .cancel)
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        pageReady = false
        if let session { web.load(URLRequest(url: session.url)) }
    }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let body = message.body as? String,
              let request = try? JSONSerialization.jsonObject(with: Data(body.utf8)) as? [String: String] else { return }
        switch request["cmd"] {
        case "pick_files":
            pickFiles(mode: request["mode"] ?? "send", inHebrew: request["lang"] == "he")
        case "pick_folder":
            pickFolder(inHebrew: request["lang"] == "he", from: request["from"] ?? NSHomeDirectory())
        case "paste_clipboard":
            web.pasteClipboard()
        case "notify":
            notify(title: request["title"] ?? "Beam", body: request["body"] ?? "")
        case "quit":
            NSApp.terminate(nil)
        default:
            break
        }
    }

    // MARK: Notifications

    private func notify(title: String, body: String) {
        if NSApp.isActive && window.isVisible { return }
        let center = UNUserNotificationCenter.current()
        center.requestAuthorization(options: [.alert, .sound]) { allowed, _ in
            guard allowed else {
                DispatchQueue.main.async { NSApp.requestUserAttention(.criticalRequest) }
                return
            }
            let content = UNMutableNotificationContent()
            content.title = title
            content.body = body
            content.sound = .default
            center.add(UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil))
        }
    }

    func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse,
        withCompletionHandler done: @escaping () -> Void
    ) {
        showWindow()
        done()
    }

    // MARK: Menus

    private func makeStatusItem() {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        statusItem.button?.image = NSImage(
            systemSymbolName: "dot.radiowaves.left.and.right",
            accessibilityDescription: "Beam"
        )
        let menu = NSMenu()
        menu.addItem(item(text("Open Beam", "פתיחת Beam"), #selector(showWindow), ""))
        menu.addItem(item(text("Send Files…", "שליחת קבצים…"), #selector(chooseFiles), ""))
        menu.addItem(.separator())
        menu.addItem(withTitle: text("Quit Beam", "סגירת Beam"), action: #selector(NSApplication.terminate(_:)), keyEquivalent: "")
        statusItem.menu = menu
    }

    private func item(_ title: String, _ action: Selector, _ key: String) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: key)
        item.target = self
        return item
    }

    private func makeMenu() {
        let bar = NSMenu()
        func add(_ title: String, _ build: (NSMenu) -> Void) {
            let menu = NSMenu(title: title)
            build(menu)
            let holder = NSMenuItem()
            holder.submenu = menu
            bar.addItem(holder)
        }
        add("Beam") { menu in
            menu.addItem(withTitle: text("About Beam", "על Beam"), action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
            menu.addItem(.separator())
            menu.addItem(withTitle: text("Hide Beam", "הסתרת Beam"), action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
            menu.addItem(withTitle: text("Quit Beam", "סגירת Beam"), action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        }
        add(text("File", "קובץ")) { menu in
            menu.addItem(item(text("Send Files…", "שליחת קבצים…"), #selector(chooseFiles), "o"))
            menu.addItem(withTitle: text("Close Window", "סגירת החלון"), action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        }
        add(text("Edit", "עריכה")) { menu in
            menu.addItem(withTitle: text("Cut", "גזירה"), action: #selector(NSText.cut(_:)), keyEquivalent: "x")
            menu.addItem(withTitle: text("Copy", "העתקה"), action: #selector(NSText.copy(_:)), keyEquivalent: "c")
            menu.addItem(withTitle: text("Paste", "הדבקה"), action: #selector(NSText.paste(_:)), keyEquivalent: "v")
            menu.addItem(withTitle: text("Select All", "בחירת הכול"), action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        }
        add(text("Window", "חלון")) { menu in
            menu.addItem(withTitle: text("Minimize", "מזעור"), action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
            NSApp.windowsMenu = menu
        }
        NSApp.mainMenu = bar
    }
}

let app = NSApplication.shared
let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
