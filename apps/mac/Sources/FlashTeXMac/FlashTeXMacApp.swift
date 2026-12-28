import AppKit
import SwiftUI
import FlashTeXAccessibility

/// A bare SwiftPM executable has no bundle, so AppKit defaults to an
/// accessory-style process with no Dock icon and, when launched from a
/// non-GUI context, no visible window. Force a regular, activated app.
final class AppDelegate: NSObject, NSApplicationDelegate {
    /// The project windows (ProjectWindows.swift): quitting checks each for unsaved edits.
    @MainActor var windows: ProjectWindows { ProjectWindows.shared }
    /// The first project window appeared and the launch hooks ran.
    var launched = false

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard Self.confirmQuit(windows.models, ask: Self.askBeforeQuitting) else { return .terminateCancel }
        windows.beginTerminating()
        return .terminateNow
    }

    /// One window's answer to the quit question.
    enum QuitAnswer: Equatable {
        /// Saved, or nothing to save: go on quitting.
        case goOn
        /// Don't Save: its edits are discarded on purpose.
        case discard
        /// Cancel (or a save that did not complete): the app stays open.
        case cancel
    }

    /// Each window with unsaved edits asks in turn (`ask`: the alert in the
    /// app), brought forward so the question names what you see; Cancel in
    /// any keeps the app open. True when every window agreed to quit.
    ///
    /// Don't Save holds that window's autosave at once: its timer would
    /// otherwise fire while a later window's question is up (the main queue
    /// is served in the modal panel's run-loop mode) and write the file, or
    /// the untitled draft the next launch then recovers (S-REVIEW on #2442).
    /// What Don't Save discards is discarded only once every window agreed:
    /// Cancel in a later window leaves the earlier ones open, so they keep
    /// their drafts and their autosave.
    @MainActor static func confirmQuit(_ models: [ShellModel], ask: (ShellModel) -> QuitAnswer) -> Bool {
        var discarded: [ShellModel] = []
        for model in models {
            switch ask(model) {
            case .goOn: continue
            case .discard:
                model.holdAutosaveForQuit()
                discarded.append(model)
            case .cancel:
                for m in discarded { m.releaseAutosaveHold() }
                return false
            }
        }
        for model in discarded {
            // Every dirty member stays recoverable next launch (DirtySnapshots.swift); nothing is written to the files.
            model.preserveDirtyBuffers(reason: "quit without saving")
            model.discardUntitledDraft() // an untitled buffer's text was discarded on purpose (UntitledDrafts.swift)
        }
        return true
    }

    /// The quit question for one window.
    @MainActor static func askBeforeQuitting(_ model: ShellModel) -> QuitAnswer {
        guard quitNeedsAsking(model) else { return .goOn }
        ProjectWindows.shared.entry(for: model)?.window?.makeKeyAndOrderFront(nil)
        let dirty = model.project.listing.filter(\.isDirty).map(\.path)
        let alert = NSAlert()
        alert.messageText = "Save changes to \(model.documentURL == nil ? "“\(UntitledDocument.title)”" : dirty.joined(separator: ", "))?"
        alert.informativeText = "Your edits since the last save will be lost if you don't save."
        alert.addButton(withTitle: "Save")
        alert.addButton(withTitle: "Don't Save")
        alert.addButton(withTitle: "Cancel")
        switch alert.runModal() {
        case .alertFirstButtonReturn:
            // Non-entry members first (their own rooted files, synchronous
            // compare-and-replace like saveTex), then the entry.
            var allSaved = true
            for path in dirty where path != model.project.entryPath {
                switch model.project.saveDocumentNow(path) {
                case .saved: continue
                case .conflict(let c):
                    model.captureNote = c.summary
                    model.resolveDocumentConflictPanel(path) // Overwrite / Reload / Keep Editing, as for the entry
                    if model.project.isDirty(path) { allSaved = false }
                case .failed(let why): allSaved = false; model.captureNote = why
                }
            }
            if model.project.isDirty(model.project.entryPath) {
                if model.activePath != model.project.entryPath { model.project.switchDocument(to: model.project.entryPath, passive: true) }
                if !model.saveTex() {
                    allSaved = false
                    // The rooted save helper reported an on-disk conflict: resolve it first.
                    if model.files.conflict != nil { model.resolveConflictPanel() }
                }
            }
            return allSaved && !model.project.anyDirty ? .goOn : .cancel
        case .alertSecondButtonReturn: return .discard
        default: return .cancel
        }
    }

    /// Whether quitting must ask about `model`'s unsaved edits. A background
    /// autosave in flight is settled first (its reply waited for, as the
    /// main-thread save was): the question names only edits that are really
    /// unsaved, and Don't Save never answers it while a save it doesn't know
    /// about is still writing them.
    @MainActor static func quitNeedsAsking(_ model: ShellModel) -> Bool {
        model.commitComposition()
        model.files.settleBackgroundSaves()
        return model.project.anyDirty && (model.documentURL != nil || !model.activeText.isEmpty)
    }

    /// Held for the app's lifetime: without it App Nap and timer coalescing
    /// quantize the main run loop of a backgrounded window to ~30 ms turns, so
    /// a compile result that arrived in 1 ms waited a whole turn to be applied
    /// (measured with the typing bench of the time: fixture keystroke->paint p50 80 ms).
    private var liveActivity: NSObjectProtocol?

    /// Coming back to the app rechecks the document on disk (external edits
    /// become an explicit conflict state, never a silent overwrite).
    func applicationDidBecomeActive(_ notification: Notification) {
        for model in windows.models { Task { @MainActor in await model.refreshDiskStatus() } }
    }

    /// Files opened from outside before the first window appeared (a
    /// launch by a double-click in Finder): `launch` opens them into it.
    private(set) var pendingOpen: [URL] = []

    /// The files waiting for the first window, handed over once.
    func takePendingOpen() -> [URL] { defer { pendingOpen = [] }; return pendingOpen }

    /// Takes the open-documents Apple event (Finder, Open With, the Dock,
    /// `open -a`) before NSApplication does: answered by SwiftUI, it opened
    /// an empty window of its own and never the file (#2578).
    func applicationWillFinishLaunching(_ notification: Notification) {
        NSAppleEventManager.shared().setEventHandler(self, andSelector: #selector(handleOpenDocuments(_:withReplyEvent:)),
                                                     forEventClass: AEEventClass(kCoreEventClass), andEventID: AEEventID(kAEOpenDocuments))
    }

    @objc func handleOpenDocuments(_ event: NSAppleEventDescriptor, withReplyEvent reply: NSAppleEventDescriptor) {
        openFromOutside(ExternalOpen.fileURLs(in: event))
    }

    func application(_ application: NSApplication, open urls: [URL]) { openFromOutside(urls.filter(\.isFileURL)) }

    /// Opens files from outside the app (ExternalOpen.swift); held until the
    /// first window is up when the app is still launching.
    func openFromOutside(_ urls: [URL]) {
        guard !urls.isEmpty else { return }
        guard launched else { pendingOpen += urls; return }
        MainActor.assumeIsolated { windows.openExternalInBackground(urls) }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.regular)
        liveActivity = ProcessInfo.processInfo.beginActivity(
            options: [.userInitiatedAllowingIdleSystemSleep, .latencyCritical],
            reason: "Live LaTeX preview follows every keystroke")
        // Automation launches (validation suites, launch-check) must never steal
        // keyboard focus from a person typing at the machine.
        if ProcessInfo.processInfo.environment["FLASHTEX_NO_ACTIVATE"] != "1" {
            NSApp.activate(ignoringOtherApps: true)
            NSApp.windows.first?.makeKeyAndOrderFront(nil)
        } else {
            NSApp.windows.first?.orderBack(nil)
        }
        // Automation: place the main window at an explicit screen frame
        // ("x,y,w,h" in screen points) so evidence captures by window id are
        // not cropped by a restored off-screen frame.
        if let spec = ProcessInfo.processInfo.environment["FLASHTEX_WINDOW_FRAME"], let frame = Self.windowFrame(spec) {
            Self.applyWindowFrame(frame, attempt: 0)
        }
    }

    /// `FLASHTEX_WINDOW_FRAME`'s "x,y,w,h" (screen points), nil unless four numbers.
    static func windowFrame(_ spec: String) -> NSRect? {
        let p = spec.split(separator: ",").compactMap { Double($0.trimmingCharacters(in: .whitespaces)) }
        guard p.count == 4, p[2] > 0, p[3] > 0 else { return nil }
        return NSRect(x: p[0], y: p[1], width: p[2], height: p[3])
    }

    /// The window the frame hook places: the first project window only,
    /// never another window that happens to be first (an early launch has a
    /// 500×500 helper window before SwiftUI makes the main one).
    @MainActor static func mainWindow(in windows: [NSWindow], projects: ProjectWindows? = nil) -> NSWindow? {
        let project = Set((projects ?? .shared).entries.compactMap { $0.window.map(ObjectIdentifier.init) })
        return windows.first { project.contains(ObjectIdentifier($0)) && $0.contentView != nil }
    }

    /// Applies the frame once the main window exists, after SwiftUI restored
    /// its saved frame (so the hook wins), and again until it holds: a large
    /// project's open can create or restore the window seconds after launch.
    /// Waits up to 2 min: a heavily loaded machine (load averages of 100–190
    /// were seen) can take that long to make the main window.
    private static func applyWindowFrame(_ frame: NSRect, attempt: Int, checksLeft: Int = 8) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
            guard attempt < 240 else { FlashTeXLog.write("window frame: no main window after 120 s"); return }
            guard let w = mainWindow(in: NSApp.windows) else { applyWindowFrame(frame, attempt: attempt + 1); return }
            if w.frame != frame {
                w.setFrame(frame, display: true)
                // Once: AppKit may constrain the frame to the screen, so it can differ on every check.
                if checksLeft == 8 { FlashTeXLog.write("window frame: \(NSStringFromRect(w.frame)) after \(Double(attempt + 1) * 0.5) s") }
            }
            // Re-checked for a few seconds: a later restoration may move it again.
            if checksLeft > 0 { applyWindowFrame(frame, attempt: attempt + 1, checksLeft: checksLeft - 1) }
        }
    }

    /// The app stays open without a window, as Mac document apps do.
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { false }

    /// A click on the Dock icon with no project open brings a new document.
    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows: Bool) -> Bool {
        !windows.reopenWithDocument()
    }
}

