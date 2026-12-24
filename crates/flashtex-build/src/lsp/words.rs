//! What stands before the cursor, and the words that may go there.

use std::collections::BTreeSet;
use std::sync::OnceLock;

/// What is being typed, and where in the text it starts.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Want {
    /// A command's name (from after the backslash).
    Command,
    Label,
    Citation,
    /// `\begin{…`
    Environment,
    /// `\end{…`
    End,
    /// A file: a source, a picture, a bibliography.
    Source,
    Picture,
    Bibliography,
    Package,
}

/// What the text up to the cursor asks for: `(what, where it starts)`.
pub fn want(before: &str) -> Option<(Want, usize)> {
    let line = before.rfind('\n').map_or(0, |i| i + 1);
    if comment(&before[line..]).is_some() {
        return None;
    }
    let b = before.as_bytes();
    let mut at = b.len();
    while at > 0 && (b[at - 1].is_ascii_alphabetic() || b[at - 1] == b'@') {
        at -= 1;
    }
    let slashes = b[..at].iter().rev().take_while(|c| **c == b'\\').count();
    if slashes % 2 == 1 {
        return Some((Want::Command, at));
    }
    // The brace the cursor is in, this side of an empty line.
    let mut open = None;
    let mut depth = 0;
    for i in (before.len().saturating_sub(4000)..b.len()).rev() {
        match b[i] {
            _ if i > 0 && b[i - 1] == b'\\' && b[i] != b'\n' => {}
            b'}' => depth += 1,
            b'{' if depth > 0 => depth -= 1,
            b'{' => {
                open = Some(i);
                break;
            }
            b'\n'
                if b[..i].ends_with(b"\n")
                    || b[..i].ends_with(b"\r") && b[..i].ends_with(b"\n\r") =>
            {
                break
            }
            _ => {}
        }
    }
    let open = open?;
    let mut name = before[..open].trim_end();
    // (its options, and arguments before this one: `\crefrange{a}{`)
    while let Some(from) = match name.as_bytes().last() {
        Some(b']') => name.rfind('['),
        Some(b'}') => name.rfind('{'),
        _ => None,
    } {
        name = name[..from].trim_end();
    }
    let name = name.strip_suffix('*').unwrap_or(name);
    let letters = name
        .bytes()
        .rev()
        .take_while(u8::is_ascii_alphabetic)
        .count();
    let (rest, name) = name.split_at(name.len() - letters);
    if !rest.ends_with('\\') {
        return None;
    }
    let what = match name {
        "begin" => Want::Environment,
        "end" => Want::End,
        "input" | "include" | "includeonly" | "subfile" | "subfileinclude"
        | "InputIfFileExists" => Want::Source,
        "includegraphics" | "includesvg" | "includepdf" => Want::Picture,
        "bibliography" | "addbibresource" => Want::Bibliography,
        "usepackage" | "RequirePackage" => Want::Package,
        "crefrange" | "Crefrange" | "cpagerefrange" => Want::Label,
        _ if name.ends_with("ref") && name != "href" => Want::Label,
        _ if name.to_ascii_lowercase().contains("cite") && !name.ends_with("style") => {
            Want::Citation
        }
        _ => return None,
    };
    let list = &before[open + 1..];
    let start = match what {
        Want::Picture | Want::Environment | Want::End => 0,
        _ => list.rfind(',').map_or(0, |i| i + 1),
    };
    let blank = list[start..].len() - list[start..].trim_start().len();
    Some((what, open + 1 + start + blank))
}

/// The files a text names, each with what it is and where its name is.
pub fn files(t: &str) -> Vec<(Want, usize, usize)> {
    let mut out = Vec::new();
    for (i, _) in t.match_indices('\\') {
        let rest = &t[i + 1..];
        let name = &rest[..rest.bytes().take_while(u8::is_ascii_alphabetic).count()];
        let start = i + 1 + name.len();
        if !FILES.contains(&name)
            || comment(&t[t[..i].rfind('\n').map_or(0, |n| n + 1)..i]).is_some()
        {
            continue;
        }
        // (`\includegraphics*[…]{`)
        let mut at = start;
        let open = loop {
            let r = &t[at..];
            at += r.len() - r.trim_start_matches(['*', ' ']).len();
            match t.as_bytes().get(at) {
                Some(b'[') => match t[at..].find(']') {
                    Some(n) => at += n + 1,
                    None => break None,
                },
                Some(b'{') => break Some(at + 1),
                _ => break None,
            }
        };
        let Some(open) = open else { continue };
        let Some(end) = t[open..]
            .find(['}', '{'])
            .filter(|n| t[open + n..].starts_with('}'))
        else {
            continue;
        };
        let Some((what, _)) = want(&t[..open]) else {
            continue;
        };
        let list = &t[open..open + end];
        let mut from = open;
        for one in list.split(|c| c == ',' && what != Want::Picture) {
            let (lead, one_) = (one.len() - one.trim_start().len(), one.trim());
            if !one_.is_empty() && !one_.contains('\\') {
                out.push((what, from + lead, from + lead + one_.len()));
            }
            from += one.len() + 1;
        }
    }
    out
}

