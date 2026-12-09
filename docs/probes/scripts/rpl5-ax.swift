// RPL-P5 part B: Claude Desktop's Code tab through macOS Accessibility. A throwaway probe helper.
//
// Steps: docs/probes/RPL-P5-reply-as-user.md. Run it through `rpl5probe.py ax …`, which passes the
// probe session's title and `local_…` id and the hook idle check; the commands that type or press
// refuse to run without that check.
// Only what macOS ships: Accessibility (AXUIElement), AppKit, CoreGraphics key events, /usr/bin/open.
//
//   check                  Accessibility granted? Claude running? (asks macOS for the grant once)
//   link [probe|other]     open -g claude://code/continue?session=<id>; does Desktop show exactly
//                          that session, and does it come to the front?
//   dump                   the whole AX tree of Claude's main window to a private file in --out-dir
//   locate                 what the gate sees, redacted: session evidence, message box, buttons
//   send-ax TEXT [--method value|selectedtext] [--unminimize]
//                          set the message box's text through AX and press Send, without focusing.
//                          --unminimize: restore a minimized window first (AXMinimized, no
//                          activation), gate again on the fresh tree, and minimize it again after.
//                          --focus (default with --unminimize; --no-focus turns it off): focus the
//                          composer inside Desktop and put the caret at the end before typing
//   press LABEL            AXPress the button with exactly this label (an end-of-turn next step)
//   send-paste TEXT        focus Desktop, paste, Return, then give the front back
//   ax-off                 turn Electron's manual accessibility back off
//
// The gate. Every command that types or presses refuses unless all of these hold:
// - a web area inside the window has a URL holding the probe session's `local_…` id (E1). The window
//   title or title text on screen are reported, never enough. Web areas whose frame misses the
//   window (views Desktop keeps but does not show) are left out of the session evidence;
// - nothing points to another session: the other session's title or id, any other `local_…` id in
//   a shown web area's URL, or the probe title on more than one sidebar row (counted by row, not by
//   text element) or more than once outside the sidebar;
// - exactly one message box (Chromium's "Find in page" field is not one), and it is the ProseMirror
//   composer inside the probe session's web area; no dialog element (sheet, dialog, alert dialog),
//   no button that reads like a permission answer, no question card's "Skip" or "Submit" button
//   (added after the run, never seen to refuse) and no Stop button outside the sidebar, shown or
//   not;
// - before typing (send-ax, send-paste): the composer is empty, so a draft of the user's is never
//   overwritten or sent along. An empty composer reads as a single newline;
// - the probe's own hooks say the session is idle: its last hook was `Stop`, with no permission or
//   question since (`rpl5probe.py idle`). This holds whatever Desktop's buttons are labelled.
// It runs before the y/N question, again after it, and again right before every value set, press
// and key event, and the message box (and the button, for press) must be the same element as at the
// first gate. send-paste also checks the front app and the focused element before each key event,
// ignores Ctrl+C while it holds the front and the clipboard, restores the clipboard and gives the
// front back. `locate` never prints text from other sessions; `dump` writes everything, to a
// private file.
//
// Delivery: send-ax and press report `hook-confirmed`, the probe session's own UserPromptSubmit with
// exactly the sent text, because Desktop's tree goes stale while it is hidden or minimized. Nothing
// ever takes text out of the composer: on a live tree a read-back can match the user's own draft. Text
// typed but not sent is reported (`left-in-box`, "text left in the composer, not sent") and left
// alone. send-ax without --unminimize on a minimized window can leave its text there unsent (H3).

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
    var maxDepth = 120
    var idleScript: String?
    var probeSession: String?
    var unminimize = false
    var focus: Bool?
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
        case "--idle-script": o.idleScript = value()
        case "--probe-session": o.probeSession = value()
        case "--yes": o.yes = true
        case "--unminimize": o.unminimize = true
        case "--focus": o.focus = true
        case "--no-focus": o.focus = false
        default: o.positional.append(args[i])
        }
        i += 1
    }
    guard o.title.hasPrefix("nakama-probe") else { fail("refusing: --title must be a nakama-probe… title") }
    for id in [o.probeID, o.otherID].compactMap({ $0 }) where !id.hasPrefix("local_") || id.count < 12 {
        fail("refusing: session ids must be full local_… ids")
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

func axError(_ err: AXError) -> String { err == .success ? "ok" : "AXError_\(err.rawValue)" }

let dialogSubroles: Set<String> = ["AXDialog", "AXSystemDialog", "AXApplicationDialog", "AXApplicationAlertDialog", "AXFloatingWindow"]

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
    let isDialog: Bool
    let inDialog: Bool
    var label = ""
    // Set by walk(): this node's index, its parent's, its nearest web area (self included) and that
    // area's URL, its nearest row-like element (self included), and whether it sits in a web area that
    // is not inside the window (a view Desktop keeps but does not show).
    var index = -1
    var parent = -1
    var webArea = -1
    var areaURL = ""
    var row = -1
    var hidden = false

    init(_ el: AXUIElement, depth: Int, parentInSidebar: Bool, parentInDialog: Bool) {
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
        isDialog = depth > 0 && (role == "AXSheet" || dialogSubroles.contains(subrole))
        inDialog = parentInDialog || isDialog
        label = [title, desc].first(where: { !$0.isEmpty }) ?? (role == "AXStaticText" ? value : "")
    }

    var isButton: Bool { role == "AXButton" || role == "AXMenuButton" || role == "AXPopUpButton" }
    /// A sidebar row exposes its title on the row element and on its text child: both are one row.
    var isRowLike: Bool { isButton || ["AXRow", "AXLink", "AXMenuItem", "AXCell", "AXRadioButton", "AXTab"].contains(role) }
    /// Chromium's own find bar is a web area of its own with a "Find in page" field.
    var isFindInPage: Bool {
        placeholder.lowercased().hasPrefix("find in page") || areaURL.contains("find_in_page") || areaURL.contains("find-in-page")
    }
    var isText: Bool { role == "AXStaticText" || role == "AXHeading" }
    var trimmed: String { label.trimmingCharacters(in: .whitespacesAndNewlines) }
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
    var frame: CGRect?
    var nodes: [Node] = []
    var truncated = false
    /// Web areas (index → frame, shown). Shown unless its frame is readable and misses the window.
    var areas: [(index: Int, frame: CGRect?, shown: Bool)] = []

    /// Matches that are one element: the same nearest row, or one inside another's row or element.
    func distinct(_ matches: [Node]) -> [Node] {
        distinctKeys(matches.map { $0.row >= 0 ? $0.row : $0.index }, parents: nodes.map { $0.parent }).map { nodes[$0] }
    }
}

