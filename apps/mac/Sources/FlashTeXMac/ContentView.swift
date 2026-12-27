import SwiftUI
import FlashTeXProtocol
import FlashTeXAccessibility

/// The main window: an IntelliJ-style tool-window shell built flat
/// (design-principles §4) — a left icon rail that toggles the tool column
/// (WorkspaceSidebar.swift: Project tree, and the Outline, which ships
/// collapsed), the document tabs + editor and the preview side by side, the
/// Problems panel underneath (ProblemsPanel.swift), and a full-width status
/// bar. Regions are separated by hairlines and a slight tonal shift, never
/// by distinct region backgrounds. The single title bar carries every
/// resting control as pinned icon-only items — Compile and the palette
/// leading, the preview controls and Export trailing (IDEToolbar.swift;
/// owner direction on #653 supersedes the old three-chip budget). Every
/// action here is an existing model operation; View > Command Palette…
/// (⌘⇧P) lists every command of the accessibility table
/// (CommandPalette.swift).
struct ContentView: View {
    @Environment(ShellModel.self) var model
    @EnvironmentObject private var nearby: NearbyState

    var body: some View {
        let _ = ViewBodyProbe.note("ContentView") // KeystrokeInvalidationTests
        @Bindable var model = model
        VStack(spacing: 0) {
            // The single title-bar control row, in the traffic lights' own
            // region (TitleBar.swift; the safe-area ignore below lets it
            // occupy the transparent title bar).
            TitleBarRow()
            HStack(spacing: 0) {
                ToolRail(projectVisible: model.projectVisible, outlineVisible: model.outlineVisible)
                // The structural splits are AppKit (WorkspaceSplit.swift):
                // sidebar | editor | preview over the Problems panel, with
                // real minimums, drag, persistence and the narrow-layout
                // collapse. Split state follows the workspace flags.
                WorkspaceSplitPane(nearby: nearby,
                                   projectVisible: model.projectVisible,
                                   outlineVisible: model.outlineVisible,
                                   problemsVisible: model.problemsVisible,
                                   narrowPreviewShown: model.narrowPreviewShown,
                                   previewHidden: model.previewHidden,
                                   sidebarForced: model.sidebarForced)
            }
            // The status bar spans the full width, rail included (VS Code),
            // with no separator above it (Islands: status bar border
            // transparent — the chrome tone alone separates it).
            StatusBar()
        }
        .ignoresSafeArea(.container, edges: .top) // the title-bar row occupies the transparent title bar region
        .background(WindowChromeConfigurator()) // transparent title bar, hidden title, height-only toolbar (WindowChrome.swift)
        .background(DS.Colors.surfaceSecondary.ignoresSafeArea()) // one chrome surface up into the title bar
        .modifier(HideToolbarBackground())
        .inspector(isPresented: $model.captureInboxVisible) { // Captures (CaptureInbox.swift): View > Captures, ⌘⇧I
            CaptureInboxPanel(inbox: model.captureInbox).inspectorColumnWidth(min: DS.Layout.inspectorMinWidth, ideal: DS.Layout.inspectorIdealWidth, max: DS.Layout.inspectorMaxWidth)
        }
        .modifier(CommandPalettePresenter()) // PalettePanel.swift
        .alert("The mode was not changed", isPresented: Binding(get: { model.modeSwitchFailure != nil }, set: { if !$0 { model.modeSwitchFailure = nil } })) {
            Button("OK", role: .cancel) { model.modeSwitchFailure = nil }
        } message: { Text(model.modeSwitchFailure ?? "") } // ProjectMode.swift: a refused mode switch
        .sheet(isPresented: Binding(get: { model.projectFonts.shown }, set: { model.projectFonts.shown = $0 })) { ProjectFontsSheet().environment(model) } // File > Project > Project Fonts… (ProjectFonts.swift)
        .sheet(isPresented: Binding(get: { model.projectPackages.shown }, set: { model.projectPackages.shown = $0 })) { ProjectPackagesSheet().environment(model) } // the package consent sheet (ProjectPackages.swift)
        .alert(EngineV3Biber.consentText + ".", isPresented: Binding(get: { model.engineV3.biberConsentShown }, set: { model.engineV3.biberConsentShown = $0 })) { // biber with no TeX Live (EngineV3Bundle.swift)
            Button("Download") { model.engineV3.answerBiberConsent(true) }
            Button("Not Now", role: .cancel) { model.engineV3.answerBiberConsent(false) }
        }
        .sheet(isPresented: Binding(get: { model.engineV3.bundleConsentShown }, set: { model.engineV3.bundleConsentShown = $0 })) { EngineV3BundleSheet().environment(model) } // the TeX files download consent (EngineV3Bundle.swift)
        .sheet(isPresented: Binding(get: { model.liveShare.sheetShown }, set: { model.liveShare.sheetShown = $0 })) { LiveShareSheet().environment(model) } // Live Share: invitation, approvals, participants (LiveShareViews.swift)
        .sheet(isPresented: Binding(get: { model.liveShare.joinSheetShown }, set: { model.liveShare.joinSheetShown = $0 })) { LiveShareJoinSheet().environment(model) } // File > Join Live Share Session…
        .modifier(EditorNavigationSheets()) // Rename / Wrap / Change Environment… / Go to Symbol… / Go to Line (ShellModel+EditorNavigation.swift)
    }
}

/// macOS 15's declarative half of the transparent title bar; the pre-15
/// fallback is `NSWindow.titlebarAppearsTransparent` (WindowChrome.swift),
/// which macOS 14 windows get from the same configurator.
private struct HideToolbarBackground: ViewModifier {
    func body(content: Content) -> some View {
        if #available(macOS 15, *) {
            content.toolbarBackgroundVisibility(.hidden, for: .windowToolbar)
        } else {
            content
        }
    }
}

