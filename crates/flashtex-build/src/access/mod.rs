//! `flashtex accessible`: the paper as a PDF that a screen reader can read.
//!
//! ```text
//! flashtex accessible [<main.tex>|<dir>] [-o out.pdf] [--lang TAG]
//!                     [--title TITLE] [--header-rows N] [--standard ua-1|ua-2]
//!                     [--json] [--no-tools] [--host PATH]
//!                     [--mode classic|unicode] [-q]
//! ```
//!
//! LaTeX (of TeX Live 2025 and later) can write a tagged PDF, in which
//! headings, lists, tables, formulas and pictures are named as what they
//! are, when the paper opens with `\DocumentMetadata{tagging=on,…}`. This
//! typesets the paper so, from a private copy of its folder: the paper
//! itself is not changed. Then:
//!
//! 1. the lines TeX draws, which LaTeX leaves without a tag, are marked as
//!    decoration (`pdf::mark`);
//! 2. what only the author can give is listed: a title, a description for
//!    each picture, which cells of a table are its headings, headings that
//!    skip a level, fonts whose characters cannot be told, text too pale to
//!    read easily (`contrast.rs`).
//!
//! The PDF goes to `-o`, else `<job>-accessible.pdf` next to the main file.
//! Exit status: 0 nothing left to do, 1 something for the author, 2 trouble.

mod contrast;
mod language;
pub(crate) mod pdf;

use crate::diff::overlay;
use crate::pack::{strip::Rules, typeset, Typeset};
use crate::proofread::source::{self, bracket, find, mask};
use crate::proofread::{files, pdf as shown, quoted};
use crate::{declares_class, is_error, progress, relative, Opts, Project, Session, WorkDir};
use flashtex_display_list::diag::Diag;
use pdf::Left;
use progress::Progress;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub const USAGE: &str = "flashtex accessible [<main.tex>|<dir>] [-o out.pdf] [--lang TAG] [--title TITLE] [--header-rows N] [--standard ua-1|ua-2] [--json] [--no-tools] [--host PATH] [--mode classic|unicode] [--overlay LIST] [--progress] [-q]\n         (exit 0: nothing left to do, 1: something for the author, 2: trouble)";

const METADATA: &str = "\\DocumentMetadata";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Error,
    Title,
    Picture,
    Heading,
    Table,
    Untagged,
    NotEmbedded,
    MuteFont,
    Faint,
}

impl Kind {
    /// The name in `--json`.
    fn name(self) -> &'static str {
        match self {
            Kind::Error => "error",
            Kind::Title => "no-title",
            Kind::Picture => "no-description",
            Kind::Heading => "heading-level",
            Kind::Table => "table-headings",
            Kind::Untagged => "untagged",
            Kind::NotEmbedded => "font-not-embedded",
            Kind::MuteFont => "font-without-text",
            Kind::Faint => "low-contrast",
        }
    }
}

/// One thing for the author to do.
#[derive(Clone, Debug, PartialEq)]
struct Finding {
    kind: Kind,
    message: String,
    /// The project's file, and the line in it (from 1).
    file: Option<String>,
    line: Option<usize>,
    /// The PDF's page (from 1).
    page: Option<usize>,
}

impl Finding {
    fn on(kind: Kind, page: Option<usize>, message: String) -> Finding {
        Finding {
            kind,
            message,
            file: None,
            line: None,
            page,
        }
    }

    fn line(&self) -> String {
        let at = match (&self.file, self.line, self.page) {
            (Some(f), Some(l), _) => format!("{f}:{l}: "),
            (Some(f), None, _) => format!("{f}: "),
            (None, _, Some(p)) => format!("page {p}: "),
            _ => String::new(),
        };
        format!("{at}{}", self.message)
    }

