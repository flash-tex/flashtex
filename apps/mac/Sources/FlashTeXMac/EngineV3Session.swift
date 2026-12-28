import AppKit
import CryptoKit
import Foundation
import Observation
import FlashTeXDisplayListV3
import FlashTeXPreviewV3
import FlashTeXProtocol

/// The engine-v3 preview for the window's project (flag-gated, EngineV3Host.swift):
/// one `flashtex-host` per session, one incremental connection, the editor's
/// changes sent as byte `edits` on every keystroke (the host's preemption is
/// the only debounce: a newer COMPILE supersedes the running one), pages
/// replaced in place as they arrive (the edited page first), `PAGES` stale
/// ranges shown as stale, but for the pages that have the newest text.
///
/// **One host per ShellModel, for its project.** The app has one ShellModel
/// (an App-level `@State`, FlashTeXMacApp.swift), so today this is one host
/// per app, and every window of the app shows that one project. The host
/// keeps one resident engine for one job (root, main file, …); the compile
/// unit is the project's entry file, so every tab of a project shares its
/// job. Should the app ever give each window its own ShellModel, each would
/// get its own session and host: document-scoped sessions inside one host
/// would serialise every project's compiles on the host's single engine
/// thread and make a COMPILE for one project evict another's checkpoints.
///
/// **Lifecycle.** The host runs with `--once`: it serves this session's
/// connection and exits when the socket closes, so it dies with the app
/// (any death: the kernel closes the socket). A host that was never
/// connected (the app died while it prepared the format) is killed at the
/// next launch from its pid file. A host that dies or drops the connection
/// is restarted (at most 3 times a minute); the new host's first compile
/// starts from the S₀ cache (`--s0-cache`), and the pages on screen stay,
/// marked stale, until the new ones arrive.
///
/// **Threading.** The socket's reader thread decodes every frame, binds
/// resources, prepares pages and, for a page on screen, rasterises it; the
/// main thread only installs bitmaps and updates this model. Nothing draws
/// on the main thread.
@MainActor
@Observable
final class EngineV3Session {
    enum Phase: Equatable {
        case idle
        /// Host starting: preparing the format (the first use builds it from
        /// the user's TeX Live), warming up.
        case starting(since: Date)
        case ready
        case failed(String)
    }

    private(set) var phase: Phase = .idle {
        // A host that failed to start sends no DONE: what waited for one goes on (`afterNextDone`).
        didSet { if case .failed = phase, let after = afterNextDone { afterNextDone = nil; DispatchQueue.main.async(execute: after) } }
    }
    /// What the host prepared: which TeX Live, the format's status.
    private(set) var environmentNote = ""
    /// A bundle fetch in progress (no TeX Live), for the status bar:
    /// "downloading TeX files: 1.2 of 2.8 MB (43%)"; nil when none runs.
    private(set) var bundleProgressNote: String?
    /// The first-download consent sheet is up (EngineV3BundleSheet; ContentView attaches it).
    var bundleConsentShown = false
    /// A document needs biber and the pinned one may be downloaded: ask (ContentView's alert).
    var biberConsentShown = false
    /// The bundle the sheet asks about.
    private(set) var bundleConsentConfig: EngineV3Bundle.Config?
    /// Last compile outcome, for the pane's status line.
    private(set) var statusNote = ""
    private(set) var pageCount = 0
    /// The last compile went through and typeset nothing: the pane says so (PreviewBlankState).
    private(set) var madeNoPages = false
    private(set) var errorCount = 0
    private(set) var warningCount = 0
    /// Bumped whenever the page list or a page size changes (the view re-lays out).
    private(set) var layoutRevision = 0
    /// Pages on screen that still show old text (the status bar's "N stale").
    private(set) var staleCount = 0
    /// A COMPILE is out and its DONE has not come back.
    private(set) var compiling = false {
        didSet { if compiling != oldValue { compilingChanged?(compiling); setHostPriority() } }
    }
    /// Told when `compiling` changes (ProjectWindows: the windows behind
    /// run in the background only while the front one compiles).
    @ObservationIgnored var compilingChanged: ((Bool) -> Void)?
    /// Edits typed while auto-compile is off, not yet sent (⌘B sends them).
    private(set) var editsWaiting = false
    /// An Export PDF… or Print… is producing its PDF (`export`).
    private(set) var exporting = false
    @ObservationIgnored private var exportStage: ExportStage?
    @ObservationIgnored private var exportCompletion: (@MainActor (Result<Data, ExportFailure>) -> Void)?
    /// An edit or compile came while the export ran; sent once it is done.
    @ObservationIgnored private var heldDuringExport = false
    /// The external tools' state for the pane and the status bar ("Running
    /// bibtex paper…", a failure, or why one did not run); nil when settled.
    private(set) var toolNote: String?
    /// `toolNote` when it says why a program did not run: it holds until the
    /// host says that nothing is skipped any more.
    @ObservationIgnored private var skipNote: String?
    /// DIAGNOSTICs from bibtex/biber/makeindex (`source`) of the latest tool
    /// cycle: kept apart from the TeX run's, which a follow-up compile's
    /// STARTED resets, and shown with them.
    @ObservationIgnored private var toolDiagnostics: [DL3JSON] = []
    /// The manifest rows the Problems panel was last given (`manifestChanged`).
    @ObservationIgnored private var shownManifestRows: [DL3JSON] = []
    /// The reads an untrusted project's confined host refused (its
    /// `refusals()`, read at each DONE): one Problems row each, with
    /// "Trust This Project". Empty for a trusted project and in Live Share.
    @ObservationIgnored private(set) var blockedReads: [String] = []
    @ObservationIgnored private var toolCycleID = -1
    /// Makes the Problems rows (TeX's of the last DONE, then the tools'), off
    /// the main thread for a long document (EngineV3Problems.swift).
    @ObservationIgnored let problemsPipeline = EngineV3ProblemsPipeline()
    /// The last Problems stay while an environment's name is half typed (EngineV3ProblemHold.swift).
    @ObservationIgnored let problemHold = EngineV3ProblemHold()
    /// The counts on screen are an earlier compile's: this one's are held with its rows.
    @ObservationIgnored private var countsHeld = false
    /// The counts on screen before the last STARTED cleared them.
    @ObservationIgnored private var shownCounts = Counts()
    /// Bumped when the session stops: a job issued before is not published.
    @ObservationIgnored private var problemsGeneration = 0
    /// The job on the pipeline's queue (0 or 1), not yet applied on main.
    @ObservationIgnored private(set) var problemsInFlight = 0
    /// The job issued while one ran (the later ones merged into it).
    @ObservationIgnored private var problemsWaiting: EngineV3ProblemsPipeline.Job?
    /// Whether a job runs or waits (tests: wait for the rows to be published).
    var problemsPending: Bool { problemsInFlight > 0 || problemsWaiting != nil }
    /// The next job drops the last DONE's rows (another project, the session stopped).
    @ObservationIgnored private var problemsClearTeX = false
    /// The last compile sent with `external_tools: auto`, the last cycle the
    /// host said was settled, and the last compile that finished.
    @ObservationIgnored private var lastToolsAutoID = 0
    @ObservationIgnored private var lastSettledID = 0
    @ObservationIgnored private var lastDoneID = 0
    /// Completed compiles: the caret mark is worked out again on new pages
    /// (not observed: the pane is told directly, `scheduleCaretMark`).
    @ObservationIgnored private(set) var contentStamp = 0
    /// The caret mark's inputs, kept out of SwiftUI (EngineV3CaretMark.swift):
    /// the compiled text's line table and the copy's root spellings.
    @ObservationIgnored var caretLines: (path: String, stamp: Int, length: Int, table: EngineV3CaretPlace.LineTable)?
    /// Bumped when the compiled texts change (a DONE): the line table's key.
    @ObservationIgnored var compiledStamp = 0
    /// The edit window of each compile sent and not done, by id, and of the
    /// compiled text the pages show (EngineV3CaretPlace.Window).
    @ObservationIgnored var caretWindows: [Int: EngineV3CaretPlace.Window] = [:]
    @ObservationIgnored var caretWindow: EngineV3CaretPlace.Window?
    /// The editor's text storage the windows follow (its length checks them).
    @ObservationIgnored weak var caretStorage: NSTextStorage?
    /// The editor's characters changed since the model last took a text:
    /// the next `textChanged` comes from the editor (else from outside it).
    @ObservationIgnored var caretEditorEdited = false
    /// The model's text came from outside the editor (a reload, a restored
    /// snapshot, a programmatic replace) and the editor has not given the
    /// model a text since: a compile sent now reads a text the editor may
    /// not show yet, so its window starts invalid (the texts are compared).
    @ObservationIgnored var caretEditorOutOfStep = false
    /// Caret places mapped by the window, not by comparing texts (tests).
    @ObservationIgnored var caretMapsByWindow = 0
    /// Edits the fast path sent as compiles (tests).
    @ObservationIgnored var fastEditsSent = 0
    /// Fast-path splices the slow path found out of step (the buffer resent).
    @ObservationIgnored var fastResyncs = 0
    /// The fast path holds anchors for `path` (tests).
    func fastAnchored(_ path: String) -> Bool { fastAnchors[path] != nil }
    @ObservationIgnored var copyRoots: (copy: URL, roots: [String])?
    @ObservationIgnored var caretMarkScheduled = false
    /// Pages installed (each one's glyph index is rebuilt on its next
    /// lookup, unless the reader thread built it: `EngineV3Raster.glyphIndex`).
    @ObservationIgnored var pageInstalls = 0
    /// The last compile that STARTED (not an export): from then its pages
    /// arrive and the source map speaks its lines, so the caret mark maps
    /// the caret into the text it read, before its DONE (`caretInFlightBasis`).
    @ObservationIgnored var caretBasisID = 0
    /// The caret's line and byte column in that compile's text, for one
    /// caret place (`EngineV3CaretPlace.place(_:in:)`, a scan: no line table per keystroke).
    @ObservationIgnored var caretBasisPlace: (id: Int, path: String, at: Int, line: Int, col: Int)?
    /// The tools of the last compile that allowed them have settled.
    var toolsSettled: Bool { lastSettledID >= lastToolsAutoID }
    @ObservationIgnored private(set) var lastSentID = 0
    /// DIAGNOSTIC messages of the compile in progress (published at its DONE).
    @ObservationIgnored private var diagnostics: [DL3JSON] = []
    /// The image files (project-relative) the runs since the last full one
    /// read (IMAGE `file`, #2828): ProjectDocuments watches them, so an
    /// outside change to a figure recompiles, as one to an `\input` file does.
    @ObservationIgnored private(set) var imagesRead: Set<String> = []
    /// diag-v1 DIAGs of the compile in progress (the host sends these
    /// instead of DIAGNOSTICs when it offers diag-v1).
    @ObservationIgnored private var diags: [DL3Diag] = []
    /// The connected host offers diag-v1 (and so sends DIAGs, not DIAGNOSTICs).
    @ObservationIgnored private(set) var hostOffersDiagV1 = false
    /// The connected host offers `trim-v1` (memory pressure: TRIM frames).
    @ObservationIgnored private(set) var hostOffersTrim = false
    /// The connected host takes `ATTEND` (where the user is, EngineV3Attend.swift).
    @ObservationIgnored private(set) var hostTakesAttend = false
    @ObservationIgnored let attend = EngineV3Attend()
    /// TRIM frames sent, and memory-pressure events applied (tests, evidence).
    @ObservationIgnored private(set) var trimsSent = 0
    @ObservationIgnored private(set) var pressureEvents = 0
    /// The connected host stops at the first error when asked (`halt-on-error`):
    /// with an older one, strict mode shows errors as errors but TeX goes on.
    private(set) var hostHonoursHaltOnError = true
    /// The first TeX error of the last compile ("file:line: message"), shown
    /// in the pane: under best effort only one TeX stopped at (and its cause).
    private(set) var firstError: String?
    /// How TeX's errors are presented (EngineV3ErrorPolicy): best effort shows
    /// the errors TeX recovers from as warnings.
    @ObservationIgnored var errorMode: EngineV3ErrorPolicy.Mode = EngineV3ErrorPolicy.storedMode
    /// Strict mode is on but the host does not honour `halt_on_error`
    /// (Settings > Compile says so): errors are errors, TeX still goes on.
    var strictModeIgnored: Bool { errorMode == .strict && phase == .ready && !hostHonoursHaltOnError }
    /// The compile in progress stopped on a fatal error (a `fatal` DIAG):
    /// its DONE keeps the last good pages after the ones it made, stale.
    @ObservationIgnored private(set) var compileFatal = false
    /// The compile sent to recover from a stop in a run-written file
    /// (`EngineV3AuxRecovery`): a stop in that compile is not retried.
    @ObservationIgnored private var auxRecoveryID = -1
    /// Project trust (EngineV3Trust.swift): false → shell escape off and the
    /// pane asks "Trust this project?".
    private(set) var projectTrusted = true
    /// What the trust prompt was computed for: the project, its main file,
    /// the quarantined files its walk found, and the identities trusting it
    /// records (EngineV3Trust.subjects).
    struct TrustPrompt { var root: URL; var main: URL; var others: [URL]; var need: [EngineV3Trust.Identity] }
    @ObservationIgnored private(set) var trustPrompt: TrustPrompt?
    /// Downloaded files besides the folder and the main file that the prompt counts.
    private(set) var trustOtherCount = 0
    /// A new project's trust is decided after its first walk (the copy's
    /// sync); until then its COMPILEs send shell escape off.
    @ObservationIgnored private(set) var trustPending = false
    /// The last decision's files of a shared folder (`Decision.shared`): what
    /// an untrusted compile there may read of it (`untrustedRoots`).
    @ObservationIgnored private var trustSharedFiles: [URL]?
    /// The project folder's file set (EngineV3ProjectWatcher): a change makes
    /// the next compile, an edit's included, walk the project and decide
    /// trust again first, so `external_tools`/shell escape never apply to a
    /// file the last trust check did not see.
    @ObservationIgnored private var projectWatcher: EngineV3ProjectWatcher?
    /// Times the file set changed (tests).
    @ObservationIgnored private(set) var projectFileSetChanges = 0
    /// The model's project generation the session compiles (ShellModel.replaceProject bumps it).
    @ObservationIgnored private var generation = -1
    /// The main file of the last COMPILE (relative to the project).
    private(set) var mainFile = ""

    @ObservationIgnored private(set) var pages: [Int: DL3PreparedPage] = [:]
    /// Pages that may need the PDF fallback: inexact themselves, or drawing
    /// a form (which may be). `loadFallbacks` checks only these at each DONE
    /// instead of every page (1,152 of them: 13 ms of main per DONE).
    @ObservationIgnored private var fallbackCandidates = Set<Int>()
    /// Each page's size (bp), kept with `pages`: the layout reads every page's
    /// size, and a `DL3PreparedPage` copy out of `pages` retains a dozen arrays.
    @ObservationIgnored private var pageSizes: [Int: CGSize] = [:]
    /// Pages that still show old text: dimmed, counted in the status bar and
    /// "stale" to VoiceOver. Not the host's whole stale list, which also names
    /// pages it has sent and a later pass may still refine (DESIGN.md §5.4).
    @ObservationIgnored private(set) var stale: Set<Int> = []
    /// Pages that show the newest text: sent by the newest client compile, or
    /// current in its `PAGES` or `DONE`. Its later passes and its tools'
    /// follow-up may list them as stale, to refine them.
    @ObservationIgnored private var newText = IndexSet()
    /// The pages among them that were sent, not only listed as current.
    @ObservationIgnored private var sentPages = IndexSet()
    /// A compile ended without sending a page: what changed is not TeX's to
    /// show yet (an edited `.bib`: the compile is `unchanged`). The run after
    /// bibtex is the first to show it, so that its stale list counts.
    @ObservationIgnored private var toolsShowChange = false
    @ObservationIgnored private(set) var forms: [UInt32: DL3PreparedPage] = [:]
    /// The forms of a page kept from before a `STARTED` with `keep: false`
    /// (another job, a restarted host): form ids restart with the resource
    /// ids, and a FORM may follow its page (spec §5), so a page cannot
    /// resolve its forms when it arrives as it does its fonts and images. A
    /// kept page draws the forms of its own run until its run's page arrives.
    @ObservationIgnored private var heldForms: [Int: [UInt32: DL3PreparedPage]] = [:]
    /// The forms page `i` draws with.
    func forms(forPage i: Int) -> [UInt32: DL3PreparedPage] { heldForms[i] ?? forms }
    /// Whether page `i` draws forms kept from an older run (a new FORM does not change it).
    func holdsForms(page i: Int) -> Bool { heldForms[i] != nil }
    /// Pages whose PDF rendering replaces the display list (INCOMPLETE, or a
    /// resource that did not resolve), rendered from `DONE.pdf`.
    @ObservationIgnored private(set) var pdfFallback: [Int: CGPDFPage] = [:]
    /// The document `pdfFallback`'s pages come from (`DL3Renderer.openPDF`: its bytes, for per-thread copies).
    @ObservationIgnored private var pdfFallbackDocument: CGPDFDocument?
    /// Bumped by each fallback load and page drop: a PDF read off main for
    /// an earlier one is dropped (`loadFallbacks`).
    @ObservationIgnored private var fallbackLoad = 0
    /// Pages drawn from the compile's PDF (tests, evidence).
    var pdfFallbackCount: Int { pdfFallback.count }
    /// The main thread's time in the last DONE, and in its PDF fallback
    /// load (`loadFallbacks`), in ms (evidence: `EngineV3DoneBench`).
    @ObservationIgnored private(set) var lastDoneMainMs = 0.0
    @ObservationIgnored private(set) var lastFallbackLoadMs = 0.0
    /// The DONEs received, and the last one (evidence: `EngineV3PageCapture`).
    @ObservationIgnored private(set) var doneCount = 0
    @ObservationIgnored private(set) var lastDone: DL3JSON?
    /// When the last event from the host was applied (a host running external
    /// tools compiles again by itself, after its DONE).
    @ObservationIgnored private(set) var lastEventNs: UInt64 = 0
    /// Pages drawn from the compile's PDF because the host flagged them
    /// INCOMPLETE or they draw an INCOMPLETE form (0-based).
    var incompletePages: [Int] { pages.filter { $0.value.needsPDFFallback(forms: forms(forPage: $0.key)) }.map(\.key).sorted() }
    /// The project's last rendered pages from disk, shown until the compile
    /// replaces them (EngineV3Snapshot.swift).
    @ObservationIgnored var snapshot: (EngineV3Snapshot, URL)?
    @ObservationIgnored private var openKey: String?
    @ObservationIgnored private var lastOpenHandled: UInt64?
    /// Open → pixels (instant reopen, owner decision 8A): when the project
    /// opened, when its first page was on screen (from the snapshot or the
    /// compile), when its first current page was.
    @ObservationIgnored var openStartNs: UInt64?
    private(set) var openFirstPixelsNs: UInt64?
    private(set) var openFirstCurrentNs: UInt64?
    @ObservationIgnored private var snapshotSave: DispatchWorkItem?
    /// The project's input files when the copy was last synced (what the
    /// compiles since have read): a snapshot is saved only while they are unchanged.
    @ObservationIgnored private var inputsAtSync: [String: String]?
    static let snapshotQueue = DispatchQueue(label: "flashtex.engine-v3.snapshot", qos: .utility, autoreleaseFrequency: .workItem)
    /// SOURCES of the connection: span id → (file, line) (EngineV3SourceMap.swift).
    @ObservationIgnored var sourceMap = DL3SourceMap()

    /// A change to `sourceMap`, as the host's frames make them.
    enum SourceMapChange { case apply(DL3Sources), shift(DL3SpanShifts), reset }
    /// The changes since a compaction's snapshot, while it runs (nil: none runs).
    @ObservationIgnored private var sourceMapJournal: [SourceMapChange]?
    /// Shifts pending, or spans declared since the base, past which the map is compacted.
    static let sourceMapCompactShifts = 16, sourceMapCompactOverlay = 4096
    static let sourceMapQueue = DispatchQueue(label: "flashtex.engine-v3.source-map", qos: .utility)

    /// Applies a change to `sourceMap` (each O(the frame), never O(spans)) and,
    /// when shifts or newly declared spans have piled up, folds them into the
    /// map on `sourceMapQueue` (`DL3SourceMap.compacted`): the result is
    /// installed on main with the changes made meanwhile applied again, and
    /// the old map is released off main. A reset meanwhile drops the result.
    func changeSourceMap(_ c: SourceMapChange) {
        switch c {
        case .apply(let s): sourceMap.apply(s)
        case .shift(let s): sourceMap.shift(s)
        case .reset: sourceMap.reset()
        }
        if sourceMapJournal != nil { sourceMapJournal!.append(c); return }
        compactSourceMapIfDue()
    }

    private func compactSourceMapIfDue() {
        guard sourceMapJournal == nil,
              sourceMap.shifts.count >= Self.sourceMapCompactShifts || sourceMap.overlayCount >= Self.sourceMapCompactOverlay else { return }
        sourceMapJournal = []
        let snapshot = sourceMap, ref = EngineV3WeakRef(self)
        Self.sourceMapQueue.async {
            let compacted = snapshot.compacted()
            EngineV3Session.onMain {
                guard let self = ref.value, let journal = self.sourceMapJournal else { return }
                self.sourceMapJournal = nil
                defer { self.compactSourceMapIfDue() } // (what piled up meanwhile)
                if journal.contains(where: { if case .reset = $0 { true } else { false } }) { return }
                var m = compacted
                for c in journal {
                    switch c {
                    case .apply(let s): m.apply(s)
                    case .shift(let s): m.shift(s)
                    case .reset: break
                    }
                }
                let old = self.sourceMap
                self.sourceMap = m
                self.sourceMapCompactions &+= 1
                Self.sourceMapQueue.async { withExtendedLifetime(old) {} } // its tables are freed there
            }
        }
    }

    /// Compactions installed (tests).
    @ObservationIgnored private(set) var sourceMapCompactions = 0
    /// Per-page glyph indexes for forward/reverse search, built on first
    /// use, bounded (EngineV3GlyphIndexes.swift).
    @ObservationIgnored var glyphIndexes = EngineV3GlyphIndexes()
    @ObservationIgnored weak var view: EngineV3PagesView? { didSet { view?.rasterPlan = rasterPlan } }
    @ObservationIgnored weak var model: ShellModel?

    @ObservationIgnored private var host: EngineV3HostProcess?
    /// The running host's pid (tests, diagnostics).
    var hostPID: Int32? { host?.pid }
    /// Hosts started by this session (the first, then each restart).
    @ObservationIgnored private(set) var hostStarts = 0

    /// View > Show Preview Debug Status under v3 (gap C25): what the v2
    /// pane's debug strip showed of its frame (id, revision, pages), as this
    /// session has it. The host's pid and how many hosts the session started,
    /// the newest compile a DONE finished (a cancelled one does not count),
    /// the layout revision, the pages and how many are stale, the DONEs
    /// received, the keystroke-to-screen median the status bar shows
    /// (ShellChrome: the last 200 samples) and the environment note. The
    /// counters marked `@ObservationIgnored` change with observed ones (a
    /// DONE sets the status note), so the pane's line follows them.
    var debugLine: String {
        func plural(_ n: Int, _ word: String) -> String { "\(n) \(word)\(n == 1 ? "" : "s")" }
        var parts = [hostPID.map { "host pid \($0)" } ?? "no host", plural(hostStarts, "host start")]
        parts.append(lastDoneID > 0 ? "last DONE #\(lastDoneID)" : "no DONE yet")
        parts.append("layout revision \(layoutRevision)")
        parts.append("\(plural(pageCount, "page")), \(staleCount) stale")
        parts.append("\(plural(doneCount, "DONE")) received")
        let ms = latency.samples.suffix(200).map(\.ms)
        if !ms.isEmpty {
            parts.append(String(format: "keystroke to screen median %.0f ms over %d", ms.sorted()[ms.count / 2], ms.count))
        }
        if !environmentNote.isEmpty { parts.append(environmentNote) }
        if let modeWarning { parts.append(modeWarning) }
        return parts.joined(separator: " · ")
    }
    @ObservationIgnored private var connection: DL3Connection?
    @ObservationIgnored private var nextID = 1
    /// The text of each document as the host's copy of the project holds it.
    @ObservationIgnored private var sentTexts: [String: String] = [:]
    /// UTF-8 length of what the host holds per document (fast path).
    @ObservationIgnored private var hostBytes: [String: Int] = [:]
    /// Documents the fast path edited since the model last stored their text.
    @ObservationIgnored private var fastPending: Set<String> = []
    /// The fast path's anchors per document (`EngineV3Edits.Anchors`), and
    /// its last splice's check for the slow path: the byte offset, and the
    /// UTF-8 of the text from up to 16 UTF-16 units before the edit through
    /// what it inserted.
    @ObservationIgnored private var fastAnchors: [String: EngineV3Edits.Anchors] = [:]
    @ObservationIgnored private var fastCheck: [String: (offset: Int, bytes: [UInt8])] = [:]
    /// Whether the host has every change of the shown document but the one at hand.
    @ObservationIgnored private var hostStep = EngineV3HostStep()
    /// The compile that last sent every document whole after a refusal (`resendRefused`).
    @ObservationIgnored private var resentID = 0
    /// Compares the host's files with the texts sent, while nothing happens (`scheduleSameTextCheck`).
    @ObservationIgnored private var sameTextCheck = EngineV3SameTextCheck()
    /// Open documents renamed since the last compile: nothing has their old names (`compile`).
    @ObservationIgnored private var renamedAway: Set<String> = []
    @ObservationIgnored private var project: EngineV3Mirror?
    /// The project copy the host compiles in (tests).
    var projectCopyRoot: URL? { project?.root }
    /// The page the view shows (sent as `viewport`).
    @ObservationIgnored var visiblePage = 0
    /// A reopen's stored page to scroll to (`EngineV3Snapshot.visiblePage`),
    /// until the view has laid out with a width and scrolled there
    /// (`EngineV3PagesView.relayout`). Until then the compile sends it as
    /// its `viewport`.
    @ObservationIgnored var restoreScrollPage: Int?
    /// Where the open document was left (ReadingPlaces.swift), until its
    /// first compile is done, you scroll the preview or you edit.
    @ObservationIgnored var lastPlace: ReadingPlaces.Place?
    /// The page to remember for the next open; nil before any page came.
    var pageInView: Int? { pageCount > 0 ? restoreScrollPage ?? visiblePage : nil }
    /// You scrolled or edited: the preview no longer goes back to an earlier page.
    func forgetLastPlace() {
        lastPlace = nil
        restoreScrollPage = nil
    }
    @ObservationIgnored let latency = EngineV3Latency()
    /// What the reader thread may rasterise immediately (pages on screen, at which scale).
    @ObservationIgnored let rasterPlan = EngineV3RasterPlan()
    /// The event monitors and the text-storage observer `start` installs:
    /// removed in `stop()`, and in deinit for a session released without a
    /// stop (AppKit and NotificationCenter keep them, and run their blocks on
    /// every key, click and edit, until removed). nonisolated(unsafe): deinit
    /// is nonisolated; the session is released on main.
    @ObservationIgnored nonisolated(unsafe) private(set) var keyMonitor: Any?
    @ObservationIgnored nonisolated(unsafe) private(set) var storageObserver: NSObjectProtocol?
    @ObservationIgnored nonisolated(unsafe) private(set) var clickMonitor: Any?
    @ObservationIgnored private var lastKeyNs: UInt64 = 0
    /// Set by a scripted bench just before it edits the text view.
    @ObservationIgnored var nextKeystrokeNs: UInt64?
    @ObservationIgnored private var restarts: [Date] = []
    /// The window `restarts` are counted in (tests shrink it).
    nonisolated(unsafe) static var restartWindowSeconds: TimeInterval = 60
    /// Restarts since the last DONE: a host that dies on every compile but
    /// slowly (a malformed font that crashes it after a long compile) never
    /// fits three restarts in the minute, and must stop all the same.
    @ObservationIgnored private var restartsWithoutDone = 0
    /// `restart` gave up (`phase` `.failed`): the text at hand ends the
    /// engine, so the next edit tries once more (`textChanged`).
    @ObservationIgnored private var gaveUpOnText = false
    @ObservationIgnored private var stopping = false
    /// Bumped by every host launch and by `stop()`: an event or a HELLO
    /// exchange started for an earlier host (replaced, or stopped) carries
    /// an older number and is dropped (`hostEvent`, `connect`).
    @ObservationIgnored private(set) var hostGeneration = 0
    /// `FLASHTEX_V3_FAST_EDITS=0` turns the text-storage fast path off (A/B).
    @ObservationIgnored let fastEdits = ProcessInfo.processInfo.environment["FLASHTEX_V3_FAST_EDITS"] != "0"
    @ObservationIgnored let logDone = ProcessInfo.processInfo.environment["FLASHTEX_V3_LOG_DONE"] == "1"
    @ObservationIgnored var log: (String) -> Void = { FlashTeXLog.write("engine-v3: " + $0) }

    /// This session's number in the process (its project copy's name).
    @ObservationIgnored let serial: Int = EngineV3Session.takeSerial()
    nonisolated(unsafe) private static var nextSerial = 0
    nonisolated private static let serialLock = NSLock()
    nonisolated static func takeSerial() -> Int { serialLock.lock(); defer { serialLock.unlock() }; nextSerial += 1; return nextSerial }
    /// The project copy the host compiles (tests).
    var projectCopy: URL? { project?.root }
    /// Settings > "Smooth fonts in preview" (PreviewFontSmoothing.swift):
    /// handed to every raster (reader thread and view) as a value; a change
    /// redraws the pages on screen.
    @ObservationIgnored var smoothFonts: Bool {
        didSet {
            guard smoothFonts != oldValue else { return }
            rasterPlan.smoothFonts = smoothFonts
            view?.fontSmoothingChanged()
        }
    }
    /// Removed in `stop()` and deinit.
    @ObservationIgnored nonisolated(unsafe) private var fontSmoothingObserver: NSObjectProtocol?
    /// Settings > Performance changed (PerformanceMode.swift): the host is
    /// told (`PROFILE`). Removed in deinit.
    @ObservationIgnored nonisolated(unsafe) private var performanceObserver: NSObjectProtocol?

    /// `smoothFonts` nil: follow the Settings preference (the app's
    /// session); a value: fixed at it (tests).
    init(smoothFonts: Bool? = nil) {
        self.smoothFonts = smoothFonts ?? PreviewFontSmoothing.enabled
        rasterPlan.smoothFonts = self.smoothFonts
        delivery = EngineV3Delivery(EngineV3WeakRef(self))
        if smoothFonts == nil {
            fontSmoothingObserver = PreviewFontSmoothing.observe { [weak self] on in self?.smoothFonts = on }
        }
        performanceObserver = NotificationCenter.default.addObserver(forName: PerformanceMode.changed, object: nil, queue: .main) { [weak self] note in
            guard let mode = (note.userInfo?["mode"] as? String).flatMap(PerformanceMode.init(rawValue:)) else { return }
            MainActor.assumeIsolated { self?.performanceModeChanged(mode) }
        }
    }

    /// Tell the host the new performance mode (spec §6.9): it applies it
    /// between compiles. A host without `profile-v1` keeps its own.
    private func performanceModeChanged(_ mode: PerformanceMode) {
        guard let c = connection, c.offersProfiles else { return }
        do { try c.setProfile(mode.hostProfile); log("performance mode: \(mode.hostProfile)") } catch { log("PROFILE: \(error)") }
    }

    deinit {
        if let fontSmoothingObserver { NotificationCenter.default.removeObserver(fontSmoothingObserver) }
        if let performanceObserver { NotificationCenter.default.removeObserver(performanceObserver) }
        // A session released without `stop()` (its window's model went away):
        // nothing it installed may outlive it. Its host ends with it (the
        // process object terminates it in deinit, and the connection closes).
        if let storageObserver { NotificationCenter.default.removeObserver(storageObserver) }
        if let keyMonitor { NSEvent.removeMonitor(keyMonitor) }
        if let clickMonitor { NSEvent.removeMonitor(clickMonitor) }
        stallTimer?.invalidate()
    }

    // MARK: lifecycle

    /// This window is behind one that compiles: its host may run at
    /// background priority (`hostInBackground`; ProjectWindows.swift).
    var inBackground = false {
        didSet { if inBackground != oldValue { setHostPriority() } }
    }

