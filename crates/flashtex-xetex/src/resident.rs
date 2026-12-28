//! The resident engine: runs of the Unicode engine in its host's own
//! process (docs/design/xetex/INCREMENTAL.md; DESIGN.md
//! §5.1), one after another, instead of a process per run.
//!
//! * **The format is loaded once.** A run's work before it reads the
//!   document -- `initialize` and `init_prim` over XeTeX's Unicode-sized
//!   `eqtb`, the terminal and the first line, the undump of the format --
//!   depends only on the command line, the format file and the session's
//!   clock. The first run keeps a checkpoint of the engine where the format
//!   is loaded (`changes/resident.ch`'s `flashtex_format_ready`: the word
//!   space with the scalar globals, and the state outside it that a
//!   checkpoint saves, `state.rs`), and a later run of the same command
//!   line from the same, unchanged format file restores it and runs the
//!   rest of the main program (`run_after_format`). Anything else (another
//!   job, another format file, a changed one) is a run from the start that
//!   keeps a new point.
//! * **S₀.** A run from the start or from the format point takes S₀ at the
//!   document's start (`crate::ckpt`, `changes/checkpoint.ch`). A later run
//!   whose S₀ key still holds -- nothing the run read before S₀ changed: an
//!   edit after the preamble -- restores S₀ and runs only the document's
//!   body (`resume_main_control`); otherwise it runs from the format point
//!   and takes a new S₀.
//! * **Pages.** After S₀, a run takes a checkpoint after each shipout
//!   (`crate::ckpt::PageCk`); a compile whose S₀ holds restarts from the
//!   newest one that what changed leaves valid ([`Engine::restart_page`]),
//!   sends the pages before it that the client lacks, and runs on until its
//!   state is the last run's again (`crate::conv`), or to the end.
//! * **Exits return.** `final_end` and the other exits unwind to [`Engine::run`]
//!   with [`EngineExit`] instead of ending the process (`system::exit_process`).
//! * **The terminal is captured** (no standard input: a run that asks for a
//!   line reads the end of the file, as a child whose standard input is
//!   `/dev/null` does), and so are the output's reports.
//! * **The clock is the session's** ([`Engine::clock`]): `\time`, `\day`,
//!   `\month`, `\year`, the random seed and the PDF's dates, as the pdfTeX
//!   engine's resident runs pin it (DESIGN.md §4.5), so that two runs of a
//!   session read the same clock.
//! * **A run stops when its host asks** (a newer compile, a cancel): the
//!   cancel flag is read between commands, at every macro call, at every
//!   line of input and at every page (`flashtex_poll`), and the run
//!   unwinds with [`Cancelled`].
//! * **The fonts' catalog** (the installed fonts' names, which a lookup by
//!   name reads) is kept across runs by the host ([`Fonts`]) while the font
//!   directories are unchanged.
//! * **Fonts loaded again are not opened again.** A run from S₀ loads every
//!   font its body selects anew; the FreeType faces with their HarfBuzz
//!   fonts and the TECkit mappings (`crate::native::cache`), and what the
//!   output parses of each font program (`crate::out::fonts::FontCache`),
//!   are kept across runs while their files are unchanged. Each layout
//!   engine is still made anew, so no shaping state is shared.
//!
//! The engine's runtime (`flashtex_engine::system`: the run's
//! configuration, the resolver, the read journal) is still per process (the
//! journal per thread), so a process runs one resident engine at a time, on
//! one thread; R2 makes it per engine (PLAN.md §3.3).

use crate::ckpt::{PageCk, RunState, Taken, REQ_LOOKUP, REQ_PAGE, S0};
use crate::fontmgr::FontCatalog;
use crate::generated::Globals;
use crate::system::{self, AlphaFile, ByteFile, FileVisit, WordFile};
use flashtex_engine::arena::CheckpointId;
use flashtex_engine::resolver::Format;
use flashtex_engine::system::{Instance, ReadLog, StatSig};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

/// The payload a resident engine's run unwinds with when the program ends:
/// its exit status.
pub struct EngineExit(pub i32);

/// The payload a resident engine's run unwinds with when its host asked it
/// to stop.
pub struct Cancelled;

/// Where a resident engine's runs get the installed fonts' catalog (the
/// host's, which keeps it across runs).
pub trait Fonts: Send {
    /// The catalog for a lookup by name.
    fn catalog(&mut self) -> Arc<FontCatalog>;
    /// The state of what a catalog made now is made from (the font
    /// directories, and the font files [`Fonts::watch`] was given): the
    /// same value, the same catalog.
    fn dirs(&mut self) -> [u64; 2];
    /// A lookup by name was answered with the font file at `path`: a
    /// change to it (rewritten in place, #2296) is a change to what
    /// lookups find, from now on.
    fn watch(&mut self, _path: &Path) {}
    /// The files [`Fonts::watch`] was given.
    fn watched(&self) -> Vec<PathBuf> {
        vec![]
    }
    /// Whether [`Fonts::watch`] was given `path`.
    fn is_watched(&self, _path: &Path) -> bool {
        false
    }
    /// The catalog is stale (a file it answered with changed since it read
    /// its names, #2504): the next [`Fonts::catalog`] and [`Fonts::dirs`]
    /// are of a new walk.
    fn stale(&mut self) {}
    /// [`FontCatalog::stamps_hash`] of the catalog a lookup made now would
    /// search, made again first if one of its files changed: what a lookup
    /// that found nothing depends on (#2504). `None`: not known.
    fn catalog_state(&mut self) -> Option<[u64; 2]> {
        None
    }
    /// [`Fonts::dirs`] with only `files` of the watched files: the state
    /// S0's lookups by name depend on (the files watched when it was
    /// taken, [`S0::font_files`]), which a file found later in the body
    /// leaves as it was.
    fn dirs_of(&mut self, _files: &[PathBuf]) -> [u64; 2] {
        self.dirs()
    }
}

/// The catalog made at every lookup, from the font directories as they are.
struct Unkept;

impl Fonts for Unkept {
    fn catalog(&mut self) -> Arc<FontCatalog> {
        Arc::new(FontCatalog::for_lookup())
    }
    fn dirs(&mut self) -> [u64; 2] {
        // nothing watched: never the same
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        [t, !t]
    }
}

/// [`Spec::cancel`]: newer work waits; the run stops once the page typed on
/// is out ([`Typed`]).
pub const SUPERSEDED: u8 = 1;
/// [`Spec::cancel`]: the run stops at its next poll.
pub const STOPPED: u8 = 2;

/// The most pages a run ships past the text typed, none changed, before
/// newer work may stop it (the pdfTeX engine's `incr::PROTECT_PAGES`).
const PROTECT_PAGES: usize = 3;

/// The most the checkpoints of an engine set aside whole hold
/// ([`Kept::Engine`]).
const ASIDE_BYTES: usize = 256 << 20;

/// Where the text of a compile differs from the compile's before it: until
/// a changed page is out from there, newer work does not stop the run (the
/// pdfTeX engine's `Obs::protect_edit`). Stopped at every key, the runs of a
/// page slower to typeset than the keys come showed nothing until a pause.
pub(crate) struct Typed {
    path: String,
    /// The first byte that differs.
    at: u64,
    /// A page was sent that the client did not hold.
    pub(crate) changed: bool,
    /// Pages shipped since the run read the text there.
    past: usize,
}

impl Typed {
    fn between(
        old: &HashMap<String, Arc<Vec<u8>>>,
        new: &HashMap<String, Arc<Vec<u8>>>,
    ) -> Option<Typed> {
        new.iter().find_map(|(p, n)| {
            let o = old.get(p).filter(|o| o != &n)?;
            Some(Typed {
                path: p.clone(),
                at: common_prefix(o, n) as u64,
                changed: false,
                past: 0,
            })
        })
    }
}

impl Globals {
    /// Newer work may stop the run from here on.
    pub(crate) fn typed_out(&mut self) {
        if let Some(r) = self.host.resident.as_mut() {
            r.typed = None;
        }
    }

    /// A page was shipped, `rec` the state after it: the page typed on, or
    /// far enough past it.
    pub(crate) fn typed_page(&mut self, rec: &crate::ckpt::Record) {
        let Some(t) = self.host.resident.as_mut().and_then(|r| r.typed.as_mut()) else {
            return;
        };
        if t.past == 0 {
            let open = rec.files.iter().find_map(|f| match &f.stream {
                system::Stream::In { path, offset } if *path == t.path => Some(*offset),
                _ => None,
            });
            let read = match open {
                Some(o) => o > t.at,
                // (closed since: `FileRead::closed_at`)
                None => {
                    let mut closed = false;
                    flashtex_engine::system::with_reads(0, |f| {
                        closed |= f.path == t.path && f.closed_at.is_some();
                    });
                    closed
                }
            };
            if !read {
                t.changed = false;
                return;
            }
        }
        t.past += 1;
        if t.changed || t.past >= PROTECT_PAGES {
            self.typed_out();
        }
    }
}

/// What a resident engine's run is (`Host::resident`).
pub struct Resident {
    /// Set by the host: [`SUPERSEDED`] or [`STOPPED`].
    pub cancel: Arc<AtomicU8>,
    /// Until the page typed on is out.
    pub(crate) typed: Option<Typed>,
    /// The format directory, searched first (a child's `TEXFORMATS=DIR:`).
    format_dir: Option<PathBuf>,
    /// Keep the point where the format is loaded.
    keep_point: bool,
    /// The point kept by this run, and the format file it loaded with its
    /// identity then.
    point: Option<(CheckpointId, RunState, Option<FormatFile>)>,
    /// Take S₀ (`crate::ckpt`).
    pub(crate) want_s0: bool,
    /// S₀ as this run took it, or why it could not.
    pub(crate) s0: Option<Result<Taken, String>>,
    /// Take page checkpoints (after S₀: this run's, or the one it started
    /// from).
    pub(crate) pages_on: bool,
    /// The page checkpoints this run took.
    pub(crate) pages: Vec<PageCk>,
    /// The output files the runs opened, in order (`system`'s
    /// `open_output_file`).
    pub(crate) opens: Vec<String>,
    /// The output files this run cut back or created, with what they held
    /// before (`None`: no file): a cancelled run puts them back, so that
    /// the next compile reads the `.aux` the last complete run wrote, as
    /// S₀'s key and the page checkpoints expect.
    pub(crate) guard: Vec<(String, Option<Vec<u8>>)>,
    /// A run from S₀ or a page: the last complete run's later state, for
    /// the convergence test (`crate::conv`).
    pub(crate) conv: Option<crate::conv::Old>,
    /// Retention during the run (`ckpt::thin`), when it takes page
    /// checkpoints.
    pub(crate) thinning: Option<crate::ckpt::Thinning>,
    fonts: Box<dyn Fonts>,
    /// The state of the font directories ([`Fonts::dirs`]) the catalog this
    /// run made for a lookup by name was made from, if it made one.
    pub(crate) catalog_dirs: Option<[u64; 2]>,
    /// This run checked its catalog's files after a lookup that found
    /// nothing (once a run, `crate::native`).
    pub(crate) catalog_checked: bool,
    /// The [`FontCatalog::stamps_hash`] of the catalog of this run's last
    /// lookup by name that found nothing, if one did (#2504).
    pub(crate) miss_catalog: Option<[u64; 2]>,
    /// The native fonts' faces and mappings the engine's runs share
    /// (`crate::native::cache`); none for a run that is not the engine's.
    pub(crate) loads: Option<Arc<std::sync::Mutex<crate::native::cache::LoadCache>>>,
}

impl Resident {
    /// Whether the run is to stop now.
    #[inline]
    pub(crate) fn stopping(&self) -> bool {
        let how = self.cancel.load(Ordering::Relaxed);
        how == STOPPED || how == SUPERSEDED && self.typed.is_none()
    }

    /// Keep what output file `path` holds before this run first writes it
    /// (not the PDF, which a run writes at its end, nor the log, which no
    /// run reads).
    pub(crate) fn guard_out(&mut self, path: &str) {
        let p = Path::new(path);
        let key = |p| flashtex_engine::system::out_key_of(p);
        if p.extension().is_some_and(|e| e == "pdf" || e == "log")
            || self.guard.iter().any(|(q, _)| key(q) == key(path))
        {
            return;
        }
        self.guard.push((path.to_string(), std::fs::read(p).ok()));
    }

    /// What the last complete run left in output file `path`: kept before
    /// this run first wrote it, else on the disk.
    pub(crate) fn left(&self, path: &str) -> Result<Vec<u8>, String> {
        let key = |p| flashtex_engine::system::out_key_of(p);
        match self.guard.iter().find(|(p, _)| key(p) == key(path)) {
            Some((_, Some(d))) => Ok(d.clone()),
            Some((_, None)) => Err(format!("{path}: the old run left no such file")),
            None => std::fs::read(path).map_err(|e| format!("{path}: {e}")),
        }
    }

    /// The point after the format load this run took, if any.
    pub(crate) fn point(&self) -> Option<CheckpointId> {
        self.point.as_ref().map(|p| p.0)
    }

    /// The fonts' catalog for a lookup by name, and the state of the font
    /// directories it is made from kept ([`Resident::catalog_dirs`]).
    pub(crate) fn font_catalog(&mut self) -> Arc<FontCatalog> {
        // (the directories first: one that changes in between leaves the
        // older state recorded, which the next run finds changed)
        let dirs = self.fonts.dirs();
        let c = self.fonts.catalog();
        self.catalog_dirs = Some(dirs);
        c
    }

    /// [`Resident::font_catalog`] after the kept catalog was found stale
    /// (#2504): made anew.
    pub(crate) fn font_catalog_again(&mut self) -> Arc<FontCatalog> {
        self.fonts.stale();
        self.font_catalog()
    }

    /// A lookup by name found the font file at `path` ([`Fonts::watch`]).
    /// When nothing changed since this run's catalog was made, the state
    /// recorded for it ([`Resident::catalog_dirs`]) becomes the one with
    /// the file watched: else the next run would find the state changed
    /// and not restore S0 or a page for nothing.
    pub(crate) fn font_found(&mut self, path: &Path) {
        // (a file already watched changes nothing: no check)
        if self.fonts.is_watched(path) {
            return;
        }
        let before = self.fonts.dirs();
        self.fonts.watch(path);
        if self.catalog_dirs == Some(before) {
            self.catalog_dirs = Some(self.fonts.dirs());
        }
    }

    /// What S0 taken now keeps of the fonts ([`S0::font_dirs`],
    /// [`S0::font_files`]): the font files watched now, and the state of
    /// the directories and of those files; but the state this run's
    /// catalog was made from when something changed since (the catalog's
    /// lookups were made from that).
    pub(crate) fn s0_fonts(&mut self) -> ([u64; 2], Vec<String>, Option<[u64; 2]>) {
        let files = self.fonts.watched();
        let now = self.fonts.dirs();
        let d = match self.catalog_dirs {
            Some(c) if c != now => c,
            _ => self.fonts.dirs_of(&files),
        };
        let files = files
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        (d, files, self.miss_catalog)
    }
}

