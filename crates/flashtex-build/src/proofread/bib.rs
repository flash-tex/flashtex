//! What is wrong with the works a paper cites: what BibTeX or Biber said
//! of them in a log nobody opens (a journal or a year missing), and a work
//! that is in the list twice, under two keys.

use super::{Finding, Kind};
use crate::bib::read::{entries, same, Entry};
use std::collections::BTreeSet;

/// A database the paper reads: the name BibTeX has for it, its name from
/// the project's folder, and its text.
pub struct Database {
    pub reported: String,
    pub name: String,
    pub text: Vec<u8>,
}

/// The keys in the list as printed, from the `.bbl`: `\bibitem{key}`,
/// `\bibitem[label]{key}`, and biblatex's `\entry{key}{type}`.
fn cited(bbl: &[u8]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let text = String::from_utf8_lossy(bbl);
    for (c, label) in [("\\bibitem", true), ("\\entry{", false)] {
        for (at, _) in text.match_indices(c) {
            let mut rest = &text[at + c.len()..];
            if label {
                rest = rest.trim_start();
                if rest.starts_with('[') {
                    // (a label may have groups with brackets in them)
                    let mut depth = 0;
                    let end = rest.char_indices().find(|(_, c)| {
                        match c {
                            '{' => depth += 1,
                            '}' => depth -= 1,
                            _ => {}
                        }
                        *c == ']' && depth == 0
                    });
                    let Some((n, _)) = end else { continue };
                    rest = rest[n + 1..].trim_start_matches(['%', '\n', '\r', ' ', '\t']);
                }
                let Some(r) = rest.strip_prefix('{') else {
                    continue;
                };
                rest = r;
            }
            if let Some((key, _)) = rest.split_once('}') {
                out.insert(key.trim().to_string());
            }
        }
    }
    out
}

