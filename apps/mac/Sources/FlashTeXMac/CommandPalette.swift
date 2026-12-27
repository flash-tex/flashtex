import AppKit
import SwiftUI
import FlashTeXAccessibility
import FlashTeXEditorCore

/// View > Command Palette… (⌘⇧P, mac-ui-redesign): every command of the
/// accessibility command table (`AccessibilityCommand`, README-parity
/// tested) as a searchable list with its menu and shortcut, run from the
/// keyboard. The table is the single source: a command that is not in it is
/// not in the palette, and the palette can only run what a menu item or
/// window already does (`CommandPaletteModel.perform`). Editor keys
/// (completion, toggle comment, signature help, the preview click) are
/// listed as hints and cannot be run from here.
enum CommandPaletteModel {
    struct Row: Identifiable, Equatable {
        let entry: AccessibilityCommand.Entry
        var id: AccessibilityCommand { entry.command }
        var runnable: Bool { CommandPaletteModel.isRunnable(entry.command) }
    }

    /// Commands the palette cannot run: they are keys inside the editor or a
    /// mouse action on the preview.
    static let notRunnable: Set<AccessibilityCommand> = [.completion, .completionList, .toggleComment, .signatureHelp, .selectPreviewItemSource]

    static func isRunnable(_ command: AccessibilityCommand) -> Bool { !notRunnable.contains(command) }

    /// All rows in table order.
    static var all: [Row] { AccessibilityCommand.entries.map(Row.init) }

    /// Rows matching `query`: every whitespace-separated term must occur
    /// (case-insensitively) in the title, menu, a shortcut, or the menu item.
    /// Title matches rank first, then menu-item matches, then the rest, each
    /// group keeping table order; the empty query lists everything.
    static func rows(matching query: String) -> [Row] {
        rankedRows(matching: query).map(\.row)
    }

    /// `rows(matching:)` with each row's rank: 0 every term in the title, 1
    /// in the menu item, 2 in the menu or a shortcut, 3 in the description
    /// (the worst-placed term's). The empty query ranks everything 0.
    static func rankedRows(matching query: String) -> [(row: Row, rank: Int)] {
        let terms = query.lowercased().split(whereSeparator: \.isWhitespace).map(String.init)
        guard !terms.isEmpty else { return all.map { ($0, 0) } }
        func rank(_ r: Row) -> Int? {
            let title = r.entry.title.lowercased()
            let item = r.entry.menuItem?.lowercased() ?? ""
            let menu = r.entry.menu.lowercased()
            let keys = r.entry.shortcuts.joined(separator: " ").lowercased()
            let description = r.entry.description.lowercased()
            // Rank by the WORST-placed term, not the best. Every term has to
            // match somewhere (the `return nil` below), so taking the minimum
            // let one incidental title hit mask the rest. Making Duplicate
            // Line runnable exposed it: for "go to line" its title supplies
            // "line" (0) while its description supplies "go" and "to" only
            // because it says "⇧⌘D remains Go to Matching" (3). The minimum
            // scored it 0 -- tying Go to Line, whose title holds all three --
            // and the tie broke on declaration order, so Duplicate Line won.
            var worst = 0
            for t in terms {
                if title.contains(t) { worst = max(worst, 0) }
                else if item.contains(t) { worst = max(worst, 1) }
                else if menu.contains(t) || keys.contains(t) { worst = max(worst, 2) }
                else if description.contains(t) { worst = max(worst, 3) }
                else { return nil }
            }
            return worst
        }
        let ranked = all.enumerated().compactMap { i, r in rank(r).map { (rank: $0, index: i, row: r) } }
        return ranked.sorted { ($0.rank, $0.index) < ($1.rank, $1.index) }.map { ($0.row, $0.rank) }
    }

    /// A leading-colon line jump (`:42`, `:42:7`, `:+5` / `:-5`). Nil when the
    /// query is not that form, so ordinary command filtering still runs.
    static func lineJumpInput(from query: String) -> String? {
        let t = query.trimmingCharacters(in: .whitespaces)
        guard t.hasPrefix(":"), t.count > 1 else { return nil }
        if case .success = EditorNavigation.parseLineTarget(t) { return t }
        return nil
    }

