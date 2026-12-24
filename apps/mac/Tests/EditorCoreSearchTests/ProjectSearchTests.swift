import XCTest
@testable import FlashTeXEditorCore

/// Find in Project's core (ProjectSearch.swift): the query options, the
/// capped search, line and preview bookkeeping, `$1` templates and the edit
/// validation a Replace relies on. Every expected value here was also
/// produced by an independent port of the same rules (Python `regex`), run
/// on the same inputs, before this file was written.
final class ProjectSearchTests: XCTestCase {
    typealias PS = ProjectSearch

    private func matcher(_ text: String, matchCase: Bool = false, wholeWord: Bool = false, regex: Bool = false) throws -> PS.Matcher {
        try PS.Matcher.make(PS.Query(text: text, matchCase: matchCase, wholeWord: wholeWord, isRegex: regex)).get()
    }

    private func search(_ text: String, _ query: String, matchCase: Bool = false, wholeWord: Bool = false, regex: Bool = false,
                        limits: PS.Limits = PS.Limits()) throws -> PS.Results {
        let m = try matcher(query, matchCase: matchCase, wholeWord: wholeWord, regex: regex)
        return PS.search([PS.Source(path: "a.tex", text: text)], matcher: m, limits: limits)
    }

    /// `location:length@line:column` of every hit, in order.
    private func spots(_ results: PS.Results) -> [String] {
        results.files.flatMap(\.hits).map { "\($0.location):\($0.length)@\($0.line):\($0.column)" }
    }

    private func replaced(_ results: PS.Results, with template: String) -> [String] {
        PS.replacements(in: results, template: template, isChosen: { _ in true }).map { $0.applied() }
    }

    // MARK: options

    func testMatchCaseWithUnicode() throws {
        let text = "Café CAFÉ café cafe"
        XCTAssertEqual(spots(try search(text, "café")), ["0:4@1:1", "5:4@1:6", "10:4@1:11"])
        XCTAssertEqual(spots(try search(text, "café", matchCase: true)), ["10:4@1:11"])
    }

    func testWholeWordIsUnicodeAware() throws {
        // `überall` continues the word, `Über_x` continues it with `_`,
        // `xüber` is preceded by a letter; `Über.` ends at punctuation.
        let text = "über überall Über_x xüber Über."
        XCTAssertEqual(spots(try search(text, "über", wholeWord: true)), ["0:4@1:1", "26:4@1:27"])
        XCTAssertEqual(spots(try search(text, "über", matchCase: true, wholeWord: true)), ["0:4@1:1"])
    }

    func testWholeWordAcceptsQueriesThatStartOrEndWithSymbols() throws {
        // A query starting with `\` may follow anything; `\labelx` continues the word.
        XCTAssertEqual(spots(try search("\\label{a} \\labelx \\label", "\\label", wholeWord: true)), ["0:6@1:1", "18:6@1:19"])
    }

    func testLiteralQueryEscapesRegexSyntax() throws {
        XCTAssertEqual(spots(try search("f(x) = (", "(")), ["1:1@1:2", "7:1@1:8"])
        XCTAssertEqual(spots(try search("a.b axb", "a.b")), ["0:3@1:1"])
    }

    // MARK: regular expressions

    func testRegexWithTemplate() throws {
        let r = try search("a \\emph{x} b \\emph{yy}", "\\\\emph\\{([^}]*)\\}", regex: true)
        XCTAssertEqual(spots(r), ["2:8@1:3", "13:9@1:14"])
        XCTAssertEqual(r.files[0].hits[1].groups, ["\\emph{yy}", "yy"])
        XCTAssertEqual(replaced(r, with: "\\textit{$1}"), ["a \\textit{x} b \\textit{yy}"])
    }

