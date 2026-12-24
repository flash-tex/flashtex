//! `flashtex pack`: a paper's source as an archive to submit (arXiv, a
//! journal), with the files its compile reads and nothing else, and the
//! archive proven by typesetting it.
//!
//! ```text
//! flashtex pack [<main.tex>|<dir>] [-o source.zip|.tar.gz] [--strip-comments]
//!               [--add FILE]... [--json] [--no-tools] [--host PATH] [--mode classic|unicode] [-q]
//! ```
//!
//! 1. The document is typeset as `build` does (bibtex and the rest
//!    included), the export with pdfTeX's `-recorder`: its `.fls` names
//!    every file read and written (protocol §6.3, `recorder`).
//! 2. The archive holds, of the files read:
//!    - the project's own, under their paths;
//!    - what the tools made (`.bbl`, `.ind`, a converted figure): files read
//!      from the output directory that this run did not write itself, as it
//!      does the `.aux` and `.toc`; they sit beside the main file;
//!    - styles and fonts from the user's own TeX tree, beside the main file,
//!      where TeX looks first. The TeX distribution's files are left out.
//!
//!    With them go the `.bib` and `.bst` files bibtex or biber read, and
//!    `--add`'s. Files above the main file's folder (`../figures/a.pdf`)
//!    move the archive's root up, so that their paths still hold.
//! 3. `--strip-comments` takes the comments out of the `.tex` files
//!    (`strip`).
//! 4. The files are copied to a private directory and typeset there, with
//!    no tools run: the archive is written only if that gives the same
//!    pages, without a new error, reading nothing outside the copy but the
//!    TeX distribution.

mod archive;
pub(crate) mod strip;

use crate::diff::overlay;
use crate::{compile, is_error, line_of, progress, rerun_warned, Opts, Project, Session, WorkDir};
use archive::{Entry, Format};
use flashtex_display_list::client::CompileRequest;
use flashtex_display_list::diag::Diag;
use flashtex_display_list::json::Json;
use flashtex_pdf::reader::PdfFile;
use progress::Progress;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

pub const USAGE: &str = "flashtex pack [<main.tex>|<dir>] [-o source.zip|.tar.gz] [--strip-comments] [--add FILE]... [--json] [--no-tools] [--host PATH] [--mode classic|unicode] [--overlay LIST] [--progress] [-q]";

#[derive(Debug, Default)]
struct PackOpts {
    build: Opts,
    strip: bool,
    add: Vec<PathBuf>,
    /// `--overlay LIST`: files of the project replaced, as `diff` has it.
    overlay: Option<PathBuf>,
    /// `--progress`: a line on stderr as each stage starts, for a program.
    stages: bool,
}

impl PackOpts {
    fn parse(args: &[String]) -> Result<PackOpts, String> {
        let mut o = PackOpts::default();
        let mut rest = Vec::new();
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--strip-comments" => o.strip = true,
                "--add" => {
                    i += 1;
                    o.add.push(args.get(i).ok_or("--add needs a file")?.into());
                }
                "--overlay" => {
                    i += 1;
                    o.overlay = Some(args.get(i).ok_or("--overlay needs a list file")?.into());
                }
                "--progress" => o.stages = true,
                "--interval" => return Err("unknown option --interval".into()),
                a => {
                    rest.push(a.to_string());
                    // an option's value is not looked at here
                    if matches!(a, "-o" | "--output" | "--host" | "--mode") {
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
            eprintln!("flashtex: pack: {what}");
        }
    }
}

/// `flashtex pack …`.
pub fn run(args: &[String]) -> ExitCode {
    let o = match PackOpts::parse(args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("flashtex: {e}\nusage: {USAGE}");
            return ExitCode::from(2);
        }
    };
    let p = Progress::new(progress::Mode::detect(o.build.progress, o.build.quiet));
    let r = pack(&o, &p);
    p.end();
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("flashtex: {e}");
            ExitCode::from(1)
        }
    }
}

/// Why a file is in the archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum From {
    Project,
    /// Made by bibtex, makeindex or another program.
    Tool,
    /// The user's own TeX tree.
    Tree,
    /// `--add`.
    Added,
}

impl From {
    fn name(self) -> &'static str {
        match self {
            From::Project => "project",
            From::Tool => "tool",
            From::Tree => "tree",
            From::Added => "added",
        }
    }
}

