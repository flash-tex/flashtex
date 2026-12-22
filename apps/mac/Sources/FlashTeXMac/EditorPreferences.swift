import AppKit
import Observation
import SwiftUI

/// Persisted editor display preferences (owner: mac-preferences).
///
/// One `@Observable` singleton (`EditorPreferences.shared`) with typed,
/// clamped properties. Every setter validates the new value, publishes an
/// observation mutation, bumps `generation`, and writes through to the backing
/// `UserDefaults` under a versioned key set (`FlashTeX.EditorPreferences.v1.*`
/// plus a `schemaVersion` stamp). Absent or invalid stored values load as the
/// documented default (or the nearest valid value) and are written back, so
/// the stored set is always valid after `load()`.
///
/// Integration seam for the source editor (its file is owned by another lane):
/// `apply(to:)` pushes the display preferences into an `NSTextView`, and
/// `observeApplying(to:)` keeps doing so whenever a property changes. Which
/// property needs which `NSTextView` update:
///
/// | property                | NSTextView update (`apply(to:)` does all of these)                      |
/// |-------------------------|--------------------------------------------------------------------------|
/// | `fontFamily`, `fontSize`| `font` (re-fonts the whole storage and the typing attributes) and the   |
/// |                         | tab interval, which is measured in the new font                          |
/// | `tabWidth`              | `defaultParagraphStyle.defaultTabInterval`, typing attributes and the    |
/// |                         | paragraph style of the existing text (attribute-only storage edit: no    |
/// |                         | text change notification, no undo step)                                  |
/// | `indentStyle`           | nothing in AppKit; the editor's Tab key handler reads `indentString`     |
/// | `lineWrapping`          | text container width tracking / size, horizontal resizability and the    |
/// |                         | enclosing scroll view's horizontal scroller                              |
/// | `appearance`            | `appearance` of the enclosing scroll view (or the text view when there   |
/// |                         | is none); dynamic colours (label, text background, insertion point)      |
/// |                         | follow it on the next draw                                               |
/// | `autoCloseBraces`       | nothing in AppKit; the editor's typing handler reads the flag            |
/// | `completionPopup`       | nothing in AppKit; `CompletingTextView.requestCompletion` reads the flag |
/// | `spellCheck`            | nothing here; `LaTeXSpellChecker` observes the flag                      |
/// | `followCaretInPreview`  | nothing in AppKit; `CaretFollow` reads the flag before each follow        |
/// | `highlightCaretInPreview` | the preview panes mark the caret again (`EngineV3CaretMark.enabled`)   |
/// | `relativeLineNumbers`   | `LineNumberGutter.relativeLineNumbers` on the scroll view's ruler         |
/// | `autosave`              | nothing here; `ShellModel.scheduleAutosave` reads the flag                |
/// | `environmentRules`      | nothing in AppKit; the Return key, environment completions, Wrap in     |
/// |                         | Environment and Re-indent read it (EnvironmentEditingRules.swift)       |
/// | `codeThemeID`,          | `EditorThemeRuntime.install` (every editor colour is a dynamic colour   |
/// | `themeOverrides`        | reading the installed theme: a redraw, no re-lex, no repaint), plus the |
/// |                         | text view's ground, caret and selection colours (EditorThemes.swift)    |
/// | `lineHeight`            | the paragraph style's `lineHeightMultiple` (same pass as `tabWidth`)     |
/// | `ligatures`             | `font` (a descriptor with the ligature features switched off)            |
/// | `showLineNumbers`       | nothing here; `EditorPane` passes it to `SourceEditorView`               |
/// | `highlightCurrentLine`, | a redraw; the coordinator's background decorator reads both flags        |
/// | `showInvisibles`        | (SourceEditorView.swift, EditorDisplayOptions.swift)                     |
/// | `conceal`               | `ConcealController.update(settings:)` on the view's controller: drops    |
/// |                         | its spans and re-lays out the text (HybridConcealDisplay.swift)          |
///
/// Reading a property inside `withObservationTracking` (or a SwiftUI body)
/// registers for its changes; `generation` changes with every property.
@Observable @MainActor
final class EditorPreferences {
    /// Process-wide instance backed by `UserDefaults.standard`.
    static let shared = EditorPreferences(defaults: .standard, installsTheme: true, themeLibrary: .shared)

    // MARK: value types

    enum Appearance: String, CaseIterable, Identifiable, Sendable {
        case system, light, dark
        var id: String { rawValue }
        var label: String {
            switch self { case .system: "System"; case .light: "Light"; case .dark: "Dark" }
        }
        /// The AppKit appearance to install on the editor; nil follows the window.
        var nsAppearance: NSAppearance? {
            switch self {
            case .system: nil
            case .light: NSAppearance(named: .aqua)
            case .dark: NSAppearance(named: .darkAqua)
            }
        }
        /// SwiftUI `.preferredColorScheme` value; nil follows the system.
        var colorScheme: ColorScheme? {
            switch self { case .system: nil; case .light: .light; case .dark: .dark }
        }
        /// Whether the preview's dark toggle should start on, given whether the
        /// system appearance is dark right now (pure, for tests).
        func prefersDarkPreview(systemIsDark: Bool) -> Bool {
            switch self { case .system: systemIsDark; case .light: false; case .dark: true }
        }
    }

    enum IndentStyle: String, CaseIterable, Identifiable, Sendable {
        case spaces, tabs
        var id: String { rawValue }
        var label: String { self == .spaces ? "Spaces" : "Tab character" }
    }

    /// Everything the editor displays, as one Equatable value (for observers
    /// that want to diff, and for tests).
    struct Snapshot: Equatable, Sendable {
        var fontFamily: String?
        var fontSize: Double
        var lineWrapping: Bool
        var tabWidth: Int
        var indentStyle: IndentStyle
        var appearance: Appearance
        var autoCloseBraces: Bool
        var completionPopup: Bool
        var spellCheck: Bool
        var vimKeybindings: Bool
        var followCaretInPreview: Bool
        var highlightCaretInPreview: Bool
        var relativeLineNumbers: Bool
        var autosave: Bool
        var environmentRules: EnvironmentEditingRules
        var codeThemeID: String
        var themeOverrides: EditorColorTheme.Overrides
        var lineHeight: Double
        var ligatures: Bool
        var showLineNumbers: Bool
        var highlightCurrentLine: Bool
        var showInvisibles: Bool
        var conceal: HybridConceal.Settings
    }

    // MARK: defaults and ranges

    static let fontSizeRange: ClosedRange<Double> = 8...36
    /// Default editor leading: JetBrains ships 1.2 (`FontPreferences.DEFAULT_LINE_SPACING`).
    static let lineHeightMultiple: CGFloat = 1.2
    /// Line height multiples Settings offers (`lineHeight`).
    static let lineHeightRange: ClosedRange<Double> = 1.0...2.0
    /// What the Settings picker calls the nil (default) family.
    static var defaultFaceLabel: String {
        EditorFontRegistration.registerIfNeeded() ? "JetBrains Mono (default)" : "System monospaced"
    }
    static let tabWidthRange: ClosedRange<Int> = 2...8

