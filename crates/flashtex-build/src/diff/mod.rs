//! `flashtex diff`: what changed between two versions of a document, on
//! the typeset pages.
//!
//! ```text
//! flashtex diff OLD NEW [-o diff.pdf] [--json] [--no-tools] [--host PATH] [--mode M] [-q]
//! flashtex diff --git REV [<main.tex>|<dir>] [-o diff.pdf] [...]
//! ```
//!
//! Both versions are compiled as `build` compiles them (in parallel, each
//! with its own host and private work directory), and their typeset words
//! are compared, not their sources: latexdiff marks up the source and so
//! breaks on math, tables and macros, while the PDF here is always the new
//! version exactly as `build` writes it, with marks added. `--git REV`
//! compares REV's files (copied into a private directory, `git.rs`) with
//! the working tree. `--overlay LIST` compiles the NEW version with some
//! of its files' text replaced, as an editor holds them unsaved, from a
//! private copy of its folder (`overlay.rs`): the app compares what the
//! user sees without saving first.
//!
//! - `words`: each version's words in reading order, from the export
//!   compile's display list (display-list-v3 §4–5) and the PDF's widths:
//!   re-wrapping, re-hyphenation, a move to another page, page numbers
//!   and running heads are no change.
//! - `pdftext`: in Unicode mode, whose export sends no display list (XeTeX
//!   writes the PDF), the glyphs are read from the PDF's own content
//!   streams, their text from the fonts' `/ToUnicode` maps and widths from
//!   `/W`; from there on as in Classic mode.
//! - `align`: which words are the same (a patience diff anchored on words,
//!   never on numbers that renumbering moves; Myers' between anchors),
//!   positions ignored.
//! - The changes: `added`, `removed`, `changed`; `renumbered` when only
//!   numbers differ (a reference, an equation or a section number moved
//!   on by an insertion: reported, in a lighter colour, grouped in the
//!   summary); `figure added`, `figure removed`, `figure changed` (an
//!   included image's content, the page of a PDF image, or its drawn
//!   size); a passage that
//!   was removed in one place and added unchanged in another (a float or
//!   a footnote that moved with the page breaks) is `moved`, listed in
//!   `--json` only and not marked.
//! - Each change's place in the new version's sources (`placed`), by what
//!   the display list says of where its words were typed.
//! - `pdfdoc`: the marks, as standard annotations appended in an
//!   incremental update (the pages' content and links are untouched):
//!   a highlight over new and changed words whose note holds the old text,
//!   a red caret where words were removed whose note holds them, a frame
//!   round a changed figure.
//!
//! Output: the summary on stdout (a line per change: page, file and line,
//! old → new), or with `--json` one object per change: `kind`, `page`,
//! `boxes` (each `{"page", "rect": [x0, y0, x1, y1]}` in PDF points, y up),
//! `old`, `new`, `old_page`, and `file` and `line` in the new version. The PDF goes to `-o`, else `<job>-diff.pdf` next to the new
//! main file. Exit status as diff(1): 0 no difference, 1 differences, 2
//! trouble (a usage error, a version that does not compile, Git).
//!
//! `--progress`: a line on stderr as each stage starts or ends, for a
//! program that shows them (the app's Compare with…): `flashtex: diff:`
//! then `preparing`, `typesetting`, `typeset OLD` and `typeset NEW` (each
//! when that version is done, in either order), `comparing`, `marking`.
//! Without it (the default, also on a terminal) nothing more is printed.

mod align;
mod git;
mod glyphs;
pub(crate) mod overlay;
pub(crate) mod pdfdoc;
pub(crate) mod pdftext;
mod words;

pub use words::Capture;

use crate::pack::of_the_distribution;
use crate::preview::doc::Kept;
use crate::{compile, progress, relative, Keep, Opts, Project, Session, WorkDir};
use flashtex_display_list::json::{write_str, Json};
use kurbo::Point;
use pdfdoc::{Mark, Pdf, Style};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;
use words::{Doc, Rect, Word};

pub const USAGE: &str = "flashtex diff OLD NEW [-o diff.pdf] [--json] [--no-tools] [--host PATH] [--mode classic|unicode] [--overlay LIST] [--old-overlay LIST] [--progress] [-q]\n       flashtex diff --git REV [<main.tex>|<dir>] [-o diff.pdf] [...]\n         (exit 0: no difference, 1: differences, 2: trouble)";

#[derive(Debug, Default)]
struct DiffOpts {
    targets: Vec<PathBuf>,
    git: Option<String>,
    out: Option<PathBuf>,
    json: bool,
    tools: bool,
    host: Option<PathBuf>,
    mode: Option<String>,
    quiet: bool,
    /// `--overlay LIST`: files of NEW replaced (`overlay.rs`).
    overlay: Option<PathBuf>,
    /// `--old-overlay LIST`: files of OLD replaced.
    old_overlay: Option<PathBuf>,
    /// `--progress` (Some(true)) or `--no-progress`: the stage lines.
    progress: Option<bool>,
}

