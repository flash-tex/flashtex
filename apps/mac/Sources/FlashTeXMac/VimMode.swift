import AppKit
import Observation

/// Vim keybinding emulation for the source editor: a modal state machine the
/// editor text view (`CompletingTextView`, Completion.swift) consults from
/// `keyDown` when the "Vim keybindings" preference (EditorPreferences.swift,
/// default off) is on. Off, nothing here runs and the editor keys are exactly
/// what they were.
///
/// Boundaries, on purpose:
/// - Normal and visual mode own every key that reaches them: a key with no
///   mapping is consumed doing nothing (as in Vim), never handed back to the
///   editor — falling through would type the character into the document.
///   Deliberate exceptions that never reach the state machine: ⌘- and
///   ⌥-chords, arrows, Home/End and Page keys (`Key.init(event:)` declines
///   them so menu shortcuts and plain navigation keep working).
/// - Insert mode intercepts only Esc / ⌃[ (and only when no marked text
///   exists); every other key takes the editor's normal path, so input
///   methods, dead keys, completion, snippets and signature help are untouched.
/// - ⌘-shortcuts are never intercepted in any mode (⌘Z, ⌘S, ⌘F keep working).
/// - Every buffer change goes through `insertText(_:replacementRange:)`, the
///   same reviewed edit path as typing (delegate `shouldChangeText`,
///   `didChangeText`, the owner's `textDidChange`), so the model, undo
///   manager and diagnostics see Vim edits as ordinary edits. Undo/redo (`u`,
///   ⌃R) are the editor's own undo manager; an insert session is one step
///   because coalescing is broken at its boundaries.
/// - Because insert-mode typing is *not* Vim's edit path, marks and the
///   jumplist are adjusted from the editor storage's `didProcessEditing`
///   notification (`observeStorage`), the one point every change to the
///   buffer passes through, rather than from the edit sites themselves.
/// - `:` commands that need the app (`:w`, `:q`, `:e`, `:set nu`) are handed
///   to `exCommandHandler` (wired by the owner to `ShellModel`); `:%s` and
///   `:noh` act on the buffer directly.
///
/// Positions are UTF-16 offsets into the text view's storage, like every
/// other editor helper. The caret in normal mode sits *on* a character
/// (offset = that character's index), so `x` deletes `[caret, caret+1)` and
/// `$` lands on the last character of the line, not after it.
@MainActor
final class VimMode {
    enum Mode: Equatable {
        case normal, insert, visual, visualLine, replace

        var indicator: String {
            switch self {
            case .normal: "-- NORMAL --"
            case .insert: "-- INSERT --"
            case .visual: "-- VISUAL --"
            case .visualLine: "-- VISUAL LINE --"
            case .replace: "-- REPLACE --"
            }
        }
    }

    /// One keystroke as the state machine sees it (built from an `NSEvent`
    /// by `Key.init(event:)`, or directly by tests and `.` repeat).
    struct Key: Equatable {
        var char: Character?
        var control = false
        var escape = false
        var `return` = false
        var backspace = false

        static func c(_ ch: Character) -> Key { Key(char: ch) }
        static func ctrl(_ ch: Character) -> Key { Key(char: ch, control: true) }
        static let esc = Key(escape: true)
        static let enter = Key(return: true)
        static let delete = Key(backspace: true)

        init(char: Character? = nil, control: Bool = false, escape: Bool = false, return: Bool = false, backspace: Bool = false) {
            self.char = char; self.control = control; self.escape = escape; self.return = `return`; self.backspace = backspace
        }

        /// nil for events Vim never handles (⌘/⌥ shortcuts, function keys, arrows).
        init?(event: NSEvent) {
            let mods = event.modifierFlags.intersection([.command, .option, .control, .shift])
            if mods.contains(.command) || mods.contains(.option) { return nil }
            switch event.keyCode {
            case 53: self = .esc; return
            case 36, 76: self = .enter; return
            case 51: self = .delete; return
            case 123, 124, 125, 126, 115, 119, 116, 121: return nil // arrows, Home/End, Page: the editor's own
            case 48: self.init(char: "\t"); return // Tab: a no-op key in normal/visual, the editor's own in insert
            default: break
            }
            if mods.contains(.control) {
                guard let ch = event.charactersIgnoringModifiers?.first else { return nil }
                if ch == "[" { self = .esc; return }
                self.init(char: Character(ch.lowercased()), control: true)
                return
            }
            guard let ch = event.characters?.first else { return nil }
            if ch.isNewline { self = .enter; return } // ⌃M and friends: Return by another key code
            self.init(char: ch)
        }
    }

    /// Commands that need the application (the owner wires them to the shell
    /// model). The handler returns a status message, or nil when it acted silently.
    enum ExCommand: Equatable {
        case write
        case quit(force: Bool)
        case writeQuit
        case edit(String)
        case setNumber(Bool)
    }

    enum Operator: Equatable { case delete, change, yank, indent, outdent, lowercase, uppercase, toggleCase, format }

    private enum Pending: Equatable {
        case none
        case find(forward: Bool, till: Bool)
        case g
        case replaceChar
        case mark
        case jumpMark(exact: Bool)
        case textObject(inner: Bool)
        case register
        /// After `q`: the register a macro is recorded into (#2789).
        case macroRecord
        /// After `@`: the register whose macro is played.
        case macroPlay
        case z
        case capitalZ
    }

    struct Register: Equatable {
        var text: String
        var linewise: Bool
    }

    /// What the editor pane's Vim status line shows (`VimStatusLine`, ContentView.swift).
    @Observable
    final class Status {
        static let shared = Status()
        /// nil while Vim keybindings are off.
        var indicator: String?
        /// The command line being typed (`:wq`, `/pattern`), or a message.
        var commandLine: String?
    }

    /// Every live `VimMode` — one per editor view that has ever consulted
    /// Vim — held weakly, so a closed editor drops out by itself.
    /// `Status.shared` is a singleton but the truth behind it is per-view,
    /// and this is what lets it be re-derived (and the preference applied in
    /// both directions) instead of being left to whichever view happens to
    /// still be observing the preference.
    private static let liveModes = NSHashTable<VimMode>.weakObjects()

    /// Whether Vim is switched on for this view (what the status line is
    /// derived from). Distinct from `mode`, which is the modal state *while*
    /// it is on.
    private var isOn = false

    /// Whether this view follows the global preference (rather than pinning
    /// Vim per-view through `vimEnabledOverride`, which tests use).
    private var followsPreference: Bool { (textView as? CompletingTextView)?.vimEnabledOverride == nil }

    /// The `vimKeybindings` preference changed. Called by the preference
    /// itself (EditorPreferences.swift), not by a view observation: turning
    /// Vim off while no editor is alive to observe used to leave
    /// `Status.shared` at `-- NORMAL --` for the rest of the process, so the
    /// next editor opened showed a phantom status row with Vim off.
    ///
    /// Applied in both directions, so the preference reaches views whether
    /// or not a coordinator happens to be observing it. Views that pin Vim
    /// per-view are deliberately left alone, and the status line is
    /// re-derived from whatever is on afterwards — a render gate on the
    /// preference inside `VimStatusLine` would have been the obvious fix and
    /// would break every test that uses `vimEnabledOverride`.
    static func preferenceDidChange(to on: Bool) {
        for mode in liveModes.allObjects where mode.followsPreference {
            (mode.textView as? CompletingTextView)?.applyVimPreference(on)
        }
        refreshSharedStatus()
    }

    /// Re-derives `Status.shared` from the views that still have Vim on;
    /// with none left the status line goes away entirely.
    /// The key window's editor speaks for it (#2817): the status line is one
    /// app-wide value, and showed whichever window changed it last.
    static func refreshSharedStatus(keyWindow: NSWindow? = NSApp?.keyWindow) {
        let on = liveModes.allObjects.filter { $0.isOn }
        let inKey = keyWindow.map { w in on.filter { $0.textView?.window === w } } ?? []
        let pick = inKey.first(where: { $0.textView.map { $0.window?.firstResponder === $0 } ?? false }) ?? inKey.first ?? on.first
        if let mode = pick {
            mode.publish()
        } else {
            Status.shared.indicator = nil
            Status.shared.commandLine = nil
        }
    }

    weak var textView: NSTextView?
    var exCommandHandler: ((ExCommand) -> String?)?
    /// Called after every handled key (mode changes, caret shape, status).
    var onStateChange: (() -> Void)?

    private(set) var mode: Mode = .normal {
        didSet {
            // Leaving visual (any way: Esc, an operator, a mouse click)
            // remembers the selection for `gv`.
            if oldValue == .visual || oldValue == .visualLine, mode != .visual, mode != .visualLine {
                lastVisual = (visualAnchor, visualHead, oldValue == .visualLine)
            }
            if oldValue == .insert, mode != .insert { closeInsertUndoGroup() }
        }
    }

    // MARK: one undo step per insert session (#2690)

    /// The undo manager holding the open insert session's group.
    private weak var insertUndoManager: UndoManager?
    /// Leaving insert found a nested group still open (a linked
    /// `\begin`/`\end` rename): the session's group closes once it has.
    private var insertUndoClosePending = false

    /// Called before every text change (`CompletingTextView.shouldChangeText`).
    /// AppKit's typing coalescing ends whenever the caret moves by itself:
    /// an auto-closed `$…$` or `{…}` (the caret is put back between the
    /// pair), stepping over a closer. So an insert session became several
    /// undo steps and `u` peeled it back a few characters at a time, leaving
    /// half a formula. The session's changes go in one explicit group
    /// instead, opened at its first change (in a fresh event, so no per-event
    /// group is open) with per-event grouping off until insert mode ends.
    func willChangeText() {
        guard let manager = textView?.undoManager else { return }
        if insertUndoClosePending { closeInsertUndoGroup() }
        // A change that is not recorded (a project edit registers its own step)
        // is not the session's. A group begun now would not open either, and
        // would leave per-event grouping off: the next registration raises.
        guard isOn, mode == .insert, manager.isUndoRegistrationEnabled else { return }
        if let open = insertUndoManager {
            // An undo inside the session (Edit ▸ Undo) closed the group;
            // the typing after it goes in a new one.
            if open === manager, manager.groupingLevel == 0 { manager.beginUndoGrouping() }
            return
        }
        guard manager.groupsByEvent, manager.groupingLevel == 0 else { return }
        manager.groupsByEvent = false
        manager.beginUndoGrouping()
        insertUndoManager = manager
    }

    /// `o`/`O`, `c{motion}`, `cc`/`S`, `C`, `s`: the edit made before insert
    /// mode belongs to the session's undo step, as in Vim (#2740: `o`,
    /// typing, Esc took two `u`, the first leaving the opened line). The
    /// session's group opens before that edit, as `willChangeText` opens
    /// it at a plain session's first change.
    private func openInsertUndoGroup() {
        guard isOn, insertUndoManager == nil, let manager = textView?.undoManager,
              manager.groupsByEvent, manager.groupingLevel == 0 else { return }
        manager.groupsByEvent = false
        manager.beginUndoGrouping()
        insertUndoManager = manager
    }

    /// Whether an insert session's undo group is open (Edit ▸ Undo must close it first).
    var insertUndoGroupOpen: Bool { insertUndoManager != nil }

    func closeInsertUndoGroup() {
        guard let manager = insertUndoManager else { insertUndoClosePending = false; return }
        if manager.groupingLevel > 1 { insertUndoClosePending = true; return }
        if manager.groupingLevel == 1 { manager.endUndoGrouping() }
        manager.groupsByEvent = true
        insertUndoManager = nil
        insertUndoClosePending = false
    }
    private var count: Int?
    private var pendingOperator: Operator?
    private var operatorCount: Int?
    private var pending: Pending = .none
    /// The Mac's own clipboard (`"+`, `"*`) and search text (`/`, `?`, `*`,
    /// `#`). Tests put private ones here: the shared ones are the user's.
    var clipboard = NSPasteboard.general
    var searchPasteboard = NSPasteboard(name: .find)
    private var register: Register?
    private var namedRegisters: [Character: Register] = [:]
    private var selectedRegister: Character?
    /// The register a macro is being recorded into (`qa` … `q`), and the
    /// keys so far (#2789: `q` was dropped and `a` then appended).
    private var macroRegister: Character?
    private var macroKeys: [Key] = []
    /// Recorded macros by register, and the last one played (`@@`).
    private var macros: [Character: [Key]] = [:]
    private var lastMacro: Character?
    private var macroDepth = 0
    /// Replace mode (`R`): where it began, and the characters it replaced,
    /// in order, so Backspace puts them back.
    private var replaceStart: Int?
    private var replacedChars: [String?] = []
    private var marks: [Character: Int] = [:]
    /// `C-o`/`C-i`: positions before a "big" jump (`G`, `gg`, `%`, a mark
    /// jump, or a search), oldest first. `jumpIndex == jumps.count` means
    /// "at the newest position, nothing to redo".
    private var jumps: [Int] = []
    private var jumpIndex = 0
    /// `:set textwidth=N` (`gq`'s wrap column); Vim's own default.
    private var textWidth = 79
    private var lastFind: (char: Character, forward: Bool, till: Bool)?
    private(set) var lastSearch: (pattern: String, forward: Bool)?
    private var visualAnchor = 0
    /// The last visual selection (anchor, head, linewise), for `gv`.
    private var lastVisual: (anchor: Int, head: Int, line: Bool)?
    private var preferredColumn: Int?
    /// Column kept across `gj`/`gk`, counted from the start of the *visual*
    /// row rather than the logical line. Independent of `preferredColumn`:
    /// mixing `j` and `gj` must not make either drift.
    private var preferredVisualColumn: Int?
    private var insertStart: Int?
    /// Set by ⌃O: after the next *complete* normal-mode command (not left
    /// mid-operator or mid-pending-key), `handle` flips back to insert
    /// without disturbing the ongoing insert session's bookkeeping.
    private var returnToInsertAfterOneCommand = false
    /// Set by ⌃R in insert mode: the next key names the register to insert.
    private var insertAwaitingRegister = false
    private var replayingDot = false
    private var recording: [Key] = []
    private var recordingChange = false
    private var lastChange: (keys: [Key], insertedText: String)?
    private var lastInsertedText = ""
    /// The command line being edited (`:`/`/`/`?` prefix + text) and the caret before it started.
    private var commandLine: (prefix: Character, text: String, origin: Int)?
    private(set) var message: String?
    /// > 0 while a key is being handled: selection changes then are Vim's own.
    private var applying = 0
    /// The editor storage's `didProcessEditing` observer (`observeStorage`):
    /// the single point every buffer change is seen from, marks and the
    /// jumplist adjusted from it.
    private var storageObserver: NSObjectProtocol?

    /// Re-derives the status line from the window that became key (#2817):
    /// installed with the first editor.
    private static let keyWindowObserver: NSObjectProtocol = NotificationCenter.default.addObserver(
        forName: NSWindow.didBecomeKeyNotification, object: nil, queue: .main
    ) { note in
        let window = note.object as? NSWindow
        MainActor.assumeIsolated {
            guard liveModes.allObjects.contains(where: { $0.isOn && $0.textView?.window === window }) else { return }
            refreshSharedStatus(keyWindow: window)
        }
    }

