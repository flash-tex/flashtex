import SwiftUI
import AppKit
import FlashTeXProtocol

/// The tool column (design-principles §4): tool windows stack sharing this
/// column — the Project tree, and under it the Outline of the active buffer
/// (sections, environments, labels — DocumentOutline.swift), each toggled
/// from the rail (ContentView.swift). The Outline ships collapsed. Problems
/// moved out of this column entirely: its homes are the bottom panel and the
/// status-bar badge.
///
/// Both trees are `NSOutlineView`s (SidebarTree.swift), per the brief's
/// architecture rule; every row still drives an existing model operation:
/// switching goes through `ProjectDocuments.switchDocument`, includes open
/// through `openDocument`, outline rows select through
/// `reveal(outlineItem:)`. Nothing here is a new source of truth.
struct WorkspaceSidebar: View {
    @Environment(ShellModel.self) var model
    let projectVisible: Bool
    let outlineVisible: Bool
    /// Outline of the active buffer, rescanned ~150 ms after edits settle so
    /// a keystroke never pays for a scan on its own frame (TypingBench).
    @State private var outline = ProjectOutline.File()
    /// The project's other files, read again when the open file or what it
    /// includes changes, never while typing.
    @State private var project = ProjectOutline()
    @State private var outlineEntries: [ProjectOutline.Entry] = []
    /// The project is being read; asked for again meanwhile.
    @State private var projectReading = false
    @State private var projectAsked = false
    @State private var outlineFor: (path: String, revision: Int) = ("", -1)
    /// A scan was started (running or done): later ones wait for a quiet
    /// period (each holds its text while it runs; see StatusBreadcrumb).
    @State private var outlineScanStarted = false
    /// The header's filter (D1's in-header "Show" menu): which item kinds the
    /// outline lists, kept from one launch to the next. Document order is
    /// never regrouped — for prose the order is the meaning (design-principles §7).
    @AppStorage(OutlineKinds.defaultsKey) private var shownKinds = OutlineKinds.standard
    /// Follow-caret: id of the outline item the caret is in.
    @State private var currentOutlineID: String?
    /// Where the divider between the two was dragged to (SidebarDivider.swift).
    @AppStorage(SidebarDivider.defaultsKey) private var projectShare = 0.0
    @State private var height: CGFloat = 0

    static let identifier = "workspace.sidebar"

    var body: some View {
        let _ = ViewBodyProbe.note("WorkspaceSidebar") // KeystrokeInvalidationTests
        VStack(spacing: 0) {
            if projectVisible {
                ProjectSection()
                    .frame(height: outlineVisible ? SidebarDivider.projectHeight(share: projectShare, total: height) : nil)
            }
            if projectVisible && outlineVisible { SidebarDivider(share: $projectShare, total: height) }
            if outlineVisible {
                OutlineSection(outline: outlineEntries,
                                  active: outline,
                                  theorems: project.theorems,
                                  shownKinds: $shownKinds,
                                  stale: outlineFor.revision != model.chrome.editorRevision,
                                  currentID: currentOutlineID)
            }
        }
        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
        .background(DS.Colors.surfacePrimary) // the flat opaque tool window (Islands), never a sidebar material
        .accessibilityIdentifier(Self.identifier)
        .modifier(ProjectScaffoldSheets()) // New Project / New File / Rename / Delete (ProjectScaffoldViews.swift)
        // The revision and the caret change on every keystroke: they are read in
        // zero-size children (IsolatedTask.swift), so a keystroke does not
        // re-evaluate the sidebar, the Project tree or the Outline.
        .background(IsolatedTask(id: { "\(model.activePath)@\(model.chrome.editorRevision)/\(outlineVisible)" }) { _ in
            guard outlineVisible else { return } // no scans for a hidden panel
            // Rescan after a short quiet period; the previous scan is cancelled.
            let revision = model.chrome.editorRevision, path = model.activePath
            if outlineFor.revision >= 0 || outlineScanStarted { try? await Task.sleep(for: .milliseconds(150)) }
            guard !Task.isCancelled else { return }
            outlineScanStarted = true
            let text = model.activeText
            let scanned = await Task.detached(priority: .userInitiated) { ProjectOutline.File(path: path, text: text) }.value
            guard !Task.isCancelled else { return }
            let moved = scanned.path != outline.path || scanned.includes.map(\.argument) != outline.includes.map(\.argument)
            outline = scanned
            outlineFor = (path, revision)
            if moved { readProject() } else { outlineEntries = project.entries(active: scanned) }
        })
        // A chapter was added, moved or found again.
        .background(IsolatedTask(id: { "\(outlineVisible)/\(model.chrome.closure.paths.joined(separator: "\n"))" }) { _ in
            if outlineVisible, outlineFor.revision >= 0 { readProject() }
        })
        .background(IsolatedTask(id: { [outline, shownKinds] in "\(shownKinds.rawValue)/\(model.caretUTF16)/\(outline.path)/\(outline.entries.count)/\(outline.entries.first?.item.utf16.location ?? -1)" }) { _ in
            guard outlineVisible else { return }
            try? await Task.sleep(for: .milliseconds(80))
            guard !Task.isCancelled else { return }
            let theorems = project.theorems.merging(outline.theorems) { _, typed in typed }
            let item = DocumentOutline.current(at: model.caretUTF16, in: outline.entries.map(\.item).filter { shownKinds.contains($0.outlineKind(theorems: theorems)) })
            let id = item.flatMap { item in outline.entries.first { $0.item.id == item.id }?.id }
            if id != currentOutlineID { currentOutlineID = id }
        })
    }

