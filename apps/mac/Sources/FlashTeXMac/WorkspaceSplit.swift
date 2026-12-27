import AppKit
import SwiftUI

/// The main window's structural core: real `NSSplitViewController`s
/// (context/DECISION-swift-vs-alternatives.md — SwiftUI for pixels, AppKit
/// for structure). `HSplitView` offers no minimums, no collapse, no divider
/// styling and no persistence; these do, for free. The panes themselves stay
/// SwiftUI (`WorkspaceSidebar`, `EditorPane`, `PreviewPane`, `ProblemsPanel`)
/// hosted per split item, so all behaviour — every action, shortcut and
/// model seam — is untouched.
///
/// Layout (design-principles §4):
///
///     sidebar │ editor │ preview        ← EditorPreviewSplitViewController
///             │ ───────────────         ← CenterSplitViewController (stacked)
///             │ problems
///     ↑ WorkspaceSplitViewController
///
/// The icon rail and the status bar frame this in `ContentView`.

// MARK: - divider styling

/// A hairline divider in the Islands border tone: panels separate by tone,
/// not by system chrome.
final class ThinSplitView: NSSplitView {
    override var dividerThickness: CGFloat { DS.Size.hairline }
    override var dividerColor: NSColor { DS.NSColors.gutterHairline }
}

/// Base controller over a `ThinSplitView` with the CodeEdit-documented
/// quirk fixed: AppKit hides dividers when only one arranged item remains
/// visible, which reads as the panel bleeding into its neighbour.
class ThinSplitViewController: NSSplitViewController {
    /// Split positions persist through `NSSplitView` autosave — except under
    /// XCTest, where accumulated positions would make snapshot geometry
    /// nondeterministic between runs. `swift test` sets neither XCTest
    /// variable (its `xctest` runner only loads the bundle), so the XCTest
    /// class is checked too, as `EngineV3Host.underTest` does: without it the
    /// shell snapshots restored whatever split width an earlier test left in
    /// the runner's `com.apple.dt.xctest.tool` defaults domain.
    static let autosaveEnabled = ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] == nil
        && ProcessInfo.processInfo.environment["XCTestSessionIdentifier"] == nil
        && NSClassFromString("XCTestCase") == nil

    init(vertical: Bool, autosaveName: String?) {
        super.init(nibName: nil, bundle: nil)
        let sv = ThinSplitView()
        sv.isVertical = vertical
        sv.dividerStyle = .thin
        if let autosaveName, Self.autosaveEnabled { sv.autosaveName = autosaveName }
        splitView = sv
    }

    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

    override func splitView(_ splitView: NSSplitView, shouldHideDividerAt dividerIndex: Int) -> Bool {
        guard splitViewItems.count > 1 else { return false }
        return super.splitView(splitView, shouldHideDividerAt: dividerIndex)
    }

    /// Points the divider's grab zone reaches past its drawn line on each
    /// side. The line stays a hairline; a press within this distance drags
    /// it instead of starting a selection in the pane beside it (#2680:
    /// only a press within ~1 pt grabbed it, 3 of 8 aimed presses).
    static let dividerGrabOutset: CGFloat = 3

    override func splitView(_ splitView: NSSplitView, effectiveRect proposedEffectiveRect: NSRect,
                            forDrawnRect drawnRect: NSRect, ofDividerAt dividerIndex: Int) -> NSRect {
        let proposed = super.splitView(splitView, effectiveRect: proposedEffectiveRect, forDrawnRect: drawnRect, ofDividerAt: dividerIndex)
        let o = Self.dividerGrabOutset
        return proposed.union(splitView.isVertical ? drawnRect.insetBy(dx: -o, dy: 0) : drawnRect.insetBy(dx: 0, dy: -o))
    }
}

// MARK: - editor | preview

