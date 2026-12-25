//! Whether a document whose mode nothing sets needs Unicode mode: its
//! preamble loads fontspec, unicode-math, xeCJK and the like, which stop
//! under pdfTeX with an error of their own.
//!
//! The rules are the Mac app's (`UnicodeFonts.scan` in
//! apps/mac/Sources/FlashTeXMac/UnicodeFonts.swift, with the same tests), so
//! that the two choose alike: the main file up to `\begin{document}` is read,
//! and the project's own `.cls`, `.sty` and `\input` files it loads there.
//! Only uses count. A name that is tested or defined is not one
//! (`\ifdefined\setmainfont`, `\providecommand\setmainfont[1]{}`), and a
//! branch that runs only under XeTeX or LuaTeX, or once such a package is
//! loaded, is not read. A conditional that is not known has both read.

use std::collections::BTreeSet;
use std::path::Path;

const PACKAGES: &[&str] = &[
    "fontspec",
    "unicode-math",
    "polyglossia",
    "xeCJK",
    "xecjk",
    "xltxtra",
    "xunicode",
    "mathspec",
    "luatexja",
    "luatexja-fontspec",
    "luaotfload",
    "fontsetup",
    "xepersian",
    "bidi",
    "ucharclasses",
    "realscripts",
    "xgreek",
    "fontwrap",
];

/// Commands of those packages, and iftex's checks.
const COMMANDS: &[&str] = &[
    "setmainfont",
    "setsansfont",
    "setmonofont",
    "setmathfont",
    "setromanfont",
    "setmathrm",
    "setboldmathrm",
    "newfontfamily",
    "newfontface",
    "renewfontfamily",
    "setfontfamily",
    "defaultfontfeatures",
    "fontspec",
    "addfontfeatures",
    "addfontfeature",
    "setCJKmainfont",
    "setCJKsansfont",
    "setCJKmonofont",
    "setmainlanguage",
    "setotherlanguage",
    "setdefaultlanguage",
    "RequireXeTeX",
    "RequireLuaTeX",
    "RequireLuaHBTeX",
    "RequireTUTeX",
];

/// With `COMMANDS`, the names that are defined only under those engines.
const ENGINE_NAMES: &[&str] = &[
    "XeTeXversion",
    "XeTeXrevision",
    "directlua",
    "luatexversion",
    "Umathcode",
];

/// Conditionals that are true only under them, and those that are false.
const TRUE_THERE: &[&str] = &[
    "ifxetex",
    "ifluatex",
    "ifXeTeX",
    "ifLuaTeX",
    "iftutex",
    "ifTUTeX",
    "ifluahbtex",
    "ifLuaHBTeX",
];
const FALSE_THERE: &[&str] = &["ifpdftex", "ifPDFTeX"];

/// `\if…` commands with arguments in braces and no `\fi` (etoolbox,
/// ifthen, babel, biblatex).
const COMMAND_IFS: &str = " ifdef ifundef ifcsdef ifcsundef ifdefmacro ifcsmacro \
ifdefparam ifcsparam ifdefprefix ifcsprefix ifdefprotected ifcsprotected \
ifdefltxprotect ifcsltxprotect ifdefempty ifcsempty ifdefvoid ifcsvoid \
ifdefequal ifcsequal ifdefstring ifcsstring ifdefstrequal ifcsstrequal \
ifdefcounter ifcscounter ifltxcounter ifdeflength ifcslength ifdefdimen \
ifcsdimen ifbool ifboolexpr ifboolexpe iftoggle ifnumcomp ifnumequal \
ifnumgreater ifnumless ifnumodd ifdimcomp ifdimequal ifdimgreater ifdimless \
ifstrequal ifstrempty ifblank ifrmnum ifinlist ifinlistcs ifthenelse \
iflanguage ifentrytype ifcategory ifkeyword ";

/// Commands that define the name after them.
const DEFINERS: &[&str] = &[
    "def",
    "gdef",
    "edef",
    "xdef",
    "newcommand",
    "renewcommand",
    "providecommand",
    "DeclareRobustCommand",
    "newrobustcmd",
    "renewrobustcmd",
    "providerobustcmd",
    "NewDocumentCommand",
    "RenewDocumentCommand",
    "ProvideDocumentCommand",
    "DeclareDocumentCommand",
    "NewCommandCopy",
    "RenewCommandCopy",
    "newif",
    "DeclareTextCommand",
    "ProvideTextCommand",
];

