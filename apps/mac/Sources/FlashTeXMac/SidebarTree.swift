import AppKit
import SwiftUI

/// The sidebar's tree component: a real `NSOutlineView`
/// (context/PROMPT-appearance-overhaul.md §1.1 — `List` on macOS is not
/// lazy, has no selection API and no type-select), styled to the IntelliJ
/// tree: 24pt rows, full-width selection band in the muted JetBrains blue
/// that keeps the row's own text colour, hover wash, colour-coded type
/// icons, dimmed trailing detail. Rows are plain `NSTableCellView`s — no
/// SwiftUI per row. Context menus are `NSMenu` built on demand.
///
/// The component is presentation-only: rows come in as value structs and
/// clicks go out through callbacks, so the model seams (`switchOrNote`,
/// `reveal(outlineItem:)`, scaffold sheets) are exactly the ones the old
/// SwiftUI rows used.
struct SidebarTree: NSViewRepresentable {
    struct Row: Equatable, Sendable {
        var id: String
        var icon: String
        var iconColor: NSColor
        var title: String
        /// Where a title too long for the row is cut: a file's name keeps its
        /// end (the extension), a heading its beginning.
        var truncation = NSLineBreakMode.byTruncatingMiddle
        /// Dimmed title (closed includes, empty states).
        var dimmed = false
        /// Dimmed trailing detail (durable revision, line number).
        var trailing: String?
        /// The modified (unsaved) dot after the title.
        var modified = false
        /// Extra indentation steps (tree indent token per step).
        var indent = 0
        var tooltip: String?
        var accessibilityLabel: String?
        /// Non-interactive caption rows (empty states).
        var selectable = true
        /// Folder rows (the Project tree's tree mode, ProjectFileTree.swift):
        /// non-nil makes the row an expandable disclosure row holding these
        /// rows. Clicking one toggles it; it never reaches `onSelect`.
        var children: [Row]? = nil
        /// A row with `children` that is a place of its own (a slide): a
        /// click opens it, and only its triangle folds it.
        var opensItself = false
        /// False for a row whose activation changes files ("missing,
        /// create"): moving the selection onto it (arrows, type-select,
        /// VoiceOver, code) only selects it. A click, Return or an
        /// accessibility press activates it.
        var selectionActivates = true
        /// Opens in another app: one click only selects it.
        var needsDoubleClick = false
    }

    var rows: [Row]
    var selectedID: String?
    /// A click, Return or an accessibility press on a row: opens it and moves
    /// the keyboard to the text.
    var onSelect: (String) -> Void
    /// The selection moved onto a row (arrows, type-select, VoiceOver): shows
    /// it, and the keyboard stays in the tree. nil: as `onSelect`.
    var onBrowse: ((String) -> Void)? = nil
    /// Escape in the tree.
    var onEscape: (() -> Void)? = nil
    /// Context menu items for a row id; empty = no menu.
    var menuItems: (String) -> [MenuItem] = { _ in [] }
    /// Context menu for a right-click on the tree's empty space (no row under
    /// the pointer); empty = AppKit's default (none).
    var backgroundMenuItems: () -> [MenuItem] = { [] }
    /// Autosave name for column/expansion state; also names the tree for
    /// accessibility.
    var accessibilityLabel: String
    /// Scrolls to `selectedID` when it changes, and keeps it on screen when
    /// rows come or go around it, unless the user scrolled away from it.
    var keepsSelectionInView = false
    /// Drag-and-drop moves (the project tree; the outline leaves these at
    /// their defaults, so nothing there drags). `dragPath`: the rooted file a
    /// row is dragged as, nil for rows that cannot move. `dropFolder`: the
    /// folder dropping `path` on row `id` (nil id = the tree's empty space)
    /// would land in, nil to refuse the drop. `onMove`: the accepted drop.
    var dragPath: (String) -> String? = { _ in nil }
    var dropFolder: (_ path: String, _ rowID: String?) -> String? = { _, _ in nil }
    var onMove: (_ path: String, _ folder: String) -> Void = { _, _ in }
    /// Files dropped from Finder, and the folder they would land in on row
    /// `id` (nil id = the empty space; a nil folder refuses them).
    var dropFilesFolder: (_ rowID: String?) -> String? = { _ in nil }
    var onDropFiles: (_ files: [URL], _ folder: String) -> Void = { _, _ in }
    /// Folder expansion (rows with `children`): `expandedIDs` is asked for the
    /// folder ids to expand only when `expansionScope` (the project) changes,
    /// never on an ordinary update; every expand/collapse is reported through
    /// `onExpansionChange` so the caller can persist it. A reported set keeps
    /// only the folders in the tree now and the ids `keepsExpansion` vouches
    /// for (folders on disk the tree has not listed yet), so ids of deleted or
    /// renamed folders are pruned. The folders holding `selectedID` expand
    /// whenever the selection moves.
    var expansionScope = ""
    var expandedIDs: (_ scope: String) -> Set<String> = { _ in [] }
    var keepsExpansion: (_ id: String) -> Bool = { _ in false }
    var onExpansionChange: (Set<String>) -> Void = { _ in }

    struct MenuItem {
        var title: String
        var action: (() -> Void)?
        var separator = false
        static let divider = MenuItem(title: "", action: nil, separator: true)
    }

