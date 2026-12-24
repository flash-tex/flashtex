import AppKit
import FlashTeXCollabCore
import FlashTeXCollabSession
import XCTest
@testable import FlashTeXMac

/// Live Share end to end through the app's controller (LiveShare.swift):
/// a host `ShellModel` with a real project folder, a guest `ShellModel`
/// joining with the invitation link over loopback TLS (as a second app
/// instance on one Mac would), approval in the session panel, the guest's
/// copy opened as a project, edits both ways, and leaving. Nothing is
/// advertised and nothing is written outside a temporary folder.
@MainActor
final class LiveShareControllerTests: XCTestCase {
    private var temp: URL!
    private var models: [ShellModel] = []

    override func setUp() async throws {
        temp = FileManager.default.temporaryDirectory.appendingPathComponent("liveshare-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: temp.appendingPathComponent("project/chapters"), withIntermediateDirectories: true)
        LiveShareController.testLoopbackOnly = true
        LiveShareController.sessionBaseOverride = temp.appendingPathComponent("guests")
        LiveShareController.enabledOverride = true
    }

    override func tearDown() async throws {
        for m in models where m.liveShare.isActive { m.liveShare.leave() }
        models = []
        LiveShareController.testLoopbackOnly = false
        LiveShareController.sessionBaseOverride = nil
        LiveShareController.enabledOverride = nil
        try? FileManager.default.removeItem(at: temp)
    }

    private func waitUntil(_ what: String, timeout: TimeInterval = 10, file: StaticString = #filePath, line: UInt = #line,
                           _ cond: () -> Bool) async throws {
        let deadline = Date().addingTimeInterval(timeout)
        while !cond() {
            if Date() > deadline { XCTFail("timed out: \(what)", file: file, line: line); return }
            try await Task.sleep(nanoseconds: 5_000_000)
        }
    }

    static let main = "\\documentclass{article}\n\\begin{document}\n\\input{chapters/one}\nHello.\n\\end{document}\n"
    static let chapter = "\\section{One}\nFirst chapter.\n"

    /// Host + guest, approved for editing; returns both models.
    private func hostAndGuest(decision: CollabHub.Decision = .allowEdit) async throws -> (host: ShellModel, guest: ShellModel) {
        let project = temp.appendingPathComponent("project")
        try Self.main.write(to: project.appendingPathComponent("main.tex"), atomically: true, encoding: .utf8)
        try Self.chapter.write(to: project.appendingPathComponent("chapters/one.tex"), atomically: true, encoding: .utf8)
        try Data([0x89, 0x50, 0x4E, 0x47]).write(to: project.appendingPathComponent("figure.png"))
        try FileManager.default.createDirectory(at: project.appendingPathComponent(".flashtex"), withIntermediateDirectories: true)
        try "never shared".write(to: project.appendingPathComponent(".flashtex/state.tex"), atomically: true, encoding: .utf8)
        let host = ShellModel(), guest = ShellModel()
        models = [host, guest]
        XCTAssertEqual(host.openTex(at: project.appendingPathComponent("main.tex")), .opened)
        host.liveShare.startHosting()
        XCTAssertTrue(host.liveShare.isHost, host.liveShare.note ?? "")
        try await waitUntil("invitation") { host.liveShare.invite != nil }
        let link = try XCTUnwrap(host.liveShare.invite?.link)
        guest.liveShare.join(link: link, name: "Bob", disposition: .discard)
        try await waitUntil("approval request") { !host.liveShare.approvals.isEmpty }
        XCTAssertEqual(host.liveShare.approvals.first?.name, "Bob")
        XCTAssertEqual(guest.liveShare.phase, .awaitingApproval)
        host.liveShare.answer(host.liveShare.approvals[0], decision)
        try await waitUntil("guest project open") { guest.liveShare.phase == .joined && guest.documentURL != nil }
        return (host, guest)
    }

    func testGuestJoinsAndOpensTheSharedProject() async throws {
        let (host, guest) = try await hostAndGuest()
        let root = try XCTUnwrap(guest.liveShare.root)
        XCTAssertTrue(root.path.hasPrefix(temp.path), "the guest's copy stays in the session folder")
        XCTAssertEqual(guest.documentURL?.lastPathComponent, "main.tex")
        XCTAssertEqual(guest.activeText, Self.main)
        XCTAssertEqual(try String(contentsOf: root.appendingPathComponent("chapters/one.tex"), encoding: .utf8), Self.chapter)
        XCTAssertFalse(FileManager.default.fileExists(atPath: root.appendingPathComponent(".flashtex/state.tex").path), "hidden folders are never shared")
        try await waitUntil("figure") { (try? Data(contentsOf: root.appendingPathComponent("figure.png"))) == Data([0x89, 0x50, 0x4E, 0x47]) }
        XCTAssertNotNil(host.liveShare.link(for: "main.tex"))
        XCTAssertNotNil(guest.liveShare.link(for: "main.tex"))
        try await waitUntil("both listed") { host.liveShare.participants.count == 2 && guest.liveShare.participants.count == 2 }
        XCTAssertEqual(Set(host.liveShare.participants.map(\.name)), [LiveShareController.defaultDisplayName, "Bob"])
        XCTAssertNotNil(host.liveShare.invite, "a fresh invitation replaces the one just used")
    }

    /// An edit through one side's binding reaches the other side's model (and
    /// the files on disk for a source nobody has open).
    func testEditsFlowBothWaysIntoModelsAndFiles() async throws {
        let (host, guest) = try await hostAndGuest()
        let hostLink = try XCTUnwrap(host.liveShare.link(for: "main.tex"))
        // Typing as the editor would, with no editor attached: the open
        // buffer of the other side follows.
        let at = (Self.main as NSString).range(of: "Hello.").location
        hostLink.binding.localReplace(at..<at, with: "Hi! ")
        host.updateActiveText((host.activeText as NSString).replacingCharacters(in: NSRange(location: at, length: 0), with: "Hi! "))
        try await waitUntil("guest buffer") { guest.activeText.contains("Hi! Hello.") }
        let guestLink = try XCTUnwrap(guest.liveShare.link(for: "main.tex"))
        guestLink.binding.localReplace(0..<0, with: "% from Bob\n")
        guest.updateActiveText("% from Bob\n" + guest.activeText)
        try await waitUntil("host buffer") { host.activeText.hasPrefix("% from Bob\n") }
        XCTAssertEqual(host.activeText, guest.activeText)
        // A source the guest has not opened is kept current on its disk.
        let session = try XCTUnwrap(host.liveShare.session)
        let chapter = try XCTUnwrap(session.file(atPath: "chapters/one.tex"))
        let b = try XCTUnwrap(session.binding(for: chapter))
        b.localReplace(0..<0, with: "% edited\n")
        let guestFile = try XCTUnwrap(guest.liveShare.root).appendingPathComponent("chapters/one.tex")
        try await waitUntil("guest disk") { (try? String(contentsOf: guestFile, encoding: .utf8))?.hasPrefix("% edited\n") == true }
    }

    /// A viewer's editor is read-only; ending the session tells every guest,
    /// who keeps its copy.
    func testViewerCannotEditAndLeavingEndsTheSession() async throws {
        let (host, guest) = try await hostAndGuest(decision: .allowView)
        XCTAssertFalse(guest.liveShare.canEdit)
        host.liveShare.leave()
        try await waitUntil("guest notified") { if case .ended = guest.liveShare.phase { return true } else { return false } }
        XCTAssertFalse(guest.liveShare.isActive)
        XCTAssertNil(guest.liveShare.link(for: "main.tex"))
        XCTAssertEqual(guest.activeText, Self.main, "the guest keeps its copy")
    }

    // MARK: Figures (collab-v1 §7.7)

    private func contents(_ root: URL, _ path: String) -> Data? { try? Data(contentsOf: root.appendingPathComponent(path)) }

    private func figure(_ n: Int, seed: UInt8) -> Data { Data((0..<n).map { UInt8(truncatingIfNeeded: $0 &* 7 &+ Int(seed)) }) }

    /// Figures reach the guest's copy and follow the host's folder:
    /// regenerated, added and removed; the document's own PDF is never
    /// shared; the guest's preview compiles once per batch.
    func testFiguresReachTheGuestAndFollowTheHost() async throws {
        let project = temp.appendingPathComponent("project")
        try FileManager.default.createDirectory(at: project.appendingPathComponent("plots"), withIntermediateDirectories: true)
        try figure(200_000, seed: 1).write(to: project.appendingPathComponent("plots/a.pdf"))
        try figure(100, seed: 2).write(to: project.appendingPathComponent("main.pdf"))
        let (host, guest) = try await hostAndGuest()
        let root = try XCTUnwrap(guest.liveShare.root)
        try await waitUntil("figures") { self.contents(root, "plots/a.pdf") == self.figure(200_000, seed: 1) && self.contents(root, "figure.png") != nil }
        XCTAssertNil(contents(root, "main.pdf"), "the document's own output is not a figure")
        XCTAssertEqual(host.liveShare.figureStatus, "Sharing 2 figures.")
        XCTAssertEqual(host.liveShare.figuresShared.count, 2, "named in the panel")
        XCTAssertEqual(host.liveShare.figuresLeftOut, [])
        try await waitUntil("batch") { guest.liveShare.figureBatches == 1 }
        XCTAssertNil(guest.liveShare.figureStatus, "nothing left to receive")

        try figure(210_000, seed: 3).write(to: project.appendingPathComponent("plots/a.pdf"))
        try figure(3_000, seed: 4).write(to: project.appendingPathComponent("plots/b.png"))
        try FileManager.default.removeItem(at: project.appendingPathComponent("figure.png"))
        host.liveShare.rescanFigures()
        try await waitUntil("changes") {
            self.contents(root, "plots/a.pdf") == self.figure(210_000, seed: 3) && self.contents(root, "plots/b.png") == self.figure(3_000, seed: 4)
                && self.contents(root, "figure.png") == nil
        }
        try await waitUntil("second batch") { guest.liveShare.figureBatches == 2 }
        XCTAssertEqual(host.liveShare.figureStatus, "Sharing 2 figures.")
    }

    /// A figure written over itself (an export to the same file) is noticed
    /// by the project watcher with no other help.
    func testAFigureRewrittenInPlaceIsNoticed() async throws {
        let (_, guest) = try await hostAndGuest()
        let root = try XCTUnwrap(guest.liveShare.root)
        try await waitUntil("figure") { self.contents(root, "figure.png") != nil }
        let h = try FileHandle(forWritingTo: temp.appendingPathComponent("project/figure.png"))
        try h.truncate(atOffset: 0)
        try h.write(contentsOf: figure(5_000, seed: 5))
        try h.close()
        try await waitUntil("rewritten", timeout: 15) { self.contents(root, "figure.png") == self.figure(5_000, seed: 5) }
    }

    /// A figure over the per-figure cap is left out, and the host's panel
    /// says which and why; the others are shared.
    func testOversizedFiguresAreLeftOutAndListed() async throws {
        let project = temp.appendingPathComponent("project")
        let big = project.appendingPathComponent("huge.pdf")
        XCTAssertTrue(FileManager.default.createFile(atPath: big.path, contents: Data([1])))
        let h = try FileHandle(forWritingTo: big)
        try h.truncate(atOffset: UInt64(CollabBlobs.Limits().maxFileBytes + 1)) // sparse: no disk used
        try h.close()
        let (host, guest) = try await hostAndGuest()
        let root = try XCTUnwrap(guest.liveShare.root)
        try await waitUntil("left out") { !host.liveShare.figuresLeftOut.isEmpty }
        XCTAssertEqual(host.liveShare.figuresLeftOut.count, 1)
        XCTAssertTrue(host.liveShare.figuresLeftOut[0].hasPrefix("huge.pdf ("), host.liveShare.figuresLeftOut[0])
        try await waitUntil("figure") { self.contents(root, "figure.png") != nil }
        XCTAssertNil(contents(root, "huge.pdf"))
    }

    func testHostingNeedsASavedProject() {
        let model = ShellModel()
        models = [model]
        model.replaceProject(entryText: "x")
        model.documentURL = nil
        model.liveShare.startHosting()
        XCTAssertFalse(model.liveShare.isActive)
        XCTAssertEqual(model.liveShare.note, "Save the document first: Live Share shares a project folder.")
    }

    func testBadInvitationSaysWhy() {
        let model = ShellModel()
        models = [model]
        model.liveShare.join(link: "https://example.com", name: "x", disposition: .none)
        XCTAssertEqual(model.liveShare.note, "This is not a FlashTeX Live Share invitation.")
        XCTAssertFalse(model.liveShare.isActive)
    }
}
