import AppKit
import Combine
import Observation
import FlashTeXProtocol

/// State for the editor/preview shell. The engine (`flashtex-host`, through
/// `EngineV3Session`) typesets; nothing here compiles LaTeX itself.
/// `@Observable`: SwiftUI tracks the properties each view actually reads, so a
/// keystroke (documents/editorRevision) re-evaluates the editor pane and the
/// footer, and a compile result the preview — not the whole window.
@MainActor
@Observable
final class ShellModel {
    struct Selection: Equatable {
        var path: String
        var nsRange: NSRange
        var token = 0 // bump so the same range re-applies
        /// A command whose purpose is the selection (Select Environment).
        /// Every other one is a jump (a diagnostic, an outline row, reverse
        /// sync): `nsRange` is only shown, by a highlight that fades, and
        /// nothing is selected, so the next key inserts instead of replacing.
        var selects = false
        /// The user's own selection put back (a tab, Esc in a sheet). With vim
        /// on it is a caret, not a VISUAL selection that `u` would lowercase (#2718).
        var restores = false
        /// Where a jump leaves the caret; nil: the start of `nsRange`.
        var caret: Int?
        /// The app put the caret there by itself (a restored tab, Esc back
        /// from a sheet): a hidden editor stays hidden. Every other selection
        /// is a jump the user asked for, and shows the text (EditorVisibility.swift).
        var passive = false
        /// Shown while the keyboard stays where it is: arrowing through the
        /// project tree or the outline (`SidebarTree.onBrowse`).
        var keepsKeyboard = false
        /// What the fading highlight shows: where a jump went. The user's
        /// own selection, put back, is news to nobody.
        var highlight: NSRange? { restores ? nil : nsRange }
    }

    var documents: [RuntimeV1.Document] = [] {
        didSet { documentsRevision &+= 1; refreshDocumentMirror(); scheduleUnicodeFontsCheck() }
    }
    /// Advances on every mutation of `documents` — a keystroke, a disk
    /// reload, a project swap — so a reader that derives something from a
    /// document's text (`ProjectDocuments.entryDocumentClass`) can cache by
    /// it. Not observed: it changes per keystroke and no view reads it.
    @ObservationIgnored private(set) var documentsRevision = 0
    var activePath: String = "main.tex" {
        didSet {
            guard activePath != oldValue else { return }
            navigationToken &+= 1; refreshDocumentMirror()
            windows?.tabsChanged()
            if pendingEdit != nil { refuseEditOfHiddenDocument() }
            if engineV3Enabled { engineV3.scheduleCaretMark() }
            projectPackages.caretMoved()
        }
    }
    /// Which open document is which, for the editor's undo history (EditorDocuments.swift).
    @ObservationIgnored var editorDocumentIDs = EditorDocumentIDs()
    @ObservationIgnored let editorLink = EditorLink() // EditorDocuments.swift
    /// The files this window is opening or saving as, off the main thread (FileWork.swift).
    @ObservationIgnored let fileWork = FileWork()
    /// Bumped by every document switch and every `openAndSwitch` request, so a
    /// slow open only switches if nothing navigated after it was requested.
    @ObservationIgnored var navigationToken = 0
    /// The tabs being closed (their edits are saved first): `closeTab`.
    @ObservationIgnored var closingTabs: [String: Task<CloseTabOutcome, Never>] = [:]
    /// Bumped by every `replaceProject` (open, fixture): an asynchronous save
    /// that resumes in a different generation must not touch the new project.
    @ObservationIgnored private(set) var projectGeneration = 0
    /// VoiceOver announcements for the preview (PreviewAnnouncements.swift):
    /// a completed compile, a refused display list, a keyboard page jump.
    @ObservationIgnored let previewAnnouncer = PreviewAnnouncer()
    /// Throttle state of the VoiceOver count announcement (DiagnosticsPanel.swift).
    @ObservationIgnored var diagnosticsAnnouncer = DiagnosticsAnnouncer()
    @ObservationIgnored var diagnosticsAnnouncementFlush: DispatchWorkItem?
    /// Identifies the armed flush timer; a timer whose token is stale does nothing.
    @ObservationIgnored var diagnosticsFlushToken = 0
    /// Count summaries announced (tests and evidence).
    @ObservationIgnored var diagnosticAnnouncements: [String] = []
    var fixtureURL: URL?
    var loadError: String?
    /// A sheet is open on the window: the commands that change text are greyed (TextCommands.swift).
    var sheetIsOpen = false
    /// Palette commands waiting for the palette's own sheet to close (`afterSheet`).
    @ObservationIgnored var waitingForSheet: [@MainActor () -> Void] = []
    var selection: Selection? {
        didSet {
            guard let selection else { editorLink.forgetSelections(); return }
            if !selection.passive { revealEditor(keyboard: !selection.keepsKeyboard) } // EditorVisibility.swift
        }
    }
    var navigationNote: String?
    /// Why the last mode switch (ProjectMode.swift) was not made: shown as an
    /// alert, so a refusal is never silent.
    var modeSwitchFailure: String?
    var darkPreview = EditorPreferences.shared.darkPreviewDefault // EditorPreferences.swift: appearance preference
    /// Openers the editor auto-closes (`{`, `[`, `$`, and `(` for `\(`/`\[`); SourceEditorView.
    var autoClosePairs: Set<Character> = ["{", "[", "$", "("]
    // Workspace chrome (ContentView.swift, mac-ui-redesign): the bottom
    // Problems panel, its severity filter, and the command palette sheet.
    // The panel state is shared with the palette so Next/Previous
    // Occurrence work from there too (DiagnosticsPanel.swift).
    /// Closed until asked for: the status bar's count opens it.
    var problemsVisible = false
    /// This window's sidebar shows the Project tree and the Outline
    /// (`toggleSidebar`): another project's window keeps its own.
    var projectVisible = SidebarSection.project.shownInNewWindow
    var outlineVisible = SidebarSection.outline.shownInNewWindow
    /// The sidebar gave its width to the preview in a narrow window
    /// (WorkspaceSplit.swift); the rail's buttons bring it back (`sidebarForced`).
    var sidebarYielded = false
    var sidebarForced = false
    /// Below the width where editor and preview both fit, the preview
    /// collapses to a toggle instead of being crushed (design-principles §4).
    /// `narrowLayout` mirrors the split's available width; the toggle picks
    /// which column the narrow window shows.
    var narrowLayout = false
    var narrowPreviewShown = false
    /// View > Toggle Preview hid the preview: the editor has its width.
    var previewHidden = false
    /// The window's editor and preview columns (WorkspaceSplitPane), for `revealEditor()`.
    @ObservationIgnored weak var editorColumn: EditorPreviewSplitViewController?
    var problemsSeverityFilter: RuntimeV1.Severity?
    var commandPaletteShown = false
    /// Rename Symbol / Wrap in Environment / Go to Symbol / Go to Line sheets (ShellModel+EditorNavigation.swift).
    var editorNavigation = EditorNavigationState()
    let problemsPanel = DiagnosticsPanelState()
    /// Debounced, background word/document-statistics scan (GH68), read by
    /// the status bar's word count item (DocumentStatistics.swift). Kicked
    /// off by that view itself on appear/edit/document-set change — no
    /// scheduling logic lives here.
    let wordCount = WordCountModel()
    /// Whether this window's engine session runs (`EngineV3Session`; there
    /// is one engine since the old one retired, #1236 S6). On in the app;
    /// under XCTest off until a test turns it on, so a model made for a test
    /// starts no host process (`EngineV3.enabledAtLaunch`).
    var engineV3Enabled = EngineV3.enabledAtLaunch {
        didSet {
            guard engineV3Enabled != oldValue else { return }
            if engineV3Enabled { engineV3.start(model: self) } else { engineV3.stop(); compiledDocuments = [:] }
        }
    }
    @ObservationIgnored let engineV3 = EngineV3Session()
    /// The include tree's unopened files, kept for the lookups (ShellModel+UnopenedTree.swift).
    @ObservationIgnored let unopenedTree = UnopenedTreeCache()
    /// Where the `engine:` line goes each time a document opens (FLASHTEX_LOG;
    /// tests replace it): the label the attribution tools read (old-engine
    /// retirement plan #1236, stage S3r).
    @ObservationIgnored var engineLog: (String) -> Void = { FlashTeXLog.write($0) }
    /// An open is in progress and its manifest is not read yet: the engine
    /// session is not told about the new project until it is.
    @ObservationIgnored var engineChoicePending = false
    /// The document the open path last resolved (EngineChoice.swift).
    @ObservationIgnored var engineChoiceDocument: URL?
    /// The open document was last typeset by the retired previous engine:
    /// the one-time notice over the preview (EngineChoice.swift,
    /// `PreviousEngineNoticeBanner`; dismissed for good).
    var previousEngineNotice = false
    /// There is no TeX to compile with (EngineChoice.swift, `TeXMissingBanner`;
    /// owner ruling RQ20): said over the preview, never replaced by another engine.
    var texMissing: TeXMissing?
    var texMissingDismissed = false
    /// A Classic run stopped on a package that needs XeTeX or LuaTeX
    /// (UnicodeFonts.swift; until the next open). With it, what the
    /// preamble scan found then: once the scan finds something else (the
    /// user deleted the line), the report is dropped.
    @ObservationIgnored var engineHostNeedsUnicode: (document: URL?, need: UnicodeFontsNeed, scanned: UnicodeFontsNeed?)?
    /// The preamble scan for the open document, by `documentsRevision`
    /// (UnicodeFonts.swift), and the pending re-check after an edit.
    @ObservationIgnored var unicodeFontsScan: (revision: Int, entry: String, need: UnicodeFontsNeed?)?
    @ObservationIgnored var unicodeFontsCheck: DispatchWorkItem?
    /// The project files the scan read (by modification date).
    @ObservationIgnored let unicodeFontsFiles = UnicodeFontsFileCache()
    /// Fallback announcements made (tests; VoiceOver hears them as they are posted).
    @ObservationIgnored var engineAnnouncements: [String] = []
    /// Preview debug status (the engine's counters under the pages, EngineV3Preview.swift):
    /// off by default; View > Show Preview Debug Status. Not kept across launches.
    var previewDebugStatus = false
    /// Preview zoom multiplier over the fit-to-width scale (PreviewZoom.swift); persisted.
    var previewZoom: CGFloat = PreviewZoom.load(.standard) {
        didSet { let c = PreviewZoom.clamped(previewZoom); if c != previewZoom { previewZoom = c } else { PreviewZoom.store(c, in: .standard) } }
    }
    /// Fit-to-width scale the preview pane last laid out with (written by the pane; drives Actual Size and the percentage).
    var previewFitScale: CGFloat = 1
    /// Zoom multiplier that fits the tallest page's height to the pane
    /// (PreviewView reports it with the pane geometry; View > Fit Page).
    var previewFitPageZoom: CGFloat = 1
    /// File backing the entry document, if any, and its last saved contents.
    var documentURL: URL? {
        // Engine-v3 instant reopen: the project's stored pages go on screen
        // now, in this run-loop turn, before the editor ingests the text.
        // While an open is choosing its engine (`engineChoicePending`), the
        // open path tells the session itself once the engine is known.
        didSet {
            if engineV3Enabled, !engineChoicePending, documentURL != oldValue, let at = engineV3OpenedAt { engineV3.projectChanged(model: self, openedAt: at) }
            if oldValue == nil, documentURL != nil { dropUntitledDraft() } // UntitledDrafts.swift: the buffer has a file now
            if let documentURL, documentURL != oldValue {
                windows?.noteRecent(documentURL) // File > Open Recent
                caretFollow.documentOpened()
            }
        }
    }
    /// When `replaceProject` began (engine-v3 open → pixels timing).
    @ObservationIgnored var engineV3OpenedAt: UInt64?
    var savedText: String?
    var recoverableBuffer: RecoverableBuffer?

