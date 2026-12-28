import AppKit
import XCTest
@testable import FlashTeXEditorCore
@testable import FlashTeXMac

/// Every text colour against every ground it is drawn on: the design tokens
/// and the built-in editor themes, light and dark, with and without Increase
/// Contrast, under each of the accent colours macOS offers. A new text or
/// surface token belongs in the lists below.
@MainActor
final class ContrastTests: XCTestCase {
    typealias Theme = EditorColorTheme
    typealias RGB = EditorColorTheme.Color

    /// macOS's accent colours (blue, purple, pink, red, orange, yellow, green, graphite).
    static let accents: [RGB] = [0x007AFF, 0x953D96, 0xF74F9E, 0xE0383E, 0xF7821B, 0xFFC726, 0x62BA46, 0x8C8C8C].map { RGB($0) }

    override func tearDown() {
        DS.Accent.override = nil
        DS.IncreaseContrast.override = nil
        EditorThemeRuntime.setCommentsDimmed(false)
        EditorThemeRuntime.install(EditorPreferences.shared.resolvedTheme)
    }

    private func resolve(_ color: NSColor, dark: Bool) -> RGB {
        var out = RGB(0)
        NSAppearance(named: dark ? .darkAqua : .aqua)!.performAsCurrentDrawingAppearance {
            out = EditorThemeTests.color(color.usingColorSpace(.sRGB)!)
        }
        return out
    }

    /// Runs `body` for every accent, appearance and Increase Contrast state.
    private func everywhere(_ body: @MainActor (_ dark: Bool, _ increased: Bool, _ context: String) -> Void) {
        for accent in Self.accents {
            DS.Accent.override = accent
            for increased in [false, true] {
                DS.IncreaseContrast.override = increased
                for dark in [false, true] {
                    body(dark, increased, "accent \(accent.hex) \(dark ? "dark" : "light")\(increased ? " increased" : "")")
                }
            }
        }
    }

    private static let panels: [(String, NSColor)] = [
        ("editor", DS.Palette.editorBackground), ("chrome", DS.Palette.windowChrome), ("raised", DS.Palette.raised),
    ]
    private static let bands: [(String, NSColor)] = [
        ("selection", DS.Palette.selectionFocused), ("unfocused selection", DS.Palette.selectionUnfocused),
        ("tab", DS.Palette.tabSelected), ("inactive tab", DS.Palette.tabSelectedInactive),
    ]
    private static let texts: [(String, NSColor)] = [
        ("primary", DS.Palette.textPrimary), ("secondary", DS.Palette.textSecondary), ("tertiary", DS.Palette.textTertiary),
        ("error", DS.Palette.severityError), ("warning", DS.Palette.severityWarning), ("info", DS.Palette.severityInfo),
        ("success", DS.Palette.severitySuccess), ("accent text", DS.Accent.text),
    ]

    func testInterfaceTextReadsOnEverySurface() {
        everywhere { dark, increased, context in
            for (textName, text) in Self.texts {
                let c = resolve(text, dark: dark)
                XCTAssertEqual(c.alpha, 255, "\(textName) is opaque")
                for (name, surface) in Self.panels {
                    let ground = resolve(surface, dark: dark)
                    XCTAssertGreaterThanOrEqual(c.contrast(with: ground), increased ? 7 : 4.5, "\(textName) on \(name), \(context)")
                    let hover = resolve(DS.Palette.hover, dark: dark).composited(over: ground)
                    XCTAssertGreaterThanOrEqual(c.contrast(with: hover), 4.5, "\(textName) on hovered \(name), \(context)")
                }
                for (name, band) in Self.bands {
                    XCTAssertGreaterThanOrEqual(c.contrast(with: resolve(band, dark: dark)), 4.5, "\(textName) on \(name), \(context)")
                }
            }
            // Badges: a severity word on its own tint.
            for (name, badge) in Self.texts where ["error", "warning", "info", "success"].contains(name) {
                let c = resolve(badge, dark: dark)
                let fill = c.withAlpha(DS.State.badgeFillOpacity).composited(over: resolve(DS.Palette.editorBackground, dark: dark))
                XCTAssertGreaterThanOrEqual(c.contrast(with: fill), 4.5, "\(name) badge, \(context)")
            }
            XCTAssertGreaterThanOrEqual(resolve(DS.Accent.buttonLabel, dark: dark).contrast(with: resolve(DS.Accent.buttonFill, dark: dark)),
                                        increased ? 7 : 4.5, "default button, \(context)")
        }
    }