    /// Palette `:N` route: resolve against the active buffer and select. False
    /// when `query` is not a colon jump (the caller should run a command row).
    @MainActor
    static func performLineJump(_ query: String, model: ShellModel) -> Bool {
        guard let input = lineJumpInput(from: query) else { return false }
        return model.applyGoToLine(input)
    }

    /// Runs `command` through the same model operations its menu item uses.
    /// Returns false for commands that cannot be run from the palette.
    @MainActor
    static func perform(_ command: AccessibilityCommand, model: ShellModel, openWindow: OpenWindowAction) -> Bool {
        if let change = command.textChange, !model.mayChangeText(change) { return true } // TextCommands.swift
        switch command {
        case .editorPreferences:
            NSApp.sendAction(Selector(("showSettingsWindow:")), to: nil, from: nil)
        case .checkForUpdates: UpdatePresenter.shared.checkForUpdatesInteractive() // UpdateChecker.swift
        case .openLaTeXFile: model.openTexPanel()
        case .newProject: model.scaffold.presentNewProject() // ProjectScaffoldViews.swift
        case .newWindow: openWindow(value: (model.windows ?? .shared).newWindow()) // ProjectWindows.swift
        case .newFile: model.scaffold.presentNewFile()
        case .renameFile: model.scaffold.presentRename(model.activePath) // ProjectScaffoldViews.swift
        case .moveFile: model.scaffold.presentMove(model.activePath) // ProjectMove.swift
        case .projectFonts: model.projectFonts.present() // ProjectFonts.swift
        case .save: model.saveTexInteractive()
        case .saveAs: model.saveTexAsInBackground()
        case .close: (model.windows ?? .shared).closeCommand(in: NSApp.keyWindow) // ProjectWindows.swift
        case .showInFinder: model.showActiveDocumentInFinder() // RevealInFinder.swift
        case .compile: model.compileCommand()
        case .stopCompile: model.engineV3.stopCompile()
        case .exportPDF: model.exportPDF()
        case .exportAccessiblePDF: model.exportAccessiblePDF() // AccessiblePDFSheet.swift
        case .exportWebPage: model.exportWebPage() // WebExportSheet.swift
        case .printDocument: model.printDocument()
        case .present: Presentation.shared.present(model)
        case .printSource: model.printSource()
        case .compareWith: model.compareWith() // CompareVersions.swift
        case .versionHistory: model.showVersionHistory() // VersionHistorySheet.swift
        case .checkBeforeSubmitting: model.checkBeforeSubmitting() // ProofreadSheet.swift
        case .packageForSubmission: model.packageForSubmission() // PackageSubmission.swift
        case .pinInsertionPoint: model.pinAnchorAtCaret()
        case .openCaptureProposal: model.openProposalPanel()
        case .submitSampleCapture: model.submitSampleCapturePanel()
        case .convertCapture: model.convertLatestCapture()
        case .nearbyCompanion: openWindow(id: "nearby")
        case .restoreDiscardedBuffer: _ = model.restoreDiscardedBuffer()
        case .undo: NSApp.sendAction(Selector(("undo:")), to: nil, from: nil)
        case .find: EditorFindAction.send(.showFindInterface, showing: model)
        case .findAndReplace: EditorFindAction.send(.showReplaceInterface, showing: model)
        case .findInProject: model.projectSearch.present() // ProjectSearchPanel.swift
        case .findNext: EditorFindAction.send(.nextMatch, showing: model)
        case .findPrevious: EditorFindAction.send(.previousMatch, showing: model)
        case .useSelectionForFind: EditorFindAction.send(.setSearchString)
        case .jumpToSelection: EditorFindAction.centerSelection(showing: model)
        case .duplicateLine: EditorLineCommandAction.duplicateBelow()
        case .duplicateLineUp: EditorLineCommandAction.duplicateAbove()
        case .moveLineUp: EditorLineCommandAction.moveUp()
        case .moveLineDown: EditorLineCommandAction.moveDown()
        case .deleteLine: EditorLineCommandAction.deleteLines()
        case .joinLines: EditorLineCommandAction.joinLines()
        case .sortLinesAscending: EditorLineCommandAction.sortAscending()
        case .sortLinesDescending: EditorLineCommandAction.sortDescending()
        case .trimTrailingWhitespace: EditorLineCommandAction.trimTrailingWhitespace()
        case .reindentLines: EditorIndentationAction.reindentLines()
        case .reindentDocument: EditorIndentationAction.reindentDocument()
        case .completion, .completionList, .toggleComment, .signatureHelp, .selectPreviewItemSource: return false
        case .goToMatching: model.goToMatching()
        case .goToDefinition: model.goToDefinition() // ShellModel+EditorNavigation.swift
        case .goToSymbol: model.presentSymbolPicker()
        case .goToLine: model.presentGoToLine()
        case .goToPage: model.presentGoToPage() // PreviewGoToPage.swift
        case .nextPage: model.stepPreviewPage(.down)
        case .previousPage: model.stepPreviewPage(.up)
        case .selectEnvironment: model.selectEnvironment()
        case .wrapInEnvironment: model.presentWrapInEnvironment()
        case .boldSelection: model.wrapSelectionBold()
        case .emphasizeSelection: model.wrapSelectionEmphasis()
        case .underlineSelection: model.wrapSelectionUnderline()
        case .wrapInCommand: model.presentWrapInCommand()
        case .changeEnvironment: model.presentChangeEnvironment()
        case .editTable: model.presentTableEditor() // EditorTableEditor.swift
        case .texpandCommand: TeXpandCommandAction.run() // TeXpandPrompt.swift
        case .renameSymbol: model.presentRenameSymbol()
        case .addCitation: model.addCitation.present() // AddCitation.swift
        case .fold: EditorFoldAction.fold()
        case .unfold: EditorFoldAction.unfold()
        case .foldAll: EditorFoldAction.foldAll()
        case .unfoldAll: EditorFoldAction.unfoldAll()
        case .nextTab: model.stepTab(forward: true)
        case .previousTab: model.stepTab(forward: false)
        case .nextDiagnostic: model.stepProblem(forward: true, panel: model.problemsPanel)
        case .previousDiagnostic: model.stepProblem(forward: false, panel: model.problemsPanel)
        case .nextOccurrence: model.stepOccurrence(forward: true, panel: model.problemsPanel)
        case .previousOccurrence: model.stepOccurrence(forward: false, panel: model.problemsPanel)
        case .copyDiagnosticsAsText: _ = model.copyDiagnosticsAsText(panel: model.problemsPanel)
        case .revealCaretInPreview: model.revealCaretInPreview()
        case .accessibilityHelp: openWindow(id: AccessibilityHelpView.windowID)
        case .commandPalette: model.commandPaletteShown.toggle()
        case .toggleProject: model.toggleSidebar(.project) // WorkspaceSplit.swift
        case .toggleOutline: model.toggleSidebar(.outline)
        case .togglePreview: model.togglePreview()
        case .toggleDarkPreview: model.darkPreview.toggle()
        case .toggleProblems: model.problemsVisible.toggle()
        case .toggleCaptures: model.captureInboxVisible.toggle() // CaptureInbox.swift
        case .toggleVimKeybindings: EditorPreferences.shared.vimKeybindings.toggle() // VimMode.swift
        case .zoomIn: model.previewZoomIn() // PreviewZoom.swift
        case .zoomOut: model.previewZoomOut()
        case .actualSize: model.previewActualSize()
        case .fitWidth: model.previewFitWidth()
        case .fitPage: model.previewFitPage()
        case .increaseEditorFontSize: model.increaseEditorFontSize()
        case .decreaseEditorFontSize: model.decreaseEditorFontSize()
        case .resetEditorFontSize: model.resetEditorFontSize()
        }
        return true
    }
}

