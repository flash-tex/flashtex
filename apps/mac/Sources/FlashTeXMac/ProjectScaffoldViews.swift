import AppKit
import ObjectiveC
import Observation
import SwiftUI
import UniformTypeIdentifiers

/// The sheets behind File › New Project… / New File… and the sidebar's
/// Rename… / Delete… (ProjectScaffold.swift holds the logic). Folder
/// choice goes through an injectable provider so tests never show a panel.
@MainActor
@Observable
final class ProjectScaffoldState {
    enum Sheet: Identifiable, Equatable {
        case newProject
        case newFile
        case rename(path: String)
        case move(path: String)
        case delete(path: String)
        case missingFile(MissingIncludeFix.QuickFix, places: [String], from: [String])
        var id: String {
            switch self {
            case .newProject: "new-project"
            case .newFile: "new-file"
            case .rename(let p): "rename:" + p
            case .move(let p): "move:" + p
            case .delete(let p): "delete:" + p
            case .missingFile(let fix, _, _): "missing:" + fix.path
            }
        }
    }

    var sheet: Sheet?
    /// Folder the New Project sheet writes into (remembered for the session).
    var folder: URL?
    var projectName = "Untitled"
    var template: ProjectTemplate = .articleWithSections
    var newFileName = ""
    /// Where the caret was when New File… opened: in the main file, in its body.
    private var caretInMainFile = false
    private var caretInBody = false
    /// The box in New File…: ticked where the line would work (`\input` in
    /// the body, `\usepackage` above it) until the user says otherwise.
    var insertReference: Bool {
        get { insertChoice ?? (caretInMainFile && (NewFilePath.referenceCommand(for: newFilePath ?? "")?.hasPrefix("\\usepackage") == true) != caretInBody) }
        set { insertChoice = newValue }
    }
    private var insertChoice: Bool?
    private var newFilePath: String? { try? NewFilePath.resolve(newFileName).get() }
    var renameTo = ""
    /// Destination folder of the Move to… sheet (rooted; empty = the root).
    var moveTo = ""
    /// The files that refer to the file being renamed or moved, as the sheet names them.
    private(set) var references = ProjectDocuments.MoveReferences()
    /// Last refusal / outcome, shown in the sheet.
    var note: String? { didSet { offersAnyway = false } }
    /// The refusal was for captures that can't be read: Rename/Move Anyway leaves them behind.
    private(set) var offersAnyway = false

    /// Chooses the project folder (an NSOpenPanel in the app; tests inject a URL).
    @ObservationIgnored var chooseFolder: (ShellModel) async -> URL? = { model in
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.canCreateDirectories = true
        panel.message = "Choose the folder the new project folder is created in"
        panel.prompt = "Choose"
        return await panel.choose(for: model)
    }

    /// Asks before overwriting existing template files: tests inject an
    /// answer; nil is the app's alert (`askOverwrite`), which names the files
    /// open in this window.
    @ObservationIgnored var confirmOverwrite: (([String]) -> Bool)?
    /// The same for files dropped on the tree whose names are taken, and why
    /// they can't be replaced (ProjectDrop.swift).
    @ObservationIgnored var confirmTaken: (([String], String?) -> Taken)?
    /// Moves a file to the Trash; tests have a folder of their own.
    @ObservationIgnored var trash: @Sendable (URL) throws -> URL = { try ProjectDrop.trash($0) }

    private func askOverwrite(_ paths: [String], open: [String]) -> Bool {
        if let confirmOverwrite { return confirmOverwrite(paths) }
        let alert = NSAlert()
        alert.messageText = "Replace \(paths.joined(separator: ", "))?"
        alert.informativeText = open.isEmpty
            ? "The folder already contains these template files. Replacing them overwrites their content; other files in the folder are left alone."
            : "\(open.joined(separator: ", ")) \(open.count == 1 ? "is" : "are") open in this window: replacing overwrites \(open.count == 1 ? "it" : "them") with the template. "
                + "The current text is kept as a snapshot (File › Restore Unsaved Snapshot…). Other files in the folder are left alone."
        let replace = alert.addButton(withTitle: "Replace")
        replace.hasDestructiveAction = true
        replace.keyEquivalent = "" // never the default: Return replaces nothing
        alert.addButton(withTitle: "Cancel")
        return alert.runModal() == .alertFirstButtonReturn
    }

