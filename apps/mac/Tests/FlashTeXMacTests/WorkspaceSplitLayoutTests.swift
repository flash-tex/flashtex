import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

/// The window's SwiftUI layout passes never measure the workspace split tree by Auto Layout
/// (#2144). A status-line change re-lays out ContentView's stacks; without
/// `WorkspaceSplitPane.sizeThatFits` each pass asked AppKit for the split view controller's
/// minimum, maximum and ideal sizes (`measureMin:max:ideal:`), which solves the constraints of the
/// whole tree with every hosted pane in it: 375 times and 68 ms of main thread over the real-doc
/// gate's late phase on an M5 Pro, about ten times that on the hosted VM.
@MainActor
final class WorkspaceSplitLayoutTests: XCTestCase {
    private var window: NSWindow?

    override func tearDown() async throws {
        window?.orderOut(nil)
        window?.contentView = nil
        window = nil
    }

    func testTheWindowsLayoutPassesDoNotMeasureTheSplitTreeByAutoLayout() async throws {
        OwnerStateGuard.install()
        let model = ShellModel()
        model.replaceProject(entryText: KeystrokeInvalidationTests.document)
        let (window, tv) = try await MainThreadStall.hostEditor(model)
        self.window = window
        try await Task.sleep(nanoseconds: 600_000_000)

        try XCTSkipUnless(AutoLayoutMeasureCounter.install(), "this AppKit has no -[NSView measureMin:max:ideal:stretchingPriority:] to count")
        AutoLayoutMeasureCounter.byClass = [:]
        tv.setSelectedRange(NSRange(location: (tv.string as NSString).range(of: "the caret").location, length: 0))
        for i in 0 ..< 6 {
            // a status-line change (ShellChrome's note), then a key: each a layout pass of the window
            model.navigationNote = "note \(i) " + String(repeating: "w", count: i * 7)
            tv.insertText("x", replacementRange: tv.selectedRange())
            try await Task.sleep(nanoseconds: 150_000_000)
        }
        try await Task.sleep(nanoseconds: 300_000_000)
        let split = AutoLayoutMeasureCounter.byClass.filter { $0.key.contains("WorkspaceSplitPane") }
        XCTAssertEqual(split.map(\.value.n).reduce(0, +), 0, "the split tree was measured by Auto Layout: \(AutoLayoutMeasureCounter.byClass)")
    }
}
