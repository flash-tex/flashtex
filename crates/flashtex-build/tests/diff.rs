//! `flashtex diff` end to end, through a built `flashtex-host` and the
//! user's TeX Live (skipped when either is missing, as tests/cli.rs does):
//! two versions typeset, compared on their pages, the NEW PDF annotated.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use flashtex_pdf::reader::{Obj, PdfFile};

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
    let d = std::env::temp_dir().join(format!("flashtex-diff-e2e-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// `flashtex diff ARGS --host HOST`, in `cwd`.
fn diff(host: &Path, cwd: &Path, args: &[&str]) -> Output {
    let mut c = Command::new(bin());
    c.current_dir(cwd)
        .env(
            "FLASHTEX_FORMAT_CACHE_DIR",
            std::env::temp_dir().join("flashtex-build-e2e-formats"),
        )
        .arg("diff")
        .args(args)
        .args(["--host", &host.to_string_lossy()]);
    c.output().unwrap()
}

/// OLD and NEW as old.tex and new.tex in a fresh directory; the diff's
/// exit status, stdout and the annotated PDF's annotations.
fn run(
    name: &str,
    old: &str,
    new: &str,
    extra: &[&str],
) -> Option<(i32, String, Vec<Vec<String>>)> {
    let host = ready()?;
    let d = dir(name);
    std::fs::write(d.join("old.tex"), old).unwrap();
    std::fs::write(d.join("new.tex"), new).unwrap();
    let mut args = vec!["old.tex", "new.tex", "-o", "out.pdf"];
    args.extend_from_slice(extra);
    let out = diff(&host, &d, &args);
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let code = out.status.code().unwrap_or(-1);
    assert!(
        code != 2,
        "trouble: {}\n{stdout}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some((code, stdout, annots(&d.join("out.pdf"))))
}

/// The annotations' subtypes, page by page.
fn annots(pdf: &Path) -> Vec<Vec<String>> {
    let bytes = std::fs::read(pdf).unwrap();
    let f = PdfFile::parse(&bytes).unwrap();
    f.pages()
        .unwrap()
        .into_iter()
        .map(|p| {
            let Some(a) = p
                .get("Annots")
                .map(|a| f.resolve(a))
                .and_then(Obj::as_array)
            else {
                return Vec::new();
            };
            a.iter()
                .filter_map(|r| f.resolve(r).as_dict())
                .filter_map(|d| d.get("Subtype").and_then(Obj::as_name).map(str::to_string))
                .collect()
        })
        .collect()
}

fn doc(body: &str) -> String {
    format!("\\documentclass{{article}}\n\\usepackage{{amsmath}}\n\\begin{{document}}\n{body}\n\\end{{document}}\n")
}

const TEXT: &str = "The quick brown fox jumps over the lazy dog. It was a fine day in the city, and nobody was in the office.";

#[test]
fn the_same_document_is_no_change() {
    let Some((code, out, annots)) = run("same", &doc(TEXT), &doc(TEXT), &[]) else {
        return;
    };
    assert_eq!(code, 0, "{out}");
    assert_eq!(out.trim(), "no changes");
    assert!(annots.iter().all(Vec::is_empty));
}

#[test]
fn one_word_changed() {
    let new = TEXT.replace("fine", "nice");
    let Some((code, out, annots)) = run("word", &doc(TEXT), &doc(&new), &[]) else {
        return;
    };
    assert_eq!(code, 1);
    assert!(out.starts_with("1 change: 1 changed\n"), "{out}");
    assert!(
        out.contains("page 1, new.tex:4: changed: \"fine\" → \"nice\""),
        "{out}"
    );
    assert_eq!(annots[0], ["Highlight"]);
}

/// Text set sideways or upside down is words too, not letters.
#[test]
fn a_changed_word_in_a_turned_label() {
    let page = |label: &str| {
        let body = [90, -90, 180]
            .map(|a| format!("\\rotatebox{{{a}}}{{Total {label} per year}}\n\n"))
            .concat();
        format!("\\documentclass{{article}}\n\\usepackage{{graphicx}}\n\\begin{{document}}\n{TEXT}\n\n{body}\\end{{document}}\n")
    };
    let Some((code, out, annots)) = run("turned", &page("cost"), &page("income"), &[]) else {
        return;
    };
    assert_eq!(code, 1);
    assert_eq!(
        out.trim(),
        format!(
            "3 changes: 3 changed{}",
            [6, 8, 10]
                .map(|l| format!("\npage 1, new.tex:{l}: changed: \"cost\" → \"income\""))
                .concat()
        )
    );
    assert_eq!(annots[0].len(), 3, "{annots:?}");
}

#[test]
fn the_json_lists_each_change_with_its_boxes() {
    let new = TEXT.replace("fine", "nice");
    let Some((code, out, _)) = run("json", &doc(TEXT), &doc(&new), &["--json"]) else {
        return;
    };
    assert_eq!(code, 1);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 1, "{out}");
    let l = lines[0];
    assert!(
        l.starts_with("{\"kind\":\"changed\",\"page\":1,\"boxes\":[{\"page\":1,\"rect\":["),
        "{l}"
    );
    assert!(l.contains("\"old\":\"fine\",\"new\":\"nice\""), "{l}");
}

#[test]
fn a_deletion_is_one_removal() {
    let new = TEXT.replace(
        " It was a fine day in the city, and nobody was in the office.",
        "",
    );
    let Some((code, out, annots)) = run("delete", &doc(TEXT), &doc(&new), &[]) else {
        return;
    };
    assert_eq!(code, 1);
    assert!(out.starts_with("1 change: 1 removed\n"), "{out}");
    assert!(
        out.contains("removed: \"It was a fine day in the city, and nobody was in the office.\""),
        "{out}"
    );
    assert_eq!(annots[0], ["Text"]);
}

/// Seven pages of numbered sections with running heads (`headings`) and
/// page numbers: one sentence inserted on page 1 moves every line after
/// it, and only the sentence is a change.
#[test]
fn an_inserted_sentence_that_reflows_the_pages_is_one_change() {
    let mut body = String::new();
    for s in 1..=12 {
        body.push_str(&format!("\\section{{Part {s}}}\\label{{s{s}}}\n"));
        for p in 0..4 {
            for w in 0..70 {
                body.push_str(&format!("word{} ", (s * 131 + p * 17 + w * 7) % 97));
            }
            body.push_str("\n\n");
        }
        body.push_str(&format!(
            "See Section~\\ref{{s{s}}} on page~\\pageref{{s{s}}}.\n\n"
        ));
    }
    let old = format!("\\documentclass{{article}}\n\\pagestyle{{headings}}\n\\begin{{document}}\n{body}\\end{{document}}\n");
    let new = old.replace(
        "\\section{Part 2}",
        "This sentence is brand new and long enough to move every line after it.\n\n\\section{Part 2}",
    );
    let Some((code, out, _)) = run("reflow", &old, &new, &[]) else {
        return;
    };
    assert_eq!(code, 1);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "{out}");
    assert_eq!(lines[0], "1 change: 1 added");
    assert!(
        lines[1].starts_with("page 1, new.tex:15: added: \"This sentence is brand new"),
        "{out}"
    );
}

#[test]
fn a_change_inside_an_equation() {
    let eq = |op: &str| {
        doc(&format!("Consider\n\\begin{{equation}} f(x) = \\frac{{a {op} b}}{{c^2}} \\end{{equation}}\nwhich is simple."))
    };
    let Some((code, out, _)) = run("equation", &eq("+"), &eq("-"), &[]) else {
        return;
    };
    assert_eq!(code, 1);
    assert!(out.starts_with("1 change: 1 changed\n"), "{out}");
    assert!(out.contains("changed: \"+\" → \"−\""), "{out}");
}

#[test]
fn a_table_cell() {
    let table = |v: &str| {
        doc(&format!("\\begin{{tabular}}{{lrr}}\nName & Count & Total \\\\\nApples & 3 & 12 \\\\\nPears & {v} & 21 \\\\\n\\end{{tabular}}"))
    };
    let Some((code, out, _)) = run("table", &table("7"), &table("9"), &[]) else {
        return;
    };
    assert_eq!(code, 1);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "1 change: 1 changed",
            "page 1, new.tex:7: changed: \"7\" → \"9\""
        ]
    );
}

