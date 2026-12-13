//! SyncTeX's output (src/synctex.rs, changes/synctex.ch) against a live
//! oracle: TeX Live 2026's own `pdftex`/`pdflatex -synctex=N`, run at test
//! time on the same files, twice each (so that LaTeX's `.aux` files are
//! read), in two scratch directories whose paths have the same length. The
//! `.synctex` files must be the same byte for byte once each side's directory
//! is written `<DIR>`: the `Input:` lines name files by absolute path, and an
//! anchor line (`!N`) counts the bytes before it, so equal lengths keep the
//! anchors comparable. A `.synctex.gz` is compared decompressed.
//!
//! Our formats are made here with `-ini` (as latex_format.rs does), so the
//! test does not depend on a format cache.
#![cfg(all(unix, feature = "kpathsea"))]

mod common;

use flashtex_engine::resolver::find_texlive_bin;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

const PLAIN: &str = r"\hsize=4in
Hello world, this is a plain \TeX\ paragraph with some text to break into
lines. Here is math $a^2+b^2=c^2$ and a rule \vrule width 1pt height 5pt and
\kern3pt kerned text. {\bf Bold} {\it italic}.
\hbox{}\vbox{}
\hrule
$$\int_0^1 x\,dx = {1\over 2}$$
\setbox0\hbox{In a form \vrule width 2pt}\immediate\pdfxform0
Form: \pdfrefxform\pdflastxform\ and leaders \leaders\hrule\hskip 1in\par
\bye
";

const ARTICLE: &str = r"\documentclass{article}
\usepackage{amsmath}
\begin{document}
\section{Intro}
Some text with a footnote.\footnote{The footnote text.} And more text
to fill a line or two, so that the paragraph has several lines in it and
breaks with some glue and kerns: AVAW Te. Fi fl ffi.
\begin{equation}
  E = mc^2 \quad \text{and} \quad \sum_{i=1}^n i = \frac{n(n+1)}{2}
\end{equation}
\begin{figure}[t]
  \centering
  \rule{3cm}{2cm}
  \caption{A float.}
\end{figure}
\begin{align}
  a &= b + c \\
  d &= e
\end{align}
Inline $x^2$ math. \newpage Second page \(y\).
\end{document}
";

const BEAMER: &str = r"\documentclass{beamer}
\begin{document}
\begin{frame}{First}
  \begin{itemize}
    \item One
    \item Two $x$
  \end{itemize}
\end{frame}
\begin{frame}{Second}
  Text \pause more.
\end{frame}
\end{document}
";

const INCLUDE: &[(&str, &str)] = &[
    (
        "t.tex",
        "\\documentclass{report}\n\\begin{document}\n\\include{chapters/one}\n\
         \\include{chapters/two}\n\\input{chapters/three}\n\\end{document}\n",
    ),
    ("chapters/one.tex", "\\chapter{One}\nFirst chapter text.\n"),
    (
        "chapters/two.tex",
        "\\chapter{Two}\nSecond chapter text with $m$.\n",
    ),
    ("chapters/three.tex", "Input file three.\n"),
];

/// `\synctex=1` in the document, no option: a `.synctex.gz`.
const IN_DOCUMENT: &str = r"\synctex=1
\documentclass{article}
\begin{document}
Hello \textbf{world} $x+y$.
\end{document}
";

fn quiet(cmd: &mut Command, dir: &Path) -> bool {
    cmd.current_dir(dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

fn pool() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("pdftex.pool")
}

/// Our `pdftex.fmt` and `pdflatex.fmt`, made once per test process.
fn formats() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let d = common::fresh_dir("flashtex-synctex-fmt");
        for (job, ini) in [("pdftex", "pdfetex.ini"), ("pdflatex", "pdflatex.ini")] {
            let ok = quiet(
                Command::new(env!("CARGO_BIN_EXE_flashtex-initex"))
                    .args([
                        "-ini",
                        &format!("-jobname={job}"),
                        &format!("-progname={job}"),
                        "-etex",
                        "-translate-file=cp227.tcx",
                        ini,
                    ])
                    .env("FLASHTEX_POOL", pool()),
                &d,
            );
            assert!(
                ok && d.join(format!("{job}.fmt")).exists(),
                "making {job}.fmt"
            );
        }
        d
    })
}

