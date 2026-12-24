import XCTest
@testable import FlashTeXEditorCore

/// Citation-key scanning and rename (CitationKeys.swift). Expected values
/// were cross-checked against an independent port of the scanners run on
/// the same inputs.
final class CitationKeysTests: XCTestCase {
    typealias CK = CitationKeys

    /// `key@location:length role` of every occurrence.
    private func found(_ text: String, path: String = "main.tex") -> [String] {
        CK.occurrences(in: text, path: path).map { "\($0.key)@\($0.location):\($0.length) \($0.role.rawValue)" }
    }

    func testCiteWithOptionalArgumentsAndSeveralKeys() {
        let text = "See \\citep[see][p.~3]{knuth84, lamport94} and \\citet*{x:y-z}."
        XCTAssertEqual(found(text), ["knuth84@22:7 cite", "lamport94@31:9 cite", "x:y-z@54:5 cite"])
    }

    func testMulticite() {
        // `(pre)(post)`, then `[..][..]{keys}` groups; the bare `{k6}` after text is not an argument.
        let text = "\\cites(pre)(post)[a][b]{k1}[c]{k2,k3} \\parencites{k4}{k5} tail{k6}"
        XCTAssertEqual(found(text), ["k1@24:2 cite", "k2@31:2 cite", "k3@34:2 cite", "k4@50:2 cite", "k5@54:2 cite"])
    }

    func testCommentsAndVerbatimAreNotUses() {
        // `\nocite{*}` names no key; a key in a comment, `\verb`, a verbatim
        // or comment environment is not a use (and is never renamed).
        let text = "\\nocite{*}\\nocite{k4}\n% \\cite{hidden}\n\\verb|\\cite{v}| \\begin{verbatim}\\cite{vv}\\end{verbatim}"
            + "\\begin{comment}\\cite{cc}\\end{comment}\\cite{after}"
        XCTAssertEqual(found(text), ["k4@18:2 cite", "after@136:5 cite"])
    }

    func testKeyListEdgeCases() {
        // A comment inside the list (up to its line end, commas included);
        // a part with a space or a command is no key; empty parts are
        // skipped; one line break may separate the command from its list, a
        // blank line may not.
        let text = "\\cite{a,%comment, z\n b}\\cite{a b}\\cite{\\x}\\cite{ ,c, }\\cite\n{d}\\cite\n\n{e}"
        XCTAssertEqual(found(text), ["a@6:1 cite", "b@21:1 cite", "c@50:1 cite", "d@61:1 cite"])
    }

    func testBibitem() {
        let text = "\\bibitem[Knuth(1984)]{knuth84} The \\TeX book.\n\\bibitem{lamport94}"
        XCTAssertEqual(found(text), ["knuth84@22:7 bibitem", "lamport94@55:9 bibitem"])
    }

    func testBracesInOptionsAndUnicodeKeys() {
        let text = "\\cite[{a]b}]{k7}\\Cite{k8}\\footcite[\\S 2]{k9}\\cite{kéy😀}"
        XCTAssertEqual(found(text), ["k7@13:2 cite", "k8@22:2 cite", "k9@41:2 cite", "kéy😀@50:5 cite"])
    }

    func testBibEntriesStringsCommentsBracesAndQuotes() {
        let bib = """
        @string{ann = "Annals"}
        @comment{@article{fake, title={x}}}
        @Article{knuth84,
          title = {The {TeX}book},
          crossref = "proc99",
          note = {see knuth84, \\cite{knuth84}} # ann,
        }
        @inproceedings(proc99, title = "Proc { , } x", xdata = {d1, d2})
        @book{ lamport94 , related = ann, xref = {a} # {b}}
        email@example.com

        """
        // @string and @comment are skipped whole; a key in a note is text;
        // a macro value (`related = ann`) and a concatenation name no key.
        XCTAssertEqual(found(bib, path: "refs.bib"), [
            "knuth84@69:7 entry", "proc99@119:6 entryReference", "proc99@191:6 entry",
            "d1@232:2 entryReference", "d2@236:2 entryReference", "lamport94@248:9 entry",
        ])
    }

