//! `flashtex count`: how many words a paper has, by section.
//!
//! ```text
//! flashtex count [<main.tex>|<dir>] [--limit N] [--without LIST] [--json] [-q]
//! ```
//!
//! The sources are read, with the files they read (`\input`, `\include`,
//! `\subfile`, `\import`), and nothing is typeset, so no TeX is needed and
//! the answer is there at once. What counts is told in `scan`.
//!
//! Exit status: 0, 1 when there are more words than `--limit`, 2 trouble.

pub(crate) mod scan;

use crate::{fmt, simplified, Project};
use scan::{Asked, Counts, Found, Section};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub const USAGE: &str = "flashtex count [<main.tex>|<dir>] [--limit N] [--without tables,headings,captions,footnotes,abstract,appendix] [--json] [-q]\n         (exit 0: counted, 1: more words than the limit, 2: trouble)";

/// What `--without` can leave out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Without {
    tables: bool,
    headings: bool,
    captions: bool,
    footnotes: bool,
    abstract_: bool,
    appendix: bool,
}

#[derive(Debug, Default, PartialEq)]
struct CountOpts {
    target: Option<PathBuf>,
    limit: Option<usize>,
    without: Without,
    json: bool,
    quiet: bool,
}

impl CountOpts {
    fn parse(args: &[String]) -> Result<CountOpts, String> {
        let mut o = CountOpts::default();
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--limit" => {
                    i += 1;
                    // (`8,000`, as calls for papers have it)
                    let n = args.get(i).map(|n| n.replace([',', '_'], ""));
                    let n = n.and_then(|n| n.parse().ok());
                    o.limit = Some(n.ok_or("--limit needs a number of words")?);
                }
                "--without" => {
                    i += 1;
                    let list = args.get(i).ok_or("--without needs a list")?;
                    for w in list.split(',') {
                        *match w.trim() {
                            "tables" => &mut o.without.tables,
                            "headings" => &mut o.without.headings,
                            "captions" => &mut o.without.captions,
                            "footnotes" => &mut o.without.footnotes,
                            "abstract" => &mut o.without.abstract_,
                            "appendix" => &mut o.without.appendix,
                            w => return Err(format!(
                                "--without {w:?}: it is one or more of tables, headings, captions, footnotes, abstract and appendix"
                            )),
                        } = true;
                    }
                }
                "--json" => o.json = true,
                "-q" | "--quiet" => o.quiet = true,
                a if a.starts_with('-') => return Err(format!("unknown option {a}")),
                a if o.target.is_some() => {
                    return Err(format!("one main file or directory, not also {a}"))
                }
                a => o.target = Some(a.into()),
            }
            i += 1;
        }
        Ok(o)
    }
}

/// `flashtex count …`.
pub fn run(args: &[String]) -> ExitCode {
    let o = match CountOpts::parse(args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("flashtex: {e}\nusage: {USAGE}");
            return ExitCode::from(2);
        }
    };
    let project = match Project::resolve(o.target.as_deref()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("flashtex: {e}");
            return ExitCode::from(2);
        }
    };
    let found = match count(&project) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("flashtex: {e}");
            return ExitCode::from(2);
        }
    };
    for (file, line, name) in &found.missing {
        let by = &found.files[*file];
        eprintln!("flashtex: {by}:{line}: {name} is not counted: it cannot be read");
    }
    let words = left(&found, o.without);
    if o.json {
        println!("{}", json(&found, words));
    } else if o.quiet {
        println!("{words}");
    } else {
        print!("{}", table(&found, words, o.without));
    }
    match o.limit {
        Some(n) if words > n => {
            if !o.json && !o.quiet {
                println!("{} more than {}.", grouped(words - n), grouped(n));
            }
            ExitCode::from(1)
        }
        Some(n) => {
            if !o.json && !o.quiet {
                println!("{} left of {}.", grouped(n - words), grouped(n));
            }
            ExitCode::SUCCESS
        }
        None => ExitCode::SUCCESS,
    }
}

