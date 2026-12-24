//! `flashtex fmt`: LaTeX sources laid out evenly, without changing what is
//! typeset.
//!
//! ```text
//! flashtex fmt [FILE|DIR]... [--check] [--indent N|tab] [-q]
//! flashtex fmt -                 (from standard input, to standard output)
//! ```
//!
//! Only white space that TeX does not read is changed: that at the start and
//! the end of a line, and blank lines after the first. Lines are never broken
//! or joined. A line is as deep as the Mac app's Re-indent Document makes it
//! (`EditorIndentation.swift`): one step in an environment other than
//! `document` and in a group left open, and one more after an `\item`.
//!
//! Text that is taken as it stands is left so, from the end of its `\begin`'s
//! line to its `\end`'s line, that one too: a space before `\end{verbatim}`
//! is one more line on the page. What makes such text (`\lstnewenvironment`)
//! is looked for in the files beside a file as well. A file that gives spaces
//! another meaning is left alone.
//!
//! A `.bib` file is laid out too (`bib::layout`), when it is named: not with
//! its folder, as Zotero and others write theirs anew in their own way.

use crate::bib::layout;
use crate::pack::strip::{braced, end_of, find_all, line_end, literal, Rules};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub const USAGE: &str = "flashtex fmt [FILE|DIR]... [--check] [--indent N|tab] [-q]   (- : standard input to standard output)";

/// White space to change: what is between two bytes, and what to have there.
#[derive(Debug, Clone, PartialEq)]
pub struct Edit {
    pub from: usize,
    pub to: usize,
    pub text: String,
}

/// More environments whose text is not TeX's to read, or is by lines.
const AS_IT_STANDS: &[&str] = &[
    "listing",
    "verbatimtab",
    "verbatimwrite",
    "spverbatim",
    "codeexample",
    "LTXexample",
    "SideBySideExample",
    "Example",
    "CenterExample",
    "PSTexample",
    "lilypond",
    "markdown",
    "gnuplot",
    "sageblock",
    "sagesilent",
    "sageverbatim",
    "sageexample",
    "pycode",
    "pyblock",
    "pyverbatim",
    "pyconsole",
    "pysub",
    "sympycode",
    "sympyblock",
    "pylabcode",
    "pylabblock",
];

/// What a file says that makes its spaces mean something.
const SPACES_COUNT: &[&str] = &[
    "\\obeyspaces",
    "\\catcode`\\ ",
    "\\catcode` ",
    "\\catcode32",
    "\\catcode 32",
    "\\catcode`\\^^I",
    "\\@makeother\\ ",
    "\\char_set_catcode_other:N \\ ",
];

/// What to change in `src`; None: its spaces mean something, or `%` does.
pub fn edits(src: &[u8], rules: &Rules, step: &str) -> Option<Vec<Edit>> {
    let lone_cr =
        (src.iter().enumerate()).any(|(i, b)| *b == b'\r' && src.get(i + 1) != Some(&b'\n'));
    if lone_cr || Rules::changes_percent(src) {
        return None;
    }
    if (SPACES_COUNT.iter()).any(|c| !find_all(src, c.as_bytes()).is_empty()) {
        return None;
    }
    let mut out: Vec<Edit> = vec![];
    let mut edit = |from: usize, to: usize, text: &str| {
        if &src[from..to] != text.as_bytes() {
            out.push(Edit {
                from,
                to,
                text: text.into(),
            });
        }
    };
    let crlf = !find_all(src, b"\r\n").is_empty();
    let (mut depth, mut item, mut blank) = (0usize, false, false);
    let mut i = 0;
    while i < src.len() {
        let start = i + spaces(&src[i..]);
        let end = line_end(src, i);
        if start >= end {
            let next = after(src, end);
            match (blank, next == end) {
                // (spaces at the very end, after the last line's end)
                (_, true) => edit(i, end, ""),
                (true, _) => edit(i, next, ""),
                (false, _) => edit(i, end, ""),
            }
            blank = true;
            i = next;
            continue;
        }
        blank = false;
        let l = scan(src, start, rules);
        let here = depth.saturating_sub(l.closes_first);
        let more = item && !l.item && !l.ends && l.opens == 0 && !l.kept;
        edit(i, start, &step.repeat(here + usize::from(more)));
        depth = (depth + l.opens).saturating_sub(l.closes);
        if l.item {
            item = true;
        } else if l.ends || l.opens > 0 || l.kept {
            item = false;
        }
        if l.last {
            break;
        }
        // (`\ ` at the end of a line stays one)
        let tail = src[start..l.end]
            .iter()
            .rposition(|b| !matches!(b, b' ' | b'\t'))
            .map_or(start, |n| start + n + 1);
        let slashes = src[start..tail].iter().rev().take_while(|b| **b == b'\\');
        if tail < l.end && slashes.count() % 2 == 1 {
            edit(tail, l.end, " ");
        } else {
            edit(tail, l.end, "");
        }
        i = after(src, l.end);
        if i == l.end {
            edit(i, i, if crlf { "\r\n" } else { "\n" });
        }
    }
    Some(out)
}