    /// The host runs at background priority: this window is behind, and
    /// what the host still does (saves, preparation) nobody waits for. An
    /// opening or an edit's compile always runs at normal priority, where
    /// the host itself gives way with the pages out of view (`sched.rs`):
    /// in the background state a busy Mac holds it off the CPU (at a load
    /// average of 45, a 41-page deck opened in 36 to 50 s instead of 3).
    var hostInBackground: Bool { inBackground && settledGeneration == hostGeneration && !compiling && !toolsRunning }
    /// The host (`hostGeneration`) that finished a compile last.
    @ObservationIgnored private var settledGeneration = 0
    private func setHostPriority() { host?.background = hostInBackground }

    /// Restoring several windows: this one's host waits until the front
    /// window's first compile is done (`releaseStart`); its stored pages
    /// are on screen meanwhile.
    @ObservationIgnored private(set) var startHeld = false
    @ObservationIgnored private var heldStart = false

    func holdStart() { startHeld = true }

    /// Ends `holdStart`: starts what `start` was asked for meanwhile.
    func releaseStart() {
        guard startHeld else { return }
        startHeld = false
        if heldStart, let model { heldStart = false; start(model: model) }
    }

    /// Called once, on the main thread, after the next DONE, or when the
    /// host fails (`phase` `.failed`, no DONE comes) (ProjectWindows' restore order).
    @ObservationIgnored var afterNextDone: (() -> Void)?

    /// The window closed (`end`): nothing starts a host for it again
    /// (#2717). An outside edit of an included file restarted a ~200 MB
    /// host and compiled the whole document for every closed window.
    @ObservationIgnored private(set) var ended = false

