//! `flashtex image` end to end, through a built `flashtex-host` and the user's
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
    let d = std::env::temp_dir().join(format!("flashtex-image-e2e-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    // (macOS: /var is a link)
    Dir(std::fs::canonicalize(d).unwrap())
}

fn put(d: &Path, files: &[(&str, &str)]) {
    for (n, t) in files {
        let f = d.join(n);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, t).unwrap();
    }
}

/// `flashtex image ARGS --host HOST` in `cwd`: exit code and what it says.
fn image(host: &Path, cwd: &Path, args: &[&str]) -> (Option<i32>, String) {
    let o = Command::new(bin())
        .current_dir(cwd)
        .env(
            "FLASHTEX_FORMAT_CACHE_DIR",
            std::env::temp_dir().join("flashtex-build-e2e-formats"),
        )
        .arg("image")
        .args(args)
        .args(["--host", &host.to_string_lossy()])
        .output()
        .unwrap();
    assert!(o.stdout.is_empty());
    (
        o.status.code(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

/// A PNG's width and height.
fn dots(f: &Path) -> (u32, u32) {
    let b = std::fs::read(f).unwrap();
    assert!(b.starts_with(b"\x89PNG"));
    let n = |at: usize| u32::from_be_bytes(b[at..at + 4].try_into().unwrap());
    (n(16), n(20))
}

const PAPER: &str = "\\documentclass[letterpaper]{article}
\\usepackage{graphicx}
\\newcommand{\\mybar}[1]{\\rule{1in}{#1}}
\\begin{document}
One
\\newpage
\\input{plot}
\\end{document}
";
const PLOT: &str = "\\begin{figure}
\\centering
\\mybar{2in}
\\caption{A bar}\\label{fig:bar}
\\end{figure}
";

#[test]
fn pages_and_a_figure_and_a_formula() {
    let Some(h) = ready() else { return };
    let d = dir("paper");
    put(&d, &[("paper.tex", PAPER), ("plot.tex", PLOT)]);
    let (code, said) = image(&h, &d, &["paper.tex", "-o", "p.png", "--dpi", "100"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("wrote 2 pictures, p-1.png to p-2.png"),
        "{said}"
    );
    assert_eq!(dots(&d.join("p-1.png")), (850, 1100));

    // The figure is the bar alone: an inch by two.
    let (code, said) = image(&h, &d, &["--figure", "fig:bar", "-o", "bar.png"]);
    assert_eq!(code, Some(0), "{said}");
    let (w, h_) = dots(&d.join("bar.png"));
    assert!(
        (300..=302).contains(&w) && (600..=602).contains(&h_),
        "{w} {h_}"
    );
    let (code, said) = image(&h, &d, &["--figure", "fig:bra", "-o", "x.png"]);
    assert_eq!(code, Some(1));
    assert!(said.contains("no figure or table has the label fig:bra: is it fig:bar?"));

    // A formula with the paper's macro, as shapes.
    let args = ["paper.tex", "--math", "x^2 + \\mybar{1pt}", "-o", "f.svg"];
    let (code, said) = image(&h, &d, &args);
    assert_eq!(code, Some(0), "{said}");
    let svg = std::fs::read_to_string(d.join("f.svg")).unwrap();
    assert!(svg.contains("<path") && !svg.contains("<text"), "{svg}");
    let args = ["--math", "\\nothing", "-o", "g.svg"];
    let (code, said) = image(&h, &d, &args);
    assert_eq!((code, d.join("g.svg").exists()), (Some(1), false), "{said}");
    assert!(said.contains("Undefined control sequence"), "{said}");

    // What TeX says of a paper with errors, and its pages all the same.
    put(
        &d,
        &[(
            "bad.tex",
            "\\documentclass{article}\\begin{document}A \\nothing\\end{document}",
        )],
    );
    let (code, said) = image(&h, &d, &["bad.tex", "-o", "bad.svg"]);
    assert_eq!(
        (code, d.join("bad.svg").exists()),
        (Some(1), true),
        "{said}"
    );
    assert!(
        said.contains("bad.tex:1:") && said.contains(", 1 error"),
        "{said}"
    );

    // The paper is as it was.
    assert_eq!(std::fs::read_to_string(d.join("paper.tex")).unwrap(), PAPER);
}

#[test]
fn a_formula_needs_no_document_and_a_pdf_no_tex() {
    let Some(h) = ready() else { return };
    let d = dir("alone");
    let (code, said) = image(&h, &d, &["--math", "\\frac{a}{b}", "-o", "f.png"]);
    assert_eq!(code, Some(0), "{said}");
    let (w, high) = dots(&d.join("f.png"));
    assert!(
        (15..60).contains(&w) && (60..130).contains(&high),
        "{w} {high}"
    );
    assert_eq!(std::fs::read_dir(&*d).unwrap().count(), 1);

    let text = "\\documentclass[letterpaper]{article}\\usepackage{graphicx}\\begin{document}Text\\end{document}";
    put(&d, &[("a.tex", text)]);
    let built = Command::new(bin())
        .current_dir(&*d)
        .args(["build", "a.tex", "-q", "--host", &h.to_string_lossy()])
        .status()
        .unwrap();
    assert!(built.success());
    let nowhere = d.join("no-host");
    let (code, said) = image(&nowhere, &d, &["a.pdf", "-o", "a.svg", "--page", "1"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("612 by 792 points"), "{said}");
    let (code, said) = image(&nowhere, &d, &["a.pdf", "-o", "b.svg", "--page", "2"]);
    assert_eq!(code, Some(1));
    assert!(
        said.contains("there is no page 2: the document has 1 page"),
        "{said}"
    );
}
