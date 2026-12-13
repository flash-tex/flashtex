//! A lookup made again knows what its answer depends on (#1562) where that
//! is a directory listing and a readable file, so a session's checks of its
//! lookups pass by signature instead of making them all again (lane
//! speed-3):
//! - a name found in `-output-directory` (`system::lookup_again` looks
//!   there before kpathsea) depends on that directory and the file, not on
//!   "dependencies not known" (a first compile's `.aux`, `.toc`, `.out`);
//! - a name an `ls-R` lists only as a directory (`tex/latex/xkeyval/`, for
//!   `\input xkeyval`) is no hazard: kpathsea passes over the directory,
//!   and it is never a file while the tree is unchanged.
//!
//! Its own process: it configures the run and sets `TEXINPUTS`,
//! `TEXMFDBS` and the working directory.

mod common;

use flashtex_engine::resolver::{FileResolver, Format, KpathseaResolver};
use flashtex_engine::system::{self, Lookup, RunOptions, DEP_UNKNOWN};
use std::time::{Duration, SystemTime};

#[test]
fn lookup_dependencies_are_known() {
    let base = common::fresh_dir("flashtex-lookup-deps-known");
    let od = base.join("out");
    std::fs::create_dir_all(&od).unwrap();
    let od_s = od.to_string_lossy().into_owned();

    // (1) found in the output directory
    let mut o = RunOptions::new("pdftex");
    o.output_directory = Some(od_s.clone());
    system::configure(o);
    let aux = od.join("main.aux");
    std::fs::write(&aux, "\\relax\n").unwrap();
    let l = Lookup {
        name: "main.aux".into(),
        format: Format::Tex,
        must_exist: Some(false),
        found: None,
    };
    let (found, deps) = system::lookup_again_deps(&l);
    assert_eq!(found.as_deref(), Some(&*aux.to_string_lossy()));
    assert!(
        deps.iter().all(|(d, _)| d != DEP_UNKNOWN),
        "an output-directory answer's dependencies are known: {deps:?}"
    );
    assert!(deps.iter().any(|(d, _)| *d == od_s), "{deps:?}");
    let readable = flashtex_runtime::lookupproof::readable_dep(&aux.to_string_lossy());
    let sig = deps.iter().find(|(d, _)| *d == readable).map(|x| x.1);
    assert_eq!(sig.map(|s| s.len), Some(1), "the answer must stay readable");
    // the file gone: the directory's listing changes, and so does the
    // answer's readability
    std::fs::remove_file(&aux).unwrap();
    assert_ne!(system::dep_sig(&readable), sig);

    // (2) a directory an ls-R lists under the name
    let Some(bin) = flashtex_engine::resolver::find_texlive_bin() else {
        common::no_texlive();
        return;
    };
    std::env::set_var("FLASHTEX_RACY_MS", "0");
    let (tree, cwd) = (base.join("tree"), base.join("cwd"));
    for d in [tree.join("a/flashpkg"), cwd.clone()] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(tree.join("a/flashpkg/flashpkg.sty"), "% sty\n").unwrap();
    std::fs::write(
        tree.join("ls-R"),
        "% ls-R -- filename database for kpathsea; do not change this line.\n\
         ./:\nls-R\na\n\n./a:\nflashpkg\n\n./a/flashpkg:\nflashpkg.sty\n",
    )
    .unwrap();
    let old = SystemTime::now() - Duration::from_secs(3600);
    for d in [
        tree.join("a/flashpkg"),
        tree.join("a"),
        tree.clone(),
        cwd.clone(),
    ] {
        std::fs::File::open(&d).unwrap().set_modified(old).unwrap();
    }
    std::env::set_var("TEXINPUTS", format!(".:!!{}//", tree.display()));
    std::env::set_var("TEXMFDBS", &tree);
    std::env::set_current_dir(&cwd).unwrap();
    let mut r = KpathseaResolver::for_texlive(&bin, "pdflatex", "pdftex");
    // `\input flashpkg`: flashpkg.tex, then flashpkg, which is a directory
    assert_eq!(r.find_ex("flashpkg", Format::Tex, false).0, None);
    let d = r.lookup_dirs("flashpkg", Format::Tex, Some(false), None);
    assert!(d.is_ok(), "a directory ls-R lists is no hazard: {d:?}");
    // but it is watched for becoming a readable file, which no listing
    // the lookup depends on would show
    let db = d.unwrap().db_dirs;
    assert!(
        db.len() == 1 && db[0].ends_with("a/flashpkg"),
        "the directory entry is a dependency: {db:?}"
    );
    // a file the database lists that is not on disk still is one
    std::fs::write(
        tree.join("ls-R"),
        "% ls-R -- filename database for kpathsea; do not change this line.\n\
         ./:\nls-R\na\n\n./a:\nflashpkg\nflashgone.tex\n\n./a/flashpkg:\nflashpkg.sty\n",
    )
    .unwrap();
    let mut r = KpathseaResolver::for_texlive(&bin, "pdflatex", "pdftex");
    assert_eq!(r.find_ex("flashgone", Format::Tex, false).0, None);
    assert!(r
        .lookup_dirs("flashgone", Format::Tex, Some(false), None)
        .is_err());
    let _ = std::fs::remove_dir_all(&base);
}
