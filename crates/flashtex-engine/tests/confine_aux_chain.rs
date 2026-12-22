//! Read confinement (`FLASHTEX_CONFINE_READS=1`: a Live Share host, or an
//! untrusted project) of the `.aux` chain the host reads after every
//! compile to decide whether bibtex is due (`host::external::snapshot`):
//! an `\@input` name in the `.aux` that is absolute, has a `..` component,
//! or is a link out of the output directory must not be read or hashed.
//! The project's own files (`\@input{ch/one.aux}`) still are. Without
//! confinement the same `.aux` reads all of them, which shows the test can
//! see a read (the negative control).
//!
//! Confinement is read from the environment once per process, so each case
//! runs this test binary again as a child with its environment set.
//!
//! Everything lives in one fresh temporary directory; the "outside" files
//! are scratch `.aux` files in it, never real system files.

#![cfg(not(feature = "tex82"))]

use flashtex_engine::host::external::snapshot;
use flashtex_engine::resolver::Format;
use flashtex_engine::system::{Lookup, ReadLog};
use std::path::{Path, PathBuf};
use std::process::Command;

const CHILD: &str = "FLASHTEX_TEST_AUX_CHAIN_CHILD";

/// The project: `base/proj` (the job's directory) with output directory
/// `base/proj/out`, and `base/outside`, a directory beside it.
fn layout(base: &Path) {
    let out = base.join("proj/out");
    let outside = base.join("outside");
    std::fs::create_dir_all(out.join("ch")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    for n in ["abs.aux", "dots.aux", "linked.aux"] {
        std::fs::write(outside.join(n), "\\bibdata{outside}\n").unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.join("linked.aux"), out.join("link.aux")).unwrap();
    std::fs::write(out.join("ch/one.aux"), "\\citation{b}\n").unwrap();
    std::fs::write(
        out.join("main.aux"),
        format!(
            "\\relax\n\\citation{{a}}\n\\@input{{ch/one.aux}}\n\\@input{{{}}}\n\
             \\@input{{../../outside/dots.aux}}\n\\@input{{link.aux}}\n\
             \\bibstyle{{plain}}\n\\bibdata{{refs}}\n",
            outside.join("abs.aux").display()
        ),
    )
    .unwrap();
}

/// The child: the snapshot of a compile that wrote `main.aux` and looked
/// for `main.bbl`; writes the files it read to `read.txt`, one per line.
#[test]
fn child_snapshot() {
    let Some(base) = std::env::var_os(CHILD) else {
        return; // runs only as the child of the tests below
    };
    let base = PathBuf::from(base);
    let proj = base.join("proj");
    let out = proj.join("out");
    std::env::set_current_dir(&proj).unwrap();
    let mut j = ReadLog::default();
    j.outputs
        .push(out.join("main.aux").to_string_lossy().into_owned());
    j.lookups_mut().push(Lookup {
        name: "main.bbl".into(),
        format: Format::Tex,
        must_exist: Some(false),
        found: None,
    });
    let snap = snapshot(&proj, &out, "main", Some(&j));
    // (a file of its own: the test harness's output shares stdout's lines)
    let mut list = String::new();
    for f in snap.files_read() {
        list.push_str(&format!("{f}\n"));
    }
    std::fs::write(base.join("read.txt"), list).unwrap();
}

/// The files the child read, with confinement on or off.
fn files_read(tag: &str, confined: bool) -> Vec<String> {
    files_read_and_refused(tag, confined).0
}

/// [`files_read`], and the lines of the refusals file
/// (`FLASHTEX_CONFINE_REFUSED`; empty when it was not written), with the
/// scratch directory written `BASE`.
fn files_read_and_refused(tag: &str, confined: bool) -> (Vec<String>, Vec<String>) {
    let base =
        std::env::temp_dir().join(format!("flashtex-confine-aux-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    // (links resolved: macOS's temporary directory is under a link)
    let base = std::fs::canonicalize(&base).unwrap();
    layout(&base);
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "--exact",
        "child_snapshot",
        "--nocapture",
        "--test-threads=1",
    ])
    .env(CHILD, &base)
    .env("FLASHTEX_CONFINE_REFUSED", base.join("refused"))
    .env_remove("FLASHTEX_CONFINE_ROOTS");
    if confined {
        cmd.env("FLASHTEX_CONFINE_READS", "1");
    } else {
        cmd.env_remove("FLASHTEX_CONFINE_READS");
    }
    let o = cmd.output().expect("run the child");
    let stdout = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(
        o.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let list = std::fs::read_to_string(base.join("read.txt")).expect("the child's list");
    let refused = std::fs::read_to_string(base.join("refused")).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&base);
    let b = base.to_string_lossy().into_owned();
    let lines = |t: &str| t.lines().map(|l| l.replace(&b, "BASE")).collect();
    (lines(&list), lines(&refused))
}

#[test]
fn a_confined_host_reads_no_aux_input_outside_the_project() {
    let read = files_read("on", true);
    // the project's own .aux files are still read: bibtex is still due
    assert_eq!(read, vec!["main.aux", "ch/one.aux"]);
}

#[test]
fn unconfined_the_aux_chain_reads_every_input() {
    let read = files_read("off", false);
    let mut want = vec![
        "main.aux".to_string(),
        "ch/one.aux".into(),
        "BASE/outside/abs.aux".into(),
        "../../outside/dots.aux".into(),
    ];
    if cfg!(unix) {
        want.push("link.aux".into());
    }
    assert_eq!(read, want);
}

/// After #2026 the chain's check is `system::tool_input_ok`, so each `.aux`
/// it does not read is listed with the other refused reads, as the
/// document named it (and, for a link, where it leads): the app shows each
/// as a Problems row with "Trust This Project". Unconfined, nothing is
/// refused and the file is not written (the negative control).
#[test]
fn a_confined_hosts_refused_aux_inputs_are_listed() {
    let (read, refused) = files_read_and_refused("listed", true);
    assert_eq!(read, vec!["main.aux", "ch/one.aux"]);
    let mut want = vec![
        "BASE/outside/abs.aux".to_string(),
        "../../outside/dots.aux".into(),
    ];
    if cfg!(unix) {
        want.push("link.aux\tBASE/outside/linked.aux".into());
    }
    assert_eq!(refused, want);
    let (_, refused) = files_read_and_refused("listed-off", false);
    assert_eq!(refused, Vec::<String>::new());
}
