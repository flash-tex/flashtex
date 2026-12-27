import AppKit
import FlashTeXDisplayListV3

/// The last Problems stay while an environment's name is being typed.
///
/// `\begin{item` compiles to an "environment undefined" error and, since the
/// document then stops short, to warnings about citations that are fine. The
/// compile's rows are held, not shown, until the caret leaves the name or
/// nothing has been typed for `pause`; then they show as they are. A compile
/// of the finished name replaces them, so nothing that is wrong stays hidden.
@MainActor
final class EngineV3ProblemHold {
    /// A finished compile's Problems, not shown yet.
    struct Held {
        var compileID: Int
        var tex: EngineV3ProblemsPipeline.TeXInput
        var failed: Bool
        /// The editor's revision at the compile's end: a later one has a compile coming.
        var editorRevision: Int
    }

    /// How long after the last edit the true result shows, wherever the caret is.
    var pause: TimeInterval = 1.5
    private(set) var held: Held?
    /// When the text last changed, and the editor it changed in.
    var lastEditNs: UInt64 = 0
    weak var editor: NSTextView?
    /// The newest compile sent while the name was unfinished: only it and
    /// older ones are held once the caret is past the name.
    private(set) var lastUnfinishedID = 0
    private var timer: DispatchWorkItem?

    /// Whether the author is typing an environment's name now. `sent`: the last compile sent.
    func isTypingName(model: ShellModel, sent: Int) -> Bool {
        guard remaining > 0 else { return false }
        let unfinished: Bool
        if let editor, editor.window != nil, let text = editor.textStorage?.mutableString {
            unfinished = Self.inEnvironmentName(text, caret: editor.selectedRange().location)
        } else {
            unfinished = Self.inEnvironmentName(model.activeText as NSString, caret: model.caretUTF16)
        }
        if unfinished { lastUnfinishedID = max(lastUnfinishedID, sent) }
        return unfinished
    }

    /// Whether compile `id`'s Problems wait.
    func holds(_ id: Int, model: ShellModel, sent: Int) -> Bool {
        isTypingName(model: model, sent: sent) || (held != nil && id <= lastUnfinishedID && id < sent && remaining > 0)
    }

    /// Seconds until the author has stopped typing.
    private var remaining: TimeInterval {
        guard lastEditNs > 0 else { return 0 }
        return pause - Double(MonotonicClock.nowNs() &- lastEditNs) / 1e9
    }

    /// Keeps `held` until `release` is called: by the caller, or here after the pause.
    func hold(_ held: Held, release: @escaping @MainActor () -> Void) {
        self.held = held
        schedule(release)
    }

    private func schedule(_ release: @escaping @MainActor () -> Void) {
        timer?.cancel()
        let work = DispatchWorkItem { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.held != nil else { return }
                if self.remaining > 0 { self.schedule(release) } else { release() } // typing went on
            }
        }
        timer = work
        DispatchQueue.main.asyncAfter(deadline: .now() + max(remaining, 0.01), execute: work)
    }

    /// What was held, held no longer.
    func take() -> Held? {
        timer?.cancel()
        timer = nil
        defer { held = nil }
        return held
    }

    /// Whether the caret (UTF-16) is in the name of a `\begin{…}` or
    /// `\end{…}`, or right after a `\begin` or `\end` with no brace yet.
    /// Looks at most `reach` characters back, however long the document is.
    nonisolated static func inEnvironmentName(_ text: NSString, caret: Int) -> Bool {
        guard caret > 0, caret <= text.length else { return false }
        let reach = 64
        let start = max(0, caret - reach)
        let before = text.substring(with: NSRange(location: start, length: caret - start)) as NSString
        var end = before.length
        let brace = before.range(of: "{", options: .backwards)
        if brace.location != NSNotFound {
            let name = before.substring(from: NSMaxRange(brace))
            if name.rangeOfCharacter(from: nameEnds) == nil { end = brace.location }
        }
        let head = before.substring(to: end)
        for command in ["\\begin", "\\end"] where head.hasSuffix(command) {
            return !head.dropLast(command.count).hasSuffix("\\") // `\\begin` is a line break, then text
        }
        return false
    }
    private nonisolated static let nameEnds = CharacterSet(charactersIn: "}\\%$&").union(.newlines)
}
