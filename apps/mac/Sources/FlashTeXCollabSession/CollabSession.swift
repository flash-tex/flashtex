import FlashTeXCollabCore
import Foundation

/// What an editor showing one session file does for the session (the Mac's
/// `NSTextView` coordinator, later the iPad's `EditorController`).
@MainActor
public protocol CollabTextHost: AnyObject {
    /// True while the view has marked text (an input-method composition):
    /// remote operations for its file wait until it ends (proposal §2.4).
    var collabIsComposing: Bool { get }
    /// The selection, UTF-16, in the text the session last agreed with.
    var collabSelection: Range<Int> { get }
    /// The editor's current text, including a local edit not yet accepted by the session.
    var collabText: String { get }
    /// Hand any local edit still pending in the view to the binding, so the
    /// view and the CRDT agree before remote operations are integrated.
    func collabFlushLocalEdits()
    /// Commit the composition as it stands (the held-operations bound was
    /// reached), then hand it over like any local edit.
    func collabEndComposition()
    /// Apply `changes` in order (each in UTF-16 units of the text just
    /// before it), as minimal storage edits, never a whole-text reset, then
    /// select `selection` when it is non-nil. Not an undoable user edit.
    func collabApply(_ changes: [TextChange], selection: Range<Int>?)
}

/// The session state every participant holds: the CRDT project, one
/// binding per text file, the outbound queue and everyone's presence. The
/// transport (`CollabHub` or `CollabGuest`) moves its messages; nothing here
/// touches the network.
@MainActor
public final class CollabSession {
    public enum Role: Equatable, Sendable { case hub, guest }

    public struct Participant: Equatable, Sendable {
        public var id: UInt64
        public var name: String
        public var colourIndex: Int
        public var isLocal: Bool

        public init(id: UInt64, name: String, colourIndex: Int, isLocal: Bool) {
            self.id = id
            self.name = name
            self.colourIndex = colourIndex
            self.isLocal = isLocal
        }
    }

    /// Another participant's caret or selection in one file, resolved now.
    public struct RemoteCursor: Equatable, Sendable {
        public var participant: UInt64
        public var name: String
        public var colourIndex: Int
        /// UTF-16 range; empty for a caret.
        public var range: Range<Int>
        /// The caret end (UTF-16).
        public var head: Int
        /// Seconds since this participant's caret last moved.
        public var idle: TimeInterval
    }

    struct Presence {
        var name: String
        var colourIndex: Int
        var file: FileID?
        var anchor: RelativePosition?
        var head: RelativePosition?
        var seq: UInt64
        var lastSeen: Date
        var lastMoved: Date
    }

    /// What the transport sends for the session.
    enum Outbound {
        case sections([Section])
        case awareness(CollabControl.Awareness)
    }

    public let role: Role
    public let project: CollabProject
    public var replica: UInt64 { project.replica }
    public private(set) var localName: String
    public private(set) var localColour: Int
    /// A viewer may not edit (the hub drops its operations anyway).
    public internal(set) var canEdit = true

    /// Remote text arrived for a file no editor is showing (or a file
    /// appeared): the owner updates its own copy (`text(of:)`).
    public var onRemoteText: (FileID) -> Void = { _ in }
    /// Remote text changed this file (whether or not an editor shows it).
    public var onRemoteChange: (FileID) -> Void = { _ in }
    /// The file map changed (files created, renamed or deleted).
    public var onFilesChanged: () -> Void = {}
    /// Someone's caret, selection, name or presence changed.
    public var onPresenceChanged: () -> Void = {}
    /// Operations refused for good (diagnostics; the transport resyncs).
    public var onRejected: ([CollabProject.ReceiveError]) -> Void = { _ in }

    var transmit: (Outbound) -> Void = { _ in }
    var onReleased: (FileID, [TextOp], [CollabProject.ReceiveError]) -> Void = { _, _, _ in }
    private var bindings: [FileID: CollabTextBinding] = [:]
    private var presences: [UInt64: Presence] = [:]
    private var outbound: [Section] = []
    private var flushScheduled = false
    private var awarenessSeq: UInt64 = 0
    private var localFile: FileID?
    private var localAnchor: RelativePosition?
    private var localHead: RelativePosition?
    private var awarenessScheduled = false
    private var lastAwarenessSent = Date.distantPast
    private var timer: Timer?
    /// Presence is dropped this long after its last heartbeat (§4).
    public static let presenceExpiry: TimeInterval = 10
    static let heartbeat: TimeInterval = 3
    static let awarenessInterval: TimeInterval = 0.05