/// A run's `.fls`: the files it read, and those it wrote, as written there.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Fls {
    pub read: Vec<String>,
    wrote: BTreeSet<String>,
}

impl Fls {
    fn parse(text: &str) -> Fls {
        let mut f = Fls::default();
        let mut seen = BTreeSet::new();
        for l in text.lines() {
            if let Some(n) = l.strip_prefix("INPUT ") {
                if seen.insert(n) {
                    f.read.push(n.to_string());
                }
            } else if let Some(n) = l.strip_prefix("OUTPUT ") {
                f.wrote.insert(n.to_string());
            }
        }
        f
    }
}

/// `a/./b/../c` → `a/c`, by the names alone.
pub(crate) fn tidy(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(out.components().next_back(), Some(Component::Normal(_))) || !out.pop()
                {
                    out.push("..");
                }
            }
            c => out.push(c),
        }
    }
    out
}

/// A TeX distribution's file: every installation has it, or makes its own.
pub(crate) fn of_the_distribution(p: &Path) -> bool {
    let has = |names: &[&str]| {
        p.components()
            .any(|c| names.iter().any(|n| c.as_os_str() == *n))
    };
    if has(&["texmf-local"]) {
        return false;
    }
    let made = ["fmt", "cnf", "map", "pool"];
    has(&["texmf-dist", "texmf-var", "texmf-config", "MiKTeX"])
        || p.extension().is_some_and(|e| made.iter().any(|m| e == *m))
        || [
            "/usr/share/texmf",
            "/usr/share/texlive",
            "/var/lib/texmf",
            "/etc/texmf",
        ]
        .iter()
        .any(|d| p.starts_with(d))
}

/// What TeX finds by its name alone, wherever it is: a copy beside the main
/// file is found first.
fn found_by_name(p: &Path) -> bool {
    let kinds = [
        "sty", "cls", "clo", "tex", "ltx", "def", "cfg", "ldf", "fd", "enc", "tfm", "vf", "pfb",
        "bst", "bib", "bbx", "cbx", "lbx", "bbl", "sfd", "tikz",
    ];
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| kinds.contains(&e))
}

/// The files to pack and what to say about them.
#[derive(Debug, Default)]
struct Plan {
    /// The archive's name for each file → where it is, and why it is in.
    files: BTreeMap<String, (PathBuf, From)>,
    /// The main file's folder in the archive ("" or "paper/").
    base: String,
    warnings: Vec<String>,
}

/// `root`: the main file's folder; `out`: where the export ran (its log's
/// folder); `bibs`: the names bibtex or biber gave for what they read.
fn plan(root: &Path, out: &Path, fls: &Fls, bibs: &[String]) -> Result<Plan, String> {
    let mut plan = Plan::default();
    let wrote: BTreeSet<PathBuf> = fls.wrote.iter().map(|w| tidy(&root.join(w))).collect();
    // (the file, its path from `root`: `../x` for one above it)
    let mut own: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut beside: Vec<(PathBuf, String, From)> = Vec::new();
    let name_of = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    let mut read: Vec<PathBuf> = fls.read.iter().map(PathBuf::from).collect();
    read.extend(
        bibs.iter()
            .map(PathBuf::from)
            .filter(|b| root.join(b).is_file()),
    );
    for r in read {
        let at = tidy(&root.join(&r));
        if !at.is_file() {
            continue; // a pipe, or a file the run read and removed
        }
        if at.starts_with(out) {
            if !wrote.contains(&at) {
                let rel = at.strip_prefix(out).unwrap_or(&at);
                beside.push((at.clone(), slashes(rel)?, From::Tool));
            }
        } else if let Ok(rel) = at.strip_prefix(root) {
            own.push((at.clone(), rel.to_path_buf()));
        } else if r.is_relative() {
            own.push((at.clone(), tidy(&r)));
        } else if of_the_distribution(&at) {
        } else if found_by_name(&at) {
            if let Some(n) = name_of(&at) {
                beside.push((at.clone(), n, From::Tree));
            }
        } else if at
            .extension()
            .is_some_and(|e| e == "otf" || e == "ttf" || e == "ttc")
        {
            plan.warnings.push(format!(
                "the font {} is this computer's and is not in the archive",
                at.display()
            ));
        } else {
            return Err(format!(
                "the paper reads {} by its full path, which holds on this computer alone; put the file in the project and name it from there",
                at.display()
            ));
        }
    }
    let up = own
        .iter()
        .map(|(_, r)| {
            r.components()
                .filter(|c| *c == Component::ParentDir)
                .count()
        })
        .max()
        .unwrap_or(0);
    // The archive's root is `up` folders above the main file's.
    let names: Vec<_> = root
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .collect();
    if up > 0 {
        if names.len() <= up {
            return Err(
                "the paper reads files from the disk's top folder; move them into the project"
                    .into(),
            );
        }
        let base: PathBuf = names[names.len() - up..].iter().collect();
        plan.base = format!("{}/", slashes(&base)?);
        plan.warnings.push(format!(
            "the paper reads files above its own folder, so the main file is in {} in the archive; some submission systems want it at the top",
            plan.base
        ));
    }
    let base = plan.base.clone();
    for (at, rel) in own {
        let name = slashes(&tidy(&Path::new(&base).join(rel)))?;
        plan.files.insert(name, (at, From::Project));
    }
    for (at, name, from) in beside {
        let name = format!("{base}{name}");
        // A `.bbl` the tools just made is the one the paper was typeset with.
        if from == From::Tool || !plan.files.contains_key(&name) {
            plan.files.insert(name, (at, from));
        }
    }
    Ok(plan)
}

