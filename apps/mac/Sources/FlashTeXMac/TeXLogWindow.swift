import AppKit

/// Show TeX Log: the last compile's `.log` in a window of the app's own,
/// read-only, with the Mac's find bar (⌘F). The file is read off the main
/// thread, again each time the window comes to the front, so after a compile
/// it is the new log. One window, whichever project asked last.
@MainActor
final class TeXLogWindow: NSObject, NSWindowDelegate {
    static let shared = TeXLogWindow()
    /// The end of a longer log is shown: TeX writes the errors as they come and its summary last.
    nonisolated static let maxBytes = 8 * 1024 * 1024

    private(set) var window: NSWindow?
    private let textView: NSTextView
    private let scroll: NSScrollView
    private(set) var url: URL?
    /// The log that is read last (tests wait for it).
    private(set) var reading: Task<Void, Never>?

    override init() {
        scroll = NSTextView.scrollableTextView()
        textView = scroll.documentView as! NSTextView
        super.init()
        textView.isEditable = false
        textView.isRichText = false
        textView.usesFindBar = true
        textView.isIncrementalSearchingEnabled = true
        textView.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        textView.textColor = .labelColor
        textView.backgroundColor = .textBackgroundColor
        textView.textContainerInset = NSSize(width: 8, height: 8)
        textView.setAccessibilityLabel("TeX log")
    }

    var text: String { textView.string }

    /// Shows `url`, the log of `document`. `inFront: false` leaves the window off screen (tests).
    func show(_ url: URL, of document: String, inFront: Bool = true) {
        let another = self.url != url
        self.url = url
        let window = self.window ?? makeWindow()
        self.window = window
        window.title = "TeX Log: \((document as NSString).lastPathComponent)"
        if another { textView.string = "" }
        if inFront { window.makeKeyAndOrderFront(nil) }
        read()
    }

    func windowDidBecomeKey(_ notification: Notification) { read() }

    private func makeWindow() -> NSWindow {
        let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 760, height: 560),
                         styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: true)
        w.isReleasedWhenClosed = false
        w.isRestorable = false
        w.contentView = scroll
        w.contentMinSize = NSSize(width: 400, height: 240)
        w.initialFirstResponder = textView
        w.delegate = self
        w.center()
        w.setFrameAutosaveName("FlashTeX.texLog")
        return w
    }

    private func read() {
        guard let url else { return }
        reading?.cancel()
        reading = Task { [weak self] in
            let text = await Task.detached(priority: .userInitiated) { Self.contents(of: url) }.value
            guard let self, !Task.isCancelled, self.url == url, textView.string != text else { return }
            let place = scroll.contentView.bounds.origin
            textView.string = text
            textView.scroll(place) // (a longer log keeps the place)
        }
    }

    /// The log's text; bytes that are not UTF-8 (TeX writes the input's own) show as "\u{FFFD}".
    nonisolated static func contents(of url: URL, maxBytes: Int = TeXLogWindow.maxBytes) -> String {
        guard let handle = try? FileHandle(forReadingFrom: url) else {
            return "The log is gone. Compile (⌘B) to make a new one."
        }
        defer { try? handle.close() }
        let size = (try? handle.seekToEnd()) ?? 0
        let from = size > UInt64(maxBytes) ? size - UInt64(maxBytes) : 0
        try? handle.seek(toOffset: from)
        let text = String(decoding: (try? handle.readToEnd()) ?? Data(), as: UTF8.self)
        return from == 0 ? text : "(The start of this long log is left out.)\n" + text
    }
}
