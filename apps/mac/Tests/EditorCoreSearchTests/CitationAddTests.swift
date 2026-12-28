import XCTest
@testable import FlashTeXEditorCore

/// Add Citation's project side (CitationAdd.swift): which `.bib`, the key,
/// duplicates, the append and the `\cite` at the caret.
final class CitationAddTests: XCTestCase {
    typealias CA = CitationAdd
    typealias Source = ProjectSearch.Source

    private func entry(_ bibtex: String) throws -> CitationLookup.Entry { try CitationLookup.parse(bibtex: bibtex).get() }

    // MARK: duplicates

    private let library = Source(path: "refs.bib", text: """
    @article{knuth84,
      title = {Literate Programming},
      doi = {https://doi.org/10.1093/COMJNL/27.2.97}
    }
    @string{jcp = {J. Chem. Phys.}}
    @misc{vaswani17, title={Attention}, eprint={arXiv:1706.03762v5}, archivePrefix={arXiv}}
    @misc{old, title={Old}, url={https://arxiv.org/pdf/hep-th/9901001v1.pdf}}
    @misc{viaDOI, title={Via DOI}, doi={10.48550/arXiv.2101.00001}}
    @misc{broken, title={Broken
    """)

    func testExistingEntriesAndDuplicates() throws {
        let existing = CA.existingEntries(in: [library, Source(path: "main.tex", text: "@misc{notbib, doi={10.1/x}}")])
        XCTAssertEqual(existing.map(\.key), ["knuth84", "vaswani17", "old", "viaDOI"], "@string, a broken entry and non-.bib files are skipped")
        XCTAssertEqual(existing[0].doi, "10.1093/comjnl/27.2.97")
        XCTAssertEqual(CA.duplicate(of: .doi("10.1093/comjnl/27.2.97"), in: existing)?.key, "knuth84", "DOIs compare case-insensitively")
        XCTAssertEqual(CA.duplicate(of: .arxiv("1706.03762"), in: existing)?.key, "vaswani17", "eprint with a prefix and a version")
        XCTAssertEqual(CA.duplicate(of: .arxiv("hep-th/9901001"), in: existing)?.key, "old", "an arxiv.org link")
        XCTAssertEqual(CA.duplicate(of: .arxiv("2101.00001"), in: existing)?.key, "viaDOI", "an arXiv DOI")
        XCTAssertNil(CA.duplicate(of: .doi("10.1/x"), in: existing))
        // A fetched entry that carries the DOI of an existing one.
        let fetched = try entry("@misc{a, title={Same}, eprint={1706.03762}, archiveprefix={arXiv}}")
        XCTAssertEqual(CA.duplicate(of: fetched, in: existing)?.key, "vaswani17")
    }

    // MARK: targets

    func testTargets() {
        let main = Source(path: "main.tex", text: "% \\bibliography{commented}\n\\addbibresource[datatype=bibtex]{./refs.bib}\n\\bibliography{more,refs}\n")
        let t = CA.targets(in: [main, Source(path: "z.bib", text: ""), Source(path: "refs.bib", text: ""), Source(path: "a.bib", text: "")])
        XCTAssertEqual(t.files, ["refs.bib", "a.bib", "z.bib"], "declared and existing first, then the others by name")
        XCTAssertEqual(t.declared, ["refs.bib"])
        XCTAssertNil(t.toCreate)
        XCTAssertEqual(CA.declaredBibliographies(in: main.text), ["refs.bib", "more.bib"])

        let declaredMissing = CA.targets(in: [Source(path: "main.tex", text: "\\bibliography{lit/sources}")])
        XCTAssertEqual(declaredMissing.files, [])
        XCTAssertEqual(declaredMissing.toCreate, "lit/sources.bib")
        XCTAssertTrue(declaredMissing.toCreateIsDeclared)

        let none = CA.targets(in: [Source(path: "main.tex", text: "\\bibliography{../outside}")])
        XCTAssertEqual(none.toCreate, "refs.bib", "never above the project folder")
        XCTAssertFalse(none.toCreateIsDeclared)
        XCTAssertEqual(CA.declarationAdvice(for: "refs.bib"),
                       "The document does not name refs.bib yet: add \\bibliographystyle{plain} and \\bibliography{refs} where the references should appear (BibTeX), or \\addbibresource{refs.bib} in the preamble and \\printbibliography (biblatex).")
    }

    // MARK: keys