    init(textView: NSTextView) {
        self.textView = textView
        Self.liveModes.add(self)
        _ = Self.keyWindowObserver
        observeStorage()
    }

    deinit {
        if let storageObserver { NotificationCenter.default.removeObserver(storageObserver) }
    }

    var wantsBlockCaret: Bool { mode != .insert && mode != .replace }
    var isCommandLineActive: Bool { commandLine != nil }

    /// The text of the unnamed register (what `p` would paste).
    var unnamedRegister: Register? { register }

    // MARK: entry points

    /// Handles one key. Returns false when the key is not Vim's (insert-mode
    /// typing, ⌘-shortcuts, arrows): the caller passes it to the editor.
    @discardableResult
    func handle(_ key: Key) -> Bool {
        guard let tv = textView else { return false }
        if tv.hasMarkedText() { return false } // an input-method composition owns the keys
        applying += 1
        defer { applying -= 1 }
        if commandLine != nil { handleCommandLineKey(key); publish(); return true }
        let handled: Bool
        let dispatchedAsNormalCommand = mode == .normal
        // A macro being recorded takes every key but the `q` that ends it.
        let stopsRecording = macroRegister != nil && mode == .normal && pending == .none && pendingOperator == nil
            && key.char == "q" && !key.control
        if macroRegister != nil, !stopsRecording, macroDepth == 0 { macroKeys.append(key) }
        switch mode {
        case .insert: handled = handleInsertKey(key)
        case .replace: handled = handleReplaceKey(key)
        case .normal: handled = handleNormalKey(key)
        case .visual, .visualLine: handled = handleVisualKey(key)
        }
        // ⌃O ("insert normal mode"): once the one normal-mode command it
        // granted has fully run its course — not left awaiting an operator's
        // motion or another pending key — drop back into insert exactly
        // where that command left the caret. Guarded to the key that was
        // itself dispatched as a normal-mode command, so ⌃O's own keystroke
        // (which sets `mode = .normal` from inside insert) never immediately
        // flips back on the same call.
        if dispatchedAsNormalCommand, returnToInsertAfterOneCommand {
            if mode == .normal, pendingOperator == nil, pending == .none, commandLine == nil {
                returnToInsertAfterOneCommand = false
                mode = .insert
            } else if mode != .normal {
                // The one-shot command switched modes itself (`i`, `v`, …):
                // nothing left to restore.
                returnToInsertAfterOneCommand = false
            }
        }
        if handled { publish() }
        return handled
    }

    /// The preference was switched (or the view was made): reset to normal mode.
    func activate() {
        applying += 1
        defer { applying -= 1 }
        observeStorage() // no-op unless the storage was not there at init
        mode = .normal
        resetPending()
        commandLine = nil
        isOn = true
        if let tv = textView, tv.selectedRange().length == 0 { clampNormalCaret() }
        publish()
    }

    func deactivate() {
        closeInsertUndoGroup()
        isOn = false
        // Another editor may still have Vim on (its own override, or this
        // view simply closing): the status line follows what is left, and
        // only goes away when nothing is on.
        Self.refreshSharedStatus()
        onStateChange?()
    }

    /// A selection made by the mouse (or a navigation command) while in normal
    /// mode enters visual mode, like `selectmode=mouse`; an empty selection
    /// in visual mode leaves it.
    func selectionDidChange(_ range: NSRange) {
        guard applying == 0, commandLine == nil else { return }
        switch mode {
        case .normal where range.length > 0:
            visualAnchor = range.location
            mode = .visual
            publish()
        case .visual, .visualLine:
            if range.length == 0 { mode = .normal; publish() }
        default: break
        }
    }

    /// An ⌥ chord that types a character (⌥P `π`, ⌥⇧R `‰`) and is no menu
    /// shortcut: `Key(event:)` declines it, and the text view typed it into
    /// the file in NORMAL mode (#2724). Outside insert mode and the `:`
    /// line Vim never inserts text, so it is dropped. ⌥-arrows and ⌥⌫ type
    /// nothing and stay the editor's.
    func dropsOptionCharacter(_ event: NSEvent) -> Bool {
        let mods = event.modifierFlags.intersection([.command, .option, .control])
        guard mods == .option, mode != .insert, commandLine == nil,
              let scalar = event.characters?.unicodeScalars.first else { return false }
        let v = scalar.value
        return v >= 0x20 && v != 0x7F && !(0xF700...0xF8FF).contains(v) // not a control or function key
    }

    fileprivate func publish() {
        Status.shared.indicator = mode.indicator + pendingIndicator + (macroRegister.map { " recording @\($0)" } ?? "")
        if let commandLine {
            Status.shared.commandLine = String(commandLine.prefix) + commandLine.text
        } else {
            Status.shared.commandLine = message
        }
        onStateChange?()
    }

    private var pendingIndicator: String {
        var s = ""
        if let c = count { s += " \(c)" }
        if let op = pendingOperator {
            switch op {
            case .delete: s += " d"
            case .change: s += " c"
            case .yank: s += " y"
            case .indent: s += " >"
            case .outdent: s += " <"
            case .lowercase: s += " gu"
            case .uppercase: s += " gU"
            case .toggleCase: s += " g~"
            case .format: s += " gq"
            }
        }
        return s
    }

    private func resetPending() {
        count = nil
        pendingOperator = nil
        operatorCount = nil
        pending = .none
        selectedRegister = nil
    }

    // MARK: text access

    /// The live storage string. Not `textView.string`: that bridges to a
    /// Swift `String`, a copy of the whole buffer, and every character read
    /// below goes through here (a `j` on a 3 MB book did millions of copies).
    private var text: NSString { (textView?.textStorage?.mutableString as NSString?) ?? "" }
    private var length: Int { text.length }
    private var caret: Int { textView?.selectedRange().location ?? 0 }

    private func char(at i: Int) -> unichar? {
        guard i >= 0, i < length else { return nil }
        return text.character(at: i)
    }

    private func lineStart(_ p: Int) -> Int {
        var i = min(max(p, 0), length)
        while i > 0, text.character(at: i - 1) != 0x0A { i -= 1 }
        return i
    }

    /// Index of the line's `\n` (or `length` on the last line).
    private func lineEnd(_ p: Int) -> Int {
        var i = min(max(p, 0), length)
        while i < length, text.character(at: i) != 0x0A { i += 1 }
        return i
    }

    /// End of the line's text: its `\n`, or the `\r` of a `\r\n` (or
    /// `length` on the last line). A CRLF file's line ends before the CR:
    /// `A`, `$`, `J` and `o` went between the CR and the LF, leaving bare CRs
    /// and mixed line endings in the saved file (#2751). `lineEnd` stays the
    /// `\n` for whole-line ranges, which take the CR with them.
    private func contentEnd(_ p: Int) -> Int {
        let e = lineEnd(p)
        return e < length && e > lineStart(p) && text.character(at: e - 1) == 0x0D ? e - 1 : e
    }

    /// The line break new lines get: the line's own, or on the last line the
    /// one before it; `\n` when there is none.
    private func lineBreak(near p: Int) -> String {
        if contentEnd(p) < lineEnd(p) { return "\r\n" }
        let s = lineStart(p)
        return s >= 2 && text.character(at: s - 2) == 0x0D ? "\r\n" : "\n"
    }

    private func firstNonBlank(fromLineStart s: Int) -> Int {
        var i = s
        while i < length, let c = char(at: i), c == 0x20 || c == 0x09 { i += 1 }
        return i
    }

    /// Start of the line `n` lines below (`n > 0`) or above (`n < 0`) the
    /// line holding `p`, clamped to the buffer, and how many lines it moved.
    /// Walks only the lines crossed: relative motions (`j`, `k`, `+`, `-`,
    /// `H`/`L` counts, `ip`) never need an absolute line number.
    private func lineStart(movingLines n: Int, from p: Int) -> (start: Int, moved: Int) {
        let t = text, len = t.length
        var s = lineStart(p), moved = 0
        if n > 0 {
            while moved < n {
                var i = s
                while i < len, t.character(at: i) != 0x0A { i += 1 }
                guard i < len else { break } // the last line: no line below
                s = i + 1
                moved += 1
            }
        } else {
            while moved < -n, s > 0 {
                s = lineStart(s - 1)
                moved += 1
            }
        }
        return (s, moved)
    }

    /// Lines from the one holding `a` to the one holding `b` (`a <= b`), both counted.
    private func linesSpanned(from a: Int, to b: Int) -> Int {
        let t = text
        var n = 1, i = max(0, a)
        let stop = min(b, t.length)
        while i < stop { if t.character(at: i) == 0x0A { n += 1 }; i += 1 }
        return n
    }

    /// Line starts of the buffer for absolute line numbers (`:42`, `42G`,
    /// `:a,bs`), built once per buffer change: the storage observer drops it,
    /// and the storage and length it was built from are checked as well.
    private var lineTable: (storage: ObjectIdentifier, length: Int, starts: [Int])?
    private(set) var lineTableBuilds = 0

    private var lineStarts: [Int] {
        guard let storage = textView?.textStorage else { return [0] }
        let t = storage.mutableString, len = t.length
        if let table = lineTable, table.storage == ObjectIdentifier(storage), table.length == len { return table.starts }
        lineTableBuilds += 1
        var starts = [0]
        let chunk = 16_384
        var buffer = [unichar](repeating: 0, count: chunk)
        var at = 0
        while at < len {
            let n = min(chunk, len - at)
            buffer.withUnsafeMutableBufferPointer { b in
                t.getCharacters(b.baseAddress!, range: NSRange(location: at, length: n))
                for k in 0..<n where b[k] == 0x0A { starts.append(at + k + 1) }
            }
            at += n
        }
        lineTable = (ObjectIdentifier(storage), len, starts)
        return starts
    }

    private func lineStart(ofLine n: Int) -> Int {
        let starts = lineStarts
        if n <= 0 { return 0 }
        return n < starts.count ? starts[n] : length // past the last line: the end, as before
    }

    private var lineCount: Int { lineStarts.count }

    /// Full-line range of every line touched by `range`, the trailing newline included.
    private func lineRange(_ range: NSRange, includeTrailingNewline: Bool) -> NSRange {
        let start = lineStart(range.location)
        var end = lineEnd(max(range.location, NSMaxRange(range) - (range.length > 0 ? 1 : 0)))
        if includeTrailingNewline {
            if end < length { end += 1 } else if start > 0 { return NSRange(location: start - 1, length: end - start + 1) } // last line: eat the newline before it
        }
        return NSRange(location: start, length: end - start)
    }

    private func setCaret(_ p: Int) {
        let clamped = min(max(p, 0), length)
        textView?.setSelectedRange(NSRange(location: clamped, length: 0))
        textView?.scrollRangeToVisible(NSRange(location: clamped, length: 0))
    }

    /// Normal mode never rests past the last character of a non-empty line.
    /// After `u` / `⌃R`: NSTextView selects the text an undo restored, and
    /// NORMAL mode kept that selection, so the next `i` + key replaced it
    /// (#2775: `dw u iQ` deleted the word). The caret goes to the start of
    /// the change, as in vim.
    private func collapseAfterUndo() {
        if let sel = textView?.selectedRange(), sel.length > 0 { setCaret(sel.location) }
        clampNormalCaret()
    }

    private func clampNormalCaret() {
        let c = caret
        if c > 0, c >= contentEnd(c), c > lineStart(c) { setCaret(max(lineStart(c), charBefore(contentEnd(c)))) }
        else if c > length { setCaret(length) }
        else if charStart(c) != c { setCaret(charStart(c)) } // never inside an emoji or on a combining mark
    }

    // MARK: characters (#2773)

    // A character is what the user sees as one: a grapheme cluster (an emoji
    // is two UTF-16 units, `é` may be `e` plus U+0301). Stepping by UTF-16
    // unit made `x` on an emoji leave a lone surrogate in the buffer, and `x`
    // on a decomposed `é` strand its accent on the previous letter.

    /// The end of the character at `p`.
    private func charAfter(_ p: Int) -> Int { p < length ? NSMaxRange(text.rangeOfComposedCharacterSequence(at: p)) : p }
    /// The start of the character before `p`.
    private func charBefore(_ p: Int) -> Int { p > 0 ? text.rangeOfComposedCharacterSequence(at: min(p, length) - 1).location : 0 }
    /// The start of the character holding `p`.
    private func charStart(_ p: Int) -> Int { p > 0 && p < length ? text.rangeOfComposedCharacterSequence(at: p).location : p }
    /// `n` characters after `p`, not past `limit`.
    private func advance(_ p: Int, by n: Int, limit: Int) -> Int {
        var q = p
        for _ in 0..<max(0, n) where q < limit { q = min(limit, charAfter(q)) }
        return q
    }
    /// `n` characters before `p`, not before `limit`.
    private func retreat(_ p: Int, by n: Int, limit: Int) -> Int {
        var q = p
        for _ in 0..<max(0, n) where q > limit { q = max(limit, charBefore(q)) }
        return q
    }

    // MARK: edits (all through the reviewed edit path)

    private func replace(_ range: NSRange, with s: String, actionName: String) {
        guard let tv = textView else { return }
        // No `adjustPositions` call here (or at any other edit site): the
        // storage observer below sees this edit like every other one.
        tv.breakUndoCoalescing()
        tv.insertText(s, replacementRange: range)
        tv.undoManager?.setActionName(actionName)
        tv.breakUndoCoalescing()
    }

    /// Moves `marks` (including the `` ` ``/`'` last-jump pair) and the
    /// jumplist so they keep pointing at the text they were put on when the
    /// buffer shifts under them. **Nothing calls this directly** — it hangs
    /// off `observeStorage`, the editor storage's `didProcessEditing`
    /// notification, which is the one point *every* change to the buffer
    /// passes through whatever made it: Vim's own `replace`/`shiftLines`/
    /// `substitute`, plain insert-mode typing and ⌫ (which never reach
    /// VimMode at all — `handleInsertKey` returns `false` for ordinary keys
    /// by design, see this file's top doc comment), an input method
    /// committing a composition, completion and snippet expansion, paste,
    /// drag, undo/redo, and the owner replacing the document. That is the
    /// fix for flashtex#678, where only the three Vim-driven sites adjusted
    /// and a mark on a line the user was typing into drifted silently —
    /// worse than a missing feature, because every Vim-driven edit (the
    /// demo path) did track correctly, so it surfaced much later as "the
    /// mark is just wrong sometimes". Hanging it off the shared path is the
    /// point: a Vim edit path added tomorrow cannot reintroduce the gap by
    /// forgetting to call this.
    ///
    /// Positions move the way Vim's `mark_adjust` (mark.c) moves them,
    /// checked against vim 9.1 rather than assumed:
    /// - entirely before the edit: untouched;
    /// - at or after its end: shifted by the length delta (so a pure
    ///   insertion at exactly a mark pushes the mark along with its
    ///   character, rather than swallowing it);
    /// - on replaced text: a **mark** is dropped, so `` `a `` answers
    ///   "E20: Mark not set" instead of quietly relocating to text the user
    ///   never marked, while a **jumplist** entry collapses to the edit's
    ///   start instead of being dropped, because ⌃O has to keep taking you
    ///   back somewhere. That asymmetry is Vim's: `ONE_ADJUST` clears named
    ///   marks and the previous-context mark on deleted lines (`getpos("'a")`
    ///   → `[0, 0, 0, 0]`, then `E20`), `ONE_ADJUST_NODEL` moves jumplist
    ///   entries to the first deleted line.
    ///
    /// One deliberate divergence: marks here are UTF-16 offsets, not Vim's
    /// line + column, so an edit before a mark *on the same line* shifts the
    /// mark, where Vim adjusts only line numbers and lets the column point at
    /// whatever text slid under it. Tracking the text is the better answer
    /// and already the behaviour for Vim-driven edits; this only makes it
    /// uniform.
    private func adjustPositions(afterReplacing range: NSRange, withLength newLength: Int) {
        let delta = newLength - range.length
        guard delta != 0 || range.length > 0 else { return }
        guard !marks.isEmpty || !jumps.isEmpty else { return }
        let end = NSMaxRange(range)
        func adjust(_ p: Int) -> Int {
            if p < range.location { return p }
            if p >= end { return p + delta }
            return range.location
        }
        for (k, v) in marks { marks[k] = (v >= range.location && v < end) ? nil : adjust(v) }
        jumps = jumps.map(adjust)
    }

