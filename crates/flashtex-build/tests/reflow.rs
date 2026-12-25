//! `flashtex web --reflow` and e-books end to end, through a built `flashtex-host` and the
//! user's TeX Live (skipped when either is missing, as tests/cli.rs does).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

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
    let d = std::env::temp_dir().join(format!("flashtex-reflow-e2e-{name}-{}", std::process::id()));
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

/// `flashtex web ARGS --host HOST` in `cwd`: exit code and what it said.
fn web(host: &Path, cwd: &Path, args: &[&str]) -> (Option<i32>, String) {
    let o: Output = Command::new(bin())
        .current_dir(cwd)
        .env(
            "FLASHTEX_FORMAT_CACHE_DIR",
            std::env::temp_dir().join("flashtex-build-e2e-formats"),
        )
        .arg("web")
        .args(args)
        .args(["--host", &host.to_string_lossy()])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&o.stderr).into_owned();
    (o.status.code(), said)
}

const PAPER: &str = r"\documentclass{article}
\usepackage{amsmath,amsthm,booktabs,hyperref}
\usepackage[shortlabels]{enumitem}
\newtheorem{lemma}{Lemma}
\title{On \emph{Trees}}\author{A. Uthor}\date{}
\begin{document}
\maketitle
\section{One}\label{one}
A first paragraph that is long enough to fill more than one line of the page it
is set on, with \textbf{bold words}, a formula $a^2+b^2$, a note\footnote{The
note.} and a reference to Section~\ref{two} and to \cite{k}.
\begin{lemma}\label{l} It holds. \end{lemma}
\begin{equation} E = mc^2 \end{equation}
\begin{enumerate}[(a)]\item apple \item pear \end{enumerate}
\section{Two}\label{two}
\begin{tabular}{lr}\toprule Name & Size \\\midrule x & 10 \\ y & 200 \\\bottomrule\end{tabular}

\href{https://example.org/}{A site}, \href{javascript:alert(1)}{not one}.
\begin{thebibliography}{9}\bibitem{k} Knuth.\end{thebibliography}
\end{document}
";

#[test]
fn a_page_that_reflows() {
    let Some(host) = ready() else { return };
    let d = dir("page");
    put(&d, &[("p.tex", PAPER)]);
    let (code, said) = web(&host, &d, &["p.tex", "--reflow", "--lang", "en-GB"]);
    assert_eq!(code, Some(0), "{said}");
    let html = std::fs::read_to_string(d.join("p.html")).unwrap();
    for want in [
        "lang=\"en-GB\"",
        "<title>On Trees</title>",
        "On <em>Trees</em>",
        "a formula <svg class=\"m\"",
        "aria-label=\"a^2+b^2\"",
        "<span class=\"label\">(a)</span>",
        "<td>x</td>",
        "href=\"https://example.org/\"",
        "The note.",
    ] {
        assert!(html.contains(want), "{want}\n{html}");
    }
    // the words are text, once, and nothing in it runs or is fetched
    assert_eq!(html.matches("long enough to fill").count(), 1);
    assert_eq!(html.matches(">pear<").count(), 1);
    assert!(!html.contains("javascript:") && !html.contains("src=\"http"));
    // each link inside it goes somewhere
    let ends: Vec<&str> = html.split("href=\"#").skip(1).collect();
    assert!(ends.len() > 4);
    for to in ends {
        let id = to.split('"').next().unwrap();
        assert!(html.contains(&format!("id=\"{id}\"")), "{id}");
    }
    // the paper is as it was, and a page that is not ours stays
    assert_eq!(std::fs::read_to_string(d.join("p.tex")).unwrap(), PAPER);
    let mut names: Vec<_> = (std::fs::read_dir(&*d).unwrap())
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["p.html", "p.tex"]);
    put(&d, &[("p.html", "mine")]);
    let (code, said) = web(&host, &d, &["p.tex", "--reflow"]);
    assert_eq!(code, Some(1));
    assert!(said.contains("name the page with -o"), "{said}");
}

#[test]
fn an_e_book() {
    let Some(host) = ready() else { return };
    let d = dir("book");
    put(&d, &[("p.tex", PAPER)]);
    let (code, said) = web(&host, &d, &["p.tex", "-o", "p.epub", "--title", "A & B"]);
    assert_eq!(code, Some(0), "{said}");
    let zip = std::fs::read(d.join("p.epub")).unwrap();
    // the kind of file it is, as the first thing in it and not compressed
    assert_eq!(&zip[30..58], b"mimetypeapplication/epub+zip");
    for name in [
        "META-INF/container.xml",
        ".opf",
        "contents.xhtml",
        "text2.xhtml",
    ] {
        let there = zip.windows(name.len()).any(|w| w == name.as_bytes());
        assert!(there, "{name}");
    }
}

#[test]
fn what_it_refuses() {
    let Some(host) = ready() else { return };
    let d = dir("refuses");
    put(
        &d,
        &[(
            "t.tex",
            r"\documentclass{beamer}\begin{document}\begin{frame}x\end{frame}\end{document}",
        )],
    );
    let (code, said) = web(&host, &d, &["t.tex", "--reflow"]);
    assert_eq!(code, Some(1));
    assert!(said.contains("Beamer"), "{said}");
    for args in [
        &["t.tex", "--reflow", "--notes"][..],
        &["t.tex", "--lang", "de"],
    ] {
        assert_eq!(web(&host, &d, args).0, Some(2));
    }
}

/// The text of an editor, not saved yet, as each kind of file.
#[test]
fn text_that_is_not_saved() {
    let Some(host) = ready() else { return };
    let d = dir("overlay");
    let typed = "\\documentclass{article}\n\\title{Typed}\n\\begin{document}\n\\input{part}\n\\nope\n\\end{document}\n";
    put(
        &d,
        &[
            ("p.tex", "saved, and no paper"),
            ("part.tex", "The part.\n"),
            ("new/p", typed),
        ],
    );
    let entry = format!("p.tex\0{}\0", d.join("new/p").display());
    std::fs::write(d.join("new/list"), entry).unwrap();
    for (name, more) in [
        ("p.html", &["--reflow"][..]),
        ("p.html", &[]),
        ("x.epub", &[]),
    ] {
        let mut args = vec!["p.tex", "--progress", "--overlay", "new/list"];
        args.extend(more);
        if name == "x.epub" {
            args.extend(["-o", name]);
        }
        let (code, said) = web(&host, &d, &args);
        assert_eq!(code, Some(1), "{args:?}: {said}");
        for l in [
            "web: typesetting\n",
            "web: reading\n",
            "1 error(s)",
            "p.tex:5:1: error: ",
        ] {
            assert!(said.contains(l), "{args:?}: {l}: {said}");
        }
        let made = std::fs::read(d.join(name)).unwrap();
        if name == "p.html" {
            let html = String::from_utf8(made).unwrap();
            assert!(html.contains("<title>Typed</title>"), "{args:?}");
            assert!(html.contains("The part."), "{args:?}");
        }
    }
    let saved = std::fs::read_to_string(d.join("p.tex")).unwrap();
    assert_eq!(saved, "saved, and no paper");
}
