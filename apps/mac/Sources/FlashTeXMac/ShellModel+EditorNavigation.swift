import AppKit
import SwiftUI
import FlashTeXProtocol

/// Sheet state for the editor navigation commands (EditorNavigation.swift):
/// Rename Symbol…, Wrap Selection in Environment…, Wrap Selection in
/// Command…, Go to Symbol…, Go to Line….
struct EditorNavigationState: Equatable {
    /// Closing the sheet (Cancel, Esc) ends an Apply still at work on its plan.
    var renameShown = false {
        didSet { if !renameShown, oldValue { renameApply &+= 1 } }
    }
    /// Which Apply may still change the documents (`applyRenameSymbol`).
    var renameApply = 0
    var renameSymbol: EditorNavigation.Symbol?
    /// The name in the field. A plan is for one name only: changing the name
    /// drops it, so Apply (and Return) can never write the earlier name.
    var renameNewName = "" {
        didSet {
            guard renameNewName != oldValue, renamePlan != nil else { return }
            renamePlan = nil
            renameStatus = "The name changed: plan again."
        }
    }
    var renamePlan: EditorNavigation.RenamePlan?
    /// Apply is at work: a second click does nothing.
    var renameApplying = false
    var renameStatus = ""
    var wrapShown = false
    var wrapCommandShown = false
    var symbolPickerShown = false
    var changeShown = false
    var changeName = ""
    /// VoiceOver announcements posted for a refused Change Environment (tests).
    var changeAnnouncements: [String] = []
    var goToLineShown = false
    var goToLineInput = ""
    var goToLineHint = ""
    /// Caret/selection when the Go to Line sheet opened, restored on Esc.
    var goToLineRestore: GoToLineCaret?
    /// Evidence for tests: rename plans applied (label, count).
    var renamesApplied: [String] = []
}

/// Snapshot of the editor caret used to restore on Esc from Go to Line.
struct GoToLineCaret: Equatable {
    var caret: Int
    var length: Int
}

/// One entry of the Go to Symbol picker: an outline item of one document.
struct SymbolPickerEntry: Identifiable, Equatable {
    var path: String
    var item: DocumentOutline.Item
    var score: Int
    var id: String { path + "#" + item.id }

    /// Its row in the picker, drawn as the command palette's are.
    func resultRow(inFront activePath: String) -> PaletteResultsView.Row {
        .init(id: id, icon: OutlineItemStyle.icon(item), iconColor: OutlineItemStyle.nsColor(item),
              title: item.title.isEmpty ? "(untitled)" : item.title,
              context: "\(item.kind == .section ? "\\" + item.command : item.kind.rawValue) · \(PaletteResultsView.Row.place(path, line: item.line, inFront: activePath))",
              accessibilityLabel: "\(item.command) \(item.title), line \(item.line) in \(path)")
    }
}

extension ShellModel {
    // MARK: environments

    /// Goes to `ns` in the active document, or selects it (the same `Selection` token the
    /// preview click uses, so the editor scrolls to it and keeps the keyboard).
    func selectInEditor(_ ns: NSRange, path: String? = nil, selects: Bool = false) {
        if let path, path != activePath, case .refused(let why) = project.switchDocument(to: path) { navigationNote = why; return }
        selection = .init(path: activePath, nsRange: ns, token: (selection?.token ?? 0) + 1, selects: selects)
        caretUTF16 = ns.location
        caretLengthUTF16 = selects ? ns.length : 0
    }

    /// ⌘⇧A: select the innermost environment around the caret; when the
    /// selection already is a whole environment, its parent.
    func selectEnvironment() {
        let text = activeText as NSString
        let sel = NSRange(location: min(caretUTF16, text.length), length: min(caretLengthUTF16, text.length - min(caretUTF16, text.length)))
        guard let pair = EditorNavigation.selectEnvironment(around: sel, in: text) else {
            navigationNote = sel.length > 0 && EditorNavigation.enclosingEnvironment(at: sel.location, in: text) != nil
                ? "The selection is the outermost environment." : "The caret is not inside an environment."
            return
        }
        let whole = pair.whole(limit: text.length)
        selectInEditor(whole, selects: true)
        let lines = SourceEditorView.lineColumn(text: activeText, utf16: whole.location)?.line ?? 0
        let end = SourceEditorView.lineColumn(text: activeText, utf16: max(whole.location, NSMaxRange(whole) - 1))?.line ?? lines
        navigationNote = "Selected \\begin{\(pair.name)}…\\end{\(pair.name)}" + (pair.end == nil ? " (unclosed)" : "") + " (lines \(lines)–\(end))."
    }

    /// The Wrap sheets show the text they are about to change.
    func presentWrapInEnvironment() { revealEditor(); editorNavigation.wrapShown = true }
    func presentWrapInCommand() { revealEditor(); editorNavigation.wrapCommandShown = true }

    /// ⌘⇧W: wrap the selection in `env` — one undoable edit through the
    /// pending-edit path, then the caret at the body start.
    func wrapSelection(inEnvironment env: String) {
        let name = env.trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty, name.allSatisfy({ $0.isLetter || $0 == "*" }) else { navigationNote = "“\(env)” is not an environment name."; return }
        guard caretIsOnScreen() else { return }
        let text = activeText as NSString
        let sel = NSRange(location: min(caretUTF16, text.length), length: min(caretLengthUTF16, text.length - min(caretUTF16, text.length)))
        let wrap = EditorNavigation.wrap(selection: sel, in: text, environment: name, indentUnit: EditorPreferences.shared.indentString,
                                         rules: EditorPreferences.shared.environmentRules)
        pendingEdit = .init(path: activePath, nsRange: wrap.range, text: wrap.replacement, token: nextEditToken(), revision: editorRevision,
                            caretAfter: wrap.selection.location, undoRestoresSelection: true) // at once: `selection` waits while keys were just typed
        // Applied after the edit lands (the view applies the pending edit first, then the newest selection).
        selection = .init(path: activePath, nsRange: wrap.selection, token: (selection?.token ?? 0) + 1)
        editorNavigation.wrapShown = false
        navigationNote = "Wrapped in \\begin{\(name)}…\\end{\(name)} (undo with ⌘Z)."
    }

