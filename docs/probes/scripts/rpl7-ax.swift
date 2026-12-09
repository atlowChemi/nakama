// RPL-P7: images, and an off-screen restore of a minimized Claude Desktop. A throwaway probe helper.
//
// Steps: docs/probes/RPL-P7-images-and-offscreen.md. Run it through `rpl7probe.py ax …` (and the
// `pb-…` commands), which pass the probe session's title and `local_…` id, the hook checks, the
// state folder and the images folder.
//
// It is built together with RPL-P5's helper: `rpl7probe.py setup` copies rpl5-ax.swift without its
// last lines (the command dispatch) and compiles both files, so the gate, the tree reader, the
// composer checks and `refuse()` are exactly RPL-P5's. This file adds:
//
//   frame                  read-only: Desktop's window frame, minimized, hidden, the screens
//   focus-info             read-only: where Desktop's keyboard focus is, against the probe composer
//                          (roles, DOM classes and ids only, no values or text)
//   restore-send [TEXT] --variant plain|before|after|hidden [--corner sliver|far] [--dry]
//                          Part O. The window must be minimized. Restore it in one of four ways,
//                          gate again on the fresh tree, focus the composer, type TEXT, press Send,
//                          then put the window back exactly (frame, minimized, hidden).
//                            plain   AXMinimized false (RPL-P5's H5v, the baseline)
//                            before  move the minimized window off-screen first, then restore it
//                            after   restore it, then move it off-screen at once
//                            hidden  hide the app, then restore the window inside the hidden app
//                          --dry moves the window and puts it back without typing anything
//                          --restore-order minimize-first (default) | frame-first
//   attachments [--baseline] [--scope-up N]
//                          the elements around the composer; --baseline records them with an empty
//                          composer, and later calls list only what is new (an attachment)
//   send-image NAME [TEXT] --via menu|postpid [--restore VARIANT] [--activate plain|offscreen [--allow-unhide]]
//                          Part I. Save the pasteboard, put rpl7-NAME.png on it, focus the
//                          composer, paste with Desktop's own Edit > Paste menu item (AXPress, no
//                          activation) or with Cmd+V posted to Desktop's process only, restore the
//                          pasteboard, add TEXT, press Send. --restore unminimizes first (Part O)
//                          --activate makes Desktop the active app for the paste and the text: it
//                          pastes, sets the text while Desktop's tree is live and checks it reads
//                          back, then hands activation back to the app that was in front (unless
//                          the user has moved to another app meanwhile: then it is left alone) and
//                          presses Send from the background. Text that does not read back is
//                          refused without pressing Send, so an image never goes out without it:
//                            plain      activate the window where it is (it comes on top)
//                            offscreen  move the shown window to the sliver corner first and put
//                                       the frame back after; with a minimized window it needs
//                                       --restore before or after, which park it there
//                          A hidden Desktop is refused unless --allow-unhide: it is unhidden
//                          without activating (the window kept parked for offscreen), activated,
//                          and hidden again at give-back, if macOS lets it. After the paste every
//                          poll reads a fresh tree and re-resolves the composer; an attachment shows
//                          as new elements around it or as a Send button that became enabled with
//                          no text in it. With --activate, activation is handed back 1.5 s after it
//                          was asked for (at least 1 s after the paste), even mid-poll; an attachment
//                          seen only after give-back is refused as attached-late. Every gate that
//                          wants an empty composer also refuses when Send is enabled with no text.
//                          Once a paste was tried, a refusal reports left-in-box=unknown-paste-attempted
//   attach-panel LABEL [TEXT] [--path NAME]
//                          press the composer's attach button LABEL, report the file panel, and
//                          with --path try to pick rpl7-NAME.png in it (Cmd+Shift+G posted to
//                          Desktop's process, the path set through AX, Return, Open). The panel
//                          is always cancelled unless it opened the file
//   pb-info | pb-save-set PNG | pb-restore [--force|--discard] | pb-check SHA COUNT
//                          the pasteboard: its types (never its contents); save every item and type
//                          and put a PNG on it; put the saved items back; does it still hold the
//                          PNG put there
//   recover                put back a window frame and a pasteboard a run left behind (a crash)
//   selftest               the pure parts, without Accessibility; selftest-rpl5 runs RPL-P5's
//
// Safety, on top of RPL-P5's gate:
// - The window's frame, minimized and hidden state are written to the state folder before anything
//   moves, and put back on every exit path (an atexit handler; Ctrl+C and the like are ignored
//   while the window is moved). If the frame does not read back exactly while minimized, it is
//   restored the visible way: restore, set the frame, minimize. `recover` does the same from the
//   file after a crash.
// - The pasteboard is saved, every item and type, to a private file before the image is put on
//   it, and put back on every exit path, unless something else was copied in the meantime (then
//   the newer copy is left alone). The saved copy is deleted only after a restore that reads back
//   right, or when the user asks (`pb-restore --discard`); otherwise it is kept and its path printed.
//   Nothing prints what the pasteboard holds, only type names.
// - A file panel this helper opened is cancelled on every exit path unless it opened the file.
// - Keys posted to Desktop's process (Cmd+V, Cmd+Shift+G, Return, Escape) go only after a check that
//   the element that will get them is the probe composer or the file panel. Edit > Paste, which
//   pastes into the focused element too, gets the same check.
// - With --activate, Desktop is the active app from the activation until the paste attached and
//   the text read back, at most 1.5 s (1 s after the paste if that is later): the user's own keystrokes would reach Desktop
//   then, so the time is kept short and printed (active-ms). Ctrl+C or SIGTERM in that time stops the run, hands activation back and
//   puts the pasteboard back; so does every other exit path.
// - Sends are confirmed by the probe session's own hook (UserPromptSubmit with the text, image
//   tags ignored for image cases only), and an image by the probe session's own transcript, which
//   must hold the case's own test image.

import AppKit
import ApplicationServices
import CryptoKit
import Foundation

// MARK: - Options

struct P7 {
    var o = Options()
    var methodSet = false
    var variant = "plain"
    var corner = "sliver"
    var order = "minimize-first"
    var dry = false
    var via = "menu"
    var restore: String?
    var stateDir: String?
    var imagesDir: String?
    var scopeUp: Int?
    var path: String?
    var baseline = false
    var pbForce = false
    var pbDiscard = false
    var activate: String?
    var allowUnhide = false
}

let partOVariants: Set<String> = ["plain", "before", "after", "hidden"]
let activateModes: Set<String> = ["plain", "offscreen"]

func parseP7(_ argv: [String]) -> P7 {
    var p = P7()
    var args = argv
    guard !args.isEmpty else { fail("usage: rpl7-ax COMMAND [ARGS] (see the header of rpl7-ax.swift)") }
    p.o.command = args.removeFirst()
    var i = 0
    func value() -> String {
        guard i + 1 < args.count else { fail("\(args[i]) needs a value") }
        i += 1
        return args[i]
    }
    while i < args.count {
        switch args[i] {
        case "--title": p.o.title = value()
        case "--other-title": p.o.otherTitle = value()
        case "--probe-id": p.o.probeID = value()
        case "--other-id": p.o.otherID = value()
        case "--out-dir": p.o.outDir = value()
        case "--method": p.o.method = value(); p.methodSet = true
        case "--max-depth": p.o.maxDepth = Int(value()) ?? 120
        case "--idle-script": p.o.idleScript = value()
        case "--probe-session": p.o.probeSession = value()
        case "--yes": p.o.yes = true
        case "--focus": p.o.focus = true
        case "--no-focus": p.o.focus = false
        case "--variant": p.variant = value()
        case "--corner": p.corner = value()
        case "--restore-order": p.order = value()
        case "--dry": p.dry = true
        case "--via": p.via = value()
        case "--restore": p.restore = value()
        case "--state-dir": p.stateDir = value()
        case "--images-dir": p.imagesDir = value()
        case "--scope-up": p.scopeUp = Int(value())
        case "--path": p.path = value()
        case "--baseline": p.baseline = true
        case "--force": p.pbForce = true
        case "--discard": p.pbDiscard = true
        case "--activate": p.activate = value()
        case "--allow-unhide": p.allowUnhide = true
        default: p.o.positional.append(args[i])
        }
        i += 1
    }
    guard p.o.title.hasPrefix("nakama-probe") else { fail("refusing: --title must be a nakama-probe… title") }
    for id in [p.o.probeID, p.o.otherID].compactMap({ $0 }) where !id.hasPrefix("local_") || id.count < 12 {
        fail("refusing: session ids must be full local_… ids")
    }
    guard partOVariants.contains(p.variant) else { fail("--variant is plain, before, after or hidden") }
    guard ["sliver", "far"].contains(p.corner) else { fail("--corner is sliver or far") }
    guard ["minimize-first", "frame-first"].contains(p.order) else { fail("--restore-order is minimize-first or frame-first") }
    guard ["menu", "postpid"].contains(p.via) else { fail("--via is menu or postpid") }
    if let r = p.restore, !partOVariants.contains(r) { fail("--restore is plain, before, after or hidden") }
    guard ["value", "selectedtext"].contains(p.o.method) else { fail("--method is value or selectedtext") }
    if let n = p.scopeUp, n < 1 || n > 12 { fail("--scope-up is 1 to 12") }
    if let a = p.activate, !activateModes.contains(a) { fail("--activate is plain or offscreen") }
    if p.allowUnhide && p.activate == nil { fail("--allow-unhide goes with --activate") }
    return p
}

/// The options of this run, for the exit handler.
var cfg = P7()

func holdSignals() {
    for sig in [SIGINT, SIGTERM, SIGHUP, SIGQUIT, SIGTSTP, SIGPIPE] { signal(sig, SIG_IGN) }
}

/// Waits for `done`, turning the main run loop in between (see "Live app state").
func waitUntil(_ seconds: Double, step: useconds_t = 50_000, _ done: () -> Bool) -> Bool {
    let start = Date()
    while Date().timeIntervalSince(start) < seconds {
        if done() { return true }
        pumpRunLoop(Double(step) / 1_000_000)
    }
    return done()
}

// MARK: - Live app state
//
// NSRunningApplication's isActive and isHidden, and NSWorkspace's frontmostApplication, are updated
// by notifications that arrive only while the main run loop runs. This tool otherwise never runs
// it, so they keep the values they had when first read. The kit reads them through Accessibility
// instead (the app element's AXFrontmost and AXHidden, the system-wide AXFocusedApplication), and
// its waits turn the run loop so the cached values follow too; they are only the last fallback.

func pumpRunLoop(_ seconds: Double) {
    let until = Date().addingTimeInterval(seconds)
    _ = RunLoop.current.run(mode: .default, before: until)
    let left = until.timeIntervalSinceNow
    if left > 0 { usleep(useconds_t(left * 1_000_000)) }
}

/// The active app's pid, from the system-wide AXFocusedApplication; nil when unreadable.
func axFocusedAppPid() -> pid_t? {
    guard let v = attr(AXUIElementCreateSystemWide(), kAXFocusedApplicationAttribute) else { return nil }
    var pid: pid_t = 0
    return AXUIElementGetPid(v as! AXUIElement, &pid) == .success && pid > 0 ? pid : nil
}

/// Whether `r` is the active app now, and what said so: its AXFrontmost, else the system-wide
/// focused application, else the cached isActive after a turn of the run loop.
func activeNow(_ r: NSRunningApplication) -> (active: Bool, source: String) {
    if let f = flag(AXUIElementCreateApplication(r.processIdentifier), kAXFrontmostAttribute) { return (f, "ax-frontmost") }
    if let pid = axFocusedAppPid() { return (pid == r.processIdentifier, "ax-focused-app") }
    pumpRunLoop(0)
    return (r.isActive, "cached")
}

func isActiveNow(_ r: NSRunningApplication) -> Bool { activeNow(r).active }

func hiddenNow(_ r: NSRunningApplication) -> Bool {
    if let h = flag(AXUIElementCreateApplication(r.processIdentifier), "AXHidden") { return h }
    pumpRunLoop(0)
    return r.isHidden
}

/// The active app now (AX first, NSWorkspace after a turn of the run loop).
func frontApp() -> NSRunningApplication? {
    if let pid = axFocusedAppPid(), let r = NSRunningApplication(processIdentifier: pid) { return r }
    pumpRunLoop(0)
    return NSWorkspace.shared.frontmostApplication
}

func appID(_ r: NSRunningApplication) -> String { r.bundleIdentifier ?? "pid-\(r.processIdentifier)" }

/// RPL-P5's windowShown, with the hidden state read live.
func windowShownNow(_ claude: NSRunningApplication, _ window: AXUIElement?) -> Bool {
    guard let window else { return false }
    return !hiddenNow(claude) && !(flag(window, kAXMinimizedAttribute) ?? true)
}

/// The active app's bundle id now: RPL-P5's frontmost(), read live.
func liveFront() -> String { frontApp().map(appID) ?? "?" }

// MARK: - The state folder

func statePath(_ name: String) -> String? {
    cfg.stateDir.map { ($0 as NSString).appendingPathComponent(name) }
}

@discardableResult
func writePrivate(_ path: String, _ data: Data) -> Bool {
    let tmp = path + ".tmp\(getpid())"
    guard FileManager.default.createFile(atPath: tmp, contents: data, attributes: [.posixPermissions: 0o600]) else { return false }
    return Darwin.rename(tmp, path) == 0
}

