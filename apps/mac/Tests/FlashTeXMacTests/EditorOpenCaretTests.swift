import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// #2660: an opened file put the caret after `\end{document}` (NSTextView's
/// `string` setter leaves it at the end), so the first keys went below the
/// document and caret-follow sent the preview to the last page. The whole
/// window, as `FlashTeXMacApp` builds it; never key.
@MainActor
final class EditorOpenCaretTests: XCTestCase {
    private var window: NSWindow?

    override func tearDown() async throws {
        window?.orderOut(nil)
        window = nil
    }

    private static func document(_ tag: String) -> String {
        "\\documentclass{article}\n\\begin{document}\n"
            + (1...80).map { "Paragraph \($0) of \(tag) with some words in it.\n" }.joined()
            + "\\end{document}\n"
    }

    private func hostContentView(_ model: ShellModel) async throws -> CompletingTextView {
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 1200, height: 640), styleMask: [.titled],
                                                backing: .buffered, defer: false)
        window.contentView = NSHostingView(rootView: ContentView().environment(model).environmentObject(NearbyState()))
        window.orderFrontRegardless()
        self.window = window
        var found: NSTextView?
        try await waitUntil("editor text view") {
            found = TypingBenchDriver.findTextView(in: [window.contentView!]); return found != nil
        }
        return try XCTUnwrap(found as? CompletingTextView)
    }

    private func waitUntil(_ what: String, timeout: TimeInterval = 10, _ cond: @escaping @MainActor () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(timeout)
        while Date() < deadline {
            if cond() { return }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
        XCTFail("timed out waiting for \(what)")
    }

    private func turn() async throws { try await Task.sleep(nanoseconds: 50_000_000) }

    /// A file opened into the window, then another one: each starts with the
    /// caret at its first character, in the view and in the model.
    func testAnOpenedFileStartsWithTheCaretAtItsStart() async throws {
        let model = ShellModel()
        let tv = try await hostContentView(model)
        try await turn()
        for (name, tag) in [("deck.tex", "deck"), ("notes.tex", "notes")] {
            let text = Self.document(tag)
            model.replaceProject(entryText: text, named: name)
            try await waitUntil("\(name) reaches the view") { tv.string == text }
            try await turn()
            XCTAssertEqual(tv.selectedRange(), NSRange(location: 0, length: 0), "\(name): the caret is at the start, not after \\end{document}")
            XCTAssertEqual(model.caretUTF16, 0, "\(name): the model's caret (what caret-follow reads) is at the start")
        }
    }

    /// A file already in the model when the editor view is made.
    func testAFileOpenedBeforeTheEditorExistsStartsAtItsStart() async throws {
        let model = ShellModel()
        let text = Self.document("cold")
        model.replaceProject(entryText: text, named: "cold.tex")
        let tv = try await hostContentView(model)
        try await waitUntil("the file reaches the view") { tv.string == text }
        try await turn()
        XCTAssertEqual(tv.selectedRange(), NSRange(location: 0, length: 0))
        XCTAssertEqual(model.caretUTF16, 0)
    }

    /// A place asked for before the window's editor exists (the caret an
    /// instant reopen puts back, a jump into a window that is opening) is
    /// where the editor opens; an editor made again does not go back there.
    func testAPlaceAskedForBeforeTheEditorExistsIsWhereItOpens() async throws {
        let model = ShellModel()
        let text = Self.document("asked")
        model.replaceProject(entryText: text, named: "asked.tex")
        let place = (text as NSString).range(of: "Paragraph 40")
        model.selectInEditor(place)
        let tv = try await hostContentView(model)
        try await waitUntil("the caret reaches the place") { tv.selectedRange().location == place.location }
        XCTAssertEqual(model.caretUTF16, place.location)

        tv.setSelectedRange(NSRange(location: 5, length: 0))
        window?.orderOut(nil)
        let again = try await hostContentView(model)
        try await turn()
        XCTAssertNotEqual(again.selectedRange().location, place.location, "a recreated editor does not replay the last jump")
    }

    /// The first jump in a project opened after another one was jumped in.
    func testTheFirstJumpInTheNextProjectIsTaken() async throws {
        let model = ShellModel()
        let tv = try await hostContentView(model)
        for tag in ["one", "two"] {
            let text = Self.document(tag)
            model.replaceProject(entryText: text, named: "\(tag).tex")
            try await waitUntil("\(tag) reaches the view") { tv.string == text }
            let place = (text as NSString).range(of: "Paragraph 40")
            model.selectInEditor(place)
            try await waitUntil("the caret reaches the place in \(tag)") { tv.selectedRange().location == place.location }
        }
    }

    /// A reload of the same file (its text changed on disk) keeps the caret.
    func testAReloadOfTheSameFileKeepsTheCaret() async throws {
        let model = ShellModel()
        let tv = try await hostContentView(model)
        try await turn()
        let text = Self.document("disk")
        model.replaceProject(entryText: text, named: "paper.tex")
        try await waitUntil("paper.tex reaches the view") { tv.string == text }
        let caret = (text as NSString).range(of: "Paragraph 40").location
        tv.setSelectedRange(NSRange(location: caret, length: 0))
        try await turn()
        XCTAssertEqual(model.caretUTF16, caret)
        let changed = text.replacingOccurrences(of: "Paragraph 70 ", with: "Paragraph seventy ")
        model.replaceProject(entryText: changed, named: "paper.tex", sameFile: true) // adoptOpenedText's reload path
        try await waitUntil("the reloaded text reaches the view") { tv.string == changed }
        try await turn()
        XCTAssertEqual(tv.selectedRange(), NSRange(location: caret, length: 0), "a reload keeps the caret")
        XCTAssertEqual(model.caretUTF16, caret)
    }
}