/// The left icon rail (IntelliJ tool-window stripe, one notch calmer): one
/// icon per tool window, toggling it. Selected = accent icon on a selection
/// pill; the bottom group holds the bottom panel's toggle. Every button is a
/// real button with a spoken name and a shortcut in its tooltip.
private struct ToolRail: View {
    @Environment(ShellModel.self) var model
    let projectVisible: Bool
    let outlineVisible: Bool

    var body: some View {
        let _ = ViewBodyProbe.note("ToolRail") // KeystrokeInvalidationTests
        @Bindable var model = model
        VStack(spacing: DS.Space.s) {
            RailButton(icon: "folder", label: "Project", isOn: sidebar(.project, projectVisible),
                       help: "Show or hide the project tree")
            RailButton(icon: "list.bullet.indent", label: "Outline", isOn: sidebar(.outline, outlineVisible),
                       help: "Show or hide the outline of the active document")
            Spacer()
            RailButton(icon: "exclamationmark.triangle", label: "Problems", isOn: $model.problemsVisible,
                       help: "Show or hide the Problems panel (⌘⇧M)")
        }
        .padding(.vertical, DS.Space.m)
        .frame(width: DS.Layout.railWidth)
        .frame(maxHeight: .infinity)
        .background(DS.Colors.surfaceSecondary)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Tool windows")
    }

    /// A sidebar section's button: off while the sidebar gave its width to
    /// the preview, and then pressing it shows the section anyway.
    private func sidebar(_ section: SidebarSection, _ visible: Bool) -> Binding<Bool> {
        Binding(get: { visible && !model.sidebarYielded }, set: { _ in model.toggleSidebar(section) })
    }
}

private struct RailButton: View {
    let icon: String
    let label: String
    @Binding var isOn: Bool
    let help: String
    @State private var hovering = false

    var body: some View {
        Button { isOn.toggle() } label: {
            Image(systemName: icon)
                .font(DS.Fonts.railIcon)
                .foregroundStyle(isOn ? DS.Colors.accentSelection : DS.Colors.textSecondary)
                .frame(width: DS.Size.railButton, height: DS.Size.railButton)
                .background(
                    isOn ? DS.Colors.accentSelection.opacity(DS.State.badgeFillOpacity)
                         : hovering ? DS.Colors.textPrimary.opacity(DS.State.hoverOpacity) : .clear,
                    in: RoundedRectangle(cornerRadius: DS.Radius.tab))
        }
        .buttonStyle(PressableStyle())
        .onHover { hovering = $0 }
        .help(help)
        .accessibilityLabel(label)
        .accessibilityAddTraits(isOn ? .isSelected : [])
    }
}

// MARK: pieces
//
// Each pane is its own view reading the model from the environment, so
// `@Observable` tracking scopes invalidation: a keystroke (documents,
// editorRevision, caret) re-evaluates EditorPane only, the status bar follows
// throttled mirrors (ShellChrome) and caret-driven tasks read the caret in
// zero-size children (IsolatedTask); a compile result the status bar,
// PreviewPane and ProblemsPanel; bridge traffic the bridge bar only.
// KeystrokeInvalidationTests pins the keystroke half.

struct EditorPane: View {
    @Environment(ShellModel.self) var model
    /// Gutter line numbers: Settings > Themes, also Vim's `:set nu` / `:set nonu`
    /// (VimMode.swift); on by default (EditorPreferences.showLineNumbers).
    @Bindable private var preferences: EditorPreferences = .shared

