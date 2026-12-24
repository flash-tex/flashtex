//! What an editor can do about one of TeX's messages: load the package a
//! command is of, or write the name that was meant.

use super::index::Index;
use super::words;
use flashtex_project_index::Category;
use std::collections::BTreeSet;

/// A text put in place of the bytes `from..to` of a file of the index.
#[derive(Debug, PartialEq, Clone)]
pub struct Edit {
    pub file: String,
    pub from: usize,
    pub to: usize,
    pub new: String,
}

#[derive(Debug, PartialEq)]
pub struct Fix {
    pub title: String,
    pub edits: Vec<Edit>,
}

/// So many names like the one written are offered.
const LIKE: usize = 3;

/// The fixes for the message `code` about `from..to` of `file`; `main` is
/// the main file, by the index's name for it.
pub fn fixes(
    w: &Index,
    main: Option<&str>,
    file: &str,
    code: &str,
    at: (usize, usize),
) -> Vec<Fix> {
    let Some(t) = w.text(file) else {
        return Vec::new();
    };
    let Some(part) = t.get(at.0..at.1) else {
        return Vec::new();
    };
    let edit = |from: usize, to: usize, new: &str| Edit {
        file: file.into(),
        from,
        to,
        new: new.into(),
    };
    let one = |title: String, e: Edit| Fix {
        title,
        edits: vec![e],
    };
    let mut out = Vec::new();
    match code {
        "tex/undefined-control-sequence" => {
            let has = words::packages(w.sources().map(|(_, t)| t));
            let own: BTreeSet<String> = w.defined(Category::Command).into_keys().collect();
            let known = |n: &str| {
                let word = |w: &words::Word| w.kind == b'c' && w.name == n;
                own.contains(n)
                    || words::all()
                        .iter()
                        .any(|w| word(w) && has.contains(w.source))
            };
            // (what is undefined is somewhere in what TeX had read: an
            // argument is read whole)
            let unknown: Vec<(usize, &str)> =
                commands(part).into_iter().filter(|c| !known(c.1)).collect();
            for (_, n) in &unknown {
                out.extend(load(w, main, &has, b'c', n));
            }
            if let ([(i, n)], true) = (unknown.as_slice(), out.is_empty()) {
                let all = (own.iter().map(String::as_str)).chain(
                    (words::all().iter())
                        .filter(|w| w.kind == b'c' && !w.rare && has.contains(w.source))
                        .map(|w| w.name),
                );
                let from = at.0 + i + 1;
                for m in like(n, all) {
                    out.push(one(
                        format!("Change to \\{m}"),
                        edit(from, from + n.len(), &m),
                    ));
                }
            }
        }
        "latex/environment-undefined" => {
            let has = words::packages(w.sources().map(|(_, t)| t));
            let Some((i, n)) = braced(part, "\\begin") else {
                return out;
            };
            out.extend(load(w, main, &has, b'e', n));
            let own = w.environments();
            let all = (own.iter().map(String::as_str)).chain(
                (words::all().iter())
                    .filter(|w| w.kind == b'e' && has.contains(w.source))
                    .map(|w| w.name),
            );
            if out.is_empty() {
                let from = at.0 + i;
                let end = format!("\\end{{{n}}}");
                let end = t[from..].find(&end).map(|e| from + e + "\\end{".len());
                for m in like(n, all) {
                    let mut edits = vec![edit(from, from + n.len(), &m)];
                    edits.extend(end.map(|e| edit(e, e + n.len(), &m)));
                    let title = format!("Change to {m}");
                    out.push(Fix { title, edits });
                }
            }
        }
        "latex/undefined-reference" | "latex/undefined-citation" => {
            let category = if code.ends_with("citation") {
                Category::Citation
            } else {
                Category::Label
            };
            let all: BTreeSet<String> = w.defined(category).into_keys().collect();
            // (the names in the braces: the one that is not there)
            for (i, n) in names(part) {
                if !all.contains(n) {
                    let from = at.0 + i;
                    for m in like(n, all.iter().map(String::as_str)) {
                        out.push(one(
                            format!("Change to {m}"),
                            edit(from, from + n.len(), &m),
                        ));
                    }
                }
            }
        }
        "proofread/repeated-word" => {
            // (`the the`: from the end of the first; a comment between them
            // stays)
            let first = part.find(|c: char| !c.is_alphanumeric());
            let second = part.rfind(|c: char| !c.is_alphanumeric());
            if let (Some(a), Some(b)) = (first, second) {
                let next = b + part[b..].chars().next().map_or(0, char::len_utf8);
                if part[a..next].chars().all(|c| c.is_whitespace() || c == '~') {
                    let title = format!("Remove the second \u{201c}{}\u{201d}", &part[next..]);
                    out.push(one(title, edit(at.0 + a, at.1, "")));
                }
            }
        }
        "proofread/quotation-mark" => {
            if let Some(inside) = (part.strip_prefix('"')).and_then(|p| p.strip_suffix('"')) {
                out.push(Fix {
                    title: "Write `` and ''".into(),
                    edits: vec![
                        edit(at.0, at.0 + 1, "``"),
                        edit(at.0 + 1 + inside.len(), at.1, "''"),
                    ],
                });
            }
        }
        "proofread/label-before-caption" => {
            if let Some(end) = caption(t, at.1) {
                // (its line, where it has one to itself)
                let line = t[..at.0].rfind('\n').map_or(0, |n| n + 1);
                let blank = &t[line..at.0];
                let next = at.1 + t[at.1..].find('\n').map_or(0, |n| n + 1);
                let alone = blank.trim().is_empty() && t[at.1..next].trim().is_empty();
                let edits = if alone && next > at.1 && next <= end {
                    vec![
                        edit(line, next, ""),
                        edit(end, end, &format!("\n{blank}{part}")),
                    ]
                } else {
                    vec![edit(at.0, at.1, ""), edit(end, end, part)]
                };
                let title = "Put the \\label after the \\caption".into();
                out.push(Fix { title, edits });
            }
        }
        "bib/missing-comma" => {
            out.push(one("Put a comma after it".into(), edit(at.1, at.1, ",")));
        }
        "bib/names" if part.to_ascii_lowercase().contains("et al") && part.len() < 12 => {
            out.push(one(
                "Write \u{201c}and others\u{201d}".into(),
                edit(at.0, at.1, " and others"),
            ));
        }
        // (in a formula they mean something: the message is of its package)
        _ if ["_", "^", "&", "#", "%"].contains(&part) && words::formula(t, at.0).is_none() => {
            // (`\^` is an accent)
            let new = if part == "^" {
                "\\textasciicircum{}".to_string()
            } else {
                format!("\\{part}")
            };
            out.push(one(format!("Write {new}"), edit(at.0, at.1, &new)));
        }
        _ => {}
    }
    out
}

