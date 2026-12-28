import SwiftUI

// The Settings window (⌘,): a sidebar of panes named after what you are doing,
// and a search over every setting. Everything applies at once; there is no
// OK or Cancel. The values live in `EditorPreferences` and the few other
// stores named beside their sections; this file only lays them out.

/// One page of the Settings window.
enum SettingsPane: String, CaseIterable, Identifiable {
    case general, editor, typing, themes, conceal, abbreviations, preview, compile, images, liveShare

    var id: String { rawValue }

    var title: String {
        switch self {
        case .general: "General"
        case .editor: "Editor"
        case .typing: "Typing"
        case .themes: "Themes"
        case .conceal: "Conceal"
        case .abbreviations: "Abbreviations"
        case .preview: "Preview"
        case .compile: "Compile"
        case .images: "Images & Captures"
        case .liveShare: "Live Share"
        }
    }

    var systemImage: String {
        switch self {
        case .general: "gearshape"
        case .editor: "square.and.pencil"
        case .typing: "keyboard"
        case .themes: "paintpalette"
        case .conceal: "eye.slash"
        case .abbreviations: "text.badge.plus"
        case .preview: "doc.richtext"
        case .compile: "play.circle"
        case .images: "photo"
        case .liveShare: "person.2"
        }
    }

    /// The settings on this page, by the name they carry there, with other
    /// words people search for. SettingsViewTests checks it against the sources.
    var settings: [SettingsIndex.Entry] {
        switch self {
        case .general: [
            .init("Appearance", "light dark mode colour color system window"),
            .init("Autosave", "save automatically file"),
            .init("Show project files as a folder tree", "sidebar list folders"),
            .init("Check for updates automatically", "version new release"),
            .init("Restore Default Settings…", "reset"),
        ]
        case .editor: [
            .init("Family", "font typeface monospaced"),
            .init("Size", "font text bigger smaller zoom"),
            .init("Line height", "spacing leading"),
            .init("Font ligatures", "arrows"),
            .init("Wrap long lines", "soft wrapping horizontal scroll"),
            .init("Line numbers", "gutter"),
            .init("Relative line numbers", "gutter vim hybrid"),
            .init("Highlight current line", "caret band"),
            .init("Show invisible characters", "whitespace spaces tabs line ends"),
            .init("Tab width", "indent columns spaces"),
            .init("Indent with", "tabs spaces indentation"),
            .init("Show errors beside their lines", "error lens inline diagnostics warnings problems"),
            .init("Show warnings there too", "error lens errors problems"),
        ]
        case .typing: [
            .init("Auto-close brackets & math", "pairs braces parentheses dollar"),
            .init("Show completion list", "autocomplete suggestions popup"),
            .init("Check spelling", "spellcheck dictionary"),
            .init("Vim keybindings", "modal keyboard"),
            .init("Indent inside other environments", "return begin end"),
            .init("Rules for each environment", "return begin end item indentation new line"),
        ]
        case .themes: [
            .init("Theme", "syntax colours colors highlighting solarized github dracula nord one"),
            .init("Import Theme…", "file json"),
            .init("Export Theme…", "file json"),
            .init("Editor colours", "colors background text selection caret gutter override"),
        ]
        case .conceal: [
            .init("Conceal LaTeX markup", "hide symbols greek commands"),
            .init("Show the source", "reveal caret line"),
            .init("Never conceal", "commands exceptions"),
            .init("Restore Conceal Defaults", "reset"),
        ]
        case .abbreviations: [
            .init("Expand abbreviations", "texpand snippets shortcuts tab"),
            .init("Abbreviations finished with Tab", "texpand leader"),
            .init("Math symbols without Tab", "texpand instant atoms greek alpha"),
            .init("Arrows and signs in math", "texpand ligatures"),
            .init("Endings in math", "texpand postfix hat"),
            .init("Grid editor for matrices and tables", "texpand structure cases align"),
            .init("Starting character", "texpand leader semicolon"),
            .init("Fractions", "texpand slash"),
            .init("Fraction operator", "texpand slash"),
            .init("Missing packages", "texpand preamble usepackage"),
            .init("Notation", "texpand derivative"),
            .init("Sets of abbreviations", "texpand packs"),
            .init("Open My Abbreviations", "texpand toml user configuration file"),
        ]
        case .preview: [
            .init("Preview follows the caret", "scroll sync"),
            .init("Highlight the caret's line in the preview", "sync band"),
            .init("Smooth fonts in preview", "antialiasing bold weight pdf"),
            .init("Dim pages that are being updated", "stale fade old"),
        ]
        case .compile: [
            .init("Auto-compile after edits", "build automatically typeset"),
            .init("Stop at the first error", "halt strict"),
            .init("Performance", "memory speed low high balanced mode"),
        ]
        case .images: [
            .init("Paste images as figures", "clipboard screenshot includegraphics"),
            .init("Image folder", "graphicspath"),
            .init("Width", "includegraphics image size"),
            .init("Wrap in a figure environment", "caption label"),
            .init("Provider", "capture conversion api key handwriting openai anthropic"),
            .init("Model", "capture conversion"),
        ]
        case .liveShare: [
            .init("Live Share (preview)", "collaborate together network"),
        ]
        }
    }
}