    /// Reads the project's other files, one reading at a time: a key typed
    /// meanwhile neither stops it nor starts another.
    private func readProject() {
        // The file in the editor shows at once; the others follow.
        outlineEntries = project.entryPath == model.project.entryPath ? project.entries(active: outline) : outline.entries
        projectAsked = true
        guard !projectReading else { return }
        projectReading = true
        Task {
            while projectAsked {
                projectAsked = false
                let inputs = model.project.closureInputs(), last = project
                project = await Task.detached(priority: .utility) { ProjectOutline(inputs, reusing: last) }.value
                outlineEntries = project.entries(active: outline)
            }
            projectReading = false
        }
    }
}

// MARK: - tool window header

/// The IntelliJ tool-window header: the window's name leading — behind the
/// same glyph the rail carries for it, accent-tinted so the open tool window
/// is legible at a glance (owner on #653: more accents, and the rail's icon
/// style everywhere) — quiet controls trailing, on the panel's own surface.
struct ToolWindowHeader<Trailing: View>: View {
    let title: String
    /// The rail glyph for this tool window; nil keeps a text-only header.
    var icon: String?
    @ViewBuilder var trailing: () -> Trailing

    var body: some View {
        HStack(spacing: DS.Space.s) {
            if let icon {
                Image(systemName: icon)
                    .font(DS.Fonts.base)
                    .foregroundStyle(DS.Colors.accentSelection)
                    .accessibilityHidden(true)
            }
            Text(title)
                .font(DS.Fonts.base.weight(.semibold))
                .foregroundStyle(DS.Colors.textPrimary)
            Spacer(minLength: 0)
            trailing()
        }
        .padding(.horizontal, DS.Space.l)
        .frame(height: DS.Row.tab) // "Project" stands on one line with the tabs' names beside it
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(title) header")
    }
}

// MARK: - Project

/// Open members (entry first) plus every `\input`/`\include` the entry
/// references that is not open yet (bounded discovery, ProjectDocuments.swift),
/// and creatable missing includes.
struct ProjectSection: View {
    @Environment(ShellModel.self) var model
    /// Tree (default) or flat list of paths (ProjectFileTree.swift).
    @AppStorage(ProjectTreeMode.defaultsKey) private var treeMode = ProjectTreeMode.defaultValue

    var body: some View {
        let _ = ViewBodyProbe.note("ProjectSection") // KeystrokeInvalidationTests
        // Throttled, change-only copies (ShellChrome.swift): `project.listing`
        // and `discoverClosure()` read `documents`, so this tree re-evaluated
        // on every keystroke otherwise.
        let listing = model.chrome.listing
        let kinds = model.documentKinds
        let closure = model.chrome.closure
        let packages = model.chrome.packageInputs
        let folder = model.folderFiles, away = model.project.movedAway
        // Not before the document's own files are known: they would be listed as unused.
        let known = model.chrome.closureKey == ProjectDocuments.closureKey(root: model.project.projectRoot, entryPath: model.chrome.entryPath)
        let items = known ? folder.items : []
        VStack(spacing: 0) {
            ToolWindowHeader(title: "Project", icon: "folder") {
                Button { treeMode.toggle() } label: {
                    Image(systemName: treeMode ? "list.bullet" : "list.bullet.indent")
                        .font(DS.Fonts.base)
                        .foregroundStyle(DS.Colors.textSecondary)
                        .frame(width: DS.Size.toolbarButton, height: DS.Size.toolbarButton)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PressableStyle(cornerRadius: DS.Radius.control))
                .help(treeMode ? "Show files as a flat list of paths" : "Show files in a folder tree")
                .accessibilityLabel(treeMode ? "Show files as a flat list" : "Show files as a folder tree")
                .accessibilityIdentifier("project.treemode")
                Button { model.scaffold.presentNewFile() } label: { // ProjectScaffoldViews.swift
                    Image(systemName: "plus")
                        .font(DS.Fonts.base)
                        .foregroundStyle(DS.Colors.textSecondary)
                        .frame(width: DS.Size.toolbarButton, height: DS.Size.toolbarButton)
                        .contentShape(Rectangle())
                }
                .buttonStyle(PressableStyle(cornerRadius: DS.Radius.control))
                .disabled(model.project.projectRoot == nil)
                .help(model.project.projectRoot == nil ? "Save this document first (⌘S). A new file goes in its folder." : "New File… (⌃⌘N)")
                .accessibilityLabel("New file")
                .accessibilityIdentifier("project.newfile")
            }
            let scope = model.project.projectRoot?.path ?? ""
            SidebarTree(rows: (treeMode ? Self.treeRows(listing: listing, kinds: kinds, closure: closure, packages: packages, activePath: model.activePath,
                                                        folder: items, figures: folder.figuresUsed, movedAway: away)
                                        : Self.rows(listing: listing, kinds: kinds, closure: closure, packages: packages, activePath: model.activePath,
                                                    folder: items, figures: folder.figuresUsed, movedAway: away))
                            + (folder.incomplete ? [Self.moreFiles] : []),
                        selectedID: model.activePath,
                        onSelect: { id in select(id, listing: listing, closure: closure) },
                        onBrowse: { id in select(id, listing: listing, closure: closure, keepsKeyboard: true) },
                        onEscape: { model.returnKeyboardToEditor() },
                        menuItems: { id in menu(for: id, listing: listing) },
                        backgroundMenuItems: { backgroundMenu() },
                        accessibilityLabel: "Project tree",
                        dragPath: { id in dragPath(forRowID: id) },
                        dropFolder: { path, id in dropFolder(path: path, rowID: id) },
                        onMove: { path, folder in
                            Task { await model.scaffold.dropMove(path, intoFolder: folder) } // ProjectMove.swift
                        },
                        dropFilesFolder: { id in dropFilesFolder(rowID: id) },
                        onDropFiles: { files, folder in
                            Task { await model.scaffold.dropFiles(files, intoFolder: folder) } // ProjectDrop.swift
                        },
                        expansionScope: scope,
                        expandedIDs: { ProjectTreeExpansion.load(scope: $0) },
                        keepsExpansion: { ProjectTreeExpansion.folderExists(id: $0, root: model.project.projectRoot) },
                        onExpansionChange: { ProjectTreeExpansion.save($0, scope: scope) })
        }
        .task(id: model.project.projectRoot) { model.folderFiles.follow(model.project.projectRoot) }
    }