/// The centre columns. Owns the narrow-layout rule (design-principles §4):
/// below the width where both columns fit, the preview collapses to a toggle
/// rather than being crushed under its minimum.
final class EditorPreviewSplitViewController: ThinSplitViewController {
    let editorItem: NSSplitViewItem
    let previewItem: NSSplitViewItem
    /// Reports narrowness whenever `setNarrow` changes it.
    var onNarrowChange: ((Bool) -> Void)?
    private var narrow = false
    /// Which column shows while narrow (`ShellModel.narrowPreviewShown`),
    /// pushed by the representable and re-applied on every layout pass.
    /// Back to the editor (the preview's back button, the tab bar's toggle)
    /// gives the editor the keyboard again: hiding its column had taken it
    /// away, and typing went nowhere until a click (#2579).
    var previewShownWhileNarrow = false {
        didSet {
            applyNarrow()
            if narrow, oldValue, !previewShownWhileNarrow { focusEditor() }
        }
    }

    /// While `showEditor(keyboard: false)` shows the column.
    private var keyboardStays = false

    /// Makes the editor's text view the window's first responder.
    func focusEditor() {
        if keyboardStays { return }
        let pane = editorItem.viewController.view
        guard let window = view.window,
              let tv = TypingBenchDriver.findTextView(in: [pane]) ?? Self.textView(in: pane) else { return }
        if window.firstResponder !== tv { window.makeFirstResponder(tv) }
    }

    /// Shows the editor's column, however it was hidden (the narrow layout's
    /// toggle, a divider dragged over it), and gives it the `keyboard`
    /// (`ShellModel.revealEditor`).
    func showEditor(keyboard: Bool = true) {
        keyboardStays = !keyboard
        defer { keyboardStays = false }
        if previewShownWhileNarrow { previewShownWhileNarrow = false }
        guard editorItem.isCollapsed else { return }
        editorItem.isCollapsed = false
        focusEditor()
    }

    /// The pages take the keyboard, so Page Up/Down and the arrows scroll them.
    func focusPreview() {
        guard let pages = Self.pages(in: previewItem.viewController.view) else { return }
        view.window?.makeFirstResponder(pages)
    }

    private static func pages(in view: NSView) -> EngineV3PagesView? {
        if let pages = view as? EngineV3PagesView { return pages }
        for sub in view.subviews { if let found = Self.pages(in: sub) { return found } }
        return nil
    }

    /// Whether the keyboard is in `item`'s column (its text, its find bar).
    private func keyboard(isIn item: NSSplitViewItem) -> Bool {
        guard let responder = view.window?.firstResponder as? NSView else { return false }
        return responder.isDescendant(of: item.viewController.view)
    }

    /// The first text view under `view` that takes the keyboard (the source
    /// editor's is found by its label first: `TypingBenchDriver.findTextView`).
    static func textView(in view: NSView) -> NSTextView? {
        if view.isHidden { return nil }
        if let tv = view as? NSTextView, tv.isEditable, tv.acceptsFirstResponder { return tv }
        for sub in view.subviews { if let tv = textView(in: sub) { return tv } }
        return nil
    }

