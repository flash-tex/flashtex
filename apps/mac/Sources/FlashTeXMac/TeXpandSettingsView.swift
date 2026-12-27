import FlashTeXEditorCore
import SwiftUI

/// App-level TeXpand settings (docs/texpand/PLAN.md): the switches the
/// owner asked to control — the whole feature (off until reviewed), each
/// tier, the leader, fractions, auto-preamble, the notation profile and the
/// built-in packs. Stored as the core's Codable `TeXpand.Settings` in its
/// own UserDefaults key, like the error lens, so the versioned
/// `EditorPreferences` snapshot stays untouched. A project's `texpand.toml`
/// layers over this copy (and can switch the feature off, never on).
@MainActor
enum TeXpandPreferences {
    static let key = "FlashTeX.TeXpand.settings"
    static let changed = Notification.Name("FlashTeX.TeXpand.changed")

    /// Tests set this instead of writing the user's defaults.
    static var override: TeXpand.Settings? {
        didSet { cached = nil; NotificationCenter.default.post(name: changed, object: nil) }
    }
    private static var cached: TeXpand.Settings?

    static var settings: TeXpand.Settings {
        get {
            if let override { return override }
            if let cached { return cached }
            let decoded = UserDefaults.standard.data(forKey: key).flatMap { try? JSONDecoder().decode(TeXpand.Settings.self, from: $0) }
            let s = decoded ?? TeXpand.Settings()
            cached = s
            return s
        }
        set {
            if let data = try? JSONEncoder().encode(newValue) { UserDefaults.standard.set(data, forKey: key) }
            cached = newValue
            NotificationCenter.default.post(name: changed, object: nil)
        }
    }

    private static var engineCache: [(settings: TeXpand.Settings, config: TeXpand.Config, engine: TeXpand.Engine)] = []

    /// One engine per settings and config value, shared by the editors that
    /// have the same (loading the catalog parses its TOML). A few are kept:
    /// open documents may carry different magic comments.
    static func engine(for settings: TeXpand.Settings, config: TeXpand.Config = TeXpand.Config()) -> TeXpand.Engine {
        if let c = engineCache.first(where: { $0.settings == settings && $0.config == config }) { return c.engine }
        let e = TeXpand.Engine(registry: config.registry(settings: settings))
        engineCache.append((settings, config, e))
        if engineCache.count > 8 { engineCache.removeFirst() }
        return e
    }

    // MARK: config files (PLAN §13 layers 3–5)

    /// The user's global `texpand.toml` (layer 4). Tests point it elsewhere.
    static var userConfigURL: URL = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        .appendingPathComponent("FlashTeX/texpand.toml")
    /// Domain pack files, `*.toml` (layer 3).
    static var packsDirectory: URL { userConfigURL.deletingLastPathComponent().appendingPathComponent("texpand-packs") }

    /// A config file as a layer named by its path, and its modification date.
    static func layer(at url: URL, name: String) -> (layer: TeXpand.Layer, modified: Date)? {
        guard let attrs = try? FileManager.default.attributesOfItem(atPath: url.path),
              let source = try? String(contentsOf: url, encoding: .utf8) else { return nil }
        return (TeXpand.Layer(name: name, source: source), attrs[.modificationDate] as? Date ?? .distantPast)
    }

    static func modified(_ url: URL) -> Date? {
        (try? FileManager.default.attributesOfItem(atPath: url.path))?[.modificationDate] as? Date
    }

    static func packLayers() -> [TeXpand.Layer] {
        let files = (try? FileManager.default.contentsOfDirectory(at: packsDirectory, includingPropertiesForKeys: nil)) ?? []
        return files.filter { $0.pathExtension == "toml" }.sorted { $0.lastPathComponent < $1.lastPathComponent }
            .compactMap { layer(at: $0, name: "texpand-packs/" + $0.lastPathComponent)?.layer }
    }

    /// The user file's problems, for Settings.
    static func userDiagnostics() -> [TeXpand.Diagnostic] {
        guard let user = layer(at: userConfigURL, name: "texpand.toml (user)")?.layer else { return [] }
        return TeXpand.Config(user: user).registry(settings: settings).diagnostics.filter { $0.layer == user.name }
    }

    /// Creates the user file with a commented starter if it is missing.
    static func ensureUserFile() {
        let fm = FileManager.default
        guard !fm.fileExists(atPath: userConfigURL.path) else { return }
        try? fm.createDirectory(at: userConfigURL.deletingLastPathComponent(), withIntermediateDirectories: true)
        let starter = """
        # TeXpand user configuration (docs/texpand/PLAN.md §13). Project files
        # (texpand.toml at the project root) and % !texpand magic comments
        # layer over this one.
        #
        # [settings]
        # leader = ";"
        # profile = "upright"
        # disable = ["xx"]
        #
        # [[abbr]]
        # name = "hello"
        # body = 'Hello, <<1:world>>!'

        """
        try? starter.write(to: userConfigURL, atomically: true, encoding: .utf8)
    }

    /// The built-in packs, for the per-pack switches.
    static let builtInPacks: [TeXpand.Pack] = TeXpand.Registry.load().packs
}

/// Settings > Abbreviations.
struct TeXpandSettingsSection: View {
    @State private var settings = TeXpandPreferences.settings