func removeFile(_ path: String?) {
    if let path { try? FileManager.default.removeItem(atPath: path) }
}

func fileExists(_ path: String?) -> Bool { path.map { FileManager.default.fileExists(atPath: $0) } ?? false }

// MARK: - Window geometry (Accessibility coordinates: origin at the primary screen's top left)

func axRect(_ ns: CGRect, primaryMaxY h: CGFloat) -> CGRect {
    CGRect(x: ns.minX, y: h - ns.maxY, width: ns.width, height: ns.height)
}

func screensAX() -> [CGRect] {
    let screens = NSScreen.screens
    guard let primary = screens.first else { return [] }
    return screens.map { axRect($0.frame, primaryMaxY: primary.frame.maxY) }
}

/// Square points of `f` on any screen (screens do not overlap); -1 when the frame is unreadable.
func visibleArea(_ f: CGRect?, _ screens: [CGRect]) -> Int {
    guard let f else { return -1 }
    return screens.reduce(0) { acc, s in
        let i = f.intersection(s)
        return acc + (i.isNull ? 0 : Int(i.width * i.height))
    }
}

/// Where to put the window's top left: one point inside the screens' bottom-right corner (macOS is
/// known to keep a sliver of a window on screen), or far past it.
func offscreenOrigin(_ corner: String, _ screens: [CGRect]) -> CGPoint {
    let u = screens.reduce(CGRect.null) { $0.union($1) }
    if u.isNull { return CGPoint(x: 30000, y: 30000) }
    return corner == "far" ? CGPoint(x: u.maxX + 20000, y: u.maxY + 20000) : CGPoint(x: u.maxX - 1, y: u.maxY - 1)
}

func sameFrame(_ a: CGRect?, _ b: CGRect?) -> Bool {
    guard let a, let b else { return false }
    return abs(a.minX - b.minX) <= 1 && abs(a.minY - b.minY) <= 1 && abs(a.width - b.width) <= 1 && abs(a.height - b.height) <= 1
}

func setPoint(_ w: AXUIElement, _ point: CGPoint) -> AXError {
    var pt = point
    guard let v = AXValueCreate(.cgPoint, &pt) else { return .failure }
    return AXUIElementSetAttributeValue(w, kAXPositionAttribute as CFString, v)
}

func setSize(_ w: AXUIElement, _ size: CGSize) -> AXError {
    var sz = size
    guard let v = AXValueCreate(.cgSize, &sz) else { return .failure }
    return AXUIElementSetAttributeValue(w, kAXSizeAttribute as CFString, v)
}

func setFrame(_ w: AXUIElement, _ f: CGRect) -> String {
    let a = setPoint(w, f.origin)
    let b = (frameOf(w).map { abs($0.width - f.width) > 1 || abs($0.height - f.height) > 1 } ?? true) ? setSize(w, f.size) : .success
    return "position \(axError(a)) size \(axError(b))"
}

func setMinimized(_ w: AXUIElement, _ on: Bool) -> AXError {
    AXUIElementSetAttributeValue(w, kAXMinimizedAttribute as CFString, on ? kCFBooleanTrue : kCFBooleanFalse)
}

func isMinimized(_ w: AXUIElement) -> Bool { flag(w, kAXMinimizedAttribute) ?? false }

struct SavedWindow: Codable, Equatable {
    var x: Double
    var y: Double
    var w: Double
    var h: Double
    var minimized: Bool
    var hidden: Bool
    var pid: Int32
    var t: Double
    var frame: CGRect { CGRect(x: x, y: y, width: w, height: h) }
}

// MARK: - Sampling what the window does

final class Sampler {
    struct Sample { let ms: Int; let frame: CGRect?; let minimized: Bool; let hidden: Bool }
    private var items: [Sample] = []
    private var running = false
    private let lock = NSLock()
    let start = Date()

    func begin(_ w: AXUIElement, _ app: NSRunningApplication) {
        lock.lock(); running = true; lock.unlock()
        Thread {
            while self.isRunning() {
                let s = Sample(ms: ms(self.start), frame: frameOf(w), minimized: isMinimized(w), hidden: hiddenNow(app))
                self.lock.lock(); self.items.append(s); self.lock.unlock()
                usleep(40_000)
            }
        }.start()
    }

    func isRunning() -> Bool { lock.lock(); defer { lock.unlock() }; return running }

    func end() -> [Sample] {
        lock.lock(); running = false; let copy = items; lock.unlock()
        usleep(60_000)
        return copy
    }
}

struct Exposure: Equatable {
    var visibleMs = 0
    var firstVisibleMs: Int?
    var maxArea = 0
    var windowArea = 0
}

/// How long, and how much of, the window was on a screen: shown (not minimized, app not hidden)
/// with some of its frame inside a screen. The minimize animation is not in the frame: note it.
func exposure(_ samples: [Sampler.Sample], _ screens: [CGRect]) -> Exposure {
    var e = Exposure()
    for (i, s) in samples.enumerated() {
        let area = visibleArea(s.frame, screens)
        guard !s.minimized && !s.hidden && area > 0 else { continue }
        e.maxArea = max(e.maxArea, area)
        e.windowArea = max(e.windowArea, Int((s.frame?.width ?? 0) * (s.frame?.height ?? 0)))
        if e.firstVisibleMs == nil { e.firstVisibleMs = s.ms }
        let next = i + 1 < samples.count ? samples[i + 1].ms : s.ms + 40
        e.visibleMs += max(0, next - s.ms)
    }
    return e
}

// MARK: - Part O: restoring a minimized window, out of sight if possible

final class Dance {
    let window: AXUIElement
    let claude: NSRunningApplication
    let variant: String
    let corner: String
    let order: String
    let saved: SavedWindow
    var notes: [String] = []
    var closed = false

    init(window: AXUIElement, claude: NSRunningApplication, variant: String, corner: String, order: String, saved: SavedWindow) {
        self.window = window
        self.claude = claude
        self.variant = variant
        self.corner = corner
        self.order = order
        self.saved = saved
    }

    /// Records the window as it is, on disk first, so `recover` can put it back after a crash.
    static func begin(window: AXUIElement, claude: NSRunningApplication, variant: String, corner: String, order: String) -> Dance? {
        guard let f = frameOf(window) else { return nil }
        let saved = SavedWindow(x: f.minX, y: f.minY, w: f.width, h: f.height, minimized: isMinimized(window), hidden: hiddenNow(claude),
                                pid: claude.processIdentifier, t: Date().timeIntervalSince1970)
        guard let path = statePath("window.json"), let data = try? JSONEncoder().encode(saved), writePrivate(path, data) else { return nil }
        let d = Dance(window: window, claude: claude, variant: variant, corner: corner, order: order, saved: saved)
        danceG = d
        return d
    }

    /// Restores the window by the variant. nil, or why not.
    func open(_ screens: [CGRect]) -> String? {
        let w = window
        let target = offscreenOrigin(corner, screens)
        if variant == "park" {
            // A shown window (send-image --activate offscreen): only moved, not restored.
            notes.append("park=\(axError(setPoint(w, target)))")
            usleep(100_000)
            if visibleArea(frameOf(w), screens) > 4 {
                notes.append("park-again=\(axError(setPoint(w, target)))")
                usleep(100_000)
            }
            notes.append("frame-parked=\(rect(frameOf(w)).replacingOccurrences(of: " ", with: "_")) visible-area-parked=\(visibleArea(frameOf(w), screens))")
            return nil
        }
        switch variant {
        case "before":
            notes.append("position-set-while-minimized=\(axError(setPoint(w, target)))")
            notes.append("frame-read-while-minimized=\(rect(frameOf(w)).replacingOccurrences(of: " ", with: "_"))")
        case "hidden":
            if !hiddenNow(claude) {
                let ok = claude.hide()
                let hid = waitUntil(2) { hiddenNow(self.claude) }
                notes.append("hide-app=\(ok) hidden=\(hid)")
                if !hid { return "Desktop did not hide within 2 s" }
            } else {
                notes.append("hide-app=already-hidden")
            }
        default: break
        }
        let r = setMinimized(w, false)
        notes.append("unminimize=\(axError(r))")
        guard r == .success else { return "AXMinimized could not be set (\(axError(r)))" }
        if variant == "after" { notes.append("position-set-at-once=\(axError(setPoint(w, target)))") }
        guard waitUntil(3, { !isMinimized(w) }) else { return "the window was still minimized after 3 s" }
        if variant == "before" || variant == "after" {
            // The restore animation may put the frame back: one more move once it reports restored.
            if visibleArea(frameOf(w), screens) > 4 {
                notes.append("position-set-again=\(axError(setPoint(w, target)))")
                usleep(100_000)
            }
        }
        if variant == "hidden" { notes.append("hidden-after-unminimize=\(hiddenNow(claude))") }
        notes.append("frame-open=\(rect(frameOf(w)).replacingOccurrences(of: " ", with: "_")) visible-area-open=\(visibleArea(frameOf(w), screens))")
        return nil
    }

    /// Puts the window back exactly as it was. Safe to call twice.
    func close() -> (ok: Bool, summary: String) {
        if closed { return (true, "already closed") }
        closed = true
        danceG = nil
        let w = window
        let want = saved.frame
        var bits: [String] = []
        var exact = sameFrame(frameOf(w), want)
        if saved.minimized {
            if !isMinimized(w) {
                if order == "frame-first" && !exact {
                    bits.append("frame-first=\(setFrame(w, want).replacingOccurrences(of: " ", with: "_"))")
                    usleep(150_000)
                }
                bits.append("minimize=\(axError(setMinimized(w, true)))")
                _ = waitUntil(3) { isMinimized(w) }
            }
            exact = sameFrame(frameOf(w), want)
            if !exact {
                bits.append("frame-set-while-minimized=\(setFrame(w, want).replacingOccurrences(of: " ", with: "_"))")
                usleep(200_000)
                exact = sameFrame(frameOf(w), want)
            }
            if !exact {
                // The visible way: restore, put the frame back, minimize again.
                bits.append("fallback=visible")
                _ = setMinimized(w, false)
                _ = waitUntil(3) { !isMinimized(w) }
                _ = setFrame(w, want)
                usleep(250_000)
                _ = setMinimized(w, true)
                _ = waitUntil(3) { isMinimized(w) }
                exact = sameFrame(frameOf(w), want)
            }
        } else {
            if !exact { bits.append("frame=\(setFrame(w, want).replacingOccurrences(of: " ", with: "_"))") }
            if isMinimized(w) { _ = setMinimized(w, false); _ = waitUntil(3) { !isMinimized(w) } }
            exact = sameFrame(frameOf(w), want)
        }
        if saved.hidden != hiddenNow(claude) {
            if saved.hidden { claude.hide() } else { claude.unhide() }
            _ = waitUntil(2) { hiddenNow(self.claude) == self.saved.hidden }
            bits.append("app-hidden-restored=\(hiddenNow(claude) == saved.hidden)")
        }
        let minOK = isMinimized(w) == saved.minimized
        let hidOK = hiddenNow(claude) == saved.hidden
        let ok = exact && minOK && hidOK
        if ok { removeFile(statePath("window.json")) }
        let summary = "frame-restored=\(exact ? "exact" : "MISMATCH") minimized-after=\(isMinimized(w)) hidden-after=\(hiddenNow(claude)) \(bits.joined(separator: " "))"
        if !ok {
            out("WINDOW NOT BACK AS IT WAS (\(summary)): run `rpl7 ax recover`; if that fails, drag Desktop's window back by hand")
        }
        return (ok, summary)
    }
}

var danceG: Dance?

// MARK: - The pasteboard

func pbEncode(_ saved: [SavedItem]) -> Data? {
    let arr: [[[String: Any]]] = saved.map { item in item.map { ["t": $0.0.rawValue, "d": $0.1] } }
    return try? PropertyListSerialization.data(fromPropertyList: arr, format: .binary, options: 0)
}

func pbDecode(_ data: Data) -> [SavedItem]? {
    guard let arr = (try? PropertyListSerialization.propertyList(from: data, options: [], format: nil)) as? [[[String: Any]]] else { return nil }
    return arr.map { item in
        item.compactMap { pair -> (NSPasteboard.PasteboardType, Data)? in
            guard let t = pair["t"] as? String, let d = pair["d"] as? Data else { return nil }
            return (NSPasteboard.PasteboardType(t), d)
        }
    }
}

func sha256hex(_ d: Data) -> String { SHA256.hash(data: d).map { String(format: "%02x", $0) }.joined() }

struct PBMeta: Codable {
    var changeAfterSet: Int
    var imageSHA: String
    var items: Int
    var types: Int
    var bytes: Int
    var t: Double
}

var pbPendingG = false

