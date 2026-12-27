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

    /// The user is dragging a divider (AppKit tracks the drag inside `mouseDown`).
    private(set) var isDragging = false
    /// A drag ended with the divider somewhere else.
    var onDragEnd: (() -> Void)?

    override func mouseDown(with event: NSEvent) {
        let before = arrangedSubviews.first?.frame.size
        isDragging = true
        super.mouseDown(with: event)
        isDragging = false
        if arrangedSubviews.first?.frame.size != before { onDragEnd?() }
    }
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

    /// The user is dragging this split's divider: it goes where they put it.
    var isDragging: Bool { (splitView as? ThinSplitView)?.isDragging ?? false }

    /// The frames an earlier launch saved for this split, one string per
    /// pane ("x, y, width, height, …"); nil when none are restored.
    var savedFrames: [[Double]]? {
        guard let name = splitView.autosaveName,
              let frames = UserDefaults.standard.stringArray(forKey: "NSSplitView Subview Frames \(name)") else { return nil }
        return frames.map { $0.split(separator: ",").compactMap { Double($0.trimmingCharacters(in: .whitespaces)) } }
    }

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

    /// The two columns share the width evenly until the user drags the
    /// divider between them; from then on it stays where they put it (saved
    /// with the split's frames).
    private lazy var even: Bool = {
        guard let saved = savedFrames, saved.count == 2, saved[1].count > 2 else { return true }
        return saved[1][2] <= DS.Layout.previewMinWidth + 1 // the width it always opened at, not one the user chose
    }()
    private var evenWidth: CGFloat = 0

    override func viewDidLayout() {
        super.viewDidLayout()
        splitEvenly()
    }

    /// Only when the width to share changed: a keystroke's layout pass sets nothing.
    private func splitEvenly() {
        let width = view.bounds.width
        guard even, !isDragging, width != evenWidth, !editorItem.isCollapsed, !previewItem.isCollapsed,
              width >= WorkspaceSplitViewController.twoColumns else { return }
        evenWidth = width
        let editor = min(max((width / 2).rounded(), DS.Layout.editorMinWidth), width - DS.Layout.previewMinWidth - splitView.dividerThickness)
        splitView.setPosition(editor, ofDividerAt: 0)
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
        (splitView as? ThinSplitView)?.onDragEnd = { [weak self] in self?.even = false }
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
        if previewItem.isCollapsed != collapsePreview {
            previewItem.isCollapsed = collapsePreview
            evenWidth = 0 // both columns again: shared evenly on the next pass
        }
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
        (splitView as? ThinSplitView)?.onDragEnd = { [weak self] in self?.fitsContent = false }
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
        placed = false // sized to its rows as it opens
        if !collapsed {
            heightCap?.isActive = true
            place() // opening it again runs no `viewDidLayout`
        }
    }

    /// The height the panel's rows want now; asked only when it opens.
    var contentHeight: () -> CGFloat = { DS.Layout.problemsIdealHeight }

    /// A panel that opens is as tall as its rows need, between its minimum
    /// and `problemsIdealHeight`, until the user drags it to a height of
    /// their own (the divider position must be set after layout has a
    /// height, and on a vertical stack it needs setting twice, see CodeEdit).
    private lazy var fitsContent: Bool = {
        guard let saved = savedFrames, saved.count == 2, saved[1].count > 3 else { return true }
        return abs(saved[1][3] - DS.Layout.problemsIdealHeight) <= 1 // the height it always opened at
    }()
    private var placed = false
    override func viewDidLayout() {
        super.viewDidLayout()
        place()
    }

    private func place() {
        guard !placed, view.bounds.height > 0, !problemsItem.isCollapsed else { return }
        placed = true
        guard fitsContent else { return }
        let height = min(max(contentHeight(), DS.Layout.problemsMinHeight), DS.Layout.problemsIdealHeight)
        let position = max(0, view.bounds.height - height - splitView.dividerThickness)
        splitView.setPosition(position, ofDividerAt: 0)
        splitView.setPosition(position, ofDividerAt: 0)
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
        (splitView as? ThinSplitView)?.onDragEnd = { [weak self] in self?.dividerDragged() }
    }

    /// The least width the editor and the preview share side by side.
    static let twoColumns = DS.Layout.editorMinWidth + DS.Layout.previewMinWidth + DS.Layout.resizeHandleHeight

    /// The Project tree or the outline is switched on (the rail).
    var sidebarWanted = true { didSet { if sidebarWanted != oldValue { arrange() } } }
    /// The user asked for the sidebar in a window too narrow for it and both
    /// columns: it shows, and the preview goes behind its toggle.
    var sidebarForced = false { didSet { if sidebarForced != oldValue { arrange() } } }
    /// View > Toggle Preview: off, the editor has the preview's width.
    var previewWanted = true { didSet { if previewWanted != oldValue { arrange() } } }
    /// The sidebar gave its width to the preview, or has it back.
    var onSidebarYield: ((Bool) -> Void)?
    private var sidebarYields = false
    /// The window has room for the sidebar again beside both columns.
    var onSidebarFits: (() -> Void)?
    /// The width the user dragged the sidebar to; nil: VS Code's default,
    /// `min(240, windowWidth / 4)`. It has it whenever the window has room.
    private lazy var sidebarWidth: CGFloat? = savedFrames?.first.flatMap { $0.count > 2 && $0[2] > 0 ? CGFloat($0[2]) : nil }
    /// The last width asked for, and in which window: asked once, so a width
    /// the columns' minimums refuse is not asked for on every layout pass.
    private var asked: (width: CGFloat, window: CGFloat)?
    private var arranging = false

    override func viewDidLayout() {
        super.viewDidLayout()
        arrange()
    }

    /// A column collapsed or expanded. Hiding the sidebar changes no frame
    /// of this view and runs no `viewDidLayout` (showing it does), so the
    /// columns are also arranged here: before, the editor kept the whole
    /// width after the sidebar was hidden, the preview only behind its
    /// toggle until a relaunch (#2580).
    override func splitViewDidResizeSubviews(_ notification: Notification) {
        super.splitViewDidResizeSubviews(notification)
        arrange()
    }

    /// Who gets the width, narrowest window last (design-principles §4): the
    /// sidebar shrinks to its minimum, then hides, and only then does the
    /// preview go behind its toggle. Sets nothing when nothing changed.
    func arrange() {
        let width = view.bounds.width
        guard width > 0, !arranging, !isDragging else { return }
        arranging = true
        defer { arranging = false }
        let divider = splitView.dividerThickness
        let columns = previewWanted ? Self.twoColumns : DS.Layout.editorMinWidth
        let room = width - columns - divider // what editor and preview leave
        let yields = sidebarWanted && !sidebarForced && room < DS.Layout.sidebarMinWidth
        let hidden = !sidebarWanted || yields
        let sidebar = sidebarItem.viewController.view
        if sidebarItem.isCollapsed != hidden {
            if hidden, let responder = view.window?.firstResponder as? NSView, responder.isDescendant(of: sidebar) { editorPreviewVC.focusEditor() }
            sidebarItem.isCollapsed = hidden
            asked = nil
        }
        let wanted = max(DS.Layout.sidebarMinWidth, min(sidebarWidth ?? min(DS.Layout.sidebarDefaultWidth, width / 4), room))
        editorPreviewVC.setNarrow(!previewWanted || width - (hidden ? 0 : wanted + divider) < columns)
        if !hidden, abs(sidebar.frame.width - wanted) > 0.5, asked?.width != wanted || asked?.window != width {
            asked = (wanted, width)
            splitView.setPosition(wanted, ofDividerAt: 0)
        }
        if sidebarForced, room >= DS.Layout.sidebarMinWidth { onSidebarFits?() }
        if yields != sidebarYields { sidebarYields = yields; onSidebarYield?(yields) }
    }

    private func dividerDragged() {
        if !sidebarItem.isCollapsed { sidebarWidth = sidebarItem.viewController.view.frame.width }
        asked = nil
        arrange()
    }
}