impl Globals {
    /// `changes/resident.ch`: the format is loaded and closed. A resident
    /// engine's run that is to keep the point takes a checkpoint here.
    pub fn flashtex_format_ready(&mut self) {
        if !self.host.resident.as_ref().is_some_and(|r| r.keep_point) {
            return;
        }
        let id = self.checkpoint();
        let st = RunState::of(self);
        // the format just loaded (`input_path` keeps the path it opened)
        let fmt = self
            .host
            .full_name_of_file
            .clone()
            .and_then(|p| Ident::of(&p).map(|i| (p, i)));
        if let Some(r) = self.host.resident.as_mut() {
            r.point = Some((id, st, fmt));
        }
    }

    /// `changes/resident.ch`: between two commands and at each macro call.
    #[inline]
    pub fn flashtex_poll(&mut self) {
        self.resident_poll();
    }

    /// A resident engine's run stops here (unwinds with [`Cancelled`]) when
    /// its host asked it to.
    #[inline]
    pub fn resident_poll(&mut self) {
        if self.host.resident.as_ref().is_some_and(|r| r.stopping()) {
            std::panic::resume_unwind(Box::new(Cancelled));
        }
    }

    /// A format a resident engine's run finds in its format directory.
    pub(crate) fn resident_format(&self, format: Format, name: &str) -> Option<String> {
        if format != Format::Fmt || name.contains('/') {
            return None;
        }
        let dir = self.host.resident.as_ref()?.format_dir.as_ref()?;
        let p = dir.join(name);
        p.is_file().then(|| p.to_string_lossy().into_owned())
    }
}

/// The format file a run loaded, and its identity then.
type FormatFile = (String, Ident);

/// A file's identity: size, modification and status-change times, inode,
/// device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ident(u64, i128, i128, u64, u64);

impl flashtex_engine::persist::Codec for Ident {
    fn enc(&self, w: &mut Vec<u8>) {
        self.0.enc(w);
        (self.1 as u128 as u64, (self.1 as u128 >> 64) as u64).enc(w);
        (self.2 as u128 as u64, (self.2 as u128 >> 64) as u64).enc(w);
        self.3.enc(w);
        self.4.enc(w);
    }
    fn dec(r: &mut flashtex_engine::persist::Reader) -> Result<Self, String> {
        let i128_of = |(lo, hi): (u64, u64)| ((hi as u128) << 64 | lo as u128) as i128;
        Ok(Ident(
            u64::dec(r)?,
            i128_of(<(u64, u64)>::dec(r)?),
            i128_of(<(u64, u64)>::dec(r)?),
            u64::dec(r)?,
            u64::dec(r)?,
        ))
    }
}

impl Ident {
    fn of(path: &str) -> Option<Ident> {
        let m = std::fs::metadata(path).ok()?;
        let s = flashtex_engine::os::file_stat(&m);
        Some(Ident(s.size, s.mtime_ns, s.ctime_ns, s.ino, s.dev))
    }
}

/// What the state after the format load depends on: the command line as
/// configured (`flashtex_engine::system::run`, which includes the main
/// file's `%&` line), the first line, the directory and the format file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PointKey {
    run: String,
    first_line: Option<Vec<u8>>,
    no_pdf: bool,
    root: PathBuf,
    format_dir: Option<PathBuf>,
}

impl PointKey {
    /// The key and `format` as a persisted S₀ keeps them.
    fn enc(&self, format: &Option<FormatFile>) -> Vec<u8> {
        use flashtex_engine::persist::Codec;
        let mut w = vec![];
        self.run.enc(&mut w);
        self.first_line.enc(&mut w);
        self.no_pdf.enc(&mut w);
        self.root.to_string_lossy().into_owned().enc(&mut w);
        self.format_dir
            .as_ref()
            .map(|d| d.to_string_lossy().into_owned())
            .enc(&mut w);
        format.enc(&mut w);
        w
    }

    fn dec(b: &[u8]) -> Result<(PointKey, Option<FormatFile>), String> {
        use flashtex_engine::persist::Codec;
        let r = &mut flashtex_engine::persist::Reader::new(b);
        Ok((
            PointKey {
                run: String::dec(r)?,
                first_line: Codec::dec(r)?,
                no_pdf: bool::dec(r)?,
                root: PathBuf::from(String::dec(r)?),
                format_dir: Option::<String>::dec(r)?.map(PathBuf::from),
            },
            Codec::dec(r)?,
        ))
    }
}

struct Point {
    key: PointKey,
    id: CheckpointId,
    state: RunState,
    format: Option<FormatFile>,
}

impl Point {
    /// The format file is the one a run would load now, unchanged.
    fn format_holds(&self) -> bool {
        format_holds(&self.key, &self.format)
    }
}

/// The format file `format` is the one a run of `key` would load now,
/// unchanged.
fn format_holds(key: &PointKey, format: &Option<FormatFile>) -> bool {
    {
        let Some((path, id)) = format else {
            return false;
        };
        // found in the format directory then: still there; found on the
        // default path: none in the format directory now
        if let Some(dir) = &key.format_dir {
            let name = Path::new(path).file_name();
            let in_dir = name.map(|n| dir.join(n));
            match &in_dir {
                Some(p) if p.to_string_lossy() == path.as_str() => {}
                Some(p) if p.is_file() => return false,
                _ => {}
            }
        }
        Ident::of(path).is_some_and(|now| now == *id)
    }
}

/// One run's request.
pub struct Spec {
    /// The command line, as xelatex would be run (`argv[0]` is `xelatex`).
    pub argv: Vec<String>,
    /// The working directory.
    pub root: PathBuf,
    /// The format directory, searched first (`None`: the default path).
    pub format_dir: Option<PathBuf>,
    /// Where the display list goes (`None`: no display list).
    pub dl: Option<Box<dyn Write + Send>>,
    /// The font formats whose programs travel in the display list (`None`:
    /// all).
    pub font_formats: Option<HashSet<String>>,
    /// The host sets it to stop the run ([`SUPERSEDED`], [`STOPPED`]).
    pub cancel: Arc<AtomicU8>,
    /// The compile's first pass: the one that shows what was typed.
    pub first_pass: bool,
    /// How much of the checkpoints is kept (the connection's performance
    /// mode: Low Memory's budget is tight).
    pub retention: crate::ckpt::Retention,
    /// A preview: the PDF's streams are stored, not compressed.
    pub preview: bool,
    /// The document's persisted S₀ (`crate::s0file`): a run with no kept
    /// state for its command starts from it when it holds.
    pub s0_file: Option<PathBuf>,
    /// What an incremental client holds (`crate::out::FrameDigests`): the
    /// run sends only the page and form frames it does not.
    pub held: Option<crate::out::HeldFrames>,
}

/// Where a run started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Start {
    /// From the start: `initialize`, the format's undump.
    #[default]
    Fresh,
    /// From the state after the format load.
    Format,
    /// From S₀: the document's body only.
    S0,
    /// From the page checkpoint after this many pages.
    Page(usize),
}

impl Start {
    pub fn name(self) -> &'static str {
        match self {
            Start::Fresh => "fresh",
            Start::Format => "format",
            Start::S0 => "s0",
            Start::Page(_) => "page",
        }
    }

    /// The run continues an earlier run's document: from S₀ or a page.
    fn in_body(self) -> bool {
        matches!(self, Start::S0 | Start::Page(_))
    }
}

/// How a run ended.
#[derive(Debug, Default)]
pub struct Report {
    /// The exit status (`None`: the run failed: see `failure`).
    pub exit_code: Option<i32>,
    /// The host asked the run to stop.
    pub cancelled: bool,
    /// The run broke off (an engine panic or the host's failure to set it
    /// up): its message.
    pub failure: Option<String>,
    /// The engine thread itself died (a panic outside the engine's run,
    /// `host::inproc`): the host is to exit after the compile's `DONE`.
    pub fatal: bool,
    /// What the run wrote to its terminal.
    pub terminal: Vec<u8>,
    /// The diagnostics side channel's notes of the run (`crate::diag`),
    /// at their offsets in `terminal`.
    pub notes: Vec<Arc<flashtex_engine::diag::Note>>,
    /// The places (file, line) of the source map's spans that `notes`
    /// name (a box's first and last character).
    pub note_spans: HashMap<u32, (String, u32)>,
    /// The output's reports (`FlashTeX output: ...`).
    pub reports: Vec<String>,
    /// Where the run started.
    pub start: Start,
    /// Why S₀ was not used (`start` is not S₀ though one was kept), or why
    /// the run took none.
    pub s0_note: Option<String>,
    /// How long deciding where to start took (S₀'s key check, the changed
    /// files and the restart page).
    pub check_ms: f64,
    /// A run from a page checkpoint: the pages before it, not re-typeset.
    pub restart_page: Option<usize>,
    /// The run only checked that a checkpoint nearer the edit stands
    /// ([`Verified`]) and was undone: the next one, asked for as this one
    /// was, starts there. Or it left an earlier edit out
    /// ([`Engine::hold_back`]), which the next one takes up.
    pub run_again: bool,
    /// The run went on from a state that had read files the runs themselves
    /// wrote (an `.aux`) as they were before the last one wrote them
    /// ([`Engine::rewritten`]): another pass is due, whatever this one wrote.
    pub older_inputs: bool,
    /// A size read of a file typed in since is out of date
    /// ([`Engine::old_sizes`]): another pass is due, to look at what it made.
    pub old_sizes: bool,
}

/// The last complete run, while a pass from the format point goes on that is
/// to read what it wrote (`Engine::start_for`): stopped, the pass puts it
/// back. Without it a key typed during that pass had no page to go on from.
struct Aside {
    kept: Kept,
    s0: Option<S0>,
    pages: Vec<PageCk>,
    /// Its log, which `Resident::guard_out` leaves out.
    logs: Vec<(String, Vec<u8>)>,
}

impl Aside {
    /// The engine set aside, where it is one.
    fn engine(&mut self) -> Option<&mut Box<Globals>> {
        match &mut self.kept {
            Kept::Engine(e) => e.g.as_mut(),
            Kept::Branch(_) => None,
        }
    }
}

/// What the last complete run's state is kept in while another goes on.
enum Kept {
    /// A branch of the same engine.
    Branch(flashtex_engine::arena::Branch),
    /// The engine itself, one that went on from a persisted S₀: it has no
    /// point after the format load to start the pass from, which has an
    /// engine of its own.
    Engine(Box<Whole>),
}

/// An engine, and what goes by its checkpoints.
struct Whole {
    g: Option<Box<Globals>>,
    opened: Option<(PointKey, Option<FormatFile>)>,
    s0_saved: Option<CheckpointId>,
    pending_save: Option<PendingSave>,
    regs: Arc<crate::regtrack::Log>,
    lines: Arc<Vec<flashtex_engine::lineshift::LineRead>>,
    eqtb_pointers: HashMap<CheckpointId, (Arc<Vec<i32>>, Arc<crate::iso::Bodies>)>,
    named_dirs: Option<[u64; 2]>,
    named_catalog: Option<[u64; 2]>,
    stopped_files: Vec<(String, Vec<u8>)>,
}

/// How many digits a file's size has.
fn digits(size: usize) -> u32 {
    size.checked_ilog10().unwrap_or(0) + 1
}

/// The logs open at `pages`, as they are.
fn logs(pages: &[PageCk]) -> Vec<(String, Vec<u8>)> {
    let open = pages.last().map_or(vec![], |c| open_outputs(&c.rec));
    let log = open
        .into_iter()
        .filter(|p| Path::new(p).extension().is_some_and(|e| e == "log"));
    log.filter_map(|p| Some((p.to_string(), std::fs::read(&p).ok()?)))
        .collect()
}

/// A run from before a changed file's first read came to a page checkpoint
/// of the last complete run in that run's state, with the files as they are
/// now ([`Engine::nearer`]): what was read of them by then makes no
/// difference, and a checkpoint after it stands as one that had read none of
/// it does.
struct Verified {
    at: CheckpointId,
    /// The user's files that run was given.
    texts: HashMap<String, Arc<Vec<u8>>>,
}

/// What a run typed in may do about the reads of the edited file before the
/// text typed in ([`Engine::nearer`]).
enum Before {
    /// Compare at this page checkpoint, and go on from nearer the edit at
    /// once if they make no difference (`true`), else only note it.
    Compare(usize, bool),
    /// A comparison has shown for this file that they make none: go on from
    /// here, and look again in the next pass.
    Later(usize),
}

