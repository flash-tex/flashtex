import XCTest
import FlashTeXAccessibility
@testable import FlashTeXMac

/// The unified palette keeps the commands' own ranking (#2742): "vim" put
/// Re-indent Lines (only its description says "Vim") first, highlighted,
/// above Toggle Vim keybindings, so ⏎ re-indented the document.
@MainActor
final class CommandPaletteRankTests: XCTestCase {
    private func command(_ c: AccessibilityCommand) -> PaletteEntry {
        PaletteEntry(id: "command:\(c)", title: c.entry.title, context: c.entry.menu, payload: .command(c))
    }

    func testATitleHitRanksAboveADescriptionHit() {
        // Table order: Re-indent Lines comes before Toggle Vim keybindings.
        let entries = AccessibilityCommand.allCases.map(command)
        let ids = entries.map(\.id)
        XCTAssertLessThan(ids.firstIndex(of: "command:\(AccessibilityCommand.reindentLines)")!,
                          ids.firstIndex(of: "command:\(AccessibilityCommand.toggleVimKeybindings)")!)
        let hits = PaletteEntry.filter(entries, query: "vim")
        XCTAssertEqual(hits.first?.payload, .command(.toggleVimKeybindings), "\(hits.map(\.title))")
        XCTAssertEqual(hits.map(\.payload), CommandPaletteModel.rows(matching: "vim").map { .command($0.id) },
                       "the palette orders commands as the command list does")
    }

    func testCommandsAndOtherEntriesMergeByRank() {
        let file = PaletteEntry(id: "file:vim.tex", title: "vim.tex", context: "Files", payload: .file(path: "vim.tex", open: true, from: nil))
        let hits = PaletteEntry.filter([command(.reindentLines), file, command(.toggleVimKeybindings)], query: "vim")
        // Title-prefix file (0) and title-hit command (0) keep table order; the description hit is last.
        XCTAssertEqual(hits.map(\.id), ["file:vim.tex", "command:\(AccessibilityCommand.toggleVimKeybindings)", "command:\(AccessibilityCommand.reindentLines)"])
        XCTAssertEqual(PaletteEntry.filter([file], query: "").map(\.id), ["file:vim.tex"])
    }
}
