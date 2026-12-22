import Foundation
import ObjectiveC

/// Watches the open document's file with a `DispatchSource` so an external
/// change is noticed while the app stays frontmost (lane mac-document-files-2,
/// follow-up 2): `applicationDidBecomeActive` remains the fallback, this is
/// the live path. Events are coalesced (`debounce`) and delivered on the main
/// actor to `onChange`, which the shell binds to `refreshDiskStatus()` — the
/// same explicit-conflict path as before: nothing is ever reloaded or written
/// by an event, the status check decides (`unchanged` clears a stale conflict,
/// `modified`/`created` surface one, `deleted` is a notice).
///
/// A vnode source follows the *inode*: an atomic replace (rename over the
/// path, which is how every cooperative writer here saves) and a delete both
/// end the watched inode, so the watcher re-opens the path after each such
/// event and keeps going while the path exists; a missing file is retried on
/// the next `watch`/`rearm`. Editors that write in place (`.write`/`.extend`)
/// keep the inode and just fire.
///
/// A path that is missing when it is (re)armed -- deleted, or between the
/// two halves of a `git checkout`/`git stash` -- is waited for on its folder
/// (#2815): the folder's own vnode source fires when an entry comes or goes,
/// and once the path opens again the file is watched and the change
/// delivered. Before, the watch was simply dropped, and a document input
/// that came back (changed or not) went unnoticed until ⌘B.
@MainActor
final class DocumentWatcher {
    private(set) var url: URL?
    /// Raw vnode events seen (tests).
    private(set) var events = 0
    /// Coalesced deliveries to `onChange` (tests).
    private(set) var deliveries = 0
    var debounce: TimeInterval = 0.25
    var onChange: (@MainActor () -> Void)?
    private(set) var status = "not watching"

    /// The vnode source; cancelled by `stop` and by deinit (an uncancelled
    /// source keeps running, and keeps its file descriptor open, after its
    /// watcher is gone). nonisolated(unsafe): deinit is nonisolated; the
    /// watcher is released on main with its model.
    nonisolated(unsafe) private(set) var source: DispatchSourceFileSystemObject?
    /// The folder's source while the path is missing (#2815).
    nonisolated(unsafe) private(set) var folderSource: DispatchSourceFileSystemObject?

    /// Waiting on the folder for the missing path to come back.
    var isWaitingForTheFile: Bool { folderSource != nil }
    private var fd: Int32 = -1
    private var pending: DispatchWorkItem?

    var isWatching: Bool { source != nil }

    deinit { source?.cancel(); folderSource?.cancel() } // the cancel handlers close the fds

    /// Watches `url` (replacing any previous watch). False when the file
    /// cannot be opened (missing, unreadable); the watcher then waits for the
    /// next `watch`/`rearm` call — it never polls.
    @discardableResult
    func watch(_ url: URL) -> Bool {
        stop(keepURL: true)
        self.url = url
        return arm()
    }

    /// Re-opens the current URL after its inode went away (or `watch` failed).
    @discardableResult
    func rearm() -> Bool {
        guard url != nil else { return false }
        stop(keepURL: true)
        return arm()
    }

    private func arm() -> Bool {
        guard let url else { return false }
        let fd = open(url.path, O_EVTONLY)
        guard fd >= 0 else {
            status = "not watching \(url.lastPathComponent): \(String(cString: strerror(errno)))"
            FlashTeXLog.write("watch: " + status)
            if errno == ENOENT { waitOnFolder() }
            return false
        }
        stopFolder()
        self.fd = fd
        let source = DispatchSource.makeFileSystemObjectSource(fileDescriptor: fd, eventMask: [.write, .extend, .attrib, .delete, .rename, .revoke], queue: .main)
        // The handler holds the source weakly: a source retains its handler
        // until it is cancelled, so a strong capture made a cycle.
        source.setEventHandler { [weak self, weak source] in
            guard let source else { return }
            MainActor.assumeIsolated { self?.handle(source.data) }
        }
        source.setCancelHandler { close(fd) }
        self.source = source
        source.resume()
        status = "watching \(url.lastPathComponent)"
        return true
    }

    private func handle(_ flags: DispatchSource.FileSystemEvent) {
        events += 1
        let inodeGone = !flags.intersection([.delete, .rename, .revoke]).isEmpty
        if inodeGone {
            // Atomic replace or delete: the fd now names an orphaned inode.
            // Re-open the path (the new file, if any) before reporting, so a
            // change to the *replacement* is watched too.
            stop(keepURL: true)
            if !arm() { status = "file went away: \(url?.lastPathComponent ?? "-") (rearm when it returns)" }
        }
        deliverSoon()
    }