/// A relative path as an archive names it.
fn slashes(p: &Path) -> Result<String, String> {
    let parts: Option<Vec<&str>> = p.components().map(|c| c.as_os_str().to_str()).collect();
    parts
        .map(|p| p.join("/"))
        .ok_or_else(|| format!("{}: its name is not valid Unicode", p.display()))
}

/// The files bibtex or biber read, from their report (`JOB.blg`).
pub(crate) fn bibliography(blg: &str) -> Vec<String> {
    let mut v = Vec::new();
    for l in blg.lines() {
        if let Some(s) = l.strip_prefix("The style file: ") {
            v.push(s.trim().to_string());
        } else if let Some(s) = l.strip_prefix("Database file #") {
            v.extend(s.split_once(": ").map(|(_, f)| f.trim().to_string()));
        } else if let Some((_, s)) = l.split_once("Found BibTeX data source '") {
            v.extend(s.split_once('\'').map(|(f, _)| f.to_string()));
        }
    }
    v
}

/// Files of the project in `root` the paper does not read, but for its own
/// PDF (`pdf`), what LaTeX makes, and hidden ones. It was typeset in
/// `copy`, `root` itself but with an overlay.
fn unused(root: &Path, copy: &Path, plan: &Plan, pdf: &str) -> Vec<String> {
    const MADE: &[&str] = &[
        "aux",
        "log",
        "out",
        "toc",
        "lof",
        "lot",
        "fls",
        "fdb_latexmk",
        "blg",
        "bcf",
        "xml",
        "nav",
        "snm",
        "vrb",
        "ilg",
        "idx",
        "synctex",
        "gz",
        "zip",
        "tgz",
        "bbl",
        "ind",
        "xdv",
        "dvi",
    ];
    let used: BTreeSet<PathBuf> = plan
        .files
        .values()
        .map(|(p, _)| p.strip_prefix(copy).map_or(p.clone(), |r| root.join(r)))
        .collect();
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(d) = dirs.pop() {
        let Ok(list) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in list.flatten() {
            let p = e.path();
            let hidden = e.file_name().to_string_lossy().starts_with('.') || p == root.join(pdf);
            // (links are not followed: no way round in circles)
            let Ok(kind) = e.file_type() else { continue };
            if hidden || out.len() >= 10_000 {
                continue;
            }
            if kind.is_dir() {
                dirs.push(p);
            } else if kind.is_file()
                && !used.contains(&p)
                && !p.extension().is_some_and(|x| MADE.iter().any(|m| x == *m))
            {
                out.extend(p.strip_prefix(root).ok().and_then(|r| slashes(r).ok()));
            }
        }
    }
    out.sort();
    out
}

/// A typeset version: each page's content, the errors and the files read.
pub(crate) struct Typeset {
    pages: Vec<Vec<u8>>,
    errors: Vec<String>,
    warnings: Vec<String>,
    /// What the last compile before the export reported.
    pub diags: Vec<Diag>,
    /// The export's PDF.
    pub file: PdfFile,
    pub fls: Fls,
    /// The log's folder, where the export ran.
    pub out: PathBuf,
    log: String,
}

