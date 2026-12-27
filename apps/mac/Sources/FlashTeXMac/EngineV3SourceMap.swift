import AppKit
import Foundation
import FlashTeXDisplayListV3
import FlashTeXPreviewV3
import FlashTeXProtocol

// Forward and reverse search in the engine-v3 preview (SyncTeX-equivalent,
// DESIGN.md §6.1). The display list's SOURCES and SPAN/col items are the
// map (protocol §5.3); DL3SourceIndex (FlashTeXPreviewV3) does the geometry.
// Agreement with pdflatex's own SyncTeX on the parity fixtures is measured by
// FlashTeXPreviewV3Tests.SourceMapOracleTests.

/// A place in the preview: a page (0-based index) and a rect in that page's
/// points, y down from its top-left corner.
struct EngineV3Place: Equatable {
    var page: Int
    var rect: CGRect
}

extension EngineV3Session {
    /// The project-relative path of a file the engine read (the project copy's
    /// path), or nil for a file outside the project (a package).
    func projectPath(ofEngineFile file: String) -> String? {
        guard let copy = projectCopy else { return nil }
        // The engine may name the copy by its real path (/private/var/… for
        // /var/…): both spellings, worked out once per copy (a realpath per
        // call made the caret mark's per-keystroke lookup cost a syscall per file).
        let roots: [String]
        if let c = copyRoots, c.copy == copy { roots = c.roots } else {
            let real = realpath(copy.path, nil).map { p in defer { free(p) }; return String(cString: p) }
            roots = [copy.standardizedFileURL.path] + (real.map { [$0] } ?? [])
            copyRoots = (copy, roots)
        }
        var f = file
        if let root = roots.first(where: { f.hasPrefix($0 + "/") }) { f.removeFirst(root.count + 1) } else if f.hasPrefix("/") { return nil }
        while f.hasPrefix("./") { f.removeFirst(2) }
        return f
    }

    /// Page `i`'s glyph index (built on first use, bounded:
    /// EngineV3GlyphIndexes.swift); nil when the page is not held.
    func sourceIndex(page i: Int) -> DL3SourceIndex? {
        guard pages.index(forKey: i) != nil else { return nil }
        if let hit = glyphIndexes.cached(i) { return hit }
        guard let p = pages[i] else { return nil }
        return glyphIndexes.index(i, of: p)
    }

    /// Whether page `i` can show any of `spans` (its glyphs' spans, kept
    /// per page): a page that cannot is skipped without building its index.
    func pageMayShow(_ i: Int, spans: Set<UInt32>) -> Bool {
        if let known = glyphIndexes.mayShow(i, spans) { return known }
        guard let p = pages[i] else { return false }
        return glyphIndexes.summarize(i, of: p, spans)
    }

    /// Forward search: where `path` (project-relative) line `line` (1-based),
    /// byte column `col`, is in the preview: the glyph at (or the last before)
    /// that column on the first page that shows the line; without a column
    /// (or when the engine knew none), the line's box there.
    func place(path: String, line: Int, col: Int?) -> EngineV3Place? {
        place(spans: sourceMap.spans(line: line) { self.projectPath(ofEngineFile: $0) == path }, col: col)
    }

    /// Forward search for a line's spans: the first page with a glyph of
    /// them, and the box of those it draws on the page (a covered beamer
    /// overlay's are drawn off it: `DL3SourceIndex.onPage`). Only pages
    /// whose glyphs carry one of the spans are indexed (caret follow runs
    /// this after every recompile).
    func place(spans: Set<UInt32>, col: Int?) -> EngineV3Place? {
        guard !spans.isEmpty else { return nil }
        for i in 0 ..< pageCount where pageMayShow(i, spans: spans) {
            guard let ix = sourceIndex(page: i) else { continue }
            let gs = ix.glyphs(of: spans, col: col)
            if let box = ix.target(gs) { return EngineV3Place(page: i, rect: box) }
        }
        return nil
    }

    /// Forward search from a byte offset of a document.
    func place(path: String, byte: Int, in text: String) -> EngineV3Place? {
        let (line, col) = Self.lineAndColumn(byte: byte, in: text)
        return place(path: path, line: line, col: col)
    }