/// An equation inserted before others: the numbers after it are
/// renumbered (marked apart), not changed.
#[test]
fn renumbered_equations_are_marked_apart() {
    let eqs = |extra: &str| {
        let mut b = String::from(extra);
        for i in 0..3 {
            b.push_str(&format!(
                "Text {i}.\n\\begin{{equation}} x_{i} = y^{i} \\label{{e{i}}} \\end{{equation}}\n"
            ));
        }
        b.push_str("See (\\ref{e0}), (\\ref{e1}) and (\\ref{e2}).\n");
        doc(&b)
    };
    let Some((code, out, _)) = run(
        "renumber",
        &eqs(""),
        &eqs("\\begin{equation} E = mc^2 \\end{equation}\n"),
        &[],
    ) else {
        return;
    };
    assert_eq!(code, 1);
    let first = out.lines().next().unwrap();
    assert!(
        first.starts_with("7 changes: 1 added, 6 renumbered"),
        "{out}"
    );
    assert!(out.contains("renumbered: \"(1)\" → \"(2)\""), "{out}");
}

/// hyperref's links survive: the update appends annotations, the
/// document's own stay.
#[test]
fn hyperref_links_are_kept() {
    let page = |w: &str| {
        format!(
            "\\documentclass{{article}}\n\\usepackage{{hyperref}}\n\\begin{{document}}\n\\section{{Intro}}\\label{{i}}\nSee Section~\\ref{{i}} and \\url{{https://example.org/}}. A {w} word.\n\\end{{document}}\n"
        )
    };
    let Some((code, out, annots)) = run("links", &page("plain"), &page("fancy"), &[]) else {
        return;
    };
    assert_eq!(code, 1, "{out}");
    let a = &annots[0];
    assert_eq!(a.iter().filter(|s| *s == "Link").count(), 2, "{a:?}");
    assert_eq!(a.iter().filter(|s| *s == "Highlight").count(), 1, "{a:?}");
}

