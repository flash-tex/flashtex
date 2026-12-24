//! What `flashtex proofread` finds in the sources, while they are written:
//! a word that is there twice, a label before its caption, quotation marks
//! that print the wrong way round, notes left in, figures the text never
//! mentions. What only the finished paper shows is left to the command.

use super::real;
use super::text::Lines;
use super::words::{self, Want};
use crate::pack::strip::Rules;
use crate::preview::{files, Shared};
use crate::proofread::source::{self, Source};
use crate::proofread::Kind;
use flashtex_display_list::json::{obj, s, Json};
use std::path::{Path, PathBuf};

/// Before the name in a message's `code`.
pub const CODE: &str = "proofread/";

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

/// What there is to say, as an editor's messages, with their files.
pub fn notes(shared: &Shared, main: &Path) -> Vec<(PathBuf, Json)> {
    let (texts, whole) = read(shared, main);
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
    source::spots(&sources, &rules)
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
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