    var body: some View {
        Section {
            Toggle("Expand abbreviations", isOn: $settings.enabled)
                .help("Turns short abbreviations into LaTeX as you type. Off until you turn it on.")
            SettingsNote("Type an abbreviation such as ;enum3 and press Tab. Esc keeps what you typed, and ⌘Z after an expansion brings it back.")
        }
        Section("What expands") {
            Toggle("Abbreviations finished with Tab", isOn: $settings.abbreviations)
                .help("The starting character, a name and Tab: ;enum3, ;fig#arch, ;tab:lcr:4.")
            Toggle("Math symbols without Tab", isOn: $settings.instantAtoms)
                .disabled(!settings.abbreviations)
                .help("In math, ;a becomes \\alpha as soon as it is typed.")
            Toggle("Arrows and signs in math", isOn: $settings.ligatures)
                .help("Character sequences in math change as you type, for example -> to \\to. Off by default.")
            Toggle("Endings in math", isOn: $settings.postfix)
                .help("x.hat then Tab gives \\hat{x}; a//b then Tab gives a fraction.")
            Toggle("Grid editor for matrices and tables", isOn: $settings.structureEditor)
                .help("⌃⌘T inside a matrix, tabular, cases or align opens its cells as a grid.")
        }
        .disabled(!settings.enabled)
        Section("How it expands") {
            LabeledContent("Starting character") {
                TextField("Starting character", text: leader)
                    .labelsHidden().textFieldStyle(.roundedBorder).font(.body.monospaced())
                    .multilineTextAlignment(.center).frame(width: DS.Layout.settingsCharacterFieldWidth)
            }
            .help("The character that starts an abbreviation. One character, or empty for abbreviations triggered by Tab alone.")
            Picker("Fractions", selection: $settings.fractionTrigger) {
                Text("On Tab").tag(TeXpand.Settings.FractionTrigger.tab)
                Text("As you type").tag(TeXpand.Settings.FractionTrigger.auto)
                Text("Off").tag(TeXpand.Settings.FractionTrigger.off)
            }
            .help("When a//b becomes a fraction.")
            Picker("Fraction operator", selection: $settings.fractionOperator) {
                Text("//  (a/b stays as typed)").tag("//")
                Text("/").tag("/")
            }
            .help("Which characters mark a fraction. With //, a single slash never changes.")
            Picker("Missing packages", selection: $settings.autoPreamble) {
                Text("Add to the preamble").tag(TeXpand.Settings.AutoPreamble.insert)
                Text("Ask first").tag(TeXpand.Settings.AutoPreamble.prompt)
                Text("Leave the preamble alone").tag(TeXpand.Settings.AutoPreamble.off)
            }
            .help("What happens when an expansion needs a package the document does not load.")
            Picker("Notation", selection: $settings.profile) {
                ForEach(TeXpand.Profile.named.keys.sorted(), id: \.self) { Text($0.capitalized).tag($0) }
            }
            .help("Notation conventions such as an upright d in derivatives.")
        }
        .disabled(!settings.enabled)
        Section("Where ⌃⌘T opens the grid editor") {
            ForEach(TeXpand.StructureProvider.builtIns, id: \.name) { p in
                Toggle(p.environments.prefix(4).joined(separator: ", ") + (p.environments.count > 4 ? ", …" : ""),
                       isOn: providerBinding(p.name))
                    .help("Opens these environments as a grid.")
            }
        }
        .disabled(!settings.enabled || !settings.structureEditor)
        Section("Sets of abbreviations") {
            ForEach(TeXpandPreferences.builtInPacks, id: \.name) { pack in
                Toggle(pack.summary.isEmpty ? pack.name : pack.summary, isOn: packBinding(pack.name))
                    .help("The abbreviations in the \(pack.name) set.")
            }
        }
        .disabled(!settings.enabled)
        .onChange(of: settings) { _, new in TeXpandPreferences.settings = new }
        Section("Your own abbreviations") {
            SettingsNote("Your own abbreviations are in texpand.toml and work in every document. A project can add its own in a texpand.toml beside its main file, and a document in % !texpand lines at its top. Changes apply when you save the file.")
            HStack {
                Button("Open My Abbreviations") {
                    TeXpandPreferences.ensureUserFile()
                    NSWorkspace.shared.open(TeXpandPreferences.userConfigURL)
                }
                .help("Opens your texpand.toml. A new one starts with examples.")
                Spacer()
                Button("Check") { problems = TeXpandPreferences.userDiagnostics() }
                    .help("Lists the mistakes in your texpand.toml.")
            }
            ForEach(problems.indices, id: \.self) { k in
                Text(problems[k].description)
                    .font(DS.Fonts.secondary)
                    .foregroundStyle(problems[k].severity == .error ? DS.Colors.severityError : DS.Colors.textSecondary)
            }
        }
        .onAppear { problems = TeXpandPreferences.userDiagnostics() }
    }

    @State private var problems: [TeXpand.Diagnostic] = []

    /// Refuses letters, digits, whitespace and `\` (TeXpand.Settings.leaderProblem).
    private var leader: Binding<String> {
        Binding(get: { settings.leader }, set: { new in
            let v = String(new.suffix(1))
            if TeXpand.Settings.leaderProblem(v) == nil { settings.leader = v }
        })
    }

    /// A structure provider is on unless `structure:NAME` is in `disable`.
    private func providerBinding(_ name: String) -> Binding<Bool> {
        let key = "structure:" + name
        return Binding(get: { !settings.disabled.contains(key) }, set: { on in
            settings.disabled.removeAll { $0 == key }
            if !on { settings.disabled.append(key); settings.disabled.sort() }
        })
    }

    private func packBinding(_ name: String) -> Binding<Bool> {
        Binding(get: { !settings.disabledPacks.contains(name) }, set: { on in
            settings.disabledPacks.removeAll { $0 == name }
            if !on { settings.disabledPacks.append(name); settings.disabledPacks.sort() }
        })
    }
}