#[test]
fn two_columns() {
    let mut body = String::new();
    for p in 0..14 {
        for w in 0..60 {
            body.push_str(&format!("term{} ", (p * 29 + w * 11) % 89));
        }
        body.push_str("\n\n");
    }
    let old = format!("\\documentclass[twocolumn]{{article}}\n\\begin{{document}}\n{body}Closing matrix words.\n\\end{{document}}\n");
    let new = old
        .replacen(
            "term",
            "An inserted remark that reflows the left column into the right one. term",
            1,
        )
        .replace("Closing matrix", "Closing zebra");
    let Some((code, out, _)) = run("twocolumn", &old, &new, &[]) else {
        return;
    };
    assert_eq!(code, 1);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "2 changes: 1 changed, 1 added", "{out}");
    assert!(out.contains("changed: \"matrix\" → \"zebra\""), "{out}");
}

#[test]
fn beamer_slides() {
    let deck = |extra: &str, word: &str| {
        format!(
            "\\documentclass{{beamer}}\n\\usetheme{{Madrid}}\n\\title{{Talk}}\\author{{Someone}}\n\\begin{{document}}\n\\frame{{\\titlepage}}\n\\begin{{frame}}{{First}}\nAlpha beta {word} gamma.\n\\end{{frame}}\n{extra}\\begin{{frame}}{{Last}}\nDelta epsilon.\n\\end{{frame}}\n\\end{{document}}\n"
        )
    };
    let Some((code, out, _)) = run(
        "beamer",
        &deck("", "same"),
        &deck(
            "\\begin{frame}{Inserted}\nNew slide body.\n\\end{frame}\n",
            "EXTRA",
        ),
        &[],
    ) else {
        return;
    };
    assert_eq!(code, 1);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "2 changes: 1 changed, 1 added", "{out}");
    assert!(out.contains("changed: \"same\" → \"EXTRA\""), "{out}");
    assert!(out.contains("added: \"Inserted New slide body.\""), "{out}");
}

