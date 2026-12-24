//! `flashtex bib`: a paper's bibliography, looked at and cut to size.
//!
//! ```text
//! flashtex bib [<main.tex>|<dir>] [-o cited.bib] [--unused] [--json]
//!              [--no-tools] [--host PATH] [--mode classic|unicode] [-q]
//! flashtex bib FILE.bib... [--json] [-q]
//! ```
//!
//! With a paper, it is typeset as `build` does, for TeX knows what it cites,
//! whatever command does so. `-o` writes the works it cites to a new
//! database, each as it is typed, with those they refer to (`crossref`) and
//! the `@string`s they need. With databases alone nothing is typeset.
//!
//! No database is ever changed. Exit status: 0 nothing found, 1 something
//! to look at, 2 trouble.

pub mod layout;
pub mod read;

use crate::pack::{bibliography, of_the_distribution, tidy, typeset};
use crate::proofread::{code, named, quoted};
use crate::{progress, relative, Opts, Session};
use progress::Progress;
use read::{Entry, File};
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub const USAGE: &str = "flashtex bib [<main.tex>|<dir>] [-o cited.bib] [--unused] [--json] [--no-tools] [--host PATH] [--mode classic|unicode] [-q]\n       flashtex bib FILE.bib... [--json] [-q]\n         (exit 0: nothing found, 1: something to look at, 2: trouble)";

/// One thing to look at.
#[derive(Debug, PartialEq)]
pub struct Finding {
    /// Its name in `--json`.
    pub kind: &'static str,
    pub message: String,
    pub file: Option<String>,
    pub line: Option<usize>,
    /// The bytes it is about, of a database.
    pub at: Range<usize>,
}

impl Finding {
    fn line(&self) -> String {
        match (&self.file, self.line) {
            (Some(f), Some(l)) => format!("{f}:{l}: {}", self.message),
            (Some(f), None) => format!("{f}: {}", self.message),
            _ => self.message.clone(),
        }
    }

    fn json(&self) -> String {
        let mut s = format!(
            "{{\"kind\":{},\"message\":{}",
            quoted(self.kind),
            quoted(&self.message)
        );
        if let Some(f) = &self.file {
            s.push_str(&format!(",\"file\":{}", quoted(f)));
        }
        if let Some(l) = self.line {
            s.push_str(&format!(",\"line\":{l}"));
        }
        s.push('}');
        s
    }
}

/// A `.bib` file.
pub struct Database {
    pub path: PathBuf,
    /// As it is said to the person.
    pub name: String,
    pub text: Vec<u8>,
    file: File,
}

impl Database {
    fn open(path: &Path, name: String, biber: bool) -> Result<Database, String> {
        let text = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
        Ok(Database::of(path, name, text, biber))
    }

    pub fn of(path: &Path, name: String, text: Vec<u8>, biber: bool) -> Database {
        let file = read::read(&text, biber);
        Database {
            path: path.to_path_buf(),
            name,
            text,
            file,
        }
    }
}

/// The works a paper cites, as TeX wrote them down.
#[derive(Debug, Default)]
pub struct Cited {
    keys: BTreeSet<String>,
    /// The same as they are typed.
    typed: BTreeSet<String>,
    /// `\nocite{*}`.
    all: bool,
    /// The databases it names.
    files: Vec<String>,
    /// By biblatex with Biber, for which `Knuth` and `knuth` are two.
    pub exact: bool,
}

impl Cited {
    fn name(&self, key: &str) -> String {
        if self.exact {
            key.to_string()
        } else {
            key.to_lowercase()
        }
    }

    pub fn add(&mut self, key: &str) {
        let key = key.trim();
        if key == "*" {
            self.all = true;
        } else if !key.is_empty() {
            self.typed.insert(key.to_string());
            let key = self.name(key);
            self.keys.insert(key);
        }
    }

