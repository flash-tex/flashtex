import AppKit
import SwiftUI
import XCTest
import FlashTeXProtocol
import HostedWindows
@testable import FlashTeXMac
@testable import FlashTeXEditorCore

/// Code folding (EditorFolding.swift): region computation, range shifting,
/// unfold-on-reveal, Fold All / Unfold All, and the placeholder never entering
/// the storage (compile/save input).
@MainActor
final class EditorFoldingTests: XCTestCase {
    typealias EF = EditorFolding

    // MARK: environments

    func testEnvironmentRegionsSkipUnbalancedAndOneLine() {
        let s = """
        \\begin{itemize}
        \\item a
        \\begin{enumerate}
        \\item b
        \\end{enumerate}
        \\end{itemize}
        \\begin{open}
        never closed
        \\begin{oneline}\\end{oneline}
        """ as NSString
        let regions = EF.regions(in: s)
        let envs = regions.compactMap { r -> String? in
            if case .environment(let n) = r.kind { return n }
            return nil
        }
        XCTAssertEqual(envs, ["itemize", "enumerate"], "unbalanced open and one-line oneline are not foldable")
        let itemize = regions.first { if case .environment("itemize") = $0.kind { return true }; return false }!
        XCTAssertEqual(s.substring(with: itemize.header), "\\begin{itemize}")
        XCTAssertTrue(s.substring(with: itemize.hidden).hasPrefix("\\item a\n"), s.substring(with: itemize.hidden))
        XCTAssertTrue(s.substring(with: itemize.hidden).contains("\\end{itemize}"))
        let enumerate = regions.first { if case .environment("enumerate") = $0.kind { return true }; return false }!
        XCTAssertTrue(itemize.contains(enumerate.header.location), "nested enumerate sits inside itemize")
        XCTAssertEqual(EF.innermost(at: enumerate.header.location, in: regions)?.header, enumerate.header)
        XCTAssertEqual(EF.innermost(at: itemize.header.location, in: regions)?.header, itemize.header)
    }

    func testVerbatimEnvironmentIsFoldableAndInnerBeginsAreIgnored() {
        let s = "\\begin{verbatim}\n\\begin{itemize}\n\\end{verbatim}\n" as NSString
        let regions = EF.regions(in: s)
        XCTAssertEqual(regions.count, 1)
        guard let firstRegion = regions.first else { return XCTFail("expected one region") }
        XCTAssertEqual(firstRegion.kind, .environment("verbatim"))
    }

    func testDocumentEnvironmentIsFoldable() {
        let s = "\\begin{document}\nHello.\n\\end{document}\n" as NSString
        let regions = EF.regions(in: s)
        XCTAssertTrue(regions.contains { if case .environment("document") = $0.kind { return true }; return false })
    }

    // MARK: sections

    func testSectionRegionsRunToTheNextSameOrHigherHeading() {
        let s = """
        \\section{A}
        body a
        \\subsection{B}
        body b
        \\section{C}
        body c
        \\end{document}
        """ as NSString
        let regions = EF.regions(in: s)
        let sections = regions.filter { if case .section = $0.kind { return true }; return false }
        XCTAssertEqual(sections.count, 3)
        guard sections.count == 3 else { return XCTFail("expected three sections, got \(sections.count)") }
        XCTAssertEqual(s.substring(with: sections[0].header), "\\section{A}")
        XCTAssertTrue(s.substring(with: sections[0].hidden).contains("\\subsection{B}"))
        XCTAssertFalse(s.substring(with: sections[0].hidden).contains("\\section{C}"), "A stops before C")
        XCTAssertTrue(s.substring(with: sections[1].hidden).contains("body b"))
        XCTAssertFalse(s.substring(with: sections[1].hidden).contains("\\section{C}"))
        XCTAssertTrue(s.substring(with: sections[2].hidden).contains("body c"))
        XCTAssertFalse(s.substring(with: sections[2].hidden).contains("\\end{document}"), "section stops at \\end{document}")
    }

    func testPartAndChapterAreTheSameLevel() {
        let s = "\\part{P}\npart body\n\\chapter{Ch}\nch body\n" as NSString
        let regions = EF.regions(in: s).filter { if case .section = $0.kind { return true }; return false }
        XCTAssertEqual(regions.count, 2)
        guard let firstRegion = regions.first else { return XCTFail("expected at least one region") }
        XCTAssertFalse(s.substring(with: firstRegion.hidden).contains("\\chapter{Ch}"))
    }