    private static let moreFiles = SidebarTree.Row(
        id: "packages:more", icon: "ellipsis", iconColor: DS.Palette.textTertiary,
        title: "Only the first \(ProjectFolderFiles.limit) files are shown", dimmed: true, selectable: false)

    /// A row drags as its file when the rename rules allow a move now (not
    /// the entry, no unsaved edits); missing-file rows never drag.
    private func dragPath(forRowID id: String) -> String? {
        guard model.project.projectRoot != nil, let path = ProjectTreeMove.path(forRowID: id),
              model.project.changeRefusal(for: path) == nil else { return nil }
        return path
    }

    /// The flat tree's drop semantics (ProjectTreeMove): a row is its folder,
    /// the empty space is the root; a drop that `MoveTarget` would refuse
    /// (onto itself, into its own folder) shows no drop highlight at all.
    private func dropFolder(path: String, rowID: String?) -> String? {
        guard let folder = ProjectTreeMove.dropFolder(rowID: rowID),
              case .success = MoveTarget.resolve(path: path, intoFolder: folder) else { return nil }
        return folder
    }

    /// Finder's files may land on any file of the folder, not only on the documents.
    private func dropFilesFolder(rowID: String?) -> String? {
        guard model.project.projectRoot != nil else { return nil }
        if let rowID, rowID.hasPrefix(ProjectFolderFiles.idPrefix) { return MoveTarget.folder(of: String(rowID.dropFirst(ProjectFolderFiles.idPrefix.count))) }
        return ProjectTreeMove.dropFolder(rowID: rowID)
    }

    /// Row ids: open documents use their path; discovered/missing includes
    /// and package inputs a prefixed reference so they never collide with
    /// an open path.
    static func rows(listing: [ProjectDocument], kinds: DocumentKinds, closure: ProjectDocuments.Closure,
                     packages: [ProjectManifest.Row] = [], activePath: String,
                     folder: [ProjectFileTree.Item] = [], figures: Set<String> = [], movedAway: Set<String> = []) -> [SidebarTree.Row] {
        let parts = entries(listing: listing, kinds: kinds, closure: closure, packages: packages, activePath: activePath,
                            folder: folder, figures: figures, movedAway: movedAway)
        var rows = parts.files.map(\.row)
        // Resolved packages under one caption row, after the project's files
        // and before the missing includes (the flat list's order).
        if let group = parts.packagesGroup {
            rows.append(group)
            rows += parts.packages.map { var r = $0.row; r.indent = 1; return r }
        }
        return rows + parts.missing.map(\.row)
    }

    /// Tree mode: the same rows grouped under folder rows by path; resolved
    /// packages become one expandable "Packages" folder after the project's.
    static func treeRows(listing: [ProjectDocument], kinds: DocumentKinds, closure: ProjectDocuments.Closure,
                         packages: [ProjectManifest.Row] = [], activePath: String,
                         folder: [ProjectFileTree.Item] = [], figures: Set<String> = [], movedAway: Set<String> = []) -> [SidebarTree.Row] {
        let parts = entries(listing: listing, kinds: kinds, closure: closure, packages: packages, activePath: activePath,
                            folder: folder, figures: figures, movedAway: movedAway)
        var rows = ProjectFileTree.build(parts.files + parts.missing)
        if var group = parts.packagesGroup {
            group.icon = "shippingbox"
            group.selectable = true // a folder: selectable for keyboard expand/collapse
            group.children = ProjectFileTree.build(parts.packages, idPrefix: "packages:folder:")
            rows.append(group)
        }
        return rows
    }

