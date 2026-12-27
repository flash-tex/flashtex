import SwiftUI

/// The "Capture conversion" section of Settings › Images & Captures: which provider turns
/// an iPad/Nearby capture (drawing or photo) into LaTeX, its model, and its
/// API key (stored in the Keychain by ConversionCredential.swift, never in
/// UserDefaults). This is the editor's only model-backed feature; it is off
/// whenever the provider is "None" or no key is present.
/// The key field is cleared after saving; the status line only ever says
/// present/absent and where from.
struct ConversionPreferencesSection: View {
    @State private var provider = ConversionPreferences.shared.provider
    @State private var draftKey = ""
    @State private var status = ConversionCredential.status(for: ConversionPreferences.shared.provider)
    @State private var note: String?
    @State private var model = ""
    /// The picker's selection: a known id, or "custom" to type one.
    @State private var pickedModel = ""
    private static let customModel = "custom"
    static func pick(_ model: String, for provider: ConversionProvider) -> String {
        provider.selectableModels.contains(model) ? model : customModel
    }

    var body: some View {
        Section("Capture conversion") {
            Picker("Provider", selection: $provider) {
                ForEach(ConversionProvider.allCases) { Text($0.label).tag($0) }
            }
            .onChange(of: provider) { _, p in
                ConversionPreferences.shared.provider = p
                refresh()
            }
            .accessibilityLabel("Capture conversion provider")
            .help("The service that turns a drawing or photo into LaTeX. With None, captures are still received and kept.")
            if !status.nothingSaved {
                SettingsNote(status.text)
                    .accessibilityLabel("Conversion API key status")
            }
            if provider.needsCredential {
                HStack {
                    SecureField("\(provider.displayName) API key", text: $draftKey, prompt: Text(status.nothingSaved ? "None saved yet" : "API key"))
                        .textFieldStyle(.roundedBorder)
                        .accessibilityLabel("\(provider.displayName) API key")
                        .help("Saved in your Keychain.")
                        .onSubmit(save)
                    Button("Save", action: save)
                        .help("Save the key in your Keychain")
                        .disabled(draftKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    Button("Remove", action: remove)
                        .disabled(status.resolution?.source != .keychain)
                        .help("Deletes the key from your Keychain.")
                }
                Picker("Model", selection: $pickedModel) {
                    ForEach(provider.selectableModels, id: \.self) { id in
                        Text(id == provider.defaultModel ? "\(id) (default)" : id).tag(id)
                    }
                    Text("Other…").tag(Self.customModel)
                }
                .onChange(of: pickedModel) { _, picked in
                    guard picked != Self.customModel, picked != model else { return }
                    model = picked
                    saveModel()
                }
                .accessibilityLabel("Conversion model")
                if pickedModel == Self.customModel {
                    HStack {
                        TextField("Model name", text: $model)
                            .textFieldStyle(.roundedBorder)
                            .accessibilityLabel("Conversion model name")
                            .onSubmit(saveModel)
                        Button("Use", action: saveModel)
                            .disabled(!ConversionCredential.isValidModel(model))
                    }
                }
            }
            if let note {
                SettingsNote(note).textSelection(.enabled)
                    .accessibilityLabel("Conversion status note")
            }
            SettingsNote("Converting sends the picture, and the text around the place it goes, to the service you choose. You review the LaTeX before it is inserted. After changing the service, model or key, choose File › Captures › Turn On Conversion again.")
        }
        .onAppear { refresh() }
    }

    private func refresh() {
        provider = ConversionPreferences.shared.provider
        status = ConversionCredential.status(for: provider)
        model = ConversionCredential.model(for: provider, environment: [:])
        pickedModel = Self.pick(model, for: provider)
    }

    private func save() {
        switch ConversionCredential.store(draftKey, for: provider) {
        case .success:
            draftKey = ""
            note = "Key saved."
        case .failure(let e):
            note = e.text
        }
        status = ConversionCredential.status(for: provider)
        NotificationCenter.default.post(name: ConversionPreferences.didChange, object: nil)
    }

    private func remove() {
        switch ConversionCredential.remove(for: provider) {
        case .success: note = "Key removed."
        case .failure(let e): note = e.text
        }
        status = ConversionCredential.status(for: provider)
        NotificationCenter.default.post(name: ConversionPreferences.didChange, object: nil)
    }

    private func saveModel() {
        guard ConversionCredential.isValidModel(model) else { note = "A model name can only have letters, digits, hyphens, dots and underscores."; return }
        ConversionPreferences.shared.setModel(model, for: provider)
        model = ConversionCredential.model(for: provider, environment: [:])
        pickedModel = Self.pick(model, for: provider)
        note = "Using \(model)."
    }
}
