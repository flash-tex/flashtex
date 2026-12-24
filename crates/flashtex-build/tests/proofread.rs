//! `flashtex proofread` end to end, through a built `flashtex-host` and the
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
    let d = std::env::temp_dir().join(format!(
        "flashtex-proofread-e2e-{name}-{}",
        std::process::id()
    ));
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

/// `flashtex proofread ARGS --host HOST` in `cwd`: exit code and lines.
fn proofread(host: &Path, cwd: &Path, args: &[&str]) -> (Option<i32>, Vec<String>, String) {
    let o: Output = Command::new(bin())
        .current_dir(cwd)
        .env(
            "FLASHTEX_FORMAT_CACHE_DIR",
            std::env::temp_dir().join("flashtex-build-e2e-formats"),
        )
        .arg("proofread")
        .args(args)
        .args(["--host", &host.to_string_lossy()])
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (
        o.status.code(),
        text(&o.stdout).lines().map(String::from).collect(),
        text(&o.stderr),
    )
}

/// A figure whose only font is a Type 3 one, as Matplotlib writes it.
const PLOT: &str = "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 20 20]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>endobj\n\
4 0 obj<</Length 21>>stream\nBT /F 9 Tf (a) Tj ET \nendstream endobj\n\
5 0 obj<</Type/Font/Subtype/Type3/Name/DejaVuSans/FontBBox[0 0 9 9]/FontMatrix[.1 0 0 .1 0 0]\
/FirstChar 97/LastChar 97/Widths[9]/Encoding<</Differences[97/a]>>/CharProcs<</a 6 0 R>>/Resources<<>>>>endobj\n\
6 0 obj<</Length 23>>stream\n9 0 0 0 9 9 d1 0 0 9 9 re f\nendstream endobj\n\
trailer<</Root 1 0 R/Size 7>>\n%%EOF\n";

/// A grey PNG of `side` pixels, one bit each, all black: its data stored,
/// not compressed.
fn png(side: u32) -> Vec<u8> {
    let crc = |b: &[u8]| {
        !b.iter().fold(!0u32, |c, &x| {
            (0..8).fold(c ^ u32::from(x), |c, _| {
                (c >> 1) ^ (0xedb8_8320 & (c & 1).wrapping_neg())
            })
        })
    };
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |name: &[u8], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let body = [name, data].concat();
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    };
    let s = side.to_be_bytes();
    chunk(b"IHDR", &[&s[..], &s[..], &[1, 0, 0, 0, 0]].concat());
    let rows = vec![0u8; (side * (1 + side.div_ceil(8))) as usize];
    let n = rows.len() as u16;
    let mut z = vec![0x78, 1, 1];
    z.extend(n.to_le_bytes());
    z.extend((!n).to_le_bytes());
    z.extend(&rows);
    // (Adler-32 of zeros)
    z.extend((u32::from(n) << 16 | 1).to_be_bytes());
    chunk(b"IDAT", &z);
    chunk(b"IEND", b"");
    out
}

const PAPER: &str = r"\documentclass{article}
\usepackage{graphicx}
\begin{document}
\input{sections/intro}
As \ref{fig:none} shows, and \cite{nobody}.
\begin{figure}
\includegraphics[width=3in]{photo}
\caption{A photograph}\label{fig:photo}
\end{figure}
\begin{figure}
\includegraphics{plot}
\caption{A plot}\label{fig:plot}
\end{figure}

See Figure~\ref{fig:plot}. \mbox{A line which is far too long to fit, because nothing in it may be broken, wherever TeX tries}
\end{document}
";

