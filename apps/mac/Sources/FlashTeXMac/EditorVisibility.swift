import AppKit

/// The editor's column can be hidden (the narrow layout's Show preview, a
/// divider dragged over it) while its text view lives on, caret and all.
/// The rules that keep text nobody sees from changing:
///
/// - The hidden text view has no keyboard: it refuses it and gives it up
///   (`CompletingTextView.becomeFirstResponder` / `viewDidHide`), so typing,
///   paste, Undo and Vim, which all start from the keyboard focus, cannot
///   reach it. The page has the keyboard meanwhile
///   (`EditorPreviewSplitViewController`).
/// - A jump the user asks for shows the text: setting `ShellModel.selection`
///   does it, unless the selection is marked `passive`.
/// - So does an edit the user confirmed in this window (`pendingEdit`).
/// - A command that edits at the caret from a menu shows the text and
///   changes nothing (`caretIsOnScreen`).
extension ShellModel {
    /// Whether the editor's column is hidden now.
    var editorIsHidden: Bool { editorColumn?.editorItem.isCollapsed ?? (narrowLayout && narrowPreviewShown) }

    /// Shows the editor's column and gives it the `keyboard`; nothing changes when it is showing.
    func revealEditor(keyboard: Bool = true) {
        if narrowPreviewShown { narrowPreviewShown = false }
        editorColumn?.showEditor(keyboard: keyboard)
    }

    /// For a menu command that edits at the caret: true when the user can
    /// see what it would change. Otherwise the text comes back with the
    /// caret or selection in view, and the command is to be given again.
    func caretIsOnScreen() -> Bool {
        guard editorIsHidden else { return true }
        let length = (activeText as NSString).length
        let location = min(max(caretUTF16, 0), length)
        selectInEditor(NSRange(location: location, length: min(max(caretLengthUTF16, 0), length - location)), selects: true)
        navigationNote = "The text was hidden, so nothing was changed. Choose the command again to change what is selected here."
        return false
    }
}

extension ShellModel.PendingEdit {
    /// An edit the user confirmed in this window (a quick fix, a rename, a
    /// table) shows the text it changes. A capture, which another device may
    /// insert, and a bridge-verified edit leave the view alone.
    var showsEditor: Bool { revision != nil && captureRefund == nil }
}
