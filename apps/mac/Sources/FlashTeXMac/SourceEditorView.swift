import AppKit
import SwiftUI
import FlashTeXProtocol

/// NSTextView wrapper. Uses a monospaced font, reports edits, applies UTF-16
/// selections requested by preview navigation, and underlines diagnostic marks
/// with layout-manager temporary attributes (never touching the text storage,
/// so undo and the `text` binding are unaffected).
///
/// Responsiveness and accessibility rules (owner: mac-editor-accessibility):
/// - Marks are painted only over a window around the visible text
///   (`MarkPainter`), so 200 marks on a 60 KB buffer cost a fraction of a
///   millisecond per change; scrolling paints the newly exposed window.
/// - A navigation selection never fights typing: it waits while the text view
///   has marked (IME) text, and while the user is actively typing it is
///   deferred instead of moving the caret backwards. It is applied as soon as
///   typing pauses (`typingGuardNs`), and only if it is still the newest token.
/// - VoiceOver: the view is labelled, and every selection change that is not
///   a plain typing step announces "Line L, column C" (or the selection
///   extent), coalesced to one announcement per run-loop turn.
/// - A capture insertion is exactly one undo step: typing coalescing is
///   broken on both sides, the change goes through `shouldChangeText` /
///   `didChangeText`, and the model learns about it once through
///   `onEditApplied` (the binding is not written during the view update).
/// - Input methods: while the view has marked text (IME composition, dead
///   keys) nothing reaches the binding — AppKit does not post a text change
///   for `setMarkedText`, and a commit that still had marked text is held
///   back — so no revision/compile per composition step; the caret is
///   reported at the composition start (a position of the model's text);
///   composition steps are not announced; the completion list is closed and
///   its pending scan cancelled; the view is not re-synced from the model
///   until the composition ends.
struct SourceEditorView: NSViewRepresentable {
    @Binding var text: String
    var selection: ShellModel.Selection?
    var pendingEdit: ShellModel.PendingEdit?
    /// Whether the document with this ID is still open: a closed one's undo history is freed.
    var isOpenDocument: (String) -> Bool = { _ in true }
    /// The model's active document now, which an update made before a switch
    /// does not know in `documentID`. nil: not known.
    var activeDocument: () -> String? = { nil }
    /// Lets the model edit the text in this view, and tells the view what was
    /// edited while it showed another document (EditorDocuments.swift).
    var editorLink: EditorLink?
    /// The document `text` is (ShellModel.editorDocumentIdentity: an ID of its
    /// own for every open document, kept by a reload, a rename and Save As).
    /// Each document has its own undo stack (#2745), and a whole-buffer reset
    /// of a document's text (a reload from disk, a revert, an edit made while
    /// another tab was shown) is one undoable step on it (#2744). Nil: the
    /// window's one stack, as before.
    var documentID: String? = nil
    var marks: [EditorDiagnostics.Mark] = []
    /// Editor revision the buffer is at; completion metadata binds to it.
    var editorRevision: Int?
    var projectIndexMetadata: Completion.Metadata?
    /// Project document paths for `\input{`/`\include{` completion (Completion.swift).
    var projectFiles: [String] = []
    /// The project's `.sty`/`.cls` paths for `\usepackage{`/`\documentclass{`
    /// completion (`ShellModel.projectPackageFiles`); read when the list is
    /// requested, not per keystroke.
    var projectPackageFiles: () -> [String] = { [] }
    /// The project's package and class files with their text
    /// (`ShellModel.packageDocumentsForEditor`): their macros complete as
    /// "declared in mystyle.sty". Read when the list is requested.
    var packageDocuments: () -> [Completion.SourceDocument] = { [] }
    /// False for a read-only buffer (a package input shown from a virtual
    /// `texinputs/<i>/…` or `packages/<name>/…` path, ProjectDocuments.swift
    /// `Origin.virtual`): the text view refuses typing, and the pane shows
    /// where the file came from.
    var editable = true
    /// The rooted project directory whose image files `\includegraphics{`
    /// completes; read when the list is requested, not per keystroke.
    var graphicsRoot: () -> URL? = { nil }
    /// Where a pasted image is saved and how the root document is reached
    /// (PasteImage.swift); read once per image paste. Nil (the default, a
    /// bare editor) leaves Paste exactly AppKit's.
    var imagePasteHost: () -> PasteImage.Host? = { nil }
    var onCaretChange: (Int) -> Void = { _ in }
    /// Where a newly made view puts the caret (UTF-16 offset), read once in
    /// `makeNSView`; nil (the default) leaves AppKit's. The untitled document
    /// starts on its empty line under `\section{Introduction}` (ContentView).
    var initialCaretUTF16: () -> Int? = { nil }
    /// Which document the buffer is (ShellModel.editorDocumentIdentity). A
    /// whole-buffer reset to another document puts the caret at its start; a
    /// reset of the same document (a reload from disk, a revert) keeps the
    /// caret where it was, clamped. NSTextView's `string` setter would leave
    /// it after the last character either way (#2660).
    var documentIdentity: String = ""
    var onSelectionChange: (NSRange) -> Void = { _ in }
    /// The user moved the caret or typed (a selection change no program
    /// made): one-off status notes about an earlier navigation end (#2710).
    var onUserCaretMove: () -> Void = {}
    var onEditApplied: (ShellModel.PendingEdit, String) -> Void = { _, _ in }
    /// A pending edit the view could not apply (the buffer moved on since it
    /// was prepared, or its range no longer fits); never reported as applied.
    var onEditRefused: (ShellModel.PendingEdit, String) -> Void = { _, _ in }
    /// The mechanical fix offered at the caret (`ShellModel.caretFix`).
    /// Non-nil draws the inline hint *and* arms Tab, from the one value, so
    /// the key can never accept something the author was not shown. Nil leaves
    /// Tab exactly as it was: indent the selection, or insert an indent unit.
    var caretFix: EditorDiagnostics.CaretFix?
    /// Tab on a visible caret fix (`ShellModel.acceptCaretFix`).
    var onAcceptCaretFix: () -> Void = {}
    /// Esc while the hint is up (`ShellModel.dismissCaretFix`): the hint goes
    /// down and Tab indents again until the caret moves onto another fix.
    var onDismissCaretFix: () -> Void = {}
    /// Openers typed at the caret that get their closer inserted after it
    /// (`{`, `[`, `$`). Default: braces only; the owner passes its setting.
    /// Auto-close, type-over and empty-pair backspace never run while marked
    /// text (an input-method composition) exists, and never inside a comment,
    /// a `\verb` argument or after an escaping backslash.
    ///
    /// Boundary: `\begin{env}` completed by hand (Return after the closing
    /// brace) offers nothing here — the `\end{env}` snippet belongs to the
    /// completion lane (`Completion.swift`, "\end{X} for every open \begin{X}").
    var autoClosePairs: Set<Character> = ["{"]
    /// LaTeX syntax colouring (SyntaxHighlighter.swift); off paints nothing.
    var syntaxHighlighting = true
    /// Line-number gutter with diagnostic markers (EditorIntelligence.swift).
    var showLineNumbers = true
    /// ⌘-click on a `\ref`/`\cite` key, an `\input` path or an environment
    /// name: the owner routes the target to the model's navigation
    /// (`goToMatching`, `project.openDocument`). The caret is placed on the
    /// clicked token first, so `goToMatching` sees it.
    var onDefinitionRequest: (EditorIntelligence.DefinitionTarget) -> Void = { _ in }
    /// The right-click menu's Show in Preview, at the caret; nil: not offered.
    var showInPreview: (() -> Void)?
    /// The user's own definition of a command name for the hover peek
    /// (`ShellModel.definitionSummary`; EditorNavigation.swift).
    var userDefinition: (String) -> String? = { _ in nil }
    /// What the hover resolves a `\ref`/`\cite`/`\includegraphics` against:
    /// the project's other open documents and a file probe
    /// (EditorHoverResolution.swift). Read once per hover, not per keystroke.
    var hoverContext: () -> EditorIntelligence.HoverContext = { .init() }
    /// The project's `.bib` files `\cite{` completes from directly
    /// (`BibScanner.entries(for:)`; `ShellModel.bibliographySources`). Read
    /// once per list request, not per keystroke; nil offers only the helper's keys.
    var bibliographySources: () -> BibScanner.Sources? = { nil }
    /// The project's other files for `\ref{`/`\cref{` labels (ProjectLabels.swift; `ShellModel.labelSources`).
    var labelSources: () -> ProjectLabels.Sources? = { nil }
    /// The `\documentclass` of the project's root document
    /// (`ProjectDocuments.entryDocumentClass`): what completion gates
    /// beamer's and letter's commands on in an included file that declares
    /// no class itself. Read once per list request, not per keystroke; nil
    /// (no project) gates nothing.
    var projectDocumentClass: () -> String? = { nil }
    /// The project as TeXpand needs it (TeXpandEditor.swift): the active
    /// and entry paths, the root folder and open documents' text, for
    /// root-file resolution, the package index and `texpand.toml`. Nil (a
    /// bare view): the buffer is its own root.
    var texpandProject: () -> TeXpandProject? = { nil }
    /// What the buffer is coloured as (`SyntaxHighlighter.Language`): BibTeX
    /// for a declared bibliography, LaTeX otherwise.
    var language: SyntaxHighlighter.Language = .latex
    /// The preview's crop for a formula (its UTF-16 range in the buffer;
    /// EngineV3MathHover.swift); nil when it has none.
    var mathPreviewV3: (NSRange) -> CGImage? = { _ in nil }
    /// The path of the file in the view, which VoiceOver names.
    var file: String? = nil
    /// Vim `:` commands that need the app (`:w`, `:q`, `:e`, `:set nu`;
    /// VimMode.swift); returns a status message or nil. Nothing is wired by
    /// default: the command line then reports it as unavailable.
    var onExCommand: (VimMode.ExCommand) -> String? = { _ in "E319: Command not available here" }
    /// Live Share (SourceEditorView+LiveShare.swift): the session file this
    /// buffer is, or nil outside a session (the default; nothing changes).
    var liveShare: LiveShareFileLink? = nil

    /// A navigation selection that would move the caret backwards is deferred
    /// while the last user edit is younger than this.
    static let typingGuardNs: UInt64 = 350_000_000

    /// Tells the source editor from the window's other text views.
    static let editorIdentifier = NSUserInterfaceItemIdentifier("source.editor")

    /// What VoiceOver calls the editor: "references.bib, BibTeX editor, read-only".
    static func accessibilityName(file: String?, language: SyntaxHighlighter.Language, editable: Bool) -> String {
        let kind = switch language {
        case .latex: "LaTeX editor"
        case .bibtex: "BibTeX editor"
        case .package: "LaTeX package editor"
        case .toml: "TOML editor"
        }
        return [file.map { ($0 as NSString).lastPathComponent }, kind, editable ? nil : "read-only"].compactMap { $0 }.joined(separator: ", ")
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = CompletingTextView.scrollable() // Completion.swift
        let tv = scroll.documentView as! NSTextView
        // Marks are TextKit 1 temporary attributes. Touching `layoutManager` on
        // an empty view selects TextKit 1 now, instead of a full re-layout of a
        // large document the first time a diagnostic arrives.
        _ = tv.layoutManager
        tv.delegate = context.coordinator
        // Font, tab interval, wrapping and appearance follow EditorPreferences (applied now and on every change).
        context.coordinator.preferencesToken = EditorPreferences.shared.observeApplying(to: tv)
        context.coordinator.magnifyMonitor = EditorFontMagnifier.install(on: scroll) // pinch changes the font size (PreviewZoom.swift)
        tv.isRichText = false
        tv.isAutomaticQuoteSubstitutionEnabled = false
        tv.isAutomaticDashSubstitutionEnabled = false
        tv.isAutomaticTextReplacementEnabled = false
        tv.allowsUndo = true
        // Standard Find bar (EditorFind.swift routes Edit ▸ Find to it via
        // performTextFinderAction); incremental search highlights matches as
        // the query is typed.
        tv.usesFindBar = true
        tv.isIncrementalSearchingEnabled = true
        tv.textContainerInset = NSSize(width: 8, height: 8)
        tv.identifier = Self.editorIdentifier
        context.coordinator.nameEditor(tv)
        tv.setAccessibilityHelp("Moving the selection announces the line and column, and any problem under the insertion point.")
        tv.string = text
        context.coordinator.show(documentID, text: $text)
        context.coordinator.documentIdentity = documentIdentity
        // Edits made while there was no editor (or before this one was made).
        if let edits = editorLink?.takeHiddenEdits(of: documentID), !edits.isEmpty {
            context.coordinator.registerUndo(from: nil, through: edits, to: text, in: tv)
        }
        // A file opens at its start, not after the `string` setter's caret at the end (#2660).
        let caret = initialCaretUTF16() ?? 0
        if caret >= 0, caret <= (tv.string as NSString).length {
            context.coordinator.programmaticChanges += 1 // placed, not moved: nothing is announced
            tv.setSelectedRange(NSRange(location: caret, length: 0)) // onCaretChange → model.caretUTF16
            context.coordinator.programmaticChanges -= 1
        }
        context.coordinator.syntax.enabled = syntaxHighlighting
        context.coordinator.syntax.language = language // before attach: the first lex is already in the right language
        context.coordinator.syntax.onCharacterEdit = { [weak coordinator = context.coordinator] range, length in
            coordinator?.environmentPairsEdited(range, replacementLength: length)
        }
        context.coordinator.syntax.attach(tv) // follows the storage from here on; paints the visible window
        context.coordinator.rebuildLexHazards(tv)
        context.coordinator.attach(scroll)
        editorLink?.editor = context.coordinator
        context.coordinator.spelling.attach(tv) // LaTeX-aware spell checking (LaTeXSpellCheck.swift)
        context.coordinator.installIntelligence(on: scroll, lineNumbers: showLineNumbers)
        (tv as? CompletingTextView)?.installFolding() // EditorFolding.swift: TextKit-1 glyph hiding
        context.coordinator.conceal.attach(tv, syntax: context.coordinator.syntax) // hybrid conceal (HybridConcealDisplay.swift): after the error lens, which it draws after
        // EditorRotor.swift: the Diagnostics rotor and the caret's custom content read the marks the painter holds.
        (tv as? CompletingTextView)?.diagnosticMarks = { [weak coordinator = context.coordinator] in coordinator?.marks.marks ?? [] }
        (tv as? CompletingTextView)?.recentlyUsed = .shared // what was accepted in one document ranks first in every document
        (tv as? CompletingTextView)?.vim.exCommandHandler = { [weak coordinator = context.coordinator] in coordinator?.parent.onExCommand($0) } // VimMode.swift
        return scroll
    }