    var body: some View {
        let _ = ViewBodyProbe.note("EditorPane") // KeystrokeInvalidationTests
        @Bindable var model = model
        // Live Share: the session file this buffer is (nil outside a session);
        // `generation` changes when a session starts, ends or opens its project.
        let _ = model.liveShare.generation
        let liveShareLink = model.liveShare.link(for: model.activePath)
        // The document this editor shows. Its text is read and written by ID,
        // not as "the active tab's": the view can lag a switch by an update.
        let document = model.editorDocumentIdentity
        VStack(spacing: 0) {
            // Switching goes through ProjectDocuments so each document's
            // caret/selection is kept and a pending insertion is never
            // applied to the wrong buffer (ProjectDocuments.swift).
            // No line under the strip: tab strip and editor share one
            // surface (Islands); the active tab's underline marks the edge.
            DocumentTabBar()
            // A package input opened from a virtual path (a `texinputs`
            // directory outside the root, a resolved package) is read-only:
            // the strip says where it really lives (ShellModel+PackageNavigation.swift).
            if let note = model.project.readOnlyNote(for: model.activePath) { ReadOnlyBanner(note: note) }
            DiskConflictBanner() // the file changed on disk under unsaved edits: autosave paused until you choose (#2597)
            MissingPackagesBanner() // a package the document uses is not on this Mac (ProjectPackages.swift)
            SourceEditorView(
                text: model.editorTextBinding(of: document),
                selection: model.selection,
                pendingEdit: model.pendingEdit,
                isOpenDocument: { model.editorDocumentIDs.path(of: $0) != nil },
                activeDocument: { model.editorDocumentIdentity },
                editorLink: model.editorLink,
                documentID: document, // a reload's reset is undoable, a switch's or an open's is not (#2744)
                marks: model.editorMarks,
                editorRevision: model.editorRevision,
                projectIndexMetadata: model.completionMetadata,
                projectFiles: model.documents.map(\.path), // `\input{` completion (Completion.swift)
                projectPackageFiles: { model.projectPackageFiles }, // `\usepackage{` offers the project's .sty files first (ShellModel+EditorHover.swift)
                packageDocuments: { model.packageDocumentsForEditor() }, // macros of the project's .sty/.cls files complete as declared there (ShellModel+PackageNavigation.swift)
                editable: model.project.readOnlyNote(for: model.activePath) == nil && (liveShareLink == nil || model.liveShare.canEdit), // a package input from a virtual path is shown, never edited; a Live Share viewer reads only
                graphicsRoot: { model.project.projectRoot }, // `\includegraphics{` completion walks the saved project's directory
                imagePasteHost: { model.imagePasteHost() }, // paste an image: saved under the project, a figure inserted (PasteImage.swift)
                onCaretChange: { model.caretUTF16 = $0 },
                initialCaretUTF16: { model.untitledDocumentCaret }, // the untitled document opens with the caret where typing starts
                documentIdentity: document, // another file opens at its start; a reload keeps the caret (#2660)
                onSelectionChange: { if model.caretLengthUTF16 != $0.length { model.caretLengthUTF16 = $0.length } }, // every keystroke reports length 0; an equal write still invalidates its readers
                onUserCaretMove: { if model.navigationNote != nil { model.navigationNote = nil } }, // "Line 19, column 1." is not a live caret readout (#2710)
                onEditApplied: { model.editApplied($0, newText: $1) },
                onEditRefused: { model.editRefused($0, reason: $1) },
                caretFix: model.caretFix, // the hint the editor draws, and the only thing Tab accepts
                onAcceptCaretFix: { model.acceptCaretFix() },
                onDismissCaretFix: { model.dismissCaretFix() },
                autoClosePairs: EditorPreferences.shared.autoCloseBraces ? model.autoClosePairs : [] // EditorPreferences.swift gates the braces lane set
                ,
                syntaxHighlighting: true, // SyntaxHighlighter.swift / EditorIntelligence.swift (mac-syntax-highlight)
                showLineNumbers: preferences.showLineNumbers,
                onDefinitionRequest: { target in
                    switch target {
                    case .label, .citation: model.goToMatching() // caret already on the token
                    case .environment, .command: model.goToDefinition() // ShellModel+EditorNavigation.swift: \newcommand/\newenvironment first, else the matching \begin/\end
                    case .file(let path, _): Task { await model.openAndSwitch(path, role: .opened) { model.navigationNote = $0 } }
                    }
                },
                showInPreview: model.engineV3Enabled ? { model.revealCaretInPreview() } : nil,
                userDefinition: { model.definitionSummary(forCommand: $0) }, // hover peek of \newcommand bodies (EditorNavigation.swift)
                hoverContext: { model.editorHoverContext() }, // what \ref/\cite/\includegraphics resolve to (EditorHoverResolution.swift)
                bibliographySources: { model.bibliographySources() }, // `\cite{` keys straight from the project's .bib files (BibScanner.swift)
                labelSources: { model.labelSources() }, // `\ref{`/`\cref{` labels from the project's other files (ProjectLabels.swift)
                projectDocumentClass: { model.project.entryDocumentClass }, // `\frametitle` in a beamer deck's included slide file (Completion.swift)
                texpandProject: { model.texpandProject }, // TeXpand's root file, packages and texpand.toml (ShellModel+TeXpand.swift)
                language: model.editorLanguage, // BibTeX colouring for a declared bibliography (SyntaxHighlighter.swift)
                mathPreviewV3: { span in model.engineV3Enabled ? model.engineV3.mathPreviewImage(span: span) : nil }, // EngineV3MathHover.swift
                file: model.activePath, // what VoiceOver calls the editor
                onExCommand: { command in // Vim `:` commands (VimMode.swift) mapped to the shell's own actions
                    switch command {
                    case .write: model.saveTexInteractive(); return nil
                    case .writeQuit: return model.writeQuit() // a member closes once its save landed (off the main thread)
                    case .quit(let force): return closeActiveDocument(discardingEdits: force)
                    case .edit(let path): Task { await model.openAndSwitch(path, role: .opened) { model.navigationNote = $0 } }; return nil
                    case .setNumber(let on): preferences.showLineNumbers = on; return nil
                    }
                },
                liveShare: liveShareLink // co-editing (SourceEditorView+LiveShare.swift)
            )
            // Vim's status line belongs to the window being edited, so it sits
            // directly under the source text — not in the window's status bar,
            // which the Problems panel pushes two panes away from the caret
            // (owner report). Takes no space at all while Vim is off.
            VimStatusLine()
            // Like the bridge line below: shown once the capture flow is in
            // play (an anchor pinned, proposals queued, or the inspector
            // open), never as a permanent strip under the editor at rest.
            if model.anchor != nil || !model.proposals.isEmpty || model.captureInboxVisible { CaptureBar() }
            // The bridge line is lifecycle telemetry: shown once a bridge is
            // attached or a capture exists, not as a permanent orange
            // "no bridge attached" strip under the editor (daniel-fable-ui-qa #5).
            // The Captures inspector says the same things, so not beside it.
            if !model.captureInboxVisible,
               model.bridgeStatus != "no bridge attached" || !model.bridgeCaptures.isEmpty || model.bridgeDestination != nil { BridgeBar() }
        }
    }

    /// `:q` / `:wq`: a non-entry document leaves the project (its tab closes);
    /// the entry document cannot be closed, which the command line reports.
    private func closeActiveDocument(discardingEdits: Bool) -> String? {
        let path = model.activePath
        guard path != model.project.entryPath else { return "E37: cannot close the entry document \(path)" }
        Task { await model.project.detachDocument(path, discardingEdits: discardingEdits) }
        return nil
    }
}

private struct CaptureBar: View {
    @Environment(ShellModel.self) var model

    var body: some View {
        HStack(spacing: DS.Space.m) {
            Button("Pin Insertion Point") { model.pinAnchorAtCaret() }
                .ideSecondary()
                .help("Captures will go where the caret is now, until you pin another place (⌘⌥P)")
            Text(model.anchor.map { CapturePanelText.place(path: $0.path, automatic: false) } ?? "Nothing pinned")
                .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary).lineLimit(1)
            Spacer()
            if !model.proposals.isEmpty {
                Button("Review \(model.proposals.count) Capture\(model.proposals.count == 1 ? "" : "s")…") {
                    model.reviewing = model.proposals.first
                }
                .ideDefault()
            }
        }
        .padding(.horizontal, DS.Space.m).padding(.vertical, DS.Space.xs)
        .background(DS.Colors.surfaceSecondary)
        .accessibleCaptureBar(anchor: model.anchor?.path, proposals: model.proposals.count) // FlashTeXAccessibility
        .sheet(item: Binding(get: { model.reviewing.map { ReviewItem(proposal: $0) } },
                             set: { model.reviewing = $0?.proposal })) { item in
            ProposalReviewSheet(proposal: item.proposal)
        }
    }
}