    // MARK: wrap in a command

    /// Whether the caret is in math mode (Completion.isMathMode over the
    /// active text); nil when there is no text to ask. The shortcuts below
    /// treat nil as text.
    var mathModeAtCaret: Bool? {
        let text = activeText as NSString
        guard text.length > 0 else { return nil }
        return Completion.isMathMode(in: text, caretUTF16: min(caretUTF16, text.length))
    }

    /// ⌘⇧B: `\textbf{…}`, or `\mathbf{…}` in math mode.
    func wrapSelectionBold() {
        wrapSelection(inCommand: EditorNavigation.wrapCommand(text: "textbf", math: "mathbf", mathMode: mathModeAtCaret))
    }

    /// ⌘I: `\emph{…}`, or `\mathit{…}` in math mode.
    func wrapSelectionEmphasis() {
        wrapSelection(inCommand: EditorNavigation.wrapCommand(text: "emph", math: "mathit", mathMode: mathModeAtCaret))
    }

    /// ⌘U: `\underline{…}` (valid in both modes).
    func wrapSelectionUnderline() { wrapSelection(inCommand: "underline") }

    /// ⌘⌥W (and the three shortcuts above): `\command{…}` around the
    /// selection — one undoable edit through the pending-edit path, the
    /// caret after the `}`; with nothing selected the caret sits between the
    /// braces and the editor tracks the `}` as a pending closer.
    func wrapSelection(inCommand command: String) {
        var name = command.trimmingCharacters(in: .whitespaces)
        if name.hasPrefix("\\") { name.removeFirst() }
        guard !name.isEmpty, name.allSatisfy({ $0.isLetter || $0 == "*" }) else { navigationNote = "“\(command)” is not a command name."; return }
        guard caretIsOnScreen() else { return }
        let text = activeText as NSString
        let sel = NSRange(location: min(caretUTF16, text.length), length: min(caretLengthUTF16, text.length - min(caretUTF16, text.length)))
        let wrap = EditorNavigation.wrap(selection: sel, in: text, command: name)
        var edit = PendingEdit(path: activePath, nsRange: wrap.range, text: wrap.replacement, token: nextEditToken(), revision: editorRevision,
                               caretAfter: wrap.selection.location, undoRestoresSelection: true)
        edit.trackedCloser = EditorKeyHandling.programmaticCloser(in: wrap.replacement, insertedAt: wrap.range.location, caretUTF16: wrap.selection.location)
        pendingEdit = edit
        selection = .init(path: activePath, nsRange: wrap.selection, token: (selection?.token ?? 0) + 1)
        editorNavigation.wrapCommandShown = false
        navigationNote = "Wrapped in \\\(name){…} (undo with ⌘Z)."
    }

    // MARK: rename symbol

    /// ⌘⇧R: the symbol under the caret becomes the rename sheet's subject.
    /// On a citation key (a cite command's key, a `\bibitem` or a `.bib`
    /// entry) the citation rename sheet opens instead (ShellModel+ProjectEdits.swift).
    func presentRenameSymbol() {
        revealEditor()
        if let cite = citationKeyAtCaret() { citationRename.present(key: cite.key); return }
        let text = activeText as NSString
        guard let symbol = EditorNavigation.symbol(at: min(caretUTF16, text.length), in: text) else {
            navigationNote = "The caret is not on a \\label/\\ref key, a citation key or a command."; return
        }
        if case .command(let name) = symbol, definition(ofCommand: name) == nil {
            navigationNote = "\\\(name) has no \\newcommand/\\def definition in the project; only user-defined commands are renamed."; return
        }
        editorNavigation.renameSymbol = symbol
        editorNavigation.renameNewName = { if case .command(let n) = symbol { return n } else if case .label(let k) = symbol { return k }; return "" }()
        editorNavigation.renamePlan = nil
        editorNavigation.renameStatus = ""
        editorNavigation.renameShown = true
    }

    /// Open documents in project order, the active one first.
    private var renameDocuments: [(path: String, text: String)] {
        let active = documents.filter { $0.path == activePath }.map { ($0.path, $0.text) }
        return active + documents.filter { $0.path != activePath }.map { ($0.path, $0.text) }
    }

    /// What a rename covers (#2696): the open documents (`renameDocuments`),
    /// then the files of the `\input`/`\include` tree that are not open,
    /// read from disk. Renaming the open tabs alone left every `\ref` in an
    /// unopened chapter pointing at a label that no longer exists.
    /// Called off the main thread: a book is read and scanned here.
    nonisolated private static func renameScope(open: [(path: String, text: String)], _ inputs: ProjectDocuments.DiscoveryInputs)
        -> (documents: [(path: String, text: String)], unopened: Set<String>) {
        guard let root = inputs.root else { return (open, []) }
        let openPaths = Set(open.map(\.path))
        var out = open
        var unopened = Set<String>()
        for path in ProjectDocuments.discoverClosure(inputs).paths where !openPaths.contains(path) && !unopened.contains(path) {
            guard case .file(let url) = ProjectDocuments.rootedFile(path, under: root),
                  let attrs = try? FileManager.default.attributesOfItem(atPath: url.path),
                  (attrs[.size] as? Int ?? 0) <= ProjectIncludes.maxDocumentBytes,
                  let data = try? Data(contentsOf: url), let text = String(exactUTF8: data) else { continue }
            out.append((path, text))
            unopened.insert(path)
        }
        return (out, unopened)
    }

