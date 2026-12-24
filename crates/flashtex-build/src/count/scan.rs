//! The words of a LaTeX source, by what they are part of, read from the
//! source alone: nothing is typeset.
//!
//! What prints as prose counts: text, tables, headings, captions, footnotes. What
//! does not is passed over: the preamble, comments, formulas (counted as
//! such), listings, drawings, the bibliography, and the arguments of
//! commands that set something (`\label`, `\vspace`, `\begin{tabular}{lcc}`).
//! A command that is not known here is taken to print its arguments, but not
//! its options.
//!
//! A word is letters and digits up to a space or a mark; `don't`,
//! `well-known`, `e.g.`, `3.14`, `G\"odel` and `Erd{\H o}s` are one each. Of
//! Chinese, Japanese and Korean every character is one, as texcount has it.

use crate::pack::strip::{braced, end_of, find_all, line_end, literal, Rules};

/// How deep files may be in files, and how many there may be.
const DEEPEST: usize = 16;
const MOST: usize = 2000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub text: usize,
    /// In the cells of tables.
    pub tables: usize,
    pub headings: usize,
    pub captions: usize,
    pub footnotes: usize,
    /// Formulas in the text, and those on lines of their own.
    pub formulas: usize,
    pub displayed: usize,
}

impl Counts {
    pub fn words(&self) -> usize {
        self.text + self.tables + self.headings + self.captions + self.footnotes
    }

    pub fn add(&mut self, o: &Counts) {
        self.text += o.text;
        self.tables += o.tables;
        self.headings += o.headings;
        self.captions += o.captions;
        self.footnotes += o.footnotes;
        self.formulas += o.formulas;
        self.displayed += o.displayed;
    }
}

/// From a heading to the next one of any level.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    /// `\part` is 0, `\subparagraph` 6.
    pub level: usize,
    pub title: String,
    /// Which of the files, and the byte its command starts at.
    pub file: usize,
    pub at: usize,
    pub line: usize,
    pub counts: Counts,
    pub appendix: bool,
}

/// A file that is read where another says so.
pub struct Asked<'a> {
    /// The file that asks, by its name.
    pub by: &'a str,
    /// `\import{here/}{file}`; `\subimport`'s is from the asking file's.
    pub folder: Option<&'a str>,
    pub from_asker: bool,
    pub name: &'a str,
}

/// Finds a file: its name, and its text.
pub type Reader<'a> = dyn FnMut(&Asked) -> Option<(String, Vec<u8>)> + 'a;

