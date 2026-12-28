import AppKit
import SwiftUI
import FlashTeXProtocol

// Multi-window and multi-project (DESIGN.md §10, §12 P6, decision 7).
//
// Every project window owns its own `ShellModel`, and through it its own
// `EngineV3Session` and `flashtex-host` process: one host per open project.
// Nothing about a project is shared between windows, so a compile, a stall or
// a crash in one window never touches another (the host is the unit of
// failure, as it is the licence boundary). What the windows share is
// app-wide: preferences, the decoded-resource cache and the memory-pressure
// handler (EngineV3MemoryPressure trims every session).
//
// `ProjectWindows` is the app's list of those windows. It decides where a
// file opens (`open`), so the same document is never open twice, which
// window the menus act on when no project window is key (`frontmost`), and
// what the app reopens at its next launch (`restorable`).

/// The system's recent documents, which the Dock's menu shows too.
struct RecentDocuments {
    var note: @MainActor (URL) -> Void
    var urls: @MainActor () -> [URL]
    var clear: @MainActor () -> Void

    static let system = RecentDocuments(note: { NSDocumentController.shared.noteNewRecentDocumentURL($0) },
                                        urls: { NSDocumentController.shared.recentDocumentURLs },
                                        clear: { NSDocumentController.shared.clearRecentDocuments(nil) })
}

/// File > Open Recent.
struct OpenRecentMenu: View {
    let windows: ProjectWindows
    let model: ShellModel

    var body: some View {
        Menu("Open Recent") {
            ForEach(windows.recentDocuments, id: \.self) { url in
                Button(ShellModel.windowTitle(for: url)) { windows.openInBackground(url, from: model) }
            }
            Divider()
            Button("Clear Menu") { windows.clearRecents() }.disabled(windows.recentDocuments.isEmpty)
        }
    }
}

/// One project window's identity: the value of the app's `WindowGroup`.
struct ProjectWindowID: Hashable, Codable, Sendable {
    var id = UUID()
}

extension FocusedValues {
    /// The key project window's model (`focusedSceneValue` in
    /// `ProjectWindowRoot`): what the menu bar's commands act on.
    struct ShellModelKey: FocusedValueKey { typealias Value = ShellModel }
    var shellModel: ShellModel? {
        get { self[ShellModelKey.self] }
        set { self[ShellModelKey.self] = newValue }
    }
}

@MainActor
@Observable
final class ProjectWindows {
    /// The app's windows (the App, AppDelegate and the menu commands);
    /// tests make their own.
    static let shared = ProjectWindows(defaults: EngineV3.underTest ? nil : .standard, recents: EngineV3.underTest ? nil : .system)

    final class Entry {
        let id: ProjectWindowID
        let model: ShellModel
        weak var window: NSWindow?
        /// When it last became key (a counter: the most recent is largest).
        var lastKey = 0
        /// The frame to give the window when it appears (a restored window).
        var pendingFrame: NSRect?
        /// Its place among merged windows (a restored window), once `joinTabs` ran.
        var pendingTab: Restorable.Tab?
        init(id: ProjectWindowID, model: ShellModel) { self.id = id; self.model = model }
    }

    /// The open windows, in the order they were made.
    @ObservationIgnored private(set) var entries: [Entry] = []
    /// The window that was key last: the menus act on it while a window of
    /// another kind is key (Settings, Nearby Companion). Observed, so the
    /// menu bar follows it; it changes only when the key window does.
    private(set) var frontmostID: ProjectWindowID?
    @ObservationIgnored private var keyCounter = 0
    /// How a new model is made: `launchHooks` only for the app's first
    /// window, which alone seeds from `FLASHTEX_SEED_FILE` and attaches the
    /// capture bridge (one bridge for the app, not one per window).
    @ObservationIgnored var makeModel: (_ launchHooks: Bool) -> ShellModel = { ShellModel(startup: .untitledDocument, launchHooks: $0) }
    @ObservationIgnored private var madeFirst = false
    /// Opens a window for an id this list already holds (SwiftUI's
    /// `openWindow(value:)`, set by the first window that appears). nil
    /// until then, and in tests that do not show windows.
    @ObservationIgnored var showWindow: ((ProjectWindowID) -> Void)?
    /// The app is quitting: windows closing now stay in the restore list.
    @ObservationIgnored private(set) var terminating = false
    /// What `restorable` was when quitting began (the windows' closes after it change nothing).
    @ObservationIgnored private var restorableAtQuit: [Restorable]?
    /// Where the restore list is kept (`restoreKey`); nil keeps none (tests).
    @ObservationIgnored let defaults: UserDefaults?

    /// The system's list of recent documents; nil keeps none (tests).
    @ObservationIgnored let recents: RecentDocuments?
    /// File > Open Recent. Changes only as a document opens or the menu is cleared.
    private(set) var recentDocuments: [URL] = []

    /// Where you were in each file (ReadingPlaces.swift); nil keeps none (tests).
    @ObservationIgnored let places: ReadingPlaces?

    init(defaults: UserDefaults? = nil, recents: RecentDocuments? = nil) {
        self.defaults = defaults
        self.recents = recents
        places = defaults.map { ReadingPlaces(defaults: $0) }
    }

    /// A document opened, or was saved under a new name.
    func noteRecent(_ url: URL) {
        recents?.note(url)
        readRecents()
    }

    func clearRecents() {
        recents?.clear()
        readRecents()
    }

    /// Reads the system's list (also at launch).
    func readRecents() {
        guard let urls = recents?.urls(), urls != recentDocuments else { return }
        recentDocuments = urls
    }

    // MARK: the front window compiles first