/// What is wrong with the bibliography. `report`: the `.blg`.
pub fn check(report: &str, bbl: &[u8], databases: &[Database]) -> Vec<Finding> {
    let all: Vec<(&Database, Entry)> = databases
        .iter()
        .flat_map(|d| entries(&d.text).into_iter().map(move |e| (d, e)))
        .collect();
    // (BibTeX's keys: case only matters in what is printed)
    let entry = |key: &str| all.iter().find(|(_, e)| e.key.eq_ignore_ascii_case(key));
    let finding = |message: String, at: Option<(&Database, usize)>| Finding {
        kind: Kind::Bibliography,
        message,
        file: at.map(|(d, _)| d.name.clone()),
        line: at.map(|(_, l)| l),
        page: None,
    };
    // (a database outside the project cannot be gone to: said instead)
    let located = |message: String, file: &str, line: Option<usize>| {
        let at = databases.iter().find(|d| d.reported == file).zip(line);
        match line {
            Some(n) if at.is_none() => finding(format!("{message} ({file}, line {n})"), None),
            _ => finding(message, at),
        }
    };
    let mut out: Vec<Finding> = Vec::new();
    let mut add = |f: Finding| {
        if !out.contains(&f) {
            out.push(f);
        }
    };
    let mut lines = report.lines().peekable();
    while let Some(l) = lines.next() {
        // Biber's: `…> WARN - BibTeX subsystem: refs.bib, line 5, warning: …`
        if let Some((_, w)) = l.split_once("WARN - BibTeX subsystem: ") {
            let Some((file, rest)) = w.split_once(", line ") else {
                continue;
            };
            let Some((n, what)) = rest.split_once(", ") else {
                continue;
            };
            let what = what.strip_prefix("warning: ").unwrap_or(what);
            add(located(format!("Biber: {what}"), file, n.parse().ok()));
            continue;
        }
        let Some(w) = l.strip_prefix("Warning--") else {
            continue;
        };
        // `--line 5 of file refs.bib`: where the database itself is wrong
        if let Some(next) = lines.peek().and_then(|n| n.strip_prefix("--line ")) {
            let (n, file) = next.split_once(" of file ").unwrap_or((next, ""));
            add(located(
                format!("BibTeX: {w}"),
                file.trim(),
                n.trim().parse().ok(),
            ));
            continue;
        }
        // Undefined citations are TeX's to say; a work with no author is
        // said to be `empty author` as well.
        if w.starts_with("I didn't find a database entry") || w.starts_with("to sort, need") {
            continue;
        }
        let Some((what, key)) = w.rsplit_once(" in ") else {
            continue;
        };
        let Some((d, e)) = entry(key.trim()) else {
            continue;
        };
        let message = match what.strip_prefix("empty ") {
            Some(field) => format!("{} has no {}", e.key, field.replace(" and ", " or ")),
            None => format!("{}: {what}", e.key),
        };
        add(finding(message, Some((d, e.line))));
    }
    let listed = cited(bbl);
    let printed: Vec<&(&Database, Entry)> = all
        .iter()
        .filter(|(_, e)| listed.contains(&e.key))
        .collect();
    for (i, (d, e)) in printed.iter().enumerate() {
        if let Some((_, first)) = printed[..i]
            .iter()
            .find(|(_, f)| f.key != e.key && same(f, e))
        {
            add(finding(
                format!(
                    "{} and {} are the same work: the list has it twice",
                    first.key, e.key
                ),
                Some((d, e.line)),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(report: &str, bbl: &str, bib: &str) -> Vec<String> {
        let d = [Database {
            reported: "../refs.bib".into(),
            name: "refs.bib".into(),
            text: bib.as_bytes().to_vec(),
        }];
        check(report, bbl.as_bytes(), &d)
            .iter()
            .map(Finding::line)
            .collect()
    }

    const BIB: &str = "% notes\n@article{one, author={A. {Kn}uth}, title={The {TeX}book, \\emph{again}}, year=1984}\n\
        @comment{x}\n@Article (two,\n  author = \"A. Knuth\",\n  title = \"The TeXbook, \" # {Again},\n  year={1984},)\n\
        @book{three, title={No {author}}, publisher={P}}\n@misc{four}\n";

    #[test]
    fn what_bibtex_said() {
        let report = "The style file: plain.bst\nWarning--string name \"xx\" is undefined\n--line 5 of file ../refs.bib\n\
            Warning--I didn't find a database entry for \"missing\"\nWarning--to sort, need author in three\n\
            Warning--empty author and editor in three\nWarning--empty journal in ONE\n\
            Warning--can't use both volume and number fields in two\nWarning--empty year in elsewhere\n(There were 6 warnings)\n";
        assert_eq!(
            said(report, "", BIB),
            [
                "refs.bib:5: BibTeX: string name \"xx\" is undefined",
                "refs.bib:8: three has no author or editor",
                "refs.bib:2: one has no journal",
                "refs.bib:4: two: can't use both volume and number fields",
            ]
        );
        let biber = "[133] Biber.pm:133> WARN - BibTeX subsystem: ../refs.bib, line 5, warning: undefined macro \"xx\"\n\
            [133] Biber.pm:133> WARN - I didn't find a database entry for 'missing' (section 0)\n";
        assert_eq!(
            said(biber, "", BIB),
            ["refs.bib:5: Biber: undefined macro \"xx\""]
        );
        assert_eq!(
            said(&biber.replace("../refs", "/lib/all"), "", BIB),
            ["Biber: undefined macro \"xx\" (/lib/all.bib, line 5)"]
        );
    }

    #[test]
    fn one_work_under_two_keys() {
        let list = "\\bibitem{one}\nA.\n\\bibitem[{Knuth[a](1984)}]%\n  {two}\nB.";
        let twice = ["refs.bib:4: one and two are the same work: the list has it twice"];
        assert_eq!(said("", list, BIB), twice);
        assert_eq!(
            said("", "\\entry{one}{article}{}\n\\entry{two}{article}{}", BIB),
            twice
        );
        assert_eq!(
            said("", "\\bibitem{one}", BIB),
            [""; 0],
            "only one of them cited"
        );
        let both = "\\bibitem{a}\\bibitem{b}";
        let pair = |x: &str, y: &str| {
            said("", both, &format!("@article{{a, {x}}}\n@book{{b, {y}}}")).len()
        };
        assert_eq!(pair("doi={https://doi.org/10.1/AB}", "doi={10.1/ab}"), 1);
        assert_eq!(
            pair(
                "doi={10.1/ab}, title=x, author=y, year=1",
                "doi={10.1/abc}, title=x, author=y, year=1"
            ),
            0
        );
        assert_eq!(
            pair("title=x, author=y, year=1", "title=x, author=y, year=1"),
            0,
            "another kind"
        );
        assert_eq!(pair("title=x", "title=x"), 0);
    }

    /// Any bytes at all.
    #[test]
    fn odd_databases_do_not_panic() {
        let parts = [
            "@",
            "article",
            "{",
            "}",
            "(",
            ")",
            "key",
            ",",
            "=",
            "\"",
            "#",
            "title",
            "\n",
            " ",
            "é",
            "\\bibitem",
            "[",
            "]",
        ];
        let mut seed = 9u64;
        for _ in 0..20_000 {
            let mut t = String::new();
            for _ in 0..(seed % 16) {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                t.push_str(parts[(seed >> 33) as usize % parts.len()]);
            }
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            said(&t, &t, &t);
        }
    }
}