    /// The rows by section, each file row with the path that places it.
    private static func entries(listing: [ProjectDocument], kinds: DocumentKinds, closure: ProjectDocuments.Closure,
                                packages: [ProjectManifest.Row], activePath: String,
                                folder: [ProjectFileTree.Item], figures: Set<String>, movedAway: Set<String>)
        -> (files: [ProjectFileTree.Item], packagesGroup: SidebarTree.Row?, packages: [ProjectFileTree.Item], missing: [ProjectFileTree.Item]) {
        var files: [ProjectFileTree.Item] = listing.map { doc in
            let style = FileTypeStyle.of(path: doc.path, entry: doc.role == .entry,
                                         bibliography: kinds.kind(of: doc.path) == .bibliography)
            return .init(path: doc.path, row: SidebarTree.Row(
                id: doc.path,
                icon: style.systemImage,
                iconColor: style.nsColor,
                title: doc.path,
                trailing: nil,
                modified: doc.isDirty,
                tooltip: tooltip(for: doc, kind: kinds.kind(of: doc.path)),
                accessibilityLabel: spoken(for: doc, kind: kinds.kind(of: doc.path), active: doc.path == activePath)))
        }
        // A node is a reference: a file input twice is one row, which names
        // the first and counts the rest.
        func name(_ n: ProjectDocuments.ClosureNode) -> String { n.resolvedPath ?? n.reference.argument }
        let references = Dictionary(grouping: closure.nodes.filter { $0.state == .available }, by: name)
        var listed: Set<String> = []
        for n in closure.nodes where n.state == .available && listed.insert(name(n)).inserted {
            let name = name(n), more = (references[name]?.count ?? 1) - 1
            let from = n.from + (more == 0 ? "" : " and \(more) more place\(more == 1 ? "" : "s")")
            files.append(.init(path: name, row: SidebarTree.Row(
                id: "closed:\(name)",
                icon: FileTypeStyle.of(path: name).systemImage,
                iconColor: FileTypeStyle.of(path: name).nsColor,
                title: name,
                tooltip: "\\\(n.reference.kind.rawValue){\(n.reference.argument)} from \(from) — click to open",
                accessibilityLabel: "\(name), not open, included from \(from); activate to open")))
        }
        let openPaths = Set(listing.map(\.path))
        // The bibliographies the project declares (#3055), not open: one
        // click opens the `.bib` as a tab, as Go to Definition on a `\cite` does.
        for bib in closure.bibliographies where !openPaths.contains(bib) {
            let style = FileTypeStyle.of(path: bib, bibliography: true)
            files.append(.init(path: bib, row: SidebarTree.Row(
                id: "bib:\(bib)",
                icon: style.systemImage,
                iconColor: style.nsColor,
                title: bib,
                tooltip: "Bibliography of this project — click to open",
                accessibilityLabel: "\(bib), bibliography, not open; activate to open")))
        }
        // Package inputs (ProjectManifest.swift) that are not open: the
        // `.sty`/`.cls` files next to the entry and under the manifest's
        // `texinputs`, with the class/style icon. One outside the root is
        // shown where it comes from but cannot be opened as a member.
        for p in packages where !openPaths.contains(p.path) && p.source == nil {
            let style = FileTypeStyle.of(path: p.path)
            files.append(.init(path: p.path, row: SidebarTree.Row(
                id: "package:\(p.path)",
                icon: style.systemImage,
                iconColor: style.nsColor,
                title: p.path,
                // Bright once something the document reads loads it.
                dimmed: !closure.packages.contains { $0 == p.path || (p.texinput != nil && p.path.hasSuffix("/" + $0)) },
                tooltip: p.tooltip,
                accessibilityLabel: p.spoken)))
        }
        // Every other file of the folder: dimmed, unless a page shows it.
        if !folder.isEmpty {
            let shown = Set(files.map { ProjectSearchSources.foldedKey($0.path) })
            for item in folder where !shown.contains(ProjectSearchSources.foldedKey(item.path)) {
                var item = item
                if figures.contains(item.path) {
                    item.row.dimmed = false
                    item.row.tooltip = "Used by the document — double-click to open it in its own app"
                    item.row.accessibilityLabel = item.path
                }
                files.append(item)
            }
        }
        // Resolved packages (ProjectPackages.swift) under one caption row:
        // not project files, so never openable; the tooltip says where each
        // came from.
        let resolved = packages.filter { $0.source != nil }
        var group: SidebarTree.Row?
        if !resolved.isEmpty {
            group = SidebarTree.Row(
                id: "packages:group", icon: "shippingbox", iconColor: DS.Palette.textTertiary, title: "Packages", dimmed: true,
                tooltip: "Packages found in the project's libraries and in FlashTeX's package cache (File › Project › Fetch Missing Packages…)",
                accessibilityLabel: "Packages, \(resolved.count) resolved file\(resolved.count == 1 ? "" : "s")", selectable: false)
        }
        let packageItems: [ProjectFileTree.Item] = resolved.map { p in
            let style = FileTypeStyle.of(path: p.path)
            return .init(path: p.path, row: SidebarTree.Row(
                id: "package:\(p.path)", icon: style.systemImage, iconColor: style.nsColor, title: p.path, dimmed: true,
                tooltip: p.tooltip, accessibilityLabel: p.spoken))
        }
        // One row per missing file, however many places load it.
        var missing: [ProjectFileTree.Item] = []
        let absent = closure.missing.filter { !movedAway.contains($0.missingPath) }
        for n in absent where listed.insert("missing:" + n.missingPath).inserted {
            let name = n.missingPath, more = absent.filter { $0.missingPath == name }.count - 1
            let from = n.from + (more == 0 ? "" : " and \(more) more place\(more == 1 ? "" : "s")")
            missing.append(.init(path: name, row: SidebarTree.Row(
                id: "missing:\(n.reference.argument):\(n.from)",
                icon: "exclamationmark.triangle",
                iconColor: DS.Palette.severityWarning,
                title: "\(name) — missing, create",
                dimmed: true,
                tooltip: "\\\(n.reference.kind.rawValue){\(n.reference.argument)} from \(from) has no file — click, or select it and press Return, to create \(name)",
                accessibilityLabel: "\(name), missing, included from \(from); activate to create it",
                selectionActivates: false)))
        }
        return (files, group, packageItems, missing)
    }

