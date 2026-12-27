import AppKit
import XCTest
import FlashTeXDisplayListV3
import FlashTeXPreviewV3
import HostedWindows
@testable import FlashTeXMac

/// Stale means "this page still shows old text" and nothing else (DESIGN.md
/// §5.4, decision of 2026-12-26). The host's `PAGES` also lists pages it has
/// just sent as stale, while a later pass may refine them: the edited page of
/// a long book was dimmed with an orange border for seconds after each pause
/// in typing, although it showed the new text.
///
/// `lastKeys` is the host's side of two keys as recorded (Infinite Descent,
/// 592 pages, the edited page 432; output beside the project as in the app).
/// The pages are blank ones: only the order of the messages matters here.
@MainActor
final class EngineV3NewTextPagesTests: XCTestCase {
    static let cache = FileManager.default.temporaryDirectory.appendingPathComponent("engine-v3-new-text-\(getpid())")
    private var env = EnvironmentOverride()

    override func setUpWithError() throws {
        OwnerStateGuard.install()
        env.set("FLASHTEX_V3_CACHE", Self.cache.path)
        env.set("FLASHTEX_HOST", "none")
        env.set("FLASHTEX_BUNDLE_LOCK", "/nonexistent/flashtex-bundle.lock")
        env.set("FLASHTEX_BUNDLE_DIGEST", "")
    }

    override func tearDownWithError() throws {
        env.restore()
        try? FileManager.default.removeItem(at: Self.cache)
    }

    // MARK: the recorded messages

    enum Message {
        case started(Int, tools: Bool = false, keep: Bool = true)
        /// PAGE frames of compile `for`, these 0-based pages in order.
        case page(ClosedRange<Int>, for: Int)
        /// PAGES: pages before `stale` are current, `stale` and those after it stale.
        case pages(Int, count: Int, stale: Int)
        case done(Int, status: String, pages: Int? = nil, mode: String = "incremental")
        /// TOOL `settled`: no tool is due any more.
        case settled(Int)
    }

    static let count = 592, edited = 431
    static let lastKeys: [Message] = [
        .started(17), .page(431 ... 431, for: 17), .pages(17, count: 434, stale: 431), .done(17, status: "cancelled"),
        .started(18), .page(431 ... 431, for: 18), .pages(18, count: 434, stale: 431), // 26 ms after STARTED
        .page(432 ... 445, for: 18), .pages(18, count: 446, stale: 431), // 1.4 s
        .page(446 ... 591, for: 18), .pages(18, count: 592, stale: 431), .done(18, status: "error", pages: 592), // 7.2 s
    ]

    private static func page(_ index: Int, compile: Int) -> DL3PreparedPage {
        var p = DL3Page(kind: .page, index: UInt32(index))
        p.width = 612 * 65536; p.height = 792 * 65536; p.box = [0, 0, 612, 792]
        p.hash = [UInt8](repeating: 0, count: 32)
        withUnsafeBytes(of: UInt64(index) << 32 | UInt64(compile)) { p.hash.replaceSubrange(0 ..< 8, with: $0) }
        return DL3PreparedPage(page: p, fonts: [:], images: [:])
    }

    /// Hands `messages` to the session one at a time, `each` after every one.
    private func replay(_ messages: [Message], to s: EngineV3Session, each: (String) -> Void = { _ in }) {
        for m in messages {
            switch m {
            case .started(let id, let tools, let keep):
                var j: [String: DL3JSON] = ["id": .int(Int64(id)), "keep": .bool(keep)]
                if tools { j["cause"] = .string("tools") }
                s.handle(.started(.object(j)))
                each("STARTED \(id)")
            case .page(let range, let id):
                for i in range {
                    s.handle(.page(Self.page(i, compile: id), compileID: id, timing: .init(), image: nil))
                    each("PAGE \(i) of \(id)")
                }
            case .pages(let id, let count, let stale):
                func ranges(_ lo: Int, _ hi: Int) -> DL3JSON { .array(lo <= hi ? [.array([.int(Int64(lo)), .int(Int64(hi))])] : []) }
                s.handle(.pages(.object(["id": .int(Int64(id)), "count": .int(Int64(count)), "complete": .bool(false),
                                         "current": ranges(0, stale - 1), "stale": ranges(stale, count - 1)])))
                each("PAGES \(count) of \(id)")
            case .done(let id, let status, let pages, let mode):
                var j: [String: DL3JSON] = ["id": .int(Int64(id)), "status": .string(status), "mode": .string(mode)]
                if let pages { j["pages"] = .int(Int64(pages)) }
                s.handle(.done(.object(j), compileID: id))
                each("DONE \(id)")
            case .settled(let id):
                s.handle(.tool(.object(["id": .int(Int64(id)), "event": .string("settled")])))
                each("settled \(id)")
            }
        }
    }