    /// While the frontmost window compiles, the hosts of the windows behind
    /// it do their idle work (saves, preparation) at background priority
    /// (`EngineV3Session.inBackground`), out of the way of the window you
    /// look at. A window behind that opens or compiles an edit keeps normal
    /// priority (`hostInBackground`). Only while the front one compiles:
    /// Darwin's background state can hold a process off the CPU entirely on
    /// a busy machine (seen at a load average of 198: a background host ran
    /// nothing for minutes), so the others get their turn as soon as the
    /// front window's DONE comes. `FLASHTEX_BACKGROUND_HOSTS=0` turns it off.
    @ObservationIgnored var backgroundHosts = ProcessInfo.processInfo.environment["FLASHTEX_BACKGROUND_HOSTS"] != "0" {
        didSet { updateBackground() }
    }
    /// A restore starts the front window's host first and the others once
    /// its first compile is DONE (`restore`). `FLASHTEX_RESTORE_STAGGER=0` turns it off.
    @ObservationIgnored var staggerRestore = ProcessInfo.processInfo.environment["FLASHTEX_RESTORE_STAGGER"] != "0"
    /// How long a restore waits for the front window's DONE before starting the others anyway.
    @ObservationIgnored var staggerTimeout: TimeInterval = 60
    /// The windows a restore holds back (until the front one's DONE, their
    /// own window coming forward, the front one closing, or the timeout).
    @ObservationIgnored private(set) var held: Set<ProjectWindowID> = []
    /// While a restore's windows appear, each becomes key for a moment as
    /// AppKit orders it in: those are not you choosing a window, so until
    /// then the front window stays the front one and nothing held starts.
    /// A key change your own input causes (a click, a key, a menu choice:
    /// `keyChangeIsYours`) still counts, and then the settle leaves the
    /// window you chose in front (`settleRestore`).
    @ObservationIgnored private var restoreSettlesAt: Date?
    @ObservationIgnored var restoreSettle: TimeInterval = 2
    /// The restore's front window, until the settle.
    @ObservationIgnored private var restoreFrontID: ProjectWindowID?
    /// You chose a window while the restore's windows were ordering in.
    @ObservationIgnored private var choseDuringSettle = false
    @ObservationIgnored private var settleKeepsKeyboard = false
    /// Whether the key change now being handled comes from your input, not
    /// from AppKit ordering a restored window in. Tests replace it.
    @ObservationIgnored var keyChangeIsYours: @MainActor () -> Bool = { ProjectWindows.currentEventIsInput() }

    /// The event AppKit is handling is a click or a key (a window you click,
    /// ⌘`, a Window menu choice become key while it is handled).
    static func currentEventIsInput() -> Bool {
        guard let e = NSApp?.currentEvent else { return false }
        switch e.type {
        case .leftMouseDown, .leftMouseUp, .rightMouseDown, .rightMouseUp, .otherMouseDown, .keyDown: return true
        default: return false
        }
    }

    /// Tests: whether the front window compiles, in place of its session's `compiling`.
    @ObservationIgnored var frontCompilingOverride: Bool?

    /// Tells every window whether it is behind one that compiles.
    func updateBackground() {
        let frontBusy = frontCompilingOverride ?? frontmost?.engineV3.compiling ?? false
        let behind = backgroundHosts && entries.count > 1 && frontBusy
        for e in entries { e.model.engineV3.inBackground = behind && e.id != frontmostID }
    }

    /// Starts the hosts a restore held back (`ids`, or all of them).
    func releaseHeld(_ ids: Set<ProjectWindowID>? = nil) {
        let release = ids.map { held.intersection($0) } ?? held
        guard !release.isEmpty else { return }
        held.subtract(release)
        for e in entries where release.contains(e.id) { e.model.engineV3.releaseStart() }
    }

    /// The companion's capture sink for the app (FrontWindowCaptures).
    @ObservationIgnored private(set) lazy var captures = FrontWindowCaptures(windows: self)

    // MARK: windows and models

    /// The model of window `id`, made now if this list has none (the app's
    /// first window, or a window SwiftUI made by itself).
    func model(for id: ProjectWindowID) -> ShellModel {
        if let e = entries.first(where: { $0.id == id }) { return e.model }
        let first = !madeFirst
        madeFirst = true
        let m = makeModel(first)
        adopt(m, id: id)
        return m
    }

    /// Adds `model` as window `id` (`model(for:)`, `open`).
    private func adopt(_ model: ShellModel, id: ProjectWindowID) {
        madeFirst = true
        model.windows = self
        entries.append(Entry(id: id, model: model))
        if frontmostID == nil { frontmostID = id }
        model.engineV3.compilingChanged = { [weak self, weak model] _ in
            guard let self, let model, model === self.frontmost else { return }
            self.updateBackground() // the front window started or finished a compile
        }
        updateBackground()
    }

    /// The window `id`'s AppKit window appeared (`ProjectWindowAccessor`).
    func attach(_ window: NSWindow, to id: ProjectWindowID) {
        guard let e = entries.first(where: { $0.id == id }) else { return }
        e.window = window
        // The app restores its project windows itself (`restorable`):
        // AppKit's own restoration would bring back windows without their
        // projects, and only when the system setting keeps windows on quit.
        window.isRestorable = false
        e.model.describe(window)
        if let frame = e.pendingFrame {
            e.pendingFrame = nil
            window.setFrame(frame, display: true) // AppKit keeps it on a screen
        }
        if e.pendingTab != nil { // SwiftUI is still showing the window
            DispatchQueue.main.async { [weak self, weak e] in if let e { self?.joinTabs(e) } }
        }
        if window.isKeyWindow { becameKey(id) }
    }