    func testDefaultKeys() throws {
        let knuth = try entry("@article{x, author={Knuth, Donald E. and Lamport, Leslie}, title={The Literate Programming}, year={1984}}")
        XCTAssertEqual(CA.makeKey(for: knuth, style: .nameYearWord, taken: []), "knuth1984literate")
        XCTAssertEqual(CA.makeKey(for: knuth, style: .nameYearWord, taken: ["Knuth1984Literate", "knuth1984literateb"]), "knuth1984literatec",
                       "unique case-insensitively")
        let goedel = try entry("@article{x, author={Kurt G{\\\"o}del}, title={{\\\"U}ber formal unentscheidbare S\\\"atze}, year={1931}}")
        XCTAssertEqual(CA.makeKey(for: goedel, style: .nameYearWord, taken: []), "godel1931uber")
        let unicode = try entry("@misc{x, author={Erdős, Paul and Łojasiewicz, S.}, title={Ørsted's law: ß}, year={1950}}")
        XCTAssertEqual(CA.makeKey(for: unicode, style: .nameYearWord, taken: []), "erdos1950orsteds")
        let vonName = try entry("@misc{x, author={Ludwig van Beethoven Jr.}, title={Symphony}, year={1808}}")
        XCTAssertEqual(CA.makeKey(for: vonName, style: .nameYearWord, taken: []), "beethoven1808symphony")
        let noAuthor = try entry("@misc{x, title={A Guide to the Galaxy}}")
        XCTAssertEqual(CA.makeKey(for: noAuthor, style: .nameYearWord, taken: []), "guide")
        let chinese = try entry("@misc{x, author={张伟}, title={研究}, year={2020}}")
        XCTAssertEqual(CA.makeKey(for: chinese, style: .nameYearWord, taken: []), "ref2020", "no Latin letters")
        let nothing = try entry("@misc{x, author={张伟}}")
        XCTAssertEqual(CA.makeKey(for: nothing, style: .nameYearWord, taken: ["ref"]), "refb")
    }

    func testKeyStyleOfTheProject() throws {
        XCTAssertEqual(CA.keyStyle(of: ["Knuth1984", "Lamport1994", "Dijkstra1968a", "weird_key"]),
                       .nameYear(capitalized: true, separator: "", twoDigitYear: false))
        XCTAssertEqual(CA.keyStyle(of: ["knuth:84", "lamport:94", "dijkstra:68"]), .nameYear(capitalized: false, separator: ":", twoDigitYear: true))
        XCTAssertEqual(CA.keyStyle(of: ["Knuth_1984", "Lamport_1994", "Dijkstra_1968"]), .nameYear(capitalized: true, separator: "_", twoDigitYear: false))
        XCTAssertEqual(CA.keyStyle(of: ["knuth1984literate", "lamport1994latex", "dijkstra1968goto"]), .nameYearWord)
        XCTAssertEqual(CA.keyStyle(of: ["Knuth1984", "Lamport1994"]), .nameYearWord, "two keys tell nothing")
        XCTAssertEqual(CA.keyStyle(of: ["Knuth1984", "Lamport1994", "Dijkstra1968", "a", "b", "c", "d"]), .nameYearWord, "not over half")
        XCTAssertEqual(CA.keyStyle(of: ["DNA2020", "RNA2021", "ATP2019"]), .nameYearWord, "acronyms are no style")
        let knuth = try entry("@article{x, author={Knuth, D.}, title={Literate}, year={1984}}")
        XCTAssertEqual(CA.makeKey(for: knuth, style: .nameYear(capitalized: true, separator: "", twoDigitYear: false), taken: ["knuth1984"]), "Knuth1984b")
        XCTAssertEqual(CA.makeKey(for: knuth, style: .nameYear(capitalized: false, separator: ":", twoDigitYear: true), taken: []), "knuth:84")
    }

    func testTakenKeysAndKeyProblems() {
        let sources = [library, Source(path: "main.tex", text: "\\cite{undefinedYet} \\bibitem{item1}")]
        let taken = CA.takenKeys(in: sources)
        XCTAssertTrue(taken.isSuperset(of: ["knuth84", "vaswani17", "undefinedYet", "item1"]))
        XCTAssertEqual(CA.keyProblem("KNUTH84", taken: taken), "“knuth84” is already a citation key in the project")
        XCTAssertEqual(CA.keyProblem("a b", taken: taken), "the key contains whitespace or a control character")
        XCTAssertNil(CA.keyProblem("knuth1984", taken: taken))
        XCTAssertEqual(CA.entryKeys(in: sources), ["knuth84", "vaswani17", "old", "viaDOI"])
    }

    // MARK: the append