    /// Whether `a` and `b` are the same file or folder on disk, by file
    /// identity: APFS is case-insensitive by default, so `~/P/Thesis` is
    /// `~/P/thesis`, which a path comparison (even with symlinks resolved)
    /// misses. An item that is not on disk is never the same.
    static func sameItem(_ a: URL, _ b: URL) -> Bool {
        let key: Set<URLResourceKey> = [.fileResourceIdentifierKey]
        guard let x = (try? a.resourceValues(forKeys: key))?.fileResourceIdentifier,
              let y = (try? b.resourceValues(forKeys: key))?.fileResourceIdentifier else { return false }
        return x.isEqual(y)
    }

    /// The template files under `root` that are open in this window (the
    /// entry, or an open member), by template path.
    private func openFiles(_ paths: [String], under root: URL) -> [String] {
        let open = openDocumentURLs()
        return paths.filter { rel in
            let url = root.appendingPathComponent(rel)
            return open.contains { Self.sameItem(url, $0) }
        }
    }

    /// Every open document's file (the entry and each member).
    private func openDocumentURLs() -> [URL] {
        guard let entry = model.documentURL else { return [] }
        guard let projectRoot = model.project.projectRoot else { return [entry] }
        let members = model.documents.map(\.path).filter { $0 != model.project.entryPath }
        return [entry] + members.map { projectRoot.appendingPathComponent($0) }
    }

    /// Whether creating the project in `root` writes into this window's open
    /// project: `root` is its folder, or one of the template files is open.
    private func writesIntoOpenProject(_ root: URL, conflicts: [String]) -> Bool {
        if let projectRoot = model.project.projectRoot, Self.sameItem(root, projectRoot) { return true }
        return !openFiles(conflicts, under: root).isEmpty
    }

    @ObservationIgnored unowned let model: ShellModel

    init(model: ShellModel) { self.model = model }

    func presentNewProject() {
        note = nil
        if folder == nil { folder = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first }
        sheet = .newProject
    }

    func presentNewFile() {
        guard model.project.projectRoot != nil else {
            model.navigationNote = "Save this document first (⌘S). A new file goes in its folder."
            return
        }
        note = nil
        newFileName = ""
        insertChoice = nil
        caretInMainFile = model.activePath == model.project.entryPath
        caretInBody = caretInMainFile && NewFilePath.isInBody(model.activeText, caretUTF16: model.caretUTF16)
        sheet = .newFile
    }

    func presentRename(_ path: String) {
        if let why = model.project.changeRefusal(for: path) { model.navigationNote = "Cannot rename \(path): \(why)"; return }
        note = nil; renameTo = path; references = model.project.references(to: path, changing: .name); sheet = .rename(path: path)
    }

    /// Move to… (the keyboard route to what dragging a row does; ProjectMove.swift).
    func presentMove(_ path: String, intoFolder folder: String? = nil) {
        if let why = model.project.changeRefusal(for: path) { model.navigationNote = "Cannot move \(path): \(why)"; return }
        note = nil; moveTo = folder ?? MoveTarget.folder(of: path)
        references = model.project.references(to: path, changing: .folder)
        sheet = .move(path: path)
    }

    /// A row dropped on another folder: moved at once when no other file
    /// refers to it, else the Move to… sheet asks first and names the files
    /// that would change.
    func dropMove(_ path: String, intoFolder folder: String) async {
        guard model.project.references(to: path, changing: .folder).isEmpty else { presentMove(path, intoFolder: folder); return }
        let outcome = await model.project.moveDocument(path, intoFolder: folder, reviewed: .init())
        if case .refused(let why) = outcome, model.project.unreadableCaptures { // the sheet has Move Anyway
            presentMove(path, intoFolder: folder)
            refused(why)
            return
        }
        model.navigationNote = model.project.status
    }