    // Capture review / insertion (contract: "Capture and insertion").
    struct PendingEdit: Equatable {
        var path: String; var nsRange: NSRange; var text: String; var token: Int
        /// The document `path` was when the edit was posted (EditorDocuments.swift;
        /// `ShellModel.pendingEdit` fills it in). The editor applies the edit
        /// to that document only, and only that document gets the result.
        var document: String? = nil
        /// Editor revision `nsRange` was computed for; the editor refuses the
        /// edit if the buffer moved on (an IME commit, a keystroke) before it
        /// could apply it. nil: not bound (bridge-verified edits).
        var revision: Int? = nil
        /// What to give back when a capture insertion is refused.
        var captureRefund: CaptureRefund? = nil
        /// When non-empty, these replacements (original-text coordinates) are
        /// applied last-first as one undo group instead of `nsRange`/`text`.
        /// Change Environment uses the two name spans so the body is not rewritten.
        var groupedEdits: [EditorKeyHandling.LineEdit] = []
        /// UTF-16 offset (post-edit coordinates) of a closing delimiter the
        /// edit itself placed right after the caret — `\textbf{|}` — which the
        /// editor then tracks like an auto-inserted closer so typing `}` steps
        /// over it (SourceEditorView.applyPendingEdit → pendingClosers).
        var trackedCloser: Int? = nil
        /// A collapsed caret here (post-edit UTF-16) instead of selecting
        /// what the edit wrote: Rename Symbol's one edit spans its first to
        /// its last occurrence, and selecting that left thousands of
        /// characters selected (VISUAL in vim, #2726).
        var caretAfter: Int? = nil
        /// Undo selects again what was selected when the edit was applied
        /// (the Wrap commands act on a selection); else it leaves a caret.
        var undoRestoresSelection = false
        /// The Edit menu's undo title ("Undo Edit Table"); nil keeps the
        /// default ("Change Environment" for grouped edits, else "Edit").
        var actionName: String? = nil
        /// The name of a capture's insertion, which VoiceOver is told of too.
        static let insertCapture = "Insert Capture"
    }
    struct CaptureRefund: Equatable { var proposal: RuntimeV1.CaptureProposal; var anchorBefore: InsertionAnchor }
    var caretUTF16: Int = 0 {
        didSet {
            guard caretUTF16 != oldValue else { return }
            caretFollow.noteCaretMove() // CaretFollow.swift: re-arms across a line/page boundary
            if engineV3Enabled { engineV3.scheduleCaretMark() } // the caret on the v3 page, outside SwiftUI (EngineV3CaretMark.swift)
            if engineV3Enabled { engineV3.recheckHeldProblems() } // leaving a half-typed \begin{…} shows its problems (EngineV3ProblemHold.swift)
            projectPackages.caretMoved() // ProjectPackages.swift: leaving a half-typed \usepackage{…} shows its sheet
        }
    }
    /// Debounced "the preview follows what you are editing" (CaretFollow.swift).
    /// Triggers: `updateActiveText` (edit), a result or v2 frame landing
    /// (recompile), a caret move, and ⌘⇧J (explicit).
    @ObservationIgnored let caretFollow = CaretFollowController()
    var anchor: InsertionAnchor?
    var proposals: [RuntimeV1.CaptureProposal] = []
    var reviewing: RuntimeV1.CaptureProposal?
    var pendingEdit: PendingEdit? {
        didSet {
            guard let edit = pendingEdit else { return }
            if let old = oldValue, old.token != edit.token, editorLink.editor?.appliedEditToken != old.token {
                // The editor never saw it. Next turn: the refusal can post an edit itself.
                DispatchQueue.main.async { [weak self] in self?.editRefused(old, reason: "another edit was made before it was applied") }
            }
            if edit.document == nil, let id = openDocumentID(edit.path) { pendingEdit?.document = id }
            if edit.showsEditor { revealEditor() } // EditorVisibility.swift
        }
    }
    /// Tokens only ever grow: the editor remembers the last token it consumed,
    /// so a token that restarted at 1 after `pendingEdit` was cleared (an
    /// applied or refused edit) would never be applied.
    @ObservationIgnored private var editTokens = 0
    func nextEditToken() -> Int { editTokens += 1; return editTokens }
    var captureNote: String? { didSet { captureNoteSerial &+= 1 } }
    @ObservationIgnored private(set) var captureNoteSerial = 0
    /// The save confirmation last shown in `captureNote` (file, exact text,
    /// when), so a disk-status probe that fails right after a save that landed
    /// does not replace it with "Could not check … on disk" (#831; set through
    /// `noteSaveConfirmation`, consulted by `noteProbeFailure`, DocumentFiles.swift).
    @ObservationIgnored var lastSaveConfirmation: (url: URL, note: String, at: Date)?
    /// A watcher event was dropped because a save's reply was still
    /// outstanding after the watcher's single retry; the late reply consumes
    /// it with one more `watcherFired` (#831; DocumentWatcher.swift).
    @ObservationIgnored var pendingWatcherRecheck = false
    /// Background disk probes sent by `refreshDiskStatus`, and the last one's
    /// number and applied state: a burst of requests is answered by one probe.
    @ObservationIgnored var diskProbesStarted = 0
    @ObservationIgnored var lastDiskProbe: (number: Int, state: ProjectFilesV1.DiskState?)?
    var appliedCaptureIDs: Set<String> = []
    /// Past proposal decisions with outcomes (ReviewHistory.swift); persisted
    /// under Application Support (`FLASHTEX_REVIEW_HISTORY_DIR` overrides, `off` = memory only).
    @ObservationIgnored lazy var reviewHistory = ReviewHistoryRecorder(projectId: projectId)
    var nextAnchorNumber = 1
    /// UTF-16 length of the editor selection starting at `caretUTF16` (0 = caret only).
    var caretLengthUTF16: Int = 0
    // Capture bridge (contract: transfer-v1). See ShellModel+Bridge.swift.
    var bridgeStatus: String = "no bridge attached" { didSet { FlashTeXLog.write("bridge: " + bridgeStatus) } }
    var bridgeCaptures: [BridgeSession.Capture] = []
    var bridgeDestination: TransferV1.Anchor?
    private(set) var bridge: BridgeSession?
    /// The document each destination was pinned in, by destination ID, and
    /// the path the bridge process knows it by (`followBridgePin`).
    @ObservationIgnored var bridgePins: [String: (document: String, path: String)] = [:]
    /// `attachBridge` has started an attach that has not finished yet (the
    /// session is made in a task): `prepareCaptureInbox` starts no second one.
    @ObservationIgnored var bridgeAttachPending = false
    /// The edit-ledger helper this attach runs, and the store it used for each
    /// of the project's files (`openBridgeLedger`).
    @ObservationIgnored var bridgeLedgerLaunch: LedgerLaunch?
    @ObservationIgnored var bridgeLedgerStores: [String: URL] = [:]
    /// The ledger store of an unsaved document, by its ID: nothing on disk
    /// names one, and a capture kept in it is found there when the bridge is
    /// attached again.
    @ObservationIgnored var bridgeUnsavedStore: (document: String, store: URL)?
    /// The folder of the last bridge's stores, for a rename while none is attached.
    @ObservationIgnored var bridgeStoreRoot: URL?
    /// Stores still following a renamed file (`BridgeLedgerMoves.swift`); no ledger is opened before they have.
    @ObservationIgnored var bridgeLedgerMoves: Task<Void, Never>?
    /// Deadline for each `capture_status` during restart reconciliation.
    var bridgeStatusTimeout: TimeInterval = 15