@main
struct FlashTeXMacApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    /// The project windows (ProjectWindows.swift): each has its own model,
    /// engine session and host. The first is the untitled document.
    @State private var windows = ProjectWindows.shared
    @StateObject private var nearby = NearbyState()
    @Environment(\.openWindow) private var openWindow

    init() { ProjectWindows.ignoreSavedWindows() }

    var body: some Scene {
        // One window per project, by id; the app opens them itself
        // (`ProjectWindows.open`) and reopens them at launch.
        WindowGroup("FlashTeX", for: ProjectWindowID.self) { $id in
            ProjectWindowRoot(id: id, windows: windows)
                .environmentObject(nearby) // Captures inspector: status pill, pairing code (CaptureInbox.swift)
                .frame(minWidth: DS.Layout.windowMinWidth, minHeight: DS.Layout.windowMinHeight) // usable from 640pt (half of a 1280pt screen): below three columns the preview collapses to a toggle
                .onAppear { if !appDelegate.launched { appDelegate.launched = true; launch(model: windows.model(for: id)) } }
        } defaultValue: { ProjectWindowID() }
        // VS Code's DEFAULT_WORKSPACE_WINDOW_SIZE (brief §4), or what a smaller screen has; the saved frame wins afterwards
        .defaultSize(width: min(1440, NSScreen.main?.visibleFrame.width ?? 1440), height: min(900, NSScreen.main?.visibleFrame.height ?? 900))
        .windowToolbarStyle(.unifiedCompact(showsTitle: false)) // the ~35pt IDE title bar; WindowChrome.swift makes it transparent
        // The menu bar is part of the App scene graph: any model property a
        // command reads re-evaluates the whole scene when it changes, and SwiftUI
        // then re-reads every window's root preferences (toolbar, title…) —
        // `AppKitWindowController.updateRootView` was ~20 % of the main thread
        // while typing (FT-071 sample) because the old engine's result was
        // read here per reply. Commands read the change-only mirrors instead.
        // They act on the key project window's model (`@FocusedValue`), else
        // on the last key one's (ProjectWindows.commandTarget).
        .commands { ProjectCommands(windows: windows, openWindow: openWindow) }
        .commands { ProjectCommandsMore(windows: windows) }
        Window("Nearby Companion", id: "nearby") {
            NearbyView().environmentObject(nearby).environment(windows.commandTarget(focused: nil))
        }
        .windowResizability(.contentSize)
        Window("Accessibility Help", id: AccessibilityHelpView.windowID) {
            AccessibilityHelpView(captionColor: DS.Colors.textSecondary) // FlashTeXAccessibility: focus order, VoiceOver notes, command table
        }
        Settings { SettingsRootView().environment(windows.commandTarget(focused: nil)) } // SettingsView.swift (⌘,)
    }

    /// Once per launch, with the first window's model: automation hooks,
    /// the companion, the update check.
    private func launch(model: ShellModel) {
        windows.readRecents() // File > Open Recent
        nearby.attach(sink: windows.captures, destinations: windows.captures) // the frontmost project window (ProjectWindows.swift)
        TypingBench.shared.install(model: model)
        EngineV3Bench.startIfConfigured(model: model) // FLASHTEX_V3_BENCH (EngineV3Bench.swift)
        EngineV3PageCapture.startIfConfigured(model: model) // FLASHTEX_V3_CAPTURE_OUT (evidence)
        LiveShareAutomation.startIfConfigured(model: model) // FLASHTEX_LIVE_SHARE_HOST / _JOIN_FILE (LiveShareAutomation.swift)
        // FLASHTEX_OPEN=<file.tex or folder>: open it at launch (scripts/run-mac-dev.sh).
        if let open = ProcessInfo.processInfo.environment["FLASHTEX_OPEN"], !open.isEmpty, ProcessInfo.processInfo.environment["FLASHTEX_V3_BENCH"] == nil {
            windows.open(URL(fileURLWithPath: (open as NSString).expandingTildeInPath), from: model) // this first window: it holds nothing yet
        }
        // The windows the last run had open (ProjectWindows.restore), unless
        // this launch was told what to open.
        if windows.showWindow == nil { windows.showWindow = { [openWindow] in openWindow(value: $0) } }
        // Files the app was launched to open (a double-click in Finder):
        // the first fills this window; then nothing else is reopened, as
        // for FLASHTEX_OPEN, so the file you opened is the window in front.
        let external = appDelegate.takePendingOpen()
        if !external.isEmpty { windows.openExternal(external) }
        else if ProjectWindows.restoresWindows() { windows.restore(windows.savedRestorable(), first: model) }
        // A paired iPad reconnects at launch without opening any window (mac-capture-fluid).
        if CaptureInboxFeature.autoAdvertise(pairs: nearby.pairs.count) { nearby.startAdvertising() }
        // Automation: open a secondary window at launch for evidence captures.
        if ProcessInfo.processInfo.environment["FLASHTEX_SHOW_PALETTE"] == "1" { model.commandPaletteShown = true } // evidence captures of the command palette
        // Evidence captures of the completion list: place the caret after the
        // first occurrence of the given text and open the list (⌃Space) once
        // the window is up, exactly as a keystroke would.
        if let needle = ProcessInfo.processInfo.environment["FLASHTEX_SHOW_COMPLETION"], !needle.isEmpty {
            DispatchQueue.main.asyncAfter(deadline: .now() + 2.5) {
                guard let tv = TypingBenchDriver.findTextView(in: NSApp.windows.compactMap(\.contentView)) else { return }
                let r = (tv.string as NSString).range(of: needle)
                guard r.location != NSNotFound else { return }
                tv.window?.makeFirstResponder(tv)
                tv.setSelectedRange(NSRange(location: r.location + r.length, length: 0))
                tv.scrollRangeToVisible(tv.selectedRange())
                if let e = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: .control, timestamp: ProcessInfo.processInfo.systemUptime,
                                            windowNumber: tv.window?.windowNumber ?? 0, context: nil, characters: " ",
                                            charactersIgnoringModifiers: " ", isARepeat: false, keyCode: 49) {
                    tv.keyDown(with: e)
                }
            }
        }
        if let id = ProcessInfo.processInfo.environment["FLASHTEX_OPEN_WINDOW"], ["nearby", AccessibilityHelpView.windowID].contains(id) { openWindow(id: id) }
        // Opt-in background update check (Settings > Updates; off by
        // default): once per 24 h, quiet unless a newer release exists.
        // Never during automation launches.
        if ProcessInfo.processInfo.environment["FLASHTEX_NO_ACTIVATE"] != "1" {
            DispatchQueue.main.asyncAfter(deadline: .now() + 5) { UpdatePresenter.shared.automaticCheckAfterLaunch() }
        }
    }
}

