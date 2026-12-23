import Foundation
import XCTest
@testable import FlashTeXDisplayListV3

/// The Swift decoder against the Rust reference decoder
/// (`crates/display-list-v3`): equal canonical texts (`dl3-dump --canonical`,
/// every decoded field, floats bit for bit) on
///
/// * the checked-in fixture (always): `Fixtures/beamer-overlays.dl3`, the
///   engine's display list of `fixtures/real-world/beamer-overlays`, whose
///   Rust canonical text has the SHA-256 below;
/// * every parity fixture's display list, when they exist: the directories
///   `tools/displaylist/check_positions.py` leaves in `target/dl3-positions/`
///   (or `FLASHTEX_DL3_FIXTURES`), each compared with `target/release/dl3-dump
///   --canonical` (or `FLASHTEX_DL3_DUMP`) run on the same file. Skipped, not
///   failed, when neither is built.
final class DecoderParityTests: XCTestCase {
    static let beamerOverlaysCanonicalSHA256 = "b5ec8800a20c2cc771fb266c92db720a0bc05979c9c2f99df0c2da200636dcd1"

    static var repoRoot: URL {
        URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
    }

    func fixture(_ name: String) throws -> [UInt8] {
        let url = try XCTUnwrap(Bundle.module.url(forResource: "Fixtures/\(name)", withExtension: nil))
        return Array(try Data(contentsOf: url))
    }

    func testCheckedInFixtureMatchesTheReferenceDecoder() throws {
        let text = try DL3Canonical.text(ofFile: fixture("beamer-overlays.dl3"))
        XCTAssertEqual(DL3Hex.string(DL3Canonical.sha256(Array(text.utf8))), Self.beamerOverlaysCanonicalSHA256)
        // Spot checks that the canonical text is what it says.
        let frames = try DL3Frames.split(fixture("beamer-overlays.dl3"))
        let pages = try frames.compactMap { f -> DL3Page? in
            if case .page(let p) = try DL3Event.decode(kind: f.kind, body: f.body) { return p }
            return nil
        }
        XCTAssertEqual(pages.map(\.index), Array(0 ..< UInt32(pages.count)))
        XCTAssertGreaterThan(pages.first?.items.count ?? 0, 10)
    }

    func testEveryParityFixtureMatchesTheReferenceDecoder() throws {
        let env = ProcessInfo.processInfo.environment
        let dir = URL(fileURLWithPath: env["FLASHTEX_DL3_FIXTURES"] ?? Self.repoRoot.appendingPathComponent("target/dl3-positions").path)
        let dump = env["FLASHTEX_DL3_DUMP"] ?? Self.repoRoot.appendingPathComponent("target/release/dl3-dump").path
        let fm = FileManager.default
        guard fm.isExecutableFile(atPath: dump),
              let names = try? fm.contentsOfDirectory(atPath: dir.path).sorted() else {
            throw XCTSkip("no \(dir.path) or \(dump): run tools/displaylist/check_positions.py and cargo build --release -p flashtex-display-list")
        }
        var files = 0, pages = 0, items = 0, glyphs = 0
        for name in names {
            let file = dir.appendingPathComponent(name).appendingPathComponent("display.dl3")
            guard fm.fileExists(atPath: file.path) else { continue }
            let p = Process()
            p.executableURL = URL(fileURLWithPath: dump)
            p.arguments = ["--canonical", file.path]
            let pipe = Pipe()
            p.standardOutput = pipe
            try p.run()
            let rust = pipe.fileHandleForReading.readDataToEndOfFile()
            p.waitUntilExit()
            XCTAssertEqual(p.terminationStatus, 0, name)
            let bytes = Array(try Data(contentsOf: file))
            let swift = try DL3Canonical.text(ofFile: bytes)
            if Data(swift.utf8) != rust {
                let r = String(decoding: rust, as: UTF8.self).split(separator: "\n", omittingEmptySubsequences: false)
                let s = swift.split(separator: "\n", omittingEmptySubsequences: false)
                let i = (0 ..< min(r.count, s.count)).first { r[$0] != s[$0] } ?? min(r.count, s.count)
                XCTFail("\(name): canonical texts differ at line \(i + 1):\n rust:  \(i < r.count ? String(r[i].prefix(200)) : "<end>")\n swift: \(i < s.count ? String(s[i].prefix(200)) : "<end>")")
                continue
            }
            files += 1
            for f in try DL3Frames.split(bytes) where f.kind == DL3.Kind.page {
                let page = try DL3Page.decode(kind: .page, body: f.body)
                pages += 1
                items += page.items.count
                glyphs += page.items.reduce(0) { if case .glyph = $1 { $0 + 1 } else { $0 } }
            }
        }
        XCTAssertGreaterThan(files, 0)
        print("dl3 decoder parity: \(files) fixtures identical to dl3-dump --canonical; \(pages) pages, \(items) items, \(glyphs) glyphs")
    }