    static let defaultSnapshot = Snapshot(
        fontFamily: nil, fontSize: 13, lineWrapping: true, tabWidth: 4, indentStyle: .spaces,
        appearance: .system, autoCloseBraces: true, completionPopup: true, spellCheck: true,
        vimKeybindings: false, followCaretInPreview: true, highlightCaretInPreview: true, relativeLineNumbers: false, autosave: true,
        environmentRules: .conventional, codeThemeID: EditorColorTheme.defaultID, themeOverrides: .init(),
        lineHeight: Double(lineHeightMultiple), ligatures: true, showLineNumbers: true, highlightCurrentLine: true,
        showInvisibles: false, conceal: .default)

    // MARK: storage keys (versioned)

    /// Bump when the meaning or encoding of a stored value changes; add a
    /// migration step in `migrate(_:)` that reads the old keys and writes the
    /// new ones. Values live under `FlashTeX.EditorPreferences.v<N>.<name>`
    /// so old and new sets can coexist during migration.
    nonisolated static let schemaVersion = 1
    nonisolated static let schemaVersionKey = "FlashTeX.EditorPreferences.schemaVersion"

    enum Key: String, CaseIterable {
        case fontFamily, fontSize, lineWrapping, tabWidth, indentStyle, appearance, autoCloseBraces, completionPopup, spellCheck
        case vimKeybindings, followCaretInPreview, highlightCaretInPreview, relativeLineNumbers, autosave, environmentRules
        case codeThemeID, themeOverrides, lineHeight, ligatures, showLineNumbers, highlightCurrentLine, showInvisibles
        case conceal
        case checkForUpdatesAutomatically, lastUpdateCheck, skippedUpdateVersion
        var storageKey: String { "FlashTeX.EditorPreferences.v\(EditorPreferences.schemaVersion).\(rawValue)" }
    }

    /// Update-check settings (UpdateChecker.swift). Kept out of `Snapshot`
    /// so a recorded check timestamp never re-applies the editor display
    /// preferences to every text view.
    struct UpdateSettings: Equatable, Sendable {
        /// Background check after launch, at most once per 24 h; default OFF
        /// (#694: background checking is opt-in).
        var checkForUpdatesAutomatically: Bool = false
        var lastUpdateCheck: Date?
        /// The tag (`v0.1.9`) the user chose “Skip This Version” for; the
        /// background check stays quiet about it, a manual check still shows it.
        var skippedUpdateVersion: String?
    }
    static let defaultUpdateSettings = UpdateSettings()

    // MARK: state

    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private var storage = EditorPreferences.defaultSnapshot
    @ObservationIgnored private var updateStorage = EditorPreferences.defaultUpdateSettings
    /// Keys whose stored value was absent or invalid at the last `load()` and
    /// were replaced by a valid one (evidence for tests and the handoff).
    @ObservationIgnored private(set) var lastLoadRepairs: [Key] = []
    /// Incremented on every actual value change and on `load()`; a set that
    /// clamps to the current value is a no-op.
    private(set) var generation = 0

    /// Whether this instance installs its theme into `EditorThemeRuntime`
    /// (the process-wide colours): only `shared` does, so a test's private
    /// instance never recolours the app.
    @ObservationIgnored private let installsTheme: Bool
    /// Where user themes are looked up (`codeThemeID` naming a file theme).
    @ObservationIgnored let themeLibrary: EditorThemeLibrary?

    /// `defaults`: the backing store; tests pass a temporary suite.
    init(defaults: UserDefaults, installsTheme: Bool = false, themeLibrary: EditorThemeLibrary? = nil) {
        self.defaults = defaults
        self.installsTheme = installsTheme
        self.themeLibrary = themeLibrary
        load()
    }

    // MARK: typed, clamped properties

    /// Installed monospaced family, or nil for the system monospaced face.
    /// An unknown or proportional family is rejected in favour of nil.
    var fontFamily: String? {
        get { access(keyPath: \.fontFamily); return storage.fontFamily }
        set { update(\.fontFamily, \.fontFamily, Self.validatedFontFamily(newValue), key: .fontFamily) }
    }

    /// Points, clamped to `fontSizeRange`; non-finite input keeps the default.
    var fontSize: Double {
        get { access(keyPath: \.fontSize); return storage.fontSize }
        set { update(\.fontSize, \.fontSize, Self.clampedFontSize(newValue), key: .fontSize) }
    }

    var lineWrapping: Bool {
        get { access(keyPath: \.lineWrapping); return storage.lineWrapping }
        set { update(\.lineWrapping, \.lineWrapping, newValue, key: .lineWrapping) }
    }

    /// Columns per tab stop, clamped to `tabWidthRange`.
    var tabWidth: Int {
        get { access(keyPath: \.tabWidth); return storage.tabWidth }
        set { update(\.tabWidth, \.tabWidth, Self.clampedTabWidth(newValue), key: .tabWidth) }
    }

    var indentStyle: IndentStyle {
        get { access(keyPath: \.indentStyle); return storage.indentStyle }
        set { update(\.indentStyle, \.indentStyle, newValue, key: .indentStyle) }
    }

    /// Editor appearance; also the default of the preview's dark toggle.
    var appearance: Appearance {
        get { access(keyPath: \.appearance); return storage.appearance }
        set { update(\.appearance, \.appearance, newValue, key: .appearance) }
    }

    /// Consumed by the editor lane's auto-close feature.
    var autoCloseBraces: Bool {
        get { access(keyPath: \.autoCloseBraces); return storage.autoCloseBraces }
        set { update(\.autoCloseBraces, \.autoCloseBraces, newValue, key: .autoCloseBraces) }
    }

    /// Whether the completion list may open (typing, Esc, ⌃Space).
    var completionPopup: Bool {
        get { access(keyPath: \.completionPopup); return storage.completionPopup }
        set { update(\.completionPopup, \.completionPopup, newValue, key: .completionPopup) }
    }

    /// Red underlines for misspelled prose in the source editor (LaTeXSpellCheck.swift).
    var spellCheck: Bool {
        get { access(keyPath: \.spellCheck); return storage.spellCheck }
        set { update(\.spellCheck, \.spellCheck, newValue, key: .spellCheck) }
    }

    /// Modal Vim keybindings in the source editor (VimMode.swift); off by default.
    ///
    /// The change is pushed to `VimMode` here rather than being left to the
    /// per-view observation in `observeApplying(to:)`: that observation is
    /// held weakly by a live editor's coordinator, so switching Vim off from
    /// the menu or the command palette with no editor alive (or while one is
    /// being torn down) never reached `deactivate()`, and the shared status
    /// line stayed at `-- NORMAL --` for the rest of the process. Views keep
    /// getting `apply(to:)` through the observation as before.
    var vimKeybindings: Bool {
        get { access(keyPath: \.vimKeybindings); return storage.vimKeybindings }
        set {
            let changed = storage.vimKeybindings != newValue
            update(\.vimKeybindings, \.vimKeybindings, newValue, key: .vimKeybindings)
            if changed { VimMode.preferenceDidChange(to: newValue) }
        }
    }

