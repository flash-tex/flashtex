import AppKit
import ObjectiveC
import FlashTeXProtocol

/// Durable copies of unsaved text (lane mac-document-files-2).
///
/// `recoverableBuffer` and `ProjectDocuments.detachedBuffers` keep discarded
/// text for the session only, and only while the preview controller's ledger
/// is *not* the durable home of that text (a session temporary project for
/// an unsaved buffer, the direct worker route, the fixture route, or no
/// helper at all). This store makes such text survive the process: one JSON snapshot
/// per file under Application Support (`FLASHTEX_DIRTY_SNAPSHOTS` overrides
/// the directory for tests and automation), written when
///
/// - a reload or open discards a dirty buffer (`adoptOpenedText`),
/// - a non-entry member is detached with unsaved edits,
/// - an external change is detected while the buffer is dirty (both texts are
///   then recoverable: the buffer here, the disk text through the reviewed
///   reload), a conflicting save included,
/// - the app quits without saving (`preserveDirtyBuffers`, parent hook).
///
/// Beside it, each file has a running copy (`keepUnsavedText`): what is typed
/// and not saved right now, because a save failed, autosave is off, the file
/// changed on disk or the typing has not paused. It is there for a crash: a
/// save removes it, and opening the file after one makes it the file's
/// snapshot.
///
/// Opening a file (entry or member) whose snapshot still differs from the
/// disk text offers it (`files.offeredSnapshots`, `captureNote`); the user
/// restores it explicitly (`restoreDirtySnapshot`, buffer becomes dirty
/// against the current disk text — never a silent overwrite) or discards it.
/// A snapshot whose text is what the file now holds is moot and removed. A
/// successful save of exactly the snapshot's text removes it too. No other save
/// does, and when another text is kept over it, it stays as a version
/// (File › Version History…).
struct DirtySnapshot: Codable, Equatable, Identifiable {
    /// Absolute path of the file the text belongs to (the entry document's
    /// URL, or `<project root>/<rooted path>` for a member).
    var file: String
    var text: String
    /// Hash of the disk file the text was dirty against (nil: no file then).
    var diskSha256: String?
    var savedAt: Date
    var reason: String

    var url: URL { URL(fileURLWithPath: file) }
    var id: String { DirtySnapshotStore.key(for: url) }
    var summary: String {
        "\(url.lastPathComponent): unsaved text (\(reason), \(Self.stamp.string(from: savedAt)))"
    }
    private static let stamp: DateFormatter = {
        let f = DateFormatter()
        f.dateStyle = .medium
        f.timeStyle = .short
        return f
    }()
}

/// The on-disk store: `<directory>/<sha256(path)>.json`, one entry per file
/// (its running copy: the same name in `running/`), atomic writes. Everything
/// is best-effort and logged: a store that cannot be written never blocks the
/// file operation that triggered it (the text is still in memory), it just is
/// not durable.
@MainActor
final class DirtySnapshotStore {
    var directory: URL
    /// Last store failure (tests read this; the UI sees the log).
    private(set) var lastError: String?

    init(directory: URL? = nil) {
        self.directory = directory ?? Self.defaultDirectory()
    }

    static func defaultDirectory() -> URL {
        if let env = ProcessInfo.processInfo.environment["FLASHTEX_DIRTY_SNAPSHOTS"], !env.isEmpty {
            return URL(fileURLWithPath: env, isDirectory: true)
        }
        if NSClassFromString("XCTestCase") != nil {
            // Test processes exercise discard/reload paths on temp files all
            // the time; keep their snapshots out of the user's store.
            return FileManager.default.temporaryDirectory.appendingPathComponent("flashtex-dirty-snapshots-xctest-\(getpid())", isDirectory: true)
        }
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        return base.appendingPathComponent("FlashTeX/dirty-snapshots", isDirectory: true)
    }

    nonisolated static func key(for url: URL) -> String {
        String(SourceDigest.sha256Hex(url.standardizedFileURL.path).prefix(32))
    }

    func fileURL(for url: URL, running: Bool = false) -> URL { Self.fileURL(for: url, running: running, in: directory) }