    func testDecodingFailsClosed() throws {
        let bytes = try fixture("beamer-overlays.dl3")
        let frames = try DL3Frames.split(bytes)
        let page = try XCTUnwrap(frames.first { $0.kind == DL3.Kind.page })
        // Truncated body.
        XCTAssertThrowsError(try DL3Page.decode(kind: .page, body: Array(page.body.dropLast(3))))
        // Truncated frame.
        XCTAssertThrowsError(try DL3Frames.split(Array(bytes.dropLast(1))))
        // An unknown item opcode: header (124) + n + ITEMS section with 0xFF.
        var body = Array(page.body.prefix(120))
        body += [1, 0, 0, 0] // one section
        body += [3, 0, 0, 0, 1, 0, 0, 0, 0xFF]
        XCTAssertThrowsError(try DL3Page.decode(kind: .page, body: body))
        // A path reference that does not exist.
        var bad = Array(page.body.prefix(120))
        bad += [1, 0, 0, 0, 3, 0, 0, 0, 5, 0, 0, 0, 0x03, 7, 0, 0, 0]
        XCTAssertThrowsError(try DL3Page.decode(kind: .page, body: bad))
        // An unknown section is skipped.
        var skip = Array(page.body.prefix(120))
        skip += [1, 0, 0, 0, 99, 0, 0, 0, 2, 0, 0, 0, 0xAA, 0xBB]
        XCTAssertEqual(try DL3Page.decode(kind: .page, body: skip).items.count, 0)
    }

    /// A Type 3 glyph whose width is near UInt32.max is refused, not a trap
    /// (`(w + 7) / 8` overflowed UInt32 before the size check); a glyph
    /// that fits still decodes.
    func testType3GlyphWidthNearUInt32MaxIsRefused() throws {
        func program(width: UInt32, height: UInt32, rows: [UInt8]) -> [UInt8] {
            func le(_ v: UInt32) -> [UInt8] { [UInt8(v & 0xFF), UInt8(v >> 8 & 0xFF), UInt8(v >> 16 & 0xFF), UInt8(v >> 24)] }
            return Array("T3B1".utf8) + le(1) + [65] + le(0) + le(0) + le(width) + le(height) + rows
        }
        for w: UInt32 in [.max, .max - 6, .max - 3] {
            XCTAssertThrowsError(try DL3Type3.decode(program(width: w, height: 1, rows: [UInt8](repeating: 0, count: 8))), "\(w)")
            // No rows: an empty mask (the renderer draws none), decoded without a trap.
            XCTAssertEqual(try DL3Type3.decode(program(width: w, height: 0, rows: [])).first?.rows, [], "\(w)")
        }
        let ok = try DL3Type3.decode(program(width: 9, height: 2, rows: [0xFF, 0x80, 0x01, 0x00]))
        XCTAssertEqual(ok.first?.bytesPerRow, 2)
        XCTAssertEqual(ok.first?.rows, [0xFF, 0x80, 0x01, 0x00])
        XCTAssertEqual(DL3Type3Glyph(code: 0, llx: 0, lly: 0, width: .max, height: 0, rows: []).bytesPerRow, 536_870_912)
    }