    /// Caps for the projects of sessions made from now on (tests; nil: the contract's).
    nonisolated(unsafe) public static var capsOverride: CollabProject.Caps?

    /// What a participant is told when the project caps refused an
    /// operation it was sent (§2.4a) and its copy stops following the session.
    public static let projectFullMessage =
        "The shared project reached its size limit, so this copy stopped following the session. Your copy is kept."
    /// What a participant is told when another refusal (a malformed
    /// operation, another version of an operation it holds) ended its part.
    public static let refusedMessage =
        "This copy received a change it could not apply, so it stopped following the session. Your copy is kept."

    /// What ends a participant's part for `errors` it refused for good:
    /// nil if none was (`pendingFull` resyncs instead).
    public static func endMessage(for errors: [CollabProject.ReceiveError]) -> String? {
        guard errors.contains(where: \.isRefusal) else { return nil }
        return errors.contains(where: isSizeLimit) ? projectFullMessage : refusedMessage
    }

    /// A refusal by the project's or a document's size cap (§2.4, §2.4a).
    static func isSizeLimit(_ e: CollabProject.ReceiveError) -> Bool {
        if case .rejected(_, _, .projectFull) = e { return true }
        if case .rejected(_, _, .documentFull) = e { return true }
        return false
    }

    public init(role: Role, replica: UInt64, name: String, colourIndex: Int) {
        self.role = role
        project = CollabProject(replica: replica, caps: Self.capsOverride ?? CollabProject.Caps())
        localName = name
        localColour = colourIndex
    }

    func startTimers() {
        guard timer == nil else { return }
        let t = Timer(timeInterval: 1, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.tick() }
        }
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    public func stopTimers() {
        timer?.invalidate()
        timer = nil
    }

    private func tick() {
        let now = Date()
        let before = presences.count
        presences = presences.filter { now.timeIntervalSince($0.value.lastSeen) < Self.presenceExpiry }
        if presences.count != before { onPresenceChanged() }
        if now.timeIntervalSince(lastAwarenessSent) >= Self.heartbeat { sendAwareness() }
    }

    // MARK: Files

    /// Live text files: id and materialised path (conflicts renamed).
    public var textFiles: [(file: FileID, path: String)] {
        project.files.files.filter { $0.kind == .text }.map { ($0.file, $0.path) }
    }

    public func path(of file: FileID) -> String? {
        project.files.files.first { $0.file == file }?.path
    }

    public func file(atPath path: String) -> FileID? {
        project.files.files.first { $0.path == path && $0.kind == .text }?.file
    }

    public func text(of file: FileID) -> String? { project.text(file)?.text }

    /// Why `shareFile` refused (nothing changed).
    public enum ShareError: Error, Equatable {
        /// Only the hub shares files (P1): the hub drops a guest's file-map
        /// operations, so a guest's file would exist only in its own copy.
        case notHub
    }

    /// The hub shares a file: a create plus its text, broadcast with the
    /// next flush. Not undoable. A refusal (a guest, a cap) changes nothing.
    @discardableResult
    public func shareFile(path: String, text: String) throws -> FileID {
        guard role == .hub else { throw ShareError.notHub }
        let id = FileID.random()
        for section in try project.createTextFile(id, path: path, text: text) { enqueue(section) }
        return id
    }

    /// The hub renames a shared file, with the next flush.
    public func renameFile(_ file: FileID, to path: String) throws {
        guard role == .hub else { throw ShareError.notHub }
        enqueue(try project.fileOp { try $0.rename(file, to: path) })
    }

    /// The hub stops sharing a file (it is gone), with the next flush. Its
    /// text stays in the session's history, where `restoreFile` finds it.
    public func removeFile(_ file: FileID) throws {
        guard role == .hub else { throw ShareError.notHub }
        enqueue(try project.fileOp { try $0.setDeleted(file, true) })
    }

    /// The hub shares a removed file again, at `path` with `text`.
    public func restoreFile(_ file: FileID, path: String, text: String) throws {
        guard role == .hub else { throw ShareError.notHub }
        if project.files.isDeleted(file) == true { enqueue(try project.fileOp { try $0.setDeleted(file, false) }) }
        if self.path(of: file) != path { try renameFile(file, to: path) }
        adopt(text, in: file)
    }

