import AppKit
import PDFKit
import SwiftUI
import FlashTeXEditorCore

/// View › Present (⌃⌘P): the document's PDF as slides. The audience's window
/// fills a screen with one page at a time; the speaker's window shows that
/// page, the next one, the document's `\note`s for it and a clock.
///
/// - The slides are the bytes Export PDF… writes, made when the show starts,
///   so what is projected is what pdflatex would give. Edits made during the
///   show appear the next time it starts.
/// - With two displays the audience gets the one FlashTeX is not on, and
///   S (or the button) swaps them; with one, the slides fill it and S
///   brings the speaker's window over them and back.
/// - The keys, the clock and which notes belong to which page are
///   FlashTeXEditorCore's (SlideShow, SlideNotes), tested headlessly.
///
/// One show at a time for the whole app.
@Observable
@MainActor
final class Presentation {
    static let shared = Presentation()

    /// What is being shown.
    struct Deck {
        var title: String
        var pdf: PDFDocument
        /// The `\note`s of each page, read from the source.
        var notes: [[String]]
        /// Set when half of every page is notes (`show notes on second screen`).
        var notesSide: SlideShow.NotesSide?

        @MainActor func page(_ i: Int) -> PDFPage? { i >= 0 && i < pdf.pageCount ? pdf.page(at: i) : nil }
    }

    private(set) var show: SlideShow?
    private(set) var deck: Deck?
    /// The export that makes the slides is running.
    private(set) var preparing = false
    /// The speaker's window is on a display of its own.
    private(set) var twoDisplays = false

    @ObservationIgnored private var audience: PresentationWindow?
    @ObservationIgnored private var speaker: PresentationWindow?
    @ObservationIgnored private weak var home: NSWindow?
    @ObservationIgnored private var swapped = false
    @ObservationIgnored private var speakerShown = false
    @ObservationIgnored private var savedOptions: NSApplication.PresentationOptions = []
    @ObservationIgnored private var awake: NSObjectProtocol?
    @ObservationIgnored private var observers: [NSObjectProtocol] = []

    static func now() -> TimeInterval { Date().timeIntervalSinceReferenceDate }

    // MARK: starting

    /// The menu commands: makes the PDF and starts the show at `page`. A
    /// refusal (no pages, the engine not ready) is said as Export says it.
    func present(_ model: ShellModel, at page: Int = 0) {
        guard show == nil, !preparing else { return }
        Task { @MainActor in
            if let why = await self.start(model, at: page) { model.captureNote = why }
        }
    }

    /// Returns why the show did not start, or nil.
    func start(_ model: ShellModel, at page: Int = 0, inWindows: Bool = true) async -> String? {
        guard show == nil, !preparing else { return "A presentation is already running." }
        if let why = model.engineV3.exportRefusal() { return why }
        preparing = true
        defer { preparing = false }
        model.captureNote = "Preparing the slides…"
        let data: Data
        switch await model.engineV3.export(model: model) {
        case .success(let d): data = d
        case .failure(.cancelled): return "Presenting cancelled."
        case .failure(.refused(let why)), .failure(.failed(let why)): return "Nothing to present: \(why)"
        }
        guard let pdf = PDFDocument(data: data), pdf.pageCount > 0 else { return "Nothing to present: the PDF has no pages." }
        let read = await ProjectSearchSources.collectOffMain(root: model.project.projectRoot, open: model.projectSearchOpenSources())
        let notes = SlideNotes.notes(pageCount: pdf.pageCount, marks: model.engineV3.slideMarks(pageCount: pdf.pageCount),
                                     groups: model.engineV3.slideFramePages(), sources: read.sources)
        let size = pdf.page(at: 0).map { SlideView.size(of: $0) } ?? .zero
        let side = read.sources.lazy.compactMap { SlideShow.notesSide(in: $0.text) }.first.flatMap { $0.fits(size) ? $0 : nil }
        model.captureNote = "Presenting \(pdf.pageCount) slide\(pdf.pageCount == 1 ? "" : "s"). Esc ends the show."
        begin(Deck(title: PrintController.documentName(from: model), pdf: pdf, notes: notes, notesSide: side), at: page, inWindows: inWindows)
        return nil
    }

