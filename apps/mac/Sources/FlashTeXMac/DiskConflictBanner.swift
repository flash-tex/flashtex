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
        "Replace this buffer with the file on disk; your edits stay recoverable ("
            + (member ? "File › Restore Unsaved Snapshot…" : "Edit › Restore Discarded Buffer") + ")"
    }

    var body: some View {
        // (Asked only once some file has a conflict: `activeDiskConflict` reads the documents.)
        if model.files.conflict != nil || !model.project.saveConflicts.isEmpty, let conflict = model.activeDiskConflict {
            HStack(alignment: .firstTextBaseline, spacing: DS.Space.m) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .foregroundStyle(DS.Colors.severityWarning)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: DS.Space.xs) {
                    Text(Self.headline(conflict)).font(DS.Fonts.secondary.weight(.semibold))
                        .fixedSize(horizontal: false, vertical: true)
                    Text(Self.detail).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer(minLength: 0)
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
            .padding(DS.Space.m)
            .background(DS.Colors.surfaceSecondary)
            .accessibilityElement(children: .contain)
            .accessibilityLabel(Self.headline(conflict) + " " + Self.detail)
            .accessibilityIdentifier("editor.disk-conflict")
        } else {
            SaveFailureBanner()
        }
    }
}
