import FlashTeXCollabCore
import Foundation

/// The host's side of figure transfer (collab-v1 §7.7): which figures it
/// serves (the current manifest, by SHA-256, never by a path a guest
/// names), each guest's queue of `blob_want`s, and the pacing of chunks.
/// The hub feeds it wants and pulls chunks while a connection's send
/// queue has room, so a figure never delays text by more than a window.
/// Platform-free; reading a chunk is injected (the app re-checks the file
/// at read time, `CollabBlobFiles.read`).
public final class CollabBlobServer {
    public struct Entry: Equatable, Sendable {
        public var path: String
        public var sha256: [UInt8]
        public var bytes: Int
        public var identity: CollabBlobFiles.Identity

        public init(path: String, sha256: [UInt8], bytes: Int, identity: CollabBlobFiles.Identity) {
            self.path = path; self.sha256 = sha256; self.bytes = bytes; self.identity = identity
        }
    }

    /// Why a want is not served (sent as `error blob_unavailable`).
    public enum Refusal: Equatable, Sendable {
        /// The SHA-256 is malformed or names no figure on the manifest.
        case notShared
        /// The range is empty, past the figure's end, or over `maxWantBytes`.
        case badRange
        /// The guest already has `hubQueuedWants` wants (or bytes) queued.
        case busy
        /// The guest has been served `maxServedBytes` this session.
        case overBudget

        public var message: String {
            switch self {
            case .notShared: return "not a figure the host shares now"
            case .badRange: return "the range asked for is not in the figure"
            case .busy: return "too many figure requests at once"
            case .overBudget: return "the session's figure allowance for this participant is used up"
            }
        }
    }

    /// What to send a guest next.
    public enum Next: Equatable, Sendable {
        case chunk(sha256: [UInt8], offset: UInt64, data: [UInt8])
        /// The rate limit: try again after this many seconds.
        case wait(TimeInterval)
        /// Nothing queued.
        case idle
        /// The file is not the one hashed any more (or is gone): its queued
        /// wants are dropped and the host must rescan (`onStale`).
        case unavailable(sha256: String)
    }

    public var limits: CollabBlobs.Limits
    private let read: (Entry, Int, Int) -> CollabBlobFiles.ReadResult
    /// The manifest, by SHA-256 in hex.
    public private(set) var entries: [String: Entry] = [:]
    /// A file changed under a want: the owner rescans and republishes.
    public var onStale: () -> Void = {}

    struct Want {
        var sha: String
        var offset: Int
        var end: Int
    }

    struct Peer {
        var queue: [Want] = []
        var queuedBytes = 0
        var served: Int64 = 0
        var tokens: Double
        var stamp: Date
    }

    private var peers: [UInt64: Peer] = [:]

    public init(limits: CollabBlobs.Limits = .init(), read: @escaping (Entry, Int, Int) -> CollabBlobFiles.ReadResult) {
        self.limits = limits
        self.read = read
    }

    /// Replaces the manifest. Queued wants for figures no longer on it are
    /// dropped (the guest learns of the change from the file map).
    public func publish(_ list: [Entry]) {
        var next: [String: Entry] = [:]
        for e in list where next[CollabBlobs.hex(e.sha256)] == nil { next[CollabBlobs.hex(e.sha256)] = e }
        entries = next
        for id in peers.keys { dropWants(id) { next[$0.sha] == nil } }
    }

    private func dropWants(_ id: UInt64, where drop: (Want) -> Bool) {
        guard var p = peers[id] else { return }
        p.queue.removeAll(where: drop)
        p.queuedBytes = p.queue.reduce(0) { $0 + $1.end - $1.offset }
        peers[id] = p
    }

    /// Queues a guest's want, or says why not.
    public func want(_ peer: UInt64, _ w: CollabControl.BlobWant, now: Date = Date()) -> Refusal? {
        guard CollabBlobs.parseSHA256(w.sha256) != nil, let e = entries[w.sha256] else { return .notShared }
        guard w.length >= 1, w.length <= UInt64(limits.maxWantBytes), w.offset < UInt64(e.bytes),
              w.length <= UInt64(e.bytes) - w.offset else { return .badRange }
        var p = peers[peer] ?? Peer(tokens: limits.servedBurstBytes, stamp: now)
        let n = Int(w.length)
        guard p.queue.count < limits.hubQueuedWants, p.queuedBytes + n <= limits.hubQueuedBytes else { return .busy }
        guard p.served + Int64(p.queuedBytes + n) <= limits.maxServedBytes else { return .overBudget }
        p.queue.append(Want(sha: w.sha256, offset: Int(w.offset), end: Int(w.offset) + n))
        p.queuedBytes += n
        peers[peer] = p
        return nil
    }

    /// Whether `peer` has wants queued.
    public func hasWork(_ peer: UInt64) -> Bool { !(peers[peer]?.queue.isEmpty ?? true) }

    /// Bytes served to `peer` this session.
    public func served(_ peer: UInt64) -> Int64 { peers[peer]?.served ?? 0 }

    /// The next chunk for `peer`: at most `chunkBytes`, read now.
    public func next(_ peer: UInt64, now: Date = Date()) -> Next {
        guard var p = peers[peer], let w = p.queue.first else { return .idle }
        guard let e = entries[w.sha] else {
            p.queue.removeFirst()
            p.queuedBytes -= w.end - w.offset
            peers[peer] = p
            return .unavailable(sha256: w.sha)
        }
        let n = min(limits.chunkBytes, w.end - w.offset)
        p.tokens = min(max(limits.servedBurstBytes, Double(limits.chunkBytes)),
                       p.tokens + max(0, now.timeIntervalSince(p.stamp)) * limits.servedBytesPerSecond)
        p.stamp = now
        guard p.tokens >= Double(n) else {
            peers[peer] = p
            return .wait((Double(n) - p.tokens) / limits.servedBytesPerSecond)
        }
        guard case let .data(data) = read(e, w.offset, n), data.count == n else {
            // Not the file that was hashed: no one is served it until the
            // host has hashed it again and announced the new version.
            peers[peer] = p
            entries[w.sha] = nil
            for id in peers.keys { dropWants(id) { $0.sha == w.sha } }
            onStale()
            return .unavailable(sha256: w.sha)
        }
        p.tokens -= Double(n)
        p.served += Int64(n)
        p.queuedBytes -= n
        if w.offset + n >= w.end { p.queue.removeFirst() } else { p.queue[0].offset += n }
        peers[peer] = p
        return .chunk(sha256: e.sha256, offset: UInt64(w.offset), data: data)
    }

    /// The guest's connection closed: its queue goes (a reconnect asks
    /// again); what it was served still counts.
    public func disconnected(_ peer: UInt64) {
        dropWants(peer) { _ in true }
    }
}
