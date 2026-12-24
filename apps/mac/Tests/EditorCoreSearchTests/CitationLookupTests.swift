import XCTest
@testable import FlashTeXEditorCore

/// Add Citation's lookup rules (CitationLookup.swift): recognising what was
/// pasted, the request made for it, and the cleaning of what comes back.
/// Every answer here is canned, written from the services' documented
/// formats (Crossref and DataCite BibTeX through doi.org content
/// negotiation, the arXiv API's Atom feed); none was fetched for this test
/// and no test touches the network.
final class CitationLookupTests: XCTestCase {
    typealias CL = CitationLookup

    // MARK: recognition

    func testDOIForms() {
        let doi = CL.Input.identifier(.doi("10.1145/3313831.3376147"))
        for text in ["10.1145/3313831.3376147", "  doi:10.1145/3313831.3376147\n", "DOI: 10.1145/3313831.3376147",
                     "https://doi.org/10.1145/3313831.3376147", "http://dx.doi.org/10.1145/3313831.3376147", "doi.org/10.1145/3313831.3376147",
                     "https://dl.acm.org/doi/10.1145/3313831.3376147", "https://dl.acm.org/doi/pdf/10.1145/3313831.3376147",
                     "https://dl.acm.org/doi/abs/10.1145/3313831.3376147?casa_token=abc#sec1", "(10.1145/3313831.3376147).",
                     "“https://doi.org/10.1145/3313831.3376147”"] {
            XCTAssertEqual(CL.recognize(text), doi, text)
        }
        XCTAssertEqual(CL.recognize("https://www.frontiersin.org/articles/10.3389/fpsyg.2020.01234/full"),
                       .identifier(.doi("10.3389/fpsyg.2020.01234")))
        XCTAssertEqual(CL.recognize("https://link.springer.com/content/pdf/10.1007/978-3-319-24574-4_28.pdf"),
                       .identifier(.doi("10.1007/978-3-319-24574-4_28")))
        // A SICI DOI, percent-encoded in a link, parentheses and all.
        XCTAssertEqual(CL.recognize("https://doi.org/10.1002/%28SICI%291097-4636%28199709%2936%3A3%3C351%3A%3AAID-JBM10%3E3.0.CO%3B2-B"),
                       .identifier(.doi("10.1002/(SICI)1097-4636(199709)36:3<351::AID-JBM10>3.0.CO;2-B")))
        // arXiv's own DOIs are arXiv identifiers.
        XCTAssertEqual(CL.recognize("https://doi.org/10.48550/arXiv.2101.00001"), .identifier(.arxiv("2101.00001")))
    }

    func testArxivForms() {
        let id = CL.Input.identifier(.arxiv("2101.00001"))
        for text in ["arXiv:2101.00001v2", "arxiv: 2101.00001", "2101.00001", "https://arxiv.org/abs/2101.00001v3",
                     "https://arxiv.org/pdf/2101.00001v2.pdf", "arxiv.org/pdf/2101.00001", "http://export.arxiv.org/abs/2101.00001",
                     "https://www.arxiv.org/abs/2101.00001?context=cs"] {
            XCTAssertEqual(CL.recognize(text), id, text)
        }
        XCTAssertEqual(CL.recognize("hep-th/9901001"), .identifier(.arxiv("hep-th/9901001")))
        XCTAssertEqual(CL.recognize("https://arxiv.org/abs/math.GT/0309136v1"), .identifier(.arxiv("math.GT/0309136")))
        XCTAssertEqual(CL.recognize("arXiv:cond-mat/0102536v1"), .identifier(.arxiv("cond-mat/0102536")))
        XCTAssertEqual(CL.recognize("arXiv:2101.123456"), nil, "six digits")
        XCTAssertEqual(CL.recognize("2113.00001"), nil, "month 13")
    }