    /// Starts showing `deck`. `inWindows: false` keeps the state only (tests).
    func begin(_ deck: Deck, at page: Int = 0, inWindows: Bool = true) {
        self.deck = deck
        show = SlideShow(count: deck.pdf.pageCount, startingAt: page, now: Self.now())
        swapped = false
        speakerShown = false
        guard inWindows else { return }
        home = NSApp.keyWindow ?? NSApp.mainWindow
        let audience = makeWindow([.borderless], title: "Slides", AudienceView(talk: self))
        audience.backgroundColor = .black
        self.audience = audience
        speaker = makeWindow([.borderless], title: "Speaker View", SpeakerView(talk: self))
        savedOptions = NSApp.presentationOptions
        NSApp.presentationOptions = [.autoHideDock, .autoHideMenuBar]
        awake = ProcessInfo.processInfo.beginActivity(options: [.userInitiated, .idleDisplaySleepDisabled], reason: "Presenting slides")
        observers = [NotificationCenter.default.addObserver(forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.place() } // a projector plugged in or gone
        }]
        place()
        announce()
    }

    private func makeWindow<V: View>(_ style: NSWindow.StyleMask, title: String, _ view: V) -> PresentationWindow {
        let w = PresentationWindow(contentRect: NSRect(x: 0, y: 0, width: 960, height: 600), styleMask: style, backing: .buffered, defer: false)
        w.isReleasedWhenClosed = false
        w.title = title
        w.collectionBehavior = [.fullScreenAuxiliary, .moveToActiveSpace]
        w.isMovable = false
        w.animationBehavior = .none
        w.contentView = NSHostingView(rootView: view)
        return w
    }

    // MARK: displays

    /// The display of the slides and of the speaker's window: the audience
    /// gets the first one FlashTeX is not on (the other way round when
    /// `swapped`). Indexes into `count` displays; the same one for both when
    /// there is only one.
    nonisolated static func displays(count: Int, home: Int, swapped: Bool) -> (audience: Int, speaker: Int) {
        guard count > 1, let other = (0..<count).first(where: { $0 != home }) else { return (home, home) }
        return swapped ? (home, other) : (other, home)
    }

    private func place() {
        guard let audience, let speaker else { return }
        let screens = NSScreen.screens
        guard !screens.isEmpty else { return }
        let homeIndex = (home?.screen).flatMap { s in screens.firstIndex { $0 === s || $0.frame == s.frame } } ?? 0
        let on = Self.displays(count: screens.count, home: homeIndex, swapped: swapped)
        twoDisplays = on.audience != on.speaker
        audience.setFrame(screens[on.audience].frame, display: true)
        speaker.setFrame(screens[on.speaker].frame, display: true)
        if twoDisplays || speakerShown {
            audience.orderFront(nil)
            speaker.makeKeyAndOrderFront(nil)
        } else {
            speaker.orderOut(nil)
            audience.makeKeyAndOrderFront(nil)
        }
        NSCursor.setHiddenUntilMouseMoves(true)
    }

    /// S: swaps two displays, or shows and hides the speaker's window on one.
    func toggleSpeaker() {
        guard show != nil else { return }
        if twoDisplays { swapped.toggle() } else { speakerShown.toggle() }
        place()
    }

    // MARK: moving

    func perform(_ action: SlideShow.Action) {
        guard var s = show else { return }
        let before = s.index
        s.perform(action, now: Self.now())
        if s.ended { end(); return }
        show = s
        if s.index != before { announce() }
    }

    func end() {
        guard show != nil else { return }
        show = nil
        deck = nil
        for o in observers { NotificationCenter.default.removeObserver(o) }
        observers = []
        if let awake { ProcessInfo.processInfo.endActivity(awake); self.awake = nil }
        guard audience != nil else { return }
        NSApp.presentationOptions = savedOptions
        audience?.close()
        speaker?.close()
        audience = nil
        speaker = nil
        home?.makeKeyAndOrderFront(nil)
    }

    /// A key pressed in either window; false when the show does not use it.
    func key(_ event: NSEvent) -> Bool {
        guard show != nil else { return false }
        let modifiers = event.modifierFlags.intersection([.command, .control, .option, .shift])
        if modifiers.isEmpty, event.charactersIgnoringModifiers?.lowercased() == "s" {
            if !event.isARepeat { toggleSpeaker() }
            return true
        }
        guard let action = Self.action(keyCode: event.keyCode, characters: event.charactersIgnoringModifiers ?? "", modifiers: modifiers) else { return false }
        // Held down, only the moves repeat.
        if event.isARepeat, action != .next, action != .previous { return true }
        NSCursor.setHiddenUntilMouseMoves(true)
        perform(action)
        return true
    }

    /// What a key does. Page Up, Page Down, `.` and `b` are what presentation
    /// remotes send. A key with ⌘, ⌃ or ⌥ is a menu's, not the show's.
    nonisolated static func action(keyCode: UInt16, characters: String, modifiers: NSEvent.ModifierFlags) -> SlideShow.Action? {
        guard modifiers.isDisjoint(with: [.command, .control, .option]) else { return nil }
        let shift = modifiers.contains(.shift)
        switch keyCode {
        case 124, 125, 121: return .next // → ↓ Page Down
        case 123, 126, 116, 51: return .previous // ← ↑ Page Up, Delete
        case 49: return shift ? .previous : .next // Space
        case 36, 76: return .enter // Return, Enter
        case 53: return .cancel // Esc
        case 115: return .first // Home
        case 119: return .last // End
        default: break
        }
        if characters.count == 1, let c = characters.first, c.isASCII, let d = c.wholeNumberValue { return .digit(d) }
        switch characters.lowercased() {
        case "b", ".": return .black
        case "w", ",": return .white
        case "t": return .pauseClock
        case "r": return .resetClock
        default: return nil
        }
    }

    // MARK: words

    var position: String { show.map { "Slide \($0.index + 1) of \($0.count)" } ?? "" }

    /// The current page's notes, one paragraph each; "" with none.
    var notesText: String {
        guard let show, let deck, deck.notes.indices.contains(show.index) else { return "" }
        return deck.notes[show.index].joined(separator: "\n\n")
    }

    private func announce() {
        guard audience != nil else { return }
        NSAccessibility.post(element: NSApp as Any, notification: .announcementRequested, userInfo: [
            .announcement: position, .priority: NSAccessibilityPriorityLevel.high.rawValue,
        ])
    }
}