    /// Makes `text` the file's, as an edit of this participant's: only what
    /// differs is replaced, so the others' carets stay.
    public func adopt(_ text: String, in file: FileID) { binding(for: file)?.adopt(text: text) }

    // MARK: Figures (collab-v1 §7.7)

    /// Live figures as the file map announces them: id, materialised path
    /// and blob (the host's manifest, as every participant holds it).
    public var blobFiles: [(file: FileID, path: String, blob: BlobRef)] {
        project.files.files.compactMap { e in e.kind == .blob ? e.blob.map { (e.file, e.path, $0) } : nil }
    }

    /// The hub's own figure entries, by the path it published them at.
    private var blobIDs: [String: FileID] = [:]
    private var blobRefs: [FileID: BlobRef] = [:]
    private var blobLive: Set<FileID> = []

    /// The hub announces exactly `figures` (path → blob): a new path is a
    /// blob create plus its `set_blob`, a changed figure a `set_blob`, a
    /// path no longer listed a `set_deleted` (a path listed again later
    /// reuses its entry). Broadcast with the next flush. Returns the paths
    /// the file map refused (its local cap, §2.4a); nothing else changes
    /// for them.
    @discardableResult
    public func publishBlobs(_ figures: [(path: String, blob: BlobRef)]) throws -> [String] {
        guard role == .hub else { throw ShareError.notHub }
        var refused: [String] = []
        var keep = Set<FileID>()
        for (path, blob) in figures {
            do {
                if let id = blobIDs[path] {
                    if !blobLive.contains(id) { enqueue(try project.fileOp { try $0.setDeleted(id, false) }) }
                    if blobRefs[id] != blob { enqueue(try project.fileOp { try $0.setBlob(id, blob) }) }
                    blobRefs[id] = blob
                    blobLive.insert(id)
                    keep.insert(id)
                } else {
                    let id = FileID.random()
                    let create = try project.fileOp { try $0.create(id, kind: .blob, path: path) }
                    enqueue(create)
                    blobIDs[path] = id
                    blobLive.insert(id)
                    keep.insert(id)
                    enqueue(try project.fileOp { try $0.setBlob(id, blob) })
                    blobRefs[id] = blob
                }
            } catch {
                refused.append(path)
            }
        }
        for id in blobLive.subtracting(keep).sorted() {
            enqueue(try project.fileOp { try $0.setDeleted(id, true) })
            blobLive.remove(id)
        }
        return refused
    }

    public func binding(for file: FileID) -> CollabTextBinding? {
        if let b = bindings[file] { return b }
        guard let doc = project.text(file) else { return nil }
        let b = CollabTextBinding(file: file, document: doc, session: self)
        bindings[file] = b
        return b
    }

    func isHolding(_ file: FileID) -> Bool { bindings[file]?.mustHold == true }

    func releaseReady() {
        for binding in bindings.values where !binding.held.isEmpty && !binding.mustHold { binding.release() }
    }

    // MARK: Outbound

    func enqueue(_ section: Section) {
        if case let .text(f, ops) = section, case let .text(g, prev)? = outbound.last, f == g {
            outbound[outbound.count - 1] = .text(f, prev + ops)
        } else {
            outbound.append(section)
        }
        guard !flushScheduled else { return }
        flushScheduled = true
        // One `update` per run-loop turn: a keystroke's operations, and an
        // auto-closed pair's, leave together.
        DispatchQueue.main.async { [weak self] in MainActor.assumeIsolated { self?.flush() } }
    }

    /// Sends what is queued now.
    public func flush() {
        flushScheduled = false
        guard !outbound.isEmpty else { return }
        let sections = outbound
        outbound = []
        transmit(.sections(sections))
    }

    // MARK: Inbound

    /// Integrates remote sections. Text for a file whose editor is composing
    /// waits in that file's binding until the composition ends; everything
    /// else is integrated now, its changes applied to bound editors with the
    /// local selection kept by relative position.
    @discardableResult
    func integrate(_ sections: [Section]) -> [CollabProject.ReceiveError] {
        // A composition that ended without the host saying so (cancelled
        // with Esc): what waited for it goes first, in arrival order.
        releaseReady()
        var now: [Section] = []
        for s in sections {
            if case let .text(f, ops) = s, let b = bindings[f], b.mustHold {
                b.held += ops
                if b.held.count > CollabTextBinding.maxHeld {
                    // A composition that outlasts this many remote operations
                    // (or a peer flooding one): the editor commits it as it
                    // stands, and everything held lands now. Memory stays
                    // bounded and nothing is dropped.
                    b.host?.collabEndComposition()
                    b.release()
                }
            } else {
                now.append(s)
            }
        }
        return apply(now)
    }