    private func select(_ id: String, listing: [ProjectDocument], closure: ProjectDocuments.Closure, keepsKeyboard: Bool = false) {
        if id.hasPrefix("closed:") {
            let name = String(id.dropFirst("closed:".count))
            let from = closure.nodes.first { ($0.resolvedPath ?? $0.reference.argument) == name && $0.state == .available }?.from ?? model.chrome.entryPath
            Task { await model.openAndSwitch(name, role: .included(from: from), keepsKeyboard: keepsKeyboard) { model.captureNote = $0 } }
        } else if id.hasPrefix(ProjectFolderFiles.idPrefix) {
            let path = String(id.dropFirst(ProjectFolderFiles.idPrefix.count))
            if ProjectFolderFiles.opensElsewhere(path) {
                openInItsApp(path)
            } else {
                Task { await model.openAndSwitch(path, role: .opened, keepsKeyboard: keepsKeyboard) { model.captureNote = $0 } }
            }
        } else if id.hasPrefix("bib:") {
            let path = String(id.dropFirst("bib:".count))
            Task { await model.openAndSwitch(path, role: .opened, keepsKeyboard: keepsKeyboard) { model.captureNote = $0 } }
        } else if id.hasPrefix("package:") {
            let path = String(id.dropFirst("package:".count))
            if let row = model.projectPackages.rows.first(where: { $0.path == path }), let source = row.source {
                model.captureNote = "\(path) comes from \(source); it is compiled from there and is not a project file"
                return
            }
            if let row = model.manifest.rows.first(where: { $0.path == path }), let origin = row.origin {
                model.captureNote = "\(path) is \(origin), outside the project folder. It is compiled from there, but cannot be opened here"
                return
            }
            Task { await model.openAndSwitch(path, role: .opened, keepsKeyboard: keepsKeyboard) { model.captureNote = $0 } }
        } else if id.hasPrefix("missing:") {
            let parts = id.dropFirst("missing:".count).split(separator: ":", maxSplits: 1).map(String.init)
            guard parts.count == 2 else { return }
            Task { await model.scaffold.openMissingFile(parts[0], from: parts[1]) } // ProjectScaffoldViews.swift
        } else if id == model.activePath, !keepsKeyboard {
            // On screen already (the arrows showed it): only the keyboard moves.
            model.revealEditor()
            model.returnKeyboardToEditor()
        } else {
            model.switchOrNote(id, keepsKeyboard: keepsKeyboard)
        }
    }

    private func openInItsApp(_ path: String) {
        guard let url = RevealInFinder.target(path: path, root: model.project.projectRoot), NSWorkspace.shared.open(url) else {
            model.captureNote = "\(path) could not be opened."
            return
        }
    }