const FILES: [&str; 12] = [
    "input",
    "include",
    "includeonly",
    "subfile",
    "subfileinclude",
    "includegraphics",
    "includesvg",
    "includepdf",
    "bibliography",
    "addbibresource",
    "usepackage",
    "RequirePackage",
];

/// The folders `\graphicspath` adds to where pictures are.
pub fn graphics_paths(t: &str) -> Vec<&str> {
    let of = |(i, _): (usize, &str)| {
        let rest = t[i + "\\graphicspath".len()..]
            .trim_start()
            .strip_prefix('{')?;
        let rest = &rest[..rest.find("}}").or_else(|| rest.find("} }"))? + 1];
        Some(
            rest.split('{')
                .skip(1)
                .filter_map(|p| Some(p.split_once('}')?.0.trim())),
        )
    };
    (t.match_indices("\\graphicspath").filter_map(of).flatten()).collect()
}

/// Where a line's comment starts.
pub fn comment(line: &str) -> Option<usize> {
    let b = line.as_bytes();
    (0..b.len()).find(|&i| {
        b[i] == b'%' && b[..i].iter().rev().take_while(|c| **c == b'\\').count() % 2 == 0
    })
}

/// The formula the byte `at` is in, with what begins and ends it.
pub fn formula(t: &str, at: usize) -> Option<(usize, usize)> {
    const DISPLAYS: [&str; 13] = [
        "math",
        "displaymath",
        "equation",
        "align",
        "gather",
        "multline",
        "flalign",
        "alignat",
        "xalignat",
        "eqnarray",
        "dmath",
        "dgroup",
        "IEEEeqnarray",
    ];
    // No formula goes on over an empty line.
    let mut from = 0;
    let mut start = 0;
    for l in t.split_inclusive('\n') {
        if start > at {
            break;
        }
        start += l.len();
        if l.trim().is_empty() {
            from = start;
        }
    }
    /// What ends the formula that begins here, and how long its beginning is.
    fn begins(t: &str) -> Option<(String, usize)> {
        let displays = |n: &&str| DISPLAYS.contains(&n.trim_end_matches('*'));
        for (begin, end) in [("$$", "$$"), ("$", "$"), ("\\(", "\\)"), ("\\[", "\\]")] {
            if t.starts_with(begin) {
                return Some((end.into(), begin.len()));
            }
        }
        let name = t.strip_prefix("\\begin{")?.split_once('}')?.0;
        displays(&name).then(|| (format!("\\end{{{name}}}"), name.len() + 8))
    }
    let mut open: Option<(usize, String)> = None;
    let mut i = from.min(at);
    while i <= at || open.is_some() {
        let rest = &t[i..];
        let c = rest.chars().next()?;
        if c == '%' {
            i += rest.find('\n')?;
            continue;
        }
        if c == '\n'
            && i >= at
            && rest[1..]
                .lines()
                .next()
                .is_some_and(|l| l.trim().is_empty())
        {
            return None;
        }
        match &open {
            Some((from, end)) if rest.starts_with(end.as_str()) => {
                i += end.len();
                if at < i {
                    return Some((*from, i));
                }
                open = None;
                continue;
            }
            None => {
                if let Some((end, long)) = begins(rest) {
                    open = Some((i, end));
                    i += long;
                    continue;
                }
            }
            _ => {}
        }
        // (`\$` is a dollar)
        let next = rest.strip_prefix('\\').and_then(|r| r.chars().next());
        i += c.len_utf8() + next.map_or(0, char::len_utf8);
    }
    None
}

