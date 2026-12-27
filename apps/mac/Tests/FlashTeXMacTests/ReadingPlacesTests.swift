import XCTest
@testable import FlashTeXMac

/// Opening a file again goes back to where you left it (ReadingPlaces.swift).
@MainActor
final class ReadingPlacesTests: XCTestCase {
    private var dir: URL!
    private var suite: String!
    private var env = EnvironmentOverride()

    override func setUp() {
        OwnerStateGuard.install()
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("places-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        env.set("FLASHTEX_V3_CACHE", dir.appendingPathComponent("cache").path)
        suite = "tech.flashtex.tests.places.\(getpid()).\(UUID().uuidString)"
    }

    override func tearDown() {
        env.restore()
        try? FileManager.default.removeItem(at: dir)
        UserDefaults().removePersistentDomain(forName: suite)
    }

    private func makeWindows() throws -> ProjectWindows {
        let w = ProjectWindows(defaults: try XCTUnwrap(UserDefaults(suiteName: suite)))
        w.makeModel = { _ in ShellModel(startup: .untitledDocument, launchHooks: false) }
        return w
    }

    /// A window closed with the caret in two files, and no compile since it
    /// moved: both files, and the page in view, come back in the next run.
    func testAProjectOpensWhereItWasLeft() async throws {
        let main = dir.appendingPathComponent("main.tex")
        try "\\documentclass{article}\n\\begin{document}\n\\input{one}\n\\end{document}\n".write(to: main, atomically: true, encoding: .utf8)
        try (1 ... 40).map { "Line \($0) of the chapter.\n" }.joined().write(to: dir.appendingPathComponent("one.tex"), atomically: true, encoding: .utf8)

        let run1 = try makeWindows()
        let id = ProjectWindowID()
        let model = run1.model(for: id)
        run1.open(main, from: model)
        model.caretUTF16 = 30
        _ = await model.project.openDocument("one.tex")
        model.project.switchDocument(to: "one.tex")
        let left = (model.activeText as NSString).range(of: "Line 25").location
        model.caretUTF16 = left
        model.engineV3.showStored(try storedPages(7))
        model.engineV3.restoreScrollPage = nil
        model.engineV3.visiblePage = 4
        run1.closed(id)

        // Twenty lines are added above it outside the app.
        let one = dir.appendingPathComponent("one.tex")
        let added = (1 ... 20).map { "New line \($0).\n" }.joined()
        try (added + String(contentsOf: one, encoding: .utf8)).write(to: one, atomically: true, encoding: .utf8)

        let run2 = try makeWindows()
        let again = run2.model(for: ProjectWindowID())
        run2.open(main, from: again)
        XCTAssertEqual(again.caretUTF16, 30)
        XCTAssertEqual(again.selection?.nsRange, NSRange(location: 30, length: 0), "the editor is told")
        again.engineV3.showSnapshot(model: again)
        XCTAssertEqual(again.engineV3.restoreScrollPage, 4, "scrolled to once its page comes")
        _ = await again.project.openDocument("one.tex")
        again.project.switchDocument(to: "one.tex")
        XCTAssertEqual(again.caretUTF16, left + (added as NSString).length, "the same line, further down")

        again.engineV3.forgetLastPlace() // you scroll before it comes
        again.engineV3.showSnapshot(model: again)
        XCTAssertNil(again.engineV3.restoreScrollPage)
    }

    private func storedPages(_ n: Int) throws -> (EngineV3Snapshot, URL) {
        (EngineV3Snapshot(main: "main.tex", documents: [:], inputs: [:], pages: (0 ..< n).map { _ in .init(width: 612, height: 792, image: nil) },
                          pixelsPerPoint: 1, dark: false, savedAt: Date()), dir)
    }
}
