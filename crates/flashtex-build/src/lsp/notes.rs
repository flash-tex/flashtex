//! What `flashtex proofread` finds in the sources, while they are written:
//! a word that is there twice, a label before its caption, quotation marks
//! that print the wrong way round, notes left in, figures the text never
//! mentions. What only the finished paper shows is left to the command.
//! And what `flashtex bib` finds in its databases.

use super::real;
use super::text::Lines;
use super::words::{self, Want};
use crate::bib::{self, Cited, Database};
use crate::pack::strip::Rules;
use crate::preview::{files, Shared};
use crate::proofread::source::{self, Source};
use crate::proofread::Kind;
use flashtex_display_list::json::{obj, s, Json};
use std::path::{Path, PathBuf};

/// Before the name in a message's `code`.
pub const CODE: &str = "proofread/";
const BIB: &str = "bib/";

/// The document's files as the editor has them, by the names in them; and
/// whether that is surely all of them.
fn read(shared: &Shared, main: &Path) -> (Vec<(PathBuf, String)>, bool) {
    let root = main.parent().unwrap_or(main);
    let mut out: Vec<(PathBuf, String)> = Vec::new();
    let mut whole = true;
    let mut next = vec![main.to_path_buf()];
    while let Some(p) = next.pop() {
        if out.iter().any(|(q, _)| *q == p) {
            continue;
        }
        let Some(t) = files::text(&shared.here(&p)) else {
            continue;
        };
        let named = words::files(&t);
        whole &= all_named(&t, &named);
        let own = p.parent().unwrap_or(root);
        for (_, from, to) in named.iter().filter(|f| f.0 == Want::Source) {
            let name = &t[*from..*to];
            let places = [root, own].into_iter().flat_map(|d| {
                let given = d.join(name);
                [d.join(format!("{name}.tex")), given]
            });
            next.extend(
                places
                    .filter_map(|p| real(&p))
                    .find(|p| p.is_file() && p.extension().is_some_and(|e| e == "tex")),
            );
        }
        out.push((p, t));
    }
    (out, whole)
}

/// Whether every file `t` reads is among those `named`: a macro can make a
/// name, and `\import` looks elsewhere.
fn all_named(t: &str, named: &[(Want, usize, usize)]) -> bool {
    ["input", "include", "subfile", "import", "subimport"]
        .iter()
        .flat_map(|c| t.match_indices(c).map(|(i, c)| (i, i + c.len())))
        .filter(|(i, end)| {
            t[..*i].ends_with('\\') && !t[*end..].starts_with(|c: char| c.is_ascii_alphabetic())
        })
        .filter(|(i, _)| words::comment(&t[t[..*i].rfind('\n').map_or(0, |n| n + 1)..*i]).is_none())
        .all(|(_, end)| {
            named
                .iter()
                .any(|f| f.1 > end && !t[end..f.1].contains('}') && f.1 - end < 20)
        })
}

/// The works the texts cite, by any command with `cite` in its name:
/// `\citep[see][p.~3]{a,b}`, `\Textcites{a}{b}`.
fn cited(texts: &[(PathBuf, String)]) -> Cited {
    let mut out = Cited::default();
    for (_, t) in texts {
        for (i, _) in t.match_indices('\\') {
            let rest = &t[i + 1..];
            let long = rest.bytes().take_while(u8::is_ascii_alphabetic).count();
            let line = t[..i].rfind('\n').map_or(0, |n| n + 1);
            if !rest[..long].to_ascii_lowercase().contains("cite")
                || words::comment(&t[line..i]).is_some()
            {
                continue;
            }
            let mut rest = rest[long..].trim_start_matches('*');
            loop {
                rest = rest.trim_start_matches([' ', '\n']);
                let close = match rest.bytes().next() {
                    Some(b'[') => ']',
                    Some(b'{') => '}',
                    _ => break,
                };
                let Some(end) = rest.find(close) else { break };
                if close == '}' {
                    rest[1..end].split(',').for_each(|k| out.add(k));
                }
                rest = &rest[end + 1..];
            }
        }
    }
    out
}

