import XCTest
@testable import FlashTeXMac

/// #2829: Export PDF…'s save panel opens in this project's last export
/// folder, else the entry document's folder; never the last folder any
/// panel used (another project's).
@MainActor
final class ExportFolderTests: XCTestCase {
    override func setUp() { OwnerStateGuard.install() }

    private func project(_ root: URL, _ name: String) throws -> URL {
        let dir = root.appendingPathComponent(name)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let entry = dir.appendingPathComponent("main.tex")
        try "\\documentclass{article}\n\\begin{document}\nx\n\\end{document}\n".write(to: entry, atomically: true, encoding: .utf8)
        return entry
    }

    func testSaveAsKeepsTheExportFolderAndTakesTheNewName() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("export-folder-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        let a = try project(root, "a"), b = try project(root, "b"), out = root.appendingPathComponent("a-out")
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        defer { EngineV3.defaults.removeObject(forKey: ShellModel.exportFoldersKey) }
        let m = ShellModel()
        m.files.policy = .disabled(reason: "test: no helper binary")
        XCTAssertEqual(m.openTex(at: a), .opened)
        m.rememberExportDirectory(of: out.appendingPathComponent("main.pdf"))
        XCTAssertTrue(m.saveTexAs(to: a.deletingLastPathComponent().appendingPathComponent("paper.tex")), m.captureNote ?? "")
        XCTAssertEqual(m.exportJobName, "paper")
        XCTAssertEqual(m.exportDirectory?.standardizedFileURL.path, out.standardizedFileURL.path)
        XCTAssertTrue(m.windowTitle.hasPrefix("paper.tex"), m.windowTitle)
        XCTAssertEqual(m.historyURL?.lastPathComponent, "paper.tex", "Version History is the new file's")
        // Into another project's folder: that folder, not a-out.
        XCTAssertTrue(m.saveTexAs(to: b.deletingLastPathComponent().appendingPathComponent("other.tex")), m.captureNote ?? "")
        XCTAssertEqual(m.exportDirectory?.standardizedFileURL.path, b.deletingLastPathComponent().standardizedFileURL.path)
    }

    func testTheExportPanelOpensInTheProjectsLastExportFolderElseItsOwn() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("export-folder-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: root) }
        let a = try project(root, "a"), b = try project(root, "b")
        let out = root.appendingPathComponent("a-out")
        try FileManager.default.createDirectory(at: out, withIntermediateDirectories: true)
        defer { EngineV3.defaults.removeObject(forKey: ShellModel.exportFoldersKey) }
        func path(_ u: URL?) -> String? { u?.standardizedFileURL.path }

        let m = ShellModel()
        XCTAssertNil(m.exportDirectory, "an unsaved buffer has no folder: AppKit's default")
        XCTAssertEqual(m.openTex(at: a), .opened)
        XCTAssertEqual(path(m.exportDirectory), path(a.deletingLastPathComponent()), "first export: the document's folder")
        m.rememberExportDirectory(of: out.appendingPathComponent("main.pdf"))
        XCTAssertEqual(path(m.exportDirectory), path(out), "next export: where this project last exported")

        let other = ShellModel()
        XCTAssertEqual(other.openTex(at: b), .opened)
        XCTAssertEqual(path(other.exportDirectory), path(b.deletingLastPathComponent()), "another project: its own folder, not a-out")

        try FileManager.default.removeItem(at: out)
        XCTAssertEqual(path(m.exportDirectory), path(a.deletingLastPathComponent()), "the last folder is gone: the document's folder")
    }
}