    /// Starts the host (once) and compiles the model's documents.
    func start(model: ShellModel) {
        guard !ended else { return }
        self.model = model
        if startHeld {
            // Held (restore order): the stored pages now, the host later.
            heldStart = true
            if pages.isEmpty, snapshot == nil { showSnapshot(model: model) }
            return
        }
        stopping = false
        EngineV3MemoryPressure.shared.register(self)
        PerformanceAdvisor.shared.start() // suggests Low Memory under memory pressure (PerformanceMode.swift)
        if NSWorkspace.shared.isVoiceOverEnabled { EngineV3GlyphText.warmUp() } // VoiceOver's page text (EngineV3Accessibility.swift), off main; else loaded on first use

        if keyMonitor == nil {
            keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] e in
                // Only this window's keys: another project window's typing is not this session's latency.
                if let self, e.window == nil || e.window === self.view?.window { self.lastKeyNs = MonotonicClock.ns(fromUptimeSeconds: e.timestamp) }
                return e
            }
        }
        if clickMonitor == nil {
            // ⌘-click in the editor: forward search to the preview (after the
            // click has moved the caret).
            clickMonitor = NSEvent.addLocalMonitorForEvents(matching: .leftMouseDown) { [weak self] e in
                // (this window's editor only: every project window has a session)
                if e.modifierFlags.contains(.command), let self, let w = e.window, w === self.view?.window, let tv = w.firstResponder as? NSTextView,
                   tv.identifier == SourceEditorView.editorIdentifier, let v = e.window?.contentView?.hitTest(e.locationInWindow),
                   v === tv || v.isDescendant(of: tv) {
                    DispatchQueue.main.async { [weak self] in self?.model?.revealCaretInPreview() }
                }
                return e
            }
        }
        if storageObserver == nil {
            // One observer, in this order: the caret windows follow the edit
            // first, then the fast path may send it as a compile, whose new
            // window starts from the edited text (two observers would leave
            // the order to NotificationCenter).
            storageObserver = NotificationCenter.default.addObserver(forName: NSTextStorage.didProcessEditingNotification, object: nil, queue: nil) { [weak self] note in
                guard let storage = note.object as? NSTextStorage else { return }
                MainActor.assumeIsolated { self?.textStorageEdited(storage) }
            }
        }
        if pages.isEmpty, snapshot == nil {
            if openStartNs == nil { openStartNs = MonotonicClock.nowNs() }
            showSnapshot(model: model) // instant reopen: before the host even starts
        }
        switch phase {
        case .starting: return
        case .ready: compile(model: model, reason: "start"); return
        case .idle, .failed: break
        }
        launchHost()
    }

    /// The document's mode (EngineV3Mode.swift): the environment, the
    /// manifest's `[project] mode`, the main file's `% !TEX program` line.
    /// `activeText`: the active document's newest text (an edit the model
    /// has not stored yet).
    static func mode(_ model: ShellModel?, main: String, activeText: String? = nil) -> EngineV3Mode.Resolution {
        let text = model.flatMap { m -> String? in
            // the main file: the editor's newest text when it is open (and
            // active), else its own as the model has it, else from the disk
            // (a main file not open, say while a chapter is edited)
            let path = main.isEmpty ? m.activePath : main
            if let activeText, path == m.activePath { return activeText }
            if let d = m.documents.first(where: { $0.path == path }) { return d.text }
            return m.project.projectRoot.flatMap { Self.head(of: $0.appendingPathComponent(path)) }
        }
        let snapshot = model?.manifest.snapshot
        let warning = snapshot?.warnings.first { $0.key == "project.mode" }.map { "\($0.key): \($0.message)" }
        let r = EngineV3Mode.resolve(environment: ProcessInfo.processInfo.environment["FLASHTEX_MODE"],
                                     manifest: snapshot?.manifest.project.mode, manifestWarning: warning, mainText: text)
        // Nothing set the mode, and the document needs Unicode fonts (or the
        // project sets [fonts]): Unicode mode, decided in memory
        // (UnicodeFonts.swift; the retirement plan's S6, no previous engine).
        if r.source == "default", r.warning == nil, model?.unicodeRouting != nil {
            return EngineV3Mode.Resolution(mode: .unicode, format: EngineV3Mode.unicode.format, source: EngineV3Mode.detectedSource, warning: nil)
        }
        return r
    }

    /// The first 4 KB of a file, as text (the `% !TEX` lines are there).
    nonisolated static func head(of url: URL) -> String? {
        guard let h = try? FileHandle(forReadingFrom: url) else { return nil }
        defer { try? h.close() }
        return (try? h.read(upToCount: 4096)).flatMap { String(decoding: $0, as: UTF8.self) }
    }

    /// The mode a relaunch was decided for (`relaunchIfModeChanged`), which
    /// the host it starts uses: the editor's text it was decided from may
    /// not be the model's yet.
    @ObservationIgnored private var pendingMode: EngineV3Mode.Resolution?

    /// What could not be followed in choosing the mode (a `% !TEX program =
    /// lualatex` line, a manifest value this version does not know).
    private(set) var modeWarning: String?

    /// Relaunches the host when the document's mode no longer matches the
    /// running host's (a `% !TEX program` line or `[project] mode` changed,
    /// another project opened). Not counted as a crash.
    @discardableResult
    func relaunchIfModeChanged(model: ShellModel, activeText: String? = nil) -> Bool {
        guard let host else { return false }
        let want = Self.mode(model, main: mainFile, activeText: activeText)
        guard host.mode != want.mode || host.format != want.format else { return false }
        log("relaunching the host in \(want.mode.rawValue) mode (\(want.source))")
        pendingMode = want
        stopRunningCompile(statusNote: "starting again in \(want.mode == .unicode ? "Unicode" : "Classic") mode", firstError: nil)
        stalledTexts = nil
        return true
    }

    /// The running host's mode (tests and evidence).
    var hostMode: EngineV3Mode? { host?.mode }

    /// What the user's messages call the engine: "XeLaTeX" in Unicode
    /// mode, "pdfLaTeX" otherwise (the mode being started, else the host's).
    var engineName: String { (pendingMode?.mode ?? hostMode ?? .classic).formatName }

    /// What the preview says when the engine's program, which comes inside
    /// the app, is missing; `PreviewBlankState` gives it a download button.
    static let missingHostMessage = "Part of this copy of FlashTeX is missing. Reinstalling FlashTeX brings it back."

    /// How to build that program: for the log, since only a developer's own
    /// build lacks it for want of being built.
    static func missingHostBuildHint(_ mode: EngineV3Mode) -> String {
        mode == .unicode
            ? "build it (cd crates/flashtex-xetex && cargo build --release --bin flashtex-host-unicode) or set FLASHTEX_HOST_UNICODE / the \(EngineV3.hostPathKey).unicode default"
            : "build it (cargo build --release -p flashtex-engine --bin flashtex-host) or set FLASHTEX_HOST / the \(EngineV3.hostPathKey) default"
    }

    private func launchHost() {
        let mode = pendingMode ?? Self.mode(model, main: mainFile)
        pendingMode = nil
        if modeWarning != mode.warning { modeWarning = mode.warning }
        if let w = mode.warning { log("mode: \(w)") }
        guard let exe = EngineV3.locateHost(mode: mode.mode) else {
            log("no engine host for \(mode.mode.rawValue) mode: \(Self.missingHostBuildHint(mode.mode))")
            phase = .failed(Self.missingHostMessage)
            return
        }
        // No TeX Live and a bundle not downloaded yet: ask first (the host
        // would download it as it starts). The answer starts the host, or
        // the window says that compiling needs the TeX files (TeXMissingBanner).
        if case .ask(let config) = EngineV3Bundle.currentGate() {
            bundleConsentConfig = config
            environmentNote = "Waiting for your answer: download the TeX files?"
            log("waiting for the TeX files' download consent (no TeX Live)") // launch-check.sh reads it
            if !bundleConsentShown { bundleConsentShown = true }
            return
        }
        // Off main (a dead instance's copies can be many files): neither
        // races the host launched below (its pid file names this live app;
        // `killStaleHosts`) nor this session's copy (claims are serialized and
        // a claimed copy is this instance's: `EngineV3Mirror.claim`).
        let say = Self.logOnMain(self)
        Self.cleanupQueue.async {
            EngineV3HostProcess.killStaleHosts(log: say)
            EngineV3Mirror.removeAbandoned(log: say)
        }
        phase = .starting(since: Date())
        bundleProgressNote = nil
        environmentNote = EngineChoice.texLiveInstalled() || EngineV3Bundle.configured() == nil
            ? "Getting TeX ready. The first time takes a few seconds."
            : "Getting TeX ready. The first time, its files are downloaded."
        log("starting \(exe.path) (\(mode.mode.rawValue) mode: \(mode.source))")
        let ref = EngineV3WeakRef(self)
        hostGeneration &+= 1
        let generation = hostGeneration
        do {
            // A Live Share session (or a session copy) and an untrusted
            // project compile in a host launched confined; `compile`
            // relaunches when that changes.
            blockedReads = []
            forgetConfinement()
            let h = try EngineV3HostProcess(executable: exe, mode: mode.mode, format: mode.format, confineRoots: model.flatMap { confineRoots(for: $0) }) { event in
                EngineV3Session.onMain { ref.value?.hostEvent(event, generation: generation) }
            }
            host = h
            hostStarts += 1
        } catch {
            phase = .failed("could not start \(exe.lastPathComponent): \(error.localizedDescription)")
        }
    }

    /// The consent sheet's answer: download (and start the host), or not
    /// now (nothing compiles, and the window says so, with a Download
    /// button: owner ruling RQ20, EngineChoice.swift).
    func answerBundleConsent(_ download: Bool) {
        // The answer is for the bundle the sheet showed (its digest and source).
        if let config = bundleConsentConfig ?? EngineV3Bundle.configured() { EngineV3Bundle.setConsent(download, for: config) }
        bundleConsentShown = false
        log("TeX files download: \(download ? "allowed" : "not now")")
        if download {
            if phase == .idle, !stopping { launchHost() }
        } else {
            environmentNote = ""
            model?.engineV3BundleDeclined()
        }
    }

    /// The biber alert's answer: download (the host restarts allowed to
    /// fetch exactly the pinned biber, and the documents compile again), or
    /// not now (the bibliography stays as it is; asked again next time).
    func answerBiberConsent(_ download: Bool) {
        biberConsentShown = false
        log("biber download: \(download ? "allowed" : "not now")")
        guard download, let p = EngineV3Biber.currentPin() else { return }
        EngineV3Biber.setConsent(p)
        restart("biber download allowed")
    }

    func stop() {
        stopping = true
        stallTimer?.invalidate()
        stallTimer = nil
        stalledTexts = nil
        typesettingID = nil; toolsCycleID = nil; unanswered = [:]; explicitID = nil; explicitOnConnect = false
        if compileRunningLong { compileRunningLong = false }
        heldDuringExport = false
        finishExport(.failure(.failed("the preview was stopped")))
        // A pending page-snapshot save would write after the session (and,
        // in a test, after its cache setting) is gone.
        snapshotSave?.cancel()
        snapshotSave = nil
        projectWatcher = nil
        if editsWaiting { editsWaiting = false } // the next start sends every document again
        view?.dropAllTiles() // queued tile jobs skip undrawn; kept page rasters are freed
        // No rows of this session publish after it (a job in flight is dropped).
        problemsGeneration &+= 1; problemsClearTeX = true; problemsWaiting = nil
        dropHeldProblems()
        if let model, !model.engineV3Diagnostics.isEmpty { model.engineV3Diagnostics = [] }
        connection?.bye()
        connection = nil
        host?.terminate()
        host = nil
        hostGeneration &+= 1 // a HELLO still in flight is not adopted
        phase = .idle
        EngineV3MemoryPressure.shared.unregister(self)
        sentTexts = [:]; hostBytes = [:]; fastPending = []; fastAnchors = [:]; fastCheck = [:]; compiledTexts = [:]; fastSentID = [:]; caretWindows = [:]; caretWindow = nil
        renamedAway = []; sameTextCheck.checked([])
        dropPages()
        layoutRevision &+= 1
        if let keyMonitor { NSEvent.removeMonitor(keyMonitor) }
        keyMonitor = nil
        if let storageObserver { NotificationCenter.default.removeObserver(storageObserver) }
        storageObserver = nil
        if let fontSmoothingObserver { NotificationCenter.default.removeObserver(fontSmoothingObserver) }
        fontSmoothingObserver = nil
        if let clickMonitor { NSEvent.removeMonitor(clickMonitor) }
        clickMonitor = nil
    }

    /// The window closed (ProjectWindows.closed): stops the session, then,
    /// once the host has exited (on a utility queue, bounded), releases the
    /// project copy (`EngineV3Mirror.release`), so reopening the project in
    /// this run takes it over and compiles from its S₀, not from the format.
    func end() {
        ended = true
        let copy = project, host = self.host
        stop()
        project = nil
        guard let copy else { return }
        Self.releaseQueue.async {
            let deadline = Date().addingTimeInterval(15)
            while host?.isRunning == true, Date() < deadline { usleep(20_000) }
            guard host?.isRunning != true else { return } // still writing it: kept, as an exited instance's would be at the next launch
            copy.release()
        }
    }

    nonisolated static let releaseQueue = DispatchQueue(label: "flashtex.engine-v3.release", qos: .utility)

    /// The host died or the connection broke: start another (bounded), keep
    /// the pages on screen as stale until the new host sends them.
    // MARK: the stall bound (gap A15)

    /// TeX stops a superseded or cancelled compile only at a page or segment
    /// checkpoint, so an endless loop before one (`\def\x{\x}\x`) holds the
    /// engine for good and every later edit queues behind it. pdflatex would
    /// run until killed; the old engine's path had a 10 s bound. Here
    /// (`EngineV3StallBound`): while the host is typesetting a compile (its
    /// STARTED came, its DONE not yet) and runs no external tool, and works
    /// for the bound without sending anything (1 min of processor time after
    /// a keystroke, 5 min for ⌘B), the host is stopped and started again, the
    /// pane says why, and the text that looped is not compiled again until an
    /// edit or ⌘B. Processor time, because on a busy Mac, or in a window
    /// behind (`inBackground`), a healthy opening gets so little of it that
    /// its first page can take minutes. The pane also offers Stop Compile
    /// while a compile runs long.
    @ObservationIgnored private var lastHostActivityNs: UInt64 = 0
    /// The host's processor time when the bound first saw it silent after
    /// the message at `activityNs`.
    @ObservationIgnored private var silentSince: (activityNs: UInt64, cpuSeconds: Double)?
    /// Invalidated in `stop()` and deinit (the run loop keeps a repeating timer until then).
    @ObservationIgnored nonisolated(unsafe) private(set) var stallTimer: Timer?
    /// After a stop: the texts that looped. The restarted host's opening
    /// compile is held while the editor still has them (an edit or ⌘B compiles).
    @ObservationIgnored private var stalledTexts: [String: String]?
    /// The compile the host is typesetting: its STARTED came, its DONE not yet.
    @ObservationIgnored private(set) var typesettingID: Int?
    /// The compile id of the tool cycle running: from its first TOOL `run`
    /// to its `settled`, or until a newer client compile starts (a cycle a
    /// newer compile superseded may never settle), or the host restarts.
    /// Observed: the status bar says the document is still compiling (ShellChrome).
    private(set) var toolsCycleID: Int? {
        didSet { if toolsCycleID != oldValue { setHostPriority() } }
    }
    /// The newest client compile (not a tools follow-up) whose STARTED came.
    @ObservationIgnored private var newestClientStartedID = 0
    /// Bibtex, biber or makeindex, and the compiles they cause, run (silent phases are normal).
    var toolsRunning: Bool { toolsCycleID != nil }
    /// What the status bar says of the tools: `toolNote`, else that TeX
    /// compiles again with what they wrote, until the last of those passes.
    var toolsStatus: String? { toolNote ?? (toolsRunning ? "Compiling again\u{2026}" : nil) }
    /// Send times of the compiles not yet answered by a DONE (Stop Compile:
    /// measured from the oldest; typing's superseded compiles are answered).
    @ObservationIgnored private var unanswered: [Int: UInt64] = [:]
    /// `PROGRESS` frames received (tests, evidence). `FLASHTEX_V3_NO_PROGRESS=1`
    /// (tests) does not accept `progress-v1`, as an older app.
    @ObservationIgnored private(set) var progressFrames = 0
    /// The last ⌘B compile sent: the long bound applies until a DONE reaches it.
    @ObservationIgnored private var explicitID: Int?
    /// A compile has run for more than 2 s: the pane shows Stop Compile.
    private(set) var compileRunningLong = false
    /// ⌘B pressed while the host restarts after a stop: its first compile is that ⌘B.
    @ObservationIgnored private var explicitOnConnect = false

    private func armStallBound() {
        guard stallTimer == nil else { return }
        let t = Timer(timeInterval: 1, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.checkStall() } }
        RunLoop.main.add(t, forMode: .common)
        stallTimer = t
    }

    /// The explicit (⌘B) bound applies: a ⌘B compile is still out.
    var explicitCompileOut: Bool { explicitID.map { $0 > lastDoneID } ?? false }

    func checkStall(nowNs: UInt64 = MonotonicClock.nowNs()) {
        checkUserStop(nowNs: nowNs)
        let long = compiling && unanswered.values.min().map { Double(nowNs &- $0) / 1e9 > 2 } == true
        if compileRunningLong != long { compileRunningLong = long }
        guard connection != nil else { return }
        let explicit = explicitCompileOut
        let typesetting = compiling && typesettingID != nil
        let silent = Double(nowNs &- lastHostActivityNs) / 1e9
        let worked = typesetting ? workInSilence(silentSeconds: silent) : 0
        guard EngineV3StallBound.shouldStop(typesetting: typesetting, toolsRunning: toolsRunning, exporting: exportRunning,
                                            explicit: explicit, workedSeconds: worked, silentSeconds: silent) else { return }
        let limit = EngineV3StallBound.seconds(explicit: explicit)
        let why = worked > limit ? "no output in \(EngineV3StallBound.describe(limit)) of work (an endless loop?)"
            : "no output for \(EngineV3StallBound.describe(EngineV3StallBound.silentLimit(explicit: explicit)))"
        let next = EngineV3StallBound.describe(EngineV3StallBound.seconds(explicit: true))
        log("stopping the host while typesetting: \(why); \(Int(worked)) s of processor time, silent for \(Int(silent)) s")
        // The text was edited while it ran: what looped is the text before
        // that edit, so the text at hand compiles on the fresh host.
        if let t = typesettingID, lastSentID > t {
            stopRunningCompile(statusNote: "starting again: \(why) on the text before your last edit", firstError: nil)
            stalledTexts = [:] // (no text is held; a ⌘B while the host starts still gets its long limit, `compileNow`)
            return
        }
        stopRunningCompile(statusNote: "stopped · \(why) · ⌘B compiles with a \(next) limit",
                           firstError: "TeX did not finish: \(why). The compile was stopped. Compile Again allows up to \(next).")
    }

    /// The processor time the host has used since its last message, read by
    /// each check: at most a check's interval too little. The wall-clock time
    /// where the system does not say.
    private func workInSilence(silentSeconds: Double) -> Double {
        guard let cpu = host?.cpuSeconds else { return silentSeconds }
        // (less than before: another host, or its engine's process ended)
        if let from = silentSince, from.activityNs == lastHostActivityNs, cpu >= from.cpuSeconds { return cpu - from.cpuSeconds }
        silentSince = (lastHostActivityNs, cpu)
        return 0
    }

    static let userStoppedNote = "stopped · ⌘B to compile again"
    /// The newest compile a Stop Compile cancelled, while its `DONE` is out.
    @ObservationIgnored private var userStoppedID: Int?

    /// Stop Compile (the pane's button, Compile ▸ Stop Compile, ⌘.): the user
    /// ends a compile that runs too long. It is cancelled in the host, which
    /// keeps its checkpoints, so the next edit is incremental again (#2755:
    /// stopping the host made the next edit of a 1,152-page book a cold
    /// double run, 44.5 s instead of 16 s). The preview shows it stopped at
    /// once. A cancelled run finishes its page first; one that stays silent
    /// (no page, no heartbeat) for `stopSilenceSeconds`, such as an endless
    /// loop, stops the host as before (`checkStall`).
    func stopCompile() {
        guard compiling else { return }
        log("compile stopped by the user")
        guard let c = connection, let newest = unanswered.keys.max() else {
            stopRunningCompile(statusNote: Self.userStoppedNote, firstError: nil)
            return
        }
        let ids = unanswered.keys.sorted()
        Self.sendQueue.async { for id in ids { try? c.cancel(id: id) } } // after the COMPILEs queued before
        userStoppedID = newest
        compiling = false
        compileRunningLong = false
        explicitID = nil
        statusNote = Self.userStoppedNote
        firstError = nil
        heldDuringExport = false
        finishExport(.failure(.failed("the compile was stopped"))) // an export waiting for this compile must not hang
    }

    /// How long a stopped compile may stay silent before the host is stopped.
    static var stopSilenceSeconds: Double { EngineV3StallBound.override.map { $0 * 2 } ?? 3 }

    /// A Stop Compile still waiting for its cancelled run: done when its
    /// `DONE` came; the host stopped when the run is silent too long.
    private func checkUserStop(nowNs: UInt64) {
        guard let stopped = userStoppedID else { return }
        if !unanswered.keys.contains(where: { $0 <= stopped }) { userStoppedID = nil; return }
        guard Double(nowNs &- lastHostActivityNs) / 1e9 > Self.stopSilenceSeconds else { return }
        userStoppedID = nil
        let silent = EngineV3StallBound.describe(Self.stopSilenceSeconds)
        log("the stopped compile sent nothing for \(silent): stopping the host")
        // A compile sent since (an edit) runs on a fresh host; else the host
        // is stopped as Stop Compile did before, and its texts wait for ⌘B.
        if compiling { restart("the stopped compile sent nothing for \(silent)") }
        else { stopRunningCompile(statusNote: Self.userStoppedNote, firstError: nil) }
    }

    /// Ends the running compile by stopping the host (TeX cannot be
    /// interrupted between checkpoints) and starts a fresh one, not counted
    /// as a crash; the texts it ran on wait for an edit or ⌘B.
    private func stopRunningCompile(statusNote note: String, firstError error: String?) {
        stalledTexts = model.map { Dictionary($0.documents.map { ($0.path, $0.text) }, uniquingKeysWith: { a, _ in a }) }
        compiling = false
        compileRunningLong = false
        typesettingID = nil
        toolsCycleID = nil
        unanswered = [:]
        explicitID = nil
        statusNote = note
        firstError = error
        countsGeneration &+= 1 // (a DONE's recount on its way would set it again)
        heldDuringExport = false
        finishExport(.failure(.failed("the compile was stopped"))) // an export waiting for this compile must not hang
        connection?.bye()
        connection = nil
        host?.terminate()
        host = nil
        sentTexts = [:]; hostBytes = [:]; fastPending = []; fastAnchors = [:]; fastCheck = [:]; compiledTexts = [:]; fastSentID = [:]; caretWindows = [:]; caretWindow = nil
        guard !stopping, phase != .idle else { return }
        phase = .idle
        launchHost()
    }

    private func restart(_ why: String) {
        heldDuringExport = false // the restart sends every document again
        typesettingID = nil; if toolsCycleID != nil { toolsCycleID = nil }; unanswered = [:]; newestClientStartedID = 0 // the stall bound's view of the old host
        finishExport(.failure(.failed("the preview stopped (\(why))")))
        connection = nil
        host?.terminate()
        host = nil
        guard !stopping, phase != .idle else { return }
        restarts = restarts.filter { $0.timeIntervalSinceNow > -Self.restartWindowSeconds } + [Date()]
        restartsWithoutDone += 1
        guard restarts.count <= 3, restartsWithoutDone <= 3 else {
            log("not restarting the host: \(why)")
            gaveUpOnText = true
            phase = .failed("The preview stopped repeatedly on this text. Your next edit, or ⌘B, starts it again.")
            return
        }
        log("restarting the host: \(why)")
        sentTexts = [:]; hostBytes = [:]; fastPending = []; fastAnchors = [:]; fastCheck = [:]; compiledTexts = [:]; fastSentID = [:]; caretWindows = [:]; caretWindow = nil
        newText = IndexSet(); sentPages = IndexSet(); toolsShowChange = false
        markStale(Set(pages.keys))
        phase = .idle
        launchHost()
    }

    private func hostEvent(_ e: EngineV3HostProcess.Event, generation: Int) {
        // A replaced or stopped host's events: its log lines still show,
        // nothing else applies (its `.listening` would connect to it).
        guard generation == hostGeneration, host != nil else {
            if case .line(let l) = e { log(l) }
            return
        }
        switch e {
        case .line(let l):
            log(l)
        case .bundleProgress(let what, let name, let done, let total):
            let note = EngineV3Bundle.progressText(what: what, name: name, done: done, total: total)
            if bundleProgressNote != note { bundleProgressNote = note }
        case .prepared(let j):
            bundleProgressNote = nil
            var texlive = j["texlive"]?.string ?? "no TeX Live found"
            if j["texlive"]?.string == nil, let b = j["bundle"], b["active"]?.bool == true, let d = b["digest"]?.string {
                texlive = "none; TeX files from the bundle \(d.prefix(12))…"
            }
            let formats = (j["formats"]?.array ?? []).map { f in
                "\(f["name"]?.string ?? "?") \(f["status"]?.string ?? "?")\(f["error"]?.string.map { ": " + $0 } ?? "")"
            }.joined(separator: ", ")
            environmentNote = "TeX Live: \(texlive) — format \(formats)"
            let failed = (j["formats"]?.array ?? []).contains(where: { $0["status"]?.string == "failed" })
            if failed {
                phase = .failed("The \(engineName) format could not be prepared: \(formats)")
            }
            // No TeX Live and no format: the window says that compiling
            // needs the TeX files or TeX Live (RQ20, EngineChoice.swift).
            if EngineChoice.hostLacksTeXLive(DL3JSONView(texlive: j["texlive"]?.string, formatFailed: failed)) {
                model?.engineV3HostLacksTeXLive()
            }
        case .listening(let socket):
            connect(socket: socket, generation: generation)
        case .exited(let pid, let status):
            log("host \(pid) exited with status \(status)")
            guard pid == host?.pid else { return } // an earlier host, already replaced
            if case .failed = phase { host = nil; connection = nil; return }
            restart("its typesetting program quit, status \(status)")
        }
    }

    /// HELLO off the main thread, adopted on main only while the host that
    /// said it was listening is still this session's (`generation`): a
    /// connection that finishes after `stop()` or a restart is closed, and
    /// its failure restarts nothing (the restart already happened).
    private func connect(socket: String, generation: Int) {
        let ref = EngineV3WeakRef(self)
        let plan = rasterPlan
        let profile = PerformanceMode.current.hostProfile // Settings > Performance (spec §6.9)
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                let c = try DL3Connection(socketPath: socket, client: "FlashTeX (engine-v3 preview)", accept: DL3.previewAccept + (ProcessInfo.processInfo.environment["FLASHTEX_V3_NO_PROGRESS"] == "1" ? [] : [DL3.progressCapability]), profile: profile)
                let reader = EngineV3Reader(cache: .shared, plan: plan)
                let delivery = EngineV3Delivery(ref)
                c.start(onTimedEvent: { ev, timing in
                    guard let out = reader.handle(ev, timing: timing) else { return }
                    delivery.post(out, connection: c)
                }, onClose: { err in
                    EngineV3Session.onMain { ref.value?.closed(err, connection: c) }
                })
                EngineV3Session.onMain {
                    guard let self = ref.value, generation == self.hostGeneration, self.host != nil else { c.bye(); return }
                    self.adopt(c)
                    if case .failed = self.phase {} else { self.phase = .ready }
                    self.log("connected: \(c.hello["server"]?.string ?? "?"), \(c.hello["engine"]?.string ?? "?")")
                    if let model = self.model {
                        let explicit = self.explicitOnConnect
                        self.explicitOnConnect = false
                        self.compile(model: model, reason: explicit ? "explicit" : "open")
                    }
                }
            } catch {
                EngineV3Session.onMain {
                    guard let self = ref.value, generation == self.hostGeneration else { return }
                    self.restart("could not connect: \(error)")
                }
            }
        }
    }

    /// The connected host and what it offers (HELLO `capabilities`).
    private func adopt(_ c: DL3Connection) {
        connection = c
        let caps = c.hello["capabilities"]?.array ?? []
        hostOffersDiagV1 = caps.contains(.string(DL3Diag.capability))
        hostHonoursHaltOnError = caps.contains(.string(DL3CompileRequest.haltOnErrorCapability))
        hostOffersTrim = caps.contains(.string(DL3.trimCapability))
        hostTakesAttend = caps.contains(.string(DL3.attendCapability))
        attend.reset()
    }

    /// Tests: a connection to a stand-in host, adopted as `connect` does.
    func adoptForTesting(_ c: DL3Connection) { adopt(c) }

    /// Tests: the same with `model`, ready, as if its compiles had sent the texts `sent`.
    func adoptForTesting(_ c: DL3Connection, model: ShellModel, sent: [String: String]) {
        self.model = model
        adopt(c)
        phase = .ready
        sentTexts = sent
    }

    private func closed(_ err: DL3Error?, connection c: DL3Connection) {
        guard c === connection else { return }
        log("connection closed\(err.map { ": \($0)" } ?? "")")
        restart("it lost its connection\(err.map { ": \($0)" } ?? "")")
    }

    // MARK: edits → COMPILE

    /// The editor's text storage changed: the caret windows follow the edit,
    /// then the fast path may send it (`storageObserver`, one observer so
    /// the order is this one).
    private func textStorageEdited(_ storage: NSTextStorage) {
        caretStorageEdited(storage)
        if fastEdits { storageEdited(storage) }
    }

    /// An edit in this window's editor: every caret window follows it
    /// (EngineV3CaretPlace.Window), whatever path the edit then takes. The
    /// whole text replaced (`tv.string = …`: a reload, a restored snapshot,
    /// another document shown) leaves no edit to follow: every window is
    /// invalid, and the texts are compared until the next compile's window.
    private func caretStorageEdited(_ storage: NSTextStorage) {
        guard storage.editedMask.contains(.editedCharacters), let model,
              let tv = storage.layoutManagers.first?.textContainers.first?.textView,
              tv.identifier == SourceEditorView.editorIdentifier, let w = tv.window, w === view?.window else { return }
        caretStorage = storage
        let r = storage.editedRange, delta = storage.changeInLength, length = storage.length, path = model.activePath
        let whole = r.location == 0 && r.length == length
        // A replaced text is not the editor's own edit: the model's next
        // text is taken as from outside it (safe: compared, never drifting).
        // Nor is an input method's marked text, which the model takes only
        // at the commit (its own storage edit, without marked text): a
        // model text arriving mid-composition comes from outside.
        if tv.hasMarkedText() { caretEditorEdited = false } else if !whole { caretEditorEdited = true }
        func follow(_ w: inout EngineV3CaretPlace.Window) {
            if w.path == path, !whole { w.edit(newRange: r, delta: delta, length: length) } else { w.invalid = true }
        }
        for k in Array(caretWindows.keys) { follow(&caretWindows[k]!) }
        if caretWindow != nil { follow(&caretWindow!) }
    }

    /// The model takes a new text for the active document (`textChanged`).
    /// From the editor (its storage was edited first), the editor and the
    /// model agree again. From outside it (nothing edited the storage), the
    /// editor shows another text until it is replaced: the active
    /// document's windows are invalid, and so are those of compiles sent
    /// before the editor next gives the model a text.
    private func caretModelTextChanged(model: ShellModel, text: String) {
        defer { caretEditorEdited = false }
        if caretEditorEdited { caretEditorOutOfStep = false; return }
        let path = model.activePath
        // The same bytes again (the model ignores them): nothing changed.
        if let doc = model.documents.first(where: { $0.path == path }), doc.text.sameBytes(as: text) { return }
        caretEditorOutOfStep = true
        for k in Array(caretWindows.keys) where caretWindows[k]!.path == path { caretWindows[k]!.invalid = true }
        if caretWindow?.path == path { caretWindow!.invalid = true }
    }

    /// Fast path: the editor's text storage changed. The change goes to the
    /// host as a byte splice at once, before the editor's own processing
    /// (syntax colouring, gutter, the model's copy of the text): measured
    /// 11.5 ms of 34 at 1,000 pages when the hook sat in `updateActiveText`.
    /// Only for typing in the main editor (a key event, or the bench's
    /// stamp), outside an input-method composition, for a small edit of the
    /// active document; everything else takes the slow path, and the slow
    /// path checks the fast path's byte count and resends the buffer if
    /// they ever disagree.
    private func storageEdited(_ storage: NSTextStorage) {
        // Only this window's LaTeX editor: the notification comes for every
        // text storage of the app (a search field, another window's editor),
        // none of which holds the text the host has.
        guard storage.editedMask.contains(.editedCharacters),
              let tv = storage.layoutManagers.first?.textContainers.first?.textView,
              tv.identifier == SourceEditorView.editorIdentifier, let w = tv.window, w === view?.window else { return }
        problemHold.editor = tv
        problemHold.lastEditNs = MonotonicClock.nowNs()
        // A change of this editor's text the fast path does not send leaves
        // its anchors stale.
        let r = storage.editedRange, delta = storage.changeInLength
        var sent = false
        defer {
            if !sent {
                fastAnchors = [:]
                let whole = r.location == 0 && r.length == storage.length
                hostStep.missed(r, delta: delta, marked: tv.hasMarkedText(), whole: whole && hostHasText(of: storage, in: tv))
                if tv.hasMarkedText() { scheduleSameTextCheck() } // given up, it ends in no edit and no compile
            }
        }
        guard hostStep.allows(r, delta: delta) else { return }
        guard phase == .ready, connection != nil, let model, model.engineV3Enabled, model.autoCompile, !exportRunning,
              !tv.hasMarkedText() else { return }
        // Live Share: the fast path never sends to a host whose confinement
        // no longer matches (a session just started); the slow path, a few
        // milliseconds later, relaunches it first.
        guard fastPathAllowed(model: model) else { return }
        let typing = nextKeystrokeNs != nil || NSApp.currentEvent?.type == .keyDown
        let path = model.activePath
        // A key can arrive between a tab switch and the editor showing the new tab.
        if let shown = (tv.delegate as? SourceEditorView.Coordinator)?.lastDocumentID, shown != model.editorDocumentIdentity { return }
        guard typing, let base = hostBytes[path], sentTexts[path] != nil || fastPending.contains(path) else { return }
        guard let project, project.exists, recreatingCopy !== project else { return } // the slow path re-creates it
        let oldLength = r.length - delta
        guard r.location != NSNotFound, r.length <= 4096, oldLength >= 0, oldLength <= 4096 else { return }
        let now = MonotonicClock.nowNs()
        let text = storage.mutableString
        let insert = text.substring(with: r)
        let (prefix, delete, total, anchors) = EngineV3Edits.fastSplice(text: text, edited: r, delta: delta, base: base,
                                                                        anchors: fastAnchors[path])
        guard delete >= 0, prefix + delete <= base,
              hostStep.agrees(held: fastPending.contains(path) ? nil : sentTexts[path], prefix: prefix, units: oldLength, delete: delete) else { return }
        sent = true
        hostStep.sent(shown: true)
        fastAnchors = [path: anchors]
        // What the slow path checks the model's text against (bytes, not a
        // count: a wrong offset with the right total would go unseen).
        let back = r.location - max(0, r.location - 16)
        var c0 = r.location - back
        if c0 > 0 { c0 = text.rangeOfComposedCharacterSequence(at: c0).location }
        let around = text.substring(with: NSRange(location: c0, length: NSMaxRange(r) - c0))
        let aroundBytes = Array(around.utf8)
        fastCheck[path] = (prefix + insert.utf8.count - aroundBytes.count, aroundBytes)
        let key = consumeKeystroke(now: now)
        var req = request(model: model)
        req.edits = [DL3CompileRequest.Edit(path: path, offset: prefix, delete: delete, insert: insert)]
        hostBytes[path] = total
        fastPending.insert(path)
        send(req, keystrokeNs: key, editNs: now, path: path)
        attend.typed(.init(path: path, utf16: NSMaxRange(r)))
        fastSentID[path] = req.id
        fastEditsSent &+= 1
    }

    /// Whether the host was sent, for the document the editor shows, the text
    /// it now shows whole (a tab switch, a reload). Not when that document
    /// was changed while hidden (a rename, Replace All) and no compile has
    /// taken it yet: the first key would be spliced into the old text, and
    /// with a change of the same length nothing told the two apart until the
    /// host's files were next compared. One comparison at each replaced text,
    /// none at a key.
    private func hostHasText(of storage: NSTextStorage, in tv: NSTextView) -> Bool {
        guard let model else { return false }
        if let shown = (tv.delegate as? SourceEditorView.Coordinator)?.lastDocumentID, shown != model.editorDocumentIdentity { return false }
        let path = model.activePath
        // (by the model's text, which a text replaced whole comes from, and
        // the storage's length: its string is not copied out)
        guard !fastPending.contains(path), let held = sentTexts[path] else { return false }
        return held.sameBytes(as: model.activeText) && held.utf16.count == storage.length
    }

    /// The roots a host compiling `model`'s project must be confined to, or
    /// nil when it need not be (no Live Share session, not a session copy).
    static func confineRoots(_ model: ShellModel) -> [String]? {
        guard model.liveShare.forcesPinnedCompile(root: model.project.projectRoot) else { return nil }
        return [model.project.projectRoot?.resolvingSymlinksInPath().path].compactMap { $0 }
    }

    /// The roots the host compiling `model`'s project must be confined to:
    /// Live Share's (`confineRoots(_:)`), else an untrusted project's
    /// (`untrustedRoots`), else nil (pdfTeX's own rules, exactly).
    func confineRoots(for model: ShellModel) -> [String]? {
        if sessionPinned(model) { return Self.confineRoots(model) }
        guard let root = model.project.projectRoot else { return nil }
        // The walk's decision applies to the project it was made for.
        let decided: Bool? = !trustPending && project?.source == root ? projectTrusted : nil
        if decided == true { return nil } // (at every key typed: before the main file is looked for)
        let main = root.appendingPathComponent(Self.mainFile(model: model))
        guard Self.wantsUntrustedConfinement(root: root, main: main, decided: decided) else { return nil }
        if decided != nil, let u = untrusted, u.root == root, u.main == main, u.files == trustSharedFiles { return u.roots }
        confinementLookups &+= 1
        // A shared folder: the files the decision found the document reads,
        // else (not decided yet) the main file alone.
        let shared = EngineV3Trust.isShared(root) ? (decided != nil ? trustSharedFiles ?? [main] : [main]) : nil
        let roots = Self.untrustedRoots(projectRoot: root, sharedFiles: shared)
        if decided != nil { untrusted = (root, main, trustSharedFiles, roots) }
        return roots
    }

    /// `forcesPinnedCompile` for `model`'s project, asked up to three times
    /// at every key: where the folder lies is looked up on disk once.
    private func sessionPinned(_ model: ShellModel) -> Bool {
        if model.liveShare.isActive { return true }
        guard let root = model.project.projectRoot else { return false }
        if let c = sessionCopy, c.root == root { return c.isCopy }
        confinementLookups &+= 1
        let isCopy = model.liveShare.forcesPinnedCompile(root: root)
        sessionCopy = (root, isCopy)
        return isCopy
    }

    /// What the file system said of the project's confinement (whether it is
    /// a Live Share copy; an untrusted project's roots, for which TeX Live is
    /// searched for in some twenty folders). Kept while typing, and looked up
    /// again at every other compile (`forgetConfinement`): each key of a
    /// downloaded project read `/etc/paths` and listed TeX Live's folders.
    @ObservationIgnored private var sessionCopy: (root: URL, isCopy: Bool)?
    @ObservationIgnored private var untrusted: (root: URL, main: URL, files: [URL]?, roots: [String])?
    /// Times the file system was asked (tests).
    @ObservationIgnored private(set) var confinementLookups = 0

    private func forgetConfinement() {
        sessionCopy = nil
        untrusted = nil
    }

    /// Whether a project's compiles are read-confined because it is not
    /// trusted (Commander ruling, lane TRANSFER-AUDIT): a quarantined
    /// download, a received project or a Live Share copy edited by a
    /// guest, until the user trusts it (EngineV3Trust: per project,
    /// persisted). The app compiles a project as soon as it is opened,
    /// which pdflatex never does unasked, so a project must not read
    /// `~/.ssh` or `~/Library` into its PDF before anyone chose to run it.
    /// `decided`: the walk's decision for this project, nil before it: then
    /// the records decide (a quarantined folder or main file not on record
    /// is untrusted), so the first compile is confined too. A project made
    /// here or cloned with git has no quarantine and is never confined.
    nonisolated static func wantsUntrustedConfinement(root: URL, main: URL?, decided: Bool?,
                                                      store: EngineV3Trust.Store = .current) -> Bool {
        if let decided { return !decided }
        return !EngineV3Trust.isTrusted(root: root, main: main, store: store)
    }

    /// What an untrusted project's compiles may read besides the job's and
    /// output folders and the distribution's own trees: the project folder,
    /// the TeX Live tree, the app's own resources and the system's font
    /// folders. Never the home folder. The host gets
    /// `FLASHTEX_CONFINE_SEARCH=roots` with these
    /// (`EngineV3HostProcess.confinedEnvironment`), so a file the TeX search
    /// paths find must lie in one of them or in the trees texmf.cnf names for
    /// the distribution (the engine's `search_trees`): the directories of the
    /// user's `TEXINPUTS` and `TEXMFHOME` (`~/Library/texmf`) are not read
    /// (#2026 review, finding 2).
    /// `sharedFiles`: the project's root is a shared folder (a lone file in
    /// Downloads, `EngineV3Trust.isShared`): only these files of it, never
    /// the whole folder, whose other files the copy links too (#2026
    /// review, finding 1).
    nonisolated static func untrustedRoots(projectRoot: URL, sharedFiles: [URL]? = nil) -> [String] {
        var roots = sharedFiles.map { $0.map { $0.resolvingSymlinksInPath().path } } ?? [projectRoot.resolvingSymlinksInPath().path]
        if let tl = texLiveRoot() { roots.append(tl) }
        if let res = Bundle.main.resourceURL { roots.append(res.resolvingSymlinksInPath().path) }
        roots += ["/System/Library/Fonts", "/Library/Fonts"]
        roots.append((NSHomeDirectory() as NSString).appendingPathComponent("Library/Fonts"))
        var out: [String] = []
        for r in roots where !out.contains(r) { out.append(r) }
        return out
    }

    /// Whether `roots` are an untrusted project's (`untrustedRoots`), not a
    /// Live Share session's (the project alone).
    nonisolated static func areUntrustedRoots(_ roots: [String]?) -> Bool { roots?.contains("/System/Library/Fonts") == true }

    /// The TeX Live tree the engine uses: the year folder above the first
    /// `kpsewhich` it would find (EngineChoice.texLiveCandidates), links
    /// resolved (`/Library/TeX/texbin` is a link chain into it).
    nonisolated static func texLiveRoot(environment env: [String: String] = ProcessInfo.processInfo.environment) -> String? {
        for dir in EngineChoice.texLiveCandidates(environment: env) {
            let k = URL(fileURLWithPath: dir).appendingPathComponent("kpsewhich")
            guard FileManager.default.isExecutableFile(atPath: k.path) else { continue }
            let real = k.resolvingSymlinksInPath()
            // <root>/bin/<arch>/kpsewhich
            let root = real.deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            guard root.path != "/", FileManager.default.fileExists(atPath: root.appendingPathComponent("texmf-dist").path) else { return nil }
            return root.path
        }
        return nil
    }

    /// The Problems rows' code for a read confinement refused (the row's
    /// "Trust This Project" action, DiagnosticsPanel).
    nonisolated static let untrustedReadCode = "untrusted-read"

    /// One Problems row per read the confined host refused (its
    /// `refusals()` lines: `name`, or `name<TAB>where it led`).
    nonisolated static func blockedReadProblems(_ lines: [String]) -> [RuntimeV1.Diagnostic] {
        lines.map { line in
            let parts = line.split(separator: "\t", maxSplits: 1).map(String.init)
            let name = parts.first ?? line
            let led = parts.count > 1 ? " (it leads to \(parts[1]))" : ""
            return RuntimeV1.Diagnostic(severity: .warning,
                                        message: "Blocked reading \(name)\(led): this project came from another computer and is not trusted yet.",
                                        source: nil, recovery: nil, code: untrustedReadCode)
        }
    }

    /// Relaunches the host when its confinement no longer matches the
    /// project's (a session started or ended, another project opened);
    /// leaving confinement clears the copy's output folder, so nothing a
    /// session's text wrote (an `.aux` with `\write18` in it, say) is read
    /// by the next, possibly trusted, compile. Not counted as a crash.
    @discardableResult
    func relaunchIfConfinementChanged(model: ShellModel) -> Bool {
        guard let host else { return false }
        let want = confineRoots(for: model)
        guard host.confineRoots != want else { return false }
        // Live Share confines to the project alone; trust adds the TeX tree and fonts.
        let why = sessionPinned(model) || (host.confined && !Self.areUntrustedRoots(host.confineRoots)) ? "Live Share" : "project trust"
        log("relaunching the host \(want == nil ? "unconfined" : "confined") (\(why))")
        if host.confined, want == nil { clearOutputAfterSession() }
        blockedReads = []
        stopRunningCompile(statusNote: "restarting the engine for \(why)", firstError: nil)
        stalledTexts = nil
        return true
    }

    /// Empties the project copy's output folder (`.aux`, `.toc`, ...).
    func clearOutputAfterSession() {
        guard let out = project?.output else { return }
        let fm = FileManager.default
        for name in (try? fm.contentsOfDirectory(atPath: out.path)) ?? [] {
            try? fm.removeItem(at: out.appendingPathComponent(name))
        }
        outputClearedForSession &+= 1
    }

    /// Times `clearOutputAfterSession` ran (tests and evidence).
    private(set) var outputClearedForSession = 0

    /// The fast path sends only to a host confined exactly as `model`'s
    /// project needs (the race of a keystroke right after a session starts),
    /// and only with trust decided: a pending decision (the project's file
    /// set changed) is made by the walk the slow path starts, whose compile
    /// sends the typed text. The fast path skipped it and sent every key
    /// with external tools off, so makeindex and bibtex stopped until ⌘B
    /// (#2763).
    func fastPathAllowed(model: ShellModel) -> Bool {
        guard !trustPending, let host else { return false }
        return host.confineRoots == confineRoots(for: model)
    }

    /// The project copy's output folder (tests).
    var outputDirectory: URL? { project?.output }

    /// The name TeX gives the document's run and its files (`crop` for `crop.dtx`).
    var jobName: String { DL3CompileRequest.jobName(main: mainFile, root: project?.root) }

    /// Whether the running host is confined (tests and evidence).
    var hostConfineRoots: [String]?? { host.map(\.confineRoots) }

    /// The model's new text holds the fast path's last splice where it sent
    /// it (`fastCheck`), byte for byte.
    nonisolated static func fastCheckHolds(_ check: (offset: Int, bytes: [UInt8])?, _ text: String) -> Bool {
        guard let check else { return true }
        let u = text.utf8
        guard check.offset >= 0, check.offset + check.bytes.count <= u.count else { return false }
        if let ok = u.withContiguousStorageIfAvailable({ b in b[check.offset ..< check.offset + check.bytes.count].elementsEqual(check.bytes) }) {
            return ok
        }
        let from = u.index(u.startIndex, offsetBy: check.offset)
        return u[from...].prefix(check.bytes.count).elementsEqual(check.bytes)
    }

    private func consumeKeystroke(now: UInt64) -> UInt64 {
        let key = nextKeystrokeNs ?? (now &- lastKeyNs < 200_000_000 ? lastKeyNs : now)
        nextKeystrokeNs = nil
        return key
    }

    /// Slow path: the model is about to store the active document's new
    /// text (`ShellModel.updateActiveText`). When the fast path already sent
    /// this change, only record the text (after checking the byte count).
    func textChanged(model: ShellModel, activeText: String? = nil, keystrokeNs: UInt64? = nil) {
        if let activeText {
            caretModelTextChanged(model: model, text: activeText)
            hostStep.modelChanged(outside: caretEditorOutOfStep)
            problemHold.lastEditNs = MonotonicClock.nowNs()
        }
        if gaveUpOnText, case .failed = phase, model.autoCompile {
            // (once: the counts stay, so another stop gives up at once)
            gaveUpOnText = false
            restarts = []
            start(model: model)
        }
        guard phase == .ready, connection != nil else { return }
        let now = MonotonicClock.nowNs()
        let path = model.activePath
        // An edit that changes the mode (a `% !TEX program` line) goes to
        // `compile`, which relaunches the host, whatever the fast path sent.
        // (Only an edit of the main file can change it here: no file is
        // read on this path.)
        if let activeText, let host, mainFile.isEmpty || path == mainFile {
            let want = Self.mode(model, main: mainFile, activeText: activeText)
            if host.mode != want.mode || host.format != want.format {
                compile(model: model, reason: "mode", activeText: activeText)
                return
            }
        }
        if let activeText, fastPending.contains(path) {
            fastPending.remove(path)
            if !hostStep.behind, activeText.utf8.count == hostBytes[path], Self.fastCheckHolds(fastCheck[path], activeText) {
                sentTexts[path] = activeText
                hostStep.sent(shown: true)
                // The fast path's compiles (and any sent since) read this text.
                if let id = fastSentID[path] {
                    for k in compiledTexts.keys where k >= id { compiledTexts[k]?[path] = activeText }
                }
                return
            }
            // Out of step: resend the whole buffer.
            fastAnchors = [:]
            fastResyncs &+= 1
            log("fast path out of step for \(path) (\(hostBytes[path] ?? -1) bytes held, \(activeText.utf8.count) now); resending it")
            sentTexts[path] = nil
        }
        // Auto-compile off: the host keeps what it last compiled; ⌘B (or
        // turning auto-compile on) sends the difference.
        guard model.autoCompile else {
            if !editsWaiting { editsWaiting = true }
            return
        }
        let key = keystrokeNs ?? consumeKeystroke(now: now)
        compile(model: model, reason: "edit", keystrokeNs: key, activeText: activeText, editNs: now)
    }

    /// ⌘B, or an outside change to a file the project reads: compile now.
    /// The host checks every file the last run read, so a COMPILE with no
    /// edits still picks up a changed `\input` file. A host that stopped
    /// (the restart limit, a missing format) is started again, with a fresh
    /// restart budget; one that is starting compiles once it is ready.
    func compileNow(model: ShellModel, reason: String = "explicit") {
        guard model.engineV3Enabled else { return }
        switch phase {
        case .ready: compile(model: model, reason: reason)
        case .starting:
            // After a stop: the restarted host's first compile is this ⌘B (long bound).
            if stalledTexts != nil, reason == "explicit" { stalledTexts = nil; explicitOnConnect = true }
            return
        case .idle, .failed:
            restarts = []
            restartsWithoutDone = 0
            gaveUpOnText = false
            start(model: model)
        }
    }

    /// The file the engine compiles: the project's entry (a single opened
    /// .tex is its own entry); when the entry declares no `\documentclass`
    /// but another open document does (a chapter opened first), that one.
    static func mainFile(model: ShellModel) -> String {
        let entry = model.project.entryPath
        let docs = model.documents
        if let e = docs.first(where: { $0.path == entry }), declaresClass(e.text) { return entry }
        return docs.first(where: { declaresClass($0.text) })?.path ?? entry
    }

    /// Whether `text` has a `\documentclass` with no `%` before it on its
    /// line. Asked at every key, and a chapter opened alone has none to stop
    /// at: a byte search (a regular expression went through each line of it).
    nonisolated static func declaresClass(_ text: String) -> Bool {
        var text = text
        return text.withUTF8 { b in
            guard let base = b.baseAddress else { return false }
            var at = 0
            while at < b.count, let hit = memmem(base + at, b.count - at, classCommand, classCommand.count) {
                let found = UnsafeRawPointer(hit) - UnsafeRawPointer(base)
                var i = found - 1
                while i >= 0, b[i] != 0x25, b[i] != 0x0A, b[i] != 0x0D { i -= 1 }
                if i < 0 || b[i] != 0x25 { return true }
                at = found + classCommand.count
            }
            return false
        }
    }

    nonisolated private static let classCommand = Array("\\documentclass".utf8)

    /// The window opened another project or file (ShellModel.replaceProject):
    /// compile it now, from a fresh copy of the project.
    func projectChanged(model: ShellModel, openedAt: UInt64? = nil) {
        guard model.engineV3Enabled else { return }
        if let openedAt {
            guard openedAt != lastOpenHandled else { return } // documentURL's didSet already handled this open
            lastOpenHandled = openedAt
        }
        projectChanges += 1
        let at = openedAt ?? MonotonicClock.nowNs()
        if let key = EngineV3Snapshot.key(for: model), key == openKey, openFirstPixelsNs != nil {
            // The same open, reported again (the pane started first): keep the earliest start.
            openStartNs = min(openStartNs ?? at, at)
        } else {
            openStartNs = at
            openFirstPixelsNs = nil; openFirstCurrentNs = nil
        }
        showSnapshot(model: model)
        if phase == .ready { compile(model: model, reason: "open") } // otherwise the connection's first compile opens it
    }

    /// Opens handled (tests count them).
    @ObservationIgnored private(set) var projectChanges = 0

    /// The `[project] texinputs` links the last walk made (EngineV3Mirror.linkTexInputs).
    @ObservationIgnored private(set) var texInputLinksApplied: [EngineV3Mirror.TexInputLink] = []

    /// flashtex.toml was read again: when its `texinputs` files changed, the
    /// copy's links follow before the next compile (a walk), and it compiles.
    /// New `[packages] pin` or `path` entries are resolved first (the
    /// compile follows that, `packagesChanged`).
    func manifestChanged(model: ShellModel) {
        guard model.engineV3Enabled, let project, project.source == model.project.projectRoot else { return }
        // The manifest's rows follow its edits (#2820), not only the next DONE.
        if model.manifest.problemDiagnostics != shownManifestRows {
            shownManifestRows = model.manifest.problemDiagnostics
            publishProblems(model: model)
        }
        // `[project] mode` changed (the mode item, an outside edit): the host
        // restarts in the mode, and its first compile follows.
        if relaunchIfModeChanged(model: model) { return }
        if model.projectPackages.prepareForEngineV3() { return }
        let held = heldForManifest
        heldForManifest = false
        // `[fonts]` (the Fonts sheet, an outside edit): Unicode mode's host
        // reads them from the copy's flashtex.toml at each compile
        // (crates/flashtex-xetex host/fonts.rs), so a change compiles
        // (app-parity row A9).
        // Classic does not apply them (modes PROPOSAL §4.5).
        let fontsChanged = hostMode == .unicode && model.manifest.fontsByRole != fontsApplied
        guard held || fontsChanged || model.manifest.texInputLinks != texInputLinksApplied
                || model.projectPackages.engineV3Documents().map(\.path) != packagePathsApplied else { return }
        compileNow(model: model, reason: fontsChanged ? "fonts" : "manifest")
    }

    /// The manifest's `[fonts]` when the last walk ran (what the compile
    /// after it read from the copy's flashtex.toml).
    @ObservationIgnored private(set) var fontsApplied: [String: String] = [:]

    /// A compile waited for the project's manifest to be read (its pins and
    /// libraries decide what the first compile reads): the read compiles.
    @ObservationIgnored private var heldForManifest = false

    /// The resolved package files (`packages/<name>/<file>`) the last walk linked.
    @ObservationIgnored private var packagePathsApplied: [String] = []

    /// The resolved packages changed (a fetch, the cache, the manifest's
    /// pins and libraries) or their local resolution ended: the copy's
    /// links follow (a walk) and it compiles.
    func packagesChanged(model: ShellModel) {
        guard model.engineV3Enabled, let project, project.source == model.project.projectRoot else { return }
        compileNow(model: model, reason: "packages")
    }

    /// Trusts the open project (the pane's button): restricted \write18 from now on, recompiled.
    /// It records exactly the identities the prompt was computed from, and
    /// only while that project is still the one open (and its copy the one
    /// compiled). If an item changed since, the project stays untrusted and
    /// the prompt is computed again for what is there now.
    func trustProject() {
        guard let model, let p = trustPrompt, model.project.projectRoot == p.root, project?.source == p.root else { return }
        EngineV3Trust.record(p.need)
        // Decided again off the main thread (startWalk); the compile follows it.
        trustPending = true
        compile(model: model, reason: "trust")
    }

    /// Applies a trust decision (made off the main thread); sets the prompt when untrusted.
    private func applyTrust(_ d: EngineV3Trust.Decision?, root: URL?, main: URL?) {
        trustPending = false
        trustSharedFiles = d?.shared
        var trusted = true, prompt: TrustPrompt?
        if let d, let root, let main {
            trusted = d.trusted
            if !trusted { prompt = TrustPrompt(root: root, main: main, others: d.others, need: d.need) }
        }
        trustPrompt = prompt
        let rootPath = root.map { EngineV3Trust.canonical($0).path }, mainPath = main.map { EngineV3Trust.canonical($0).path }
        let extra = prompt?.need.filter {
            $0.path != rootPath && $0.path != mainPath && !$0.path.hasSuffix(EngineV3Trust.incompleteSuffix)
        }.count ?? 0
        if trustOtherCount != extra { trustOtherCount = extra }
        if projectTrusted != trusted { projectTrusted = trusted }
    }

    /// Files appeared in the project outside the editor (pasted or dropped
    /// images, PasteImage.swift; `paths` project-relative): link just those
    /// into the copy now, so the compile the paste's own edit triggers (an
    /// "edit" compile, which does not walk the directory) already finds them.
    /// No directory walk on main.
    func projectFilesChanged(model: ShellModel, paths: [String]) {
        guard model.engineV3Enabled, let project, project.source == model.project.projectRoot else { return }
        let open = Set(model.documents.map(\.path))
        for path in paths where !open.contains(path) { project.link(path) }
        inputsAtSync = nil // the inputs are unknown until the next walk
    }

    static let walkQueue = DispatchQueue(label: "flashtex.engine-v3.walk", qos: .userInitiated)
    /// Cleanup at a host launch (stale hosts, exited instances' project
    /// copies): its own queue, so a long removal never delays a walk.
    static let cleanupQueue = DispatchQueue(label: "flashtex.engine-v3.cleanup", qos: .utility)
    /// Whole-file reads of a run's PDF (the export's, the fallback pages').
    static let readQueue = DispatchQueue(label: "flashtex.engine-v3.read", qos: .userInitiated)

    /// A log for work off main: each line reaches `session.log` on main.
    static func logOnMain(_ session: EngineV3Session) -> @Sendable (String) -> Void {
        let ref = EngineV3WeakRef(session)
        return { line in EngineV3Session.onMain { ref.value?.log(line) } }
    }
    @ObservationIgnored private var walkToken = 0
    /// The project copy that vanished and is being made again on the walk
    /// queue (`compile`): nothing is sent until the restart that follows.
    @ObservationIgnored private var recreatingCopy: EngineV3Mirror?
    @ObservationIgnored private var walkInFlight = false

    /// Walks the project copy's source on `walkQueue` (links, input
    /// fingerprints, quarantined files), decides trust there, then applies
    /// both on main and compiles. A newer walk or another project supersedes it.
    private func startWalk(model: ShellModel, reason: String, editorPaths: Set<String>) {
        guard let project else { return }
        walkToken &+= 1
        let token = walkToken
        walkInFlight = true
        let root = project.source, main = mainFile
        let mainURL = root.map { $0.appendingPathComponent(main) }
        // The editor's texts, for the shared-folder reference scan (values; read off main).
        let texts = Dictionary(model.documents.map { ($0.path, $0.text) }, uniquingKeysWith: { a, _ in a })
        let t0 = MonotonicClock.nowNs()
        Self.walkQueue.async { [weak self] in
            let shared = root.map(EngineV3Trust.isShared) ?? false
            // A shared folder (a lone file in Downloads): the files the
            // document reads, found first, decide which of its downloads the
            // copy links (EngineV3Trust.SharedLinks).
            let referenced = shared ? root.map { EngineV3Trust.referencedFiles(root: $0, main: main, texts: texts) } : nil
            var sharedLinks: EngineV3Trust.SharedLinks?
            if let mainURL, let referenced { sharedLinks = EngineV3Trust.SharedLinks(main: mainURL, referenced: referenced) }
            let walk = project.sync(except: editorPaths, quarantine: !shared, sharedLinks: sharedLinks)
            let t1 = MonotonicClock.nowNs()
            let decision = root.map {
                EngineV3Trust.decide(root: $0, main: main, texts: texts, walkQuarantined: walk.quarantined,
                                     referenced: referenced, walkTruncated: walk.truncated)
            }
            let t2 = MonotonicClock.nowNs()
            let ms = String(format: "%.1f (walk %.1f, trust %.1f)", Double(t2 &- t0) / 1e6, Double(t1 &- t0) / 1e6, Double(t2 &- t1) / 1e6)
            EngineV3Session.onMain {
                guard let self, token == self.walkToken else { return }
                self.walkInFlight = false
                if self.logDone { self.log("walk (\(reason)): \(ms) ms, shared \(shared), quarantined \(walk.quarantined.count), trusted \(decision?.trusted ?? true)") }
                self.inputsAtSync = walk.inputs
                self.applyTrust(decision, root: root, main: mainURL)
                guard let model = self.model, self.project === project else { return }
                // flashtex.toml's texinputs, read on main (the manifest is
                // read after the open's first walk starts): a few links.
                // Then the resolved packages (ProjectPackages.swift), written
                // into the copy and linked by name after the texinputs: the
                // manifest's pins and libraries are resolved first (the
                // compile below is held until then).
                let packages = model.projectPackages
                _ = packages.prepareForEngineV3()
                let links = model.manifest.texInputLinks
                let named = Set(links.map(\.name)) // a texinputs file of the same name wins
                let packageLinks = project.materializePackages(packages.engineV3Documents()).filter { !named.contains($0.name) }
                project.linkTexInputs(links + packageLinks, except: editorPaths)
                self.texInputLinksApplied = links
                self.fontsApplied = model.manifest.fontsByRole
                self.packagePathsApplied = packages.engineV3Documents().map(\.path)
                // Those outside the root are inputs too: an outside change
                // to one invalidates the stored pages (inside ones are walked).
                self.inputsAtSync = walk.inputs.map { EngineV3Snapshot.withExternal($0, paths: links.compactMap(\.external)) }
                self.compile(model: model, reason: reason, walked: true)
            }
        }
    }

    private func request(model: ShellModel) -> DL3CompileRequest {
        let project = self.project!
        let entry = mainFile
        var req = DL3CompileRequest(id: nextID, root: project.root.path, main: entry)
        nextID += 1
        req.outputDir = project.output.path
        req.format = host?.format ?? EngineV3Mode.classic.format
        req.jobname = jobName
        req.haveFonts = DL3ResourceCache.shared.heldFontKeys
        req.fontFormats = ["type3", "truetype", "opentype"] // DL3Renderer draws these (lane P3-FONTS-2)
        // `viewport` makes the host typeset up to that page first. For the
        // first page it costs the edited page ~6 ms (plain-10: host first
        // page p50 14.5 -> 20.3 ms, measured) and gains nothing: send it only
        // when the view is further down. FLASHTEX_V3_VIEWPORT=1/0 forces it (A/B).
        // (a reopen's stored page while the view has not scrolled there yet)
        let viewed = restoreScrollPage ?? visiblePage
        switch ProcessInfo.processInfo.environment["FLASHTEX_V3_VIEWPORT"] {
        case "1": req.viewport = viewed
        case "0": break
        default: if viewed > 0 { req.viewport = viewed }
        }
        // Owner decision 9A: a project from elsewhere runs no shell commands until trusted.
        // Live Share: a session copy, or any project while a session runs,
        // compiles with the session pins (proposal §6.2), trusted or not.
        let pinned = sessionPinned(model)
        req.shellEscape = pinned ? "off" : EngineV3Trust.shellEscape(trusted: projectTrusted && !trustPending)
        // Protocol 3.2: bibtex, biber and makeindex run in the host as latexmk
        // would, only for a trusted project (DESIGN.md §4.5, owner 9A); an
        // untrusted one runs no external program.
        req.externalTools = !pinned && projectTrusted && !trustPending ? "auto" : "off"
        // Strict mode (EngineV3ErrorPolicy): TeX stops at the first error
        // (an older host ignores the field: `strictModeIgnored`).
        req.haltOnError = errorMode == .strict
        // Chapter focus (EngineV3FocusChapter.swift): LaTeX's own
        // `\includeonly` on the first line, in an output folder of its own.
        // An export or print (and the compile that syncs it) is the whole
        // document unless the user chose a focused one.
        if let f = focus.job(model: model, main: entry, project: project, offered: hostOffersIncludeOnly, exporting: exportStage != nil) {
            req.includeOnly = f.names
            req.outputDir = f.output.path
        }
        return req
    }

    /// The chapter focus (EngineV3FocusChapter.swift).
    let focus = EngineV3Focus()

    /// The connected host honours COMPILE `includeonly` (lane FOCUS-CHAPTER).
    var hostOffersIncludeOnly: Bool {
        connection?.hello["capabilities"]?.array?.contains(.string(DL3CompileRequest.includeOnlyCapability)) ?? false
    }

    /// The texts each outstanding compile read (by id): what its diagnostics'
    /// line numbers refer to, and the baseline the editor marks rebase from
    /// at its DONE, however the editor changed meanwhile. Dropped at DONE.
    @ObservationIgnored private var compiledTexts: [Int: [String: String]] = [:]
    /// The fast path's last compile per path: its text is recorded by the
    /// slow path (`textChanged`) right after.
    @ObservationIgnored private var fastSentID: [String: Int] = [:]

    /// The compile whose pages are arriving (STARTED, no DONE yet) and the
    /// text it read for `path`: the caret mark's basis until its DONE, when
    /// that text becomes `compiledDocuments` and its window `caretWindow`
    /// (the same basis, so the mark does not move at the DONE).
    func caretInFlightBasis(path: String) -> (id: Int, text: String)? {
        guard caretBasisID > lastDoneID, let text = compiledTexts[caretBasisID]?[path], caretWindows[caretBasisID] != nil else { return nil }
        return (caretBasisID, text)
    }

    /// The texts compile `id` read (open documents not sent are as they are now).
    func textsCompiled(by id: Int, model: ShellModel) -> [String: String] {
        var texts = Dictionary(model.documents.map { ($0.path, $0.text) }, uniquingKeysWith: { a, _ in a })
        if let sent = compiledTexts[id] { texts.merge(sent) { _, s in s } }
        return texts
    }

    /// Where COMPILEs are encoded and written, and the first-sight files of
    /// the project copy written before them (one serial queue: a file is on
    /// disk before the COMPILE that reads it). Encoding a COMPILE that
    /// carries a whole 4 MB buffer and writing it to the socket took tens of
    /// milliseconds of main thread (APP-EDITOR-INSTANT).
    static let sendQueue = DispatchQueue(label: "flashtex.engine-v3.send", qos: .userInteractive)

    /// The threads the COMPILE writes and first-sight file writes ran on
    /// (EngineV3SendOffMainTests: none on main).
    nonisolated static let sendThreads = EngineV3SendThreads()

    /// Writes `req` to `c` on the send queue; a failed write restarts the
    /// host if `c` is still the connection.
    private func write(_ req: DL3CompileRequest, to c: DL3Connection, failed: @escaping @MainActor (EngineV3Session, Error) -> Void) {
        let ref = EngineV3WeakRef(self)
        Self.sendQueue.async {
            EngineV3Session.sendThreads.note(.compile)
            do { try c.compile(req) } catch {
                EngineV3Session.onMain {
                    guard let s = ref.value, s.connection === c else { return }
                    failed(s, error)
                }
            }
        }
    }

    private func send(_ req: DL3CompileRequest, keystrokeNs: UInt64?, editNs: UInt64, path: String, explicit: Bool = false) {
        guard let connection else { return }
        do {
            let probe = MainThreadProbe.begin()
            write(req, to: connection) { s, error in s.restart("could not send: \(error)") }
            MainThreadProbe.end("v3.send", probe)
            compiledTexts[req.id] = sentTexts // copy-on-write: no text is copied
            if let model {
                // The editor's text is what it reads, unless the model's came from outside the editor.
                var w = EngineV3CaretPlace.Window(path: model.activePath)
                w.invalid = caretEditorOutOfStep
                caretWindows[req.id] = w
            }
            // (an edit sent while a compile runs is no sign of life of the
            // host: typing on would put the stall bound off for ever)
            let now = MonotonicClock.nowNs()
            if unanswered.isEmpty { lastHostActivityNs = now }
            unanswered[req.id] = now
            if explicit { explicitID = req.id }
            armStallBound()
            lastSentID = req.id
            if req.externalTools == "auto" { lastToolsAutoID = req.id }
            if !compiling { compiling = true }
            if statusNote == Self.userStoppedNote { statusNote = "" } // compiling again, not stopped (#2755)
            if keystrokeNs != nil { view?.keystroke() } else {
                // It may have sent the caret's file; and one with a new text made the host forget the place.
                if !(req.edits.isEmpty && req.buffers.isEmpty) { attend.reset() }
                attend.moved(self)
            }
            if let keystrokeNs { latency.sent(compile: req.id, keystrokeNs: keystrokeNs, editNs: editNs, path: path, at: MonotonicClock.nowNs()) }
        }
    }

    /// The caret, for `ATTEND`: nil while no compile would follow a key here, or edits are held back.
    func attendPlace() -> EngineV3Attend.Place? {
        guard phase == .ready, connection != nil, let model, model.engineV3Enabled, model.autoCompile, pageCount > 0,
              !editsWaiting else { return nil }
        return .init(path: model.activePath, utf16: model.caretUTF16)
    }

    /// A key went out ahead of the model's text (the fast path): `sentTexts`
    /// has it a few milliseconds later.
    var attendWaits: Bool { (model?.activePath).map(fastPending.contains) ?? false }

    /// Sends `ATTEND` on the send queue, after every COMPILE sent before it:
    /// the caret's byte is counted there, in the text the host holds. (A
    /// file just opened was in no COMPILE yet: the host has the disk's, and
    /// so has the editor.)
    func sendAttend(_ place: EngineV3Attend.Place) {
        guard let c = connection,
              let text = sentTexts[place.path] ?? model?.documents.first(where: { $0.path == place.path })?.text else { return }
        let viewport = restoreScrollPage ?? visiblePage
        Self.sendQueue.async {
            guard let offset = CaretSync.byteOffset(ofCaretUTF16: place.utf16, in: text) else { return }
            try? c.attend(viewport: viewport, caret: (place.path, offset)) // a dead socket: the reader reports it
        }
    }

    /// `activeText`: the active document's new text when the model has not
    /// stored it yet (the edit hook runs first).
    /// `walked`: the project walk for this compile has just run (startWalk).
    func compile(model: ShellModel, reason: String, keystrokeNs: UInt64? = nil, activeText: String? = nil, editNs: UInt64 = MonotonicClock.nowNs(), walked: Bool = false) {
        guard connection != nil else { return }
        let probe = MainThreadProbe.begin()
        defer { MainThreadProbe.end("v3.compile", probe) }
        // Live Share: a session's text compiles only in a confined host (and
        // a host launched confined serves nothing else). Relaunch, not
        // counted as a crash; the fresh host compiles when it is ready.
        if reason != "edit" { forgetConfinement() }
        if relaunchIfConfinementChanged(model: model) { return }
        // A Unicode document runs in flashtex-host-unicode (EngineV3Mode).
        if relaunchIfModeChanged(model: model, activeText: activeText) { return }
        // After a stall the text that looped waits for an edit or ⌘B (the stall bound).
        if let held = stalledTexts {
            if reason == "open", held == Dictionary(model.documents.map { ($0.path, $0.text) }, uniquingKeysWith: { a, _ in a }) { return }
            stalledTexts = nil
        }
        // The export reads the project copy's files as they are now, and its
        // frames share the socket: nothing else is sent until it is done.
        if exportRunning {
            heldDuringExport = true
            return
        }
        var docs = model.documents
        if let activeText, let i = docs.firstIndex(where: { $0.path == model.activePath }) { docs[i].text = activeText }
        // The host compiles a copy of the project (EngineV3Mirror): it writes
        // the editor's text to its files, and must never write the user's.
        let projectRoot = model.project.projectRoot
        if project == nil || project?.source != projectRoot || generation != model.projectGeneration {
            // Another project (or file) in this window: a fresh copy, every
            // document sent again as a buffer, the old pages gone.
            var made = false
            if project?.source != projectRoot || project == nil { project = EngineV3Mirror(source: projectRoot, session: serial, settleLater: true); made = true }
            // Emptied on the walk queue, before this project's walk (same serial queue): not on main.
            // A copy just taken over keeps its output (its .aux) when it is
            // whole (checked there first, `settleTakeOver`): the point of taking it over.
            if let p = project {
                let keep = made && p.takenOver
                let log = Self.logOnMain(self)
                Self.walkQueue.async {
                    let t0 = MonotonicClock.nowNs()
                    if made { p.settleTakeOver() }
                    p.clear(keepingOutput: keep)
                    log(String(format: "project copy readied (taken over %@): %.1f ms", p.takenOver ? "yes" : "no", Double(MonotonicClock.nowNs() &- t0) / 1e6))
                }
            }
            generation = model.projectGeneration
            sentTexts = [:]; hostBytes = [:]; fastPending = []; fastAnchors = [:]; fastCheck = [:]; compiledTexts = [:]; fastSentID = [:]; caretWindows = [:]; caretWindow = nil; inputsAtSync = nil
            toolDiagnostics = []; problemsClearTeX = true; toolNote = nil; toolCycleID = -1
            dropHeldProblems()
            imagesRead = []; model.project.watchGraphics([])
            if model.engineV3ResultStatus != nil { model.engineV3ResultStatus = nil } // another project: no "failed" of the last one's
            dropPages(); layoutRevision &+= 1
            staleChangedNow()
            statusNote = ""; firstError = nil; countsGeneration &+= 1
            showSnapshot(model: model) // this project's stored pages, if still valid
            trustPending = true // decided by the walk below
            projectWatcher = projectRoot.flatMap { root in
                EngineV3ProjectWatcher(root: root) { [weak self] paths in
                    MainActor.assumeIsolated { self?.projectFileSetChanged(paths) }
                }
            }
            walkToken &+= 1 // a walk of the previous project no longer counts
            walkInFlight = false
        }
        mainFile = Self.mainFile(model: model)
        guard let project else { return }
        // The copy is being made again (below): the restart compiles.
        if recreatingCopy === project { return }
        if !project.exists {
            // Something removed the copy the host runs in (its cwd is gone):
            // make it again and start a fresh host on it; the restart
            // compiles every document again as a buffer. The walk that
            // links the project runs on the walk queue, not on main (#1333);
            // until it ends nothing is sent (`recreatingCopy`), so no edit
            // reaches the old host or a half-linked copy.
            log("the project copy \(project.base.lastPathComponent) vanished; re-creating it and restarting the host")
            recreatingCopy = project
            // (in a shared folder, no other download until the next walk has read the document)
            let main = mainFile
            let editorPaths = Set(docs.map(\.path))
            let log = Self.logOnMain(self)
            Self.walkQueue.async { [weak self] in
                let t0 = MonotonicClock.nowNs()
                project.ensure()
                let sharedLinks = projectRoot.flatMap { r in
                    EngineV3Trust.isShared(r) ? EngineV3Trust.SharedLinks(main: r.appendingPathComponent(main), referenced: []) : nil
                }
                _ = project.sync(except: editorPaths, fingerprints: false, quarantine: false, sharedLinks: sharedLinks)
                log(String(format: "the project copy is linked again: %.1f ms (walk queue)", Double(MonotonicClock.nowNs() &- t0) / 1e6))
                EngineV3Session.onMain {
                    guard let self, self.recreatingCopy === project else { return }
                    self.recreatingCopy = nil
                    guard self.project === project else { return } // another project since: it has its own copy
                    self.restart("the project copy vanished")
                }
            }
            return
        }
        // Linking the project's other files walks its directory: on open and
        // explicit compiles, not per keystroke. The walk (off the main
        // thread) also gives the input files (instant reopen) and decides
        // trust; this compile is sent from its completion, so a new
        // project's first COMPILE always carries the decision. The include
        // watchers are armed then too (an outside change to an `\input`
        // file recompiles).
        if !walked, reason != "edit" || trustPending {
            if reason == "edit", walkInFlight { return } // the walk's compile sends this text too
            if reason != "edit" { model.project.armImplicitWatchers() }
            startWalk(model: model, reason: reason, editorPaths: Set(docs.map(\.path)))
            return
        }
        // The manifest's pins and libraries are being resolved (no network):
        // their end compiles with them (`packagesChanged`), not TeX Live's copies.
        if model.projectPackages.engineV3HoldsCompile { return }
        // The project's manifest is not read yet: its read compiles
        // (`manifestChanged`), so the first compile already has its pins.
        // Bounded: after 2 s the compile goes ahead without it.
        if let root = model.project.projectRoot, model.manifest.snapshotRoot != root {
            if !heldForManifest {
                heldForManifest = true
                DispatchQueue.main.asyncAfter(deadline: .now() + 2) { [weak self, weak model] in
                    guard let self, let model, self.heldForManifest else { return }
                    self.heldForManifest = false
                    self.log("the manifest was not read within 2 s; compiling without it")
                    self.compileNow(model: model, reason: "manifest-timeout")
                }
            }
            return
        }
        heldForManifest = false
        // Documents no longer open (a closed tab): their file in the copy
        // links to the disk again (on the send queue, before this COMPILE and
        // before any reopen's first-sight write), and their sent text is
        // forgotten, so a reopen sends the editor's text whole (#2738).
        let open = Set(docs.map(\.path))
        let closed = sentTexts.keys.filter { !open.contains($0) }
        if !closed.isEmpty {
            for path in closed {
                sentTexts[path] = nil; hostBytes[path] = nil; fastAnchors[path] = nil; fastCheck[path] = nil
                fastPending.remove(path)
            }
            let gone = renamedAway
            Self.sendQueue.async { for path in closed { project.relink(path, renamed: gone.contains(path)) } }
        }
        if !renamedAway.isEmpty { renamedAway = [] }
        var req = request(model: model)
        hostStep.sent(shown: activeText != nil && !caretEditorOutOfStep)
        for doc in docs {
            if fastPending.contains(doc.path) { continue } // the fast path holds it; the model's copy is behind
            if let old = sentTexts[doc.path] {
                if old.sameBytes(as: doc.text) { continue } // (`==` takes a letter composed differently for the same)
                var a = old, b = doc.text
                a.makeContiguousUTF8(); b.makeContiguousUTF8()
                let edit: DL3CompileRequest.Edit? = a.utf8.withContiguousStorageIfAvailable { ab in
                    b.utf8.withContiguousStorageIfAvailable { bb in
                        let e = EngineV3Edits.splice(old: ab, new: bb)
                        return DL3CompileRequest.Edit(path: doc.path, offset: e.offset, delete: e.delete,
                                                      insert: String(decoding: UnsafeBufferPointer(rebasing: bb[e.insertRange]), as: UTF8.self))
                    }
                } ?? nil
                if let edit { req.edits.append(edit) } else { req.buffers.append((doc.path, doc.text)) }
            } else {
                // First sight of this document (or a resync): its file in the
                // copy is the editor's text (the host checks `main` exists
                // before it applies buffers), and the buffer says so again.
                // Written on the send queue, before the COMPILE (a 4 MB file is
                // milliseconds of main thread).
                let path = doc.path, text = doc.text
                Self.sendQueue.async {
                    EngineV3Session.sendThreads.note(.file)
                    project.hold(path, text: text)
                }
                req.buffers.append((doc.path, doc.text))
            }
            sentTexts[doc.path] = doc.text
            hostBytes[doc.path] = doc.text.utf8.count
            fastAnchors[doc.path] = nil
        }
        if reason == "edit", req.edits.isEmpty, req.buffers.isEmpty { return }
        if editsWaiting { editsWaiting = false }
        send(req, keystrokeNs: keystrokeNs, editNs: editNs, path: model.activePath, explicit: reason == "explicit")
        if keystrokeNs != nil { attend.typed(.init(path: model.activePath, utf16: model.caretUTF16)) }
    }

    // MARK: export (Export PDF…, Print…)

    enum ExportFailure: Error, Equatable {
        case refused(String)
        case failed(String)
        case cancelled
    }

    private enum ExportStage {
        /// Waiting for the DONE of the compile that brings the host's copy
        /// up to the editor (id `after` or later), with the engine idle.
        case syncing(after: Int)
        /// The `export: true` compile `id` is running.
        case running(id: Int)
        /// The export failed (its ERROR came after its STARTED) and its
        /// caller has been told, but its DONE is still to come: until then
        /// the reader drops every frame as the export's, so compiles stay held.
        case ending(id: Int)
    }

    /// The `export: true` run itself is out (compiles are held meanwhile).
    var exportRunning: Bool {
        switch exportStage {
        case .running, .ending: true
        case .syncing, nil: false
        }
    }

    /// The export's waiting state, for a test that times out waiting for its run.
    var exportDebugState: String {
        "stage \(String(describing: exportStage)), compiling \(compiling), lastDone \(lastDoneID), lastSent \(lastSentID), "
            + "toolsAuto \(lastToolsAutoID), settled \(lastSettledID), walkInFlight \(walkInFlight), held \(heldDuringExport), "
            + "inbox drains \(delivery?.drains ?? -1)"
    }

    /// Whether Export PDF… and Print… have a document to produce.
    var exportAvailable: Bool { phase == .ready && pageCount > 0 && !exporting }

    /// Why an export cannot start now, or nil.
    func exportRefusal() -> String? {
        switch phase {
        case .ready: break
        case .starting: return "The preview is still starting. Export once the first compile is done."
        case .failed(let why): return "The preview stopped (\(why)). Press ⌘B to compile, then export."
        case .idle: return "The preview isn't running."
        }
        if connection == nil { return "The preview is reconnecting. Try again in a moment." }
        if exportStage != nil { return "An export is already running." }
        if pageCount == 0 { return "Nothing to export: the last compile produced no pages." }
        return nil
    }

    /// Produces the PDF pdflatex would write for the editor's text: the
    /// host's one-shot `export: true` run (protocol §6.3, DESIGN.md §6.3),
    /// compressed, with the resident run's `.aux` (same output directory).
    /// The export reads the project copy's files rather than buffers, so a
    /// compile first brings the copy up to the editor; the export is sent at
    /// that compile's DONE, when the resident engine is idle, and every
    /// compile is held until the export's DONE. `completion` gets the bytes,
    /// read at once (the next preview compile rewrites the same file).
    func export(model: ShellModel, completion: @escaping @MainActor (Result<Data, ExportFailure>) -> Void) {
        if let why = exportRefusal() { completion(.failure(.refused(why))); return }
        exportCompletion = completion
        exporting = true
        // The sync compile is sent after the project walk (off the main
        // thread), so it is known by its id: the next one this session
        // numbers. A failed send restarts the host, which fails the export.
        exportStage = .syncing(after: nextID)
        compile(model: model, reason: "export")
    }

    /// Async form of `export(model:completion:)`.
    func export(model: ShellModel) async -> Result<Data, ExportFailure> {
        await withCheckedContinuation { c in export(model: model) { c.resume(returning: $0) } }
    }

    /// Cancels the export: before its run starts nothing is sent; a running
    /// one is cancelled on the host, which kills its process.
    func cancelExport() {
        switch exportStage {
        case .syncing: finishExport(.failure(.cancelled))
        case .running(let id):
            if let c = connection { Self.sendQueue.async { try? c.cancel(id: id) } } // after the COMPILEs queued before it
        case .ending, nil: break
        }
    }

    private func sendExport(model: ShellModel) {
        guard let connection, project != nil else { finishExport(.failure(.failed("the preview is not connected"))); return }
        var req = request(model: model)
        req.export = true
        req.haltOnError = false // the exported PDF is nonstopmode's, as pdflatex writes it
        req.externalTools = "off" // the resident run's cycle already made the .bbl/.ind
        exportStage = .running(id: req.id)
        write(req, to: connection) { s, error in s.finishExport(.failure(.failed("could not send the export: \(error)"))) }
    }

    private func exportDone(_ j: DL3JSON) {
        let doneID = Int(j["id"]?.int ?? -1)
        if case .ending(let id) = exportStage, id == doneID {
            // Its ERROR already failed it: the run is over now, send what waited.
            exportStage = nil
            sendHeld()
            return
        }
        guard case .running(let id) = exportStage, doneID == id else { return }
        let status = j["status"]?.string ?? "?"
        if logDone { log("export DONE \(j)") }
        let pdf = j["pdf"]?.string
        if status == "cancelled" {
            finishExport(.failure(.cancelled))
            loadFallbacks(pdf: pdf)
            sendHeld()
            return
        }
        // The whole PDF is read off main. Until it is, the stage stays
        // `.running`: compiles are held, as the next run rewrites this file.
        let ref = EngineV3WeakRef(self)
        Self.readQueue.async {
            let data = pdf.flatMap { try? Data(contentsOf: URL(fileURLWithPath: $0)) }
            EngineV3Session.onMain {
                guard let self = ref.value, case .running(let now) = self.exportStage, now == id else { return }
                if let data, !data.isEmpty {
                    self.finishExport(.success(data))
                } else {
                    self.finishExport(.failure(.failed("TeX wrote no PDF (status \(status))\(self.firstError.map { ": " + $0 } ?? "")")))
                }
                // The exported PDF holds the preview's pages (it runs in a copy of the
                // output directory, `<out>.export`, #2700): pages drawn from a PDF can
                // take theirs from it.
                self.loadFallbacks(pdf: pdf, data: data)
                self.sendHeld()
            }
        }
    }

    /// Sends what was held while the export ran (its run is over).
    private func sendHeld() {
        guard heldDuringExport, let model else { return }
        heldDuringExport = false
        compile(model: model, reason: "explicit")
    }

    /// Ends the export (any outcome) and tells its caller. Sends nothing:
    /// held compiles go out from `exportDone` or the export's error, and a
    /// restart resends every document anyway. `awaitingDone`: the export's
    /// DONE is still to come (`ExportStage.ending`).
    private func finishExport(_ result: Result<Data, ExportFailure>, awaitingDone id: Int? = nil) {
        guard exportStage != nil || exportCompletion != nil else { return }
        toolsTimeout?.cancel(); toolsTimeout = nil
        exportStage = id.map { .ending(id: $0) }
        if exporting { exporting = false }
        let completion = exportCompletion
        exportCompletion = nil
        completion?(result)
    }

    /// The project's file set changed on disk (not the editor's own files):
    /// trust is decided again, by a walk, before the next compile.
    private func projectFileSetChanged(_ paths: [String]) {
        guard let model, let root = model.project.projectRoot?.standardizedFileURL.resolvingSymlinksInPath().path else { return }
        let editor = Set(model.documents.map { root + "/" + $0.path })
        let others = paths.filter { !editor.contains($0) }
        guard !others.isEmpty else { return }
        projectFileSetChanges += 1
        // A figure the last compile looked for and did not find appeared
        // (#2828): compile, as when a read one changes (its watcher).
        let missing = missingFiles()
        if model.autoCompile, !missing.isEmpty, others.contains(where: { Self.isMissingGraphic($0, root: root, missing: missing) }) {
            model.implicitFilesChanged()
        }
        if !trustPending {
            trustPending = true
            if logDone { log("project files changed (\(others.count), e.g. \(others[0])): trust is decided again before the next compile") }
        }
    }

    /// The names of the last compile's ``File `name' not found'' errors (graphicx's, LaTeX's).
    private func missingFiles() -> Set<String> {
        let messages = diags.map(\.message) + diagnostics.compactMap { $0["message"]?.string }
        return Self.missingFileNames(in: messages)
    }

    static func missingFileNames(in messages: [String]) -> Set<String> {
        var out = Set<String>()
        for m in messages {
            guard let open = m.range(of: "File `"), let close = m.range(of: "' not found", range: open.upperBound ..< m.endIndex) else { continue }
            out.insert(String(m[open.upperBound ..< close.lowerBound]))
        }
        return out
    }

    /// `path` (absolute, under `root`) is an image file graphicx would take
    /// for one of the `missing` names: `name` itself, or `name` plus a
    /// graphics extension, relative to the root or (a `\graphicspath`) by its last components.
    static func isMissingGraphic(_ path: String, root: String, missing: Set<String>) -> Bool {
        // (FSEvents names /var/… by its real path, /private/var/…)
        guard let base = [root, "/private" + root].first(where: { path.hasPrefix($0 + "/") }) else { return false }
        let rel = String(path.dropFirst(base.count + 1))
        let ext = (rel as NSString).pathExtension.lowercased()
        guard ["png", "jpg", "jpeg", "pdf", "jbig2", "jb2", "mps", "eps"].contains(ext) else { return false }
        let stem = (rel as NSString).deletingPathExtension
        for name in missing {
            let n = name.hasPrefix("./") ? String(name.dropFirst(2)) : name
            if n == rel || n == stem || rel.hasSuffix("/" + n) || stem.hasSuffix("/" + n) { return true }
        }
        return false
    }

    // MARK: external tools (protocol 3.2)

    /// An export waits for the host's copy to hold the editor's text (the
    /// compile it sent first, or a later one), for the resident engine to be
    /// idle and, when that compile allowed tools, for their cycle to settle:
    /// a follow-up compile (`"cause": "tools"`) would interleave its frames.
    private func maybeSendExport() {
        guard case .syncing(let after) = exportStage, let model, !compiling, lastDoneID >= after else { return }
        // Only the newest finished compile's own cycle can still recompile
        // (a newer COMPILE supersedes an older cycle, which may then never
        // say `settled`): wait for it when that compile allowed tools.
        if lastToolsAutoID == lastDoneID, lastSettledID < lastDoneID {
            armToolsTimeout(for: lastDoneID)
            return
        }
        toolsTimeout?.cancel(); toolsTimeout = nil
        sendExport(model: model)
    }

    /// The last resort for an export waiting on tools: fail it, never wait forever.
    @ObservationIgnored private var toolsTimeout: DispatchWorkItem?
    static let exportToolsTimeout: TimeInterval = 300

    private func armToolsTimeout(for id: Int) {
        guard toolsTimeout == nil else { return }
        let item = DispatchWorkItem { [weak self] in
            guard let self else { return }
            self.toolsTimeout = nil
            guard case .syncing = self.exportStage, self.lastSettledID < id else { return }
            self.finishExport(.failure(.failed("the bibliography and index tools did not finish within \(Int(Self.exportToolsTimeout)) s")))
        }
        toolsTimeout = item
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.exportToolsTimeout, execute: item)
    }

    /// TeX's `.log` of the last compile (gap A21): `<output dir>/<jobname>.log`.
    var texLogURL: URL? {
        guard let project else { return nil }
        let url = project.output.appendingPathComponent(jobName + ".log")
        return FileManager.default.fileExists(atPath: url.path) ? url : nil
    }

    /// The run stopped on an error in a file it wrote (#2793: a half-typed
    /// `\section` left an end-of-file token in `main.toc`, and every later
    /// run stopped reading it, before reaching the fixed source): those
    /// files are deleted and the document compiled again, once per stop.
    /// Returns the files removed.
    @discardableResult
    func recoverFromPoisonedAuxiliaryFiles(model: ShellModel) -> [String] {
        guard let project else { return [] }
        let files = diags.filter { $0.severity == "error" }.compactMap(\.file)
            + diagnostics.filter { $0["severity"]?.string == "error" }.compactMap { $0["file"]?.string }
        let bad = EngineV3AuxRecovery.poisoned(files: files, output: project.output, root: project.root)
        guard !bad.isEmpty else { return [] }
        let removed = EngineV3AuxRecovery.remove(bad, under: project.output)
        guard !removed.isEmpty else { return [] }
        log("auxiliary files: the run stopped in \(removed.joined(separator: ", ")), which it wrote; deleted, compiling again")
        auxRecoveryID = nextID
        statusNote = "stopped in \(removed.joined(separator: ", ")) (written by an earlier run): deleted it, compiling again"
        DispatchQueue.main.async { [weak self, weak model] in
            guard let self, let model else { return }
            self.compileNow(model: model, reason: "aux-recover")
        }
        return removed
    }

    /// Typeset › Clear Auxiliary Files and Recompile: every file a run reads
    /// back (`.aux`, `.toc`, `.lof`, …) is deleted, then a compile (#2793).
    @discardableResult
    func clearAuxiliaryFilesAndRecompile(model: ShellModel) -> [String] {
        guard let project else { compileNow(model: model); return [] }
        let removed = EngineV3AuxRecovery.remove(EngineV3AuxRecovery.runAuxiliaryFiles(output: project.output), under: project.output)
        log("auxiliary files: cleared \(removed.count) (\(removed.prefix(8).joined(separator: ", "))\(removed.count > 8 ? ", …" : ""))")
        statusNote = "cleared \(removed.count) auxiliary file\(removed.count == 1 ? "" : "s"), compiling again"
        compileNow(model: model, reason: "explicit")
        return removed
    }

    /// Show TeX Log: the last compile's `.log`, in a window of the app (TeXLogWindow.swift).
    func showTeXLog() {
        guard let url = texLogURL else { model?.navigationNote = "No TeX log yet: compile first (⌘B)."; return }
        TeXLogWindow.shared.show(url, of: mainFile)
    }

    /// TeX's rows of the last compile, then the tools' (Problems panel):
    /// `tex` is a DONE's (nil keeps the last DONE's rows). The rows, groups
    /// and counts are made on the pipeline's queue unless the job is small
    /// and none is in flight (EngineV3Problems.swift); the finished model is
    /// published on main as one assignment. `announce`: VoiceOver says the
    /// counts once published; `scanPackages`: the package scan follows.
    private func publishProblems(model: ShellModel, tex: EngineV3ProblemsPipeline.TeXInput? = nil,
                                 status: RuntimeV1.Status? = nil, announce: Bool = false, scanPackages: Bool = false) {
        problemsOwed = false
        let job = EngineV3ProblemsPipeline.Job(
            tex: tex, clearTeX: problemsClearTeX, tools: model.manifest.problemDiagnostics + toolDiagnostics, // flashtex.toml's own (#2820)
            blocked: Self.blockedReadProblems(blockedReads),
            documents: tex?.documents ?? model.documentTexts, roots: tex?.roots ?? Self.copyRoots(project?.root),
            texts: tex?.texts ?? model.problemTexts, documentOrder: model.chrome.listing.map(\.path),
            status: status, announce: announce, scanPackages: scanPackages)
        problemsClearTeX = false
        if problemsInFlight == 0, job.isSmall {
            applyProblems(problemsPipeline.run(job), of: job, generation: problemsGeneration, model: model)
            return
        }
        // One job runs at a time; a job issued meanwhile waits, merged into
        // the one already waiting (the rows of a DONE it does not replace
        // are kept). Typing in a long book answers every key with a DONE,
        // faster than its rows are made: each finished job is published, so
        // the list and the underlines follow the typing instead of waiting
        // for it to stop.
        if problemsInFlight > 0 {
            problemsWaiting = problemsWaiting.map { $0.merged(with: job) } ?? job
            return
        }
        runProblems(job)
    }

    /// Runs `job` on the pipeline's queue, publishes its model on main, then the waiting job.
    private func runProblems(_ job: EngineV3ProblemsPipeline.Job) {
        problemsInFlight += 1
        let pipeline = problemsPipeline, ref = EngineV3WeakRef(self), generation = problemsGeneration
        EngineV3ProblemsPipeline.queue.async {
            let made = pipeline.run(job)
            EngineV3Session.onMain {
                guard let s = ref.value else { return }
                s.problemsInFlight -= 1
                if let model = s.model { s.applyProblems(made, of: job, generation: generation, model: model) }
                if let next = s.problemsWaiting {
                    s.problemsWaiting = nil
                    s.runProblems(next)
                }
            }
        }
    }

    /// Publishes a job's model unless the session was stopped since it was issued, then what waited for it.
    private func applyProblems(_ made: ProblemsModel, of job: EngineV3ProblemsPipeline.Job, generation: Int, model: ShellModel) {
        guard generation == problemsGeneration else { return } // the session stopped since
        if logDone { log("PROBLEMS \(made.diagnostics.count) rows, \(made.groups.count) groups\(made === model.engineV3Problems ? " (unchanged)" : "")") }
        MainThreadProbe.time("v3.problems.publish") {
            model.publishEngineV3Problems(made)
            // With the rows, not at the DONE: "No problems" before they are made would be a guess.
            if let status = job.status, model.engineV3ResultStatus != status { model.engineV3ResultStatus = status }
        }
        // VoiceOver: "2 errors, 1 warning" when the counts changed (the v2 path's announcement).
        if job.announce, model.engineV3Enabled { model.noteCompileCompletedForVoiceOver() }
        // A package or class TeX could not find: resolved from a
        // library or the cache, or offered for fetching (ProjectPackages.swift).
        if job.scanPackages { model.projectPackages.noteCompileResult(unresolved: model.engineV3Problems.unresolvedPackages) }
    }

    /// `TOOL`: run, done, skip, settled (spec §6.4).
    private func tool(_ j: DL3JSON) {
        let id = Int(j["id"]?.int ?? -1)
        let name = j["tool"]?.string ?? "tool"
        let file = j["file"]?.string.map { " " + (($0 as NSString).lastPathComponent) } ?? ""
        switch j["event"]?.string {
        case "run":
            // A run for a compile older than the newest client compile that
            // started belongs to a superseded cycle, which may never settle:
            // it neither holds the stall bound off, nor replaces the current
            // cycle's rows, nor shows as running.
            guard id >= newestClientStartedID else { break }
            if toolsCycleID ?? -1 < id { toolsCycleID = id }
            if id != toolCycleID { toolCycleID = id; toolDiagnostics = [] } // a new cycle's runs replace the last one's rows
            toolNote = "Running \(name)\(file)…"
        case "done":
            let status = j["status"]?.string ?? "?"
            switch status {
            case "ok", "warnings": toolNote = nil
            default:
                let what = status == "timeout" ? "did not finish" : status == "errors" ? "found errors" : "failed"
                let why = j["message"]?.string.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) } ?? ""
                toolNote = "\(name)\(file) \(what)\(why.isEmpty ? "" : ": " + why)"
            }
            problemsOwed = true // published once per drain (`flushEvents`)
        case "skip":
            toolNote = EngineV3ToolNote.notRun("\(name)\(file)", because: j["reason"]?.string ?? "skipped")
            skipNote = toolNote
            if EngineV3Biber.isConsentRequest(j["reason"]?.string ?? ""), let p = EngineV3Biber.currentPin(), !EngineV3Biber.consented(p) {
                biberConsentShown = true
            }
        case "settled":
            if let cycle = toolsCycleID, id >= cycle { toolsCycleID = nil }
            lastSettledID = max(lastSettledID, id)
            if id >= newestClientStartedID { toolsShowChange = false }
            toolNote = EngineV3ToolNote.settled(toolNote, skip: skipNote, skipped: j["skipped"]?.int)
            if j["limit"]?.bool == true { toolNote = "Bibliography and index: stopped after \(j["rounds"]?.int ?? 5) rounds." }
            problemsOwed = true // published once per drain (`flushEvents`)
            maybeSendExport()
        default: break
        }
    }

    // MARK: events from the reader

    /// One event from the inbox (`EngineV3Delivery.drain`), without the
    /// per-drain work (`flushEvents`). `c` nil: a test's feed, as from the
    /// current connection.
    fileprivate func applyQueued(_ out: EngineV3Reader.Output, connection c: DL3Connection?) {
        guard c == nil || c === connection else { return } // a replaced connection's late frames
        MainThreadProbe.time("v3.event") { MainThreadProbe.time(Self.probeName(out)) { handleOne(out) } }
        afterEvent?(out)
    }

    /// `MainThreadProbe`'s name for one kind of event (`FLASHTEX_REALDOC_PROBE`).
    private static func probeName(_ out: EngineV3Reader.Output) -> StaticString {
        switch out {
        case .started: return "v3.event.started"
        case .page: return "v3.event.page"
        case .form: return "v3.event.form"
        case .pages: return "v3.event.pages"
        case .diagnostic: return "v3.event.diagnostic"
        case .diag: return "v3.event.diag"
        case .sources: return "v3.event.sources"
        case .spanShift: return "v3.event.spanShift"
        case .done: return "v3.event.done"
        case .imageFile: return "v3.event.imageFile"
        case .exportDone, .exportError: return "v3.event.export"
        case .tool: return "v3.event.tool"
        case .progress: return "v3.event.progress"
        case .error: return "v3.event.error"
        }
    }

    /// What waits for the end of a drain: the pages' layout, once for every
    /// page that arrived in it (a page past the laid-out ones used to lay out
    /// all of them: O(pages²) over a cold compile).
    func flushEvents() {
        if recountAtFlush {
            recountAtFlush = false
            if recountOwed { recount() }
        }
        if pendingWarnings > 0 {
            if !countsHeld { warningCount += pendingWarnings }
            pendingWarnings = 0
        }
        // The tools' rows changed in this drain: the Problems list (thousands
        // of rows in a long book) follows once, not once per TOOL frame.
        if problemsOwed, let model { publishProblems(model: model) }
        view?.flushLayout()
    }

    /// A tool's rows changed since the Problems list was last published.
    @ObservationIgnored private var problemsOwed = false

    /// Hands host events to the main thread as the reader thread does (tests:
    /// `EditorInstantTests` feeds a synthetic compile through it).
    @ObservationIgnored private(set) var delivery: EngineV3Delivery!

    /// Tests: called after each event from the host has been applied.
    @ObservationIgnored var afterEvent: ((EngineV3Reader.Output) -> Void)?

    /// Applies one event from the host and flushes (tests; the inbox
    /// applies a drain's events, then flushes once).
    func handle(_ out: EngineV3Reader.Output) {
        handleOne(out)
        flushEvents()
    }

    private func handleOne(_ out: EngineV3Reader.Output) {
        lastEventNs = MonotonicClock.nowNs()
        lastHostActivityNs = lastEventNs // the stall bound: the host is alive and working
        switch out {
        case .started(let j):
            typesettingID = j["id"]?.int.map(Int.init)
            if let id = typesettingID { caretBasisID = id } // the caret mark's basis (EngineV3CaretMark.swift)
            if j["keep"]?.bool == false { imagesRead = [] } // every image the run draws is sent again
            // A newer client compile (not a tools follow-up) ends the tool cycle it superseded.
            if let id = typesettingID, j["cause"]?.string != "tools" {
                newestClientStartedID = max(newestClientStartedID, id)
                // (nothing is marked here: a page of the last edit is old
                // again only where this compile's `PAGES` says so)
                newText = IndexSet(); sentPages = IndexSet()
                if let cycle = toolsCycleID, id > cycle { toolsCycleID = nil }
            } else if toolsShowChange {
                newText = sentPages
            }
            countsGeneration &+= 1; pendingWarnings = 0 // (a DONE's recount still on its way is the last run's)
            if !countsHeld { shownCounts = Counts(errors: errorCount, warnings: warningCount, firstError: firstError) }
            countsHeld = false
            if let model, problemHold.isTypingName(model: model, sent: lastSentID) {
                show(shownCounts)
                countsHeld = true
            } else {
                show(Counts())
            }
            compileFatal = false
            diagnostics = []; diags = []
            if j["keep"]?.bool == false {
                changeSourceMap(.reset) // span ids restart with the resource ids
                // Ids restart; the pages on screen stay (each resolved its own
                // resources when it arrived), stale until they are sent again,
                // and so do the stored pages of an instant reopen.
                markStale(Set(pages.keys.filter { !newText.contains($0) }))
                // Form ids restart too: each kept page keeps the forms it was
                // made with, even none (a run superseded between a page and
                // its FORM: the page draws no form, never a later run's).
                for (i, p) in pages where !p.formIDs.isEmpty && heldForms[i] == nil { heldForms[i] = forms }
                forms = [:]
            }
        case .page(let p, let compileID, let timing, let image):
            let index = Int(p.page.index)
            guard index < Self.maxPages else { log("PAGE \(index) ignored: beyond \(Self.maxPages) pages"); return }
            // (`shownHash`: a page turned by a new `/Rotate` alone has changed too)
            let changed = pages[index]?.page.shownHash != p.page.shownHash
            let sizeChanged = pages[index].map { $0.widthPt != p.widthPt || $0.heightPt != p.heightPt } ?? true
            pages[index] = p
            heldForms[index] = nil
            if p.needsPDFFallback || !p.formIDs.isEmpty { fallbackCandidates.insert(index) } else { fallbackCandidates.remove(index) }
            pageSizes[index] = CGSize(width: p.widthPt, height: p.heightPt)
            glyphIndexes.invalidate(index)
            pageInstalls &+= 1
            // The pill's count follows (#2816): the page's view shows it
            // current at once (`pageArrived`), and the pill kept the count
            // from the last `markStale` -- "1151 stale pages" through a whole
            // cold run while the pages on screen were current.
            if stale.remove(index) != nil, staleCount != stale.count { staleCount = stale.count }
            newText.insert(index); sentPages.insert(index)
            pdfFallback[index] = nil
            if index >= pageCount {
                let before = pageCount
                pageCount = index + 1; layoutRevision &+= 1
                // Stored pages the count now reaches again stay stale: only
                // the indexes it newly reaches (`markStale(stale)` walked
                // every page, per page: O(pages²) over a cold compile).
                if let s = snapshot?.0, before < min(pageCount, s.pages.count) {
                    for i in before ..< min(pageCount, s.pages.count) where pages[i] == nil { stale.insert(i) }
                    staleChangedNow()
                }
            } else if sizeChanged { layoutRevision &+= 1 }
            // (pageArrived re-lays out itself when the page is new or resized:
            // it does not wait for SwiftUI's updateNSView.)
            if changed { latency.pageOnMain(compile: compileID, timing: timing, at: MonotonicClock.nowNs()) }
            // The preview follows the edit (CaretFollow.swift): the recompiled
            // page is here, re-aim at the caret (debounced, never re-arms).
            if changed, compileID == lastSentID { model?.caretFollow.note(.recompile) }
            // The reader thread indexed a page it left for main to install with the caret mark.
            if let ix = image?.glyphIndex { glyphIndexes.seed(index, ix) }
            let onScreen = view?.pageArrived(index, changed: changed, compileID: compileID, image: image) ?? false
            // Another page may now show the caret's line (installed by the
            // reader thread, or still rastering): marked again on the next turn.
            if changed { scheduleCaretMark() }
            if changed { if onScreen { latency.headedOnScreen(compile: compileID) } else { latency.offscreen(compile: compileID) } }
            if logDone { log("PAGE \(index) compile \(compileID) changed \(changed) onScreen \(onScreen) image \(image.map { "\(type(of: $0.image)) \($0.pixelsPerPoint)" } ?? "nil") view \(view != nil)") }
        case .imageFile(let file):
            if let rel = projectPath(ofEngineFile: file) { imagesRead.insert(rel) } // (nil: TeX Live's, not the project's)
        case .sources(let src):
            changeSourceMap(.apply(src))
        case .spanShift(let s):
            changeSourceMap(.shift(s)) // O(its shifts): no span is touched (DL3SourceMap)
        case .form(let f):
            forms[f.page.index] = f
            view?.formArrived(f.page.index)
        case .pages(let j):
            // A complete count below the pages on screen is applied at DONE:
            // a run that stopped on a fatal error keeps the last good ones.
            if let n = j["count"]?.int { setCount(Int(n), complete: false) }
            var newStale = Set<Int>()
            for r in j["stale"]?.array ?? [] {
                if let range = Self.pageRange(r) { newStale.formUnion(range) }
            }
            for r in j["current"]?.array ?? [] {
                if let range = Self.pageRange(r) {
                    stale = stale.filter { !range.contains($0) } // O(stale), not O(range)
                    newText.insert(integersIn: range)
                }
            }
            // The host's "current" is about the pages it sent, never a stored one;
            // its "stale" also names pages a later pass may only refine.
            markStale(stale.union(newStale.filter { !newText.contains($0) }))
        case .diag(let d) where Self.toolOrigins.contains(d.origin):
            // A tool's message: diag-v1 sends bibtex's, biber's and makeindex's as
            // DIAGs. They belong with the tool's cycle, as a DIAGNOSTIC with a
            // `source` does, not with this compile's TeX rows, which the
            // follow-up compile's start clears.
            toolDiagnostics.append(Self.toolDiagnostic(d))
        case .diag(let d):
            diags.append(d)
            if EngineV3ErrorPolicy.isFatal(d) { compileFatal = true }
            // (an error can change how the ones before it read: recount, bounded: `recountSoon`)
            if d.severity == "error" { recountSoon() } else if d.severity == "warning" { pendingWarnings += 1 }
        case .diagnostic(let j) where j["source"]?.string != nil:
            toolDiagnostics.append(j) // bibtex/biber/makeindex (3.2), published at the tool's done
        case .diagnostic(let j):
            diagnostics.append(j)
            if j["severity"]?.string == "error" {
                if EngineV3ErrorPolicy.isFatal(message: j["message"]?.string ?? "") { compileFatal = true }
                recountSoon()
            } else { pendingWarnings += 1 }
        case .exportDone(let j):
            exportDone(j)
        case .done(let j, let compileID):
            let doneStart = DispatchTime.now().uptimeNanoseconds
            let probe = MainThreadProbe.begin()
            defer { lastDoneMainMs = Double(DispatchTime.now().uptimeNanoseconds - doneStart) / 1e6; MainThreadProbe.end("v3.done", probe) }
            let status = j["status"]?.string ?? "?"
            if logDone { log("DONE \(j)") }
            doneCount &+= 1
            if let after = afterNextDone { afterNextDone = nil; DispatchQueue.main.async(execute: after) }
            lastDone = j
            // (a compile stopped for the next key has shown nothing either, but
            // that key's compile will: only one that found nothing to typeset)
            if sentPages.isEmpty, status != "cancelled" || j["mode"]?.string == "unchanged" { toolsShowChange = true }
            if let model, imagesRead != model.project.graphicsWatchedSet { model.project.watchGraphics(imagesRead) }
            if status == "failed", let project, !project.exists, let model {
                compile(model: model, reason: "recover") // the copy vanished under the host
            }
            if status == "ok" || status == "error", let p = project {
                // what the run left is whole: the next copy may take it over
                Self.walkQueue.async { p.markComplete() }
            }
            if status != "cancelled" {
                let made = j["pages"]?.int.map { Int(min(max($0, 0), Int64(Self.maxPages))) } // (bounded: `setCount`)
                if madeNoPages != (status == "ok" && made == 0) { madeNoPages.toggle() }
                // A long list (a book's thousands of warnings, sent again by
                // every run) is counted off main (`recountOffMain`); the
                // status line's "recovered" follows its counts.
                let offMain = (diags.isEmpty ? diagnostics.count : diags.count) > Self.recountAtOnce
                let holding = model.map { problemHold.holds(compileID, model: $0, sent: lastSentID) } ?? false
                if holding, !countsHeld { show(shownCounts) }
                countsHeld = holding
                if !holding { _ = problemHold.take() } // this compile's rows replace what was held
                if !offMain { MainThreadProbe.time("v3.done.recount") { recount() } }
                doneNote = nil
                if compileFatal, let n = made, n < pageCount {
                    // TeX stopped (EngineV3ErrorPolicy): the pages it made
                    // before the stop are current, the last good ones after
                    // them stay on screen, stale, until a compile sends them.
                    let kept = pageCount - n
                    newText.remove(integersIn: n ..< pageCount); sentPages.remove(integersIn: n ..< pageCount)
                    markStale(Set(n ..< pageCount))
                    statusNote = "stopped: \(engineName) gives up here · \(n) new page\(n == 1 ? "" : "s"), \(kept) kept from the last compile · \(String(format: "%.0f", j["elapsed_ms"]?.double ?? 0)) ms"
                } else {
                    // A DONE without `pages` says nothing about them: the
                    // marks stay as they are (never "all current").
                    if let n = made {
                        setCount(n, complete: true)
                        newText.insert(integersIn: 0 ..< pageCount)
                        // A stored page the compile did not replace (it failed early)
                        // stays on screen, stale, until its page arrives.
                        markStale([])
                    }
                    // Best effort: TeX recovered from every error it reported.
                    let pages = pageCount, mode = j["mode"]?.string ?? "", ms = String(format: "%.0f", j["elapsed_ms"]?.double ?? 0)
                    func note(errors: Int) -> String {
                        let shown = status == "error" && errors == 0 ? "recovered" : status
                        return "\(shown) · \(mode) · \(pages) page\(pages == 1 ? "" : "s") · \(ms) ms"
                    }
                    let set = note(errors: errorCount)
                    statusNote = set
                    if offMain || holding, status == "error" {
                        doneNote = (set, note)
                    }
                }
                // The Problems line (gap B8): a compile that wrote no page, or
                // stopped on a fatal error, keeps the last ones.
                let failed = status == "failed" || compileFatal || (status == "error" && (j["pages"]?.int ?? 1) == 0)
                // A package that needs XeTeX or LuaTeX stopped it (fontspec, unicode-math,
                // xeCJK, \RequireXeTeX): unless its mode is set, the document moves to
                // Unicode mode, visibly (UnicodeFonts.swift; the preamble scan missed it).
                if offMain {
                    recountOffMain(unicode: status != "ok") { s in
                        if !s.countsHeld { s.settleDoneNote() } // (else with the counts, `showHeldProblems`)
                    }
                } else if status != "ok", let model,
                   let need = MainThreadProbe.time("v3.done.unicode", { Self.unicodeNeed(diags: diags, diagnostics: diagnostics) }) {
                    model.engineV3NeedsUnicodeFonts(need)
                }
                if compileFatal, compileID != auxRecoveryID, let model { recoverFromPoisonedAuxiliaryFiles(model: model) }
                if stale.isEmpty { snapshot = nil } // the compile's pages replaced the stored ones
                if status != "cancelled" {
                    lastPlace = nil
                    if let page = restoreScrollPage, page >= pageCount { restoreScrollPage = nil } // the document is shorter now
                }
                // (pages TeX made recovering from errors are a document's too; a stopped run's are not all there)
                if status == "ok" || (status == "error" && !compileFatal), compileID >= lastSentID { scheduleSnapshotSave() }
                if let model {
                    // TeX's line numbers refer to the texts this compile read,
                    // not the editor's now (typing went on meanwhile): the rows'
                    // byte ranges are taken from those, and they are the
                    // baseline the editor marks, the Problems panel's line
                    // labels and navigation rebase from to the current text
                    // (set before the rows, which read it).
                    let texts = textsCompiled(by: compileID, model: model)
                    model.setEngineV3CompiledDocuments(texts, keepingProblems: holding)
                    caretWindow = caretWindows[compileID] // the caret's edits since this compile was sent
                    compiledStamp &+= 1
                    prepareCaretLines(path: model.activePath, text: model.compiledDocuments[model.activePath])
                    // The rows are made from the compile's own inputs, off
                    // main for a long document (`publishProblems`); VoiceOver
                    // and the package scan follow their publication.
                    // An untrusted project's refused reads (not Live Share's:
                    // trusting does not end a session's confinement).
                    if let host, host.confined, !sessionPinned(model) {
                        let r = host.refusals()
                        if r != blockedReads { blockedReads = r }
                    } else if !blockedReads.isEmpty {
                        blockedReads = []
                    }
                    let tex = EngineV3ProblemsPipeline.TeXInput(
                        diags: diags, diagnostics: diags.isEmpty ? diagnostics : [], texts: texts, documents: model.documentTexts,
                        roots: Self.copyRoots(project?.root), mode: errorMode, engine: engineName)
                    if holding {
                        problemHold.hold(.init(compileID: compileID, tex: tex, failed: failed, editorRevision: model.editorRevision)) { [weak self] in self?.showHeldProblems() }
                    } else {
                        MainThreadProbe.time("v3.done.problems") { publishProblems(model: model, tex: tex, status: failed ? .failed : .ok, announce: true, scanPackages: compileID >= lastSentID) }
                    }
                }
                MainThreadProbe.time("v3.done.fallbacks") { loadFallbacks(pdf: j["pdf"]?.string) }
            }
            for k in compiledTexts.keys where k <= compileID { compiledTexts[k] = nil }
            for k in caretWindows.keys where k <= compileID { caretWindows[k] = nil }
            latency.done(compile: compileID, cancelled: status == "cancelled", hostFirstPageMs: j["first_page_ms"]?.double)
            if compileID >= lastSentID, compiling { compiling = false; compileRunningLong = false }
            if !compiling { scheduleSameTextCheck() }
            if let t = typesettingID, compileID >= t { typesettingID = nil }
            for k in unanswered.keys where k <= compileID { unanswered[k] = nil }
            if status != "cancelled" { settledGeneration = hostGeneration; setHostPriority(); lastDoneID = max(lastDoneID, compileID); contentStamp &+= 1; scheduleCaretMark() }
            restartsWithoutDone = 0 // this host finishes compiles
            maybeSendExport()
        case .progress:
            progressFrames += 1 // the stall bound's heartbeat (`lastHostActivityNs`, above)
        case .tool(let j):
            tool(j)
        case .exportError(let j):
            // An ERROR after the export's STARTED: its DONE follows, and until
            // then every frame is the export's; held compiles wait for it.
            if case .running(let id) = exportStage, j["id"]?.int.map(Int.init) == id {
                finishExport(.failure(.failed(j["message"]?.string ?? "the export failed")), awaitingDone: id)
            }
        case .error(let j):
            if case .running(let id) = exportStage, j["id"]?.int.map(Int.init) == id {
                // Refused before it started (no STARTED, so no DONE): nothing
                // of it is on the socket, the held compiles go now.
                finishExport(.failure(.failed(j["message"]?.string ?? "the export was refused")))
                sendHeld()
                return
            }
            statusNote = "error: \(j["code"]?.string ?? "?") \(j["message"]?.string ?? "")"
            log(statusNote)
            // A COMPILE refused before it started (the main file is gone):
            // no DONE follows, so it is over now.
            if let id = j["id"]?.int.map(Int.init), typesettingID != id, unanswered.removeValue(forKey: id) != nil,
               id >= lastSentID, compiling { compiling = false; compileRunningLong = false }
            if let project, !project.exists, let model { compile(model: model, reason: "recover") } else { resendRefused(j) }
        }
    }

    /// The host could not take a compile's changes (an edit past the end of
    /// its text, a full disk): its texts are no longer what was sent, so
    /// every document goes out whole, once until another compile is refused.
    private func resendRefused(_ j: DL3JSON) {
        guard ["request", "files"].contains(j["code"]?.string ?? ""), let id = j["id"]?.int.map(Int.init), id > resentID, let model else { return }
        sentTexts = [:]; hostBytes = [:]; fastPending = []; fastAnchors = [:]; fastCheck = [:]
        resentID = nextID
        compile(model: model, reason: "recover")
    }

    /// An open document has another name now.
    func documentRenamed(from path: String) { renamedAway.insert(path) }

    // MARK: the host's texts

    /// Seconds without a key or a compile before the host's files are compared (tests shorten it).
    @ObservationIgnored var sameTextCheckAfter: TimeInterval = 2
    /// Documents sent whole again because the host's file was another text (tests).
    @ObservationIgnored private(set) var driftsMended = 0

    /// Once after each run of keys, when nothing has been typed or compiled
    /// for a moment: does the model have the text the editor shows, and is
    /// each open document's file in the copy, which the host reads and
    /// writes, the text sent? For a key this is one timer at most (its
    /// compile's end sets it), and texts and files are compared off the main thread.
    private func scheduleSameTextCheck() {
        guard !sameTextCheck.waiting else { return }
        sameTextCheck.waiting = true
        DispatchQueue.main.asyncAfter(deadline: .now() + sameTextCheckAfter) { [weak self] in
            guard let self else { return }
            self.sameTextCheck.waiting = false
            // (a compile, a key held back or an export under way ends in a compile's end, which asks again)
            guard self.phase == .ready, !self.compiling, !self.exportRunning, !self.editsWaiting, self.fastPending.isEmpty,
                  self.problemHold.editor?.hasMarkedText() != true,
                  let project = self.project, project.exists, self.recreatingCopy !== project else { return }
            let quiet = Double(MonotonicClock.nowNs() &- self.problemHold.lastEditNs) / 1e9
            guard quiet >= self.sameTextCheckAfter else { return self.scheduleSameTextCheck() }
            self.compareHostTexts(project)
        }
    }

    private func compareHostTexts(_ project: EngineV3Mirror) {
        let texts = sentTexts, root = project.root, id = lastSentID, generation = hostGeneration
        let ref = EngineV3WeakRef(self)
        let edited = problemHold.lastEditNs
        let editor = problemHold.editor?.delegate as? SourceEditorView.Coordinator
        let known = editor?.lastKnownText, shown = problemHold.editor.flatMap { editor?.textAtHand(of: $0) }
        DispatchQueue.global(qos: .utility).async {
            let unreported = known.flatMap { known in shown.map { !$0.sameBytes(as: known) } } ?? false
            let drifts = texts.compactMap { path, text in
                EngineV3SameTextCheck.drift(of: root.appendingPathComponent(path), from: text).map { (path, $0) }
            }
            EngineV3Session.onMain {
                // Sent since: the files were read while the host may have been writing them.
                guard let s = ref.value, s.lastSentID == id, s.hostGeneration == generation, s.phase == .ready, let model = s.model,
                      s.problemHold.editor?.hasMarkedText() != true else { return }
                // (the model's text is the one the editor last gave or took: no newer one is on its way to it)
                if unreported, let known, s.problemHold.lastEditNs == edited, let tv = s.problemHold.editor,
                   let editor = tv.delegate as? SourceEditorView.Coordinator, editor.lastDocumentID == model.editorDocumentIdentity,
                   model.activeText.sameBytes(as: known) {
                    s.caretEditorEdited = true
                    return editor.takeUnreportedChange(in: tv) // (its compile's end asks again)
                }
                let mend = drifts.filter { s.sameTextCheck.mends($0.0) }
                s.sameTextCheck.checked(Set(drifts.map(\.0)))
                guard !mend.isEmpty else { return }
                for (path, d) in mend {
                    s.log("the engine's copy of a document was not the editor's text (\(d.held) bytes, not \(d.sent); different from byte \(d.at)): sent again whole")
                    s.sentTexts[path] = nil; s.hostBytes[path] = nil; s.fastAnchors[path] = nil; s.fastCheck[path] = nil
                    s.fastPending.remove(path)
                    s.driftsMended += 1
                }
                if model.autoCompile { s.compile(model: model, reason: "recover") } // else the next compile sends them
            }
        }
    }

    // MARK: instant reopen

    /// Pages on screen from the snapshot that no compile has sent yet: always stale.
    var storedOnScreen: Set<Int> {
        guard let s = snapshot?.0 else { return [] }
        return Set((0 ..< min(pageCount, s.pages.count)).filter { pages[$0] == nil })
    }

    /// The page size to lay out page `i` with: its display list's, else the snapshot's.
    func pageSize(_ i: Int) -> CGSize? {
        if let size = pageSizes[i] { return size }
        guard let s = snapshot?.0, i < s.pages.count else { return nil }
        return CGSize(width: s.pages[i].width, height: s.pages[i].height)
    }

    /// The stored bitmap of page `i`, when the display list has not sent it yet.
    func snapshotImageURL(_ i: Int) -> URL? {
        guard pages[i] == nil, let (s, dir) = snapshot, i < s.pages.count, let name = s.pages[i].image else { return nil }
        return dir.appendingPathComponent(name)
    }

    /// Shows the project's snapshot at once (pages stale) if its documents
    /// still hash to what they were.
    ///
    /// The other input files are checked off the main thread
    /// (`validateStored`): the pages go on screen at once, stale, and are
    /// dropped if the check fails.
    func showSnapshot(model: ShellModel) {
        let key = EngineV3Snapshot.key(for: model)
        if pages.isEmpty, let found = snapshot, key == openKey {
            // Already on screen (the compile of the open cleared the page
            // list): put its pages and stale marks back, not checked again.
            showStored(found)
            return
        }
        openKey = key
        guard pages.isEmpty, let key, let root = model.project.projectRoot,
              let found = EngineV3Snapshot.loadDocuments(projectKey: key, documents: model.documents.map { ($0.path, $0.text) }) else {
            snapshot = nil
            // No stored pages: the compile's page is scrolled to when it comes.
            if pages.isEmpty, let page = lastPlace?.page, page > 0 { restoreScrollPage = page }
            return
        }
        showStored(found)
        restoreCaret(found.0, model: model)
        validateStored(found, root: root)
    }

    /// Puts the editor's caret back where the snapshot's session left it:
    /// its documents hash as they did, so the offset is still the same
    /// place (no line table is built). Not when the document is not open
    /// or cannot be switched to, nor in another tab than the one a restart
    /// brought back (`tabRestoredFor`): the snapshot is as old as the last
    /// compile, the window list as the last tab change.
    func restoreCaret(_ s: EngineV3Snapshot, model: ShellModel) {
        if let lastPlace, lastPlace.saved >= s.savedAt { return } // it has the newer caret, already shown
        guard let path = s.caretPath, let at = s.caretUTF16,
              let doc = model.documents.first(where: { $0.path == path }), at <= doc.text.utf16.count else { return }
        if path != model.activePath {
            if let url = tabRestoredFor, url == model.documentURL { return }
            if case .refused = model.project.switchDocument(to: path, passive: true) { return }
        }
        let ns = NSRange(location: at, length: 0)
        model.selection = .init(path: path, nsRange: ns, token: (model.selection?.token ?? 0) + 1, passive: true)
        model.caretUTF16 = at
        model.caretLengthUTF16 = 0
    }

    /// The project whose tabs the app's restart brought back (`ProjectWindows.restore`).
    @ObservationIgnored var tabRestoredFor: URL?

    /// Checks a shown snapshot's other input files on the snapshot queue;
    /// drops its pages if any changed (or the folder cannot be listed).
    func validateStored(_ found: (EngineV3Snapshot, URL), root: URL) {
        let s = found.0
        Self.snapshotQueue.async { [weak self] in
            let ok = EngineV3Snapshot.inputsMatch(s, root: root)
            EngineV3Session.onMain {
                guard let self, !ok, let shown = self.snapshot, shown.1 == found.1, shown.0.savedAt == s.savedAt else { return }
                self.log("snapshot: inputs changed outside the app; stored pages dropped")
                self.dropStored()
            }
        }
    }

    /// Takes the stored pages off screen (their inputs changed).
    func dropStored() {
        snapshot = nil
        if pages.isEmpty { pageCount = 0 }
        markStale(stale.filter { pages[$0] != nil })
        layoutRevision &+= 1
        view?.dropStored()
        view?.relayout()
    }

    /// Puts a loaded snapshot on screen, every page stale (internal for tests).
    func showStored(_ found: (EngineV3Snapshot, URL)) {
        snapshot = found
        log("snapshot: \(found.0.pages.count) pages from \(found.1.lastPathComponent) (view \(view != nil)) at +\(Double(MonotonicClock.nowNs() &- (openStartNs ?? 0)) / 1e6) ms")
        pageCount = found.0.pages.count
        // where the user was: scrolled to at the first layout with a width,
        // and the open's compile typesets it first (`viewport`)
        let newer = lastPlace.flatMap { $0.saved >= found.0.savedAt ? $0.page : nil }
        if let v = newer ?? found.0.visiblePage, v < pageCount { restoreScrollPage = v > 0 ? v : nil }
        markStale([])
        layoutRevision &+= 1
        view?.relayout()
    }

    /// A page was committed to the screen: open → pixels bookkeeping.
    func noteOpenPixels(current: Bool) {
        guard let o = openStartNs else { return }
        let now = MonotonicClock.nowNs()
        if openFirstPixelsNs == nil || (current && openFirstCurrentNs == nil) { log("open pixels (\(current ? "current" : "stored")) at +\(Double(now &- o) / 1e6) ms") }
        if openFirstPixelsNs == nil { openFirstPixelsNs = now }
        if current, openFirstCurrentNs == nil { openFirstCurrentNs = now }
    }

    /// Saves the pages near the viewport (and the first ones) for the next open, after the compile settles.
    private func scheduleSnapshotSave() {
        snapshotSave?.cancel()
        // The pages are of the texts last sent (typing during the compile
        // does not count) and of the input files as last synced.
        guard let model, let key = EngineV3Snapshot.key(for: model), let root = project?.source, root == model.project.projectRoot,
              !focus.isActive, // a focused chapter's pages are not the document's (EngineV3FocusChapter.swift)
              let synced = inputsAtSync, fastPending.isEmpty,
              pageCount > 0, (0 ..< pageCount).allSatisfy({ pageSizes[$0] != nil }) else { return }
        let visible = visiblePage
        var chosen: [Int: DL3PreparedPage] = [:]
        for i in Array(0 ..< min(3, pageCount)) + Array(max(0, visible - 2) ... min(pageCount - 1, visible + 5)) where chosen.count < EngineV3Snapshot.maxPages {
            // (a page holding an older run's forms is not saved: the save draws with the live table)
            if heldForms[i] == nil { chosen[i] = pages[i] }
        }
        let sizes = (0 ..< pageCount).map { pageSizes[$0]! }
        // The texts' SHA-256 on the snapshot queue, not here: a 4 MB document
        // is milliseconds of main thread at every keystroke's DONE.
        let texts = model.documents.map { (path: $0.path, text: sentTexts[$0.path] ?? $0.text) }
        let formsCopy = forms, main = mainFile
        let ppp = view?.currentPixelsPerPoint ?? 2
        let dark = model.darkPreview
        // (a reopen uses it only when the documents hash as `docs` does, and
        // only within the text: `restoreCaret`)
        let caret = (path: model.activePath, utf16: model.caretUTF16)
        let item = DispatchWorkItem {
            let docs = EngineV3Snapshot.hashes(texts)
            // An input changed since the sync (outside the app): the pages
            // may not show it, so nothing is saved (the old snapshot no
            // longer matches either).
            let others = EngineV3Snapshot.others(synced, documents: docs.keys)
            guard let now = EngineV3Snapshot.inputs(root: root), EngineV3Snapshot.others(now, documents: docs.keys) == others else { return }
            EngineV3Snapshot.save(projectKey: key, main: main, documents: docs, inputs: others, sizes: sizes, pages: chosen,
                                  forms: formsCopy, pixelsPerPoint: ppp > 0 ? ppp : 2, dark: dark,
                                  visiblePage: visible, caret: caret)
        }
        snapshotSave = item
        Self.snapshotQueue.asyncAfter(deadline: .now() + 1.5, execute: item)
    }

    /// Sets the stale marks: `s` and, always, every stored page not yet
    /// replaced (`storedOnScreen`). Every write of the marks goes through here.
    private func markStale(_ s: Set<Int>) {
        stale = s.union(storedOnScreen)
        staleChangedNow()
    }

    private func staleChangedNow() {
        let n = stale.count
        if staleCount != n { staleCount = n }
        view?.staleChanged()
    }

    /// DIAGNOSTIC messages as Problems-panel diagnostics: a file of the
    /// project (the engine names the copy's path) maps back to the editor's
    /// document and the reported line's byte range; anything else (a
    /// package file) keeps its place in the message.
    static func problems(_ diags: [DL3JSON], model: ShellModel, projectRoot: URL?, texts: [String: String]? = nil,
                         mode: EngineV3ErrorPolicy.Mode = .bestEffort, engine: String = "pdfLaTeX") -> [RuntimeV1.Diagnostic] {
        problems(diags, documents: model.documentTexts, roots: copyRoots(projectRoot), texts: texts, mode: mode, engine: engine)
    }

    /// `problems(_:model:…)` from the editor's texts by path (`documents`)
    /// and the copy's roots (`copyRoots`): on any thread (EngineV3Problems.swift).
    nonisolated static func problems(_ diags: [DL3JSON], documents: [String: String], roots: [String], texts: [String: String]? = nil,
                                     mode: EngineV3ErrorPolicy.Mode = .bestEffort, engine: String = "pdfLaTeX",
                                     copyTexts: EngineV3CopyTexts? = nil) -> [RuntimeV1.Diagnostic] {
        let kept = EngineV3ErrorPolicy.keptErrors(diags.map(Self.policyItem), mode: mode)
        var lines = EngineV3LineIndexes()
        let copyTexts = copyTexts ?? EngineV3CopyTexts(roots: roots)
        func copyText(_ file: String) -> String? { copyTexts.text(file) }
        return diags.enumerated().map { i, d in
            let error = d["severity"]?.string == "error"
            let severity: RuntimeV1.Severity = error && kept.contains(i) ? .error : .warning
            var message = d["message"]?.string ?? "(no message)"
            if error, !kept.contains(i) { message = EngineV3ErrorPolicy.marked(message, engine: engine) }
            var source: RuntimeV1.SourceRange?
            if let reported = d["file"]?.string {
                let file = Self.relativeToCopy(reported, roots: roots)
                let line = Int(d["line"]?.int ?? 0)
                if let text = texts?[file] ?? documents[file] ?? (line > 0 ? copyText(file) : nil), line > 0,
                   let range = lines.range(file, text, line: line) {
                    source = RuntimeV1.SourceRange(path: file, startByte: range.lowerBound, endByte: range.upperBound)
                } else {
                    message = "\((file as NSString).lastPathComponent)\(line > 0 ? ":\(line)" : ""): " + message
                }
            }
            return RuntimeV1.Diagnostic(severity: severity, message: message, source: source, recovery: nil, code: "engine-v3")
        }
    }

    /// Every spelling of the project copy's root, each ending in "/": as the
    /// app made it (standardized: /var/folders/...), its real path (realpath:
    /// /private/var/folders/..., what the host's getcwd() returns and so what
    /// the display list's side table names a box's place by), and
    /// Foundation's resolution of its links. Empty without a root.
    nonisolated static func copyRoots(_ root: URL?) -> [String] {
        guard let root else { return [] }
        let standardized: String = root.standardizedFileURL.path
        var spellings: [String] = [standardized]
        if let p = realpath(standardized, nil) {
            spellings.append(String(cString: p))
            free(p)
        }
        spellings.append(root.resolvingSymlinksInPath().path)
        var out: [String] = []
        for r in spellings {
            let prefix = r.hasSuffix("/") ? r : r + "/"
            if !out.contains(prefix) { out.append(prefix) }
        }
        return out
    }

    /// A file the engine names, relative to the project copy when it is
    /// inside it under any of `roots` (`copyRoots`), else as given; a
    /// leading "./" dropped. An absolute name under none of them is matched
    /// once more by its own real path (a link anywhere above the copy).
    nonisolated static func relativeToCopy(_ file: String, roots: [String]) -> String {
        var f: String = file
        while f.hasPrefix("./") { f.removeFirst(2) }
        if let r = roots.first(where: { f.hasPrefix($0) }) {
            f.removeFirst(r.count)
            return f
        }
        guard f.hasPrefix("/"), !roots.isEmpty, let p = realpath(f, nil) else { return f }
        let real = String(cString: p)
        free(p)
        if let r = roots.first(where: { real.hasPrefix($0) }) { return String(real.dropFirst(r.count)) }
        return f
    }

    /// diag-v1 DIAGs as Problems-panel diagnostics: the source range is the
    /// reported token/command (`range`, byte columns of `line`) or TeX's split
    /// (`col`), so a click lands on the exact column; the macro chain and
    /// TeX's help text become the row's notes and help.
    static func problems(diags: [DL3Diag], model: ShellModel, projectRoot: URL?, texts: [String: String]? = nil,
                         mode: EngineV3ErrorPolicy.Mode = .bestEffort, engine: String = "pdfLaTeX") -> [RuntimeV1.Diagnostic] {
        problems(diags: diags, documents: model.documentTexts, roots: copyRoots(projectRoot), texts: texts, mode: mode, engine: engine)
    }

    /// `problems(diags:model:…)` from the editor's texts by path and the
    /// copy's roots: on any thread (EngineV3Problems.swift).
    nonisolated static func problems(diags: [DL3Diag], documents: [String: String], roots: [String], texts: [String: String]? = nil,
                                     mode: EngineV3ErrorPolicy.Mode = .bestEffort, engine: String = "pdfLaTeX",
                                     copyTexts: EngineV3CopyTexts? = nil) -> [RuntimeV1.Diagnostic] {
        // TeX's errors it recovered from (EngineV3ErrorPolicy): warnings under best effort.
        let kept = EngineV3ErrorPolicy.keptErrors(diags.map(Self.policyItem), mode: mode)
        let recovered = Set(diags.indices.filter { diags[$0].severity == "error" && !kept.contains($0) })
        // Each file once (a `realpath` per row and trace frame was a fifth of a long book's DONE).
        var relative: [String: String] = [:]
        func rel(_ file: String) -> String {
            if let r = relative[file] { return r }
            let r = Self.relativeToCopy(file, roots: roots)
            relative[file] = r
            return r
        }
        // Rows that say the same thing as another fold into it (EngineV3DiagPresent.folds).
        let folds = EngineV3DiagPresent.folds(diags, kept: kept)
        let stopped = Set(folds.filter { EngineV3DiagPresent.isStop(diags[$0.key].code) && !EngineV3DiagPresent.isStop(diags[$0.value].code) }.map(\.value))
        let projectTexts: [String: String] = texts ?? documents
        let copyTexts = copyTexts ?? EngineV3CopyTexts(roots: roots)
        // A row in a file no tab has open maps through the copy's text (#2819).
        func text(_ file: String) -> String? { texts?[file] ?? documents[file] ?? copyTexts.text(file) }
        var chapters: [String: String]?, characters: [String: RuntimeV1.SourceRange?] = [:]
        func project() -> [String: String] {
            if chapters == nil { chapters = EngineV3Mistake.withChapters(projectTexts, text: copyTexts.text) }
            return chapters!
        }
        var lines = EngineV3LineIndexes()
        // Made once for all the rows (EDITOR-FREEZE: a long book's thousands
        // of rows each searched every text at each DONE, seconds on main): a
        // macro's project definition, by name and place, and the labels by key.
        var definitions: [String: (site: EngineV3DiagPresent.Site, body: Range<Int>?)?] = [:]
        func definition(_ name: String, near: (path: String, line: Int)?) -> (site: EngineV3DiagPresent.Site, body: Range<Int>?)? {
            let key = near.map { "\(name)\u{0}\($0.path)\u{0}\($0.line)" } ?? name
            if let hit = definitions[key] { return hit }
            let found = EngineV3DiagPresent.definition(of: name, in: projectTexts, near: near)
            definitions[key] = .some(found)
            return found
        }
        var labelSites: [String: [EngineV3DiagPresent.Site]]?
        var loadSites: [String: EngineV3DiagPresent.Site?] = [:]
        // The first error at each text.
        struct Text: Hashable { var file: String, line: Int, from: Int, to: Int }
        var firstAt: [Text: DL3Diag] = [:]
        return diags.enumerated().compactMap { i, d in
            guard d.severity != "info" else { return nil } // \show, tight/loose boxes: not problems
            guard folds[i] == nil else { return nil }
            // (read only for TeX's undefined control sequence: its headline, and `packageHint` and `fix` below)
            let undefined = d.code == EngineV3Fixes.undefinedCode
            let named = undefined ? EngineV3Fixes.undefinedName(trace: d.trace.map { ($0.kind, $0.before) }) : nil
            var message = undefined
                ? EngineV3DiagPresent.undefinedHeadline(named ?? d.trace.first.flatMap { EngineV3DiagPresent.lastControlWord($0.before) })
                : EngineV3DiagPresent.headline(code: d.code, message: d.message)
            if EngineV3DiagPresent.endedEarly(d) { message = "The file ended before \\end{document}" }
            if let whole = EngineV3DiagPresent.packageHeadline(message, code: d.code, detail: d.detail) { message = whole }
            var source: RuntimeV1.SourceRange?
            var outside: String? // what a message from a file outside the project says about its place
            var filePrefix = ""
            func frames() -> [(file: String, line: Int, col: Int?)] {
                d.trace.filter { $0.kind == "file" }.compactMap { f in f.loc?.file.map { (file: rel($0), line: f.loc?.line ?? 0, col: f.loc?.col) } }
            }
            if let file = d.file.map(rel) {
                if let line = d.line, let text = text(file), let lineRange = lines.range(file, text, line: line) {
                    let len = lineRange.count
                    let (a, b): (Int, Int) = {
                        if let r = d.range { return (min(r.0, len), min(max(r.1, r.0), len)) }
                        if let c = d.col { return (min(c, len), min(c, len)) }
                        return (0, len)
                    }()
                    var end = lineRange.lowerBound + b
                    // A box: from its first character to its last (the display list's side table).
                    if EngineV3DiagPresent.boxKind(d.code) != nil, let e = d.end, e.file.map(rel) == file, let el = e.line, let ec = e.col,
                       el >= line, let endLine = lines.range(file, text, line: el), lineRange.lowerBound + a <= endLine.lowerBound + min(ec, endLine.count) {
                        end = endLine.lowerBound + min(ec, endLine.count)
                    }
                    source = RuntimeV1.SourceRange(path: file, startByte: lineRange.lowerBound + a, endByte: end)
                } else if let found = EngineV3Mistake.outside(d, file: file, frames: frames(), texts: projectTexts, text: text, range: { lines.range($0, $1, line: $2) }) {
                    (source, outside) = (found.source, found.note)
                } else {
                    filePrefix = "\((file as NSString).lastPathComponent)\(d.line.map { ":\($0)" } ?? "")\(d.col.map { ":\($0 + 1)" } ?? ""): "
                    message = filePrefix + message
                }
            }
            var notes: [String] = []
            var labels: [RuntimeV1.Diagnostic.Label] = []
            var defFix: RuntimeV1.Diagnostic.Help?
            if EngineV3DiagPresent.boxKind(d.code) != nil, let note = EngineV3DiagPresent.boxNote(d.message) {
                notes.append(note)
                // TeX's display of the box (fonts and all) only where the row has no text to show.
                if source == nil, let detail = d.detail, !detail.isEmpty { notes.append(detail) }
            } else if let detail = d.detail.flatMap(EngineV3Explain.plainDetail), EngineV3Mistake.missingFont(detail) == nil { notes.append(detail) }
            let macros = d.trace.filter { $0.kind == "macro" }
            for (k, f) in macros.enumerated() {
                let name = (f.name ?? "a macro").trimmingCharacters(in: .whitespacesAndNewlines)
                var def = f.def.flatMap { l in l.file.map { "\(rel($0))\(l.line.map { ":\($0)" } ?? "")" } }
                // The definition in the project's text: where the engine says it was made (#1593),
                // else (the engine names no site) the project's one definition of it.
                let near = f.def.flatMap { l in l.file.map { (path: rel($0), line: l.line ?? Int.max) } }
                let found = near.flatMap { definition(name, near: $0) } ?? (def == nil ? definition(name, near: nil) : nil)
                if let found {
                    def = found.site.label
                    labels.append(.init(source: found.site.source, text: "\(name) is defined at \(found.site.label)", primary: false))
                    // The error is inside this (innermost) macro: the undefined name in its definition.
                    if k == 0, d.code == EngineV3Fixes.undefinedCode, let body = found.body, let cs = EngineV3DiagPresent.lastControlWord(f.before),
                       let at = EngineV3DiagPresent.occurrence(of: cs, in: body, path: found.site.path, texts: projectTexts) {
                        labels.append(.init(source: at.source, text: "\(cs) is undefined (in \(name) at \(at.label))", primary: false))
                        let close = EngineV3Fixes.closestCommands(String(cs.dropFirst()), vocabulary: Completion.defaultSupported)
                        if close.count == 1 {
                            defFix = .init(message: "did you mean \\\(close[0])? (in the definition of \(name), \(at.label))",
                                           replacement: .init(startByte: at.start, endByte: at.end, text: "\\" + close[0], path: at.path))
                        }
                    }
                }
                // Only a macro with a known definition (the user's, in effect): the
                // kernel's own (\GenericWarning, \@setref, \use_i:nn) say nothing to the
                // author, nor does a name with @ that the project's text does not define
                // (\reserved@a, which LaTeX made while it read the document), nor one a
                // package outside the project defines, nor LaTeX's nameless and spaced ones.
                if let def, found != nil || !(name.isEmpty || def.hasPrefix("/") || name.contains { "@_: \n".contains($0) }) {
                    notes.append("in \(name) (defined at \(def))")
                }
            }
            // A problem inside a project package or class is also marked where
            // the document loads it (#2824; EditorDiagnostics.packageHints).
            if let source, ProjectManifest.isPackagePath(source.path) {
                let frames = frames().map { (file: $0.file, line: $0.line) }
                let outer = frames.drop { $0.file == source.path }.first.map { "\($0.file):\($0.line)" } ?? ""
                let key = source.path + "\u{0}" + outer
                if loadSites[key] == nil { loadSites[key] = .some(EngineV3PackageSite.site(of: source.path, in: projectTexts, near: frames)) }
                if let site = loadSites[key] ?? nil {
                    labels.append(.init(source: site.source, text: "\(ProjectManifest.packageDisplayName(source.path)) is loaded here", primary: false))
                }
            }
            if !labels.isEmpty, let source { labels.insert(.init(source: source, text: "", primary: true), at: 0) }
            let help = EngineV3Explain.plainHelp(d.help, code: d.code, message: d.message).map { RuntimeV1.Diagnostic.Help(message: $0) }
            var row = RuntimeV1.Diagnostic(severity: d.severity == "error" && !recovered.contains(i) ? .error : .warning, message: message, source: source,
                                           recovery: nil, code: d.code.isEmpty ? "engine-v3" : d.code,
                                           labels: labels.isEmpty ? nil : labels, notes: notes.isEmpty ? nil : notes, help: help)
            if stopped.contains(i), let stop = EngineV3Explain.explanation(code: "tex/emergency-stop", message: "") {
                row.notes = (row.notes ?? []) + [stop]
            }
            // A plain-language explanation and, where mechanical, a fix (EngineV3Explain.swift).
            if d.code == "latex/multiply-defined-label", labelSites == nil, let texts { labelSites = EngineV3DiagPresent.labelSites(in: texts) }
            var explained = EngineV3Explain.apply(row, code: d.code, message: d.message, texts: texts, undefinedName: named,
                                                  labelSites: labelSites)
            if let defFix, explained.help?.replacement == nil {
                if let tex = explained.help?.message, !tex.isEmpty { explained.notes = (explained.notes ?? []) + [tex] }
                explained.help = defFix
            }
            // "did you mean \textbf?": the old engine's mechanical fix, only
            // where the range is the very name TeX reports (EngineV3Fixes.swift).
            if undefined, let texts, explained.help?.replacement == nil { explained = EngineV3Fixes.fix(explained, named: named, texts: texts) }
            if let outside { explained.notes = (explained.notes ?? []) + [outside] }
            // The mistake itself, where TeX noticed it later or elsewhere (EngineV3Mistake.swift).
            explained = EngineV3Mistake.apply(explained, code: d.code, message: d.message, detail: d.detail, text: text,
                                            project: project)
            // (TeX names no place for a character its font lacks: the first one in the project)
            if d.code == "tex/missing-character", explained.source == nil, let c = EngineV3Mistake.missingCharacter(d.message) {
                if characters[c] == nil { characters[c] = .some(EngineV3Mistake.first(c, in: project())) }
                explained.source = characters[c]!
            }
            if d.severity == "error", let file = d.file, let line = d.line, let r = d.range, r.1 > r.0 {
                let here = Text(file: file, line: line, from: r.0, to: r.1)
                if let first = firstAt[here] {
                    if EngineV3Mistake.follows(d, first), explained.source == source {
                        explained.notes = [EngineV3Mistake.consequence]
                        if explained.help?.replacement == nil { explained.help = nil }
                    }
                } else { firstAt[here] = d }
            }
            // (a row that has found its place no longer names another in its message)
            if !filePrefix.isEmpty, explained.source != nil, explained.message.hasPrefix(filePrefix) { explained.message.removeFirst(filePrefix.count) }
            if recovered.contains(i) { explained.message = EngineV3ErrorPolicy.marked(explained.message, engine: engine) }
            return explained
        }
    }

    /// The programs whose messages the host sends besides TeX's
    /// (`Tool::name`, crates/flashtex-engine/src/host/external.rs).
    nonisolated static let toolOrigins: Set<String> = ["bibtex", "biber", "makeindex", "makeglossaries", "pythontex", "bib2gls"]

    /// A tool's DIAG as the DIAGNOSTIC a host without diag-v1 sends for it.
    nonisolated static func toolDiagnostic(_ d: DL3Diag) -> DL3JSON {
        var o: [String: DL3JSON] = [
            "id": .int(Int64(d.id)), "severity": .string(d.severity ?? "warning"),
            "message": .string("\(d.origin): \(d.message)"), "source": .string(d.origin),
        ]
        if let f = d.file { o["file"] = .string(f) }
        if let l = d.line { o["line"] = .int(Int64(l)) }
        return .object(o)
    }

    nonisolated static func policyItem(_ d: DL3Diag) -> EngineV3ErrorPolicy.Item {
        .init(error: d.severity == "error", fatal: EngineV3ErrorPolicy.isFatal(d), line: d.line)
    }

    nonisolated static func policyItem(_ j: DL3JSON) -> EngineV3ErrorPolicy.Item {
        let error = j["severity"]?.string == "error"
        // `fatal`: a row that is an error whatever TeX's policy (a flashtex.toml syntax error, #2820;
        // a tool's own error, which no TeX recovered from: never "pdfLaTeX would report an error here").
        let fatal = j["fatal"]?.bool == true || j["source"]?.string != nil
            || EngineV3ErrorPolicy.isFatal(message: j["message"]?.string ?? "")
        return .init(error: error, fatal: error && fatal, line: j["line"]?.int.map(Int.init))
    }

    /// `recount` after an error arrived mid-run. A recount walks every
    /// diagnostic so far, so one per error was O(errors × diagnostics) on
    /// main over a run (a book's thousands of recovered errors: pdfTeX's
    /// 100-error stop is per paragraph). A short list (`recountAtOnce`) is
    /// recounted at once; a longer one at most so often that recounting
    /// takes about a ninth of main's time (`recountSpacing` times its last
    /// duration apart), the rest coalesced into one later recount. DONE
    /// always recounts, so its counts are exact.
    ///
    /// "At once" is at the end of the drain (`flushEvents`): nothing is
    /// drawn between a drain's events, so a recount per error in it was
    /// pure cost, O(errors²) on main per run. A document typed with 121
    /// errors per run spent 80-90 ms of main's time per key on it.
    private func recountSoon() {
        let n = diags.isEmpty ? diagnostics.count : diags.count
        let now = MonotonicClock.nowNs()
        if n <= Self.recountAtOnce || now &- lastRecountEndNs >= lastRecountNs &* Self.recountSpacing {
            recountOwed = true
            recountAtFlush = true
            return
        }
        recountOwed = true
        guard !recountScheduled else { return }
        recountScheduled = true
        let wait = lastRecountNs &* Self.recountSpacing &- (now &- lastRecountEndNs)
        DispatchQueue.main.asyncAfter(deadline: .now() + .nanoseconds(Int(min(wait, 500_000_000)))) { [weak self] in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.recountScheduled = false
                if self.recountOwed { self.recount() }
            }
        }
    }

    static let recountAtOnce = 256
    static let recountSpacing: UInt64 = 8
    @ObservationIgnored private var recountOwed = false
    /// `recountSoon` left the recount to the end of the drain.
    @ObservationIgnored private var recountAtFlush = false
    @ObservationIgnored private var recountScheduled = false
    @ObservationIgnored private var lastRecountNs: UInt64 = 0
    @ObservationIgnored private var lastRecountEndNs: UInt64 = 0
    /// Diagnostics the counts have walked on main (tests: the cost of a run's DIAGs).
    @ObservationIgnored private(set) var recountVisits = 0

    /// The pane's counts and first error from the compile's diagnostics so
    /// far, under `errorMode`: an error TeX recovered from counts as a
    /// warning under best effort, and is not the pane's first error.
    private func recount() {
        let startNs = MonotonicClock.nowNs()
        defer {
            let end = MonotonicClock.nowNs()
            lastRecountNs = end &- startNs
            lastRecountEndNs = end
            recountOwed = false
        }
        recountVisits &+= diags.isEmpty ? diagnostics.count : diags.count
        countsGeneration &+= 1 // (a DONE's recount still on its way is older)
        apply(Self.counts(diags: diags, diagnostics: diagnostics, mode: errorMode))
    }

    /// What `recount` sets.
    struct Counts: Sendable {
        var errors = 0, warnings = 0
        var firstError: String?
        /// The package that needs XeTeX or LuaTeX (UnicodeFonts.swift), when asked for.
        var unicodeNeed: UnicodeFontsNeed?
    }

    private func apply(_ c: Counts) {
        pendingWarnings = 0
        if !countsHeld { show(c) }
    }

    private func show(_ c: Counts) {
        if errorCount != c.errors { errorCount = c.errors }
        if warningCount != c.warnings { warningCount = c.warnings }
        if firstError != c.firstError { firstError = c.firstError }
    }

    /// The status line set at the last DONE, unless something replaced it since, with the counts now shown.
    private func settleDoneNote() {
        if let d = doneNote, statusNote == d.set { statusNote = d.note(errorCount) }
        doneNote = nil
    }

    /// The caret moved, the document switched, or ⌘B was pressed
    /// (`asked`): what was held shows, unless the edit that moved the caret
    /// has a compile coming. Free when nothing is held; looked at on the next
    /// turn, once a keystroke's text and caret have both landed.
    func recheckHeldProblems(asked: Bool = false) {
        if asked { problemHold.lastEditNs = 0 }
        guard problemHold.held != nil else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self, let model = self.model, let held = self.problemHold.held else { return }
            if asked { self.showHeldProblems(); return }
            guard !self.problemHold.isTypingName(model: model, sent: self.lastSentID) else { return }
            if held.compileID >= self.lastSentID, held.editorRevision == model.editorRevision { self.showHeldProblems() }
        }
    }

    /// Shows the held compile's Problems, counts and outcome.
    private func showHeldProblems() {
        guard let held = problemHold.take(), let model else { return }
        let tex = held.tex, generation = countsGeneration, ref = EngineV3WeakRef(self)
        let show: @MainActor @Sendable (Counts) -> Void = { c in
            // (a newer run's STARTED or DONE has its own counts)
            guard let s = ref.value, s.countsGeneration == generation else { return }
            s.countsHeld = false
            s.show(c)
            s.settleDoneNote()
        }
        if tex.diags.count + tex.diagnostics.count <= Self.recountAtOnce {
            show(Self.counts(diags: tex.diags, diagnostics: tex.diagnostics, mode: tex.mode))
        } else {
            Self.countsQueue.async {
                let c = Self.counts(diags: tex.diags, diagnostics: tex.diagnostics, mode: tex.mode)
                Self.onMain { show(c) }
            }
        }
        model.showProblemsOfCompiledDocuments()
        publishProblems(model: model, tex: tex, status: held.failed ? .failed : .ok, announce: true, scanPackages: held.compileID >= lastSentID)
    }

    /// Another project, or the session stopped: what was held is gone.
    private func dropHeldProblems() {
        _ = problemHold.take()
        model?.showProblemsOfCompiledDocuments()
        countsHeld = false
        shownCounts = Counts()
    }

    /// The counts of `diags` (diag-v1), else of `diagnostics`, under `mode`.
    nonisolated static func counts(diags: [DL3Diag], diagnostics: [DL3JSON], mode: EngineV3ErrorPolicy.Mode) -> Counts {
        var c = Counts()
        if !diags.isEmpty {
            let kept = EngineV3ErrorPolicy.keptErrors(diags.map(Self.policyItem), mode: mode)
            let folds = EngineV3DiagPresent.folds(diags, kept: kept) // as the Problems rows count them
            for (i, d) in diags.enumerated() where folds[i] == nil {
                if d.severity == "error", kept.contains(i) {
                    c.errors += 1
                    if c.firstError == nil {
                        let at = [d.file.map { ($0 as NSString).lastPathComponent }, d.line.map(String.init), d.col.map { String($0 + 1) }].compactMap { $0 }.joined(separator: ":")
                        c.firstError = (at.isEmpty ? "" : at + ": ") + EngineV3DiagPresent.headline(code: d.code, message: d.message)
                    }
                } else if d.severity == "error" || d.severity == "warning" { c.warnings += 1 }
            }
        } else {
            let kept = EngineV3ErrorPolicy.keptErrors(diagnostics.map(Self.policyItem), mode: mode)
            for (i, j) in diagnostics.enumerated() {
                if j["severity"]?.string == "error", kept.contains(i) {
                    c.errors += 1
                    if c.firstError == nil {
                        let file = j["file"]?.string.map { ($0 as NSString).lastPathComponent }
                        let at = [file, j["line"]?.int.map { String($0) }].compactMap { $0 }.joined(separator: ":")
                        c.firstError = (at.isEmpty ? "" : at + ": ") + (j["message"]?.string ?? "error")
                    }
                } else { c.warnings += 1 }
            }
        }
        return c
    }

    /// The package that needs XeTeX or LuaTeX in a run's diagnostics (UnicodeFonts.swift).
    nonisolated static func unicodeNeed(diags: [DL3Diag], diagnostics: [DL3JSON]) -> UnicodeFontsNeed? {
        diags.lazy.compactMap(UnicodeFonts.need(in:)).first
            ?? diagnostics.lazy.compactMap({ UnicodeFonts.need(message: $0["message"]?.string ?? "", detail: $0["detail"]?.string) }).first
    }

    /// A DONE's counts (and, for a run that did not succeed, its Unicode
    /// scan) over a long list: made on `countsQueue`, not main. Typing in a
    /// long book answers every key with a DONE, and these walks over its
    /// thousands of warnings were half of main's longest turns while
    /// typing on infdesc-x2's late page (lane app-stall, 2026-12-12). The
    /// counts are applied unless they moved on meanwhile (a newer run, a stop,
    /// a recount on main); `then` follows them. The Unicode need is applied
    /// while the session runs the same project, as at DONE.
    private func recountOffMain(unicode: Bool, then: @escaping @MainActor (EngineV3Session) -> Void) {
        countsGeneration &+= 1
        recountOwed = false // (a recount `recountSoon` put off would walk them again on main)
        countsInFlight += 1
        let generation = countsGeneration, problems = problemsGeneration, ref = EngineV3WeakRef(self)
        let diags = diags, diagnostics = diagnostics, mode = errorMode
        Self.countsQueue.async {
            var c = Self.counts(diags: diags, diagnostics: diagnostics, mode: mode)
            if unicode { c.unicodeNeed = Self.unicodeNeed(diags: diags, diagnostics: diagnostics) }
            Self.onMain {
                guard let s = ref.value else { return }
                s.countsInFlight -= 1
                if s.countsGeneration == generation {
                    s.apply(c)
                    then(s)
                }
                if let need = c.unicodeNeed, s.problemsGeneration == problems, let model = s.model { model.engineV3NeedsUnicodeFonts(need) }
            }
        }
    }

    nonisolated static let countsQueue = DispatchQueue(label: "flashtex.engine-v3.counts", qos: .userInitiated)
    /// Bumped whenever the counts are set or reset: an off-main recount made before is not applied.
    @ObservationIgnored private var countsGeneration = 0
    /// DONE recounts on `countsQueue` not yet back (tests: `countsSettled`).
    @ObservationIgnored private var countsInFlight = 0
    /// No DONE's counts are still being made off main.
    var countsSettled: Bool { countsInFlight == 0 }
    /// Warnings counted since the last drain, added to `warningCount` at its
    /// end (`flushEvents`): one observable change per drain, not per DIAG.
    @ObservationIgnored private var pendingWarnings = 0
    /// The status line a DONE set before its counts were made off main, and
    /// how to make it again from them ("recovered" when no error is left).
    @ObservationIgnored private var doneNote: (set: String, note: (Int) -> String)?

    /// Bytes of 1-based `line` in `text`, without its newline (one lookup;
    /// many: `EngineV3LineStarts`).
    static func lineByteRange(_ text: String, line: Int) -> Range<Int>? {
        var n = 1, start = 0, i = 0
        for b in text.utf8 {
            if b == 0x0A {
                if n == line { return start ..< i }
                n += 1; start = i + 1
            }
            i += 1
        }
        return n == line ? start ..< i : nil
    }

    /// No pages (a stop, another project): none of them, nor their glyph
    /// indexes, may answer a lookup.
    private func dropPages() {
        pages = [:]; pageSizes = [:]; stale = []; newText = IndexSet(); sentPages = IndexSet(); toolsShowChange = false; forms = [:]; heldForms = [:]; pdfFallback = [:]; pageCount = 0; fallbackCandidates = []
        if madeNoPages { madeNoPages = false }
        fallbackLoad &+= 1 // a PDF still being read is not this document's
        glyphIndexes.removeAll()
    }

    /// Tests: the pages go as they do for another project in this window (`compile`).
    func dropPagesForTesting() { dropPages() }

    /// Memory pressure (EngineV3MemoryPressure): drops what is cheap to
    /// build again and asks the host to trim. A warning keeps the glyph
    /// indexes of the pages the pane holds (the caret mark's); a critical
    /// event drops them all. Pages and their bitmaps stay.
    func trimMemory(_ level: EngineV3MemoryPressure.Level) {
        pressureEvents &+= 1
        let held: Set<Int> = level == .critical ? [] : Set(view?.heldPageIndexes ?? [])
        glyphIndexes.trim(keeping: held)
        guard hostOffersTrim, let connection else { return }
        do {
            try connection.trim(level: level.rawValue)
            trimsSent &+= 1
        } catch {
            log("TRIM not sent: \(error)") // the reader sees the broken connection and restarts the host
        }
    }

    /// Pages on screen: a complete count is the document's (pages past it
    /// go); an incomplete one (a compile in progress) never hides pages.
    /// More pages than any document has: a page index or count from the
    /// host beyond it is a corrupt message, not a page (every `0 ..< pageCount`
    /// walk on main would otherwise run for billions of steps).
    nonisolated static let maxPages = 100_000

    /// A PAGES `[lo, hi]` range clamped to `0 ..< maxPages`; nil when empty
    /// or malformed.
    nonisolated static func pageRange(_ r: DL3JSON) -> ClosedRange<Int>? {
        guard let a = r.array, a.count == 2, let lo = a[0].int, let hi = a[1].int else { return nil }
        let l = max(lo, 0), h = min(hi, Int64(maxPages - 1))
        return l <= h ? Int(l) ... Int(h) : nil
    }

    private func setCount(_ n: Int, complete: Bool) {
        let n = min(max(n, 0), Self.maxPages) // a negative count would trap every `0 ..< pageCount`
        guard n != pageCount || complete else { return }
        guard complete || n > pageCount else { return }
        if complete, n < pageCount {
            for i in n ..< pageCount { pages[i] = nil; pageSizes[i] = nil; heldForms[i] = nil; stale.remove(i); newText.remove(i); sentPages.remove(i); pdfFallback[i] = nil; fallbackCandidates.remove(i) }
            glyphIndexes.removePages(from: n)
        }
        if n != pageCount { pageCount = n; layoutRevision &+= 1 }
    }

    /// Pages the display list cannot draw exactly render from the compile's PDF.
    /// The PDF (whole: `DL3PDFBytes`) is read and opened off main, `data`
    /// when the caller has read it already; its pages are taken on main if
    /// no later load or page drop came first (`fallbackLoad`), and only for
    /// the pages that are still the ones the load was for (a newer run's
    /// page may arrive while the PDF is read: it never gets the older run's
    /// PDF page, REVIEW-E on #1971). The next
    /// compile may already be rewriting the file in place: bytes that do not
    /// end whole (`DL3Renderer.endsWhole`) are not opened, so a torn read
    /// gives no fallback page rather than a page mixing two runs.
    private func loadFallbacks(pdf: String?, data: Data? = nil) {
        fallbackLoad &+= 1
        // Each page with its identity (its hash) as the load found it.
        let need: [(index: Int, hash: [UInt8])] = fallbackCandidates.sorted().compactMap { i in
            guard let p = pages[i], p.needsPDFFallback(forms: forms(forPage: i)) else { return nil }
            return (i, p.page.hash)
        }
        guard !need.isEmpty, let pdf else { return }
        let token = fallbackLoad
        let ref = EngineV3WeakRef(self)
        Self.readQueue.async {
            let open = { (d: Data) in DL3Renderer.endsWhole(d) ? DL3Renderer.openPDF(data: d) : nil }
            let doc = data.flatMap(open) ?? (try? Data(contentsOf: URL(fileURLWithPath: pdf))).flatMap(open)
            EngineV3Session.onMain {
                guard let self = ref.value, token == self.fallbackLoad, let doc else { return }
                let start = DispatchTime.now().uptimeNanoseconds
                defer { self.lastFallbackLoadMs = Double(DispatchTime.now().uptimeNanoseconds - start) / 1e6 }
                let still = need.compactMap { n -> Int? in
                    guard self.fallbackCandidates.contains(n.index), let p = self.pages[n.index], p.page.hash == n.hash,
                          p.needsPDFFallback(forms: self.forms(forPage: n.index)) else { return nil }
                    return n.index
                }
                guard !still.isEmpty else { return }
                self.pdfFallbackDocument = doc // (a CGPDFPage does not keep its document)
                for i in still { if let p = DL3Renderer.page(of: doc, at: i + 1) { self.pdfFallback[i] = p } } // (with its bytes: drawPDFPage)
                self.view?.fallbacksChanged(still)
            }
        }
    }

    nonisolated static func onMain(_ block: @escaping @MainActor () -> Void) {
        CFRunLoopPerformBlock(CFRunLoopGetMain(), CFRunLoopMode.commonModes.rawValue) { MainActor.assumeIsolated { block() } }
        CFRunLoopWakeUp(CFRunLoopGetMain())
    }
}