/// `src` with its white space changed.
pub fn apply(src: &[u8], edits: &[Edit]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len());
    let mut at = 0;
    for e in edits {
        out.extend(&src[at..e.from]);
        out.extend(e.text.as_bytes());
        at = e.to;
    }
    out.extend(&src[at..]);
    out
}

fn spaces(b: &[u8]) -> usize {
    b.iter().take_while(|b| matches!(b, b' ' | b'\t')).count()
}

/// Past the line end at `end`.
fn after(src: &[u8], end: usize) -> usize {
    match src.get(end) {
        Some(b'\r') => end + 2,
        Some(_) => end + 1,
        None => end,
    }
}

/// What a line has to say on how deep it and the next are.
#[derive(Debug, Default)]
struct Line {
    opens: usize,
    closes: usize,
    /// Of `closes`, those before anything else.
    closes_first: usize,
    item: bool,
    /// It has an `\end`.
    ends: bool,
    /// It has text that is kept as it stands.
    kept: bool,
    /// Nothing after it is looked at: `\end{document}`, or text with no end.
    last: bool,
    /// Where it ends: with such text, the line that ends on.
    end: usize,
}

fn scan(src: &[u8], start: usize, rules: &Rules) -> Line {
    let mut l = Line {
        end: line_end(src, start),
        ..Line::default()
    };
    let mut first = true;
    let mut i = start;
    while i < l.end {
        let b = src[i];
        i += 1;
        match b {
            b' ' | b'\t' => continue,
            b'%' => break,
            b'{' => l.opens += 1,
            b'}' => {
                l.closes += 1;
                l.closes_first += usize::from(first);
                continue;
            }
            b'\\' => {
                let word = src[i..]
                    .iter()
                    .take_while(|b| b.is_ascii_alphabetic() || **b == b'@')
                    .count();
                let end = i + word;
                let mut kept = None;
                match &src[i..end] {
                    b"" => i += 1,
                    b"item" => l.item |= first,
                    b"verb" | b"Verb" | b"lstinline" | b"mintinline" | b"SaveVerb" | b"url"
                    | b"path" | b"nolinkurl" | b"href" => kept = literal(src, i, end),
                    b"begin" => {
                        if let Some((name, body)) = braced(src, end) {
                            if stands(rules, name) {
                                l.kept = true;
                                kept = end_of(src, body, name);
                                if kept.is_none() {
                                    l.last = true;
                                    return l;
                                }
                            } else {
                                l.opens += usize::from(name != b"document");
                                kept = Some(body);
                            }
                        }
                    }
                    b"end" => {
                        if let Some((name, past)) = braced(src, end) {
                            l.ends = true;
                            kept = Some(past);
                            if name == b"document" {
                                l.last = true;
                                return l;
                            }
                            // (one whose `\begin` is not here opened nothing)
                            if !stands(rules, name) {
                                l.closes += 1;
                                l.closes_first += usize::from(first);
                                i = past;
                                l.end = l.end.max(line_end(src, i));
                                continue;
                            }
                        }
                    }
                    _ => {}
                }
                i = kept.unwrap_or(i.max(end));
                if i > l.end {
                    l.end = line_end(src, i);
                }
            }
            _ => {}
        }
        first = false;
    }
    l
}

