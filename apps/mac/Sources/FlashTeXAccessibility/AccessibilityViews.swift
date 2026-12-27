import AppKit
import SwiftUI
import FlashTeXProtocol

/// Invisible, hit-test-free accessibility elements laid over one preview
/// page: a landmark per page, a group per line, one static-text element per
/// item, in the `AccessibleDocumentModel` reading order. Items with a source
/// expose a "Go to source" action that calls the same closure as a mouse
/// click. The visible rendering and mouse behavior are untouched.
///
/// The elements are `NSAccessibilityElement`s built lazily inside one
/// `NSView` the first time an assistive client asks for the page's children
/// (and rebuilt after the page changes). A SwiftUI `ForEach` of ~1000
/// per-item views cost ~200 ms of diffing on every compile result; the lazy
/// tree costs nothing per keystroke unless VoiceOver is reading the page.
public struct AccessibilityOverlay: View {
    let page: RuntimeV1.Page
    let totalPages: Int
    let scale: CGFloat
    let fontName: (Double) -> String
    let onSelect: (RuntimeV1.SourceRange?, String?) -> Void

    struct Slot: Identifiable {
        let element: AccessibleDocumentModel.Element
        let frame: CGRect
        let priority: Double
        var id: Int { element.itemIndex }
    }

    /// - Parameters:
    ///   - page: the page being drawn.
    ///   - totalPages: page count for "Page 1 of 2" (0 = unknown).
    ///   - scale: display scale (1 = 1 pt per screen point).
    ///   - fontName: PostScript name of the face the preview draws a given
    ///     point size with (default Times-Roman); used only to size AX frames.
    ///   - onSelect: the preview's click handler (source range, item text).
    public init(page: RuntimeV1.Page, totalPages: Int = 0, scale: CGFloat,
                fontName: @escaping (Double) -> String = { _ in "Times-Roman" },
                onSelect: @escaping (RuntimeV1.SourceRange?, String?) -> Void) {
        self.page = page
        self.totalPages = totalPages
        self.scale = scale
        self.fontName = fontName
        self.onSelect = onSelect
    }

    /// Reading-order lines of the page (computed on demand, not per render).
    var lines: [AccessibleDocumentModel.Line] {
        AccessibleDocumentModel.lines(of: page, documents: [:], compiledDocuments: nil)
    }

    /// Elements in reading order with their frames; higher sort priority reads first.
    var slots: [Slot] { Self.slots(page: page, scale: scale, fontName: fontName, lines: lines) }

    static func slots(page: RuntimeV1.Page, scale: CGFloat, fontName: (Double) -> String,
                      lines: [AccessibleDocumentModel.Line]) -> [Slot] {
        let ordered = lines.flatMap(\.elements)
        return ordered.enumerated().map { i, e in
            Slot(element: e, frame: frame(for: e, in: page, scale: scale, fontName: fontName),
                 priority: Double(ordered.count - i))
        }
    }

    public var body: some View {
        PageAccessibilityView(page: page, totalPages: totalPages, scale: scale, fontName: fontName, onSelect: onSelect)
            .frame(width: page.widthPt * scale, height: page.heightPt * scale, alignment: .topLeading)
            .allowsHitTesting(false)
    }

    var pageLabel: String {
        AccessibleDocumentModel.PageSummary(number: page.number, lines: lines, totalPages: totalPages).label
    }

    /// Bounding box of an element in view points: measured with the preview's
    /// face (Times-Roman unless told otherwise) or the rule rectangle.
    static func frame(for element: AccessibleDocumentModel.Element, in page: RuntimeV1.Page, scale: CGFloat,
                      fontName: (Double) -> String = { _ in "Times-Roman" }) -> CGRect {
        guard element.itemIndex < page.items.count, case .text(let item) = page.items[element.itemIndex] else { return .zero }
        if let r = RuleConvention.rect(for: item) {
            return CGRect(x: r.x * scale, y: r.y * scale, width: r.width * scale, height: max(1, r.height * scale))
        }
        let font = NSFont(name: fontName(item.fontSizePt), size: item.fontSizePt)
            ?? NSFont(name: "Times-Roman", size: item.fontSizePt) ?? NSFont.systemFont(ofSize: item.fontSizePt)
        let width = NSAttributedString(string: item.text, attributes: [.font: font]).size().width
        let top = item.baselineYPt - Double(font.ascender)
        let height = Double(font.ascender - font.descender)
        return CGRect(x: item.xPt * scale, y: top * scale, width: max(1, width * scale), height: max(1, height * scale))
    }
}

