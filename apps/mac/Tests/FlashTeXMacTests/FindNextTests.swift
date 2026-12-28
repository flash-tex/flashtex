import AppKit
import HostedWindows
import XCTest
@testable import FlashTeXMac

/// Edit > Find > Find Next through macOS's own find bar, which takes the text
/// to look for from a pasteboard every app shares and may write it too. So
/// this runs only on GitHub's own Macs, which are thrown away after the job:
/// never on a Mac somebody uses, a self-hosted runner included.
@MainActor
final class FindNextTests: XCTestCase {
    private static let text = "\\documentclass{article}\n\\begin{document}\nSome words here.\nMore words there.\nLast words.\n\\end{document}\n"
    private var env = EnvironmentOverride()
    private var cache: URL!
    private var window: NSWindow!

    override func setUp() async throws {
        try XCTSkipUnless(ProcessInfo.processInfo.environment["RUNNER_ENVIRONMENT"] == "github-hosted", "writes the Mac's shared search text")
        OwnerStateGuard.install()
        cache = FileManager.default.temporaryDirectory.appendingPathComponent("find-next-\(UUID().uuidString)")
        env.set("FLASHTEX_V3_CACHE", cache.path)
        env.set("FLASHTEX_HOST", "none")
    }

    override func tearDown() async throws {
        window?.orderOut(nil)
        window?.contentView = nil
        window = nil
        env.restore()
        if let cache { try? FileManager.default.removeItem(at: cache) }
    }

    func testFindNextGoesRoundTheMatchesAndChangesNoText() async throws {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: Self.text, named: "main.tex")
        let tv: NSTextView
        (window, tv) = try await MainThreadStall.hostEditor(model)
        try await wait("the text") { tv.string == Self.text }
        window.makeKey()
        XCTAssertTrue(window.makeFirstResponder(tv))
        let search = NSPasteboard(name: .find)
        // Edit > Find > Use Selection for Find: the find bar takes the text itself.
        tv.setSelectedRange((Self.text as NSString).range(of: "words"))
        let use = NSMenuItem()
        use.tag = NSTextFinder.Action.setSearchString.rawValue
        tv.performTextFinderAction(use)
        tv.setSelectedRange(NSRange(location: 0, length: 0))
        try await wait("the search text") { search.string(forType: .string) == "words" }
        let before = search.changeCount
        defer { print("[find-next] shared search text: counter \(before) -> \(search.changeCount), key window \(NSApp.keyWindow === window)") }

        let ns = Self.text as NSString
        var matches: [NSRange] = [], from = 0
        while case let r = ns.range(of: "words", range: NSRange(location: from, length: ns.length - from)), r.length > 0 { matches.append(r); from = NSMaxRange(r) }
        XCTAssertEqual(matches.count, 3)
        for (i, match) in (matches + [matches[0]]).enumerated() {
            findNext(in: tv, model)
            try await wait("match \(i + 1)") { tv.selectedRange() == match }
            XCTAssertEqual(tv.string, Self.text)
            XCTAssertEqual(model.activeText, Self.text)
        }
        XCTAssertTrue(window.firstResponder === tv, "the keyboard is in the text")

        // The match is what the user sees selected, so that is what a letter replaces.
        let key = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                 windowNumber: window.windowNumber, context: nil, characters: "z", charactersIgnoringModifiers: "z",
                                                 isARepeat: false, keyCode: 6))
        window.sendEvent(key)
        XCTAssertEqual(tv.string, ns.replacingCharacters(in: matches[0], with: "z"))
    }

    /// As the menu sends it; straight to the text when no window here can be key.
    private func findNext(in tv: NSTextView, _ model: ShellModel) {
        if NSApp.keyWindow === window { return EditorFindAction.send(.nextMatch, showing: model) }
        let item = NSMenuItem()
        item.tag = NSTextFinder.Action.nextMatch.rawValue
        tv.performTextFinderAction(item)
    }

    private struct TimedOut: Error { var what: String }

    private func wait(_ what: String, _ cond: () -> Bool) async throws {
        let end = Date().addingTimeInterval(10)
        while !cond() {
            guard Date() < end else { throw TimedOut(what: what) }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
    }
}
