//  The completion popup (Completion.swift, an NSPanel on purpose): row
//  anatomy is typed icon → monospace candidate → right-aligned dimmed
//  origin, with the fixed-height documentation pane and keyboard hints
//  under the list.

import AppKit
import HostedWindows
import SwiftUI
import XCTest
@testable import FlashTeXMac

@MainActor
final class CompletionSnapshotTests: XCTestCase {

    /// Pixel comparison only means something on the machine the references
    /// were recorded on; elsewhere this skips loudly (SnapshotEnvironment.swift).
    override func setUp() async throws {
        try SnapshotEnvironment.requireComparableToReferences()
    }

    private var suggestions: [Completion.Suggestion] {
        [
            .init(label: "\\section", insertText: "\\section", kind: .command, detail: "supported by this compiler"),
            .init(label: "\\subsection", insertText: "\\subsection", kind: .command, detail: "supported by this compiler"),
            .init(label: "figure", insertText: "figure", kind: .environment, detail: "supported by this compiler"),
            .init(label: "fig:results", insertText: "fig:results", kind: .reference, detail: "defined in chapters/results.tex"),
            .init(label: "knuth84", insertText: "knuth84", kind: .citation, detail: "@book · refs.bib", documentation: "Knuth 1984 · The TeXbook"),
            .init(label: "sectional", insertText: "sectional", kind: .word, detail: "used in this document"),
        ]
    }

    /// What `\cite{` lists: long author lists, a long title, a missing year.
    private var citations: [Completion.Suggestion] {
        [
            .init(label: "vaswani2017attention", insertText: "vaswani2017attention}", kind: .citation, detail: "@inproceedings · refs.bib",
                  documentation: "Vaswani et al. 2017 · Attention Is All You Need"),
            .init(label: "erdos59", insertText: "erdos59}", kind: .citation, detail: "@article · refs.bib",
                  documentation: "Erdős and Rényi 1959 · On random graphs, with an appendix on the connectedness of large graphs, Part I"),
            .init(label: "erdos60", insertText: "erdos60}", kind: .citation, detail: "@article · refs.bib",
                  documentation: "Erdős and Rényi 1959 · On random graphs, with an appendix on the connectedness of large graphs, Part II"),
            .init(label: "knuth", insertText: "knuth}", kind: .citation, detail: "@book · refs.bib", documentation: "Knuth · The TeXbook"),
        ]
    }

    func testCompletionPopup() {
        capture(suggestions, selected: 0, named: "completion")
    }

    func testCitationList() {
        capture(citations, selected: 1, named: "citations")
    }

    private func capture(_ items: [Completion.Suggestion], selected: Int, named name: String, testName: String = #function) {
        for appearance in Appearance.allCases {
            let parent = HostedWindowSupport.window(
                contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.borderless])
            parent.appearance = appearance.nsAppearance
            parent.makeKeyAndOrderFront(nil)
            let popup = CompletionPopup()
            popup.show(items: items, selected: selected,
                       at: PopupPlacement(line: NSRect(x: 40, y: 320, width: 1, height: 16), parent: parent), parent: parent)
            assertWindowCapture(popup, named: name, appearance: appearance, testName: testName)
            popup.hide()
            parent.orderOut(nil)
        }
    }
}
