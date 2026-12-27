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

    private struct Spoken { let role: String; let subrole: String; let name: String }

    /// SwiftUI's accessibility nodes answer the AppKit calls without declaring
    /// the protocol, so they are asked by selector.
    private func ask(_ object: NSObject, _ name: String) -> Any? {
        let selector = Selector((name))
        return object.responds(to: selector) ? object.perform(selector)?.takeUnretainedValue() : nil
    }

    private func spoken(_ element: Any, depth: Int = 0) -> [Spoken] {
        guard depth < 40, let e = element as? NSObject else { return [] }
        var out: [Spoken] = []
        if let role = ask(e, "accessibilityRole") as? String {
            let title = (ask(e, "accessibilityTitleUIElement") as? NSObject).flatMap { ask($0, "accessibilityLabel") as? String ?? ask($0, "accessibilityValue") as? String }
            let name = [ask(e, "accessibilityLabel") as? String, ask(e, "accessibilityTitle") as? String, title].compactMap { $0 }.first { !$0.isEmpty } ?? ""
            out.append(Spoken(role: role, subrole: ask(e, "accessibilitySubrole") as? String ?? "", name: name))
        }
        return out + (ask(e, "accessibilityChildren") as? [Any] ?? []).flatMap { spoken($0, depth: depth + 1) }
    }

    /// SwiftUI builds its accessibility tree only for an app that something
    /// like VoiceOver is reading; this says so for the test process.
    private func setAccessibilityClient(_ on: Bool) {
        _ = NSApplication.shared.perform(Selector(("accessibilitySetValue:forAttribute:")), with: on as NSNumber, with: "AXEnhancedUserInterface")
    }

    func testEverySwitchInEveryPaneHasAName() {
        setAccessibilityClient(true)
        defer { setAccessibilityClient(false) }
        let prefs = EditorPreferences(defaults: defaults)
        prefs.environmentRules = .init(indentByDefault: true, rules: [.init(environment: "itemize", indent: true, newLine: "\\item ")])
        for pane in SettingsPane.allCases {
            let window = host(pane, prefs)
            defer { window.orderOut(nil) }
            _ = spoken(window.contentView!) // the first reading starts the tree
            RunLoop.main.run(until: Date().addingTimeInterval(0.2))
            let all = spoken(window.contentView!)
            let switches = all.filter { $0.role == NSAccessibility.Role.checkBox.rawValue || $0.role.contains("Switch") }
            if [.general, .editor, .typing, .preview, .compile, .conceal].contains(pane) {
                XCTAssertFalse(switches.isEmpty, "\(pane): no switch found, so nothing was checked: \(all)")
            }
            // The parts of a stepper or a scroll bar are the system's: VoiceOver
            // reads them as "increment arrow button", "decrement page button".
            let systemParts = [NSAccessibility.Subrole.incrementArrow, .decrementArrow, .incrementPage, .decrementPage].map(\.rawValue)
            for s in all where !systemParts.contains(s.subrole) && [NSAccessibility.Role.checkBox, .slider, .popUpButton, .button, .incrementor].map(\.rawValue).contains(s.role) || s.role.contains("Switch") {
                XCTAssertFalse(s.name.isEmpty, "\(pane): a \(s.role) \(s.subrole) has no name")
                XCTAssertFalse(s.name.contains("\\(") || s.name.contains("(row."), "\(pane): “\(s.name)” is source code")
            }
            if pane == .typing {
                XCTAssertTrue(all.contains { $0.name == "Indent the body of itemize" }, "\(all.map(\.name))")
            }
        }
    }

    // MARK: sidebar

    private func views<V: NSView>(_ type: V.Type, in view: NSView) -> [V] {
        (view as? V).map { [$0] } ?? view.subviews.flatMap { views(type, in: $0) }
    }

    /// The sidebar keeps its width, every pane name fits in it, and the search
    /// field has the same space above it as at its sides.
    func testSidebarFitsItsNamesAndSearchField() throws {
        let window = HostedWindowSupport.window(contentRect: NSRect(origin: .zero, size: DS.Layout.settingsMinSize), styleMask: [.titled, .resizable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.orderOut(nil) }
        HostedWindowSupport.prepare()
        window.contentViewController = NSHostingController(rootView: SettingsRootView().environment(ShellModel()))
        window.setContentSize(DS.Layout.settingsMinSize)
        window.orderFrontRegardless()
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        let content = try XCTUnwrap(window.contentView)
        let list = try XCTUnwrap(views(NSTableView.self, in: content).first)
        let search = try XCTUnwrap(views(NSSearchField.self, in: content).first)
        let sidebar = try XCTUnwrap(list.enclosingScrollView)
        XCTAssertGreaterThanOrEqual(sidebar.frame.width, DS.Layout.settingsSidebarWidth)

        let field = search.convert(search.bounds, to: sidebar), room = sidebar.bounds
        let above = sidebar.isFlipped ? field.minY - room.minY : room.maxY - field.maxY
        XCTAssertEqual(field.minX - room.minX, DS.Space.m, accuracy: 1)
        XCTAssertEqual(room.maxX - field.maxX, DS.Space.m, accuracy: 1)
        XCTAssertEqual(above, DS.Space.m, accuracy: 1)

        let font = NSFont.systemFont(ofSize: NSFont.systemFontSize)
        for pane in SettingsPane.allCases {
            let name = (pane.title as NSString).size(withAttributes: [.font: font]).width
            XCTAssertLessThanOrEqual(name + 64, sidebar.frame.width, "\(pane.title): the icon and margins take about 64 points")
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