    private enum RenamePlanning: @unchecked Sendable { case plan(EditorNavigation.RenamePlan), exists, unused }

    nonisolated private static func planRename(_ symbol: EditorNavigation.Symbol, to name: String, open: [(path: String, text: String)],
                                               _ inputs: ProjectDocuments.DiscoveryInputs) -> RenamePlanning {
        let target: EditorNavigation.Symbol = { if case .label = symbol { return .label(name) } else { return .command(name) } }()
        let scope = renameScope(open: open, inputs)
        if scope.documents.contains(where: { !EditorNavigation.occurrences(of: target, in: $0.text as NSString).isEmpty }) { return .exists }
        guard var plan = EditorNavigation.renamePlan(symbol, to: name, in: scope.documents) else { return .unused }
        plan.unopened = plan.documents.compactMap { scope.unopened.contains($0.path) ? $0.path : nil }
        let planned = Set(plan.documents.map(\.path))
        plan.texts = Dictionary(scope.documents.filter { planned.contains($0.path) }.map { ($0.path, $0.text) }, uniquingKeysWith: { first, _ in first })
        return .plan(plan)
    }

    /// Plans the rename over the open documents and the rest of the
    /// include tree (nothing is changed). The files are read and scanned off
    /// the main thread; a name typed meanwhile drops the plan.
    func planRenameSymbol() async {
        guard let symbol = editorNavigation.renameSymbol else { return }
        let newName = editorNavigation.renameNewName.trimmingCharacters(in: .whitespaces)
        if let why = EditorNavigation.nameProblem(newName, for: symbol) { editorNavigation.renameStatus = "Refused: \(why)."; editorNavigation.renamePlan = nil; return }
        let normalized = newName.hasPrefix("\\") ? String(newName.dropFirst()) : newName
        let unchanged: Bool = { if case .command(let n) = symbol { return n == normalized }; if case .label(let k) = symbol { return k == normalized }; return false }()
        if unchanged { editorNavigation.renameStatus = "The new name is the current name."; editorNavigation.renamePlan = nil; return }
        let open = renameDocuments, inputs = project.closureInputs()
        let planning = await Task.detached(priority: .userInitiated) { Self.planRename(symbol, to: normalized, open: open, inputs) }.value
        guard editorNavigation.renameSymbol == symbol,
              editorNavigation.renameNewName.trimmingCharacters(in: .whitespaces) == newName else { return }
        let plan: EditorNavigation.RenamePlan
        switch planning {
        case .plan(let made): plan = made
        case .exists:
            let shown: EditorNavigation.Symbol = { if case .label = symbol { return .label(normalized) } else { return .command(normalized) } }()
            editorNavigation.renameStatus = "Refused: \(shown.displayName) already exists in the project."; editorNavigation.renamePlan = nil; return
        case .unused:
            editorNavigation.renameStatus = "No occurrence of \(symbol.displayName) in the project."; editorNavigation.renamePlan = nil; return
        }
        editorNavigation.renamePlan = plan
        let opens = plan.unopened.isEmpty ? "" : "; \(plan.unopened.count) of the files \(plan.unopened.count == 1 ? "is" : "are") not open and will open as tabs (\(plan.unopened.joined(separator: ", ")))"
        editorNavigation.renameStatus = "Proposal: \(plan.summary) — one undoable edit per open document\(opens). Nothing is changed until you click Apply."
    }

    /// Apply after review: one grouped undoable edit in the active buffer
    /// and a direct replacement in the other open buffers. The rename is
    /// planned again first: when the project no longer gives the plan on
    /// screen, the new one is shown and nothing is changed.
    func applyRenameSymbol() async {
        guard let reviewed = editorNavigation.renamePlan, !editorNavigation.renameApplying else { return } // (a second click)
        editorNavigation.renameApplying = true
        defer { editorNavigation.renameApplying = false }
        let apply = editorNavigation.renameApply
        await planRenameSymbol()
        // The sheet was closed while the project was read: nothing is renamed.
        guard editorNavigation.renameApply == apply else { return }
        guard let plan = editorNavigation.renamePlan else { return } // refused now; the status says why
        guard plan == reviewed else {
            editorNavigation.renameStatus = "The project changed since the plan, so nothing was renamed. Check the new plan. " + editorNavigation.renameStatus
            return
        }
        let label = "Rename \(plan.symbol.displayName) to \(plan.newName)"
        var applied = 0, occurrences = 0
        var changed: [String] = [], refused: [String] = []
        for doc in plan.documents {
            if !documents.contains(where: { $0.path == doc.path }) {
                // A file of the include tree that was not open: it opens as
                // a tab, and the rename goes into its buffer (saved like any
                // edit) only if the file still holds the text planned on.
                _ = await project.openDocument(doc.path, role: .included(from: project.entryPath))
            }
            guard let i = documents.firstIndex(where: { $0.path == doc.path }) else { refused.append("\(doc.path) (could not be opened)"); continue }
            // Opening a file suspends: any buffer may have changed meanwhile.
            guard let planned = plan.texts[doc.path], documents[i].text.sameBytes(as: planned) else { changed.append(doc.path); continue }
            // The caret stays where it was, moved by the renames before it
            // (#2726: the edit's whole span was left selected).
            guard let edits = ProjectSearch.FileEdits.make(path: doc.path, text: documents[i].text, edits: doc.ranges.map {
                .init(location: $0.location, length: $0.length, text: doc.replacement)
            }) else { refused.append("\(doc.path) (the places to change could not be worked out)"); continue }
            if let why = editOpenDocument(edits, actionName: "Rename Symbol") { refused.append("\(doc.path) (\(why))"); continue }
            if doc.path == activePath { revealEditor() } // EditorVisibility.swift: an edit the user confirmed shows its text
            applied += 1
            occurrences += doc.ranges.count
        }
        let skipped = (changed.isEmpty ? "" : " Not renamed in \(changed.joined(separator: ", ")): changed since the plan; plan again.")
            + (refused.isEmpty ? "" : " Not renamed in \(refused.joined(separator: ", ")).")
        editorNavigation.renameStatus = "\(label): \(applied) of \(plan.documents.count) file\(plan.documents.count == 1 ? "" : "s") changed (⌘Z undoes it in each one).\(skipped)"
        if occurrences > 0 { editorNavigation.renamesApplied.append("\(label): \(occurrences)") }
        editorNavigation.renamePlan = nil
        editorNavigation.renameShown = false
        navigationNote = editorNavigation.renameStatus
    }

