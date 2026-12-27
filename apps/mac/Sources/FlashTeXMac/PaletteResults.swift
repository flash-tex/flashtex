import AppKit
import SwiftUI

/// The command palette's results list: a real `NSTableView` (brief §1 — the
/// palette list is an IDE-critical surface), 28pt rows in the Search
/// Everywhere anatomy: typed icon → title → dimmed context → right-aligned
/// shortcut. Full-width selection band; click runs the row; the arrow keys
/// stay in the query field (CommandPalette.swift) and drive `selectedID`.
struct PaletteResultsView: NSViewRepresentable {
    struct Row: Equatable {
        /// Where a line is, as the Problems panel says it: "line 3" in the
        /// file in front, "results.tex line 1" in another.
        static func place(_ path: String, line: Int, inFront activePath: String) -> String {
            path == activePath ? "line \(line)" : "\(path) line \(line)"
        }

        var id: String
        var icon: String
        var iconColor: NSColor
        var title: String
        var context: String
        var shortcut: String?
        /// Editor-key hint rows show a keyboard glyph and cannot run.
        var hint = false
        var accessibilityLabel: String?
    }

    var rows: [Row]
    var selectedID: String?
    /// Single click / Return on a row.
    var onRun: (String) -> Void
    /// Keyboard selection moved by the table itself (type-select).
    var onSelect: (String) -> Void
    var label = "Palette results"
    /// What was typed: a title's part that matches it is bold.
    var query = ""

    func makeNSView(context: Context) -> NSScrollView {
        let table = PaletteTableView()
        table.headerView = nil
        table.rowHeight = DS.Row.paletteResult
        table.style = .plain
        table.selectionHighlightStyle = .regular
        table.allowsEmptySelection = true
        table.allowsMultipleSelection = false
        table.intercellSpacing = .zero
        table.backgroundColor = .clear
        table.focusRingType = .none
        table.setAccessibilityLabel(label)
        let column = NSTableColumn(identifier: .init("main"))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.delegate = context.coordinator
        table.dataSource = context.coordinator
        table.target = context.coordinator
        table.action = #selector(Coordinator.rowClicked(_:))
        context.coordinator.table = table

        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        let co = context.coordinator
        co.parent = self
        guard let table = co.table else { return }
        if co.rows != rows || co.query != query {
            co.rows = rows
            co.query = query
            table.reloadData()
        }
        co.syncSelection(to: selectedID)
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    @MainActor
    final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate {
        var parent: PaletteResultsView
        var rows: [Row] = []
        var query = ""
        weak var table: NSTableView?
        private var suppressSelectionCallback = false

        init(_ parent: PaletteResultsView) { self.parent = parent }

        func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

        func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
            guard rows.indices.contains(row) else { return nil }
            let cell = (tableView.makeView(withIdentifier: PaletteCellView.reuseID, owner: nil) as? PaletteCellView) ?? PaletteCellView()
            let item = rows[row]
            cell.configure(with: item, query: query)
            cell.onPress = { [weak self] in self?.parent.onRun(item.id) }
            return cell
        }

        func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
            let view = (tableView.makeView(withIdentifier: TreeRowView.reuseID, owner: nil) as? TreeRowView) ?? TreeRowView()
            view.identifier = TreeRowView.reuseID
            return view
        }

        @objc func rowClicked(_ sender: Any?) {
            guard let table, table.clickedRow >= 0, rows.indices.contains(table.clickedRow) else { return }
            parent.onRun(rows[table.clickedRow].id)
        }

        func tableViewSelectionDidChange(_ notification: Notification) {
            guard !suppressSelectionCallback, let table, table.selectedRow >= 0,
                  rows.indices.contains(table.selectedRow) else { return }
            let id = rows[table.selectedRow].id
            if id != parent.selectedID { parent.onSelect(id) }
        }

        func syncSelection(to id: String?) {
            guard let table else { return }
            let index = rows.firstIndex { $0.id == id }
            suppressSelectionCallback = true
            defer { suppressSelectionCallback = false }
            if let index {
                if table.selectedRow != index {
                    table.selectRowIndexes([index], byExtendingSelection: false)
                    table.scrollRowToVisible(index)
                    // The keyboard is in the search field, where VoiceOver
                    // does not hear the arrow keys move this selection.
                    if NSWorkspace.shared.isVoiceOverEnabled {
                        NSAccessibility.post(element: table, notification: .announcementRequested,
                                             userInfo: [.announcement: rows[index].accessibilityLabel ?? rows[index].title,
                                                        .priority: NSAccessibilityPriorityLevel.medium.rawValue])
                    }
                }
            } else if table.selectedRow >= 0 {
                table.deselectAll(nil)
            }
        }
    }
}

/// Washes the row under the pointer, as the sidebar's trees do.
private final class PaletteTableView: NSTableView {
    private var hoverArea: NSTrackingArea?

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        guard hoverArea == nil else { return }
        let area = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .mouseMoved, .activeAlways, .inVisibleRect], owner: self)
        addTrackingArea(area)
        hoverArea = area
    }

    override func mouseMoved(with event: NSEvent) {
        super.mouseMoved(with: event)
        hover(row(at: convert(event.locationInWindow, from: nil)))
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        hover(-1)
    }

    /// The rows under a still pointer changed: the wash waits for it to move.
    override func scrollWheel(with event: NSEvent) {
        super.scrollWheel(with: event)
        hover(-1)
    }

    private func hover(_ row: Int) {
        enumerateAvailableRowViews { view, index in (view as? TreeRowView)?.hovering = index == row }
    }
}