    /// Forward search as SyncTeX answers it (`synctex view`, what Skim and
    /// TeXShop show): the caret's line and column when the line has glyphs;
    /// else the nearest line of the same file that has, the next line before
    /// the previous one at the same distance (no column then). A beamer
    /// frame's body is read as a macro argument, so every glyph of the frame
    /// is recorded against its `\end{frame}` line: a caret in the body maps
    /// to that line's slide, as SyncTeX's does (#2599). Reveal Caret and
    /// caret follow; `place(path:line:col:)` stays exact.
    func forwardSearch(path: String, byte: Int, in text: String) -> EngineV3Place? {
        let (line, col) = Self.lineAndColumn(byte: byte, in: text)
        let ids = sourceMap.fileIDs { self.projectPath(ofEngineFile: $0) == path }
        guard !ids.isEmpty else { return nil }
        if let p = place(spans: sourceMap.spans(line: line, files: ids), col: col) { return p }
        let last = EditorDiagnostics.newlines(before: text.utf8.count, in: text).0 + 1
        var d = 1
        while line + d <= last || line - d >= 1 {
            for l in [line + d, line - d] where l >= 1 && l <= last {
                if let p = place(spans: sourceMap.spans(line: l, files: ids), col: nil) { return p }
            }
            d += 1
        }
        return nil
    }

    /// Reverse search: the source of the glyph under `point` (page points) of page `i`.
    func source(page i: Int, at point: CGPoint) -> (path: String, line: Int, col: Int?)? {
        guard let g = sourceIndex(page: i)?.hit(point), let loc = sourceMap.location(of: g.span),
              let path = projectPath(ofEngineFile: loc.path) else { return nil }
        return (path, loc.line, g.col == 0xFFFF ? nil : Int(g.col))
    }

    /// 1-based line and 0-based byte column of `byte` in `text`.
    /// Counted with `memchr` (`EditorDiagnostics.newlines(before:in:)`).
    static func lineAndColumn(byte: Int, in text: String) -> (Int, Int) {
        let (count, start) = EditorDiagnostics.newlines(before: byte, in: text)
        return (count + 1, max(0, byte - start))
    }
}

extension ShellModel {
    /// The caret in the engine-v3 preview (CaretFollow's target): the glyph
    /// at the caret's column on the first page that shows its line.
    func engineV3CaretTarget() -> CaretFollow.Target? {
        guard let byte = caretByte, let place = engineV3.forwardSearch(path: activePath, byte: byte, in: activeText) else { return nil }
        return CaretFollow.Target(page: place.page, rect: place.rect)
    }

    /// Reverse search result → the editor: open the file if the project has
    /// it but the editor does not yet (`\input`/`\include`), put the caret
    /// beside the clicked letter (EngineV3ClickCaret.swift; without `click`,
    /// before the source character), or at the line when the column is unknown.
    func navigateEngineV3(path: String, line: Int, col: Int?, click: EngineV3ClickCaret.Click? = nil) {
        if documents.contains(where: { $0.path == path }) {
            selectEngineV3(path: path, line: line, col: col, click: click)
            return
        }
        navigationToken &+= 1
        let token = navigationToken, revision = editorRevision
        Task { @MainActor in
            let outcome = await project.openDocument(path)
            switch outcome {
            case .refused(let why): navigationNote = "Cannot open \(path): \(why)"
            case _ where navigationToken != token || editorRevision != revision: break // typed or went elsewhere meanwhile
            default: selectEngineV3(path: path, line: line, col: col, click: click)
            }
        }
    }

    private func selectEngineV3(path: String, line: Int, col: Int?, click: EngineV3ClickCaret.Click?) {
        guard let doc = documents.first(where: { $0.path == path }) else { navigationNote = "No open document named \(path)."; return }
        guard let lineRange = EngineV3Session.lineByteRange(doc.text, line: line) else {
            navigationNote = "\(path) has no line \(line) now."
            return
        }
        var start = lineRange.lowerBound + min(col ?? 0, lineRange.count)
        // One character at the column, else the whole line: what the highlight shows.
        var end = col == nil ? lineRange.upperBound : start
        if col != nil, start < lineRange.upperBound {
            let bytes = Array(doc.text.utf8)
            // The engine's column is the character's last byte: `ë` was refused as half a character.
            while start > lineRange.lowerBound, bytes[start] & 0xC0 == 0x80 { start -= 1 }
            end = start + 1
            while end < lineRange.upperBound, bytes[end] & 0xC0 == 0x80 { end += 1 }
        }
        guard case .selected(let ns, _) = Navigation.editorRange(start: start, end: end, in: doc.text, path: path) else { return }
        if activePath != path { activePath = path }
        let place = click.flatMap { c in col.flatMap { EngineV3ClickCaret.place(c, lineStart: lineRange.lowerBound, col: min($0, lineRange.count), in: doc.text) } }
        selection = .init(path: path, nsRange: place?.mark ?? ns, token: (selection?.token ?? 0) + 1, caret: place?.caret)
        caretUTF16 = place?.caret ?? ns.location
        caretLengthUTF16 = 0
        // Where the caret is, as an author counts: not the byte the engine read last.
        let at = col == nil ? nil : SourceEditorView.lineColumn(text: doc.text, utf16: caretUTF16)
        navigationNote = at.map { "\(path):\($0.line):\($0.column)" } ?? "\(path):\(line)"
    }
}