/// The menu bar's commands (the first of two builders: SwiftUI's
/// CommandsBuilder takes at most ten children).
struct ProjectCommands: Commands {
    let windows: ProjectWindows
    let openWindow: OpenWindowAction
    @FocusedValue(\.shellModel) private var focused
    /// The key project window's model, else the last key one's.
    private var model: ShellModel { windows.commandTarget(focused: focused) }

    var body: some Commands {
        NavigationCommands(model: model) // Navigation.swift: Navigate menu
        DiagnosticsCommands(model: model) // DiagnosticsPanel.swift: Edit > Copy Diagnostics as Text (⌘⌥C)
        Group {
            FindCommands(model: model) // EditorFind.swift: Edit > Find submenu (⌘F, ⌥⌘F, ⇧⌘F, ⌘G, ⇧⌘G, ⌘E, ⌘J)
            EditorMenuCommands(model: model) // EditorMenu.swift: one Editor menu (line commands + Change Environment…)
        }
        CommandGroup(after: .toolbar) {
            // The PDF as slides, with a speaker's window (Presentation.swift).
            Button("Present") { Presentation.shared.present(model) }
                .keyboardShortcut("p", modifiers: [.command, .control])
                .disabled(!model.exportAvailable || Presentation.shared.show != nil)
            Button("Present from This Page") { Presentation.shared.present(model, at: model.engineV3.visiblePage) }
                .disabled(!model.exportAvailable || Presentation.shared.show != nil)
            Divider()
            Toggle("Show Preview Debug Status", isOn: Binding(get: { model.previewDebugStatus }, set: { model.previewDebugStatus = $0 }))
                .help("Show the compile status word, provisional-rendering note, display-list identity line and display-list diagnostics in the preview pane (off by default).")
            // Classic or Unicode, kept in flashtex.toml (ProjectMode.swift).
            Menu("Mode for This Document") { ModeMenuItems(model: model) }
            // Chapter focus (EngineV3FocusChapter.swift): \includeonly the active chapter.
            Toggle("Focus Preview on This Chapter", isOn: Binding(get: { model.engineV3.focus.isActive },
                                                                  set: { $0 ? model.focusPreview() : model.showWholeDocument() }))
                .disabled(!model.engineV3.focus.isActive && model.focusChapter(for: model.activePath) == nil)
        }
        CommandGroup(after: .sidebar) {
            // View menu (mac-ui-redesign): the command palette lists every
            // AccessibilityCommand with its shortcut (CommandPalette.swift);
            // the Problems panel is the bottom diagnostics panel (ProblemsPanel.swift).
            Button("Command Palette…") { model.commandPaletteShown.toggle() }
                .keyboardShortcut("p", modifiers: [.command, .shift])
                .disabled(model.sheetIsOpen)
            Divider()
            Button("Toggle Project") { model.toggleSidebar(.project) } // WorkspaceSplit.swift
            Button("Toggle Outline") { model.toggleSidebar(.outline) }
            Button("Toggle Preview") { model.togglePreview() }
            Button("Toggle Problems") { model.problemsVisible.toggle() }
                .keyboardShortcut("m", modifiers: [.command, .shift])
            Button("Toggle Captures") { model.captureInboxVisible.toggle() } // CaptureInbox.swift
                .keyboardShortcut("i", modifiers: [.command, .shift])
            Button("Toggle Vim Keybindings") { EditorPreferences.shared.vimKeybindings.toggle() } // VimMode.swift: modal editing in the source editor
                .keyboardShortcut("v", modifiers: [.control, .command])
            Divider()
            // Preview zoom (PreviewZoom.swift): multiplier over fit-to-width.
            Button("Zoom In") { model.previewZoomIn() }
                .keyboardShortcut("=")
            Button("Zoom Out") { model.previewZoomOut() }
                .keyboardShortcut("-")
            Button("Actual Size") { model.previewActualSize() }
                .keyboardShortcut("0")
            Button("Fit Width") { model.previewFitWidth() }
                .keyboardShortcut("9")
            Button("Fit Page") { model.previewFitPage() }
                .keyboardShortcut("9", modifiers: [.command, .shift])
            Button("Toggle Dark Preview") { model.darkPreview.toggle() } // the pages only; exports are unaffected
            Divider()
            // Editor text size: EditorPreferences.fontSize (8…36 pt).
            Button("Increase Editor Font Size") { model.increaseEditorFontSize() }
                .keyboardShortcut("=", modifiers: [.command, .option])
            Button("Decrease Editor Font Size") { model.decreaseEditorFontSize() }
                .keyboardShortcut("-", modifiers: [.command, .option])
            Button("Reset Editor Font Size") { model.resetEditorFontSize() }
                .keyboardShortcut("0", modifiers: [.command, .option])
        }
        CommandGroup(after: .help) {
            Button("FlashTeX Accessibility Help") { openWindow(id: AccessibilityHelpView.windowID) }
        }
        CommandGroup(after: .pasteboard) {
            Divider()
            Button("Re-indent Lines") { model.changeText(.reindentLines) { EditorIndentationAction.reindentLines() } }
                .disabled(model.sheetIsOpen)
                .keyboardShortcut("i", modifiers: [.control])
            Button("Re-indent Document") { model.changeText(.reindentDocument) { EditorIndentationAction.reindentDocument() } }
                .disabled(model.sheetIsOpen)
            Divider()
            // Wrap the selection in a command (ShellModel+EditorNavigation.swift):
            // \textbf / \emph / \underline, \mathbf / \mathit in math mode.
            // ⌘B is Compile (File), so bold takes ⌘⇧B.
            Button("Bold") { model.changeText(.boldSelection) { model.wrapSelectionBold() } }
                .disabled(model.sheetIsOpen)
                .keyboardShortcut("b", modifiers: [.command, .shift])
            Button("Emphasize") { model.changeText(.emphasizeSelection) { model.wrapSelectionEmphasis() } }
                .disabled(model.sheetIsOpen)
                .keyboardShortcut("i")
            Button("Underline") { model.changeText(.underlineSelection) { model.wrapSelectionUnderline() } }
                .disabled(model.sheetIsOpen)
                .keyboardShortcut("u")
            Button("Wrap Selection in Command…") { model.changeText(.wrapInCommand) { model.presentWrapInCommand() } }
                .disabled(model.sheetIsOpen)
                .keyboardShortcut("w", modifiers: [.command, .option]) // ⌘⇧W is Wrap Selection in Environment (Navigate)
            Divider()
            Button("Restore Discarded Buffer") { model.changeText(.restoreDiscardedBuffer) { _ = model.restoreDiscardedBuffer() } }
                .disabled(model.recoverableBuffer == nil || model.sheetIsOpen)
        }
        CommandGroup(replacing: .newItem) {
            Button("New Document") { openWindow(value: windows.newWindow()) } // ProjectWindows.swift: an untitled document in its own window
                .keyboardShortcut("n")
            Button("New Project…") { model.scaffold.presentNewProject() } // ProjectScaffoldViews.swift
                .keyboardShortcut("n", modifiers: [.command, .option]) // ⌘⇧N is Nearby Companion
                .disabled(model.sheetIsOpen)
            Button("New File…") { model.scaffold.presentNewFile() }
                .keyboardShortcut("n", modifiers: [.command, .control])
                .disabled(model.project.projectRoot == nil)
                .disabled(model.sheetIsOpen)
            Button("Open LaTeX File…") { model.openTexPanel() } // also a project folder: its flashtex.toml names the entry (ProjectManifest.swift)
                .keyboardShortcut("o")
            OpenRecentMenu(windows: windows, model: model) // ProjectWindows.swift
            LiveShareMenuItems(model: model) // LiveShareViews.swift: Start/Join/Leave Live Share Session, while Settings > Live Share is on
            Divider()
            Button("Save") { model.saveTexInteractive() }
                .keyboardShortcut("s")
            Button("Save As…") { model.saveTexAsInBackground() }
                .keyboardShortcut("s", modifiers: [.command, .shift])
            Button("Reload From Disk…") { model.reloadFromDiskInteractive() }
                .disabled(model.documentURL == nil || model.sheetIsOpen)
            if model.canResolveDiskConflict { // the entry's conflict or the active member's
                Button("Resolve On-Disk Conflict…") { model.resolveConflictPanel() }
            }
            if !model.files.offeredSnapshots.isEmpty {
                Button("Restore Unsaved Snapshot…") { model.restoreDirtySnapshotsInteractive() } // DirtySnapshots.swift
                    .disabled(model.sheetIsOpen)
            }
            Divider()
            Button("Rename…") { model.scaffold.presentRename(model.activePath) } // ProjectScaffoldViews.swift
                .disabled(model.project.projectRoot == nil || model.activePath == model.menuEntryPath)
                .disabled(model.sheetIsOpen)
            Button("Move To…") { model.scaffold.presentMove(model.activePath) } // ProjectMove.swift (no key: the tree drags too)
                .disabled(model.project.projectRoot == nil || model.activePath == model.menuEntryPath) // change-only mirror: `entryPath` reads `documents`
                .disabled(model.sheetIsOpen)
            Button("Show in Finder") { model.showActiveDocumentInFinder() } // RevealInFinder.swift
                .keyboardShortcut("r", modifiers: [.command, .option])
                .disabled(model.project.projectRoot == nil)
            Menu("Project") {
                // The project manifest (ProjectManifest.swift): writes the
                // commented template next to the entry and opens it.
                Button("Create flashtex.toml…") { Task { await model.manifest.createManifestInteractive() } }
                    .disabled(model.project.projectRoot == nil || model.manifest.exists)
                // The project's `[fonts]` table as a sheet (ProjectFonts.swift).
                Button("Project Fonts…") { model.projectFonts.present() }
                    .disabled(model.project.projectRoot == nil)
                    .disabled(model.sheetIsOpen)
                // Packages the compiler could not find (ProjectPackages.swift):
                // the consent sheet, on demand; it also appears after a compile.
                Button("Fetch Missing Packages…") { model.projectPackages.present() }
                    .disabled(model.project.projectRoot == nil)
                    .disabled(model.sheetIsOpen)
            }
            Menu("Captures") { CaptureMenuItems(model: model, openWindow: openWindow) }
            Divider()
            // The editor's text against an earlier version, marked (CompareVersions.swift).
            Button("Compare With…") { model.compareWith() }
                .disabled(!model.compareAvailable)
                .disabled(model.sheetIsOpen)
            // The active file's earlier saved texts (VersionHistorySheet.swift).
            Button("Version History…") { model.showVersionHistory() }
                .disabled(model.historyURL == nil)
                .disabled(model.sheetIsOpen)
            // What TeX does not say before a paper goes out (ProofreadSheet.swift).
            Button("Check Before Submitting…") { model.checkBeforeSubmitting() }
                .disabled(!model.proofreadAvailable)
                .disabled(model.sheetIsOpen)
            Menu("Export") {
                // The PDF pdflatex would write (ExactPDFExport.swift); File >
                // Print… prints exactly these bytes.
                Button("Export PDF…") { model.exportPDF() }
                    .keyboardShortcut("e", modifiers: [.command, .shift])
                    .disabled(!model.exportAvailable) // the engine's export (ShellModel.exportAvailable)
                    .disabled(model.sheetIsOpen)
                // The paper as a tagged PDF for screen readers (AccessiblePDFSheet.swift).
                Button("Export Accessible PDF…") { model.exportAccessiblePDF() }
                    .disabled(!model.accessiblePDFAvailable)
                    .disabled(model.sheetIsOpen)
                // The paper to read on a screen (WebExportSheet.swift).
                Button("Export as Web Page or E-Book…") { model.exportWebPage() }
                    .disabled(!model.webExportAvailable)
                    .disabled(model.sheetIsOpen)
                // The paper's source as an archive for arXiv or a journal (PackageSubmission.swift).
                Button("Package for Submission…") { model.packageForSubmission() }
                    .disabled(!model.packageAvailable)
                    .disabled(model.sheetIsOpen)
            }
            Divider()
            Button("Compile") { model.compileCommand() } // the engine (EngineV3Session)
                .keyboardShortcut("b")
                .disabled(!model.canCompile)
            Button("Stop Compile") { model.engineV3.stopCompile() } // engine v3: end a compile that runs too long (EngineV3Session)
                .keyboardShortcut(".")
                .disabled(!model.engineV3Enabled || !model.engineV3.compiling)
            Button("Clear Auxiliary Files and Recompile") { model.engineV3.clearAuxiliaryFilesAndRecompile(model: model) } // .aux/.toc/… a bad run left (#2793)
                .disabled(!model.engineV3Enabled)
            Button("Show TeX Log") { model.engineV3.showTeXLog() } // engine v3: the last compile's .log (gap A21)
                .disabled(!model.engineV3Enabled)
        }
    }
}

