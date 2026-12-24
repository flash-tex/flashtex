import AppKit
import XCTest
import FlashTeXEditorCore
import FlashTeXAccessibility
@testable import FlashTeXMac

/// Editor › Add Citation… (⌃⌘C; AddCitation.swift): the clipboard prefill,
/// the one request (answered here by a canned fetcher: no test touches the
/// network), the entry added to a closed or open `.bib` or a new one, the
/// `\cite` at the caret, a work the project already has, and failures.
/// The parsing, cleaning and key rules are tested in EditorCoreSearchTests.
@MainActor
final class AddCitationTests: XCTestCase {
    private var roots: [URL] = []

    override func tearDown() {
        for root in roots { try? FileManager.default.removeItem(at: root) }
        roots = []
        super.tearDown()
    }

    /// Answers every request with `reply` (or throws `error`), recording the URLs.
    final class CannedFetcher: CitationFetching, @unchecked Sendable {
        private let lock = NSLock()
        private var urls: [String] = []
        let reply: CitationLookup.Reply?
        let error: Error?
        let delay: UInt64

        init(reply: CitationLookup.Reply? = nil, error: Error? = nil, delayNanoseconds: UInt64 = 0) {
            self.reply = reply
            self.error = error
            self.delay = delayNanoseconds
        }

        var requested: [String] {
            lock.lock()
            defer { lock.unlock() }
            return urls
        }

        func fetch(_ request: CitationLookup.Request) async throws -> CitationLookup.Reply {
            lock.lock()
            urls.append(request.url)
            lock.unlock()
            if delay > 0 { try await Task.sleep(nanoseconds: delay) }
            if let error { throw error }
            return reply ?? CitationLookup.Reply(status: 500, body: Data())
        }
    }

    static let crossref = " @article{Knuth_1984, title={Literate Programming}, volume={27}, url={http://dx.doi.org/10.1093/comjnl/27.2.97}, DOI={10.1093/comjnl/27.2.97}, number={2}, journal={The Computer Journal}, publisher={Oxford University Press (OUP)}, author={Knuth, D. E.}, year={1984}, month=feb, pages={97–111} }\n"

    private func canned(_ body: String = crossref, status: Int = 200) -> CannedFetcher {
        CannedFetcher(reply: CitationLookup.Reply(status: status, contentType: "application/x-bibtex", body: Data(body.utf8)))
    }

    private func project(_ files: [String: String]) throws -> (ShellModel, URL) {
        _ = NSApplication.shared
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("add-citation-\(UUID().uuidString)")
        roots.append(root)
        for (name, text) in files {
            let url = root.appendingPathComponent(name)
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try text.write(to: url, atomically: true, encoding: .utf8)
        }
        let m = ShellModel()
        XCTAssertEqual(m.openTex(at: root.appendingPathComponent("main.tex")), .opened)
        return (m, root)
    }

    private func disk(_ root: URL, _ name: String) -> String? {
        try? String(contentsOf: root.appendingPathComponent(name), encoding: .utf8)
    }

    private let main = "\\documentclass{article}\n\\begin{document}\nAs shown in .\n\\bibliography{refs}\n\\end{document}\n"
    private let refs = "@book{lamport94,\n    title = {LaTeX},\n    year = {1994}\n}\n"

    /// The caret just before the period after "As shown in ".
    private func caretAtCitationPoint(_ m: ShellModel) {
        m.caretUTF16 = (m.activeText as NSString).range(of: "in .").location + 3
    }