    // MARK: go to definition

    /// The first `\newcommand`/`\def`/… of `\name` in the open documents (active first).
    func definition(ofCommand name: String, environment: Bool = false) -> (path: String, definition: EditorNavigation.Definition)? {
        for doc in renameDocuments {
            if let d = EditorNavigation.definition(of: name, in: doc.text as NSString, environment: environment) { return (doc.path, d) }
        }
        return nil
    }

    /// ⌃⌘J / ⌘-click on `\foo`: go to its definition (switching documents
    /// when it lives in another open one); labels, citations, files and
    /// environments keep their existing routes (`goToMatching`).
    func goToDefinition() {
        let text = activeText as NSString
        let caret = min(caretUTF16, text.length)
        // Any natbib/biblatex cite command (options, several keys, `\cites`)
        // and a `.bib` crossref: the entry (CitationKeys, FlashTeXEditorCore).
        if let cite = citationKeyAtCaret(), cite.role == .cite || cite.role == .entryReference {
            goToCitation(cite.key)
            return
        }
        switch EditorIntelligence.definitionTarget(in: text, at: caret) {
        case .command(let name)?: goToDefinition(ofCommand: name)
        case .environment(let name)?:
            if let hit = definition(ofCommand: name, environment: true) { reveal(hit) }
            else if let far = unopenedDefinition(ofCommand: name, environment: true) { revealUnopened(far, name: name, environment: true) }
            else if let hit = packageDefinition(ofCommand: name, environment: true) { goToPackageDefinition(hit) } // ShellModel+PackageNavigation.swift
            else { goToMatching() }
        case .label?: goToMatching()
        case .citation(let key)?: goToCitation(key)
        case .file(let path, _)?:
            Task { @MainActor [weak self] in
                await self?.openAndSwitch(path, role: .opened) { self?.navigationNote = $0 }
            }
        case nil: navigationNote = "The caret is not on a command, reference or file."
        }
    }

    /// ⌃⌘J on a `\cite` key: its entry in the project's bibliography
    /// (`@article{key,`), the `.bib` opening as a tab (#2756: citations had
    /// no route at all). The files are read off the main thread.
    func goToCitation(_ key: String) {
        let sources = bibliographySources(), token = navigationToken
        Task { @MainActor [weak self] in
            let entry = await Task.detached(priority: .userInitiated) { BibScanner.entries(for: sources).first { $0.key == key } }.value
            guard let self, self.navigationToken == token else { return } // went elsewhere meanwhile
            guard let entry else {
                self.navigationNote = "No entry \(key) in the project's bibliography files."
                return
            }
            await self.goToCitation(key, in: entry.path)
        }
    }

    /// Opens `path` at the entry of `key`: `@article{key,` in a `.bib`,
    /// `\bibitem{key}` in a LaTeX file.
    func goToCitation(_ key: String, in path: String) async {
        let opened = await openAndSwitch(path, role: .opened) { navigationNote = $0 }
        guard opened, activePath == path else { return }
        let ns = activeText as NSString
        let place: NSRange?
        if BibScanner.isBibliographyPath(path) {
            let pattern = "@[A-Za-z]+\\s*[{(]\\s*" + NSRegularExpression.escapedPattern(for: key) + "\\s*,"
            place = (try? NSRegularExpression(pattern: pattern))?.firstMatch(in: activeText, range: NSRange(location: 0, length: ns.length))?.range
        } else {
            place = CitationKeys.latexOccurrences(in: ns).first { $0.role == .bibitem && $0.key == key }?.range
        }
        guard let place else {
            navigationNote = "\(path) no longer has the entry \(key)."
            return
        }
        selectInEditor(place)
        let line = SourceEditorView.lineColumn(text: activeText, utf16: place.location)?.line ?? 0
        navigationNote = "Bibliography entry \(key) at line \(line) in \(path)."
    }

    func goToDefinition(ofCommand name: String) {
        guard let hit = definition(ofCommand: name) else {
            // Not in an open document: a file of the include tree that is not
            // open (#2741), then a package or class file of the project
            // (ShellModel+PackageNavigation.swift).
            if let far = unopenedDefinition(ofCommand: name) { revealUnopened(far, name: name, environment: false); return }
            if let packageHit = packageDefinition(ofCommand: name) { goToPackageDefinition(packageHit); return }
            navigationNote = "\\\(name) has no \\newcommand/\\def/\\DeclareMathOperator definition in the project's files or packages" + (EditorIntelligence.CommandDocs.documentation(for: name) != nil ? " (a standard command)." : ".")
            return
        }
        reveal(hit)
    }

