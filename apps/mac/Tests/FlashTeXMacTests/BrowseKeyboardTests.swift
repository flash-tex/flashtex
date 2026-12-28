import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// Arrowing onto a file in the project tree opened it and moved the keyboard
/// to the text: the next Return typed a blank line there, and autosave wrote
/// it. The arrows now only show the file. These send real key events to the
/// whole window and compare every file and every open text.
@MainActor
final class BrowseKeyboardTests: XCTestCase {
    private var files = [
        "alpha.tex": "Alpha's text.\n", "beta.tex": "Beta's text.\n", "gamma.tex": "Gamma's text.\n",
        "main.tex": "\\documentclass{article}\n\\begin{document}\n\\section{One}\n\\label{one}\n\\input{alpha}\n\\input{beta}\n\\input{gamma}\n\\section{Two}\nEnd.\n\\end{document}\n",
    ]
    private static let outlineKey = "FlashTeX.workspace.outlineVisible"

    private var env = EnvironmentOverride()
    private var root: URL!
    private var window: NSWindow!
    private var tv: NSTextView!
    private var model: ShellModel!

    override func setUp() async throws {
        OwnerStateGuard.install()
        root = FileManager.default.temporaryDirectory.appendingPathComponent("browse-keyboard-\(UUID().uuidString)")
        env.set("FLASHTEX_V3_CACHE", root.appendingPathComponent("cache").path)
        env.set("FLASHTEX_HOST", "none")
        UserDefaults.standard.set(true, forKey: ProjectTreeMode.defaultsKey)
        UserDefaults.standard.set(true, forKey: Self.outlineKey)
    }

    /// Writes `files` and opens main.tex in the whole window.
    private func open() async throws {
        let project = root.appendingPathComponent("project")
        try FileManager.default.createDirectory(at: project, withIntermediateDirectories: true)
        for (name, text) in files { try Data(text.utf8).write(to: project.appendingPathComponent(name)) }
        model = ShellModel()
        model.autoCompile = false
        XCTAssertEqual(model.openTex(at: project.appendingPathComponent("main.tex")), .opened)
        model.autosaveSuppressed = false
        model.autosaveDelay = 0.05
        (window, tv) = try await MainThreadStall.hostEditor(model, size: NSSize(width: 1400, height: 800))
        try await wait("the editor holds the file") { tv.string == files["main.tex"] }
    }

    override func tearDown() async throws {
        window?.orderOut(nil)
        window?.contentView = nil
        model?.files.detachHelper()
        window = nil; tv = nil; model = nil
        UserDefaults.standard.removeObject(forKey: ProjectTreeMode.defaultsKey)
        UserDefaults.standard.removeObject(forKey: Self.outlineKey)
        UserDefaults.standard.removeObject(forKey: OutlineKinds.defaultsKey)
        env.restore()
        try? FileManager.default.removeItem(at: root)
    }

    // MARK: harness