impl DiffOpts {
    fn parse(a: &[String]) -> Result<DiffOpts, String> {
        let mut o = DiffOpts {
            tools: true,
            ..DiffOpts::default()
        };
        let mut i = 0;
        let mut positional_only = false;
        while i < a.len() {
            let s = a[i].as_str();
            let v = a.get(i + 1);
            if positional_only || !s.starts_with('-') || s == "-" {
                o.targets.push(s.into());
                i += 1;
                continue;
            }
            match s {
                "--" => {
                    positional_only = true;
                    i += 1;
                    continue;
                }
                "-o" | "--output" => o.out = Some(v.ok_or("-o needs a file")?.into()),
                "--host" => o.host = Some(v.ok_or("--host needs a path")?.into()),
                "--mode" => o.mode = Some(v.ok_or("--mode needs classic or unicode")?.clone()),
                "--git" => o.git = Some(v.ok_or("--git needs a revision")?.clone()),
                "--overlay" => o.overlay = Some(v.ok_or("--overlay needs a list file")?.into()),
                "--old-overlay" => {
                    o.old_overlay = Some(v.ok_or("--old-overlay needs a list file")?.into())
                }
                "--json" | "--no-tools" | "-q" | "--quiet" | "--no-progress" | "--progress" => {
                    match s {
                        "--json" => o.json = true,
                        "--no-tools" => o.tools = false,
                        "-q" | "--quiet" => o.quiet = true,
                        _ => o.progress = Some(s == "--progress"),
                    }
                    i += 1;
                    continue;
                }
                _ => return Err(format!("unknown option {s}")),
            }
            i += 2;
        }
        if o.git.is_some() && o.old_overlay.is_some() {
            return Err("--old-overlay goes with OLD NEW, not with --git".into());
        }
        match (&o.git, o.targets.len()) {
            (None, 2) | (Some(_), 0) | (Some(_), 1) => Ok(o),
            (None, _) => Err("diff needs two versions: OLD NEW (or --git REV)".into()),
            (Some(_), _) => Err("diff --git REV takes one main file or directory".into()),
        }
    }

    /// A `--progress` stage line.
    fn stage(&self, what: &str) {
        if self.progress == Some(true) && !self.quiet {
            eprintln!("flashtex: diff: {what}");
        }
    }
}

/// `flashtex diff …`.
pub fn run(args: &[String]) -> ExitCode {
    let o = match DiffOpts::parse(args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("flashtex: {e}\nusage: {USAGE}");
            return ExitCode::from(2);
        }
    };
    match diff(&o) {
        Ok(true) => ExitCode::from(1),
        Ok(false) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("flashtex: {e}");
            ExitCode::from(2)
        }
    }
}

/// One version, typeset.
struct Version {
    project: Project,
    pdf_bytes: Vec<u8>,
    pdf: Pdf,
    doc: Doc,
    /// Where its words were typed.
    typed: Kept,
    errors: usize,
    /// Typesetting (both compiles), in ms.
    ms: u128,
}

/// `target`: the version's main file as the user named it; `project`: where
/// it is compiled from when that is not `target`'s folder (an overlay's copy).
fn typeset(
    target: &Path,
    project: Option<Project>,
    o: &DiffOpts,
    label: &str,
) -> Result<Version, String> {
    let t0 = Instant::now();
    let opts = Opts {
        target: Some(target.to_path_buf()),
        project,
        tools: o.tools,
        host: o.host.clone(),
        mode: o.mode.clone(),
        progress: Some(false),
        quiet: true,
        ..Opts::default()
    };
    let p = progress::Progress::new(progress::Mode::Off);
    let mut s = Session::open(&opts, false, &p).map_err(|e| format!("{label}: {e}"))?;
    // Unicode mode's export is a run of XeTeX's own that sends no display
    // list: its words are read from the PDF it writes (`pdftext`).
    let from_pdf = s.mode.mode == crate::mode::Mode::Unicode;
    let (mut cap, mut typed) = (Capture::default(), Kept::default());
    let mut req = s.request(o.tools, false);
    // One build, with its pages, where the host has that. Otherwise the
    // resident engine settles the document (and says where Unicode mode's
    // words were typed), and an export follows.
    let whole = !from_pdf && s.settles() && s.host_takes("settled-pages");
    (req.export, req.settle, req.pages) = (whole, whole, whole);
    let keep = match from_pdf {
        true => Keep::Pages(&mut typed),
        false if whole => Keep::Words(&mut cap, Some(&mut typed)),
        false => Keep::Nothing,
    };
    let first = compile(&mut s.client, &req, &p, keep).map_err(|e| format!("{label}: {e}"))?;
    let errors = first.diags.iter().filter(|d| crate::is_error(d)).count();
    let export = if whole {
        None
    } else {
        let req = s.request(false, true);
        let keep = Keep::Words(&mut cap, (!from_pdf).then_some(&mut typed));
        let export = compile(&mut s.client, &req, &p, keep);
        Some(export.map_err(|e| format!("{label}: {e}"))?)
    };
    let export = export.as_ref().unwrap_or(&first);
    let wrote = matches!(export.status.as_str(), "ok" | "error");
    let made = export.pdf.as_ref().filter(|f| wrote && f.is_file());
    let pdf_path = made.ok_or_else(|| {
        let first_error = first
            .diags
            .iter()
            .find(|d| crate::is_error(d))
            .map(|d| format!(": {}", crate::line_of(d, &s.project.root)))
            .unwrap_or_default();
        format!(
            "{label} ({}): no PDF ({}){first_error}",
            target.display(),
            export.status
        )
    })?;
    let pdf_bytes = std::fs::read(pdf_path).map_err(|e| format!("{}: {e}", pdf_path.display()))?;
    let ms = t0.elapsed().as_millis();
    let pdf = Pdf::parse(&pdf_bytes).map_err(|e| format!("{label}: reading its PDF: {e}"))?;
    let doc = if from_pdf {
        let read = pdftext::read(pdf.file(), &pdf.pages)
            .map_err(|e| format!("{label}: its PDF cannot be compared: {e}"))?;
        let mut doc = words::finish(read.pages);
        doc.unmeasured = read.unmeasured;
        doc.unmapped = read.unmapped;
        doc
    } else {
        words::extract(&cap, &pdf.fonts, &s.project.root)
    };
    if doc.heights.len() != pdf.pages.len() {
        return Err(format!(
            "{label}: the display list has {} pages, the PDF {}",
            doc.heights.len(),
            pdf.pages.len()
        ));
    }
    o.stage(&format!("typeset {label}"));
    Ok(Version {
        project: s.project.clone(),
        pdf_bytes,
        pdf,
        doc,
        typed,
        errors,
        ms,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Added,
    Removed,
    Changed,
    Renumbered,
    Moved,
    FigureAdded,
    FigureRemoved,
    FigureChanged,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Added => "added",
            Kind::Removed => "removed",
            Kind::Changed => "changed",
            Kind::Renumbered => "renumbered",
            Kind::Moved => "moved",
            Kind::FigureAdded => "figure added",
            Kind::FigureRemoved => "figure removed",
            Kind::FigureChanged => "figure changed",
        }
    }
}