    /// The first definition of `\name` in a file of the include tree that is not open.
    func unopenedDefinition(ofCommand name: String, environment: Bool = false) -> (path: String, definition: EditorNavigation.Definition)? {
        for doc in unopenedTreeDocuments() {
            if let d = EditorNavigation.definition(of: name, in: doc.text as NSString, environment: environment) { return (doc.path, d) }
        }
        return nil
    }

    /// Opens the definition's file as a tab, then goes to the definition in
    /// the text as opened (a buffer kept from an earlier session may differ
    /// from the disk).
    private func revealUnopened(_ hit: (path: String, definition: EditorNavigation.Definition), name: String, environment: Bool) {
        Task { @MainActor [weak self] in
            guard let self else { return }
            let opened = await self.openAndSwitch(hit.path, role: .included(from: self.project.entryPath)) { self.navigationNote = $0 }
            guard opened, self.activePath == hit.path else { return }
            if let d = EditorNavigation.definition(of: name, in: self.activeText as NSString, environment: environment) { self.reveal((hit.path, d)) }
        }
    }

    private func reveal(_ hit: (path: String, definition: EditorNavigation.Definition)) {
        selectInEditor(hit.definition.range, path: hit.path)
        navigationNote = "Definition: \(hit.definition.summary) at line \(hit.definition.line)" + (hit.path == activePath ? "." : " in \(hit.path).")
    }

    // MARK: go to symbol

    /// Outline items of every open document, then of the include tree's
    /// unopened files (#2741), ranked by `query` (all of them, in document
    /// order, for the empty query).
    func symbolPickerEntries(query: String) -> [SymbolPickerEntry] {
        Self.symbolPickerEntries(query: query, outlines: (renameDocuments + unopenedTreeDocuments()).map { SymbolOutline(path: $0.path, items: DocumentOutline.scan($0.text)) })
    }

    /// One open document's outline, what Go to Symbol ranks.
    struct SymbolOutline: Equatable {
        var path: String
        var items: [DocumentOutline.Item]
    }

    /// The outlines of every open document (active first), scanned off the
    /// main thread once when Go to Symbol opens. The sheet used to scan every
    /// document on each body evaluation: each typed letter and each arrow
    /// key, 240 ms per scan of a 1.9 MB book (debug build).
    /// The include tree's unopened files come after them, walked (until the
    /// chrome has a closure), stat'ed and read off the main thread too
    /// (ShellModel+UnopenedTree.swift; the review of #2749).
    func symbolPickerOutlinesOffMain() async -> [SymbolOutline] {
        let open: [(path: String, text: String)] = renameDocuments
        let far: [UnopenedTreeCache.Document] = await unopenedTreeDocumentsOffMain()
        let openPaths: Set<String> = Set(open.map(\.path))
        var out: [SymbolOutline] = []
        for doc in open {
            out.append(SymbolOutline(path: doc.path, items: await DocumentOutline.scanOffMain(doc.text)))
        }
        for doc in far where !openPaths.contains(doc.path) {
            out.append(SymbolOutline(path: doc.path, items: await DocumentOutline.scanOffMain(doc.text)))
        }
        return out
    }

    /// `outlines`' items ranked by `query` (all of them, in document order,
    /// for the empty query); no scanning.
    static func symbolPickerEntries(query: String, outlines: [SymbolOutline]) -> [SymbolPickerEntry] {
        var out: [SymbolPickerEntry] = []
        for outline in outlines {
            for item in outline.items {
                guard let score = EditorNavigation.fuzzyScore(query, in: item.title) ?? (query.isEmpty ? 0 : EditorNavigation.fuzzyScore(query, in: item.command)) else { continue }
                out.append(SymbolPickerEntry(path: outline.path, item: item, score: score))
            }
        }
        return query.isEmpty ? out : out.enumerated().sorted { ($1.element.score, $0.offset) < ($0.element.score, $1.offset) }.map(\.element)
    }

    func goToSymbol(_ entry: SymbolPickerEntry) {
        editorNavigation.symbolPickerShown = false
        guard !documents.contains(where: { $0.path == entry.path }) else { reveal(outlineItem: entry.item, in: entry.path); return }
        // A file of the include tree that is not open: it opens as a tab,
        // and the item is found again in the text as opened.
        Task { @MainActor [weak self] in
            guard let self else { return }
            let opened = await self.openAndSwitch(entry.path, role: .included(from: self.project.entryPath)) { self.navigationNote = $0 }
            guard opened, self.activePath == entry.path else { return }
            self.reveal(outlineItem: entry.item, in: entry.path)
        }
    }

    /// ⌘⇧T: the picker of headings, environments and labels.
    func presentSymbolPicker() {
        guard mayOpenSheet() else { return }
        editorNavigation.symbolPickerShown = true
    }

    // MARK: go to line

    /// ⌘L: open the Go to Line field, remembering the caret so Esc can restore it.
    func presentGoToLine() {
        guard mayOpenSheet() else { return }
        editorNavigation.goToLineRestore = GoToLineCaret(caret: caretUTF16, length: caretLengthUTF16)
        editorNavigation.goToLineInput = ""
        editorNavigation.goToLineHint = EditorNavigation.emptyLineTargetHint
        editorNavigation.goToLineShown = true
    }