/// Hosts `PageAXView`; updates hand it the new page and drop the cached tree.
private struct PageAccessibilityView: NSViewRepresentable {
    let page: RuntimeV1.Page
    let totalPages: Int
    let scale: CGFloat
    let fontName: (Double) -> String
    let onSelect: (RuntimeV1.SourceRange?, String?) -> Void

    func makeNSView(context: Context) -> PageAXView { PageAXView() }

    func updateNSView(_ view: PageAXView, context: Context) {
        view.update(page: page, totalPages: totalPages, scale: scale, fontName: fontName, onSelect: onSelect)
    }
}

/// A page's accessibility view (v1 `PageAXView`, v2 `PageV2AXView`): what
/// the Pages rotor (FlashTeXMac/PreviewPagesRotor.swift) looks for under the
/// pane's scroll view and what a rotor result targets.
public protocol PreviewPageAXTarget: AnyObject {
    var previewPageNumber: Int? { get }
    /// False for a mounted placeholder whose content has not arrived (an
    /// elided page of a windowed v2 frame): the Pages rotor does not count it
    /// as loaded.
    var previewPageIsLoaded: Bool { get }
}

/// The object that owns the pane's Pages rotor and loads a chosen page (the
/// anchor probe, in FlashTeXMac): page views and line elements forward their
/// `accessibilityCustomRotors` and `accessibilityElement(withToken:)` to it.
public protocol PreviewPagesRotorSource: AnyObject {
    var previewPagesRotors: [NSAccessibilityCustomRotor] { get }
    func previewPageElement(forToken token: NSAccessibilityLoadingToken) -> NSAccessibilityElementProtocol?
    /// A page view (a `PreviewPageAXTarget`) joined the window with its page set.
    func previewPageDidAppear(_ view: NSView)
}

public enum PreviewPagesRotorLookup {
    /// The rotor source sharing `view`'s scroll view (the probe is a sibling
    /// background of the page column, so it is found under the document view).
    @MainActor
    public static func source(near view: NSView) -> PreviewPagesRotorSource? {
        guard let document = view.enclosingScrollView?.documentView else { return nil }
        return find(under: document)
    }

    private static func find(under view: NSView) -> PreviewPagesRotorSource? {
        if let source = view as? PreviewPagesRotorSource { return source }
        for sub in view.subviews { if let found = find(under: sub) { return found } }
        return nil
    }
}

/// What the preview's accessibility tree says about itself, shared by the
/// view, the help text and the tests.
public enum PreviewAccessibility {
    /// Subrole that puts a labelled group in VoiceOver's Landmarks rotor
    /// (the WebKit/AppKit spelling; AppKit exposes no Swift constant for it).
    public static let landmarkSubrole = NSAccessibility.Subrole(rawValue: "AXLandmarkRegion")
    public static let pageRoleDescription = "page"
    public static let lineRoleDescription = "line"
    public static let goToSourceAction = "Go to source"
    /// Help text of an item: where it is on the page.
    public static func itemHelp(_ e: AccessibleDocumentModel.Element) -> String { "Page \(e.page), line \(e.line)" }
}

/// One node of the lazy preview tree. Frames are stored in the page view's
/// (flipped) coordinates and converted to screen space through the view, so
/// VoiceOver's cursor outline lands on the drawn text, not its mirror image.
/// Public so the v2 pane (FlashTeXMac/PreviewV2Accessibility.swift) builds
/// its page tree from the same node type.
public final class PreviewAXElement: NSAccessibilityElement {
    public private(set) weak var pageView: NSView?
    /// Frame in `pageView` coordinates (top-left origin).
    public private(set) var viewFrame: CGRect = .zero

