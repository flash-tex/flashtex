import FlashTeXCollabCore
@testable import FlashTeXCollabSession
import Foundation
import Network
import XCTest

/// Figures over real loopback TLS (collab-v1 §7.7): the hub announces a
/// folder's figures in the file map and serves them by SHA-256; guests
/// (editors and viewers) fetch them into a copy, follow changes, and stay
/// safe against a hub that lies and a guest that asks for what it may not
/// have. Older peers (no server, or a guest that never asks) keep working.
@MainActor
final class SessionBlobTests: XCTestCase {
    private var temp: URL!
    private var fds: [Int32] = []

    override func setUp() async throws {
        temp = FileManager.default.temporaryDirectory.appendingPathComponent("session-blobs-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: temp, withIntermediateDirectories: true)
    }

    override func tearDown() async throws {
        for fd in fds { close(fd) }
        fds = []
        try? FileManager.default.removeItem(at: temp)
    }

    private func folder(_ name: String) throws -> (URL, Int32) {
        let u = temp.appendingPathComponent(name)
        try FileManager.default.createDirectory(at: u, withIntermediateDirectories: true)
        let fd = CollabBlobFiles.openRoot(u)
        XCTAssertGreaterThanOrEqual(fd, 0)
        fds.append(fd)
        return (u, fd)
    }

    private func put(_ bytes: [UInt8], _ root: URL, _ path: String) throws {
        let u = root.appendingPathComponent(path)
        try FileManager.default.createDirectory(at: u.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data(bytes).write(to: u)
    }

    private func bytes(_ n: Int, seed: UInt8 = 1) -> [UInt8] { (0..<n).map { UInt8(truncatingIfNeeded: $0 &* 131 &+ Int(seed)) } }

    /// The host's side as the app wires it: a server reading `fd` with the
    /// identity check, and a publish of the folder's scan.
    private final class Host {
        let server: CollabBlobServer
        var scan = CollabBlobFiles.Scan()
        var stale = 0
        init(fd: Int32, limits: CollabBlobs.Limits) {
            server = CollabBlobServer(limits: limits) { e, off, n in
                CollabBlobFiles.read(rootFD: fd, path: e.path, offset: off, length: n, expect: e.identity)
            }
        }
    }

    @discardableResult
    private func publish(_ h: Harness, _ host: Host, fd: Int32) throws -> CollabBlobFiles.Scan {
        host.scan = CollabBlobFiles.scan(rootFD: fd, main: "main.tex", jobName: nil, reserved: [CollabBlobs.foldedKey("main.tex")],
                                         previous: Dictionary(uniqueKeysWithValues: host.scan.files.map { ($0.path, $0) }),
                                         limits: host.server.limits, hash: CollabGuest.sha256)
        try h.hubSession.publishBlobs(host.scan.files.map {
            ($0.path, BlobRef(sha256: $0.sha256, bytes: UInt64($0.bytes), mediaType: $0.mediaType))
        })
        host.server.publish(host.scan.files.map { .init(path: $0.path, sha256: $0.sha256, bytes: $0.bytes, identity: $0.identity) })
        h.hubSession.flush()
        return host.scan
    }

    private func hosting(_ limits: CollabBlobs.Limits = .init()) throws -> (Harness, Host, URL, Int32) {
        let h = try Harness(text: "\\documentclass{article}\n")
        let (project, fd) = try folder("project")
        let host = Host(fd: fd, limits: limits)
        host.server.onStale = { [unowned self, unowned host, unowned h] in
            host.stale += 1
            _ = try? self.publish(h, host, fd: fd)
        }
        h.hub.blobServer = host.server
        try h.start(self)
        return (h, host, project, fd)
    }

    private final class Counter { var n = 0 }

    /// A joined guest taking figures into a copy folder.
    private func taking(_ g: CollabGuest, copy: Int32, batches: Counter? = nil) {
        g.storeBlob = { path, data in (try? CollabBlobFiles.write(data, rootFD: copy, path: path)) ?? false }
        g.removeBlob = { path in CollabBlobFiles.remove(rootFD: copy, path: path) }
        g.onBlobBatch = { batches?.n += 1 }
        g.enableBlobs(reserved: [CollabBlobs.foldedKey("main.tex")])
    }

    private func contents(_ root: URL, _ path: String) -> [UInt8]? {
        (try? Data(contentsOf: root.appendingPathComponent(path))).map { Array($0) }
    }

    func testGuestsReceiveFiguresAndFollowTheirChanges() throws {
        let (h, host, project, fd) = try hosting()
        try put(bytes(300_000), project, "figs/plot.pdf")
        try put(bytes(2_000, seed: 2), project, "logo.png")
        try put(bytes(10, seed: 3), project, "main.pdf") // the document's own output
        try publish(h, host, fd: fd)
        let (copy, copyFD) = try folder("copy")
        let g = h.guest(name: "Bob")
        let s = try XCTUnwrap(join(g))
        let batches = Counter()
        taking(g, copy: copyFD, batches: batches)
        waitUntil(10, "figures") { self.contents(copy, "figs/plot.pdf") == self.bytes(300_000) && self.contents(copy, "logo.png") != nil }
        XCTAssertEqual(contents(copy, "logo.png"), bytes(2_000, seed: 2))
        XCTAssertNil(contents(copy, "main.pdf"), "build output is not a figure")
        XCTAssertEqual(s.textFiles.map(\.path), ["main.tex"])
        waitUntil(5, "batch") { batches.n == 1 }
        XCTAssertEqual(g.blobs.progress.total, 0)

        // Regenerated, added, removed on the host.
        Thread.sleep(forTimeInterval: 0.01)
        try put(bytes(310_000, seed: 4), project, "figs/plot.pdf")
        try put(bytes(5_000, seed: 5), project, "new.jpg")
        try FileManager.default.removeItem(at: project.appendingPathComponent("logo.png"))
        try publish(h, host, fd: fd)
        waitUntil(10, "changes") {
            self.contents(copy, "figs/plot.pdf") == self.bytes(310_000, seed: 4) && self.contents(copy, "new.jpg") == self.bytes(5_000, seed: 5)
                && self.contents(copy, "logo.png") == nil
        }
        waitUntil(5, "one more batch") { batches.n == 2 }
        XCTAssertTrue(g.blobs.failedPaths.isEmpty)
        g.leave(); h.hub.stop()
    }

    func testViewersReceiveFigures() throws {
        let (h, host, project, fd) = try hosting()
        h.decision = .allowView
        try put(bytes(40_000), project, "a.png")
        try publish(h, host, fd: fd)
        let (copy, copyFD) = try folder("copy")
        let g = h.guest(name: "Viewer")
        _ = try XCTUnwrap(join(g))
        taking(g, copy: copyFD)
        waitUntil(10, "figure") { self.contents(copy, "a.png") == self.bytes(40_000) }
        g.leave(); h.hub.stop()
    }

    /// Text never waits for a figure: with the hub paced to 2 MiB/s, a 4 MiB
    /// figure takes about two seconds; an edit made during it arrives at
    /// once, long before the figure is whole.
    func testTextIsNotHeldBehindAFigure() throws {
        var limits = CollabBlobs.Limits()
        limits.servedBytesPerSecond = 2 * 1024 * 1024
        limits.servedBurstBytes = 64 * 1024
        let (h, host, project, fd) = try hosting(limits)
        try put(bytes(4 << 20), project, "big.pdf")
        try publish(h, host, fd: fd)
        let (copy, copyFD) = try folder("copy")
        let g = h.guest(name: "Bob")
        let s = try XCTUnwrap(join(g))
        taking(g, copy: copyFD)
        waitUntil(5, "figure under way") { (g.blobs.inProgress?.received ?? 0) > 256 * 1024 }
        let b = try XCTUnwrap(h.hubSession.binding(for: h.file))
        let t0 = Date()
        b.localReplace(0..<0, with: "% typed\n")
        waitUntil(5, "text") { s.text(of: h.file)?.hasPrefix("% typed\n") == true }
        let latency = Date().timeIntervalSince(t0)
        XCTAssertLessThan(latency, 0.25, "an edit waits behind at most a window of figure data")
        XCTAssertNil(contents(copy, "big.pdf"), "the figure is still arriving")
        waitUntil(15, "figure") { self.contents(copy, "big.pdf")?.count == 4 << 20 }
        g.leave(); h.hub.stop()
    }

    /// The hub serves only figures on its manifest, by SHA-256: a guest
    /// asking for another hash, a path, or a range outside the figure gets
    /// `blob_unavailable` and no bytes.
    func testHubServesOnlyItsManifest() throws {
        let (h, host, project, fd) = try hosting()
        try put(bytes(1_000), project, "a.png")
        try "secret".write(to: project.appendingPathComponent("notes.tex"), atomically: true, encoding: .utf8)
        try publish(h, host, fd: fd)
        let g = h.guest(name: "Mallory")
        _ = try XCTUnwrap(join(g))
        let c = try XCTUnwrap(g.connection)
        var got: [CollabMessage] = []
        let prev = c.onMessage
        c.onMessage = { msg in
            switch msg {
            case .blobChunk, .error: got.append(msg)
            default: prev(msg)
            }
        }
        let real = CollabBlobs.hex(host.scan.files[0].sha256)
        let secret = CollabBlobs.hex(CollabGuest.sha256(Array("secret".utf8)))
        for w in [CollabControl.BlobWant(sha256: secret, offset: 0, length: 6),
                  .init(sha256: "notes.tex", offset: 0, length: 6),
                  .init(sha256: "../../../../etc/passwd", offset: 0, length: 100),
                  .init(sha256: real, offset: 1_000, length: 1),
                  .init(sha256: real, offset: 0, length: 1 << 30)] {
            c.send(.blobWant(w))
        }
        waitUntil(5, "answers") { got.count == 5 }
        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        XCTAssertEqual(got.count, 5)
        for m in got {
            guard case let .error(e) = m else { return XCTFail("no bytes: \(m)") }
            XCTAssertEqual(e.code, CollabBlobs.unavailableCode)
        }
        XCTAssertEqual(h.events.filter { if case .blobRefused = $0 { return true } else { return false } }.count, 5)
        XCTAssertEqual(g.state, .joined, "a refused want is not fatal")
        g.leave(); h.hub.stop()
    }

    /// Before `join`, a `blob_want` is refused like any other frame.
    func testNothingBeforeApproval() throws {
        let (h, host, project, fd) = try hosting()
        try put(bytes(1_000), project, "a.png")
        try publish(h, host, fd: fd)
        let c = CollabConnection(NWConnection(to: .hostPort(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: h.hub.port!)!),
                                              using: CollabTLS.guestParameters(pinned: h.hub.identity.fingerprint)))
        var got: [CollabMessage] = []
        var closed = false
        c.onMessage = { got.append($0) }
        c.onClosed = { _ in closed = true }
        c.onReady = { c.send(.blobWant(.init(sha256: CollabBlobs.hex(host.scan.files[0].sha256), offset: 0, length: 1_000))) }
        c.start()
        waitUntil(10, "refused") { closed }
        XCTAssertEqual(got, [.error(.init(code: "not_joined", message: "send join first"))])
        h.hub.stop()
    }

    /// A hub that sends bytes that do not hash to what it announced: the
    /// guest writes nothing and gives the figure up after its attempts.
    func testWrongBytesFromTheHubNeverLand() throws {
        let h = try Harness(text: "x")
        let (project, fd) = try folder("project")
        try put(bytes(70_000), project, "a.png")
        let host = Host(fd: fd, limits: .init())
        let lying = CollabBlobServer { _, _, n in .data([UInt8](repeating: 0xAB, count: n)) }
        h.hub.blobServer = lying
        try h.start(self)
        try publish(h, host, fd: fd)
        lying.publish(host.scan.files.map { .init(path: $0.path, sha256: $0.sha256, bytes: $0.bytes, identity: $0.identity) })
        let (copy, copyFD) = try folder("copy")
        let g = h.guest(name: "Bob")
        _ = try XCTUnwrap(join(g))
        var stores = 0
        taking(g, copy: copyFD)
        let store = g.storeBlob
        g.storeBlob = { stores += 1; return store!($0, $1) }
        waitUntil(10, "given up") { g.blobs.failedPaths == ["a.png"] }
        XCTAssertEqual(stores, 0)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: copy.path), [], "no file, no temporary left")
        g.leave(); h.hub.stop()
    }

    /// Paths a guest's copy must not take, announced by a hostile hub: none
    /// is asked for or written.
    func testHostilePathsAreNeverFetched() throws {
        let (h, _, _, _) = try hosting()
        let ref = BlobRef(sha256: CollabGuest.sha256([1]), bytes: 1, mediaType: "image/png")
        try h.hubSession.publishBlobs([(".git/hooks/x.png", ref), ("evil.tex", ref), ("x.command", ref), ("dir/.x.png", ref),
                                       ("Main.TEX", ref), ("ok.png", ref)])
        h.hubSession.flush()
        let (copy, copyFD) = try folder("copy")
        let g = h.guest(name: "Bob")
        let s = try XCTUnwrap(join(g))
        waitUntil(5, "file map") { s.blobFiles.count == 6 }
        taking(g, copy: copyFD)
        XCTAssertEqual(Set(g.blobs.refused), [".git/hooks/x.png", "evil.tex", "x.command", "dir/.x.png", "Main.TEX"])
        XCTAssertEqual(Array(g.blobs.accepted.keys), ["ok.png"])
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: copy.path), [])
        g.leave(); h.hub.stop()
    }

    /// A figure rewritten while it is being sent: the hub stops serving the
    /// old bytes, rescans, and the guest ends with the new version whole.
    func testAFigureChangingWhileSentArrivesAsItsNewVersion() throws {
        var limits = CollabBlobs.Limits()
        limits.servedBytesPerSecond = 1024 * 1024
        limits.servedBurstBytes = 64 * 1024
        let (h, host, project, fd) = try hosting(limits)
        try put(bytes(1 << 20), project, "plot.png")
        try publish(h, host, fd: fd)
        let (copy, copyFD) = try folder("copy")
        let g = h.guest(name: "Bob")
        _ = try XCTUnwrap(join(g))
        taking(g, copy: copyFD)
        waitUntil(5, "under way") { (g.blobs.inProgress?.received ?? 0) > 128 * 1024 }
        try put(bytes(900_000, seed: 9), project, "plot.png")
        waitUntil(20, "new version") { self.contents(copy, "plot.png") == self.bytes(900_000, seed: 9) }
        XCTAssertGreaterThanOrEqual(host.stale, 1)
        g.leave(); h.hub.stop()
    }

    // MARK: Older peers

    /// A guest that never asks for figures (an older app): text syncs as in
    /// P1; the blob entries sit unused in its file map.
    func testAGuestThatTakesNoFiguresWorksAsBefore() throws {
        let (h, host, project, fd) = try hosting()
        try put(bytes(1_000), project, "a.png")
        try publish(h, host, fd: fd)
        let g = h.guest(name: "Old")
        let s = try XCTUnwrap(join(g))
        waitUntil(5, "sync") { s.text(of: h.file) == "\\documentclass{article}\n" && s.blobFiles.count == 1 }
        XCTAssertEqual(s.textFiles.map(\.path), ["main.tex"])
        let b = try XCTUnwrap(s.binding(for: h.file))
        b.localReplace(0..<0, with: "%")
        waitUntil(5, "edit") { h.hubSession.text(of: h.file)?.hasPrefix("%") == true }
        XCTAssertFalse(host.server.hasWork(1))
        g.leave(); h.hub.stop()
    }

    /// A hub without a server (an older app) ignores `blob_want` as P1 did:
    /// no answer, the session goes on.
    func testAHubThatServesNoFiguresIgnoresWants() throws {
        let h = try Harness(text: "x")
        try h.start(self)
        let g = h.guest(name: "New")
        let s = try XCTUnwrap(join(g))
        var answers = 0
        let c = try XCTUnwrap(g.connection)
        let prev = c.onMessage
        c.onMessage = { msg in
            if case .error = msg { answers += 1 }
            if case .blobChunk = msg { answers += 1 }
            prev(msg)
        }
        c.send(.blobWant(.init(sha256: CollabBlobs.hex(CollabGuest.sha256([1])), offset: 0, length: 1)))
        let b = try XCTUnwrap(s.binding(for: h.file))
        b.localReplace(1..<1, with: "y")
        waitUntil(5, "edit") { h.hubSession.text(of: h.file) == "xy" }
        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        XCTAssertEqual(answers, 0)
        XCTAssertEqual(g.state, .joined)
        g.leave(); h.hub.stop()
    }
}
