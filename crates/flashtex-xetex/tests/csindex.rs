//! `changes/throughput.ch` [9]: `id_lookup`'s index (`src/csindex.rs`)
//! answers what the chain walk answers, for the names where XeTeX's Unicode
//! buffer and UTF-16 pool differ from the pdfTeX engine's: characters above
//! U+FFFF (two pool units each), single characters above U+FFFF (looked up
//! in the hash, not at `single_base`), lone surrogates whose UTF-16 is
//! another name's, an empty `\csname` after a character above U+FFFF, and
//! active and odd characters. The expected lines are TeX Live 2026's
//! (`xetex -ini -etex t.tex`). The run is made with `FLASHTEX_CSX=verify`,
//! which also walks the chain for every answer the index gives and panics on
//! a difference, and with the index off; both must print TeX Live's lines.

use std::path::PathBuf;
use std::process::Command;

const TEX: &str = r#"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6 \catcode`\^=7
\catcode`\^^^^^^01d49c=11 \catcode`\^^^^4e2d=11 \catcode`\^^^^00e9=11
\def\show#1{\immediate\write16{[\meaning#1]}}
% plain BMP names, looked up again and again (the index's hits)
\def\abc{1}\def\abcd{2}\def\caf^^^^00e9{3}\def\^^^^4e2d^^^^6587{4}
\show\abc\show\abcd\show\caf^^^^00e9\show\^^^^4e2d^^^^6587
\let\abc\abcd \show\abc
% names with a character above U+FFFF, multi- and single-character
\def\x^^^^^^01d49c{5}\def\^^^^^^01d49c{6}\def\^^^^^^01d49cy{7}
\show\x^^^^^^01d49c \show\^^^^^^01d49c \show\^^^^^^01d49cy
\expandafter\show\csname ^^^^^^01d49c\endcsname
\expandafter\show\csname x^^^^^^01d49c\endcsname
\expandafter\show\csname ^^^^^^10fffd\endcsname
% a name of one BMP character via csname: single_base, not the hash
\expandafter\def\csname ^^^^4e2d\endcsname{8}\show\^^^^4e2d
% lone surrogates, and the code point they spell in UTF-16
\expandafter\def\csname ^^^^d835^^^^dc9c\endcsname{9}
\expandafter\show\csname ^^^^d835^^^^dc9c\endcsname
\expandafter\show\csname ^^^^^^01d49c\endcsname
\expandafter\def\csname a^^^^d835^^^^dc9cb\endcsname{10}
\expandafter\show\csname a^^^^^^01d49cb\endcsname
\expandafter\show\csname a^^^^d835^^^^dc9cb\endcsname
\expandafter\show\csname ^^^^d800\endcsname
% empty csname, after a buffer entry above U+FFFF
\expandafter\show\csname\endcsname
\expandafter\let\expandafter\z\csname ^^^^^^01d49c\endcsname \expandafter\let\expandafter\z\csname\endcsname \show\z
\expandafter\def\csname\endcsname{15}\expandafter\let\expandafter\z\csname ^^^^^^01d49c\endcsname \expandafter\let\expandafter\z\csname\endcsname \show\z
% active characters, odd characters in names
\catcode`\~=13 \def~{11}\show~
\expandafter\def\csname a b\string\c\endcsname{12}\expandafter\show\csname a b\string\c\endcsname
\expandafter\show\csname ^^^^ffff^^^^fffe\endcsname
\expandafter\def\csname ^^^^e000^^^^f8ff\endcsname{13}\expandafter\show\csname ^^^^e000^^^^f8ff\endcsname
\expandafter\show\csname ^^^^d7ff^^^^e000\endcsname
% undefined after no_new: \ifcsname, and string of names
\ifcsname zzz^^^^^^01d49c\endcsname \immediate\write16{yes}\else\immediate\write16{no}\fi
\expandafter\def\csname zzz^^^^^^01d49c\endcsname{14}
\ifcsname zzz^^^^^^01d49c\endcsname \immediate\write16{yes}\else\immediate\write16{no}\fi
\ifcsname abcd\endcsname \immediate\write16{yes}\else\immediate\write16{no}\fi
\ifcsname abcdx\endcsname \immediate\write16{yes}\else\immediate\write16{no}\fi
\immediate\write16{\expandafter\string\csname a^^^^^^01d49cb\endcsname}
\immediate\write16{\expandafter\string\csname ^^^^^^01d49c\endcsname}
% many names, each looked up twice
\count255=0
\def\loop{\advance\count255 by 1 \expandafter\edef\csname n\number\count255\endcsname{\number\count255}%
 \ifnum\count255<3000 \expandafter\loop\fi}\loop
\count255=0 \count254=0
\def\loop{\advance\count255 by 1 \advance\count254 by \csname n\number\count255\endcsname\relax
 \ifnum\count255<3000 \expandafter\loop\fi}\loop
\immediate\write16{sum=\number\count254}
\end
"#;

/// What TeX Live 2026's `xetex -ini -etex t.tex` writes between `(t.tex`
/// and the end of the run.
const TEX_LIVE: &str = "[macro:->1]
[macro:->2]
[macro:->3]
[macro:文->4]
[macro:->2]
[macro:->5]
[macro:->6]
[macro:->7]
[macro:->6]
[macro:->5]
[\\relax]
[macro:->8]
[macro:->9]
[macro:->6]
[\\relax]
[macro:->10]
[\\relax]
[\\relax]
[\\relax]
[\\relax]
[macro:->11]
[macro:->12]
[\\relax]
[macro:->13]
[\\relax]
no
yes
yes
no
\\a𝒜b
\\𝒜
sum=4501500";

fn run(csx: &str) -> (Option<i32>, String) {
    let d: PathBuf = std::env::temp_dir().join(format!(
        "flashtex-xetex-csindex-{csx}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("t.tex"), TEX).unwrap();
    let o = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&d)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FLASHTEX_RESOLVER", "cwd")
        .env("FLASHTEX_CSX", csx)
        .env_remove("FLASHTEX_CONFINE_READS")
        .args([
            "-ini",
            "-etex",
            "-no-pdf",
            "-interaction=nonstopmode",
            "t.tex",
        ])
        .output()
        .expect("run flashtex-xetex");
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&d);
    (o.status.code(), out)
}

/// The lines the run wrote between `(t.tex` and the end.
fn lines(out: &str) -> String {
    let start = out.find("(t.tex").expect("the run read t.tex") + "(t.tex".len();
    out[start..]
        .lines()
        .map(str::trim)
        .take_while(|l| !l.starts_with("[0] )") && !l.starts_with(')'))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_index_answers_what_the_walk_and_tex_live_answer() {
    for csx in ["verify", "off"] {
        let (code, out) = run(csx);
        assert_eq!(code, Some(0), "FLASHTEX_CSX={csx}\n{out}");
        assert_eq!(lines(&out), TEX_LIVE, "FLASHTEX_CSX={csx}\n{out}");
    }
}
