//! `flashtex pack` end to end, through a built `flashtex-host` and the
//! user's TeX Live (skipped when either is missing, as tests/cli.rs does).
//! two versions typeset, compared on their pages, the NEW PDF annotated.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use flashtex_pdf::inflate::inflate_raw;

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
    let d = std::env::temp_dir().join(format!("flashtex-pack-e2e-{name}-{}", std::process::id()));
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

/// A one-page PDF to include, a little box.
const FIG: &str = "%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 20 20]/Contents 4 0 R/Resources<<>>>>endobj\n\
4 0 obj<</Length 13>>stream\n2 2 9 9 re f \nendstream endobj\n\
trailer<</Root 1 0 R/Size 5>>\n%%EOF\n";

/// `flashtex pack ARGS --host HOST`, in `cwd`, with `home` as TEXMFHOME.
fn pack(host: &Path, cwd: &Path, home: Option<&Path>, args: &[&str]) -> (bool, String, String) {
    let mut c = Command::new(bin());
    c.current_dir(cwd)
        .env(
            "FLASHTEX_FORMAT_CACHE_DIR",
            std::env::temp_dir().join("flashtex-build-e2e-formats"),
        )
        .arg("pack")
        .args(args)
        .args(["--host", &host.to_string_lossy()]);
    if let Some(h) = home {
        c.env("TEXMFHOME", h);
    }
    let o: Output = c.output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (o.status.success(), text(&o.stdout), text(&o.stderr))
}

/// The archive's files, in order.
fn unzip(f: &Path) -> Vec<(String, String)> {
    let z = std::fs::read(f).unwrap();
    let u16_at = |i: usize| usize::from(u16::from_le_bytes([z[i], z[i + 1]]));
    let u32_at = |i: usize| u32::from_le_bytes([z[i], z[i + 1], z[i + 2], z[i + 3]]) as usize;
    let (mut i, mut v) = (0, vec![]);
    while z[i..].starts_with(b"PK\x03\x04") {
        let name = i + 30;
        let data = name + u16_at(i + 26);
        let end = data + u32_at(i + 18);
        let bytes = match u16_at(i + 8) {
            8 => inflate_raw(&z[data..end], 1 << 24).unwrap(),
            _ => z[data..end].to_vec(),
        };
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        v.push((text(&z[name..data]), text(&bytes)));
        i = end;
    }
    v
}

fn names(v: &[(String, String)]) -> Vec<&str> {
    v.iter().map(|f| f.0.as_str()).collect()
}

const PAPER: &str = "\\documentclass{article}\n\\usepackage{graphicx,mymacros}\n\
\\begin{document}\n% ask Ann before sending\nHello\\cite{k} % not sure\n\
\\input{sections/one}\n\\includegraphics{figs/box}\n\
\\url\n\\bibliographystyle{plain}\\bibliography{refs}\n\\end{document}\nold text\n";

fn paper(d: &Path) {
    put(
        d,
        &[
            ("main.tex", PAPER),
            ("sections/one.tex", "One.\\label{o} See \\ref{o}.% todo\n"),
            ("mymacros.sty", "\\def\\url{\\texttt{a\\%b}}% ours\n"),
            (
                "refs.bib",
                "@book{k, author={A. Author}, title={T}, publisher={P}, year=2001}\n",
            ),
            ("figs/box.pdf", FIG),
            ("figs/old.pdf", FIG),
            ("notes.txt", "private"),
            (".secret", "x"),
            ("main.log", "x"),
        ],
    );
}

#[test]
fn a_paper_is_packed_with_what_it_reads_and_nothing_else() {
    let Some(host) = ready() else { return };
    let d = dir("paper");
    paper(&d);
    let (ok, out, err) = pack(&host, &d, None, &["--add", "notes.txt"]);
    assert!(ok, "{err}");
    let z = unzip(&d.join("main.zip"));
    assert_eq!(
        names(&z),
        [
            "figs/box.pdf",
            "main.bbl",
            "main.tex",
            "mymacros.sty",
            "notes.txt",
            "refs.bib",
            "sections/one.tex"
        ],
        "{out}{err}"
    );
    assert!(z[1].1.contains("\\bibitem{k}"), "{}", z[1].1);
    assert_eq!(z[2].1, PAPER, "without --strip-comments, as it is");
    assert!(
        out.contains("left out, not used by the paper: figs/old.pdf\n"),
        "{out}"
    );
    assert!(err.contains("still has 4 comments"), "{err}");
    assert!(
        err.contains("typeset again from these files alone: 1 page"),
        "{err}"
    );

    // the same without the comments, as JSON, in a .tar.gz
    let (ok, out, err) = pack(
        &host,
        &d,
        None,
        &["--strip-comments", "--json", "-o", "src.tar.gz"],
    );
    assert!(ok, "{err}");
    assert!(
        out.contains("\"comments\":4") && out.contains("\"comments_removed\":true"),
        "{out}"
    );
    assert!(
        out.contains("{\"path\":\"main.bbl\",") && out.contains("\"from\":\"tool\""),
        "{out}"
    );
    let g = std::fs::read(d.join("src.tar.gz")).unwrap();
    let t = inflate_raw(&g[10..g.len() - 8], 1 << 24).unwrap();
    let t = String::from_utf8_lossy(&t);
    assert!(
        t.contains("Hello\\cite{k} %\n") && t.contains("% ours"),
        "the .sty is left alone"
    );
    assert!(
        !t.contains("Ann") && !t.contains("old text") && !t.contains("todo"),
        "{t}"
    );
}