/// One change, on the new version's pages.
#[derive(Clone, Debug)]
struct Change {
    kind: Kind,
    /// 0-based page of the new version where it is (or, removed, where the
    /// words were).
    page: u32,
    old_page: Option<u32>,
    old: String,
    new: String,
    /// Where it is on the new version's pages (top-left coordinates).
    rects: Vec<(u32, Rect)>,
    /// The new version's file and line it is in (1-based).
    place: Option<(String, u32)>,
    /// The new version's word index it is at (moves are paired by it).
    at: usize,
    /// Its words' keys (moves are paired by them).
    keys: Vec<String>,
}

fn text_of(ws: &[&Word]) -> String {
    words::join(ws)
}

/// `doc.words[lo..hi]` as text with the punctuation glued to it on either
/// side ("1" → "(1)."), for a renumbering.
fn in_context(doc: &Doc, lo: usize, hi: usize) -> String {
    let mut a = lo;
    while a > 0 && lo - a < 3 && doc.words[a].glued {
        a -= 1;
    }
    let mut b = hi;
    while b < doc.words.len() && b - hi < 3 && doc.words[b].glued {
        b += 1;
    }
    let ws: Vec<&Word> = doc.words[a..b]
        .iter()
        .filter(|w| w.image.is_none())
        .collect();
    text_of(&ws)
}

/// Only numbers differ: the same number of words, each the same once its
/// digit runs are set aside (`(3)` → `(4)`, `[12]` → `[13]`, `3.2` → `4.2`).
fn only_numbers(old: &[&Word], new: &[&Word]) -> bool {
    let shape = |s: &str| -> String {
        let mut out = String::new();
        for c in s.chars() {
            if c.is_ascii_digit() {
                if !out.ends_with('#') {
                    out.push('#');
                }
            } else {
                out.push(c);
            }
        }
        out
    };
    old.len() == new.len()
        && old.iter().zip(new).all(|(a, b)| {
            let (sa, sb) = (shape(&a.text), shape(&b.text));
            sa == sb && sa.contains('#')
        })
}

/// The one shift of every number in `old` → `new` (`(3)` → `(4)`: 1).
fn shift(old: &[&Word], new: &[&Word]) -> Option<i64> {
    let nums = |ws: &[&Word]| -> Vec<i64> {
        let mut v = Vec::new();
        for w in ws {
            let mut cur = String::new();
            for c in w.text.chars().chain(std::iter::once(' ')) {
                if c.is_ascii_digit() {
                    cur.push(c);
                } else if !cur.is_empty() {
                    v.push(cur.parse().unwrap_or(0));
                    cur.clear();
                }
            }
        }
        v
    };
    let (a, b) = (nums(old), nums(new));
    let ds: Vec<i64> = a
        .iter()
        .zip(&b)
        .map(|(x, y)| y - x)
        .filter(|d| *d != 0)
        .collect();
    match ds.first() {
        Some(&d) if a.len() == b.len() && ds.iter().all(|&x| x == d) => Some(d),
        _ => None,
    }
}

/// The words `new.words[lo..hi]` stand as a reference's number does: in
/// brackets or parentheses (`[3, 12]`, `(4)`, not a function's argument,
/// `f(4)`), or after a word such as "Section" or "Fig.".
fn reference_like(new: &Doc, lo: usize, hi: usize) -> bool {
    const WORDS: [&str; 34] = [
        "section",
        "sections",
        "sec",
        "secs",
        "figure",
        "figures",
        "fig",
        "figs",
        "table",
        "tables",
        "tab",
        "equation",
        "equations",
        "eq",
        "eqs",
        "chapter",
        "chapters",
        "ch",
        "theorem",
        "lemma",
        "corollary",
        "proposition",
        "definition",
        "example",
        "remark",
        "algorithm",
        "appendix",
        "page",
        "pages",
        "p",
        "pp",
        "part",
        "step",
        "item",
    ];
    let named = |i: Option<usize>| {
        i.and_then(|i| new.words.get(i)).is_some_and(|w| {
            let t = w.text.trim_end_matches(['.', '~', '\u{a0}']).to_lowercase();
            WORDS.contains(&t.as_str())
        })
    };
    // Back over a list's other numbers to its bracket.
    let mut open = lo.checked_sub(1);
    while let Some(i) = open.filter(|&i| lo - i <= 24) {
        let t = new.words[i].text.as_str();
        if t != "," && !t.chars().all(|c| c.is_ascii_digit()) {
            break;
        }
        open = i.checked_sub(1);
    }
    let opens = open.is_some_and(|i| {
        let w = &new.words[i];
        // Glued to the word before it, it is that word's argument.
        (w.text == "(" || w.text == "[") && (!w.glued || named(i.checked_sub(1)))
    });
    let closes = new
        .words
        .get(hi)
        .is_some_and(|w| w.text == ")" || w.text == "]" || w.text == ",");
    let named = named(lo.checked_sub(1));
    (opens && closes) || named
}