    /// From what a run left in `dir`: biblatex's `.bcf`, or `\citation` in
    /// each `.aux`.
    fn read(dir: &Path, job: &str) -> Cited {
        let mut c = Cited::default();
        if let Ok(bcf) = std::fs::read(dir.join(format!("{job}.bcf"))) {
            c.exact = true;
            let bcf = String::from_utf8_lossy(&bcf);
            // (what stands between a tag and the next)
            let all = |tag: &str| -> Vec<String> {
                (bcf.split(&format!("<bcf:{tag}")).skip(1))
                    .filter_map(|part| part.split_once('>')?.1.split_once('<'))
                    .map(|(t, _)| t.replace("&lt;", "<").replace("&gt;", ">"))
                    .map(|t| t.replace("&amp;", "&"))
                    .collect()
            };
            all("citekey").iter().for_each(|k| c.add(k));
            c.files = all("datasource");
            return c;
        }
        let mut dirs = vec![dir.to_path_buf()];
        while let Some(d) = dirs.pop() {
            for f in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                let (p, kind) = (f.path(), f.file_type());
                if kind.as_ref().is_ok_and(|k| k.is_dir()) {
                    dirs.push(p);
                } else if p.extension().is_some_and(|e| e == "aux") {
                    let aux = std::fs::read(&p).unwrap_or_default();
                    let aux = String::from_utf8_lossy(&aux);
                    let all = |command: &str| -> Vec<String> {
                        (aux.split(command).skip(1))
                            .filter_map(|part| Some(part.split_once('}')?.0))
                            .flat_map(|list| list.split(','))
                            .map(|k| k.trim().to_string())
                            .collect()
                    };
                    all("\\citation{").iter().for_each(|k| c.add(k));
                    c.files.extend(all("\\bibdata{"));
                }
            }
        }
        c
    }

    /// Which entries are cited, and which those refer to. Of two with one
    /// key the first is.
    pub fn of(&self, databases: &[Database]) -> Vec<Vec<bool>> {
        let mut at: HashMap<String, (usize, usize)> = HashMap::new();
        for (d, base) in databases.iter().enumerate() {
            for (n, e) in base.file.entries.iter().enumerate() {
                at.entry(self.name(&e.key)).or_insert((d, n));
            }
        }
        for (d, base) in databases.iter().enumerate() {
            for (n, e) in base.file.entries.iter().enumerate() {
                for other in keys(e, &["ids"]) {
                    at.entry(self.name(other)).or_insert((d, n));
                }
            }
        }
        let mut out: Vec<Vec<bool>> = (databases.iter())
            .map(|d| vec![false; d.file.entries.len()])
            .collect();
        let mut todo: Vec<(usize, usize)> = if self.all {
            at.values().copied().collect()
        } else {
            self.keys
                .iter()
                .filter_map(|k| at.get(k).copied())
                .collect()
        };
        while let Some((d, n)) = todo.pop() {
            if std::mem::replace(&mut out[d][n], true) {
                continue;
            }
            let more = keys(&databases[d].file.entries[n], &REFERS);
            todo.extend(more.filter_map(|k| at.get(&self.name(k)).copied()));
        }
        out
    }
}

/// The fields in which an entry names others.
const REFERS: [&str; 5] = ["crossref", "xref", "xdata", "related", "entryset"];

fn keys<'a>(e: &'a Entry, fields: &'a [&str]) -> impl Iterator<Item = &'a str> {
    (fields.iter())
        .filter_map(|f| e.fields.get(*f))
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .filter(|k| !k.is_empty())
}

/// What a work of each kind must have for BibTeX's styles and biblatex's
/// both. `a|b`: one of them.
const NEEDS: &[(&str, &str)] = &[
    ("article", "author title journal|journaltitle year|date"),
    ("book", "author|editor title year|date"),
    ("inbook", "author|editor title year|date"),
    ("incollection", "author title booktitle year|date"),
    ("inproceedings", "author title booktitle year|date"),
    ("conference", "author title booktitle year|date"),
    ("proceedings", "title year|date"),
    ("phdthesis", "author title school|institution year|date"),
    ("mastersthesis", "author title school|institution year|date"),
    ("thesis", "author title institution|school year|date"),
    ("techreport", "author title institution year|date"),
    ("report", "author title institution year|date"),
    ("online", "title url|doi|eprint"),
    ("booklet", "title"),
    ("manual", "title"),
    ("unpublished", "author title"),
];

