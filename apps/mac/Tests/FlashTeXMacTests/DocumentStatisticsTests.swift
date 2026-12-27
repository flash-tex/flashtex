import XCTest
import FlashTeXProtocol
@testable import FlashTeXMac

/// `DocumentStatistics` (GH68): a pure, synchronous texcount-style scan, so
/// every case here is a plain string in, `Result`/`Counts` out — no editor,
/// no threading. `WordCountModel`'s debounce/background behavior is exercised
/// separately below with a short async wait, matching `DocumentWatcherTests`'
/// convention for timing-sensitive assertions.
final class DocumentStatisticsTests: XCTestCase {
    private func doc(_ body: String) -> String { "\\documentclass{article}\n\\begin{document}\n\(body)\n\\end{document}\n" }

    func testPlainProseCountsWords() {
        let r = DocumentStatistics.analyze(doc("The quick brown fox jumps over the lazy dog."))
        XCTAssertEqual(r.counts.bodyWords, 9)
        XCTAssertEqual(r.counts.totalWords, 9)
    }

    /// #2701: Chinese, Japanese and Korean count per character, as
    /// texcount does; the expected numbers are TeX Live 2026's
    /// `texcount -utf8` on the same text.
    func testCJKCountsEachCharacterLikeTexcount() {
        let japanese = DocumentStatistics.analyze(doc("""
        \\section{日本語}
        吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。
        何でも薄暗いじめじめした所でニャーニャー泣いていた事だけは記憶している。
        \\textsf{ゴシック体のテキスト}。カタカナ、ひらがな、漢字。
        """))
        XCTAssertEqual(japanese.counts.bodyWords, 93, "texcount: 93+3 (c04-xecjk-japanese)")
        XCTAssertEqual(japanese.counts.headerWords, 3)
        let cases: [(String, Int)] = [
            ("한국어 문장", 5), ("「猫」", 3), ("a　b", 2), ("ａ！ｂ", 2), ("猫！猫", 2), ("猫abc猫", 3),
            ("abc。def", 3), ("ｱｲｳ", 3), ("ＡＢＣ", 1), ("1２３", 1), ("〜〇・ー", 4), ("café naïve", 2),
        ]
        for (text, words) in cases {
            XCTAssertEqual(DocumentStatistics.analyze(doc(text)).counts.bodyWords, words, text)
        }
    }

    func testHyphenatedAndApostropheWordsCountAsOne() {
        let r = DocumentStatistics.analyze(doc("A well-known result: don't panic."))
        // "A", "well-known", "result", "don't", "panic" = 5
        XCTAssertEqual(r.counts.bodyWords, 5)
    }

    func testPreambleIsSkipped() {
        let text = "\\documentclass{article}\n\\title{Ignored Preamble Words Here}\n\\begin{document}\nOne two three.\n\\end{document}\n"
        let r = DocumentStatistics.analyze(text)
        XCTAssertEqual(r.counts.bodyWords, 3)
    }

    func testDocumentFragmentWithNoPreambleCountsEverything() {
        // No \begin{document} at all: the whole string is body text.
        let r = DocumentStatistics.analyze("One two three four.")
        XCTAssertEqual(r.counts.bodyWords, 4)
    }

    func testCommentsAreStripped() {
        let r = DocumentStatistics.analyze(doc("Visible words. % these words do not count\nMore visible words."))
        XCTAssertEqual(r.counts.bodyWords, 5) // Visible words More visible words
    }

    func testEscapedPercentIsNotACommentStart() {
        // `\%` must not start a comment; only a bare `%` does, and only to end of line.
        let r = DocumentStatistics.analyze(doc("One hundred\\% is fine. % comment word\nBut visible."))
        XCTAssertEqual(r.counts.bodyWords, 6) // One hundred is fine But visible; "comment"/"word" excluded
    }