/// Search Everywhere for a LaTeX project (design-principles §10): scope
/// tabs (All / Files / Sections / Labels / Citations / Commands), dense rows
/// with a typed icon and dimmed context, a full-width selection band and a
/// quiet footer. Tab cycles the scopes. Files switch or open project
/// members; Sections and Labels jump the editor there; Commands run exactly
/// what their menu items run. Everything is built from state the shell
/// already holds — the project listing, the outline scan, the helper's
/// project-index metadata and the accessibility command table.
enum PaletteScope: String, CaseIterable {
    case all = "All", files = "Files", sections = "Sections", labels = "Labels", citations = "Citations", commands = "Commands"
}

extension PaletteEntry {
    /// The entries matching `query`, best first. Commands keep their own
    /// ranking (`CommandPaletteModel.rankedRows`: title 0 … description 3);
    /// every command used to rank 2, so table order decided and "vim" put
    /// Re-indent Lines (a description hit) above Toggle Vim keybindings
    /// (#2742). Everything else matches on title + context, title first.
    /// The commands are ranked once per query, not once per entry.
    static func filter(_ entries: [PaletteEntry], query: String) -> [PaletteEntry] {
        let terms = query.lowercased().split(whereSeparator: \.isWhitespace).map(String.init)
        guard !terms.isEmpty else { return entries }
        var commandRank: [AccessibilityCommand: Int] = [:]
        for (row, rank) in CommandPaletteModel.rankedRows(matching: query) { commandRank[row.id] = rank }
        func rank(_ e: PaletteEntry) -> Int? {
            if case .command(let command) = e.payload { return commandRank[command] }
            let title = e.title.lowercased(), context = e.context.lowercased()
            var best = 3
            for t in terms {
                if title.contains(t) { best = min(best, title.hasPrefix(t) ? 0 : 1) }
                else if context.contains(t) { best = min(best, 3) }
                else { return nil }
            }
            return best
        }
        return entries.enumerated().compactMap { i, e in rank(e).map { (rank: $0, index: i, entry: e) } }
            .sorted { ($0.rank, $0.index) < ($1.rank, $1.index) }.map(\.entry)
    }
}