    func testPresentPrefillsOnlyWhatItRecognises() {
        let m = ShellModel()
        let state = m.addCitation
        state.present(clipboard: "  https://doi.org/10.1093/comjnl/27.2.97 \n")
        XCTAssertTrue(state.shown)
        XCTAssertEqual(state.input, "https://doi.org/10.1093/comjnl/27.2.97")
        XCTAssertEqual(state.inputHint, "DOI 10.1093/comjnl/27.2.97: Look Up sends only this identifier to doi.org.")
        XCTAssertEqual(state.primaryTitle, "Look Up")
        state.close()
        state.input = ""
        state.present(clipboard: "just some copied prose")
        XCTAssertEqual(state.input, "", "the clipboard is not a citation: the field stays empty")
        XCTAssertEqual(state.requested, [], "opening the sheet sends nothing")
        state.input = "@book{k, title={T}}"
        XCTAssertEqual(state.inputHint, "A BibTeX entry: it is read here, nothing is sent.")
        XCTAssertEqual(state.primaryTitle, "Read Entry")
    }

    func testLookUpThenAddToAClosedBibAndCiteAtTheCaret() async throws {
        let (m, root) = try project(["main.tex": main, "refs.bib": refs])
        caretAtCitationPoint(m)
        let state = m.addCitation
        let fetcher = canned()
        state.fetcher = fetcher
        state.present(clipboard: "doi:10.1093/comjnl/27.2.97")
        await state.lookUp()
        XCTAssertEqual(fetcher.requested, ["https://doi.org/10.1093/comjnl/27.2.97"])
        XCTAssertEqual(state.phase, .ready)
        XCTAssertEqual(state.key, "knuth1984literate")
        XCTAssertEqual(state.targets.files, ["refs.bib"])
        XCTAssertEqual(state.target, "refs.bib")
        XCTAssertEqual(state.primaryTitle, "Add")
        XCTAssertEqual(state.preview?.components(separatedBy: "\n").prefix(2).joined(separator: "\n"),
                       "@article{knuth1984literate,\n    author = {Knuth, D. E.},", "the .bib's own field indent")

        state.key = "Lamport94"
        XCTAssertEqual(state.keyIssue, "“lamport94” is already a citation key in the project")
        XCTAssertFalse(state.primaryEnabled)
        state.key = "knuth84"
        await state.primary()
        XCTAssertEqual(disk(root, "refs.bib"), refs + "\n@article{knuth84,\n    author = {Knuth, D. E.},\n    title = {Literate Programming},\n    journal = {The Computer Journal},\n    volume = {27},\n    number = {2},\n    pages = {97--111},\n    publisher = {Oxford University Press (OUP)},\n    year = {1984},\n    month = feb,\n    doi = {10.1093/comjnl/27.2.97}\n}\n")
        let edit = try XCTUnwrap(m.pendingEdit, "the \\cite is one undoable edit in the active document")
        XCTAssertEqual(edit.text, "\\cite{knuth84}")
        XCTAssertEqual(edit.nsRange, NSRange(location: (main as NSString).range(of: "in .").location + 3, length: 0))
        XCTAssertEqual(edit.caretAfter, edit.nsRange.location + 14, "the caret after the citation")
        XCTAssertFalse(state.shown)
        XCTAssertEqual(state.added, ["Added knuth84 to refs.bib and inserted \\cite{knuth84} at the caret."])
        XCTAssertEqual(m.navigationNote, state.added.first)
    }

    func testAnOpenBibGetsTheEditAndACiteListGetsTheKey() async throws {
        let text = "\\documentclass{article}\n\\begin{document}\n\\citep[p.~2]{lamport94}.\n\\bibliography{refs}\n\\end{document}\n"
        let (m, root) = try project(["main.tex": text, "refs.bib": refs])
        _ = await m.project.openDocument("refs.bib")
        m.activePath = "main.tex"
        m.caretUTF16 = (text as NSString).range(of: "lamport94}").location + 9
        let state = m.addCitation
        state.fetcher = canned()
        state.input = "10.1093/comjnl/27.2.97"
        await state.lookUp()
        await state.add()
        XCTAssertEqual(m.documents.first { $0.path == "refs.bib" }?.text.hasSuffix("\n\n@article{knuth1984literate,\n    author = {Knuth, D. E.},\n    title = {Literate Programming},\n    journal = {The Computer Journal},\n    volume = {27},\n    number = {2},\n    pages = {97--111},\n    publisher = {Oxford University Press (OUP)},\n    year = {1984},\n    month = feb,\n    doi = {10.1093/comjnl/27.2.97}\n}\n"), true)
        XCTAssertEqual(disk(root, "refs.bib"), refs, "an open .bib changes in its buffer, saved by autosave")
        XCTAssertEqual(m.pendingEdit?.text, ",knuth1984literate", "only the key, inside the cite's braces")
        XCTAssertEqual(state.added.last, "Added knuth1984literate to refs.bib and added the key to the \\cite at the caret.")
    }