    /// The pop-ups at the caret: every text in the completion list and the
    /// signature help, on their surface and (the list) on the chosen row.
    func testPopupTextReads() throws {
        let item = Completion.Suggestion(label: "\\frac", insertText: "\\frac{}{}", kind: .command, detail: "a fraction")
        let row = CompletionRowView(frame: NSRect(x: 0, y: 0, width: 400, height: 24))
        row.configure(item)
        let list = CompletionPopup()
        list.update(items: [item], selected: 0)
        let help = SignatureHelpPanel()
        let info = try XCTUnwrap(SignatureHelp.info(in: "\\frac{", caretUTF16: 6))
        let argument = try XCTUnwrap(info.display.active)
        let active = try XCTUnwrap(SignatureHelpPanel.attributed(info).attribute(.foregroundColor, at: argument.location, effectiveRange: nil) as? NSColor)
        func fields(_ v: NSView?) -> [NSTextField] { (v?.subviews ?? []).flatMap { [$0 as? NSTextField].compactMap { $0 } + fields($0) } }
        let inRow = fields(row).compactMap(\.textColor)
        let texts = inRow + fields(list.contentView).compactMap(\.textColor) + fields(help.contentView).compactMap(\.textColor) + [active]
        XCTAssertEqual(inRow.count, 2)
        XCTAssertGreaterThan(texts.count, 6)
        everywhere { dark, _, context in
            @MainActor func check(_ text: NSColor, on surface: NSColor, _ what: String) {
                let ground = resolve(surface, dark: dark)
                let shown = resolve(text, dark: dark).composited(over: ground)
                XCTAssertGreaterThanOrEqual(shown.contrast(with: ground), 4.5, "\(what), \(context)")
            }
            for (i, text) in texts.enumerated() { check(text, on: DS.Palette.raised, "text \(i)") }
            for text in inRow { check(text, on: DS.Palette.selectionFocused, "the chosen row") }
        }
    }

    /// Selected rows and tabs take the accent's hue, stand out from the panel,
    /// and look different once their window or list loses focus — also with the
    /// Graphite accent, which has no hue to tell them apart by.
    func testSelectionFollowsTheAccentAndShowsFocus() {
        var bands: Set<RGB> = []
        everywhere { dark, _, context in
            let ground = resolve(DS.Palette.editorBackground, dark: dark)
            let focused = resolve(DS.Palette.selectionFocused, dark: dark), unfocused = resolve(DS.Palette.selectionUnfocused, dark: dark)
            // No fainter than the JetBrains bands the app started with.
            XCTAssertGreaterThanOrEqual(focused.contrast(with: ground), dark ? 1.77 : 1.34, "selected row shows, \(context)")
            XCTAssertGreaterThanOrEqual(unfocused.contrast(with: ground), dark ? 1.55 : 1.3, "unfocused selected row shows, \(context)")
            XCTAssertGreaterThanOrEqual(focused.contrast(with: ground) / unfocused.contrast(with: ground), 1.1, "focus shows, \(context)")
            bands.insert(focused)
        }
        XCTAssertGreaterThanOrEqual(bands.count, Self.accents.count * 2, "one band per accent and appearance")
    }

    func testIncreaseContrastStrengthensBordersAndSurfacesStayOpaque() {
        DS.Accent.override = Self.accents[0]
        for dark in [false, true] {
            for (name, border) in [("panel border", DS.Palette.border), ("control border", DS.Palette.componentBorder)] {
                for (surface, color) in Self.panels {
                    DS.IncreaseContrast.override = true
                    XCTAssertGreaterThanOrEqual(resolve(border, dark: dark).contrast(with: resolve(color, dark: dark)), 3, "\(name) on \(surface), dark: \(dark)")
                }
            }
            for (name, surface) in Self.panels + Self.bands + [("preview", DS.Palette.previewGround)] {
                XCTAssertEqual(resolve(surface, dark: dark).alpha, 255, "\(name) needs nothing for Reduce Transparency")
            }
        }
    }