    /// Puts a restored window back with the windows it was merged with
    /// (Window > Merge All Windows), in the order the tabs had.
    private func joinTabs(_ e: Entry) {
        guard let tab = e.pendingTab, let window = e.window else { return }
        let others = entries.filter { $0 !== e && $0.window != nil && $0.pendingTab?.group == tab.group }
            .sorted { $0.pendingTab!.index < $1.pendingTab!.index }
        if window.tabGroup?.windows.count ?? 1 > 1 { return }
        if let left = others.last(where: { $0.pendingTab!.index < tab.index }) {
            left.window?.addTabbedWindow(window, ordered: .above)
        } else if let right = others.first {
            right.window?.addTabbedWindow(window, ordered: .below)
        }
    }

    /// Window `id` became key (`yours`: by your choice, as Open of a
    /// document already open; nil: as `keyChangeIsYours` says).
    func becameKey(_ id: ProjectWindowID, yours: Bool? = nil) {
        guard let e = entries.first(where: { $0.id == id }) else { return }
        if let settles = restoreSettlesAt, Date() < settles, id != frontmostID {
            guard yours ?? keyChangeIsYours() else { // a restored window ordering in
                if settleKeepsKeyboard, NSApp.isActive { entries.first { $0.id == frontmostID }?.window?.makeKeyAndOrderFront(nil) }
                return
            }
            choseDuringSettle = true
        }
        keyCounter += 1
        e.lastKey = keyCounter
        if frontmostID != id { frontmostID = id }
        releaseHeld([id]) // a held window you bring forward compiles now
        updateBackground()
    }

    /// Whether window `id` may close (#2812; ⌘W on the last tab, the close
    /// button): unsaved text asks Save / Don't Save / Cancel first, as
    /// quitting does (`AppDelegate.askBeforeQuitting`). Closing asked
    /// nothing before, and an untitled buffer's typed text was gone.
    ///
    /// A named file's edits reach disk by autosave, so a pending pass runs
    /// now, before the window and its model (and the pass's timer, which
    /// holds the model weakly) go; with nothing left unsaved nothing is
    /// asked. What autosave could not write (autosave off, a disk conflict
    /// pausing it, a refused save) is asked about like an untitled buffer's
    /// text; Don't Save keeps it as a dirty snapshot, as quitting does.
    func shouldClose(_ id: ProjectWindowID, ask: (ShellModel) -> AppDelegate.QuitAnswer = AppDelegate.askBeforeQuitting) -> Bool {
        guard !terminating, let model = entries.first(where: { $0.id == id })?.model else { return true }
        model.commitComposition()
        if model.documentURL != nil { model.flushPendingAutosave() }
        guard AppDelegate.quitNeedsAsking(model) else { return true }
        switch ask(model) {
        case .goOn: return true
        case .discard:
            model.cancelPendingAutosave()
            if model.documentURL == nil {
                model.discardUntitledDraft() // on purpose: nothing offers it again
            } else {
                model.preserveDirtyBuffers(reason: "window closed without saving") // File › Restore Unsaved Snapshot…
            }
            return true
        case .cancel: return false
        }
    }

    /// ⌘W in window `id` (ProjectWindowAccessor's key monitor): closes the
    /// active tab when it can be closed, as in Xcode, VS Code and TeXstudio
    /// (#2719: ⌘W always closed the whole window, and a reopen brought back
    /// only the entry file). False: the window closes as before.
    func closeActiveTab(_ id: ProjectWindowID) -> Bool {
        entries.first(where: { $0.id == id })?.model.closeActiveTab() ?? false
    }

    /// File › Close from the menu (#3047): what ⌘W does (`closeActiveTab`
    /// first, from the key monitor), else `window` closes as AppKit's own
    /// Close would (`performClose:`, which asks `shouldClose` about unsaved
    /// text). The menu item used to send `performClose:` straight away, so
    /// choosing it closed the whole window, and with one window quit the
    /// app, while the key closed only the tab. The key monitor stays: it
    /// sees ⌘W before any menu, also while the app is in the background.
    func closeCommand(in window: NSWindow?) {
        guard let window else { return }
        if let e = entries.first(where: { $0.window === window }), closeActiveTab(e.id) { return }
        window.performClose(nil)
    }

    /// Window `id` closed: its model (and so its engine session and host) is
    /// let go. While the app quits the list is kept as it was, for the next launch.
    func closed(_ id: ProjectWindowID) {
        guard let i = entries.firstIndex(where: { $0.id == id }) else { return }
        if !terminating { places?.note(entries[i].model) }
        // Its host ends now and its project copy is released for a later
        // reopen (EngineV3Session.end); while quitting the next launch takes
        // the copies over anyway, and the app's exit ends the hosts.
        if !terminating {
            // Its watchers stop and its session ends for good (#2717).
            entries[i].model.windowClosed()
            // The user closed it: an untitled buffer's text is discarded, not
            // offered again at the next launch (UntitledDrafts.swift). A quit
            // keeps the quit prompt's decision instead (AppDelegate).
            entries[i].model.discardUntitledDraftOnClose()
        }
        entries.remove(at: i)
        if frontmostID == id {
            frontmostID = byRecency.first?.id
            releaseHeld() // the window the others waited for is gone
        }
        held.remove(id)
        updateBackground()
        saveRestorable()
    }

    /// The app is quitting (every window agreed): what is open now is what
    /// the next launch reopens, whatever order the windows close in.
    func beginTerminating() {
        guard !terminating else { return }
        restorableAtQuit = restorable
        terminating = true
        for e in entries { places?.note(e.model) }
        saveRestorable()
    }