    func testAddTwiceAtOnceAddsOnceInTheChosenFilesIndent() async throws {
        let other = "@book{x,\n\ttitle = {X}\n}\n"
        let (m, root) = try project(["main.tex": main, "refs.bib": refs, "zother.bib": other])
        caretAtCitationPoint(m)
        let state = m.addCitation
        state.fetcher = canned()
        state.input = "10.1093/comjnl/27.2.97"
        await state.lookUp()
        XCTAssertEqual(state.targets.files, ["refs.bib", "zother.bib"])
        XCTAssertEqual(state.preview?.contains("\n    author"), true)
        state.target = "zother.bib"
        XCTAssertEqual(state.preview?.contains("\n\tauthor"), true, "the chosen file's own indent")
        // Return in the field and the default button may both fire.
        async let first: Void = state.primary()
        async let second: Void = state.primary()
        _ = await (first, second)
        XCTAssertEqual(state.added.count, 1)
        XCTAssertEqual(disk(root, "zother.bib")?.components(separatedBy: "knuth1984literate").count, 2, "one entry")
        XCTAssertEqual(disk(root, "refs.bib"), refs)
        XCTAssertFalse(state.shown)
    }

    func testAWorkTheProjectHasIsCitedNotFetched() async throws {
        let bib = refs + "@article{knuth84, title={LP}, doi={10.1093/COMJNL/27.2.97}}\n"
        let (m, root) = try project(["main.tex": main, "refs.bib": bib])
        caretAtCitationPoint(m)
        let state = m.addCitation
        let fetcher = canned()
        state.fetcher = fetcher
        state.input = "https://academic.oup.com/comjnl/article/10.1093/comjnl/27.2.97"
        await state.lookUp()
        XCTAssertEqual(fetcher.requested, [], "found in the project: nothing is sent")
        XCTAssertEqual(state.phase, .existing)
        XCTAssertEqual(state.existing?.key, "knuth84")
        XCTAssertEqual(state.primaryTitle, "Cite Existing")
        await state.primary()
        XCTAssertEqual(m.pendingEdit?.text, "\\cite{knuth84}")
        XCTAssertEqual(disk(root, "refs.bib"), bib, "nothing added")
        XCTAssertEqual(state.added, ["knuth84 is already in refs.bib; nothing was added and inserted \\cite{knuth84} at the caret."])
    }

    func testAPastedEntryIsReadLocallyAndCreatesTheNamedBib() async throws {
        let (m, root) = try project(["main.tex": main])
        caretAtCitationPoint(m)
        let state = m.addCitation
        let fetcher = canned()
        state.fetcher = fetcher
        state.present(clipboard: "@misc{myKey, title={A <i>Fine</i> Title & More}, author={Doe, Jane}, abstract={…}, year={2020}}")
        await state.lookUp()
        XCTAssertEqual(fetcher.requested, [])
        XCTAssertEqual(state.key, "myKey", "a pasted entry keeps its key")
        XCTAssertEqual(state.targets.toCreate, "refs.bib")
        XCTAssertTrue(state.targets.toCreateIsDeclared)
        XCTAssertEqual(state.status, "Add creates refs.bib. Left out: abstract.")
        await state.add()
        XCTAssertEqual(disk(root, "refs.bib"), "@misc{myKey,\n  author = {Doe, Jane},\n  title = {A \\emph{Fine} Title \\& More},\n  year = {2020}\n}\n")
        XCTAssertEqual(state.added, ["Created refs.bib with myKey and inserted \\cite{myKey} at the caret."])
    }

