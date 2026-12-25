//! One figure or table of a document, by its label: its LaTeX, to be typeset
//! alone.

use super::Alone;
use crate::pack::strip::{braced, Rules};
use crate::proofread::source::{bracket, find, letters, mask};
use std::collections::BTreeSet;
use std::path::Path;

/// What holds a figure, and what its caption belongs to.
const FLOATS: &[(&str, &str)] = &[
    ("figure", "figure"),
    ("wrapfigure", "figure"),
    ("sidewaysfigure", "figure"),
    ("SCfigure", "figure"),
    ("table", "table"),
    ("wraptable", "table"),
    ("sidewaystable", "table"),
    ("algorithm", "algorithm"),
    ("subfigure", "figure"),
    ("subtable", "table"),
];

/// The figure or table with this label.
pub fn labelled(root: &Path, main: &str, label: &str) -> Result<Alone, String> {
    let mut rules = Rules::default();
    let mut left = vec![main.to_string()];
    let mut read = BTreeSet::new();
    let mut labels = BTreeSet::new();
    while let Some(name) = left.pop() {
        if !read.insert(name.clone()) {
            continue;
        }
        let Ok(text) = std::fs::read(root.join(&name)) else {
            continue;
        };
        rules.learn(&text);
        let plain = mask(&text, &rules, false);
        if let Some(found) = in_file(&text, &plain, label, &mut labels) {
            return found;
        }
        left.extend(inputs(&plain));
    }
    let near = crate::bib::meant(label, labels.iter().map(String::as_str))
        .map_or(String::new(), |l| format!(": is it {l}?"));
    Err(format!("no figure or table has the label {label}{near}"))
}

/// The files a text reads.
pub fn inputs(plain: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    for (command, folder) in [
        ("\\input", false),
        ("\\include", false),
        ("\\subfile", false),
        ("\\import", true),
        ("\\subimport", true),
    ] {
        for at in find(plain, command.as_bytes()) {
            let after = at + command.len();
            if letters(plain, at + 1) + 1 != command.len() {
                continue;
            }
            let Some((mut name, mut end)) = braced(plain, after) else {
                continue;
            };
            let mut path = String::new();
            if folder {
                path = String::from_utf8_lossy(name).trim().to_string();
                if !path.ends_with('/') {
                    path.push('/');
                }
                match braced(plain, end) {
                    Some(b) => (name, end) = b,
                    None => continue,
                }
            }
            let _ = end;
            path.push_str(String::from_utf8_lossy(name).trim());
            if Path::new(&path).extension().is_none() {
                path.push_str(".tex");
            }
            out.push(path);
        }
    }
    out
}

struct Open<'a> {
    name: &'a [u8],
    /// After `\begin{name}`.
    body: usize,
}

/// The figure in a file; what other figures there are called goes to `labels`.
fn in_file(
    text: &[u8],
    plain: &[u8],
    label: &str,
    labels: &mut BTreeSet<String>,
) -> Option<Result<Alone, String>> {
    let mut open: Vec<Open> = Vec::new();
    let mut i = 0;
    // The one with the label, and its place in `open`.
    let mut found: Option<usize> = None;
    while i < plain.len() {
        if plain[i] != b'\\' {
            i += 1;
            continue;
        }
        let n = letters(plain, i + 1);
        let (at, after) = (i, i + 1 + n);
        i = after.max(i + 2);
        let name = &plain[at + 1..after];
        if !matches!(name, b"begin" | b"end" | b"label") {
            continue;
        }
        let Some((inside, end)) = braced(plain, after) else {
            continue;
        };
        i = end;
        match name {
            b"begin" => open.push(Open {
                name: inside,
                body: end,
            }),
            b"end" => {
                let Some(n) = open.iter().rposition(|o| o.name == inside) else {
                    continue;
                };
                if found == Some(n) {
                    return Some(Ok(alone(text, plain, &open[n], at)));
                }
                if found.is_some_and(|f| f > n) {
                    let o = &open[found.unwrap_or(n)];
                    return Some(Err(format!(
                        "{label} is in a {} that does not end",
                        String::from_utf8_lossy(o.name)
                    )));
                }
                open.truncate(n);
            }
            _ => {
                let Some(n) = open.iter().rposition(|o| what(o.name).is_some()) else {
                    continue;
                };
                let said = String::from_utf8_lossy(inside).trim().to_string();
                if said == label && found.is_none() {
                    found = Some(n);
                }
                labels.insert(said);
            }
        }
    }
    None
}

fn what(name: &[u8]) -> Option<&'static str> {
    let plain = name.strip_suffix(b"*").unwrap_or(name);
    (FLOATS.iter())
        .find(|(n, _)| n.as_bytes() == plain)
        .map(|(_, w)| *w)
}