#[derive(Debug, Default)]
pub struct Found {
    pub total: Counts,
    /// Of `total`'s words, those of the abstract, and of what is after
    /// `\appendix`.
    pub abstract_: Counts,
    pub appendix: Counts,
    pub sections: Vec<Section>,
    pub files: Vec<String>,
    /// Files that were asked for and are not there: who asks (one of
    /// `files`), the line, and the name.
    pub missing: Vec<(usize, usize, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Text,
    Heading,
    Caption,
    Footnote,
}

/// A group that is open.
struct Group {
    before: Part,
    /// Arguments after it that do not print.
    skip: usize,
}

struct Scan<'a, 'r> {
    found: Found,
    rules: Rules,
    read: Option<&'a mut Reader<'r>>,
    part: Part,
    groups: Vec<Group>,
    /// The last character was in a word, and a mark that may be in one
    /// came after it.
    word: bool,
    mark: Option<char>,
    last: char,
    in_abstract: bool,
    /// How many tables are open.
    in_tables: usize,
    after_appendix: bool,
    inside: Vec<String>,
    /// `\end{document}`
    over: bool,
}

/// Counts `src`, the file `name`, and the files it reads.
pub fn count(name: &str, src: &[u8], rules: Rules, read: Option<&mut Reader>) -> Found {
    let mut s = Scan {
        found: Found::default(),
        rules,
        read,
        part: Part::Text,
        groups: Vec::new(),
        word: false,
        mark: None,
        last: ' ',
        in_abstract: false,
        in_tables: 0,
        after_appendix: false,
        inside: Vec::new(),
        over: false,
    };
    s.file(name.to_string(), src);
    s.found
}

/// What a command does with its arguments, one letter each: `x` it does not
/// print, `w` prints as one word, `h` is a heading, `c` a caption, `f` a
/// footnote, `t` text. Options in between do not print.
fn arguments(name: &str) -> Option<&'static str> {
    Some(match name {
        "label" | "ref" | "eqref" | "pageref" | "cref" | "Cref" | "cpageref" | "vref" | "Vref"
        | "vpageref" | "autoref" | "nameref" | "subref" | "labelcref" | "url" | "path"
        | "nolinkurl" | "includegraphics" | "includepdf" | "includesvg" | "includestandalone"
        | "bibliography" | "addbibresource" | "bibliographystyle" | "printbibliography"
        | "bibitem" | "bibentry" | "usepackage" | "RequirePackage" | "documentclass"
        | "pagestyle" | "thispagestyle" | "pagenumbering" | "graphicspath" | "hypersetup"
        | "geometry" | "usetikzlibrary" | "usepgfplotslibrary" | "pgfplotsset" | "tikzset"
        | "tcbset" | "tcbuselibrary" | "lstset" | "captionsetup" | "sisetup" | "hspace"
        | "vspace" | "phantom" | "hphantom" | "vphantom" | "color" | "pagecolor" | "rowcolor"
        | "columncolor" | "cellcolor" | "theoremstyle" | "selectlanguage" | "newcounter"
        | "stepcounter" | "refstepcounter" | "newlength" | "newsavebox" | "usebox" | "value"
        | "linespread" | "setstretch" | "enlargethispage" | "todo" | "missingfigure" | "index"
        | "glossary" | "hyphenation" | "cline" | "cmidrule" | "includeonly" | "newif"
        | "lstinputlisting" | "verbatiminput" | "pdfbookmark" | "setmainfont" | "setsansfont"
        | "setmonofont" | "setmathfont" | "special" | "directlua" | "usetheme"
        | "usecolortheme" | "usefonttheme" | "arabic" | "roman" | "Roman" | "alph" | "Alph"
        | "bookmarksetup" | "setlist" | "ccsdesc" => "x",
        "setlength"
        | "addtolength"
        | "setcounter"
        | "addtocounter"
        | "settowidth"
        | "settoheight"
        | "rule"
        | "sbox"
        | "savebox"
        | "addtocontents"
        | "fontsize"
        | "colorlet"
        | "newcommand"
        | "renewcommand"
        | "providecommand"
        | "DeclareRobustCommand"
        | "DeclareMathOperator"
        | "newcolumntype"
        | "newtheorem"
        | "newglossaryentry"
        | "nomenclature"
        | "inputminted"
        | "pgfmathsetmacro"
        | "setbeamertemplate"
        | "setbeamercolor"
        | "setbeamerfont"
        | "setbeamersize" => "xx",
        "newenvironment"
        | "renewenvironment"
        | "definecolor"
        | "addcontentsline"
        | "newacronym"
        | "NewDocumentCommand"
        | "RenewDocumentCommand"
        | "ProvideDocumentCommand"
        | "DeclareDocumentCommand"
        | "DeclarePairedDelimiter" => "xxx",
        "NewDocumentEnvironment" | "RenewDocumentEnvironment" => "xxxx",
        "href" | "hyperlink" | "hypertarget" | "textcolor" | "colorbox" | "foreignlanguage"
        | "parbox" | "raisebox" | "scalebox" | "rotatebox" | "adjustbox" | "ifthenelse" => "xt",
        "fcolorbox" | "resizebox" | "multicolumn" | "multirow" => "xxt",
        "texorpdfstring" => "tx",
        "gls" | "Gls" | "glspl" | "Glspl" | "acrshort" | "acrlong" | "acrfull" | "ac" | "Ac"
        | "acs" | "acl" | "acf" | "acp" | "num" | "si" | "unit" | "ang" => "w",
        "SI" | "qty" | "numrange" => "wx",
        "SIrange" | "qtyrange" => "wxx",
        "footnote" | "footnotetext" | "thanks" | "endnote" | "marginpar" | "marginnote"
        | "sidenote" => "f",
        "caption" | "subcaption" => "c",
        "captionof" => "xc",
        "subcaptionbox" => "ct",
        "title" | "subtitle" | "frametitle" | "framesubtitle" => "h",
        // (`\citep`, `\footcite`, `\textcites`)
        _ if name != "citetext" && name.to_ascii_lowercase().contains("cite") => "x",
        _ => return None,
    })
}

/// The environments that are formulas, without their stars.
fn formula(env: &str) -> bool {
    matches!(
        env.trim_end_matches('*'),
        "equation"
            | "align"
            | "alignat"
            | "flalign"
            | "gather"
            | "multline"
            | "eqnarray"
            | "IEEEeqnarray"
            | "displaymath"
            | "dmath"
            | "xalignat"
            | "math"
    )
}

/// Environments that are drawings, lists of works, or a program's.
fn passed_over(env: &str) -> bool {
    matches!(
        env,
        "tikzpicture"
            | "pgfpicture"
            | "tikzcd"
            | "circuitikz"
            | "picture"
            | "pspicture"
            | "forest"
            | "axis"
            | "thebibliography"
            | "CCSXML"
            | "filecontents*"
    )
}