    func apply(_ sections: [Section]) -> [CollabProject.ReceiveError] {
        guard !sections.isEmpty else { return [] }
        struct Watch {
            var binding: CollabTextBinding
            var host: CollabTextHost
            var anchor: RelativePosition
            var head: RelativePosition
            var caret: Bool
            var changes: [TextChange] = []
        }
        var watches: [FileID: Watch] = [:]
        var textFiles = Set<FileID>()
        var fileMapChanged = false
        for s in sections {
            switch s {
            case .fileMap: fileMapChanged = true
            case let .text(f, _): textFiles.insert(f)
            }
        }
        // Every bound editor is watched, not only the files named here: an
        // operation parked earlier can wake for any of them.
        for (f, b) in bindings {
            guard let host = b.host else { continue }
            host.collabFlushLocalEdits()
            let sel = host.collabSelection
            let doc = b.document
            let a = doc.scalarOffset(ofUTF16: min(sel.lowerBound, doc.utf16Count))
            let h = doc.scalarOffset(ofUTF16RoundingUp: min(sel.upperBound, doc.utf16Count))
            let caret = a == h
            watches[f] = Watch(binding: b, host: host,
                               anchor: doc.relativePosition(at: a, assoc: caret ? .after : .before),
                               head: doc.relativePosition(at: h, assoc: .after), caret: caret)
            doc.changeObserver = { [weak self] c in
                guard self != nil else { return }
                watches[f]?.changes.append(c)
            }
        }
        let errors = project.receive(sections)
        for (f, w) in watches {
            w.binding.document.changeObserver = nil
            guard !w.changes.isEmpty else { continue }
            onRemoteChange(f)
            let doc = w.binding.document
            var selection: Range<Int>?
            if let a = doc.resolve(w.anchor), let h = doc.resolve(w.head) {
                let ua = doc.utf16Offset(ofScalar: a), uh = doc.utf16Offset(ofScalar: h)
                selection = w.caret ? uh..<uh : min(ua, uh)..<max(ua, uh)
            }
            w.host.collabApply(w.changes, selection: selection)
            textFiles.remove(f)
        }
        for f in textFiles.sorted() where watches[f] == nil {
            onRemoteChange(f)
            onRemoteText(f)
        }
        if fileMapChanged { onFilesChanged() }
        if !errors.isEmpty { onRejected(errors) }
        return errors
    }

    // MARK: Presence

    /// The local caret moved (or the file did): sent at most every 50 ms.
    public func setLocalPresence(file: FileID?, selection: Range<Int>?) {
        if let file, let sel = selection, let doc = project.text(file) {
            let a = doc.scalarOffset(ofUTF16: min(sel.lowerBound, doc.utf16Count))
            let h = doc.scalarOffset(ofUTF16RoundingUp: min(sel.upperBound, doc.utf16Count))
            localAnchor = doc.relativePosition(at: a, assoc: a == h ? .after : .before)
            localHead = doc.relativePosition(at: h, assoc: .after)
        } else {
            localAnchor = nil
            localHead = nil
        }
        localFile = file
        scheduleAwareness()
    }