    func testSectioningCommandsCountAsHeaderWordsAndProduceABreakdownEntry() {
        let r = DocumentStatistics.analyze(doc("\\section{Introduction to Widgets}\nBody text here.\n\\subsection{Details}\nMore body text."))
        XCTAssertEqual(r.counts.headerWords, 4) // "Introduction to Widgets" (3) + "Details" (1)
        XCTAssertEqual(r.sections.count, 2)
        guard r.sections.count == 2 else { return XCTFail("expected two sections, got \(r.sections.count)") }
        XCTAssertEqual(r.sections[0].title, "Introduction to Widgets")
        XCTAssertEqual(r.sections[0].level, 1)
        XCTAssertEqual(r.sections[1].title, "Details")
        XCTAssertEqual(r.sections[1].level, 2)
    }

    func testBodyWordsAfterASectionAreAttributedToThatSection() {
        let r = DocumentStatistics.analyze(doc("\\section{First}\nOne two three.\n\\section{Second}\nFour five."))
        XCTAssertEqual(r.sections[0].counts.bodyWords, 3)
        XCTAssertEqual(r.sections[1].counts.bodyWords, 2)
    }

    func testCaptionWordsAreCountedSeparatelyFromBody() {
        let r = DocumentStatistics.analyze(doc("\\begin{figure}\nBody words near the figure.\n\\caption{A caption with five words}\n\\end{figure}"))
        XCTAssertEqual(r.counts.captionWords, 5)
        XCTAssertEqual(r.counts.bodyWords, 5) // "Body words near the figure"
    }

    func testInlineMathIsCountedAsABlockAndExcludedFromWords() {
        let r = DocumentStatistics.analyze(doc("Let $a + b = c$ be an equation and \\(x^2\\) too."))
        XCTAssertEqual(r.counts.inlineMath, 2)
        XCTAssertEqual(r.counts.displayMath, 0)
        // "Let", "be", "an", "equation", "and", "too" = 6; math content excluded
        XCTAssertEqual(r.counts.bodyWords, 6)
    }

    func testDisplayMathDelimitersAndEnvironmentsAreCounted() {
        let r = DocumentStatistics.analyze(doc("Before.\n\\[a^2+b^2=c^2\\]\nMiddle.\n\\begin{equation}\nE=mc^2\n\\end{equation}\nAfter. $$x=y$$ Done."))
        XCTAssertEqual(r.counts.displayMath, 3)
        XCTAssertEqual(r.counts.inlineMath, 0)
        XCTAssertEqual(r.counts.bodyWords, 4) // Before Middle After Done
    }

    func testVerbatimContentIsNotCountedAndNotScannedForCommands() {
        let r = DocumentStatistics.analyze(doc("Real word.\n\\begin{verbatim}\n\\section{Not a section} fake $not math$\n\\end{verbatim}\nAnother real word."))
        XCTAssertEqual(r.counts.bodyWords, 5) // "Real word" (2) + "Another real word" (3)
        XCTAssertTrue(r.sections.isEmpty)
        XCTAssertEqual(r.counts.inlineMath, 0)
    }

    func testInlineVerbIsSkipped() {
        let r = DocumentStatistics.analyze(doc("Type \\verb|\\section{x}| literally then continue."))
        XCTAssertTrue(r.sections.isEmpty)
        XCTAssertEqual(r.counts.bodyWords, 4) // Type literally then continue
    }

    func testLabelRefCiteAndIncludeArgumentsAreSkippedEntirely() {
        let r = DocumentStatistics.analyze(doc(
            "See \\ref{eq:one} and \\cite{knuth1986} for details.\n" +
            "\\label{sec:intro}\n" +
            "\\input{chapter-two}\n" +
            "\\includegraphics[width=3cm]{diagram.png}\n" +
            "Final word."
        ))
        // See and for details Final word = 6; none of eq:one/knuth1986/sec:intro/chapter-two/diagram.png/width=3cm counted
        XCTAssertEqual(r.counts.bodyWords, 6)
    }

    func testFormattingCommandsAreTransparentAndTheirArgumentTextCounts() {
        let r = DocumentStatistics.analyze(doc("This is \\textbf{very important} and \\emph{emphasized} text."))
        XCTAssertEqual(r.counts.bodyWords, 7) // This is very important and emphasized text
    }

    func testHrefSkipsTheURLButCountsTheDisplayText() {
        let r = DocumentStatistics.analyze(doc("Visit \\href{https://example.com/path}{our website} today."))
        XCTAssertEqual(r.counts.bodyWords, 4) // Visit our website today
    }

