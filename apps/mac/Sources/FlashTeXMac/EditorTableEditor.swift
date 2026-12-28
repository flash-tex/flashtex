import AppKit
import SwiftUI

/// Editor › Edit Table… (⌃⌘B): the table around the caret as a grid in a
/// sheet, or a new table at the caret when there is none. All the reading,
/// editing and checking is `LaTeXTable` (FlashTeXEditorCore/TableModel.swift,
/// TableEditing.swift, TableText.swift, shared with the iPad); this file only
/// shows the grid, keeps the text being typed into a cell until it is
/// committed, and applies the result as one undoable edit.
@Observable
@MainActor
final class TableEditorState {
    struct Position: Hashable { var row: Int; var column: Int }
    enum Mode: Equatable { case edit, create }

    var shown = false
    private(set) var mode: Mode = .edit
    private(set) var session: LaTeXTable.Session?
    /// The document and range the table was read from (edit), or the
    /// selection the new table replaces (create).
    private(set) var path = ""
    private(set) var range = NSRange(location: 0, length: 0)
    /// Text typed into a cell and not yet committed to the table.
    var drafts: [Position: String] = [:]
    /// The cell the row, column and rule commands act on.
    var current = Position(row: 0, column: 0)
    /// The last refusal or note, shown under the grid.
    private(set) var status: String?
    private(set) var problem = false
    /// How new rules are written when the table has none to copy.
    private(set) var ruleDefault: LaTeXTable.RuleStyle = .hline

    // A new table.
    var newTable = LaTeXTable.NewTable()
    /// The environments and rule styles offered: what the document loads,
    /// plus what a `\usepackage` in this root document can add.
    private(set) var environments: [String] = ["tabular"]
    private(set) var ruleStyles: [LaTeXTable.RuleStyle] = [.hline]
    /// Packages the offered choices need that the document does not load yet.
    private(set) var missingPackages: Set<String> = []

    /// Refusals and notes as spoken (tests).
    private(set) var announcements: [String] = []

    @ObservationIgnored private unowned let model: ShellModel

    init(model: ShellModel) { self.model = model }

    var table: LaTeXTable.Table? { session?.table }

    // MARK: opening

    func openEdit(_ located: LaTeXTable.Located, path: String, ruleDefault: LaTeXTable.RuleStyle) {
        mode = .edit
        session = LaTeXTable.Session(located.table)
        self.path = path
        range = located.range
        self.ruleDefault = ruleDefault
        drafts = [:]
        current = Position(row: 0, column: 0)
        status = nil
        problem = false
        shown = true
    }

    func openCreate(path: String, selection: NSRange, environments: [String], ruleStyles: [LaTeXTable.RuleStyle], missing: Set<String>) {
        mode = .create
        session = nil
        self.path = path
        range = selection
        self.environments = environments
        self.ruleStyles = ruleStyles
        missingPackages = missing
        if !environments.contains(newTable.environment) { newTable.environment = environments[0] }
        if let r = newTable.rules, !ruleStyles.contains(r) { newTable.rules = nil }
        status = nil
        problem = false
        shown = true
    }

    // MARK: cells

    func text(at p: Position) -> String {
        if let d = drafts[p] { return d }
        return table?.rows[safe: p.row]?.cell(atColumn: p.column)?.cell.text ?? ""
    }

    func setDraft(_ text: String, at p: Position) {
        drafts[p] = text
        if problem { status = nil; problem = false }
    }

    /// Writes the cell's typed text into the table; false (and the reason
    /// shown) when it is refused. The text stays in the field either way.
    @discardableResult
    func commit(_ p: Position) -> Bool {
        guard let draft = drafts[p], var s = session else { return true }
        if draft == (table?.rows[safe: p.row]?.cell(atColumn: p.column)?.cell.text ?? "") {
            drafts[p] = nil
            return true
        }
        if let why = s.perform({ $0.settingCell(row: p.row, column: p.column, to: draft) }) {
            refuse(why.message)
            return false
        }
        session = s
        drafts[p] = nil
        return true
    }