/// Environments of cells.
fn is_table(env: &[u8]) -> bool {
    let env = env.strip_suffix(b"*").unwrap_or(env);
    [
        &b"tabular"[..],
        b"tabularx",
        b"tabulary",
        b"tabu",
        b"tblr",
        b"longtable",
        b"longtblr",
        b"xltabular",
        b"xtabular",
        b"supertabular",
        b"mpsupertabular",
        b"NiceTabular",
    ]
    .contains(&env)
}

/// How many arguments an environment starts with that do not print.
fn settings(env: &str) -> usize {
    match env {
        "tabular" | "longtable" | "tabu" | "tblr" | "longtblr" | "minipage" | "multicols"
        | "multicols*" | "adjustbox" | "spacing" | "subfigure" | "subtable" | "column"
        | "otherlanguage" | "otherlanguage*" | "varwidth" | "turn" | "rotate" | "supertabular"
        | "mpsupertabular" | "xtabular" | "savenotes" | "textblock" => 1,
        "tabular*" | "tabularx" | "tabulary" | "wrapfigure" | "wraptable" | "list"
        | "adjustwidth" | "xltabular" | "CJK" | "CJK*" => 2,
        _ => 0,
    }
}

const HEADINGS: [&str; 7] = [
    "part",
    "chapter",
    "section",
    "subsection",
    "subsubsection",
    "paragraph",
    "subparagraph",
];

/// Commands that change how a word looks, not where it ends.
fn style(name: &str) -> bool {
    matches!(
        name,
        "textbf"
            | "textit"
            | "textsl"
            | "textsc"
            | "texttt"
            | "textsf"
            | "textrm"
            | "textmd"
            | "textup"
            | "textnormal"
            | "textsuperscript"
            | "textsubscript"
            | "emph"
            | "underline"
            | "uline"
            | "uppercase"
            | "lowercase"
            | "MakeUppercase"
            | "MakeLowercase"
            | "mbox"
            | "text"
            | "bf"
            | "it"
            | "em"
            | "sl"
            | "sc"
            | "tt"
            | "rm"
            | "sf"
            | "bfseries"
            | "itshape"
            | "slshape"
            | "scshape"
            | "ttfamily"
            | "sffamily"
            | "rmfamily"
            | "normalfont"
    )
}

/// Commands that are a letter, or a name of letters.
fn letters(name: &str) -> bool {
    matches!(
        name,
        "ss" | "ae"
            | "AE"
            | "oe"
            | "OE"
            | "aa"
            | "AA"
            | "o"
            | "O"
            | "l"
            | "L"
            | "i"
            | "j"
            | "dh"
            | "DH"
            | "th"
            | "TH"
            | "dj"
            | "DJ"
            | "ng"
            | "NG"
            | "TeX"
            | "LaTeX"
            | "LaTeXe"
            | "BibTeX"
            | "XeTeX"
            | "XeLaTeX"
            | "LuaTeX"
            | "LuaLaTeX"
            | "pdfTeX"
            | "pdfLaTeX"
            | "TikZ"
    )
}

/// The accents that are named by a letter.
fn accent(name: &str) -> bool {
    matches!(
        name,
        "c" | "v" | "H" | "u" | "k" | "r" | "b" | "d" | "t" | "G" | "U"
    )
}

/// The characters that are words each.
fn alone(c: char) -> bool {
    matches!(u32::from(c),
        0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xAC00..=0xD7FF
        | 0x3001..=0x303F | 0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3FFFF)
}

fn combining(c: char) -> bool {
    matches!(u32::from(c), 0x300..=0x36F | 0x483..=0x487 | 0x591..=0x5C7 | 0x610..=0x61A
        | 0x64B..=0x65F | 0x900..=0x903 | 0x93A..=0x94F | 0x200C..=0x200D | 0xFE00..=0xFE0F)
}

/// Where the document's text starts: after its `\begin{document}`.
fn text_starts(src: &[u8]) -> usize {
    let b = b"\\begin{document}";
    let said = |at: &usize| {
        let line = src[..*at].iter().rposition(|b| *b == b'\n');
        let line = &src[line.map_or(0, |n| n + 1)..*at];
        let mut slash = false;
        !line.iter().any(|b| {
            let comment = *b == b'%' && !slash;
            slash = *b == b'\\' && !slash;
            comment
        })
    };
    let at = find_all(src, b).into_iter().find(said);
    at.map_or(0, |n| n + b.len())
}

fn space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r')
}

