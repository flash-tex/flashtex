import XCTest
@testable import FlashTeXEditorCore

/// File › Version History…'s store (VersionHistory): what is kept and for
/// how long, the comparison and the edit that restores a version.
final class VersionHistoryTests: XCTestCase {
    private var folder = URL(fileURLWithPath: "/")
    private let t0 = Date(timeIntervalSince1970: 1_800_000_000)

    override func setUp() {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("history-\(UUID().uuidString)/file")
    }

    override func tearDown() {
        try? FileManager.default.removeItem(at: folder.deletingLastPathComponent())
    }

    func testVersionsAreKeptOnceAndReadBack() throws {
        let h = VersionHistory(folder: folder)
        XCTAssertEqual(h.versions(), [])
        XCTAssertTrue(try h.record("é one\r\n", at: t0))
        XCTAssertFalse(try h.record("é one\r\n", at: t0 + 500), "the same text again")
        XCTAssertTrue(try h.record("two", at: t0 + 1000))
        XCTAssertEqual(h.versions().map { h.text($0) }, ["two", "é one\r\n"])
        XCTAssertTrue(try h.record("three", at: t0 + 900), "a clock set back: still the newest")
        XCTAssertEqual(h.versions().map { h.text($0) }, ["three", "é one\r\n"], "and in the same step as the one before")
        // canonically the same letter, other bytes: another text
        XCTAssertTrue(try h.record("thre\u{e9}", at: t0 + 2000))
        XCTAssertTrue(try h.record("thre\u{65}\u{301}", at: t0 + 3000))
        // files that are not versions, and one that is not text
        try "x".write(to: folder.appendingPathComponent("notes.txt"), atomically: true, encoding: .utf8)
        try Data([0xff, 0xfe]).write(to: folder.appendingPathComponent("1.txt"))
        XCTAssertEqual(h.versions().count, 5)
        XCTAssertNil(h.text(.init(id: 1, bytes: 2)))
        XCTAssertNil(h.text(.init(id: 7, bytes: 2)))
        #if !os(Windows)
        let mode = { (u: URL) in (try FileManager.default.attributesOfItem(atPath: u.path)[.posixPermissions] as? NSNumber)?.intValue }
        XCTAssertEqual(try mode(folder), 0o700)
        XCTAssertEqual(try mode(folder.appendingPathComponent("\(h.versions()[0].id).txt")), 0o600)
        #endif
        try h.clear()
        XCTAssertEqual(h.versions(), [])
    }

    /// The files of one project as they were at a time.
    func testAProjectAsItWas() throws {
        let all = folder.deletingLastPathComponent()
        let main = VersionHistory(folder: all.appendingPathComponent("a")), chapter = VersionHistory(folder: all.appendingPathComponent("b"))
        try main.record("main 1", of: "/p/paper/main.tex", at: t0)
        try chapter.record("one 1", of: "/p/paper/ch/one.tex", at: t0 + 1000)
        try main.record("main 2", of: "/p/paper/main.tex", at: t0 + 2000)
        try chapter.record("one 2", of: "/p/paper/ch/one.tex", at: t0 + 3000)
        try VersionHistory(folder: all.appendingPathComponent("c")).record("other", of: "/p/paper 2/main.tex", at: t0)
        try VersionHistory(folder: all.appendingPathComponent("d")).record("whose?", at: t0)
        let kept = VersionHistory.kept(in: all, under: "/p/paper")
        XCTAssertEqual(kept.map(\.path), ["ch/one.tex", "main.tex"])
        let moments = VersionHistory.moments(kept)
        XCTAssertEqual(moments.map(\.path), ["ch/one.tex", "main.tex", "ch/one.tex", "main.tex"])
        let texts = moments.map { m in VersionHistory.asOf(m.version.id, kept).map { $0.kept.history.text($0.version) } }
        XCTAssertEqual(texts, [["one 2", "main 2"], ["one 1", "main 2"], ["one 1", "main 1"], ["one 1", "main 1"]])
        try main.clear()
        XCTAssertEqual(VersionHistory.kept(in: all, under: "/p/paper/").map(\.path), ["ch/one.tex"])
        XCTAssertEqual(VersionHistory.kept(in: all.appendingPathComponent("none"), under: "/p").count, 0)
    }