    func testWhatIsNotRecognised() {
        for text in ["", "hello", "see 10.1145/3313831.3376147 for details", "https://example.com/paper", "10.12/x",
                     "ftp://doi.org/10.1145/3313831.3376147", "https://www.nature.com/articles/s41586-020-2649-2", "@", "@book"] {
            XCTAssertNil(CL.recognize(text), text)
        }
        XCTAssertEqual(CL.recognize("  @article{k,\n title={T}}\n"), .bibtex("@article{k,\n title={T}}"))
        XCTAssertEqual(CL.recognize("@Book (k, title=\"T\")"), .bibtex("@Book (k, title=\"T\")"))
    }

    // MARK: requests

    func testRequestsCarryOnlyTheIdentifier() {
        let d = CL.request(for: .doi("10.1002/(SICI)1097-4636(199709)36:3<351::AID-JBM10>3.0.CO;2-B"))
        XCTAssertEqual(d.url, "https://doi.org/10.1002/(SICI)1097-4636(199709)36:3%3C351::AID-JBM10%3E3.0.CO;2-B")
        XCTAssertEqual(d.accept, "application/x-bibtex")
        XCTAssertEqual(d.headers, ["Accept": "application/x-bibtex", "User-Agent": "FlashTeX (citation lookup)", "Accept-Language": "en"])
        let a = CL.request(for: .arxiv("hep-th/9901001"))
        XCTAssertEqual(a.url, "https://export.arxiv.org/api/query?id_list=hep-th/9901001&max_results=1")
        XCTAssertEqual(a.service, "arXiv")
        for r in [d, a] { XCTAssertTrue(r.url.hasPrefix("https://"), r.url) }
    }

    // MARK: Crossref / DataCite answers

    /// Crossref's BibTeX: one line, a leading space, a provider key, `month`
    /// as a bare macro, an en dash in the pages and the DOI link as `url`.
    static let crossref = " @article{Knuth_1984, title={Literate Programming}, volume={27}, ISSN={1460-2067}, url={http://dx.doi.org/10.1093/comjnl/27.2.97}, DOI={10.1093/comjnl/27.2.97}, number={2}, journal={The Computer Journal}, publisher={Oxford University Press (OUP)}, author={Knuth, D. E.}, year={1984}, month=feb, pages={97–111} }\n"

    private func lookup(_ body: String, _ id: CL.Identifier, status: Int = 200, type: String? = "application/x-bibtex") -> Swift.Result<CL.Entry, CL.Problem> {
        CL.entry(from: CL.Reply(status: status, contentType: type, body: Data(body.utf8)), for: id)
    }

    func testCrossrefEntry() throws {
        let entry = try lookup(Self.crossref, .doi("10.1093/COMJNL/27.2.97")).get()
        XCTAssertNil(entry.key, "a provider's key is never used")
        XCTAssertEqual(entry.bibtex(key: "knuth1984literate"), """
        @article{knuth1984literate,
          author = {Knuth, D. E.},
          title = {Literate Programming},
          journal = {The Computer Journal},
          volume = {27},
          number = {2},
          pages = {97--111},
          publisher = {Oxford University Press (OUP)},
          year = {1984},
          month = feb,
          issn = {1460-2067},
          doi = {10.1093/comjnl/27.2.97}
        }
        """)
        XCTAssertEqual(entry.leftOut, [], "the doi.org url is dropped as redundant, not listed")
        XCTAssertEqual(entry.bibtex(key: "k", indent: "\t", newline: "\r\n"), "@article{k,\r\n\tauthor = {Knuth, D. E.},\r\n\ttitle = {Literate Programming},\r\n\tjournal = {The Computer Journal},\r\n\tvolume = {27},\r\n\tnumber = {2},\r\n\tpages = {97--111},\r\n\tpublisher = {Oxford University Press (OUP)},\r\n\tyear = {1984},\r\n\tmonth = feb,\r\n\tissn = {1460-2067},\r\n\tdoi = {10.1093/comjnl/27.2.97}\r\n}")
    }