/// Typesets `main` in `root` into `out`, as `build` does, and reads the
/// export's PDF and `.fls`.
pub(crate) fn typeset(
    s: &mut Session,
    p: &Progress,
    root: &Path,
    main: &str,
    out: &Path,
    tools: bool,
) -> Result<Typeset, String> {
    let req = |s: &mut Session, export: bool| -> CompileRequest {
        let mut r = s.request(tools, export);
        r.root = root.to_string_lossy().into_owned();
        r.main = main.into();
        r.output_dir = Some(out.to_string_lossy().into_owned());
        r.recorder = export;
        r
    };
    let r = req(s, false);
    let first = compile(&mut s.client, &r, p, None)?;
    let r = req(s, true);
    let export = compile(&mut s.client, &r, p, None)?;
    let errors: Vec<String> = first
        .diags
        .iter()
        .filter(|d| is_error(d))
        .map(|d| line_of(d, root))
        .collect();
    let mut warnings = first.tool_failures;
    warnings.extend(first.tool_notes);
    if rerun_warned(export.log.as_deref()) {
        warnings.push(
            "LaTeX asks for another run (\"Rerun\" in the log); cross-references may be off".into(),
        );
    }
    let wrote = matches!(export.status.as_str(), "ok" | "error");
    let (Some(pdf), Some(log)) = (export.pdf.filter(|f| wrote && f.is_file()), export.log) else {
        return Err(format!(
            "no PDF ({}){}",
            export.status,
            errors.first().map(|e| format!(": {e}")).unwrap_or_default()
        ));
    };
    let bytes = std::fs::read(&pdf).map_err(|e| format!("{}: {e}", pdf.display()))?;
    let file = PdfFile::parse(&bytes).map_err(|e| format!("reading the PDF: {e}"))?;
    let mut pages = Vec::new();
    for page in file.pages()? {
        pages.push(file.page_content(page)?);
    }
    let list = log.with_extension("fls");
    let lossy = |f: &Path| std::fs::read(f).map(|b| String::from_utf8_lossy(&b).into_owned());
    let fls = lossy(&list).map_err(|e| format!("{}: {e}", list.display()))?;
    Ok(Typeset {
        pages,
        errors,
        warnings,
        diags: first.diags,
        file,
        fls: Fls::parse(&fls),
        out: log.parent().unwrap_or(out).to_path_buf(),
        log: lossy(&log).unwrap_or_default(),
    })
}

/// "1", "1 and 3", "1, 3, 4 and 12 more".
fn some_pages(v: &[usize]) -> String {
    let n = v.len();
    let s: Vec<String> = v
        .iter()
        .take(if n > 5 { 4 } else { n })
        .map(|p| p.to_string())
        .collect();
    match (n, s.split_last()) {
        (_, None) => String::new(),
        (1, _) => s[0].clone(),
        (6.., _) => format!("{} and {} more", s.join(", "), n - 4),
        (_, Some((last, most))) => format!("{} and {last}", most.join(", ")),
    }
}