    /// File › New Document: an untitled document in a window of its own. The
    /// id to show (`openWindow(value:)`).
    func newWindow() -> ProjectWindowID {
        let id = ProjectWindowID()
        adopt(makeModel(false), id: id)
        return id
    }

    /// Shows a new document if no project window is open; false: one is.
    func reopenWithDocument() -> Bool {
        guard entries.isEmpty, let showWindow else { return false }
        showWindow(newWindow())
        return true
    }

    /// The windows, the most recently key first.
    var byRecency: [Entry] {
        // (windows never key, as at an automation launch: the newest first)
        entries.enumerated().sorted { ($0.element.lastKey, $0.offset) > ($1.element.lastKey, $1.offset) }.map(\.element)
    }

    /// Every open project window's model, the most recently key first.
    var models: [ShellModel] { byRecency.map(\.model) }

    /// The model the menus act on when no project window is key.
    var frontmost: ShellModel? {
        guard let id = frontmostID else { return nil }
        return entries.first { $0.id == id }?.model
    }

    func entry(for model: ShellModel) -> Entry? { entries.first { $0.model === model } }

    /// A model for the menus while no project window is open at all (the
    /// Nearby Companion window outlived them): it has no window, no engine
    /// and no bridge; File > Open from it opens a new window.
    @ObservationIgnored private(set) lazy var placeholder: ShellModel = {
        let m = ShellModel(startup: .untitledDocument, launchHooks: false)
        m.engineV3Enabled = false
        m.windows = self
        return m
    }()

    /// What the menus act on: the key project window's model, else the last
    /// key one's, else the placeholder.
    func commandTarget(focused: ShellModel?) -> ShellModel { focused ?? frontmost ?? placeholder }

    // MARK: opening

    /// Where `open` put the file.
    enum OpenResult: Equatable {
        /// Already open in a window, which came forward (showing `path`).
        case focused(ProjectWindowID, path: String)
        /// Opened in the requesting window, which held only an untouched untitled document.
        case openedHere
        /// Opened in a new window.
        case openedNew(ProjectWindowID)
        /// Not opened (the model's `captureNote` says why).
        case failed(ShellModel.OpenOutcome)
    }

    /// Opens `url` (a `.tex` file or a project folder) for the user:
    /// - a document already open in a window, as its entry or as a member
    ///   of its project, brings that window forward on that document: it is
    ///   never opened twice, since two copies would be two engines and two
    ///   unsaved buffers of one file racing each other to the disk;
    /// - else, into `requester`'s window when that window holds nothing yet
    ///   (the untouched untitled document), so the app's first Open does not
    ///   leave an empty window behind;
    /// - else into a new window, leaving the requester's project as it was.
    /// Returns where it went and the model now showing it. `ready`: what is
    /// on disk for `url`, read already (`openInBackground`); without it this
    /// waits for the disk on the main thread.
    @discardableResult
    func open(_ url: URL, from requester: ShellModel?, ready: ProjectOnDisk? = nil) -> (result: OpenResult, model: ShellModel?) {
        let file = ready?.url ?? resolve(url, with: requester)
        guard let file else { return (.failed(.readFailed), nil) }
        if let (e, path) = window(showing: file) {
            if e.model.activePath != path { e.model.project.switchDocument(to: path) }
            return bringForward(e, path: path)
        }
        if let requester, requester.holdsNothing, requester !== placeholder {
            let outcome = requester.openTex(at: file, ready: ready)
            if outcome == .opened { saveRestorable() }
            return (outcome == .opened ? .openedHere : .failed(outcome), requester)
        }
        let model = makeModel(false)
        model.windows = self
        let outcome = model.openTex(at: file, ready: ready)
        guard outcome == .opened else {
            noteOpenFailure(model.captureNote, requester: requester)
            return (.failed(outcome), nil)
        }
        let id = ProjectWindowID()
        adopt(model, id: id)
        showWindow?(id)
        saveRestorable()
        return (.openedNew(id), model)
    }

    /// The window that has `path` open already.
    func bringForward(_ e: Entry, path: String) -> (result: OpenResult, model: ShellModel?) {
        e.window?.makeKeyAndOrderFront(nil)
        becameKey(e.id, yours: true)
        return (.focused(e.id, path: path), e.model)
    }

    /// `open` for File > Open and Open Recent: the disk is read first, off
    /// the main thread (FileWork.swift). The windows are looked at once it
    /// has answered, so text typed meanwhile into the untitled document
    /// stays there and the file gets a window of its own.
    func openInBackground(_ url: URL, from requester: ShellModel?) {
        Task { await openWhenRead(url, from: requester) }
    }

    /// `openInBackground`, returning where the file went; nil when it was cancelled.
    @discardableResult
    func openWhenRead(_ url: URL, from requester: ShellModel?) async -> (result: OpenResult, model: ShellModel?)? {
        if isEntryOpen(url) { return open(url, from: requester) }
        let asker = requester ?? frontmost ?? placeholder
        let staysPut = movedOnSince()
        let read = await asker.fileWork.run("Opening \(url.lastPathComponent)…", helper: asker.files.helperCommand) { ProjectOnDisk.read(url, $0) }
        guard let read else {
            asker.captureNote = "Stopped opening \(url.lastPathComponent)."
            return nil
        }
        // (Its window may have closed meanwhile.)
        let requester = requester.flatMap { entry(for: $0) == nil ? nil : $0 }
        switch read {
        case .success(let ready):
            // Open already, as a chapter: no other tab under your typing.
            if let (entry, path) = window(showing: ready.url), staysPut(entry.model) { return bringForward(entry, path: path) }
            return open(ready.url, from: requester, ready: ready)
        case .failure(let f):
            noteOpenFailure("Could not open \(url.lastPathComponent): \(f.why)", requester: requester)
            return (.failed(.readFailed), nil)
        }
    }

