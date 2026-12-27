import Foundation

extension ShellModel.PendingEdit {
    /// What the edit wrote, to show and to put the caret after: all of it,
    /// except when the whole document is replaced (the capture bridge brings
    /// back its own copy). Then only the part that differs, or the caret
    /// would go to the end of the file.
    func written(over old: NSString) -> NSRange {
        let new = text as NSString
        guard nsRange.location == 0, nsRange.length > 0, nsRange.length == old.length else {
            return NSRange(location: nsRange.location, length: new.length)
        }
        var start = 0, tail = 0
        while start < min(new.length, old.length), new.character(at: start) == old.character(at: start) { start += 1 }
        while tail < min(new.length, old.length) - start,
              new.character(at: new.length - 1 - tail) == old.character(at: old.length - 1 - tail) { tail += 1 }
        let changed = NSRange(location: start, length: new.length - start - tail)
        return changed.length == 0 ? changed : new.rangeOfComposedCharacterSequences(for: changed)
    }
}