    fn json(&self) -> String {
        let mut s = format!(
            "{{\"kind\":{},\"message\":{}",
            quoted(self.kind.name()),
            quoted(&self.message)
        );
        if let Some(f) = &self.file {
            s.push_str(&format!(",\"file\":{}", quoted(f)));
        }
        if let Some(l) = self.line {
            s.push_str(&format!(",\"line\":{l}"));
        }
        if let Some(p) = self.page {
            s.push_str(&format!(",\"page\":{p}"));
        }
        s.push('}');
        s
    }
}

#[derive(Debug, Default)]
pub(crate) struct AccessOpts {
    pub build: Opts,
    pub lang: Option<String>,
    pub title: Option<String>,
    header_rows: usize,
    /// PDF/UA-2, for PDF 2.0; else PDF/UA-1.
    two: bool,
    /// `--overlay LIST`: files of the project replaced, as `diff` has it.
    pub overlay: Option<PathBuf>,
    /// `--progress`: a line on stderr when a stage begins, which names this
    /// command.
    pub stages: Option<&'static str>,
}

/// `--lang`'s value.
pub(crate) fn language_tag(v: &str) -> Result<String, String> {
    let part = |p: &str| (1..=8).contains(&p.len()) && p.bytes().all(|c| c.is_ascii_alphanumeric());
    match v.len() >= 2 && v.split('-').all(part) {
        true => Ok(v.into()),
        false => Err(format!("--lang: {v:?} is no language tag, like en-GB")),
    }
}

impl AccessOpts {
    fn parse(args: &[String]) -> Result<AccessOpts, String> {
        let mut o = AccessOpts::default();
        let mut rest = Vec::new();
        let mut i = 0;
        while i < args.len() {
            let v = args.get(i + 1);
            match args[i].as_str() {
                "--lang" => {
                    let v = v.ok_or("--lang needs a language, like en-GB")?;
                    o.lang = Some(language_tag(v)?);
                }
                "--title" => {
                    let v = v.ok_or("--title needs the title")?;
                    if v.trim().is_empty() {
                        return Err("--title needs the title".into());
                    }
                    o.title = Some(v.split_whitespace().collect::<Vec<_>>().join(" "));
                }
                "--header-rows" => {
                    o.header_rows = v
                        .and_then(|n| n.parse().ok())
                        .filter(|n| *n <= 9)
                        .ok_or("--header-rows needs a number, 0 to 9")?;
                }
                "--standard" => {
                    o.two = match v.map(|v| v.to_ascii_lowercase()).as_deref() {
                        Some("ua-1") => false,
                        Some("ua-2") => true,
                        _ => return Err("--standard needs ua-1 or ua-2".into()),
                    }
                }
                "--overlay" => o.overlay = Some(v.ok_or("--overlay needs a list file")?.into()),
                "--progress" => {
                    o.stages = Some("accessible");
                    i += 1;
                    continue;
                }
                "--interval" => return Err("unknown option --interval".into()),
                a => {
                    rest.push(a.to_string());
                    // an option's value is not looked at here
                    if matches!(a, "--host" | "--mode" | "-o" | "--output") {
                        rest.extend(v.cloned());
                        i += 1;
                    }
                    i += 1;
                    continue;
                }
            }
            i += 2;
        }
        o.build = Opts::parse(&rest)?;
        Ok(o)
    }

    fn stage(&self, what: &str) {
        if let Some(command) = self.stages.filter(|_| !self.build.quiet) {
            eprintln!("flashtex: {command}: {what}");
        }
    }

    /// Whether anything that goes into `\DocumentMetadata` is asked for.
    fn sets_metadata(&self) -> bool {
        self.lang.is_some() || self.title.is_some() || self.header_rows > 0 || self.two
    }
}

