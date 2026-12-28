// Design review pictures (lane design-fable): the whole window with real
// documents and a running engine, off screen. Not a regression test: it
// writes PNGs to the folder named by DESIGN_SHOTS and skips without it.
import AppKit
import HostedWindows
import SwiftUI
import XCTest
import FlashTeXProtocol
@testable import FlashTeXMac

@MainActor final class ZZDayShots: XCTestCase {
    static var out: URL? { ProcessInfo.processInfo.environment["DESIGN_SHOTS"].map { URL(fileURLWithPath: $0) } }
    static var docs: URL { URL(fileURLWithPath: ProcessInfo.processInfo.environment["DESIGN_DOCS"] ?? "/nonexistent") }
    static let laptop = CGSize(width: 1440, height: 900)
    static let large = CGSize(width: 2560, height: 1440)

    override func setUp() async throws {
        guard Self.out != nil else { throw XCTSkip("set DESIGN_SHOTS to a folder to write the review pictures") }
    }

    /// One window that stays up while the engine works, captured at will.
    @MainActor final class Stage {
        let window: NSWindow
        let model: ShellModel
        init(_ model: ShellModel, size: CGSize) {
            self.model = model
            window = HostedWindowSupport.window(contentRect: NSRect(origin: .zero, size: size),
                styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView])
            window.colorSpace = .sRGB
            window.appearance = Appearance.light.nsAppearance
            let c = NSHostingController(rootView: ContentView().environment(model).environmentObject(DesignFixtures.nearby()))
            c.sizingOptions = []
            c.view.frame = CGRect(origin: .zero, size: size)
            window.contentViewController = c
            window.setContentSize(size)
            window.orderFrontRegardless()
            spin(1)
        }
        func spin(_ seconds: TimeInterval) { RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds)) }
        @discardableResult func wait(_ timeout: TimeInterval, _ cond: () -> Bool) -> Bool {
            let end = Date(timeIntervalSinceNow: timeout)
            while !cond() { if Date() > end { return false }; spin(0.1) }
            return true
        }
        /// Pages are on screen and the engine rests.
        @discardableResult func settled(_ timeout: TimeInterval) -> Bool {
            let ok = wait(timeout) { self.model.engineV3.pageCount > 0 && !self.model.engineV3.compiling }
            spin(2.5)
            return ok
        }
        func resize(_ size: CGSize) { window.setContentSize(size); spin(1.5) }
        /// The editor takes the keyboard, so its current-line band is drawn.
        func focusEditor() {
            func find(_ v: NSView?) -> NSTextView? {
                guard let v else { return nil }
                if let t = v as? NSTextView, t.isEditable, !t.isFieldEditor, t.enclosingScrollView != nil { return t }
                return v.subviews.lazy.compactMap { find($0) }.first
            }
            if let t = find(window.contentView), window.firstResponder !== t { window.makeFirstResponder(t) }
        }
        func shot(_ name: String, looks: [Appearance] = Appearance.allCases) {
            focusEditor()
            for a in looks {
                window.appearance = a.nsAppearance
                model.darkPreview = a == .dark // what a new window does in each appearance (EditorPreferences.darkPreviewDefault)
                spin(1.6)
                guard let image = windowServerCapture(of: window),
                      let d = NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:]),
                      let out = ZZDayShots.out else { XCTFail(name); continue }
                try? d.write(to: out.appendingPathComponent("\(name)-\(a.rawValue).png"))
            }
            window.appearance = Appearance.light.nsAppearance
            model.darkPreview = false
        }
        var editor: NSTextView? {
            func find(_ v: NSView?) -> NSTextView? {
                guard let v else { return nil }
                if let t = v as? NSTextView, t.isEditable, !t.isFieldEditor, t.enclosingScrollView != nil { return t }
                return v.subviews.lazy.compactMap { find($0) }.first
            }
            return find(window.contentView)
        }
        /// The same window as the proposals would draw it.
        func mockShot(_ name: String, looks: [Appearance] = [.light], zoomPercent: CGFloat? = nil, editorWidth: CGFloat? = nil) {
            DesignMock.on = true
            // The editor | preview split, moved as the proposal would place it.
            var split: NSSplitView?, was: CGFloat = 0
            if let editorWidth {
                var v: NSView? = editor
                while let p = v?.superview { if let s = p as? NSSplitView, s.isVertical, s.arrangedSubviews.count == 2 { split = s; break }; v = p }
                if let split { was = split.arrangedSubviews[0].frame.width; split.setPosition(editorWidth, ofDividerAt: 0); spin(1) }
            }
            defer { if let split { split.setPosition(was, ofDividerAt: 0); spin(1) } }
            if let tv = editor { EditorPreferences.setLineWrapping(true, on: tv) }
            let zoom = model.previewZoom
            if let zoomPercent, model.previewFitScale > 0 { model.previewZoom = zoomPercent / 100 / model.previewFitScale }
            spin(1.5)
            shot(name, looks: looks)
            DesignMock.on = false
            model.previewZoom = zoom
            if let tv = editor { EditorPreferences.setLineWrapping(true, on: tv) }
            spin(1)
        }
        /// Pages or a failure, pressing Compile again when the engine gave up waiting.
        @discardableResult func compiled(_ timeout: TimeInterval) -> Bool {
            let end = Date(timeIntervalSinceNow: timeout)
            var pressed = Date()
            while Date() < end {
                spin(0.5)
                if model.engineV3.compiling { continue }
                if model.engineV3.pageCount > 0 || model.compileSummary.state == .failed { spin(2.5); return true }
                if case .starting = model.engineV3.phase { continue }
                if Date().timeIntervalSince(pressed) > 20 { pressed = Date(); model.compileCommand() }
            }
            return false
        }
        func close() { window.orderOut(nil); window.contentViewController = nil }
    }

    private func fresh() -> ShellModel {
        let model = ShellModel()
        model.previewZoom = 1
        model.darkPreview = false
        model.problemsVisible = false
        return model
    }

    private func caret(_ model: ShellModel, at needle: String) {
        let r = (model.activeText as NSString).range(of: needle)
        if r.location != NSNotFound { model.selectInEditor(NSRange(location: r.location + r.length, length: 0)) }
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.5))
        model.revealCaretInPreview() // as Show in Preview does: the page comes to the caret and carries its mark
    }

    private func type(_ model: ShellModel, replacing needle: String, with text: String) {
        let binding = model.editorTextBinding(of: model.editorDocumentIdentity)
        let ns = binding.wrappedValue as NSString
        let r = ns.range(of: needle)
        guard r.location != NSNotFound else { return XCTFail("no \(needle)") }
        binding.wrappedValue = ns.replacingCharacters(in: r, with: text)
        model.compileCommand() // a binding write is not a typed key: nothing else asks for the compile
    }

    private func open(_ path: String, size: CGSize = ZZDayShots.laptop) -> Stage {
        let model = fresh()
        XCTAssertEqual(model.openTex(at: Self.docs.appendingPathComponent(path)), .opened)
        return Stage(model, size: size)
    }

    // MARK: a paper, and what goes wrong in it

    func testA_Paper() {
        let stage = open("paper/main.tex"), model = stage.model
        stage.shot("starting", looks: [.light])
        stage.mockShot("mock-starting")
        XCTAssertTrue(stage.compiled(300), "paper pages")
        caret(model, at: "A recurring bottleneck in these systems is the")
        stage.spin(2)
        stage.shot("paper")
        model.projectVisible = false
        stage.spin(1.5)
        stage.shot("mock-paper-nosidebar")
        model.projectVisible = true
        stage.resize(CGSize(width: 1100, height: 700))
        stage.shot("paper-small", looks: [.light])
        model.projectVisible = false
        stage.spin(1.5)
        stage.shot("mock-paper-small-nosidebar", looks: [.light])
        model.projectVisible = true
        stage.resize(Self.large)
        stage.shot("paper-large", looks: [.light])
        stage.mockShot("mock-paper-large", zoomPercent: 125)
        stage.mockShot("mock-paper-large-split", zoomPercent: 125, editorWidth: 800)
        stage.resize(Self.laptop)

        // An error TeX recovers from and a reference to nowhere.
        type(model, replacing: "A recurring bottleneck", with: "A recurring \\botleneck{} bottleneck (see Section~\\ref{sec:nowhere})")
        stage.spin(1); stage.compiled(120)
        caret(model, at: "A recurring ")
        stage.spin(2)
        stage.shot("paper-problems-closed")
        model.problemsVisible = true
        stage.spin(1.5)
        stage.shot("paper-problems")
        model.problemsVisible = false

        // An error that stops TeX: the pages on screen are now the old ones.
        type(model, replacing: "\\section{Introduction}", with: "\\section{Introduction}\\begin{nosuchenvironment}\\csname endcsname\\end{document")
        stage.spin(1)
        stage.wait(120) { !model.engineV3.compiling }
        stage.spin(4)
        print("ZZ paper-failed", model.compileSummary, model.engineV3.phase, model.engineV3.staleCount, model.engineV3.statusNote)
        stage.shot("paper-failed")
        stage.mockShot("mock-paper-failed", looks: Appearance.allCases)
        stage.close()
    }

    /// A document that never produced a page.
    func testB_NeverCompiled() {
        let model = fresh()
        XCTAssertEqual(model.openTex(at: Self.docs.appendingPathComponent("paper/main.tex")), .opened)
        let binding = model.editorTextBinding(of: model.editorDocumentIdentity)
        binding.wrappedValue = binding.wrappedValue.replacingOccurrences(of: "{article}", with: "{artcle}")
        let stage = Stage(model, size: Self.laptop)
        stage.wait(240) { model.compileSummary.state == .failed }
        stage.spin(3)
        print("ZZ never", model.compileSummary, model.engineV3.phase)
        stage.shot("never-compiled")
        stage.mockShot("mock-never-compiled", looks: Appearance.allCases)
        stage.close()
    }

    func testC_Slides() {
        let stage = open("slides/main.tex"), model = stage.model
        XCTAssertTrue(stage.compiled(300), "slides pages")
        caret(model, at: "The compiler produces a paragraph list.")
        stage.spin(2.5)
        stage.shot("slides")
        stage.resize(Self.large)
        stage.shot("slides-large", looks: [.light])
        stage.close()
    }

    // MARK: a chapter of a maths book

    func testD_Book() async {
        let stage = open("book/infdesc.tex"), model = stage.model
        XCTAssertTrue(stage.compiled(840), "book pages")
        print("ZZ book pages", model.engineV3.pageCount, model.engineV3.phase)
        _ = await model.openAndSwitch("book/number-theory/divisibility.tex", role: .opened) { print("ZZ refused", $0) }
        stage.spin(2)
        caret(model, at: "Certainly $u \\ne 0$, since")
        stage.spin(4)
        stage.shot("book")
        stage.mockShot("mock-book")
        stage.resize(Self.large)
        stage.shot("book-large")
        stage.mockShot("mock-book-large", looks: Appearance.allCases, zoomPercent: 125)
        stage.mockShot("mock-book-large-split", looks: Appearance.allCases, zoomPercent: 125, editorWidth: 800)
        model.outlineVisible = true
        stage.spin(2)
        stage.shot("book-large-outline", looks: [.light])
        model.outlineVisible = false
        stage.resize(CGSize(width: 900, height: 600))
        stage.shot("book-narrow", looks: [.light])
        stage.resize(Self.laptop)

        // An error in a chapter: which file, which line, which page.
        type(model, replacing: "Certainly $u \\ne 0$, since", with: "Certainly $u \\ne 0$ and $u \\nee 2$, since")
        stage.spin(0.4)
        stage.shot("book-typing", looks: [.light])
        stage.spin(1); stage.compiled(240)
        _ = await model.openAndSwitch("infdesc.tex", role: .opened) { print("ZZ refused", $0) }
        stage.spin(2)
        stage.shot("book-error-elsewhere", looks: [.light])
        stage.mockShot("mock-book-error-elsewhere")
        model.problemsVisible = true
        stage.spin(1.5)
        stage.shot("book-problems", looks: [.light])
        stage.close()
    }

    /// The engine is not there at all.
    func testE_NoEngine() {
        setenv("FLASHTEX_HOST", "none", 1)
        let stage = open("paper/main.tex"), model = stage.model
        model.compileCommand()
        stage.spin(3)
        stage.shot("no-engine", looks: [.light])
        stage.mockShot("mock-no-engine")
        stage.close()
        setenv("FLASHTEX_HOST", ProcessInfo.processInfo.environment["DESIGN_HOST"] ?? "", 1)
    }
}