/// The settings search: a plain match over names, other words and pane titles.
enum SettingsIndex {
    struct Entry: Hashable, Identifiable {
        let name: String
        let keywords: String
        init(_ name: String, _ keywords: String = "") { self.name = name; self.keywords = keywords }
        var id: String { name }
    }

    /// The panes with something matching `query`, each with its matching
    /// settings. Every word of the query must be found. An empty query lists
    /// the panes alone; a query that names a pane lists all of its settings.
    static func results(for query: String) -> [(pane: SettingsPane, settings: [Entry])] {
        let words = query.split(whereSeparator: \.isWhitespace).map(String.init)
        guard !words.isEmpty else { return SettingsPane.allCases.map { ($0, []) } }
        return SettingsPane.allCases.compactMap { pane in
            let hits = pane.settings.filter { entry in
                words.allSatisfy { "\(entry.name) \(entry.keywords) \(pane.title)".localizedStandardContains($0) }
            }
            return hits.isEmpty ? nil : (pane, hits)
        }
    }
}

/// A switch whose own name is its label. In a grouped form the label is drawn
/// as separate text, and the switch itself had no name of its own.
struct NamedSwitchStyle: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        LabeledContent {
            Toggle(isOn: configuration.$isOn) { configuration.label }
                .labelsHidden()
                .toggleStyle(.switch)
        } label: {
            configuration.label.accessibilityHidden(true)
        }
    }
}

/// The Settings window's content.
struct SettingsRootView: View {
    /// A sidebar row: a pane, or a setting found by the search.
    private enum Row: Hashable {
        case pane(SettingsPane)
        case setting(SettingsPane, SettingsIndex.Entry)
        var pane: SettingsPane {
            switch self { case .pane(let p), .setting(let p, _): p }
        }
    }

    @AppStorage("FlashTeX.Settings.pane") private var storedPane = SettingsPane.general
    @State private var selection: Row?
    @State private var query = ""

    private var pane: SettingsPane { selection?.pane ?? storedPane }

    var body: some View {
        NavigationSplitView {
            let results = SettingsIndex.results(for: query)
            List(selection: $selection) {
                ForEach(results, id: \.pane) { result in
                    Label(result.pane.title, systemImage: result.pane.systemImage)
                        .tag(Row.pane(result.pane))
                    ForEach(result.settings) { setting in
                        Text(setting.name)
                            .font(DS.Fonts.secondary)
                            .foregroundStyle(DS.Colors.textSecondary)
                            .padding(.leading, DS.Space.xxl)
                            .accessibilityLabel("\(setting.name), in \(result.pane.title)")
                            .tag(Row.setting(result.pane, setting))
                    }
                }
            }
            // Not `.searchable`: it puts the field against the sidebar's top edge.
            .safeAreaInset(edge: .top, spacing: 0) {
                SettingsSearchField(text: $query).padding(DS.Space.m)
            }
            .overlay {
                if results.isEmpty {
                    Text("No settings match “\(query)”.")
                        .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                        .multilineTextAlignment(.center).padding(DS.Space.l)
                }
            }
            .toolbar(removing: .sidebarToggle)
            // Last: a toolbar modifier after it makes SwiftUI ignore the width.
            .navigationSplitViewColumnWidth(min: DS.Layout.settingsSidebarWidth, ideal: DS.Layout.settingsSidebarWidth, max: DS.Layout.settingsSidebarMaxWidth)
        } detail: {
            SettingsPaneView(pane: pane)
                .id(pane) // a fresh page starts at its top
                .navigationTitle(pane.title)
        }
        .frame(minWidth: DS.Layout.settingsMinSize.width, idealWidth: DS.Layout.settingsIdealSize.width, maxWidth: .infinity,
               minHeight: DS.Layout.settingsMinSize.height, idealHeight: DS.Layout.settingsIdealSize.height, maxHeight: .infinity)
        .background(ResizableWindow())
        .onAppear { if selection == nil { selection = .pane(storedPane) } }
        .onChange(of: selection) { _, new in if let new { storedPane = new.pane } }
    }
}

