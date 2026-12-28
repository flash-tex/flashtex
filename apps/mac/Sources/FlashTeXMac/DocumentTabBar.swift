import AppKit
import SwiftUI
import FlashTeXProtocol

/// Document tabs above the editor (mac-ui-redesign): one tab per open
/// project member in `ShellModel.documents` order (entry first), the active
/// one highlighted, a dot for unsaved edits, the helper's durable revision,
/// and a close control on non-entry members that detaches them for this
/// session (`ProjectDocuments.detachDocument`). Switching goes through
/// `ProjectDocuments.switchDocument` so each document keeps its caret and a
/// pending insertion is never applied to the wrong buffer. The Project menu
/// (open includes, save/detach, bibliography kinds) and the kind/byte
/// indicators sit at the trailing end, where the old header put them.
struct DocumentTabBar: View {
    @Environment(ShellModel.self) var model
    @Environment(\.controlActiveState) private var activeState

    static let identifier = "document.tabs"
    /// What all the tabs take side by side: the strip is no wider, so the
    /// room left over is known, and "Not saved yet" shows only when it fits.
    @State private var tabsWidth: CGFloat = .infinity

    var body: some View {
        HStack(spacing: 0) {
            ScrollViewReader { proxy in
                ScrollView(.horizontal, showsIndicators: false) {
                    let titles = DocumentTab.titles(model.chrome.listing.map(\.path))
                    HStack(spacing: 0) {
                        ForEach(model.chrome.listing) { doc in // throttled, change-only copy (ShellChrome.swift): `project.listing` reads `documents` per keystroke
                            DocumentTab(doc: doc, title: titles[doc.path] ?? doc.path, active: doc.path == model.activePath, kind: model.documentKinds.kind(of: doc.path))
                                .id(doc.path)
                        }
                    }
                    .padding(.horizontal, DS.Space.s)
                    .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { tabsWidth = $0 }
                }
                .frame(maxWidth: tabsWidth)
                // The active tab is always in view: switching from the
                // palette, the sidebar or Go to Definition to a tab scrolled
                // out of the bar left no tab highlighted (#2783).
                .onChange(of: model.activePath) { _, path in proxy.scrollTo(path) }
                .onChange(of: model.chrome.listing.count) { _, _ in proxy.scrollTo(model.activePath) }
                .onAppear { proxy.scrollTo(model.activePath) }
                // Overflow shows: tabs cut at an edge fade out there, inside
                // the bar's own padding, so a bar that fits looks the same.
                .mask(HStack(spacing: 0) {
                    LinearGradient(colors: [.clear, .black], startPoint: .leading, endPoint: .trailing).frame(width: DS.Space.s)
                    Rectangle()
                    LinearGradient(colors: [.black, .clear], startPoint: .leading, endPoint: .trailing).frame(width: DS.Space.s)
                })
            }
            .accessibilityElement(children: .contain)
            .accessibilityLabel("Open documents")
            .accessibilityIdentifier(Self.identifier)
            .layoutPriority(1)
            Spacer(minLength: DS.Space.m)
            if model.narrowLayout {
                // The collapsed preview's way back (design-principles §4):
                // the window is too narrow for both columns. Flat icon
                // toggle in the title bar's JetBrains style, not a bezel.
                NarrowPreviewToggle()
            }
            // A document in one file has nothing to list here.
            if ProjectMenu.isShown(active: model.activePath, entry: model.chrome.entryPath, includes: !model.chrome.closure.nodes.isEmpty) {
                ProjectMenu()
            }
            DocumentKindIndicator() // DocumentKinds.swift: helper-reported bibliography kind, read-only
            if model.documentURL == nil {
                // No file identity yet: the one state the modified dot cannot
                // carry. It gives way to the tabs: the title says "Untitled".
                ViewThatFits(in: .horizontal) {
                    Text("Not saved yet").font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textTertiary)
                        .padding(.trailing, DS.Space.m)
                    Spacer().frame(width: DS.Space.m)
                }
                .layoutPriority(0.5)
            } else {
                Spacer().frame(width: DS.Space.m)
            }
        }
        .frame(height: DS.Row.tab)
        .background(DS.Colors.surfacePrimary) // Islands: strip and editor share one surface
        .task(id: LockCheck(urls: model.chrome.listing.compactMap(model.fileURL(of:)), failed: model.files.saveFailures.keys.sorted(), inFront: activeState == .key)) {
            await model.files.refreshLocks(of: model.chrome.listing.compactMap(model.fileURL(of:)))
        }
    }

    /// When the files' locks are looked at again: other files open, a save
    /// failed or went through, or the window came back to the front.
    private struct LockCheck: Equatable { var urls: [URL]; var failed: [String]; var inFront: Bool }
}