    /// A save every ten seconds for three days, looked at along the way.
    func testVersionsThinOutWithAge() {
        var kept: [VersionHistory.Version] = []
        var now = t0
        for i in 0 ..< (3 * 8640) {
            now = t0 + Double(i) * 10
            kept.insert(.init(id: Int64(now.timeIntervalSince1970 * 1000), bytes: 100), at: 0)
            let gone = Set(VersionHistory.surplus(kept, now: now, maxBytes: .max))
            kept.removeAll { gone.contains($0) }
        }
        XCTAssertEqual(kept.first?.date, now)
        XCTAssertEqual(kept.last?.date, t0, "the first stays")
        let ages = kept.map { now.timeIntervalSince($0.date) }
        XCTAssertEqual(Double(ages.filter { $0 < 3600 }.count), 31, accuracy: 1)
        XCTAssertEqual(Double(ages.filter { $0 >= 3600 && $0 < 86_400 }.count), 92, accuracy: 2)
        XCTAssertEqual(Double(ages.filter { $0 >= 86_400 }.count), 49, accuracy: 2)
        // and nothing is lost for longer than its step
        for (a, b) in zip(ages, ages.dropFirst()) where b < 86_400 - 3600 {
            XCTAssertLessThanOrEqual(b - a, Double(2 * VersionHistory.step(age: b)))
        }
    }

    /// What a rewrite replaced stays, though another version came at once.
    func testWhatWasReplacedIsNotThinnedOut() throws {
        let h = VersionHistory(folder: folder)
        try h.record("first", at: t0)
        try h.record("passing", at: t0 + 1)
        try h.record("replaced", at: t0 + 2)
        XCTAssertFalse(try h.record("replaced", at: t0 + 3, pin: true), "kept already; now it stays")
        try h.record("restored", at: t0 + 4)
        try h.record("saved", at: t0 + 5)
        XCTAssertEqual(h.versions().compactMap { h.text($0) }, ["saved", "replaced", "first"])
        XCTAssertEqual(h.versions().map(\.pinned), [false, true, false])
        try h.clear()
        XCTAssertFalse(FileManager.default.fileExists(atPath: folder.path))
    }

    func testTheOldestGoWhenThereIsNoRoom() throws {
        let h = VersionHistory(folder: folder, maxBytes: 25)
        for i in 0 ..< 5 { try h.record("version \(i)", at: t0 + Double(i) * 1000) }
        XCTAssertEqual(h.versions().map { h.text($0) }, ["version 4", "version 3"])
        try h.record(String(repeating: "x", count: 100), at: t0 + 9000)
        XCTAssertEqual(h.versions().count, 1, "the newest stays, whatever its size")
    }

    func testTheRowsOfAComparison() {
        let old = (1 ... 20).map { "line \($0)" }
        var new = old
        new[9] = "line ten"
        new.insert("more", at: 15)
        new.remove(at: 0)
        let rows = VersionHistory.rows(old: old.joined(separator: "\n") + "\n", new: new.joined(separator: "\r\n"), context: 1)
        let shown = rows.map { r -> String in
            switch r.kind {
            case .same: return " \(r.line) \(r.text)"
            case .removed: return "-\(r.line) \(r.text)"
            case .added: return "+\(r.line) \(r.text)"
            case .skipped(let n): return "…\(n)"
            }
        }
        XCTAssertEqual(shown, ["-1 line 1", " 1 line 2", "…6", " 8 line 9", "-10 line 10", "+9 line ten", " 10 line 11", "…3",
                               " 14 line 15", "+15 more", " 16 line 16", "…4"])
        XCTAssertEqual(Set(rows.map(\.id)).count, rows.count)
        XCTAssertEqual(VersionHistory.summary(rows), "+2 −2 lines")
        XCTAssertEqual(VersionHistory.rows(old: "a\nb\n", new: "a\nb"), [])
        XCTAssertEqual(VersionHistory.summary([]), "No changes")
        XCTAssertEqual(VersionHistory.rows(old: "", new: "a\n").map(\.kind), [.added])
        XCTAssertEqual(VersionHistory.rows(old: "a", new: "").map(\.kind), [.removed])
    }

