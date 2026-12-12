import Foundation

/// Which engine the new preview runs for a document (docs/design/modes/PROPOSAL.md
/// §4.1, owner Q10: one host program per mode). Classic is pdfLaTeX-compatible
/// (`flashtex-host`, the `pdflatex` format); Unicode is XeLaTeX-compatible
/// (`flashtex-host-unicode`, crates/flashtex-xetex, the `xelatex` format, or
/// plain XeTeX's `xetex` for `% !TEX program = xetex`).
///
/// Resolution, highest first: `FLASHTEX_MODE`; the manifest's `[project] mode`
/// (as the project-files helper reports it: the app never reads TOML); a
/// `% !TEX program = xelatex` (or `TS-program`) line among the main file's
/// leading comments, the TeXShop/TeXstudio/VS Code convention; Classic. The
/// opt-in FlashTeX mode (PROPOSAL.md §10) does not exist yet: it typesets as
/// Classic, and the warning says so. So does a program FlashTeX does not have
/// (LuaLaTeX). The status-bar item, detection and the manifest writes are
/// MODES-UX's (M5).
enum EngineV3Mode: String, Equatable, Sendable {
    case classic, unicode

    /// The format a compile asks for by default.
    var format: String { self == .unicode ? "xelatex" : "pdflatex" }

    /// The host program's file name.
    var hostName: String { self == .unicode ? "flashtex-host-unicode" : "flashtex-host" }

    /// What the window says while the host prepares its format.
    var formatName: String { self == .unicode ? "XeLaTeX" : "pdfLaTeX" }

    /// What a `% !TEX program` line says.
    enum Program: Equatable, Sendable {
        /// A program FlashTeX has: its mode and format.
        case known(EngineV3Mode, format: String)
        /// One it does not have (`lualatex`, anything else), as written.
        case unsupported(String)
    }

    /// `% !TEX program = NAME` (or `TS-program`; `!TeX`, `! TeX`, either
    /// case) among the leading comment lines of `text`, after a byte-order
    /// mark: the program it names, if a line names one.
    static func magicComment(_ text: String) -> Program? {
        // Only the head (its first 4,096 characters, 20 lines), read a line
        // at a time up to the first that is not a comment: this runs on
        // every compile and every redraw of the mode's status item, and
        // cutting the whole head into lines first was most of that.
        let limit = 4096, maxLines = 20
        var i = text.startIndex, count = 0
        if i < text.endIndex, text[i] == "\u{feff}" { i = text.index(after: i); count = 1 }
        for _ in 0 ..< maxLines {
            let start = i
            while i < text.endIndex, count < limit, !text[i].isNewline { i = text.index(after: i); count += 1 }
            let l = text[start ..< i].drop(while: { $0 == " " || $0 == "\t" })
            if !l.isEmpty {
                guard l.hasPrefix("%") else { return nil }
                let body = l.drop(while: { $0 == "%" }).drop(while: { $0 == " " || $0 == "\t" }).lowercased()
                if body.hasPrefix("!") {
                    let afterBang = body.dropFirst().drop(while: { $0 == " " || $0 == "\t" })
                    if afterBang.hasPrefix("tex"), let eq = afterBang.firstIndex(of: "=") {
                        let key = afterBang[afterBang.index(afterBang.startIndex, offsetBy: 3) ..< eq].trimmingCharacters(in: .whitespaces)
                        if key == "program" || key == "ts-program" {
                            let value = afterBang[afterBang.index(after: eq)...].trimmingCharacters(in: .whitespacesAndNewlines)
                            switch value {
                            case "xelatex": return .known(.unicode, format: "xelatex")
                            case "xetex": return .known(.unicode, format: "xetex")
                            case "pdflatex", "latex": return .known(.classic, format: "pdflatex")
                            default: return .unsupported(value)
                            }
                        }
                    }
                }
            }
            // past the newline, unless the head ends here
            guard i < text.endIndex, count < limit else { return nil }
            i = text.index(after: i); count += 1
        }
        return nil
    }

    /// `Resolution.source` of a mode nothing set, chosen because the
    /// document needs Unicode fonts or the project sets `[fonts]`
    /// (`ShellModel.unicodeRouting`, UnicodeFonts.swift): in memory only,
    /// never written to flashtex.toml.
    static let detectedSource = "detected"

    /// A document's mode: the mode, its format, what chose it, and a
    /// warning when what was asked for could not be followed.
    struct Resolution: Equatable, Sendable {
        var mode: EngineV3Mode
        var format: String
        var source: String
        var warning: String?
    }

    /// `manifestWarning`: the helper's warning about `[project] mode`, when
    /// the manifest has a value this version does not know (`manifest` is
    /// then nil).
    static func resolve(environment: String?, manifest: String?, manifestWarning: String? = nil, mainText: String?) -> Resolution {
        func of(_ m: EngineV3Mode, _ source: String, _ warning: String? = nil) -> Resolution {
            Resolution(mode: m, format: m.format, source: source, warning: warning)
        }
        if let e = environment, !e.isEmpty {
            if let m = EngineV3Mode(rawValue: e) { return of(m, "FLASHTEX_MODE") }
            return of(.classic, "FLASHTEX_MODE", "FLASHTEX_MODE=\(e) is not a mode this version has; using Classic (pdfTeX)")
        }
        if let m = manifest {
            if let mode = EngineV3Mode(rawValue: m) { return of(mode, "flashtex.toml") }
            // the manifest meant to choose: its choice is not overruled by
            // a `% !TEX` line
            return of(.classic, "flashtex.toml", "flashtex.toml: mode = \"\(m)\" is not available in this version; using Classic (pdfTeX)")
        }
        if let w = manifestWarning {
            return of(.classic, "flashtex.toml", "flashtex.toml: \(w); using Classic (pdfTeX)")
        }
        switch mainText.flatMap(magicComment) {
        case .known(let m, let format)?:
            var r = of(m, "% !TEX program")
            r.format = format
            return r
        case .unsupported(let p)?:
            return of(.classic, "default", p.hasPrefix("lua")
                ? "`% !TEX program = \(p)`: LuaTeX isn't supported; using Classic (pdfTeX). For OpenType fonts use Unicode mode (`% !TEX program = xelatex`)."
                : "`% !TEX program = \(p)` is not a program FlashTeX has; using Classic (pdfTeX).")
        case nil:
            return of(.classic, "default")
        }
    }
}
