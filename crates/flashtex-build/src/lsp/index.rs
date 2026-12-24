//! What the project's files define and use: labels, citations, commands,
//! environments, sections.

use super::text;
use super::words;
use crate::preview::files;
use flashtex_project_index::{Category, IndexError, ProjectIndex, Symbol};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long the project's files are taken to be as they were (the open ones
/// are always as the editor has them).
const FRESH: Duration = Duration::from_secs(1);
/// More sources than this are not one document's.
const MOST: usize = 3000;

pub struct Index {
    pub root: PathBuf,
    /// The project's own PDF: no source.
    own: PathBuf,
    symbols: ProjectIndex,
    seen: files::Seen,
    looked: Option<Instant>,
    /// The sources' texts, by their path from the root (with `/`; `^2/x` is
    /// `../../x`, which the index would refuse).
    texts: BTreeMap<String, String>,
    count: u64,
    /// The files outside the folder that sources ask for, as last read.
    outside: BTreeMap<String, Option<std::time::SystemTime>>,
}

/// This many folders above the document's are looked in for what it reads.
pub const ABOVE: usize = 4;

fn source(p: &Path) -> bool {
    files::typed_in(p) || bibliography(p)
}

fn bibliography(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("bib"))
}

impl Index {
    pub fn new(root: &Path, own: &Path) -> Index {
        Index {
            root: root.to_path_buf(),
            own: own.to_path_buf(),
            symbols: ProjectIndex::new("project").expect("it has a name"),
            seen: files::Seen::new(),
            looked: None,
            texts: BTreeMap::new(),
            count: 0,
            outside: BTreeMap::new(),
        }
    }

    /// A file's name in the index; `None` for one of another project.
    pub fn name(&self, path: &Path) -> Option<String> {
        for (up, folder) in self.root.ancestors().take(ABOVE + 1).enumerate() {
            if let Ok(p) = path.strip_prefix(folder) {
                let p = p.to_str()?.replace('\\', "/");
                return Some(if up == 0 { p } else { format!("^{up}/{p}") });
            }
        }
        None
    }

    pub fn path(&self, name: &str) -> PathBuf {
        let above = name.strip_prefix('^').and_then(|n| n.split_once('/'));
        let above =
            above.and_then(|(up, p)| Some((self.root.ancestors().nth(up.parse().ok()?)?, p)));
        match above {
            Some((folder, p)) => folder.join(p),
            None => self.root.join(name),
        }
    }

    /// A name as people write it.
    pub fn shown(&self, name: &str) -> String {
        let above = name.strip_prefix('^').and_then(|n| n.split_once('/'));
        match above.and_then(|(up, p)| Some((up.parse().ok()?, p))) {
            Some((up, p)) => "../".repeat(up) + p,
            None => name.to_string(),
        }
    }

    /// Whether `path` is one of the document's files.
    pub fn has(&self, path: &Path) -> bool {
        path.starts_with(&self.root) || self.name(path).is_some_and(|n| self.texts.contains_key(&n))
    }

    /// The files that sources ask for by `../`.
    fn asked_for(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for t in self.texts.values() {
            for (i, _) in t.match_indices("../") {
                if !t[..i].ends_with(['{', ',']) || words::comment(line_to(t, i)).is_some() {
                    continue;
                }
                let end = t[i..].find(['}', ',', '\n']).map_or(t.len(), |e| i + e);
                let asked = t[i..end].trim();
                let up = asked.split('/').take_while(|p| *p == "..").count();
                let rest = asked.get(up * 3..).unwrap_or("");
                if up > ABOVE || rest.is_empty() || rest.split('/').any(|p| p == "..") {
                    continue;
                }
                for end in ["", ".tex", ".bib", ".sty"] {
                    let n = format!("^{up}/{rest}{end}");
                    let p = self.path(&n);
                    if source(&p) && p.is_file() {
                        // (its one name, also where a link leads out again)
                        out.extend(self.name(&p));
                        break;
                    }
                }
            }
        }
        out
    }