/// `flashtex accessible …`.
pub fn run(args: &[String]) -> ExitCode {
    let o = match AccessOpts::parse(args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("flashtex: {e}\nusage: {USAGE}");
            return ExitCode::from(2);
        }
    };
    let p = Progress::new(progress::Mode::detect(o.build.progress, o.build.quiet));
    let r = accessible(&o, &p);
    p.end();
    let (found, wrote) = match r {
        Ok(f) => f,
        Err(e) => {
            eprintln!("flashtex: {e}");
            return ExitCode::from(2);
        }
    };
    let lines: Vec<String> = match o.build.json {
        true => found.iter().map(Finding::json).collect(),
        false => together(&found),
    };
    for l in &lines {
        println!("{l}");
    }
    if !o.build.quiet && !o.build.json {
        match lines.len() {
            0 => println!("Nothing left to do that a program can tell."),
            1 => println!("1 thing left to do."),
            n => println!("{n} things left to do."),
        }
    }
    if !o.build.quiet {
        eprintln!("flashtex: {wrote}");
    }
    ExitCode::from(u8::from(!found.is_empty()))
}

/// A line for each finding; what is the same on several pages on one line.
fn together(found: &[Finding]) -> Vec<String> {
    let mut out = Vec::new();
    for (i, f) in found.iter().enumerate() {
        let same = |g: &&Finding| g.message == f.message && g.file.is_none() && g.page.is_some();
        if !same(&f) {
            out.push(f.line());
            continue;
        }
        if found[..i].iter().any(|g| same(&g)) {
            continue;
        }
        let mut pages: Vec<usize> = found.iter().filter(same).filter_map(|f| f.page).collect();
        pages.sort_unstable();
        pages.dedup();
        out.push(match pages.as_slice() {
            [_] => f.line(),
            [first @ .., last] => {
                let first: Vec<String> = first.iter().map(|p| p.to_string()).collect();
                format!("pages {} and {last}: {}", first.join(", "), f.message)
            }
            [] => continue,
        });
    }
    out
}

/// An error in full: LaTeX sets long ones on several lines, each after its
/// package's name in brackets, and says in its help which words it means
/// (`style={nextline}`), on lines of their own.
fn in_full(d: &Diag) -> String {
    let mut s = d.message.trim_end().to_string();
    for l in d.detail.as_deref().unwrap_or("").lines() {
        let Some((_, l)) = l.strip_prefix('(').and_then(|l| l.split_once(')')) else {
            break;
        };
        s = format!("{s} {}", l.trim());
    }
    let mut s = s.trim_end_matches('.').to_string();
    let words: Vec<&str> = (d.help.iter())
        .filter(|h| h.starts_with("  "))
        .map(|h| h.trim())
        .collect();
    if !words.is_empty() {
        s.push_str(&format!(": {}", words.join(", ")));
    }
    s
}

/// Text as LaTeX's source.
fn escaped(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '#' | '$' | '%' | '&' | '_' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            '\\' => out.push_str("\\textbackslash "),
            '~' => out.push_str("\\textasciitilde "),
            '^' => out.push_str("\\textasciicircum "),
            c => out.push(c),
        }
    }
    out
}

/// What a paper may do without LaTeX's tags and not with them, made to work.
/// `\begin{enumerate}[(a)]`, as enumitem's `shortlabels` and the package
/// enumerate have it: the tags come with their own enumitem, which stops
/// there with an error and numbers the list 1., 2. And a `proof` environment
/// of the paper's own: with the tags there is one already.
const MEND: &str = include_str!("mend.tex");

/// What goes before the paper's own first line, on that line, so that the
/// lines keep their numbers.
fn opening(o: &AccessOpts, lang: &str) -> String {
    let standard = if o.two {
        "pdfversion=2.0,pdfstandard=ua-2"
    } else {
        // (said, not left to the default: without it LaTeX of TeX Live 2026
        // loads tagpdf for PDF 2.0, then stops with "The PDF version has
        // changed" and writes a 2.0 file that PDF/UA-1 does not allow)
        "pdfversion=1.7,pdfstandard=ua-1"
    };
    let mut s = format!("{METADATA}{{lang={lang},{standard},tagging=on}}");
    if o.header_rows > 0 {
        let rows: Vec<String> = (1..=o.header_rows).map(|n| n.to_string()).collect();
        s.push_str(&format!(
            "\\AddToHook{{class/after}}{{\\tagpdfsetup{{table/header-rows={{{}}}}}}}",
            rows.join(",")
        ));
    }
    if let Some(t) = &o.title {
        // (hyperref's key; LaTeX knows it without hyperref)
        s.push_str(&format!(
            "\\AddToHook{{begindocument/before}}{{\\csname keys_set:nn\\endcsname{{hyp}}{{pdftitle={{{{{}}}}}}}}}",
            escaped(t)
        ));
    }
    s.extend(MEND.lines());
    s
}

