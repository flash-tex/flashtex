//! What a document's sources load from the TeX installation: classes,
//! packages, bibliography styles, TikZ's libraries, beamer's themes,
//! babel's languages.

use crate::image::figure::inputs;
use crate::pack::strip::{braced, find_all, Rules};
use crate::proofread::source::{letters, mask};
use std::collections::BTreeSet;
use std::path::Path;

/// One thing that is loaded: the file it is in, or those it may be in (the
/// first that is found is read).
#[derive(Debug, PartialEq)]
pub struct Load {
    pub names: Vec<String>,
}

/// Commands whose argument is a list of names, and the files those are:
/// `*` stands for the name.
const COMMANDS: &[(&str, &[&str])] = &[
    ("documentclass", &["*.cls"]),
    ("LoadClass", &["*.cls"]),
    ("LoadClassWithOptions", &["*.cls"]),
    ("usepackage", &["*.sty"]),
    ("RequirePackage", &["*.sty"]),
    ("RequirePackageWithOptions", &["*.sty"]),
    ("bibliographystyle", &["*.bst"]),
    (
        "usetikzlibrary",
        &["tikzlibrary*.code.tex", "pgflibrary*.code.tex"],
    ),
    ("usepgflibrary", &["pgflibrary*.code.tex"]),
    (
        "usepgfplotslibrary",
        &[
            "tikzlibrarypgfplots.*.code.tex",
            "pgfplotslibrary*.code.tex",
            "tikzlibrary*.code.tex",
            "pgflibrary*.code.tex",
        ],
    ),
    ("usetheme", &["beamertheme*.sty"]),
    ("usecolortheme", &["beamercolortheme*.sty"]),
    ("usefonttheme", &["beamerfonttheme*.sty"]),
    ("useinnertheme", &["beamerinnertheme*.sty"]),
    ("useoutertheme", &["beameroutertheme*.sty"]),
];

/// What `main` in `root` loads, with the project's own files it reads, in
/// order. What the text itself looks for first (`\IfFileExists`) it can do
/// without.
pub fn of(root: &Path, main: &str) -> Vec<Load> {
    let mut out: Vec<Load> = Vec::new();
    let mut rules = Rules::default();
    let mut optional = BTreeSet::new();
    let mut left = vec![main.to_string()];
    let mut read = BTreeSet::new();
    while !left.is_empty() {
        let name = left.remove(0);
        if !read.insert(name.clone()) {
            continue;
        }
        let Ok(text) = std::fs::read(root.join(&name)) else {
            continue;
        };
        rules.learn(&text);
        let plain = mask(&text, &rules, false);
        for load in loads(&plain, &mut optional) {
            // (the project's own classes and packages)
            left.extend(load.names.iter().filter(|n| !n.ends_with(".bst")).cloned());
            if !out.contains(&load) {
                out.push(load);
            }
        }
        left.extend(inputs(&plain));
    }
    out.retain(|l| !l.names.iter().any(|n| optional.contains(n)));
    out
}

fn loads(plain: &[u8], optional: &mut BTreeSet<String>) -> Vec<Load> {
    let mut out: Vec<(usize, Load)> = Vec::new();
    for at in find_all(plain, b"\\") {
        let end = at + 1 + letters(plain, at + 1);
        let Ok(command) = std::str::from_utf8(&plain[at + 1..end]) else {
            continue;
        };
        if matches!(command, "IfFileExists" | "InputIfFileExists") {
            if let Some((name, _)) = argument(plain, end) {
                optional.insert(name.trim().into());
            }
            continue;
        }
        let Some((_, files)) = COMMANDS.iter().find(|(c, _)| *c == command) else {
            continue;
        };
        let (options, after) = bracketed(plain, end);
        let Some((names, _)) = argument(plain, after) else {
            continue;
        };
        for name in names.split(',').map(str::trim) {
            let known = |c: char| c.is_ascii_alphanumeric() || "-_.+/ ".contains(c);
            if name.is_empty() || !name.chars().all(known) || name.starts_with('-') {
                continue;
            }
            let names = files.iter().map(|f| f.replacen('*', name, 1)).collect();
            out.push((at, Load { names }));
            if matches!(command, "usepackage" | "RequirePackage") {
                out.extend(of_options(name, &options).into_iter().map(|l| (at, l)));
            }
        }
    }
    out.sort_by_key(|(at, _)| *at);
    out.into_iter().map(|(_, l)| l).collect()
}