/// Capture conversion line: whether it is on, a pin an edit removed, and the
/// latest capture's progress. The helper's own status is in the log and, while
/// conversion is off, the tooltip.
private struct BridgeBar: View {
    @Environment(ShellModel.self) var model

    var body: some View {
        HStack(spacing: DS.Space.m) {
            let provider = model.bridge?.conversionEnabled == true ? model.bridge?.conversionProvider.displayName : nil
            Text(CapturePanelText.conversion(attached: model.bridgeAttached, provider: provider)).font(DS.Fonts.secondary)
                .foregroundStyle(model.bridgeAttached ? DS.Colors.textSecondary : DS.Colors.severityWarning).lineLimit(1)
                .help(model.bridgeAttached ? "" : model.bridgeStatus)
            if model.bridgeDestination?.valid == false {
                Text("An edit removed the pinned place. Pin it again (⌘⌥P).")
                    .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.severityWarning).lineLimit(1)
            }
            Spacer()
            if let c = model.bridgeCaptures.last {
                Text(CapturePanelText.progress(c.state)).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary).lineLimit(1)
                    .help(c.note)
            }
            if model.latestConvertibleCapture?.state == .received {
                Button("Convert") { model.convertLatestCapture() }.ideSecondary()
                    .help("Turn the latest capture into LaTeX (File > Captures > Convert Capture)")
            }
        }
        .padding(.horizontal, DS.Space.m).padding(.vertical, DS.Space.xxs)
        .background(DS.Colors.surfaceSecondary)
    }
}

struct PreviewPane: View {
    @Environment(ShellModel.self) var model
    /// Pointer-over reveals the header's second control tier (§8).
    @State private var hovering = false

    /// What VoiceOver calls the pane; its value is the page under the top of
    /// the view, so landing on the pane says where the reader is even while
    /// the HUD's page readout is faded out (and so hidden).
    static let accessibilityLabel = "PDF preview"
    static func accessibilityValue(page: Int, of total: Int) -> String? {
        total > 0 ? "Page \(min(page, total)) of \(total)" : nil
    }

    /// Bumped by scroll, page and zoom changes; each bump shows the HUD
    /// briefly (design change from #653 review: page/zoom moved off the
    /// removed header row into a transient overlay).
    @State private var hudActivity = 0

    var body: some View {
        let _ = ViewBodyProbe.note("PreviewPane") // KeystrokeInvalidationTests
        VStack(spacing: 0) {
        // No TeX to compile with (RQ20), and the one-time notice for a
        // document last typeset by the retired previous engine
        // (EngineChoice.swift); never a silent fallback.
        TeXMissingBanner()
        PreviousEngineNoticeBanner()
        // Memory pressure: a suggestion to use Low Memory, never a silent switch (PerformanceMode.swift).
        MemoryPressureBanner()
        // Chapter focus: "Previewing chapters/03.tex only", Show All (EngineV3FocusChapter.swift).
        FocusChapterBanner()
        ZStack(alignment: .topTrailing) {
            PreviewV3Pane() // the engine's preview (EngineV3Preview.swift)
            // The transient page/zoom HUD and the quiet state cluster
            // (compile spinner, the engine's state line) float over the
            // pages; nothing reserves a header row any more (#653).
            PreviewHUD(hovering: hovering, activity: hudActivity)
            // The narrow layout's way back to the editor floats top-leading
            // (it lived on the removed header row).
            if model.narrowLayout && model.narrowPreviewShown {
                NarrowBackButton()
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(DS.Space.l)
            }
        }
        }
        // One container for VoiceOver ("PDF preview, Page 2 of 5"); the pages
        // and HUD inside stay reachable (EngineV3Accessibility.swift).
        .accessibilityElement(children: .contain)
        .accessibilityLabel(Self.accessibilityLabel)
        .accessibilityValue(Self.accessibilityValue(page: model.previewVisiblePage,
                                                    of: model.previewPageCount) ?? "")
        .onChange(of: model.previewZoom) { _, _ in hudActivity &+= 1 }
        .onChange(of: model.previewVisiblePage) { _, _ in hudActivity &+= 1 }
        .sheet(isPresented: Binding(get: { model.quickFix != nil }, set: { if !$0 { model.quickFix = nil } })) {
            if let p = model.quickFix {
                VStack(alignment: .leading, spacing: DS.Space.m) {
                    Text("Suggested fix").font(.headline)
                    Text(p.summary).font(.caption).foregroundStyle(DS.Colors.textSecondary)
                    // A long fix scrolls: the buttons stay on screen.
                    ViewThatFits(in: .vertical) {
                        beforeAndAfter(p)
                        ScrollView { beforeAndAfter(p) }
                    }
                    .frame(maxHeight: 2 * DS.Layout.sheetListMaxHeight)
                    HStack {
                        Spacer()
                        Button("Cancel") { model.quickFix = nil }.keyboardShortcut(.cancelAction).ideSecondary()
                        Button("Apply") { model.applyQuickFix() }.keyboardShortcut(.defaultAction).ideDefault()
                    }
                }
                .padding(DS.Space.xl).frame(minWidth: DS.Layout.sheetMinWidth)
                .accessibilityElement(children: .contain).accessibilityLabel("Suggested fix preview")
            }
        }
        .onHover { hovering = $0 }
    }