    public static func make(role: NSAccessibility.Role, label: String, viewFrame: CGRect, pageView: NSView,
                     parent: Any) -> PreviewAXElement {
        let e = PreviewAXElement()
        e.pageView = pageView
        e.viewFrame = viewFrame
        e.setAccessibilityRole(role)
        e.setAccessibilityLabel(label)
        e.setAccessibilityParent(parent)
        // Parent-space frame for clients that read the tree without a window.
        let parentOrigin = (parent as? PreviewAXElement)?.viewFrame.origin ?? .zero
        e.setAccessibilityFrameInParentSpace(viewFrame.offsetBy(dx: -parentOrigin.x, dy: -parentOrigin.y))
        return e
    }

    /// `NSAccessibilityElement` implements every `NSAccessibilityElement`
    /// protocol member through `NSAccessibility` but does not declare the
    /// protocol, so `accessibilityChildrenInNavigationOrder` (typed
    /// `[NSAccessibilityElementProtocol]`) cannot hold one without this
    /// runtime adoption. Declared once, before the first tree is built.
    public static let adoptsElementProtocol: Bool = {
        guard let proto = objc_getProtocol("NSAccessibilityElement") else { return false }
        return class_addProtocol(PreviewAXElement.self, proto) || class_conformsToProtocol(PreviewAXElement.self, proto)
    }()

    public static func navigationOrder(_ elements: [PreviewAXElement]) -> [NSAccessibilityElementProtocol] {
        guard adoptsElementProtocol else { return [] }
        return elements.compactMap { $0 as AnyObject as? NSAccessibilityElementProtocol }
    }

    /// Moves the element (a zoom changed the page's scale) without replacing
    /// it, so an assistive client's cursor on it survives; the parent-space
    /// frame follows for window-less clients.
    public func setViewFrame(_ frame: CGRect) {
        viewFrame = frame
        let parentOrigin = (accessibilityParent() as? PreviewAXElement)?.viewFrame.origin ?? .zero
        setAccessibilityFrameInParentSpace(frame.offsetBy(dx: -parentOrigin.x, dy: -parentOrigin.y))
    }

    public func setNavigationChildren(_ children: [PreviewAXElement]) {
        setAccessibilityChildren(children)
        setAccessibilityChildrenInNavigationOrder(Self.navigationOrder(children))
    }

    public override func accessibilityFrame() -> NSRect {
        guard let pageView, pageView.window != nil else { return super.accessibilityFrame() }
        return NSAccessibility.screenRect(fromView: pageView, rect: viewFrame)
    }

    /// The Pages rotor is the page view's; a line inside it offers the same.
    public override func accessibilityCustomRotors() -> [NSAccessibilityCustomRotor] {
        pageView?.accessibilityCustomRotors() ?? []
    }
}

extension PreviewAXElement: NSAccessibilityElementLoading {
    public func accessibilityElement(withToken token: NSAccessibilityLoadingToken) -> NSAccessibilityElementProtocol? {
        (pageView as? NSAccessibilityElementLoading)?.accessibilityElement(withToken: token)
    }
}

/// The page container: a landmark whose children are one group per line,
/// each holding one static-text element per item, created only when asked
/// for. Never hit-tested, never drawn.
final class PageAXView: NSView {
    private var page: RuntimeV1.Page?
    private var totalPages = 0
    private var scale: CGFloat = 1
    private var fontName: (Double) -> String = { _ in "Times-Roman" }
    private var onSelect: (RuntimeV1.SourceRange?, String?) -> Void = { _, _ in }
    private var cached: [PreviewAXElement]?
    private var cachedLabel: String?

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override var isOpaque: Bool { false }

    func update(page: RuntimeV1.Page, totalPages: Int, scale: CGFloat,
                fontName: @escaping (Double) -> String, onSelect: @escaping (RuntimeV1.SourceRange?, String?) -> Void) {
        let changed = self.page != page || self.totalPages != totalPages || self.scale != scale
        self.page = page; self.totalPages = totalPages; self.scale = scale
        self.fontName = fontName; self.onSelect = onSelect
        guard changed else { return }
        let hadTree = cached != nil
        cached = nil; cachedLabel = nil
        // Only a client that already read this page needs to hear about the change.
        if hadTree { NSAccessibility.post(element: self, notification: .layoutChanged) }
    }