/// Where the next `\caption[…]{…}` after `from` ends.
fn caption(t: &str, from: usize) -> Option<usize> {
    let mut i = from + t[from..].find("\\caption")? + "\\caption".len();
    let mut depth = 0;
    // (in the short caption, `[…]`)
    let mut short = false;
    let b = t.as_bytes();
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'%' => i += t[i..].find('\n')?,
            b'[' if depth == 0 => short = true,
            b']' if depth == 0 => short = false,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 && !short {
                    return Some(i + 1);
                }
            }
            b'\n' if b[i - 1] == b'\n' => return None,
            _ => {}
        }
        i += 1;
    }
    None
}

/// Loading the package that has the command or environment `name`.
fn load(
    w: &Index,
    main: Option<&str>,
    has: &BTreeSet<String>,
    kind: u8,
    name: &str,
) -> Option<Fix> {
    // (beamer's are of a class)
    let word = |w: &&words::Word| w.kind == kind && w.name == name && w.source != "beamer";
    let package = words::all().iter().find(word)?.source;
    if has.contains(package) {
        return None;
    }
    let main = main?;
    let (at, new) = place(w.text(main)?, package)?;
    Some(Fix {
        title: format!("Add \\usepackage{{{package}}}"),
        edits: vec![Edit {
            file: main.into(),
            from: at,
            to: at,
            new,
        }],
    })
}