    /// The colours the editor really draws, through the same lookup it uses.
    func testEditorTextReadsInEveryBuiltInTheme() {
        for theme in Theme.builtIns {
            EditorThemeRuntime.install(theme)
            everywhere { dark, increased, context in
                @MainActor func color(_ role: Theme.Role) -> RGB { resolve(EditorThemeRuntime.color(role), dark: dark) }
                let ground = color(.background), line = color(.currentLine).composited(over: ground)
                let selection = color(.selection), match = color(.bracketMatch)
                let text = increased ? 7.0 : 4.5
                for role in Theme.Role.syntaxRoles + [.foreground, .conceal] {
                    let c = color(role)
                    XCTAssertGreaterThanOrEqual(c.contrast(with: ground), text, "\(theme.id) \(role), \(context)")
                    XCTAssertGreaterThanOrEqual(c.contrast(with: line), text, "\(theme.id) \(role) on the current line, \(context)")
                    // A selection is brief and has to be easy to see, so only plain
                    // text keeps 4.5:1 on it; syntax colours keep 3:1.
                    XCTAssertGreaterThanOrEqual(c.contrast(with: selection), role == .foreground ? 4.5 : 3, "\(theme.id) \(role) selected, \(context)")
                    if Theme.bracketRoles.contains(role) {
                        XCTAssertGreaterThanOrEqual(c.contrast(with: match), 4.5, "\(theme.id) \(role) matched, \(context)")
                    }
                }
                for role in [Theme.Role.gutterText, .gutterActiveText] {
                    XCTAssertGreaterThanOrEqual(color(role).contrast(with: color(.gutterBackground)), text, "\(theme.id) \(role), \(context)")
                }
                let gutter = color(.gutterBackground)
                XCTAssertGreaterThanOrEqual(color(.gutterActiveText).contrast(with: gutter) / color(.gutterText).contrast(with: gutter), 1.7,
                                            "\(theme.id) current line number stands out, \(context)")
                if theme.id == Theme.flashtex.id { // no fainter than the band the app started with
                    XCTAssertGreaterThanOrEqual(selection.contrast(with: ground), dark ? 1.77 : 1.34, "accent selection shows, \(context)")
                }
                XCTAssertGreaterThanOrEqual(selection.contrast(with: ground), 1.15, "\(theme.id) selection shows, \(context)")
                EditorThemeRuntime.setCommentsDimmed(true)
                XCTAssertGreaterThanOrEqual(color(.comment).contrast(with: ground), text, "\(theme.id) dimmed comment, \(context)")
                EditorThemeRuntime.setCommentsDimmed(false)
            }
        }
    }

    /// The default theme's selection is the accent; a theme or a user that
    /// chose a selection colour keeps it.
    func testEditorSelectionFollowsTheAccentUnlessChosen() {
        let selection = EditorThemeRuntime.color(.selection)
        EditorThemeRuntime.install(.flashtex)
        DS.Accent.override = Self.accents[0]; let blue = resolve(selection, dark: false)
        DS.Accent.override = Self.accents[6]; let green = resolve(selection, dark: false)
        XCTAssertNotEqual(blue, green)
        XCTAssertGreaterThan(green.green, green.blue)
        EditorThemeRuntime.install(.dracula)
        XCTAssertEqual(resolve(selection, dark: true), Theme.dracula.color(.selection, .dark))
        EditorThemeRuntime.install(Theme.flashtex.applying(.init(light: [.selection: RGB(0xFFEE00)])))
        XCTAssertEqual(resolve(selection, dark: false), RGB(0xFFEE00))
    }

    /// An editor without the keyboard draws a neutral selection, not the accent's.
    func testUnfocusedEditorSelectionIsNeutral() throws {
        DS.Accent.override = Self.accents[6]
        EditorThemeRuntime.install(.flashtex)
        let tv = NSTextView(frame: NSRect(x: 0, y: 0, width: 200, height: 60))
        tv.appearance = NSAppearance(named: .aqua)
        tv.string = String(repeating: " ", count: 60)
        tv.selectedTextAttributes[.backgroundColor] = EditorThemeRuntime.color(.selection)
        tv.selectAll(nil)
        let rep = try XCTUnwrap(tv.bitmapImageRepForCachingDisplay(in: tv.bounds))
        tv.cacheDisplay(in: tv.bounds, to: rep)
        let pixel = try XCTUnwrap(rep.colorAt(x: 20 * rep.pixelsWide / 200, y: 6 * rep.pixelsHigh / 60)?.usingColorSpace(.sRGB))
        let c = EditorThemeTests.color(pixel)
        XCTAssertLessThanOrEqual(abs(Int(c.green) - Int(c.blue)), 4, "neutral, got \(c.hex)")
    }
}