/// A window of the show: borderless windows do not become key on their own,
/// and the show's keys work whatever is focused in it.
final class PresentationWindow: NSWindow {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { true }

    override func sendEvent(_ event: NSEvent) {
        if event.type == .keyDown, Presentation.shared.key(event) { return }
        super.sendEvent(event)
    }
}

// MARK: - what the engine knows about the slides

extension EngineV3Session {
    /// For each page, how many of its glyphs come from each source line
    /// (`SlideNotes.notes`). Empty when the preview does not show the
    /// `pageCount` pages the PDF has (a chapter in focus, a newer compile).
    func slideMarks(pageCount: Int) -> [Int: [SlideNotes.Mark: Int]] {
        guard self.pageCount == pageCount else { return [:] }
        var out: [Int: [SlideNotes.Mark: Int]] = [:]
        for (i, prepared) in pages {
            var bySpan: [UInt32: Int] = [:]
            var span: UInt32 = 0
            for item in prepared.page.items {
                switch item {
                case .span(let s): span = s
                case .glyph: bySpan[span, default: 0] += 1
                default: break
                }
            }
            var marks: [SlideNotes.Mark: Int] = [:]
            for (s, n) in bySpan {
                guard let at = sourceMap.location(of: s), let path = projectPath(ofEngineFile: at.path) else { continue }
                marks[SlideNotes.Mark(path: path, line: at.line), default: 0] += n
            }
            out[i] = marks
        }
        return out
    }

    /// The page ranges of beamer's frames, from the `.nav` file of the last compile.
    func slideFramePages() -> [ClosedRange<Int>] {
        guard let dir = outputDirectory else { return [] }
        let job = (mainFile as NSString).lastPathComponent.replacingOccurrences(of: ".tex", with: "")
        guard let data = try? Data(contentsOf: dir.appendingPathComponent(job + ".nav")) else { return [] }
        return SlideNotes.framePages(nav: String(decoding: data, as: UTF8.self))
    }
}

