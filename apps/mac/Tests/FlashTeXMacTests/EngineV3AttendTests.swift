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

    func testTheHostHearsWhereTheCaretAndThePageSettledOnce() async throws {
        let model = ShellModel()
        let s = model.engineV3, path = model.activePath
        let host = try ready(model, [DL3.attendCapability], text: "déjà vu\nand so on")
        defer { s.stop() }
        // A drag through the text: only where it ended, in UTF-8 bytes (two letters of two).
        for at in 1 ... 9 { model.caretUTF16 = at }
        let got1 = try await places(host, 1)
        XCTAssertEqual(got1, ["0 \(path) 11"])
        // The page scrolled to.
        s.visiblePage = 2
        let got2 = try await places(host, 2)
        XCTAssertEqual(got2, ["0 \(path) 11", "2 \(path) 11"])
        // A key's COMPILE said it: nothing for the caret it left, one for the next click.
        s.attend.typed(.init(viewport: 2, path: path, utf16: 10))
        model.caretUTF16 = 10
        try await Task.sleep(nanoseconds: 200_000_000)
        XCTAssertEqual(s.attend.sentCount, 2)
        model.caretUTF16 = 4
        let got3 = try await places(host, 3)
        XCTAssertEqual(got3.last, "2 \(path) 6")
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