/// What is in it, but for its caption and label, and how wide it is set.
fn alone(text: &[u8], plain: &[u8], o: &Open, end: usize) -> Alone {
    let kind = o.name.strip_suffix(b"*").unwrap_or(o.name);
    // `[htbp]`, a wrapped one's `[12]{r}[2pt]{5cm}`, a part's `[b]{0.4\textwidth}`
    let mut at = bracket(plain, o.body).1;
    let mut width = match (o.name.ends_with(b"*"), kind.starts_with(b"sideways")) {
        (true, false) => "\\textwidth".to_string(),
        (_, true) => "\\textheight".into(),
        _ => "\\columnwidth".into(),
    };
    let groups = match kind {
        b"wrapfigure" | b"wraptable" => 2,
        b"subfigure" | b"subtable" => 1,
        _ => 0,
    };
    for _ in 0..groups {
        let after = bracket(plain, bracket(plain, at).1).1;
        if let Some((w, e)) = braced(plain, after) {
            width = String::from_utf8_lossy(w).into_owned();
            at = e;
        }
    }
    if kind == b"SCfigure" {
        at = bracket(plain, at).1;
    }
    let mut body = Vec::new();
    // How deep in environments and groups: a part's caption stays with it.
    let mut depth = 0i32;
    let mut i = at.min(end);
    let mut from = i;
    while i < end {
        match plain[i] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            b'\\' => {
                let n = letters(plain, i + 1);
                let after = i + 1 + n;
                match &plain[i + 1..after] {
                    b"begin" => depth += 1,
                    b"end" => depth -= 1,
                    b"caption" | b"captionabove" | b"captionbelow" | b"label" if depth == 0 => {
                        let star = usize::from(plain.get(after) == Some(&b'*'));
                        let open = bracket(plain, after + star).1;
                        if let Some((_, e)) = braced(plain, open).filter(|b| b.1 <= end) {
                            body.extend(&text[from..i]);
                            (i, from) = (e, e);
                            continue;
                        }
                    }
                    _ => {}
                }
                i = after.max(i + 2);
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    body.extend(&text[from..end]);
    Alone::Float {
        what: what(o.name).unwrap_or("figure"),
        width,
        body,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(text: &str, label: &str) -> Result<(String, String), String> {
        let plain = mask(text.as_bytes(), &Rules::default(), false);
        let mut labels = BTreeSet::new();
        match in_file(text.as_bytes(), &plain, label, &mut labels) {
            Some(Ok(Alone::Float { width, body, .. })) => {
                let body = String::from_utf8(body).unwrap();
                Ok((width, body.split_whitespace().collect::<Vec<_>>().join(" ")))
            }
            Some(Ok(_)) => unreachable!(),
            Some(Err(e)) => Err(e),
            None => Err(labels.into_iter().collect::<Vec<_>>().join(" ")),
        }
    }

    fn ok(text: &str, label: &str, width: &str, body: &str) {
        assert_eq!(of(text, label), Ok((width.into(), body.into())));
    }

    #[test]
    fn a_figure_is_what_is_in_it_but_for_its_caption() {
        let t = "\\label{s}\\begin{figure}[ht]\n\\centering X % \\label{no}\n\\caption[s]{A \\emph{b}\\label{a}}\n\\end{figure}
\\begin{table*}\\caption{T}\\label{t} \\begin{tabular}{l}1\\end{tabular}\\end{table*}";
        ok(t, "a", "\\columnwidth", "\\centering X % \\label{no}");
        ok(t, "t", "\\textwidth", "\\begin{tabular}{l}1\\end{tabular}");
        assert_eq!(of(t, "s"), Err("a t".into()));
    }

    #[test]
    fn a_part_of_a_figure_is_its_own_and_the_whole_keeps_its_parts() {
        let a = "\\begin{subfigure}[b]{.4\\textwidth} A\\caption{One}\\label{a}\\end{subfigure}";
        let t = format!("\\begin{{figure}}{a} B\\caption{{All}}\\label{{f}}\\end{{figure}}");
        ok(&t, "a", ".4\\textwidth", "A");
        ok(&t, "f", "\\columnwidth", &format!("{a} B"));
    }

    #[test]
    fn a_wrapped_one_is_as_wide_as_it_says() {
        ok(
            "\\begin{wrapfigure}[9]{r}[1pt]{5cm}W\\label{w}\\end{wrapfigure}",
            "w",
            "5cm",
            "W",
        );
    }

    #[test]
    fn the_files_a_text_reads() {
        let t = b"\\input{a} \\include{b/c}\\inputx{no}\\import{d}{e.tikz}\\subimport{f/}{g}";
        assert_eq!(inputs(t), ["a.tex", "b/c.tex", "d/e.tikz", "f/g.tex"]);
    }
}