    /// Whether the preview scrolls to the caret as you edit (CaretFollow.swift).
    /// Default ON: the owner asked for the behaviour. Off means no automatic
    /// preview scrolling at all; ⌘⇧J still reveals the caret on demand.
    var followCaretInPreview: Bool {
        get { access(keyPath: \.followCaretInPreview); return storage.followCaretInPreview }
        set { update(\.followCaretInPreview, \.followCaretInPreview, newValue, key: .followCaretInPreview) }
    }

    /// Whether the preview marks the caret: a band over its line, its glyph
    /// tinted and a caret bar (EngineV3CaretMark.swift). Independent of
    /// `followCaretInPreview` (scrolling). Default ON: the "you are here"
    /// the v2 pane always showed; the owner asked for it to be toggleable.
    var highlightCaretInPreview: Bool {
        get { access(keyPath: \.highlightCaretInPreview); return storage.highlightCaretInPreview }
        set {
            let changed = storage.highlightCaretInPreview != newValue
            update(\.highlightCaretInPreview, \.highlightCaretInPreview, newValue, key: .highlightCaretInPreview)
            if changed { NotificationCenter.default.post(name: EngineV3CaretMark.preferenceChanged, object: nil) }
        }
    }

    /// Vim's hybrid line numbering in the gutter: the caret's line keeps its
    /// absolute number, the rest show their distance from it (EditorIntelligence.swift).
    /// Default OFF, and deliberately independent of `vimKeybindings` — relative
    /// numbers are useful without modal editing, and modal editing is useful
    /// without them.
    var relativeLineNumbers: Bool {
        get { access(keyPath: \.relativeLineNumbers); return storage.relativeLineNumbers }
        set { update(\.relativeLineNumbers, \.relativeLineNumbers, newValue, key: .relativeLineNumbers) }
    }

    /// Whether edits write themselves to disk after a quiet moment
    /// (`ShellModel.scheduleAutosave`), rather than only on explicit ⌘S.
    /// Default ON (owner: "autosave should be on by default"). This key did
    /// not exist before this property was added, so there was no prior
    /// explicit choice to preserve; going forward, `load()`'s
    /// present-value-wins-over-default rule (same as every other property
    /// here) means a user who turns this off keeps it off across launches
    /// and future default changes never silently re-enable it for them.
    var autosave: Bool {
        get { access(keyPath: \.autosave); return storage.autosave }
        set { update(\.autosave, \.autosave, newValue, key: .autosave) }
    }

    /// Per-environment Return-key behaviour — whether a body is indented and
    /// what each new line starts with (EnvironmentEditingRules.swift). The
    /// value is normalized on the way in (blank names dropped, duplicates
    /// collapsed) so the stored set is always what the editor reads.
    var environmentRules: EnvironmentEditingRules {
        get { access(keyPath: \.environmentRules); return storage.environmentRules }
        set { update(\.environmentRules, \.environmentRules, newValue.normalized(), key: .environmentRules) }
    }

    // MARK: theme and display (EditorThemes.swift, Settings > Themes)

    /// The selected code theme: a built-in id (`EditorColorTheme.builtIns`)
    /// or a user theme file's id. An id no theme answers to draws FlashTeX's
    /// colours but is kept, so restoring the file restores the choice.
    var codeThemeID: String {
        get { access(keyPath: \.codeThemeID); return storage.codeThemeID }
        set {
            let id = newValue.trimmingCharacters(in: .whitespacesAndNewlines)
            update(\.codeThemeID, \.codeThemeID, id.isEmpty ? EditorColorTheme.defaultID : id, key: .codeThemeID)
            installTheme()
        }
    }

    /// Chrome colours set in Settings on top of the code theme, per appearance.
    var themeOverrides: EditorColorTheme.Overrides {
        get { access(keyPath: \.themeOverrides); return storage.themeOverrides }
        set { update(\.themeOverrides, \.themeOverrides, newValue, key: .themeOverrides); installTheme() }
    }

    /// Line height as a multiple of the font's (1.0…2.0 in 0.05 steps, default 1.2).
    var lineHeight: Double {
        get { access(keyPath: \.lineHeight); return storage.lineHeight }
        set { update(\.lineHeight, \.lineHeight, Self.clampedLineHeight(newValue), key: .lineHeight) }
    }

    /// Font ligatures and contextual alternates (the glyphs programming fonts
    /// draw `->`, `!=`, `==` through). Off draws every character on its own.
    var ligatures: Bool {
        get { access(keyPath: \.ligatures); return storage.ligatures }
        set { update(\.ligatures, \.ligatures, newValue, key: .ligatures) }
    }

    /// Line numbers in the gutter (also Vim's `:set nu` / `:set nonu`).
    var showLineNumbers: Bool {
        get { access(keyPath: \.showLineNumbers); return storage.showLineNumbers }
        set { update(\.showLineNumbers, \.showLineNumbers, newValue, key: .showLineNumbers) }
    }

    /// The band behind the caret's line.
    var highlightCurrentLine: Bool {
        get { access(keyPath: \.highlightCurrentLine); return storage.highlightCurrentLine }
        set { update(\.highlightCurrentLine, \.highlightCurrentLine, newValue, key: .highlightCurrentLine) }
    }

    /// Faint marks for spaces (·), tabs (→) and line ends (¬), drawn under
    /// the text; the characters themselves are unchanged.
    var showInvisibles: Bool {
        get { access(keyPath: \.showInvisibles); return storage.showInvisibles }
        set { update(\.showInvisibles, \.showInvisibles, newValue, key: .showInvisibles) }
    }

    /// Hybrid conceal: `\alpha` shown as α, `\textbf{x}` as a bold x, until
    /// the caret reaches the line (HybridConcealDisplay.swift). Master switch,
    /// reveal mode, per-class switches and a per-command deny list; off by default.
    var conceal: HybridConceal.Settings {
        get { access(keyPath: \.conceal); return storage.conceal }
        set { update(\.conceal, \.conceal, newValue, key: .conceal) }
    }

    /// The selected theme with the overrides applied (FlashTeX's when the id
    /// names no theme).
    var resolvedTheme: EditorColorTheme {
        Self.theme(id: codeThemeID, library: themeLibrary).applying(themeOverrides)
    }

    static func theme(id: String, library: EditorThemeLibrary?) -> EditorColorTheme {
        EditorColorTheme.builtIn(id: id) ?? library?.theme(id: id) ?? .flashtex
    }

    /// Pushes `resolvedTheme` into the process-wide colours (shared instance only).
    func installTheme() {
        guard installsTheme else { return }
        EditorThemeRuntime.install(resolvedTheme)
    }

    // MARK: update checking (UpdateChecker.swift)