#[test]
fn what_a_paper_has_left_to_fix() {
    let Some(h) = ready() else { return };
    let d = dir("paper");
    put(
        &d,
        &[
            ("paper.tex", PAPER),
            (
                "sections/intro.tex",
                "We show that the the method works.\n\nTODO: say how. % TODO\n",
            ),
            ("plot.pdf", PLOT),
        ],
    );
    std::fs::write(d.join("photo.png"), png(200)).unwrap();
    let before = std::fs::read_dir(&*d).unwrap().count();
    let (code, lines, err) = proofread(&h, &d, &["paper.tex"]);
    let has = |s: &str| lines.iter().filter(|l| l.contains(s)).count();
    assert_eq!(code, Some(1), "{lines:#?}\n{err}");
    for once in [
        "paper.tex:5: the reference fig:none is not defined",
        "paper.tex:5: the citation nobody is not defined",
        "sections/intro.tex:1: \u{201c}the the\u{201d}",
        "sections/intro.tex:3: \u{201c}TODO\u{201d}",
        "paper.tex:6: the text never refers to this figure (fig:photo)",
        "paper.tex:15: a line sticks out ",
        "plot.pdf: a Type 3 font",
        "photo.png has 200 \u{d7} 200 pixels for 3.0 \u{d7} 3.0 inches: 67 dots per inch",
        "8 things to look at.",
    ] {
        assert_eq!(has(once), 1, "{once}: {lines:#?}\n{err}");
    }
    assert_eq!(lines.len(), 9, "{lines:#?}");
    assert_eq!(
        std::fs::read_dir(&*d).unwrap().count(),
        before,
        "it wrote something"
    );

    // For a program; and `--dpi`.
    let (code, lines, err) = proofread(&h, &d, &["paper.tex", "--json", "--dpi", "50"]);
    assert_eq!((code, lines.len()), (Some(1), 7), "{lines:#?}\n{err}");
    assert!(
        lines.contains(
            &r#"{"kind":"repeated-word","message":"\u201cthe the\u201d: the word is there twice","file":"sections/intro.tex","line":1}"#
                .replace("\\u201c", "\u{201c}")
                .replace("\\u201d", "\u{201d}")
        ),
        "{lines:#?}"
    );

    // Text not saved yet, as an editor hands it over.
    put(&d, &[("ov/new.tex", "We show that the method works.\n")]);
    std::fs::write(
        d.join("ov/list"),
        format!("sections/intro.tex\0{}\0", d.join("ov/new.tex").display()),
    )
    .unwrap();
    let list = d.join("ov/list");
    let (_, lines, err) = proofread(&h, &d, &["paper.tex", "--overlay", &list.to_string_lossy()]);
    assert!(
        !lines.iter().any(|l| l.contains("intro")),
        "{lines:#?}\n{err}"
    );
    assert_eq!(lines.len(), 7, "{lines:#?}\n{err}");
}

#[test]
fn the_bibliography() {
    let Some(h) = ready() else { return };
    let d = dir("bib");
    put(
        &d,
        &[
            (
                "a.tex",
                "\\documentclass{article}\\begin{document}\\cite{one,two}\\bibliographystyle{plain}\\bibliography{lib/refs}\\end{document}",
            ),
            (
                "lib/refs.bib",
                "@article{one, author={A. Knuth}, title={The {TeX}book}, journal={J}, year=1984}\n\
                 @article{two, author={A. Knuth}, title={The TeXbook}, year=1984}\n\
                 @article{unused, title={x}}\n",
            ),
        ],
    );
    let (code, lines, err) = proofread(&h, &d, &["a.tex", "-q"]);
    assert_eq!(code, Some(1), "{err}");
    assert_eq!(
        lines,
        [
            "lib/refs.bib:2: two has no journal",
            "lib/refs.bib:2: one and two are the same work: the list has it twice",
        ],
        "{err}"
    );
}

#[test]
fn a_clean_paper_and_one_that_does_not_typeset() {
    let Some(h) = ready() else { return };
    let d = dir("clean");
    put(
        &d,
        &[
            (
                "a.tex",
                "\\documentclass{article}\\begin{document}All is well.\\end{document}",
            ),
            (
                "b.tex",
                "\\documentclass{no-such-class}\\begin{document}x\\end{document}",
            ),
        ],
    );
    let (code, lines, err) = proofread(&h, &d, &["a.tex"]);
    assert_eq!(
        (code, lines),
        (Some(0), vec!["Nothing to look at.".to_string()]),
        "{err}"
    );
    let (code, lines, err) = proofread(&h, &d, &["b.tex"]);
    assert_eq!((code, lines.len()), (Some(2), 0), "{err}");
    assert!(err.contains("no-such-class"), "{err}");
}
