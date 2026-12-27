import AppKit
import FlashTeXCollabCore
import FlashTeXCollabSession
import FlashTeXProtocol
import Foundation
import Observation

/// Live Share (preview): co-editing one project's sources with other Macs on
/// the LAN, or with another FlashTeX instance on this Mac (proposal
/// docs/design/live-collab/PROPOSAL.md, P1). Off unless Settings ▸ Live
/// Share turns it on (or `FLASHTEX_LIVE_SHARE=1`).
///
/// Hosting shares every text source under the project folder (the open
/// buffers as they are, the rest as on disk) and its figures (PDF, PNG,
/// JPEG, JBIG2, MetaPost; collab-v1 §7.7), host to guests only. Files the
/// host adds, renames or deletes meanwhile, in the app or outside it, reach
/// the guests (§7.8); a guest's own new files stay in its copy. A guest's
/// copy lives in its own folder under Application Support (per
/// `FLASHTEX_INSTANCE`), opened as a normal project, so each Mac compiles
/// the converged text and the figures locally (§5.2).
@MainActor
@Observable
final class LiveShareController {
    enum Phase: Equatable {
        case idle
        case hosting
        case connecting
        case awaitingApproval
        case joined
        case reconnecting(attempt: Int)
        case ended(String)
    }

    struct Approval: Identifiable, Equatable {
        let id = UUID()
        var name: String
        var deviceKind: String
    }

    /// Settings ▸ Live Share. Read where the menu and the sheet decide.
    static let enabledKey = "liveShareEnabled"
    static var enabled: Bool {
        if let enabledOverride { return enabledOverride }
        return ProcessInfo.processInfo.environment["FLASHTEX_LIVE_SHARE"] == "1" || UserDefaults.standard.bool(forKey: enabledKey)
    }
    /// Tests: the setting, without any defaults domain.
    static var enabledOverride: Bool?

    /// One variable, nil when empty. Read at every key typed (`sessionDirectory`);
    /// `ProcessInfo.environment` copies all of them first.
    private static func environment(_ name: String) -> String? {
        getenv(name).flatMap { $0.pointee == 0 ? nil : String(cString: $0) }
    }

    /// `FLASHTEX_INSTANCE`: a second app instance on this Mac keeps its
    /// session copies apart (and says who it is).
    static var instance: String? {
        guard let i = environment("FLASHTEX_INSTANCE") else { return nil }
        return String(i.prefix(32))
    }

    static var defaultDisplayName: String {
        let name = NSFullUserName().isEmpty ? Host.current().localizedName ?? "Me" : NSFullUserName()
        return instance.map { "\(name) (\($0))" } ?? name
    }

    /// Tests: listen on loopback only, never advertise, and keep guests'
    /// copies under this folder instead of Application Support.
    static var testLoopbackOnly = false
    static var sessionBaseOverride: URL?

    @ObservationIgnored weak var model: ShellModel?
    private(set) var phase: Phase = .idle { didSet { if phase != oldValue { FlashTeXLog.write("liveshare: phase \(phase)") } } }
    /// Changes only when someone joins, leaves or is renamed (never per caret
    /// move), so the status bar does not re-render per remote keystroke.
    private(set) var participants: [CollabSession.Participant] = []
    private(set) var invite: CollabInvite?
    var sheetShown = false
    var joinSheetShown = false
    private(set) var approvals: [Approval] = []
    private(set) var note: String? { didSet { if let note, note != oldValue { FlashTeXLog.write("liveshare: " + note) } } }
    private(set) var canEdit = true
    private(set) var projectName = ""
    /// Bumped when the editor's link may have changed (a session started,
    /// ended, or its project opened); the editor pane reads it.
    private(set) var generation = 0

    @ObservationIgnored private(set) var session: CollabSession?
    @ObservationIgnored private(set) var hub: CollabHub?
    @ObservationIgnored private(set) var guest: CollabGuest?
    @ObservationIgnored private var links: [FileID: LiveShareFileLink] = [:]
    /// The only files this side ever writes or binds, at the only paths it
    /// writes them to: on the host, what it shares, at the paths its own
    /// disk has (never a path from the CRDT; security review of #1540); on
    /// a guest, what its copy holds, at paths that passed `safeTarget`.
    @ObservationIgnored private(set) var allowed: [FileID: String] = [:]
    @ObservationIgnored private var defaultsObserver: NSObjectProtocol?
    @ObservationIgnored private var replies: [UUID: (CollabHub.Decision) -> Void] = [:]
    /// Where the session's files live: the hub's project folder, or the
    /// guest's copy.
    @ObservationIgnored private(set) var root: URL?
    @ObservationIgnored private var rootFD: Int32 = -1
    @ObservationIgnored private var opened = false
    @ObservationIgnored private var pendingWrites: Set<FileID> = []
    @ObservationIgnored private var reconcileTimer: Timer?
    @ObservationIgnored private var guestDisposition: ShellModel.DirtyDisposition = .none

    /// Figures (collab-v1 §7.7). On the host: "Sharing 12 figures."; on a
    /// guest: "Receiving figures: 3 of 12" while they arrive. Nil when
    /// there is nothing to say.
    private(set) var figureStatus: String?
    /// The host's figures that guests get, used by the document or not: the
    /// panel lists them, so a private PDF in the folder is seen.
    private(set) var figuresShared: [String] = []
    /// The host's figures left out by the caps (each with why), shown in
    /// the session panel.
    private(set) var figuresLeftOut: [String] = []
    /// The host's folder against what the session shares (§7.8).
    @ObservationIgnored private var sources = CollabSourceTracker()
    @ObservationIgnored private var sourceScanScheduled = false
    @ObservationIgnored private var sourceScanInFlight = false
    @ObservationIgnored private var sourceScanAgain = false
    @ObservationIgnored private var blobServer: CollabBlobServer?
    @ObservationIgnored private var blobWatcher: EngineV3ProjectWatcher?
    @ObservationIgnored private var blobScan = CollabBlobFiles.Scan()
    @ObservationIgnored private var figureGeneration = 0
    @ObservationIgnored private var figureScanScheduled = false
    @ObservationIgnored private var figureScanInFlight = false
    @ObservationIgnored private var figureScanAgain = false
    /// Batches of figures that reached a guest's copy (each compiled once).
    @ObservationIgnored private(set) var figureBatches = 0

