//! `flashtex web` end to end, through a built `flashtex-host` and the user's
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
    let d = std::env::temp_dir().join(format!("flashtex-web-e2e-{name}-{}", std::process::id()));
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

/// `flashtex web ARGS --host HOST`, in `cwd`.
fn web(host: &Path, cwd: &Path, args: &[&str]) -> (Option<i32>, String) {
    let formats = std::env::temp_dir().join("flashtex-build-e2e-formats");
    let o = Command::new(bin())
        .current_dir(cwd)
        .env("FLASHTEX_FORMAT_CACHE_DIR", formats)
        .arg("web")
        .args(args)
        .args(["--host", &host.to_string_lossy()])
        .output()
        .unwrap();
    (
        o.status.code(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

const PAPER: &str = "\\documentclass{article}
\\usepackage[pdftitle={A <b> \\& c}]{hyperref}
\\begin{document}
\\section{First words}\\label{a}
See \\ref{b} and \\href{https://example.org/?a=1&b=2}{there}
or \\href{javascript:alert(1)}{nowhere}. $x<y$ 100\\%
\\newpage
\\subsection{Later {MAIN}}\\label{b}
Back to \\ref{a}.
\\end{document}
";

/// The text between `a` and `b`, every time.
fn between<'a>(t: &'a str, a: &str, b: &str) -> Vec<&'a str> {
    (t.split(a).skip(1))
        .map(|r| r.split(b).next().unwrap())
        .collect()
}

#[test]
fn a_paper_is_one_page_that_needs_nothing() {
    let Some(host) = ready() else { return };
    let d = dir("paper");
    put(&d, &[("paper.tex", PAPER)]);
    let (code, said) = web(&host, &d, &["paper.tex"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("paper.html (2 pages, "), "{said}");
    let html = std::fs::read_to_string(d.join("paper.html")).unwrap();
    assert_eq!(
        between(&html, "<title>", "</title>"),
        ["A &lt;b&gt; &amp; c"]
    );

    assert!(html.contains("<html>"), "it says no language");

    // Two drawings, and the words over them.
    assert_eq!(html.matches("src=\"data:image/svg+xml,<svg ").count(), 2);
    let words = between(&html, "\" data-w=\"", "</p>").join("\n");
    for w in ["First words", "&lt; y 100%", "Back to"] {
        assert!(words.contains(w), "{w}: {words}");
    }
    // The contents, one inside the other, and links that go somewhere.
    let nav = between(&html, "<nav>", "</nav>")[0];
    let bare: Vec<_> = nav
        .split('<')
        .skip(1)
        .map(|t| t.split(['>', ' ']).next().unwrap())
        .collect();
    assert_eq!(bare.join(" "), "ol li a /a ol li a /a /li /ol /li /ol");
    assert!(nav.contains(">Later MAIN</a>"), "{nav}");
    let to = between(&html, "href=\"", "\"");
    let inside: Vec<_> = to.iter().filter_map(|t| t.strip_prefix('#')).collect();
    assert_eq!(inside.len(), 4, "{to:?}");
    for id in inside {
        assert!(html.contains(&format!("<i id=\"{id}\"")), "{id}");
    }
    assert!(to.contains(&"https://example.org/?a=1&amp;b=2"), "{to:?}");
    assert!(!html.contains("javascript:"));
    // Nothing is asked for elsewhere.
    for a in ["src=\"", "url("] {
        assert!(between(&html, a, "\"")
            .iter()
            .all(|t| t.starts_with("data:")));
    }
    // It is written again, but not over what someone else made.
    assert_eq!(
        web(&host, &d, &["paper.tex", "-q"]),
        (Some(0), String::new())
    );
    put(&d, &[("paper.html", "<p>Mine</p>")]);
    let (code, said) = web(&host, &d, &["paper.tex"]);
    assert_eq!(code, Some(1));
    assert!(said.contains("name the page with -o"), "{said}");
    assert_eq!(std::fs::read(d.join("paper.html")).unwrap(), b"<p>Mine</p>");
    let args = ["paper.tex", "-o", "paper.html", "--title", "{PAGES} <i>"];
    assert_eq!(web(&host, &d, &args).0, Some(0));
    let html = std::fs::read_to_string(d.join("paper.html")).unwrap();
    assert_eq!(
        between(&html, "<title>", "</title>"),
        ["&#123;PAGES} &lt;i&gt;"]
    );
}

/// Slides without beamer, which not every TeX Live has.
const TALK: &str = "\\documentclass{article}
\\usepackage[paperwidth=16cm,paperheight=9cm,margin=1cm]{geometry}
\\let\\frame\\relax\\newenvironment{frame}{\\clearpage}{}\\newcommand\\note[1]{}
\\begin{document}
\\begin{frame} One \\note{Say {PAGES} </script> \\emph{hello}.} \\end{frame}
\\begin{frame} Two \\end{frame}
\\note{After it.}
\\begin{frame} Three \\end{frame}
\\end{document}
";

#[test]
fn a_talks_notes_are_in_it_only_when_asked() {
    let Some(host) = ready() else { return };
    let d = dir("talk");
    put(&d, &[("talk.tex", TALK)]);
    let told = |html: &str| {
        let said = between(
            html,
            "<script id=\"notes\" type=\"application/json\">",
            "</script>",
        );
        said[0].to_string()
    };
    let (code, said) = web(&host, &d, &["talk.tex"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("(3 pages, ") && said.contains("--notes"),
        "{said}"
    );
    let html = std::fs::read_to_string(d.join("talk.html")).unwrap();
    assert_eq!(told(&html), "[]");
    assert!(!html.contains("After it"));

    let (code, said) = web(&host, &d, &["talk.tex", "--notes"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(!said.contains("speaker"), "{said}");
    let html = std::fs::read_to_string(d.join("talk.html")).unwrap();
    assert_eq!(
        told(&html),
        r#"["Say \u007bPAGES} \u003c/script> hello.","After it.",""]"#
    );
}

/// Unicode mode's host, as `ready`.
fn unicode_ready() -> Option<PathBuf> {
    use std::io::Write;
    let host = match std::env::var("FLASHTEX_HOST_UNICODE") {
        Ok(p) => Some(PathBuf::from(p)),
        Err(_) => bin().parent().and_then(Path::parent).map(|t| {
            let name = format!("flashtex-host-unicode{}", std::env::consts::EXE_SUFFIX);
            t.join("release").join(name)
        }),
    };
    let xelatex = pdflatex().is_some_and(|p| p.with_file_name("xelatex").is_file());
    let host = host.filter(|p| p.is_file() && xelatex);
    if host.is_none() {
        if std::env::var_os("FLASHTEX_REQUIRE_TEXLIVE").is_some_and(|v| v == "1") {
            panic!("no flashtex-host-unicode or no xelatex, and FLASHTEX_REQUIRE_TEXLIVE=1 says this run must have both");
        }
        let _ = writeln!(
            std::io::stderr(),
            "SKIPPED {}: no flashtex-host-unicode or no xelatex",
            std::thread::current().name().unwrap_or("?")
        );
    }
    host
}

/// Its export says nothing of the pages: the compile before it does.
#[test]
fn a_paper_in_unicode_mode_has_its_words_and_links() {
    let Some(host) = unicode_ready() else { return };
    let d = dir("unicode");
    let paper = PAPER.replace("Back to", "Zurück to").replace(
        "\\begin{document}",
        "\\hypersetup{pdflang=el-GR}\n\\begin{document}",
    );
    put(&d, &[("paper.tex", &paper)]);
    let (code, said) = web(&host, &d, &["paper.tex", "--mode", "unicode"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("paper.html (2 pages, "), "{said}");
    let html = std::fs::read_to_string(d.join("paper.html")).unwrap();
    assert!(html.contains("<html lang=\"el-GR\">"), "{}", &html[..200]);
    let words = between(&html, "\" data-w=\"", "</p>").join("\n");
    for w in ["First words", "100%", "Zurück to"] {
        assert!(words.contains(w), "{w}: {words}");
    }
    let to = between(&html, "href=\"", "\"");
    let inside: Vec<_> = to.iter().filter_map(|t| t.strip_prefix('#')).collect();
    assert_eq!(inside.len(), 4, "{to:?}");
    for id in inside {
        assert!(html.contains(&format!("<i id=\"{id}\"")), "{id}");
    }
    assert!(to.contains(&"https://example.org/?a=1&amp;b=2"), "{to:?}");
}

#[test]
fn a_paper_with_errors_says_so() {
    let Some(host) = ready() else { return };
    let d = dir("wrong");
    let text = "\\documentclass{article}\\title{On \\TeX}\\begin{document}\nA \\nosuch.\n\\end{document}\n";
    put(&d, &[("main.tex", text)]);
    let (code, said) = web(&host, &d, &[]);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("main.tex:2"), "{said}");
    assert!(said.contains("(1 page, "), "{said}");
    let html = std::fs::read_to_string(d.join("main.html")).unwrap();
    assert_eq!(between(&html, "<title>", "</title>"), ["On TeX"]);
}