    var checkForUpdatesAutomatically: Bool {
        get { access(keyPath: \.checkForUpdatesAutomatically); return updateStorage.checkForUpdatesAutomatically }
        set { updateSetting(\.checkForUpdatesAutomatically, \.checkForUpdatesAutomatically, newValue, key: .checkForUpdatesAutomatically) }
    }

    var lastUpdateCheck: Date? {
        get { access(keyPath: \.lastUpdateCheck); return updateStorage.lastUpdateCheck }
        set { updateSetting(\.lastUpdateCheck, \.lastUpdateCheck, newValue, key: .lastUpdateCheck) }
    }

    var skippedUpdateVersion: String? {
        get { access(keyPath: \.skippedUpdateVersion); return updateStorage.skippedUpdateVersion }
        set {
            let trimmed = newValue?.trimmingCharacters(in: .whitespacesAndNewlines)
            updateSetting(\.skippedUpdateVersion, \.skippedUpdateVersion, trimmed?.isEmpty == true ? nil : trimmed, key: .skippedUpdateVersion)
        }
    }

    /// All properties at once (registers for every property's changes).
    var snapshot: Snapshot {
        Snapshot(fontFamily: fontFamily, fontSize: fontSize, lineWrapping: lineWrapping, tabWidth: tabWidth,
                 indentStyle: indentStyle, appearance: appearance, autoCloseBraces: autoCloseBraces,
                 completionPopup: completionPopup, spellCheck: spellCheck,
                 vimKeybindings: vimKeybindings, followCaretInPreview: followCaretInPreview,
                 highlightCaretInPreview: highlightCaretInPreview,
                 relativeLineNumbers: relativeLineNumbers, autosave: autosave, environmentRules: environmentRules,
                 codeThemeID: codeThemeID, themeOverrides: themeOverrides, lineHeight: lineHeight, ligatures: ligatures,
                 showLineNumbers: showLineNumbers, highlightCurrentLine: highlightCurrentLine, showInvisibles: showInvisibles,
                 conceal: conceal)
    }

    // MARK: derived values

    /// The resolved editor font (never nil: an unavailable family falls back
    /// to the system monospaced face at `fontSize`).
    var font: NSFont { Self.resolveFont(family: fontFamily, size: fontSize, ligatures: ligatures) }

    /// What one Tab keystroke inserts under `indentStyle`/`tabWidth`.
    var indentString: String { indentStyle == .tabs ? "\t" : String(repeating: " ", count: tabWidth) }

    /// Default of the preview's dark toggle for the current system appearance.
    var darkPreviewDefault: Bool {
        appearance.prefersDarkPreview(systemIsDark: Self.systemAppearanceIsDark())
    }

    static func systemAppearanceIsDark() -> Bool {
        let appearance = NSApp?.effectiveAppearance ?? NSAppearance.currentDrawing()
        return appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    }

    // MARK: validation (pure)

    static func clampedFontSize(_ value: Double) -> Double {
        guard value.isFinite else { return defaultSnapshot.fontSize }
        return min(max(value, fontSizeRange.lowerBound), fontSizeRange.upperBound)
    }

    static func clampedLineHeight(_ value: Double) -> Double {
        guard value.isFinite else { return defaultSnapshot.lineHeight }
        return (min(max(value, lineHeightRange.lowerBound), lineHeightRange.upperBound) * 20).rounded() / 20 // 0.05 steps
    }

    static func clampedTabWidth(_ value: Int) -> Int {
        min(max(value, tabWidthRange.lowerBound), tabWidthRange.upperBound)
    }

    /// The family if it is installed and fixed pitch, else nil (system face).
    static func validatedFontFamily(_ family: String?) -> String? {
        guard let family, !family.isEmpty, let font = installedFont(family: family, size: 13), font.isFixedPitch else { return nil }
        return family
    }

    /// Regular-weight member of `family`, nil when the family is not installed.
    static func installedFont(family: String, size: Double) -> NSFont? {
        let manager = NSFontManager.shared
        guard manager.availableFontFamilies.contains(family) else { return nil }
        return manager.font(withFamily: family, traits: [], weight: 5, size: size)
    }

    static func resolveFont(family: String?, size: Double, ligatures: Bool = true) -> NSFont {
        let size = clampedFontSize(size)
        let font: NSFont
        if let family, let installed = installedFont(family: family, size: size), installed.isFixedPitch { font = installed }
        else { font = defaultEditorFont(size: size) }
        return ligatures ? font : withoutLigatures(font)
    }

    /// `font` with standard ligatures and contextual alternates off (the two
    /// features programming fonts draw `->`, `!=`, `==` … through).
    static func withoutLigatures(_ font: NSFont) -> NSFont {
        let features: [[NSFontDescriptor.FeatureKey: Int]] = [
            [.typeIdentifier: kLigaturesType, .selectorIdentifier: kCommonLigaturesOffSelector],
            [.typeIdentifier: kContextualAlternatesType, .selectorIdentifier: kContextualAlternatesOffSelector],
        ]
        let descriptor = font.fontDescriptor.addingAttributes([.featureSettings: features])
        return NSFont(descriptor: descriptor, size: font.pointSize) ?? font
    }

    /// The default editor face when no family is chosen: bundled JetBrains
    /// Mono (context/PROMPT-appearance-overhaul.md §5), falling back to the
    /// system monospaced face (SF Mono) when the bundle is unavailable.
    static func defaultEditorFont(size: Double) -> NSFont {
        let size = clampedFontSize(size)
        if EditorFontRegistration.registerIfNeeded(),
           let font = NSFont(name: EditorFontRegistration.regularPostScriptName, size: size) {
            return font
        }
        return .monospacedSystemFont(ofSize: size, weight: .regular)
    }

    /// Installed families whose regular member is fixed pitch, sorted; the
    /// candidates for the font picker (the system face is offered separately).
    static func installedMonospacedFamilies() -> [String] {
        let manager = NSFontManager.shared
        return manager.availableFontFamilies.filter { family in
            manager.font(withFamily: family, traits: [], weight: 5, size: 13)?.isFixedPitch == true
        }.sorted { $0.localizedCaseInsensitiveCompare($1) == .orderedAscending }
    }

    // MARK: persistence