    init(model: ShellModel?) {
        self.model = model
        // Turning Settings ▸ Live Share off ends any session and stops the listener.
        defaultsObserver = NotificationCenter.default.addObserver(forName: UserDefaults.didChangeNotification, object: nil,
                                                                  queue: .main) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self, self.isActive || self.guest != nil, !Self.enabled else { return }
                self.leave()
                self.note = "Live Share was turned off in Settings."
            }
        }
    }

    deinit {
        if let defaultsObserver { NotificationCenter.default.removeObserver(defaultsObserver) }
        if rootFD >= 0 { close(rootFD) }
    }

    /// Observed (the File menu and the status bar read them); they change
    /// only when a session starts or ends.
    private(set) var isActive = false
    private(set) var isHost = false
    var hubMembers: [CollabHub.MemberInfo] { hub?.memberList ?? [] }

    // MARK: Editor links

    /// The session file the editor shows at `path`, or nil (no session, or
    /// not a shared file).
    func link(for path: String) -> LiveShareFileLink? {
        let key = Self.foldedKey(path)
        guard let session, opened, let file = allowed.first(where: { Self.foldedKey($0.value) == key })?.key else { return nil }
        if let l = links[file] { return l }
        guard let b = session.binding(for: file) else { return nil }
        let l = LiveShareFileLink(binding: b, session: session)
        links[file] = l
        return l
    }

    // MARK: Hosting

    /// File ▸ Start Live Share Session…: share the open project and show the
    /// invitation. Opens the sheet again while already hosting.
    func startHosting() {
        guard let model else { return }
        if isActive { sheetShown = true; return }
        guard let entryURL = model.documentURL else {
            note = "Save the document first: Live Share shares a project folder."
            sheetShown = true
            return
        }
        let root = entryURL.deletingLastPathComponent().resolvingSymlinksInPath()
        beginProvenance()
        let session = CollabSession(role: .hub, replica: UInt64.random(in: 1...UInt64.max), name: Self.defaultDisplayName, colourIndex: 0)
        var shared = 0
        var allowed: [FileID: String] = [:]
        do {
            for (path, text) in Self.sharedSources(root: root, open: model.documents) {
                guard Self.safeTarget(root: root, path: path) != nil else { continue }
                allowed[try session.shareFile(path: path, text: text)] = path
                shared += 1
            }
        } catch {
            note = "Could not share the project: \(error)"
            sheetShown = true
            return
        }
        session.flush()
        let pins = CollabControl.SessionPins(main: model.project.entryPath, sourceDateEpoch: Int64(Date().timeIntervalSince1970),
                                             randomSeed: Int64.random(in: 0...Int64(Int32.max)), shellEscape: "off",
                                             externalTools: false, readConfinement: true)
        let hub: CollabHub
        do {
            hub = CollabHub(session: session, identity: try CollabIdentity(), projectName: root.lastPathComponent, pins: pins,
                            environmentDigest: Self.environmentDigest)
        } catch {
            note = "Could not create the session key: \(error)"
            sheetShown = true
            return
        }
        hub.approve = { [weak self] req, reply in self?.ask(req, reply) }
        hub.onEvent = { [weak self] e in self?.hubEvent(e) }
        do { try hub.start(loopbackOnly: Self.testLoopbackOnly, advertise: !Self.testLoopbackOnly) } catch {
            note = "Could not listen for collaborators: \(error)"
            sheetShown = true
            return
        }
        // The folder as it resolves now (a project opened through a link to
        // it is still shareable); the fd pins it from here on.
        let fd = open(root.resolvingSymlinksInPath().path, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
        guard fd >= 0 else {
            hub.stop()
            note = "Could not open the shared project folder: \(POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO))"
            sheetShown = true
            return
        }
        rootFD = fd
        self.hub = hub
        self.root = root
        self.allowed = allowed
        projectName = root.lastPathComponent
        attach(session)
        opened = true
        isHost = true
        phase = .hosting
        note = "Sharing \(shared) source file\(shared == 1 ? "" : "s") from \(root.lastPathComponent)."
        sheetShown = true
        sources = CollabSourceTracker(allowed)
        startSharingFigures(hub: hub, root: root)
        scheduleSourceScan(after: 0)
        model.liveShareRebind()
    }

    // MARK: The project's files (host)

    /// Looks at the shared folder's text sources (off the main thread) and
    /// makes the session follow: files added, renamed, deleted, or changed
    /// on disk while no editor has them open (`git pull`, a script).
    private func scheduleSourceScan(after delay: TimeInterval = 0.1) {
        guard isHost, rootFD >= 0 else { return }
        if sourceScanInFlight { sourceScanAgain = true; return }
        guard !sourceScanScheduled else { return }
        sourceScanScheduled = true
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
            MainActor.assumeIsolated { self?.runSourceScan() }
        }
    }

    private func runSourceScan() {
        sourceScanScheduled = false
        guard isHost, rootFD >= 0 else { return }
        let fd = openat(rootFD, ".", O_RDONLY | O_DIRECTORY | O_CLOEXEC)
        guard fd >= 0 else { return }
        sourceScanInFlight = true
        let generation = figureGeneration
        let previous = sources.identities, known = sources.paths
        DispatchQueue.global(qos: .utility).async { [weak self] in
            let scan = CollabSources.scan(rootFD: fd, known: known, previous: previous)
            close(fd)
            DispatchQueue.main.async {
                MainActor.assumeIsolated { self?.applySourceScan(scan, generation: generation) }
            }
        }
    }

    /// Shared files whose text on disk is the app's business: open in a tab,
    /// or about to be written.
    private var busyFiles: Set<FileID> {
        let open = Set((model?.documents ?? []).map { Self.foldedKey($0.path) })
        return Set(allowed.filter { open.contains(Self.foldedKey($0.value)) }.keys).union(pendingWrites)
    }

    private func applySourceScan(_ scan: CollabSources.Scan, generation: Int) {
        guard generation == figureGeneration, isHost, let session, rootFD >= 0 else { return }
        sourceScanInFlight = false
        defer {
            if sourceScanAgain {
                sourceScanAgain = false
                scheduleSourceScan()
            }
        }
        // Written since it was read (this app writes them too): look again.
        guard scan.files.allSatisfy({ $0.text == nil || CollabSources.identity(rootFD: rootFD, path: $0.path) == $0.identity }) else {
            sourceScanAgain = true
            return
        }
        var said: [String] = []
        var filesChanged = false
        for change in sources.follow(scan, open: busyFiles, now: ProcessInfo.processInfo.systemUptime, text: { session.text(of: $0) }) {
            do {
                switch change {
                case let .renamed(file, to):
                    let from = allowed[file] ?? ""
                    try session.renameFile(file, to: to)
                    allowed[file] = to
                    said.append("\(from) is now \(to)")
                case let .removed(file):
                    try session.removeFile(file)
                    if let path = allowed.removeValue(forKey: file) { said.append("\(path) was deleted") }
                    links.removeValue(forKey: file)?.binding.attach(nil)
                case let .edited(file, text):
                    session.adopt(text, in: file)
                    if let path = allowed[file] { FlashTeXLog.write("liveshare: \(path) changed on disk; shared") }
                    continue
                case let .added(path, text), let .restored(_, path, text):
                    let bytes = allowed.keys.reduce(text.utf8.count) { $0 + (session.text(of: $1)?.utf8.count ?? 0) }
                    guard allowed.count < Self.maxSharedFiles, bytes <= Self.maxSharedBytes else {
                        if sources.leaveOut(path) { said.append("\(path) is not shared (the session has as much as it can)") }
                        continue
                    }
                    let file: FileID
                    if case let .restored(old, _, _) = change {
                        try session.restoreFile(old, path: path, text: text)
                        file = old
                    } else {
                        file = try session.shareFile(path: path, text: text)
                    }
                    allowed[file] = path
                    sources.shared(file, path: path, identity: scan.files.first { $0.path == path }?.identity)
                    said.append("\(path) was added")
                }
                filesChanged = true
            } catch {
                if case let .added(path, _) = change, sources.leaveOut(path) { said.append("\(path) could not be shared") }
                FlashTeXLog.write("liveshare: could not follow a change on disk: \(error)")
            }
        }
        session.flush()
        if !said.isEmpty { note = Self.summary(said) }
        if filesChanged { model?.liveShareRebind() }
    }

    /// "a.tex was added, b.tex is now c.tex and 3 more changes."
    private static func summary(_ said: [String]) -> String {
        let shown = said.prefix(3).joined(separator: ", ")
        let more = said.count - 3
        return "Shared files: " + shown + (more > 0 ? " and \(more) more change\(more == 1 ? "" : "s")." : ".")
    }

    /// The app renamed a file of the project: the session follows at once,
    /// so that nothing is written at the old name and the tab stays shared.
    func hostRenamed(_ path: String, to newPath: String) {
        guard isHost, let session else { return }
        if let model { hub?.pins.main = model.project.entryPath }
        defer { scheduleSourceScan() }
        guard CollabSources.safeParts(newPath) != nil, let file = allowed.first(where: { $0.value == path })?.key else { return }
        do {
            // A scan may have taken the new name for another file.
            if let twin = allowed.first(where: { $0.value == newPath && $0.key != file })?.key {
                try session.removeFile(twin)
                allowed[twin] = nil
                sources.forget(twin)
                links.removeValue(forKey: twin)?.binding.attach(nil)
            }
            try session.renameFile(file, to: newPath)
            allowed[file] = newPath
            sources.renamed(file, to: newPath)
        } catch { FlashTeXLog.write("liveshare: could not rename \(path): \(error)") }
    }

    /// Why a guest may not rename, move or delete `path`: the session's
    /// files are the host's. Nil when it may.
    func changeRefusal(for path: String) -> String? {
        guard isActive, !isHost, allowed.values.contains(path) else { return nil }
        return "it is shared in a Live Share session; only the host can rename, move or delete it"
    }

    // MARK: Figures (host)

    /// Serves the project's figures (collab-v1 §7.7): found by a scan of the
    /// folder (off the main thread), announced as blob entries of the file
    /// map, served by SHA-256 to joined participants, and scanned again
    /// when the folder's files change (the project watcher, writes in place
    /// included) or a file changes under a transfer.
    private func startSharingFigures(hub: CollabHub, root: URL) {
        let server = CollabBlobServer { [weak self] e, offset, length in
            // Re-checked at every read: a regular file inside the project,
            // no link on its path, still the file that was hashed.
            guard let self, self.isHost, self.rootFD >= 0 else { return .changed }
            return CollabBlobFiles.read(rootFD: self.rootFD, path: e.path, offset: offset, length: length, expect: e.identity)
        }
        server.onStale = { [weak self] in self?.scheduleFigureScan() }
        hub.blobServer = server
        blobServer = server
        blobWatcher = EngineV3ProjectWatcher(root: root, latency: 0.3, flags: EngineV3ProjectWatcher.contentFlags) { [weak self] paths in
            MainActor.assumeIsolated { self?.projectFilesChanged(paths) }
        }
        scheduleFigureScan(after: 0)
    }

    /// Files changed in the shared folder: a figure or a text source, or a
    /// folder (no extension), means a look at those.
    private func projectFilesChanged(_ paths: [String]) {
        let kinds = Set(paths.map(CollabBlobs.pathExtension))
        if kinds.contains(where: { $0.isEmpty || CollabBlobs.mediaTypes[$0] != nil }) { scheduleFigureScan() }
        if kinds.contains(where: { $0.isEmpty || CollabSources.extensions.contains($0) }) { scheduleSourceScan() }
    }

    /// Scans the host's folder for figures now (the watcher does it on its
    /// own; tests and a manual refresh call this).
    func rescanFigures() { scheduleFigureScan(after: 0) }

    /// One scan at a time; changes during one make another after it.
    private func scheduleFigureScan(after delay: TimeInterval = 0.3) {
        guard isHost, rootFD >= 0 else { return }
        if figureScanInFlight { figureScanAgain = true; return }
        guard !figureScanScheduled else { return }
        figureScanScheduled = true
        DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in
            MainActor.assumeIsolated { self?.runFigureScan() }
        }
    }

    private func runFigureScan() {
        figureScanScheduled = false
        guard isHost, rootFD >= 0, let model else { return }
        // Its own descriptor of the folder: the walk outlives nothing it uses.
        let fd = openat(rootFD, ".", O_RDONLY | O_DIRECTORY | O_CLOEXEC)
        guard fd >= 0 else { return }
        figureScanInFlight = true
        let generation = figureGeneration
        let main = model.project.entryPath
        let reserved = Set(allowed.values.map(Self.foldedKey))
        let previous = Dictionary(blobScan.files.map { ($0.path, $0) }, uniquingKeysWith: { a, _ in a })
        DispatchQueue.global(qos: .utility).async { [weak self] in
            let scan = CollabBlobFiles.scan(rootFD: fd, main: main, jobName: nil, reserved: reserved, previous: previous,
                                            hash: CollabGuest.sha256)
            close(fd)
            DispatchQueue.main.async {
                MainActor.assumeIsolated { self?.applyFigureScan(scan, generation: generation) }
            }
        }
    }

    private func applyFigureScan(_ scan: CollabBlobFiles.Scan, generation: Int) {
        figureScanInFlight = false
        guard generation == figureGeneration, isHost, let session, let server = blobServer else { return }
        blobScan = scan
        let refused = (try? session.publishBlobs(scan.files.map {
            ($0.path, BlobRef(sha256: $0.sha256, bytes: UInt64($0.bytes), mediaType: $0.mediaType))
        })) ?? scan.files.map(\.path)
        let served = scan.files.filter { !refused.contains($0.path) }
        server.publish(served.map { .init(path: $0.path, sha256: $0.sha256, bytes: $0.bytes, identity: $0.identity) })
        var leftOut = scan.leftOut.map(\.description) + refused.map { "\($0) (over the session's file limit)" }
        if scan.truncated { leftOut.append("Figures deeper in the folder (it is too large to search whole)") }
        if leftOut != figuresLeftOut {
            figuresLeftOut = leftOut
            if !leftOut.isEmpty { FlashTeXLog.write("liveshare: figures not shared: \(leftOut.joined(separator: "; "))") }
        }
        let shared = served.map(\.path)
        if shared != figuresShared { figuresShared = shared }
        let status = served.isEmpty ? nil : "Sharing \(served.count) figure\(served.count == 1 ? "" : "s")."
        if status != figureStatus { figureStatus = status }
        if figureScanAgain {
            figureScanAgain = false
            scheduleFigureScan()
        }
    }

    // MARK: Figures (guest)

    /// Takes the host's figures into the copy once it is open: written
    /// link-free (`CollabBlobFiles.write`) with the received mark, only at
    /// paths the fetcher accepted (the P1 rules, an image extension, no
    /// twin of a text source); the preview compiles once per batch.
    private func startTakingFigures() {
        guard let guest, !isHost, rootFD >= 0 else { return }
        guest.storeBlob = { [weak self] path, data in self?.storeFigure(path, data) ?? false }
        guest.removeBlob = { [weak self] path in self?.removeFigure(path) }
        guest.onBlobsChanged = { [weak self] in self?.refreshFigureStatus() }
        guest.onBlobBatch = { [weak self] in
            self?.figureBatches += 1
            self?.scheduleRemoteCompile()
        }
        guest.enableBlobs(reserved: Set(allowed.values.map(Self.foldedKey)))
    }

    private func storeFigure(_ path: String, _ data: [UInt8]) -> Bool {
        guard !isHost, opened, rootFD >= 0 else { return false }
        let mark = receivedMark
        do {
            return try CollabBlobFiles.write(data, rootFD: rootFD, path: path) { fd in
                fsetxattr(fd, EngineV3Trust.quarantineAttribute, mark, mark.utf8.count, 0, 0) == 0
            }
        } catch {
            FlashTeXLog.write("liveshare: could not write the figure \(path): \(error)")
            return false
        }
    }

    private func removeFigure(_ path: String) {
        guard !isHost, opened, rootFD >= 0 else { return }
        CollabBlobFiles.remove(rootFD: rootFD, path: path)
    }

    private func refreshFigureStatus() {
        guard let blobs = guest?.blobs else { return }
        let p = blobs.progress
        var parts: [String] = []
        if p.total > 0 { parts.append("Receiving figures: \(p.done) of \(p.total)") }
        let missing = blobs.failedPaths.count + blobs.refused.count
        if missing > 0 { parts.append("\(missing) figure\(missing == 1 ? "" : "s") could not be received") }
        let status = parts.isEmpty ? nil : parts.joined(separator: ". ")
        if status != figureStatus { figureStatus = status }
    }

    /// A fresh single-use invitation (each joiner needs their own).
    func newInvite() {
        guard let hub, hub.port != nil else { return }
        invite = hub.makeInvite(addresses: Self.localAddresses(), hostName: CollabGuest.localHostName)
    }

    private func hubEvent(_ e: CollabHub.Event) {
        switch e {
        case .ready:
            if invite == nil { newInvite() }
            if let invite, let model { LiveShareAutomation.hostReady(invite, model: model) }
        case let .failed(why):
            note = "The session listener failed: \(why)"
        case let .joined(_, name):
            note = "\(name) joined."
            if let app = NSApp {
                NSAccessibility.post(element: app, notification: .announcementRequested,
                                     userInfo: [.announcement: "\(name) joined Live Share", .priority: NSAccessibilityPriorityLevel.medium.rawValue])
            }
        case let .left(id, _):
            let name = hub?.memberList.first { $0.id == id }?.name ?? "A collaborator"
            note = "\(name) disconnected."
        case let .forgedDropped(id, n), let .fileOpsDropped(id, n):
            let name = hub?.memberList.first { $0.id == id }?.name ?? "A collaborator"
            FlashTeXLog.write("liveshare: dropped \(n) operation(s) from \(name) that it may not make")
        case let .blobRefused(id, reason):
            // A guest asked for a figure the host does not serve (a stale
            // request, or a hostile one): logged, the session goes on.
            FlashTeXLog.write("liveshare: figure request from participant \(id) refused: \(reason)")
            return
        case .reconnected, .refused:
            break
        }
        refreshParticipants()
    }

    private func ask(_ req: CollabHub.JoinRequest, _ reply: @escaping (CollabHub.Decision) -> Void) {
        if LiveShareAutomation.autoApprove { // debug builds only (LiveShareAutomation.swift)
            reply(.allowEdit)
            newInvite()
            return
        }
        let a = Approval(name: req.displayName, deviceKind: req.deviceKind)
        replies[a.id] = reply
        approvals.append(a)
        sheetShown = true
        NSApp?.requestUserAttention(.informationalRequest)
    }

    func answer(_ a: Approval, _ d: CollabHub.Decision) {
        approvals.removeAll { $0.id == a.id }
        replies.removeValue(forKey: a.id)?(d)
        if d != .deny { newInvite() } // the one just used is spent
    }

    func remove(_ participant: UInt64) {
        hub?.remove(participant)
        refreshParticipants()
    }

    // MARK: Joining

    /// File ▸ Join Live Share Session…
    func presentJoin() {
        if isActive { sheetShown = true; return }
        note = nil
        if case .ended = phase { phase = .idle }
        joinSheetShown = true
    }

    /// Joins with a pasted invitation. Unsaved work in the current project
    /// is saved, discarded or kept per the user's answer before the session
    /// opens its own copy.
    func join(link: String, name: String, disposition: ShellModel.DirtyDisposition? = nil) {
        let invite: CollabInvite
        do { invite = try CollabInvite(link: link) } catch {
            note = "\(error)"
            return
        }
        if let disposition {
            guestDisposition = disposition
        } else if let model, model.hasUnsavedDocuments {
            let alert = NSAlert()
            alert.messageText = "Save changes to \(model.unsavedDocumentsDescription) before joining?"
            alert.informativeText = "Joining opens the shared project in this window."
            alert.addButton(withTitle: "Save")
            alert.addButton(withTitle: "Discard")
            alert.addButton(withTitle: "Cancel")
            switch alert.runModal() {
            case .alertFirstButtonReturn: guestDisposition = .saveFirst
            case .alertSecondButtonReturn: guestDisposition = .discard
            default: return
            }
        } else {
            guestDisposition = .none
        }
        beginProvenance()
        let g = CollabGuest(invite: invite, displayName: name.isEmpty ? Self.defaultDisplayName : String(name.prefix(64)))
        g.onStateChange = { [weak self] s in self?.guestState(s) }
        g.onJoined = { [weak self] session, ack in self?.joined(session, ack, invite: invite) }
        guest = g
        projectName = invite.projectName
        phase = .connecting
        note = nil
        g.connect()
    }

    private func guestState(_ s: CollabGuest.State) {
        switch s {
        case .connecting: phase = .connecting
        case .awaitingApproval: phase = .awaitingApproval
        case .joined:
            phase = .joined
            joinSheetShown = false
        case let .reconnecting(n):
            phase = .reconnecting(attempt: n)
            note = "Offline. Your edits will merge when the host is back."
        case let .ended(why):
            phase = .ended(why)
            note = why
            teardown(keepPhase: true)
        }
    }

    private func joined(_ session: CollabSession, _ ack: CollabControl.JoinAck, invite: CollabInvite) {
        let dir = Self.sessionDirectory(invite.sessionID)
        root = dir
        canEdit = session.canEdit
        attach(session)
        // The project opens once the main file's text has arrived (the sync
        // that follows join_ack).
        mainPath = ack.pins.main
        openGuestProjectIfReady()
    }

    @ObservationIgnored private var mainPath: String?
    @ObservationIgnored private var mainFile: FileID?

    private func openGuestProjectIfReady() {
        guard !opened, let session, let root, let main = mainPath, let file = session.file(atPath: main),
              session.text(of: file) != nil, let model else {
            FlashTeXLog.write("liveshare: guest project not ready (opened \(opened), main \(mainPath ?? "nil"), files \(session?.textFiles.map(\.path) ?? []))")
            return
        }
        FlashTeXLog.write("liveshare: opening the shared copy in \(root.path)")
        do {
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
            // The copy is the host's text: marked as received (`markReceived`).
            Self.markReceived(root, value: receivedMark)
            if rootFD < 0 {
                rootFD = open(root.resolvingSymlinksInPath().path, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
                guard rootFD >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
            }
            // The files present now, each at a safe path that collides with
            // no other (a hostile host cannot name dotfiles, links or case
            // twins); `followHostFiles` holds later ones to the same rules.
            var keys = Set<String>()
            var allowed: [FileID: String] = [:]
            // The main file first, so it wins a case collision.
            let files = session.textFiles.sorted { a, _ in a.path == main }
            var bytes = 0
            for (f, path) in files where Self.safeTarget(root: root, path: path) != nil
                && keys.insert(Self.foldedKey(path)).inserted {
                let n = session.text(of: f)?.utf8.count ?? 0
                guard allowed.count < Self.maxGuestFiles, bytes + n <= Self.maxSharedBytes else { break }
                allowed[f] = path
                bytes += n
            }
            guard allowed.values.contains(main) else {
                note = "The shared project's main file \(main) cannot be written safely."
                return
            }
            self.allowed = allowed
            mainFile = session.file(atPath: main)
            for (f, path) in allowed { try write(f, path: path, session: session, root: root) }
        } catch {
            note = "Could not write the shared files: \(error.localizedDescription)"
            return
        }
        let outcome = model.openTex(at: root.appendingPathComponent(main), dirty: guestDisposition)
        guard outcome == .opened else {
            note = "Could not open the shared project (\(outcome)); its files are in \(root.path)."
            return
        }
        opened = true
        model.liveShareRebind()
        startTakingFigures()
        LiveShareAutomation.guestOpened(model: model)
    }

    // MARK: The project's files (guest)

    /// The host added, renamed or deleted files: the copy follows, by the
    /// rules it was opened with. The main file is never deleted, and only
    /// renamed within its folder.
    private func followHostFiles() {
        guard !isHost, opened, rootFD >= 0, let session, let model, let root else { return }
        let live = session.textFiles
        let paths = Dictionary(live.map { ($0.file, $0.path) }, uniquingKeysWith: { a, _ in a })
        func folder(_ p: String) -> String { (p as NSString).deletingLastPathComponent }
        var said: [String] = []
        var gone: [(FileID, String)] = []
        var renames: [(file: FileID, from: String, to: String)] = []
        var keys = Set(allowed.filter { paths[$0.key] == $0.value }.map { Self.foldedKey($0.value) })
        // The main file first: no other takes its name, nor one that differs
        // in case alone.
        for (file, path) in allowed.sorted(by: { a, b in b.key != mainFile && (a.key == mainFile || a.value < b.value) }) where paths[file] != path {
            if let to = paths[file], Self.safeTarget(root: root, path: to) != nil, file != mainFile || folder(to) == folder(path),
               keys.insert(Self.foldedKey(to)).inserted {
                renames.append((file, path, to))
            } else if file != mainFile {
                gone.append((file, path))
            } else {
                keys.insert(Self.foldedKey(path))
            }
        }
        let before = Set(allowed.values.map(Self.foldedKey))
        for (file, path) in gone {
            allowed[file] = nil
            links.removeValue(forKey: file)?.binding.attach(nil)
            said.append("the host deleted \(path)")
        }
        for r in renames {
            allowed[r.file] = r.to
            said.append("the host renamed \(r.from) to \(r.to)")
        }
        // A name the guest gave a file of its own is freed first.
        for r in renames where !before.contains(Self.foldedKey(r.to)) { setAside(r.to) }
        for (_, path) in gone { drop(path) }
        let moved = CollabSources.rename(rootFD: rootFD, renames.map { ($0.from, $0.to) })
        for (i, r) in renames.enumerated() where !moved.contains(i) {
            // Its text is the session's: written anew, the old name goes.
            scheduleWrite(r.file)
            if !isShared(r.from) { CollabSources.remove(rootFD: rootFD, path: r.from) }
        }
        // The tabs go with their files; two that swap names pass each other.
        let tabs = renames.enumerated().filter { $0.element.file != mainFile && model.project.isOpen($0.element.from) }
        let swap = tabs.contains { t in tabs.contains { $0.element.from == t.element.to } }
        func passing(_ i: Int) -> String { ".renaming-\(i)" }
        if swap { for (i, r) in tabs { model.project.followRename(r.from, to: passing(i)) } }
        for (i, r) in tabs {
            let from = swap ? passing(i) : r.from
            model.project.followRename(from, to: r.to)
        }
        if let r = renames.first(where: { $0.file == mainFile }) { model.openDocumentRenamed(to: root.appendingPathComponent(r.to)) }
        var bytes = allowed.keys.reduce(0) { $0 + (session.text(of: $1)?.utf8.count ?? 0) }
        for (file, path) in live where allowed[file] == nil && !gone.contains(where: { $0.0 == file }) {
            let n = session.text(of: file)?.utf8.count ?? 0
            guard Self.safeTarget(root: root, path: path) != nil, !keys.contains(Self.foldedKey(path)),
                  allowed.count < Self.maxGuestFiles, bytes + n <= Self.maxSharedBytes else { continue }
            setAside(path)
            allowed[file] = path
            do { try write(file, path: path, session: session, root: root) } catch {
                allowed[file] = nil
                FlashTeXLog.write("liveshare: could not write \(path): \(error)")
                continue
            }
            keys.insert(Self.foldedKey(path))
            bytes += n
            said.append("the host added \(path)")
        }
        guard !said.isEmpty else { return }
        guest?.reserveBlobNames(Set(allowed.values.map(Self.foldedKey)))
        note = Self.summary(said)
        model.liveShareRebind()
        scheduleRemoteCompile()
    }

    /// Whether `path` is a shared file's name, as a disk that ignores case
    /// compares names.
    private func isShared(_ path: String) -> Bool { allowed.values.contains { Self.foldedKey($0) == Self.foldedKey(path) } }

    /// The tab that `link(for:)` would bind to the shared file `path`.
    private func tab(at path: String) -> String? {
        model?.documents.first { Self.foldedKey($0.path) == Self.foldedKey(path) }?.path
    }

    /// A file that is no longer shared leaves the copy, its tab first (what
    /// it held unsaved is kept as any discarded buffer is). When another
    /// shared file takes the name, the tab gives it up at once: bound to
    /// that file, its text would count as an edit of it.
    private func drop(_ path: String) {
        guard let model, var tab = tab(at: path) else {
            CollabSources.remove(rootFD: rootFD, path: path)
            return
        }
        if isShared(path) {
            let other = Self.sibling(path, "deleted")
            model.project.followRename(tab, to: other)
            tab = other
            CollabSources.remove(rootFD: rootFD, path: path)
        }
        Task { @MainActor [weak self] in
            _ = await model.project.detachDocument(tab, discardingEdits: true)
            guard let self, self.rootFD >= 0, self.tab(at: path) == nil, !self.isShared(path) else { return }
            CollabSources.remove(rootFD: self.rootFD, path: path)
        }
    }

    /// A file of the guest's own stands where one of the host's comes: it
    /// is kept beside it, as "notes (my copy).tex", its tab too.
    private func setAside(_ path: String) {
        guard let model else { return }
        let onDisk = CollabSources.identity(rootFD: rootFD, path: path) != nil, tab = tab(at: path)
        guard onDisk || tab != nil else { return }
        for n in 1...20 {
            let other = Self.sibling(path, n == 1 ? "my copy" : "my copy \(n)")
            guard self.tab(at: other) == nil, CollabSources.identity(rootFD: rootFD, path: other) == nil,
                  !onDisk || CollabSources.rename(rootFD: rootFD, [(path, other)]).contains(0) else { continue }
            if let tab { model.project.followRename(tab, to: other) }
            FlashTeXLog.write("liveshare: kept the guest's own \(path) as \(other)")
            return
        }
    }

    /// "a/notes.tex" → "a/notes (tag).tex".
    private static func sibling(_ path: String, _ tag: String) -> String {
        "\((path as NSString).deletingPathExtension) (\(tag)).\((path as NSString).pathExtension)"
    }

    // MARK: Leaving

    /// File ▸ Leave (or End) Live Share Session.
    func leave() {
        if let hub {
            hub.stop()
            note = "Session ended."
        } else if let guest {
            guest.leave()
            note = "You left the session. The shared files stay in \(root?.path ?? "the session folder")."
        }
        teardown(keepPhase: false)
    }

    private func teardown(keepPhase: Bool) {
        if !isHost, opened, let root {
            // An editor save replaces a file without its extended
            // attributes: what the copy holds at the end is marked again.
            Self.markReceived(root, value: receivedMark)
            for path in allowed.values {
                if let url = Self.safeTarget(root: root, path: path) { Self.markReceived(url, value: receivedMark) }
            }
        }
        for l in links.values { l.binding.attach(nil) }
        links = [:]
        session?.stopTimers()
        session = nil
        allowed = [:]
        if rootFD >= 0 { close(rootFD); rootFD = -1 }
        isActive = false
        isHost = false
        hub = nil
        guest = nil
        opened = false
        invite = nil
        approvals = []
        for r in replies.values { r(.deny) }
        replies = [:]
        participants = []
        reconcileTimer?.invalidate()
        reconcileTimer = nil
        sources = CollabSourceTracker()
        sourceScanScheduled = false
        sourceScanInFlight = false
        sourceScanAgain = false
        mainFile = nil
        blobWatcher?.stop()
        blobWatcher = nil
        blobServer = nil
        blobScan = .init()
        figureGeneration &+= 1
        figureScanScheduled = false
        figureScanInFlight = false
        figureScanAgain = false
        figureStatus = nil
        figuresShared = []
        figuresLeftOut = []
        if !keepPhase { phase = .idle }
        canEdit = true
        model?.liveShareRebind()
    }

    // MARK: Session wiring

    private func attach(_ session: CollabSession) {
        self.session = session
        isActive = true
        session.onRemoteText = { [weak self] f in self?.remoteText(f) }
        session.onRemoteChange = { [weak self] f in
            // The host marks every file a guest's text reached (open or not).
            guard let self, self.isHost, let root = self.root, let path = self.allowed[f],
                  let url = Self.safeTarget(root: root, path: path) else { return }
            if FileManager.default.fileExists(atPath: url.path) { self.markGuestEdited(url) }
        }
        session.onFilesChanged = { [weak self] in
            guard let self else { return }
            if self.opened { self.followHostFiles() } else { self.openGuestProjectIfReady() }
        }
        session.onPresenceChanged = { [weak self] in
            guard let self else { return }
            self.refreshParticipants()
            NotificationCenter.default.post(name: .liveSharePresenceChanged, object: self.session)
        }
        refreshParticipants()
        let t = Timer(timeInterval: 1, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.reconcile() } }
        RunLoop.main.add(t, forMode: .common)
        reconcileTimer = t
    }

    private func refreshParticipants() {
        guard let session else { if !participants.isEmpty { participants = [] }; return }
        var list = session.participants
        if let hub {
            // The hub knows who is connected even before their first presence.
            for m in hub.memberList where m.connected && !list.contains(where: { $0.id == m.id }) {
                list.append(.init(id: m.id, name: m.name, colourIndex: m.colourIndex, isLocal: false))
            }
        }
        if list != participants { participants = list }
    }

    /// Remote text for a file no editor shows: the open buffer follows (and
    /// autosaves), or the file on disk does.
    private func remoteText(_ file: FileID) {
        // Before the guest's copy is open, the window still shows its old
        // project: nothing of it may be touched (the copy is written whole
        // when it opens).
        guard opened, let model, let session, let path = allowed[file], let text = session.text(of: file) else { return }
        if let i = model.documents.firstIndex(where: { $0.path == path }) {
            guard model.documents[i].text != text else { return }
            model.documents[i].text = text
            model.scheduleAutosave()
            scheduleRemoteCompile()
        } else {
            scheduleWrite(file)
        }
    }

    private func scheduleWrite(_ file: FileID) {
        guard pendingWrites.insert(file).inserted else { return }
        // Once per run-loop turn: a burst of remote keystrokes is one write,
        // and it lands before any user action could open the file.
        DispatchQueue.main.async { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.pendingWrites.remove(file) != nil, let session = self.session, let root = self.root,
                      let path = self.allowed[file] else { return }
                try? self.write(file, path: path, session: session, root: root)
                self.scheduleRemoteCompile()
            }
        }
    }

    private func write(_ file: FileID, path: String, session: CollabSession, root: URL) throws {
        guard allowed[file] == path, let text = session.text(of: file) else { return }
        // On the host a file that is gone was renamed or deleted a moment
        // ago: writing would bring the old name back.
        if isHost, CollabSources.identity(rootFD: rootFD, path: path) == nil {
            scheduleSourceScan()
            return
        }
        // Only to skip an unchanged file; the write itself is confined.
        if let url = Self.safeTarget(root: root, path: path),
           let existing = (try? Data(contentsOf: url)).flatMap(String.init(exactUTF8:)), existing == text { return }
        guard rootFD >= 0,
              let url = try Self.writeConfined(Data(text.utf8), root: root, path: path, rootFD: rootFD,
                                               quarantine: isHost ? nil : receivedMark) else { return }
        if isHost { markGuestEdited(url) }
    }

    /// Writes `data` at `path` under `root`, or returns nil when `path` may
    /// not be written there (`safeParts`, a link or a non-folder on the
    /// way, a link or a non-file at the target). The check and the write
    /// are one walk, so nothing can redirect the write after its check:
    /// each folder is opened relative to the one before with
    /// `O_NOFOLLOW | O_DIRECTORY` (made with `mkdirat` when missing), and
    /// the file is written to a new temporary name in the last open folder
    /// (`O_CREAT | O_EXCL | O_NOFOLLOW`) and renamed over the target with
    /// `renameat` on that same folder. A folder swapped for a link once it
    /// is open no longer matters: the write goes where the check was made.
    /// The target's mode, ACL and extended attributes are kept.
    /// `quarantine`: a `com.apple.quarantine` value the written file
    /// carries (a guest's received text, `markReceived`).
    /// `afterCheck` runs between the walk and the write (tests).
    @discardableResult
    static func writeConfined(_ data: Data, root: URL, path: String, rootFD: Int32? = nil, quarantine: String? = nil,
                              afterCheck: (() -> Void)? = nil) throws -> URL? {
        guard let parts = safeParts(path), let name = parts.last else { return nil }
        func failure() -> POSIXError { POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
        var dir = rootFD.map { fcntl($0, F_DUPFD_CLOEXEC, 0) } ?? open(root.resolvingSymlinksInPath().path, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
        guard dir >= 0 else { throw failure() }
        defer { close(dir) }
        for part in parts.dropLast() {
            var next = openat(dir, part, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
            if next < 0, errno == ENOENT {
                guard mkdirat(dir, part, 0o755) == 0 || errno == EEXIST else { throw failure() }
                next = openat(dir, part, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
            }
            // ELOOP (a link) or ENOTDIR (a file): refused, as safeTarget does.
            guard next >= 0 else { return nil }
            close(dir)
            dir = next
        }
        var entry = stat()
        let found = fstatat(dir, name, &entry, AT_SYMLINK_NOFOLLOW) == 0
        if !found && errno != ENOENT {
            throw failure()
        }
        afterCheck?()
        // Open before choosing the temporary file's mode: the target may have
        // appeared or changed since the path check.
        let old = openat(dir, name, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC)
        defer { if old >= 0 { close(old) } }
        var st = stat()
        if old >= 0 {
            guard fstat(old, &st) == 0 else { throw failure() }
            guard st.st_mode & S_IFMT == S_IFREG else { return nil }
        } else if found && entry.st_mode & S_IFMT != S_IFREG {
            return nil
        }
        let temp = ".\(name).liveshare-\(UUID().uuidString)"
        let fd = openat(dir, temp, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, old >= 0 ? 0o600 : 0o644)
        guard fd >= 0 else { throw failure() }
        var renamed = false
        defer { if !renamed { unlinkat(dir, temp, 0) } }
        let h = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        try h.write(contentsOf: data)
        // Keep what the file carried; never block on a FIFO swapped in.
        if old >= 0 {
            _ = fcopyfile(old, fd, nil, copyfile_flags_t(COPYFILE_ACL | COPYFILE_XATTR))
            guard fchmod(fd, st.st_mode & 0o7777) == 0 else { throw failure() }
        }
        if let quarantine {
            guard fsetxattr(fd, EngineV3Trust.quarantineAttribute, quarantine, quarantine.utf8.count, 0, 0) == 0 else {
                throw failure()
            }
        }
        try h.close()
        guard renameat(dir, temp, dir, name) == 0 else { throw failure() }
        renamed = true
        return root.appendingPathComponent(path)
    }

    /// Writes through a new temporary file (`O_CREAT | O_EXCL | O_NOFOLLOW`,
    /// never an existing name or link) renamed over the target (`rename`
    /// replaces a link at the target, never follows it).
    static func writeNoFollow(_ data: Data, to url: URL) throws {
        let temp = url.deletingLastPathComponent().appendingPathComponent(".\(url.lastPathComponent).liveshare-\(UUID().uuidString)")
        let fd = open(temp.path, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0o644)
        guard fd >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
        defer { unlink(temp.path) } // a no-op once renamed
        let h = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        try h.write(contentsOf: data)
        try h.close()
        // Keep what the file carried (a quarantine mark among them).
        _ = copyfile(url.path, temp.path, nil, copyfile_flags_t(COPYFILE_XATTR))
        guard rename(temp.path, url.path) == 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
    }

    @ObservationIgnored private(set) var quarantineEvent = UUID().uuidString
    @ObservationIgnored private(set) var guestEdited: Set<String> = []

    /// Each session is a provenance event of its own (host and guest): a
    /// later session's guest edits taint the project again even after the
    /// user trusted an earlier one's, in the same run of the app.
    private func beginProvenance() {
        quarantineEvent = UUID().uuidString
        guestEdited = []
    }

    /// The `com.apple.quarantine` value a guest's copy carries: flags,
    /// time, agent and this session's event (EngineV3Trust.quarantineEvent).
    var receivedMark: String {
        "0081;\(String(Int(Date().timeIntervalSince1970), radix: 16));FlashTeX Live Share;\(quarantineEvent)"
    }

    /// Marks a guest's copy as received, as a download is (#2060): a copy
    /// of the session folder, or of a file in it, made by the Finder, `cp`
    /// or `ditto` carries the attribute, so it compiles untrusted (shell
    /// escape off, no external tools) until the user trusts it, wherever it
    /// is opened. Inside the session folder compiles are pinned anyway.
    /// Never follows a link.
    static func markReceived(_ url: URL, value: String) {
        _ = setxattr(url.path, EngineV3Trust.quarantineAttribute, value, value.utf8.count, 0, XATTR_NOFOLLOW)
    }

    /// A guest's text reached this project file: the project is tainted in
    /// the trust store (`EngineV3Trust.taint`, one event per session), so
    /// after the session it compiles untrusted (shell escape off, no external
    /// tools) until the user trusts it again. The record is the app's own,
    /// not the files': no save path or other tool can drop it (an earlier
    /// version used a `com.apple.quarantine` mark, which the project-files
    /// helper's atomic save does not keep). During the session compiles are
    /// pinned anyway.
    func markGuestEdited(_ url: URL) {
        if guestEdited.isEmpty, let root { EngineV3Trust.taint(root: root, event: quarantineEvent) }
        guestEdited.insert(url.path)
    }

    /// Local edits made outside the editor (Find in Project, a rename across
    /// files) to open buffers no editor shows: their difference from the
    /// CRDT is local, since remote text reaches those buffers at once.
    /// Every second, and right after such an edit (`editOpenDocument`): text
    /// arriving from a peer in between would replace it.
    func reconcile() {
        guard let model, let session, opened, canEdit else { return }
        if isHost, sources.isUnsettled(open: busyFiles) { scheduleSourceScan() }
        for doc in model.documents {
            guard let file = allowed.first(where: { $0.value == doc.path })?.key, let b = session.binding(for: file), b.host == nil,
                  let text = session.text(of: file), text != doc.text else { continue }
            b.adopt(text: doc.text)
        }
    }

    func bumpGeneration() { generation &+= 1 }

    /// Case- and normalisation-insensitive identity of a path, as APFS
    /// compares names by default: `Main.tex` and `main.tex`, or NFC and NFD
    /// spellings, are one file there.
    static func foldedKey(_ path: String) -> String {
        path.precomposedStringWithCanonicalMapping.folding(options: [.caseInsensitive], locale: nil)
    }

    /// The segments of `path` when its text may name a shared file.
    static func safeParts(_ path: String) -> [String]? { CollabSources.safeParts(path) }

    /// Where `path` may be written under `root`, or nil. Refused: anything
    /// `FileMap.isValidPath` refuses; any segment starting with `.` (no
    /// `.git/config`, no `.latexmkrc`); a file that is not a text source;
    /// and any path through, or onto, a symbolic link, or whose existing
    /// part resolves outside the root. `creating` makes missing folders
    /// (each checked first).
    static func safeTarget(root: URL, path: String, creating: Bool = false) -> URL? {
        guard let parts = safeParts(path) else { return nil }
        let fm = FileManager.default
        let realRoot = root.resolvingSymlinksInPath().path
        var url = root
        for (i, part) in parts.enumerated() {
            url = url.appendingPathComponent(part)
            if let attrs = try? fm.attributesOfItem(atPath: url.path) {
                if attrs[.type] as? FileAttributeType == .typeSymbolicLink { return nil }
                guard url.resolvingSymlinksInPath().path.hasPrefix(realRoot + "/") else { return nil }
                if i < parts.count - 1, attrs[.type] as? FileAttributeType != .typeDirectory { return nil }
            } else if i < parts.count - 1, creating {
                // Made one level at a time, each checked on the next pass.
                guard (try? fm.createDirectory(at: url, withIntermediateDirectories: false)) != nil else { return nil }
            }
        }
        return url
    }

    /// Compiles of a session copy, or of any project while a session runs,
    /// use the session pins: no shell escape and no external tools
    /// (proposal §6.2), whatever the project's trust.
    func forcesPinnedCompile(root: URL?) -> Bool {
        if isActive { return true }
        guard let root else { return false }
        let base = Self.sessionDirectory("x").deletingLastPathComponent().deletingLastPathComponent().resolvingSymlinksInPath().path
        return root.resolvingSymlinksInPath().path.hasPrefix(base + "/")
    }

    @ObservationIgnored private var compileScheduled = false

    /// Remote edits outside the editor recompile at most every 150 ms
    /// (proposal §2.5): five typists must not supersede every compile.
    private func scheduleRemoteCompile() {
        guard !compileScheduled else { return }
        compileScheduled = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { [weak self] in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.compileScheduled = false
                if self.isActive { self.model?.implicitFilesChanged() }
            }
        }
    }

    // MARK: Helpers

    static var environmentDigest: String {
        let v = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "dev"
        return "FlashTeX \(v)"
    }

    /// Application Support/FlashTeX/Collab/<instance>/<session>
    /// (`FLASHTEX_COLLAB_DIR` replaces Application Support/FlashTeX/Collab).
    static func sessionDirectory(_ sessionID: String) -> URL {
        let env = environment("FLASHTEX_COLLAB_DIR").map { URL(fileURLWithPath: $0, isDirectory: true) }
        let base = sessionBaseOverride ?? env ?? (FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support"))
            .appendingPathComponent("FlashTeX/Collab", isDirectory: true)
        let safe = sessionID.filter { $0.isHexDigit }
        return base.appendingPathComponent("\(instance ?? "default")/\(safe.isEmpty ? "session" : safe)", isDirectory: true)
    }

    /// Most files and bytes a guest takes from a session (as the host shares).
    static var maxGuestFiles = maxSharedFiles
    static let maxSharedFiles = 200
    static let maxSharedBytes = 32 * 1024 * 1024

    /// The project's text sources: open buffers as they are, the rest from
    /// disk; hidden folders, `.flashtex/` and build outputs are skipped, and
    /// the whole set is bounded (proposal §2.6, "never synced").
    static func sharedSources(root: URL, open: [RuntimeV1.Document]) -> [(String, String)] {
        var out: [(String, String)] = []
        var seen = Set<String>()
        var bytes = 0
        for d in open where FileMap.isValidPath(d.path) && seen.insert(foldedKey(d.path)).inserted {
            out.append((d.path, d.text))
            bytes += d.text.utf8.count
        }
        let fm = FileManager.default
        guard let e = fm.enumerator(at: root, includingPropertiesForKeys: [.isRegularFileKey, .fileSizeKey],
                                    options: [.skipsHiddenFiles, .skipsPackageDescendants]) else { return out }
        let rootPath = root.resolvingSymlinksInPath().path
        for case let url as URL in e {
            let full = url.resolvingSymlinksInPath().path
            guard full.hasPrefix(rootPath + "/") else { continue }
            let rel = String(full.dropFirst(rootPath.count + 1))
            if ["build", "out", "output", "node_modules"].contains(rel.split(separator: "/").first.map(String.init) ?? "") {
                e.skipDescendants(); continue
            }
            guard CollabSources.extensions.contains(url.pathExtension.lowercased()), !seen.contains(foldedKey(rel)), FileMap.isValidPath(rel),
                  out.count < maxSharedFiles,
                  let values = try? url.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]), values.isRegularFile == true,
                  (values.fileSize ?? 0) <= CollabLimits.maxDocumentBytes, bytes + (values.fileSize ?? 0) <= maxSharedBytes,
                  let text = (try? Data(contentsOf: url)).flatMap(String.init(exactUTF8:)) else { continue }
            seen.insert(foldedKey(rel))
            out.append((rel, text))
            bytes += text.utf8.count
        }
        return out
    }

    /// This Mac's IPv4 addresses on up, non-loopback interfaces (for the invite).
    static func localAddresses() -> [String] {
        var out: [String] = []
        var ifap: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&ifap) == 0, let first = ifap else { return [] }
        defer { freeifaddrs(ifap) }
        var p: UnsafeMutablePointer<ifaddrs>? = first
        while let i = p {
            defer { p = i.pointee.ifa_next }
            let flags = Int32(i.pointee.ifa_flags)
            guard flags & IFF_UP != 0, flags & IFF_LOOPBACK == 0, let addr = i.pointee.ifa_addr,
                  addr.pointee.sa_family == UInt8(AF_INET) else { continue }
            var host = [CChar](repeating: 0, count: Int(NI_MAXHOST))
            if getnameinfo(addr, socklen_t(addr.pointee.sa_len), &host, socklen_t(host.count), nil, 0, NI_NUMERICHOST) == 0 {
                let s = String(cString: host)
                if !out.contains(s) { out.append(s) }
            }
        }
        return Array(out.prefix(4))
    }
}