    /// Whether an assistive client has asked for this page's tree since the last change.
    var hasBuiltTree: Bool { cached != nil }

    override func isAccessibilityElement() -> Bool { true }
    override func accessibilityRole() -> NSAccessibility.Role? { .group }
    override func accessibilitySubrole() -> NSAccessibility.Subrole? { PreviewAccessibility.landmarkSubrole }
    override func accessibilityRoleDescription() -> String? { PreviewAccessibility.pageRoleDescription }
    override func accessibilityLabel() -> String? {
        if let cachedLabel { return cachedLabel }
        guard let page else { return nil }
        let lines = AccessibleDocumentModel.lines(of: page, documents: [:], compiledDocuments: nil)
        let label = AccessibleDocumentModel.PageSummary(number: page.number, lines: lines, totalPages: totalPages).label
        cachedLabel = label
        return label
    }

    override func accessibilityChildren() -> [Any]? { elements() }
    override func accessibilityChildrenInNavigationOrder() -> [NSAccessibilityElementProtocol]? {
        PreviewAXElement.navigationOrder(elements())
    }
    /// The pane's Pages rotor (FlashTeXMac/PreviewPagesRotor.swift), so it is
    /// offered while VoiceOver reads any page.
    override func accessibilityCustomRotors() -> [NSAccessibilityCustomRotor] {
        PreviewPagesRotorLookup.source(near: self)?.previewPagesRotors ?? []
    }

    /// Builds the tree on first request; `AccessibilityOverlay.slots` defines
    /// the item order and frames so the two stay identical. Line frames are
    /// the union of their items' frames.
    private func elements() -> [PreviewAXElement] {
        if let cached { return cached }
        guard let page else { return [] }
        let lines = AccessibleDocumentModel.lines(of: page, documents: [:], compiledDocuments: nil)
        let slots = AccessibilityOverlay.slots(page: page, scale: scale, fontName: fontName, lines: lines)
        var slotByItem: [Int: AccessibilityOverlay.Slot] = [:]
        for s in slots { slotByItem[s.element.itemIndex] = s }
        let onSelect = self.onSelect
        let out: [PreviewAXElement] = lines.map { line in
            let frames = line.elements.compactMap { slotByItem[$0.itemIndex]?.frame }
            let union = frames.dropFirst().reduce(frames.first ?? .zero) { $0.union($1) }
            let group = PreviewAXElement.make(role: .group, label: line.label, viewFrame: union, pageView: self, parent: self)
            group.setAccessibilityRoleDescription(PreviewAccessibility.lineRoleDescription)
            let items: [PreviewAXElement] = line.elements.map { e in
                let ax = PreviewAXElement.make(role: .staticText, label: e.label,
                                               viewFrame: slotByItem[e.itemIndex]?.frame ?? .zero,
                                               pageView: self, parent: group)
                ax.setAccessibilityValue(e.value)
                ax.setAccessibilityHelp(PreviewAccessibility.itemHelp(e))
                if let source = e.source {
                    ax.setAccessibilityCustomActions([
                        NSAccessibilityCustomAction(name: PreviewAccessibility.goToSourceAction) { onSelect(source, e.text); return true },
                    ])
                }
                return ax
            }
            group.setNavigationChildren(items)
            return group
        }
        cached = out
        return out
    }
}

extension PageAXView: PreviewPageAXTarget, NSAccessibilityElementLoading {
    public var previewPageNumber: Int? { page?.number }
    public var previewPageIsLoaded: Bool { page != nil }
    public func accessibilityElement(withToken token: NSAccessibilityLoadingToken) -> NSAccessibilityElementProtocol? {
        PreviewPagesRotorLookup.source(near: self)?.previewPageElement(forToken: token)
    }
}