/// Fields that are printed as they are typed.
const PRINTED: [&str; 18] = [
    "title",
    "subtitle",
    "booktitle",
    "journal",
    "journaltitle",
    "author",
    "editor",
    "publisher",
    "series",
    "organization",
    "school",
    "institution",
    "address",
    "location",
    "edition",
    "note",
    "howpublished",
    "type",
];

/// A character of a value that TeX does not print, `&` for `\&`, and where.
fn unprintable(value: &str) -> Option<(usize, char)> {
    let (mut rest, mut formula) = (value, false);
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix('\\') {
            let long = after.bytes().take_while(u8::is_ascii_alphabetic).count();
            let name = &after[..long];
            rest = &after[long.max(after.chars().next().map_or(0, char::len_utf8))..];
            if ["url", "href", "path", "nolinkurl"].contains(&name) {
                // (its address is no text)
                rest = rest.split_once('}').map_or("", |r| r.1);
            } else if name.is_empty() && after.starts_with(['(', ')']) {
                formula = after.starts_with('(');
            }
            continue;
        }
        match c {
            '$' => formula = !formula,
            '&' | '%' | '#' => return Some((value.len() - rest.len(), c)),
            '_' | '^' if !formula => return Some((value.len() - rest.len(), c)),
            _ => {}
        }
        rest = &rest[c.len_utf8()..];
    }
    None
}

/// What is wrong with a list of names.
fn names(value: &str) -> Option<&'static str> {
    if value.contains("family=") || value.contains("family =") {
        return None; // (biblatex's own way to write names)
    }
    let mut depth = 0;
    // (what is in braces is one name's, and no list)
    let bare: String = (value.chars())
        .filter(|c| {
            depth += (*c == '{') as i32 - (*c == '}') as i32;
            depth <= 0 && *c != '}'
        })
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    if bare.to_lowercase().contains("et al") {
        return Some("“et al.” is no name: write “and others”");
    }
    let many = |n: &str| n.matches(',').count() > 2;
    (bare.split(" and ").any(many)).then_some("too many commas: “and” is between two names")
}

/// The key that was meant by `key`, which is none.
pub(crate) fn meant<'a>(key: &str, all: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let key: Vec<char> = key.to_lowercase().chars().collect();
    // (every key of one letter is near every other)
    let most = if key.len() < 2 {
        0
    } else {
        (key.len() / 4).clamp(1, 3)
    };
    (all.map(|k| (far(&key, k, most), k)))
        .filter(|(far, _)| *far <= most)
        .min()
        .map(|(_, k)| k)
}

