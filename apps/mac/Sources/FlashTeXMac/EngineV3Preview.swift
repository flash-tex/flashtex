import AppKit
import IOSurface
import QuartzCore
import SwiftUI
import FlashTeXAccessibility
import FlashTeXDisplayListV3
import FlashTeXPreviewV3

// The engine-v3 preview pane (flag-gated; EngineV3Host.swift). Pages are
// laid out at the fit-to-width scale times the preview zoom (pinch: a Core
// Animation transform until the gesture ends, EngineV3Tiles.swift) in a
// scroll view; only pages near the visible area hold a bitmap. Above about
// 3 px/pt a page shows 512 px tiles of its visible area over a 2 px/pt
// backdrop instead of one bitmap (EngineV3PageTiles). Every bitmap and tile
// is rasterised off the main thread by `DL3Renderer` (the same routine the zero-tolerance parity test checks
// against Core Graphics' rendering of the engine's PDF); the main thread
// only installs `layer.contents` in an explicit Core Animation transaction.

struct PreviewV3Pane: View {
    @Environment(ShellModel.self) var model

    /// The ground around the pages: the dark preview's under the dark
    /// toggle, as on the v2 pane (gap C10).
    static func ground(dark: Bool) -> Color { dark ? DS.Preview.darkGround : DS.Colors.surfaceGround }

    var body: some View {
        let _ = ViewBodyProbe.note("PreviewV3Pane") // KeystrokeInvalidationTests
        // Two children that each read their own state: a compile changes the
        // status line (and the stale count) on every keystroke, which must not
        // re-run the scroll view's update, and a caret-follow request or a
        // zoom must not re-evaluate the notice (P5-KEYSTROKE-MAIN).
        ZStack(alignment: .bottomLeading) {
            PreviewV3Scroll()
            PreviewBlankState()
            PreviewV3Notice()
        }
        .onAppear { model.engineV3.start(model: model) }
    }
}

/// The pages (PreviewV3Pane).
struct PreviewV3Scroll: View {
    @Environment(ShellModel.self) var model

    var body: some View {
        let _ = ViewBodyProbe.note("PreviewV3Scroll") // KeystrokeInvalidationTests
        EngineV3ScrollView(session: model.engineV3, zoom: model.previewZoom, follow: model.caretFollow.request, dark: model.darkPreview)
            .background(PreviewV3Pane.ground(dark: model.darkPreview)) // the dark preview's ground under the toggle (gap C10)
    }
}

/// What the pane says instead of pages when there are none to show: the
/// first compile failed, or the engine is not running. Never a blank pane.
struct PreviewBlankState: View {
    @Environment(ShellModel.self) var model
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.openURL) private var openURL

    enum Reason: Equatable {
        /// The app lacks its engine: only a fresh copy helps, not another try.
        case engineMissing
        case engineStopped(String)
        /// `place`: where its error is ("Line 12"); nil when TeX named none.
        case failed(file: String, error: String?, place: String?)
    }

    static func reason(phase: EngineV3Session.Phase, summary: CompileSummary) -> Reason? {
        guard !summary.hasPages else { return nil }
        if case .failed(let why) = phase { return why == EngineV3Session.missingHostMessage ? .engineMissing : .engineStopped(why) }
        guard summary.state == .failed else { return nil }
        let place = summary.mainError.flatMap { error in
            error.path.map { path in
                let file = (path as NSString).lastPathComponent == summary.mainFile ? nil : path
                let line = error.line.map { "Line \($0)" }
                return [file, line].compactMap { $0 }.joined(separator: ", ")
            }
        }
        return .failed(file: summary.mainFile, error: summary.mainError?.message, place: place.map { $0.isEmpty ? summary.mainFile : $0 })
    }

    var body: some View {
        // Pages on screen: nothing else is read, so nothing else redraws this.
        if DesignMock.on {
            if model.engineV3.pageCount == 0 {
                let reason = Self.reason(phase: model.engineV3.phase, summary: model.compileSummary)
                PreviewSheet(dark: model.darkPreview) { if let reason { sheetMessage(reason) } }
                    .background(PreviewV3Pane.ground(dark: model.darkPreview))
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier("preview.blank")
            }
        } else if !model.chrome.hasResult, let reason = Self.reason(phase: model.engineV3.phase, summary: model.compileSummary) {
            message(reason)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .environment(\.colorScheme, model.darkPreview ? .dark : colorScheme) // readable on the dark preview's ground
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("preview.blank")
        }
    }

    /// MOCK-UP (DesignMock.swift): the same three messages, written on the sheet.
    @ViewBuilder private func sheetMessage(_ reason: Reason) -> some View {
        switch reason {
        case .engineMissing:
            PreviewSheetMessage(title: "FlashTeX can\u{2019}t typeset here", detail: EngineV3Session.missingHostMessage) {
                Button("Download FlashTeX") { openURL(UpdateFeed.latestReleasePage) }.ideDefault()
            }
        case .engineStopped(let why):
            PreviewSheetMessage(title: "The typesetting engine stopped", detail: why) {
                Button("Try Again") { model.compileCommand() }.ideDefault()
            }
        case .failed(let file, let error, let place):
            PreviewSheetMessage(title: "\(file) has no pages yet",
                                detail: error ?? "TeX stopped without naming a problem. Its log may say why.") {
                if let place { Button("Go to \(place)") { model.goToMainError() }.ideDefault() }
                Button("Open TeX Log") { model.engineV3.showTeXLog() }.ideSecondary()
            }
        }
    }

    @ViewBuilder private func message(_ reason: Reason) -> some View {
        switch reason {
        case .engineMissing:
            ContentUnavailableView {
                Label("The preview isn\u{2019}t running", systemImage: "exclamationmark.triangle")
            } description: {
                Text(EngineV3Session.missingHostMessage)
            } actions: {
                Button("Download FlashTeX") { openURL(UpdateFeed.latestReleasePage) }.ideDefault()
            }
        case .engineStopped(let why):
            ContentUnavailableView {
                Label("The preview isn\u{2019}t running", systemImage: "exclamationmark.triangle")
            } description: {
                Text(why).textSelection(.enabled)
            } actions: {
                Button("Try Again") { model.compileCommand() }.ideSecondary()
            }
        case .failed(let file, let error, let place):
            ContentUnavailableView {
                Label("Couldn\u{2019}t typeset \(file)", systemImage: "xmark.octagon")
            } description: {
                Text(error ?? "TeX stopped without naming a problem. Its log may say why.").textSelection(.enabled)
            } actions: {
                if let place {
                    Button("Go to \(place)") { model.goToMainError() }.ideDefault()
                } else {
                    Button("Open TeX Log") { model.engineV3.showTeXLog() }.ideSecondary()
                }
            }
        }
    }
}

/// A compile that ended without a result (Stop Compile, the stall bound, the
/// host refusing it), which no Problems row says; nil otherwise.
enum PreviewCompileEnd {
    @MainActor static func text(_ session: EngineV3Session) -> String? {
        guard !session.compiling else { return nil }
        let note = session.statusNote
        if note == EngineV3Session.userStoppedNote { return "The compile was stopped. Press \u{2318}B to compile again." }
        if note.hasPrefix("stopped · ") { return EngineV3DiagPresent.plainQuotes(session.firstError ?? note) }
        guard note.hasPrefix("error: ") else { return nil } // "error: <code> <message>"
        let message = note.split(separator: " ", maxSplits: 2).dropFirst(2).first ?? ""
        return "The compile did not start" + (message.isEmpty ? "." : ": \(message)")
    }
}

/// The box over the pages' corner, only while there is something to do or
/// wait for: trust, the engine starting, a long compile and its Stop, a
/// stopped engine. How the compile went is the Problems panel's.
private struct PreviewV3Notice: View {
    @Environment(ShellModel.self) var model

    /// The engine's phase as the box shows it; nil: nothing to say.
    private enum Wait: Equatable { case starting(Date), long, stopped(String), ended(String) }

    private func wait(_ session: EngineV3Session) -> Wait? {
        switch session.phase {
        case .idle: return nil
        case .starting(let since): return .starting(since)
        case .ready:
            if session.compileRunningLong { return .long }
            return PreviewCompileEnd.text(session).map(Wait.ended)
        case .failed(let why): return model.chrome.hasResult ? .stopped(why) : nil // with no pages, PreviewBlankState says it
        }
    }

    /// Owner decision 9A: a downloaded project runs no shell commands until
    /// trusted. `others`: the downloaded files of its folder that it can read,
    /// which trusting it covers too.
    private static func trustText(others: Int) -> String {
        "This project came from another computer. Until you trust it, it can\u{2019}t run other programs or read your files outside its folder."
            + (others > 0 ? " Trusting it also covers \(others) other downloaded file\(others == 1 ? "" : "s") in that folder." : "")
    }

    /// MOCK-UP (DesignMock.swift): the same states as one line on the top edge,
    /// plus the one the box never showed: pages older than the text.
    @ViewBuilder private func strip(_ session: EngineV3Session, _ wait: Wait?) -> some View {
        let summary = model.compileSummary
        switch wait {
        case .starting(let since):
            TimelineView(.periodic(from: since, by: 1)) { ctx in
                let seconds = Int(ctx.date.timeIntervalSince(since))
                PreviewStateStrip(tone: .waiting, text: "Starting the engine", detail: (session.bundleProgressNote ?? session.environmentNote) + (seconds < 5 ? "" : " \u{00B7} \(seconds) s"))
            }
        case .long:
            PreviewStateStrip(tone: .waiting, text: "Typesetting\u{2026}", detail: nil, action: ("Stop", { session.stopCompile() }))
        case .stopped(let why):
            PreviewStateStrip(tone: .stopped, text: "The engine stopped. These pages are the last it made.", detail: why, action: ("Try Again", { model.compileCommand() }))
        case .ended(let note):
            PreviewStateStrip(tone: .behind, text: note, detail: nil, action: ("Compile", { model.compileCommand() }))
        case nil:
            if summary.state == .failed, summary.hasPages {
                let place = summary.mainError.flatMap { e in e.line.map { "line \($0)" } }
                PreviewStateStrip(tone: .behind, text: "These pages are from before an error" + (place.map { " on \($0)" } ?? ""),
                                  detail: summary.mainError?.message, action: ("Go to Error", { model.goToMainError() }))
            }
        }
    }