/// Where the first line that is not empty and no comment begins.
fn first_line(text: &[u8]) -> usize {
    let mut at = if text.starts_with(b"\xef\xbb\xbf") {
        3
    } else {
        0
    };
    for l in text[at..].split_inclusive(|c| *c == b'\n') {
        let t = l.trim_ascii_start();
        if !t.is_empty() && t[0] != b'%' {
            break;
        }
        at += l.len();
    }
    at
}

/// A paper typeset with tags.
pub(crate) struct Tagged {
    pub paper: Typeset,
    /// The author's project.
    pub mine: Project,
    /// The one typeset: a private copy of it, or itself.
    pub root: PathBuf,
    /// The language's tag; none: the paper's own `\DocumentMetadata` says it.
    pub lang: Option<String>,
    /// How the language is known, for the user.
    language: String,
    rules: Rules,
    tree: Vec<pdf::Element>,
    /// What the copy and the output are in.
    _kept: (WorkDir, Session),
}

/// Typesets the paper with tags. `more` goes before its first line.
pub(crate) fn tagged(o: &AccessOpts, more: &str, p: &Progress) -> Result<Tagged, String> {
    let mine = Project::resolve(o.build.target.as_deref())?;
    let mut entries = match &o.overlay {
        Some(list) => {
            overlay::parse(&std::fs::read(list).map_err(|e| format!("{}: {e}", list.display()))?)?
        }
        None => Vec::new(),
    };
    let is_main = |e: &overlay::Entry| e.rel == Path::new(&mine.main);
    let at = (entries.iter().find(|e| is_main(e)))
        .map_or_else(|| mine.root.join(&mine.main), |e| e.from.clone());
    let text = std::fs::read(&at).map_err(|e| format!("{}: {e}", at.display()))?;
    let mut rules = Rules::default();
    rules.learn(&text);
    let plain = mask(&text, &rules, false);
    let mut build = o.build.clone();
    let (mut language, mut lang) = (String::new(), None);
    let copy = WorkDir::new()?;
    let own = !find(&plain, METADATA.as_bytes()).is_empty();
    let mut before = more.to_string();
    if own {
        if o.sets_metadata() {
            return Err(format!(
                "{} has a {METADATA} of its own: say there what --lang, --title, --header-rows and --standard would",
                mine.main
            ));
        }
    } else {
        if !declares_class(&String::from_utf8_lossy(&plain)) {
            return Err(format!("{}: no \\documentclass in it", mine.main));
        }
        let (tag, how) = match (&o.lang, language::of(&plain)) {
            (Some(l), _) => (l.as_str(), ""),
            (None, Some(l)) => (l, ""),
            (None, None) => ("en", " (the paper names none; --lang says another)"),
        };
        language = format!(", language {tag}{how}");
        lang = Some(tag.to_string());
        before.insert_str(0, &opening(o, tag));
    }
    if !before.is_empty() {
        let i = first_line(&text);
        let text = [&text[..i], before.as_bytes(), &text[i..]].concat();
        let from = copy.0.join("main");
        std::fs::write(&from, text).map_err(|e| format!("{}: {e}", from.display()))?;
        entries.retain(|e| !is_main(e));
        entries.push(overlay::Entry {
            rel: PathBuf::from(&mine.main),
            from,
        });
    }
    if !entries.is_empty() {
        build.project = Some(Project {
            root: overlay::shadow(&mine.root, &entries, &copy.0.join("p"))?,
            main: mine.main.clone(),
        });
    }
    o.stage("typesetting");
    let mut s = Session::open(&build, false, p)?;
    let project = s.project.clone();
    let out = s.work.out();
    let paper =
        typeset(&mut s, p, &project.root, &project.main, &out, o.build.tools).map_err(too_large)?;
    if let Some(d) =
        (paper.diags.iter()).find(|d| d.message.contains("not compatible with \\DocumentMetadata"))
    {
        return Err(match d.message.contains("beamer") {
            true => "Beamer's slides cannot be tagged yet; LaTeX's own ltx-talk class can".into(),
            false => d.message.clone(),
        });
    }
    o.stage("reading");
    let tree = pdf::tree(&paper.file);
    if tree.is_empty() {
        let first = paper.errors.first().map(|e| format!(": {e}"));
        return Err(match own {
            true => format!(
                "the PDF has no tags: add tagging=on to {}'s {METADATA}",
                mine.main
            ),
            false => format!(
                "this TeX Live's LaTeX wrote no tags (it takes TeX Live 2025 or later){}",
                first.unwrap_or_default()
            ),
        });
    }
    Ok(Tagged {
        paper,
        mine,
        root: project.root,
        lang,
        language,
        rules,
        tree,
        _kept: (copy, s),
    })
}

