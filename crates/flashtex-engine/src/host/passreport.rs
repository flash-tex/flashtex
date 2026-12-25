//! What a pass of a settled export (`super::passes`) tells the host: the
//! engine's side.
//!
//! The pass is the command-line engine, a child process that writes its PDF
//! as pdflatex does. With `FLASHTEX_PASS_REPORT=FILE` in its environment it
//! also keeps the read journal, the diagnostics' side channel and its
//! terminal, as the resident engine does, and writes a [`Report`] to FILE
//! when it exits: whether something it read is not what it read any more
//! (DESIGN.md §5.5: another pass), what the external tools may need
//! (`super::external::snapshot`), and its `DIAG`s. All of it is worked out
//! here, where the run's working directory, output directory, kpathsea and
//! source map are the ones the run had.
//!
//! The terminal is kept, so the process's stdout is free for heartbeats:
//! one line each, [`HEARTBEAT`] and a JSON object. (An external command
//! writes there too: a line that is anything else is not one.)

use super::external;
use crate::generated::Globals;
use crate::persist::{Codec, Reader};
use crate::system::{self, FileRead, ReadLog, StatSig};
use flashtex_display_list::json::Json;
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The report's file; set by the host only.
pub const ENV: &str = "FLASHTEX_PASS_REPORT";

/// With [`ENV`]: the boxes' diagnostics name their places, as when the pages
/// are drawn (`FLASHTEX_DISPLAY_LIST`); no page is sent.
pub const PLACES_ENV: &str = "FLASHTEX_PASS_PLACES";

/// With [`ENV`]: hold where the run looks for its `.aux` (`super::hold`), and
/// take the host's requests from stdin.
pub const HOLD_ENV: &str = "FLASHTEX_PASS_HOLD";

/// The host's request of an engine that holds: another pass.
pub const AGAIN: u8 = b'r';

/// After [`HEARTBEAT`], from an engine that holds: a pass ended, with this
/// exit code (`-`: killed), or ([`REFUSED`]) none can start there now.
pub const END: &str = "end ";
pub const REFUSED: &str = "no";

/// Before a heartbeat's JSON, at the start of a line of stdout.
pub const HEARTBEAT: &str = "\u{1}flashtex-pass ";

const EVERY: Duration = Duration::from_millis(250);

static ON: AtomicBool = AtomicBool::new(false);