struct PaletteEntry: Identifiable, Equatable {
    enum Payload: Equatable {
        case command(AccessibilityCommand)
        case file(path: String, open: Bool, from: String?)
        /// A section or label of `path`, a file of the project (open or not).
        case outline(DocumentOutline.Item, path: String)
        /// An entry of the bibliography; `definedIn` is the file that has it.
        case citation(name: String, definedIn: String?)
        /// `:N` / `:N:C` / `:+N` query: not a scope, a jump. #476 has no
        /// typed `:` prefix (colons are only in internal ids like `file:`).
        case lineJump
    }
    let id: String
    let title: String
    /// Dimmed context after the title (menu, path, line…).
    let context: String
    let payload: Payload
}

struct CommandPalette: View {
    @Environment(ShellModel.self) var model
    /// Takes the panel down (PalettePanel.swift).
    private let dismiss: () -> Void
    /// The window's own, for commands that open another window.
    private let openWindow: OpenWindowAction?
    @State private var query = ""
    @State private var scope: PaletteScope = .all
    @State private var selected: String?
    /// Outline of the active buffer, scanned once when the palette opens.
    /// Every project file's outline (#2798: only the active file's was
    /// searched, so a label in another chapter was "No Results").
    @State private var outlines: [ShellModel.SymbolOutline] = []
    /// The project's bibliography, read off the main thread when it opens.
    @State private var citations: [PaletteEntry] = []
    @FocusState private var fieldFocused: Bool

    static let identifier = "command.palette"

    init(close: @escaping () -> Void = {}, windows: OpenWindowAction? = nil) {
        dismiss = close
        openWindow = windows
    }