    var body: some View {
        let session = model.engineV3
        let wait = wait(session)
        if DesignMock.on {
            strip(session, wait)
        } else if !session.projectTrusted || wait != nil || model.previewDebugStatus {
            VStack(alignment: .leading, spacing: DS.Space.xs) {
                if !session.projectTrusted {
                    HStack(spacing: DS.Space.m) {
                        Image(systemName: "exclamationmark.shield")
                        Text(Self.trustText(others: session.trustOtherCount))
                            .fixedSize(horizontal: false, vertical: true)
                        Button("Trust This Project") { session.trustProject() }
                            .accessibilityIdentifier("engine-v3.trust")
                    }
                }
                switch wait {
                case .starting(let since):
                    HStack(spacing: DS.Space.s) {
                        ProgressView().controlSize(.small)
                        TimelineView(.periodic(from: since, by: 0.5)) { ctx in
                            let seconds = Int(ctx.date.timeIntervalSince(since))
                            Text((session.bundleProgressNote ?? session.environmentNote) + (seconds < 5 ? "" : " \(seconds) s"))
                        }
                    }
                case .long:
                    // A compile that runs long can always be ended (gap A15).
                    HStack(spacing: DS.Space.s) {
                        ProgressView().controlSize(.small)
                        Text("Compiling\u{2026}")
                        Button("Stop Compile") { session.stopCompile() }
                            .accessibilityIdentifier("engine-v3.stop-compile")
                    }
                case .stopped(let why):
                    HStack(spacing: DS.Space.m) {
                        Text(why).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                        Button("Try Again") { model.compileCommand() }
                    }
                case .ended(let note):
                    Text(note).fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
                case nil:
                    EmptyView()
                }
                if model.previewDebugStatus {
                    // The v2 pane's debug strip, as v3 has it (gap C25): host,
                    // compiles, pages, latency and the environment note.
                    if !session.statusNote.isEmpty { Text("\(session.mainFile) · \(session.statusNote)") }
                    Text(session.debugLine)
                        .foregroundStyle(DS.Colors.textSecondary).lineLimit(2).textSelection(.enabled)
                        .accessibilityIdentifier("engine-v3.debug-status")
                }
            }
            .font(DS.Fonts.secondary)
            .controlSize(.small)
            .padding(DS.Space.m)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: DS.Radius.panel))
            .padding(DS.Space.m)
            .accessibilityElement(children: .contain)
        }
    }
}

struct EngineV3ScrollView: NSViewRepresentable {
    let session: EngineV3Session
    /// `ShellModel.previewZoom`: multiplies the fit-to-width scale.
    var zoom: CGFloat = 1
    /// The caret follower's latest request (CaretFollow.swift); acted on once per token.
    var follow: CaretFollowController.Request?
    /// The preview's dark toggle (title bar moon; default from the appearance setting).
    var dark = false

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = EngineV3ScrollContainer()
        scroll.hasVerticalScroller = true
        scroll.hasHorizontalScroller = true // pages wider than the pane when zoomed in
        scroll.drawsBackground = false
        scroll.autohidesScrollers = true
        scroll.wantsLayer = true
        let pages = EngineV3PagesView(session: session)
        pages.zoom = zoom
        scroll.pages = pages
        scroll.documentView = pages
        scroll.contentView.postsBoundsChangedNotifications = true
        scroll.contentView.postsFrameChangedNotifications = true
        NotificationCenter.default.addObserver(pages, selector: #selector(EngineV3PagesView.scrolled),
                                               name: NSView.boundsDidChangeNotification, object: scroll.contentView)
        // A window or split resize that is not a live resize (restored
        // frames, the window-frame automation, a sidebar toggle) re-lays out too.
        NotificationCenter.default.addObserver(pages, selector: #selector(EngineV3PagesView.resized),
                                               name: NSView.frameDidChangeNotification, object: scroll.contentView)
        // A scroll by hand stops following until the next edit (CaretFollow.swift).
        NotificationCenter.default.addObserver(pages, selector: #selector(EngineV3PagesView.userScrolled),
                                               name: NSScrollView.willStartLiveScrollNotification, object: scroll)
        // Settings ▸ "Highlight the caret's line in the preview" (EngineV3CaretMark.swift).
        NotificationCenter.default.addObserver(pages, selector: #selector(EngineV3PagesView.caretHighlightPreferenceChanged),
                                               name: EngineV3CaretMark.preferenceChanged, object: nil)
        session.view = pages
        session.scheduleCaretMark() // the caret on the page (EngineV3CaretMark.swift): not a SwiftUI input
        return scroll
    }

    /// The pane takes what it is offered: no Auto Layout measuring of the
    /// scroll view on SwiftUI's layout passes (#1228's page-entry hitches).
    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSScrollView, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 400, height: proposal.height ?? 400)
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        let probe = MainThreadProbe.begin()
        defer { MainThreadProbe.end("v3.updateNSView", probe) }
        let revision = session.layoutRevision // observed: page count/sizes changed
        let pages = scroll.documentView as? EngineV3PagesView
        pages?.setAppearance(dark ? .dark : .light)
        // Only when the layout inputs changed: a SwiftUI update for anything
        // else (the HUD, the status chip) costs no layout pass.
        pages?.update(revision: revision, zoom: zoom)
        if let follow { pages?.follow(follow) }
    }
}

/// Where a page's bitmap goes, usable from any thread: the page view's
/// hosting layer (AppKit never draws into it) and the newest install's
/// ticket. The socket's reader thread and the raster queue install here
/// directly, in their own Core Animation transactions, so a page reaches the
/// screen without waiting for the main thread (measured 1–3 ms p50, more
/// while the editor works through a keystroke).
final class EngineV3LayerTarget: @unchecked Sendable {
    let layer: CALayer
    private let lock = NSLock()
    private var installed: UInt64 = 0
    /// A compile's raster was installed: a stored (instant reopen) bitmap
    /// never goes over it, whatever its ticket.
    private var hasReal = false
    private static let ticketLock = NSLock()
    private static var lastTicket: UInt64 = 0

    init(layer: CALayer) { self.layer = layer }

    /// Key → presented measurement (EngineV3PresentProbe): off unless enabled.
    private var probe: EngineV3PresentProbe?
    private var onPresented: (@Sendable (_ commitNs: UInt64, _ presentedNs: UInt64) -> Void)?

    /// Main thread, before the target is published to the raster threads.
    func enableProbe(_ report: @escaping @Sendable (_ commitNs: UInt64, _ presentedNs: UInt64) -> Void) {
        guard probe == nil, let p = EngineV3PresentProbe() else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        layer.addSublayer(p.layer)
        CATransaction.commit()
        lock.lock(); probe = p; onPresented = report; lock.unlock()
    }

    /// A ticket for a raster about to start: later tickets win.
    static func ticket() -> UInt64 { ticketLock.lock(); defer { ticketLock.unlock() }; lastTicket += 1; return lastTicket }

    /// Installs `contents` unless a newer raster already did; returns the
    /// commit time (after `CATransaction.commit()` + `flush()`), or nil.
    func install(_ contents: AnyObject, ticket: UInt64) -> UInt64? { install(contents, ticket: ticket, stored: false) }

    /// On main: installs `contents` and runs `alongside` (the caret mark
    /// worked out from the new page) in the same transaction, so both
    /// reach the screen in one commit. `alongside` does not run when a
    /// newer raster already installed.
    @MainActor
    func install(_ contents: AnyObject, ticket: UInt64, alongside: () -> Void) -> UInt64? {
        install(contents, ticket: ticket, stored: false, alongside: alongside)
    }

    /// A stored page's bitmap (instant reopen): never over a compile's.
    func installStored(_ contents: AnyObject, ticket: UInt64) -> UInt64? { install(contents, ticket: ticket, stored: true) }

    /// Takes a stored bitmap off the layer (its snapshot was dropped), unless a compile's is there.
    func clearStored(ticket: UInt64) {
        lock.lock(); defer { lock.unlock() }
        guard ticket > installed, !hasReal else { return }
        installed = ticket
        CATransaction.begin(); CATransaction.setDisableActions(true)
        layer.contents = nil
        CATransaction.commit()
    }

    private func install(_ contents: AnyObject, ticket: UInt64, stored: Bool, alongside: () -> Void = {}) -> UInt64? {
        lock.lock()
        guard ticket > installed, !(stored && hasReal) else { lock.unlock(); return nil }
        installed = ticket
        if !stored { hasReal = true }
        // An explicit transaction, committed and flushed now: no implicit
        // transaction (which would wait for a run-loop turn) and no action.
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer.contents = contents
        alongside()
        var pair: EngineV3PresentPair?
        if let probe, let onPresented {
            let p = EngineV3PresentPair(onPresented)
            if probe.presentWithTransaction({ p.presented($0) }) { pair = p }
        }
        CATransaction.commit()
        CATransaction.flush()
        lock.unlock()
        let now = DispatchTime.now().uptimeNanoseconds
        pair?.committed(now)
        return now
    }
}

/// One page on screen: a layer-hosting view whose layer's contents is the
/// page bitmap (set through `target`, from any thread).
final class EngineV3PageView: NSView {
    var hashKey: [UInt8]?
    var rasterScale: Double = 0
    var generation = 0
    let target: EngineV3LayerTarget
    /// High-zoom tiles over the page bitmap (the backdrop then).
    let tiles = EngineV3PageTiles()
    /// The pane and the page's index (VoiceOver: EngineV3Accessibility.swift).
    weak var owner: EngineV3PagesView?
    var index = 0
    /// The page's lines and, once a client asked, their elements, for the content `hash`.
    var axCache: (hash: [UInt8], lines: [PreviewPageText.Line], elements: [PreviewAXElement]?)?
    override var isFlipped: Bool { true }

    override init(frame: NSRect) {
        let l = CALayer()
        l.backgroundColor = CGColor(gray: 1, alpha: 1)
        l.contentsGravity = .resize
        l.shadowOpacity = 0.18
        l.shadowRadius = 3
        l.shadowOffset = CGSize(width: 0, height: -1)
        target = EngineV3LayerTarget(layer: l)
        super.init(frame: frame)
        layer = l // layer-hosting: AppKit positions the layer, never draws into it
        wantsLayer = true
        tiles.container.frame = l.bounds
        l.addSublayer(tiles.container)
        // Link borders above the bitmap and its tiles, clipped to the page
        // (`showLinkBorders`).
        linkBorders.masksToBounds = true
        linkBorders.zPosition = 1
        linkBorders.frame = l.bounds
        l.addSublayer(linkBorders)
        // Tiles are framed for the page layer's flip on screen, as the label is.
        tiles.pageShownFlipped = { [weak self] in self?.layerShownFlipped ?? true }
        // "page N" at the bottom right, under the page in the gap before the
        // next one (the v2 pane's label, gap C17): over the page it covered
        // the document's own corner, a beamer frame number (#2678).
        label.fontSize = Self.labelFontSize
        label.font = NSFont.systemFont(ofSize: Self.labelFontSize)
        label.alignmentMode = .right
        label.zPosition = 5
        l.addSublayer(label)
    }

    /// The page's "page N" label (`DS.Preview` label colours, for the page's appearance).
    let label = CATextLayer()

    /// The borders PDF viewers draw round the page's links (hyperref's
    /// boxes; `DL3LinkBorders`, display-list-v3 §4.5 LINK_BORDERS): shape
    /// layers of their own over the page, never in its bitmap, which stays
    /// the raster the parity gate checks (Core Graphics draws no
    /// annotations). Built from the page the session holds, so a border
    /// that changed while the page's pixels (and content hash) did not is
    /// shown at once, and nothing is rasterised again for it; rebuilt only
    /// when the strokes, the appearance or the page's size on screen change.
    let linkBorders = CALayer()
    /// The shown page's strokes (its points, y down) and width (bp).
    private var linkBorderStrokes: [DL3LinkBorders.Stroke] = []
    private var linkBorderShownWidth = 0.0
    private var linkBorderAppearance: DL3Appearance = .light
    private struct LinkBorderKey: Equatable {
        var strokes: [DL3LinkBorders.Stroke], appearance: DL3Appearance, size: CGSize, shownWidth: Double, flipped: Bool, contentsScale: CGFloat
    }
    private var linkBorderKey: LinkBorderKey?

