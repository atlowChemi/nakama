// RPL-P5 part B: Claude Desktop's Code tab through macOS Accessibility. A throwaway probe helper.
//
// Steps: docs/probes/RPL-P5-reply-as-user.md. Run it through `rpl5probe.py ax …`, which passes the
// probe session's title and `local_…` id; on its own: `swift rpl5-ax.swift COMMAND [ARGS] --title
// nakama-probe --probe-id local_… [--other-title …] [--other-id …] [--out-dir DIR]`.
// Only what macOS ships: Accessibility (AXUIElement), AppKit, CoreGraphics key events, /usr/bin/open.
//
//   check                  Accessibility granted? Claude running? (asks macOS for the grant once)
//   link [probe|other]     open -g claude://code/continue?session=<id>; does Desktop show exactly
//                          that session, and does it come to the front?
//   dump                   the whole AX tree of Claude's windows to a private file in --out-dir
//   locate                 what the gate sees, redacted: session evidence, message box, buttons
//   send-ax TEXT [--method value|selectedtext]
//                          set the message box's text through AX and press Send, without focusing
//   press LABEL            AXPress the button with exactly this label (an end-of-turn next step)
//   send-paste TEXT        focus Desktop, paste, Return, then give the front back
//   ax-off                 turn Electron's manual accessibility back off
//
// Safety. Every command that types or presses runs the gate first and refuses unless all hold:
// the window on screen shows the probe session (its window title is the probe title, or a web
// area's URL holds the probe id; title text alone only with --allow-title-gate), nothing points to
// another session, there is exactly one message box, no permission prompt is open and the session
// is idle. It then asks for a y on stdin (--yes skips that), and send-paste checks the front app
// and the focused element again right before each key event. Text from other sessions (sidebar
// rows, window titles) is never printed by `locate`; `dump` writes everything, to a private file.

import AppKit
import ApplicationServices
import Foundation

let claudeBundleID = "com.anthropic.claudefordesktop"

// MARK: - Options

struct Options {
    var command = ""
    var positional: [String] = []
    var title = "nakama-probe"
    var otherTitle = "nakama-probe-other"
    var probeID: String?
    var otherID: String?
    var outDir: String?
    var method = "value"
    var yes = false
    var allowTitleGate = false
    var maxDepth = 120
}

func parseOptions() -> Options {
    var o = Options()
    var args = Array(CommandLine.arguments.dropFirst())
    guard !args.isEmpty else { fail("usage: rpl5-ax COMMAND [ARGS] (see the header of rpl5-ax.swift)") }
    o.command = args.removeFirst()
    var i = 0
    func value() -> String {
        guard i + 1 < args.count else { fail("\(args[i]) needs a value") }
        i += 1
        return args[i]
    }
    while i < args.count {
        switch args[i] {
        case "--title": o.title = value()
        case "--other-title": o.otherTitle = value()
        case "--probe-id": o.probeID = value()
        case "--other-id": o.otherID = value()
        case "--out-dir": o.outDir = value()
        case "--method": o.method = value()
        case "--max-depth": o.maxDepth = Int(value()) ?? 120
        case "--yes": o.yes = true
        case "--allow-title-gate": o.allowTitleGate = true
        default: o.positional.append(args[i])
        }
        i += 1
    }
    guard o.title.hasPrefix("nakama-probe") else { fail("refusing: --title must be a nakama-probe… title") }
    for id in [o.probeID, o.otherID].compactMap({ $0 }) where !id.hasPrefix("local_") {
        fail("refusing: session ids must be local_… ids")
    }
    return o
}

func fail(_ message: String, code: Int32 = 2) -> Never {
    FileHandle.standardError.write((message + "\n").data(using: .utf8)!)
    exit(code)
}

func out(_ line: String) {
    print(line)
    fflush(stdout)
}

func ms(_ since: Date) -> Int { Int(Date().timeIntervalSince(since) * 1000) }

// MARK: - AX basics

func attr(_ e: AXUIElement, _ name: String) -> AnyObject? {
    var v: AnyObject?
    return AXUIElementCopyAttributeValue(e, name as CFString, &v) == .success ? v : nil
}

func str(_ e: AXUIElement, _ name: String) -> String? {
    guard let v = attr(e, name) else { return nil }
    if let s = v as? String { return s }
    if let u = v as? URL { return u.absoluteString }
    return nil
}

func flag(_ e: AXUIElement, _ name: String) -> Bool? { (attr(e, name) as? NSNumber)?.boolValue }

func children(_ e: AXUIElement) -> [AXUIElement] { (attr(e, kAXChildrenAttribute) as? [AXUIElement]) ?? [] }

func actionNames(_ e: AXUIElement) -> [String] {
    var names: CFArray?
    guard AXUIElementCopyActionNames(e, &names) == .success else { return [] }
    return (names as? [String]) ?? []
}