    /// Starts following the editor storage, so `adjustPositions` sees every
    /// edit and not just Vim's own (flashtex#678). A notification rather than
    /// `NSTextStorageDelegate` because the delegate is a single slot the app
    /// may want for something else, and because this is already how the
    /// editor's other storage watchers are wired (SyntaxHighlighter,
    /// EditorRotor, LaTeXSpellCheck, CompletingTextView's own).
    ///
    /// `.editedCharacters` is the guard that matters: syntax highlighting and
    /// the spell checker post this same notification for attribute-only runs
    /// over a wide range, and treating one of those as an edit would drop
    /// every mark inside a freshly recoloured region.
    private func observeStorage() {
        guard storageObserver == nil, let storage = textView?.textStorage else { return }
        storageObserver = NotificationCenter.default.addObserver(forName: NSTextStorage.didProcessEditingNotification,
                                                                 object: storage, queue: nil) { [weak self] note in
            MainActor.assumeIsolated {
                guard let self, let storage = note.object as? NSTextStorage,
                      storage.editedMask.contains(.editedCharacters) else { return }
                self.lineTable = nil
                // `editedRange` is in the *new* string; the range that was
                // replaced is the same start with the pre-edit length.
                let edited = storage.editedRange
                let delta = storage.changeInLength
                self.adjustPositions(afterReplacing: NSRange(location: edited.location, length: edited.length - delta),
                                     withLength: edited.length)
            }
        }
    }

    /// Whether text handed to `store` was yanked (`y`) or removed (`d`/`c`/`x`/…):
    /// decides which of Vim's unnamed-chain registers it lands in when no
    /// register was named explicitly.
    private enum StoreKind { case yank, delete }

    /// `"_` (black hole): explicitly selecting it discards the text
    /// entirely — not even the unnamed register is touched, exactly like
    /// Vim's `"_dd`. Every other explicit register still also updates the
    /// unnamed register, which is what `p` reads by default.
    private func store(_ range: NSRange, linewise: Bool, kind: StoreKind = .delete) {
        if selectedRegister == "_" { selectedRegister = nil; return }
        let s = text.substring(with: range)
        let r = Register(text: s, linewise: linewise)
        register = r
        if let reg = selectedRegister {
            if reg == "+" || reg == "*" {
                clipboard.clearContents()
                clipboard.setString(s, forType: .string)
            } else if reg.isLetter, reg.isUppercase {
                // `"A` appends to `"a` (and the appended result becomes
                // both `"a` and the unnamed register).
                appendToRegister(Character(reg.lowercased()), text: s, linewise: linewise)
            } else {
                namedRegisters[reg] = r
            }
            selectedRegister = nil // `"a` names a register for one command only
            return
        }
        // No explicit register: Vim's default chain. A yank also fills `"0`
        // (untouched by deletes, so it always holds the last yank). A delete
        // spanning whole line(s) shifts into the numbered registers
        // (`"1`…`"9`, oldest dropped); a delete within one line — too small
        // to be worth a numbered slot — goes to `"-` instead.
        switch kind {
        case .yank:
            namedRegisters["0"] = r
        case .delete:
            if linewise || s.utf16.contains(0x0A) {
                for n in stride(from: 9, through: 2, by: -1) {
                    if let prev = namedRegisters[Character(String(n - 1))] { namedRegisters[Character(String(n))] = prev }
                }
                namedRegisters["1"] = r
            } else {
                namedRegisters["-"] = r
            }
        }
    }

    private func appendToRegister(_ reg: Character, text: String, linewise: Bool) {
        let combined: Register
        if let existing = namedRegisters[reg] {
            let sep = existing.linewise && !Self.endsWithLineBreak(existing.text) ? "\n" : ""
            combined = Register(text: existing.text + sep + text, linewise: existing.linewise || linewise)
        } else {
            combined = Register(text: text, linewise: linewise)
        }
        namedRegisters[reg] = combined
        register = combined
    }

    private func registerForPaste() -> Register? {
        guard let reg = selectedRegister else { return register }
        if reg == "+" || reg == "*" {
            guard let s = clipboard.string(forType: .string) else { return nil }
            return Register(text: s, linewise: Self.endsWithLineBreak(s))
        }
        // `"A` and `"a` are the same slot — uppercase only selects
        // append-on-write, not a separate register to read from.
        return namedRegisters[reg.isLetter && reg.isUppercase ? Character(reg.lowercased()) : reg]
    }

    // MARK: insert mode

    private func handleInsertKey(_ key: Key) -> Bool {
        if key.escape { leaveInsert(); return true }
        if insertAwaitingRegister {
            insertAwaitingRegister = false
            guard let ch = key.char, !key.control else { return true }
            selectedRegister = ch
            let reg = registerForPaste()
            selectedRegister = nil // `"a` (here, ⌃Ra) names a register for one use only
            if let reg, !reg.text.isEmpty {
                let at = caret
                replace(NSRange(location: at, length: 0), with: reg.text, actionName: "Insert Register")
                setCaret(at + (reg.text as NSString).length)
            }
            return true
        }
        guard key.control, let ch = key.char else { return false }
        switch ch {
        case "w": deleteWordBeforeCaretInInsert()
        case "u": deleteToInsertStartOrLineStartInInsert()
        case "r": insertAwaitingRegister = true
        case "t": indentCurrentLineFromInsert()
        case "o": returnToInsertAfterOneCommand = true; mode = .normal; resetPending()
        default: return false // every other ⌃-chord is the editor's own (autocomplete, etc.)
        }
        return true
    }

    /// ⌃W: delete back to the start of the word before the caret (Vim allows
    /// this past where insert began, unlike a plain Backspace in some apps).
    private func deleteWordBeforeCaretInInsert() {
        let c = caret
        guard c > lineStart(c) else { return }
        let start = max(lineStart(c), previousWordStart(from: c, big: false))
        guard start < c else { return }
        replace(NSRange(location: start, length: c - start), with: "", actionName: "Delete Word")
        setCaret(start)
    }

    /// ⌃U: delete what you've typed this insert session back to where it
    /// began; with nothing left from this session, delete to the line's
    /// first non-blank instead.
    private func deleteToInsertStartOrLineStartInInsert() {
        let c = caret
        let ls = lineStart(c)
        let sessionStart = insertStart.map { max($0, ls) } ?? ls
        let target = sessionStart < c ? sessionStart : firstNonBlank(fromLineStart: ls)
        guard target < c else { return }
        replace(NSRange(location: target, length: c - target), with: "", actionName: "Delete To Insert Start")
        setCaret(target)
    }

    /// ⌃T: shift the current line right by one indent unit, keeping typing
    /// from that point (the caret moves by whatever the indent added).
    private func indentCurrentLineFromInsert() {
        guard let tv = textView else { return }
        let c = caret
        let unit = EditorPreferences.shared.indentString
        guard let (edits, _) = EditorKeyHandling.indentEdits(in: tv.string, range: NSRange(location: c, length: 0), unit: unit), !edits.isEmpty else { return }
        tv.breakUndoCoalescing()
        var delta = 0
        for e in edits.sorted(by: { $0.range.location > $1.range.location }) {
            tv.insertText(e.replacement, replacementRange: e.range)
            if e.range.location <= c { delta += (e.replacement as NSString).length - e.range.length }
        }
        tv.undoManager?.setActionName("Indent")
        tv.breakUndoCoalescing()
        setCaret(c + delta)
    }

    private func enterInsert(at p: Int? = nil) {
        if let p { setCaret(p) }
        textView?.breakUndoCoalescing()
        insertStart = caret
        mode = .insert
    }

    private func leaveInsert() {
        guard let tv = textView else { return }
        (tv as? CompletingTextView)?.dismissCompletionForVim()
        tv.breakUndoCoalescing()
        if let start = insertStart, caret >= start, start <= length, caret <= length {
            lastInsertedText = text.substring(with: NSRange(location: start, length: caret - start))
        } else {
            lastInsertedText = ""
        }
        insertStart = nil
        mode = .normal
        if recordingChange { finishRecording() }
        let c = caret
        if c > lineStart(c) { setCaret(c - 1) }
        preferredColumn = nil
    }

    /// The view is about to show another document. What was typed so far is an
    /// undo step of this one, and the characters `R` overwrote are this one's.
    func documentWillChange() {
        closeInsertUndoGroup()
        // Half a command (`d`, `"a`, `:%s/a/b/`) was for this text, and so is
        // where the insert session began (`.` repeats the text from there).
        resetPending()
        commandLine = nil
        insertStart = nil
        recordingChange = false
        recording = []
        replaceStart = nil
        replacedChars = []
        if mode == .replace { mode = .normal }
        publish()
    }

    // MARK: replace mode (`R`, #2789)

    private func enterReplace() {
        textView?.breakUndoCoalescing()
        replaceStart = caret
        replacedChars = []
        mode = .replace
    }

    /// Typed characters overwrite the one under the caret (a whole
    /// character: never half an emoji) and are inserted at a line's end;
    /// Backspace puts back what was overwritten; Return inserts a line break.
    private func handleReplaceKey(_ key: Key) -> Bool {
        guard let tv = textView else { return false }
        record(key)
        if key.escape {
            (tv as? CompletingTextView)?.dismissCompletionForVim()
            tv.breakUndoCoalescing()
            replaceStart = nil
            replacedChars = []
            mode = .normal
            lastInsertedText = "" // `.` replays the keys themselves
            if recordingChange { finishRecording() }
            let c = caret
            if c > lineStart(c) { setCaret(charBefore(c)) }
            preferredColumn = nil
            return true
        }
        if key.backspace {
            let c = caret
            guard let start = replaceStart, c > start else {
                if c > lineStart(c) { setCaret(charBefore(c)) } // before where R began: only moves
                return true
            }
            let prev = charBefore(c)
            let original = replacedChars.popLast() ?? nil
            tv.insertText(original ?? "", replacementRange: NSRange(location: prev, length: c - prev))
            setCaret(prev)
            return true
        }
        if key.return {
            let c = caret
            let eol = lineBreak(near: c)
            tv.insertText(eol, replacementRange: NSRange(location: c, length: 0))
            replacedChars.append(nil)
            setCaret(c + (eol as NSString).length)
            return true
        }
        guard let ch = key.char, !key.control else { return true } // ⌃-chords do nothing here
        let c = caret
        let typed = String(ch)
        if c < contentEnd(c) {
            let r = NSRange(location: c, length: charAfter(c) - c)
            replacedChars.append(text.substring(with: r))
            tv.insertText(typed, replacementRange: r)
        } else {
            replacedChars.append(nil)
            tv.insertText(typed, replacementRange: NSRange(location: c, length: 0))
        }
        setCaret(c + (typed as NSString).length)
        return true
    }

    // MARK: macros (`q`, `@`, #2789)

    /// Plays register `reg`'s macro `count` times: each key as typed, the
    /// ones Vim leaves to the editor (insert-mode text, Return, Backspace)
    /// typed into it.
    private func playMacro(_ reg: Character?, count: Int) {
        guard let reg, let keys = macros[reg], !keys.isEmpty else {
            message = reg.map { "E748: No previously used register" + ($0 == "@" ? "" : " (\($0) is empty)") } ?? "E748: No previously used register"
            return
        }
        guard macroDepth < 20, let tv = textView else { message = "E169: Command too recursive"; return }
        lastMacro = reg
        macroDepth += 1
        defer { macroDepth -= 1 }
        for _ in 0 ..< max(1, min(count, 10_000)) {
            for key in keys where !handle(key) {
                if key.return { tv.insertNewline(nil) }
                else if key.backspace { tv.deleteBackward(nil) }
                else if let ch = key.char, !key.control { tv.insertText(String(ch), replacementRange: tv.selectedRange()) }
            }
        }
    }

    // MARK: `.` repeat

    private func beginRecording(_ key: Key) {
        guard !replayingDot else { return }
        recording = [key]
        recordingChange = true
    }

    private func record(_ key: Key) {
        guard recordingChange, !replayingDot else { return }
        recording.append(key)
    }

    private func finishRecording() {
        guard recordingChange, !replayingDot else { recordingChange = false; return }
        lastChange = (recording, mode == .insert ? "" : lastInsertedText)
        recordingChange = false
        recording = []
    }

    private func repeatLastChange() {
        guard let change = lastChange else { return }
        replayingDot = true
        defer { replayingDot = false }
        for key in change.keys { _ = handle(key) }
        if mode == .insert {
            if !change.insertedText.isEmpty { textView?.insertText(change.insertedText, replacementRange: textView!.selectedRange()) }
            leaveInsert()
        }
    }

    // MARK: normal mode