#[test]
fn a_style_from_the_users_own_tree_goes_with_it() {
    let Some(host) = ready() else { return };
    let d = dir("tree");
    put(
        &d,
        &[
            ("texmf/tex/latex/mine/mine.sty", "\\def\\hi{Hi}\n"),
            (
                "p/main.tex",
                "\\documentclass{article}\\usepackage{mine}\\begin{document}\\hi\\end{document}\n",
            ),
        ],
    );
    let (ok, out, err) = pack(&host, &d.join("p"), Some(&d.join("texmf")), &[]);
    assert!(ok, "{err}");
    assert_eq!(
        names(&unzip(&d.join("p/main.zip"))),
        ["main.tex", "mine.sty"],
        "{out}"
    );
    assert!(out.contains("mine.sty  (from your own TeX tree)"), "{out}");
}

#[test]
fn files_above_the_papers_folder_keep_their_paths() {
    let Some(host) = ready() else { return };
    let d = dir("above");
    put(
        &d,
        &[
            ("figs/box.pdf", FIG),
            (
                "paper/main.tex",
                "\\documentclass{article}\\usepackage{graphicx}\\begin{document}\
                 \\includegraphics{../figs/box.pdf}\\end{document}\n",
            ),
        ],
    );
    let (ok, _, err) = pack(&host, &d.join("paper"), None, &[]);
    assert!(ok, "{err}");
    assert_eq!(
        names(&unzip(&d.join("paper/main.zip"))),
        ["figs/box.pdf", "paper/main.tex"]
    );
    assert!(err.contains("the main file is in paper/"), "{err}");
}

#[test]
fn what_would_not_build_elsewhere_is_refused() {
    let Some(host) = ready() else { return };
    let d = dir("refused");
    let full = d.join("figs/box.pdf");
    put(&d, &[("figs/box.pdf", FIG)]);
    // a full path
    put(
        &d,
        &[(
            "a/main.tex",
            &format!(
                "\\documentclass{{article}}\\usepackage{{graphicx}}\\begin{{document}}\
                 \\includegraphics{{{}}}\\end{{document}}\n",
                full.display()
            ),
        )],
    );
    let (ok, _, err) = pack(&host, &d.join("a"), None, &[]);
    assert!(!ok && err.contains("by its full path"), "{err}");
    assert!(!d.join("a/main.zip").exists());
    // a comment the paper typesets
    put(
        &d,
        &[(
            "b/main.tex",
            "\\documentclass{article}\\usepackage{listings}\\begin{document}\n\
             \\lstinputlisting{main.tex} % shown\n\\end{document}\n",
        )],
    );
    let (ok, _, err) = pack(&host, &d.join("b"), None, &["--strip-comments"]);
    assert!(
        !ok && err.contains("the paper is different on page 1"),
        "{err}"
    );
    assert!(!d.join("b/main.zip").exists());
    let (ok, _, err) = pack(&host, &d.join("b"), None, &[]);
    assert!(ok, "{err}");
}

/// As the Mac app runs it: the editor's text for one file, the project's
/// folder untouched, the stages told.
#[test]
fn an_editors_unsaved_text_is_what_is_packed() {
    let Some(host) = ready() else { return };
    let d = dir("overlay");
    let p = d.join("my paper");
    paper(&p);
    let out = d.join("out.zip");
    put(&d, &[("buffer", &PAPER.replace("Hello", "Goodbye"))]);
    let list = format!("main.tex\0{}\0", d.join("buffer").display());
    put(&d, &[("list", &list)]);
    let at = |f: &Path| f.to_string_lossy().into_owned();
    let (ok, json, err) = pack(
        &host,
        &d,
        None,
        &[
            "--overlay",
            &at(&d.join("list")),
            "--progress",
            "--json",
            "-o",
            &at(&out),
            &at(&p),
        ],
    );
    assert!(ok, "{err}");
    let z = unzip(&out);
    assert_eq!(
        names(&z),
        [
            "figs/box.pdf",
            "main.bbl",
            "main.tex",
            "mymacros.sty",
            "refs.bib",
            "sections/one.tex"
        ]
    );
    assert!(z[2].1.contains("Goodbye"), "{}", z[2].1);
    assert!(
        json.contains("\"left_out\":[\"figs/old.pdf\",\"notes.txt\"]"),
        "{json}"
    );
    let stages: Vec<&str> = err
        .lines()
        .filter(|l| l.starts_with("flashtex: pack: "))
        .collect();
    assert_eq!(
        stages,
        ["flashtex: pack: typesetting", "flashtex: pack: checking"]
    );
    assert_eq!(std::fs::read_to_string(p.join("main.tex")).unwrap(), PAPER);
}
