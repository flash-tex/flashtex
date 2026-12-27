import Foundation
import XCTest
@testable import FlashTeXMac

/// #1333: a reopen relinks only what changed in the project copy, and a
/// vanished copy is linked again off the main thread.
@MainActor
final class EngineV3RelinkTests: XCTestCase {
    private var env = EnvironmentOverride()
    static let cache = FileManager.default.temporaryDirectory.appendingPathComponent("engine-v3-relink-\(getpid())")
    override func setUp() { OwnerStateGuard.install(); env.set("FLASHTEX_V3_CACHE", Self.cache.path) }
    override func tearDown() { env.restore() }

    let fm = FileManager.default

    func write(_ text: String, _ url: URL) throws {
        try fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        try text.write(to: url, atomically: false, encoding: .utf8)
    }

    /// The copy's tree: each entry's relative path, kind and link target
    /// (the packages folder left out: `materializePackages` owns it).
    func tree(_ root: URL) -> [String] {
        var out: [String] = []
        let prefix = root.standardizedFileURL.path + "/"
        guard let e = fm.enumerator(atPath: root.path) else { return [] }
        for case let rel as String in e where !rel.hasPrefix(".flashtex-packages") {
            let p = prefix + rel
            if let dest = try? fm.destinationOfSymbolicLink(atPath: p) { out.append("\(rel) -> \(dest)"); continue }
            var isDir: ObjCBool = false
            _ = fm.fileExists(atPath: p, isDirectory: &isDir)
            out.append(isDir.boolValue ? "\(rel)/" : "\(rel) (file)")
        }
        return out.sorted()
    }

    func inode(_ url: URL) -> UInt64 {
        var st = stat()
        return lstat(url.path, &st) == 0 ? UInt64(st.st_ino) : 0
    }

    /// A reopen (`clear` then `sync`) leaves the copy exactly as a fresh copy
    /// of the project, but the links of files still there are the same links
    /// (not removed and made again: the cost #1333 measured), whatever the
    /// last session left: links to deleted files, a folder the project no
    /// longer has, the editor's files, a texinputs link, hidden files.
    func testAReopenRelinksOnlyWhatChangedAndMatchesAFreshCopy() throws {
        let source = fm.temporaryDirectory.appendingPathComponent("engine-v3-relink-src-\(UUID().uuidString)")
        defer { try? fm.removeItem(at: source) }
        try write("main", source.appendingPathComponent("main.tex"))
        try write("ch1", source.appendingPathComponent("chapters/ch1.tex"))
        try write("a", source.appendingPathComponent("figs/a.png"))
        try write("b", source.appendingPathComponent("figs/b.png"))
        try write("d", source.appendingPathComponent("olddir/d.tex"))
        try write("h", source.appendingPathComponent(".hidden/h.tex"))
        let m = EngineV3Mirror(source: source, session: 9_600 + Int.random(in: 0 ..< 100))
        defer { try? fm.removeItem(at: m.base) }
        m.clear()
        _ = m.sync(except: ["main.tex"])
        let kept = m.root.appendingPathComponent("figs/a.png")
        let keptInode = inode(kept)
        XCTAssertNotEqual(keptInode, 0)
        // What the last session left in the copy: the editor's text (the
        // host's files), a chapter that was open then (a file, not a link),
        // a texinputs link, a hidden file, packages, output.
        try write("main as edited", m.root.appendingPathComponent("main.tex"))
        try fm.removeItem(at: m.root.appendingPathComponent("chapters/ch1.tex"))
        try write("ch1 as edited", m.root.appendingPathComponent("chapters/ch1.tex"))
        try fm.createSymbolicLink(atPath: m.root.appendingPathComponent("foo.sty").path, withDestinationPath: "chapters/ch1.tex")
        try write("x", m.root.appendingPathComponent(".latexmkrc"))
        try write("pkg", m.packagesDirectory.appendingPathComponent("p/p.sty"))
        try write("aux", m.output.appendingPathComponent("main.aux"))
        // Meanwhile the project changed: a file edited, one deleted, one
        // added, a folder deleted, another now open in the editor.
        try write("a, edited", source.appendingPathComponent("figs/a.png"))
        try fm.removeItem(at: source.appendingPathComponent("figs/b.png"))
        try write("c", source.appendingPathComponent("figs/c.png"))
        try fm.removeItem(at: source.appendingPathComponent("olddir"))
        let open: Set<String> = ["main.tex", "figs/c.png"]

        m.clear(keepingOutput: true)
        _ = m.sync(except: open)

        let fresh = EngineV3Mirror(source: source, session: 9_700 + Int.random(in: 0 ..< 100))
        defer { try? fm.removeItem(at: fresh.base) }
        fresh.clear()
        _ = fresh.sync(except: open)
        XCTAssertEqual(tree(m.root), tree(fresh.root), "the same copy as a fresh one")
        let linked = realpath(source.path, nil).map { p in defer { free(p) }; return String(cString: p) } ?? source.path // as the walk names it (/private/var)
        XCTAssertEqual(tree(m.root), [
            "chapters/", "chapters/ch1.tex -> \(linked)/chapters/ch1.tex",
            "figs/", "figs/a.png -> \(linked)/figs/a.png",
        ])
        XCTAssertEqual(try String(contentsOf: kept, encoding: .utf8), "a, edited")
        XCTAssertEqual(inode(kept), keptInode, "the unchanged link was kept, not made again")
        XCTAssertTrue(fm.fileExists(atPath: m.packagesDirectory.appendingPathComponent("p/p.sty").path), "materializePackages owns its folder")
        XCTAssertEqual(try String(contentsOf: m.output.appendingPathComponent("main.aux"), encoding: .utf8), "aux", "keepingOutput")
        m.clear()
        XCTAssertFalse(fm.fileExists(atPath: m.output.appendingPathComponent("main.aux").path))
    }