    /// ORIGINS (spec §4.2, section 7): one f64 pair per GLYPH, else refused;
    /// a writer before ORIGINS (the checked-in fixture) decodes with none.
    func testOriginsDecodeAndFailClosed() throws {
        let page = try XCTUnwrap(try DL3Frames.split(try fixture("beamer-overlays.dl3")).first { $0.kind == DL3.Kind.page })
        XCTAssertEqual(try DL3Page.decode(kind: .page, body: page.body).origins, [])
        func le<T: FixedWidthInteger>(_ v: T) -> [UInt8] { withUnsafeBytes(of: v.littleEndian, Array.init) }
        func f64(_ v: Double) -> [UInt8] { le(v.bitPattern) }
        let glyph: [UInt8] = [0x01] + le(UInt16(1)) + le(UInt16(65)) + le(Int32(5)) + le(Int32(6)) + le(UInt16(0))
        let items = glyph + [0x07] + glyph
        func body(_ origins: [(Double, Double)]) -> [UInt8] {
            let o = le(UInt32(origins.count)) + origins.flatMap { f64($0.0) + f64($0.1) }
            return Array(page.body.prefix(120)) + le(UInt32(2))
                + le(UInt32(3)) + le(UInt32(items.count)) + items
                + le(UInt32(7)) + le(UInt32(o.count)) + o
        }
        let p = try DL3Page.decode(kind: .page, body: body([(72.0001, 700.5), (80.25, 700.5)]))
        XCTAssertEqual(p.origins, [DL3Origin(x: 72.0001, y: 700.5), DL3Origin(x: 80.25, y: 700.5)])
        XCTAssertThrowsError(try DL3Page.decode(kind: .page, body: body([(72, 700)])))
        // Tag 8 is the Typst host's PAGE_META (JSON, 3.3 draft): skipped, never read as rules.
        var typst = body([(1, 2), (3, 4)])
        let meta = Array(#"{"engine":"typst","number":1}"#.utf8)
        typst.replaceSubrange(120 ..< 124, with: le(UInt32(3)))
        typst += le(UInt32(8)) + le(UInt32(meta.count)) + meta
        let tp = try DL3Page.decode(kind: .page, body: typst)
        XCTAssertEqual(tp.origins.count, 2)
        XCTAssertEqual(tp.ruleGeometry, [])
        XCTAssertThrowsError(try DL3Page.decode(kind: .page, body: Array(body([(72, 700), (80, 700)]).dropLast(1))))
    }

    /// The Rust canonical text (`dl3-dump --canonical`) of `Fixtures/link-borders.dl3`.
    static let linkBordersCanonicalSHA256 = "d88bfdb30d2e8eba9596aaaf2984a785810b1cd9a4fca0f704aecfde9dfbf7a6"

    /// LINK_BORDERS (spec §4.5, section 11): `Fixtures/link-borders.dl3` is
    /// the FONT and PAGE frames the engine wrote for `link-borders.tex`
    /// beside it (`FLASHTEX_DISPLAY_LIST`, second run): page 1 hyperref's default
    /// boxes (`/Border[0 0 1]`, red internal, cyan URL and mail, green cite),
    /// page 2 a `\pdfannot` link (`/Border[0 0 .5]/C[.5]`) and a
    /// `\pdfstartlink` without attr (the PDF's 1 bp black), page 3 no links
    /// and no section. It decodes to the reference decoder's text; a count
    /// other than the links' or a colour of 2 components is refused.
    func testLinkBordersDecodeAndFailClosed() throws {
        let bytes = try fixture("link-borders.dl3")
        let text = try DL3Canonical.text(ofFile: bytes)
        XCTAssertEqual(DL3Hex.string(DL3Canonical.sha256(Array(text.utf8))), Self.linkBordersCanonicalSHA256)
        let frames = try DL3Frames.split(bytes).filter { $0.kind == DL3.Kind.page }
        XCTAssertEqual(frames.count, 3)
        let pages = try frames.map { try DL3Page.decode(kind: .page, body: $0.body) }
        XCTAssertEqual(pages[0].linkBorders.count, pages[0].links.count)
        XCTAssertEqual(pages[0].linkBorders.map(\.color), [[1, 0, 0], [1, 0, 0], [0, 1, 1], [0, 1, 0], [0, 1, 1]])
        XCTAssertTrue(pages[0].linkBorders.allSatisfy { $0.width == 1 && $0.style == DL3LinkBorder.solid && $0.dash.isEmpty })
        XCTAssertEqual(pages[1].linkBorders, [DL3LinkBorder(width: 0.5, style: DL3LinkBorder.solid, dash: [], color: [0.5]),
                                              DL3LinkBorder(width: 1, style: DL3LinkBorder.solid, dash: [], color: [0])])
        XCTAssertEqual(pages[2].links, [])
        XCTAssertEqual(pages[2].linkBorders, [])
        // Page 2's section, rewritten: its count, then its first colour's.
        func le<T: FixedWidthInteger>(_ v: T) -> [UInt8] { withUnsafeBytes(of: v.littleEndian, Array.init) }
        let body = frames[1].body
        var r = DL3Reader(body, from: 120)
        var at: Int?
        for _ in 0 ..< Int(try r.u32()) {
            let tag = try r.u32(), len = Int(try r.u32())
            if tag == 11 { at = r.i }
            _ = try r.take(len)
        }
        let s = try XCTUnwrap(at, "page 2 has LINK_BORDERS")
        var short = body
        short.replaceSubrange(s ..< s + 4, with: le(UInt32(1)))
        XCTAssertThrowsError(try DL3Page.decode(kind: .page, body: short))
        var two = body
        two[s + 4 + 8 + 1 + 2] = 2 // width f64, style u8, dash count u16, then the colour's count
        XCTAssertThrowsError(try DL3Page.decode(kind: .page, body: two))
        XCTAssertThrowsError(try DL3Page.decode(kind: .page, body: Array(body.dropLast(1))))
    }

    func testCompileRequestJSON() throws {
        var r = DL3CompileRequest(id: 7, root: "/p", main: "main.tex")
        r.viewport = 3
        r.edits = [.init(path: "main.tex", offset: 10, delete: 1, insert: "é")]
        let j = try DL3JSON.parse(Array(r.json.data()))
        XCTAssertEqual(j["id"]?.int, 7)
        XCTAssertEqual(j["incremental"]?.bool, true)
        XCTAssertEqual(j["viewport"]?.int, 3)
        XCTAssertEqual(j["edits"]?.array?.first?["insert"]?.string, "é")
        XCTAssertEqual(j["edits"]?.array?.first?["offset"]?.int, 10)
    }
}
