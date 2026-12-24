//! `flashtex proofread`: what to look at before a paper goes out that TeX
//! does not say.
//!
//! ```text
//! flashtex proofread [<main.tex>|<dir>] [--dpi N] [--json] [--no-tools]
//!                    [--host PATH] [--mode classic|unicode] [-q]
//! ```
//!
//! The document is typeset as `build` does, its PDF kept private. Then:
//!
//! 1. TeX's own report, of it what a reader sees: errors, references and
//!    citations that print as `?`, labels defined twice, text sticking out
//!    into the margin;
//! 2. the sources the paper read (`source`);
//! 3. the bibliography (`bib`);
//! 4. the PDF: fonts and pictures (`pdf`).
//!
//! Nothing is written. Exit status: 0 nothing found, 1 something to look
//! at, 2 trouble.

mod bib;
pub(crate) mod pdf;
pub(crate) mod source;

use crate::diff::overlay;
use crate::pack::{bibliography, of_the_distribution, strip::Rules, tidy, typeset, Typeset};
use crate::{is_error, progress, relative, Opts, Project, Session, WorkDir};
use progress::Progress;
use source::Source;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub const USAGE: &str = "flashtex proofread [<main.tex>|<dir>] [--dpi N] [--json] [--no-tools] [--host PATH] [--mode classic|unicode] [--overlay LIST] [--progress] [-q]\n         (exit 0: nothing found, 1: something to look at, 2: trouble)";

/// The least dots per inch a picture may have, unless `--dpi` says.
const DPI: f64 = 150.0;
/// Text sticking out by less is not seen.
const OVERFULL_PT: f64 = 5.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Error,
    Undefined,
    DoubleLabel,
    LabelFirst,
    Leftover,
    Repeated,
    Unmentioned,
    Bibliography,
    Quote,
    Overfull,
    NotEmbedded,
    Type3,
    Coarse,
}

impl Kind {
    /// The name in `--json`.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Error => "error",
            Kind::Undefined => "undefined",
            Kind::DoubleLabel => "label-twice",
            Kind::LabelFirst => "label-before-caption",
            Kind::Leftover => "leftover",
            Kind::Repeated => "repeated-word",
            Kind::Unmentioned => "unmentioned",
            Kind::Bibliography => "bibliography",
            Kind::Quote => "quotation-mark",
            Kind::Overfull => "in-the-margin",
            Kind::NotEmbedded => "font-not-embedded",
            Kind::Type3 => "type-3-font",
            Kind::Coarse => "low-resolution",
        }
    }
}

/// One thing to look at.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub kind: Kind,
    pub message: String,
    /// The project's file, and the line in it (from 1).
    pub file: Option<String>,
    pub line: Option<usize>,
    /// The PDF's page (from 1).
    pub page: Option<usize>,
}

impl Finding {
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

pub(crate) fn quoted(s: &str) -> String {
    let mut out = String::new();
    flashtex_display_list::json::write_str(&mut out, s);
    out
}

#[derive(Debug, Default)]
struct ProofOpts {
    build: Opts,
    dpi: Option<f64>,
    /// `--overlay LIST`: files of the project replaced, as `diff` has it.
    overlay: Option<PathBuf>,
    /// `--progress`: a line on stderr as each stage starts, for a program.
    stages: bool,
}

impl ProofOpts {
    fn parse(args: &[String]) -> Result<ProofOpts, String> {
        let mut o = ProofOpts::default();
        let mut rest = Vec::new();
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--dpi" => {
                    i += 1;
                    let n = args.get(i).and_then(|n| n.parse::<f64>().ok());
                    o.dpi = Some(
                        n.filter(|n| (0.0..=10_000.0).contains(n))
                            .ok_or("--dpi needs a number")?,
                    );
                }
                "--overlay" => {
                    i += 1;
                    o.overlay = Some(args.get(i).ok_or("--overlay needs a list file")?.into());
                }
                "--progress" => o.stages = true,
                a @ ("--interval" | "-o" | "--output") => {
                    return Err(format!("unknown option {a}"))
                }
                a => {
                    rest.push(a.to_string());
                    // an option's value is not looked at here
                    if matches!(a, "--host" | "--mode") {
                        i += 1;
                        rest.extend(args.get(i).cloned());
                    }
                }
            }
            i += 1;
        }
        o.build = Opts::parse(&rest)?;
        if o.stages {
            o.build.progress = Some(false);
        }
        Ok(o)
    }

    fn stage(&self, what: &str) {
        if self.stages && !self.build.quiet {
            eprintln!("flashtex: proofread: {what}");
        }
    }
}

