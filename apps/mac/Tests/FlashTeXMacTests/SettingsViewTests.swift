import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// The Settings window: its search, the names VoiceOver reads, the notes that
/// follow a switch, and the appearance setting reaching the whole app.
@MainActor
final class SettingsViewTests: XCTestCase {
    private var suite = ""
    private var defaults: UserDefaults!

    override func setUp() {
        super.setUp()
        suite = "flashtex.tests.Settings.\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suite)
    }

    override func tearDown() {
        defaults.removePersistentDomain(forName: suite)
        NSApp?.appearance = nil
        super.tearDown()
    }

    // MARK: search

    private func found(_ query: String) -> [String] {
        SettingsIndex.results(for: query).flatMap { r in r.settings.map { "\(r.pane.title): \($0.name)" } }
    }

    func testSearchFindsSettingsByNameByOtherWordsAndByPane() {
        XCTAssertEqual(SettingsIndex.results(for: "  ").map(\.pane), SettingsPane.allCases, "no query: every pane, no settings")
        XCTAssertTrue(found("").isEmpty)
        XCTAssertEqual(found("line numbers"), ["Editor: Line numbers", "Editor: Relative line numbers"])
        XCTAssertEqual(found("dark"), ["General: Appearance"])
        XCTAssertEqual(found("SPELLCHECK"), ["Typing: Check spelling"])
        XCTAssertTrue(found("autocomplete").contains("Typing: Show completion list"))
        XCTAssertEqual(found("live share"), ["Live Share: Live Share (preview)"])
        XCTAssertTrue(found("zzz").isEmpty)
    }

    /// A control added to a pane has to be searchable too.
    func testEveryNamedControlIsInTheSearch() throws {
        let sources = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("Sources/FlashTeXMac")
        let files = ["SettingsView", "EnvironmentRulesSettings", "HybridConcealSettings", "TeXpandSettingsView"]
        let control = try NSRegularExpression(pattern: #"\b(?:Toggle|Picker|TextField)\("([^"\\]+)""#)
        let names = Set(SettingsPane.allCases.flatMap { $0.settings.map(\.name) })
        let partOfAnother: Set = ["Environment name", "New line starts with", "Commands"] // columns of a table, the field under Never conceal
        for file in files {
            let text = try String(contentsOf: sources.appendingPathComponent(file + ".swift"), encoding: .utf8)
            for m in control.matches(in: text, range: NSRange(text.startIndex..., in: text)) {
                let name = String(text[Range(m.range(at: 1), in: text)!])
                XCTAssertTrue(names.contains(name) || partOfAnother.contains(name), "\(file).swift: “\(name)” is not in SettingsPane.settings")
            }
        }
    }

    // MARK: VoiceOver

    private func host(_ pane: SettingsPane, _ prefs: EditorPreferences) -> NSWindow {
        let host = NSHostingView(rootView: SettingsPaneView(pane: pane, preferences: prefs).environment(ShellModel()))
        host.frame = NSRect(x: 0, y: 0, width: 560, height: 1600)
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: host.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = host
        window.orderFrontRegardless()
        host.layoutSubtreeIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.3))
        return window
    }

    private struct Spoken { let role: String; let name: String }

    private func spoken(_ element: Any, depth: Int = 0) -> [Spoken] {
        guard depth < 40, let e = element as? NSAccessibilityProtocol else { return [] }
        var out: [Spoken] = []
        if e.isAccessibilityElement(), let role = e.accessibilityRole() {
            let title = (e.accessibilityTitleUIElement() as? NSAccessibilityProtocol).flatMap { $0.accessibilityLabel() ?? $0.accessibilityValue() as? String }
            let name = [e.accessibilityLabel(), e.accessibilityTitle(), title].compactMap { $0 }.first { !$0.isEmpty } ?? ""
            out.append(Spoken(role: role.rawValue, name: name))
        }
        return out + (e.accessibilityChildren() ?? []).flatMap { spoken($0, depth: depth + 1) }
    }

    func testEverySwitchInEveryPaneHasAName() {
        let prefs = EditorPreferences(defaults: defaults)
        prefs.environmentRules = .init(indentByDefault: true, rules: [.init(environment: "itemize", indent: true, newLine: "\\item ")])
        for pane in SettingsPane.allCases {
            let window = host(pane, prefs)
            defer { window.orderOut(nil) }
            let all = spoken(window.contentView!)
            let switches = all.filter { $0.role == NSAccessibility.Role.checkBox.rawValue || $0.role.contains("Switch") }
            if [.general, .editor, .typing, .preview, .compile, .conceal].contains(pane) {
                XCTAssertFalse(switches.isEmpty, "\(pane): no switch found, so nothing was checked: \(all)")
            }
            for s in all where [NSAccessibility.Role.checkBox, .slider, .popUpButton, .button].map(\.rawValue).contains(s.role) || s.role.contains("Switch") {
                XCTAssertFalse(s.name.isEmpty, "\(pane): a \(s.role) has no name")
                XCTAssertFalse(s.name.contains("\\(") || s.name.contains("(row."), "\(pane): “\(s.name)” is source code")
            }
            if pane == .typing {
                XCTAssertTrue(all.contains { $0.name == "Indent the body of itemize" }, "\(all.map(\.name))")
            }
        }
    }

    // MARK: words

    func testCompileNotesMatchTheSwitch() {
        typealias C = CompilePreferencesSection
        XCTAssertTrue(C.autoCompileNote(on: true, canCompile: true).contains("as you type"))
        XCTAssertFalse(C.autoCompileNote(on: false, canCompile: true).contains("as you type"))
        XCTAssertTrue(C.autoCompileNote(on: false, canCompile: true).contains("⌘B"))
        XCTAssertNotEqual(C.strictNote(on: true), C.strictNote(on: false))
        XCTAssertTrue(C.strictNote(on: true).contains("stops at the first error"))
    }

    // MARK: appearance

    /// One setting for the whole app: windows, sheets and panels all follow it.
    func testAppearanceAppliesToEveryWindow() throws {
        _ = NSApplication.shared
        defaults.set("dark", forKey: EditorPreferences.Key.appearance.storageKey) // chosen in an earlier version
        let library = EditorThemeLibrary(directory: FileManager.default.temporaryDirectory.appendingPathComponent(suite))
        let prefs = EditorPreferences(defaults: defaults, installsTheme: true, themeLibrary: library)
        defer { EditorPreferences.shared.installTheme() }
        XCTAssertEqual(prefs.appearance, .dark, "the stored choice is kept")
        XCTAssertEqual(NSApp.appearance?.name, .darkAqua)
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 50, height: 50), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        XCTAssertEqual(window.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]), .darkAqua)
        prefs.appearance = .light
        XCTAssertEqual(window.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]), .aqua)
        prefs.appearance = .system
        XCTAssertNil(NSApp.appearance)
        // A preferences object of a test or a preview never touches the app.
        EditorPreferences(defaults: defaults).appearance = .dark
        XCTAssertNil(NSApp.appearance)
    }
}