    init(editor: NSViewController, preview: NSViewController) {
        editorItem = NSSplitViewItem(viewController: editor)
        editorItem.minimumThickness = DS.Layout.editorMinWidth
        // canCollapse stays true: programmatic `isCollapsed` is what drives
        // the narrow layout, and a divider drag past the minimum collapsing
        // a column is VS Code behaviour anyway.
        editorItem.canCollapse = true
        editorItem.holdingPriority = NSLayoutConstraint.Priority(249)
        previewItem = NSSplitViewItem(viewController: preview)
        previewItem.minimumThickness = DS.Layout.previewMinWidth
        previewItem.canCollapse = true
        previewItem.holdingPriority = NSLayoutConstraint.Priority(251)
        super.init(vertical: true, autosaveName: "FlashTeX.workspace.split.editorPreview")
        addSplitViewItem(editorItem)
        addSplitViewItem(previewItem)
        NotificationCenter.default.addObserver(self, selector: #selector(sheetChanged(_:)), name: NSWindow.willBeginSheetNotification, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(sheetChanged(_:)), name: NSWindow.didEndSheetNotification, object: nil)
    }

    /// Reports a sheet beginning (true) or ended on this window (`ShellModel.sheetChanged`).
    var onSheetChange: ((Bool) -> Void)?
    @objc private func sheetChanged(_ note: Notification) {
        guard isViewLoaded, let window = view.window, note.object as? NSWindow === window else { return }
        onSheetChange?(note.name == NSWindow.willBeginSheetNotification)
    }

    /// Set by the owner (WorkspaceSplitViewController), which measures the
    /// width the two columns *would* have — a metric that does not move when
    /// a column collapses, so the state cannot flip-flop.
    func setNarrow(_ value: Bool) {
        let changed = value != narrow
        narrow = value
        // Enforce on every layout pass, not only on changes: a transient
        // zero-width pass while the window reaches its size can make AppKit
        // collapse a `canCollapse` column on its own; this puts the columns
        // back in the state the narrow rule wants.
        applyNarrow()
        if changed { onNarrowChange?(value) }
    }

    /// One of the two columns leaves entirely in the narrow layout; both are
    /// shown otherwise (design-principles §4).
    func applyNarrow() {
        let collapseEditor = narrow && previewShownWhileNarrow
        let collapsePreview = narrow && !previewShownWhileNarrow
        // The keyboard follows the column that shows: a hidden editor must not have it.
        let toPreview = collapseEditor && !editorItem.isCollapsed && keyboard(isIn: editorItem)
        let toEditor = !collapseEditor && editorItem.isCollapsed && keyboard(isIn: previewItem)
        if editorItem.isCollapsed != collapseEditor { editorItem.isCollapsed = collapseEditor }
        if previewItem.isCollapsed != collapsePreview { previewItem.isCollapsed = collapsePreview }
        if toPreview { focusPreview() }
        if toEditor { focusEditor() }
    }
}

// MARK: - centre | problems

final class CenterSplitViewController: ThinSplitViewController {
    let problemsItem: NSSplitViewItem

    init(editorPreview: NSViewController, problems: NSViewController) {
        problemsItem = NSSplitViewItem(viewController: problems)
        super.init(vertical: false, autosaveName: "FlashTeX.workspace.split.problems")
        let top = NSSplitViewItem(viewController: editorPreview)
        top.minimumThickness = DS.Layout.editorMinHeightAbovePanel
        top.canCollapse = false
        top.holdingPriority = NSLayoutConstraint.Priority(249)
        problemsItem.minimumThickness = DS.Layout.problemsMinHeight
        problemsItem.canCollapse = false
        problemsItem.holdingPriority = NSLayoutConstraint.Priority(251)
        addSplitViewItem(top)
        addSplitViewItem(problemsItem)
    }

    /// The Problems panel never takes more than its share of the window
    /// (DS.Layout.problemsMaxFraction) — at 1000×640 the editor keeps ~15
    /// lines instead of 10.
    private var heightCap: NSLayoutConstraint?
    override func viewDidLoad() {
        super.viewDidLoad()
        let cap = problemsItem.viewController.view.heightAnchor.constraint(
            lessThanOrEqualTo: splitView.heightAnchor, multiplier: DS.Layout.problemsMaxFraction)
        cap.priority = NSLayoutConstraint.Priority(999)
        cap.isActive = !problemsItem.isCollapsed
        heightCap = cap
    }

    /// Shows or hides the Problems panel. The share above holds only while it
    /// shows: a hidden panel keeps its last height (260 pt), so the share made
    /// the editor at least 650 pt tall, and in a shorter window the title bar
    /// row and tabs went off the top.
    func setProblemsCollapsed(_ collapsed: Bool) {
        guard problemsItem.isCollapsed != collapsed else { return }
        if collapsed { heightCap?.isActive = false }
        problemsItem.isCollapsed = collapsed
        if !collapsed { heightCap?.isActive = true }
    }