/// Where each line of a text starts (UTF-8 bytes), found in one pass: a
/// DONE maps every diagnostic's line to bytes, and `lineByteRange` walked the
/// text from the start for each (100 warnings in a 4 MB book: 200 MB walked
/// on main per DONE).
struct EngineV3LineStarts {
    /// `starts[k]`: the first byte of line k + 1.
    private(set) var starts: [Int] = [0]
    private(set) var byteCount = 0

    init(_ text: String) {
        var copy = text
        var found: [Int] = [0]
        byteCount = copy.withUTF8 { b -> Int in
            guard let base = b.baseAddress else { return 0 }
            var off = 0
            while off < b.count, let hit = memchr(base + off, 0x0A, b.count - off) {
                let at = UnsafeRawPointer(base).distance(to: UnsafeRawPointer(hit))
                found.append(at + 1)
                off = at + 1
            }
            return b.count
        }
        starts = found
    }

    /// The one-based line holding byte `offset` (`EditorDiagnostics.lineNumber(ofByte:in:)`,
    /// without counting); nil out of range.
    func line(ofByte offset: Int) -> Int? {
        guard offset >= 0, offset <= byteCount else { return nil }
        // The number of lines starting at or before `offset`.
        var lo = 0, hi = starts.count
        while lo < hi {
            let mid = (lo + hi) / 2
            if starts[mid] <= offset { lo = mid + 1 } else { hi = mid }
        }
        return lo
    }

