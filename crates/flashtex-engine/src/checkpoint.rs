//! Checkpoints of the whole engine (DESIGN.md §5.1, §5.2).
//!
//! A checkpoint is the word space (`arena.rs`: every array global, plus the
//! scalar globals spilled into its first region) and an [`ExtRecord`] of the
//! state outside it: where every file global's stream stands, pdfTeX's
//! C-part state, the captured terminal, and the external-effect log.
//!
//! * [`Globals::checkpoint`] seals the word space's undo log and records the
//!   host state. It is valid wherever the engine is between commands:
//!   before a run, after one, and at `big_switch`, where
//!   `changes/checkpoint.ch` calls [`Globals::flashtex_checkpoint_hook`].
//! * [`Globals::restore`] puts a retained checkpoint back and keeps the run it
//!   leaves as a detached branch: its later checkpoints, a redo log of the
//!   word space and the tails of its output files.
//!   [`Globals::restore_discard`] is the plain restart that drops them.
//! * [`Globals::redo_to`] is the convergence jump (§5.3): when the live state
//!   equals the old run's at a checkpoint of the branch, jump to the old
//!   run's latest state and keep its checkpoints.
//! * [`Globals::resume_to_end`] continues a restored engine from
//!   `big_switch` to the end of the job.
//!
//! What is *not* restored, because it lives outside the engine and is not
//! the engine's state: files first opened for output after the checkpoint
//! (they keep what was last written until the re-run opens them), and
//! kpathsea's caches. A file closed before the checkpoint and opened again
//! after it is put back, or the restore is refused (`unrestorable`).

use crate::arena::{Branch, CheckpointId, Fill, Spill};
use crate::generated::globals::SCALAR_BYTES;
use crate::generated::Globals;
use crate::pdftex::CState;
use crate::system::{self, AlphaFile, ByteFile, FileSnap, FileVisit, Stream, WordFile};
use std::panic::AssertUnwindSafe;

/// The engine's state outside the word space, at a checkpoint.
#[derive(Clone)]
pub struct ExtRecord {
    /// Every file global, in `visit_files` order.
    pub files: Vec<FileSnap>,
    pub cstate: CState,
    pub terminal_len: usize,
    pub effects_len: usize,
    /// What the run had noted in kpathsea's `missfont.log` (system's
    /// `MISSFONT`): a run that goes on from here notes it again as it ends.
    pub missfont: Vec<u8>,
    pub tex_input_type: bool,
    /// How much of the run's read journal (`system::ReadLog`: files,
    /// lookups, outputs opened) precedes this checkpoint.
    pub reads: (usize, usize, usize),
    /// `pdftex::last_byte_reads()` at this checkpoint.
    pub last_byte_reads: u64,
    /// `pdftex::matrix_uses()` at this checkpoint.
    pub matrix_uses: u64,
    /// `pdftex::garbage()` and `pdftex::unset_reads()` at this checkpoint.
    pub garbage: bool,
    pub unset_reads: u64,
    /// How many first reads of control sequences the read-set holds
    /// (`crate::readset`, DESIGN.md §5.5).
    pub rs: usize,
    /// How many diagnostics side-channel notes precede this checkpoint
    /// (`crate::diag`).
    pub notes: usize,
    /// How many files the run has opened for output (`system::opens_len`).
    pub opens: usize,
    /// The line journal's length, the line numbers of unknown file and the
    /// marked token lists (`crate::lineshift`, DESIGN.md §5.3 rule (c)).
    pub lines: crate::lineshift::Rec,
    /// READ-TRACK's counts and watched level (`crate::dormant`).
    pub dorm: crate::dormant::Dorm,
    /// How many errors the run had issued (`crate::diag::errors`): whether
    /// an old run issued one between two of its checkpoints, which its
    /// `history` cannot tell once an earlier error set it.
    pub errors: u64,
    /// How many times the run had passed a place that raises `history` to
    /// `warning_issued` (`crate::diag::warnings`): whether an old run would
    /// have raised a spotless `history` between two of its checkpoints.
    pub warnings: u64,
    /// The length of the journal of used characters (`crate::marks`).
    pub marks: usize,
}

crate::codec_struct!(ExtRecord {
    files,
    cstate,
    terminal_len,
    effects_len,
    missfont,
    tex_input_type,
    reads,
    last_byte_reads,
    matrix_uses,
    garbage,
    unset_reads,
    rs,
    notes,
    opens,
    lines,
    dorm,
    errors,
    warnings,
    marks
});

/// Where an output position `x` of the old run goes when a convergence
/// jump puts the new run's bytes before the old run's from `len_id` (the
/// file's length at the convergence point) on: bytes from there on move
/// by `d`, the new run's length minus the old run's there. (Every stream
/// is at the file's end at the convergence point -- the test requires it
/// -- so a later position of a stream the old run did not open again is
/// never before `len_id`.)
pub fn shift_out_pos(x: u64, len_id: u64, d: i64) -> u64 {
    if x >= len_id {
        (x as i64 + d) as u64
    } else {
        x
    }
}

/// A file the run opened for output before `rec` and opened for output
/// again after it, so that what is on disk now is a later instance than the
/// one `rec`'s state stands for: for a file open for output at `rec`, its
/// first bytes (the restore keeps them and writes on); for one written and
/// closed before `rec`, what a later `\input` of it reads (a temporary file
/// written, closed and read back, again and again: beamer's `.vrb`,
/// fancyvrb's `VerbatimOut`). Restoring `rec` then cannot give the state it
/// recorded, unless the file is put back.
///
/// Lane BEAMER: such a file closed at `rec`, whose instance there the run
/// kept (`system::instances_at`: taken at its next `\openout`), is put back
/// on disk by the restore, so `rec` is restorable after all: a deck's
/// checkpoints between two fragile frames were all refused, and every edit
/// past the first fragile frame restarted before it (the metropolis demo's
/// last page: 30 pages re-typeset to reach it). `Ok`: what to put back;
/// `Err`: the file whose instance was not kept.
fn rewritten_since(rec: &ExtRecord) -> Result<system::PutBack, String> {
    system::instances_at(rec.opens, &open_outputs(rec))
}

/// Why restoring `rec` cannot give the files the run had there: one
/// `rewritten_since` cannot put back, one a shell command after `rec`
/// changed (`system::changed_by_command_since`, #2867), a command before
/// `rec` that is stale, or a file closed by `rec` that another program
/// changed. `Ok`: what the restore puts back. One rule for the
/// restart point's walk-back (`Globals::restorable`) and the restores'
/// refusal.
fn unrestorable(rec: &ExtRecord) -> Result<system::PutBack, String> {
    let put = rewritten_since(rec).map_err(|p| {
        format!("{p} was opened for output again since the checkpoint (and before it), its instance there not kept")
    })?;
    if let Some(why) = system::changed_by_command_since(rec.effects_len, rec.opens) {
        return Err(why);
    }
    if let Some(why) = system::stale_command_before(rec.effects_len) {
        return Err(format!("{why} before it"));
    }
    // (a file written and closed by `rec`, not opened again after it, that
    // another program changed or removed since: a run from `rec` leaves it
    // so, where a run from scratch writes it)
    match system::closed_output_changed(rec.opens, &open_outputs(rec)) {
        Some(why) => Err(format!("{why} since the run closed it")),
        None => Ok(put),
    }
}

/// The files open for output at `rec`, by `system::out_key`.
fn open_outputs(rec: &ExtRecord) -> Vec<String> {
    rec.files
        .iter()
        .filter_map(|f| match &f.stream {
            Stream::Out { path, .. } => Some(system::out_key(path)),
            _ => None,
        })
        .collect()
}

/// A restore of `rec` relies on what the output files hold: the first
/// `len` bytes of each file open for output there, and the old run's bytes
/// of `also` (the files `restore` keeps the tails of). `Some(why)`: one is
/// not all the engine's (`system::outside_change`: another program wrote
/// it -- an `export` of the same job in the same directory rewrites them
/// all, also while the engine has them open -- or it is gone).
///
/// A file of `also` only that a fatal run set aside is put back too, and
/// named in `revived`: the caller takes its tail and sets it aside again.
fn changed_outside(rec: &ExtRecord, also: &[String], revived: &mut Vec<String>) -> Option<String> {
    let open = || {
        rec.files.iter().filter_map(|f| match &f.stream {
            Stream::Out { path, len, .. } if *len > 0 => Some(path),
            _ => None,
        })
    };
    // a fatal run's PDF, set aside (`system::remove_output`), is back for it,
    // also when the checkpoint had it open and still empty (a preamble
    // `\pdfobj`): the restore keeps the old run's bytes of every file open
    // there (`restore`'s tails). A compile after a fatal one restarts there
    // when the stopped run cut the `.aux` short (#2815).
    system::revive_removed(rec.files.iter().filter_map(|f| match &f.stream {
        Stream::Out { path, .. } => Some(path),
        _ => None,
    }));
    // (and the old run's tail of one it opened after the checkpoint: a PDF
    // opened at the first page, an edit on that page after a fatal run, lane
    // fuzz-2 -- every such compile was cold, "main.pdf is gone")
    revived.extend(system::revive_removed(also.iter()));
    // (a file the old run closed and one of its own commands removed, as
    // `latexminted` deletes minted's `.data.minted`, is as the run left it:
    // the restore's tail of it is that, `TailBytes::Absent`)
    open()
        .chain(also.iter().filter(|p| !system::removed_by_command(p)))
        .find_map(|p| system::outside_change(p))
}

/// Flushes every output stream (before a checkpoint records any).
struct FlushFiles;

/// The first output stream whose buffer holds output, on a file that is
/// `system::no_flush`: a checkpoint now would write out what a run from
/// scratch has not (issue #1550), so none is taken.
struct NoFlush(Option<String>);

impl FileVisit for NoFlush {
    fn alpha(&mut self, f: &mut AlphaFile) {
        if self.0.is_none() {
            self.0 = f.pending_output().filter(|p| system::no_flush(p));
        }
    }
    fn byte(&mut self, f: &mut ByteFile) {
        if self.0.is_none() {
            self.0 = f.pending_output().filter(|p| system::no_flush(p));
        }
    }
    fn word(&mut self, _f: &mut WordFile) {}
}

impl FileVisit for FlushFiles {
    fn alpha(&mut self, f: &mut AlphaFile) {
        f.flush_output()
    }
    fn byte(&mut self, f: &mut ByteFile) {
        f.flush_output()
    }
    fn word(&mut self, _f: &mut WordFile) {}
}

/// Why a checkpoint was taken at `big_switch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Point {
    /// After `\document` expanded: S₀ (§5.1).
    BeginDocument,
    /// After a `\shipout` (§5.2).
    Shipout,
    /// After `Layer::timed_s` of engine time without one (20 ms by
    /// default; §5.2: heavy pages), and before an edited line inside a
    /// vertical box (`Layer::before_edited`).
    Timed,
    /// After `build_page` moved contributions to the current page, between
    /// shipouts (§5.2's checkpoints between pages, at §5.7's segment
    /// boundaries), at least `Layer::segment_s` after the last checkpoint.
    Segment,
    /// Inside `\document`, just after the `.aux` file was opened for
    /// reading (LaTeX's `\IfFileExists` test in `\@input`), before any of
    /// it was read: where a run restarts when only the `.aux` changed (the
    /// previous run rewrote it), instead of from the format.
    Aux,
    /// The first `big_switch` after that `.aux` file was closed: the `.aux`
    /// read is over (L5, `crate::readset`).
    AuxDone,
    /// In the preamble, between two lines of the main file: the input stack
    /// holds the main file alone, its line is used up, no group is open
    /// (`Globals::at_preamble_line_end`). A preamble edit restarts at the
    /// newest one before the edited line instead of from the format
    /// (PREAMBLE-FAST; `incr::Session::preamble_restart`).
    PreambleLine,
    /// After the document's body read one of the user's files whole for a
    /// value (`\pdffilesize`, `\pdffilemoddate`: LaTeX's `\input` takes
    /// the file's size), at the first `build_page` after that read,
    /// whatever the time since the last checkpoint (lane LATE-EDIT): a
    /// place both runs reach alike, where READ-REVALIDATE compares a run
    /// restarted before the read with the old one (`crate::revalidate`)
    /// instead of at the next page's end.
    FileRead,
}

/// What an [`Observer`] asks of the run after a checkpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Continue,
    /// Stop the run here: `resume_to_end`/`run_to_end` return
    /// [`STOPPED`], with the engine at this checkpoint, between two
    /// commands, from where `resume_to_end` continues it.
    Stop,
}

/// Told about every checkpoint the hook takes, S₀ and the preamble's
/// included (`crate::incr`).
pub trait Observer {
    fn on_checkpoint(&mut self, g: &mut Globals, id: CheckpointId, why: Point) -> Action;
    /// Whether newer work waits, whatever the run is protected to.
    fn newer_waits(&self) -> bool {
        false
    }
    /// A page was shipped after which no checkpoint could be taken.
    fn on_page_without_checkpoint(&mut self, _g: &mut Globals) {}
    /// A segment checkpoint is due while `Layer::segment_hold` holds them
    /// back: whether to take it anyway, because the observer would stop the
    /// run there (a preemption point stays one: DESIGN.md §5.2).
    fn take_held_segment(&mut self, _g: &mut Globals) -> bool {
        true
    }
    /// A timed checkpoint is due while `Layer::segment_hold` holds segment
    /// checkpoints back: whether to take it (where retention would keep
    /// it). A timed checkpoint stops no run, so newer work does not take
    /// one here: the next segment or preemption point stops the run.
    fn take_held_timed(&mut self, _g: &mut Globals) -> bool {
        true
    }
    /// A checkpoint before an edited line inside a box is due
    /// (`Layer::before_edited`): whether to take it.
    fn take_boxed(&mut self, _g: &mut Globals) -> bool {
        false
    }
    /// Newer work may wait ([`REQ_PREEMPT`]): whether the observer would
    /// stop the run at a segment checkpoint taken here (it then takes one).
    fn stops_now(&mut self, _g: &mut Globals) -> bool {
        false
    }
    /// The observer as `Any`, to take it back after a run.
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any>;
    /// The pages the run has shipped so far (with those before its start).
    fn shipped(&self) -> usize {
        0
    }
}

/// The exit status of a run an [`Observer`] stopped.
pub const STOPPED: ExitStatus = -2;

/// The unwinding payload of a stopped run.
struct StopRun;

/// Values of `ckpt_request` (changes/checkpoint.ch).
const REQ_LOOKUP: i32 = 1;
const REQ_BEGIN_DOCUMENT: i32 = 2;
const REQ_SHIPOUT: i32 = 3;
const REQ_NOTE_SHIPOUT: i32 = 4;
const REQ_TIMED: i32 = 5;
const REQ_AUX: i32 = 6;
const REQ_SEGMENT: i32 = 7;
/// `Point::FileRead`s asked for by the whole reads of one file, at most
/// (`Globals::note_value_read`).
const FILE_READ_POINTS: usize = 4;
const REQ_AUX_DONE: i32 = 8;
const REQ_PREAMBLE_LINE: i32 = 9;
/// `\document`'s body was pushed (`ckpt_on_arm`): the `.aux` point of a run
/// with no `.aux`, before `\document` looks for it.
const REQ_AUX_ARM: i32 = 10;
/// `\document`'s original body runs under another name (a preamble wrapped
/// `\document` and calls the saved original last): S₀ is taken at the
/// first `big_switch` after `\@nodocument` becomes `\relax`. Asked again
/// after every other request (`Layer::s0_polling`), and kept in the word
/// space at each checkpoint taken meanwhile, so that a run restored there
/// goes on asking. Any other request may take its place.
const REQ_S0_WAIT: i32 = 11;
/// Newer work may wait ([`PREEMPT_HINT`] moved): at this `big_switch`, a
/// segment checkpoint if the observer stops the run here (`stops_now`).
const REQ_PREEMPT: i32 = 12;

/// Bumped by the host's server thread whenever newer work for the engine
/// arrives (a `COMPILE` queued, a `CANCEL`, an `ATTEND`, a `--once` client
/// gone): lane T7-LAST12. A run looks at
/// it where it allocates a node (`dl_note_node`, thousands of times a
/// millisecond, the output routine included) and, when it moved, asks for
/// [`REQ_PREEMPT`]. Before this a running compile noticed newer work only at
/// its segment checkpoints and shipouts, none of them inside the output
/// routine: 2-4 ms on a hyperref page (full-1000 typing, PC), which the next
/// keystroke waited.
pub static PREEMPT_HINT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

thread_local! {
    /// The [`PREEMPT_HINT`] this thread's engine last answered.
    static PREEMPT_SEEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The processor time at the first look that gave way (`read_point_first`).
    static PREEMPT_WAITS: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) };
}

thread_local! {
    /// The last [`Globals::restore`]'s steps, in µs: dropping the pending
    /// restore, the output tails, the terminal and the scalars' spill, the
    /// word space's undo, and the host state (lane T7-HEADROOM, measurement
    /// only).
    static RESTORE_STEPS: std::cell::Cell<[u64; 5]> = const { std::cell::Cell::new([0; 5]) };
}

/// [`RESTORE_STEPS`], cleared.
pub fn take_restore_steps() -> [u64; 5] {
    RESTORE_STEPS.with(|c| c.replace([0; 5]))
}

/// How long newer work may wait for a due `Point::FileRead`, in processor
/// time: a paragraph need not end (a half-typed macro, a loop).
const READ_POINT_WAIT_S: f64 = 0.005;

/// Whether the look for newer work still gives way to a due
/// `Point::FileRead`: for `READ_POINT_WAIT_S` from the first that did.
fn read_point_first() -> bool {
    let now = crate::incr::thread_cpu_s();
    PREEMPT_WAITS.with(|w| {
        let from = w.get().unwrap_or(now);
        w.set(Some(from));
        now - from < READ_POINT_WAIT_S
    })
}

/// Wakes `wait_for_hint`; the lock holds nothing.
static HINTED: (std::sync::Mutex<()>, std::sync::Condvar) =
    (std::sync::Mutex::new(()), std::sync::Condvar::new());

/// Whether the running engine is to look how long it has gone without a
/// checkpoint (`Globals::flashtex_end_long_run`): set [`LOOK_AFTER`] after
/// newer work came. A macro that calls itself without end reaches no
/// checkpoint, and the host answered nothing any more
/// (`\newcommand{}` in a beamer deck's preamble, on the way to
/// `\newcommand{\name}`; pdfTeX never ends there either).
static LOOK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const LOOK_AFTER: std::time::Duration = std::time::Duration::from_millis(100);

/// Engine time without a page (before S₀: without a checkpoint) after which
/// newer work ends a run, at least and at most: between them, a quarter more
/// than the longest time a run of this process took over a page
/// ([`SLOWEST`]: up to 2.4 s for one of `\ce` formulas), the most while none
/// is known. The checkpoints on the way to a page do not count: an
/// environment without its `\end` took hundreds while it read the rest of a
/// book into one box, and none could stop the run, which had not come to the
/// page typed on.
const LONG_PAGE_S: (f64, f64) = (0.2, 3.0);

/// The same for a run from the format until its first checkpoint, late in
/// the preamble.
const LONG_START_S: (f64, f64) = (1.0, 9.0);