    func testSelectionWordCount() {
        let text = "One two three four five."
        let ns = text as NSString
        let range = ns.range(of: "two three four")
        XCTAssertEqual(DocumentStatistics.wordCount(inSelection: text, utf16Range: range), 3)
    }

    func testSelectionWordCountEmptyRangeIsZero() {
        XCTAssertEqual(DocumentStatistics.wordCount(inSelection: "One two", utf16Range: NSRange(location: 0, length: 0)), 0)
    }

    func testAggregateAcrossMultipleDocumentsSumsAndTagsSections() {
        let a = doc("\\section{A}\nOne two.")
        let b = doc("\\section{B}\nThree four five.")
        let agg = DocumentStatistics.analyze(documents: [(path: "main.tex", text: a), (path: "chapter2.tex", text: b)])
        XCTAssertEqual(agg.total.bodyWords, 5)
        XCTAssertEqual(agg.documentCount, 2)
        XCTAssertEqual(agg.sections.count, 2)
        guard agg.sections.count == 2 else { return XCTFail("expected two sections, got \(agg.sections.count)") }
        XCTAssertEqual(agg.sections[0].documentPath, "main.tex")
        XCTAssertEqual(agg.sections[1].documentPath, "chapter2.tex")
    }

    func testAggregateSingleDocumentLeavesDocumentPathNil() {
        let agg = DocumentStatistics.analyze(documents: [(path: "main.tex", text: doc("\\section{A}\nOne two."))])
        XCTAssertNil(agg.sections[0].documentPath)
    }

    func testOversizedDocumentIsMarkedTruncatedNotScanned() {
        let huge = String(repeating: "word ", count: (DocumentStatistics.maxScannedBytes / 5) + 100)
        let r = DocumentStatistics.analyze(huge)
        XCTAssertTrue(r.truncated)
        XCTAssertEqual(r.counts.totalWords, 0)
    }