    /// HTML, entities, MathML and TeX specials the providers leave raw.
    func testProviderMarkupIsCleaned() throws {
        let body = "@article{X, author={Gödel, Kurt and Erdős, Paul}, title={The <i>p</i>-adic &amp; 100% <scp>DNA</scp> of H<sub>2</sub>O_x: <mml:math xmlns:mml=\"http://www.w3.org/1998/Math/MathML\"><mml:mi>α</mml:mi></mml:math> &lt;3 #1 ^ |x|}, journal={Science {\\&}amp; Society}, year={1931}}"
        let entry = try lookup(body, .doi("10.1/x")).get()
        XCTAssertEqual(entry.value("author"), "Gödel, Kurt and Erdős, Paul", "Unicode names are kept as they are")
        XCTAssertEqual(entry.value("title"), "The \\emph{p}-adic \\& 100\\% \\textsc{DNA} of H\\textsubscript{2}O\\_x: α \\textless{}3 \\#1 \\textasciicircum{} \\textbar{}x\\textbar{}")
        XCTAssertEqual(entry.value("journal"), "Science \\& Society", "Crossref's half-escaped &amp;")
        XCTAssertEqual(entry.doi, "10.1/x", "the DOI asked for, when the answer has none")
    }

    func testDataCiteEntry() throws {
        let body = """
        @misc{https://doi.org/10.5281/zenodo.1234567,
          doi = {10.5281/ZENODO.1234567},
          url = {https://zenodo.org/record/1234567},
          author = {Doe, Jane and Roe, Richard},
          keywords = {LaTeX, typesetting},
          title = {FlashTeX test data for the iPhone},
          publisher = {Zenodo},
          year = {2024},
          copyright = {Creative Commons Attribution 4.0 International}
        }
        """
        let entry = try lookup(body, .doi("10.5281/zenodo.1234567")).get()
        XCTAssertEqual(entry.type, "misc")
        XCTAssertEqual(entry.value("title"), "{FlashTeX} test data for the {iPhone}", "capitals inside a word are protected")
        XCTAssertEqual(entry.doi, "10.5281/ZENODO.1234567", "the answer's spelling of the same DOI")
        XCTAssertEqual(entry.value("url"), "https://zenodo.org/record/1234567")
        XCTAssertEqual(entry.leftOut, ["keywords", "copyright"])
    }

    func testStatusesAndBodies() {
        let id = CL.Identifier.doi("10.1/x")
        XCTAssertEqual(lookup("", id, status: 404), .failure(.notFound("DOI 10.1/x")))
        XCTAssertEqual(CL.Problem.notFound("DOI 10.1/x").message, "DOI 10.1/x was not found.")
        XCTAssertEqual(lookup("", id, status: 429), .failure(.rateLimited("doi.org")))
        XCTAssertEqual(lookup("", id, status: 503), .failure(.rateLimited("doi.org")))
        XCTAssertEqual(lookup("", id, status: 406), .failure(.noBibTeX("DOI 10.1/x")))
        XCTAssertEqual(lookup("", id, status: 500), .failure(.http(500, "doi.org")))
        XCTAssertEqual(lookup("<html>landing page</html>", id, type: "text/html; charset=utf-8"), .failure(.noBibTeX("DOI 10.1/x")))
        XCTAssertEqual(CL.entry(from: CL.Reply(status: 200, body: Data(repeating: 0x20, count: CL.maxResponseBytes + 1)), for: id), .failure(.tooLarge))
        XCTAssertEqual(CL.entry(from: CL.Reply(status: 200, body: Data([0x40, 0xFF, 0xFE])), for: id), .failure(.unreadable("the answer is not UTF-8 text")))
        XCTAssertEqual(lookup("not bibtex", id), .failure(.unreadable("it does not start with @")))
    }

    // MARK: strict parsing and refusals

    private func refusal(_ text: String) -> String? {
        if case .failure(let p) = CL.parse(bibtex: text) { return p.message }
        return nil
    }