/// A page slower than any before is given up too, and starts again with the
/// next key: every so many runs given up in a row ([`GIVEN_UP`]), one gets
/// [`LONG_PAGE_S`]'s most, twice that the next time, and so on up to
/// [`LONGEST_S`] (the app ends a host that was silent for a minute of
/// processor time).
const PATIENT_EACH: u32 = 8;
const LONGEST_S: f64 = 40.0;

/// The longest time over a page, and to a first checkpoint, in microseconds
/// of engine time (0: none yet).
static SLOWEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static SLOWEST_START: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Runs given up in a row, none getting past the page the last one was given
/// up on ([`GIVEN_UP_AT`], the pages it had shipped).
static GIVEN_UP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static GIVEN_UP_AT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How long a run may go on.
fn long_run_s(from_start: bool) -> f64 {
    use std::sync::atomic::Ordering::Relaxed;
    let (known, (least, most)) = if from_start {
        (&SLOWEST_START, LONG_START_S)
    } else {
        (&SLOWEST, LONG_PAGE_S)
    };
    let once = match known.load(Relaxed) {
        0 => most,
        us => (1.25 * us as f64 / 1e6).clamp(least, most),
    };
    let n = GIVEN_UP.load(Relaxed);
    if n % PATIENT_EACH == PATIENT_EACH - 1 {
        (most * f64::from(1u32 << (n / PATIENT_EACH).min(6))).min(LONGEST_S)
    } else {
        once
    }
}

/// Set [`LOOK`] in a while (one timer at a time).
fn look_later() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    static WAITS: AtomicBool = AtomicBool::new(false);
    if WAITS.swap(true, SeqCst) {
        return;
    }
    let timer = || {
        std::thread::sleep(LOOK_AFTER);
        WAITS.store(false, SeqCst);
        LOOK.store(true, SeqCst);
    };
    if std::thread::Builder::new().spawn(timer).is_err() {
        WAITS.store(false, SeqCst);
    }
}

/// Newer work may be waiting for the engine (the host's server thread).
pub fn hint_preempt() {
    look_later();
    PREEMPT_HINT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // (taken, so that a waiter that has just asked is waiting by now)
    drop(HINTED.0.lock().unwrap_or_else(|e| e.into_inner()));
    HINTED.1.notify_all();
}

/// Wait until `until`, until newer work waits (`stop`) or until there is
/// nothing to wait for any more (`over`), both asked at the start and after
/// each `hint_preempt`. Whether newer work waits.
pub fn wait_for_hint(
    until: std::time::Instant,
    over: &dyn Fn() -> bool,
    stop: &mut dyn FnMut() -> bool,
) -> bool {
    let _busy = crate::busy::enter(crate::busy::Part::Idle);
    let mut held = HINTED.0.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if stop() {
            return true;
        }
        let left = until.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() || over() {
            return false;
        }
        held = HINTED
            .1
            .wait_timeout(held, left)
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
}

/// `hash_base` (tex.web §222): `active_base + 256 + 256 + 1`, the same in
/// every configuration.
const HASH_BASE: i32 = 514;

/// The old run's bytes of an output file from `base` on: its length at
/// the restore target, or 0 (the whole file) when it was not open there or
/// the old run opened it again after the target.
struct Tail {
    path: String,
    base: u64,
    bytes: TailBytes,
    /// A fatal run had set the file aside (`system::remove_output`): the
    /// old run left it gone.
    removed: bool,
}

/// The old run's bytes of an output file from `base` on. A file open at the
/// restore target and not opened again since keeps them itself (`Kept`), so
/// a restore costs the same whatever the size of the PDF. Any other file's
/// are read at the restore or, where the file system can clone a file in
/// O(1) (APFS's `clonefile`), a clone of the whole file is made, read only
/// if `redo_to` needs it.
enum TailBytes {
    /// The bytes, and the file they came from (whose spare buffer they
    /// return to when dropped).
    Read(Vec<u8>, String),
    Clone(String),
    /// Kept by the file itself past its logical end (`system::keep_tail`):
    /// a tail from the file's length at the restore target on.
    Kept(String),
    /// No file: the old run closed it and one of its own commands removed
    /// it (`system::removed_by_command`; minted's `.data.minted`, which
    /// `latexminted` deletes). Putting the old run's state back removes
    /// the file; its bytes are not kept.
    Absent,
}

/// A file up to so long is read whole for its tail, a longer one cloned.
const TAIL_READ: u64 = 256 << 10;

impl TailBytes {
    fn take(path: &str, from: u64) -> Result<TailBytes, String> {
        system::file_trace(|| format!("tail {path} from {from} disk {:?}", system::disk_len(path)));
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // Not in the document's directory: a new file there would change
        // its listing, which the lookups' key watches (`host::Key::dirs`).
        let dst = std::env::temp_dir()
            .join(format!("flashtex-tail-{}-{n}", std::process::id()))
            .to_string_lossy()
            .into_owned();
        let buf = SPARE_TAILS.with(|s| s.borrow_mut().remove(path).unwrap_or_default());
        if let Some(len) = system::logical_len(path) {
            // (bytes past the file's logical end are stale: not a clone)
            let mut b = read_tail_into(path, from, buf)?;
            b.truncate(len.saturating_sub(from) as usize);
            return Ok(TailBytes::Read(b, path.to_string()));
        }
        // (a small file is read: a clone is made and removed in the time of
        // several such reads)
        let small = system::disk_len(path).is_some_and(|n| n <= TAIL_READ);
        if !small && system::clone_file(path, &dst) {
            return Ok(TailBytes::Clone(dst));
        }
        Ok(TailBytes::Read(
            read_tail_into(path, from, buf)?,
            path.to_string(),
        ))
    }

    /// Bytes `skip..` of the tail that starts at `base`.
    fn get(&self, base: u64, skip: u64) -> Result<Vec<u8>, String> {
        match self {
            TailBytes::Read(b, _) => Ok(b.get(skip as usize..).unwrap_or(&[]).to_vec()),
            TailBytes::Clone(p) => read_tail(p, base + skip),
            TailBytes::Kept(p) => system::kept_tail(p, base, skip),
            TailBytes::Absent => Err("the old run left no file".into()),
        }
    }
}

impl Drop for TailBytes {
    fn drop(&mut self) {
        match self {
            TailBytes::Clone(p) => {
                let _ = std::fs::remove_file(p);
            }
            TailBytes::Kept(p) => system::drop_kept_tail(p),
            TailBytes::Absent => {}
            // keep the buffer for the next restore's tail of the same file,
            // while the spares fit in SPARE_TAILS_MAX
            TailBytes::Read(b, path) => SPARE_TAILS.with(|s| {
                let mut s = s.borrow_mut();
                let others: usize = s
                    .iter()
                    .filter(|(k, _)| *k != path)
                    .map(|(_, v)| v.capacity())
                    .sum();
                if others + b.capacity() <= SPARE_TAILS_MAX {
                    s.insert(std::mem::take(path), std::mem::take(b));
                } else {
                    s.remove(path.as_str());
                }
            }),
        }
    }
}

thread_local! {
    /// The buffers of the last restore's output tails that were read
    /// (`TailBytes::Read`), by file, for the next restore's tails of the
    /// same files. A fresh buffer each keystroke had the kernel map and zero
    /// it again, once the host's heap was small enough for glibc to give the
    /// freed one back (review of #1300, when every restore read the PDF's
    /// tail: 9-12 ms at p95 of a plain-1000 restore, against 2-5 ms).
    static SPARE_TAILS: std::cell::RefCell<std::collections::HashMap<String, Vec<u8>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// The most the spare tail buffers hold together. They are outside the undo
/// logs' budget (DESIGN.md §5.2), so they are capped instead: a buffer that
/// does not fit is freed, and that file's next tail read into a fresh one.
const SPARE_TAILS_MAX: usize = 64 << 20;

/// Drop the spare tail buffers (a Low Memory mode's idle trim,
/// `crate::profile`): the next restore reads its tails into fresh buffers.
pub fn drop_spare_tails() {
    SPARE_TAILS.with(|s| s.borrow_mut().clear());
}

/// Bytes the spare tail buffers hold (memory accounting).
pub fn spare_tail_bytes() -> usize {
    SPARE_TAILS.with(|s| s.borrow().values().map(|v| v.capacity()).sum())
}

/// A branch detached by `restore`, until `redo_to` or another restore.
pub struct Pending {
    branch: Branch,
    /// The old run's latest host state.
    live: ExtRecord,
    /// The old run's bytes of every file open for output at the restore
    /// target or at the old run's end, or opened for output between them,
    /// from the file's length at the target on (from 0 where it was not
    /// open there, or was opened again).
    tails: Vec<Tail>,
    terminal_tail: (usize, Vec<u8>),
    /// The old run's diagnostics notes from the restore target on (their
    /// count there, the notes).
    notes_tail: (usize, Vec<std::sync::Arc<crate::diag::Note>>),
    /// The old run's used characters (`crate::marks`) likewise.
    marks_tail: (usize, Vec<u32>),
    /// Host records of the detached checkpoints.
    records: Vec<(CheckpointId, ExtRecord)>,
    /// The old run's output opens (`system::opens_since`) from the
    /// target's count on.
    /// (with the instances kept beside them, `system::instances_since`)
    opens_tail: (usize, Vec<String>, Vec<Option<system::Instance>>),
    /// The read-set of the old run (at its latest state).
    rs_old: crate::readset::ReadSet,
    /// The old run's external effects (`\write18`, pipes) from the
    /// target's count on, which the restore cuts and a reattach puts back:
    /// the next compile's barrier test counts them (`incr`'s
    /// `old_effects_end`).
    effects_tail: (usize, Vec<system::ExternalEffect>),
}

/// The anchor's bookkeeping `Globals::forget_anchor` clears
/// (`Globals::anchor_state`).
pub struct AnchorState {
    s0: Option<CheckpointId>,
    s0_reads: Option<system::ReadLog>,
    aux_point: Option<CheckpointId>,
    aux_path: Option<String>,
    aux_armed: bool,
    aux_close_rs: Option<usize>,
    aux_done: Option<CheckpointId>,
    aux_done_pending: bool,
    preamble_file_closed: bool,
    preamble_line_pending: bool,
    s0_polling: bool,
}

impl AnchorState {
    /// The anchor it keeps: the `.aux` point, else S₀ (`incr::Session::take_s0`).
    pub fn anchor(&self) -> Option<CheckpointId> {
        self.aux_point.or(self.s0)
    }

    /// The read-set count it keeps, moved by `d` (a read-set spliced before
    /// it: `incr::Session::pre_patch_jump`).
    pub fn shift_rs(&mut self, d: i64) {
        if let Some(n) = self.aux_close_rs.as_mut() {
            *n = (*n as i64 + d) as usize;
        }
    }
}

/// The checkpoint layer's bookkeeping, kept in `Globals::arena.extra`.
#[derive(Default)]
pub struct Layer {
    records: Vec<(CheckpointId, ExtRecord)>,
    pending: Option<Pending>,
    /// The control sequence whose expansion arms S₀ (`document`).
    arm_name: Option<Vec<u8>>,
    /// Checkpoints taken by the hook, in order, with why. Only those still
    /// retained (or pending) are kept: the others go once they are as many
    /// as those (`hook_checkpoint`), so a long session does not grow it.
    pub taken: Vec<(CheckpointId, Point)>,
    /// Per checkpoint: `hi_mem_min - lo_mem_max` there, and the run's
    /// `capacity::mem_debt` when it was taken (raised by a convergence
    /// that keeps it, `crate::incr`). Pruned as `taken` is.
    mem_rooms: std::collections::HashMap<CheckpointId, (i32, i32)>,
    /// The debt of the run a `restore` left (pending), for a reattach.
    pending_debt: i32,
    /// S₀, once taken.
    pub s0: Option<CheckpointId>,
    /// The read-set when S₀ was taken.
    pub s0_reads: Option<system::ReadLog>,
    /// At S₀ and at the `.aux` point: the files the run had written and
    /// closed, with their content there (`host::written_before`, S₀'s key
    /// takes them). Read when the checkpoint is taken: the run may write
    /// them again before it ends, when the key is made (#1348). At most
    /// the current S₀'s and `.aux` point's; `host::make_key` takes its
    /// entry.
    pub written_at: Vec<(CheckpointId, crate::host::Written)>,
    /// Take a checkpoint at the `.aux` point of this run (`Point::Aux`).
    pub want_aux_point: bool,
    /// The `.aux` point, once taken.
    pub aux_point: Option<CheckpointId>,
    /// The checkpoint `REQ_AUX_ARM` took where `\document`'s body was
    /// pushed, before it looked for an `.aux` (there was none). A run
    /// restored there (`aux_at_arm`) that opens an `.aux` takes the `.aux`
    /// point at that open, as a run that had found one from the start
    /// (`note_aux_open`), and says so (`aux_moved`): the session anchors at
    /// it from then on (`incr::Session::after_run`).
    pub arm_point: Option<CheckpointId>,
    pub aux_at_arm: bool,
    pub aux_moved: bool,
    /// How many files the run had read when `\document`'s body was pushed
    /// (`REQ_AUX_ARM`), before `\document` looks for the `.aux`: a whole
    /// read from there to the anchor (its `\IfFileExists`, whose l3
    /// lookup takes `\pdffilesize`) is the journal's, not S₀'s key's
    /// (`host::make_key`, `incr::Session::take_s0`).
    pub arm_reads: Option<usize>,
    /// The checkpoint where `\document`'s body was pushed (the `.aux`
    /// point itself in a run with no `.aux`): where a run restarts when a
    /// whole read made between there and the anchor changed
    /// (`incr::Session::arm_window`).
    pub arm_ck: Option<CheckpointId>,
    /// Stop the run with `EngineExit(-1)` right after S₀ is taken.
    pub stop_at_s0: bool,
    /// Errors the hook met (a checkpoint it could not take).
    pub errors: Vec<String>,
    /// Hash of the whole word space at each checkpoint the hook takes, for
    /// the bit-identity tests (costly: off by default).
    pub hash_states: bool,
    pub state_hashes: Vec<(CheckpointId, [u64; 2])>,
    /// Time spent taking checkpoints, in seconds.
    pub seconds: f64,
    /// When the current run started, and how far into it S₀ was taken.
    pub run_started: Option<std::time::Instant>,
    pub s0_elapsed: f64,
    /// Seconds into the current run at which each shipout finished (the
    /// next `big_switch`), when noted.
    pub shipout_times: Vec<f64>,
    /// What checkpoints cost, and what they hold.
    pub stats: Stats,
    /// Told about every checkpoint the hook takes.
    pub observer: Option<Box<dyn Observer>>,
    /// Take a checkpoint when this much engine time has passed without
    /// one (checked when a line is read: `system::input_ln`); 0 = never.
    pub timed_s: f64,
    /// Ask whether one is due at each raw object written too
    /// (`note_raw_object`): set for a run of `\end{document}` alone, where
    /// LaTeX's tagging writes the structure of the whole document without
    /// reading a line.
    pub timed_at_objects: bool,
    /// When the last checkpoint was taken.
    pub last_checkpoint: Option<std::time::Instant>,
    /// The thread's CPU time when the last page was shipped (before S₀: when
    /// the last checkpoint was taken), or when the run started.
    pub last_page_cpu: f64,
    /// Whether this run has taken a checkpoint or started from one.
    pub has_checkpoint: bool,
    /// The run was left in the middle of a command, for newer work
    /// (`Globals::flashtex_end_long_run`).
    pub given_up: bool,
    /// When the last timed checkpoint due was held back
    /// (`Observer::take_held_timed`): the next is due `timed_s` later.
    pub timed_held_at: Option<std::time::Instant>,
    /// Segment checkpoints (`Point::Segment`): the least engine time since
    /// the last checkpoint for one to be taken.
    pub segment_s: f64,
    /// Preamble line checkpoints (`Point::PreambleLine`): the least engine
    /// time since the last checkpoint for one to be taken; `None`: none.
    pub preamble_line_s: Option<f64>,
    /// An input file closed back into the main file since the last
    /// preamble line checkpoint: the next one is taken whatever the time
    /// (one after every line that loads a package, which retention keeps).
    pub preamble_file_closed: bool,
    /// A line of the main file was read (or an input file closed back into
    /// it) in the preamble, and its `Point::PreambleLine` is still to be
    /// taken: kept apart from `ckpt_request`, which other requests
    /// (`build_page`'s segments, the timed ones) take over, so that the
    /// line's checkpoint is asked for again after them.
    preamble_line_pending: bool,
    /// PREAMBLE-MIDLINE (`crate::midline`): what `input_ln` did with the
    /// main file's current line, the mid-line checkpoints taken, and one
    /// to take at once (after a refill).
    pub main_read: std::cell::Cell<Option<crate::midline::MainRead>>,
    pub midlines: Vec<(CheckpointId, crate::midline::MidLine)>,
    pub midline_force: bool,
    /// READ-TRACK (`crate::dormant`): the run's counts.
    pub dorm: crate::dormant::Counts,
    /// PREAMBLE-PATCH (`incr::PrePatch`): a run restarted in the preamble
    /// takes a checkpoint at the end of this line of the main file, the
    /// first after the edited ones, where the read-set begins a segment;
    /// the checkpoints so taken, with their lines; and the line of the one
    /// being taken, while it is (for the observer, which may stop the run
    /// there).
    pub pre_force_line: Option<i32>,
    pub pre_qs: Vec<(CheckpointId, i32)>,
    pub pre_q_taking: Option<i32>,
    /// Segment checkpoints only where the observer stops the run
    /// (`Observer::take_held_segment`; `crate::incr`: an edit's run until its
    /// edited page has shipped).
    pub segment_hold: bool,
    /// Where the lines before a keystroke's edited ones begin (file,
    /// offset; `crate::incr` sets them for its first pass). As such a line
    /// is read while a vertical box is being made (`in_vertical_box`), one
    /// checkpoint at the first command after it, unless the last is less
    /// than `segment_s` old: `build_page`, whose end is where a segment
    /// checkpoint is taken, does not run there, so that a key late in a
    /// long boxed proof typeset the whole of it before its own line again.
    pub before_edited: Vec<(String, u64)>,
    /// A whole read of one of the user's files in the body
    /// (`note_value_read`) since the last `Point::FileRead`: the next
    /// `build_page` takes one.
    pub file_read_due: bool,
    /// Lines read (`input_ln`) so far, and when the last checkpoint was
    /// taken: a segment checkpoint needs a line read since the last one
    /// (two checkpoints with the same input consumed are the same restart
    /// point, and the later one is the better).
    pub lines: u64,
    pub lines_at_checkpoint: u64,
    /// The read-set of the run (`crate::readset`), and for the `.aux` it
    /// reads at the `.aux` point: its path, whether its close is still to
    /// be noted (a run from the `.aux` point), the read-set's length then,
    /// and the checkpoint after it (`Point::AuxDone`).
    pub rs: crate::readset::ReadSet,
    pub aux_path: Option<String>,
    pub aux_armed: bool,
    pub aux_close_rs: Option<usize>,
    pub aux_done: Option<CheckpointId>,
    aux_done_pending: bool,
    /// `REQ_S0_WAIT`: S₀ is due once `\@nodocument` is `\relax`.
    s0_polling: bool,
    /// `\@nodocument`'s control sequence, once looked up.
    nodoc_cs: Option<Option<i32>>,
}

impl Layer {
    /// Whether `timed_s` of engine time has passed since the last checkpoint
    /// (or since the last timed one held back).
    fn timed_due(&self) -> bool {
        self.timed_s > 0.0
            && self
                .last_checkpoint
                .max(self.timed_held_at)
                .is_some_and(|t| t.elapsed().as_secs_f64() >= self.timed_s)
    }

    /// Whether `segment_s` has passed since the last checkpoint.
    fn segment_due(&self) -> bool {
        self.last_checkpoint
            .is_some_and(|t| t.elapsed().as_secs_f64() >= self.segment_s)
    }
}

/// Where the time of `checkpoint` goes, and how much of the word space each
/// interval wrote (DESIGN.md §5.2's sizing: chunks per page, by array).
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub count: u64,
    /// Flushing and recording the file streams.
    pub files_s: f64,
    /// Copying pdfTeX's C-part state.
    pub cstate_s: f64,
    /// Spilling the scalars and sealing the undo log.
    pub seal_s: f64,
    /// The same, in this thread's CPU time (the machine may be busy).
    pub seal_cpu_s: f64,
    /// Chunks written in the intervals the checkpoints closed.
    pub dirty_chunks: u64,
    /// Checkpoints taken between shipouts (`Point::Segment`), and those
    /// requested but not taken.
    pub segments: u64,
    pub segments_skipped: u64,
    /// Segment checkpoints due but held back (`Layer::segment_hold`).
    pub segments_held: u64,
    /// Timed checkpoints due but held back (`Observer::take_held_timed`).
    pub timed_held: u64,
    /// The thread CPU time of the whole of `checkpoint` (the host state,
    /// the scalars, the seal).
    pub total_cpu_s: f64,
    /// The same, by the array each chunk starts in.
    pub dirty_by_region: std::collections::BTreeMap<&'static str, u64>,
}

