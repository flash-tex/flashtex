import XCTest
import FlashTeXDisplayListV3
@testable import FlashTeXMac

/// Where the user is, told to the host before the first key there (`ATTEND`, protocol §6.10).
@MainActor
final class EngineV3AttendTests: XCTestCase {
    override func setUp() { OwnerStateGuard.install() }

    private func ready(_ model: ShellModel, _ capabilities: [String], text: String) throws -> StandInHost {
        let host = try StandInHost(capabilities: capabilities)
        model.engineV3Enabled = true
        let s = model.engineV3
        for i in 0 ..< 3 { s.handle(.page(EngineV3GlyphIndexTests.page(i, spanBase: UInt32(i + 1) * 10_000), compileID: 1, timing: .init(), image: nil)) }
        s.adoptForTesting(try DL3Connection(socketPath: host.path, client: "test"), model: model, sent: [model.activePath: text])
        return host
    }

    /// The ATTENDs once `n` frames came (or after 5 s), waiting off main, which sends them.
    private func places(_ host: StandInHost, _ n: Int) async throws -> [String] {
        try await Task.detached { host.wait(for: n) }.value.filter { $0.kind == DL3.Kind.attend }.map {
            let j = try DL3JSON.parse($0.body)
            return "\(j["viewport"]?.int ?? -1) \(j["path"]?.string ?? "-") \(j["offset"]?.int ?? -1)"
        }
    }

    /// A click, arrow keys that stop, a jump and a file opened: one each, where the caret ended.
    func testTheHostHearsWhereTheCaretWasPutOnce() async throws {
        let model = ShellModel()
        let s = model.engineV3, path = model.activePath
        let line = String(repeating: "é", count: 100) + "\n" // 101 UTF-16, 201 bytes
        let host = try ready(model, [DL3.attendCapability], text: String(repeating: line, count: 9))
        defer { s.stop() }
        model.caretUTF16 = 101
        let click = try await places(host, 1)
        XCTAssertEqual(click, ["0 \(path) 201"])
        // Arrow keys held down: only where they stopped.
        for at in 1 ... 5 { model.caretUTF16 = 101 + 40 * at }
        let arrows = try await places(host, 2)
        XCTAssertEqual(arrows.last, "0 \(path) 600") // UTF-16 301 is line 3, letter 99
        // The page scrolled away: the caret stayed, nothing to say. A jump back to line 1: the page on screen goes along.
        s.visiblePage = 2
        try await Task.sleep(nanoseconds: 100_000_000)
        XCTAssertEqual(s.attend.sentCount, 2)
        model.caretUTF16 = 0
        let jump = try await places(host, 3)
        XCTAssertEqual(jump.last, "2 \(path) 0")
        // A file opened that no COMPILE carried: the host has the disk's text, which the editor shows.
        model.documents.append(.init(path: "ch.tex", text: "déjà vu"))
        model.caretUTF16 = 3
        model.activePath = "ch.tex"
        let opened = try await places(host, 4)
        XCTAssertEqual(opened.last, "2 ch.tex 4")
    }

    /// A click or a jump is told on the next run-loop turn; but not a second move close to the first.
    /// An arrow key and a drag wait for the caret to stay, longer than a held key takes to repeat.
    func testAClickIsToldAtOnceAndAKeyWaits() {
        for event in [NSEvent.EventType.leftMouseDown, .leftMouseUp, .systemDefined, nil] {
            XCTAssertEqual(EngineV3Attend.delay(by: event, still: 1, keyRepeat: 0.09), 0)
            XCTAssertEqual(EngineV3Attend.delay(by: event, still: 0.01, keyRepeat: 0.09), EngineV3Attend.settle)
        }
        for event in [NSEvent.EventType.keyDown, .leftMouseDragged] {
            // The Mac's fastest key repeat, its default and a slow one (seconds).
            for every in [0.03, 0.09, 0.18] {
                XCTAssertGreaterThan(EngineV3Attend.delay(by: event, still: every, keyRepeat: every), every * 1.4)
            }
            XCTAssertEqual(EngineV3Attend.delay(by: event, still: 1, keyRepeat: 4500), 0.5) // key repeat off
        }
    }

    /// An arrow key held down, and a drag, a step every 100 ms (macOS's default is 90): nothing on the way, one notice where it stopped.
    func testAHeldArrowKeyAndADragAreToldWhereTheyStop() async throws {
        let model = ShellModel()
        let s = model.engineV3, path = model.activePath
        let host = try ready(model, [DL3.attendCapability], text: String(repeating: "a", count: 9000))
        defer { s.stop() }
        s.attend.keyRepeat = 0.3 // (more than the steps' 0.1: a loaded Mac takes longer over them)
        for (n, event) in [NSEvent.EventType.keyDown, .leftMouseDragged].enumerated() {
            for i in 1 ... 12 {
                let at = n * 4000 + i * 200 // further than `near` each time
                s.attend.moved(s, by: event) // (the model's own call has no event in a test: it comes second, and waits)
                model.caretUTF16 = at
                XCTAssertEqual(s.attend.sentCount, n, "step \(i)")
                try await Task.sleep(nanoseconds: 100_000_000)
            }
            let told = try await places(host, n + 1)
            XCTAssertEqual(told.last, "0 \(path) \(n * 4000 + 2400)")
            XCTAssertEqual(told.count, n + 1)
        }
    }