/// The errors those packages stop pdfTeX with (`reportSignatures` in the app).
const ERRORS: &[&str] = &[
    // fontspec, so also polyglossia, mathspec, …
    "package requires either XeTeX or",
    "Package unicode-math Error: Cannot be run with pdf",
    // xeCJK
    "requires XeTeX to function",
    // iftex's `\RequireXeTeX`
    "is required to compile this document",
    "Use XeLaTeX or LuaLaTeX instead",
];

/// Whether one of these errors says that the document needs Unicode mode:
/// `of` sees no package that a class of TeX Live's loads.
pub fn told<'a>(mut errors: impl Iterator<Item = &'a str>) -> bool {
    errors.any(|e| ERRORS.iter().any(|s| e.contains(s)))
}

/// How deep files that load files are followed.
const MOST_DEPTH: usize = 6;
/// How deep groups in groups are.
const MOST_INSIDE: usize = 100;

/// What asks for Unicode mode, and where: `fontspec in main.tex`.
pub fn of(root: &Path, main: &str) -> Option<String> {
    scan(main, &|name| {
        std::fs::read(root.join(name))
            .ok()
            .map(|b| String::from_utf8_lossy(&b).into_owned())
    })
}

/// `read` gives the text of a file of the project, by its name as TeX finds
/// it from the main file's folder; none for one that is not the project's
/// (a class or package of TeX Live's is not the document's choice).
fn scan(main: &str, read: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let text = read(main)?;
    let mut s = Scanner {
        read,
        visited: BTreeSet::from([main.to_string()]),
        inside: 0,
    };
    s.scan(&tokens(&text, true), main, 0)
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    /// `\usepackage`, without the backslash; `@` is a letter.
    Word(String),
    /// What is in `{…}`, without comments; also the name after `\input `.
    Group(String),
    /// `[`, `]`, `=` or `"`.
    Other(u8),
}

/// The text as the scan reads it; with `preamble`, up to `\begin{document}`.
fn tokens(text: &str, preamble: bool) -> Vec<Token> {
    let s = text.strip_prefix('\u{feff}').unwrap_or(text).as_bytes();
    let letter = |i: usize| {
        s.get(i)
            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'@')
    };
    let space = |b: u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r');
    let string = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let line_end = |i: usize| {
        s[i..]
            .iter()
            .position(|b| *b == b'\n')
            .map_or(s.len(), |n| i + n)
    };
    let mut out: Vec<Token> = Vec::new();
    let mut i = 0;
    while i < s.len() {
        match s[i] {
            b'%' => i = line_end(i),
            b'\\' if letter(i + 1) => {
                let start = i + 1;
                i = start;
                while letter(i) {
                    i += 1;
                }
                out.push(Token::Word(string(&s[start..i])));
                if &s[start..i] == b"input" {
                    let from = i + s[i..].iter().take_while(|b| space(**b)).count();
                    let ends = |b: &u8| space(*b) || matches!(b, b'\\' | b'%' | b'}');
                    let to = from + s[from..].iter().position(ends).unwrap_or(s.len() - from);
                    if to > from && s[from] != b'{' {
                        out.push(Token::Group(string(&s[from..to])));
                        i = to;
                    }
                }
            }
            b'\\' => i += 2,
            b'{' => {
                let (mut depth, mut inside) = (0, Vec::new());
                i += 1;
                while i < s.len() {
                    match s[i] {
                        b'\\' if i + 1 < s.len() => {
                            inside.extend(&s[i..i + 2]);
                            i += 2;
                            continue;
                        }
                        b'%' => {
                            i = line_end(i);
                            continue;
                        }
                        b'{' => depth += 1,
                        b'}' if depth == 0 => {
                            i += 1;
                            break;
                        }
                        b'}' => depth -= 1,
                        _ => {}
                    }
                    inside.push(s[i]);
                    i += 1;
                }
                if preamble
                    && inside == b"document"
                    && out.last() == Some(&Token::Word("begin".into()))
                {
                    out.pop();
                    return out;
                }
                out.push(Token::Group(string(&inside)));
            }
            b @ (b'[' | b']' | b'=' | b'"') => {
                out.push(Token::Other(b));
                i += 1;
            }
            _ => i += 1,
        }
    }
    out
}

/// A conditional that is open: which of its branches is not read.
#[derive(Default)]
struct Open {
    skip_true: bool,
    skip_false: bool,
    in_else: bool,
}