    private func menu(for id: String, listing: [ProjectDocument]) -> [SidebarTree.MenuItem] {
        guard let doc = listing.first(where: { $0.path == id }) else {
            var items: [SidebarTree.MenuItem] = [.init(title: "New File…", action: { model.scaffold.presentNewFile() })]
            // A closed include is a real file under the root: it can move
            // (its references are rewritten the same way) even though it is
            // not open. Missing-file rows have nothing to move.
            if id.hasPrefix("closed:"), let path = ProjectTreeMove.path(forRowID: id) {
                items.append(.divider)
                items.append(.init(title: "Move To…", action: { model.scaffold.presentMove(path) }))
                items += focusItems(path) // EngineV3FocusChapter.swift
            }
            if id.hasPrefix(ProjectFolderFiles.idPrefix) {
                let path = String(id.dropFirst(ProjectFolderFiles.idPrefix.count))
                items.append(.divider)
                if ProjectFolderFiles.opensElsewhere(path) { items.append(.init(title: "Open in Its Own App", action: { openInItsApp(path) })) }
                items.append(.init(title: "Show in Finder", action: { RevealInFinder.reveal(path: path, root: model.project.projectRoot) }))
            }
            // Tree mode's folder rows: the folder itself, when it is on disk.
            if id.hasPrefix(ProjectFileTree.folderPrefix) {
                let folder = String(id.dropFirst(ProjectFileTree.folderPrefix.count))
                if RevealInFinder.target(path: folder, root: model.project.projectRoot) != nil {
                    items.append(.divider)
                    items.append(.init(title: "Show in Finder", action: { RevealInFinder.reveal(path: folder, root: model.project.projectRoot) }))
                }
            }
            return items
        }
        var items: [SidebarTree.MenuItem] = [.init(title: "New File…", action: { model.scaffold.presentNewFile() })]
        let path = doc.path
        // Only for a row backed by a real file under the project root — never
        // for an unsaved/virtual buffer (no root yet) or one that resolves
        // outside it. `RevealInFinder.reveal` re-resolves at click time, so a
        // file deleted or moved after the menu opened is a no-op, not a crash.
        if RevealInFinder.target(path: path, root: model.project.projectRoot) != nil {
            items.append(.divider)
            items.append(.init(title: "Show in Finder", action: { RevealInFinder.reveal(path: path, root: model.project.projectRoot) }))
        }
        if doc.role != .entry {
            items.append(.divider)
            items.append(.init(title: "Rename…", action: { model.scaffold.presentRename(path) }))
            items.append(.init(title: "Move To…", action: { model.scaffold.presentMove(path) })) // ProjectMove.swift; rows also drag
            items.append(.init(title: "Move to Trash…", action: { model.scaffold.presentDelete(path) }))
        }
        items += focusItems(path) // EngineV3FocusChapter.swift
        return items
    }

    /// "Focus Preview on This Chapter" for an `\include`d file; "Show Whole
    /// Document" while the preview is focused on it.
    private func focusItems(_ path: String) -> [SidebarTree.MenuItem] {
        if model.engineV3.focus.chapters.contains(where: { $0.path == path }) {
            return [.divider, .init(title: "Show Whole Document in Preview", action: { model.showWholeDocument() })]
        }
        guard model.focusChapter(for: path) != nil else { return [] }
        return [.divider, .init(title: "Focus Preview on This Chapter", action: { model.focusPreview(on: path) })]
    }

    /// Right-click on the tree's empty space: the project as a whole. The tree
    /// has no root row, so this is where the project folder itself is revealed
    /// (#870); omitted, like the row item, while there is no project root yet.
    private func backgroundMenu() -> [SidebarTree.MenuItem] {
        var items: [SidebarTree.MenuItem] = [.init(title: "New File…", action: { model.scaffold.presentNewFile() })]
        let root = model.project.projectRoot
        if root != nil {
            if !model.manifest.exists {
                items.append(.init(title: "Create flashtex.toml…", action: { Task { await model.manifest.createManifestInteractive() } })) // ProjectManifest.swift
            }
            items.append(.divider)
            items.append(.init(title: "Show Project in Finder", action: { RevealInFinder.revealRoot(root) }))
        }
        return items
    }

    static func tooltip(for doc: ProjectDocument, kind: DocumentKind?) -> String {
        var parts = [doc.path]
        switch doc.role {
        case .entry: parts.append("main file")
        case .included(let from): parts.append("included from \(from)")
        case .opened: parts.append("opened by path")
        }
        if kind == .bibliography { parts.append("bibliography source (declared)") }
        switch doc.origin {
        case .buffer: parts.append("not saved to a file yet")
        case .disk: parts.append("read from disk")
        case .virtual(let source): parts.append("read-only, from \(source)")
        }
        if doc.isDirty { parts.append("edited since last save") }
        return parts.joined(separator: " · ")
    }

    static func spoken(for doc: ProjectDocument, kind: DocumentKind?, active: Bool) -> String {
        var s = doc.path
        if doc.role == .entry { s += ", main file" }
        if kind == .bibliography { s += ", bibliography" }
        if doc.isDirty { s += ", edited" }
        if active { s += ", active" }
        return s
    }
}

// MARK: - Outline

struct OutlineSection: View {
    @Environment(ShellModel.self) private var model
    let outline: [ProjectOutline.Entry]
    let active: ProjectOutline.File
    let theorems: [String: String]
    @Binding var shownKinds: OutlineKinds
    let stale: Bool
    let currentID: String?