    /// Tests give the window's own Undo (`ProjectDocuments.offerUndo`).
    @ObservationIgnored var undoManager: UndoManager?

    /// The tree's "missing, create" row: makes the file at once when the
    /// project has no other of its name, else asks which one was meant.
    func openMissingFile(_ argument: String, from: String) async {
        if let root = model.project.projectRoot, let fix = MissingIncludeFix.quickFix(for: argument, from: from, projectRoot: root) {
            let places = await Task.detached { MissingIncludeFix.places(for: fix, under: root) }.value
            if !places.isEmpty {
                // Every file that loads it, once each.
                var files = [from]
                let inputs = model.project.closureInputs() // (every chapter is read: off the main thread)
                let closure = await Task.detached { ProjectDocuments.discoverClosure(inputs) }.value
                for n in closure.missing where n.missingPath == fix.path && !files.contains(n.from) { files.append(n.from) }
                note = nil
                sheet = .missingFile(fix, places: places, from: files)
                return
            }
        }
        _ = await model.project.createMissingInclude(argument, from: from) // or says why it can't
        model.navigationNote = model.project.status
    }

    func resolveMissingFile(_ fix: MissingIncludeFix.QuickFix, _ choice: MissingIncludeFix.Choice, in files: [String]) async {
        sheet = nil
        await model.project.resolveMissingInclude(fix, choice, in: files)
        model.navigationNote = model.project.status
    }

    func presentDelete(_ path: String) {
        if let why = model.project.changeRefusal(for: path) { model.navigationNote = "Cannot delete \(path): \(why)"; return }
        note = nil; sheet = .delete(path: path)
    }

    // MARK: actions

    enum NewProjectOutcome: Equatable { case opened(URL), refused(String), cancelled }

    /// Creates the project in `folder`/`projectName` and opens its main.tex
    /// as the entry document (through `openTex`, so a dirty buffer is
    /// respected: `dirty` is what the sheet's Save/Discard decision chose).
    @discardableResult
    func createProject(dirty: ShellModel.DirtyDisposition = .none) -> NewProjectOutcome {
        switch writeProject(dirty: dirty) {
        case .stopped(let outcome): return outcome
        case .written(let created, let keptOpen):
            let (outcome, opened) = model.openForUser(created.entry, dirty: dirty) // this window, or a new one (ProjectWindows.swift)
            switch outcome {
            case .opened:
                sheet = nil
                showCreated(created, keptOpen: keptOpen, in: opened)
                return .opened(created.entry)
            case .blockedByUnsavedEdits:
                note = "The files were written, but this document has unsaved edits. Save or discard them, then open \(created.entry.path) with ⌘O."
                return .refused("unsaved edits")
            case .saveFailed, .readFailed:
                note = model.captureNote ?? "could not open the new main.tex"
                return .refused(note!)
            }
        }
    }

    /// The sheet's Create, with project windows: the sheet goes once the
    /// files are written, and main.tex opens as File > Open would, without
    /// holding the app while it is read (FileWork.swift).
    func createProjectAndOpen(in windows: ProjectWindows) async {
        guard sheet != nil, // (clicked twice)
              case .written(let created, let keptOpen) = writeProject(dirty: .none) else { return }
        sheet = nil
        guard let opened = await windows.openWhenRead(created.entry, from: model), let shown = opened.model else { return } // its note says why
        if case .failed = opened.result { return }
        showCreated(created, keptOpen: keptOpen, in: shown)
    }

    /// Says what was written, and opens the include tree (in the sidebar
    /// already, by discovery) so every member compiles and gets a tab.
    private func showCreated(_ created: ProjectScaffold.Created, keptOpen: [String], in opened: ShellModel) {
        opened.captureNote = "Created \(created.written.count) file\(created.written.count == 1 ? "" : "s") in \(created.root.lastPathComponent): " + created.written.joined(separator: ", ")
            + (keptOpen.isEmpty ? "" : "; the previous text of \(keptOpen.joined(separator: ", ")) is kept (File › Restore Unsaved Snapshot…)")
        // (Weak: a window closed before the task runs must not be kept or trap.)
        Task { [weak opened] in await opened?.project.openDiscoveredIncludes() }
    }