/// Saves every item and type of the pasteboard to a private file, then puts the PNG on it (as PNG
/// and TIFF). Refuses while an earlier save is waiting, so the user's original is never overwritten.
func pbSaveSet(_ png: String) -> (PBMeta?, String?) {
    guard let sp = statePath("pasteboard.plist"), let mp = statePath("pasteboard.json") else { return (nil, "no --state-dir") }
    if fileExists(sp) { return (nil, "a saved pasteboard is waiting: run `rpl7 pb-restore` first") }
    guard let data = FileManager.default.contents(atPath: png), data.starts(with: [0x89, 0x50, 0x4E, 0x47]) else { return (nil, "cannot read the PNG") }
    let saved = savePasteboard()
    guard let enc = pbEncode(saved), writePrivate(sp, enc) else { return (nil, "could not save your pasteboard: nothing changed") }
    let pb = NSPasteboard.general
    pb.clearContents()
    let item = NSPasteboardItem()
    item.setData(data, forType: .png)
    if let tiff = NSImage(data: data)?.tiffRepresentation { item.setData(tiff, forType: .tiff) }
    pb.writeObjects([item])
    pbPendingG = true
    let meta = PBMeta(changeAfterSet: pb.changeCount, imageSHA: sha256hex(data), items: saved.count, types: saved.reduce(0) { $0 + $1.count },
                      bytes: saved.reduce(0) { $0 + $1.reduce(0) { $0 + $1.1.count } }, t: Date().timeIntervalSince1970)
    if let m = try? JSONEncoder().encode(meta) { writePrivate(mp, m) }
    return (meta, nil)
}

/// Puts the saved items back. The saved copy is deleted only after a restore that reads back
/// right, or when the user asks (`--discard`). It is kept, with its path in the message, when the
/// pasteboard changed after the image was put there (a newer copy is never overwritten unless the
/// user asks with `--force`), when it is unreadable, or when the read-back differs.
func pbRestore(force: Bool = false, discard: Bool = false) -> String {
    pbPendingG = false
    guard let sp = statePath("pasteboard.plist"), let mp = statePath("pasteboard.json") else { return "no --state-dir" }
    guard fileExists(sp) else { return "nothing saved" }
    let keep = "your saved pasteboard is kept at \(sp): `rpl7 pb-restore --force` puts it back over what is there now, `rpl7 pb-restore --discard` deletes it"
    if discard {
        removeFile(sp); removeFile(mp)
        return "discarded: the saved pasteboard is deleted, as asked; the pasteboard is left as it is"
    }
    let pb = NSPasteboard.general
    if !force, let m = FileManager.default.contents(atPath: mp), let meta = try? JSONDecoder().decode(PBMeta.self, from: m), pb.changeCount != meta.changeAfterSet {
        return "NOT restored: the pasteboard changed after the image was put there (something else was copied), so it is left alone; \(keep)"
    }
    guard let d = FileManager.default.contents(atPath: sp), let saved = pbDecode(d) else { return "NOT restored: the saved pasteboard is unreadable; \(keep)" }
    restorePasteboard(saved)
    let types = saved.reduce(0) { $0 + $1.count }
    let back = savePasteboard()
    guard back.count == saved.count && back.reduce(0, { $0 + $1.count }) >= types else {
        return "restored, but the read-back differs (\(back.count) items back of \(saved.count)): check by pasting; \(keep)"
    }
    removeFile(sp); removeFile(mp)
    return "restored: \(saved.count) items, \(types) types\(force ? " (forced over a newer copy)" : "")"
}

func pbCheck(_ sha: String, _ count: Int) -> String {
    let pb = NSPasteboard.general
    guard pb.changeCount == count else { return "changed" }
    guard let d = pb.data(forType: .png), sha256hex(d) == sha else { return "changed" }
    return "ok"
}

// MARK: - Keys to one process, menus

func postKey(_ pid: pid_t, _ code: CGKeyCode, _ flags: CGEventFlags = []) {
    let source = CGEventSource(stateID: .combinedSessionState)
    guard let down = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: true),
          let up = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: false) else { return }
    down.flags = flags
    up.flags = flags
    down.postToPid(pid)
    usleep(15_000)
    up.postToPid(pid)
}

func menuTitle(_ e: AXUIElement) -> String { (str(e, kAXTitleAttribute) ?? "").trimmingCharacters(in: .whitespaces) }

/// An exact title only: "Paste" is not "Paste and Match Style".
func titleIs(_ t: String, _ want: String) -> Bool { t == want }

/// The menu item `item` of the menu bar menu `menu` in Desktop, read through AX (no click, no
/// activation). (item, details) or (nil, why).
func menuItem(_ app: AXUIElement, menu: String, item: String) -> (AXUIElement?, String) {
    guard let barRef = attr(app, kAXMenuBarAttribute) else { return (nil, "Desktop has no menu bar in AX") }
    let bar = barRef as! AXUIElement
    let tops = children(bar).filter { titleIs(menuTitle($0), menu) }
    guard tops.count == 1 else { return (nil, "\(tops.count) menu bar items titled \(quote(menu))") }
    for m in children(tops[0]) {
        let found = children(m).filter { titleIs(menuTitle($0), item) }
        if found.count == 1 {
            return (found[0], "enabled=\(flag(found[0], kAXEnabledAttribute).map { String($0) } ?? "?") actions=\(actionNames(found[0]).joined(separator: ","))")
        }
    }
    return (nil, "no menu item titled \(quote(item)) in \(quote(menu))")
}

// MARK: - Attachments around the composer

/// The elements under the composer's ancestor `up` levels above it, without the composer's own
/// subtree (its text).
func composerScope(_ s: Screen, up: Int) -> [Node] {
    guard s.messageBoxes.count == 1 else { return [] }
    let box = s.messageBoxes[0]
    var top = box.index
    for _ in 0..<up {
        let parent = s.tree.nodes[top].parent
        if parent < 0 { break }
        top = parent
    }
    let nodes = s.tree.nodes
    var out: [Node] = []
    var j = top + 1
    while j < nodes.count && nodes[j].depth > nodes[top].depth {
        let n = nodes[j]
        var inBox = false
        var k = n.index
        while k >= 0 { if k == box.index { inBox = true; break }; k = nodes[k].parent }
        if !inBox && !n.hidden { out.append(n) }
        j += 1
    }
    return out
}

let signatureRoles: Set<String> = ["AXImage", "AXButton", "AXMenuButton", "AXPopUpButton", "AXLink", "AXStaticText", "AXGroup", "AXList", "AXListItem"]

func signature(_ n: Node) -> String? {
    guard signatureRoles.contains(n.role) else { return nil }
    if n.role == "AXGroup" || n.role == "AXList" { return n.label.isEmpty ? nil : "\(n.role) \(quote(n.label, 60))" }
    return "\(n.role) \(quote(n.label, 60))"
}

/// What `current` has more of than `baseline`, as a multiset.
func extras(_ current: [String], _ baseline: [String]) -> [String] {
    var counts: [String: Int] = [:]
    for b in baseline { counts[b, default: 0] += 1 }
    var out: [String] = []
    for c in current {
        if let n = counts[c], n > 0 { counts[c] = n - 1 } else { out.append(c) }
    }
    return out
}

struct AttachBaseline: Codable {
    var up: Int
    var signatures: [String]
}

func loadBaseline() -> AttachBaseline? {
    guard let p = statePath("attach-baseline.json"), let d = FileManager.default.contents(atPath: p) else { return nil }
    return try? JSONDecoder().decode(AttachBaseline.self, from: d)
}

func newInComposer(_ s: Screen, _ b: AttachBaseline) -> [String] {
    extras(composerScope(s, up: b.up).compactMap(signature), b.signatures)
}

func requireBaseline() -> AttachBaseline {
    guard let b = loadBaseline() else { fail("no attachment baseline: run `rpl7 ax attachments --baseline` with an empty composer first") }
    return b
}

/// An enabled Send button in the probe session's web area.
func enabledSends(_ s: Screen) -> [Node] {
    s.sendButtons.filter { s.inWantedArea($0) && (flag($0.el, kAXEnabledAttribute) ?? false) }
}

/// Send stays disabled on an empty composer, so Send enabled with no text means something else is
/// in it: an attachment (I0). Pure (the self-test checks it).
func attachmentSignProblem(composerText: String, sendsEnabled: Int) -> String? {
    composerEmpty(composerText) && sendsEnabled > 0 ? "the composer may already hold an attachment (Send is enabled with no text)" : nil
}

/// Set once the kit itself may have put an attachment in the composer (a paste, a file panel):
/// from then on an enabled Send is expected and the empty-composer gates no longer read it.
var attachmentExpectedG = false

/// Every empty-composer gate (RPL-P5's gate through emptyScreenCheck, freshGate, the baseline).
func emptyComposerProblem(_ s: Screen) -> String? {
    if attachmentExpectedG || s.messageBoxes.count != 1 { return nil }
    return attachmentSignProblem(composerText: boxValue(s.messageBoxes[0].el), sendsEnabled: enabledSends(s).count)
}

/// After the paste: a fresh tree on every poll, the composer re-resolved from it (re-pinned when
/// the old element is gone, as after a restore), and two signs of an attachment: new elements
/// around the composer against the baseline, or a Send button that became enabled while the
/// composer holds no text (only when none was enabled before the paste). Keeps what the last read
/// saw, for the report.
final class AttachWatch {
    let app: AXUIElement
    let baseline: AttachBaseline
    let sendSign: Bool
    let window: AXUIElement?
    let screens: [CGRect]
    let start: Date
    var box: AXUIElement
    var reads = 0
    var repinned = false
    var sign = "none"
    var attachedMs: Int?
    var newNow: [String] = []
    var seen: Screen?
    var lastBoxes = -1
    var lastScope = -1
    var lastSends = -1
    var maxArea = 0

    init(app: AXUIElement, baseline: AttachBaseline, before: Screen, box: AXUIElement, window: AXUIElement?, screens: [CGRect], start: Date) {
        self.app = app
        self.baseline = baseline
        self.sendSign = enabledSends(before).isEmpty
        self.box = box
        self.window = window
        self.screens = screens
        self.start = start
    }

    /// One fresh read; true once an attachment shows.
    func poll() -> Bool {
        reads += 1
        let s = screen(app, cfg.o)
        lastBoxes = s.messageBoxes.count
        if let w = window { maxArea = max(maxArea, visibleArea(frameOf(w), screens)) }
        guard s.messageBoxes.count == 1 else { return false }
        let fresh = s.messageBoxes[0].el
        if !CFEqual(fresh, box) {
            // The old composer still in the tree beside a new one is not a re-render: wait.
            if s.tree.nodes.contains(where: { CFEqual($0.el, box) }) { return false }
            box = fresh
            repinned = true
        }
        newNow = newInComposer(s, baseline)
        lastScope = composerScope(s, up: baseline.up).count
        let sends = enabledSends(s)
        lastSends = sends.count
        if !newNow.isEmpty {
            sign = "ax-new"
        } else if sendSign && sends.count == 1 && composerEmpty(boxValue(fresh)) {
            sign = "send-enabled"
        } else {
            return false
        }
        attachedMs = ms(start)
        seen = s
        return true
    }

    private let ended = DispatchSemaphore(value: 0)
    private var joined = false

    /// Polls on a background thread until an attachment shows, Ctrl+C, or `end`. Its fields are
    /// read only after join() returned true.
    func start(until end: Date) {
        DispatchQueue.global().async {
            while Interrupts.shared.caught == 0 && Date() < end {
                if self.poll() { break }
                usleep(150_000)
            }
            self.ended.signal()
        }
    }

    /// Waits for the polls to end, but not past `deadline` (a poll under way does not hold it up)
    /// or Ctrl+C. True when they ended. Turns the run loop meanwhile.
    func join(by deadline: Date) -> Bool {
        if joined { return true }
        while true {
            if ended.wait(timeout: .now()) == .success { joined = true; return true }
            if Date() >= deadline || Interrupts.shared.caught != 0 { return false }
            pumpRunLoop(min(0.01, max(0.001, deadline.timeIntervalSinceNow)))
        }
    }

    var fields: [String] {
        ["attach-sign=\(sign)", "attach-reads=\(reads)", "attach-last-boxes=\(lastBoxes)", "attach-last-scope=\(lastScope)",
         "attach-last-sends-enabled=\(lastSends)", "send-sign=\(sendSign ? "usable" : "unusable-enabled-before-paste")",
         "box-repinned-after-paste=\(repinned)", "visible-area-after-paste-max=\(maxArea)"]
    }
}

/// send-image tried a paste: from then on nothing reports the composer as clear unless the send went out.
var pasteAttemptedG = false

/// Said on every refusal or failed send once a paste was attempted: the kit never clears the composer.
let leftoverLine = "AN IMAGE MAY BE IN DESKTOP'S COMPOSER: the paste was attempted. Look at the probe session's composer in Desktop and remove any image (and text) there by hand; the kit never clears it"

// MARK: - Hooks and transcript (through rpl7probe.py)