    private func scheduleAwareness() {
        guard !awarenessScheduled else { return }
        let wait = max(0, Self.awarenessInterval - Date().timeIntervalSince(lastAwarenessSent))
        awarenessScheduled = true
        DispatchQueue.main.asyncAfter(deadline: .now() + wait) { [weak self] in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.awarenessScheduled = false
                self.sendAwareness()
            }
        }
    }

    var localAwareness: CollabControl.Awareness {
        CollabControl.Awareness(participantID: collabHex(replica), name: localName, colourIndex: localColour,
                                file: localFile?.hex, anchor: localAnchor.map(CollabControl.Position.init),
                                head: localHead.map(CollabControl.Position.init), previewPage: nil, following: nil,
                                seq: awarenessSeq)
    }

    func sendAwareness() {
        awarenessSeq += 1
        lastAwarenessSent = Date()
        transmit(.awareness(localAwareness))
    }

    /// A peer's presence (already vetted by the hub when relayed).
    func receivePresence(_ a: CollabControl.Awareness) {
        guard let id = collabParseHex(a.participantID), id != replica else { return }
        if let old = presences[id], old.seq >= a.seq { return }
        let file = a.file.flatMap { hex -> FileID? in
            guard hex.count == 32 else { return nil }
            var bytes: [UInt8] = []
            var i = hex.startIndex
            while i < hex.endIndex {
                let j = hex.index(i, offsetBy: 2)
                guard let b = UInt8(hex[i..<j], radix: 16) else { return nil }
                bytes.append(b)
                i = j
            }
            return FileID(bytes: bytes)
        }
        let now = Date()
        let old = presences[id]
        let anchor = a.anchor?.relativePosition, head = a.head?.relativePosition
        let moved = old == nil || old!.anchor != anchor || old!.head != head || old!.file != file
        presences[id] = Presence(name: String(a.name.prefix(64)), colourIndex: a.colourIndex, file: file, anchor: anchor,
                                 head: head, seq: a.seq, lastSeen: now, lastMoved: moved ? now : old!.lastMoved)
        onPresenceChanged()
    }

    func dropPresence(_ id: UInt64) {
        if presences.removeValue(forKey: id) != nil { onPresenceChanged() }
    }

    /// Everyone in the session that this peer knows of, itself first.
    public var participants: [Participant] {
        [Participant(id: replica, name: localName, colourIndex: localColour, isLocal: true)]
            + presences.sorted { $0.key < $1.key }.map {
                Participant(id: $0.key, name: $0.value.name, colourIndex: $0.value.colourIndex, isLocal: false)
            }
    }

    /// Other participants' carets and selections in `file`, resolved now.
    public func remoteCursors(in file: FileID) -> [RemoteCursor] {
        guard let doc = project.text(file) else { return [] }
        let now = Date()
        return presences.sorted { $0.key < $1.key }.compactMap { id, p in
            guard p.file == file, let hp = p.head, let h = doc.resolve(hp) else { return nil }
            let a = p.anchor.flatMap { doc.resolve($0) } ?? h
            let ua = doc.utf16Offset(ofScalar: min(a, doc.count)), uh = doc.utf16Offset(ofScalar: min(h, doc.count))
            return RemoteCursor(participant: id, name: p.name, colourIndex: p.colourIndex,
                                range: min(ua, uh)..<max(ua, uh), head: uh, idle: now.timeIntervalSince(p.lastMoved))
        }
    }
}

/// One text file of a session as one editor sees it: local edits in, remote
/// changes and undo out. Undo is local (`TextUndoManager`): it reverts only
/// this participant's edits, never anyone else's (proposal §2.4).
@MainActor
public final class CollabTextBinding {
    public let file: FileID
    public let document: TextDocument
    public let undoManager: TextUndoManager
    unowned let session: CollabSession
    public weak var host: CollabTextHost?
    /// Remote operations waiting for the host's composition to end.
    var held: [TextOp] = []
    /// Most operations held for one composition (memory bound).
    static var maxHeld = 50_000
    /// Where the open typing step ends (UTF-16), so the next adjacent
    /// keystroke joins it; nil when no step is open.
    private var typingEnd: Int?
    /// Called when a new undo step opens: an editor mirrors it with one
    /// registration on its `UndoManager` (Edit ▸ Undo, ⌘Z, VoiceOver).
    public var onUndoStepOpened: () -> Void = {}

    init(file: FileID, document: TextDocument, session: CollabSession) {
        self.file = file
        self.document = document
        undoManager = TextUndoManager(document: document)
        self.session = session
    }

    var mustHold: Bool { host?.collabIsComposing == true }

    /// Remote operations waiting for a composition to end.
    public var heldCount: Int { held.count }

    /// Attach (or detach, nil) the editor showing this file. Anything held
    /// for the previous host is integrated first.
    public func attach(_ host: CollabTextHost?) {
        if self.host !== host { breakUndoCoalescing() }
        self.host = nil
        if !held.isEmpty { release() }
        self.host = host
    }

    /// The host's composition ended: integrate what waited for it.
    public func release() {
        guard !held.isEmpty, host?.collabIsComposing != true else { return }
        let ops = held
        held = []
        let errors = session.apply([.text(file, ops)])
        session.onReleased(file, ops, errors)
    }