/// A 2×2 RGB PNG of one colour (stored, uncompressed deflate).
fn png(rgb: [u8; 3]) -> Vec<u8> {
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xffff_ffffu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xedb8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    // Two rows, each a filter byte (0, none) and two pixels.
    let row = [0, rgb[0], rgb[1], rgb[2], rgb[0], rgb[1], rgb[2]];
    let raw = [row, row].concat();
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    let mut z = vec![0x78, 0x01, 1];
    z.extend((raw.len() as u16).to_le_bytes());
    z.extend((!(raw.len() as u16)).to_le_bytes());
    z.extend(&raw);
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend(2u32.to_be_bytes());
    ihdr.extend(2u32.to_be_bytes());
    ihdr.extend([8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[test]
fn a_changed_image() {
    let Some(host) = ready() else {
        return;
    };
    let d = dir("image");
    std::fs::write(d.join("red.png"), png([220, 30, 30])).unwrap();
    std::fs::write(d.join("blue.png"), png([30, 30, 220])).unwrap();
    let fig = |f: &str| {
        format!("\\documentclass{{article}}\n\\usepackage{{graphicx}}\n\\begin{{document}}\nA figure:\n\n\\includegraphics[width=3cm]{{{f}}}\n\nThe end.\n\\end{{document}}\n")
    };
    std::fs::write(d.join("old.tex"), fig("red.png")).unwrap();
    std::fs::write(d.join("new.tex"), fig("blue.png")).unwrap();
    let out = diff(&host, &d, &["old.tex", "new.tex", "-o", "out.pdf"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        out.status.code(),
        Some(1),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.starts_with("1 change: 1 figure changed\n"),
        "{stdout}"
    );
    assert!(
        stdout.contains("figure changed: red.png → blue.png"),
        "{stdout}"
    );
    assert_eq!(annots(&d.join("out.pdf"))[0], ["Square"]);
}

fn git(d: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .current_dir(d)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .is_ok_and(|o| o.status.success())
}

/// `--git REV`: REV's tree against the working tree, the repository and
/// its index untouched; a bad REV, or one that reads as an option, is
/// trouble (2).
#[test]
fn against_a_git_revision() {
    let Some(host) = ready() else {
        return;
    };
    let d = dir("git");
    if !git(&d, &["init", "-q"]) {
        eprintln!("SKIPPED against_a_git_revision: no git");
        return;
    }
    std::fs::write(d.join("main.tex"), doc(TEXT)).unwrap();
    assert!(git(&d, &["add", "main.tex"]));
    assert!(git(&d, &["commit", "-q", "-m", "one"]));
    std::fs::write(d.join("main.tex"), doc(&TEXT.replace("lazy", "sleepy"))).unwrap();
    let status = |d: &Path| {
        Command::new("git")
            .current_dir(d)
            .args(["status", "--porcelain", "--untracked-files=no"])
            .output()
            .unwrap()
            .stdout
    };
    let before = status(&d);
    let out = diff(&host, &d, &["--git", "HEAD", "main.tex", "-o", "out.pdf"]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        out.status.code(),
        Some(1),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("changed: \"lazy\" → \"sleepy\""),
        "{stdout}"
    );
    assert_eq!(status(&d), before);
    for bad in ["nope", "--output=x.pdf"] {
        let out = diff(&host, &d, &["--git", bad, "main.tex"]);
        assert_eq!(out.status.code(), Some(2), "{bad}");
    }
    let out = diff(&host, &d, &["--git", "HEAD", "other.tex"]);
    assert_eq!(out.status.code(), Some(2));
}

/// `--overlay LIST`: NEW as an editor holds it (main.tex and a chapter
/// replaced, from files elsewhere), compiled from a private copy: the files
/// on disk, and the folder, are untouched; with `--git` the repository is
/// still the project's. `--progress` names each stage on stderr.
#[test]
fn unsaved_text_through_an_overlay() {
    let Some(host) = ready() else {
        return;
    };
    let d = dir("overlay");
    let proj = d.join("my paper");
    std::fs::create_dir_all(proj.join("ch")).unwrap();
    let main = "\\documentclass{article}\n\\begin{document}\n\\input{ch/one}\n\\end{document}\n";
    std::fs::write(proj.join("main.tex"), main).unwrap();
    std::fs::write(proj.join("ch/one.tex"), TEXT).unwrap();
    std::fs::write(d.join("old.tex"), doc(TEXT)).unwrap();
    let buffers = d.join("buffers");
    std::fs::create_dir_all(&buffers).unwrap();
    std::fs::write(buffers.join("1"), TEXT.replace("lazy", "sleepy")).unwrap();
    let mut list = b"ch/one.tex\0".to_vec();
    list.extend_from_slice(buffers.join("1").to_string_lossy().as_bytes());
    list.push(0);
    std::fs::write(d.join("list"), &list).unwrap();
    let listing = |p: &Path| -> Vec<String> {
        let mut v: Vec<String> = walk(p)
            .into_iter()
            .map(|f| f.display().to_string())
            .collect();
        v.sort();
        v
    };
    let before = listing(&proj);
    let out = diff(
        &host,
        &d,
        &[
            "old.tex",
            "my paper/main.tex",
            "--overlay",
            "list",
            "-o",
            "out.pdf",
            "--progress",
            "--json",
        ],
    );
    let (stdout, stderr) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    assert_eq!(out.status.code(), Some(1), "{stdout}{stderr}");
    assert!(
        stdout.contains("\"old\":\"lazy\",\"new\":\"sleepy\""),
        "{stdout}"
    );
    for stage in [
        "preparing",
        "typesetting",
        "typeset OLD",
        "typeset NEW",
        "comparing",
        "marking",
    ] {
        assert!(
            stderr.contains(&format!("flashtex: diff: {stage}\n")),
            "{stage}: {stderr}"
        );
    }
    assert_eq!(listing(&proj), before, "nothing written in the project");
    assert_eq!(
        std::fs::read_to_string(proj.join("ch/one.tex")).unwrap(),
        TEXT
    );
    assert!(d.join("out.pdf").is_file());
    // Without the overlay the two are the same text.
    let out = diff(
        &host,
        &d,
        &["old.tex", "my paper/main.tex", "-o", "out.pdf"],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // The other way round: the project against its own earlier text.
    let out = diff(
        &host,
        &d,
        &[
            "my paper/main.tex",
            "my paper/main.tex",
            "--old-overlay",
            "list",
            "-o",
            "out.pdf",
            "--json",
        ],
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        out.status.code(),
        Some(1),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("\"old\":\"sleepy\",\"new\":\"lazy\""),
        "{stdout}"
    );
    assert_eq!(listing(&proj), before, "nothing written in the project");
    // A list naming a path outside the project is trouble.
    std::fs::write(d.join("bad"), b"../old.tex\0/x\0").unwrap();
    let out = diff(
        &host,
        &d,
        &["old.tex", "my paper/main.tex", "--overlay", "bad"],
    );
    assert_eq!(out.status.code(), Some(2));
    // With --git: REV from the project's repository, NEW from the overlay.
    if !git(&proj, &["init", "-q"]) {
        eprintln!("SKIPPED the --git part: no git");
        return;
    }
    assert!(git(&proj, &["add", "main.tex", "ch/one.tex"]));
    assert!(git(&proj, &["commit", "-q", "-m", "one"]));
    let out = diff(
        &host,
        &d,
        &[
            "--git",
            "HEAD",
            "--overlay",
            "list",
            "-o",
            "out.pdf",
            "my paper/main.tex",
        ],
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        out.status.code(),
        Some(1),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("changed: \"lazy\" → \"sleepy\""),
        "{stdout}"
    );
    assert_eq!(
        std::fs::read_to_string(proj.join("ch/one.tex")).unwrap(),
        TEXT
    );
}

/// Every file under `p` (links not followed).
fn walk(p: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(p).unwrap().flatten() {
        let path = e.path();
        if e.file_type().unwrap().is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

// ---------------------------------------------------------------- Unicode

/// The Unicode host (`$FLASHTEX_HOST_UNICODE`, else the release build's)
/// when it and `xelatex` are both there; else the test says it skipped.
fn unicode_ready() -> Option<PathBuf> {
    use std::io::Write;
    let host = match std::env::var("FLASHTEX_HOST_UNICODE") {
        Ok(p) => Some(PathBuf::from(p)),
        Err(_) => bin().parent().and_then(Path::parent).map(|t| {
            t.join("release").join(format!(
                "flashtex-host-unicode{}",
                std::env::consts::EXE_SUFFIX
            ))
        }),
    }
    .filter(|p| p.is_file());
    let mut dirs: Vec<PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    dirs.push("/Library/TeX/texbin".into());
    let xelatex = dirs.into_iter().any(|d| d.join("xelatex").is_file());
    match host {
        Some(h) if xelatex => Some(h),
        _ => {
            if std::env::var_os("FLASHTEX_REQUIRE_TEXLIVE").is_some_and(|v| v == "1") {
                panic!("no flashtex-host-unicode or no xelatex, and FLASHTEX_REQUIRE_TEXLIVE=1 says this run must have both");
            }
            let _ = writeln!(
                std::io::stderr(),
                "SKIPPED {}: no flashtex-host-unicode or no xelatex (build it: cargo build --release -p flashtex-xetex --bin flashtex-host-unicode)",
                std::thread::current().name().unwrap_or("?")
            );
            None
        }
    }
}

/// Whether TeX Live has `file` (a font the test needs); a test without
/// it says it skipped.
fn has_font(file: &str) -> bool {
    use std::io::Write;
    let found = Command::new("kpsewhich")
        .arg(file)
        .output()
        .is_ok_and(|o| o.status.success() && !o.stdout.is_empty());
    if !found {
        let _ = writeln!(
            std::io::stderr(),
            "SKIPPED {}: TeX Live has no {file}",
            std::thread::current().name().unwrap_or("?")
        );
    }
    found
}

/// As [`run`], in Unicode mode.
fn run_unicode(name: &str, old: &str, new: &str) -> Option<(i32, String, Vec<Vec<String>>)> {
    let host = unicode_ready()?;
    let d = dir(name);
    std::fs::write(d.join("old.tex"), old).unwrap();
    std::fs::write(d.join("new.tex"), new).unwrap();
    let out = diff(
        &host,
        &d,
        &["old.tex", "new.tex", "-o", "out.pdf", "--mode", "unicode"],
    );
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let code = out.status.code().unwrap_or(-1);
    assert!(
        code != 2,
        "trouble: {}\n{stdout}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some((code, stdout, annots(&d.join("out.pdf"))))
}

fn unicode_doc(text: &str, eq: &str) -> String {
    format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\setmainfont{{texgyrepagella-regular.otf}}\n\\begin{{document}}\n\\section{{Überschrift}}\n{text}\n\\[ \\int_0^1 f(x)\\,dx = {eq} \\]\n\\end{{document}}\n"
    )
}

const UTEXT: &str = "The efficient office staff found a naïve café — “quoted” Ελληνικά words. AVATAR Type.\nA second sentence stays. This sentence goes away.";

/// OpenType text (glyph ids, ToUnicode, ligatures, Greek, accents) and
/// legacy TFM math in one Unicode document.
#[test]
fn unicode_mode_words_and_math() {
    if !has_font("texgyrepagella-regular.otf") {
        return;
    }
    let old = unicode_doc(UTEXT, "5");
    let Some((code, out, annots)) = run_unicode("unicode-same", &old, &old) else {
        return;
    };
    assert_eq!((code, out.trim()), (0, "no changes"));
    assert!(annots.iter().all(Vec::is_empty));
    let new = unicode_doc(
        &UTEXT
            .replace("café", "bistro")
            .replace(" This sentence goes away.", ""),
        "7",
    );
    let Some((code, out, annots)) = run_unicode("unicode-edit", &old, &new) else {
        return;
    };
    assert_eq!(code, 1);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "3 changes: 2 changed, 1 removed",
            "page 1, new.tex:6: changed: \"café\" → \"bistro\"",
            "page 1, new.tex:7: removed: \"This sentence goes away.\"",
            "page 1, new.tex:8: changed: \"5\" → \"7\"",
        ]
    );
    assert_eq!(annots[0], ["Highlight", "Text", "Highlight"]);
}

/// unicode-math: a change inside a display is the symbols that changed.
#[test]
fn unicode_math() {
    if !has_font("latinmodern-math.otf") {
        return;
    }
    let doc = |op: &str| {
        format!("\\documentclass{{article}}\n\\usepackage{{unicode-math}}\n\\begin{{document}}\nEuler: \\[ e^{{i\\pi}} + 1 = 0, \\quad \\sum_{{k=1}}^{{n}} k = \\frac{{n(n{op}1)}}{{2}}, \\quad α ≤ β. \\]\nText after.\n\\end{{document}}\n")
    };
    let Some((code, out, _)) = run_unicode("unicode-math", &doc("+"), &doc("-")) else {
        return;
    };
    assert_eq!(code, 1);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "1 change: 1 changed",
            "page 1, new.tex:4: changed: \"+\" → \"−\""
        ]
    );
}

/// A right-to-left paragraph (XeTeX's `\beginR`, so no bidi package is
/// needed) in DejaVu Sans, with `word` in it.
fn rtl_doc(script: &str, text: &str) -> String {
    format!(
        "\\documentclass{{article}}\n\\usepackage{{fontspec}}\n\\newfontfamily\\rtlfont{{DejaVuSans.ttf}}[Script={script}]\n\\TeXXeTstate=1\n\\begin{{document}}\nA sentence:\n\n{{\\rtlfont\\beginR {text}\\endR}}\n\nThe end.\n\\end{{document}}\n"
    )
}

/// Right to left: the changed word, in reading order (glyphs are painted
/// left to right).
#[test]
fn unicode_right_to_left() {
    if !has_font("DejaVuSans.ttf") {
        return;
    }
    let he = "בראשית ברא אלהים את השמים ואת הארץ והארץ היתה תהו ובהו.";
    let Some((code, out, _)) = run_unicode(
        "unicode-hebrew",
        &rtl_doc("Hebrew", he),
        &rtl_doc("Hebrew", &he.replace("השמים", "הים")),
    ) else {
        return;
    };
    assert_eq!(code, 1);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "1 change: 1 changed",
            "page 1, new.tex:8: changed: \"השמים\" → \"הים\""
        ]
    );
    // Arabic: joined letters, whose PDF text may be their contextual
    // forms, read as the letters.
    let ar = "اللغة العربية هي أكثر اللغات السامية تحدثاً، وإحدى أكثر اللغات انتشاراً في العالم.";
    let Some((code, out, _)) = run_unicode(
        "unicode-arabic",
        &rtl_doc("Arabic", ar),
        &rtl_doc("Arabic", &ar.replace("السامية", "الحديثة")),
    ) else {
        return;
    };
    assert_eq!(code, 1);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "1 change: 1 changed",
            "page 1, new.tex:8: changed: \"السامية\" → \"الحديثة\""
        ]
    );
}

/// Chinese and Japanese have no spaces: each ideograph is a word, so a
/// changed character is that character, not its line.
#[test]
fn unicode_cjk_one_character() {
    let font = Path::new("/usr/share/fonts/opentype/ipafont-gothic/ipag.ttf");
    if !font.is_file() {
        eprintln!(
            "SKIPPED unicode_cjk_one_character: no IPAGothic ({})",
            font.display()
        );
        return;
    }
    let doc = |t: &str| {
        format!(
            "\\documentclass{{article}}\n\\usepackage{{xeCJK}}\n\\setCJKmainfont{{ipag.ttf}}[Path={}/]\n\\begin{{document}}\n{t}\n\\end{{document}}\n",
            font.parent().unwrap().display()
        )
    };
    let t = "吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。何でも薄暗いじめじめした所でニャーニャー泣いていた事だけは記憶している。";
    let Some((code, out, _)) =
        run_unicode("unicode-cjk", &doc(t), &doc(&t.replace("薄暗い", "明るい")))
    else {
        return;
    };
    assert_eq!(code, 1);
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "1 change: 1 changed",
            "page 1, new.tex:5: changed: \"薄暗\" → \"明る\""
        ]
    );
}