impl Stats {
    pub fn json(&self) -> String {
        let mut regions: Vec<_> = self.dirty_by_region.iter().collect();
        regions.sort_by_key(|r| std::cmp::Reverse(*r.1));
        let top: Vec<String> = regions
            .iter()
            .take(8)
            .map(|(k, v)| format!("{k:?}:{v}"))
            .collect();
        format!(
            "{{\"checkpoints\":{},\"segments\":{},\"segments_skipped\":{},\"segments_held\":{},\"timed_held\":{},\"total_cpu_s\":{:.6},\"files_s\":{:.6},\"cstate_s\":{:.6},\"seal_s\":{:.6},\"seal_cpu_s\":{:.6},\"dirty_chunks\":{},\"dirty_by_region\":{{{}}}}}",
            self.count,
            self.segments,
            self.segments_skipped,
            self.segments_held,
            self.timed_held,
            self.total_cpu_s,
            self.files_s,
            self.cstate_s,
            self.seal_s,
            self.seal_cpu_s,
            self.dirty_chunks,
            top.join(",")
        )
    }
}

/// What `resume_to_end` and `run_to_end` return: the process exit status
/// pdfTeX would have ended with (-1 if the host stopped the run at S₀).
pub type ExitStatus = i32;

struct SnapFiles {
    out: Vec<FileSnap>,
    err: Option<String>,
}

impl SnapFiles {
    fn push(&mut self, r: Result<FileSnap, String>) {
        match r {
            Ok(s) => self.out.push(s),
            Err(e) => {
                self.err.get_or_insert(e);
                self.out.push(empty_snap());
            }
        }
    }
}

fn empty_snap() -> FileSnap {
    FileSnap {
        buf: 0,
        line: vec![],
        pos: 0,
        have_line: false,
        at_eof: false,
        err: 0,
        stream: Stream::None,
    }
}

impl FileVisit for SnapFiles {
    fn alpha(&mut self, f: &mut AlphaFile) {
        let r = f.snapshot();
        self.push(r)
    }
    fn byte(&mut self, f: &mut ByteFile) {
        let r = f.snapshot();
        self.push(r)
    }
    fn word(&mut self, f: &mut WordFile) {
        let r = f.snapshot();
        self.push(r)
    }
}

struct RestoreFiles<'a> {
    snaps: &'a [FileSnap],
    i: usize,
    err: Option<String>,
}

impl RestoreFiles<'_> {
    fn next(&mut self) -> &FileSnap {
        self.i += 1;
        &self.snaps[self.i - 1]
    }
    fn note(&mut self, r: Result<(), String>) {
        if let Err(e) = r {
            self.err.get_or_insert(e);
        }
    }
}

impl FileVisit for RestoreFiles<'_> {
    fn alpha(&mut self, f: &mut AlphaFile) {
        let s = self.next().clone();
        let r = f.restore(&s);
        self.note(r)
    }
    fn byte(&mut self, f: &mut ByteFile) {
        let s = self.next().clone();
        let r = f.restore(&s);
        self.note(r)
    }
    fn word(&mut self, f: &mut WordFile) {
        let s = self.next().clone();
        let r = f.restore(&s);
        self.note(r)
    }
}

/// Bytes `from..` of `path`.
fn read_tail(path: &str, from: u64) -> Result<Vec<u8>, String> {
    read_tail_into(path, from, Vec::new())
}

/// Bytes `from..` of the file at `path`, read into `buf` (cleared; its
/// capacity is reused): only the tail is read, once.
fn read_tail_into(path: &str, from: u64, mut buf: Vec<u8>) -> Result<Vec<u8>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let e = |x: std::io::Error| format!("{path}: {x}");
    let mut f = std::fs::File::open(path).map_err(e)?;
    let len = f.metadata().map_err(e)?.len();
    buf.clear();
    if from < len {
        buf.reserve((len - from) as usize);
        f.seek(SeekFrom::Start(from)).map_err(e)?;
        f.read_to_end(&mut buf).map_err(e)?;
    }
    Ok(buf)
}

/// The convergence jump's comparison, made ahead (`Globals::jump_adopt`):
/// each differing chunk's byte offset and the old run's bytes there, and
/// the scalar region it compared.
pub struct Adopt {
    chunks: Vec<(usize, Vec<u8>)>,
    scalars: Vec<u8>,
}

/// The old run's bytes of every chunk `d` found differing.
fn adopt_of(d: &crate::arena::ChunkDiff) -> Vec<(usize, Vec<u8>)> {
    d.differing
        .iter()
        .map(|&(c, old, _)| {
            // SAFETY: `old` points at a whole chunk owned by the arena or
            // the branch, unchanged until `d` is dropped.
            let b =
                unsafe { std::slice::from_raw_parts(old as *const u8, crate::arena::CHUNK_BYTES) };
            ((c as usize) << crate::arena::CHUNK_SHIFT, b.to_vec())
        })
        .collect()
}

impl Globals {
    fn put_layer(&mut self, l: Layer) {
        self.arena.extra = Some(Box::new(l));
    }

    /// The checkpoint layer's bookkeeping (created on first use).
    pub fn layer(&mut self) -> &mut Layer {
        if self.arena.extra.is_none() {
            self.put_layer(Layer::default());
        }
        self.arena
            .extra
            .as_mut()
            .unwrap()
            .downcast_mut::<Layer>()
            .expect("arena.extra holds the checkpoint layer")
    }

    pub(crate) fn layer_ref(&self) -> Option<&Layer> {
        self.arena.extra.as_ref()?.downcast_ref::<Layer>()
    }

    /// The live word space against the old run's at checkpoint `old` of the
    /// branch the last `restore` detached (the convergence test's first
    /// part, `Arena::diff_branch`). Spills the scalars first.
    pub fn diff_pending(&mut self, old: CheckpointId) -> Result<crate::arena::ChunkDiff, String> {
        self.spill_scalars();
        let l = self.layer_ref().ok_or("no checkpoint layer")?;
        let p = l.pending.as_ref().ok_or("no restore is pending")?;
        self.arena.diff_branch(&p.branch, old)
    }

    /// [`diff_pending`](Self::diff_pending), asking `stop` while it works:
    /// `Ok(None)` when it said to stop. (The display list's side table is
    /// compared node by node by the structural comparison instead:
    /// `pending_side_written`, `pending_old_chunks`.)
    pub fn diff_pending_until(
        &mut self,
        old: CheckpointId,
        stop: &mut dyn FnMut() -> bool,
    ) -> Result<Option<crate::arena::ChunkDiff>, String> {
        self.spill_scalars();
        let l = self.layer_ref().ok_or("no checkpoint layer")?;
        let p = l.pending.as_ref().ok_or("no restore is pending")?;
        self.arena.diff_branch_until(&p.branch, old, stop)
    }

    /// The chunks of the display list's side table (`dl_side`) that either
    /// run wrote since the pending restore's target, by chunk: elsewhere the
    /// old run's state at `old` holds what the live one does.
    pub fn pending_side_written(&self, old: CheckpointId) -> Result<Vec<u64>, String> {
        let l = self.layer_ref().ok_or("no checkpoint layer")?;
        let p = l.pending.as_ref().ok_or("no restore is pending")?;
        self.arena.branch_written(&p.branch, old, "dl_side")
    }

    /// The old run's value at `old` of the chunks `cs` (sorted, from
    /// `pending_side_written`): `Ok(None)` when `stop` said to stop.
    pub fn pending_old_chunks(
        &self,
        old: CheckpointId,
        cs: &[u32],
        stop: &mut dyn FnMut() -> bool,
    ) -> Result<Option<std::collections::HashMap<u32, Vec<u64>>>, String> {
        let l = self.layer_ref().ok_or("no checkpoint layer")?;
        let p = l.pending.as_ref().ok_or("no restore is pending")?;
        self.arena.branch_old_chunks(&p.branch, old, cs, stop)
    }

    /// Mark the pending branch's records, and its end, as holding memory
    /// that may differ from a scratch run's (`pdftex::garbage`): a
    /// comparison let the variable-size memory differ, and the jump or the
    /// reattach makes the old run's states this run's from there on, so
    /// every restore of one of them, in this compile or a later one,
    /// carries the mark (lane REVIEW).
    pub fn taint_pending(&mut self) {
        if self.layer_ref().is_none() {
            return;
        }
        if let Some(p) = self.layer().pending.as_mut() {
            for (_, r) in p.records.iter_mut() {
                r.garbage = true;
            }
            p.live.garbage = true;
        }
    }

    /// The host record of checkpoint `old` of the pending branch.
    pub fn pending_record(&self, old: CheckpointId) -> Option<ExtRecord> {
        let p = self.layer_ref()?.pending.as_ref()?;
        if p.branch.ids().first() == Some(&old) {
            return self
                .layer_ref()?
                .records
                .iter()
                .rev()
                .find(|(i, _)| *i == old)
                .map(|(_, r)| r.clone());
        }
        p.records
            .iter()
            .find(|(i, _)| *i == old)
            .map(|(_, r)| r.clone())
    }

    /// The old run's read-set (at its latest state), while a restore is
    /// pending (PREAMBLE-PATCH: where the old run first read a name).
    pub fn pending_rs(&self) -> Option<&crate::readset::ReadSet> {
        Some(&self.layer_ref()?.pending.as_ref()?.rs_old)
    }

    /// Set checkpoint `id`'s journal counts (a persisted S₀ opened with a
    /// journal rebuilt from its key, `incr::Session::open_s0`).
    pub fn set_record_reads(&mut self, id: CheckpointId, reads: (usize, usize, usize)) {
        for (i, r) in self.layer().records.iter_mut() {
            if *i == id {
                r.reads = reads;
            }
        }
    }

    /// The checkpoints of the pending branch (the restore target first).
    pub fn pending_ids(&self) -> Vec<CheckpointId> {
        self.layer_ref()
            .and_then(|l| l.pending.as_ref())
            .map(|p| p.branch.ids().to_vec())
            .unwrap_or_default()
    }

    /// The bytes the pending branch holds (`arena::Branch::bytes`; 0: none).
    pub fn pending_bytes(&self) -> usize {
        self.layer_ref()
            .and_then(|l| l.pending.as_ref())
            .map_or(0, |p| p.branch.bytes())
    }

    /// Is a restore's branch (the old run's future) pending?
    pub fn has_pending(&self) -> bool {
        self.layer_ref().is_some_and(|l| l.pending.is_some())
    }

    /// Drop the pending branch (the old run's future): the new run will
    /// not converge.
    pub fn abandon_pending(&mut self) {
        self.drop_pending();
    }

    /// Copy the scalar globals into the word space's scalar region, through
    /// the barrier. Every reading of the word space starts here, so the free
    /// list of one-word nodes is first made one chain again
    /// (`changes/lazyflush.ch` (3)): from here on every word is the one
    /// pdftex.web's walking `flush_list` would have left.
    pub fn spill_scalars(&mut self) {
        self.flashtex_merge_free();
        let mut sp = Spill {
            buf: Vec::with_capacity(SCALAR_BYTES),
        };
        self.visit_scalars(&mut sp);
        assert_eq!(sp.buf.len(), SCALAR_BYTES);
        self.arena.write_through(0, &sp.buf);
    }

    /// Read the scalar globals back from the scalar region.
    /// `now` says which state it is.
    pub fn fill_scalars(&mut self, now: crate::boxmemo::Now) {
        // (the state's: under a lazy reattach, the old run's, `arena::Lazy`)
        let img = self.arena.read_state(0, SCALAR_BYTES);
        let mut f = Fill { src: &img, pos: 0 };
        self.visit_scalars(&mut f);
        // The one piece of process state outside the word space that the
        // program sets (tex.ch [49.1265]): kpathsea's mktex discard flag,
        // as the restored state's `\batchmode` (or other mode) left it.
        crate::system::set_mktex_discard(self.kpse_make_tex_discard_errors);
        // A BOX-MEMO recording cannot span a restore (BOX-MEMO.md §6).
        crate::boxmemo::after_restore(self, now);
    }

    /// The whole engine state as bytes (scalars spilled first): what "bit
    /// identical" compares.
    pub fn state_bytes(&mut self) -> &[u8] {
        self.spill_scalars();
        self.arena.bytes()
    }

    /// A hash of `state_bytes` (every nonzero chunk of the word space).
    pub fn state_hash(&mut self) -> [u64; 2] {
        self.spill_scalars();
        self.arena.hash_nonzero()
    }

    /// The host state now.
    pub fn capture_ext(&mut self) -> Result<ExtRecord, String> {
        let _m = crate::memstat::scope(crate::memstat::tag::RECORD);
        let t = std::time::Instant::now();
        // Every stream flushed before any is recorded: streams on one file
        // (LaTeX's `\tableofcontents` twice opens the `.toc` twice) then
        // record the file's length alike, not what each had flushed.
        let mut nf = NoFlush(None);
        self.visit_files(&mut nf);
        if let Some(p) = nf.0 {
            return Err(format!(
                "cannot checkpoint: {p} holds output not written out, and is read while open"
            ));
        }
        self.visit_files(&mut FlushFiles);
        let mut v = SnapFiles {
            out: vec![],
            err: None,
        };
        self.visit_files(&mut v);
        if let Some(e) = v.err {
            return Err(format!("cannot checkpoint: {e}"));
        }
        let t1 = std::time::Instant::now();
        let cstate = crate::pdftex::snapshot_state()?;
        let s = &mut self.layer().stats;
        s.files_s += (t1 - t).as_secs_f64();
        s.cstate_s += t1.elapsed().as_secs_f64();
        Ok(ExtRecord {
            files: v.out,
            cstate,
            terminal_len: system::terminal_len(),
            effects_len: system::external_effects_len(),
            missfont: system::missfont_bytes(),
            tex_input_type: system::tex_input_type(),
            reads: system::reads_len(),
            last_byte_reads: crate::pdftex::last_byte_reads(),
            matrix_uses: crate::pdftex::matrix_uses(),
            garbage: crate::pdftex::garbage(),
            unset_reads: crate::pdftex::unset_reads(),
            rs: self.layer().rs.len(),
            notes: crate::diag::len(),
            opens: system::opens_len(),
            lines: {
                let mut l = crate::lineshift::record(self);
                l.regs = self.host.rs.record();
                l
            },
            dorm: self.dorm_record(),
            errors: crate::diag::errors(),
            warnings: crate::diag::warnings(),
            marks: crate::marks::cut(),
        })
    }

    /// Put the host state of `rec` back.
    pub fn restore_ext(&mut self, rec: &ExtRecord) -> Result<(), String> {
        // (each stream is reopened as `rec` has it: `system::mark_ahead`)
        system::clear_ahead();
        let mut v = RestoreFiles {
            snaps: &rec.files,
            i: 0,
            err: None,
        };
        self.visit_files(&mut v);
        let err = v.err;
        crate::pdftex::restore_state(rec.cstate.clone());
        system::truncate_terminal(rec.terminal_len);
        crate::diag::truncate(rec.notes);
        crate::diag::set_errors(rec.errors);
        crate::diag::set_warnings(rec.warnings);
        crate::marks::truncate(rec.marks);
        system::truncate_external_effects(rec.effects_len);
        system::set_missfont(&rec.missfont);
        system::set_tex_input_type_flag(rec.tex_input_type);
        system::truncate_opens(rec.opens);
        system::forget_open_instances(&open_outputs(rec));
        crate::pdftex::set_last_byte_reads(rec.last_byte_reads);
        crate::pdftex::set_matrix_uses(rec.matrix_uses);
        crate::pdftex::set_garbage(rec.garbage);
        crate::pdftex::set_unset_reads(rec.unset_reads);
        // (a read before the restore target asks for nothing: a run from
        // there takes no `Point::FileRead` for it)
        self.layer().file_read_due = false;
        self.layer().rs.truncate(rec.rs);
        // (`crate::midline`: set again from a mid-line point's record)
        self.layer().main_read.set(None);
        crate::lineshift::restore(self, &rec.lines);
        self.host.rs.restore(&rec.lines.regs);
        // (another run from here on: `crate::dormant`)
        self.dorm_new_epoch();
        match err {
            Some(e) => Err(format!("cannot restore the files: {e}")),
            None => Ok(()),
        }
    }

    /// Whether checkpoint `id` can be restored as far as the output files
    /// go (`unrestorable`): the restart point walks back past those that
    /// cannot (`incr::Session::restart_point`).
    pub fn restorable(&mut self, id: CheckpointId) -> bool {
        // (the record's opens count alone: no copy of the record)
        self.layer()
            .records
            .iter()
            .rev()
            .find(|(i, _)| *i == id)
            .is_some_and(|(_, r)| unrestorable(r).is_ok())
    }

    /// Why [`restorable`](Self::restorable) says no (`None`: it does not):
    /// `unrestorable`'s reason.
    pub fn unrestorable_why(&mut self, id: CheckpointId) -> Option<String> {
        match self.layer().records.iter().rev().find(|(i, _)| *i == id) {
            None => Some("no record".into()),
            Some((_, r)) => unrestorable(r).err(),
        }
    }

    /// Take a checkpoint now. The engine must be between commands (before
    /// or after a run, or inside `flashtex_checkpoint_hook`).
    pub fn checkpoint(&mut self) -> Result<CheckpointId, String> {
        self.checkpoint_as(false)
    }