    private func wait(_ what: String, _ cond: () -> Bool) async throws {
        let end = Date().addingTimeInterval(15)
        while !cond() {
            guard Date() < end else { return XCTFail("timed out waiting for \(what)") }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
    }

    /// Past the typing guard, a switch's update and an autosave.
    private func settle() async throws { try await Task.sleep(nanoseconds: 500_000_000) }

    /// The tree called `label`, listing `rows`, with the keyboard.
    private func tree(_ label: String, listing rows: Int) async throws -> NSOutlineView {
        if model == nil { try await open() }
        func all(_ v: NSView) -> [NSView] { v.subviews.flatMap { [$0] + all($0) } }
        var found: NSOutlineView?
        try await wait("the \(label)") {
            found = all(window.contentView!).compactMap { $0 as? NSOutlineView }.first { $0.accessibilityLabel() == label }
            return found?.numberOfRows == rows
        }
        let outline = try XCTUnwrap(found)
        XCTAssertTrue(window.makeFirstResponder(outline))
        return outline
    }

    private func event(_ code: UInt16, _ characters: String, type: NSEvent.EventType = .keyDown, repeated: Bool = false, in target: NSWindow? = nil) throws -> NSEvent {
        try XCTUnwrap(NSEvent.keyEvent(with: type, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                       windowNumber: (target ?? window)?.windowNumber ?? 0, context: nil, characters: characters,
                                       charactersIgnoringModifiers: characters, isARepeat: repeated, keyCode: code))
    }

    private func press(_ code: UInt16, _ characters: String) throws { window.sendEvent(try event(code, characters)) }
    private func up() throws { try press(126, "\u{F700}") }
    private func down() throws { try press(125, "\u{F701}") }
    private func enter() throws { try press(36, "\r") }

    /// Every file on disk and every open text is as it was, but for `changed`.
    private func assertUnchanged(except changed: [String: String] = [:], _ what: String, line: UInt = #line) throws {
        for (name, text) in files {
            let expected = changed[name] ?? text
            XCTAssertEqual(try Data(contentsOf: root.appendingPathComponent("project/\(name)")), Data(expected.utf8), "\(what): \(name) on disk", line: line)
            if let open = model.documents.first(where: { $0.path == name }) { XCTAssertEqual(open.text, expected, "\(what): \(name)", line: line) }
        }
        XCTAssertEqual(tv.string, changed[model.activePath] ?? files[model.activePath], what, line: line)
    }

    private func assertKeyboard(in view: NSView, _ what: String, line: UInt = #line) {
        XCTAssertTrue(window.firstResponder === view, "\(what): the keyboard is in \(window.firstResponder.map { "\(type(of: $0))" } ?? "nothing")", line: line)
    }

    // MARK: the project tree

    func testArrowingShowsEachFileAndOnlyReturnMovesTheKeyboard() async throws {
        let outline = try await tree("Project tree", listing: 4) // alpha, beta, gamma, main
        for name in ["gamma.tex", "beta.tex", "alpha.tex"] {
            try up()
            try await settle()
            XCTAssertEqual(model.activePath, name)
            assertKeyboard(in: outline, "arrowing onto \(name)")
            try assertUnchanged("arrowing onto \(name)")
        }
        try down()
        try await settle()
        XCTAssertEqual(model.activePath, "beta.tex", "back down, onto a file that is open")
        assertKeyboard(in: outline, "arrowing back")

        try enter()
        try await settle()
        assertKeyboard(in: tv, "Return")
        try assertUnchanged("Return")

        try press(6, "z")
        try await settle()
        try assertUnchanged(except: ["beta.tex": "z" + files["beta.tex"]!], "a letter")
    }

    /// Faster than files open: the row the arrows are on never jumps back.
    func testArrowingFasterThanFilesOpen() async throws {
        let outline = try await tree("Project tree", listing: 4)
        var rows: [Int] = []
        for _ in 0 ..< 3 {
            try up()
            rows.append(outline.selectedRow)
            try await Task.sleep(nanoseconds: 15_000_000)
        }
        XCTAssertEqual(rows, [2, 1, 0], "one row a key")
        try await settle()
        XCTAssertEqual(model.activePath, "alpha.tex")
        XCTAssertEqual(outline.selectedRow, 0)
        assertKeyboard(in: outline, "after three quick arrows")
        try assertUnchanged("three quick arrows")
    }

    /// A file input twice had a row for each reference, all with one id: a
    /// reload could move the selection from one to another.
    func testAFileInputTwiceIsOneRowToArrowPast() async throws {
        files["main.tex"] = files["main.tex"]!.replacingOccurrences(of: "\\input{gamma}\n", with: "\\input{gamma}\n\\input{beta}\n\\input{none}\n\\input{none}\n")
        let outline = try await tree("Project tree", listing: 5) // alpha, beta, gamma, main, and none.tex to create
        let row = try XCTUnwrap((outline.dataSource as? SidebarTree.Coordinator)?.nodes["closed:beta.tex"]?.row)
        XCTAssertEqual(row.accessibilityLabel, "beta.tex, not open, included from main.tex and 1 more place; activate to open")
        for name in ["gamma.tex", "beta.tex", "alpha.tex"] {
            try up()
            try await settle()
            XCTAssertEqual(model.activePath, name, "one key press a file")
            assertKeyboard(in: outline, "arrowing onto \(name)")
        }
        for name in ["beta.tex", "gamma.tex"] {
            try down()
            try await settle()
            XCTAssertEqual(model.activePath, name)
        }
        try enter()
        try await settle()
        try press(6, "z")
        try await settle()
        try assertUnchanged(except: ["gamma.tex": "z" + files["gamma.tex"]!], "Return and a letter")
    }

    func testAClickOnTheFileTheArrowsShowedMovesTheKeyboard() async throws {
        let outline = try await tree("Project tree", listing: 4)
        try up()
        try await settle()
        assertKeyboard(in: outline, "arrowing")
        (outline.dataSource as? SidebarTree.Coordinator)?.clicked(row: outline.selectedRow, at: nil)
        try await settle()
        assertKeyboard(in: tv, "a click")
        try assertUnchanged("a click")
    }

    /// With the text hidden behind the page, arrowing shows it and still keeps the keyboard.
    func testArrowingShowsAHiddenEditorWithoutTheKeyboard() async throws {
        let outline = try await tree("Project tree", listing: 4)
        try XCTUnwrap(model.editorColumn).editorItem.isCollapsed = true
        XCTAssertTrue(window.makeFirstResponder(outline))
        try up()
        try await settle()
        XCTAssertFalse(model.editorIsHidden)
        XCTAssertEqual(model.activePath, "gamma.tex")
        assertKeyboard(in: outline, "arrowing with the text hidden")
        try assertUnchanged("arrowing with the text hidden")
    }

    /// A switch that is refused leaves the row selected; Return tries again.
    func testReturnAfterARefusedSwitchTriesAgain() async throws {
        let outline = try await tree("Project tree", listing: 4)
        try up()
        try await settle()
        try down()
        try await settle()
        XCTAssertEqual(model.activePath, "main.tex")
        model.pendingEdit = .init(path: "main.tex", nsRange: NSRange(location: 0, length: 0), text: "x", token: 1)
        try up()
        XCTAssertEqual(model.activePath, "main.tex", "refused while an edit waits")
        model.pendingEdit = nil // before the editor could apply it
        try await settle()
        XCTAssertEqual(outline.selectedRow, 2)
        assertKeyboard(in: outline, "a refused switch")
        try enter()
        try await settle()
        XCTAssertEqual(model.activePath, "gamma.tex")
        assertKeyboard(in: tv, "Return")
        try assertUnchanged("Return after a refused switch")
    }

    // MARK: the outline

    func testArrowingThroughTheOutlineKeepsTheKeyboardThere() async throws {
        UserDefaults.standard.set(OutlineKinds.everything.rawValue, forKey: OutlineKinds.defaultsKey) // labels are off by default
        let outline = try await tree("Outline", listing: 3) // One, its label, Two
        let coordinator = try XCTUnwrap(outline.dataSource as? SidebarTree.Coordinator)
        func row(_ title: String) throws -> Int {
            outline.row(forItem: try XCTUnwrap(coordinator.nodes.values.first { $0.row.title == title }))
        }
        let text = files["main.tex"]! as NSString
        let two = try row("Two"), one = try row("One"), label = try row("one")
        XCTAssertEqual([one, label, two], [two - 2, two - 1, two])
        outline.selectRowIndexes([one], byExtendingSelection: false)
        try await settle()
        assertKeyboard(in: outline, "a section")
        for _ in 0 ..< 2 { try down(); try await settle() }
        XCTAssertEqual(outline.selectedRow, two)
        try up() // onto the label, whose section is One
        try await settle()
        XCTAssertEqual(outline.selectedRow, label, "it stays on the label")
        XCTAssertEqual(tv.selectedRange().location, text.range(of: "\\label").location, "the text shows it")
        assertKeyboard(in: outline, "a label")
        try up() // the section the caret is already in
        try await settle()
        XCTAssertEqual(tv.selectedRange().location, text.range(of: "\\section{One}").location, "the text shows the section again")
        assertKeyboard(in: outline, "its section")
        try enter()
        try await settle()
        assertKeyboard(in: tv, "Return")
        try assertUnchanged("Return in the outline")
    }

    /// Escape in either tree goes back to the text without opening anything.
    func testEscapeInTheTreesGoesBackToTheText() async throws {
        for (label, rows) in [("Project tree", 4), ("Outline", 2)] {
            let outline = try await tree(label, listing: rows)
            assertKeyboard(in: outline, label)
            try press(53, "\u{1B}")
            try await settle()
            assertKeyboard(in: tv, "Escape in the \(label)")
            XCTAssertEqual(model.activePath, "main.tex")
            try assertUnchanged("Escape in the \(label)")
        }
    }

    // MARK: Go to Symbol

    /// The picker as it is used: its sheet, a typed name, ↓ and Return. Two
    /// files have a heading of that name. macOS puts the sheet on a display
    /// although the test's window is off every one, so this runs only on
    /// GitHub's own Macs, never over somebody's work.
    func testGoToSymbolShowsTheHeadingItNamedAndChangesNoText() async throws {
        try XCTSkipUnless(ProcessInfo.processInfo.environment["RUNNER_ENVIRONMENT"] == "github-hosted", "shows a sheet on the display")
        files["beta.tex"] = "Beta's text.\n\\section{Setup}\nMore.\n"
        files["gamma.tex"] = "Gamma's text.\n\nSome more.\n\\section{Setup}\nThe end.\n"
        try await open()
        // Each file is first opened by the picker, then only shown by it.
        for (name, line) in [("gamma.tex", 4), ("beta.tex", 2), ("gamma.tex", 4), ("beta.tex", 2)] {
            let what = "Return on \(name):\(line)"
            tv.setSelectedRange(NSRange(location: 0, length: 0))
            try await pick("Setup", in: name)
            try await wait(what) { model.activePath == name && window.attachedSheet == nil }
            try await settle()
            XCTAssertEqual(model.activePath, name, what)
            let caret = tv.selectedRange()
            XCTAssertEqual(caret.length, 0, what)
            let above = (files[name]! as NSString).substring(to: caret.location)
            XCTAssertEqual(above.components(separatedBy: "\n").count, line, "\(what): the caret's line")
            assertKeyboard(in: tv, what)
            try assertUnchanged(what)
        }
        try press(6, "z")
        try await settle()
        try assertUnchanged(except: ["beta.tex": "Beta's text.\nz\\section{Setup}\nMore.\n"], "a letter goes in at the caret")
    }

    /// Opens Go to Symbol, types `query`, and chooses the row for `name`.
    private func pick(_ query: String, in name: String) async throws {
        _ = CommandPaletteModel.perform(.goToSymbol, model: model, openWindow: EnvironmentValues().openWindow)
        try await wait("the sheet") { window.attachedSheet != nil }
        let sheet = try XCTUnwrap(window.attachedSheet)
        func all(_ v: NSView) -> [NSView] { v.subviews.flatMap { [$0] + all($0) } }
        func views<V: NSView>(_: V.Type) -> [V] { sheet.contentView.map(all)?.compactMap { $0 as? V } ?? [] }
        try await wait("the search field") { views(NSTextField.self).contains { $0.isEditable } }
        let field = try XCTUnwrap(views(NSTextField.self).first { $0.isEditable })
        if field.currentEditor() == nil { sheet.makeFirstResponder(field) }
        try XCTUnwrap(field.currentEditor() as? NSTextView).insertText(query, replacementRange: NSRange(location: NSNotFound, length: 0))

        let rows = ShellModel.symbolPickerEntries(query: query, outlines: await model.symbolPickerOutlinesOffMain())
        XCTAssertEqual(rows.count, 2)
        let row = try XCTUnwrap(rows.firstIndex { $0.path == name })
        try await wait("the two rows") { views(NSTableView.self).first?.numberOfRows == rows.count }
        try await settle()
        for _ in 0 ..< row { sheet.sendEvent(try event(125, "\u{F701}", in: sheet)) }
        try await settle()
        sheet.sendEvent(try event(36, "\r", in: sheet))
    }

    // MARK: a held Return

    /// As the app gets a key: past `HeldKey`, then to the window. (NSApp gives
    /// keys only to a key window, and no window is one in a test.)
    private func app(_ e: NSEvent) { if HeldKey.passes(e) { window.sendEvent(e) } }

    /// The repeats of the Return pressed in the tree are not typed. The next
    /// Return and its repeats are.
    func testAHeldReturnOnARowTypesNothing() async throws {
        let outline = try await tree("Project tree", listing: 4)
        try up()
        try await settle()
        XCTAssertTrue(window.firstResponder === outline)
        app(try event(36, "\r"))
        for _ in 0 ..< 3 { app(try event(36, "\r", repeated: true)) }
        try await settle() // the keyboard is in the text now
        assertKeyboard(in: tv, "Return")
        for _ in 0 ..< 3 { app(try event(36, "\r", repeated: true)) }
        try await settle()
        try assertUnchanged("a held Return")

        app(try event(36, "\r"))
        app(try event(36, "\r", repeated: true))
        app(try event(6, "z"))
        try await settle()
        try assertUnchanged(except: ["gamma.tex": "\n\nz" + files["gamma.tex"]!], "the next Return and its repeat")
    }

    /// `HeldKey` sees the keys the app gets: another key ends the watch.
    func testHeldKeySeesTheAppsKeys() throws {
        HostedWindowSupport.prepare()
        HeldKey.ignoreRepeats(of: try event(36, "\r"))
        NSApp.sendEvent(try event(36, "\r", repeated: true))
        XCTAssertFalse(HeldKey.passes(try event(36, "\r", repeated: true)), "a repeat does not end it")
        NSApp.sendEvent(try event(6, "z"))
        XCTAssertTrue(HeldKey.passes(try event(36, "\r", repeated: true)), "another key does")
    }

    func testARepeatOfTheReturnThatOpenedARowIsDropped() throws {
        HeldKey.ignoreRepeats(of: try event(36, "\r"))
        XCTAssertFalse(HeldKey.passes(try event(36, "\r", repeated: true)))
        XCTAssertFalse(HeldKey.passes(try event(36, "\r", repeated: true)))
        XCTAssertTrue(HeldKey.passes(try event(36, "\r", type: .keyUp)))
        XCTAssertTrue(HeldKey.passes(try event(36, "\r", repeated: true)), "a later Return repeats as usual")
        HeldKey.ignoreRepeats(of: try event(36, "\r"))
        XCTAssertTrue(HeldKey.passes(try event(6, "z")), "another key ends it")
        XCTAssertTrue(HeldKey.passes(try event(36, "\r", repeated: true)))
    }
}
