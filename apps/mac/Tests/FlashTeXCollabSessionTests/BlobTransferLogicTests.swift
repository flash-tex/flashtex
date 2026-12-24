import FlashTeXCollabCore
@testable import FlashTeXCollabSession
import Foundation
import XCTest

/// Live Share figures without a network (collab-v1 §7.7): the path rules,
/// the link-free file operations, the host's scan and server, the guest's
/// fetcher, and the two wired together through a hub and a guest session's
/// file maps. Foundation only, so it also runs on Linux; the hash is
/// injected (a stand-in here, SHA-256 in the app). Not main-actor as a
/// class (swift-corelibs-xctest cannot run such a class's tests); the two
/// tests that hold sessions assume the main actor, which runs them.
final class BlobTransferLogicTests: XCTestCase {
    private var temp: URL!

    override func setUp() async throws {
        temp = FileManager.default.temporaryDirectory.appendingPathComponent("blobs-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: temp, withIntermediateDirectories: true)
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: temp)
    }

    /// 32 bytes from FNV-1a under four seeds: a stand-in for SHA-256 that
    /// any change of content changes.
    static func hash(_ b: [UInt8]) -> [UInt8] {
        var out: [UInt8] = []
        for seed in 0..<4 as Range<UInt64> {
            var h: UInt64 = 0xcbf29ce484222325 ^ (seed &* 0x9E3779B97F4A7C15)
            for x in b { h = (h ^ UInt64(x)) &* 0x100000001b3 }
            h ^= UInt64(b.count)
            for _ in 0..<8 { out.append(UInt8(truncatingIfNeeded: h)); h >>= 8 }
        }
        return out
    }

    private func dir(_ name: String) throws -> URL {
        let u = temp.appendingPathComponent(name)
        try FileManager.default.createDirectory(at: u, withIntermediateDirectories: true)
        return u
    }