    /// A window has `url` as its main file, by its path alone: `open` only
    /// brings it forward.
    func isEntryOpen(_ url: URL) -> Bool {
        entries.contains { $0.model.documentURL?.standardizedFileURL.path == url.standardizedFileURL.path }
    }

    /// Why the last open failed, as shown.
    @ObservationIgnored private(set) var lastOpenFailure: String?

    /// A failed open says why in the window that asked, else in the front
    /// window: a file from outside (Finder, `open -a`) has no requester when
    /// every window holds a project, and its failure (a Latin-1 file, not
    /// UTF-8) went only to the log, so nothing at all happened (#2752).
    func noteOpenFailure(_ note: String?, requester: ShellModel?) {
        let note = note ?? "Could not open the file."
        lastOpenFailure = note
        (requester ?? frontmost ?? placeholder).captureNote = note
    }

    /// `url`, or for a folder the entry its manifest names (ProjectManifest.swift).
    private func resolve(_ url: URL, with requester: ShellModel?) -> URL? {
        var isDirectory: ObjCBool = false
        guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory), isDirectory.boolValue else { return url }
        switch (requester ?? placeholder).manifest.resolveEntry(in: url) {
        case .success(let entry): return entry
        case .failure(let f):
            noteOpenFailure("Could not open \(url.lastPathComponent): \(f.why)", requester: requester)
            return nil
        }
    }

    /// The window showing `file` and the document path it has it under:
    /// its entry, or a member of its project (a `\input` file it opened).
    func window(showing file: URL) -> (Entry, String)? {
        for e in entries {
            let m = e.model
            guard let entry = m.documentURL else { continue }
            if Self.sameFile(entry, file) { return (e, m.project.entryPath) }
            guard let root = m.project.projectRoot else { continue }
            for doc in m.documents where doc.path != m.project.entryPath {
                if Self.sameFile(root.appendingPathComponent(doc.path), file) { return (e, doc.path) }
            }
        }
        return nil
    }

    /// Whether two URLs name one file: the same path once symbolic links and
    /// `..` are resolved, or the same file system object (another spelling
    /// of the path on a case-insensitive volume, a hard link).
    nonisolated static func sameFile(_ a: URL, _ b: URL) -> Bool {
        let pa = a.standardizedFileURL.resolvingSymlinksInPath().path, pb = b.standardizedFileURL.resolvingSymlinksInPath().path
        if pa == pb { return true }
        guard let ia = try? URL(fileURLWithPath: pa).resourceValues(forKeys: [.fileResourceIdentifierKey]).fileResourceIdentifier,
              let ib = try? URL(fileURLWithPath: pb).resourceValues(forKeys: [.fileResourceIdentifierKey]).fileResourceIdentifier else { return false }
        return ia.isEqual(ib)
    }

    // MARK: restoration

    /// One window to reopen at the next launch: its entry file, the other
    /// documents it had open (rooted paths), the one it showed, and its frame.
    struct Restorable: Codable, Equatable {
        var path: String
        var members: [String]? = nil
        var activePath: String? = nil
        var frame: String? = nil
        /// Its place in a window merged from several.
        var tab: Tab? = nil

        struct Tab: Codable, Equatable { var group: Int; var index: Int }
    }

    /// The windows to reopen, the most recently key last (so it ends up in
    /// front): those with a file. An untitled buffer has nothing to reopen;
    /// its unsaved text was offered for saving when the app quit. Kept at
    /// each open and close and as tabs change too (`tabsChanged`), so a
    /// crash still reopens what was open.
    var restorable: [Restorable] {
        if let restorableAtQuit { return restorableAtQuit }
        var groups: [NSWindowTabGroup] = []
        func tab(of window: NSWindow?) -> Restorable.Tab? {
            guard let window, let group = window.tabGroup, group.windows.count > 1, let index = group.windows.firstIndex(of: window) else { return nil }
            if !groups.contains(where: { $0 === group }) { groups.append(group) }
            return groups.firstIndex { $0 === group }.map { .init(group: $0, index: index) }
        }
        return byRecency.reversed().compactMap { e in
            let m = e.model
            guard let url = m.documentURL else { return nil }
            let members = m.documents.map(\.path).filter { $0 != m.project.entryPath }
            return Restorable(path: url.path, members: members.isEmpty ? nil : members,
                              activePath: m.activePath == m.project.entryPath ? nil : m.activePath,
                              frame: e.window.map { NSStringFromRect($0.frame) },
                              tab: tab(of: e.window))
        }
    }

    static let restoreKey = "FlashTeX.windows.open"

    /// Restores still opening their tabs: until they are in, the list the
    /// last run left stays, as what is open now is only part of it.
    @ObservationIgnored private var restoring = 0
    @ObservationIgnored private var tabsSave: Timer?

    /// A window's tabs opened, closed or switched: the list is written a
    /// second later, once for them all. Typing changes no tab and never comes here.
    func tabsChanged() {
        guard defaults != nil, tabsSave == nil, !terminating else { return }
        let timer = Timer(timeInterval: 1, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.tabsSave = nil
                self.saveRestorable()
                for e in self.entries { self.places?.note(e.model) } // a crash keeps them too
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        tabsSave = timer
    }

    /// Writes `restorable` to `defaults`.
    func saveRestorable() {
        guard restoring == 0, let defaults, let data = try? JSONEncoder().encode(restorable) else { return }
        defaults.set(data, forKey: Self.restoreKey)
    }

    /// The list the last run left.
    func savedRestorable() -> [Restorable] {
        guard let data = defaults?.data(forKey: Self.restoreKey) else { return [] }
        return (try? JSONDecoder().decode([Restorable].self, from: data)) ?? []
    }

    /// After a restore: the last window reopened is the one in front. The
    /// others' hosts wait for its first DONE (or `staggerTimeout`);
    /// their stored pages show meanwhile. The launch window's host may have
    /// started already (it appeared first): it opens beside the front one.
    private func stagger(_ restored: [ShellModel]) {
        guard let front = restored.last, let frontID = entry(for: front)?.id else { return }
        becameKey(frontID)
        guard restored.count > 1 else { return }
        settle(on: frontID)
        guard staggerRestore else { return }
        for m in restored.dropLast() {
            guard let id = entry(for: m)?.id else { continue }
            m.engineV3.holdStart()
            held.insert(id)
        }
        let waiting = held
        front.engineV3.afterNextDone = { [weak self] in self?.releaseHeld(waiting) }
        DispatchQueue.main.asyncAfter(deadline: .now() + staggerTimeout) { [weak self] in self?.releaseHeld(waiting) }
    }

    /// Once the windows are in, the one in front comes forward (`settleRestore`).
    /// `keepingKeyboard`: it takes the keyboard straight back from a window
    /// that comes in, because you may be typing.
    private func settle(on frontID: ProjectWindowID, keepingKeyboard: Bool = false) {
        settleKeepsKeyboard = keepingKeyboard
        restoreSettlesAt = Date().addingTimeInterval(restoreSettle)
        restoreFrontID = frontID
        choseDuringSettle = false
        DispatchQueue.main.asyncAfter(deadline: .now() + restoreSettle) { [weak self] in _ = self?.settleRestore() }
    }

    /// The restore's windows are in: the front window is ordered in front
    /// (it may have been ordered in before another), unless you chose a
    /// window meanwhile; an automation launch is not activated by it.
    /// Whether the front window is brought forward.
    @discardableResult
    func settleRestore() -> Bool {
        guard let frontID = restoreFrontID else { return false }
        restoreSettlesAt = nil
        restoreFrontID = nil
        defer { choseDuringSettle = false }
        guard !choseDuringSettle, frontmostID == frontID else { return false }
        if let w = entries.first(where: { $0.id == frontID })?.window, ProcessInfo.processInfo.environment["FLASHTEX_NO_ACTIVATE"] != "1" { w.orderFront(nil); if NSApp.isActive { w.makeKey() } }
        return true
    }

    /// Whether this launch reopens the last run's windows: not when it was
    /// told what to open (`FLASHTEX_OPEN`, a seed file, a bench) or not to
    /// (`FLASHTEX_RESTORE_WINDOWS=0`), so automation sees the same app every run.
    static func restoresWindows(_ env: [String: String] = ProcessInfo.processInfo.environment) -> Bool {
        if let v = env["FLASHTEX_RESTORE_WINDOWS"] { return v != "0" }
        return ["FLASHTEX_OPEN", "FLASHTEX_SEED_FILE", "FLASHTEX_V3_BENCH", "FLASHTEX_V3_CAPTURE_OUT", "FLASHTEX_LIVE_SHARE_HOST", "FLASHTEX_LIVE_SHARE_JOIN_FILE"]
            .allSatisfy { (env[$0] ?? "").isEmpty }
    }

    /// Reopens `list` at launch: the first into `first` (the launch's
    /// untitled window, which holds nothing), each other in a window of its
    /// own, in order, so the window that was in front comes up in front.
    /// Each gets its frame and the document it showed. A file that is gone
    /// is skipped (and said in the log); nothing is asked.
    ///
    /// Read off the main thread, side by side. One whose disk is slow does
    /// not hold the others or the app: it opens when it answers.
    func restore(_ list: [Restorable], first: ShellModel) {
        var restored: [ShellModel] = []
        restoring += 1
        defer { stagger(restored) }
        let helper = first.files.helperCommand
        for (r, found) in zip(list, FileWait.soon(list, helper: helper) { StoredWindow($0, $1) }) {
            if let found { if let model = reopen(r, found, into: first) { restored.append(model) } } else { reopenLater(r, into: first) }
        }
        restoring -= 1
        saveRestorable()
    }

    /// What is on disk for one window to reopen.
    private enum StoredWindow: Sendable {
        case gone, project(ProjectOnDisk)
        init(_ r: Restorable, _ wait: FileWait) {
            let url = URL(fileURLWithPath: r.path)
            guard FileManager.default.fileExists(atPath: url.path), case .success(let project) = ProjectOnDisk.read(url, wait) else { self = .gone; return }
            self = .project(project)
        }
    }

    /// Reopens `r` once its disk answers (Cancel in the status bar leaves it
    /// out), behind the window you are in by then.
    private func reopenLater(_ r: Restorable, into first: ShellModel) {
        restoring += 1 // the list the last run left still names it
        Task { @MainActor in
            defer { restoring -= 1; saveRestorable() }
            let name = (r.path as NSString).lastPathComponent
            guard let found = await first.fileWork.run("Opening \(name)…", helper: first.files.helperCommand, { StoredWindow(r, $0) }) else {
                first.captureNote = "Stopped opening \(name)."
                return
            }
            guard !terminating else { return }
            let front = frontmostID
            guard let model = reopen(r, found, into: entry(for: first) == nil ? nil : first), let front, entry(for: model)?.id != front else { return }
            settle(on: front, keepingKeyboard: true)
        }
    }

    /// Reopens one window: in `first` while that holds nothing, else in one of its own.
    private func reopen(_ r: Restorable, _ found: StoredWindow, into first: ShellModel?) -> ShellModel? {
        guard case .project(let ready) = found else {
            FlashTeXLog.write("windows: not reopening \(r.path): no such file")
            return nil
        }
        let (result, model) = open(ready.url, from: first, ready: ready)
        guard let model else { return nil }
        if case .failed = result { return nil }
        // Its other documents, read from disk like the sidebar opens them
        // (one that is gone is left out), then the one it showed.
        if r.members?.isEmpty == false || r.activePath != nil {
            let members = r.members ?? [], active = r.activePath
            model.engineV3.tabRestoredFor = model.documentURL
            restoring += 1
            let navigation = model.navigationToken, revision = model.editorRevision
            Task { @MainActor [weak self, weak model] in
                for p in members { guard let model else { break }; _ = await model.project.openDocument(p) }
                // (Reading them took a while and you typed or went elsewhere: you stay there.)
                if let model, let active, active != model.activePath, model.project.isOpen(active),
                   model.navigationToken == navigation, model.editorRevision == revision { model.project.switchDocument(to: active) }
                self?.restoring -= 1
                self?.saveRestorable()
            }
        }
        if let frame = r.frame.map(NSRectFromString), frame.width > 0, frame.height > 0, let e = entry(for: model) {
            if let w = e.window { w.setFrame(frame, display: true) } else { e.pendingFrame = frame }
        }
        if let tab = r.tab, let e = entry(for: model) {
            e.pendingTab = tab
            joinTabs(e) // the launch window is up already; the others join as they appear
        }
        return model
    }
}