func settable(_ e: AXUIElement, _ name: String) -> Bool {
    var b = DarwinBoolean(false)
    return AXUIElementIsAttributeSettable(e, name as CFString, &b) == .success && b.boolValue
}

func axError(_ err: AXError) -> String { err == .success ? "ok" : "AXError \(err.rawValue)" }

final class Node {
    let el: AXUIElement
    let role: String
    let subrole: String
    let title: String
    let desc: String
    let value: String
    let placeholder: String
    let domID: String
    let classes: [String]
    let url: String
    let depth: Int
    let inSidebar: Bool
    var label = ""

    init(_ el: AXUIElement, depth: Int, parentInSidebar: Bool) {
        self.el = el
        role = str(el, kAXRoleAttribute) ?? "?"
        subrole = str(el, kAXSubroleAttribute) ?? ""
        title = str(el, kAXTitleAttribute) ?? ""
        desc = str(el, kAXDescriptionAttribute) ?? ""
        value = str(el, kAXValueAttribute) ?? ""
        placeholder = str(el, "AXPlaceholderValue") ?? ""
        domID = str(el, "AXDOMIdentifier") ?? ""
        classes = (attr(el, "AXDOMClassList") as? [String]) ?? []
        url = str(el, "AXURL") ?? str(el, kAXDocumentAttribute) ?? ""
        self.depth = depth
        let marker = (classes.joined(separator: " ") + " " + domID).lowercased()
        inSidebar = parentInSidebar || subrole == "AXLandmarkNavigation" || marker.contains("sidebar")
        label = [title, desc].first(where: { !$0.isEmpty }) ?? (role == "AXStaticText" ? value : "")
    }

    var isButton: Bool { role == "AXButton" || role == "AXMenuButton" || role == "AXPopUpButton" }
    var isText: Bool { role == "AXStaticText" || role == "AXHeading" }
    var isMessageBox: Bool {
        if inSidebar { return false }
        if role == "AXTextArea" { return true }
        return role == "AXTextField" && subrole != "AXSearchField" && subrole != "AXSecureTextField"
    }
}

struct Tree {
    let window: AXUIElement?
    let windowTitle: String
    let windowCount: Int
    let minimized: Bool
    var nodes: [Node] = []
    var truncated = false
}

func appElement(_ app: NSRunningApplication) -> AXUIElement {
    let e = AXUIElementCreateApplication(app.processIdentifier)
    AXUIElementSetMessagingTimeout(e, 3)
    return e
}

func claudeApp() -> NSRunningApplication? {
    NSRunningApplication.runningApplications(withBundleIdentifier: claudeBundleID).first
}

/// Electron builds its accessibility tree only for assistive apps it knows, or when asked.
func enableManualAccessibility(_ app: AXUIElement) -> String {
    axError(AXUIElementSetAttributeValue(app, "AXManualAccessibility" as CFString, kCFBooleanTrue))
}

func mainWindow(_ app: AXUIElement) -> (AXUIElement?, Int) {
    let windows = (attr(app, kAXWindowsAttribute) as? [AXUIElement]) ?? []
    if let w = attr(app, kAXMainWindowAttribute) { return ((w as! AXUIElement), windows.count) }
    if let w = attr(app, kAXFocusedWindowAttribute) { return ((w as! AXUIElement), windows.count) }
    return (windows.first, windows.count)
}

func walk(_ app: AXUIElement, maxDepth: Int, maxNodes: Int = 40000) -> Tree {
    let (window, count) = mainWindow(app)
    var tree = Tree(window: window, windowTitle: window.flatMap { str($0, kAXTitleAttribute) } ?? "", windowCount: count,
                    minimized: window.flatMap { flag($0, kAXMinimizedAttribute) } ?? false)
    guard let window else { return tree }
    var stack: [(AXUIElement, Int, Bool)] = [(window, 0, false)]
    while let (el, depth, inSidebar) = stack.popLast() {
        if tree.nodes.count >= maxNodes { tree.truncated = true; break }
        let node = Node(el, depth: depth, parentInSidebar: inSidebar)
        tree.nodes.append(node)
        if depth < maxDepth {
            for child in children(el).reversed() { stack.append((child, depth + 1, node.inSidebar)) }
        }
    }
    // Buttons with no name of their own take their text children's.
    for (i, n) in tree.nodes.enumerated() where n.isButton && n.label.isEmpty {
        var parts: [String] = []
        var j = i + 1
        while j < tree.nodes.count && tree.nodes[j].depth > n.depth && parts.count < 4 {
            if tree.nodes[j].isText && !tree.nodes[j].label.isEmpty { parts.append(tree.nodes[j].label) }
            j += 1
        }
        n.label = parts.joined(separator: " ")
    }
    return tree
}