    private enum Writing { case written(ProjectScaffold.Created, keptOpen: [String]), stopped(NewProjectOutcome) }

    /// Checks, asks about files that are there already, and writes the
    /// template; a refusal is in the sheet's `note`.
    private func writeProject(dirty: ShellModel.DirtyDisposition) -> Writing {
        guard let folder else { note = "Choose a folder first."; return .stopped(.refused("no folder")) }
        var overwrite = false
        var keptOpen: [String] = []
        let name = projectName.trimmingCharacters(in: .whitespacesAndNewlines)
        let conflicts = ProjectScaffold.conflicts(in: folder, name: name, template: template)
        let root = folder.appendingPathComponent(name)
        // New Project into the open project's own folder: nothing is written
        // while any of its documents has unsaved edits, a template file or any
        // other member (the open below refused only after the template had
        // replaced main.tex). Save first saves them here, before any write; a
        // discard is not taken over a write into the same project.
        if model.hasUnsavedDocuments, writesIntoOpenProject(root, conflicts: conflicts) {
            guard dirty == .saveFirst else {
                note = "Not created: \(model.unsavedDocumentsDescription) has unsaved edits and the project would be written into its folder. "
                    + "Save or discard them first, or choose another folder or name."
                return .stopped(.refused("open with unsaved edits"))
            }
            if case .refused = model.authorizeProjectReplacement(.saveFirst, before: "creating the project") {
                note = "Not created: " + (model.captureNote ?? "the unsaved edits could not be saved.")
                return .stopped(.refused("save failed"))
            }
        }
        if !conflicts.isEmpty {
            // A template file that is open in this window (clean by now): its
            // current text is kept before it is overwritten.
            let open = openFiles(conflicts, under: root)
            guard askOverwrite(conflicts, open: open) else { note = "Not created: \(conflicts.joined(separator: ", ")) kept."; return .stopped(.cancelled) }
            for rel in open {
                let url = root.appendingPathComponent(rel)
                guard let data = try? Data(contentsOf: url), let text = String(data: data, encoding: .utf8) else { continue }
                let snapshot = DirtySnapshot(file: url.standardizedFileURL.path, text: text, diskSha256: nil, savedAt: Date(),
                                             reason: "its text before New Project replaced it")
                guard model.storeSnapshot(snapshot) != nil else {
                    note = "Not created: the current text of \(rel) could not be kept (\(model.dirtySnapshots.lastError ?? "snapshot store not writable"))."
                    return .stopped(.refused("snapshot not kept"))
                }
                keptOpen.append(rel)
            }
            overwrite = true
        }
        switch ProjectScaffold.create(in: folder, name: projectName, template: template, overwrite: overwrite) {
        case .failure(let f):
            note = f.text
            return .stopped(.refused(f.text))
        case .success(let created): return .written(created, keptOpen: keptOpen)
        }
    }

    func createFile() async {
        let outcome = await model.project.newFile(newFileName, insertReference: insertReference)
        switch outcome {
        case .created: sheet = nil; model.navigationNote = model.project.status
        case .refused(let why): note = why
        }
    }

    func rename(_ path: String, leavingCaptures: Bool = false) async {
        switch await model.project.renameDocument(path, to: renameTo, reviewed: references, leavingCaptures: leavingCaptures) {
        case .renamed: sheet = nil; model.navigationNote = model.project.status
        case .refused(let why):
            refused(why)
            references = model.project.references(to: path, changing: .name)
        }
    }

    func move(_ path: String, leavingCaptures: Bool = false) async {
        let outcome = await model.project.moveDocument(path, intoFolder: moveTo, reviewed: references, leavingCaptures: leavingCaptures)
        switch outcome {
        case .moved: sheet = nil; model.navigationNote = model.project.status
        case .refused(let why):
            refused(why)
            references = model.project.references(to: path, changing: .folder)
        }
    }