/// File > Captures: drawings and photos from an iPad or iPhone.
private struct CaptureMenuItems: View {
    let model: ShellModel
    let openWindow: OpenWindowAction

    var body: some View {
        Button("Nearby Companion…") { openWindow(id: "nearby") }
            .keyboardShortcut("n", modifiers: [.command, .shift])
        Button("Pin Insertion Point") { model.pinAnchorAtCaret() }
            .keyboardShortcut("p", modifiers: [.command, .option]) // ⌘⇧P is the command palette (View)
        Button("Convert Capture") { model.convertLatestCapture() } // ⌘G / ⌘⇧G are Find Next / Previous (EditorFind.swift)
            .keyboardShortcut("g", modifiers: [.command, .option])
            .disabled(model.latestConvertibleCapture == nil)
        Button("Open Capture Proposal…") { model.openProposalPanel() }
            .disabled(model.sheetIsOpen)
        Button("Submit Sample Capture…") { model.submitSampleCapturePanel() }
            .keyboardShortcut("u", modifiers: [.command, .shift])
            .disabled(!model.bridgeAttached)
        Divider()
        if model.bridgeAttached {
            Button("Turn Off Conversion") { model.detachBridge() }
            Button("Check Capture Connection") { Task { await model.retryBridgeReconciliation() } }
        } else {
            Button("Turn On Conversion") { model.attachDiscoveredBridge() }
        }
        if model.bridge?.pendingTransaction != nil {
            Button("Retry Capture Delivery") { model.retryBridgeReceipt() }
        }
    }
}