    /// Takes in what changed; `open` are the files as the editor has them.
    pub fn follow<'a>(&mut self, open: impl Iterator<Item = (&'a Path, &'a str)>) {
        let open: BTreeMap<String, &str> = open
            .filter(|(p, _)| source(p) && self.has(p))
            .filter_map(|(p, t)| Some((self.name(p)?, t)))
            .collect();
        if self.looked.is_none_or(|t| t.elapsed() > FRESH) {
            let now = files::scan(&self.root, &self.own);
            let gone: Vec<String> = (self.texts.keys())
                .filter(|n| !n.starts_with('^') && !open.contains_key(*n))
                .filter(|n| !now.contains_key(&self.root.join(n)))
                .cloned()
                .collect();
            gone.iter().for_each(|n| self.forget(n));
            for p in files::changed(&self.seen, &now) {
                let Some(n) = self.name(&p).filter(|_| source(&p)) else {
                    continue;
                };
                if !open.contains_key(&n) && self.texts.len() < MOST {
                    if let Some(t) = files::text(&p) {
                        self.put(n, &t);
                    }
                }
            }
            self.seen = now;
            for (n, t) in &open {
                self.put(n.clone(), t);
            }
            let asked = self.asked_for();
            let left: Vec<String> = (self.outside.keys())
                .filter(|n| !asked.contains(*n))
                .cloned()
                .collect();
            for n in left {
                self.outside.remove(&n);
                self.forget(&n);
            }
            for n in asked {
                let p = self.path(&n);
                let when = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
                if !open.contains_key(&n) && self.outside.get(&n) != Some(&when) {
                    self.put(n.clone(), &files::text(&p).unwrap_or_default());
                }
                self.outside.insert(n, when);
            }
            self.looked = Some(Instant::now());
        }
        for (n, t) in open {
            self.put(n, t);
        }
    }

    fn forget(&mut self, name: &str) {
        self.texts.remove(name);
        self.count += 1;
        let _ = self.symbols.remove_document(name, self.count);
    }

    /// `path` is no longer open: it is read again.
    pub fn closed(&mut self, path: &Path) {
        self.seen.remove(path);
        if let Some(n) = self.name(path) {
            if let Some(when) = self.outside.get_mut(&n) {
                *when = Some(std::time::UNIX_EPOCH);
            }
        }
        self.looked = None;
    }

    fn put(&mut self, name: String, text: &str) {
        if self.texts.get(&name).is_some_and(|t| t == text) {
            return;
        }
        self.count += 1;
        let _ = if bibliography(Path::new(&name)) {
            (self.symbols).replace_bibliography_document(&name, self.count, text)
        } else {
            self.symbols.replace_document(&name, self.count, text)
        };
        self.texts.insert(name, text.to_string());
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        self.texts.get(name).map(String::as_str)
    }

    /// The document's own sources, without the bibliographies.
    pub fn sources(&self) -> impl Iterator<Item = (&str, &str)> {
        (self.texts.iter())
            .filter(|(n, _)| !bibliography(Path::new(n)))
            .map(|(n, t)| (n.as_str(), t.as_str()))
    }

    /// Every file of the project, by name.
    pub fn files(&self) -> impl Iterator<Item = String> + '_ {
        self.seen.keys().filter_map(|p| self.name(p))
    }

    /// The names of a kind that are defined, each with where it is first.
    pub fn defined(&self, category: Category) -> BTreeMap<String, Symbol> {
        let mut out = BTreeMap::new();
        for s in self
            .symbols
            .symbols(&self.symbols.snapshot())
            .unwrap_or_default()
        {
            if s.kind.category() == category && s.kind.is_definition() {
                out.entry(s.name.clone()).or_insert(s);
            }
        }
        out
    }

    /// The names in a file, defined and used.
    pub fn symbols(&self, name: &str) -> Vec<Symbol> {
        let mut all = (self.symbols.symbols(&self.symbols.snapshot())).unwrap_or_default();
        all.retain(|s| s.source.file == name);
        all.sort_by_key(|s| s.source.start_byte);
        all
    }

    pub fn symbol_at(&self, name: &str, at: usize) -> Option<Symbol> {
        let all = self.symbols.symbols(&self.symbols.snapshot()).ok()?;
        // (a name's end is still the name: the cursor stands after it)
        let on = |s: &&Symbol| {
            s.source.file == name && s.source.start_byte <= at && at <= s.source.end_byte
        };
        all.iter().find(on).cloned()
    }

    /// Every place a name is defined or used in.
    pub fn places(&self, of: &Symbol) -> Vec<Symbol> {
        let snapshot = self.symbols.snapshot();
        (self
            .symbols
            .occurrences(&snapshot, of.kind.category(), &of.name))
        .unwrap_or_default()
    }

    /// What a new name changes: `(file, from, to)` of each place.
    pub fn renamed(&self, of: &Symbol, to: &str) -> Result<Vec<(String, usize, usize)>, String> {
        let snapshot = self.symbols.snapshot();
        let edits = match of.kind.category() {
            Category::Label => {
                (self.symbols.plan_label_rename(&snapshot, &of.name, to)).map(|p| p.edits)
            }
            Category::Citation => {
                (self.symbols.plan_citation_rename(&snapshot, &of.name, to)).map(|p| p.edits)
            }
            Category::Command => return Err("only labels and citation keys are renamed".into()),
        };
        let edits = edits.map_err(|e| match e {
            IndexError::RenameCollision { name } => format!("{name} is there already"),
            IndexError::InvalidLabelName | IndexError::InvalidCitationKey => {
                format!("{to:?} cannot be a name")
            }
            e => format!("{} is not renamed: {e:?}", of.name),
        })?;
        Ok((edits.into_iter())
            .map(|e| (e.source.file, e.source.start_byte, e.source.end_byte))
            .collect())
    }

    /// A bibliography entry in a line: who, what, when.
    pub fn entry(&self, key: &str) -> Option<Entry> {
        let m = self
            .symbols
            .citation_metadata(&self.symbols.snapshot(), key)
            .ok()?;
        let field = |n: &str| {
            let v = m.field(n)?.value.as_deref()?;
            let v = plain(v);
            (!v.is_empty()).then_some(v)
        };
        let kind = m.records.first()?.entry_type.to_ascii_lowercase();
        Some(Entry {
            kind,
            who: field("author").or(field("editor")).unwrap_or_default(),
            title: field("title").unwrap_or_default(),
            place: (field("journal")
                .or(field("journaltitle"))
                .or(field("booktitle")))
            .or(field("publisher"))
            .unwrap_or_default(),
            year: (field("year").or(field("date"))).unwrap_or_default(),
        })
    }

    /// The environments the project defines itself.
    pub fn environments(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for (_, t) in self.sources() {
            for command in [
                "\\newenvironment",
                "\\newtheorem",
                "\\NewDocumentEnvironment",
                "\\newtcolorbox",
            ] {
                for (i, _) in t.match_indices(command) {
                    let rest = t[i + command.len()..].trim_start_matches('*').trim_start();
                    if let Some((n, _)) = rest.strip_prefix('{').and_then(|r| r.split_once('}')) {
                        out.insert(n.to_string());
                    }
                }
            }
        }
        out
    }
}