/// Where a main file is to load `package`, and what is put there.
fn place(t: &str, package: &str) -> Option<(usize, String)> {
    // These two are loaded after the others.
    const LAST: [&str; 2] = ["hyperref", "cleveref"];
    let rank = |p: &str| LAST.iter().position(|l| *l == p).map_or(0, |i| i + 1);
    let mut after = None;
    let mut at = 0;
    for l in t.split_inclusive('\n') {
        let start = at;
        at += l.len();
        let line = &l[..words::comment(l).unwrap_or(l.len())];
        let loads = line.trim_start().starts_with("\\usepackage");
        if loads {
            let names = line.rsplit_once('{').map_or("", |(_, n)| n);
            let mut names = names.trim_end().trim_end_matches('}').split(',');
            if names.any(|n| rank(n.trim()) > rank(package)) {
                after = Some(start);
                break;
            }
        }
        if let Some(i) = line.find("\\begin{document}") {
            after = after.or(Some(start + i));
            break;
        }
        // (options may go on for lines: the line their brace closes on)
        if loads || line.trim_start().starts_with("\\documentclass") {
            let mut end = start;
            let mut depth = 0;
            for l in t[start..].split_inclusive('\n') {
                let line = &l[..words::comment(l).unwrap_or(l.len())];
                end += l.len();
                depth += line.matches(['{', '[']).count() as i64;
                depth -= line.matches(['}', ']']).count() as i64;
                if depth <= 0 && line.contains('}') {
                    break;
                }
            }
            after = Some(end);
        }
    }
    let at = after?;
    let line = format!("\\usepackage{{{package}}}");
    Some(if at > 0 && !t[..at].ends_with('\n') {
        (at, format!("\n{line}"))
    } else {
        (at, format!("{line}\n"))
    })
}

/// The commands in a text, and where their backslashes are.
fn commands(t: &str) -> Vec<(usize, &str)> {
    let b = t.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'\\' {
            i += 1;
            continue;
        }
        let letters = b[i + 1..].iter().take_while(|c| c.is_ascii_alphabetic());
        let n = letters.count();
        if n > 0 {
            out.push((i, &t[i + 1..i + 1 + n]));
        }
        i += 1 + n.max(1);
    }
    out
}

/// The braced argument of `command`, and where it starts.
fn braced<'a>(t: &'a str, command: &str) -> Option<(usize, &'a str)> {
    let i = t.find(command)? + command.len();
    let open = i + t[i..].find('{')? + 1;
    let n = t[open..].find('}')?;
    Some((open, &t[open..open + n]))
}

/// The names in a text's braces, `{a, b}`.
fn names(t: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(open) = t[at..].find('{').map(|i| at + i + 1) {
        let end = t[open..].find('}').map_or(t.len(), |i| open + i);
        let mut from = open;
        for n in t[open..end].split(',') {
            let blank = n.len() - n.trim_start().len();
            if !n.trim().is_empty() {
                out.push((from + blank, n.trim()));
            }
            from += n.len() + 1;
        }
        at = end;
    }
    out
}

/// The names most like `name`: the ones a slip or two away.
fn like<'a>(name: &str, all: impl Iterator<Item = &'a str>) -> Vec<String> {
    let most = match name.chars().count() {
        0..=2 => return Vec::new(),
        3..=4 => 1,
        5..=8 => 2,
        n => n / 4 + 1,
    };
    let near = |n: &&str| n.len().abs_diff(name.len()) <= 4 * most && *n != name;
    let mut found: Vec<(usize, &str)> = (all.filter(near))
        .filter_map(|n| slips(name, n, most).map(|d| (d, n)))
        .collect();
    found.sort();
    found.dedup();
    found.truncate(LIKE);
    found.into_iter().map(|(_, n)| n.to_string()).collect()
}

