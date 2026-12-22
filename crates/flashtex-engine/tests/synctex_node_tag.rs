//! The SyncTeX tag `get_node` writes into a node is synctex.c's, against
//! TeX Live's own `pdftex`.
//!
//! Without a `-synctex` option, synctex.c numbers the files `start_input`
//! opens only until SyncTeX is off, which it is from the first page shipped
//! out with `\synctex=0`: a file opened after that keeps the tag of the
//! level that opens it (changes/synctex.ch, `synctex_node_tag`). The engine
//! numbered every file, so the nodes made in such a file held another tag
//! than pdfTeX's. That shows: a `\pdfdest` made where a freed box ended has
//! the box's tag in its unset depth word, which `set_rect_dimens` reads
//! under a `\pdfsetmatrix`, and the destination's `/XYZ` top differed from
//! pdfTeX's (`127.268` for `127.253` here; found as a destination kept in
//! a box register, review of #2617). Each case opens 1000 empty files
//! first, so that the two tags are far apart, then `sub.tex`, where an
//! `\hbox{\pdfsave}` is made and freed and the destination made in its
//! words. With the option (#2617), `-synctex=0` gives no file a tag. Skips where there is no TeX Live.
#![cfg(feature = "kpathsea")]

mod common;

use flashtex_engine::resolver::find_texlive_bin;
use std::path::Path;
use std::process::{Command, Stdio};

const SETUP: &str = "\\catcode`\\{=1 \\catcode`\\}=2 \\pdfoutput=1 \\pdfcompresslevel=0 \
                     \\pdfobjcompresslevel=0 \\pdfpagewidth=200pt \\pdfpageheight=200pt\n\
                     \\count1=0 \\def\\r{\\advance\\count1 1 \\input e \
                     \\ifnum\\count1<1000 \\expandafter\\r\\fi}\\r\n";

const SUB: &str = "\\setbox1\\hbox{\\pdfsave}\\setbox1\\box9\n\
                   \\setbox3\\hbox{\\pdfdest name{k} xyz\\relax}\n\
                   \\shipout\\hbox{\\pdfsave\\pdfsetmatrix{-1 0 0 -1}\\box3\\pdfrestore}\n";

/// (name, the `-synctex` option, what comes before `\input sub`).
const CASES: &[(&str, Option<&str>, &str)] = &[
    // a page shipped out with \synctex=0: SyncTeX is off, sub.tex has the
    // tag of the file that opens it
    ("off", None, "\\shipout\\hbox{\\vrule}"),
    // no page yet: sub.tex has the next number
    ("no-page", None, ""),
    // the first page shipped out with \synctex=1 opens the .synctex file:
    // the numbering goes on
    ("on", None, "\\synctex=1 \\shipout\\hbox{\\vrule}"),
    // -synctex=0: SyncTeX is off from the start, and no file has a tag
    // (src/synctex.rs, `st_untag`), whatever \synctex is set to later
    ("option-0", Some("-synctex=0"), ""),
    (
        "option-0-on",
        Some("-synctex=0"),
        "\\synctex=1 \\shipout\\hbox{\\vrule}",
    ),
    // -synctex=-1: every file is numbered; \synctex=0 at the first page
    // still turns it off
    ("option-1", Some("-synctex=-1"), "\\shipout\\hbox{\\vrule}"),
    (
        "option-1-off",
        Some("-synctex=-1"),
        "\\synctex=0 \\shipout\\hbox{\\vrule}",
    ),
];

fn run(bin: &Path, option: Option<&str>, dir: &Path, ours: bool) -> Option<i32> {
    let mut c = Command::new(bin);
    c.args(["-ini", "-interaction=nonstopmode"])
        .args(option)
        .arg("t.tex")
        .current_dir(dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if ours {
        c.env(
            "FLASHTEX_POOL",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("pdftex.pool"),
        );
    }
    c.status().unwrap().code()
}

/// The PDF's destinations (`/XYZ` and its two numbers).
fn dests(dir: &Path) -> Vec<String> {
    let pdf = std::fs::read(dir.join("t.pdf")).unwrap_or_default();
    let text = String::from_utf8_lossy(&pdf);
    text.match_indices("/XYZ ")
        .map(|(i, _)| {
            text[i..]
                .split_whitespace()
                .take(3)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

#[test]
fn nodes_get_synctex_c_s_tag_after_synctex_is_off() {
    let Some(texbin) = find_texlive_bin() else {
        common::no_texlive();
        return;
    };
    let ours = Path::new(env!("CARGO_BIN_EXE_flashtex-initex"));
    let theirs = texbin.join("pdftex");
    let base = common::fresh_dir("flashtex-synctex-node-tag");
    let mut failures = vec![];
    for (name, option, before) in CASES {
        let (a, b) = (base.join(name).join("ours"), base.join(name).join("tex"));
        for d in [&a, &b] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join("e.tex"), "").unwrap();
            std::fs::write(d.join("sub.tex"), SUB).unwrap();
            std::fs::write(
                d.join("t.tex"),
                format!("{SETUP}{before}\n\\input sub\n\\end\n"),
            )
            .unwrap();
        }
        let r = (
            run(ours, *option, &a, true),
            run(&theirs, *option, &b, false),
        );
        if r.0 != r.1 {
            failures.push(format!("{name}: exit {:?} vs TeX Live's {:?}", r.0, r.1));
        }
        let (x, y) = (dests(&a), dests(&b));
        if x != y || x.is_empty() {
            failures.push(format!("{name}: ours {x:?}, TeX Live's {y:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    if std::env::var_os("FLASHTEX_KEEP_TEST_DIR").is_none() {
        let _ = std::fs::remove_dir_all(&base);
    }
}