    /// `EngineV3Session.lineByteRange(text, line:)`, from the index.
    func range(line: Int) -> Range<Int>? {
        guard line >= 1, line <= starts.count else { return nil }
        let a = starts[line - 1]
        return a ..< (line < starts.count ? starts[line] - 1 : byteCount)
    }
}

/// A project file not open in a tab (#2819): its text as the compile
/// read it, from the project copy, read once per file. Both ways of
/// making Problems rows map through it: the structured one had lost it,
/// so rows of unopened chapters said "no source mapping" again. The rows'
/// line labels read the same texts (`EngineV3ProblemsPipeline.run`), so a
/// file is read once per DONE for both.
final class EngineV3CopyTexts: @unchecked Sendable {
    let roots: [String]
    private var read: [String: String?] = [:]
    init(roots: [String]) { self.roots = roots }
    func text(_ file: String) -> String? {
        if let known = read[file] { return known }
        var text: String?
        if !file.hasPrefix("/"), !file.contains(".."), let root = roots.first {
            let path = root + file
            if let size = (try? FileManager.default.attributesOfItem(atPath: path))?[.size] as? Int, size <= 8 << 20,
               let data = FileManager.default.contents(atPath: path) {
                text = String(data: data, encoding: .utf8)
            }
        }
        read[file] = text
        return text
    }
}

