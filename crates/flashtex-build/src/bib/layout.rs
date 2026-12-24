//! `.bib` files laid out evenly (`flashtex fmt refs.bib`): a field a line,
//! and one blank line at most between two works. Only white space between the
//! parts of an entry is changed, which BibTeX and Biber do not read; values
//! stay as they stand.

use super::read::read;
use crate::fmt::Edit;
use std::ops::Range;

/// What to change in `text`. A work that cannot be read, one with a `%`
/// comment in it, and one after a `%` (to Biber no work) are left alone.
pub fn edits(text: &[u8], step: &str) -> Vec<Edit> {
    let f = read(text, true);
    let mut all: Vec<(Range<usize>, bool)> = (f.entries.iter())
        .map(|e| (e.span.clone(), true))
        .chain(f.pieces.iter().map(|p| (p.span.clone(), false)))
        .filter(|(at, _)| !f.broken.iter().any(|b| at.contains(&b.at.start)))
        .collect();
    all.sort_by_key(|(at, _)| at.start);
    let crlf = text.windows(2).any(|w| w == b"\r\n");
    let newline = if crlf { "\r\n" } else { "\n" };
    let mut to = To {
        text,
        out: vec![],
        newline,
        step,
    };
    let mut end = 0;
    for (at, work) in &all {
        // (what is between two works is left alone but for white space)
        if blank(&text[end..at.start]) {
            let lines = text[end..at.start].iter().filter(|b| **b == b'\n').count();
            let lines = if end == 0 { 0 } else { lines.clamp(1, 2) };
            to.gap(end, at.start, &newline.repeat(lines));
        } else {
            let line = start_of_line(text, at.start);
            if blank(&text[line..at.start]) {
                to.gap(line, at.start, "");
            }
        }
        if let Some(parts) = parts(text, at, *work) {
            if *work {
                to.entry(&parts);
            } else {
                to.piece(&parts);
            }
        }
        end = at.end;
    }
    if end > 0 && blank(&text[end..]) {
        to.gap(end, text.len(), newline);
    }
    to.out
}

struct To<'a> {
    text: &'a [u8],
    out: Vec<Edit>,
    newline: &'a str,
    step: &'a str,
}

impl To<'_> {
    fn gap(&mut self, from: usize, to: usize, text: &str) {
        if &self.text[from..to] != text.as_bytes() {
            let text = text.into();
            self.out.push(Edit { from, to, text });
        }
    }

    /// `@kind{key, name = value, …}`
    fn entry(&mut self, parts: &[Range<usize>]) {
        let is = |n: usize, b: u8| parts.get(n).is_some_and(|p| self.text[p.start] == b);
        // The names of the fields: what is before a `=`, after a `,`.
        let names: Vec<usize> = (3..parts.len())
            .filter(|n| is(n - 1, b',') && is(n + 1, b'='))
            .collect();
        // The width of each name, and how far its `=` is from its start.
        let wide = |n: usize| {
            String::from_utf8_lossy(&self.text[parts[n].clone()])
                .chars()
                .count()
        };
        let far = |n: usize| {
            let (name, eq) = (parts[n].start, parts[n + 1].start);
            let start = start_of_line(self.text, eq);
            let first = start <= name && blank(&self.text[start..name]);
            first.then(|| column(self.text, eq) - column(self.text, name))
        };
        // Where most stand in one column, they keep it; a longer name does
        // not take the others along.
        let most = (names.iter().filter_map(|n| far(*n)))
            .find(|f| names.iter().filter(|n| far(**n) == Some(*f)).count() * 2 > names.len());
        let in_line = |n: usize| most.is_some() && far(n) == most;
        let mut of = names.iter().filter(|n| in_line(**n)).map(|n| wide(*n));
        let first = of.next();
        let lined = of.clone().any(|w| Some(w) != first);
        let most = most.filter(|_| lined).unwrap_or(0);
        let names: Vec<(usize, usize)> = (names.iter())
            .map(|n| (*n, most.saturating_sub(wide(*n)).max(1)))
            .collect();
        let field = format!("{}{}", self.newline, self.step);
        for n in 1..parts.len() {
            let (from, to) = (parts[n - 1].end, parts[n].start);
            let gap = if n <= 2 || is(n, b',') {
                String::new()
            } else if n == parts.len() - 1 {
                match names.is_empty() {
                    true => String::new(),
                    false => self.newline.into(),
                }
            } else if names.iter().any(|(m, _)| *m == n) {
                field.clone()
            } else if let Some((_, pad)) = names.iter().find(|(m, _)| m + 1 == n) {
                " ".repeat(*pad)
            } else {
                self.within(from, to, &format!("{field}{}", self.step))
            };
            self.gap(from, to, &gap);
        }
    }

    /// `@string{name = value}` or `@preamble{value}`
    fn piece(&mut self, parts: &[Range<usize>]) {
        let more = format!("{}{}", self.newline, self.step);
        for n in 1..parts.len() {
            let (from, to) = (parts[n - 1].end, parts[n].start);
            let gap = match &self.text[from..to] {
                _ if n <= 2 || n == parts.len() - 1 => String::new(),
                // (strings in line with those above and below stay so)
                b if self.text[to] == b'=' && !b.is_empty() && !b.contains(&b'\n') => continue,
                _ => self.within(from, to, &more),
            };
            self.gap(from, to, &gap);
        }
    }

    /// After a `=`, and between the pieces of a value: those are on one line
    /// or on two as they were.
    fn within(&self, from: usize, to: usize, more: &str) -> String {
        match self.text[from..to].contains(&b'\n') && self.text[from - 1] != b'=' {
            true => more.into(),
            false => " ".into(),
        }
    }
}

