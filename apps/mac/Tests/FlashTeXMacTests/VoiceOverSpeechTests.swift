import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// What is said to VoiceOver while the keyboard stays put: results shown in
/// the status bar, the chosen row of a list, help asked for by a key.
@MainActor
final class VoiceOverSpeechTests: XCTestCase {
    private var env = EnvironmentOverride()
    private var cache: URL!
    private var said: [String] = []
    private var post = VoiceOver.post

    override func setUp() async throws {
        OwnerStateGuard.install()
        cache = FileManager.default.temporaryDirectory.appendingPathComponent("voiceover-speech-\(UUID().uuidString)")
        env.set("FLASHTEX_V3_CACHE", cache.path)
        env.set("FLASHTEX_HOST", "none")
        post = VoiceOver.post
        VoiceOver.post = { [weak self] message, _ in self?.said.append(message) }
        VoiceOver.override = true
    }

    override func tearDown() async throws {
        VoiceOver.override = nil
        VoiceOver.post = post
        env.restore()
        try? FileManager.default.removeItem(at: cache)
    }

    private func pause() async throws { try await Task.sleep(nanoseconds: UInt64((SpokenChoice.typingPause + 0.3) * 1e9)) }

    private func model() -> ShellModel {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: "One\nTwo\n", named: "main.tex")
        model.flushChrome()
        said = []
        return model
    }

    func testACommandsResultIsSaidOnce() {
        let model = model()
        model.navigationNote = "No problems to copy."
        model.flushChrome()
        model.flushChrome()
        XCTAssertEqual(said, ["No problems to copy."])
        model.navigationNote = nil // the caret moved
        model.flushChrome()
        XCTAssertEqual(said.count, 1)
        model.navigationNote = "No problems to copy."
        model.captureNote = "Save failed: the disk is full."
        model.flushChrome()
        XCTAssertEqual(said.suffix(2), ["No problems to copy.", "Save failed: the disk is full."])
        VoiceOver.override = false
        model.navigationNote = "Other"
        model.flushChrome()
        XCTAssertEqual(said.count, 3, "VoiceOver is off")
    }

    func testEverySaveAskedForIsSaidAndNoAutosave() async throws {
        try FileManager.default.createDirectory(at: cache, withIntermediateDirectories: true)
        let url = cache.appendingPathComponent("main.tex")
        try Data("One\n".utf8).write(to: url)
        let model = ShellModel()
        model.autoCompile = false
        XCTAssertEqual(model.openTex(at: url), .opened)
        defer { model.files.detachHelper() }
        model.flushChrome()
        said = []
        for _ in 0 ..< 2 {
            XCTAssertTrue(model.saveTex())
            model.flushChrome()
        }
        XCTAssertEqual(said, ["Saved main.tex", "Saved main.tex"])
        model.captureNote = nil
        let done = expectation(description: "autosaved")
        XCTAssertTrue(model.saveEntryTexInBackground(autosave: true) { done.fulfill() })
        await fulfillment(of: [done], timeout: 10)
        model.flushChrome()
        XCTAssertEqual(model.captureNote, "Saved main.tex")
        XCTAssertEqual(said.count, 2, "an autosave says nothing")
    }

    func testARefusedLineIsSaid() {
        let model = model()
        XCTAssertFalse(model.applyGoToLine("x"))
        XCTAssertEqual(said, [model.editorNavigation.goToLineHint])
    }

    /// Typing says the first candidate once the typing pauses; an arrow at once.
    func testTheCompletionListIsNotReadAtEveryKey() async throws {
        func item(_ label: String) -> Completion.Suggestion { .init(label: label, insertText: label, kind: .command, detail: "LaTeX") }
        let popup = CompletionPopup()
        popup.update(items: [item("\\sa"), item("\\sb"), item("\\sc")], selected: 0)
        popup.update(items: [item("\\sb"), item("\\sc")], selected: 0)
        popup.update(items: [item("\\sc"), item("\\sd")], selected: 0)
        XCTAssertEqual(said, [], "nothing over the letters being typed")
        try await pause()
        XCTAssertEqual(said, ["1 of 2: \\sc, command, LaTeX"])
        popup.update(items: [item("\\sc")], selected: 0)
        try await pause()
        XCTAssertEqual(said.count, 1, "the same candidate is still first")
        popup.update(items: [item("\\sc"), item("\\sd")], selected: 0)
        popup.update(items: [item("\\sc"), item("\\sd")], selected: 1)
        XCTAssertEqual(said.last, "2 of 2: \\sd, command, LaTeX", "an arrow is said at once")
        popup.update(items: [item("\\se")], selected: 0)
        popup.hide()
        try await pause()
        XCTAssertEqual(said.count, 2, "a closed list says nothing")
    }

    /// The palette's first result is new after typing though its place is not.
    func testThePalettesNewFirstResultIsSaid() async throws {
        func view(_ titles: [String], _ selected: String) -> PaletteResultsView {
            PaletteResultsView(rows: titles.map { .init(id: $0, icon: "command", iconColor: .labelColor, title: $0, context: "") }, selectedID: selected, onRun: { _ in }, onSelect: { _ in })
        }
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        let hosting = NSHostingView(rootView: view(["Bold", "Build"], "Bold"))
        window.contentView = hosting
        defer { window.contentView = nil }
        hosting.layoutSubtreeIfNeeded()
        try await pause()
        hosting.rootView = view(["Build"], "Build")
        hosting.layoutSubtreeIfNeeded()
        try await pause()
        XCTAssertEqual(said, ["Bold", "Build"])
    }

    func testSignatureHelpAskedForIsSaid() throws {
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        let scroll = CompletingTextView.scrollable()
        scroll.frame = window.contentView!.bounds
        window.contentView!.addSubview(scroll)
        let tv = try XCTUnwrap(scroll.documentView as? CompletingTextView)
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        tv.string = "$\\frac{a}{b}"
        tv.setSelectedRange(NSRange(location: 10, length: 0))
        tv.requestSignatureHelp()
        let help = try XCTUnwrap(tv.signatureHelpPanel.info)
        XCTAssertEqual(said, ["\\frac{num}{den}. argument 2 of 2, {den}. \(help.detail)"])
        tv.setSelectedRange(NSRange(location: 0, length: 0))
        tv.requestSignatureHelp()
        XCTAssertEqual(said.last, "The caret is not in an argument.")
    }

    /// Tab applies the fix drawn at the caret, so it is said too.
    func testTheFixTabAppliesIsSaid() {
        let lens = ErrorLensPainter()
        let fix = EditorDiagnostics.CaretFix(diagnosticIndex: 0, title: "Fix", replacement: "\\alpha", startByte: 0, endByte: 1)
        lens.update(caretFix: fix)
        lens.update(caretFix: fix)
        XCTAssertEqual(said, ["Tab changes this to \\alpha"])
    }
}