    private nonisolated static func fileURL(for url: URL, running: Bool, in directory: URL) -> URL {
        (running ? directory.appendingPathComponent("running", isDirectory: true) : directory).appendingPathComponent(key(for: url) + ".json")
    }

    /// Writes made off the main thread; the store's other operations wait
    /// for them, so all of them happen in the order asked for.
    private let later = DispatchQueue(label: "tech.flashtex.dirty-snapshots", qos: .utility)

    /// The files with a running copy written by this store and not removed since.
    private(set) var running: Set<URL> = []

    /// Writes the running copy of `url`, off the main thread; `make` reads and hashes there too.
    func writeRunning(for url: URL, _ make: @escaping @Sendable () -> DirtySnapshot) {
        let directory = directory
        running.insert(url.standardizedFileURL)
        later.async {
            let snapshot = make()
            do { try Self.put(snapshot, running: true, in: directory) } catch {
                FlashTeXLog.write("snapshots: could not write the unsaved-text snapshot for \(snapshot.url.lastPathComponent): \(error.localizedDescription)")
            }
        }
    }

    /// Removes the running copy of `url`, when this store wrote one, off the main thread.
    func removeRunning(for url: URL) {
        guard running.remove(url.standardizedFileURL) != nil else { return }
        let file = fileURL(for: url, running: true)
        later.async { try? FileManager.default.removeItem(at: file) }
    }

    private nonisolated static func put(_ snapshot: DirtySnapshot, running: Bool = false, in directory: URL) throws {
        let e = JSONEncoder()
        e.outputFormatting = [.prettyPrinted, .sortedKeys]
        e.dateEncodingStrategy = .iso8601
        let file = fileURL(for: snapshot.url, running: running, in: directory)
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        try e.encode(snapshot).write(to: file, options: .atomic)
    }

    private static let decoder: JSONDecoder = {
        let d = JSONDecoder()
        d.dateDecodingStrategy = .iso8601
        return d
    }()

    /// Writes (replaces) the snapshot for its file. Returns the JSON path, or
    /// nil (with `lastError`) when the store is not writable.
    @discardableResult
    func write(_ snapshot: DirtySnapshot) -> URL? {
        later.sync {}
        do {
            let target = fileURL(for: snapshot.url)
            try Self.put(snapshot, in: directory)
            lastError = nil
            FlashTeXLog.write("snapshots: kept \(snapshot.text.utf8.count) bytes of unsaved \(snapshot.url.lastPathComponent) (\(snapshot.reason)) at \(target.path)")
            return target
        } catch {
            lastError = "could not write the unsaved-text snapshot for \(snapshot.url.lastPathComponent): \(error.localizedDescription)"
            FlashTeXLog.write("snapshots: " + lastError!)
            return nil
        }
    }

    func read(for url: URL, running: Bool = false) -> DirtySnapshot? {
        later.sync {}
        guard let data = try? Data(contentsOf: fileURL(for: url, running: running)) else { return nil }
        guard let s = try? Self.decoder.decode(DirtySnapshot.self, from: data),
              s.url.standardizedFileURL.path == url.standardizedFileURL.path else { return nil }
        return s
    }

    func remove(for url: URL, running: Bool = false) {
        later.sync {}
        if running { self.running.remove(url.standardizedFileURL) }
        try? FileManager.default.removeItem(at: fileURL(for: url, running: running))
    }

    /// Every readable snapshot in the store, newest first.
    func all() -> [DirtySnapshot] {
        later.sync {}
        guard let names = try? FileManager.default.contentsOfDirectory(atPath: directory.path) else { return [] }
        return names.filter { $0.hasSuffix(".json") }
            .compactMap { name -> DirtySnapshot? in
                guard let data = try? Data(contentsOf: directory.appendingPathComponent(name)) else { return nil }
                return try? Self.decoder.decode(DirtySnapshot.self, from: data)
            }
            .sorted { $0.savedAt > $1.savedAt }
    }

    /// Snapshots of files under `root` (the project directory), newest first.
    func snapshots(under root: URL) -> [DirtySnapshot] {
        let prefix = root.standardizedFileURL.path + "/"
        return all().filter { $0.url.standardizedFileURL.path.hasPrefix(prefix) }
    }
}

