import SwiftUI

/// Over the editor while the active document changed on disk and has
/// unsaved edits (`ShellModel.activeDiskConflict`, #2597): autosave of it is
/// paused until you choose, so this is a banner, not a footer note that the
/// window's width could cut off. Overwrite File writes this buffer over the file;
/// Reload takes the file (the edits stay recoverable); Compare… shows both
/// side by side (`ConflictPanel`). A save that failed for another reason has
/// its own banner in the same place (`SaveFailureBanner`).
struct DiskConflictBanner: View {
    @Environment(ShellModel.self) var model

    static func headline(_ c: DocumentConflict) -> String {
        switch c.kind {
        case .deletedExternally: "\(c.url.lastPathComponent) was deleted on disk."
        case .alreadyExists: "A file named \(c.url.lastPathComponent) appeared on disk."
        default: "\(c.url.lastPathComponent) changed on disk, and this window has unsaved edits."
        }
    }
    static let detail = "Autosave is paused until you choose which version to keep."
    /// Where Reload's discarded edits come back from: the entry keeps them
    /// for this session, a member as an offered snapshot (#2786).
    static func reloadHelp(member: Bool) -> String {
        "Take the file on disk instead of your version. Your edits can still be brought back ("
            + (member ? "File › Restore Unsaved Snapshot…" : "Edit › Restore Discarded Buffer") + ")"
    }

    var body: some View {
        // (Asked only once some file has a conflict: `activeDiskConflict` reads the documents.)
        if model.files.conflict != nil || !model.project.saveConflicts.isEmpty, let conflict = model.activeDiskConflict {
            EditorNotice(icon: "exclamationmark.triangle.fill", iconColor: DS.Colors.severityWarning) {
                Text(Self.headline(conflict)).font(DS.Fonts.secondary.weight(.semibold))
                    .fixedSize(horizontal: false, vertical: true)
                Text(Self.detail).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            } actions: {
                Button("Compare…") { model.resolveConflictPanel() }
                    .ideDefault()
                    .help("See both versions side by side, then choose")
                Button("Overwrite File") { model.keepMineOnDisk() }
                    .ideSecondary()
                    .help("Replace the file on disk with your version")
                Button("Reload") { model.reloadTheirsFromDisk() }
                    .ideSecondary()
                    .help(Self.reloadHelp(member: model.activePath != model.menuEntryPath))
            }
            .accessibilityElement(children: .contain)
            .accessibilityLabel(Self.headline(conflict) + " " + Self.detail)
            .accessibilityIdentifier("editor.disk-conflict")
        } else {
            SaveFailureBanner()
        }
    }
}

/// A band over the editor that says what is wrong and offers what to do:
/// a file changed on disk, a failed save, a missing package. The buttons
/// stand beside the words where both fit on one line, and under them in a
/// narrower editor, where they squeezed the sentence to half its length.
struct EditorNotice<Message: View, Actions: View>: View {
    let icon: String
    let iconColor: Color
    @ViewBuilder let message: Message
    @ViewBuilder let actions: Actions

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .firstTextBaseline, spacing: DS.Space.m) {
                words
                Spacer(minLength: 0)
                actions
            }
            VStack(alignment: .leading, spacing: DS.Space.m) {
                words
                HStack(spacing: DS.Space.m) { actions }
            }
        }
        .padding(DS.Space.m)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(DS.Colors.surfaceSecondary)
    }

    private var words: some View {
        HStack(alignment: .firstTextBaseline, spacing: DS.Space.m) {
            Image(systemName: icon).foregroundStyle(iconColor).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: DS.Space.xs) { message }
        }
    }
}