/// What a package's options make it load.
fn of_options(package: &str, options: &str) -> Vec<Load> {
    let mut out = Vec::new();
    let mut add = |name: String| out.push(Load { names: vec![name] });
    for option in options.split(',').map(str::trim) {
        let (key, value) = match option.split_once('=') {
            Some((k, v)) => (k.trim(), v.trim().trim_matches(['{', '}'])),
            None => ("", option),
        };
        if value.is_empty() || !value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            continue;
        }
        match (package, key) {
            ("biblatex", "style") => {
                add(format!("{value}.bbx"));
                add(format!("{value}.cbx"));
            }
            ("biblatex", "bibstyle") => add(format!("{value}.bbx")),
            ("biblatex", "citestyle") => add(format!("{value}.cbx")),
            // (not every option is a language)
            ("babel", "" | "main") => {
                let file = format!("{value}.ldf");
                let known = super::table::owner(&file);
                if known.is_some_and(|p| p.name.starts_with("babel-")) {
                    add(file);
                }
            }
            _ => {}
        }
    }
    out
}

/// `[…]` at `i`, if there is one (after spaces), and where it ends.
fn bracketed(src: &[u8], i: usize) -> (String, usize) {
    let from = i + src[i..]
        .iter()
        .take_while(|b| b.is_ascii_whitespace())
        .count();
    if src.get(from) != Some(&b'[') {
        return (String::new(), i);
    }
    let mut depth = 0;
    for (n, b) in src[from + 1..].iter().enumerate() {
        match b {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            b']' if depth <= 0 => {
                let to = from + 1 + n;
                let text = String::from_utf8_lossy(&src[from + 1..to]).into_owned();
                return (text, to + 1);
            }
            _ => {}
        }
    }
    (String::new(), i)
}

fn argument(src: &[u8], i: usize) -> Option<(String, usize)> {
    let from = i + src[i..]
        .iter()
        .take_while(|b| b.is_ascii_whitespace())
        .count();
    let (text, end) = braced(src, from)?;
    Some((String::from_utf8_lossy(text).into_owned(), end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_document_loads() {
        let d = std::env::temp_dir().join(format!("flashtex-load-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("parts")).unwrap();
        for (name, text) in [
            (
                "main.tex",
                "\\documentclass[11pt]{IEEEtran}\n\\usepackage[%\n  main=ngerman, french, base\n]{babel}\n\
                 \\usepackage{siunitx, mine} % \\usepackage{no}\n\\usepackage\n  [style={apa}, x={[]}]{biblatex}\n\
                 \\IfFileExists{newer.sty}{\\usepackage{newer}}{}\n\\input{parts/more}\n\
                 \\begin{document}\n\\verb|\\usepackage{no}|\n\\bibliographystyle{IEEEtran}\n\\end{document}\n\\usepackage{no}\n",
            ),
            (
                "parts/more.tex",
                "\\usetikzlibrary{cd,arrows.meta}\\usetheme{metropolis}\\usepackage{#1}",
            ),
            ("mine.sty", "\\RequirePackage{booktabs}\\RequirePackage{siunitx}"),
        ] {
            std::fs::write(d.join(name), text).unwrap();
        }
        let loads = of(&d, "main.tex");
        let first: Vec<&str> = loads.iter().map(|l| l.names[0].as_str()).collect();
        assert_eq!(
            first,
            [
                "IEEEtran.cls",
                "babel.sty",
                "ngerman.ldf",
                "french.ldf",
                "siunitx.sty",
                "mine.sty",
                "biblatex.sty",
                "apa.bbx",
                "apa.cbx",
                "IEEEtran.bst",
                "booktabs.sty",
                "tikzlibrarycd.code.tex",
                "tikzlibraryarrows.meta.code.tex",
                "beamerthememetropolis.sty",
            ]
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
