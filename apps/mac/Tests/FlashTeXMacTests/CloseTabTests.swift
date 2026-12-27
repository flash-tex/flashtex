import AppKit
import HostedWindows
import XCTest
@testable import FlashTeXMac

/// #2719: ⌘W always closed the whole project window, even with several
/// tabs open, and a reopen brought back only the entry file.
@MainActor
final class CloseTabTests: XCTestCase {
    func testCommandWClosesTheActiveIncludedTabBeforeTheWindow() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("close-tab-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        try "\\documentclass{book}\n\\begin{document}\n\\include{ch1}\n\\end{document}\n"
            .write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        try "\\chapter{One}\n".write(to: root.appendingPathComponent("ch1.tex"), atomically: true, encoding: .utf8)
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        _ = await m.project.openDocument("ch1.tex", role: .included(from: "main.tex"))
        m.project.switchDocument(to: "ch1.tex")
        XCTAssertEqual(m.documents.map(\.path), ["main.tex", "ch1.tex"])
        XCTAssertEqual(m.activePath, "ch1.tex")

        // Next and Previous Tab, wrapping.
        for (forward, path) in [(true, "main.tex"), (true, "ch1.tex"), (false, "main.tex"), (false, "ch1.tex")] {
            m.stepTab(forward: forward)
            XCTAssertEqual(m.activePath, path)
        }

        XCTAssertTrue(m.closeActiveTab(), "⌘W is taken: the tab closes, not the window")
        let deadline = Date().addingTimeInterval(5)
        while m.documents.count > 1, Date() < deadline { try await Task.sleep(nanoseconds: 10_000_000) }
        XCTAssertEqual(m.documents.map(\.path), ["main.tex"])
        XCTAssertEqual(m.activePath, "main.tex")
        XCTAssertFalse(m.closeActiveTab(), "the entry alone: ⌘W closes the window")

        func key(_ c: String, _ flags: NSEvent.ModifierFlags) -> NSEvent {
            NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: 0, context: nil,
                             characters: c, charactersIgnoringModifiers: c, isARepeat: false, keyCode: 13)!
        }
        typealias A = ProjectWindowAccessor.AccessorView
        XCTAssertTrue(A.isCloseKey(key("w", .command)))
        XCTAssertFalse(A.isCloseKey(key("w", [.command, .option])), "⌘⌥W is Wrap Selection in Command")
        XCTAssertFalse(A.isCloseKey(key("W", [.command, .shift])), "⌘⇧W is Wrap Selection in Environment")
        XCTAssertFalse(A.isCloseKey(key("q", .command)))
    }

    /// ⌘W on a tab with unsaved edits saves them and closes it (it was
    /// refused with a line in the footer); with autosave off it asks.
    func testClosingAnEditedTabSavesItOrAsks() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("close-edited-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let ch1 = root.appendingPathComponent("ch1.tex")
        try "\\documentclass{book}\n\\begin{document}\n\\include{ch1}\n\\end{document}\n"
            .write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        try "One\n".write(to: ch1, atomically: true, encoding: .utf8)
        let prefs = EditorPreferences.shared, autosave = prefs.autosave
        defer { prefs.autosave = autosave }
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        func edit(_ text: String) async {
            _ = await m.project.openDocument("ch1.tex", role: .included(from: "main.tex"))
            m.project.switchDocument(to: "ch1.tex")
            m.updateActiveText(text)
        }

        prefs.autosave = true
        await edit("Two\n")
        _ = await m.closeTab("ch1.tex", ask: { _, _ in XCTFail("autosave is on"); return .cancel }).value
        XCTAssertEqual(m.documents.map(\.path), ["main.tex"])
        XCTAssertEqual(try String(contentsOf: ch1, encoding: .utf8), "Two\n")

        prefs.autosave = false
        await edit("Three\n")
        _ = await m.closeTab("ch1.tex", ask: { _, _ in .cancel }).value
        XCTAssertEqual(m.activePath, "ch1.tex")
        XCTAssertEqual(m.activeText, "Three\n")
        _ = await m.closeTab("ch1.tex", ask: { _, _ in .dontSave }).value
        XCTAssertEqual(m.documents.map(\.path), ["main.tex"])
        XCTAssertEqual(try String(contentsOf: ch1, encoding: .utf8), "Two\n")
        XCTAssertEqual(m.project.detachedBuffers["ch1.tex"], "Three\n", "kept, not lost")
    }

    /// main.tex and one.tex, two.tex, three.tex open beside it, all three edited.
    private func editedTabs() async throws -> ShellModel {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("close-several-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: root) }
        for name in ["main", "one", "two", "three"] {
            try "\(name)\n".write(to: root.appendingPathComponent(name + ".tex"), atomically: true, encoding: .utf8)
        }
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        for name in ["one.tex", "two.tex", "three.tex"] {
            _ = await m.project.openDocument(name)
            m.project.switchDocument(to: name)
            m.updateActiveText("Edited.\n")
        }
        return m
    }

    /// The tab beside the closed one shows, not the main file; ⌘W again before
    /// that closes nothing more.
    func testClosingATabShowsItsNeighbour() async throws {
        let prefs = EditorPreferences.shared, autosave = prefs.autosave
        defer { prefs.autosave = autosave }
        prefs.autosave = true
        let m = try await editedTabs()
        let root = try XCTUnwrap(m.project.projectRoot)
        m.project.switchDocument(to: "two.tex")
        XCTAssertTrue(m.closeActiveTab())
        let closing = try XCTUnwrap(m.closingTabs["two.tex"])
        XCTAssertTrue(m.closeActiveTab(), "taken: two.tex is still being saved")
        let outcome = await closing.value
        XCTAssertEqual(outcome, .closed)
        XCTAssertEqual(m.documents.map(\.path), ["main.tex", "one.tex", "three.tex"])
        XCTAssertEqual(m.activePath, "three.tex", "the tab after it")
        XCTAssertEqual(m.activeText, "Edited.\n")
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("two.tex"), encoding: .utf8), "Edited.\n")

        _ = await m.closeTab("three.tex").value
        XCTAssertEqual(m.activePath, "one.tex", "it was the last one: the tab before it")
        XCTAssertTrue(m.closingTabs.isEmpty)
    }

    func testCloseOthersShowsTheTabThatStays() async throws {
        let prefs = EditorPreferences.shared, autosave = prefs.autosave
        defer { prefs.autosave = autosave }
        prefs.autosave = true
        let m = try await editedTabs()
        await m.closeOtherTabs(than: "one.tex").value
        XCTAssertEqual(m.documents.map(\.path), ["main.tex", "one.tex"])
        XCTAssertEqual(m.activePath, "one.tex")
    }

    func testCancelStopsCloseOthers() async throws {
        let prefs = EditorPreferences.shared, autosave = prefs.autosave
        defer { prefs.autosave = autosave }
        prefs.autosave = false
        let m = try await editedTabs()
        var asked: [String] = []
        await m.closeOtherTabs(than: "main.tex", ask: { _, path in asked.append(path); return .cancel }).value
        XCTAssertEqual(asked, ["one.tex"], "one Cancel, no more questions")
        XCTAssertEqual(m.documents.count, 4)
    }

    /// #3047: File › Close from the menu closed the whole window (and with
    /// one window quit the app) while the ⌘W key closed only the active tab.
    func testFileCloseClosesTheActiveTabBeforeTheWindow() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("file-close-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        try "\\documentclass{book}\n\\begin{document}\n\\include{ch1}\n\\end{document}\n"
            .write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        try "\\chapter{One}\n".write(to: root.appendingPathComponent("ch1.tex"), atomically: true, encoding: .utf8)
        let windows = ProjectWindows()
        windows.makeModel = { _ in ShellModel(startup: .untitledDocument, launchHooks: false) }
        let id = windows.newWindow()
        let m = try XCTUnwrap(windows.entries.first { $0.id == id }?.model)
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        _ = await m.project.openDocument("ch1.tex", role: .included(from: "main.tex"))
        m.project.switchDocument(to: "ch1.tex")
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled, .closable], defer: true)
        window.isReleasedWhenClosed = false
        windows.attach(window, to: id)
        final class Count: @unchecked Sendable { var n = 0 }
        let closes = Count()
        let o = NotificationCenter.default.addObserver(forName: NSWindow.willCloseNotification, object: window, queue: nil) { _ in closes.n += 1 }
        defer { NotificationCenter.default.removeObserver(o) }

        windows.closeCommand(in: window)
        XCTAssertEqual(closes.n, 0, "File › Close with two tabs: the tab closes, not the window")
        let deadline = Date().addingTimeInterval(5)
        while m.documents.count > 1, Date() < deadline { try await Task.sleep(nanoseconds: 10_000_000) }
        XCTAssertEqual(m.documents.map(\.path), ["main.tex"])

        windows.closeCommand(in: window)
        XCTAssertEqual(closes.n, 1, "the entry alone: File › Close closes the window")
    }
}
