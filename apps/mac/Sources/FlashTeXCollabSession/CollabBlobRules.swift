import FlashTeXCollabCore
import Foundation

// Live Share figures (collab-v1 §7.7, proposal §2.6, §10.4). Foundation
// only: the rules, the host's server and the guest's fetcher are tested on
// any platform, without Network or CryptoKit (the SHA-256 is injected).

/// What may be shared as a figure, and the caps on it.
public enum CollabBlobs {
    /// Caps and pacing. The defaults are the contract's (collab-v1 §7.7);
    /// tests use smaller ones.
    public struct Limits: Equatable, Sendable {
        /// Largest figure (proposal §2.6).
        public var maxFileBytes = 50 << 20
        /// Most bytes of figures live in a session at once.
        public var maxTotalBytes = 512 << 20
        /// Most figures in a session at once.
        public var maxFiles = 500
        /// Largest `blob_chunk` the hub sends. A guest refuses one over
        /// `maxChunkBytes`.
        public var chunkBytes = 32 << 10
        public var maxChunkBytes = 64 << 10
        /// What one `blob_want` asks for (guest), and the most it may ask
        /// for (hub).
        public var wantBytes = 64 << 10
        public var maxWantBytes = 1 << 20
        /// Figure bytes a guest has asked for and not yet received. This
        /// bounds the figure data in flight on its connection end to end
        /// (the hub sends nothing unasked), so a text frame waits behind at
        /// most this much.
        public var guestWindowBytes = 128 << 10
        /// Figure bytes the hub keeps in one connection's send queue.
        public var hubSendWindowBytes = 96 << 10
        /// Wants the hub keeps queued per guest, and the bytes they cover.
        public var hubQueuedWants = 8
        public var hubQueuedBytes = 1 << 20
        /// Figure bytes the hub serves one guest per second (token bucket),
        /// and the burst.
        public var servedBytesPerSecond: Double = 32 * 1024 * 1024
        public var servedBurstBytes: Double = 1024 * 1024
        /// Figure bytes the hub serves one participant in a session, and
        /// that a guest takes in a session.
        public var maxServedBytes: Int64 = 2 << 30
        public var maxReceivedBytes: Int64 = 2 << 30
        /// A download that makes no progress this long is asked for again;
        /// after `maxAttempts` failures (a wrong hash, a stall) the guest
        /// gives that figure up until the host announces another version.
        public var stallTimeout: TimeInterval = 15
        public var maxAttempts = 3
        /// The host's walk of the project stops after this many entries or
        /// this depth.
        public var scanMaxEntries = 20_000
        public var scanMaxDepth = 16

        public init() {}
    }

    /// The image formats pdfTeX's graphics driver includes (pdftex.def):
    /// PDF, PNG, JPEG, JBIG2 and MetaPost output. Not EPS or SVG: pdfTeX
    /// cannot include them, they are converted by external programs
    /// (Ghostscript, Inkscape) that sessions never run (shell escape off),
    /// and a converted `-eps-converted-to.pdf` is shared as a PDF.
    public static let mediaTypes: [String: String] = [
        "pdf": "application/pdf", "png": "image/png", "jpg": "image/jpeg", "jpeg": "image/jpeg",
        "jbig2": "image/jbig2", "jb2": "image/jbig2", "mps": "application/postscript",
    ]

    /// Top-level folders never shared (as for text sources): build output
    /// and dependencies.
    public static let skippedTopFolders: Set<String> = ["build", "out", "output", "node_modules"]

    /// Folders macOS shows as single files (bundles), never walked.
    public static let packageExtensions: Set<String> = ["app", "bundle", "framework", "plugin", "xcodeproj", "xcworkspace",
                                                        "photoslibrary", "key", "pages", "numbers", "graffle"]

    /// The extension of the last segment, lowercased ("" if none).
    public static func pathExtension(_ path: String) -> String {
        let name = path.split(separator: "/").last.map(String.init) ?? path
        guard let dot = name.lastIndex(of: "."), dot != name.startIndex else { return "" }
        return name[name.index(after: dot)...].lowercased()
    }

    public static func mediaType(forPath path: String) -> String? { mediaTypes[pathExtension(path)] }

    /// The segments of `path` when it may name a figure: a valid collab-v1
    /// path (`FileMap.isValidPath`, over UTF-8 bytes), no segment starting
    /// with `.`, and an image extension (so never `.tex`, `.toml` or a
    /// program). Nil otherwise. The same rules as P1's text sources.
    public static func safeParts(_ path: String) -> [String]? {
        guard FileMap.isValidPath(path) else { return nil }
        let parts = path.split(separator: "/", omittingEmptySubsequences: false).map(String.init)
        guard !parts.contains(where: { $0.hasPrefix(".") }), mediaType(forPath: path) != nil else { return nil }
        return parts
    }

    /// Case- and normalisation-insensitive identity of a path, as APFS
    /// compares names: `Fig.PNG` and `fig.png`, or NFC and NFD spellings,
    /// are one file there.
    public static func foldedKey(_ path: String) -> String {
        path.precomposedStringWithCanonicalMapping.folding(options: [.caseInsensitive], locale: nil)
    }

    /// Whether `path` is the main document's own output, compared as APFS
    /// does: `main.pdf` next to `main.tex` or at the project's top (where a
    /// compile run from there writes it), or the job name's PDF.
    public static func isBuildOutput(_ path: String, main: String, jobName: String?) -> Bool {
        var stem = main
        if let dot = main.lastIndex(of: "."), !main[dot...].contains("/") { stem = String(main[..<dot]) }
        var outputs = [stem + ".pdf"]
        if let slash = stem.lastIndex(of: "/") { outputs.append(String(stem[stem.index(after: slash)...]) + ".pdf") }
        if let jobName, !jobName.isEmpty { outputs.append(jobName + ".pdf") }
        let key = foldedKey(path)
        return outputs.contains { foldedKey($0) == key }
    }

    /// Lowercase hex, as `blob_want` carries a SHA-256.
    public static func hex(_ bytes: [UInt8]) -> String {
        let digits = Array("0123456789abcdef".utf8)
        var out: [UInt8] = []
        out.reserveCapacity(bytes.count * 2)
        for b in bytes { out.append(digits[Int(b >> 4)]); out.append(digits[Int(b & 0xF)]) }
        return String(decoding: out, as: UTF8.self)
    }

    /// A SHA-256 from exactly 64 lowercase hex digits, else nil.
    public static func parseSHA256(_ s: String) -> [UInt8]? {
        let u = Array(s.utf8)
        guard u.count == 64 else { return nil }
        func nibble(_ c: UInt8) -> UInt8? {
            switch c {
            case UInt8(ascii: "0")...UInt8(ascii: "9"): return c - UInt8(ascii: "0")
            case UInt8(ascii: "a")...UInt8(ascii: "f"): return c - UInt8(ascii: "a") + 10
            default: return nil
            }
        }
        var out: [UInt8] = []
        out.reserveCapacity(32)
        var i = 0
        while i < 64 {
            guard let hi = nibble(u[i]), let lo = nibble(u[i + 1]) else { return nil }
            out.append(hi << 4 | lo)
            i += 2
        }
        return out
    }

    /// `error.code` the hub answers a `blob_want` it will not serve with
    /// (its `sha256` names the figure); the guest drops that version.
    public static let unavailableCode = "blob_unavailable"
}