    private func put(_ bytes: [UInt8], _ root: URL, _ path: String) throws {
        let u = root.appendingPathComponent(path)
        try FileManager.default.createDirectory(at: u.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(bytes).write(to: u)
    }

    private func bytes(_ n: Int, seed: UInt8 = 1) -> [UInt8] { (0..<n).map { UInt8(truncatingIfNeeded: $0 &* 31 &+ Int(seed)) } }

    private func withRoot<T>(_ url: URL, _ body: (Int32) throws -> T) throws -> T {
        let fd = CollabBlobFiles.openRoot(url)
        XCTAssertGreaterThanOrEqual(fd, 0)
        defer { close(fd) }
        return try body(fd)
    }

    // MARK: Rules

    func testOnlyImagePathsUnderTheP1RulesAreFigures() {
        for ok in ["figs/a.png", "A.PDF", "x.jpeg", "y.JPG", "z.jb2", "plot.jbig2", "mp/fig-1.mps", "Café/é.png", "a (conflict 01-2).pdf"] {
            XCTAssertNotNil(CollabBlobs.safeParts(ok), ok)
        }
        for bad in ["a.tex", "flashtex.toml", "a.eps", "a.svg", "run.sh", "a.png.command", "../a.png", "/abs/a.png", "a/../b.png",
                    "./a.png", ".hidden.png", "dir/.x/a.png", ".git/a.png", "a\\b.png", "", "a//b.png", "../\u{301}a.png",
                    "a\u{0}.png", "png", "a.", String(repeating: "x/", count: 600) + "a.png"] {
            XCTAssertNil(CollabBlobs.safeParts(bad), bad)
        }
        XCTAssertEqual(CollabBlobs.mediaType(forPath: "a/B.JPEG"), "image/jpeg")
        XCTAssertEqual(CollabBlobs.foldedKey("Fig/Cafe\u{301}.PNG"), CollabBlobs.foldedKey("fig/caf\u{e9}.png"))
    }

    func testTheMainDocumentsOwnPDFIsBuildOutput() {
        XCTAssertTrue(CollabBlobs.isBuildOutput("main.pdf", main: "main.tex", jobName: nil))
        XCTAssertTrue(CollabBlobs.isBuildOutput("Main.PDF", main: "main.tex", jobName: nil))
        XCTAssertTrue(CollabBlobs.isBuildOutput("thesis/main.pdf", main: "thesis/main.tex", jobName: nil))
        XCTAssertTrue(CollabBlobs.isBuildOutput("main.pdf", main: "thesis/main.tex", jobName: nil))
        XCTAssertTrue(CollabBlobs.isBuildOutput("final.pdf", main: "main.tex", jobName: "final"))
        XCTAssertFalse(CollabBlobs.isBuildOutput("figs/main.pdf", main: "main.tex", jobName: nil))
        XCTAssertFalse(CollabBlobs.isBuildOutput("tikz.pdf", main: "main.tex", jobName: nil), "a standalone figure's PDF is a figure")
    }

    func testSHA256Hex() {
        let h = Self.hash([1, 2, 3])
        XCTAssertEqual(CollabBlobs.parseSHA256(CollabBlobs.hex(h)), h)
        XCTAssertNil(CollabBlobs.parseSHA256(CollabBlobs.hex(h).uppercased()))
        XCTAssertNil(CollabBlobs.parseSHA256(String(CollabBlobs.hex(h).dropLast())))
        XCTAssertNil(CollabBlobs.parseSHA256(String(repeating: "g", count: 64)))
    }

    // MARK: Files

    func testWriteIsLinkFreeAndNeverExecutable() throws {
        let root = try dir("copy"), outside = try dir("outside")
        try withRoot(root) { fd in
            XCTAssertTrue(try CollabBlobFiles.write([1, 2, 3], rootFD: fd, path: "figs/deep/a.png"))
            XCTAssertEqual(try Data(contentsOf: root.appendingPathComponent("figs/deep/a.png")), Data([1, 2, 3]))
            let mode = try FileManager.default.attributesOfItem(atPath: root.appendingPathComponent("figs/deep/a.png").path)[.posixPermissions] as? Int
            XCTAssertEqual(mode, 0o644)
            // A folder that is a link, a target that is a link or a folder: refused, nothing written outside.
            try FileManager.default.createSymbolicLink(at: root.appendingPathComponent("linked"), withDestinationURL: outside)
            XCTAssertFalse(try CollabBlobFiles.write([9], rootFD: fd, path: "linked/a.png"))
            try FileManager.default.createSymbolicLink(at: root.appendingPathComponent("l.png"), withDestinationURL: outside.appendingPathComponent("t.png"))
            XCTAssertFalse(try CollabBlobFiles.write([9], rootFD: fd, path: "l.png"))
            try FileManager.default.createDirectory(at: root.appendingPathComponent("d.png"), withIntermediateDirectories: true)
            XCTAssertFalse(try CollabBlobFiles.write([9], rootFD: fd, path: "d.png"))
            for bad in ["main.tex", "flashtex.toml", "../x.png", ".x.png", "a/../../x.png", "/tmp/x.png", "x.sh"] {
                XCTAssertFalse(try CollabBlobFiles.write([9], rootFD: fd, path: bad), bad)
            }
            XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: outside.path), [])
            // A replace keeps no temporary file behind.
            XCTAssertTrue(try CollabBlobFiles.write([4, 5], rootFD: fd, path: "figs/deep/a.png"))
            XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: root.appendingPathComponent("figs/deep").path), ["a.png"])
        }
    }

    func testRemoveTakesOnlyARegularFileReachedWithoutALink() throws {
        let root = try dir("copy"), outside = try dir("outside")
        try put([1], outside, "t.png")
        try put([1], root, "a.png")
        try FileManager.default.createSymbolicLink(at: root.appendingPathComponent("l.png"), withDestinationURL: outside.appendingPathComponent("t.png"))
        try FileManager.default.createSymbolicLink(at: root.appendingPathComponent("ld"), withDestinationURL: outside)
        try withRoot(root) { fd in
            XCTAssertTrue(CollabBlobFiles.remove(rootFD: fd, path: "a.png"))
            XCTAssertFalse(CollabBlobFiles.remove(rootFD: fd, path: "l.png"))
            XCTAssertTrue(CollabBlobFiles.remove(rootFD: fd, path: "ld/t.png"), "through a link: nothing there for us")
            XCTAssertTrue(CollabBlobFiles.remove(rootFD: fd, path: "missing.png"))
        }
        XCTAssertTrue(FileManager.default.fileExists(atPath: outside.appendingPathComponent("t.png").path))
        XCTAssertFalse(FileManager.default.fileExists(atPath: root.appendingPathComponent("a.png").path))
    }

    func testReadServesOnlyTheFileThatWasHashed() throws {
        let root = try dir("project"), outside = try dir("outside")
        try put(bytes(1000), root, "a.png")
        try put(bytes(10), outside, "s.png")
        try withRoot(root) { fd in
            let (data, id) = try XCTUnwrap(CollabBlobFiles.readWhole(rootFD: fd, path: "a.png", maxBytes: 1 << 20))
            XCTAssertEqual(data, bytes(1000))
            XCTAssertEqual(CollabBlobFiles.read(rootFD: fd, path: "a.png", offset: 10, length: 5, expect: id), .data(Array(bytes(1000)[10..<15])))
            XCTAssertEqual(CollabBlobFiles.read(rootFD: fd, path: "a.png", offset: 999, length: 5, expect: id), .changed, "past the end")
            XCTAssertNil(CollabBlobFiles.readWhole(rootFD: fd, path: "a.png", maxBytes: 999), "over the cap")
            // Rewritten (same size): another file now.
            Thread.sleep(forTimeInterval: 0.01)
            try put(bytes(1000, seed: 7), root, "a.png")
            XCTAssertEqual(CollabBlobFiles.read(rootFD: fd, path: "a.png", offset: 0, length: 5, expect: id), .changed)
            // Replaced by a link, or reached through one: never read.
            try FileManager.default.removeItem(at: root.appendingPathComponent("a.png"))
            try FileManager.default.createSymbolicLink(at: root.appendingPathComponent("a.png"), withDestinationURL: outside.appendingPathComponent("s.png"))
            XCTAssertNil(CollabBlobFiles.readWhole(rootFD: fd, path: "a.png", maxBytes: 1 << 20))
            try FileManager.default.createSymbolicLink(at: root.appendingPathComponent("ld"), withDestinationURL: outside)
            XCTAssertNil(CollabBlobFiles.readWhole(rootFD: fd, path: "ld/s.png", maxBytes: 1 << 20))
            XCTAssertNil(CollabBlobFiles.readWhole(rootFD: fd, path: "../outside/s.png", maxBytes: 1 << 20))
        }
    }

    func testScanFindsFiguresAsTextSourcesAreFoundAndReportsWhatItLeavesOut() throws {
        let root = try dir("project"), outside = try dir("outside")
        try put(bytes(10), root, "figs/a.png")
        try put(bytes(20), root, "figs/b.PDF")
        try put(bytes(30), root, "c.jpg")
        try put(bytes(10), root, "main.pdf") // the document's own output
        try put(bytes(10), root, "chapter.tex")
        try put(bytes(10), root, "x.eps")
        try put(bytes(10), root, ".hidden/h.png")
        try put(bytes(10), root, ".dot.png")
        try put(bytes(10), root, "build/out.png")
        try put(bytes(10), root, "deep/build/kept.png")
        try put(bytes(10), root, "App.app/icon.png")
        try put([], root, "empty.png")
        try put(bytes(10), outside, "secret.png")
        try FileManager.default.createSymbolicLink(at: root.appendingPathComponent("link.png"), withDestinationURL: outside.appendingPathComponent("secret.png"))
        try FileManager.default.createSymbolicLink(at: root.appendingPathComponent("linkdir"), withDestinationURL: outside)
        try put(bytes(5000), root, "huge.png")
        try put(bytes(10), root, "Twin.png")
        try put(bytes(10), root, "twin.png") // a case twin on a case-sensitive disk (one file on APFS)
        let caseSensitive = try FileManager.default.contentsOfDirectory(atPath: root.path).contains("twin.png")
        var limits = CollabBlobs.Limits()
        limits.maxFileBytes = 4000
        try withRoot(root) { fd in
            let s = CollabBlobFiles.scan(rootFD: fd, main: "main.tex", jobName: nil, limits: limits, hash: Self.hash)
            XCTAssertEqual(s.files.map(\.path), ["Twin.png", "c.jpg", "deep/build/kept.png", "figs/a.png", "figs/b.PDF"])
            XCTAssertEqual(s.files.first { $0.path == "figs/b.PDF" }?.mediaType, "application/pdf")
            XCTAssertEqual(s.files.first { $0.path == "c.jpg" }?.sha256, Self.hash(bytes(30)))
            XCTAssertEqual(s.leftOut, [.init(path: "huge.png", reason: .tooLarge(5000))]
                           + (caseSensitive ? [.init(path: "twin.png", reason: .twin("Twin.png"))] : []))
            XCTAssertTrue(s.leftOut[0].description.hasPrefix("huge.png ("))
            XCTAssertFalse(s.truncated)
        }
    }

    func testScanCapsCountAndTotalAndReusesUnchangedHashes() throws {
        let root = try dir("project")
        for i in 0..<5 { try put(bytes(100, seed: UInt8(i)), root, "f\(i).png") }
        var limits = CollabBlobs.Limits()
        limits.maxFiles = 3
        var hashed = 0
        let counting: ([UInt8]) -> [UInt8] = { hashed += 1; return Self.hash($0) }
        try withRoot(root) { fd in
            let s = CollabBlobFiles.scan(rootFD: fd, main: "main.tex", jobName: nil, limits: limits, hash: counting)
            XCTAssertEqual(s.files.map(\.path), ["f0.png", "f1.png", "f2.png"])
            XCTAssertEqual(s.leftOut.map(\.reason), [.tooMany, .tooMany])
            XCTAssertEqual(hashed, 3)
            limits.maxFiles = 10
            limits.maxTotalBytes = 250
            let previous = Dictionary(uniqueKeysWithValues: s.files.map { ($0.path, $0) })
            Thread.sleep(forTimeInterval: 0.01)
            try put(bytes(100, seed: 9), root, "f1.png")
            let t = CollabBlobFiles.scan(rootFD: fd, main: "main.tex", jobName: nil, previous: previous, limits: limits, hash: counting)
            XCTAssertEqual(t.files.map(\.path), ["f0.png", "f1.png"])
            XCTAssertEqual(t.files[1].sha256, Self.hash(bytes(100, seed: 9)))
            XCTAssertEqual(t.leftOut.map(\.reason), [.overTotal, .overTotal, .overTotal])
            XCTAssertEqual(hashed, 4, "only the changed file is hashed again")
            let u = CollabBlobFiles.scan(rootFD: fd, main: "main.tex", jobName: nil, reserved: [CollabBlobs.foldedKey("F0.PNG")],
                                         previous: previous, limits: limits, hash: counting)
            XCTAssertEqual(u.leftOut.first, .init(path: "f0.png", reason: .twin(CollabBlobs.foldedKey("F0.PNG"))))
        }
    }

    // MARK: Server

    private func entry(_ path: String, _ data: [UInt8]) -> CollabBlobServer.Entry {
        .init(path: path, sha256: Self.hash(data), bytes: data.count,
              identity: .init(device: 1, inode: 1, size: Int64(data.count), mtimeSeconds: 0, mtimeNanoseconds: 0))
    }

    func testServerServesOnlyItsManifestByHashWithinBounds() {
        var limits = CollabBlobs.Limits()
        limits.chunkBytes = 100
        limits.hubQueuedWants = 2
        limits.maxServedBytes = 1000
        let data = bytes(450)
        let s = CollabBlobServer(limits: limits) { e, off, n in .data(Array(data[off..<off + n])) }
        let e = entry("a.png", data)
        s.publish([e])
        let hex = CollabBlobs.hex(e.sha256)
        XCTAssertEqual(s.want(1, .init(sha256: CollabBlobs.hex(Self.hash([0])), offset: 0, length: 10)), .notShared)
        XCTAssertEqual(s.want(1, .init(sha256: "a.png", offset: 0, length: 10)), .notShared, "never by path")
        XCTAssertEqual(s.want(1, .init(sha256: "../../etc/passwd", offset: 0, length: 10)), .notShared)
        XCTAssertEqual(s.want(1, .init(sha256: hex, offset: 450, length: 1)), .badRange)
        XCTAssertEqual(s.want(1, .init(sha256: hex, offset: 0, length: 0)), .badRange)
        XCTAssertEqual(s.want(1, .init(sha256: hex, offset: 400, length: 51)), .badRange)
        XCTAssertEqual(s.want(1, .init(sha256: hex, offset: UInt64.max, length: 2)), .badRange)
        XCTAssertEqual(s.want(1, .init(sha256: hex, offset: 0, length: UInt64(limits.maxWantBytes) + 1)), .badRange)
        XCTAssertNil(s.want(1, .init(sha256: hex, offset: 0, length: 250)))
        XCTAssertNil(s.want(1, .init(sha256: hex, offset: 250, length: 200)))
        XCTAssertEqual(s.want(1, .init(sha256: hex, offset: 0, length: 1)), .busy)
        var got: [UInt8] = []
        var offsets: [UInt64] = []
        while case let .chunk(sha, off, d) = s.next(1) {
            XCTAssertEqual(sha, e.sha256)
            XCTAssertLessThanOrEqual(d.count, 100)
            offsets.append(off)
            got += d
        }
        XCTAssertEqual(got, data)
        XCTAssertEqual(offsets, [0, 100, 200, 250, 350])
        XCTAssertEqual(s.next(1), .idle)
        XCTAssertEqual(s.next(2), .idle, "nothing for a participant that asked nothing")
        XCTAssertEqual(s.served(1), 450)
        XCTAssertNil(s.want(1, .init(sha256: hex, offset: 0, length: 450)))
        while case .chunk = s.next(1) {}
        XCTAssertEqual(s.served(1), 900)
        XCTAssertEqual(s.want(1, .init(sha256: hex, offset: 0, length: 200)), .overBudget, "1000 bytes per session")
        s.disconnected(1)
        XCTAssertFalse(s.hasWork(1))
        XCTAssertEqual(s.want(1, .init(sha256: hex, offset: 0, length: 200)), .overBudget, "the total outlives the connection")
    }

    func testServerPacesByTokenBucket() {
        var limits = CollabBlobs.Limits()
        limits.chunkBytes = 100
        limits.servedBytesPerSecond = 1000
        limits.servedBurstBytes = 200
        let data = bytes(1000)
        let s = CollabBlobServer(limits: limits) { _, off, n in .data(Array(data[off..<off + n])) }
        let e = entry("a.png", data)
        s.publish([e])
        let t0 = Date()
        XCTAssertNil(s.want(1, .init(sha256: CollabBlobs.hex(e.sha256), offset: 0, length: 1000), now: t0))
        guard case .chunk = s.next(1, now: t0), case .chunk = s.next(1, now: t0) else { return XCTFail("burst") }
        guard case let .wait(t) = s.next(1, now: t0) else { return XCTFail("paced") }
        XCTAssertEqual(t, 0.1, accuracy: 0.001)
        guard case .chunk = s.next(1, now: t0.addingTimeInterval(0.1)) else { return XCTFail("refilled") }
    }

    func testServerStopsServingAFileThatChangedUnderIt() {
        var limits = CollabBlobs.Limits()
        limits.chunkBytes = 100
        let data = bytes(300)
        var changed = false
        let s = CollabBlobServer(limits: limits) { _, off, n in changed ? .changed : .data(Array(data[off..<off + n])) }
        var stale = 0
        s.onStale = { stale += 1 }
        let e = entry("a.png", data), other = entry("b.png", bytes(50))
        s.publish([e, other])
        let hex = CollabBlobs.hex(e.sha256)
        XCTAssertNil(s.want(1, .init(sha256: hex, offset: 0, length: 300)))
        XCTAssertNil(s.want(2, .init(sha256: hex, offset: 0, length: 300)))
        XCTAssertNil(s.want(2, .init(sha256: CollabBlobs.hex(other.sha256), offset: 0, length: 50)))
        guard case .chunk = s.next(1) else { return XCTFail() }
        changed = true
        XCTAssertEqual(s.next(1), .unavailable(sha256: hex))
        XCTAssertEqual(stale, 1)
        XCTAssertEqual(s.next(1), .idle)
        XCTAssertEqual(s.want(1, .init(sha256: hex, offset: 100, length: 100)), .notShared, "until hashed again")
        changed = false
        guard case let .chunk(sha, _, _) = s.next(2) else { return XCTFail("the other guest's other figure") }
        XCTAssertEqual(sha, other.sha256)
        // A republished manifest without a figure drops what was queued for it.
        XCTAssertNil(s.want(2, .init(sha256: CollabBlobs.hex(other.sha256), offset: 0, length: 50)))
        s.publish([])
        XCTAssertEqual(s.next(2), .idle)
    }

    // MARK: Fetcher

    private func blob(_ data: [UInt8]) -> BlobRef { BlobRef(sha256: Self.hash(data), bytes: UInt64(data.count), mediaType: "image/png") }

    func testFetcherTakesOnlyValidFiguresWithinTheCaps() {
        var limits = CollabBlobs.Limits()
        limits.maxFileBytes = 1000
        limits.maxFiles = 3
        limits.maxTotalBytes = 1500
        let f = CollabBlobFetcher(limits: limits, hash: Self.hash)
        let ok = blob(bytes(400))
        let gone = f.update(announced: [
            ("a.png", ok), ("b.pdf", blob(bytes(500))), ("main.tex", ok), ("flashtex.toml", ok), ("../x.png", ok), ("/etc/x.png", ok),
            (".git/x.png", ok), ("dir/.x.png", ok), ("x.eps", ok), ("Main.PNG", ok), ("A.PNG", ok), ("big.png", blob(bytes(1001))),
            ("zero.png", BlobRef(sha256: Self.hash([]), bytes: 0, mediaType: "image/png")),
            ("huge.png", BlobRef(sha256: Self.hash([]), bytes: UInt64.max, mediaType: "image/png")),
            ("c.png", blob(bytes(500))), ("d.png", blob(bytes(100))),
        ], reserved: [CollabBlobs.foldedKey("main.png")])
        XCTAssertEqual(gone, [])
        // In path byte order: "A.PNG" comes first, so "a.png" is its twin.
        XCTAssertEqual(Set(f.accepted.keys), ["A.PNG", "b.pdf", "c.png"])
        XCTAssertEqual(Set(f.refused), ["main.tex", "flashtex.toml", "../x.png", "/etc/x.png", ".git/x.png", "dir/.x.png", "x.eps",
                                       "Main.PNG", "a.png", "big.png", "zero.png", "huge.png", "d.png"])
    }

    /// Answers the download in progress from `data` (every range asked
    /// for, in chunks of `chunk`) until it completes or fails.
    private func pump(_ f: CollabBlobFetcher, _ data: [UInt8], chunk: Int = 1000) -> [CollabBlobFetcher.Outcome] {
        var outcomes: [CollabBlobFetcher.Outcome] = []
        while true {
            _ = f.wants()
            guard let p = f.inProgress, p.requested > p.received else { return outcomes }
            var off = p.received
            while off < p.requested {
                let n = min(chunk, p.requested - off)
                let o = f.receive(sha256: CollabBlobs.parseSHA256(p.sha256)!, offset: UInt64(off), data: Array(data[off..<off + n]))
                outcomes.append(o)
                switch o {
                case let .completed(sha, _, paths):
                    for path in paths { f.stored(path, sha256: sha) }
                    return outcomes
                case .failed, .ignored: return outcomes
                case .progress: off += n
                }
            }
        }
    }

    func testFetcherAsksWithinItsWindowAndChecksTheHash() {
        var limits = CollabBlobs.Limits()
        limits.wantBytes = 1000
        limits.guestWindowBytes = 2500
        let f = CollabBlobFetcher(limits: limits, hash: Self.hash)
        let data = bytes(7000)
        _ = f.update(announced: [("a.png", blob(data)), ("copy/a.png", blob(data))], reserved: [])
        let first = f.wants()
        XCTAssertEqual(first.map(\.offset), [0, 1000, 2000])
        XCTAssertEqual(first.map(\.length), [1000, 1000, 500], "never more than the window outstanding")
        XCTAssertEqual(f.wants(), [], "the window is full")
        XCTAssertEqual(f.receive(sha256: Self.hash(data), offset: 0, data: Array(data[0..<1000])), .progress)
        XCTAssertEqual(f.wants().map(\.length), [1000], "as much as was received")
        XCTAssertEqual(f.progress.done, 0)
        XCTAssertEqual(f.progress.total, 2)
        let outcomes = pump(f, data)
        guard case let .completed(sha, got, paths)? = outcomes.last else { return XCTFail("\(outcomes)") }
        XCTAssertEqual(sha, Self.hash(data))
        XCTAssertEqual(got, data)
        XCTAssertEqual(paths, ["a.png", "copy/a.png"], "one download, every path that holds it")
        XCTAssertTrue(f.isIdle)
        XCTAssertEqual(f.progress.done, 2)
        XCTAssertTrue(f.finishBatchIfIdle())
        XCTAssertFalse(f.finishBatchIfIdle(), "once per batch")
    }

    func testFetcherDropsChunksOutOfOrderDuplicatedUnaskedOrForAnotherFigure() {
        var limits = CollabBlobs.Limits()
        limits.wantBytes = 100
        limits.guestWindowBytes = 200
        limits.maxChunkBytes = 150
        let f = CollabBlobFetcher(limits: limits, hash: Self.hash)
        let data = bytes(1000)
        let sha = Self.hash(data)
        _ = f.update(announced: [("a.png", blob(data))], reserved: [])
        _ = f.wants()
        XCTAssertEqual(f.receive(sha256: Self.hash([1]), offset: 0, data: [1]), .ignored, "a figure not asked for")
        XCTAssertEqual(f.receive(sha256: sha, offset: 100, data: Array(data[100..<200])), .ignored, "out of order (a gap)")
        XCTAssertEqual(f.receive(sha256: sha, offset: 0, data: Array(data[0..<100])), .progress)
        XCTAssertEqual(f.receive(sha256: sha, offset: 0, data: Array(data[0..<100])), .ignored, "duplicate")
        XCTAssertEqual(f.receive(sha256: sha, offset: 100, data: []), .ignored, "empty")
        XCTAssertEqual(f.receive(sha256: sha, offset: 100, data: Array(data[100..<300])), .ignored, "over the chunk cap and unasked")
        XCTAssertEqual(f.receive(sha256: sha, offset: 100, data: Array(data[100..<200])), .progress)
        XCTAssertEqual(f.receive(sha256: sha, offset: 200, data: Array(data[200..<250])), .ignored, "not asked for yet")
        XCTAssertEqual(f.ignoredChunks, 6)
        XCTAssertEqual(f.inProgress?.received, 200)
        guard case .completed? = pump(f, data, chunk: 100).last else { return XCTFail() }
    }

    func testFetcherGivesUpAWrongHashAfterItsAttempts() {
        var limits = CollabBlobs.Limits()
        limits.maxAttempts = 2
        let f = CollabBlobFetcher(limits: limits, hash: Self.hash)
        let data = bytes(300), lie = bytes(300, seed: 5)
        _ = f.update(announced: [("a.png", blob(data))], reserved: [])
        XCTAssertEqual(pump(f, lie).last, .failed("the figure's bytes do not match its SHA-256"))
        XCTAssertEqual(f.failedPaths, [])
        XCTAssertEqual(pump(f, lie).last, .failed("the figure's bytes do not match its SHA-256"))
        XCTAssertEqual(f.failedPaths, ["a.png"], "given up after two wrong copies")
        XCTAssertTrue(f.stored.isEmpty, "nothing that failed its hash is handed over")
        XCTAssertTrue(f.isIdle)
        // Another version announced: a fresh start.
        let next = bytes(300, seed: 2)
        _ = f.update(announced: [("a.png", blob(next))], reserved: [])
        guard case .completed? = pump(f, next).last else { return XCTFail() }
        XCTAssertEqual(f.stored["a.png"], Self.hash(next))
    }

    func testFetcherFollowsAFigureThatChangesWhileItIsSent() {
        var limits = CollabBlobs.Limits()
        limits.wantBytes = 100
        limits.guestWindowBytes = 100
        let f = CollabBlobFetcher(limits: limits, hash: Self.hash)
        let v1 = bytes(500), v2 = bytes(600, seed: 3)
        _ = f.update(announced: [("a.png", blob(v1))], reserved: [])
        _ = f.wants()
        XCTAssertEqual(f.receive(sha256: Self.hash(v1), offset: 0, data: Array(v1[0..<100])), .progress)
        // The host regenerated it: the file map announces v2.
        _ = f.update(announced: [("a.png", blob(v2))], reserved: [])
        XCTAssertNil(f.inProgress, "the old version is abandoned")
        XCTAssertEqual(f.receive(sha256: Self.hash(v1), offset: 100, data: Array(v1[100..<200])), .ignored, "late chunks of v1")
        guard case let .completed(sha, data, _)? = pump(f, v2).last else { return XCTFail() }
        XCTAssertEqual(sha, Self.hash(v2))
        XCTAssertEqual(data, v2)
    }

    func testFetcherWaitsAfterUnavailableAndRetriesStalls() {
        var limits = CollabBlobs.Limits()
        limits.stallTimeout = 10
        limits.maxAttempts = 3
        let f = CollabBlobFetcher(limits: limits, hash: Self.hash)
        let data = bytes(100)
        let hex = CollabBlobs.hex(Self.hash(data))
        _ = f.update(announced: [("a.png", blob(data))], reserved: [])
        let t0 = Date()
        XCTAssertEqual(f.wants(now: t0).count, 1)
        f.unavailable(hex, now: t0)
        XCTAssertEqual(f.wants(now: t0), [], "not asked again at once")
        XCTAssertTrue(f.tick(now: t0.addingTimeInterval(3)))
        XCTAssertEqual(f.wants(now: t0.addingTimeInterval(3)).count, 1)
        XCTAssertFalse(f.tick(now: t0.addingTimeInterval(5)))
        XCTAssertTrue(f.tick(now: t0.addingTimeInterval(13)), "stalled")
        XCTAssertEqual(f.wants(now: t0.addingTimeInterval(13)).map(\.offset), [0])
        XCTAssertTrue(f.tick(now: t0.addingTimeInterval(30)))
        XCTAssertEqual(f.failedPaths, ["a.png"], "three failed attempts")
        f.unavailable(CollabBlobs.hex(Self.hash([7])))
        XCTAssertEqual(f.failedPaths, ["a.png"], "an unknown hash changes nothing")
    }

    func testFetcherResumesAfterReconnectAndReportsRemovals() {
        var limits = CollabBlobs.Limits()
        limits.wantBytes = 100
        limits.guestWindowBytes = 200
        let f = CollabBlobFetcher(limits: limits, hash: Self.hash)
        let a = bytes(50), b = bytes(400, seed: 4)
        _ = f.update(announced: [("a.png", blob(a)), ("b.png", blob(b))], reserved: [])
        guard case .completed? = pump(f, a).last else { return XCTFail("smallest first") }
        XCTAssertEqual(f.wants().map(\.offset), [0, 100])
        XCTAssertEqual(f.receive(sha256: Self.hash(b), offset: 0, data: Array(b[0..<100])), .progress)
        f.connectionReset()
        XCTAssertEqual(f.wants().map(\.offset), [100, 200], "asked again from where it stands")
        guard case .completed? = pump(f, b).last else { return XCTFail() }
        XCTAssertEqual(f.update(announced: [("b.png", blob(b))], reserved: []), ["a.png"])
        XCTAssertNil(f.stored["a.png"])
        XCTAssertTrue(f.isIdle)
    }

    func testFetcherStopsAtTheSessionAllowance() {
        var limits = CollabBlobs.Limits()
        limits.maxReceivedBytes = 150
        let f = CollabBlobFetcher(limits: limits, hash: Self.hash)
        let a = bytes(100), b = bytes(100, seed: 9)
        _ = f.update(announced: [("a.png", blob(a)), ("b.png", blob(b))], reserved: [])
        let outcomes = pump(f, a) + pump(f, b)
        XCTAssertEqual(outcomes.last, .failed("the session's figure allowance is used up"))
        XCTAssertTrue(f.exhausted)
        XCTAssertEqual(f.wants(), [])
        XCTAssertEqual(f.failedPaths.count, 1)
    }

    // MARK: End to end, without a network

    /// The host scans a folder and announces it in its file map; the guest's
    /// session receives the file map, the fetcher asks the server, the
    /// chunks are written link-free into the guest's copy. Then the host's
    /// figure changes while it is being sent, one is added and one removed.
    func testHostToGuestThroughFileMapsServerAndFetcher() throws {
        try MainActor.assumeIsolated { try hostToGuest() }
    }

    @MainActor
    private func hostToGuest() throws {
        let project = try dir("project"), copy = try dir("copy")
        try put(bytes(70_000), project, "figs/plot.pdf")
        try put(bytes(900, seed: 2), project, "logo.png")
        try "\\documentclass{article}".write(to: project.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        let hub = CollabSession(role: .hub, replica: 7, name: "Host", colourIndex: 0)
        let guest = CollabSession(role: .guest, replica: 8, name: "Guest", colourIndex: 1)
        try hub.shareFile(path: "main.tex", text: "\\documentclass{article}")
        var wire: [Section] = []
        hub.transmit = { if case let .sections(s) = $0 { wire += s } }
        let hostFD = CollabBlobFiles.openRoot(project), copyFD = CollabBlobFiles.openRoot(copy)
        defer { close(hostFD); close(copyFD) }
        var limits = CollabBlobs.Limits()
        limits.chunkBytes = 4096
        limits.wantBytes = 8192
        limits.guestWindowBytes = 16384
        var scan = CollabBlobFiles.Scan()
        let server = CollabBlobServer(limits: limits) { e, off, n in
            CollabBlobFiles.read(rootFD: hostFD, path: e.path, offset: off, length: n, expect: e.identity)
        }
        var stale = false
        server.onStale = { stale = true }
        func rescan() throws {
            scan = CollabBlobFiles.scan(rootFD: hostFD, main: "main.tex", jobName: nil,
                                        previous: Dictionary(uniqueKeysWithValues: scan.files.map { ($0.path, $0) }), limits: limits, hash: Self.hash)
            XCTAssertEqual(try hub.publishBlobs(scan.files.map { ($0.path, BlobRef(sha256: $0.sha256, bytes: UInt64($0.bytes), mediaType: $0.mediaType)) }), [])
            server.publish(scan.files.map { .init(path: $0.path, sha256: $0.sha256, bytes: $0.bytes, identity: $0.identity) })
            hub.flush()
            XCTAssertEqual(guest.project.receive(wire), [])
            wire = []
        }
        let fetcher = CollabBlobFetcher(limits: limits, hash: Self.hash)
        var written: [String] = []
        func sync() -> [String] {
            fetcher.update(announced: guest.blobFiles.map { ($0.path, $0.blob) }, reserved: [CollabBlobs.foldedKey("main.tex")])
        }
        /// One round trip: every want to the server, every chunk back.
        func round(beforeChunk: (() throws -> Void)? = nil) throws {
            for w in fetcher.wants() { XCTAssertNil(server.want(8, w)) }
            while true {
                switch server.next(8) {
                case let .chunk(sha, off, data):
                    try beforeChunk?()
                    if case let .completed(s, d, paths) = fetcher.receive(sha256: sha, offset: off, data: data) {
                        for p in paths {
                            XCTAssertTrue(try CollabBlobFiles.write(d, rootFD: copyFD, path: p))
                            fetcher.stored(p, sha256: s)
                            written.append(p)
                        }
                    }
                case let .unavailable(sha): fetcher.unavailable(sha)
                case .wait, .idle: return
                }
            }
        }
        try rescan()
        XCTAssertEqual(guest.blobFiles.map(\.path), ["figs/plot.pdf", "logo.png"])
        XCTAssertEqual(guest.textFiles.map(\.path), ["main.tex"], "figures are not text sources")
        XCTAssertEqual(sync(), [])
        for _ in 0..<20 where !fetcher.isIdle { try round() }
        XCTAssertEqual(written, ["logo.png", "figs/plot.pdf"])
        XCTAssertEqual(try Data(contentsOf: copy.appendingPathComponent("figs/plot.pdf")), Data(bytes(70_000)))
        XCTAssertTrue(fetcher.finishBatchIfIdle())

        // The plot is regenerated while it is being sent; a figure is added and the logo removed.
        Thread.sleep(forTimeInterval: 0.01)
        try put(bytes(80_000, seed: 3), project, "figs/plot.pdf")
        try rescan()
        _ = sync()
        var regenerated = false
        try round {
            guard !regenerated else { return }
            regenerated = true
            Thread.sleep(forTimeInterval: 0.01)
            try self.put(self.bytes(81_000, seed: 4), project, "figs/plot.pdf")
        }
        XCTAssertTrue(stale, "the server noticed the file changed under it")
        XCTAssertNotEqual(try Data(contentsOf: copy.appendingPathComponent("figs/plot.pdf")), Data(bytes(80_000, seed: 3)),
                          "no mix of two versions ever lands")
        try FileManager.default.removeItem(at: project.appendingPathComponent("logo.png"))
        try put(bytes(500, seed: 5), project, "new.jpg")
        try rescan()
        for gone in sync() { XCTAssertTrue(CollabBlobFiles.remove(rootFD: copyFD, path: gone)) }
        for _ in 0..<40 where !fetcher.isIdle {
            _ = fetcher.tick(now: Date().addingTimeInterval(4))
            try round()
        }
        XCTAssertEqual(try Data(contentsOf: copy.appendingPathComponent("figs/plot.pdf")), Data(bytes(81_000, seed: 4)))
        XCTAssertEqual(try Data(contentsOf: copy.appendingPathComponent("new.jpg")), Data(bytes(500, seed: 5)))
        XCTAssertFalse(FileManager.default.fileExists(atPath: copy.appendingPathComponent("logo.png").path))
        XCTAssertEqual(guest.project.files.digest, hub.project.files.digest)
        XCTAssertTrue(fetcher.failedPaths.isEmpty)
    }

    /// A guest session refuses to publish; the hub reuses an entry when a
    /// path comes back.
    func testPublishIsTheHubsAndReusesEntries() throws {
        try MainActor.assumeIsolated { try publishReusesEntries() }
    }

    @MainActor
    private func publishReusesEntries() throws {
        let guest = CollabSession(role: .guest, replica: 8, name: "G", colourIndex: 1)
        XCTAssertThrowsError(try guest.publishBlobs([("a.png", blob([1]))]))
        let hub = CollabSession(role: .hub, replica: 7, name: "H", colourIndex: 0)
        try hub.publishBlobs([("a.png", blob([1])), ("b.png", blob([2]))])
        XCTAssertEqual(hub.project.files.count, 2)
        try hub.publishBlobs([("b.png", blob([2]))])
        XCTAssertEqual(hub.blobFiles.map(\.path), ["b.png"])
        try hub.publishBlobs([("a.png", blob([3])), ("b.png", blob([2]))])
        XCTAssertEqual(hub.project.files.count, 2, "a path that comes back reuses its entry")
        XCTAssertEqual(hub.blobFiles.first { $0.path == "a.png" }?.blob.sha256, Self.hash([3]))
    }
}