fn plural(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

fn pack(o: &PackOpts, p: &Progress) -> Result<(), String> {
    // `mine`: the user's project; `project`: that, or its overlaid copy.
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
    let has_recorder = s
        .client
        .hello
        .get("capabilities")
        .and_then(Json::as_array)
        .is_some_and(|c| c.iter().any(|c| c.as_str() == Some("recorder")));
    if !has_recorder {
        return Err(
            "the engine host is older than this program and cannot list the files a paper reads"
                .into(),
        );
    }
    let project = s.project.clone();
    if s.mode.format == "xelatex" {
        if let Some(m) = fonts_in_manifest(&mine.root) {
            return Err(format!(
                "the paper's fonts are set by [fonts] in {}, which other TeX systems do not read; set them in the paper (\\setmainfont and the like) and take them out there",
                m.display()
            ));
        }
    }
    let target = o
        .build
        .out
        .clone()
        .unwrap_or_else(|| mine.root.join(format!("{}.zip", project.jobname())));
    let format = Format::of(&target.to_string_lossy())?;
    let out = s.work.out();
    let paper = typeset(&mut s, p, &project.root, &project.main, &out, o.build.tools)?;
    let blg = std::fs::read(paper.out.join(format!("{}.blg", project.jobname())))
        .or_else(|_| std::fs::read(out.join(format!("{}.blg", project.jobname()))))
        .unwrap_or_default();
    let bibs = bibliography(&String::from_utf8_lossy(&blg));
    let mut plan = plan(&project.root, &paper.out, &paper.fls, &bibs)?;
    let mut warnings = paper.warnings.clone();
    warnings.append(&mut plan.warnings);
    for e in &paper.errors {
        warnings.push(format!("the paper has an error: {e}"));
    }
    if let Some(l) = paper
        .log
        .lines()
        .find(|l| l.starts_with("runsystem(") && l.contains("...executed"))
    {
        warnings.push(format!(
            "the paper runs a program while TeX typesets it ({}), which submission systems such as arXiv's do not do",
            l.trim_end_matches('.')
        ));
    }
    for a in &o.add {
        let name = a
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("{}: not a file", a.display()))?;
        if !a.is_file() {
            return Err(format!("{}: not a file", a.display()));
        }
        // one of the project's keeps its place
        let full = crate::simplified(std::fs::canonicalize(a).unwrap_or_else(|_| a.clone()));
        let name = match full.strip_prefix(&mine.root) {
            Ok(rel) => format!("{}{}", plan.base, slashes(rel)?),
            Err(_) => name.to_string(),
        };
        plan.files.entry(name).or_insert((full, From::Added));
    }

    let left_out = unused(
        &mine.root,
        &project.root,
        &plan,
        &format!("{}.pdf", project.jobname()),
    );

    let mut entries = Vec::new();
    for (name, (at, from)) in &plan.files {
        let bytes = std::fs::read(at).map_err(|e| format!("{}: {e}", at.display()))?;
        entries.push((
            Entry {
                name: name.clone(),
                bytes,
            },
            *from,
        ));
    }
    let comments = strip_comments(&mut entries, o.strip, &paper.fls, &mut warnings);
    if comments > 0 && !o.strip {
        warnings.push(format!(
            "the source still has {} anyone who gets it can read; --strip-comments takes them out",
            plural(comments, "comment")
        ));
    }
    let odd: Vec<&str> = entries
        .iter()
        .map(|(e, _)| e.name.as_str())
        .filter(|n| !plain(n))
        .collect();
    if let Some(n) = odd.first() {
        warnings.push(format!(
            "{} a name with a space or another character that some submission systems, arXiv's among them, refuse ({n})",
            if odd.len() == 1 { "one file has".into() } else { format!("{} files have", odd.len()) }
        ));
    }

    // The proof: the archive's files alone, typeset without the tools.
    o.stage("checking");
    let work = WorkDir::new()?;
    let copy = work.0.join("copy");
    for (e, _) in &entries {
        let f = copy.join(&e.name);
        let made = f.parent().map_or(Ok(()), std::fs::create_dir_all);
        made.and_then(|()| std::fs::write(&f, &e.bytes))
            .map_err(|err| format!("{}: {err}", f.display()))?;
    }
    let root = tidy(&copy.join(&plan.base));
    p.begin_if_idle(&project.main, &root, Some(paper.pages.len()));
    let again = typeset(
        &mut s,
        p,
        &root,
        &project.main,
        &work.0.join("check"),
        false,
    )
    .map_err(|e| format!("the archive's files alone give {e}; nothing was written"))?;
    same(&paper, &again, &copy, o.strip, &mut warnings)?;

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let (entries, from): (Vec<Entry>, Vec<From>) = entries.into_iter().unzip();
    let bytes = archive::write(format, &entries, now)?;
    std::fs::write(&target, &bytes).map_err(|e| format!("{}: {e}", target.display()))?;
    p.end();
    report(
        o,
        &target,
        bytes.len(),
        &entries,
        &from,
        &left_out,
        &warnings,
        comments,
        paper.pages.len(),
    );
    Ok(())
}

/// The project's `flashtex.toml`, if it sets fonts: the Unicode host then
/// typesets the paper with them, which no one else's TeX does.
fn fonts_in_manifest(root: &Path) -> Option<PathBuf> {
    let path = crate::mode::locate_manifest(root)?;
    let m = flashtex_project_manifest::Manifest::load(&path).ok()?;
    (!m.manifest.fonts.is_empty()).then_some(path)
}