/// One `EngineV3LineStarts` per file, built on first use.
struct EngineV3LineIndexes {
    private var byFile: [String: EngineV3LineStarts] = [:]
    mutating func range(_ file: String, _ text: String, line: Int) -> Range<Int>? {
        if let ix = byFile[file] { return ix.range(line: line) }
        let ix = EngineV3LineStarts(text)
        byFile[file] = ix
        return ix.range(line: line)
    }
}

/// Counts, by thread, the send queue's COMPILE writes and project-copy file
/// writes: the test that they stay off main reads it (a counter bump per send).
final class EngineV3SendThreads: @unchecked Sendable {
    /// `walk`: a project walk (`EngineV3Mirror.sync`), never on main either (#1333).
    enum Kind { case compile, file, walk }
    struct Counts: Equatable { var compileOnMain = 0, compileOffMain = 0, fileOnMain = 0, fileOffMain = 0, walkOnMain = 0, walkOffMain = 0 }
    private let lock = NSLock()
    private var counts = Counts()
    func note(_ kind: Kind) {
        let main = Thread.isMainThread
        lock.lock(); defer { lock.unlock() }
        switch (kind, main) {
        case (.compile, true): counts.compileOnMain += 1
        case (.compile, false): counts.compileOffMain += 1
        case (.file, true): counts.fileOnMain += 1
        case (.file, false): counts.fileOffMain += 1
        case (.walk, true): counts.walkOnMain += 1
        case (.walk, false): counts.walkOffMain += 1
        }
    }
    var current: Counts { lock.lock(); defer { lock.unlock() }; return counts }
    func reset() { lock.lock(); counts = Counts(); lock.unlock() }
}