    private func beforeAndAfter(_ p: EditorDiagnostics.QuickFix.Preview) -> some View {
        VStack(alignment: .leading, spacing: DS.Space.m) {
            Text("Before").font(.caption.bold())
            Text(p.before).font(.system(.body, design: .monospaced)).textSelection(.enabled)
            Text("After").font(.caption.bold())
            Text(p.after).font(.system(.body, design: .monospaced)).textSelection(.enabled)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// The floating preview HUD (owner feedback on #653: no header row over
/// the pages; further pared down after owner feedback that a "⚠ ⚠ 87 %"
/// pill sat on top of the document — the zoom percentage readout and the
/// warning icons were removed from here entirely, and the zoom commands
/// (⌘9/⌘0/pinch, plus double-click on the page) are unaffected). What is
/// left: a mini spinner while compiling and load errors pin the chip
/// visible (a stopped engine is the pane's notice, an error the Problems
/// panel's); the page readout shows transiently on
/// pointer-over and for a beat after scroll or page changes, then fades.
/// Fading never reflows anything (§14); a healthy live preview at rest
/// shows no chrome at all over the pages (§8, Canvas treatment).
struct PreviewHUD: View {
    @Environment(ShellModel.self) var model
    var hovering = false
    /// Bumped by the pane on scroll/page/zoom; each bump re-arms the fade.
    var activity = 0
    @State private var activityVisible = false

    var body: some View {
        // Reads the throttled chrome mirror (ShellChrome.swift), not the
        // engine session: the old header re-evaluated on every keystroke
        // and reply (FT-071 main-thread sample).
        let chrome = model.chrome
        let pageCount = model.previewPageCount
        let pinned = chrome.compiling || chrome.loadError != nil
        // Nothing to say (no pages yet, the engine stopped): no empty box.
        let hasContent = pinned || pageCount > 0 || (chrome.staleText != nil && !chrome.staleHighlighted)
        let visible = hasContent && (hovering || pinned || activityVisible)
        HStack(spacing: DS.Space.m) {
            // First in a box held by its right edge: the page number beside
            // it stays where it is when the spinner comes and goes.
            if chrome.compiling {
                ProgressView().controlSize(.mini)
                    .frame(width: DS.Size.inlineStatusSlot, height: DS.Size.inlineStatusSlot)
                    .accessibilityLabel("Compiling")
            }
            if let stale = chrome.staleText, !chrome.staleHighlighted { // the engine's state line: "2 pages out of date" (ShellChrome)
                Text(stale).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary).lineLimit(1)
            }
            if let err = chrome.loadError {
                Text(err).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.severityError).lineLimit(1).help(err)
            }
            if let readout = Self.pageReadout(page: model.previewVisiblePage, of: pageCount) {
                Text(readout)
                    .font(DS.Fonts.monoSecondary).foregroundStyle(DS.Colors.textSecondary)
                    .help("Page under the top of the view")
                    .accessibilityLabel(PreviewPane.accessibilityValue(page: model.previewVisiblePage, of: pageCount) ?? "")
                    .accessibilityIdentifier("preview.page-readout")
            }
        }
        .padding(.horizontal, DS.Space.l).padding(.vertical, DS.Space.s)
        .background(DS.Colors.surfaceRaised, in: RoundedRectangle(cornerRadius: DS.Radius.panel))
        .overlay(RoundedRectangle(cornerRadius: DS.Radius.panel).strokeBorder(DS.Colors.componentBorder, lineWidth: DS.Size.hairline))
        .shadow(color: .black.opacity(DS.Preview.hudShadowOpacity), radius: DS.Preview.pageShadowRadius)
        .padding(DS.Space.l)
        // Only the opacity is animated: with the spinner's space animated too,
        // every frame of the fade is a layout on the main thread, at each key.
        .animation(DS.Motion.quick) { $0.opacity(visible ? 1 : 0) }
        .allowsHitTesting(visible)
        .accessibilityHidden(!visible)
        // The linger timer is a real pending Task for as long as it runs;
        // under XCTest that outlives the surface being captured and makes
        // both this shot and the next one depend on when it fires, so
        // snapshots see the hover tier only (same reasoning as
        // ThinSplitViewController.autosaveEnabled).
        .task(id: activity) {
            guard activity > 0, !PreviewHUD.lingerSuppressed else { return }
            activityVisible = true
            try? await Task.sleep(for: .seconds(DS.Motion.hudLinger))
            guard !Task.isCancelled else { return }
            activityVisible = false
        }
    }

    /// True under XCTest: the linger timer never runs, so a captured
    /// surface does not depend on when it happens to fire.
    static let lingerSuppressed = ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil
        || ProcessInfo.processInfo.environment["XCTestSessionIdentifier"] != nil

    /// The "N / M" page readout (page clamped to the count), nil with no pages.
    static func pageReadout(page: Int, of total: Int) -> String? {
        total > 0 ? "\(min(page, total)) / \(total)" : nil
    }
}

/// Back to the editor while the window is too narrow for both columns
/// (design-principles §4); floats where the removed header row carried it.
private struct NarrowBackButton: View {
    @Environment(ShellModel.self) var model
    @State private var hovering = false

    var body: some View {
        Button { model.narrowPreviewShown = false } label: {
            Image(systemName: "chevron.left")
                .font(DS.Fonts.toolbarIcon)
                .foregroundStyle(DS.Colors.textSecondary)
                .frame(width: DS.Size.toolbarButton, height: DS.Size.toolbarButton)
                .background(hovering ? DS.Colors.hover : .clear, in: RoundedRectangle(cornerRadius: DS.Radius.tab))
                .background(DS.Colors.surfaceRaised, in: RoundedRectangle(cornerRadius: DS.Radius.tab))
                .overlay(RoundedRectangle(cornerRadius: DS.Radius.tab).strokeBorder(DS.Colors.componentBorder, lineWidth: DS.Size.hairline))
                .contentShape(Rectangle())
        }
        .buttonStyle(PressableStyle())
        .onHover { hovering = $0 }
        .help("Back to the editor (the window is too narrow for editor and preview side by side)")
        .accessibilityLabel("Back to editor")
    }
}

/// Bottom status bar: the breadcrumb and what just happened on the left;
/// the caret's line, the preview's page and zoom and the problem counts on
/// the right, with an export's progress while one runs. Says only what is
/// true now: no standing tips, and a finished action's note goes away.
struct StatusBar: View {
    @Environment(ShellModel.self) var model