/// The system search field, which has the focus when the window opens.
private struct SettingsSearchField: NSViewRepresentable {
    @Binding var text: String

    final class Field: NSSearchField {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            window?.initialFirstResponder = self
            DispatchQueue.main.async { [weak self] in
                guard let self, let window, window.firstResponder === window else { return }
                window.makeFirstResponder(self)
            }
        }
    }

    @MainActor final class Coordinator: NSObject, NSSearchFieldDelegate {
        var text: Binding<String>
        init(text: Binding<String>) { self.text = text }
        func controlTextDidChange(_ note: Notification) {
            if let field = note.object as? NSSearchField { text.wrappedValue = field.stringValue }
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(text: $text) }

    func makeNSView(context: Context) -> Field {
        let field = Field()
        field.placeholderString = "Search Settings"
        field.setAccessibilityLabel("Search Settings")
        field.controlSize = .large
        field.delegate = context.coordinator
        return field
    }

    func updateNSView(_ field: Field, context: Context) {
        context.coordinator.text = $text
        if field.stringValue != text { field.stringValue = text }
    }
}

/// SwiftUI gives the Settings window no resize handle; a long pane needs one.
private struct ResizableWindow: NSViewRepresentable {
    final class Probe: NSView {
        override func viewDidMoveToWindow() { window?.styleMask.insert(.resizable) }
    }
    func makeNSView(context: Context) -> Probe { Probe() }
    func updateNSView(_ view: Probe, context: Context) {}
}

/// One pane's settings.
struct SettingsPaneView: View {
    let pane: SettingsPane
    var preferences: EditorPreferences = .shared

    var body: some View {
        Group {
            switch pane {
            case .general: GeneralSettingsPane(prefs: preferences)
            case .editor: EditorSettingsPane(prefs: preferences)
            case .typing: TypingSettingsPane(prefs: preferences)
            case .themes: EditorThemeSettingsView(preferences: preferences, library: .shared)
            case .conceal: HybridConcealSettingsView(preferences: preferences)
            case .abbreviations: Form { TeXpandSettingsSection() } // TeXpandSettingsView.swift
            case .preview: PreviewSettingsPane(prefs: preferences)
            case .compile: Form { CompilePreferencesSection(); PerformanceSettingsSection() } // PerformanceMode.swift
            case .images: Form { PasteImageSettingsSection(); ConversionPreferencesSection() } // PasteImage.swift, ConversionPreferencesView.swift
            case .liveShare: Form { LiveShareSettingsSection() } // LiveShareViews.swift
            }
        }
        .formStyle(.grouped)
        .toggleStyle(NamedSwitchStyle())
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(pane.title) settings")
    }
}

/// The text under a setting that says what its present value does.
struct SettingsNote: View {
    let text: String
    init(_ text: String) { self.text = text }
    var body: some View {
        Text(text)
            .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
            .fixedSize(horizontal: false, vertical: true)
            .listRowSeparator(.hidden, edges: .top) // it belongs to the row above
    }
}

// MARK: - panes

struct GeneralSettingsPane: View {
    @Bindable var prefs: EditorPreferences
    @State private var confirmRestore = false