// MARK: - drawing a page

/// One page of the PDF (or the slide or notes half of it) as large as fits,
/// centred on black. Drawn as vectors at the display's own resolution.
final class SlideView: NSView {
    enum Part: Equatable { case slide, notes }

    var page: PDFPage? { didSet { if page !== oldValue { needsDisplay = true } } }
    var side: SlideShow.NotesSide? { didSet { if side != oldValue { needsDisplay = true } } }
    var part: Part = .slide { didSet { if part != oldValue { needsDisplay = true } } }
    var blank: SlideShow.Blank = .none { didSet { if blank != oldValue { needsDisplay = true } } }
    /// A click (next) or a right click (previous); nil ignores the mouse.
    var onClick: ((SlideShow.Action) -> Void)?

    override var isOpaque: Bool { true }
    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    override func mouseDown(with event: NSEvent) { if let onClick { onClick(.next) } else { super.mouseDown(with: event) } }
    override func rightMouseDown(with event: NSEvent) { if let onClick { onClick(.previous) } else { super.rightMouseDown(with: event) } }

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        needsDisplay = true
    }

    /// The page as shown: its crop box, turned by the page's rotation.
    static func size(of page: PDFPage) -> CGSize {
        let box = page.bounds(for: .cropBox).size
        return page.rotation % 180 == 0 ? box : CGSize(width: box.height, height: box.width)
    }

    /// Where `size` fits in `area`, centred.
    nonisolated static func fit(_ size: CGSize, in area: CGRect) -> CGRect {
        guard size.width > 0, size.height > 0, area.width > 0, area.height > 0 else { return .zero }
        let s = min(area.width / size.width, area.height / size.height)
        let w = size.width * s, h = size.height * s
        return CGRect(x: area.midX - w / 2, y: area.midY - h / 2, width: w, height: h)
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        (blank == .white ? NSColor.white : NSColor.black).setFill()
        bounds.fill()
        guard blank == .none, let page else { return }
        let whole = CGRect(origin: .zero, size: Self.size(of: page))
        let halves = side?.parts(of: whole)
        let shown = part == .slide ? (halves?.slide ?? whole) : (halves?.notes ?? whole)
        // Below a display's notch.
        var area = bounds
        area.size.height -= safeAreaInsets.top
        let target = Self.fit(shown.size, in: area)
        guard target.width > 0 else { return }
        ctx.saveGState()
        ctx.clip(to: target)
        NSColor.white.setFill()
        target.fill()
        ctx.translateBy(x: target.minX, y: target.minY)
        ctx.scaleBy(x: target.width / shown.width, y: target.height / shown.height)
        ctx.translateBy(x: -shown.minX, y: -shown.minY)
        page.draw(with: .cropBox, to: ctx)
        ctx.restoreGState()
    }
}

struct SlidePage: NSViewRepresentable {
    let page: PDFPage?
    var side: SlideShow.NotesSide?
    var part: SlideView.Part = .slide
    var blank: SlideShow.Blank = .none
    var onClick: ((SlideShow.Action) -> Void)?

    func makeNSView(context: Context) -> SlideView { SlideView() }

    func updateNSView(_ view: SlideView, context: Context) {
        view.page = page
        view.side = side
        view.part = part
        view.blank = blank
        view.onClick = onClick
    }
}

// MARK: - the audience

struct AudienceView: View {
    let talk: Presentation

    var body: some View {
        ZStack {
            Color.black
            if let show = talk.show, let deck = talk.deck {
                SlidePage(page: deck.page(show.index), side: deck.notesSide, blank: show.blank, onClick: { talk.perform($0) })
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(talk.position)
                    .accessibilityValue(show.blank == .none ? (deck.page(show.index)?.string ?? "") : "Blank screen")
                    .accessibilityAddTraits(.isImage)
            }
        }
        .ignoresSafeArea()
    }
}

// MARK: - the speaker

struct SpeakerView: View {
    let talk: Presentation