extension ShellModel {
    private static var snapshotsKey = 0
    /// Durable unsaved-text store (see `DirtySnapshotStore`).
    var dirtySnapshots: DirtySnapshotStore {
        if let existing = objc_getAssociatedObject(self, &Self.snapshotsKey) as? DirtySnapshotStore { return existing }
        let store = DirtySnapshotStore()
        objc_setAssociatedObject(self, &Self.snapshotsKey, store, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return store
    }

    /// What `url` holds on disk right now: a plain read, not the rooted
    /// helper (a hash for the record; nothing is written and the helper
    /// bound to the open document's root must not be rebound for it).
    private nonisolated static func diskText(at url: URL) -> String? {
        guard let data = try? Data(contentsOf: url) else { return nil }
        return String(exactUTF8: data)
    }

    /// Keeps `text` (the unsaved buffer of `url`) durably. `reason` is shown
    /// when the snapshot is offered. A text identical to the disk file is not
    /// dirty and is not kept (a stale snapshot for that file is removed).
    @discardableResult
    func preserveDirtyText(_ text: String, at url: URL, reason: String) -> DirtySnapshot? {
        let disk = Self.diskText(at: url)
        if let disk, disk.sameBytes(as: text) {
            dirtySnapshots.remove(for: url)
            return nil
        }
        let diskHash = disk.map { SourceDigest.sha256Hex($0) }
        let snapshot = DirtySnapshot(file: url.standardizedFileURL.path, text: text, diskSha256: diskHash, savedAt: Date(), reason: reason)
        guard storeSnapshot(snapshot) != nil else { return nil }
        return snapshot
    }

    /// Writes `snapshot`; another text the file's snapshot held, which may
    /// still be on offer, goes to its versions (File › Version History…).
    func storeSnapshot(_ snapshot: DirtySnapshot) -> URL? {
        if let old = dirtySnapshots.read(for: snapshot.url), !old.text.sameBytes(as: snapshot.text) {
            noteVersion(url: snapshot.url, text: old.text, replacing: true)
        }
        return dirtySnapshots.write(snapshot)
    }

    /// Keeps `text`, which `url` does not hold, for after a crash: the file's
    /// running copy, off the main thread (a file that cannot be changed comes
    /// here at every typing pause). A save removes it (`snapshotSaved`).
    func keepUnsavedText(_ text: String, at url: URL, reason: String = "it could not be saved") {
        let now = Date()
        dirtySnapshots.writeRunning(for: url) {
            DirtySnapshot(file: url.standardizedFileURL.path, text: text, diskSha256: Self.diskText(at: url).map { SourceDigest.sha256Hex($0) },
                          savedAt: now, reason: reason)
        }
    }

    /// At a typing pause: keeps what no save is about to write (autosave is
    /// off, or a change on disk waits for an answer), and drops the running
    /// copies of documents with nothing unsaved any more. While the user is
    /// still `typing`, no save is about to write anything.
    func keepWhatNoSaveWrites(typing: Bool = false) {
        let autosave = EditorPreferences.shared.autosave
        for doc in documents where project.readOnlyNote(for: doc.path) == nil {
            guard let url = fileURL(of: doc.path) else { continue }
            if !project.isDirty(doc.path) {
                dirtySnapshots.removeRunning(for: url)
            } else if typing || !autosave || (doc.path == project.entryPath ? files.conflict : project.saveConflict(for: doc.path)) != nil {
                keepUnsavedText(doc.text, at: url, reason: "it was not saved")
            }
        }
    }

    /// The file of the open document `path`; nil when it has none yet.
    private func fileURL(of path: String) -> URL? {
        path == project.entryPath ? documentURL : project.projectRoot?.appendingPathComponent(path)
    }

    /// What became of one document's text when a discard tried to keep it.
    enum DiscardPreservation: Equatable {
        /// Written to the store.
        case kept(DirtySnapshot)
        /// Identical to the file: nothing to keep (a stale snapshot was removed).
        case clean
        /// Differs from the file and the store could not keep it (why).
        case failed(String)
    }

    /// `preserveDirtyText` for a discard that drops the only in-memory copy:
    /// `.failed` when the text differs from the file and the store could not
    /// keep it, so the caller must not replace the buffer (#806).
    func preserveDiscardedText(_ text: String, at url: URL, reason: String) -> DiscardPreservation {
        if let s = preserveDirtyText(text, at: url, reason: reason) { return .kept(s) }
        if Self.diskText(at: url)?.sameBytes(as: text) == true { return .clean }
        return .failed(dirtySnapshots.lastError ?? "snapshot store not writable")
    }

    /// One file touched by a discard attempt: the snapshot it had before, if any.
    struct SnapshotRollback { var url: URL; var previous: DirtySnapshot? }

    /// Undoes what an aborted discard wrote (#811): a discard that keeps A's
    /// snapshot and then fails on B replaces nothing, so A's new snapshot
    /// would be a stale "discarded" copy offered for text that was never
    /// discarded. Each file gets back the snapshot it had before, or none.
    func rollBackSnapshots(_ touched: [SnapshotRollback]) {
        for t in touched.reversed() {
            if let previous = t.previous { dirtySnapshots.write(previous) } else { dirtySnapshots.remove(for: t.url) }
        }
        if !touched.isEmpty {
            FlashTeXLog.write("snapshots: withdrew \(touched.count) snapshot(s) written by an aborted discard")
        }
    }

    /// Keeps every dirty member durably (entry: its URL; members: their
    /// rooted files). For the quit flow's "Don't Save" and
    /// `applicationWillTerminate` (parent hooks), and callable any time.
    /// Returns what was written; a buffer without a file cannot be kept.
    @discardableResult
    func preserveDirtyBuffers(reason: String) -> [DirtySnapshot] {
        var kept: [DirtySnapshot] = []
        for doc in project.listing where doc.isDirty {
            guard let text = documents.first(where: { $0.path == doc.path })?.text else { continue }
            guard let url = fileURL(of: doc.path), let s = preserveDirtyText(text, at: url, reason: reason) else { continue }
            kept.append(s)
        }
        return kept
    }

    /// Offers the stored snapshot of `url` if it still differs from what the
    /// file holds (`currentText`); a moot snapshot is removed. Called after an
    /// open (entry and members); never changes the buffer.
    @discardableResult
    func offerDirtySnapshot(for url: URL, currentText: String) -> DirtySnapshot? {
        // A running copy no save removed: the app went away with it. The newer
        // of it and the snapshot is offered, the other one is a version.
        if let running = dirtySnapshots.read(for: url, running: true) {
            var done = true
            if let kept = dirtySnapshots.read(for: url), kept.savedAt > running.savedAt {
                if !kept.text.sameBytes(as: running.text) { noteVersion(url: url, text: running.text, replacing: true) }
            } else if !running.text.sameBytes(as: currentText) {
                done = storeSnapshot(running) != nil
            }
            if done { dirtySnapshots.remove(for: url, running: true) }
        }
        guard let s = dirtySnapshots.read(for: url) else { return nil }
        if s.text.sameBytes(as: currentText) {
            dirtySnapshots.remove(for: url)
            files.offeredSnapshots.removeAll { $0.id == s.id }
            return nil
        }
        files.offeredSnapshots.removeAll { $0.id == s.id }
        files.offeredSnapshots.append(s)
        FlashTeXLog.write("snapshots: offering unsaved text for \(url.lastPathComponent) (\(s.reason))")
        return s
    }

    /// Restores an offered snapshot into its document: the entry (buffer must
    /// be clean, like `restoreDiscardedBuffer`) or an open member (switched
    /// to). The buffer is then dirty against the current disk text; nothing
    /// is written to disk. The snapshot is consumed.
    @discardableResult
    func restoreDirtySnapshot(_ snapshot: DirtySnapshot) -> Bool {
        let target = snapshot.url.standardizedFileURL
        if let documentURL, documentURL.standardizedFileURL == target {
            if project.isDirty(project.entryPath) {
                captureNote = "This document has unsaved edits. Save it before restoring the unsaved snapshot of \(target.lastPathComponent)."
                return false
            }
            if activePath != project.entryPath, case .refused(let why) = project.switchDocument(to: project.entryPath) {
                captureNote = "Cannot restore the snapshot of \(target.lastPathComponent): \(why)"
                return false
            }
            putBack(snapshot, in: target)
        } else if let root = project.projectRoot, target.path.hasPrefix(root.standardizedFileURL.path + "/") {
            let path = String(target.path.dropFirst(root.standardizedFileURL.path.count + 1))
            // The entry is matched by its file, above: its path is not proof.
            guard project.isOpen(path), path != project.entryPath else {
                captureNote = "Open \(path) in the project before restoring its unsaved snapshot."
                return false
            }
            if project.isDirty(path) {
                captureNote = "\(path) has unsaved edits; save it before restoring the unsaved snapshot."
                return false
            }
            if case .refused(let why) = project.switchDocument(to: path) {
                captureNote = "Cannot restore the snapshot of \(path): \(why)"
                return false
            }
            putBack(snapshot, in: target)
        } else {
            captureNote = "\(target.lastPathComponent) is not part of the open project; open it first to restore its unsaved snapshot."
            return false
        }
        files.offeredSnapshots.removeAll { $0.id == snapshot.id }
        captureNote = "Restored the unsaved text of \(target.lastPathComponent) (\(snapshot.reason)). It is not saved yet."
        return true
    }

    /// The active document takes the text of `snapshot`, which goes on as its
    /// running copy until it is saved.
    private func putBack(_ snapshot: DirtySnapshot, in target: URL) {
        keepUnsavedText(snapshot.text, at: target, reason: snapshot.reason)
        if dirtySnapshots.read(for: target, running: true)?.text.sameBytes(as: snapshot.text) == true { removeSnapshot(snapshot) }
        updateActiveText(snapshot.text)
    }

    /// Removes `snapshot` from the store, unless its file has another by now.
    private func removeSnapshot(_ snapshot: DirtySnapshot) {
        if dirtySnapshots.read(for: snapshot.url)?.text.sameBytes(as: snapshot.text) == true { dirtySnapshots.remove(for: snapshot.url) }
    }

    /// Drops an offered snapshot for good (explicit decision).
    func discardDirtySnapshot(_ snapshot: DirtySnapshot) {
        removeSnapshot(snapshot)
        files.offeredSnapshots.removeAll { $0.id == snapshot.id }
        captureNote = "Discarded the unsaved snapshot of \(snapshot.url.lastPathComponent)."
    }

    /// A save of `url` that wrote exactly a snapshot's text consumes it, and
    /// any save its running copy, unless more was typed while it was out.
    /// Every save comes here: its text is also kept as a version
    /// (VersionHistorySheet.swift).
    func snapshotSaved(url: URL, text: String) {
        noteVersion(url: url, text: text)
        if !documents.contains(where: { fileURL(of: $0.path) == url && project.isDirty($0.path) }) { dirtySnapshots.removeRunning(for: url) }
        guard let s = dirtySnapshots.read(for: url) else { return }
        if s.text.sameBytes(as: text) {
            dirtySnapshots.remove(for: url)
            files.offeredSnapshots.removeAll { $0.id == s.id }
        }
    }

    /// Modal offer of the stored snapshots for the open project: one alert per
    /// snapshot, Restore / Discard / Later. Never automatic.
    func restoreDirtySnapshotsInteractive() {
        let offered = files.offeredSnapshots
        guard !offered.isEmpty else { captureNote = "No unsaved snapshots for this project."; return }
        for s in offered {
            let alert = NSAlert()
            alert.messageText = "Restore unsaved text for \(s.url.lastPathComponent)?"
            alert.informativeText = s.summary + "\nRestoring puts the text back in the editor, unsaved. The file on disk changes only when you save."
            alert.addButton(withTitle: "Restore")
            alert.addButton(withTitle: "Discard Snapshot")
            alert.addButton(withTitle: "Later")
            switch alert.runModal() {
            case .alertFirstButtonReturn: restoreDirtySnapshot(s)
            case .alertSecondButtonReturn: discardDirtySnapshot(s)
            default: break
            }
        }
    }
}