    /// Reads every key, repairing absent/invalid values to valid ones (written
    /// back), after running the schema migration.
    func load() {
        Self.migrate(defaults)
        var repairs: [Key] = []
        var s = Self.defaultSnapshot

        if let raw = defaults.object(forKey: Key.fontFamily.storageKey) {
            let family = raw as? String
            s.fontFamily = Self.validatedFontFamily(family)
            if family == nil || s.fontFamily != family { repairs.append(.fontFamily) }
        } // absent: the system face, nothing to repair

        if let raw = defaults.object(forKey: Key.fontSize.storageKey) {
            let value = (raw as? NSNumber)?.doubleValue
            s.fontSize = value.map(Self.clampedFontSize) ?? Self.defaultSnapshot.fontSize
            if value != s.fontSize { repairs.append(.fontSize) }
        } else { repairs.append(.fontSize) }

        if let raw = defaults.object(forKey: Key.lineWrapping.storageKey), let value = raw as? Bool {
            s.lineWrapping = value
        } else { repairs.append(.lineWrapping) }

        if let raw = defaults.object(forKey: Key.tabWidth.storageKey) {
            let value = (raw as? NSNumber)?.intValue
            s.tabWidth = value.map(Self.clampedTabWidth) ?? Self.defaultSnapshot.tabWidth
            if value != s.tabWidth { repairs.append(.tabWidth) }
        } else { repairs.append(.tabWidth) }

        if let value = (defaults.object(forKey: Key.indentStyle.storageKey) as? String).flatMap(IndentStyle.init(rawValue:)) {
            s.indentStyle = value
        } else { repairs.append(.indentStyle) }

        if let value = (defaults.object(forKey: Key.appearance.storageKey) as? String).flatMap(Appearance.init(rawValue:)) {
            s.appearance = value
        } else { repairs.append(.appearance) }

        if let value = defaults.object(forKey: Key.autoCloseBraces.storageKey) as? Bool {
            s.autoCloseBraces = value
        } else { repairs.append(.autoCloseBraces) }

        if let value = defaults.object(forKey: Key.completionPopup.storageKey) as? Bool {
            s.completionPopup = value
        } else { repairs.append(.completionPopup) }

        if let value = defaults.object(forKey: Key.spellCheck.storageKey) as? Bool {
            s.spellCheck = value
        } else { repairs.append(.spellCheck) }

        if let value = defaults.object(forKey: Key.relativeLineNumbers.storageKey) as? Bool {
            s.relativeLineNumbers = value
        } else { repairs.append(.relativeLineNumbers) }

        if let value = defaults.object(forKey: Key.vimKeybindings.storageKey) as? Bool {
            s.vimKeybindings = value
        } else { repairs.append(.vimKeybindings) }

        if let value = defaults.object(forKey: Key.followCaretInPreview.storageKey) as? Bool {
            s.followCaretInPreview = value
        } else { repairs.append(.followCaretInPreview) }

        if let value = defaults.object(forKey: Key.highlightCaretInPreview.storageKey) as? Bool {
            s.highlightCaretInPreview = value
        } else { repairs.append(.highlightCaretInPreview) }

        if let value = defaults.object(forKey: Key.autosave.storageKey) as? Bool {
            s.autosave = value
        } else { repairs.append(.autosave) } // absent: new key, no prior explicit choice to preserve — default ON

        if let raw = defaults.object(forKey: Key.environmentRules.storageKey) {
            if let data = raw as? Data, let rules = EnvironmentEditingRules.decoded(data) {
                s.environmentRules = rules
            } else { repairs.append(.environmentRules) } // undecodable: the conventional rules
        } // absent: the conventional rules, nothing to repair

        if let raw = defaults.object(forKey: Key.codeThemeID.storageKey) {
            if let id = raw as? String, !id.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { s.codeThemeID = id }
            else { repairs.append(.codeThemeID) }
        } // absent: FlashTeX, nothing to repair

        if let raw = defaults.object(forKey: Key.themeOverrides.storageKey) {
            if let data = raw as? Data, let overrides = EditorColorTheme.Overrides.decoded(data) { s.themeOverrides = overrides }
            else { repairs.append(.themeOverrides) }
        }

        if let raw = defaults.object(forKey: Key.lineHeight.storageKey) {
            let value = (raw as? NSNumber)?.doubleValue
            s.lineHeight = value.map(Self.clampedLineHeight) ?? Self.defaultSnapshot.lineHeight
            if value != s.lineHeight { repairs.append(.lineHeight) }
        } else { repairs.append(.lineHeight) }

        for (key, path) in [(Key.ligatures, \Snapshot.ligatures), (.showLineNumbers, \.showLineNumbers),
                            (.highlightCurrentLine, \.highlightCurrentLine), (.showInvisibles, \.showInvisibles)] {
            if let value = defaults.object(forKey: key.storageKey) as? Bool { s[keyPath: path] = value } else { repairs.append(key) }
        }

        if let raw = defaults.object(forKey: Key.conceal.storageKey) {
            if let data = raw as? Data, let settings = HybridConceal.Settings.decoded(data) { s.conceal = settings }
            else { repairs.append(.conceal) } // undecodable: off, the default classes
        } // absent: off, nothing to repair

        var u = Self.defaultUpdateSettings
        if let value = defaults.object(forKey: Key.checkForUpdatesAutomatically.storageKey) as? Bool {
            u.checkForUpdatesAutomatically = value
        } else { repairs.append(.checkForUpdatesAutomatically) }
        // Absent is the natural state of both (never checked, nothing skipped): no repair.
        u.lastUpdateCheck = defaults.object(forKey: Key.lastUpdateCheck.storageKey) as? Date
        if let raw = defaults.object(forKey: Key.skippedUpdateVersion.storageKey) {
            let tag = (raw as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
            u.skippedUpdateVersion = tag?.isEmpty == true ? nil : tag
            if u.skippedUpdateVersion == nil { repairs.append(.skippedUpdateVersion) } // wrong type or empty: dropped
        }

        withMutation(keyPath: \.generation) {
            storage = s
            updateStorage = u
            generation += 1
        }
        lastLoadRepairs = repairs
        for key in repairs { write(key) }
        installTheme()
    }

    /// Restores every property to its default (persisted).
    func resetToDefaults() {
        let d = Self.defaultSnapshot
        fontFamily = d.fontFamily; fontSize = d.fontSize; lineWrapping = d.lineWrapping; tabWidth = d.tabWidth
        indentStyle = d.indentStyle; appearance = d.appearance; autoCloseBraces = d.autoCloseBraces
        completionPopup = d.completionPopup; spellCheck = d.spellCheck
        vimKeybindings = d.vimKeybindings; followCaretInPreview = d.followCaretInPreview
        highlightCaretInPreview = d.highlightCaretInPreview
        relativeLineNumbers = d.relativeLineNumbers; autosave = d.autosave; environmentRules = d.environmentRules
        codeThemeID = d.codeThemeID; themeOverrides = d.themeOverrides; lineHeight = d.lineHeight; ligatures = d.ligatures
        showLineNumbers = d.showLineNumbers; highlightCurrentLine = d.highlightCurrentLine; showInvisibles = d.showInvisibles
        conceal = d.conceal
        let u = Self.defaultUpdateSettings
        checkForUpdatesAutomatically = u.checkForUpdatesAutomatically; lastUpdateCheck = u.lastUpdateCheck; skippedUpdateVersion = u.skippedUpdateVersion
    }

    /// Versioned migration. Absent stamp: nothing was ever stored (or only
    /// unversioned pre-release values, which are ignored) → stamp the current
    /// version. A newer stamp is left alone: the values this version
    /// understands are read, the rest preserved for the newer app.
    static func migrate(_ defaults: UserDefaults) {
        let stored = defaults.integer(forKey: schemaVersionKey)
        guard stored < schemaVersion else { return }
        // Future: `if stored < 2 { read v1 keys, write v2 keys }` steps here.
        defaults.set(schemaVersion, forKey: schemaVersionKey)
    }

    private func update<T: Equatable>(_ property: KeyPath<EditorPreferences, T>, _ field: WritableKeyPath<Snapshot, T>,
                                      _ value: T, key: Key) {
        guard storage[keyPath: field] != value else { return }
        withMutation(keyPath: property) {
            withMutation(keyPath: \.generation) {
                storage[keyPath: field] = value
                generation += 1
            }
        }
        write(key)
    }

    private func updateSetting<T: Equatable>(_ property: KeyPath<EditorPreferences, T>, _ field: WritableKeyPath<UpdateSettings, T>,
                                             _ value: T, key: Key) {
        guard updateStorage[keyPath: field] != value else { return }
        withMutation(keyPath: property) {
            withMutation(keyPath: \.generation) {
                updateStorage[keyPath: field] = value
                generation += 1
            }
        }
        write(key)
    }

    private func write(_ key: Key) {
        let k = key.storageKey
        switch key {
        case .fontFamily:
            if let f = storage.fontFamily { defaults.set(f, forKey: k) } else { defaults.removeObject(forKey: k) }
        case .fontSize: defaults.set(storage.fontSize, forKey: k)
        case .lineWrapping: defaults.set(storage.lineWrapping, forKey: k)
        case .tabWidth: defaults.set(storage.tabWidth, forKey: k)
        case .indentStyle: defaults.set(storage.indentStyle.rawValue, forKey: k)
        case .appearance: defaults.set(storage.appearance.rawValue, forKey: k)
        case .autoCloseBraces: defaults.set(storage.autoCloseBraces, forKey: k)
        case .completionPopup: defaults.set(storage.completionPopup, forKey: k)
        case .spellCheck: defaults.set(storage.spellCheck, forKey: k)
        case .vimKeybindings: defaults.set(storage.vimKeybindings, forKey: k)
        case .followCaretInPreview: defaults.set(storage.followCaretInPreview, forKey: k)
        case .highlightCaretInPreview: defaults.set(storage.highlightCaretInPreview, forKey: k)
        case .relativeLineNumbers: defaults.set(storage.relativeLineNumbers, forKey: k)
        case .autosave: defaults.set(storage.autosave, forKey: k)
        case .environmentRules:
            if let data = storage.environmentRules.encoded() { defaults.set(data, forKey: k) } else { defaults.removeObject(forKey: k) }
        case .codeThemeID: defaults.set(storage.codeThemeID, forKey: k)
        case .themeOverrides:
            if let data = storage.themeOverrides.encoded() { defaults.set(data, forKey: k) } else { defaults.removeObject(forKey: k) }
        case .lineHeight: defaults.set(storage.lineHeight, forKey: k)
        case .ligatures: defaults.set(storage.ligatures, forKey: k)
        case .showLineNumbers: defaults.set(storage.showLineNumbers, forKey: k)
        case .highlightCurrentLine: defaults.set(storage.highlightCurrentLine, forKey: k)
        case .showInvisibles: defaults.set(storage.showInvisibles, forKey: k)
        case .conceal:
            if let data = storage.conceal.encoded() { defaults.set(data, forKey: k) } else { defaults.removeObject(forKey: k) }
        case .checkForUpdatesAutomatically: defaults.set(updateStorage.checkForUpdatesAutomatically, forKey: k)
        case .lastUpdateCheck:
            if let d = updateStorage.lastUpdateCheck { defaults.set(d, forKey: k) } else { defaults.removeObject(forKey: k) }
        case .skippedUpdateVersion:
            if let v = updateStorage.skippedUpdateVersion { defaults.set(v, forKey: k) } else { defaults.removeObject(forKey: k) }
        }
    }

    // MARK: NSTextView integration

    /// Pushes font, tab interval, wrapping and appearance into `textView`
    /// (see the table in the type comment). Attribute-only storage edits: no
    /// text-change notification, no undo step, temporary attributes (the
    /// diagnostic marks) untouched. Safe to call on every change; cost is one
    /// attribute pass over the storage when the font or tab width changed.
    func apply(to textView: NSTextView) {
        let font = self.font
        let tabInterval = Self.tabInterval(columns: tabWidth, font: font)
        let style = (textView.defaultParagraphStyle ?? NSParagraphStyle.default).mutableCopy() as! NSMutableParagraphStyle
        style.tabStops = []
        style.defaultTabInterval = tabInterval
        // Leading: JetBrains' 1.2 by default (FontPreferences); Settings > Themes changes it.
        style.lineHeightMultiple = CGFloat(lineHeight)
        // Font first: `NSText.font` re-fonts the whole storage and the typing
        // attributes; the paragraph style then goes to both as well.
        if textView.font != font { textView.font = font }
        textView.defaultParagraphStyle = style
        textView.typingAttributes[.paragraphStyle] = style
        textView.typingAttributes[.font] = font
        if let storage = textView.textStorage, storage.length > 0 {
            let whole = NSRange(location: 0, length: storage.length)
            var same = true
            storage.enumerateAttribute(.paragraphStyle, in: whole) { value, range, stop in
                let existing = value as? NSParagraphStyle
                if existing?.defaultTabInterval != tabInterval || existing?.lineHeightMultiple != style.lineHeightMultiple || range != whole {
                    same = false; stop.pointee = true
                }
            }
            if !same { storage.addAttribute(.paragraphStyle, value: style, range: whole) }
        }

        Self.setLineWrapping(lineWrapping, on: textView)

        let host: NSView = textView.enclosingScrollView ?? textView
        let wanted = appearance.nsAppearance
        if host.appearance?.name != wanted?.name { host.appearance = wanted }

        // The Islands editor surface (context/PROMPT-appearance-overhaul.md
        // §3): fixed dynamic colours instead of the system text-view
        // vocabulary, so the editor reads as an IDE pane in both appearances.
        // Colours come from the selected editor theme (EditorThemes.swift):
        // stable dynamic colours that resolve against the installed theme,
        // so a theme change is a redraw (below), not a repaint or a re-lex.
        textView.backgroundColor = SyntaxTheme.background
        textView.enclosingScrollView?.backgroundColor = SyntaxTheme.background
        textView.enclosingScrollView?.drawsBackground = true
        if textView.textColor != SyntaxTheme.foreground { textView.textColor = SyntaxTheme.foreground }
        textView.insertionPointColor = SyntaxTheme.caret
        textView.selectedTextAttributes[.backgroundColor] = SyntaxTheme.selection
        textView.typingAttributes[.foregroundColor] = SyntaxTheme.foreground
        // Hybrid conceal (HybridConcealDisplay.swift); a no-op unless the settings changed.
        ConcealController.attached(to: textView)?.update(settings: ConcealController.settingsOverride ?? conceal)
        EditorDisplayOptions.redrawIfNeeded(textView, preferences: self)

        if let completing = textView as? CompletingTextView, completing.vimEnabledOverride == nil { completing.applyVimPreference(vimKeybindings) } // VimMode.swift

        // The gutter is a ruler on the scroll view, not the text view, but it
        // rides the same observation seam so the numbering switches live.
        if let gutter = textView.enclosingScrollView?.verticalRulerView as? LineNumberGutter {
            gutter.relativeLineNumbers = LineNumberGutter.relativeOverride ?? relativeLineNumbers
        }
    }

    /// Width of `columns` spaces in `font` (the advance of a space; a
    /// monospaced font's uniform advance).
    static func tabInterval(columns: Int, font: NSFont) -> CGFloat {
        let space = (" " as NSString).size(withAttributes: [.font: font]).width
        return CGFloat(columns) * max(space, 1)
    }

    static func setLineWrapping(_ wrap: Bool, on textView: NSTextView) {
        guard let container = textView.textContainer else { return }
        let scroll = textView.enclosingScrollView
        if wrap {
            // Before the first layout the clip view is empty; tracking fills the
            // width in on the first resize, so only a real width is pushed now.
            // The line-number gutter overlays the clip view, which insets its
            // document by the gutter's width: the text gets the clip view's
            // width less those insets. The whole clip width (#2695) put the
            // line ends under the window's right edge, by the gutter's 45-52
            // pt, until the next resize retiled the scroll view.
            let width = scroll.map { s in
                let insets = s.contentView.contentInsets
                return s.contentView.bounds.width - insets.left - insets.right
            } ?? textView.bounds.width
            container.widthTracksTextView = true
            textView.isHorizontallyResizable = false
            textView.autoresizingMask = [.width]
            if width > 0 {
                container.containerSize = NSSize(width: width, height: CGFloat.greatestFiniteMagnitude)
                textView.frame.size.width = width
            }
            scroll?.hasHorizontalScroller = false
        } else {
            container.widthTracksTextView = false
            container.containerSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
            textView.isHorizontallyResizable = true
            textView.autoresizingMask = []
            textView.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
            scroll?.hasHorizontalScroller = true
        }
        textView.isVerticallyResizable = true
        textView.needsLayout = true
    }

    /// Applies now and after every later change, until the token is released
    /// (store it in the editor's coordinator). The text view is held weakly.
    func observeApplying(to textView: NSTextView) -> ObservationToken {
        let token = ObservationToken()
        apply(to: textView)
        arm(token, textView)
        return token
    }

    private func arm(_ token: ObservationToken, _ textView: NSTextView) {
        withObservationTracking { [weak self] in _ = self?.snapshot } onChange: { [weak self, weak token, weak textView] in
            Task { @MainActor in
                guard let self, let token, token.isActive, let textView else { return }
                self.apply(to: textView)
                token.applications += 1
                self.arm(token, textView)
            }
        }
    }

    /// Cancels the observation when released or `cancel()`led.
    @MainActor
    final class ObservationToken {
        fileprivate var isActive = true
        /// Number of re-applications delivered after the initial one (evidence).
        fileprivate(set) var applications = 0
        func cancel() { isActive = false }
        deinit { isActive = false }
    }
}

// MARK: - Settings scene

/// The Settings window body: `Settings { EditorPreferencesView() }` in the
/// app. Every control is a standard focusable SwiftUI control (Tab moves
/// between them) with an explicit accessibility label/hint for VoiceOver.
/// The Settings window (⌘,): macOS IA — a toolbar-tabbed window, applying
/// live, no OK/Cancel/Apply (design-principles §13). Two panes are all this
/// app has, so IntelliJ's search-plus-tree IA would be chrome without
/// content: a deliberate simplification, not an omission.
struct SettingsRootView: View {
    @Bindable private var prefs: EditorPreferences = .shared