/// Walks until the tree has more than a bare window: Electron fills it in shortly after it is asked.
func loadTree(_ app: AXUIElement, maxDepth: Int) -> Tree {
    var tree = walk(app, maxDepth: maxDepth)
    let start = Date()
    while tree.nodes.count < 30 && Date().timeIntervalSince(start) < 3 {
        usleep(200_000)
        tree = walk(app, maxDepth: maxDepth)
    }
    return tree
}

// MARK: - Reading the screen

let permissionPattern = try! NSRegularExpression(
    pattern: "^(allow|deny|always allow|allow once|allow for|don.t allow|reject|approve|yes, allow|no, deny)\\b",
    options: [.caseInsensitive])
let sendPattern = try! NSRegularExpression(pattern: "^(send|send message|submit)\\b", options: [.caseInsensitive])
let stopPattern = try! NSRegularExpression(pattern: "^(stop|stop response|stop generating|interrupt)\\b", options: [.caseInsensitive])

func matches(_ re: NSRegularExpression, _ s: String) -> Bool {
    let t = s.trimmingCharacters(in: .whitespacesAndNewlines)
    return re.firstMatch(in: t, range: NSRange(t.startIndex..., in: t)) != nil
}

func titleParts(_ s: String) -> [String] {
    var parts = [s]
    for sep in [" - ", " — ", " – ", " | ", " · "] {
        parts = parts.flatMap { $0.components(separatedBy: sep) }
    }
    return parts.map { $0.trimmingCharacters(in: .whitespaces) }
}

struct Screen {
    let tree: Tree
    let o: Options
    let wantTitle: String
    let wantID: String?
    let avoidTitle: String
    let avoidID: String?

    var outside: [Node] { tree.nodes.filter { !$0.inSidebar } }
    var sidebarFound: Bool { tree.nodes.contains { $0.inSidebar } }
    var messageBoxes: [Node] { tree.nodes.filter { $0.isMessageBox } }
    var buttons: [Node] { outside.filter { $0.isButton } }
    var sendButtons: [Node] { buttons.filter { matches(sendPattern, $0.label) } }
    var stopButtons: [Node] { buttons.filter { matches(stopPattern, $0.label) } }
    var permissionButtons: [Node] { buttons.filter { matches(permissionPattern, $0.label) } }
    var urls: [String] { tree.nodes.filter { !$0.url.isEmpty }.map { $0.url } }

    // Evidence that the session on screen is the wanted one, and against it.
    var e0: Bool { titleParts(tree.windowTitle).contains(wantTitle) }
    var e1: Bool { wantID.map { id in urls.contains { $0.contains(id) } } ?? false }
    var e2: Bool { outside.contains { $0.isText && $0.label.trimmingCharacters(in: .whitespaces) == wantTitle } }
    var against: [String] {
        var reasons: [String] = []
        if titleParts(tree.windowTitle).contains(avoidTitle) { reasons.append("the window title is the other session's") }
        if let avoidID, urls.contains(where: { $0.contains(avoidID) }) { reasons.append("a URL holds the other session's id") }
        let foreign = urls.flatMap { idsIn($0) }.filter { $0 != wantID }
        if !foreign.isEmpty { reasons.append("a URL holds another session's id") }
        if outside.contains(where: { $0.isText && $0.label.trimmingCharacters(in: .whitespaces) == avoidTitle }) {
            reasons.append("the other session's title shows outside the sidebar")
        }
        return reasons
    }

    var evidence: String {
        var parts: [String] = []
        if e0 { parts.append("E0 window title") }
        if e1 { parts.append("E1 URL holds the id") }
        if e2 { parts.append("E2 title text outside the sidebar") }
        return parts.isEmpty ? "none" : parts.joined(separator: ", ")
    }

    /// nil when the wanted session is on screen, else why not.
    var sessionProblem: String? {
        if tree.window == nil { return "Claude has no window" }
        if !against.isEmpty { return against.joined(separator: "; ") }
        if e0 || e1 { return nil }
        if o.allowTitleGate && e2 && sidebarFound { return nil }
        if e2 { return "only title text matches (E2); pass --allow-title-gate to accept that" }
        return "nothing shows the \(wantTitle) session is on screen"
    }

    /// nil when it is safe to type into or press in the session on screen, else why not.
    func sendProblem(allowBusy: Bool = false) -> String? {
        if let p = sessionProblem { return "not the probe session: \(p)" }
        if messageBoxes.count != 1 { return "\(messageBoxes.count) message boxes outside the sidebar (want exactly 1)" }
        if !permissionButtons.isEmpty { return "a permission prompt is open (\(permissionButtons.map { quote($0.label) }.joined(separator: ", ")))" }
        if !allowBusy && !stopButtons.isEmpty { return "the session is busy (a Stop button shows)" }
        return nil
    }
}