/// A resident engine: the engine kept between runs, the point where its
/// format is loaded, S₀, and the page checkpoints after it.
pub struct Engine {
    g: Option<Box<Globals>>,
    point: Option<Point>,
    s0: Option<S0>,
    /// The page checkpoints after S₀, in page order.
    pages: Vec<PageCk>,
    /// The last run's read journal (its prefix up to where the run
    /// started is the earlier runs'), with the user's files' contents.
    journal: Option<ReadLog>,
    /// The last run's register log (`crate::regtrack`), as `journal`: the
    /// page checkpoints' `regs` count into it.
    regs: Arc<crate::regtrack::Log>,
    /// Its line numbers read and printed (`crate::lineshift`).
    lines: Arc<Vec<flashtex_engine::lineshift::LineRead>>,
    /// The output files the runs opened, in order (as `journal`).
    opens: Vec<String>,
    /// Beside each: what that instance of the file held when the run opened
    /// it again (the pdfTeX engine's `system::instances_at`, whose list of
    /// opens is this one while a run goes on).
    instances: Vec<Option<Instance>>,
    /// The user's input files as the last run read them.
    texts: HashMap<String, Arc<Vec<u8>>>,
    /// Those as the last compile was given them, cancelled or not (where
    /// the user types: [`Typed`]).
    asked: HashMap<String, Arc<Vec<u8>>>,
    /// For the next run alone.
    verified: Option<Verified>,
    /// The files whose size, read before their text (LaTeX's `\\input`), was
    /// seen to make no difference, with that size's digits; and those where
    /// it did, for good.
    sizes_pass: HashMap<String, u32>,
    sizes_fail: HashSet<String>,
    /// The last run asked for another at once ([`Report::run_again`]).
    ran_again: bool,
    /// The checkpoints are those of a run that was cancelled and had no
    /// complete one to leave: what it had written of its output files. (On
    /// the disk they are as the last complete run left them, for a run that
    /// reads them; one that goes on from a checkpoint needs these.)
    stopped_files: Vec<(String, Vec<u8>)>,
    /// The last run's terminal: a page checkpoint keeps its length only.
    terminal: Vec<u8>,
    /// The last run's notes (`crate::diag`), as `terminal`.
    notes: Vec<Arc<flashtex_engine::diag::Note>>,
    /// The session's clock (DESIGN.md §4.5).
    pub clock: (i64, i32),
    fonts: Option<Box<dyn Fonts>>,
    /// Keep and use the point after the format load (`FLASHTEX_UNICODE_FORMAT_POINT=0`
    /// turns it off: every run loads the format).
    pub keep_point: bool,
    /// Take and use S₀ (`FLASHTEX_UNICODE_S0=0` turns it off).
    pub keep_s0: bool,
    /// Take and use page checkpoints (`FLASHTEX_UNICODE_PAGES=0` turns them
    /// off).
    pub keep_pages: bool,
    /// The output's font map index and font programs, kept across runs.
    font_cache: Arc<crate::out::fonts::FontCache>,
    /// The native fonts' faces and mappings, kept across runs
    /// (`crate::native::cache`).
    loads: Arc<std::sync::Mutex<crate::native::cache::LoadCache>>,
    /// The convergence test's (`crate::conv`): the last complete run's
    /// pages (kept with `FLASHTEX_UNICODE_CONV_DEBUG` only, to check its
    /// claims), and the `eqtb` pointer entries of each checkpoint restored.
    last_pages: Vec<Arc<crate::out::doc::Built>>,
    eqtb_pointers: HashMap<CheckpointId, (Arc<Vec<i32>>, Arc<crate::iso::Bodies>)>,
    /// Where the user edits (the retention's cursor, `ckpt::thin`): the
    /// pages before the last restart point of a run in the body.
    cursor: usize,
    /// S₀ opened from its file (`crate::s0file`): the command and format it
    /// stands for, in place of a point after the format load.
    opened: Option<(PointKey, Option<FormatFile>)>,
    /// The S₀ already in its file (saved or opened).
    s0_saved: Option<CheckpointId>,
    /// The S₀ bases this engine has opened an S₀ against or saved one
    /// against (`crate::s0file`): never collected by its saves.
    bases_in_use: Vec<PathBuf>,
    /// The S₀ writers still running.
    writers: Vec<std::thread::JoinHandle<()>>,
    /// The last run was in Low Memory: S₀ is written on the engine thread,
    /// from the engine (no copy of it).
    lean_save: bool,
    /// A save of S₀ asked for and not made yet ([`Engine::save_s0`],
    /// [`Engine::save_pending`]).
    pending_save: Option<PendingSave>,
    /// A fresh run's zero pages are still to be given back
    /// ([`Engine::release_zero_pages`]).
    zero_pages_due: bool,
    /// The state of the font directories ([`Fonts::dirs`]) that the
    /// catalog of the page checkpoints' lookups by name was made from,
    /// when a lookup was made after S₀ (S₀'s key watches the directories
    /// only for one made before it, [`S0::font_dirs`]): a font installed
    /// or removed since changes what those lookups find, so no page
    /// checkpoint is restored then, and a run from S₀ looks them up again.
    named_dirs: Option<[u64; 2]>,
    /// The catalog a page checkpoint's lookup by name that found nothing
    /// was made from (`Resident::miss_catalog`), when one was made after
    /// S0: a font file changed since changes what it would find (#2504).
    named_catalog: Option<[u64; 2]>,
}

/// A save of S₀ asked for after a compile's DONE: what it writes, taken
/// then, so that a save made later (when the engine is idle, after other
/// runs) writes the bytes it would have written then. The chunks' words
/// are S₀'s (and the format point's) whenever they are read: both are
/// checkpoints.
struct PendingSave {
    id: CheckpointId,
    path: PathBuf,
    root: PathBuf,
    meta: crate::s0file::Meta,
    base: Option<crate::s0file::BaseSpec>,
    touched: Vec<u64>,
    lean: bool,
    asked: std::time::Instant,
}

/// Resets every file of the engine: closed, as at the start of a run.
struct CloseFiles;

/// The user's files as a run ahead of an edit reads them, and the lines
/// that edit moves ([`Engine::hold_back`]).
type Ahead = (HashMap<String, Arc<Vec<u8>>>, Option<(String, u32, i32)>);

/// The files open for output at `rec`, by `out_key`.
fn open_outputs(rec: &crate::ckpt::Record) -> Vec<String> {
    let files = rec.files.iter().filter_map(|f| match &f.stream {
        crate::system::Stream::Out { path, .. } => Some(path),
        _ => None,
    });
    files.map(|p| flashtex_engine::system::out_key(p)).collect()
}

impl FileVisit for CloseFiles {
    fn alpha(&mut self, f: &mut AlphaFile) {
        *f = AlphaFile::default();
    }
    fn byte(&mut self, f: &mut ByteFile) {
        *f = ByteFile::default();
    }
    fn word(&mut self, f: &mut WordFile) {
        *f = WordFile::default();
    }
}

fn env_on(name: &str) -> bool {
    std::env::var(name).map_or(true, |v| v != "0")
}

/// The journal `j` cut to its first `n` (files, lookups, outputs), to go on
/// recording into (the pdfTeX engine's `incr::truncate_journal`): the
/// lookups' directories have no signature, so the next check makes them
/// again.
fn truncate_journal(j: &ReadLog, n: (usize, usize, usize)) -> ReadLog {
    let mut out = ReadLog::keeping_content();
    out.files = j.files[..n.0.min(j.files.len())].to_vec().into();
    out.lookups = j.lookups[..n.1.min(j.lookups.len())].to_vec().into();
    out.outputs = j.outputs[..n.2.min(j.outputs.len())].to_vec();
    out.barriers = j.barriers.clone();
    out.dirs = j
        .dirs
        .iter()
        .map(|(d, _)| (d.clone(), StatSig::default()))
        .collect();
    out
}

/// The length of the common prefix of `a` and `b`.
fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    const BLOCK: usize = 256;
    let n = a.len().min(b.len());
    let mut i = 0;
    while i + BLOCK <= n && a[i..i + BLOCK] == b[i..i + BLOCK] {
        i += BLOCK;
    }
    i + a[i..n]
        .iter()
        .zip(&b[i..n])
        .take_while(|(x, y)| x == y)
        .count()
}

/// What changed since the last run, of what its document's body read: each
/// changed file with the first byte that differs (for the user's files,
/// whose contents are kept; `None`: somewhere), and the first lookup (by its
/// index in the journal) that finds something else now.
struct Changes {
    files: HashMap<String, Option<u64>>,
    lookup: Option<usize>,
    /// Those of `files` that are as the last run read them, but for a size
    /// read before ([`Engine::old_sizes`]).
    sizes: HashSet<String>,
}

impl Engine {
    /// A resident engine whose session clock is `clock` (`None`: now) and
    /// whose runs get the fonts' catalog from `fonts` (`None`: made at every
    /// lookup).
    pub fn new(clock: Option<(i64, i32)>, fonts: Option<Box<dyn Fonts>>) -> Engine {
        let clock = clock.unwrap_or_else(|| {
            let d = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            (d.as_secs() as i64, d.subsec_micros() as i32)
        });
        Engine {
            g: None,
            point: None,
            s0: None,
            pages: vec![],
            journal: None,
            regs: Arc::default(),
            lines: Arc::default(),
            opens: vec![],
            instances: vec![],
            texts: HashMap::new(),
            asked: HashMap::new(),
            verified: None,
            sizes_pass: HashMap::new(),
            sizes_fail: HashSet::new(),
            ran_again: false,
            stopped_files: vec![],
            terminal: vec![],
            notes: vec![],
            clock,
            fonts,
            keep_point: env_on("FLASHTEX_UNICODE_FORMAT_POINT"),
            keep_s0: env_on("FLASHTEX_UNICODE_S0"),
            keep_pages: env_on("FLASHTEX_UNICODE_PAGES"),
            font_cache: Arc::default(),
            loads: Arc::default(),
            last_pages: vec![],
            eqtb_pointers: HashMap::new(),
            cursor: 0,
            opened: None,
            s0_saved: None,
            bases_in_use: vec![],
            writers: vec![],
            lean_save: false,
            pending_save: None,
            zero_pages_due: false,
            named_dirs: None,
            named_catalog: None,
        }
    }

    /// Wait for the S₀ writers (a host about to end).
    pub fn flush_writes(&mut self) {
        for w in self.writers.drain(..) {
            let _ = w.join();
        }
    }

    /// The engine and what goes by its checkpoints ([`Kept::Engine`]).
    fn take_engine(&mut self) -> Whole {
        Whole {
            g: self.g.take(),
            opened: self.opened.take(),
            s0_saved: self.s0_saved.take(),
            pending_save: self.pending_save.take(),
            regs: std::mem::take(&mut self.regs),
            lines: std::mem::take(&mut self.lines),
            eqtb_pointers: std::mem::take(&mut self.eqtb_pointers),
            named_dirs: self.named_dirs.take(),
            named_catalog: self.named_catalog.take(),
            stopped_files: std::mem::take(&mut self.stopped_files),
        }
    }

    /// Put `e` back in place of the engine.
    fn put_engine(&mut self, e: Whole) {
        self.point = None;
        self.g = e.g;
        self.opened = e.opened;
        self.s0_saved = e.s0_saved;
        self.pending_save = e.pending_save;
        self.regs = e.regs;
        self.lines = e.lines;
        self.eqtb_pointers = e.eqtb_pointers;
        self.named_dirs = e.named_dirs;
        self.named_catalog = e.named_catalog;
        self.stopped_files = e.stopped_files;
    }

    /// Forget the engine, its point, S₀ and the pages (memory back; the
    /// next run starts from the start).
    pub fn clear(&mut self) {
        self.pending_save = None;
        self.pages.clear();
        self.stopped_files.clear();
        self.s0 = None;
        self.point = None;
        self.opened = None;
        self.s0_saved = None;
        self.journal = None;
        self.regs = Arc::default();
        self.lines = Arc::default();
        self.opens.clear();
        self.instances.clear();
        // (a new engine's checkpoint ids start again: what was kept by
        // them is another engine's)
        self.eqtb_pointers.clear();
        self.g = None;
        self.named_dirs = None;
        self.named_catalog = None;
    }

    /// Open the document's persisted S₀ at `path` (`crate::s0file`) for a
    /// run of `key` (first line `line`), in place of what the engine kept:
    /// it must be for the same command, directory and unchanged format, its
    /// key must hold (what the run read before S₀, the clock, the first
    /// line, the arm-window reads), the font directories must be as they
    /// were, and every font and mapping file its objects are made from.
    /// The note to report.
    fn open_s0(
        &mut self,
        path: &Path,
        key: &PointKey,
        line: &[u8],
        dl_on: bool,
    ) -> Result<String, String> {
        let t = std::time::Instant::now();
        let pinned = flashtex_engine::host::pin_clock_from_env();
        let fonts = std::cell::RefCell::new(self.fonts.take());
        let mut found = None;
        let r = crate::s0file::open(
            &path.to_string_lossy(),
            &mut |m| {
                // (the font files S0's lookups by name were answered with
                // are watched from now on, whether S0 is taken or not: one
                // rewritten while the document was closed changes the
                // state, and a run that does not take S0 and no longer
                // finds the font keeps the file in its own S0, #2296)
                let files: Vec<PathBuf> = m.font_files.iter().map(PathBuf::from).collect();
                if let Some(f) = fonts.borrow_mut().as_mut() {
                    for p in &files {
                        f.watch(p);
                    }
                }
                let (k, f) = PointKey::dec(&m.point)?;
                if k != *key {
                    return Err("it is for another command line or directory".into());
                }
                if !format_holds(&k, &f) {
                    return Err("the format file changed".into());
                }
                if pinned.is_some_and(|c| c != m.key.clock) {
                    return Err("the pinned clock is another".into());
                }
                if m.dl_on != dl_on {
                    return Err(
                        "the display list's source map is made in one run, not the other".into(),
                    );
                }
                // (the environment and kpathsea's configuration files: the
                // point key holds the switches, not those; #2058)
                m.key.check_config()?;
                m.key.check(m.key.clock, line)?;
                m.key.check_arm()?;
                if let Some(d) = m.font_dirs {
                    let now = fonts.borrow_mut().as_mut().map(|f| f.dirs_of(&files));
                    match now {
                        Some(now) if now == d => {
                            if let Some(h) = m.font_catalog {
                                let c = fonts.borrow_mut().as_mut().and_then(|f| f.catalog_state());
                                if c != Some(h) {
                                    return Err("a font file changed".into());
                                }
                            }
                        }
                        Some(_) => return Err("the font directories changed".into()),
                        None => return Err("the font directories are not watched".into()),
                    }
                }
                found = Some((k, f));
                Ok(())
            },
            &mut || match fonts.borrow_mut().as_mut() {
                Some(f) => f.catalog(),
                None => Arc::new(FontCatalog::system_cached(None)),
            },
        );
        self.fonts = fonts.into_inner();
        let o = r?;
        let (mapped_pages, base_pages) = (o.mapped_pages, o.base_pages);
        if let Some(b) = &o.base {
            if !self.bases_in_use.contains(b) {
                self.bases_in_use.push(b.clone());
            }
        }
        let (k, f) = found.ok_or("not checked")?;
        self.clear();
        let m = o.meta;
        self.clock = m.key.clock;
        self.opens = m.opens;
        self.texts = m.texts.into_iter().map(|(p, b)| (p, Arc::new(b))).collect();
        self.s0 = Some(S0 {
            id: o.id,
            rec: m.rec,
            key: m.key,
            font_dirs: m.font_dirs,
            font_files: m.font_files,
            font_catalog: m.font_catalog,
            reads: (0, 0, 0),
            opens: self.opens.len(),
            dl_on: m.dl_on,
        });
        self.s0_saved = Some(o.id);
        self.opened = Some((k, f));
        self.g = Some(o.g);
        Ok(format!(
            "S0 opened from {} in {:.1} ms ({} pages mapped, {} of them from its base)",
            path.display(),
            t.elapsed().as_secs_f64() * 1e3,
            mapped_pages,
            base_pages
        ))
    }

