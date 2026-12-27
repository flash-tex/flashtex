import SwiftUI

/// Why a save did not reach the disk, in plain words.
enum SaveFailure {
    static func plain(_ reason: String) -> String {
        func says(_ s: String) -> Bool { reason.localizedCaseInsensitiveContains(s) }
        if says("the file is read-only") { return "The file is read-only." }
        if says("os error 13)") || says("Permission denied") { return "You don't have permission to change it or its folder." }
        if says("os error 1)") || says("Operation not permitted") || says("is locked") {
            return "The file or its folder is locked. To unlock it, choose Get Info in Finder and clear Locked."
        }
        if says("os error 28)") || says("No space left") { return "The disk is full." }
        if says("os error 30)") || says("Read-only file system") { return "The disk is read-only." }
        if says("os error 2)") || says("No such file") { return "Its folder is no longer there." }
        if says("the disk did not answer") { return "The disk did not answer. Check that it is connected, then save again." }
        if says("no save receipt") { return "The disk has not confirmed the save yet." }
        // Any other error of the system: its words, without its number.
        return reason.replacingOccurrences(of: #"^io: | \(os error \d+\)"#, with: "", options: .regularExpression)
    }

    /// The file is there and marked read-only for this user. A save replaces
    /// the file, which needs only its folder, so it has to ask.
    nonisolated static func isReadOnly(_ url: URL) -> Bool { access(url.path, W_OK) != 0 && errno == EACCES }

    /// Why a save to `url` would be refused now: the file is locked or
    /// read-only, or its folder cannot be written. Never on the main thread:
    /// the folder may be on a network volume.
    nonisolated static func lock(_ url: URL) -> String? {
        var info = stat()
        if lstat(url.path, &info) == 0, info.st_flags & UInt32(UF_IMMUTABLE | SF_IMMUTABLE) != 0 { return "the file is locked" }
        if access(url.deletingLastPathComponent().path, W_OK) != 0, errno == EACCES || errno == EROFS || errno == EPERM {
            return errno == EROFS ? "the disk is read-only" : "its folder can't be changed"
        }
        if isReadOnly(url) { return "the file is read-only" }
        return nil
    }
}

extension ShellModel {
    /// The file `doc` is saved to (nil: none yet, or shown from outside the project).
    func fileURL(of doc: ProjectDocument) -> URL? {
        if case .virtual = doc.origin { return nil }
        return doc.role == .entry ? documentURL : documentURL?.deletingLastPathComponent().standardizedFileURL.appendingPathComponent(doc.path)
    }

    /// The open documents whose last save failed and that still have unsaved
    /// edits, the active one first. Reads nothing per keystroke while no save
    /// has failed (`chrome.listing` is the throttled copy).
    var unsavedAfterFailure: [(path: String, why: String)] {
        guard !files.saveFailures.isEmpty else { return [] }
        let failed = chrome.listing.compactMap { doc -> (path: String, why: String)? in
            guard doc.isDirty, let url = fileURL(of: doc), let why = files.saveFailure(of: url) else { return nil }
            return (doc.path, SaveFailure.plain(why))
        }
        return failed.filter { $0.path == activePath } + failed.filter { $0.path != activePath }
    }

    /// The banner's Try Again.
    func retrySave(_ path: String) {
        if path != project.entryPath { Task { await saveDocumentInteractive(path) }; return }
        if !saveEntryTexInBackground() { saveEntryTex() }
    }

    /// The banner's Save As…: `path`, wherever the editor is.
    func saveAsAfterFailure(_ path: String) {
        if activePath != path { switchOrNote(path) }
        guard activePath == path else { return }
        saveTexAsInBackground()
    }
}

/// Over the editor from a failed save until that document is saved: the text
/// is not in its file, which the footer's note did not make plain.
struct SaveFailureBanner: View {
    @Environment(ShellModel.self) var model

    static func headline(_ paths: [String]) -> String {
        let names = paths.map { ($0 as NSString).lastPathComponent }
        guard names.count > 1, let last = names.last else { return "\(names.first ?? "") is not saved." }
        return names.dropLast().joined(separator: ", ") + " and \(last) are not saved."
    }

    static func detail(_ why: String, several: Bool) -> String {
        "\(why) Your edits are kept, but not in the \(several ? "files until they are" : "file until it is") saved."
    }

    var body: some View {
        let failed = model.unsavedAfterFailure
        if let first = failed.first {
            let headline = Self.headline(failed.map(\.path)), detail = Self.detail(first.why, several: failed.count > 1)
            EditorNotice(icon: "xmark.octagon.fill", iconColor: DS.Colors.severityError) {
                Text(headline).font(DS.Fonts.secondary.weight(.semibold))
                    .fixedSize(horizontal: false, vertical: true)
                Text(detail).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            } actions: {
                Button("Try Again") { for f in failed { model.retrySave(f.path) } }
                    .ideDefault()
                Button("Save As…") { model.saveAsAfterFailure(first.path) }
                    .ideSecondary()
                    .help("Save \(first.path) under another name or in another folder")
            }
            .accessibilityElement(children: .contain)
            .accessibilityLabel(headline + " " + detail)
            .accessibilityIdentifier("editor.save-failed")
            // Said once when it appears: it is not where VoiceOver reads.
            .task(id: headline) { AccessibilityNotification.Announcement(headline + " " + first.why).post() }
        } else if let failed = model.files.failedSaveAs {
            let headline = Self.headline([failed.name]), detail = failed.why + " Your text is still open here."
            EditorNotice(icon: "xmark.octagon.fill", iconColor: DS.Colors.severityError) {
                Text(headline).font(DS.Fonts.secondary.weight(.semibold))
                    .fixedSize(horizontal: false, vertical: true)
                Text(detail).font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            } actions: {
                Button("Save As…") { model.saveAsAfterFailure(failed.member ?? model.project.entryPath) }
                    .ideDefault()
                Button("Dismiss") { model.files.failedSaveAs = nil }
                    .ideSecondary()
            }
            .accessibilityElement(children: .contain)
            .accessibilityLabel(headline + " " + detail)
            .accessibilityIdentifier("editor.save-as-failed")
            .task(id: failed) { AccessibilityNotification.Announcement(headline + " " + detail).post() }
        }
    }
}