fn stands(rules: &Rules, name: &[u8]) -> bool {
    let plain = name.strip_suffix(b"*").unwrap_or(name);
    rules.is_verbatim(name) || AS_IT_STANDS.iter().any(|v| v.as_bytes() == plain)
}

/// Whether a file is LaTeX by its name.
pub fn is_latex(f: &Path) -> bool {
    let ours = ["tex", "ltx", "sty", "cls", "def", "clo", "tikz"];
    (f.extension().and_then(|e| e.to_str()))
        .is_some_and(|e| ours.contains(&e.to_ascii_lowercase().as_str()))
}

/// Whether a file is a database of BibTeX's by its name.
pub fn is_bib(f: &Path) -> bool {
    f.extension().is_some_and(|e| e.eq_ignore_ascii_case("bib"))
}

/// What the files beside `f`, and in the folder above, say on text that is
/// kept.
pub fn learn_near(f: &Path) -> Rules {
    match f.parent() {
        Some(d) => learn(&[d, d.parent().unwrap_or(d)]),
        None => Rules::default(),
    }
}

fn learn(dirs: &[&Path]) -> Rules {
    let mut rules = Rules::default();
    for d in dirs {
        let Ok(list) = std::fs::read_dir(d) else {
            continue;
        };
        for f in list.flatten().map(|f| f.path()) {
            if is_latex(&f) && f.is_file() {
                if let Ok(t) = std::fs::read(&f) {
                    rules.learn(&t);
                }
            }
        }
    }
    rules
}

#[derive(Debug, PartialEq)]
struct FmtOpts {
    what: Vec<PathBuf>,
    check: bool,
    step: String,
    quiet: bool,
}

impl FmtOpts {
    fn parse(args: &[String]) -> Result<FmtOpts, String> {
        let mut o = FmtOpts {
            what: vec![],
            check: false,
            step: "  ".into(),
            quiet: false,
        };
        let mut args = args.iter();
        while let Some(a) = args.next() {
            match a.as_str() {
                "--check" => o.check = true,
                "-q" | "--quiet" => o.quiet = true,
                "--indent" => {
                    let why = "--indent needs a number of spaces, 0 to 16, or tab";
                    o.step = match args.next().ok_or(why)?.as_str() {
                        "tab" => "\t".into(),
                        n => match n.parse() {
                            Ok(n) if n <= 16 => " ".repeat(n),
                            _ => return Err(why.into()),
                        },
                    }
                }
                a if a.starts_with('-') && a != "-" => return Err(format!("unknown option {a}")),
                a => o.what.push(a.into()),
            }
        }
        if o.what.len() > 1 && o.what.iter().any(|w| w.as_os_str() == "-") {
            return Err("- goes alone".into());
        }
        if o.what.is_empty() {
            o.what.push(".".into());
        }
        Ok(o)
    }
}

/// `flashtex fmt …`: 0 when done, or when `--check` finds nothing to do; 1
/// when it finds something; 2 for trouble.
pub fn run(args: &[String]) -> ExitCode {
    let o = match FmtOpts::parse(args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("flashtex: {e}\nusage: {USAGE}");
            return ExitCode::from(2);
        }
    };
    let done = if o.what[0].as_os_str() == "-" {
        filter(&o)
    } else {
        files(&o)
    };
    match done {
        Ok(true) if o.check => ExitCode::from(1),
        Ok(_) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("flashtex: {e}");
            ExitCode::from(2)
        }
    }
}

/// Standard input to standard output; whether anything was to change.
fn filter(o: &FmtOpts) -> Result<bool, String> {
    let mut src = vec![];
    (std::io::stdin().read_to_end(&mut src)).map_err(|e| format!("standard input: {e}"))?;
    let mut rules = learn(&[Path::new(".")]);
    rules.learn(&src);
    let edits = edits(&src, &rules, &o.step).unwrap_or_default();
    if !o.check {
        let mut out = std::io::stdout().lock();
        (out.write_all(&apply(&src, &edits))
            .and_then(|()| out.flush()))
        .map_err(|e| format!("standard output: {e}"))?;
    }
    Ok(!edits.is_empty())
}