    /// Live hint as the sheet field changes; does not move the caret.
    func refreshGoToLineHint() {
        let input = editorNavigation.goToLineInput
        switch EditorNavigation.resolveLineTarget(activeText, input: input, caret: caretUTF16) {
        case .success(let t): editorNavigation.goToLineHint = "Line \(t.line), column \(t.column)"
        case .failure(let h): editorNavigation.goToLineHint = h.message
        }
    }

    /// Return: select the resolved caret (clamped) and ask the editor to centre
    /// it the same way Jump to Selection does. False when the field is invalid
    /// (the sheet stays open with the hint).
    @discardableResult
    func applyGoToLine(_ input: String? = nil) -> Bool {
        let typed = input ?? editorNavigation.goToLineInput
        switch EditorNavigation.resolveLineTarget(activeText, input: typed, caret: caretUTF16) {
        case .failure(let h):
            editorNavigation.goToLineHint = h.message
            VoiceOver.say(h.message, .high)
            return false
        case .success(let target):
            editorNavigation.goToLineRestore = nil
            editorNavigation.goToLineShown = false
            editorNavigation.goToLineInput = ""
            editorNavigation.goToLineHint = ""
            selectInEditor(NSRange(location: target.utf16, length: 0))
            navigationNote = "Line \(target.line), column \(target.column)."
            DispatchQueue.main.async { EditorFindAction.centerSelection() }
            return true
        }
    }

    /// Esc: close without moving, restoring the caret/selection from when the sheet opened.
    func cancelGoToLine() {
        let saved = editorNavigation.goToLineRestore
        editorNavigation.goToLineRestore = nil
        editorNavigation.goToLineShown = false
        editorNavigation.goToLineInput = ""
        editorNavigation.goToLineHint = ""
        if let saved {
            caretUTF16 = saved.caret
            caretLengthUTF16 = saved.length
            selection = .init(path: activePath, nsRange: NSRange(location: saved.caret, length: saved.length),
                              token: (selection?.token ?? 0) + 1, restores: true, passive: true)
        }
    }

    // MARK: hover peek

    /// The user's own definition of `\name`, for the hover (EditorIntelligence
    /// quick info): from the open documents, else from a package input of
    /// the project (`packageDefinition`), named by its file.
    func definitionSummary(forCommand name: String) -> String? {
        if let hit = definition(ofCommand: name) {
            return hit.definition.summary + " (line \(hit.definition.line)" + (hit.path == activePath ? ")" : " in \(hit.path))")
        }
        guard let hit = packageDefinition(ofCommand: name) else { return nil }
        return hit.definition.summary + " (line \(hit.definition.line) in \(hit.input.path))"
    }
}

// MARK: - sheets

/// The four sheets, attached to the main window with one modifier (ContentView.swift).
struct EditorNavigationSheets: ViewModifier {
    @Environment(ShellModel.self) var model

    func body(content: Content) -> some View {
        @Bindable var model = model
        content
            .sheet(isPresented: $model.editorNavigation.renameShown) { RenameSymbolSheet().environment(model) }
            .sheet(isPresented: Binding(get: { model.citationRename.shown }, set: { model.citationRename.shown = $0 })) { CitationRenameSheet().environment(model) } // ShellModel+ProjectEdits.swift
            .sheet(isPresented: Binding(get: { model.projectSearch.shown }, set: { model.projectSearch.shown = $0 })) { ProjectSearchSheet().environment(model) } // Find in Project (ProjectSearchPanel.swift)
            .sheet(isPresented: Binding(get: { model.addCitation.shown }, set: { model.addCitation.shown = $0 })) { AddCitationSheet().environment(model) } // Editor > Add Citation… (AddCitation.swift)
            .sheet(isPresented: Binding(get: { model.compare.shown }, set: { if !$0 { model.compare.close() } })) { CompareSheet().environment(model) } // File > Compare With… (CompareVersions.swift)
            .sheet(isPresented: Binding(get: { model.proofread.shown }, set: { if !$0 { model.proofread.close() } })) { ProofreadSheet().environment(model) } // File > Check Before Submitting… (ProofreadSheet.swift)
            .sheet(isPresented: Binding(get: { model.accessiblePDF.shown }, set: { if !$0 { model.accessiblePDF.close() } })) { AccessiblePDFSheet().environment(model) } // File > Export > Export Accessible PDF… (AccessiblePDFSheet.swift)
            .sheet(isPresented: Binding(get: { model.webExport.shown }, set: { if !$0 { model.webExport.close() } })) { WebExportSheet().environment(model) } // File > Export > Export as Web Page or E-Book… (WebExportSheet.swift)
            .sheet(isPresented: Binding(get: { model.submissionPackage.shown }, set: { if !$0 { model.submissionPackage.close() } })) { PackageSheet().environment(model) } // File > Export > Package for Submission… (PackageSubmission.swift)
            .sheet(isPresented: Binding(get: { model.versionHistory.shown }, set: { if !$0 { model.versionHistory.close() } })) { VersionHistorySheet().environment(model) } // File > Version History… (VersionHistorySheet.swift)
            .sheet(isPresented: $model.editorNavigation.wrapShown) { WrapEnvironmentSheet().environment(model) }
            .sheet(isPresented: $model.editorNavigation.wrapCommandShown) { WrapCommandSheet().environment(model) }
            .sheet(isPresented: $model.editorNavigation.changeShown) { ChangeEnvironmentSheet().environment(model) }
            .sheet(isPresented: Binding(get: { model.tableEditor.shown }, set: { model.tableEditor.shown = $0 })) { TableEditorSheet().environment(model) } // Edit Table (EditorTableEditor.swift)
            .sheet(isPresented: $model.editorNavigation.symbolPickerShown) { SymbolPickerSheet().environment(model) }
            .sheet(isPresented: $model.editorNavigation.goToLineShown, onDismiss: {
                if model.editorNavigation.goToLineRestore != nil { model.cancelGoToLine() }
            }) { GoToLineSheet().environment(model) }
    }
}