extension ShellModel {
    /// The window holds nothing worth keeping: the untouched untitled
    /// document (no file, no edits, no word half typed with an input
    /// method), or the contract fixture. Opening a file
    /// replaces it rather than leaving an empty window behind.
    var holdsNothing: Bool { documentURL == nil && !hasUnsavedDocuments && !liveShareActive && !isComposing(project.entryPath) }
}

/// The root of a project window: its model (from `ProjectWindows`), handed
/// to the views below and to the menu bar (`focusedSceneValue`).
struct ProjectWindowRoot: View {
    let id: ProjectWindowID
    let windows: ProjectWindows
    let model: ShellModel
    @Environment(\.openWindow) private var openWindow

    init(id: ProjectWindowID, windows: ProjectWindows) {
        self.id = id
        self.windows = windows
        model = windows.model(for: id)
    }

    var body: some View {
        ContentView()
            .environment(model)
            .focusedSceneValue(\.shellModel, model)
            .navigationTitle(model.windowTitle) // the Window menu, Mission Control and ⌘` name the project (the title bar hides it)
            .background(ProjectWindowAccessor(id: id, windows: windows))
            .background(WindowDocument(id: id, windows: windows, model: model))
            .onAppear {
                if windows.showWindow == nil { windows.showWindow = { [openWindow] in openWindow(value: $0) } }
            }
    }
}

