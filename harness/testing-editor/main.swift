import AppKit
import Foundation

/// Scriptable AppKit window that behaves like a real editor for Sherpa E2E.
/// Driven over a Unix socket so tests can focus, edit, type, and switch apps.

final class EditorDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate {
    let role: String
    let socketPath: String
    var window: NSWindow!
    var textView: NSTextView!
    var otherBundle: String

    init(role: String, socketPath: String, otherBundle: String) {
        self.role = role
        self.socketPath = socketPath
        self.otherBundle = otherBundle
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let rect = NSRect(x: 120, y: 120, width: 720, height: 480)
        window = NSWindow(
            contentRect: rect,
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        window.title = role == "other" ? "Notes" : "untitled — testing editor"
        window.delegate = self
        window.isReleasedWhenClosed = false

        let scroll = NSScrollView(frame: window.contentView!.bounds)
        scroll.hasVerticalScroller = true
        scroll.autoresizingMask = [.width, .height]
        textView = NSTextView(frame: scroll.bounds)
        textView.isEditable = true
        textView.isRichText = false
        textView.font = NSFont.monospacedSystemFont(ofSize: 13, weight: .regular)
        textView.string = role == "other" ? "off-allowlist notes\n" : "fn main() {\n}\n"
        textView.autoresizingMask = [.width]
        scroll.documentView = textView
        window.contentView = scroll
        window.orderFrontRegardless()
        window.makeKeyAndOrderFront(nil)
        NSRunningApplication.current.activate(options: [.activateAllWindows])
        NSApp.activate()

        startSocket()
        fputs("testing-editor: ready role=\(role) pid=\(ProcessInfo.processInfo.processIdentifier)\n", stderr)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        true
    }

    func startSocket() {
        let path = socketPath
        DispatchQueue.global(qos: .userInitiated).async {
            serve(path: path, owner: self)
        }
    }

    func handle(_ raw: String) -> [String: Any] {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            return ["ok": false, "error": "empty"]
        }
        let obj: [String: Any]
        if let data = trimmed.data(using: .utf8),
           let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
            obj = json
        } else {
            obj = ["cmd": trimmed]
        }
        let cmd = ((obj["cmd"] as? String) ?? "").lowercased()
        switch cmd {
        case "ping", "status":
            return status()
        case "focus":
            return onMain { self.focus(); return self.status() }
        case "set_title":
            let title = (obj["title"] as? String) ?? "untitled — testing editor"
            return onMain {
                self.window.title = title
                return self.status()
            }
        case "set_text":
            let text = (obj["text"] as? String) ?? ""
            return onMain {
                self.textView.string = text
                return self.status()
            }
        case "append":
            let text = (obj["text"] as? String) ?? ""
            return onMain {
                self.textView.string += text
                return self.status()
            }
        case "error_title":
            return onMain {
                self.window.title = "error: build failed — testing editor"
                self.textView.string += "\n// compile error: undefined symbol\n"
                return self.status()
            }
        case "type":
            let text = (obj["text"] as? String) ?? "hello"
            let delayMs = (obj["delay_ms"] as? Int) ?? 40
            return typeCadence(text: text, delayMs: delayMs)
        case "pause":
            let ms = (obj["ms"] as? Int) ?? 1500
            Thread.sleep(forTimeInterval: Double(ms) / 1000.0)
            return status()
        case "afk":
            let ms = (obj["ms"] as? Int) ?? 2000
            Thread.sleep(forTimeInterval: Double(ms) / 1000.0)
            return status()
        case "activate_other":
            return activateOther()
        case "quit":
            DispatchQueue.main.async { NSApp.terminate(nil) }
            return ["ok": true, "quit": true]
        default:
            return ["ok": false, "error": "unknown command \(cmd)"]
        }
    }

    func status() -> [String: Any] {
        var title = ""
        var text = ""
        var front = false
        onMainSync {
            title = self.window.title
            text = self.textView.string
            front = NSWorkspace.shared.frontmostApplication?.processIdentifier
                == ProcessInfo.processInfo.processIdentifier
        }
        return [
            "ok": true,
            "role": role,
            "pid": Int(ProcessInfo.processInfo.processIdentifier),
            "title": title,
            "text_len": text.count,
            "frontmost": front,
            "bundle_id": Bundle.main.bundleIdentifier ?? "",
        ]
    }

    func focus() {
        window.orderFrontRegardless()
        window.makeKeyAndOrderFront(nil)
        NSRunningApplication.current.activate(options: [.activateAllWindows])
        NSApp.activate()
    }

    func typeCadence(text: String, delayMs: Int) -> [String: Any] {
        onMain { self.focus() }
        for ch in text {
            onMain {
                self.textView.insertText(String(ch), replacementRange: self.textView.selectedRange())
            }
            postKeyIfPossible(ch)
            Thread.sleep(forTimeInterval: Double(max(delayMs, 1)) / 1000.0)
        }
        return status()
    }

    func activateOther() -> [String: Any] {
        let bundle = otherBundle
        let apps = NSRunningApplication.runningApplications(withBundleIdentifier: bundle)
        if let app = apps.first {
            app.activate(options: [.activateAllWindows])
            return ["ok": true, "activated": bundle, "pid": Int(app.processIdentifier)]
        }
        return ["ok": false, "error": "other app \(bundle) is not running"]
    }
}