    var body: some View {
        let entries = filteredEntries()
        VStack(spacing: 0) {
            HStack(spacing: DS.Space.m) {
                Image(systemName: "magnifyingglass").foregroundStyle(DS.Colors.textSecondary)
                TextField("Search files, sections, labels, citations and commands…", text: $query)
                    .textFieldStyle(.plain).font(DS.Fonts.field)
                    .focused($fieldFocused)
                    .accessibilityLabel("Palette search")
                    .onKeyPress(.downArrow) { move(1, in: entries); return .handled }
                    .onKeyPress(.upArrow) { move(-1, in: entries); return .handled }
                    .onKeyPress(.return) { run(selectedEntry(in: entries)); return .handled }
                    .onKeyPress(.escape) { dismiss(); return .handled }
                    .onKeyPress(.tab) { cycleScope(1); return .handled }
                    .onKeyPress(KeyEquivalent("\u{19}")) { cycleScope(-1); return .handled } // Shift-Tab arrives as backtab
                Text("\(entries.count)").font(DS.Fonts.monoSecondary).foregroundStyle(DS.Colors.textTertiary)
            }
            .padding(.horizontal, DS.Space.l).padding(.vertical, DS.Space.m)
            // The scope strip (Search Everywhere): click or Tab through.
            HStack(spacing: DS.Space.xxs) {
                ForEach(PaletteScope.allCases, id: \.self) { s in
                    Button {
                        scope = s; selected = nil
                    } label: {
                        Text(s.rawValue)
                            .font(scope == s ? DS.Fonts.header : DS.Fonts.secondary)
                            .foregroundStyle(scope == s ? DS.Colors.textPrimary : DS.Colors.textSecondary)
                            .padding(.horizontal, DS.Space.m).padding(.vertical, DS.Space.xxs)
                            .background(scope == s ? DS.Colors.textPrimary.opacity(DS.State.raisedFillOpacity) : .clear,
                                        in: RoundedRectangle(cornerRadius: DS.Radius.tab))
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(scope == s ? .isSelected : [])
                }
                Spacer()
            }
            .padding(.horizontal, DS.Space.l).padding(.bottom, DS.Space.s)
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Search scope")
            Divider()
            if entries.isEmpty {
                ContentUnavailableView.search(text: query)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                // A real NSTableView (PaletteResults.swift): dense Search
                // Everywhere rows, full-width band, click to run; the arrow
                // keys stay in the query field above.
                PaletteResultsView(rows: entries.map(\.resultRow),
                                   selectedID: selected,
                                   onRun: { id in run(entries.first { $0.id == id }) },
                                   onSelect: { selected = $0 },
                                   query: query)
                    .accessibilityIdentifier(Self.identifier)
            }
            Divider()
            HStack(spacing: DS.Space.l) {
                hint("↑↓", "choose"); hint("⇥", "scope"); hint("⏎", "open"); hint("esc", "close")
                Spacer()
            }
            .padding(.horizontal, DS.Space.l).padding(.vertical, DS.Space.s)
        }
        .frame(width: DS.Layout.paletteSize.width, height: DS.Layout.paletteSize.height)
        .background(DS.Colors.surfaceRaised)
        .onAppear {
            fieldFocused = true
            // The active file's outline at once; every file of the project
            // (open tabs, then the include tree's unopened files) scanned off main.
            outlines = [ShellModel.SymbolOutline(path: model.activePath, items: model.outline)]
            selected = filteredEntries().first?.id
            Task { @MainActor in
                let all = await model.symbolPickerOutlinesOffMain()
                guard !all.isEmpty else { return }
                outlines = all
                keepSelection()
            }
            model.folderFiles.follow(model.project.projectRoot) // ProjectFolderFiles.swift
        }
        .task(id: model.folderFiles.items.count) {
            var sources = model.bibliographySources()
            sources.declaredPaths += model.folderFiles.items.map(\.path).filter(BibScanner.isBibliographyPath)
            let found = await Self.citationEntries(sources, indexed: model.completionMetadata?.citations ?? [])
            guard !Task.isCancelled else { return }
            citations = found
            keepSelection()
        }
        .onChange(of: query) { _, _ in selected = filteredEntries().first?.id }
        .onChange(of: scope) { _, _ in selected = filteredEntries().first?.id }
    }

    /// More rows arrived: the chosen one stays chosen if it is still listed.
    private func keepSelection() {
        let entries = filteredEntries()
        if selected == nil || !entries.contains(where: { $0.id == selected }) { selected = entries.first?.id }
    }

    // MARK: entries

    /// The project folder's other files the editor can show.
    static func folderEntries(_ paths: [String], besides listed: [PaletteEntry]) -> [PaletteEntry] {
        let known = Set(listed.map(\.title))
        return paths.filter { !known.contains($0) && !ProjectFolderFiles.opensElsewhere($0) }.map {
            PaletteEntry(id: "folder:\($0)", title: $0, context: "not open", payload: .file(path: $0, open: false, from: nil))
        }
    }

    /// Every entry of the project's `.bib` files, every `\bibitem` of its
    /// open documents, then what only the project index knows.
    static func citationEntries(_ sources: BibScanner.Sources, indexed: [Completion.Metadata.Item]) async -> [PaletteEntry] {
        await Task.detached(priority: .userInitiated) {
            var seen = Set<String>()
            var out: [PaletteEntry] = []
            func add(_ key: String, _ context: String, in path: String?) {
                guard seen.insert(key).inserted else { return }
                out.append(PaletteEntry(id: "cite:\(key)", title: key, context: context, payload: .citation(name: key, definedIn: path)))
            }
            for entry in BibScanner.entries(for: sources) {
                add(entry.key, [entry.documentation, entry.path].compactMap { $0 }.joined(separator: " · "), in: entry.path)
            }
            for doc in sources.documents where !BibScanner.isBibliographyPath(doc.path) {
                for item in CitationKeys.latexOccurrences(in: doc.text as NSString) where item.role == .bibitem {
                    add(item.key, "\\bibitem · \(doc.path)", in: doc.path)
                }
            }
            for item in indexed { add(item.name, item.definedIn ?? "", in: item.definedIn) }
            return out
        }.value
    }

    /// Sections and labels of every file in `outlines`; a row of another
    /// file names it (`ch4.tex line 17`), as citations name theirs.
    static func outlineEntries(_ outlines: [ShellModel.SymbolOutline], activePath: String, scope: PaletteScope) -> [PaletteEntry] {
        var out: [PaletteEntry] = []
        func place(_ path: String, _ line: Int) -> String { PaletteResultsView.Row.place(path, line: line, inFront: activePath) }
        if scope == .all || scope == .sections {
            for o in outlines {
                for item in o.items where item.kind == .section {
                    out.append(PaletteEntry(id: "outline:\(o.path)#\(item.id)", title: item.displayTitle,
                                            context: "\\\(item.command) · \(place(o.path, item.line))",
                                            payload: .outline(item, path: o.path)))
                }
            }
        }
        if scope == .all || scope == .labels {
            for o in outlines {
                for item in o.items where item.kind == .label {
                    out.append(PaletteEntry(id: "outline:\(o.path)#\(item.id)", title: item.title,
                                            context: "\\label · \(place(o.path, item.line))",
                                            payload: .outline(item, path: o.path)))
                }
            }
        }
        return out
    }

    private func allEntries() -> [PaletteEntry] {
        var out: [PaletteEntry] = []
        if scope == .all || scope == .files {
            for doc in model.chrome.listing {
                out.append(PaletteEntry(id: "file:\(doc.path)", title: doc.path,
                                        context: doc.role == .entry ? "main file" : "open",
                                        payload: .file(path: doc.path, open: true, from: nil)))
            }
            for n in model.chrome.closure.nodes where n.state == .available {
                let name = n.resolvedPath ?? n.reference.argument
                out.append(PaletteEntry(id: "file+:\(name)", title: name,
                                        context: "included from \(n.from) — not open",
                                        payload: .file(path: name, open: false, from: n.from)))
            }
            out += Self.folderEntries(model.folderFiles.items.map(\.path), besides: out)
        }
        out += Self.outlineEntries(outlines, activePath: model.activePath, scope: scope)
        if scope == .all || scope == .citations {
            out += citations
        }
        if scope == .all || scope == .commands {
            for row in CommandPaletteModel.all {
                out.append(PaletteEntry(id: "cmd:\(row.entry.title)", title: row.entry.name,
                                        context: row.entry.menu,
                                        payload: .command(row.id)))
            }
        }
        return out
    }

    private func filteredEntries() -> [PaletteEntry] {
        // `:42` is a query prefix, not a scope: it short-circuits Files /
        // Sections / … the same way the old palette replaced its list.
        if let jump = CommandPaletteModel.lineJumpInput(from: query) {
            let preview: String = {
                switch EditorNavigation.resolveLineTarget(model.activeText, input: jump, caret: model.caretUTF16) {
                case .success(let t): return "Go to line \(t.line), column \(t.column)"
                case .failure(let h): return h.message
                }
            }()
            return [PaletteEntry(id: "goto:\(jump)", title: preview,
                                 context: "⏎ jumps · esc closes", payload: .lineJump)]
        }
        return PaletteEntry.filter(allEntries(), query: query)
    }

    private func hint(_ key: String, _ what: String) -> some View {
        HStack(spacing: DS.Space.xxs) { KeyCap(key); Text(what).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary) }
    }

