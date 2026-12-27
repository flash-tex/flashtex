import AppKit
import SwiftUI
import FlashTeXEditorCore

/// Asks which of two texts to keep when a file changed on disk under unsaved
/// edits, with both side by side. Keep Editing is the default: Return never
/// writes over a file or replaces the edits.
@MainActor
enum ConflictPanel {
    enum Answer { case keepEditing, keepMine, reload }

    /// `disk` nil: nothing readable there, so there is nothing to compare or reload.
    static func alert(_ conflict: DocumentConflict, mine: String, disk: String?, reloadNote: String) -> NSAlert {
        let name = conflict.url.lastPathComponent
        let alert = NSAlert()
        alert.messageText = conflict.kind == .deletedExternally ? "\(name) was deleted on disk"
            : disk == nil ? "\(name) can't be read on disk" : "\(name) changed on disk"
        alert.informativeText = (disk == nil ? "" : "Your unsaved edits and the file on disk are different. ")
            + "Overwrite File replaces the file with your version." + (disk == nil ? "" : " Reload shows the file's version here. \(reloadNote)")
        alert.addButton(withTitle: "Keep Editing") // the first button is the default
        let reload = alert.addButton(withTitle: "Reload")
        reload.isEnabled = disk != nil
        alert.addButton(withTitle: "Overwrite File").hasDestructiveAction = true
        if let disk {
            let view = NSHostingView(rootView: SideBySideTexts(texts: ComparedTexts(mine, disk)))
            view.frame = NSRect(x: 0, y: 0, width: DS.Layout.compareWindowMinWidth, height: DS.Layout.editorMinHeightAbovePanel)
            alert.accessoryView = view
        }
        return alert
    }

    static func ask(_ conflict: DocumentConflict, mine: String, disk: String?, reloadNote: String) -> Answer {
        switch alert(conflict, mine: mine, disk: disk, reloadNote: reloadNote).runModal() {
        case .alertSecondButtonReturn: .reload
        case .alertThirdButtonReturn: .keepMine
        default: .keepEditing
        }
    }
}

/// Two texts lined up line by line, compared off the main thread.
@MainActor
@Observable
final class ComparedTexts {
    struct Line: Identifiable, Equatable, Sendable {
        var id: Int
        var left: VersionHistory.Row?
        var right: VersionHistory.Row?
        var skipped: Int? = nil
    }
    private(set) var lines: [Line]?

    init(_ left: String, _ right: String) {
        Thread.detachNewThread { [weak self] in
            let lines = Self.pair(VersionHistory.rows(old: left, new: right))
            // A run-loop block: the panel is modal, and one asked for from the
            // main queue holds that queue until it is answered.
            RunLoop.main.perform(inModes: [.common, .modalPanel]) { MainActor.assumeIsolated { self?.lines = lines } }
            CFRunLoopWakeUp(CFRunLoopGetMain())
        }
    }

    /// `rows` in two columns: removed lines on the left beside the added ones
    /// that replaced them, unchanged lines on both sides, each side with its
    /// own line numbers.
    nonisolated static func pair(_ rows: [VersionHistory.Row]) -> [Line] {
        var out: [Line] = []
        var left = 0 // the last line shown or skipped on the left
        var i = 0
        while i < rows.count {
            switch rows[i].kind {
            case .skipped(let n):
                left += n
                out.append(Line(id: out.count, skipped: n))
                i += 1
            case .same:
                left += 1
                var mine = rows[i]
                mine.line = left
                out.append(Line(id: out.count, left: mine, right: rows[i]))
                i += 1
            case .removed, .added:
                var gone: [VersionHistory.Row] = [], came: [VersionHistory.Row] = []
                while i < rows.count, rows[i].kind == .removed { gone.append(rows[i]); i += 1 }
                while i < rows.count, rows[i].kind == .added { came.append(rows[i]); i += 1 }
                left += gone.count
                for k in 0 ..< max(gone.count, came.count) {
                    out.append(Line(id: out.count, left: k < gone.count ? gone[k] : nil, right: k < came.count ? came[k] : nil))
                }
            }
        }
        return out
    }
}

struct SideBySideTexts: View {
    let texts: ComparedTexts

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                heading("Your version")
                Divider()
                heading("On disk")
            }
            .fixedSize(horizontal: false, vertical: true)
            Divider()
            if let lines = texts.lines, lines.isEmpty {
                Text("Both have the same lines.").font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(texts.lines ?? []) { line in
                            if let n = line.skipped {
                                Text("\(n) unchanged lines").font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textTertiary)
                                    .padding(.horizontal, DS.Space.l).padding(.vertical, DS.Space.xs)
                            } else {
                                HStack(alignment: .top, spacing: 0) {
                                    side(line.left, "Your version")
                                    Divider()
                                    side(line.right, "On disk")
                                }
                                .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                    }
                }
            }
        }
        .background(DS.Colors.surfacePrimary)
        .overlay { Rectangle().strokeBorder(DS.Colors.componentBorder, lineWidth: DS.Size.hairline) }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Your version beside the file on disk")
    }

    private func heading(_ title: String) -> some View {
        Text(title).font(DS.Fonts.header).foregroundStyle(DS.Colors.textSecondary)
            .padding(.horizontal, DS.Space.l).padding(.vertical, DS.Space.s)
            .frame(maxWidth: .infinity, alignment: .leading)
    }

    @ViewBuilder
    private func side(_ row: VersionHistory.Row?, _ whose: String) -> some View {
        let differs = row.map { $0.kind != .same } ?? false
        HStack(alignment: .firstTextBaseline, spacing: DS.Space.m) {
            if let row {
                Text("\(row.line)").foregroundStyle(DS.Colors.textTertiary)
                    .frame(width: DS.Layout.historyLineNumberWidth, alignment: .trailing)
                Text(VersionHistoryRow.marked(row, DS.Colors.severityWarning.opacity(0.3)))
                    .foregroundStyle(differs ? DS.Colors.textPrimary : DS.Colors.textSecondary)
                    .textSelection(.enabled)
            }
            Spacer(minLength: 0)
        }
        .font(DS.Fonts.monoSecondary)
        .padding(.trailing, DS.Space.m)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(differs ? DS.Colors.severityWarning.opacity(0.12) : .clear)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(row.map { "\(whose), line \($0.line)\(differs ? ", different" : ""): \($0.text)" } ?? "")
        .accessibilityHidden(row == nil)
    }
}