func idsIn(_ s: String) -> [String] {
    let re = try! NSRegularExpression(pattern: "local_[0-9A-Za-z-]+")
    return re.matches(in: s, range: NSRange(s.startIndex..., in: s)).compactMap { Range($0.range, in: s).map { String(s[$0]) } }
}

func screen(_ app: AXUIElement, _ o: Options, target: String = "probe") -> Screen {
    let tree = loadTree(app, maxDepth: o.maxDepth)
    if target == "other" {
        return Screen(tree: tree, o: o, wantTitle: o.otherTitle, wantID: o.otherID, avoidTitle: o.title, avoidID: o.probeID)
    }
    return Screen(tree: tree, o: o, wantTitle: o.title, wantID: o.probeID, avoidTitle: o.otherTitle, avoidID: o.otherID)
}

// MARK: - Redaction (for what `locate` and the RESULT lines print)

func quote(_ s: String, _ n: Int = 50) -> String {
    let one = s.split(whereSeparator: { $0.isNewline }).joined(separator: " ")
    return "\"" + (one.count > n ? String(one.prefix(n)) + "…" : one) + "\""
}

func redactURL(_ u: String, _ o: Options) -> String {
    var s = u
    if let id = o.probeID { s = s.replacingOccurrences(of: id, with: "<probe-id>") }
    if let id = o.otherID { s = s.replacingOccurrences(of: id, with: "<other-id>") }
    s = s.replacingOccurrences(of: NSHomeDirectory(), with: "~")
    for pattern in ["local_[0-9A-Za-z-]+", "[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}"] {
        s = s.replacingOccurrences(of: pattern, with: pattern.hasPrefix("local") ? "<another-session-id>" : "<uuid>", options: .regularExpression)
    }
    return s
}

func redactTitle(_ t: String, _ o: Options) -> String {
    if t.isEmpty { return "(empty)" }
    let parts = titleParts(t)
    if parts.contains(o.title) || parts.contains(o.otherTitle) || ["Claude", "Code"].contains(t) {
        return quote(t, 80)
    }
    return "«\(t.count) chars, not a probe title»"
}

func describe(_ n: Node) -> String {
    var bits = ["role=\(n.role)"]
    if !n.subrole.isEmpty { bits.append("subrole=\(n.subrole)") }
    if !n.domID.isEmpty { bits.append("dom-id=\(quote(n.domID, 40))") }
    if !n.classes.isEmpty { bits.append("classes=\(quote(n.classes.prefix(4).joined(separator: " "), 60))") }
    return bits.joined(separator: " ")
}

func boxDetails(_ n: Node) -> String {
    var bits = [describe(n)]
    if !n.placeholder.isEmpty { bits.append("placeholder=\(quote(n.placeholder))") }
    bits.append("value-length=\(n.value.count)")
    bits.append("AXValue-settable=\(settable(n.el, kAXValueAttribute))")
    bits.append("AXSelectedText-settable=\(settable(n.el, kAXSelectedTextAttribute))")
    bits.append("AXFocused-settable=\(settable(n.el, kAXFocusedAttribute))")
    bits.append("focused=\(flag(n.el, kAXFocusedAttribute).map { String($0) } ?? "?")")
    bits.append("enabled=\(flag(n.el, kAXEnabledAttribute).map { String($0) } ?? "?")")
    bits.append("actions=\(actionNames(n.el).joined(separator: ","))")
    return bits.joined(separator: " ")
}

func buttonDetails(_ n: Node) -> String {
    "\(quote(n.label)) \(describe(n)) enabled=\(flag(n.el, kAXEnabledAttribute).map { String($0) } ?? "?") actions=\(actionNames(n.el).joined(separator: ","))"
}

func frontmost() -> String { NSWorkspace.shared.frontmostApplication?.bundleIdentifier ?? "?" }

// MARK: - Commands

func requireTrusted() {
    if !AXIsProcessTrusted() {
        fail("Accessibility is not granted to this terminal app: System Settings > Privacy & Security > Accessibility, add it, then quit and reopen it", code: 3)
    }
}

func requireClaude() -> (NSRunningApplication, AXUIElement) {
    guard let app = claudeApp() else { fail("Claude Desktop is not running", code: 3) }
    let el = appElement(app)
    let r = enableManualAccessibility(el)
    if r != "ok" { out("note: setting AXManualAccessibility returned \(r)") }
    return (app, el)
}