    func testOccurrenceAtCaret() {
        let text = "See \\citep[see][p.~3]{knuth84, lamport94}"
        XCTAssertEqual(CK.occurrence(at: 22, in: text, path: "a.tex")?.key, "knuth84")
        XCTAssertEqual(CK.occurrence(at: 29, in: text, path: "a.tex")?.key, "knuth84", "just after the key")
        XCTAssertNil(CK.occurrence(at: 30, in: text, path: "a.tex"))
        XCTAssertNil(CK.occurrence(at: 12, in: text, path: "a.tex"), "inside the optional argument")
    }

    // MARK: rename

    private let main = "\\cite{knuth84}\\nocite{knuth84,lamport94}\n% \\cite{knuth84}\n\\cite{Knuth84}"
    private let refs = "@article{knuth84, title={T}}\n@book{lamport94, crossref={knuth84}}\n"
    private var sources: [ProjectSearch.Source] {
        [ProjectSearch.Source(path: "main.tex", text: main), ProjectSearch.Source(path: "refs.bib", text: refs)]
    }

    func testRenameChangesEntryUsesAndCrossrefs() throws {
        let plan = try CK.plan(renaming: "knuth84", to: "knuth1984", in: sources).get()
        XCTAssertEqual(plan.count, 4)
        XCTAssertEqual(plan.definitions, 1)
        XCTAssertEqual(plan.files.map(\.path), ["main.tex", "refs.bib"])
        // The commented-out use stays; `Knuth84` is another spelling (BibTeX
        // matches keys case-insensitively and warns), left as it is.
        XCTAssertEqual(plan.files[0].applied(), "\\cite{knuth1984}\\nocite{knuth1984,lamport94}\n% \\cite{knuth84}\n\\cite{Knuth84}")
        XCTAssertEqual(plan.files[1].applied(), "@article{knuth1984, title={T}}\n@book{lamport94, crossref={knuth1984}}\n")
    }

    func testRenameNamesTheMentionsItLeavesAlone() {
        let tex = "\\cite{knuth} \\citetalias{knuth}\n% \\cite{knuth}\n\\mycite{knuth}\n\\cite{knuth-b,knuth2}\nby knuth.\n"
        guard case .success(let p) = CitationKeys.plan(renaming: "knuth", to: "dek", in: [.init(path: "a.tex", text: tex)]) else {
            return XCTFail("no plan")
        }
        XCTAssertEqual(p.count, 2)
        XCTAssertEqual(p.leftAlone, ["a.tex:2", "a.tex:3", "a.tex:5"], "the comment, the unknown command and the prose; not the longer keys")
        XCTAssertEqual(p.leftAloneNote, "“knuth” also appears where it is not a known citation and is not changed: a.tex:2, a.tex:3, a.tex:5.")
        guard case .success(let clean) = CitationKeys.plan(renaming: "knuth", to: "dek", in: [.init(path: "a.tex", text: "\\cite{knuth}")]) else {
            return XCTFail("no plan")
        }
        XCTAssertNil(clean.leftAloneNote)
    }

    func testRenameRefusals() {
        XCTAssertEqual(CK.plan(renaming: "knuth84", to: "Lamport94", in: sources).map(\.count), .failure(.exists(key: "lamport94", path: "main.tex")))
        XCTAssertEqual(CK.plan(renaming: "knuth84", to: "knuth84", in: sources).map(\.count), .failure(.unchanged))
        XCTAssertEqual(CK.plan(renaming: "nope", to: "x", in: sources).map(\.count), .failure(.notFound("nope")))
        for bad in ["", "a b", "a,b", "x{", "x}", "50%", "a=b", "a#b", "a\"b", "(a)", "o'k", "a\\b", "a\u{00A0}b", "a\tb"] {
            guard case .failure(.invalidKey) = CK.plan(renaming: "knuth84", to: bad, in: sources) else {
                XCTFail("\(bad) should be refused"); continue
            }
        }
        XCTAssertNil(CK.keyProblem("Knuth:1984-TeX_book/v1.2+"))
    }

    func testCaseOnlyRename() throws {
        let plan = try CK.plan(renaming: "lamport94", to: "Lamport94", in: sources).get()
        XCTAssertEqual(plan.count, 2)
        XCTAssertEqual(plan.definitions, 1)
    }
}