struct Scanner<'a> {
    read: &'a dyn Fn(&str) -> Option<String>,
    visited: BTreeSet<String>,
    /// How deep in groups it is.
    inside: usize,
}

/// The tokens from here on.
struct Rest<'t>(&'t [Token], usize);

impl<'t> Rest<'t> {
    fn next(&mut self) -> Option<&'t Token> {
        let t = self.0.get(self.1);
        self.1 += 1;
        t
    }

    fn word(&mut self) -> Option<&'t str> {
        match self.0.get(self.1) {
            Some(Token::Word(w)) => {
                self.1 += 1;
                Some(w)
            }
            _ => None,
        }
    }

    fn group(&mut self) -> Option<&'t str> {
        match self.0.get(self.1) {
            Some(Token::Group(g)) => {
                self.1 += 1;
                Some(g)
            }
            _ => None,
        }
    }

    fn at_group(&self) -> bool {
        matches!(self.0.get(self.1), Some(Token::Group(_)))
    }

    fn other(&mut self, b: u8) -> bool {
        let is = self.0.get(self.1) == Some(&Token::Other(b));
        self.1 += usize::from(is);
        is
    }

    /// The name `\x` or `{\x}` or `{x}`.
    fn name(&mut self) -> Option<&'t str> {
        if let Some(w) = self.word() {
            return Some(w);
        }
        let g = self.group()?.trim();
        Some(g.strip_prefix('\\').unwrap_or(g))
    }

    /// The group after `[…]`s; stays where it is when there is none.
    fn argument(&mut self) -> Option<&'t str> {
        let from = self.1;
        while self.0.get(self.1) == Some(&Token::Other(b'[')) {
            let mut depth = 0;
            while let Some(t) = self.next() {
                match t {
                    Token::Other(b'[') => depth += 1,
                    Token::Other(b']') => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    break;
                }
            }
        }
        let found = self.group();
        if found.is_none() {
            self.1 = from;
        }
        found
    }
}

fn engine_name(n: &str) -> bool {
    ENGINE_NAMES.contains(&n) || COMMANDS.contains(&n)
}

