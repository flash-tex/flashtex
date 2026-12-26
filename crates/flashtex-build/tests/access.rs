//! `flashtex accessible` end to end, through a built `flashtex-host` and the
//! user's TeX Live (skipped when either is missing, as tests/cli.rs does).

use flashtex_pdf::reader::{Obj, PdfFile};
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
        "flashtex-accessible-e2e-{name}-{}",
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

/// `flashtex accessible ARGS --host HOST` in `cwd`: exit code and lines.
fn accessible(host: &Path, cwd: &Path, args: &[&str]) -> (Option<i32>, Vec<String>, String) {
    let o: Output = Command::new(bin())
        .current_dir(cwd)
        .env(
            "FLASHTEX_FORMAT_CACHE_DIR",
            std::env::temp_dir().join("flashtex-build-e2e-formats"),
        )
        .arg("accessible")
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

const PAPER: &str = r"% !TeX program = pdflatex
\documentclass{article}
\usepackage{graphicx}
\usepackage[ngerman,british]{babel}
\begin{document}
\section{One}
Text\footnote{A note.}
\subsubsection{Deep}
\includegraphics[width=1in]{photo}

\input{table}
\end{document}
";

const TABLE: &str = r"\begin{tabular}{l|l}\hline A & B \\\hline 1 & 2 \\\hline\end{tabular}
";

/// What a PDF's pages draw, unpacked.
fn contents(pdf: &Path) -> (PdfFile, String) {
    let f = PdfFile::parse(&std::fs::read(pdf).unwrap()).unwrap();
    let mut all = String::new();
    for p in f.pages().unwrap() {
        all.push_str(&String::from_utf8_lossy(&f.page_content(p).unwrap()));
    }
    (f, all)
}

/// Every line drawn is marked as decoration, and no mark is left open.
fn all_lines_are_marked(c: &str) {
    let mut open = 0i32;
    let mut lines = 0;
    for w in c.split_ascii_whitespace() {
        match w {
            "BMC" | "BDC" => open += 1,
            "EMC" => open -= 1,
            "S" | "f" => {
                assert!(open > 0, "a line without a mark: {c}");
                lines += 1;
            }
            _ => {}
        }
        assert!(open >= 0, "{c}");
    }
    assert_eq!(open, 0);
    // (the table's five, the footnote's)
    assert!(lines >= 6, "{lines}: {c}");
}

#[test]
fn a_paper_for_a_screen_reader() {
    let Some(h) = ready() else { return };
    let d = dir("paper");
    put(&d, &[("paper.tex", PAPER), ("table.tex", TABLE)]);
    std::fs::write(d.join("photo.png"), png(200)).unwrap();
    let (code, lines, err) = accessible(&h, &d, &["paper.tex"]);
    assert_eq!(code, Some(1), "{lines:#?}\n{err}");
    // PDF/UA-1, the default: LaTeX must not find the PDF version changed under it.
    assert!(
        !lines.iter().any(|l| l.contains("PDF version has changed")),
        "{lines:#?}"
    );
    let starts = [
        "the PDF has no title",
        "paper.tex:9: photo.png has no description: \\includegraphics[alt={",
        "page 1: a heading of level 3 right after one of level 1",
        "page 1: nothing says which cells of this table are its headings",
        "4 things left to do.",
    ];
    assert_eq!(lines.len(), starts.len(), "{lines:#?}\n{err}");
    for (l, s) in lines.iter().zip(starts) {
        assert!(l.starts_with(s), "{l}");
    }
    assert!(
        err.contains("paper-accessible.pdf, language en-GB"),
        "{err}"
    );
    let (f, c) = contents(&d.join("paper-accessible.pdf"));
    let cat = f.catalog().unwrap();
    assert!(cat.contains_key("StructTreeRoot"));
    assert_eq!(f.get(cat, "Lang"), Some(&Obj::String(b"en-GB".to_vec())));
    all_lines_are_marked(&c);
    // The paper is as it was, and nothing else is there.
    assert_eq!(std::fs::read_to_string(d.join("paper.tex")).unwrap(), PAPER);
    assert_eq!(std::fs::read_dir(&*d).unwrap().count(), 4);

    // What the author can give, given.
    let fixed = PAPER
        .replace("\\subsubsection", "\\subsection")
        .replace("[width=1in]", "[width=1in,alt={A black square}]");
    put(&d, &[("paper.tex", &fixed)]);
    let (code, lines, err) = accessible(
        &h,
        &d,
        &[
            "--title",
            "Größe & 50% more",
            "--header-rows",
            "1",
            "--lang",
            "cy",
            "-o",
            "out.pdf",
            "--standard",
            "ua-2",
        ],
    );
    assert_eq!(code, Some(0), "{lines:#?}\n{err}");
    assert_eq!(lines, ["Nothing left to do that a program can tell."]);
    let (f, c) = contents(&d.join("out.pdf"));
    all_lines_are_marked(&c);
    let title = f.info().and_then(|i| f.get(i, "Title"));
    let utf16 = |b: &[u8]| -> String {
        let u: Vec<u16> = b[2..]
            .chunks(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16(&u).unwrap()
    };
    assert!(
        matches!(title, Some(Obj::String(s)) if utf16(s) == "Größe & 50% more"),
        "{title:?}"
    );
    assert_eq!(
        f.get(f.catalog().unwrap(), "Lang"),
        Some(&Obj::String(b"cy".to_vec()))
    );
}

#[test]
fn text_too_pale_to_read() {
    let Some(h) = ready() else { return };
    let d = dir("pale");
    let paper = "\\documentclass{article}\\usepackage{color}\\title{T}
\\begin{document}\\maketitle
Black, \\textcolor[gray]{.7}{pale one} and \\colorbox{black}{\\color{white}fine}.
\\newpage
\\textcolor[gray]{.7}{Another}, \\textcolor[gray]{.4}{grey enough}.
\\end{document}
";
    put(&d, &[("paper.tex", paper)]);
    let (code, lines, err) = accessible(&h, &d, &[]);
    assert_eq!(code, Some(1), "{lines:#?}\n{err}");
    let pale = "\u{201c}pale one\u{201d} is #b3b3b3 on white, a contrast of 2.0 to 1, and small text needs 4.5: #767676 has it";
    assert_eq!(
        lines,
        [&format!("pages 1 and 2: {pale}"), "1 thing left to do."]
    );
    let (_, lines, _) = accessible(&h, &d, &["--json"]);
    assert_eq!(lines.len(), 2, "{lines:#?}");
    assert!(
        lines[1].starts_with("{\"kind\":\"low-contrast\",") && lines[1].ends_with("\"page\":2}"),
        "{lines:#?}"
    );
}

/// A paper that opens with `\DocumentMetadata` says for itself what it
/// wants.
#[test]
fn a_paper_with_metadata_of_its_own() {
    let Some(h) = ready() else { return };
    let d = dir("own");
    let own = "\\DocumentMetadata{lang=fr,tagging=on}\n\\documentclass{article}\n\\title{T}\n\\begin{document}\\maketitle\nA\\nope\n\\end{document}\n";
    put(
        &d,
        &[("a.tex", own), ("b.tex", &own.replace(",tagging=on", ""))],
    );
    let (code, lines, err) = accessible(&h, &d, &["a.tex", "--json"]);
    assert_eq!(code, Some(1), "{lines:#?}\n{err}");
    assert_eq!(
        lines,
        [r#"{"kind":"error","message":"Undefined control sequence","file":"a.tex","line":5}"#]
    );
    let (f, _) = contents(&d.join("a-accessible.pdf"));
    assert_eq!(
        f.get(f.catalog().unwrap(), "Lang"),
        Some(&Obj::String(b"fr".to_vec()))
    );
    for (args, says) in [
        (
            &["a.tex", "--lang", "de"][..],
            "a \\DocumentMetadata of its own",
        ),
        (&["b.tex"], "add tagging=on to b.tex's \\DocumentMetadata"),
        (&["c.tex"], "c.tex"),
        (&["a.tex", "--lang", "d e"], "no language tag"),
    ] {
        let (code, lines, err) = accessible(&h, &d, args);
        assert_eq!((code, lines.len()), (Some(2), 0), "{lines:#?}\n{err}");
        assert!(err.contains(says), "{err}");
    }
    assert!(!d.join("b-accessible.pdf").exists());
}

/// The text of an editor, not saved yet: a paper with and without a
/// `\DocumentMetadata` of its own.
#[test]
fn text_that_is_not_saved() {
    let Some(h) = ready() else { return };
    let d = dir("overlay");
    let saved = "\\documentclass{article}\n\\title{T}\n\\begin{document}\\maketitle\n\\input{part}\n\\end{document}\n";
    put(
        &d,
        &[
            ("a.tex", saved),
            ("part.tex", "Saved.\n"),
            ("new/a", &saved.replace("\\input", "\\nope\\input")),
            ("new/part", "Typed.\n\n\\nada\n"),
        ],
    );
    let list = d.join("new/list");
    let of = |names: &[(&str, &str)]| {
        let l: String = (names.iter())
            .map(|(n, f)| format!("{n}\0{}\0", d.join(f).display()))
            .collect();
        std::fs::write(&list, l).unwrap();
        let list = list.to_string_lossy().into_owned();
        accessible(
            &h,
            &d,
            &["a.tex", "--json", "--progress", "--overlay", &list],
        )
    };
    let at = |f: &str, l: u32| {
        format!(
            r#"{{"kind":"error","message":"Undefined control sequence","file":"{f}","line":{l}}}"#
        )
    };
    let (code, lines, err) = of(&[("a.tex", "new/a"), ("part.tex", "new/part")]);
    assert_eq!(code, Some(1), "{lines:#?}\n{err}");
    assert_eq!(lines, [at("a.tex", 4), at("part.tex", 3)]);
    for stage in ["typesetting", "reading"] {
        assert!(
            err.contains(&format!("flashtex: accessible: {stage}\n")),
            "{err}"
        );
    }
    let (_, lines, err) = of(&[("part.tex", "new/part")]);
    assert_eq!(lines, [at("part.tex", 3)], "{err}");
    let own = format!("\\DocumentMetadata{{lang=fr,tagging=on}}\n{saved}");
    put(&d, &[("a.tex", &own)]);
    let (_, lines, err) = of(&[("part.tex", "new/part")]);
    assert_eq!(lines, [at("part.tex", 3)], "{err}");
    let (f, _) = contents(&d.join("a-accessible.pdf"));
    assert_eq!(
        f.get(f.catalog().unwrap(), "Lang"),
        Some(&Obj::String(b"fr".to_vec()))
    );
    assert_eq!(
        std::fs::read_to_string(d.join("part.tex")).unwrap(),
        "Saved.\n"
    );
}
