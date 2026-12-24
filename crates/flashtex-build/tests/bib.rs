//! `flashtex bib` end to end, through a built `flashtex-host` and the user's
//! TeX Live (skipped when either is missing, as tests/cli.rs does).

use std::path::{Path, PathBuf};
use std::process::Command;

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_flashtex"))
}

fn host() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("FLASHTEX_HOST") {
        return Some(PathBuf::from(p)).filter(|p| p.is_file());
    }
    let target = bin().parent()?.parent()?.to_path_buf();
    Some(
        target
            .join("release")
            .join(format!("flashtex-host{}", std::env::consts::EXE_SUFFIX)),
    )
    .filter(|p| p.is_file())
}

fn pdflatex() -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    dirs.push("/Library/TeX/texbin".into());
    dirs.into_iter()
        .map(|d| d.join("pdflatex"))
        .find(|p| p.is_file())
}

/// The host, when it and TeX Live are both there; else the test says it
/// skipped (or fails, under `FLASHTEX_REQUIRE_TEXLIVE=1`, as tests/cli.rs).
fn ready() -> Option<PathBuf> {
    use std::io::Write;
    match (host(), pdflatex()) {
        (Some(h), Some(_)) => Some(h),
        _ => {
            if std::env::var_os("FLASHTEX_REQUIRE_TEXLIVE").is_some_and(|v| v == "1") {
                panic!("no flashtex-host or no TeX Live, and FLASHTEX_REQUIRE_TEXLIVE=1 says this run must have both");
            }
            let _ = writeln!(
                std::io::stderr(),
                "SKIPPED {}: no flashtex-host or no TeX Live (build it: cargo build --release -p flashtex-engine --bin flashtex-host)",
                std::thread::current().name().unwrap_or("?")
            );
            None
        }
    }
}

/// A fresh temporary directory, removed when dropped.
struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for Dir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

fn dir(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("flashtex-bib-e2e-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    // (macOS: /var is a link)
    Dir(std::fs::canonicalize(d).unwrap())
}

fn put(d: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        std::fs::create_dir_all(d.join(name).parent().unwrap()).unwrap();
        std::fs::write(d.join(name), text).unwrap();
    }
}

/// `flashtex ARGS`, in `cwd`: the exit status, and what it said.
fn flashtex(cwd: &Path, args: &[&str]) -> (Option<i32>, String) {
    let formats = std::env::temp_dir().join("flashtex-build-e2e-formats");
    let o = Command::new(bin())
        .current_dir(cwd)
        .env("FLASHTEX_FORMAT_CACHE_DIR", formats)
        .args(args)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&o.stdout) + String::from_utf8_lossy(&o.stderr);
    (o.status.code(), said.into_owned())
}

const PAPER: &str = "\\documentclass{article}\n\\newcommand\\see[1]{(see \\cite{#1})}\n\\begin{document}\n\
    \\include{sections/one}\nText \\see{Knuth84}.\n\\nocite{talk}\n\
    Wrong \\cite{lamprot94}.\n\\bibliographystyle{plain}\\bibliography{refs,more}\n\\end{document}\n";

const REFS: &str = "% Our references\n@string{aw = \"Addison\" # \" Wesley\"}\n@string{x = \"X\"}\n\
    @book{knuth84,\n  author = {Donald E. Knuth},\n  title = {The {\\TeX}book},\n  publisher = aw,\n  year = 1984}\n\n\
    @book{lamport94, author={Leslie Lamport}, title={LaTeX}, publisher=x, year=1994}\n\
    @inproceedings{talk, author={A. One and B. Two}, title={Talk}, pages={1--2}, crossref={conf}}\n";

const MORE: &str = "@article{art, author={C. Three}, title={R & D}, journal={J}, year=2001}\n\
    @proceedings{conf, title={Proc.}, booktitle={Proc.}, crossref={gone}, year=2002}\n";