/// A word of LaTeX's or a package's.
pub struct Word {
    /// `c`ommand, `e`nvironment or `p`ackage.
    pub kind: u8,
    pub name: &'static str,
    /// As its documentation writes them: `[options]{file}`.
    pub arguments: &'static str,
    /// What a symbol looks like.
    pub glyph: &'static str,
    /// The package that has it, or `latex`.
    pub source: &'static str,
    pub math: bool,
    /// One seldom typed: it goes last.
    pub rare: bool,
}

/// Environments people type that the measured vocabulary has not.
const MORE: &str = "e\tframe\t\t\tbeamer\t\t
e\tblock\t\t\tbeamer\t\t
e\tcolumns\t\t\tbeamer\t\t
e\tcolumn\t\t\tbeamer\t\t
e\tlstlisting\t\t\tlistings\t\t
e\tminted\t\t\tminted\t\t
e\tabstract\t\t\tlatex\t\t
e\ttitlepage\t\t\tlatex\t\t
e\taxis\t\t\tpgfplots\t\t
c\tframetitle\t{title}\t\tbeamer\t\t
c\tpause\t\t\tbeamer\t\t
c\tlstinputlisting\t[options]{file}\t\tlistings\t\t
c\tlstinline\t[options]{code}\t\tlistings\t\t
c\tlstset\t{options}\t\tlistings\t\t
c\tmintinline\t{language}{code}\t\tminted\t\t
c\tnum\t[options]{number}\t\tsiunitx\t\t
c\tqty\t[options]{number}{unit}\t\tsiunitx\t\t
c\tunit\t[options]{unit}\t\tsiunitx\t\t
c\tSI\t[options]{number}{unit}\t\tsiunitx\t\t
c\tsi\t[options]{unit}\t\tsiunitx\t\t
c\tsisetup\t{options}\t\tsiunitx\t\t
c\ttodo\t[options]{note}\t\ttodonotes\t\t
c\tlistoftodos\t\t\ttodonotes\t\t
c\tincludepdf\t[options]{file}\t\tpdfpages\t\t
c\tFloatBarrier\t\t\tplaceins\t\t
c\tcancel\t{expression}\t\tcancel\t1\t
c\tbcancel\t{expression}\t\tcancel\t1\t
c\tslashed\t{symbol}\t\tslashed\t1\t
c\tblindtext\t[repetitions]\t\tblindtext\t\t
c\tmakeglossaries\t\t\tglossaries\t\t
c\tprintglossaries\t\t\tglossaries\t\t
c\tnewacronym\t{key}{short}{long}\t\tglossaries\t\t
c\tnewglossaryentry\t{key}{fields}\t\tglossaries\t\t
c\tgls\t{key}\t\tglossaries\t\t
c\tGls\t{key}\t\tglossaries\t\t
c\tglspl\t{key}\t\tglossaries\t\t
c\taddbibresource\t{file}\t\tbiblatex\t\t
c\tprintbibliography\t[options]\t\tbiblatex\t\t
c\ttextcite\t[prenote][postnote]{key}\t\tbiblatex\t\t
c\tparencite\t[prenote][postnote]{key}\t\tbiblatex\t\t
c\tautocite\t[prenote][postnote]{key}\t\tbiblatex\t\t
c\tnewtcolorbox\t[init]{name}{options}\t\ttcolorbox\t\t
c\ttcbox\t[options]{text}\t\ttcolorbox\t\t
e\ttcolorbox\t\t\ttcolorbox\t\t
e\tmdframed\t\t\tmdframed\t\t
e\ttikzcd\t\t\ttikz-cd\t\t
e\tadjustbox\t\t\tadjustbox\t\t
e\tforest\t\t\tforest\t\t
";

pub fn all() -> &'static [Word] {
    static WORDS: OnceLock<Vec<Word>> = OnceLock::new();
    WORDS.get_or_init(|| {
        let words = include_str!(concat!(env!("OUT_DIR"), "/words.tsv"));
        let mut seen = BTreeSet::new();
        (words.lines().chain(MORE.lines()))
            .filter_map(|l| {
                let f: Vec<&str> = l.split('\t').collect();
                let &[kind, name, arguments, glyph, source, math, rare] = f.as_slice() else {
                    return None;
                };
                let kind = *kind.as_bytes().first()?;
                // (one that is for text and for mathematics is listed twice)
                seen.insert((kind, name, source)).then_some(Word {
                    kind,
                    name,
                    arguments,
                    glyph,
                    source,
                    math: !math.is_empty(),
                    rare: !rare.is_empty(),
                })
            })
            .collect()
    })
}