    /// Random texts: both sides can be put together again from the rows, and
    /// no shorter comparison exists.
    func testComparisonsAreRightAndShortest() {
        var g = SystemRandomNumberGenerator()
        for _ in 0 ..< 400 {
            let a = (0 ..< Int.random(in: 0 ... 12, using: &g)).map { _ in ["a", "b", "c", "d"].randomElement(using: &g)! }
            let b = (0 ..< Int.random(in: 0 ... 12, using: &g)).map { _ in ["a", "b", "c", "d"].randomElement(using: &g)! }
            let rows = VersionHistory.rows(old: a.joined(separator: "\n"), new: b.joined(separator: "\n"), context: nil)
            XCTAssertEqual(rows.filter { $0.kind != .added }.map(\.text), a)
            XCTAssertEqual(rows.filter { $0.kind != .removed }.map(\.text), b)
            var lcs = [[Int]](repeating: [Int](repeating: 0, count: b.count + 1), count: a.count + 1)
            for i in 0 ..< a.count { for j in 0 ..< b.count {
                lcs[i + 1][j + 1] = a[i] == b[j] ? lcs[i][j] + 1 : max(lcs[i][j + 1], lcs[i + 1][j])
            } }
            XCTAssertEqual(rows.filter { $0.kind == .same }.count, lcs[a.count][b.count], "\(a) \(b)")
        }
    }

    /// The words that changed are marked, on both sides.
    func testChangedWordsAreMarked() {
        func marked(_ old: String, _ new: String) -> [String] {
            VersionHistory.rows(old: old, new: new).filter { $0.kind != .same }.flatMap { r in
                r.changed.map { (r.kind == .removed ? "-" : "+") + String(decoding: Array(r.text.utf8)[$0], as: UTF8.self) }
            }
        }
        XCTAssertEqual(marked("We solve the equation here.", "We solve the integral here."), ["-equation", "+integral"])
        XCTAssertEqual(marked("See \\cite{a} for the proof.", "See \\citep{a} for the proof."), ["-\\cite", "+\\citep"])
        XCTAssertEqual(marked("Une d\u{E9}monstration \u{E9}l\u{E9}gante est donn\u{E9}e.", "Une preuve \u{E9}l\u{E9}gante est donn\u{E9}e."),
                       ["-d\u{E9}monstration", "+preuve"])
        // neighbours are one stretch; a word only added is marked on its side only
        XCTAssertEqual(marked("a b c d e f", "a x y d e f"), ["-b c", "+x y"])
        XCTAssertEqual(marked("a b c d", "a b new c d"), ["+new"])
        // wrapped again: only the new word
        XCTAssertEqual(marked("one two three four\nfive six\n", "one two three\nextra four five six\n"), ["+extra"])
        // too little in common: the lines as wholes
        XCTAssertEqual(marked("nothing alike here", "completely other words"), [])
        XCTAssertEqual(marked("", "a new line"), [])
    }

    /// Two long texts with nothing in common are answered at once.
    func testAWholeRewriteIsQuick() {
        let old = (0 ..< 30_000).map { "old \($0)" }.joined(separator: "\n"), new = (0 ..< 30_000).map { "new \($0)" }.joined(separator: "\n")
        let start = Date()
        let rows = VersionHistory.rows(old: old, new: new)
        XCTAssertEqual(rows.count, 60_000)
        XCTAssertLessThan(Date().timeIntervalSince(start), 20)
    }

    func testTheEditThatRestores() {
        for (a, b) in [("abc", "abc"), ("abc", "aXc"), ("aa", "aaa"), ("", "x"), ("x", ""), ("a😀b", "a😁b"), ("😀", "😀😀"),
                       ("e\u{301}", "\u{e9}"), ("one\r\ntwo", "one\ntwo")] {
            guard let e = VersionHistory.edit(from: a, to: b) else { XCTAssertTrue(a.utf8.elementsEqual(b.utf8)); continue }
            let out = NSString(string: a).replacingCharacters(in: e.range, with: e.text)
            XCTAssertTrue(out.utf8.elementsEqual(b.utf8), "\(a) \(b)")
            XCTAssertNotNil(ProjectSearch.FileEdits.make(path: "x", text: a, edits: [.init(location: e.range.location, length: e.range.length, text: e.text)]))
        }
    }
}
