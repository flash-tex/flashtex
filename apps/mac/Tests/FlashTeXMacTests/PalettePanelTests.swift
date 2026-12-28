import AppKit
import FlashTeXAccessibility
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// The command palette floats over the window instead of being a sheet, and
/// nothing opens or edits behind it or behind a sheet.
@MainActor
final class PalettePanelTests: XCTestCase {
    private static let text = "\\documentclass{article}\n\\begin{document}\nSome words here.\n\\end{document}\n"
    private var env = EnvironmentOverride()
    private var cache: URL!
    private var window: NSWindow?

    override func setUp() async throws {
        OwnerStateGuard.install()
        cache = FileManager.default.temporaryDirectory.appendingPathComponent("palette-panel-\(UUID().uuidString)")
        env.set("FLASHTEX_V3_CACHE", cache.path)
        env.set("FLASHTEX_HOST", "none")
    }

    override func tearDown() async throws {
        if let window, let sheet = window.attachedSheet { window.endSheet(sheet) }
        window?.orderOut(nil)
        window?.contentView = nil
        window = nil
        env.restore()
        try? FileManager.default.removeItem(at: cache)
    }

    private func settle() async throws { try await Task.sleep(nanoseconds: 300_000_000) }

    func testThePaletteFloatsAndClosesWithoutTouchingTheText() async throws {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: Self.text)
        let (window, tv) = try await MainThreadStall.hostEditor(model)
        self.window = window
        try await settle()
        tv.setSelectedRange((Self.text as NSString).range(of: "words"))
        try await settle()
        func palette() -> NSWindow? { window.childWindows?.first { $0.title == "Command Palette" } }

        model.commandPaletteShown = true
        try await settle()
        let panel = try XCTUnwrap(palette())
        XCTAssertNil(window.attachedSheet, "a panel, not a sheet")
        XCTAssertTrue(HostedWindowSupport.isClearOfEveryDisplay(panel))
        XCTAssertTrue(window.frame.contains(panel.frame), "\(panel.frame) in \(window.frame)")
        XCTAssertTrue(model.sheetIsOpen, "the menu items that edit are grey")
        model.changeText(.boldSelection) { model.wrapSelectionBold() }
        XCTAssertNil(model.pendingEdit)
        model.presentGoToLine()
        model.presentSymbolPicker()
        model.projectSearch.present()
        XCTAssertFalse(model.editorNavigation.goToLineShown || model.editorNavigation.symbolPickerShown || model.projectSearch.shown)

        panel.cancelOperation(nil)
        XCTAssertNil(palette())
        XCTAssertFalse(model.commandPaletteShown || model.sheetIsOpen)
        XCTAssertEqual(model.activeText, Self.text)
        _ = CommandPaletteModel.perform(.boldSelection, model: model, openWindow: EnvironmentValues().openWindow)
        try await settle()
        XCTAssertTrue(model.activeText.contains("\\textbf{words}"), model.activeText)