/// Past the spaces at `i`, if `what` is there; not past an empty line.
fn before(src: &[u8], i: usize, what: u8) -> Option<usize> {
    let n = src[i..].iter().take_while(|b| space(**b)).count();
    let lines = src[i..i + n].iter().filter(|b| **b == b'\n').count();
    (lines < 2 && src.get(i + n) == Some(&what)).then_some(i + n)
}

/// Past the option at `i`, which `[` starts.
fn option_end(src: &[u8], i: usize) -> usize {
    let (mut depth, mut j) = (0, i + 1);
    while j < src.len() {
        match src[j] {
            b'\\' => j += 1,
            b'{' => depth += 1,
            b'}' if depth == 0 => return j,
            b'}' => depth -= 1,
            b']' if depth == 0 => return j + 1,
            _ => {}
        }
        j += 1;
    }
    src.len()
}

/// Past the options that are next.
fn options(src: &[u8], mut i: usize) -> usize {
    while let Some(o) = before(src, i, b'[') {
        i = option_end(src, o);
    }
    i
}

/// Past the argument that is next, a group or a command's name.
fn argument(src: &[u8], i: usize) -> usize {
    if let Some(o) = before(src, i, b'{') {
        return braced(src, o).map_or(src.len(), |(_, e)| e);
    }
    match before(src, i, b'\\') {
        Some(o) => o + 1 + name_at(src, o + 1).len().max(1),
        None => i,
    }
}

/// The letters at `i`.
fn name_at(src: &[u8], i: usize) -> &str {
    let rest = src.get(i..).unwrap_or_default();
    let n = (rest.iter())
        .take_while(|b| b.is_ascii_alphabetic() || **b == b'@')
        .count();
    std::str::from_utf8(&rest[..n]).unwrap_or("")
}

/// Past `what`, that no backslash is before; the end, if it is not there.
fn past(src: &[u8], mut i: usize, what: &[u8]) -> usize {
    while i < src.len() {
        if src[i..].starts_with(what) {
            return i + what.len();
        }
        i += if src[i] == b'\\' { 2 } else { 1 };
    }
    src.len()
}

/// Past the `\fi` of the `\iffalse` before `i`, or its `\else`.
fn past_condition(src: &[u8], mut i: usize) -> usize {
    let mut depth = 0;
    while i < src.len() {
        match src[i] {
            b'%' => i = line_end(src, i),
            b'\\' => {
                let name = name_at(src, i + 1);
                i += 1 + name.len().max(1);
                match name {
                    "fi" if depth == 0 => return i,
                    "else" if depth == 0 => return i,
                    "fi" => depth -= 1,
                    // (`\ifthenelse` and etoolbox's take arguments)
                    "iff" | "ifthenelse" => {}
                    n if n.starts_with("if") && before(src, i, b'{').is_none() => depth += 1,
                    _ => {}
                }
            }
            _ => i += 1,
        }
    }
    src.len()
}

impl Scan<'_, '_> {
    fn file(&mut self, name: String, src: &[u8]) {
        self.rules.learn(src);
        self.found.files.push(name.clone());
        self.inside.push(name);
        let (file, groups) = (self.found.files.len() - 1, self.groups.len());
        self.read_from(file, src, text_starts(src));
        self.inside.pop();
        // (`\subfile`'s files have an `\end{document}` of their own)
        self.over &= self.inside.is_empty();
        // (a group left open is the file's)
        if let Some(g) = self.groups.get(groups) {
            self.part = g.before;
            self.groups.truncate(groups);
        }
    }

    fn each(&mut self, f: impl Fn(&mut Counts)) {
        f(&mut self.found.total);
        if self.after_appendix {
            f(&mut self.found.appendix);
        }
        if self.in_abstract {
            f(&mut self.found.abstract_);
        }
        if let Some(s) = self.found.sections.last_mut() {
            f(&mut s.counts);
        }
    }

    fn one_word(&mut self) {
        let (part, in_table) = (self.part, self.in_tables > 0);
        self.each(|c| match part {
            Part::Text if in_table => c.tables += 1,
            Part::Text => c.text += 1,
            Part::Heading => c.headings += 1,
            Part::Caption => c.captions += 1,
            Part::Footnote => c.footnotes += 1,
        });
    }

    fn formula(&mut self, displayed: bool) {
        self.ends();
        self.each(|c| match displayed {
            true => c.displayed += 1,
            false => c.formulas += 1,
        });
    }

    /// The word, if there is one, ends here.
    fn ends(&mut self) {
        self.word = false;
        self.mark = None;
    }

    fn letter(&mut self, c: char) {
        let goes_on = self.word
            && match self.mark {
                Some(',') => c.is_ascii_digit(),
                _ => true,
            };
        if !goes_on {
            self.one_word();
        }
        (self.word, self.mark, self.last) = (true, None, c);
    }