thread_local! {
    static STATE: std::cell::RefCell<Option<(PathBuf, Option<Instant>)>> =
        const { std::cell::RefCell::new(None) };
    /// What the host asked this run for, as it asked.
    static ASKED: std::cell::RefCell<Vec<(&'static str, OsString)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// What changed since the run read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dirty {
    Nothing,
    /// A file's content.
    Content,
    /// What a name finds (a file that appeared).
    Lookup,
}
crate::codec_enum!(Dirty {
    Nothing,
    Content,
    Lookup
});

/// Files and the hash of what each held.
pub type State = Vec<(String, [u64; 2])>;

#[derive(Debug)]
pub struct Report {
    pub pages: i64,
    /// The run stopped on a fatal error (`fatal_error_stop`).
    pub fatal: bool,
    pub dirty: Dirty,
    /// The files the run read, as it read them, and as they are now.
    pub read: State,
    pub now: State,
    pub tools: external::Snapshot,
    /// The run's `DIAG` bodies; their `id` is the host's to set.
    pub diags: Vec<Vec<u8>>,
    pub terminal: Vec<u8>,
}
crate::codec_struct!(Report {
    pages,
    fatal,
    dirty,
    read,
    now,
    tools,
    diags,
    terminal
});

impl Report {
    /// The report at `p`, whole: `None` when the run ended without one.
    pub fn read_from(p: &Path) -> Option<Report> {
        let b = std::fs::read(p).ok()?;
        let mut r = Reader::new(&b);
        let rep = Report::dec(&mut r).ok()?;
        (r.pos == b.len()).then_some(rep)
    }
}

/// Before the run: keep what the report is made of, if the host asked for
/// one.
pub fn start_from_env() {
    let Some(p) = std::env::var_os(ENV) else {
        return;
    };
    // (this run's, not a program's it runs: a `\\write18{pdflatex fig}`)
    let asked: Vec<_> = [ENV, PLACES_ENV, flashtex_display_list::endpoint::ENV]
        .into_iter()
        .filter_map(|k| std::env::var_os(k).map(|v| (k, v)))
        .collect();
    for (k, _) in &asked {
        std::env::remove_var(k);
    }
    if asked.iter().any(|(k, _)| *k == PLACES_ENV) && !crate::displaylist::enabled() {
        crate::displaylist::init_for_places();
    }
    ASKED.with(|a| *a.borrow_mut() = asked);
    STATE.with(|s| *s.borrow_mut() = Some((p.into(), None)));
    ON.store(true, Ordering::Relaxed);
    system::capture_terminal(true);
    system::record_reads_into(Some(ReadLog::keeping_content()));
    crate::diag::reset();
    crate::diag::set_enabled(true);
    #[cfg(unix)]
    super::hold::start_from_env();
}

pub(super) fn object(kv: Vec<(&str, Json)>) -> Json {
    Json::Obj(kv.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// The variables that ask for this run's report and pages, for the run that
/// starts over in place of this one (`crate::capacity`).
pub fn asked_for() -> Vec<(&'static str, OsString)> {
    ASKED.with(|a| a.borrow().clone())
}

/// A page is being shipped: a heartbeat, at most every 250 ms.
pub fn shipping(g: &Globals) {
    if !ON.load(Ordering::Relaxed) {
        return;
    }
    let due = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let Some((_, at)) = s.as_mut() else {
            return false;
        };
        let due = at.is_none_or(|t| t.elapsed() >= EVERY);
        if due {
            *at = Some(Instant::now());
        }
        due
    });
    if due {
        let mut kv = vec![("page", Json::Int(i64::from(g.total_pages)))];
        if let Some(f) = super::resident::reading(g) {
            kv.push(("file", Json::Str(f)));
        }
        super::server::say(&format!("{HEARTBEAT}{}", object(kv)));
    }
}

/// The run is over, its files written: the report.
pub fn finish(g: &Globals) {
    if !ON.swap(false, Ordering::Relaxed) {
        return;
    }
    let Some((path, _)) = STATE.with(|s| s.borrow_mut().take()) else {
        return;
    };
    let log = system::record_reads_into(None).unwrap_or_default();
    let terminal = system::terminal_bytes();
    let root = crate::os::cwd().unwrap_or_default();
    let out = system::output_directory().map_or_else(|| root.clone(), PathBuf::from);
    let job = String::from_utf8_lossy(&g.str_bytes(g.job_name)).into_owned();
    let (diags, _) = super::diag::build(&root, 0, &crate::diag::notes(), &terminal);
    let read = read_state(&log);
    let rep = Report {
        pages: i64::from(g.total_pages),
        fatal: g.history == crate::generated::consts::fatal_error_stop,
        dirty: dirty(&log),
        now: disk_state(&read),
        read,
        tools: external::snapshot(&root, &out, &job, Some(&log)),
        diags: diags.iter().map(|d| d.encode()).collect(),
        terminal,
    };
    let mut b = vec![];
    rep.enc(&mut b);
    if let Err(e) = std::fs::write(&path, b) {
        eprintln!("flashtex: {}: {e}", path.display());
    }
}

/// The files the run read, each with the hash of what it read first; not
/// those it had written itself before (beamer's `.vrb`), nor what an
/// external command left for a moment (`ReadLog::scratch`).
fn read_state(j: &ReadLog) -> State {
    let mut seen = HashSet::new();
    let mut v: State = inputs(j)
        .filter(|f| seen.insert(f.path.as_str()))
        .map(|f| (f.path.clone(), f.hash))
        .collect();
    v.sort();
    v
}

/// The reads another program, or the run itself later, may have changed.
fn inputs(j: &ReadLog) -> impl Iterator<Item = &FileRead> {
    j.files
        .iter()
        .filter(|f| f.closed_at.is_none_or(|n| n == u64::MAX) && !f.written_before)
        .filter(|f| !j.scratch(&f.path))
}

fn disk_state(read: &State) -> State {
    read.iter()
        .map(|(p, _)| (p.clone(), system::hash_logical(p).unwrap_or([0, 0])))
        .collect()
}

/// `incr::Session::dirty` for a run from the format: every file it read and
/// every name it looked up, against what they are now.
fn dirty(j: &ReadLog) -> Dirty {
    if lookup_changed(j, false) {
        Dirty::Lookup
    } else if content_changed(j) {
        Dirty::Content
    } else {
        Dirty::Nothing
    }
}

/// Whether a run would read and find what the run has so far, whoever
/// changed a file since (`super::hold`).
#[cfg(unix)]
pub(super) fn as_read(j: &ReadLog) -> bool {
    !lookup_changed(j, true) && !content_changed(j)
}

fn content_changed(j: &ReadLog) -> bool {
    inputs(j).any(|f| {
        let moved = || {
            f.stamp
                .is_some_and(|t| system::mtime_secs(&f.path) != Some(t))
        };
        if StatSig::of(&f.path).as_ref() == Some(&f.stat) {
            return false;
        }
        system::hash_logical(&f.path).ok() != Some(f.hash) || moved()
    })
}

/// Whether a name the run looked up finds something else now. Only a file
/// the run made can have changed an answer: with no external command run,
/// one it opened for output, so only the names such a file answers are
/// looked up again (a beamer preamble looks up hundreds); all of them with
/// `any`.
fn lookup_changed(j: &ReadLog, any: bool) -> bool {
    let base = |p: &str| {
        let p = p.rsplit(['/', std::path::MAIN_SEPARATOR]).next();
        crate::lookupproof::fold(p.unwrap_or_default())
    };
    let made: HashSet<String> = j.outputs.iter().map(|o| base(o)).collect();
    let any = any || !j.barriers.is_empty() || j.shell_before.is_some();
    let answers = |name: &str| {
        let n = base(name);
        made.contains(&n)
            || made
                .iter()
                .any(|m| m.strip_prefix(&n).is_some_and(|r| r.starts_with('.')))
    };
    let mut verify = crate::lookupproof::Verifier::new();
    let mut again: HashMap<(&str, crate::resolver::Format, Option<bool>), Option<String>> =
        HashMap::new();
    j.lookups
        .iter()
        .filter(|l| any || answers(&l.name))
        .any(|l| {
            let now = again
                .entry((l.name.as_str(), l.format, l.must_exist))
                .or_insert_with(|| verify.lookup_again_deps(l).0);
            *now != l.found && !(now.is_none() && l.found.as_deref().is_some_and(|p| j.scratch(p)))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::Lookup;

    fn read(path: &Path, text: &[u8]) -> FileRead {
        FileRead {
            path: path.to_string_lossy().into_owned(),
            hash: crate::persist::hash128(text),
            stat: StatSig::default(),
            content: None,
            closed_at: None,
            written_before: false,
            seen: None,
            stamp: None,
            size: None,
            opens: 0,
        }
    }

    #[test]
    fn a_file_the_run_rewrote_asks_for_another_pass() {
        let d = std::env::temp_dir().join(format!("flashtex-passreport-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (aux, vrb) = (d.join("a.aux"), d.join("a.vrb"));
        std::fs::write(&aux, "one").unwrap();
        std::fs::write(&vrb, "new").unwrap();
        let mut j = ReadLog::default();
        j.files_mut().push(read(&aux, b"one"));
        // (written by the run, then read: not an input)
        j.files_mut().push(FileRead {
            written_before: true,
            ..read(&vrb, b"old")
        });
        assert_eq!(dirty(&j), Dirty::Nothing);
        assert_eq!(read_state(&j).len(), 1);
        assert_eq!(read_state(&j), disk_state(&read_state(&j)));
        std::fs::write(&aux, "two").unwrap();
        assert_eq!(dirty(&j), Dirty::Content);
        assert_ne!(read_state(&j), disk_state(&read_state(&j)));
        // A name that found nothing, and finds what the run wrote now.
        let toc = d.join("a.toc").to_string_lossy().into_owned();
        j.lookups_mut().push(Lookup {
            name: toc.clone(),
            format: crate::resolver::Format::Tex,
            must_exist: Some(false),
            found: None,
        });
        j.outputs.push(toc.clone());
        assert_eq!(dirty(&j), Dirty::Content);
        std::fs::write(&toc, "x").unwrap();
        assert_eq!(dirty(&j), Dirty::Lookup);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_report_reads_back_and_a_cut_one_does_not() {
        let d = std::env::temp_dir().join(format!("flashtex-passreport2-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let rep = Report {
            pages: 3,
            fatal: false,
            dirty: Dirty::Lookup,
            read: vec![("a.aux".into(), [1, 2])],
            now: vec![("a.aux".into(), [3, 4])],
            tools: external::snapshot(&d, &d, "a", None),
            diags: vec![vec![1, 2, 3]],
            terminal: b"This is pdfTeX".to_vec(),
        };
        let mut b = vec![];
        rep.enc(&mut b);
        let p = d.join("r");
        std::fs::write(&p, &b).unwrap();
        let back = Report::read_from(&p).unwrap();
        assert_eq!((back.pages, back.dirty), (3, Dirty::Lookup));
        assert_eq!((back.read, back.now), (rep.read, rep.now));
        assert_eq!((back.diags, back.terminal), (rep.diags, rep.terminal));
        std::fs::write(&p, &b[..b.len() - 1]).unwrap();
        assert!(Report::read_from(&p).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