    /// A walk that stops linking at its bound after a `clear` that kept
    /// links: the copy is as a fresh walk with that bound leaves it.
    func testABoundedWalkAfterAReopenMatchesAFreshOne() throws {
        let source = fm.temporaryDirectory.appendingPathComponent("engine-v3-relink-bound-\(UUID().uuidString)")
        defer { try? fm.removeItem(at: source) }
        for i in 0 ..< 8 { try write("\(i)", source.appendingPathComponent("f\(i).tex")) }
        let m = EngineV3Mirror(source: source, session: 9_800 + Int.random(in: 0 ..< 100))
        defer { try? fm.removeItem(at: m.base) }
        m.clear()
        _ = m.sync(except: [], bound: 100)
        XCTAssertEqual(tree(m.root).count, 8)
        m.clear()
        _ = m.sync(except: [], quarantine: false, bound: 3)
        let fresh = EngineV3Mirror(source: source, session: 9_900 + Int.random(in: 0 ..< 100))
        defer { try? fm.removeItem(at: fresh.base) }
        fresh.clear()
        _ = fresh.sync(except: [], quarantine: false, bound: 3)
        XCTAssertEqual(tree(m.root), tree(fresh.root))
        XCTAssertEqual(tree(m.root).count, 3)
    }

    /// A copy removed under a running host is linked again on the walk
    /// queue, not on main, and the edit that found it gone compiles in the
    /// fresh host.
    func testAVanishedCopyIsLinkedAgainOffTheMainThread() async throws {
        try EngineV3TestHost.require()
        let dir = fm.temporaryDirectory.appendingPathComponent("engine-v3-relink-vanish-\(UUID().uuidString)")
        defer { try? fm.removeItem(at: dir) }
        let file = dir.appendingPathComponent("paper.tex")
        try write("\\documentclass{article}\n\\begin{document}\nOne page of text.\n\\end{document}\n", file)
        for i in 0 ..< 200 { try write("\(i)", dir.appendingPathComponent("figs/f\(i).png")) }
        let model = ShellModel()
        XCTAssertEqual(model.openTex(at: file, dirty: .discard), .opened)
        model.engineV3Enabled = true
        model.engineV3.start(model: model)
        let s = model.engineV3
        defer { s.stop() }
        try await EngineV3TestHost.awaitReady(s)
        try await waitUntil("the first compile") { s.statusNote.hasPrefix("ok") && s.pageCount == 1 }
        let copy = try XCTUnwrap(s.projectCopy)
        let base = copy.deletingLastPathComponent()
        try await waitUntil("the stamp") { self.fm.fileExists(atPath: base.appendingPathComponent(EngineV3Mirror.stampName).path) }
        let starts = s.hostStarts
        try fm.removeItem(at: base)
        EngineV3Session.sendThreads.reset()
        model.updateActiveText(model.activeText.replacingOccurrences(of: "One page", with: "Still here"))
        try await waitUntil("a new host") { s.hostStarts == starts + 1 && s.phase == .ready }
        try await waitUntil("the recompile") {
            !s.compiling && s.statusNote.hasPrefix("ok")
                && ((try? String(contentsOf: copy.appendingPathComponent("paper.tex"), encoding: .utf8))?.contains("Still here") ?? false)
        }
        let walks = EngineV3Session.sendThreads.current
        XCTAssertEqual(walks.walkOnMain, 0, "no project walk on main")
        XCTAssertGreaterThan(walks.walkOffMain, 0)
        XCTAssertTrue(fm.fileExists(atPath: copy.appendingPathComponent("figs/f199.png").path), "the project is linked again")
    }