impl Scanner<'_> {
    fn scan(&mut self, tokens: &[Token], file: &str, depth: usize) -> Option<String> {
        let mut open: Vec<Open> = Vec::new();
        let mut t = Rest(tokens, 0);
        let found = |what: &str| Some(format!("{what} in {file}"));
        while let Some(next) = t.next() {
            let skipping =
                (open.iter()).any(|c| if c.in_else { c.skip_false } else { c.skip_true });
            let w = match next {
                Token::Word(w) => w.as_str(),
                // A group no command here took (`\AtBeginDocument{…}`, a
                // macro's body): its commands may run.
                Token::Group(g) if !skipping => match self.group(g, file, depth) {
                    None => continue,
                    need => return need,
                },
                _ => continue,
            };
            // Definitions, also in a branch that is not read: the name is no
            // use, and no conditional.
            if matches!(w, "let" | "futurelet") {
                t.next();
                t.other(b'=');
                t.next();
                continue;
            }
            if DEFINERS.contains(&w) {
                t.name();
                continue;
            }
            match w {
                "else" | "or" => {
                    if let Some(c) = open.last_mut() {
                        c.in_else = true;
                    }
                    continue;
                }
                "fi" => {
                    open.pop();
                    continue;
                }
                _ => {}
            }
            let command_if = COMMAND_IFS.contains(&format!(" {w} "));
            if w.starts_with("if") && !command_if && !t.at_group() {
                open.push(conditional(w, &mut t));
                continue;
            }
            if skipping {
                continue;
            }
            if w.starts_with("if") {
                // etoolbox's `\ifdef{\setmainfont}{T}{F}`
                let Some(n) = t.name() else { continue };
                let there = engine_name(n);
                let skip_true =
                    there && matches!(w, "ifdef" | "ifcsdef" | "ifdefmacro" | "ifcsmacro");
                let skip_false = there && matches!(w, "ifundef" | "ifcsundef");
                if let Some(need) = self.branches(&mut t, [!skip_true, !skip_false], file, depth) {
                    return Some(need);
                }
                continue;
            }
            match w {
                "@ifpackageloaded" | "IfPackageLoadedTF" | "IfPackageLoadedT"
                | "IfPackageLoadedF" | "@ifclassloaded" | "@ifundefined" => {
                    let Some(n) = t.group().map(str::trim) else {
                        continue;
                    };
                    let need = match w {
                        "@ifundefined" => {
                            self.branches(&mut t, [true, !engine_name(n)], file, depth)
                        }
                        // (only the one branch)
                        "IfPackageLoadedF" => t.group().and_then(|g| self.group(g, file, depth)),
                        "IfPackageLoadedT" => (t.group())
                            .filter(|_| !PACKAGES.contains(&n))
                            .and_then(|g| self.group(g, file, depth)),
                        _ => self.branches(&mut t, [!PACKAGES.contains(&n), true], file, depth),
                    };
                    if need.is_some() {
                        return need;
                    }
                }
                "usepackage" | "RequirePackage" | "RequirePackageWithOptions" => {
                    for p in t.argument().unwrap_or("").split(',').map(str::trim) {
                        if PACKAGES.contains(&p) {
                            return found(p);
                        }
                        if !p.is_empty() {
                            if let Some(need) = self.follow(&[format!("{p}.sty")], depth) {
                                return Some(need);
                            }
                        }
                    }
                }
                "documentclass" | "LoadClass" | "LoadClassWithOptions" => {
                    let class = t.argument().unwrap_or("").trim();
                    if !class.is_empty() {
                        if let Some(need) = self.follow(&[format!("{class}.cls")], depth) {
                            return Some(need);
                        }
                    }
                }
                "input" | "include" | "InputIfFileExists" | "subfile" | "import" | "subimport" => {
                    let Some(mut f) = t.group().map(|g| g.trim().to_string()) else {
                        continue;
                    };
                    if w.ends_with("import") {
                        if let Some(g) = t.group() {
                            f = format!("{}/{}", f.trim_end_matches('/'), g.trim());
                        }
                    }
                    if f.is_empty() {
                        continue;
                    }
                    let names = match Path::new(&f).extension() {
                        None => vec![format!("{f}.tex"), f],
                        Some(_) => vec![f],
                    };
                    if let Some(need) = self.follow(&names, depth) {
                        return Some(need);
                    }
                }
                // XeTeX's `\font\x="Name"` and `\font\x=[file.otf]`
                "font" => {
                    let from = t.1;
                    if t.word().is_some() {
                        t.other(b'=');
                        if t.other(b'"') || t.other(b'[') {
                            return found("\\font with a system font");
                        }
                    }
                    t.1 = from;
                }
                _ if COMMANDS.contains(&w) => return found(&format!("\\{w}")),
                _ => {}
            }
        }
        None
    }

    /// Code that may run.
    fn group(&mut self, g: &str, file: &str, depth: usize) -> Option<String> {
        if self.inside >= MOST_INSIDE {
            return None;
        }
        self.inside += 1;
        let need = self.scan(&tokens(g, false), file, depth);
        self.inside -= 1;
        need
    }

    /// `{T}{F}`, each read or not.
    fn branches(
        &mut self,
        t: &mut Rest<'_>,
        read: [bool; 2],
        file: &str,
        depth: usize,
    ) -> Option<String> {
        for read in read {
            let g = t.group()?;
            if read {
                if let Some(need) = self.group(g, file, depth) {
                    return Some(need);
                }
            }
        }
        None
    }

    /// The first of these files that the project has, read once.
    fn follow(&mut self, names: &[String], depth: usize) -> Option<String> {
        if depth >= MOST_DEPTH {
            return None;
        }
        for name in names {
            if self.visited.contains(name) {
                continue;
            }
            let Some(text) = (self.read)(name) else {
                continue;
            };
            self.visited.insert(name.clone());
            // (a class or a package is all preamble)
            let whole = name.ends_with(".sty") || name.ends_with(".cls");
            return self.scan(&tokens(&text, !whole), name, depth + 1);
        }
        None
    }
}

/// `\ifw …`, up to where its true branch starts.
fn conditional(w: &str, t: &mut Rest<'_>) -> Open {
    let mut c = Open::default();
    match w {
        "iffalse" => c.skip_true = true,
        "iftrue" => c.skip_false = true,
        "ifdefined" => c.skip_true = t.word().is_some_and(engine_name),
        "ifx" => {
            let a = t.word();
            let b = t.word();
            c.skip_false = a.is_some_and(engine_name)
                && matches!(b, Some("undefined" | "relax" | "@undefined"));
        }
        "ifcsname" => {
            while t
                .next()
                .is_some_and(|n| *n != Token::Word("endcsname".into()))
            {}
        }
        _ => {
            c.skip_true = TRUE_THERE.contains(&w);
            c.skip_false = FALSE_THERE.contains(&w);
        }
    }
    c
}