    private func refused(_ why: String) {
        note = why
        offersAnyway = model.project.unreadableCaptures
    }

    func delete(_ path: String) async {
        switch await model.project.deleteDocument(path) {
        case .trashed: sheet = nil; model.navigationNote = model.project.status
        case .refused(let why): note = why
        }
    }
}

extension ShellModel {
    private static var scaffoldKey = 0
    /// New Project / New File / Rename / Delete sheet state (ProjectScaffoldViews.swift).
    var scaffold: ProjectScaffoldState {
        if let existing = objc_getAssociatedObject(self, &Self.scaffoldKey) as? ProjectScaffoldState { return existing }
        let state = ProjectScaffoldState(model: self)
        objc_setAssociatedObject(self, &Self.scaffoldKey, state, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return state
    }
}

// MARK: - sheets

/// Attaches the four sheets to a view (the sidebar list).
struct ProjectScaffoldSheets: ViewModifier {
    @Environment(ShellModel.self) var model

    func body(content: Content) -> some View {
        @Bindable var state = model.scaffold
        content.sheet(item: $state.sheet) { sheet in
            switch sheet {
            case .newProject: NewProjectSheet()
            case .newFile: NewFileSheet()
            case .rename(let path): RenameSheet(path: path)
            case .move(let path): MoveSheet(path: path)
            case .delete(let path): DeleteSheet(path: path)
            case .missingFile(let fix, let places, let files): MissingFileSheet(fix: fix, places: places, files: files)
            }
        }
    }
}

extension ProjectTemplate {
    /// VoiceOver label of one Template option in the New Project sheet: the
    /// display name plus the description, reusing the template's own strings
    /// (a pure rule the view calls, pinned by `ProjectScaffoldVoiceOverTests`
    /// because SwiftUI materialises labels only for an assistive client).
    var accessibilityLabel: String { "\(title), \(summary)" }
}

struct NewProjectSheet: View {
    @Environment(ShellModel.self) var model
    @FocusState private var nameFocused: Bool

    var body: some View {
        @Bindable var state = model.scaffold
        VStack(alignment: .leading, spacing: DS.Space.l) {
            Text("New Project").font(.title2.bold())
            Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 10, verticalSpacing: 10) {
                GridRow {
                    Text("Folder")
                    HStack {
                        Text(state.folder.map { ($0.path as NSString).abbreviatingWithTildeInPath } ?? "No folder chosen").lineLimit(1).truncationMode(.middle)
                            .foregroundStyle(state.folder == nil ? DS.Colors.textSecondary : DS.Colors.textPrimary)
                        Spacer()
                        Button("Choose…") { Task { if let url = await state.chooseFolder(model) { state.folder = url } } }
                            .accessibilityIdentifier("project.new.folder")
                    }
                }
                GridRow {
                    Text("Name")
                    TextField("Project name", text: $state.projectName)
                        .textFieldStyle(.roundedBorder)
                        .focused($nameFocused)
                        .accessibilityLabel("Project name")
                        .accessibilityIdentifier("project.new.name")
                }
            }
            TemplateChoice(template: $state.template)
            Text(state.template.summary).font(.caption).foregroundStyle(DS.Colors.textSecondary).fixedSize(horizontal: false, vertical: true)
            if state.folder != nil {
                Text("Creates \(state.projectName.trimmingCharacters(in: .whitespacesAndNewlines))/ with \(state.template.files(projectName: state.projectName).map(\.path).joined(separator: ", "))")
                    .font(.caption2).foregroundStyle(DS.Colors.textTertiary).lineLimit(2).truncationMode(.middle)
            }
            if let note = state.note { Text(note).font(.callout).foregroundStyle(DS.Colors.severityWarning).fixedSize(horizontal: false, vertical: true) }
            HStack {
                Spacer()
                Button("Cancel") { state.sheet = nil }.keyboardShortcut(.cancelAction)
                Button("Create") { create() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(state.folder == nil || state.projectName.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    .accessibilityIdentifier("project.new.create")
            }
        }
        .padding(DS.Space.xl)
        .frame(width: DS.Layout.sheetWidth)
        .onAppear { nameFocused = true }
    }

    private func create() {
        let state = model.scaffold
        // With windows the project opens in a new window (ProjectWindows.swift):
        // nothing here is replaced, so there is nothing to save first.
        if let windows = model.windows { Task { await state.createProjectAndOpen(in: windows) }; return }
        guard model.hasUnsavedDocuments else { state.createProject(); return }
        let alert = NSAlert()
        alert.messageText = "Save changes to \(model.unsavedDocumentsDescription) before creating the project?"
        alert.informativeText = "If you don't save, the text can still be brought back: \(model.discardRecoveryRoutes)"
        alert.addButton(withTitle: "Save")
        alert.addButton(withTitle: "Don't Save")
        alert.addButton(withTitle: "Cancel")
        switch alert.runModal() {
        case .alertFirstButtonReturn:
            if model.documentURL == nil, !model.saveTexAs() { return }
            state.createProject(dirty: .saveFirst)
        case .alertSecondButtonReturn: state.createProject(dirty: .discard)
        default: break
        }
    }
}

struct NewFileSheet: View {
    @Environment(ShellModel.self) var model
    @FocusState private var nameFocused: Bool