    private func selectedEntry(in entries: [PaletteEntry]) -> PaletteEntry? {
        entries.first { $0.id == selected } ?? entries.first
    }

    private func move(_ delta: Int, in entries: [PaletteEntry]) {
        guard !entries.isEmpty else { return }
        let i = entries.firstIndex { $0.id == selected } ?? 0
        selected = entries[(i + delta + entries.count) % entries.count].id
    }

    private func cycleScope(_ delta: Int) {
        let all = PaletteScope.allCases
        let i = all.firstIndex(of: scope) ?? 0
        scope = all[(i + delta + all.count) % all.count]
        selected = nil
    }

    private func run(_ entry: PaletteEntry?) {
        guard let entry else { return }
        switch entry.payload {
        case .command(let command):
            guard CommandPaletteModel.isRunnable(command) else {
                let e = command.entry
                model.navigationNote = "\(e.name) is a key inside the \(e.menu.lowercased()); see Help > FlashTeX Accessibility Help."
                dismiss(); return
            }
            dismiss()
            // Run after the panel is gone so panels and windows open over the main window.
            let model = model, openWindow = openWindow ?? EnvironmentValues().openWindow
            DispatchQueue.main.async { _ = CommandPaletteModel.perform(command, model: model, openWindow: openWindow) }
        case .file(let path, let open, let from):
            dismiss()
            if open { model.switchOrNote(path) }
            else {
                let role: ProjectDocument.Role = from.map { .included(from: $0) } ?? .opened
                Task { await model.openAndSwitch(path, role: role) { model.navigationNote = $0 } }
            }
        case .outline(let item, let path):
            dismiss()
            // An unopened file opens as a tab first (Go to Symbol's path).
            model.goToSymbol(SymbolPickerEntry(path: path, item: item, score: 0))
        case .citation(let name, let definedIn):
            dismiss()
            if let definedIn { Task { await model.goToCitation(name, in: definedIn) } } else { model.goToCitation(name) }
        case .lineJump:
            let q = query, model = model
            dismiss()
            DispatchQueue.main.async { _ = CommandPaletteModel.performLineJump(q, model: model) }
        }
    }
}