/// `flashtex proofread …`.
pub fn run(args: &[String]) -> ExitCode {
    let o = match ProofOpts::parse(args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("flashtex: {e}\nusage: {USAGE}");
            return ExitCode::from(2);
        }
    };
    let p = Progress::new(progress::Mode::detect(o.build.progress, o.build.quiet));
    let r = proofread(&o, &p);
    p.end();
    let found = match r {
        Ok(f) => f,
        Err(e) => {
            eprintln!("flashtex: {e}");
            return ExitCode::from(2);
        }
    };
    for f in &found {
        println!("{}", if o.build.json { f.json() } else { f.line() });
    }
    if !o.build.quiet && !o.build.json {
        match found.len() {
            0 => println!("Nothing to look at."),
            1 => println!("1 thing to look at."),
            n => println!("{n} things to look at."),
        }
    }
    ExitCode::from(u8::from(!found.is_empty()))
}

fn proofread(o: &ProofOpts, p: &Progress) -> Result<Vec<Finding>, String> {
    let mine = Project::resolve(o.build.target.as_deref())?;
    let overlay_dir;
    let mut build = o.build.clone();
    if let Some(list) = &o.overlay {
        let bytes = std::fs::read(list).map_err(|e| format!("{}: {e}", list.display()))?;
        overlay_dir = WorkDir::new()?;
        build.project = Some(Project {
            root: overlay::shadow(
                &mine.root,
                &overlay::parse(&bytes)?,
                &overlay_dir.0.join("p"),
            )?,
            main: mine.main.clone(),
        });
    }
    o.stage("typesetting");
    let mut s = Session::open(&build, false, p)?;
    let project = s.project.clone();
    let out = s.work.out();
    let paper = typeset(&mut s, p, &project.root, &project.main, &out, o.build.tools)?;
    o.stage("reading");
    let mut found = reported(&paper, &project.root);
    let (sources, pictures) = files(&project.root, &paper);
    let mut rules = Rules::default();
    for f in &sources {
        rules.learn(&f.text);
    }
    rules.comment_env = true;
    found.extend(source::check(&sources, &rules));
    // (what bibtex made: with the log, or the document's own)
    let made = |ext: &str| {
        let name = format!("{}.{ext}", project.jobname());
        [&paper.out, &out, &project.root]
            .iter()
            .find_map(|d| std::fs::read(d.join(&name)).ok())
            .unwrap_or_default()
    };
    let report = String::from_utf8_lossy(&made("blg")).into_owned();
    found.extend(bib::check(
        &report,
        &made("bbl"),
        &databases(&project.root, &report),
    ));
    found.extend(pdf::check(&paper.file, &pictures, o.dpi.unwrap_or(DPI))?);
    Ok(found)
}