    fn character(&mut self, c: char) {
        if alone(c) {
            self.ends();
            self.one_word();
        } else if c.is_alphanumeric() {
            self.letter(c);
        } else if combining(c) {
        } else if self.word
            && self.mark.is_none()
            && (matches!(
                c,
                '\'' | '\u{2019}' | '-' | '\u{2010}' | '\u{2011}' | '_' | '.' | '@'
            ) || c == ',' && self.last.is_ascii_digit())
        {
            self.mark = Some(c);
        } else {
            self.ends();
        }
    }

    fn open(&mut self, part: Part, skip: usize) {
        self.groups.push(Group {
            before: self.part,
            skip,
        });
        self.part = part;
    }

    fn read_from(&mut self, file: usize, src: &[u8], mut i: usize) {
        while i < src.len() && !self.over {
            match src[i] {
                b'\\' => i = self.command(file, src, i),
                b'%' => {
                    // (the line's end is in the comment, and what the next
                    // line starts with is no space)
                    i = line_end(src, i);
                    i += src[i..].iter().take_while(|b| **b == b'\r').count();
                    i += usize::from(i < src.len());
                    i += (src[i..].iter())
                        .take_while(|b| matches!(b, b' ' | b'\t'))
                        .count();
                }
                b'$' if src.get(i + 1) == Some(&b'$') => {
                    self.formula(true);
                    i = past(src, i + 2, b"$$");
                }
                b'$' => {
                    self.formula(false);
                    i = past(src, i + 1, b"$");
                }
                b'{' => {
                    // (two arguments are not one word)
                    if i > 0 && src[i - 1] == b'}' {
                        self.ends();
                    }
                    self.open(self.part, 0);
                    i += 1;
                }
                b'}' => {
                    i += 1;
                    if let Some(g) = self.groups.pop() {
                        if g.before != self.part {
                            self.ends();
                        }
                        self.part = g.before;
                        for _ in 0..g.skip {
                            i = argument(src, i);
                        }
                    }
                }
                b if b < 0x80 => {
                    self.character(char::from(b));
                    i += 1;
                }
                b => {
                    let n = match b {
                        0xF0.. => 4,
                        0xE0.. => 3,
                        _ => 2,
                    };
                    let c = src.get(i..i + n).and_then(|b| std::str::from_utf8(b).ok());
                    match c.and_then(|c| c.chars().next()) {
                        Some(c) => {
                            self.character(c);
                            i += n;
                        }
                        // (Latin-1 has its letters there)
                        None => {
                            self.letter('\u{fffd}');
                            i += 1;
                        }
                    }
                }
            }
        }
    }