        // Under a sheet it neither opens nor waits to open.
        let sheet = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 300, height: 120), styleMask: [.titled])
        sheet.isReleasedWhenClosed = false
        // AppKit moves an off-screen window with a sheet, and the sheet, onto the display.
        sheet.alphaValue = 0
        window.alphaValue = 0
        window.beginSheet(sheet) { _ in }
        try await settle()
        model.commandPaletteShown = true
        try await settle()
        XCTAssertNil(palette())
        XCTAssertFalse(model.commandPaletteShown)
        window.endSheet(sheet)
        try await settle()
        XCTAssertNil(palette())
    }

    func testARowShowsOneShortcutAndIsPressable() throws {
        func row(_ command: AccessibilityCommand) -> PaletteResultsView.Row {
            PaletteEntry(id: "\(command)", title: command.entry.title, context: command.entry.menu, payload: .command(command)).resultRow
        }
        XCTAssertNil(row(.checkForUpdates).shortcut, "its menu path is not a key")
        XCTAssertNil(row(.selectPreviewItemSource).shortcut)
        XCTAssertEqual(row(.commandPalette).shortcut, "⌘⇧P")
        for command in AccessibilityCommand.allCases { XCTAssertFalse(row(command).shortcut?.contains(">") ?? false, "\(command)") }

        let shown = AccessibilityCommand.allCases.map(row).map { [$0.title, $0.context, $0.shortcut ?? ""].joined(separator: " ") }.joined(separator: "\n")
        XCTAssertEqual(shown.lowercased().components(separatedBy: "check for updates").count - 1, 1)

        let cell = PaletteCellView()
        cell.configure(with: row(.commandPalette))
        var pressed = 0
        cell.onPress = { pressed += 1 }
        XCTAssertEqual(cell.accessibilityRole(), .button)
        XCTAssertTrue(cell.accessibilityPerformPress())
        XCTAssertEqual(pressed, 1)
    }

    func testTheTypedWordsAreBoldInATitle() {
        XCTAssertEqual(PaletteCellView.matches(of: "RES mod", in: "Modelling results"), [NSRange(location: 10, length: 3), NSRange(location: 0, length: 3)])
        XCTAssertEqual(PaletteCellView.matches(of: "sin", in: "Cosine and İsin"), [NSRange(location: 2, length: 3)])
        XCTAssertEqual(PaletteCellView.matches(of: "", in: "Results"), [])
    }

    func testEveryTextFileOfTheFolderIsListedOnce() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("palette-files-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root.appendingPathComponent("notes"), withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        for name in ["main.tex", "refs.bib", "notes/todo.txt", "plot.png"] { try "x".write(to: root.appendingPathComponent(name), atomically: true, encoding: .utf8) }
        let files = ProjectFolderFiles()
        files.follow(root)
        await files.settled()
        let open = PaletteEntry(id: "file:main.tex", title: "main.tex", context: "open", payload: .file(path: "main.tex", open: true, from: nil))
        let rows = CommandPalette.folderEntries(files.items.map(\.path), besides: [open])
        XCTAssertEqual(Set(rows.map(\.title)), ["refs.bib", "notes/todo.txt"], "not the open file again, nor a figure")
        XCTAssertEqual(rows.first?.payload, .file(path: rows[0].title, open: false, from: nil))
    }

    func testCitationsAreListedAndOpenTheirEntry() async throws {
        _ = NSApplication.shared
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("palette-cites-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let main = "\\documentclass{article}\n\\begin{document}\n\\cite{knuth84}\n\\bibliography{refs}\n\\begin{thebibliography}{9}\n\\bibitem{own} Mine.\n\\end{thebibliography}\n\\end{document}\n"
        let bib = "@book{lamport,\n  title={LaTeX}\n}\n\n@book{knuth84,\n  author={Knuth}, year={1984}, title={The TeXbook}\n}\n"
        try main.write(to: root.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        try bib.write(to: root.appendingPathComponent("refs.bib"), atomically: true, encoding: .utf8)
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)

        let entries = await CommandPalette.citationEntries(m.bibliographySources(), indexed: [])
        XCTAssertEqual(entries.map(\.title), ["lamport", "knuth84", "own"])
        XCTAssertEqual(entries[1].context, "Knuth 1984 · The TeXbook · refs.bib")
        XCTAssertEqual(PaletteEntry.filter(entries, query: "texbook").map(\.title), ["knuth84"], "found by its title")

        guard case .citation(let own, let ownPath?) = entries[2].payload else { return XCTFail("payload") }
        await m.goToCitation(own, in: ownPath)
        XCTAssertEqual((m.activeText as NSString).substring(with: try XCTUnwrap(m.selection).nsRange), "own")
        guard case .citation(let key, let path?) = entries[1].payload else { return XCTFail("payload") }
        await m.goToCitation(key, in: path)
        XCTAssertEqual(m.activePath, "refs.bib", "the closed file opens")
        XCTAssertEqual(m.selection?.nsRange.location, (bib as NSString).range(of: "@book{knuth84,").location)
    }
}
