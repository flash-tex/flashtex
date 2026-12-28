//! Macro arguments, the bodies of definitions, `\csname` names and the text a
//! false conditional skips are read a run of tokens at a time
//! (`changes/throughput.ch` [4], [12] to [14], `src/argcopy.rs`). What they
//! give, the errors in them, the box contents and the words of memory used at the end
//! are compared with TeX Live's pdfTeX, the live oracle; skips where there is
//! no TeX Live.
#![cfg(feature = "kpathsea")]

mod common;

use flashtex_engine::resolver::find_texlive_bin;
use std::path::Path;
use std::process::{Command, Stdio};

const DOC: &str = r"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6 \catcode`\&=4 \catcode`\~=13
\tracingmacros=1 \tracingstats=1 \tracingcommands=1 \showboxbreadth=1000 \showboxdepth=1000
\def\id#1{#1}\long\def\long#1{#1}\def\two#1#2{(#2)[#1]}\def~{tilde}
\def\empty{}\def\hold#1{\toks0{#1}\showthe\toks0 }
% whole groups inside a token list: empty, nested, control sequences
\def\w{\hold{}\hold{a}\hold{{}}\hold{a{b}{{c}~d}\relax\empty e}\two{x{y}}{{z}w}}\w
% a run stopped by a parameter, and by the end of its token list
\def\f#1{\hold{x#1y{#1}z}}\f{12}\f{}\f{{3}4}
\def\t{a{b}c}\expandafter\hold\expandafter{\t d}\hold{\t}
\toks2{p{q}r}\edef\x{\id{s\the\toks2 {t}}}\show\x
% an alignment: tab marks inside and outside braces
\def\a{\id{u&v}}\setbox1\vbox{\halign{(#)&[#]\cr\id{1&2}\cr\id{{}3}&\a\cr}}\showbox1
% `\par' ends one argument and not the other
\def\p{\id{a{b\par c}}}\p \def\q{\long{a{b\par c}}}\q
% a macro made outer after it was stored
\def\o{O}\def\r{\id{a\o b}}\r \outer\def\o{O}\r
% many sizes in turn, so that the free list is in many pieces
\def\grow#1{\edef\s{\s#1}}\def\s{}\count1=0
\def\loop{\advance\count1 by 1 \grow{k{\relax l}\empty}\expandafter\two\expandafter{\s}{\s}%
  \setbox2\hbox{\expandafter\id\expandafter{\s\s}}\ifnum\count1<60 \expandafter\loop\fi}
\loop \showthe\count1 \hold{\s}\expandafter\hold\expandafter{\s}
% text skipped in a token list: nested conditionals, \or, braces, \undefined
\def\k#1#2{\iffalse a{b\ifnum1=2 \else x\ifcase0 \or y\fi\undefined\fi c}\else(#1)\fi
  \iftrue(#2)\else d{\ifx\par\undefined\else e\fi}#1\fi \ifcase2 a\ifodd1 \or\else\fi\or{b}\or[c]\or d\else e\fi}
\toks0{\k{1}{2}}\edef\x{\the\toks0 }\show\x \edef\x{\k{\ifodd1 3\fi}{4}}\show\x
% a macro made outer after it was stored in skipped text and in a body
\def\v{V}\def\j{\iffalse a\v b\fi}\def\i{\def\z##1{r}\def\z{s##1}\def\z{t\v u}}\j\i
\outer\def\v{V}\j
\i
\setbox1\vbox{\halign{(#)&[#]\cr\iffalse a&b\cr{c&d}\fi e&\k fg\cr}}\showbox1
\def\n{\iffalse{\else}\fi}\def\m{\setbox1\hbox{\iffalse}\fi x}}\m\showbox1
% bodies: parameters, braces, tab marks, expansion that stops and goes on
\def\y{\def\z##1##2{a{##1\relax}b####c&{{##2}}\par}\show\z}\y \edef\z{\y}
\def\y{\edef\z##1{u\relax{v\empty\id{w}}##1\noexpand\id\the\toks2 &\string\id}\show\z}\y
\def\y{\message{m{n\empty}\id{o}}\uppercase{\def\z{p{q}\relax}}\show\z}\y
% names: from characters, macros, with a brace or a \relax in them
\def\c#1{\expandafter\show\csname#1\endcsname}
\c{}\c{a}\c{id}\c{i\empty d}\c{long\id{er} name \number\count1~}\c{a&b}\c{x{y}z}\c{x\relax y}
\def\c#1{\ifcsname#1\endcsname\message{yes}\else\message{no}\fi}
\c{}\c{id}\c{i\empty d}\c{never seen}\c{a&b}\c{x\relax y}
\end
";

#[test]
fn tokens_read_in_runs_are_pdftexs() {
    let Some(texbin) = find_texlive_bin() else {
        common::no_texlive();
        return;
    };
    let base = common::fresh_dir("flashtex-arg-run");
    let mut logs = vec![];
    for (sub, bin) in [
        ("ours", env!("CARGO_BIN_EXE_flashtex-initex").into()),
        ("tex", texbin.join("pdftex")),
    ] {
        let d = base.join(sub);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("t.tex"), DOC).unwrap();
        let pool = Path::new(env!("CARGO_MANIFEST_DIR")).join("pdftex.pool");
        let run = Command::new(&bin)
            .args(["-ini", "-etex", "-interaction=nonstopmode", "t.tex"])
            .current_dir(&d)
            .env("SOURCE_DATE_EPOCH", "0")
            .env("FORCE_SOURCE_DATE", "1")
            .env("FLASHTEX_POOL", pool)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let log = std::fs::read_to_string(d.join("t.log")).unwrap();
        // (after the banner, whose date is the machine's)
        let log = log.split_once('\n').unwrap().1.to_string();
        logs.push((run.status.code(), log));
    }
    let (ours, tex) = (&logs[0], &logs[1]);
    for want in [
        "Paragraph ended before \\id was complete",
        "Forbidden control sequence found while scanning use of \\id",
        "words of memory out of",
        "\\s ->k{\\relax l}k{\\relax l}",
        "Forbidden control sequence found while scanning definition of \\z",
        "Incomplete \\iffalse; all text was ignored",
        "Missing \\endcsname inserted",
        "\\longer name 60tilde=\\relax",
    ] {
        assert!(tex.1.contains(want), "pdftex's log lacks {want:?}");
    }
    assert_eq!(ours, tex);
    let _ = std::fs::remove_dir_all(&base);
}