/// Where words were removed: just after the word before them in the new
/// version (or before the word after them, at the very start).
fn caret(new: &Doc, at: usize) -> (u32, Rect) {
    let anchor = if at > 0 {
        new.words
            .get(at - 1)
            .and_then(|w| w.rects.last())
            .map(|&(p, r)| (p, r[2] + 1.5, r))
    } else {
        None
    }
    .or_else(|| {
        new.words
            .get(at)
            .and_then(|w| w.rects.first())
            .map(|&(p, r)| (p, r[0] - 1.5, r))
    });
    match anchor {
        Some((p, x, r)) => (p, [x - 3.5, r[1], x + 3.5, r[3] + 3.0]),
        None => (0, [68.5, 60.0, 75.5, 75.0]),
    }
}

fn changes(old: &Doc, new: &Doc) -> Vec<Change> {
    let mut ids: HashMap<&str, u32> = HashMap::new();
    let mut a = Vec::with_capacity(old.words.len());
    for w in &old.words {
        let n = ids.len() as u32;
        a.push(*ids.entry(w.key.as_str()).or_insert(n));
    }
    let mut b = Vec::with_capacity(new.words.len());
    for w in &new.words {
        let n = ids.len() as u32;
        b.push(*ids.entry(w.key.as_str()).or_insert(n));
    }
    // Words anchor the alignment; numbers and punctuation do not.
    let mut wordlike = vec![false; ids.len()];
    for (k, &id) in &ids {
        wordlike[id as usize] = k.chars().any(char::is_alphabetic) || k.starts_with('\u{1}');
    }
    let m = align::matches(&a, &b, &|t| wordlike[t as usize]);
    let mut out = Vec::new();
    // Changes of numbers only: (index in out, the shift, in a reference's place).
    let mut numbered: Vec<(usize, Option<i64>, bool)> = Vec::new();
    let mut hs = align::hunks(&m, a.len(), b.len());
    align::slide(&mut hs, &a, &b, |side, i| {
        let d = if side == 0 { old } else { new };
        d.words.get(i).is_none_or(|w| !w.glued)
    });
    for h in hs {
        let ow: Vec<&Word> = old.words[h.a0..h.a1].iter().collect();
        let nw: Vec<&Word> = new.words[h.b0..h.b1].iter().collect();
        // The same characters, cut into words differently (a URL broken at
        // another place, a word split by a line break): no change.
        let concat = |ws: &[&Word]| ws.iter().map(|w| w.key.as_str()).collect::<String>();
        if !ow.is_empty() && !nw.is_empty() && concat(&ow) == concat(&nw) {
            continue;
        }
        // Figures first: an old and a new image in one stretch are a changed
        // figure (the same file first, then in order).
        let new_imgs: Vec<(usize, &Word)> = nw
            .iter()
            .enumerate()
            .filter(|(_, w)| w.image.is_some())
            .map(|(k, w)| (h.b0 + k, *w))
            .collect();
        let mut old_imgs: Vec<Option<&Word>> = ow
            .iter()
            .copied()
            .filter(|w| w.image.is_some())
            .map(Some)
            .collect();
        let mut pairs: Vec<Option<&Word>> = vec![None; new_imgs.len()];
        for (k, (_, w)) in new_imgs.iter().enumerate() {
            if let Some(i) = old_imgs
                .iter()
                .position(|o| o.is_some_and(|o| o.image == w.image))
            {
                pairs[k] = old_imgs[i].take();
            }
        }
        for p in pairs.iter_mut().filter(|p| p.is_none()) {
            if let Some(o) = old_imgs.iter_mut().find(|o| o.is_some()) {
                *p = o.take();
            }
        }
        for (&(at, w), pair) in new_imgs.iter().zip(pairs) {
            let (kind, oldtext) = match pair {
                Some(o) => (Kind::FigureChanged, o.image.clone().unwrap_or_default()),
                None => (Kind::FigureAdded, String::new()),
            };
            out.push(Change {
                kind,
                page: w.page,
                old_page: pair.map(|o| o.page),
                old: oldtext,
                new: w.image.clone().unwrap_or_default(),
                rects: w.rects.clone(),
                place: None,
                at,
                keys: vec![w.key.clone()],
            });
        }
        let old_imgs: Vec<&Word> = old_imgs.into_iter().flatten().collect();
        for o in old_imgs {
            let (page, r) = caret(new, h.b0);
            out.push(Change {
                kind: Kind::FigureRemoved,
                page,
                old_page: Some(o.page),
                old: o.image.clone().unwrap_or_default(),
                new: String::new(),
                rects: vec![(page, r)],
                place: None,
                at: h.b0,
                keys: vec![o.key.clone()],
            });
        }
        let ot: Vec<&Word> = ow.iter().copied().filter(|w| w.image.is_none()).collect();
        let nt: Vec<&Word> = nw.iter().copied().filter(|w| w.image.is_none()).collect();
        if ot.is_empty() && nt.is_empty() {
            continue;
        }
        let kind = if ot.is_empty() {
            Kind::Added
        } else if nt.is_empty() {
            Kind::Removed
        } else if only_numbers(&ot, &nt) {
            numbered.push((out.len(), shift(&ot, &nt), reference_like(new, h.b0, h.b1)));
            Kind::Renumbered
        } else {
            Kind::Changed
        };
        let (page, rects) = if kind == Kind::Removed {
            let (p, r) = caret(new, h.b0);
            (p, vec![(p, r)])
        } else {
            (
                nt[0].page,
                nt.iter().flat_map(|w| w.rects.iter().copied()).collect(),
            )
        };
        let keys = if kind == Kind::Removed { &ot } else { &nt };
        let (old_text, new_text) = if kind == Kind::Renumbered {
            (in_context(old, h.a0, h.a1), in_context(new, h.b0, h.b1))
        } else {
            (text_of(&ot), text_of(&nt))
        };
        out.push(Change {
            kind,
            page,
            old_page: ot.first().map(|w| w.page),
            old: old_text,
            new: new_text,
            rects,
            place: None,
            at: h.b0,
            keys: keys.iter().map(|w| w.key.clone()).collect(),
        });
    }
    // A number that changed is a renumbering where it stands as a
    // reference does (in brackets, after "Section", …), or when the same
    // shift recurs (an insertion moved three or more numbers on by one).
    // One number changed alike everywhere (a year, a count) was edited.
    let mut shifts: HashMap<i64, HashSet<String>> = HashMap::new();
    for &(i, d, _) in &numbered {
        if let Some(d) = d {
            shifts.entry(d).or_default().insert(out[i].old.clone());
        }
    }
    for (i, d, reference) in numbered {
        let recurs = d.is_some_and(|d| shifts.get(&d).is_some_and(|s| s.len() >= 3));
        if !reference && !recurs {
            out[i].kind = Kind::Changed;
        }
    }
    // Moves: a passage removed in one place and added unchanged in another.
    let mut removed: HashMap<Vec<String>, Vec<usize>> = HashMap::new();
    for (i, c) in out.iter().enumerate() {
        if c.kind == Kind::Removed {
            removed.entry(c.keys.clone()).or_default().push(i);
        }
    }
    let mut drop = vec![false; out.len()];
    for i in 0..out.len() {
        if out[i].kind != Kind::Added {
            continue;
        }
        let Some(cands) = removed.get_mut(&out[i].keys) else {
            continue;
        };
        let near = |j: usize, out: &Vec<Change>| {
            out[i].keys.len() >= 4 || out[i].at.abs_diff(out[j].at) <= 300
        };
        if let Some(k) = cands.iter().position(|&j| !drop[j] && near(j, &out)) {
            let j = cands.remove(k);
            drop[j] = true;
            out[i].kind = Kind::Moved;
            out[i].old = out[j].old.clone();
            out[i].old_page = out[j].old_page;
        }
    }
    let mut kept: Vec<Change> = out
        .into_iter()
        .zip(drop)
        .filter(|(_, d)| !d)
        .map(|(c, _)| c)
        .collect();
    kept.sort_by_key(|c| {
        (
            c.at,
            matches!(
                c.kind,
                Kind::FigureAdded | Kind::FigureChanged | Kind::FigureRemoved
            ),
        )
    });
    kept
}