/// Why there is no PDF, where it is that TeX's memory is full of tags.
fn too_large(e: String) -> String {
    if !e.contains("[main memory size=") {
        return e;
    }
    format!(
        "{e}\nLaTeX keeps all of a paper's tags until its end, and TeX's memory is too small for \
         those of this one (pdfLaTeX's as well). Its chapters fit: \\includeonly in the paper, \
         one at a time"
    )
}

fn accessible(o: &AccessOpts, p: &Progress) -> Result<(Vec<Finding>, String), String> {
    let t = tagged(o, "", p)?;
    let (paper, mine, language) = (&t.paper, &t.mine, &t.language);
    let pages = pdf::pages(&paper.bytes, &paper.file)?;
    let mut found = reported(paper, &t.root);
    let (sources, _) = files(&t.root, paper);
    for f in &sources {
        found.extend(undescribed(f, &t.rules));
    }
    found.extend(told(paper, &t.tree, &pages.left)?);
    found.extend(faint(contrast::faint(pages.bytes.clone())));
    found.sort_by_key(|f| f.kind);
    let target = (o.build.out.clone())
        .unwrap_or_else(|| mine.root.join(format!("{}-accessible.pdf", mine.jobname())));
    std::fs::write(&target, &pages.bytes).map_err(|e| format!("{}: {e}", target.display()))?;
    Ok((found, format!("wrote {}{language}", target.display())))
}

/// What LaTeX said: its errors, and the pictures without a description.
fn reported(paper: &Typeset, root: &Path) -> Vec<Finding> {
    let mut out: Vec<Finding> = Vec::new();
    for d in &paper.diags {
        let (kind, message) = match missing(&d.message) {
            Some("picture environment") => (
                Kind::Picture,
                "this picture has no description; one can be given in a paper with a \\DocumentMetadata of its own: \\begin{picture}[alt={what it shows}](…)".to_string(),
            ),
            Some(file) => (
                Kind::Picture,
                format!("{file} has no description: \\includegraphics[alt={{what it shows}}]… (or artifact, when it is only decoration)"),
            ),
            None if is_error(d) => (Kind::Error, in_full(d)),
            None => continue,
        };
        let f = Finding {
            kind,
            message,
            file: d.file.as_deref().map(|f| relative(f, root)),
            line: d
                .lines
                .map(|l| l.0)
                .or(d.line)
                .and_then(|l| usize::try_from(l).ok()),
            page: None,
        };
        if !out.contains(&f) {
            out.push(f);
        }
    }
    out
}

/// The picture of tagpdf's "Alternative text for graphic is missing. Using
/// 'plot.png' instead."
fn missing(message: &str) -> Option<&str> {
    let (_, rest) = message.split_once("Alternative text for graphic is missing")?;
    let (_, rest) = rest.split_once('\'')?;
    rest.rsplit_once('\'').map(|(name, _)| name)
}