/// The diagnostics-list row as VoiceOver hears it: pure, so the test target
/// can check it against the keyboard navigator's announcements
/// (`EditorDiagnosticNavigation.Step`) and the editor mark's spoken form.
public struct DiagnosticRowAccessibility: Equatable {
    public var label: String
    public var value: String
    /// Set when the row has no source (nothing to act on).
    public var hint: String?
    public var actions: [String]

    public static let noSourceHint = "No source mapping; listed only."
    public static let goToSourceAction = PreviewAccessibility.goToSourceAction
    /// Spoken in place of "Error"/"Warning" for a FlashTeX gap.
    public static let gapWord = "Not implemented"

    /// A grouped row (identical diagnostics folded into one row by the
    /// shell's `EditorDiagnostics.groups`): how many places share the
    /// message, which occurrence the row currently stands on (zero-based,
    /// document order) and where that occurrence is ("main.tex line 41",
    /// "main.tex bytes 10 to 20" or "no source"). Spoken as
    /// "12 places, 3 of 12, main.tex line 41" after the message.
    public struct GroupInfo: Equatable {
        public var count: Int
        public var occurrence: Int
        public var location: String

        public init(count: Int, occurrence: Int, location: String) {
            self.count = count; self.occurrence = occurrence; self.location = location
        }

        /// "12 places, 3 of 12, main.tex line 41"; nil for a single place.
        public var spoken: String? {
            guard count > 1 else { return nil }
            return "\(count) places, \(occurrence + 1) of \(count), \(location)"
        }
    }

    /// - Parameters:
    ///   - status: the result's status; a `recovered` result reads
    ///     "no provisional rendering" for a diagnostic without a recovery
    ///     note, exactly as the visible row and the keyboard navigator do.
    ///   - explanation: the offline explanation line the visible row shows
    ///     under the recovery line (`EditorDiagnosticNavigation.Item.explanation`), if any.
    ///   - group: for a grouped row, the group count, the occurrence the
    ///     row stands on and its location; the label then ends with
    ///     ", 12 places, 3 of 12, main.tex line 41" (nil or count 1: unchanged).
    ///   - location: where a single-place row's diagnostic is ("main.tex
    ///     line 41"), spoken after the message so the line is never only in
    ///     the dimmed trailing text; ignored when `group` speaks its own.
    ///   - gap: a FlashTeX gap (not implemented yet), which the visible row
    ///     shows only as a grey puzzle piece: spoken as "Not implemented"
    ///     in place of the severity word.
    public init(_ diagnostic: RuntimeV1.Diagnostic, index: Int, total: Int, status: RuntimeV1.Status,
                explanation: String? = nil, group: GroupInfo? = nil, location: String? = nil, gap: Bool = false) {
        let element = AccessibleDocumentModel.DiagnosticElement(
            index: index, severity: diagnostic.severity, message: diagnostic.message,
            recovery: diagnostic.recovery, source: diagnostic.source, utf16Range: nil, textKnown: false, lines: [])
        let word = gap ? Self.gapWord : element.severityWord
        let place = group?.spoken ?? location
        label = "Diagnostic \(index + 1) of \(total): \(word): \(diagnostic.message)" + (place.map { ", " + $0 } ?? "")
        var parts: [String] = []
        if let line = Self.recoveryLine(recovery: diagnostic.recovery, status: status) { parts.append(line) }
        if let explanation, !explanation.isEmpty { parts.append(explanation) }
        if let s = diagnostic.source { parts.append("\(s.path) bytes \(s.startByte) to \(s.endByte)") }
        value = parts.joined(separator: "; ")
        hint = diagnostic.source == nil ? Self.noSourceHint : nil
        actions = diagnostic.source == nil ? [] : [Self.goToSourceAction]
    }

    /// Same rule as the shell's `EditorDiagnostics.recoveryLine`: the
    /// worker's note, else "no provisional rendering" only for a `recovered`
    /// result (an `ok`/`failed` result without a note says nothing).
    public static func recoveryLine(recovery: String?, status: RuntimeV1.Status) -> String? {
        if let recovery { return "recovery: " + recovery }
        return status == .recovered ? "no provisional rendering" : nil
    }
}