fn blank(b: &[u8]) -> bool {
    b.iter().all(u8::is_ascii_whitespace)
}

fn start_of_line(text: &[u8], at: usize) -> usize {
    (text[..at].iter().rposition(|b| *b == b'\n')).map_or(0, |n| n + 1)
}

/// How far `at` is from the start of its line, tabs by eight.
fn column(text: &[u8], at: usize) -> usize {
    (String::from_utf8_lossy(&text[start_of_line(text, at)..at]).chars()).fold(0, |n, c| match c {
        '\t' => n / 8 * 8 + 8,
        _ => n + 1,
    })
}

/// The parts of what is at `at`: `@kind`, `{`, then names, numbers, whole
/// `{…}` and `"…"`, `,`, `=` and `#`, and the last `}`. None: there is a
/// comment between them.
fn parts(text: &[u8], at: &Range<usize>, work: bool) -> Option<Vec<Range<usize>>> {
    let mut out: Vec<Range<usize>> = vec![];
    let mut i = at.start;
    while i < at.end {
        let from = i;
        // (a key may have in it what a name may not)
        let key = work && out.len() == 2;
        match text[i] {
            b if b.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b'%' => return None,
            b',' | b'=' | b'#' if !key || text[i] == b',' => i += 1,
            _ if out.len() == 1 || i == at.end - 1 => i += 1,
            q @ (b'{' | b'"') if !key => {
                let mut depth = 0;
                i += 1;
                while i < at.end {
                    match text[i] {
                        b'"' if q == b'"' && depth == 0 => break,
                        b'}' if depth == 0 => break,
                        b'{' => depth += 1,
                        b'}' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                }
                i += 1;
            }
            _ => {
                let ends = |b: u8| match key {
                    true => b == b',',
                    false => b"{}()\"=,#%".contains(&b),
                };
                i += 1;
                while i < at.end - 1 && !text[i].is_ascii_whitespace() && !ends(text[i]) {
                    i += 1;
                }
            }
        }
        out.push(from..i.min(at.end));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fmt::apply;

    /// What a database holds, wherever it is.
    fn holds(t: &[u8]) -> (Vec<String>, Vec<String>) {
        let f = read(t, false);
        let works = f.entries.iter();
        let works = works.map(|e| format!("{} {} {:?} {:?}", e.kind, e.key, e.fields, e.names));
        let pieces = f.pieces.iter().map(|p| format!("{} {:?}", p.name, p.names));
        (works.collect(), pieces.collect())
    }

    fn laid(src: &[u8]) -> Vec<u8> {
        let edits = edits(src, "  ");
        for e in &edits {
            assert!(
                blank(&src[e.from..e.to]) && blank(e.text.as_bytes()),
                "{e:?}"
            );
        }
        assert!(edits.windows(2).all(|w| w[0].to <= w[1].from), "{edits:?}");
        let new = apply(src, &edits);
        assert_eq!(holds(src), holds(&new));
        new
    }

    fn gives(src: &str, want: &str) {
        let new = String::from_utf8(laid(src.as_bytes())).unwrap();
        assert_eq!(new, want, "{src:?}");
        let again = String::from_utf8(laid(want.as_bytes())).unwrap();
        assert_eq!(again, want, "again: {src:?}");
    }

    #[test]
    fn a_field_a_line() {
        gives(
            "\n@article { a:1 , title={The  {T}\n book},year = 1984 , month=jan#\"~1\"\n  }@misc(b,note=\"x\",)\n\n\n\n@misc{c}",
            "@article{a:1,\n  title = {The  {T}\n book},\n  year = 1984,\n  month = jan # \"~1\"\n}\n\
             @misc(b,\n  note = \"x\",\n)\n\n@misc{c}\n",
        );
        gives(
            "@misc{a,\r\n title={x}}\r\n",
            "@misc{a,\r\n  title = {x}\r\n}\r\n",
        );
        gives("@misc{,title={x}}", "@misc{,title={x}}");
        gives("", "");
        gives("notes only  \n\n\n", "notes only  \n\n\n");
    }

    #[test]
    fn names_in_line_stay_so() {
        // one that is too long for the column does not move the others
        gives(
            "@misc{a,\n    author = {A},\n    title  = {T},\n  note   =1,\n    howpublished = {}}\n",
            "@misc{a,\n  author = {A},\n  title  = {T},\n  note   = 1,\n  howpublished = {}\n}\n",
        );
        gives(
            "@misc{a,\n\tauthor\t= {A},\n\ttitle\t= {T},\n\tyear= 1\n}\n",
            "@misc{a,\n  author  = {A},\n  title   = {T},\n  year    = 1\n}\n",
        );
        gives(
            "@misc{a,\n  author= {A},\n  title = {T}\n}\n",
            "@misc{a,\n  author = {A},\n  title = {T}\n}\n",
        );
        for t in [
            "@misc{a, author = {A}, title = {T}}\n",
            "@misc{a, author={A}, title={T}}\n",
            "@misc{a,\nauthor =\n{A},\ntitle\n= {T}}\n",
        ] {
            gives(t, "@misc{a,\n  author = {A},\n  title = {T}\n}\n");
        }
    }

    #[test]
    fn strings_and_preambles() {
        gives(
            "@string{ jan=\"January\" }\n@string{f   ={F}}\n@STRING(x = {a}#\n   jan)\n@preamble{ \"\\a\"  # x }\n",
            "@string{jan = \"January\"}\n@string{f   = {F}}\n@STRING(x = {a} #\n  jan)\n@preamble{\"\\a\" # x}\n",
        );
    }

    #[test]
    fn what_is_left_alone() {
        for t in [
            "@misc{a, % note\n title={x}}\n",
            "% @misc{old, title={x}}\n@misc{b}\n",
            "@misc{a,\n title={x}\n year=1}\n",
            "@misc{a,\n title={x,\n year=1}\n",
            "@Comment{jabref-meta: databaseType:bibtex;}\n",
            "see @misc{a, title={x}} here\n",
        ] {
            let new = String::from_utf8(laid(t.as_bytes())).unwrap();
            let same = t.starts_with("see");
            assert!(same || new == t, "{t} gave {new}");
        }
        gives(
            "  Notes.\n\n\n   @misc{a}\n\n\n  more\n",
            "  Notes.\n\n\n@misc{a}\n\n\n  more\n",
        );
    }

    #[test]
    fn the_databases_here_hold_what_they_held() {
        fn all(d: &std::path::Path, f: &mut dyn FnMut(&std::path::Path)) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                if e.file_type().unwrap().is_dir() {
                    all(&p, f);
                } else if p.extension().is_some_and(|e| e == "bib") {
                    f(&p);
                }
            }
        }
        let mut n = 0;
        let top = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures");
        all(top.as_ref(), &mut |p| {
            let new = laid(&std::fs::read(p).unwrap());
            assert_eq!(laid(&new), new, "again: {}", p.display());
            n += 1;
        });
        assert!(n > 3, "{n}");
    }
}