/// Finds each change's place in the sources of `new`: the project's own, or
/// the user's elsewhere; not a class's, nor what a tool made.
fn placed(cs: &mut [Change], new: &Version) {
    for c in cs {
        let Some(&(page, r)) = c.rects.first() else {
            continue;
        };
        let height = new.doc.heights.get(page as usize).copied();
        // (inside its first letter, by the line it stands on)
        let y = height.unwrap_or(792.0) - r[3] + 0.25 * (r[3] - r[1]);
        let at = Point::new(r[0] + 0.5, y);
        let Some((file, line, _)) = new.typed.typed(page, at) else {
            continue;
        };
        let name = relative(&file.to_string_lossy(), &new.project.root);
        let own = !Path::new(&name).is_absolute() || (file.is_file() && !of_the_distribution(file));
        c.place = (own && line > 0).then(|| (name.replace('\\', "/"), line));
    }
}

/// Rectangles of one line merged; in PDF space (y up), padded.
fn pdf_rects(rects: &[(u32, Rect)], heights: &[f64]) -> Vec<(u32, [f64; 4])> {
    let mut merged: Vec<(u32, Rect)> = Vec::new();
    for &(p, r) in rects {
        if let Some((lp, l)) = merged.last_mut() {
            let same_line = *lp == p && (r[1] - l[1]).abs() < 0.3 * (l[3] - l[1]).max(1.0);
            if same_line && r[0] >= l[0] - 1.0 && r[0] - l[2] < 20.0 {
                l[1] = l[1].min(r[1]);
                l[2] = l[2].max(r[2]);
                l[3] = l[3].max(r[3]);
                continue;
            }
        }
        merged.push((p, r));
    }
    merged
        .into_iter()
        .map(|(p, r)| {
            let h = heights.get(p as usize).copied().unwrap_or(792.0);
            (p, [r[0] - 0.5, h - r[3] - 0.5, r[2] + 0.5, h - r[1] + 0.5])
        })
        .collect()
}

fn shorten(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    let half = (max - 1) / 2;
    let head: String = s.chars().take(half).collect();
    let tail: String = s.chars().skip(n - half).collect();
    format!("{head}…{tail}")
}