public extension View {
    /// Makes a diagnostics-list row one element: "Diagnostic 1 of 2: Error:
    /// message" with the recovery line, the explanation line and source
    /// bytes as the value and a "Go to source" action when the diagnostic
    /// has a source. The visible row is unchanged.
    ///
    /// `group` (a grouped row) appends "12 places, 3 of 12, main.tex line 41"
    /// to the label; `goToSource` should then jump to that occurrence.
    func accessibleDiagnostic(_ diagnostic: RuntimeV1.Diagnostic, index: Int, total: Int,
                              status: RuntimeV1.Status, explanation: String? = nil,
                              group: DiagnosticRowAccessibility.GroupInfo? = nil,
                              goToSource: @escaping () -> Void) -> some View {
        accessibleDiagnostic(DiagnosticRowAccessibility(diagnostic, index: index, total: total, status: status,
                                                        explanation: explanation, group: group),
                             goToSource: goToSource)
    }

    /// The same, from a row the caller already built (the shell adds the
    /// spoken location and the gap wording). A row with a source has "Go to
    /// source" both as its default action (VO-Space) and as a named action.
    func accessibleDiagnostic(_ row: DiagnosticRowAccessibility, goToSource: @escaping () -> Void) -> some View {
        let base = accessibilityElement(children: .ignore)
            .accessibilityLabel(row.label)
            .accessibilityValue(row.value)
        return Group {
            if let hint = row.hint {
                base.accessibilityHint(hint)
            } else {
                base.accessibilityAction(.default, goToSource)
                    .accessibilityAction(named: DiagnosticRowAccessibility.goToSourceAction, goToSource)
            }
        }
    }

    /// Older call shape (no status): reads as a `recovered` result, so a
    /// diagnostic without a note says "no provisional rendering".
    func accessibleDiagnostic(_ diagnostic: RuntimeV1.Diagnostic, index: Int, total: Int,
                              goToSource: @escaping () -> Void) -> some View {
        accessibleDiagnostic(diagnostic, index: index, total: total, status: .recovered, goToSource: goToSource)
    }

    /// Labels the capture bar as a group whose value reads the pinned
    /// insertion point and queued proposals; its buttons stay reachable.
    func accessibleCaptureBar(anchor: String?, proposals: Int) -> some View {
        accessibilityElement(children: .contain)
            .accessibilityLabel("Capture bar")
            .accessibilityValue((anchor.map { "Insertion point pinned: \($0)" } ?? "No insertion point pinned")
                                + "; \(proposals) proposal\(proposals == 1 ? "" : "s") to review")
    }
}

/// The "Accessibility Help" window: every keyboard shortcut, by menu, from
/// the app's command table (the test target checks the table against the
/// menus' own wiring, so a shortcut cannot go missing or stale here), then
/// how VoiceOver reads each part of the window. `FlashTeXMacApp` presents it
/// from Help > FlashTeX Accessibility Help as
/// `Window("Accessibility Help", id: AccessibilityHelpView.windowID)`.
public struct AccessibilityHelpView: View {
    public static let windowID = "a11y-help"
    public static let windowTitle = "Accessibility Help"
    public static let menuItem = "FlashTeX Accessibility Help"

    /// How VoiceOver reads each part of the window: its name, then what to expect there.
    public static let voiceOverNotes: [String] = [
        "Tool rail: buttons on the left edge that show or hide Project, Outline and Problems. Each says whether it is on.",
        "Sidebar: the project's files and, when shown, the outline of the open file. Activate a row to open the file or go to that place.",
        "Tabs: the “Open documents” group. The open tab is the selected one.",
        "Editor: moving the caret says its line and column. ⌘⇧] and ⌘⇧[ go to the next and previous problem and read it.",
        "Completion popup: press Esc or ⌃Space to open the “\(CompletionAccessibility.listLabel)” list. ↑ and ↓ choose, Return inserts, Esc closes. You can keep typing while it is open.",
        "Preview: the “PDF preview” group. Page Down / Page Up move one page and say its number. The Pages rotor lists every page. On a line, “\(PreviewAccessibility.goToSourceAction)” finds it in the editor.",
        "Problems: each row says whether it is an error or a warning, the message, and the file and line. Activate a row to go there. A row with no place in your files says “\(DiagnosticRowAccessibility.noSourceHint)”",
        "Command palette (⌘⇧P): type part of a command's name. ↑ and ↓ choose, Return runs it, Esc closes.",
        "Capture bar: where the next capture from your iPad or iPhone goes, and how many are waiting for you to look at.",
        "Settings (⌘,): a search field and a list of panes on the left, with the selected pane on the right, named for its contents (“Editor settings”, “Compile settings”). Choosing a search result opens its pane. Every switch reads its name and whether it is on.",
        "Nearby Companion (⌘⇧N): Return shows a pairing code and Esc cancels it. The code is read digit by digit, and each step of pairing is announced.",
    ]