/// How many letters must be changed, added, left out or swapped with the
/// next to get `b` from `a`, when that is `most` or fewer.
fn slips(a: &str, b: &str, most: usize) -> Option<usize> {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > most {
        return None;
    }
    let mut rows = vec![vec![0; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            rows[i][j] = if i == 0 || j == 0 {
                i + j
            } else {
                let same = (a[i - 1] != b[j - 1]) as usize;
                let n = (rows[i - 1][j - 1] + same)
                    .min(rows[i - 1][j] + 1)
                    .min(rows[i][j - 1] + 1);
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    n.min(rows[i - 2][j - 2] + 1)
                } else {
                    n
                }
            };
        }
    }
    Some(rows[a.len()][b.len()]).filter(|n| *n <= most)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slips_are_counted() {
        for (a, b, n) in [
            ("ahpla", "alpha", None),
            ("alhpa", "alpha", Some(1)),
            ("itemise", "itemize", Some(1)),
            ("sec:intr", "sec:intro", Some(1)),
            ("knuht", "knuth", Some(1)),
            ("x", "x", Some(0)),
        ] {
            assert_eq!(slips(a, b, 1), n, "{a} {b}");
        }
    }

    #[test]
    fn the_nearest_names_are_offered() {
        let all = ["beta", "alpha", "aleph", "alph"];
        assert_eq!(like("alhpa", all.into_iter()), ["alpha", "aleph", "alph"]);
        assert!(like("ab", all.into_iter()).is_empty());
    }

    #[test]
    fn a_caption_is_found_to_its_end() {
        for (t, rest) in [
            ("\\caption{a {b} \\} c}d", "d"),
            ("x\n\\caption[s {t}]{[0,1) % }\n} end", " end"),
            ("\\caption*{a}", ""),
        ] {
            assert_eq!(caption(t, 0).map(|i| &t[i..]), Some(rest), "{t}");
        }
        for t in ["\\label{a}", "\\caption{a\n\nb}", "\\caption{a % }"] {
            assert_eq!(caption(t, 0), None, "{t}");
        }
    }

    #[test]
    fn a_package_goes_after_the_others() {
        let put = |t: &str, p| {
            let (at, new) = place(t, p).unwrap();
            format!("{}{new}{}", &t[..at], &t[at..])
        };
        let a = "\\documentclass{article}\n\\usepackage{a} % b\n\n\\begin{document}\n";
        assert_eq!(
            put(a, "bm"),
            "\\documentclass{article}\n\\usepackage{a} % b\n\\usepackage{bm}\n\n\\begin{document}\n"
        );
        let a = "\\documentclass{article}\n\\usepackage{hyperref}\n\\usepackage{cleveref}\n\\begin{document}\n";
        assert!(put(a, "bm").contains("{article}\n\\usepackage{bm}\n\\usepackage{hyperref}"));
        let a = "\\documentclass{article}\n\\usepackage{cleveref}\n\\begin{document}\n";
        assert!(put(a, "hyperref").contains("{hyperref}\n\\usepackage{cleveref}"));
        assert!(put(a, "cleveref").contains("{cleveref}\n\\usepackage{cleveref}"));
        let a = "\\documentclass[\n a,\n]{article}\n% \\usepackage{no}\n\\begin{document}\n";
        assert!(put(a, "bm").contains("]{article}\n\\usepackage{bm}\n% "));
        assert_eq!(
            put("\\documentclass{a}\\begin{document}x", "bm"),
            "\\documentclass{a}\n\\usepackage{bm}\\begin{document}x"
        );
        assert_eq!(place("no class", "bm"), None);
    }

    #[test]
    fn names_and_commands_are_found() {
        assert_eq!(commands("\\textbf{\\\\a \\b1}"), [(0, "textbf"), (12, "b")]);
        assert_eq!(names("\\cref{a, bc}{d}"), [(6, "a"), (9, "bc"), (13, "d")]);
        assert_eq!(braced("\\begin{ab}", "\\begin"), Some((7, "ab")));
    }
}