/// What TeX reported that shows on paper.
fn reported(paper: &Typeset, root: &Path) -> Vec<Finding> {
    let mut out: Vec<Finding> = Vec::new();
    for d in &paper.diags {
        let mut message = d.message.trim_end_matches('.').to_string();
        let kind = match code(d) {
            "latex/undefined-reference" => {
                if let Some(n) = named(&message) {
                    message = format!("the reference {n} is not defined: it prints as ??");
                }
                Kind::Undefined
            }
            "latex/undefined-citation" => {
                if let Some(n) = named(&message) {
                    message = format!("the citation {n} is not defined: it prints as ?");
                }
                Kind::Undefined
            }
            "latex/multiply-defined-label" => {
                if let Some(n) = named(&message) {
                    message = format!("the label {n} is defined more than once");
                }
                Kind::DoubleLabel
            }
            "tex/overfull-hbox" => {
                let pt = d
                    .message
                    .split_once('(')
                    .and_then(|(_, m)| m.split_once("pt too wide"))
                    .and_then(|(n, _)| n.parse::<f64>().ok());
                let Some(pt) = pt.filter(|pt| *pt >= OVERFULL_PT) else {
                    continue;
                };
                message = format!("a line sticks out {pt:.0} pt into the margin");
                Kind::Overfull
            }
            _ if is_error(d) => Kind::Error,
            _ => continue,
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
    // (the most serious first; each kind in the paper's order)
    out.sort_by_key(|f| f.kind);
    out
}

/// A message's code. Of a citation that is not defined it is LaTeX's,
/// whoever says so: natbib does under its own name, and biblatex between
/// other quotation marks (`Citation 'a' on page 1 undefined`).
pub(crate) fn code(d: &flashtex_display_list::diag::Diag) -> &str {
    const CITATION: &str = "latex/undefined-citation";
    let biblatex = || d.message.contains(" Citation '") && d.message.contains(" undefined");
    match d.code.as_str() {
        "package/natbib/undefined-citation" => CITATION,
        c if c.starts_with("latex/citation-") && biblatex() => CITATION,
        c => c,
    }
}

/// The name in LaTeX's quotes: `` Reference `fig:a' on page 1 undefined ``.
pub(crate) fn named(message: &str) -> Option<&str> {
    let (_, rest) = (message.split_once('`')).or_else(|| message.split_once("Citation '"))?;
    rest.split_once('\'')
        .map(|(n, _)| n)
        .filter(|n| !n.is_empty())
}

/// The project's `.bib` files, as the report names them.
fn databases(root: &Path, report: &str) -> Vec<bib::Database> {
    bibliography(report)
        .into_iter()
        .filter(|f| f.ends_with(".bib"))
        .filter_map(|reported| {
            let at = tidy(&root.join(&reported));
            let name = at.strip_prefix(root).ok()?.to_string_lossy().into_owned();
            let text = std::fs::read(&at).ok()?;
            Some(bib::Database {
                reported,
                name,
                text,
            })
        })
        .collect()
}

/// The project's own files the paper read: its sources, in the order TeX
/// came to them, and its pictures.
pub(crate) fn files(root: &Path, paper: &Typeset) -> (Vec<Source>, Vec<pdf::Picture>) {
    let (mut sources, mut pictures) = (Vec::new(), Vec::new());
    // (TeX's record can have a file twice: `a.tex` and `./a.tex`)
    let mut seen = std::collections::BTreeSet::new();
    for r in &paper.fls.read {
        let at = tidy(&root.join(r));
        if !seen.insert(at.clone()) || at.starts_with(&paper.out) || of_the_distribution(&at) {
            continue;
        }
        let Ok(rel) = at.strip_prefix(root) else {
            continue;
        };
        let name = rel.to_string_lossy().into_owned();
        let ext = at
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase());
        match ext.as_deref() {
            Some("tex" | "ltx") => {
                if let Ok(text) = std::fs::read(&at) {
                    sources.push(Source { name, text });
                }
            }
            Some("png" | "jpg" | "jpeg") => {
                if let Some(size) = std::fs::read(&at).ok().and_then(|b| pdf::pixels(&b)) {
                    pictures.push(pdf::Picture { name, size });
                }
            }
            _ => {}
        }
    }
    (sources, pictures)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flashtex_display_list::json::Json;

    #[test]
    fn options() {
        let a = |s: &str| -> Vec<String> { s.split_whitespace().map(String::from).collect() };
        let o = ProofOpts::parse(&a("paper --dpi 300 --overlay l --progress --json")).unwrap();
        assert_eq!((o.dpi, o.stages, o.build.json), (Some(300.0), true, true));
        assert_eq!(o.overlay, Some(PathBuf::from("l")));
        for bad in [
            "--dpi",
            "--dpi x",
            "--dpi -1",
            "--dpi nan",
            "-o x",
            "--overlay",
            "--nope",
        ] {
            assert!(ProofOpts::parse(&a(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn names_in_latexs_messages() {
        assert_eq!(
            named("LaTeX Warning: Reference `fig:a' on page 1"),
            Some("fig:a")
        );
        assert_eq!(named("Label `it's' multiply"), Some("it"));
        assert_eq!(named("LaTeX Warning: Citation 'b' on page 1"), Some("b"));
        for none in ["There were undefined references", "`", "`'", "'a`"] {
            assert_eq!(named(none), None, "{none}");
        }
    }

    #[test]
    fn a_finding_as_text_and_json() {
        let f = Finding {
            kind: Kind::Repeated,
            message: "a \u{201c}b\u{201d} \"c\"".into(),
            file: Some("x.tex".into()),
            line: Some(3),
            page: None,
        };
        assert_eq!(f.line(), "x.tex:3: a \u{201c}b\u{201d} \"c\"");
        let j = Json::parse(&f.json()).unwrap();
        assert_eq!(j.str_field("kind"), Some("repeated-word"));
        assert_eq!(j.str_field("message"), Some(f.message.as_str()));
        let f = Finding {
            file: None,
            line: None,
            page: Some(2),
            ..f
        };
        assert!(f.line().starts_with("page 2: "));
        assert!(f.json().ends_with(",\"page\":2}"));
    }
}