fn line_to(t: &str, at: usize) -> &str {
    &t[t[..at].rfind('\n').map_or(0, |i| i + 1)..at]
}

/// The letters TeX's accents make, each after its accent and its letter.
const ACCENTS: &str = "`aà `eè `iì `oò `uù `AÀ `EÈ 'aá 'eé 'ií 'oó 'uú 'yý 'cć 'nń 'sś 'zź 'AÁ 'EÉ \
'IÍ 'OÓ 'UÚ ^aâ ^eê ^iî ^oô ^uû ^EÊ \"aä \"eë \"iï \"oö \"uü \"yÿ \"AÄ \"OÖ \"UÜ ~nñ ~aã ~oõ ~NÑ =aā =eē \
=iī =oō =uū .zż .eė .ZŻ ccç cCÇ csş cSŞ ctţ Hoő Huű vcč vsš vzž vSŠ vZŽ vCČ vrř vnň veě vRŘ ugğ uaă uGĞ \
kaą keę ruů raå";
/// Commands that are a letter or a word.
const LETTERS: [(&str, &str); 17] = [
    ("ss", "ß"),
    ("o", "ø"),
    ("O", "Ø"),
    ("l", "ł"),
    ("L", "Ł"),
    ("ae", "æ"),
    ("AE", "Æ"),
    ("oe", "œ"),
    ("OE", "Œ"),
    ("aa", "å"),
    ("AA", "Å"),
    ("i", "i"),
    ("j", "j"),
    ("TeX", "TeX"),
    ("LaTeX", "LaTeX"),
    ("ldots", "…"),
    ("textendash", "–"),
];

