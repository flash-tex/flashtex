import XCTest
import FlashTeXDisplayListV3
@testable import FlashTeXMac

/// Where the user is, told to the host before the first key there (`ATTEND`, protocol §6.10).
@MainActor
final class EngineV3AttendTests: XCTestCase {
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

    func testAHostWithoutTheCapabilityGetsNone() async throws {
        let model = ShellModel()
        _ = try ready(model, [], text: "abc")
        defer { model.engineV3.stop() }
        model.caretUTF16 = 2
        try await Task.sleep(nanoseconds: 200_000_000)
        XCTAssertEqual(model.engineV3.attend.sentCount, 0)
    }
}