    var body: some View {
        TabView {
            EditorPreferencesView(preferences: .shared, showConversion: false)
                .tabItem { Label("Editor", systemImage: "square.and.pencil") }
            EditorThemeSettingsView() // code theme, editor colours, display switches, live preview (EditorThemeSettings.swift)
                .tabItem { Label("Themes", systemImage: "paintpalette") }
            HybridConcealSettingsView() // master switch, reveal mode, classes, deny list (HybridConcealSettings.swift)
                .tabItem { Label("Conceal", systemImage: "eye.slash") }
            // Seven tabs: related panes share one grouped Form so every tab fits the
            // toolbar at settingsWidth (ten overflowed into an unclickable » menu, PR #1652).
            Form { EnvironmentRulesSection(rules: $prefs.environmentRules); TeXpandSettingsSection() } // Return inside \begin{…} (EnvironmentRulesSettings.swift); TeXpand abbreviations (TeXpandSettingsView.swift)
                .formStyle(.grouped)
                .frame(width: DS.Layout.settingsWidth)
                .tabItem { Label("Typing", systemImage: "keyboard") }
            Form { CompilePreferencesSection(); PerformanceSettingsSection() } // auto-compile (#653 review); Low Memory / Balanced / High Performance (PerformanceMode.swift)
                .formStyle(.grouped)
                .frame(width: DS.Layout.settingsWidth)
                .tabItem { Label("Compile", systemImage: "play.circle") }
            Form { ConversionPreferencesSection(); PasteImageSettingsSection() } // capture conversion provider/model/key (ConversionPreferencesView.swift); paste an image as a figure (PasteImage.swift)
                .formStyle(.grouped)
                .frame(width: DS.Layout.settingsWidth)
                .tabItem { Label("Import", systemImage: "square.and.arrow.down") }
            Form { LiveShareSettingsSection() } // Live Share (preview), off by default (LiveShareViews.swift)
                .formStyle(.grouped)
                .frame(width: DS.Layout.settingsWidth)
                .tabItem { Label("Live Share", systemImage: "person.2") }
        }
    }
}

/// Settings > Compile: auto-compile, the one user-facing switch the old
/// toolbar producer menu carried, and the first-error policy. Session state
/// on `ShellModel`, unchanged semantics.
struct CompilePreferencesSection: View {
    @Environment(ShellModel.self) var model