    func testSubparagraphIsTheLowestSectionLevel() {
        let s = "\\paragraph{P}\np\n\\subparagraph{S}\ns\n\\paragraph{Q}\nq\n" as NSString
        let regions = EF.regions(in: s).filter { if case .section = $0.kind { return true }; return false }
        XCTAssertEqual(regions.count, 3)
        guard let firstRegion = regions.first else { return XCTFail("expected at least one region") }
        XCTAssertTrue(s.substring(with: firstRegion.hidden).contains("\\subparagraph{S}"))
        XCTAssertFalse(s.substring(with: firstRegion.hidden).contains("\\paragraph{Q}"))
    }

    func testCommentedBeginDoesNotFold() {
        let s = "% \\begin{itemize}\n\\begin{center}\nx\n\\end{center}\n" as NSString
        let regions = EF.regions(in: s)
        XCTAssertEqual(regions.map { r -> String in
            if case .environment(let n) = r.kind { return n }
            return "?"
        }, ["center"])
    }

    // MARK: range shifting

    func testEditBeforeAFoldShiftsItAndEditInsideUnfolds() {
        let hidden = NSRange(location: 20, length: 10)
        XCTAssertEqual(EF.shift(hidden, edit: NSRange(location: 0, length: 0), replacementLength: 5),
                       NSRange(location: 25, length: 10))
        XCTAssertEqual(EF.shift(hidden, edit: NSRange(location: 0, length: 3), replacementLength: 0),
                       NSRange(location: 17, length: 10))
        XCTAssertNil(EF.shift(hidden, edit: NSRange(location: 22, length: 1), replacementLength: 0), "inside")
        XCTAssertNil(EF.shift(hidden, edit: NSRange(location: 20, length: 0), replacementLength: 1), "insertion at start")
        XCTAssertNil(EF.shift(hidden, edit: NSRange(location: 30, length: 0), replacementLength: 1), "insertion at end")
        XCTAssertNil(EF.shift(hidden, edit: NSRange(location: 19, length: 1), replacementLength: 0), "deletion touching the start")
        XCTAssertEqual(EF.shift(hidden, edit: NSRange(location: 40, length: 0), replacementLength: 3), hidden, "after")
    }

    func testStoreDropsAFoldWhoseEnvironmentNoLongerParses() {
        let text = "\\begin{a}\nbody\n\\end{a}\n" as NSString
        let store = EditorFoldStore()
        XCTAssertTrue(store.foldInnermost(at: 0, in: text))
        XCTAssertEqual(store.folds.count, 1)
        // Delete the \\end{a} line. The fold's hidden range no longer matches a region.
        let broken = "\\begin{a}\nbody\n" as NSString
        let end = text.range(of: "\\end{a}\n")
        store.applyEdit(end, replacementLength: 0, newText: broken)
        XCTAssertTrue(store.folds.isEmpty, "unbalanced \\begin drops the fold")
    }

    func testStoreShiftsFoldsAcrossAnEditBeforeThem() {
        let text = "head\n\\begin{a}\nbody\n\\end{a}\n" as NSString
        let store = EditorFoldStore()
        XCTAssertTrue(store.foldInnermost(at: 5, in: text))
        guard let foldBefore = store.folds.first else { return XCTFail("expected a fold after foldInnermost") }
        let hiddenBefore = foldBefore.hidden
        let grown = "XXXXhead\n\\begin{a}\nbody\n\\end{a}\n" as NSString
        store.applyEdit(NSRange(location: 0, length: 0), replacementLength: 4, newText: grown)
        XCTAssertEqual(store.folds.count, 1)
        guard let foldAfter = store.folds.first else { return XCTFail("expected a fold after applyEdit") }
        XCTAssertEqual(foldAfter.hidden.location, hiddenBefore.location + 4)
        XCTAssertEqual(foldAfter.hidden.length, hiddenBefore.length)
    }

    func testUnfoldCoveringRevealsATargetInsideAFold() {
        let text = "\\begin{a}\nsecret\n\\end{a}\n" as NSString
        let store = EditorFoldStore()
        XCTAssertTrue(store.foldInnermost(at: 0, in: text))
        let secret = text.range(of: "secret")
        XCTAssertTrue(store.unfoldCovering(secret))
        XCTAssertTrue(store.folds.isEmpty)
        XCTAssertFalse(store.unfoldCovering(secret), "already unfolded")
    }

    func testFoldAllAndUnfoldAll() {
        let text = """
        \\section{A}
        a
        \\begin{a}
        x
        \\end{a}
        \\section{B}
        b
        """ as NSString
        let store = EditorFoldStore()
        store.foldAll(in: text)
        XCTAssertEqual(store.folds.count, 2, "sections A and B; environment a is inside A (#2766: Fold All folds the outermost)")
        store.unfoldAll()
        XCTAssertTrue(store.folds.isEmpty)
    }