    var body: some View {
        let rows = Self.rows(outline: outline, shownKinds: shownKinds, stale: stale, active: active, theorems: theorems)
        VStack(spacing: 0) {
            ToolWindowHeader(title: "Outline", icon: "list.bullet.indent") {
                if stale { ProgressView().controlSize(.mini) }
                // D1's in-header filter: which kinds are shown; order is
                // always the document's own.
                Menu {
                    ForEach(OutlineKinds.menu, id: \.kind) { kind, title in
                        Toggle(title, isOn: Binding(
                            get: { shownKinds.contains(kind) },
                            set: { if $0 { shownKinds.insert(kind) } else { shownKinds.remove(kind) } }))
                    }
                } label: {
                    // The rail's plain-outline vocabulary, not a circled or
                    // filled variant (owner on #653: one icon style); a
                    // changed filter tints accent instead.
                    let filtering = shownKinds != .standard
                    Image(systemName: "line.3.horizontal.decrease")
                        .font(DS.Fonts.base)
                        .foregroundStyle(filtering ? DS.Colors.accentSelection : DS.Colors.textSecondary)
                }
                .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                .help("Choose what the outline lists; it always keeps the document's order")
                .accessibilityLabel("Filter outline")
            }
            SidebarTree(rows: rows,
                        selectedID: currentID,
                        onSelect: { id in
                            guard let entry = outline.first(where: { $0.id == id }) else { return }
                            Task { await model.reveal(outlineEntry: entry) }
                        },
                        onBrowse: { id in
                            // The arrows stay in this file: another one opens with Return.
                            if let entry = outline.first(where: { $0.id == id }), entry.path == model.activePath {
                                model.reveal(outlineItem: entry.item, keepsKeyboard: true)
                            }
                        },
                        onEscape: { model.returnKeyboardToEditor() },
                        accessibilityLabel: "Outline",
                        keepsSelectionInView: true,
                        expansionScope: model.project.projectRoot?.path ?? "")
        }
    }

    /// Document order (never grouped by type — for prose the order is the
    /// meaning, §7), indented by nesting: sections by their sectioning level,
    /// environments and labels one step under the section they follow, and
    /// what is on a slide folded under it. Item kinds are told apart by their
    /// typed icon. With several files, each file's first section names it,
    /// and the icons of the file in the editor are in the accent colour.
    /// `theorems`: the project's own, by name (`ProjectOutline.theorems`).
    static func rows(outline: [ProjectOutline.Entry], shownKinds: OutlineKinds, stale: Bool, active: ProjectOutline.File,
                     theorems: [String: String] = [:]) -> [SidebarTree.Row] {
        let theorems = theorems.merging(active.theorems) { _, typed in typed }
        let outline = outline.map { (entry: $0, kind: $0.item.outlineKind(theorems: theorems)) }
            .filter { $0.kind == .sections || shownKinds.contains($0.kind) }
        var out: [SidebarTree.Row] = []
        if active.tooLong {
            out.append(SidebarTree.Row(id: "outline:long", icon: "list.bullet.indent", iconColor: DS.Palette.textTertiary,
                                       title: "\(active.path) is too long to list its sections", dimmed: true, selectable: false))
        }
        let topLevel = outline.filter { $0.kind == .sections }.map(\.entry.item.level).min() ?? 0
        let severalFiles = outline.contains { $0.entry.path != outline[0].entry.path }
        var named: Set<String> = []
        /// Nil before the first section: nothing to step in under.
        var sectionDepth: Int?
        /// The slide being listed: its row, nesting level and end.
        var slide: (row: Int, level: Int, end: Int, path: String)?
        for (entry, kind) in outline {
            let item = entry.item
            if let open = slide, item.utf16.location >= open.end || entry.path != open.path { slide = nil }
            if item.kind == .section { sectionDepth = min(max(0, item.level - topLevel), 4) }
            guard shownKinds.contains(kind) else { continue }
            let here = entry.path == active.path
            // Nested environments step in only when all of them are listed.
            let depth = shownKinds.contains(.environments) ? max(0, item.level) : 0
            let under = sectionDepth.map { $0 + (item.isSlide ? 2 : 1) } ?? 0 // slides further: a deck's parts stand out
            let indent = item.kind == .section ? sectionDepth ?? 0 : min(under + (slide == nil ? depth : 0), 5)
            let title = item.rowTitle(theorems: theorems)
            var row = SidebarTree.Row(
                id: entry.id,
                icon: kind == .theorems ? OutlineItemStyle.theoremIcon : OutlineItemStyle.icon(item),
                iconColor: severalFiles && here && item.kind == .section ? .controlAccentColor
                    : kind == .theorems ? DS.Palette.typePurple : OutlineItemStyle.nsColor(item),
                title: title,
                truncation: .byTruncatingTail,
                trailing: here ? "\(item.line)" : nil,
                indent: indent,
                tooltip: tooltip(item) + (severalFiles ? " of \(entry.path)" : ""),
                accessibilityLabel: spoken(item, title) + (severalFiles ? here ? ", in the open file" : ", in \(entry.path)" : ""))
            if severalFiles, item.kind == .section, named.insert(entry.path).inserted { row.trailing = (entry.path as NSString).lastPathComponent }
            if let slide {
                row.indent = max(0, item.kind == .environment ? depth - slide.level - 1 : 0)
                out[slide.row].children = (out[slide.row].children ?? []) + [row]
                out[slide.row].opensItself = true
                continue
            }
            out.append(row)
            if item.isSlide, let end = item.end { slide = (out.count - 1, item.level, end, entry.path) }
        }
        return out.isEmpty ? [nothing(stale: stale, active: active)] : out
    }