    var body: some View {
        @Bindable var model = model
        Section("Compile") {
            Toggle("Auto-compile after edits", isOn: $model.autoCompile)
                .disabled(!model.canCompile)
                .accessibilityHint("While on, every edit compiles and the preview follows; while off, compile with Command-B.")
            Text(model.canCompile ? "Edits compile as you type; ⌘B compiles at any time."
                                      : "The preview engine is not running.")
                .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
            Toggle("Stop at the first error", isOn: $model.strictTeXErrors)
                .accessibilityHint("While off, errors TeX recovers from are shown as warnings and the preview shows every page. While on, the new engine stops at the first error, like pdflatex -halt-on-error.")
            Text(model.strictTeXErrors ? "Like pdflatex -halt-on-error: TeX stops at the first error and every error is an error."
                                       : "Best effort: an error pdfLaTeX recovers from is a warning (“pdfLaTeX would report an error here”) and the preview goes on.")
                .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
            if model.strictTeXErrors, model.engineV3.strictModeIgnored {
                Text("This engine host does not stop at the first error: errors are shown as errors, but TeX goes on. Update FlashTeX's engine to stop.")
                    .font(DS.Fonts.secondary).foregroundStyle(.orange)
            }
        }
    }
}

struct EditorPreferencesView: View {
    @Bindable private var prefs: EditorPreferences
    @State private var families: [String] = []