#[test]
fn the_works_a_paper_cites() {
    let Some(host) = ready() else { return };
    let host = host.to_string_lossy();
    let d = dir("paper");
    let files = [
        ("paper.tex", PAPER),
        ("sections/one.tex", "One \\cite{art}.\n"),
        ("refs.bib", REFS),
        ("more.bib", MORE),
    ];
    put(&d, &files);
    let (code, said) = flashtex(&d, &["bib", "--unused", "-o", "cited.bib", "--host", &host]);
    assert_eq!(code, Some(1), "{said}");
    for line in [
        "paper.tex:7: lamprot94 is cited and in no database: is it lamport94?\n",
        "more.bib:1: the title of art has a bare &: write \\&\n",
        "more.bib:2: conf refers to gone, which is in no database\n",
        "refs.bib:10: lamport94 is not cited\n",
        "5 works, 4 of them cited; 3 things to look at.\n",
        "flashtex: wrote cited.bib (4 works)\n",
    ] {
        assert!(said.contains(line), "{line}: {said}");
    }
    let cited = std::fs::read_to_string(d.join("cited.bib")).unwrap();
    assert!(
        cited.starts_with("@string{aw = \"Addison\" # \" Wesley\"}\n\n@book{knuth84,\n  author")
    );
    assert!(!cited.contains("lamport94") && !cited.contains("@string{x"));
    // The databases are as they were.
    for (name, text) in files {
        assert_eq!(
            std::fs::read_to_string(d.join(name)).unwrap(),
            text,
            "{name}"
        );
    }
    // The list the paper prints from it is the same.
    let fixed = PAPER.replace("Wrong \\cite{lamprot94}.\n", "");
    put(&d, &[("more.bib", &MORE.replace(" & ", " \\& "))]);
    put(&d, &[("cited.bib", &cited.replace(" & ", " \\& "))]);
    put(&d, &[("paper.tex", &fixed)]);
    put(
        &d,
        &[("again.tex", &fixed.replace("{refs,more}", "{cited}"))],
    );
    let (code, said) = flashtex(&d, &["diff", "paper.tex", "again.tex", "--host", &host]);
    assert_eq!(code, Some(0), "{said}");
    // A database the paper reads is not written over.
    let (code, said) = flashtex(&d, &["bib", "paper.tex", "-o", "refs.bib", "--host", &host]);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("is what the paper reads"), "{said}");
    assert_eq!(std::fs::read_to_string(d.join("refs.bib")).unwrap(), REFS);
}

/// natbib and biblatex say it in words of their own. (biblatex is not in
/// every TeX Live; its citation is undefined with no Biber too.)
#[test]
fn a_citation_that_is_not_defined() {
    let Some(host) = ready() else { return };
    let host = host.to_string_lossy();
    let d = dir("undefined");
    let natbib =
        "\\documentclass{article}\n\\usepackage{natbib}\n\\begin{document}\nA \\citep{knuht84}.\n\
        \\bibliographystyle{plainnat}\\bibliography{refs}\n\\end{document}\n";
    let biblatex = "\\documentclass{article}\n\\usepackage[backend=bibtex]{biblatex}\\addbibresource{refs.bib}\n\
        \\begin{document}\nA \\cite{knuht84}.\n\\printbibliography\n\\end{document}\n";
    put(
        &d,
        &[
            ("nat.tex", natbib),
            ("blx.tex", biblatex),
            ("refs.bib", REFS),
        ],
    );
    let known = Command::new("kpsewhich").arg("biblatex.sty").output();
    let papers = if known.is_ok_and(|o| o.status.success()) {
        &["nat.tex", "blx.tex"][..]
    } else {
        &["nat.tex"]
    };
    // One key in two spellings.
    let two = PAPER.replace("lamprot94", "knuth84");
    put(
        &d,
        &[
            ("two.tex", &two.replace("{refs,more}", "{refs}")),
            ("sections/one.tex", "One"),
        ],
    );
    let (_, said) = flashtex(&d, &["bib", "two.tex", "--host", &host]);
    let line = "two.tex:7: knuth84 is cited as Knuth84 too: BibTeX takes only one of them\n";
    assert!(said.contains(line), "{said}");
    for main in papers {
        let (code, said) = flashtex(&d, &["bib", main, "--host", &host]);
        assert_eq!(code, Some(1), "{said}");
        let line = format!("{main}:4: knuht84 is cited and in no database: is it knuth84?\n");
        assert!(said.starts_with(&line), "{said}");
        let (_, said) = flashtex(&d, &["proofread", main, "--host", &host]);
        let line = format!("{main}:4: the citation knuht84 is not defined: it prints as ?\n");
        assert!(said.contains(&line), "{said}");
    }
}

/// Neither TeX nor the host.
#[test]
fn databases_alone() {
    let d = dir("alone");
    put(&d, &[("a.bib", MORE), ("b.bib", "@misc{ART, title={x}}")]);
    let (code, said) = flashtex(&d, &["bib", "a.bib", "b.bib"]);
    assert_eq!(code, Some(1), "{said}");
    assert_eq!(
        said,
        "a.bib:1: the title of art has a bare &: write \\&\n\
         b.bib:1: ART is there already (a.bib, line 1): only that one counts\n3 works; 2 things to look at.\n"
    );
    let (_, said) = flashtex(&d, &["bib", "b.bib", "a.bib", "--json"]);
    assert!(
        said.starts_with("{\"kind\":\"key-twice\",\"message\":\"art is"),
        "{said}"
    );
    assert_eq!(
        flashtex(&d, &["bib", "b.bib", "-q"]),
        (Some(0), String::new())
    );
    for bad in [
        &["bib", "a.bib", "-o", "c.bib"][..],
        &["bib", "a.bib", "x.tex"],
        &["bib", "no.bib"],
    ] {
        assert_eq!(flashtex(&d, bad).0, Some(2), "{bad:?}");
    }
}