    /// Measurement, not a gate: `FLASHTEX_RELINK_BENCH_DIR` names a big
    /// project (#1333 used an infdesc-x2 tree plus 2,000 images). Prints
    /// the reopen's copy work as before (empty the copy, walk and link it
    /// all) and now (`clear` keeping links, then the walk), and the walk
    /// the vanished-copy recovery used to run on main.
    func testBenchReopenCopyWork() throws {
        guard let dir = ProcessInfo.processInfo.environment["FLASHTEX_RELINK_BENCH_DIR"] else { throw XCTSkip("set FLASHTEX_RELINK_BENCH_DIR") }
        let source = URL(fileURLWithPath: dir)
        let m = EngineV3Mirror(source: source, session: 9_990)
        defer { try? fm.removeItem(at: m.base) }
        func ms(_ f: () -> Void) -> Double { let t = MonotonicClock.nowNs(); f(); return Double(MonotonicClock.nowNs() &- t) / 1e6 }
        m.clear(); _ = m.sync(except: [])
        var before: [Double] = [], after: [Double] = [], recovery: [Double] = []
        for _ in 0 ..< 7 {
            before.append(ms {
                for name in (try? fm.contentsOfDirectory(atPath: m.root.path)) ?? [] { try? fm.removeItem(at: m.root.appendingPathComponent(name)) }
                m.ensure()
                _ = m.sync(except: [])
            })
            after.append(ms { m.clear(keepingOutput: true); _ = m.sync(except: []) })
            try? fm.removeItem(at: m.base)
            recovery.append(ms { m.ensure(); _ = m.sync(except: [], fingerprints: false, quarantine: false) })
        }
        func med(_ a: [Double]) -> String { String(format: "%.1f", a.sorted()[a.count / 2]) }
        print("relink-bench \(dir): entries \(tree(m.root).count); reopen copy work median ms: before \(med(before)) after \(med(after)); vanished-copy walk (was on main) \(med(recovery))")
        print("relink-bench raw before \(before.map { Int($0) }) after \(after.map { Int($0) }) recovery \(recovery.map { Int($0) })")
    }

    /// Measurement, not a gate: through the app's own path, open the
    /// project `FLASHTEX_RELINK_APP_DIR` (entry `FLASHTEX_RELINK_APP_MAIN`),
    /// then reopen it three times as a relaunch does (the last copy taken
    /// over). Prints, per reopen, the copy work on the walk queue ("project
    /// copy readied"), the walk, and open to the first compile's DONE.
    /// `FLASHTEX_RELINK_APP_EMPTY=1` empties the copy's `src/` before each
    /// reopen (timed apart): what the old `clear` did, for a before figure.
    func testBenchReopenInTheApp() async throws {
        guard let dir = ProcessInfo.processInfo.environment["FLASHTEX_RELINK_APP_DIR"] else { throw XCTSkip("set FLASHTEX_RELINK_APP_DIR") }
        try EngineV3TestHost.require()
        let main = ProcessInfo.processInfo.environment["FLASHTEX_RELINK_APP_MAIN"] ?? "main.tex"
        let empty = ProcessInfo.processInfo.environment["FLASHTEX_RELINK_APP_EMPTY"] == "1"
        let file = URL(fileURLWithPath: dir).appendingPathComponent(main)
        var copyBase: URL?
        for round in 0 ..< 4 {
            var emptyMs = 0.0
            if round > 0, empty, let base = copyBase {
                let src = base.appendingPathComponent("src"), t = MonotonicClock.nowNs()
                for name in (try? fm.contentsOfDirectory(atPath: src.path)) ?? [] { try? fm.removeItem(at: src.appendingPathComponent(name)) }
                emptyMs = Double(MonotonicClock.nowNs() &- t) / 1e6
            }
            let model = ShellModel()
            XCTAssertEqual(model.openTex(at: file, dirty: .discard), .opened)
            model.engineV3Enabled = true
            let s = model.engineV3
            let lines = Lines()
            s.log = { lines.all.append($0) }
            let t0 = MonotonicClock.nowNs()
            model.engineV3.start(model: model)
            try await EngineV3TestHost.awaitReady(s)
            try await waitUntil("the first compile", timeout: 600) { s.doneCount > 0 && !s.compiling }
            let openMs = Double(MonotonicClock.nowNs() &- t0) / 1e6
            let readied = lines.all.first { $0.hasPrefix("project copy readied") } ?? "-"
            let walk = lines.all.first { $0.hasPrefix("walk (") } ?? "-"
            print(String(format: "relink-app round %d (empty %@ %.1f ms): %@ | %@ | open to DONE %.0f ms", round, empty ? "yes" : "no", emptyMs, readied, walk, openMs))
            let base = try XCTUnwrap(s.projectCopy).deletingLastPathComponent()
            try await waitUntil("the stamp", timeout: 120) { self.fm.fileExists(atPath: base.appendingPathComponent(EngineV3Mirror.stampName).path) }
            s.stop()
            try Data("999999 1 2".utf8).write(to: base.appendingPathComponent("owner")) // an exited instance's: the next takes it over
            copyBase = base
        }
        if let copyBase { try? fm.removeItem(at: copyBase) }
    }

    /// Log lines a session gave (its `log` runs on main).
    final class Lines { var all: [String] = [] }

    func waitUntil(_ what: String, timeout: TimeInterval = 90, _ cond: @escaping () -> Bool) async throws {
        let start = Date()
        while !cond() {
            if Date().timeIntervalSince(start) > timeout { XCTFail("timeout waiting for \(what)"); return }
            try await Task.sleep(nanoseconds: 50_000_000)
        }
    }
}