    /// The missing path's folder: re-arm when an entry of it changes and the
    /// path opens again (#2815). A missing folder too is not waited for.
    private func waitOnFolder() {
        guard folderSource == nil, let url else { return }
        let dfd = open(url.deletingLastPathComponent().path, O_EVTONLY)
        guard dfd >= 0 else { return }
        let s = DispatchSource.makeFileSystemObjectSource(fileDescriptor: dfd, eventMask: [.write, .link, .rename], queue: .main)
        s.setEventHandler { [weak self] in MainActor.assumeIsolated { self?.folderChanged() } }
        s.setCancelHandler { close(dfd) }
        folderSource = s
        s.resume()
    }

    private func folderChanged() {
        guard source == nil, let url else { stopFolder(); return }
        guard arm() else { return } // still missing (arm keeps the folder watch)
        events += 1
        FlashTeXLog.write("watch: \(url.lastPathComponent) is back")
        deliverSoon()
    }

    private func stopFolder() {
        folderSource?.cancel()
        folderSource = nil
    }

    private func deliverSoon() {
        pending?.cancel()
        let item = DispatchWorkItem { [weak self] in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.pending = nil
                self.deliveries += 1
                self.onChange?()
            }
        }
        pending = item
        DispatchQueue.main.asyncAfter(deadline: .now() + debounce, execute: item)
    }

    /// Stops watching; the URL is forgotten unless `keepURL`.
    func stop(keepURL: Bool = false) {
        pending?.cancel()
        pending = nil
        source?.cancel() // the cancel handler closes the fd
        source = nil
        stopFolder()
        fd = -1
        if !keepURL { url = nil; status = "not watching" }
    }
}

extension ShellModel {
    private static var watcherKey = 0
    /// Live file watcher for the open document (see `DocumentWatcher`).
    var documentWatcher: DocumentWatcher {
        if let existing = objc_getAssociatedObject(self, &Self.watcherKey) as? DocumentWatcher { return existing }
        let watcher = DocumentWatcher()
        watcher.onChange = { [weak self] in self?.watcherFired(retry: true) }
        // A check dropped while a save was in flight runs once the save's late
        // reply has settled (#831): by then nothing is outstanding to lose.
        files.onSaveSettledLate = { [weak self] in
            guard let self, pendingWatcherRecheck else { return }
            pendingWatcherRecheck = false
            watcherFired(retry: false)
        }
        objc_setAssociatedObject(self, &Self.watcherKey, watcher, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return watcher
    }

    /// A status check must not race a save whose reply is still outstanding:
    /// the file layer restarts a helper with an unanswered request, which would
    /// lose the late receipt the reconciliation waits for (the event is often
    /// that very save landing). Retry once after the helper wait; a reply that
    /// arrives meanwhile settles the state itself. If the reply is *still*
    /// outstanding at the retry, the event is not dropped (#831): the check is
    /// re-armed exactly once for when the late reply has been reconciled
    /// (`onSaveSettledLate`), so a genuine external change made while the save
    /// was in flight is seen without waiting for the next filesystem event.
    private func watcherFired(retry: Bool) {
        if files.helperBusy {
            // A background autosave (often the very write that fired this) or probe:
            // checked once it is applied, which runs the parked check.
            guard retry, !files.backgroundRequestsInFlight else { pendingWatcherRecheck = true; return }
            let wait = max(files.helperTimeout, 0.5)
            DispatchQueue.main.asyncAfter(deadline: .now() + wait) { [weak self] in
                MainActor.assumeIsolated { self?.watcherFired(retry: false) }
            }
            return
        }
        Task { @MainActor [weak self] in await self?.refreshDiskStatus() }
    }

    /// (Re)binds the watcher to `documentURL`; called after open, reload and
    /// save. Without a URL the watcher stops. Opt out with
    /// `FLASHTEX_NO_FILE_WATCH=1` (benches, automation that hammers the file).
    func watchOpenDocument() {
        if ProcessInfo.processInfo.environment["FLASHTEX_NO_FILE_WATCH"] == "1" { return }
        guard let documentURL else { documentWatcher.stop(); return }
        if documentWatcher.url != documentURL || !documentWatcher.isWatching { documentWatcher.watch(documentURL) }
    }
}
