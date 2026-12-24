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
    /// The byte its value begins at, of a field whose value is one piece.
    pub starts: BTreeMap<String, usize>,
    /// The key's bytes.
    pub at: Range<usize>,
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

/// What cannot be read.
#[derive(Debug, PartialEq)]
pub struct Broken {
    pub line: usize,
    /// The bytes that show it.
    pub at: Range<usize>,
    pub why: String,
    /// A comma would do, after `at`.
    pub comma: bool,
}

#[derive(Debug, Default)]
pub struct File {
    pub entries: Vec<Entry>,
    pub pieces: Vec<Piece>,
    /// The first `%` comment in each entry, its line and place and the key:
    /// Biber reads past it, BibTeX reads no more of that entry.
    pub comments: Vec<(usize, Range<usize>, String)>,
    pub broken: Vec<Broken>,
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
        start: None,
        end: 0,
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
                        out.broken.push(p.broken(line, from, why));
                        continue;
                    }
                    p.step();
                }
                p.value();
                let names = std::mem::take(&mut p.names);
                if p.peek() != Some(close) {
                    let why = format!("this @{kind} does not end as it should");
                    out.broken.push(p.broken(line, from, why));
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
        let start = p.i;
        let key = p.until(|c| c == b',' || c == close || c.is_ascii_whitespace());
        let mut e = Entry {
            kind,
            key,
            line,
            at: start..p.i,
            ..Entry::default()
        };
        let mut broken = None;
        let mut last: Option<(String, usize, usize)> = None;
        p.end = p.i;
        loop {
            p.space();
            if p.peek() == Some(close) {
                p.step();
                break;
            }
            if p.peek() != Some(b',') {
                broken = Some(match (&last, p.peek()) {
                    (Some((name, line, at)), None) => {
                        let why = format!("the {name} of {} is never closed", e.key);
                        p.broken(*line, *at, why)
                    }
                    // (a brace is missing, somewhere up to here)
                    (last, Some(b'@')) => {
                        let (line, at) = last.as_ref().map_or((line, start), |l| (l.1, l.2));
                        p.broken(line, at, next(&e.key))
                    }
                    (None, None) => p.broken(line, start, never(&e.key)),
                    (last, _) => {
                        let what = match last {
                            Some((name, ..)) => format!("{name} of"),
                            None => "key".into(),
                        };
                        let mut from = p.end.saturating_sub(1);
                        while from > 0 && text[from] & 0xC0 == 0x80 {
                            from -= 1;
                        }
                        Broken {
                            line: p.line,
                            at: from..p.end,
                            why: format!("a comma is missing after the {what} {}", e.key),
                            comma: true,
                        }
                    }
                });
                break;
            }
            p.step();
            p.space();
            if p.peek() == Some(close) {
                p.step();
                break;
            }
            let (at, place) = (p.line, p.i);
            let name = p.word().to_ascii_lowercase();
            p.space();
            if name.is_empty() || p.peek() != Some(b'=') {
                broken = Some(match (name.is_empty(), p.peek()) {
                    (true, None) => p.broken(line, start, never(&e.key)),
                    (true, Some(b'@')) => p.broken(line, start, next(&e.key)),
                    (true, _) => {
                        let why = format!("{} has something here that is no field", e.key);
                        p.broken(p.line, p.i, why)
                    }
                    _ => p.broken(at, place, format!("{} has no value for its {name}", e.key)),
                });
                break;
            }
            p.step();
            let value = p.value();
            last = Some((name.clone(), at, place));
            if let Some(start) = p.start.filter(|_| !e.fields.contains_key(&name)) {
                e.starts.insert(name.clone(), start);
            }
            e.lines.entry(name.clone()).or_insert(at);
            e.fields.entry(name).or_insert(value);
        }
        e.names = std::mem::take(&mut p.names);
        e.span = from..p.i.min(text.len());
        if e.key.is_empty() {
            let why = "a work without a key".into();
            out.broken.push(p.broken(line, from, why));
            continue;
        }
        if let Some((line, at)) = p.comment.take() {
            out.comments.push((line, p.rest(at), e.key.clone()));
        }
        out.broken.extend(broken);
        out.entries.push(e);
    }
    out
}

fn never(key: &str) -> String {
    format!("{key} is never closed")
}

fn next(key: &str) -> String {
    format!("{key} is not closed before the next one begins")
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
    line: usize,
    /// The names of strings met in values.
    names: BTreeSet<String>,
    /// The first comment passed over: its line, and where it begins.
    comment: Option<(usize, usize)>,
    /// Where the last value begins, when it is one piece, and ends.
    start: Option<usize>,
    end: usize,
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

    /// From `at` to the end of what is on its line.
    fn rest(&self, at: usize) -> Range<usize> {
        let line = self.b[at..].split(|c| *c == b'\n').next().unwrap_or(&[]);
        at..at + line.trim_ascii_end().len()
    }

    fn broken(&self, line: usize, at: usize, why: String) -> Broken {
        Broken {
            line,
            at: self.rest(at),
            why,
            comma: false,
        }
    }

    fn space(&mut self) {
        while self.to(|c| !c.is_ascii_whitespace()) && self.peek() == Some(b'%') {
            self.comment.get_or_insert((self.line, self.i));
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
        let mut first = true;
        loop {
            self.space();
            self.start = None;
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
                    let piece = &self.b[from..self.i];
                    out.push_str(&String::from_utf8_lossy(piece));
                    self.start = (first && std::str::from_utf8(piece).is_ok()).then_some(from);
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
            self.end = self.i;
            self.space();
            if self.peek() != Some(b'#') {
                return out;
            }
            first = false;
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
        assert_eq!(&t[e[0].at.clone()], "one");
        let title = |e: &Entry| e.starts.get("title").map(|n| &t[*n..n + 6]);
        assert_eq!(title(&e[0]), Some("The {T"));
        assert_eq!(title(&e[1]), None, "of two pieces");
    }

    #[test]
    fn comments() {
        let t = "% @misc{old, year=1}\n@misc{a, % }\n title={50% x}, % {\n % y\n year=1 % z\n}\n@misc{b}";
        let f = read(t.as_bytes(), true);
        assert_eq!(f.entries.len(), 2);
        assert_eq!(f.entries[0].fields["title"], "50% x");
        assert_eq!(f.entries[0].fields["year"], "1");
        assert_eq!(f.comments.len(), 1);
        let (line, at, key) = &f.comments[0];
        assert_eq!((*line, &t[at.clone()], key.as_str()), (2, "% }", "a"));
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
            let broken = read(t.as_bytes(), false).broken;
            let [b] = broken.as_slice() else {
                panic!("{t}: {broken:?}")
            };
            assert_eq!((b.line, b.why.as_str()), (line, why), "{t}");
            // (what shows it is on that line, but for a comma that the line
            // before lacks)
            let from = t[..b.at.start].matches('\n').count() + 1;
            assert!(from == line || b.comma && from < line, "{t}: {b:?}");
            assert!(!t[b.at.clone()].is_empty(), "{t}");
            if b.comma {
                let mut t = t.to_string();
                t.insert(b.at.end, ',');
                assert_eq!(read(t.as_bytes(), false).broken, [], "{t}");
            }
        }
    }
}