// MARK: - showing and hiding the panels

/// The sidebar's two sections, by the setting that says whether a new window
/// shows each: as the window last toggled had it.
enum SidebarSection: String {
    case project = "FlashTeX.workspace.projectVisible"
    case outline = "FlashTeX.workspace.outlineVisible"
    var shownInNewWindow: Bool { UserDefaults.standard.object(forKey: rawValue) as? Bool ?? (self == .project) }
}

extension ShellModel {
    /// The rail's Project and Outline buttons, and View > Toggle Project and
    /// Toggle Outline. A section the narrow window hid shows.
    func toggleSidebar(_ section: SidebarSection) {
        let flag: ReferenceWritableKeyPath<ShellModel, Bool> = section == .project ? \.projectVisible : \.outlineVisible
        let show = !self[keyPath: flag] || sidebarYielded
        self[keyPath: flag] = show
        UserDefaults.standard.set(show, forKey: section.rawValue)
        sidebarForced = show && (sidebarYielded || sidebarForced)
    }

    /// View > Toggle Preview. In a window too narrow for both columns it
    /// changes places with the editor.
    func togglePreview() {
        if previewHidden { previewHidden = false }
        else if narrowLayout { narrowPreviewShown.toggle() }
        else { previewHidden = true }
    }

    /// Shows the preview if it is hidden, however it was hidden.
    func showPreview() {
        if previewHidden { previewHidden = false }
        else if narrowLayout, !narrowPreviewShown { narrowPreviewShown = true }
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
    var previewHidden: Bool
    var sidebarForced: Bool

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
        vc.onSidebarYield = { yields in
            DispatchQueue.main.async {
                if model.sidebarYielded != yields { model.sidebarYielded = yields }
            }
        }
        vc.onSidebarFits = {
            DispatchQueue.main.async {
                if model.sidebarForced { model.sidebarForced = false }
            }
        }
        vc.centerVC.contentHeight = { DS.Row.toolWindowHeader + CGFloat(model.problems.groups.count) * DS.Row.problem }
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
        vc.previewWanted = !previewHidden
        vc.sidebarForced = sidebarForced
        vc.sidebarWanted = projectVisible || outlineVisible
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