    func testOnlyOneEntryIsAccepted() {
        XCTAssertEqual(refusal("@string{acm = {ACM}}"), "The entry could not be read: @string is not a reference (only one entry such as @article is accepted).")
        XCTAssertEqual(refusal("@preamble{\"\\input{x}\"}"), "The entry could not be read: @preamble is not a reference (only one entry such as @article is accepted).")
        XCTAssertEqual(refusal("@book{a, title={A}} @book{b, title={B}}"), "The entry could not be read: there is more than one entry; add one at a time.")
        XCTAssertEqual(refusal("@book{a, title={A}} trailing"), "The entry could not be read: there is text after the entry.")
        XCTAssertEqual(refusal("@book{a, title={A}"), "The entry could not be read: the entry is not closed (unbalanced braces?).")
        XCTAssertEqual(refusal("@book{a, title={A}}}"), "The entry could not be read: there is text after the entry.")
        XCTAssertEqual(refusal("@book{a, title={{A}}"), "The entry could not be read: the entry is not closed (unbalanced braces?).")
        XCTAssertEqual(refusal("@book{a, title={A"), "The entry could not be read: field title has unbalanced braces.")
        XCTAssertEqual(refusal("@book{a, title}"), "The entry could not be read: field title has no = after its name.")
        XCTAssertEqual(refusal("@book{a, note={x}}"), "The entry could not be read: it has no title, author or editor.")
        XCTAssertNil(refusal("@book(a, title = \"A {B} c\" ,)"), "parentheses, quotes and a trailing comma are BibTeX")
    }

    func testTeXThatDoesSomethingIsRefused() {
        let cases = [
            "@book{a, title={\\input{/etc/passwd}}}": "Refused: field title contains \\input, which could run commands or read files.",
            "@book{a, title={x\\immediate\\write18{rm -rf ~}}}": "Refused: field title contains \\immediate, which could run commands or read files.",
            "@book{a, title={\\csname input\\endcsname}}": "Refused: field title contains \\csname, which could run commands or read files.",
            "@book{a, title={\\catcode`\\%=11}}": "Refused: field title contains \\catcode, which could run commands or read files.",
            "@book{a, author={^^5cinput x}}": "Refused: field author uses TeX's ^^ notation, which can spell any character.",
            "@book{a, title={$x^^5cinput$}}": "Refused: field title uses TeX's ^^ notation, which can spell any character.",
            "@book{a, title={\\def\\x{y}}}": "Refused: field title contains \\def, which could run commands or read files.",
            "@book{a, title={T}, note={\\begin{verbatim}x\\end{verbatim}}}": "Refused: field note contains \\begin, which could run commands or read files.",
            "@book{a, title={&#92;input{x}}}": "Refused: field title contains \\input, which could run commands or read files.",
        ]
        for (text, message) in cases {
            XCTAssertEqual(refusal(text), message, text)
        }
        // `\{` and `}`, which BibTeX balances (it counts `\{` as a brace) but TeX does not.
        XCTAssertEqual(refusal("@book{a, title={a\\{b}c}}"), "Refused: field title has unbalanced braces.")
    }

    func testOtherCommandsAreWrittenAsText() throws {
        let entry = try CL.parse(bibtex: "@misc{a, title={A \\foo{bar} and \\url{https://x.org/a%20b}}, howpublished={\\href{http://x}{y}}}").get()
        XCTAssertEqual(entry.value("title"), "A \\textbackslash{}foo{bar} and \\textbackslash{}url{https://x.org/a\\%20b}")
        XCTAssertEqual(entry.value("howpublished"), "\\textbackslash{}href{http://x}{y}")
        XCTAssertEqual(entry.neutralized, ["foo", "url", "href"])
        XCTAssertEqual(entry.key, "a", "a pasted entry keeps a plain key")
    }