    private static func nothing(stale: Bool, active: ProjectOutline.File) -> SidebarTree.Row {
        SidebarTree.Row(id: "outline:empty", icon: stale ? "clock" : "list.bullet.indent", iconColor: DS.Palette.textTertiary,
                        title: stale || active.path.isEmpty ? "Scanning…" : "No sections in \(active.path)", dimmed: true, selectable: false)
    }

    static func tooltip(_ item: DocumentOutline.Item) -> String {
        switch item.kind {
        case .section: return "\\\(item.command){\(item.title)} — line \(item.line)"
        case .environment: return "\\begin{\(item.title)}" + (item.caption.map { " “\($0)”" } ?? "") + " — line \(item.line)"
        case .label: return "\\label{\(item.title)} — line \(item.line)"
        }
    }

    static func spoken(_ item: DocumentOutline.Item, _ title: String) -> String {
        switch item.kind {
        case .section: return "\(item.command) \(title), line \(item.line)"
        case .environment: return (title == item.title ? "environment " : "") + "\(title), line \(item.line)"
        case .label: return "label \(item.title), line \(item.line)"
        }
    }
}

/// Typed-icon vocabulary for outline items, shared by the Outline tool
/// window and the palette's Sections/Labels scopes: the glyph tells the
/// kind, the colour its *type identity* (floats green/blue, math purple,
/// labels orange, structure neutral) — never decoration.
enum OutlineItemStyle {
    static let theoremIcon = "text.book.closed"

    static func icon(_ item: DocumentOutline.Item) -> String {
        switch item.kind {
        case _ where item.isSlide: return "rectangle"
        case .section: return item.command == "part" ? "book.closed" : item.level <= 1 ? "number" : "number.square"
        case .environment:
            if DocumentOutline.floatEnvironments.contains(item.title) { return item.title.hasPrefix("table") ? "tablecells" : "photo" }
            if DocumentOutline.theoremEnvironments.contains(item.title) { return theoremIcon }
            if mathEnvironments.contains(item.title) { return "function" }
            return "curlybraces"
        case .label: return "tag"
        }
    }

    static func color(_ item: DocumentOutline.Item) -> Color { Color(nsColor: nsColor(item)) }

    static func nsColor(_ item: DocumentOutline.Item) -> NSColor {
        switch item.kind {
        case .section: return DS.Palette.textSecondary
        case .environment:
            if item.title.hasPrefix("table") { return DS.Palette.typeBlue }
            if DocumentOutline.floatEnvironments.contains(item.title) { return DS.Palette.typeGreen }
            if mathEnvironments.contains(item.title) || DocumentOutline.theoremEnvironments.contains(item.title) { return DS.Palette.typePurple }
            return DS.Palette.textSecondary
        case .label: return DS.Palette.typeOrange
        }
    }

    private static let mathEnvironments: Set<String> = ["equation", "equation*", "align", "align*", "gather", "gather*", "multline", "multline*"]
}

extension ShellModel {
    /// Sidebar/tab switching: a refused switch (pending capture insertion,
    /// unknown member) lands in the footer note instead of silently failing.
    func switchOrNote(_ path: String, keepsKeyboard: Bool = false) {
        if case .refused(let why) = project.switchDocument(to: path, keepsKeyboard: keepsKeyboard) { navigationNote = why }
    }

    /// Opens `path` and switches to it once it is a project member; a
    /// refusal (blocked by unsaved edits on the entry, read failure, …) is
    /// reported through `onRefusal` instead of being silently dropped.
    /// Shared by go-to-definition file targets, the command palette's Files
    /// rows, the sidebar's closed-row click, and the Project menu's
    /// "Open <name>" item — call sites that previously discarded
    /// `ProjectDocuments.OpenOutcome`.
    @discardableResult
    func openAndSwitch(_ path: String, role: ProjectDocument.Role, keepsKeyboard: Bool = false, onRefusal: (String) -> Void) async -> Bool {
        await openAndSwitch(path, role: role, keepsKeyboard: keepsKeyboard, open: { [project] in await project.openDocument($0, role: $1) }, onRefusal: onRefusal)
    }

    /// `open` is the membership step (a seam for tests that hold it in flight).
    func openAndSwitch(_ path: String, role: ProjectDocument.Role, keepsKeyboard: Bool = false,
                       open: (String, ProjectDocument.Role) async -> ProjectDocuments.OpenOutcome,
                       onRefusal: (String) -> Void) async -> Bool {
        navigationToken &+= 1
        let token = navigationToken, revision = editorRevision
        switch await open(path, role) {
        case .opened(let canonical), .alreadyOpen(let canonical):
            // Switch to the normalized member path (`./ch.tex` opens `ch.tex`),
            // and only if this is still the latest navigation: a newer open
            // request or any document switch meanwhile (even A→B→A, which
            // lands back on the same path) supersedes it, and so does typing.
            // The open still stands.
            if navigationToken == token, editorRevision == revision { switchOrNote(canonical, keepsKeyboard: keepsKeyboard) }
            return true
        case .refused(let why):
            onRefusal(why)
            return false
        }
    }
}