    /// [`checkpoint`](Self::checkpoint) for one its taker drops again soon
    /// with [`drop_checkpoint`](Self::drop_checkpoint), within a stretch of
    /// the run (the intrinsics verifier's, one per check): the word space's
    /// open log is not sealed (`Arena::checkpoint_nested`), so the check
    /// costs the chunks it writes, not every chunk written since the last
    /// page's checkpoint (#2141).
    pub fn checkpoint_nested(&mut self) -> Result<CheckpointId, String> {
        self.checkpoint_as(true)
    }

    fn checkpoint_as(&mut self, nested: bool) -> Result<CheckpointId, String> {
        let cpu0 = crate::incr::thread_cpu_s();
        // (READ-TRACK: the watch, armed in the state taken)
        self.dorm_arm();
        let ext = self.capture_ext()?;
        let t = std::time::Instant::now();
        let cpu = crate::incr::thread_cpu_s();
        self.spill_scalars();
        let dirty = self.arena.open_log_len() as u64;
        // Measurement only (FLASHTEX_CHECKPOINT_REGIONS=1): the dirty chunks
        // by array, for sizing (docs/evidence/p4-l1-2026-09-29).
        static REGIONS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let regions =
            *REGIONS.get_or_init(|| std::env::var_os("FLASHTEX_CHECKPOINT_REGIONS").is_some());
        let by = if !regions || self.arena.checkpoint_ids().is_empty() {
            vec![]
        } else {
            self.arena.open_log_by_region()
        };
        let id = if nested {
            self.arena.checkpoint_nested()
        } else {
            self.arena.checkpoint()
        };
        let l = self.layer();
        l.stats.seal_s += t.elapsed().as_secs_f64();
        let cpu1 = crate::incr::thread_cpu_s();
        l.stats.seal_cpu_s += cpu1 - cpu;
        l.stats.total_cpu_s += cpu1 - cpu0;
        l.stats.count += 1;
        l.stats.dirty_chunks += dirty;
        for (k, v) in by {
            *l.stats.dirty_by_region.entry(k).or_default() += v as u64;
        }
        l.records.push((id, ext));
        // (#2309: the room there, and the debt the run carries, for a
        // later convergence's near-limit check; only the retained and
        // pending ones are kept, as for `taken`)
        let room = (self.cap_room(), crate::capacity::mem_debt());
        let pending = self
            .layer_ref()
            .and_then(|l| l.pending.as_ref())
            .map_or(0, |p| p.branch.ids().len());
        if self.layer().mem_rooms.len() >= 2 * (self.arena.checkpoint_ids().len() + pending) + 64 {
            let mut keep: std::collections::HashSet<CheckpointId> =
                self.arena.checkpoint_ids().iter().copied().collect();
            keep.extend(self.pending_ids());
            self.layer().mem_rooms.retain(|i, _| keep.contains(i));
        }
        self.layer().mem_rooms.insert(id, room);
        Ok(id)
    }

    /// #2309: the room a checkpoint's history had, `hi_mem_min -
    /// lo_mem_max` there less the debt it carries (`capacity::mem_debt`);
    /// `None` for one this process did not take (S₀ or S₁ opened from a
    /// file).
    pub fn mem_room_of(&self, id: CheckpointId) -> Option<i32> {
        let (room, debt) = *self.layer_ref()?.mem_rooms.get(&id)?;
        Some(room - debt)
    }

    /// #2309: checkpoints `ids` now stand for a history that had `d` words
    /// less room than their allocator shows (a convergence kept them).
    pub fn add_mem_debt(&mut self, ids: &[CheckpointId], d: i32) {
        let l = self.layer();
        for id in ids {
            if let Some(r) = l.mem_rooms.get_mut(id) {
                r.1 = r.1.saturating_add(d);
            }
        }
    }

    /// A restore to `id`: the run goes on with its debt.
    fn restore_mem_debt(&mut self, id: CheckpointId) {
        let d = self
            .layer_ref()
            .and_then(|l| l.mem_rooms.get(&id))
            .map_or(0, |r| r.1);
        crate::capacity::set_mem_debt(d);
    }

    /// Memory accounting (`crate::memstat`, lane P4-MEMORY): the word
    /// space and logs (`Arena::mem_stats`), the host records, the detached
    /// branch, the terminal.
    pub fn mem_stats(&self) -> Vec<(&'static str, i64)> {
        let l = match self.layer_ref() {
            Some(l) => l,
            None => return self.arena.mem_stats(None),
        };
        let mut v = self.arena.mem_stats(l.pending.as_ref().map(|p| &p.branch));
        let lines = |rs: &[(CheckpointId, ExtRecord)]| -> usize {
            rs.iter()
                .map(|(_, r)| r.files.iter().map(|f| f.line.capacity()).sum::<usize>())
                .sum()
        };
        v.push(("records", l.records.len() as i64));
        v.push(("record_lines", lines(&l.records) as i64));
        if let Some(p) = &l.pending {
            v.push(("pending_records", p.records.len() as i64));
            v.push(("pending_record_lines", lines(&p.records) as i64));
            let tails: usize = p
                .tails
                .iter()
                .map(|t| match &t.bytes {
                    TailBytes::Read(b, _) => b.capacity(),
                    TailBytes::Clone(_) | TailBytes::Kept(_) | TailBytes::Absent => 0,
                })
                .sum();
            v.push(("pending_tails_read", tails as i64));
            v.push(("pending_terminal_tail", p.terminal_tail.1.capacity() as i64));
        }
        v.push(("spare_tails", spare_tail_bytes() as i64));
        v.push(("terminal", system::terminal_len() as i64));
        v.push(("taken", l.taken.len() as i64));
        v
    }

    /// The retained checkpoints, oldest first.
    pub fn checkpoints(&self) -> Vec<CheckpointId> {
        self.arena.checkpoint_ids().to_vec()
    }

    /// `f` on the record of checkpoint `id`, if it has one.
    pub fn patch_record(&mut self, id: CheckpointId, f: &mut dyn FnMut(&mut ExtRecord)) {
        for (i, r) in self.layer().records.iter_mut() {
            if *i == id {
                f(r);
            }
        }
    }

    /// READ-TRACK (`crate::dormant::apply`): `f` on the record of every
    /// checkpoint of the live chain after `id`.
    pub fn patch_records_after(&mut self, id: CheckpointId, f: &mut dyn FnMut(&mut ExtRecord)) {
        self.patch_records_upto(id, None, f)
    }

    /// `patch_records_after`, up to checkpoint `to` (included) when not
    /// `None` (RECONVERGE: the old run's records after a barrier stay its
    /// own).
    pub fn patch_records_upto(
        &mut self,
        id: CheckpointId,
        to: Option<CheckpointId>,
        f: &mut dyn FnMut(&mut ExtRecord),
    ) {
        let chain = self.arena.checkpoint_ids().to_vec();
        let Some(at) = chain.iter().position(|&i| i == id) else {
            return;
        };
        let end = to
            .and_then(|t| chain.iter().position(|&i| i == t))
            .map_or(chain.len(), |e| e + 1);
        let after: std::collections::HashSet<CheckpointId> =
            chain[at + 1..end.max(at + 1)].iter().copied().collect();
        for (i, r) in self.layer().records.iter_mut() {
            if after.contains(i) {
                f(r);
            }
        }
    }

    /// The host record of checkpoint `id`.
    pub fn record_of(&mut self, id: CheckpointId) -> Result<ExtRecord, String> {
        self.record(id).cloned()
    }

    /// [`Self::record_of`], borrowed: a search looks at about ten of them at
    /// every keystroke, and a copy is most of what each look costs.
    pub fn record(&mut self, id: CheckpointId) -> Result<&ExtRecord, String> {
        self.layer()
            .records
            .iter()
            .rev()
            .find(|(i, _)| *i == id)
            .map(|(_, r)| r)
            .ok_or_else(|| format!("checkpoint {id} has no host record"))
    }

    fn drop_pending(&mut self) {
        if let Some(p) = self.layer().pending.take() {
            self.arena.drop_branch(p.branch);
        }
        system::guard_outputs(vec![]);
    }

    /// Whether `restore(id)` would refuse what `restore_discard(id)` takes:
    /// an output file the run opened after `id` that another program changed
    /// or removed since (`changed_outside`'s `also`). For a restart that
    /// may keep the run or not (`incr`'s hold of the old run).
    /// (`Some(why)`: it would)
    pub fn later_outputs_changed(&mut self, id: CheckpointId) -> Option<String> {
        let rec = match self.record_of(id) {
            Ok(rec) => rec,
            Err(e) => return Some(e),
        };
        let mut later = system::opens_since(rec.opens);
        later.extend(system::outputs_since(rec.reads.2));
        later
            .iter()
            .filter(|p| !p.is_empty() && !system::removed_by_command(p))
            .find_map(|p| system::outside_change(p))
    }

    /// Restore checkpoint `id` and drop every later one: the plain restart.
    pub fn restore_discard(&mut self, id: CheckpointId) -> Result<(), String> {
        system::file_trace(|| format!("restore_discard {id}"));
        let rec = self.record_of(id)?;
        let put = unrestorable(&rec).map_err(|why| format!("checkpoint {id}: {why}"))?;
        if let Some(why) = changed_outside(&rec, &[], &mut vec![]) {
            return Err(why);
        }
        self.drop_pending();
        self.arena.restore_discard(id)?;
        self.fill_scalars(crate::boxmemo::Now::At(id));
        let keep: std::collections::HashSet<CheckpointId> =
            self.arena.checkpoint_ids().iter().copied().collect();
        self.layer().records.retain(|(i, _)| keep.contains(i));
        self.restore_ext(&rec)?;
        self.restore_mem_debt(id);
        system::put_back_instances(&put)
    }

    /// Why the run since the last `restore` cannot go back to its own
    /// checkpoint `id` with the old run still detached (`go_back`; `None`:
    /// it can). After `id` it may have opened no file for output and run no
    /// command: then no file it truncated has to be put back as it was at
    /// `id`, and the old run's tails and guards are what they were there.
    pub fn go_back_blocked(&mut self, id: CheckpointId) -> Option<String> {
        let rec = match self.record_of(id) {
            Ok(rec) => rec,
            Err(e) => return Some(e),
        };
        let ids = self.arena.checkpoint_ids().to_vec();
        let pos = |id: CheckpointId| ids.iter().position(|&i| i == id);
        let Some(l) = self.layer_ref() else {
            return Some("no checkpoint layer".into());
        };
        let target = l.pending.as_ref().and_then(|p| p.branch.ids().first());
        let (Some(from), Some(to)) = (target.and_then(|&t| pos(t)), pos(id)) else {
            return Some("no run to go back in".into());
        };
        if to <= from {
            return Some(format!("{id} is not the run's own"));
        }
        // (what names a place the run came by after `id`)
        let named = [l.s0, l.aux_point, l.aux_done, l.arm_point];
        let after = |i: CheckpointId| pos(i) > Some(to);
        if l.aux_armed
            || named.into_iter().flatten().any(after)
            || l.pre_qs.iter().any(|q| after(q.0))
        {
            return Some("the document's start comes after it".into());
        }
        if system::opens_since(rec.opens).iter().any(|k| !k.is_empty())
            || !system::outputs_since(rec.reads.2).is_empty()
        {
            return Some("the run opened a file for output after it".into());
        }
        if system::external_effects_len() != rec.effects_len {
            return Some("the run had an external effect after it".into());
        }
        if let Err(why) = unrestorable(&rec) {
            return Some(why);
        }
        changed_outside(&rec, &[], &mut vec![])
    }

    /// The run since the last `restore` goes back to its own checkpoint
    /// `id`: `restore_discard` within that run. The old run stays detached
    /// (`Pending`): the run is where it was at `id`, as one just come there,
    /// and can still converge with the old run or be abandoned for it.
    /// `go_back_blocked` said that it can.
    ///
    /// The detached branch hangs from the restore target, which is before
    /// `id`: only logs after `id` are rewound and freed, so the branch's
    /// ids, logs and redo, and the live logs from the target to `id`, are as
    /// they were (`Arena::reattach`, `converge` and `diff_branch` read
    /// nothing else). An output file's old bytes that the run has written
    /// over since the target are in memory (`system::Keep::saved`, a prefix
    /// of the tail that only grows), those after them still on disk: cutting
    /// the file's logical end back changes neither.
    pub fn go_back(&mut self, id: CheckpointId) -> Result<(), String> {
        system::file_trace(|| format!("go_back {id}"));
        let rec = self.record_of(id)?;
        let put = unrestorable(&rec).map_err(|why| format!("checkpoint {id}: {why}"))?;
        self.arena.restore_discard(id)?;
        self.fill_scalars(crate::boxmemo::Now::At(id));
        let keep: std::collections::HashSet<CheckpointId> =
            self.arena.checkpoint_ids().iter().copied().collect();
        self.layer().records.retain(|(i, _)| keep.contains(i));
        self.restore_ext(&rec)?;
        self.restore_mem_debt(id);
        system::put_back_instances(&put)
    }

    /// Restore checkpoint `id`, keeping the run it leaves (its later
    /// checkpoints, the word space's redo log, its output files' tails) so
    /// that `redo_to` can jump back to it.
    pub fn restore(&mut self, id: CheckpointId) -> Result<(), String> {
        let _m = crate::memstat::scope(crate::memstat::tag::BRANCH);
        let t0 = std::time::Instant::now();
        // A lazy reattach (`reattach_pending_lazily`) stays lazy only for a
        // restore the word space takes from it (`Arena::restores_lazily`: to
        // its target, before it, or after it from a prepared restore), and
        // only while what the host state's capture reads of the word space
        // is the scalars (filled from the state): the conditionals' lines
        // `lineshift::marks` reads from `mem` when they nest deeper than its
        // tags.
        if self.arena.lazy_target().is_some()
            && (!self.arena.restores_lazily(id) || crate::lineshift::marks_read_mem(self))
        {
            self.arena.materialize();
        }
        system::file_trace(|| format!("restore {id}"));
        let rec = self.record_of(id)?;
        let put = unrestorable(&rec).map_err(|why| format!("checkpoint {id}: {why}"))?;
        let mut read_back = system::opens_since(rec.opens);
        read_back.extend(system::outputs_since(rec.reads.2));
        let mut revived = vec![];
        if let Some(why) = changed_outside(&rec, &read_back, &mut revived) {
            for p in &revived {
                system::remove_output(p);
            }
            return Err(why);
        }
        self.drop_pending();
        let t_drop = t0.elapsed();
        let live = self.capture_ext()?;
        // The old run's output beyond what the target had written: every
        // file open for output at the target (it may have been closed
        // since) or at the old run's end, and every file it opened for
        // output after the target -- whole, as a file it opened again
        // after the target (its content before is gone).
        let later = system::opens_since(rec.opens);
        let mut tails: Vec<Tail> = vec![];
        let have = |tails: &[Tail], p: &str| {
            let k = system::out_key(p);
            tails.iter().any(|t| system::out_key(&t.path) == k)
        };
        for f in &rec.files {
            if let Stream::Out { path, len, .. } = &f.stream {
                if have(&tails, path) {
                    continue;
                }
                let reopened = later.contains(&system::out_key(path));
                let base = if reopened { 0 } else { *len };
                // (from the target's length on: kept by the file itself,
                // nothing read or cut now; see `system::Logical`. So is a
                // file open but still empty at the target: a page-0 restart's
                // PDF and hyperref's `.out`, which were read whole (APFS:
                // cloned, and the clone deleted at the next restore) at every
                // keystroke; lane T7-LETTERSTART)
                let bytes = if !reopened {
                    system::keep_tail(path, base)?;
                    TailBytes::Kept(path.clone())
                } else {
                    TailBytes::take(path, base)?
                };
                tails.push(Tail {
                    path: path.clone(),
                    base,
                    bytes,
                    removed: false,
                });
            }
        }
        for f in &live.files {
            if let Stream::Out { path, .. } = &f.stream {
                if !have(&tails, path) {
                    tails.push(Tail {
                        path: path.clone(),
                        base: 0,
                        bytes: TailBytes::take(path, 0)?,
                        removed: false,
                    });
                }
            }
        }
        // Files the old run opened for output after the target and has
        // closed since.
        let mut closed = later.clone();
        closed.extend(system::outputs_since(rec.reads.2));
        // One that a command of the old run removed after it closed it is
        // put back as that: no file (`TailBytes::Absent`).
        for path in closed {
            if !have(&tails, &path) {
                let bytes = if system::removed_by_command(&path) {
                    Some(TailBytes::Absent)
                } else {
                    TailBytes::take(&path, 0).ok()
                };
                if let Some(bytes) = bytes {
                    tails.push(Tail {
                        path,
                        base: 0,
                        bytes,
                        removed: false,
                    });
                }
            }
        }
        // A file a fatal run had set aside, put back for its tail: gone
        // again, as the old run left it (the new run creates it when it
        // opens it; `reattach_pending` writes it back from the tail, and
        // sets it aside again).
        for p in &revived {
            let k = system::out_key(p);
            for t in tails.iter_mut().filter(|t| system::out_key(&t.path) == k) {
                t.removed = true;
            }
            system::remove_output(p);
        }
        // A file the tails hold from its length at the target on, which the
        // new run opens for output again (truncating it), must keep its
        // first bytes for `reattach_pending`.
        system::guard_outputs(
            tails
                .iter()
                .filter(|t| t.base > 0)
                .map(|t| t.path.clone())
                .collect(),
        );
        let opens_tail = (rec.opens, later, system::instances_since(rec.opens));
        let t_tails = t0.elapsed();
        let term = system::terminal_bytes();
        let terminal_tail = (
            rec.terminal_len,
            term.get(rec.terminal_len..).unwrap_or(&[]).to_vec(),
        );
        let notes_tail = (rec.notes, crate::diag::notes_from(rec.notes));
        let marks_tail = (rec.marks, crate::marks::since(rec.marks));
        let effects_tail = (
            rec.effects_len,
            system::external_effects_since(rec.effects_len),
        );
        let rs_old = self.layer().rs.clone();
        self.spill_scalars();
        let t_pre = t0.elapsed();
        let branch = self.arena.restore_branch(id)?;
        self.fill_scalars(crate::boxmemo::Now::At(id));
        let t_branch = t0.elapsed();
        let detached_ids: std::collections::HashSet<CheckpointId> =
            branch.ids()[1..].iter().copied().collect();
        let layer = self.layer();
        let (records, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut layer.records)
            .into_iter()
            .partition(|(i, _)| detached_ids.contains(i));
        layer.records = kept;
        layer.pending = Some(Pending {
            branch,
            live,
            tails,
            terminal_tail,
            notes_tail,
            marks_tail,
            records,
            rs_old,
            opens_tail,
            effects_tail,
        });
        self.layer().pending_debt = crate::capacity::mem_debt();
        self.restore_mem_debt(id);
        let r = self
            .restore_ext(&rec)
            .and_then(|()| system::put_back_instances(&put));
        {
            let us = |d: std::time::Duration| d.as_micros() as u64;
            let all = t0.elapsed();
            RESTORE_STEPS.with(|c| {
                c.set([
                    us(t_drop),
                    us(t_tails - t_drop),
                    us(t_pre - t_tails),
                    us(t_branch - t_pre),
                    us(all - t_branch),
                ])
            });
        }
        if std::env::var_os("FLASHTEX_INCR_DEBUG").is_some() {
            let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
            eprintln!(
                "[ckpt] restore {id}: drop pending {:.2}, output tails {:.2}, terminal and spill {:.2}, undo {:.2} ({} logs), host state {:.2} ms",
                ms(t_drop),
                ms(t_tails - t_drop),
                ms(t_pre - t_tails),
                ms(t_branch - t_pre),
                self.arena.checkpoint_ids().len(),
                ms(t0.elapsed() - t_branch)
            );
        }
        r
    }

