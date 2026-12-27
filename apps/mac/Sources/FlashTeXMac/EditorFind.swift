import AppKit
import SwiftUI

/// Routes classic Find-menu actions to whichever `NSTextView` is first
/// responder — normally the source editor (`SourceEditorView.makeNSView`,
/// `usesFindBar = true`) — the way a literal `NSMenuItem` with `target = nil`
/// and a numeric tag would: AppKit walks the responder chain from the first
/// responder until something implements the selector, exactly as it does for
/// a plain Interface-Builder-wired Find menu.
///
/// `performTextFinderAction(_:)` is used rather than the older
/// `performFindPanelAction(_:)`: a `usesFindBar` text view owns its
/// `NSTextFinder` privately (there is no public accessor to call its actions
/// directly), and only the newer selector's action set (`NSTextFinder.Action`)
/// has the case this feature needs that the legacy `NSFindPanelAction` enum
/// lacks — `showReplaceInterface`, which opens the find bar already showing
/// its Replace row for "Find and Replace…". Both selectors share tags 1–10
/// for the actions they have in common (next, previous, "use selection", …),
/// so every other item here behaves exactly as the classic wiring would.
///
/// Replacements `NSTextFinder` makes go through the client `NSTextView`'s
/// normal `shouldChangeText(in:replacementString:)` / `didChangeText()` path
/// — the same one `SourceEditorView.Coordinator` uses for every other edit —
/// so they land as one undo step and are reported through the editor's usual
/// `textDidChange` delegate hook (the model sees the new text and recompiles)
/// without anything here needing to know about it.
///
/// The find bar's own match highlighting and the editor's temporary-attribute
/// painters key off different `NSAttributedString.Key`s and so never erase
/// each other: syntax colouring is `.foregroundColor`
/// (`SyntaxPainter.key`, `SyntaxHighlighter.swift`), diagnostic underlines are
/// `.underlineStyle` / `.underlineColor` / `.toolTip`
/// (`SourceEditorView.MarkPainter.keys`), and only the brace-match highlight
/// (`SourceEditorView.Coordinator.highlightKey`) shares `.backgroundColor`
/// with the find bar's own highlight — a cosmetic, self-healing overlap
/// (`refreshBraceHighlight` recomputes it on the next caret move) rather than
/// one that can strip syntax colour or diagnostics.
@MainActor
enum EditorFindAction {
    /// Finding is a request for the text: a hidden editor comes back, with
    /// the keyboard, before the action goes to it.
    static func send(_ action: NSTextFinder.Action, showing model: ShellModel) {
        model.revealEditor()
        send(action)
    }

    static func send(_ action: NSTextFinder.Action) {
        let sender = NSMenuItem()
        sender.tag = action.rawValue
        NSApp.sendAction(#selector(NSTextView.performTextFinderAction(_:)), to: findBarClient(of: NSApp.keyWindow?.firstResponder), from: sender)
    }

    /// The text view a Find action is for when the responder chain would pick
    /// the wrong one: while the find bar's own search field has the keyboard,
    /// the first responder is that field's field editor — itself an
    /// `NSTextView`, but one without a find bar, so ⌘G sent "to nil" would be
    /// offered to it first instead of the editor. The find bar sits inside the editor's
    /// `NSScrollView` (`findBarView`), so walking up from the field reaches
    /// the scroll view whose document view is the source editor. `nil` (any
    /// other first responder) keeps the plain responder-chain dispatch.
    static func findBarClient(of responder: NSResponder?) -> NSTextView? {
        guard let editor = responder as? NSTextView, editor.isFieldEditor else { return nil }
        return findBarClient(enclosing: editor.delegate as? NSView)
    }

    /// The nearest enclosing scroll view's document view that uses a find bar.
    static func findBarClient(enclosing view: NSView?) -> NSTextView? {
        var view = view
        while let v = view {
            if let scroll = v as? NSScrollView, let client = scroll.documentView as? NSTextView, client.usesFindBar { return client }
            view = v.superview
        }
        return nil
    }

    /// "Jump to Selection": scrolls the current selection into view and
    /// centers it. Not an `NSTextFinder.Action` — Cocoa's own Find submenu
    /// binds this item straight to `NSTextView.centerSelectionInVisibleArea(_:)`.
    static func centerSelection(showing model: ShellModel) {
        model.revealEditor()
        centerSelection()
    }

    static func centerSelection() {
        NSApp.sendAction(#selector(NSTextView.centerSelectionInVisibleArea(_:)), to: nil, from: nil)
    }
}

/// Edit ▸ Find submenu, added from `FlashTeXMacApp` with one line
/// (`FindCommands()`). Targets the first responder rather than a specific
/// view, so it needs no `ShellModel` or `FocusedValue` plumbing.
///
/// "Find Next"/"Find Previous" are ⌘G / ⇧⌘G, the standard Mac keys (#2801):
/// they work from the text as well as from the find bar's search field
/// (where Return / Shift-Return do the same). Convert Capture, which held
/// ⇧⌘G, is ⌥⌘G; `CommandTableTests` keeps every documented shortcut unique.
struct FindCommands: Commands {
    var model: ShellModel

    var body: some Commands {
        CommandGroup(after: .textEditing) {
            Menu("Find") {
                Button("Find…") { EditorFindAction.send(.showFindInterface, showing: model) }
                    .keyboardShortcut("f", modifiers: [.command])
                Button("Find and Replace…") { EditorFindAction.send(.showReplaceInterface, showing: model) }
                    .keyboardShortcut("f", modifiers: [.command, .option])
                // Across the project's files (ProjectSearchPanel.swift).
                Button("Find in Project…") { model.projectSearch.present() }
                    .keyboardShortcut("f", modifiers: [.command, .shift])
                    .disabled(model.sheetIsOpen)
                Divider()
                Button("Find Next") { EditorFindAction.send(.nextMatch, showing: model) }
                    .keyboardShortcut("g", modifiers: [.command])
                Button("Find Previous") { EditorFindAction.send(.previousMatch, showing: model) }
                    .keyboardShortcut("g", modifiers: [.command, .shift])
                Divider()
                Button("Use Selection for Find") { EditorFindAction.send(.setSearchString) }
                    .keyboardShortcut("e", modifiers: [.command])
                Button("Jump to Selection") { EditorFindAction.centerSelection(showing: model) }
                    .keyboardShortcut("j", modifiers: [.command])
            }
        }
    }
}