    /// A session with every page of the book on it, all current.
    private func book() -> ShellModel {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: "\\documentclass{article}\n\\begin{document}\nHello.\n\\end{document}\n", named: "main.tex")
        model.engineV3Enabled = true
        replay([.started(1), .page(0 ... Self.count - 1, for: 1), .done(1, status: "ok", pages: Self.count)], to: model.engineV3)
        XCTAssertEqual(model.engineV3.pageCount, Self.count)
        XCTAssertEqual(model.engineV3.stale, [])
        return model
    }

    // MARK: the rule

    /// The report: the edited page, on screen, never looks out of date once
    /// the newest compile has sent it, through to the end of the run.
    func testTheEditedPageNeverLooksOldOnceItWasSent() throws {
        let model = book()
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 800), styleMask: [.titled, .resizable])
        window.isReleasedWhenClosed = false
        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 600, height: 800))
        let pane = EngineV3PagesView(session: s)
        scroll.documentView = pane
        window.contentView = scroll
        s.view = pane
        defer { s.view = nil; window.contentView = nil }
        pane.relayout()
        XCTAssertTrue(pane.scrollToPage(Self.edited))
        let view = try XCTUnwrap(pane.heldPageView(Self.edited))
        view.dimsStale = true
        view.dimDelay = nil // (any mark shows at once: a flicker is seen too)

        var old: [String] = []
        replay(Self.lastKeys, to: s) { after in
            if s.stale.contains(Self.edited) || view.axStale || view.showsStaleLook || view.layer?.opacity != 1 { old.append(after) }
        }
        XCTAssertEqual(old, [], "page 432 has the new text from its first PAGE on")
        XCTAssertEqual(s.stale, [])
    }

    /// Only pages not sent yet for the newest edit are marked, and counted
    /// (`staleCount`: the status line's "N stale pages").
    func testOnlyPagesNotYetSentAreCountedAsStale() {
        let model = book()
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        var seen: [String: Set<Int>] = [:]
        replay(Self.lastKeys, to: s) { after in
            seen[after] = s.stale
            XCTAssertEqual(s.staleCount, s.stale.count, after)
        }
        XCTAssertEqual(seen["PAGES 434 of 18"], [432, 433], "the pages after the edited one still show the old text")
        XCTAssertEqual(seen["PAGE 432 of 18"], [433])
        XCTAssertEqual(seen["PAGES 446 of 18"], [], "every page listed has been sent")
        XCTAssertEqual(seen["PAGES 592 of 18"], [])
    }

    /// A new key: nothing changes at its STARTED; the pages sent for the last
    /// edit are old again from the edited page on, once the host lists them.
    func testAPageOfThePreviousEditIsOldAgainWhenTheHostListsIt() {
        let model = book()
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        replay([.started(17), .page(431 ... 433, for: 17), .pages(17, count: 434, stale: 431), .done(17, status: "cancelled")], to: s)
        XCTAssertEqual(s.stale, [], "all three were sent for this edit")
        replay([.started(18)], to: s)
        XCTAssertEqual(s.stale, [], "no flicker while the next key's page is on its way")
        replay([.page(431 ... 431, for: 18), .pages(18, count: 434, stale: 431)], to: s)
        XCTAssertEqual(s.stale, [432, 433], "sent for the last edit, not for this one")
    }

    /// bibtex's or makeindex's follow-up run refines pages: it does not make
    /// the ones with the newest text old, before the edit or after it.
    func testTheToolsFollowUpMakesNoPageOld() {
        for keep in [true, false] {
            let model = book()
            defer { model.engineV3Enabled = false }
            let s = model.engineV3
            replay(Self.lastKeys, to: s)
            replay([.started(18, tools: true, keep: keep), .page(4 ... 4, for: 18), .pages(18, count: Self.count, stale: 4)], to: s) { after in
                XCTAssertEqual(s.stale, [], "keep \(keep): \(after)")
            }
            // The next key's run is a newer edit's again.
            replay([.started(19), .page(431 ... 431, for: 19), .pages(19, count: Self.count, stale: 431)], to: s)
            XCTAssertEqual(s.stale, Set(432 ..< Self.count), "keep \(keep)")
        }
    }

    /// An edited `.bib`: its compile finds nothing to typeset, and the run
    /// after bibtex is the first to show the change. Until that run sends
    /// them, the pages it lists do show old text (messages as the host sends
    /// them for a key in a `.bib`; a long bibliography on pages 581 to 592).
    func testTheRunAfterAChangedBibliographyMarksThePagesItHasNotSent() {
        let model = book()
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        replay([.started(2), .pages(2, count: Self.count, stale: Self.count), .done(2, status: "ok", pages: Self.count, mode: "unchanged")], to: s)
        XCTAssertEqual(s.stale, [])
        replay([.started(2, tools: true), .page(580 ... 580, for: 2), .pages(2, count: Self.count, stale: 581)], to: s)
        XCTAssertEqual(s.stale, Set(581 ..< Self.count), "these still show the old bibliography")
        replay([.page(581 ... 591, for: 2), .pages(2, count: Self.count, stale: Self.count)], to: s)
        XCTAssertEqual(s.stale, [])
        replay([.done(2, status: "ok", pages: Self.count), .settled(2)], to: s)

        // Shown now: a later key's follow-up only refines again.
        replay(Self.lastKeys, to: s)
        replay([.started(18, tools: true), .page(4 ... 4, for: 18), .pages(18, count: Self.count, stale: 4)], to: s)
        XCTAssertEqual(s.stale, [])
    }

    /// A key in the `.bib`, then one in the text at once: the first compile
    /// is stopped, and the run after bibtex still owes its change. A page the
    /// second one sent is not marked.
    func testAChangedBibliographyIsStillOwedAfterAKeyInTheText() {
        let model = book()
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        replay([.started(4), .done(4, status: "cancelled", pages: Self.count, mode: "unchanged"),
                .started(5), .page(431 ... 433, for: 5), .pages(5, count: Self.count, stale: Self.count), .done(5, status: "ok", pages: Self.count),
                .started(5, tools: true), .page(420 ... 420, for: 5), .pages(5, count: Self.count, stale: 421)], to: s)
        XCTAssertEqual(s.stale, Set(421 ..< Self.count).subtracting(431 ... 433))
        replay([.done(5, status: "ok", pages: Self.count), .settled(5)], to: s)
        XCTAssertEqual(s.stale, [])
    }

    /// TeX stops during the follow-up run: the last good pages after the stop
    /// are marked, as after any fatal error.
    func testPagesKeptAfterAFatalErrorAreOld() {
        let model = book()
        defer { model.engineV3Enabled = false }
        let s = model.engineV3
        replay(Self.lastKeys, to: s)
        replay([.started(18, tools: true)], to: s)
        s.handle(.diagnostic(.object(["severity": .string("error"), "message": .string("Emergency stop.")])))
        XCTAssertTrue(s.compileFatal)
        replay([.done(18, status: "error", pages: 100)], to: s)
        XCTAssertEqual(s.stale, Set(100 ..< Self.count))
    }
}
