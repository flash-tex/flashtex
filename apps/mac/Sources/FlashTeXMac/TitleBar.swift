import AppKit
import SwiftUI

/// The single title-bar control row (owner feedback on #653): Compile, the
/// project's name, then Export PDF and the Captures inspector toggle. At most
/// three controls (style guide); the rest have their menu items: the command
/// palette, the zoom commands, Dark Preview and Focus Preview on This Chapter
/// are in View, and the zoom is in the status bar too.
///
/// Drawn as content, IntelliJ-fashion, not as `NSToolbarItem`s: macOS 26
/// floats every toolbar item on a Liquid Glass platter (`NSToolbarPlatterView`
/// renders the capsule as its own layer contents, past any public API), and
/// the owner's direction is flat JetBrains/Android Studio buttons on one
/// chrome surface. The window keeps an empty `NSToolbar` purely so AppKit
/// gives the title bar its unified-compact height and centres the traffic
/// lights in it (WindowChrome.swift); this row occupies exactly that region
/// and `TitleBarDragSurface` keeps it dragging like a real title bar.
///
/// Every action here is an existing model operation with its menu, shortcut
/// and palette entry intact; nothing in this row is a new behaviour.
struct TitleBarRow: View {
    @Environment(ShellModel.self) var model

    var body: some View {
        HStack(spacing: DS.Space.xs) {
            CompileTitleBarButton()
            ProjectNameLabel()
            Spacer(minLength: DS.Space.m)
            ExportTitleBarButton()
            CapturesTitleBarToggle()
        }
        .padding(.leading, DS.Layout.trafficLightClearance)
        .padding(.trailing, DS.Space.m)
        .frame(height: DS.Layout.titleBarHeight)
        .frame(maxWidth: .infinity)
        .background { TitleBarDragSurface() } // empty areas drag the window; double-click follows the system titlebar action
        .background(DS.Colors.surfaceSecondary)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Toolbar")
    }
}

extension TitleBarRow {
    /// The project's folder ("thesis"), else the file's name, else "Untitled".
    static func projectName(for url: URL?) -> String {
        guard let url else { return UntitledDocument.title }
        let folder = url.deletingLastPathComponent().lastPathComponent
        return folder.isEmpty || folder == "/" ? url.lastPathComponent : folder
    }

    /// The Compile button's tooltip: the engine with the route help the
    /// preview HUD shows (`ShellChrome.routeHelp`, app-parity gap C21), or
    /// the bare command while the engine session is off.
    static func compileHelp(route: ShellChrome.Route, routeHelp: String) -> String {
        if route == .engineV3 { return "Compile (File > Compile, ⌘B) — engine v3: " + routeHelp }
        return "Compile (File > Compile, ⌘B)"
    }
}

/// Fills the custom title-bar row behind its controls: pressing an empty
/// area moves the window exactly like a stock title bar, and double-click
/// performs the system titlebar action (zoom, or what the user configured).
private struct TitleBarDragSurface: NSViewRepresentable {
    final class DragView: NSView {
        override var mouseDownCanMoveWindow: Bool { true }

        override func mouseUp(with event: NSEvent) {
            if event.clickCount == 2, let window {
                switch UserDefaults.standard.string(forKey: "AppleActionOnDoubleClick") {
                case "Minimize": window.performMiniaturize(nil)
                case "None": break
                default: window.performZoom(nil)
                }
            }
            super.mouseUp(with: event)
        }
    }

    func makeNSView(context: Context) -> DragView { DragView() }
    func updateNSView(_ view: DragView, context: Context) {}
}

// MARK: - the JetBrains title-bar button

/// The project's name. The window drags by it, as by a real title.
private struct ProjectNameLabel: View {
    @Environment(ShellModel.self) var model

    var body: some View {
        Text(TitleBarRow.projectName(for: model.documentURL))
            .font(DS.Fonts.base.weight(.semibold)).foregroundStyle(DS.Colors.textPrimary)
            .lineLimit(1).truncationMode(.middle)
            .padding(.leading, DS.Space.s)
            .allowsHitTesting(false)
            .accessibilityLabel("Project: \(TitleBarRow.projectName(for: model.documentURL))")
            .accessibilityIdentifier("toolbar.project")
    }
}

/// The Compile button: a plain single-click action (⌘B) drawn as the
/// JetBrains run-green triangle — the one deliberate colour accent in the
/// title bar. No menu here (owner + review on #653): the press-and-hold
/// `primaryAction:` menu was undiscoverable. Auto-compile moved to
/// Settings > Compile (EditorPreferences.swift).
private struct CompileTitleBarButton: View {
    @Environment(ShellModel.self) var model
    @State private var hovering = false

    var body: some View {
        Button {
            model.compileCommand() // the engine (EngineV3Session)
        } label: {
            Image(systemName: "play.fill")
                .font(DS.Fonts.toolbarIcon)
                .foregroundStyle(DS.Colors.runAccent)
                .frame(width: DS.Size.toolbarButton, height: DS.Size.toolbarButton)
                .background(hovering ? DS.Colors.hover : .clear,
                            in: RoundedRectangle(cornerRadius: DS.Radius.tab))
                .contentShape(Rectangle())
        }
        .buttonStyle(PressableStyle())
        .onHover { hovering = $0 }
        // The throttled chrome mirror, not the session: the title bar must
        // not re-evaluate per request (ShellModel toolbar mirrors).
        .help(TitleBarRow.compileHelp(route: model.chrome.route, routeHelp: model.chrome.routeHelp))
        .accessibilityLabel("Compile")
        .accessibilityIdentifier("toolbar.compile")
    }
}

/// Export PDF… — one route, so one plain button rather than a menu of
/// near-duplicates: the engine's export (ExactPDFExport.swift).
private struct ExportTitleBarButton: View {
    @Environment(ShellModel.self) var model
    @State private var hovering = false

    var body: some View {
        Button { model.exportPDF() } label: {
            IconButtonLabel(icon: "square.and.arrow.up", hovering: hovering)
        }
        .buttonStyle(PressableStyle())
        .disabled(!model.exportAvailable)
        .onHover { hovering = $0 }
        .help("Export PDF… (⌘⇧E): the PDF pdflatex would write for this document")
        .accessibilityLabel("Export PDF")
        .accessibilityIdentifier("toolbar.export-pdf")
    }
}

private struct CapturesTitleBarToggle: View {
    @Environment(ShellModel.self) var model
    @State private var hovering = false

    var body: some View {
        @Bindable var model = model
        let n = model.captureInbox.items.count
        Toggle(isOn: $model.captureInboxVisible) {
            IconButtonLabel(icon: "tray", on: model.captureInboxVisible, hovering: hovering)
                .overlay(alignment: .topTrailing) {
                    if n > 0 {
                        Text("\(n)")
                            .font(DS.Fonts.header)
                            .foregroundStyle(.white)
                            .padding(.horizontal, DS.Space.xs)
                            .background(DS.Colors.accentSelection, in: Capsule())
                            .accessibilityHidden(true)
                    }
                }
        }
        .toggleStyle(.button).buttonStyle(PressableStyle())
        .onHover { hovering = $0 }
        .help("Show or hide the Captures inspector (View, ⌘⇧I): captures from the iPad, their proposals, Insert at caret")
        .accessibilityLabel(n > 0 ? "Captures, \(n) item\(n == 1 ? "" : "s")" : "Captures")
        .accessibilityIdentifier("toolbar.captures")
    }
}
