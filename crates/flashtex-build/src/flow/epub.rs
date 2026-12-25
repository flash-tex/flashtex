//! The paper as an e-book: EPUB 3, one file for each chapter or section.

use super::{contents, html, Read, CSS};
use crate::pack::archive::{self, Entry, Format};
use crate::preview::escaped;
use flashtex_display_list::sha256;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::time::{SystemTime, UNIX_EPOCH};

const XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";

pub fn write(r: &Read) -> Result<Vec<u8>, String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = now.map_or(0, |d| d.as_secs());
    let chunks = split(&r.made.html, &r.made.cuts);
    // Where each name is, for the links between the files.
    let mut at: HashMap<&str, usize> = HashMap::new();
    for (i, c) in chunks.iter().enumerate() {
        for id in values(c, " id=\"") {
            at.entry(id).or_insert(i);
        }
    }
    let defs = Defs::new(&r.defs);
    let title = escaped(&r.title);
    let head = |of: &str| {
        format!(
            "{XML}<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" xml:lang=\"{0}\" lang=\"{0}\">\n<head><title>{of}</title><link rel=\"stylesheet\" type=\"text/css\" href=\"text.css\"/></head>\n",
            r.lang
        )
    };
    let mut files = Vec::new();
    let mut add = |name: &str, text: String| {
        files.push(Entry {
            name: name.into(),
            bytes: text.into_bytes(),
        })
    };
    add("mimetype", "application/epub+zip".into());
    add(
        "META-INF/container.xml",
        format!("{XML}<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"EPUB/paper.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>\n"),
    );
    let (mut manifest, mut spine) = (String::new(), String::new());
    for (i, c) in chunks.iter().enumerate() {
        let text = linked(c, i, &at);
        let used = defs.used(c);
        let drawn = match used.is_empty() {
            true => String::new(),
            false => format!(
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"0\" height=\"0\" style=\"position:absolute\" aria-hidden=\"true\"><defs>{used}</defs></svg>"
            ),
        };
        let body = format!("{drawn}{text}")
            .replace(
                "<svg class",
                "<svg xmlns=\"http://www.w3.org/2000/svg\" class",
            )
            .replace(
                "<svg role",
                "<svg xmlns=\"http://www.w3.org/2000/svg\" role",
            )
            .replace(
                "<svg aria",
                "<svg xmlns=\"http://www.w3.org/2000/svg\" aria",
            )
            .replace(
                " role=\"doc-noteref\"",
                " epub:type=\"noteref\" role=\"doc-noteref\"",
            )
            .replace(
                " role=\"doc-footnote\"",
                " epub:type=\"footnote\" role=\"doc-footnote\"",
            );
        let svg = if body.contains("<svg") {
            " properties=\"svg\""
        } else {
            ""
        };
        add(
            &format!("EPUB/{}", file(i)),
            format!(
                "{}<body class=\"paper\">\n{body}\n</body>\n</html>\n",
                head(&title)
            ),
        );
        let _ = write!(
            manifest,
            "<item id=\"t{i}\" href=\"{}\" media-type=\"application/xhtml+xml\"{svg}/>",
            file(i)
        );
        let _ = write!(spine, "<itemref idref=\"t{i}\"/>");
    }
    let mut list = contents(&r.made.headings, |id| {
        format!("{}#{id}", file(at.get(id).copied().unwrap_or(0)))
    });
    if list.is_empty() {
        list = format!("<ol><li><a href=\"{}\">{title}</a></li></ol>", file(0));
    }
    add(
        "EPUB/contents.xhtml",
        format!(
            "{}<body>\n<nav epub:type=\"toc\" role=\"doc-toc\"><h1>{title}</h1>{list}</nav>\n</body>\n</html>\n",
            head(&title)
        ),
    );
    add("EPUB/text.css", CSS.into());
    // The same paper has the same name, whenever it is made.
    let digest = sha256::hex(&sha256::sha256(
        format!("{}\0{:?}", r.title, r.author).as_bytes(),
    ));
    let mut meta = format!(
        "<dc:identifier id=\"id\">urn:uuid:{}-{}-5{}-8{}-{}</dc:identifier><dc:title>{title}</dc:title><dc:language>{}</dc:language>",
        &digest[..8],
        &digest[8..12],
        &digest[13..16],
        &digest[17..20],
        &digest[20..32],
        r.lang
    );
    if let Some(a) = &r.author {
        let _ = write!(meta, "<dc:creator>{}</dc:creator>", escaped(a.trim()));
    }
    let _ = write!(
        meta,
        "<meta property=\"dcterms:modified\">{}</meta>",
        date(now)
    );
    for (property, value) in [
        ("accessMode", "textual"),
        ("accessMode", "visual"),
        ("accessModeSufficient", "textual"),
        ("accessibilityFeature", "structuralNavigation"),
        ("accessibilityFeature", "tableOfContents"),
        ("accessibilityFeature", "latex"),
        ("accessibilityHazard", "none"),
    ] {
        let _ = write!(meta, "<meta property=\"schema:{property}\">{value}</meta>");
    }
    add(
        "EPUB/paper.opf",
        format!(
            "{XML}<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"id\" xml:lang=\"{}\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">{meta}</metadata><manifest><item id=\"nav\" href=\"contents.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/><item id=\"css\" href=\"text.css\" media-type=\"text/css\"/>{manifest}</manifest><spine>{spine}</spine></package>\n",
            r.lang
        ),
    );
    archive::write(Format::Zip, &files, now)
}

fn file(i: usize) -> String {
    format!("text{}.xhtml", i + 1)
}