/// The packages these texts load, and what those load that people know them
/// for.
pub fn packages<'a>(texts: impl Iterator<Item = &'a str>) -> BTreeSet<String> {
    const WITH: [(&str, &str); 12] = [
        ("mathtools", "amsmath"),
        ("amssymb", "amsfonts"),
        ("amsart", "amsmath,amsthm,amsfonts"),
        ("amsbook", "amsmath,amsthm,amsfonts"),
        ("beamer", "amsmath,amsthm,amssymb,hyperref,xcolor,graphicx"),
        ("tikz", "xcolor,graphicx"),
        ("tikz-cd", "tikz"),
        ("pgfplots", "tikz"),
        ("acmart", "amsmath,natbib,hyperref,graphicx,booktabs,xcolor"),
        ("subcaption", "caption"),
        ("unicode-math", "amsmath,fontspec"),
        ("physics", "amsmath"),
    ];
    let mut found: Vec<String> = Vec::new();
    for text in texts {
        for line in text.lines() {
            let line = &line[..comment(line).unwrap_or(line.len())];
            for command in [
                "\\usepackage",
                "\\RequirePackage",
                "\\documentclass",
                "\\LoadClass",
            ] {
                for (i, _) in line.match_indices(command) {
                    let rest = line[i + command.len()..].trim_start();
                    let rest = match rest.strip_prefix('[') {
                        Some(o) => o.split_once(']').map_or("", |(_, r)| r).trim_start(),
                        None => rest,
                    };
                    let names = rest.strip_prefix('{').and_then(|r| r.split_once('}'));
                    if let Some((names, _)) = names {
                        found.extend(names.split(',').map(|n| n.trim().to_string()));
                    }
                }
            }
        }
    }
    let mut all = BTreeSet::from(["latex".to_string()]);
    while let Some(p) = found.pop() {
        if all.insert(p.clone()) {
            let with = WITH.iter().filter(|(n, _)| *n == p);
            found.extend(with.flat_map(|(_, w)| w.split(',')).map(String::from));
        }
    }
    all
}

/// The arguments one has to give, as an editor's snippet; `None` when there
/// are none.
pub fn snippet(arguments: &str) -> Option<String> {
    let mut out = String::new();
    let mut n = 0;
    let mut rest = arguments;
    while let Some(i) = rest.find(['{', '[']) {
        let (open, close) = if rest[i..].starts_with('{') {
            ('{', '}')
        } else {
            ('[', ']')
        };
        let Some(end) = rest[i..].find(close) else {
            break;
        };
        if open == '{' {
            n += 1;
            out.push_str(&format!("{{${n}}}"));
        }
        rest = &rest[i + end + 1..];
    }
    (n > 0).then_some(out)
}