/// Tells the window which file it shows and whether that has edits no save is
/// coming for (the dot in its close button). A view of its own, so that
/// neither evaluates the window's root again.
private struct WindowDocument: View {
    let id: ProjectWindowID
    let windows: ProjectWindows
    let model: ShellModel

    var body: some View {
        Color.clear
            .onChange(of: model.documentURL, initial: true) { note() }
            .onChange(of: model.chrome.listing.contains(where: \.isDirty)) { note() }
            .onChange(of: model.files.saveFailures.isEmpty) { note() }
            .onChange(of: EditorPreferences.shared.autosave) { note() }
    }

    private func note() {
        if let window = windows.entries.first(where: { $0.id == id })?.window { model.describe(window) }
    }
}

extension ShellModel {
    /// The window's file and edited state, as AppKit and other programs read them.
    func describe(_ window: NSWindow) {
        if window.representedURL != documentURL { window.representedURL = documentURL }
        // With autosave the edits are saved in a moment: a dot that came and
        // went with every pause would say nothing.
        let savesItself = documentURL != nil && EditorPreferences.shared.autosave && files.saveFailures.isEmpty
        let edited = project.anyDirty && !savesItself
        if window.isDocumentEdited != edited { window.isDocumentEdited = edited }
    }

    /// The window's title: the entry file's name and its project folder,
    /// "main.tex — thesis" (#2794), or "Untitled". Most projects call their
    /// entry `main.tex`, so the file name alone left the Window menu, the
    /// merged windows' tab bar, Mission Control and ⌘` with several windows
    /// of the same name.
    var windowTitle: String { Self.windowTitle(for: documentURL) }

    static func windowTitle(for url: URL?) -> String {
        guard let url else { return UntitledDocument.title }
        let folder = url.deletingLastPathComponent().lastPathComponent
        guard !folder.isEmpty, folder != "/" else { return url.lastPathComponent }
        return "\(url.lastPathComponent) — \(folder)"
    }
}

extension ProjectWindows {
    /// macOS brings back no windows at launch; the app reopens the last
    /// projects itself. After a crash or a force quit, macOS restores the
    /// windows it saved, and SwiftUI then opens no project window: with Nearby
    /// Companion open the app came back with that window alone. Marking the
    /// windows not restorable is not enough, as the saved state is still there.
    /// Called before the app launches. The key is the one behind Xcode's
    /// "Launch application without state restoration".
    static func ignoreSavedWindows(in defaults: UserDefaults = .standard) {
        defaults.register(defaults: ["ApplePersistenceIgnoreState": true])
    }
}