    func testMath() throws {
        func title(_ t: String) throws -> String? { try CL.parse(bibtex: "@misc{a, title={\(t)}}").get().value("title") }
        XCTAssertEqual(try title("On $\\alpha$-stable laws, $x_1^2 < y$ and $\\mathbb{R}^n$"), "On $\\alpha$-stable laws, $x_1^2 < y$ and $\\mathbb{R}^n$")
        XCTAssertEqual(try title("Save $5 now_ok"), "Save \\$5 now\\_ok", "an odd number of $ is text")
        XCTAssertEqual(try title("$$x$$"), "\\$\\$x\\$\\$", "no display math")
        XCTAssertEqual(try title("${x$}"), "\\${x\\$}", "math across a brace group")
        XCTAssertEqual(try title("$\\foo x$"), "\\$\\textbackslash{}foo x\\$", "an unknown command in math makes it text")
        XCTAssertEqual(try title("Caf\\'e \\\"{o} {\\ss} \\c{c} and\\\\ more"), "Caf\\'e \\\"{o} {\\ss} \\c{c} and more")
    }

    func testCapitalProtection() throws {
        func title(_ t: String) throws -> String? { try CL.parse(bibtex: "@misc{a, title={\(t)}}").get().value("title") }
        XCTAssertEqual(try title("Learning DNA with LaTeX in 3D: COVID-19 and Bose-Einstein, R&D"),
                       "Learning {DNA} with {LaTeX} in {3D:} {COVID-19} and {Bose-Einstein,} {R\\&D}")
        XCTAssertEqual(try title("Already {DNA} protected LaTeX"), "Already {DNA} protected LaTeX", "a provider that braces is trusted")
        XCTAssertEqual(try title("A SURVEY OF DEEP LEARNING"), "A SURVEY OF DEEP LEARNING", "a title in capitals is left alone")
        XCTAssertEqual(try title("The Art of Computer Programming"), "The Art of Computer Programming")
    }

    func testFieldRules() throws {
        let text = """
        @InProceedings{Key:2020,
          Author = {Lovelace, Ada},
          Title = {Notes},
          booktitle = jcp,
          pages = {1 - 10},
          month = "March",
          year = {c. 1843},
          doi = {https://doi.org/10.1000/ABC\\_1},
          url = {javascript:alert(1)},
          eprint = {arXiv:2101.00001v2},
          archivePrefix = {ARXIV},
          note = "a" # "b",
          abstract = {Long text},
          file = {/Users/someone/paper.pdf},
          type = {Talk}
        }
        """
        let entry = try CL.parse(bibtex: text).get()
        XCTAssertEqual(entry.type, "inproceedings")
        XCTAssertEqual(entry.key, "Key:2020")
        XCTAssertEqual(entry.value("pages"), "1--10")
        XCTAssertEqual(entry.fields.first { $0.name == "month" }, CL.Field(name: "month", value: "mar", bare: true))
        XCTAssertEqual(entry.value("year"), "1843")
        XCTAssertEqual(entry.doi, "10.1000/ABC_1")
        XCTAssertNil(entry.value("url"), "only http(s) links with safe characters")
        XCTAssertEqual(entry.value("eprint"), "2101.00001v2")
        XCTAssertEqual(entry.value("archiveprefix"), "arXiv")
        XCTAssertEqual(entry.arxivID, "2101.00001")
        XCTAssertEqual(entry.leftOut, ["booktitle", "url", "note", "abstract", "file"], "a macro, an unsafe link, a concatenation, unknown fields")
        XCTAssertEqual(try CL.parse(bibtex: "@online{k, title={T}, date={2020-05-01}}").get().bibtex(key: "k"),
                       "@misc{k,\n  title = {T},\n  year = {2020},\n  date = {2020-05-01}\n}", "an unknown type is misc; year from date")
        XCTAssertEqual(refusal("@book{k{ey, title={T}}"), "The entry could not be read: the citation key holds {.")
        XCTAssertNil(try CL.parse(bibtex: "@book{k%1, title={T}}").get().key, "a key BibTeX does not allow is replaced")
    }

    // MARK: arXiv

