//  Diagnostic branch only: what makes the narrow window's layout loop. Runs in name order; the first crash ends it.
import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

@MainActor
final class ShellSnapshotTests: XCTestCase {
    override func setUp() async throws { _ = CrashTrace.install; _ = LoopTrace.install }

    private func root(_ model: ShellModel) -> some View { ContentView().environment(model).environmentObject(DesignFixtures.nearby()) }
    private let mask: NSWindow.StyleMask = [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView]
    private func show(_ model: ShellModel, _ a: Appearance, _ size: CGSize = CGSize(width: 900, height: 600)) {
        _ = hostAndCapture(root(model), size: size, styleMask: mask, appearance: a, settle: 0.6)
    }
    private func window(_ model: ShellModel, _ a: Appearance, _ size: CGSize) -> NSWindow {
        let w = HostedWindowSupport.window(contentRect: NSRect(origin: .zero, size: size), styleMask: mask)
        w.appearance = a.nsAppearance
        let c = NSHostingController(rootView: root(model)); c.sizingOptions = []
        w.contentViewController = c; w.setContentSize(size); w.orderFrontRegardless()
        spin(0.6); return w
    }
    private func spin(_ t: TimeInterval) { RunLoop.main.run(until: Date(timeIntervalSinceNow: t)) }

    func test1FreshDark() { for i in 1...4 { LoopTrace.say("fresh dark \(i)"); show(DesignFixtures.project(), .dark) } }
    func test2FreshLight() { for i in 1...4 { LoopTrace.say("fresh light \(i)"); show(DesignFixtures.project(), .light) } }
    func test3SwitchAppearance() {
        let w = window(DesignFixtures.project(), .light, CGSize(width: 900, height: 600))
        for i in 1...8 { LoopTrace.say("switch \(i)"); w.appearance = (i % 2 == 1 ? Appearance.dark : .light).nsAppearance; spin(0.3) }
        w.orderOut(nil)
    }
    func test4Resize() {
        for a in [Appearance.light, .dark] {
            let w = window(DesignFixtures.project(), a, CGSize(width: 1440, height: 900))
            for x in Array(stride(from: 1440, through: 640, by: -20)) + Array(stride(from: 640, through: 1440, by: 20)) {
                LoopTrace.say("resize \(a.rawValue) \(x)"); w.setContentSize(CGSize(width: x, height: 600)); spin(0.05)
            }
            w.orderOut(nil)
        }
    }
    func test5SharedModel() {
        for i in 1...4 { let m = DesignFixtures.project(); for a in [Appearance.light, .dark] { LoopTrace.say("shared model \(i) \(a.rawValue)"); show(m, a) } }
    }
    func test6AfterWideWindows() {
        for i in 1...3 {
            for m in [DesignFixtures.project(), DesignFixtures.emptyProject(), DesignFixtures.liveProject()] { for a in [Appearance.light, .dark] { show(m, a, CGSize(width: 1440, height: 900)) } }
            let m = DesignFixtures.project(); for a in [Appearance.light, .dark] { LoopTrace.say("after wide \(i) \(a.rawValue)"); show(m, a) }
        }
    }
    func test7Finished() { LoopTrace.say("every case finished without a crash") }
}