    func makeNSView(context: Context) -> NSScrollView {
        let outline = TreeOutlineView()
        outline.coordinator = context.coordinator
        outline.headerView = nil
        outline.rowHeight = DS.Row.tree
        outline.indentationPerLevel = 0 // flat items; Row.indent drives the inset (tree rows: updateNSView)
        // The one column is always exactly the tree's width (it follows the
        // outline, which follows the clip view). AppKit's default widens the
        // outline column by an indent on every expand and narrows it on every
        // collapse: it drifted wider than the sidebar (a sideways scroll that
        // clipped the top-level icons) or narrower (names middle-truncated
        // with room to spare).
        outline.autoresizesOutlineColumn = false
        outline.columnAutoresizingStyle = .lastColumnOnlyAutoresizingStyle
        outline.style = .plain
        outline.selectionHighlightStyle = .regular
        outline.allowsEmptySelection = true
        outline.allowsMultipleSelection = false
        outline.intercellSpacing = .zero
        outline.backgroundColor = .clear
        outline.focusRingType = .none
        outline.setAccessibilityLabel(accessibilityLabel)
        let column = NSTableColumn(identifier: .init("main"))
        column.resizingMask = .autoresizingMask
        outline.addTableColumn(column)
        outline.outlineTableColumn = column
        outline.delegate = context.coordinator
        outline.dataSource = context.coordinator
        outline.target = context.coordinator
        outline.action = #selector(Coordinator.rowClicked(_:))
        outline.doubleAction = #selector(Coordinator.rowDoubleClicked(_:))
        // Row moves are local drags only (never a file promise to Finder);
        // Finder's files are copied in.
        outline.registerForDraggedTypes([Coordinator.rowPasteboardType, .fileURL])
        outline.setDraggingSourceOperationMask(.move, forLocal: true)
        outline.setDraggingSourceOperationMask([], forLocal: false)
        context.coordinator.outline = outline

        let scroll = NSScrollView()
        scroll.documentView = outline
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false
        scroll.automaticallyAdjustsContentInsets = false
        scroll.contentInsets = .init(top: 0, left: 0, bottom: DS.Space.xs, right: 0)
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        let co = context.coordinator
        co.parent = self
        guard co.outline != nil else { return }
        let scopeChanged = co.expansionScope != expansionScope
        if scopeChanged {
            co.expansionScope = expansionScope
            co.revealSelectionAgain() // another project's folders, folded as they were left there
            co.expanded = expandedIDs(expansionScope)
        }
        if scopeChanged { co.reload(rows) }
        else if co.rows != rows { co.update(rows) }
        co.syncSelection(to: selectedID)
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    @MainActor
    final class Coordinator: NSObject, NSOutlineViewDataSource, NSOutlineViewDelegate {
        /// An outline item: one row, its child items (folders), its parent.
        /// Reference identity is what `NSOutlineView` tracks items by.
        final class Node: NSObject {
            fileprivate(set) var row: Row
            fileprivate(set) var children: [Node] = []
            private(set) weak var parent: Node?
            var isFolder: Bool { row.children != nil }
            /// Selecting it does nothing else, so the selection may rest on
            /// it while another row is the active one.
            var onlyTakesSelection: Bool { onlyFolds || !row.selectionActivates }
            var onlyFolds: Bool { isFolder && !row.opensItself }

            init(_ row: Row, parent: Node?, index: inout [String: Node]) {
                self.row = row
                self.parent = parent
                super.init()
                index[row.id] = self
                children = (row.children ?? []).map { Node($0, parent: self, index: &index) }
            }
        }

        var parent: SidebarTree
        var rows: [Row] = []
        private(set) var roots: [Node] = []
        private(set) var nodes: [String: Node] = [:]
        /// Any folder rows: the outline indents by level and shows disclosure
        /// triangles; otherwise it is the flat list `Row.indent` lays out.
        private(set) var hierarchical = false
        var expansionScope: String?
        var expanded: Set<String> = []
        weak var outline: NSOutlineView?
        private var suppressSelectionCallback = false
        private var suppressExpansionCallback = false
        /// The last `selectedID` synced: a row that only takes the selection
        /// (a folder, a missing file) stays selected until it changes.
        private var lastSyncedID: String??
        /// The last selection whose folders were revealed (in tree mode).
        private var lastRevealedID: String??

        init(_ parent: SidebarTree) { self.parent = parent }

        /// The selected row was on screen before the rows changed.
        private var selectionWasInView = false

        func revealSelectionAgain() { lastRevealedID = nil }

        private func isInView(_ row: Int) -> Bool {
            guard let outline, row >= 0, row < outline.numberOfRows else { return false }
            return outline.enclosingScrollView?.contentView.bounds.intersects(outline.rect(ofRow: row)) ?? false
        }

        /// Puts a row that is off screen a third of the way down.
        private func bringIntoView(_ row: Int) {
            guard let outline, let clip = outline.enclosingScrollView?.contentView else { return }
            guard clip.bounds.height > 0 else { // not laid out yet
                DispatchQueue.main.async { [weak self] in
                    guard let self, clip.bounds.height > 0, outline.selectedRow >= 0 else { return }
                    bringIntoView(outline.selectedRow)
                }
                return
            }
            let rect = outline.rect(ofRow: row)
            guard rect.minY < clip.bounds.minY || rect.maxY > clip.bounds.maxY else { return }
            restoreScroll(clip, to: NSPoint(x: clip.bounds.minX, y: max(0, rect.minY - clip.bounds.height / 3)))
        }

        /// Rows that differ only in what a row shows (a label, the modified
        /// dot, the active file's spoken label), not in which rows there are:
        /// the changed rows are redrawn in place. A tab switch changed one
        /// row's accessibility label and reloaded and re-expanded the whole
        /// tree (#2779: 15-20 ms of every 180-280 ms switch on a large
        /// project). Rows that come or go are put in or taken out alone
        /// (`patch`); a list that is mostly another one reloads.
        func update(_ newRows: [Row]) {
            guard outline != nil else { return reload(newRows) }
            guard Self.sameShape(rows, newRows) else { return patch(newRows) }
            rows = newRows
            var changed: [Node] = []
            func walk(_ nodes: [Node], _ rows: [Row]) {
                for (node, row) in zip(nodes, rows) {
                    if node.row != row {
                        var shown = row; shown.children = nil
                        var before = node.row; before.children = nil
                        node.row = row
                        if shown != before { changed.append(node) }
                    }
                    walk(node.children, row.children ?? [])
                }
            }
            walk(roots, newRows)
            inPlaceUpdates += 1
            for node in changed { outline?.reloadItem(node, reloadChildren: false) }
        }

        /// Puts in, takes out and redraws only the rows that differ. Opening a
        /// file gives its row another id: the whole tree was reloaded and every
        /// folder opened again for it, 43-226 ms of a click in a book's tree.
        private func patch(_ newRows: [Row]) {
            var ids: Set<String> = [], total = 0
            func count(_ rows: [Row]) { for row in rows { ids.insert(row.id); total += 1; count(row.children ?? []) } }
            count(newRows)
            guard let outline, total == ids.count, hierarchical == newRows.contains(where: { $0.children != nil }),
                  ids.symmetricDifference(nodes.keys).count <= Self.mostPatched else { return reload(newRows) }
            var added: [Node] = [], changed: [Node] = [], unused: [String: Node] = [:]
            func sync(_ parent: Node?, _ rows: [Row]) {
                func set(_ children: [Node]) { if let parent { parent.children = children } else { roots = children } }
                let old = parent?.children ?? roots
                let place = Dictionary(uniqueKeysWithValues: rows.enumerated().map { ($1.id, $0) })
                // A row that stays keeps its order and stays a file or a folder.
                var kept: [Int: Node] = [:], gone = IndexSet(), last = -1
                for (i, node) in old.enumerated() {
                    if let at = place[node.row.id], at > last, (rows[at].children != nil) == node.isFolder { kept[at] = node; last = at } else { gone.insert(i) }
                }
                if !gone.isEmpty {
                    set(old.enumerated().filter { !gone.contains($0.offset) }.map(\.element))
                    outline.removeItems(at: gone, inParent: parent, withAnimation: [])
                }
                let new = IndexSet(rows.indices.filter { kept[$0] == nil })
                if !new.isEmpty {
                    set(rows.enumerated().map { kept[$0] ?? Node($1, parent: parent, index: &unused) })
                    outline.insertItems(at: new, inParent: parent, withAnimation: [])
                }
                let children = parent?.children ?? roots
                added += new.map { children[$0] }
                for (at, node) in kept {
                    var shown = rows[at], before = node.row
                    shown.children = nil; before.children = nil
                    node.row = rows[at]
                    if shown != before { changed.append(node) }
                    if let below = rows[at].children { sync(node, below) }
                }
            }
            patches += 1
            keepingPlace {
                rows = newRows
                NSAnimationContext.runAnimationGroup { context in
                    context.duration = 0
                    outline.beginUpdates()
                    sync(nil, newRows)
                    outline.endUpdates()
                }
                var index: [String: Node] = [:]
                func note(_ nodes: [Node]) { for node in nodes { index[node.row.id] = node; note(node.children) } }
                note(roots)
                nodes = index
                for node in added { restoreExpansion(node) }
                for node in changed { outline.reloadItem(node, reloadChildren: false) }
            }
        }

        /// More rows than this coming or going: a reload is as quick.
        private static let mostPatched = 200
        /// Updates that put in or took out single rows (tests).
        private(set) var patches = 0
        /// Updates that redrew rows in place instead of reloading (tests).
        private(set) var inPlaceUpdates = 0
        /// Full reloads (tests).
        private(set) var reloads = 0

        /// The same ids in the same nesting.
        static func sameShape(_ a: [Row], _ b: [Row]) -> Bool {
            guard a.count == b.count else { return false }
            for (x, y) in zip(a, b) {
                guard x.id == y.id, (x.children == nil) == (y.children == nil) else { return false }
                if let xc = x.children, let yc = y.children, !sameShape(xc, yc) { return false }
            }
            return true
        }

        func reload(_ newRows: [Row]) {
            reloads += 1
            guard let outline else { return }
            keepingPlace {
                let wasHierarchical = hierarchical
                rows = newRows
                var index: [String: Node] = [:]
                roots = newRows.map { Node($0, parent: nil, index: &index) }
                nodes = index
                hierarchical = newRows.contains { $0.children != nil }
                if hierarchical != wasHierarchical { lastRevealedID = nil } // a mode switch reveals the selection again
                outline.indentationPerLevel = hierarchical ? DS.Space.l : 0
                outline.reloadData()
                for root in roots { restoreExpansion(root) }
            }
        }

        /// Changes the rows with the scroll position and the row the arrows
        /// are on left as they are.
        private func keepingPlace(_ change: () -> Void) {
            guard let outline else { return }
            selectionWasInView = isInView(outline.selectedRow)
            // `reloadData` collapses every folder (the nodes are new
            // objects) and the clip view clamps to the top of the shrunken
            // tree; re-expanding does not scroll back. Opening a file
            // changes its row (open, active), so each open from a long tree
            // jumped the sidebar to the top (#2684): the scroll position is
            // put back once the folders are open again.
            let clip = outline.enclosingScrollView?.contentView
            let keptOrigin = clip?.bounds.origin
            defer { if let clip, let keptOrigin { restoreScroll(clip, to: keptOrigin) } }
            let keptID = (outline.selectedRow >= 0 ? outline.item(atRow: outline.selectedRow) as? Node : nil)
                .flatMap { $0.onlyTakesSelection || hasKeyboard ? $0.row.id : nil }
            suppressExpansionCallback = true
            defer { suppressExpansionCallback = false }
            suppressSelectionCallback = true
            change()
            suppressSelectionCallback = false
            if let keptID, let node = nodes[keptID] ?? nodes[Self.openedID(keptID)] {
                let row = outline.row(forItem: node)
                if row >= 0 {
                    suppressSelectionCallback = true
                    outline.selectRowIndexes([row], byExtendingSelection: false)
                    suppressSelectionCallback = false
                }
            } else if keptID != nil {
                // Its row is gone (a moved or renamed file): back to the
                // active one, not to whatever now has that index.
                suppressSelectionCallback = true
                outline.deselectAll(nil)
                suppressSelectionCallback = false
                lastSyncedID = nil
            }
        }

        /// The id a file's row has once the file is open.
        static func openedID(_ id: String) -> String {
            for prefix in ["closed:", "bib:", "package:", ProjectFolderFiles.idPrefix] where id.hasPrefix(prefix) { return String(id.dropFirst(prefix.count)) }
            return id
        }

        private func restoreScroll(_ clip: NSClipView, to origin: NSPoint) {
            guard let outline, clip.bounds.origin != origin else { return }
            let content = outline.numberOfRows > 0 ? outline.rect(ofRow: outline.numberOfRows - 1).maxY : 0
            let y = min(origin.y, max(0, content - clip.bounds.height))
            clip.scroll(to: NSPoint(x: origin.x, y: y))
            outline.enclosingScrollView?.reflectScrolledClipView(clip)
        }

        /// Re-expands `node` (and, under it, the folders that were expanded
        /// when it was last collapsed) from `expanded`.
        private func restoreExpansion(_ node: Node) {
            guard node.isFolder, expanded.contains(node.row.id), let outline else { return }
            outline.expandItem(node)
            for child in node.children { restoreExpansion(child) }
        }

        func outlineView(_ outlineView: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int {
            guard let item else { return roots.count }
            return (item as? Node)?.children.count ?? 0
        }

        func outlineView(_ outlineView: NSOutlineView, child index: Int, ofItem item: Any?) -> Any {
            guard let item else { return roots[index] }
            return (item as! Node).children[index] // swiftlint:disable:this force_cast
        }

        func outlineView(_ outlineView: NSOutlineView, isItemExpandable item: Any) -> Bool {
            (item as? Node)?.isFolder ?? false
        }

        private func row(for item: Any) -> Row? { (item as? Node)?.row }

        func outlineView(_ outlineView: NSOutlineView, viewFor tableColumn: NSTableColumn?, item: Any) -> NSView? {
            guard let row = row(for: item) else { return nil }
            let cell = (outlineView.makeView(withIdentifier: TreeCellView.reuseID, owner: nil) as? TreeCellView) ?? TreeCellView()
            cell.configure(with: row, hierarchical: hierarchical)
            cell.onPress = row.selectable && (row.children == nil || row.opensItself) ? { [weak self] in self?.parent.onSelect(row.id) } : nil
            cell.actions = { [weak self] in self?.parent.menuItems(row.id) ?? [] }
            return cell
        }

        func outlineView(_ outlineView: NSOutlineView, rowViewForItem item: Any) -> NSTableRowView? {
            let view = (outlineView.makeView(withIdentifier: TreeRowView.reuseID, owner: nil) as? TreeRowView) ?? TreeRowView()
            view.identifier = TreeRowView.reuseID
            return view
        }

        func outlineView(_ outlineView: NSOutlineView, shouldSelectItem item: Any) -> Bool {
            row(for: item)?.selectable ?? false
        }

        // MARK: expansion

        /// Reports `expanded` to the caller, pruned of folders that are gone.
        private func reportExpansion() {
            expanded = expanded.filter { nodes[$0]?.isFolder == true || parent.keepsExpansion($0) }
            parent.onExpansionChange(expanded)
        }

        func outlineViewItemDidExpand(_ notification: Notification) {
            guard !suppressExpansionCallback, let node = notification.userInfo?["NSObject"] as? Node else { return }
            expanded.insert(node.row.id)
            // Folders under it that were open when it was collapsed open again.
            suppressExpansionCallback = true
            for child in node.children { restoreExpansion(child) }
            suppressExpansionCallback = false
            reportExpansion()
        }

        /// The folder being collapsed: AppKit collapses the open folders
        /// under it first, posting a collapse for each, but keeps their state
        /// for the next expand -- so must `expanded` (and what persists).
        private var collapsing: Node?

        func outlineViewItemWillCollapse(_ notification: Notification) {
            guard !suppressExpansionCallback, collapsing == nil,
                  let node = notification.userInfo?["NSObject"] as? Node else { return }
            collapsing = node
        }

        func outlineViewItemDidCollapse(_ notification: Notification) {
            guard !suppressExpansionCallback, let node = notification.userInfo?["NSObject"] as? Node else { return }
            if let collapsing, collapsing !== node { return } // a folder inside the one collapsing
            collapsing = nil
            expanded.remove(node.row.id)
            reportExpansion()
        }

        /// Expands every folder holding `id`, outermost first, so its row is
        /// visible; reports the change when one had to open.
        private func reveal(_ id: String) {
            guard let outline, let node = nodes[id] else { return }
            var chain: [Node] = []
            var p = node.parent
            while let folder = p { chain.insert(folder, at: 0); p = folder.parent }
            var changed = false
            suppressExpansionCallback = true
            for folder in chain where !outline.isItemExpanded(folder) {
                outline.expandItem(folder)
                changed = expanded.insert(folder.row.id).inserted || changed
            }
            suppressExpansionCallback = false
            if changed { reportExpansion() }
        }

        /// Click anywhere on a row activates it (the old SwiftUI rows were
        /// buttons); selection sync alone would miss re-clicks on the
        /// already-selected row. A folder row toggles instead (a click on its
        /// disclosure triangle is the triangle's own).
        @objc func rowClicked(_ sender: Any?) {
            guard let outline else { return }
            clicked(row: outline.clickedRow, at: NSApp.currentEvent.map { outline.convert($0.locationInWindow, from: nil) })
        }

        /// The click on row `index` at `point` (outline coordinates; nil when
        /// unknown). Split from the action so tests can drive it: AppKit only
        /// sets `clickedRow` inside its own mouse tracking.
        func clicked(row index: Int, at point: NSPoint?) {
            guard let outline, index >= 0,
                  let node = outline.item(atRow: index) as? Node,
                  node.row.selectable else { return }
            if node.isFolder {
                if let point, outline.frameOfOutlineCell(atRow: index).contains(point) { return }
                guard node.onlyFolds else { return parent.onSelect(node.row.id) }
                if outline.isItemExpanded(node) { outline.collapseItem(node) } else { outline.expandItem(node) }
                return
            }
            if !node.row.needsDoubleClick { parent.onSelect(node.row.id) }
        }

        /// A double-click opens a row that one click only selects (the first
        /// click already opened the others).
        @objc func rowDoubleClicked(_ sender: Any?) {
            guard let outline, outline.clickedRow >= 0, let node = outline.item(atRow: outline.clickedRow) as? Node,
                  node.row.needsDoubleClick else { return }
            parent.onSelect(node.row.id)
        }

        /// Whether the arrows and letters go to the tree now.
        private var hasKeyboard: Bool { outline.map { $0.window?.firstResponder === $0 } ?? false }

        /// Return on a row that is not a folder. False when there is no such
        /// row, so the key keeps its usual handling.
        func activateSelection() -> Bool {
            guard let outline, outline.selectedRow >= 0,
                  let node = outline.item(atRow: outline.selectedRow) as? Node,
                  !node.onlyFolds, node.row.selectable else { return false }
            parent.onSelect(node.row.id)
            return true
        }

        /// Keyboard selection (arrows, type-select) shows the row's file; a
        /// folder only takes the selection (Right/Left arrows expand/collapse
        /// it), and so does a row whose activation changes files.
        func outlineViewSelectionDidChange(_ notification: Notification) {
            // A mouse click activates through `rowClicked` (the action, on
            // mouse-up); activating here too ran every click twice. For a
            // "missing, create" row the second run reported "cannot create
            // ch7.tex: it is already open" (#2714).
            if Self.isMouseEvent(NSApp.currentEvent?.type) { return }
            guard !suppressSelectionCallback, let outline,
                  outline.selectedRow >= 0,
                  let node = outline.item(atRow: outline.selectedRow) as? Node, !node.onlyTakesSelection else { return }
            if let onBrowse = parent.onBrowse { onBrowse(node.row.id) }
            else if node.row.id != parent.selectedID { parent.onSelect(node.row.id) }
        }

        static func isMouseEvent(_ type: NSEvent.EventType?) -> Bool {
            switch type {
            case .leftMouseDown, .leftMouseUp, .leftMouseDragged, .rightMouseDown, .rightMouseUp, .otherMouseDown, .otherMouseUp: true
            default: false
            }
        }

        func syncSelection(to id: String?) {
            guard let outline else { return }
            let moved = lastSyncedID != .some(id)
            lastSyncedID = .some(id)
            // Not before its row is there: a moved file is active under its
            // new path before the rows show it.
            if hierarchical, lastRevealedID != .some(id), let id, nodes[id] != nil {
                reveal(id)
                lastRevealedID = .some(id)
            }
            let current = outline.selectedRow
            // A folder or missing file the user selected keeps the selection
            // until the active row itself changes. While the tree has the
            // keyboard its row stays, whatever is active: the next arrow
            // starts there, and the active row can lag behind quick ones (or
            // be the section around the outline's row).
            if current >= 0, hasKeyboard { return }
            if !moved, current >= 0, (outline.item(atRow: current) as? Node)?.onlyTakesSelection == true { return }
            let index = id.flatMap { nodes[$0] }.map { outline.row(forItem: $0) } ?? -1
            suppressSelectionCallback = true
            defer { suppressSelectionCallback = false }
            if index >= 0 {
                if current != index { outline.selectRowIndexes([index], byExtendingSelection: false) }
                if parent.keepsSelectionInView {
                    if moved || selectionWasInView { bringIntoView(index) }
                    selectionWasInView = false
                } else if moved && hierarchical { outline.scrollRowToVisible(index) }
            } else if current >= 0 {
                outline.deselectAll(nil)
            }
        }

        // MARK: drag-and-drop moves

        /// Private pasteboard type carrying the dragged row's rooted path.
        static let rowPasteboardType = NSPasteboard.PasteboardType("dev.flashtex.project-tree-path")

        func outlineView(_ outlineView: NSOutlineView, pasteboardWriterForItem item: Any) -> NSPasteboardWriting? {
            guard let row = row(for: item), row.selectable, let path = parent.dragPath(row.id) else { return nil }
            let pb = NSPasteboardItem()
            pb.setString(path, forType: Self.rowPasteboardType)
            return pb
        }

        /// The dragged path when the drag started in this tree.
        private func draggedPath(_ info: NSDraggingInfo) -> String? {
            guard let source = info.draggingSource as? NSOutlineView, source === outline else { return nil }
            return info.draggingPasteboard.string(forType: Self.rowPasteboardType)
        }

        /// A drop is always *on* a row or on the tree itself (the root) —
        /// never between rows; `validateDrop` retargets AppKit's insertion-gap
        /// proposal accordingly. Flat: a file row stands for its folder. Tree:
        /// the target is the folder row itself, or the folder holding the file
        /// row the pointer is over (that folder is what highlights).
        func outlineView(_ outlineView: NSOutlineView, validateDrop info: NSDraggingInfo, proposedItem item: Any?, proposedChildIndex index: Int) -> NSDragOperation {
            let target = dropTarget(proposed: item as? Node, childIndex: index), path = draggedPath(info)
            guard path != nil || info.draggingPasteboard.canReadObject(forClasses: [NSURL.self], options: Self.filesOnly) else { return [] }
            guard path.map({ parent.dropFolder($0, target?.row.id) }) ?? parent.dropFilesFolder(target?.row.id) != nil else { return [] }
            outlineView.setDropItem(target, dropChildIndex: NSOutlineViewDropOnItemIndex)
            return path == nil ? .copy : .move
        }
        private static let filesOnly: [NSPasteboard.ReadingOptionKey: Any] = [.urlReadingFileURLsOnly: true]

        func outlineView(_ outlineView: NSOutlineView, acceptDrop info: NSDraggingInfo, item: Any?, childIndex index: Int) -> Bool {
            let row = dropTarget(proposed: item as? Node, childIndex: index)?.row.id
            if let path = draggedPath(info) {
                guard let folder = parent.dropFolder(path, row) else { return false }
                parent.onMove(path, folder)
                return true
            }
            guard let folder = parent.dropFilesFolder(row),
                  let files = info.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: Self.filesOnly) as? [URL], !files.isEmpty else { return false }
            outlineView.window?.makeFirstResponder(outlineView) // ⌘Z takes the copy back
            parent.onDropFiles(files, folder)
            return true
        }

        private func dropTarget(proposed: Node?, childIndex: Int) -> Node? {
            guard hierarchical, let proposed else { return proposed }
            if childIndex == NSOutlineViewDropOnItemIndex, !proposed.isFolder { return proposed.parent }
            return proposed
        }

        func menu(forRowAt index: Int) -> NSMenu? {
            guard let node = outline?.item(atRow: index) as? Node else { return nil }
            return menu(items: parent.menuItems(node.row.id))
        }

        func backgroundMenu() -> NSMenu? { menu(items: parent.backgroundMenuItems()) }

        private func menu(items: [MenuItem]) -> NSMenu? {
            guard !items.isEmpty else { return nil }
            let menu = NSMenu()
            for item in items {
                if item.separator {
                    menu.addItem(.separator())
                } else {
                    let mi = NSMenuItem(title: item.title, action: #selector(MenuTrampoline.fire), keyEquivalent: "")
                    let trampoline = MenuTrampoline(action: item.action ?? {})
                    mi.target = trampoline
                    mi.representedObject = trampoline // keep it alive with the item
                    menu.addItem(mi)
                }
            }
            return menu
        }
    }
}

/// Objective-C target for programmatic `NSMenuItem`s built from closures.
private final class MenuTrampoline: NSObject {
    let action: () -> Void
    init(action: @escaping () -> Void) { self.action = action }
    @objc func fire() { action() }
}

/// Outline view that asks the coordinator for a context menu at the clicked
/// row, or for the tree's empty space below the rows (`NSMenu` built at click
/// time — the AppKit path the brief requires).
///
/// It also owns the hover: one tracking area for the whole tree, not one per
/// row. Per-row tracking areas get no `mouseExited` while rows scroll under a
/// stationary pointer (AppKit re-evaluates them on mouse moves only), and
/// `NSTableView` reuses row views as they scroll, so a stale hover rode
/// along onto other rows (owner report 2026-10-04). Here the hovered row is
/// recomputed from the pointer on every move *and* every scroll or row
/// change, and pushed to the visible row views.
final class TreeOutlineView: NSOutlineView {
    weak var coordinator: SidebarTree.Coordinator?
    /// The row under the pointer, -1 for none: the only row drawing a hover.
    private(set) var hoveredRow = -1
    /// The pointer in window coordinates, nil when unknown. A seam for tests;
    /// the app reads the live pointer.
    var pointerLocation: (() -> NSPoint?)?
    private var hoverArea: NSTrackingArea?
    private weak var observedClip: NSClipView?

    override func menu(for event: NSEvent) -> NSMenu? {
        let point = convert(event.locationInWindow, from: nil)
        let index = row(at: point)
        guard index >= 0 else { return coordinator?.backgroundMenu() ?? super.menu(for: event) }
        return coordinator?.menu(forRowAt: index) ?? super.menu(for: event)
    }

    override func keyDown(with event: NSEvent) {
        let isReturn = event.keyCode == 36 || event.keyCode == 76 // Return, keypad Enter
        if isReturn, !event.isARepeat, event.modifierFlags.isDisjoint(with: [.command, .option, .control, .shift]),
           coordinator?.activateSelection() == true { HeldKey.ignoreRepeats(of: event); return }
        if event.keyCode == 53, let onEscape = coordinator?.parent.onEscape { onEscape(); return }
        super.keyDown(with: event)
    }

    // MARK: hover

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if hoverArea == nil {
            let area = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .mouseMoved, .activeAlways, .inVisibleRect],
                                      owner: self)
            addTrackingArea(area)
            hoverArea = area
        }
    }

    override func mouseEntered(with event: NSEvent) {
        super.mouseEntered(with: event)
        updateHover(at: event.locationInWindow)
    }

    override func mouseMoved(with event: NSEvent) {
        super.mouseMoved(with: event)
        updateHover(at: event.locationInWindow)
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        setHoveredRow(-1)
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        observeClip()
        updateHover()
    }

    override func viewDidMoveToSuperview() {
        super.viewDidMoveToSuperview()
        observeClip()
    }

    /// Scrolling moves rows under a still pointer: re-evaluate on every
    /// bounds change of the clip view (live, momentum and programmatic).
    private func observeClip() {
        let clip = enclosingScrollView?.contentView
        guard clip !== observedClip else { return }
        if let observedClip {
            NotificationCenter.default.removeObserver(self, name: NSView.boundsDidChangeNotification, object: observedClip)
        }
        observedClip = clip
        guard let clip else { return }
        clip.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(self, selector: #selector(clipBoundsChanged(_:)),
                                               name: NSView.boundsDidChangeNotification, object: clip)
    }

    @objc private func clipBoundsChanged(_ note: Notification) { updateHover() }

    /// Rows come and go (expand, collapse, reload) under a still pointer too.
    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        updateHover()
    }

    override func reloadData() {
        super.reloadData()
        updateHover()
    }

    // MARK: disclosure triangles

    /// A folder's disclosure triangle opens and closes it at once, as a click
    /// on the folder's row does. AppKit's own triangle slid the rows in from
    /// under the folder (~0.25 s); meanwhile every row below sat a row or more
    /// above its place, so a click aimed at one just after the expand landed
    /// on the row below. The IntelliJ tree this one is styled after has no
    /// slide either.
    override func makeView(withIdentifier identifier: NSUserInterfaceItemIdentifier, owner: Any?) -> NSView? {
        let view = super.makeView(withIdentifier: identifier, owner: owner)
        if identifier == NSOutlineView.disclosureButtonIdentifier, let button = view as? NSButton {
            button.target = self
            button.action = #selector(disclosureClicked(_:))
        }
        return view
    }

    /// Option-click opens or closes every folder inside too (AppKit's own
    /// triangle does the same).
    @objc private func disclosureClicked(_ sender: NSButton) {
        let index = row(for: sender)
        guard index >= 0, let item = item(atRow: index) else { return }
        let all = NSApp.currentEvent?.modifierFlags.contains(.option) ?? false
        if isItemExpanded(item) { collapseItem(item, collapseChildren: all) } else { expandItem(item, expandChildren: all) }
    }

    override func expandItem(_ item: Any?, expandChildren: Bool) {
        super.expandItem(item, expandChildren: expandChildren)
        updateHover()
    }

    override func collapseItem(_ item: Any?, collapseChildren: Bool) {
        super.collapseItem(item, collapseChildren: collapseChildren)
        updateHover()
    }

    /// Re-reads the hovered row from the pointer (`windowPoint`, or the live
    /// pointer when nil). Only a pointer inside the visible part of the tree
    /// hovers a row.
    func updateHover(at windowPoint: NSPoint? = nil) {
        guard let window, window.isVisible,
              let point = windowPoint ?? pointerLocation?() ?? Optional(window.mouseLocationOutsideOfEventStream) else {
            setHoveredRow(-1)
            return
        }
        let local = convert(point, from: nil)
        setHoveredRow(visibleRect.contains(local) ? row(at: local) : -1)
    }

    private func setHoveredRow(_ row: Int) {
        hoveredRow = row
        // Every visible row view, not just the old and new rows: row views
        // are reused and rows shift on expand/collapse.
        enumerateAvailableRowViews { view, index in
            (view as? TreeRowView)?.hovering = index == row
        }
    }

    override func didAdd(_ rowView: NSTableRowView, forRow row: Int) {
        super.didAdd(rowView, forRow: row)
        (rowView as? TreeRowView)?.hovering = row == hoveredRow
    }
}

