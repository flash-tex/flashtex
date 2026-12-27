import AppKit
import HostedWindows
import XCTest
@testable import FlashTeXMac

/// Edit > Find > Find Next through macOS's own find bar. The bar takes the
/// text to look for from a pasteboard every app shares, and has no way to be
/// given another, so the test swaps that one for a private one inside this
/// process. Whether the bar honours the swap is itself under test, so this
/// runs only on GitHub's own Macs, never on somebody's.
@MainActor
final class FindNextTests: XCTestCase {
    private static let text = "\\documentclass{article}\n\\begin{document}\nSome words here.\nMore words there.\nLast words.\n\\end{document}\n"
    private var env = EnvironmentOverride()
    private var cache: URL!
    private var window: NSWindow!
    private var shared: NSPasteboard!, own: NSPasteboard!
    private var sharedCount = 0, asked = 0
    private var original: IMP?
    private static let make = class_getClassMethod(NSPasteboard.self, NSSelectorFromString("pasteboardWithName:"))

    override func setUp() async throws {
        try XCTSkipUnless(ProcessInfo.processInfo.environment["RUNNER_ENVIRONMENT"] == "github-hosted", "could write this Mac's shared search text")
        OwnerStateGuard.install()
        cache = FileManager.default.temporaryDirectory.appendingPathComponent("find-next-\(UUID().uuidString)")
        env.set("FLASHTEX_V3_CACHE", cache.path)
        env.set("FLASHTEX_HOST", "none")
        shared = NSPasteboard(name: .find)
        sharedCount = shared.changeCount
        own = .withUniqueName()
        try swapSearchPasteboard()
    }

    private func swapSearchPasteboard() throws {
        typealias Make = @convention(c) (AnyObject, Selector, NSString) -> NSPasteboard
        let method = try XCTUnwrap(Self.make), before = method_getImplementation(method), call = unsafeBitCast(before, to: Make.self)
        let own: NSPasteboard = own
        let swapped: @convention(block) (AnyObject, NSString) -> NSPasteboard = { [weak self] cls, name in
            guard name as String == NSPasteboard.Name.find.rawValue else { return call(cls, NSSelectorFromString("pasteboardWithName:"), name) }
            MainActor.assumeIsolated { self?.asked += 1 }
            return own
        }
        original = before
        method_setImplementation(method, imp_implementationWithBlock(swapped))
    }

    override func tearDown() async throws {
        if let original, let method = Self.make { method_setImplementation(method, original) }
        original = nil
        window?.orderOut(nil)
        window?.contentView = nil
        window = nil
        own?.releaseGlobally()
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
        XCTAssertTrue(window.makeFirstResponder(tv))
        tv.setSelectedRange(NSRange(location: 0, length: 0))
        own.clearContents()
        own.setString("words", forType: .string)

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

        XCTAssertGreaterThan(asked, 0, "the find bar asked for the private pasteboard")
        XCTAssertEqual(shared.changeCount, sharedCount, "the shared search text was written")
    }

    /// As the menu sends it; straight to the text when no window here can be key.
    private func findNext(in tv: NSTextView, _ model: ShellModel) {
        if NSApp.keyWindow === window { return EditorFindAction.send(.nextMatch, showing: model) }
        let item = NSMenuItem()
        item.tag = NSTextFinder.Action.nextMatch.rawValue
        tv.performTextFinderAction(item)
    }

    private func wait(_ what: String, _ cond: () -> Bool) async throws {
        let end = Date().addingTimeInterval(15)
        while !cond() {
            guard Date() < end else { return XCTFail("timed out waiting for \(what)") }
            try await Task.sleep(nanoseconds: 10_000_000)
        }
    }
}
