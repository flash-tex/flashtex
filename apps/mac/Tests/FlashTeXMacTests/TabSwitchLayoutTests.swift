import AppKit
import SwiftUI
import XCTest
import HostedWindows
@testable import FlashTeXMac

/// #2779: a tab switch type-set far more of the incoming document than the
/// screen shows. The editor's layout is contiguous, so asking where line N
/// is lays out every line above it, and the switch asked that twice:
/// - the text reset left the caret at the end of the new text, and the
///   current-line band's redisplay asked for that line's rect (the whole
///   document);
/// - the syntax and mark painters and the fold store's redisplay asked for
///   the visible window at the outgoing document's scroll offset.
/// Now a band redisplay skips lines layout has not reached, a document
/// switch starts the new text at the top before the caret is scrolled to,
/// and dropping an empty fold store's cache redisplays nothing. Hosted in
/// the whole window (ContentView): the line-number gutter and the rest of
/// the editor's surroundings take part.
@MainActor
final class TabSwitchLayoutTests: XCTestCase {
    private var dirs: [URL] = []

    override func tearDown() { for d in dirs { try? FileManager.default.removeItem(at: d) } }

    /// Prose with wrapped lines, `\section`s and environments (fold regions).
    static func document(_ name: String, bytes: Int) -> String {
        var s = "\\documentclass{article}\n\\begin{document}\n"
        var n = 0
        while s.utf8.count < bytes {
            n += 1
            s += "\\section{\(name) \(n)}\n\\begin{itemize}\n\\item The quick brown fox jumps over the lazy dog near the river, again and again.\n\\end{itemize}\n"
            s += String(repeating: "Lorem ipsum dolor sit amet, consectetur adipiscing elit sed do eiusmod. ", count: 3) + "\n\n"
        }
        return s + "\\end{document}\n"
    }

    private func hosted() async throws -> (ShellModel, NSWindow, NSTextView) {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("tab-switch-\(UUID().uuidString)")
        dirs.append(root)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        try Self.document("Main", bytes: 100_000).write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        try Self.document("Chapter", bytes: 100_000).write(to: root.appendingPathComponent("chapter.tex"), atomically: true, encoding: .utf8)
        OwnerStateGuard.install()
        let model = ShellModel()
        XCTAssertEqual(model.openTex(at: root.appendingPathComponent("main.tex"), dirty: .discard), .opened)
        _ = await model.project.openDocument("chapter.tex")
        _ = model.project.switchDocument(to: "main.tex")
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 1200, height: 800), styleMask: [.titled],
                                                backing: .buffered, defer: false)
        window.contentView = NSHostingView(rootView: ContentView().environment(model).environmentObject(NearbyState()))
        window.orderFrontRegardless()
        var found: NSTextView?
        for _ in 0 ..< 300 {
            found = TypingBenchDriver.findTextView(in: [window.contentView!])
            if found != nil, found?.string == model.activeText { break }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        let tv = try XCTUnwrap(found)
        XCTAssertTrue(window.makeFirstResponder(tv))
        return (model, window, tv)
    }

    /// Switches to `path` and runs the one run-loop turn that swaps the text
    /// (SwiftUI's update); returns how far layout reached, as a fraction.
    private func switchAndMeasure(_ model: ShellModel, to path: String, _ tv: NSTextView) async throws -> Double {
        _ = model.project.switchDocument(to: path)
        RunLoop.main.run(mode: .default, before: Date())
        for _ in 0 ..< 100 where tv.string != model.activeText { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
        XCTAssertTrue(tv.string == model.activeText, "the switch reached the editor")
        let lm = try XCTUnwrap(tv.layoutManager)
        return Double(lm.firstUnlaidCharacterIndex()) / Double((tv.string as NSString).length)
    }

    private func caretIsVisible(_ tv: NSTextView) -> Bool {
        guard let lm = tv.layoutManager, let tc = tv.textContainer else { return false }
        let g = lm.glyphRange(forCharacterRange: NSRange(location: tv.selectedRange().location, length: 0), actualCharacterRange: nil)
        var r = lm.boundingRect(forGlyphRange: NSRange(location: g.location, length: max(g.length, 1)), in: tc)
        r.origin.y += tv.textContainerOrigin.y
        return tv.visibleRect.intersects(r)
    }

    func testSwitchingToADocumentWithItsCaretAtTheTopLaysOutOnlyTheTop() async throws {
        let (model, window, tv) = try await hosted()
        defer { window.orderOut(nil); window.contentView = nil }
        // There and back: main.tex's caret is at its end, chapter.tex's at its top.
        _ = try await switchAndMeasure(model, to: "chapter.tex", tv)
        _ = try await switchAndMeasure(model, to: "main.tex", tv)
        let reached = try await switchAndMeasure(model, to: "chapter.tex", tv)
        XCTAssertLessThan(reached, 0.25, "laid out \(Int(reached * 100))% of a 100 KB document to show its first screen")
        XCTAssertEqual(tv.selectedRange().location, 0)
        XCTAssertTrue(caretIsVisible(tv))
    }

    func testSwitchingFromAScrolledDocumentDoesNotLayOutDownToItsOffset() async throws {
        let (model, window, tv) = try await hosted()
        defer { window.orderOut(nil); window.contentView = nil }
        // The incoming document's caret is a tenth of the way down.
        _ = model.project.switchDocument(to: "chapter.tex")
        try await Task.sleep(nanoseconds: 50_000_000)
        let tenth = (model.activeText as NSString).length / 10
        model.selection = .init(path: "chapter.tex", nsRange: NSRange(location: tenth, length: 0), token: (model.selection?.token ?? 0) + 1)
        try await Task.sleep(nanoseconds: 50_000_000)
        // The outgoing one is read near its end.
        _ = model.project.switchDocument(to: "main.tex")
        try await Task.sleep(nanoseconds: 50_000_000)
        let nearEnd = (model.activeText as NSString).length - 2_000
        model.selection = .init(path: "main.tex", nsRange: NSRange(location: nearEnd, length: 0), token: (model.selection?.token ?? 0) + 1)
        try await Task.sleep(nanoseconds: 100_000_000)
        XCTAssertGreaterThan(tv.visibleRect.minY, 10_000, "main.tex scrolled far down")

        let reached = try await switchAndMeasure(model, to: "chapter.tex", tv)
        XCTAssertEqual(tv.selectedRange().location, tenth, "the caret restored")
        XCTAssertTrue(caretIsVisible(tv), "and on screen")
        XCTAssertLessThan(reached, 0.4, "laid out \(Int(reached * 100))% of chapter.tex to show a caret 10% down")
    }

    func testDroppingAnEmptyFoldStoresCacheRedisplaysNothing() {
        let store = EditorFoldStore()
        var changes = 0
        store.onChange = { changes += 1 }
        let text = Self.document("X", bytes: 2_000) as NSString
        XCTAssertFalse(store.regions(in: text).isEmpty)
        XCTAssertTrue(store.cacheIsWarm)
        store.reset()
        XCTAssertFalse(store.cacheIsWarm, "the cache is dropped")
        XCTAssertEqual(changes, 0, "nothing was folded: nothing to redisplay")
        store.foldAll(in: text)
        XCTAssertFalse(store.isEmpty)
        let afterFold = changes
        store.reset()
        XCTAssertEqual(changes, afterFold + 1, "unfolding is shown")
    }
}