    /// The cases of `flashtex count` (`crates/flashtex-build`), so that the
    /// app and the command line give the same number.
    func testTheCasesOfFlashtexCount() throws {
        // …/apps/mac/Tests/FlashTeXMacTests/this file
        let root = ProcessInfo.processInfo.environment["FLASHTEX_REPO"].map { URL(fileURLWithPath: $0) }
            ?? (0..<5).reduce(URL(fileURLWithPath: #filePath)) { url, _ in url.deletingLastPathComponent() }
        let data = try Data(contentsOf: root.appendingPathComponent("crates/flashtex-build/tests/word-count.json"))
        let cases = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [[Any]])
        XCTAssertGreaterThan(cases.count, 30)
        for c in cases {
            let text = try XCTUnwrap(c.first as? String), words = try XCTUnwrap(c.last as? Int)
            XCTAssertEqual(DocumentStatistics.analyze(doc(text)).counts.totalWords, words, text)
        }
    }

    func testEachPartHasItsOwnCount() {
        let r = DocumentStatistics.analyze(doc("""
        \\section[Short]{A \\emph{long} title\\label{x}}
        Text\\footnote{A note {here}.} more.
        \\begin{table}[ht]\\caption[s]{What it \\textbf{is}}\\begin{tabular}{l@{ x }c}a & b \\\\[2pt] c\\footnote{d}\\end{tabular}\\end{table}
        \\subsection*{G\\"odel's \\'Etude \\& {\\ss}}
        x
        """))
        let c = r.counts
        XCTAssertEqual([c.bodyWords, c.tableWords, c.headerWords, c.captionWords, c.footnoteWords], [3, 3, 6, 3, 4])
        XCTAssertEqual(r.sections.map(\.title), ["A long title", "G\u{F6}del's \u{C9}tude & \u{DF}"])
        XCTAssertEqual(r.sections.map(\.counts.totalWords), [15, 4], "a heading's words are its own section's")
    }

    func testIncludedFilesCountWhereTheyAreRead() {
        let main = "\\input{macros}\n" + doc("\\section{A}\nx\n\\input{one}\ny\n% \\input{two}\n\\input{fig.tikz}\\input{one}")
        let files = [
            ("main.tex", main), ("macros.tex", "no words"), ("one.tex", "a \\input{one}\\section{B} b"), ("two.tex", "c d"),
            ("fig.tikz", "\\draw (0,0);"),
        ].map { (path: $0.0, text: $0.1) }
        let project = DocumentStatistics.analyze(documents: files, isProject: true)
        XCTAssertEqual(project.total.bodyWords, 6)
        XCTAssertEqual(project.sections.map(\.title), ["A", "B", "B"])
        XCTAssertEqual(project.sections.map(\.documentPath), ["main.tex", "one.tex", "one.tex"])
        XCTAssertEqual(project.sections.map(\.counts.bodyWords), [2, 3, 1], "what follows is the last heading's")
        // Open documents: those that nothing reads are added.
        XCTAssertEqual(DocumentStatistics.analyze(documents: files).total.bodyWords, 10)
    }

    func testBrokenSourcesEnd() {
        for t in ["\\", "{", "}", "}}a", "$", "$$a", "\\(", "\\[a", "\\begin", "\\begin{", "\\begin{align}", "\\section", "\\section{a",
                  "\\textcolor{a", "\\verb", "\\verb|", "\\input", "\\input{", "\\def\\x", "\\let", "\\tikz", "\\item[", "\\\\[", "\\only<",
                  "\\iffalse", "\\hskip", "%", "\\'", "\\import{a}", "\\c", "\u{E9}\\", "\\cite[", "{\\", "\\end{tabular}"] {
            for all in [t, "a \(t)", t + " b", t + "\u{E9}", doc(t)] { _ = DocumentStatistics.analyze(all) }
        }
    }

    // MARK: real-world fixture (evidence for the GH68 gate: does not regress on HW1-sized docs)

    /// Perf evidence for the GH68 gate ("must not regress typing latency"):
    /// best-of-5 scan time for HW1 and a synthesized ~500 KB document, printed
    /// unconditionally; the bound (well under the 300 ms debounce interval,
    /// which itself runs off the main thread) is only enforced under a quiet
    /// 1-minute load average, matching `CompletionLatencyTests`' convention.
    func testScanTimeOnHW1AndA500KBDocument() throws {
        guard let repo = ProcessInfo.processInfo.environment["FLASHTEX_REPO"] else {
            throw XCTSkip("FLASHTEX_REPO not set; run via `FLASHTEX_REPO=$(git rev-parse --show-toplevel) swift test`")
        }
        var load = [0.0, 0.0, 0.0]
        getloadavg(&load, 3)
        let quiet = load[0] < 20

        func bestOf(_ n: Int, _ body: () -> Void) -> Double {
            var best = Double.greatestFiniteMagnitude
            for _ in 0..<n {
                let start = DispatchTime.now()
                body()
                let ms = Double(DispatchTime.now().uptimeNanoseconds - start.uptimeNanoseconds) / 1_000_000
                best = min(best, ms)
            }
            return best
        }

        let hw1URL = URL(fileURLWithPath: repo).appendingPathComponent("fixtures/real-world/hw1/HW1.tex")
        let hw1 = try String(contentsOf: hw1URL, encoding: .utf8)
        let hw1Ms = bestOf(5) { _ = DocumentStatistics.analyze(hw1) }

        // Repeat HW1's own content (real LaTeX shape: prose, math, sections,
        // comments, macros) out to ~500 KB rather than synthetic filler; one
        // document, as nothing after `\end{document}` is scanned.
        let begin = try XCTUnwrap(hw1.range(of: "\\begin{document}")), end = try XCTUnwrap(hw1.range(of: "\\end{document}"))
        var big = String(hw1[..<begin.upperBound])
        while big.utf8.count < 500_000 { big += hw1[begin.upperBound..<end.lowerBound] }
        big += "\\end{document}\n"
        let bigMs = bestOf(5) { _ = DocumentStatistics.analyze(big) }

        print("[DocumentStatistics perf] HW1 (\(hw1.utf8.count) bytes): \(String(format: "%.2f", hw1Ms)) ms; "
              + "500KB doc (\(big.utf8.count) bytes): \(String(format: "%.2f", bigMs)) ms; load1=\(load[0]) quiet=\(quiet)")

        guard quiet else { throw XCTSkip("1-min load \(load[0]) >= 20; timing not enforced, see printed numbers") }
        XCTAssertLessThan(hw1Ms, 20, "HW1-sized scan should be well under the 300 ms debounce interval")
        XCTAssertLessThan(bigMs, 150, "a 500 KB scan should still leave headroom under the 300 ms debounce interval")
    }

    func testHW1FixtureCountsAreSane() throws {
        guard let repo = ProcessInfo.processInfo.environment["FLASHTEX_REPO"] else {
            throw XCTSkip("FLASHTEX_REPO not set; run via `FLASHTEX_REPO=$(git rev-parse --show-toplevel) swift test`")
        }
        let url = URL(fileURLWithPath: repo).appendingPathComponent("fixtures/real-world/hw1/HW1.tex")
        let text = try String(contentsOf: url, encoding: .utf8)
        let r = DocumentStatistics.analyze(text)
        XCTAssertFalse(r.truncated)
        XCTAssertGreaterThan(r.counts.totalWords, 100)
        XCTAssertGreaterThan(r.counts.displayMath + r.counts.inlineMath, 0)
        XCTAssertFalse(r.sections.isEmpty) // \subsection* from the \problem macro
    }
}

/// `WordCountModel`'s debounce/background contract: a scheduled update is
/// published on the main actor, and only the most recent schedule's result
/// survives a burst — the same shape `DocumentWatcherTests` uses for its own
/// coalesced-delivery assertions. These tests inject an immediate scheduler
/// and run scans synchronously inline, so the whole schedule→scan→publish
/// pipeline needs no real wall-clock wait at all; production still
/// debounces on the main queue and still scans on a background queue.
@MainActor
final class WordCountModelTests: XCTestCase {
    /// Synchronous pipeline: the debounce fires immediately and the
    /// background scan runs inline, so the only remaining hop is the
    /// `Task { @MainActor }` publish inside `recompute`.
    private func makeModel() -> WordCountModel {
        let model = WordCountModel()
        model.scheduleDebounce = { _, item in item.perform() }
        model.recomputeExecutor = { work in work() }
        return model
    }