    /// The command at `at`: past what of it is not to be read as text.
    fn command(&mut self, file: usize, src: &[u8], at: usize) -> usize {
        let name = name_at(src, at + 1);
        let mut i = at + 1 + name.len();
        if name.is_empty() {
            let Some(b) = src.get(i) else { return i };
            i += 1;
            match b {
                b'(' | b'[' => {
                    self.formula(*b == b'[');
                    let close: &[u8] = if *b == b'[' { b"]" } else { b")" };
                    // (`past` goes over `\]` as one: looked for as it is)
                    let end = src[i..]
                        .windows(2)
                        .position(|w| w[0] == b'\\' && w[1..] == *close);
                    return end.map_or(src.len(), |n| i + n + 2);
                }
                b'\\' => {
                    self.ends();
                    i += usize::from(src.get(i) == Some(&b'*'));
                    // (`\\[2pt]`)
                    if src.get(i) == Some(&b'[') {
                        i = option_end(src, i);
                    }
                }
                b'\'' | b'`' | b'"' | b'^' | b'~' | b'=' | b'.' | b'-' | b'/' => {}
                b'_' => self.character('_'),
                // (`2\,300`, and `R\&D`)
                b',' if self.word && self.mark.is_none() && self.last.is_ascii_digit() => {
                    self.mark = Some(',')
                }
                b'&' if self.word && self.mark.is_none() => self.mark = Some('&'),
                b if *b >= 0x80 => i -= 1,
                _ => self.ends(),
            }
            return i;
        }
        if style(name) || accent(name) {
            // (the space after a command's name is not one)
            return i + src[i..].iter().take_while(|b| **b == b' ').count();
        }
        if letters(name) {
            self.letter('a');
            if src[i..].starts_with(b"{}") {
                return i + 2;
            }
            return i + src[i..].iter().take_while(|b| **b == b' ').count();
        }
        self.ends();
        i += usize::from(src.get(i) == Some(&b'*'));
        // (Beamer's `<2->`)
        if src.get(i) == Some(&b'<') {
            let n = src[i..].iter().take(24).position(|b| *b == b'>');
            i += n.map_or(0, |n| n + 1);
        }
        if let Some(level) = HEADINGS.iter().position(|h| *h == name) {
            let Some(o) = before(src, options(src, i), b'{') else {
                return i;
            };
            self.found.sections.push(Section {
                level,
                title: title(braced(src, o).map_or(&b""[..], |(t, _)| t)),
                file,
                at,
                line: line_of(src, at),
                counts: Counts::default(),
                appendix: self.after_appendix,
            });
            self.open(Part::Heading, 0);
            return o + 1;
        }
        match name {
            "begin" => return self.begin(src, i),
            "end" => {
                let Some((env, e)) = braced(src, i) else {
                    return i;
                };
                match env {
                    b"document" => self.over = true,
                    b"abstract" => self.in_abstract = false,
                    _ if is_table(env) => self.in_tables = self.in_tables.saturating_sub(1),
                    _ => {}
                }
                return e;
            }
            "endinput" => return src.len(),
            "appendix" | "appendices" => {
                self.after_appendix = true;
                return i;
            }
            "iffalse" => return past_condition(src, i),
            // What is left to read of a condition that held
            "else" => return past_condition(src, i),
            "verb" | "Verb" | "lstinline" | "mintinline" => {
                return literal(src, at + 1, at + 1 + name.len()).unwrap_or(i)
            }
            "ensuremath" => {
                self.formula(false);
                return argument(src, i);
            }
            "tikz" => {
                let i = options(src, i);
                return match before(src, i, b'{') {
                    Some(_) => argument(src, i),
                    None => past(src, i, b";"),
                };
            }
            "def" | "gdef" | "edef" | "xdef" => {
                let to = src[i..].iter().position(|b| *b == b'{');
                return to.map_or(i, |n| argument(src, i + n));
            }
            "let" => {
                i = argument(src, i);
                i += usize::from(src.get(i) == Some(&b'='));
                return argument(src, i);
            }
            "hskip" | "vskip" | "kern" | "hrule" | "vrule" => return length(src, i),
            "input" | "include" | "subfile" | "subfileinclude" => {
                return self.another(file, src, at, i, None);
            }
            "import" | "subimport" => return self.another(file, src, at, i, Some(name)),
            "cmidrule" if src.get(i) == Some(&b'(') => i = past(src, i, b")"),
            _ => {}
        }
        // `\parindent=0pt`
        if src.get(i) == Some(&b'=') {
            return length(src, i + 1);
        }
        let Some(how) = arguments(name) else {
            // (what `\item[…]` has in brackets is printed)
            return match src.get(i) {
                Some(b'[') if name != "item" => option_end(src, i),
                _ => i,
            };
        };
        let mut left = how.bytes();
        while let Some(h) = left.next() {
            i = options(src, i);
            let part = match h {
                b'x' | b'w' => {
                    let e = argument(src, i);
                    if h == b'w' && e > i {
                        self.one_word();
                    }
                    i = e;
                    continue;
                }
                b'h' => Part::Heading,
                b'c' => Part::Caption,
                b'f' => Part::Footnote,
                _ => self.part,
            };
            if let Some(o) = before(src, i, b'{') {
                self.open(part, left.filter(|h| *h == b'x').count());
                return o + 1;
            }
            return i;
        }
        // `\newtheorem{lemma}{Lemma}[section]`
        if matches!(name, "newtheorem" | "bibitem") {
            i = options(src, i);
        }
        i
    }

    fn begin(&mut self, src: &[u8], i: usize) -> usize {
        let Some((env, mut i)) = braced(src, i) else {
            return i;
        };
        let to_end = |i| end_of(src, i, env).unwrap_or(src.len());
        if self.rules.is_verbatim(env) {
            return to_end(i);
        }
        self.in_tables += usize::from(is_table(env));
        let env = String::from_utf8_lossy(env);
        if formula(&env) {
            self.formula(env != "math");
            return to_end(i);
        }
        if passed_over(&env) {
            return to_end(i);
        }
        if env == "abstract" {
            self.in_abstract = true;
        }
        self.after_appendix |= env == "appendices" || env == "appendix";
        if env == "frame" && src.get(i) == Some(&b'<') {
            i = past(src, i, b">");
        }
        i = options(src, i);
        for _ in 0..settings(&env) {
            i = options(src, argument(src, i));
        }
        if env == "frame" {
            if let Some(o) = before(src, i, b'{') {
                self.open(Part::Heading, 0);
                return o + 1;
            }
        }
        i
    }