func distinctKeys(_ keys: [Int], parents: [Int]) -> [Int] {
    let set = Set(keys)
    func underAnother(_ k: Int) -> Bool {
        var i = parents[k]
        while i >= 0 {
            if set.contains(i) { return true }
            i = parents[i]
        }
        return false
    }
    return set.sorted().filter { !underAnother($0) }
}

/// Fail closed: an unreadable frame counts as shown.
func areaShown(_ f: CGRect?, window w: CGRect?) -> Bool {
    guard let f, let w else { return true }
    let both = f.intersection(w)
    return f.width >= 2 && f.height >= 2 && !both.isNull && both.width >= 2 && both.height >= 2
}

func frameOf(_ e: AXUIElement) -> CGRect? {
    guard let p = attr(e, kAXPositionAttribute), let z = attr(e, kAXSizeAttribute),
          CFGetTypeID(p) == AXValueGetTypeID(), CFGetTypeID(z) == AXValueGetTypeID() else { return nil }
    var point = CGPoint.zero
    var size = CGSize.zero
    guard AXValueGetValue(p as! AXValue, .cgPoint, &point), AXValueGetValue(z as! AXValue, .cgSize, &size) else { return nil }
    return CGRect(origin: point, size: size)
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
    tree.frame = frameOf(window)
    var stack: [(AXUIElement, Int, Bool, Bool, Int)] = [(window, 0, false, false, -1)]
    while let (el, depth, inSidebar, inDialog, parent) = stack.popLast() {
        if tree.nodes.count >= maxNodes { tree.truncated = true; break }
        let node = Node(el, depth: depth, parentInSidebar: inSidebar, parentInDialog: inDialog)
        node.index = tree.nodes.count
        node.parent = parent
        tree.nodes.append(node)
        if depth < maxDepth {
            for child in children(el).reversed() { stack.append((child, depth + 1, node.inSidebar, node.inDialog, node.index)) }
        }
    }
    // Pre-order: a parent always comes before its children.
    for n in tree.nodes {
        let up = n.parent >= 0 ? tree.nodes[n.parent] : nil
        if n.role == "AXWebArea" {
            let f = frameOf(n.el)
            let shown = areaShown(f, window: tree.frame)
            tree.areas.append((n.index, f, shown))
            n.webArea = n.index
            n.areaURL = n.url
            n.hidden = !shown || (up?.hidden ?? false)
        } else {
            n.webArea = up?.webArea ?? -1
            n.areaURL = up?.areaURL ?? ""
            n.hidden = up?.hidden ?? false
        }
        n.row = n.isRowLike ? n.index : (up?.row ?? -1)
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
let sendPattern = try! NSRegularExpression(pattern: "^(send|send message)\\b", options: [.caseInsensitive])
let stopPattern = try! NSRegularExpression(pattern: "^(stop|stop response|stop generating|interrupt)\\b", options: [.caseInsensitive])
/// An AskUserQuestion card's own buttons (B3-2). Its options are not AX buttons.
let questionPattern = try! NSRegularExpression(pattern: "^(skip|submit)$", options: [.caseInsensitive])

/// An empty ProseMirror composer reads back as a single newline.
func composerEmpty(_ value: String) -> Bool { value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
/// The composer holds exactly the sent text (it was empty before), not text that merely contains it.
func holdsExactly(_ value: String, _ text: String) -> Bool {
    value.trimmingCharacters(in: .whitespacesAndNewlines) == text.trimmingCharacters(in: .whitespacesAndNewlines)
}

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

func idsIn(_ s: String) -> [String] {
    let re = try! NSRegularExpression(pattern: "local_[0-9A-Za-z-]+")
    return re.matches(in: s, range: NSRange(s.startIndex..., in: s)).compactMap { Range($0.range, in: s).map { String(s[$0]) } }
}

/// The probe's own hooks: is the probe session idle (last hook Stop, nothing open since)?
func hookIdle(_ o: Options) -> String? {
    guard let script = o.idleScript, let session = o.probeSession else { return "no hook idle check (run through rpl5probe.py ax)" }
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/bin/python3")
    p.arguments = ["-I", script, "idle", session]
    let pipe = Pipe()
    p.standardOutput = pipe
    p.standardError = pipe
    do { try p.run() } catch { return "hook idle check failed to run: \(error)" }
    p.waitUntilExit()
    let text = String(data: pipe.fileHandleForReading.readDataToEndOfFile(), encoding: .utf8)?
        .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    return p.terminationStatus == 0 && text == "idle" ? nil : "hooks: \(text.isEmpty ? "no answer" : text)"
}

struct Screen {
    let tree: Tree
    let o: Options
    let wantTitle: String
    let wantID: String?
    let avoidTitle: String
    let avoidID: String?

    // Dialogs, permission answers and Stop count everywhere outside the sidebar, shown or not (fail
    // closed). Which session is on screen is read only from web areas inside the window.
    var outside: [Node] { tree.nodes.filter { !$0.inSidebar } }
    var seen: [Node] { outside.filter { !$0.hidden } }
    var sidebarFound: Bool { tree.nodes.contains { $0.inSidebar } }
    var messageBoxes: [Node] { tree.nodes.filter { $0.isMessageBox && !$0.hidden && !$0.isFindInPage } }
    var ignoredBoxes: [Node] { tree.nodes.filter { $0.isMessageBox && ($0.hidden || $0.isFindInPage) } }
    var buttons: [Node] { outside.filter { $0.isButton } }
    var sendButtons: [Node] { buttons.filter { matches(sendPattern, $0.label) && !$0.inDialog } }
    var stopButtons: [Node] { buttons.filter { matches(stopPattern, $0.label) } }
    var permissionButtons: [Node] { buttons.filter { matches(permissionPattern, $0.label) } }
    var questionButtons: [Node] { buttons.filter { matches(questionPattern, $0.label) } }
    var dialogs: [Node] { outside.filter { $0.isDialog } }
    /// Only web areas (not links), and only those inside the window.
    var urls: [String] { tree.areas.filter { $0.shown }.map { tree.nodes[$0.index].url }.filter { !$0.isEmpty } }
    var hiddenURLs: [String] { tree.areas.filter { !$0.shown }.map { tree.nodes[$0.index].url }.filter { !$0.isEmpty } }
    /// In the wanted session's own web area, inside the window.
    func inWantedArea(_ n: Node) -> Bool { !n.hidden && wantID.map { n.areaURL.contains($0) } ?? false }

    var sidebarRows: [Node] { tree.distinct(tree.nodes.filter { $0.inSidebar && !$0.hidden && $0.trimmed == wantTitle }) }
    var titleInSidebar: Int { sidebarRows.count }
    var titleOutside: Int { tree.distinct(seen.filter { $0.isText && $0.trimmed == wantTitle }).count }

    var e0: Bool { titleParts(tree.windowTitle).contains(wantTitle) }
    var e1: Bool { wantID.map { id in urls.contains { $0.contains(id) } } ?? false }
    var e2: Bool { titleOutside > 0 }

    var against: [String] {
        var reasons: [String] = []
        if titleParts(tree.windowTitle).contains(avoidTitle) { reasons.append("the window title is the other session's") }
        if let avoidID, urls.contains(where: { $0.contains(avoidID) }) { reasons.append("a URL holds the other session's id") }
        if urls.flatMap({ idsIn($0) }).contains(where: { $0 != wantID }) { reasons.append("a URL holds another session's id") }
        if seen.contains(where: { $0.isText && $0.trimmed == avoidTitle }) { reasons.append("the other session's title shows outside the sidebar") }
        if titleInSidebar > 1 { reasons.append("\(titleInSidebar) sidebar rows are titled \(wantTitle)") }
        if titleOutside > 1 { reasons.append("\(wantTitle) shows \(titleOutside) times outside the sidebar") }
        return reasons
    }

    var evidence: String {
        var parts: [String] = []
        if e1 { parts.append("E1 URL holds the id") }
        if e0 { parts.append("E0 window title (not enough alone)") }
        if e2 { parts.append("E2 title text (not enough alone)") }
        return parts.isEmpty ? "none" : parts.joined(separator: ", ")
    }

    /// nil when the wanted session is on screen, else why not. Only the id in a URL counts.
    var sessionProblem: String? {
        if tree.window == nil { return "Claude has no window" }
        if !against.isEmpty { return against.joined(separator: "; ") }
        if wantID == nil { return "no session id given" }
        if e1 { return nil }
        return "no URL on screen holds the \(wantTitle) session's id"
    }

    /// What Desktop's screen says against typing or pressing; the hooks are asked separately.
    var screenProblem: String? {
        if let p = sessionProblem { return "not the probe session: \(p)" }
        if messageBoxes.count != 1 { return "\(messageBoxes.count) message boxes outside the sidebar (want exactly 1)" }
        let box = messageBoxes[0]
        if !box.classes.contains("ProseMirror") { return "the message box is not the ProseMirror composer (\(describe(box)))" }
        if !inWantedArea(box) { return "the message box is not in the \(wantTitle) session's web area" }
        if !dialogs.isEmpty { return "a dialog is open (\(dialogs.map { $0.subrole.isEmpty ? $0.role : $0.subrole }.joined(separator: ", ")))" }
        if !permissionButtons.isEmpty { return "a permission prompt is open (\(permissionButtons.map { quote($0.label) }.joined(separator: ", ")))" }
        if !questionButtons.isEmpty { return "a question card is open (\(questionButtons.map { quote($0.label) }.joined(separator: ", ")))" }
        if !stopButtons.isEmpty { return "the session is busy (a Stop button shows)" }
        return nil
    }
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
    s = s.replacingOccurrences(of: "local_[0-9A-Za-z-]+", with: "<another-session-id>", options: .regularExpression)
    s = s.replacingOccurrences(of: "[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}", with: "<uuid>", options: .regularExpression)
    return s
}

func redactTitle(_ t: String, _ o: Options) -> String {
    if t.isEmpty { return "(empty)" }
    let parts = titleParts(t)
    if parts.contains(o.title) || parts.contains(o.otherTitle) || ["Claude", "Code"].contains(t) { return quote(t, 80) }
    return "«\(t.count) chars, not a probe title»"
}

func describe(_ n: Node) -> String {
    var bits = ["role=\(n.role)"]
    if !n.subrole.isEmpty { bits.append("subrole=\(n.subrole)") }
    if !n.domID.isEmpty { bits.append("dom-id=\(quote(n.domID, 40))") }
    if !n.classes.isEmpty { bits.append("classes=\(quote(n.classes.prefix(4).joined(separator: " "), 60))") }
    if n.inDialog { bits.append("in-dialog") }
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

func rect(_ r: CGRect?) -> String {
    guard let r else { return "unreadable" }
    return "\(Int(r.minX)),\(Int(r.minY)) \(Int(r.width))x\(Int(r.height))"
}

func frontmost() -> String { NSWorkspace.shared.frontmostApplication?.bundleIdentifier ?? "?" }

// MARK: - The gate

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

/// A window `send-ax --unminimize` restored; refuse() minimizes it again before exiting.
var restoreMinimized: AXUIElement?
/// Text was put in the composer and not sent yet: a refusal leaves it there and says so.
var typedNotSent = false
/// What a refusal says about the composer while typedNotSent is set (RPL-P7 rewords both after a paste).
var leftInBoxIfTyped = "possibly"
var leftInBoxNote = "text left in the composer, not sent: it is left alone"

func refuse(_ stage: String, _ problem: String) -> Never {
    if let w = restoreMinimized {
        out("minimizing Desktop's window again: \(axError(AXUIElementSetAttributeValue(w, kAXMinimizedAttribute as CFString, kCFBooleanTrue)))")
        restoreMinimized = nil
    }
    out("refused at \(stage): \(problem)")
    if typedNotSent { out(leftInBoxNote) }
    out("RESULT \(CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "?") refused-at=\(stage) reason=\(quote(problem, 160)) left-in-box=\(typedNotSent ? leftInBoxIfTyped : "no")")
    exit(4)
}

/// Why the composer does not count as empty, or nil. Never prints what it holds.
func draftProblem(_ box: AXUIElement) -> String? {
    let v = boxValue(box)
    return composerEmpty(v) ? nil : "the composer is not empty (\(v.count) characters): it may hold a draft of the user's"
}

/// The whole gate: hooks first, then the screen (so the screen read is the latest thing before the
/// action), and (after the first) the same message box. With `empty`, the composer must be empty
/// (every gate before typing). Exits on failure.
func gate(_ app: AXUIElement, _ o: Options, stage: String, box: AXUIElement? = nil, empty: Bool = false) -> Screen {
    if let p = hookIdle(o) { refuse(stage, p) }
    let s = screen(app, o)
    if let p = s.screenProblem { refuse(stage, p) }
    if let box, !CFEqual(box, s.messageBoxes[0].el) { refuse(stage, "the message box is not the same element as at the first gate") }
    if empty, let p = draftProblem(s.messageBoxes[0].el) { refuse(stage, p) }
    if empty, let check = emptyScreenCheck, let p = check(s) { refuse(stage, p) }
    return s
}

/// More reasons an empty-composer gate refuses, read from the same screen (RPL-P7 sets it: an
/// attachment already in the composer). nil here, so RPL-P5 is unchanged.
var emptyScreenCheck: ((Screen) -> String?)?

func confirm(_ o: Options, _ question: String) -> Bool {
    if o.yes { return true }
    // On stderr: the driver captures stdout line by line, and a prompt has no newline.
    FileHandle.standardError.write("\(question) [y/N] ".data(using: .utf8)!)
    guard let answer = readLine()?.trimmingCharacters(in: .whitespaces).lowercased() else { return false }
    return answer == "y" || answer == "yes"
}

// MARK: - Commands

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
        if n.isDialog { bits.append("(DIALOG)") }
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
    out("window frame: \(rect(t.frame))")
    out("web areas: \(t.areas.count)")
    for a in t.areas {
        let u = t.nodes[a.index].url
        out("  \(a.shown ? "shown" : "NOT shown (ignored for the session)"): frame=\(rect(a.frame)) url=\(u.isEmpty ? "(none)" : redactURL(u, o))")
    }
    for title in [o.title, o.otherTitle] {
        let hits = t.nodes.filter { $0.trimmed == title }
        let side = hits.filter { $0.inSidebar && !$0.hidden }
        let rows = t.distinct(side)
        let outShown = hits.filter { !$0.inSidebar && !$0.hidden }
        out("title \(quote(title)): \(rows.count) sidebar row(s) from \(side.count) element(s), \(t.distinct(outShown).count) outside from \(outShown.count) element(s), \(hits.filter { $0.hidden }.count) in web areas not shown")
        for r in rows { out("  sidebar row: \(describe(r))") }
        for n in outShown { out("  outside: \(describe(n))") }
    }
    out("message boxes outside the sidebar: \(s.messageBoxes.count)")
    for b in s.messageBoxes { out("  box: \(boxDetails(b)) composer=\(b.classes.contains("ProseMirror")) in-\(s.wantTitle)-web-area=\(s.inWantedArea(b))") }
    for b in s.ignoredBoxes { out("  ignored (\(b.isFindInPage ? "find in page" : "web area not shown")): \(describe(b)) placeholder=\(quote(b.placeholder))") }
    out("dialogs outside the sidebar: \(s.dialogs.count)")
    for d in s.dialogs { out("  dialog: \(describe(d)) buttons inside: \(s.buttons.filter { $0.inDialog }.count)") }
    out("send buttons: \(s.sendButtons.count)")
    for b in s.sendButtons { out("  \(buttonDetails(b))") }
    out("stop buttons (busy): \(s.stopButtons.count)")
    for b in s.stopButtons { out("  \(buttonDetails(b))") }
    out("permission buttons: \(s.permissionButtons.count)")
    for b in s.permissionButtons { out("  \(buttonDetails(b))") }
    let others = s.buttons.filter { !matches(sendPattern, $0.label) && !matches(stopPattern, $0.label) && !matches(permissionPattern, $0.label) && !matches(questionPattern, $0.label) }
    if s.sidebarFound && s.sessionProblem == nil {
        // Labels only when the sidebar is fenced off and the probe session is on screen.
        out("other buttons outside the sidebar: \(others.count)")
        for b in others.prefix(60) { out("  \(buttonDetails(b))") }
    } else {
        out("other buttons: \(others.count) (labels not printed: the sidebar was not found or the probe session is not on screen)")
    }
    out("evidence for \(s.wantTitle): \(s.evidence); against: \(s.against.isEmpty ? "none" : s.against.joined(separator: "; "))")
    let hooks = s.wantTitle == o.title ? (hookIdle(o) ?? "idle") : "n/a"
    out("RESULT locate session=\(s.sessionProblem == nil ? "probe-on-screen" : "NOT: " + s.sessionProblem!) screen-gate=\(s.screenProblem.map { quote($0, 120) } ?? "PASS") hooks=\(quote(hooks, 100)) dialogs=\(s.dialogs.count) permission-buttons=\(s.permissionButtons.count) busy=\(!s.stopButtons.isEmpty) evidence=\(s.evidence.replacingOccurrences(of: " ", with: "_"))")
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
    out("before: frontmost=\(frontBefore) desktop-hidden=\(hiddenBefore) minimized=\(before.tree.minimized) \(target)-shown=\(before.sessionProblem == nil) window-title=\(redactTitle(before.tree.windowTitle, o))")
    let url = "claude://code/continue?session=\(id)"
    let start = Date()
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/bin/open")
    p.arguments = ["-g", url]
    do { try p.run() } catch { fail("open failed: \(error)") }
    p.waitUntilExit()
    out("open -g claude://code/continue?session=<\(target)-id> exit \(p.terminationStatus) after \(ms(start)) ms")
    var shownAt: Int?
    var titleAt: Int?
    var frontChanged: Int?
    var last = before
    while Date().timeIntervalSince(start) < 6 {
        if frontChanged == nil && frontmost() != frontBefore { frontChanged = ms(start) }
        last = screen(app, o, target: target)
        if titleAt == nil && last.e0 && last.against.isEmpty { titleAt = ms(start) }
        if last.sessionProblem == nil { shownAt = ms(start); break }
        usleep(150_000)
    }
    usleep(500_000)
    if frontChanged == nil && frontmost() != frontBefore { frontChanged = ms(start) }
    out("after: frontmost=\(frontmost()) desktop-hidden=\(claude.isHidden) minimized=\(last.tree.minimized) window-title=\(redactTitle(last.tree.windowTitle, o))")
    out("RESULT link target=\(target) shown-by-id=\(shownAt != nil ? "yes" : "no") after-ms=\(shownAt.map(String.init) ?? "-") window-title-matched-ms=\(titleAt.map(String.init) ?? "-") evidence=\(last.evidence.replacingOccurrences(of: " ", with: "_")) problem=\(last.sessionProblem.map { quote($0, 80) } ?? "none") frontmost-before=\(frontBefore) frontmost-after=\(frontmost()) front-changed-ms=\(frontChanged.map(String.init) ?? "-") hidden-before=\(hiddenBefore) hidden-after=\(claude.isHidden)")
}

func boxValue(_ box: AXUIElement) -> String { str(box, kAXValueAttribute) ?? "" }

/// Did the probe session report UserPromptSubmit with exactly this text since `since`? Polled for up
/// to `seconds`. The session's hooks are the delivery record: Desktop's AX tree goes stale while it is
/// hidden or minimized (H1 to H4).
func hookSeen(_ o: Options, _ text: String, since: TimeInterval, seconds: Double = 5) -> Bool {
    guard let script = o.idleScript, let session = o.probeSession else { return false }
    let start = Date()
    repeat {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: "/usr/bin/python3")
        p.arguments = ["-I", script, "hook-seen", session, text, String(since)]
        p.standardOutput = FileHandle.nullDevice
        p.standardError = FileHandle.nullDevice
        if (try? p.run()) != nil {
            p.waitUntilExit()
            if p.terminationStatus == 0 { return true }
        }
        usleep(250_000)
    } while Date().timeIntervalSince(start) < seconds
    return false
}

/// The window is on screen (not minimized, app not hidden): only then is the AX tree fresh enough to
/// act on what it reads back.
func windowShown(_ claude: NSRunningApplication, _ window: AXUIElement?) -> Bool {
    guard let window else { return false }
    return !claude.isHidden && !(flag(window, kAXMinimizedAttribute) ?? true)
}

func cmdSendAX(_ o: Options) {
    requireTrusted()
    guard let text = o.positional.first, !text.isEmpty else { fail("usage: send-ax TEXT [--method value|selectedtext] [--unminimize] [--focus|--no-focus]") }
    guard o.method == "value" || o.method == "selectedtext" else { fail("--method is value or selectedtext") }
    // After a restore the composer may have no caret for AXSelectedText to insert at (H5): focus it
    // and put the caret at the end first. On by default with --unminimize.
    let focusFirst = o.focus ?? o.unminimize
    let (claude, app) = requireClaude()
    let frontBefore = frontmost()
    var fronts = [frontBefore]
    // Hooks first, then the screen: the gate checks the hooks before it reads anything.
    let first = gate(app, o, stage: "first-gate", empty: true)
    var box = first.messageBoxes[0].el
    let window = first.tree.window
    let minimizedBefore = window.flatMap { flag($0, kAXMinimizedAttribute) } ?? false
    let hiddenBefore = claude.isHidden
    out("gate: PASS (\(first.evidence)); minimized=\(minimizedBefore) hidden=\(hiddenBefore)")
    if minimizedBefore && !o.unminimize { out("note: Desktop is minimized; typed text did not land in that state (H3), and what lands may stay in the composer unsent") }
    let unminimizing = o.unminimize && minimizedBefore
    let question = unminimizing
        ? "Restore Desktop's minimized window (no activation), type \(quote(text)) into the session on screen (\(o.title)), press Send and minimize it again?"
        : "Type \(quote(text)) into the session on screen (\(o.title)) through AX and press Send?"
    guard confirm(o, question) else { out("RESULT send-ax cancelled"); exit(1) }
    let start = Date()
    let since = start.timeIntervalSince1970
    _ = gate(app, o, stage: "after-confirm", box: box, empty: true)
    var restoredMs: Int?
    var readyMs: Int?
    var repinned = false
    if unminimizing, let window {
        // Until the window is minimized again, Ctrl+C and the like are ignored: an interrupted run
        // would leave it restored. refuse() minimizes it again.
        for sig in [SIGINT, SIGTERM, SIGHUP, SIGQUIT, SIGTSTP, SIGPIPE] { signal(sig, SIG_IGN) }
        let r = AXUIElementSetAttributeValue(window, kAXMinimizedAttribute as CFString, kCFBooleanFalse)
        out("set AXMinimized=false: \(axError(r))")
        guard r == .success else { refuse("unminimize", "AXMinimized could not be set (\(axError(r)))") }
        restoreMinimized = window
        let t = Date()
        while Date().timeIntervalSince(t) < 3 && (flag(window, kAXMinimizedAttribute) ?? true) {
            fronts.append(frontmost())
            usleep(50_000)
        }
        guard !(flag(window, kAXMinimizedAttribute) ?? true) else { refuse("after-unminimize", "the window was still minimized after 3 s") }
        restoredMs = ms(t)
        // The tree read while minimized is stale: wait for the restored window's tree to settle, then
        // gate on a fresh read.
        var fresh: Screen?
        var why = "no fresh read"
        usleep(300_000)
        while Date().timeIntervalSince(t) < 3.5 {
            fronts.append(frontmost())
            let idle = hookIdle(o)
            let s = screen(app, o)
            let problem = idle ?? s.screenProblem ?? draftProblem(s.messageBoxes[0].el)
            if problem == nil { fresh = s; break }
            why = problem!
            usleep(150_000)
        }
        guard let fresh else { refuse("after-unminimize", "the restored window did not pass the gate within 3.5 s (\(why))") }
        readyMs = ms(t)
        if !CFEqual(fresh.messageBoxes[0].el, box) {
            // The composer may be a new element after the restore. The gate just checked the new one
            // (one ProseMirror composer, in the probe session's web area); pin it unless the old one
            // is still in the tree.
            if fresh.tree.nodes.contains(where: { CFEqual($0.el, box) }) { refuse("after-unminimize", "the message box changed and the old one is still there") }
            box = fresh.messageBoxes[0].el
            repinned = true
        }
        out("window restored after \(restoredMs!) ms, gate passed after \(readyMs!) ms\(repinned ? " (message box re-pinned)" : "")")
    }
    fronts.append(frontmost())
    _ = gate(app, o, stage: "before-set", box: box, empty: true)
    var focusSet = "n/a"
    var rangeSet = "n/a"
    var focusedAfter = "n/a"
    if focusFirst {
        // Focus inside Desktop only: no activation, the front app stays as it is.
        focusSet = axError(AXUIElementSetAttributeValue(box, kAXFocusedAttribute as CFString, kCFBooleanTrue))
        if settable(box, kAXSelectedTextRangeAttribute) {
            var range = CFRange(location: (boxValue(box) as NSString).length, length: 0)
            if let v = AXValueCreate(.cfRange, &range) {
                rangeSet = axError(AXUIElementSetAttributeValue(box, kAXSelectedTextRangeAttribute as CFString, v))
            }
        } else {
            rangeSet = "not-settable"
        }
        usleep(150_000)
        focusedAfter = "\(flag(box, kAXFocusedAttribute).map { String($0) } ?? "?")"
        fronts.append(frontmost())
        out("focus: set=\(focusSet) caret-to-end=\(rangeSet) focused-after=\(focusedAfter)")
        _ = gate(app, o, stage: "after-focus", box: box, empty: true)
    }
    let attribute = o.method == "value" ? kAXValueAttribute : kAXSelectedTextAttribute
    let setResult = AXUIElementSetAttributeValue(box, attribute as CFString, text as CFString)
    typedNotSent = true
    out("set \(attribute): \(axError(setResult)) after \(ms(start)) ms")
    usleep(300_000)
    var readBack = boxValue(box)
    // Just after a restore the renderer may lag: give the read-back up to 1 s more.
    let lag = Date()
    while unminimizing && !holdsExactly(readBack, text) && Date().timeIntervalSince(lag) < 1 {
        usleep(150_000)
        readBack = boxValue(box)
    }
    out("message box now holds exactly the text (AX read-back, stale when the window is not shown): \(holdsExactly(readBack, text)) (length \(readBack.count))")
    var beforePress = gate(app, o, stage: "before-press", box: box)
    // Likewise the Send button, which shows only once the box has text: up to 1 s more of fresh trees.
    while unminimizing && beforePress.sendButtons.isEmpty && Date().timeIntervalSince(lag) < 2 {
        usleep(150_000)
        beforePress = gate(app, o, stage: "before-press", box: box)
    }
    var pressResult = "no-send-button"
    let sends = beforePress.sendButtons
    if sends.count > 1 || (sends.count == 1 && !beforePress.inWantedArea(sends[0])) {
        pressResult = "not-pressed-\(sends.count)-send-buttons-or-outside-the-probe-web-area"
    } else if let send = sends.first {
        out("send button: \(buttonDetails(send))")
        pressResult = axError(AXUIElementPerformAction(send.el, kAXPressAction as CFString))
        out("AXPress send: \(pressResult) after \(ms(start)) ms")
    }
    fronts.append(frontmost())
    let confirmed = hookSeen(o, text, since: since)
    if confirmed { typedNotSent = false }
    fronts.append(frontmost())
    let end = screen(app, o)
    let left = boxValue(box)
    // Never take text out of the composer: report it and leave it alone.
    var leftInBox = "no"
    if !confirmed {
        leftInBox = !windowShown(claude, window) ? "unknown-window-not-shown" : (composerEmpty(left) ? "no" : "yes")
        if leftInBox != "no" { out("text left in the composer, not sent (\(leftInBox)): it is left alone") }
    }
    var reminimized = "n/a"
    if let w = restoreMinimized {
        reminimized = axError(AXUIElementSetAttributeValue(w, kAXMinimizedAttribute as CFString, kCFBooleanTrue))
        restoreMinimized = nil
        usleep(400_000)
    }
    fronts.append(frontmost())
    let minimizedAfter = window.flatMap { flag($0, kAXMinimizedAttribute) } ?? false
    let changed = fronts.contains { $0 != frontBefore }
    out("RESULT send-ax method=\(o.method) typed-via=\(attribute) unminimize=\(o.unminimize) focus=\(focusFirst) focus-set=\(focusSet) range-set=\(rangeSet) focused-after=\(focusedAfter) hook-confirmed=\(confirmed) set=\(axError(setResult)) text-in-box=\(holdsExactly(readBack, text)) press=\(pressResult) box-emptied=\(composerEmpty(left)) turn-started=\(!end.stopButtons.isEmpty) left-in-box=\(leftInBox) minimized-before=\(minimizedBefore) minimized-after=\(minimizedAfter) reminimized=\(reminimized) hidden-before=\(hiddenBefore) hidden-after=\(claude.isHidden) window-restored-ms=\(restoredMs.map(String.init) ?? "-") gate-ready-ms=\(readyMs.map(String.init) ?? "-") box-repinned=\(repinned) frontmost-before=\(frontBefore) frontmost-after=\(frontmost()) front-changed-during=\(changed) front-samples=\(fronts.count) total-ms=\(ms(start))")
}

func cmdPress(_ o: Options) {
    requireTrusted()
    guard let label = o.positional.first, !label.isEmpty else { fail("usage: press LABEL") }
    if matches(permissionPattern, label) { fail("refusing: \(quote(label)) looks like a permission answer; this probe never presses those") }
    let (claude, app) = requireClaude()
    let want = label.trimmingCharacters(in: .whitespaces).lowercased()
    func find(_ s: Screen, _ stage: String) -> Node {
        let found = s.buttons.filter { $0.trimmed.lowercased() == want }
        guard found.count == 1 else { refuse(stage, "\(found.count) buttons labelled \(quote(label)) outside the sidebar (want exactly 1)") }
        if found[0].inDialog { refuse(stage, "the button is inside a dialog") }
        if !s.inWantedArea(found[0]) { refuse(stage, "the button is not in the \(o.title) session's web area") }
        return found[0]
    }
    let first = gate(app, o, stage: "first-gate")
    let box = first.messageBoxes[0].el
    let firstButton = find(first, "first-gate")
    let button = firstButton.el
    let sentText = firstButton.trimmed
    out("gate: PASS (\(first.evidence)); button: \(buttonDetails(firstButton))")
    guard confirm(o, "Press \(quote(label)) in the session on screen (\(o.title))?") else { out("RESULT press cancelled"); exit(1) }
    let frontBefore = frontmost()
    let start = Date()
    let since = start.timeIntervalSince1970
    _ = gate(app, o, stage: "after-confirm", box: box)
    let again = gate(app, o, stage: "before-press", box: box)
    guard CFEqual(find(again, "before-press").el, button) else { refuse("before-press", "the button is not the same element as at the first gate") }
    let r = AXUIElementPerformAction(button, kAXPressAction as CFString)
    let confirmed = hookSeen(o, sentText, since: since)
    let end = screen(app, o)
    out("RESULT press label=\(quote(label)) press=\(axError(r)) hook-confirmed=\(confirmed) turn-started=\(!end.stopButtons.isEmpty) button-still-there=\(end.buttons.contains { $0.trimmed.lowercased() == want }) frontmost-before=\(frontBefore) frontmost-after=\(frontmost()) desktop-hidden=\(claude.isHidden) total-ms=\(ms(start))")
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
    let first = gate(app, o, stage: "first-gate", empty: true)
    let box = first.messageBoxes[0].el
    out("gate: PASS (\(first.evidence))")
    guard confirm(o, "Bring Claude to the front, paste \(quote(text)) into the session on screen (\(o.title)), press Return and give the front back?") else { out("RESULT send-paste cancelled"); exit(1) }
    _ = gate(app, o, stage: "after-confirm", box: box, empty: true)
    // From here until the clipboard and the front are given back, Ctrl+C and the like are ignored:
    // an interrupted run would leave the clipboard replaced and Claude in front. It takes seconds.
    for sig in [SIGINT, SIGTERM, SIGHUP, SIGQUIT, SIGTSTP, SIGPIPE] { signal(sig, SIG_IGN) }
    let previous = NSWorkspace.shared.frontmostApplication
    let frontBefore = previous?.bundleIdentifier ?? "?"
    let saved = savePasteboard()
    var stage = "start"
    var pasted = false
    var frontAt: Date?
    let start = Date()
    func finish(_ ok: Bool, _ note: String) -> Never {
        restorePasteboard(saved)
        if let previous, previous.bundleIdentifier != claudeBundleID { previous.activate() }
        let frontMs = frontAt.map { ms($0) } ?? 0
        usleep(900_000)
        let left = boxValue(box)
        let busy = !screen(app, o).stopButtons.isEmpty
        if !ok && pasted && !composerEmpty(left) { out("text left in the composer, not sent: it is left alone") }
        out("RESULT send-paste sent=\(ok) stage=\(stage) note=\(quote(note, 120)) box-emptied=\(composerEmpty(left)) turn-started=\(busy) frontmost-before=\(frontBefore) frontmost-after=\(frontmost()) desktop-front-ms=\(frontMs) total-ms=\(ms(start)) clipboard-restored=true")
        exit(ok ? 0 : 4)
    }
    func check(_ name: String) {
        stage = name
        if let p = hookIdle(o) { finish(false, "gate failed: \(p)") }
        let s = screen(app, o)
        if let p = s.screenProblem { finish(false, "gate failed: \(p)") }
        if !CFEqual(s.messageBoxes[0].el, box) { finish(false, "gate failed: the message box is not the same element") }
        if frontmost() != claudeBundleID { finish(false, "Claude is no longer the front app") }
        if !focusedIs(app, box) { finish(false, "the message box lost focus") }
        if let p = draftProblem(box) { finish(false, "gate failed: \(p)") }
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
    stage = "focus"
    let focusResult = AXUIElementSetAttributeValue(box, kAXFocusedAttribute as CFString, kCFBooleanTrue)
    usleep(150_000)
    guard focusedIs(app, box) else { finish(false, "the message box did not take focus (\(axError(focusResult)))") }
    check("before-paste")
    key(9, command: true) // Cmd+V
    pasted = true
    usleep(250_000)
    stage = "before-return"
    let idle = hookIdle(o)
    let s = screen(app, o)
    let problem = idle ?? s.screenProblem ?? (CFEqual(s.messageBoxes[0].el, box) ? nil : "the message box is not the same element")
        ?? (frontmost() == claudeBundleID ? nil : "Claude is no longer the front app")
        ?? (focusedIs(app, box) ? nil : "the message box lost focus")
        ?? (holdsExactly(boxValue(box), text) ? nil : "the message box does not hold exactly the pasted text")
    // Never take text back out: finish() reports what is left.
    if let problem { finish(false, "gate failed before Return: \(problem)") }
    key(36) // Return
    usleep(300_000)
    stage = "done"
    finish(true, "pasted and pressed Return in \(ms(start)) ms")
}

/// The gate's pure parts, without Accessibility: `rpl5-ax selftest`.
func cmdSelftest() {
    var failed = 0
    func expect(_ name: String, _ ok: Bool) {
        out("\(ok ? "ok  " : "FAIL") \(name)")
        if !ok { failed += 1 }
    }
    // 0 sidebar, 1 row A (button), 2 text in A, 3 row B (link), 4 text in B, 5 a project row holding B.
    // parents: 1→0, 2→1, 5→0, 3→5, 4→3
    let parents = [-1, 0, 1, 5, 3, 0]
    expect("a row's own name and its text child are one row", distinctKeys([1, 1], parents: parents) == [1])
    expect("two rows stay two", distinctKeys([1, 3], parents: parents).count == 2)
    expect("a text with no row inside a counted element merges", distinctKeys([1, 2], parents: parents) == [1])
    expect("a row nested in a matching row merges", distinctKeys([5, 3], parents: parents) == [5])
    let w = CGRect(x: 100, y: 100, width: 1200, height: 800)
    expect("a web area inside the window is shown", areaShown(CGRect(x: 360, y: 140, width: 940, height: 760), window: w))
    expect("a zero-size web area is not", !areaShown(CGRect(x: 360, y: 140, width: 0, height: 0), window: w))
    expect("a web area off the window is not", !areaShown(CGRect(x: -5000, y: -5000, width: 940, height: 760), window: w))
    expect("an unreadable frame counts as shown", areaShown(nil, window: w))
    expect("an unreadable window counts every area as shown", areaShown(CGRect(x: -5000, y: 0, width: 9, height: 9), window: nil))
    expect("permission pattern still catches Allow", matches(permissionPattern, "Allow once"))
    expect("send pattern does not catch Submit", !matches(sendPattern, "Submit"))
    expect("question pattern catches Skip and Submit", matches(questionPattern, " Skip ") && matches(questionPattern, "Submit"))
    expect("question pattern leaves Send and Yes alone", !matches(questionPattern, "Send") && !matches(questionPattern, "Yes"))
    expect("an empty composer (a newline) counts as empty", composerEmpty("\n") && composerEmpty(""))
    expect("a draft does not count as empty", !composerEmpty("my draft"))
    expect("a draft plus the text is not exactly the text", !holdsExactly("my draft yes", "yes") && holdsExactly("yes\n", "yes"))
    out("RESULT selftest failed=\(failed)")
    exit(failed == 0 ? 0 : 1)
}

func cmdAXOff(_ o: Options) {
    guard let app = claudeApp() else { out("Claude Desktop is not running"); return }
    let r = AXUIElementSetAttributeValue(appElement(app), "AXManualAccessibility" as CFString, kCFBooleanFalse)
    out("AXManualAccessibility off: \(axError(r))")
}

if CommandLine.arguments.dropFirst().first == "selftest" { cmdSelftest() }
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