fn files(o: &FmtOpts) -> Result<bool, String> {
    let mut all = vec![];
    for w in &o.what {
        let kind = std::fs::metadata(w).map_err(|e| format!("{}: {e}", w.display()))?;
        if kind.is_dir() {
            gather(w, &mut all)?;
        } else if is_latex(w) || is_bib(w) {
            all.push(w.clone());
        } else {
            return Err(format!("{}: not a LaTeX or .bib file", w.display()));
        }
    }
    all.sort();
    all.dedup();
    if all.is_empty() {
        return Err("no .tex file there".into());
    }
    // (read before anything is written)
    let mut near: BTreeMap<PathBuf, Rules> = BTreeMap::new();
    let mut made = vec![];
    let mut left = 0;
    for f in &all {
        let at = |e| format!("{}: {e}", f.display());
        let src = std::fs::read(f).map_err(at)?;
        if is_bib(f) {
            let edits = layout::edits(&src, &o.step);
            if !edits.is_empty() {
                made.push((f, apply(&src, &edits)));
            }
            continue;
        }
        let real = std::fs::canonicalize(f).map_err(at)?;
        let dir = real.parent().map(Path::to_path_buf).unwrap_or_default();
        let rules = near.entry(dir).or_insert_with(|| learn_near(&real));
        match edits(&src, rules, &o.step) {
            None => {
                left += 1;
                if !o.quiet {
                    eprintln!(
                        "flashtex: {}: left alone: it changes what a space or a % means",
                        f.display()
                    );
                }
            }
            Some(e) if !e.is_empty() => made.push((f, apply(&src, &e))),
            Some(_) => {}
        }
    }
    for (f, text) in &made {
        if !o.check {
            replace(f, text).map_err(|e| format!("{}: {e}", f.display()))?;
        }
        if !o.quiet {
            println!("{}", f.display());
        }
    }
    if !o.quiet {
        let plural = |n: usize| format!("{n} file{}", if n == 1 { "" } else { "s" });
        let same = all.len() - made.len() - left;
        let what = if o.check { "to format" } else { "formatted" };
        eprintln!(
            "flashtex: {} {what}, {same} already right",
            plural(made.len())
        );
    }
    Ok(!made.is_empty())
}

/// The `.tex` files under `dir`, but not in hidden folders or through links.
fn gather(dir: &Path, all: &mut Vec<PathBuf>) -> Result<(), String> {
    let at = |e| format!("{}: {e}", dir.display());
    for f in std::fs::read_dir(dir).map_err(at)? {
        let f = f.map_err(at)?;
        let (kind, name) = (f.file_type().map_err(at)?, f.file_name());
        let name = name.to_string_lossy();
        let path = match dir == Path::new(".") {
            true => PathBuf::from(f.file_name()),
            false => f.path(),
        };
        if kind.is_dir() && !name.starts_with('.') {
            gather(&path, all)?;
        } else if kind.is_file() && name.ends_with(".tex") && !name.starts_with('.') {
            all.push(path);
        }
    }
    Ok(())
}