/// A weak reference that may cross threads (it is only dereferenced on main).
final class EngineV3WeakRef: @unchecked Sendable {
    weak var value: EngineV3Session?
    init(_ v: EngineV3Session) { value = v }
}

/// How the reader thread's events reach the main thread (APP-EDITOR-INSTANT,
/// docs/evidence/editor-instant-2026-10-06). Any thread posts; main drains.
///
/// Each event used to be its own main-thread block, and Core Foundation runs
/// every block queued when it gets to them: a cold compile's thousand PAGEs
/// (each laying out every page) held the main thread, and the keys typed
/// meanwhile, for as long as the backlog took. Now the events queue here and
/// main applies them in drains: a drain stops after `budgetNs` of work and
/// the rest waits for the next one; while events keep coming, drains are at
/// least a frame (`frameNs`) apart, so a key never waits behind more than
/// one budget of preview work, and the SwiftUI and layout work an event
/// causes is done once per drain (`EngineV3Session.flushEvents`). A drain
/// after a quiet spell starts at once (a keystroke's compile is not delayed;
/// its page is installed on the reader thread anyway).
/// `FLASHTEX_V3_COALESCE=0`: every event in its own block, as before (A/B).
final class EngineV3Delivery: @unchecked Sendable {
    let ref: EngineV3WeakRef
    let coalesce: Bool
    /// Main-thread time one drain may spend before it yields (`FLASHTEX_V3_DRAIN_MS`, default 3).
    let budgetNs: UInt64
    /// Drains while events keep coming are at least this far apart (a 120 Hz frame).
    let frameNs: UInt64 = 8_333_333
    private let lock = NSLock()
    private var queue: [(EngineV3Reader.Output, DL3Connection?)?] = []
    private var head = 0
    private var scheduled = false
    private var lastDrainNs: UInt64 = 0
    /// Drains run, and those that yielded with events left (tests, evidence).
    private(set) var drains = 0
    private(set) var yielded = 0

    init(_ ref: EngineV3WeakRef) {
        self.ref = ref
        let env = ProcessInfo.processInfo.environment
        coalesce = env["FLASHTEX_V3_COALESCE"] != "0"
        budgetNs = UInt64((env["FLASHTEX_V3_DRAIN_MS"].flatMap(Double.init) ?? 3) * 1e6)
    }

    /// One decoded event from connection `c` (nil: a test's feed), applied on main.
    func post(_ out: EngineV3Reader.Output, connection c: DL3Connection?) {
        guard coalesce else {
            let ref = self.ref
            EngineV3Session.onMain {
                guard let s = ref.value else { return }
                s.applyQueued(out, connection: c)
                s.flushEvents()
            }
            return
        }
        lock.lock()
        queue.append((out, c))
        let schedule = !scheduled
        scheduled = true
        let last = lastDrainNs
        lock.unlock()
        // The caret's page, drawn off main and left for main to install with
        // its caret mark (`EngineV3Raster.committedNs` nil), is the page the
        // person typing waits for: drained at once, not a frame after the
        // drain its compile's earlier events started (8 ms of each key's way
        // to the screen on infdesc-x2's late page).
        if Self.waitsForMain(out) { EngineV3Session.onMain { self.drain() }; return }
        if schedule { scheduleDrain(after: last) }
    }

    /// A page drawn off main whose install main does.
    static func waitsForMain(_ out: EngineV3Reader.Output) -> Bool {
        if case .page(_, _, _, let image?) = out { return image.committedNs == nil }
        return false
    }

    /// At once after a quiet frame, else a frame after the last drain began.
    private func scheduleDrain(after last: UInt64) {
        let now = MonotonicClock.nowNs()
        let due = last &+ frameNs
        if last == 0 || now >= due {
            EngineV3Session.onMain { self.drain() }
        } else {
            DispatchQueue.main.asyncAfter(deadline: .now() + .nanoseconds(Int(due &- now))) {
                MainActor.assumeIsolated { self.drain() }
            }
        }
    }

    @MainActor
    private func drain() {
        let t0 = MonotonicClock.nowNs()
        let probe = MainThreadProbe.begin()
        lock.lock(); lastDrainNs = t0; lock.unlock()
        let session = ref.value
        var more = false
        while true {
            lock.lock()
            guard head < queue.count else {
                queue.removeAll(keepingCapacity: true); head = 0; scheduled = false
                lock.unlock()
                break
            }
            let item = queue[head]
            queue[head] = nil // its page is released when applied
            head += 1
            lock.unlock()
            if let item { session?.applyQueued(item.0, connection: item.1) }
            if MonotonicClock.nowNs() &- t0 >= budgetNs {
                lock.lock()
                more = head < queue.count
                if !more { queue.removeAll(keepingCapacity: true); head = 0; scheduled = false }
                else if head >= 4096 { queue.removeFirst(head); head = 0 } // a backlog that never empties stays bounded
                lock.unlock()
                break
            }
        }
        session?.flushEvents()
        drains &+= 1
        if more { yielded &+= 1 }
        MainThreadProbe.end("v3.drain", probe)
        if more { scheduleDrain(after: t0) }
    }
}

/// Which pages the reader thread may rasterise as they arrive: the ones on
/// screen, at the scale on screen. Written on main, read on the reader thread.
final class EngineV3RasterPlan: @unchecked Sendable {
    private let lock = NSLock()
    private var targets: [Int: EngineV3LayerTarget] = [:]
    private var pixelsPerPoint: Double = 0
    private var smooth = false
    private var appearanceValue: DL3Appearance = .light
    private var caretPagesValue: Set<Int> = []

    /// The pages whose new bitmap the reader thread leaves to main, which
    /// installs it in the same transaction as the caret mark worked out
    /// from it (EngineV3CaretMark.swift): the mark's page and the next one.
    /// Empty when the caret's line is not highlighted.
    func setCaretPages(_ pages: Set<Int>) { lock.lock(); caretPagesValue = pages; lock.unlock() }

    func defersInstall(_ i: Int) -> Bool { lock.lock(); defer { lock.unlock() }; return caretPagesValue.contains(i) }

    func set(targets: [Int: EngineV3LayerTarget], pixelsPerPoint: Double, appearance: DL3Appearance) {
        lock.lock(); self.targets = targets; self.pixelsPerPoint = pixelsPerPoint; appearanceValue = appearance; lock.unlock()
    }

    var appearance: DL3Appearance { lock.lock(); defer { lock.unlock() }; return appearanceValue }

    /// Settings > "Smooth fonts in preview" (`EngineV3Session.smoothFonts`).
    var smoothFonts: Bool {
        get { lock.lock(); defer { lock.unlock() }; return smooth }
        set { lock.lock(); smooth = newValue; lock.unlock() }
    }

    /// Where, at which scale and with which font smoothing to draw page `i`
    /// now, or nil when it is not near the screen.
    func target(for i: Int) -> (EngineV3LayerTarget, Double, smoothFonts: Bool)? {
        lock.lock(); defer { lock.unlock() }
        guard pixelsPerPoint > 0, let t = targets[i] else { return nil }
        return (t, pixelsPerPoint, smooth)
    }
}

/// A bitmap the reader thread drew, with the scale and content it was drawn for.
struct EngineV3Raster: @unchecked Sendable {
    /// Layer contents: an IOSurface (zero-copy commit) or a CGImage.
    var image: AnyObject
    /// The install ticket taken before drawing; when installed on the reader
    /// thread, when that began and when it was committed.
    var ticket: UInt64
    var installNs: UInt64
    var committedNs: UInt64?
    var pixelsPerPoint: Double
    var hash: [UInt8]
    /// The font-smoothing setting it was drawn with; `pageArrived` redraws
    /// a raster whose setting no longer matches the session's.
    var smoothFonts: Bool = false
    /// A caret page's glyph index, built here for main (which installs the
    /// bitmap with the caret mark worked out from it).
    var glyphIndex: DL3SourceIndex? = nil
}

/// Reader-thread state: resource bindings of the connection, the forms, and
/// the compile each frame belongs to. Pages are prepared here, off the main
/// thread, and a page on screen is rasterised here too, so it reaches the
/// main thread ready to install (one hop instead of three).
final class EngineV3Reader: @unchecked Sendable {
    enum Output {
        case started(DL3JSON)
        case page(DL3PreparedPage, compileID: Int, timing: EngineV3Latency.PageTiming, image: EngineV3Raster?)
        case form(DL3PreparedPage)
        case pages(DL3JSON)
        case diagnostic(DL3JSON)
        case diag(DL3Diag)
        case sources(DL3Sources)
        /// `span-shift-v1` (§5.3.1): the spans of a file's later lines moved.
        case spanShift(DL3SpanShifts)
        case done(DL3JSON, compileID: Int)
        /// An IMAGE's `file` (absolute, in the project copy): the run read it.
        case imageFile(String)
        case exportDone(DL3JSON)
        case tool(DL3JSON)
        /// `progress-v1`: the host is typesetting (a pass started, pages shipped).
        case progress(DL3JSON)
        /// An ERROR naming the export after its STARTED (its DONE follows).
        case exportError(DL3JSON)
        case error(DL3JSON)
    }
    private var bindings = DL3Bindings()
    /// The forms a page rasterised here draws with: the connection's, until
    /// a `STARTED` with `keep: false` restarts the ids (as the bindings).
    /// Reader thread only: readable for tests, never from main.
    private(set) var forms: [UInt32: DL3PreparedPage] = [:]
    private let cache: DL3ResourceCache
    private let plan: EngineV3RasterPlan
    private var compileID = 0
    /// Between an export's STARTED and its DONE every frame is the export
    /// child's (the session sends nothing else meanwhile): its resource ids
    /// are its own, so none of it may touch the preview's bindings or pages.
    private var exportID: Int?

    init(cache: DL3ResourceCache, plan: EngineV3RasterPlan) { self.cache = cache; self.plan = plan }

    func handle(_ ev: DL3Event, timing t: DL3Connection.Timing) -> Output? {
        if let id = exportID {
            switch ev {
            case .done(let j) where Int(j["id"]?.int ?? -1) == id:
                exportID = nil
                return .exportDone(j)
            case .error(let j) where Int(j["id"]?.int ?? -1) == id: return .exportError(j) // still the export's until its DONE
            case .error(let j): return .error(j)
            default: return nil
            }
        }
        switch ev {
        case .started(let j) where j["mode"]?.string == "export":
            exportID = Int(j["id"]?.int ?? -1)
            return nil
        case .started(let j):
            compileID = Int(j["id"]?.int ?? 0)
            // Form ids restart with the resource ids: a new run's page that
            // arrives before its FORM must not be rasterised with the old
            // run's form under the reused id (the session holds the old forms
            // for the pages kept on screen; nothing here draws those).
            if j["keep"]?.bool == false { bindings.reset(); forms = [:] }
            return .started(j)
        case .font(let f): bindings.bind(font: f, cache: cache); return nil
        case .image(let j):
            bindings.bind(image: j, cache: cache)
            return j["file"]?.string.map { .imageFile($0) }
        case .page(let p):
            var timing = EngineV3Latency.PageTiming(readNs: t.readNs, decodedNs: t.decodedNs)
            let prepared = bindings.prepare(p)
            timing.preparedNs = DispatchTime.now().uptimeNanoseconds
            var image: EngineV3Raster?
            if let (target, ppp, smooth) = plan.target(for: Int(p.index)), !prepared.needsPDFFallback(forms: forms) {
                // The caret's page: main installs it, with the caret mark in the same commit.
                let deferred = plan.defersInstall(Int(p.index))
                let ticket = EngineV3LayerTarget.ticket()
                timing.raster0Ns = DispatchTime.now().uptimeNanoseconds
                let look = plan.appearance
                if let img = DL3Renderer.rasterizeToSurface(prepared, forms: forms, scale: ppp, appearance: look, smoothFonts: smooth) {
                    timing.raster1Ns = DispatchTime.now().uptimeNanoseconds
                    // On screen now, from this thread: the main thread only records
                    // it. Except the caret's page, whose glyph index is built
                    // here instead (`pageArrived` installs it with the mark).
                    let committed = deferred ? nil : target.install(img, ticket: ticket)
                    image = EngineV3Raster(image: img, ticket: ticket, installNs: timing.raster1Ns, committedNs: committed,
                                           pixelsPerPoint: ppp, hash: EngineV3PagesView.contentKey(p.shownHash, look, smoothFonts: smooth),
                                           smoothFonts: smooth, glyphIndex: deferred ? DL3SourceIndex(prepared) : nil)
                } else {
                    timing.raster1Ns = DispatchTime.now().uptimeNanoseconds
                }
            }
            return .page(prepared, compileID: compileID, timing: timing, image: image)
        case .form(let p):
            let f = bindings.prepare(p)
            forms[p.index] = f
            return .form(f)
        case .pages(let j): return .pages(j)
        case .diagnostic(let j): return .diagnostic(j)
        case .tool(let j): return .tool(j)
        case .diag(let d): return .diag(d)
        case .done(let j): return .done(j, compileID: Int(j["id"]?.int ?? Int64(compileID)))
        case .error(let j): return .error(j)
        case .sources(let s): return .sources(s)
        case .spanShift(let s): return .spanShift(s)
        case .progress(let j): return .progress(j)
        case .hello, .other: return nil
        }
    }
}

/// Byte splices between what the host holds and the editor's text.
enum EngineV3Edits {
    struct Splice: Equatable { var offset: Int; var delete: Int; var insertRange: Range<Int> }

    /// UTF-8 length of `range` of `s` (Core Foundation's converter, no copy).
    static func utf8Count(_ s: NSString, _ range: NSRange) -> Int {
        guard range.length > 0 else { return 0 }
        var at = range.location, total = 0
        while at < NSMaxRange(range) {
            var used: CFIndex = 0
            at += CFStringGetBytes(s as CFString, CFRange(location: at, length: NSMaxRange(range) - at),
                                   CFStringBuiltInEncodings.UTF8.rawValue, 0, false, nil, 0, &used)
            total += used
            // It stops at half a surrogate pair, which becomes U+FFFD in the text sent.
            if at < NSMaxRange(range) { at += 1; total += 3 }
        }
        return total
    }

    /// Where the fast path last measured a document (lane LIVE-30MS): points
    /// of the text as it was after the last edit, each a UTF-16 offset and
    /// the UTF-8 bytes before it. A keystroke then counts only the text
    /// between the nearest point and the edit, not the whole document (a
    /// backspace counted every byte after it: 10 ms in a 4 MB file). Each
    /// edit leaves two points (256 units before it, and its end) and keeps
    /// the earlier ones outside it, shifted, so edits that alternate between
    /// two places (a linked `\begin`/`\end` rename writes both names on every
    /// key) find a point near each. Valid while every change to the text
    /// goes through `fastSplice` (the session drops them otherwise) and for
    /// the byte length the host holds (`bytes`).
    struct Anchors: Equatable {
        struct Point: Equatable { var u16: Int; var u8: Int }
        var length16: Int
        var bytes: Int
        /// Most recent first; on character boundaries.
        var points: [Point]
        static let capacity = 6
    }

    /// UTF-16 units `utf8Count` read (tests: bounded work per keystroke).
    nonisolated(unsafe) private(set) static var unitsCounted = 0

    /// The fast path's splice: the byte offset of the edit, the bytes it
    /// deleted, the text's byte length after it, and new anchors, from the
    /// storage's new text, its edited range (new UTF-16 positions) and
    /// change in length, and the byte length before (`base`). `anchors`
    /// from the previous edit spare counting the text far from the edit; a
    /// stale or unusable one is counted from the ends (the old way).
    /// `deletedBytes(prefix, units)`, when the caller holds the old text,
    /// gives the UTF-8 length of the `units` UTF-16 units the edit replaced,
    /// which start at byte `prefix` (nil: count the text after the edit).
    static func fastSplice(text: NSString, edited r: NSRange, delta: Int, base: Int, anchors: Anchors?,
                           deletedBytes: ((_ prefix: Int, _ units: Int) -> Int?)? = nil)
        -> (prefix: Int, delete: Int, total: Int, anchors: Anchors) {
        let length = text.length, oldLength = length - delta
        let points = anchors.flatMap { $0.length16 == oldLength && $0.bytes == base ? $0.points : nil } ?? []
        let replaced = r.length - delta // UTF-16 units the edit removed
        let oldEnd = r.location + replaced
        func count(_ from: Int, _ to: Int) -> Int {
            guard to > from else { return 0 }
            unitsCounted &+= to - from
            return utf8Count(text, NSRange(location: from, length: to - from))
        }
        // Before the edit the text is the old one: from the nearest point at
        // or before the edit, else from 0.
        var before = Anchors.Point(u16: 0, u8: 0)
        for p in points where p.u16 <= r.location && p.u16 > before.u16 { before = p }
        let prefix = before.u8 + count(before.u16, r.location)
        let insertBytes = count(r.location, NSMaxRange(r))
        let delete: Int
        if replaced == 0 {
            delete = 0
        } else if let d = deletedBytes?(prefix, replaced), d >= 0, prefix + d <= base {
            delete = d
        } else {
            // The bytes after the edit, from the nearest point at or after its
            // old end (in the new text it sits `delta` further), else the end.
            var after = Anchors.Point(u16: oldLength, u8: base)
            for p in points where p.u16 >= oldEnd && p.u16 < after.u16 { after = p }
            let suffix = (base - after.u8) + count(NSMaxRange(r), after.u16 + delta)
            delete = base - prefix - suffix
        }
        let total = base - delete + insertBytes
        // New points: up to 256 units before the edit (a few backspaces stay
        // after it), on a character boundary (never inside a surrogate pair),
        // and the edit's end; then the earlier ones outside the edit.
        var p = max(0, r.location - 256)
        if p > 0 { p = text.rangeOfComposedCharacterSequence(at: p).location }
        var next = [Anchors.Point(u16: p, u8: prefix - count(p, r.location)),
                    Anchors.Point(u16: NSMaxRange(r), u8: prefix + insertBytes)]
        for q in points {
            let moved: Anchors.Point
            if q.u16 <= r.location { moved = q } else if q.u16 >= oldEnd { moved = .init(u16: q.u16 + delta, u8: q.u8 + total - base) } else { continue }
            if next.count < Anchors.capacity, !next.contains(where: { $0.u16 == moved.u16 }) { next.append(moved) }
        }
        return (prefix, delete, total, Anchors(length16: length, bytes: total, points: next))
    }

    /// The shortest single splice turning `old` into `new` (common prefix
    /// and suffix; never splitting a UTF-8 sequence, so `insert` is text).
    static func splice(old: [UInt8], new: [UInt8]) -> Splice {
        old.withUnsafeBufferPointer { a in new.withUnsafeBufferPointer { b in splice(old: a, new: b) } }
    }

    static func splice(old a: UnsafeBufferPointer<UInt8>, new b: UnsafeBufferPointer<UInt8>) -> Splice {
        var p = 0
        let n = min(a.count, b.count)
        // Word-at-a-time prefix scan, then bytes.
        if let pa = a.baseAddress, let pb = b.baseAddress {
            while p + 8 <= n, UnsafeRawPointer(pa + p).loadUnaligned(as: UInt64.self) == UnsafeRawPointer(pb + p).loadUnaligned(as: UInt64.self) { p += 8 }
        }
        while p < n, a[p] == b[p] { p += 1 }
        while p > 0, p < b.count, b[p] & 0xC0 == 0x80 { p -= 1 } // back to a character boundary
        var s = 0
        let m = n - p
        if let pa = a.baseAddress, let pb = b.baseAddress {
            while s + 8 <= m, UnsafeRawPointer(pa + a.count - s - 8).loadUnaligned(as: UInt64.self) == UnsafeRawPointer(pb + b.count - s - 8).loadUnaligned(as: UInt64.self) { s += 8 }
        }
        while s < m, a[a.count - 1 - s] == b[b.count - 1 - s] { s += 1 }
        while s > 0, b.count - s < b.count, b[b.count - s] & 0xC0 == 0x80 { s -= 1 }
        return Splice(offset: p, delete: a.count - s - p, insertRange: p ..< b.count - s)
    }
}

/// The host's copy of the project: the user's files are never written. Text
/// the editor holds is sent as `buffers`/`edits` (the host writes it here);
/// every other file of the project is linked in (read-only use: images,
/// bibliographies, included files the editor has not opened). An untitled
/// document gets an empty directory.
final class EngineV3Mirror: @unchecked Sendable { // only `let`s; its walks touch the filesystem only (idempotent links)
    let source: URL?
    let base: URL
    let root: URL
    let output: URL
    /// The copy is the project's last one, taken over (`takeOver`).
    let takenOver: Bool
    /// Taken over with `settleLater`: `settleTakeOver` is still to run.
    private let unsettled: Bool