    var body: some View {
        let _ = ViewBodyProbe.note("StatusBar") // KeystrokeInvalidationTests
        // Reads the throttled chrome mirror (ShellChrome.swift): the revision,
        // latency, route tooltip, problem counts and notes change on every
        // keystroke / reply, and this bar re-evaluated with each of them.
        let chrome = model.chrome
        HStack(spacing: DS.Space.l) {
            // The LaTeX-semantic breadcrumb leads (design-principles §5):
            // where the caret is, in the document's own vocabulary. The
            // palette and outline are the real navigation; segments still
            // click through to their section.
            StatusBreadcrumb()
            let summary = model.compileSummary // what the Problems panel and the preview say too
            if let note = chrome.note ?? (summary.state == .failed || summary.state == .compiling ? summary.line : nil) ?? chrome.toolNote {
                Divider().frame(height: DS.Size.inlineDividerHeight)
                Text(note).foregroundStyle(DS.Colors.textSecondary).lineLimit(1).help(note)
            }
            Spacer()
            // What just happened comes first, so the items at the window's
            // edge stay where they are while it comes and goes.
            if let work = model.fileWork.shown { // FileWork.swift: a file that is slow to open or save
                ProgressView().controlSize(.small)
                Text(work.title)
                    .foregroundStyle(DS.Colors.textSecondary).lineLimit(1).truncationMode(.middle)
                InlineActionButton(title: "Cancel") { model.fileWork.cancel(work.id) }
                    .accessibilityLabel("Cancel \(work.title.prefix(1).lowercased() + work.title.dropFirst())")
                    .accessibilityIdentifier("filework.cancel")
            }
            if model.exportSession.state.isRunning { // ShellModel+ExportSession.swift
                ProgressView().controlSize(.small)
                Text("Exporting PDF…")
                    .foregroundStyle(DS.Colors.textSecondary).lineLimit(1)
                InlineActionButton(title: "Cancel") { model.cancelExactExport() } // a full button is taller than the bar
                    .help("Cancel the export; nothing is written to the destination")
                    .accessibilityIdentifier("export.cancel")
            } else {
                PassingNote(note: chrome.captureNote, serial: chrome.captureNoteSerial)
                    .layoutPriority(-1) // cut before what stands beside it
            }
            LiveShareStatusItem() // who is co-editing (LiveShareViews.swift); absent outside a session
            WordCountStatusItem() // GH68: live word count + breakdown popover (WordCountStatusView.swift)
            if let ms = chrome.lastLatencyMs {
                Label(String(format: "%.0f ms", ms), systemImage: "timer")
                    .foregroundStyle(DS.Colors.textSecondary)
                    .help(chrome.latencyHelp)
            }
            // Classic or Unicode, and the switch (ProjectMode.swift).
            ModeStatusItem()
            // Revision counters are diagnostics, not writing state (owner,
            // #653): shown only with View > Show Preview Debug Status.
            if model.previewDebugStatus {
                Label("r\(chrome.editorRevision)", systemImage: "pencil.line")
                    .help("Editor revision (increments on every edit)")
            }
            // The Vim mode indicator is NOT here: it is `VimStatusLine`, at the
            // bottom of the editor pane where vim puts a window's status line.
            CaretPlaceStatusItem()
            PreviewPlaceStatusItem()
            let problems = ShellChrome.ProblemCounts(errors: summary.errors, warnings: summary.warnings, gaps: summary.gaps)
            if !problems.isEmpty {
                Button {
                    model.problemsVisible.toggle()
                } label: {
                    HStack(spacing: DS.Space.s) {
                        if problems.errors > 0 { ProblemCount(kind: .errors, count: problems.errors) }
                        if problems.warnings > 0 { ProblemCount(kind: .warnings, count: problems.warnings) }
                        if problems.gaps > 0 { ProblemCount(kind: .gaps, count: problems.gaps) }
                    }
                }
                .buttonStyle(.plain)
                .help("Errors, warnings, and what the document uses that is not supported. Click to show or hide the Problems panel (⌘⇧M)")
                .accessibilityHint("Shows or hides the Problems panel")
            }
        }
        .font(DS.Fonts.secondary)
        .monospacedDigit()
        .padding(.horizontal, DS.Space.l)
        .frame(height: DS.Row.statusBar)
        .background(DS.Colors.surfaceSecondary)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Status bar")
    }
}

/// What an action just did ("Opened main.tex"), for as long as it is news.
private struct PassingNote: View {
    let note: String?
    let serial: Int
    static let seconds: Double = 10
    @State private var over = 0

    var body: some View {
        if let note, over != serial {
            Text(note).foregroundStyle(DS.Colors.textSecondary).lineLimit(1).help(note)
                .task(id: serial) {
                    try? await Task.sleep(for: .seconds(Self.seconds))
                    if !Task.isCancelled { over = serial }
                }
        }
    }
}

/// "Ln 12, Col 5"; a click opens Go to Line. Its own view: only it is drawn
/// again when the caret rests somewhere else.
private struct CaretPlaceStatusItem: View {
    @Environment(ShellModel.self) var model