    /// Ask for S₀ to be persisted to `path` (`crate::s0file`) if it is not
    /// there yet. What the file holds besides the word space is taken now
    /// (the key, the record, the texts read, the base it is a delta against,
    /// the chunks written so far); the copy of S₀'s chunks, the bulk of the
    /// work, is made by [`Engine::save_pending`] when no run waits, so that
    /// a keystroke right after a cold compile does not wait for it. The note
    /// to report.
    pub fn save_s0(&mut self, path: &Path, root: &Path) -> Result<Option<String>, String> {
        let Some(s0) = self.s0.as_ref() else {
            return Ok(None);
        };
        if self.s0_saved == Some(s0.id) {
            return Ok(None);
        }
        // (asked for again by a later compile: the first ask's record
        // stands, its texts and chunks are S₀'s time's)
        if self.pending_save.as_ref().is_some_and(|p| p.id == s0.id) {
            return Ok(None);
        }
        let (k, f) = match (&self.point, &self.opened) {
            (Some(p), _) => (p.key.clone(), p.format.clone()),
            (None, Some(o)) => o.clone(),
            _ => return Ok(None),
        };
        // the base S₀ is a delta against: the state after this format's
        // load (`crate::s0file`), made from the point if there is none yet
        let base = match (&f, path.parent()) {
            (Some(ff), Some(dir)) => {
                use flashtex_engine::persist::Codec;
                let mut format = vec![];
                ff.enc(&mut format);
                Some(crate::s0file::BaseSpec {
                    dir: dir.to_path_buf(),
                    format,
                    point: self.point.as_ref().map(|p| p.id),
                })
            }
            _ => None,
        };
        // (the engine's document is still this one: another document's
        // run may have come between its compile and this save)
        if k.root != root {
            return Ok(None);
        }
        let Some(g) = self.g.as_ref() else {
            return Ok(None);
        };
        let open = s0.rec.files.iter().filter_map(|f| match &f.stream {
            crate::system::Stream::In { path, .. } => Some(path),
            _ => None,
        });
        // (and those it read before S₀ that the runs write, beamer's `.nav`:
        // `rewritten` tells one of them by its text)
        let outputs: HashSet<String> = (self.opens.iter())
            .map(|p| flashtex_engine::system::out_key(p))
            .collect();
        let written = (s0.key.files.iter()).filter(|(p, hash, _)| {
            outputs.contains(&flashtex_engine::system::out_key(p))
                && (self.texts.get(p))
                    .is_some_and(|t| flashtex_engine::persist::hash128(t) == *hash)
        });
        let texts: std::collections::BTreeMap<String, Vec<u8>> = open
            .chain(written.map(|f| &f.0))
            .filter_map(|p| Some((p.clone(), self.texts.get(p)?.to_vec())))
            .collect();
        let texts = texts.into_iter().collect();
        let meta = crate::s0file::Meta {
            point: k.enc(&f),
            key: s0.key.clone(),
            font_dirs: s0.font_dirs,
            font_files: s0.font_files.clone(),
            font_catalog: s0.font_catalog,
            dl_on: s0.dl_on,
            rec: s0.rec.clone(),
            opens: self.opens[..s0.opens.min(self.opens.len())].to_vec(),
            texts,
        };
        if let Some(b) = base.as_ref().map(|b| crate::s0file::base_path(b, g)) {
            if !self.bases_in_use.contains(&b) {
                self.bases_in_use.push(b);
            }
        }
        self.pending_save = Some(PendingSave {
            id: s0.id,
            path: path.to_path_buf(),
            root: root.to_path_buf(),
            meta,
            base,
            touched: crate::s0file::touched(g),
            lean: self.lean_save,
            asked: std::time::Instant::now(),
        });
        Ok(None)
    }

    /// A save of S₀ is asked for and not made yet.
    pub fn has_pending_save(&self) -> bool {
        self.pending_save.is_some()
    }

    /// Whether a fresh run's zero pages wait to be given back
    /// ([`Engine::release_zero_pages`]).
    pub fn zero_pages_due(&self) -> bool {
        self.zero_pages_due
    }

    /// Give back the pages a fresh run left all zero (`initialize` cleared
    /// them and the format left them empty; the pdfTeX engine's host gives
    /// them back at its idle trim; 77 MB of 277 on a fontspec book, in
    /// 14 ms). The host calls it when the engine is idle, after the S₀
    /// save the run asked for: the save reads every chunk the run wrote,
    /// and on macOS a read of a page given back maps a fresh zeroed page
    /// into the process again (lane mem-1: the save of a 44-page xeCJK
    /// report brought 80 MB back, 224 -> 301 MB, to the host's end).
    pub fn release_zero_pages(&mut self) {
        self.zero_pages_due = false;
        if let Some(g) = self.g.as_mut() {
            let n = g.arena.release_zero_pages();
            if std::env::var_os("FLASHTEX_UNICODE_MEMSTAT").is_some() {
                eprintln!("[memstat] zero pages given back: {n}");
            }
        }
    }

    /// Make the save [`Engine::save_s0`] asked for: the engine thread takes
    /// S₀ out of the engine (or, in Low Memory, writes it from the engine),
    /// a thread of its own writes the copy (through a temporary file and a
    /// rename). It is dropped if the engine no longer holds that S₀ for
    /// that document (a later run took another, or another document's run
    /// came). When `stop` says so (a run is waiting), the save stops,
    /// leaving nothing, and stays asked for. The note to report.
    pub fn save_pending(&mut self, stop: &dyn Fn() -> bool) -> Result<Option<String>, String> {
        let Some(p) = self.pending_save.take() else {
            return Ok(None);
        };
        let same = self.s0.as_ref().is_some_and(|s0| s0.id == p.id) && self.s0_saved != Some(p.id);
        let root_now = match (&self.point, &self.opened) {
            (Some(pt), _) => Some(pt.key.root.clone()),
            (None, Some(o)) => Some(o.0.root.clone()),
            _ => None,
        };
        if !same || root_now.as_deref() != Some(p.root.as_path()) {
            return Ok(None);
        }
        // (the paths it read are relative to its directory)
        if std::env::set_current_dir(&p.root).is_err() {
            return Ok(None);
        }
        let Some(g) = self.g.as_mut() else {
            return Ok(None);
        };
        let t = std::time::Instant::now();
        let waited_ms = p.asked.elapsed().as_secs_f64() * 1e3;
        // after the save, the bases no S₀ in the cache refers to any more
        // (old formats and engine builds) go
        let collect = {
            let dir = p.path.parent().map(Path::to_path_buf);
            let keep = self.bases_in_use.clone();
            move || {
                if let Some(d) = dir {
                    for b in crate::s0file::collect_bases(&d, &keep, crate::s0file::BASE_GRACE) {
                        eprintln!(
                            "flashtex-host-unicode: {{\"collected_s0_base\":{:?}}}",
                            b.display().to_string()
                        );
                    }
                }
            }
        };
        let stopped = |t: std::time::Instant| {
            eprintln!(
                "flashtex-host-unicode: the S0 save stopped for a request ({:.1} ms in)",
                t.elapsed().as_secs_f64() * 1e3
            );
        };
        if p.lean {
            // (Low Memory: no copy of the chunks; written here)
            if let Some(d) = p.path.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            let Some(bytes) = crate::s0file::write_in_place(
                g,
                p.id,
                &p.meta,
                &p.path.to_string_lossy(),
                p.base.as_ref(),
                &p.touched,
                stop,
            )?
            else {
                stopped(t);
                self.pending_save = Some(p);
                return Ok(None);
            };
            self.s0_saved = Some(p.id);
            eprintln!(
                "flashtex-host-unicode: {{\"saved_s0\":{:?},\"bytes\":{bytes},\"engine_ms\":{:.1},\"after_ms\":{waited_ms:.1},\"in_place\":true}}",
                p.path.display().to_string(),
                t.elapsed().as_secs_f64() * 1e3
            );
            collect();
            return Ok(None);
        }
        let Some(image) =
            crate::s0file::prepare(g, p.id, &p.meta, p.base.as_ref(), &p.touched, stop)?
        else {
            stopped(t);
            self.pending_save = Some(p);
            return Ok(None);
        };
        self.s0_saved = Some(p.id);
        let prepare_ms = t.elapsed().as_secs_f64() * 1e3;
        let [head_ms, view_ms, copy_ms] = image.ms;
        let held = image.bytes();
        let path = p.path;
        self.writers.retain(|w| !w.is_finished());
        let w = std::thread::Builder::new()
            .name("unicode-s0-write".into())
            .spawn(move || {
                if let Some(d) = path.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                let t = std::time::Instant::now();
                match image.write(&path.to_string_lossy()) {
                    Ok(bytes) => {
                        eprintln!(
                            "flashtex-host-unicode: {{\"saved_s0\":{:?},\"bytes\":{bytes},\"engine_ms\":{prepare_ms:.1},\"header_ms\":{head_ms:.1},\"view_ms\":{view_ms:.1},\"copy_ms\":{copy_ms:.1},\"after_ms\":{waited_ms:.1},\"write_ms\":{:.1}}}",
                            path.display().to_string(),
                            t.elapsed().as_secs_f64() * 1e3
                        );
                        collect();
                    }
                    Err(e) => eprintln!("flashtex-host-unicode: saving S0: {e}"),
                }
            })
            .map_err(|e| format!("the S0 writer: {e}"))?;
        self.writers.push(w);
        Ok(Some(format!(
            "S0 taken out in {prepare_ms:.1} ms ({} MB), being written",
            held >> 20
        )))
    }

    /// Retention after a run (`ckpt::thin`): the checkpoints kept are the
    /// format point, S₀ and the page checkpoints, within `r`'s budget; any
    /// other goes (one a convergence jump left behind), and so does the
    /// host state of every checkpoint no longer in the word space.
    fn retain(&mut self, r: crate::ckpt::Retention) {
        let Some(g) = self.g.as_mut() else { return };
        let pinned: HashSet<CheckpointId> = self
            .point
            .iter()
            .map(|p| p.id)
            .chain(self.s0.iter().map(|s| s.id))
            .chain(self.pages.last().map(|c| c.id))
            .collect();
        let pages: HashMap<CheckpointId, usize> =
            self.pages.iter().map(|c| (c.id, c.pages)).collect();
        crate::ckpt::thin(g, r, self.cursor, &pinned, &pages);
        g.prune_saved();
        let ids: HashSet<CheckpointId> = g.arena.checkpoint_ids().iter().copied().collect();
        self.pages.retain(|c| ids.contains(&c.id));
        self.eqtb_pointers.retain(|k, _| ids.contains(k));
    }

    /// Where this run can start, and why not from S₀ when one is kept; and
    /// what to do about the reads before it ([`Engine::nearer`]; `typing`: a
    /// key's first pass, by a client that keeps its pages, which would be sent
    /// a comparison's twice); and what changed, where it goes on in the body.
    #[allow(clippy::too_many_arguments)]
    fn start_for(
        &mut self,
        key: &PointKey,
        first_line: &[u8],
        dl_on: bool,
        now: Option<&HashMap<String, Arc<Vec<u8>>>>,
        rewritten: &[String],
        go_on: bool,
        typing: Option<bool>,
        aside: &mut bool,
    ) -> (Start, Option<String>, Option<Before>, Option<Changes>) {
        let point_ok = self.keep_point
            && self.g.is_some()
            && self
                .point
                .as_ref()
                .is_some_and(|p| p.key == *key && p.format_holds());
        // (an S₀ opened from its file has no point before it: a run that
        // cannot go on from it starts from the start)
        let opened_ok = self.keep_point
            && self.g.is_some()
            && self
                .opened
                .as_ref()
                .is_some_and(|(k, f)| k == key && format_holds(k, f));
        if !point_ok && !opened_ok {
            self.s0 = None;
            self.pages.clear();
            return (Start::Fresh, None, None, None);
        }
        let no_s0 = if point_ok {
            Start::Format
        } else {
            Start::Fresh
        };
        let Some(s0) = self.s0.as_mut() else {
            self.pages.clear();
            return (no_s0, None, None, None);
        };
        let mut checked = s0.key.check_refresh(self.clock, first_line);
        if checked.is_err() && !rewritten.is_empty() {
            // but for the files the last run wrote since it read them
            let (theirs, files) = std::mem::take(&mut s0.key.files)
                .into_iter()
                .partition(|f| rewritten.contains(&f.0));
            s0.key.files = files;
            let others = s0.key.check_refresh(self.clock, first_line);
            s0.key.files.extend::<Vec<_>>(theirs);
            match others {
                Ok(()) if go_on => checked = Ok(()),
                others => *aside = others.is_ok(),
            }
        }
        // (one look at every font file for both checks below)
        let mut catalog = None;
        let why = match checked {
            Err(why) if *aside => return (no_s0, Some(why), None, None),
            Err(why) => Some(why),
            Ok(()) if s0.dl_on != dl_on => {
                Some("the display list's source map is made in one run, not the other".into())
            }
            Ok(()) => match s0.font_dirs {
                None => None,
                Some(d) => match self.fonts.as_mut().map(|f| f.dirs_of(&s0.font_paths())) {
                    Some(now) if now == d => match s0.font_catalog {
                        Some(h) => {
                            catalog = self.fonts.as_mut().and_then(|f| f.catalog_state());
                            (catalog != Some(h)).then(|| "a font file changed".to_string())
                        }
                        None => None,
                    },
                    Some(_) => Some("the font directories changed".to_string()),
                    None => Some("the font directories are not watched".to_string()),
                },
            },
        };
        if let Some(w) = why {
            self.s0 = None;
            self.pages.clear();
            return (no_s0, Some(w), None, None);
        }
        // the page checkpoints' lookups by name, made after S₀, were made
        // from the font directories as they were: changed, every page is
        // typeset again from S₀
        if let Some(d) = self.named_dirs {
            if self.fonts.as_mut().map(|f| f.dirs()) != Some(d) {
                self.pages.clear();
                self.named_dirs = None;
            }
        }
        if let Some(h) = self.named_catalog {
            if catalog.or_else(|| self.fonts.as_mut()?.catalog_state()) != Some(h) {
                self.pages.clear();
                self.named_catalog = None;
            }
        }
        let verified = self.verified.take();
        let changes = now.and_then(|now| self.changes(now));
        let (page, nearer) = (now.zip(changes.as_ref())).map_or((None, None), |(now, ch)| {
            self.restart_page(now, ch, verified, typing)
        });
        match page {
            Some(i) => (Start::Page(i), None, nearer, changes),
            None => match self
                .s0
                .as_ref()
                .and_then(|s0| self.closed_output_changed(s0.opens, &s0.rec))
            {
                // (a run from S₀ would not write it again either)
                Some(why) => {
                    self.s0 = None;
                    self.pages.clear();
                    (
                        no_s0,
                        Some(format!("{why} since the run closed it")),
                        None,
                        None,
                    )
                }
                None => (Start::S0, None, nearer, changes),
            },
        }
    }

    /// The user's files, as they are now, of those the last run read
    /// (its journal's contents) or kept (`texts`).
    fn texts_now(&self) -> HashMap<String, Arc<Vec<u8>>> {
        let mut paths: Vec<&str> = self.texts.keys().map(String::as_str).collect();
        if let Some(j) = &self.journal {
            paths.extend(
                j.files
                    .iter()
                    .filter(|f| f.content.is_some())
                    .map(|f| f.path.as_str()),
            );
        }
        paths.sort_unstable();
        paths.dedup();
        paths
            .into_iter()
            .filter_map(|p| Some((p.to_string(), Arc::new(std::fs::read(p).ok()?))))
            .collect()
    }

    /// The files the last complete run read and then wrote otherwise (an
    /// `.aux`, a `.toc`), as it left them: `texts` has what it read.
    fn rewritten(&self, now: &HashMap<String, Arc<Vec<u8>>>) -> Vec<String> {
        use flashtex_engine::system::{left_otherwise, out_key};
        let outputs: HashSet<String> = self.opens.iter().map(|p| out_key(p)).collect();
        // (not one it wrote before it first read it: `changes`)
        let own = |p: &str| {
            let first = (self.journal.iter()).find_map(|j| j.files.iter().find(|f| f.path == p));
            first.is_some_and(|f| f.written_before)
        };
        let mut paths: Vec<String> = (self.texts.iter())
            .filter(|(p, old)| {
                now.get(*p).is_some_and(|new| new != *old)
                    && outputs.contains(&out_key(p))
                    && !own(p)
                    && left_otherwise(p).is_none()
            })
            .map(|(p, _)| p.clone())
            .collect();
        paths.sort_unstable();
        paths
    }