/// Rename Symbol: the symbol, the new name, Plan (review per file) and Apply.
struct RenameSymbolSheet: View {
    @Environment(ShellModel.self) var model
    @FocusState private var focused: Bool
    static let identifier = "rename.symbol"

    var body: some View {
        @Bindable var model = model
        let state = model.editorNavigation
        VStack(alignment: .leading, spacing: DS.Space.m) {
            Text("Rename \(state.renameSymbol?.displayName ?? "symbol")").font(.title2.bold()).lineLimit(2).truncationMode(.middle)
            HStack {
                if case .command = state.renameSymbol { Text("\\").font(.body.monospaced()).foregroundStyle(DS.Colors.textSecondary) }
                TextField("New name", text: $model.editorNavigation.renameNewName)
                    .textFieldStyle(.roundedBorder).font(.body.monospaced())
                    .focused($focused)
                    .accessibilityLabel("New name")
                    .onSubmit { Task { if state.renamePlan == nil { await model.planRenameSymbol() } else { await model.applyRenameSymbol() } } }
                    .onKeyPress(.escape) { model.editorNavigation.renameShown = false; return .handled }
            }
            if let plan = state.renamePlan {
                List {
                    ForEach(plan.documents, id: \.path) { doc in
                        HStack {
                            Text(doc.path).font(.body.monospaced())
                            Spacer()
                            Text("\(doc.ranges.count) occurrence\(doc.ranges.count == 1 ? "" : "s")").foregroundStyle(DS.Colors.textSecondary)
                        }
                    }
                }
                .frame(minHeight: DS.Layout.diagnosticsListMinHeight, maxHeight: DS.Layout.sheetListMaxHeight)
                .accessibilityLabel("Rename plan: \(plan.summary)")
            }
            Text(state.renameStatus).font(.caption).foregroundStyle(DS.Colors.textSecondary).fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier(Self.identifier + ".status")
            HStack {
                Spacer()
                Button("Cancel") { model.editorNavigation.renameShown = false }.keyboardShortcut(.cancelAction)
                Button("Plan Rename") { Task { await model.planRenameSymbol() } }
                Button("Apply") { Task { await model.applyRenameSymbol() } }
                    .keyboardShortcut(.defaultAction)
                    .disabled(state.renamePlan == nil)
            }
        }
        .padding(DS.Space.xl)
        .frame(width: DS.Layout.sheetWidth)
        .onAppear { focused = true }
        .accessibilityIdentifier(Self.identifier)
    }
}

/// Wrap Selection in Environment: an environment name with completion-like
/// suggestions (the common ones first, then every environment the document uses).
struct WrapEnvironmentSheet: View {
    @Environment(ShellModel.self) var model
    static let identifier = "wrap.environment"
    static let common = ["itemize", "enumerate", "equation", "align", "figure", "table", "center", "theorem", "proof", "verbatim", "minipage", "tabular"]

    /// The document's environments, scanned off the main thread when the
    /// sheet opens (a scan of a 1.9 MB book is 240 ms in a debug build).
    @State private var used: [String] = []

    static func candidates(used: some Sequence<String>) -> [String] {
        common + Set(used).subtracting(common).sorted()
    }

    var body: some View {
        WrapNameSheet(title: "Wrap Selection in Environment", fieldLabel: "Environment name", identifier: Self.identifier,
                      candidates: Self.candidates(used: used),
                      wrap: { model.wrapSelection(inEnvironment: $0) },
                      cancel: { model.editorNavigation.wrapShown = false })
        .task {
            used = await DocumentOutline.scanOffMain(model.activeText).filter { $0.kind == .environment }.map(\.title)
        }
    }
}

/// Wrap Selection in Command… (⌘⌥W): a command name with the same suggestion
/// UI (common text and math commands first, then the document's own macros).
struct WrapCommandSheet: View {
    @Environment(ShellModel.self) var model
    static let identifier = "wrap.command"
    static let common = ["textbf", "emph", "textit", "underline", "texttt", "textsc", "textsf", "mathbf", "mathit", "mathrm", "mathcal", "mathbb", "text", "footnote", "url", "verb"]

    var candidates: [String] {
        let declared = Set(Completion.declaredCommands(in: model.activeText))
        return Self.common + declared.subtracting(Self.common).sorted()
    }

    var body: some View {
        WrapNameSheet(title: "Wrap Selection in Command", fieldLabel: "Command name", identifier: Self.identifier,
                      candidates: candidates,
                      wrap: { model.wrapSelection(inCommand: $0) },
                      cancel: { model.editorNavigation.wrapCommandShown = false })
    }
}

/// The shared sheet behind both wrap commands: a name field, fuzzy-filtered
/// suggestion chips, Return wraps with the field (or the first suggestion
/// when the field is empty), Esc cancels.
struct WrapNameSheet: View {
    let title: String
    let fieldLabel: String
    let identifier: String
    let candidates: [String]
    let wrap: (String) -> Void
    let cancel: () -> Void
    @State private var name = ""
    @FocusState private var focused: Bool