/// Full-width selection band and hover wash in the Islands vocabulary; the
/// selection is strong only while the arrows go to the tree
/// (`isEmphasized`, which AppKit keeps), weaker otherwise (§14). The hover is set
/// by `TreeOutlineView`, never tracked per row.
final class TreeRowView: NSTableRowView {
    static let reuseID = NSUserInterfaceItemIdentifier("TreeRowView")
    var hovering = false { didSet { if hovering != oldValue { needsDisplay = true } } }

    override func prepareForReuse() {
        super.prepareForReuse()
        hovering = false
    }

    override func drawSelection(in dirtyRect: NSRect) {
        (isEmphasized ? DS.NSColors.selectionFocused : DS.NSColors.selectionUnfocused).setFill()
        bounds.fill()
    }

    override func drawBackground(in dirtyRect: NSRect) {
        super.drawBackground(in: dirtyRect)
        if hovering, !isSelected {
            DS.NSColors.hover.setFill()
            bounds.fill()
        }
    }
}

/// icon → title → (modified dot) → spacer → dimmed trailing. Plain AppKit
/// views, laid out once and reused.
final class TreeCellView: NSTableCellView {
    static let reuseID = NSUserInterfaceItemIdentifier("TreeCellView")
    private let iconView = NSImageView()
    private let titleField = NSTextField(labelWithString: "")
    private let trailingField = NSTextField(labelWithString: "")
    private let dot = NSView()
    private var leadingConstraint: NSLayoutConstraint!
    private var dotGap: NSLayoutConstraint!
    private var dotWidth: NSLayoutConstraint!
    private var trailingGap: NSLayoutConstraint!
    /// Opens the row: VoiceOver's press. Nil for folders (the outline row
    /// opens and closes those) and captions.
    var onPress: (() -> Void)? { didSet { setAccessibilityRole(onPress == nil ? .staticText : .button) } }
    /// The row's context menu, offered as VoiceOver actions.
    var actions: (() -> [SidebarTree.MenuItem])?