    /// Deterministically waits on the publication itself, via
    /// `onRecomputeSettled` — not on unstructured `Task { @MainActor }`
    /// jobs running in enqueue order, which Swift concurrency does not
    /// document as guaranteed. `settles` counts every `recompute` cycle
    /// that has reached its publish decision (published or superseded), not
    /// just successful publishes, so a caller that triggered N updates
    /// should await exactly N settles even when only the last one publishes.
    /// Must be called after the trigger(s) it is waiting on and before any
    /// other `await` in the same test, so the hook is armed before the
    /// already-enqueued Task(s) get a chance to run.
    /// Bounded: if the settles never arrive (a missed settle callback — a
    /// real bug elsewhere or a future regression), this gives up after
    /// `timeoutSeconds` instead of hanging the whole suite forever. A few
    /// seconds is plenty: the seam below is fully synchronous, so the only
    /// hop is the `Task { @MainActor }` publish. Both the hook and the
    /// timeout run on the main actor, so `settled` is never raced.
    /// Returns `true` when all `settles` arrived before the timeout and
    /// `false` when the timeout fired first. The Bool — rather than an
    /// `XCTFail` here — lets a test assert on the timeout path itself as
    /// its own expected outcome; happy-path callers assert the result.
    @discardableResult
    private func published(_ model: WordCountModel, settles: Int = 1, timeoutSeconds: UInt64 = 5) async -> Bool {
        var remaining = settles
        var settled = false
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            model.onRecomputeSettled = {
                remaining -= 1
                if remaining <= 0, !settled {
                    settled = true
                    model.onRecomputeSettled = nil
                    continuation.resume()
                }
            }
            Task { @MainActor in
                try? await Task.sleep(nanoseconds: timeoutSeconds * 1_000_000_000)
                if !settled {
                    settled = true
                    model.onRecomputeSettled = nil
                    continuation.resume()
                }
            }
        }
        return remaining <= 0
    }