    private func handleNormalKey(_ key: Key) -> Bool {
        if key.escape { resetPending(); message = nil; clampNormalCaret(); return true }
        if pending != .none { return handlePendingKey(key) }
        // Enter (first non-blank of the next line) and Backspace (left) are
        // motions in Vim, never edits: falling through would insert a
        // newline / delete a character in normal mode.
        guard let ch = key.char else {
            let n = count
            count = nil
            if key.return || key.backspace {
                record(key) // e.g. `d<CR>` must replay under `.`
                let m: Motion = key.return ? .lineDownToFirstNonBlank(count: n ?? 1) : .left(count: n ?? 1)
                if let op = pendingOperator { finishOperator(op, motion: m) } else { move(m) }
                return true
            }
            resetPending()
            return true
        }

        // Counts (a leading 0 is the motion).
        if !key.control, let d = ch.wholeNumberValue, ch.isASCII, d != 0 || count != nil {
            count = (count ?? 0) * 10 + d
            if recordingChange { record(key) }
            return true
        }
        let n = count
        count = nil

        if key.control {
            switch ch {
            case "d": moveLines(by: pageLines() / 2 * (n ?? 1)); return true
            case "u": moveLines(by: -(pageLines() / 2) * (n ?? 1)); return true
            case "f": moveLines(by: pageLines() * (n ?? 1)); return true
            case "b": moveLines(by: -pageLines() * (n ?? 1)); return true
            case "r": textView?.undoManager?.redo(); collapseAfterUndo(); return true
            case "o": jumpBack(); return true
            case "i": jumpForward(); return true
            case "a": beginRecording(key); incrementNumber(by: n ?? 1); finishRecording(); return true
            case "x": beginRecording(key); incrementNumber(by: -(n ?? 1)); finishRecording(); return true
            // An unmapped ⌃-chord is a no-op: falling through would run the
            // editor's Cocoa binding (⌃K kills the line, ⌃T transposes, ⌃H
            // deletes) and edit the buffer from normal mode.
            default: resetPending(); return true
            }
        }

        if let op = pendingOperator {
            return handleOperatorTarget(ch, key: key, count: n, op: op)
        }

        switch ch {
        case "i": beginRecording(key); enterInsert()
        case "a": beginRecording(key); enterInsert(at: caret < contentEnd(caret) ? charAfter(caret) : caret) // after the whole character (#2773)
        case "I": beginRecording(key); enterInsert(at: firstNonBlank(fromLineStart: lineStart(caret)))
        case "A": beginRecording(key); enterInsert(at: contentEnd(caret))
        case "o": beginRecording(key); openLine(below: true)
        case "O": beginRecording(key); openLine(below: false)
        case "v": mode = .visual; visualAnchor = caret; textView?.setSelectedRange(NSRange(location: caret, length: charAfter(caret) - caret)) // the whole character (#2773)
        case "V": mode = .visualLine; visualAnchor = caret; updateVisualSelection()
        case "d", "c", "y", ">", "<":
            beginRecording(key)
            pendingOperator = operatorFor(ch)
            operatorCount = n
        case "x": beginRecording(key); deleteChars(count: n ?? 1, forward: true); finishRecording()
        case "X": beginRecording(key); deleteChars(count: n ?? 1, forward: false); finishRecording()
        case "s": beginRecording(key); deleteChars(count: n ?? 1, forward: true, thenInsert: true)
        case "S": beginRecording(key); changeLines(count: n ?? 1)
        case "D": beginRecording(key); finishOperator(.delete, motion: .toLineEnd(count: n ?? 1))
        case "C": beginRecording(key); finishOperator(.change, motion: .toLineEnd(count: n ?? 1))
        case "Y": yankLines(count: n ?? 1)
        case "p": beginRecording(key); paste(after: true, count: n ?? 1); finishRecording()
        case "P": beginRecording(key); paste(after: false, count: n ?? 1); finishRecording()
        case "J": beginRecording(key); joinLines(count: max(2, n ?? 2)); finishRecording()
        case "u": textView?.undoManager?.undo(); collapseAfterUndo()
        case ".": repeatLastChange()
        case "~": beginRecording(key); toggleCase(count: n ?? 1); finishRecording()
        case "r": beginRecording(key); pending = .replaceChar; count = n
        case "m": pending = .mark
        case "'": pending = .jumpMark(exact: false)
        case "`": pending = .jumpMark(exact: true)
        case "\"": pending = .register
        case "g": pending = .g; count = n
        case "z": pending = .z
        case "Z": pending = .capitalZ
        case "f", "F", "t", "T": pending = .find(forward: ch == "f" || ch == "t", till: ch == "t" || ch == "T"); count = n
        case ":": commandLine = (":", "", caret)
        case "/", "?": commandLine = (ch, "", caret)
        case "n": searchAgain(reverse: false, count: n ?? 1)
        case "N": searchAgain(reverse: true, count: n ?? 1)
        case "*": searchWordUnderCaret(count: n ?? 1, forward: true)
        case "#": searchWordUnderCaret(count: n ?? 1, forward: false)
        case "q":
            if let reg = macroRegister { // ends the recording
                macros[reg] = macroKeys
                macroRegister = nil
                macroKeys = []
            } else {
                pending = .macroRecord
            }
        case "@": pending = .macroPlay; count = n
        case "R": beginRecording(key); enterReplace()
        default:
            // Normal mode owns the keyboard: a key with no mapping (`q`, `_`,
            // `[`, …) is consumed doing nothing, exactly like Vim. Returning
            // false would hand it to the editor, which would *type* it.
            guard let m = motion(for: ch, count: n) else { resetPending(); return true }
            move(m)
        }
        return true
    }

    private func operatorFor(_ ch: Character) -> Operator {
        switch ch {
        case "d": .delete
        case "c": .change
        case "y": .yank
        case ">": .indent
        default: .outdent
        }
    }

    private func handlePendingKey(_ key: Key) -> Bool {
        let p = pending
        pending = .none
        let n = count
        count = nil
        guard let ch = key.char, !key.control else { resetPending(); return true }
        switch p {
        case .none: return false
        case .find(let forward, let till):
            lastFind = (ch, forward, till)
            let m = Motion.findChar(ch, forward: forward, till: till, count: n ?? 1)
            if let op = pendingOperator { finishOperator(op, motion: m) } else { move(m) }
        case .g:
            switch ch {
            case "g":
                let m = Motion.line(number: (n ?? 1) - 1)
                if let op = pendingOperator { finishOperator(op, motion: m) } else { move(m) }
            // `gj`/`gk` and `g0`/`g^`/`g$`: the visual row, which is the only
            // way to move by what you see once a paragraph wraps — and line
            // wrapping is on by default, so plain `j` skips whole paragraphs.
            case "j", "k", "0", "^", "$":
                let c = n ?? 1
                let m: Motion = switch ch {
                case "j": .visualDown(count: c)
                case "k": .visualUp(count: c)
                case "0": .rowStart
                case "^": .rowFirstNonBlank
                default: .rowEnd
                }
                if let op = pendingOperator { finishOperator(op, motion: m) } else { move(m) }
            case "e", "E":
                let m = Motion.wordEndBack(count: n ?? 1, big: ch == "E")
                if let op = pendingOperator { finishOperator(op, motion: m) } else { move(m) }
            case "_":
                let m = Motion.lastNonBlank(count: n ?? 1)
                if let op = pendingOperator { finishOperator(op, motion: m) } else { move(m) }
            case "J": beginRecording(.c("g")); record(key); joinLines(count: max(2, n ?? 2), spaces: false); finishRecording()
            case "v":
                // Reselect the last visual selection; without one, visual
                // mode from the caret (anchored there — the old code left a
                // stale anchor behind).
                if let lv = lastVisual {
                    mode = lv.line ? .visualLine : .visual
                    visualAnchor = min(lv.anchor, max(0, length - 1))
                    setCaretKeepingVisual(min(lv.head, max(0, length - 1)))
                } else {
                    mode = .visual
                    visualAnchor = caret
                    setCaretKeepingVisual(caret)
                }
            case "u", "U", "~":
                let op: Operator = ch == "u" ? .lowercase : ch == "U" ? .uppercase : .toggleCase
                if mode == .visual || mode == .visualLine {
                    // Visual `gu`/`gU`/`g~` act on the selection at once.
                    let sel = textView?.selectedRange() ?? NSRange(location: caret, length: 0)
                    beginRecording(.c("g"))
                    record(key)
                    mode = .normal
                    changeCase(op, in: sel)
                    finishRecording()
                } else if pendingOperator == nil {
                    // `gu` arms an operator awaiting its motion (guw, gu$, guu…).
                    beginRecording(.c("g"))
                    record(key)
                    pendingOperator = op
                    operatorCount = n
                } else if pendingOperator == op {
                    // `gugu` / `gUgU` / `g~g~`: the doubled form, whole lines.
                    record(key)
                    operateOnLines(op, count: (operatorCount ?? 1) * (n ?? 1))
                } else {
                    resetPending()
                }
            case "q":
                if mode == .visual || mode == .visualLine {
                    let sel = textView?.selectedRange() ?? NSRange(location: caret, length: 0)
                    beginRecording(.c("g")); record(key)
                    mode = .normal
                    formatLines(in: sel)
                    finishRecording()
                } else if pendingOperator == nil {
                    // `gq` arms an operator awaiting its motion (gqap, gqq…).
                    beginRecording(.c("g")); record(key)
                    pendingOperator = .format
                    operatorCount = n
                } else if pendingOperator == .format {
                    // `gqgq`: the doubled form, whole lines.
                    record(key)
                    operateOnLines(.format, count: (operatorCount ?? 1) * (n ?? 1))
                } else {
                    resetPending()
                }
            default: resetPending()
            }
        case .replaceChar:
            if mode == .visual || mode == .visualLine {
                // Visual `r`: every selected character becomes `ch`; newlines stay.
                let sel = textView?.selectedRange() ?? NSRange(location: caret, length: 0)
                guard sel.length > 0 else { resetPending(); return true }
                record(key)
                let replaced = String(text.substring(with: sel).map { $0 == "\n" ? "\n" : ch })
                mode = .normal
                replace(sel, with: replaced, actionName: "Replace Character")
                setCaret(sel.location)
                finishRecording()
                return true
            }
            let c = n ?? 1
            let start = caret, limit = contentEnd(start)
            var end = start, chars = 0
            while chars < c, end < limit { end = min(limit, charAfter(end)); chars += 1 }
            guard chars == c else { resetPending(); return true }
            record(key)
            replace(NSRange(location: start, length: end - start), with: String(repeating: ch, count: c), actionName: "Replace Character")
            setCaret(start + (String(ch) as NSString).length * (c - 1))
            finishRecording()
        case .mark:
            if ch.isLetter { marks[ch] = caret }
        case .jumpMark(let exact):
            guard let target = marks[ch], target <= length else { message = "E20: Mark not set"; return true }
            let m: Motion = exact ? .absolute(target, linewise: false) : .absolute(firstNonBlank(fromLineStart: lineStart(target)), linewise: true)
            if let op = pendingOperator { finishOperator(op, motion: m) } else { move(m) }
        case .textObject(let inner):
            guard let op = pendingOperator, let range = textObject(ch, inner: inner) else { resetPending(); return true }
            record(key)
            finishOperator(op, range: range, linewise: ch == "p") // ip/ap are linewise, like Vim's
        case .register:
            selectedRegister = ch
        case .macroRecord:
            guard ch.isLetter || ch.isNumber, ch.isASCII else { message = "E354: Invalid register name: '\(ch)'"; return true }
            let reg = Character(ch.lowercased())
            macroRegister = reg
            macroKeys = ch.isUppercase ? (macros[reg] ?? []) : [] // `qA` appends to `a`
        case .macroPlay:
            playMacro(ch == "@" ? lastMacro : (ch == ":" ? nil : Character(ch.lowercased())), count: n ?? 1)
        case .z:
            guard let tv = textView else { return true }
            switch ch {
            case "z", ".":
                tv.centerSelectionInVisibleArea(nil)
                if ch == "." { setCaret(firstNonBlank(fromLineStart: lineStart(caret))) }
            case "t", "b", "-":
                scrollCaretLine(toTop: ch == "t")
                if ch == "-" { setCaret(firstNonBlank(fromLineStart: lineStart(caret))) }
            default: break
            }
        case .capitalZ:
            switch ch {
            case "Z": message = dispatch(.writeQuit) // save and quit, like `:x`
            case "Q": message = dispatch(.quit(force: true)) // quit without saving, like `:q!`
            default: break
            }
        }
        return true
    }

    /// The key after `d`/`c`/`y`/`>`/`<`: a motion, a doubled operator (line), or `i`/`a` for a text object.
    private func handleOperatorTarget(_ ch: Character, key: Key, count n: Int?, op: Operator) -> Bool {
        record(key)
        let total = (operatorCount ?? 1) * (n ?? 1)
        let doubled: Character = switch op {
        case .delete: "d"; case .change: "c"; case .yank: "y"; case .indent: ">"; case .outdent: "<"
        case .lowercase: "u"; case .uppercase: "U"; case .toggleCase: "~"; case .format: "q"
        }
        if ch == doubled {
            operateOnLines(op, count: total)
            return true
        }
        switch ch {
        case "i", "a": pending = .textObject(inner: ch == "i"); count = n; return true
        case "f", "F", "t", "T": pending = .find(forward: ch == "f" || ch == "t", till: ch == "t" || ch == "T"); count = total; return true
        case "g": pending = .g; count = n; return true
        case "'", "`": pending = .jumpMark(exact: ch == "`"); return true
        case "w" where op == .change:
            // `cw` behaves like `ce` on a non-blank character (Vim special case),
            // except that the first word end is the current word's, also when
            // the caret is already on its last character (`:help cw`; #2739:
            // `cw` on a one-letter word changed the next word too).
            if let c = char(at: caret), !isBlank(c) { finishOperator(op, motion: .changeWordEnd(count: total, big: false)); return true }
            fallthrough
        default:
            guard let m = motion(for: ch, count: total) else { resetPending(); return true }
            finishOperator(op, motion: m)
            return true
        }
    }

    private func operateOnLines(_ op: Operator, count: Int) {
        let start = lineStart(caret)
        var end = start
        for _ in 0..<count { end = lineEnd(end); if end < length { end += 1 } }
        switch op {
        case .delete:
            store(NSRange(location: start, length: end - start), linewise: true)
            // The last line has no trailing newline: take the one before it instead.
            let r = end == length && start > 0 ? NSRange(location: start - 1, length: end - start + 1) : NSRange(location: start, length: end - start)
            replace(r, with: "", actionName: "Delete Line")
            setCaret(firstNonBlank(fromLineStart: lineStart(min(start, length))))
            finishRecording()
        case .change:
            changeLines(count: count)
        case .yank:
            store(NSRange(location: start, length: end - start), linewise: true, kind: .yank)
            resetPending()
            finishRecording()
        case .indent, .outdent:
            shiftLines(NSRange(location: start, length: max(0, end - start - (end < length ? 1 : 0))), outdent: op == .outdent)
            finishRecording()
        case .lowercase, .uppercase, .toggleCase:
            changeCase(op, in: NSRange(location: start, length: max(0, end - start - (end < length ? 1 : 0))))
            finishRecording()
        case .format:
            formatLines(in: NSRange(location: start, length: max(0, end - start - (end < length ? 1 : 0))))
            finishRecording()
        }
        pendingOperator = nil
        operatorCount = nil
    }

    private func finishOperator(_ op: Operator, motion: Motion) {
        guard let target = resolve(motion) else { resetPending(); return }
        let from = caret
        var lo = min(from, target.position), hi = max(from, target.position)
        if target.linewise {
            // Whole lines from the caret's to the target's; a delete takes a
            // newline with them (the one before on the last line), a yank keeps
            // the trailing newline in the register, indent/change keep the lines.
            lo = lineStart(lo)
            hi = lineEnd(hi)
            switch op {
            case .delete:
                if hi < length { hi += 1 } else if lo > 0 { lo -= 1 }
            case .yank:
                if hi < length { hi += 1 }
            case .change:
                lo = firstNonBlank(fromLineStart: lo)
            case .indent, .outdent, .lowercase, .uppercase, .toggleCase, .format: break
            }
        } else if target.inclusive, hi < length {
            hi = max(hi + 1, charAfter(hi)) // the whole last character
        }
        finishOperator(op, range: NSRange(location: lo, length: hi - lo), linewise: target.linewise)
    }