/// Counts a paper.
fn count(project: &Project) -> Result<Found, String> {
    let main = project.root.join(&project.main);
    let src = std::fs::read(&main).map_err(|e| format!("{}: {e}", main.display()))?;
    let root = &project.root;
    let mut read = |a: &Asked| file(root, a);
    Ok(scan::count(
        &project.main,
        &src,
        fmt::learn_near(&main),
        Some(&mut read),
    ))
}

/// The file another asks for, as TeX finds it: `name.tex`, then `name`,
/// from the paper's folder (`\import`'s from its own, and so what is in it).
fn file(root: &Path, a: &Asked) -> Option<(String, Vec<u8>)> {
    let asker = root.join(a.by).parent()?.to_path_buf();
    let folders = match (a.folder, a.from_asker) {
        (Some(f), true) => vec![asker.join(f)],
        (Some(f), false) => vec![root.join(f)],
        (None, _) => vec![root.to_path_buf(), asker],
    };
    for d in folders {
        for end in [".tex", ""] {
            let p = d.join(format!("{}{end}", a.name));
            if !p.is_file() {
                continue;
            }
            let Ok(p) = std::fs::canonicalize(&p).map(simplified) else {
                continue;
            };
            let name = p.strip_prefix(root).unwrap_or(&p);
            let name = name.to_string_lossy().replace('\\', "/");
            // Drawings and bibliographies are no text.
            let kind = p.extension().unwrap_or_default().to_string_lossy();
            let kind = kind.to_ascii_lowercase();
            if [
                "tikz", "pgf", "pdf_tex", "pdf_t", "eps_tex", "pstex_t", "bbl", "sty", "cls",
            ]
            .contains(&kind.as_str())
            {
                return Some((name, Vec::new()));
            }
            return Some((name, std::fs::read(&p).ok()?));
        }
    }
    None
}

/// The words of these counts without those that are not wanted.
fn wanted(c: &Counts, w: Without) -> usize {
    c.text
        + if w.tables { 0 } else { c.tables }
        + if w.headings { 0 } else { c.headings }
        + if w.captions { 0 } else { c.captions }
        + if w.footnotes { 0 } else { c.footnotes }
}

fn left(f: &Found, w: Without) -> usize {
    let mut n = wanted(&f.total, w);
    if w.appendix {
        n -= wanted(&f.appendix, w);
    }
    if w.abstract_ {
        n = n.saturating_sub(wanted(&f.abstract_, w));
    }
    n
}

/// Each section's words with those of the sections in it.
pub(crate) fn with_inside(sections: &[Section]) -> Vec<Counts> {
    let mut out: Vec<Counts> = sections.iter().map(|s| s.counts).collect();
    for (i, s) in sections.iter().enumerate() {
        for inner in sections[i + 1..].iter().take_while(|n| n.level > s.level) {
            out[i].add(&inner.counts);
        }
    }
    out
}