    private func appended(_ text: String, _ entry: String = "@misc{k,\n  title = {T}\n}") throws -> String {
        let plan = try XCTUnwrap(CA.appendEdits(path: "refs.bib", text: text, entry: entry))
        let out = plan.applied()
        XCTAssertTrue(out.hasPrefix(text), "everything before is byte-identical")
        XCTAssertEqual(plan.edits.count, 1)
        return out
    }

    func testAppendKeepsTheFileStyle() throws {
        XCTAssertEqual(try appended(""), "@misc{k,\n  title = {T}\n}\n")
        XCTAssertEqual(try appended("@book{a}\n"), "@book{a}\n\n@misc{k,\n  title = {T}\n}\n")
        XCTAssertEqual(try appended("@book{a}"), "@book{a}\n\n@misc{k,\n  title = {T}\n}\n", "no final line break")
        XCTAssertEqual(try appended("@book{a}\n\n"), "@book{a}\n\n@misc{k,\n  title = {T}\n}\n", "a blank line already")
        XCTAssertEqual(try appended("@book{a}\r\n"), "@book{a}\r\n\r\n@misc{k,\r\n  title = {T}\r\n}\r\n", "CRLF kept")
        XCTAssertEqual(try appended("@book{a}\r\n\r\n"), "@book{a}\r\n\r\n@misc{k,\r\n  title = {T}\r\n}\r\n")
        XCTAssertEqual(try appended("% comment\r\n@book{a}"), "% comment\r\n@book{a}\r\n\r\n@misc{k,\r\n  title = {T}\r\n}\r\n")
        XCTAssertEqual(try appended("\n\n"), "\n\n@misc{k,\n  title = {T}\n}\n")
        XCTAssertEqual(try appended("@book{a, title={Ünïcödé 😀}}\n"), "@book{a, title={Ünïcödé 😀}}\n\n@misc{k,\n  title = {T}\n}\n")
        XCTAssertEqual(CA.fieldIndent(of: "@book{a,\n\ttitle = {T}\n}\n"), "\t")
        XCTAssertEqual(CA.fieldIndent(of: "@book{a,\n    title={T}\n}\n"), "    ")
        XCTAssertEqual(CA.fieldIndent(of: "@book{a, title={T}}"), "  ")
    }

    // MARK: the \cite

    private func cite(_ marked: String, key: String = "new") -> String? {
        let caret = (marked as NSString).range(of: "|").location
        let text = (marked as NSString).replacingCharacters(in: NSRange(location: caret, length: 1), with: "")
        let insertion = CA.citeInsertion(key: key, in: text, caret: caret)
        guard let edit = insertion.edit else { return nil }
        return (text as NSString).replacingCharacters(in: edit.range, with: edit.text)
    }

    func testCiteAtTheCaret() {
        XCTAssertEqual(cite("as shown in~|."), "as shown in~\\cite{new}.")
        XCTAssertEqual(cite("\\cite{|}"), "\\cite{new}")
        XCTAssertEqual(cite("\\cite{a|}"), "\\cite{a,new}")
        XCTAssertEqual(cite("\\cite{ab|c}"), "\\cite{abc,new}", "after the key the caret is in")
        XCTAssertEqual(cite("\\citep[see][p.~2]{a, |b}"), "\\citep[see][p.~2]{a, new, b}", "the list's own separator")
        XCTAssertEqual(cite("\\cite{a,|}"), "\\cite{a,new}")
        XCTAssertEqual(cite("\\parencite*{|a}"), "\\parencite*{new,a}")
        XCTAssertEqual(cite("\\cites[x]{a}{|}"), "\\cites[x]{a}{new}", "the second list of a multicite")
        XCTAssertEqual(cite("\\cite{a|\nnext line"), "\\cite{a,new\nnext line", "an unclosed list runs to the line end")
        XCTAssertEqual(cite("\\cite{a}|"), "\\cite{a}\\cite{new}", "after the closing brace is outside")
        XCTAssertEqual(cite("|\\cite{a}"), "\\cite{new}\\cite{a}")
        XCTAssertEqual(cite("\\ref{|}"), "\\ref{\\cite{new}}", "not a cite command")
        XCTAssertEqual(cite("% \\cite{|}"), "% \\cite{\\cite{new}}", "a commented-out cite is no list")
        XCTAssertNil(cite("\\cite{new, |b}"), "already cited there")
        XCTAssertTrue(CA.citeInsertion(key: "new", in: "\\cite{new}", caret: 6).intoExistingList)
        XCTAssertEqual(CA.citeInsertion(key: "k", in: "ab", caret: 99).edit?.location, 2, "a caret past the end is clamped")
    }
}
