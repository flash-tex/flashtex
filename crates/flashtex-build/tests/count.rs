//! `flashtex count`: a paper of several files, its limits, and `--json`.
//! No TeX and no host is needed.

use flashtex_display_list::json::Json;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn paper(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("flashtex-count-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let write = |f: &str, t: &str| {
        let p = d.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, t).unwrap();
    };
    write(
        "main.tex",
        "\\documentclass{article}
\\input{macros}
\\begin{document}
\\begin{abstract}
We count words.
\\end{abstract}
\\section{First}
One two three.
\\subsection{Inside}
Four $x$ five.\\footnote{A note.}
\\input{parts/two}
\\input{figure.tikz}
\\appendix
\\section{Proofs}
\\import{more/}{a}
\\begin{tabular}{ll}A & B\\end{tabular}
\\begin{code}
not these words
\\end{code}
\\input{gone}
\\end{document}
",
    );
    write(
        "macros.tex",
        "These are no words \\lstnewenvironment{code}{}{}",
    );
    write(
        "parts/two.tex",
        "\\section{Second}\nSix. \\begin{figure}[ht]\\caption{Seven eight}\\end{figure}\n",
    );
    write("figure.tikz", "\\draw (0,0) -- node {no} (1,1);");
    // (from the folder it is in)
    write("more/a.tex", "Nine \\input{b}");
    write("more/b.tex", "ten.");
    Dir(d)
}

fn count(d: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_flashtex"))
        .arg("count")
        .args(args)
        .current_dir(d)
        .output()
        .unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap().replace("\r\n", "\n");
    (o.status.code(), text(o.stdout), text(o.stderr))
}

#[test]
fn a_paper_is_counted_by_section() {
    let d = paper("table");
    let (code, out, err) = count(&d.0, &[]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        out,
        "21  words
11    in the text
 2    in tables
 4    in headings
 2    in captions
 2    in footnotes
 3  in the abstract (of these)
 5  in the appendix (of these)
 1  formula

 9  First
 5    Inside
 4  Second
 5  Proofs
"
    );
    assert_eq!(
        err,
        "flashtex: main.tex:20: gone is not counted: it cannot be read\n"
    );
}

#[test]
fn a_limit_is_kept() {
    let d = paper("limit");
    let (code, out, _) = count(&d.0, &["--limit", "21"]);
    assert_eq!(code, Some(0));
    assert!(out.ends_with("\n0 left of 21.\n"), "{out}");
    let (code, out, _) = count(&d.0, &["main.tex", "--limit", "17"]);
    assert_eq!(code, Some(1));
    assert!(out.ends_with("\n4 more than 17.\n"), "{out}");
    let all = "tables,headings,captions,footnotes,abstract,appendix";
    let (code, out, _) = count(&d.0, &["--without", all, "--limit", "6", "-q"]);
    assert_eq!((code, out.as_str()), (Some(0), "6\n"));
    let (code, _, err) = count(&d.0, &["--without", "titles"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("usage: flashtex count"), "{err}");
    let (code, _, err) = count(&d.0, &["no.tex"]);
    assert_eq!(code, Some(2), "{err}");
}

#[test]
fn json_says_it_all() {
    let d = paper("json");
    let (code, out, _) = count(&d.0, &["--json"]);
    assert_eq!(code, Some(0));
    let j = Json::parse(&out).unwrap();
    for (k, n) in [
        ("words", 21),
        ("text", 11),
        ("tables", 2),
        ("headings", 4),
        ("captions", 2),
        ("footnotes", 2),
        ("formulas", 1),
        ("displayed", 0),
        ("abstract", 3),
        ("appendix", 5),
    ] {
        assert_eq!(j.int_field(k), Some(n), "{k}");
    }
    let sections = j.get("sections").and_then(Json::as_array).unwrap();
    let second = &sections[2];
    assert_eq!(second.str_field("title"), Some("Second"));
    assert_eq!(second.str_field("file"), Some("parts/two.tex"));
    assert_eq!(second.int_field("line"), Some(1));
    assert_eq!(second.int_field("words"), Some(4));
    let files = j.get("files").and_then(Json::as_array).unwrap();
    let files: Vec<_> = files.iter().filter_map(Json::as_str).collect();
    assert_eq!(
        files,
        [
            "main.tex",
            "parts/two.tex",
            "figure.tikz",
            "more/a.tex",
            "more/b.tex"
        ]
    );
}
