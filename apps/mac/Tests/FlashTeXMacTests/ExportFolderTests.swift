import XCTest
@testable import FlashTeXMac

/// #2829: Export PDF…'s save panel opens in the entry document's folder,
/// not the last folder any panel used (another project's).
@MainActor
final class ExportFolderTests: XCTestCase {
    func testTheExportPanelOpensInTheDocumentsFolder() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("export-folder-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let entry = dir.appendingPathComponent("main.tex")
        try "\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n".write(to: entry, atomically: true, encoding: .utf8)
        let m = ShellModel()
        XCTAssertNil(m.exportDirectory, "an unsaved buffer has no folder: AppKit's default")
        XCTAssertEqual(m.openTex(at: entry), .opened)
        XCTAssertEqual(m.exportDirectory?.standardizedFileURL.path, dir.standardizedFileURL.path)
    }
}