func confirm(_ o: Options, _ question: String) -> Bool {
    if o.yes { return true }
    // On stderr: the driver captures stdout line by line, and a prompt has no newline.
    FileHandle.standardError.write("\(question) [y/N] ".data(using: .utf8)!)
    guard let answer = readLine()?.trimmingCharacters(in: .whitespaces).lowercased() else { return false }
    return answer == "y" || answer == "yes"
}

func cmdCheck(_ o: Options) {
    let opts = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
    let trusted = AXIsProcessTrustedWithOptions(opts)
    out("accessibility granted to this terminal: \(trusted)\(trusted ? "" : " (macOS may have shown its prompt: add the terminal app in System Settings > Privacy & Security > Accessibility, quit and reopen it)")")
    guard let app = claudeApp() else { out("Claude Desktop: not running"); exit(trusted ? 0 : 3) }
    let version = app.bundleURL.flatMap { Bundle(url: $0)?.infoDictionary?["CFBundleShortVersionString"] as? String } ?? "?"
    out("Claude Desktop: running, version \(version), hidden=\(app.isHidden), frontmost app: \(frontmost())")
    if trusted {
        let el = appElement(app)
        out("AXManualAccessibility: \(enableManualAccessibility(el))")
        let tree = loadTree(el, maxDepth: o.maxDepth)
        out("main window: \(tree.window == nil ? "none" : "yes"), windows: \(tree.windowCount), elements: \(tree.nodes.count)")
    }
    exit(trusted ? 0 : 3)
}

func cmdDump(_ o: Options) {
    requireTrusted()
    let (_, app) = requireClaude()
    let tree = loadTree(app, maxDepth: o.maxDepth)
    var lines: [String] = ["window title: \(tree.windowTitle)", "windows: \(tree.windowCount) minimized: \(tree.minimized) truncated: \(tree.truncated)"]
    for n in tree.nodes {
        var bits = [String(repeating: "  ", count: min(n.depth, 60)) + n.role]
        if !n.subrole.isEmpty { bits.append("[\(n.subrole)]") }
        if !n.domID.isEmpty { bits.append("#\(n.domID)") }
        if !n.classes.isEmpty { bits.append("." + n.classes.prefix(6).joined(separator: ".")) }
        if !n.title.isEmpty { bits.append("title=\(quote(n.title, 120))") }
        if !n.desc.isEmpty { bits.append("desc=\(quote(n.desc, 120))") }
        if !n.value.isEmpty { bits.append("value=\(quote(n.value, 120))") }
        if !n.placeholder.isEmpty { bits.append("placeholder=\(quote(n.placeholder, 80))") }
        if !n.url.isEmpty { bits.append("url=\(n.url)") }
        if n.inSidebar { bits.append("(sidebar)") }
        if n.isButton || n.isMessageBox || n.role == "AXLink" {
            bits.append("label=\(quote(n.label, 80))")
            bits.append("enabled=\(flag(n.el, kAXEnabledAttribute).map { String($0) } ?? "?")")
            if settable(n.el, kAXValueAttribute) { bits.append("value-settable") }
            let acts = actionNames(n.el)
            if !acts.isEmpty { bits.append("actions=\(acts.joined(separator: ","))") }
        }
        lines.append(bits.joined(separator: " "))
    }
    let dir = o.outDir ?? FileManager.default.currentDirectoryPath
    let stamp = ISO8601DateFormatter().string(from: Date()).replacingOccurrences(of: ":", with: "")
    let path = (dir as NSString).appendingPathComponent("dump-\(stamp).txt")
    FileManager.default.createFile(atPath: path, contents: (lines.joined(separator: "\n") + "\n").data(using: .utf8),
                                   attributes: [.posixPermissions: 0o600])
    var roles: [String: Int] = [:]
    for n in tree.nodes { roles[n.role, default: 0] += 1 }
    out("wrote \(tree.nodes.count) elements to \(path) (private: it holds the text of every session on screen; do not paste it)")
    out("roles: " + roles.sorted { $0.value > $1.value }.prefix(15).map { "\($0.key) \($0.value)" }.joined(separator: ", "))
    out("RESULT dump elements=\(tree.nodes.count) truncated=\(tree.truncated)")
}