    private func finishOperator(_ op: Operator, range: NSRange, linewise: Bool) {
        pendingOperator = nil
        operatorCount = nil
        apply(op, to: range, linewise: linewise)
        if op != .change { finishRecording() }
    }

    private func apply(_ op: Operator, to range: NSRange, linewise: Bool = false) {
        switch op {
        case .delete:
            store(range, linewise: linewise)
            replace(range, with: "", actionName: "Delete")
            setCaret(range.location)
            if linewise { setCaret(firstNonBlank(fromLineStart: lineStart(min(range.location, length)))) } else { clampNormalCaret() }
        case .change:
            openInsertUndoGroup()
            store(range, linewise: linewise)
            replace(range, with: "", actionName: "Change")
            enterInsert(at: range.location)
        case .yank:
            store(range, linewise: linewise, kind: .yank)
            setCaret(range.location)
            clampNormalCaret()
        case .indent, .outdent:
            shiftLines(range, outdent: op == .outdent)
        case .lowercase, .uppercase, .toggleCase:
            changeCase(op, in: range)
        case .format:
            formatLines(in: range)
        }
    }

    /// `gu`/`gU`/`g~` (and visual `u`/`U`/`~`): case-map `range` in place.
    /// Case operators never touch the registers, like Vim's.
    private func changeCase(_ op: Operator, in range: NSRange) {
        guard range.length > 0 else { return }
        let s = text.substring(with: range)
        let mapped: String = switch op {
        case .lowercase: s.lowercased()
        case .uppercase: s.uppercased()
        default: String(s.map { $0.isUppercase ? Character($0.lowercased()) : Character($0.uppercased()) })
        }
        replace(range, with: mapped, actionName: "Change Case")
        setCaret(range.location)
        clampNormalCaret()
    }

    /// `gq{motion}`/`gqq`: reflow the lines `range` touches to `textWidth`
    /// columns, one paragraph (a run of non-blank lines) at a time — blank
    /// lines pass through untouched and each paragraph keeps its first
    /// line's leading indent. `gq` is always line-based regardless of the
    /// motion, so this expands `range` to the whole lines it touches, like
    /// `shiftLines`. Case operators' rule applies here too: no register.
    private func formatLines(in range: NSRange) {
        guard length > 0 else { return }
        let s = lineStart(range.location)
        var e = lineEnd(max(range.location, NSMaxRange(range) - 1))
        if e < length { e += 1 } // the paragraph's own trailing newline
        guard e > s else { return }
        let width = max(1, textWidth)
        var rawLines = text.substring(with: NSRange(location: s, length: e - s)).components(separatedBy: "\n")
        if rawLines.last == "" { rawLines.removeLast() } // the split artifact from the final \n
        var out: [String] = []
        var i = 0
        while i < rawLines.count {
            guard !rawLines[i].trimmingCharacters(in: .whitespaces).isEmpty else { out.append(rawLines[i]); i += 1; continue }
            let indent = String(rawLines[i].prefix { $0 == " " || $0 == "\t" })
            var words: [String] = []
            while i < rawLines.count, !rawLines[i].trimmingCharacters(in: .whitespaces).isEmpty {
                words.append(contentsOf: rawLines[i].split(separator: " ").map(String.init))
                i += 1
            }
            var wrapped: [String] = []
            var current = indent
            for word in words {
                let candidate = current == indent ? current + word : current + " " + word
                if (candidate as NSString).length > width, current != indent {
                    wrapped.append(current)
                    current = indent + word
                } else {
                    current = candidate
                }
            }
            wrapped.append(current)
            out.append(contentsOf: wrapped)
        }
        replace(NSRange(location: s, length: e - s), with: out.joined(separator: "\n") + "\n", actionName: "Format")
        setCaret(firstNonBlank(fromLineStart: lineStart(min(s, length))))
    }

    private func shiftLines(_ range: NSRange, outdent: Bool) {
        guard let tv = textView else { return }
        let unit = EditorPreferences.shared.indentString
        let s = tv.string
        let plan = outdent ? EditorKeyHandling.outdentEdits(in: s, range: range, unit: unit) : EditorKeyHandling.indentEdits(in: s, range: range, unit: unit)
        guard let (edits, _) = plan, !edits.isEmpty else { return }
        let start = lineStart(range.location)
        tv.breakUndoCoalescing()
        tv.undoManager?.beginUndoGrouping()
        for e in edits.sorted(by: { $0.range.location > $1.range.location }) {
            tv.insertText(e.replacement, replacementRange: e.range) // marks/jumplist: the storage observer
        }
        tv.undoManager?.setActionName(outdent ? "Outdent" : "Indent")
        tv.undoManager?.endUndoGrouping()
        tv.breakUndoCoalescing()
        setCaret(firstNonBlank(fromLineStart: start))
    }

    private func deleteChars(count: Int, forward: Bool, thenInsert: Bool = false) {
        if thenInsert { openInsertUndoGroup() }
        let c = caret
        let range: NSRange
        if forward {
            let end = advance(c, by: count, limit: contentEnd(c))
            guard end > c else { if thenInsert { enterInsert() }; return }
            range = NSRange(location: c, length: end - c)
        } else {
            let start = retreat(c, by: count, limit: lineStart(c))
            guard start < c else { return }
            range = NSRange(location: start, length: c - start)
        }
        store(range, linewise: false)
        replace(range, with: "", actionName: "Delete")
        setCaret(range.location)
        if thenInsert { enterInsert() } else { clampNormalCaret() }
    }

    private func changeLines(count: Int) {
        let start = lineStart(caret)
        var end = start
        for i in 0..<count { if i > 0, end < length { end += 1 }; end = lineEnd(end) }
        let indent = firstNonBlank(fromLineStart: start)
        openInsertUndoGroup()
        store(NSRange(location: start, length: min(length, end + 1) - start), linewise: true)
        replace(NSRange(location: indent, length: max(indent, contentEnd(end)) - indent), with: "", actionName: "Change Line")
        pendingOperator = nil
        enterInsert(at: indent)
    }

    private func yankLines(count: Int) {
        let start = lineStart(caret)
        var end = start
        for _ in 0..<count { end = lineEnd(end); if end < length { end += 1 } }
        store(NSRange(location: start, length: end - start), linewise: true, kind: .yank)
    }

    private func openLine(below: Bool) {
        openInsertUndoGroup()
        let c = caret
        let indent = text.substring(with: NSRange(location: lineStart(c), length: firstNonBlank(fromLineStart: lineStart(c)) - lineStart(c)))
        let eol = lineBreak(near: c)
        if below {
            let end = contentEnd(c)
            replace(NSRange(location: end, length: 0), with: eol + indent, actionName: "Open Line")
            enterInsert(at: end + (eol as NSString).length + (indent as NSString).length)
        } else {
            let start = lineStart(c)
            replace(NSRange(location: start, length: 0), with: indent + eol, actionName: "Open Line")
            enterInsert(at: start + (indent as NSString).length)
        }
    }

    /// Whether `s` ends with `\n` or `\r\n` (`hasSuffix("\n")` is false for
    /// `\r\n`: Swift compares whole Characters).
    static func endsWithLineBreak(_ s: String) -> Bool { s.utf16.last == 0x0A }

    private func paste(after: Bool, count: Int) {
        defer { selectedRegister = nil } // `"ap` names a register for this paste only
        guard let reg = registerForPaste(), !reg.text.isEmpty else { return }
        let body = String(repeating: reg.text, count: count)
        if reg.linewise {
            // The line's own break (#2751: a register holding `…\r\n` does not
            // `hasSuffix("\n")`, since `\r\n` is one Character, so every
            // linewise put of a CRLF line added a blank bare-LF line).
            let eol = lineBreak(near: caret)
            var s = body
            if !Self.endsWithLineBreak(s) { s += eol }
            if after {
                let end = lineEnd(caret)
                if end == length { // last line: the pasted block goes on a new line below it
                    let trimmed = String(s.dropLast()) // the last Character: `\n` or `\r\n`
                    replace(NSRange(location: end, length: 0), with: eol + trimmed, actionName: "Paste")
                    setCaret(firstNonBlank(fromLineStart: end + 1))
                } else {
                    replace(NSRange(location: end + 1, length: 0), with: s, actionName: "Paste")
                    setCaret(firstNonBlank(fromLineStart: end + 1))
                }
            } else {
                let start = lineStart(caret)
                replace(NSRange(location: start, length: 0), with: s, actionName: "Paste")
                setCaret(firstNonBlank(fromLineStart: start))
            }
        } else {
            // After the whole character under the caret, never between an
            // emoji's surrogates or a letter and its accent (#2773); the caret
            // ends on the start of the last pasted character.
            let at = after && caret < contentEnd(caret) ? charAfter(caret) : caret
            replace(NSRange(location: at, length: 0), with: body, actionName: "Paste")
            setCaret(charBefore(at + (body as NSString).length))
        }
    }

    private func joinLines(count: Int, spaces: Bool = true) {
        guard let tv = textView else { return }
        let start = lineStart(caret)
        tv.breakUndoCoalescing()
        tv.undoManager?.beginUndoGrouping()
        var joinAt = start
        var lastJoin: Int?
        for _ in 1..<count {
            guard lineEnd(joinAt) < length else { break }
            let end = contentEnd(joinAt) // the line break joined is `\n` or `\r\n`
            var next = lineEnd(joinAt) + 1
            var replacement = ""
            if spaces {
                while next < length, let c = char(at: next), c == 0x20 || c == 0x09 { next += 1 }
                let endsWithSpace = end > start && (char(at: end - 1) == 0x20 || char(at: end - 1) == 0x09)
                let nextIsCloser = char(at: next) == 0x29 // `)`
                replacement = end == lineStart(end) || endsWithSpace || nextIsCloser || next >= length ? "" : " "
            }
            tv.insertText(replacement, replacementRange: NSRange(location: end, length: next - end))
            lastJoin = end
            joinAt = end
        }
        tv.undoManager?.setActionName("Join Lines")
        tv.undoManager?.endUndoGrouping()
        tv.breakUndoCoalescing()
        if let lastJoin { setCaret(lastJoin) }
        clampNormalCaret()
    }

    private func toggleCase(count: Int) {
        let c = caret
        let end = advance(c, by: count, limit: contentEnd(c))
        guard end > c else { return }
        let range = NSRange(location: c, length: end - c)
        let toggled = String(text.substring(with: range).map { ch -> Character in
            ch.isUppercase ? Character(ch.lowercased()) : Character(ch.uppercased())
        })
        replace(range, with: toggled, actionName: "Toggle Case")
        setCaret(end)
        clampNormalCaret()
    }

    // MARK: visual mode

    private func handleVisualKey(_ key: Key) -> Bool {
        if key.escape { leaveVisual(); return true }
        if pending != .none {
            if case .textObject(let inner) = pending, let ch = key.char, let r = textObject(ch, inner: inner) {
                pending = .none
                visualAnchor = r.location
                mode = .visual
                setSelection(NSRange(location: r.location, length: r.length))
                return true
            }
            return handlePendingKey(key)
        }
        // Enter/Backspace are the same motions as in normal mode; falling
        // through would replace the selection with a newline / delete it.
        guard let ch = key.char else {
            let n = count
            count = nil
            if key.return { move(.lineDownToFirstNonBlank(count: n ?? 1)); return true }
            if key.backspace { move(.left(count: n ?? 1)); return true }
            resetPending()
            return true
        }
        if !key.control, let d = ch.wholeNumberValue, ch.isASCII, d != 0 || count != nil { count = (count ?? 0) * 10 + d; return true }
        let n = count
        count = nil
        if key.control {
            switch ch {
            case "d": moveLines(by: pageLines() / 2); return true
            case "u": moveLines(by: -(pageLines() / 2)); return true
            case "f": moveLines(by: pageLines()); return true
            case "b": moveLines(by: -pageLines()); return true
            default: resetPending(); return true // unmapped ⌃-chord: no-op, never the editor's Cocoa binding
            }
        }
        let sel = textView?.selectedRange() ?? NSRange(location: caret, length: 0)
        let linewise = mode == .visualLine
        switch ch {
        case "v": if mode == .visual { leaveVisual() } else { mode = .visual; updateVisualSelection() }
        case "V": if mode == .visualLine { leaveVisual() } else { mode = .visualLine; updateVisualSelection() }
        case "o", "O": let head = visualHead; visualAnchor = head; setCaretKeepingVisual(sel.location == head ? NSMaxRange(sel) - 1 : sel.location)
        case "d", "x": beginRecording(key); mode = .normal; apply(.delete, to: sel, linewise: linewise); finishRecording()
        case "c", "s": beginRecording(key); mode = .normal; apply(.change, to: sel, linewise: linewise)
        case "y": mode = .normal; apply(.yank, to: sel, linewise: linewise)
        case ">": beginRecording(key); mode = .normal; shiftLines(sel, outdent: false); finishRecording()
        case "<": beginRecording(key); mode = .normal; shiftLines(sel, outdent: true); finishRecording()
        case "~", "u", "U":
            beginRecording(key); mode = .normal
            changeCase(ch == "~" ? .toggleCase : ch == "u" ? .lowercase : .uppercase, in: sel)
            finishRecording()
        case "r": beginRecording(key); pending = .replaceChar
        case "D", "X":
            // Linewise delete of every selected line, wherever the selection ends sit.
            beginRecording(key); mode = .normal
            apply(.delete, to: lineRange(sel, includeTrailingNewline: true), linewise: true)
            finishRecording()
        case "C", "S", "R":
            // Linewise change: clear the selected lines (indent kept) and insert.
            beginRecording(key); mode = .normal
            let lines = linesSpanned(from: sel.location, to: max(sel.location, NSMaxRange(sel) - 1))
            setCaret(sel.location)
            changeLines(count: lines)
        case "Y":
            mode = .normal
            apply(.yank, to: lineRange(sel, includeTrailingNewline: true), linewise: true)
        case "J": beginRecording(key); mode = .normal; setCaret(sel.location); joinLines(count: max(2, linesSpanned(from: sel.location, to: NSMaxRange(sel) - 1))); finishRecording()
        case "p", "P":
            beginRecording(key); mode = .normal
            let reg = registerForPaste()
            store(sel, linewise: linewise)
            if let reg { replace(sel, with: reg.text, actionName: "Paste"); setCaret(charBefore(sel.location + (reg.text as NSString).length)) }
            clampNormalCaret(); finishRecording()
        case "i", "a": pending = .textObject(inner: ch == "i")
        case "f", "F", "t", "T": pending = .find(forward: ch == "f" || ch == "t", till: ch == "t" || ch == "T"); count = n
        case "g": pending = .g; count = n
        case "'", "`": pending = .jumpMark(exact: ch == "`")
        case "\"": pending = .register
        case "m": pending = .mark
        case ":": commandLine = (":", "'<,'>", sel.location)
        case "/", "?": commandLine = (ch, "", caret)
        case "n": searchAgain(reverse: false, count: n ?? 1)
        case "N": searchAgain(reverse: true, count: n ?? 1)
        case "*": searchWordUnderCaret(count: n ?? 1, forward: true)
        case "#": searchWordUnderCaret(count: n ?? 1, forward: false)
        default:
            // Visual mode owns the keyboard too: an unmapped key is consumed
            // doing nothing. Returning false would hand it to the editor,
            // which would replace the entire selection with that character.
            guard let m = motion(for: ch, count: n) else { resetPending(); return true }
            move(m)
        }
        return true
    }

