import FlashTeXCollabCore
import Foundation

/// The guest's side of figure transfer (collab-v1 §7.7). The host announces
/// each figure as a blob entry of the file map (path, SHA-256, size); this
/// decides which of them the guest's copy takes (the P1 path rules, an
/// image extension, the caps), asks for what the copy lacks in
/// `blob_want` ranges within a window, assembles the `blob_chunk`s that
/// continue exactly where it is, and hands a figure over only once its
/// SHA-256 matches. Platform-free: the hash is injected; writing is the
/// caller's (`CollabBlobFiles.write`).
public final class CollabBlobFetcher {
    public struct Entry: Equatable, Sendable {
        public var path: String
        public var sha256: [UInt8]
        public var bytes: Int
    }

    public enum Outcome: Equatable, Sendable {
        /// Not part of the download in progress (another figure, a
        /// duplicate, a gap, unasked bytes): dropped.
        case ignored
        case progress
        /// A whole figure, its hash checked: write it at `paths`, then
        /// report each with `stored` (or `storeFailed`).
        case completed(sha256: [UInt8], data: [UInt8], paths: [String])
        /// The bytes did not hash to the figure's SHA-256 (or too many
        /// came): the download starts again, or is given up after
        /// `maxAttempts`.
        case failed(String)
    }

    public var limits: CollabBlobs.Limits
    private let hash: ([UInt8]) -> [UInt8]

    /// The host's figures this copy takes, by path.
    public private(set) var accepted: [String: Entry] = [:]
    /// Announced paths refused by the rules or the caps.
    public private(set) var refused: [String] = []
    /// What the copy holds from this session: path → SHA-256.
    public private(set) var stored: [String: [UInt8]] = [:]
    /// Figure versions (SHA-256 hex) given up after `maxAttempts`, and
    /// paths the copy could not write; both retried only when the host
    /// announces another version.
    public private(set) var givenUp: Set<String> = []
    public private(set) var unwritable: Set<String> = []
    /// Bytes taken this session; past `maxReceivedBytes` nothing more is asked.
    public private(set) var receivedBytes: Int64 = 0
    public private(set) var exhausted = false
    /// Chunks dropped as `ignored` (tests, diagnostics).
    public private(set) var ignoredChunks = 0
    /// Figures written since the current batch began.
    public private(set) var batchDone = 0

    struct Download {
        var sha: [UInt8]
        var hex: String
        var bytes: Int
        var data: [UInt8] = []
        /// Bytes asked for so far (from 0).
        var requested = 0
        var lastProgress: Date
    }

    private var current: Download?
    private var attempts: [String: Int] = [:]
    /// Versions the host just refused to serve: not asked again until the
    /// file map changes or `retryAfterUnavailable` passes.
    private var deferred: [String: Date] = [:]
    static let retryAfterUnavailable: TimeInterval = 3

    public init(limits: CollabBlobs.Limits = .init(), hash: @escaping ([UInt8]) -> [UInt8]) {
        self.limits = limits
        self.hash = hash
    }

    /// Takes the host's announced figures (the file map's live blob
    /// entries) as the new manifest, in path byte order: a path must pass
    /// `CollabBlobs.safeParts`, must not twin (case or normalisation) a
    /// text source in `reserved` or an earlier figure, must be 1 byte to
    /// `maxFileBytes`, and must fit the count and total caps. Returns the
    /// paths the copy holds that are no longer shared (to delete).
    public func update(announced: [(path: String, blob: BlobRef)], reserved: Set<String>) -> [String] {
        let list = announced.sorted { Array($0.path.utf8).lexicographicallyPrecedes(Array($1.path.utf8)) }
        var keys = reserved
        var next: [String: Entry] = [:]
        var refused: [String] = []
        var total = 0
        for (path, blob) in list {
            guard CollabBlobs.safeParts(path) != nil, blob.sha256.count == 32, keys.insert(CollabBlobs.foldedKey(path)).inserted,
                  blob.bytes >= 1, blob.bytes <= UInt64(limits.maxFileBytes), next.count < limits.maxFiles,
                  total + Int(blob.bytes) <= limits.maxTotalBytes else {
                refused.append(path)
                continue
            }
            total += Int(blob.bytes)
            next[path] = Entry(path: path, sha256: blob.sha256, bytes: Int(blob.bytes))
        }
        for (path, e) in next where accepted[path]?.sha256 != e.sha256 { unwritable.remove(path) }
        accepted = next
        deferred = [:]
        self.refused = refused
        if let c = current, !needed.contains(where: { $0.sha256 == c.sha }) { current = nil }
        let gone = stored.keys.filter { next[$0] == nil }.sorted()
        for p in gone { stored[p] = nil }
        return gone
    }

    /// Figures the copy lacks and still tries to take, smallest first (the
    /// preview fills in fastest), then by path.
    public var needed: [Entry] {
        guard !exhausted else { return [] }
        return accepted.values.filter {
            let hex = CollabBlobs.hex($0.sha256)
            return stored[$0.path] != $0.sha256 && !unwritable.contains($0.path) && !givenUp.contains(hex) && deferred[hex] == nil
        }.sorted { $0.bytes != $1.bytes ? $0.bytes < $1.bytes : Array($0.path.utf8).lexicographicallyPrecedes(Array($1.path.utf8)) }
    }

    public var isIdle: Bool { needed.isEmpty }

    /// "3 of 12": figures written in this batch, and that number plus the
    /// figures still needed.
    public var progress: (done: Int, total: Int) { (batchDone, batchDone + needed.count) }