struct DocumentTab: View {
    @Environment(ShellModel.self) private var model
    let doc: ProjectDocument
    let title: String
    let active: Bool
    let kind: DocumentKind?
    @State private var hovering = false
    @Environment(\.controlActiveState) private var activeState

    var body: some View {
        let style = FileTypeStyle.of(path: doc.path, entry: doc.role == .entry, bibliography: kind == .bibliography)
        // A file FlashTeX cannot save to now, or one only shown here.
        let locked = model.fileURL(of: doc).flatMap { model.files.locks[$0] } ?? model.project.readOnlyNote(for: doc.path)
        HStack(spacing: 0) {
            Button { model.switchOrNote(doc.path) } label: {
                HStack(spacing: DS.Space.xs) {
                    // Colour-coded file identity, same vocabulary as the tree (§6).
                    Image(systemName: style.systemImage)
                        .font(DS.Fonts.secondary).foregroundStyle(style.color)
                    Text(title).font(DS.Fonts.base).lineLimit(1)
                        .foregroundStyle(active ? DS.Colors.textPrimary : DS.Colors.textSecondary)
                        // MOCK-UP (DesignMock.swift): a file with an error says so on its tab,
                        // with the editor's own underline.
                        .underline(DesignMock.on && DesignMock.worst(in: doc.path, of: model.displayedDiagnostics) != nil, pattern: .dash,
                                   color: DesignMock.worst(in: doc.path, of: model.displayedDiagnostics) == .error
                                       ? Color(nsColor: DS.Palette.errorMark) : Color(nsColor: DS.Palette.warningMark))
                    if locked != nil {
                        Image(systemName: "lock.fill").font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
                    }
                }
                .padding(.leading, DS.Space.l)
                // Room for the close button, on the main file's tab too (it
                // has none), so the gaps between the names are all the same.
                .padding(.trailing, DS.Space.xxs + DS.Size.inlineIconButton + DS.Space.xs)
                .overlay(alignment: .trailing) {
                    if doc.isDirty, doc.role == .entry { modifiedDot.frame(width: DS.Size.toolbarButton) }
                }
                .frame(maxHeight: .infinity)
                .contentShape(Rectangle())
            }
            .buttonStyle(PressableStyle())
            .accessibilityLabel("\(doc.path)\(doc.role == .entry ? ", main file" : "")\(doc.isDirty ? ", edited" : "")\(locked == nil ? "" : ", locked")")
            .accessibilityAddTraits(active ? .isSelected : [])
            .help(Self.tooltip(doc) + (locked.map { " · can't be changed: \($0)" } ?? ""))
        }
        .overlay(alignment: .trailing) {
            if doc.role != .entry {
                Button { model.closeTab(doc.path) } label: {
                    // Not DS.Fonts.header: a bare icon glyph in a fixed
                    // inlineIconButton box, same "icon, not text" rule as
                    // railIcon/toolbarIcon -- DS.Fonts.header would scale
                    // with Text Size and can overflow this fixed box.
                    Image(systemName: "xmark").font(.system(size: 11, weight: .semibold))
                        // Seen on hover and on the active tab only (§5); clear
                        // rather than hidden, so VoiceOver finds it on every tab.
                        .foregroundStyle(hovering || active && !doc.isDirty ? DS.Colors.textSecondary : .clear)
                        .overlay { if doc.isDirty, !hovering { modifiedDot } }
                        .frame(width: DS.Size.inlineIconButton, height: DS.Size.inlineIconButton)
                        .background(hovering ? DS.Colors.hover : .clear, in: RoundedRectangle(cornerRadius: DS.Radius.control))
                        .frame(width: DS.Size.toolbarButton, height: DS.Size.toolbarButton) // the target is larger than the glyph
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("Close \(doc.path); it stays in the project")
                .accessibilityLabel("Close \(doc.path)")
            }
        }
        .frame(maxHeight: .infinity)
        // Islands treatment (context/PROMPT-appearance-overhaul.md §3/§4):
        // the selected tab is a muted blue block on the shared strip surface
        // with a 4pt rounded underline at the strip's bottom edge; inactive
        // tabs carry no chrome beyond a hover wash. An unfocused window's
        // selected tab fades to the chrome tone (§14).
        .background {
            if active {
                UnevenRoundedRectangle(topLeadingRadius: DS.Radius.tab, topTrailingRadius: DS.Radius.tab)
                    .fill(activeState == .inactive ? DS.Colors.tabSelectedInactive : DS.Colors.tabSelected)
            } else if hovering {
                UnevenRoundedRectangle(topLeadingRadius: DS.Radius.tab, topTrailingRadius: DS.Radius.tab)
                    .fill(DS.Colors.hover)
            }
        }
        .overlay(alignment: .bottom) {
            if active {
                UnevenRoundedRectangle(topLeadingRadius: DS.Size.tabUnderline, topTrailingRadius: DS.Size.tabUnderline)
                    .fill(DS.Colors.tabUnderline)
                    .frame(height: DS.Size.tabUnderline)
                    .padding(.horizontal, DS.Space.xs)
            }
        }
        .onHover { hovering = $0 }
        .contextMenu {
            Button("Show \(doc.path)") { model.switchOrNote(doc.path) }.disabled(active)
            if doc.role != .entry {
                Button("Save \(doc.path)") { Task { await model.saveDocumentInteractive(doc.path) } }
                    .disabled(model.documentURL == nil)
            }
            // Chapter focus (EngineV3FocusChapter.swift): an `\include`d file only.
            if model.engineV3.focus.chapters.contains(where: { $0.path == doc.path }) {
                Button("Show Whole Document in Preview") { model.showWholeDocument() }
            } else if model.focusChapter(for: doc.path) != nil {
                Button("Focus Preview on This Chapter") { model.focusPreview(on: doc.path) }
            }
            Button("Reveal in Finder") {
                if !RevealInFinder.reveal(path: doc.path, root: model.project.projectRoot) { model.captureNote = "\(doc.path) is not on disk." }
            }
            .disabled(model.project.projectRoot == nil)
            Divider()
            if doc.role != .entry { Button("Close") { model.closeTab(doc.path) } }
            Button("Close Others") { model.closeOtherTabs(than: doc.path) }
                .disabled(!model.chrome.listing.contains { $0.role != .entry && $0.path != doc.path })
        }
        .accessibilityElement(children: .contain) // the tab and its Close button, each its own control
    }

    /// Unsaved edits. It takes no width of its own: at every key and save
    /// the tabs after it would move.
    private var modifiedDot: some View {
        Circle().fill(DS.Colors.statusModified).frame(width: DS.Size.modifiedDot, height: DS.Size.modifiedDot)
    }

    /// What each tab is called: the file's name, with as much of its folder
    /// as tells apart two that match.
    static func titles(_ paths: [String]) -> [String: String] {
        let alike = Dictionary(grouping: paths) { ($0 as NSString).lastPathComponent.lowercased() }
        var out: [String: String] = [:]
        for path in paths {
            let parts = path.split(separator: "/"), others = (alike[(path as NSString).lastPathComponent.lowercased()] ?? []).filter { $0 != path }
            var shown = 1
            while shown < parts.count, others.contains(where: { $0.lowercased().split(separator: "/").suffix(shown) == path.lowercased().split(separator: "/").suffix(shown) }) {
                shown += 1
            }
            out[path] = parts.suffix(shown).joined(separator: "/")
        }
        return out
    }

    static func tooltip(_ doc: ProjectDocument) -> String {
        var s = doc.path
        switch doc.role {
        case .entry: s += " — the main file"
        case .included(let from): s += " — included from \(from)"
        case .opened: break
        }
        if doc.isDirty { s += " · edited" }
        return s
    }
}

/// Reopens the preview while the narrow layout collapses it: the same flat
/// JetBrains icon treatment as the title bar row (IconButtonLabel).
private struct NarrowPreviewToggle: View {
    @Environment(ShellModel.self) var model
    @State private var hovering = false