    /// `\input` and its like: counts the file here.
    fn another(
        &mut self,
        file: usize,
        src: &[u8],
        at: usize,
        i: usize,
        import: Option<&str>,
    ) -> usize {
        let group = |i: usize| {
            let o = before(src, i, b'{')?;
            let (g, e) = braced(src, o)?;
            Some((String::from_utf8_lossy(g).trim().to_string(), e))
        };
        let (folder, i) = match import {
            Some(_) => match group(i) {
                Some((f, e)) => (Some(f), e),
                None => return i,
            },
            None => (None, i),
        };
        let (name, end) = match group(i) {
            Some(g) => g,
            None => {
                // `\input name`
                let i = i + src[i..].iter().take_while(|b| **b == b' ').count();
                let n = (src[i..].iter())
                    .take_while(|b| !space(**b) && !matches!(b, b'\\' | b'%' | b'{' | b'}'))
                    .count();
                (String::from_utf8_lossy(&src[i..i + n]).into_owned(), i + n)
            }
        };
        let name = name.trim_matches('"');
        if name.is_empty() || self.read.is_none() {
            return end;
        }
        let by = self.inside.last().cloned().unwrap_or_default();
        let room = self.inside.len() < DEEPEST && self.found.files.len() < MOST;
        let read = self.read.as_mut().filter(|_| room);
        let got = read.and_then(|r| {
            r(&Asked {
                by: &by,
                folder: folder.as_deref(),
                from_asker: import == Some("subimport"),
                name,
            })
        });
        match got.filter(|(n, _)| !self.inside.contains(n)) {
            Some((n, text)) => self.file(n, &text),
            None => {
                let line = line_of(src, at);
                let name = folder.unwrap_or_default() + name;
                self.found.missing.push((file, line, name));
            }
        }
        self.ends();
        end
    }
}

fn line_of(src: &[u8], at: usize) -> usize {
    src[..at].iter().filter(|b| **b == b'\n').count() + 1
}

/// Past a length: ` 3pt plus 1fil`.
fn length(src: &[u8], i: usize) -> usize {
    let mut i = i + src[i..].iter().take_while(|b| **b == b' ').count();
    loop {
        i += (src[i..].iter())
            .take_while(|b| b.is_ascii_digit() || matches!(b, b'-' | b'+' | b'.' | b','))
            .count();
        i += (src[i..].iter())
            .take_while(|b| b.is_ascii_alphabetic())
            .take(4)
            .count();
        if src.get(i) == Some(&b'\\') {
            i += 1 + name_at(src, i + 1).len();
        }
        let more = [&b" plus "[..], b" minus ", b" plus", b" minus"];
        match more.iter().find(|m| src[i..].starts_with(m)) {
            Some(m) => i += m.len(),
            None => return i,
        }
    }
}

