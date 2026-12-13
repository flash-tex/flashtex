//! The lookup memo's deferred span (`FileResolver::defer_memo`, `resolver`'s
//! `Memo`, "Deferred"): inside it a new lookup makes no entry (a repeat is
//! kpathsea's lookup again, not a hit), an entry made before it is still
//! used, every answer is kpathsea's own, and at its end each new lookup is
//! remembered as the disk is then, not as it was during the span.
//!
//! One test in its own process: it sets `TEXMFHOME` (a `//` subtree with no
//! `ls-R`, which kpathsea searches on disk) and the working directory.

mod common;

use flashtex_engine::resolver::{FileResolver, Format, KpathseaResolver};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[test]
fn a_deferred_span_remembers_its_lookups_at_its_end() {
    let Some(bin) = flashtex_engine::resolver::find_texlive_bin() else {
        common::no_texlive();
        return;
    };
    std::env::set_var("FLASHTEX_RACY_MS", "250");
    let past_the_window = || std::thread::sleep(Duration::from_millis(300));
    let base = common::fresh_dir("flashtex-lookup-memo-deferred");
    let _ = std::fs::remove_dir_all(&base);
    let (home, cwd) = (base.join("home"), base.join("cwd"));
    let sub = home.join("tex/latex/flashdefer");
    for d in [&sub, &cwd] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(sub.join("flashbefore.sty"), "% before\n").unwrap();
    std::fs::write(sub.join("flashnew.sty"), "% new\n").unwrap();
    std::env::set_var("TEXMFHOME", &home);
    std::env::set_current_dir(&cwd).unwrap();
    let mut tick = 0u64;
    let mut set_back = |d: &Path| {
        tick += 1;
        let t = SystemTime::now() - Duration::from_secs(3600 - tick);
        std::fs::File::open(d).unwrap().set_modified(t).unwrap();
    };
    for d in [
        home.join("tex"),
        home.join("tex/latex"),
        home.clone(),
        base.clone(),
        sub.clone(),
        cwd.clone(),
    ] {
        set_back(&d);
    }
    past_the_window();
    let mut r = KpathseaResolver::for_texlive(&bin, "pdflatex", "pdftex");
    // The answer, kpathsea's own (memo off, same instance) checked equal,
    // and whether the memo answered.
    let look = |r: &mut KpathseaResolver, name: &str, must: bool, what: &str| {
        let (h0, _) = KpathseaResolver::memo_counts();
        let a = r.find_ex(name, Format::Tex, must).0;
        let hit = KpathseaResolver::memo_counts().0 > h0;
        r.set_memo(false);
        let b = r.find_ex(name, Format::Tex, must).0;
        r.set_memo(true);
        assert_eq!(a, b, "{what}: the answer is not kpathsea's");
        (a, hit)
    };
    let at = |n: &str| -> Option<PathBuf> { Some(sub.join(n)) };
    let same = |a: &Option<PathBuf>, b: &Option<PathBuf>| {
        a.as_deref().map(|p| std::fs::canonicalize(p).unwrap())
            == b.as_deref().map(|p| std::fs::canonicalize(p).unwrap())
    };

    // An entry made before the span.
    let (a, hit) = look(&mut r, "flashbefore.sty", false, "before, first");
    assert!(same(&a, &at("flashbefore.sty")) && !hit);
    assert!(look(&mut r, "flashbefore.sty", false, "before, again").1);

    r.defer_memo(true);
    // Used inside the span.
    assert!(look(&mut r, "flashbefore.sty", false, "before, in the span").1);
    // A new lookup makes no entry: its repeat is not a hit.
    for (i, must) in [(0, false), (1, false), (2, true), (3, true)] {
        let (a, hit) = look(&mut r, "flashnew.sty", must, &format!("new #{i}"));
        assert!(same(&a, &at("flashnew.sty")), "new #{i}");
        assert!(!hit, "new #{i}: the span made an entry");
    }
    // Not found during the span, made before its end: remembered as found.
    let (a, hit) = look(&mut r, "flashlate.sty", false, "late, in the span");
    assert!(a.is_none() && !hit);
    std::fs::write(sub.join("flashlate.sty"), "% late\n").unwrap();
    set_back(&sub);
    past_the_window();
    r.defer_memo(false);

    // At its end each new lookup was remembered, as the disk is now.
    assert!(look(&mut r, "flashnew.sty", false, "new, after").1);
    assert!(look(&mut r, "flashnew.sty", true, "new must_exist, after").1);
    let (a, hit) = look(&mut r, "flashlate.sty", false, "late, after");
    assert!(same(&a, &at("flashlate.sty")), "late: {a:?}");
    assert!(hit, "late: remembered at the span's end");
    // ... and holds only while the disk does.
    std::fs::remove_file(sub.join("flashlate.sty")).unwrap();
    set_back(&sub);
    past_the_window();
    let (a, hit) = look(&mut r, "flashlate.sty", false, "late, removed");
    assert!(a.is_none() && !hit, "late, removed: {a:?} hit {hit}");
    let _ = std::fs::remove_dir_all(&base);
}