    func testTemplateExpansion() {
        let groups: [String?] = ["ab", "a", nil, "c", "d", "e", "f", "g", "h", "i", "J"]
        // `$$`, `$&`, `$0`, `$1`, a group that did not take part (`$2`),
        // two digits when group 10 exists, `$1` then a literal `x`, `$9`, a
        // lone `$`, `$a` and a backslash kept literally, a trailing `$`.
        XCTAssertEqual(PS.expand(template: "$$ $& $0 $1 $2 $10 $1x $9 $ $a \\1 $", groups: groups), "$ ab ab a  J ax i $ $a \\1 $")
        // `$12` with only groups 0–2: group 1 then `2`; `$01` is group 1;
        // `$3` names no group and stays.
        XCTAssertEqual(PS.expand(template: "$12 $01 $3", groups: ["m", "x", "y"]), "x2 x $3")
    }

    func testLiteralReplacementIsVerbatim() throws {
        let r = try search("cost: 5 USD", "USD")
        XCTAssertEqual(replaced(r, with: "$1 \\$"), ["cost: 5 $1 \\$"])
    }

    func testInvalidRegexIsAProblemNotACrash() {
        XCTAssertEqual(PS.Matcher.make(PS.Query(text: "(", isRegex: true)).map(\.query), .failure(.invalidPattern(invalidReason("("))))
        XCTAssertEqual(PS.Matcher.make(PS.Query(text: "")).map(\.query), .failure(.empty))
        // Wrapped for whole word this would compile; the user's own pattern does not.
        if case .success = PS.Matcher.make(PS.Query(text: "a)(?:b", wholeWord: true, isRegex: true)) { XCTFail("a)(?:b is not a valid pattern") }
        // An unterminated \Q…: closed before the whole-word wrapper.
        XCTAssertEqual(spots(try search("a) xa) a)b", "\\Qa)", wholeWord: true, regex: true)), ["0:2@1:1", "7:2@1:8"])
    }

    private func invalidReason(_ pattern: String) -> String {
        do { _ = try NSRegularExpression(pattern: pattern, options: [.anchorsMatchLines, .caseInsensitive]); return "" }
        catch { return (error as NSError).localizedDescription }
    }

    func testUnterminatedQuoteDetection() {
        XCTAssertTrue(PS.endsInsideQuote("\\Qa)"))
        XCTAssertFalse(PS.endsInsideQuote("\\Qa\\E"))
        XCTAssertFalse(PS.endsInsideQuote("\\\\Q"))
        XCTAssertTrue(PS.endsInsideQuote("x\\Q\\\\"))
    }

    // MARK: zero-length matches

    func testZeroLengthMatchesAdvanceAndReplace() throws {
        let starts = try search("a\nb\nc", "^", regex: true)
        XCTAssertEqual(spots(starts), ["0:0@1:1", "2:0@2:1", "4:0@3:1"])
        XCTAssertEqual(replaced(starts, with: "> "), ["> a\n> b\n> c"])
        let stars = try search("axb", "x*", regex: true)
        XCTAssertEqual(spots(stars), ["0:0@1:1", "1:1@1:2", "2:0@1:3", "3:0@1:4"])
        XCTAssertEqual(replaced(stars, with: "-"), ["-a--b-"])
    }

    func testZeroLengthMatchesCountAgainstTheCap() throws {
        let r = try search("aaaa", "(?=a)", regex: true, limits: PS.Limits(maxHits: 2))
        XCTAssertEqual(spots(r), ["0:0@1:1", "1:0@1:2"])
        XCTAssertTrue(r.truncated)
    }

    // MARK: lines

    func testCRLFAndLoneCRLines() throws {
        let text = "one\r\ntwo\r\nthree\rfour"
        XCTAssertEqual(PS.lineStarts(of: text), [0, 5, 10, 16])
        let r = try search(text, "t")
        XCTAssertEqual(spots(r), ["5:1@2:1", "10:1@3:1"])
        XCTAssertEqual(r.files[0].hits.map(\.preview), ["two", "three"])
        XCTAssertEqual(spots(try search(text, "f")), ["16:1@4:1"])
    }

