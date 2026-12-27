//  Fixture states for the design render loop: a `ShellModel` most surfaces
//  need, in a handful of deliberate configurations. Everything is built from
//  the checked-in sample fixtures (`apps/mac/Samples`, `protocol/fixtures`)
//  plus in-memory documents — no producer, no network, no disk writes — so a
//  snapshot renders the same on every run.

import Foundation
import SwiftUI
import FlashTeXProtocol
@testable import FlashTeXMac

@MainActor
enum DesignFixtures {

    /// An isolated `NearbyState` (the Captures inspector reads it as an
    /// environment object): pair store in a throwaway file, nothing
    /// advertised, so the shell renders identically on every machine.
    static func nearby() -> NearbyState {
        NearbyState(store: PairStore(url: FileManager.default.temporaryDirectory
            .appendingPathComponent("design-snapshots-pairs-\(UUID().uuidString).json")))
    }

    /// The demo project's documents with two additional open documents, one
    /// of them edited: enough tabs and outline content to render the shell
    /// honestly. Nothing is typeset (no engine session runs in a test), so
    /// the preview column shows its resting state.
    static func project() -> ShellModel {
        let model = ShellModel()
        if let root = ShellModel.locateRepoRoot() {
            let samples = root.appendingPathComponent("apps/mac/Samples")
            model.loadFixtures(request: samples.appendingPathComponent("demo-request.json"),
                               result: samples.appendingPathComponent("demo-result.json"))
        }
        model.documents.append(.init(path: "chapters/results.tex",
                                     text: "\\section{Results}\n\nAs shown in Figure~\\ref{fig:results}.\n"))
        model.documents.append(.init(path: "refs.bib",
                                     text: "@article{knuth84,\n  author = {Knuth, Donald},\n  year = {1984}\n}\n"))
        // Park the caret inside §"At the café" so caret-derived chrome (the
        // status-bar breadcrumb) has something honest to show.
        if let r = (model.activeText as NSString?)?.range(of: "two readers"), r.location != NSNotFound {
            model.selectInEditor(NSRange(location: r.location, length: 0))
        }
        model.previewZoom = 1 // fit width; never the machine's persisted zoom
        model.darkPreview = false // never inherit the machine's preference into a snapshot
        model.problemsVisible = false // rest state: the bottom panel earns its space only with content
        model.flushChrome()
        return model
    }

    /// `project()` plus a Problems panel worth reading: grouped errors with
    /// notes and help, warnings, and a FlashTeX gap.
    static func projectWithProblems() -> ShellModel {
        let model = project()
        // The engine's rows, compiled from the fixture's entry text (as a
        // DONE publishes them), so the synthetic diagnostics reach the gutter.
        model.engineV3Diagnostics = sampleDiagnostics
        model.setEngineV3CompiledDocuments([model.project.entryPath: model.entryText])
        model.problemsVisible = true
        // Select the grouped error so the snapshot shows the in-row
        // disclosure (notes, help, recovery under the selected problem).
        let groups = EditorDiagnostics.groups(of: model.displayedDiagnostics,
                                              documentOrder: model.documents.map(\.path))
        model.problemsPanel.selection = groups.first?.id // the fixable error, so the disclosure shows
        model.flushChrome()
        return model
    }

    /// `project()` at rest: the resting preview the design calls for — no
    /// header rows, no badge, no page readout over the pages until the
    /// reader hovers or scrolls, and no zoom percentage or capability
    /// warnings floating over the pages at all (design-principles §8, owner
    /// feedback on #653 and on the follow-up "⚠ ⚠ 87 %" pill). It was the
    /// fixture presented as a live worker result; with one engine there is
    /// no fixture/live distinction left (#1236 S6), so it is `project()`.
    static func liveProject() -> ShellModel {
        let model = project()
        model.flushChrome()
        return model
    }

    /// A fresh project with no compile result: the empty states — the
    /// preview's "No preview yet" guidance and a quiet Problems story.
    static func emptyProject() -> ShellModel {
        let model = ShellModel()
        model.documents = [.init(path: "main.tex", text: "\\begin{document}\nA fresh start.\n\\end{document}\n")]
        model.activePath = "main.tex"
        model.loadError = nil
        model.darkPreview = false
        model.previewZoom = 1
        model.problemsVisible = false
        model.flushChrome()
        return model
    }

    /// A believable TeX diagnostic mix: an undefined command with a fix, an
    /// undefined reference in two places, an overfull-box warning, and a
    /// package's own "unsupported".
    static var sampleDiagnostics: [RuntimeV1.Diagnostic] {
        [
            .init(severity: .error,
                  message: "Undefined control sequence \\includegraphcs",
                  source: .init(path: "main.tex", startByte: 120, endByte: 136),
                  recovery: "the paragraph continues without it",
                  notes: ["the command is not defined by any loaded package"],
                  help: .init(message: "did you mean \\includegraphics?",
                              replacement: .init(startByte: 120, endByte: 136, text: "\\includegraphics"))),
            .init(severity: .error,
                  message: "Undefined reference `fig:resuls'",
                  source: .init(path: "main.tex", startByte: 260, endByte: 270),
                  recovery: nil),
            .init(severity: .error,
                  message: "Undefined reference `fig:resuls'",
                  source: .init(path: "main.tex", startByte: 402, endByte: 412),
                  recovery: nil),
            .init(severity: .warning,
                  message: "Overfull \\hbox (12.4pt too wide) in paragraph",
                  source: .init(path: "main.tex", startByte: 480, endByte: 520),
                  recovery: nil),
            .init(severity: .warning,
                  message: "pgfplots: Sorry, sample dim=3 is unsupported (use either 1 or 2)",
                  source: .init(path: "main.tex", startByte: 560, endByte: 570),
                  recovery: nil),
        ]
    }
}
