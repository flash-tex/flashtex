import AppKit
import SwiftUI
import XCTest
import FlashTeXDisplayListV3
import FlashTeXPreviewV3
import HostedWindows
@testable import FlashTeXMac

/// The preview with always-visible scroll bars (System Settings > Appearance
/// > Show scroll bars: Always, or a mouse). The bars take room in the pane,
/// and the pages were fitted to the room they left: bars and pages kept
/// changing each other's size until AppKit stopped the app.
@MainActor
final class PreviewScrollBarLoopTests: XCTestCase {
    static let cache = FileManager.default.temporaryDirectory.appendingPathComponent("engine-v3-scroll-bars-\(getpid())")
    private var env = EnvironmentOverride()
    private var savedArguments: [String: Any] = [:]

    override func setUpWithError() throws {
        OwnerStateGuard.install()
        env.set("FLASHTEX_V3_CACHE", Self.cache.path)
        env.set("FLASHTEX_HOST", "none")
        env.set("FLASHTEX_BUNDLE_LOCK", "/nonexistent/flashtex-bundle.lock")
        env.set("FLASHTEX_BUNDLE_DIGEST", "")
        // This process only: the arguments domain is never written to disk.
        savedArguments = UserDefaults.standard.volatileDomain(forName: UserDefaults.argumentDomain)
        UserDefaults.standard.setVolatileDomain(savedArguments.merging(["AppleShowScrollBars": "Always"]) { $1 },
                                                forName: UserDefaults.argumentDomain)
    }

    override func tearDownWithError() throws {
        UserDefaults.standard.setVolatileDomain(savedArguments, forName: UserDefaults.argumentDomain)
        env.restore()
        try? FileManager.default.removeItem(at: Self.cache)
    }

    private func model(pages: Int) -> ShellModel {
        let model = ShellModel()
        model.autoCompile = false
        model.replaceProject(entryText: "\\documentclass{article}\n\\begin{document}\nHello.\n\\end{document}\n", named: "main.tex")
        model.previewZoom = 1
        model.engineV3Enabled = true
        guard pages > 0 else { return model }
        let s = model.engineV3
        s.handle(.started(.object(["id": .int(1)])))
        for i in 0 ..< pages {
            var p = DL3Page(kind: .page, index: UInt32(i))
            p.width = 612 * 65536; p.height = 792 * 65536; p.box = [0, 0, 612, 792]
            p.hash = [UInt8](repeating: UInt8(i + 1), count: 32)
            s.handle(.page(DL3PreparedPage(page: p, fonts: [:], images: [:]), compileID: 1, timing: .init(), image: nil))
        }
        s.handle(.done(.object(["id": .int(1), "status": .string("ok"), "pages": .int(Int64(pages))]), compileID: 1))
        return model
    }

    private func settle(_ seconds: TimeInterval) { RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds)) }

    /// Runs `body` and returns how often `view` changed size in it.
    private func sizeChanges(of view: NSView, _ body: () -> Void) -> Int {
        var n = 0
        view.postsFrameChangedNotifications = true
        let token = NotificationCenter.default.addObserver(forName: NSView.frameDidChangeNotification, object: view, queue: nil) { _ in n += 1 }
        body()
        NotificationCenter.default.removeObserver(token)
        return n
    }

    /// Every pane height round the one where the page just fits, and the
    /// shallow panes, at three widths. The pages settle at once, and a bar
    /// shows only for pages that do not fit.
    func testPagesAndScrollBarsSettleAtEveryPaneSize() throws {
        for count in [0, 1, 2] {
            let model = model(pages: count)
            defer { model.engineV3Enabled = false }
            XCTAssertEqual(model.engineV3.pageCount, count)
            let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 900, height: 1200), styleMask: [.titled, .resizable])
            window.isReleasedWhenClosed = false
            let scroll = EngineV3ScrollContainer(frame: NSRect(x: 0, y: 0, width: 600, height: 700))
            scroll.hasVerticalScroller = true
            scroll.hasHorizontalScroller = true
            scroll.autohidesScrollers = true
            scroll.scrollerStyle = .legacy
            let pages = EngineV3PagesView(session: model.engineV3)
            scroll.pages = pages
            scroll.documentView = pages
            scroll.contentView.postsFrameChangedNotifications = true
            NotificationCenter.default.addObserver(pages, selector: #selector(EngineV3PagesView.resized),
                                                   name: NSView.frameDidChangeNotification, object: scroll.contentView)
            window.contentView?.addSubview(scroll)
            model.engineV3.view = pages
            defer { NotificationCenter.default.removeObserver(pages); model.engineV3.view = nil; window.close() }
            pages.relayout()

            for width in [380.0, 500, 700] {
                let fits = 32 + 792 * (width - 32) / 612
                for height in Array(stride(from: 0.0, through: 80, by: 8)) + Array(stride(from: fits - 50, through: fits + 20, by: 2)) {
                    let at = "\(count) pages, pane \(width) x \(height)"
                    let changes = sizeChanges(of: pages) {
                        scroll.setFrameSize(NSSize(width: width, height: height))
                        for _ in 0 ..< 5 { scroll.tile(); pages.resized(); scroll.layoutSubtreeIfNeeded() }
                    }
                    XCTAssertLessThanOrEqual(changes, 4, at)
                    guard height > 100 else { continue } // no room for a bar's own parts below that
                    let tooTall = pages.frame.height > scroll.frame.height + 0.5
                    XCTAssertEqual(scroll.verticalScroller?.isHidden, !tooTall, "\(at): a bar only when there is something to scroll")
                    XCTAssertEqual(scroll.horizontalScroller?.isHidden, true, "\(at): fitted to the width")
                }
            }
        }
    }

    /// The main window at 900 x 600 with always-visible scroll bars, opened
    /// twice on one project, light then dark. The second window stopped the
    /// app: its hidden preview column never settled.
    func testTheMainWindowOpensAt900By600WithAlwaysVisibleScrollBars() throws {
        for count in [0, 1] {
            let model = model(pages: count)
            defer { model.engineV3Enabled = false }
            model.problemsVisible = false
            for name in [NSAppearance.Name.aqua, .darkAqua, .aqua, .darkAqua] {
                let size = CGSize(width: 900, height: 600)
                let window = HostedWindowSupport.window(contentRect: NSRect(origin: .zero, size: size),
                                                        styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView])
                window.isReleasedWhenClosed = false
                window.appearance = NSAppearance(named: name)
                let controller = NSHostingController(rootView: ContentView().environment(model).environmentObject(NearbyState()))
                controller.sizingOptions = []
                window.contentViewController = controller
                window.setContentSize(size)
                window.orderFrontRegardless()
                defer { window.orderOut(nil) }
                window.layoutIfNeeded()
                func find(_ v: NSView) -> EngineV3ScrollContainer? {
                    if let s = v as? EngineV3ScrollContainer { return s }
                    for sub in v.subviews { if let s = find(sub) { return s } }
                    return nil
                }
                let scroll = try XCTUnwrap(find(controller.view), "the preview is in the window")
                scroll.scrollerStyle = .legacy // however AppKit read the setting
                let pages = try XCTUnwrap(scroll.pages)
                settle(0.6)
                let changes = sizeChanges(of: pages) { settle(0.3) }
                XCTAssertLessThanOrEqual(changes, 2, "\(count) pages, \(name.rawValue): the preview is at rest")
            }
        }
    }
}