    func testUTF16OffsetsWithEmoji() throws {
        let text = "😀 x 👍🏽 x"
        let r = try search(text, "x")
        XCTAssertEqual(spots(r), ["3:1@1:4", "10:1@1:11"])
        let plan = try XCTUnwrap(PS.replacements(in: r, template: "yy", isChosen: { _ in true }).first)
        XCTAssertEqual(plan.applied(), "😀 yy 👍🏽 yy")
        XCTAssertEqual(plan.caretAfter(4), 5)
        XCTAssertEqual(plan.caretAfter(5), 6)
        XCTAssertEqual(plan.caretAfter(11), 13)
        // Never between the halves of a surrogate pair; between the two
        // scalars of 👍🏽 is a scalar boundary and allowed.
        XCTAssertNil(PS.FileEdits.make(path: "a", text: text, edits: [PS.Edit(location: 1, length: 0, text: "z")]))
        XCTAssertNotNil(PS.FileEdits.make(path: "a", text: text, edits: [PS.Edit(location: 5, length: 2, text: "z")]))
        XCTAssertNotNil(PS.FileEdits.make(path: "a", text: text, edits: [PS.Edit(location: 5, length: 4, text: "z")]))
    }

    // MARK: previews

    func testLongLinePreviewIsElidedAroundTheMatch() throws {
        let text = "  " + String(repeating: "a", count: 200) + "NEEDLE" + String(repeating: "b", count: 200)
        let hit = try XCTUnwrap(try search(text, "needle").files.first?.hits.first)
        XCTAssertEqual(hit.column, 203)
        XCTAssertEqual(hit.preview, "…" + String(repeating: "a", count: 40) + "NEEDLE" + String(repeating: "b", count: 114) + "…")
        XCTAssertEqual(hit.previewMatchLocation, 41)
        XCTAssertEqual(hit.previewMatchLength, 6)
        XCTAssertEqual((hit.preview as NSString).substring(with: NSRange(location: hit.previewMatchLocation, length: hit.previewMatchLength)), "NEEDLE")
    }

    func testPreviewDropsIndentationAndNeverSplitsACharacter() throws {
        let indented = try XCTUnwrap(try search("\t  \\section{Intro}  ", "intro").files.first?.hits.first)
        XCTAssertEqual(indented.preview, "\\section{Intro}  ")
        XCTAssertEqual(indented.previewMatchLocation, 9)
        // The window would start on the second half of 😀: it widens to the whole emoji.
        let text = String(repeating: "x", count: 300) + "😀123456789END"
        let hit = try XCTUnwrap(try search(text, "end", limits: PS.Limits(maxHits: 10, previewUTF16: 40)).files.first?.hits.first)
        XCTAssertEqual(hit.preview, "…😀123456789END")
        XCTAssertEqual(hit.previewMatchLocation, 12)
        XCTAssertEqual(hit.previewMatchLength, 3)
    }

    // MARK: caps and cancellation

    func testCapIsHonestAboutMore() throws {
        let sources = (0..<5).map { PS.Source(path: "f\($0).tex", text: "x x x") }
        let m = try matcher("x")
        let seven = PS.search(sources, matcher: m, limits: PS.Limits(maxHits: 7))
        XCTAssertEqual(seven.hitCount, 7)
        XCTAssertEqual(seven.files.map(\.hits.count), [3, 3, 1])
        XCTAssertTrue(seven.truncated)
        XCTAssertTrue(seven.summary.hasPrefix("First 7 matches shown"))
        let exact = PS.search(sources, matcher: m, limits: PS.Limits(maxHits: 15))
        XCTAssertEqual(exact.hitCount, 15)
        XCTAssertFalse(exact.truncated, "exactly the cap: nothing more exists")
        XCTAssertEqual(exact.summary, "15 matches in 5 files")
        // The cap falls at a file's end: the next file's first match proves more exist.
        let six = PS.search(sources, matcher: m, limits: PS.Limits(maxHits: 6))
        XCTAssertEqual(six.files.count, 2)
        XCTAssertTrue(six.truncated)
        XCTAssertEqual(six.searchedFiles, 3)
    }