    /// A command and the keys that run it.
    public struct Shortcut: Equatable, Identifiable {
        public var command: AccessibilityCommand
        public var title: String
        public var keys: [String]
        public var id: String { command.rawValue }
    }

    @State private var search = ""

    /// The grey of the keys and captions: this module does not see the app's colours.
    private let captionColor: Color

    public init(captionColor: Color = .secondary) { self.captionColor = captionColor }

    /// Menus in the order the menu bar shows them.
    static var menus: [(menu: String, entries: [AccessibilityCommand.Entry])] {
        var order: [String] = []
        var byMenu: [String: [AccessibilityCommand.Entry]] = [:]
        for e in AccessibilityCommand.entries {
            if byMenu[e.menu] == nil { order.append(e.menu) }
            byMenu[e.menu, default: []].append(e)
        }
        return order.map { ($0, byMenu[$0] ?? []) }
    }

    /// The commands with a key, by menu: a command reached only through its
    /// menu or a click is no keyboard shortcut. `search` matches a command's
    /// name, its menu or its keys.
    static func shortcuts(matching search: String = "") -> [(menu: String, shortcuts: [Shortcut])] {
        let term = search.trimmingCharacters(in: .whitespaces)
        var out: [(menu: String, shortcuts: [Shortcut])] = []
        for group in menus {
            let menu = group.menu == "File / toolbar" ? "File" : group.menu
            let found = group.entries.compactMap { e -> Shortcut? in
                let keys = e.shortcuts.filter { !$0.contains(" > ") && !$0.hasPrefix("Click") }
                guard !keys.isEmpty else { return nil }
                guard term.isEmpty || ([e.title, menu] + keys).contains(where: { $0.localizedCaseInsensitiveContains(term) }) else { return nil }
                return Shortcut(command: e.command, title: e.title, keys: keys)
            }
            guard !found.isEmpty else { continue }
            if let i = out.firstIndex(where: { $0.menu == menu }) { out[i].shortcuts += found } else { out.append((menu, found)) }
        }
        return out
    }

    public var body: some View {
        let groups = Self.shortcuts(matching: search)
        VStack(spacing: 0) {
            TextField("Search shortcuts", text: $search)
                .textFieldStyle(.roundedBorder)
                .padding(12)
            Divider()
            List {
                ForEach(groups, id: \.menu) { group in
                    Section(group.menu) {
                        ForEach(group.shortcuts) { s in
                            HStack(alignment: .firstTextBaseline) {
                                Text(s.title)
                                Spacer(minLength: 16)
                                Text(s.keys.joined(separator: " or ")).foregroundStyle(captionColor)
                            }
                            .accessibilityElement(children: .combine)
                        }
                    }
                }
                if groups.isEmpty {
                    Text("No shortcut matches “\(search)”.").foregroundStyle(captionColor)
                }
                if search.isEmpty {
                    Section("Using VoiceOver") {
                        ForEach(Self.voiceOverNotes, id: \.self) { Text($0).fixedSize(horizontal: false, vertical: true) }
                    }
                }
            }
            .accessibilityLabel("Keyboard shortcuts")
        }
        .frame(minWidth: 420, idealWidth: 480, minHeight: 400, idealHeight: 640)
    }
}
