import AppKit
import XCTest
@testable import FlashTeXMac

/// ⌘G / ⇧⌘G (Find Next / Previous, #2801) reach the source editor's find bar
/// from the find bar's own search field: `EditorFindAction` targets the
/// editor text view rather than the field's field editor, which is a text
/// view without a find bar.
@MainActor
final class EditorFindTests: XCTestCase {
    /// Stands in for the find bar's search field: the field editor's delegate.
    private final class SearchFieldStandIn: NSView, NSTextViewDelegate {}

    /// The editor's scroll view with a find-bar-like container holding the field.
    private func editorWithFindField(usesFindBar: Bool = true) -> (NSScrollView, NSTextView, SearchFieldStandIn) {
        let scroll = NSTextView.scrollableTextView()
        let editor = scroll.documentView as! NSTextView
        editor.usesFindBar = usesFindBar
        let bar = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 28))
        let field = SearchFieldStandIn(frame: NSRect(x: 4, y: 4, width: 120, height: 20))
        bar.addSubview(field)
        scroll.addSubview(bar)
        return (scroll, editor, field)
    }

    func testTheFindFieldsFieldEditorTargetsTheSourceEditor() {
        let (_, editor, field) = editorWithFindField()
        XCTAssertTrue(EditorFindAction.findBarClient(enclosing: field) === editor)

        let fieldEditor = NSTextView()
        fieldEditor.isFieldEditor = true
        fieldEditor.delegate = field
        XCTAssertTrue(EditorFindAction.findBarClient(of: fieldEditor) === editor,
                      "⌘G typed in the find bar's field goes to the editor whose bar it is")
    }

    func testOtherFirstRespondersKeepTheResponderChain() {
        let (_, editor, field) = editorWithFindField()
        XCTAssertNil(EditorFindAction.findBarClient(of: editor), "the editor itself is reached through the responder chain")
        XCTAssertNil(EditorFindAction.findBarClient(of: nil))
        XCTAssertNil(EditorFindAction.findBarClient(of: field), "not a text view")

        let outside = SearchFieldStandIn() // a field outside any editor
        let unrelated = NSTextView()
        unrelated.isFieldEditor = true
        unrelated.delegate = outside
        XCTAssertNil(EditorFindAction.findBarClient(of: unrelated))
        withExtendedLifetime(outside) {}
    }

    func testAScrollViewWithoutAFindBarIsNotAFindClient() {
        let (_, _, field) = editorWithFindField(usesFindBar: false)
        XCTAssertNil(EditorFindAction.findBarClient(enclosing: field))
    }
}