    /// The editor takes what it is offered, as the pages view and the
    /// Problems list do: SwiftUI measured the scroll view by Auto Layout,
    /// which solved the window's constraint engine again on its layout
    /// passes (at every key and compile reply).
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSScrollView, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 400, height: proposal.height ?? 400)
    }

    /// A view taken down may live on for a while; edits go to the model from here on.
    static func dismantleNSView(_ scroll: NSScrollView, coordinator: Coordinator) {
        if let link = coordinator.parent.editorLink, link.editor === coordinator { link.editor = nil }
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        let tv = scroll.documentView as! NSTextView
        let co = context.coordinator
        co.parent = self
        if co.syntax.enabled != syntaxHighlighting {
            co.syntax.enabled = syntaxHighlighting
            if syntaxHighlighting { co.syntax.reset() }
        }
        co.setLineNumbers(showLineNumbers, on: scroll)
        co.syntax.language = language // no-op unless the document's kind changed (a .bib tab)
        if let completing = tv as? CompletingTextView {
            if completing.editorRevision != editorRevision { completing.editorRevision = editorRevision }
        }
        if let completing = tv as? CompletingTextView, completing.projectFiles != projectFiles { completing.projectFiles = projectFiles }
        (tv as? CompletingTextView)?.graphicsRoot = graphicsRoot
        (tv as? CompletingTextView)?.projectPackageFiles = projectPackageFiles // `\usepackage{` offers the project's own .sty files first
        (tv as? CompletingTextView)?.packageDocuments = packageDocuments // their macros complete as "declared in mystyle.sty"
        if tv.isEditable != editable { tv.isEditable = editable }
        co.nameEditor(tv)
        // `\setmainfont{` lists the families the engine's own index finds (Completion.swift `InstalledFonts`).
        (tv as? CompletingTextView)?.fontLister = { InstalledFonts.lister() }
        // The other open documents' macros complete as declared (Completion.declaredCommands); read when the list is requested.
        // An open .sty/.cls member is a package document instead, so its
        // macros read "declared in mystyle.sty" rather than "in an open document".
        (tv as? CompletingTextView)?.otherDocuments = { [hoverContext] in
            hoverContext().otherDocuments.filter { !ProjectManifest.isPackagePath($0.path) }.map(\.text)
        }
        (tv as? CompletingTextView)?.bibliographySources = bibliographySources // `\cite{` from the project's .bib files (BibScanner.swift)
        (tv as? CompletingTextView)?.labelSources = labelSources // `\ref{` labels from the project's other files (ProjectLabels.swift)
        (tv as? CompletingTextView)?.projectDocumentClass = projectDocumentClass // class-scoped commands in an included file (Completion.swift)
        (tv as? CompletingTextView)?.texpandProject = texpandProject // root file, packages, texpand.toml (TeXpandEditor.swift)
        if let m = projectIndexMetadata { _ = (tv as? CompletingTextView)?.accept(projectIndex: m) }
        // An edit posted together with a switch waits for the new document's
        // text, below: here it would go into the text of the previous one.
        // So does one posted after a reload the view has not shown yet.
        let sameText = documentID == co.lastDocumentID && text.sameBytes(as: co.lastKnownText)
        if let edit = pendingEdit, edit.token != co.appliedEditToken, sameText, co.shows(edit) {
            // While marked text exists the storage is ahead of the model by the
            // composition: the edit's range would land inside it. Wait for the
            // commit (which updates the model and brings the next update here;
            // the edit is then refused if it was prepared for the old text).
            guard !tv.hasMarkedText() else { return }
            co.appliedEditToken = edit.token
            co.applyPendingEdit(edit, to: tv)
            return
        }
        // Until `onEditApplied` has delivered an applied edit, the binding still
        // holds the pre-edit text; resetting the view from it would undo the edit.
        // While marked text exists the storage is ahead of the model by the
        // composition; every sync waits for the commit (which updates the model
        // and brings the next update here).
        guard !co.awaitingEditDelivery, !tv.hasMarkedText() else { return }
        // `tv.string` bridges a fresh copy on every update. The coordinator keeps
        // the String last exchanged with the text view to compare with instead.
        var textReset = false
        // Another document is a reset even when its text is the same (two empty files).
        // By bytes: another program can save the same letters composed differently.
        if !sameText {
            // A document's undo stack holds ranges into the text it was
            // recorded on. When that text was replaced (a reload after an
            // outside change, or an edit while another tab was shown), the
            // replacement goes on the stack as one step, so `u` first brings
            // the text back (#2744: `u` after a reload replayed the old steps
            // at stale offsets, deleting characters of the new text, and
            // autosave wrote the damage). A switch makes the next document's
            // own stack current (`undoManager(for:)`; #2745: one stack for
            // every tab replayed one file's edit in another).
            let before = co.textBeforeReset(to: documentID)
            let hiddenEdits = editorLink?.takeHiddenEdits(of: documentID) ?? []
            if documentID != co.lastDocumentID, let completing = tv as? CompletingTextView, completing.isVimActive { completing.vim.documentWillChange() }
            co.show(documentID, text: $text)
            tv.breakUndoCoalescing() // typing coalesced so far stays a step of the text it was typed in
            co.programmaticChanges += 1
            co.liveShare.suspended += 1 // a reset is a document switch or a reload, not typing
            let kept = tv.selectedRange()
            tv.string = text // drops temporary attributes; repaint marks below; caret at the end
            // Another document starts at its start (a tab switch's remembered
            // caret arrives as `selection` below); the same one keeps its caret (#2660).
            let another = documentIdentity != co.documentIdentity
            let caret = another ? NSRange(location: 0, length: 0) : ProjectDocuments.clamp(kept, to: text)
            co.documentIdentity = documentIdentity
            tv.setSelectedRange(caret) // onCaretChange → model.caretUTF16
            // And at the top: the outgoing document's scroll offset means
            // nothing in this text. Kept, the painters' visible-window queries
            // (syntax colours, marks) laid out the new text down to that
            // offset before the selection scrolled to the caret (#2779).
            if another { tv.scroll(NSPoint(x: -scroll.contentView.contentInsets.left, y: 0)) } // x = 0 is under the line numbers
            co.liveShare.suspended -= 1
            co.programmaticChanges -= 1
            co.lastKnownText = text
            co.textResets += 1
            co.textWasReset()
            co.rebuildLexHazards(tv)
            textReset = true
            if tv.allowsUndo { co.registerUndo(from: before, through: hiddenEdits, to: text, in: tv) }
        } else {
            co.show(documentID, text: $text)
        }
        if liveShare != nil || co.liveShare.link != nil { co.syncLiveShare(liveShare, in: tv, textReset: textReset) }
        co.marks.update(marks, in: tv, reset: textReset)
        co.gutter?.update(marks: marks)
        co.errorLens.update(marks: marks)
        co.errorLens.update(caretFix: caretFix) // the hint Tab acts on, drawn whatever the lens preference is
        if textReset { co.refreshBraceHighlight(tv) }
        // Fold triangles: never a whole-buffer region scan from SwiftUI's
        // per-frame update (marks / diagnostics while typing). Text changes
        // debounce a rescan in `textDidChange` → `scheduleFoldGutterRefresh`.
        // A programmatic `tv.string` replace (revert / reload / other document)
        // posts no `textDidChange`, and `textWasReset` leaves the fold cache
        // cold, so `rescan: false` would keep the previous document's triangles
        // (or none, if the highlighter table has not caught up with the new
        // length — that guard clears the gutter). Rescan now if the line table
        // already matches; the debounce retries if it does not.
        if textReset {
            co.refreshFoldGutter(rescan: true)
            co.scheduleFoldGutterRefresh()
        }
        if let edit = pendingEdit, edit.token != co.appliedEditToken, co.shows(edit) {
            // Posted with the switch to this document. A selection sent with
            // it is in the text after the edit: the next update applies it.
            co.appliedEditToken = edit.token
            co.applyPendingEdit(edit, to: tv)
            return
        }
        if let selection, selection.token != co.appliedToken {
            co.appliedToken = selection.token
            editorLink?.appliedSelection = selection.token
            co.applySelection(selection, to: tv)
        }
    }

    /// Replaces underline/tooltip temporary attributes over the whole text.
    /// Ranges outside the current string are skipped; errors are applied after
    /// warnings so an error wins where they overlap.
    @MainActor
    static func applyMarks(_ marks: [EditorDiagnostics.Mark], to tv: NSTextView) {
        guard let lm = tv.layoutManager else { return }
        let whole = NSRange(location: 0, length: (tv.string as NSString).length)
        MarkPainter.paint(marks, window: whole, length: whole.length, layoutManager: lm)
    }

    // MARK: accessibility

    /// Announcement for a selection: "Line 3, column 5" for a caret, or
    /// "Selected N characters, line 3 column 5 to line 4 column 2" for a range.
    /// Lines and columns are 1-based; the column counts user-perceived
    /// characters (grapheme clusters) from the start of the line.
    /// Nil when `range` is not a valid UTF-16 range of `text`.
    static func selectionAnnouncement(text: String, range: NSRange) -> String? {
        guard range.location >= 0, range.length >= 0,
              let start = lineColumn(text: text, utf16: range.location) else { return nil }
        if range.length == 0 { return "Line \(start.line), column \(start.column)" }
        guard let end = lineColumn(text: text, utf16: NSMaxRange(range)),
              let r = Range(range, in: text) else { return nil }
        let count = text[r].count
        let chars = count == 1 ? "1 character" : "\(count) characters"
        if start.line == end.line {
            return "Selected \(chars), line \(start.line) column \(start.column) to \(end.column)"
        }
        return "Selected \(chars), line \(start.line) column \(start.column) to line \(end.line) column \(end.column)"
    }

    /// 1-based line and column for a UTF-16 offset, nil when out of range or
    /// inside a surrogate pair. `\n`, `\r` and `\r\n` each end a line (NSString
    /// line semantics for the breaks LaTeX sources contain). Newlines in the
    /// prefix are counted with `memchr` over the UTF-8 storage.
    static func lineColumn(text: String, utf16: Int) -> (line: Int, column: Int)? {
        guard let index = scalarIndex(text: text, utf16: utf16) else { return nil }
        let byte = text.utf8.distance(from: text.utf8.startIndex, to: index)
        var line = 1
        var lineStartByte = 0
        var scanned = false
        var copy = text
        copy.withUTF8 { buffer in
            guard let base = buffer.baseAddress else { return }
            scanned = true
            var p = 0
            while p < byte, let hit = memchr(base + p, 0x0A, byte - p) {
                p = UnsafePointer<UInt8>(hit.assumingMemoryBound(to: UInt8.self)) - base + 1
                line += 1; lineStartByte = p
            }
            p = 0
            while p < byte, let hit = memchr(base + p, 0x0D, byte - p) {
                p = UnsafePointer<UInt8>(hit.assumingMemoryBound(to: UInt8.self)) - base + 1
                if p < buffer.count, buffer[p] == 0x0A { continue } // CRLF: counted by the LF pass
                line += 1; lineStartByte = max(lineStartByte, p)
            }
        }
        guard scanned else { return nil }
        let lineStart = text.utf8.index(text.utf8.startIndex, offsetBy: lineStartByte)
        return (line, text[lineStart..<index].count + 1)
    }

    /// `String.Index` for a UTF-16 offset on a scalar boundary; nil when out of
    /// range or inside a surrogate pair (`Range(NSRange, in:)` would snap that).
    static func scalarIndex(text: String, utf16: Int) -> String.Index? {
        guard utf16 >= 0, utf16 <= text.utf16.count,
              let index = text.utf16.index(text.utf16.startIndex, offsetBy: utf16, limitedBy: text.utf16.endIndex),
              index.samePosition(in: text.unicodeScalars) != nil else { return nil }
        return index
    }

    /// UTF-8 byte offset of a UTF-16 caret position in `text` (nil when it is
    /// out of range or inside a surrogate pair): the contract coordinate for
    /// the caret.
    static func caretByte(text: String, utf16: Int) -> Int? {
        scalarIndex(text: text, utf16: utf16).map { text.utf8.distance(from: text.utf8.startIndex, to: $0) }
    }

    /// The text view's contents as a native (contiguous UTF-8) `String`.
    /// `tv.string` bridges the storage lazily: every later byte-wise use of
    /// it — the model's `sameBytes`, UTF-8 caret offsets, `==` — transcodes
    /// the whole NSString again (measured 2–4 ms per keystroke on a 60 KB
    /// buffer with non-ASCII text). One `getBytes` pass costs ~0.2 ms and
    /// makes everything downstream a pointer check or O(1).
    static func nativeText(of tv: NSTextView) -> String {
        let ns = (tv.textStorage?.string ?? tv.string) as NSString
        let length = ns.length
        guard length > 0 else { return "" }
        let capacity = length * 3 // a UTF-16 unit never needs more than 3 UTF-8 bytes
        var complete = false
        let native = String(unsafeUninitializedCapacity: capacity) { buffer in
            var used = 0
            var remaining = NSRange(location: 0, length: 0)
            let ok = ns.getBytes(buffer.baseAddress, maxLength: capacity, usedLength: &used,
                                 encoding: String.Encoding.utf8.rawValue, options: [],
                                 range: NSRange(location: 0, length: length), remaining: &remaining)
            complete = ok && remaining.length == 0
            return complete ? used : 0
        }
        if complete { return native }
        // Unpaired surrogates cannot be encoded; the bridge replaces them.
        var bridged = tv.string
        bridged.makeContiguousUTF8()
        return bridged
    }

    // MARK: marks

    /// Paints diagnostic marks as temporary attributes over a window around the
    /// visible text only, and extends the painted range as the view scrolls.
    /// Marks outside the window cost nothing until they scroll into view.
    @MainActor
    final class MarkPainter {
        static let keys: [NSAttributedString.Key] = [.underlineStyle, .underlineColor, .toolTip]
        /// Extra characters painted on each side of the visible range so short
        /// scrolls need no repaint.
        static let padding = 4_000

        private(set) var marks: [EditorDiagnostics.Mark] = []
        /// Disjoint, sorted ranges whose temporary attributes match `marks`
        /// (over-approximated across edits, see `noteEdit`).
        private(set) var painted: [NSRange] = []
        /// Count of passes that painted something (tests and evidence).
        private(set) var paints = 0

        /// What one mark paints, as the layout manager holds it: its range (moved with the edits
        /// made since), the attributes' kind (gap, warning, error) and tooltip.
        struct Shown: Hashable {
            var range: NSRange
            let kind: Int
            let toolTip: String
        }
        /// The marks painted inside `painted`, in paint order, moved with edits (`noteEdit`).
        private var shown: [Shown] = []
        /// Ranges whose attributes an edit left uncertain (inserted text, marks the edit touched).
        private var unsure: [NSRange] = []
        /// Passes that repainted only what changed (tests and evidence).
        private(set) var partialPaints = 0

        /// New marks (or a text reset, which drops all temporary attributes).
        ///
        /// Only the characters whose marks changed are repainted (#2144): clearing and repainting
        /// the whole window invalidated the display of everything visible, and every compile's
        /// rebased marks did that, so the editor redrew its whole surface after each key.
        func update(_ new: [EditorDiagnostics.Mark], in tv: NSTextView, reset: Bool) {
            guard reset || new != marks else { return }
            guard let lm = tv.layoutManager else { return }
            let length = tv.textStorage?.length ?? 0
            let whole = NSRange(location: 0, length: length)
            if !reset, let dirty = changed(new, length: length) {
                var touched = false
                for d in dirty {
                    for range in painted {
                        let w = NSIntersectionRange(NSIntersectionRange(d, range), whole)
                        guard w.length > 0 else { continue }
                        if Self.paint(new, window: w, length: length, layoutManager: lm) { touched = true }
                    }
                }
                if touched { paints += 1; partialPaints += 1 }
                marks = new
                unsure = []
                extend(to: Self.window(for: tv), in: tv, layoutManager: lm)
                return
            }
            if !reset {
                // Clear only what was painted; the layout manager kept these
                // ranges aligned with edits made since.
                for range in painted {
                    let stale = NSIntersectionRange(range, whole)
                    guard stale.length > 0 else { continue }
                    for key in Self.keys { lm.removeTemporaryAttribute(key, forCharacterRange: stale) }
                }
            }
            painted = []
            marks = new
            unsure = []
            extend(to: Self.window(for: tv), in: tv, layoutManager: lm)
        }

        /// The ranges to repaint for `new`: where a painted mark went away or a new one appears,
        /// plus what edits left uncertain. Nil when only a whole repaint is right (nothing painted,
        /// a mark painted twice, or the unchanged marks painted in another order).
        private func changed(_ new: [EditorDiagnostics.Mark], length: Int) -> [NSRange]? {
            guard !painted.isEmpty else { return nil }
            let next = Self.shown(new, in: painted, length: length)
            let before = Set(shown), after = Set(next)
            guard before.count == shown.count, after.count == next.count else { return nil }
            guard shown.filter(after.contains) == next.filter(before.contains) else { return nil }
            var dirty = unsure
            for m in shown where !after.contains(m) { dirty.append(m.range) }
            for m in next where !before.contains(m) { dirty.append(m.range) }
            dirty = Self.merged(dirty)
            // Each paint scans every mark: many scattered changes paint their hull once.
            if dirty.count > 16, let first = dirty.first, let last = dirty.last {
                dirty = [NSUnionRange(first, last)]
            }
            return dirty
        }

        /// What `marks` paint inside `painted`, in paint order (`paint`).
        static func shown(_ marks: [EditorDiagnostics.Mark], in painted: [NSRange], length: Int) -> [Shown] {
            var out: [Shown] = []
            for m in marks {
                let r = m.nsRange
                guard r.location >= 0, r.length > 0, NSMaxRange(r) <= length,
                      painted.contains(where: { NSIntersectionRange(r, $0).length > 0 }) else { continue }
                let kind = m.isGap ? 0 : m.severity == .warning ? 1 : m.severity == .error ? 2 : -1
                if kind >= 0 { out.append(Shown(range: r, kind: kind, toolTip: m.toolTip)) }
            }
            return out
        }

        /// `range` after replacing `edit` with `replacementLength` units: moved when wholly after
        /// it, kept when wholly before, else grown to cover the edit's new text.
        static func moved(_ range: NSRange, by edit: NSRange, replacementLength: Int) -> NSRange {
            let delta = replacementLength - edit.length
            if NSMaxRange(range) < edit.location { return range }
            if range.location > NSMaxRange(edit) { return NSRange(location: range.location + delta, length: range.length) }
            let start = min(range.location, edit.location)
            let end = max(NSMaxRange(range) + delta, edit.location + replacementLength, start)
            return NSRange(location: start, length: end - start)
        }

        /// The view scrolled: paint marks over any part of the new window not yet painted.
        func scrolled(_ tv: NSTextView) {
            guard !marks.isEmpty, let lm = tv.layoutManager else { return }
            let window = Self.window(for: tv)
            guard window.length > 0, !gaps(in: window).isEmpty else { return }
            extend(to: window, in: tv, layoutManager: lm)
        }

        /// The text view is about to replace `range` with `replacementLength`
        /// UTF-16 units: grow the painted ranges so they still cover every
        /// attribute the layout manager shifts.
        func noteEdit(range: NSRange, replacementLength: Int) {
            let growth = max(0, replacementLength - range.length)
            for i in painted.indices where NSMaxRange(painted[i]) >= range.location {
                painted[i] = NSUnionRange(painted[i], NSRange(location: range.location, length: 0))
                painted[i].length += growth
            }
            painted = Self.merged(painted)
            // Marks wholly before or after the edit moved with their characters; the rest, and
            // the new text (it may have taken a neighbour's attributes), are repainted next update.
            unsure = unsure.map { Self.moved($0, by: range, replacementLength: replacementLength) }
            unsure.append(NSRange(location: range.location, length: replacementLength))
            var kept: [Shown] = []
            kept.reserveCapacity(shown.count)
            for var m in shown {
                let r = Self.moved(m.range, by: range, replacementLength: replacementLength)
                if r.length == m.range.length, NSMaxRange(m.range) < range.location || m.range.location > NSMaxRange(range) {
                    m.range = r; kept.append(m)
                } else {
                    unsure.append(r)
                }
            }
            shown = kept
        }

        /// Parts of `window` not covered by `painted`.
        func gaps(in window: NSRange) -> [NSRange] {
            var result: [NSRange] = []
            var cursor = window.location
            for range in painted where NSMaxRange(range) > cursor {
                if range.location >= NSMaxRange(window) { break }
                if range.location > cursor { result.append(NSRange(location: cursor, length: range.location - cursor)) }
                cursor = max(cursor, NSMaxRange(range))
            }
            if cursor < NSMaxRange(window) { result.append(NSRange(location: cursor, length: NSMaxRange(window) - cursor)) }
            return result
        }

        private func extend(to window: NSRange, in tv: NSTextView, layoutManager lm: NSLayoutManager) {
            let length = tv.textStorage?.length ?? 0
            let gaps = gaps(in: window)
            if !marks.isEmpty, !gaps.isEmpty {
                // Only the uncovered parts are painted; a mark straddling a
                // boundary is clipped to each part with identical attributes.
                for gap in gaps {
                    Self.paint(marks, window: NSIntersectionRange(gap, NSRange(location: 0, length: length)),
                               length: length, layoutManager: lm)
                }
                paints += 1
            }
            painted = Self.merged(painted + [window])
            shown = Self.shown(marks, in: painted, length: length)
        }

        /// Sorted union of `ranges` (overlapping or adjacent ranges merged).
        static func merged(_ ranges: [NSRange]) -> [NSRange] {
            var result: [NSRange] = []
            for range in ranges.sorted(by: { $0.location < $1.location }) where range.length > 0 {
                if let last = result.last, range.location <= NSMaxRange(last) {
                    result[result.count - 1] = NSUnionRange(last, range)
                } else {
                    result.append(range)
                }
            }
            return result
        }

        /// Characters in the visible rect plus padding; the whole text when
        /// the view is not laid out in a window (unit tests, offscreen views).
        static func window(for tv: NSTextView) -> NSRange {
            let length = (tv.string as NSString).length
            guard let lm = tv.layoutManager, let container = tv.textContainer, tv.window != nil,
                  !tv.visibleRect.isEmpty else { return NSRange(location: 0, length: length) }
            let glyphs = lm.glyphRange(forBoundingRect: tv.visibleRect, in: container)
            let visible = lm.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
            let start = max(0, visible.location - padding)
            let end = min(length, NSMaxRange(visible) + padding)
            return NSRange(location: start, length: max(0, end - start))
        }

        /// Clears this painter's keys over `window` and paints every mark that
        /// intersects it (clipped to the text). Errors are applied after
        /// warnings so an error wins where they overlap.
        /// Returns whether any mark was painted (not only cleared).
        @discardableResult
        static func paint(_ marks: [EditorDiagnostics.Mark], window: NSRange, length: Int, layoutManager lm: NSLayoutManager) -> Bool {
            guard window.length > 0 else { return false }
            for key in keys { lm.removeTemporaryAttribute(key, forCharacterRange: window) }
            let warningAttrs = attributes(for: .warning), errorAttrs = attributes(for: .error)
            // Gaps (FlashTeX does not implement this) go first so a real
            // error or warning wins over their grey underline.
            let gapAttrs: [NSAttributedString.Key: Any] = [.underlineStyle: NSUnderlineStyle.single.rawValue | NSUnderlineStyle.patternDot.rawValue,
                                                            .underlineColor: NSColor.tertiaryLabelColor]
            // Only the marks in the window are painted, found by a range test
            // before any other work: a long book's thousands of marks are
            // mostly far from the visible text.
            let inWindow = marks.filter { m in
                let r = m.nsRange
                return r.location >= 0 && r.length > 0 && NSMaxRange(r) <= length && NSIntersectionRange(r, window).length > 0
            }
            guard !inWindow.isEmpty else { return false }
            for severity in [RuntimeV1.Severity?.none, .warning, .error] {
                let base = severity == .error ? errorAttrs : severity == .warning ? warningAttrs : gapAttrs
                for mark in inWindow where (severity == nil) == mark.isGap && (severity == nil || mark.severity == severity) {
                    let clipped = NSIntersectionRange(mark.nsRange, window)
                    var attrs = base
                    attrs[.toolTip] = mark.toolTip
                    lm.addTemporaryAttributes(attrs, forCharacterRange: clipped)
                }
            }
            return true
        }

        private static func attributes(for severity: RuntimeV1.Severity) -> [NSAttributedString.Key: Any] {
            [.underlineStyle: NSUnderlineStyle.thick.rawValue | NSUnderlineStyle.patternDot.rawValue,
             .underlineColor: severity == .error ? SyntaxTheme.error : SyntaxTheme.warning] // the editor theme's diagnostic colours (EditorThemes.swift)
        }
    }

    // MARK: brace matching (pure)

    /// The delimiter matcher and auto-close gates live in the shared
    /// FlashTeXEditorCore target (BraceMatcher.swift) so the iPad editor
    /// follows the same discipline; `SourceEditorView+LargeDocument.swift`
    /// extends it with the O(1) `delimiterAdjacent` pre-check.
    typealias BraceMatcher = FlashTeXEditorCore.BraceMatcher

    // MARK: coordinator

    @MainActor
    final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: SourceEditorView
        var appliedToken: Int
        var appliedEditToken = 0
        /// Keeps EditorPreferences applied to the text view (EditorPreferences.swift).
        var preferencesToken: EditorPreferences.ObservationToken?
        var magnifyMonitor: Any? { didSet { if let old = oldValue { NSEvent.removeMonitor(old) } } }
        let marks = MarkPainter()
        /// Syntax colours as temporary attributes (SyntaxHighlighter.swift).
        let syntax = SyntaxPainter()
        /// Hybrid conceal: `\alpha` drawn as α off the caret's line (HybridConcealDisplay.swift).
        let conceal = ConcealController()
        /// Prose-only spelling underlines and right-click suggestions (LaTeXSpellCheck.swift).
        let spelling = LaTeXSpellChecker()
        /// Line numbers + diagnostic markers (nil while hidden).
        private(set) var gutter: LineNumberGutter?
        /// Hover quick-info popover.
        let hover = HoverController()
        /// Inline diagnostic text at line ends (ErrorLens.swift).
        let errorLens = ErrorLensPainter()
        /// Index of the caret's line, for the current-line band and the gutter.
        private(set) var currentLine: Int?
        /// Definition targets routed to the owner (evidence for tests).
        private(set) var definitionRequests: [EditorIntelligence.DefinitionTarget] = []
        /// The document whose text is in the view (`SourceEditorView.documentID`).
        /// Set with the text, by `show`.
        private(set) var lastDocumentID: String?
        /// That document's text in the model, where edits of the view are
        /// written. Not `parent.text`: `parent` is already the next document's
        /// while the view still shows this one (an input method composing).
        private(set) var shownText: Binding<String>
        /// What belongs to one document: its undo stack (#2745), and its text
        /// when another was shown in its place (a different text on its return
        /// was changed meanwhile, #2744).
        private struct History {
            let undo = UndoManager()
            var textWhenLeft: String?
        }
        /// By `documentID`.
        private var histories: [String: History] = [:]

        /// The view shows `document` from here on.
        func show(_ document: String?, text: Binding<String>) {
            if document != lastDocumentID {
                histories = histories.filter { parent.isOpenDocument($0.key) }
                parent.editorLink?.prune(keeping: parent.isOpenDocument)
                deferredSelection = nil // a jump still waiting was in the other document's text
                deferredTimer?.invalidate()
            }
            lastDocumentID = document
            shownText = text
        }

        /// Whether `edit` is for the document in the view, and that document
        /// is still the active one: once another is, the model refuses the
        /// edit (`refuseEditOfHiddenDocument`), so it must not be applied too.
        func shows(_ edit: ShellModel.PendingEdit) -> Bool {
            guard let shown = lastDocumentID else { return true }
            return edit.document == shown && (parent.activeDocument() ?? shown) == shown
        }

        /// Before `document` replaces what the view shows: keeps the outgoing
        /// document's text with its history, and returns the text `document`
        /// itself had last (nil: never shown, so there is nothing to go back to).
        func textBeforeReset(to document: String?) -> String? {
            guard let document else { return nil }
            if document == lastDocumentID { return lastKnownText }
            if let outgoing = lastDocumentID { histories[outgoing, default: History()].textWhenLeft = lastKnownText }
            return histories[document]?.textWhenLeft
        }

        /// The shown document's own undo stack; without a `documentID`, the
        /// window's (the text view's default).
        func undoManager(for view: NSTextView) -> UndoManager? {
            guard let id = lastDocumentID else { return view.window?.undoManager }
            if let h = histories[id] { return h.undo }
            let h = History()
            histories[id] = h
            return h.undo
        }

        /// The undo steps for a text that replaces the shown document's:
        /// `edits` were made while it was hidden, one step each. Any other
        /// difference between `before` (nil: never shown) and `text` came from
        /// the disk, or from a Live Share peer.
        func registerUndo(from before: String?, through edits: [EditorLink.HiddenEdit], to text: String, in tv: NSTextView) {
            var at = before ?? edits.first?.before ?? text
            for edit in edits {
                if !at.sameBytes(as: edit.before) { registerResetUndo(restoring: at, in: tv) }
                if let move = edit.move, edit.before.sameBytes(as: edit.after) {
                    if !move.replayed, let undo = tv.undoManager { move.register(on: undo) }
                } else {
                    registerChange(from: edit.before, to: edit.after, places: edit.places, name: edit.name, move: edit.move, in: tv)
                }
                at = edit.after
            }
            if !at.sameBytes(as: text) { registerResetUndo(restoring: at, in: tv) }
        }

        /// The text a step starts from, while it is taken for text that
        /// changed already (`registerChange`).
        private var steppedFrom: String?

        /// The undo step for a change already made to the document's text. A
        /// move or rename undone in another file takes this document's own
        /// step for it instead of adding one.
        private func registerChange(from before: String, to after: String, places: CompletingTextView.MultiPlaceStep,
                                    name: String, move: FileMove?, in tv: NSTextView) {
            if let move, move.isReplay, let undo = tv.undoManager, let step = move.ownStep(on: undo, restoring: after) {
                steppedFrom = before
                step()
                steppedFrom = nil
            } else {
                registerResetUndo(restoring: before, places: places, name: name, move: move, in: tv)
            }
        }

        /// Undo of a change the text view's own undo does not record (a reset
        /// of the shown document's text, or an edit across the project's
        /// files): the text before it comes back as an ordinary edit (the
        /// model and autosave follow); the steps below it on the stack were
        /// recorded against that text. Both directions are this step (the
        /// replacement itself registers nothing), so redo goes forward again:
        /// `undoes` is which one. `places` is the change from the older text to
        /// the newer; nil: the stretch they differ in.
        ///
        /// Only that stretch is replaced, and not by `insertText`, which
        /// scrolls to the end of what it inserts: the whole text put back so
        /// left the view at the end of the chapter. The caret stays in its
        /// place in the text, and the view where it was unless none of the
        /// change is on screen. `move`: the file move that goes with it.
        private func registerResetUndo(restoring other: String, places: CompletingTextView.MultiPlaceStep? = nil, undoes: Bool = true,
                                       name: String = "Reload from Disk", move: FileMove? = nil, in tv: NSTextView) {
            guard let undo = tv.undoManager else { return }
            // A group of its own: several steps registered in one event would
            // otherwise be one. (While undoing, the manager groups the redo.)
            // Also with per-event grouping off: registering outside a group raises.
            let ownGroup = undo.groupingLevel == 0 && !undo.isUndoing && !undo.isRedoing, byEvent = undo.groupsByEvent
            if ownGroup { undo.groupsByEvent = false; undo.beginUndoGrouping() }
            defer { if ownGroup { undo.endUndoGrouping(); undo.groupsByEvent = byEvent } }
            let document = lastDocumentID
            undo.registerUndo(withTarget: tv) { [weak self] tv in
                guard let self, self.lastDocumentID == document else { return } // `other` is this document's text only
                if let from = self.steppedFrom { return self.registerResetUndo(restoring: from, places: places, undoes: !undoes, name: name, move: move, in: tv) }
                tv.breakUndoCoalescing()
                tv.undoManager?.disableUndoRegistration()
                if tv.hasMarkedText() { tv.unmarkText(); tv.inputContext?.discardMarkedText() }
                let now = tv.string
                let caret = tv.selectedRange().location
                var step = places
                if let change = VersionHistory.edit(from: now, to: other) {
                    let there = NSRange(location: change.range.location, length: (change.text as NSString).length)
                    step = step ?? (undoes ? .init(ranges: [there], lengths: [change.range.length])
                                           : .init(ranges: [change.range], lengths: [there.length]))
                    self.pendingClosers = []
                    if tv.shouldChangeText(in: change.range, replacementString: change.text) {
                        tv.textStorage?.replaceCharacters(in: change.range, with: change.text)
                        tv.didChangeText()
                    }
                }
                tv.undoManager?.enableUndoRegistration()
                tv.breakUndoCoalescing()
                if let step {
                    let moved = undoes ? step.caretBefore(caret) : step.caretAfter(caret)
                    tv.setSelectedRange(ProjectDocuments.clamp(NSRange(location: moved, length: 0), to: tv.string))
                    self.showNearest(of: undoes ? step.ranges : step.replacements, in: tv)
                }
                self.registerResetUndo(restoring: now, places: step, undoes: !undoes, name: name, move: move, in: tv) // the way back (redo while undoing)
                move?.replay(undone: undoes, document: document)
            }
            undo.setActionName(name)
            move?.mark(undo, restoring: other)
        }

        /// Scrolls to the nearest of `places` when none of them is on screen.
        private func showNearest(of places: [NSRange], in tv: NSTextView) {
            guard let lm = tv.layoutManager, let container = tv.textContainer, tv.window != nil, !tv.visibleRect.isEmpty else { return }
            let origin = tv.textContainerOrigin
            let glyphs = lm.glyphRange(forBoundingRect: tv.visibleRect.offsetBy(dx: -origin.x, dy: -origin.y), in: container)
            let seen = lm.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
            func distance(_ r: NSRange) -> Int { max(0, r.location - NSMaxRange(seen) + 1, seen.location - NSMaxRange(r)) }
            guard let nearest = places.min(by: { distance($0) < distance($1) }), distance(nearest) > 0 else { return }
            (tv as? CompletingTextView)?.folds.unfoldCovering(nearest)
            tv.scrollRangeToVisible(nearest)
        }

        /// The String instance last set on, or read from, the text view.
        /// It is the storage's text when set: the shadow starts again from it.
        var lastKnownText: String {
            didSet { resetShadow() }
        }
        /// The storage's text kept in step edit by edit (EditorTextShadow.swift):
        /// a keystroke hands the model this instead of transcoding the buffer.
        private(set) var shadow: EditorTextShadow?
        /// Keystrokes whose text came from the shadow, and from a transcode (tests, evidence).
        private(set) var shadowHits = 0
        private(set) var shadowMisses = 0
        /// Shadow texts that differed from the storage under `verifyShadow` (tests: always 0).
        private(set) var shadowDrifts = 0
        /// Compare every shadow text with a transcode (tests).
        static var verifyShadow = false
        private var storageObserver: NSObjectProtocol?

        private func resetShadow() {
            guard EditorTextShadow.enabled, let storage = textView?.textStorage else { shadow = nil; return }
            // A keystroke sets `lastKnownText` to the shadow's own text: keep
            // the shadow, and with it the anchors near the last edit. Started
            // again, the next delete counts the bytes from the caret to the
            // end of the text (a long book: milliseconds per key).
            if let s = shadow, s.length16 == storage.length, s.holds(lastKnownText) { return }
            shadow = EditorTextShadow(text: lastKnownText, length16: storage.length)
        }

        /// Follows the storage's character edits into the shadow (from `attach`).
        func observeStorage(of tv: NSTextView) {
            guard EditorTextShadow.enabled, storageObserver == nil, let storage = tv.textStorage else { return }
            storageObserver = NotificationCenter.default.addObserver(forName: NSTextStorage.didProcessEditingNotification,
                                                                     object: storage, queue: nil) { [weak self] note in
                guard let storage = note.object as? NSTextStorage, storage.editedMask.contains(.editedCharacters) else { return }
                MainActor.assumeIsolated {
                    guard let self else { return }
                    // A whole-text reset or a large programmatic edit ends by
                    // setting `lastKnownText` from the storage, which restarts
                    // the shadow. A small one (a linked rename's partner name,
                    // on every key) is followed like typing: dropping it cost a
                    // whole-buffer transcode per key.
                    let r = storage.editedRange
                    let small = r.length <= 4096 && r.length - storage.changeInLength <= 4096
                    guard self.programmaticChanges == 0 || small, var s = self.shadow else { self.shadow = nil; return }
                    self.shadow = s.apply(storage: storage.mutableString, edited: storage.editedRange, delta: storage.changeInLength) ? s : nil
                }
            }
            resetShadow()
        }

        /// The storage's text as a native String: the shadow's when it is in
        /// step, else a transcode (`nativeText`).
        func storageText(of tv: NSTextView) -> String {
            if let s = shadow, s.length16 == tv.textStorage?.length {
                if Self.verifyShadow {
                    let native = SourceEditorView.nativeText(of: tv)
                    if !native.sameBytes(as: s.text) { shadowDrifts += 1; shadow = nil; shadowMisses += 1; return native }
                }
                shadowHits += 1
                return s.text
            }
            shadowMisses += 1
            return SourceEditorView.nativeText(of: tv)
        }

        /// The storage's text where the shadow has it: nothing is copied.
        func textAtHand(of tv: NSTextView) -> String? {
            shadow.flatMap { $0.length16 == tv.textStorage?.length ? $0.text : nil }
        }

        /// The storage holds a change AppKit told no one of (a word typed
        /// over with an input method that was then given up, Esc): taken as
        /// the ordinary edit it is.
        func takeUnreportedChange(in tv: NSTextView) {
            lastEdit = nil
            textDidChange(Notification(name: NSText.didChangeNotification, object: tv))
        }
        /// > 0 while this coordinator itself edits the text view (string reset,
        /// pending edit, navigation selection); the delegate then neither writes
        /// the binding nor announces.
        var programmaticChanges = 0
        /// `SourceEditorView.documentIdentity` of the text last put in the view.
        var documentIdentity = ""
        /// A pending edit was applied to the view but `onEditApplied` has not run yet.
        private(set) var awaitingEditDelivery = false
        /// Monotonic time of the last text change the user made (0 = never).
        private(set) var lastUserEditNs: UInt64 = 0
        /// Thread CPU time at the last user text change (benchmark evidence:
        /// the delegate -> binding round trip net of preemption).
        private(set) var lastUserEditCpuNs: UInt64 = 0
        /// Navigation selection waiting for a typing pause or the end of an IME composition.
        private(set) var deferredSelection: ShellModel.Selection?
        private var deferredTimer: Timer?
        /// True from a text change until the end of the run-loop turn: selection
        /// changes in that turn are typing steps, not caret moves.
        private var textChangedThisTurn = false
        private var announcementPending = false
        private var foldGutterWork: DispatchWorkItem?
        /// True while the view has marked text (an IME composition or dead key).
        var composing: Bool { textView?.hasMarkedText() ?? false }
        /// Composition selection changes observed (tests and evidence).
        private(set) var compositionSteps = 0
        /// Live Share state (SourceEditorView+LiveShare.swift).
        let liveShare = LiveShareEditorState()
        /// Whole-buffer resets from the model (`tv.string = text`): a remote
        /// change must never cause one (tests assert this stays put).
        var textResets = 0
        /// VoiceOver sink; tests replace it to observe announcements.
        var announce: (String) -> Void = { _ in }
        /// Delimiter pair highlighted around the caret (temporary background).
        private(set) var braceHighlight: BraceMatcher.Match?
        /// UTF-16 offsets of auto-inserted closers not yet typed over or edited
        /// away; kept aligned with edits by `shouldChangeTextIn`.
        private(set) var pendingClosers: [Int] = []
        /// Registers `offset` the same way `autoClose(after:)` does for a
        /// hand-typed opener's closer (EditorKeyHandling.swift's hook from
        /// Completion.swift's snippet insertion).
        func registerPendingCloser(_ offset: Int) { pendingClosers.append(offset) }
        /// A remote change moved the text (Live Share): keep auto-closers aligned.
        func shiftPendingClosers(edit range: NSRange, replacementLength: Int) {
            pendingClosers = AutoClose.shifted(pendingClosers, edit: range, replacementLength: replacementLength)
        }
        /// The user edit AppKit is applying (from `shouldChangeTextIn` to `textDidChange`).
        private var lastEdit: (range: NSRange, replacement: String)?
        /// True while a linked name-span keystroke has an open undo group that
        /// `syncLinkedEnvironmentPartner` must close (the partner registers into it).
        var openLinkedUndo = false
        /// The `\begin{…}` / `\end{…}` names the current user edit is renaming,
        /// captured before the edit (EditorChangeEnvironment.swift).
        var linkedSession: EditorChangeEnvironment.LinkedSession?
        /// Whole-buffer pair scans for linked rename (tests: one per rename, not per keystroke).
        var linkedPairScans = 0
        /// Of those, the ones that lexed the whole buffer (the local lookup was unsure).
        var linkedFullScans = 0
        /// Where the lexer can carry state across lines, kept per edit, so a
        /// rename finds its partner near the caret (EditorChangeEnvironment.swift).
        var lexHazards = LaTeXLexHazards(unknownLength: 0)
        /// Edits since the running off-main hazard scan's snapshot; nil when none runs.
        var lexHazardsLog: [(range: NSRange, length: Int)]?
        var lexHazardsGeneration = 0
        var lexHazardsRebuildScheduled = false
        /// Off-main rebuilds after an edit left too much dirty (tests).
        var lexHazardsRebuilds = 0
        /// The session after the last rename keystroke rewrote the partner,
        /// for the next keystroke; dropped by any other edit.
        var carriedLinkedSession: EditorChangeEnvironment.LinkedSession?
        /// True while the coordinator inserts a closer or deletes a pair itself.
        private var pairing = false
        /// Marked text was seen since the last committed text change: that
        /// change came from an input method, never auto-closed.
        private var commitFromComposition = false
        static let highlightKey = NSAttributedString.Key.backgroundColor
        /// The theme's matching-bracket colour (dynamic: a theme switch only redraws).
        static var highlightColor: NSColor { SyntaxTheme.bracketMatch }
        /// Announcements posted (tests and evidence).
        private(set) var announcements: [String] = []
        private weak var scrollView: NSScrollView?
        private var boundsObserver: NSObjectProtocol?
        private var frameObserver: NSObjectProtocol?
        private var insetObserver: NSKeyValueObservation?

        init(_ parent: SourceEditorView) {
            self.parent = parent
            shownText = parent.$text
            lastKnownText = parent.text
            // A recreated view must not replay the last navigation (that would
            // move the caret back to an old target); a pending edit is applied
            // because the model is still waiting for `onEditApplied`, and so is
            // a place asked for before any editor existed (`EditorLink`).
            appliedToken = parent.editorLink?.appliedSelection ?? parent.selection?.token ?? 0
            super.init()
            announce = { [weak self] message in self?.post(message) }
        }

        deinit {
            foldGutterWork?.cancel()
            if let boundsObserver { NotificationCenter.default.removeObserver(boundsObserver) }
            if let frameObserver { NotificationCenter.default.removeObserver(frameObserver) }
            if let storageObserver { NotificationCenter.default.removeObserver(storageObserver) }
            if let magnifyMonitor { NSEvent.removeMonitor(magnifyMonitor) }
            deferredTimer?.invalidate()
        }

        func attach(_ scroll: NSScrollView) {
            scrollView = scroll
            keepColumnOneClear(of: scroll)
            if let tv = scroll.documentView as? NSTextView { observeStorage(of: tv) }
            scroll.contentView.postsBoundsChangedNotifications = true
            boundsObserver = NotificationCenter.default.addObserver(
                forName: NSView.boundsDidChangeNotification, object: scroll.contentView, queue: nil
            ) { [weak self, weak scroll] _ in
                MainActor.assumeIsolated {
                    guard let self, let tv = scroll?.documentView as? NSTextView else { return }
                    // A bounds change posted inside `processEditing` must not
                    // query layout (GH#681): handle it once the edit is done.
                    if let storage = tv.textStorage, !storage.editedMask.isEmpty {
                        DispatchQueue.main.async { [weak self] in
                            guard let self, let tv = self.textView else { return }
                            self.marks.scrolled(tv)
                            self.syntax.scrolled()
                            self.hover.dismiss()
                            self.gutter?.needsDisplay = true
                        }
                        return
                    }
                    self.marks.scrolled(tv)
                    self.syntax.scrolled()
                    self.hover.dismiss()
                    self.gutter?.needsDisplay = true
                }
            }
            // A clip view that grows without scrolling (a collapsed editor
            // column shown, a window widened) posts no bounds change (AppKit
            // posts none for a bounds change caused by a frame change), and
            // the newly visible text needs its colours: `syntax.scrolled()`
            // paints whatever of the visible window is missing (nothing when
            // nothing is) and defers itself when called mid-edit.
            scroll.contentView.postsFrameChangedNotifications = true
            frameObserver = NotificationCenter.default.addObserver(
                forName: NSView.frameDidChangeNotification, object: scroll.contentView, queue: nil
            ) { [weak self] _ in
                MainActor.assumeIsolated { self?.syntax.scrolled() }
            }
        }

        /// The line numbers lie over the clip view, which insets the text by
        /// their width. With wrapping off, AppKit left the text where it was
        /// when they appeared or grew, its first letters under them.
        private func keepColumnOneClear(of scroll: NSScrollView) {
            var inset = scroll.contentView.contentInsets.left
            insetObserver = scroll.contentView.observe(\.contentInsets) { [weak scroll] clip, _ in
                MainActor.assumeIsolated {
                    let now = clip.contentInsets.left, atStart = clip.bounds.minX <= 0.5 - inset
                    defer { inset = now }
                    guard now != inset, atStart, clip.bounds.minX != -now else { return }
                    clip.scroll(to: NSPoint(x: -now, y: clip.bounds.minY))
                    scroll?.reflectScrolledClipView(clip)
                }
            }
        }

        private var named: (file: String?, language: SyntaxHighlighter.Language, editable: Bool)?

        /// Names the editor after the file in it, when that changed.
        func nameEditor(_ tv: NSTextView) {
            let name = (file: parent.file, language: parent.language, editable: parent.editable)
            if let named, named == name { return }
            named = name
            tv.setAccessibilityLabel(SourceEditorView.accessibilityName(file: name.file, language: name.language, editable: name.editable))
        }

        var textView: NSTextView? { scrollView?.documentView as? NSTextView }

        // MARK: editor intelligence (EditorIntelligence.swift)

        /// Whether `caret` is in math mode (Completion.isMathMode), answered
        /// from the in-sync syntax model when there is one — one line's
        /// lexing — else from a whole-buffer lex; nil without a buffer.
        func mathMode(at caret: Int, in tv: NSTextView) -> Bool? {
            guard let text = tv.textStorage?.string as NSString? else { return nil }
            return Completion.isMathMode(in: text, caretUTF16: caret, highlighter: syntax.inSync(with: text) ? syntax.highlighter : nil)
        }

        /// Whether the author is writing a package at `caret` — a
        /// `.sty`/`.cls` buffer (`Language.package`) or a caret inside
        /// `\makeatletter` — and whether `@` is a control-word letter there,
        /// from the in-sync syntax model (one line's lexing). Out of sync:
        /// the language alone decides, so a package buffer never loses its
        /// vocabulary to a pending re-lex.
        func packageContext(at caret: Int, in tv: NSTextView) -> (packageMode: Bool, atLetter: Bool) {
            let package = syntax.language == .package
            guard let text = tv.textStorage?.string as NSString?, syntax.inSync(with: text) else { return (package, package) }
            let atLetter = syntax.highlighter.atLetter(at: caret, text: text)
            return (package || atLetter, atLetter)
        }

        func installIntelligence(on scroll: NSScrollView, lineNumbers: Bool) {
            guard let tv = scroll.documentView as? NSTextView else { return }
            hover.install(on: tv)
            hover.info = { [weak self] index in self?.quickInfo(at: index) }
            hover.mathPreview = { [weak self] index in self?.mathPreview(at: index) }
            if let completing = tv as? CompletingTextView {
                completing.commandClickHandler = { [weak self] index in self?.commandClick(at: index) ?? false }
                // Math-mode ranking and filtering in the completion list
                // (Completion.swift): answered from the in-sync syntax model,
                // one line's lexing; nil (no model) filters nothing.
                completing.mathModeAtCaret = { [weak self] index in
                    guard let self, let tv = self.textView else { return nil }
                    return self.mathMode(at: index, in: tv)
                }
                // Package authoring: the kernel vocabulary leads and `@` joins
                // the token (Completion.swift), from the same model.
                completing.packageContextAtCaret = { [weak self] index in
                    guard let self, let tv = self.textView else { return (false, false) }
                    return self.packageContext(at: index, in: tv)
                }
                completing.backgroundDecorator = { [weak self] rect in
                    self?.drawCurrentLine(in: rect)
                    // Invisible-character marks (Settings > Themes; EditorDisplayOptions.swift).
                    if EditorPreferences.shared.showInvisibles, let tv = self?.textView { EditorDisplayOptions.drawInvisibles(in: rect, textView: tv) }
                }
                // Paste an image: saved into the project, a figure inserted (PasteImage.swift).
                completing.imagePasteHandler = { [weak self, weak completing] pasteboard in
                    guard let self, let completing else { return false }
                    return self.pasteImage(from: pasteboard, in: completing)
                }
                // Drop image files from Finder: the same save and insert, at the drop point.
                completing.imageDropHandler = { [weak self, weak completing] pasteboard, index in
                    guard let self, let completing else { return false }
                    return self.dropImages(from: pasteboard, at: index, in: completing)
                }
                // GH74: a completion snippet's placeholder closer (`\section{}`)
                // overtypes like a hand-typed `{` instead of doubling
                // (EditorKeyHandling.swift computes the offset; Completion.swift
                // calls this hook once, right after it places the caret).
                completing.onCloserInserted = { [weak self] offset in self?.registerPendingCloser(offset) }
                // GH#2: and the reverse question, so accepting a completion that
                // supplies its own closer eats the one already sitting there
                // instead of stranding it (`\begin{proof}` … `\end{proof}}`).
                completing.isPendingCloser = { [weak self] offset in self?.pendingClosers.contains(offset) ?? false }
                // Esc while the caret-fix hint is up takes it down, ahead of
                // Esc's other meaning (open the completion list). Tab's side of
                // the same state lives in `handleTab`.
                completing.caretFixVisible = { [weak self] in self?.parent.caretFix != nil }
                completing.dismissCaretFix = { [weak self] in self?.parent.onDismissCaretFix() }
            }
            errorLens.lineTable = { [weak self] in self?.syntax.highlighter ?? SyntaxHighlighter() }
            errorLens.attach(tv)
            errorLens.update(marks: parent.marks)
            setLineNumbers(lineNumbers, on: scroll)
            updateCurrentLine(tv)
        }

        func setLineNumbers(_ on: Bool, on scroll: NSScrollView) {
            if on, gutter == nil {
                let g = LineNumberGutter(scrollView: scroll)
                g.lineTable = { [weak self] in self?.syntax.highlighter ?? SyntaxHighlighter() }
                scroll.verticalRulerView = g
                scroll.hasVerticalRuler = true
                scroll.rulersVisible = true
                gutter = g
                g.layoutIfNeeded(lineCount: syntax.highlighter.lineCount)
                g.update(marks: parent.marks)
                g.currentLine = currentLine
                g.relativeLineNumbers = LineNumberGutter.relativeOverride ?? EditorPreferences.shared.relativeLineNumbers
                g.onToggleFold = { [weak self] line in
                    guard let self, let completing = self.textView as? CompletingTextView else { return }
                    let table = self.syntax.highlighter
                    guard line < table.lineCount else { return }
                    _ = completing.folds.toggleHeader(at: table.lineStarts[line], in: completing.string as NSString)
                    completing.snapCaretOutOfFolds()
                }
                refreshFoldGutter(rescan: true)
            } else if !on, gutter != nil {
                scroll.rulersVisible = false
                scroll.hasVerticalRuler = false
                scroll.verticalRulerView = nil
                gutter = nil
            }
        }

        /// Hover data for a character index: token documentation plus the diagnostics there.
        func quickInfo(at index: Int) -> EditorIntelligence.QuickInfo? {
            guard let tv = textView else { return nil }
            let text = tv.textStorage?.string as NSString? ?? ""
            let h = syntax.inSync(with: text) ? syntax.highlighter : nil
            return EditorIntelligence.quickInfo(in: text, at: index, marks: marks.marks, highlighter: h,
                                                userDefinition: parent.userDefinition, context: parent.hoverContext())
        }

        /// Inline math hover preview (EngineV3MathHover.swift): the formula's
        /// bitmap at `index`, cropped from the page bitmap the preview already
        /// drew — nothing is rendered here. Nil when the caret is not in a
        /// formula, the pages are stale, or that page's bitmap isn't ready yet.
        func mathPreview(at index: Int) -> (image: CGImage, range: NSRange)? {
            guard let tv = textView else { return nil }
            let text = tv.textStorage?.string as NSString? ?? ""
            let h = syntax.inSync(with: text) ? syntax.highlighter : nil
            guard let span = EditorIntelligence.inlineMathSpan(in: text, at: index, highlighter: h) else { return nil }
            guard let image = parent.mathPreviewV3(span) else { return nil }
            return (image, span)
        }

        /// ⌘-click: place the caret on the token and hand its target to the owner.
        @discardableResult
        func commandClick(at index: Int) -> Bool {
            guard let tv = textView else { return false }
            let text = tv.textStorage?.string as NSString? ?? ""
            let h = syntax.inSync(with: text) ? syntax.highlighter : nil
            guard let target = EditorIntelligence.definitionTarget(in: text, at: index, highlighter: h) else { return false }
            hover.dismiss()
            tv.setSelectedRange(NSRange(location: index, length: 0)) // onCaretChange → model.caretUTF16
            definitionRequests.append(target)
            if definitionRequests.count > 32 { definitionRequests.removeFirst(definitionRequests.count - 32) }
            parent.onDefinitionRequest(target)
            return true
        }

        /// Return: auto-indent, one level deeper after `\begin{env}` when the
        /// environment rules say so (Settings > Editor > Environments), with
        /// the body's line template (`\item `), closing it with `\end{env}`
        /// when brace auto-closing is on. One typing-coalesced insertion
        /// through `insertText` (undo removes it whole).
        func insertNewline(in tv: NSTextView) -> Bool {
            guard programmaticChanges == 0, !tv.hasMarkedText() else { return false }
            let sel = tv.selectedRange()
            guard sel.length == 0 else { return false }
            let text = tv.textStorage?.string as NSString? ?? ""
            // The shadow when it is in step (no copy made for this key).
            let native = shadow?.length16 == text.length ? storageText(of: tv) : nil
            let insertion = EditorIntelligence.newline(in: text, caret: sel.location, indentUnit: EditorPreferences.shared.indentString,
                                                       closeEnvironments: parent.autoClosePairs.contains("{"),
                                                       rules: EditorPreferences.shared.environmentRules, native: native)
            // A CRLF document's new lines are CRLF too (#2751: Return and the
            // auto-closed `\end` wrote bare `\n`, mixing line endings).
            let eol = LineBreakStyle.near(sel.location, in: text)
            guard insertion.text != "\n" || eol != "\n" else { return false } // plain Return: AppKit's own path
            tv.insertText(LineBreakStyle.adapt(insertion.text, to: eol), replacementRange: sel)
            let caret = LineBreakStyle.offset(insertion.caretOffset, in: insertion.text, eol: eol)
            tv.setSelectedRange(NSRange(location: sel.location + caret, length: 0))
            return true
        }

        func updateCurrentLine(_ tv: NSTextView) {
            let caret = tv.selectedRange().location
            let table = syntax.highlighter
            let line = table.length == (tv.textStorage?.length ?? 0) ? table.line(at: caret) : nil
            guard line != currentLine else { return }
            let old = currentLine
            currentLine = line
            gutter?.currentLine = line
            for l in [old, line].compactMap({ $0 }) where isLaidOut(l, in: tv) { tv.setNeedsDisplay(currentLineRect(l, in: tv)) }
        }

        /// Whether line `line`'s band can be on screen now: layout reaches it.
        /// Layout is contiguous, so a line past the first unlaid character
        /// was never drawn and needs no redisplay; when it is laid out and
        /// drawn, `drawCurrentLine` paints the band then. Asking for its rect
        /// would type-set every line above it (#2779: after a tab switch the
        /// reset put the caret at the end of the new text, and the band's
        /// redisplay laid out the whole document, twice per switch).
        private func isLaidOut(_ line: Int, in tv: NSTextView) -> Bool {
            guard let lm = tv.layoutManager, !lm.allowsNonContiguousLayout else { return true }
            let table = syntax.highlighter
            guard line < table.lineCount, table.length == (tv.textStorage?.length ?? 0) else { return true }
            let start = table.lineRange(line).location
            let unlaid = lm.firstUnlaidCharacterIndex()
            return start >= table.length || unlaid >= table.length || start < unlaid
        }

        /// Gutter disclosure triangles. `rescan` walks foldable regions (not
        /// per keystroke: text changes debounce this; fold commands pass true).
        func refreshFoldGutter(rescan: Bool = false) {
            guard let tv = textView as? CompletingTextView else { return }
            guard let gutter else {
                // No gutter to draw, but folds still wait on this rescan
                // to be revalidated (`revalidateFolds`).
                if rescan, !tv.folds.isEmpty, !tv.folds.cacheIsWarm, (tv.textStorage?.length ?? 0) > Self.foldScanOffMainUTF16 {
                    scanFoldRegionsOffMain(tv)
                }
                return
            }
            let table = syntax.highlighter
            let length = tv.textStorage?.length ?? 0
            guard table.length == length, length > 0 else {
                gutter.foldableLines = []
                gutter.foldedLines = []
                // The line table lags a whole-buffer replace: retry after the
                // highlighter catches up rather than leaving the gutter empty.
                if rescan, length > 0, table.length != length { scheduleFoldGutterRefresh() }
                return
            }
            // A fold command can warm the cache after an edit that deferred
            // its revalidation (`revalidateFolds`): against the cache, cheap.
            if rescan, tv.folds.cacheIsWarm, !tv.folds.isEmpty, length > Self.foldScanOffMainUTF16 {
                tv.folds.revalidate(in: tv.textStorage?.mutableString ?? NSMutableString())
            }
            func lineOf(_ loc: Int) -> Int { table.line(at: min(max(0, loc), length - 1)) }
            gutter.foldedLines = Set(tv.folds.foldedLineStarts.map(lineOf))
            if tv.folds.cacheIsWarm {
                // Cached: no scan (and no copy of the text).
                gutter.foldableLines = Set(tv.folds.foldableLineStarts(in: tv.textStorage?.mutableString ?? NSMutableString()).map(lineOf))
            } else if rescan, length > Self.foldScanOffMainUTF16 {
                scanFoldRegionsOffMain(tv)
            } else if rescan {
                gutter.foldableLines = Set(tv.folds.foldableLineStarts(in: tv.string as NSString).map(lineOf))
            }
        }

        /// Above this many UTF-16 units the fold rescan runs off the main
        /// thread: a scan of a 57 KB chapter held it 5 to 10 ms, a quarter
        /// second after a key, in the way of the next one.
        static let foldScanOffMainUTF16 = 10_000

        /// A long document's whole-buffer region scan (every environment pair
        /// and the outline) runs off the main thread: it ran here when typing
        /// paused, holding the next key (APP-EDITOR-INSTANT). Installed only
        /// if no edit came meanwhile; then the folds are revalidated against
        /// it (a cache hit) and the gutter redrawn.
        func scanFoldRegionsOffMain(_ tv: CompletingTextView) {
            let generation = tv.folds.currentGeneration
            let text = tv.string // an immutable copy for the other thread
            DispatchQueue.global(qos: .userInitiated).async { [weak self] in
                let regions = EditorFolding.regions(in: text as NSString)
                DispatchQueue.main.async {
                    MainActor.assumeIsolated {
                        guard let self, let tv = self.textView as? CompletingTextView,
                              tv.folds.currentGeneration == generation else { return }
                        tv.folds.replaceCache(regions: regions)
                        tv.folds.revalidate(in: tv.textStorage?.mutableString ?? NSMutableString())
                        self.refreshFoldGutter(rescan: false)
                    }
                }
            }
        }

        /// After a user edit, drop folds whose body no longer parses as a
        /// region. Edits that touch a fold already unfolded it
        /// (`shiftFolds`); what is left is a fold an edit elsewhere broke
        /// (an unclosed `verbatim` above it, say). On a short buffer that is
        /// checked now; on a long one the region scan is the whole-buffer lex
        /// that held every keystroke while a fold existed, so it waits for
        /// the debounced off-main rescan (`scheduleFoldGutterRefresh`, from
        /// `textDidChange`), which revalidates when it lands.
        func revalidateFolds(_ tv: NSTextView) {
            guard let tv = tv as? CompletingTextView, !tv.folds.isEmpty, let storage = tv.textStorage else { return }
            if storage.length > Self.foldScanOffMainUTF16 { return }
            tv.folds.revalidate(in: storage.string as NSString) // not the mutableString proxy: the region scan reads it per character
        }

        /// Debounced whole-buffer fold-triangle rescan. Also called from
        /// `updateNSView` on a text reset: that path posts no `textDidChange`.
        func scheduleFoldGutterRefresh() {
            foldGutterWork?.cancel()
            let work = DispatchWorkItem { [weak self] in self?.refreshFoldGutter(rescan: true) }
            foldGutterWork = work
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.25, execute: work)
        }

        private func currentLineRect(_ line: Int, in tv: NSTextView) -> NSRect {
            guard let lm = tv.layoutManager else { return tv.bounds }
            let table = syntax.highlighter
            guard line < table.lineCount, table.length == (tv.textStorage?.length ?? 0) else { return .zero }
            let r = table.lineRange(line)
            let rect: NSRect
            if r.length == 0 || r.location >= table.length {
                rect = lm.extraLineFragmentRect
            } else {
                let glyphs = lm.glyphRange(forCharacterRange: r, actualCharacterRange: nil)
                var union = NSRect.null
                lm.enumerateLineFragments(forGlyphRange: glyphs) { fragment, _, _, _, _ in union = union.union(fragment) }
                rect = union.isNull ? .zero : union
            }
            var band = rect.offsetBy(dx: 0, dy: tv.textContainerInset.height)
            // Only as wide as the text area: after an edit TextKit redraws that
            // area and not the margins beside it, where the old band stayed.
            band.origin.x = tv.textContainerOrigin.x
            band.size.width = max(0, tv.bounds.width - 2 * band.origin.x)
            return band
        }

        /// The current-line band, drawn under the text (only when no selection).
        func drawCurrentLine(in rect: NSRect) {
            guard EditorPreferences.shared.highlightCurrentLine, // Settings > Themes
                  let tv = textView, let line = currentLine, tv.selectedRange().length == 0,
                  tv.window?.firstResponder === tv else { return }
            let band = currentLineRect(line, in: tv)
            guard !band.isEmpty, band.intersects(rect) else { return }
            SyntaxTheme.currentLine.setFill()
            band.fill(using: .sourceOver) // themes may give the band alpha
        }

        // MARK: pending edit (one undo step)

        func applyPendingEdit(_ edit: ShellModel.PendingEdit, to tv: NSTextView) {
            var ns = edit.nsRange, text = edit.text
            // The range was computed for one editor revision: a buffer that
            // moved on since (an IME commit, a keystroke) makes it meaningless.
            // Refuse explicitly rather than insert at a shifted offset or report
            // an unapplied edit as applied.
            let refuse: (String) -> Void = { [weak self] reason in
                let onEditRefused = self?.parent.onEditRefused ?? { _, _ in }
                DispatchQueue.main.async { onEditRefused(edit, reason) }
            }
            if let prepared = edit.revision, let current = parent.editorRevision, prepared != current {
                refuse("the document changed since the edit was prepared (revision \(prepared), now \(current))")
                return
            }
            let len = tv.textStorage?.length ?? 0
            let base = lastKnownText
            if !edit.groupedEdits.isEmpty {
                for e in edit.groupedEdits {
                    guard e.range.location >= 0, NSMaxRange(e.range) <= len else {
                        refuse("range \(e.range.location)..<\(NSMaxRange(e.range)) is outside the buffer (\(len) UTF-16 units)")
                        return
                    }
                }
                let selection = parent.selection?.nsRange ?? NSRange(location: edit.nsRange.location, length: (edit.text as NSString).length)
                applyLineEdits(edit.groupedEdits, to: tv, actionName: edit.actionName ?? "Change Environment", selection: selection, pushBinding: false, marksStep: true)
                deliver(edit, over: base)
                return
            }
            guard ns.location >= 0, NSMaxRange(ns) <= len else {
                refuse("range \(ns.location)..<\(NSMaxRange(ns)) is outside the buffer (\(tv.textStorage?.length ?? 0) UTF-16 units)")
                return
            }
            // The whole document again (the bridge's own copy): only what
            // differs, or undoing it would lose the caret's place.
            if len > 0, ns == NSRange(location: 0, length: len), let change = VersionHistory.edit(from: base, to: text) { (ns, text) = change }
            var applied = false
            do {
                tv.breakUndoCoalescing() // preceding typing stays its own undo step
                // Undo and redo leave a caret: the text view's own undo selects
                // what it puts back, for the next key to replace.
                let completing = tv as? CompletingTextView
                completing?.blockStepPending = true
                completing?.blockStepSelection = edit.undoRestoresSelection ? tv.selectedRange() : nil
                defer {
                    completing?.blockStepPending = false
                    completing?.blockStepSelection = nil
                }
                if tv.shouldChangeText(in: ns, replacementString: text) {
                    programmaticChanges += 1
                    let written = edit.written(over: base as NSString) // PendingEditCaret.swift
                    tv.textStorage?.replaceCharacters(in: ns, with: text)
                    tv.didChangeText() // registers undo, fires textDidChange
                    tv.undoManager?.setActionName(edit.actionName ?? "Edit")
                    tv.breakUndoCoalescing() // following typing starts a new step
                    // A caret after the new text, never a selection: the next key
                    // replaced a whole inserted capture. The find indicator shows
                    // what changed. With vim on, in NORMAL mode, the caret goes to
                    // the start of the edit (#2718).
                    if let caret = edit.caretAfter {
                        let len = tv.textStorage?.length ?? 0
                        tv.setSelectedRange(NSRange(location: min(max(caret, 0), len), length: 0))
                    } else if (tv as? CompletingTextView)?.isVimActive == true {
                        tv.setSelectedRange(NSRange(location: written.location, length: 0))
                    } else {
                        tv.setSelectedRange(NSRange(location: NSMaxRange(written), length: 0))
                    }
                    tv.scrollRangeToVisible(written)
                    tv.showFindIndicator(for: written)
                    if !tv.isHiddenOrHasHiddenAncestor { tv.window?.makeFirstResponder(tv) } // EditorVisibility.swift
                    programmaticChanges -= 1
                    applied = true
                }
            }
            guard applied else { refuse("the text view declined the change"); return }
            let s = SourceEditorView.nativeText(of: tv)
            lastKnownText = s
            // The edit's own placeholder closer (`\textbf{|}`) overtypes like a hand-typed pair's.
            pendingClosers = edit.trackedCloser.map { $0 < (s as NSString).length ? [$0] : [] } ?? []
            refreshBraceHighlight(tv)
            announceNow(text: s, range: tv.selectedRange(), prefix: edit.actionName == ShellModel.PendingEdit.insertCapture ? "Inserted capture. " : "")
            deliver(edit, over: base)
        }

        /// Tells the model of an applied edit, outside the SwiftUI view update;
        /// `editApplied` bumps the revision and reaches the bridge/ledger
        /// through `updateActiveText` exactly once. `base` is the text the
        /// edit was made in.
        /// Applies `plan`, which was made on the text in the view, now, as one
        /// undo step. The view neither scrolls nor takes the keyboard. Nil when
        /// done, else why not (`ShellModel.editOpenDocument`).
        func apply(_ plan: ProjectSearch.FileEdits, actionName: String, move: FileMove? = nil) -> String? {
            guard let tv = textView, let change = plan.grouped() else { return "there is nothing to change" }
            let selection = tv.selectedRange()
            let start = plan.caretAfter(selection.location), end = max(start, plan.caretAfter(NSMaxRange(selection)))
            // Not part of what is being typed in Vim's insert mode.
            if let completing = tv as? CompletingTextView, completing.isVimActive { completing.vim.closeInsertUndoGroup() }
            pendingClosers = []
            // The text view's own step would select everything from the first
            // change to the last when undone, for the next key to replace.
            tv.undoManager?.disableUndoRegistration()
            applyLineEdits([.init(range: change.range, replacement: change.text)], to: tv, actionName: actionName,
                           selection: NSRange(location: start, length: end - start))
            tv.undoManager?.enableUndoRegistration()
            guard lastKnownText.sameBytes(as: plan.applied()) else { return "the editor did not take the change" }
            registerChange(from: plan.text, to: plan.applied(), places: .init(plan.edits), name: actionName, move: move, in: tv)
            return nil
        }

        /// A move of the shown file, as a step after what was typed so far.
        func register(_ move: FileMove) {
            guard let tv = textView, tv.allowsUndo, let undo = tv.undoManager else { return }
            if let completing = tv as? CompletingTextView, completing.isVimActive { completing.vim.closeInsertUndoGroup() }
            tv.breakUndoCoalescing()
            move.register(on: undo)
        }

        private func deliver(_ edit: ShellModel.PendingEdit, over base: String) {
            awaitingEditDelivery = true
            let onEditApplied = parent.onEditApplied, onEditRefused = parent.onEditRefused, model = shownText
            DispatchQueue.main.async { // keeps self until then: a closed editor's edit is delivered too
                self.awaitingEditDelivery = false
                // Until now the view kept its document (no update passes while
                // awaiting), so `lastKnownText` is the edit plus any key typed
                // since. The model must still hold the text before the edit,
                // or that one (the key was sent). Any other text is newer (a
                // reload), or the document was closed: it stands.
                let current = model.wrappedValue
                if current.sameBytes(as: base) || current.sameBytes(as: self.lastKnownText) {
                    onEditApplied(edit, self.lastKnownText)
                } else {
                    onEditRefused(edit, "the document changed before the edit reached it")
                }
            }
        }

        // MARK: navigation selection

        func applySelection(_ selection: ShellModel.Selection, to tv: NSTextView) {
            let range = selection.nsRange
            guard range.location >= 0, range.length >= 0, NSMaxRange(range) <= (tv.textStorage?.length ?? 0) else {
                deferredSelection = nil; return // no longer a range of the buffer
            }
            if tv.hasMarkedText() {
                deferSelection(selection, for: 0.1); return
            }
            let sinceEdit = MonotonicClock.nowNs() &- lastUserEditNs
            if lastUserEditNs != 0, sinceEdit < SourceEditorView.typingGuardNs,
               range.location < tv.selectedRange().location {
                deferSelection(selection, for: Double(SourceEditorView.typingGuardNs &- sinceEdit) / 1e9); return
            }
            deferredSelection = nil
            deferredTimer?.invalidate()
            (tv as? CompletingTextView)?.folds.unfoldCovering(range) // Find / go-to-definition / diagnostics / preview reveal
            programmaticChanges += 1
            // A jump leaves a caret (a click on the page selected a letter,
            // and the next key replaced it); the find indicator shows the range.
            let vim = (tv as? CompletingTextView)?.isVimActive == true
            let caret = min(max(selection.caret ?? range.location, 0), tv.textStorage?.length ?? 0)
            tv.setSelectedRange(selection.selects || selection.restores && !vim ? range : NSRange(location: caret, length: 0))
            tv.scrollRangeToVisible(range) // scrolls only when the range is off screen
            if let highlight = selection.highlight { tv.showFindIndicator(for: highlight) }
            if !selection.keepsKeyboard, !tv.isHiddenOrHasHiddenAncestor { tv.window?.makeFirstResponder(tv) } // EditorVisibility.swift
            programmaticChanges -= 1
            // Navigation ("Go to source", a panel row, the rotor) goes to the
            // diagnostic's span: the marks at its start are spoken on arrival.
            announceNow(text: currentText(of: tv), range: tv.selectedRange(), prefix: "",
                        suffix: matchSuffix(in: tv) + diagnosticSuffix(at: range.location))
        }

        private func deferSelection(_ selection: ShellModel.Selection, for seconds: TimeInterval) {
            deferredSelection = selection
            deferredTimer?.invalidate()
            let timer = Timer(timeInterval: max(0.01, seconds), repeats: false) { [weak self] _ in
                MainActor.assumeIsolated { self?.retryDeferredSelection() }
            }
            RunLoop.main.add(timer, forMode: .common)
            deferredTimer = timer
        }

        private func retryDeferredSelection() {
            guard let selection = deferredSelection, parent.selection?.token == selection.token,
                  let tv = textView else { deferredSelection = nil; return }
            applySelection(selection, to: tv)
        }

        // MARK: delegate

        func textView(_ textView: NSTextView, shouldChangeTextIn range: NSRange, replacementString: String?) -> Bool {
            let replacementLength = (replacementString as NSString?)?.length ?? 0
            marks.noteEdit(range: range, replacementLength: replacementLength)
            // Type-over: the closer the user types is the one that was auto-inserted
            // here (the list is the authority). A multi-unit closer (`\]`, `\)`,
            // `\right)`) is stepped over only by the keystroke that completes it:
            // its terminal unit, typed after its other units were typed by hand
            // (#932: a lone `\` opens a command, it never eats the closer's `\`).
            // The decision is the shared core's (`AutoClose.overtypePrefix`), as on the iPad.
            if !pairing, programmaticChanges == 0, let replacementString, range.length == 0, replacementString.count == 1,
               !textView.hasMarkedText(),
               let prefix = AutoClose.overtypePrefix(typing: replacementString, at: range.location,
                                                     in: textView.string as NSString, pending: pendingClosers) {
                if prefix > 0 {
                    // The hand-typed units before the caret duplicate the closer's:
                    // drop them so the buffer reads as if the closer was stepped over.
                    pairing = true
                    textView.breakUndoCoalescing()
                    textView.insertText("", replacementRange: NSRange(location: range.location - prefix, length: prefix))
                    textView.breakUndoCoalescing()
                    pairing = false
                }
                let start = range.location - prefix // the closer's first unit after the deletion shifted it
                pendingClosers.removeAll { $0 >= start && $0 <= start + prefix }
                noteTypingStep()
                textView.setSelectedRange(NSRange(location: start + prefix + 1, length: 0))
                if prefix > 0 {
                    lastEdit = nil
                    commitUserChange(textView, edit: nil)
                }
                announceMatch(in: textView)
                return false // nothing more changes: the caret stepped over the closer
            }
            pendingClosers = AutoClose.shifted(pendingClosers, edit: range, replacementLength: replacementLength)
            (textView as? CompletingTextView)?.noteFoldEdit(range, replacementLength: replacementLength)
            refreshFoldGutter(rescan: false)
            if !pairing, programmaticChanges == 0 {
                let undoing = textView.undoManager?.isUndoing == true || textView.undoManager?.isRedoing == true
                lastEdit = undoing ? nil : (range, replacementString ?? "")
                if !undoing, EditorChangeEnvironment.isOnEnvironmentName(in: (textView.textStorage?.mutableString ?? "" as NSString), at: range.location) {
                    beginLinkedEnvironmentEdit(in: textView, range: range)
                    if linkedSession != nil, !openLinkedUndo {
                        textView.undoManager?.beginUndoGrouping()
                        openLinkedUndo = true
                    }
                } else {
                    linkedSession = nil
                    carriedLinkedSession = nil
                }
                noteTypingStep() // the selection change AppKit posts before textDidChange is a typing step: no highlight refresh, no announcement
            } else if !pairing {
                linkedSession = nil // a programmatic change: the captured spans no longer describe the buffer
                carriedLinkedSession = nil
            }
            return true
        }

        /// Backspace between an auto-closed pair removes both characters;
        /// Return auto-indents (EditorIntelligence.swift).
        func textView(_ textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
            if commandSelector == #selector(NSResponder.insertNewline(_:)) { return insertNewline(in: textView) }
            // Tab / Shift-Tab (EditorKeyHandling.swift). When the completion
            // popup is open, `CompletingTextView.keyDown` intercepts Tab itself
            // (moves the list selection) and never calls through to here.
            if commandSelector == #selector(NSResponder.insertTab(_:)) { return handleTab(reverse: false, in: textView) }
            if commandSelector == #selector(NSResponder.insertBacktab(_:)) { return handleTab(reverse: true, in: textView) }
            guard commandSelector == #selector(NSResponder.deleteBackward(_:)), !pairing, programmaticChanges == 0,
                  !textView.hasMarkedText() else { return false }
            let caret = textView.selectedRange()
            guard caret.length == 0,
                  AutoClose.backspaceRemovesPair(at: caret.location, in: textView.string as NSString, pending: pendingClosers) else { return false }
            // Its own undo step: without breaking coalescing AppKit folds a
            // programmatic range deletion into the open typing group and undoes
            // more than the pair (observed: the preceding text vanished too).
            pairing = true
            textView.breakUndoCoalescing()
            textView.insertText("", replacementRange: NSRange(location: caret.location - 1, length: 2))
            textView.breakUndoCoalescing()
            pairing = false
            lastEdit = nil
            commitUserChange(textView, edit: nil)
            return true
        }

        private func noteTypingStep() {
            lastUserEditNs = MonotonicClock.nowNs()
            if !textChangedThisTurn {
                textChangedThisTurn = true
                DispatchQueue.main.async { [weak self] in self?.textChangedThisTurn = false }
            }
        }

        func textDidChange(_ notification: Notification) {
            let probe = MainThreadProbe.begin()
            defer { MainThreadProbe.end("editor.textDidChange", probe) }
            PerfSignposts.interval("editorChange") { textDidChange(notification, signposted: ()) }
        }

        private func textDidChange(_ notification: Notification, signposted: Void) {
            guard let tv = notification.object as? NSTextView else { return }
            TypingBench.shared.textViewDidChange() // stamps the delegate time for keystroke -> paint
            if liveShare.link != nil, !liveShare.applyingRemote { liveShareSettle() } // Live Share: a committed composition reaches peers
            PerfSignposts.interval("syntaxFlush") { syntax.flush() } // the storage notification updated the line model; colours the changed lines now (deferred while composing)
            hover.dismiss()
            gutter?.layoutIfNeeded(lineCount: syntax.highlighter.lineCount)
            // An edit inside one paragraph that moves no line leaves every
            // number, fold mark and dot where it was: the text view redraws the
            // gutter only if the edit did move lines (EditorEditTail.swift).
            if let completing = tv as? CompletingTextView, completing.editTail != nil {
                completing.gutterAfterEdit = gutter
            } else {
                gutter?.redrawAfterEdit()
            }
            scheduleFoldGutterRefresh()
            if !textChangedThisTurn {
                textChangedThisTurn = true
                DispatchQueue.main.async { [weak self] in self?.textChangedThisTurn = false }
            }
            guard programmaticChanges == 0, !pairing else { return }
            let edit = lastEdit
            lastEdit = nil
            PerfSignposts.interval("commitUserChange") { commitUserChange(tv, edit: edit) }
        }

        /// A user edit is in the storage: auto-close, push the buffer to the
        /// binding once, move the delimiter highlight, announce a typed closer.
        private func commitUserChange(_ tv: NSTextView, edit: (range: NSRange, replacement: String)?) {
            lastUserEditNs = MonotonicClock.nowNs()
            lastUserEditCpuNs = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)
            // A change that leaves marked text behind is a composition step:
            // the model sees the buffer once the composition is committed.
            guard !tv.hasMarkedText() else {
                if openLinkedUndo {
                    tv.undoManager?.endUndoGrouping()
                    openLinkedUndo = false
                }
                return
            }
            if commitFromComposition { commitFromComposition = false } else { autoClose(after: edit, in: tv) }
            syncLinkedEnvironmentPartner(in: tv, edit: edit)
            let s = PerfSignposts.interval("bufferCopy") { storageText(of: tv) }
            lastKnownText = s
            shownText.wrappedValue = s
            revalidateFolds(tv)
            PerfSignposts.interval("braceHighlight") { refreshBraceHighlight(tv) }
            if let edit, edit.range.length == 0, edit.replacement.count == 1, let ch = edit.replacement.first, BraceMatcher.isCloser(ch) {
                announceMatch(in: tv)
            }
        }

        func textViewDidChangeSelection(_ notification: Notification) {
            guard let tv = notification.object as? NSTextView else { return }
            if tv.hasMarkedText() { compositionStep(tv); return }
            if liveShare.link != nil { liveShareSelectionChanged(tv, typing: textChangedThisTurn) }
            let range = tv.selectedRange()
            parent.onCaretChange(range.location)
            parent.onSelectionChange(range)
            if programmaticChanges == 0 { parent.onUserCaretMove() }
            let previousLine = currentLine
            updateCurrentLine(tv)
            if conceal.isActive { revealConcealed(tv, range: range, lineChanged: previousLine != currentLine) }
            if !textChangedThisTurn { refreshBraceHighlight(tv) } // a typing turn refreshes from textDidChange
            // Find-bar matches are a non-empty selection; a caret on the header
            // of a fold must not unfold it (Fold would immediately reverse).
            if range.length > 0 { (tv as? CompletingTextView)?.folds.unfoldCovering(range) }
            // A typing step already reads as typed text in VoiceOver; only
            // caret/selection moves are announced, once per run-loop turn.
            // (`textChangedThisTurn` is checked again when the turn ends because
            // AppKit may post the selection change before the text change.)
            guard programmaticChanges == 0, !textChangedThisTurn, !announcementPending else { return }
            announcementPending = true
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                announcementPending = false
                guard !textChangedThisTurn, let tv = textView, tv.window?.firstResponder === tv else { return }
                announceNow(text: currentText(of: tv), range: tv.selectedRange(), prefix: "",
                            suffix: matchSuffix(in: tv) + diagnosticSuffix(in: tv))
            }
        }

        /// Hybrid conceal: reveal what the selection is on now and conceal what
        /// it left (HybridConcealDisplay.swift). A caret that moved to another
        /// line by itself (arrow keys, a click) and landed inside source that
        /// was hidden a moment ago snaps to the construct's nearer end; typing,
        /// navigation and selections are left where they are.
        private func revealConcealed(_ tv: NSTextView, range: NSRange, lineChanged: Bool) {
            let snapCandidates = range.length == 0 && lineChanged && programmaticChanges == 0 && !textChangedThisTurn
                ? conceal.concealedSpans(in: NSRange(location: range.location, length: 0)) : []
            conceal.selectionChanged(in: tv)
            guard let snapped = conceal.snappedCaret(range.location, previouslyConcealed: snapCandidates) else { return }
            programmaticChanges += 1
            tv.setSelectedRange(NSRange(location: snapped, length: 0))
            programmaticChanges -= 1
        }

        /// "; Error: message" for each mark the caret is on (EditorRotor.swift's
        /// `EditorCaretDiagnostics`); empty for a user selection, whose extent
        /// is the announcement, and off every mark.
        func diagnosticSuffix(in tv: NSTextView) -> String {
            let range = tv.selectedRange()
            guard range.length == 0 else { return "" }
            return diagnosticSuffix(at: range.location)
        }

        /// The same for the marks at `location` (a navigation's target start).
        func diagnosticSuffix(at location: Int) -> String {
            EditorCaretDiagnostics.announcementSuffix(EditorCaretDiagnostics.marks(at: location, in: marks.marks))
        }

        // MARK: delimiter pairs

        /// Inserts the closer after an opener the user just typed (when the
        /// owner enabled it for that opener) and puts the caret between them.
        /// The closer is inserted through `insertText`, so it coalesces with
        /// the opener into one typing undo step.
        private func autoClose(after edit: (range: NSRange, replacement: String)?, in tv: NSTextView) {
            guard let edit, edit.range.length == 0, edit.replacement.count == 1, let opener = edit.replacement.first,
                  AutoClose.mayClose(afterTyping: opener, pairs: parent.autoClosePairs) else { return } // no whole-buffer copy for a letter
            let caret = NSRange(location: edit.range.location + (edit.replacement as NSString).length, length: 0)
            guard tv.selectedRange() == caret else { return }
            // `\left(` → `\right)` (math only), `\(` → `\)`, `\[` → `\]` (all
            // owner-enabled by `(`), else the plain pair: the shared core's
            // decision (`AutoClose.closer`), as on the iPad. Every unit of the
            // closer is pending, so `\right)` typed by hand lands where it is.
            // The mode scan runs only for a `\left` opener.
            guard let closer = AutoClose.closer(afterTyping: opener, in: SourceEditorView.nativeText(of: tv), caretUTF16: caret.location,
                                                mathMode: self.mathMode(at: caret.location, in: tv) == true,
                                                pairs: parent.autoClosePairs) else { return }
            pairing = true
            tv.insertText(closer, replacementRange: caret)
            tv.setSelectedRange(caret)
            pairing = false
            pendingClosers += (0..<(closer as NSString).length).map { caret.location + $0 }
        }

        func textWasReset() {
            braceHighlight = nil // the reset dropped every temporary attribute
            pairCache = nil
            pairScanEdits = nil
            linkedSession = nil
            carriedLinkedSession = nil
            pendingClosers = []
            syntax.reset()
            hover.dismiss()
            (textView as? CompletingTextView)?.folds.reset()
            gutter?.layoutIfNeeded(lineCount: syntax.highlighter.lineCount)
            gutter?.needsDisplay = true
        }

        /// Recomputes the pair around the caret and moves the highlight.
        func refreshBraceHighlight(_ tv: NSTextView) {
            guard let lm = tv.layoutManager else { return }
            let caret = tv.selectedRange()
            // O(1) look at the storage first: the native-text conversion and the
            // UTF-16 breadcrumbs behind `match` are O(n) per fresh buffer (1.2 +
            // 1.3 ms at 560 KB, LargeDocumentEditorTests) and a prose keystroke
            // is almost never next to a delimiter.
            var new = caret.length == 0 && !tv.hasMarkedText()
                && BraceMatcher.delimiterAdjacent(in: tv.textStorage, caretUTF16: caret.location)
                ? BraceMatcher.match(in: currentText(of: tv), caretUTF16: caret.location) : nil
            // `\begin{X}` ↔ `\end{X}` pair (EditorNavigation.swift), only when the
            // caret's line has one (the pair scan is linear in the buffer).
            if new == nil, caret.length == 0, !tv.hasMarkedText(), let pair = environmentPair(at: caret.location, in: tv), let end = pair.end {
                new = BraceMatcher.Match(open: pair.begin, close: end)
            }
            guard new != braceHighlight else { return }
            let length = tv.textStorage?.length ?? 0
            if let old = braceHighlight {
                for r in [old.open, old.close] where NSMaxRange(r) <= length {
                    lm.removeTemporaryAttribute(Self.highlightKey, forCharacterRange: r)
                }
            }
            if let new {
                for r in [new.open, new.close] where NSMaxRange(r) <= length {
                    lm.addTemporaryAttribute(Self.highlightKey, value: Self.highlightColor, forCharacterRange: r)
                }
            }
            braceHighlight = new
        }

        /// The environment pair whose `\begin`/`\end` the caret is on, or nil
        /// (also when the caret's line has no `\begin{`/`\end{`, without a scan).
        ///
        /// Pairing is a whole-buffer question (a per-name stack from the
        /// top), so the pairs are scanned once per buffer change and cached
        /// (`pairCache`); caret moves are lookups. Edits since the scan are
        /// logged and the cached pairs mapped across them, so the highlight
        /// stays put while typing; a pair an edit touched is not shown. Above
        /// `pairScanOffMainUTF16` the rescan runs off the main thread (it was
        /// a 70 ms lex per caret move and per keystroke at 3 MB) and the
        /// highlight refreshes when it lands.
        func environmentPair(at caret: Int, in tv: NSTextView) -> EditorNavigation.EnvironmentPair? {
            let table = syntax.highlighter
            guard let storage = tv.textStorage, table.length == storage.length, caret <= table.length else { return nil }
            let line = table.lineRange(table.line(at: caret))
            let lineText = storage.mutableString.substring(with: line) // not `storage.string`: a copy of the whole buffer
            guard lineText.contains("\\begin{") || lineText.contains("\\end{") || lineText.contains("\\begin {") || lineText.contains("\\end {") else { return nil }
            if pairCache?.edits.isEmpty != true {
                if storage.length <= Self.pairScanOffMainUTF16 {
                    // The storage's string (UTF-16, copied out in one `getCharacters`).
                    // Not `mutableString`: the scan's per-argument substrings through
                    // that proxy cost twice as much (125 vs 66 ms at 3 MB, debug).
                    environmentPairScansOnMain += 1
                    pairCache = EnvironmentPairCache(pairs: EditorNavigation.environmentPairs(in: storage.string as NSString))
                } else {
                    scanEnvironmentPairsOffMain(tv)
                }
            }
            return pairCache?.pair(at: caret)
        }

        /// Environment pairs as of a scan, and the character edits since then
        /// (pre-edit range, replacement length; oldest first).
        struct EnvironmentPairCache {
            var pairs: [EditorNavigation.EnvironmentPair]
            var edits: [(range: NSRange, length: Int)] = []
            /// More edits than this between scans: drop the cache instead.
            static let maxEdits = 64

            /// The pair whose `\begin` or `\end` holds `caret` (now), mapped
            /// across the edits; nil when an edit touched either span.
            func pair(at caret: Int) -> EditorNavigation.EnvironmentPair? {
                var p = caret
                for e in edits.reversed() { // back to the scan's offsets
                    if p < e.range.location { continue }
                    if p >= e.range.location + e.length { p += e.range.length - e.length; continue }
                    return nil // inside text typed since the scan
                }
                guard let old = pairs.first(where: { pair in
                    NSLocationInRange(p, pair.begin) || p == NSMaxRange(pair.begin)
                        || (pair.end.map { NSLocationInRange(p, $0) || p == NSMaxRange($0) } ?? false)
                }) else { return nil }
                guard let begin = forward(old.begin) else { return nil }
                guard let end = old.end else { return EditorNavigation.EnvironmentPair(name: old.name, begin: begin, end: nil) }
                guard let newEnd = forward(end) else { return nil }
                return EditorNavigation.EnvironmentPair(name: old.name, begin: begin, end: newEnd)
            }

            /// `r` (scan offsets) after the edits, or nil when one overlapped it.
            private func forward(_ r: NSRange) -> NSRange? {
                var r = r
                for e in edits {
                    if NSMaxRange(r) <= e.range.location { continue }
                    if r.location >= NSMaxRange(e.range) { r.location += e.length - e.range.length; continue }
                    return nil
                }
                return r
            }
        }

        private(set) var pairCache: EnvironmentPairCache?
        /// Edits since the running off-main scan's snapshot; nil when none runs
        /// (or too many came to map across).
        private var pairScanEdits: [(range: NSRange, length: Int)]?
        private var pairScanRunning = false
        /// Whole-buffer pair scans on the main thread (tests: none above the threshold).
        private(set) var environmentPairScansOnMain = 0
        /// Above this many UTF-16 units the pair scan runs off the main thread.
        static let pairScanOffMainUTF16 = 100_000

        /// Every character edit (`SyntaxPainter.onCharacterEdit`, inside
        /// `processEditing`): log it for the cache and a running scan.
        func environmentPairsEdited(_ range: NSRange, replacementLength: Int) {
            lexHazardsEdited(range, replacementLength: replacementLength)
            if pairCache != nil {
                if pairCache!.edits.count >= EnvironmentPairCache.maxEdits { pairCache = nil } else { pairCache!.edits.append((range, replacementLength)) }
            }
            if pairScanEdits != nil {
                if pairScanEdits!.count >= EnvironmentPairCache.maxEdits { pairScanEdits = nil } else { pairScanEdits!.append((range, replacementLength)) }
            }
        }

        /// One scan at a time; when it lands the cache takes it (with the
        /// edits that came meanwhile, so the next lookup asks for another)
        /// and the highlight is recomputed.
        private func scanEnvironmentPairsOffMain(_ tv: NSTextView) {
            guard !pairScanRunning else { return }
            pairScanRunning = true
            pairScanEdits = []
            let text = tv.string // an immutable copy for the other thread
            DispatchQueue.global(qos: .userInitiated).async { [weak self] in
                let pairs = EditorNavigation.environmentPairs(in: text as NSString)
                DispatchQueue.main.async {
                    MainActor.assumeIsolated {
                        guard let self else { return }
                        self.pairScanRunning = false
                        guard let edits = self.pairScanEdits else { return }
                        self.pairScanEdits = nil
                        self.pairCache = EnvironmentPairCache(pairs: pairs, edits: edits)
                        if let tv = self.textView { self.refreshBraceHighlight(tv) }
                    }
                }
            }
        }

        /// ", matches line L column C" for the delimiter partner farthest from the caret.
        func matchSuffix(in tv: NSTextView) -> String {
            guard let h = braceHighlight else { return "" }
            let caret = tv.selectedRange().location
            let adjacentToClose = NSLocationInRange(caret, h.close) || NSMaxRange(h.close) == caret // inside `\end{…}` counts too
            let partner = adjacentToClose ? h.open : h.close
            guard let lc = SourceEditorView.lineColumn(text: currentText(of: tv), utf16: partner.location) else { return "" }
            return ", matches line \(lc.line) column \(lc.column)"
        }

        /// A closer was typed (or typed over): say where its opener is.
        private func announceMatch(in tv: NSTextView) {
            refreshBraceHighlight(tv)
            let suffix = matchSuffix(in: tv)
            guard !suffix.isEmpty else { return }
            let message = String(suffix.dropFirst(2)) // "matches line L column C"
            announcements.append(message)
            if announcements.count > 64 { announcements.removeFirst(announcements.count - 64) }
            announce(message)
        }

        // MARK: input method composition

        /// `setMarkedText` posts no text change, only selection changes. The
        /// caret the model hears is the composition start — a position of the
        /// text it holds — nothing is announced, and the completion list (whose
        /// key path re-scans after every keystroke) is closed with its pending
        /// scan cancelled at the head of the next run-loop turn, i.e. after the
        /// keystroke that started the step has enqueued that scan.
        private func compositionStep(_ tv: NSTextView) {
            compositionSteps += 1
            commitFromComposition = true
            lastUserEditNs = MonotonicClock.nowNs() // composing is typing for the navigation guard
            let start = tv.markedRange().location
            if start != NSNotFound {
                parent.onCaretChange(start)
                parent.onSelectionChange(NSRange(location: start, length: 0))
            }
            guard let completing = tv as? CompletingTextView else { return }
            TypingBench.nextRunLoopTurn { [weak completing] in
                guard let completing, completing.hasMarkedText() else { return }
                completing.scheduler.cancel()
                completing.close(.textChanged)
            }
        }

        // MARK: announcements

        /// The native text last exchanged with the view when it still matches
        /// the storage length, else a fresh native copy (never the lazy bridge).
        func currentText(of tv: NSTextView) -> String {
            if let length = tv.textStorage?.length, lastKnownText.utf16.count == length { return lastKnownText }
            return SourceEditorView.nativeText(of: tv)
        }

        func announceNow(text: String, range: NSRange, prefix: String, suffix: String = "") {
            guard let message = SourceEditorView.boundedSelectionAnnouncement(text: text, range: range) else { return }
            announcements.append(prefix + message + suffix)
            if announcements.count > 64 { announcements.removeFirst(announcements.count - 64) }
            announce(prefix + message + suffix)
        }

        private func post(_ message: String) {
            guard let tv = textView else { return }
            NSAccessibility.post(element: tv, notification: .announcementRequested,
                                 userInfo: [.announcement: message, .priority: NSAccessibilityPriorityLevel.low.rawValue])
        }
    }
}