extension Notification.Name {
    /// Someone's caret or selection moved (object: the `CollabSession`).
    static let liveSharePresenceChanged = Notification.Name("FlashTeXLiveSharePresenceChanged")
}

extension ShellModel {
    private static var liveShareKey = 0
    /// Live Share state (LiveShare.swift), attached like `files`.
    var liveShare: LiveShareController {
        if let existing = objc_getAssociatedObject(self, &Self.liveShareKey) as? LiveShareController { return existing }
        let c = LiveShareController(model: self)
        objc_setAssociatedObject(self, &Self.liveShareKey, c, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
        return c
    }

    /// A Live Share session runs in this window (without making the
    /// controller: a window that never used Live Share has none).
    var liveShareActive: Bool { (objc_getAssociatedObject(self, &Self.liveShareKey) as? LiveShareController)?.isActive ?? false }

    /// The project's `path` is `newPath` now, renamed in the app or followed
    /// by it.
    func liveShareRenamed(_ path: String, to newPath: String) { if liveShareActive { liveShare.hostRenamed(path, to: newPath) } }

    /// Why Live Share keeps `path` from being renamed, moved or deleted.
    func liveShareChangeRefusal(for path: String) -> String? { liveShareActive ? liveShare.changeRefusal(for: path) : nil }

    /// Said of a file a guest makes: the session's files are the host's.
    var liveShareNewFileNote: String {
        liveShareActive && !liveShare.isHost ? " in your copy only; in a Live Share session the host adds the shared files" : ""
    }

    /// The editor's session link changed (a session started, ended or its
    /// project opened): nudge the editor pane to re-read it.
    func liveShareRebind() { liveShare.bumpGeneration() }
}