/// A shortcut with room round it. (Spaces in the text are no substitute: the
/// one at the end is left out when a line is centred.)
private final class KeyCapField: NSTextField {
    override var intrinsicContentSize: NSSize {
        let size = super.intrinsicContentSize
        return NSSize(width: size.width + 2 * DS.Space.xs, height: size.height)
    }
}

/// icon → title → dimmed context → spacer → key cap (rounded bordered mono).
final class PaletteCellView: NSTableCellView {
    static let reuseID = NSUserInterfaceItemIdentifier("PaletteCellView")
    private let iconView = NSImageView()
    private let titleField = NSTextField(labelWithString: "")
    private let contextField = NSTextField(labelWithString: "")
    private let capField = KeyCapField(labelWithString: "")
    private let hintIcon = NSImageView()
    /// What VoiceOver's press does: the same as a click on the row.
    var onPress: (() -> Void)?

    override func accessibilityPerformPress() -> Bool {
        guard let onPress else { return false }
        onPress()
        return true
    }

    init() {
        super.init(frame: .zero)
        identifier = Self.reuseID
        for v in [iconView, titleField, contextField, capField, hintIcon] as [NSView] {
            v.translatesAutoresizingMaskIntoConstraints = false
            addSubview(v)
        }
        iconView.symbolConfiguration = .init(pointSize: 12, weight: .regular)
        titleField.font = DS.NSFonts.base
        titleField.lineBreakMode = .byTruncatingTail
        titleField.setContentCompressionResistancePriority(.defaultHigh, for: .horizontal)
        contextField.font = DS.NSFonts.secondary
        contextField.textColor = DS.Palette.textSecondary
        contextField.lineBreakMode = .byTruncatingTail
        contextField.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        capField.font = DS.NSFonts.secondaryMono
        capField.textColor = DS.Palette.textSecondary
        capField.alignment = .center
        capField.wantsLayer = true
        capField.layer?.cornerRadius = DS.Radius.control
        capField.layer?.borderWidth = DS.Size.hairline
        capField.setContentHuggingPriority(.required, for: .horizontal)
        capField.setContentCompressionResistancePriority(.required, for: .horizontal)
        hintIcon.symbolConfiguration = .init(pointSize: 11, weight: .regular)
        hintIcon.image = NSImage(systemSymbolName: "keyboard", accessibilityDescription: "editor key")
        NSLayoutConstraint.activate([
            iconView.leadingAnchor.constraint(equalTo: leadingAnchor, constant: DS.Space.l),
            iconView.centerYAnchor.constraint(equalTo: centerYAnchor),
            iconView.widthAnchor.constraint(equalToConstant: DS.Size.fileIcon + 2),
            titleField.leadingAnchor.constraint(equalTo: iconView.trailingAnchor, constant: DS.Space.m),
            titleField.centerYAnchor.constraint(equalTo: centerYAnchor),
            contextField.leadingAnchor.constraint(equalTo: titleField.trailingAnchor, constant: DS.Space.m),
            contextField.centerYAnchor.constraint(equalTo: centerYAnchor),
            hintIcon.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -DS.Space.l),
            hintIcon.centerYAnchor.constraint(equalTo: centerYAnchor),
            capField.trailingAnchor.constraint(equalTo: hintIcon.leadingAnchor, constant: -DS.Space.s),
            capField.centerYAnchor.constraint(equalTo: centerYAnchor),
            capField.leadingAnchor.constraint(greaterThanOrEqualTo: contextField.trailingAnchor, constant: DS.Space.m),
            capField.widthAnchor.constraint(greaterThanOrEqualToConstant: 28),
        ])
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    /// Where the words of `query` are in `title`, as the palette matches them.
    static func matches(of query: String, in title: String) -> [NSRange] {
        let ns = title as NSString
        return query.split(whereSeparator: \.isWhitespace).map { ns.range(of: String($0), options: .caseInsensitive) }
            .filter { $0.location != NSNotFound }
    }

    func configure(with row: PaletteResultsView.Row, query: String = "") {
        iconView.image = NSImage(systemSymbolName: row.icon, accessibilityDescription: nil)
        iconView.contentTintColor = row.iconColor
        let line = NSMutableParagraphStyle()
        line.lineBreakMode = .byTruncatingTail
        let title = NSMutableAttributedString(string: row.title, attributes: [.font: DS.NSFonts.base, .foregroundColor: DS.Palette.textPrimary,
                                                                              .paragraphStyle: line])
        for range in Self.matches(of: query, in: row.title) { title.addAttribute(.font, value: DS.NSFonts.baseSemibold, range: range) }
        titleField.attributedStringValue = title
        contextField.stringValue = row.context
        capField.isHidden = row.shortcut == nil
        capField.stringValue = row.shortcut ?? ""
        colourCap()
        hintIcon.isHidden = !row.hint
        hintIcon.contentTintColor = DS.Palette.textTertiary
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel(row.accessibilityLabel ?? row.title)
    }

    /// A layer keeps the colour it was given: again when light turns dark.
    private func colourCap() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            capField.layer?.borderColor = DS.Palette.componentBorder.cgColor
        }
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        colourCap()
    }
}