/// The app's tests (apps/mac/Tests/FlashTeXMacTests/UnicodeFontsTests.swift).
#[cfg(test)]
mod tests {
    use super::*;

    fn with(text: &str, files: &[(&str, &str)]) -> Option<String> {
        scan("main.tex", &|name| {
            if name == "main.tex" {
                return Some(text.to_string());
            }
            let f = files.iter().find(|f| f.0 == name)?;
            Some(f.1.to_string())
        })
    }

    fn doc(preamble: &str) -> String {
        format!("\\documentclass{{article}}\n{preamble}\n\\begin{{document}}\nHello.\n\\end{{document}}\n")
    }

    /// Each preamble and what is found in it.
    fn found(all: &[(&str, &str)]) {
        for (preamble, what) in all {
            assert_eq!(
                with(&doc(preamble), &[]),
                Some(format!("{what} in main.tex")),
                "{preamble}"
            );
        }
    }

    fn none(all: &[&str]) {
        for preamble in all {
            assert_eq!(with(&doc(preamble), &[]), None, "{preamble}");
        }
    }

    #[test]
    fn packages_and_commands() {
        found(&[
            ("\\usepackage{fontspec}", "fontspec"),
            ("\\usepackage[math-style=ISO]{unicode-math}", "unicode-math"),
            ("\\usepackage{amsmath, polyglossia,graphicx}", "polyglossia"),
            ("\\usepackage[\n  options\n]{\n  xeCJK\n}", "xeCJK"),
            ("\\RequirePackage{fontspec}", "fontspec"),
            ("100\\% \\usepackage{fontspec}", "fontspec"),
            ("\\setmainfont{TeX Gyre Pagella}", "\\setmainfont"),
            ("\\newfontfamily\\headingfont{Inter}", "\\newfontfamily"),
            ("\\usepackage{iftex}\n\\RequireXeTeX", "\\RequireXeTeX"),
            (
                "\\font\\x=\"Hoefler Text\" at 12pt",
                "\\font with a system font",
            ),
            ("\\font\\x=[fonts/Foo.otf]", "\\font with a system font"),
            ("\\AtBeginDocument{\\setmainfont{Inter}}", "\\setmainfont"),
        ]);
        none(&[
            "\\usepackage[T1]{fontenc}\n\\usepackage{lmodern,amsmath}",
            "\\font\\x=cmr10 at 12pt",
            "% \\usepackage{fontspec}\n\\usepackage{amsmath} % fontspec later",
            "\\verb|\\%|\\usepackage{amsmath}",
            "\\begin{document}\\usepackage{fontspec}",
        ]);
        assert_eq!(with(&(doc("") + "\\usepackage{fontspec}"), &[]), None);
        assert!(with(
            &("\u{feff}".to_string() + &doc("\\usepackage{fontspec}")),
            &[]
        )
        .is_some());
    }

    #[test]
    fn only_the_branches_that_pdftex_runs() {
        none(&[
            "\\usepackage{iftex}\n\\ifxetex\n  \\usepackage{fontspec}\n\\else\n  \\usepackage[T1]{fontenc}\n\\fi",
            "\\iftutex\\usepackage{fontspec}\\setmainfont{Inter}\\else\\usepackage{lmodern}\\fi",
            "\\ifPDFTeX\\usepackage[T1]{fontenc}\\else\\usepackage{fontspec}\\fi",
            "\\ifdefined\\XeTeXversion\\usepackage{fontspec}\\fi",
            "\\ifx\\XeTeXversion\\undefined\\usepackage{lmodern}\\else\\usepackage{fontspec}\\fi",
        ]);
        found(&[
            ("\\ifpdftex\\usepackage{fontspec}\\fi", "fontspec"),
            ("\\ifxetex\\else\\usepackage{fontspec}\\fi", "fontspec"),
            (
                "\\ifxetex\\ifnum1=1 \\fi\\fi\\usepackage{fontspec}",
                "fontspec",
            ),
            (
                "\\newif\\ifxetexdoc\n\\iftoggle{x}{a}{b}\n\\usepackage{fontspec}",
                "fontspec",
            ),
        ]);
    }