    var body: some View {
        Form {
            Section {
                Picker("Appearance", selection: $prefs.appearance) {
                    ForEach(EditorPreferences.Appearance.allCases) { Text($0.label).tag($0) }
                }
                .pickerStyle(.segmented)
                .help("Applies to every FlashTeX window. New windows also start with the preview pages in this appearance.")
            }
            Section("Saving") {
                Toggle("Autosave", isOn: $prefs.autosave)
                SettingsNote(prefs.autosave
                    ? "Open files are saved a couple of seconds after you stop typing. A new file has to be saved once first."
                    : "Files are saved only when you press ⌘S.")
            }
            Section("Sidebar") { ProjectTreeSettingsRows() } // ProjectFileTree.swift
            Section("Updates") {
                Toggle("Check for updates automatically", isOn: $prefs.checkForUpdatesAutomatically) // UpdateChecker.swift
                    .help("Once a day after launch, asks GitHub whether a newer FlashTeX exists. Nothing is downloaded or installed.")
                SettingsNote(UpdateChecker.settingsFootnote(current: AppVersion.current, lastCheck: prefs.lastUpdateCheck, skipped: prefs.skippedUpdateVersion))
            }
            Section {
                Button("Restore Default Settings…") { confirmRestore = true }
            }
        }
        .confirmationDialog("Restore the default settings?", isPresented: $confirmRestore) {
            Button("Restore Defaults", role: .destructive) { Self.restoreDefaults(prefs) }
        } message: {
            Text("The General, Editor, Typing, Themes, Conceal and Preview pages go back to how FlashTeX shipped. The other pages and your theme files stay as they are.")
        }
    }

    /// Everything on the pages the dialog names: `prefs`, and the four switches kept outside it.
    static func restoreDefaults(_ prefs: EditorPreferences) {
        prefs.resetToDefaults()
        UserDefaults.standard.set(ProjectTreeMode.defaultValue, forKey: ProjectTreeMode.defaultsKey)
        ErrorLens.enabled = true
        ErrorLens.showsWarnings = false
        PreviewFontSmoothing.enabled = PreviewFontSmoothing.defaultValue
        PreviewStaleDimming.enabled = PreviewStaleDimming.defaultValue
    }
}

struct EditorSettingsPane: View {
    @Bindable var prefs: EditorPreferences
    @State private var families: [String] = []

    var body: some View {
        Form {
            Section("Font") {
                Picker("Family", selection: $prefs.fontFamily) {
                    Text(EditorPreferences.defaultFaceLabel).tag(String?.none)
                    ForEach(families, id: \.self) { family in Text(family).tag(String?.some(family)) }
                }
                .accessibilityLabel("Font family")
                .help("Lists the monospaced fonts installed on this Mac.")
                LabeledContent("Size") {
                    HStack {
                        Slider(value: $prefs.fontSize, in: EditorPreferences.fontSizeRange, step: 1) { Text("Size") }
                            .labelsHidden()
                            .accessibilityLabel("Font size")
                            .accessibilityValue("\(Int(prefs.fontSize)) points")
                        Stepper(value: $prefs.fontSize, in: EditorPreferences.fontSizeRange, step: 1) {
                            Text("\(Int(prefs.fontSize)) pt").monospacedDigit().frame(minWidth: DS.Size.zoomReadoutMinWidth, alignment: .trailing)
                        }
                        .accessibilityLabel("Font size, one point at a time")
                        .accessibilityValue("\(Int(prefs.fontSize)) points")
                    }
                }
                LabeledContent("Line height") {
                    HStack {
                        Slider(value: $prefs.lineHeight, in: EditorPreferences.lineHeightRange, step: 0.05) { Text("Line height") }
                            .labelsHidden()
                            .accessibilityLabel("Line height")
                            .accessibilityValue(String(format: "%.2f times the font size", prefs.lineHeight))
                        Text(String(format: "%.2f×", prefs.lineHeight)).monospacedDigit().foregroundStyle(.primary)
                            .frame(minWidth: DS.Size.zoomReadoutMinWidth, alignment: .trailing)
                            .accessibilityHidden(true)
                    }
                }
                Toggle("Font ligatures", isOn: $prefs.ligatures)
                    .help("When off, character pairs such as -> and != are drawn as separate characters.")
                Text("\\section{Sample} $x^2 + y^2 -> z^2$")
                    .font(Font(prefs.font))
                    .lineLimit(1)
                    .accessibilityLabel("Font sample")
                    .accessibilityValue("\(prefs.fontFamily ?? EditorPreferences.defaultFaceLabel) at \(Int(prefs.fontSize)) points")
            }
            Section("Lines") {
                Toggle("Wrap long lines", isOn: $prefs.lineWrapping)
                    .help("When off, long lines run past the window's edge and scroll sideways.")
                Toggle("Line numbers", isOn: $prefs.showLineNumbers)
                Toggle("Relative line numbers", isOn: $prefs.relativeLineNumbers)
                    .disabled(!prefs.showLineNumbers)
                    .help("Shows each line's distance from the insertion point. The current line keeps its own number.")
                Toggle("Highlight current line", isOn: $prefs.highlightCurrentLine)
                Toggle("Show invisible characters", isOn: $prefs.showInvisibles)
                    .help("Draws faint marks for spaces, tabs and line ends. The text itself doesn't change.")
            }
            Section("Indentation") {
                LabeledContent("Tab width") {
                    Stepper(value: $prefs.tabWidth, in: EditorPreferences.tabWidthRange) {
                        Text("\(prefs.tabWidth) columns").monospacedDigit()
                    }
                    .accessibilityLabel("Tab width")
                    .accessibilityValue("\(prefs.tabWidth) columns")
                }
                Picker("Indent with", selection: $prefs.indentStyle) {
                    ForEach(EditorPreferences.IndentStyle.allCases) { Text($0.label).tag($0) }
                }
                .pickerStyle(.segmented)
            }
            Section("Problems") { ErrorLensPreferenceRows() } // ErrorLens.swift
        }
        .onAppear { if families.isEmpty { families = EditorPreferences.installedMonospacedFamilies() } }
    }
}