/// Text as it reads: without braces and commands, with its accents.
pub(crate) fn plain(t: &str) -> String {
    let mut bare = String::new();
    let mut rest = t;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        match c {
            '{' | '}' | '$' => {}
            '~' => bare.push(' '),
            '\\' => {
                let letters = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
                let len = letters.max(rest.chars().next().map_or(0, char::len_utf8));
                let (name, after) = rest.split_at(len);
                rest = after;
                if let Some((_, l)) = LETTERS.iter().find(|(n, _)| *n == name) {
                    bare.push_str(l);
                    rest = rest.trim_start();
                    continue;
                }
                let on = after.trim_start_matches(['{', ' ', '\\']).chars().next();
                let made = on.and_then(|on| {
                    let i = ACCENTS.find(&format!("{name}{on}"))?;
                    ACCENTS[i + name.len() + on.len_utf8()..].chars().next()
                });
                match (made, on) {
                    (Some(m), Some(on)) if name.len() == 1 => {
                        bare.push(m);
                        rest = after.split_once(on).map_or("", |(_, r)| r);
                        // (`\\i` ends at the space)
                        if after.trim_start_matches(['{', ' ']).starts_with('\\') {
                            rest = rest.trim_start();
                        }
                    }
                    _ if letters == 0 => bare.push_str(name),
                    _ => {}
                }
            }
            _ => bare.push(c),
        }
    }
    let mut words = bare.split_whitespace();
    let mut out = String::from(words.next().unwrap_or(""));
    for w in words {
        out.push(' ');
        out.push_str(w);
    }
    out
}

pub struct Entry {
    pub kind: String,
    pub who: String,
    pub title: String,
    pub place: String,
    pub year: String,
}

impl Entry {
    /// `Knuth and Bendix (1970), Simple word problems`
    pub fn line(&self) -> String {
        let people: Vec<&str> = self.who.split(" and ").collect();
        let last = |p: &&str| match p.split_once(',') {
            Some((l, _)) => l.trim().to_string(),
            None => p.split_whitespace().last().unwrap_or("").to_string(),
        };
        let mut out = match people.as_slice() {
            [] => String::new(),
            [a] => last(a),
            [a, b] => format!("{} and {}", last(a), last(b)),
            [a, ..] => format!("{} et al.", last(a)),
        };
        if !self.year.is_empty() {
            out = format!("{out} ({})", self.year).trim_start().to_string();
        }
        if !out.is_empty() && !self.title.is_empty() {
            out.push_str(", ");
        }
        out + &self.title
    }
}

/// A part of the document: a section, a float, a slide.
pub struct Part {
    pub name: String,
    pub kind: Kind,
    /// Its first line's bytes, and where it ends.
    pub line: (usize, usize),
    pub end: usize,
    pub inside: Vec<Part>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// How deep: `\part` is 0.
    Section(usize),
    Float,
    Slide,
    Label,
}

const SECTIONS: [&str; 7] = [
    "part",
    "chapter",
    "section",
    "subsection",
    "subsubsection",
    "paragraph",
    "subparagraph",
];

/// The document's `\title`, as it is printed.
pub fn title(t: &str) -> Option<String> {
    let named = |(i, _): (usize, &str)| {
        let line = &t[t[..i].rfind('\n').map_or(0, |n| n + 1)..i];
        let said = braced(after_options(&t[i + 6..]))?;
        let said = &said[..said.find("\\thanks").unwrap_or(said.len())];
        let said = plain(&said.replace("\\\\", " "));
        (words::comment(line).is_none() && !said.is_empty()).then_some(said)
    };
    t.match_indices("\\title").find_map(named)
}