func printLocate(_ s: Screen, _ o: Options) {
    let t = s.tree
    out("windows: \(t.windowCount); main window title: \(redactTitle(t.windowTitle, o)); minimized: \(t.minimized); elements: \(t.nodes.count)\(t.truncated ? " (truncated)" : "")")
    out("sidebar found: \(s.sidebarFound) (elements marked: \(t.nodes.filter { $0.inSidebar }.count))")
    let urls = Array(Set(s.urls.map { redactURL($0, o) })).sorted()
    out("URLs (web areas, documents): \(urls.isEmpty ? "none" : urls.joined(separator: " | "))")
    for title in [o.title, o.otherTitle] {
        let hits = t.nodes.filter { $0.label.trimmingCharacters(in: .whitespaces) == title }
        let inSide = hits.filter { $0.inSidebar }.count
        let outRoles = hits.filter { !$0.inSidebar }.map { describe($0) }
        out("title \(quote(title)): \(inSide) in the sidebar, \(hits.count - inSide) outside\(outRoles.isEmpty ? "" : ": " + outRoles.joined(separator: " ; "))")
    }
    out("message boxes outside the sidebar: \(s.messageBoxes.count)")
    for b in s.messageBoxes { out("  box: \(boxDetails(b))") }
    out("send buttons: \(s.sendButtons.count)")
    for b in s.sendButtons { out("  \(buttonDetails(b))") }
    out("stop buttons (busy): \(s.stopButtons.count)")
    for b in s.stopButtons { out("  \(buttonDetails(b))") }
    out("permission buttons: \(s.permissionButtons.count)")
    for b in s.permissionButtons { out("  \(buttonDetails(b))") }
    let others = s.buttons.filter { !matches(sendPattern, $0.label) && !matches(stopPattern, $0.label) && !matches(permissionPattern, $0.label) }
    out("other buttons outside the sidebar: \(others.count)")
    for b in others.prefix(60) { out("  \(buttonDetails(b))") }
    out("evidence for \(s.wantTitle): \(s.evidence); against: \(s.against.isEmpty ? "none" : s.against.joined(separator: "; "))")
    out("RESULT locate session=\(s.sessionProblem == nil ? "probe-on-screen" : "NOT: " + s.sessionProblem!) send-gate=\(s.sendProblem() ?? "PASS") permission-prompt=\(!s.permissionButtons.isEmpty) busy=\(!s.stopButtons.isEmpty) evidence=\(s.evidence.replacingOccurrences(of: " ", with: "_"))")
}

func cmdLocate(_ o: Options) {
    requireTrusted()
    let (_, app) = requireClaude()
    printLocate(screen(app, o), o)
}

func cmdLink(_ o: Options) {
    requireTrusted()
    let target = o.positional.first ?? "probe"
    guard target == "probe" || target == "other" else { fail("usage: link [probe|other]") }
    guard let id = target == "probe" ? o.probeID : o.otherID else { fail("no \(target) session id (rpl5 target \(target) …)") }
    let (claude, app) = requireClaude()
    let before = screen(app, o, target: target)
    let frontBefore = frontmost()
    let hiddenBefore = claude.isHidden
    out("before: frontmost=\(frontBefore) desktop-hidden=\(hiddenBefore) minimized=\(before.tree.minimized) \(target)-on-screen=\(before.sessionProblem == nil)")
    let url = "claude://code/continue?session=\(id)"
    let start = Date()
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/bin/open")
    p.arguments = ["-g", url]
    do { try p.run() } catch { fail("open failed: \(error)") }
    p.waitUntilExit()
    out("open -g claude://code/continue?session=<\(target)-id> exit \(p.terminationStatus) after \(ms(start)) ms")
    var switchedAt: Int?
    var last = before
    var frontChanged: Int?
    while Date().timeIntervalSince(start) < 6 {
        if frontChanged == nil && frontmost() != frontBefore { frontChanged = ms(start) }
        last = screen(app, o, target: target)
        if last.sessionProblem == nil { switchedAt = ms(start); break }
        usleep(150_000)
    }
    usleep(500_000)
    if frontChanged == nil && frontmost() != frontBefore { frontChanged = ms(start) }
    out("after: frontmost=\(frontmost()) desktop-hidden=\(claude.isHidden) minimized=\(last.tree.minimized) window-title=\(redactTitle(last.tree.windowTitle, o))")
    out("RESULT link target=\(target) shown=\(switchedAt != nil ? "yes" : "no") after-ms=\(switchedAt.map(String.init) ?? "-") evidence=\(last.evidence.replacingOccurrences(of: " ", with: "_")) problem=\(last.sessionProblem.map { quote($0, 80) } ?? "none") frontmost-before=\(frontBefore) frontmost-after=\(frontmost()) front-changed-ms=\(frontChanged.map(String.init) ?? "-") hidden-before=\(hiddenBefore) hidden-after=\(claude.isHidden)")
}

func gateOrExit(_ s: Screen, allowBusy: Bool = false) {
    if let problem = s.sendProblem(allowBusy: allowBusy) {
        out("refused: \(problem)")
        out("RESULT \(CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "?") refused=\(quote(problem, 120))")
        exit(4)
    }
    out("gate: PASS (\(s.evidence))")
}

