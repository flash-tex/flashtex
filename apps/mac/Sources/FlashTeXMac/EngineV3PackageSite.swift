import Foundation
import FlashTeXProtocol

/// Where the document loads a project package or class (#2824): the name
/// in `\usepackage{…}` / `\RequirePackage{…}` (a `.sty`) or
/// `\documentclass{…}` / `\LoadClass{…}` (a `.cls`). A problem inside the
/// package gets this span as a secondary label, "mystyle.sty is loaded
/// here", which the editor draws on the loading line (EditorDiagnostics.
/// packageHints): the gutter, the underline, the hover and the error lens.
enum EngineV3PackageSite {
    /// The span of the first command that loads `package` (a project path
    /// such as `mystyle.sty`), in `texts` (path → text; package
    /// files themselves only when nothing else loads it, as a package that
    /// another package requires). `near`: TeX's input stack for the
    /// problem (innermost first: file and line); the first level outside
    /// the package names the loading line, which is preferred.
    nonisolated static func site(of package: String, in texts: [String: String],
                                 near frames: [(file: String, line: Int)] = []) -> EngineV3DiagPresent.Site? {
        let ext = (package as NSString).pathExtension.lowercased()
        let name = ((package as NSString).lastPathComponent as NSString).deletingPathExtension
        guard !name.isEmpty else { return nil }
        let commands = ext == "cls" ? ["documentclass", "LoadClass", "LoadClassWithOptions"] : ["usepackage", "RequirePackage", "RequirePackageWithOptions"]
        // TeX's own stack first: the level that read the loading command.
        if let i = frames.firstIndex(where: { $0.file == package }) {
            for f in frames[(i + 1)...] where f.file != package {
                guard let text = texts[f.file] else { continue }
                if let s = scan(text, path: f.file, name: name, commands: commands, onlyLine: f.line) { return s }
                break
            }
        }
        let ordered = texts.keys.sorted { a, b in
            let pa = ProjectManifest.isPackagePath(a), pb = ProjectManifest.isPackagePath(b)
            return pa != pb ? !pa : a < b
        }
        for path in ordered where path != package {
            if let s = scan(texts[path]!, path: path, name: name, commands: commands, onlyLine: nil) { return s }
        }
        return nil
    }

    /// The first `\command[opts]{a,name,b}` in `text` (on line `onlyLine`
    /// when given) whose list holds `name`: the command's bytes, `\` to `}`
    /// (as the editor marks it). Comments skipped.
    nonisolated static func scan(_ text: String, path: String, name: String, commands: [String], onlyLine: Int?) -> EngineV3DiagPresent.Site? {
        let bytes = Array(text.utf8)
        var lineNo = 1, i = 0
        while i < bytes.count {
            var end = i
            while end < bytes.count, bytes[end] != 0x0A { end += 1 }
            if onlyLine == nil || onlyLine == lineNo, let r = find(in: bytes, from: i, to: end, name: name, commands: commands) {
                return .init(path: path, start: r.lowerBound, end: r.upperBound, line: lineNo)
            }
            if let only = onlyLine, lineNo >= only { return nil }
            lineNo += 1
            i = end + 1
        }
        return nil
    }

    /// In `bytes[from..<to]` (one line).
    private nonisolated static func find(in b: [UInt8], from: Int, to: Int, name: String, commands: [String]) -> Range<Int>? {
        let want = Array(name.utf8)
        var i = from
        while i < to {
            if b[i] == UInt8(ascii: "%"), i == from || b[i - 1] != UInt8(ascii: "\\") { return nil } // the rest is a comment
            guard b[i] == UInt8(ascii: "\\") else { i += 1; continue }
            var j = i + 1
            while j < to, (b[j] >= 0x41 && b[j] <= 0x5A) || (b[j] >= 0x61 && b[j] <= 0x7A) { j += 1 }
            let cs = String(decoding: b[(i + 1) ..< j], as: UTF8.self)
            let commandStart = i
            i = max(j, i + 1)
            guard commands.contains(cs) else { continue }
            // [options], then {list}
            while j < to, b[j] == 0x20 || b[j] == 0x09 { j += 1 }
            if j < to, b[j] == UInt8(ascii: "[") {
                while j < to, b[j] != UInt8(ascii: "]") { j += 1 }
                j += 1
                while j < to, b[j] == 0x20 || b[j] == 0x09 { j += 1 }
            }
            guard j < to, b[j] == UInt8(ascii: "{") else { continue }
            var k = j + 1
            while k < to, b[k] != UInt8(ascii: "}") {
                while k < to, b[k] == 0x20 || b[k] == 0x09 || b[k] == UInt8(ascii: ",") { k += 1 }
                let s = k
                while k < to, b[k] != UInt8(ascii: ","), b[k] != UInt8(ascii: "}") { k += 1 }
                var e = k
                while e > s, b[e - 1] == 0x20 || b[e - 1] == 0x09 { e -= 1 }
                if Array(b[s ..< e]) == want {
                    while k < to, b[k] != UInt8(ascii: "}") { k += 1 }
                    return commandStart ..< min(k + 1, to)
                }
            }
        }
        return nil
    }
}