    var suggestions: [String] {
        name.isEmpty ? candidates : candidates.filter { EditorNavigation.fuzzyScore(name, in: $0) != nil }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: DS.Space.m) {
            Text(title).font(.title2.bold())
            TextField(fieldLabel, text: $name)
                .textFieldStyle(.roundedBorder).font(.body.monospaced())
                .focused($focused)
                .accessibilityLabel(fieldLabel)
                .onSubmit { wrap(name.isEmpty ? (suggestions.first ?? "") : name) }
                .onKeyPress(.escape) { cancel(); return .handled }
            ScrollView {
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 100))], alignment: .leading, spacing: DS.Space.xs) {
                    ForEach(suggestions, id: \.self) { candidate in
                        Button(candidate) { wrap(candidate) }
                            .buttonStyle(.bordered).controlSize(.small).font(.body.monospaced())
                    }
                }
            }
            .frame(maxHeight: DS.Layout.searchPreviewMaxHeight)
            HStack {
                Spacer()
                Button("Cancel") { cancel() }.keyboardShortcut(.cancelAction)
                Button("Wrap") { wrap(name) }.keyboardShortcut(.defaultAction).disabled(name.isEmpty)
            }
        }
        .padding(DS.Space.xl)
        .frame(width: DS.Layout.settingsWidth)
        .onAppear { focused = true }
        .accessibilityIdentifier(identifier)
    }
}

/// Go to Symbol: fuzzy picker over every heading, environment and label of
/// the open documents and the include tree's other files.
struct SymbolPickerSheet: View {
    @Environment(ShellModel.self) var model
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @State private var selected: String?
    /// Scanned once, off the main thread, when the sheet opens; nil until then.
    @State private var outlines: [ShellModel.SymbolOutline]?
    @FocusState private var focused: Bool
    static let identifier = "symbol.picker"

    private var entries: [SymbolPickerEntry] {
        guard let outlines else { return [] }
        return Array(ShellModel.symbolPickerEntries(query: query, outlines: outlines).prefix(200))
    }

    var body: some View {
        let rows = entries
        VStack(spacing: 0) {
            HStack(spacing: DS.Space.m) {
                Image(systemName: "number").foregroundStyle(DS.Colors.textSecondary)
                TextField("Go to heading, environment or label…", text: $query)
                    .textFieldStyle(.plain).font(.title3)
                    .focused($focused)
                    .accessibilityLabel("Symbol search")
                    .onKeyPress(.downArrow) { move(1, in: rows); return .handled }
                    .onKeyPress(.upArrow) { move(-1, in: rows); return .handled }
                    .onKeyPress(.return) { if let e = rows.first(where: { $0.id == selected }) ?? rows.first { model.goToSymbol(e) }; return .handled }
                    .onKeyPress(.escape) { model.editorNavigation.symbolPickerShown = false; return .handled }
                Text("\(rows.count)").font(.caption).foregroundStyle(DS.Colors.textSecondary).monospacedDigit()
            }
            .padding(.horizontal, DS.Space.l).padding(.vertical, DS.Space.m)
            Divider()
            if outlines == nil {
                ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if rows.isEmpty {
                ContentUnavailableView.search(text: query).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                PaletteResultsView(rows: rows.map { $0.resultRow(inFront: model.activePath) }, selectedID: selected,
                                   onRun: { id in if let e = rows.first(where: { $0.id == id }) { model.goToSymbol(e) } },
                                   onSelect: { selected = $0 },
                                   label: "Headings, environments and labels",
                                   query: query)
                .accessibilityIdentifier(Self.identifier)
            }
        }
        .frame(width: DS.Layout.pickerWindowSize.width, height: DS.Layout.pickerWindowSize.height)
        .onAppear { focused = true; selected = rows.first?.id }
        .task {
            outlines = await model.symbolPickerOutlinesOffMain()
            if selected == nil { selected = entries.first?.id }
        }
        .onChange(of: query) { _, _ in selected = entries.first?.id }
    }

    private func move(_ delta: Int, in rows: [SymbolPickerEntry]) {
        guard !rows.isEmpty else { return }
        let i = rows.firstIndex { $0.id == selected } ?? 0
        selected = rows[(i + delta + rows.count) % rows.count].id
    }
}

/// Go to Line: a single field styled like the command palette. Return jumps
/// and centres; Esc restores the caret from when the sheet opened.
struct GoToLineSheet: View {
    @Environment(ShellModel.self) var model
    @FocusState private var focused: Bool
    static let identifier = "goto.line"

    var body: some View {
        @Bindable var model = model
        VStack(spacing: 0) {
            HStack(spacing: DS.Space.m) {
                Image(systemName: "number").foregroundStyle(DS.Colors.textSecondary)
                TextField("Line, line:column, or +N/−N", text: $model.editorNavigation.goToLineInput)
                    .textFieldStyle(.plain).font(DS.Fonts.field)
                    .focused($focused)
                    .accessibilityLabel("Go to line")
                    .onSubmit { _ = model.applyGoToLine() }
                    .onKeyPress(.escape) { model.cancelGoToLine(); return .handled }
                    .onChange(of: model.editorNavigation.goToLineInput) { _, _ in model.refreshGoToLineHint() }
            }
            .padding(.horizontal, DS.Space.l).padding(.vertical, DS.Space.m)
            Divider()
            HStack {
                Text(model.editorNavigation.goToLineHint)
                    .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                    .accessibilityIdentifier(Self.identifier + ".hint")
                Spacer()
                hint("⏎", "go"); hint("esc", "cancel")
            }
            .padding(.horizontal, DS.Space.l).padding(.vertical, DS.Space.s)
        }
        .frame(width: DS.Layout.sheetNarrowWidth)
        .onAppear { focused = true; model.refreshGoToLineHint() }
        .accessibilityIdentifier(Self.identifier)
    }

    private func hint(_ key: String, _ what: String) -> some View {
        HStack(spacing: DS.Space.xxs) { KeyCap(key); Text(what).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary) }
    }
}