func cmdSendAX(_ o: Options) {
    requireTrusted()
    guard let text = o.positional.first, !text.isEmpty else { fail("usage: send-ax TEXT [--method value|selectedtext]") }
    guard o.method == "value" || o.method == "selectedtext" else { fail("--method is value or selectedtext") }
    let (claude, app) = requireClaude()
    let s = screen(app, o)
    gateOrExit(s)
    guard confirm(o, "Type \(quote(text)) into the session on screen (\(o.title)) through AX and press Send?") else { out("RESULT send-ax cancelled"); exit(1) }
    let frontBefore = frontmost()
    let start = Date()
    let box = s.messageBoxes[0]
    let attribute = o.method == "value" ? kAXValueAttribute : kAXSelectedTextAttribute
    let setResult = AXUIElementSetAttributeValue(box.el, attribute as CFString, text as CFString)
    out("set \(attribute): \(axError(setResult)) after \(ms(start)) ms")
    usleep(300_000)
    let after = screen(app, o)
    let readBack = after.messageBoxes.first.map { str($0.el, kAXValueAttribute) ?? "" } ?? ""
    out("message box now holds the text: \(readBack.contains(text)) (length \(readBack.count))")
    var pressResult = "no send button"
    if let send = after.sendButtons.first {
        out("send button: \(buttonDetails(send))")
        pressResult = axError(AXUIElementPerformAction(send.el, kAXPressAction as CFString))
        out("AXPress send: \(pressResult) after \(ms(start)) ms")
    }
    usleep(1_200_000)
    let end = screen(app, o)
    let left = end.messageBoxes.first.map { str($0.el, kAXValueAttribute) ?? "" } ?? ""
    let started = !end.stopButtons.isEmpty
    var cleared = "n/a"
    if left.contains(text) {
        // Not sent: take the text back out, so nothing is sent by accident later.
        if let b = end.messageBoxes.first { cleared = axError(AXUIElementSetAttributeValue(b.el, kAXValueAttribute as CFString, "" as CFString)) }
    }
    out("RESULT send-ax method=\(o.method) set=\(axError(setResult)) text-in-box=\(readBack.contains(text)) press=\(pressResult.replacingOccurrences(of: " ", with: "_")) box-emptied=\(!left.contains(text)) turn-started=\(started) cleared-leftover=\(cleared) frontmost-before=\(frontBefore) frontmost-after=\(frontmost()) desktop-hidden=\(claude.isHidden) total-ms=\(ms(start))")
}

func cmdPress(_ o: Options) {
    requireTrusted()
    guard let label = o.positional.first, !label.isEmpty else { fail("usage: press LABEL") }
    if matches(permissionPattern, label) { fail("refusing: \(quote(label)) looks like a permission answer; this probe never presses those") }
    let (claude, app) = requireClaude()
    let s = screen(app, o)
    gateOrExit(s)
    let want = label.trimmingCharacters(in: .whitespaces).lowercased()
    let found = s.buttons.filter { $0.label.trimmingCharacters(in: .whitespaces).lowercased() == want }
    guard found.count == 1 else {
        let msg = "\(found.count) buttons labelled \(quote(label)) outside the sidebar (want exactly 1)"
        out("refused: \(msg)")
        out("RESULT press refused=\(quote(msg, 120))")
        exit(4)
    }
    out("button: \(buttonDetails(found[0]))")
    guard confirm(o, "Press \(quote(label)) in the session on screen (\(o.title))?") else { out("RESULT press cancelled"); exit(1) }
    let frontBefore = frontmost()
    let start = Date()
    let r = AXUIElementPerformAction(found[0].el, kAXPressAction as CFString)
    usleep(1_200_000)
    let end = screen(app, o)
    out("RESULT press label=\(quote(label)) press=\(axError(r).replacingOccurrences(of: " ", with: "_")) turn-started=\(!end.stopButtons.isEmpty) button-still-there=\(end.buttons.contains { $0.label.trimmingCharacters(in: .whitespaces).lowercased() == want }) frontmost-before=\(frontBefore) frontmost-after=\(frontmost()) desktop-hidden=\(claude.isHidden) total-ms=\(ms(start))")
}

typealias SavedItem = [(NSPasteboard.PasteboardType, Data)]

func savePasteboard() -> [SavedItem] {
    (NSPasteboard.general.pasteboardItems ?? []).map { item in
        item.types.compactMap { t in item.data(forType: t).map { (t, $0) } }
    }
}

func restorePasteboard(_ saved: [SavedItem]) {
    let pb = NSPasteboard.general
    pb.clearContents()
    let items: [NSPasteboardItem] = saved.map { pairs in
        let item = NSPasteboardItem()
        for (t, d) in pairs { item.setData(d, forType: t) }
        return item
    }
    if !items.isEmpty { pb.writeObjects(items) }
}