    /// The moving end of the visual selection (the caret in Vim terms).
    private var visualHead: Int {
        let sel = textView?.selectedRange() ?? NSRange(location: 0, length: 0)
        if sel.length == 0 { return sel.location }
        return sel.location == visualAnchor ? max(sel.location, NSMaxRange(sel) - 1) : sel.location
    }

    private func setSelection(_ r: NSRange) {
        textView?.setSelectedRange(r)
        textView?.scrollRangeToVisible(NSRange(location: r.location, length: 0))
    }

    private func setCaretKeepingVisual(_ p: Int) {
        let head = min(max(p, 0), max(0, length))
        let lo = min(visualAnchor, head), hi = max(visualAnchor, head)
        if mode == .visualLine {
            setSelection(lineRange(NSRange(location: lo, length: hi - lo + 1), includeTrailingNewline: true))
        } else {
            setSelection(NSRange(location: lo, length: min(length, max(hi + 1, charAfter(hi))) - lo))
        }
    }

    private func updateVisualSelection() { setCaretKeepingVisual(visualHead) }

    private func leaveVisual() {
        let head = visualHead
        mode = .normal
        resetPending()
        setCaret(head)
        clampNormalCaret()
    }

    // MARK: motions

    enum Motion: Equatable {
        case left(count: Int), right(count: Int), up(count: Int), down(count: Int)
        /// `gj`/`gk`: one *visual* row (line fragment), which is what the user
        /// sees when a paragraph wraps. Exclusive, like Vim's.
        case visualDown(count: Int), visualUp(count: Int)
        /// `g0`/`g^`/`g$`: the ends of the visual row.
        case rowStart, rowFirstNonBlank, rowEnd
        case wordStart(count: Int, big: Bool), wordEnd(count: Int, big: Bool), wordBack(count: Int, big: Bool)
        /// `ge`/`gE`: end of the previous word, inclusive.
        case wordEndBack(count: Int, big: Bool)
        /// `cw` on a non-blank: `ce` whose first end is the current word's.
        case changeWordEnd(count: Int, big: Bool)
        case lineStart, firstNonBlank, lineEnd(count: Int), toLineEnd(count: Int)
        /// `-` / `+` (and Enter): first non-blank of the line `count` above/below. Linewise.
        case lineUpToFirstNonBlank(count: Int), lineDownToFirstNonBlank(count: Int)
        /// `_`: first non-blank, `count`-1 lines down. Linewise.
        case firstNonBlankDown(count: Int)
        /// `g_`: last non-blank of the line `count`-1 down. Inclusive.
        case lastNonBlank(count: Int)
        /// `|`: column `count` (1-based) of the current line.
        case column(Int)
        case line(number: Int), lastLine
        case paragraphForward(count: Int), paragraphBack(count: Int)
        case sentenceForward(count: Int), sentenceBack(count: Int)
        case findChar(Character, forward: Bool, till: Bool, count: Int)
        case repeatFind(count: Int, reverse: Bool)
        case matchPair
        case screenTop(count: Int), screenMiddle, screenBottom(count: Int)
        case absolute(Int, linewise: Bool)
    }

    struct Target: Equatable {
        var position: Int
        var linewise = false
        var inclusive = false
    }

    private func motion(for ch: Character, count n: Int?) -> Motion? {
        let c = n ?? 1
        switch ch {
        case "h": return .left(count: c)
        case "l", " ": return .right(count: c)
        case "j": return .down(count: c)
        case "k": return .up(count: c)
        case "w": return .wordStart(count: c, big: false)
        case "W": return .wordStart(count: c, big: true)
        case "e": return .wordEnd(count: c, big: false)
        case "E": return .wordEnd(count: c, big: true)
        case "b": return .wordBack(count: c, big: false)
        case "B": return .wordBack(count: c, big: true)
        case "0": return .lineStart
        case "^": return .firstNonBlank
        case "$": return .lineEnd(count: c)
        case "G": return n.map { .line(number: $0 - 1) } ?? .lastLine
        case "{": return .paragraphBack(count: c)
        case "}": return .paragraphForward(count: c)
        case "(": return .sentenceBack(count: c)
        case ")": return .sentenceForward(count: c)
        case ";": return .repeatFind(count: c, reverse: false)
        case ",": return .repeatFind(count: c, reverse: true)
        case "%": return .matchPair
        case "H": return .screenTop(count: c)
        case "M": return .screenMiddle
        case "L": return .screenBottom(count: c)
        case "-": return .lineUpToFirstNonBlank(count: c)
        case "+": return .lineDownToFirstNonBlank(count: c)
        case "_": return .firstNonBlankDown(count: c)
        case "|": return .column(c)
        default: return nil
        }
    }

    private func move(_ m: Motion) {
        guard let t = resolve(m) else { return }
        switch m {
        case .line, .lastLine, .matchPair, .absolute: recordJump(from: caret)
        default: break
        }
        switch m {
        case .up, .down: preferredVisualColumn = nil
        case .visualDown, .visualUp: preferredColumn = nil
        default: preferredColumn = nil; preferredVisualColumn = nil
        }
        if mode == .visual || mode == .visualLine {
            setCaretKeepingVisual(t.position)
        } else {
            setCaret(t.position)
            clampNormalCaret()
        }
    }

    /// Records `p` (the position *before* a "big" jump) on the jumplist and
    /// as the `` ` ``/`'` last-jump marks — `` ` `` the exact position,
    /// `'` its line (Vim's own distinction between the two).
    private func recordJump(from p: Int) {
        jumps.removeAll { $0 == p }
        jumps.append(p)
        if jumps.count > 100 { jumps.removeFirst() }
        jumpIndex = jumps.count
        marks["`"] = p
        marks["'"] = lineStart(p)
    }

    /// `C-o`: back one step in the jumplist, remembering the position being
    /// left (once) so `C-i` can return to it.
    private func jumpBack() {
        guard jumpIndex > 0 else { return }
        if jumpIndex == jumps.count { jumps.append(caret) }
        jumpIndex -= 1
        setCaret(min(jumps[jumpIndex], length))
        clampNormalCaret()
    }

    /// `C-i`: forward one step in the jumplist.
    private func jumpForward() {
        guard jumpIndex + 1 < jumps.count else { return }
        jumpIndex += 1
        setCaret(min(jumps[jumpIndex], length))
        clampNormalCaret()
    }

    /// `C-a`/`C-x`: the number at or after the caret on the current line
    /// (decimal only, an optional leading `-`), incremented by `delta`;
    /// the caret lands on its last digit. A no-op if the line has none.
    private func incrementNumber(by delta: Int) {
        let ls = lineStart(caret), le = contentEnd(caret)
        guard le > ls else { return }
        let lineNS = text.substring(with: NSRange(location: ls, length: le - ls)) as NSString
        let col = caret - ls
        func isDigit(_ i: Int) -> Bool { i < lineNS.length && lineNS.character(at: i) >= 0x30 && lineNS.character(at: i) <= 0x39 }
        var i = 0
        var found: (start: Int, end: Int)?
        while i < lineNS.length {
            if isDigit(i) {
                var j = i
                while isDigit(j) { j += 1 }
                if j > col {
                    let s = (i > 0 && lineNS.character(at: i - 1) == 0x2D) ? i - 1 : i
                    found = (s, j)
                    break
                }
                i = j
            } else {
                i += 1
            }
        }
        guard let (s, e) = found, let value = Int(lineNS.substring(with: NSRange(location: s, length: e - s))) else { return }
        let newText = String(value + delta)
        replace(NSRange(location: ls + s, length: e - s), with: newText, actionName: "Increment")
        setCaret(ls + s + (newText as NSString).length - 1)
    }

    private func moveLines(by delta: Int) {
        guard delta != 0 else { return }
        move(delta > 0 ? .down(count: delta) : .up(count: -delta))
    }

    /// `zt`/`zb` (and `z-`): scroll so the caret's line touches the top or
    /// bottom edge of the visible rect (clamped to the document's ends).
    private func scrollCaretLine(toTop: Bool) {
        guard let tv = textView, let lm = tv.layoutManager, lm.numberOfGlyphs > 0 else { return }
        let glyph = min(lm.glyphIndexForCharacter(at: min(caret, max(0, length - 1))), lm.numberOfGlyphs - 1)
        var rect = lm.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
        rect.origin.y += tv.textContainerInset.height
        guard let clip = tv.enclosingScrollView?.contentView else { tv.scrollRangeToVisible(NSRange(location: caret, length: 0)); return }
        let visibleHeight = clip.documentVisibleRect.height
        let maxY = max(0, tv.bounds.height - visibleHeight)
        let y = toTop ? rect.minY : rect.maxY - visibleHeight
        clip.scroll(to: NSPoint(x: clip.documentVisibleRect.origin.x, y: min(max(0, y), maxY)))
        tv.enclosingScrollView?.reflectScrolledClipView(clip)
    }

    private func pageLines() -> Int {
        guard let tv = textView, let lm = tv.layoutManager else { return 20 }
        let lineHeight = lm.defaultLineHeight(for: tv.font ?? NSFont.systemFont(ofSize: 13))
        let visible = tv.enclosingScrollView?.documentVisibleRect.height ?? tv.visibleRect.height
        return max(1, Int(visible / max(lineHeight, 1)))
    }

    /// Where a motion lands from the current caret (nil: cannot move).
    func resolve(_ m: Motion) -> Target? {
        let c = mode == .visual || mode == .visualLine ? visualHead : caret
        switch m {
        case .left(let n): return Target(position: retreat(c, by: n, limit: lineStart(c)))
        case .right(let n):
            let limit = mode == .insert ? contentEnd(c) : max(lineStart(c), charBefore(contentEnd(c)))
            return Target(position: advance(c, by: n, limit: limit))
        case .down(let n), .up(let n):
            let column = preferredColumn ?? (c - lineStart(c))
            preferredColumn = column
            var down = false
            if case .down = m { down = true }
            let (s, moved) = lineStart(movingLines: down ? n : -n, from: c)
            if moved == 0 { return nil }
            let e = contentEnd(s)
            let last = mode == .insert ? e : max(s, e - 1)
            var position = min(last, s + column)
            if let tv = textView as? CompletingTextView {
                position = tv.folds.adjustLinewise(from: c, to: position)
            }
            return Target(position: position, linewise: true)
        case .visualDown(let n), .visualUp(let n):
            var down = true
            if case .visualUp = m { down = false }
            guard var row = visualRow(containing: c) else { return nil }
            let column = preferredVisualColumn ?? (c - row.location)
            preferredVisualColumn = column
            var moved = 0
            for _ in 0..<n {
                guard let next = visualRow(adjacentTo: row, down: down) else { break }
                row = next
                moved += 1
            }
            guard moved > 0 else { return nil }
            return Target(position: min(lastCaretPosition(inRow: row), row.location + column))
        case .rowStart, .rowFirstNonBlank, .rowEnd:
            guard let row = visualRow(containing: c) else { return nil }
            switch m {
            case .rowEnd: return Target(position: lastCaretPosition(inRow: row), inclusive: true)
            case .rowFirstNonBlank:
                var i = row.location
                let last = lastCaretPosition(inRow: row)
                while i < last, isBlank(text.character(at: i)) { i += 1 }
                return Target(position: i)
            default: return Target(position: row.location)
            }
        case .wordStart(let n, let big):
            var p = c
            for _ in 0..<n { p = nextWordStart(from: p, big: big) }
            return Target(position: p)
        case .wordEnd(let n, let big):
            var p = c
            for _ in 0..<n { p = nextWordEnd(from: p, big: big) }
            return Target(position: p, inclusive: true)
        case .changeWordEnd(let n, let big):
            // (from the character before: the first end is the caret's word's)
            var p = c - 1
            for _ in 0..<n { p = nextWordEnd(from: p, big: big) }
            return Target(position: max(p, c), inclusive: true)
        case .wordBack(let n, let big):
            var p = c
            for _ in 0..<n { p = previousWordStart(from: p, big: big) }
            return Target(position: p)
        case .wordEndBack(let n, let big):
            var p = c
            for _ in 0..<n { p = previousWordEnd(from: p, big: big) }
            return Target(position: p, inclusive: true)
        case .lineStart: return Target(position: lineStart(c))
        case .firstNonBlank: return Target(position: firstNonBlank(fromLineStart: lineStart(c)))
        case .lineEnd(let n):
            var e = lineEnd(c)
            for _ in 1..<max(1, n) where e < length { e = lineEnd(e + 1) }
            e = contentEnd(e)
            return Target(position: mode == .insert ? e : max(lineStart(e), charBefore(e)), inclusive: true)
        case .toLineEnd(let n):
            var e = lineEnd(c)
            for _ in 1..<max(1, n) where e < length { e = lineEnd(e + 1) }
            return Target(position: contentEnd(e))
        case .lineUpToFirstNonBlank(let n), .lineDownToFirstNonBlank(let n):
            var down = false
            if case .lineDownToFirstNonBlank = m { down = true }
            let (s, moved) = lineStart(movingLines: down ? n : -n, from: c)
            guard moved > 0 else { return nil }
            return Target(position: firstNonBlank(fromLineStart: s), linewise: true)
        case .firstNonBlankDown(let n):
            let s = lineStart(movingLines: n - 1, from: c).start
            return Target(position: firstNonBlank(fromLineStart: s), linewise: true)
        case .lastNonBlank(let n):
            var e = lineEnd(c)
            for _ in 1..<max(1, n) where e < length { e = lineEnd(e + 1) }
            var i = max(lineStart(e), charBefore(contentEnd(e)))
            while i > lineStart(i), let d = char(at: i), d == 0x20 || d == 0x09 { i -= 1 }
            return Target(position: i, inclusive: true)
        case .column(let n):
            let s = lineStart(c)
            let limit = mode == .insert ? contentEnd(c) : max(s, contentEnd(c) - 1)
            return Target(position: min(s + max(1, n) - 1, limit))
        case .line(let number):
            let s = lineStart(ofLine: min(max(0, number), lineCount - 1))
            return Target(position: firstNonBlank(fromLineStart: s), linewise: true)
        case .lastLine:
            return Target(position: firstNonBlank(fromLineStart: lineStart(length)), linewise: true)
        case .paragraphForward(let n):
            var p = c
            for _ in 0..<n { p = nextParagraphBoundary(from: p) }
            return Target(position: p)
        case .paragraphBack(let n):
            var p = c
            for _ in 0..<n { p = previousParagraphBoundary(from: p) }
            return Target(position: p)
        case .sentenceForward(let n):
            var p = c
            for _ in 0..<n { p = nextSentenceStart(from: p) }
            return Target(position: p)
        case .sentenceBack(let n):
            var p = c
            for _ in 0..<n { p = previousSentenceStart(from: p) }
            return Target(position: p)
        case .findChar(let ch, let forward, let till, let n):
            guard let p = findChar(ch, from: c, forward: forward, till: till, count: n) else { return nil }
            return Target(position: p, inclusive: forward)
        case .repeatFind(let n, let reverse):
            guard let f = lastFind else { return nil }
            let forward = reverse ? !f.forward : f.forward
            guard let p = findChar(f.char, from: c, forward: forward, till: f.till, count: n, repeating: true) else { return nil }
            return Target(position: p, inclusive: forward)
        case .matchPair:
            guard let p = matchingPair(from: c) else { return nil }
            return Target(position: p, inclusive: true)
        case .screenTop(let n): return screenLineTarget(y: { $0.minY + 1 }, linesInward: n - 1)
        case .screenMiddle: return screenLineTarget(y: { $0.midY }, linesInward: 0)
        case .screenBottom(let n): return screenLineTarget(y: { $0.maxY - 1 }, linesInward: -(n - 1))
        case .absolute(let p, let linewise):
            return Target(position: min(max(0, p), length), linewise: linewise)
        }
    }