    /// The copy of `source` owned by THIS app instance, with an `owner` file
    /// ("pid start-sec start-usec"). Another running instance (the same
    /// project open twice, a second app, a bench) has its own copy; nothing
    /// here ever removes a copy whose owner still runs.
    /// `session`: the owning session's number in this process (two windows
    /// with the same project get two copies, as two hosts compile them).
    ///
    /// The copy is the project's last copy when its instance has exited
    /// (`takeOver`), else a new one, `projects/<hash of the project
    /// path>-<pid>-<session>`. Taking the last copy over keeps its output
    /// (`.aux`, `.toc`, `.ind`), as a pdflatex user's next run starts from
    /// the last run's files, and its paths, which the host's persisted S₀
    /// is keyed by: reopening a document compiles once from S₀, not from
    /// the format once per `.aux` pass from nothing (for a book, three
    /// passes that each re-typeset every page).
    ///
    /// `settleLater`: only the claim happens here (a rename and a few small
    /// reads: the session makes its copy on the main thread); whether the
    /// taken copy's output is whole (a walk of its output folder) and its
    /// emptying when not are left to `settleTakeOver`, which the caller runs
    /// once, before anything reads the copy (the session: first on the walk
    /// queue, ahead of the project's walk and so of its first compile).
    init(source: URL?, session: Int = 0, settleLater: Bool = false) {
        self.source = source
        let key = Self.key(source)
        let taken = source == nil ? nil : Self.takeOver(key: key, source: source, settle: !settleLater)
        takenOver = taken != nil
        unsettled = settleLater && taken != nil
        base = taken
            ?? EngineV3.cacheDirectory.appendingPathComponent("projects/\(key)-\(getpid())-\(session)", isDirectory: true)
        root = base.appendingPathComponent("src", isDirectory: true)
        output = base.appendingPathComponent("out", isDirectory: true)
        ensure()
    }

    // MARK: whether a copy's output is whole

    /// The stamp of a copy whose last compile ended (`markComplete`): when,
    /// which project folder it was (inode and creation date: a new project
    /// at the same path is another), and every file the run wrote in the
    /// output folder with its size and modification time. A run stopped
    /// midway (a crash, a kill) leaves files that differ from it.
    static let stampName = "complete"

    /// Files the external tools write after a compile (`TOOL`), and the PDF
    /// and log: not what a later run reads as its own earlier output.
    static let notRunInputs: Set<String> = ["ind", "ilg", "bbl", "blg", "pdf", "log", "synctex", "gz"]

    /// The output folder's files a run reads back (by relative path): size
    /// and modification time. Symbolic links are not followed.
    static func outputListing(_ out: URL) -> [String: [Double]] {
        let fm = FileManager.default
        var r: [String: [Double]] = [:]
        guard let e = fm.enumerator(at: out, includingPropertiesForKeys: [.isRegularFileKey, .isSymbolicLinkKey, .fileSizeKey, .contentModificationDateKey], options: []) else { return r }
        let prefix = out.standardizedFileURL.path + "/"
        for case let u as URL in e {
            guard let v = try? u.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey, .fileSizeKey, .contentModificationDateKey]) else { continue }
            if v.isSymbolicLink == true {
                e.skipDescendants()
                continue
            }
            guard v.isRegularFile == true, !notRunInputs.contains(u.pathExtension.lowercased()) else { continue }
            let rel = u.standardizedFileURL.path.hasPrefix(prefix) ? String(u.standardizedFileURL.path.dropFirst(prefix.count)) : u.lastPathComponent
            r[rel] = [Double(v.fileSize ?? -1), v.contentModificationDate?.timeIntervalSince1970 ?? 0]
        }
        return r
    }

    /// The project folder's identity: inode and creation date.
    static func sourceIdentity(_ source: URL?) -> [Double] {
        guard let source, let a = try? FileManager.default.attributesOfItem(atPath: source.path) else { return [] }
        return [Double((a[.systemFileNumber] as? NSNumber)?.uint64Value ?? 0), (a[.creationDate] as? Date)?.timeIntervalSince1970 ?? 0]
    }

    /// A compile ended: stamp what the output folder holds (written whole,
    /// then renamed into place).
    func markComplete() { Self.markComplete(base: base, source: source) }

    static func markComplete(base: URL, source: URL?) {
        let stamp: [String: Any] = [
            "time": Date().timeIntervalSince1970,
            "source": sourceIdentity(source),
            "files": outputListing(base.appendingPathComponent("out", isDirectory: true)),
        ]
        guard let d = try? JSONSerialization.data(withJSONObject: stamp) else { return }
        let tmp = base.appendingPathComponent("\(stampName).tmp-\(getpid())")
        let dst = base.appendingPathComponent(stampName)
        guard (try? d.write(to: tmp)) != nil else { return }
        if rename(tmp.path, dst.path) != 0 { try? FileManager.default.removeItem(at: tmp) }
    }

    static func readStamp(_ base: URL) -> [String: Any]? {
        guard let d = try? Data(contentsOf: base.appendingPathComponent(stampName)),
              let j = try? JSONSerialization.jsonObject(with: d) as? [String: Any] else { return nil }
        return j
    }

    /// Whether `base`'s output folder is as its last compile left it, for
    /// the project folder `source`: else its next copy starts it empty.
    static func outputIsWhole(_ base: URL, source: URL?) -> Bool {
        guard let st = readStamp(base),
              let src = st["source"] as? [Double], src == sourceIdentity(source), !src.isEmpty,
              let files = st["files"] as? [String: [Double]] else { return false }
        let now = outputListing(base.appendingPathComponent("out", isDirectory: true))
        guard Set(now.keys) == Set(files.keys) else { return false }
        for (k, v) in files {
            guard let n = now[k], n.count == 2, v.count == 2, n[0] == v[0], abs(n[1] - v[1]) < 0.001 else { return false }
        }
        return true
    }

    /// The project's key in `projects/`: a hash of its path.
    static func key(_ source: URL?) -> String {
        SHA256.hash(data: Data((source?.path ?? "untitled").utf8)).prefix(8).map { String(format: "%02x", $0) }.joined()
    }

    /// The copies of exited instances, by project key (the newest first):
    /// directories `<key>-...` whose owner file names an instance that has
    /// exited (not this one), or that a running instance released
    /// (`release`: its window closed and its host exited), this one too.
    /// `key`: only that project's (the others' owner files and stamps are not read).
    static func exitedCopies(key: String? = nil) -> [String: [(url: URL, owner: String, modified: Date)]] {
        let dir = EngineV3.cacheDirectory.appendingPathComponent("projects", isDirectory: true)
        let fm = FileManager.default
        var r: [String: [(url: URL, owner: String, modified: Date)]] = [:]
        for name in (try? fm.contentsOfDirectory(atPath: dir.path)) ?? [] {
            if let key, !name.hasPrefix(key + "-") { continue }
            let base = dir.appendingPathComponent(name)
            guard let owner = try? String(contentsOf: base.appendingPathComponent("owner"), encoding: .utf8),
                  owner != EngineV3.instanceOwner, owner.hasSuffix(releasedSuffix) || !EngineV3.ownerAlive(owner) else { continue }
            // (not a symbolic link: nothing here is followed out of the cache)
            if (try? fm.attributesOfItem(atPath: base.path))?[.type] as? FileAttributeType == .typeSymbolicLink { continue }
            // the last compile's stamp, else when the owner last wrote its file
            let modified = (readStamp(base)?["time"] as? Double).map { Date(timeIntervalSince1970: $0) }
                ?? ((try? fm.attributesOfItem(atPath: base.appendingPathComponent("owner").path))?[.modificationDate] as? Date)
                ?? .distantPast
            r[String(name.split(separator: "-").first ?? ""), default: []].append((base, owner, modified))
        }
        for k in r.keys { r[k]!.sort { $0.modified > $1.modified } }
        return r
    }

    /// Claim an exited instance's copy for this one: the owner file is
    /// renamed away (one rename succeeds, whoever else tries), checked to
    /// still name the exited `owner`, and written anew. `false`: another
    /// instance claimed it first (or something else changed it).
    ///
    /// In this process, claims are made one at a time (`claimLock`): the
    /// cleanup (`removeAbandoned`, off the main thread) and a session taking
    /// a copy over (on main) never both rename one owner file, so a copy is
    /// either taken over or removed, and a copy taken over is never removed.
    static func claim(_ base: URL, from owner: String) -> Bool {
        claimLock.lock(); defer { claimLock.unlock() }
        let fm = FileManager.default
        let file = base.appendingPathComponent("owner")
        let held = base.appendingPathComponent("owner.claim-\(getpid())-\(UUID().uuidString)")
        guard (try? fm.moveItem(at: file, to: held)) != nil else { return false }
        guard (try? String(contentsOf: held, encoding: .utf8)) == owner else {
            try? fm.moveItem(at: held, to: file) // a live instance's: put it back
            return false
        }
        try? Data(EngineV3.instanceOwner.utf8).write(to: file)
        try? fm.removeItem(at: held)
        return true
    }

    /// The newest copy of the project `key` whose instance has exited,
    /// claimed for this instance (`claim`), if there is one. Its output is
    /// kept only if it is whole for this project folder (`outputIsWhole`).
    /// `settle` false: that check is left to `settleTakeOver`.
    static func takeOver(key: String, source: URL?, settle: Bool = true) -> URL? {
        for c in exitedCopies(key: key)[key] ?? [] where claim(c.url, from: c.owner) {
            if settle { settleTakenOver(c.url, source: source) }
            return c.url
        }
        return nil
    }

    static let claimLock = NSLock()

    /// A copy just taken over: its output stays only if it is whole (else
    /// it is emptied), and its stamp goes (the next compile stamps it).
    static func settleTakenOver(_ base: URL, source: URL?) {
        if !outputIsWhole(base, source: source) {
            let fm = FileManager.default
            let out = base.appendingPathComponent("out", isDirectory: true)
            for name in (try? fm.contentsOfDirectory(atPath: out.path)) ?? [] { try? fm.removeItem(at: out.appendingPathComponent(name)) }
        }
        try? FileManager.default.removeItem(at: base.appendingPathComponent(stampName))
    }

    /// What `init(settleLater: true)` left of the take-over; once, before
    /// anything reads the copy. Nothing for a copy not taken over so.
    func settleTakeOver() {
        guard unsettled else { return }
        Self.settleTakenOver(base, source: source)
    }

    /// What `release` appends to the owner: the instance is done with the copy.
    static let releasedSuffix = " released"

    /// This instance is done with the copy: its window closed and its host
    /// has exited, so nothing writes it any more. The owner file says so,
    /// and the next session of the project, in this instance or another,
    /// takes it over (`takeOver`) as it takes over an exited instance's:
    /// its `.aux` and its paths, and with them the host's persisted S₀, so
    /// reopening the project compiles warm. Only a copy this instance owns.
    func release() {
        let file = base.appendingPathComponent("owner")
        guard (try? String(contentsOf: file, encoding: .utf8)) == EngineV3.instanceOwner else { return }
        let tmp = base.appendingPathComponent("owner.release-\(getpid())")
        guard (try? Data((EngineV3.instanceOwner + Self.releasedSuffix).utf8).write(to: tmp)) != nil else { return }
        if rename(tmp.path, file.path) != 0 { try? FileManager.default.removeItem(at: tmp) }
    }

    /// Whether the copy is still there (something outside may remove it).
    var exists: Bool { FileManager.default.fileExists(atPath: root.path) && FileManager.default.fileExists(atPath: output.path) }

    /// (Re)creates the directories and the owner file.
    func ensure() {
        try? FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        try? FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
        try? Data(EngineV3.instanceOwner.utf8).write(to: base.appendingPathComponent("owner"))
    }

    /// Removes project copies whose owner instance has exited, but the
    /// newest of each project's, which its next copy takes over (`init`),
    /// until it is `keptCopyDays` old. Copies without an owner file (made
    /// by an older build that may still be running) and copies of running
    /// instances are left alone. Each copy is claimed before it is removed
    /// (`claim`), so a copy another instance (or a session of this one)
    /// takes over at the same moment stays. It may remove many files: the
    /// session runs it on `EngineV3Session.cleanupQueue`, never on main.
    static func removeAbandoned(log: (String) -> Void) {
        let old = Date().addingTimeInterval(-Double(keptCopyDays) * 86_400)
        var kept: [(url: URL, owner: String, modified: Date)] = []
        func remove(_ c: (url: URL, owner: String, modified: Date)) {
            guard claim(c.url, from: c.owner) else { return }
            try? FileManager.default.removeItem(at: c.url)
            log("removed the project copy \(c.url.lastPathComponent) of exited instance \(c.owner)")
        }
        for (key, copies) in exitedCopies() {
            // (a project key is 16 hex digits; other names are not kept)
            let keep = key.count == 16 && key.allSatisfy(\.isHexDigit)
            for (i, c) in copies.enumerated() {
                if keep && i == 0 && c.modified > old { kept.append(c) } else { remove(c) }
            }
        }
        // the kept copies within their budget, the most recent first
        var total = 0
        for c in kept.sorted(by: { $0.modified > $1.modified }) {
            total += Self.bytes(of: c.url)
            if total > keptCopyBytes { remove(c) }
        }
    }

    /// The most the kept copies of exited instances may hold together.
    static let keptCopyBytes = 256 << 20

    /// The bytes of the regular files under `dir` (symbolic links not followed).
    static func bytes(of dir: URL) -> Int {
        guard let e = FileManager.default.enumerator(at: dir, includingPropertiesForKeys: [.isRegularFileKey, .fileSizeKey], options: []) else { return 0 }
        var n = 0
        for case let u as URL in e {
            if let v = try? u.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]), v.isRegularFile == true { n += v.fileSize ?? 0 }
        }
        return n
    }

    /// How long a project's last copy waits for the project to be opened again.
    static let keptCopyDays = 30

    /// Empties this instance's copy (another project or file now uses it,
    /// or a reopen took it over) of everything the next `sync` would not
    /// make again: what is left is exactly what emptying it and walking
    /// again would leave, without relinking the whole project (#1333: a
    /// reopen of a 2,300-file project spent ~80 ms removing its links and
    /// ~100 ms more making them again). Kept: the folders the project
    /// still has, and each link `sync` made to a project file that is
    /// still there (a link reads the file as it is now, so nothing changed
    /// needs relinking). Removed: links to files gone, links made by
    /// `linkTexInputs` (it makes them again), files the host wrote (the
    /// editor's text of the last session: every document is sent again),
    /// hidden entries but `packagesDirectory` (`materializePackages`
    /// rewrites what changed in it). A walk past `EngineV3Snapshot.maxEntries`
    /// does not link everything: `sync` then empties the copy and walks
    /// again (`pruned`), as it links only the first entries it sees.
    /// `keepingOutput`: the output folder of a copy just taken over stays
    /// (its `.aux` is the next run's input).
    func clear(keepingOutput: Bool = false) {
        texInputLock.lock(); texInputNames = []; texInputLock.unlock()
        let fm = FileManager.default
        if !keepingOutput {
            for name in (try? fm.contentsOfDirectory(atPath: output.path)) ?? [] { try? fm.removeItem(at: output.appendingPathComponent(name)) }
        }
        prune(root, source: source.map { $0.standardizedFileURL.path + "/" }, rel: "")
        texInputLock.lock(); pruned = true; texInputLock.unlock()
        ensure()
    }

    /// The copy was emptied by `clear` keeping links: a `sync` that stops
    /// linking at its bound empties it whole and walks again. (Under `texInputLock`.)
    private var pruned = false

    /// Removes under `dir` (the copy's folder for the project-relative
    /// folder `rel`, "" for the root) what `clear` does not keep.
    /// `source`: the project folder's path with a trailing "/", nil when
    /// there is none (an untitled document: everything goes).
    private func prune(_ dir: URL, source: String?, rel: String) {
        let fm = FileManager.default
        for name in (try? fm.contentsOfDirectory(atPath: dir.path)) ?? [] {
            let url = dir.appendingPathComponent(name)
            if rel.isEmpty, url.lastPathComponent == packagesDirectory.lastPathComponent { continue }
            let path = rel + name
            var keep = false
            var st = stat(), sst = stat()
            if let source, !name.hasPrefix("."), lstat(url.path, &st) == 0 {
                let srcPath = source + path
                switch st.st_mode & S_IFMT {
                case S_IFDIR:
                    // A folder the project still has (not a package, whose
                    // insides the walk skips): its entries are pruned in turn.
                    if lstat(srcPath, &sst) == 0, sst.st_mode & S_IFMT == S_IFDIR,
                       (try? URL(fileURLWithPath: srcPath).resourceValues(forKeys: [.isPackageKey]))?.isPackage != true {
                        prune(url, source: source, rel: path + "/")
                        keep = true
                    }
                case S_IFLNK:
                    // `sync`'s link to a project file still there (not a folder: the walk enters those).
                    // (The walk's link names the file as the enumerator gave it:
                    // `/private/var/…` for a project under `/var/…`.)
                    if let dest = try? fm.destinationOfSymbolicLink(atPath: url.path),
                       dest == srcPath || URL(fileURLWithPath: dest).standardizedFileURL.path == srcPath,
                       lstat(srcPath, &sst) == 0, sst.st_mode & S_IFMT != S_IFDIR { keep = true }
                default: break
                }
            }
            if !keep { try? fm.removeItem(at: url) }
        }
    }

    /// Links every project file not in `editorPaths` (which the host writes)
    /// into the copy. Bounded: 20,000 entries, hidden directories skipped.
    /// Returns what it saw: the input files (EngineV3Snapshot.inputs(root:),
    /// nil when it could not list them all) and the quarantined files (trust).
    /// `truncated`: the walk stopped before seeing every entry (`sync`).
    struct Walk { var inputs: [String: String]?; var quarantined: [URL]; var truncated = false }

    /// `fingerprints`/`quarantine`: whether to collect the input files and
    /// the quarantined files (each costs a syscall per file).
    /// Links one project-relative file into the copy (its folders created),
    /// as `sync` would; an existing entry or a path outside `source` is left alone.
    /// A document that was open is closed (its tab's ×): its file in the
    /// copy, the editor's text written at first sight, links to the
    /// project's file again, so the engine reads the disk (#2738: the copy
    /// kept the old text and outside edits, even ⌘B, never reached the
    /// preview). Only a regular file is replaced; nothing when the project
    /// has no such file (a new, unsaved one), unless the document has another
    /// name now (`renamed`): then the old name is no file in the copy either.
    func relink(_ relativePath: String, renamed: Bool = false) {
        guard let source else { return }
        let fm = FileManager.default
        let src = source.appendingPathComponent(relativePath).standardizedFileURL
        guard src.path.hasPrefix(source.standardizedFileURL.path + "/") else { return }
        guard fm.fileExists(atPath: src.path) else {
            if renamed { try? fm.removeItem(at: place(relativePath)) }
            return
        }
        let dst = place(relativePath)
        if (try? fm.destinationOfSymbolicLink(atPath: dst.path)) != nil { return }
        try? fm.removeItem(at: dst)
        try? fm.createSymbolicLink(at: dst, withDestinationURL: src)
    }

    /// Writes the editor's text of an open document into the copy.
    func hold(_ relativePath: String, text: String) {
        let dst = place(relativePath)
        if (try? FileManager.default.destinationOfSymbolicLink(atPath: dst.path)) != nil { try? FileManager.default.removeItem(at: dst) }
        try? Data(text.utf8).write(to: dst)
    }

    /// Where the project's `relativePath` is in the copy, its folders made. A
    /// link among them is removed: it led to a folder that was a link in the
    /// project too, and is a real one now, so what is written or removed here
    /// would be the user's own file.
    private func place(_ relativePath: String) -> URL {
        let fm = FileManager.default
        var folder = root
        for name in relativePath.split(separator: "/").dropLast() {
            folder.appendPathComponent(String(name), isDirectory: false)
            if (try? fm.destinationOfSymbolicLink(atPath: folder.path)) != nil { try? fm.removeItem(at: folder) }
        }
        try? fm.createDirectory(at: folder, withIntermediateDirectories: true)
        return root.appendingPathComponent(relativePath)
    }

    func link(_ relativePath: String) {
        guard let source else { return }
        let fm = FileManager.default
        let src = source.appendingPathComponent(relativePath).standardizedFileURL
        guard src.path.hasPrefix(source.standardizedFileURL.path + "/"), fm.fileExists(atPath: src.path) else { return }
        let dst = root.appendingPathComponent(relativePath)
        guard (try? fm.destinationOfSymbolicLink(atPath: dst.path)) == nil, !fm.fileExists(atPath: dst.path) else { return }
        try? fm.createDirectory(at: dst.deletingLastPathComponent(), withIntermediateDirectories: true)
        try? fm.createSymbolicLink(at: dst, withDestinationURL: src)
    }

    /// A `[project] texinputs` file of flashtex.toml as the new engine
    /// finds it: `name` at the copy's top level, linked to `inCopy` (its
    /// rooted path in the copy, which is the editor's text when it is open)
    /// or to `external` (a real file outside the root).
    struct TexInputLink: Equatable, Sendable { var name: String; var inCopy: String?; var external: String? }

    /// The links `linkTexInputs` made.
    private var texInputNames: Set<String> = []
    private let texInputLock = NSLock()

    /// Makes `links` findable by name, as `TEXINPUTS=.:dir1:dir2:` would:
    /// a link at the copy's top level per file, unless a project file (or
    /// an open document) of that name is there already, which wins. Links
    /// made for an earlier manifest that it no longer names are removed.
    func linkTexInputs(_ links: [TexInputLink], except editorPaths: Set<String>) {
        texInputLock.lock(); defer { texInputLock.unlock() }
        let fm = FileManager.default
        var made = Set<String>()
        for l in links {
            guard !l.name.contains("/"), !editorPaths.contains(l.name) else { continue }
            let dst = root.appendingPathComponent(l.name)
            let current = try? fm.destinationOfSymbolicLink(atPath: dst.path)
            let target = l.inCopy ?? l.external
            guard let target else { continue }
            if current == nil, fm.fileExists(atPath: dst.path) { continue } // the editor's file of that name
            if let source, fm.fileExists(atPath: source.appendingPathComponent(l.name).path) {
                // A project file of that name wins; one that appeared after
                // this link was made takes its place (the walk keeps links).
                if current != nil, texInputNames.contains(l.name) {
                    try? fm.removeItem(at: dst)
                    link(l.name)
                    texInputNames.remove(l.name) // the project's link now, never removed below
                }
                continue
            }
            if let current, !texInputNames.contains(l.name), current != target { continue }
            if current != target {
                try? fm.removeItem(at: dst)
                // In the copy: relative, so it resolves to the copy's file
                // (the editor's text when open). Outside: the real file.
                if l.inCopy != nil { try? fm.createSymbolicLink(atPath: dst.path, withDestinationPath: target) }
                else { try? fm.createSymbolicLink(at: dst, withDestinationURL: URL(fileURLWithPath: target)) }
            }
            made.insert(l.name)
        }
        for name in texInputNames.subtracting(made) {
            let dst = root.appendingPathComponent(name)
            if (try? fm.destinationOfSymbolicLink(atPath: dst.path)) != nil { try? fm.removeItem(at: dst) }
        }
        texInputNames = made
    }

    /// Where `materializePackages` writes the delivered files (a hidden
    /// folder of the copy's `src/`, which no project walk links into).
    var packagesDirectory: URL { root.appendingPathComponent(".flashtex-packages", isDirectory: true) }

    /// The resolved packages' files (ProjectPackagesState.documents(), at
    /// `packages/<name>/<file>`), as the new engine finds them: each written
    /// into this copy's own `src/.flashtex-packages/` directory (never in
    /// the user's project, the package cache or a library; inside `src/`,
    /// the host's working directory, so a confined host, Live Share's or an
    /// untrusted project's, reads them: #2026 review, finding 3) and returned as a
    /// link by file name for `linkTexInputs`, after the texinputs, so a
    /// project file of the same name still wins. The host reads exactly the
    /// text the helper delivered (checked against the cache's SHA-256 when it
    /// was read there), not a path it could be pointed elsewhere by. Files
    /// no longer delivered are removed. A path that is not
    /// `packages/<name>/<file>` with plain names is skipped.
    func materializePackages(_ docs: [ProjectDocuments.ImplicitDocument]) -> [TexInputLink] {
        let fm = FileManager.default
        let dir = packagesDirectory
        var keep = Set<String>()
        var seen = Set<String>()
        var out: [TexInputLink] = []
        for d in docs {
            let parts = d.path.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
            guard parts.count == 3, parts[0] == "packages",
                  parts[1...].allSatisfy({ !$0.isEmpty && $0 != "." && $0 != ".." && !$0.hasPrefix(".") && !$0.contains("\0") }) else {
                // A file in a package's subfolder (or an odd path) is not
                // findable by name the way TEXINPUTS would find it: say so.
                FlashTeXLog.write("engine-v3: package file \(d.path) skipped (only packages/<name>/<file> is linked for the new engine)")
                continue
            }
            let rel = parts[1] + "/" + parts[2]
            let url = dir.appendingPathComponent(rel)
            keep.insert(rel)
            let data = Data(d.text.utf8)
            if (try? Data(contentsOf: url)) != data {
                try? fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
                try? fm.removeItem(at: url)
                try? data.write(to: url)
                try? fm.setAttributes([.posixPermissions: 0o444], ofItemAtPath: url.path) // read-only: the engine only reads it
            }
            guard seen.insert(parts[2]).inserted else { continue } // the first package with that file name wins
            out.append(TexInputLink(name: parts[2], inCopy: nil, external: url.path))
        }
        // Files (and package folders) no longer delivered.
        for pkg in (try? fm.contentsOfDirectory(atPath: dir.path)) ?? [] {
            let pdir = dir.appendingPathComponent(pkg)
            for f in (try? fm.contentsOfDirectory(atPath: pdir.path)) ?? [] where !keep.contains(pkg + "/" + f) {
                try? fm.removeItem(at: pdir.appendingPathComponent(f))
            }
            if ((try? fm.contentsOfDirectory(atPath: pdir.path)) ?? []).isEmpty { try? fm.removeItem(at: pdir) }
        }
        return out
    }

    /// `sharedLinks`: the source is a shared folder (`EngineV3Trust.isShared`),
    /// whose files are linked only as `SharedLinks.links` says; a link to
    /// one it does not is removed.
    /// `bound`: most entries linked and fingerprinted (tests use a small
    /// one). Past it, when `quarantine` is set, the walk goes on looking
    /// only for quarantined files, up to `quarantineBound` entries (ten
    /// times `bound` by default): trust must see a file downloaded or
    /// unpacked there later, even into a project it already trusted (#2060).
    /// `truncated` only when that look stopped short too.
    func sync(except editorPaths: Set<String>, fingerprints: Bool = true, quarantine: Bool = true,
              sharedLinks: EngineV3Trust.SharedLinks? = nil,
              bound: Int = EngineV3Snapshot.maxEntries, quarantineBound: Int? = nil) -> Walk {
        guard let source else { return Walk(inputs: nil, quarantined: []) }
        let fm = FileManager.default
        texInputLock.lock(); let afterPrune = pruned; pruned = false; texInputLock.unlock()
        EngineV3Session.sendThreads.note(.walk)
        guard let e = fm.enumerator(at: source, includingPropertiesForKeys: [.isDirectoryKey], options: [.skipsHiddenFiles, .skipsPackageDescendants]) else { return Walk(inputs: nil, quarantined: []) }
        var n = 0
        var inputs: [String: String]? = fingerprints ? [:] : nil
        var quarantined: [URL] = []
        var truncated = false
        var linking = true
        let lookBound = quarantineBound ?? bound * 10
        let prefix = source.standardizedFileURL.path + "/"
        for case let url as URL in e {
            n += 1
            if linking, n > bound {
                if afterPrune {
                    // The links `clear` kept may not be the first `bound`
                    // entries this walk sees: empty the copy and walk again.
                    for name in (try? fm.contentsOfDirectory(atPath: root.path)) ?? [] where name != packagesDirectory.lastPathComponent {
                        try? fm.removeItem(at: root.appendingPathComponent(name))
                    }
                    return sync(except: editorPaths, fingerprints: fingerprints, quarantine: quarantine,
                                sharedLinks: sharedLinks, bound: bound, quarantineBound: quarantineBound)
                }
                inputs = nil
                linking = false
                if !quarantine { truncated = true; break }
            }
            if !linking {
                // A getxattr per file, nothing written: the copy stays bounded.
                if n > lookBound { truncated = true; break }
                if (try? url.resourceValues(forKeys: [.isDirectoryKey]))?.isDirectory != true, EngineV3Trust.isQuarantined(url) {
                    quarantined.append(url)
                }
                continue
            }
            let path = url.standardizedFileURL.path
            guard path.hasPrefix(prefix) else { continue }
            let rel = String(path.dropFirst(prefix.count))
            let dst = root.appendingPathComponent(rel)
            if (try? url.resourceValues(forKeys: [.isDirectoryKey]))?.isDirectory == true {
                if (try? fm.destinationOfSymbolicLink(atPath: dst.path)) != nil { try? fm.removeItem(at: dst) } // it was a link (`place`)
                try? fm.createDirectory(at: dst, withIntermediateDirectories: true)
                // The output folder gets the folder too, as latexmk makes it:
                // `\include{chapters/03}` writes `chapters/03.aux` there, and
                // pdfTeX cannot create the folder (a fatal "I can't write on
                // file" in nonstop mode).
                try? fm.createDirectory(at: output.appendingPathComponent(rel), withIntermediateDirectories: true)
                continue
            }
            if EngineV3Snapshot.isInput(rel) { inputs?[rel] = EngineV3Snapshot.fingerprint(path) ?? "unreadable" }
            if quarantine, EngineV3Trust.isQuarantined(url) { quarantined.append(url) }
            if let sharedLinks, !sharedLinks.links(url) {
                if (try? fm.destinationOfSymbolicLink(atPath: dst.path)) != nil { try? fm.removeItem(at: dst) }
                continue
            }
            if editorPaths.contains(rel) {
                // A link here would let the host write through to the user's file.
                if (try? fm.destinationOfSymbolicLink(atPath: dst.path)) != nil { try? fm.removeItem(at: dst) }
                continue
            }
            if (try? fm.destinationOfSymbolicLink(atPath: dst.path)) == nil, !fm.fileExists(atPath: dst.path) {
                try? fm.createSymbolicLink(at: dst, withDestinationURL: url)
            }
        }
        return Walk(inputs: inputs, quarantined: quarantined, truncated: truncated)
    }
}


/// When a compile is stopped as a runaway (gap A15). Pure.
enum EngineV3StallBound {
    /// `FLASHTEX_V3_STALL_S` (tests) replaces the automatic bound; the
    /// explicit one is then ten times it.
    static var override: Double? { ProcessInfo.processInfo.environment["FLASHTEX_V3_STALL_S"].flatMap(Double.init).map { max($0, 0.5) } }

    /// Processor time without a message: 1 min after a keystroke's compile
    /// (a whole pass of a 592-page book that makes no page is some 20 s of
    /// it on an M5 Pro), 5 min for ⌘B.
    static func seconds(explicit: Bool) -> Double {
        let automatic = override ?? 60
        return explicit ? (override.map { $0 * 10 } ?? 300) : automatic
    }

    /// Wall-clock time without a message, for a host that waits for
    /// something that never comes: far longer (20 min; 30 min for ⌘B), as a
    /// host that is only short of processor time looks the same.
    static func silentLimit(explicit: Bool) -> Double { min(seconds(explicit: explicit) * 20, 1800) }

    /// Stop only while the host is typesetting a compile (STARTED, no DONE),
    /// runs no external tool (bibtex, biber and makeindex and their
    /// compiles have long silent phases), is not exporting (its own bound),
    /// and has sent nothing for one of the two limits.
    static func shouldStop(typesetting: Bool, toolsRunning: Bool, exporting: Bool, explicit: Bool, workedSeconds: Double, silentSeconds: Double) -> Bool {
        typesetting && !toolsRunning && !exporting
            && (workedSeconds > seconds(explicit: explicit) || silentSeconds > silentLimit(explicit: explicit))
    }

    static func describe(_ s: Double) -> String {
        s >= 60 && s.truncatingRemainder(dividingBy: 60) == 0 ? "\(Int(s / 60)) min" : "\(Int(s.rounded())) s"
    }
}
