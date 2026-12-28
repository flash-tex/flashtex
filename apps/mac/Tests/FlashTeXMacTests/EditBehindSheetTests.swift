import AppKit
import FlashTeXAccessibility
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// Edit > Bold and Underline changed the document behind an open sheet, and
/// autosave wrote it. A real sheet on the window's real content; the
/// commands run as the palette and the menus run them.
@MainActor
final class EditBehindSheetTests: XCTestCase {
    private static let text = "\\documentclass{article}\n\\begin{document}\n\\begin{center}\nSome words here.\n\\end{center}\n\\label{key}\n\\end{document}\n"

    private var window: NSWindow!
    private var sheet: NSWindow!
    private var tv: NSTextView!
    private var env = EnvironmentOverride()
    private var cache: URL!

    override func setUp() async throws {
        OwnerStateGuard.install()
        cache = FileManager.default.temporaryDirectory.appendingPathComponent("behind-sheet-\(UUID().uuidString)")
        env.set("FLASHTEX_V3_CACHE", cache.path)
        env.set("FLASHTEX_HOST", "none")
    }

    override func tearDown() async throws {
        if let sheet, window?.attachedSheet === sheet { window.endSheet(sheet) }
        window?.orderOut(nil)
        window?.contentView = nil
        window = nil; sheet = nil; tv = nil
        env.restore()
        try? FileManager.default.removeItem(at: cache)
    }

    private func settle() async throws { try await Task.sleep(nanoseconds: 250_000_000) }

    private func open() async throws -> ShellModel {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: Self.text)
        (window, tv) = try await MainThreadStall.hostEditor(model, size: NSSize(width: 1400, height: 800))
        try await settle()
        select()
        try await settle()
        return model
    }

    private func select() { tv.setSelectedRange((Self.text as NSString).range(of: "words")) }

    private func openSheet() async throws {
        sheet = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 300, height: 120), styleMask: [.titled])
        sheet.isReleasedWhenClosed = false
        // AppKit moves an off-screen window with a sheet, and the sheet, onto the display.
        sheet.alphaValue = 0
        window.alphaValue = 0
        let field = NSTextField(string: "field")
        sheet.contentView?.addSubview(field)
        window.beginSheet(sheet) { _ in }
        sheet.makeFirstResponder(field) // its text is selected, as in the Wrap sheet
        try await settle()
        XCTAssertTrue(window.attachedSheet === sheet)
        XCTAssertEqual([sheet.alphaValue, window.alphaValue], [0, 0], "neither is seen")
    }

    private func closeSheet() async throws {
        window.endSheet(sheet)
        try await settle()
        XCTAssertNil(window.attachedSheet)
    }

    private func perform(_ command: AccessibilityCommand, _ model: ShellModel) {
        _ = CommandPaletteModel.perform(command, model: model, openWindow: EnvironmentValues().openWindow)
    }

    func testBoldEmphasizeAndUnderlineLeaveTheTextBehindASheetAlone() async throws {
        let model = try await open()
        for (command, result) in [(AccessibilityCommand.boldSelection, "\\textbf{words}"), (.emphasizeSelection, "\\emph{words}"), (.underlineSelection, "\\underline{words}")] {
            try await openSheet()
            perform(command, model)
            try await settle()
            XCTAssertEqual(model.activeText, Self.text, "\(command) with a sheet open")
            XCTAssertNil(model.pendingEdit)
            try await closeSheet()
            model.updateActiveText(Self.text)
            try await settle()
            select()
            perform(command, model)
            try await settle()
            XCTAssertTrue(model.activeText.contains(result), "\(command) with the sheet closed")
            model.updateActiveText(Self.text)
            try await settle()
            select()
            try await settle()
        }
    }

    /// Every command that changes text, with a sheet open and without.
    func testEveryTextCommandWaitsForTheSheetToClose() async throws {
        let model = try await open()
        let commands = AccessibilityCommand.allCases.filter { $0.textChange != nil }
        XCTAssertGreaterThan(commands.count, 20)
        for command in commands {
            select()
            try await openSheet()
            XCTAssertTrue(model.sheetIsOpen, "the menu items are grey")
            var ran = false
            model.changeText(command) { ran = true }
            XCTAssertFalse(ran, "\(command) with a sheet open")
            if CommandPaletteModel.isRunnable(command) { perform(command, model) }
            XCTAssertEqual(model.activeText, Self.text, "\(command)")
            XCTAssertNil(model.pendingEdit, "\(command)")
            let sheets = model.editorNavigation
            XCTAssertFalse(sheets.wrapShown || sheets.wrapCommandShown || sheets.changeShown || sheets.renameShown || model.tableEditor.shown, "\(command) queued a sheet")
            try await closeSheet()
            XCTAssertFalse(model.sheetIsOpen)
            model.changeText(command) { ran = true }
            XCTAssertTrue(ran, "\(command) with the sheet closed")
        }
        XCTAssertEqual(model.activeText, Self.text)
    }

    /// The palette is a sheet too: what is chosen in it runs once it is gone.
    func testACommandChosenInThePaletteRunsAfterItCloses() async throws {
        let model = try await open()
        try await openSheet()
        model.afterSheet { self.perform(.boldSelection, model) }
        try await settle()
        XCTAssertEqual(model.activeText, Self.text)
        try await closeSheet()
        try await settle()
        XCTAssertTrue(model.activeText.contains("\\textbf{words}"), model.activeText)
    }

    /// The menu item of every such command goes through the check and is grey under a sheet.
    func testEveryTextCommandsMenuItemIsChecked() throws {
        let sources = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("Sources/FlashTeXMac")
        let lines = try ["FlashTeXMacApp.swift", "Navigation.swift", "EditorMenu.swift", "EditorFind.swift", "DiagnosticsPanel.swift"]
            .flatMap { try String(contentsOf: sources.appendingPathComponent($0), encoding: .utf8).components(separatedBy: "\n") }
        for command in AccessibilityCommand.allCases where command.textChange != nil {
            guard let title = command.entry.menuItem else { continue } // a key of the editor, or the system's Undo
            let i = try XCTUnwrap(lines.firstIndex { $0.contains("Button(\"\(title)\") { model.changeText(.\(command.rawValue)) {") }, "\(title) is not checked")
            XCTAssertTrue(lines[i + 1].contains(".disabled(") && lines[i + 1].contains("model.sheetIsOpen"), "\(title) is not greyed")
        }
    }
}