    override func accessibilityCustomActions() -> [NSAccessibilityCustomAction]? {
        actions?().compactMap { item in
            item.action.map { run in NSAccessibilityCustomAction(name: item.title) { run(); return true } }
        }
    }

    override func accessibilityPerformPress() -> Bool {
        guard let onPress else { return false }
        onPress()
        return true
    }

    override func isAccessibilitySelectorAllowed(_ selector: Selector) -> Bool {
        if selector == #selector(accessibilityPerformPress) { return onPress != nil }
        return super.isAccessibilitySelectorAllowed(selector)
    }

    init() {
        super.init(frame: .zero)
        identifier = Self.reuseID
        iconView.translatesAutoresizingMaskIntoConstraints = false
        iconView.symbolConfiguration = .init(pointSize: 12, weight: .regular)
        titleField.translatesAutoresizingMaskIntoConstraints = false
        titleField.font = DS.NSFonts.base
        titleField.lineBreakMode = .byTruncatingMiddle
        titleField.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        trailingField.translatesAutoresizingMaskIntoConstraints = false
        trailingField.font = DS.NSFonts.secondaryMono
        trailingField.textColor = DS.Palette.textTertiary
        trailingField.setContentHuggingPriority(.required, for: .horizontal)
        trailingField.setContentCompressionResistancePriority(.required, for: .horizontal)
        dot.translatesAutoresizingMaskIntoConstraints = false
        dot.wantsLayer = true
        dot.layer?.cornerRadius = DS.Size.modifiedDot / 2
        addSubview(iconView)
        addSubview(titleField)
        addSubview(dot)
        addSubview(trailingField)
        leadingConstraint = iconView.leadingAnchor.constraint(equalTo: leadingAnchor, constant: DS.Space.m)
        dotGap = dot.leadingAnchor.constraint(equalTo: titleField.trailingAnchor)
        dotWidth = dot.widthAnchor.constraint(equalToConstant: 0)
        trailingGap = trailingField.leadingAnchor.constraint(greaterThanOrEqualTo: dot.trailingAnchor)
        NSLayoutConstraint.activate([
            leadingConstraint,
            iconView.centerYAnchor.constraint(equalTo: centerYAnchor),
            iconView.widthAnchor.constraint(equalToConstant: DS.Size.fileIcon + 2),
            titleField.leadingAnchor.constraint(equalTo: iconView.trailingAnchor, constant: DS.Space.s),
            titleField.centerYAnchor.constraint(equalTo: centerYAnchor),
            dotGap,
            dot.centerYAnchor.constraint(equalTo: centerYAnchor),
            dotWidth,
            dot.heightAnchor.constraint(equalToConstant: DS.Size.modifiedDot),
            trailingGap,
            trailingField.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -DS.Space.m),
            trailingField.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    func configure(with row: SidebarTree.Row, hierarchical: Bool = false) {
        // Tree rows sit after the outline's own disclosure column, which
        // already insets them.
        leadingConstraint.constant = (hierarchical ? DS.Space.xxs : DS.Space.m) + CGFloat(row.indent) * DS.Space.m
        iconView.image = NSImage(systemSymbolName: row.icon, accessibilityDescription: nil)
        iconView.contentTintColor = row.iconColor
        titleField.stringValue = row.title
        titleField.lineBreakMode = row.truncation
        titleField.textColor = row.dimmed ? DS.Palette.textSecondary : DS.Palette.textPrimary
        trailingField.stringValue = row.trailing ?? ""
        dot.isHidden = !row.modified
        // What the row does not show leaves its room to the title.
        dotGap.constant = row.modified ? DS.Space.s : 0
        dotWidth.constant = row.modified ? DS.Size.modifiedDot : 0
        trailingGap.constant = row.trailing == nil ? 0 : DS.Space.s
        colourDot()
        toolTip = row.tooltip
        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
        setAccessibilityLabel(row.accessibilityLabel ?? row.title)
    }

    /// A layer keeps the colour it was given: again when light turns dark.
    private func colourDot() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            dot.layer?.backgroundColor = DS.Palette.statusModified.cgColor
        }
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        colourDot()
    }
}