    var body: some View {
        Toggle(isOn: Binding(get: { model.narrowPreviewShown }, set: { _ in model.togglePreview() })) {
            IconButtonLabel(icon: "doc.richtext", on: model.narrowPreviewShown, hovering: hovering)
        }
        .toggleStyle(.button).buttonStyle(PressableStyle())
        .onHover { hovering = $0 }
        .help(model.previewHidden ? "Show the preview" : "Show the preview (the window is too narrow for editor and preview side by side)")
        .accessibilityLabel("Show preview")
    }
}

/// Project membership: open the entry document's `\input`/`\include`
/// targets, save or close the active non-entry document. Discovery runs
/// when the menu opens (bounded lexical scan, ProjectDocuments.swift).
struct ProjectMenu: View {
    @Environment(ShellModel.self) var model

    /// The entry file includes something, or another file is in front (the
    /// menu saves and closes it).
    static func isShown(active: String, entry: String, includes: Bool) -> Bool { includes || active != entry }

    var body: some View {
        Menu {
            // The transitive closure (chapter → section → …), depth-first in
            // source order, indented by depth; cycles and missing files are
            // listed with their reason. Bounded: 8 levels, 256 documents.
            let closure = model.chrome.closure // throttled copy (ShellChrome): `discoverClosure()` reads the entry text per keystroke
            if closure.nodes.isEmpty {
                Text("No \\input or \\include in \(model.chrome.entryPath)")
            }
            ForEach(Array(closure.nodes.enumerated()), id: \.offset) { _, n in
                let indent = String(repeating: "    ", count: max(0, n.depth))
                let name = n.resolvedPath ?? n.reference.argument
                switch n.state {
                case .available:
                    Button(indent + "Open \(name)") { Task { await model.openAndSwitch(name, role: .included(from: n.from)) { model.captureNote = $0 } } }
                case .open:
                    Button(indent + "Show \(name)") { model.switchOrNote(name) }
                case .unresolvable(let why):
                    Text(indent + "\\\(n.reference.kind.rawValue){\(n.reference.argument)}: \(why)")
                }
            }
            if closure.truncated { Text("Only the first \(ProjectDocuments.maxClosureDocuments) files are listed") }
            if closure.nodes.contains(where: { $0.state == .available }) {
                Button("Open All Includes") { Task { await model.project.openDiscoveredIncludes() } }
                    .help("Opens every file in this list. The ones that could not be opened are listed below it.")
            }
            if let report = model.project.lastOpenReport, !report.unresolvable.isEmpty {
                Divider()
                Text("\(report.unresolvable.count) file\(report.unresolvable.count == 1 ? "" : "s") could not be opened")
                ForEach(Array(report.unresolvable.enumerated()), id: \.offset) { _, line in Text(line) }
            }
            if model.activePath != model.chrome.entryPath {
                Divider()
                Button("Save \(model.activePath)") { Task { await model.saveDocumentInteractive(model.activePath) } }
                    .disabled(model.documentURL == nil)
                Button("Close \(model.activePath)") { model.closeTab(model.activePath) }
            }
        } label: {
            Label("Included Files", systemImage: "doc.on.doc").font(DS.Fonts.secondary).foregroundStyle(DS.Colors.textSecondary)
        }
        .font(DS.Fonts.secondary)
        .controlSize(.small)
        .menuStyle(.borderlessButton).fixedSize()
        .help("The files \(model.chrome.entryPath) includes: open one, or all of them")
    }
}

extension ShellModel {
    /// The tab's Close button and ⌘W: the file stays in the project and on
    /// disk. Edits not saved yet are saved first, as autosave would have in
    /// a moment; with autosave off `ask` decides. The tab beside it shows next.
    @discardableResult
    func closeTab(_ path: String, ask: @escaping @MainActor (ShellModel, String) async -> CloseTabAnswer = ShellModel.askBeforeClosingTab) -> Task<CloseTabOutcome, Never> {
        if let closing = closingTabs[path] { return closing }
        let closing = Task<CloseTabOutcome, Never> {
            defer { closingTabs[path] = nil }
            var discarding = false
            if project.isDirty(path) {
                switch await saveBeforeClosing(path, ask: ask) {
                case .save: break
                case .dontSave: discarding = true
                case .cancel: return .cancelled
                case nil: return .kept
                }
            }
            switch await project.detachDocument(path, discardingEdits: discarding) {
            case .refused(let why):
                captureNote = why
                return .kept
            case .detached(let path):
                captureNote = "Closed \(path). It is still in the project." + (discarding ? " Its unsaved edits are in File › Restore Unsaved Snapshot…" : "")
                return .closed
            }
        }
        closingTabs[path] = closing
        return closing
    }