extension PaletteEntry {
    /// The Search Everywhere row anatomy for the AppKit results table.
    var resultRow: PaletteResultsView.Row {
        let icon: (name: String, color: NSColor)
        var shortcut: String?
        var hint = false
        switch payload {
        case .command(let command):
            icon = ("command", DS.Palette.textSecondary)
            // Only keys: commands without one list their menu path or a click there.
            shortcut = command.entry.shortcuts.first.flatMap { $0.contains(" ") ? nil : $0 }
            hint = !CommandPaletteModel.isRunnable(command)
        case .file(let path, _, _):
            let style = FileTypeStyle.of(path: path)
            icon = (style.systemImage, style.nsColor)
        case .outline(let item, _):
            icon = (OutlineItemStyle.icon(item), OutlineItemStyle.nsColor(item))
        case .citation:
            icon = ("quote.opening", DS.Palette.typeOrange)
        case .lineJump:
            icon = ("number", DS.Palette.textSecondary)
        }
        return PaletteResultsView.Row(id: id, icon: icon.name, iconColor: icon.color,
                                      title: title, context: context,
                                      shortcut: shortcut, hint: hint,
                                      accessibilityLabel: spoken)
    }

    var spoken: String {
        switch payload {
        case .command(let command): return command.entry.helpLine + (CommandPaletteModel.isRunnable(command) ? "" : " Not runnable from the palette.")
        case .file(let path, let open, _): return "\(path), \(open ? "open" : "not open"); activate to show it"
        case .outline(let item, let path): return "\(item.command) \(item.title), \(path) line \(item.line); activate to select it"
        case .citation(let name, _): return "citation \(name), \(context); activate to go to its entry"
        case .lineJump: return "\(title); activate to jump"
        }
    }
}

/// A shortcut spelling drawn as a key cap ("⌘⇧P", "Esc", "File > Export > Export PDF…").
struct KeyCap: View {
    let text: String
    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .font(DS.Fonts.monoSecondary)
            .padding(.horizontal, DS.Space.xs).padding(.vertical, DS.Space.xxs)
            .background(DS.Colors.textPrimary.opacity(DS.State.raisedFillOpacity), in: RoundedRectangle(cornerRadius: DS.Radius.control))
            .overlay(RoundedRectangle(cornerRadius: DS.Radius.control).strokeBorder(DS.Colors.textPrimary.opacity(DS.State.hairlineOpacity)))
            .lineLimit(1)
    }
}