    var body: some View {
        Group {
            if let show = talk.show, let deck = talk.deck {
                VStack(spacing: DS.Space.l) {
                    header(show, deck)
                    HStack(alignment: .top, spacing: DS.Space.xl) {
                        SlidePage(page: deck.page(show.index), side: deck.notesSide, onClick: { talk.perform($0) })
                            .overlay(alignment: .top) { blankNote(show) }
                            .accessibilityElement(children: .ignore)
                            .accessibilityLabel("Current slide, \(show.index + 1) of \(show.count)")
                        SlidePage(page: show.nextIndex.flatMap { deck.page($0) }, side: deck.notesSide)
                            .overlay { if show.nextIndex == nil { Text("Last slide").font(DS.Fonts.speakerNotes).foregroundStyle(DS.Colors.textSecondary) } }
                            .containerRelativeFrame(.horizontal) { width, _ in width * 0.34 }
                            .accessibilityElement(children: .ignore)
                            .accessibilityLabel(show.nextIndex.map { "Next slide, \($0 + 1)" } ?? "This is the last slide")
                    }
                    notes(show, deck)
                        .containerRelativeFrame(.vertical) { height, _ in height * 0.3 }
                    controls(show)
                }
                .padding(DS.Space.xxl)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(DS.Colors.surfacePrimary)
        .preferredColorScheme(.dark)
    }

    private func header(_ show: SlideShow, _ deck: Presentation.Deck) -> some View {
        HStack(alignment: .firstTextBaseline) {
            Text("\(show.index + 1) / \(show.count)").font(DS.Fonts.speakerClock)
                .accessibilityLabel(talk.position)
            if !show.typed.isEmpty {
                Text("Go to \(show.typed) (Return)").font(DS.Fonts.speakerNotes).foregroundStyle(DS.Colors.textSecondary)
            }
            Spacer()
            Text(deck.title).font(DS.Fonts.base).foregroundStyle(DS.Colors.textSecondary)
            Spacer()
            TimelineView(.periodic(from: Date(), by: 1)) { _ in
                Text(SlideShow.Clock.text(show.clock.elapsed(now: Presentation.now())))
                    .font(DS.Fonts.speakerClock)
                    .foregroundStyle(show.clock.isPaused ? DS.Colors.textTertiary : DS.Colors.textPrimary)
                    .accessibilityLabel("Time presented")
            }
        }
        .foregroundStyle(DS.Colors.textPrimary)
    }

    @ViewBuilder private func blankNote(_ show: SlideShow) -> some View {
        if show.blank != .none {
            Text("The audience sees a \(show.blank == .black ? "black" : "white") screen")
                .font(DS.Fonts.base).foregroundStyle(DS.Colors.textPrimary)
                .padding(DS.Space.m)
                .background(DS.Colors.surfaceRaised)
        }
    }

    @ViewBuilder private func notes(_ show: SlideShow, _ deck: Presentation.Deck) -> some View {
        if deck.notesSide != nil {
            SlidePage(page: deck.page(show.index), side: deck.notesSide, part: .notes)
                .accessibilityLabel("Notes for this slide")
        } else {
            ScrollView {
                Text(talk.notesText.isEmpty ? "No \\note for this slide." : talk.notesText)
                    .font(DS.Fonts.speakerNotes)
                    .foregroundStyle(talk.notesText.isEmpty ? DS.Colors.textTertiary : DS.Colors.textPrimary)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .id(show.index) // each slide's notes start at their top
            .accessibilityLabel("Notes for this slide")
        }
    }

    private func controls(_ show: SlideShow) -> some View {
        HStack(spacing: DS.Space.m) {
            Button("Previous") { talk.perform(.previous) }.disabled(show.index == 0)
            Button("Next") { talk.perform(.next) }.disabled(show.nextIndex == nil && show.blank == .none)
            Button(show.blank == .none ? "Black Screen" : "Show Slide") { talk.perform(show.blank == .none ? .black : .previous) }
                .help("B")
            Spacer()
            Button(show.clock.isPaused ? "Resume Clock" : "Pause Clock") { talk.perform(.pauseClock) }.help("T")
            Button("Reset Clock") { talk.perform(.resetClock) }.help("R")
            Button(talk.twoDisplays ? "Swap Displays" : "Show Slides") { talk.toggleSpeaker() }.help("S")
            Button("End Show") { talk.end() }.help("Esc")
        }
        .font(DS.Fonts.base)
    }
}