    /// Shows `page`'s link borders (none: nil, a stored bitmap of an instant reopen).
    /// O(links), and nothing more when they are what is shown.
    func showLinkBorders(_ page: DL3Page?, appearance: DL3Appearance) {
        linkBorderStrokes = page.map(DL3LinkBorders.strokes) ?? []
        linkBorderShownWidth = page.map { $0.quarterTurns % 2 == 0 ? $0.boxWidth : $0.boxHeight } ?? 0
        linkBorderAppearance = appearance
        placeLinkBorders()
    }

    /// The border layers in this view's hosted-layer geometry: the strokes'
    /// shown-page points scaled to the view (y down when the layer is shown
    /// flipped, as `placeLabel`), line widths and dashes with them.
    private func placeLinkBorders() {
        let strokes = linkBorderStrokes, shownWidth = linkBorderShownWidth
        let flipped = layerShownFlipped
        let scale = window?.backingScaleFactor ?? label.contentsScale
        let key = LinkBorderKey(strokes: strokes, appearance: linkBorderAppearance, size: bounds.size, shownWidth: shownWidth,
                                flipped: flipped, contentsScale: scale)
        guard key != linkBorderKey else { return }
        linkBorderKey = key
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        linkBorders.frame = CGRect(origin: .zero, size: bounds.size)
        guard !strokes.isEmpty, shownWidth > 0, bounds.width > 0 else {
            if linkBorders.sublayers != nil { linkBorders.sublayers = nil }
            return
        }
        let s = Double(bounds.width) / shownWidth
        let flipY: Double? = flipped ? nil : Double(bounds.height)
        // One shape layer per pen: hyperref's three colours make three.
        var pens: [(stroke: DL3LinkBorders.Stroke, path: CGMutablePath)] = []
        for st in strokes {
            let p = DL3LinkBorders.path(st, scale: s, flipY: flipY)
            if let k = pens.firstIndex(where: { $0.stroke.width == st.width && $0.stroke.dash == st.dash && $0.stroke.color == st.color }) {
                pens[k].path.addPath(p)
            } else {
                let m = CGMutablePath()
                m.addPath(p)
                pens.append((st, m))
            }
        }
        let look = linkBorderAppearance
        linkBorders.sublayers = pens.map { pen in
            let l = CAShapeLayer()
            l.frame = CGRect(origin: .zero, size: bounds.size)
            l.contentsScale = scale
            l.path = pen.path
            l.fillColor = nil
            l.strokeColor = DL3LinkBorders.color(pen.stroke.color, appearance: look)
            l.lineWidth = CGFloat(pen.stroke.width * s)
            l.lineCap = .butt
            l.lineJoin = .miter
            l.lineDashPattern = pen.stroke.dash.isEmpty ? nil : pen.stroke.dash.map { NSNumber(value: $0 * s) }
            return l
        }
    }

    func setLabel(number: Int, dark: Bool, contentsScale: CGFloat) {
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        label.string = "page \(number)"
        label.foregroundColor = NSColor(white: dark ? 0.7 : 0.35, alpha: 1).cgColor // DS.Preview.darkLabel / lightLabel
        label.contentsScale = contentsScale
        placeLabel()
    }

    /// The label's size: it fits in the gap between pages (`EngineV3PagesView.gap`, 12 pt).
    static let labelFontSize: CGFloat = 9
    static let labelHeight: CGFloat = 11

    /// The label's place in this (flipped) view: right-aligned under the
    /// page's bottom edge, inset 4 pt (DS.Space.xs) from its right; never
    /// over the page, whose corner holds the document's own footer (#2678).
    var labelFrameInView: CGRect {
        let pad: CGFloat = 4
        return CGRect(x: pad, y: bounds.height + 0.5, width: max(0, bounds.width - 2 * pad), height: Self.labelHeight)
    }

    /// The label's place depends on the superview it is shown in: placed
    /// again on a new superview.
    override func viewDidMoveToSuperview() {
        super.viewDidMoveToSuperview()
        CATransaction.begin(); CATransaction.setDisableActions(true)
        placeLabel()
        CATransaction.commit()
        placeLinkBorders() // (flipped as the label is)
    }

    /// Whether the hosted layer is flipped on screen. Not read from the live
    /// layer tree: AppKit attaches a layer-hosting view's layer to its
    /// superview's layer on a later pass, with no callback here (no
    /// `kCAOnOrderIn`, `layout()` or move-to-window), and until then the
    /// layer has no superlayer and reads unflipped (a label placed then sat
    /// at the top of the page: testEachPageIsLabelled, 6 of 25 hosted
    /// rounds on 2026-10-12). Once attached, the layer is shown flipped
    /// exactly as the superview is: AppKit sets the hosted layer's own
    /// `geometryFlipped` to make it so. That flag is AppKit's, and it is
    /// transient while detached: true for a fresh view, false for one
    /// removed and added again. It is reset when the layer attaches, so it
    /// is not read here (EngineV3PageFlipTests; hosted measurements,
    /// 2026-10-12).
    var layerShownFlipped: Bool {
        superview?.isFlipped ?? layer?.contentsAreFlipped() ?? isFlipped
    }

    private func placeLabel() {
        // The hosted layer's own geometry: y up unless it is shown flipped.
        var f = labelFrameInView
        if !layerShownFlipped { f.origin.y = bounds.height - f.maxY }
        label.frame = f
    }
    required init?(coder: NSCoder) { fatalError() }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        CATransaction.begin(); CATransaction.setDisableActions(true)
        tiles.container.frame = CGRect(origin: .zero, size: newSize)
        placeLabel()
        CATransaction.commit()
        placeLinkBorders() // the page's new size on screen (a zoom, a relayout)
        axRescaled()
    }

    /// The layer shows (or is about to show) a stored bitmap of an instant
    /// reopen: stale whatever the session's marks, until a compile's
    /// raster of the page is committed.
    var showsStored = false { didSet { if showsStored != oldValue { applyStale() } } }
    private var marked = false
    /// Stale: VoiceOver's page label says so at once, whether or not the
    /// page is dimmed yet (`PreviewStaleDimming`).
    var axStale: Bool { marked || showsStored }
    /// Whether the dimmed look is on the layer now.
    private(set) var showsStaleLook = false
    /// Dims the page once it has stayed stale for `PreviewStaleDimming.delay`.
    /// (nonisolated(unsafe): invalidated in deinit; a view deallocates on main.)
    nonisolated(unsafe) private var dimTimer: Timer?
    /// Settings > "Dim pages that are being updated" (`PagesView` passes changes on).
    var dimsStale = PreviewStaleDimming.enabled { didSet { if dimsStale != oldValue { applyStale() } } }
    /// Tests: the delay before a stale page is dimmed (nil: dim at once).
    var dimDelay: TimeInterval? = PreviewStaleDimming.delay

    func setStale(_ stale: Bool) {
        marked = stale
        applyStale()
    }

    /// Clearing is immediate; dimming waits out the delay (a page re-rastered
    /// within it, as while typing, never flashes) and is off with the setting.
    private func applyStale() {
        guard axStale, dimsStale else { dimTimer?.invalidate(); dimTimer = nil; setStaleLook(false); return }
        guard !showsStaleLook, dimTimer == nil else { return }
        guard let delay = dimDelay else { setStaleLook(true); return }
        let t = Timer(timeInterval: delay, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated {
                guard let self else { return }
                self.dimTimer = nil
                self.setStaleLook(self.axStale && self.dimsStale)
            }
        }
        RunLoop.main.add(t, forMode: .common) // fires while the preview is being scrolled too
        dimTimer = t
    }

    /// An old page: a little faded, still easy to read.
    static let staleOpacity: Float = 0.75

    private func setStaleLook(_ stale: Bool) {
        showsStaleLook = stale
        guard (layer?.opacity ?? 1) != (stale ? Self.staleOpacity : 1) else { return }
        // No implicit animation: a fresh page shows at full opacity in the
        // frame that carries it, not over the default 0.25 s fade.
        CATransaction.begin(); CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        layer?.opacity = stale ? Self.staleOpacity : 1
    }

    deinit { dimTimer?.invalidate() }
}

final class EngineV3PagesView: NSView {
    weak var session: EngineV3Session?
    /// Published to the reader thread: which pages it may rasterise as they arrive.
    var rasterPlan: EngineV3RasterPlan?
    private var pageViews: [Int: EngineV3PageView] = [:]
    /// The vsync link (`armVsync`): its target holds this view weakly; it is
    /// invalidated when the view leaves its window and in deinit
    /// (nonisolated(unsafe): deinit is nonisolated; a view deallocates on main).
    nonisolated(unsafe) private var link: CADisplayLink?
    private lazy var boost = EngineV3FrameRateBoost(view: self)
    /// Pages changed by a keystroke's compile, not yet rastered: the compile id.
    private var pendingCompile: [Int: Int] = [:]
    private(set) var frames: [CGRect] = []
    let selection = PreviewSelection() // EngineV3Selection.swift
    private var scale: Double = 1
    /// `ShellModel.previewZoom` as last laid out (fit-to-width × zoom).
    var zoom: CGFloat = 1
    /// The fit-to-width scale of the last layout (the HUD's zoom readout).
    private(set) var fitScale: Double = 1
    /// The inputs of the last layout: page count/size revision, zoom, width,
    /// and the widest page then (bp).
    private var laidOut: (revision: Int, zoom: CGFloat, width: CGFloat, widest: Double)?
    /// What the last layout made of the pane, and whether the pages were
    /// shorter than it (the view then fills it).
    private var laidFit: PaneFit?
    private var fillsPane = false
    /// The pages as last laid out: the widest, their heights together (both
    /// at scale 1) and how many. `paneFit` reads them.
    private var extent: (widest: Double, heights: Double, count: Int) = (612, 0, 0)
    /// The reading position of the last layout that had a width, held while
    /// the pane lays out without one (collapsed), for the next layout with a
    /// width to restore (its y; its x starts again at the pages' left edge).
    private var heldReading: Reading?
    /// A page point, where it is in the viewport, and its page's frame then.
    /// (`scale`: the layout's. A point outside its page, in a margin or the
    /// gap below it, keeps its distance in points from the page's edge: the
    /// margins and gaps do not scale. `anchored`.)
    private typealias Reading = (page: Int, point: CGPoint, offset: CGPoint, was: CGRect, scale: Double)
    /// `FLASHTEX_V3_PPP` (evidence only): pages at exactly this many pixels
    /// per point, whatever the pane width and zoom.
    static let fixedPixelsPerPoint = ProcessInfo.processInfo.environment["FLASHTEX_V3_PPP"].flatMap(Double.init)
    /// `.workItem`: each raster's autoreleased objects (the IOSurface and
    /// the contents it replaced) go when its block ends, not whenever GCD
    /// drains the worker thread's pool.
    private static let rasterQueue = DispatchQueue(label: "flashtex.engine-v3.raster", qos: .userInteractive, attributes: .concurrent,
                                                   autoreleaseFrequency: .workItem)
    private let margin: CGFloat = 16
    /// Between pages; holds each page's "page N" label (EngineV3PageView.labelFrameInView).
    static let gap: CGFloat = 12
    private var gap: CGFloat { Self.gap }
    override var isFlipped: Bool { true }

