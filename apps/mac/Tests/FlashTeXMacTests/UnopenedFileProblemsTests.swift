import XCTest
import FlashTeXDisplayListV3
import FlashTeXProtocol
@testable import FlashTeXMac

/// #2819: a diagnostic in a project file that is not open in a tab maps to
/// its file and line (from the project copy the compile read), not "no
/// source mapping" with a raw `ch1.tex:3:` prefix.
final class UnopenedFileProblemsTests: XCTestCase {
    func testADiagnosticInAnUnopenedProjectFileMapsToItsLine() throws {
        let copy = FileManager.default.temporaryDirectory.appendingPathComponent("copy-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: copy, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: copy) }
        let ch1 = "\\chapter{One}\nSee \\cite{ref5}.\n"
        try ch1.write(to: copy.appendingPathComponent("ch1.tex"), atomically: true, encoding: .utf8)
        let d: DL3JSON = .object(["severity": .string("warning"), "message": .string("Citation 'ref5' on page 3 undefined"),
                                  "file": .string(copy.path + "/ch1.tex"), "line": .int(2)])
        let missing: DL3JSON = .object(["severity": .string("warning"), "message": .string("gone"),
                                        "file": .string(copy.path + "/ch9.tex"), "line": .int(1)])
        let rows = EngineV3Session.problems([d, missing], documents: ["main.tex": "x"], roots: EngineV3Session.copyRoots(copy))
        let row = try XCTUnwrap(rows.first)
        XCTAssertEqual(row.source?.path, "ch1.tex", row.message)
        XCTAssertEqual(row.message, "Citation 'ref5' on page 3 undefined", "no raw file:line prefix")
        let line2 = (ch1.utf8.firstIndex(of: UInt8(ascii: "\n")).map { ch1.utf8.distance(from: ch1.utf8.startIndex, to: $0) + 1 }) ?? 0
        XCTAssertEqual(row.source?.startByte, line2, "line 2 of ch1.tex")
        XCTAssertNil(rows[1].source, "a file the copy does not hold stays unmapped")
        XCTAssertTrue(rows[1].message.hasPrefix("ch9.tex:1: "), rows[1].message)
    }
}