    /// A project-search hit, in the open file and in another one.
    func testASearchHitIsTold() async throws {
        let model = ShellModel()
        let path = model.activePath
        let host = try ready(model, [DL3.attendCapability], text: model.activeText)
        defer { model.engineV3.stop() }
        model.documents.append(.init(path: "ch.tex", text: "déjà vu"))
        func hit(_ path: String, _ at: Int) -> ProjectSearch.Hit {
            .init(path: path, location: at, length: 2, line: 1, column: at + 1, preview: "", previewMatchLocation: 0, previewMatchLength: 0, groups: [])
        }
        model.openSearchHit(hit("ch.tex", 5))
        let other = try await places(host, 1)
        XCTAssertEqual(other.last, "0 ch.tex 7") // the match, not where the file's caret was
        model.openSearchHit(hit(path, 3))
        let back = try await places(host, 2)
        XCTAssertEqual(back.last, "0 \(path) 3")
    }

    /// The find bar moves the editor's selection (as `NSTextFinder` does): the same way in.
    func testAFindBarHitIsTold() async throws {
        let model = ShellModel()
        let (window, tv) = try await MainThreadStall.hostEditor(model)
        defer { window.contentView = nil }
        let host = try ready(model, [DL3.attendCapability], text: model.activeText)
        defer { model.engineV3.stop() }
        let at = (model.activeText as NSString).length - 5
        tv.selectedRanges = [NSValue(range: NSRange(location: at, length: 4))]
        _ = try await places(host, 1)
        XCTAssertEqual(model.engineV3.attend.known, .init(path: model.activePath, utf16: at))
    }

    /// Typing says its own place in each COMPILE: however long it goes on, no ATTEND.
    func testAKeySendsNone() async throws {
        let model = ShellModel()
        let s = model.engineV3, path = model.activePath
        let host = try ready(model, [DL3.attendCapability], text: String(repeating: "a", count: 2000))
        defer { s.stop() }
        for at in 1 ... 300 { // NSTextView moves the selection before it reports the text change
            model.caretUTF16 = at
            s.attend.typed(.init(path: path, utf16: at))
            if at % 50 == 0 { try await Task.sleep(nanoseconds: 60_000_000) } // pauses between words
        }
        XCTAssertEqual(s.attend.sentCount, 0)
        model.caretUTF16 = 1500
        let click = try await places(host, 1)
        XCTAssertEqual(click, ["0 \(path) 1500"])
    }

    /// A COMPILE that is not a key but carries a text makes the host forget the place: told again. A key
    /// the fast path did not send (its COMPILE says the place all the same): nothing.
    func testACompileWithAnotherFilesTextTellsThePlaceAgainAndASlowKeyDoesNot() async throws {
        let model = ShellModel()
        let s = model.engineV3, path = model.activePath
        let host = try ready(model, [DL3.attendCapability], text: model.activeText)
        defer { s.stop() }
        model.documents.append(.init(path: "ch.tex", text: "one"))
        func kinds(_ n: Int) async -> [UInt8] { await Task.detached { host.wait(for: n) }.value.map(\.kind) }
        s.compileNow(model: model) // (this project's first: it drops the pages, so there is no place yet)
        let first = await kinds(1)
        XCTAssertEqual(first, [DL3.Kind.compile])
        for i in 0 ..< 3 { s.handle(.page(EngineV3GlyphIndexTests.page(i, spanBase: UInt32(i + 1) * 10_000), compileID: 1, timing: .init(), image: nil)) }
        s.handle(.done(.object(["id": .int(1), "status": .string("ok"), "pages": .int(3)]), compileID: 1)) // opened: the caret's place
        let place = await kinds(2)
        XCTAssertEqual(place.last, DL3.Kind.attend)
        s.compileNow(model: model) // no text: the host keeps the place
        let bare = await kinds(3)
        XCTAssertEqual(bare.dropFirst(2), [DL3.Kind.compile])
        model.documents[1].text = "two"
        s.compileNow(model: model)
        let again = await kinds(5)
        XCTAssertEqual(again.dropFirst(3), [DL3.Kind.compile, DL3.Kind.attend])
        for i in 1 ... 4 { // further than `near` from the place told last
            let text = model.activeText + String(repeating: "b", count: 100)
            model.caretUTF16 = (text as NSString).length
            model.updateActiveText(text)
            XCTAssertEqual(s.attend.known, .init(path: path, utf16: model.caretUTF16))
            let keys = await kinds(5 + i)
            XCTAssertEqual(keys.count, 5 + i)
            try await Task.sleep(nanoseconds: 100_000_000)
        }
        let all = await kinds(9)
        XCTAssertEqual(all.dropFirst(5), [DL3.Kind.compile, DL3.Kind.compile, DL3.Kind.compile, DL3.Kind.compile])
    }

    func testAHostWithoutTheCapabilityGetsNone() async throws {
        let model = ShellModel()
        _ = try ready(model, [], text: "abc")
        defer { model.engineV3.stop() }
        model.caretUTF16 = 2
        try await Task.sleep(nanoseconds: 200_000_000)
        XCTAssertEqual(model.engineV3.attend.sentCount, 0)
    }
}
