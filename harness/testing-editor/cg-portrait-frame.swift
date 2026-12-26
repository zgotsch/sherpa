// Print the live CoreGraphics frame of the Sherpa portrait for a PID.
// Picks the on-screen window whose size is closest to the portrait
// (Settings is larger). Always-on-top raises the AppKit level, so
// kCGWindowLayer is not always 0. Output is one JSON object.
import CoreGraphics
import Foundation

let args = CommandLine.arguments
guard args.count >= 2, let pid = Int32(args[1]) else {
    fputs("usage: cg-portrait-frame <pid>\n", stderr)
    exit(2)
}

let portraitW = 372.0
let portraitH = 640.0

guard
    let raw = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements],
        kCGNullWindowID
    ) as? [[String: Any]]
else {
    fputs("cg-portrait-frame: CGWindowListCopyWindowInfo failed\n", stderr)
    exit(1)
}

struct Candidate {
    let id: Int
    let x: Double
    let y: Double
    let w: Double
    let h: Double
    let layer: Int
    let index: Int
    let score: Double
}

var best: Candidate?
for (index, info) in raw.enumerated() {
    let owner = (info[kCGWindowOwnerPID as String] as? NSNumber)?.int32Value ?? -1
    if owner != pid { continue }
    let layer = (info[kCGWindowLayer as String] as? NSNumber)?.intValue ?? 0
    // Skip desktop/cursor overlays; keep normal (0) and floating always-on-top.
    if layer < 0 || layer > 25 { continue }
    guard let bounds = info[kCGWindowBounds as String] as? [String: Any] else { continue }
    let x = (bounds["X"] as? NSNumber)?.doubleValue ?? 0
    let y = (bounds["Y"] as? NSNumber)?.doubleValue ?? 0
    let w = (bounds["Width"] as? NSNumber)?.doubleValue ?? 0
    let h = (bounds["Height"] as? NSNumber)?.doubleValue ?? 0
    if w < 200 || h < 200 { continue }
    let id = (info[kCGWindowNumber as String] as? NSNumber)?.intValue ?? 0
    let score = abs(w - portraitW) + abs(h - portraitH)
    let candidate = Candidate(id: id, x: x, y: y, w: w, h: h, layer: layer, index: index, score: score)
    if best == nil || candidate.score < best!.score {
        best = candidate
    }
}

guard let win = best else {
    fputs("cg-portrait-frame: no on-screen portrait for pid \(pid)\n", stderr)
    exit(1)
}

let payload: [String: Any] = [
    "ok": true,
    "pid": Int(pid),
    "window_id": win.id,
    "x": win.x,
    "y": win.y,
    "w": win.w,
    "h": win.h,
    "layer": win.layer,
    "order": win.index,
]
let data = try! JSONSerialization.data(withJSONObject: payload, options: [])
FileHandle.standardOutput.write(data)
FileHandle.standardOutput.write(Data("\n".utf8))