    /// Why `reattach_pending` cannot put the old run's files back (`None`:
    /// it can): a file whose first bytes its tail continues was changed by
    /// another program; a file it would write whole (or remove) that
    /// another program has written since the engine last wrote it (the
    /// user's `.toc`, written while the compile was stopped: then the
    /// paused run is settled, and the next pass reads that file as it is);
    /// or a file the abandoned run opened for output
    /// (truncated) that no tail holds -- the old run had it closed at the
    /// restore target and never opened it again (a temporary file an edit
    /// writes once more), so its old content is gone, and the record of
    /// that open would go with the abandoned run's (#1348).
    pub fn reattach_blocked(&mut self) -> Option<String> {
        self.reattach_blocked_()
    }

    /// Whether the old run (the branch the last `restore` detached) opened
    /// `key` (a `system::out_key`) for output at an open position in
    /// `from..to`, in its numbering (`ExtRecord::opens`,
    /// `system::FileRead::opens`). `false` when no restore is pending or
    /// the range starts before the restore target.
    pub fn old_reopened(&self, key: &str, from: usize, to: usize) -> bool {
        let Some(p) = self.layer_ref().and_then(|l| l.pending.as_ref()) else {
            return false;
        };
        let (t0, v) = (p.opens_tail.0, &p.opens_tail.1);
        if from < t0 {
            return false;
        }
        let (a, b) = ((from - t0).min(v.len()), to.saturating_sub(t0).min(v.len()));
        a < b && v[a..b].iter().any(|k| k == key)
    }

    /// The abandoned run died and set output files aside
    /// (`system::remove_output`): those the old run's tails are of are put
    /// back, to be written over with its bytes (`reattach_pending`).
    pub fn revive_pending_outputs(&mut self) {
        let paths: Vec<String> = self
            .layer_ref()
            .and_then(|l| l.pending.as_ref())
            .map(|p| p.tails.iter().map(|t| t.path.clone()).collect())
            .unwrap_or_default();
        system::revive_removed(&paths);
    }

    fn reattach_blocked_(&mut self) -> Option<String> {
        let p = self.layer_ref()?.pending.as_ref()?;
        // (a tail kept from 0 -- a file the old run opened after the
        // restore target, or still empty there -- is written over whole, or
        // removed (`TailBytes::Absent`): not one another program has
        // written since the engine last did, whose bytes would be lost and
        // which a run from scratch reads as it is; `system::written_by_other`)
        if let Some(why) = p.tails.iter().find_map(|t| {
            if t.base > 0 {
                system::outside_change(&t.path)
            } else {
                system::written_by_other(&t.path)
            }
        }) {
            return Some(why);
        }
        let held: std::collections::HashSet<String> =
            p.tails.iter().map(|t| system::out_key(&t.path)).collect();
        system::opens_since(p.opens_tail.0)
            .into_iter()
            .find(|k| !k.is_empty() && !held.contains(k))
            .map(|k| {
                format!("{k} was opened for output by the abandoned run, and no tail holds it")
            })
    }

    /// Why `redo_to` cannot take the old run's later bytes (`None`: it
    /// can): a file whose tail the restore kept in the file
    /// (`system::keep_tail`) was changed by another program since (an
    /// `export` in the same directory), so its bytes past the new run's
    /// are no longer the old run's. As for a restore (`changed_outside`),
    /// the caller then runs from scratch.
    pub fn jump_blocked(&self) -> Option<String> {
        self.layer_ref()?
            .pending
            .as_ref()?
            .tails
            .iter()
            .filter(|t| matches!(t.bytes, TailBytes::Kept(_)))
            .find_map(|t| system::outside_change(&t.path))
    }

    /// Abandon the run since the last `restore`: back to the old run's
    /// latest state, with its checkpoints, host records, output files,
    /// terminal and read-set, as if the restore had not happened. A tail kept
    /// in its file (`system::keep_tail`) gets back only the old bytes the
    /// abandoned run wrote over, then its old length (`put_back_kept`): this
    /// replaces #1608's deferred tails, which left the old bytes unwritten
    /// here and handed them to the next restore, because a restore no
    /// longer reads a tail it can keep in the file.
    pub fn reattach_pending(&mut self) -> Result<(), String> {
        self.reattach_pending_with(false)
    }

    /// `reattach_pending` for a compile that restores next (an abandoned
    /// run: `incr::Session::compile`): the word space's part waits
    /// (`arena::Lazy`), so that a restore to the same target copies nothing
    /// in or out. The caller makes it whole (`Arena::materialize`) if it
    /// does not restore after all.
    pub fn reattach_pending_lazily(&mut self) -> Result<(), String> {
        self.reattach_pending_with(true)
    }

    fn reattach_pending_with(&mut self, lazy: bool) -> Result<(), String> {
        if let Some(why) = self.reattach_blocked() {
            return Err(format!("reattach: {why}"));
        }
        let Some(p) = self.layer().pending.take() else {
            return Err("reattach: no restore is pending".into());
        };
        system::file_trace(|| "reattach_pending".into());
        let t0 = std::time::Instant::now();
        let Pending {
            branch,
            live,
            tails,
            terminal_tail,
            notes_tail,
            marks_tail,
            records,
            rs_old,
            opens_tail,
            effects_tail,
        } = p;
        self.spill_scalars();
        if lazy {
            self.arena.reattach_lazy(branch)?;
        } else {
            self.arena.reattach(branch)?;
        }
        let t_branch = t0.elapsed();
        self.fill_scalars(crate::boxmemo::Now::OldRun);
        let keep: std::collections::HashSet<CheckpointId> =
            self.arena.checkpoint_ids().iter().copied().collect();
        {
            let layer = self.layer();
            layer.records.retain(|(i, _)| keep.contains(i));
            for (i, r) in records {
                if keep.contains(&i) {
                    layer.records.push((i, r));
                }
            }
            layer.rs = rs_old;
            crate::capacity::set_mem_debt(layer.pending_debt);
        }
        // Before `restore_ext`, which drops the abandoned run's output
        // buffers unwritten: the files are the old run's again.
        for t in &tails {
            use std::io::{Seek, Write};
            if matches!(t.bytes, TailBytes::Absent) {
                system::put_back_absent(&t.path)?;
                continue;
            }
            // The first `base` bytes are on disk unless the abandoned run
            // opened the file for output again (`guard_outputs` kept them).
            let (from, head) = match system::guarded(&t.path) {
                Some(g) if t.base > 0 => {
                    let head = g
                        .get(..t.base as usize)
                        .ok_or_else(|| format!("{}: shorter than at the restore", t.path))?;
                    (0, head.to_vec())
                }
                _ => (t.base, vec![]),
            };
            // (a tail kept from 0, a file empty at the restore target,
            // likewise: the abandoned run wrote over it in place, or kept
            // it all before it truncated it, `system::before_truncate`)
            if (from > 0 || t.base == 0)
                && matches!(t.bytes, TailBytes::Kept(_))
                && system::disk_len(&t.path).unwrap_or(0) >= from
                && system::put_back_kept(&t.path, t.base)?
            {
                continue;
            }
            // (read before the file is cut: a kept tail is partly on disk)
            let old = t.bytes.get(t.base, 0)?;
            let mut h = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(&t.path)
                .map_err(|e| format!("{}: {e}", t.path))?;
            system::file_trace(|| {
                format!(
                    "reattach {} base {} from {from} disk {:?}",
                    t.path,
                    t.base,
                    system::disk_len(&t.path)
                )
            });
            if from > 0 && system::disk_len(&t.path).unwrap_or(0) < from {
                return Err(format!(
                    "reattach: {} is shorter than at the restore",
                    t.path
                ));
            }
            // In place, then the length once (`system::Logical`: a reader
            // never sees the file cut and written on).
            h.seek(std::io::SeekFrom::Start(from))
                .map_err(|e| format!("{}: {e}", t.path))?;
            h.write_all(&head).map_err(|e| format!("{}: {e}", t.path))?;
            h.write_all(&old).map_err(|e| format!("{}: {e}", t.path))?;
            let end = from + (head.len() + old.len()) as u64;
            if system::disk_len(&t.path) != Some(end) {
                h.set_len(end).map_err(|e| format!("{}: {e}", t.path))?;
            }
            drop(h);
            system::logical_settled(&t.path);
            system::stamp_output(&t.path);
            if t.removed {
                // (the old run's again: gone, set aside for a later restore)
                system::remove_output(&t.path);
            }
        }
        let t_tails = t0.elapsed();
        system::guard_outputs(vec![]);
        system::truncate_terminal(terminal_tail.0);
        system::append_terminal(&terminal_tail.1);
        crate::diag::truncate(notes_tail.0);
        crate::diag::append(&notes_tail.1, 0);
        crate::marks::truncate(marks_tail.0);
        crate::marks::append(&marks_tail.1);
        system::truncate_opens(opens_tail.0);
        system::append_opens_kept(&opens_tail.1, &opens_tail.2);
        system::truncate_external_effects(effects_tail.0);
        system::append_external_effects(&effects_tail.1);
        let r = self.restore_ext(&live);
        if std::env::var_os("FLASHTEX_INCR_DEBUG").is_some() {
            let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
            eprintln!(
                "[ckpt] reattach: branch {:.2}, output tails {:.2}, host state {:.2} ms",
                ms(t_branch),
                ms(t_tails - t_branch),
                ms(t0.elapsed() - t_tails)
            );
        }
        r
    }

    /// The old run's bytes `from..to` of output file `path`, from the
    /// branch the last `restore` detached (`None`: not kept).
    pub fn pending_old_bytes(&self, path: &str, from: u64, to: u64) -> Option<Vec<u8>> {
        let p = self.layer_ref()?.pending.as_ref()?;
        let t = p.tails.iter().find(|t| t.path == path)?;
        let skip = from.checked_sub(t.base)?;
        let b = t.bytes.get(t.base, skip).ok()?;
        b.get(..to.checked_sub(from)? as usize).map(|s| s.to_vec())
    }

    /// The old run's kept bytes of output file `path`, from the branch the
    /// last `restore` detached: where they begin (its length at the
    /// restore target, or 0) and all of them from there to the old run's
    /// end (`None`: not kept). `crate::revalidate` compares a file closed
    /// since the target with them.
    pub fn pending_old_tail(&self, path: &str) -> Option<(u64, Vec<u8>)> {
        let p = self.layer_ref()?.pending.as_ref()?;
        let k = system::out_key(path);
        let t = p.tails.iter().find(|t| system::out_key(&t.path) == k)?;
        Some((t.base, t.bytes.get(t.base, 0).ok()?))
    }

    /// Whether the old run left no output file `path`, one of its own
    /// commands having removed it after the restore target
    /// (`TailBytes::Absent`).
    pub fn pending_old_absent(&self, path: &str) -> bool {
        let Some(p) = self.layer_ref().and_then(|l| l.pending.as_ref()) else {
            return false;
        };
        let k = system::out_key(path);
        p.tails
            .iter()
            .any(|t| system::out_key(&t.path) == k && matches!(t.bytes, TailBytes::Absent))
    }

    /// Where the old run's kept bytes of output file `path` begin (its
    /// length at the restore target; 0 when it was not open there or the
    /// old run opened it again after it), from the branch the last
    /// `restore` detached (`None`: not kept). Before it, the file holds
    /// the bytes both runs had at the target.
    pub fn pending_old_base(&self, path: &str) -> Option<u64> {
        let p = self.layer_ref()?.pending.as_ref()?;
        let k = system::out_key(path);
        p.tails
            .iter()
            .find(|t| system::out_key(&t.path) == k && !matches!(t.bytes, TailBytes::Absent))
            .map(|t| t.base)
    }

    /// The old run's whole content of output file `path`, from the branch
    /// the last `restore` detached: its tail, after the first bytes the
    /// target had, which `guard_outputs` kept when the new run truncated
    /// the file (`None`: not kept, or the new run has not truncated it).
    pub fn pending_old_file(&self, path: &str) -> Option<Vec<u8>> {
        let p = self.layer_ref()?.pending.as_ref()?;
        let k = system::out_key(path);
        let t = p.tails.iter().find(|t| system::out_key(&t.path) == k)?;
        let mut v = match t.base {
            0 => vec![],
            n => system::guarded(&t.path)?.get(..n as usize)?.to_vec(),
        };
        v.extend(t.bytes.get(t.base, 0).ok()?);
        Some(v)
    }

    /// The old run's terminal output `from..to` (in its terminal's bytes),
    /// from the branch the last `restore` detached.
    pub fn pending_old_terminal(&self, from: usize, to: usize) -> Option<Vec<u8>> {
        let p = self.layer_ref()?.pending.as_ref()?;
        let (base, b) = &p.terminal_tail;
        b.get(from.checked_sub(*base)?..to.checked_sub(*base)?)
            .map(|s| s.to_vec())
    }

    /// The old run's used characters (`crate::marks`) from `from` on, a
    /// length one of its records holds, from the branch the last `restore`
    /// detached.
    pub fn pending_marks(&self, from: usize) -> Option<&[u32]> {
        let (base, m) = &self.layer_ref()?.pending.as_ref()?.marks_tail;
        m.get(from.checked_sub(*base)?..)
    }

    /// The convergence jump (DESIGN.md §5.3). After `restore(k)` and a
    /// re-run that reached a state equal to the old run's at checkpoint
    /// `id` (the caller has checked; with no re-run at all, `id` is `k`),
    /// jump to the old run's latest state and keep its checkpoints from
    /// `id` on. Open output streams get the old run's bytes from their
    /// length at `id`.
    pub fn redo_to(&mut self, id: CheckpointId) -> Result<(), String> {
        self.redo_to_remapped(id, &|_, off| off)
    }

    /// `redo_to` after a re-run that read a changed input and wrote output
    /// of other lengths than the old run up to `id` (L3). Every output file
    /// becomes the new run's bytes up to its length now, then the old run's
    /// bytes from its length at `id`; the terminal likewise. The old run's
    /// host records from `id` on are shifted to match: output lengths and
    /// the terminal by the difference at `id`, the read journal's counts
    /// likewise, and input offsets by `in_remap(path, old offset)` (the
    /// caller's edit: bytes after an edit moved by its length difference).
    pub fn redo_to_remapped(
        &mut self,
        id: CheckpointId,
        in_remap: &dyn Fn(&str, u64) -> u64,
    ) -> Result<(), String> {
        self.redo_to_remapped_with(id, in_remap, None)
    }

    /// The comparison `redo_to_remapped` adopts the old run's state with
    /// (the chunks that differ from the old run's at `id`, and the old
    /// values), worked out ahead and stopped by `stop` (`None`): it reads
    /// and changes nothing else (the scalar spill writes the live scalars'
    /// own values), so a stopped one leaves the restore pending as it was.
    /// The jump that follows uses it only while the scalar region is still
    /// what it compared (`Adopt::scalars`); else it compares again.
    /// `FLASHTEX_VERIFY_JUMP=1`: the jump compares again anyway and aborts
    /// the process if the two disagree.
    pub fn jump_adopt(
        &mut self,
        id: CheckpointId,
        stop: &mut dyn FnMut() -> bool,
    ) -> Result<Option<Adopt>, String> {
        self.spill_scalars();
        let l = self.layer_ref().ok_or("no checkpoint layer")?;
        let p = l.pending.as_ref().ok_or("no restore is pending")?;
        let Some(d) = self.arena.diff_branch_all_until(&p.branch, id, stop)? else {
            return Ok(None);
        };
        Ok(Some(Adopt {
            chunks: adopt_of(&d),
            scalars: self.arena.read(0, SCALAR_BYTES).to_vec(),
        }))
    }