    var body: some View {
        @Bindable var state = model.scaffold
        let resolved = NewFilePath.resolve(state.newFileName)
        VStack(alignment: .leading, spacing: DS.Space.l) {
            Text("New File").font(.title2.bold())
            Text("In \(model.project.projectRoot.map { ($0.path as NSString).abbreviatingWithTildeInPath } ?? "the project folder")").font(.caption).foregroundStyle(DS.Colors.textSecondary).lineLimit(1).truncationMode(.middle)
            TextField("Name (e.g. sections/results)", text: $state.newFileName)
                .textFieldStyle(.roundedBorder)
                .focused($nameFocused)
                .accessibilityIdentifier("project.newfile.name")
                .onSubmit { if case .success = resolved { Task { await state.createFile() } } }
            switch resolved {
            case .success(let path):
                // A `.sty`/`.cls` name gets the ltclass template (ProjectScaffold.swift `PackageTemplate`).
                Text(PackageTemplate.kind(of: path) == nil ? "Creates \(path)"
                     : "Creates \(path) with a \(PackageTemplate.kind(of: path) == .package ? "package" : "class") template (\\NeedsTeXFormat, \\Provides…, \\ProcessOptions)")
                    .font(.caption).foregroundStyle(DS.Colors.textSecondary)
            case .failure(let f): Text(state.newFileName.isEmpty ? "A .tex, .bib, .sty or .cls name, subfolders allowed, inside the project folder." : EditorDiagnostics.sentence(f.text)).font(.caption).foregroundStyle(state.newFileName.isEmpty ? DS.Colors.textSecondary : DS.Colors.severityWarning)
            }
            // `\usepackage{…}` for a new package; nothing to insert for a class.
            if case .success(let path) = resolved, PackageTemplate.kind(of: path) == .documentClass {
                Text("A class is named by the document's \\documentclass; nothing is inserted.").font(.caption).foregroundStyle(DS.Colors.textSecondary)
            } else if case .success(let path) = resolved, NewFilePath.isBibliography(path) {
                Text("Name it in the document with \\bibliography or \\addbibresource; nothing is inserted.").font(.caption).foregroundStyle(DS.Colors.textSecondary)
            } else {
                Toggle("Insert \({ if case .success(let p) = resolved, PackageTemplate.kind(of: p) == .package { return "\\usepackage{…}" } else { return "\\input{…}" } }()) at the caret in \(model.activePath)", isOn: $state.insertReference)
                    .accessibilityIdentifier("project.newfile.insert")
            }
            if let note = state.note { Text(note).font(.callout).foregroundStyle(DS.Colors.severityWarning).fixedSize(horizontal: false, vertical: true) }
            HStack {
                Spacer()
                Button("Cancel") { state.sheet = nil }.keyboardShortcut(.cancelAction)
                Button("Create") { Task { await state.createFile() } }
                    .keyboardShortcut(.defaultAction)
                    .disabled({ if case .success = resolved { false } else { true } }())
                    .accessibilityIdentifier("project.newfile.create")
            }
        }
        .padding(DS.Space.xl)
        .frame(width: DS.Layout.sheetNarrowWidth)
        .onAppear { nameFocused = true }
    }
}

/// What the sheet does to which file: the name in the title, its folder (if
/// any) in small type under it. A whole path took the title to four lines.
private struct FileSheetTitle: View {
    let verb: String, path: String
    var rest = ""