/// `2026-01-31T12:00:00Z`.
fn date(unix: u64) -> String {
    let (y, m, d) = archive::civil(unix);
    let s = unix % 86400;
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

/// The text in pieces, begun at `cuts`; none that is all but empty.
fn split<'a>(html: &'a str, cuts: &[usize]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut from = 0;
    for &c in cuts.iter().chain([&html.len()]) {
        let piece = &html[from..c];
        if c < html.len() && !piece.contains("<svg") && html::plain(piece).is_empty() {
            continue;
        }
        out.push(piece);
        from = c;
    }
    out
}

/// What stands between each `key` and the quote after it.
fn values<'a>(s: &'a str, key: &'a str) -> impl Iterator<Item = &'a str> {
    (s.match_indices(key)).filter_map(move |(i, _)| s[i + key.len()..].split('"').next())
}

/// `piece` with the links to other pieces naming their files.
fn linked(piece: &str, own: usize, at: &HashMap<&str, usize>) -> String {
    let key = "<a";
    let mut out = String::with_capacity(piece.len() + 64);
    let mut rest = piece;
    while let Some(i) = rest.find(key) {
        let end = rest[i..].find('>').map_or(rest.len(), |e| i + e + 1);
        out.push_str(&rest[..i]);
        let tag = &rest[i..end];
        match values(tag, " href=\"#").next() {
            Some(to) => match at.get(to) {
                Some(n) if *n != own => {
                    out.push_str(&tag.replace(" href=\"#", &format!(" href=\"{}#", file(*n))))
                }
                Some(_) => out.push_str(tag),
                // (to nothing: a link would lead nowhere)
                None => out.push_str(&tag.replace(&format!(" href=\"#{to}\""), "")),
            },
            None => out.push_str(tag),
        }
        rest = &rest[end..];
    }
    out + rest
}

/// The drawings' shared letters, each by its id.
struct Defs<'a> {
    all: Vec<(&'a str, &'a str)>,
    by: HashMap<&'a str, usize>,
}

impl<'a> Defs<'a> {
    fn new(defs: &'a str) -> Defs<'a> {
        let mut all = Vec::new();
        let (mut at, mut from, mut depth) = (0, 0, 0usize);
        while let Some(i) = defs[at..].find('<') {
            let i = at + i;
            if depth == 0 {
                from = i;
            }
            let end = defs[i..].find('>').map_or(defs.len(), |e| i + e + 1);
            let tag = &defs[i..end];
            match (tag.starts_with("</"), tag.ends_with("/>")) {
                (true, _) => depth = depth.saturating_sub(1),
                (_, false) => depth += 1,
                _ => {}
            }
            at = end;
            if depth == 0 {
                let one = &defs[from..end];
                if let Some(id) = values(one, " id=\"").next() {
                    all.push((id, one));
                }
            }
        }
        let by = all.iter().enumerate().map(|(i, d)| (d.0, i)).collect();
        Defs { all, by }
    }

    /// Those `text` is drawn with, and those they are, in order.
    fn used(&self, text: &str) -> String {
        let mut seen: HashSet<usize> = HashSet::new();
        let mut todo = vec![text];
        while let Some(t) = todo.pop() {
            let named = values(t, " href=\"#").chain(
                (t.match_indices("url(#")).filter_map(|(i, _)| t[i + 5..].split(')').next()),
            );
            for id in named {
                if let Some(&i) = self.by.get(id) {
                    if seen.insert(i) {
                        todo.push(self.all[i].1);
                    }
                }
            }
        }
        let mut seen: Vec<usize> = seen.into_iter().collect();
        seen.sort_unstable();
        seen.iter().map(|i| self.all[*i].1).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_has_the_letters_it_is_drawn_with() {
        let d = Defs::new(
            "<path id=\"a\" d=\"M0 0\"/><g id=\"b\"><use href=\"#a\"/></g><clipPath id=\"c\"><path d=\"\"/></clipPath>",
        );
        assert_eq!(d.all.len(), 3);
        assert_eq!(d.used("nothing"), "");
        assert_eq!(
            d.used("<use href=\"#b\"/>"),
            "<path id=\"a\" d=\"M0 0\"/><g id=\"b\"><use href=\"#a\"/></g>"
        );
        assert!(d.used("<g clip-path=\"url(#c)\">").starts_with("<clipPath"));
    }

    #[test]
    fn links_name_the_file_they_go_to() {
        let at = HashMap::from([("s1", 0), ("s2", 1)]);
        let to = |s: &str| linked(s, 0, &at);
        assert_eq!(to("<a href=\"#s1\">x</a>"), "<a href=\"#s1\">x</a>");
        assert_eq!(
            to("a<a href=\"#s2\">x</a>b"),
            "a<a href=\"text2.xhtml#s2\">x</a>b"
        );
        assert_eq!(to("<a href=\"#s3\">x</a>"), "<a>x</a>");
        assert_eq!(
            to("<a href=\"https://a.b/#c\">x</a>"),
            "<a href=\"https://a.b/#c\">x</a>"
        );
    }

    #[test]
    fn pieces_begin_at_the_cuts() {
        assert_eq!(split("abcdef", &[2, 4]), ["ab", "cd", "ef"]);
        assert_eq!(split("<p></p>cd", &[7]), ["<p></p>cd"]);
        assert_eq!(split("ab", &[]), ["ab"]);
    }

    #[test]
    fn dates() {
        assert_eq!(date(951_782_399), "2000-02-28T23:59:59Z");
        assert_eq!(date(1_798_156_800), "2026-12-25T00:00:00Z");
    }
}