/// Tells `ProjectWindows` about the window's AppKit side: the `NSWindow`
/// (to bring it forward), when it becomes key, and when it closes.
struct ProjectWindowAccessor: NSViewRepresentable {
    let id: ProjectWindowID
    let windows: ProjectWindows

    func makeNSView(context: Context) -> AccessorView { AccessorView(id: id, windows: windows) }
    func updateNSView(_ view: AccessorView, context: Context) {}

    final class AccessorView: NSView {
        let id: ProjectWindowID
        weak var windows: ProjectWindows?
        private var observers: [NSObjectProtocol] = []

        init(id: ProjectWindowID, windows: ProjectWindows) {
            self.id = id
            self.windows = windows
            super.init(frame: .zero)
        }

        required init?(coder: NSCoder) { fatalError("not coded") }

        private var keyMonitor: Any?

        deinit {
            for o in observers { NotificationCenter.default.removeObserver(o) }
            if let keyMonitor { NSEvent.removeMonitor(keyMonitor) }
        }

        /// ⌘W alone (not ⌘⌥W, ⌘⇧W).
        static func isCloseKey(_ e: NSEvent) -> Bool {
            e.type == .keyDown && e.modifierFlags.intersection([.command, .shift, .option, .control]) == .command
                && e.charactersIgnoringModifiers?.lowercased() == "w"
        }

        /// The close question's delegate in front of SwiftUI's (WindowCloseGuard.swift), kept alive here.
        private var closeGuard: WindowCloseGuard?

        func guardClose(_ window: NSWindow) {
            let id = id
            closeGuard = WindowCloseGuard.install(on: window) { [weak self] _ in
                MainActor.assumeIsolated { self?.windows?.shouldClose(id) ?? true }
            }
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            for o in observers { NotificationCenter.default.removeObserver(o) }
            observers = []
            if let keyMonitor { NSEvent.removeMonitor(keyMonitor) }
            keyMonitor = nil
            guard let window else { return }
            // ⌘W closes the active tab first (#2719). Only for this window's
            // own key events: in a sheet or panel ⌘W still closes that.
            keyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self, weak window] e in
                guard let self, let window, e.window === window, Self.isCloseKey(e) else { return e }
                if e.isARepeat { return nil } // ⌘W held down closes one tab, not all of them
                return self.windows?.closeActiveTab(self.id) == true ? nil : e
            }
            windows?.attach(window, to: id)
            let id = id
            guardClose(window)
            // Weak, as WindowChrome's observers: the window must not keep itself alive.
            observers = [
                NotificationCenter.default.addObserver(forName: NSWindow.didBecomeKeyNotification, object: window, queue: .main) { [weak self, weak window] _ in
                    MainActor.assumeIsolated {
                        if let window { self?.guardClose(window) } // (again, should SwiftUI have set its delegate anew)
                        self?.windows?.becameKey(id)
                    }
                },
                NotificationCenter.default.addObserver(forName: NSWindow.willCloseNotification, object: window, queue: .main) { [weak self] _ in
                    MainActor.assumeIsolated { self?.windows?.closed(id) }
                },
            ]
        }
    }
}

/// Where the Nearby companion's captures go (NearbyState.attach): the
/// frontmost project window, the one you used last. A capture stays with the
/// window that received it: its later `capture_status` and `capture_insert`
/// go to that window even after another comes forward (the proposal lives in
/// that window's inbox). Attached once for the app, so switching windows
/// never restarts the listener or drops a companion's connection.
final class FrontWindowCaptures: CaptureSink, DestinationProvider, @unchecked Sendable {
    @MainActor private weak var windows: ProjectWindows?
    /// The window each capture went to, by `capture_id` (main thread only).
    @MainActor private var owners: [String: WeakModel] = [:]
    struct WeakModel { weak var model: ShellModel? }

    @MainActor init(windows: ProjectWindows) { self.windows = windows }

    @MainActor func target(_ captureId: String?) -> ShellModel? {
        if let captureId, let m = owners[captureId]?.model { return m }
        return windows?.frontmost
    }

    func submit(_ envelope: RuntimeV1.Envelope<RuntimeV1.CaptureSubmit>, reply: @escaping (Data) -> Void) {
        Task { @MainActor in
            guard let m = self.target(nil) else { return reply(Self.noWindow(envelope.id)) }
            self.owners = self.owners.filter { $0.value.model != nil }
            self.owners[envelope.payload.captureId] = WeakModel(model: m)
            m.submit(envelope, reply: reply)
        }
    }

    func captureStatus(_ envelope: RuntimeV1.Envelope<NearbyV1.CaptureStatusRequest>, reply: @escaping (Data) -> Void) {
        Task { @MainActor in
            guard let m = self.target(envelope.payload.captureId) else { return reply(Self.noWindow(envelope.id)) }
            m.captureStatus(envelope, reply: reply)
        }
    }

    func captureInsert(_ envelope: RuntimeV1.Envelope<NearbyV1.CaptureInsertRequest>, reply: @escaping (Data) -> Void) {
        Task { @MainActor in
            guard let m = self.target(envelope.payload.captureId) else { return reply(Self.noWindow(envelope.id)) }
            m.captureInsert(envelope, reply: reply)
        }
    }

    func currentDestination(_ reply: @escaping (NearbyV1.Destination?) -> Void) {
        Task { @MainActor in
            guard let m = self.target(nil) else { return reply(nil) }
            m.currentDestination(reply)
        }
    }

    private static func noWindow(_ id: String?) -> Data {
        NearbyV1.errorLine(id: id, code: "unavailable", message: "no project window is open on the Mac")
    }
}