    func testCancellationStopsTheSearch() throws {
        let sources = (0..<3).map { PS.Source(path: "f\($0).tex", text: "x") }
        let r = PS.search(sources, matcher: try matcher("x"), isCancelled: { true })
        XCTAssertTrue(r.cancelled)
        XCTAssertTrue(r.files.isEmpty)
    }

    // MARK: edits

    func testOverlappingAndInvalidEditsAreRefused() {
        let text = "abcdef"
        XCTAssertNil(PS.FileEdits.make(path: "a", text: text, edits: [PS.Edit(location: 0, length: 3, text: "x"), PS.Edit(location: 2, length: 2, text: "y")]))
        XCTAssertNil(PS.FileEdits.make(path: "a", text: text, edits: [PS.Edit(location: 2, length: 0, text: "a"), PS.Edit(location: 2, length: 0, text: "b")]))
        XCTAssertNil(PS.FileEdits.make(path: "a", text: text, edits: [PS.Edit(location: 5, length: 2, text: "x")]))
        XCTAssertNil(PS.FileEdits.make(path: "a", text: text, edits: [PS.Edit(location: -1, length: 1, text: "x")]))
        // Touching is not overlapping; the edits come back sorted.
        let touching = PS.FileEdits.make(path: "a", text: text, edits: [PS.Edit(location: 2, length: 0, text: "y"), PS.Edit(location: 0, length: 2, text: "x")])
        XCTAssertEqual(touching?.edits.map(\.location), [0, 2])
        XCTAssertEqual(touching?.applied(), "xycdef")
    }

    func testGroupedEditAndCaret() throws {
        let plan = try XCTUnwrap(PS.FileEdits.make(path: "a", text: "abcdef", edits: [
            PS.Edit(location: 4, length: 1, text: "XYZ"), PS.Edit(location: 0, length: 2, text: ""), PS.Edit(location: 2, length: 0, text: "+"),
        ]))
        let g = try XCTUnwrap(plan.grouped())
        XCTAssertEqual(g.range, NSRange(location: 0, length: 5))
        XCTAssertEqual(g.text, "+cdXYZ")
        XCTAssertEqual(plan.applied(), "+cdXYZf")
        XCTAssertEqual((0...6).map(plan.caretAfter), [0, 0, 1, 2, 3, 6, 7])
    }

    func testReplacePlanSkipsUnchosenAndNoOpHits() throws {
        let r = try search("cat Cat CAT", "cat")
        let chosen = Set(r.files[0].hits.prefix(2).map(\.id))
        let plans = PS.replacements(in: r, template: "Cat", isChosen: { chosen.contains($0.id) })
        XCTAssertEqual(plans.count, 1)
        XCTAssertEqual(plans[0].edits.count, 1, "the second hit already reads Cat")
        XCTAssertEqual(plans[0].applied(), "Cat Cat CAT")
        XCTAssertTrue(PS.replacements(in: r, template: "x", isChosen: { _ in false }).isEmpty)
    }

    func testSearchedSourceExtensions() {
        XCTAssertTrue(PS.isSearchedSource("chapters/intro.TEX"))
        XCTAssertTrue(PS.isSearchedSource("refs.bib"))
        XCTAssertTrue(PS.isSearchedSource("mypkg.sty"))
        XCTAssertFalse(PS.isSearchedSource("main.bbl"))
        XCTAssertFalse(PS.isSearchedSource("main.aux"))
        XCTAssertFalse(PS.isSearchedSource("flashtex.toml"))
    }
}