/// `12,345`
pub(crate) fn grouped(n: usize) -> String {
    let d = n.to_string();
    let mut out = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn table(f: &Found, words: usize, w: Without) -> String {
    let mut rows: Vec<(String, String)> = vec![(grouped(words), "words".into())];
    let all = &f.total;
    // (one kind of words is all of them)
    if words != all.text {
        rows.push((grouped(all.text), "  in the text".into()));
        for (n, what, out) in [
            (all.tables, "in tables", w.tables),
            (all.headings, "in headings", w.headings),
            (all.captions, "in captions", w.captions),
            (all.footnotes, "in footnotes", w.footnotes),
        ] {
            if n > 0 {
                let out = if out { " (left out)" } else { "" };
                rows.push((grouped(n), format!("  {what}{out}")));
            }
        }
    }
    let among = |out: bool| if out { "left out" } else { "of these" };
    if f.abstract_.words() > 0 {
        let how = among(w.abstract_);
        rows.push((
            grouped(f.abstract_.words()),
            format!("in the abstract ({how})"),
        ));
    }
    if f.appendix.words() > 0 {
        let how = among(w.appendix);
        rows.push((
            grouped(f.appendix.words()),
            format!("in the appendix ({how})"),
        ));
    }
    let formulas = all.formulas + all.displayed;
    if formulas > 0 {
        let what = if formulas == 1 { "formula" } else { "formulas" };
        let on_lines = match all.displayed {
            0 => String::new(),
            n => format!(", {} on lines of their own", grouped(n)),
        };
        rows.push((grouped(formulas), format!("{what}{on_lines}")));
    }
    let top = f.sections.iter().map(|s| s.level).min().unwrap_or(0);
    let sections: Vec<(String, String)> = (f.sections.iter().zip(with_inside(&f.sections)))
        .map(|(s, c)| {
            let inside = "  ".repeat(s.level - top);
            (grouped(wanted(&c, w)), format!("{inside}{}", s.title))
        })
        .collect();
    let wide = (rows.iter().chain(&sections))
        .map(|r| r.0.len())
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    for (n, what) in rows {
        out.push_str(&format!("{n:>wide$}  {what}\n"));
    }
    if !sections.is_empty() {
        out.push('\n');
    }
    for (n, what) in sections {
        out.push_str(&format!("{n:>wide$}  {what}\n"));
    }
    out
}

fn quoted(s: &str) -> String {
    let mut out = String::new();
    flashtex_display_list::json::write_str(&mut out, s);
    out
}

fn json(f: &Found, words: usize) -> String {
    let counts = |c: &Counts| {
        format!(
            "\"text\":{},\"tables\":{},\"headings\":{},\"captions\":{},\"footnotes\":{},\"formulas\":{},\"displayed\":{}",
            c.text, c.tables, c.headings, c.captions, c.footnotes, c.formulas, c.displayed
        )
    };
    let sections: Vec<String> = (f.sections.iter().zip(with_inside(&f.sections)))
        .map(|(s, c)| {
            format!(
                "{{\"title\":{},\"level\":{},\"file\":{},\"line\":{},\"words\":{},{},\"appendix\":{}}}",
                quoted(&s.title),
                s.level,
                quoted(&f.files[s.file]),
                s.line,
                c.words(),
                counts(&c),
                s.appendix
            )
        })
        .collect();
    let files: Vec<String> = f.files.iter().map(|n| quoted(n)).collect();
    format!(
        "{{\"words\":{words},{},\"abstract\":{},\"appendix\":{},\"sections\":[{}],\"files\":[{}]}}",
        counts(&f.total),
        f.abstract_.words(),
        f.appendix.words(),
        sections.join(","),
        files.join(",")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        let a = |s: &str| -> Vec<String> { s.split_whitespace().map(String::from).collect() };
        let o = CountOpts::parse(&a("p --limit 8,000 --without captions,appendix --json")).unwrap();
        assert_eq!(
            (o.limit, o.json, o.target),
            (Some(8000), true, Some("p".into()))
        );
        assert!(o.without.captions && o.without.appendix && !o.without.headings);
        for bad in [
            "--limit",
            "--limit x",
            "--limit -1",
            "--without",
            "--without x",
            "a b",
            "--no",
        ] {
            assert!(CountOpts::parse(&a(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_section_has_those_in_it() {
        let s = |level, text| Section {
            level,
            title: String::new(),
            file: 0,
            at: 0,
            line: 1,
            counts: Counts {
                text,
                ..Counts::default()
            },
            appendix: false,
        };
        let all = with_inside(&[s(2, 1), s(3, 10), s(4, 100), s(3, 1000), s(2, 5)]);
        let all: Vec<usize> = all.iter().map(Counts::words).collect();
        assert_eq!(all, [1111, 110, 100, 1000, 5]);
    }

    #[test]
    fn numbers_are_grouped() {
        for (n, t) in [
            (0, "0"),
            (999, "999"),
            (1000, "1,000"),
            (1234567, "1,234,567"),
        ] {
            assert_eq!(grouped(n), t);
        }
    }
}