    /// Accepted figures that will not arrive (given up, unwritable, or past
    /// the session's byte allowance).
    public var failedPaths: [String] {
        accepted.values.filter {
            stored[$0.path] != $0.sha256 && (exhausted || unwritable.contains($0.path) || givenUp.contains(CollabBlobs.hex($0.sha256)))
        }.map(\.path).sorted()
    }

    /// Ends the batch when nothing is needed: true if it had written
    /// anything (the preview then compiles once).
    public func finishBatchIfIdle() -> Bool {
        guard isIdle, batchDone > 0 else { return false }
        batchDone = 0
        return true
    }

    /// The `blob_want`s to send now: the download in progress continues
    /// (or the next needed figure starts) in `wantBytes` ranges, until
    /// `guestWindowBytes` are asked for and not yet received.
    public func wants(now: Date = Date()) -> [CollabControl.BlobWant] {
        let needed = self.needed
        if current == nil || !needed.contains(where: { $0.sha256 == current!.sha }) {
            guard let e = needed.first else { current = nil; return [] }
            current = Download(sha: e.sha256, hex: CollabBlobs.hex(e.sha256), bytes: e.bytes, lastProgress: now)
        }
        guard var d = current else { return [] }
        var out: [CollabControl.BlobWant] = []
        if d.requested == d.data.count { d.lastProgress = now } // the stall clock runs only while waiting
        while d.requested < d.bytes, d.requested - d.data.count < limits.guestWindowBytes {
            let n = min(limits.wantBytes, d.bytes - d.requested, limits.guestWindowBytes - (d.requested - d.data.count))
            out.append(.init(sha256: d.hex, offset: UInt64(d.requested), length: UInt64(n)))
            d.requested += n
        }
        current = d
        return out
    }

    /// A `blob_chunk`. Only bytes that continue the download in progress
    /// exactly where it is, and that were asked for, are taken.
    public func receive(sha256: [UInt8], offset: UInt64, data: [UInt8], now: Date = Date()) -> Outcome {
        guard var d = current, sha256 == d.sha, offset == UInt64(d.data.count), !data.isEmpty,
              data.count <= limits.maxChunkBytes, d.data.count + data.count <= d.requested else {
            ignoredChunks += 1
            return .ignored
        }
        guard receivedBytes + Int64(data.count) <= limits.maxReceivedBytes else {
            exhausted = true
            current = nil
            return .failed("the session's figure allowance is used up")
        }
        receivedBytes += Int64(data.count)
        d.data += data
        d.lastProgress = now
        guard d.data.count == d.bytes else {
            current = d
            return .progress
        }
        current = nil
        guard hash(d.data) == d.sha else { return fail(d.hex, "the figure's bytes do not match its SHA-256") }
        attempts[d.hex] = nil
        let paths = accepted.values.filter { $0.sha256 == d.sha && stored[$0.path] != d.sha && !unwritable.contains($0.path) }
            .map(\.path).sorted()
        return .completed(sha256: d.sha, data: d.data, paths: paths)
    }

    private func fail(_ hex: String, _ why: String) -> Outcome {
        let n = (attempts[hex] ?? 0) + 1
        attempts[hex] = n
        if n >= limits.maxAttempts { givenUp.insert(hex) }
        return .failed(why)
    }

    /// The written figure is in the copy.
    public func stored(_ path: String, sha256: [UInt8]) {
        guard accepted[path]?.sha256 == sha256 else { return }
        if stored[path] != sha256 { batchDone += 1 }
        stored[path] = sha256
    }

    /// The copy could not take the figure at `path` (a link or a folder is
    /// in the way, or the disk refused).
    public func storeFailed(_ path: String) { unwritable.insert(path) }

    /// The host will not serve this version (`blob_unavailable`): it
    /// changed on the host, whose next announcement names the new one. The
    /// download stops and waits for that announcement (or, if the file came
    /// back the same, `retryAfterUnavailable`). It counts as a failed
    /// attempt, so a host that keeps refusing a version it still announces
    /// is not asked forever.
    public func unavailable(_ sha256: String, now: Date = Date()) {
        guard accepted.values.contains(where: { CollabBlobs.hex($0.sha256) == sha256 }) else { return }
        if current?.hex == sha256 { current = nil }
        deferred[sha256] = now
        _ = fail(sha256, "unavailable")
    }

    /// The connection was replaced: the hub forgot the wants, so they are
    /// asked again from where the download stands.
    public func connectionReset(now: Date = Date()) {
        guard var d = current else { return }
        d.requested = d.data.count
        d.lastProgress = now
        current = d
    }

    /// A download that has waited `stallTimeout` for asked-for bytes is
    /// asked again (a failed attempt). True if wants should be sent.
    public func tick(now: Date = Date()) -> Bool {
        let retry = deferred.filter { now.timeIntervalSince($0.value) >= Self.retryAfterUnavailable }.keys
        for hex in retry { deferred[hex] = nil }
        guard var d = current, d.requested > d.data.count, now.timeIntervalSince(d.lastProgress) >= limits.stallTimeout else {
            return !retry.isEmpty
        }
        _ = fail(d.hex, "stalled")
        if givenUp.contains(d.hex) {
            current = nil
        } else {
            d.requested = d.data.count
            current = d
        }
        return true
    }

    /// The download in progress, for tests: SHA-256 hex, bytes received,
    /// bytes asked for.
    public var inProgress: (sha256: String, received: Int, requested: Int)? {
        current.map { ($0.hex, $0.data.count, $0.requested) }
    }
}