    func commitAll() -> Bool {
        for p in drafts.keys.sorted(by: { ($0.row, $0.column) < ($1.row, $1.column) }) where !commit(p) {
            current = p
            return false
        }
        return true
    }

    /// The first column of each cell of row `r` (a `\multicolumn` is one
    /// stop), then the columns past the row's end.
    func stops(inRow r: Int) -> [Int] {
        guard let t = table, let row = t.rows[safe: r] else { return [] }
        return row.cells.map(\.column) + Array(row.span..<max(row.span, t.columnCount))
    }

    /// Tab / Shift-Tab: the next or previous cell, across rows.
    func step(forward: Bool) {
        guard commit(current), let t = table else { return }
        var r = current.row
        var list = stops(inRow: r)
        let i = list.lastIndex(where: { $0 <= current.column }) ?? 0
        if forward {
            if i + 1 < list.count { current.column = list[i + 1]; return }
            guard r + 1 < t.rows.count else { return }
            r += 1
            list = stops(inRow: r)
            current = Position(row: r, column: list.first ?? 0)
        } else {
            if i > 0 { current.column = list[i - 1]; return }
            guard r > 0 else { return }
            r -= 1
            list = stops(inRow: r)
            current = Position(row: r, column: list.last ?? 0)
        }
    }

    /// Return / ↓ / ↑: the cell above or below (the start of a spanning one).
    func stepRow(_ delta: Int) {
        guard commit(current), let t = table else { return }
        let r = current.row + delta
        guard r >= 0, r < t.rows.count else { return }
        current = Position(row: r, column: t.rows[r].cell(atColumn: current.column)?.cell.column ?? current.column)
    }

    // MARK: operations

    /// Commits the typed text, then runs `operation` on the table, keeping
    /// the current cell inside it.
    func perform(_ operation: (LaTeXTable.Table) -> Result<LaTeXTable.Table, LaTeXTable.Refusal>, moveTo: Position? = nil) {
        guard commitAll(), var s = session else { return }
        if let why = s.perform(operation) { refuse(why.message); return }
        session = s
        status = nil
        problem = false
        if let moveTo { current = moveTo }
        clampCurrent()
    }

    func clampCurrent() {
        guard let t = table, !t.rows.isEmpty else { return }
        let r = min(max(current.row, 0), t.rows.count - 1)
        let c = min(max(current.column, 0), max(t.columnCount - 1, 0))
        current = Position(row: r, column: t.rows[r].cell(atColumn: c)?.cell.column ?? c)
    }

    func insertRowAbove() { perform({ $0.insertingRow(above: current.row) }) }
    func insertRowBelow() { perform({ $0.insertingRow(below: current.row) }, moveTo: Position(row: current.row + 1, column: 0)) }
    func deleteRow() { perform({ $0.deletingRow(current.row) }) }
    func moveRow(_ delta: Int) { perform({ $0.movingRow(current.row, by: delta) }, moveTo: Position(row: current.row + delta, column: current.column)) }
    func insertColumnLeft() { perform({ $0.insertingColumn(after: current.column - 1) }) }
    func insertColumnRight() {
        let after = (table?.rows[safe: current.row]?.cell(atColumn: current.column)).map { $0.cell.column + $0.cell.span - 1 } ?? current.column
        perform({ $0.insertingColumn(after: after) }, moveTo: Position(row: current.row, column: after + 1))
    }
    func deleteColumn() { perform({ $0.deletingColumn(current.column) }) }
    func moveColumn(_ delta: Int) { perform({ $0.movingColumn(current.column, by: delta) }, moveTo: Position(row: current.row, column: current.column + delta)) }
    func setAlignment(_ letter: Character) { perform({ $0.settingAlignment(letter, column: current.column) }) }