/// Counts the comments in the project's `.tex` files and, with `strip`,
/// takes them out.
fn strip_comments(
    entries: &mut [(Entry, From)],
    strip: bool,
    fls: &Fls,
    warnings: &mut Vec<String>,
) -> usize {
    let is_source = |e: &(Entry, From)| {
        let ext = e.0.name.rsplit('.').next().unwrap_or("");
        e.1 == From::Project && matches!(ext, "tex" | "ltx" | "tikz")
    };
    let mut rules = strip::Rules::default();
    rules.comment_env = fls
        .read
        .iter()
        .any(|f| f.ends_with("/comment.sty") || f.ends_with("/verbatim.sty"));
    for (e, _) in entries.iter() {
        rules.learn(&e.bytes);
    }
    let mut n = 0;
    for e in entries.iter_mut().filter(|e| is_source(e)) {
        match strip::strip(&e.0.bytes, &rules) {
            Some((bytes, removed)) => {
                n += removed;
                if strip {
                    e.0.bytes = bytes;
                }
            }
            None if strip => warnings.push(format!(
                "{} changes what % means, so its comments were left in",
                e.0.name
            )),
            None => {}
        }
    }
    n
}

/// The characters arXiv takes in a name, and `/`.
fn plain(name: &str) -> bool {
    name.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"_+-.,=/".contains(&b))
}

/// The copy's typesetting is the paper's: the same pages, no new error,
/// nothing read from elsewhere.
fn same(
    paper: &Typeset,
    again: &Typeset,
    copy: &Path,
    strip: bool,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    let none = "nothing was written";
    if let Some(e) = again
        .errors
        .iter()
        .find(|_| again.errors.len() > paper.errors.len())
    {
        return Err(format!(
            "the archive's files alone give an error the paper does not have: {e}; {none}"
        ));
    }
    let real = std::fs::canonicalize(copy).unwrap_or_else(|_| copy.to_path_buf());
    let elsewhere = again.fls.read.iter().map(Path::new).find(|r| {
        r.is_absolute()
            && ![copy, &real, &again.out].iter().any(|d| r.starts_with(d))
            && !of_the_distribution(r)
            && !r
                .extension()
                .is_some_and(|e| e == "otf" || e == "ttf" || e == "ttc")
    });
    if let Some(r) = elsewhere {
        return Err(format!(
            "the archive's files still read {} from this computer; {none}",
            r.display()
        ));
    }
    if again.pages.len() != paper.pages.len() {
        return Err(format!(
            "the archive's files alone give {}, the paper {}; {none}",
            plural(again.pages.len(), "page"),
            paper.pages.len()
        ));
    }
    let differ: Vec<usize> = (0..paper.pages.len())
        .filter(|&i| paper.pages[i] != again.pages[i])
        .map(|i| i + 1)
        .collect();
    if differ.is_empty() {
        return Ok(());
    }
    let what = format!(
        "page{} {}",
        if differ.len() == 1 { "" } else { "s" },
        some_pages(&differ)
    );
    if strip {
        return Err(format!("without its comments the paper is different on {what}, so the source reads one of them; {none} (try without --strip-comments)"));
    }
    warnings.push(format!(
        "typeset again from the archive, {what} came out different: random numbers or the time of day do that, a missing file may too"
    ));
    Ok(())
}

fn size(n: usize) -> String {
    match n {
        0..1000 => format!("{n} bytes"),
        1000..1_000_000 => format!("{:.1} KB", n as f64 / 1e3),
        _ => format!("{:.1} MB", n as f64 / 1e6),
    }
}

