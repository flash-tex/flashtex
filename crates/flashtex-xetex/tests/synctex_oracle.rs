//! SyncTeX's output in the XeTeX engine (src/synctex.rs,
//! changes/synctex-rec.ch, and the controller flashtex_engine::synctex)
//! against a live oracle: TeX Live 2026's own `xetex`/`xelatex -synctex=N`,
//! run at test time on the same files, twice each (so that LaTeX's `.aux`
//! files are read), in two scratch directories whose paths have the same
//! length. The `.synctex` files must be the same byte for byte once each
//! side's directory is written `<DIR>`: the `Input:` lines name files by
//! absolute path, and an anchor line (`!N`) counts the bytes before it, so
//! equal lengths keep the anchors comparable. A `.synctex.gz` is compared
//! decompressed. The files are the pdfTeX engine's test's
//! (crates/flashtex-engine/tests/synctex_oracle.rs), without its forms.
//!
//! Our formats are made here with `-ini`, so the test does not depend on a
//! format cache.
#![cfg(unix)]

use flashtex_engine::resolver::find_texlive_bin;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// XeTeX has no forms: the pdfTeX test's plain file without them.
const PLAIN: &str = r"\hsize=4in
Hello world, this is a plain \TeX\ paragraph with some text to break into
lines. Here is math $a^2+b^2=c^2$ and a rule \vrule width 1pt height 5pt and
\kern3pt kerned text. {\bf Bold} {\it italic}.
\hbox{}\vbox{}
\hrule
$$\int_0^1 x\,dx = {1\over 2}$$
Leaders \leaders\hrule\hskip 1in\par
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

/// A scratch directory of this test's own. The clock alone does not tell
/// two apart: the Mac's counts microseconds, and two tests that started
/// in the same one shared a directory, each removing the other's
/// `t.synctex` ("no t.synctex"); the count and `create_dir` do.
fn fresh_dir(name: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    loop {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let d = std::env::temp_dir().join(format!(
            "flashtex-xetex-synctex-{name}-{}-{nanos}-{n}",
            std::process::id()
        ));
        match std::fs::create_dir(&d) {
            Ok(()) => return d,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => panic!("creating {}: {e}", d.display()),
        }
    }
}

/// TeX Live's bin directory, or `None` (a skip, unless
/// `FLASHTEX_REQUIRE_TEXLIVE=1` says this run must have one).
fn texlive() -> Option<PathBuf> {
    let found = find_texlive_bin();
    if found.is_none() {
        assert!(
            std::env::var_os("FLASHTEX_REQUIRE_TEXLIVE").is_none_or(|v| v != "1"),
            "no TeX Live found, and FLASHTEX_REQUIRE_TEXLIVE=1 says this run must have one"
        );
        eprintln!("no TeX Live found; skipping");
    }
    found
}

/// Our `xetex.fmt` and `xelatex.fmt`, made once per test process.
fn formats() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let d = fresh_dir("fmt");
        for (job, ini) in [("xetex", "xetex.ini"), ("xelatex", "xelatex.ini")] {
            let ok = quiet(
                Command::new(env!("CARGO_BIN_EXE_flashtex-xetex")).args([
                    "-ini",
                    &format!("-jobname={job}"),
                    &format!("-progname={job}"),
                    "-etex",
                    ini,
                ]),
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
    let Some(texbin) = texlive() else {
        return;
    };
    let base = fresh_dir("run");
    // Same length: the anchors count the `Input:` lines' bytes.
    let (ours, tex) = (base.join("a"), base.join("b"));
    for d in [&ours, &tex] {
        for (name, body) in files {
            let p = d.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        }
    }
    let mut formats_path = formats().as_os_str().to_owned();
    formats_path.push(":");
    for _ in 0..2 {
        quiet(
            Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
                .arg(format!("-fmt={fmt}"))
                .arg(format!("-progname={fmt}"))
                .arg("-interaction=nonstopmode")
                .args(args)
                .arg("t.tex")
                .env("TEXFORMATS", &formats_path),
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
fn plain_with_math_rules_and_kerns() {
    check("xetex", &[("t.tex", PLAIN)], &["-synctex=-1"], false);
}

#[test]
fn plain_with_every_option_bit() {
    // 2: no `.gz` suffix, 4: forms recorded (XeTeX has none), 8: `=` for a
    // repeated v.
    check("xetex", &[("t.tex", PLAIN)], &["-synctex=-15"], false);
}

#[test]
fn plain_to_xdv() {
    // `Output:xdv`, and positions without PDF's one-inch origin.
    check(
        "xetex",
        &[("t.tex", PLAIN)],
        &["-synctex=-1", "-no-pdf"],
        false,
    );
}

#[test]
fn latex_article_with_math_floats_and_footnotes() {
    check("xelatex", &[("t.tex", ARTICLE)], &["-synctex=-1"], false);
}

#[test]
fn latex_article_gzip() {
    check("xelatex", &[("t.tex", ARTICLE)], &["-synctex=1"], true);
}

#[test]
fn beamer_deck() {
    check("xelatex", &[("t.tex", BEAMER)], &["-synctex=-1"], false);
}

#[test]
fn included_chapters_with_relative_paths() {
    check("xelatex", INCLUDE, &["-synctex=-1"], false);
}

#[test]
fn synctex_set_in_the_document() {
    check("xelatex", &[("t.tex", IN_DOCUMENT)], &[], true);
}

/// Tests started at once get directories of their own.
#[test]
fn scratch_directories_started_at_once_are_distinct() {
    let threads: Vec<_> = (0..8)
        .map(|_| std::thread::spawn(|| (0..50).map(|_| fresh_dir("once")).collect::<Vec<_>>()))
        .collect();
    let dirs: Vec<PathBuf> = threads
        .into_iter()
        .flat_map(|t| t.join().unwrap())
        .collect();
    let distinct: std::collections::BTreeSet<_> = dirs.iter().collect();
    let n = distinct.len();
    for d in &dirs {
        let _ = std::fs::remove_dir(d);
    }
    assert_eq!(n, dirs.len(), "directories shared");
}