    /// First appearance with no autosaved position: give the panel its ideal
    /// height (the divider position must be set after layout has a height —
    /// and on a vertical stack it needs setting twice, see CodeEdit).
    private var appliedInitialPosition = false
    override func viewDidLayout() {
        super.viewDidLayout()
        guard !appliedInitialPosition, view.bounds.height > 0, !problemsItem.isCollapsed else { return }
        appliedInitialPosition = true
        if splitView.autosaveName == nil
            || UserDefaults.standard.object(forKey: "NSSplitView Subview Frames FlashTeX.workspace.split.problems") == nil {
            let position = max(0, view.bounds.height - DS.Layout.problemsIdealHeight)
            splitView.setPosition(position, ofDividerAt: 0)
            splitView.setPosition(position, ofDividerAt: 0)
        }
    }
}

// MARK: - sidebar | centre

final class WorkspaceSplitViewController: ThinSplitViewController {
    let sidebarItem: NSSplitViewItem
    let centerVC: CenterSplitViewController
    let editorPreviewVC: EditorPreviewSplitViewController

    init(sidebar: NSViewController, editor: NSViewController, preview: NSViewController, problems: NSViewController) {
        editorPreviewVC = EditorPreviewSplitViewController(editor: editor, preview: preview)
        centerVC = CenterSplitViewController(editorPreview: editorPreviewVC, problems: problems)
        // Deliberately NOT `sidebarWithViewController:` — that applies the
        // translucent sidebar material and forces collapse/spring-loading;
        // the IDE look wants a flat opaque tool window (brief §2).
        sidebarItem = NSSplitViewItem(viewController: sidebar)
        sidebarItem.minimumThickness = DS.Layout.sidebarMinWidth
        sidebarItem.maximumThickness = DS.Layout.sidebarMaxWidth
        sidebarItem.canCollapse = false
        sidebarItem.holdingPriority = NSLayoutConstraint.Priority(260)
        super.init(vertical: true, autosaveName: "FlashTeX.workspace.split.sidebar")
        addSplitViewItem(sidebarItem)
        addSplitViewItem(NSSplitViewItem(viewController: centerVC))
    }

    /// VS Code's default: `min(300, windowWidth / 4)`, floored at the
    /// sidebar minimum — applied only when there is no autosaved position.
    private var appliedInitialPosition = false
    override func viewDidLayout() {
        super.viewDidLayout()
        if !appliedInitialPosition, view.bounds.width > 0 {
            appliedInitialPosition = true
            if splitView.autosaveName == nil
                || UserDefaults.standard.object(forKey: "NSSplitView Subview Frames FlashTeX.workspace.split.sidebar") == nil {
                let width = max(DS.Layout.sidebarMinWidth, min(DS.Layout.sidebarDefaultWidth, view.bounds.width / 4))
                splitView.setPosition(width, ofDividerAt: 0)
            }
        }
        reportNarrow()
    }

    /// A column collapsed or expanded. Hiding the sidebar changes no frame
    /// of this view and runs no `viewDidLayout` (showing it does), so the
    /// narrow decision is also made here: before, the editor kept the whole
    /// width after the sidebar was hidden, the preview only behind its
    /// toggle until a relaunch (#2580).
    override func splitViewDidResizeSubviews(_ notification: Notification) {
        super.splitViewDidResizeSubviews(notification)
        reportNarrow()
    }

    /// The narrow decision (design-principles §4): what the editor+preview
    /// columns would get — window width minus the sidebar as it stands —
    /// measured here because it does not move when a column collapses.
    func reportNarrow() {
        let sidebarWidth = sidebarItem.isCollapsed ? 0 : sidebarItem.viewController.view.frame.width
        let available = view.bounds.width - sidebarWidth - splitView.dividerThickness
        let narrow = available < DS.Layout.editorMinWidth + DS.Layout.previewMinWidth + DS.Layout.resizeHandleHeight
        editorPreviewVC.setNarrow(narrow)
    }
}

// MARK: - SwiftUI bridge

/// Hosts the split tree and keeps its collapse state in step with the
/// workspace flags. All panes read `ShellModel` from the environment exactly
/// as before; this view only builds structure.
struct WorkspaceSplitPane: NSViewControllerRepresentable {
    @Environment(ShellModel.self) var model
    var nearby: NearbyState
    var projectVisible: Bool
    var outlineVisible: Bool
    /// Read in ContentView's body (so `@Observable` tracking re-runs the
    /// update when they change) and pushed into the split tree here.
    var problemsVisible: Bool
    var narrowPreviewShown: Bool