    // MARK: change-only mirrors for the window toolbar (ContentView.WorkspaceToolbar)
    //
    // The toolbar's body read `displayedDiagnostics` directly, so every
    // compile re-evaluated the toolbar content and re-laid out the NSToolbar
    // with the whole window (typing-bench sample, 2026-09-13: the toolbar
    // preference update and NSToolbarItemViewer layout were ~20% of a
    // saturated main thread while typing; app code < 2%). These mirrors are
    // assigned only when their value changes, so observation fires for the
    // toolbar exactly when something it shows changes.
    private(set) var toolbarProblemCount = 0
    /// Page under the top of the preview viewport, reported by the pane
    /// (`PreviewAnchorKeeper`). The page readout in the preview HUD reads this.
    var previewVisiblePage = 1
    /// The status bar's page count as a field to go to a page (PreviewGoToPage.swift).
    let pageField = PreviewPageField()
    /// Pages the preview shows (`EngineV3Session.pageCount`). The HUD's
    /// "N / M" readout and the pane's accessibility value both count these.
    var previewPageCount: Int { engineV3.pageCount }
    /// `!documents.isEmpty`, change-only: File > Print Source… must not read
    /// `documents` from the App scene (a keystroke reassigns the array).
    private(set) var toolbarHasDocument = false
    /// `documents.count`, change-only: the word-count item names "this
    /// document" or "N open documents" and rescans when a document opens or
    /// closes, without reading `documents` (a keystroke reassigns it).
    private(set) var documentCount = 0
    /// `project.entryPath`, change-only, for File > Rename… and Move To…'s enabled state:
    /// `entryPath` reads `documents`, so the App scene (every menu) was
    /// re-evaluated on every keystroke (P5-KEYSTROKE-MAIN).
    private(set) var menuEntryPath = "main.tex"
    /// `engineV3Problems` for the Problems panel, assigned only when its rows
    /// look different (`ProblemsModel.look`): each key's compile moves the
    /// rows' offsets, and making the visible rows again for that held the
    /// next key for 37 ms. Rows that do change are shown once the typing
    /// pauses (`problemsListQuiet`), and at most every `problemsListInterval`
    /// (the last change always follows). The panel's actions find their rows
    /// in `displayedDiagnostics` again by identity (`goToOccurrence`, `DiagnosticHelpFixSlot`).
    private(set) var problems: ProblemsModel = .empty
    /// The panel's rows (`problems.diagnostics`).
    var problemsList: [RuntimeV1.Diagnostic] { problems.diagnostics }
    /// The rows' line labels, over `compiledDocuments` as of `problems`
    /// (`ProblemsModel.lines(over:)`): read by every row, so it changes only
    /// with the list, not at every reply.
    private(set) var problemsLines = EditorDiagnostics.Lines.none { didSet { problemsRevision &+= 1 } }
    /// Bumped with `problemsLines` (and so with `problems`): the panel's table reloads its visible rows.
    private(set) var problemsRevision = 0
    @ObservationIgnored private var problemsListAt: UInt64 = 0
    @ObservationIgnored private var problemsListPending = false
    static let problemsListInterval: Double = 0.5
    static let problemsListQuiet: Double = 0.3
    /// Nanoseconds since the last key (or other edit) in the editor.
    var sinceLastEditNs: UInt64 { MonotonicClock.nowNs() &- engineV3.problemHold.lastEditNs }

    /// The list shows the latest rows now, not at its next turn: an action on
    /// a row is about to use them. Each group stays on the occurrence it
    /// showed, which another compile may have numbered differently.
    func showLatestProblems() {
        let latest = engineV3Problems
        guard problems.look !== latest.look else { return }
        problemsPanel.carryOccurrences(from: problems, to: latest)
        problemsLines = latest.lines(over: problemTexts)
        problems = latest
    }