    var body: some View {
        let folder = (path as NSString).deletingLastPathComponent
        VStack(alignment: .leading, spacing: DS.Space.xs) {
            Text("\(verb) \((path as NSString).lastPathComponent)\(rest)").font(.title2.bold())
                .lineLimit(2).truncationMode(.middle)
            if !folder.isEmpty {
                Text("In \(folder)").font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                    .lineLimit(1).truncationMode(.middle)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(verb) \(path)\(rest)")
        .accessibilityAddTraits(.isHeader)
        .help(path)
    }
}

struct RenameSheet: View {
    @Environment(ShellModel.self) var model
    let path: String

    var body: some View {
        @Bindable var state = model.scaffold
        let resolved = NewFilePath.resolve(state.renameTo, renaming: path)
        VStack(alignment: .leading, spacing: DS.Space.l) {
            FileSheetTitle(verb: "Rename", path: path)
            TextField("New name", text: $state.renameTo)
                .textFieldStyle(.roundedBorder)
                .accessibilityIdentifier("project.rename.name")
            switch resolved {
            case .success(let p) where p == path: Text("Same name.").font(.caption).foregroundStyle(DS.Colors.textSecondary)
            case .success(let p):
                Text("Renames the file to \(p)" + state.references.sentence)
                    .font(.caption).foregroundStyle(DS.Colors.textSecondary).fixedSize(horizontal: false, vertical: true)
            case .failure(let f): Text(EditorDiagnostics.sentence(f.text)).font(.caption).foregroundStyle(DS.Colors.severityWarning)
            }
            if let note = state.note { Text(note).font(.callout).foregroundStyle(DS.Colors.severityWarning).fixedSize(horizontal: false, vertical: true) }
            HStack {
                Spacer()
                Button("Cancel") { state.sheet = nil }.keyboardShortcut(.cancelAction)
                if state.offersAnyway {
                    Button("Rename Anyway") { Task { await state.rename(path, leavingCaptures: true) } }
                        .help("Renames the file and leaves the captures in their folder")
                        .accessibilityIdentifier("project.rename.anyway")
                }
                Button("Rename") { Task { await state.rename(path) } }
                    .keyboardShortcut(.defaultAction)
                    .disabled({ if case .success(let p) = resolved, p != path { false } else { true } }())
                    .accessibilityIdentifier("project.rename.apply")
            }
        }
        .padding(DS.Space.xl)
        .frame(width: DS.Layout.settingsWidth)
    }
}

/// Move to…: a folder instead of a name (the Rename sheet's shape); the
/// caption previews the destination and how many references move with it.
struct MoveSheet: View {
    @Environment(ShellModel.self) var model
    let path: String

    var body: some View {
        @Bindable var state = model.scaffold
        let resolved = MoveTarget.resolve(path: path, intoFolder: state.moveTo)
        VStack(alignment: .leading, spacing: DS.Space.l) {
            FileSheetTitle(verb: "Move", path: path)
            TextField("Folder (empty for the project folder)", text: $state.moveTo)
                .textFieldStyle(.roundedBorder)
                .accessibilityIdentifier("project.move.folder")
                .onSubmit { if case .success = resolved { Task { await state.move(path) } } }
            switch resolved {
            case .success(let p):
                Text("Moves the file to \(p)" + state.references.sentence)
                    .font(.caption).foregroundStyle(DS.Colors.textSecondary).fixedSize(horizontal: false, vertical: true)
            case .failure(.sameFolder): // as the sheet opens: nothing is wrong
                Text("It is in this folder now. Type another one.").font(.caption).foregroundStyle(DS.Colors.textSecondary)
            case .failure(let f): Text(EditorDiagnostics.sentence(f.text)).font(.caption).foregroundStyle(DS.Colors.severityWarning)
            }
            if let note = state.note { Text(note).font(.callout).foregroundStyle(DS.Colors.severityWarning).fixedSize(horizontal: false, vertical: true) }
            HStack {
                Spacer()
                Button("Cancel") { state.sheet = nil }.keyboardShortcut(.cancelAction)
                if state.offersAnyway {
                    Button("Move Anyway") { Task { await state.move(path, leavingCaptures: true) } }
                        .help("Moves the file and leaves the captures in their folder")
                        .accessibilityIdentifier("project.move.anyway")
                }
                Button("Move") { Task { await state.move(path) } }
                    .keyboardShortcut(.defaultAction)
                    .disabled({ if case .success = resolved { false } else { true } }())
                    .accessibilityIdentifier("project.move.apply")
            }
        }
        .padding(DS.Space.xl)
        .frame(width: DS.Layout.settingsWidth)
    }
}

/// Which file a missing `\input` meant: one of that name elsewhere, or a new one.
struct MissingFileSheet: View {
    @Environment(ShellModel.self) var model
    let fix: MissingIncludeFix.QuickFix
    let places: [String]
    /// The files whose references "Use" changes.
    let files: [String]

    var body: some View {
        VStack(alignment: .leading, spacing: DS.Space.l) {
            Text("\(fix.path) is missing").font(.title2.bold())
            Text("Use changes the reference in \(files.joined(separator: ", ")) and leaves the file where it is.")
                .font(.callout).fixedSize(horizontal: false, vertical: true)
            ScrollView {
                VStack(alignment: .leading, spacing: DS.Space.m) {
                    ForEach(places, id: \.self) { place in
                        let choice = MissingIncludeFix.Choice.use(place)
                        InlineActionButton(title: choice.title) { Task { await model.scaffold.resolveMissingFile(fix, choice, in: files) } }
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: 160).fixedSize(horizontal: false, vertical: true)
            HStack {
                Button(MissingIncludeFix.Choice.create(fix.path).title) { Task { await model.scaffold.resolveMissingFile(fix, .create(fix.path), in: files) } }
                    .accessibilityIdentifier("project.missing.create")
                Spacer()
                Button("Cancel") { model.scaffold.sheet = nil }.keyboardShortcut(.cancelAction)
            }
        }
        .padding(DS.Space.xl)
        .frame(width: DS.Layout.settingsWidth)
    }
}

struct DeleteSheet: View {
    @Environment(ShellModel.self) var model
    let path: String

    var body: some View {
        @Bindable var state = model.scaffold
        VStack(alignment: .leading, spacing: DS.Space.l) {
            FileSheetTitle(verb: "Move", path: path, rest: " to the Trash?")
            Text("The file leaves the project and goes to the Trash (recoverable in Finder). References to it in other documents are left as they are and show as missing in the sidebar.")
                .font(.callout).fixedSize(horizontal: false, vertical: true)
            if let note = state.note { Text(note).font(.callout).foregroundStyle(DS.Colors.severityWarning).fixedSize(horizontal: false, vertical: true) }
            HStack {
                Spacer()
                Button("Cancel") { state.sheet = nil }.keyboardShortcut(.cancelAction)
                Button("Move to Trash", role: .destructive) { Task { await state.delete(path) } } // never the default: Return deletes nothing
                    .accessibilityIdentifier("project.delete.apply")
            }
        }
        .padding(DS.Space.xl)
        .frame(width: DS.Layout.sheetNarrowWidth)
    }
}