fn marks(cs: &[Change], heights: &[f64]) -> Vec<Mark> {
    let mut out = Vec::new();
    let note_max = 2000;
    for c in cs {
        let (style, subject, note) = match c.kind {
            Kind::Added => (Style::New, "Added", format!("Added: {}", c.new)),
            Kind::Changed => (Style::New, "Changed", format!("Was: {}", c.old)),
            Kind::Renumbered => (Style::Renumbered, "Renumbered", format!("Was: {}", c.old)),
            Kind::Removed => (Style::Removed, "Removed", format!("Removed: {}", c.old)),
            Kind::FigureAdded => (
                Style::Figure,
                "Figure added",
                format!("Figure added: {}", c.new),
            ),
            Kind::FigureChanged => (
                Style::Figure,
                "Figure changed",
                format!("Figure changed: {}", c.new),
            ),
            Kind::FigureRemoved => (
                Style::Removed,
                "Figure removed",
                format!("Figure removed: {}", c.old),
            ),
            Kind::Moved => continue,
        };
        let note = shorten(&note, note_max);
        if style == Style::Removed {
            let Some(&(p, r)) = c.rects.first() else {
                continue;
            };
            let h = heights.get(p as usize).copied().unwrap_or(792.0);
            out.push(Mark {
                page: p as usize,
                style,
                rects: vec![[r[0], h - r[3], r[2], h - r[1]]],
                note,
                subject: subject.into(),
            });
            continue;
        }
        let mut by_page: Vec<(u32, Vec<[f64; 4]>)> = Vec::new();
        for (p, r) in pdf_rects(&c.rects, heights) {
            match by_page.last_mut() {
                Some((lp, v)) if *lp == p => v.push(r),
                _ => by_page.push((p, vec![r])),
            }
        }
        for (p, rects) in by_page {
            out.push(Mark {
                page: p as usize,
                style,
                rects,
                note: note.clone(),
                subject: subject.into(),
            });
        }
    }
    out
}

fn json_line(c: &Change, heights: &[f64]) -> String {
    let mut s = String::from("{\"kind\":");
    write_str(&mut s, c.kind.name());
    s.push_str(&format!(",\"page\":{}", c.page + 1));
    s.push_str(",\"boxes\":[");
    let boxes: Vec<(u32, [f64; 4])> = if matches!(c.kind, Kind::Removed | Kind::FigureRemoved) {
        c.rects
            .iter()
            .map(|&(p, r)| {
                let h = heights.get(p as usize).copied().unwrap_or(792.0);
                (p, [r[0], h - r[3], r[2], h - r[1]])
            })
            .collect()
    } else {
        pdf_rects(&c.rects, heights)
    };
    for (i, (p, r)) in boxes.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        let n = |x: f64| Json::Num((x * 100.0).round() / 100.0).to_string();
        s.push_str(&format!(
            "{{\"page\":{},\"rect\":[{},{},{},{}]}}",
            p + 1,
            n(r[0]),
            n(r[1]),
            n(r[2]),
            n(r[3])
        ));
    }
    s.push_str("],\"old\":");
    write_str(&mut s, &c.old);
    s.push_str(",\"new\":");
    write_str(&mut s, &c.new);
    if let Some(p) = c.old_page {
        s.push_str(&format!(",\"old_page\":{}", p + 1));
    }
    if let Some((file, line)) = &c.place {
        s.push_str(",\"file\":");
        write_str(&mut s, file);
        s.push_str(&format!(",\"line\":{line}"));
    }
    s.push('}');
    s
}

fn summary_line(c: &Change) -> String {
    let q = |s: &str| format!("\"{}\"", shorten(s, 60));
    let what = match c.kind {
        Kind::Changed | Kind::Renumbered => format!("{} → {}", q(&c.old), q(&c.new)),
        Kind::Added | Kind::Moved => q(&c.new),
        Kind::Removed => q(&c.old),
        Kind::FigureChanged if c.old != c.new => format!("{} → {}", c.old, c.new),
        Kind::FigureAdded | Kind::FigureChanged => c.new.clone(),
        Kind::FigureRemoved => c.old.clone(),
    };
    let place = (c.place.as_ref()).map_or(String::new(), |(f, l)| format!(", {f}:{l}"));
    format!("page {}{place}: {}: {what}", c.page + 1, c.kind.name())
}

/// The summary: a count, then a line per change (renumberings after the
/// rest, the first ten of them).
fn summary(cs: &[Change]) -> String {
    let real: Vec<&Change> = cs.iter().filter(|c| c.kind != Kind::Moved).collect();
    let moved = cs.len() - real.len();
    let mut out = String::new();
    if real.is_empty() {
        out.push_str(if moved > 0 {
            "0 changes\n"
        } else {
            "no changes\n"
        });
    } else {
        let mut counts: Vec<(&str, usize)> = Vec::new();
        for (k, name) in [
            (Kind::Changed, "changed"),
            (Kind::Added, "added"),
            (Kind::Removed, "removed"),
            (Kind::FigureChanged, "figure% changed"),
            (Kind::FigureAdded, "figure% added"),
            (Kind::FigureRemoved, "figure% removed"),
            (Kind::Renumbered, "renumbered"),
        ] {
            let n = real.iter().filter(|c| c.kind == k).count();
            if n > 0 {
                counts.push((name, n));
            }
        }
        let counts: Vec<(String, usize)> = counts
            .into_iter()
            .map(|(name, n)| (name.replace('%', if n == 1 { "" } else { "s" }), n))
            .collect();
        let parts: Vec<String> = counts.iter().map(|(n, c)| format!("{c} {n}")).collect();
        out.push_str(&format!(
            "{} change{}: {}\n",
            real.len(),
            if real.len() == 1 { "" } else { "s" },
            parts.join(", ")
        ));
        for c in real.iter().filter(|c| c.kind != Kind::Renumbered) {
            out.push_str(&summary_line(c));
            out.push('\n');
        }
        let renumbered: Vec<&&Change> =
            real.iter().filter(|c| c.kind == Kind::Renumbered).collect();
        for c in renumbered.iter().take(10) {
            out.push_str(&summary_line(c));
            out.push('\n');
        }
        if renumbered.len() > 10 {
            out.push_str(&format!(
                "… and {} more renumbered (--json lists all)\n",
                renumbered.len() - 10
            ));
        }
    }
    if moved > 0 {
        out.push_str(&format!(
            "({moved} passage{} only moved, such as floats or footnotes that changed place: not marked)\n",
            if moved == 1 { "" } else { "s" }
        ));
    }
    out
}