/// How many letters to change, add, leave out or swap in `a` for `b`; more
/// than `most` is not counted.
fn far(a: &[char], b: &str, most: usize) -> usize {
    let b: Vec<char> = b.to_lowercase().chars().collect();
    if a.len().abs_diff(b.len()) > most {
        return most + 1;
    }
    let mut rows = vec![(0..=b.len()).collect::<Vec<usize>>()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let changed = rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut least = changed.min(rows[i - 1][j] + 1).min(row[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                least = least.min(rows[i - 2][j - 2] + 1);
            }
            row.push(least);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}

/// What is wrong with the databases. `used`: the entries a paper cites, the
/// only ones whose fields matter to it; `exact` as in `Cited`.
pub fn check(databases: &[Database], used: Option<&[Vec<bool>]>, exact: bool) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut keys: HashMap<String, (&Database, &Entry)> = HashMap::new();
    let mut dois: HashMap<String, &Entry> = HashMap::new();
    let mut alike: HashMap<[String; 4], &Entry> = HashMap::new();
    let name = |key: &str| {
        if exact {
            key.to_string()
        } else {
            key.to_lowercase()
        }
    };
    let known: BTreeSet<String> = (databases.iter().flat_map(|d| &d.file.entries))
        .flat_map(|e| self::keys(e, &["ids"]).chain([e.key.as_str()]))
        .map(name)
        .collect();
    for (d, base) in databases.iter().enumerate() {
        let from = out.len();
        let mut add = |kind, line, at: Range<usize>, message| {
            out.push(Finding {
                kind,
                message,
                file: Some(base.name.clone()),
                line: Some(line),
                at,
            })
        };
        for b in &base.file.broken {
            let kind = if b.comma { "missing-comma" } else { "syntax" };
            add(kind, b.line, b.at.clone(), b.why.clone());
        }
        for (line, at, key) in base.file.comments.iter().filter(|_| !exact) {
            let message = format!("a comment is inside {key}: BibTeX reads no further in it");
            add("syntax", *line, at.clone(), message);
        }
        for (n, e) in base.file.entries.iter().enumerate() {
            if let Some((first, f)) = keys.get(&name(&e.key)) {
                let place = if first.name == base.name {
                    format!("line {}", f.line)
                } else {
                    format!("{}, line {}", first.name, f.line)
                };
                let message = format!("{} is there already ({place}): only that one counts", e.key);
                add("key-twice", e.line, e.at.clone(), message);
                continue;
            }
            keys.insert(name(&e.key), (base, e));
            let (doi, looks) = (read::doi(e), read::looks(e));
            let twin = (doi.as_ref().and_then(|d| dois.get(d))).or_else(|| {
                let other = alike.get(looks.as_ref()?)?;
                read::same(e, other).then_some(other)
            });
            // (a reprint that says so is no mistake)
            let refer = |a: &Entry, b: &Entry| self::keys(a, &REFERS).any(|k| k == b.key);
            if let Some(twin) = twin.filter(|t| !refer(e, t) && !refer(t, e)) {
                let message = format!("{} and {} are the same work", twin.key, e.key);
                add("same-work", e.line, e.at.clone(), message);
            }
            if let Some(d) = doi {
                dois.entry(d).or_insert(e);
            }
            if let Some(l) = looks {
                alike.entry(l).or_insert(e);
            }
            if used.is_some_and(|u| !u[d][n]) {
                continue;
            }
            // (of a database alone they may be in another)
            let gone = |k: &&str| used.is_some() && !known.contains(&name(k));
            for k in self::keys(e, &REFERS).filter(gone) {
                let message = format!("{} refers to {k}, which is in no database", e.key);
                add("undefined", e.line, e.at.clone(), message);
            }
            let has = |f: &str| e.fields.get(f).is_some_and(|v| !v.trim().is_empty());
            // (another entry may have the rest)
            let needs = (NEEDS.iter())
                .find(|(kind, _)| *kind == e.kind && !has("crossref") && !has("xdata"));
            let lacks: Vec<String> = (needs.map_or("", |n| n.1).split(' '))
                .filter(|n| !n.is_empty() && !n.split('|').any(has))
                .map(|n| match n {
                    "author|editor" => "author or editor".into(),
                    n => n.split('|').next().unwrap_or(n).into(),
                })
                .collect();
            if let Some((last, most)) = lacks.split_last() {
                let list = match most {
                    [] => last.clone(),
                    _ => format!("{} and no {last}", most.join(", no ")),
                };
                let message = format!("{} has no {list}", e.key);
                add("missing-field", e.line, e.at.clone(), message);
            }
            for f in PRINTED {
                let Some(value) = e.fields.get(f) else {
                    continue;
                };
                let line = e.lines[f];
                // (where in a value of pieces is not known)
                let at = |from: usize, len: usize| match e.starts.get(f) {
                    Some(start) => start + from..start + from + len,
                    None => e.at.clone(),
                };
                if let Some((from, c)) = unprintable(value) {
                    let message = format!("the {f} of {} has a bare {c}: write \\{c}", e.key);
                    add("special-character", line, at(from, 1), message);
                }
                if let Some(why) = names(value).filter(|_| ["author", "editor"].contains(&f)) {
                    // (`, et al.` where it is the end)
                    let end = value.trim_end();
                    let last = (end.to_ascii_lowercase().rfind("et al"))
                        .filter(|n| end[*n..].len() <= "et al.".len());
                    let from =
                        last.map_or(0, |n| end[..n].trim_end_matches([',', ' ', '\n']).len());
                    let message = format!("the {f} of {}: {why}", e.key);
                    add("names", line, at(from, end.len() - from), message);
                }
            }
        }
        out[from..].sort_by_key(|f| f.line);
    }
    out
}

/// The database of the works cited: each as it is typed, with the strings
/// and preambles they need.
fn cut(databases: &[Database], used: &[Vec<bool>]) -> Vec<u8> {
    let kept = |d: usize| (databases[d].file.entries.iter().zip(&used[d])).filter(|e| *e.1);
    let mut names: BTreeSet<&str> = (0..databases.len())
        .flat_map(|d| kept(d).flat_map(|(e, _)| e.names.iter().map(String::as_str)))
        .collect();
    let pieces = || databases.iter().flat_map(|d| &d.file.pieces);
    // (a string may be made of others)
    loop {
        let had = names.len();
        for p in pieces() {
            if p.name.is_empty() || names.contains(p.name.as_str()) {
                names.extend(p.names.iter().map(String::as_str));
            }
        }
        if names.len() == had {
            break;
        }
    }
    let mut out = Vec::new();
    for (d, base) in databases.iter().enumerate() {
        let pieces = (base.file.pieces.iter())
            .filter(|p| p.name.is_empty() || names.contains(p.name.as_str()))
            .map(|p| (p.span.clone(), true));
        let mut spans: Vec<_> =
            (pieces.chain(kept(d).map(|(e, _)| (e.span.clone(), false)))).collect();
        spans.sort_by_key(|s| s.0.start);
        let mut before = None;
        for (span, piece) in spans {
            if !out.is_empty() {
                // (strings stay together)
                out.extend_from_slice(if piece && before == Some(true) {
                    b"\n"
                } else {
                    b"\n\n"
                });
            }
            out.extend_from_slice(base.text[span].trim_ascii_end());
            before = Some(piece);
        }
    }
    out.push(b'\n');
    out
}

/// `flashtex bib …`.
pub fn run(args: &[String]) -> ExitCode {
    let mut unused = false;
    let (mut rest, mut files) = (Vec::new(), Vec::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--unused" => unused = true,
            "-o" | "--output" | "--host" | "--mode" => {
                rest.push(a.clone());
                rest.extend(it.next().cloned());
            }
            a if a.to_ascii_lowercase().ends_with(".bib") && !a.starts_with('-') => {
                files.push(PathBuf::from(a))
            }
            _ => rest.push(a.clone()),
        }
    }
    let o = Opts::parse(&rest).and_then(|o| {
        if rest.iter().any(|a| a == "--interval") {
            return Err("unknown option --interval".into());
        }
        if files.is_empty() {
            return Ok(o);
        }
        match (&o.target, &o.out, unused) {
            (Some(_), ..) => Err("a paper or databases, not both".into()),
            (_, Some(_), _) | (.., true) => {
                Err("what is cited is known from the paper: name it in place of the .bib".into())
            }
            _ => Ok(o),
        }
    });
    let o = match o {
        Ok(o) => o,
        Err(e) => {
            eprintln!("flashtex: {e}\nusage: {USAGE}");
            return ExitCode::from(2);
        }
    };
    let p = Progress::new(progress::Mode::detect(o.progress, o.quiet));
    let found = if files.is_empty() {
        paper(&o, unused, &p)
    } else {
        alone(&files)
    };
    p.end();
    let (found, unused, said) = match found {
        Ok(f) => f,
        Err(e) => {
            eprintln!("flashtex: {e}");
            return ExitCode::from(2);
        }
    };
    for f in found.iter().chain(&unused) {
        println!("{}", if o.json { f.json() } else { f.line() });
    }
    if !o.quiet && !o.json {
        let look = match found.len() {
            0 => "nothing to look at".into(),
            1 => "1 thing to look at".into(),
            n => format!("{n} things to look at"),
        };
        println!("{said}; {look}.");
    }
    ExitCode::from(u8::from(!found.is_empty()))
}