/// The TikZ pictures that say nothing of what they show. LaTeX does not
/// tell: it reads out their words and leaves out the drawing.
fn undescribed(f: &source::Source, rules: &Rules) -> Vec<Finding> {
    const BEGIN: &str = "\\begin{tikzpicture}";
    let text = mask(&f.text, rules, false);
    find(&text, BEGIN.as_bytes())
        .into_iter()
        .filter(|at| {
            let options = String::from_utf8_lossy(bracket(&text, at + BEGIN.len()).0).into_owned();
            !options.split(',').any(|o| {
                let key = o.split('=').next().unwrap_or("").trim();
                matches!(key, "alt" | "actualtext" | "artifact")
            })
        })
        .map(|at| Finding {
            kind: Kind::Picture,
            message: "this drawing has no description, and only the words in it are read out: \\begin{tikzpicture}[alt={what it shows}]… (or artifact, when it is only decoration)".into(),
            file: Some(f.name.clone()),
            line: Some(1 + f.text[..at].iter().filter(|c| **c == b'\n').count()),
            page: None,
        })
        .collect()
}

/// Text that is hard to read, by its colours: with the same words on each of
/// its pages, for `together`.
fn faint(all: Vec<contrast::Faint>) -> Vec<Finding> {
    (all.iter())
        .map(|f| {
            let first = all.iter().find(|g| g.like(f)).unwrap_or(f);
            Finding::on(Kind::Faint, Some(f.page), f.message(first))
        })
        .collect()
}