    func testScheduleUpdateEventuallyPublishesTotals() async {
        let model = makeModel()
        model.scheduleUpdate(documents: [.init(path: "main.tex", text: "One two three.")])
        let didPublish = await published(model)
        XCTAssertTrue(didPublish, "recompute should settle within the timeout")
        XCTAssertEqual(model.total?.totalWords, 3)
    }

    func testOnlyTheLastScheduledUpdateWins() async {
        let model = makeModel()
        model.scheduleUpdate(documents: [.init(path: "main.tex", text: "One.")])
        model.scheduleUpdate(documents: [.init(path: "main.tex", text: "One two three four.")])
        let didSettle = await published(model, settles: 2)
        XCTAssertTrue(didSettle, "both recomputes should settle within the timeout")
        XCTAssertEqual(model.total?.totalWords, 4)
    }

    func testPublishedWaitReportsTimeoutInsteadOfHanging() async {
        let model = makeModel()
        // Swallow the scan work so no publish — and therefore no settle —
        // ever fires. The bounded wait must give up and report `false`
        // after `timeoutSeconds` instead of hanging the suite on the
        // production-length default.
        model.recomputeExecutor = { _ in }
        model.scheduleUpdate(documents: [.init(path: "main.tex", text: "One two three.")])
        let ok = await published(model, settles: 1, timeoutSeconds: 1)
        XCTAssertFalse(ok, "published() should return false when no settle arrives before the timeout")
    }

    func testCancelledScheduleNeverPublishesItsResult() async throws {
        // `debounceInterval` is a `static let`: if the environment forces it
        // to 0, `scheduleUpdate` calls `item.perform()` itself and never
        // reaches the injected `scheduleDebounce` at all, so `captured` would
        // stay empty and `captured[0]` below would crash. Skip rather than
        // crash if some other process in this run set that override.
        try XCTSkipIf(
            WordCountModel.debounceInterval == 0,
            "FLASHTEX_WORDCOUNT_DEBOUNCE_MS=0 bypasses scheduleDebounce entirely"
        )
        let model = makeModel()
        // Capturing scheduler: neither item runs until we say so, so the
        // second `scheduleUpdate` must cancel the still-pending first item —
        // the real production coalescing path (`debounce?.cancel()`).
        var captured: [DispatchWorkItem] = []
        model.scheduleDebounce = { _, item in captured.append(item) }
        model.scheduleUpdate(documents: [.init(path: "main.tex", text: "One.")])
        model.scheduleUpdate(documents: [.init(path: "main.tex", text: "One two three four.")])
        XCTAssertEqual(captured.count, 2)
        guard captured.count == 2 else { return XCTFail("expected two captured work items, got \(captured.count)") }
        XCTAssertTrue(captured[0].isCancelled)

        // `DispatchWorkItem.perform()` on a cancelled item is a no-op — it
        // never reaches `recompute` at all (verified: a print inside
        // `recompute` never fires for `captured[0].perform()` here). So
        // `captured[0]` above already proves `debounce?.cancel()` was called,
        // but it cannot exercise the `generation` guard as an independent
        // second line of defense — that needs a call that actually reaches
        // `recompute` with a stale generation, bypassing `DispatchWorkItem`
        // entirely. `recompute` is `internal` (not `private`) precisely so
        // this test can do that directly.
        model.recompute([("main.tex", "One.")], generation: 1)
        await published(model)
        XCTAssertNil(
            model.total,
            "a stale generation (1, superseded by the second scheduleUpdate's 2) must never publish, even called directly"
        )

        // The real, current update still runs and publishes normally.
        captured[1].perform()
        await published(model)
        XCTAssertEqual(model.total?.totalWords, 4)
    }
}

/// #2797: the status-bar count is the compiled document's — the entry plus
/// every file of its include closure, open or not, in reading order — and
/// does not change with which tabs happen to be open.
@MainActor
final class WordCountProjectTests: XCTestCase {
    private var root: URL!

