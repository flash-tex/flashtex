//! `.bib` files, read as leniently as BibTeX does: what it does not
//! understand is passed over, and said.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// One work.
#[derive(Debug, Default, PartialEq)]
pub struct Entry {
    pub kind: String,
    pub key: String,
    pub line: usize,
    pub fields: BTreeMap<String, String>,
    /// Where each field is.
    pub lines: BTreeMap<String, usize>,
    /// Names of `@string`s in its values, in small letters.
    pub names: BTreeSet<String>,
    /// All of it, from its `@`.
    pub span: Range<usize>,
}

/// A `@string` or a `@preamble` (which has no name).
#[derive(Debug, Default, PartialEq)]
pub struct Piece {
    pub name: String,
    pub names: BTreeSet<String>,
    pub span: Range<usize>,
}

#[derive(Debug, Default)]
pub struct File {
    pub entries: Vec<Entry>,
    pub pieces: Vec<Piece>,
    /// The first `%` comment in each entry: Biber reads past it, BibTeX
    /// reads no more of that entry.
    pub comments: Vec<(usize, String)>,
    /// What cannot be read: the line, and why.
    pub broken: Vec<(usize, String)>,
}

pub fn entries(text: &[u8]) -> Vec<Entry> {
    read(text, false).entries
}

/// `biber`: as Biber does, to which a line after `%` is a comment between
/// entries too.
pub fn read(text: &[u8], biber: bool) -> File {
    let mut out = File::default();
    let mut p = Parser {
        b: text,
        i: 0,
        line: 1,
        names: BTreeSet::new(),
        comment: None,
    };
    while p.to(|c| c == b'@' || (biber && c == b'%')) {
        if p.peek() == Some(b'%') {
            p.to(|c| c == b'\n');
            continue;
        }
        let from = p.i;
        p.step();
        let kind = p.word().to_ascii_lowercase();
        p.space();
        let close = match p.peek() {
            Some(b'{') => b'}',
            Some(b'(') => b')',
            _ => continue,
        };
        p.step();
        p.space();
        let line = p.line;
        match kind.as_str() {
            "comment" => continue, // (an `@` inside starts an entry, for BibTeX too)
            "preamble" | "string" => {
                let mut name = String::new();
                if kind == "string" {
                    name = p.word().to_ascii_lowercase();
                    p.space();
                    if name.is_empty() || p.peek() != Some(b'=') {
                        let why = "this @string has no name and value".into();
                        out.broken.push((line, why));
                        continue;
                    }
                    p.step();
                }
                p.value();
                let names = std::mem::take(&mut p.names);
                if p.peek() != Some(close) {
                    let why = format!("this @{kind} does not end as it should");
                    out.broken.push((line, why));
                    continue;
                }
                p.step();
                let span = from..p.i;
                out.pieces.push(Piece { name, names, span });
                continue;
            }
            _ => {}
        }
        p.comment = None;
        let key = p.until(|c| c == b',' || c == close || c.is_ascii_whitespace());
        let mut e = Entry {
            kind,
            key,
            line,
            ..Entry::default()
        };
        let mut broken = None;
        let mut last = None;
        loop {
            p.space();
            if p.peek() == Some(close) {
                p.step();
                break;
            }
            if p.peek() != Some(b',') {
                broken = Some(match (&last, p.peek()) {
                    (Some((name, at)), None) => {
                        (*at, format!("the {name} of {} is never closed", e.key))
                    }
                    // (a brace is missing, somewhere up to here)
                    (last, Some(b'@')) => {
                        let at = last.as_ref().map_or(line, |l| l.1);
                        let why = format!("{} is not closed before the next one begins", e.key);
                        (at, why)
                    }
                    (None, None) => (line, format!("{} is never closed", e.key)),
                    (Some((name, _)), _) => (
                        p.line,
                        format!("a comma is missing after the {name} of {}", e.key),
                    ),
                    (None, _) => (
                        p.line,
                        format!("a comma is missing after the key {}", e.key),
                    ),
                });
                break;
            }
            p.step();
            p.space();
            if p.peek() == Some(close) {
                p.step();
                break;
            }
            let at = p.line;
            let name = p.word().to_ascii_lowercase();
            p.space();
            if name.is_empty() || p.peek() != Some(b'=') {
                broken = Some(match (name.is_empty(), p.peek()) {
                    (true, None) => (line, format!("{} is never closed", e.key)),
                    (true, Some(b'@')) => (
                        line,
                        format!("{} is not closed before the next one begins", e.key),
                    ),
                    (true, _) => (
                        p.line,
                        format!("{} has something here that is no field", e.key),
                    ),
                    _ => (at, format!("{} has no value for its {name}", e.key)),
                });
                break;
            }
            p.step();
            let value = p.value();
            last = Some((name.clone(), at));
            e.lines.entry(name.clone()).or_insert(at);
            e.fields.entry(name).or_insert(value);
        }
        e.names = std::mem::take(&mut p.names);
        e.span = from..p.i.min(text.len());
        if e.key.is_empty() {
            out.broken.push((line, "a work without a key".into()));
            continue;
        }
        if let Some(at) = p.comment.take() {
            out.comments.push((at, e.key.clone()));
        }
        out.broken.extend(broken);
        out.entries.push(e);
    }
    out
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
    line: usize,
    /// The names of strings met in values.
    names: BTreeSet<String>,
    /// The line of the first comment passed over.
    comment: Option<usize>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn step(&mut self) {
        if self.peek() == Some(b'\n') {
            self.line += 1;
        }
        self.i += 1;
    }

    /// On to a byte `at` holds for; false at the end.
    fn to(&mut self, at: impl Fn(u8) -> bool) -> bool {
        while let Some(c) = self.peek() {
            if at(c) {
                return true;
            }
            self.step();
        }
        false
    }

    fn space(&mut self) {
        while self.to(|c| !c.is_ascii_whitespace()) && self.peek() == Some(b'%') {
            self.comment.get_or_insert(self.line);
            self.to(|c| c == b'\n');
        }
    }

    fn until(&mut self, at: impl Fn(u8) -> bool) -> String {
        let from = self.i.min(self.b.len());
        self.to(at);
        String::from_utf8_lossy(&self.b[from..self.i.max(from)]).into_owned()
    }

    fn word(&mut self) -> String {
        self.until(|c| c.is_ascii_whitespace() || b"{}()\"=,#%'@".contains(&c))
    }

    /// `{…}`, `"…"`, a number or a string's name, joined by `#`; and the
    /// space after it.
    fn value(&mut self) -> String {
        let mut out = String::new();
        loop {
            self.space();
            match self.peek() {
                Some(q @ (b'{' | b'"')) => {
                    self.step();
                    let from = self.i;
                    let mut depth = 0;
                    while let Some(c) = self.peek() {
                        match c {
                            b'"' if q == b'"' && depth == 0 => break,
                            b'}' if depth == 0 => break,
                            b'{' => depth += 1,
                            b'}' => depth -= 1,
                            _ => {}
                        }
                        self.step();
                    }
                    out.push_str(&String::from_utf8_lossy(&self.b[from..self.i]));
                    if self.peek().is_some() {
                        self.step();
                    }
                }
                _ => {
                    let word = self.word();
                    if !word.bytes().all(|c| c.is_ascii_digit()) {
                        self.names.insert(word.to_ascii_lowercase());
                    }
                    out.push_str(&word);
                }
            }
            self.space();
            if self.peek() != Some(b'#') {
                return out;
            }
            self.step();
        }
    }
}

