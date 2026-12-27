import AppKit

extension NSSavePanel { // (NSOpenPanel is one)
    /// The file or folder chosen, nil for Cancel. The panel is a sheet on
    /// `model`'s window (or on the sheet that asked), so the other windows
    /// go on; without a window on screen it stands alone. What it is for may
    /// have changed when it answers.
    @MainActor func choose(for model: ShellModel?) async -> URL? {
        var window = model.flatMap { ProjectWindows.shared.entry(for: $0)?.window }
        while let sheet = window?.attachedSheet {
            if sheet is NSSavePanel { return nil } // asking already
            window = sheet
        }
        let answer = if let window, window.isVisible { await beginSheetModal(for: window) } else { runModal() }
        return answer == .OK ? url : nil
    }
}