func onMain(_ body: @escaping () -> [String: Any]) -> [String: Any] {
    if Thread.isMainThread {
        return body()
    }
    var result: [String: Any] = ["ok": false]
    let sem = DispatchSemaphore(value: 0)
    DispatchQueue.main.async {
        result = body()
        sem.signal()
    }
    sem.wait()
    return result
}

func onMain(_ body: @escaping () -> Void) {
    if Thread.isMainThread {
        body()
        return
    }
    let sem = DispatchSemaphore(value: 0)
    DispatchQueue.main.async {
        body()
        sem.signal()
    }
    sem.wait()
}

func onMainSync(_ body: @escaping () -> Void) {
    onMain(body)
}

func postKeyIfPossible(_ ch: Character) {
    // Best-effort real HID path. Needs Accessibility; ignored when denied.
    guard let scalar = ch.unicodeScalars.first else { return }
    let src = CGEventSource(stateID: .hidSystemState)
    let down = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: true)
    let up = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: false)
    var chars = [UniChar(scalar.value & 0xFFFF)]
    down?.keyboardSetUnicodeString(stringLength: 1, unicodeString: &chars)
    up?.keyboardSetUnicodeString(stringLength: 1, unicodeString: &chars)
    down?.post(tap: .cghidEventTap)
    up?.post(tap: .cghidEventTap)
    down?.post(tap: .cgSessionEventTap)
    up?.post(tap: .cgSessionEventTap)
}

func serve(path: String, owner: EditorDelegate) {
    unlink(path)
    let fd = socket(AF_UNIX, SOCK_STREAM, 0)
    if fd < 0 {
        fputs("testing-editor: socket() failed\n", stderr)
        return
    }
    var addr = sockaddr_un()
    addr.sun_family = sa_family_t(AF_UNIX)
    let copied = path.withCString { src -> Bool in
        let maxLen = MemoryLayout.size(ofValue: addr.sun_path)
        return withUnsafeMutableBytes(of: &addr.sun_path) { dest in
            guard dest.count > 1 else { return false }
            let n = min(strlen(src) + 1, dest.count)
            dest.copyMemory(from: UnsafeRawBufferPointer(start: src, count: n))
            dest[dest.count - 1] = 0
            return n <= maxLen
        }
    }
    if !copied {
        fputs("testing-editor: socket path too long\n", stderr)
        close(fd)
        return
    }
    let size = socklen_t(MemoryLayout<sockaddr_un>.size)
    let bindOk = withUnsafePointer(to: &addr) { ptr in
        ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sap in
            bind(fd, sap, size)
        }
    }
    if bindOk != 0 {
        fputs("testing-editor: bind failed \(path)\n", stderr)
        close(fd)
        return
    }
    chmod(path, 0o600)
    listen(fd, 8)
    fputs("testing-editor: listening \(path)\n", stderr)
    while true {
        let client = accept(fd, nil, nil)
        if client < 0 { continue }
        var data = Data()
        var buf = [UInt8](repeating: 0, count: 1024)
        while true {
            let n = read(client, &buf, buf.count)
            if n <= 0 { break }
            data.append(contentsOf: buf[0..<n])
            if data.contains(0x0A) { break }
        }
        let line = String(data: data, encoding: .utf8) ?? ""
        let reply = owner.handle(line)
        if let out = try? JSONSerialization.data(withJSONObject: reply, options: []),
           var text = String(data: out, encoding: .utf8) {
            text.append("\n")
            text.withCString { ptr in
                _ = write(client, ptr, strlen(ptr))
            }
        }
        close(client)
        if ((try? JSONSerialization.jsonObject(with: JSONSerialization.data(withJSONObject: reply))) as? [String: Any])?["quit"] as? Bool == true {
            break
        }
    }
    close(fd)
    unlink(path)
}

func argValue(_ name: String) -> String? {
    let args = CommandLine.arguments
    if let idx = args.firstIndex(of: name), idx + 1 < args.count {
        return args[idx + 1]
    }
    return nil
}

let role = argValue("--role") ?? "editor"
let socketPath = argValue("--socket")
    ?? ProcessInfo.processInfo.environment["SHERPA_TESTING_EDITOR_SOCK"]
    ?? "/tmp/sherpa-testing-editor.sock"
let otherBundle = argValue("--other-bundle") ?? "com.zgotsch.sherpa.testing-other"

let app = NSApplication.shared
let delegate = EditorDelegate(role: role, socketPath: socketPath, otherBundle: otherBundle)
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
