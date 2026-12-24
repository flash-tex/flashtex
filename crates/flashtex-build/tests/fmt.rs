//! `flashtex fmt`: files in place, `--check`, standard input; and that the
//! PDF stays the same (with TeX Live).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("flashtex-fmt-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("ch")).unwrap();
    Dir(d)
}

fn fmt(d: &Path, args: &[&str], input: &str) -> (Option<i32>, String, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_flashtex"))
        .arg("fmt")
        .args(args)
        .current_dir(d)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // (refused arguments: it is gone before it reads)
    let _ = c.stdin.take().unwrap().write_all(input.as_bytes());
    let o = c.wait_with_output().unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap().replace('\\', "/");
    (o.status.code(), text(o.stdout), text(o.stderr))
}

const MAIN: &str = "\\documentclass{article}
\\usepackage{listings}
\\lstnewenvironment{code}{\\lstset{basicstyle=\\ttfamily}}{}
\\begin{document}
\\begin{itemize}
\\item One,
continued.


\\begin{verbatim}
  as it   stands

\\end{verbatim}
\\item Two. \\textbf{Bold
text.}
\\end{itemize}
\\input{ch/one}
\\end{document}
";
const ONE: &str = "\\begin{quote}
A chapter.   \n   \\begin{code}
 if x:
     y
\\end{code}
\\end{quote}";

#[test]
fn files_are_written_in_place() {
    let d = dir("place");
    let read = |f: &str| std::fs::read_to_string(d.0.join(f)).unwrap();
    std::fs::write(d.0.join("main.tex"), MAIN).unwrap();
    std::fs::write(d.0.join("ch/one.tex"), ONE).unwrap();
    std::fs::write(d.0.join("refs.bib"), "@book{a,\n  title={A} }\n").unwrap();

    let (code, out, err) = fmt(&d.0, &["--check"], "");
    assert_eq!((code, &*out), (Some(1), "ch/one.tex\nmain.tex\n"), "{err}");
    assert_eq!(
        (read("main.tex"), read("ch/one.tex")),
        (MAIN.into(), ONE.into())
    );

    let (code, out, err) = fmt(&d.0, &[], "");
    assert_eq!((code, &*out), (Some(0), "ch/one.tex\nmain.tex\n"), "{err}");
    // (`code` is made in the file above)
    assert_eq!(
        read("ch/one.tex"),
        "\\begin{quote}\n  A chapter.\n  \\begin{code}\n if x:\n     y\n\\end{code}\n\\end{quote}\n"
    );
    assert!(read("main.tex").contains(
        "\n  \\item One,\n    continued.\n\n  \\begin{verbatim}\n  as it   stands\n\n\\end{verbatim}\n  \\item"
    ));
    let mut names: Vec<_> = (std::fs::read_dir(&d.0).unwrap().flatten())
        .map(|f| f.file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["ch", "main.tex", "refs.bib"]);

    let (code, out, err) = fmt(&d.0, &["--check", "main.tex", "ch"], "");
    assert_eq!((code, &*out), (Some(0), ""));
    assert!(err.contains("0 files to format, 2 already right"), "{err}");

    std::fs::write(d.0.join("refs.txt"), "x").unwrap();
    let (code, _, err) = fmt(&d.0, &["refs.txt"], "");
    assert_eq!(code, Some(2));
    assert!(err.contains("refs.txt: not a LaTeX or .bib file"), "{err}");
}

#[test]
fn a_database_is_laid_out_when_it_is_named() {
    let d = dir("bib");
    let refs = d.0.join("refs.bib");
    let src = "@book{a, title={The  {T}},year=1984 }\n\n@misc{b,\n title={x}\n year=1}\n";
    std::fs::write(&refs, src).unwrap();
    let (code, out, _) = fmt(&d.0, &["--check", "refs.bib"], "");
    assert_eq!((code, &*out), (Some(1), "refs.bib\n"));
    assert_eq!(std::fs::read_to_string(&refs).unwrap(), src);
    let (code, out, _) = fmt(&d.0, &["--indent", "4", "refs.bib"], "");
    assert_eq!((code, &*out), (Some(0), "refs.bib\n"));
    // (the second lacks a comma, so it is left alone)
    let want =
        "@book{a,\n    title = {The  {T}},\n    year = 1984\n}\n\n@misc{b,\n title={x}\n year=1}\n";
    assert_eq!(std::fs::read_to_string(&refs).unwrap(), want);
}

#[test]
fn standard_input_goes_to_standard_output() {
    let d = dir("filter");
    let src = "\\begin{a}\nb  \n\\end{a}";
    let (code, out, _) = fmt(&d.0, &["--indent", "4", "-"], src);
    assert_eq!((code, &*out), (Some(0), "/begin{a}\n    b\n/end{a}\n"));
    let (code, out, _) = fmt(&d.0, &["--check", "-"], src);
    assert_eq!((code, &*out), (Some(1), ""));
    // one that must be left alone comes out as it is
    let (code, out, _) = fmt(&d.0, &["-"], "{\\obeyspaces a  \n}");
    assert_eq!((code, &*out), (Some(0), "{/obeyspaces a  \n}"));
}

#[cfg(unix)]
#[test]
fn a_link_stays_one_and_a_file_keeps_its_rights() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let d = dir("link");
    let real = d.0.join("ch/real.tex");
    std::fs::write(&real, "a  \n").unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();
    symlink("ch/real.tex", d.0.join("main.tex")).unwrap();
    assert_eq!(fmt(&d.0, &["main.tex"], "").0, Some(0));
    assert_eq!(std::fs::read_to_string(&real).unwrap(), "a\n");
    assert!(d.0.join("main.tex").is_symlink());
    let mode = std::fs::metadata(&real).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);
}

#[test]
fn the_pdf_stays_the_same() {
    let must = std::env::var("FLASHTEX_REQUIRE_TEXLIVE").is_ok_and(|v| v == "1");
    if !Command::new("pdflatex")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        assert!(!must, "no pdflatex, and FLASHTEX_REQUIRE_TEXLIVE=1");
        eprintln!("SKIPPED: no pdflatex");
        return;
    }
    let d = dir("same");
    std::fs::write(d.0.join("main.tex"), MAIN).unwrap();
    std::fs::write(d.0.join("ch/one.tex"), ONE).unwrap();
    let typeset = || {
        let o = Command::new("pdflatex")
            .args(["-interaction=batchmode", "main.tex"])
            .current_dir(&d.0)
            .env("SOURCE_DATE_EPOCH", "1700000000")
            .env("FORCE_SOURCE_DATE", "1")
            .output()
            .unwrap();
        assert!(o.status.success());
        std::fs::read(d.0.join("main.pdf")).unwrap()
    };
    let before = typeset();
    let (code, out, _) = fmt(&d.0, &["--indent", "3"], "");
    assert_eq!((code, &*out), (Some(0), "ch/one.tex\nmain.tex\n"));
    assert!(before == typeset());
}