    func makeNSViewController(context: Context) -> WorkspaceSplitViewController {
        let model = self.model
        let sidebar = NSHostingController(
            rootView: AnyView(WorkspaceSidebar(projectVisible: projectVisible, outlineVisible: outlineVisible)
                .environment(model).environmentObject(nearby)))
        sidebar.sizingOptions = []
        let editor = NSHostingController(rootView: EditorPane().environment(model).environmentObject(nearby))
        editor.sizingOptions = []
        let preview = NSHostingController(rootView: PreviewPane().environment(model).environmentObject(nearby))
        preview.sizingOptions = []
        let problems = NSHostingController(rootView: ProblemsPanel().environment(model).environmentObject(nearby))
        problems.sizingOptions = []
        let vc = WorkspaceSplitViewController(sidebar: sidebar, editor: editor, preview: preview, problems: problems)
        model.editorColumn = vc.editorPreviewVC
        vc.editorPreviewVC.onSheetChange = { [weak model] open in model?.sheetChanged(open: open) }
        context.coordinator.sidebarHost = sidebar
        context.coordinator.sidebarInputs = .init(projectVisible: projectVisible, outlineVisible: outlineVisible,
                                                  model: ObjectIdentifier(model), nearby: ObjectIdentifier(nearby))
        vc.editorPreviewVC.onNarrowChange = { narrow in
            DispatchQueue.main.async {
                if model.narrowLayout != narrow { model.narrowLayout = narrow }
            }
        }
        return vc
    }

    /// The split tree takes what it is offered, as the editor, preview and Problems panes inside
    /// it do. Without this SwiftUI measured the split view controller's view by Auto Layout
    /// (`measureMin:max:ideal:`, the whole tree's constraints with every hosted pane in them) on
    /// each of the window's layout passes: a status-line change at every key and compile reply,
    /// 375 times and 68 ms of main thread in the real-doc gate's late phase on an M5 Pro, about
    /// ten times that on the hosted VM (#2144). The window's minimum is ContentView's frame
    /// (`DS.Layout.windowMinWidth`), above the split's own (`WorkspaceSplitViewController`).
    func sizeThatFits(_ proposal: ProposedViewSize, nsViewController: WorkspaceSplitViewController, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 400, height: proposal.height ?? 400)
    }

    func updateNSViewController(_ vc: WorkspaceSplitViewController, context: Context) {
        // Replace the sidebar's root only when what it was built from changed:
        // a new root re-evaluates the whole sidebar (Project tree, Outline),
        // and this update runs whenever ContentView's body does.
        let sidebarInputs = Coordinator.SidebarInputs(projectVisible: projectVisible, outlineVisible: outlineVisible,
                                                      model: ObjectIdentifier(model), nearby: ObjectIdentifier(nearby))
        if context.coordinator.sidebarInputs != sidebarInputs {
            context.coordinator.sidebarInputs = sidebarInputs
            context.coordinator.sidebarHost?.rootView =
                AnyView(WorkspaceSidebar(projectVisible: projectVisible, outlineVisible: outlineVisible)
                    .environment(model).environmentObject(nearby))
        }
        let sidebarCollapsed = !(projectVisible || outlineVisible)
        if vc.sidebarItem.isCollapsed != sidebarCollapsed { vc.sidebarItem.isCollapsed = sidebarCollapsed }
        vc.centerVC.setProblemsCollapsed(!problemsVisible)
        if vc.editorPreviewVC.previewShownWhileNarrow != narrowPreviewShown {
            vc.editorPreviewVC.previewShownWhileNarrow = narrowPreviewShown
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    @MainActor final class Coordinator {
        var sidebarHost: NSHostingController<AnyView>?
        struct SidebarInputs: Equatable {
            var projectVisible: Bool, outlineVisible: Bool
            var model: ObjectIdentifier, nearby: ObjectIdentifier
        }
        /// What the sidebar's current root was built from (nil: the root `make` built).
        var sidebarInputs: SidebarInputs?
    }
}