/// `project` as a private copy at `to`, with the files of `list` replaced.
fn overlaid(project: &Project, list: &Path, to: &Path) -> Result<Project, String> {
    let bytes = std::fs::read(list).map_err(|e| format!("{}: {e}", list.display()))?;
    Ok(Project {
        root: overlay::shadow(&project.root, &overlay::parse(&bytes)?, to)?,
        main: project.main.clone(),
    })
}

/// Runs the comparison; `Ok(true)` when the versions differ.
fn diff(o: &DiffOpts) -> Result<bool, String> {
    let new_target = match &o.git {
        Some(_) => o.targets.first().cloned(),
        None => o.targets.get(1).cloned(),
    };
    let new_project = Project::resolve(new_target.as_deref())?;
    o.stage("preparing");
    // --git: REV's files in a private directory, removed at the end.
    let rev_dir;
    let old_target = match &o.git {
        Some(rev) => {
            rev_dir = WorkDir::new()?;
            let root = git::checkout(rev, &new_project.root, &rev_dir.0.join("rev"))?;
            let main = root.join(&new_project.main);
            if !main.is_file() {
                return Err(format!("{} is not in {rev}", new_project.main));
            }
            main
        }
        None => o.targets[0].clone(),
    };
    let new_main = new_project.root.join(&new_project.main);
    // --overlay: NEW from a private copy with the listed files replaced.
    let overlay_dir;
    let new_from = match &o.overlay {
        Some(list) => {
            overlay_dir = WorkDir::new()?;
            Some(overlaid(&new_project, list, &overlay_dir.0.join("new"))?)
        }
        None => None,
    };
    // --old-overlay: the same for OLD.
    let old_overlay_dir;
    let old_from = match &o.old_overlay {
        Some(list) => {
            old_overlay_dir = WorkDir::new()?;
            let project = Project::resolve(Some(&old_target))?;
            Some(overlaid(&project, list, &old_overlay_dir.0.join("old"))?)
        }
        None => None,
    };
    o.stage("typesetting");
    let (old, new) = std::thread::scope(|sc| {
        let old = sc.spawn(|| typeset(&old_target, old_from, o, "OLD"));
        let new = typeset(&new_main, new_from, o, "NEW");
        (
            old.join()
                .unwrap_or_else(|_| Err("OLD: the compile panicked".into())),
            new,
        )
    });
    let (mut old, mut new) = (old?, new?);
    let t1 = Instant::now();
    let known: HashSet<String> = old
        .doc
        .words
        .iter()
        .chain(&new.doc.words)
        .map(|w| w.key.clone())
        .collect();
    old.doc.resolve(&known);
    new.doc.resolve(&known);
    for (v, label) in [(&old, "OLD"), (&new, "NEW")] {
        if v.errors > 0 {
            eprintln!(
                "flashtex: warning: {label} has {} TeX error(s) (flashtex check {})",
                v.errors,
                if label == "NEW" {
                    new_main.clone()
                } else {
                    v.project.root.join(&v.project.main)
                }
                .display()
            );
        }
        if v.doc.unmeasured > 0 {
            eprintln!(
                "flashtex: warning: {label}: {} glyph(s) of fonts without widths; word breaks there are estimated",
                v.doc.unmeasured
            );
        }
        if v.doc.unmapped > 0 {
            eprintln!(
                "flashtex: warning: {label}: {} glyph(s) with no Unicode text in the PDF are compared by font and glyph id",
                v.doc.unmapped
            );
        }
    }
    o.stage("comparing");
    let mut cs = changes(&old.doc, &new.doc);
    placed(&mut cs, &new);
    o.stage("marking");
    let ms = marks(&cs, &new.doc.heights);
    let annotated = pdfdoc::annotate(&new.pdf_bytes, &new.pdf, &ms)
        .map_err(|e| format!("annotating the PDF: {e}"))?;
    // Next to the user's main file (never in an overlay's copy).
    let target = o.out.clone().unwrap_or_else(|| {
        new_project
            .root
            .join(format!("{}-diff.pdf", new_project.jobname()))
    });
    std::fs::write(&target, &annotated).map_err(|e| format!("{}: {e}", target.display()))?;
    if o.json {
        let mut s = String::new();
        for c in &cs {
            s.push_str(&json_line(c, &new.doc.heights));
            s.push('\n');
        }
        print!("{s}");
    } else {
        print!("{}", summary(&cs));
    }
    if !o.quiet {
        eprintln!(
            "flashtex: wrote {} (typeset {} ms, compared {} ms)",
            target.display(),
            old.ms.max(new.ms),
            t1.elapsed().as_millis()
        );
    }
    // Exit 1 for any difference, a passage that only moved included.
    Ok(!cs.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn options() {
        let o = DiffOpts::parse(&args("a.tex b.tex -o d.pdf --json")).unwrap();
        assert_eq!(
            o.targets,
            vec![PathBuf::from("a.tex"), PathBuf::from("b.tex")]
        );
        assert_eq!(o.out, Some(PathBuf::from("d.pdf")));
        assert!(o.json);
        let o = DiffOpts::parse(&args("--git HEAD~1 paper")).unwrap();
        assert_eq!(o.git.as_deref(), Some("HEAD~1"));
        assert_eq!(o.targets, vec![PathBuf::from("paper")]);
        assert!(DiffOpts::parse(&args("a.tex")).is_err());
        assert!(DiffOpts::parse(&args("--git")).is_err());
        assert!(DiffOpts::parse(&args("a b c")).is_err());
        assert!(DiffOpts::parse(&args("a b --frob")).is_err());
        let o = DiffOpts::parse(&args("-- -odd.tex b.tex")).unwrap();
        assert_eq!(o.targets[0], PathBuf::from("-odd.tex"));
        let o = DiffOpts::parse(&args("--git HEAD --overlay l --progress -- -p.tex")).unwrap();
        assert_eq!(o.overlay, Some(PathBuf::from("l")));
        assert_eq!(o.progress, Some(true));
        assert_eq!(o.targets, vec![PathBuf::from("-p.tex")]);
        assert_eq!(
            DiffOpts::parse(&args("a b --no-progress"))
                .unwrap()
                .progress,
            Some(false)
        );
        assert!(DiffOpts::parse(&args("a b --overlay")).is_err());
        let o = DiffOpts::parse(&args("p.tex p.tex --old-overlay l")).unwrap();
        assert_eq!(o.old_overlay, Some(PathBuf::from("l")));
        assert!(DiffOpts::parse(&args("--git HEAD --old-overlay l")).is_err());
    }

    fn word(t: &str, page: u32, x: f64) -> Word {
        Word {
            text: t.into(),
            key: t.into(),
            page,
            rects: vec![(page, [x, 100.0, x + 20.0, 110.0])],
            image: None,
            glued: false,
        }
    }

    fn doc(s: &str) -> Doc {
        let mut d = Doc {
            heights: vec![800.0; 3],
            ..Doc::default()
        };
        for (i, w) in s.split_whitespace().enumerate() {
            d.words
                .push(word(w, (i / 10) as u32, (i % 10) as f64 * 30.0));
        }
        d
    }

    #[test]
    fn kinds_of_change() {
        let old = doc("A quick brown fox jumps over the lazy dog ( 3 ) and then [ 4 ] runs home to its den x 2");
        let new = doc("A quick red fox jumps over the dog ( 4 ) and then [ 5 ] runs home again to its den x 7");
        let cs = changes(&old, &new);
        let kinds: Vec<(&str, &str, &str)> = cs
            .iter()
            .map(|c| (c.kind.name(), c.old.as_str(), c.new.as_str()))
            .collect();
        assert_eq!(
            kinds,
            vec![
                ("changed", "brown", "red"),
                ("removed", "lazy", ""),
                ("renumbered", "3", "4"),
                ("renumbered", "4", "5"),
                ("added", "", "again"),
                // A number not in a reference's place, its shift not recurring.
                ("changed", "2", "7"),
            ]
        );
        assert!(
            summary(&cs).starts_with("6 changes: 2 changed, 1 added, 1 removed, 2 renumbered\n")
        );
        let j = json_line(&cs[0], &[800.0; 3]);
        assert!(
            j.starts_with("{\"kind\":\"changed\",\"page\":1,\"boxes\":[{\"page\":1,\"rect\":["),
            "{j}"
        );
    }

    #[test]
    fn an_edited_number_is_not_a_renumbering() {
        let kinds = |old: &str, new: &str, glue: &str| -> Vec<&str> {
            let make = |s: &str| {
                let mut d = doc(s);
                for i in 1..d.words.len() {
                    d.words[i].glued = d.words[i].text == "(" && d.words[i - 1].text == glue;
                }
                d
            };
            changes(&make(old), &make(new))
                .iter()
                .map(|c| c.kind.name())
                .collect()
        };
        // A function's argument, and a reference written without a space.
        let (a, b) = ("so f ( 5 ) holds", "so f ( 9 ) holds");
        assert_eq!(kinds(a, b, "f"), ["changed"]);
        let (a, b) = ("by Eq. ( 5 ) it holds", "by Eq. ( 6 ) it holds");
        assert_eq!(kinds(a, b, "Eq."), ["renumbered"]);
        // A list of citations, the last one moved on.
        let (a, b) = ("shown in [ 3 , 12 ] too", "shown in [ 3 , 13 ] too");
        assert_eq!(kinds(a, b, ""), ["renumbered"]);
        // The same year three times is an edit, not three numbers moved on.
        let (a, b) = (
            "in 2023 we saw 2023 as every 2023 should be",
            "in 2024 we saw 2024 as every 2024 should be",
        );
        assert_eq!(kinds(a, b, ""), ["changed"; 3]);
        // Three numbers moved on by one.
        let (a, b) = ("3 one two 4 red blue 5 end", "4 one two 5 red blue 6 end");
        assert_eq!(kinds(a, b, ""), ["renumbered"; 3]);
    }

    #[test]
    fn a_moved_passage_is_not_a_change() {
        let old = doc("one two three four five six seven eight nine ten eleven twelve");
        let new = doc("one two six seven eight three four five nine ten eleven twelve");
        let cs = changes(&old, &new);
        assert!(cs.iter().all(|c| c.kind == Kind::Moved), "{cs:?}");
        assert_eq!(summary(&cs).lines().next(), Some("0 changes"));
    }

    #[test]
    fn the_same_is_nothing() {
        let d = doc("a b c d e");
        assert!(changes(&d, &doc("a b c d e")).is_empty());
    }
}