/// The file with `text` in it, whole or not at all; a link stays one.
fn replace(f: &Path, text: &[u8]) -> std::io::Result<()> {
    let real = std::fs::canonicalize(f)?;
    let kind = std::fs::metadata(&real)?;
    if kind.permissions().readonly() {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let mut name = std::ffi::OsString::from(".");
    name.push(real.file_name().unwrap_or_default());
    name.push(format!(".{}.fmt", std::process::id()));
    let new = real.with_file_name(name);
    let done = (|| {
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&new)?;
        out.write_all(text)?;
        out.set_permissions(kind.permissions())?;
        out.sync_all()?;
        drop(out);
        std::fs::rename(&new, &real)
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    fn formatted(src: &str) -> String {
        let mut rules = Rules::default();
        rules.learn(src.as_bytes());
        let edits = edits(src.as_bytes(), &rules, "  ").unwrap();
        for e in &edits {
            let old = &src.as_bytes()[e.from..e.to];
            assert!(old.iter().all(u8::is_ascii_whitespace), "{e:?}");
            assert!(e.text.bytes().all(|b| b.is_ascii_whitespace()), "{e:?}");
        }
        String::from_utf8(apply(src.as_bytes(), &edits)).unwrap()
    }

    fn gives(src: &str, want: &str) {
        assert_eq!(formatted(src), want, "{src:?}");
        assert_eq!(formatted(want), want, "again: {src:?}");
    }

    #[test]
    fn environments_groups_and_items_are_steps() {
        gives(
            "\\begin{document}\n   Text.\n\\begin{itemize}\n\\item one\nmore\n\n\
             \\begin{enumerate}\n\\item two\n\\end{enumerate}\n\\item three\n\\end{itemize}\n\
             \\end{document}\n  kept  \n",
            "\\begin{document}\nText.\n\\begin{itemize}\n  \\item one\n    more\n\n  \
             \\begin{enumerate}\n    \\item two\n  \\end{enumerate}\n  \\item three\n\\end{itemize}\n\
             \\end{document}\n  kept  \n",
        );
        gives(
            "\\newcommand{\\a}[1]{%\n#1 \\{ \\% { %}\n}}\n\tb",
            "\\newcommand{\\a}[1]{%\n  #1 \\{ \\% { %}\n}}\nb\n",
        );
        gives("}\n\\end{x}\na\n", "}\n\\end{x}\na\n");
    }

    #[test]
    fn blank_lines_and_ends_of_lines_are_tidied() {
        gives("a  \n \t\n\n\nb\t\n\n\n", "a\n\nb\n\n");
        gives("a \r\n\r\n \r\nb", "a\r\n\r\nb\r\n");
        gives("a\\ \t\nb\\\\ \nc\n  ", "a\\ \nb\\\\\nc\n");
        gives("% a  \n   %b", "% a\n%b\n");
        gives("", "");
    }

    #[test]
    fn text_that_stands_is_kept() {
        let body = "\n   a  \n\n\n b\n   \\end";
        for name in ["verbatim", "lstlisting", "comment", "pycode", "alltt"] {
            gives(
                &format!("\\begin{{x}}\n\\begin{{{name}}} {body}{{{name}}}  \nc\n\\end{{x}}\n"),
                &format!("\\begin{{x}}\n  \\begin{{{name}}} {body}{{{name}}}\n  c\n\\end{{x}}\n"),
            );
        }
        for made in [
            "\\lstnewenvironment{code}{}{}",
            "\\newenvironment{code}{\\small\\verbatim}{\\endverbatim}",
            "\\NewTCBListing{code}{}{}",
        ] {
            let src = format!("{made}\n\\begin{{code}}\n  a  \n\\end{{code}}\n");
            gives(&src, &src);
        }
        // a verbatim with no end here
        gives("\\begin{verbatim}\n  a  ", "\\begin{verbatim}\n  a  ");
        gives(
            "\\verb|{%| \\url{a%{}} {\nb\n}\n",
            "\\verb|{%| \\url{a%{}} {\n  b\n}\n",
        );
    }

    #[test]
    fn a_file_whose_spaces_count_is_left_alone() {
        for src in [
            "{\\obeyspaces a  b}",
            "\\catcode`\\ =12",
            "\\catcode`\\%=12",
            "a\rb",
        ] {
            assert_eq!(edits(src.as_bytes(), &Rules::default(), "  "), None);
        }
    }

    #[test]
    fn options() {
        let parse =
            |a: &[&str]| FmtOpts::parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(parse(&[]).unwrap().what, [PathBuf::from(".")]);
        let o = parse(&["a.tex", "--indent", "tab", "--check", "b"]).unwrap();
        assert_eq!((o.step.as_str(), o.check, o.what.len()), ("\t", true, 2));
        assert_eq!(parse(&["--indent", "4", "-"]).unwrap().step, "    ");
        for bad in [
            &["--indent"][..],
            &["--indent", "x"],
            &["-", "a"],
            &["--chek"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }
}