/// The innermost environment still open where `before` ends.
pub fn unclosed(before: &str) -> Option<&str> {
    let mut open: Vec<&str> = Vec::new();
    for line in before.lines() {
        let line = &line[..comment(line).unwrap_or(line.len())];
        let mut rest = line;
        while let Some(i) = rest.find(['\\']) {
            rest = &rest[i + 1..];
            for (command, begins) in [("begin{", true), ("end{", false)] {
                let Some((name, _)) = rest.strip_prefix(command).and_then(|r| r.split_once('}'))
                else {
                    continue;
                };
                if begins {
                    open.push(name);
                } else if let Some(at) = open.iter().rposition(|n| *n == name) {
                    open.truncate(at);
                }
            }
            // (`\\begin` is a line's end and a word)
            rest = rest.strip_prefix('\\').unwrap_or(rest);
        }
    }
    open.pop()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(t: &str) -> Option<(Want, &str)> {
        want(t).map(|(w, at)| (w, &t[at..]))
    }

    #[test]
    fn the_cursor_is_in_something() {
        use Want::*;
        for (t, w) in [
            ("x \\sec", Some((Command, "sec"))),
            ("x \\", Some((Command, ""))),
            ("x \\\\sec", None),
            ("\\ref{fig:a", Some((Label, "fig:a"))),
            ("\\cref{a, b", Some((Label, "b"))),
            ("\\crefrange{a}{b", Some((Label, "b"))),
            ("\\textcite[see][p.~3]{kn", Some((Citation, "kn"))),
            ("\\citep{a,\n  b", Some((Citation, "b"))),
            ("\\citep{a\n\nb", None),
            ("\\href{a", None),
            ("\\begin{ali", Some((Environment, "ali"))),
            ("\\end{", Some((End, ""))),
            (
                "\\includegraphics[width=\\linewidth]{img/a, b",
                Some((Picture, "img/a, b")),
            ),
            ("\\input{ch/", Some((Source, "ch/"))),
            ("\\usepackage[T1]{fontenc,am", Some((Package, "am"))),
            ("\\textbf{\\cite{a} b", None),
            ("\\textbf{see \\cite{a", Some((Citation, "a"))),
            ("% \\ref{a", None),
            ("5\\% \\ref{a", Some((Label, "a"))),
            ("\\ref{a}", None),
            ("é{π", None),
        ] {
            assert_eq!(wanted(t), w, "{t:?}");
        }
    }

    #[test]
    fn the_files_named_are_found() {
        let t = "\\input{a} % \\input{no}
\\includegraphics*[width=3cm]{b,c.png}
\\usepackage[x]{d, e}\\input\\file \\input{\\jobname.x}
\\graphicspath{{img/}{ ../p }}";
        let told: Vec<_> = files(t).iter().map(|(_, a, b)| &t[*a..*b]).collect();
        assert_eq!(told, ["a", "b,c.png", "d", "e"]);
        assert_eq!(files(t)[1].0, Want::Picture);
        assert_eq!(graphics_paths(t), ["img/", "../p"]);
    }

    #[test]
    fn the_formula_round_a_place_is_found() {
        for (t, want) in [
            ("a $x|+y$ b", Some("$x+y$")),
            ("a |$x$", Some("$x$")),
            ("a $x$| b", None),
            ("$a$ b| $c$", None),
            ("$a$$b|$", Some("$b$")),
            ("$$a|$$", Some("$$a$$")),
            ("5\\$ \\(a|\\)", Some("\\(a\\)")),
            ("$ lost\n\n\\[ é| \\]", Some("\\[ é \\]")),
            ("$ lost|\n \nx$", None),
            ("% $\n$a %$\n|b$", Some("$a %$\nb$")),
            (
                "\\begin{align*}\n a &= \\text{b|} \\\\\n\\end{align*} c",
                Some("\\begin{align*}\n a &= \\text{b} \\\\\n\\end{align*}"),
            ),
            ("\\begin{itemize} a|", None),
        ] {
            let at = t.find('|').unwrap();
            let t = t.replace('|', "");
            assert_eq!(formula(&t, at).map(|(a, b)| &t[a..b]), want, "{t:?}");
        }
    }

    #[test]
    fn words_come_with_their_packages() {
        let has = |k, n| all().iter().find(|w| w.kind == k && w.name == n);
        assert_eq!(
            has(b'c', "frac").map(|w| (w.arguments, w.math)),
            Some(("{num}{den}", true))
        );
        assert_eq!(has(b'c', "toprule").map(|w| w.source), Some("booktabs"));
        assert_eq!(has(b'c', "alpha").map(|w| w.glyph), Some("α"));
        assert!(has(b'e', "frame").is_some() && has(b'e', "align").is_some());
        assert!(has(b'p', "cleveref").is_some());
        let t = "\\documentclass[a]{article} % \\usepackage{no}\n\\usepackage[x]{pgfplots, bm}";
        let p = packages([t].into_iter());
        for n in ["latex", "article", "bm", "pgfplots", "tikz", "xcolor"] {
            assert!(p.contains(n), "{n}");
        }
        assert!(!p.contains("no"));
    }

    #[test]
    fn snippets_have_what_must_be_given() {
        assert_eq!(snippet("[options]{class}").as_deref(), Some("{$1}"));
        assert_eq!(snippet("{num}{den}").as_deref(), Some("{$1}{$2}"));
        assert_eq!(snippet("[width]"), None);
    }

    #[test]
    fn the_open_environment_is_found() {
        let t = "\\begin{a}\\begin{b}\\end{b} %\\begin{c}\n\\\\\\begin{d*}x";
        assert_eq!(unclosed(t), Some("d*"));
        assert_eq!(unclosed("\\begin{a}\\end{a}"), None);
        assert_eq!(unclosed("\\begin{a}\\begin{b}\\end{a}"), None);
    }
}