/// Run both engines on `files` (the first is the main file `t.tex`) with
/// `args`, and compare the `.synctex` file each wrote (`gz`: the
/// `.synctex.gz`, decompressed).
fn check(fmt: &str, files: &[(&str, &str)], args: &[&str], gz: bool) {
    let Some(texbin) = find_texlive_bin() else {
        common::no_texlive();
        return;
    };
    let base = common::fresh_dir("flashtex-synctex");
    // Same length: the anchors count the `Input:` lines' bytes.
    let (ours, tex) = (base.join("a"), base.join("b"));
    for d in [&ours, &tex] {
        for (name, body) in files {
            let p = d.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        }
    }
    for _ in 0..2 {
        quiet(
            Command::new(env!("CARGO_BIN_EXE_flashtex-initex"))
                .arg(format!("-fmt={fmt}"))
                .arg(format!("-progname={fmt}"))
                .arg("-interaction=nonstopmode")
                .args(args)
                .arg("t.tex")
                .env("FLASHTEX_POOL", pool())
                .env("FLASHTEX_FORMATS", formats()),
            &ours,
        );
        quiet(
            Command::new(texbin.join(fmt))
                .arg("-interaction=nonstopmode")
                .args(args)
                .arg("t.tex"),
            &tex,
        );
    }
    let read = |d: &Path| -> String {
        let name = if gz { "t.synctex.gz" } else { "t.synctex" };
        let p = d.join(name);
        assert!(p.exists(), "no {name} in {}", d.display());
        let bytes = if gz {
            let out = Command::new("gzip").arg("-dc").arg(&p).output().unwrap();
            assert!(out.status.success(), "gzip -dc {}", p.display());
            out.stdout
        } else {
            std::fs::read(&p).unwrap()
        };
        let canon = std::fs::canonicalize(d).unwrap();
        String::from_utf8_lossy(&bytes)
            .replace(&*canon.to_string_lossy(), "<DIR>")
            .replace(&*d.to_string_lossy(), "<DIR>")
    };
    let (x, y) = (read(&ours), read(&tex));
    assert!(
        y.starts_with("SyncTeX Version:") && y.contains("Postamble:"),
        "oracle's file:\n{y}"
    );
    if x != y {
        let at = x.lines().zip(y.lines()).position(|(a, b)| a != b);
        panic!(
            "t.synctex differs from TeX Live's (first differing line {at:?}):\n--- ours\n{x}\n--- TeX Live\n{y}"
        );
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn plain_with_math_rules_kerns_and_forms() {
    check("pdftex", &[("t.tex", PLAIN)], &["-synctex=-1"], false);
}

#[test]
fn plain_with_every_option_bit() {
    // 2: no `.gz` suffix, 4: forms recorded, 8: `=` for a repeated v.
    check("pdftex", &[("t.tex", PLAIN)], &["-synctex=-15"], false);
}

#[test]
fn plain_in_dvi_mode() {
    // \pdfxform is an error in DVI mode.
    let dvi = PLAIN
        .replace(
            r"\setbox0\hbox{In a form \vrule width 2pt}\immediate\pdfxform0",
            "",
        )
        .replace(r"Form: \pdfrefxform\pdflastxform\ and", "");
    check(
        "pdftex",
        &[("t.tex", &dvi)],
        &["-synctex=-1", "-output-format=dvi"],
        false,
    );
}

#[test]
fn latex_article_with_math_floats_and_footnotes() {
    check("pdflatex", &[("t.tex", ARTICLE)], &["-synctex=-1"], false);
}

#[test]
fn latex_article_gzip() {
    check("pdflatex", &[("t.tex", ARTICLE)], &["-synctex=1"], true);
}

#[test]
fn beamer_deck() {
    check("pdflatex", &[("t.tex", BEAMER)], &["-synctex=-1"], false);
}

#[test]
fn included_chapters_with_relative_paths() {
    check("pdflatex", INCLUDE, &["-synctex=-1"], false);
}

#[test]
fn synctex_set_in_the_document() {
    check("pdflatex", &[("t.tex", IN_DOCUMENT)], &[], true);
}