    init(session: EngineV3Session) {
        self.session = session
        super.init(frame: .zero)
        setAccessibilityRole(.group)
        setAccessibilityLabel("PDF preview")
        staleDimmingObserver = PreviewStaleDimming.observe { [weak self] on in
            self?.pageViews.values.forEach { $0.dimsStale = on }
        }
    }
    required init?(coder: NSCoder) { fatalError() }
    /// Settings > "Dim pages that are being updated", applied live.
    nonisolated(unsafe) private var staleDimmingObserver: NSObjectProtocol?

    override func viewDidMoveToWindow() {
        if window == nil { link?.invalidate(); link = nil } // armVsync makes another when needed
        relayout()
    }

    deinit {
        link?.invalidate()
        if let staleDimmingObserver { NotificationCenter.default.removeObserver(staleDimmingObserver) }
    }
    /// Another screen's backing scale: pixels per point (and tiles) change.
    override func viewDidChangeBackingProperties() { super.viewDidChangeBackingProperties(); relayout() }
    override func viewDidEndLiveResize() { relayout() }
    override func setFrameSize(_ newSize: NSSize) { super.setFrameSize(newSize) }
    /// The pane is shown again (the narrow layout's Show preview: a
    /// collapsed split column is hidden). While hidden its visible rect is
    /// empty and `updateVisible` changes nothing (the pages held stay held),
    /// so what a compile or a resize changed meanwhile is brought up to date
    /// now, not at the next scroll (#2579).
    override func viewDidUnhide() {
        super.viewDidUnhide()
        if paneChanged { relayout() } else { updateVisible() }
    }

    @objc func scrolled() { updateVisible() }
    @objc func userScrolled() {
        session?.forgetLastPlace()
        session?.model?.caretFollow.userDidScrollPreview()
    }

    /// A mouse wheel's scroll (#2814): a classic wheel's events have no
    /// phase, and AppKit posts no live-scroll notification for them, so the
    /// preview went on following the caret -- the next recompile (an outside
    /// change on disk) put it back at the caret's page. Any wheel event with
    /// a delta is the reader's scroll; only the first stops following (the
    /// controller notes where the caret was, a walk of the buffer).
    override func scrollWheel(with event: NSEvent) {
        if event.scrollingDeltaY != 0 || event.scrollingDeltaX != 0 {
            session?.forgetLastPlace()
            if let follow = session?.model?.caretFollow, follow.isArmed { follow.userDidScrollPreview() }
        }
        super.scrollWheel(with: event)
    }

    // MARK: forward search (source → preview)

    private var followedToken = 0
    private var flashLayer: CALayer?

    /// Acts on a caret-follow request once: scrolls the target into the
    /// comfort band only when it is outside it (CaretFollow's rules), and
    /// for an explicit request (⌘⇧J, ⌘-click in the editor) flashes it.
    func follow(_ r: CaretFollowController.Request) {
        guard r.token != followedToken else { return }
        followedToken = r.token
        reveal(r.target, explicit: r.reason == .explicit)
    }

    /// Scrolls `target` into the comfort band when it is outside it (when
    /// `explicit`, its whole page when the pane can hold it:
    /// `CaretFollow.revealTop`), and flashes it when `explicit` (forward
    /// search, a link's destination).
    func reveal(_ target: CaretFollow.Target, explicit: Bool) {
        guard target.page >= 0, target.page < frames.count, let scroll = enclosingScrollView else { return }
        session?.forgetLastPlace()
        var rect = viewRect(page: target.page, target.rect)
        rect.size = CGSize(width: max(rect.width, 2), height: max(rect.height, 2))
        let visible = scroll.contentView.bounds
        // Zoomed in, a page is wider than the pane: the target must be in
        // view horizontally too (centred when it is outside the margin).
        let insetX = min(CaretFollow.visibleMargin, max(0, visible.width / 2 - 1))
        let offX = rect.minX < visible.minX + insetX || rect.maxX > visible.maxX - insetX
        let top = CaretFollow.revealTop(rect: rect, page: frames[target.page], visible: visible, contentHeight: bounds.height, explicit: explicit)
        if offX || top != nil {
            let y = top ?? visible.minY
            var x = visible.minX
            if offX {
                x = rect.width >= visible.width - 2 * insetX ? rect.minX - insetX : rect.midX - visible.width / 2
                x = min(max(x, 0), max(0, bounds.width - visible.width))
            }
            let animated = !ReduceMotion.isEnabled && abs(y - visible.minY) <= CaretFollow.animationDistanceLimit * visible.height
                && abs(x - visible.minX) <= CaretFollow.animationDistanceLimit * visible.width
            let origin = CGPoint(x: x, y: y)
            if animated {
                NSAnimationContext.runAnimationGroup { ctx in
                    ctx.duration = 0.18
                    scroll.contentView.animator().setBoundsOrigin(origin)
                } completionHandler: { [weak scroll] in scroll?.reflectScrolledClipView(scroll!.contentView) }
            } else {
                scroll.contentView.setBoundsOrigin(origin)
                scroll.reflectScrolledClipView(scroll.contentView)
            }
        }
        if explicit { flash(rect) }
    }

    /// A brief highlight over `rect` (document coordinates).
    func flash(_ rect: CGRect) {
        wantsLayer = true
        flashLayer?.removeFromSuperlayer()
        let l = CALayer()
        l.frame = rect.insetBy(dx: -2, dy: -2)
        l.backgroundColor = NSColor.systemYellow.withAlphaComponent(0.45).cgColor
        l.cornerRadius = 2
        l.zPosition = 10
        layer?.addSublayer(l)
        flashLayer = l
        if !ReduceMotion.isEnabled { // the mark itself stays: it says where; only its fade is motion
            let fade = CABasicAnimation(keyPath: "opacity")
            fade.fromValue = 1; fade.toValue = 0; fade.beginTime = CACurrentMediaTime() + 0.6; fade.duration = 0.5
            fade.fillMode = .forwards; fade.isRemovedOnCompletion = false
            l.add(fade, forKey: "fade")
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.2) { [weak l] in l?.removeFromSuperlayer() }
    }

    // MARK: reverse search (preview → source)

    /// A click (a press that was not a drag: EngineV3Selection.swift) at `p` of this view.
    func click(at p: CGPoint, count: Int) {
        // A double-click on a link or on text does what its first click did,
        // once; anywhere else, where the first click does nothing, it is Fit Width.
        let first = count < 2
        guard let session, let i = frames.firstIndex(where: { $0.contains(p) }) else {
            if count == 2 { session?.model?.previewFitWidth() }
            return
        }
        let pagePoint = self.pagePoint(i, view: p)
        // A hyperref link takes the click (as on the v2 pane); elsewhere it reverse-searches.
        if let link = session.pages[i].flatMap({ EngineV3Links.hit($0.page, at: pagePoint) }) {
            if first { activate(link) }
            return
        }
        guard let src = session.source(page: i, at: pagePoint) else {
            if count == 2 { session.model?.previewFitWidth(); return }
            session.model?.navigationNote = "Nothing here maps to the source."
            return
        }
        guard first else { return }
        if let g = session.sourceIndex(page: i)?.hit(pagePoint) {
            flash(viewRect(page: i, g.cell))
        }
        session.model?.navigateEngineV3(path: src.path, line: src.line, col: src.col, click: session.clickedText(page: i, at: pagePoint))
    }

    // MARK: hyperref links (EngineV3Links.swift)

    /// Opens an allowlisted URI or scrolls to an internal destination; the
    /// model's navigation note says what happened (the v2 pane's wording).
    @discardableResult
    func activate(_ link: DL3Link) -> EngineV3Links.Action? {
        guard let session, let model = session.model else { return nil }
        let action = model.activateEngineV3Link(link, pages: session.pages.mapValues(\.page), pageCount: session.pageCount)
        if case .reveal(let target) = action { reveal(target, explicit: true) }
        return action
    }

    /// The link under a point of this view (document coordinates).
    func link(at p: CGPoint) -> DL3Link? {
        guard let session, let i = frames.firstIndex(where: { $0.contains(p) }), let page = session.pages[i] else { return nil }
        return EngineV3Links.hit(page.page, at: pagePoint(i, view: p))
    }

    /// A point of this view at page point `pagePoint` of page `i` (tests, VoiceOver).
    func viewPoint(page i: Int, _ pagePoint: CGPoint) -> CGPoint? {
        guard i >= 0, i < frames.count else { return nil }
        let shown = session?.pages[i].map { pagePoint.applying($0.shownTurn) } ?? pagePoint
        return CGPoint(x: frames[i].minX + shown.x * scale, y: frames[i].minY + shown.y * scale)
    }

    /// The page point (bp from the unturned page's top-left, y down: links,
    /// glyph cells, sources) under view point `p` on page `i`, back through
    /// the page's `/Rotate` (`DL3PreparedPage.shownTurn`, as its image is drawn).
    func pagePoint(_ i: Int, view p: CGPoint) -> CGPoint {
        let f = frames[i]
        let shown = CGPoint(x: (p.x - f.minX) / scale, y: (p.y - f.minY) / scale)
        return session?.pages[i]?.pagePoint(shown: shown) ?? shown
    }

    /// Where page rectangle `r` (page points, unturned, y down) of page `i` is in this view.
    func viewRect(page i: Int, _ r: CGRect) -> CGRect {
        let f = frames[i]
        let s = session?.pages[i]?.shownRect(r) ?? r
        return CGRect(x: f.minX + s.minX * scale, y: f.minY + s.minY * scale, width: s.width * scale, height: s.height * scale)
    }