    func testFailuresAreNamedAndNothingChanges() async throws {
        let (m, root) = try project(["main.tex": main, "refs.bib": refs])
        let state = m.addCitation
        state.input = "arXiv:2101.00001v2"
        state.fetcher = CannedFetcher(error: URLError(.notConnectedToInternet))
        await state.lookUp()
        XCTAssertEqual(state.phase, .idle)
        XCTAssertEqual(state.status, "You appear to be offline.")
        XCTAssertTrue(state.statusIsProblem)
        XCTAssertEqual(state.requested, ["https://export.arxiv.org/api/query?id_list=2101.00001&max_results=1"])
        state.fetcher = CannedFetcher(error: URLError(.timedOut))
        await state.lookUp()
        XCTAssertEqual(state.status, "arXiv did not answer within 15 seconds.")
        state.fetcher = canned("", status: 429)
        await state.lookUp()
        XCTAssertEqual(state.status, "arXiv is busy or limiting requests; try again in a minute.")
        state.input = "10.1234/missing"
        state.fetcher = canned("", status: 404)
        await state.lookUp()
        XCTAssertEqual(state.status, "DOI 10.1234/missing was not found.")
        state.fetcher = canned("@book{a, title={\\input{/etc/passwd}}}")
        await state.lookUp()
        XCTAssertEqual(state.status, "Refused: field title contains \\input, which could run commands or read files.")
        state.fetcher = CannedFetcher(error: CitationFetchError.insecure)
        await state.lookUp()
        XCTAssertEqual(state.status, "Refused: the service redirected to a link that is not HTTPS.")
        XCTAssertNil(m.pendingEdit)
        XCTAssertEqual(disk(root, "refs.bib"), refs)
        state.input = "not a citation"
        await state.lookUp()
        XCTAssertEqual(state.status, "Not a DOI, an arXiv identifier or link, or a BibTeX entry.")
    }

    func testStopCancelsTheLookup() async throws {
        let (m, _) = try project(["main.tex": main, "refs.bib": refs])
        let state = m.addCitation
        state.fetcher = CannedFetcher(reply: CitationLookup.Reply(status: 200, body: Data(Self.crossref.utf8)), delayNanoseconds: 10_000_000_000)
        state.input = "10.1093/comjnl/27.2.97"
        let lookup = Task { await state.lookUp() }
        for _ in 0 ..< 500 where state.requested.isEmpty { try await Task.sleep(nanoseconds: 10_000_000) }
        XCTAssertEqual(state.phase, .lookingUp)
        XCTAssertFalse(state.primaryEnabled)
        state.cancelLookUp()
        await lookup.value
        XCTAssertEqual(state.phase, .idle)
        XCTAssertEqual(state.status, "Stopped; nothing was added.")
        XCTAssertNil(state.entry)
    }

    func testEditingTheInputDropsTheShownEntry() async throws {
        let (m, _) = try project(["main.tex": main, "refs.bib": refs])
        let state = m.addCitation
        state.fetcher = canned()
        state.input = "10.1093/comjnl/27.2.97"
        await state.lookUp()
        XCTAssertNotNil(state.preview)
        state.input = "10.1093/comjnl/27.2.98"
        state.inputChanged()
        XCTAssertNil(state.preview)
        XCTAssertEqual(state.phase, .idle)
    }

    func testAddCitationIsACommandWithItsShortcut() {
        XCTAssertEqual(AccessibilityCommand.addCitation.entry.shortcuts, ["⌃⌘C"])
        XCTAssertEqual(AccessibilityCommand.addCitation.entry.menuItem, "Add Citation…")
        XCTAssertEqual(AccessibilityCommand.addCitation.entry.menu, "Editor")
        XCTAssertEqual(CommandPaletteModel.rows(matching: "add citation").first?.id, .addCitation)
    }
}