/// What the PDF says.
fn told(
    paper: &Typeset,
    tree: &[pdf::Element],
    left: &[(usize, Left)],
) -> Result<Vec<Finding>, String> {
    let mut out = Vec::new();
    let mut say = |kind, page, message: String| out.push(Finding::on(kind, page, message));
    let title = (paper.file.info())
        .and_then(|i| paper.file.get(i, "Title"))
        .is_some_and(|t| matches!(t, flashtex_pdf::reader::Obj::String(s) if s.len() > 2));
    if !title {
        say(
            Kind::Title,
            None,
            "the PDF has no title, which is what a reader hears first: \\title{…} and \\maketitle give it one, or --title".into(),
        );
    }
    for (page, level, before) in pdf::skips(tree) {
        let message = match before {
            0 => format!("the first heading is of level {level}: the first should be of the highest (\\section; \\chapter in a report or a book)"),
            b => format!("a heading of level {level} right after one of level {b}: a reader who goes by headings looks for the missing one"),
        };
        say(Kind::Heading, page, message);
    }
    for page in pdf::bare_tables(tree) {
        say(
            Kind::Table,
            page,
            "nothing says which cells of this table are its headings: --header-rows 1 when each table's first row is".into(),
        );
    }
    for &(page, what) in left {
        let what = match what {
            Left::Text => "text",
            Left::Picture => "a picture",
            Left::Drawing => "a drawing",
        };
        say(
            Kind::Untagged,
            Some(page),
            format!("LaTeX left {what} without a tag, so it is not read out: a package that does not know of tags may have set it"),
        );
    }
    for f in shown::check(&paper.file, &[], 0.0)? {
        if f.kind == crate::proofread::Kind::NotEmbedded {
            say(Kind::NotEmbedded, f.page, f.message);
        }
    }
    for (page, font) in pdf::mute_fonts(&paper.file)? {
        let what = match pdf::is_math(&font) {
            true => "load unicode-math for a font that does, or use --mode classic",
            false => "what is set in it can be neither read out nor copied",
        };
        say(
            Kind::MuteFont,
            Some(page),
            format!("{font} does not say which characters it has: {what}"),
        );
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(s: &[&str]) -> Vec<String> {
        s.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn options() {
        let o = AccessOpts::parse(&a(&[
            "p.tex",
            "--lang",
            "pt-BR",
            "--title",
            " A  50% \n rise ",
            "--header-rows",
            "2",
            "--standard",
            "UA-2",
            "-o",
            "--title",
        ]))
        .unwrap();
        assert_eq!(o.build.out, Some(PathBuf::from("--title")));
        let line = opening(&o, "pt-BR");
        // (all on the paper's own first line: its lines keep their numbers)
        assert!(!line.contains('\n') && line.contains("\\SimpleBlockEnv"));
        assert_eq!(
            line.split("\\ExplSyntaxOn").next().unwrap(),
            "\\DocumentMetadata{lang=pt-BR,pdfversion=2.0,pdfstandard=ua-2,tagging=on}\
             \\AddToHook{class/after}{\\tagpdfsetup{table/header-rows={1,2}}}\
             \\AddToHook{begindocument/before}{\\csname keys_set:nn\\endcsname{hyp}{pdftitle={{A 50\\% rise}}}}"
        );
        for bad in [
            &["--lang"][..],
            &["--lang", "en GB"],
            &["--lang", "en}"],
            &["--lang", "-"],
            &["--title", " "],
            &["--header-rows", "x"],
            &["--standard", "ua-3"],
            &["--interval", "3"],
            &["--nope"],
        ] {
            assert!(AccessOpts::parse(&a(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn it_goes_before_the_first_command() {
        for (s, at) in [
            ("\\documentclass{a}", 0),
            ("%&f\n% !TeX x\n\n  \\RequirePackage{b}\n", 14),
            ("\u{feff}\\documentclass{a}", 3),
            ("\u{feff}% x\r\n\\documentclass{a}", 8),
            ("% x", 3),
            ("", 0),
        ] {
            assert_eq!(first_line(s.as_bytes()), at, "{s:?}");
        }
    }

    #[test]
    fn the_same_on_several_pages_is_one_line() {
        let f = |page, m: &str| Finding::on(Kind::Table, page, m.into());
        let at = Finding {
            file: Some("a.tex".into()),
            line: Some(2),
            ..f(None, "x")
        };
        let found = [
            f(Some(3), "x"),
            f(None, "y"),
            f(Some(1), "x"),
            at.clone(),
            f(Some(4), "z"),
            f(Some(3), "x"),
            f(Some(9), "x"),
            f(Some(4), "z"),
            at,
        ];
        assert_eq!(
            together(&found),
            [
                "pages 1, 3 and 9: x",
                "y",
                "a.tex:2: x",
                "page 4: z",
                "a.tex:2: x"
            ]
        );
    }

    #[test]
    fn a_long_error_in_full() {
        let d = Diag {
            message: "LaTeX template Error: Some keys specified on the description environment are"
                .into(),
            detail: Some(
                "(template)              unknown.\n\nFor immediate help type H <return>.".into(),
            ),
            help: vec![
                String::new(),
                "The keys:".into(),
                "  style={nextline}".into(),
            ],
            ..Diag::default()
        };
        assert_eq!(
            in_full(&d),
            "LaTeX template Error: Some keys specified on the description environment are unknown: style={nextline}"
        );
        let d = Diag {
            message: "Undefined control sequence.".into(),
            ..Diag::default()
        };
        assert_eq!(in_full(&d), "Undefined control sequence");
    }

    #[test]
    fn pictures_without_a_description() {
        let m = "Package tagpdf Warning: Alternative text for graphic is missing. Using 'it's.png' instead.";
        assert_eq!(missing(m), Some("it's.png"));
        assert_eq!(missing("Package tagpdf Warning: other 'x'"), None);
        let f = source::Source {
            name: "a.tex".into(),
            text: b"\\begin{tikzpicture}\n% \\begin{tikzpicture}\n\\begin{tikzpicture}[scale=2, alt = {A line}]\n\\begin{tikzpicture} [artifact]\n\\begin{tikzpicture}[scale=2]"
                .to_vec(),
        };
        let lines: Vec<_> = undescribed(&f, &Rules::default())
            .iter()
            .map(|f| f.line)
            .collect();
        assert_eq!(lines, [Some(1), Some(5)]);
    }
}