    static func atom(id: String = "2101.00001v2", title: String = "Attention Is All You Need for\n  LaTeX: $\\mathcal{O}(n)$ \\&amp; More",
                     extra: String = "") -> String {
        """
        <?xml version="1.0" encoding="UTF-8"?>
        <feed xmlns="http://www.w3.org/2005/Atom">
          <link href="http://arxiv.org/api/query?search_query%3D%26id_list%3D2101.00001%26start%3D0%26max_results%3D1" rel="self" type="application/atom+xml"/>
          <title type="html">ArXiv Query: search_query=&amp;id_list=2101.00001&amp;start=0&amp;max_results=1</title>
          <id>http://arxiv.org/api/cHxbiOdZaP56ODnBPIenZhzg5f8</id>
          <updated>2021-01-05T00:00:00-05:00</updated>
          <opensearch:totalResults xmlns:opensearch="http://a9.com/-/spec/opensearch/1.1/">1</opensearch:totalResults>
          <opensearch:startIndex xmlns:opensearch="http://a9.com/-/spec/opensearch/1.1/">0</opensearch:startIndex>
          <opensearch:itemsPerPage xmlns:opensearch="http://a9.com/-/spec/opensearch/1.1/">1</opensearch:itemsPerPage>
          <entry>
            <id>http://arxiv.org/abs/\(id)</id>
            <updated>2021-02-01T10:00:00Z</updated>
            <published>2020-12-31T19:00:15Z</published>
            <title>\(title)</title>
            <summary>  An abstract that is not kept.
        </summary>
            <author>
              <name>Ada Lovelace</name>
            </author>
            <author>
              <name>Kurt Gödel</name>
            </author>
            \(extra)
            <link href="http://arxiv.org/abs/\(id)" rel="alternate" type="text/html"/>
            <link title="pdf" href="http://arxiv.org/pdf/\(id)" rel="related" type="application/pdf"/>
            <arxiv:primary_category xmlns:arxiv="http://arxiv.org/schemas/atom" term="cs.LG" scheme="http://arxiv.org/schemas/atom"/>
            <category term="cs.LG" scheme="http://arxiv.org/schemas/atom"/>
          </entry>
        </feed>
        """
    }

    func testArxivEntry() throws {
        let doi = "<arxiv:doi xmlns:arxiv=\"http://arxiv.org/schemas/atom\">10.1000/xyz.1</arxiv:doi>"
        let entry = try lookup(Self.atom(extra: doi), .arxiv("2101.00001"), type: "application/atom+xml").get()
        XCTAssertEqual(entry.bibtex(key: "lovelace2020attention"), """
        @misc{lovelace2020attention,
          author = {Ada Lovelace and Kurt Gödel},
          title = {Attention Is All You Need for {LaTeX:} $\\mathcal{O}(n)$ \\& More},
          year = {2020},
          doi = {10.1000/xyz.1},
          url = {https://arxiv.org/abs/2101.00001},
          eprint = {2101.00001},
          archiveprefix = {arXiv},
          primaryclass = {cs.LG}
        }
        """)
        XCTAssertEqual(entry.arxivID, "2101.00001")
        let old = try lookup(Self.atom(id: "hep-th/9901001v1", title: "Old"), .arxiv("hep-th/9901001")).get()
        XCTAssertEqual(old.value("eprint"), "hep-th/9901001")
    }