    var body: some View {
        let _ = ViewBodyProbe.note("CaretPlaceStatusItem") // KeystrokeInvalidationTests
        if let place = model.chrome.caretPlace {
            Button { model.presentGoToLine() } label: { Text("Ln \(place.line), Col \(place.column)").foregroundStyle(DS.Colors.textSecondary) }
                .buttonStyle(.plain)
                .fixedSize()
                .help("Line and column of the insertion point. Click to go to a line (⌘L)")
                .accessibilityLabel("Line \(place.line), column \(place.column)")
                .accessibilityHint("Opens Go to Line")
                .accessibilityIdentifier("status.caret")
        }
    }
}

/// The preview's page and zoom, and the menu that changes the zoom. Its own
/// view: a scroll or a zoom redraws only this.
private struct PreviewPlaceStatusItem: View {
    @Environment(ShellModel.self) var model

    var body: some View {
        if let page = PreviewPane.accessibilityValue(page: model.previewVisiblePage, of: model.previewPageCount) {
            let percent = PreviewZoom.percent(fit: model.previewFitScale, zoom: model.previewZoom)
            Menu {
                Button("Zoom In") { model.previewZoomIn() }
                Button("Zoom Out") { model.previewZoomOut() }
                Divider()
                Button("Actual Size") { model.previewActualSize() }
                Button("Fit Width") { model.previewFitWidth() }
                Button("Fit Page") { model.previewFitPage() }
            } label: {
                Text("\(page), \(percent)%").font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
            }
            .font(DS.Fonts.secondary)
            .controlSize(.small)
            .menuStyle(.borderlessButton)
            .menuIndicator(.hidden)
            .fixedSize()
            .help("The page at the top of the preview, and its zoom. Click to change the zoom")
            .accessibilityLabel("Preview: \(page), zoom \(percent) percent")
            .accessibilityIdentifier("status.preview")
        }
    }
}

/// The status bar's leading breadcrumb: `main.tex › Chapter 2 › 2.3 Setup`.
/// The outline is rescanned only when the buffer settles (like the sidebar);
/// caret moves just re-pick the chain from the cached items, debounced so a
/// keystroke never pays for it on its own frame.
private struct StatusBreadcrumb: View {
    @Environment(ShellModel.self) var model
    @State private var items: [DocumentOutline.Item] = []
    @State private var chain: [DocumentOutline.Item] = []
    /// The document a scan was started for (running or done): later
    /// revisions of it wait for the typing to settle.
    @State private var scannedPath: String?

    var body: some View {
        let _ = ViewBodyProbe.note("StatusBreadcrumb") // KeystrokeInvalidationTests
        HStack(spacing: DS.Space.xs) {
            // The same colour-coded identity as the tree and the tabs (§6)
            // leads the breadcrumb — one of the deliberate small accents
            // (owner: the editor feels bland).
            let style = FileTypeStyle.of(path: model.activePath, entry: model.activePath == model.chrome.entryPath)
            Image(systemName: style.systemImage)
                .font(DS.Fonts.secondary).foregroundStyle(style.color)
                .accessibilityHidden(true)
            Text(model.activePath).lineLimit(1)
                .foregroundStyle(DS.Colors.textSecondary)
            ForEach(chain) { item in
                Text("›").foregroundStyle(DS.Colors.textTertiary).accessibilityHidden(true)
                Button { model.reveal(outlineItem: item) } label: {
                    Text(item.isSlide ? item.name ?? "Untitled slide" : item.displayTitle.isEmpty ? "(untitled)" : item.displayTitle)
                        .lineLimit(1).truncationMode(.tail)
                        .foregroundStyle(DS.Colors.textSecondary)
                }
                .buttonStyle(.plain)
                .help("\\\(item.command){\(item.title)} — line \(item.line); click to select it")
                .accessibilityLabel("\(item.command) \(item.title), line \(item.line)")
            }
        }
        // The revision and the caret change on every keystroke: they are read in
        // zero-size children (IsolatedTask.swift), so a keystroke re-evaluates
        // those, not the breadcrumb or the status bar around it.
        .background(IsolatedTask(id: { "\(model.activePath)@\(model.chrome.editorRevision)" }) { _ in
            // Only a document's first scan starts at once. Each scan holds the
            // text it reads until it ends, and the editor reuses a text a few
            // keys old as a later one's buffer only when nothing holds it
            // (EditorTextShadow.Spares): keys typed during a first scan, or in
            // a document with no sections (no items), each started another.
            if !items.isEmpty || scannedPath == model.activePath { try? await Task.sleep(for: .milliseconds(150)) }
            guard !Task.isCancelled else { return }
            scannedPath = model.activePath
            let scanned = await DocumentOutline.scanOffMain(model.activeText)
            guard !Task.isCancelled else { return }
            items = scanned
            chain = DocumentOutline.breadcrumb(at: model.caretUTF16, in: items)
            if model.chrome.caretPlace == nil { placeCaret() }
        })
        .background(IsolatedTask(id: { model.caretUTF16 }) { _ in
            try? await Task.sleep(for: .milliseconds(80))
            guard !Task.isCancelled else { return }
            let new = DocumentOutline.breadcrumb(at: model.caretUTF16, in: items)
            if new != chain { chain = new }
            // A move shows at once; while typing, the number waits for a
            // pause, so no key redraws the bar.
            if model.editorRevision != model.chrome.caretPlaceRevision {
                try? await Task.sleep(for: .milliseconds(320))
                guard !Task.isCancelled else { return }
            }
            placeCaret()
        })
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Breadcrumb")
    }