/// What was found, the works not cited, and what was looked at.
type Said = (Vec<Finding>, Vec<Finding>, String);

fn works(n: usize) -> String {
    format!("{n} work{}", if n == 1 { "" } else { "s" })
}

fn alone(files: &[PathBuf]) -> Result<Said, String> {
    let databases = (files.iter())
        .map(|f| Database::open(f, f.to_string_lossy().into_owned(), false))
        .collect::<Result<Vec<_>, _>>()?;
    let all = databases.iter().map(|d| d.file.entries.len()).sum();
    Ok((check(&databases, None, false), Vec::new(), works(all)))
}

fn paper(o: &Opts, unused: bool, p: &Progress) -> Result<Said, String> {
    let mut s = Session::open(o, false, p)?;
    let project = s.project.clone();
    let out = s.work.out();
    let paper = typeset(&mut s, p, &project.root, &project.main, &out, o.tools)?;
    let job = project.jobname();
    let job = job.rsplit('/').next().unwrap_or(&job);
    let report = [&paper.out, &out, &project.root]
        .iter()
        .find_map(|d| std::fs::read(d.join(format!("{job}.blg"))).ok())
        .unwrap_or_default();
    let report = String::from_utf8_lossy(&report);
    // (what the last run of TeX wrote, or the export)
    let cited = [&out, &paper.out]
        .iter()
        .map(|d| Cited::read(d, job))
        .find(|c| c.all || !c.keys.is_empty() || !c.files.is_empty())
        .unwrap_or_default();
    // What the tool read, or was to.
    let mut names = bibliography(&report);
    names.retain(|f| f.ends_with(".bib"));
    if names.is_empty() {
        let bib = |f: &String| format!("{}.bib", f.strip_suffix(".bib").unwrap_or(f));
        names = cited.files.iter().map(bib).collect();
    }
    let mut databases: Vec<Database> = Vec::new();
    for reported in &names {
        let at = tidy(&project.root.join(reported));
        // (nobody typed those a package made)
        let own = !at.starts_with(&out) && !at.starts_with(&paper.out) && !of_the_distribution(&at);
        if own && at.is_file() && databases.iter().all(|d| d.path != at) {
            let name = relative(&at.to_string_lossy(), &project.root);
            databases.push(Database::open(&at, name, cited.exact)?);
        }
    }
    let mut found = Vec::new();
    let all = || databases.iter().flat_map(|d| &d.file.entries);
    for d in &paper.diags {
        if code(d) != "latex/undefined-citation" {
            continue;
        }
        let Some(key) = named(&d.message) else {
            continue;
        };
        let other = |k: &&String| *k != key && k.to_lowercase() == key.to_lowercase();
        let message = if let Some(d) =
            (databases.iter()).find(|d| d.file.entries.iter().any(|e| e.key == key))
        {
            match cited.typed.iter().find(other) {
                Some(k) => format!("{key} is cited as {k} too: BibTeX takes only one of them"),
                None => format!("{key} is in {} and not in the paper's list", d.name),
            }
        } else {
            match meant(key, all().map(|e| e.key.as_str())) {
                Some(k) => format!("{key} is cited and in no database: is it {k}?"),
                None => format!("{key} is cited and in no database"),
            }
        };
        let f = Finding {
            kind: "undefined",
            message,
            file: d.file.as_deref().map(|f| relative(f, &project.root)),
            line: (d.lines.map(|l| l.0).or(d.line)).and_then(|l| usize::try_from(l).ok()),
            at: 0..0,
        };
        if !found.contains(&f) {
            found.push(f);
        }
    }
    if databases.is_empty() {
        if o.out.is_some() {
            return Err("the paper reads no .bib file of its own".into());
        }
        return Ok((
            found,
            Vec::new(),
            "The paper reads no .bib file of its own".into(),
        ));
    }
    let used = cited.of(&databases);
    found.extend(check(&databases, Some(&used), cited.exact));
    let count = used.iter().flatten().filter(|u| **u).count();
    if let Some(target) = &o.out {
        let real = |p: &Path| std::fs::canonicalize(p).ok();
        if (databases.iter()).any(|d| real(target).is_some_and(|t| Some(t) == real(&d.path))) {
            return Err(format!(
                "{} is what the paper reads: write the works cited to another file",
                target.display()
            ));
        }
        std::fs::write(target, cut(&databases, &used))
            .map_err(|e| format!("{}: {e}", target.display()))?;
        if !o.quiet {
            p.end();
            eprintln!("flashtex: wrote {} ({})", target.display(), works(count));
        }
    }
    let mut left = Vec::new();
    for (d, used) in databases.iter().zip(&used).filter(|_| unused) {
        for (e, _) in d.file.entries.iter().zip(used).filter(|e| !e.1) {
            left.push(Finding {
                kind: "unused",
                message: format!("{} is not cited", e.key),
                file: Some(d.name.clone()),
                line: Some(e.line),
                at: e.at.clone(),
            });
        }
    }
    let said = format!("{}, {count} of them cited", works(all().count()));
    Ok((found, left, said))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(name: &str, text: &str) -> Database {
        Database {
            path: name.into(),
            name: name.into(),
            text: text.into(),
            file: read::read(text.as_bytes(), false),
        }
    }

    fn said(databases: &[Database]) -> Vec<String> {
        check(databases, None, false)
            .iter()
            .map(Finding::line)
            .collect()
    }

    fn cited(keys: &str) -> Cited {
        let mut c = Cited::default();
        keys.split(' ').for_each(|k| c.add(k));
        c
    }

    #[test]
    fn what_is_wrong_is_said() {
        let a = "@article{a,\n author={A. B. and C}, title={T}, year=2001}\n\
            @book{b, title={U}}\n\
            @Article{A, title={V}}\n\
            @misc{c, title={W}, doi={10.1/X}}\n";
        let b = "@online{d, title={R \\& D},\n doi={https://doi.org/10.1/x}}\n@misc{B}\n\
            @inproceedings{e, crossref={p}, title={x}}\n@inbook{f, title={x} year=1}";
        assert_eq!(
            said(&[base("a.bib", a), base("b.bib", b)]),
            [
                "a.bib:1: a has no journal",
                "a.bib:3: b has no author or editor and no year",
                "a.bib:4: A is there already (line 1): only that one counts",
                "b.bib:1: c and d are the same work",
                "b.bib:3: B is there already (a.bib, line 3): only that one counts",
                "b.bib:5: a comma is missing after the title of f",
                "b.bib:5: f has no author or editor and no year",
            ]
        );
        // The fields of a work that is not cited do not matter.
        let d = [base("a.bib", a)];
        let used = cited("c").of(&d);
        assert_eq!(check(&d, Some(&used), false).len(), 1);
        assert_eq!(
            check(&d, Some(&used), true).len(),
            0,
            "Biber tells a from A"
        );
    }

    #[test]
    fn characters_tex_does_not_print() {
        for (t, c) in [
            ("R & D", Some('&')),
            ("R \\& D 50\\% \\_ \\#1", None),
            ("snake_case", Some('_')),
            ("$x_1^2$ and \\(y_1\\)", None),
            ("\\url{http://a/b_c?d&e%20} é", None),
            ("\\href{a_b}{c_d}", Some('_')),
            ("\\", None),
            ("\\é", None),
            ("\\url", None),
        ] {
            let found = unprintable(t);
            assert_eq!(found.map(|f| f.1), c, "{t}");
            assert_eq!(found.and_then(|f| t[f.0..].chars().next()), c, "{t}");
        }
    }

    #[test]
    fn lists_of_names() {
        for good in [
            "A. B. and C, D and {E, F, G, and H, Inc.}",
            "Last, Jr, First",
            "family=A, given=B, prefix=C, useprefix=true",
            "A and others",
            "",
        ] {
            assert_eq!(names(good), None, "{good}");
        }
        assert!(names("A. One, B. Two, C. Three, and D. Four").is_some());
        assert!(names("A. One et al.").is_some());
    }

    #[test]
    fn a_key_that_was_meant() {
        let all = ["knuth1984", "lamport94", "x"];
        let of = |k| meant(k, all.iter().copied());
        assert_eq!(of("knuth1948"), Some("knuth1984"));
        assert_eq!(meant("knuht84", ["knuth84"].into_iter()), Some("knuth84"));
        assert_eq!(meant("ab", ["ba", "cd"].into_iter()), Some("ba"));
        assert_eq!(meant("a", ["b"].into_iter()), None);
        assert_eq!(of("Knuth1984"), Some("knuth1984"));
        assert_eq!(of("lamport"), None);
        assert_eq!(of("dijkstra"), None);
        assert_eq!(of("lamprt94"), Some("lamport94"));
    }

    #[test]
    fn the_works_cited_are_cut_out() {
        let d = [
            base(
                "a.bib",
                "Notes.\n@string{j = \"Journal\"}\n@string{jj = j # \" of J\"}\n@string{no = \"No\"}\n\
                @preamble{\"\\newcommand\\x{}\"}\n@misc{one, title = {É},\n   note = jj }\n\n@comment{x}@misc{two}\n",
            ),
            base("b.bib", "@inproceedings{THREE, crossref={P}}\n@proceedings{p, ids={q, r}}@misc{one, title={again}}"),
        ];
        let of = |keys| String::from_utf8(cut(&d, &cited(keys).of(&d))).unwrap();
        assert_eq!(
            of("one three nosuch"),
            "@string{j = \"Journal\"}\n@string{jj = j # \" of J\"}\n@preamble{\"\\newcommand\\x{}\"}\n\n\
             @misc{one, title = {É},\n   note = jj }\n\n@inproceedings{THREE, crossref={P}}\n\n@proceedings{p, ids={q, r}}\n"
        );
        assert!(of("r").ends_with("\n\n@proceedings{p, ids={q, r}}\n"));
        assert_eq!(of("*").matches("@misc").count(), 2);
    }

    #[test]
    fn what_tex_wrote_down() {
        let d = std::env::temp_dir().join(format!("flashtex-bib-{}", std::process::id()));
        std::fs::create_dir_all(d.join("ch")).unwrap();
        std::fs::write(
            d.join("m.aux"),
            "\\relax\n\\citation{a, B}\n\\@input{ch/x.aux}\\bibdata{r,s.bib}",
        )
        .unwrap();
        std::fs::write(d.join("ch/x.aux"), "\\citation{c}\\citation{*}").unwrap();
        let c = Cited::read(&d, "m");
        assert!(c.all && !c.exact);
        assert_eq!(c.files, ["r", "s.bib"]);
        assert_eq!(
            c.keys.iter().map(String::as_str).collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
        let bcf = "<bcf:citekey order=\"1\" intorder=\"1\">K&amp;R</bcf:citekey>\n<bcf:citekey order=\"2\">x</bcf:citekey><bcf:datasource type=\"file\">r.bib</bcf:datasource>";
        std::fs::write(d.join("m.bcf"), bcf).unwrap();
        let c = Cited::read(&d, "m");
        assert!(!c.all && c.exact);
        assert_eq!(c.files, ["r.bib"]);
        assert_eq!(
            c.keys.iter().map(String::as_str).collect::<Vec<_>>(),
            ["K&R", "x"]
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Any bytes at all.
    #[test]
    fn odd_databases_do_not_panic() {
        let parts = [
            "@", "article", "string", "preamble", "{", "}", "(", ")", "key", ",", "=", "\"", "#",
            "title", "author", "%", "\n", " ", "é", "\\", "\\url", "$", "&", "crossref",
        ];
        let mut seed = 9u64;
        for _ in 0..30_000 {
            let mut t = String::new();
            for _ in 0..(seed % 24) {
                seed = (seed.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
                t.push_str(parts[(seed >> 33) as usize % parts.len()]);
            }
            seed = (seed.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
            let d = [base("a", &t), base("b", &t)];
            said(&d);
            cut(&d, &cited("* key").of(&d));
            unprintable(&t);
        }
    }
}