    private func publishProblemsList() {
        let now = MonotonicClock.nowNs(), interval = UInt64(Self.problemsListInterval * 1e9)
        let latest = engineV3Problems
        guard problems.look !== latest.look else { return }
        // Not while keys come; then at once after a quiet spell, and when the list empties or fills.
        let sinceList = now &- problemsListAt, sinceEdit = sinceLastEditNs, quiet = UInt64(Self.problemsListQuiet * 1e9)
        let listWait = sinceList >= interval || problems.diagnostics.isEmpty || latest.diagnostics.isEmpty ? 0 : interval - sinceList
        let wait = max(listWait, sinceEdit >= quiet ? 0 : quiet - sinceEdit)
        if wait == 0 {
            problemsListAt = now
            showLatestProblems()
            return
        }
        guard !problemsListPending else { return }
        problemsListPending = true
        let timer = Timer(timeInterval: Double(wait) / 1e9, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.problemsListPending = false
                self.publishProblemsList()
            }
        }
        RunLoop.main.add(timer, forMode: .common)
    }
    /// The last compile's status (`engineV3ResultStatus`), change-only, for the Problems panel header.
    private(set) var resultStatus: RuntimeV1.Status?
    /// Throttled mirror the status bar / preview header / tab bar read (ShellChrome.swift).
    let chrome = ShellChrome()
    @ObservationIgnored let statusSpeech = StatusSpeech() // VoiceOverSpeech.swift
    @ObservationIgnored private var chromeRefreshPending = false

    /// Refreshes the chrome mirror from the current state and re-arms the
    /// tracking: the first later change to anything the refresh read
    /// schedules the next refresh one `ShellChrome.interval` later.
    private func refreshChrome() {
        var again = false
        withObservationTracking {
            again = MainThreadProbe.time("chrome.refresh") { chrome.refresh(from: self, offMain: true) }
        } onChange: { [weak self] in
            // Observation calls this at the mutation (main actor: every writer is).
            MainActor.assumeIsolated { self?.scheduleChromeRefresh() }
        }
        if again { scheduleChromeRefresh() }
        statusSpeech.show(note: navigationNote, captureNote: captureNote)
        if chrome.onClosurePublished == nil {
            chrome.onClosurePublished = { [weak self] in self?.keepUnopenedTreeWarm() }
        }
        keepUnopenedTreeWarm() // a closure made in this refresh (ShellModel+UnopenedTree.swift)
    }

    private func scheduleChromeRefresh() {
        guard !chromeRefreshPending else { return }
        chromeRefreshPending = true
        // A run-loop timer, not the main dispatch queue: AppKit drains that
        // queue late under typing (TypingBench.nextRunLoopTurn).
        let timer = Timer(timeInterval: ShellChrome.interval, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.chromeRefreshPending = false
                self.refreshChrome()
            }
        }
        RunLoop.main.add(timer, forMode: .common)
    }

    /// Applies pending chrome changes now (tests, and the bench's paint point).
    func flushChrome() { chromeRefreshPending = false; chrome.settleNext = true; refreshChrome() }

    private func refreshDocumentMirror() {
        let has = !documents.isEmpty
        if toolbarHasDocument != has { toolbarHasDocument = has }
        if documentCount != documents.count { documentCount = documents.count; windows?.tabsChanged() }
        let entry = documents.first?.path ?? activePath // ProjectDocuments.entryPath
        if menuEntryPath != entry { menuEntryPath = entry }
    }

    private func refreshToolbarMirrors() {
        let diagnostics = displayedDiagnostics
        if toolbarProblemCount != diagnostics.count { toolbarProblemCount = diagnostics.count }
        publishProblemsList()
        // A compile that failed (no pages) keeps the last pages (the Problems line, gap B8).
        if resultStatus != engineV3ResultStatus { resultStatus = engineV3ResultStatus }
        refreshDocumentMirror()
    }
    let nearbyInbox = NearbyInbox() // captures from paired companions (ShellModel+Nearby.swift)
    let captureInbox = CaptureInbox() // Captures inspector rows (CaptureInbox.swift)
    var captureInboxVisible = ProcessInfo.processInfo.environment["FLASHTEX_SHOW_CAPTURES"] == "1" // View > Captures (⌘⇧I)
    /// The window's log lines (`log`), newest last; at most 200.
    var workerLog: [String] = []
    /// Project-index completion vocabulary (labels/citations/commands) bound to
    /// the editor revision it was fetched for (Completion.swift).
    var completionMetadata: Completion.Metadata?
    /// Text each document had when the engine's last completed compile read
    /// it (EngineV3Session, at DONE), so diagnostics' byte offsets can be
    /// rebased (or refused) after edits.
    private(set) var compiledDocuments: [String: String] = [:] {
        // The Problems rows take the texts with the list (`publishProblemsList`),
        // and here when the set of documents changes (texts set after the rows,
        // a document opened): not at each reply while typing.
        didSet {
            // (The labels also hold the unopened files' texts, ProblemsModel.unopenedTexts.)
            if compiledDocuments.isEmpty { problemsHeld = false }
            let texts = problemTexts
            if Set(problemsLines.texts.keys) != Set(texts.keys).union(problems.unopenedTexts.keys) {
                if problems.look === engineV3Problems.look { problems = engineV3Problems } // (the offsets nearest to `texts`)
                problemsLines = problems.lines(over: texts)
            }
        }
    }

    /// A newer compile's Problems are held back (EngineV3ProblemHold.swift):
    /// the shown ones are an earlier compile's, in its texts.
    private var problemsHeld = false
    /// The texts the shown Problems' byte offsets refer to.
    var problemTexts: [String: String] { problemsHeld ? engineV3Problems.texts : compiledDocuments }

    /// The engine's diagnostics of its last completed compile.
    var displayedDiagnostics: [RuntimeV1.Diagnostic] { engineV3Diagnostics }
    /// The engine-v3 preview's last completed compile's TeX errors and
    /// warnings (EngineV3Session: `DIAGNOSTIC` messages; diag-v1 later),
    /// shown in the Problems panel and the status bar while the flag is on.
    /// The last compile's outcome, set with its rows: `.failed` when TeX
    /// stopped or produced no pages (the previous ones are kept), `.ok` when
    /// it went through, nil while there is no result (`compileSummary`).
    var engineV3ResultStatus: RuntimeV1.Status? {
        didSet { if engineV3ResultStatus != oldValue { refreshToolbarMirrors() } }
    }
    /// The rows with their groups and counts, made where the rows are made
    /// (off the main thread for a long document: EngineV3Problems.swift)
    /// and published here as one assignment (`publishEngineV3Problems`).
    private(set) var engineV3Problems: ProblemsModel = .empty
    var engineV3Diagnostics: [RuntimeV1.Diagnostic] {
        get { engineV3Problems.diagnostics }
        // (tests, and the session's reset: a model made here)
        set {
            guard newValue != engineV3Problems.diagnostics else { return }
            publishEngineV3Problems(ProblemsModel(diagnostics: newValue, texts: compiledDocuments, documentOrder: chrome.listing.map(\.path)))
        }
    }

    /// Shows `made` (EngineV3Session's DONE and tools): nothing when it is
    /// the model already shown, which the pipeline returns for the same rows.
    func publishEngineV3Problems(_ made: ProblemsModel) {
        guard made !== engineV3Problems else { return }
        engineV3Problems = made
        engineV3MarksRevision &+= 1
        refreshToolbarMirrors()
    }

    /// The editor's texts by path (the first document of a path).
    var documentTexts: [String: String] {
        Dictionary(documents.map { ($0.path, $0.text) }, uniquingKeysWith: { a, _ in a })
    }
    /// Bumped when the v3 rows or their compiled texts change: the editor
    /// marks' memo key under engine v3 (there is no old-engine result id).
    /// Observed: a memo hit reads only this, so a view that drew the marks
    /// must be invalidated when a DONE brings new rows or a new baseline.
    private(set) var engineV3MarksRevision = 0
    /// The editor revision of the texts the last v3 compile read, or nil
    /// when the editor no longer has them (set at DONE).
    private(set) var engineV3CompiledEditorRevision: Int?
    /// The revision a diagnostic's mechanical fix was computed against:
    /// "Fix…" and Tab apply it only while the editor is at that revision.
    /// (Never while a newer compile's rows are held: the shown ones are older.)
    var fixCompiledRevision: Int? { problemsHeld ? nil : engineV3CompiledEditorRevision }

    /// The text the rows' byte offsets in `path` are in. Not
    /// `compiledDocuments`, which a DONE replaces before a long document's
    /// rows are made: until then the rows are still an earlier compile's.
    func problemsText(for path: String) -> String? { engineV3Problems.text(of: path) ?? compiledDocuments[path] }

    /// Whether the rows' offsets in `path` are in the text the editor's
    /// revision was compiled from (`fixCompiledRevision`): false between a
    /// DONE and its rows, when an earlier compile's fix would edit the wrong
    /// bytes. Read only once a fix is otherwise at hand: it compares the texts.
    func problemsAreOfCompiledText(in path: String) -> Bool {
        guard let compiled = compiledDocuments[path], let rows = engineV3Problems.text(of: path) else { return true }
        return rows.sameBytes(as: compiled)
    }

    /// What the editor marks (underlines, gutter, Error Lens, ⌘⇧]/[) are built
    /// from: the host's rows of the last completed compile as one result, with
    /// `compiledDocuments` (set at its DONE) as the texts they rebase from.
    var markSource: (result: RuntimeV1.CompileResult, id: String?)? {
        let problems = engineV3Problems
        return (RuntimeV1.CompileResult(projectId: "engine-v3", revision: engineV3MarksRevision, status: problems.hasErrors ? .recovered : .ok,
                                        pages: [], diagnostics: problems.diagnostics, pdfPath: nil), nil)
    }

    /// Settings > Compile > Auto-compile after edits: whether edits go to
    /// the host as they are typed; turning it back on sends what was typed
    /// meanwhile.
    var autoCompile = true {
        didSet { if autoCompile, !oldValue, engineV3Enabled { engineV3.textChanged(model: self) } }
    }
    /// Settings > Compile > Stop at the first error (EngineV3ErrorPolicy):
    /// off (the default) is best effort, nonstopmode with the errors TeX
    /// recovers from shown as warnings; on is `-halt-on-error`. Kept in the
    /// engine-v3 defaults (a test suite of its own under XCTest).
    var strictTeXErrors = EngineV3ErrorPolicy.storedMode == .strict {
        didSet {
            guard strictTeXErrors != oldValue else { return }
            EngineV3.defaults.set(strictTeXErrors, forKey: EngineV3ErrorPolicy.strictKey)
            engineV3.errorMode = strictTeXErrors ? .strict : .bestEffort
            if engineV3Enabled { engineV3.compile(model: self, reason: "error mode") }
        }
    }
    @ObservationIgnored private var autosaveWork: DispatchWorkItem?
    /// Quit's Don't Save answered for this window (`holdAutosaveForQuit`).
    @ObservationIgnored private var autosaveHeldForQuit = false
    /// Whether an autosave pass is armed (a timer, or a deferral's retry).
    var autosavePending: Bool { autosaveWork != nil }
    /// This model's `autosaveInterval` / `autosaveSuppressedUnderTest` (a
    /// test runs the live timer, or the synchronous 0 path, through these).
    @ObservationIgnored var autosaveDelay: TimeInterval = ShellModel.autosaveInterval
    @ObservationIgnored var autosaveSuppressed: Bool = ShellModel.autosaveSuppressedUnderTest
    /// Typing without a pause never lets the autosave run. The first edit after
    /// a pass arms this copy of the unsaved text, for after a crash, and later
    /// edits leave it alone: at most this many seconds of typing have no copy.
    @ObservationIgnored private var typingCopyWork: DispatchWorkItem?
    @ObservationIgnored var typingCopyDelay: TimeInterval = 10
    /// How soon a pass deferred to an unanswered save tries again
    /// (`performAutosave`): at least this, whatever `autosaveDelay` is.
    @ObservationIgnored var autosaveRetryDelay: TimeInterval = 0.25
    /// When autosave first deferred to an unanswered save, and when it last
    /// did (`performAutosave`), on the monotonic clock (`systemUptime`).
    @ObservationIgnored private var autosaveDeferral: (since: TimeInterval, last: TimeInterval)?
    /// Asynchronous (helper-routed) saves per document path — autosave and
    /// Command-S alike — that have not answered yet (`enqueueSave`).
    @ObservationIgnored private var savesInFlight: [String: (id: Int, task: Task<Void, Never>)] = [:]
    @ObservationIgnored private var saveSequence = 0
    /// Quiet time after the last edit before autosave writes to disk
    /// (`EditorPreferences.autosave`, owner: "autosave should be on by
    /// default"). `FLASHTEX_AUTOSAVE_MS` overrides; 0 makes it synchronous.
    static let autosaveInterval: TimeInterval = {
        if let s = ProcessInfo.processInfo.environment["FLASHTEX_AUTOSAVE_MS"], let ms = Double(s) { return max(0, ms) / 1000 }
        return 2
    }()
    /// True under XCTest with no explicit override: a live several-second
    /// background timer could fire mid-test and write a file a *different*
    /// test is asserting about (same reasoning as `PreviewHUD.lingerSuppressed`
    /// and `ThinSplitViewController.autosaveEnabled`). `scheduleAutosave`
    /// still records the pending save; a test exercises it deterministically
    /// through `flushPendingAutosave()` instead of waiting out real time.
    static let autosaveSuppressedUnderTest: Bool = {
        guard ProcessInfo.processInfo.environment["FLASHTEX_AUTOSAVE_MS"] == nil else { return false }
        return runningUnderXCTest
    }()
    /// True under XCTest. Xcode sets one of the two variables; `swift test`
    /// sets neither (its `xctest` runner only loads the bundle), so the
    /// XCTest class is asked for too, as `ThinSplitViewController.autosaveEnabled`
    /// does. Without it every autosave timer ran live under `swift test`: a
    /// deferred pass retried on its own after 2 s and restarted the helper
    /// under the very save a test was waiting for.
    nonisolated static let runningUnderXCTest = ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil
        || ProcessInfo.processInfo.environment["XCTestSessionIdentifier"] != nil
        || NSClassFromString("XCTestCase") != nil
    /// Revision the editor buffer corresponds to. Bumps on every edit so the
    /// UI can say when the preview's source ranges no longer match the buffer.
    private(set) var editorRevision = 1

    /// Project ID the bridge and the review history use. It was the old
    /// engine's compile project id, which was always `demo`; it stays that
    /// constant, so captures and destination pins already stored under it
    /// keep matching (app-parity row E2, ruled the same on both routes,
    /// DESIGN.md §13 2026-10-21). Bridge IDs must be 1–128 `[A-Za-z0-9_-]`.
    var projectId: String { "demo" }

    func setBridge(_ session: BridgeSession?) {
        bridge?.terminate()
        bridge = session
        bridgeDestination = nil
        bridgePins = [:]
        bridgeCaptures = session?.captures ?? []
        bridgeStatus = session?.status ?? "no bridge attached"
    }

    /// Restart reconciliation may need the editor revision to pass a revision
    /// the bridge already confirmed; revisions only ever advance.
    func advanceEditorRevision(atLeast revision: Int) {
        guard revision > editorRevision else { return }
        editorRevision = revision
    }

    var activeText: String {
        get { documents.first { $0.path == activePath }?.text ?? "" }
    }

    /// The entry document's buffer (the text of `documentURL`), whichever tab
    /// is active: what saves, discards and snapshots of the entry file use.
    var entryText: String { documents.first { $0.path == project.entryPath }?.text ?? activeText }

    /// Diagnostic underlines for the active document, rebased across edits or
    /// dropped (see `EditorDiagnostics`).
    var editorMarks: [EditorDiagnostics.Mark] { editorMarkReport.marks }

    /// Marks plus the diagnostics withheld after an edit; `staleNote` is
    /// shown in the footer. Memoized: ContentView reads this on every body
    /// evaluation and the rebase compares the compiled and current texts.
    var editorMarkReport: EditorDiagnostics.Report {
        projectPackages.withholding(unheldMarkReport) // ProjectPackages.swift: a half-typed package name is not underlined yet
    }

    private var unheldMarkReport: EditorDiagnostics.Report {
        let key = EditorMarksKey(resultRevision: engineV3MarksRevision, editorRevision: editorRevision, path: activePath)
        if let cached = editorMarksCache, cached.key == key { return cached.report }
        let report = diagnosticReport(for: activePath, currentText: activeText)
        editorMarksCache = (key, report)
        return report
    }
    private struct EditorMarksKey: Equatable {
        var resultRevision: Int; var editorRevision: Int; var path: String
    }

    /// The report for `path` (any open document): what `editorMarkReport`
    /// memoizes for the active document and what diagnostic navigation reads
    /// for the others. The host's rows of the last completed compile, rebased
    /// from the texts that compile read (set at DONE); a failed compile still
    /// reports its rows, so there is nothing to carry over.
    func diagnosticReport(for path: String, currentText: String) -> EditorDiagnostics.Report {
        guard let source = markSource else { return .empty }
        // What of the rows a report for `path` reads, once per result and
        // path: at each key only that is rebased, not every row of the
        // result (a long book's thousands: lane app-stall, 2026-12-12).
        let plan: EditorDiagnostics.PathPlan
        if let c = markPlanCache, c.revision == engineV3MarksRevision, c.path == path { plan = c.plan } else {
            plan = EditorDiagnostics.plan(for: source.result, path: path)
            markPlanCache = (engineV3MarksRevision, path, plan)
        }
        return EditorDiagnostics.report(for: source.result, resultID: source.id, path: path,
                                        compiledText: problemsText(for: path), currentText: currentText, plan: plan)
    }
    @ObservationIgnored private var markPlanCache: (revision: Int, path: String, plan: EditorDiagnostics.PathPlan)?
    @ObservationIgnored private var editorMarksCache: (key: EditorMarksKey, report: EditorDiagnostics.Report)?
    /// Identity of the mark last reached by ⌘⇧]/⌘⇧[, so marks sharing a
    /// start offset are each visited once (Navigation.swift).
    @ObservationIgnored var currentDiagnosticID: String?

    /// A reviewed quick fix being previewed (sheet); nil when none.
    var quickFix: EditorDiagnostics.QuickFix.Preview?
    var quickFixIndex: Int?

    /// "Fix…" on a diagnostics row: prepare the diagnostic's mechanical fix
    /// against the current buffer and show the preview; refusals go to the footer.
    func previewQuickFix(diagnosticIndex: Int, suggestion: Int = 0) {
        let diags = displayedDiagnostics
        guard diags.indices.contains(diagnosticIndex) else { navigationNote = "This problem has no suggested fix."; return }
        let d = diags[diagnosticIndex]
        guard EditorDiagnostics.canApplyHelpReplacement(d, path: activePath, currentText: activeText,
                                                        compiledRevision: fixCompiledRevision, editorRevision: editorRevision),
              problemsAreOfCompiledText(in: activePath) else {
            navigationNote = "This problem has no suggested fix."; return
        }
        let compiled = compiledDocuments[activePath] ?? activeText
        switch EditorDiagnostics.prepareHelpReplacement(d, path: activePath, in: activeText, compiledText: compiled) {
        case .success(let preview): quickFix = preview; quickFixIndex = diagnosticIndex; navigationNote = nil
        case .failure(let why): quickFix = nil; navigationNote = "Fix not applied: " + why.text
        }
    }

    /// "Apply" in the preview sheet: one grouped replacement through the
    /// existing pendingEdit path (single undoable edit, never automatic).
    func applyQuickFix() {
        guard let preview = quickFix else { return }
        let grouped = preview.apply()
        guard grouped.path == activePath, grouped.matches(activeText) else {
            navigationNote = "Fix not applied: the document changed since the preview; open Fix… again."
            quickFix = nil; return
        }
        pendingEdit = .init(path: grouped.path, nsRange: grouped.nsRange, text: grouped.text,
                            token: nextEditToken(), revision: editorRevision)
        navigationNote = "Applied: \(preview.summary) (undo with ⌘Z)"
        quickFix = nil
    }

    // MARK: the fix at the caret (Tab)

    /// Set by Esc while a caret fix is showing, so the hint stays down until
    /// the caret moves somewhere else. Dismissing must also hand Tab straight
    /// back to indentation — that is the whole point of Esc here.
    @ObservationIgnored private var dismissedCaretFix: EditorDiagnostics.CaretFix?

    /// The mechanical fix offered where the caret is, or `nil`.
    ///
    /// This is the single source of truth for both halves of the feature: the
    /// editor draws a hint exactly when it is non-nil, and Tab accepts a fix
    /// exactly when it is non-nil. They cannot disagree, so Tab can never
    /// silently do something the author was not shown.
    var caretFix: EditorDiagnostics.CaretFix? {
        let diagnostics = displayedDiagnostics
        // Cheap bail-out before `caretByte`, whose UTF-16 → UTF-8 conversion is
        // linear in the document: this is read on every keystroke, and most
        // documents carry no mechanical fix at all.
        guard fixCompiledRevision == editorRevision, engineV3Problems.hasFixes else { return nil }
        guard let caretByte, let fix = EditorDiagnostics.fixOffered(
            at: caretByte, in: diagnostics, path: activePath,
            currentText: activeText, compiledRevision: fixCompiledRevision,
            editorRevision: editorRevision
        ), problemsAreOfCompiledText(in: activePath) else { return nil }
        return fix == dismissedCaretFix ? nil : fix
    }

    /// Esc: take the hint down and leave Tab alone until the caret moves onto
    /// a different fix.
    func dismissCaretFix() {
        guard let fix = caretFix else { return }
        dismissedCaretFix = fix
    }

    /// Tab on a visible caret fix. Routed through `previewQuickFix` /
    /// `applyQuickFix` rather than a second application path, so the edit
    /// ledger, the revision counter and undo behave exactly as they do for
    /// "Fix…" in the Problems panel — one undo step.
    func acceptCaretFix() {
        guard let fix = caretFix else { return }
        previewQuickFix(diagnosticIndex: fix.diagnosticIndex)
        guard quickFix != nil else { return } // refusal already in the footer
        applyQuickFix()
        dismissedCaretFix = nil
    }

    // MARK: caret sync (source -> preview)

    /// UTF-8 byte offset of the editor caret in `activeText`, or nil when the
    /// UTF-16 caret is out of range for the buffer.
    var caretByte: Int? {
        CaretSync.byteOffset(ofCaretUTF16: caretUTF16, in: activeText) // mid-surrogate carets rounded, never split
    }

    /// What a new model holds before anything is opened: the protocol
    /// contract fixture's documents (`protocol/fixtures/compile-request.json`,
    /// the default: tests and automation are written against it), or — the
    /// app's window — the untitled LaTeX document (`UntitledDocument`,
    /// ProjectScaffold.swift).
    enum Startup { case fixture, untitledDocument }

    /// The app's window list this model's window belongs to
    /// (ProjectWindows.swift): File › Open and New Project go through it, so
    /// a document already open elsewhere comes forward instead of opening
    /// twice. nil for a model made outside it (tests, automation), which
    /// opens files in place as before.
    @ObservationIgnored weak var windows: ProjectWindows?

    /// `launchHooks`: this is the app's first window (or a test's model),
    /// which alone seeds from `FLASHTEX_SEED_FILE` and attaches the capture
    /// bridge. A second window must not start a second bridge on the same
    /// store (ProjectWindows.swift).
    init(startup: Startup = .fixture, launchHooks: Bool = true) {
        let env = ProcessInfo.processInfo.environment
        // Caret following asks for the target only when a follow actually
        // fires, so this closure runs at most once per debounce interval.
        caretFollow.target = { [weak self] in self?.caretPreviewTarget() }
        // Only read while disarmed (a manual scroll happened): the line the
        // caret is on, so a move to another line re-arms following.
        caretFollow.currentLine = { [weak self] in
            guard let self, let byte = self.caretByte else { return nil }
            return EditorDiagnostics.lineNumber(ofByte: byte, in: self.activeText)
        }
        defer {
            if launchHooks { runLaunchHooks(env) }
            refreshChrome() // ShellChrome.swift: from here on the chrome follows the model, throttled
        }
        if startup == .untitledDocument {
            loadUntitledDocument()
            recoverUntitledDraft() // UntitledDrafts.swift: a crash's unsaved untitled text, if any
        } else if let fixtures = Self.locateFixturesDirectory() {
            loadFixtures(request: fixtures.appendingPathComponent("compile-request.json"),
                         result: fixtures.appendingPathComponent("compile-result.json"))
        } else {
            loadError = "The sample document is missing. Choose File › Open to open one of yours."
            documents = [.init(path: "main.tex", text: "")]
        }
    }

    /// Once per app (the first window's model): the seed file and the
    /// capture bridge's auto-attach.
    private func runLaunchHooks(_ env: [String: String]) {
        // Demo/automation hook: seed the editor from a .tex file.
        if let seed = env["FLASHTEX_SEED_FILE"], let text = try? String(contentsOfFile: seed, encoding: .utf8) {
            replaceProject(entryText: text, named: URL(fileURLWithPath: seed).lastPathComponent)
            documentURL = URL(fileURLWithPath: seed)
            savedText = text
        }
        let bundledBridge = Bundle.main.executableURL?.deletingLastPathComponent()
            .appendingPathComponent("flashtex-bridge").path
        let hasBundledBridge = bundledBridge.map { FileManager.default.isExecutableFile(atPath: $0) } ?? false
        if env["FLASHTEX_AUTOATTACH"] != "0", (env["FLASHTEX_AUTOATTACH"] == "1" || hasBundledBridge),
           BridgeClient.locateBridge() != nil {
            attachDiscoveredBridge()
        }
    }

    // MARK: loading

    /// The window FlashTeX opens with no file (`Startup.untitledDocument`):
    /// File › New Project…'s blank article, caret on the empty line under
    /// `\section{Introduction}`. Like the fixture it replaces, it is fresh —
    /// revision 1, no file, no saved text — so it is dirty only once edited
    /// and quitting or opening a file asks nothing. The engine compiles it
    /// like any other buffer (the pane's first compile).
    /// `UntitledDocument.caretUTF16` while the window still shows the untouched
    /// untitled document (the editor view places its caret there when made),
    /// else nil.
    var untitledDocumentCaret: Int? {
        guard documentURL == nil, activePath == UntitledDocument.path,
              activeText.utf8.count == UntitledDocument.text.utf8.count, activeText == UntitledDocument.text else { return nil }
        return UntitledDocument.caretUTF16
    }

    private func loadUntitledDocument() {
        documents = [.init(path: UntitledDocument.path, text: UntitledDocument.text)]
        activePath = UntitledDocument.path
        compiledDocuments = [:]
        caretUTF16 = UntitledDocument.caretUTF16
    }

    /// Seeds the project from a runtime-v1 fixture pair: the documents,
    /// entry and revision of `request` (or, for `<name>-result.json`, a
    /// sibling `<name>-request.json`, e.g. Samples/multipage-*.json). The
    /// result must be a valid `compile_result`; nothing of it is shown (the
    /// engine typesets the documents). `beforeReplacing` runs once the
    /// fixture is valid, just before the project is replaced; returning
    /// false replaces nothing (#806).
    func loadFixtures(request: URL?, result: URL, beforeReplacing: () -> Bool = { true }) {
        loadError = nil
        do {
            _ = try RuntimeV1.decodeCompileResult(Data(contentsOf: result))
            var candidates: [URL] = []
            if let request { candidates.append(request) }
            if let sibling = Self.siblingRequestURL(forResult: result) { candidates.append(sibling) }
            let req = candidates.lazy.compactMap({ url -> RuntimeV1.Envelope<RuntimeV1.CompileRequest>? in
                guard let data = try? Data(contentsOf: url) else { return nil }
                return try? RuntimeV1.decodeCompileRequest(data)
            }).first
            guard beforeReplacing() else { return }
            // Fixtures replace the whole project: detach any real file identity
            // first so Save can never write fixture content over the user's
            // document, and stop watching the file that's no longer open (#72).
            documentURL = nil
            savedText = nil
            files.conflict = nil
            watchOpenDocument()
            resetDiagnosticsAnnouncer() // DiagnosticsPanel.swift: the old project's spoken counts and timer do not carry over
            self.fixtureURL = result
            if let req {
                editorDocumentIDs.replaceAll(keeping: nil, as: req.payload.entryPath)
                documents = req.payload.documents
                activePath = req.payload.entryPath
                editorRevision = req.payload.revision
            } else if documents.isEmpty {
                documents = [.init(path: "main.tex", text: "")]
            }
            compiledDocuments = [:]
            selection = nil
            navigationNote = nil
        } catch {
            loadError = "Failed to load \(result.lastPathComponent): \(error)"
        }
    }

    /// `<dir>/<name>-request.json` for a result named `<name>-result.json`, else nil.
    static func siblingRequestURL(forResult result: URL) -> URL? {
        let name = result.deletingPathExtension().lastPathComponent
        guard name.hasSuffix("-result"), result.pathExtension == "json" else { return nil }
        let stem = String(name.dropLast("-result".count))
        return result.deletingLastPathComponent().appendingPathComponent("\(stem)-request.json")
    }

    // MARK: editing

    /// Replaces the whole project with one entry document (File > Open).
    /// `entryName` is the opened file's actual name: the compile request's
    /// `entry_path`, every tab/diagnostic/caret path, and the helper's rooted
    /// project all key off it, so opening `paper.tex` must not read as
    /// `main.tex`. The default covers unsaved buffers with no file behind them.
    /// `sameFile`: the open entry file read again (a reload), so it keeps its
    /// undo history and caret; anything else is another document.
    func replaceProject(entryText text: String, named entryName: String = "main.tex", sameFile: Bool = false) {
        projectGeneration &+= 1
        let entryName = entryName.isEmpty ? "main.tex" : entryName
        editorDocumentIDs.replaceAll(keeping: sameFile ? documents.first?.path : nil, as: entryName)
        documents = [.init(path: entryName, text: text)]
        activePath = entryName
        compiledDocuments = [:]
        fixtureURL = nil
        unicodeFontsScan = nil // the new project's preamble is scanned afresh (UnicodeFonts.swift)
        resetDiagnosticsAnnouncer() // DiagnosticsPanel.swift: the old project's spoken counts and timer do not carry over
        selection = nil
        anchor = nil
        editorRevision += 1
        project.clearSaveConflicts() // a new project inherits no member conflicts
        bridgeDocumentReplaced()
        // The engine compiles the new project once its file URL is set (the
        // caller assigns `documentURL` right after this returns).
        if engineV3Enabled {
            let openedAt = MonotonicClock.nowNs()
            engineV3OpenedAt = openedAt
            guard !engineChoicePending else { return } // the open path tells the session once its engine is chosen
            // The caller sets `documentURL` next (its didSet shows the stored
            // pages at once); this catches a replacement that keeps the URL.
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                self.engineV3.projectChanged(model: self, openedAt: openedAt)
            }
        }
    }

    /// The engine-v3 compile whose diagnostics are shown was made from these
    /// texts (EngineV3Session, at DONE): the baseline that the Problems panel's
    /// line labels and navigation rebase from, as an old result's request
    /// text was.
    /// `keepingProblems`: the shown Problems stay an earlier compile's, on its texts.
    func setEngineV3CompiledDocuments(_ docs: [String: String], keepingProblems: Bool = false) {
        // The editor revision the compile's texts are, when the editor still
        // has them: a mechanical fix applies only then (`fixCompiledRevision`).
        let current = documents.allSatisfy { doc in docs[doc.path].map { $0.sameBytes(as: doc.text) } ?? true }
        engineV3CompiledEditorRevision = current ? editorRevision : nil
        // By bytes: a letter composed differently has other columns after it.
        let same = compiledDocuments.count == docs.count && docs.allSatisfy { compiledDocuments[$0.key]?.sameBytes(as: $0.value) == true }
        guard !same || problemsHeld != keepingProblems else { return }
        problemsHeld = keepingProblems
        compiledDocuments = docs
        engineV3MarksRevision &+= 1
    }

    /// The held Problems are about to show: they are `compiledDocuments`'.
    func showProblemsOfCompiledDocuments() {
        guard problemsHeld else { return }
        problemsHeld = false
        engineV3MarksRevision &+= 1
    }

    func updateActiveText(_ text: String) {
        if engineV3Enabled { MainThreadProbe.time("model.v3TextChanged") { engineV3.textChanged(model: self, activeText: text) } } // EngineV3Session.swift: first, before the model's own work
        guard let i = documents.firstIndex(where: { $0.path == activePath }) else { return }
        guard !MainThreadProbe.time("model.compare", { documents[i].text.sameBytes(as: text) }) else { return }
        engineV3.forgetLastPlace()
        let old = documents[i].text, base = editorRevision
        MainThreadProbe.time("model.store") { documents[i].text = text }
        MainThreadProbe.time("model.revision") { editorRevision += 1 }
        MainThreadProbe.time("model.typingBench") { TypingBench.shared.noteRevision(editorRevision) } // keystroke -> paint instrumentation
        MainThreadProbe.time("model.autosave") { scheduleAutosave() }
        MainThreadProbe.time("model.caretFollow") { caretFollow.note(.edit) } // CaretFollow.swift: an edit also re-arms following after a manual scroll
        MainThreadProbe.time("model.bridge") { bridgeTextChanged(path: activePath, old: old, new: text, base: base, revision: editorRevision) }
    }

    /// Writes every dirty, file-backed document to disk a quiet moment after
    /// the last edit (`EditorPreferences.autosave`, default on — owner:
    /// "autosave should be on by default"). The timer is shared: any edit
    /// re-arms it, and when it fires it saves *all* dirty documents (entry
    /// and project members, active or not), so switching tabs or typing in
    /// another document never drops a pending save. Never touches a buffer
    /// with no file yet (`documentURL == nil`) — `saveTex()` would otherwise
    /// fall back to `saveTexAs()` and pop a Save panel mid-typing.
    func scheduleAutosave() {
        autosaveWork?.cancel()
        autosaveWork = nil
        guard !autosaveHeldForQuit else { return } // Don't Save answered (AppDelegate.confirmQuit)
        // Also with autosave off: the pass then only keeps a copy for after a
        // crash (`keepWhatNoSaveWrites`; UntitledDrafts.swift for a buffer
        // with no file), never a Save panel.
        let item = DispatchWorkItem { [weak self] in self?.performAutosave(inBackground: true) }
        autosaveWork = item
        guard !autosaveSuppressed else { return } // flushPendingAutosave() performs it, on demand
        if autosaveDelay == 0 { flushPendingAutosave(); return }
        DispatchQueue.main.asyncAfter(deadline: .now() + autosaveDelay, execute: item)
        if typingCopyWork == nil { armTypingCopy() }
    }

    private func armTypingCopy() {
        let item = DispatchWorkItem { [weak self] in
            guard let self else { return }
            typingCopyWork = nil
            if documentURL == nil { keepUntitledDraft() } else { keepWhatNoSaveWrites(typing: true) }
        }
        typingCopyWork = item
        DispatchQueue.main.asyncAfter(deadline: .now() + typingCopyDelay, execute: item)
    }

    private func cancelTypingCopy() {
        typingCopyWork?.cancel()
        typingCopyWork = nil
    }

    /// Arms a deferred pass again, always on a timer. `scheduleAutosave()`
    /// performs the pass at once when the delay is 0 (`FLASHTEX_AUTOSAVE_MS=0`),
    /// so a deferral that went through it recursed on the main thread
    /// (performAutosave -> scheduleAutosave -> flushPendingAutosave -> ...)
    /// for as long as the helper stayed busy, and overflowed the stack.
    private func scheduleAutosaveRetry() {
        autosaveWork?.cancel()
        let item = DispatchWorkItem { [weak self] in self?.performAutosave() }
        autosaveWork = item
        guard !autosaveSuppressed else { return } // flushPendingAutosave() performs it, on demand
        DispatchQueue.main.asyncAfter(deadline: .now() + max(autosaveDelay, autosaveRetryDelay), execute: item)
    }

    /// Saves each dirty document through its normal conflict-checked save
    /// path (the same ones Command-S uses), minus any panel: a refused save
    /// keeps the buffer, records the conflict, and is not retried until the
    /// conflict is resolved. A document with a save still in flight is
    /// skipped here; `enqueueSave` re-arms autosave if it was edited meanwhile.
    ///
    /// `inBackground` (the timer; lane APP-LAG-AUDIT): each save is hashed,
    /// encoded, sent and awaited off the main thread, one after another, and
    /// applied on main as it lands (`saveEntryTexInBackground`,
    /// `ProjectDocuments.saveDocumentInBackground`). On main that was the
    /// buffer's SHA-256 twice, its JSON encoding and the helper's
    /// compare-and-replace with two fsyncs — tens of milliseconds at 3 MB at
    /// every typing pause, up to `helperTimeout` with a slow helper. A member
    /// edited while its save was in flight is saved again after it.
    private func performAutosave(inBackground: Bool = false) {
        autosaveWork = nil
        cancelTypingCopy()
        guard !autosaveHeldForQuit else { return } // Don't Save answered (AppDelegate.confirmQuit)
        // A pass that ends here also ends any deferral (below): a start left
        // behind would make a later, unrelated busy spell restart the helper
        // at once, the very thing the deferral prevents (S-REVIEW on #2443).
        if documentURL == nil { autosaveDeferral = nil; keepUntitledDraft(); return } // UntitledDrafts.swift
        keepWhatNoSaveWrites() // DirtySnapshots.swift
        guard EditorPreferences.shared.autosave else { autosaveDeferral = nil; return }
        // A save whose reply is still outstanding (it outlived its wait):
        // the file layer rebinds a busy helper, which would drop that late
        // receipt, and the next save would then call the user's own write an
        // external change. Defer the whole pass; it runs again later. A
        // helper that never answers is still restarted (its recovery), once
        // two waits have passed. The clock is monotonic, and a deferral
        // nothing continued for that long (no pass ran: autosave was off,
        // another file was opened) is over: the next one starts afresh.
        if files.helperBusy {
            let now = ProcessInfo.processInfo.systemUptime
            let limit = max(2 * files.helperTimeout, 1)
            let gap = limit + max(autosaveDelay, autosaveRetryDelay) // longer than any retry's wait
            let since = autosaveDeferral.flatMap { now - $0.last <= gap ? $0.since : nil } ?? now
            if now - since < limit {
                if since == now { FlashTeXLog.write("autosave: deferred, a save is still unanswered") }
                autosaveDeferral = (since, now)
                scheduleAutosaveRetry() // never synchronous: see there
                return
            }
            FlashTeXLog.write("autosave: the helper has not answered for \(Int(now - since)) s; saving (it restarts)")
        }
        autosaveDeferral = nil
        let entry = project.entryPath
        var due: [String] = []
        if project.isDirty(entry), files.conflict == nil, savesInFlight[entry] == nil { due.append(entry) }
        for path in documents.map(\.path) where path != entry && project.isDirty(path) && savesInFlight[path] == nil {
            if project.saveConflict(for: path) != nil { continue } // not retried until that member's conflict is resolved (#789)
            due.append(path)
        }
        guard inBackground else {
            for path in due { if path == entry { saveEntryTex() } else { _ = project.saveDocumentNow(path) } }
            return
        }
        // A chain in flight (or a ⌘S's background save) re-arms it once none is (`rearmDeferredAutosave`).
        guard !autosaveChainActive, !files.backgroundSavesInFlight else { autosaveAfterBackground = true; return }
        autosaveChainActive = true
        autosaveInBackground(due[...], entry: entry, generation: projectGeneration)
    }

    /// The timer's autosave asked for while background saves were in flight:
    /// armed again once none is (`rearmDeferredAutosave`).
    @ObservationIgnored private var autosaveAfterBackground = false
    /// An `autosaveInBackground` chain has documents left (between two of
    /// its saves none may be in flight): a second chain never starts beside it.
    @ObservationIgnored private var autosaveChainActive = false

    /// `path` still wants the autosave: dirty, no save of it in flight, no
    /// unresolved conflict (the entry's `files.conflict`, a member's own, #789).
    private func autosaveDue(_ path: String, entry: String) -> Bool {
        guard project.isDirty(path), savesInFlight[path] == nil else { return false }
        return path == entry ? files.conflict == nil : project.saveConflict(for: path) == nil
    }

    /// Background saves of `due`, one after another (each starts once the
    /// previous one's outcome is applied, so none waits behind another).
    /// Each document is checked again when its turn comes: one a ⌘S saved
    /// meanwhile is not written twice.
    private func autosaveInBackground(_ due: ArraySlice<String>, entry: String, generation: Int) {
        guard projectGeneration == generation else {
            // Another project: its own edits arm its own autosave.
            autosaveChainActive = false
            autosaveAfterBackground = false
            return
        }
        guard let path = due.first else {
            autosaveChainActive = false
            rearmDeferredAutosave()
            return
        }
        let rest = due.dropFirst()
        guard autosaveDue(path, entry: entry) else { autosaveInBackground(rest, entry: entry, generation: generation); return }
        // (An edit made while it is in flight re-arms the autosave itself.)
        // The next save starts from a later run-loop turn, never from inside
        // the outcome just applied: a main-thread operation that settled this
        // save (a ⌘S, a disk probe) finishes first and never waits for the next.
        let next: @MainActor () -> Void = { [weak self] in
            // The chain's end needs no later turn (nothing more to start).
            guard !rest.isEmpty else { self?.autosaveInBackground(rest, entry: entry, generation: generation); return }
            RunLoop.main.perform(inModes: [.common]) {
                MainActor.assumeIsolated { self?.autosaveInBackground(rest, entry: entry, generation: generation) }
            }
            CFRunLoopWakeUp(CFRunLoopGetMain())
        }
        let started = path == entry ? saveEntryTexInBackground(autosave: true, completion: next) : project.saveDocumentInBackground(path, completion: { _ in next() })
        if !started { autosaveInBackground(rest, entry: entry, generation: generation) }
    }

    /// An autosave the timer asked for while background saves were in
    /// flight: armed again once none is and no chain is running.
    func rearmDeferredAutosave() {
        guard autosaveAfterBackground, !autosaveChainActive, !files.backgroundSavesInFlight else { return }
        autosaveAfterBackground = false
        scheduleAutosave()
    }

    /// Drops a pending autosave without performing it (quit with Don't Save).
    func cancelPendingAutosave() {
        autosaveWork?.cancel()
        autosaveWork = nil
        cancelTypingCopy()
        autosaveAfterBackground = false
    }

    /// Runs `save` for `path` only after any save of that path already in
    /// flight has answered, so autosave and Command-S never race two exports
    /// carrying the same (soon stale) disk expectation — the second would be
    /// refused as a spurious conflict. If the buffer changed while the save
    /// ran (autosave skipped it as in flight), autosave is re-armed so those
    /// edits reach disk too; an unchanged buffer is not retried.
    @discardableResult
    func enqueueSave(_ path: String, _ save: @escaping @MainActor () async -> Void) -> Task<Void, Never> {
        let previous = savesInFlight[path]?.task
        saveSequence += 1
        let id = saveSequence
        let task = Task { @MainActor [weak self] in
            await previous?.value
            let before = self?.documents.first(where: { $0.path == path })?.text
            await save()
            guard let self else { return }
            if savesInFlight[path]?.id == id { savesInFlight[path] = nil }
            if let before, let now = documents.first(where: { $0.path == path })?.text,
               !now.sameBytes(as: before), project.isDirty(path) {
                scheduleAutosave()
            }
        }
        savesInFlight[path] = (id, task)
        return task
    }

    /// Returns once no save of `path` is on its way.
    func saveSettled(of path: String) async {
        await savesInFlight[path]?.task.value
        await files.backgroundRequestsSettled()
    }

    /// Performs a pending autosave immediately instead of waiting out
    /// `autosaveInterval` (real time is suppressed under XCTest, see
    /// `autosaveSuppressedUnderTest`, so tests exercise the write through
    /// here rather than a live timer that could race the test). A no-op when
    /// no edit scheduled one. Synchronous (quit, tests); `inBackground` is
    /// the timer's way (tests of it).
    func flushPendingAutosave(inBackground: Bool = false) {
        guard let pending = autosaveWork else { return }
        pending.cancel()
        performAutosave(inBackground: inBackground)
    }

    /// Quit's Don't Save for this window (`AppDelegate.confirmQuit`): no
    /// pending or later autosave pass writes anything for it while the other
    /// windows are asked. `releaseAutosaveHold()` undoes it when a later
    /// window cancels the quit.
    func holdAutosaveForQuit() {
        autosaveHeldForQuit = true
        cancelPendingAutosave()
    }

    /// The quit was cancelled: the window stays open, and its unsaved edits
    /// are autosaved (or kept as a draft) again.
    func releaseAutosaveHold() {
        guard autosaveHeldForQuit else { return }
        autosaveHeldForQuit = false
        if project.anyDirty { scheduleAutosave() }
    }

    // MARK: navigation (preview -> source)

    /// Converts the contract's UTF-8 byte range to a UTF-16 selection in the
    /// matching document and asks the editor to select it.
    /// Preview/diagnostic navigation: see `navigateExactly` (Navigation.swift)
    /// for the byte-exact staleness and cluster guarantees.
    func navigate(to source: RuntimeV1.SourceRange?) {
        navigateExactly(to: source, expectedText: nil)
    }

    /// `expectedText` (an item's text) annotates generated text after a rebase.
    func navigate(to source: RuntimeV1.SourceRange, expectedText: String?) {
        navigateExactly(to: source, expectedText: expectedText)
    }

    // MARK: compiling

    /// ⌘B, the title bar's ▶ and the palette's Compile: the engine compiles
    /// now (and, after the host stopped, restarts).
    func compileCommand() {
        projectPackages.explicitRequest(compiling: true) // ProjectPackages.swift: ⌘B ends the typing grace period
        engineV3.recheckHeldProblems(asked: true)
        engineV3.compileNow(model: self)
    }

    /// Whether ⌘B and the auto-compile setting have an engine to drive.
    var canCompile: Bool { engineV3Enabled }

    /// Whether Export PDF… and Print… are enabled: the engine's export.
    var exportAvailable: Bool { engineV3Enabled && engineV3.exportAvailable }

    /// ⌘W (#2719): detaches the active tab, as its × button does, when it
    /// is not the entry and other tabs are open. Pressed again before that tab
    /// is gone, it does nothing: the next tab is not on screen yet. Returns whether ⌘W was
    /// taken (a tab that could not be saved stays, and so does the window). False: the entry or the only tab is active, so ⌘W closes
    /// the window.
    func closeActiveTab() -> Bool {
        let path = activePath
        guard documents.count > 1, path != project.entryPath, documents.contains(where: { $0.path == path }) else { return false }
        closeTab(path)
        return true
    }

    /// Its window closed (ProjectWindows.closed, #2717): the watchers stop
    /// and the engine session ends for good, so an outside edit of an
    /// included file no longer starts a host and a whole-document compile
    /// for a window that is gone, and one of an open file no longer starts
    /// a file helper to reload a buffer nobody sees. The session ends first:
    /// that keeps a save's late reply from watching again.
    func windowClosed() {
        engineV3.end()
        project.stopWatching()
        manifest.stopWatching()
        watchOpenDocument()
    }

    /// An unopened file the project reads changed on disk (ProjectDocuments'
    /// include watchers): the engine compiles again.
    func implicitFilesChanged() {
        fileChanges += 1
        if engineV3Enabled { engineV3.compileNow(model: self, reason: "files") }
    }

    /// Compiles asked for because files changed (tests count them).
    @ObservationIgnored private(set) var fileChanges = 0

    /// Documents (path → text) the engine's last compile read.
    func setCompiledDocuments(_ docs: [String: String]) { compiledDocuments = docs }

    func log(_ line: String) {
        FlashTeXLog.write(line)
        workerLog.append(line)
        if workerLog.count > 200 { workerLog.removeFirst(workerLog.count - 200) }
    }

    // MARK: capture review and insertion

    /// Pins the current caret as the insertion destination (`destination_id`).
    func pinAnchorAtCaret() {
        guard let anchor = Insertion.makeAnchor(id: "mac-anchor-\(nextAnchorNumber)", path: activePath,
                                                text: activeText, caretUTF16: caretUTF16, revision: editorRevision, document: editorDocumentIdentity)
        else { captureNote = "Caret position is not valid."; return }
        nextAnchorNumber += 1
        self.anchor = anchor
        captureNote = "Pinned \(anchor.id) at \(anchor.path) byte \(anchor.byteOffset) (revision \(anchor.revision))."
        bridgePin(anchor)
    }

    func openProposalPanel() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.json]
        panel.message = "Choose a runtime v1 capture_proposal JSON file"
        Task { if let url = await panel.choose(for: self) { loadProposal(from: url) } }
    }

    func loadProposal(from url: URL) {
        do {
            let env = try RuntimeV1.decodeCaptureProposal(Data(contentsOf: url))
            enqueue(env.payload)
        } catch {
            captureNote = "Failed to load proposal: \(error)"
        }
    }

    /// Queues a proposal for review. Repeated capture IDs never insert twice.
    func enqueue(_ proposal: RuntimeV1.CaptureProposal) {
        if appliedCaptureIDs.contains(proposal.captureId) {
            captureNote = "Capture \(proposal.captureId) was already inserted; ignoring duplicate."
            return
        }
        if proposals.contains(where: { $0.captureId == proposal.captureId }) {
            captureNote = "Capture \(proposal.captureId) is already awaiting review."
            return
        }
        proposals.append(proposal)
        captureNote = "Proposal \(proposal.captureId) awaiting review (\(proposals.count) queued)."
        if reviewing == nil { reviewing = proposals.first }
    }

    /// Closes the review sheet without deciding anything.
    ///
    /// The sheet is window-modal, so while it is up every other control in
    /// the window — including the Captures inspector's "Insert at caret" —
    /// is unclickable. Before this existed the only ways out were Reject
    /// (destructive) and a successful Approve, so a proposal the reviewer
    /// wanted to insert from the inspector instead could not be reached at
    /// all: the inspector's Insert is enabled only while the proposal is in
    /// `proposals`, which is exactly when the blocking sheet is raised.
    ///
    /// The proposal stays queued and insertable; only the sheet goes away.
    func dismissReviewWithoutDeciding() {
        guard let p = reviewing else { return }
        reviewing = nil
        captureNote = "Review of \(p.captureId) closed; it is still queued — insert it from the Captures inspector (⌘⇧I)."
    }

    func rejectProposal(_ proposal: RuntimeV1.CaptureProposal) {
        proposals.removeAll { $0.captureId == proposal.captureId }
        if reviewing?.captureId == proposal.captureId { reviewing = proposals.first }
        captureNote = "Rejected \(proposal.captureId)."
        reviewHistory.recordRejected(proposal, editorRevision: editorRevision)
        bridgeReject(captureId: proposal.captureId)
    }

    enum ApproveOutcome: Equatable { case inserted(byteOffset: Int), needsReselection(String), duplicate, noAnchor, refused(String) }

    /// Applies one undoable edit after explicit approval. `latex` may have been
    /// edited by the reviewer. Returns what happened so the UI can explain it.
    /// Bridge captures go through `approveBridgeProposal` (prepared edits are
    /// verified against the bridge), never through this local path.
    @discardableResult
    func approveProposal(_ proposal: RuntimeV1.CaptureProposal, latex: String) -> ApproveOutcome {
        let outcome = approveProposalCore(proposal, latex: latex)
        reviewHistory.record(outcome, proposal: proposal, latex: latex, path: anchor?.path ?? activePath, editorRevision: editorRevision)
        return outcome
    }

    private func approveProposalCore(_ proposal: RuntimeV1.CaptureProposal, latex: String) -> ApproveOutcome {
        guard !appliedCaptureIDs.contains(proposal.captureId) else {
            rejectProposal(proposal); captureNote = "Capture \(proposal.captureId) already inserted."; return .duplicate
        }
        guard !isBridgeCapture(proposal.captureId) else {
            captureNote = "Capture \(proposal.captureId) belongs to the bridge; approve it through the bridge review."
            return .refused("bridge capture")
        }
        guard var anchor else {
            captureNote = "Pin an insertion point first (File › Captures › Pin Insertion Point)."; return .noAnchor
        }
        if let document = anchor.document {
            guard let path = editorDocumentIDs.path(of: document) else {
                captureNote = "Anchor document \(anchor.path) is not open."; return .needsReselection("document closed")
            }
            anchor.path = path
        }
        guard let doc = documents.first(where: { $0.path == anchor.path }) else {
            captureNote = "Anchor document \(anchor.path) is not open."; return .needsReselection("document closed")
        }
        let byte: Int
        switch Insertion.resolve(anchor, in: doc.text, revision: editorRevision) {
        case .exact(let b), .rebased(let b): byte = b
        case .needsReselection(let why):
            self.anchor = nil
            captureNote = "Cannot insert \(proposal.captureId): \(why). Pin a new insertion point."
            return .needsReselection(why)
        }
        // Make the proposal legal where it is actually landing before it becomes
        // an edit: a formula recognised at a text caret is wrapped, and one
        // recognised inside an existing `$…$` has its own delimiters removed
        // rather than producing `$a + $x^2$ + b$` (issue #2, owner report).
        // The bridge-attached path gets the same treatment inside the bridge.
        let normalized = Insertion.captureInsertion(latex, into: doc.text, atByte: byte)
        guard let insert = normalized.text else {
            captureNote = "Cannot insert \(proposal.captureId) here: "
                + (normalized.advisories.first ?? "the proposal is not legal LaTeX at this caret.")
            return .needsReselection("unsafe at caret")
        }
        guard let ns = doc.text.nsRange(utf8Bytes: .init(path: anchor.path, startByte: byte, endByte: byte)) else {
            captureNote = "Anchor offset is not a valid position."; return .needsReselection("invalid offset")
        }
        activePath = anchor.path
        var reviewed = proposal
        reviewed.latex = latex
        pendingEdit = .init(path: anchor.path, nsRange: ns, text: insert, token: nextEditToken(),
                            revision: editorRevision, captureRefund: .init(proposal: reviewed, anchorBefore: anchor),
                            actionName: PendingEdit.insertCapture)
        appliedCaptureIDs.insert(proposal.captureId)
        proposals.removeAll { $0.captureId == proposal.captureId }
        reviewing = proposals.first
        // Keep the anchor after the inserted text so successive captures append in order.
        self.anchor = InsertionAnchor(id: anchor.id, path: anchor.path, byteOffset: byte + insert.utf8.count,
                                      revision: editorRevision, contextAfter: anchor.contextAfter, document: anchor.document)
        captureNote = "Inserted \(proposal.captureId) at byte \(byte) (\(normalized.caret.label); undo with ⌘Z)."
            + (normalized.advisories.isEmpty ? "" : " " + normalized.advisories.joined(separator: " "))
        return .inserted(byteOffset: byte)
    }

    /// Called by the editor when it could NOT apply a pending edit: the buffer
    /// moved on since the edit was prepared (an IME commit, a keystroke) or the
    /// range no longer fits. A capture goes back to the front of the review
    /// queue with its pre-insertion anchor, so approving it again re-resolves
    /// the anchor against the current text; nothing is recorded as inserted.
    func editRefused(_ edit: PendingEdit, reason: String) {
        if pendingEdit == edit { pendingEdit = nil }
        guard let refund = edit.captureRefund else {
            // Bridge inserts build their pendingEdit without a refund, so this
            // is the path a refused capture insertion takes. navigationNote
            // alone only reaches the status bar, which is behind the modal
            // review sheet — the refusal looked like a dead Insert button.
            if bridgeInsertionRefused(edit, reason: reason) { return }
            navigationNote = "Edit not applied to \(edit.path): \(reason)."
            captureNote = "Nothing was inserted in \(edit.path): \(reason)."
            return
        }
        let id = refund.proposal.captureId
        appliedCaptureIDs.remove(id)
        if !proposals.contains(where: { $0.captureId == id }) { proposals.insert(refund.proposal, at: 0) }
        reviewing = proposals.first
        if anchor?.id == refund.anchorBefore.id { anchor = refund.anchorBefore }
        captureNote = "Capture \(id) was not inserted: \(reason). It is back in the review queue; approve it again."
        reviewHistory.recordRefused(refund, reason: reason, editorRevision: editorRevision)
        log("insertion of \(id) refused: \(reason)")
    }

    /// Called by the editor once it has applied a pending edit (with undo registered).
    func editApplied(_ edit: PendingEdit, newText: String) {
        if pendingEdit == edit { pendingEdit = nil }
        // The edit's own document, active still or not; nothing when it was closed.
        if let id = edit.document ?? openDocumentID(edit.path) { updateEditorText(newText, of: id) }
        reviewHistory.recordApplied(edit, editorRevision: editorRevision)
        // The insertion is the edit that bumped the revision; the anchor is exact for it.
        if let a = anchor, a.path == edit.path {
            anchor = InsertionAnchor(id: a.id, path: a.path, byteOffset: a.byteOffset,
                                     revision: editorRevision, contextAfter: a.contextAfter, document: a.document)
        }
    }

    // MARK: repo discovery

    /// Fixtures directory: `Contents/Resources/Samples` when running as a packaged
    /// `FlashTeX.app` (see `scripts/make-app.sh`), else `protocol/fixtures` under
    /// the repo root.
    static func locateFixturesDirectory() -> URL? {
        if let samples = Bundle.main.resourceURL?.appendingPathComponent("Samples"),
           FileManager.default.fileExists(atPath: samples.appendingPathComponent("compile-result.json").path) {
            return samples
        }
        return locateRepoRoot()?.appendingPathComponent("protocol/fixtures")
    }

    static func locateRepoRoot() -> URL? {
        var candidates: [URL] = []
        if let env = ProcessInfo.processInfo.environment["FLASHTEX_REPO"] {
            candidates.append(URL(fileURLWithPath: env))
        }
        candidates.append(URL(fileURLWithPath: FileManager.default.currentDirectoryPath))
        candidates.append(Bundle.main.bundleURL)
        candidates.append(URL(fileURLWithPath: #filePath))
        for start in candidates {
            var url = start
            for _ in 0..<8 {
                if FileManager.default.fileExists(atPath: url.appendingPathComponent("protocol/fixtures/compile-result.json").path) {
                    return url
                }
                let parent = url.deletingLastPathComponent()
                if parent == url { break }
                url = parent
            }
        }
        return nil
    }
}