func runScript(_ args: [String]) -> (Int32, String) {
    guard let script = cfg.o.idleScript else { return (2, "no script") }
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/bin/python3")
    p.arguments = ["-I", script] + args
    let pipe = Pipe()
    p.standardOutput = pipe
    p.standardError = FileHandle.nullDevice
    do { try p.run() } catch { return (2, "failed to run") }
    let data = pipe.fileHandleForReading.readDataToEndOfFile()
    p.waitUntilExit()
    return (p.terminationStatus, String(data: data, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? "")
}

/// The probe session's UserPromptSubmit with this text after `since`. With `loose` (image cases
/// only), image tags like "[Image #1]" are taken out and whitespace collapsed before comparing,
/// since an attached image may add one; text-only sends (Part O) must match exactly.
func hookSeen(_ text: String, since: Double, seconds: Double, loose: Bool) -> Bool {
    guard let session = cfg.o.probeSession else { return false }
    let args = ["hook-seen", session, text, String(since)] + (loose ? ["--loose-image"] : [])
    return waitUntil(seconds, step: 300_000) { runScript(args).0 == 0 }
}

/// The image the current case sends (its colour), for the transcript check.
var expectedImageG: String?

/// The probe session's own transcript: a user line after `since` with an image block that is the
/// expected test image, summarized. Another image is reported as a mismatch.
func imageSeen(since: Double, seconds: Double) -> String {
    guard let session = cfg.o.probeSession else { return "no session" }
    var last = "no image block"
    _ = waitUntil(seconds, step: 400_000) {
        let (code, text) = runScript(["image-seen", session, String(since)] + (expectedImageG.map { [$0] } ?? []))
        last = text.isEmpty ? last : text
        return code == 0
    }
    return last
}

// MARK: - Shared steps

func imagePath(_ name: String) -> String {
    guard name.range(of: "^[a-z]{2,12}$", options: .regularExpression) != nil else { fail("an image name is a colour such as green (see `rpl7 images`)") }
    guard let dir = cfg.imagesDir else { fail("no --images-dir (run through rpl7probe.py)") }
    let path = (dir as NSString).appendingPathComponent("rpl7-\(name).png")
    var isDir: ObjCBool = false
    guard FileManager.default.fileExists(atPath: path, isDirectory: &isDir), !isDir.boolValue else { fail("no image \(path): run `rpl7 setup`") }
    return path
}

/// Gate on a fresh tree after the window was restored (RPL-P5's H5 loop). Exits through refuse().
func freshGate(_ app: AXUIElement, box: inout AXUIElement, needIdle: Bool, needEmpty: Bool, from t: Date) -> (Screen, Bool) {
    var fresh: Screen?
    var why = "no fresh read"
    usleep(300_000)
    while Date().timeIntervalSince(t) < 4 {
        let idle = needIdle ? hookIdle(cfg.o) : nil
        let s = screen(app, cfg.o)
        let problem = idle ?? (needIdle ? s.screenProblem : s.sessionProblem.map { "not the probe session: \($0)" })
            ?? (needEmpty && s.messageBoxes.count == 1 ? draftProblem(s.messageBoxes[0].el) ?? emptyComposerProblem(s) : nil)
        if problem == nil && s.messageBoxes.count == 1 { fresh = s; break }
        why = problem ?? "\(s.messageBoxes.count) message boxes"
        usleep(150_000)
    }
    guard let fresh else { refuse("after-restore", "the restored window did not pass the gate within 4 s (\(why))") }
    var repinned = false
    if !CFEqual(fresh.messageBoxes[0].el, box) {
        if fresh.tree.nodes.contains(where: { CFEqual($0.el, box) }) { refuse("after-restore", "the message box changed and the old one is still there") }
        box = fresh.messageBoxes[0].el
        repinned = true
    }
    return (fresh, repinned)
}

/// Focus the composer inside Desktop (no activation) and put the caret at the end.
func focusComposer(_ box: AXUIElement) -> (set: String, range: String, focused: Bool) {
    let set = axError(AXUIElementSetAttributeValue(box, kAXFocusedAttribute as CFString, kCFBooleanTrue))
    var range = "not-settable"
    if settable(box, kAXSelectedTextRangeAttribute) {
        var r = CFRange(location: (boxValue(box) as NSString).length, length: 0)
        if let v = AXValueCreate(.cfRange, &r) {
            range = axError(AXUIElementSetAttributeValue(box, kAXSelectedTextRangeAttribute as CFString, v))
        }
    }
    usleep(150_000)
    return (set, range, flag(box, kAXFocusedAttribute) ?? false)
}

/// --activate: the text, set while Desktop is still active and its tree live, then read back
/// from the box. `s` is the screen read that saw the attachment, a moment ago: the gate runs on it
/// (hooks idle, the probe session, the same message box, no text in it) without a second read.
func typeLive(_ app: AXUIElement, _ s: Screen, box: AXUIElement, text: String, method: String, start: Date, deadline: Date) -> TypedLive {
    let g = Date()
    if let p = hookIdle(cfg.o) { refuse("before-text", p) }
    if let p = s.screenProblem { refuse("before-text", p) }
    if !CFEqual(box, s.messageBoxes[0].el) { refuse("before-text", "the message box is not the same element as at the first gate") }
    if let p = draftProblem(box) { refuse("before-text", p) }
    let gateMs = ms(g)
    let attribute = method == "value" ? kAXValueAttribute : kAXSelectedTextAttribute
    let r = AXUIElementSetAttributeValue(box, attribute as CFString, text as CFString)
    typedNotSent = true
    let t = Date()
    var inBox = false
    // Read back until the active-time deadline (at least 50 ms); the rest of the 1 s after give-back.
    _ = waitUntil(min(1, max(0.05, deadline.timeIntervalSinceNow)), step: 30_000) { inBox = holdsExactly(boxValue(box), text); return inBox }
    out("set \(attribute) while Desktop is active: \(axError(r)) after \(ms(start)) ms; in the box after \(ms(t)) ms: \(inBox)")
    return TypedLive(box: box, text: text, set: t, setOK: r == .success, inBox: inBox,
                     fields: ["typed-via=\(attribute)", "typed-while-active=true", "set=\(axError(r))", "text-gate-ms=\(gateMs)"])
}

/// typeLive's outcome. finish() gives a read-back still missing at give-back the rest of its 1 s.
struct TypedLive {
    let box: AXUIElement
    let text: String
    let set: Date
    let setOK: Bool
    var inBox: Bool
    var fields: [String]
    var afterGiveBack = "n/a"

    mutating func finish() -> (fields: [String], ok: Bool) {
        if setOK && !inBox {
            let b = box, t = text
            inBox = waitUntil(max(0, 1 - Date().timeIntervalSince(set)), step: 30_000) { holdsExactly(boxValue(b), t) }
            afterGiveBack = String(inBox)
        }
        return (fields + ["text-in-box=\(inBox)", "text-in-box-after-give-back=\(afterGiveBack)", "text-check-ms=\(ms(set))"], setOK && inBox)
    }
}

/// Text (optional) and Send, then the hook and the transcript. Returns RESULT fields. With
/// `typed`, the text is already in the box (typeLive) and only Send is left.
func typeAndSend(_ app: AXUIElement, _ claude: NSRunningApplication, box: AXUIElement, text: String, method: String,
                 since: Double, start: Date, waitSend: Bool, image: Bool, typed: [String]? = nil) -> [String] {
    var f: [String] = typed ?? []
    if !text.isEmpty && typed == nil {
        _ = gate(app, cfg.o, stage: "before-text", box: box, empty: true)
        let attribute = method == "value" ? kAXValueAttribute : kAXSelectedTextAttribute
        let r = AXUIElementSetAttributeValue(box, attribute as CFString, text as CFString)
        typedNotSent = true
        out("set \(attribute): \(axError(r)) after \(ms(start)) ms")
        usleep(300_000)
        var readBack = boxValue(box)
        let lag = Date()
        while waitSend && !holdsExactly(readBack, text) && Date().timeIntervalSince(lag) < 1 {
            usleep(150_000)
            readBack = boxValue(box)
        }
        f += ["typed-via=\(attribute)", "set=\(axError(r))", "text-in-box=\(holdsExactly(readBack, text))"]
    }
    var beforePress = gate(app, cfg.o, stage: "before-press", box: box)
    let lag = Date()
    while waitSend && beforePress.sendButtons.isEmpty && Date().timeIntervalSince(lag) < 2 {
        usleep(150_000)
        beforePress = gate(app, cfg.o, stage: "before-press", box: box)
    }
    var press = "no-send-button"
    let sends = beforePress.sendButtons
    if sends.count > 1 || (sends.count == 1 && !beforePress.inWantedArea(sends[0])) {
        press = "not-pressed-\(sends.count)-send-buttons-or-outside-the-probe-web-area"
    } else if let send = sends.first {
        press = axError(AXUIElementPerformAction(send.el, kAXPressAction as CFString))
        out("AXPress send: \(press) after \(ms(start)) ms")
    }
    let confirmed = hookSeen(text, since: since, seconds: press == "ok" ? 15 : 3, loose: image)
    if confirmed { typedNotSent = false }
    let seen = !image ? "not an image case" : confirmed ? imageSeen(since: since, seconds: 15) : "not checked (no hook)"
    var left = "no"
    if !confirmed && pasteAttemptedG {
        left = "unknown-paste-attempted"
        out(leftoverLine)
    } else if !confirmed {
        left = windowShownNow(claude, screen(app, cfg.o).tree.window) ? "possibly" : "unknown-window-not-shown"
        out("text or image left in the composer, not sent (\(left)): it is left alone; remove it in Desktop yourself")
    }
    f += ["press=\(press)", "hook-confirmed=\(confirmed)", "image-in-transcript=\(quote(seen, 200))", "left-in-box=\(left)"]
    return f
}

// MARK: - The file panel

func appWindows(_ app: AXUIElement) -> [AXUIElement] { (attr(app, kAXWindowsAttribute) as? [AXUIElement]) ?? [] }

func sheetsOf(_ w: AXUIElement?) -> [AXUIElement] {
    guard let w else { return [] }
    return children(w).filter { str($0, kAXRoleAttribute) == "AXSheet" }
}

func panelIsOpen(_ panel: AXUIElement, _ app: AXUIElement, _ main: AXUIElement?) -> Bool {
    guard attr(panel, kAXRoleAttribute) != nil else { return false }
    return appWindows(app).contains { CFEqual($0, panel) } || sheetsOf(main).contains { CFEqual($0, panel) }
}

func subtree(_ e: AXUIElement, limit: Int = 4000) -> [AXUIElement] {
    var out: [AXUIElement] = []
    var queue = [e]
    while !queue.isEmpty && out.count < limit {
        let x = queue.removeFirst()
        out.append(x)
        queue += children(x)
    }
    return out
}

func label(_ e: AXUIElement) -> String {
    [str(e, kAXTitleAttribute), str(e, kAXDescriptionAttribute)].compactMap { $0 }.first { !$0.isEmpty } ?? ""
}

func panelButton(_ panel: AXUIElement, _ names: [String]) -> AXUIElement? {
    subtree(panel).first { str($0, kAXRoleAttribute) == "AXButton" && names.contains(label($0)) }
}

func isInside(_ e: AXUIElement, _ container: AXUIElement) -> Bool {
    var el: AXUIElement? = e
    var hops = 0
    while let x = el, hops < 60 {
        if CFEqual(x, container) { return true }
        el = attr(x, kAXParentAttribute).map { $0 as! AXUIElement }
        hops += 1
    }
    return false
}

/// The panel (or a sheet of it) has the app's keyboard focus: keys posted to the process go there.
func panelFocused(_ panel: AXUIElement, _ app: AXUIElement) -> Bool {
    guard let f = attr(app, kAXFocusedUIElementAttribute) else { return false }
    return isInside(f as! AXUIElement, panel)
}

var panelG: (panel: AXUIElement, app: AXUIElement, main: AXUIElement?, pid: pid_t)?

func closePanel() -> String {
    guard let g = panelG else { return "none" }
    panelG = nil
    if !panelIsOpen(g.panel, g.app, g.main) { return "closed" }
    if let cancel = panelButton(g.panel, ["Cancel"]) {
        _ = AXUIElementPerformAction(cancel, kAXPressAction as CFString)
        if waitUntil(2, { !panelIsOpen(g.panel, g.app, g.main) }) { return "cancelled" }
    }
    if panelFocused(g.panel, g.app) {
        postKey(g.pid, 53) // Escape
        if waitUntil(2, { !panelIsOpen(g.panel, g.app, g.main) }) { return "closed-with-escape" }
    }
    out("THE FILE PANEL IS STILL OPEN in Desktop: press Cancel in it yourself")
    return "STILL-OPEN"
}

// MARK: - Exit handler

func cleanupAll() {
    if let a = activationG { out("CLEANUP activation: \(a.giveBack())") }
    if pbPendingG { out("CLEANUP pasteboard: \(pbRestore())") }
    if panelG != nil { out("CLEANUP file panel: \(closePanel())") }
    if let d = danceG { out("CLEANUP window: \(d.close().summary)") }
}

// MARK: - Commands

func requireMinimized(_ w: AXUIElement?, _ stage: String) -> AXUIElement {
    guard let w else { refuse(stage, "Claude has no window") }
    guard isMinimized(w) else { refuse(stage, "Desktop's window is not minimized: this case starts minimized (Cmd+M in Desktop)") }
    return w
}

// MARK: - Where Desktop's keyboard focus is

/// Role, subrole, DOM classes and DOM id of an element: never its value, title or text.
func focusLabel(_ e: AXUIElement?) -> String {
    guard let e else { return "none" }
    let classes = (attr(e, "AXDOMClassList") as? [String])?.joined(separator: ".") ?? "-"
    return "role=\(str(e, kAXRoleAttribute) ?? "-") subrole=\(str(e, kAXSubroleAttribute) ?? "-") classes=\(quote(classes, 80)) dom-id=\(quote(str(e, "AXDOMIdentifier") ?? "-", 40))"
}

/// How the app's focused element stands to the composer: box, inside-box, ancestor-of-box (the
/// web area or the window holding it), elsewhere, or none.
func focusRelation(_ f: AXUIElement?, _ box: AXUIElement) -> String {
    guard let f else { return "none" }
    if CFEqual(f, box) { return "box" }
    if isInside(f, box) { return "inside-box" }
    if isInside(box, f) { return "ancestor-of-box" }
    return "elsewhere"
}

/// The decision, pure (the self-test checks it). A paste may go ahead when:
/// - app-focus: the app's focused element is the composer or inside it; or
/// - composer-focus: while Desktop is not the active app, Chromium may report no focused element,
///   or only the web area or window that holds the composer. Then the composer's own AXFocused
///   (the page's focused element, where Edit > Paste and Cmd+V land) must be true, Desktop's
///   focused window must be none or the probe window, and no other text field or text area in
///   Desktop may report focus.
/// Anything else (focus elsewhere, another window, a second focused field) refuses.
func focusDecision(relation: String, composerFocused: Bool, window: String, otherFocused: Int) -> (ok: Bool, mode: String) {
    if relation == "box" || relation == "inside-box" { return (true, "app-focus") }
    guard relation == "none" || relation == "ancestor-of-box" else { return (false, "focus-\(relation)") }
    guard composerFocused else { return (false, "composer-not-focused") }
    guard window == "none" || window == "probe-window" else { return (false, "focused-window-\(window)") }
    guard otherFocused == 0 else { return (false, "other-fields-focused") }
    return (true, "composer-focus")
}

struct FocusCheck {
    let ok: Bool
    let mode: String
    let detail: String
}

func checkFocus(_ app: AXUIElement, box: AXUIElement, window: AXUIElement?, tree: Tree) -> FocusCheck {
    let f = attr(app, kAXFocusedUIElementAttribute).map { $0 as! AXUIElement }
    let relation = focusRelation(f, box)
    let composerFocused = flag(box, kAXFocusedAttribute) ?? false
    let fw = attr(app, kAXFocusedWindowAttribute).map { $0 as! AXUIElement }
    let win = fw == nil ? "none" : (window.map { CFEqual(fw!, $0) } ?? false) ? "probe-window" : "another"
    let editable: Set<String> = ["AXTextArea", "AXTextField", "AXComboBox"]
    let others = tree.nodes.filter { editable.contains($0.role) && !CFEqual($0.el, box) && (flag($0.el, kAXFocusedAttribute) ?? false) }.count
    let d = focusDecision(relation: relation, composerFocused: composerFocused, window: win, otherFocused: others)
    return FocusCheck(ok: d.ok, mode: d.mode, detail: "app-focused=\(relation) composer-focused=\(composerFocused) focused-window=\(win) other-focused-fields=\(others)")
}

// MARK: - Activation for the paste (send-image --activate)

/// Why --activate cannot run in this state, or nil. Pure (the self-test checks it). `restore` is
/// the --restore variant when it applies (the window is minimized), else nil.
func activateProblem(mode: String?, allowUnhide: Bool, minimized: Bool, restore: String?, hidden: Bool) -> String? {
    guard let mode else { return nil }
    if minimized && restore == nil {
        return "the window is minimized: --activate needs --restore before or after (activating would not show it out of sight)"
    }
    if minimized && mode == "offscreen" && restore != "before" && restore != "after" {
        return "--activate offscreen on a minimized window needs --restore before or after, which park it in the corner"
    }
    if (hidden || restore == "hidden") && !allowUnhide {
        return "Desktop is hidden: activating it unhides it, and Part O found it may not hide again from the background; add --allow-unhide to go ahead"
    }
    return nil
}

/// Ctrl+C, SIGTERM and SIGHUP, seen while they are ignored (holdSignals), so a step can stop
/// cleanly instead of the process dying mid-way.
final class Interrupts {
    static let shared = Interrupts()
    private var sources: [DispatchSourceSignal] = []
    private var hit: Int32 = 0
    private let lock = NSLock()

    func watch() {
        guard sources.isEmpty else { return }
        for sig in [SIGINT, SIGTERM, SIGHUP] {
            Darwin.signal(sig, SIG_IGN)
            let src = DispatchSource.makeSignalSource(signal: sig, queue: .global())
            src.setEventHandler { [weak self] in
                guard let self else { return }
                self.lock.lock(); if self.hit == 0 { self.hit = sig }; self.lock.unlock()
            }
            src.resume()
            sources.append(src)
        }
    }

    var caught: Int32 { lock.lock(); defer { lock.unlock() }; return hit }
}

func stopIfInterrupted(_ stage: String) {
    let sig = Interrupts.shared.caught
    guard sig != 0 else { return }
    refuse(stage, "interrupted (\(sig == SIGINT ? "Ctrl+C" : sig == SIGTERM ? "SIGTERM" : "signal \(sig)")): activation is handed back and the pasteboard put back")
}

/// NSApplication.ActivationOptions.activateIgnoringOtherApps, by value (the name is deprecated).
let ignoringOtherApps = NSApplication.ActivationOptions(rawValue: 1 << 1)

/// Make `target` the active app: NSRunningApplication, then ignoring other apps, then AXFrontmost.
/// The way that worked, or nil.
func activateApp(_ target: NSRunningApplication, wait: Double = 0.7) -> String? {
    if isActiveNow(target) { return "already" }
    _ = target.activate(options: [])
    if waitUntil(wait, step: 20_000, { isActiveNow(target) }) { return "activate" }
    if Interrupts.shared.caught != 0 { return nil }
    _ = target.activate(options: ignoringOtherApps)
    if waitUntil(wait, step: 20_000, { isActiveNow(target) }) { return "activate-ignoring-others" }
    if Interrupts.shared.caught != 0 { return nil }
    _ = AXUIElementSetAttributeValue(AXUIElementCreateApplication(target.processIdentifier), kAXFrontmostAttribute as CFString, kCFBooleanTrue)
    if waitUntil(wait, step: 20_000, { isActiveNow(target) }) { return "ax-frontmost" }
    return nil
}

/// What give-back does, pure (the self-test checks it), from the front app's pid at that moment:
/// Desktop still in front → hand it back; the app from before already in front → nothing; any
/// other app → the user moved there while Desktop was active, so leave them where they are.
func giveBackPlan(frontPid: pid_t?, claudePid: pid_t, prevPid: pid_t) -> String {
    guard let f = frontPid, f != claudePid else { return "give-back" }
    return f == prevPid ? "already" : "skipped-user-moved"
}

/// Desktop as the active app, from `activate()` until `giveBack()`, which runs on every exit path.
final class Activation {
    let claude: NSRunningApplication
    let prev: NSRunningApplication
    let prevID: String
    let unhide: Bool
    var asked: Date?
    /// Desktop was unhidden for the paste (before activating): give-back hides it again.
    var unhid = false
    var how = "-"
    var summary = "not-activated"
    var done = false

    init(claude: NSRunningApplication, prev: NSRunningApplication, unhide: Bool) {
        self.claude = claude
        self.prev = prev
        self.prevID = appID(prev)
        self.unhide = unhide
        activationG = self
    }

    func activate() -> Bool {
        asked = Date()
        let r = activateApp(claude)
        how = r ?? "failed"
        return r != nil
    }

    /// Hands activation back to the app that was frontmost before, but only if Desktop is still
    /// in front: if the user moved to another app meanwhile, they are left there. Hides Desktop
    /// again first if it was hidden. Safe to call twice: later calls return the first summary.
    func giveBack() -> String {
        if done { return summary }
        done = true
        activationG = nil
        guard asked != nil || unhid else { return summary }
        let front = frontApp()
        let plan = giveBackPlan(frontPid: front?.processIdentifier, claudePid: claude.processIdentifier, prevPid: prev.processIdentifier)
        var rehide = "n/a"
        if unhide && !hiddenNow(claude) {
            // Hiding the active app hands activation to the next app, usually the one before it.
            let ok = claude.hide()
            rehide = waitUntil(1.5, step: 20_000, { hiddenNow(self.claude) }) ? "ok" : "failed(hide=\(ok))"
        }
        var back = plan
        if plan == "skipped-user-moved" {
            back = "skipped-user-moved(\(front.map(appID) ?? "?"))"
        } else if !prev.isTerminated && !isActiveNow(prev) {
            back = activateApp(prev, wait: 0.5) ?? "failed"
        } else {
            back = "already"
        }
        if plan != "skipped-user-moved" { _ = waitUntil(0.5, step: 20_000) { !isActiveNow(self.claude) } }
        let activeMs = asked.map(ms) ?? 0
        let restored = !isActiveNow(claude) && liveFront() == prevID
        let restoredText = plan == "skipped-user-moved" ? "skipped" : "\(restored)"
        summary = "activate-how=\(how) active-check=\(activeNow(claude).source) active-ms=\(activeMs) give-back=\(back) front-restored=\(restoredText)(\(liveFront())) rehide=\(rehide)"
        if !restored && plan != "skipped-user-moved" { out("ACTIVATION NOT HANDED BACK (\(summary)): click the app you were in yourself") }
        return summary
    }
}

var activationG: Activation?

/// Read-only: where Desktop's keyboard focus is, against the probe composer. No values or text.
func cmdFocusInfo() {
    requireTrusted()
    let (claude, app) = requireClaude()
    let s = screen(app, cfg.o)
    let f = attr(app, kAXFocusedUIElementAttribute).map { $0 as! AXUIElement }
    let fw = attr(app, kAXFocusedWindowAttribute).map { $0 as! AXUIElement }
    let main = s.tree.window
    out("Desktop: active=\(isActiveNow(claude)) hidden=\(hiddenNow(claude)) frontmost=\(liveFront())")
    out("app focused element: \(focusLabel(f))")
    out("focused window: \(fw == nil ? "none" : (main.map { CFEqual(fw!, $0) } ?? false) ? "the main window" : "another window") \(focusLabel(fw))")
    if let p = s.sessionProblem { out("session on screen: NOT the probe (\(p))") }
    guard let box = s.messageBoxes.first?.el else { out("RESULT focus-info composer=none \(s.messageBoxes.count) message boxes"); return }
    out("composer: \(focusLabel(box)) AXFocused=\(flag(box, kAXFocusedAttribute).map(String.init) ?? "unreadable") message-boxes=\(s.messageBoxes.count)")
    let c = checkFocus(app, box: box, window: main, tree: s.tree)
    out("RESULT focus-info \(c.detail) verdict=\(c.ok ? "would-paste" : "would-refuse") mode=\(c.mode)")
}

func cmdFrame() {
    requireTrusted()
    let (claude, app) = requireClaude()
    let (window, count) = mainWindow(app)
    let screens = screensAX()
    out("screens: \(screens.count) \(screens.map { rect($0) }.joined(separator: "; "))")
    guard let window else { out("RESULT frame window=none windows=\(count)"); return }
    let f = frameOf(window)
    var saved = "none"
    if let p = statePath("window.json"), let d = FileManager.default.contents(atPath: p), let s = try? JSONDecoder().decode(SavedWindow.self, from: d) {
        saved = "\(rect(s.frame)) minimized=\(s.minimized) hidden=\(s.hidden) matches-now=\(sameFrame(f, s.frame) && isMinimized(window) == s.minimized && hiddenNow(claude) == s.hidden)"
        out("a run left a saved window state: \(saved). `rpl7 ax recover` puts it back")
    }
    out("RESULT frame windows=\(count) frame=\(rect(f).replacingOccurrences(of: " ", with: "_")) minimized=\(isMinimized(window)) hidden=\(hiddenNow(claude)) visible-area=\(visibleArea(f, screens)) frontmost=\(liveFront()) saved-state=\(saved == "none" ? "none" : "present")")
}

func cmdRestoreSend() {
    requireTrusted()
    let text = cfg.o.positional.first ?? ""
    guard cfg.dry || !text.isEmpty else { fail("usage: restore-send TEXT --variant plain|before|after|hidden [--corner sliver|far] (or --dry, no text)") }
    let method = cfg.methodSet ? cfg.o.method : (cfg.variant == "hidden" ? "selectedtext" : "value")
    if fileExists(statePath("window.json")) { fail("a run left a saved window state: run `rpl7 ax recover` first") }
    let (claude, app) = requireClaude()
    let frontBefore = liveFront()
    var fronts = [frontBefore]
    let first: Screen
    if cfg.dry {
        first = screen(app, cfg.o)
        if let p = first.sessionProblem { refuse("first-gate", "not the probe session: \(p)") }
    } else {
        first = gate(app, cfg.o, stage: "first-gate", empty: true)
    }
    let window = requireMinimized(first.tree.window, "first-gate")
    var box = first.messageBoxes.first?.el
    let hiddenBefore = hiddenNow(claude)
    out("gate: PASS (\(first.evidence)); minimized=true hidden=\(hiddenBefore) variant=\(cfg.variant) corner=\(cfg.corner) method=\(method)\(cfg.dry ? " DRY: nothing is typed" : "")")
    let what = cfg.dry ? "restore Desktop's minimized window (\(cfg.variant)), then put it back, typing nothing"
        : "restore Desktop's minimized window (\(cfg.variant)), type \(quote(text)) into the session on screen (\(cfg.o.title)), press Send, then put the window back"
    guard confirm(cfg.o, "\(what.prefix(1).uppercased() + what.dropFirst())?") else { out("RESULT restore-send cancelled"); exit(1) }
    let start = Date()
    let since = start.timeIntervalSince1970
    if !cfg.dry, let b = box { _ = gate(app, cfg.o, stage: "after-confirm", box: b, empty: true) }
    holdSignals()
    let screens = screensAX()
    guard let dance = Dance.begin(window: window, claude: claude, variant: cfg.variant, corner: cfg.corner, order: cfg.order) else {
        refuse("save-state", "could not read the window's frame or write the state file: nothing moved")
    }
    out("saved the window: \(rect(dance.saved.frame)) minimized=\(dance.saved.minimized) hidden=\(dance.saved.hidden)")
    let sampler = Sampler()
    sampler.begin(window, claude)
    let t = Date()
    if let p = dance.open(screens) { refuse("restore", p) }
    let restoredMs = ms(t)
    fronts.append(liveFront())
    out("restored after \(restoredMs) ms: \(dance.notes.joined(separator: " "))")
    var result: [String] = []
    var readyMs = 0
    var repinned = false
    if var b = box {
        let (_, re) = freshGate(app, box: &b, needIdle: !cfg.dry, needEmpty: !cfg.dry, from: t)
        box = b
        repinned = re
        readyMs = ms(t)
        out("gate passed on the fresh tree after \(readyMs) ms\(repinned ? " (message box re-pinned)" : "")")
        fronts.append(liveFront())
        if !cfg.dry {
            let focusFirst = cfg.o.focus ?? true
            if focusFirst {
                let fc = focusComposer(b)
                out("focus: set=\(fc.set) caret-to-end=\(fc.range) focused-after=\(fc.focused)")
                result += ["focus-set=\(fc.set)", "focused-after=\(fc.focused)"]
                _ = gate(app, cfg.o, stage: "after-focus", box: b, empty: true)
            }
            fronts.append(liveFront())
            result += typeAndSend(app, claude, box: b, text: text, method: method, since: since, start: start, waitSend: true, image: false)
        }
    } else {
        usleep(800_000)
    }
    fronts.append(liveFront())
    let closed = dance.close()
    let e = exposure(sampler.end(), screens)
    fronts.append(liveFront())
    let changed = fronts.contains { $0 != frontBefore }
    out("RESULT restore-send variant=\(cfg.variant) corner=\(cfg.corner) order=\(cfg.order) dry=\(cfg.dry) method=\(method) \(result.joined(separator: " ")) \(dance.notes.joined(separator: " ")) window-restored-ms=\(restoredMs) gate-ready-ms=\(readyMs) box-repinned=\(repinned) visible-ms=\(e.visibleMs) first-visible-ms=\(e.firstVisibleMs.map(String.init) ?? "-") max-visible-area=\(e.maxArea) window-area=\(e.windowArea) \(closed.summary) frontmost-before=\(frontBefore) frontmost-after=\(liveFront()) front-changed-during=\(changed) total-ms=\(ms(start))")
    exit(closed.ok ? 0 : 5)
}

func cmdAttachments() {
    requireTrusted()
    let (_, app) = requireClaude()
    let s = screen(app, cfg.o)
    if let p = s.screenProblem { refuse("gate", p) }
    let up = cfg.scopeUp ?? loadBaseline()?.up ?? 4
    let scope = composerScope(s, up: up)
    let sigs = scope.compactMap(signature)
    out("composer scope (\(up) levels up): \(scope.count) elements, \(sigs.count) with a role that could be an attachment")
    if cfg.baseline {
        if let p = draftProblem(s.messageBoxes[0].el) ?? emptyComposerProblem(s) { refuse("gate", p) }
        guard let path = statePath("attach-baseline.json"), let d = try? JSONEncoder().encode(AttachBaseline(up: up, signatures: sigs)), writePrivate(path, d) else {
            fail("could not write the baseline")
        }
        for x in sigs { out("  baseline: \(x)") }
        out("RESULT attachments baseline=recorded up=\(up) elements=\(sigs.count)")
        return
    }
    guard let b = loadBaseline() else { fail("no baseline: run `rpl7 ax attachments --baseline` with an empty composer first") }
    let scopeNow = composerScope(s, up: b.up).compactMap(signature)
    let new = extras(scopeNow, b.signatures)
    let gone = extras(b.signatures, scopeNow)
    for x in new { out("  new since the baseline: \(x)") }
    for x in gone { out("  gone since the baseline: \(x)") }
    for n in composerScope(s, up: b.up) where n.role == "AXImage" { out("  image element: \(describe(n)) label=\(quote(n.label))") }
    out("RESULT attachments new=\(new.count) gone=\(gone.count) up=\(b.up) scope=\(scopeNow.count) baseline=\(b.signatures.count) composer-empty=\(composerEmpty(boxValue(s.messageBoxes[0].el))) sends-enabled=\(enabledSends(s).count)")
}

func cmdSendImage() {
    requireTrusted()
    guard let name = cfg.o.positional.first else {
        fail("usage: send-image NAME [TEXT] --via menu|postpid [--restore VARIANT] [--activate plain|offscreen [--allow-unhide]]")
    }
    let png = imagePath(name)
    expectedImageG = name
    let text = cfg.o.positional.count > 1 ? cfg.o.positional[1] : ""
    if fileExists(statePath("pasteboard.plist")) { fail("a saved pasteboard is waiting: run `rpl7 pb-restore` first") }
    if fileExists(statePath("window.json")) { fail("a run left a saved window state: run `rpl7 ax recover` first") }
    let baseline = requireBaseline()
    let (claude, app) = requireClaude()
    let frontBefore = liveFront()
    var fronts = [frontBefore]
    let first = gate(app, cfg.o, stage: "first-gate", empty: true)
    var box = first.messageBoxes[0].el
    let pre = newInComposer(first, baseline)
    if !pre.isEmpty { refuse("first-gate", "the composer may already hold an attachment (\(pre.count) new elements since the baseline: \(pre.prefix(3).joined(separator: ", ")))") }
    let window = first.tree.window
    let minimizedBefore = window.map(isMinimized) ?? false
    let hiddenBefore = hiddenNow(claude)
    let restoring = cfg.restore != nil && minimizedBefore
    // With --activate the text goes in while Desktop is active and shown, so AXValue serves.
    let method = cfg.methodSet ? cfg.o.method : (cfg.activate == nil && (hiddenBefore || cfg.restore == "hidden") ? "selectedtext" : "value")
    // --activate: checked before anything changes.
    var prevApp: NSRunningApplication?
    if let mode = cfg.activate {
        if let p = activateProblem(mode: mode, allowUnhide: cfg.allowUnhide, minimized: minimizedBefore, restore: restoring ? cfg.restore : nil, hidden: hiddenBefore) {
            refuse("activate", p)
        }
        guard window != nil else { refuse("activate", "Claude has no window") }
        if !isActiveNow(claude) {
            guard let f = frontApp(), f.processIdentifier != claude.processIdentifier else {
                refuse("activate", "cannot tell which app is frontmost, so activation could not be handed back")
            }
            prevApp = f
        }
    }
    let activateWhat = cfg.activate.map { m in
        isActiveNow(claude) ? " (Desktop is already the active app: --activate changes nothing)"
            : ", making Desktop the active app for the paste only (\(m)\(m == "offscreen" ? ", the window moved to the screen's corner" : ""); do not type until it is done)"
    } ?? ""
    let scopeFirst = composerScope(first, up: baseline.up).compactMap(signature)
    out("baseline: scope=\(scopeFirst.count) baseline=\(baseline.signatures.count) gone-since-baseline=\(extras(baseline.signatures, scopeFirst).count) sends-enabled=\(enabledSends(first).count)")
    out("gate: PASS (\(first.evidence)); minimized=\(minimizedBefore) hidden=\(hiddenBefore) via=\(cfg.via) restore=\(cfg.restore ?? "no") activate=\(cfg.activate ?? "no") method=\(method)")
    guard confirm(cfg.o, "Put rpl7-\(name).png on your pasteboard (saved first, put back after), paste it into the session on screen (\(cfg.o.title)) via \(cfg.via)\(activateWhat)\(text.isEmpty ? "" : ", type \(quote(text))") and press Send?") else {
        out("RESULT send-image cancelled"); exit(1)
    }
    let start = Date()
    let since = start.timeIntervalSince1970
    _ = gate(app, cfg.o, stage: "after-confirm", box: box, empty: true)
    holdSignals()
    if prevApp != nil { Interrupts.shared.watch() }
    let screens = screensAX()
    var dance: Dance?
    var sampler: Sampler?
    var danceNotes = "no-restore"
    if restoring, let window {
        guard let d = Dance.begin(window: window, claude: claude, variant: cfg.restore!, corner: cfg.corner, order: cfg.order) else {
            refuse("save-state", "could not read the window's frame or write the state file: nothing moved")
        }
        dance = d
        let sm = Sampler()
        sm.begin(window, claude)
        sampler = sm
        let t = Date()
        if let p = d.open(screens) { refuse("restore", p) }
        _ = freshGate(app, box: &box, needIdle: true, needEmpty: true, from: t)
        danceNotes = d.notes.joined(separator: " ")
        out("restored (\(cfg.restore!)) and gated after \(ms(t)) ms")
    }
    fronts.append(liveFront())
    // Both routes paste into whatever has Desktop's keyboard focus (Edit > Paste acts on the focused
    // element too), so the focus must be the probe composer, before the pasteboard is touched and
    // again right before the paste. With --activate, the paste waits for the stricter app-focus
    // after activating, so a background read that fails here is only reported.
    let fc = focusComposer(box)
    let fcheck = checkFocus(app, box: box, window: window, tree: first.tree)
    out("focus: set=\(fc.set) caret-to-end=\(fc.range) focused-after=\(fc.focused) \(fcheck.detail) check=\(fcheck.mode)")
    if !fcheck.ok && prevApp == nil { refuse("focus", "Desktop's keyboard focus is not in the probe composer (\(fcheck.detail), \(fcheck.mode)): a paste would go elsewhere; `rpl7 ax focus-info` shows where it is") }
    let s1 = gate(app, cfg.o, stage: "before-paste", box: box, empty: true)
    let pre2 = newInComposer(s1, baseline)
    if !pre2.isEmpty { refuse("before-paste", "something new showed in the composer before the paste (\(pre2.prefix(3).joined(separator: ", ")))") }
    // The pasteboard: saved to a private file, then the image. Put back on every exit path.
    let (meta, pbProblem) = pbSaveSet(png)
    guard let meta else { refuse("pasteboard", pbProblem ?? "?") }
    out("pasteboard saved (\(meta.items) items, \(meta.types) types) and the image put on it")
    var fcheck2 = checkFocus(app, box: box, window: window, tree: s1.tree)
    if !fcheck2.ok && prevApp == nil { refuse("focus", "Desktop's keyboard focus left the probe composer before the paste (\(fcheck2.detail), \(fcheck2.mode))") }
    // --activate: park the window (offscreen), activate, wait for app-focus in the composer.
    var act: Activation?
    var park: Dance?
    var activeNotes: [String] = []
    if let prev = prevApp, let window {
        if sampler == nil {
            let sm = Sampler()
            sm.begin(window, claude)
            sampler = sm
        }
        if cfg.activate == "offscreen" && !restoring {
            guard let d = Dance.begin(window: window, claude: claude, variant: "park", corner: cfg.corner, order: cfg.order) else {
                refuse("save-state", "could not read the window's frame or write the state file: nothing moved")
            }
            park = d
            _ = d.open(screens)
            out("parked: \(d.notes.joined(separator: " "))")
        }
        stopIfInterrupted("activate")
        // The app in front now, in case the user moved since the confirmation: it gets activation back.
        let prevNow = frontApp().flatMap { $0.processIdentifier == claude.processIdentifier ? nil : $0 } ?? prev
        let a = Activation(claude: claude, prev: prevNow, unhide: hiddenBefore || cfg.restore == "hidden")
        if prevNow.processIdentifier != prev.processIdentifier { activeNotes.append("front-app-changed-before-activation=\(appID(prevNow))") }
        act = a
        if hiddenNow(claude) {
            // Hidden (--allow-unhide): unhide without activating, keep the window parked while it
            // comes back, then activate. Give-back hides it again.
            let parked = visibleArea(frameOf(window), screens)
            a.unhid = true
            var how = "ax-hidden-false"
            if AXUIElementSetAttributeValue(app, "AXHidden" as CFString, kCFBooleanFalse) != .success {
                how = "unhide(\(claude.unhide()))"
            }
            let unhidden = waitUntil(1, step: 20_000) { !hiddenNow(claude) }
            var maxSeen = visibleArea(frameOf(window), screens)
            var reparks = 0
            if cfg.activate == "offscreen" {
                let target = offscreenOrigin(cfg.corner, screens)
                let t = Date()
                while Date().timeIntervalSince(t) < 0.5 {
                    let area = visibleArea(frameOf(window), screens)
                    maxSeen = max(maxSeen, area)
                    if area > max(parked, 0) + 4 { _ = setPoint(window, target); reparks += 1 }
                    pumpRunLoop(0.02)
                }
            }
            activeNotes += ["unhide=\(how)", "unhidden=\(unhidden)", "visible-area-unhidden=\(maxSeen)", "reparks=\(reparks)",
                            "visible-area-reparked=\(visibleArea(frameOf(window), screens))"]
            out("unhidden (\(how), \(unhidden)) before activating: \(activeNotes.joined(separator: " "))")
            stopIfInterrupted("unhide")
        }
        guard a.activate() else {
            stopIfInterrupted("activate")
            refuse("activate", "Desktop did not become the active app (tried activate, ignoring other apps, AXFrontmost)")
        }
        out("Desktop active (\(a.how), checked by \(activeNow(claude).source)) after \(ms(a.asked!)) ms, front app \(liveFront())")
        let t = Date()
        var refocused = false
        let focused = waitUntil(2, step: 50_000) {
            if Interrupts.shared.caught != 0 { return true }
            fcheck2 = checkFocus(app, box: box, window: window, tree: s1.tree)
            if fcheck2.mode == "app-focus" && isActiveNow(claude) { return true }
            if !refocused && Date().timeIntervalSince(t) > 0.6 { _ = focusComposer(box); refocused = true }
            return false
        }
        stopIfInterrupted("activate")
        activeNotes += ["refocused=\(refocused)", "visible-area-active=\(visibleArea(frameOf(window), screens))"]
        if !focused || !isActiveNow(claude) {
            refuse("focus", "after activating, Desktop's focused element is not the probe composer within 2 s (\(fcheck2.detail), \(fcheck2.mode), active=\(isActiveNow(claude))): a paste would go elsewhere")
        }
        out("app-focus in the composer after \(ms(t)) ms (\(fcheck2.detail))")
    }
    var pasteResult = "?"
    var menuDetails = "-"
    if cfg.via == "menu" {
        let (item, details) = menuItem(app, menu: "Edit", item: "Paste")
        menuDetails = details
        guard let item else { refuse("menu", details) }
        out("Edit > Paste: \(details)")
        pasteResult = axError(AXUIElementPerformAction(item, kAXPressAction as CFString))
    } else {
        postKey(claude.processIdentifier, 9, .maskCommand) // Cmd+V, to Desktop's process only
        pasteResult = "posted"
    }
    typedNotSent = true
    pasteAttemptedG = true
    attachmentExpectedG = true
    leftInBoxIfTyped = "unknown-paste-attempted"
    leftInBoxNote = leftoverLine
    let pasted = Date()
    out("paste via \(cfg.via): \(pasteResult) after \(ms(start)) ms")
    fronts.append(liveFront())
    // A fresh tree and composer on every poll, on a background thread. With --activate, activation
    // is handed back at a fixed deadline, even mid-poll: 1.5 s after asking for it, but never less
    // than 1 s after the paste. The polls go on after give-back until 5 s after the paste, and an
    // attachment seen only then is refused (attached-late): its text can no longer go in while
    // Desktop is active.
    let watch = AttachWatch(app: app, baseline: baseline, before: s1, box: box, window: window, screens: screens, start: start)
    watch.start(until: pasted.addingTimeInterval(5))
    let activeDeadline = act.map { max($0.asked!.addingTimeInterval(1.5), pasted.addingTimeInterval(1)) }
    let inTime = watch.join(by: activeDeadline ?? .distantFuture) && watch.attachedMs != nil
    stopIfInterrupted("after-paste")
    if inTime { box = watch.box }
    // --activate: the text goes in now, while Desktop's tree is live, and must read back.
    var typed: [String]?
    var live: TypedLive?
    if act != nil {
        typed = []
        if inTime, let s = watch.seen, !text.isEmpty {
            live = typeLive(app, s, box: box, text: text, method: method, start: start, deadline: activeDeadline!)
        }
    }
    // Activation back at once; then the parked frame.
    var activation = "no"
    var parkClosed = "n/a"
    if let a = act {
        activation = a.giveBack()
        out("activation: \(activation)")
        if let d = park { parkClosed = d.close().summary; out("window: \(parkClosed)") }
    }
    var textMissing = false
    if var l = live {
        let r = l.finish()
        typed = r.fields
        textMissing = !r.ok
    }
    if !inTime {
        _ = watch.join(by: .distantFuture)
        stopIfInterrupted("after-paste")
        box = watch.box
    }
    let attachedMs = watch.attachedMs
    out("composer after the paste: \(watch.newNow.isEmpty ? "nothing new in the AX tree" : watch.newNow.prefix(4).joined(separator: ", ")) \(watch.fields.joined(separator: " ")) attached-ms=\(attachedMs.map(String.init) ?? "-")")
    usleep(400_000)
    let pbBack = pbRestore()
    out("pasteboard: \(pbBack)")
    if act != nil && !inTime && attachedMs != nil {
        refuse("attached-late", "the attachment showed \(attachedMs!) ms in (\(watch.sign)), after Desktop was given back: its text could not go in while Desktop was active, so Send is not pressed")
    }
    // While Desktop was active its window was shown; a restored window is shown too.
    let shown = act != nil || windowShownNow(claude, window)
    if attachedMs == nil && shown {
        refuse("after-paste", "no attachment seen in the composer within 5 s of the paste (\(watch.reads) fresh reads, last: \(watch.lastBoxes) message boxes, \(watch.lastScope) elements around the composer, \(watch.lastSends) enabled Send buttons); the paste may still have landed")
    }
    if attachedMs == nil { out("no attachment visible, but the window is not shown and its tree may be stale: going on; the hook and transcript decide") }
    if textMissing {
        refuse("text", "the text did not read back in the composer while Desktop was active (\((typed ?? []).joined(separator: " "))): Send not pressed, so the image does not go out without its text")
    }
    fronts.append(liveFront())
    let sent = typeAndSend(app, claude, box: box, text: text, method: method, since: since, start: start, waitSend: restoring || act != nil, image: true, typed: typed)
    var closed = parkClosed
    if let d = dance { closed = d.close().summary }
    let ex = exposure(sampler?.end() ?? [], screens)
    fronts.append(liveFront())
    // With --activate the front app changes on purpose; front-restored says whether it came back.
    let changed = fronts.contains { $0 != frontBefore }
    out("RESULT send-image image=rpl7-\(name).png via=\(cfg.via) restore=\(cfg.restore ?? "no") activate=\(cfg.activate ?? "no") minimized-before=\(minimizedBefore) hidden-before=\(hiddenBefore) focus-set=\(fc.set) focused-after=\(fc.focused) focus-check-before=\(fcheck.mode) focus-check=\(fcheck2.mode) menu=\(quote(menuDetails, 80)) paste=\(pasteResult) attached-in-ax=\(attachedMs != nil) attached-ms=\(attachedMs.map(String.init) ?? "-") \(watch.fields.joined(separator: " ")) \(activation == "no" ? "" : "\(activation) \(activeNotes.joined(separator: " ")) ")pasteboard=\(quote(pbBack, 400)) \(sent.joined(separator: " ")) \(danceNotes)\(park.map { " " + $0.notes.joined(separator: " ") } ?? "") visible-ms=\(ex.visibleMs) max-visible-area=\(ex.maxArea) window=\(quote(closed, 120)) hidden-after=\(hiddenNow(claude)) frontmost-before=\(frontBefore) frontmost-after=\(liveFront()) front-changed-during=\(changed) total-ms=\(ms(start))")
}

func cmdAttachPanel() {
    requireTrusted()
    guard let wanted = cfg.o.positional.first, !wanted.isEmpty else { fail("usage: attach-panel LABEL [TEXT] [--path NAME]") }
    let text = cfg.o.positional.count > 1 ? cfg.o.positional[1] : ""
    let file = cfg.path.map(imagePath)
    expectedImageG = cfg.path
    for re in [permissionPattern, questionPattern, sendPattern, stopPattern] where matches(re, wanted) {
        fail("refusing: \(quote(wanted)) is not an attach button")
    }
    let baseline = requireBaseline()
    let (claude, app) = requireClaude()
    let pid = claude.processIdentifier
    let frontBefore = liveFront()
    func find(_ s: Screen, _ stage: String) -> Node {
        let found = s.buttons.filter { $0.trimmed == wanted }
        guard found.count == 1 else { refuse(stage, "\(found.count) buttons labelled \(quote(wanted)) outside the sidebar (want exactly 1)") }
        if found[0].inDialog { refuse(stage, "the button is inside a dialog") }
        if !s.inWantedArea(found[0]) { refuse(stage, "the button is not in the \(cfg.o.title) session's web area") }
        return found[0]
    }
    let first = gate(app, cfg.o, stage: "first-gate", empty: true)
    let box = first.messageBoxes[0].el
    let pre = newInComposer(first, baseline)
    if !pre.isEmpty { refuse("first-gate", "the composer may already hold an attachment (\(pre.prefix(3).joined(separator: ", ")))") }
    let button = find(first, "first-gate")
    out("gate: PASS (\(first.evidence)); button: \(buttonDetails(button))")
    let q = file == nil ? "Press \(quote(wanted)) in the session on screen (\(cfg.o.title)), report the file panel and cancel it?"
        : "Press \(quote(wanted)), pick \((file! as NSString).lastPathComponent) in the file panel\(text.isEmpty ? "" : ", type \(quote(text))") and press Send?"
    guard confirm(cfg.o, q) else { out("RESULT attach-panel cancelled"); exit(1) }
    let start = Date()
    let since = start.timeIntervalSince1970
    let again = gate(app, cfg.o, stage: "before-press", box: box, empty: true)
    guard CFEqual(find(again, "before-press").el, button.el) else { refuse("before-press", "the button is not the same element as at the first gate") }
    holdSignals()
    let main = again.tree.window
    let before = appWindows(app)
    let r = AXUIElementPerformAction(button.el, kAXPressAction as CFString)
    out("AXPress \(quote(wanted)): \(axError(r))")
    attachmentExpectedG = true // a file the panel opens attaches: Send enabled with no text is expected now
    var panel: AXUIElement?
    _ = waitUntil(4, step: 100_000) {
        if let s = sheetsOf(main).first { panel = s; return true }
        if let w = appWindows(app).first(where: { w in !before.contains { CFEqual($0, w) } }) { panel = w; return true }
        return false
    }
    let frontAfterPress = liveFront()
    guard let panel else {
        out("RESULT attach-panel panel=none front-before=\(frontBefore) front-after=\(frontAfterPress) note=\(quote("no sheet or new window in Desktop within 4 s; a panel run by another process is not read"))")
        return
    }
    panelG = (panel, app, main, pid)
    let role = str(panel, kAXRoleAttribute) ?? "?"
    let sub = str(panel, kAXSubroleAttribute) ?? ""
    let title = str(panel, kAXTitleAttribute) ?? ""
    let nodes = subtree(panel)
    let buttons = nodes.filter { str($0, kAXRoleAttribute) == "AXButton" }.map { label($0) }.filter { !$0.isEmpty }
    let fields = nodes.filter { ["AXTextField", "AXComboBox", "AXSearchField"].contains(str($0, kAXRoleAttribute) ?? "") }
    out("panel: role=\(role) subrole=\(sub) title=\(["Open", "Choose", ""].contains(title) ? quote(title) : "«\(title.count) chars»") elements=\(nodes.count) focused=\(panelFocused(panel, app))")
    out("panel buttons: \(buttons.prefix(12).map { quote($0, 30) }.joined(separator: ", "))")
    for f in fields { out("panel field: role=\(str(f, kAXRoleAttribute) ?? "?") value-settable=\(settable(f, kAXValueAttribute)) placeholder=\(quote(str(f, "AXPlaceholderValue") ?? ""))") }
    var steps: [String] = []
    var opened = false
    if let file {
        if panelFocused(panel, app) {
            postKey(pid, 5, [.maskCommand, .maskShift]) // Cmd+Shift+G: "Go to folder"
            var field: AXUIElement?
            _ = waitUntil(3, step: 100_000) {
                guard let f = attr(app, kAXFocusedUIElementAttribute) else { return false }
                let e = f as! AXUIElement
                let role = str(e, kAXRoleAttribute) ?? ""
                guard ["AXTextField", "AXComboBox"].contains(role), !CFEqual(e, box), settable(e, kAXValueAttribute) else { return false }
                let win = attr(e, kAXWindowAttribute).map { $0 as! AXUIElement }
                guard isInside(e, panel) || (win.map { w in main.map { !CFEqual(w, $0) } ?? true } ?? false) else { return false }
                field = e
                return true
            }
            steps.append("go-to-field=\(field != nil)")
            if let field {
                steps.append("path-set=\(axError(AXUIElementSetAttributeValue(field, kAXValueAttribute as CFString, file as CFString)))")
                usleep(300_000)
                if let f = attr(app, kAXFocusedUIElementAttribute), CFEqual(f as! AXUIElement, field) {
                    postKey(pid, 36) // Return: go to the file
                    steps.append("return=posted")
                    usleep(1_200_000)
                    if let open = panelButton(panel, ["Open", "Choose", "Upload"]), flag(open, kAXEnabledAttribute) ?? false {
                        steps.append("open=\(axError(AXUIElementPerformAction(open, kAXPressAction as CFString)))")
                        opened = waitUntil(3) { !panelIsOpen(panel, app, main) }
                    } else if !panelIsOpen(panel, app, main) {
                        opened = true
                        steps.append("closed-by-return")
                    } else {
                        steps.append("open=not-enabled")
                    }
                } else {
                    steps.append("return=not-posted-focus-moved")
                }
            }
        } else {
            steps.append("panel-not-focused: no keys posted")
        }
    }
    if opened { panelG = nil }
    let closing = opened ? "opened-the-file" : closePanel()
    out("panel: \(steps.joined(separator: " ")) end=\(closing)")
    var sent: [String] = []
    if opened {
        typedNotSent = true
        var attached = false
        _ = waitUntil(5, step: 150_000) { attached = !newInComposer(screen(app, cfg.o), baseline).isEmpty; return attached }
        out("composer after the panel: attachment \(attached ? "shown" : "not seen in the AX tree")")
        let method = cfg.methodSet ? cfg.o.method : "value"
        sent = ["attached-in-ax=\(attached)"] + typeAndSend(app, claude, box: box, text: text, method: method, since: since, start: start, waitSend: true, image: true)
    }
    out("RESULT attach-panel label=\(quote(wanted)) panel=\(role)/\(sub.isEmpty ? "-" : sub) panel-focused=\(panelFocused(panel, app) || opened) buttons=\(buttons.count) fields=\(fields.count) path=\(file != nil) \(steps.joined(separator: " ")) panel-end=\(closing) \(sent.joined(separator: " ")) front-before=\(frontBefore) front-after-press=\(frontAfterPress) front-after=\(liveFront()) total-ms=\(ms(start))")
}

func cmdPB() {
    switch cfg.o.command {
    case "pb-info":
        let pb = NSPasteboard.general
        let items = pb.pasteboardItems ?? []
        let types = Set(items.flatMap { $0.types.map { $0.rawValue } }).sorted()
        out("RESULT pb-info items=\(items.count) types=\(types.count) change-count=\(pb.changeCount) holds-png=\(types.contains("public.png")) saved-waiting=\(fileExists(statePath("pasteboard.plist")))")
        out("types: \(types.joined(separator: ", "))")
    case "pb-save-set":
        holdSignals()
        guard let png = cfg.o.positional.first else { fail("usage: pb-save-set PNG") }
        let (meta, problem) = pbSaveSet(png)
        guard let meta else { fail("refused: \(problem ?? "?")", code: 1) }
        pbPendingG = false // the caller restores it (pb-restore), after the push
        out("RESULT pb-save-set change-count=\(meta.changeAfterSet) sha=\(meta.imageSHA) saved-items=\(meta.items) saved-types=\(meta.types)")
    case "pb-restore":
        holdSignals()
        let r = pbRestore(force: cfg.pbForce, discard: cfg.pbDiscard)
        out("RESULT pb-restore \(r)")
        exit(r.hasPrefix("restored:") || r.hasPrefix("discarded:") || r == "nothing saved" ? 0 : 1)
    case "pb-check":
        guard cfg.o.positional.count == 2, let n = Int(cfg.o.positional[1]) else { fail("usage: pb-check SHA COUNT") }
        let r = pbCheck(cfg.o.positional[0], n)
        out("RESULT pb-check \(r)")
        exit(r == "ok" ? 0 : 1)
    default: break
    }
}

func cmdRecover() {
    holdSignals()
    var did = false
    if fileExists(statePath("pasteboard.plist")) { out("pasteboard: \(pbRestore())"); did = true }
    if let p = statePath("window.json"), let d = FileManager.default.contents(atPath: p), let saved = try? JSONDecoder().decode(SavedWindow.self, from: d) {
        requireTrusted()
        guard let claude = claudeApp(), claude.processIdentifier == saved.pid else {
            out("the saved window state is for a Desktop process that is gone: nothing to put back; deleting it")
            removeFile(p)
            out("RESULT recover window=gone")
            return
        }
        let app = appElement(claude)
        guard let w = mainWindow(app).0 else { out("RESULT recover window=none"); exit(5) }
        let d = Dance(window: w, claude: claude, variant: "recover", corner: cfg.corner, order: cfg.order, saved: saved)
        let r = d.close()
        out("RESULT recover \(r.summary)")
        exit(r.ok ? 0 : 5)
    }
    out("RESULT recover \(did ? "pasteboard-only" : "nothing to recover")")
}

// MARK: - Self-test (pure parts)

func cmdSelftest7() {
    var failed = 0
    func expect(_ name: String, _ ok: Bool) {
        out("\(ok ? "ok  " : "FAIL") \(name)")
        if !ok { failed += 1 }
    }
    let primary = CGRect(x: 0, y: 0, width: 1440, height: 900)
    let second = CGRect(x: 1440, y: 100, width: 1920, height: 1080)
    expect("AX coordinates: the primary screen keeps its origin", axRect(primary, primaryMaxY: 900) == CGRect(x: 0, y: 0, width: 1440, height: 900))
    expect("AX coordinates: a screen above the primary's bottom gets a negative y", axRect(second, primaryMaxY: 900) == CGRect(x: 1440, y: -280, width: 1920, height: 1080))
    let screens = [axRect(primary, primaryMaxY: 900), axRect(second, primaryMaxY: 900)]
    let win = CGRect(x: 100, y: 100, width: 800, height: 600)
    expect("visible area: a window on the primary screen is all visible", visibleArea(win, screens) == 480_000)
    let sliver = offscreenOrigin("sliver", screens)
    expect("off-screen: sliver is one point inside the screens' bottom-right corner", sliver == CGPoint(x: 3359, y: 899))
    expect("off-screen: a window at the sliver point shows at most one square point", visibleArea(CGRect(origin: sliver, size: win.size), screens) <= 1)
    let far = offscreenOrigin("far", screens)
    expect("off-screen: far is past every screen", visibleArea(CGRect(origin: far, size: win.size), screens) == 0)
    expect("off-screen: no screens still gives a point far away", offscreenOrigin("sliver", []) == CGPoint(x: 30000, y: 30000))
    expect("visible area: unreadable frame is -1", visibleArea(nil, screens) == -1)
    expect("same frame: within a point", sameFrame(win, win.offsetBy(dx: 0.5, dy: -1)))
    expect("same frame: two points off is not", !sameFrame(win, win.offsetBy(dx: 2, dy: 0)))
    expect("same frame: unreadable is not", !sameFrame(nil, win))
    let s1 = Sampler.Sample(ms: 0, frame: win, minimized: true, hidden: false)
    let s2 = Sampler.Sample(ms: 40, frame: win, minimized: false, hidden: false)
    let s3 = Sampler.Sample(ms: 80, frame: CGRect(origin: far, size: win.size), minimized: false, hidden: false)
    let s4 = Sampler.Sample(ms: 120, frame: win, minimized: false, hidden: true)
    let e = exposure([s1, s2, s3, s4], screens)
    expect("exposure: only shown, on-screen samples count", e.visibleMs == 40 && e.firstVisibleMs == 40 && e.maxArea == 480_000)
    expect("exposure: nothing shown is zero", exposure([s1, s3, s4], screens) == Exposure())
    let items: [SavedItem] = [[(.string, Data("a".utf8)), (NSPasteboard.PasteboardType("com.example.x"), Data([0, 1, 2]))], [(.png, Data([9]))]]
    let back = pbEncode(items).flatMap(pbDecode)
    expect("pasteboard: items, types and bytes round-trip", back.map { b in
        b.count == 2 && b[0].count == 2 && b[0][1].0.rawValue == "com.example.x" && b[0][1].1 == Data([0, 1, 2]) && b[1][0].1 == Data([9])
    } ?? false)
    expect("pasteboard: an empty pasteboard round-trips", pbEncode([]).flatMap(pbDecode).map { $0.isEmpty } ?? false)
    expect("pasteboard: garbage does not decode", pbDecode(Data("nope".utf8)) == nil)
    expect("sha256 of abc", sha256hex(Data("abc".utf8)) == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    expect("attachments: only what is new counts", extras(["a", "b", "b", "c"], ["a", "a", "b"]) == ["b", "c"])
    expect("attachments: the same set is nothing new", extras(["x", "y"], ["y", "x"]).isEmpty)
    expect("focus: the composer or inside it passes", focusDecision(relation: "box", composerFocused: false, window: "another", otherFocused: 3).ok
        && focusDecision(relation: "inside-box", composerFocused: false, window: "none", otherFocused: 0).ok)
    expect("focus: no app focus, composer focused, probe window, no other field passes",
        focusDecision(relation: "none", composerFocused: true, window: "none", otherFocused: 0) == (true, "composer-focus")
        && focusDecision(relation: "ancestor-of-box", composerFocused: true, window: "probe-window", otherFocused: 0).ok)
    expect("focus: focus elsewhere refuses", !focusDecision(relation: "elsewhere", composerFocused: true, window: "probe-window", otherFocused: 0).ok)
    expect("focus: composer not focused refuses", !focusDecision(relation: "none", composerFocused: false, window: "none", otherFocused: 0).ok)
    expect("focus: another window refuses", !focusDecision(relation: "ancestor-of-box", composerFocused: true, window: "another", otherFocused: 0).ok)
    expect("focus: a second focused field refuses", !focusDecision(relation: "none", composerFocused: true, window: "none", otherFocused: 1).ok)
    expect("activate: none asked is no problem", activateProblem(mode: nil, allowUnhide: false, minimized: true, restore: nil, hidden: true) == nil)
    expect("activate: shown window, plain or offscreen, goes ahead",
        activateProblem(mode: "plain", allowUnhide: false, minimized: false, restore: nil, hidden: false) == nil
        && activateProblem(mode: "offscreen", allowUnhide: false, minimized: false, restore: nil, hidden: false) == nil)
    expect("activate: minimized without --restore refuses", activateProblem(mode: "plain", allowUnhide: false, minimized: true, restore: nil, hidden: false) != nil)
    expect("activate: offscreen on a minimized window needs before or after",
        activateProblem(mode: "offscreen", allowUnhide: false, minimized: true, restore: "before", hidden: false) == nil
        && activateProblem(mode: "offscreen", allowUnhide: false, minimized: true, restore: "after", hidden: false) == nil
        && activateProblem(mode: "offscreen", allowUnhide: false, minimized: true, restore: "plain", hidden: false) != nil)
    expect("activate: hidden refuses unless --allow-unhide",
        activateProblem(mode: "plain", allowUnhide: false, minimized: false, restore: nil, hidden: true) != nil
        && activateProblem(mode: "offscreen", allowUnhide: true, minimized: false, restore: nil, hidden: true) == nil
        && activateProblem(mode: "plain", allowUnhide: false, minimized: true, restore: "hidden", hidden: false) != nil)
    expect("give-back: Desktop still in front hands it back", giveBackPlan(frontPid: 10, claudePid: 10, prevPid: 20) == "give-back"
        && giveBackPlan(frontPid: nil, claudePid: 10, prevPid: 20) == "give-back")
    expect("give-back: the app from before already in front does nothing", giveBackPlan(frontPid: 20, claudePid: 10, prevPid: 20) == "already")
    expect("give-back: another app in front means the user moved: left alone", giveBackPlan(frontPid: 30, claudePid: 10, prevPid: 20) == "skipped-user-moved")
    expect("attachment sign: Send enabled with no text refuses", attachmentSignProblem(composerText: "", sendsEnabled: 1) != nil
        && attachmentSignProblem(composerText: "\n", sendsEnabled: 1) != nil)
    expect("attachment sign: no enabled Send with no text passes", attachmentSignProblem(composerText: "\n", sendsEnabled: 0) == nil)
    expect("attachment sign: text in the box is the draft check's, not this one", attachmentSignProblem(composerText: "draft", sendsEnabled: 1) == nil)
    let act = parseP7(["send-image", "red", "--title", "nakama-probe", "--activate", "offscreen", "--allow-unhide"])
    expect("options: --activate and --allow-unhide", act.activate == "offscreen" && act.allowUnhide && act.o.positional == ["red"])
    expect("options: no --activate by default", parseP7(["send-image", "red"]).activate == nil)
    expect("menu: exact titles only", titleIs("Paste", "Paste") && !titleIs("Paste and Match Style", "Paste") && !titleIs("paste", "Paste"))
    let saved = SavedWindow(x: 10, y: 20, w: 300, h: 200, minimized: true, hidden: false, pid: 42, t: 1)
    let enc = try? JSONEncoder().encode(saved)
    expect("window state: round-trips", enc.flatMap { try? JSONDecoder().decode(SavedWindow.self, from: $0) } == saved)
    expect("window state: frame", saved.frame == CGRect(x: 10, y: 20, width: 300, height: 200))
    expect("image names: colours only", "green".range(of: "^[a-z]{2,12}$", options: .regularExpression) != nil
        && "../x".range(of: "^[a-z]{2,12}$", options: .regularExpression) == nil)
    let opts = parseP7(["restore-send", "yes", "--variant", "before", "--corner", "far", "--title", "nakama-probe", "--method", "selectedtext"])
    expect("options: Part O flags", opts.variant == "before" && opts.corner == "far" && opts.methodSet && opts.o.positional == ["yes"])
    expect("options: the default method is not set by hand", !parseP7(["frame"]).methodSet)
    out("RESULT selftest failed=\(failed)")
    exit(failed == 0 ? 0 : 1)
}

// MARK: - Dispatch

let argv = Array(CommandLine.arguments.dropFirst())
switch argv.first {
case "selftest": cmdSelftest7()
case "selftest-rpl5": cmdSelftest()
default: break
}
cfg = parseP7(argv)
emptyScreenCheck = emptyComposerProblem
atexit { cleanupAll() }
switch cfg.o.command {
case "check": cmdCheck(cfg.o)
case "dump": cmdDump(cfg.o)
case "locate": cmdLocate(cfg.o)
case "frame": cmdFrame()
case "focus-info": cmdFocusInfo()
case "restore-send": cmdRestoreSend()
case "attachments": cmdAttachments()
case "send-image": cmdSendImage()
case "attach-panel": cmdAttachPanel()
case "pb-info", "pb-save-set", "pb-restore", "pb-check": cmdPB()
case "recover": cmdRecover()
case "ax-off": cmdAXOff(cfg.o)
default: fail("unknown command \(cfg.o.command) (see the header of rpl7-ax.swift)")
}