    /// main.tex (3 words) \include{ch1} (4) \input{ch2} (3), which \input{sub} (4): 14 words.
    static let mainText = "\\documentclass{book}\n\\begin{document}\nMain words here.\n\\include{ch1}\n\\input{ch2}\n\\end{document}\n"
    static let files = [
        "main.tex": mainText,
        "ch1.tex": "\\chapter{One}\nAlpha beta gamma.\n",
        "ch2.tex": "\\section{Two}\nDelta epsilon.\n\\input{sub}\n",
        "sub.tex": "Zeta eta theta iota.\n",
        "stray.tex": "Not included by the entry, so never counted.\n",
    ]

    override func setUpWithError() throws {
        root = FileManager.default.temporaryDirectory.resolvingSymlinksInPath()
            .appendingPathComponent("wordcount-project-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        for (name, text) in Self.files { try text.write(to: root.appendingPathComponent(name), atomically: true, encoding: .utf8) }
    }

    override func tearDownWithError() throws { try? FileManager.default.removeItem(at: root) }

    private func inputs(open: [String: String]) -> ProjectDocuments.DiscoveryInputs {
        ProjectDocuments.DiscoveryInputs(entryPath: "main.tex", texts: open, root: root)
    }

    private func count(_ inputs: ProjectDocuments.DiscoveryInputs) async -> WordCountModel {
        let model = WordCountModel()
        model.scheduleDebounce = { _, item in item.perform() }
        model.recomputeExecutor = { work in work() }
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            model.onRecomputeSettled = { model.onRecomputeSettled = nil; continuation.resume() }
            model.scheduleUpdate(project: { inputs })
        }
        return model
    }

    func testTheClosureIsReadInReadingOrderWhetherOpenOrNot() {
        let texts = ProjectDocuments.closureTexts(inputs(open: ["main.tex": Self.mainText]))
        XCTAssertEqual(texts.map(\.path), ["main.tex", "ch1.tex", "ch2.tex", "sub.tex"], "entry first, then depth-first in source order; stray.tex is not included")
        XCTAssertEqual(texts.last?.text, Self.files["sub.tex"], "an unopened include is read from disk")
    }

    func testTheCountDoesNotDependOnWhichTabsAreOpen() async {
        let onlyEntry = await count(inputs(open: ["main.tex": Self.mainText]))
        XCTAssertEqual(onlyEntry.total?.totalWords, 14)
        XCTAssertEqual(onlyEntry.documentCount, 4)
        XCTAssertEqual(onlyEntry.sections.map(\.title), ["One", "Two"], "sections in reading order")
        XCTAssertEqual(onlyEntry.sections.map(\.documentPath), ["ch1.tex", "ch2.tex"])

        // Opening the chapters (and an unrelated file) as tabs changes nothing.
        var open = Self.files
        open["main.tex"] = Self.mainText
        let allOpen = await count(inputs(open: open))
        XCTAssertEqual(allOpen.total, onlyEntry.total)
        XCTAssertEqual(allOpen.sections, onlyEntry.sections)
    }

    func testAnOpenIncludeCountsItsUnsavedBuffer() async {
        let edited = await count(inputs(open: ["main.tex": Self.mainText, "sub.tex": "Zeta.\n"]))
        XCTAssertEqual(edited.total?.totalWords, 11, "sub.tex's buffer (1 word), not its file (4)")
    }

    /// A row of the popover goes to its heading, in a chapter that is not open too.
    func testASectionRowGoesToItsHeading() async throws {
        let model = ShellModel()
        XCTAssertEqual(model.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        let words = await count(model.project.discoveryInputs())
        let two = try XCTUnwrap(words.sections.last)
        await model.reveal(counted: two)
        XCTAssertEqual(model.activePath, "ch2.tex")
        XCTAssertEqual(model.selection?.nsRange, (model.activeText as NSString).range(of: "\\section{Two}"))
    }

    func testTheShellModelsProjectSeedsTheCount() async throws {
        let model = ShellModel()
        XCTAssertEqual(model.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        XCTAssertEqual(model.documents.map(\.path), ["main.tex"], "no chapter is open")
        let words = await count(model.project.discoveryInputs())
        XCTAssertEqual(words.total?.totalWords, 14)
    }
}