/// The parts of a text, those of a part inside it.
pub fn outline(t: &str) -> Vec<Part> {
    /// Ends the sections that a new one of `depth` ends.
    fn end(open: &mut Vec<Part>, done: &mut Vec<Part>, depth: usize, at: usize) {
        while matches!(open.last(), Some(p) if matches!(p.kind, Kind::Section(d) if d >= depth)) {
            let mut p = open.pop().expect("it was there");
            p.end = at;
            match open.last_mut() {
                Some(o) => o.inside.push(p),
                None => done.push(p),
            }
        }
    }
    let (mut open, mut done): (Vec<Part>, Vec<Part>) = (Vec::new(), Vec::new());
    let mut verbatim: Option<String> = None;
    let mut start = 0;
    while start < t.len() {
        let line = text::line_at(t, start);
        let next = t[start..].find('\n').map_or(t.len(), |i| start + i + 1);
        let span = (start, start + line.len());
        let line = &line[..words::comment(line).unwrap_or(line.len())];
        if let Some(v) = &verbatim {
            if line.contains(&format!("\\end{{{v}}}")) {
                verbatim = None;
            }
            start = next;
            continue;
        }
        let part = |name: String, kind, end| Part {
            name,
            kind,
            line: span,
            end,
            inside: Vec::new(),
        };
        for (i, _) in line.match_indices('\\') {
            let rest = &line[i + 1..];
            let name = &rest[..rest.bytes().take_while(u8::is_ascii_alphabetic).count()];
            let after = &t[span.0 + i + 1 + name.len()..];
            if let Some(depth) = SECTIONS.iter().position(|s| *s == name) {
                // (`\section{` and not `\def\section`)
                let after = after.trim_start_matches('*').trim_start();
                let after = match after.strip_prefix('[') {
                    Some(o) => o.split_once(']').map_or("", |(_, r)| r).trim_start(),
                    None => after,
                };
                if let Some(title) = braced(after) {
                    end(&mut open, &mut done, depth, start);
                    open.push(part(plain(title), Kind::Section(depth), t.len()));
                }
            } else if name == "begin" {
                let Some(env) = braced(after) else { continue };
                let body = &after[env.len() + 2..];
                let stop = body.find(&format!("\\end{{{env}}}")).map(|e| {
                    let e = t.len() - body.len() + e;
                    text::line_start(&t[e..], 1) + e
                });
                let float = ["figure", "table", "algorithm", "listing"]
                    .contains(&env.trim_end_matches('*'));
                let inner = &body[..stop.map_or(0, |e| e - (t.len() - body.len()))];
                if is_verbatim(env) {
                    verbatim = Some(env.to_string());
                    break;
                }
                let named = if float {
                    let caption = inner
                        .find("\\caption")
                        .and_then(|c| braced(after_options(&inner[c + 8..])));
                    let label = inner.find("\\label").and_then(|l| braced(&inner[l + 6..]));
                    Some((caption.or(label).unwrap_or(env), Kind::Float))
                } else if env == "frame" {
                    let title = braced(after_options(body)).or_else(|| {
                        inner
                            .find("\\frametitle")
                            .and_then(|c| braced(&inner[c + 11..]))
                    });
                    Some((title.unwrap_or(env), Kind::Slide))
                } else {
                    None
                };
                if let Some((title, kind)) = named {
                    let p = part(plain(title), kind, stop.unwrap_or(next));
                    match open.last_mut() {
                        Some(o) => o.inside.push(p),
                        None => done.push(p),
                    }
                }
            } else if name == "label" {
                if let Some(l) = braced(after) {
                    let p = part(l.to_string(), Kind::Label, span.1);
                    if let Some(o) = open.last_mut() {
                        // (a float's label is the float's)
                        if !(o.inside.iter()).any(|f| f.kind == Kind::Float && f.end > start) {
                            o.inside.push(p);
                        }
                    }
                }
            }
        }
        start = next;
    }
    end(&mut open, &mut done, 0, t.len());
    done
}

/// Whether an environment's text is not read as LaTeX.
pub fn is_verbatim(env: &str) -> bool {
    env.starts_with("verbatim") || ["lstlisting", "minted", "comment"].contains(&env)
}

fn after_options(t: &str) -> &str {
    let t = t.trim_start_matches(['*', ' ']);
    match t.strip_prefix('[') {
        Some(o) => o.split_once(']').map_or("", |(_, r)| r).trim_start(),
        None => t,
    }
}

