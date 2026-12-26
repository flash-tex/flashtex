import Foundation
import ImageIO
import XCTest
import FlashTeXDisplayListV3
import FlashTeXPreviewV3
@testable import FlashTeXMac

/// #2828: an `\includegraphics` image changed on disk (a re-exported plot)
/// recompiled nothing, so the preview kept the old layout and painted the
/// new pixels into it until ⌘B. The images a run reads now join the watched
/// files, as unopened `\input` files are, and a figure that was missing
/// recompiles when it appears.
@MainActor
final class ImageWatchTests: XCTestCase {
    private var dirs: [URL] = []
    private var env = EnvironmentOverride()

    override func tearDown() {
        env.restore()
        for d in dirs { try? FileManager.default.removeItem(at: d) }
    }

    private func waitUntil(_ what: String, timeout: TimeInterval = 10, _ cond: () -> Bool) async throws {
        let start = Date()
        while !cond() {
            if Date().timeIntervalSince(start) > timeout { XCTFail("timeout waiting for \(what)"); return }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
    }

    func testTheReaderReportsTheImageFileARunRead() throws {
        let reader = EngineV3Reader(cache: .shared, plan: EngineV3RasterPlan())
        let t = DL3Connection.Timing(readNs: 0, decodedNs: 0)
        let image = try DL3JSON.parse(Array(#"{"id": 1, "key": "ab", "type": "png", "file": "/copy/src/fig/donkey.png", "width": 4, "height": 4, "rotate": 0, "x_res": 0, "y_res": 0}"#.utf8))
        guard case .imageFile(let file)? = reader.handle(.image(image), timing: t) else { return XCTFail("an IMAGE's file is not reported") }
        XCTAssertEqual(file, "/copy/src/fig/donkey.png")
    }

    func testAReadImageChangedInPlaceOrReplacedIsNoticed() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("image-watch-\(UUID().uuidString)")
        dirs.append(root)
        try FileManager.default.createDirectory(at: root.appendingPathComponent("fig"), withIntermediateDirectories: true)
        try "\\documentclass{article}\n\\usepackage{graphicx}\n\\begin{document}\n\\includegraphics{fig/donkey}\n\\end{document}\n"
            .write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        let png = root.appendingPathComponent("fig/donkey.png")
        try Data([1, 2, 3]).write(to: png)
        let m = ShellModel()
        m.autoCompile = false // nothing to compile with here: only the watcher is under test
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        m.project.watchGraphics(["fig/donkey.png", "fig/missing.png"])
        XCTAssertEqual(m.project.graphicsWatchedSet, ["fig/donkey.png", "fig/missing.png"])

        // Written in place (sips -f): the same inode.
        let h = try FileHandle(forWritingTo: png)
        try h.write(contentsOf: Data([9, 9, 9, 9]))
        try h.close()
        try await waitUntil("the in-place write") { m.project.graphicsChanges >= 1 }
        // Replaced (sips --out tmp; mv tmp donkey.png): a new inode.
        let seen = m.project.graphicsChanges
        let tmp = root.appendingPathComponent("fig/tmp.png")
        try Data([7, 7]).write(to: tmp)
        _ = try FileManager.default.replaceItemAt(png, withItemAt: tmp)
        try await waitUntil("the replace") { m.project.graphicsChanges > seen }

        m.project.watchGraphics([])
        XCTAssertEqual(m.project.graphicsWatchedSet, [])
    }

    /// A PNG of `w`×`h` grey pixels.
    private static func png(_ w: Int, _ h: Int) throws -> Data {
        let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceGray(),
                            bitmapInfo: CGImageAlphaInfo.none.rawValue)!
        ctx.setFillColor(gray: 0.5, alpha: 1); ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
        let out = NSMutableData()
        let dest = CGImageDestinationCreateWithData(out, "public.png" as CFString, 1, nil)!
        CGImageDestinationAddImage(dest, ctx.makeImage()!, nil)
        guard CGImageDestinationFinalize(dest) else { throw CocoaError(.fileWriteUnknown) }
        return out as Data
    }

    /// A host-backed model on a one-file project whose body is `body`.
    private func started(body: String, files: [String: Data]) async throws -> (ShellModel, URL) {
        try EngineV3TestHost.require()
        OwnerStateGuard.install()
        let cache = FileManager.default.temporaryDirectory.appendingPathComponent("image-watch-cache-\(UUID().uuidString)")
        dirs.append(cache)
        env.set("FLASHTEX_V3_CACHE", cache.path)
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("image-watch-\(UUID().uuidString)")
        dirs.append(root)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        try "\\documentclass{article}\n\\usepackage{graphicx}\n\\begin{document}\n\(body)\n\\end{document}\n"
            .write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        for (name, data) in files { try data.write(to: root.appendingPathComponent(name)) }
        let model = ShellModel()
        XCTAssertEqual(model.openTex(at: root.appendingPathComponent("main.tex"), dirty: .discard), .opened)
        model.engineV3Enabled = true
        try await waitUntil("the first compile", timeout: 90) { model.engineV3.doneCount > 0 && !model.engineV3.compiling }
        return (model, root)
    }

    /// End to end with a host: the compile's image is watched, and replacing
    /// it with one of another shape (a re-exported plot) compiles again.
    func testReplacingAnIncludedImageRecompiles() async throws {
        let (model, root) = try await started(body: "A\\includegraphics[width=3cm]{donkey}B", files: ["donkey.png": try Self.png(36, 43)])
        defer { model.engineV3.stop() }
        let s = model.engineV3
        XCTAssertEqual(s.imagesRead, ["donkey.png"])
        XCTAssertEqual(model.project.graphicsWatchedSet, ["donkey.png"])
        let before = s.doneCount
        let tmp = root.appendingPathComponent("tmp.png")
        try Self.png(100, 20).write(to: tmp)
        _ = try FileManager.default.replaceItemAt(root.appendingPathComponent("donkey.png"), withItemAt: tmp)
        try await waitUntil("a compile after the image changed", timeout: 30) { s.doneCount > before && !s.compiling }
    }

    /// A figure that was missing (`File `nofig' not found`) compiles when it appears.
    func testAMissingFigureAppearingRecompiles() async throws {
        let (model, root) = try await started(body: "A\\includegraphics[width=2cm]{nofig}B", files: [:])
        defer { model.engineV3.stop() }
        let s = model.engineV3
        let before = s.doneCount
        try Self.png(20, 20).write(to: root.appendingPathComponent("nofig.png"))
        try await waitUntil("a compile after the figure appeared", timeout: 30) { s.doneCount > before && !s.compiling }
        XCTAssertEqual(s.imagesRead, ["nofig.png"])
    }

    func testAMissingFigureAppearingIsRecognised() {
        let names = EngineV3Session.missingFileNames(in: [
            "File `nofig' not found (pdfLaTeX would report an error here)",
            "LaTeX Error: File `plots/a.pdf' not found.",
            "Undefined control sequence",
        ])
        XCTAssertEqual(names, ["nofig", "plots/a.pdf"])
        let root = "/p"
        XCTAssertTrue(EngineV3Session.isMissingGraphic("/p/nofig.jpg", root: root, missing: names))
        XCTAssertTrue(EngineV3Session.isMissingGraphic("/p/plots/a.pdf", root: root, missing: names))
        XCTAssertTrue(EngineV3Session.isMissingGraphic("/p/figures/nofig.png", root: root, missing: names), "found through \\graphicspath")
        XCTAssertFalse(EngineV3Session.isMissingGraphic("/p/nofig.tex", root: root, missing: names), "not an image")
        XCTAssertFalse(EngineV3Session.isMissingGraphic("/p/other.png", root: root, missing: names))
        XCTAssertTrue(EngineV3Session.isMissingGraphic("/private/var/p/nofig.png", root: "/var/p", missing: names), "FSEvents' real path")
    }
}
