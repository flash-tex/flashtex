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

/// Where a line's comment starts.
pub fn comment(line: &str) -> Option<usize> {
    let b = line.as_bytes();
    (0..b.len()).find(|&i| {
        b[i] == b'%' && b[..i].iter().rev().take_while(|c| **c == b'\\').count() % 2 == 0
    })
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