    // MARK: Local edits

    /// A local edit of the host's text: UTF-16 `range` of the text before it
    /// replaced by `text`. Adjacent typing coalesces into one undo step.
    public func localReplace(_ range: Range<Int>, with text: String) {
        guard session.canEdit else { return }
        guard range.lowerBound >= 0, range.upperBound <= document.utf16Count else {
            scheduleResync()
            return
        }
        let ops: [TextOp]
        do { ops = try document.replace(utf16Range: range, with: text) } catch {
            scheduleResync()
            return
        }
        guard !ops.isEmpty else { return }
        let continues = typingEnd.map { end in
            (range.isEmpty && range.lowerBound == end) || (text.isEmpty && range.upperBound == end)
        } ?? false
        if !continues {
            closeStep()
            undoManager.beginGroup()
            onUndoStepOpened()
        }
        undoManager.record(ops)
        typingEnd = range.lowerBound + text.utf16.count
        session.enqueue(.text(file, ops))
    }

    private func scheduleResync() {
        guard let host else { return }
        // The editor finishes its optimistic edit before this block runs.
        DispatchQueue.main.async { [weak self, weak host] in
            MainActor.assumeIsolated {
                guard let self, let host, self.host === host else { return }
                let current = Array(host.collabText.utf16), accepted = Array(self.document.text.utf16)
                var p = 0
                while p < current.count, p < accepted.count, current[p] == accepted[p] { p += 1 }
                var s = 0
                while s < current.count - p, s < accepted.count - p,
                      current[current.count - 1 - s] == accepted[accepted.count - 1 - s] { s += 1 }
                guard p < current.count - s || p < accepted.count - s else { return }
                let replacement = String(utf16CodeUnits: Array(accepted[p..<(accepted.count - s)]), count: accepted.count - s - p)
                let caret = p + replacement.utf16.count
                host.collabApply([TextChange(location: p, length: current.count - p - s, text: replacement)], selection: caret..<caret)
            }
        }
    }

    /// Replaces the CRDT text with `text` by its smallest differing span (a
    /// reload or revert in the editor): one undo step of its own.
    public func adopt(text: String) {
        let old = Array(document.text.utf16), new = Array(text.utf16)
        var p = 0
        while p < old.count, p < new.count, old[p] == new[p] { p += 1 }
        var s = 0
        while s < old.count - p, s < new.count - p, old[old.count - 1 - s] == new[new.count - 1 - s] { s += 1 }
        guard p < old.count - s || p < new.count - s else { return }
        let replacement = String(utf16CodeUnits: Array(new[p..<(new.count - s)]), count: new.count - s - p)
        breakUndoCoalescing()
        localReplace(p..<(old.count - s), with: replacement)
        breakUndoCoalescing()
    }

    /// The next edit starts a new undo step (a caret move, a capture).
    public func breakUndoCoalescing() { closeStep() }

    private func closeStep() {
        typingEnd = nil
        if undoManager.isGrouping { undoManager.endGroup() }
    }

    // MARK: Undo

    public var canUndo: Bool { undoManager.canUndo || undoManager.isGrouping }
    public var canRedo: Bool { undoManager.canRedo }

    /// Undoes this participant's latest step. Returns whether a redo step
    /// resulted (an undo whose text others already removed has none).
    @discardableResult
    public func undo() -> Bool { revert(redo: false) }

    @discardableResult
    public func redo() -> Bool { revert(redo: true) }

    private func revert(redo: Bool) -> Bool {
        guard host?.collabIsComposing != true else { return false }
        host?.collabFlushLocalEdits()
        if !held.isEmpty { release() }
        closeStep()
        let before = redo ? undoManager.undoCount : undoManager.redoCount
        var changes: [TextChange] = []
        document.changeObserver = { changes.append($0) }
        let ops = redo ? undoManager.redo() : undoManager.undo()
        document.changeObserver = nil
        if !changes.isEmpty {
            let last = changes[changes.count - 1]
            let end = last.location + last.text.utf16.count
            host?.collabApply(changes, selection: last.text.isEmpty ? end..<end : last.location..<end)
            if host == nil { session.onRemoteText(file) }
        }
        if !ops.isEmpty { session.enqueue(.text(file, ops)) }
        return (redo ? undoManager.undoCount : undoManager.redoCount) > before
    }
}