    func testArxivNotFoundAndErrors() {
        let id = CL.Identifier.arxiv("2101.99999")
        let error = """
        <?xml version="1.0" encoding="UTF-8"?>
        <feed xmlns="http://www.w3.org/2005/Atom"><entry><id>http://arxiv.org/api/errors#incorrect_id_format_for_2101.99999</id><title>Error</title><summary>incorrect id format for 2101.99999</summary></entry></feed>
        """
        XCTAssertEqual(lookup(error, id), .failure(.notFound("arXiv:2101.99999")))
        let empty = "<?xml version=\"1.0\"?><feed xmlns=\"http://www.w3.org/2005/Atom\"><opensearch:totalResults xmlns:opensearch=\"http://a9.com/-/spec/opensearch/1.1/\">0</opensearch:totalResults></feed>"
        XCTAssertEqual(lookup(empty, id), .failure(.notFound("arXiv:2101.99999")))
        XCTAssertEqual(lookup(Self.atom(), id), .failure(.notFound("arXiv:2101.99999")), "an answer for another paper")
        XCTAssertEqual(lookup("<feed><entry>", id), .failure(.unreadable("arXiv's answer is not valid XML")))
        XCTAssertEqual(lookup(Self.atom(title: "\\input{x}"), .arxiv("2101.00001")),
                       .failure(.unsafe("the arXiv record contains \\input, which could run commands or read files")))
    }

    /// Random mixes of markup, specials and commands: whatever is not refused
    /// comes out as balanced text whose commands are all listed ones, with
    /// no `^^`, no bare special outside math, and cleaning it again keeps it so.
    func testRandomFieldsNeverComeOutActive() throws {
        let pieces = ["\\", "\\\\", "{", "}", "$", "$$", "^", "^^", "^\\\\^", "^\u{200B}^", "^\u{0}^", "&#94;", "&#x5e;", "&#92;", "&bsol;", "&lt;", "&gt;",
                      "&amp;", "&", "%", "#", "_", "~", "<i>", "</i>", "<sub>", "</sub>", "<math>", "</math>", "<", ">", "|", "\"", "@", "=", ",",
                      "\\input", "&#92;input", "\\in", "put", "<b></b>", "\\write18", "\\csname", "\\def", "\\foo", "\\foo@bar", "\\emph", "\\'", "\\alpha", "\\(",
                      "\\)", "\\[", "\\%", "\\{", "\\}", "\\$", "\\verb", "\\sqrt", "a", "B", "é", "É", "DNA", " ", "\n", "%\n", "x^2", "\u{202E}"]
        var state: UInt64 = 0x9E37_79B9_7F4A_7C15
        func next(_ n: Int) -> Int {
            state ^= state << 13; state ^= state >> 7; state ^= state << 17
            return Int(state % UInt64(n))
        }
        func check(_ out: String, _ from: String) {
            let context = "\(from.debugDescription) → \(out.debugDescription)"
            XCTAssertFalse(out.contains("^^"), context)
            XCTAssertFalse(out.contains("\n"), context)
            var depth = 0
            var inMath = false
            for t in CitationLookup.tokens(out) {
                switch t {
                case .word(let w):
                    XCTAssertTrue(CitationLookup.textCommands.contains(w) || (inMath && CitationLookup.mathCommands.contains(w)), context)
                case .symbol(let c):
                    XCTAssertTrue(CitationLookup.textSymbols.contains(c) || (inMath && CitationLookup.mathSymbols.contains(c)), context)
                case .open: depth += 1
                case .close: depth -= 1; XCTAssertGreaterThanOrEqual(depth, 0, context)
                case .dollar: inMath.toggle()
                case .char(let c):
                    XCTAssertFalse("&%#\\".unicodeScalars.contains(c), context)
                    if !inMath { XCTAssertFalse("_^<>|".unicodeScalars.contains(c), context) }
                }
            }
            XCTAssertEqual(depth, 0, context)
            XCTAssertFalse(inMath, context)
        }
        var kept = 0
        for _ in 0 ..< 20_000 {
            let text = (0 ..< 1 + next(9)).map { _ in pieces[next(pieces.count)] }.joined()
            var names: [String] = []
            guard let once = try? CitationLookup.cleanText(CitationLookup.collapseSpace(text), protectCase: next(2) == 0, neutralized: &names) else { continue }
            kept += 1
            check(once, text)
            // What was written is what a later paste of the entry reads.
            let twice = try CitationLookup.cleanText(once, protectCase: false, neutralized: &names)
            check(twice, once)
        }
        XCTAssertGreaterThan(kept, 5_000)
    }
}