func key(_ code: CGKeyCode, command: Bool = false) {
    let source = CGEventSource(stateID: .hidSystemState)
    guard let down = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: true),
          let up = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: false) else { return }
    down.flags = command ? .maskCommand : []
    up.flags = command ? .maskCommand : []
    down.post(tap: .cghidEventTap)
    usleep(15_000)
    up.post(tap: .cghidEventTap)
}

func focusedIs(_ app: AXUIElement, _ box: AXUIElement) -> Bool {
    guard let f = attr(app, kAXFocusedUIElementAttribute) else { return false }
    var el: AXUIElement? = (f as! AXUIElement)
    var hops = 0
    while let e = el, hops < 8 {
        if CFEqual(e, box) { return true }
        el = attr(e, kAXParentAttribute).map { $0 as! AXUIElement }
        hops += 1
    }
    return false
}

func cmdSendPaste(_ o: Options) {
    requireTrusted()
    guard let text = o.positional.first, !text.isEmpty else { fail("usage: send-paste TEXT") }
    let (claude, app) = requireClaude()
    let s = screen(app, o)
    gateOrExit(s)
    guard confirm(o, "Bring Claude to the front, paste \(quote(text)) into the session on screen (\(o.title)), press Return and give the front back?") else { out("RESULT send-paste cancelled"); exit(1) }
    let previous = NSWorkspace.shared.frontmostApplication
    let frontBefore = previous?.bundleIdentifier ?? "?"
    let saved = savePasteboard()
    var stage = "start"
    var frontAt: Date?
    var frontMs = 0
    let start = Date()
    func finish(_ ok: Bool, _ note: String) -> Never {
        restorePasteboard(saved)
        if let previous, previous.bundleIdentifier != claudeBundleID { previous.activate() }
        if let frontAt { frontMs = ms(frontAt) }
        usleep(900_000)
        let end = screen(app, o)
        let left = end.messageBoxes.first.map { str($0.el, kAXValueAttribute) ?? "" } ?? ""
        out("RESULT send-paste sent=\(ok) stage=\(stage) note=\(quote(note, 100)) box-emptied=\(!left.contains(text)) turn-started=\(!end.stopButtons.isEmpty) frontmost-before=\(frontBefore) frontmost-after=\(frontmost()) desktop-front-ms=\(frontMs) total-ms=\(ms(start)) clipboard-restored=true")
        exit(ok ? 0 : 4)
    }
    let pb = NSPasteboard.general
    pb.clearContents()
    pb.setString(text, forType: .string)
    stage = "activate"
    claude.activate()
    while frontmost() != claudeBundleID && Date().timeIntervalSince(start) < 2 { usleep(50_000) }
    guard frontmost() == claudeBundleID else { finish(false, "Claude did not come to the front") }
    frontAt = Date()
    out("Claude frontmost after \(ms(start)) ms")
    stage = "regate"
    let s2 = screen(app, o)
    if let problem = s2.sendProblem() { finish(false, "gate failed after activating: \(problem)") }
    let box = s2.messageBoxes[0]
    stage = "focus"
    let focusResult = AXUIElementSetAttributeValue(box.el, kAXFocusedAttribute as CFString, kCFBooleanTrue)
    usleep(150_000)
    guard focusedIs(app, box.el) else { finish(false, "the message box did not take focus (\(axError(focusResult)))") }
    stage = "paste"
    guard frontmost() == claudeBundleID, focusedIs(app, box.el) else { finish(false, "front app or focus changed before paste") }
    key(9, command: true) // Cmd+V
    usleep(250_000)
    let held = str(box.el, kAXValueAttribute) ?? ""
    guard held.contains(text) else { finish(false, "the pasted text is not in the message box (length \(held.count))") }
    stage = "return"
    guard frontmost() == claudeBundleID, focusedIs(app, box.el) else {
        _ = AXUIElementSetAttributeValue(box.el, kAXValueAttribute as CFString, "" as CFString)
        finish(false, "front app or focus changed before Return; text taken back out")
    }
    key(36) // Return
    usleep(300_000)
    stage = "done"
    finish(true, "pasted and pressed Return in \(ms(start)) ms")
}

func cmdAXOff(_ o: Options) {
    guard let app = claudeApp() else { out("Claude Desktop is not running"); return }
    let r = AXUIElementSetAttributeValue(appElement(app), "AXManualAccessibility" as CFString, kCFBooleanFalse)
    out("AXManualAccessibility off: \(axError(r))")
}

let options = parseOptions()
switch options.command {
case "check": cmdCheck(options)
case "dump": cmdDump(options)
case "locate": cmdLocate(options)
case "link": cmdLink(options)
case "send-ax": cmdSendAX(options)
case "press": cmdPress(options)
case "send-paste": cmdSendPaste(options)
case "ax-off": cmdAXOff(options)
default: fail("unknown command \(options.command) (see the header of rpl5-ax.swift)")
}