    /// `redo_to_remapped` with the comparison `jump_adopt` made, if any.
    pub fn redo_to_remapped_with(
        &mut self,
        id: CheckpointId,
        in_remap: &dyn Fn(&str, u64) -> u64,
        pre: Option<Adopt>,
    ) -> Result<(), String> {
        if let Some(why) = self.jump_blocked() {
            return Err(format!("redo_to: {why}"));
        }
        let Some(p) = self.layer().pending.take() else {
            return Err("redo_to: no restore to jump back from".into());
        };
        system::file_trace(|| format!("redo_to {id}"));
        let Pending {
            branch,
            live,
            tails,
            terminal_tail,
            notes_tail,
            marks_tail,
            records,
            rs_old,
            opens_tail,
            effects_tail,
        } = p;
        system::guard_outputs(vec![]);
        let at_id: ExtRecord = if branch.ids().first() == Some(&id) {
            self.record_of(id)?
        } else {
            match records.iter().find(|(i, _)| *i == id) {
                Some((_, r)) => r.clone(),
                None => {
                    self.arena.drop_branch(branch);
                    return Err(format!("checkpoint {id} is not in the detached run"));
                }
            }
        };
        // The convergence point: the live state, sealed with nothing written
        // after it. Its output streams must be the ones the old run had open.
        let now = self.capture_ext()?;
        // Per output file open at `id`: its length there in the old run,
        // and the new run's length now minus it.
        let mut out_delta: Vec<(String, u64, i64)> = vec![];
        for (k, f) in at_id.files.iter().enumerate() {
            match (&f.stream, &now.files[k].stream) {
                (
                    Stream::Out { path, len, at },
                    Stream::Out {
                        path: p,
                        len: l,
                        at: a,
                    },
                ) => {
                    if path != p {
                        self.arena.drop_branch(branch);
                        return Err(format!(
                            "redo_to: {p} is open where the old run had {path} at checkpoint {id}"
                        ));
                    }
                    let d = *l as i64 - *len as i64;
                    // (the convergence test's: every stream at the end, so
                    // that the old run's later bytes follow the new run's)
                    if at != len || a != l {
                        self.arena.drop_branch(branch);
                        return Err(format!(
                            "redo_to: a stream on {path} is at {a} of {l}, the old run's at {at} of {len}"
                        ));
                    }
                    if !out_delta.iter().any(|x| x.0 == system::out_key(path)) {
                        out_delta.push((system::out_key(path), *len, d));
                    }
                }
                (Stream::Out { path, .. }, _) | (_, Stream::Out { path, .. }) => {
                    self.arena.drop_branch(branch);
                    return Err(format!(
                        "redo_to: {path} is open for output in one run only at checkpoint {id}"
                    ));
                }
                _ => {}
            }
        }
        let term_delta = now.terminal_len as i64 - at_id.terminal_len as i64;
        let reads_delta = (
            now.reads.0 as i64 - at_id.reads.0 as i64,
            now.reads.1 as i64 - at_id.reads.1 as i64,
            now.reads.2 as i64 - at_id.reads.2 as i64,
        );
        let rs_delta = now.rs as i64 - at_id.rs as i64;
        let notes_delta = now.notes as i64 - at_id.notes as i64;
        let errors_delta = now.errors as i64 - at_id.errors as i64;
        let warnings_delta = now.warnings as i64 - at_id.warnings as i64;
        let marks_delta = now.marks as i64 - at_id.marks as i64;
        // The old run's output opens after `id` (opens_tail starts at the
        // restore target's count, which `id`'s is not below).
        let old_opens_after = |upto: usize| -> &[String] {
            let a = at_id.opens.saturating_sub(opens_tail.0);
            let b = upto.saturating_sub(opens_tail.0).min(opens_tail.1.len());
            opens_tail.1.get(a.min(b)..b).unwrap_or(&[])
        };
        let opens_delta = now.opens as i64 - at_id.opens as i64;
        let remap = |mut r: ExtRecord| -> ExtRecord {
            let reopened = old_opens_after(r.opens);
            for f in r.files.iter_mut() {
                match &mut f.stream {
                    // A file the old run opened again after `id` holds only
                    // its bytes (put back whole below): nothing moves.
                    Stream::Out { path, len, at } => {
                        let k = system::out_key_of(path);
                        let moved = out_delta.iter().find(|x| x.0 == k);
                        if let Some((_, l, d)) = moved.filter(|_| !reopened.iter().any(|x| *x == k))
                        {
                            *len = shift_out_pos(*len, *l, *d);
                            *at = shift_out_pos(*at, *l, *d);
                        }
                    }
                    Stream::In { path, offset } => *offset = in_remap(path, *offset),
                    _ => {}
                }
            }
            r.opens = (r.opens as i64 + opens_delta) as usize;
            r.terminal_len = (r.terminal_len as i64 + term_delta) as usize;
            r.reads = (
                (r.reads.0 as i64 + reads_delta.0) as usize,
                (r.reads.1 as i64 + reads_delta.1) as usize,
                (r.reads.2 as i64 + reads_delta.2) as usize,
            );
            r.rs = (r.rs as i64 + rs_delta) as usize;
            r.notes = (r.notes as i64 + notes_delta) as usize;
            r.errors = (r.errors as i64 + errors_delta) as u64;
            r.warnings = (r.warnings as i64 + warnings_delta) as u64;
            r.marks = (r.marks as i64 + marks_delta) as usize;
            // the missfont.log notes: the new run's up to here, then the
            // old run's after `id`
            let mut m = now.missfont.clone();
            m.extend_from_slice(r.missfont.get(at_id.missfont.len()..).unwrap_or(&[]));
            r.missfont = m;
            r
        };
        // The read-set: the new run's up to here, then the old run's after
        // `id` (its first reads there; a name either part read twice is
        // only conservative).
        {
            let layer = self.layer();
            let cut = now.rs.min(layer.rs.len());
            let mut ev = layer.rs.events[..cut].to_vec();
            ev.extend_from_slice(rs_old.events.get(at_id.rs..).unwrap_or(&[]));
            // (and where each part's segments begin)
            let mut segs: Vec<usize> = layer
                .rs
                .segments()
                .iter()
                .copied()
                .filter(|&b| b <= cut)
                .collect();
            segs.extend(
                rs_old
                    .segments()
                    .iter()
                    .filter(|&&b| b > at_id.rs)
                    .map(|&b| (b as i64 + rs_delta) as usize),
            );
            layer.rs = crate::readset::ReadSet::from_parts(ev, segs);
        }
        self.spill_scalars();
        // The convergence test lets the live state differ from the old
        // run's at `id` where that cannot change what the old run did next
        // (dead words, free cells, node addresses: `incr`). But the old
        // run's later checkpoints hold only the chunks it wrote after `id`;
        // every other chunk must be its own state at `id`. Take that state
        // over whole, so that the jump and every later restore of an old
        // checkpoint give exactly the old run's states.
        let verify = std::env::var_os("FLASHTEX_VERIFY_JUMP").is_some();
        let pre = pre.filter(|a| self.arena.read(0, SCALAR_BYTES) == &a.scalars[..]);
        let adopt: Vec<(usize, Vec<u8>)> = match pre {
            Some(a) if !verify => a.chunks,
            pre => match self.arena.diff_branch_all(&branch, id) {
                Ok(d) => {
                    let now = adopt_of(&d);
                    if let Some(a) = pre {
                        if a.chunks != now {
                            // (a verify mode: loud, so that a sweep fails)
                            eprintln!(
                                "FLASHTEX_VERIFY_JUMP: the comparison made ahead differs ({} vs {} chunks)",
                                a.chunks.len(),
                                now.len()
                            );
                            std::process::abort();
                        }
                    }
                    now
                }
                Err(e) => {
                    self.arena.drop_branch(branch);
                    return Err(e);
                }
            },
        };
        for (off, b) in &adopt {
            self.arena.write_through(*off, b);
        }
        self.arena.checkpoint();
        self.arena.converge(branch, id)?;
        self.fill_scalars(crate::boxmemo::Now::OldRun);
        // Host records: the new run's up to `id` (whose record now is the
        // live one at the convergence point), then the old run's from `id`
        // on, shifted.
        let keep: std::collections::HashSet<CheckpointId> =
            self.arena.checkpoint_ids().iter().copied().collect();
        {
            let layer = self.layer();
            // The new run's checkpoints the jump drops (its last, which `id`
            // replaces) hand their line journals to `id`'s record: the
            // reads and prints of line numbers since the checkpoint before
            // (`crate::lineshift`, as `retain_checkpoints` does).
            // (READ-TRACK, `crate::dormant`: what follows `id` is the old
            // run's, so its counts there are the later records' baseline)
            let dorm = at_id.dorm;
            let mut at_id = now.clone();
            at_id.dorm = dorm;
            let mut carried = crate::lineshift::Rec::default();
            for (i, r) in layer.records.iter_mut() {
                if !keep.contains(i) || *i == id {
                    r.lines.give_journals(&mut carried);
                }
            }
            at_id.lines.take_journals_before(&mut carried);
            layer.records.retain(|(i, _)| keep.contains(i) && *i != id);
            layer.records.push((id, at_id));
            for (i, r) in records {
                if keep.contains(&i) && i != id {
                    layer.records.push((i, remap(r)));
                }
            }
        }
        // (before the old run's bytes go back: what the new run wrote last
        // to a file the old run opens again later, `keep_instances_before_jump`)
        system::keep_instances_before_jump(
            now.opens,
            old_opens_after(usize::MAX),
            &open_outputs(&now),
        );
        // Output files: the new run's bytes up to their length now, then the
        // old run's from their length at `id`. A file open at `id` is
        // spliced there; one the old run opened (again) after `id` is the
        // old run's alone, whole; any other is what the new run left (the
        // old run did not write it after `id`).
        let reopened = old_opens_after(live.opens);
        for t in &tails {
            if matches!(t.bytes, TailBytes::Absent) {
                let k = system::out_key(&t.path);
                // (open at `id`, its later bytes are not kept: the
                // convergence test has no such point, the command that
                // removed the file being a barrier after it)
                if out_delta.iter().any(|x| x.0 == k) {
                    return Err(format!(
                        "redo_to: {} is open at {id}, and the old run left no file",
                        t.path
                    ));
                }
                // (the old run opened it after `id` and one of its commands
                // removed it: no file, as it left it)
                if reopened.contains(&k) {
                    system::put_back_absent(&t.path)?;
                }
                continue;
            }
            let (from, skip) = if reopened.contains(&system::out_key(&t.path)) {
                if t.base != 0 {
                    return Err(format!(
                        "redo_to: {} was opened again but only its tail is kept",
                        t.path
                    ));
                }
                (0, 0)
            } else if let Some((_, len, d)) =
                out_delta.iter().find(|x| x.0 == system::out_key(&t.path))
            {
                (
                    (*len as i64 + d) as u64,
                    len.checked_sub(t.base).ok_or_else(|| {
                        format!("redo_to: {} is shorter at {id} than at the restore", t.path)
                    })?,
                )
            } else {
                continue;
            };
            use std::io::{Seek, Write};
            // (read before the file is cut: a kept tail is partly on disk)
            let old = t.bytes.get(t.base, skip)?;
            let mut h = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .open(&t.path)
                .map_err(|e| format!("{}: {e}", t.path))?;
            system::file_trace(|| {
                format!(
                    "redo {} from {from} base {} skip {skip} disk {:?}",
                    t.path,
                    t.base,
                    system::disk_len(&t.path)
                )
            });
            if system::disk_len(&t.path).unwrap_or(0) < from {
                return Err(format!(
                    "redo_to: {} is shorter than the new run wrote",
                    t.path
                ));
            }
            // In place, then the length once (`system::Logical`: a reader
            // never sees the file cut and written on).
            h.seek(std::io::SeekFrom::Start(from))
                .map_err(|e| format!("{}: {e}", t.path))?;
            h.write_all(&old).map_err(|e| format!("{}: {e}", t.path))?;
            let end = from + old.len() as u64;
            if system::disk_len(&t.path) != Some(end) {
                h.set_len(end).map_err(|e| format!("{}: {e}", t.path))?;
            }
            drop(h);
            system::logical_settled(&t.path);
            system::stamp_output(&t.path);
        }
        // The output opens: the new run's so far, then the old run's after
        // `id`.
        let old_after = old_opens_after(usize::MAX).to_vec();
        let old_kept = opens_tail
            .2
            .get(at_id.opens.saturating_sub(opens_tail.0)..)
            .unwrap_or(&[])
            .to_vec();
        system::truncate_opens(now.opens);
        system::append_opens_kept(&old_after, &old_kept);
        // The external effects likewise: the new run's, then the old run's
        // after `id` (the convergence test has their counts equal at `id`).
        system::truncate_external_effects(now.effects_len);
        let eskip = at_id.effects_len.saturating_sub(effects_tail.0);
        system::append_external_effects_at(
            effects_tail.1.get(eskip..).unwrap_or(&[]),
            at_id.opens,
            now.opens,
        );
        system::truncate_terminal(now.terminal_len);
        let skip = at_id.terminal_len.saturating_sub(terminal_tail.0);
        system::append_terminal(terminal_tail.1.get(skip..).unwrap_or(&[]));
        // The diagnostics notes likewise: the new run's, then the old run's
        // from `id` on, at their shifted terminal offsets.
        crate::diag::truncate(now.notes);
        let nskip = at_id.notes.saturating_sub(notes_tail.0);
        crate::diag::append(notes_tail.1.get(nskip..).unwrap_or(&[]), term_delta);
        // The used characters likewise.
        crate::marks::truncate(now.marks);
        let mskip = at_id.marks.saturating_sub(marks_tail.0);
        crate::marks::append(marks_tail.1.get(mskip..).unwrap_or(&[]));
        let mut live = remap(live);
        live.terminal_len = system::terminal_len();
        let r = self.restore_ext(&live);
        // `rs_seen` is the old run's; the read-set is the spliced one
        crate::readset::rebuild_seen(self);
        // (the old run's end, where the jump lands: missfont.log as a run
        // from scratch leaves it; a run that goes on settles it again)
        system::settle_missfont();
        r
    }

    /// The retained checkpoints whose host records `f` accepts (no copies
    /// of the records).
    pub fn checkpoints_where(
        &mut self,
        f: &dyn Fn(CheckpointId, &ExtRecord) -> bool,
    ) -> Vec<CheckpointId> {
        self.layer()
            .records
            .iter()
            .filter(|(i, r)| f(*i, r))
            .map(|(i, _)| *i)
            .collect()
    }

    /// Drop every checkpoint `keep` rejects, except the newest (their undo
    /// logs merge into their predecessors').
    pub fn retain_checkpoints(&mut self, keep: &dyn Fn(CheckpointId) -> bool) {
        self.retain_checkpoints_until(keep, &mut || false);
    }

    /// [`Globals::retain_checkpoints`], stopped between two merges where
    /// `stop` says so (`Arena::retain_until`): the checkpoints it had not
    /// looked at yet stay. Whether it went through.
    pub fn retain_checkpoints_until(
        &mut self,
        keep: &dyn Fn(CheckpointId) -> bool,
        stop: &mut dyn FnMut() -> bool,
    ) -> bool {
        let order = self.arena.checkpoint_ids().to_vec();
        let done = self.arena.retain_until(keep, stop);
        let ids: std::collections::HashSet<CheckpointId> =
            self.arena.checkpoint_ids().iter().copied().collect();
        // A dropped checkpoint's line journal (the reads and prints of line
        // numbers since the checkpoint before it, `crate::lineshift`) goes
        // to the next checkpoint kept, which then holds the whole interval.
        let records = &mut self.layer().records;
        let at: std::collections::HashMap<CheckpointId, usize> = records
            .iter()
            .enumerate()
            .map(|(k, (i, _))| (*i, k))
            .collect();
        let mut carry = crate::lineshift::Rec::default();
        for id in order {
            let Some(&k) = at.get(&id) else { continue };
            let lines = &mut records[k].1.lines;
            if ids.contains(&id) {
                lines.take_journals_before(&mut carry);
            } else {
                lines.give_journals(&mut carry);
            }
        }
        records.retain(|(i, _)| ids.contains(i));
        done
    }

    /// Drop checkpoint `id` alone, keeping every other one. The newest goes
    /// as if it had never been taken (`Arena::drop_newest`, where
    /// `retain_checkpoints` keeps the newest): the open log becomes the
    /// previous checkpoint's, and so does the line journal since it.
    ///
    /// Precondition: `id` is its caller's own, made and given up within a
    /// stretch of the run (the intrinsics verifier's, BOX-MEMO's full
    /// verification); never one a page, a restart point or a pending
    /// branch still holds.
    pub fn drop_checkpoint(&mut self, id: CheckpointId) {
        let pending = self.layer_ref().is_some_and(|l| l.pending.is_some());
        if pending || self.arena.checkpoint_ids().last() != Some(&id) {
            // (a pending branch may start at the newest: `retain_checkpoints`
            // keeps it)
            self.retain_checkpoints(&|k| k != id);
            return;
        }
        self.arena.drop_newest();
        let records = &mut self.layer().records;
        if let Some(k) = records.iter().rposition(|(i, _)| *i == id) {
            let (_, r) = records.remove(k);
            self.host.rs.unrecord(&r.lines.regs);
            crate::lineshift::unrecord(
                r.lines.here,
                r.lines.objs,
                (
                    r.lines.names,
                    r.lines.outs,
                    r.lines.gens.first().copied().unwrap_or(0),
                ),
            );
        }
    }

    /// `retain_checkpoints` for the pending branch (the old run's future,
    /// detached by the last restore): drop every checkpoint of it that
    /// `keep` rejects, except the restore target and the old run's newest,
    /// merging their logs (`Arena::retain_branch`) and dropping their host
    /// records. A dropped checkpoint's line journal goes to the next one
    /// kept, as in `retain_checkpoints`.
    pub fn retain_pending(&mut self, keep: &dyn Fn(CheckpointId) -> bool) {
        if self.layer_ref().is_none() {
            return;
        }
        let Some(mut p) = self.layer().pending.take() else {
            return;
        };
        let order = p.branch.ids().to_vec();
        self.arena.retain_branch(&mut p.branch, keep);
        let ids: std::collections::HashSet<CheckpointId> = p.branch.ids().iter().copied().collect();
        let at: std::collections::HashMap<CheckpointId, usize> = p
            .records
            .iter()
            .enumerate()
            .map(|(k, (i, _))| (*i, k))
            .collect();
        let mut carry = crate::lineshift::Rec::default();
        for id in order {
            let Some(&k) = at.get(&id) else { continue };
            let lines = &mut p.records[k].1.lines;
            if ids.contains(&id) {
                lines.take_journals_before(&mut carry);
            } else {
                lines.give_journals(&mut carry);
            }
        }
        p.records.retain(|(i, _)| ids.contains(i));
        self.layer().pending = Some(p);
    }

    /// The line records of the pending branch's checkpoints (the old run's
    /// future), in the order the run took them (`crate::lineshift`).
    pub fn pending_lines(&self) -> Vec<(CheckpointId, crate::lineshift::Rec)> {
        let Some(l) = self.layer_ref() else {
            return vec![];
        };
        let Some(p) = l.pending.as_ref() else {
            return vec![];
        };
        p.branch
            .ids()
            .iter()
            .filter_map(|&id| {
                let r = p
                    .records
                    .iter()
                    .find(|(i, _)| *i == id)
                    .or_else(|| l.records.iter().rev().find(|(i, _)| *i == id))?;
                Some((id, r.1.lines.clone()))
            })
            .collect()
    }

    /// `pending_lines`' record of the checkpoint after `id` alone.
    pub fn pending_lines_after(&self, id: CheckpointId) -> Option<crate::lineshift::Rec> {
        let ids = self.pending_ids();
        let next = *ids.get(ids.iter().position(|&i| i == id)? + 1)?;
        Some(self.pending_record(next)?.lines)
    }

    /// The line journals of the live chain's checkpoints after `from` up to
    /// and including `to`, as one interval's (`Rec::take_journals_before`,
    /// as retention merges them): what the run read and touched between
    /// the two. Lane REOPEN: a ladder's rung holds its interval's
    /// (`host::s1::Input::lines`). `None`: `to` is not after `from` in the
    /// chain, or a checkpoint between has no record.
    pub fn lines_between(
        &self,
        from: CheckpointId,
        to: CheckpointId,
    ) -> Option<crate::lineshift::Rec> {
        let l = self.layer_ref()?;
        let chain = self.arena.checkpoint_ids();
        let a = chain.iter().position(|&i| i == from)?;
        let b = chain.iter().position(|&i| i == to)?;
        if b <= a {
            return None;
        }
        let mut acc = crate::lineshift::Rec::default();
        for id in &chain[a + 1..=b] {
            let r = l.records.iter().rev().find(|(i, _)| i == id)?;
            let mut x = r.1.lines.clone();
            x.take_journals_before(&mut acc);
            acc = x;
        }
        Some(acc)
    }

    /// Drop every checkpoint.
    pub fn forget_checkpoints(&mut self) {
        self.drop_pending();
        self.arena.forget_checkpoints();
        let l = self.layer();
        l.records.clear();
        l.taken.clear();
        l.mem_rooms.clear();
        l.midlines.clear();
        l.s0 = None;
        l.s0_polling = false;
    }

    /// What `forget_anchor` forgets, to put back after a run restored
    /// before the anchor was abandoned (`incr::Session::arm_window`).
    pub fn anchor_state(&mut self) -> AnchorState {
        let l = self.layer();
        AnchorState {
            s0: l.s0,
            s0_reads: l.s0_reads.clone(),
            aux_point: l.aux_point,
            aux_path: l.aux_path.clone(),
            aux_armed: l.aux_armed,
            aux_close_rs: l.aux_close_rs,
            aux_done: l.aux_done,
            aux_done_pending: l.aux_done_pending,
            preamble_file_closed: l.preamble_file_closed,
            preamble_line_pending: l.preamble_line_pending,
            s0_polling: l.s0_polling,
        }
    }

    pub fn set_anchor_state(&mut self, a: AnchorState) {
        let l = self.layer();
        l.s0 = a.s0;
        l.s0_reads = a.s0_reads;
        l.aux_point = a.aux_point;
        l.aux_path = a.aux_path;
        l.aux_armed = a.aux_armed;
        l.aux_close_rs = a.aux_close_rs;
        l.aux_done = a.aux_done;
        l.aux_done_pending = a.aux_done_pending;
        l.preamble_file_closed = a.preamble_file_closed;
        l.preamble_line_pending = a.preamble_line_pending;
        l.s0_polling = a.s0_polling;
    }