/// A title or a name to compare: its letters and digits, without commands,
/// braces and case.
pub fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            // `\emph{x}`, `\"o`: the command goes, its text stays
            while chars.peek().is_some_and(char::is_ascii_alphabetic) {
                chars.next();
            }
        } else if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        }
    }
    out
}

pub fn doi(e: &Entry) -> Option<String> {
    let d = e.fields.get("doi")?.trim().to_ascii_lowercase();
    let at = d.find("10.")?;
    Some(d[at..].trim_end_matches(['/', '.']).to_string())
}

/// What two entries of one work have alike: the kind, title, authors and
/// year (a talk and the article made of it are two works).
pub fn looks(e: &Entry) -> Option<[String; 4]> {
    let of = |k: &str| {
        let v = e.fields.get(k).map(|v| plain(v))?;
        (!v.is_empty()).then_some(v)
    };
    Some([e.kind.clone(), of("title")?, of("author")?, of("year")?])
}

/// The same work beyond doubt: one DOI, or all that is known alike.
pub fn same(a: &Entry, b: &Entry) -> bool {
    match (doi(a), doi(b)) {
        (Some(x), Some(y)) => x == y,
        _ => looks(a).is_some_and(|l| Some(l) == looks(b)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_is_read() {
        let t = "% notes\n@article{one, author={A. {Kn}uth}, title={The {TeX}book, \\emph{again}}, year=1984}\n\
            @comment{x}\n@String{Ag = \"Again\" # x}@Article (two,\n  author = \"A. Knuth\",\n  title = \"The TeXbook, \" # AG,\n  year={1984},)\n\
            @book{three, title={No {author}}, publisher={P}}\n@misc{four}\n@preamble{\"\\x\"}";
        let f = read(t.as_bytes(), false);
        let keys: Vec<_> = (f.entries.iter())
            .map(|e| (e.kind.as_str(), e.key.as_str(), e.line))
            .collect();
        assert_eq!(
            keys,
            [
                ("article", "one", 2),
                ("article", "two", 4),
                ("book", "three", 8),
                ("misc", "four", 9)
            ]
        );
        let e = &f.entries;
        assert_eq!(e[1].fields["title"], "The TeXbook, AG");
        assert_eq!(e[1].fields["year"], "1984");
        assert_eq!(e[1].lines["year"], 7);
        assert_eq!(e[1].names, ["ag".to_string()].into());
        assert_eq!(e[2].fields["title"], "No {author}");
        assert_eq!(&t[e[3].span.clone()], "@misc{four}");
        assert!(t[e[1].span.clone()].ends_with("{1984},)"));
        assert!(f.broken.is_empty(), "{:?}", f.broken);
        let pieces: Vec<_> = f.pieces.iter().map(|p| &t[p.span.clone()]).collect();
        assert_eq!(
            pieces,
            ["@String{Ag = \"Again\" # x}", "@preamble{\"\\x\"}"]
        );
        assert_eq!(f.pieces[0].name, "ag");
    }

    #[test]
    fn comments() {
        let t = "% @misc{old, year=1}\n@misc{a, % }\n title={50% x}, % {\n % y\n year=1 % z\n}\n@misc{b}";
        let f = read(t.as_bytes(), true);
        assert_eq!(f.entries.len(), 2);
        assert_eq!(f.entries[0].fields["title"], "50% x");
        assert_eq!(f.entries[0].fields["year"], "1");
        assert_eq!(f.comments, [(2, "a".to_string())]);
        assert!(f.broken.is_empty(), "{:?}", f.broken);
        assert_eq!(read(t.as_bytes(), false).entries.len(), 3);
    }

    #[test]
    fn what_cannot_be_read_is_said() {
        for (t, line, why) in [
            (
                "@misc{a,\n title={x}\n year=1}",
                3,
                "a comma is missing after the title of a",
            ),
            (
                "@misc{a title={x}}",
                1,
                "a comma is missing after the key a",
            ),
            (
                "@misc{a,\n title={x,\n year=1}\n\n@misc{b}",
                2,
                "a is not closed before the next one begins",
            ),
            ("@misc{a,\n title={x}", 2, "the title of a is never closed"),
            ("@misc{a, title}", 1, "a has no value for its title"),
            (
                "@misc{a, title={x}, {y}}",
                1,
                "a has something here that is no field",
            ),
            ("@misc{a", 1, "a is never closed"),
            (
                "@misc{a,\n\n@misc{b}",
                1,
                "a is not closed before the next one begins",
            ),
            ("@misc{a,", 1, "a is never closed"),
            ("@misc{, title={x}}", 1, "a work without a key"),
            ("@string{x}", 1, "this @string has no name and value"),
            (
                "@string{x=y z}",
                1,
                "this @string does not end as it should",
            ),
        ] {
            assert_eq!(
                read(t.as_bytes(), false).broken,
                [(line, why.to_string())],
                "{t}"
            );
        }
    }
}
