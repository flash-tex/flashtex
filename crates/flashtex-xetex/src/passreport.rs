//! What a run of a settled export (spec §6.3; `host::compile`, a process of
//! its own) tells the host, as the pdfTeX engine's
//! (`flashtex_engine::host::passreport`): how far it is, and its
//! diagnostics from the engine's notes (`crate::diag`), which say more than
//! its log. The host works out the passes and the tools itself.
//!
//! With `FLASHTEX_PASS_REPORT=FILE` in its environment the run keeps its
//! terminal, as a resident engine's run does, says on its standard error at
//! most every 250 ms how many pages it has shipped ([`HEARTBEAT`]), and
//! writes its [`Report`] to FILE as it exits.

use crate::generated::Globals;
use crate::system::AlphaFile;
use flashtex_display_list::json::Json;
use flashtex_engine::persist::{Codec, Reader};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The report's file; set by the host only.
pub const ENV: &str = "FLASHTEX_PASS_REPORT";

/// Before a heartbeat's JSON (`page`, `file`), at the start of a line.
pub const HEARTBEAT: &str = "FlashTeX heartbeat: ";

const EVERY: Duration = Duration::from_millis(250);

/// A run that reports (`Host::pass_report`): its report's file, and when
/// its last heartbeat was.
pub struct Reporting {
    file: PathBuf,
    beat: Option<Instant>,
}

/// The run's `DIAG` bodies, whose `id` is the host's to set.
pub type Report = Vec<Vec<u8>>;

/// The report at `p`, whole; `None` when the run ended without one.
pub fn read(p: &Path) -> Option<Report> {
    let b = std::fs::read(p).ok()?;
    let mut r = Reader::new(&b);
    let rep = Report::dec(&mut r).ok()?;
    (r.pos == b.len()).then_some(rep)
}

/// The report's file, if the host asked for one: before anything else, and
/// taken out of the environment, which a `\write18` command inherits.
pub fn take_env() -> Option<PathBuf> {
    let p = std::env::var_os(ENV)?;
    std::env::remove_var(ENV);
    Some(p.into())
}

/// Before the run: keep what the report is made of.
pub fn start(g: &mut Globals, file: PathBuf) {
    g.host.pass_report = Some(Reporting { file, beat: None });
    g.term_out = AlphaFile::captured_terminal();
    g.host.diag.on = true;
}

/// A page is written: a heartbeat, when one is due.
pub fn page_done(g: &mut Globals) {
    let Some(r) = g.host.pass_report.as_mut() else {
        return;
    };
    if r.beat.is_some_and(|t| t.elapsed() < EVERY) {
        return;
    }
    r.beat = Some(Instant::now());
    let mut f = vec![("page".to_string(), Json::Int(i64::from(g.total_pages)))];
    let level = g.in_open.max(0) as usize;
    let name = g.full_source_filename_stack[level];
    if level > 0 && name > 0 {
        let name = crate::diag::str_bytes(g, name);
        let name = String::from_utf8_lossy(&name).into_owned();
        f.push(("file".into(), Json::Str(name)));
    }
    eprintln!("{HEARTBEAT}{}", Json::Obj(f));
}

/// The run is over, its files written: the report.
pub fn finish(g: &mut Globals) {
    let Some(Reporting { file, .. }) = g.host.pass_report.take() else {
        return;
    };
    let root = flashtex_engine::os::cwd().unwrap_or_default();
    let notes = g.host.diag.notes_from(0);
    // (no source map: this run makes no display list)
    let places = flashtex_engine::host::diag::SpanPlaces::default();
    let (diags, _) = flashtex_engine::host::diag::build_with(
        &root,
        0,
        &notes,
        g.term_out.captured_bytes(),
        Some(&places),
    );
    let rep: Report = diags.iter().map(|d| d.encode()).collect();
    let mut b = vec![];
    rep.enc(&mut b);
    if let Err(e) = std::fs::write(&file, b) {
        eprintln!("flashtex: {}: {e}", file.display());
    }
}
