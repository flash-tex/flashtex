//! The lookup memo's deferred span (`resolver`'s `Memo`, "Deferred"): a
//! subdirectory made under a `//` element during the span is searched by
//! the lookups remembered at its end. kpathsea's expansion of `//` is the
//! one cached at the compile's start (`refresh_disk_dirs`), while an entry
//! made at the end signs the directories as they are then; without a
//! refresh before those lookups, an entry made under the old expansion
//! signs the parent with the new subdirectory already in it and keeps
//! answering "not found" once kpathsea finds the file there.
//!
//! One test in its own process: it sets `TEXMFHOME` and the working
//! directory.

mod common;

use flashtex_engine::resolver::{FileResolver, Format, KpathseaResolver};
use std::path::Path;
use std::time::{Duration, SystemTime};

#[test]
fn a_subdirectory_made_during_the_span_is_searched_at_its_end() {
    let Some(bin) = flashtex_engine::resolver::find_texlive_bin() else {
        common::no_texlive();
        return;
    };
    std::env::set_var("FLASHTEX_RACY_MS", "250");
    let past_the_window = || std::thread::sleep(Duration::from_millis(300));
    let base = common::fresh_dir("flashtex-lookup-memo-deferred-subdir");
    let _ = std::fs::remove_dir_all(&base);
    let (home, cwd) = (base.join("home"), base.join("cwd"));
    let latex = home.join("tex/latex");
    let sub = latex.join("flashdefer");
    for d in [&sub, &cwd] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(sub.join("flashbefore.sty"), "% before\n").unwrap();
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
        latex.clone(),
        home.clone(),
        base.clone(),
        sub.clone(),
        cwd.clone(),
    ] {
        set_back(&d);
    }
    past_the_window();
    let mut r = KpathseaResolver::for_texlive(&bin, "pdflatex", "pdftex");
    let look = |r: &mut KpathseaResolver, name: &str, what: &str| {
        let a = r.find_ex(name, Format::Tex, false).0;
        r.set_memo(false);
        let b = r.find_ex(name, Format::Tex, false).0;
        r.set_memo(true);
        assert_eq!(a, b, "{what}: the memo's answer is not kpathsea's");
        a
    };

    // kpathsea expands `$TEXMFHOME//` (and caches it), and the compile
    // starts (`refresh_disk_dirs`), then the cold pass's span.
    assert!(look(&mut r, "flashbefore.sty", "before").is_some());
    r.refresh_disk_dirs();
    r.defer_memo(true);
    assert!(look(&mut r, "flashlate.sty", "late, in the span").is_none());
    // The user unpacks the package while the pass runs.
    let new = latex.join("flashnew");
    std::fs::create_dir_all(&new).unwrap();
    std::fs::write(new.join("flashlate.sty"), "% late\n").unwrap();
    set_back(&new);
    set_back(&latex);
    past_the_window();
    r.defer_memo(false);

    // The next compile finds it, memo or not.
    r.refresh_disk_dirs();
    let a = look(&mut r, "flashlate.sty", "late, next compile");
    assert!(a.is_some(), "late, next compile: {a:?}");
    let _ = std::fs::remove_dir_all(&base);
}