    /// The rule above (`below == false`) or below the current row.
    func hasRule(below: Bool) -> Bool {
        guard let t = table else { return false }
        return t.boundaries[safe: current.row + (below ? 1 : 0)]?.hasRule ?? false
    }

    func setRule(below: Bool, on: Bool) {
        let b = current.row + (below ? 1 : 0)
        let style = table?.ruleStyle(default: ruleDefault) ?? ruleDefault
        perform({ $0.settingRule(boundary: b, on: on, style: style) })
    }

    /// Paste Cells: tab- or comma-separated text from `pasteboard`, escaped
    /// (plain text, not LaTeX), from the current cell on.
    func pasteCells(from pasteboard: NSPasteboard = .general) {
        guard let text = pasteboard.string(forType: .string), !text.isEmpty else {
            refuse("The clipboard holds no text to paste.")
            return
        }
        let grid = LaTeXTable.pastedCells(text)
        perform({ $0.pasting(grid, row: current.row, column: current.column) })
        if !problem {
            let cols = grid.map(\.count).max() ?? 0
            note("Pasted \(grid.count) row\(grid.count == 1 ? "" : "s") of \(cols) cell\(cols == 1 ? "" : "s").")
        }
    }

    func undo() {
        drafts = [:]
        session?.undo()
        clampCurrent()
    }

    func redo() {
        drafts = [:]
        session?.redo()
        clampCurrent()
    }

    var canUndo: Bool { session?.canUndo ?? false }
    var canRedo: Bool { session?.canRedo ?? false }

    // MARK: notes

    func refuse(_ message: String) {
        NSSound.beep()
        status = message
        problem = true
        announce(message)
    }

    func note(_ message: String) {
        status = message
        problem = false
        announce(message)
    }

    private func announce(_ message: String) {
        announcements.append(message)
        NSAccessibility.post(element: NSApp as Any, notification: .announcementRequested,
                             userInfo: [.announcement: message, .priority: NSAccessibilityPriorityLevel.high.rawValue])
    }

    /// Why the active document cannot take a table edit: a read-only package
    /// input, or a Live Share viewer.
    static func editRefusal(readOnlyNote: String?, liveShareViewer: Bool) -> String? {
        if let readOnlyNote { return "This file cannot be edited: \(readOnlyNote)." }
        if liveShareViewer { return "A Live Share viewer cannot edit this document." }
        return nil
    }
}

extension Array {
    fileprivate subscript(safe i: Int) -> Element? { i >= 0 && i < count ? self[i] : nil }
}

// MARK: - model

