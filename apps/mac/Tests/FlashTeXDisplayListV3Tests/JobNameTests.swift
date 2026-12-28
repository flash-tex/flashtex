import XCTest
@testable import FlashTeXDisplayListV3

final class JobNameTests: XCTestCase {
    /// The list of `job_name`'s test (crates/display-list-v3/src/job.rs):
    /// what TeX Live 2026's `pdflatex <file>` calls the run's files.
    func testAJobIsNamedAsPdflatexNamesIt() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("job-name-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        for (beside, main, job) in [
            ("", "crop.dtx", "crop"), ("", "notes.txt", "notes"), ("", "a.b.tex", "a.b"),
            ("a.b.tex", "a.b", "a.b"), ("", "a.b", "a"), ("crop.dtx.tex", "crop.dtx", "crop.dtx"),
            ("", "my doc.tex", "my doc"), ("", "my doc.v1.dtx", "my doc.v1"), ("", "plain", "plain"),
            ("plain.tex", "plain", "plain"), ("", "x.", "x"), ("", "X.TEX", "X"),
            ("", "my.textbook.tex", "my.textbook"), ("", "sub/crop.v2.dtx", "crop.v2"),
            ("", ".hid.tex", ".hid"), ("", ".tex", ".tex"),
        ] {
            let other = dir.appendingPathComponent(beside)
            if !beside.isEmpty { try Data().write(to: other) }
            XCTAssertEqual(DL3CompileRequest.jobName(main: main, root: dir), job, "\(main) beside \(beside)")
            if !beside.isEmpty { try FileManager.default.removeItem(at: other) }
        }
    }
}