struct TypingSettingsPane: View {
    @Bindable var prefs: EditorPreferences

    var body: some View {
        Form {
            Section("While you type") {
                Toggle("Auto-close brackets & math", isOn: $prefs.autoCloseBraces)
                    .help("Typing an opening brace, bracket, parenthesis or dollar sign also inserts the closing one.")
                Toggle("Show completion list", isOn: $prefs.completionPopup)
                Toggle("Check spelling", isOn: $prefs.spellCheck)
                    .help("Underlines misspelled words. Commands, math, comments and labels are skipped.")
                Toggle("Vim keybindings", isOn: $prefs.vimKeybindings)
                    .help("The status bar shows the current mode. Also in the View menu, Control-Command-V.")
            }
            EnvironmentRulesSection(rules: $prefs.environmentRules) // EnvironmentRulesSettings.swift
        }
    }
}

struct PreviewSettingsPane: View {
    @Bindable var prefs: EditorPreferences

    var body: some View {
        Form {
            Section("Caret") {
                Toggle("Preview follows the caret", isOn: $prefs.followCaretInPreview)
                SettingsNote(prefs.followCaretInPreview
                    ? "The preview scrolls to what you are editing when it is off screen, but not while you scroll the preview yourself."
                    : "The preview stays where you leave it. ⌘⇧J shows the caret's place at any time.")
                Toggle("Highlight the caret's line in the preview", isOn: $prefs.highlightCaretInPreview)
            }
            Section("Pages") {
                PreviewFontSmoothingRows() // PreviewFontSmoothing.swift
                PreviewStaleDimmingRows() // PreviewStaleDimming.swift
            }
        }
    }
}

/// When the preview is typeset, and what an error does to it (`ShellModel`).
struct CompilePreferencesSection: View {
    @Environment(ShellModel.self) var model

    var body: some View {
        @Bindable var model = model
        Section("Compile") {
            Toggle("Auto-compile after edits", isOn: $model.autoCompile)
                .disabled(!model.canCompile)
            SettingsNote(Self.autoCompileNote(on: model.autoCompile, canCompile: model.canCompile))
            Toggle("Stop at the first error", isOn: $model.strictTeXErrors)
            SettingsNote(Self.strictNote(on: model.strictTeXErrors))
            if model.strictTeXErrors, model.engineV3.strictModeIgnored {
                Text("This copy of FlashTeX can't stop at the first error, so it goes on. Update FlashTeX to stop there.")
                    .font(DS.Fonts.secondary).foregroundStyle(DS.Colors.severityWarning)
            }
        }
    }

    static func autoCompileNote(on: Bool, canCompile: Bool) -> String {
        guard canCompile else { return "The preview isn't running." }
        return on ? "The preview updates as you type. ⌘B compiles at any time."
                  : "The preview changes only when you press ⌘B."
    }

    static func strictNote(on: Bool) -> String {
        on ? "TeX stops at the first error, like pdflatex -halt-on-error. Pages after it stay as they were at the last good compile."
           : "FlashTeX carries on past errors and shows as much of the document as it can. The errors are listed in Problems."
    }
}