    /// `H`/`M`/`L`: the first non-blank of a screen line; a count moves
    /// `linesInward` logical lines into the screen (down from `H`, up from `L`).
    private func screenLineTarget(y: (NSRect) -> CGFloat, linesInward: Int) -> Target? {
        guard let tv = textView else { return nil }
        let visible = tv.enclosingScrollView?.documentVisibleRect ?? tv.visibleRect
        let idx = tv.characterIndexForInsertion(at: NSPoint(x: visible.minX + tv.textContainerInset.width, y: y(visible)))
        let s = lineStart(movingLines: linesInward, from: min(idx, length)).start
        return Target(position: firstNonBlank(fromLineStart: s), linewise: true)
    }

    // MARK: visual rows (line fragments)

    /// The character range of the line fragment `p` sits on — one *visual*
    /// row, which is a whole logical line when nothing wraps and a slice of
    /// one when it does. Nil when there is no laid-out text to ask (no text
    /// view, an empty buffer, TextKit 2 without a layout manager): every
    /// caller then treats the motion as "cannot move", never as a silent
    /// fall-back to logical lines, which would move the caret somewhere the
    /// user did not ask for.
    func visualRow(containing p: Int) -> NSRange? {
        guard let tv = textView, let lm = tv.layoutManager, tv.textContainer != nil, lm.numberOfGlyphs > 0 else { return nil }
        let clamped = max(0, min(p, length))
        // The empty line after a trailing newline has no glyphs at all, so the
        // layout manager would answer with the row above it. `j` reaches that
        // line, so the visual-row motions must see it as its own row.
        if clamped == length, length > 0, text.character(at: length - 1) == 0x0A { return NSRange(location: length, length: 0) }
        // A caret at the very end of the buffer has no glyph of its own.
        let glyph = min(lm.glyphIndexForCharacter(at: clamped), lm.numberOfGlyphs - 1)
        var fragment = NSRange()
        _ = lm.lineFragmentRect(forGlyphAt: glyph, effectiveRange: &fragment)
        guard fragment.length > 0 else { return nil }
        return lm.characterRange(forGlyphRange: fragment, actualGlyphRange: nil)
    }

    /// The row directly above or below `row`, or nil at the buffer's ends.
    private func visualRow(adjacentTo row: NSRange, down: Bool) -> NSRange? {
        guard down else {
            let probe = row.location - 1
            guard probe >= 0, let next = visualRow(containing: probe), next != row else { return nil }
            return next
        }
        let probe = NSMaxRange(row)
        guard probe <= length else { return nil }
        if probe == length {
            // The empty line after a trailing newline has no glyphs of its own,
            // so `visualRow` cannot find it; `j` reaches it and `gj` must too.
            guard length > 0, row.location < length, text.character(at: length - 1) == 0x0A else { return nil }
            return NSRange(location: length, length: 0)
        }
        guard let next = visualRow(containing: probe), next != row else { return nil }
        return next
    }

    /// The rightmost position the normal-mode caret may take on `row`: the
    /// row's last character, with a trailing newline excluded. Insert mode may
    /// sit one past it, as everywhere else here.
    private func lastCaretPosition(inRow row: NSRange) -> Int {
        guard row.length > 0 else { return row.location } // the empty final line
        var end = NSMaxRange(row)
        if end <= length, text.character(at: end - 1) == 0x0A { end -= 1 }
        return mode == .insert ? end : max(row.location, end - 1)
    }

    // MARK: character classes and scanning

    private func isBlank(_ c: unichar) -> Bool { c == 0x20 || c == 0x09 || c == 0x0A || c == 0x0D }
    private func isWordChar(_ c: unichar) -> Bool {
        (c >= 0x30 && c <= 0x39) || (c >= 0x41 && c <= 0x5A) || (c >= 0x61 && c <= 0x7A) || c == 0x5F || c > 0x7F
    }
    /// 0 blank, 1 word, 2 punctuation (big words: everything non-blank is class 1).
    private func cls(_ c: unichar, big: Bool) -> Int {
        if isBlank(c) { return 0 }
        if big || isWordChar(c) { return 1 }
        return 2
    }

    private func nextWordStart(from p: Int, big: Bool) -> Int {
        guard p < length else { return length }
        var i = p
        let k = cls(text.character(at: i), big: big)
        if k != 0 { while i < length, cls(text.character(at: i), big: big) == k { i += 1 } }
        // Skip blanks, but an empty line is a word.
        while i < length, isBlank(text.character(at: i)) {
            if text.character(at: i) == 0x0A, i + 1 < length, text.character(at: i + 1) == 0x0A, i > p { return i + 1 }
            i += 1
        }
        return i
    }

    private func nextWordEnd(from p: Int, big: Bool) -> Int {
        var i = p + 1
        while i < length, isBlank(text.character(at: i)) { i += 1 }
        guard i < length else { return max(0, length - 1) }
        let k = cls(text.character(at: i), big: big)
        while i + 1 < length, cls(text.character(at: i + 1), big: big) == k { i += 1 }
        return i
    }

    private func previousWordStart(from p: Int, big: Bool) -> Int {
        var i = p - 1
        while i > 0, isBlank(text.character(at: i)) { i -= 1 }
        guard i > 0 else { return 0 }
        let k = cls(text.character(at: i), big: big)
        while i > 0, cls(text.character(at: i - 1), big: big) == k { i -= 1 }
        return i
    }

    /// `ge`/`gE`: the last character of the word run before `p` (a position
    /// whose following character is blank or of another class).
    private func previousWordEnd(from p: Int, big: Bool) -> Int {
        var i = min(p, length) - 1
        while i > 0 {
            let k = cls(text.character(at: i), big: big)
            if k != 0 {
                let next = i + 1 < length ? cls(text.character(at: i + 1), big: big) : 0
                if next != k { return i }
            }
            i -= 1
        }
        return 0
    }

    private func isBlankLine(at s: Int) -> Bool { s >= length || text.character(at: s) == 0x0A }

    private func nextParagraphBoundary(from p: Int) -> Int {
        var s = lineStart(p)
        // Skip blank lines, then non-blank lines; stop on the next blank line.
        while s < length, isBlankLine(at: s) { s = lineEnd(s) + 1 }
        while s < length, !isBlankLine(at: s) { s = lineEnd(s) + 1 }
        return min(s, length)
    }

    private func previousParagraphBoundary(from p: Int) -> Int {
        var s = lineStart(p)
        if s == 0 { return 0 }
        s = lineStart(s - 1)
        while s > 0, isBlankLine(at: s) { s = lineStart(s - 1) }
        while s > 0, !isBlankLine(at: lineStart(s - 1)) { s = lineStart(s - 1) }
        if s > 0, isBlankLine(at: lineStart(s - 1)) { return lineStart(s - 1) }
        return 0
    }

    private func isSentenceEnd(_ i: Int) -> Bool {
        guard let c = char(at: i), c == 0x2E || c == 0x21 || c == 0x3F else { return false }
        var j = i + 1
        while let d = char(at: j), d == 0x29 || d == 0x5D || d == 0x22 || d == 0x27 { j += 1 }
        guard let d = char(at: j) else { return true }
        return isBlank(d)
    }

    private func nextSentenceStart(from p: Int) -> Int {
        var i = p
        while i < length {
            if isSentenceEnd(i) {
                var j = i + 1
                while let d = char(at: j), d == 0x29 || d == 0x5D || d == 0x22 || d == 0x27 { j += 1 }
                while j < length, isBlank(text.character(at: j)) { j += 1 }
                if j > p { return min(j, length) }
            }
            if text.character(at: i) == 0x0A, i + 1 < length, text.character(at: i + 1) == 0x0A {
                var j = i + 1
                while j < length, isBlank(text.character(at: j)) { j += 1 }
                if j > p { return j }
            }
            i += 1
        }
        return length
    }

    private func previousSentenceStart(from p: Int) -> Int {
        var i = p - 1
        while i > 0, isBlank(text.character(at: i)) { i -= 1 }
        while i > 0 {
            i -= 1
            if isSentenceEnd(i) || (text.character(at: i) == 0x0A && i + 1 < length && text.character(at: i + 1) == 0x0A) {
                var j = i + 1
                while j < length, isBlank(text.character(at: j)) || text.character(at: j) == 0x29 || text.character(at: j) == 0x22 { j += 1 }
                if j < p { return j }
            }
        }
        return 0
    }

    private func findChar(_ ch: Character, from p: Int, forward: Bool, till: Bool, count: Int, repeating: Bool = false) -> Int? {
        let target = String(ch) as NSString
        guard target.length == 1 else { return nil }
        let u = target.character(at: 0)
        var found = p
        for k in 0..<count {
            var i = forward ? found + 1 : found - 1
            if till, repeating, k == 0 { i += forward ? 1 : -1 } // `;` after `t` must not stick
            let lo = lineStart(p), hi = lineEnd(p)
            while i >= lo, i < hi {
                if text.character(at: i) == u { break }
                i += forward ? 1 : -1
            }
            guard i >= lo, i < hi else { return nil }
            found = i
        }
        return till ? found + (forward ? -1 : 1) : found
    }

    /// `%`: the bracket pair at or after the caret on its line, or the
    /// `\begin`/`\end` partner when the caret is on one (EditorNavigation.swift).
    private func matchingPair(from p: Int) -> Int? {
        if let pair = EditorNavigation.environmentPair(at: p, in: text), let end = pair.end {
            let onBegin = NSLocationInRange(p, pair.begin) || p == NSMaxRange(pair.begin)
            return onBegin ? end.location : pair.begin.location
        }
        let openers: [unichar: unichar] = [0x28: 0x29, 0x5B: 0x5D, 0x7B: 0x7D]
        let closers: [unichar: unichar] = [0x29: 0x28, 0x5D: 0x5B, 0x7D: 0x7B]
        var i = p
        let end = lineEnd(p)
        while i < end, openers[text.character(at: i)] == nil, closers[text.character(at: i)] == nil { i += 1 }
        guard i < end else { return nil }
        let c = text.character(at: i)
        if let close = openers[c] {
            var depth = 0, j = i
            while j < length {
                let d = text.character(at: j)
                if d == c { depth += 1 } else if d == close { depth -= 1; if depth == 0 { return j } }
                j += 1
            }
        } else if let open = closers[c] {
            var depth = 0, j = i
            while j >= 0 {
                let d = text.character(at: j)
                if d == c { depth += 1 } else if d == open { depth -= 1; if depth == 0 { return j } }
                j -= 1
            }
        }
        return nil
    }

    // MARK: text objects

    /// `iw aw i( a( i[ a[ i{ a{ i" a" i$ a$ ie ae ip ap` (and `ib ab iB aB`) around the caret.
    func textObject(_ ch: Character, inner: Bool) -> NSRange? {
        let c = caret
        switch ch {
        case "w", "W":
            guard c < length else { return nil }
            let big = ch == "W"
            let k = cls(text.character(at: c), big: big)
            var s = c, e = c
            while s > 0, cls(text.character(at: s - 1), big: big) == k, text.character(at: s - 1) != 0x0A { s -= 1 }
            while e + 1 < length, cls(text.character(at: e + 1), big: big) == k, text.character(at: e + 1) != 0x0A { e += 1 }
            if !inner {
                var f = e + 1
                if k != 0 {
                    while f < length, let d = char(at: f), d == 0x20 || d == 0x09 { f += 1 }
                    if f == e + 1 { // no trailing blanks: take the leading ones
                        while s > 0, let d = char(at: s - 1), d == 0x20 || d == 0x09 { s -= 1 }
                    }
                } else {
                    let k2 = f < length ? cls(text.character(at: f), big: big) : 0
                    while f < length, cls(text.character(at: f), big: big) == k2, text.character(at: f) != 0x0A { f += 1 }
                }
                e = f - 1
            }
            return NSRange(location: s, length: e - s + 1)
        case "(", ")", "b": return bracketObject(open: 0x28, close: 0x29, inner: inner)
        case "[", "]": return bracketObject(open: 0x5B, close: 0x5D, inner: inner)
        case "{", "}", "B": return bracketObject(open: 0x7B, close: 0x7D, inner: inner)
        case "\"", "'", "`": return quoteObject(String(ch).utf16.first!, inner: inner)
        case "$": return mathObject(inner: inner)
        case "e": return environmentObject(inner: inner)
        case "p": return paragraphObject(inner: inner)
        case "<", ">": return bracketObject(open: 0x3C, close: 0x3E, inner: inner)
        case "s": return sentenceObject(inner: inner)
        case "t": return tagObject(inner: inner)
        default: return nil
        }
    }

    /// `is`/`as`: the sentence containing the caret, on the same boundaries
    /// `(`/`)` jump between — `as` keeps the whitespace up to the next
    /// sentence, `is` stops at the sentence-ending punctuation.
    private func sentenceObject(inner: Bool) -> NSRange? {
        guard length > 0 else { return nil }
        let c = min(caret, length - 1)
        let start = previousSentenceStart(from: c + 1)
        var end = nextSentenceStart(from: c)
        if end <= start { end = length }
        if inner {
            var e = end
            while e > start, isBlank(text.character(at: e - 1)) { e -= 1 }
            return NSRange(location: start, length: max(0, e - start))
        }
        return NSRange(location: start, length: end - start)
    }

    /// `it`/`at`: the innermost `<tag ...>…</tag>` pair around the caret.
    /// Self-closing tags (`<br/>`) and non-tag angle brackets (`<!-- -->`,
    /// `<?…?>`) never open a pair.
    private func tagObject(inner: Bool) -> NSRange? {
        guard length > 0 else { return nil }
        let c = min(caret, length - 1)
        var stack: [(range: NSRange, name: String)] = []
        var best: (open: NSRange, close: NSRange)?
        var i = 0
        while i < length {
            guard text.character(at: i) == 0x3C /* < */ else { i += 1; continue }
            var j = i + 1
            while j < length, text.character(at: j) != 0x3E /* > */ { j += 1 }
            guard j < length else { break }
            let token = NSRange(location: i, length: j - i + 1)
            let inside = text.substring(with: NSRange(location: i + 1, length: j - i - 1))
            if inside.hasPrefix("/") {
                let name = inside.dropFirst().trimmingCharacters(in: .whitespaces)
                if let top = stack.last, top.name == name {
                    stack.removeLast()
                    if best == nil, top.range.location <= c, c < NSMaxRange(token) { best = (top.range, token) }
                }
            } else if !inside.hasPrefix("!"), !inside.hasPrefix("?"), !inside.hasSuffix("/") {
                let name = String(inside.split(whereSeparator: { $0 == " " || $0 == "\t" || $0 == "\n" }).first ?? "")
                if !name.isEmpty { stack.append((token, name)) }
            }
            i = j + 1
        }
        guard let m = best else { return nil }
        if inner {
            let s = NSMaxRange(m.open), e = m.close.location
            return NSRange(location: s, length: max(0, e - s))
        }
        return NSRange(location: m.open.location, length: NSMaxRange(m.close) - m.open.location)
    }