extension ShellModel {
    private static var tableEditorKey = 0
    /// The Edit Table sheet's state (see `TableEditorState`).
    var tableEditor: TableEditorState {
        if let existing = objc_getAssociatedObject(self, &Self.tableEditorKey) as? TableEditorState { return existing }
        let state = TableEditorState(model: self)
        objc_setAssociatedObject(self, &Self.tableEditorKey, state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return state
    }

    func tableEditRefusal() -> String? {
        TableEditorState.editRefusal(readOnlyNote: project.readOnlyNote(for: activePath),
                                     liveShareViewer: liveShare.link(for: activePath) != nil && !liveShare.canEdit)
    }

    /// The root document's text: its preamble says which packages are loaded.
    var tableEntryText: String {
        documents.first(where: { $0.path == project.entryPath })?.text ?? activeText
    }

    /// ⌃⌘B: the table around the caret in the grid, or the new-table form
    /// when there is none; refused (beep and VoiceOver) in a read-only
    /// document, for a Live Share viewer, or on a table it cannot read.
    func presentTableEditor() {
        revealEditor()
        if let why = tableEditRefusal() { refuseTableEditor(why); return }
        let text = activeText as NSString
        let caret = min(caretUTF16, text.length)
        let entry = tableEntryText
        let booktabs = LaTeXTable.loadsPackage("booktabs", in: entry)
        switch LaTeXTable.locate(in: text, caret: caret, indentUnit: EditorPreferences.shared.indentString) {
        case .failure(let why)?:
            refuseTableEditor(why.message)
        case .success(let located)?:
            tableEditor.openEdit(located, path: activePath, ruleDefault: booktabs ? .booktabs : .hline)
        case nil:
            let root = LaTeXTable.isRootDocument(activeText)
            var missing: Set<String> = []
            var envs = ["tabular"]
            if mathModeAtCaret == true {
                envs = ["array"]
            } else if LaTeXTable.loadsPackage("tabularx", in: entry) {
                envs.append("tabularx")
            } else if root {
                envs.append("tabularx"); missing.insert("tabularx")
            }
            var styles: [LaTeXTable.RuleStyle] = [.hline]
            if booktabs {
                styles.append(.booktabs)
            } else if root {
                styles.append(.booktabs); missing.insert("booktabs")
            }
            let length = min(caretLengthUTF16, text.length - caret)
            tableEditor.openCreate(path: activePath, selection: NSRange(location: caret, length: max(length, 0)),
                                   environments: envs, ruleStyles: styles, missing: missing)
        }
    }

    /// Apply (⌘Return): the whole change as one undoable edit of the active
    /// document, if it still holds the table as it was read.
    func applyTableEditor() {
        let state = tableEditor
        if let why = tableEditRefusal() { state.refuse(why); return }
        guard state.path == activePath else {
            state.refuse("The table is in \(state.path); switch back to it to apply.")
            return
        }
        guard pendingEdit == nil else {
            state.refuse("Another edit is still being applied; try again.")
            return
        }
        let text = activeText as NSString
        switch state.mode {
        case .edit:
            guard state.commitAll(), let session = state.session else { return }
            guard NSMaxRange(state.range) <= text.length, text.substring(with: state.range) == session.original.source else {
                state.refuse("The table changed in the editor since the sheet opened; nothing was applied. Close the sheet and open it again.")
                return
            }
            guard let edit = session.edit else {
                state.shown = false
                navigationNote = "The table is unchanged."
                return
            }
            let at = NSRange(location: state.range.location + edit.range.location, length: edit.range.length)
            pendingEdit = .init(path: activePath, nsRange: at, text: edit.replacement, token: nextEditToken(),
                                revision: editorRevision, caretAfter: at.location, actionName: "Edit Table")
            state.shown = false
            navigationNote = "Edited the \(session.table.environment) (undo with ⌘Z)."
        case .create:
            guard NSMaxRange(state.range) <= text.length else { state.refuse("The document changed; open the sheet again."); return }
            let needs: String?
            if state.newTable.rules == .booktabs, state.missingPackages.contains("booktabs") {
                needs = "booktabs"
            } else if state.newTable.environment == "tabularx", state.missingPackages.contains("tabularx") {
                needs = "tabularx"
            } else {
                needs = nil
            }
            // Both need a package: the second goes in the same edit.
            var plan: LaTeXTable.InsertionPlan
            switch LaTeXTable.insertionPlan(state.newTable, in: activeText, selection: state.range,
                                            indentUnit: EditorPreferences.shared.indentString, addPackage: needs) {
            case .failure(let why): state.refuse(why.message); return
            case .success(let p): plan = p
            }
            if needs == "booktabs", state.newTable.environment == "tabularx", state.missingPackages.contains("tabularx"),
               let ins = LaTeXTable.packageInsertion("tabularx", in: activeText) {
                plan.edits.append(LaTeXEditing.LineEdit(range: NSRange(location: ins.location, length: 0), replacement: ins.text))
                if ins.location <= state.range.location { plan.caret += (ins.text as NSString).length }
            }
            let first = plan.edits[0]
            pendingEdit = .init(path: activePath, nsRange: first.range, text: first.replacement, token: nextEditToken(),
                                revision: editorRevision, groupedEdits: plan.edits.count > 1 ? plan.edits : [],
                                caretAfter: plan.caret, actionName: "Insert Table")
            if plan.edits.count > 1 {
                selection = .init(path: activePath, nsRange: NSRange(location: plan.caret, length: 0), token: (selection?.token ?? 0) + 1)
            }
            state.shown = false
            navigationNote = "Inserted a \(state.newTable.rows) × \(state.newTable.columns) \(state.newTable.environment)"
                + (plan.edits.count > 1 ? " and its \\usepackage" : "") + " (undo with ⌘Z)."
        }
    }

    func refuseTableEditor(_ message: String) {
        navigationNote = message
        statusSpeech.skip(note: message)
        tableEditor.refuse(message)
    }
}

// MARK: - sheet

struct TableEditorSheet: View {
    @Environment(ShellModel.self) var model
    static let identifier = "table.editor"