    /// `showConversion`: the Capture conversion section
    /// (ConversionPreferencesView.swift) — on in the app; the editor-table
    /// accessibility tests host the editor controls alone
    /// (`PanelFocusOrder.panels[0]` enumerates only those; see
    /// apps/mac/docs/capture-conversion.md, accessibility note).
    private let showConversion: Bool

    @MainActor init() { prefs = .shared; showConversion = true }
    init(preferences: EditorPreferences, showConversion: Bool = false) { prefs = preferences; self.showConversion = showConversion }

    var body: some View {
        Form {
            Section("Font") {
                Picker("Family", selection: $prefs.fontFamily) {
                    Text(EditorPreferences.defaultFaceLabel).tag(String?.none)
                    ForEach(families, id: \.self) { family in Text(family).tag(String?.some(family)) }
                }
                .accessibilityLabel("Editor font family")
                .accessibilityHint("Only installed monospaced fonts are offered; an unavailable font falls back to the system monospaced face.")
                HStack {
                    Slider(value: $prefs.fontSize, in: EditorPreferences.fontSizeRange, step: 1) { Text("Size") }
                        .accessibilityLabel("Editor font size")
                        .accessibilityValue("\(Int(prefs.fontSize)) points")
                    Stepper(value: $prefs.fontSize, in: EditorPreferences.fontSizeRange, step: 1) {
                        Text("\(Int(prefs.fontSize)) pt").monospacedDigit().frame(minWidth: DS.Size.zoomReadoutMinWidth, alignment: .trailing)
                    }
                    .accessibilityLabel("Editor font size stepper")
                    .accessibilityValue("\(Int(prefs.fontSize)) points")
                }
                Text("\\section{Sample} $x^2 + y^2 = z^2$")
                    .font(Font(prefs.font))
                    .lineLimit(1)
                    .accessibilityLabel("Font sample")
                    .accessibilityValue("\(prefs.fontFamily ?? EditorPreferences.defaultFaceLabel) at \(Int(prefs.fontSize)) points")
            }
            Section("Layout") {
                Toggle("Wrap long lines", isOn: $prefs.lineWrapping)
                    .accessibilityHint("Off shows a horizontal scroller instead of wrapping.")
                Stepper(value: $prefs.tabWidth, in: EditorPreferences.tabWidthRange) {
                    Text("Tab width: \(prefs.tabWidth) columns")
                }
                .accessibilityLabel("Tab width")
                .accessibilityValue("\(prefs.tabWidth) columns")
                Picker("Indent with", selection: $prefs.indentStyle) {
                    ForEach(EditorPreferences.IndentStyle.allCases) { Text($0.label).tag($0) }
                }
                .pickerStyle(.radioGroup)
                .accessibilityLabel("Indent style")
            }
            Section("Appearance") {
                Picker("Editor appearance", selection: $prefs.appearance) {
                    ForEach(EditorPreferences.Appearance.allCases) { Text($0.label).tag($0) }
                }
                .pickerStyle(.segmented)
                .accessibilityLabel("Editor appearance")
                .accessibilityHint("Also the default of the preview's dark toggle for new windows.")
            }
            Section("Typing") {
                Toggle("Auto-close brackets & math", isOn: $prefs.autoCloseBraces)
                    .accessibilityHint("Typing {, (, [ or $ inserts the matching closer and places the caret between them.")
                Toggle("Show completion list", isOn: $prefs.completionPopup)
                    .accessibilityHint("When off, the list never opens; Control-Space and Escape do nothing.")
                Toggle("Check spelling", isOn: $prefs.spellCheck)
                    .accessibilityHint("Underlines misspelled words in prose; commands, math, comments and labels are skipped.")
                Toggle("Relative line numbers", isOn: $prefs.relativeLineNumbers)
                    .accessibilityHint("The gutter shows each line's distance from the caret, with the caret's own line keeping its absolute number — Vim's hybrid numbering, for counting a jump like 5j. Independent of Vim keybindings.")
                Toggle("Vim keybindings", isOn: $prefs.vimKeybindings)
                    .accessibilityHint("Modal editing in the source editor: normal, insert and visual modes with Vim motions, operators and : commands; the status bar shows the mode. Also View > Toggle Vim Keybindings (⌃⌘V).")
                Toggle("Preview follows the caret", isOn: $prefs.followCaretInPreview)
                    .accessibilityHint("While you edit, the preview scrolls to what you are changing — only when it is off screen, and not while you scroll the preview yourself. Command-Shift-J reveals the caret at any time.")
                Toggle("Highlight the caret's line in the preview", isOn: $prefs.highlightCaretInPreview)
                    .accessibilityHint("A faint band over the caret's line on the page, with a bar where you are typing. Independent of whether the preview follows the caret.")
                ErrorLensPreferenceRows() // inline diagnostic text at line ends (ErrorLens.swift)
            }
            Section("Preview") {
                PreviewFontSmoothingRows() // font smoothing vs exact PDF parity (PreviewFontSmoothing.swift)
                PreviewStaleDimmingRows() // delayed stale-page dimming (PreviewStaleDimming.swift)
            }
            Section("Sidebar") { ProjectTreeSettingsRows() } // Project files as a folder tree or a flat list (ProjectFileTree.swift)
            Section("Saving") {
                Toggle("Autosave", isOn: $prefs.autosave)
                    .accessibilityHint("Writes the open file to disk a couple of seconds after you stop typing, on top of Command-S. Only applies to a file that has already been saved once; a new, never-saved buffer still needs Command-S or Save As.")
            }
            Section("Updates") {
                Toggle("Check for updates automatically", isOn: $prefs.checkForUpdatesAutomatically) // UpdateChecker.swift: opt-in, once per 24 h after launch
                    .accessibilityHint("Once a day after launch, asks GitHub Releases whether a newer FlashTeX exists and only says so when one does; nothing is downloaded or installed. FlashTeX > Check for Updates… asks at any time.")
                Text(UpdateChecker.settingsFootnote(current: AppVersion.current, lastCheck: prefs.lastUpdateCheck, skipped: prefs.skippedUpdateVersion))
                    .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
            }
            if showConversion { ConversionPreferencesSection() } // provider picker, model, API key (Keychain) (ConversionPreferencesView.swift)
            Section {
                Button("Restore Defaults") { prefs.resetToDefaults() }
                    .accessibilityHint("Resets every editor preference to its default value.")
            }
        }
        .formStyle(.grouped)
        .frame(width: DS.Layout.settingsWidth)
        .onAppear { if families.isEmpty { families = EditorPreferences.installedMonospacedFamilies() } }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Editor preferences")
    }
}