    /// #2766: Fold All on sections holding environments garbled the editor:
    /// gutter numbers of folded lines drawn over the next shown row, nested
    /// fold headers drawn inside the outer fold, an empty row after each
    /// folded environment. Each shown line must get its own row, in order,
    /// with one label, and the next heading must be drawn whole.
    func testFoldAllWithNestedRegionsGivesEachShownLineItsOwnRow() throws {
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 600), styleMask: [.titled])
        let scroll = CompletingTextView.scrollable()
        scroll.frame = window.contentView!.bounds
        window.contentView = scroll
        let tv = try XCTUnwrap(scroll.documentView as? CompletingTextView)
        tv.isRichText = false
        tv.installFolding()
        let text = """
        \\section*{Numbers}
        Intro.
        \\begin{definition}
        A number.
        \\end{definition}
        \\begin{example}
        Two.
        \\begin{itemize}
        \\item x
        \\end{itemize}
        \\end{example}
        \\subsection*{Division of integers}
        Text.
        \\begin{theorem}
        Body.
        \\end{theorem}
        \\subsection*{Irrational numbers}
        More.
        """
        tv.string = text
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        var highlighter = SyntaxHighlighter()
        highlighter.reset(text as NSString)
        let gutter = LineNumberGutter(scrollView: scroll)
        gutter.clientView = tv
        gutter.lineTable = { highlighter }
        scroll.verticalRulerView = gutter
        scroll.hasVerticalRuler = true
        scroll.rulersVisible = true
        gutter.layoutIfNeeded(lineCount: highlighter.lineCount)
        let ns = text as NSString
        let lm = try XCTUnwrap(tv.layoutManager)

        func check(_ what: String, line: UInt = #line) throws {
            lm.ensureLayout(for: tv.textContainer!)
            var shown: [(start: Int, y: CGFloat)] = []
            for start in highlighter.lineStarts where start < ns.length && !tv.folds.isHidden(start) {
                shown.append((start, lm.lineFragmentRect(forGlyphAt: lm.glyphIndexForCharacter(at: start), effectiveRange: nil).minY))
            }
            let height = lm.defaultLineHeight(for: tv.font!)
            for (a, b) in zip(shown, shown.dropFirst()) {
                let gap = b.y - a.y
                XCTAssertEqual(gap, height, accuracy: 0.5, "\(what): line at \(b.start) right below line at \(a.start) (\(gap) pt)", line: line)
            }
            for heading in ["\\subsection*{Division", "\\subsection*{Irrational"] {
                let at = ns.range(of: heading).location
                guard !tv.folds.isHidden(at) else { continue }
                let g = lm.glyphIndexForCharacter(at: at)
                XCTAssertFalse(lm.propertyForGlyph(at: g).contains(.null), "\(what): the backslash of \(heading) is shown", line: line)
                XCTAssertGreaterThan(lm.boundingRect(forGlyphRange: NSRange(location: g, length: 1), in: tv.textContainer!).width, 0, line: line)
            }
            let rep = try XCTUnwrap(NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(max(1, gutter.bounds.width)), pixelsHigh: Int(max(1, gutter.bounds.height)),
                                                     bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
            NSGraphicsContext.saveGraphicsState()
            NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
            gutter.drawHashMarksAndLabels(in: gutter.bounds)
            NSGraphicsContext.restoreGraphicsState()
            XCTAssertEqual(gutter.labelsDrawn, shown.count, "\(what): one number per shown line", line: line)
        }

        // The arrows have a column of their own, beside the text: the dot of a
        // problem on a heading covered its arrow.
        gutter.foldableLines = [0]
        var toggled: [Int] = []
        gutter.onToggleFold = { toggled.append($0) }
        func click(x: CGFloat) throws {
            let y = lm.lineFragmentRect(forGlyphAt: 0, effectiveRange: nil).midY + tv.textContainerInset.height
            let at = NSPoint(x: gutter.convert(NSPoint(x: x, y: 0), to: nil).x, y: tv.convert(NSPoint(x: 0, y: y), to: nil).y)
            gutter.mouseDown(with: try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: at, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
                                                                    context: nil, eventNumber: 0, clickCount: 1, pressure: 1)))
        }
        lm.ensureLayout(for: tv.textContainer!)
        scroll.layoutSubtreeIfNeeded()
        try click(x: 9) // the dot
        XCTAssertEqual(toggled, [])
        try click(x: gutter.bounds.maxX - 7)
        XCTAssertEqual(toggled, [0])

        // The open arrows are drawn while the pointer is over the gutter only.
        func pointer(_ type: NSEvent.EventType) throws -> NSEvent {
            try XCTUnwrap(NSEvent.enterExitEvent(with: type, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
                                                 context: nil, eventNumber: 0, trackingNumber: 0, userData: nil))
        }
        gutter.foldedLines = []
        try check("no pointer")
        XCTAssertEqual(gutter.foldMarksDrawn, 0)
        gutter.mouseEntered(with: try pointer(.mouseEntered))
        try check("the pointer over the gutter")
        XCTAssertEqual(gutter.foldMarksDrawn, 1)
        gutter.mouseExited(with: try pointer(.mouseExited))
        gutter.foldedLines = [0]
        try check("a folded line keeps its arrow")
        XCTAssertEqual(gutter.foldMarksDrawn, 1)
        gutter.foldedLines = []

        tv.foldAll(nil)
        XCTAssertEqual(tv.folds.folds.map { ns.substring(with: $0.header) }, ["\\section*{Numbers}"],
                       "the section holds the rest: the only outermost region")
        try check("Fold All")
        tv.unfoldAll(nil)
        // The environments alone (their hidden text includes the \end line's break).
        for env in ["\\begin{definition}", "\\begin{example}", "\\begin{theorem}"] {
            XCTAssertTrue(tv.folds.foldInnermost(at: ns.range(of: env).location, in: ns))
        }
        try check("environments folded")
        XCTAssertEqual(ns.substring(from: NSMaxRange(tv.folds.folds[0].hidden)).hasPrefix("\\begin{example}"), true, "through the line break")
        // Nested by hand: a subsection folded over its folded theorem.
        XCTAssertTrue(tv.folds.foldInnermost(at: ns.range(of: "\\subsection*{Division").location, in: ns))
        try check("nested by hand")
    }

    /// #2766: on an article, `document` was the one outermost region, so
    /// Fold All folded the whole body into one row and an editor scrolled
    /// into the body went blank until `gg`. Fold All leaves `document` open
    /// and folds its sections, and the viewport moves to the header of the
    /// fold that now holds the text it showed.
    func testFoldAllOnAnArticleFoldsSectionsAndKeepsTheViewportOnText() throws {
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled])
        let scroll = CompletingTextView.scrollable()
        scroll.frame = window.contentView!.bounds
        window.contentView = scroll
        let tv = try XCTUnwrap(scroll.documentView as? CompletingTextView)
        tv.isRichText = false
        tv.installFolding()
        var text = "\\documentclass{article}\n\\begin{document}\n"
        for i in 1...300 {
            text += "\\section{S\(i)}\nProse \(i).\n\\begin{itemize}\n\\item a\n\\end{itemize}\n\\begin{equation}\nx=\(i)\n\\end{equation}\n\n"
        }
        text += "\\end{document}\n"
        tv.string = text
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        let ns = text as NSString
        let lm = try XCTUnwrap(tv.layoutManager)
        lm.ensureLayout(for: tv.textContainer!)
        let target = ns.range(of: "Prose 200.").location
        tv.scroll(NSPoint(x: 0, y: lm.lineFragmentRect(forGlyphAt: lm.glyphIndexForCharacter(at: target), effectiveRange: nil).minY))
        XCTAssertGreaterThan(tv.visibleRect.minY, 1000, "scrolled into the body")

        tv.foldAll(nil)
        XCTAssertFalse(tv.folds.folds.contains { $0.kind == .environment("document") }, "document stays open")
        XCTAssertEqual(tv.folds.folds.count, 300, "one fold per section")
        lm.ensureLayout(for: tv.textContainer!)
        let top = try XCTUnwrap(tv.topVisibleCharacter(), "text is laid out at the top of the viewport")
        XCTAssertFalse(tv.folds.isHidden(top), "the viewport shows text, not a hidden range")
        XCTAssertTrue(ns.substring(from: top).hasPrefix("\\section{S200}"), "the viewport moved to the fold holding what it showed")
    }

    func testKeystrokeWithNoFoldsDoesNotRescanRegions() {
        let text = "\\begin{a}\nbody\n\\end{a}\nplain" as NSString
        let store = EditorFoldStore()
        store.applyEdit(NSRange(location: (text as NSString).length, length: 0), replacementLength: 1, newText: text)
        XCTAssertEqual(store.regionComputeCount, 0, "no folds: applying an edit must not scan")
        _ = store.foldInnermost(at: 0, in: text)
        let afterFold = store.regionComputeCount
        store.unfoldAll()
        store.applyEdit(NSRange(location: 0, length: 0), replacementLength: 1, newText: ("x" as NSString))
        XCTAssertEqual(store.regionComputeCount, afterFold, "unfolded already: still no scan on a keystroke")
    }

    func testCachedRegionsAreReusedUntilAnEdit() {
        let text = "\\begin{a}\nbody\n\\end{a}\n" as NSString
        let store = EditorFoldStore()
        _ = store.regions(in: text)
        _ = store.regions(in: text)
        XCTAssertEqual(store.regionComputeCount, 1)
        store.applyEdit(NSRange(location: 0, length: 0), replacementLength: 1, newText: text)
        _ = store.regions(in: text)
        XCTAssertEqual(store.regionComputeCount, 2)
    }

    func testPlaceholderNeverEntersTheStorageString() {
        let original = "\\begin{a}\nbody\n\\end{a}\n"
        let store = EditorFoldStore()
        XCTAssertTrue(store.foldInnermost(at: 0, in: original as NSString))
        XCTAssertEqual(original, "\\begin{a}\nbody\n\\end{a}\n", "the source string is untouched")
        XCTAssertFalse(store.folds.isEmpty)
        guard let firstFold = store.folds.first else { return XCTFail("expected a fold") }
        XCTAssertFalse((original as NSString).substring(with: firstFold.hidden).contains("…"))
    }

    func testVimLinewiseMotionSkipsAFold() {
        let text = "\\begin{a}\nline2\nline3\n\\end{a}\nnext\n" as NSString
        let store = EditorFoldStore()
        XCTAssertTrue(store.foldInnermost(at: 0, in: text))
        guard let hiddenFold = store.folds.first else { return XCTFail("expected a fold") }
        let hidden = hiddenFold.hidden
        let inside = hidden.location + 1
        let after = store.adjustLinewise(from: 0, to: inside)
        XCTAssertEqual(after, NSMaxRange(hidden), "j over a fold lands after it")
        let up = store.adjustLinewise(from: NSMaxRange(hidden), to: inside)
        XCTAssertEqual(up, hidden.location - 1, "k over a fold lands on the header line")
    }

    // MARK: large document

    func testRegionComputationAt560KB() throws {
        let load = IMEHarness.loadAverage1() ?? 0
        if load > 20, ProcessInfo.processInfo.environment["FLASHTEX_BENCH_FORCE"] == nil {
            throw XCTSkip("load \(load) > 20")
        }
        let text = LargeDocumentEditorTests.proseDocument(bytes: 560_000) as NSString
        let pairs = EditorNavigation.environmentPairs(in: text)
        let outline = DocumentOutline.scan(text as String)
        let c0 = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)
        let regions = EditorFolding.regions(in: text, pairs: pairs, outline: outline)
        let c1 = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)
        let ms = Double(c1 - c0) / 1e6
        XCTAssertFalse(regions.isEmpty)
        XCTAssertLessThan(ms, 2.0, "derivation from cached pairs+outline: \(ms) ms")
        let store = EditorFoldStore()
        store.replaceCache(regions: regions)
        let r0 = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)
        _ = store.regions(in: text)
        let r1 = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)
        XCTAssertEqual(store.regionComputeCount, 0)
        XCTAssertLessThan(Double(r1 - r0) / 1e6, 0.2, "cache hit")
    }

    // MARK: hosted editor (TextKit 1 glyph hiding)

    func testHostedFoldHidesGlyphsLeavesStorageAndUnfoldsOnReveal() async throws {
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled])
        let scroll = CompletingTextView.scrollable()
        scroll.frame = window.contentView!.bounds
        window.contentView!.addSubview(scroll)
        let tv = try XCTUnwrap(scroll.documentView as? CompletingTextView)
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        tv.installFolding()
        let original = "\\begin{a}\nsecret-body\n\\end{a}\nafter\n"
        tv.string = original
        tv.setSelectedRange(NSRange(location: 0, length: 0))
        tv.layoutManager?.ensureLayout(for: tv.textContainer!)
        XCTAssertTrue(tv.folds.foldInnermost(at: 0, in: original as NSString), "\\begin{a}…\\end{a} is foldable")
        tv.foldingDidChange()
        XCTAssertEqual(tv.string, original, "folded characters stay in the storage")
        XCTAssertFalse(tv.string.contains("…"), "the placeholder is not in the text")
        XCTAssertEqual(tv.folds.folds.count, 1)
        let hidden = try XCTUnwrap(tv.folds.folds.first).hidden
        XCTAssertTrue(tv.string.contains("secret-body"))
        tv.layoutManager?.ensureLayout(for: tv.textContainer!)
        if let lm = tv.layoutManager, lm.numberOfGlyphs > 0 {
            let g = min(lm.glyphIndexForCharacter(at: hidden.location), lm.numberOfGlyphs - 1)
            XCTAssertTrue(lm.propertyForGlyph(at: g).contains(.null), "TextKit-1 null glyph hides the body")
        } else {
            XCTFail("no glyphs after fold")
        }
        XCTAssertTrue(tv.folds.unfoldCovering((original as NSString).range(of: "secret-body")))
        XCTAssertTrue(tv.folds.folds.isEmpty)
        tv.layoutManager?.ensureLayout(for: tv.textContainer!)
        if let lm = tv.layoutManager, lm.numberOfGlyphs > 0 {
            let g = min(lm.glyphIndexForCharacter(at: hidden.location), lm.numberOfGlyphs - 1)
            XCTAssertFalse(lm.propertyForGlyph(at: g).contains(.null))
        }
    }

    /// SwiftUI calls `updateNSView` for marks/diagnostics without a text
    /// change. That path must not walk foldable regions (the 0.25 s debounce
    /// on `textDidChange` is the only whole-buffer rescan while typing).
    /// Also: the coordinator must not be kept alive by the gutter toggle
    /// closure after the view is torn down.
    func testUpdateNSViewWithoutTextChangeDoesNotRescanAndCoordinatorReleases() async throws {
        let text = "\\begin{a}\nbody\n\\end{a}\n"
        var probe: FoldHostProbe? = FoldHostProbe(text: text)
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled])
        var hosting: NSHostingView<FoldHost>? = NSHostingView(rootView: FoldHost(probe: probe!))
        window.contentView = hosting
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        var found: NSTextView?
        let findDeadline = Date().addingTimeInterval(10)
        while Date() < findDeadline, found == nil {
            found = TypingBenchDriver.findTextView(in: [window.contentView!])
            if found == nil { try await Task.sleep(nanoseconds: 10_000_000) }
        }
        let tv = try XCTUnwrap(found)
        let completing = try XCTUnwrap(tv as? CompletingTextView)
        var co: SourceEditorView.Coordinator? = try XCTUnwrap(tv.delegate as? SourceEditorView.Coordinator)
        try await Task.sleep(nanoseconds: 50_000_000)
        let afterInstall = completing.folds.regionComputeCount

        for i in 0..<8 {
            probe!.marks = [SourceEditorViewTests.mark(NSRange(location: 0, length: 1), .warning, "m", index: i)]
            hosting!.rootView = FoldHost(probe: probe!)
        }
        XCTAssertEqual(completing.folds.regionComputeCount, afterInstall,
                       "updateNSView with unchanged text must not scan regions")

        // After a keystroke the cache is cold; the coordinator update path is
        // still `refreshFoldGutter(rescan: false)` (or nothing).
        completing.folds.shiftFolds(edit: NSRange(location: 0, length: 0), replacementLength: 0)
        XCTAssertFalse(completing.folds.cacheIsWarm)
        let afterShift = completing.folds.regionComputeCount
        for _ in 0..<8 {
            co!.refreshFoldGutter(rescan: false)
        }
        XCTAssertEqual(completing.folds.regionComputeCount, afterShift,
                       "rescan:false on a cold cache must not walk the buffer")

        for i in 0..<8 {
            probe!.marks = [SourceEditorViewTests.mark(NSRange(location: 0, length: 1), .error, "e", index: 100 + i)]
            hosting!.rootView = FoldHost(probe: probe!)
        }
        XCTAssertEqual(completing.folds.regionComputeCount, afterShift)

        weak let weakCo = co
        XCTAssertNotNil(weakCo)
        co = nil
        window.contentView = nil
        hosting = nil
        probe = nil
        let releaseDeadline = Date().addingTimeInterval(2)
        while Date() < releaseDeadline, weakCo != nil {
            try await Task.sleep(nanoseconds: 30_000_000)
        }
        XCTAssertNil(weakCo, "coordinator must deallocate when the view is torn down (gutter onToggleFold must not retain it)")
    }

    /// Replacing the bound text (revert, reload, another document) does not
    /// post `textDidChange`, so the fold gutter must invalidate and rescan
    /// for the new string — including after the highlighter table catches up
    /// with the new length (the length-mismatch guard otherwise clears it).
    /// Typing into a long document while a fold exists (lane REVIEW-APP):
    /// every keystroke used to revalidate the folds on the main thread, and
    /// since an edit always invalidates the region cache that was a whole
    /// buffer lex of every environment pair plus the outline per key. Above
    /// `foldScanOffMainUTF16` the revalidation waits for the debounced
    /// off-main rescan, which must still drop a fold an edit elsewhere broke.
    func testKeystrokesWhileFoldedDoNotScanALongBufferOnTheMainThread() async throws {
        try await typeBesideAFold(utf16: 2_000_000)
    }

    /// Nor a book chapter's: its scan is 5 to 10 ms, in the next key's way.
    func testKeystrokesWhileFoldedDoNotScanAChapterOnTheMainThread() async throws {
        try await typeBesideAFold(utf16: 40_000)
    }

    private func typeBesideAFold(utf16 size: Int) async throws {
        var text = "\\documentclass{article}\n\\begin{document}\n\\begin{itemize}\n\\item folded\n\\end{itemize}\n"
        let block = "\\section{Section}\nSome prose with a few words in it, then a display.\n\\begin{equation}\n  x = y\n\\end{equation}\n\n"
        while text.utf16.count < size { text += block }
        text += "tail\n\\end{document}\n"
        let ns = text as NSString
        XCTAssertGreaterThan(ns.length, SourceEditorView.Coordinator.foldScanOffMainUTF16)

        let probe = FoldHostProbe(text: text)
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled])
        var hosting: NSHostingView<FoldHost>? = NSHostingView(rootView: FoldHost(probe: probe))
        window.contentView = hosting
        window.orderFrontRegardless()
        defer { window.orderOut(nil); window.contentView = nil; hosting = nil }
        var found: NSTextView?
        let findDeadline = Date().addingTimeInterval(10)
        while Date() < findDeadline, found == nil {
            found = TypingBenchDriver.findTextView(in: [window.contentView!])
            if found == nil { try await Task.sleep(nanoseconds: 10_000_000) }
        }
        let tv = try XCTUnwrap(found as? CompletingTextView)
        let loadDeadline = Date().addingTimeInterval(10)
        while Date() < loadDeadline, tv.textStorage?.length != ns.length { try await Task.sleep(nanoseconds: 20_000_000) }
        XCTAssertEqual(tv.textStorage?.length, ns.length)

        let header = ns.range(of: "\\begin{itemize}").location
        XCTAssertTrue(tv.folds.foldInnermost(at: header, in: ns), "the itemize at the top folds")
        tv.foldingDidChange()
        let fold = try XCTUnwrap(tv.folds.folds.first)

        // Type at the tail, far below the fold.
        let tail = (tv.string as NSString).range(of: "tail\n").location
        tv.setSelectedRange(NSRange(location: tail, length: 0))
        let scans = tv.folds.regionComputeCount
        var worstMs = 0.0
        for ch in "abcdefghij" {
            let c0 = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID)
            tv.insertText(String(ch), replacementRange: tv.selectedRange())
            worstMs = max(worstMs, Double(clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) - c0) / 1e6)
        }
        print(String(format: "folded keystroke on %d K UTF-16: worst %.2f ms main-thread CPU, %d region scans on main",
                     ns.length / 1000, worstMs, tv.folds.regionComputeCount - scans))
        XCTAssertEqual(tv.folds.regionComputeCount, scans, "a keystroke must not lex the whole buffer on the main thread while folded")
        XCTAssertEqual(tv.folds.folds.first?.hidden, fold.hidden, "an edit below the fold leaves it where it was")

        // An unclosed verbatim above the fold swallows its `\begin{itemize}`
        // pair: the deferred revalidation drops the fold once the off-main
        // rescan lands.
        tv.setSelectedRange(NSRange(location: header, length: 0))
        tv.insertText("\\begin{verbatim}\n", replacementRange: tv.selectedRange())
        let dropDeadline = Date().addingTimeInterval(15)
        let inserted = Date()
        while Date() < dropDeadline, !tv.folds.isEmpty { try await Task.sleep(nanoseconds: 20_000_000) }
        print(String(format: "fold revalidated off main %.2f s after the breaking edit", Date().timeIntervalSince(inserted)))
        XCTAssertTrue(tv.folds.isEmpty, "a fold that no longer parses is dropped after the debounced rescan")
        XCTAssertEqual(tv.folds.regionComputeCount, scans, "that rescan ran off the main thread")
    }

    /// A chapter's triangles, found off the main thread, are the lines a scan
    /// of the text on screen gives; and a scan begun before an edit that adds
    /// a line above them all never shows its older lines after it.
    func testAChaptersTrianglesAreTheTextsAndAnOlderScanNeverWins() async throws {
        let block = "\\section{Section}\nSome prose with a few words in it, then a display.\n\\begin{equation}\n  x = y\n\\end{equation}\n\n"
        let text = "\\documentclass{article}\n\\begin{document}\n" + String(repeating: block, count: 400) + "\\end{document}\n"
        XCTAssertGreaterThan(text.utf16.count, SourceEditorView.Coordinator.foldScanOffMainUTF16)
        func lines(_ text: String) -> Set<Int> {
            var table = SyntaxHighlighter()
            table.reset(text as NSString)
            return Set(EditorFolding.regions(in: text as NSString).map { table.line(at: $0.header.location) })
        }
        let probe = FoldHostProbe(text: text)
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled])
        var hosting: NSHostingView<FoldHost>? = NSHostingView(rootView: FoldHost(probe: probe))
        window.contentView = hosting
        window.orderFrontRegardless()
        defer { window.orderOut(nil); window.contentView = nil; hosting = nil }
        func wait(_ what: String, _ done: () -> Bool) async throws {
            let deadline = Date().addingTimeInterval(15)
            while !done() {
                if Date() > deadline { return XCTFail("timed out: \(what)") }
                try await Task.sleep(nanoseconds: 5_000_000)
            }
        }
        var found: CompletingTextView?
        try await wait("the editor") {
            found = TypingBenchDriver.findTextView(in: [window.contentView!]) as? CompletingTextView
            return found != nil
        }
        let tv = try XCTUnwrap(found), co = try XCTUnwrap(tv.delegate as? SourceEditorView.Coordinator), gutter = try XCTUnwrap(co.gutter)
        let before = lines(text)
        try await wait("the chapter's triangles") { gutter.foldableLines == before }
        XCTAssertEqual(tv.folds.regionComputeCount, 0, "no scan on the main thread")

        tv.setSelectedRange(NSRange(location: 0, length: 0))
        tv.insertText("% one\n", replacementRange: tv.selectedRange()) // the cache is stale from here
        let generation = tv.folds.currentGeneration
        co.scanFoldRegionsOffMain(tv) // of the text with one line more
        tv.insertText("% two\n", replacementRange: tv.selectedRange()) // in the same turn: that scan is now the older one
        XCTAssertNotEqual(tv.folds.currentGeneration, generation)
        let after = lines(tv.string), older = lines("% one\n" + text)
        XCTAssertNotEqual(after, older)
        var sawOlder = false
        try await wait("the edited chapter's triangles") {
            sawOlder = sawOlder || gutter.foldableLines == older
            return tv.folds.cacheIsWarm && gutter.foldableLines == after
        }
        XCTAssertFalse(sawOlder, "the older scan's lines were shown")
        XCTAssertEqual(tv.folds.regionComputeCount, 0, "no scan on the main thread")
    }

    func testTextResetRescansFoldGutterForTheNewDocument() async throws {
        let documentA = "\\begin{itemize}\n\\item a\n\\end{itemize}\n"
        let documentB = "% lead-in\n% more\n\\begin{enumerate}\n\\item b\n\\end{enumerate}\n"
        func foldableLines(in text: String) -> Set<Int> {
            let ns = text as NSString
            var table = SyntaxHighlighter()
            table.reset(ns)
            return Set(EditorFolding.regions(in: ns).map { table.line(at: $0.header.location) })
        }
        let expectedA = foldableLines(in: documentA)
        let expectedB = foldableLines(in: documentB)
        XCTAssertEqual(expectedA, [0], "itemize header is line 0")
        XCTAssertEqual(expectedB, [2], "enumerate header is line 2 after the lead-in")

        var probe: FoldHostProbe? = FoldHostProbe(text: documentA)
        HostedWindowSupport.prepare()
        let window = HostedWindowSupport.window(contentRect: NSRect(x: 0, y: 0, width: 600, height: 400), styleMask: [.titled])
        var hosting: NSHostingView<FoldHost>? = NSHostingView(rootView: FoldHost(probe: probe!))
        window.contentView = hosting
        window.orderFrontRegardless()
        defer { window.orderOut(nil); hosting = nil; probe = nil }
        var found: NSTextView?
        let findDeadline = Date().addingTimeInterval(10)
        while Date() < findDeadline, found == nil {
            found = TypingBenchDriver.findTextView(in: [window.contentView!])
            if found == nil { try await Task.sleep(nanoseconds: 10_000_000) }
        }
        let tv = try XCTUnwrap(found)
        let co = try XCTUnwrap(tv.delegate as? SourceEditorView.Coordinator)
        let gutter = try XCTUnwrap(co.gutter)
        let installDeadline = Date().addingTimeInterval(2)
        while Date() < installDeadline, gutter.foldableLines != expectedA {
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        XCTAssertEqual(gutter.foldableLines, expectedA, "document A fold triangles")

        probe!.text = documentB
        hosting!.rootView = FoldHost(probe: probe!)
        let resetDeadline = Date().addingTimeInterval(2)
        while Date() < resetDeadline, tv.string != documentB || gutter.foldableLines != expectedB {
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        XCTAssertEqual(tv.string, documentB, "updateNSView must apply the bound text reset")
        XCTAssertEqual(gutter.foldableLines, expectedB,
                       "text reset must show B's foldable lines, not A's \(expectedA)")
    }

    private final class FoldHostProbe: ObservableObject {
        @Published var text: String
        @Published var marks: [EditorDiagnostics.Mark] = []
        init(text: String) { self.text = text }
    }

    private struct FoldHost: View {
        @ObservedObject var probe: FoldHostProbe
        var body: some View {
            SourceEditorView(
                text: $probe.text,
                marks: probe.marks
            )
        }
    }
}
