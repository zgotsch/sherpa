import ApplicationServices
import CoreGraphics
import Foundation

/// Post real HID key-down/up events so Sherpa's session tap can record key× rows.
/// NSTextView.insertText does not create those events.

func trusted() -> Bool {
    AXIsProcessTrusted()
}

let text = CommandLine.arguments.dropFirst().joined(separator: " ")
guard !text.isEmpty else {
    fputs("hid-type: missing text\n", stderr)
    exit(2)
}

if !trusted() {
    fputs("hid-type: Accessibility not granted to this helper\n", stderr)
    exit(3)
}

let src = CGEventSource(stateID: .hidSystemState)
for scalar in text.unicodeScalars {
    var chars = [UniChar(scalar.value & 0xFFFF)]
    guard
        let down = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: true),
        let up = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: false)
    else {
        fputs("hid-type: CGEvent create failed\n", stderr)
        exit(4)
    }
    down.keyboardSetUnicodeString(stringLength: 1, unicodeString: &chars)
    up.keyboardSetUnicodeString(stringLength: 1, unicodeString: &chars)
    down.post(tap: .cghidEventTap)
    up.post(tap: .cghidEventTap)
    down.post(tap: .cgSessionEventTap)
    up.post(tap: .cgSessionEventTap)
    usleep(25_000)
}

fputs("hid-type: posted \(text.unicodeScalars.count) keys\n", stderr)
