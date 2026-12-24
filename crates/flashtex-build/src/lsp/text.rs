//! Places in a text as editors name them (a line and UTF-16 units in it, both
//! from 0), and files as they name them (`file:` URIs).

use flashtex_display_list::json::{obj, Json};
use std::path::{Path, PathBuf};

/// The byte offset of a line's start; the text's end for a line beyond it.
pub fn line_start(text: &str, line: usize) -> usize {
    if line == 0 {
        return 0;
    }
    text.bytes()
        .enumerate()
        .filter(|(_, b)| *b == b'\n')
        .nth(line - 1)
        .map_or(text.len(), |(i, _)| i + 1)
}

/// The line that starts at `start`, without its end.
pub fn line_at(text: &str, start: usize) -> &str {
    let rest = &text[start..];
    let line = &rest[..rest.find('\n').unwrap_or(rest.len())];
    line.strip_suffix('\r').unwrap_or(line)
}

/// The byte offset of a place. One beyond its line means the line's end.
pub fn offset(text: &str, line: usize, units: usize) -> usize {
    let start = line_start(text, line);
    let mut left = units;
    for (i, c) in line_at(text, start).char_indices() {
        if left < c.len_utf16() {
            return start + i;
        }
        left -= c.len_utf16();
    }
    start + line_at(text, start).len()
}

/// The place of a byte offset (of the letter it is in).
pub fn place(text: &str, offset: usize) -> (usize, usize) {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let before = &text[..offset];
    let line = before.bytes().filter(|b| *b == b'\n').count();
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    (line, before[start..].encode_utf16().count())
}

pub fn position((line, units): (usize, usize)) -> Json {
    obj([
        ("line", Json::Int(line as i64)),
        ("character", Json::Int(units as i64)),
    ])
}

/// The range of bytes `from..to`.
pub fn range(text: &str, from: usize, to: usize) -> Json {
    obj([
        ("start", position(place(text, from))),
        ("end", position(place(text, to))),
    ])
}

/// A text's lines, for many places in it.
pub struct Lines<'a> {
    text: &'a str,
    starts: Vec<usize>,
}

impl Lines<'_> {
    pub fn of(text: &str) -> Lines<'_> {
        let ends = text.match_indices('\n').map(|(i, _)| i + 1);
        Lines {
            text,
            starts: std::iter::once(0).chain(ends).collect(),
        }
    }

    pub fn range(&self, from: usize, to: usize) -> Json {
        let place = |at: usize| {
            let line = self.starts.partition_point(|s| *s <= at) - 1;
            (
                line,
                place(&self.text[self.starts[line]..], at - self.starts[line]).1,
            )
        };
        obj([
            ("start", position(place(from))),
            ("end", position(place(to))),
        ])
    }
}

/// The byte offset a message's position means in `text`.
pub fn at(text: &str, position: &Json) -> Option<usize> {
    let n = |key| usize::try_from(position.int_field(key)?).ok();
    Some(offset(text, n("line")?, n("character")?))
}

/// One of `didChange`'s changes: a range replaced, or the whole text.
/// The byte offset where what was typed ends.
pub fn change(text: &mut String, change: &Json) -> Option<usize> {
    let new = change.str_field("text")?;
    match change.get("range") {
        Some(r) => {
            let from = at(text, r.get("start")?)?;
            let to = at(text, r.get("end")?)?;
            text.replace_range(from..to.max(from), new);
            Some(from + new.len())
        }
        None => {
            *text = new.to_string();
            None
        }
    }
}

/// `file:///C%3A/a%20b.tex` as a path; other schemes are no files.
pub fn path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = &rest[rest.find('/')?..];
    let mut bytes = Vec::with_capacity(rest.len());
    let mut it = rest.bytes();
    while let Some(b) = it.next() {
        if b == b'%' {
            let hex = [it.next()?, it.next()?];
            let hex = std::str::from_utf8(&hex).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
        } else {
            bytes.push(b);
        }
    }
    let path = String::from_utf8(bytes).ok()?;
    let drive = path.as_bytes().get(2) == Some(&b':');
    Some(if cfg!(windows) && drive {
        path[1..].replace('/', "\\").into()
    } else {
        path.into()
    })
}

pub fn uri(path: &Path) -> String {
    let path = path.to_string_lossy();
    let mut out = String::from("file://");
    if !path.starts_with('/') {
        out.push('/');
    }
    for b in path.bytes() {
        match b {
            b'\\' if cfg!(windows) => out.push('/'),
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = "a\r\nπ😀x\nlast";

    #[test]
    fn places_count_utf16() {
        // (😀 is two units and four bytes)
        for (at, to) in [
            ((0, 0), 0),
            ((0, 9), 1),
            ((1, 0), 3),
            ((1, 1), 5),
            ((1, 3), 9),
            ((1, 4), 10),
            ((2, 4), 15),
            ((7, 0), 15),
        ] {
            assert_eq!(offset(T, at.0, at.1), to, "{at:?}");
        }
        for at in [0, 3, 5, 9, 10, 11, 15] {
            let (l, u) = place(T, at);
            assert_eq!(offset(T, l, u), at);
        }
        // (within a letter: its start)
        assert_eq!(place(T, 7), (1, 1));
        assert_eq!(offset(T, 1, 2), 5);
    }

    #[test]
    fn lines_give_the_same_ranges() {
        let t = "a\n\né𝒳 b\r\nc";
        let lines = Lines::of(t);
        for (from, _) in t.char_indices() {
            assert_eq!(lines.range(from, t.len()), range(t, from, t.len()));
        }
    }

    #[test]
    fn changes_are_made() {
        let mut t = String::from(T);
        let j = |t: &str| Json::parse(t).unwrap();
        let c = j(
            r#"{"range":{"start":{"line":1,"character":1},"end":{"line":2,"character":1}},"text":"yy\n"}"#,
        );
        assert_eq!(change(&mut t, &c), Some(8));
        assert_eq!(t, "a\r\nπyy\nast");
        assert_eq!(change(&mut t, &j(r#"{"text":"new"}"#)), None);
        assert_eq!(t, "new");
    }

    #[test]
    fn uris_name_files() {
        assert_eq!(path("untitled:Untitled-1"), None);
        assert_eq!(path("file:///a%2"), None);
        #[cfg(not(windows))]
        {
            assert_eq!(uri(Path::new("/a b/é+.tex")), "file:///a%20b/%C3%A9%2B.tex");
            assert_eq!(
                path("file:///a%20b/%C3%A9%2B.tex"),
                Some("/a b/é+.tex".into())
            );
            assert_eq!(path("file://localhost/a.tex"), Some("/a.tex".into()));
        }
        #[cfg(windows)]
        {
            assert_eq!(uri(Path::new("C:\\a b\\c.tex")), "file:///C%3A/a%20b/c.tex");
            assert_eq!(
                path("file:///c%3A/a%20b/c.tex"),
                Some("c:\\a b\\c.tex".into())
            );
        }
    }
}