    private var linkTracking: NSTrackingArea?
    private(set) var hoveredLink: DL3Link?

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let linkTracking { removeTrackingArea(linkTracking) }
        let t = NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .cursorUpdate, .activeInKeyWindow, .inVisibleRect],
                               owner: self, userInfo: nil)
        addTrackingArea(t)
        linkTracking = t
    }

    override func mouseMoved(with event: NSEvent) { hover(at: convert(event.locationInWindow, from: nil)) }
    override func mouseExited(with event: NSEvent) { hover(at: nil) }
    override func cursorUpdate(with event: NSEvent) {
        (hoveredLink == nil ? NSCursor.arrow : NSCursor.pointingHand).set()
    }

    /// Over a link: the pointing hand and the link's target as the tooltip (v2's affordance).
    func hover(at p: CGPoint?) {
        let found: DL3Link? = p.flatMap { self.link(at: $0) }
        // Elsewhere on a page: where the text under the pointer comes from
        // (the v2 pane's source tooltip, gap C16).
        let tip = found.map(EngineV3Links.tooltip(for:)) ?? p.flatMap { sourceTooltip(at: $0) }
        if toolTip != tip { toolTip = tip }
        guard found != hoveredLink else { return }
        hoveredLink = found
        (found == nil ? NSCursor.arrow : NSCursor.pointingHand).set()
    }

    /// "main.tex, line 3, column 7" for the glyph under a point of this view, or nil.
    func sourceTooltip(at p: CGPoint) -> String? {
        guard let session, let i = frames.firstIndex(where: { $0.contains(p) }) else { return nil }
        guard let src = session.source(page: i, at: pagePoint(i, view: p)) else { return nil }
        return "\(src.path), line \(src.line)" + (src.col.map { ", column \($0 + 1)" } ?? "") + " (click to go there)"
    }


    // MARK: keyboard (Page Up / Page Down, gap C6)

    /// The pane takes focus from the keyboard (Tab under Full Keyboard
    /// Access) and from VoiceOver, as the v2 pane's `.focusable()` does. It
    /// refuses it from a click (which reverse-searches into the editor, and
    /// the editor keeps typing) and when AppKit picks a window's first key
    /// view with no event at hand (launch, a window becoming key), so the
    /// editor keeps the focus it has at launch.
    override var acceptsFirstResponder: Bool {
        selection.hasText // ⌘C copies it (EngineV3Selection.swift)
            || Self.acceptsFocus(eventType: NSApp.currentEvent?.type, voiceOver: NSWorkspace.shared.isVoiceOverEnabled)
    }

    override func becomeFirstResponder() -> Bool {
        let took = super.becomeFirstResponder()
        // Not for a selection made with the mouse: its highlight says so.
        if took { showFocusRing(!selection.begun) }
        return took
    }

    override func resignFirstResponder() -> Bool {
        let gave = super.resignFirstResponder()
        if gave {
            showFocusRing(false)
            forgetSelection()
        }
        return gave
    }

    /// Round the visible pane, not this view: it is as tall as the document.
    private func showFocusRing(_ on: Bool) {
        guard let scroll = enclosingScrollView else { return }
        scroll.wantsLayer = true
        scroll.effectiveAppearance.performAsCurrentDrawingAppearance {
            scroll.layer?.borderColor = NSColor.keyboardFocusIndicatorColor.cgColor
        }
        scroll.layer?.borderWidth = on ? DS.Size.focusRing : 0
    }

    static func acceptsFocus(eventType: NSEvent.EventType?, voiceOver: Bool) -> Bool {
        switch eventType {
        case .keyDown?: return true // Tab / Shift-Tab
        case nil: return voiceOver // VoiceOver moves focus without an event
        default: return false
        }
    }

    /// What a key does while the pane has focus.
    /// (`scroll`: down by points; `sideways`: right by points; `screen`: down by so many panefuls.)
    enum KeyAction: Equatable { case page(PreviewPageStep), scroll(CGFloat), sideways(CGFloat), screen(CGFloat), pass, ignore }

    /// Page Up/Down step pages; the arrows scroll a line; Space and
    /// Shift-Space a paneful, as in Preview; Home and End go to the ends;
    /// Tab, Escape and any key with ⌘ or ⌃ go on up the responder chain
    /// (focus moves, menu keys); any other key is dropped without the system beep.
    static func keyAction(keyCode: UInt16, modifiers: NSEvent.ModifierFlags) -> KeyAction {
        if !modifiers.intersection([.command, .control]).isEmpty { return .pass }
        switch keyCode {
        case 121: return .page(.down) // Page Down
        case 116: return .page(.up) // Page Up
        case 125: return .scroll(40) // down arrow
        case 126: return .scroll(-40) // up arrow
        case 124: return .sideways(40) // right arrow
        case 123: return .sideways(-40) // left arrow
        case 49: return .screen(modifiers.contains(.shift) ? -1 : 1) // Space
        case 119: return .scroll(.infinity) // End
        case 115: return .scroll(-.infinity) // Home
        case 48, 53: return .pass // Tab, Escape
        default: return .ignore
        }
    }

    override func keyDown(with event: NSEvent) {
        let action = Self.keyAction(keyCode: event.keyCode, modifiers: event.modifierFlags)
        if selectionTakes(event, ignored: action == .ignore) { return }
        switch action {
        case .page(let step): pageStep(step)
        case .scroll(let dy): scroll(dx: 0, dy: dy)
        case .sideways(let dx): scroll(dx: dx, dy: 0)
        // (A line stays in view, to read on from.)
        case .screen(let n): scroll(dx: 0, dy: n * max(40, (enclosingScrollView?.contentView.bounds.height ?? 0) - 40))
        case .pass: super.keyDown(with: event)
        case .ignore: break
        }
    }

    private func scroll(dx: CGFloat, dy: CGFloat) {
        guard let scroll = enclosingScrollView else { return }
        session?.forgetLastPlace()
        let clip = scroll.contentView
        clip.scroll(to: CGPoint(x: min(max(0, clip.bounds.minX + dx), max(0, bounds.width - clip.bounds.width)),
                                y: min(max(0, clip.bounds.minY + dy), max(0, bounds.height - clip.bounds.height))))
        scroll.reflectScrolledClipView(clip)
    }

    /// v2's `PreviewPageStep` over this pane's frames: down goes to the next
    /// page's top; up to the current page's top when the view is below it,
    /// else the previous page's. Announced to VoiceOver as on v2.
    @discardableResult
    func pageStep(_ step: PreviewPageStep) -> Int? {
        guard let scroll = enclosingScrollView, !frames.isEmpty else { return nil }
        let clip = scroll.contentView
        // A step puts a page's top `margin` below the view's top: the page
        // read is the one under that line.
        let probe = clip.bounds.minY + margin
        // (Half a point of slack: page origins are rounded to device pixels.)
        let i = frames.lastIndex { $0.minY <= probe + 0.5 } ?? 0
        let target: Int?
        switch step {
        case .down: target = i + 1 < frames.count ? i + 1 : nil
        case .up: target = probe - frames[i].minY > 4 ? i : (i > 0 ? i - 1 : nil)
        }
        guard let target else { return nil }
        scrollToPage(target, announce: true)
        return target
    }

    /// Puts page `i`'s top `margin` below the view's top (clamped), builds
    /// the views of the pages now near the view, and, when `announce`, says
    /// "Page N of M" (Page Up/Down; a rotor load does not: VoiceOver reads
    /// the page it is handed). False when there is no such page (yet).
    @discardableResult
    func scrollToPage(_ i: Int, announce: Bool) -> Bool {
        guard let scroll = enclosingScrollView, i >= 0, i < frames.count else { return false }
        let clip = scroll.contentView
        let y = min(max(0, frames[i].minY - margin), max(0, bounds.height - clip.bounds.height))
        session?.forgetLastPlace()
        clip.scroll(to: CGPoint(x: clip.bounds.minX, y: y))
        scroll.reflectScrolledClipView(clip)
        updateVisible()
        session?.model?.caretFollow.userDidScrollPreview()
        if announce, let model = session?.model { model.previewAnnouncer.notePageJump(page: i + 1, of: session?.pageCount ?? frames.count) }
        return true
    }

    /// The Pages rotor (EngineV3Accessibility.swift).
    lazy var pagesRotor = EngineV3PagesRotor(pane: self)

    // The caret on the page (EngineV3CaretMark.swift).
    var caretKey: CaretKey?
    var caretMark: EngineV3CaretMark?
    lazy var caretMarkLayer = EngineV3CaretMarkLayer()
    /// The page of the last mark (the caret's page for the raster plan, EngineV3CaretMark.swift).
    var caretPage: Int?
    /// Tests: each draw of the mark (when it was drawn, and what), when non-nil.
    var caretDrawLog: [(ns: UInt64, mark: EngineV3CaretMark?)]?
    /// The pages the pane holds a view for (near the visible area).
    var heldPageIndexes: [Int] { pageViews.keys.sorted() }

    /// Page `i`'s view, when the pane holds one (near the visible area).
    func heldPageView(_ i: Int) -> EngineV3PageView? { pageViews[i] }

    /// The clip view's frame changed. Same pane: no new layout, but the
    /// pages under the visible rect are held again (#2598). While the pane
    /// was collapsed (the narrow layout, a window squeezed under the
    /// minimum, a sidebar toggle) its visible rect was empty and every page
    /// view was let go; it came back at the width it had, so nothing laid
    /// it out again and it stayed blank until a scroll, a zoom or an edit
    /// moved it. A compile at the same page sizes did not repaint it either.
    @objc func resized() {
        if paneChanged { relayout() } else { updateVisible(); publishFitPage() }
    }

    /// Whether a page under the visible rect has no view (the pane came
    /// back from collapsed and nothing has held its pages yet).
    var missesVisiblePages: Bool {
        let r = visibleRect
        guard !r.isEmpty else { return false }
        return frames.indices.contains { frames[$0].intersects(r) && pageViews[$0] == nil }
    }

    /// Fit Page (⌘⇧9, gap C2): the zoom at which the tallest page fills the
    /// pane's height (v1's rule), published as the pane or the pages change.
    private func publishFitPage() {
        guard let session, let model = session.model, let scroll = enclosingScrollView, fitScale > 0 else { return }
        let tallest = (0 ..< session.pageCount).compactMap { session.pageSize($0).map { Double($0.height) } }.max() ?? 792
        guard tallest > 0 else { return }
        let (h, bar) = Self.heights(scroll)
        guard h > 2 * margin else { return }
        let fitPage = Self.fitPageZoom(height: h, horizontalScroller: bar, margin: margin, pageHeight: CGFloat(tallest * fitScale))
        if abs(model.previewFitPageZoom - fitPage) > 1e-6 { model.previewFitPageZoom = fitPage }
    }

    /// The pane's height without a horizontal scroller, and what a legacy
    /// horizontal scroller takes of it (0 for overlay scrollers).
    static func heights(_ scroll: NSScrollView) -> (CGFloat, CGFloat) {
        func height(_ bar: AnyClass?) -> CGFloat {
            NSScrollView.contentSize(forFrameSize: scroll.frame.size, horizontalScrollerClass: bar, verticalScrollerClass: nil,
                                     borderType: scroll.borderType, controlSize: .regular, scrollerStyle: scroll.scrollerStyle).height
        }
        let h = height(nil)
        return (h, max(0, h - height(NSScroller.self)))
    }

    /// Fit Page's zoom (over fit-to-width) for a pane `height` tall: the
    /// tallest page (`pageHeight` at fit-to-width) fills it less the
    /// margins. Above 1 the pages are wider than the pane, and a legacy
    /// horizontal scroller (`horizontalScroller` pt) takes its height: the
    /// page then fits what is left, or, if that brings it back within the
    /// pane's width (no scroller), the width (zoom 1).
    nonisolated static func fitPageZoom(height: CGFloat, horizontalScroller bar: CGFloat, margin: CGFloat, pageHeight: CGFloat) -> CGFloat {
        let z = (height - 2 * margin) / pageHeight
        guard z > 1 + 1e-9, bar > 0 else { return z }
        return max((height - bar - 2 * margin) / pageHeight, 1)
    }

    /// How the pages sit in a pane: the width they are fitted to, and the
    /// room the view fills at least.
    struct PaneFit: Equatable {
        var width: CGFloat
        var room: CGSize
    }

    /// Fits the pages to a pane without asking which scroll bars show now.
    /// Always-visible bars take room, so a layout that read the room left
    /// over decided whether the bars were needed, and that changed the room:
    /// a page a little too tall for the pane got a bar, fitted the narrower
    /// pane, lost the bar and was too tall again, until AppKit stopped the
    /// app. `room(h, v)` is the pane less those bars; `content` is the size of
    /// the pages fitted to a width.
    nonisolated static func paneFit(room: (_ horizontal: Bool, _ vertical: Bool) -> CGSize, content: (CGFloat) -> CGSize) -> PaneFit {
        let full = room(false, false), narrow = room(false, true).width
        func withoutVerticalBar(_ width: CGFloat) -> PaneFit? {
            let size = content(width), left = room(size.width > full.width + 0.5, false)
            return size.height <= left.height + 0.5 ? PaneFit(width: width, room: left) : nil
        }
        if let fit = withoutVerticalBar(full.width) { return fit }
        // Too tall at the whole width, but not beside a bar: that width, and no bar.
        if narrow < full.width, let fit = withoutVerticalBar(narrow) { return fit }
        return PaneFit(width: narrow, room: room(content(narrow).width > narrow + 0.5, true))
    }

    private var paneFit: PaneFit {
        guard let scroll = enclosingScrollView else { return PaneFit(width: bounds.width, room: CGSize(width: bounds.width, height: 0)) }
        guard scroll.autohidesScrollers else { return PaneFit(width: scroll.contentSize.width, room: scroll.contentSize) }
        return Self.paneFit(room: { horizontal, vertical in
            NSScrollView.contentSize(forFrameSize: scroll.frame.size,
                                     horizontalScrollerClass: horizontal && scroll.hasHorizontalScroller ? NSScroller.self : nil,
                                     verticalScrollerClass: vertical && scroll.hasVerticalScroller ? NSScroller.self : nil,
                                     borderType: scroll.borderType, controlSize: .regular, scrollerStyle: scroll.scrollerStyle)
        }, content: { width in
            let scale = self.pageScale(self.fitScale(width, widest: self.extent.widest))
            return CGSize(width: self.extent.widest * scale + 2 * self.margin,
                          height: self.extent.heights * scale + 2 * self.margin + self.gap * CGFloat(self.extent.count - 1))
        })
    }

    /// Whether the pane is another size to lay out for than the last time.
    private var paneChanged: Bool {
        guard let laidFit else { return true }
        let fit = paneFit
        return abs(fit.width - laidFit.width) > 0.5 || abs(fit.room.width - laidFit.room.width) > 0.5
            || (fillsPane && abs(fit.room.height - laidFit.room.height) > 0.5)
    }

    /// The scale that fits the widest page to `width`, and the scale drawn at.
    private func fitScale(_ width: CGFloat, widest: Double) -> Double { max(Self.fitFloor, Double((width - 2 * margin) / widest)) }
    private func pageScale(_ fit: Double) -> Double {
        Self.fixedPixelsPerPoint.map { $0 / Double(backingScale) } ?? fit * Double(PreviewZoom.clamped(zoom))
    }
    /// The fit-to-width scale never goes below this.
    nonisolated static let fitFloor = 0.1
    /// Whether a layout fitted to `available` had a real fit scale rather than
    /// `fitFloor`: room beside the two margins for the widest page at more
    /// than the floor. Over 2 × `margin` is not enough: up to 2 × `margin` +
    /// 0.1 × `widest` (68.4 pt for a 364 bp beamer slide, 93.2 pt for a
    /// letter page) the fit is still the floor.
    nonisolated static func hadWidth(_ available: CGFloat?, widest: Double, margin: CGFloat) -> Bool {
        guard let available, widest > 0 else { return false }
        return Double(available - 2 * margin) / widest > fitFloor
    }
    private var backingScale: CGFloat { window?.backingScaleFactor ?? 2 }

    /// Lays out again only when its inputs changed (SwiftUI's updateNSView).
    func update(revision: Int, zoom newZoom: CGFloat) {
        let z = PreviewZoom.clamped(newZoom)
        if let l = laidOut, l.revision == revision, l.zoom == z, !paneChanged {
            if missesVisiblePages { updateVisible() } // (#2598: any SwiftUI update repaints a pane left blank)
            return
        }
        zoom = z
        relayout(revision: revision)
    }

    /// Recomputes page frames (fit to width × zoom, origins on device pixels)
    /// and the visible set. On a scale change the page point at `anchor`
    /// (document coordinates; default the top centre of the visible rect)
    /// stays where it is in the viewport.
    func relayout(revision: Int? = nil, anchor: CGPoint? = nil) {
        guard let session else { return }
        let probe = MainThreadProbe.begin()
        defer { MainThreadProbe.end("v3.relayout", probe) }
        let n = session.pageCount
        // `pageSize`: a compiled page, or a stored one of an instant reopen.
        let widest = (0 ..< n).compactMap { session.pageSize($0).map { Double($0.width) } }.max() ?? 612
        extent = (widest, (0 ..< n).reduce(0) { $0 + Double(session.pageSize($1)?.height ?? CGFloat(widest * 1.294)) }, n)
        let pane = paneFit
        let avail = pane.width
        let fit = fitScale(avail, widest: widest)
        let bs = backingScale
        let newScale = pageScale(fit)
        let scaleChanged = abs(newScale - scale) > 1e-9
        // The page point under the anchor, and where it is in the viewport.
        // Kept on a scale change, and also when the pages above the anchor
        // change size at the same scale (a reflow that changes a page's
        // height, a page that arrives with its real size): gap C7.
        // Not from a layout without a width (the pane before its first real
        // layout pass, a collapsed pane): its frames are at the floor scale,
        // so its "anchor" is an arbitrary page point (kept, it scrolled a page
        // wider than the pane, zoom above fit, to its right edge at launch).
        // Leaving a layout with a width for one without (collapsing the pane)
        // holds the reading position instead, and the next layout with a
        // width (re-expanding) restores its y; its x is reset to the pages'
        // left edge, as at launch. At launch nothing is held: top left.
        var keep: Reading?
        var keepX = true
        if !frames.isEmpty, let clip = enclosingScrollView?.contentView,
           Self.hadWidth(laidOut?.width, widest: laidOut?.widest ?? 0, margin: margin) {
            // (The view's top centre; from the clip view when nothing of the
            // pages is visible: the pane has just been collapsed.)
            let v = visibleRect
            let a = anchor ?? (v.isEmpty ? CGPoint(x: clip.bounds.minX + (laidOut?.width ?? 0) / 2, y: clip.bounds.minY) : CGPoint(x: v.midX, y: v.minY))
            let i = frames.firstIndex { $0.maxY + gap >= a.y } ?? frames.count - 1
            let f = frames[i]
            keep = (i, CGPoint(x: (a.x - f.minX) / scale, y: (a.y - f.minY) / scale),
                    CGPoint(x: a.x - clip.bounds.minX, y: a.y - clip.bounds.minY), f, scale)
        } else if let held = heldReading {
            keep = held
            keepX = false
        }
        heldReading = Self.hadWidth(avail, widest: widest, margin: margin) ? nil : keep
        func px(_ v: CGFloat) -> CGFloat { (v * bs).rounded() / bs }
        let pagesWidth = CGFloat(widest * newScale) + 2 * margin
        let width = pagesWidth > pane.room.width + 0.5 ? pagesWidth : pane.room.width
        var y = margin
        var f: [CGRect] = []
        for i in 0 ..< n {
            let p = session.pageSize(i)
            let w = CGFloat(Double(p?.width ?? CGFloat(widest)) * newScale), h = CGFloat(Double(p?.height ?? CGFloat(widest * 1.294)) * newScale)
            // Device-pixel origins: a tile (1 px = 1/backing pt) lands on the pixel grid.
            f.append(CGRect(x: px((width - w) / 2), y: px(y), width: w, height: h))
            y += h + gap
        }
        let pagesHeight = y + margin - gap
        fillsPane = pagesHeight <= pane.room.height + 0.5
        let height = fillsPane ? pane.room.height : pagesHeight
        laidFit = pane
        frames = f
        scale = newScale
        fitScale = fit
        // Laid out from the session as it is now: its current revision (so
        // SwiftUI's update for that revision lays out nothing again).
        laidOut = (revision ?? session.layoutRevision, PreviewZoom.clamped(zoom), avail, widest)
        if let model = session.model, abs(model.previewFitScale - CGFloat(fit)) > 1e-6 { model.previewFitScale = CGFloat(fit) }
        publishFitPage()
        if frame.size != CGSize(width: width, height: height) { setFrameSize(CGSize(width: width, height: height)) }
        for (i, v) in pageViews {
            if i >= n { v.tiles.removeAll(); v.removeFromSuperview(); pageViews[i] = nil; continue }
            v.frame = frames[i] // (updateVisible re-rasters a bitmap whose scale is not `wholeScale`)
        }
        selectionPagesChanged(moved: true)
        if let keep, keep.page < frames.count, scaleChanged || !keepX || frames[keep.page].origin != keep.was.origin, let scroll = enclosingScrollView {
            let clip = scroll.contentView
            let fr = frames[keep.page]
            let p = Self.anchored(keep.point, old: keep.was, oldScale: keep.scale, new: fr, newScale: newScale)
            let origin = CGPoint(x: keepX ? min(max(0, p.x - keep.offset.x), max(0, width - clip.bounds.width)) : 0,
                                 y: min(max(0, p.y - keep.offset.y), max(0, height - clip.bounds.height)))
            if origin != clip.bounds.origin {
                clip.scroll(to: origin)
                scroll.reflectScrolledClipView(clip)
            }
        }
        // A reopen's stored page (EngineV3Snapshot.visiblePage): once, at
        // the first layout with a width (frames at their real scale)
        if let p = session.restoreScrollPage, p < frames.count, Self.hadWidth(avail, widest: widest, margin: margin),
           let scroll = enclosingScrollView {
            session.restoreScrollPage = nil
            let clip = scroll.contentView
            clip.scroll(to: CGPoint(x: clip.bounds.minX, y: min(max(0, frames[p].minY - gap / 2), max(0, height - clip.bounds.height))))
            scroll.reflectScrolledClipView(clip)
        }
        updateVisible()
        if caretMark != nil { drawCaretMark() } // EngineV3CaretMark.swift: page points to the new layout
    }

    /// Where page point `point` (page units at `oldScale`, from the page's
    /// top left; outside the page in a margin or gap) of a page laid out at
    /// `old` lies once it is laid out at `new`: inside the page it scales;
    /// left/above or right/below the page it keeps its distance in points
    /// from that edge (the margins and the gap between pages are fixed).
    nonisolated static func anchored(_ point: CGPoint, old: CGRect, oldScale: Double, new: CGRect, newScale: Double) -> CGPoint {
        func axis(_ v: CGFloat, oldLength: CGFloat, newStart: CGFloat, newLength: CGFloat) -> CGFloat {
            let length = oldLength / CGFloat(oldScale) // page units
            if v < 0 { return newStart + v * CGFloat(oldScale) }
            if v > length { return newStart + newLength + (v - length) * CGFloat(oldScale) }
            return newStart + v * CGFloat(newScale)
        }
        return CGPoint(x: axis(point.x, oldLength: old.width, newStart: new.minX, newLength: new.width),
                       y: axis(point.y, oldLength: old.height, newStart: new.minY, newLength: new.height))
    }

    /// The end of a pinch: lays out at `newZoom` (the transform is removed in
    /// the same transaction), then publishes it.
    func commitZoom(_ newZoom: CGFloat, anchor: CGPoint) {
        zoom = PreviewZoom.clamped(newZoom)
        relayout(anchor: anchor)
        if let model = session?.model, model.previewZoom != zoom { model.previewZoom = zoom }
    }

    /// While a pinch runs every tile samples linearly under the transform.
    func setPinching(_ on: Bool) {
        pinching = on
        for v in pageViews.values { v.tiles.pinching = on }
    }
    private(set) var pinching = false

    private var pixelsPerPoint: Double { scale * Double(backingScale) }
    var currentPixelsPerPoint: Double { pixelsPerPoint }
    /// Whether pages show tiles (the scale is above the tile threshold).
    var tiled: Bool { EngineV3TileGrid.tiles(pixelsPerPoint) }
    /// The scale of each page's whole bitmap: the scale on screen, or the
    /// backdrop's when tiled.
    private var wholeScale: Double { tiled ? min(pixelsPerPoint, EngineV3TileGrid.backdropPixelsPerPoint) : pixelsPerPoint }

    /// Page indexes intersecting the visible rect, plus the performance
    /// mode's screens around it (one in Balanced; PerformanceMode.swift).
    private func visibleIndexes() -> [Int] {
        let r = visibleRect.insetBy(dx: 0, dy: -visibleRect.height * PerformanceMode.current.overscanScreens)
        return frames.indices.filter { frames[$0].intersects(r) }
    }

    private func updateVisible() {
        guard let session else { return }
        // Nothing of the pane shows (its column collapsed or hidden, the
        // window gone): the pages held stay held, bitmaps and all, for when
        // it shows again. Letting them go left it blank (#2598): coming back
        // at the same size runs no layout, and a one-page document has no
        // scroll that would bring its page back.
        guard !visibleRect.isEmpty else { return }
        let visible = visibleIndexes()
        let strictly = frames.indices.filter { frames[$0].intersects(visibleRect) }
        if let first = strictly.first {
            session.visiblePage = first
            if let model = session.model, model.previewVisiblePage != first + 1 { model.previewVisiblePage = first + 1 } // the HUD's page readout
        }
        let keep = Set(visible)
        for (i, v) in pageViews where !keep.contains(i) { v.tiles.removeAll(); v.removeFromSuperview(); pageViews[i] = nil }
        for i in visible { _ = pageView(i) }
        // The reader thread may draw and install these pages as they arrive
        // (whole pages only: a tiled page's tiles come from the tile queue).
        rasterPlan?.set(targets: tiled ? [:] : pageViews.filter { keep.contains($0.key) }.mapValues(\.target), pixelsPerPoint: pixelsPerPoint,
                        appearance: pageAppearance)
        let whole = wholeScale
        for i in visible {
            let v = pageView(i)
            v.setStale(session.stale.contains(i))
            v.showLinkBorders(session.pages[i]?.page, appearance: pageAppearance) // O(links); nothing when unchanged
            if v.rasterScale != whole || v.hashKey != currentHash(i) { raster(i, compileID: nil) } else { updateTiles(i, compileID: nil) }
        }
        EngineV3ScrollBench.startIfRequested(from: self)
        // The caret's page may have come into view (or gone): mark it again,
        // on the next turn (once for a scroll's many calls), and only when it
        // can change: no mark yet (its line may be on a page now held), its
        // page no longer held, or a page before it newly held (the mark is
        // on the first held page that shows the line). A scroll with the
        // mark on screen builds no page's glyph index.
        if let k = caretKey, k.pages != heldPageIndexes {
            let held = heldPageIndexes
            let stays = caretMark.map { m in held.contains(m.page) && !held.contains { $0 < m.page && !k.pages.contains($0) } } ?? false
            if !stays { session.scheduleCaretMark() }
        }
        selectionPagesShown()
    }

    /// Brings page `i`'s tiles in line with the scale, its content and the
    /// visible rect (no drawing here); drops them when not tiled.
    private func updateTiles(_ i: Int, compileID: Int?) {
        guard let v = pageViews[i] else { return }
        guard tiled, let session, let prepared = session.pages[i] else {
            if v.tiles.source != nil { v.tiles.removeAll() }
            return
        }
        // What the tiles show: the page's content and appearance, and the
        // content of the forms it draws (by hash, not by when they arrived: a
        // form sent again unchanged, or a fallback PDF reloaded at DONE, keeps
        // the tiles and the kept raster).
        let key = (currentHash(i) ?? []) + Self.formKey(prepared, session.forms(forPage: i))
        let pdf = session.pdfFallback[i]
        // A page drawn whole (paths, images, forms, PDF) keeps one full-scale
        // raster per source (EngineV3RasterHolder); only a raster over 1 GiB
        // takes a lower scale (DL3Renderer.tileScale, last resort).
        let drawnWhole = pdf != nil || (!DL3Renderer.tilesByTranslation(prepared) && !DL3Renderer.clipExact(prepared))
        let scale = DL3Renderer.tileScale(widthPt: prepared.widthPt, heightPt: prepared.heightPt, drawnWhole: drawnWhole, pixelsPerPoint: pixelsPerPoint)
        var source = EngineV3TileSource(prepared: prepared, forms: session.forms(forPage: i), pdf: pdf, key: key, pixelsPerPoint: scale,
                                        displayScale: Double(backingScale), screenPixelsPerPoint: pixelsPerPoint, appearance: pageAppearance)
        source.smoothFonts = session.smoothFonts // in `key` already (`currentHash`)
        if pdf != nil {
            // Its raster is light in both appearances: identified without it
            // (but with the font smoothing it was drawn with).
            source.pdfIdentity = [0xFF] + prepared.page.shownHash + (session.smoothFonts ? [1] : [])
        }
        v.tiles.pinching = pinching
        v.tiles.show(source, visible: v.visibleRect, compileID: compileID)
    }

    /// The hashes of the forms `page` draws (nested ones too, as drawn), in order.
    nonisolated static func formKey(_ page: DL3PreparedPage, _ forms: [UInt32: DL3PreparedPage], depth: Int = 0) -> [UInt8] {
        guard depth < 8 else { return [] }
        var out: [UInt8] = []
        for it in page.page.items {
            let id: UInt32
            switch it { case .form(let f, _), .softMask(let f, _): id = f; default: continue }
            withUnsafeBytes(of: id) { out.append(contentsOf: $0) }
            if let f = forms[id] { out += f.page.hash + formKey(f, forms, depth: depth + 1) } else { out.append(0) }
        }
        return out
    }

    private func pageView(_ i: Int) -> EngineV3PageView {
        if let v = pageViews[i] { return v }
        let v = EngineV3PageView(frame: frames[i])
        v.layer?.backgroundColor = pageAppearance.background
        if EngineV3PresentProbe.enabled, let session {
            let s = EngineV3WeakRef(session)
            v.target.enableProbe { c, p in EngineV3Session.onMain { s.value?.latency.presented(commitNs: c, presentedNs: p) } }
        }
        // VoiceOver: a page landmark with its text (EngineV3Accessibility.swift).
        v.owner = self
        v.index = i
        v.tiles.onCommitted = { [weak self] compile, t0, t1 in self?.recordCommit(compileID: compile, page: i, installNs: t0, commitNs: t1) }
        addSubview(v)
        // After it has its superview: the label's place depends on it
        // (EngineV3PageView.layerShownFlipped).
        v.setLabel(number: i + 1, dark: darkGround, contentsScale: backingScale)
        pageViews[i] = v
        return v
    }

    private func currentHash(_ i: Int) -> [UInt8]? {
        guard let session else { return nil }
        let smooth = session.smoothFonts
        if session.pdfFallback[i] != nil { return [0xFF] + Self.contentKey(session.pages[i]?.page.shownHash ?? [], pageAppearance, smoothFonts: smooth) }
        return session.pages[i].map { Self.contentKey($0.page.shownHash, pageAppearance, smoothFonts: smooth) }
    }

    /// What a page bitmap shows: the page's content hash, the appearance and
    /// whether its glyphs were drawn with font smoothing (off: no extra byte,
    /// the key as before the setting existed).
    nonisolated static func contentKey(_ hash: [UInt8], _ a: DL3Appearance, smoothFonts: Bool = false) -> [UInt8] {
        hash + [a == .dark ? 1 : 0] + (smoothFonts ? [1] : [])
    }

    /// Light (the PDF, pixel-exact) or dark (EngineV3's reading mode:
    /// DL3Appearance). Changing it re-draws the pages near the viewport.
    private(set) var pageAppearance: DL3Appearance = .light
    func setAppearance(_ a: DL3Appearance) {
        guard a != pageAppearance else { return }
        pageAppearance = a
        CATransaction.begin(); CATransaction.setDisableActions(true)
        for (i, v) in pageViews {
            v.layer?.backgroundColor = a.background
            v.setLabel(number: i + 1, dark: darkGround, contentsScale: backingScale)
        }
        CATransaction.commit()
        updateVisible()
    }

    /// What the page captions stand on (`PreviewV3Pane.ground`): dark in the
    /// dark appearance as well, where the pages may be white.
    private var darkGround: Bool { pageAppearance == .dark || effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        for (i, v) in pageViews { v.setLabel(number: i + 1, dark: darkGround, contentsScale: backingScale) }
    }

    /// Rasterises page `i` off-main and installs it; `compileID` marks a
    /// keystroke-driven update (latency is stamped at the commit).
    private func raster(_ i: Int, compileID explicit: Int?) {
        guard let session, i < frames.count, let v = pageViews[i] else { return }
        guard let prepared = session.pages[i] else {
            // Instant reopen: the stored bitmap until the compile sends the page.
            guard let url = session.snapshotImageURL(i), v.hashKey != [0xEE] else { return }
            v.hashKey = [0xEE]; v.rasterScale = pixelsPerPoint
            v.showsStored = true
            let target = v.target, ticket = EngineV3LayerTarget.ticket()
            Self.rasterQueue.async {
                guard let img = EngineV3Snapshot.image(url), target.installStored(img, ticket: ticket) != nil else { return }
                EngineV3Session.onMain { [weak self] in self?.session?.noteOpenPixels(current: false) }
            }
            return
        }
        var compileID = explicit ?? pendingCompile[i]
        pendingCompile[i] = nil
        if tiled {
            // The tiles show this compile (their commit is the one stamped);
            // the bitmap below is the backdrop.
            updateTiles(i, compileID: compileID)
            compileID = nil
        } else if v.tiles.source != nil {
            v.tiles.removeAll()
        }
        let forms = session.forms(forPage: i)
        let fallback = session.pdfFallback[i]
        let ppp = wholeScale
        let key = currentHash(i)
        v.generation &+= 1
        v.rasterScale = ppp
        v.hashKey = key
        let target = v.target
        let look = pageAppearance
        let ticket = EngineV3LayerTarget.ticket()
        let smooth = session.smoothFonts
        // Replacing a stored bitmap: it stays dimmed until this one is committed.
        let replacesStored = v.showsStored, generation = v.generation
        // A compile's new content for the caret's page: installed on main
        // with the caret mark worked out from it (as `pageArrived` does).
        let withCaret = compileID != nil && session.rasterPlan.defersInstall(i)
        Self.rasterQueue.async { [weak self] in
            let t0 = MonotonicClock.nowNs()
            let image: AnyObject? = fallback.flatMap { DL3Renderer.rasterizeToSurface(pdfPage: $0, scale: ppp, appearance: look, smoothFonts: smooth) }
                ?? DL3Renderer.rasterizeToSurface(prepared, forms: forms, scale: ppp, appearance: look, smoothFonts: smooth)
            guard let image else { return }
            if withCaret {
                EngineV3Session.onMain { [weak self] in
                    guard let self, let committed = target.install(image, ticket: ticket, alongside: { self.markCaretWithPage() }) else { return }
                    if replacesStored, let v = self.pageViews[i], v.generation == generation { v.showsStored = false }
                    if let compileID { self.recordCommit(compileID: compileID, page: i, installNs: t0, commitNs: committed) }
                }
                return
            }
            // Installed from this queue (the target is thread-safe); the main
            // thread only records it.
            guard let committed = target.install(image, ticket: ticket) else { return }
            if replacesStored {
                EngineV3Session.onMain { [weak self] in
                    if let v = self?.pageViews[i], v.generation == generation { v.showsStored = false }
                }
            }
            EngineV3Session.onMain {
                guard let self, let compileID else { return }
                self.recordCommit(compileID: compileID, page: i, installNs: t0, commitNs: committed)
            }
        }
    }

    /// Latency bookkeeping for a keystroke's page, on main after the fact.
    private func recordCommit(compileID: Int, page i: Int, installNs: UInt64, commitNs: UInt64) {
        guard let session else { return }
        session.noteOpenPixels(current: true)
        session.latency.committed(compile: compileID, page: i, at: commitNs, installNs: installNs)
        if session.latency.wantsVsync { armVsync() }
    }

    /// The next display-link frame after a commit: the frame that shows it.
    private func armVsync() {
        if link == nil {
            let l = displayLink(target: EngineV3WeakLinkTarget(self) { $0.frameTick($1) }, selector: #selector(EngineV3WeakLinkTarget.tick(_:)))
            l.add(to: .main, forMode: .common)
            link = l
        }
        link?.isPaused = false
    }

    private func frameTick(_ l: CADisplayLink) {
        // CADisplayLink times are CACurrentMediaTime(): mach absolute time, the same clock.
        session?.latency.vsync(targetNs: UInt64(l.targetTimestamp * 1e9))
        l.isPaused = true
    }

    // MARK: session notifications (main thread)

    /// A keystroke's compile was sent: keep the display at its fastest rate.
    func keystroke() { boost.keystroke() }
    var boostFrameNs: UInt64 { boost.frameNs }

    /// Returns whether the page is on screen (and so will be committed).
    /// `image`: the bitmap the reader thread already drew for it, if any.
    @discardableResult
    func pageArrived(_ i: Int, changed: Bool, compileID: Int, image: EngineV3Raster? = nil) -> Bool {
        if changed { pendingCompile[i] = compileID; pageViews[i]?.axContentChanged(); selectionPagesChanged(moved: false) }
        // Its link borders, whether or not its pixels changed: they are not
        // in the content hash (a `linkbordercolor` edit changes them alone).
        pageViews[i]?.showLinkBorders(session?.pages[i]?.page, appearance: pageAppearance)
        var image = image
        var redraw = false
        if let drawn = image, let session, drawn.smoothFonts != session.smoothFonts {
            // Drawn on the reader thread with the old font-smoothing setting
            // (the toggle flipped mid-raster): not used. The ordinary path
            // below still relayouts a page whose size changed and undims it,
            // and redraws it with the current setting.
            image = nil
            redraw = true
        }
        if let image, !tiled, i < frames.count, let v = pageViews[i], image.pixelsPerPoint == pixelsPerPoint,
           session?.pdfFallback[i] == nil, (frames[i].width - CGFloat((session?.pages[i]?.widthPt ?? 0) * scale)).magnitude <= 0.5 {
            // Drawn (and, normally, already installed) on the reader thread at
            // the scale on screen.
            v.generation &+= 1
            v.rasterScale = image.pixelsPerPoint
            v.hashKey = image.hash
            let compile = pendingCompile.removeValue(forKey: i)
            let t0 = MonotonicClock.nowNs()
            // Left to main (the caret's page): the mark is worked out from
            // the page and committed with its bitmap.
            let committed = image.committedNs ?? v.target.install(image.image, ticket: image.ticket, alongside: { markCaretWithPage() })
            // The compile's bitmap is on the layer now (or a newer one is): undim after it, never before.
            v.showsStored = false
            v.setStale(false)
            if changed, let compile, let committed { recordCommit(compileID: compile, page: i, installNs: image.committedNs == nil ? t0 : image.installNs, commitNs: committed) }
            return frames[i].intersects(visibleRect)
        }
        if i >= frames.count || (frames[i].width - CGFloat((session?.pages[i]?.widthPt ?? 0) * scale)).magnitude > 0.5 {
            // Laid out once at the end of the drain (`flushLayout`), for every
            // page that arrived in it; whether it is on screen is known then.
            layoutPending = true
            if changed { arrivedBeforeLayout[i] = compileID }
            return true
        }
        // Rastered by the relayout — except a refused raster, which is redrawn below.
        if pendingCompile[i] == nil, !redraw { return i < frames.count && frames[i].intersects(visibleRect) }
        if i < frames.count, pageViews[i] == nil, frames[i].intersects(visibleRect.insetBy(dx: 0, dy: -visibleRect.height)) {
            updateVisible() // the page is near the viewport but has no view yet: make it (and raster it)
            if pendingCompile[i] == nil { return frames[i].intersects(visibleRect) }
        }
        guard i < frames.count, pageViews[i] != nil else { pendingCompile[i] = nil; return false }
        pageViews[i]?.setStale(false)
        if redraw || changed || pageViews[i]?.hashKey != currentHash(i) || pageViews[i]?.rasterScale != wholeScale {
            raster(i, compileID: nil)
            return frames[i].intersects(visibleRect)
        }
        pendingCompile[i] = nil
        return false
    }

    /// A page arrived past the laid-out ones (or resized): lay out at the
    /// end of the drain (`EngineV3Session.flushEvents`).
    private var layoutPending = false
    /// The changed pages that waited for that layout, with their compile.
    private var arrivedBeforeLayout: [Int: Int] = [:]

    /// The layout the drain's pages need, once; a changed page that turned
    /// out off screen is reported so (its keystroke sample is not waited for).
    func flushLayout() {
        if !layoutPending, missesVisiblePages { updateVisible() } // a compile repaints a pane left blank (#2598)
        guard layoutPending else { return }
        layoutPending = false
        relayout()
        let arrived = arrivedBeforeLayout
        arrivedBeforeLayout = [:]
        for (i, compile) in arrived {
            if pageViews[i] == nil { pendingCompile[i] = nil }
            if !isOnScreen(page: i) { session?.latency.offscreen(compile: compile, retracted: true) }
        }
    }

    /// Whether page `i` is laid out and intersects the visible rect.
    func isOnScreen(page i: Int) -> Bool { i >= 0 && i < frames.count && frames[i].intersects(visibleRect) }

    func formArrived(_ id: UInt32) {
        guard let session else { return }
        // (a page holding an older run's forms does not draw this one)
        for (i, _) in pageViews where !session.holdsForms(page: i) {
            if session.pages[i]?.page.items.contains(where: { switch $0 { case .form(let f, _), .softMask(let f, _): f == id; default: false } }) == true {
                raster(i, compileID: nil)
            }
        }
    }

    /// Drops every page's tiles: their queued jobs skip undrawn and their
    /// kept rasters are freed (the session stopped).
    func dropAllTiles() { for v in pageViews.values { v.tiles.removeAll() } }

    /// Page views held now (tests, the scroll bench).
    var heldPageViews: [Int: EngineV3PageView] { pageViews }

    /// The page and page point (bp from the top-left) at a document point
    /// (tests: the pinch's fixed point).
    func pagePoint(at p: CGPoint) -> (page: Int, point: CGPoint)? {
        guard let i = frames.firstIndex(where: { $0.contains(p) }) else { return nil }
        return (i, CGPoint(x: (p.x - frames[i].minX) / scale, y: (p.y - frames[i].minY) / scale))
    }

    /// Bitmap bytes held: page bitmaps (backdrops when tiled) and tiles.
    var retainedBytes: Int {
        pageViews.values.reduce(0) { sum, v in
            var own = 0
            if let c = v.layer?.contents {
                if CFGetTypeID(c as CFTypeRef) == IOSurfaceGetTypeID() { own = (c as! IOSurface).allocationSize }
                else { let i = c as! CGImage; own = i.bytesPerRow * i.height }
            }
            return sum + own + v.tiles.retainedBytes
        }
    }

    /// Visible tiles not yet up, over the pages on screen.
    var missingVisibleTiles: Int { pageViews.values.reduce(0) { $0 + $1.tiles.missingVisible($1.visibleRect) } }

    /// Scrolls so page `i`'s top edge is at the top of the pane, with half
    /// the gap above it and nothing of the page before (evidence captures,
    /// `EngineV3PageCapture`); false when there is no such page. The last
    /// pages stop where the document ends.
    @discardableResult
    func scrollToPage(_ i: Int) -> Bool {
        guard i >= 0, i < frames.count, let scroll = enclosingScrollView else { return false }
        let clip = scroll.contentView
        let y = min(max(0, frames[i].minY - (i == 0 ? margin : gap / 2)), max(0, bounds.height - clip.bounds.height))
        clip.scroll(to: CGPoint(x: clip.bounds.minX, y: y))
        scroll.reflectScrolledClipView(clip)
        updateVisible()
        return true
    }

    /// Whether page `i` is held with a bitmap of its current content (not a
    /// stored page, not stale, drawn for the content it has now).
    func pageShowsCurrent(_ i: Int) -> Bool {
        guard let session, let v = pageViews[i], !v.showsStored, !session.stale.contains(i),
              let key = currentHash(i), v.hashKey == key else { return false }
        return v.layer?.contents != nil
    }

    /// The bitmap on screen for page `i` (evidence and tests).
    func installedImage(_ i: Int) -> CGImage? {
        guard let c = pageViews[i]?.layer?.contents else { return nil }
        if CFGetTypeID(c as CFTypeRef) == IOSurfaceGetTypeID() { return DL3Renderer.image(of: c as! IOSurface) }
        return (c as! CGImage)
    }

    /// The snapshot was dropped: stored bitmaps come off their pages.
    func dropStored() {
        for (_, v) in pageViews where v.showsStored {
            v.target.clearStored(ticket: EngineV3LayerTarget.ticket())
            v.hashKey = nil
            v.showsStored = false
        }
    }

    func staleChanged() {
        guard let session else { return }
        for (i, v) in pageViews { v.setStale(session.stale.contains(i)) }
    }

    /// Settings > "Smooth fonts in preview" changed: every page bitmap held
    /// was drawn the other way (its `contentKey` no longer matches), so each
    /// is redrawn (`updateVisible`).
    func fontSmoothingChanged() {
        for v in pageViews.values { v.rasterScale = 0 }
        updateVisible()
    }

    func fallbacksChanged(_ indexes: [Int]) {
        for i in indexes where pageViews[i] != nil { raster(i, compileID: nil) }
    }
}