struct ProjectCommandsMore: Commands {
    let windows: ProjectWindows
    @FocusedValue(\.shellModel) private var focused
    private var model: ShellModel { windows.commandTarget(focused: focused) }

    var body: some Commands {
        // Separate `.commands` so this is not an 11th child of the builder
        // above (SwiftUI's CommandsBuilder limit). Replaces the system Print
        // that would otherwise print the editor view.
        CommandGroup(replacing: .printItem) {
            Button("Print…") { model.printDocument() }
                .keyboardShortcut("p")
                .disabled(!PrintController.documentEnabled(model)) // change-only mirrors (see PrintController)
                .help(PrintController.documentHelp(model))
            Button("Print Source…") { model.printSource() }
                .disabled(!PrintController.sourceEnabled(model))
                .help(PrintController.sourceHelp(model))
        }
        // File › Close (SwiftUI's `.saveItem` group holds the system Close):
        // the menu item and ⌘W both close the active tab first (#3047);
        // Close Window closes the window whatever tabs are open (⇧⌘W and
        // ⌥⌘W are the Wrap Selection commands, so it has no key).
        CommandGroup(replacing: .saveItem) {
            Button("Close") { windows.closeCommand(in: NSApp.keyWindow) }
                .keyboardShortcut("w")
            Button("Close Window") { NSApp.keyWindow?.performClose(nil) }
        }
        CommandGroup(replacing: .appInfo) {
            // The standard About panel with the GPL source offer in its credits (AboutPanel.swift, #1806).
            Button("About FlashTeX") { AboutPanel.show() }
        }
        CommandGroup(after: .appInfo) {
            // FlashTeX menu, after About (UpdateChecker.swift, #694 slice 1):
            // asks GitHub Releases, shows version + notes, Download opens the
            // release page. Nothing is downloaded or installed.
            Button("Check for Updates…") { UpdatePresenter.shared.checkForUpdatesInteractive() }
        }
    }
}