    #[test]
    fn tests_and_definitions_are_no_uses() {
        none(&[
            "\\ifdefined\\setmainfont\\setmainfont{Inter}\\fi",
            "\\ifx\\fontspec\\undefined\\usepackage{lmodern}\\else\\fontspec{Inter}\\fi",
            "\\providecommand\\setmainfont[1]{}",
            "\\newcommand{\\setmainfont}[1]{}\n\\renewcommand*{\\fontspec}[1]{}",
            "\\DeclareRobustCommand\\setmathfont[2][]{}\\let\\setsansfont\\relax",
            "\\@ifpackageloaded{fontspec}{\\setmainfont{Inter}}{}",
            "\\IfPackageLoadedTF{unicode-math}{\\setmathfont{Libertinus Math}}{\\usepackage{amsmath}}",
            "\\IfPackageLoadedT{fontspec}{\\setmainfont{Inter}}",
            "\\@ifundefined{setmainfont}{\\usepackage{lmodern}}{\\setmainfont{Inter}}",
            "\\ifdef{\\setmainfont}{\\setmainfont{Inter}}{}",
            "\\ifundef\\fontspec{}{\\fontspec{Inter}}",
            "\\iffalse\n\\usepackage{fontspec}\n\\fi",
            "\\iftrue\\usepackage{lmodern}\\else\\usepackage{fontspec}\\fi",
        ]);
        found(&[
            (
                "\\@ifpackageloaded{fontspec}{}{\\setmainfont{Inter}}",
                "\\setmainfont",
            ),
            ("\\iffalse\\else\\usepackage{fontspec}\\fi", "fontspec"),
            ("\\newcommand\\fonts{\\setmainfont{Inter}}", "\\setmainfont"),
        ]);
    }

    #[test]
    fn conditionals_that_are_not_known_hide_nothing() {
        found(&[
            (
                "\\let\\ifmine\\iftrue\n\\ifxetex\\ifdef\\x{a}{b}\\usepackage{fontspec}\\fi\n\\usepackage{unicode-math}",
                "unicode-math",
            ),
            (
                "\\ifxetex\\if@twoside A\\fi\\fi\n\\usepackage{fontspec}",
                "fontspec",
            ),
            ("\\if@twoside\\usepackage{fontspec}\\fi", "fontspec"),
            ("\\fi\\fi\\usepackage{fontspec}", "fontspec"),
            (
                "\\ifxetex\\let\\ifxe\\iftrue\\newif\\ifmine\\def\\iflocal{}\\fi\n\\usepackage{fontspec}",
                "fontspec",
            ),
            ("\\iffalse\\let\\ifa=\\iftrue\\fi\\setmainfont{X}", "\\setmainfont"),
        ]);
    }

    #[test]
    fn a_heap_of_braces_ends() {
        let deep = "{".repeat(20_000) + "\\setmainfont{X}" + &"}".repeat(20_000);
        assert_eq!(with(&doc(&deep), &[]), None);
    }

    #[test]
    fn the_projects_own_files_count() {
        let files = [
            (
                "mythesis.cls",
                "\\LoadClass{report}\n\\RequirePackage{fontspec}",
            ),
            (
                "style.sty",
                "\\RequirePackage{amsmath}\n\\setmainfont{Inter}",
            ),
            ("pre.tex", "\\usepackage{unicode-math}"),
            ("a/b.tex", "\\usepackage{bidi}"),
            ("loop.sty", "\\RequirePackage{loop}"),
        ];
        let f = |text: &str| with(text, &files).unwrap_or_default();
        assert_eq!(
            f("\\documentclass{mythesis}\n\\begin{document}\n\\end{document}"),
            "fontspec in mythesis.cls"
        );
        assert_eq!(
            f(&doc("\\usepackage{amsmath,style}")),
            "\\setmainfont in style.sty"
        );
        for input in ["\\input{pre}", "\\input pre\n", "\\input{pre.tex}"] {
            assert_eq!(f(&doc(input)), "unicode-math in pre.tex", "{input}");
        }
        assert_eq!(f(&doc("\\import{a/}{b}")), "bidi in a/b.tex");
        assert_eq!(f(&doc("\\usepackage{loop}")), "");
        assert_eq!(with(&doc("\\usepackage{style}"), &[]), None);
    }
}