    var body: some View {
        let state = model.tableEditor
        Group {
            switch state.mode {
            case .edit: TableGridEditor(state: state)
            case .create: NewTableForm(state: state)
            }
        }
        .accessibilityIdentifier(Self.identifier)
    }
}

/// The status line and the Cancel / Apply buttons both modes end with.
private struct TableEditorFooter: View {
    var state: TableEditorState
    var applyTitle: String
    var apply: () -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: DS.Space.m) {
            Text(state.status ?? "")
                .font(DS.Fonts.secondary)
                .foregroundStyle(state.problem ? DS.Colors.severityWarning : DS.Colors.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityIdentifier(TableEditorSheet.identifier + ".status")
            Spacer()
            Button("Cancel") { state.shown = false }
                .keyboardShortcut(.cancelAction)
            Button(applyTitle) { apply() }
                .keyboardShortcut(.return, modifiers: [.command])
                .help("\(applyTitle) (⌘Return): one undoable edit")
                .accessibilityIdentifier(TableEditorSheet.identifier + ".apply")
        }
        .padding(.horizontal, DS.Space.l).padding(.vertical, DS.Space.m)
    }
}

private struct TableGridEditor: View {
    @Environment(ShellModel.self) var model
    var state: TableEditorState
    @FocusState private var focused: TableEditorState.Position?
    /// A one-column cell's narrowest width; a `\multicolumn` gets this per column.
    private static let cellMinWidth: CGFloat = 80

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            toolbar
                .padding(.horizontal, DS.Space.l).padding(.vertical, DS.Space.m)
            Divider()
            if let t = state.table {
                ScrollView([.horizontal, .vertical]) {
                    grid(t).padding(DS.Space.l)
                }
            }
            Divider()
            TableEditorFooter(state: state, applyTitle: "Apply") { model.applyTableEditor() }
        }
        .frame(minWidth: DS.Layout.searchWindowMinWidth, idealWidth: DS.Layout.pickerWindowSize.width,
               minHeight: DS.Layout.searchWindowMinHeight, idealHeight: DS.Layout.pickerWindowSize.height)
        .onAppear { focused = state.current }
        .onChange(of: state.current) { _, now in if focused != now { focused = now } }
        .onChange(of: focused) { old, now in
            // A click into another cell: the one left is committed first.
            guard let now, now != state.current else { return }
            if let old, !state.commit(old) { focused = old; return }
            state.current = now
        }
    }

    // MARK: toolbar

    private var toolbar: some View {
        let t = state.table
        let column = t?.columns?[safe: state.current.column]
        let letters: [Character] = t?.environment == "tabulary" ? ["L", "C", "R", "J"] : ["l", "c", "r"]
        return VStack(alignment: .leading, spacing: DS.Space.s) {
            HStack(spacing: DS.Space.s) {
                Text("\\begin{\(t?.environment ?? "")}{\(t?.specText ?? "")}")
                    .font(DS.Fonts.mono).foregroundStyle(DS.Colors.textSecondary)
                    .lineLimit(1).truncationMode(.middle)
                    .accessibilityLabel("Table \(t?.environment ?? ""), \(t?.rows.count ?? 0) rows, \(t?.columnCount ?? 0) columns, spec \(t?.specText ?? "")")
                Spacer()
                Button { state.undo() } label: { Image(systemName: "arrow.uturn.backward") }
                    .disabled(!state.canUndo).help("Undo the last table change").accessibilityLabel("Undo table change")
                Button { state.redo() } label: { Image(systemName: "arrow.uturn.forward") }
                    .disabled(!state.canRedo).help("Redo").accessibilityLabel("Redo table change")
                Button("Paste Cells") { state.pasteCells() }
                    .keyboardShortcut("v", modifiers: [.command, .shift])
                    .help("Paste tab- or comma-separated text from the clipboard into the cells from the current one (⌘⇧V); special characters are escaped")
            }
            HStack(spacing: DS.Space.s) {
                Text("Row").font(DS.Fonts.header).accessibilityHidden(true)
                toolButton("Insert Row Above", "arrow.up.to.line", "⌃⌥↑") { state.insertRowAbove() }
                    .keyboardShortcut(.upArrow, modifiers: [.control, .option])
                toolButton("Insert Row Below", "arrow.down.to.line", "⌃⌥↓") { state.insertRowBelow() }
                    .keyboardShortcut(.downArrow, modifiers: [.control, .option])
                toolButton("Move Row Up", "arrow.up", "⌃⌥⇧↑") { state.moveRow(-1) }
                    .keyboardShortcut(.upArrow, modifiers: [.control, .option, .shift])
                toolButton("Move Row Down", "arrow.down", "⌃⌥⇧↓") { state.moveRow(1) }
                    .keyboardShortcut(.downArrow, modifiers: [.control, .option, .shift])
                toolButton("Delete Row", "minus.rectangle", "⌃⌥⌫") { state.deleteRow() }
                    .keyboardShortcut(.delete, modifiers: [.control, .option])
                Toggle("Rule Above", isOn: Binding(get: { state.hasRule(below: false) }, set: { state.setRule(below: false, on: $0) }))
                    .toggleStyle(.checkbox)
                    .help("A full-width rule above the current row, written like the table's others (\\hline or \\toprule/\\midrule)")
                Toggle("Rule Below", isOn: Binding(get: { state.hasRule(below: true) }, set: { state.setRule(below: true, on: $0) }))
                    .toggleStyle(.checkbox)
                    .help("A full-width rule below the current row (\\hline or \\midrule/\\bottomrule)")
            }
            HStack(spacing: DS.Space.s) {
                Text("Column").font(DS.Fonts.header).accessibilityHidden(true)
                toolButton("Insert Column Left", "arrow.left.to.line", "⌃⌥←") { state.insertColumnLeft() }
                    .keyboardShortcut(.leftArrow, modifiers: [.control, .option])
                toolButton("Insert Column Right", "arrow.right.to.line", "⌃⌥→") { state.insertColumnRight() }
                    .keyboardShortcut(.rightArrow, modifiers: [.control, .option])
                toolButton("Move Column Left", "arrow.left", "⌃⌥⇧←") { state.moveColumn(-1) }
                    .keyboardShortcut(.leftArrow, modifiers: [.control, .option, .shift])
                toolButton("Move Column Right", "arrow.right", "⌃⌥⇧→") { state.moveColumn(1) }
                    .keyboardShortcut(.rightArrow, modifiers: [.control, .option, .shift])
                toolButton("Delete Column", "minus.square", "⌃⌥⇧⌫") { state.deleteColumn() }
                    .keyboardShortcut(.delete, modifiers: [.control, .option, .shift])
                Picker("Alignment", selection: Binding(get: { column?.alignment ?? " " }, set: { state.setAlignment($0) })) {
                    ForEach(letters, id: \.self) { Text(String($0)).tag($0) }
                }
                .pickerStyle(.segmented)
                .fixedSize()
                .disabled(column?.alignment == nil)
                .help(column.map { $0.alignment == nil ? "Column \(state.current.column + 1) is \($0.spec): change it in the source" : "Alignment of column \(state.current.column + 1)" }
                      ?? (t?.specProblem ?? "The column spec could not be read"))
                .accessibilityLabel("Alignment of column \(state.current.column + 1)")
            }
        }
    }

    private func toolButton(_ title: String, _ symbol: String, _ keys: String, action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: symbol) }
            .help("\(title) (\(keys))")
            .accessibilityLabel(title)
    }

    // MARK: grid

    private func grid(_ t: LaTeXTable.Table) -> some View {
        Grid(alignment: .leading, horizontalSpacing: DS.Space.xs, verticalSpacing: DS.Space.xs) {
            GridRow {
                Text("").accessibilityHidden(true)
                ForEach(0..<t.columnCount, id: \.self) { c in
                    Text(t.columns?[safe: c]?.spec ?? "?")
                        .font(DS.Fonts.monoSecondary).foregroundStyle(DS.Colors.textTertiary)
                        .accessibilityLabel("Column \(c + 1) spec \(t.columns?[safe: c]?.spec ?? "unknown")")
                }
            }
            ForEach(0..<t.rows.count, id: \.self) { r in
                boundaryNote(t, r)
                GridRow {
                    Text("\(r + 1)").font(DS.Fonts.monoSecondary).foregroundStyle(DS.Colors.textTertiary)
                        .help(t.rows[r].terminator.isEmpty ? "The last row, written without \\\\" : "Ends with \(t.rows[r].terminator)")
                        .accessibilityHidden(true)
                    ForEach(t.rows[r].cells.indices, id: \.self) { j in
                        cellField(t, row: r, cell: t.rows[r].cells[j])
                            .gridCellColumns(t.rows[r].cells[j].span)
                    }
                    ForEach(Array(t.rows[r].span..<max(t.rows[r].span, t.columnCount)), id: \.self) { c in
                        missingField(row: r, column: c)
                    }
                }
            }
            boundaryNote(t, t.rows.count)
        }
    }

    /// Rules and read-only pieces between rows, as written.
    @ViewBuilder
    private func boundaryNote(_ t: LaTeXTable.Table, _ b: Int) -> some View {
        if let boundary = t.boundaries[safe: b], !(boundary.rules + boundary.notes).isEmpty {
            GridRow {
                Text("").accessibilityHidden(true)
                Text((boundary.rules + boundary.notes).joined(separator: "  "))
                    .font(DS.Fonts.monoSecondary).foregroundStyle(DS.Colors.textSecondary)
                    .lineLimit(2).truncationMode(.tail)
                    .gridCellColumns(max(t.columnCount, 1))
                    .accessibilityLabel((b == 0 ? "Above row 1: " : "Below row \(b): ") + (boundary.rules + boundary.notes).joined(separator: ", ") + ", read-only")
            }
        }
    }

    private func label(row r: Int, cell: LaTeXTable.Cell) -> String {
        var s = "Row \(r + 1), column \(cell.column + 1)"
        if cell.span > 1 { s = "Row \(r + 1), columns \(cell.column + 1) to \(cell.column + cell.span), \\multicolumn" }
        if let n = cell.rowSpan { s += ", \\multirow over \(n) rows" }
        return s
    }

    private func cellField(_ t: LaTeXTable.Table, row r: Int, cell: LaTeXTable.Cell) -> some View {
        let p = TableEditorState.Position(row: r, column: cell.column)
        var notes: [String] = []
        if let spec = cell.multicolumnSpec { notes.append("\\multicolumn{\(cell.span)}{\(spec)}{…}") }
        if let n = cell.rowSpan { notes.append("\\multirow{\(n)}") }
        notes += cell.comments
        return field(p, label: label(row: r, cell: cell), help: notes.joined(separator: "  "))
            .frame(minWidth: Self.cellMinWidth * CGFloat(cell.span))
    }

    /// A column past the row's end: typing there adds the cells up to it.
    private func missingField(row r: Int, column c: Int) -> some View {
        field(TableEditorState.Position(row: r, column: c), label: "Row \(r + 1), column \(c + 1), not in the source yet", help: "Not written in this row yet")
            .frame(minWidth: Self.cellMinWidth)
            .opacity(0.7)
    }

    private func field(_ p: TableEditorState.Position, label: String, help: String) -> some View {
        TextField("", text: Binding(get: { state.text(at: p) }, set: { state.setDraft($0, at: p) }))
            .textFieldStyle(.roundedBorder)
            .font(DS.Fonts.mono)
            .focused($focused, equals: p)
            .help(help)
            .accessibilityLabel(label)
            .accessibilityHint(help)
            .onSubmit { state.stepRow(1) }
            .onKeyPress(.tab, phases: .down) { press in state.step(forward: !press.modifiers.contains(.shift)); return .handled }
            .onKeyPress(KeyEquivalent("\u{19}")) { state.step(forward: false); return .handled } // Shift-Tab arrives as backtab
            .onKeyPress(.upArrow) { state.stepRow(-1); return .handled }
            .onKeyPress(.downArrow) { state.stepRow(1); return .handled }
    }
}

