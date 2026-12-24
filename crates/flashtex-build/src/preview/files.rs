//! The project's files as they change, and where in one the change was.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Each file's time and size.
pub type Seen = BTreeMap<PathBuf, (u128, u64)>;

/// What TeX, its tools and editors write beside the sources: no source.
fn written(name: &str) -> bool {
    const ENDS: [&str; 27] = [
        "~",
        ".aux",
        ".log",
        ".out",
        ".toc",
        ".lof",
        ".lot",
        ".fls",
        ".fdb_latexmk",
        ".synctex",
        ".synctex.gz",
        ".synctex(busy)",
        ".blg",
        ".bcf",
        ".run.xml",
        ".idx",
        ".ilg",
        ".nav",
        ".snm",
        ".vrb",
        ".glo",
        ".acn",
        ".swp",
        ".swx",
        ".tmp",
        ".lock",
        ".part",
    ];
    name.starts_with('.')
        || name.starts_with('#')
        || name == "4913" // (Vim's, to see whether it may write)
        || ENDS.iter().any(|e| name.ends_with(e))
}

/// The files under `root` that may be sources, but `own` (the document's
/// PDF, which another program may write there).
pub fn scan(root: &Path, own: &Path) -> Seen {
    fn walk(d: &Path, depth: usize, own: &Path, seen: &mut Seen) {
        let Ok(entries) = std::fs::read_dir(d) else {
            return;
        };
        for e in entries.flatten() {
            if written(&e.file_name().to_string_lossy()) {
                continue;
            }
            let path = e.path();
            // (`metadata` of the path: a linked file's changes count)
            let Ok(m) = std::fs::metadata(&path) else {
                continue;
            };
            if m.is_dir() {
                if depth < 8 {
                    walk(&path, depth + 1, own, seen);
                }
            } else if path != own && seen.len() < 20_000 {
                let t = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos());
                seen.insert(path, (t, m.len()));
            }
        }
    }
    let mut seen = Seen::new();
    walk(root, 0, own, &mut seen);
    seen
}

/// The files that are new or differ in `now`.
pub fn changed(was: &Seen, now: &Seen) -> Vec<PathBuf> {
    now.iter()
        .filter(|(p, s)| was.get(*p) != Some(s))
        .map(|(p, _)| p.clone())
        .collect()
}

/// Files whose text is on the pages, so that an edit in one has a place there.
pub fn typed_in(p: &Path) -> bool {
    let end = p
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    ["tex", "ltx", "sty", "cls", "tikz", "pgf", "bbl", "inc"].contains(&end.as_str())
}

/// A source's text, unless it is large or is not text.
pub fn text(p: &Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    if m.len() > 4_000_000 {
        return None;
    }
    let bytes = std::fs::read(p).ok()?;
    (!bytes.contains(&0)).then(|| String::from_utf8_lossy(&bytes).into_owned())
}

/// Where `now` stops differing from `was`: the line (from 1) and the byte
/// column in it. That is where the person who typed the change is.
pub fn edited(was: &str, now: &str) -> Option<(u32, usize)> {
    if was == now {
        return None;
    }
    let (a, b) = (was.as_bytes(), now.as_bytes());
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let most = a.len().min(b.len()) - head;
    let tail = (a.iter().rev().zip(b.iter().rev()).take(most))
        .take_while(|(x, y)| x == y)
        .count();
    let end = b.len() - tail;
    let before = &b[..end];
    let line = before.iter().filter(|c| **c == b'\n').count() as u32 + 1;
    let column = before.iter().rev().take_while(|c| **c != b'\n').count();
    // A line taken out, or one typed with its end: the line before is where.
    if column == 0 && line > 1 && end > head {
        let last = before[..end - 1]
            .iter()
            .rev()
            .take_while(|c| **c != b'\n')
            .count();
        return Some((line - 1, last));
    }
    Some((line, column))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_where_it_ends() {
        let was = "one\ntwo three\nfour\n";
        assert_eq!(edited(was, was), None);
        assert_eq!(edited(was, "one\ntwo new three\nfour\n"), Some((2, 8)));
        assert_eq!(edited(was, "one\nfour\n"), Some((2, 0)));
        assert_eq!(edited(was, "one\ntwo three\nadded\nfour\n"), Some((3, 5)));
        assert_eq!(edited(was, "one\ntwo three\nfour\nfive"), Some((4, 4)));
        assert_eq!(edited("", "x"), Some((1, 1)));
        assert_eq!(edited("aaa", "aa"), Some((1, 2)));
    }

    #[test]
    fn what_tex_and_editors_write_is_no_source() {
        for n in [
            "a.aux",
            "main.synctex.gz",
            ".main.tex.swp",
            "a.tex~",
            "#a.tex#",
            "4913",
            ".git",
        ] {
            assert!(written(n), "{n}");
        }
        for n in ["a.tex", "b.bib", "fig.pdf", "data.csv", "main.bbl", "x.def"] {
            assert!(!written(n), "{n}");
        }
    }
}