/// A heading as it reads.
fn title(t: &[u8]) -> String {
    let mut out = Vec::new();
    let mut i = 0;
    while i < t.len() {
        let name = if t[i] == b'\\' { name_at(t, i + 1) } else { "" };
        match name {
            "label" | "footnote" | "thanks" | "index" => {
                i = argument(t, options(t, i + 1 + name.len()));
            }
            // (what is printed is the first)
            "texorpdfstring" => {
                let (g, e) = braced(t, i + 1 + name.len()).unwrap_or((b"", t.len()));
                out.extend(g);
                i = argument(t, e);
            }
            _ => {
                out.push(t[i]);
                i += 1;
            }
        }
    }
    crate::lsp::index::plain(&String::from_utf8_lossy(&out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(body: &str) -> Found {
        let src = format!(
            "\\title{{Not this}}\n\\begin{{document}}\n{body}\n\\end{{document}}\nNor this\n"
        );
        count("a.tex", src.as_bytes(), Rules::default(), None)
    }

    fn text(body: &str) -> usize {
        let c = of(body).total;
        assert_eq!(c.words(), c.text + c.tables, "{body}");
        c.words()
    }

    /// What stands in a document's text, and its words. The Mac app's own
    /// counter (`DocumentStatistics.swift`) is held to the same file.
    #[test]
    fn words_are_what_people_count() {
        let cases = include_str!("../../tests/word-count.json");
        let cases = flashtex_display_list::json::Json::parse(cases).unwrap();
        let cases = cases.as_array().unwrap();
        assert!(cases.len() > 30);
        for case in cases {
            let case = case.as_array().unwrap();
            let t = case[0].as_str().unwrap();
            assert_eq!(text(t) as i64, case[1].as_i64().unwrap(), "{t}");
        }
    }

    #[test]
    fn formulas_are_counted_as_such() {
        let f = of("Let $a + \\$b$ be \\(x\\) so \\[y \\\\[2pt] z\\] and \\begin{align*}a\\end{align*} $$q$$ or the $n$-th \\ensuremath{x}.");
        assert_eq!((f.total.formulas, f.total.displayed), (4, 3));
        assert_eq!(f.total.words(), 7);
    }

    #[test]
    fn each_part_has_its_own() {
        let f = of("\\begin{abstract}One two.\\end{abstract}\n\\section[Short]{A \\emph{long} title\\label{x}}\nText\\footnote{A note {here}.} more.\n\\begin{figure}\\caption[s]{What it \\textbf{is}}\\end{figure}\n\\captionof{table}{Too}\n\\subsection*{B}\nx\n\\appendix\n\\section{C}\ny z");
        let c = f.total;
        assert_eq!((c.text, c.headings, c.captions, c.footnotes), (7, 5, 4, 3));
        assert_eq!((f.abstract_.words(), f.appendix.words()), (2, 3));
        let s: Vec<_> = (f.sections.iter())
            .map(|s| (&*s.title, s.level, s.line, s.counts.words(), s.appendix))
            .collect();
        assert_eq!(
            s,
            [
                ("A long title", 2, 4, 12, false),
                ("B", 3, 8, 2, false),
                ("C", 2, 11, 3, true)
            ]
        );
    }

    #[test]
    fn tables_are_told_apart() {
        let f = of("a \\begin{table}\\caption{b c}\\begin{tabular}{lc} d & \\begin{tabular}{l}e\\end{tabular} \\\\ f\\footnote{g} & $x$ \\end{tabular}\\end{table} h \\end{tabular} i");
        let c = f.total;
        assert_eq!((c.text, c.tables, c.captions, c.footnotes), (3, 3, 2, 1));
    }

    #[test]
    fn slides_have_titles() {
        let f = of("\\begin{frame}<2>[fragile]{A title}\n\\framesubtitle{B}\\begin{itemize}\\item<1-> c\\end{itemize}\\end{frame}\\frame{\\frametitle{D} e}");
        assert_eq!((f.total.headings, f.total.text), (4, 2));
    }

    #[test]
    fn files_are_counted_where_they_are_read() {
        let main = "\\input{macros}\n\\begin{document}\\section{A}\n\\input{one}\n\\include{two} x\n\\subimport{sub/}{three}\n\\input nothing\n\\end{document}";
        let mut asked = Vec::new();
        let mut read = |a: &Asked| {
            asked.push((a.by.to_string(), a.folder.map(String::from), a.from_asker));
            let t = match a.name {
                "one" => "a b \\input{one} \\footnote{open",
                "two" => "\\section{B} c\\endinput d",
                "three" => "\\documentclass{subfiles} no\n\\begin{document} e f \\end{document} g",
                _ => return None,
            };
            Some((format!("{}.tex", a.name), t.as_bytes().to_vec()))
        };
        let f = count("m.tex", main.as_bytes(), Rules::default(), Some(&mut read));
        // (a file does not read itself)
        assert_eq!(f.missing, [(1, 1, "one".into()), (0, 6, "nothing".into())]);
        assert_eq!(f.files, ["m.tex", "one.tex", "two.tex", "three.tex"]);
        assert_eq!(asked[1].0, "one.tex");
        assert_eq!(asked[3], ("m.tex".into(), Some("sub/".into()), true));
        let c = f.total;
        assert_eq!((c.text, c.headings, c.footnotes), (6, 2, 1));
        assert_eq!((f.sections[1].file, f.sections[1].line), (2, 1));
    }

    #[test]
    fn broken_sources_end() {
        for t in [
            "\\",
            "{",
            "}",
            "}}a",
            "$",
            "$$a",
            "\\(",
            "\\[a",
            "\\begin",
            "\\begin{",
            "\\begin{align}",
            "\\section",
            "\\section{a",
            "\\textcolor{a",
            "\\verb",
            "\\verb|",
            "\\input",
            "\\input{",
            "\\def\\x",
            "\\let",
            "\\tikz",
            "\\item[",
            "\\\\[",
            "\\only<",
            "\\iffalse",
            "\\hskip",
            "%",
            "\\'",
            "\\import{a}",
            "\\c",
            "\u{e9}\\",
        ] {
            for all in [
                t.to_string(),
                format!("a {t}"),
                format!("{t} b"),
                format!("{t}\u{e9}"),
            ] {
                count("a.tex", all.as_bytes(), Rules::default(), None);
            }
        }
        // Latin-1
        let f = count("a.tex", b"caf\xe9 na\xefve \xe9", Rules::default(), None);
        assert_eq!(f.total.text, 3);
    }
}