    /// The files of `now` that a restore reads on in as they are there
    /// (`flashtex_engine::system::serve_texts`): not those a run wrote.
    fn served(&self, now: Option<&HashMap<String, Arc<Vec<u8>>>>) -> HashMap<String, Arc<Vec<u8>>> {
        let norm = |p: &str| p.strip_prefix("./").unwrap_or(p).to_string();
        // (the journal of a document opened from its persisted S₀ lacks those
        // opened before it, the `.aux`: taken for the file typed in, it kept
        // the run from being stopped)
        let logged = self.journal.iter().flat_map(|j| j.outputs.iter());
        let written: HashSet<String> = logged.chain(&self.opens).map(|p| norm(p)).collect();
        now.into_iter()
            .flatten()
            .filter(|(p, _)| !written.contains(&norm(p)))
            .map(|(p, d)| (p.clone(), d.clone()))
            .collect()
    }

    /// The size reads in `j` since S₀ of a file of `now` that has another
    /// size: runs that went on from after them ([`Before::Later`]) left them
    /// as they were. (Not of a file the runs write: its size is another at
    /// the start of a run and at its end, and [`Engine::rewritten`] tells when
    /// it is out of date.)
    fn old_sizes<'a>(
        &'a self,
        j: &'a ReadLog,
        now: &'a HashMap<String, Arc<Vec<u8>>>,
    ) -> impl Iterator<Item = (usize, &'a flashtex_engine::system::FileRead)> + 'a {
        let s0 = self.s0.as_ref().map_or(0, |s| s.reads.0);
        let reads = j.files.iter().enumerate().skip(s0).map(|(i, f)| (i, &**f));
        let old = reads.filter(|(_, f)| {
            let len = now.get(&f.path).map(|t| t.len() as u64);
            f.size.is_some() && len.is_some() && f.size != len
        });
        old.filter(|(_, f)| {
            let key = flashtex_engine::system::out_key(&f.path);
            let mut written = self.opens.iter().chain(&j.outputs);
            !written.any(|p| flashtex_engine::system::out_key(p) == key)
        })
    }

    /// What changed of what the body read in the last run (after S₀):
    /// `now` is the user's files as they are.
    fn changes(&self, now: &HashMap<String, Arc<Vec<u8>>>) -> Option<Changes> {
        let j = self.journal.as_ref()?;
        let s0 = self.s0.as_ref()?;
        // (the files and directories outside the document as the watches
        // vouch for them, as in the pdfTeX engine's `changes`: `fswatch`)
        let _check = flashtex_engine::fswatch::check();
        let mut files: HashMap<String, Option<u64>> = HashMap::new();
        let mut sizes = HashSet::new();
        let old_sizes: HashSet<&str> = (self.old_sizes(j, now))
            .map(|(_, f)| f.path.as_str())
            .collect();
        let mut seen = HashSet::new();
        // every file read since S₀, and those open at S₀ (the main file)
        let open_at_s0 = s0.rec.files.iter().filter_map(|f| match &f.stream {
            crate::system::Stream::In { path, .. } => Some(path.as_str()),
            _ => None,
        });
        let read = j.files[s0.reads.0.min(j.files.len())..]
            .iter()
            .map(|f| f.path.as_str());
        for p in open_at_s0.chain(read) {
            if !seen.insert(p) {
                continue;
            }
            // (a file the run had written before it first read it is its own)
            let own = j.files.iter().find(|f| f.path == p);
            if own.is_some_and(|f| f.written_before) {
                continue;
            }
            let old = self.texts.get(p).cloned().or_else(|| {
                j.files
                    .iter()
                    .find(|f| f.path == p)
                    .and_then(|f| f.content.clone())
            });
            // (`\filemoddate`'s read since S₀: the time changing alone changes
            // it, as an edit after all of the file, which that whole read has
            // consumed; the pdfTeX engine's `changes` likewise)
            let moved = || {
                j.files[s0.reads.0.min(j.files.len())..].iter().any(|f| {
                    f.path == p
                        && f.stamp
                            .is_some_and(|t| flashtex_engine::system::mtime_secs(p) != Some(t))
                })
            };
            let change = match old {
                // the user's file: where it changed
                Some(old) => match now.get(p) {
                    Some(new) if new[..] == old[..] => {
                        let size = !moved() && old_sizes.contains(p);
                        if size {
                            sizes.insert(p.to_string());
                        }
                        (size || moved()).then_some(Some(old.len() as u64))
                    }
                    Some(new) => Some(Some(common_prefix(&old, new) as u64)),
                    None => Some(None),
                },
                // another file: whether it changed (its signature, else its
                // content's hash)
                None => {
                    let f = j.files.iter().find(|f| f.path == p)?;
                    let same = flashtex_engine::fswatch::sig(p).is_some_and(|s| s == f.stat)
                        || flashtex_engine::hashcache::hash_file(p).ok() == Some(f.hash);
                    (!same || moved()).then_some(None)
                }
            };
            if let Some(c) = change {
                files.insert(p.to_string(), c);
            }
        }
        // the first lookup since S₀ that finds something else now (of
        // those before the newest page checkpoint: the later ones are
        // made again whatever the restart)
        // A lookup the journal lists more than once is made again once, as
        // the pdfTeX engine's `changes` does: what it finds now is one
        // answer, compared with what each listing found. (fontspec asks
        // for `FONT.fontspec` at every font selection: a polyglossia
        // document's keystroke made the same failed search hundreds of
        // times, a fifth of its compile.)
        // (LOOKUP-SKIP, as in the pdfTeX engine's `changes`: each lookup
        // checked against what it depends on, and made again only where
        // that does not show its answer; making them all again was a fifth
        // of a CJK thesis's keystroke check, lane XE-WATCH)
        let upto = self.pages.iter().map(|c| c.reads.1).max().unwrap_or(0);
        let mut again: HashMap<(&str, Format, Option<bool>), Option<String>> = HashMap::new();
        let mut verify = flashtex_engine::lookupproof::Verifier::new();
        let lookup = j.lookups[s0.reads.1.min(j.lookups.len())
            ..upto
                .min(j.lookups.len())
                .max(s0.reads.1.min(j.lookups.len()))]
            .iter()
            .position(|l| {
                let now = again
                    .entry((l.name.as_str(), l.format, l.must_exist))
                    .or_insert_with(|| verify.lookup_again_deps(l).0);
                *now != l.found
            })
            .map(|i| s0.reads.1 + i);
        Some(Changes {
            files,
            lookup,
            sizes,
        })
    }

    /// The newest page checkpoint the edit leaves valid: everything the run
    /// had read by then is as it is now (a file still open there, read up
    /// to before its first changed byte), no lookup it made finds another
    /// file, and its output files are as the runs left them, or can be put
    /// back as they were there. With it, the page checkpoint to compare with on the way
    /// ([`nearer`](Self::nearer)); not where this run comes of such a
    /// comparison (`verified`).
    fn restart_page(
        &self,
        now: &HashMap<String, Arc<Vec<u8>>>,
        ch: &Changes,
        verified: Option<Verified>,
        typing: Option<bool>,
    ) -> (Option<usize>, Option<Before>) {
        if self.pages.is_empty() {
            return (None, None);
        }
        let Some(j) = self.journal.as_ref() else {
            return (None, None);
        };
        let newest = |from| {
            (0..self.pages.len())
                .rev()
                .find(|&i| self.stands(i, ch, j, from))
        };
        if let Some(v) = verified {
            let at = self.pages.iter().position(|c| c.id == v.at);
            let at = at.filter(|_| v.texts == *now);
            return (
                at.and_then(|at| newest(Some(at))).or_else(|| newest(None)),
                None,
            );
        }
        let page = newest(None);
        // (only old sizes: the run that reads them again tells by itself)
        let Some(typing) = typing.filter(|_| ch.sizes.len() < ch.files.len()) else {
            return (page, None);
        };
        match self.nearer(page, ch, j, now) {
            Some((Before::Later(to), _)) if typing => (Some(to), Some(Before::Later(to))),
            Some((Before::Later(_), _)) => (page, None),
            other => (page, other.map(|(b, _)| b)),
        }
    }

    /// The user types far after a change no complete run has taken up yet:
    /// the texts without it, for a first run from beside the text typed in
    /// now (`typed`, whose place becomes that in them); the next run of the
    /// compile takes up the rest. Without it each key's run began at the
    /// earlier edit and typeset every page up to the one typed on. (The
    /// pdfTeX engine's `Session::hold_back`; here the run that takes up the
    /// rest converges after it with this one.)
    ///
    /// With them, where the edit left out moves lines: the file, and from
    /// which line on it has them how many further along.
    fn hold_back(&self, now: &HashMap<String, Arc<Vec<u8>>>, typed: &mut Typed) -> Option<Ahead> {
        use flashtex_engine::incr::{Later, FAR_PAGES};
        let user = self.served(Some(now));
        let mut ahead = now.clone();
        for (p, new) in &user {
            if let Some(old) = self.texts.get(p).filter(|o| *p != typed.path && *o != new) {
                ahead.insert(p.clone(), old.clone());
            }
        }
        let (old, new) = (self.texts.get(&typed.path)?, user.get(&typed.path)?);
        let later = Later::find(&typed.path, old.clone(), new.clone(), typed.at as usize);
        let shift = later.as_ref().map_or(0, |l| l.shift);
        let mut moved = None;
        if let Some(l) = later {
            if l.lines != 0 {
                moved = Some((typed.path.clone(), l.first_line(), l.lines as i32));
            }
            ahead.insert(typed.path.clone(), l.text);
        }
        if ahead == *now {
            return None;
        }
        let (all, near) = (self.reach(now)?, self.reach(&ahead)?);
        if near < all + FAR_PAGES {
            return None;
        }
        if crate::conv::on() {
            eprintln!("[conv] typed after page {near}: the change after page {all} waits");
        }
        typed.at = typed.at.checked_add_signed(-shift)?;
        Some((ahead, moved))
    }

    /// The pages before the checkpoint a compile of `now` can go on from,
    /// after a comparison if need be ([`nearer`](Self::nearer)).
    fn reach(&self, now: &HashMap<String, Arc<Vec<u8>>>) -> Option<usize> {
        let (ch, j) = (self.changes(now)?, self.journal.as_ref()?);
        let page = (0..self.pages.len())
            .rev()
            .find(|&i| self.stands(i, &ch, j, None));
        let to = match self.nearer(page, &ch, j, now) {
            Some((Before::Compare(_, false), _)) | None => None,
            Some((_, to)) => Some(to),
        };
        Some(to.or(page).map_or(0, |i| self.pages[i].pages))
    }

    /// Where a page checkpoint nearer the edit than `page` would do but for
    /// what was read of the changed files before its stretch of text was
    /// (LaTeX's `\\input` asks for a file's size first, to see whether it is
    /// there): the first page checkpoint after those reads. A run from
    /// `page` that comes to the old run's state there has shown that the
    /// reads make no difference ([`Verified`]). Only where that saves two
    /// pages or more: else the run only notes it. Once a comparison has shown
    /// it for the file, the run goes on from the nearer checkpoint at once,
    /// and the comparison is the next pass's. (And that nearer checkpoint.)
    fn nearer(
        &self,
        page: Option<usize>,
        ch: &Changes,
        j: &ReadLog,
        now: &HashMap<String, Arc<Vec<u8>>>,
    ) -> Option<(Before, usize)> {
        let first = page.map_or(0, |p| p + 1);
        // (in the text typed in, before the edit)
        let inside = |i: usize| {
            self.pages[i].rec.files.iter().any(|f| match &f.stream {
                crate::system::Stream::In { path, offset } => {
                    let d = ch.files.get(path).copied().flatten();
                    d.is_some_and(|d| *offset <= d)
                }
                _ => false,
            })
        };
        let mut to = (first..self.pages.len()).rev();
        let to = to.find(|&i| inside(i) && self.stands(i, ch, j, Some(i)))?;
        let read = &j.files[..self.pages[to].reads.0.min(j.files.len())];
        let last = read.iter().rposition(|f| ch.files.contains_key(&f.path))?;
        let at = (first..=to).find(|&i| self.pages[i].reads.0 > last)?;
        if !self.stands(to, ch, j, Some(at)) {
            return None;
        }
        // (the files with such reads, and whether only their size was read)
        let ck = &self.pages[to];
        let mut files =
            (ch.files.iter()).filter(|(p, first)| !self.reads_stand(ck, p, first, j, None));
        let known = files.clone().all(|(p, first)| {
            let len = now.get(p).map(|t| t.len());
            let same = len.is_some_and(|n| self.sizes_pass.get(p) == Some(&digits(n)));
            let mut reads = read.iter().filter(|f| f.path == *p);
            same && reads.all(|f| match f.closed_at {
                _ if f.stamp.is_some() => false,
                Some(u64::MAX) => f.size.is_some(),
                Some(n) => first.is_some_and(|d| n <= d),
                None => true,
            })
        });
        if known {
            return Some((Before::Later(to), to));
        }
        let far = ck.pages >= self.pages[at].pages + 2;
        let new = files.all(|(p, _)| !self.sizes_fail.contains(p));
        (far || new).then_some((Before::Compare(at, far), to))
    }

    /// Whether what the runs read of the changed file `p` up to page
    /// checkpoint `ck` is before its first changed byte, `first`; or was
    /// read by `from` already ([`stands`](Self::stands)).
    fn reads_stand(
        &self,
        ck: &PageCk,
        p: &String,
        first: &Option<u64>,
        j: &ReadLog,
        from: Option<&PageCk>,
    ) -> bool {
        let reads: Vec<&flashtex_engine::system::FileRead> = j.files
            [..ck.reads.0.min(j.files.len())]
            .iter()
            .map(|f| &**f)
            .filter(|f| f.path == *p)
            .collect();
        // A file open at a persisted S₀ (the main file) was opened
        // in the process that saved it: this journal, which starts
        // at S₀ (`open_s0`: `reads` (0, 0, 0)), does not list that
        // read. It is read all the same (#2705: taken as unread, an
        // edit after the first paragraph left the last page valid,
        // and the edit never reached the PDF).
        let unlisted = self.s0.as_ref().is_some_and(|s0| {
            s0.reads.0 == 0
                && s0.rec.files.iter().any(
                    |f| matches!(&f.stream, crate::system::Stream::In { path, .. } if path == p),
                )
        });
        if reads.is_empty() && !unlisted {
            return true;
        }
        // (how many readers it has here, and how far the furthest is)
        let readers = |ck: &PageCk| -> Vec<u64> {
            let files = ck.rec.files.iter();
            let at = files.filter_map(|f| match &f.stream {
                crate::system::Stream::In { path, offset } if path == p => Some(*offset),
                _ => None,
            });
            at.collect()
        };
        let open = readers(ck);
        // Or: what was read of it by `from` is in the state compared,
        // and it was not opened since, nor read to its end (a reader
        // closed since would be missing here: a close may not be listed)
        let compared = from.is_some_and(|f| {
            let to = ck.reads.0.min(j.files.len());
            let since = f.reads.0.min(to)..to;
            j.files[since].iter().all(|f| f.path != *p) && readers(f).len() == open.len()
        });
        let open = open.into_iter().max();
        // read once, by the reader open there (the unlisted one: no
        // other read since S₀), and only up to before the change
        let once = if unlisted {
            reads.is_empty()
        } else {
            reads.len() == 1 && reads[0].closed_at.is_none()
        };
        match (open, first) {
            (Some(off), Some(d)) => off <= *d && (once || compared),
            (None, Some(_)) => compared,
            _ => false,
        }
    }

    /// Whether the edit leaves page checkpoint `i` valid
    /// ([`restart_page`](Self::restart_page)); `from`: a run with the files
    /// as they are now had the state of that page checkpoint, at or before
    /// `i`.
    fn stands(&self, i: usize, ch: &Changes, j: &ReadLog, from: Option<usize>) -> bool {
        let ck = &self.pages[i];
        let from = from.map(|f| &self.pages[f]);
        if ch.lookup.is_some_and(|l| l < ck.reads.1) {
            return false;
        }
        let files = &mut ch.files.iter();
        if !files.all(|(p, first)| self.reads_stand(ck, p, first, j, from)) {
            return false;
        }
        // no external command between S₀ and it (`\write18` in the body:
        // a run from scratch runs it again, and what it does is no
        // input the journal knows)
        if self
            .s0
            .as_ref()
            .is_some_and(|s0| ck.rec.effects > s0.rec.effects)
        {
            return false;
        }
        // the output files: open there, as the runs left them; one opened
        // before it and again after it, closed there and what it held kept
        let open = open_outputs(&ck.rec);
        if flashtex_engine::system::instances_at(ck.opens, &open).is_err() {
            return false;
        }
        for f in &ck.rec.files {
            if let crate::system::Stream::Out { path, .. } = &f.stream {
                if flashtex_engine::system::outside_change(path).is_some() {
                    return false;
                }
            }
        }
        self.closed_output_changed(ck.opens, &ck.rec).is_none()
    }

    /// An output file the runs opened before the first `n` output opens,
    /// closed at `rec` and not opened again after it, that another program
    /// changed or removed since (`None`: there is none). A run from `rec`
    /// writes nothing of it, where a run from scratch writes it again (a
    /// file a page writes and closes, never read back, deleted between two
    /// compiles).
    fn closed_output_changed(&self, n: usize, rec: &crate::ckpt::Record) -> Option<String> {
        let open: Vec<&str> = rec
            .files
            .iter()
            .filter_map(|f| match &f.stream {
                crate::system::Stream::Out { path, .. } => Some(path.as_str()),
                _ => None,
            })
            .collect();
        let (before, after) = self.opens.split_at(n.min(self.opens.len()));
        before
            .iter()
            .filter(|p| !open.contains(&p.as_str()) && !after.contains(p))
            .find_map(|p| flashtex_engine::system::left_otherwise(p))
    }

    /// Run the engine once, as `spec` asks.
    pub fn run(&mut self, spec: Spec) -> Report {
        let retention = spec.retention;
        self.lean_save = retention.low;
        if let Err(e) = std::env::set_current_dir(&spec.root) {
            return Report {
                failure: Some(format!("{}: {e}", spec.root.display())),
                ..Report::default()
            };
        }
        // The working directory stays this one for the whole run (the host
        // changes it only between runs), so the lookups ask the system for
        // it once, as the pdfTeX engine's compiles do (`os::cwd_scope`):
        // `std::env::current_dir` was a `getcwd` per lookup check.
        let _cwd = flashtex_engine::os::cwd_scope();
        let c = crate::driver::command(&spec.argv);
        flashtex_engine::system::configure(c.options);
        // the last run's output opens, as the restart point is looked for
        flashtex_engine::system::truncate_opens(0);
        let opens: Vec<String> = self
            .opens
            .iter()
            .map(|p| flashtex_engine::system::out_key(p))
            .collect();
        flashtex_engine::system::append_opens_kept(&opens, &self.instances);
        // a directory made since the last run is searched (#1493; the
        // directories outside the document as the watches vouch for them,
        // as in the pdfTeX engine's compiles: `fswatch`)
        {
            let _check = flashtex_engine::fswatch::check();
            flashtex_engine::system::refresh_disk_dirs();
        }
        let first_line = (!c.args.is_empty()).then(|| system::command_line(&c.args));
        let line = first_line.clone().unwrap_or_default();
        let key = PointKey {
            run: format!("{:?}", flashtex_engine::system::run()),
            first_line: first_line.clone(),
            no_pdf: c.no_pdf,
            root: spec.root.clone(),
            format_dir: spec.format_dir.clone(),
        };
        let t_check = std::time::Instant::now();
        let dl_on = spec.dl.is_some() && env_on("FLASHTEX_SOURCE_MAP");
        // no kept state for this command: the document's S₀ from its file
        let mut opened_note = None;
        if let Some(p) = &spec.s0_file {
            let kept = self.g.is_some()
                && (self.point.as_ref().is_some_and(|p| p.key == key)
                    || self.opened.as_ref().is_some_and(|(k, _)| *k == key));
            if !kept && self.keep_point && self.keep_s0 && p.is_file() {
                opened_note = Some(match self.open_s0(p, &key, &line, dl_on) {
                    Ok(n) => n,
                    Err(e) => format!("the persisted S0 is not used: {e}"),
                });
            }
        }
        // The user's files as they are before the run reads any: where the
        // edit is looked for now, and the next run's (read once, before
        // the restore reopens a file: an edit saved while this run reads
        // is a change from them the next run sees).
        let mut texts_then = self.keep_pages.then(|| self.texts_now());
        // a run that goes on inside a file reads on in the text compared
        // here, not in what a save made of the file since (the next compile
        // finds that); the files the runs wrote are the disk's
        let mut served = self.served(texts_then.as_ref());
        // (from the last compile's text, a cancelled one's too)
        let mut typed = Typed::between(&self.asked, &served).filter(|_| spec.first_pass);
        let asked_before = std::mem::replace(&mut self.asked, served.clone());
        // A key typed before a pass has read what the last one wrote goes on
        // from the last one's pages, as if it had come before that pass: the
        // files count as they were read until the next pass (the pdfTeX
        // engine's `fixed_inputs`). From the format, each key would wait for
        // every page before its own.
        let rewritten = (texts_then.as_ref()).map_or(vec![], |now| self.rewritten(now));
        let again = std::mem::take(&mut self.ran_again);
        let go_on = spec.first_pass && (typed.is_some() || again) && !rewritten.is_empty();
        if let Some(now) = texts_then.as_mut().filter(|_| go_on) {
            for p in &rewritten {
                now.insert(p.clone(), self.texts[p].clone());
            }
        }
        // (a client that keeps no page would be sent the pages twice)
        let ahead = (typed.as_mut().zip(texts_then.as_ref()))
            .filter(|_| spec.held.is_some())
            .and_then(|(t, now)| self.hold_back(now, t));
        let (ahead, lines_moved) = ahead.map_or((None, None), |(a, m)| (Some(a), m));
        // (the files it leaves an edit out of)
        let left_out: Option<Vec<String>> =
            ahead.as_ref().zip(texts_then.as_ref()).map(|(a, n)| {
                let differs = |(p, t): &(&String, &Arc<Vec<u8>>)| n.get(*p) != Some(*t);
                a.iter().filter(differs).map(|(p, _)| p.clone()).collect()
            });
        let held_back = left_out.is_some();
        let texts_then = ahead.or(texts_then);
        if held_back {
            served = self.served(texts_then.as_ref());
        }
        flashtex_engine::system::serve_texts(served);
        let mut keep = false;
        let (mut start, mut s0_note, nearer, changes) = self.start_for(
            &key,
            &line,
            dl_on,
            texts_then.as_ref(),
            &rewritten,
            go_on,
            (spec.held.is_some()).then_some(typed.is_some()),
            &mut keep,
        );
        if s0_note.is_none() {
            s0_note = opened_note;
        }
        let nearer = match nearer {
            Some(Before::Compare(at, stop)) => Some((at, stop)),
            _ => None,
        };
        // (tests: a pause between where the edit was looked for and the
        // restore, for an edit saved in between)
        if let Some(ms) = std::env::var("FLASHTEX_UNICODE_TEST_START_PAUSE_MS")
            .ok()
            .and_then(|v| v.parse().ok())
        {
            std::thread::sleep(std::time::Duration::from_millis(ms));
        }
        let check_ms = t_check.elapsed().as_secs_f64() * 1e3;
        let mut rewrite_failed = None;
        if start.in_body() {
            // the files the run wrote and closed before S₀, as it left them
            if let Err(e) = self.s0.as_ref().expect("checked").key.rewrite_outputs() {
                rewrite_failed = Some(e);
            }
        }
        if let Some(e) = rewrite_failed {
            self.s0 = None;
            self.pages.clear();
            start = if self.point.is_some() {
                Start::Format
            } else {
                Start::Fresh
            };
            s0_note = Some(e);
        }
        // The output files a restore cuts back, as they are (a cancelled
        // run puts them back: `Resident::guard`), and the bookkeeping of
        // the last complete run, which a cancelled one leaves as it was.
        let mut guard = Resident {
            cancel: spec.cancel.clone(),
            typed: None,
            format_dir: None,
            keep_point: false,
            point: None,
            want_s0: false,
            s0: None,
            pages_on: false,
            pages: vec![],
            opens: vec![],
            guard: vec![],
            conv: None,
            thinning: None,
            fonts: Box::new(Unkept),
            catalog_dirs: None,
            catalog_checked: false,
            miss_catalog: None,
            loads: None,
        };
        if start.in_body() {
            let recs = self
                .s0
                .iter()
                .map(|s| &s.rec)
                .chain(self.pages.iter().map(|c| &c.rec));
            for rec in recs {
                for f in &rec.files {
                    if let crate::system::Stream::Out { path, .. } = &f.stream {
                        guard.guard_out(path);
                    }
                }
            }
        }
        // What the files the run opened again after the restart point held
        // there (put back when the old run's own are read, below)
        let mut put_back = vec![];
        if let Start::Page(i) = start {
            let ck = &self.pages[i];
            // (`stands` found it)
            put_back = flashtex_engine::system::instances_at(ck.opens, &open_outputs(&ck.rec))
                .unwrap_or_default();
            for (p, _) in &put_back {
                guard.guard_out(p);
            }
        }
        let before = (
            self.journal.clone(),
            self.opens.clone(),
            self.instances.clone(),
        );
        let mut conv: Option<crate::conv::Old> = None;
        // the last complete run's page checkpoints after the restart point,
        // while its later state is kept as a branch (`conv`): a run
        // cancelled before it converges puts them back
        let mut later_pages: Vec<PageCk> = vec![];
        let mut aside: Option<Aside> = None;
        // the convergence test's: the edits and what changed
        // (no test where a jump could save fewer than two pages,
        // `conv::Globals::conv_test`: then nothing is kept for one)
        let (from, newest) = match start {
            Start::Page(i) => (self.pages[i].pages, self.pages.last().map(|c| c.pages)),
            _ => (0, self.pages.last().map(|c| c.pages)),
        };
        if crate::conv::on() {
            eprintln!(
                "[conv] start {}: page {from}, last run's checkpoints to page {}",
                start.name(),
                newest.unwrap_or(0)
            );
        }
        let measure = crate::conv::enabled()
            && start.in_body()
            && !c.no_pdf
            && (newest.is_some_and(|n| n >= from + 3) || nearer.is_some());
        let mut conv_changes = None;
        // (the files this run is to tell of whether their size matters)
        let mut sized: Vec<(String, u32)> = vec![];
        let mut sizes_only = false;
        if measure {
            if let Some(now) = texts_then.as_ref() {
                let edits: Vec<crate::conv::Edit> = now
                    .iter()
                    .filter_map(|(p, new)| {
                        let old = self.texts.get(p)?;
                        (old[..] != new[..]).then(|| crate::conv::Edit::between(p, old, new))
                    })
                    .collect();
                if let Some(mut ch) = changes {
                    let shifts = crate::lineshift::between(&self.texts, now);
                    ch.files.retain(|p, _| !ch.sizes.contains(p));
                    sizes_only = ch.files.is_empty();
                    sized = (ch.files.keys().filter(|_| nearer.is_some()))
                        .chain(&ch.sizes)
                        .filter_map(|p| Some((p.clone(), digits(now.get(p)?.len()))))
                        .collect();
                    // (a page kept that read an old size would keep it)
                    let j = self.journal.iter();
                    let old = j.flat_map(|j| self.old_sizes(j, now));
                    let old = old.filter(|(_, f)| ch.sizes.contains(&f.path));
                    let old_sizes = old.map(|(i, _)| i + 1).max().unwrap_or(0);
                    let changed = ch.files.into_keys().collect();
                    conv_changes = Some((edits, shifts, changed, ch.lookup, old_sizes));
                }
            }
        }
        // Put the kept state back: from a page, else S₀, else the format
        // point, else the start (a restore that fails -- a file it reopens
        // gone -- falls back to the next).
        // (a large one goes: two engines at once would hold too much)
        let holds = self.g.as_ref().map_or(0, |g| g.kept_estimate());
        let whole = keep
            && start == Start::Fresh
            && !retention.low
            && holds <= ASIDE_BYTES.min(retention.budget);
        if crate::conv::on() && keep && start == Start::Fresh {
            let what = if whole { "set aside" } else { "dropped" };
            eprintln!(
                "[conv] the last run's engine {what}: its checkpoints hold {} MB",
                holds >> 20
            );
        }
        loop {
            if start == Start::Fresh {
                let old = whole.then(|| Aside {
                    logs: logs(&self.pages),
                    s0: self.s0.take(),
                    pages: std::mem::take(&mut self.pages),
                    kept: Kept::Engine(Box::new(self.take_engine())),
                });
                // the old engine's memory goes before the new one's comes
                self.clear();
                let mut g = Globals::new();
                aside = old;
                if let Some(old) = aside.as_mut().and_then(Aside::engine) {
                    old.hand_names(&mut g);
                }
                self.g = Some(g);
                break;
            }
            let g = self.g.as_mut().expect("kept with its point");
            let restored = match start {
                Start::Format => {
                    let p = self.point.as_ref().expect("checked");
                    let back = if keep {
                        g.restore_branch(p.id).map(Some)
                    } else {
                        g.restore(p.id).map(|()| None)
                    };
                    back.map(|branch| {
                        aside = branch.map(|branch| Aside {
                            kept: Kept::Branch(branch),
                            logs: logs(&self.pages),
                            s0: self.s0.take(),
                            pages: std::mem::take(&mut self.pages),
                        });
                        g.visit_files(&mut CloseFiles);
                        p.state.put(g);
                        // (no note and no definition site yet there)
                        g.host.diag.clear();
                    })
                }
                Start::Page(_) | Start::S0 | Start::Fresh => {
                    // (the old run's later state kept as a branch: the
                    // convergence test, `crate::conv`)
                    let from_reads = match start {
                        Start::Page(i) => self.pages[i].reads,
                        _ => self.s0.as_ref().map_or((0, 0, 0), |s| s.reads),
                    };
                    let (id, rec, base, later) = match start {
                        Start::Page(i) => (
                            self.pages[i].id,
                            &self.pages[i].rec,
                            Some(&self.terminal[..]),
                            &self.pages[i + 1..],
                        ),
                        _ => {
                            let s0 = self.s0.as_ref().expect("checked");
                            (s0.id, &s0.rec, None, &self.pages[..])
                        }
                    };
                    let notes_base = base.map(|_| &self.notes[..]);
                    match conv_changes.take() {
                        Some((edits, shifts, changed, lookup, old_sizes)) => {
                            let old: Vec<crate::conv::OldPage> = later
                                .iter()
                                .map(|c| crate::conv::OldPage {
                                    pages: c.pages,
                                    opens: c.opens,
                                    id: c.id,
                                    rec: c.rec.clone(),
                                    out: c.out.clone(),
                                    reads: c.reads,
                                    dorm: c.dorm,
                                    regs: c.regs,
                                    lines: c.lines.clone(),
                                    warns: c.warns,
                                    fix: c.fix.clone(),
                                })
                                .collect();
                            let old_ids: Vec<CheckpointId> = later.iter().map(|c| c.id).collect();
                            // the old run's files as it left them, before
                            // the restore cuts them back
                            let mut old_files = HashMap::new();
                            for c in later {
                                for f in &c.rec.files {
                                    if let crate::system::Stream::Out { path, .. } = &f.stream {
                                        if !old_files.contains_key(path) {
                                            // (a stopped run's are not on
                                            // the disk any more)
                                            let key = flashtex_engine::system::out_key;
                                            let stopped = (self.stopped_files.iter())
                                                .find(|(p, _)| key(p) == key(path));
                                            let left = match stopped {
                                                Some((_, d)) => Ok(d.clone()),
                                                None => std::fs::read(path),
                                            };
                                            if let Ok(d) = left {
                                                old_files.insert(path.clone(), Arc::new(d));
                                            }
                                        }
                                    }
                                }
                            }
                            let n = match start {
                                Start::Page(i) => self.pages[i].opens,
                                _ => self.s0.as_ref().map_or(0, |s| s.opens),
                            };
                            let mut opened: Vec<&str> =
                                (self.opens.iter().skip(n)).map(String::as_str).collect();
                            opened.sort_unstable();
                            opened.dedup();
                            let foreign = opened
                                .into_iter()
                                .filter(|p| flashtex_engine::system::left_otherwise(p).is_some())
                                .map(flashtex_engine::system::out_key)
                                .collect();
                            let old_out = self.pages.last().and_then(|p| p.out.as_ref());
                            let doc_pages =
                                old_out.map(|o| o.doc.pages.clone()).unwrap_or_default();
                            let doc_keys = old_out.map(|o| crate::out::doc::DocKeys::of(&o.doc));
                            match g.restore_branch(id) {
                                Err(e) => Err(e),
                                Ok(branch) => {
                                    let (ptrs, bodies) = self
                                        .eqtb_pointers
                                        .entry(id)
                                        .or_insert_with(|| {
                                            if crate::conv::on()
                                                && !crate::iso::eqtb_codes_hold_no_pointer(g)
                                            {
                                                eprintln!(
                                                    "[conv] UNSOUND: a code table holds a pointer"
                                                );
                                            }
                                            (Arc::new(crate::iso::eqtb_pointers(g)), Arc::default())
                                        })
                                        .clone();
                                    conv = Some(crate::conv::Old {
                                        branch: Some(branch),
                                        doc_pages,
                                        doc_keys,
                                        old_files,
                                        old_terminal: Arc::new(self.terminal.clone()),
                                        old_notes: Arc::new(self.notes.clone()),
                                        jumped: None,
                                        joined_files: vec![],
                                        compare_at: nearer
                                            .map(|(i, _)| self.pages[i].id)
                                            .and_then(|id| old_ids.iter().position(|o| *o == id)),
                                        go_back: nearer.is_some_and(|(_, stop)| stop),
                                        verified: None,
                                        old_sizes,
                                        alike: None,
                                        old_opens: self.opens.clone(),
                                        old_instances: self.instances.clone(),
                                        foreign,
                                        from_opens: match start {
                                            Start::Page(i) => self.pages[i].opens,
                                            _ => self.s0.as_ref().map_or(0, |s| s.opens),
                                        },
                                        refused: None,
                                        from_reads,
                                        pages: old,
                                        edits,
                                        shifts,
                                        lines: self.lines.clone(),
                                        changed,
                                        lookup,
                                        journal: self.journal.clone(),
                                        eqtb_pointers: ptrs,
                                        eqtb_bodies: bodies,
                                        claim: None,
                                        tests: vec![],
                                        dormant: None,
                                        regs: self.regs.clone(),
                                        regs_from: match start {
                                            Start::Page(i) => self.pages[i].regs,
                                            _ => 0,
                                        },
                                        reg_jump: None,
                                        raise: None,
                                        glue_jump: None,
                                    });
                                    g.term_out = AlphaFile::captured_terminal();
                                    g.restore_record(rec, base, notes_base)
                                }
                            }
                        }
                        None => g.restore(id).and_then(|()| {
                            g.term_out = AlphaFile::captured_terminal();
                            g.restore_record(rec, base, notes_base)
                        }),
                    }
                }
            };
            match restored {
                Ok(()) => {
                    // (a page checkpoint a convergence jump took over: its
                    // skip registers and macros as this run has them, `crate::regtrack`)
                    if let Start::Page(i) = start {
                        let fix = self.pages[i].fix.clone();
                        if !fix.is_empty() {
                            g.put_fixes(&fix);
                            if crate::conv::on() {
                                eprintln!(
                                    "[conv] restored page {} with {} pointer value fixes",
                                    self.pages[i].pages,
                                    fix.len()
                                );
                            }
                        }
                    }
                    // the checkpoints after the one restored are gone (or
                    // with the old run's branch)
                    let after = self.pages.split_off(match start {
                        Start::Page(i) => i + 1,
                        _ => 0,
                    });
                    if conv.is_some() {
                        later_pages = after;
                    }
                    break;
                }
                Err(e) => {
                    if let Some(b) = conv.take().and_then(|c| c.branch) {
                        g.arena.drop_branch(b);
                    }
                    s0_note = Some(format!("the kept state ({}): {e}", start.name()));
                    start = match start {
                        Start::Page(_) => Start::S0,
                        Start::S0 if self.point.is_some() => {
                            self.s0 = None;
                            Start::Format
                        }
                        _ => Start::Fresh,
                    };
                    self.pages.clear();
                }
            }
        }
        let (n_opens, open) = match start {
            Start::Page(i) => (self.pages[i].opens, open_outputs(&self.pages[i].rec)),
            Start::S0 => {
                let s0 = self.s0.as_ref().expect("checked");
                (s0.opens, open_outputs(&s0.rec))
            }
            _ => (0, vec![]),
        };
        flashtex_engine::system::truncate_opens(n_opens);
        flashtex_engine::system::forget_open_instances(&open);
        if let Start::Page(i) = start {
            let files = &self.pages[i].rec.files;
            for (p, d) in &self.stopped_files {
                let key = flashtex_engine::system::out_key(p);
                let mut before = self.opens.iter().take(n_opens);
                if before.any(|o| flashtex_engine::system::out_key(o) == key) {
                    guard.guard_out(p);
                    // (one open there ends there: the restore has cut it,
                    // and the next checkpoint takes its length from the disk)
                    let len = files.iter().find_map(|f| match &f.stream {
                        crate::system::Stream::Out { path, len, .. }
                            if flashtex_engine::system::out_key(path) == key =>
                        {
                            Some(*len as usize)
                        }
                        _ => None,
                    });
                    let _ = std::fs::write(p, &d[..len.map_or(d.len(), |n| n.min(d.len()))]);
                    flashtex_engine::system::stamp_output(p);
                }
            }
            for (p, held) in &put_back {
                let _ = match held {
                    Instance::Bytes(d) => std::fs::write(p, &**d),
                    Instance::Gone => std::fs::remove_file(p),
                };
                flashtex_engine::system::stamp_output(p);
            }
        }
        // the user's files as this run reads them (where the next run's
        // edit is looked for)
        // (a cancelled run puts back the last complete run's: its page
        // checkpoints stand, and an edit saved since is a change to them)
        let texts_before = texts_then.map(|t| std::mem::replace(&mut self.texts, t));
        let want_s0 = self.keep_s0 && self.keep_point && !start.in_body();
        let want_pages = self.keep_pages && self.keep_s0 && self.keep_point;
        // the retention's cursor: where this edit is (a later pass, from
        // the format point, does not move it)
        match start {
            Start::Page(i) => self.cursor = self.pages.get(i).map_or(0, |c| c.pages),
            Start::S0 => self.cursor = 0,
            _ => {}
        }
        let thinning = want_pages.then(|| crate::ckpt::Thinning {
            knobs: retention,
            cursor: self.cursor,
            pinned: self
                .point
                .iter()
                .map(|p| p.id)
                .chain(self.s0.iter().map(|s| s.id))
                .chain(match start {
                    Start::Page(i) => self.pages.get(i).map(|c| c.id),
                    _ => None,
                })
                .collect(),
            earlier: self.pages.iter().map(|c| (c.id, c.pages)).collect(),
        });
        // the journal and the output opens up to where the run starts
        let (journal, opens) = match start {
            Start::Page(i) => (
                self.journal
                    .as_ref()
                    .map(|j| truncate_journal(j, self.pages[i].reads)),
                self.opens[..self.pages[i].opens.min(self.opens.len())].to_vec(),
            ),
            Start::S0 => {
                let s0 = self.s0.as_ref().expect("checked");
                (
                    self.journal.as_ref().map(|j| truncate_journal(j, s0.reads)),
                    self.opens[..s0.opens.min(self.opens.len())].to_vec(),
                )
            }
            _ => (None, vec![]),
        };
        let record = want_s0 || want_pages;
        let resident = Box::new(Resident {
            cancel: spec.cancel.clone(),
            typed,
            format_dir: spec.format_dir.clone(),
            keep_point: self.keep_point && start == Start::Fresh,
            point: None,
            want_s0,
            s0: None,
            pages_on: want_pages && start.in_body(),
            pages: vec![],
            opens,
            guard: guard.guard,
            conv,
            thinning,
            fonts: self.fonts.take().unwrap_or_else(|| Box::new(Unkept)),
            catalog_dirs: None,
            catalog_checked: false,
            miss_catalog: None,
            loads: Some(self.loads.clone()),
        });
        let mut out = (!c.no_pdf).then(|| {
            let mut o = crate::out::Output::to_writer(
                spec.dl,
                spec.font_formats,
                Some(self.font_cache.clone()),
                spec.held,
            );
            o.compress = !spec.preview;
            Box::new(o)
        });
        let moved = lines_moved.as_ref().map(|(p, from, by)| (&**p, *from, *by));
        let dl = &mut self.g.as_mut().expect("made above").host.dl;
        dl.lines_moved(moved);
        let g = self.g.as_mut().expect("made above");
        match start {
            Start::Page(i) => {
                let at = &self.pages[i].lines;
                g.lines_from(Some(at), &self.lines[..at.log.min(self.lines.len())]);
            }
            _ => g.lines_from(None, &[]),
        }
        let lines_before = g.follow_lines(&self.texts);
        let mut resumed = Ok(());
        if let (Start::Page(i), Some(o)) = (start, out.as_mut()) {
            // the pages before the restart point, sent again from the
            // checkpoint's document
            if let Some(snap) = &self.pages[i].out {
                let g = self.g.as_ref().expect("restored");
                resumed = o.resume(snap, g, held_back || go_on);
            }
        }
        let g = self.g.as_mut().expect("made above");
        if !start.in_body() {
            g.term_out = AlphaFile::captured_terminal();
        }
        g.host.clock = Some(self.clock);
        // the point and S₀ are after the run's first reading of the clock
        g.host.seed_pending = start == Start::Fresh;
        g.host.resident = Some(resident);
        g.host.out = out;
        // the register log up to where the run starts (`crate::regtrack`):
        // logging from S₀ on (`ckpt`'s `take_s0`), or from here
        g.host.regs = match start {
            Start::Page(i) => self.regs.prefix(self.pages[i].regs),
            _ => crate::regtrack::Log::default(),
        };
        g.host.regs.on = want_pages && start.in_body() && crate::regtrack::enabled();
        g.host.warns = match start {
            Start::Page(i) => self.pages[i].warns,
            _ => [0, 0],
        };
        // the source map, when the display list is made (a restored state
        // made it alike: `start_for`)
        let mem_len = g.mem.len();
        g.host.dl.set_on(dl_on, mem_len);
        // the diagnostics side channel: the terminal is captured
        g.host.diag.on = true;
        system::set_no_pdf(g, c.no_pdf);
        // (after the restore above: S₀ holds the mode of the run that took it)
        g.set_intrinsics(crate::intrinsics::mode());
        // S₀ is armed by the run's first `big_switch` (`crate::ckpt`); a run
        // from S₀ or a page asks for no S₀
        g.ckpt_request = if want_s0 { REQ_LOOKUP } else { 0 };
        g.ckpt_on_shipout = if want_pages { REQ_PAGE } else { 0 };
        if !start.in_body() {
            g.ckpt_arm_cs = 0;
            g.ckpt_arm_level = 0;
            g.ckpt_arm_again = 0;
        }
        if start == Start::Fresh {
            if let Some(l) = first_line {
                system::set_first_line(g, l);
            }
        }
        if record {
            flashtex_engine::system::record_reads_into(Some(
                journal.unwrap_or_else(ReadLog::keeping_content),
            ));
        }
        // the external effects (`\write18`) are the run's own: from the
        // start or the format point, none yet (a run from S₀ or a page has
        // its point's, `restore_record`); else one in a body would count against every
        // later S₀ of the session
        if !start.in_body() {
            flashtex_engine::system::truncate_external_effects(0);
        }
        // (a run of its own: what the last one noted in missfont.log stays)
        flashtex_engine::system::missfont_run_starts();
        // (the result's type is spelled out: a closure ending in `!` is
        // otherwise inferred as returning `()` by the toolchain CI pins)
        let ran: std::thread::Result<std::convert::Infallible> = match resumed {
            Ok(()) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                match start {
                    Start::Fresh => g.tex_body(),
                    Start::Format => g.run_after_format(),
                    Start::S0 | Start::Page(_) => g.resume_main_control(),
                }
                g.write_intrinsics_report();
                system::final_end(g)
            })),
            Err(e) => {
                Err(Box::new(format!("resuming the output: {e}")) as Box<dyn std::any::Any + Send>)
            }
        };
        flashtex_engine::system::serve_texts(HashMap::new());
        let journal = if record {
            flashtex_engine::system::record_reads(false)
        } else {
            None
        };
        let mut g_regs = std::mem::take(&mut g.host.regs);
        let g_lines = std::mem::take(&mut g.host.lines.log);
        if crate::conv::on() {
            eprintln!("[conv] end: history {}", g.history);
        }
        let mut rep = Report {
            start,
            s0_note,
            check_ms,
            restart_page: match start {
                Start::Page(i) => self.pages.get(i).map(|c| c.pages),
                _ => None,
            },
            ..Report::default()
        };
        match ran {
            Ok(never) => match never {},
            Err(payload) => {
                if let Some(e) = payload.downcast_ref::<EngineExit>() {
                    rep.exit_code = Some(e.0);
                } else if payload.is::<Cancelled>() {
                    rep.cancelled = true;
                } else {
                    let msg = payload
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_else(|| "the engine panicked".into());
                    rep.failure = Some(msg);
                }
            }
        }
        rep.terminal = g.term_out.take_captured();
        rep.notes = g.host.diag.notes_from(0);
        rep.note_spans = crate::diag::note_spans(g, &rep.notes);
        let mut final_pages = None;
        if let Some(o) = g.host.out.take() {
            final_pages = Some(o.doc.pages.clone());
            // the font files the next run is likely to read again
            self.font_cache.retain(&o.doc.fonts.programs_read());
            rep.reports = o.reports.unwrap_or_default();
            // the display list's writer goes with it: its reader sees the end
        }
        // every file closed (written out), as a process's exit leaves them
        g.visit_files(&mut CloseFiles);
        let mut kept = None;
        let mut taken = None;
        let mut new_pages = vec![];
        let mut stopped_files = vec![];
        let mut opens = vec![];
        let mut instances = flashtex_engine::system::instances_since(0);
        let mut restored_files = vec![];
        let mut catalog_dirs = None;
        let mut miss_catalog = None;
        // (`conv::Old::verified`: the checkpoint)
        let mut at = None;
        // (`conv::Old::joined_files` of a run cancelled after its jump)
        let mut joined = None;
        let mut put_aside_back = false;
        let mut old_engine = None;
        if let Some(mut r) = g.host.resident.take() {
            self.fonts = Some(r.fonts);
            catalog_dirs = r.catalog_dirs;
            miss_catalog = r.miss_catalog;
            self.loads
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .end_run();
            kept = r.point;
            taken = r.s0;
            new_pages = r.pages;
            opens = r.opens;
            if let Some(c) = r.conv {
                // (the verdict only with the measurement's notes on: only
                // then are the last run's pages kept to check a claim
                // against, and without them every claim read "UNSOUND")
                if !rep.cancelled && rep.failure.is_none() {
                    if crate::conv::on() {
                        let t = crate::conv::truth(
                            &c,
                            final_pages.as_deref().unwrap_or(&[]),
                            &self.last_pages,
                        );
                        eprintln!("[conv] run: {}; {}", c.summary(), t);
                    } else {
                        eprintln!("[conv] run: {}", c.summary());
                    }
                }
                match c.branch {
                    // cancelled before it converged: the last complete run
                    // stands whole, so that the next edit's run can converge
                    // with it (without it, no run would until one had typeset
                    // the document to its end with no key pressed)
                    Some(b) if rep.cancelled => match g.arena.reattach(b) {
                        Ok(()) => {
                            self.pages.append(&mut later_pages);
                            // (its log too, which `guard_out` leaves: a jump
                            // to its pages goes on from it)
                            for (p, d) in c.old_files {
                                let kept = r.guard.iter().any(|(q, _)| *q == p)
                                    || self.stopped_files.iter().any(|(q, _)| *q == p);
                                if !kept {
                                    r.guard.push((p, Some(d.to_vec())));
                                }
                            }
                        }
                        Err(e) => eprintln!("flashtex-host-unicode: the old run is lost: {e}"),
                    },
                    Some(b) => g.arena.drop_branch(b),
                    None => {}
                }
                at = (c.compare_at.filter(|_| c.verified == Some(true))).map(|i| c.pages[i].id);
                // (the sizes read again: the first test after them tells)
                let again = c.alike.filter(|_| sizes_only && c.old_sizes > 0);
                match c.verified.or(again) {
                    Some(true) => {
                        sized.retain(|(p, _)| !self.sizes_fail.contains(p));
                        self.sizes_pass.extend(sized);
                    }
                    Some(false) => {
                        for (p, _) in sized {
                            self.sizes_pass.remove(&p);
                            self.sizes_fail.insert(p);
                        }
                    }
                    None => {}
                }
                if rep.cancelled && c.jumped.is_some() {
                    joined = Some(c.joined_files);
                }
            }
            if let Some(a) = aside {
                let back = match a.kept {
                    Kept::Branch(b) if rep.cancelled => g.arena.reattach(b),
                    Kept::Branch(b) => {
                        g.arena.drop_branch(b);
                        Err(String::new())
                    }
                    Kept::Engine(e) if rep.cancelled => {
                        old_engine = Some(e);
                        Ok(())
                    }
                    Kept::Engine(_) => Err(String::new()),
                };
                match back {
                    Ok(()) => {
                        (self.s0, self.pages) = (a.s0, a.pages);
                        r.guard
                            .extend(a.logs.into_iter().map(|(p, d)| (p, Some(d))));
                        (taken, kept) = (None, None);
                        put_aside_back = true;
                    }
                    Err(e) if rep.cancelled => {
                        eprintln!("flashtex-host-unicode: the old run is lost: {e}")
                    }
                    Err(_) => {}
                }
            }
            if let Some(files) = &joined {
                // Cancelled after it converged: the old run's pages are this
                // run's, and it is kept as a complete one is. What it had not
                // written again yet of its output files is the old run's.
                let others = r.guard.iter().filter_map(|(p, d)| Some((p, d.as_ref()?)));
                let others = others.filter(|(p, _)| files.iter().all(|f| f.0 != **p));
                // (nor of one the runs write again and again: it holds what
                // this run wrote last)
                let again = |p: &str| opens.iter().filter(|o| *o == p).nth(1).is_some();
                let others = others.filter(|(p, _)| !again(p));
                for (p, d) in files.iter().map(|(p, d)| (p, d)).chain(others) {
                    let Ok(now) = std::fs::read(p) else { continue };
                    if d.len() > now.len() && d.starts_with(&now) {
                        let _ = std::fs::write(p, d);
                        restored_files.push(p.clone());
                    }
                }
            } else if rep.cancelled {
                // the output files as the last complete run left them
                let own = !(start.in_body() || put_aside_back);
                for (p, d) in r.guard {
                    if let Some(now) = own.then(|| std::fs::read(&p).ok()).flatten() {
                        stopped_files.push((p.clone(), now));
                    }
                    let _ = match d {
                        Some(d) => std::fs::write(&p, d),
                        None => std::fs::remove_file(&p),
                    };
                    restored_files.push(p);
                }
            }
        }
        // A file read afresh was read as it is on the disk, not as the text
        // without the edit left out: changed, to the next run, from its start
        let from = match start {
            Start::Page(i) => self.pages.get(i).map_or(0, |c| c.reads.0),
            _ => 0,
        };
        let waited = go_on.then_some(&rewritten);
        for p in left_out.iter().chain(waited).flatten() {
            let read = journal.iter().flat_map(|j| j.files.iter().skip(from));
            let text = self.texts.get(p);
            if read
                .filter(|f| f.path == *p)
                .any(|f| f.content.as_ref() != text)
            {
                self.texts.insert(p.clone(), Arc::default());
            }
        }
        // (a run that was cancelled and leaves the last complete one)
        let undone = rep.cancelled && (start.in_body() || put_aside_back) && joined.is_none();
        if !undone {
            self.stopped_files = stopped_files;
        }
        if undone {
            // the checkpoints of the last complete run stand (the files are
            // its own again); this run's and its journal do not
            new_pages.clear();
            (self.journal, opens, instances) = before;
            g.unfollow_lines(lines_before);
            if let Some(t) = texts_before {
                let texts = std::mem::replace(&mut self.texts, t);
                // (the sizes read before it are as good as the new ones)
                let to = at.and_then(|at| self.pages.iter().find(|c| c.id == at));
                if let Some((c, j)) = to.zip(self.journal.as_mut()) {
                    for f in j.files_mut().iter_mut().take(c.reads.0) {
                        if let Some(t) = texts.get(&f.path).filter(|_| f.size.is_some()) {
                            Arc::make_mut(f).size = Some(t.len() as u64);
                        }
                    }
                }
                self.verified = at.map(|at| Verified { at, texts });
            }
            if self.verified.is_some() {
                (rep.run_again, rep.cancelled) = (true, false);
                self.asked = asked_before;
            }
        } else {
            if joined.is_some() {
                // (nor are the old run's files it had not come to again, as
                // beamer's `.nav`, another program's)
                let own = opens.len();
                for (p, held) in before.1.into_iter().zip(before.2) {
                    if !opens[..own].contains(&p) {
                        opens.push(p);
                        instances.push(held);
                    }
                }
            }
            // the font directories the page checkpoints' lookups by name
            // were made from: this run's catalog's, else (a run that went
            // on from a checkpoint holding a catalog) those checked at its
            // start
            self.named_catalog = match (miss_catalog, catalog_dirs) {
                (Some(h), _) => Some(h),
                (None, None) if g.host.font_mgr.is_some() => self.named_catalog,
                _ => None,
            };
            self.named_dirs = match catalog_dirs {
                Some(d) => Some(d),
                None if g.host.font_mgr.is_some() => self.named_dirs,
                None => None,
            };
        }
        if let Some(mut e) = old_engine {
            // (after `unfollow_lines`: they name the lines they did)
            if let Some(old) = e.g.as_mut() {
                g.hand_names(old);
            }
            self.put_engine(*e);
        }
        rep.run_again |= held_back && !rep.cancelled && rep.failure.is_none();
        self.ran_again = rep.run_again;
        rep.older_inputs = go_on && start.in_body();
        rep.old_sizes = !rep.run_again
            && !undone
            && (journal.iter()).any(|j| self.old_sizes(j, &self.texts).next().is_some());
        if crate::conv::on() && !undone && !rep.cancelled && rep.failure.is_none() {
            self.last_pages = final_pages.unwrap_or_default();
        }
        // (the pointer entries of checkpoints no longer kept go)
        if !self.eqtb_pointers.is_empty() {
            let ids: HashSet<CheckpointId> = self
                .s0
                .iter()
                .map(|s| s.id)
                .chain(self.pages.iter().map(|c| c.id))
                .collect();
            self.eqtb_pointers.retain(|k, _| ids.contains(k));
        }
        if rep.failure.is_some() {
            // a broken run's engine is not used again
            self.clear();
            return rep;
        }
        // what the run wrote is the engine's (a restore cuts it back only
        // while no other program has changed it)
        let mut stamped = HashSet::new();
        for p in restored_files.iter().chain(&opens) {
            if stamped.insert(p.as_str()) {
                flashtex_engine::system::stamp_output(p);
            }
        }
        (self.opens, self.instances) = (opens, instances);
        // (the page checkpoints' records are cut from the last complete
        // run's terminal)
        if !undone {
            self.terminal = rep.terminal.clone();
            self.notes = rep.notes.clone();
        }
        if let Some((id, state, format)) = kept {
            self.point = Some(Point {
                key,
                id,
                state,
                format,
            });
        }
        // S₀, from a cancelled run too (its journal is whole up to S₀, which
        // is all the key reads)
        match taken {
            Some(Ok(t)) => match crate::ckpt::make_key(&t, self.clock, &line) {
                Ok(k) => {
                    let reads = (
                        t.reads.files.len(),
                        t.reads.lookups.len(),
                        t.reads.outputs.len(),
                    );
                    self.sizes_pass.clear();
                    self.s0 = Some(S0 {
                        id: t.id,
                        rec: t.rec,
                        key: k,
                        font_dirs: t.font_dirs,
                        font_files: t.font_files,
                        font_catalog: t.font_catalog,
                        reads,
                        opens: t.opens,
                        dl_on,
                    })
                }
                Err(e) => rep.s0_note = Some(format!("no S0: {e}")),
            },
            Some(Err(e)) => rep.s0_note = Some(format!("no S0: {e}")),
            None if want_s0 => {
                rep.s0_note = Some("no S0: the document's start was not reached".into())
            }
            None => {}
        }
        if self.s0.is_some() {
            self.pages.extend(new_pages);
            if !undone {
                self.journal = journal;
                self.regs = Arc::new(std::mem::take(&mut g_regs));
                self.lines = Arc::new(g_lines);
            }
            // the user's files this run read for the first time
            if let Some(j) = &self.journal {
                for f in j.files.iter() {
                    if let Some(c) = &f.content {
                        self.texts
                            .entry(f.path.clone())
                            .or_insert_with(|| c.clone());
                    }
                }
            }
        } else {
            self.pages.clear();
            self.journal = None;
            self.regs = Arc::default();
            self.lines = Arc::default();
        }
        // (not between a comparison and the run it is for)
        if !rep.run_again {
            self.retain(retention);
        }
        if start == Start::Fresh && !undone {
            // the pages `initialize` cleared and the format left empty go
            // back when the engine is next idle, after the S₀ save that
            // follows the run (`release_zero_pages`)
            self.zero_pages_due = true;
        }
        // (`FLASHTEX_UNICODE_MEMSTAT=1`: what the engine holds after each
        // run, and each thinning pass, `ckpt::thin`, on standard error)
        if std::env::var_os("FLASHTEX_UNICODE_MEMSTAT").is_some() {
            if let Some(g) = self.g.as_ref() {
                let st: Vec<String> = g
                    .arena
                    .mem_stats(None)
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect();
                eprintln!(
                    "[memstat] pages={} saved={} {}",
                    self.pages.len(),
                    g.saved_len(),
                    st.join(" ")
                );
            }
        }
        rep
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The files opened before a persisted S₀ are in no journal: the `.aux` a
    /// run rewrote was taken for the file typed in.
    #[test]
    fn the_runs_own_files_are_not_the_users() {
        let mut e = Engine::new(None, None);
        e.opens = vec!["out/main.aux".into()];
        let text = |t: &str| Arc::new(t.as_bytes().to_vec());
        let now = HashMap::from([
            ("main.tex".to_string(), text("a")),
            ("out/main.aux".to_string(), text("b")),
        ]);
        let served = e.served(Some(&now));
        assert_eq!(served.keys().collect::<Vec<_>>(), ["main.tex"]);
    }
}