private struct NewTableForm: View {
    @Environment(ShellModel.self) var model
    @Bindable var state: TableEditorState

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: DS.Space.m) {
                Text("Insert Table").font(.title2.bold())
                Text("There is no table at the caret: this inserts a new one.")
                    .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: DS.Space.m, verticalSpacing: DS.Space.m) {
                    count("Rows", $state.newTable.rows, in: 1...200)
                    count("Columns", $state.newTable.columns, in: 1...50)
                    if state.environments.count > 1 {
                        row("Environment") {
                            Picker("Environment", selection: $state.newTable.environment) {
                                ForEach(state.environments, id: \.self) { env in
                                    Text(env + (state.missingPackages.contains(env) ? " (adds \\usepackage{\(env)})" : "")).tag(env)
                                }
                            }
                            .accessibilityLabel("Environment")
                        }
                    }
                    if state.newTable.environment != "tabularx" {
                        row("Alignment") {
                            Picker("Alignment", selection: $state.newTable.alignment) {
                                Text("Left").tag(Character("l"))
                                Text("Center").tag(Character("c"))
                                Text("Right").tag(Character("r"))
                            }
                            .pickerStyle(.segmented)
                            .accessibilityLabel("Column alignment")
                        }
                    }
                    row("Rules") {
                        Picker("Rules", selection: $state.newTable.rules) {
                            Text("None").tag(LaTeXTable.RuleStyle?.none)
                            ForEach(state.ruleStyles, id: \.self) { style in
                                Text(style == .hline ? "\\hline" : "booktabs" + (state.missingPackages.contains("booktabs") ? " (adds \\usepackage{booktabs})" : ""))
                                    .tag(LaTeXTable.RuleStyle?.some(style))
                            }
                        }
                        .accessibilityLabel("Rules")
                    }
                }
            }
            .padding(DS.Space.l)
            Divider()
            TableEditorFooter(state: state, applyTitle: "Insert") { model.applyTableEditor() }
        }
        .frame(width: DS.Layout.sheetWidth)
    }

    /// A setting under the others, its name at the left as they have it.
    private func row(_ name: String, @ViewBuilder _ control: () -> some View) -> some View {
        GridRow {
            Text(name + ":").gridColumnAlignment(.trailing).accessibilityHidden(true)
            control().labelsHidden().fixedSize()
        }
    }

    private func count(_ name: String, _ value: Binding<Int>, in range: ClosedRange<Int>) -> some View {
        row(name) {
            HStack(spacing: DS.Space.s) {
                Text("\(value.wrappedValue)").monospacedDigit().accessibilityHidden(true)
                Stepper(name, value: value, in: range)
                    .accessibilityLabel(name)
                    .accessibilityValue("\(value.wrappedValue)")
            }
        }
    }
}