/// The text of the braces `t` starts with.
fn braced(t: &str) -> Option<&str> {
    let t = t.strip_prefix('{')?;
    let mut depth = 0;
    let mut slash = false;
    for (i, c) in t.char_indices().take(2000) {
        match c {
            _ if slash => {}
            '{' => depth += 1,
            '}' if depth == 0 => return Some(&t[..i]),
            '}' => depth -= 1,
            _ => {}
        }
        slash = c == '\\' && !slash;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(p: &[Part]) -> String {
        let one = |p: &Part| {
            let inside = told(&p.inside);
            let inside = if inside.is_empty() {
                inside
            } else {
                format!("({inside})")
            };
            format!("{}{inside}", p.name)
        };
        p.iter().map(one).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn the_outline_nests() {
        let t = "\\section{A {\\bf b}} \\label{a}\n\\subsection*{A1}\n% \\section{no}\n\\begin{figure}[h]\n\\caption[x]{A fig}\\label{f}\n\\end{figure}\nx\n\\paragraph{P}\n\\subsection{A2}\n\\begin{verbatim}\n\\section{no}\n\\end{verbatim}\n\\section{B}\n\\begin{frame}{Slide}\n\\end{frame}\n";
        let o = outline(t);
        assert_eq!(told(&o), "A b(a A1(A fig P) A2) B(Slide)");
        assert_eq!(&t[o[1].line.0..o[1].line.1], "\\section{B}");
        assert_eq!(o[0].end, o[1].line.0);
        let fig = &o[0].inside[1].inside[0];
        assert!(t[..fig.end].ends_with("\\end{figure}\n"));
    }

    #[test]
    fn the_title_is_found() {
        let t = "% \\title{No}\n\\titlepage \\title[Short]{On {\\TeX}\\\\ and us\\thanks{You}}";
        assert_eq!(title(t).as_deref(), Some("On TeX and us"));
        assert_eq!(title("\\section{A}"), None);
    }

    #[test]
    fn text_reads_as_printed() {
        for (t, p) in [
            ("The {\\TeX}book", "The TeXbook"),
            ("G{\\\"o}del, K\\\"{u}rt", "Gödel, Kürt"),
            ("Erd{\\H o}s \\& \\v{S}ev\\v{c}\\'\\i k", "Erdős & Ševčík"),
            ("Fran\\c{c}ois~{\\O}re \\emph{x}", "François Øre x"),
        ] {
            assert_eq!(plain(t), p);
        }
    }

    #[test]
    fn files_above_are_the_documents_too() {
        let base = crate::WorkDir::new().unwrap();
        let root = base.0.join("a/doc");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(base.0.join("m.tex"), "\\newcommand{\\x}{}").unwrap();
        std::fs::write(root.join("main.tex"), "\\input{../../m} % \\input{../no}").unwrap();
        let mut i = Index::new(&root, &root.join("main.pdf"));
        i.follow([].into_iter());
        let m = base.0.join("m.tex");
        assert_eq!(i.name(&m).as_deref(), Some("^2/m.tex"));
        assert_eq!(i.path("^2/m.tex"), m);
        assert!(i.has(&m) && !i.has(&base.0.join("n.tex")));
        assert!(i.defined(Category::Command).contains_key("x"));
        // What is open is as the editor has it, and what is not asked for
        // any more is gone.
        i.follow([(&*m, "\\newcommand{\\y}{}")].into_iter());
        assert!(i.defined(Category::Command).contains_key("y"));
        i.closed(&m);
        std::fs::write(root.join("main.tex"), "nothing").unwrap();
        i.follow([].into_iter());
        assert!(i.defined(Category::Command).is_empty());
    }

    #[test]
    fn entries_read_as_people_cite() {
        let e = |who: &str| Entry {
            kind: "book".into(),
            who: who.into(),
            title: "T".into(),
            place: String::new(),
            year: "1970".into(),
        };
        assert_eq!(e("Knuth, Donald E.").line(), "Knuth (1970), T");
        assert_eq!(
            e("Donald Knuth and P. Bendix").line(),
            "Knuth and Bendix (1970), T"
        );
        assert_eq!(e("A B and C D and E F").line(), "B et al. (1970), T");
        assert_eq!(e("").line(), "(1970), T");
    }
}