    /// Forget S₀, the `.aux` point and the `.aux` read's end, after a
    /// restore to a checkpoint before them (a preamble edit; `crate::incr`):
    /// the run takes them again where a run from the format does.
    pub fn forget_anchor(&mut self) {
        let l = self.layer();
        l.s0_polling = false;
        l.s0 = None;
        l.s0_reads = None;
        l.aux_point = None;
        l.aux_path = None;
        l.aux_armed = false;
        l.aux_close_rs = None;
        l.aux_done = None;
        l.aux_done_pending = false;
        l.preamble_file_closed = false;
        l.preamble_line_pending = false;
        l.midline_force = false;
    }

    // ---- the hook and its requests -------------------------------------

    /// Take S₀ at the begin-document point of this run (§5.1): the first
    /// `big_switch` after the expansion of `\document` has been consumed.
    pub fn arm_begin_document(&mut self) {
        self.layer().arm_name = Some(b"document".to_vec());
        self.ckpt_request = REQ_LOOKUP;
    }

    /// Take a checkpoint at the first `big_switch` after every `\shipout`
    /// (§5.2).
    pub fn checkpoint_every_shipout(&mut self, on: bool) {
        self.ckpt_on_shipout = if on { REQ_SHIPOUT } else { 0 };
    }

    /// `\pdffilesize` or `\pdffilemoddate` read `path` whole: in the body,
    /// with segment checkpoints on, one of the first `FILE_READ_POINTS`
    /// such reads of one of the user's files, not one the engine writes
    /// (`system::is_own_output`), asks for a `Point::FileRead`
    /// at the next `build_page` (LaTeX's `\input` and `\include` take a
    /// file's size once or twice, `\__file_seen_` aside; a document reading
    /// one size in a loop asks a few times only, so retention, which keeps
    /// these, keeps a few per file).
    pub fn note_value_read(&mut self, path: &str) {
        // (in the body: past the `\document` this run took S₀ at, or, where
        // it goes on from a stored page (S₁), past that page. Without the
        // second a reopened document had no read point, and every key was
        // compared with the old run before its page, not after it)
        let pages = self.total_pages > 0;
        let in_body = |l: &Layer| l.s0.is_some() || (pages && l.aux_point.is_some());
        if self.ckpt_on_segment == REQ_SEGMENT
            && self.layer_ref().is_some_and(in_body)
            && system::is_user_file(path)
            && !system::is_own_output(path)
            && system::whole_reads_of(path) <= FILE_READ_POINTS
        {
            self.layer().file_read_due = true;
            // (asked for since the last command: the next `build_page` would
            // find it pending. `flashtex_preempt_poll` asks again)
            if self.ckpt_request == REQ_PREEMPT {
                self.ckpt_request = 0;
                PREEMPT_SEEN.with(|s| s.set(s.get().wrapping_sub(1)));
            }
        }
    }

    /// Take a checkpoint after `build_page` whenever `min_s` of engine
    /// time has passed since the last one (`Point::Segment`); `None`: never.
    pub fn checkpoint_segments(&mut self, min_s: Option<f64>) {
        match min_s {
            Some(s) => {
                self.ckpt_on_segment = REQ_SEGMENT;
                self.layer().segment_s = s;
            }
            None => self.ckpt_on_segment = 0,
        }
    }

    /// Only note when each shipout finished (`Layer::shipout_times`), for
    /// "time to the first page". Ignored while checkpoints are requested.
    pub fn note_shipouts(&mut self, on: bool) {
        if self.ckpt_on_shipout != REQ_SHIPOUT {
            self.ckpt_on_shipout = if on { REQ_NOTE_SHIPOUT } else { 0 };
        }
    }

    /// The control sequence named `name`, without entering it (tex.web
    /// §259's lookup with `no_new_control_sequence`, as a read-only scan).
    pub fn find_cs(&self, name: &[u8]) -> Option<i32> {
        for (i, h) in self.hash.iter().enumerate() {
            let t = h.rh();
            if t <= 0 || t >= self.str_ptr {
                continue;
            }
            let (a, b) = (
                self.str_start[t as usize] as usize,
                self.str_start[t as usize + 1] as usize,
            );
            if b - a == name.len()
                && self.str_pool[a..b]
                    .iter()
                    .zip(name)
                    .all(|(&c, &n)| c == n as i32)
            {
                return Some(i as i32 + HASH_BASE);
            }
        }
        None
    }