    /// `ip`/`ap`: the block of lines around the caret sharing its blankness
    /// (a paragraph, or a run of blank lines); `ap` adds the following
    /// opposite block (trailing blanks after a paragraph, the paragraph after
    /// leading blanks), or the leading blanks when the paragraph ends the
    /// buffer. Whole lines, trailing newline included.
    private func paragraphObject(inner: Bool) -> NSRange? {
        guard length > 0 else { return nil }
        // Line starts, walked outward from the caret's line (never from 0).
        func previous(_ s: Int) -> Int? { s > 0 ? lineStart(s - 1) : nil }
        func next(_ s: Int) -> Int? { let e = lineEnd(s); return e < length ? e + 1 : nil }
        let startLine = lineStart(caret)
        let onBlank = isBlankLine(at: startLine)
        var first = startLine
        while let p = previous(first), isBlankLine(at: p) == onBlank { first = p }
        var last = startLine
        while let q = next(last), isBlankLine(at: q) == onBlank { last = q }
        if !inner {
            if next(last) != nil {
                while let q = next(last), isBlankLine(at: q) == !onBlank { last = q }
            } else if !onBlank {
                while let p = previous(first), isBlankLine(at: p) { first = p }
            }
        }
        let s = first
        var e = lineEnd(last)
        if e < length { e += 1 }
        return NSRange(location: s, length: e - s)
    }

    private func bracketObject(open: unichar, close: unichar, inner: Bool) -> NSRange? {
        let c = caret
        // Find the innermost unmatched opener before (or at) the caret.
        var depth = 0, i = min(c, length - 1)
        guard i >= 0 else { return nil }
        if text.character(at: i) == close { i -= 1 }
        var openAt: Int?
        while i >= 0 {
            let d = text.character(at: i)
            if d == close { depth += 1 } else if d == open { if depth == 0 { openAt = i; break }; depth -= 1 }
            i -= 1
        }
        guard let s = openAt else { return nil }
        depth = 0
        var j = s
        var closeAt: Int?
        while j < length {
            let d = text.character(at: j)
            if d == open { depth += 1 } else if d == close { depth -= 1; if depth == 0 { closeAt = j; break } }
            j += 1
        }
        guard let e = closeAt else { return nil }
        return inner ? NSRange(location: s + 1, length: e - s - 1) : NSRange(location: s, length: e - s + 1)
    }

    private func quoteObject(_ q: unichar, inner: Bool) -> NSRange? {
        let c = caret
        let ls = lineStart(c), le = lineEnd(c)
        var quotes: [Int] = []
        var i = ls
        while i < le { if text.character(at: i) == q, i == ls || text.character(at: i - 1) != 0x5C { quotes.append(i) }; i += 1 }
        guard quotes.count >= 2 else { return nil }
        var pair: (Int, Int)?
        var k = 0
        while k + 1 < quotes.count {
            if c <= quotes[k + 1] { pair = (quotes[k], quotes[k + 1]); break }
            k += 2
        }
        guard let (s, e) = pair else { return nil }
        return inner ? NSRange(location: s + 1, length: e - s - 1) : NSRange(location: s, length: e - s + 1)
    }

    /// `$…$` (or `$$…$$`) around the caret on its line.
    private func mathObject(inner: Bool) -> NSRange? {
        let c = caret
        let ls = lineStart(c), le = lineEnd(c)
        var dollars: [NSRange] = []
        var i = ls
        while i < le {
            if text.character(at: i) == 0x24, i == ls || text.character(at: i - 1) != 0x5C {
                if i + 1 < le, text.character(at: i + 1) == 0x24 { dollars.append(NSRange(location: i, length: 2)); i += 2; continue }
                dollars.append(NSRange(location: i, length: 1))
            }
            i += 1
        }
        var k = 0
        while k + 1 < dollars.count {
            let open = dollars[k], close = dollars[k + 1]
            if c < NSMaxRange(close) {
                return inner ? NSRange(location: NSMaxRange(open), length: close.location - NSMaxRange(open))
                    : NSRange(location: open.location, length: NSMaxRange(close) - open.location)
            }
            k += 2
        }
        return nil
    }

    /// `ie`/`ae`: the innermost `\begin{X}…\end{X}` around the caret
    /// (`EditorNavigation.enclosingEnvironment`); inner is the body between them.
    private func environmentObject(inner: Bool) -> NSRange? {
        guard let pair = EditorNavigation.enclosingEnvironment(at: caret, in: text), let end = pair.end else { return nil }
        if !inner { return NSRange(location: pair.begin.location, length: NSMaxRange(end) - pair.begin.location) }
        var s = NSMaxRange(pair.begin), e = end.location
        // Whole body lines when `\begin` and `\end` sit on their own lines.
        if let c = char(at: s), c == 0x0A, lineStart(e) == firstNonBlank(fromLineStart: lineStart(e)) || e == firstNonBlank(fromLineStart: lineStart(e)) {
            s += 1
            e = lineStart(e)
        }
        return NSRange(location: s, length: max(0, e - s))
    }

    // MARK: search (`/ ? n N *`)

    private func search(_ pattern: String, from p: Int, forward: Bool, wrap: Bool = true) -> NSRange? {
        guard !pattern.isEmpty else { return nil }
        let opts: NSString.CompareOptions = forward ? [] : [.backwards]
        let caseOpts: NSString.CompareOptions = pattern.lowercased() == pattern ? [.caseInsensitive] : [] // smartcase
        if forward {
            let start = min(p + 1, length)
            let r = text.range(of: pattern, options: opts.union(caseOpts), range: NSRange(location: start, length: length - start))
            if r.location != NSNotFound { return r }
            guard wrap else { return nil }
            let w = text.range(of: pattern, options: opts.union(caseOpts), range: NSRange(location: 0, length: length))
            return w.location == NSNotFound ? nil : w
        } else {
            let r = text.range(of: pattern, options: opts.union(caseOpts), range: NSRange(location: 0, length: max(0, min(p, length))))
            if r.location != NSNotFound { return r }
            guard wrap else { return nil }
            let w = text.range(of: pattern, options: opts.union(caseOpts), range: NSRange(location: 0, length: length))
            return w.location == NSNotFound ? nil : w
        }
    }

    private func jumpToMatch(_ pattern: String, forward: Bool, count: Int) {
        let origin = mode == .visual || mode == .visualLine ? visualHead : caret
        var p = origin
        var found: NSRange?
        for _ in 0..<count {
            guard let r = search(pattern, from: p, forward: forward) else { break }
            found = r; p = r.location
        }
        guard let r = found else { message = "E486: Pattern not found: \(pattern)"; return }
        recordJump(from: origin) // /, ?, n, N, *, # are all "big" jumps
        if mode == .visual || mode == .visualLine { setCaretKeepingVisual(r.location) } else { setCaret(r.location) }
    }

    private func searchAgain(reverse: Bool, count: Int) {
        guard let s = lastSearch else { message = "E35: No previous regular expression"; return }
        jumpToMatch(s.pattern, forward: reverse ? !s.forward : s.forward, count: count)
    }

    private func searchWordUnderCaret(count: Int, forward: Bool) {
        // Off a word (the `\` of `\section`): the next keyword on the line, as Vim (#2789).
        var p = caret
        let end = contentEnd(caret)
        while p < end, let c = char(at: p), !isWordChar(c) { p += 1 }
        guard p < end else { message = "E348: No string under cursor"; return }
        if p != caret { setCaret(p) }
        guard let r = textObject("w", inner: true), r.length > 0, let c = char(at: r.location), isWordChar(c) else { return }
        let word = text.substring(with: r)
        lastSearch = (word, forward)
        shareWithFindBar(word)
        jumpToMatch(word, forward: forward, count: count)
    }

    /// The search term also becomes the find bar's (⌘G / Edit ▸ Find ▸ Find Next continue it).
    private func shareWithFindBar(_ pattern: String) {
        searchPasteboard.clearContents()
        searchPasteboard.setString(pattern, forType: .string)
    }

    // MARK: command line (`:` `/` `?`)

    private func handleCommandLineKey(_ key: Key) {
        guard var line = commandLine else { return }
        if key.escape {
            commandLine = nil
            if line.prefix != ":" { setCaret(line.origin) } // incremental search: back to where it started
            if mode == .visual || mode == .visualLine { updateVisualSelection() }
            return
        }
        if key.backspace {
            if line.text.isEmpty { commandLine = nil; if line.prefix != ":" { setCaret(line.origin) }; return }
            line.text.removeLast()
        } else if key.return {
            commandLine = nil
            if line.prefix == ":" { runExCommand(line.text) } else { commitSearch(line.text, forward: line.prefix == "/", origin: line.origin) }
            return
        } else if let ch = key.char, !key.control {
            line.text.append(ch)
        } else {
            return
        }
        commandLine = line
        if line.prefix != ":" { previewSearch(line.text, forward: line.prefix == "/", origin: line.origin) }
    }

    private func previewSearch(_ pattern: String, forward: Bool, origin: Int) {
        guard let r = search(pattern, from: origin, forward: forward) else { setCaret(origin); return }
        setSelection(r)
    }

    private func commitSearch(_ pattern: String, forward: Bool, origin: Int) {
        let p = pattern.isEmpty ? lastSearch?.pattern : pattern
        guard let p, !p.isEmpty else { setCaret(origin); return }
        lastSearch = (p, forward)
        shareWithFindBar(p)
        setCaret(origin)
        jumpToMatch(p, forward: forward, count: 1)
    }

    /// `:w :q :q! :wq :x :e file :[range]s/a/b/[g] :noh :set nu|nonu|number|nonumber`.
    func runExCommand(_ raw: String) {
        message = nil
        let line = raw.trimmingCharacters(in: .whitespaces)
        guard !line.isEmpty else { return }
        // A substitute with an address: `%s`, `'<,'>s`, `3,5s`, `s`.
        if let r = line.range(of: #"^(%|'<,'>|\d+,\d+|\d+)?s(?=[/#|])"#, options: .regularExpression) {
            substitute(address: String(line[r.lowerBound..<line.index(before: r.upperBound)]), spec: String(line[r.upperBound...]))
            return
        }
        // `:42` jumps to line 42 (first non-blank), `:$` to the last line.
        if let n = Int(line), n >= 1 {
            setCaret(firstNonBlank(fromLineStart: lineStart(ofLine: min(n - 1, lineCount - 1))))
            return
        }
        if line == "$" {
            setCaret(firstNonBlank(fromLineStart: lineStart(length)))
            return
        }
        let parts = line.split(separator: " ", maxSplits: 1).map(String.init)
        let cmd = parts[0], arg = parts.count > 1 ? parts[1].trimmingCharacters(in: .whitespaces) : ""
        switch cmd {
        case "w", "write": message = dispatch(.write)
        case "q", "quit": message = dispatch(.quit(force: false))
        case "q!", "quit!": message = dispatch(.quit(force: true))
        case "wq", "x", "xit", "exit": message = dispatch(.writeQuit)
        case "e", "edit": message = arg.isEmpty ? "E32: No file name" : dispatch(.edit(arg))
        case "noh", "nohlsearch": clearFindHighlight()
        case "set", "se":
            if arg == "nu" || arg == "number" { message = dispatch(.setNumber(true)) }
            else if arg == "nonu" || arg == "nonumber" { message = dispatch(.setNumber(false)) }
            else if arg.hasPrefix("textwidth=") || arg.hasPrefix("tw=") {
                let v = arg[arg.index(after: arg.firstIndex(of: "=")!)...]
                if let n = Int(v), n > 0 { textWidth = n } else { message = "E521: Number required after =: \(arg)" }
            } else { message = "E518: Unknown option: \(arg)" }
        default:
            message = "E492: Not an editor command: \(line)"
        }
    }

    private func dispatch(_ command: ExCommand) -> String? {
        guard let handler = exCommandHandler else { return "E319: Command not available here" }
        return handler(command)
    }

    private func clearFindHighlight() {
        textView?.setSelectedRange(NSRange(location: caret, length: 0))
        message = nil
    }

    /// `:[range]s/pattern/replacement/[g]` — literal text, one undo step, via
    /// the editor's edit path. Default range: the caret's line.
    private func substitute(address: String, spec: String) {
        guard let sep = spec.first else { return }
        let fields = spec.dropFirst().split(separator: sep, maxSplits: 2, omittingEmptySubsequences: false).map(String.init)
        guard fields.count >= 2, !fields[0].isEmpty else { message = "E486: Pattern not found"; return }
        let pattern = fields[0], replacement = fields[1]
        let flags = fields.count > 2 ? fields[2] : ""
        let global = flags.contains("g")
        let range: NSRange
        switch address {
        case "%": range = NSRange(location: 0, length: length)
        case "'<,'>":
            let sel = textView?.selectedRange() ?? NSRange(location: caret, length: 0)
            range = lineRange(sel.length > 0 ? sel : NSRange(location: caret, length: 0), includeTrailingNewline: false)
        case "":
            range = NSRange(location: lineStart(caret), length: lineEnd(caret) - lineStart(caret))
        default:
            let nums = address.split(separator: ",").compactMap { Int($0) }
            guard let a = nums.first, let b = nums.last, a >= 1, b >= a else { message = "E16: Invalid range"; return }
            let s = lineStart(ofLine: a - 1), e = lineEnd(lineStart(ofLine: b - 1))
            range = NSRange(location: s, length: max(0, e - s))
        }
        let caseOpts: NSString.CompareOptions = pattern.lowercased() == pattern ? [.caseInsensitive] : []
        var edits: [NSRange] = []
        var lastLineStart = -1
        var i = range.location
        while i < NSMaxRange(range) {
            let r = text.range(of: pattern, options: caseOpts, range: NSRange(location: i, length: NSMaxRange(range) - i))
            guard r.location != NSNotFound else { break }
            let ls = lineStart(r.location)
            if global || ls != lastLineStart { edits.append(r); lastLineStart = ls }
            i = NSMaxRange(r) == r.location ? r.location + 1 : NSMaxRange(r)
        }
        guard !edits.isEmpty, let tv = textView else { message = "E486: Pattern not found: \(pattern)"; return }
        tv.breakUndoCoalescing()
        tv.undoManager?.beginUndoGrouping()
        for r in edits.reversed() {
            tv.insertText(replacement, replacementRange: r) // marks/jumplist: the storage observer
        }
        tv.undoManager?.setActionName("Substitute")
        tv.undoManager?.endUndoGrouping()
        tv.breakUndoCoalescing()
        setCaret(firstNonBlank(fromLineStart: lineStart(min(edits.last!.location, length))))
        message = edits.count > 1 ? "\(edits.count) substitutions" : nil
    }
}