    /// Saves the unsaved edits of a document about to close, as autosave would
    /// have in a moment; with autosave off `ask` decides. Nil: they could not
    /// be saved, and its note and banner say why.
    func saveBeforeClosing(_ path: String, ask: @MainActor (ShellModel, String) async -> CloseTabAnswer) async -> CloseTabAnswer? {
        let answer = EditorPreferences.shared.autosave ? .save : await ask(self, path)
        guard answer == .save else { return answer }
        await saveDocumentInteractive(path)
        return project.isDirty(path) ? nil : .save
    }

    /// Closes every tab but `path`'s and the main file's. Cancel, when one
    /// asks, leaves the rest open too.
    @discardableResult
    func closeOtherTabs(than path: String, ask: @escaping @MainActor (ShellModel, String) async -> CloseTabAnswer = ShellModel.askBeforeClosingTab) -> Task<Void, Never> {
        let others = documents.map(\.path).filter { $0 != path && $0 != project.entryPath }
        if others.contains(activePath) { _ = project.switchDocument(to: path, passive: true) } // the tab that stays
        return Task { for other in others where await closeTab(other, ask: ask).value == .cancelled { return } }
    }

    /// `kept`: its edits could not be saved.
    enum CloseTabOutcome: Equatable { case closed, kept, cancelled }
    enum CloseTabAnswer { case save, dontSave, cancel }

    static func askBeforeClosingTab(_ model: ShellModel, _ path: String) async -> CloseTabAnswer {
        guard !runningUnderXCTest, let window = ProjectWindows.shared.entry(for: model)?.window ?? NSApp.keyWindow else { return .cancel }
        let alert = NSAlert()
        alert.messageText = "Save changes to \(path)?"
        alert.informativeText = "If you don't save, the file keeps its last saved text."
        alert.addButton(withTitle: "Save")
        alert.addButton(withTitle: "Cancel")
        alert.addButton(withTitle: "Don't Save")
        switch await alert.beginSheetModal(for: window) {
        case .alertFirstButtonReturn: return .save
        case .alertThirdButtonReturn: return .dontSave
        default: return .cancel
        }
    }
}
