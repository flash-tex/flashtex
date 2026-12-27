import AppKit
import FlashTeXAccessibility

/// The one check for commands that change the document's text from outside
/// the editor's own keys (menus with their shortcuts, the command palette):
/// the text is on screen, and no sheet or modal window is over it. Bold and
/// Underline went through the model and changed the text behind an open
/// sheet; Delete Line did not, only because AppKit sends it to whatever has
/// the keyboard.
extension AccessibilityCommand {
    enum TextChange {
        /// Edits at the caret at once.
        case atCaret
        /// Asks first in a sheet of its own, or replaces the whole buffer.
        case notAtCaret
    }

    /// How the command changes the text, nil when it does not. No `default`:
    /// a new command does not compile until it is sorted here, and
    /// `EditBehindSheetTests` checks its menu item.
    var textChange: TextChange? {
        switch self {
        case .boldSelection, .emphasizeSelection, .underlineSelection,
             .duplicateLine, .duplicateLineUp, .moveLineUp, .moveLineDown, .deleteLine, .joinLines,
             .sortLinesAscending, .sortLinesDescending, .trimTrailingWhitespace, .reindentLines, .reindentDocument,
             .toggleComment, .completion, .completionList, .texpandCommand, .undo:
            return .atCaret
        case .wrapInEnvironment, .wrapInCommand, .changeEnvironment, .editTable, .renameSymbol, .addCitation,
             .restoreDiscardedBuffer:
            return .notAtCaret
        case .editorPreferences, .checkForUpdates,
             .openLaTeXFile, .newProject, .newWindow, .newFile, .renameFile, .moveFile, .projectFonts, .save, .saveAs, .close, .showInFinder,
             .compile, .stopCompile,
             .exportPDF, .exportAccessiblePDF, .exportWebPage, .printDocument, .printSource, .compareWith, .versionHistory,
             .checkBeforeSubmitting, .packageForSubmission,
             .pinInsertionPoint, .openCaptureProposal, .submitSampleCapture, .convertCapture, .nearbyCompanion,
             .commandPalette, .toggleProject, .toggleOutline, .togglePreview, .toggleDarkPreview, .toggleProblems, .toggleCaptures, .present,
             .zoomIn, .zoomOut, .actualSize, .fitWidth, .fitPage, .increaseEditorFontSize, .decreaseEditorFontSize, .resetEditorFontSize,
             .signatureHelp, .toggleVimKeybindings, .fold, .unfold, .foldAll, .unfoldAll,
             .nextTab, .previousTab, .goToMatching, .nextDiagnostic, .previousDiagnostic, .nextOccurrence, .previousOccurrence, .copyDiagnosticsAsText,
             .revealCaretInPreview, .goToDefinition, .goToSymbol, .goToLine, .goToPage, .nextPage, .previousPage, .selectEnvironment, .selectPreviewItemSource,
             .accessibilityHelp,
             .find, .findAndReplace, .findInProject, .findNext, .findPrevious, .useSelectionForFind, .jumpToSelection:
            return nil
        }
    }
}

extension ShellModel {
    /// Whether a sheet or a modal window is over the text now. (`sheetIsOpen`
    /// is the same for sheets, observable, for greying the menu items.)
    var textIsCovered: Bool { sheetIsAttached || commandPaletteShown || NSApp?.modalWindow != nil }
    private var sheetIsAttached: Bool { editorColumn?.view.window?.attachedSheet != nil }

    /// Whether a command may change the text now. Refused, the status bar says why.
    func mayChangeText(_ change: AccessibilityCommand.TextChange) -> Bool {
        if textIsCovered {
            NSSound.beep()
            navigationNote = commandPaletteShown ? "The command palette is open, so nothing was changed. Close it first."
                : "A sheet is open, so nothing was changed. Close it first."
            return false
        }
        return change == .notAtCaret || caretIsOnScreen() // EditorVisibility.swift
    }

    /// Whether a command may open its sheet now. SwiftUI keeps a sheet asked
    /// for while another is open, and opened it by itself once that one closed.
    func mayOpenSheet() -> Bool {
        guard textIsCovered else { return true }
        NSSound.beep()
        return false
    }

    /// Runs a menu item's command if the text may change now.
    func changeText(_ command: AccessibilityCommand, _ run: () -> Void) {
        if let change = command.textChange, !mayChangeText(change) { return }
        run()
    }

    /// Runs `command` once the sheet it was chosen in is gone.
    func afterSheet(_ command: @escaping @MainActor () -> Void) {
        if sheetIsAttached { waitingForSheet.append(command) } else { DispatchQueue.main.async { command() } }
    }

    /// The window's sheet began or ended (EditorPreviewSplitViewController).
    func sheetChanged(open: Bool) {
        if sheetIsOpen != open { sheetIsOpen = open }
        guard !open, !waitingForSheet.isEmpty else { return }
        let commands = waitingForSheet
        waitingForSheet = []
        DispatchQueue.main.async { for command in commands { command() } }
    }
}