    /// Whether to look how long the run has gone without a checkpoint
    /// (changes/checkpoint.ch, `end_token_list`).
    #[inline(always)]
    pub fn flashtex_long_run(&self) -> bool {
        LOOK.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Leave a run that has gone too long without a page while newer
    /// work waits ([`long_run_s`]). It is left in the middle of a command, so
    /// nothing goes on from here: `Layer::given_up`.
    #[cold]
    #[inline(never)]
    pub fn flashtex_end_long_run(&mut self) {
        use std::sync::atomic::Ordering::Relaxed;
        LOOK.store(false, Relaxed);
        let Some(l) = self.layer_ref().filter(|l| l.observer.is_some()) else {
            return;
        };
        let limit = long_run_s(!l.has_checkpoint);
        let ran = crate::os::thread_cpu_s() - l.last_page_cpu;
        if ran < limit {
            look_later();
            return;
        }
        if let Some(o) = l.observer.as_ref().filter(|o| o.newer_waits()) {
            GIVEN_UP.fetch_add(1, Relaxed);
            GIVEN_UP_AT.store(o.shipped(), Relaxed);
            if std::env::var_os("FLASHTEX_INCR_DEBUG").is_some() {
                eprintln!(
                    "[ckpt] {ran:.2} s without a page, limit {limit:.2}: left for newer work"
                );
            }
            self.layer().given_up = true;
            std::panic::resume_unwind(Box::new(StopRun));
        }
    }

    /// The run has shipped a page, or taken a checkpoint before S₀: its time
    /// (`flashtex_end_long_run`) starts again.
    fn note_progress(&mut self, page: bool) {
        use std::sync::atomic::Ordering::Relaxed;
        let l = self.layer();
        let now = crate::os::thread_cpu_s();
        let took = ((now - l.last_page_cpu).max(0.0) * 1e6) as u64;
        let from_start = !std::mem::replace(&mut l.has_checkpoint, true);
        l.last_page_cpu = now;
        if from_start {
            SLOWEST_START.fetch_max(took, Relaxed);
        } else if page {
            SLOWEST.fetch_max(took, Relaxed);
        }
        let shipped = l.observer.as_ref().map_or(0, |o| o.shipped());
        if page && shipped >= GIVEN_UP_AT.load(Relaxed) {
            GIVEN_UP.store(0, Relaxed);
        }
    }

    /// Look at [`PREEMPT_HINT`] (`dl_note_node`): when it moved since this
    /// thread last looked, ask for [`REQ_PREEMPT`] at the next `big_switch`
    /// of a run that takes segment checkpoints (where newer work can stop
    /// it), unless another request is pending (its hook asks the observer
    /// too, or the next segment checkpoint does).
    ///
    /// Not while a `Point::FileRead` is due at this level's next
    /// `build_page`, which would find this request pending and not ask: the
    /// read point came later than in the old run, and the two were compared
    /// at different places. Its own hook asks the observer; and no longer
    /// than `READ_POINT_WAIT_S`.
    #[inline]
    pub fn flashtex_preempt_poll(&mut self) {
        let h = PREEMPT_HINT.load(std::sync::atomic::Ordering::Relaxed);
        if h != PREEMPT_SEEN.with(|s| s.get()) {
            if self.nest_ptr <= 1
                && self.layer_ref().is_some_and(|l| l.file_read_due)
                && read_point_first()
            {
                return;
            }
            PREEMPT_WAITS.with(|w| w.set(None));
            PREEMPT_SEEN.with(|s| s.set(h));
            if self.ckpt_request == 0 && self.ckpt_on_segment != 0 {
                self.ckpt_request = REQ_PREEMPT;
            }
        }
    }

    /// Called at `big_switch` whenever `ckpt_request` is nonzero
    /// (changes/checkpoint.ch).
    pub fn flashtex_checkpoint_hook(&mut self) {
        let req = std::mem::replace(&mut self.ckpt_request, 0);
        if req == REQ_S0_WAIT {
            // (also after a restore to a checkpoint taken while it waited)
            self.layer().s0_polling = true;
        }
        if self.layer().s0_polling {
            // kept while this request is handled: in the word space at a
            // checkpoint it takes, and asked again after it
            self.ckpt_request = REQ_S0_WAIT;
        }
        match req {
            REQ_LOOKUP => {
                let name = self.layer().arm_name.clone();
                if let Some(cs) = name.and_then(|n| self.find_cs(&n)) {
                    self.ckpt_arm_cs = cs;
                }
            }
            REQ_BEGIN_DOCUMENT => {
                if self.document_begun() {
                    self.take_s0_point();
                } else if self.in_document_environment() {
                    // The armed level ended inside `\begin{document}`, before
                    // `\document`'s body ran: a preamble wrapped `\document`
                    // and calls the saved original last
                    // (`\let\my@old\document \def\document{...\my@old}`),
                    // whose body runs after the wrapper's level ended. S₀ is
                    // where that body has made `\@nodocument` `\relax`.
                    self.layer().s0_polling = true;
                    if self.request_free() {
                        self.ckpt_request = REQ_S0_WAIT;
                    }
                } else {
                    // The armed level ended, but `\begin{document}` has not
                    // run: a package expanded `\document` in the preamble
                    // and took its body apart (auxhook, which zref, lastpage
                    // and others load: `\expandafter\x\auxhook@document`,
                    // where `\x`'s arguments swallow the body). S₀ is not
                    // here; arm again for the real one.
                    let name = self.layer().arm_name.clone();
                    if let Some(cs) = name.and_then(|n| self.find_cs(&n)) {
                        self.ckpt_arm_cs = cs;
                    }
                }
            }
            REQ_S0_WAIT => {
                if self.document_begun() {
                    self.take_s0_point();
                }
            }
            REQ_SHIPOUT => {
                self.note_progress(true);
                self.hook_checkpoint(Point::Shipout)
            }
            // (asked for before a BOX-MEMO span began: still asked for, and
            // taken at the first command after the span, where a replay of
            // the span, which runs no command, leaves it asked for too)
            REQ_TIMED if crate::boxmemo::span_recording(self) => {
                if self.ckpt_request == 0 {
                    self.ckpt_request = REQ_TIMED;
                }
            }
            REQ_TIMED => {
                // Held back as segment checkpoints are (`segment_hold`):
                // where retention would merge it away (`incr::thin`: more
                // than `dense` pages from the cursor only page checkpoints
                // stay), taking it saved its chunks, sealed and packed its
                // log, and merged it, for nothing (lane COLD-FIRST-2).
                let timed = self.layer().timed_due();
                let take = (timed && !self.layer().segment_hold)
                    || match self.layer().observer.take() {
                        Some(mut obs) => {
                            let t = if timed {
                                obs.take_held_timed(self)
                            } else {
                                obs.take_boxed(self)
                            };
                            self.layer().observer = Some(obs);
                            t
                        }
                        None => true,
                    };
                if take {
                    self.hook_checkpoint(Point::Timed);
                } else if timed {
                    // (the next one is due `timed_s` from now)
                    let l = self.layer();
                    l.stats.timed_held += 1;
                    l.timed_held_at = Some(std::time::Instant::now());
                }
            }
            REQ_AUX => {
                // L5: the read-set begins when this `.aux` has been read
                // (`note_aux_close`)
                self.layer().aux_armed = true;
                self.hook_checkpoint(Point::Aux)
            }
            REQ_AUX_DONE => self.hook_checkpoint(Point::AuxDone),
            REQ_PREAMBLE_LINE => {
                if !self.in_preamble() {
                    self.layer().preamble_line_pending = false;
                    return;
                }
                if self.in_open > 1 {
                    // (closing the inner file asks again: `note_input_close`)
                    return;
                }
                if !self.at_preamble_line_end() {
                    // PREAMBLE-MIDLINE: the first `big_switch` back in the
                    // main file's line from an `\input` file, or after the
                    // line was read again (`crate::midline`)
                    if std::mem::take(&mut self.layer().midline_force) {
                        self.midline_checkpoint();
                    }
                    // the line's commands are not done: ask again at the
                    // next `big_switch`
                    self.ckpt_request = REQ_PREAMBLE_LINE;
                    return;
                }
                let line = self.line;
                let l = self.layer();
                l.midline_force = false;
                let force = l.pre_force_line == Some(line);
                let due = force
                    || l.preamble_line_s.is_some_and(|s| {
                        l.preamble_file_closed
                            || l.last_checkpoint
                                .is_none_or(|t| t.elapsed().as_secs_f64() >= s)
                    });
                self.layer().preamble_line_pending = false;
                if force {
                    self.pre_patch_checkpoint(line);
                } else if due {
                    self.layer().preamble_file_closed = false;
                    self.hook_checkpoint(Point::PreambleLine);
                }
            }
            REQ_AUX_ARM => {
                if self.layer().s0.is_none() {
                    self.layer().arm_reads = Some(system::reads_len().0);
                }
                // A run with no `.aux` to read (a first compile): its
                // `.aux` point is here, inside `\document` before the
                // lookup, so that the lookup -- and what a later pass finds
                // there -- is after the anchor (DESIGN.md §5.5), not in S₀'s
                // key. With an `.aux` the point is its open (`note_aux_open`).
                // (inside `\document`'s body: an armed level that a
                // preamble expansion already ended is not `\begin{document}`)
                let inside = self.ckpt_arm_level > 0;
                let l = self.layer();
                // (with preamble line checkpoints off too: without it a
                // changed read there runs from the format)
                let at_start = l.s0.is_none() && l.aux_point.is_none();
                if inside
                    && l.want_aux_point
                    && l.aux_point.is_none()
                    && l.s0.is_none()
                    && !self.aux_file_found()
                {
                    self.layer().aux_at_arm = true;
                    self.hook_checkpoint(Point::Aux);
                    let l = self.layer();
                    l.arm_point = l.aux_point;
                    l.arm_ck = l.aux_point;
                } else if at_start {
                    // the same point with an `.aux`: a whole read between
                    // here and the anchor is left out of S₀'s key
                    // (`host::whole_after_arm`), and a run restarts here when
                    // its file changed (pinned with the preamble's points)
                    // (by id, the entry this call adds: not by position,
                    // which a pruned `taken` would move)
                    let before = self.layer().taken.last().map(|t| t.0);
                    self.hook_checkpoint(Point::PreambleLine);
                    let l = self.layer();
                    l.arm_ck = l.taken.last().map(|t| t.0).filter(|&id| Some(id) != before);
                }
            }
            REQ_PREEMPT => {
                let stop = match self.layer().observer.take() {
                    Some(mut obs) => {
                        let s = obs.stops_now(self);
                        self.layer().observer = Some(obs);
                        s
                    }
                    None => false,
                };
                if stop {
                    self.layer().stats.segments += 1;
                    self.hook_checkpoint(Point::Segment);
                }
            }
            // (asked for where a BOX-MEMO span begins a paragraph: a
            // checkpoint inside the recording would end it, `LineShift`.
            // The next `build_page` after the span asks again)
            REQ_SEGMENT if crate::boxmemo::span_recording(self) => {}
            REQ_SEGMENT if self.layer().file_read_due => {
                self.layer().file_read_due = false;
                self.layer().stats.segments += 1;
                self.hook_checkpoint(Point::FileRead);
            }
            REQ_SEGMENT => {
                let l = self.layer();
                let due = l.lines > l.lines_at_checkpoint
                    && l.last_checkpoint
                        .is_none_or(|t| t.elapsed().as_secs_f64() >= l.segment_s);
                let held = due && l.segment_hold;
                // held back: taken only where the observer stops the run
                let take = due
                    && (!held
                        || match self.layer().observer.take() {
                            Some(mut obs) => {
                                let t = obs.take_held_segment(self);
                                self.layer().observer = Some(obs);
                                t
                            }
                            None => true,
                        });
                let l = self.layer();
                if take {
                    l.stats.segments += 1;
                } else if held {
                    l.stats.segments_held += 1;
                } else {
                    l.stats.segments_skipped += 1;
                }
                if take {
                    self.hook_checkpoint(Point::Segment);
                }
            }
            REQ_NOTE_SHIPOUT => {
                self.note_progress(true);
                let l = self.layer();
                let t = l.run_started.map_or(0.0, |s| s.elapsed().as_secs_f64());
                l.shipout_times.push(t);
            }
            _ => {}
        }
        if self.request_free() && self.layer().aux_done_pending {
            self.layer().aux_done_pending = false;
            self.ckpt_request = REQ_AUX_DONE;
        }
        // a line checkpoint another request took the place of
        if self.request_free()
            && self.in_open == 1
            && self.layer().preamble_line_pending
            && self.in_preamble()
        {
            self.ckpt_request = REQ_PREAMBLE_LINE;
        }
    }

    /// The `.aux` read at the `.aux` point was closed (`system`'s
    /// `a_close`): the read-set begins (the `.aux` read's own reads of the
    /// names it defines are not a page's), and `Point::AuxDone` is taken at
    /// the next `big_switch`.
    pub fn note_aux_close(&mut self, path: &str) {
        let l = self.layer();
        if !l.aux_armed || l.aux_path.as_deref() != Some(path) {
            return;
        }
        l.aux_armed = false;
        // (a run that read from its preamble restart on, `incr::PrePatch`:
        // the names read before are forgotten, as a run that begins to
        // read here has not read them)
        crate::readset::begin_rs_segment(self);
        let l = self.layer();
        l.aux_close_rs = Some(l.rs.len());
        let at = l.aux_point;
        self.rs_on = true;
        // AUX-SHIFT (`crate::auxread`): every later read of a name the
        // `.aux` read defined is journaled
        if crate::auxread::enabled() {
            crate::auxread::flag_aux(self, at);
        }
        if self.request_free() {
            self.ckpt_request = REQ_AUX_DONE;
        } else {
            self.layer().aux_done_pending = true;
        }
    }

    fn hook_checkpoint(&mut self, why: Point) {
        let t = std::time::Instant::now();
        match self.checkpoint() {
            Ok(id) => {
                let hash = if self.layer().hash_states {
                    Some(self.state_hash())
                } else {
                    None
                };
                let reads = if matches!(why, Point::BeginDocument | Point::Aux) {
                    system::reads_so_far()
                } else {
                    None
                };
                let written = match &reads {
                    Some(r) => self
                        .record_of(id)
                        .and_then(|rec| crate::host::written_before(&rec, r)),
                    None => Err(String::new()),
                };
                // Only the checkpoints still retained (or pending) stay in
                // `taken`: the others go once they are as many as those, so
                // that a long session does not grow it (+910 entries an edit
                // on Infinite Descent; lane MEMORY-SAFETY, #1505).
                // (pending ones count: after a restore near the start the
                // retained set is small and the pending branch large, and
                // a bound on the retained alone would prune at every hook)
                let pending = self
                    .layer_ref()
                    .and_then(|l| l.pending.as_ref())
                    .map_or(0, |p| p.branch.ids().len());
                let live = self.arena.checkpoint_ids().len() + pending;
                if self.layer().taken.len() >= 2 * live + 64 {
                    let mut keep: std::collections::HashSet<CheckpointId> =
                        self.arena.checkpoint_ids().iter().copied().collect();
                    keep.extend(self.pending_ids());
                    self.layer().taken.retain(|(i, _)| keep.contains(i));
                }
                if matches!(why, Point::BeginDocument | Point::Aux) {
                    // (and the forms written by now: a persisted S₀ sends
                    // them, `displaylist::KeptForm`)
                    self.dl_keep_forms_at(id);
                }
                let l = self.layer();
                if let Ok(w) = written {
                    l.written_at.push((id, w));
                }
                l.taken.push((id, why));
                if let Some(line) = l.pre_q_taking {
                    l.pre_qs.push((id, line));
                }
                if let Some(h) = hash {
                    l.state_hashes.push((id, h));
                }
                if why == Point::Aux {
                    l.aux_point = Some(id);
                }
                if why == Point::Aux || why == Point::BeginDocument {
                    // (a persisted S₀ carries the definition sites of S₀)
                    crate::diag::keep_sites_at(id);
                }
                if why == Point::AuxDone {
                    l.aux_done = Some(id);
                }
                if why == Point::BeginDocument {
                    l.s0 = Some(id);
                    l.s0_reads = reads;
                    l.s0_elapsed = l.run_started.map_or(0.0, |s| s.elapsed().as_secs_f64());
                }
                // (only the current anchors' contents are kept)
                let (s0, aux) = (l.s0, l.aux_point);
                l.written_at
                    .retain(|(i, _)| Some(*i) == s0 || Some(*i) == aux);
                l.seconds += t.elapsed().as_secs_f64();
                l.last_checkpoint = Some(std::time::Instant::now());
                if l.s0.is_none() || why == Point::BeginDocument {
                    self.note_progress(false);
                }
                let l = self.layer();
                l.lines_at_checkpoint = l.lines;
                if why == Point::BeginDocument && l.stop_at_s0 {
                    std::panic::resume_unwind(Box::new(system::EngineExit(-1)));
                }
                if let Some(mut obs) = self.layer().observer.take() {
                    let a = obs.on_checkpoint(self, id, why);
                    self.layer().observer = Some(obs);
                    if a == Action::Stop {
                        std::panic::resume_unwind(Box::new(StopRun));
                    }
                }
            }
            Err(e) => {
                self.layer().errors.push(e);
                if why == Point::Shipout {
                    if let Some(mut obs) = self.layer().observer.take() {
                        obs.on_page_without_checkpoint(self);
                        self.layer().observer = Some(obs);
                    }
                }
            }
        }
    }

    /// An input file named `*.aux` was opened: inside `\document` (armed
    /// for S₀), and when asked for, request the `.aux` point.
    pub fn note_aux_open(&mut self, path: &str) {
        // (a preamble line request still pending gives way; inside a
        // wrapped `\document`, the original body's open: `REQ_S0_WAIT`)
        let polling = self.layer().s0_polling;
        if (self.ckpt_arm_level <= 0 && !polling)
            || !(self.request_free() || self.ckpt_request == REQ_PREAMBLE_LINE)
        {
            return;
        }
        let l = self.layer();
        if l.want_aux_point && l.aux_point.is_none() && l.s0.is_none() {
            // (a run from before the arm point: this is the open it waits
            // for, not the next one, an `\include`'s `.aux`)
            l.aux_at_arm = false;
            l.aux_path = Some(path.to_string());
            self.ckpt_request = REQ_AUX;
        } else if l.want_aux_point && l.aux_at_arm {
            // A run from the `.aux` point taken before the lookup
            // (`REQ_AUX_ARM`) that finds an `.aux` now: the `.aux` point
            // moves to this open, where a run that had the `.aux` from the
            // start takes it (L5's re-read starts there; the read's close
            // begins the read-set)
            l.aux_at_arm = false;
            l.aux_moved = true;
            l.aux_path = Some(path.to_string());
            self.ckpt_request = REQ_AUX;
        }
    }

    /// Ask, before a run with no `.aux` reaches `\document`, for its `.aux`
    /// point where `\document`'s body is pushed (`REQ_AUX_ARM`).
    pub fn aux_point_at_arm(&mut self, on: bool) {
        self.ckpt_on_arm = if on { REQ_AUX_ARM } else { 0 };
    }

    /// No request is waiting but `REQ_S0_WAIT`, which any other one may
    /// take the place of.
    fn request_free(&self) -> bool {
        self.ckpt_request == 0 || self.ckpt_request == REQ_S0_WAIT
    }

    /// S₀ here: no longer waited for.
    fn take_s0_point(&mut self) {
        self.layer().s0_polling = false;
        if self.ckpt_request == REQ_S0_WAIT {
            self.ckpt_request = 0;
        }
        self.hook_checkpoint(Point::BeginDocument);
    }

    /// Whether `\begin{document}` has run: LaTeX's `\document` ends with
    /// `\global\let\@nodocument\relax` (latex.ltx), which is an error
    /// macro until then. A format without `\@nodocument` (not LaTeX): yes.
    fn document_begun(&mut self) -> bool {
        let cs = match self.layer().nodoc_cs {
            Some(cs) => cs,
            None => {
                let cs = self.find_cs(b"@nodocument");
                self.layer().nodoc_cs = Some(cs);
                cs
            }
        };
        match cs {
            Some(p) => self.eqtb[(p - 1) as usize].hh().b0() == crate::generated::consts::relax,
            None => true,
        }
    }

    /// Whether `\begin{document}` has started. LaTeX 2020-10 and later:
    /// `\begin` runs `\@execute@begin@hook` before `\csname document\endcsname`,
    /// whose first run, for `document`, closes the environment's group
    /// (`\endgroup`) and `\gdef`s itself to `\UseHook{env/#1/begin}`
    /// (latex.ltx, ltmiscen): its body holds `\endgroup` until then. Older
    /// kernels keep the group, and `\begin` has defined `\@currenvir` as
    /// `document` inside it (the kernel's own global definition is at level
    /// one). In the preamble, where a package may expand `\document`
    /// without running it, this is false.
    fn in_document_environment(&self) -> bool {
        use crate::generated::consts::{
            call, cs_token_flag, end_match_token, letter, level_one, long_outer_call, other_char,
        };
        let body = |p: i32| -> Option<Vec<i32>> {
            // (eq_type, eq_level, equiv: tex.web's `hh.b0`, `hh.b1`, `hh.rh`)
            let w = self.eqtb[(p - 1) as usize].hh();
            if !(call..=long_outer_call).contains(&w.b0()) {
                return None;
            }
            let mut v = vec![];
            let mut q = self.mem[w.rh() as usize].hh().rh();
            while q != 0 {
                v.push(self.mem[q as usize].hh().lh());
                q = self.mem[q as usize].hh().rh();
            }
            Some(v)
        };
        if let Some(h) = self.find_cs(b"@execute@begin@hook") {
            let Some(v) = body(h) else {
                return false;
            };
            let Some(eg) = self.find_cs(b"endgroup") else {
                return false;
            };
            return !v.contains(&(cs_token_flag + eg));
        }
        let Some(p) = self.find_cs(b"@currenvir") else {
            return false;
        };
        if self.eqtb[(p - 1) as usize].hh().b1() <= level_one {
            return false;
        }
        let Some(v) = body(p) else {
            return false;
        };
        // the reference count's successor: `end_match`, then the name
        v.len() == 9
            && v[0] == end_match_token
            && v[1..]
                .iter()
                .zip(b"document")
                .all(|(&t, &c)| t == letter * 256 + c as i32 || t == other_char * 256 + c as i32)
    }

    /// Whether `\document`'s `\IfFileExists{\jobname.aux}` would find a file
    /// (the output directory, then the search path, as `\openin` looks).
    fn aux_file_found(&self) -> bool {
        if self.job_name <= 0 {
            return true;
        }
        let mut name = self.str_bytes(self.job_name);
        name.extend_from_slice(b".aux");
        system::lookup_again(&system::Lookup {
            name: String::from_utf8_lossy(&name).into_owned(),
            format: crate::resolver::Format::Tex,
            must_exist: None,
            found: None,
        })
        .is_some()
    }

    /// Called for every line read, before it is read from `f` (`None`: read
    /// already, by a replay): request a checkpoint when `timed_s` of engine
    /// time has passed since the last, before an edited line inside a box
    /// (`boxed_point_due`), or for a line of the preamble.
    pub fn maybe_request_timed_checkpoint(&mut self, f: Option<&mut system::AlphaFile>) {
        // A line of the main file, in the preamble: a checkpoint once it is
        // used up (`Point::PreambleLine`)
        if self.in_open == 1 && self.in_preamble() {
            self.layer().preamble_line_pending = true;
            self.midline_note_read();
        }
        if !(self.request_free() || self.ckpt_request == REQ_PREAMBLE_LINE) {
            self.layer().lines += 1;
            return;
        }
        // (not inside a BOX-MEMO span: the next line read after it)
        let span = crate::boxmemo::span_recording(self);
        let l = self.layer();
        l.lines += 1;
        if !span && (l.timed_due() || f.is_some_and(|f| self.boxed_point_due(f))) {
            self.ckpt_request = REQ_TIMED;
            return;
        }
        if self.ckpt_request == 0 && self.layer().preamble_line_pending {
            self.ckpt_request = REQ_PREAMBLE_LINE;
        }
    }

    /// The line about to be read from `f` is the one before an edited line,
    /// inside a box (`Layer::before_edited`).
    fn boxed_point_due(&mut self, f: &mut system::AlphaFile) -> bool {
        let l = self.layer();
        if l.before_edited.is_empty() || !l.segment_due() || !self.in_vertical_box() {
            return false;
        }
        let at = f.read_offset();
        self.layer()
            .before_edited
            .iter()
            .any(|(p, o)| Some(*o) == at && Some(p.as_str()) == f.opened_path())
    }

    /// Whether a `\vbox` (or `\vtop`, `\vcenter`, an insertion) is being
    /// made: some level of the nest is in internal vertical mode.
    fn in_vertical_box(&self) -> bool {
        let internal = -crate::generated::consts::vmode;
        self.cur_list.mode_field == internal
            || (1..self.nest_ptr).any(|k| self.nest[k as usize].mode_field == internal)
    }

    /// From `pdf_write_obj` (`dl_obj`): a raw object (`\pdfobj`) was
    /// written. In a run of the end alone (`Layer::timed_at_objects`), a
    /// timed checkpoint when one is due, so that the next compile's end goes
    /// on from after most of the structure LaTeX's tagging writes there.
    pub fn note_raw_object(&mut self) {
        if self.layer_ref().is_some_and(|l| l.timed_at_objects)
            && self.request_free()
            && !crate::boxmemo::span_recording(self)
            && self.layer().timed_due()
        {
            self.ckpt_request = REQ_TIMED;
        }
    }

    /// PREAMBLE-PATCH (`incr::PrePatch`): the checkpoint at the end of
    /// `Layer::pre_force_line`. A run that reads the control sequences it
    /// meets (`rs_on`) begins a segment of its read-set first, so that the
    /// first read of each name from here on is logged.
    fn pre_patch_checkpoint(&mut self, line: i32) {
        let l = self.layer();
        l.pre_force_line = None;
        l.preamble_file_closed = false;
        let reading = self.rs_on;
        if reading {
            crate::readset::begin_rs_segment(self);
        }
        let mut keep: std::collections::HashSet<CheckpointId> =
            self.arena.checkpoint_ids().iter().copied().collect();
        keep.extend(self.pending_ids());
        let l = self.layer();
        l.pre_qs.retain(|(i, _)| keep.contains(i));
        // (`hook_checkpoint` notes it, before the observer may stop the run)
        l.pre_q_taking = reading.then_some(line);
        self.hook_checkpoint(Point::PreambleLine);
        self.layer().pre_q_taking = None;
    }

    /// PREAMBLE-MIDLINE (#1594): a `Point::PreambleLine` in the middle of
    /// the main file's line, where `crate::midline::here` finds one.
    fn midline_checkpoint(&mut self) {
        let Some(m) = crate::midline::here(self) else {
            return;
        };
        // (the checkpoint the hook takes is the new last of `taken`, which
        // the hook may also have pruned: not found by its index)
        let before = self.layer().taken.last().map(|t| t.0);
        self.hook_checkpoint(Point::PreambleLine);
        let ids: std::collections::HashSet<CheckpointId> =
            self.arena.checkpoint_ids().iter().copied().collect();
        let l = self.layer();
        if let Some(&(id, _)) = l.taken.last().filter(|t| Some(t.0) != before) {
            l.preamble_file_closed = false;
            l.midlines.retain(|(i, _)| ids.contains(i));
            l.midlines.push((id, m));
        }
    }

    /// A mid-line checkpoint at the next `big_switch` (`crate::midline`:
    /// the line just read again, as when an `\input` file closes).
    pub(crate) fn request_midline_checkpoint(&mut self) {
        let l = self.layer();
        l.midline_force = true;
        l.preamble_line_pending = true;
        self.ckpt_request = REQ_PREAMBLE_LINE;
    }

    /// An input file was closed (`system`'s `a_close`): back in the main
    /// file, its line may end a preamble command (`Point::PreambleLine`).
    pub fn note_input_close(&mut self) {
        if self.in_preamble() {
            let in_input = self.in_open > 1;
            let l = self.layer();
            l.preamble_file_closed = true;
            l.preamble_line_pending = true;
            // an `\input` file (or a stream inside one): a mid-line
            // checkpoint where the main file is next at the top
            // (`crate::midline`); not a `\closein` of the main file's
            l.midline_force |= in_input;
            if self.ckpt_request == 0 {
                self.ckpt_request = REQ_PREAMBLE_LINE;
            }
        }
    }

    /// BOX-MEMO's spans are not offered where `input_ln`'s reads note the
    /// preamble's lines (`maybe_request_timed_checkpoint`): a replay reads
    /// its lines without those notes.
    pub(crate) fn span_in_preamble(&mut self) -> bool {
        self.in_preamble()
    }

    /// Before `\document` is expanded, in a run that takes S₀ and asks for
    /// preamble line checkpoints.
    fn in_preamble(&mut self) -> bool {
        if self.ckpt_arm_level != 0 {
            return false;
        }
        let l = self.layer();
        !l.s0_polling
            && l.preamble_line_s.is_some()
            && l.arm_name.is_some()
            && l.s0.is_none()
            && l.aux_point.is_none()
    }

    /// Between two lines of the main file at its top level: the input
    /// stack holds the terminal and the main file (no `\input` file), with
    /// nothing above it but token lists read to their end (TeX leaves a
    /// finished list on the stack until `get_next` next reads: a `\par`
    /// macro's), the main file's line is used up, and no group or
    /// conditional is open. A checkpoint is sound at any `big_switch`; this
    /// one is where a preamble edit after the line restarts with nothing of
    /// the edited line consumed and nothing of the lines before it to redo.
    pub fn at_preamble_line_end(&self) -> bool {
        use crate::generated::consts::{level_one, null, token_list};
        if self.input_ptr < 1
            || self.in_open != 1
            || self.cur_level != level_one
            || self.cond_ptr != null
        {
            return false;
        }
        let done = |r: &crate::generated::types::in_state_record| {
            r.state_field == token_list && r.loc_field == null
        };
        let base = if self.input_ptr == 1 {
            &self.cur_input
        } else {
            if !done(&self.cur_input)
                || !(2..self.input_ptr as usize).all(|k| done(&self.input_stack[k]))
            {
                return false;
            }
            &self.input_stack[1]
        };
        base.state_field != token_list && base.name_field > 17 && base.loc_field > base.limit_field
    }

    // ---- running -------------------------------------------------------

    fn exit_status(&self) -> ExitStatus {
        if self.history > 1 {
            1
        } else {
            0
        }
    }

    fn catch_exit(&mut self, f: impl FnOnce(&mut Globals)) -> Result<ExitStatus, String> {
        system::set_resident(true);
        system::reset_run_flags();
        let l = self.layer();
        l.run_started = Some(std::time::Instant::now());
        l.last_checkpoint = l.run_started;
        l.last_page_cpu = crate::os::thread_cpu_s();
        l.given_up = false;
        l.timed_held_at = None;
        l.shipout_times.clear();
        let r = std::panic::catch_unwind(AssertUnwindSafe(|| f(self)));
        // (#2309: a run that replayed and ended near main memory's end is
        // made again by its host; not a run the host paused)
        if !matches!(&r, Err(p) if p.is::<StopRun>()) {
            self.flashtex_cap_run_end();
        }
        match r {
            Ok(()) => Ok(self.exit_status()),
            Err(p) if p.is::<StopRun>() => Ok(STOPPED),
            Err(p) => match p.downcast::<system::EngineExit>() {
                Ok(e) => Ok(e.0),
                Err(p) => {
                    let msg = p
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                        .unwrap_or_else(|| "engine panicked".into());
                    Err(msg)
                }
            },
        }
    }

    /// Run the job from the start (the program's main body) inside the
    /// host: the end of the job returns here instead of ending the process.
    pub fn run_to_end(&mut self) -> Result<ExitStatus, String> {
        self.catch_exit(|g| {
            g.tex_body();
            g.flush_outputs();
        })
    }

    /// Continue a restored engine from `big_switch` to the end of the job
    /// (tex.web §1337's tail: `main_control`, `final_cleanup`,
    /// `close_files_and_terminate`).
    pub fn resume_to_end(&mut self) -> Result<ExitStatus, String> {
        self.layer().has_checkpoint = true;
        self.catch_exit(|g| {
            g.ckpt_resuming = true;
            g.main_control();
            g.final_cleanup();
            g.close_files_and_terminate();
            g.ready_already = 0;
            g.flush_outputs();
        })
    }

    fn flush_outputs(&mut self) {
        use crate::system::PasFile;
        self.log_file.flush();
        for f in self.write_file.iter_mut() {
            f.flush();
        }
        self.dvi_file.flush();
        self.pdf_file.flush();
        // (as `system::exit_process`: the run's notes in missfont.log)
        system::settle_missfont();
    }
}

#[cfg(test)]
mod tests {
    use crate::Globals;

    /// A run restored from a checkpoint taken in `\batchmode` gets
    /// kpathsea's mktex discard flag back (tex.ch [49.1265]), although
    /// `system::configure` cleared it for the new compile; one taken in
    /// another mode clears it.
    #[test]
    fn restoring_scalars_restores_the_mktex_discard_flag() {
        let _lock = crate::resolver::MKTEX_DISCARD_TEST_LOCK
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let mut g = Globals::new();
        for batch in [true, false] {
            g.kpse_make_tex_discard_errors = batch;
            g.spill_scalars();
            g.kpse_make_tex_discard_errors = !batch;
            crate::system::set_mktex_discard(!batch);
            g.fill_scalars(crate::boxmemo::Now::Other);
            assert_eq!(g.kpse_make_tex_discard_errors, batch);
            #[cfg(feature = "kpathsea")]
            assert_eq!(crate::resolver::kpathsea_make_tex_discard_errors(), batch);
        }
    }
}