/// What `flashtex bib` says of the databases the texts name.
fn databases(shared: &Shared, main: &Path, texts: &[(PathBuf, String)]) -> Vec<(PathBuf, Json)> {
    let root = main.parent().unwrap_or(main);
    let (mut found, mut biblatex, mut bibtex) = (Vec::<Database>::new(), false, false);
    let mut all = Vec::new();
    for (_, t) in texts {
        biblatex |= words::files(t)
            .iter()
            .any(|f| f.0 == Want::Package && &t[f.1..f.2] == "biblatex");
        bibtex |= t.contains("backend=bibtex");
        all.extend(
            (words::files(t).into_iter())
                .filter(|f| f.0 == Want::Bibliography)
                .map(|f| t[f.1..f.2].to_string()),
        );
    }
    let biber = biblatex && !bibtex;
    let mut whole = true;
    for name in all {
        let places = [root.join(format!("{name}.bib")), root.join(&name)];
        let at = (places.iter().filter_map(|p| real(p)))
            .find(|p| p.is_file() && p.extension().is_some_and(|e| e == "bib"));
        let read = at.and_then(|p| Some((files::text(&shared.here(&p))?, p)));
        match read {
            Some((t, p)) if found.iter().all(|d| d.path != p) => {
                let name = p.strip_prefix(root).unwrap_or(&p).to_string_lossy();
                found.push(Database::of(&p, name.into_owned(), t.into_bytes(), biber));
            }
            Some(_) => {}
            None => whole = false,
        }
    }
    let mut cited = cited(texts);
    cited.exact = biber;
    let used = cited.of(&found);
    let mut out = Vec::new();
    for f in bib::check(&found, Some(&used), biber) {
        // (what is in no database may be in the one that is not found)
        let Some(d) = found.iter().find(|d| Some(&d.name) == f.file.as_ref()) else {
            continue;
        };
        if !whole && f.kind == "undefined" {
            continue;
        }
        let t = std::str::from_utf8(&d.text).unwrap_or("");
        if t.get(f.at.clone()).is_none() {
            continue;
        }
        let level = match f.kind {
            "syntax" | "missing-comma" | "key-twice" | "undefined" => 2,
            _ => 3,
        };
        let j = obj([
            ("range", super::text::range(t, f.at.start, f.at.end)),
            ("severity", Json::Int(level)),
            ("source", s("flashtex")),
            ("message", s(f.message)),
            ("code", s(format!("{BIB}{}", f.kind))),
        ]);
        out.push((d.path.clone(), j));
    }
    out
}

/// What there is to say, as an editor's messages, with their files.
pub fn notes(shared: &Shared, main: &Path) -> Vec<(PathBuf, Json)> {
    let (texts, whole) = read(shared, main);
    let mut out = databases(shared, main, &texts);
    let mut rules = Rules::default();
    let sources: Vec<Source> = texts
        .iter()
        .map(|(_, t)| {
            rules.learn(t.as_bytes());
            Source {
                name: String::new(),
                text: t.clone().into_bytes(),
            }
        })
        .collect();
    rules.comment_env = true;
    let lines: Vec<Lines> = texts.iter().map(|(_, t)| Lines::of(t)).collect();
    let spots = source::spots(&sources, &rules)
        .into_iter()
        .filter(|(n, spot)| texts[*n].1.get(spot.from..spot.to).is_some())
        .filter(|(_, spot)| whole || spot.kind != Kind::Unmentioned)
        .map(|(n, spot)| {
            // (what is as it should be until the paper is done is only
            // hinted at)
            let level = match spot.kind {
                Kind::Leftover | Kind::Unmentioned => 4,
                _ => 3,
            };
            let j = obj([
                ("range", lines[n].range(spot.from, spot.to)),
                ("severity", Json::Int(level)),
                ("source", s("flashtex")),
                ("message", s(spot.message)),
                ("code", s(format!("{CODE}{}", spot.kind.name()))),
            ]);
            (texts[n].0.clone(), j)
        });
    out.extend(spots);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_texts_cite() {
        let t = "\\citep*[see][p.~3]{a, b} \\Textcites{c}[x]{d}\n% \\cite{no}\n\\nocite{*}\\cite \\emph{no}{no}\\cite{";
        let c = cited(&[(PathBuf::new(), t.into())]);
        let keys = format!("{c:?}");
        for k in ["\"a\"", "\"b\"", "\"c\"", "\"d\"", "all: true"] {
            assert!(keys.contains(k), "{k}: {keys}");
        }
        assert!(!keys.contains("no"), "{keys}");
    }

    #[test]
    fn a_name_that_cannot_be_read() {
        let all = |t: &str| all_named(t, &words::files(t));
        for t in [
            "\\input{a}\n\\include{b} \\input {c}% \\input\\d",
            "\\includegraphics{x} an input \\inputencoding{utf8}",
            "\\subfile{parts/one}",
        ] {
            assert!(all(t), "{t}");
        }
        for t in [
            "\\input a ",
            "\\input{\\dir/a}\\input{b}",
            "\\import{parts}{one}",
        ] {
            assert!(!all(t), "{t}");
        }
    }
}