#[allow(clippy::too_many_arguments)]
fn report(
    o: &PackOpts,
    target: &Path,
    bytes: usize,
    entries: &[Entry],
    from: &[From],
    left_out: &[String],
    warnings: &[String],
    comments: usize,
    pages: usize,
) {
    if o.build.json {
        let s = |s: &str| Json::Str(s.to_string());
        let list = |v: &[String]| Json::Arr(v.iter().map(|x| s(x)).collect());
        let files = entries
            .iter()
            .zip(from)
            .map(|(e, f)| {
                Json::Obj(vec![
                    ("path".into(), s(&e.name)),
                    ("bytes".into(), Json::Int(e.bytes.len() as i64)),
                    ("from".into(), s(f.name())),
                ])
            })
            .collect();
        println!(
            "{}",
            Json::Obj(vec![
                ("archive".into(), s(&target.display().to_string())),
                ("bytes".into(), Json::Int(bytes as i64)),
                ("pages".into(), Json::Int(pages as i64)),
                ("files".into(), Json::Arr(files)),
                ("left_out".into(), list(left_out)),
                ("comments".into(), Json::Int(comments as i64)),
                ("comments_removed".into(), Json::Bool(o.strip)),
                ("warnings".into(), list(warnings)),
            ])
        );
        return;
    }
    for w in warnings {
        eprintln!("flashtex: warning: {w}");
    }
    if o.build.quiet {
        return;
    }
    for (e, f) in entries.iter().zip(from) {
        let why = match f {
            From::Project => "",
            From::Tool => "  (made by a tool)",
            From::Tree => "  (from your own TeX tree)",
            From::Added => "  (added)",
        };
        println!("{:>10}  {}{why}", size(e.bytes.len()), e.name);
    }
    if !left_out.is_empty() {
        let some = left_out
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        println!(
            "left out, not used by the paper: {}{}",
            some,
            if left_out.len() > 3 {
                format!(" and {} more", left_out.len() - 3)
            } else {
                String::new()
            }
        );
    }
    if o.strip {
        println!("{} removed", plural(comments, "comment"));
    }
    eprintln!(
        "flashtex: wrote {} ({}, {}); typeset again from these files alone: {}",
        target.display(),
        plural(entries.len(), "file"),
        size(bytes),
        plural(pages, "page")
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fls_gives_each_file_once() {
        let f = Fls::parse("PWD /p\nINPUT a.tex\nOUTPUT a.log\nINPUT a.tex\nINPUT b c.tex\n");
        assert_eq!(f.read, ["a.tex", "b c.tex"]);
        assert!(f.wrote.contains("a.log"));
    }

    #[test]
    fn paths_are_tidied_by_their_names() {
        for (p, t) in [
            ("./a/./b.tex", "a/b.tex"),
            ("a/../b.tex", "b.tex"),
            ("../x/../y/b.tex", "../y/b.tex"),
            ("../../b", "../../b"),
            ("/p/../q", "/q"),
        ] {
            assert_eq!(tidy(Path::new(p)), Path::new(t), "{p}");
        }
    }

    #[test]
    fn the_databases_are_read_from_either_programs_report() {
        let bibtex =
            "The style file: my.bst\nDatabase file #1: refs/a.bib\nDatabase file #2: b.bib\n";
        assert_eq!(bibliography(bibtex), ["my.bst", "refs/a.bib", "b.bib"]);
        let biber = "[1] Biber.pm:4522> INFO - Found BibTeX data source 'refs/a b.bib'\n";
        assert_eq!(bibliography(biber), ["refs/a b.bib"]);
    }

    #[test]
    fn a_distributions_files_are_told_from_ones_own() {
        for p in [
            "/usr/local/texlive/2026/texmf-dist/tex/latex/base/article.cls",
            "/home/a/.texlive2026/texmf-var/fonts/map/x.map",
            "/usr/share/texmf/tex/latex/lm/lmodern.sty",
            "/x/pdflatex.fmt",
        ] {
            assert!(of_the_distribution(Path::new(p)), "{p}");
        }
        for p in [
            "/home/a/texmf/tex/latex/mine.sty",
            "/usr/local/texlive/texmf-local/tex/mine.sty",
        ] {
            assert!(!of_the_distribution(Path::new(p)), "{p}");
        }
    }

    #[test]
    fn only_a_manifest_with_fonts_counts() {
        let d = WorkDir::new().unwrap();
        let toml = d.0.join("flashtex.toml");
        std::fs::write(&toml, "[project]\nmode = \"unicode\"\n").unwrap();
        assert_eq!(fonts_in_manifest(&d.0), None);
        std::fs::write(&toml, "[fonts]\ntext = \"TeX Gyre Pagella\"\n").unwrap();
        assert_eq!(fonts_in_manifest(&d.0), Some(toml));
    }

    #[test]
    fn page_lists_stay_short() {
        assert_eq!(some_pages(&[3]), "3");
        assert_eq!(some_pages(&[1, 3]), "1 and 3");
        assert_eq!(some_pages(&[1, 2, 3, 4, 5]), "1, 2, 3, 4 and 5");
        assert_eq!(some_pages(&[1, 2, 3, 4, 5, 6, 9]), "1, 2, 3, 4 and 3 more");
    }
}