    /// The caret has rested: its line and column for `CaretPlaceStatusItem`.
    private func placeCaret() {
        let place = model.editorLink.editor?.caretPlace
        model.chrome.caretPlaceRevision = model.editorRevision
        if model.chrome.caretPlace != place { model.chrome.caretPlace = place }
    }
}

private struct ReviewItem: Identifiable {
    let proposal: RuntimeV1.CaptureProposal
    var id: String { proposal.captureId }
}

/// Review sheet: the reviewer sees ambiguities and dependencies, may edit the
/// LaTeX, and explicitly approves or rejects. Nothing is inserted otherwise.
/// Approve inserts one undoable edit; the live compile then shows its pages
/// and diagnostics (owner ruling E3: the shadow-compile preview retired).
private struct ProposalReviewSheet: View {
    @Environment(ShellModel.self) var model
    @Environment(\.dismiss) private var dismiss
    let proposal: RuntimeV1.CaptureProposal
    @State private var latex: String = ""
    /// Why the last Approve did not insert. The model writes every refusal to
    /// `captureNote`, but that is rendered in the status bar and the Captures
    /// inspector — both behind this window-modal sheet. Without showing it
    /// here, a refused approval looks exactly like a dead button.
    @State private var failure: String?

    var body: some View {
        VStack(alignment: .leading, spacing: DS.Space.m) {
            Text("Review Capture").font(.title2.bold())
            if model.isBridgeCapture(proposal.captureId) {
                Text("Check the LaTeX before it goes in. It can only be inserted as it is; edit it in the document afterwards.")
                    .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
                if let d = model.bridgeDestination {
                    Text(CapturePanelText.place(path: d.path, automatic: model.captureDestinationIsAutomatic))
                        .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                }
                // What Approve will put in the document: the journaled proposal
                // inside the wrap the caret's context calls for right now.
                if let preview = model.captureInsertionPreview(captureId: proposal.captureId, latex: latex) {
                    switch preview.decision {
                    case .wrap(let w):
                        Text("Inserts \(w.caption): \(preview.text.replacingOccurrences(of: "\n", with: "⏎"))")
                            .font(.caption).foregroundStyle(DS.Colors.textSecondary).lineLimit(2).textSelection(.enabled)
                            .accessibilityIdentifier("review.wrap")
                    case .unsafe(let why):
                        Label(why, systemImage: "exclamationmark.triangle").font(.caption).foregroundStyle(DS.Colors.severityWarning)
                            .accessibilityIdentifier("review.wrap")
                    }
                }
            } else if let a = model.anchor {
                Text(CapturePanelText.place(path: a.path, automatic: false))
                    .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
            } else {
                Label("Nothing is pinned. Close this, put the caret where the LaTeX should go and press ⌘⌥P.", systemImage: "exclamationmark.triangle")
                    .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.severityWarning)
            }
            TextEditor(text: $latex)
                .font(.system(.body, design: .monospaced))
                .frame(minHeight: DS.Layout.sheetTextEditorMinHeight)
                .border(.separator)
            if !proposal.ambiguities.isEmpty {
                Text("Check these").font(DS.Fonts.header)
                ForEach(proposal.ambiguities, id: \.self) { Text("• \(CapturePanelText.doubt($0))").font(DS.Fonts.secondary).fixedSize(horizontal: false, vertical: true) }
            }
            if !proposal.requiredDependencies.isEmpty {
                Text("Needs: " + proposal.requiredDependencies.joined(separator: ", ")).font(DS.Fonts.secondary)
            }
            if let failure {
                Label(failure, systemImage: "exclamationmark.triangle.fill")
                    .font(.callout).foregroundStyle(DS.Colors.severityWarning)
                    .textSelection(.enabled)
                    .accessibilityIdentifier("review.failure")
            }
            HStack {
                Button("Reject", role: .destructive) { model.rejectProposal(proposal); dismiss() }
                    .ideSecondary(destructive: true)
                // Non-destructive exit: the sheet blocks the whole window, so
                // without this the Captures inspector's Insert is unreachable
                // for exactly the proposals it could act on.
                Button("Close") { model.dismissReviewWithoutDeciding() }
                    .keyboardShortcut(.cancelAction)
                    .ideSecondary()
                    .accessibilityIdentifier("review.close")
                Spacer()
                Button("Insert") {
                    failure = nil
                    if model.isBridgeCapture(proposal.captureId) {
                        Task {
                            if case .inserted = await model.approveBridgeProposal(proposal, latex: latex) { dismiss() }
                            else { failure = model.captureNote ?? "The insertion was refused." }
                        }
                    } else if case .inserted = model.approveProposal(proposal, latex: latex) { dismiss() }
                    else { failure = model.captureNote ?? "The insertion was refused." }
                }
                .keyboardShortcut(.defaultAction)
                .ideDefault()
                .disabled((model.anchor == nil && !model.isBridgeCapture(proposal.captureId)) || latex.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(DS.Space.xl)
        .frame(width: DS.Layout.sheetWidth)
        .onAppear { latex = proposal.latex }
        .onChange(of: latex) { _, _ in failure = nil }
    }
}

/// Vim's status line (VimMode.swift): `-- NORMAL --` / `-- INSERT --` /
/// `-- VISUAL --` and the `:`/`/` command line, at the bottom of the editor
/// pane. Vim puts the status line at the bottom of the window being edited,
/// so it stays with the text even when the Problems panel is open below or
/// the preview is beside it; the global status bar would put it two panes
/// away from the caret it describes.
///
/// While the preference is off `VimMode.Status.shared.indicator` is nil and
/// the body produces no view at all — the editor gains no empty strip.
struct VimStatusLine: View {
    var body: some View {
        let status = VimMode.Status.shared
        if let indicator = status.indicator {
            HStack(spacing: DS.Space.m) {
                Text(indicator)
                    .fontWeight(.semibold)
                    .help("Vim keybindings are on (Settings, or View > Toggle Vim Keybindings ⌃⌘V)")
                    .accessibilityIdentifier("status.vimMode")
                if let line = status.commandLine, !line.isEmpty {
                    Text(line).lineLimit(1).accessibilityIdentifier("status.vimCommandLine")
                }
                Spacer(minLength: 0)
            }
            .font(DS.Fonts.secondary)
            .monospacedDigit()
            .padding(.horizontal, DS.Space.m).padding(.vertical, DS.Space.xxs)
            .background(DS.Colors.surfaceSecondary)
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Vim status line")
        }
    }
}
