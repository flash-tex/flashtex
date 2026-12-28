//! L2-L4: checkpoints at every page, restart and converge, viewport first
//! (DESIGN.md §5.2-§5.4).
//!
//! A [`Session`] keeps one engine per document, like `crate::host`'s L1
//! session, and goes further:
//!
//! * **L2.** Every run takes a checkpoint after each `\shipout` and after
//!   `timed_s` of engine time without one (heavy pages), besides S₀. Each
//!   checkpoint's host record says how much of every input file the run had
//!   consumed (whole lines) and how much of the run's read journal preceded
//!   it. The undo logs are kept within a memory budget: dense near the last
//!   edit, thinner with distance (`enforce_budget`).
//! * **L3.** A compile finds the files that changed since the last run and,
//!   for the user's files, where: the common prefix and suffix of the old and
//!   new contents. It restores the newest checkpoint whose consumed input is
//!   entirely before every change (the checkpoints are ordered by
//!   consumption, so a binary search finds it), keeping the old run's future
//!   as a branch, and runs on. After a page (not every page: failed tests
//!   space the next ones out) it tests convergence with the
//!   old run's checkpoint after the same page: the same input position (the
//!   edited file's offsets moved by the edit's length difference, and the
//!   edit consumed by both), the same C-part state and the same word space
//!   (`Arena::diff_branch`, with the PDF file positions of `position_only`
//!   and what `Obs::test` can correct allowed to differ).
//!   On a match it jumps to the old run's state (`redo_to_remapped_with`),
//!   keeps the old run's later pages and checkpoints, and re-runs only the
//!   end of the job, from the last page's checkpoint or from one inside
//!   `\end{document}` (`end_kept`). Where the old run later reads something
//!   that differs now (a barrier), the pages before that are kept and the
//!   run goes on live from there (`Obs::rerun_point`).
//! * **L4.** `compile(Some(page))` stops when that page has been shipped;
//!   [`Session::finish`] continues the run (to convergence or the end).
//!   Pages after the stop are the old run's, marked stale until then.
//!
//! A page's *frame* is what its interval wrote to the PDF file: its content
//! stream and objects, uncompressed in preview mode ([`Options::preview`]).
//! The soundness test (`flashtex-host soundness`) compares every frame, the
//! log and the terminal of an incremental compile with a run from scratch.

use crate::arena::CheckpointId;
use crate::checkpoint::{Action, ExtRecord, Observer, Point, STOPPED};
use crate::generated::Globals;
use crate::host::{self, Key};
use crate::persist::hash128;
use crate::system::{self, FileRead, ReadLog, RunOptions, StatSig, Stream};
use std::collections::HashMap;
use std::time::Instant;

mod attend;
mod back;
pub use attend::{Attended, Place};

/// One shipped page.
#[derive(Clone, Debug)]
pub struct Page {
    /// The checkpoint taken after it, while retained.
    pub ckpt: Option<CheckpointId>,
    /// The PDF bytes its interval wrote: hash and length.
    pub frame: [u64; 2],
    pub frame_len: u64,
    /// A print of the page builder's lists and the boxes in `eqtb` at its
    /// checkpoint (`iso::page_lists_print`), when the run that shipped it
    /// took one.
    pub lists: Option<u64>,
}

/// One changed input file of the user's: `old = A X B`, `new = A Y B`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub path: String,
    /// `|A|`
    pub prefix: u64,
    /// `|X|` and `|Y|`
    pub old_mid: u64,
    pub new_mid: u64,
}

impl Edit {
    pub fn delta(&self) -> i64 {
        self.new_mid as i64 - self.old_mid as i64
    }
    /// The end of the changed bytes in the old file.
    pub fn old_end(&self) -> u64 {
        self.prefix + self.old_mid
    }
    /// An old offset at or after the change, in the new file.
    pub fn remap(&self, off: u64) -> u64 {
        if off >= self.old_end() {
            (off as i64 + self.delta()) as u64
        } else {
            off
        }
    }
}

/// The length of the common prefix of `a` and `b`: blocks compared as
/// slices (memcmp) first, then the bytes of the block that differs. A
/// byte-at-a-time loop took 1.5-2 ms of every keystroke's compile on a
/// 1,000-page source (2.5-4 MB).
pub(crate) fn common_prefix(a: &[u8], b: &[u8]) -> usize {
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

/// The length of the common suffix of `a` and `b`, at most `max`.
pub(crate) fn common_suffix(a: &[u8], b: &[u8], max: usize) -> usize {
    const BLOCK: usize = 256;
    let n = a.len().min(b.len()).min(max);
    let (la, lb) = (a.len(), b.len());
    let mut s = 0;
    while s + BLOCK <= n && a[la - s - BLOCK..la - s] == b[lb - s - BLOCK..lb - s] {
        s += BLOCK;
    }
    s + a[..la - s]
        .iter()
        .rev()
        .zip(b[..lb - s].iter().rev())
        .take(n - s)
        .take_while(|(x, y)| x == y)
        .count()
}

/// The edit that turns `old` into `new` (common prefix and suffix).
pub fn diff_edit(path: &str, old: &[u8], new: &[u8]) -> Edit {
    let p = common_prefix(old, new);
    let max_s = old.len().min(new.len()) - p;
    let s = common_suffix(old, new, max_s);
    Edit {
        path: path.to_string(),
        prefix: p as u64,
        old_mid: (old.len() - p - s) as u64,
        new_mid: (new.len() - p - s) as u64,
    }
}

/// [`diff_edit`] of `old` and `new` where `new` is known to be `old` with
/// bytes `at..at + del` replaced by `ins` bytes: the same edit, from the
/// bytes near the edit only (a 1,000-page source is 4 MB, compared from
/// both ends at every keystroke; lane T7-HEADROOM).
pub fn diff_edit_at(path: &str, old: &[u8], new: &[u8], at: usize, del: usize, ins: usize) -> Edit {
    if at + del > old.len() || at + ins > new.len() || old.len() - del != new.len() - ins {
        return diff_edit(path, old, new);
    }
    // (equal before `at`, and in the `tail` after the edit)
    let p = at + common_prefix(&old[at..], &new[at..]);
    let max_s = old.len().min(new.len()) - p;
    let tail = old.len() - at - del;
    let s = if tail >= max_s {
        max_s
    } else {
        tail + common_suffix(
            &old[..old.len() - tail],
            &new[..new.len() - tail],
            max_s - tail,
        )
    };
    Edit {
        path: path.to_string(),
        prefix: p as u64,
        old_mid: (old.len() - p - s) as u64,
        new_mid: (new.len() - p - s) as u64,
    }
}

/// Two edits of one file, far apart, taken one at a time (`hold_back`): a
/// text with the later one only. The old text's bytes `same` (offsets in it)
/// lie between them, `shift` bytes further along in the file as it is now.
/// (The XeTeX engine's too: `flashtex_xetex::resident`.)
pub struct Later {
    old: std::sync::Arc<Vec<u8>>,
    /// The old text up to `same`, then the file's from there on.
    pub text: std::sync::Arc<Vec<u8>>,
    /// What makes `text` of the old text.
    edit: Edit,
    same: u64,
    pub shift: i64,
    /// `shift`, in lines.
    pub lines: i64,
}

impl Later {
    /// The edit at `typed` in `new`, if `old` differs from `new` before a
    /// stretch of text that ends there. Looked for from the last whole line
    /// before `typed`: in `old` it lies as far from the end as in `new`, but
    /// for what was typed after it.
    pub fn find(
        path: &str,
        old: std::sync::Arc<Vec<u8>>,
        new: std::sync::Arc<Vec<u8>>,
        typed: usize,
    ) -> Option<Later> {
        /// A stretch as long as this is the same text, not a like one.
        const SAME: usize = 1 << 10;
        /// So much may have been typed at the later place.
        const NEAR: usize = 1 << 14;
        let first = common_prefix(&old, &new);
        let mut end = typed.min(new.len());
        for _ in 0..16 {
            end = new[..end].iter().rposition(|&c| c == b'\n')?;
            let start = new[..end].iter().rposition(|&c| c == b'\n')? + 1;
            let line = &new[start..=end];
            if start <= first {
                return None;
            }
            if line.len() < 24 {
                continue;
            }
            let guess = (start + old.len()).checked_sub(new.len())?;
            let at = |o: usize| old.get(o..o + line.len()) == Some(line);
            let found = (0..=NEAR).find_map(|d| {
                let there = [Some(guess + d), guess.checked_sub(d)];
                there.into_iter().flatten().find(|&o| at(o))
            });
            let Some(o) = found else {
                continue;
            };
            let back = common_suffix(&old[..o], &new[..start], o);
            let (same, there) = (o - back, start - back);
            let on = common_prefix(&old[o..], &new[start..]);
            // (one edit: nothing differs before it, or after it)
            let alone =
                same == there && same <= first || o + on == old.len() && start + on == new.len();
            if back + on < SAME || alone {
                continue;
            }
            let mut text = Vec::with_capacity(same + new.len() - there);
            text.extend_from_slice(&old[..same]);
            text.extend_from_slice(&new[there..]);
            let edit = diff_edit(path, &old, &text);
            let ends = |t: &[u8], n| crate::lineshift::line_ends(t, 0, n) as i64;
            return Some(Later {
                edit,
                same: same as u64,
                shift: there as i64 - same as i64,
                lines: ends(&new, there) - ends(&old, same),
                old,
                text: std::sync::Arc::new(text),
            });
        }
        None
    }

    /// How far the run with checkpoint record `r` had read the file, open
    /// there once.
    fn offset(&self, r: &ExtRecord) -> Option<u64> {
        let key = system::out_key(&self.edit.path);
        let mut open = r.files.iter().filter_map(|f| match &f.stream {
            Stream::In { path, offset } if system::out_key(path) == key => Some(*offset),
            _ => None,
        });
        open.next().filter(|_| open.next().is_none())
    }

    /// The run from the checkpoint with record `r` finds the text in the
    /// file. (Its line is read again from the line's start, `midline`.)
    fn covers(&self, r: &ExtRecord) -> bool {
        self.offset(r).is_some_and(|o| {
            let same = self.same as usize;
            let read = self.text.get(same..o as usize);
            read.is_some_and(|t| t[..t.len().saturating_sub(1)].contains(&b'\n'))
        })
    }

    /// The first line (from 1) that lies whole in the text between the
    /// edits: from there on the file's lines are `lines` further along.
    pub fn first_line(&self) -> u32 {
        crate::lineshift::line_ends(&self.old, 0, self.same as usize) as u32 + 1
    }

    fn line_shift(&self) -> Option<crate::lineshift::Pending> {
        let e = &self.edit;
        crate::lineshift::Shift::pending(
            &e.path,
            &self.old,
            &self.text,
            e.prefix as usize,
            e.old_end() as usize,
            (e.prefix + e.new_mid) as usize,
        )
    }

    /// The pass about to run reads `text` out of the file.
    fn read_as(&self) {
        let path = self.edit.path.as_str();
        system::read_as(Some((path, self.same, self.shift)));
        crate::displaylist::read_as(Some((path, self.first_line(), self.lines as i32)));
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Preview mode: PDF streams are stored, not compressed (the export
    /// is a separate full run; the engine state and the P-T1 log are those
    /// of a normal run but for the PDF's byte count).
    pub preview: bool,
    /// Bytes the undo logs may hold (DESIGN.md §5.2: 1 GB by default), and
    /// the loaded format's image with them (`crate::fmtimage`).
    pub budget: usize,
    /// Bytes of embedded Type 1 fonts kept across runs
    /// (`pdftex::writet1::set_cache_limit`), by performance mode.
    pub t1_cache: usize,
    /// Keep the loaded format's image (`crate::fmtimage`): not under a
    /// `lean` performance mode (Low Memory).
    pub fmt_image: bool,
    /// Pages around the cursor whose checkpoints all stay (`thin`;
    /// `DEFAULT_DENSE`, a performance mode's `crate::profile::Profile::dense`).
    pub dense: usize,
    /// Beyond `dense` pages from the cursor, page checkpoints are kept one
    /// in 2, 4, ... up to one in `far` (log-spaced by the distance's octave,
    /// `far_every`; 1: every one): the far pages' logs merged, a far edit
    /// restarting from the nearest kept page before it (lane MEMORY,
    /// DESIGN.md §5.2's retention; `crate::profile::Profile::far`).
    pub far: usize,
    /// A checkpoint after this much engine time without one (0: never).
    pub timed_s: f64,
    /// Checkpoints between shipouts, after `build_page` (`Point::Segment`),
    /// at least this far apart in engine time; `None`: none.
    pub segment_s: Option<f64>,
    /// Checkpoints between the preamble's lines (`Point::PreambleLine`), at
    /// least this far apart in engine time; `None`: none (a preamble edit
    /// then runs from the format).
    pub preamble_line_s: Option<f64>,
    /// Hold them (`Layer::segment_hold`): taken only where newer work stops
    /// the run, before the edited line in an edit's first pass, and
    /// elsewhere within `dense` pages of the cursor, the ones retention
    /// keeps (`Obs::take_held_segment`; FLASHTEX_SEGMENT_HOLD=0 takes them
    /// all).
    pub segment_hold: bool,
    /// A keystroke's run takes a checkpoint before its edited line inside a
    /// box too (`Layer::before_edited`; FLASHTEX_BOXED_POINTS=0: not, for
    /// A/B).
    pub boxed: bool,
    /// A key typed at a place being prepared waits for that always, or never
    /// (FLASHTEX_ATTEND_WAITS=1 or 0, for tests), not where it gains by it
    /// (`Session::attend_for`).
    pub attend_waits: Option<bool>,
    /// Test convergence after each page of an incremental run.
    pub converge: bool,
    /// Print what differs at each convergence test to stderr.
    pub debug: bool,
    /// Compare structures where the runs allocated differently.
    pub relabel: bool,
    /// Anchor incremental runs at the `.aux` point (`Point::Aux`) rather
    /// than at S₀, so that a changed `.aux` restarts there instead of from
    /// the format (FLASHTEX_NO_AUX_POINT turns it off).
    pub aux_point: bool,
    /// Keep the diagnostics side channel's notes (`crate::diag`,
    /// `diag-v1`): FLASHTEX_NO_DIAGNOSTICS turns it off.
    pub diagnostics: bool,
    /// Thin the old run's future behind a run that has not converged
    /// (`Obs::thin_pending`) once it is this many pages past its restart
    /// page; `None`: never (FLASHTEX_BRANCH_WINDOW=off, or another count).
    pub branch_window: Option<usize>,
}

impl Default for Options {
    /// The performance mode `FLASHTEX_PROFILE` names (Balanced by default),
    /// with the knobs the environment pins (`crate::profile`):
    /// FLASHTEX_TIMED_S another interval (seconds; tests make restart points
    /// between most input lines with a tiny one), FLASHTEX_SEGMENT_S
    /// (seconds, or `off`), FLASHTEX_BUDGET, FLASHTEX_DENSE, FLASHTEX_FAR.
    fn default() -> Self {
        let mut o = Options {
            preview: true,
            budget: 0,
            t1_cache: 32 << 20,
            fmt_image: true,
            dense: 0,
            far: 1,
            timed_s: 0.0,
            segment_s: None,
            // FLASHTEX_PREAMBLE_LINE_S: another interval, or `off`
            preamble_line_s: match std::env::var("FLASHTEX_PREAMBLE_LINE_S") {
                Ok(v) if v == "off" => None,
                Ok(v) => v.parse().ok(),
                Err(_) => Some(DEFAULT_PREAMBLE_LINE_S),
            },
            segment_hold: std::env::var("FLASHTEX_SEGMENT_HOLD").map_or(true, |v| v != "0"),
            boxed: std::env::var("FLASHTEX_BOXED_POINTS").map_or(true, |v| v != "0"),
            attend_waits: (std::env::var("FLASHTEX_ATTEND_WAITS").ok()).map(|v| v != "0"),
            converge: true,
            debug: std::env::var_os("FLASHTEX_INCR_DEBUG").is_some(),
            relabel: std::env::var_os("FLASHTEX_NO_RELABEL").is_none(),
            aux_point: std::env::var_os("FLASHTEX_NO_AUX_POINT").is_none(),
            diagnostics: std::env::var_os("FLASHTEX_NO_DIAGNOSTICS").is_none(),
            branch_window: match std::env::var("FLASHTEX_BRANCH_WINDOW") {
                Ok(v) if v == "off" => None,
                Ok(v) => v.parse().ok(),
                Err(_) => Some(BRANCH_WINDOW),
            },
        };
        o.apply_profile(&crate::profile::Profile::from_env());
        o
    }
}

impl Options {
    /// Take a performance mode's retention knobs (`crate::profile`): the
    /// budget, the dense window and the checkpoints' spacing.
    pub fn apply_profile(&mut self, p: &crate::profile::Profile) {
        self.budget = p.budget;
        self.dense = p.dense;
        self.far = p.far;
        self.timed_s = p.timed_s;
        self.segment_s = p.segment_s;
        self.t1_cache = match p.mode {
            crate::profile::Mode::LowMemory => 4 << 20,
            crate::profile::Mode::Balanced => 32 << 20,
            crate::profile::Mode::HighPerformance => 128 << 20,
        };
        self.fmt_image = !p.lean;
    }
}

/// What one compile (or its continuation) did.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// `cold`, `incremental`, `unchanged`, `continued` or `open` (from a
    /// stored S₀ or S₁); `compared` inside a compile only (`compare_owed`).
    pub mode: String,
    /// Why a compile ran in full.
    pub cold_reason: Option<String>,
    pub status: i32,
    /// Stopped at the requested page; `finish` continues it.
    pub paused: bool,
    /// Pages shipped before the restart point.
    pub restart_pages: usize,
    /// The retention cursor after the compile (`Session::cursor`): the
    /// first pass's restart page.
    pub cursor: usize,
    /// The restart point is not a page's checkpoint (a timed one), and how
    /// many bytes before the (first) edit its consumed input ends.
    pub restart_mid_page: bool,
    /// The restart point is before S₀ (`Session::preamble_restart`): the
    /// run took S₀ again.
    pub restart_preamble: bool,
    /// READ-REVALIDATE (`crate::revalidate`): a later restart point was
    /// tried; whether it held.
    pub revalidated: Option<bool>,
    /// ... and it compared at a `Point::FileRead`, not at a page's end.
    pub revalidated_at_read: bool,
    /// ... and it was compared after the run that went on from the later
    /// restart point, not before it (`Session::owed`).
    pub revalidated_after: bool,
    /// Review of #1724 (`Session::arm_window`): the reads at `\document`'s
    /// start had changed and were compared at the anchor; whether that held.
    pub arm_revalidated: Option<bool>,
    /// PREAMBLE-PATCH (`Obs::pre_patch_test`): a preamble restart compared
    /// the end of the line after the edited ones with the old run's; whether it went on
    /// from the old run's later checkpoint with the new meanings put in.
    pub preamble_patched: Option<bool>,
    /// ... in the middle of the main file's line, which the run read again
    /// (`crate::midline`).
    pub restart_midline: bool,
    pub restart_gap: u64,
    /// Where the checkpoint after the restart point reads the edited file,
    /// in bytes from the (first) edit: past it (positive), which is why the
    /// restart point is the newest one before the edit. `None`: no later
    /// checkpoint reads the file.
    pub restart_next_gap: Option<i64>,
    /// The page after which the run converged with the old one.
    pub converged_at: Option<usize>,
    /// After a convergence before a barrier the old run reads later
    /// (DESIGN.md §5.3), the pages kept before the run went on live, from
    /// the last page checkpoint before the barrier (`Obs::rerun_point`).
    pub rerun_from: Option<usize>,
    /// READ-TRACK (`crate::dormant`): those pages were kept past a line the
    /// old run had read but did not use before `rerun_from`.
    pub dormant: bool,
    /// After the convergence `\end{document}` went on from the old run's
    /// checkpoint inside it, not from its last page's (`end_kept`).
    pub end_kept: bool,
    /// RECONVERGE (`Session::reconverge_from`): after each barrier, the
    /// page the run went on live from and the page it converged at again
    /// (0: it did not).
    pub reconverged: Vec<(usize, usize)>,
    /// The page the pass went on live from to its end without testing
    /// again: `rerun_from`'s, or a later run's after a barrier (pages
    /// typeset: `rerun_pages` and the pages from here on).
    pub tail_from: Option<usize>,
    /// Pages typeset after a convergence, going on to the end (from
    /// `tail_from`, or the end's own), in every pass: not in `rerun_pages`.
    pub tail_pages: usize,
    /// Pages this compile typeset.
    pub rerun_pages: usize,
    pub pages: usize,
    pub find_s: f64,
    /// Of `find_s`: S₀'s key check, and finding what changed.
    pub key_s: f64,
    pub changes_s: f64,
    pub restore_s: f64,
    /// From the start of the compile to the requested page (or the end).
    pub page_s: f64,
    pub total_s: f64,
    /// Convergence tests made and their total time.
    pub tests: usize,
    pub test_s: f64,
    /// Bytes the undo logs hold after the compile.
    pub log_bytes: usize,
    pub checkpoints: usize,
    /// What differed at the convergence tests (debug).
    pub diffs: Vec<String>,
    /// The differing mem words the convergence accepted only because they
    /// lie in dead cells (`crate::iso::garbage`; 0: none).
    pub dead_cells: usize,
    /// Each page this compile shipped, with the wall and thread CPU time
    /// since its start (the first pass only: later passes are the
    /// background's, DESIGN.md §5.5).
    pub page_times: Vec<(usize, f64, f64)>,
    /// The edited page: the first page the first pass shipped whose frame
    /// differs from the previous run's, with the wall and thread CPU time
    /// from the start of the compile to its shipout (DESIGN.md §1.2).
    pub edited: Option<(usize, f64, f64)>,
    /// Instructions the engine thread retired restoring the restart point,
    /// from the observer's start (just before the restore) to the edited
    /// page's shipout, and in the convergence tests (`os::thread_counts`;
    /// macOS and Linux, for measurement).
    pub restore_instr: Option<u64>,
    /// Page faults and system calls in the restore and in `paused_how`
    /// (`os::events`).
    pub restore_flt: Option<(u64, u64)>,
    pub paused_flt: Option<(u64, u64)>,
    pub edited_instr: Option<u64>,
    /// The engine thread's instruction count (`os::thread_counts`, from
    /// its start) at the edited page's shipout: with the count at the
    /// compile's start, every instruction to the edited page, a
    /// revalidation's window and the find before the restore included
    /// (the host's `stages.to_edited_instr_k`).
    pub edited_mark: Option<u64>,
    pub test_instr: Option<u64>,
    /// Of `edited_instr`, from the engine's resumption after the restore
    /// to the edited page's shipout: the typesetting alone.
    pub typeset_instr: Option<u64>,
    pub typeset_cycles: Option<u64>,
    /// A run newer work had stopped (typing: the last compile's background
    /// work): what this compile did with it before its own (`compile`:
    /// `continued`, `went back`, `settled`, `abandoned`), the time and instructions
    /// that took (part of `key_s`, `find_s`), for the latency accounting.
    pub paused_how: &'static str,
    /// The first pass was provisional (`Session::set_on_provisional`): it
    /// took the last complete run's own outputs as that run read them,
    /// and they had changed since, so the passes after it replace its pages.
    pub provisional: bool,
    pub paused_s: f64,
    pub paused_instr: Option<u64>,
    /// Passes run (DESIGN.md §5.5: a run that changed a file it read, the
    /// `.aux`, runs again, up to five times), how each ran, what each took,
    /// and whether the passes stopped on a repeated state.
    pub passes: usize,
    pub pass_modes: Vec<String>,
    pub pass_s: Vec<f64>,
    pub oscillation: bool,
    /// What the checkpoints taken during this compile cost
    /// (`checkpoint::Stats`, as JSON).
    pub ck_stats: String,
    /// L5 (DESIGN.md §5.5), for each pass whose `.aux` changed: how many
    /// entries changed, where the first was read, the restart page -- or
    /// why the pass re-read the `.aux` from the `.aux` point instead.
    pub l5: Vec<String>,
    /// First reads the read-set holds after the compile.
    pub rs_events: usize,
    /// The run was stopped at a checkpoint because newer work arrived
    /// (`Session::set_preempt`): it is paused, `finish` would continue it,
    /// and the next `compile` decides what becomes of it (`paused_how`).
    pub preempted: bool,
    /// The last pass changed a file it read, and the passes stopped there
    /// because external tools are due first (`Session::set_defer`): the
    /// caller runs them, then compiles again, which takes up both.
    pub deferred: bool,
    /// S₁ (lane COLD-OPEN, `host::s1`): the pages before it, when a reopen
    /// ran from it; or why the stored one was not used.
    pub s1_pages: Option<usize>,
    pub s1_error: Option<String>,
    /// The background fill of the pages before S₁ converged with S₁'s run
    /// after this page (`None`: it did not, or none ran).
    pub s1_fill_converged: Option<usize>,
    /// Lane REOPEN-2: a reopen from a ladder sent the pages before its
    /// last rung as the host kept them (`Session::set_kept_pages`), this
    /// many, current; and ran no fills, unless the document is short
    /// (`host::s1::ladder_fills_below`).
    pub s1_kept_pages: Option<usize>,
    /// Where a reopen from S₁ spent its time (ms): its read and check, the
    /// journal's reads, putting it on S₀, and the fill's restore, search,
    /// test and whole pass (the host's DONE, `s1_ms`).
    pub s1_ms: Vec<(&'static str, f64)>,
    /// The last pass stopped on a fatal error: the compile ran no further
    /// pass (`more_passes`).
    pub fatal: bool,
}

/// `Report::cold_reason` of a pass redone from the format because it read a
/// destination's unset words in memory not a scratch run's
/// (`Session::garbage_redo`).
pub const GARBAGE_REDO: &str =
    "a destination's unset words were read where the memory may differ from a run from scratch";

impl Report {
    pub fn json(&self) -> String {
        format!(
            "{{\"mode\":\"{}\",\"cold_reason\":{},\"status\":{},\"paused\":{},\"restart_pages\":{},\"cursor\":{},\"restart_mid_page\":{},\"restart_preamble\":{},\"restart_midline\":{},\"revalidated\":{},\"revalidated_at_read\":{},\"revalidated_after\":{},\"arm_revalidated\":{},\"preamble_patched\":{},\"restart_gap\":{},\"converged_at\":{},\"rerun_from\":{},\"dormant\":{},\"rerun_pages\":{},\"pages\":{},\"find_s\":{:.6},\"key_s\":{:.6},\"changes_s\":{:.6},\"restore_s\":{:.6},\"page_s\":{:.6},\"total_s\":{:.6},\"tests\":{},\"test_s\":{:.6},\"log_bytes\":{},\"checkpoints\":{},\"diffs\":{:?},\"page_times\":[{}],\"edited\":{},\"passes\":{},\"pass_modes\":{:?},\"pass_s\":[{}],\"oscillation\":{},\"ck_stats\":{},\"l5\":{:?},\"rs_events\":{},\"preempted\":{},\"deferred\":{},\"dead_cells\":{},\"s1_pages\":{},\"s1_error\":{},\"s1_fill_converged\":{},\"provisional\":{},\"end_kept\":{},\"fatal\":{},\"reconverged\":[{}],\"tail_from\":{},\"tail_pages\":{}}}",
            self.mode,
            self.cold_reason
                .as_ref()
                .map(|s| format!("{s:?}"))
                .unwrap_or_else(|| "null".into()),
            self.status,
            self.paused,
            self.restart_pages,
            self.cursor,
            self.restart_mid_page,
            self.restart_preamble,
            self.restart_midline,
            self.revalidated
                .map(|b| b.to_string())
                .unwrap_or_else(|| "null".into()),
            self.revalidated_at_read,
            self.revalidated_after,
            self.arm_revalidated
                .map(|b| b.to_string())
                .unwrap_or_else(|| "null".into()),
            self.preamble_patched
                .map(|b| b.to_string())
                .unwrap_or_else(|| "null".into()),
            self.restart_gap,
            self.converged_at
                .map(|p| p.to_string())
                .unwrap_or_else(|| "null".into()),
            self.rerun_from
                .map(|p| p.to_string())
                .unwrap_or_else(|| "null".into()),
            self.dormant,
            self.rerun_pages,
            self.pages,
            self.find_s,
            self.key_s,
            self.changes_s,
            self.restore_s,
            self.page_s,
            self.total_s,
            self.tests,
            self.test_s,
            self.log_bytes,
            self.checkpoints,
            self.diffs,
            self.page_times
                .iter()
                .map(|(p, t, c)| format!("[{p},{t:.6},{c:.6}]"))
                .collect::<Vec<_>>()
                .join(","),
            self.edited
                .map(|(p, t, c)| format!("[{p},{t:.6},{c:.6}]"))
                .unwrap_or_else(|| "null".into()),
            self.passes,
            self.pass_modes,
            self.pass_s
                .iter()
                .map(|t| format!("{t:.6}"))
                .collect::<Vec<_>>()
                .join(","),
            self.oscillation,
            if self.ck_stats.is_empty() {
                "null"
            } else {
                &self.ck_stats
            },
            self.l5,
            self.rs_events,
            self.preempted,
            self.deferred,
            self.dead_cells,
            self.s1_pages
                .map(|p| p.to_string())
                .unwrap_or_else(|| "null".into()),
            self.s1_error
                .as_ref()
                .map(|s| format!("{s:?}"))
                .unwrap_or_else(|| "null".into()),
            self.s1_fill_converged
                .map(|p| p.to_string())
                .unwrap_or_else(|| "null".into()),
            self.provisional,
            self.end_kept,
            self.fatal,
            self.reconverged
                .iter()
                .map(|(a, b)| format!("[{a},{b}]"))
                .collect::<Vec<_>>()
                .join(","),
            self.tail_from
                .map(|p| p.to_string())
                .unwrap_or_else(|| "null".into()),
            self.tail_pages,
        )
    }
}

/// `FLASHTEX_DEAD_CELLS_VERIFY`: a convergence the dead-cell rule allowed
/// (`crate::iso::garbage`) does not jump; the run goes on live to its end,
/// and every later page's PDF bytes must equal the old run's (what the jump
/// would have kept), else the host panics: a missing root of the walk.
fn dead_verify_mode() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("FLASHTEX_DEAD_CELLS_VERIFY").is_some())
}

/// What the observer of a run knows and collects.
struct Obs {
    /// Files either run opened for output (the old run's journal, and the
    /// live one), without a leading `./`.
    old_outputs: Vec<String>,
    /// How many files the old run had read at its last checkpoint: its
    /// reads after that are `\end{document}`'s, which always re-runs.
    old_reads_end: usize,
    /// The last test found the old run's reads in `\end{document}` reading
    /// what they would in the run converging there (`Obs::test`).
    end_same: bool,
    t0: Instant,
    /// Pages shipped before the run's start.
    base: usize,
    new_pages: Vec<Page>,
    /// The PDF's path and length at the previous page (for frames).
    pdf: Option<(String, u64)>,
    /// The old run's pages from `base` on (convergence candidates).
    old_pages: Vec<Page>,
    edits: Vec<Edit>,
    /// Every file that changed (convergence: the old run must not read one
    /// after the convergence point).
    changed: Vec<String>,
    /// The old run's whole journal, the files it closed again too (the
    /// barrier test (b') needs every later read, and what each read of a
    /// file the run wrote found there: `FileRead::seen`).
    old_journal_all: std::sync::Arc<Vec<std::sync::Arc<system::FileRead>>>,
    /// The old run's lookups, and how many it had made at its last page
    /// checkpoint (`old_reads_end`'s count of lookups): the barrier test
    /// (b'') needs the later ones that found nothing. `None`: no last page
    /// checkpoint (every later lookup).
    old_journal_lookups: std::sync::Arc<Vec<std::sync::Arc<system::Lookup>>>,
    old_lookups_end: Option<usize>,
    /// `Session::fixed_created` when the run started: a lookup of one that
    /// found nothing is taken as the run it stands for made it (`changes`
    /// skips it), and (b'') does too.
    fixed_created: Vec<String>,
    converge: bool,
    stop_at: Option<usize>,
    converged: Option<(usize, CheckpointId)>,
    /// Time of the stop page (or of the last page).
    page_s: f64,
    /// Checkpoints this run took, with the pages shipped by then.
    taken: Vec<(CheckpointId, usize)>,
    /// The thinning at `on_checkpoint` waits for a checkpoint without
    /// newer work (`newer_waiting`).
    thin_due: bool,
    /// `newer_waiting` saw newer work: the next `preempt_now` acts on it
    /// without asking again (the callback may answer once: the soundness
    /// driver's `compile-interrupt`).
    newer_seen: bool,
    tests: usize,
    /// FLASHTEX_VERIFY_LISTS: the page whose test is made although its
    /// print differs from the old run's (`Page::lists`).
    verify_lists_at: Option<usize>,
    test_s: f64,
    debug: bool,
    diffs: Vec<String>,
    /// The differing mem words the convergence accepted in dead cells.
    dead_cells: usize,
    /// `FLASHTEX_DEAD_CELLS_VERIFY`: the page of the convergence the
    /// dead-cell rule allowed (the run goes on live), its cell count, and
    /// the first later page whose bytes differ from the old run's.
    dead_verify: Option<(usize, usize)>,
    dead_verify_bad: Option<String>,
    /// The `obj_offset` words of the objects the new run wrote, at the
    /// convergence point (byte offset in the space, word).
    positions: Vec<(usize, u64)>,
    /// The PDF's length at the restart point.
    pdf_len_r: u64,
    /// Compare structures when nodes were allocated elsewhere
    /// (`crate::iso`), and what that cost.
    relabel: bool,
    iso_s: f64,
    iso_nodes: usize,
    /// Walk each checkpoint's state alone and report cells no root reaches
    /// (`FLASHTEX_CHECKMEM`, a test of `crate::iso`'s root set).
    checkmem: bool,
    page_times: Vec<(usize, f64, f64)>,
    /// Thread CPU time at the start of the compile.
    cpu0: f64,
    /// Convergence tests missed, and the next page to test.
    fails: usize,
    next_test: usize,
    /// The last test failed on the object stream being filled alone
    /// (`OS_PENDING`): `pdf_os_cntr` then. No test passes before that
    /// stream is written, so the next is at the first page after.
    os_wait: Option<i32>,
    /// A test was skipped at a page shipped before the edited page.
    skipped_unchanged: bool,
    /// Lane REOPEN: test convergence with this old checkpoint only (a
    /// ladder's fill: `Session::s1_segments`).
    test_only: Option<CheckpointId>,
    /// The old run's `last_byte_reads` at its end.
    old_last_byte_reads_end: Option<u64>,
    /// The old run's `matrix_uses` at its end.
    old_matrix_uses_end: Option<u64>,
    /// The old run's `unset_reads` at its end (`carry_garbage`).
    old_unset_reads_end: Option<u64>,
    /// How many external effects (`\write18`, `\pdfelapsedtime`, ...) the
    /// old run had made at its end: one after a checkpoint is a barrier
    /// there (DESIGN.md §5.3).
    old_effects_end: usize,
    /// The old run's external effects, all of them (`old_effects_end`):
    /// those after a convergence point that `Obs::later_effects_kept`
    /// shows would do the same are no barrier.
    old_effects: std::sync::Arc<Vec<system::ExternalEffect>>,
    /// DESIGN.md §5.3 rule (c): the edits' line shifts (`crate::lineshift`).
    shifts: Vec<crate::lineshift::Shift>,
    /// The line shifts each old page checkpoint still owes (`Reloc`): its
    /// stored state numbers lines as the run that took it did.
    old_lines: HashMap<CheckpointId, std::sync::Arc<Vec<crate::lineshift::Shift>>>,
    /// The last of the old run's lookups (an index into its journal's) whose
    /// answer is different now (`Session::changes`): a checkpoint taken
    /// before it would keep the old run's answer (#1502).
    changed_lookup_last: Option<usize>,
    /// The files that changed while the run was stopped (`Session::finish`):
    /// what the old run reads of one it has open may be neither the text
    /// the edits place nor the file's now.
    stopped_changed: Vec<String>,
    /// RECONVERGE (`Session::reconverge_from`): the output files (by
    /// `out_key`) whose bytes before the restart point are not the old
    /// run's: the run before the barrier wrote others there. `written_same`
    /// compares only the bytes since the restart point.
    recon_dirty: Vec<String>,
    /// RECONVERGE: this is a run after a barrier (`reconverge_from`), whose
    /// pass's first jump moved the definition sites already. Kept with the
    /// run: one stopped by newer work and continued (`finish`) jumps
    /// outside `reconverge_from`, where `recon_depth` is 0 again.
    recon_inner: bool,
    /// The convergence keeps the old run's pages only up to this checkpoint
    /// of the old run, and the run goes on live from it (`after_run`): the
    /// last page checkpoint before the old run's first later barrier or
    /// read of a file the runs write (`test`, `rerun_point`).
    rerun_from: Option<CheckpointId>,
    /// READ-TRACK (`crate::dormant`): the convergence keeps the old run's
    /// pages past a dormant line, up to `rerun_from`; what the jump puts in.
    dormant: Option<crate::dormant::Jump>,
    /// A test past a dormant line found another difference: no more in this
    /// run.
    dormant_off: bool,
    /// OBJ-RENUMBER (`crate::objrows`): the renumbered objects' rows and
    /// `avl` entries the jump puts in.
    obj_jump: Option<crate::objrows::Jump>,
    /// REG-SHIFT (`crate::regshift`): the shifted registers the jump puts
    /// in.
    reg_jump: Option<Vec<crate::regshift::Shift>>,
    /// AUX-SHIFT (docs/design/engine-v2/AUX-SHIFT.md): the new meanings
    /// of the flagged names (`crate::auxread`) that differed at the
    /// convergence point, which the jump puts into the kept states up to
    /// the barrier.
    aux_jump: Option<crate::readset::Patch>,
    /// The converging test compared string pools that differ (#2851's
    /// strings rule): the jump marks the boundary (`objrows::POOL_BREAK`).
    pool_break: bool,
    /// READ-REVALIDATE (`crate::revalidate`): the comparison this run makes
    /// at a page, and its outcome (`Ok`: the restart point it allows).
    probe: Option<Box<crate::revalidate::Probe>>,
    probe_result: Option<Result<CheckpointId, String>>,
    /// ... and when it held, the edits' line shifts it allowed (their tags
    /// those of the files opened by `P1`): what the old run's checkpoints up
    /// to `P2` owe (`Session::held_shifts`, #1896).
    probe_shifts: Vec<crate::lineshift::Shift>,
    /// PREAMBLE-PATCH: the comparison a preamble restart makes at the end
    /// of the `.aux` read (`pre_patch_test`), and its outcome.
    pre_patch: Option<Box<PrePatch>>,
    pre_patch_result: Option<Result<PreJump, String>>,
    /// Retention during the run (`thin`): the budget, the cursor, the
    /// checkpoints never to drop, and the page and page-count maps of the
    /// checkpoints before the run.
    budget: usize,
    dense: usize,
    far: usize,
    cursor: usize,
    /// The run is `\end{document}` only (after a convergence jump): its
    /// checkpoints are taken however far the cursor is, so that the next
    /// compile's end may go on from the last of them (`end_kept`).
    in_end: bool,
    s0: Option<CheckpointId>,
    keep_r: Option<CheckpointId>,
    /// The stored rungs a reopen loaded (`Session::s1_rungs`), kept too.
    keep_rungs: Vec<CheckpointId>,
    /// The fixed inputs the run took (`Session::fixed_inputs`,
    /// `fixed_created`): files an earlier stopped run was rewriting, which
    /// hold that run's partial output on disk until a run rewrites them
    /// again. Stopped before it does, this run leaves them so, though its
    /// journal, seeded up to its restart point (`truncate_journal`), lists
    /// no output of them when it opened them after that point: a stopped
    /// run's own outputs (`own_outputs`) are these as well.
    fixed_carry: Vec<String>,
    created_carry: Vec<String>,
    /// `Options::branch_window`, and the pages before each checkpoint the
    /// run started with (`known_ck`, which `thin` prunes to the live chain,
    /// as it was: it holds the old run's future too).
    branch_window: Option<usize>,
    branch_ck: HashMap<CheckpointId, usize>,
    known_pages: HashMap<CheckpointId, usize>,
    known_ck: HashMap<CheckpointId, usize>,
    /// The previous run's page frames, and the first page of this run
    /// whose frame differs (`Report::edited`).
    old_frames: Vec<[u64; 2]>,
    /// The previous run is an unfinished one (`Session::unfinished`): its
    /// pages end before the document's, and a run converging with it at
    /// its last page goes on from there (the dead-cell verifier compares
    /// the pages it has only).
    old_unfinished: bool,
    edited: Option<(usize, f64, f64)>,
    instr0: Option<u64>,
    edited_instr: Option<u64>,
    edited_mark: Option<u64>,
    test_instr: Option<u64>,
    /// The counts when the engine resumed after the restore, and from
    /// there to the edited page (`Report::typeset_instr`).
    instr_go: Option<(u64, u64)>,
    typeset_instr: Option<(u64, u64)>,
    /// Checkpoints with patches of meanings (`Session::defpatch`).
    patched: HashMap<CheckpointId, Vec<std::sync::Arc<crate::readset::Patch>>>,
    /// Preemption (`Session::set_preempt`): asked at each page and segment
    /// checkpoint of a run that may stop there, with the pass and the
    /// pages this run shipped; whether it stopped the run.
    preempt: Option<Preempt>,
    /// The client cancelled this compile (`Session::set_cancel`): stops the
    /// run like newer work, protected or not (`protecting`).
    cancel: Option<Preempt>,
    /// How many pages it did not hold the client was sent
    /// (`Session::set_painted`): one more once the run has read the edit
    /// means the page typed on is out (`note_focus`).
    painted: Option<Painted>,
    /// The client's heartbeat (`Session::set_progress`): told at every page
    /// and segment checkpoint of every run, cold or incremental.
    progress: Option<Progress>,
    pass: usize,
    preempted: bool,
    /// The convergence test in progress may stop for newer work.
    interruptible: bool,
    /// At the convergence point: the characters only one of the two runs had
    /// shipped (`same_words`).
    chars: crate::marks::Changed,
    /// At the convergence point: `history` differed, neither run's past
    /// `error_message_issued` (`same_words`): the word's offset and the new
    /// run's word, which the jump puts into the old run's states.
    hist: Option<(usize, u64)>,
    /// A run from the format: newer work stops it only once S₀ is taken
    /// (`cold`), so that the next compile restarts from S₀ or later.
    preempt_after_s0: bool,
    /// Newer work does not stop this run before the page typed on has
    /// shipped: the first changed page after the run has read the edit
    /// ([`Obs::reached`], or [`PROTECT_PAGES`] pages from there, when none
    /// changed), however far before it the run restarted. The first pass of
    /// every incremental compile (lane TYPING-50MS; a cancel still stops it). Each keystroke's compile paints its edited page
    /// before the next keystroke's compile starts: when that page alone
    /// takes less than the time between keys, every key is painted by its
    /// own compile, and when it takes longer, a key waits at most for the
    /// page in progress and the keys that came meanwhile go into one
    /// compile. LIVE-30MS protected a compile only after one that newer
    /// work had stopped before its page, so that at most every other
    /// compile was held: a compile that was not protected and reached its
    /// page after the next key came painted nothing, and with the previous
    /// compile's background work in the way (a convergence test or jump to
    /// stop) every other key was then lost even when its page took less
    /// than the interval. Stopping later than asked changes nothing the
    /// engine computes.
    protect_edit: bool,
    /// Whether it may go on for `SETTLE_PAGES` after that
    /// (`Session::vain_from`).
    settle: bool,
    /// The edit the run is protected to (`Session::set_focus`: where the
    /// user typed last): its file (`system::out_key`) and the byte it is at.
    /// `None` (a compile no key asked for): to the first changed page.
    focus: Option<(String, u64)>,
    /// How many times the old run opens that file from the restart point
    /// on, and the live journal's length there.
    focus_opens: usize,
    focus_from: usize,
    /// The first such opening: its place in the old run's journal.
    focus_read: Option<usize>,
    /// The pages this run had shipped before the first page that ended past
    /// `focus`. Pages before it do not count for the protection, changed or
    /// not: a run restarted 15 pages before the edit was stopped by every
    /// key three pages on, or at a page that differs for another reason, and
    /// the next one started from there again, as long as the user typed
    /// (Infinite Descent, page 445: 39 of 40 keys' compiles, 5.3 s).
    reached: Option<usize>,
    /// The changed pages the client had been sent (`painted`) by the last
    /// page before `reached`.
    painted_before: usize,
    /// The pages shipped when the page typed on was out.
    shown: Option<usize>,
    /// When the way to `focus` began (`aim`), and until when the run may
    /// settle once the page typed on is out (`settling`): as long again as
    /// that way took, which is what the next key saves by it.
    aimed: std::time::Instant,
    settle_until: Option<std::time::Instant>,
    /// Newer work that found the run settling is looked for again then
    /// (`ask_again`).
    asks_again: bool,
    /// A stopped run that goes on to an edit it has not read is held up to
    /// this many pages shipped (`FAR_PAGES`): stopped there, the next key's
    /// compile goes on with it, so nothing is typeset twice.
    hold_until: Option<usize>,
    /// Whether the run is still on its way there (`Session::awaiting`).
    awaiting: std::rc::Rc<std::cell::Cell<bool>>,
    /// The first pass of an incremental compile.
    first_incremental: bool,
    /// The hold before the edited page is over (`on_checkpoint`): from
    /// here on held segment checkpoints are taken near the cursor only
    /// (`take_held_segment`).
    edit_out: bool,
    /// `Session::attend`'s run: it may give the old run up only for its
    /// whole future, never up to a barrier (`test`).
    keep_old: bool,
    /// `take_held_segment` took a held segment checkpoint because newer
    /// work stops the run there (`preempt_now`, which consumes the news):
    /// `on_checkpoint` stops at it.
    held_stop: bool,
    /// Checkpoints taken plus segment checkpoints held back, and the count
    /// at which `on_checkpoint` thins next: retention keeps the pace it had
    /// when every segment checkpoint was taken (review of #1891: thinning
    /// only every 32 pages let the logs overshoot the budget for longer).
    ticks: usize,
    thin_at: usize,
    /// The run was stopped, and went back to a checkpoint of its own before
    /// a later change (`Session::go_back`): the pages it had shipped by
    /// then, and the changes after it (`edits` has those before it too,
    /// against the old run's text).
    went_back: usize,
    unread: Option<Vec<Edit>>,
}

/// Mid-run retention merges for at least this long before newer work stops
/// it (`Obs::thin`): a keystroke waits at most this and one merge for it.
const THIN_SLICE: std::time::Duration = std::time::Duration::from_millis(2);

/// The most pages an incremental compile ships past the edit, none changed,
/// before newer work may stop it (`Obs::protect_edit`): the page before the
/// edited paragraph, the edited page and one more.
const PROTECT_PAGES: usize = 3;

/// After a run that restarted [`PROTECT_PAGES`] pages or more before the
/// edit has shipped the page typed on, it may converge on this many pages
/// more before newer work stops it (`Obs::settling`): converged, its
/// checkpoints beside the edit and the old run's later pages are the
/// document's, and the next key restarts beside the edit. Stopped before,
/// the complete run came back and the next key made the whole way again.
const SETTLE_PAGES: usize = 4;

/// The least time it has for that (`Obs::settle_until`): a few pages and
/// one comparison with the old run.
const SETTLE_LEAST: std::time::Duration = std::time::Duration::from_millis(30);

/// A key waits for at most this many pages between an earlier edit and the
/// one typed now (`Session::hold_back`): with more, the pages from the
/// earlier edit on are left to a later pass; and a stopped run that has to go
/// on to the edit is held for this many pages at a time.
pub const FAR_PAGES: usize = 8;

/// Whether newer work waits: (pass, pages the run shipped) -> stop now.
pub type Preempt = std::rc::Rc<dyn Fn(usize, usize) -> bool>;

/// How many pages it did not hold this compile has sent the client
/// (`Session::set_painted`).
pub type Painted = std::rc::Rc<dyn Fn() -> usize>;

/// The user is typing (`Session::set_next_key`).
pub struct NextKey {
    /// The next key is not likely before this,
    pub soonest: Instant,
    /// nor after this.
    pub latest: Instant,
    /// The user has gone elsewhere since.
    pub gone: Box<dyn Fn() -> bool>,
}

/// A pass begins whose pages are provisional (`Session::set_on_provisional`).
/// `Some(n)`: so are the pages from `n` on that it does not typeset, which
/// come before it and lack an edit it left for later (`Session::hold_back`).
pub type OnProvisional = std::rc::Rc<dyn Fn(Option<usize>)>;

/// `Session::set_kept_pages`'s check: the pages before the last stored
/// checkpoint loaded, the hash of their frames, and the engine holding
/// that checkpoint's state (whose writer makes the kept pages' font keys
/// again, `Globals::dl_fonts_hold`).
pub type KeptPages = Box<dyn FnMut(usize, [u64; 2], &mut Globals) -> bool>;

/// A heartbeat: (pass, pages the run shipped, the engine's state to read
/// the file it is in from), at every page and segment checkpoint (the
/// host's `progress-v1`, spec §6.8). It never stops a run and only reads.
pub type Progress = std::rc::Rc<dyn Fn(usize, usize, &mut Globals)>;

/// A convergence test stopped by newer work (`Obs::test`).
const PREEMPTED: &str = "preempted during the test";

/// `Options::branch_window`'s default: the old run's checkpoints within
/// this many pages after a run's restart page stay while the run goes on
/// (`Obs::thin_pending`). A sentence on full-1000 converges 33 pages on.
const BRANCH_WINDOW: usize = 64;

/// Behind a run, one old page checkpoint every this many pages stays
/// (`Obs::thin_pending`).
const BRANCH_BLOCK: usize = 64;

/// A pass that cannot converge because an `.aux` appeared (a first open's
/// next pass, the tools' follow-up: `Session::hold_old`) keeps the complete
/// run it replaces, so that an edit typed while it runs abandons it and
/// restarts at the edit (DESIGN.md §5.4, "provisional page"), when that run's
/// future holds at most this share of the undo logs' budget: 1 / HOLD_SHARE.
/// More (a long book), and only some of its checkpoints stay, merged
/// (`hold_bounded`): those within `HOLD_PAGES` pages of the viewport and of
/// the last edit, and pages' spaced as widely as the share needs; if even
/// the nearest hold more, nothing is kept, as before.
const HOLD_SHARE: usize = 4;

/// The pages around the viewport and the last edit whose checkpoints a
/// thinned hold keeps (`HOLD_SHARE`).
const HOLD_PAGES: usize = 3;

/// Old checkpoints `Obs::thin_pending` has merged away in this process
/// (`Session::mem_stats`' `branch_thinned`).
static BRANCH_THINNED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Whether external tools are due on what the last pass left (its journal:
/// the files it read), so that the passes stop for them (`Session::set_defer`).
pub type Defer = std::rc::Rc<dyn Fn(Option<&ReadLog>) -> bool>;

impl Obs {
    /// The pages the run shipped from where it started, or went back to.
    fn pages_from_here(&self) -> usize {
        self.new_pages.len() - self.went_back
    }

    /// The run has not read past an edit yet: a checkpoint now is a restart
    /// point before it, which the next keystroke there needs (the hold
    /// rested on the restart point being the newest one before the edit;
    /// after a restart from a page's start, with retention thinning
    /// segment checkpoints far from the cursor (`thin`), no other one may
    /// be: plain-1000 letter@middle restarted at its page's start at every
    /// keystroke, MEM-FOOTPRINT). A level reading an edited file at or
    /// before the edit's first byte says so.
    fn before_the_edit(&self, g: &mut Globals) -> bool {
        reads_before(g, self.unread.as_ref().unwrap_or(&self.edits))
    }

    /// Retention in the middle of a run (a long run would otherwise hold
    /// every page's log until it ends).
    fn thin(&mut self, g: &mut Globals) {
        let mut pages = self.known_pages.clone();
        let mut ck = self.known_ck.clone();
        if self.s0.is_none() {
            let l = g.layer();
            self.s0 = l.aux_point.or(l.s0);
        }
        for (i, p) in self.new_pages.iter().enumerate() {
            if let Some(c) = p.ckpt {
                pages.insert(c, self.base + i + 1);
            }
        }
        for &(c, n) in &self.taken {
            ck.insert(c, n);
        }
        // Newer work stops the merges, after THIN_SLICE of them at least
        // (so that typing does not put retention off for ever), and the
        // next checkpoint goes on (`on_checkpoint`); only where it may stop
        // the run (`newer_waiting`).
        let may_stop = !(self.preempt_after_s0 && g.layer().s0.is_none()) && !self.protecting();
        let preempt = self.preempt.clone().filter(|_| may_stop);
        let (pass, pages_now) = (self.pass, self.new_pages.len());
        let t0 = std::time::Instant::now();
        let mut stop =
            || t0.elapsed() >= THIN_SLICE && preempt.as_ref().is_some_and(|p| p(pass, pages_now));
        if !thin(
            g,
            self.budget,
            self.dense,
            self.far,
            self.cursor,
            self.s0,
            &[self.keep_r.as_slice(), &self.keep_rungs].concat(),
            &pages,
            &ck,
            &mut stop,
        ) {
            self.thin_due = true;
        }
        let ids: std::collections::HashSet<CheckpointId> = g.checkpoints().into_iter().collect();
        for p in self.new_pages.iter_mut() {
            if p.ckpt.is_some_and(|c| !ids.contains(&c)) {
                p.ckpt = None;
            }
        }
        self.taken.retain(|(c, _)| ids.contains(c));
        self.known_pages.retain(|c, _| ids.contains(c));
        self.known_ck.retain(|c, _| ids.contains(c));
    }

    /// Thin the old run's future (the pending branch) behind this run
    /// (lane P4-MEMORY-BUDGET). Until the run converges or ends, the
    /// branch keeps every checkpoint the old run took after the restart
    /// point, so a run that does not converge -- a sentence or a paragraph
    /// split that moves every later page break re-typesets the rest of the
    /// document -- holds both runs' logs at once: on plain-1000 222 MB of
    /// the old run's next to the new run's (measured 2026-10-06). The test
    /// compares this run's page j with the old run's page j alone, so once
    /// this run has shipped page j no old checkpoint before it is a target
    /// any more. Those the old run took more than `branch_window` pages
    /// after the restart page go, but for one page checkpoint every
    /// `BRANCH_BLOCK` pages: a reattached old run (this run abandoned for
    /// newer work) then still restarts and converges near any page, a block
    /// at most from it. Their logs are merged, never dropped
    /// (`Arena::retain_branch`): every old state kept stays exact.
    fn thin_pending(&mut self, g: &mut Globals) {
        let Some(window) = self.branch_window else {
            return;
        };
        let j = self.pages_so_far();
        let lo = self.base + window;
        if j <= lo + 1 || g.pending_ids().is_empty() {
            return;
        }
        let pinned = [
            self.s0,
            self.keep_r,
            g.layer().aux_done,
            g.layer().aux_point,
        ];
        let old_pages: std::collections::HashSet<CheckpointId> =
            self.old_pages.iter().filter_map(|p| p.ckpt).collect();
        let branch_ck = &self.branch_ck;
        let before = g.pending_ids().len();
        g.retain_pending(&|id| {
            let Some(&ck) = branch_ck.get(&id) else {
                return true;
            };
            ck <= lo
                || ck >= j
                || pinned.contains(&Some(id))
                || (ck % BRANCH_BLOCK == 0 && old_pages.contains(&id))
        });
        let gone = before - g.pending_ids().len();
        BRANCH_THINNED.fetch_add(gone as u64, std::sync::atomic::Ordering::Relaxed);
        if self.debug && gone > 0 {
            eprintln!(
                "[incr] page {j}: {gone} checkpoints of the old run merged away behind this run ({} MB of logs)",
                g.arena.log_bytes() >> 20
            );
        }
    }

    /// `written_same`, but not for a file whose bytes before the restart
    /// point are not the old run's (RECONVERGE, `recon_dirty`).
    fn written_same(&self, g: &Globals, o: &ExtRecord, new: &ExtRecord, p: &str) -> bool {
        !self.recon_dirty.contains(&system::out_key(p)) && written_same(g, o, new, p)
    }

    /// Whether the old run, from its checkpoint `o` to its end, never read
    /// `pdf_last_byte` (utils.c's `pdf_newline`, used only when an included
    /// PDF is written; `crate::pdftex::last_byte_reads`). Then the value
    /// there is dead for the old run's future: every read it made came
    /// after a flush set it anew, and the jump keeps that future.
    fn old_last_byte_reads_after(&self, o: &ExtRecord) -> bool {
        self.old_last_byte_reads_end == Some(o.last_byte_reads)
    }

    fn pages_so_far(&self) -> usize {
        self.base + self.new_pages.len()
    }

    /// READ-TRACK (`crate::dormant::worth`): whether a jump past a dormant
    /// line of level `j` from old checkpoint `old` (record `o`), going on
    /// live from `live` (its jump point when `None`), keeps at least as many
    /// pages as it typesets again.
    fn dormant_worth(
        &self,
        g: &Globals,
        old: CheckpointId,
        o: &ExtRecord,
        j: i32,
        live: Option<CheckpointId>,
    ) -> bool {
        let live = match live {
            Some(c) => c,
            None => {
                let pages: std::collections::HashSet<CheckpointId> =
                    self.old_pages.iter().filter_map(|p| p.ckpt).collect();
                match crate::dormant::jump_point(g, old, o, &pages, j, 0) {
                    Some(c) => c,
                    None => return false,
                }
            }
        };
        // (pages shipped at a checkpoint of the old run's)
        let shipped = |c: CheckpointId| {
            self.old_pages
                .iter()
                .position(|p| p.ckpt == Some(c))
                .map(|i| i + 1)
        };
        match (shipped(old), shipped(live)) {
            (Some(a), Some(b)) => crate::dormant::worth(a, b, self.old_pages.len()),
            _ => false,
        }
    }

    /// The PDF bytes written since the previous page.
    fn frame(&mut self, rec: &ExtRecord) -> ([u64; 2], u64) {
        let now = rec.files.iter().find_map(|f| match &f.stream {
            Stream::Out { path, len, .. } if path.ends_with(".pdf") => Some((path.clone(), *len)),
            _ => None,
        });
        let Some((path, len)) = now else {
            return ([0, 0], 0);
        };
        let from = match &self.pdf {
            Some((p, l)) if *p == path && *l <= len => *l,
            _ => 0,
        };
        let bytes = read_range(&path, from, len).unwrap_or_default();
        self.pdf = Some((path, len));
        (hash128(&bytes), bytes.len() as u64)
    }

    /// DESIGN.md §5.3's convergence test of the live state (just
    /// checkpointed as `new`) against the old run's checkpoint `old`.
    fn converged(&mut self, g: &mut Globals, new: &ExtRecord, old: CheckpointId) -> bool {
        let _busy = crate::busy::enter(crate::busy::Part::Test);
        let t = Instant::now();
        let i0 = crate::os::thread_counts();
        self.tests += 1;
        self.os_wait = None;
        let r = self.test(g, new, old);
        self.test_s += t.elapsed().as_secs_f64();
        if let (Some(a), Some(b)) = (i0, crate::os::thread_counts()) {
            *self.test_instr.get_or_insert(0) += b.0 - a.0;
        }
        match r {
            Ok(()) => true,
            Err(why) if why == PREEMPTED => {
                self.preempted = true;
                false
            }
            Err(why) => {
                if self.debug {
                    eprintln!("[incr] page {}: {why}", self.pages_so_far());
                }
                if why.starts_with(OS_PENDING) {
                    self.os_wait = Some(g.pdf_os_cntr);
                }
                if self.diffs.len() < 8 {
                    self.diffs
                        .push(format!("page {}: {why}", self.pages_so_far()));
                }
                false
            }
        }
    }

    /// The meanings a restore of old checkpoint `id` puts in, as one patch.
    fn patched_at(&self, id: CheckpointId) -> Option<std::sync::Arc<crate::readset::Patch>> {
        let v = self.patched.get(&id)?;
        match v.as_slice() {
            [] => None,
            [p] => Some(p.clone()),
            v => Some(std::sync::Arc::new(compose(v))),
        }
    }

    fn test(&mut self, g: &mut Globals, new: &ExtRecord, old: CheckpointId) -> Result<(), String> {
        let _m = crate::memstat::scope(crate::memstat::tag::TEST);
        if self.dead_verify.is_some() {
            return Err("dead-cell verify: the run goes on live to its end".into());
        }
        // L5, AUX-SHIFT: a checkpoint that holds the meanings an earlier
        // `.aux` gave (its restores patch them) is not the old run's state as
        // the old run's later pages saw it: `aux_exempt` compares the patched
        // meanings instead
        let held = self.patched_at(old);
        let holds = held.is_some();
        if holds && !(aux_shift_enabled() && g.host.ax.has_any()) {
            return Err("the old checkpoint holds meanings a later .aux changed".into());
        }
        let o = g
            .pending_record(old)
            .ok_or("the old checkpoint has no record")?;
        // (a) the same input position
        if o.files.len() != new.files.len() {
            return Err("file globals differ".into());
        }
        // READ-TRACK (`crate::dormant`): a dormant line may differ in its
        // unread rest, the edited file's stream with it
        let level = if crate::dormant::enabled() && self.shifts.is_empty() && !self.dormant_off {
            crate::dormant::Level::of(g)
        } else {
            None
        };
        let mut dorm_stream = None;
        for (i, (a, b)) in o.files.iter().zip(&new.files).enumerate() {
            if (a.buf, &a.line, a.pos, a.have_line, a.at_eof, a.err)
                != (b.buf, &b.line, b.pos, b.have_line, b.at_eof, b.err)
            {
                let edited = match (&a.stream, &b.stream) {
                    (Stream::In { path, .. }, Stream::In { path: p, .. }) => {
                        path == p && self.edits.iter().any(|e| e.path == *path)
                    }
                    _ => false,
                };
                if level.is_none()
                    || dorm_stream.is_some()
                    || !edited
                    || (a.buf, a.at_eof, a.err) != (b.buf, b.at_eof, b.err)
                {
                    return Err("an input file's lookahead differs".into());
                }
                // (before the diff the rule would cost: a jump from here
                // that is not worth it, `dormant::worth`, at its latest
                // point, is not worth it at an earlier one either)
                if !self.dormant_worth(g, old, &o, level.map_or(-1, |l| l.j), None) {
                    self.dormant_off = true;
                    return Err("an input file's lookahead differs".into());
                }
                dorm_stream = Some(i);
            }
            match (&a.stream, &b.stream) {
                (Stream::In { path, offset: x }, Stream::In { path: p, offset: y }) => {
                    if path != p {
                        return Err(format!("reading {p}, the old run {path}"));
                    }
                    // A file that changed again while the run was stopped
                    // (`finish`), after the compile's own edit of it: that
                    // edit places only the first change, and what the old
                    // run reads of it from here on may have changed since
                    // (review of #2870: a second edit far below the first,
                    // kept from the old run's later pages).
                    if self.stopped_changed.contains(path) {
                        return Err(format!(
                            "{path} changed while the run was stopped, and the old run reads it from {x}"
                        ));
                    }
                    match self.edits.iter().find(|e| e.path == *path) {
                        Some(e) => {
                            if *x < e.old_end() || e.remap(*x) != *y {
                                return Err(format!(
                                    "{path}: at {y}, the old run at {x} (edit at {}..{}, {:+})",
                                    e.prefix,
                                    e.old_end(),
                                    e.delta()
                                ));
                            }
                        }
                        // A file that changed with no edit to place its
                        // change: what the old run reads of it from here on
                        // may not be the file's now. `finish` adds the files
                        // that changed while the run was stopped to `changed`
                        // only; the stopped run had not opened such a file,
                        // the old run had it open here (edit fuzz, lane
                        // fuzz-2: beamer frames `\input` at the end, a frame
                        // edited while a preamble edit's compile ran, and the
                        // old run's frame pages were kept).
                        None if self.changed.contains(path) => {
                            return Err(format!(
                                "{path} changed, and the old run reads it from {x}"
                            ));
                        }
                        None => {
                            if x != y {
                                return Err(format!("{path}: at {y}, the old run at {x}"));
                            }
                        }
                    }
                }
                (
                    Stream::Out { path, len, at },
                    Stream::Out {
                        path: p,
                        len: l,
                        at: a,
                    },
                ) => {
                    if path != p {
                        return Err(format!("writing {p}, the old run {path}"));
                    }
                    // the jump keeps the new run's bytes of it
                    if let Some(why) = system::outside_change(p) {
                        return Err(why);
                    }
                    // The jump (`Globals::redo_to_remapped`) puts the old
                    // run's bytes from here on after the new run's: exact
                    // when every stream writes at the file's end. One
                    // behind it (another stream on the file truncated it
                    // since) would write into the part the new run wrote.
                    if at != len || a != l {
                        return Err(format!(
                            "{p}: a stream at {a} of {l}, the old run's at {at} of {len}"
                        ));
                    }
                }
                (x, y) => {
                    if x != y {
                        return Err("a file global's stream differs".into());
                    }
                }
            }
        }
        if o.effects_len != new.effects_len || o.tex_input_type != new.tex_input_type {
            return Err("an external effect since the restart".into());
        }
        // DESIGN.md §5.3 rule (c): which openings are the edited files'
        // (`crate::lineshift::Shift::with_tags`), as of this point: the old
        // run reads no changed file later (test (b)), so none is opened
        // again in what the convergence keeps.
        self.shifts = self
            .shifts
            .iter()
            .map(|s| s.with_tags(g))
            .collect::<Result<Vec<_>, _>>()?;
        // DESIGN.md §5.3's barriers: the old run's pages from here on made
        // an external effect (`\write18`) or read the clock
        // (`\pdfelapsedtime`); keeping them would not re-do it. They "block
        // reuse past the point where they are read": the old run's pages
        // before the first one are kept, and the run goes on live from the
        // last page checkpoint before it (`rerun_point`, `after_run`), which
        // re-does it and everything after it.
        // An effect a deterministic tool made, whose run would read the
        // same and leave what it left (`later_effects_kept`), is no
        // barrier: keeping the pages after it is re-doing it.
        let barrier_later = o.effects_len < self.old_effects_end
            && match self.later_effects_kept(g, &o, new) {
                Ok(()) => false,
                Err(why) => {
                    if self.debug {
                        eprintln!("[incr] a later external effect is a barrier: {why}");
                    }
                    true
                }
            };
        // DESIGN.md §5.3 rule (c): the old run's first read or print of a
        // line number from here on that the edit may have moved
        // (`crate::lineshift`) is a barrier too; and the run goes on live
        // from an old checkpoint the shift can be put right in.
        let line_barrier = self.line_barrier(g, old);
        let end_dirty = self.old_end_dirty(g);
        // (b) nothing the old run reads from here on has changed, and it
        // makes no lookup from here on whose answer is different now (a
        // file that appeared or disappeared: `\IfFileExists`, kpathsea's
        // probes, #1502). The restart point is before the first such
        // lookup, but an edit before it made the restart earlier still, and
        // keeping the old run's later pages kept its old answer.
        if self.changed_lookup_last.is_some_and(|b| o.reads.1 <= b) {
            return Err("the old run makes a lookup later whose answer changed".into());
        }
        // Only reads the convergence keeps: those before the old run's last
        // page checkpoint (`old_reads_end`). From there `\end{document}`
        // re-runs live (`end_point`, after the jump), and it re-reads the
        // `.aux` the pages wrote; that re-read of a changed `.aux` failed
        // every test of an `.aux` pass (PASS-REUSE, #1705).
        let from = o.reads.0.min(self.old_journal_all.len());
        let until = match self.old_reads_end {
            0 => self.old_journal_all.len(),
            e => e.min(self.old_journal_all.len()),
        };
        if let Some(p) = self.reads_changed(from, until.max(from)) {
            return Err(format!("the old run reads the changed {p} later"));
        }
        // (b'') ... nor a file one of the new run's commands rewrote since
        // the compile began: `changed` is what had changed when it began.
        // imakeidx's `\printindex` reads the `.ind` its makeindex just
        // wrote, and `theindex`'s `\twocolumn` ships a page with the file
        // open: an index entry edited before it, the old run's later pages
        // held the old index.
        if let Some(p) = self.rewritten_since_read(&o, new, from, until) {
            return Err(format!(
                "the old run reads {p} later, which a command rewrote"
            ));
        }
        // (b') ... nor a file one of the runs writes (DESIGN.md §5.3's
        // barrier "`\read` of a file written in this run"): what the new run
        // wrote there since the restart may differ from what the old run
        // read back.
        // Every later read counts here, of a file closed again as well: a
        // file both runs write and read back (beamer's `.vrb`, written and
        // `\input` for each fragile frame) was blanked in
        // the list searched here once closed, and a convergence before such a
        // read kept old pages typeset from what the old run wrote there
        // (soundness sweep A on the NixOS PC, beamer-fragile: a frame
        // with another frame's title, 2026-09-30).
        // Such a read is a barrier too: the old run's pages are kept up to
        // the last page checkpoint before it, like a barrier's.
        // A file both runs have open for output here, holding the same
        // bytes in both, is no barrier: the jump puts the old run's later
        // bytes after the new run's, so the file the old run reads later is
        // the one it read (a book's hints, written through its body and read
        // at its end, when the edit wrote no other hint). Only then: any
        // other file one of the runs writes is (`written_same`).
        // Nor is a file both runs wrote and closed, open in neither here,
        // that holds now what the old run's read found in it
        // (`reread_same`): *Infinite Descent* ×2's second copy reads again
        // the hints and solutions the first copy wrote and closed, and every
        // keystroke in the second copy re-typeset its last ~48 pages.
        let end = self.old_reads_end.min(self.old_journal_all.len());
        let mut written_read: Option<(usize, String)> = None;
        if from < end {
            let norm = |p: &str| p.strip_prefix("./").unwrap_or(p).to_string();
            let live = system::outputs_since(0);
            let written = |p: &str| {
                let p = norm(p);
                self.old_outputs.contains(&p) || live.iter().any(|o| norm(o) == p)
            };
            let mut same: HashMap<String, bool> = HashMap::new();
            let mut now: HashMap<String, Option<[u64; 2]>> = HashMap::new();
            let later = &self.old_journal_all[from..end];
            written_read = later
                .iter()
                .enumerate()
                .find(|&(i, f)| {
                    let p = f.path.as_str();
                    !p.is_empty()
                        && written(p)
                        && !reopened_after(g, &o, f)
                        && !*same
                            .entry(system::out_key(p))
                            .or_insert_with(|| self.written_same(g, &o, new, p))
                        && !reread_same(&o, new, &later[..i], f, &mut now)
                })
                .map(|(i, f)| (from + i, f.path.clone()));
        }
        // (b'') ... nor a lookup the old run makes later that found nothing,
        // of a file one of the runs has opened for output: a lookup that
        // finds nothing journals no read of a file, so (b') cannot see it,
        // and the compile checked the lookups (`changed_lookup_last`) before
        // the new run wrote anything. The old run's later pages kept their
        // "not found" where a run from scratch finds what the new run wrote
        // there (lane REVIEW-INCR: a write added before an `\IfFileExists`
        // of the same file, tests/incremental.rs). The run goes on live; a
        // checkpoint past the lookup can converge.
        if let Some(name) = self.later_lookup_now_written(&o) {
            return Err(format!(
                "the old run looks up {name} later and finds nothing; a run has written it"
            ));
        }
        // The same tests for the old run's reads after its last page
        // checkpoint, in `\end{document}`, which re-runs after the jump:
        // where they all pass, its reads read what they would in a run
        // that converges here, and the end may go on from the old run's
        // checkpoint inside it (`end_kept`).
        let end_same = {
            let files_end = self.old_journal_all.len();
            let all_end = self.old_journal_all.len();
            let norm = |p: &str| p.strip_prefix("./").unwrap_or(p).to_string();
            let live = system::outputs_since(0);
            let written = |p: &str| {
                let p = norm(p);
                self.old_outputs.contains(&p) || live.iter().any(|o| norm(o) == p)
            };
            let mut same: HashMap<String, bool> = HashMap::new();
            let mut now: HashMap<String, Option<[u64; 2]>> = HashMap::new();
            let from_all = from.min(all_end);
            let start = end.max(from_all);
            let since = &self.old_journal_all[from_all..];
            self.old_reads_end != 0
                && self
                    .reads_changed(until.max(from).min(files_end), files_end)
                    .is_none()
                && self
                    .rewritten_since_read(&o, new, until.max(from), files_end)
                    .is_none()
                && self.old_journal_all[start..]
                    .iter()
                    .enumerate()
                    .all(|(i, f)| {
                        let p = f.path.as_str();
                        p.is_empty()
                            || !written(p)
                            || reopened_after(g, &o, f)
                            || *same
                                .entry(system::out_key(p))
                                .or_insert_with(|| self.written_same(g, &o, new, p))
                            || reread_same(&o, new, &since[..start - from_all + i], f, &mut now)
                    })
        };
        self.end_same = end_same;
        let mut rerun_from =
            if barrier_later || written_read.is_some() || line_barrier.is_some() || end_dirty {
                match self.rerun_point(
                    g,
                    old,
                    o.effects_len,
                    written_read.as_ref().map(|r| r.0),
                    line_barrier.as_ref().map(|b| b.0),
                ) {
                    Some(m) => Some(m),
                    None => {
                        return Err(match written_read {
                            Some((_, p)) if !barrier_later => {
                                format!("the old run reads {p} later, which the runs write")
                            }
                            _ if barrier_later => format!(
                                "the old run reads a barrier (an external effect) later, and \
                                 has no page checkpoint before it to keep (line {:?})",
                                line_barrier.as_ref().map(|b| &b.1)
                            ),
                            _ => format!(
                                "the old run reads a moved line number next ({:?}), or has no \
                             later checkpoint the line shift can be put right in (its end's \
                             is {})",
                                line_barrier.as_ref().map(|b| &b.1),
                                if end_dirty { "dirty" } else { "clean" }
                            ),
                        })
                    }
                }
            } else {
                None
            };
        if self.debug && rerun_from.is_some() {
            eprintln!(
                "[incr] page {}: the old run's pages kept up to {rerun_from:?}: effect later {barrier_later}, \
                 read of a written file {written_read:?}, line {:?}, end dirty {end_dirty}",
                self.pages_so_far(),
                line_barrier.as_ref().map(|b| b.0)
            );
        }
        // the C parts (OBJ-RENUMBER, `crate::objrows`: but for `avl`
        // entries of renumbered objects, put in by the jump)
        self.obj_jump = None;
        // (what a test that passed left for a jump that newer work stopped is
        // no later test's: the run may have read the line since)
        self.dormant = None;
        let mut avl_diffs = vec![];
        if let Some(part) = new.cstate.difference_detail(&o.cstate) {
            if !crate::objrows::enabled() || !new.cstate.same_but_avl(&o.cstate) {
                return Err(format!("pdfTeX's C-part state differs ({part})"));
            }
            avl_diffs = new.cstate.avl.differences(&o.cstate.avl);
        }
        let written_idx = written_read.as_ref().map(|r| r.0);
        // the word space
        let last_byte_dead = self.old_last_byte_reads_after(&o);
        // The old run from here on never had a `\pdfsetmatrix` in effect:
        // then nothing it runs reads the dimensions `\pdfdest` leaves unset
        // (`crate::iso`), and neither does the new run, which runs the same
        // until the first such read.
        let dest_dims_dead = self.old_matrix_uses_end == Some(o.matrix_uses);
        // Newer work (`Session::set_preempt`) stops the comparison, which
        // may walk millions of words: the run then stops at this checkpoint
        // as if the work had come just before the test (`PREEMPTED`).
        let stop: Box<dyn FnMut() -> bool> = match (&self.preempt, self.interruptible) {
            (Some(p), true) => {
                let (p, pass, pages) = (p.clone(), self.pass, self.new_pages.len());
                Box::new(move || p(pass, pages))
            }
            _ => Box::new(|| false),
        };
        let t = Instant::now();
        let mut chars = crate::marks::Changed::default();
        let mut hist = None;
        // (compared as the restore would correct it, then shifted by the
        // edit)
        let mut stages = self
            .old_lines
            .get(&old)
            .map(|v| v.to_vec())
            .unwrap_or_default();
        stages.extend(self.shifts.iter().cloned());
        let active = crate::lineshift::Active::new(&stages);
        let mut aside = level.map(|level| crate::dormant::Aside {
            level,
            words: vec![],
        });
        let mut objs: Option<crate::objrows::Aside> = None;
        POOLS_DIFFER.with(|c| c.set(false));
        self.reg_jump = None;
        self.aux_jump = None;
        if aux_shift_enabled() && g.host.ax.has_any() {
            let lines = [&o.lines, &new.lines];
            let mut marked: Vec<i32> = lines
                .iter()
                .flat_map(|l| l.taints.iter().map(|t| t.head))
                .chain(
                    lines
                        .iter()
                        .flat_map(|l| l.regs.taints.iter().map(|t| t.head)),
                )
                .collect();
            marked.sort_unstable();
            AUX_REQ.with(|c| {
                *c.borrow_mut() = Some(AuxReq {
                    old: Some(old),
                    held,
                    marked: marked.into(),
                    patch: Default::default(),
                    compared: false,
                })
            });
        }
        let words = || {
            crate::lineshift::with_active(active, || {
                crate::iso::toks_scope(|| {
                    same_words(
                        g,
                        old,
                        last_byte_dead,
                        dest_dims_dead,
                        self.relabel,
                        self.debug,
                        stop,
                        &mut chars,
                        aside.as_mut(),
                        Some(&mut objs),
                        Some(&mut hist),
                    )
                })
            })
        };
        // REG-SHIFT (`crate::regshift`): a sparse `\count`'s value and its
        // marks' digits are collected, for the rule below to decide
        let (r, regs) = if crate::regshift::enabled() {
            crate::iso::with_regshift(&o.lines.regs.taints, &new.lines.regs.taints, words)
        } else {
            (words(), Default::default())
        };
        // AUX-SHIFT: the entries the comparison left out, with the new
        // meanings (checked below, once the other rules have had their say)
        let aux = AUX_REQ.with(|c| c.borrow_mut().take());
        let r = match r {
            // (every way to `Ok` compares the held meanings first)
            Ok(_) if holds && !aux.as_ref().is_some_and(|a| a.compared) => {
                Err("the old checkpoint holds meanings a later .aux changed".into())
            }
            r => r,
        };
        let aux = aux.map(|a| a.patch).filter(|p| !p.is_empty());
        // (characters only one run has used: the old run's journal must tell
        // what to do with them)
        let r = r.and_then(|n| {
            if !chars.is_empty() {
                let later = g.pending_marks(o.marks).ok_or("no used characters")?;
                chars.check(g, later)?;
                if self.debug {
                    eprintln!("[incr] used characters, by word: {chars:x?}");
                }
            }
            Ok(n)
        });
        // READ-TRACK: equal but for a dormant line: the old run's pages are
        // the new run's up to its last page checkpoint before it reads the
        // line, prints a line or opens a level (`dormant::jump_point`),
        // where the run goes on live with the dormant words put in
        let r = match (r, aside) {
            (Ok(n), Some(a)) if !a.words.is_empty() || dorm_stream.is_some() => {
                let pages: std::collections::HashSet<CheckpointId> =
                    self.old_pages.iter().filter_map(|p| p.ckpt).collect();
                let words = crate::dormant::jump_words(
                    a.words.iter().map(|w| (w.off, w.new)),
                    &g.arena,
                    std::mem::size_of_val(&g.buffer[0]),
                    a.level.loc,
                    g.first,
                );
                match crate::dormant::jump_point(g, old, &o, &pages, a.level.j, a.grow()) {
                    _ if words.is_none() => Err("a dormant line: no buffer region".into()),
                    None => Err(format!(
                        "a dormant line ({} words): the old run uses it before its next page",
                        a.words.len()
                    )),
                    Some(to) => {
                        let ids = g.pending_ids();
                        let at = |c: CheckpointId| ids.iter().position(|&i| i == c);
                        let live_from = match rerun_from {
                            Some(m) if at(m) <= at(to) => m,
                            _ => to,
                        };
                        if !self.dormant_worth(g, old, &o, a.level.j, Some(live_from)) {
                            self.dormant_off = true;
                            Err(format!(
                                "a dormant line ({} words): the jump would typeset more pages \
                                 than it keeps",
                                a.words.len()
                            ))
                        } else {
                            rerun_from = Some(live_from);
                            if self.debug {
                                eprintln!(
                                    "[incr] page {}: a dormant line ({} words), kept to checkpoint {to}",
                                    self.pages_so_far(),
                                    a.words.len()
                                );
                            }
                            self.dormant = Some(crate::dormant::Jump {
                                words: words.unwrap_or_default(),
                                stream: dorm_stream.map(|i| (i, new.files[i].clone())),
                                to,
                            });
                            Ok(n)
                        }
                    }
                }
            }
            // (the edited file's stream differs, and no word of a line: not a
            // dormant line, and the test fails as it would without the rule)
            (Ok(_), _) if dorm_stream.is_some() => {
                self.dormant_off = true;
                Err("an input file's lookahead differs".into())
            }
            // (a test past a dormant line that found another difference: the
            // next ones would too, the peeked token being another, so this run
            // tests no more of them, each a diff and a walk of the state; and
            // a test the rule let past the edited file's stream costs a diff
            // the ordinary test does not make)
            (Err(e), Some(a))
                if (!a.words.is_empty() || dorm_stream.is_some()) && e != PREEMPTED =>
            {
                self.dormant_off = true;
                Err(e)
            }
            (r, _) => r,
        };
        // OBJ-RENUMBER (`crate::objrows`, OBJ-RENUMBER.md §3 item 5): equal
        // but for renumbered objects' rows and `avl` entries. The old run's
        // pages are the new run's up to its last page checkpoint before it
        // first touches one of them, where the run goes on live with the
        // new run's rows and entries put in.
        let r = match r {
            Ok(n) if objs.is_some() || !avl_diffs.is_empty() => {
                let rows = objs.as_ref().map(|a| a.rows.clone()).unwrap_or_default();
                // (a lookup that only asks whether a key exists touches it
                // only when it exists in one state alone, and a duplicate
                // destination only where its answers differ: `objexist.ch`)
                let mut keys: Vec<u64> = avl_diffs.iter().map(|d| d.note()).collect();
                keys.extend(
                    avl_diffs
                        .iter()
                        .filter(|d| d.this == 0 || d.other == 0)
                        .map(|d| d.exist_note()),
                );
                keys.extend(crate::objrows::dup_touches(g, objs.as_ref(), &avl_diffs));
                // (names put in hold string numbers of this test's old
                // pool; past a jump that kept states of another pool they
                // name other texts: from that boundary on they go in as
                // that pool numbers them, `objrows::translate_at`, or the
                // boundary is a touch)
                let names = objs.as_ref().filter(|a| a.puts_names(g));
                keys.sort_unstable();
                keys.dedup();
                let recs = g.pending_lines();
                match recs.iter().position(|(i, _)| *i == old) {
                    _ if self.dormant.is_some() => {
                        Err("renumbered objects past a dormant line".to_string())
                    }
                    None => Err("renumbered objects: no record of the old checkpoint".to_string()),
                    Some(at) => {
                        let mut touch = crate::objrows::first_touch(&recs, at, &rows, &keys);
                        let mut segs = vec![];
                        if let Some(a) = names {
                            let end = touch.unwrap_or(recs.len());
                            for (kb, (id, r)) in recs.iter().enumerate().take(end).skip(at + 1) {
                                if r.objs.binary_search(&crate::objrows::POOL_BREAK).is_err() {
                                    continue;
                                }
                                match crate::objrows::translate_at(g, a, *id) {
                                    Ok(w) => segs.push((*id, w)),
                                    Err(e) => {
                                        if self.debug {
                                            eprintln!(
                                                "[incr] page {}: renumbered names past the pool \
                                                 boundary at checkpoint {id}: {e}",
                                                self.pages_so_far()
                                            );
                                        }
                                        touch = Some(kb);
                                        break;
                                    }
                                }
                            }
                        }
                        let ok = match touch {
                            None => Ok(()),
                            Some(k) => {
                                let lines = Some(line_barrier.as_ref().map_or(k, |b| b.0.min(k)));
                                match self.rerun_point(g, old, o.effects_len, written_idx, lines) {
                                    Some(m) => {
                                        rerun_from = Some(m);
                                        Ok(())
                                    }
                                    None => Err(format!(
                                        "renumbered objects ({} rows, {} keys): the old run \
                                         touches one before its next page",
                                        rows.len(),
                                        keys.len()
                                    )),
                                }
                            }
                        };
                        let words = match objs.as_ref() {
                            Some(a) => crate::objrows::translate(g, a, &o.cstate.avl),
                            None => Ok(vec![]),
                        };
                        ok.and(words).map(|words| {
                            if self.debug {
                                eprintln!(
                                    "[incr] page {}: renumbered objects: rows {rows:?}, {} avl \
                                     entries ({}), first touched in the old run at {touch:?}",
                                    self.pages_so_far(),
                                    avl_diffs.len(),
                                    avl_diffs
                                        .iter()
                                        .take(4)
                                        .map(|d| d.show())
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                );
                                if let Some(k) = touch {
                                    let o = &recs[k].1.objs;
                                    let hit = |n: u64| {
                                        keys.binary_search(&n).is_ok() && o.binary_search(&n).is_ok()
                                    };
                                    let hit_rows: Vec<String> = rows
                                        .iter()
                                        .filter_map(|&r| {
                                            if o.binary_search(&(r as u64)).is_ok() {
                                                Some(r.to_string())
                                            } else if hit(crate::lineshift::row_dup_note(r as u64)) {
                                                Some(format!("{r} (duplicate)"))
                                            } else {
                                                None
                                            }
                                        })
                                        .collect();
                                    let hit_keys: Vec<String> = avl_diffs
                                        .iter()
                                        .filter_map(|d| {
                                            if hit(d.note()) {
                                                Some(d.show())
                                            } else if hit(d.exist_note()) {
                                                Some(format!("{} (exists?)", d.show()))
                                            } else if hit(d.dup_note()) {
                                                Some(format!("{} (duplicate)", d.show()))
                                            } else {
                                                None
                                            }
                                        })
                                        .collect();
                                    eprintln!(
                                        "[incr]   touched there: rows {hit_rows:?}, keys {hit_keys:?}{}",
                                        if o.binary_search(&crate::objrows::POOL_BREAK).is_ok() {
                                            ", the pool boundary"
                                        } else {
                                            ""
                                        }
                                    );
                                }
                            }
                            if self.debug && !segs.is_empty() {
                                eprintln!(
                                    "[incr] page {}: renumbered names in {} more pool stretches",
                                    self.pages_so_far(),
                                    segs.len()
                                );
                            }
                            self.obj_jump = Some(crate::objrows::Jump {
                                words,
                                avl: std::mem::take(&mut avl_diffs),
                                segs,
                            });
                            n
                        })
                    }
                }
            }
            r => r,
        };
        // REG-SHIFT (`crate::regshift`, REG-SHIFT.md): equal but for
        // sparse `\count`s shifted by a constant whose marks' digits follow.
        // The old run's pages are the new run's up to its last page
        // checkpoint before it first reads one in another way, or gives one
        // a value the shift cannot carry; the jump puts the shift in.
        let r = match r {
            Ok(n) if !regs.sa.is_empty() || regs.marks.iter().any(|m| m.1 != m.2) => {
                let shifts =
                    crate::regshift::analyze(&regs, &o.lines.regs.taints, &new.lines.regs.taints);
                let recs = g.pending_lines();
                match (shifts, recs.iter().position(|(i, _)| *i == old)) {
                    (Err(e), _) => Err(format!("registers differ: {e}")),
                    (Ok(v), _) if v.is_empty() => Ok(n),
                    (Ok(_), _) if self.dormant.is_some() => {
                        Err("shifted registers past a dormant line".to_string())
                    }
                    (Ok(_), None) => {
                        Err("shifted registers: no record of the old checkpoint".to_string())
                    }
                    (Ok(v), Some(at)) => {
                        let touch = crate::regshift::first_touch(&recs, at, &v);
                        let ok = match touch {
                            None => Ok(()),
                            Some(k) => {
                                let lines = Some(line_barrier.as_ref().map_or(k, |b| b.0.min(k)));
                                match self.rerun_point(g, old, o.effects_len, written_idx, lines) {
                                    Some(m) => {
                                        let ids = g.pending_ids();
                                        let pos =
                                            |c: CheckpointId| ids.iter().position(|&i| i == c);
                                        rerun_from = match rerun_from {
                                            Some(r0) if pos(r0) <= pos(m) => Some(r0),
                                            _ => Some(m),
                                        };
                                        Ok(())
                                    }
                                    None => Err(format!(
                                        "shifted registers ({}): the old run reads one before \
                                         its next page",
                                        v.len()
                                    )),
                                }
                            }
                        };
                        ok.map(|()| {
                            if self.debug {
                                eprintln!(
                                    "[incr] page {}: shifted registers {:?}, first touched in the \
                                     old run at {touch:?}",
                                    self.pages_so_far(),
                                    v
                                );
                            }
                            self.reg_jump = Some(v);
                            n
                        })
                    }
                }
            }
            r => r,
        };
        // AUX-SHIFT (docs/design/engine-v2/AUX-SHIFT.md): equal but for the
        // meanings of names the restart point patched (`.aux` entries whose
        // new meanings L5 put in), which the old run's states hold as its
        // own `.aux` gave them. The old run's pages are the new run's up to
        // its last page checkpoint before it next reads one of them; the
        // jump puts the new meanings into the kept states up to there.
        let r = match (r, aux) {
            (Ok(n), Some(patch)) => {
                if self.dormant.is_some() || self.obj_jump.is_some() || self.reg_jump.is_some() {
                    Err("changed .aux entries with another rule's difference".to_string())
                } else {
                    match self.aux_barrier(g, old, &patch) {
                        Err(e) => Err(e),
                        Ok(touch) => {
                            let ok = match touch {
                                None => Ok(()),
                                Some(k) => {
                                    let lines =
                                        Some(line_barrier.as_ref().map_or(k, |b| b.0.min(k)));
                                    match self.rerun_point(
                                        g,
                                        old,
                                        o.effects_len,
                                        written_idx,
                                        lines,
                                    ) {
                                        Some(m) => {
                                            let ids = g.pending_ids();
                                            let pos =
                                                |c: CheckpointId| ids.iter().position(|&i| i == c);
                                            rerun_from = match rerun_from {
                                                Some(r0) if pos(r0) <= pos(m) => Some(r0),
                                                _ => Some(m),
                                            };
                                            Ok(())
                                        }
                                        None => Err(format!(
                                            "changed .aux entries ({}): the old run reads one \
                                             before its next page",
                                            patch.defs.len()
                                        )),
                                    }
                                }
                            };
                            ok.map(|()| {
                                if self.debug {
                                    eprintln!(
                                        "[incr] page {}: changed .aux entries {}, next read in the \
                                         old run at {touch:?}",
                                        self.pages_so_far(),
                                        patch.defs.len()
                                    );
                                }
                                self.aux_jump = Some(patch);
                                n
                            })
                        }
                    }
                }
            }
            (r, _) => r,
        };
        // (going on live from the barrier, this run could be stopped with the
        // old one gone: `attend` has no compile behind it to complete it)
        let r = match rerun_from {
            Some(m) if self.keep_old && r.is_ok() => {
                Err(format!("a barrier after {m}: the old run is kept"))
            }
            _ => r,
        };
        // (the old run's pages from here to its end are kept, and its
        // states are this run's: lane REVIEW)
        let r = r.and_then(|n| carry_garbage(g, &o, self.old_unset_reads_end).map(|()| n));
        self.pool_break = r.is_ok() && POOLS_DIFFER.with(|c| c.get());
        if r.is_err() {
            self.obj_jump = None;
            self.reg_jump = None;
            self.aux_jump = None;
        }
        if r.is_ok() {
            let n = crate::iso::last_dead_cells();
            if n > 0 && dead_verify_mode() {
                self.dormant = None;
                self.dead_verify = Some((self.pages_so_far(), n));
                self.iso_s += t.elapsed().as_secs_f64();
                return Err(format!(
                    "dead-cell verify: converged at page {} with {n} words in dead cells; going on live",
                    self.pages_so_far()
                ));
            }
            self.dead_cells = n;
            self.chars = chars;
            self.hist = hist;
            self.rerun_from = rerun_from;
        }
        self.iso_s += t.elapsed().as_secs_f64();
        r.map(|nodes| {
            self.iso_nodes = nodes;
        })
    }
}

/// FLASHTEX_VERIFY_LISTS (`Page::lists`).
fn verify_lists() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("FLASHTEX_VERIFY_LISTS").is_some())
}

/// PREAMBLE-PATCH: a preamble restart's comparison with the old run at the
/// end of the line after the edited ones (`Obs::pre_patch_test`).
///
/// A keystroke in `\title` restarts in the preamble (`preamble_restart`) and
/// runs the rest of the preamble and `\begin{document}`'s hooks again
/// before the title page, although all it changes is what `\title` defines.
/// A run restarted in the preamble reads the control sequences it meets
/// from its restart on (`rs_on`, `crate::readset`) and takes a checkpoint
/// `Q` at the end of the first line after the edited ones, where its
/// read-set begins a segment (`Layer::pre_force_line`), so that the next
/// keystroke there finds where the run first read each name after `Q`.
///
/// At its own `Q`, a run compares itself with the old run's. When they
/// differ only in the meanings of control sequences (`readset::aux_delta`,
/// verified as L5 verifies a changed `.aux`), and the input positions (the
/// old run's moved by the edit), the output, the terminal and the journal
/// agree since the restart point, then the old run from `Q` on is the new
/// run but for those meanings until it first reads one of them: it read
/// nothing changed (the edit lies before `Q`; no file it read later changed;
/// no lookup answers otherwise) and made no external effect. The compile
/// jumps to the old run (`Globals::redo_to_remapped`, as a convergence
/// does), restarts at its newest checkpoint before that first read with the
/// new meanings put in, and keeps them for the old checkpoints from `Q` to
/// there (`Session::defpatch`), the anchor among them: its key is taken
/// again (`take_s0`), and it is not persisted (`prepare_s0`).
struct PrePatch {
    /// The comparison's other half: `p0` is the restart point's record,
    /// `p1` the old run's `Q`, and the journal between them the old run's.
    probe: crate::revalidate::Probe,
    /// The meanings earlier patches put into the old `Q` (`defpatch`).
    before: crate::readset::Patch,
    /// The old run's anchor: the restart point must be at it or later
    /// (else the run would take the anchor again; it saves nothing then).
    anchor: CheckpointId,
    /// The old journal's reads of a changed file (their indices).
    changed_reads: Vec<usize>,
}

/// PREAMBLE-PATCH (`PrePatch`): where the old run goes on with `patch`'s
/// meanings put in: its newest checkpoint after its `Q` (record `o`) before
/// it reads one of the names (its read-set began a segment at `Q`: every
/// name's first read after it is there), makes an external effect or opens
/// a changed file, at or after its anchor (else the run would take the
/// anchor again, and that saves nothing).
fn pre_patch_restart(
    g: &Globals,
    pp: &PrePatch,
    o: &ExtRecord,
    patch: &crate::readset::Patch,
) -> Result<CheckpointId, String> {
    if patch.defs.is_empty() {
        return Err("no meaning differs".into());
    }
    let old = pp.probe.p1;
    let ids = g.pending_ids();
    let at = ids
        .iter()
        .position(|&i| i == old)
        .ok_or("the old run's checkpoint is not kept")?;
    let rs = g.pending_rs().ok_or("no read-set")?;
    if !rs.segment_starts_at(o.rs) {
        return Err("the old run's reads after it are not known".into());
    }
    let first = rs.first_read(o.rs, &patch.keys());
    let mut r = at;
    for (k, &c) in ids.iter().enumerate().skip(at + 1) {
        let Some(rc) = g.pending_record(c) else { break };
        if first.is_some_and(|f| rc.rs > f)
            || rc.effects_len != o.effects_len
            || pp
                .changed_reads
                .iter()
                .any(|&n| n >= o.reads.0 && n < rc.reads.0)
        {
            break;
        }
        r = k;
    }
    if ids
        .iter()
        .position(|&i| i == pp.anchor)
        .is_none_or(|k| r < k)
    {
        let names: Vec<String> = patch
            .defs
            .iter()
            .take(3)
            .map(|(n, _)| n.to_string())
            .collect();
        return Err(format!(
            "{} meanings differ ({}), read before the old run's anchor",
            patch.defs.len(),
            names.join(" ")
        ));
    }
    Ok(ids[r])
}

/// Where a preamble restart goes on (`PrePatch`): the old run's checkpoint
/// at the comparison, and the restart point, with the new meanings.
struct PreJump {
    patch: std::sync::Arc<crate::readset::Patch>,
    old: CheckpointId,
    r: CheckpointId,
}

impl Obs {
    /// PREAMBLE-PATCH (`PrePatch`): the new run at its `Q`, just
    /// checkpointed as `id`, against the old run's `Q`. `Ok`: where to go
    /// on; `Err`: why not (the run goes on). It changes nothing.
    fn pre_patch_test(
        &mut self,
        g: &mut Globals,
        id: CheckpointId,
        pp: &PrePatch,
    ) -> Result<PreJump, String> {
        let old = pp.probe.p1;
        if !g.pending_ids().contains(&old) {
            return Err("the old run's checkpoint is not kept".into());
        }
        if !self.shifts.is_empty() {
            return Err("the edit moves lines".into());
        }
        let o = g
            .pending_record(old)
            .ok_or("the old checkpoint has no record")?;
        let new = g.record_of(id)?;
        crate::revalidate::same_since(g, &pp.probe, &o, &new, &self.edits, true)?;
        if let Some(part) = new.cstate.difference_detail(&o.cstate) {
            return Err(format!("pdfTeX's C-part state differs ({part})"));
        }
        let t = Instant::now();
        let d = g.diff_pending(old)?;
        let read: Vec<i32> = {
            let rs = &g.layer().rs;
            rs.events[pp.probe.p0.rs.min(rs.len())..]
                .iter()
                .map(|e| e.p)
                .collect()
        };
        let mut r = None;
        let delta = meanings_delta(g, &d, &pp.before, &read, &mut |g, patch| {
            r = Some(pre_patch_restart(g, pp, &o, patch)?);
            Ok(())
        });
        drop(d);
        self.tests += 1;
        self.test_s += t.elapsed().as_secs_f64();
        let patch = delta?;
        let r = r.ok_or("no restart point")?;
        Ok(PreJump {
            patch: std::sync::Arc::new(patch),
            old,
            r,
        })
    }
}

impl Obs {
    /// READ-REVALIDATE (`crate::revalidate`): the new run at page
    /// `pr.page`, just checkpointed as `new`, against the old run's
    /// checkpoint `pr.p1` there: the same input positions (before every
    /// change), output, terminal and journal since the restart point
    /// (`revalidate::same_since`), and the same state, compared as the
    /// convergence test compares it (`cstate`, `same_words`) -- with no
    /// character the new run shipped that the old one had not (the old
    /// run's later states are kept as they are).
    fn probe_test(
        &mut self,
        g: &mut Globals,
        new: &ExtRecord,
        pr: &crate::revalidate::Probe,
    ) -> Result<(), String> {
        crate::os::phase_mark('q');
        let old = pr.p1;
        if self.patched_at(old).is_some() {
            return Err("the old checkpoint holds meanings a later .aux changed".into());
        }
        let o = g
            .pending_record(old)
            .ok_or("the old checkpoint has no record")?;
        crate::revalidate::same_since(g, pr, &o, new, &self.edits, false)?;
        self.shifts = self
            .shifts
            .iter()
            .map(|s| s.with_tags(g))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(part) = new.cstate.difference_detail(&o.cstate) {
            return Err(format!("pdfTeX's C-part state differs ({part})"));
        }
        // (the convergence test's dead `pdf_last_byte` rests on the old
        // run's whole future, which a restart at `P2` does not keep:
        // compared here)
        let last_byte_dead = false;
        // The dimensions `\pdfdest` leaves unset (`crate::iso`) hold
        // whatever the memory held, which differs between runs that
        // allocated differently (on Infinite Descent x2 the keystroke after
        // the first at a new place failed here on a destination's words,
        // and typeset 4 pages instead of 1; lane LATE-EDIT). They are read
        // only with a `\pdfsetmatrix` in effect (`matrix_uses`). What a
        // restart at `P2` keeps of the old run past `P1` is its pages up to
        // `P2`: when the old run found no matrix in effect between them,
        // those pages never read the words. From `P2` on the run is live
        // from the old run's state, with the old run's words in every
        // destination still in it, and one it ships under a matrix reads
        // them where a scratch run reads its own: the old run's states are
        // marked (`carry_garbage`), and such a read redoes the compile from
        // scratch (`Session::compile_pass`; review of #1908, lane REVIEW).
        let dest_dims_dead = g
            .pending_record(pr.p2)
            .is_some_and(|r| r.matrix_uses == o.matrix_uses);
        let mut chars = crate::marks::Changed::default();
        let mut stages = self
            .old_lines
            .get(&old)
            .map(|v| v.to_vec())
            .unwrap_or_default();
        stages.extend(self.shifts.iter().cloned());
        let active = crate::lineshift::Active::new(&stages);
        let t = Instant::now();
        self.tests += 1;
        let r = crate::lineshift::with_active(active, || {
            same_words(
                g,
                old,
                last_byte_dead,
                dest_dims_dead,
                self.relabel,
                self.debug,
                Box::new(|| false),
                &mut chars,
                None,
                None,
                None,
            )
        });
        self.test_s += t.elapsed().as_secs_f64();
        r?;
        if !chars.is_empty() {
            return Err("one run shipped characters the other had not".into());
        }
        // #1896: from `P1` on the old run is this one's up to `P2` in the
        // new numbering, which its checkpoints there get (`held_shifts`).
        // What it read or printed of a line the edit moved between them
        // (`crate::lineshift`'s journal) is not: a barrier, as after a
        // convergence (`line_barrier`); nor is a `P2` the shift cannot be
        // put right in (`Shift::dirty`).
        if !self.shifts.is_empty() {
            let recs = g.pending_lines();
            let pos = |id: CheckpointId| recs.iter().position(|(i, _)| *i == id);
            let (Some(a), Some(b)) = (pos(old), pos(pr.p2)) else {
                return Err("no line journal between P1 and P2".into());
            };
            if let Some(x) = recs[(a + 1).min(b)..=b].iter().find_map(|(_, r)| {
                r.here
                    .iter()
                    .find(|x| self.shifts.iter().any(|s| s.moves(x)))
            }) {
                return Err(format!(
                    "the old run read or printed a moved line before P2: {x:?}"
                ));
            }
            if self.shifts.iter().any(|s| s.dirty(&recs[b].1)) {
                return Err("P2 holds a line the shift cannot correct".into());
            }
        }
        // (the old run's pages from `P1` to `P2` are kept, and its states
        // from `P2` are this run's. When the old run reads a destination's
        // unset words anywhere after `P1`, the run from `P2` would likely
        // read them too, and redo the compile: the run goes on from `P0`
        // instead, its memory a scratch run's)
        carry_garbage(g, &o, self.old_unset_reads_end)?;
        self.probe_shifts = self.shifts.clone();
        Ok(())
    }

    /// A changed file the old run opened in the reads `from..to` of its
    /// journal. (A close reads nothing: the convergence test checks the
    /// streams still open by their positions.)
    fn reads_changed(&self, from: usize, to: usize) -> Option<&str> {
        self.old_journal_all[from..to]
            .iter()
            .find(|f| f.closed_at.is_none() && self.changed.contains(&f.path))
            .map(|f| f.path.as_str())
    }

    /// A file the old run reads from its checkpoint record `o` on (a stream
    /// open there, or a later read before `until`, the journal's index)
    /// that a command of the new run (an external effect it made since its
    /// restart: one not in the old run's list) has rewritten since the old
    /// run read it, if any. Not those the runs write (test (b')).
    ///
    /// The files changed when the compile began (`changed`) are checked too:
    /// `Session::changes` set their journal entries to the disk then (the
    /// signature, and the content or hash), so this compares the disk now
    /// with the disk at the start. The edits' remap (test (a)) describes
    /// the file as it was at the start; one a command of the new run then
    /// rewrote (a `.ind` already changed when the compile began, which the
    /// new run's makeindex writes again) is not that file any more. An
    /// edited source, which nothing rewrites during a compile, still passes.
    fn rewritten_since_read(
        &self,
        o: &ExtRecord,
        new: &ExtRecord,
        from: usize,
        until: usize,
    ) -> Option<String> {
        let live = system::external_effects();
        let kept = live
            .iter()
            .zip(self.old_effects.iter())
            .take_while(|(a, b)| a.seq == b.seq)
            .count();
        if new.effects_len <= kept {
            return None;
        }
        let norm = |p: &str| p.strip_prefix("./").unwrap_or(p).to_string();
        let outs = system::outputs_since(0);
        let skip = |p: &str| {
            let n = norm(p);
            p.is_empty() || self.old_outputs.contains(&n) || outs.iter().any(|x| norm(x) == n)
        };
        let all = &self.old_journal_all;
        let open = o.files.iter().filter_map(|f| match &f.stream {
            Stream::In { path, .. } => all[..from.min(all.len())]
                .iter()
                .rev()
                .find(|r| r.path == *path && r.closed_at.is_none()),
            _ => None,
        });
        let later = all[from.min(all.len())..until.min(all.len())]
            .iter()
            .filter(|r| r.closed_at.is_none());
        let mut seen: HashMap<&str, bool> = HashMap::new();
        for r in open.chain(later) {
            if skip(&r.path) {
                continue;
            }
            let same = *seen.entry(r.path.as_str()).or_insert_with(|| {
                StatSig::of(&r.path).as_ref() == Some(&r.stat)
                    || std::fs::read(crate::os::name_path(&r.path))
                        .ok()
                        .is_some_and(|d| match &r.content {
                            // (a user's file: `changes` keeps its content and
                            // zeroes the hash)
                            Some(c) => c.as_slice() == d.as_slice(),
                            None => crate::persist::hash128(&d) == r.hash,
                        })
            });
            if !same {
                return Some(r.path.clone());
            }
        }
        None
    }

    /// Whether every external effect the old run made after its checkpoint
    /// record `o` (DESIGN.md §5.3's barriers) would be made again exactly
    /// as it was by the run that converges here: each is a run of a
    /// deterministic tool the engine runs itself (`\write18` to makeindex,
    /// `system::ToolMemo`) that would read what it read and that left
    /// what is on disk now. Then keeping the old run's later pages is
    /// re-doing them, as latexmk reruns a tool only when its inputs
    /// changed, and a miss leaves the effect a barrier, re-done live.
    ///
    /// The run that converges goes on as the old run did (the rest of the
    /// test), so it would run the same commands, and each tool's inputs:
    ///
    /// * a file the runs write (an index's `.idx`): open in both here with
    ///   the same bytes (`written_same`: the jump puts the old run's later
    ///   bytes after them, so it holds what the old run's tool read), or
    ///   open in neither and holding now what the tool read (if the old
    ///   run writes it again first, it writes what it wrote: the bytes the
    ///   tool read);
    /// * a file an earlier one of these tools wrote: what that one wrote;
    /// * any other file, a style file kpathsea found, a name's
    ///   readability: the same now.
    ///
    /// What they wrote is on disk now as the last of them left each file
    /// (none of the new run's commands wrote it since).
    fn later_effects_kept(
        &self,
        g: &Globals,
        o: &ExtRecord,
        new: &ExtRecord,
    ) -> Result<(), String> {
        let later = self
            .old_effects
            .get(o.effects_len..self.old_effects_end)
            .ok_or("the old run's effects are not known")?;
        let live = system::outputs_since(0);
        // the files the runs write, by `file_key`
        let tex: HashMap<String, &str> = self
            .old_outputs
            .iter()
            .map(String::as_str)
            .chain(live.iter().map(String::as_str))
            .map(|p| (system::file_key(p), p))
            .collect();
        let open = |r: &ExtRecord, p: &str| {
            let k = system::out_key(p);
            r.files.iter().any(|f| match &f.stream {
                Stream::Out { path, .. } | Stream::In { path, .. } => system::out_key(path) == k,
                _ => false,
            })
        };
        let mut left: HashMap<String, Option<[u64; 2]>> = HashMap::new();
        for e in later {
            let cmd = || String::from_utf8_lossy(&e.command).into_owned();
            let m = e
                .memo
                .as_ref()
                .ok_or_else(|| format!("{} {} is no tool run it can keep", e.kind, cmd()))?;
            for (name, found) in &m.lookups {
                #[cfg(feature = "makeindex")]
                let now = crate::makeindex::find_ist_now(name);
                #[cfg(not(feature = "makeindex"))]
                let now: Option<Vec<u8>> = None;
                if now != *found {
                    return Err(format!("{}: its style file is found elsewhere now", cmd()));
                }
            }
            for (p, h) in &m.reads {
                let k = system::file_key(p);
                if let Some(w) = left.get(&k) {
                    if w != h {
                        return Err(format!(
                            "{}: {p} is not what the tool before it left",
                            cmd()
                        ));
                    }
                    continue;
                }
                let same = match tex.get(&k) {
                    Some(t) => {
                        self.written_same(g, o, new, t)
                            || (!open(o, t)
                                && !open(new, t)
                                && h.is_some()
                                && system::read_logical(t)
                                    .ok()
                                    .map(|d| crate::persist::hash128(&d))
                                    == *h)
                    }
                    None if system::is_own_output(p) => false,
                    None => system::tool_read_hash(p) == Ok(*h),
                };
                if !same {
                    return Err(format!("{}: {p} would be read with other bytes", cmd()));
                }
            }
            for (p, ok) in &m.access {
                let k = system::file_key(p);
                let now = match left.get(&k) {
                    Some(w) => w.is_some(),
                    None => match tex.get(&k) {
                        Some(t) => self.written_same(g, o, new, t) || system::readable(p),
                        None => system::readable(p),
                    },
                };
                if now != *ok {
                    return Err(format!("{}: whether {p} is readable has changed", cmd()));
                }
            }
            for (p, h) in &m.writes {
                left.insert(system::file_key(p), *h);
            }
        }
        for (k, h) in &left {
            if tex.contains_key(k) || system::disk_hash(k) != *h {
                return Err(format!("{k} is not as the old run's tool left it"));
            }
        }
        Ok(())
    }

    /// The old run's last page checkpoint from `old` on (excluding `old`
    /// itself) before its first later external effect -- one past
    /// `effects`, the count at `old` -- and before it opens the journal
    /// entry `read` (a file the runs write), if any: keeping the old run's
    /// pages up to there and running on from it re-does both (DESIGN.md
    /// §5.3: barriers "block reuse past the point where they are read").
    /// A checkpoint whose record has made no further effect and has opened
    /// fewer than `read` + 1 files was taken before both. `None` when there
    /// is no such checkpoint after `old`.
    fn rerun_point(
        &self,
        g: &Globals,
        old: CheckpointId,
        effects: usize,
        read: Option<usize>,
        lines: Option<usize>,
    ) -> Option<CheckpointId> {
        let at = self.old_pages.iter().position(|p| p.ckpt == Some(old))?;
        let order: HashMap<CheckpointId, usize> = match lines {
            Some(_) => g
                .pending_ids()
                .into_iter()
                .enumerate()
                .map(|(k, i)| (i, k))
                .collect(),
            None => HashMap::new(),
        };
        let mut m = None;
        for id in self.old_pages[at + 1..].iter().filter_map(|p| p.ckpt) {
            let rec = g.pending_record(id)?;
            if rec.effects_len > effects
                || read.is_some_and(|i| rec.reads.0 > i)
                || lines.is_some_and(|b| order.get(&id).is_none_or(|&k| k >= b))
            {
                break;
            }
            // (one the line shift cannot be put right in is no place to go
            // on from: `crate::lineshift::Shift::dirty`)
            if !self.shifts.iter().any(|s| s.dirty(&rec.lines)) {
                m = Some(id);
            }
        }
        m
    }

    /// AUX-SHIFT: the place in the old run's checkpoint order of the first
    /// record after checkpoint `old` whose interval reads one of `patch`'s
    /// names, or that cannot say (`None`: no later read).
    fn aux_barrier(
        &self,
        g: &Globals,
        old: CheckpointId,
        patch: &crate::readset::Patch,
    ) -> Result<Option<usize>, String> {
        let recs = g.pending_lines();
        let at = recs
            .iter()
            .position(|(i, _)| *i == old)
            .ok_or("changed .aux entries: no record of the old checkpoint")?;
        let new: HashMap<u64, Option<i64>> = patch
            .defs
            .iter()
            .map(|(n, m)| {
                let v = match m {
                    crate::readset::Meaning::Macro { toks, .. } => {
                        crate::auxread::digits_value(toks)
                    }
                    _ => None,
                };
                (n.key(), v)
            })
            .collect();
        Ok(crate::auxread::first_read(&recs, at, &new))
    }

    /// DESIGN.md §5.3 rule (c): the old run's first read or print of a line
    /// number after checkpoint `old` that an edit may have moved
    /// (`crate::lineshift`), and the place in the old run's checkpoint order
    /// of the checkpoint after it (its record's interval holds it): what the
    /// old run read or printed there would be another number now.
    fn line_barrier(
        &self,
        g: &Globals,
        old: CheckpointId,
    ) -> Option<(usize, crate::lineshift::LineRead)> {
        if self.shifts.is_empty() {
            return None;
        }
        let recs = g.pending_lines();
        let Some(at) = recs.iter().position(|(i, _)| *i == old) else {
            // (cannot tell: at once)
            return Some((0, crate::lineshift::LineRead::default()));
        };
        recs.iter()
            .enumerate()
            .skip(at + 1)
            .find_map(|(k, (_, r))| {
                r.here
                    .iter()
                    .find(|x| self.shifts.iter().any(|s| s.moves(x)))
                    .map(|x| (k, x.clone()))
            })
    }

    /// Whether the old run's last page checkpoint (where `\end{document}`
    /// would re-run from) holds a line number of unknown file that an edit
    /// may have moved (`crate::lineshift::Shift::dirty`).
    fn old_end_dirty(&self, g: &Globals) -> bool {
        if self.shifts.is_empty() {
            return false;
        }
        let Some(id) = self.old_pages.iter().rev().find_map(|p| p.ckpt) else {
            return false;
        };
        match g.pending_record(id) {
            Some(r) => self.shifts.iter().any(|s| s.dirty(&r.lines)),
            None => true,
        }
    }

    /// Test (b''): the first lookup the old run makes after its checkpoint
    /// record `o` (up to its last page checkpoint, as (b)) that found
    /// nothing and finds a file now that one of the runs opened for output.
    /// The candidates are matched by file name first (with TeX's `.tex`),
    /// then made again as `Session::changes` makes the compile's lookups
    /// again (`lookupproof::Verifier`, from the proof where it holds), and
    /// one that finds a file of `fixed_created` is passed over as there: the
    /// two cannot disagree about a lookup.
    fn later_lookup_now_written(&self, o: &ExtRecord) -> Option<String> {
        let lookups = &self.old_journal_lookups;
        let from = o.reads.1.min(lookups.len());
        let end = self
            .old_lookups_end
            .map_or(lookups.len(), |e| e.min(lookups.len()));
        if from >= end || !lookups[from..end].iter().any(|l| l.found.is_none()) {
            return None;
        }
        let name_of = |p: &str| {
            std::path::Path::new(p)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        };
        let written: std::collections::HashSet<String> = system::outputs_since(0)
            .iter()
            .chain(self.old_outputs.iter())
            .filter_map(|p| name_of(p))
            .collect();
        let mut verify = crate::lookupproof::Verifier::new();
        lookups[from..end]
            .iter()
            .find(|l| {
                l.found.is_none()
                    && name_of(&l.name).is_some_and(|n| {
                        written.contains(&n) || written.contains(&format!("{n}.tex"))
                    })
                    && verify
                        .lookup_again_deps(l)
                        .0
                        .is_some_and(|p| !self.fixed_created.contains(&system::out_key(&p)))
            })
            .map(|l| l.name.clone())
    }
}

thread_local! {
    /// The converging test's `same_words` compared string pools that differ
    /// (the strings rule, #2851): `Obs::pool_break`.
    static POOLS_DIFFER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// `same_words`: the comparison it is making found the variable-size
    /// memory different (`LO_DIFFERED` once it held).
    static LO_DIFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Whether the last `same_words` that held found the variable-size
    /// memory different between the runs: free cells, dead cells, nodes at
    /// other addresses or a destination's unset words, all of which a later
    /// destination's unset words can show (`pdftex::garbage`, lane REVIEW).
    /// One-word memory (`hi_mem_min` on) is left out: a one-word node is
    /// written whole when it is made.
    static LO_DIFFERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// AUX-SHIFT (set by `Obs::test`): the names a convergence test may find
    /// holding other meanings, and what `same_words` found.
    static AUX_REQ: std::cell::RefCell<Option<AuxReq>> = const { std::cell::RefCell::new(None) };
}

/// AUX-SHIFT: a convergence test's request (`Obs::test`) and its
/// outcome: the entries `same_words` left out of the structural comparison
/// (`iso::with_exempt`), with the new state's meanings.
#[derive(Default)]
struct AuxReq {
    /// The old checkpoint tested.
    old: Option<CheckpointId>,
    /// The meanings a restore of `old` puts in (`Session::defpatch`).
    held: Option<std::sync::Arc<crate::readset::Patch>>,
    /// The heads of the lists either state marks (line-number taints,
    /// REG-SHIFT's): never left out.
    marked: std::rc::Rc<[i32]>,
    patch: crate::readset::Patch,
    /// `aux_exempt` ran (and `patch` is its answer).
    compared: bool,
}

fn aux_shift_enabled() -> bool {
    crate::auxread::enabled()
}

/// Put `p` into the checkpoints `ids`, over the patches they hold: one patch
/// each, shared by the checkpoints that held the same ones (a book's labels
/// are thousands of meanings, and its kept checkpoints hundreds).
fn patch_kept(
    defpatch: &mut HashMap<CheckpointId, Vec<std::sync::Arc<crate::readset::Patch>>>,
    ids: &[CheckpointId],
    p: &std::sync::Arc<crate::readset::Patch>,
) {
    use crate::readset::Patch;
    use std::sync::Arc;
    // (the patches held before, which their addresses in the key need alive,
    // and those with `p` as one)
    type Made = (Vec<Arc<Patch>>, Arc<Patch>);
    let mut made: HashMap<Vec<*const Patch>, Made> = HashMap::new();
    for &id in ids {
        let held = defpatch.entry(id).or_default();
        if held.is_empty() {
            held.push(p.clone());
            continue;
        }
        let key: Vec<*const Patch> = held.iter().map(Arc::as_ptr).collect();
        let (_, all) = made
            .entry(key)
            .or_insert_with(|| (held.clone(), Arc::new(compose(held).then(p))));
        *held = vec![all.clone()];
    }
}

/// The patches `v`, in order, as one.
fn compose(v: &[std::sync::Arc<crate::readset::Patch>]) -> crate::readset::Patch {
    v.iter()
        .fold(crate::readset::Patch::default(), |a, p| a.then(p))
}

const CALL_TY: i32 = crate::generated::consts::call;
const LONG_OUTER_CALL_TY: i32 = crate::generated::consts::long_outer_call;

/// AUX-SHIFT: the flagged names (`crate::auxread`, the live state's) whose
/// meaning in the old state (`d`) is not the live one: the slots to leave
/// out of the structural walk, and the live meanings the jump puts in. Each
/// is a macro of the same type in both states, at the same slot.
///
/// `held`: the meanings a restore of the old checkpoint puts in, which its
/// state as stored lacks. The old run's later pages saw those, so they are
/// what the live meanings are compared with: a name whose stored body
/// differs and whose held one does not needs no patch, and one whose stored
/// body is the live one (an edit undone) needs one if the held one differs.
/// `Err`: a held meaning this cannot compare.
fn aux_exempt(
    g: &Globals,
    d: &crate::arena::ChunkDiff,
    words: &[crate::statediff::WordDiff],
    marked: &[i32],
    old_id: Option<CheckpointId>,
    held: Option<&crate::readset::Patch>,
) -> Result<(Vec<i32>, crate::readset::Patch), String> {
    use crate::readset::Meaning;
    let mut differ: Vec<i32> = words
        .iter()
        .filter(|w| w.region == "eqtb" && w.scalar.is_none())
        .map(|w| w.index as i32 + 1)
        .collect();
    differ.sort_unstable();
    let mut slots = vec![];
    let mut patch = crate::readset::Patch::default();
    // (no entry differs, but a body may where it sits: the new pass read the
    // `.aux` into the nodes the old one did)
    let bodies = words
        .iter()
        .any(|w| w.region == "mem" && w.scalar.is_none());
    if differ.is_empty() && !bodies && held.is_none() {
        return Ok((slots, patch));
    }
    let old = crate::readset::View::old(g, d)?;
    let new = crate::readset::View::live(g)?;
    let mut held_at: HashMap<i32, &Meaning> = HashMap::new();
    if let Some(h) = held {
        let cannot = |n: &crate::readset::Name| {
            format!("the old checkpoint holds a meaning a later .aux changed ({n})")
        };
        if let Some((n, _)) = h.defs.iter().find(|(n, _)| h.share.contains_key(&n.key())) {
            return Err(cannot(n));
        }
        for (n, m) in &h.defs {
            match new.lookup(n) {
                Some(p) if g.host.ax.has(p) && old.name(p).as_ref() == Some(n) => {
                    held_at.insert(p, m);
                }
                _ => return Err(cannot(n)),
            }
        }
    }
    // (what the old run's later pages saw)
    let was = |p: i32| -> Result<Meaning, String> {
        match held_at.get(&p) {
            Some(m) => Ok((*m).clone()),
            None => old.meaning(p),
        }
    };
    // (a meaning a group still open saved: its end restores it, which no
    // patch of the old run's states can follow; `readset::apply` refuses)
    let saved: std::collections::HashSet<i32> = (0..g.save_ptr.max(0) as usize)
        .map(|k| g.save_stack[k].hh())
        .filter(|e| e.b0() == 0 || e.b0() == 1)
        .map(|e| e.rh())
        .collect();
    // (and the flagged macros whose body sits where it did, with other
    // tokens: a node of it among the differing words of `mem`)
    // (a bit a word: thousands differ on every page, and a hashed set of
    // them cost an ordinary key 20 million instructions a test)
    let mut mem_differ: Vec<u64> = vec![];
    for w in words {
        if w.region == "mem" && w.scalar.is_none() {
            let i = w.index / 64;
            if mem_differ.len() <= i {
                mem_differ.resize(i + 1, 0);
            }
            mem_differ[i] |= 1 << (w.index % 64);
        }
    }
    let differs = |q: i32| {
        mem_differ
            .get(q as usize / 64)
            .is_some_and(|w| w >> (q % 64) & 1 != 0)
    };
    if !mem_differ.is_empty() {
        let entries = differ.len();
        for p in g.host.ax.slots() {
            if differ[..entries].binary_search(&p).is_ok() {
                continue;
            }
            let w = new.eqtb(p);
            if !(CALL_TY..=LONG_OUTER_CALL_TY).contains(&((w >> 48) as i32 & 0xFFFF)) {
                continue;
            }
            let mut q = w as u32 as i32;
            let mut n = 0;
            while q > 0 && (q as usize) < g.mem.len() && n < 100_000 {
                if differs(q) {
                    differ.push(p);
                    break;
                }
                q = g.mem[q as usize].hh_rh();
                n += 1;
            }
        }
    }
    differ.extend(held_at.keys());
    differ.sort_unstable();
    differ.dedup();
    differ.retain(|&p| g.host.ax.has(p));
    // (the old run's very next interval reads one whose meaning differs: no
    // page can be kept, and the other meanings are not worth building; a
    // book's labels, whose `\ref`s are on nearly every page)
    if let Some(id) = old_id.filter(|_| !differ.is_empty()) {
        if let Some(next) = g.pending_lines_after(id) {
            let mut new_vals: HashMap<u64, Option<i64>> = HashMap::new();
            for &p in &differ {
                let k = crate::readset::name_key_of(g, p);
                let read = next.names.binary_search(&k).is_ok()
                    || next.outs.as_chunks::<2>().0.iter().any(|w| w[0] == k);
                if read && was(p)? != new.meaning(p)? {
                    new_vals.insert(k, g.ax_live_digits(p));
                }
            }
            if !new_vals.is_empty() && crate::auxread::reads(&next, &new_vals) {
                return Err(format!(
                    "changed .aux entries ({}): the old run reads one in its next interval",
                    differ.len()
                ));
            }
        }
    }
    for p in differ {
        let (stored, seen, live) = (old.meaning(p)?, was(p)?, new.meaning(p)?);
        if stored == live && seen == live {
            continue;
        }
        // a macro of one type (a token-only read sees it, `auxread`), global
        // (all a patch can put in), and neither saved nor marked
        let ty = |m: &Meaning| match m {
            Meaning::Macro { ty, level, .. } if *level == crate::readset::LEVEL_ONE => Some(*ty),
            _ => None,
        };
        let heads = (old.eqtb(p) as u32 as i32, new.eqtb(p) as u32 as i32);
        let name = new.name(p).filter(|n| old.name(p).as_ref() == Some(n));
        let can = !saved.contains(&p)
            && marked.binary_search(&heads.0).is_err()
            && marked.binary_search(&heads.1).is_err()
            && ty(&live).is_some()
            && ty(&stored) == ty(&live)
            && ty(&seen) == ty(&live);
        let Some(n) = name.filter(|_| can) else {
            // (without a held meaning the walk pairs the entry as it is and
            // finds the difference; it knows nothing of a held one)
            if held_at.contains_key(&p) {
                return Err(format!(
                    "the old checkpoint holds a meaning a later .aux changed (entry {p})"
                ));
            }
            continue;
        };
        if stored != live {
            slots.push(p);
        }
        if seen != live {
            patch.defs.push((n, live));
        }
    }
    Ok((slots, patch))
}

/// See `LO_DIFFERED`.
fn last_lo_differed() -> bool {
    LO_DIFFERED.with(|c| c.get())
}

/// The comparison `same_words` made held, and it kept memory that differs
/// from the new run's (`last_lo_differed`), or this run's memory already
/// did (`pdftex::garbage`): the old run's states the compile goes on from
/// carry the mark. Err when a page of the old run's it keeps, from `o` to
/// `upto` (its unset-word reads, `pdftex::unset_reads`), read a
/// destination's unset words: those may differ here.
fn carry_garbage(g: &mut Globals, o: &ExtRecord, upto: Option<u64>) -> Result<(), String> {
    let lo = last_lo_differed();
    if lo && upto.is_none_or(|u| u != o.unset_reads) {
        return Err(
            "the old run's later pages read a destination's unset words, and the memory differs"
                .into(),
        );
    }
    if lo || crate::pdftex::garbage() {
        crate::pdftex::set_garbage(true);
        g.taint_pending();
    }
    Ok(())
}

/// DESIGN.md §5.3's comparison of the live word space with the old run's at
/// checkpoint `old` of the pending branch: equal but for dead words, free
/// cells and PDF file positions, and -- with `relabel`, where the runs
/// allocated nodes elsewhere -- structurally equal (`crate::iso`). `Ok`:
/// the nodes the structural comparison walked (0 if it was not needed).
#[allow(clippy::too_many_arguments)]
fn same_words(
    g: &mut Globals,
    old: CheckpointId,
    last_byte_dead: bool,
    dest_dims_dead: bool,
    relabel: bool,
    debug: bool,
    stop: Box<dyn FnMut() -> bool + '_>,
    chars: &mut crate::marks::Changed,
    dorm: Option<&mut crate::dormant::Aside>,
    objs: Option<&mut Option<crate::objrows::Aside>>,
    hist: Option<&mut Option<(usize, u64)>>,
) -> Result<usize, String> {
    LO_DIFF.with(|c| c.set(false));
    LO_DIFFERED.with(|c| c.set(false));
    let r = same_words_inner(
        g,
        old,
        last_byte_dead,
        dest_dims_dead,
        relabel,
        debug,
        stop,
        chars,
        dorm,
        objs,
        hist,
    );
    if r.is_ok() {
        LO_DIFFERED.with(|c| c.set(LO_DIFF.with(|d| d.get())));
    }
    r
}

#[allow(clippy::too_many_arguments)]
fn same_words_inner(
    g: &mut Globals,
    old: CheckpointId,
    last_byte_dead: bool,
    dest_dims_dead: bool,
    relabel: bool,
    debug: bool,
    mut stop: Box<dyn FnMut() -> bool + '_>,
    chars: &mut crate::marks::Changed,
    mut dorm: Option<&mut crate::dormant::Aside>,
    objs: Option<&mut Option<crate::objrows::Aside>>,
    mut hist: Option<&mut Option<(usize, u64)>>,
) -> Result<usize, String> {
    let t = Instant::now();
    let Some(d) = g.diff_pending_until(old, &mut *stop)? else {
        return Err(PREEMPTED.into());
    };
    if debug {
        eprintln!(
            "[incr] diff: {} of {} chunks differ, {:.2} ms",
            d.differing.len(),
            d.compared,
            t.elapsed().as_secs_f64() * 1e3
        );
    }
    // The display list's side table: the chunks either run wrote since the
    // restore target. A live node's entry there must be the same in both
    // states (the jump keeps the old run's, and a later page ships the
    // node): the structural comparison compares them, rewinding only the
    // chunks of the live nodes (`crate::iso::SideOld`).
    let side_written = g.pending_side_written(old)?;
    let side_any = side_written.iter().any(|&w| w != 0);
    if d.differing.is_empty() && !side_any {
        return Ok(0);
    }
    if stop() {
        return Err(PREEMPTED.into());
    }
    let words = crate::statediff::words(g, &d);
    // AUX-SHIFT (`AUX_REQ`): the entries left out of the walk
    let exempt: Vec<i32> = match AUX_REQ.with(|c| {
        c.borrow()
            .as_ref()
            .map(|r| (r.old, r.held.clone(), r.marked.clone()))
    }) {
        Some((old_id, held, marked)) => {
            let (slots, patch) = aux_exempt(g, &d, &words, &marked, old_id, held.as_deref())?;
            if std::env::var_os("FLASHTEX_AUX_SHIFT_DEBUG").is_some() && !patch.defs.is_empty() {
                let recs = g.pending_lines();
                let v: Vec<String> = patch
                    .defs
                    .iter()
                    .take(8)
                    .map(|(n, _)| {
                        let k = n.key();
                        let seen = recs.iter().filter(|(_, r)| r.names.binary_search(&k).is_ok()).count();
                        let outs = recs
                            .iter()
                            .filter(|(_, r)| r.outs.as_chunks::<2>().0.iter().any(|w| w[0] == k))
                            .count();
                        let untracked = recs
                            .iter()
                            .filter(|(_, r)| !crate::auxread::tracks(&r.gens, &[k]))
                            .count();
                        format!(
                            "{n}: seen in {seen}, compared in {outs} of {} intervals, untracked {untracked}",
                            recs.len()
                        )
                    })
                    .collect();
                eprintln!("[incr] aux-shift journal: {}", v.join("; "));
            }
            if debug && !slots.is_empty() {
                eprintln!(
                    "[incr] aux-shift: {} entries differ ({})",
                    slots.len(),
                    patch
                        .defs
                        .iter()
                        .take(4)
                        .map(|(n, _)| n.to_string())
                        .collect::<Vec<_>>()
                        .join(" ")
                );
            }
            AUX_REQ.with(|c| {
                if let Some(r) = c.borrow_mut().as_mut() {
                    r.patch = patch;
                    r.compared = true;
                }
            });
            slots
        }
        None => vec![],
    };
    // OBJ-RENUMBER (`crate::objrows::check`): the old values of every
    // differing `obj_tab` word
    let obj_old: HashMap<usize, u64> = match objs {
        Some(_) => words
            .iter()
            .filter(|w| w.region == "obj_tab")
            .map(|w| (w.off, w.old))
            .collect(),
        None => HashMap::new(),
    };
    let hi = g.hi_mem_min.max(0) as usize;
    if words.iter().any(|w| {
        (w.region == "mem" && w.index < hi)
            || matches!(w.scalar, Some("rover" | "lo_mem_max" | "hi_mem_min"))
    }) {
        LO_DIFF.with(|c| c.set(true));
    }
    let layout = crate::statediff::scalar_layout(g);
    let g: &Globals = g;
    // `pdf_char_used` (the characters each font has shipped, a set that
    // only grows) is read at the end of the run, to subset the fonts
    // (pdftex.web's "Output fonts definition", the font writers), and by
    // the display list (`marks`). The right sets after the convergence jump
    // are the old run's plus the characters only the new run has used so
    // far, less those only the old run had used, up to their next use:
    // `chars` collects both, and the jump puts them into the old run's
    // checkpoints from the convergence point on and into the live state
    // (`Globals::carry_used_chars`), so that every later restore and test
    // sees the sets as they are for the document now. Whether the old run's
    // journal of used characters can tell is the caller's to check
    // (`marks::Changed::check`).
    chars.clear();
    // `history` (tex.web §76) only ever rises: `error` raises it to
    // `error_message_issued`, `begin_diagnostic` and the warnings (pdfTeX's,
    // e-TeX's) from `spotless` to `warning_issued`, and nothing else reads
    // it but the end of the run (the exit status, `final_cleanup`'s
    // "(see the transcript file ...)", pdfTeX's "no output PDF file" after a
    // fatal error). So the old run's future from here, with the new run's
    // value in it, is the new run's: its value at a later state is the
    // larger of the new run's here and what the old run raised it to since,
    // which the jump works out from the old run's counts: of errors
    // (`ExtRecord::errors`), and of the places that raise a spotless
    // `history` to `warning_issued` (`ExtRecord::warnings`, counted
    // whatever `history` is, so that a run whose `history` an error had
    // already raised still says where it would have warned). (The places
    // that test it, `if history=spotless then history:=warning_issued` and
    // `error`'s `if history<error_message_issued`, only raise it, which the
    // counts stand for; `confusion` tests it, but stops the run.)
    // One recoverable error in the middle of a book made every later
    // `history` differ from the old run's, and the run never converged
    // (#2821); nor did the one that took the error out again, and in a
    // document with no warning before the error (spotless), taking the
    // error out still ran to the end until the warnings were counted.
    if let Some(h) = hist.as_deref_mut() {
        *h = None;
    }
    let words: Vec<_> = words
        .into_iter()
        .filter(|w| {
            if w.region == "pdf_char_used" {
                let (more, fewer) = (w.new & !w.old, w.old & !w.new);
                if more != 0 {
                    chars.more.push((w.off, more));
                }
                if fewer != 0 {
                    chars.fewer.push((w.off, fewer));
                }
                false
            } else if w.scalar == Some("history")
                && history_of(w.new) <= HISTORY_ERROR
                && history_of(w.old) <= HISTORY_ERROR
            {
                match hist.as_deref_mut() {
                    Some(h) => {
                        *h = Some((w.off, w.new));
                        false
                    }
                    None => true,
                }
            } else {
                true
            }
        })
        .collect();
    let (pos, left): (Vec<_>, Vec<_>) = words
        .into_iter()
        .filter(|w| !dead_word(g, w))
        // line numbers moved by the edit (DESIGN.md §5.3 rule (c))
        .filter(|w| !crate::lineshift::shifted_word(g, w, &layout))
        .filter(|w| !(last_byte_dead && w.scalar == Some("pdf_last_byte")))
        .partition(|w| position_only(g, w));
    // (the side table's words in chunks it shares with another array: the
    // walk compares the live nodes' entries, below)
    let left: Vec<_> = left.into_iter().filter(|w| w.region != "dl_side").collect();
    // READ-TRACK (`crate::dormant`): the unread rest of a dormant line, set
    // aside for the caller
    let left: Vec<_> = match dorm.as_deref_mut() {
        Some(a) => {
            let (aside, rest): (Vec<_>, Vec<_>) = left
                .into_iter()
                .partition(|w| a.level.set_aside(g, &layout, w));
            a.words = aside;
            rest
        }
        None => left,
    };
    // OBJ-RENUMBER (`crate::objrows`): renumbered objects' rows and
    // `dest_names` entries, set aside for the caller (who checks that the
    // old run never touches them later), the object lists compared without
    // those rows
    let (left, skip_rows, renumber) = match objs {
        Some(out) if crate::objrows::enabled() => {
            let (aside, rest) = crate::objrows::split(g, left);
            if aside.is_empty() {
                (rest, vec![], Some(out))
            } else {
                let mut a = crate::objrows::check(g, &aside, &obj_old)?;
                crate::objrows::take_positions(g, &mut a, &pos);
                let rows = a.rows.clone();
                *out = Some(a);
                (rest, rows, Some(out))
            }
        }
        _ => (left, vec![], None),
    };
    let dormant = dorm.as_ref().map_or(-1, |a| a.level.j);
    // (past a dormant line no state is equal, so an `eqtb` entry whose type
    // or level differs -- the structural comparison compares both exactly --
    // ends the test before the walk: a keystroke that changes the peeked
    // token, `\l_peek_token` then holding another meaning)
    if dorm.as_ref().is_some_and(|a| !a.words.is_empty()) {
        if let Some(w) = left
            .iter()
            .find(|w| w.region == "eqtb" && (w.old ^ w.new) >> 32 != 0)
        {
            return Err(format!("a dormant line, and a meaning differs: {w}"));
        }
    }
    if side_any && !relabel {
        return Err("the display list's side table changed (no structural comparison)".into());
    }
    let (left, (free_o, free_n)) = drop_free_mem(g, &d, &layout, left);
    // Nothing to explain but the side table: when every chunk of it either
    // run wrote holds the same words in both states, every node's source
    // position is the old run's, which is all the structural comparison
    // would check (its walk of the live structures took 15 ms with nothing
    // to explain at a READ-REVALIDATE read point on Infinite Descent x2;
    // lane LATE-EDIT).
    if left.is_empty() && side_any && relabel && dormant < 0 {
        if stop() {
            return Err(PREEMPTED.into());
        }
        let cs: Vec<u32> = side_written
            .iter()
            .enumerate()
            .flat_map(|(i, &w)| {
                (0..64)
                    .filter(move |b| w >> b & 1 != 0)
                    .map(move |b| (i * 64 + b) as u32)
            })
            .collect();
        let mut never = || false;
        if let Some(old) = g.pending_old_chunks(old, &cs, &mut never)? {
            let live = g.arena.bytes();
            let same = cs.iter().all(|&c| {
                let at = (c as usize) << crate::arena::CHUNK_SHIFT;
                old.get(&c).is_some_and(|o| {
                    o.iter().enumerate().all(|(k, &w)| {
                        let p = at + k * 8;
                        live.get(p..p + 8)
                            .is_some_and(|b| u64::from_le_bytes(b.try_into().unwrap()) == w)
                    })
                })
            });
            if same {
                if debug {
                    eprintln!(
                        "[incr] the side table's {} written chunks are the same: no structural comparison",
                        cs.len()
                    );
                }
                return Ok(0);
            }
        }
    }
    if (!left.is_empty() || side_any) && relabel {
        // The strings rule (`crate::iso::Iso::strings`, #2835): the string
        // pools or the names differ (BOX-MEMO's verifier compares by words)
        let strs = !crate::iso::by_words()
            && left.iter().any(|w| {
                matches!(w.region, "str_pool" | "str_start" | "hash")
                    || matches!(w.scalar, Some("pool_ptr" | "str_ptr" | "hash_high"))
            });
        if strs {
            POOLS_DIFFER.with(|c| c.set(true));
        }
        let str_diff = strs.then(|| {
            let mut sd = crate::iso::StrDiff::default();
            for w in &left {
                match w.region {
                    "str_start" => sd.start.push(w.index),
                    "str_pool" => sd.pool.push(w.index),
                    "hash" => sd
                        .slots
                        .push(w.index as i32 + crate::generated::consts::hash_base),
                    _ => {}
                }
            }
            sd
        });
        // Nodes allocated in other places: compare the structures.
        if let Some(w) = left
            .iter()
            .find(|w| w.region != "mem" && !iso_covers(g, w, strs))
        {
            if left
                .iter()
                .filter(|w| w.region != "mem" && !iso_covers(g, w, strs))
                .all(|w| os_pending_word(g, w))
            {
                return Err(format!("{OS_PENDING}: {w}"));
            }
            if debug && w.region == "pdf_mem" {
                eprintln!("[incr] {}", pdf_mem_owner(g, w.index));
            }
            if debug {
                let out: Vec<_> = left
                    .iter()
                    .filter(|w| w.region != "mem" && !iso_covers(g, w, strs))
                    .cloned()
                    .collect();
                eprintln!("[incr] uncovered: {}", crate::statediff::summary(&out));
                for w in out.iter().take(16) {
                    eprintln!("[incr]     {w}");
                }
                if let Some(w) = out.iter().find(|w| w.region == "pdf_os_buf") {
                    let b = &g.pdf_os_buf;
                    let (lo, hi) = (w.index.saturating_sub(200), (w.index + 200).min(b.len()));
                    let s: Vec<u8> = b[lo..hi].iter().map(|&c| c as u8).collect();
                    eprintln!("[incr] pdf_os_buf now: {:?}", String::from_utf8_lossy(&s));
                }
            }
            return Err(format!(
                "{} differs outside what the structural comparison reads: {w}",
                left.len()
            ));
        }
        let bad_mem: Vec<usize> = left
            .iter()
            .filter(|w| w.region == "mem")
            .map(|w| w.index)
            .collect();
        if stop() {
            return Err(PREEMPTED.into());
        }
        let t = Instant::now();
        let mut fetch = |cs: &[u32]| {
            let mut never = || false;
            g.pending_old_chunks(old, cs, &mut never)
        };
        let mut walk = || {
            crate::iso::Iso::check(
                g,
                &d,
                &layout,
                free_o.as_deref(),
                free_n.as_deref(),
                &bad_mem,
                side_any.then_some(crate::iso::SideOld {
                    written: &side_written,
                    fetch: &mut fetch,
                }),
                g.hyph_list.len(),
                dest_dims_dead,
                str_diff.as_ref(),
                &mut *stop,
            )
        };
        // (a convergence test's: without the unchanged macro bodies first,
        // `iso::toks_first`)
        let mut check = || crate::iso::with_exempt(&exempt, || crate::iso::toks_first(&mut walk));
        let check = || {
            if dormant >= 0 {
                crate::iso::with_dormant(dormant, check)
            } else {
                check()
            }
        };
        let r = match renumber {
            Some(out) => {
                let (r, renamed) = crate::iso::with_renumber(&skip_rows, check);
                match r {
                    Ok(v) if !renamed.rows.is_empty() || !renamed.entries.is_empty() => {
                        let a = out.get_or_insert_with(Default::default);
                        crate::objrows::add_renamed(g, a, &renamed).map(|()| {
                            crate::objrows::take_positions(g, a, &pos);
                            v
                        })
                    }
                    r => r,
                }
            }
            None => check(),
        };
        if debug {
            eprintln!(
                "[incr] iso: {} words to explain, {:.2} ms",
                bad_mem.len(),
                t.elapsed().as_secs_f64() * 1e3
            );
        }
        if debug {
            if let Err(e) = &r {
                // (the control sequences holding a token list that differs)
                if let Some(b) = e
                    .split("(Tok, ")
                    .nth(1)
                    .and_then(|s| s.split(',').next())
                    .and_then(|s| s.trim().parse::<i32>().ok())
                {
                    let refs = crate::iso::who_points(g, &layout, &[b], 8);
                    eprintln!("[incr]   live refs to token list {b}: {}", refs.join(" "));
                }
            }
            if let Err(e) = &r {
                if let Some(p) = e
                    .strip_prefix("mem[")
                    .and_then(|s| s.split(']').next())
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    let lo = p.saturating_sub(4);
                    let ws: Vec<String> = (lo..p + 8)
                        .map(|q| format!("{q}:{:#018x}", g.mem[q].to_bits()))
                        .collect();
                    eprintln!("[incr]   live mem near {p}: {}", ws.join(" "));
                    let ts: Vec<i32> = (lo as i32..=p as i32).collect();
                    let refs = crate::iso::who_points(g, &layout, &ts, 30);
                    eprintln!("[incr]   live refs to {lo}..={p}: {}", refs.join(" "));
                }
            }
        }
        return r.map_err(|e| {
            if e == crate::iso::STOPPED {
                PREEMPTED.to_string()
            } else {
                format!("structures differ: {e}")
            }
        });
    }
    if left.is_empty() {
        return Ok(0);
    }
    let mut s = format!(
        "{} words differ in {} of {} chunks compared: {}",
        left.len(),
        d.differing.len(),
        d.compared,
        crate::statediff::summary(&left)
    );
    if debug {
        for w in left.iter().take(12) {
            s.push_str(&format!("\n    {w}"));
        }
    }
    Err(s)
}

/// BOX-MEMO's full verifier (`crate::boxmemo`, docs/design/engine-v2/
/// BOX-MEMO.md §7): the live state (a replay) against checkpoint `n` of the
/// pending branch (the same call run normally from the same state), by the
/// convergence test's own comparison -- every word, dead words and free
/// cells aside, nodes allocated elsewhere compared structurally.
pub(crate) fn same_state(g: &mut Globals, n: CheckpointId) -> Result<usize, String> {
    let debug = std::env::var_os("FLASHTEX_BOXMEMO_DEBUG").is_some();
    let mut chars = crate::marks::Changed::default();
    let words = |g: &mut Globals, chars: &mut crate::marks::Changed| {
        crate::iso::align_by_words(|| {
            same_words(
                g,
                n,
                false,
                false,
                true,
                debug,
                Box::new(|| false),
                chars,
                None,
                None,
                None,
            )
        })
    };
    // The restricted walk first (`iso::restricted`), the full one when it
    // fails and at every `FLASHTEX_BOXMEMO_FULL_EVERY`th call (default 32;
    // 1: always, as before). FLASHTEX_BOXMEMO_WALK_CHECK=1 runs the full
    // walk after every restricted one that held and aborts if it does not:
    // the check that the restricted walk is no weaker.
    let (every, check) = walk_config();
    let k = FULL_WALKS.with(|c| {
        let k = c.get();
        c.set(k + 1);
        k
    });
    let restricted = every != 1 && !k.is_multiple_of(every);
    let mut r = if restricted {
        crate::iso::restricted(|| words(g, &mut chars))
    } else {
        Err(String::new())
    };
    if r.is_ok() && check {
        let mut c2 = crate::marks::Changed::default();
        if let Err(e) = words(g, &mut c2) {
            eprintln!("FLASHTEX_BOXMEMO_WALK_CHECK: the restricted walk held, the full one: {e}");
            std::process::abort();
        }
    }
    crate::boxmemo::note_walk(r.is_ok());
    if let Err(e) = &r {
        if restricted && (debug || check) {
            eprintln!("boxmemo verify: the restricted walk did not hold ({e}): the full walk");
        }
        r = words(g, &mut chars);
    }
    if r.is_ok() && !chars.is_empty() {
        return Err("pdf_char_used differs".into());
    }
    r
}

thread_local! {
    /// `same_state`'s calls so far in this job (its periodic full walk).
    static FULL_WALKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// A new job in this thread (`crate::pdftex::reset_state`): the periodic
/// full walk counts from its first call again.
pub(crate) fn reset_full_walks() {
    FULL_WALKS.with(|c| c.set(0));
}

/// `same_state`'s FLASHTEX_BOXMEMO_FULL_EVERY (at least 1) and
/// FLASHTEX_BOXMEMO_WALK_CHECK.
fn walk_config() -> (u64, bool) {
    static C: std::sync::OnceLock<(u64, bool)> = std::sync::OnceLock::new();
    *C.get_or_init(|| {
        let every = std::env::var("FLASHTEX_BOXMEMO_FULL_EVERY")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(32u64)
            .max(1);
        let check = std::env::var_os("FLASHTEX_BOXMEMO_WALK_CHECK").is_some_and(|v| v == "1");
        (every, check)
    })
}

/// Arrays whose elements from a pointer on are dead between two commands,
/// with that pointer (tex.web: the unused parts of stacks and buffers,
/// which are always written before they are read again). The pointer
/// itself is compared like any scalar.
fn live_len(g: &Globals, region: &str) -> Option<usize> {
    let n = match region {
        // §38: the string pool up to `pool_ptr`
        "str_pool" => g.pool_ptr,
        // §31, §331: `first` is the first unused place of `buffer`
        "buffer" => g.first,
        // §38, §43: `str_start` up to the current string's start
        // (`make_string` sets the next entry before anything reads it)
        "str_start" => g.str_ptr + 1,
        // §268, §300, §213: the save, input and nest stacks up to their
        // pointers (the current input and list are the scalars `cur_input`
        // and `cur_list`)
        "save_stack" => g.save_ptr,
        "input_stack" => g.input_ptr,
        "nest" => g.nest_ptr,
        "param_stack" => g.param_ptr,
        // §388: the parameters of the macro being called, only during
        // `macro_call`; §316: `trick_buf`, only while an error context is
        // shown
        "pstack" | "trick_buf" => 0,
        // `line_break`'s arrays (§823, §833, §869), set in each call
        // before they are read (§827, §834, §837, §846, §855, §864)
        "active_width" | "cur_active_width" | "background" | "break_width" | "minimal_demerits"
        | "best_place" | "best_pl_line" | "disc_width" => 0,
        // §892, §897, §923, §934, §962: the word being hyphenated (and its
        // letters before lowercasing), filled by each `hyphenate`,
        // `\hyphenation` or `\patterns` before it reads them
        "hc" | "hu" => 0,
        // pdftex.web §923 (`hyphenate`: `for j:=0 to hn do hyf[j]:=0` before
        // the exceptions and patterns set and `reconstitute` reads it) and
        // §962 (`\patterns`: `hyf[0]`, `hyf[k]` set as each digit or letter
        // is scanned): the hyphen positions of the word being hyphenated
        "hyf" => 0,
        // §54, §64, §67, §102, §452, pdftex.web's `pdf_print_int` and
        // `pdf_print_octal`: the digits of a number being printed or
        // scanned, set in the same call before `print_the_digs` or
        // `round_decimals` reads them
        "dig" => 0,
        // changes/lineshift.ch: the files of the open semantic levels',
        // groups' and conditionals' lines, set as each begins
        "ls_nest_tag" => g.nest_ptr + 1,
        "ls_grp_tag" => g.cur_level + 1,
        "ls_cond_tag" => g.ls_cond_depth.min(g.ls_cond_tag.len() as i32 - 1) + 1,
        // ... and the file of every SyncTeX tag given so far
        "ls_tag_file" => g.synctex_tag_counter.min(g.ls_tag_file.len() as i32 - 1) + 1,
        // changes/lazyflush.ch: the free list's pending segments (none in
        // a state read through `spill_scalars`, which merges them first)
        "seg_stack" => g.seg_ptr,
        // pdftex.web: the PDF output buffer up to `pdf_ptr` (in object
        // stream mode it is saved in `pdf_op_ptr`), the object stream
        // buffer likewise
        "pdf_op_buf" => {
            if g.pdf_os_mode {
                g.pdf_op_ptr
            } else {
                g.pdf_ptr
            }
        }
        "pdf_os_buf" => {
            if g.pdf_os_mode {
                g.pdf_ptr
            } else if os_stream_done(g) {
                0
            } else {
                g.pdf_os_ptr
            }
        }
        // pdftex.web `pdf_os_prepare_obj` and `pdf_os_write_objstream`:
        // the object numbers and offsets of the object stream being filled
        // are its entries `0..=pdf_os_objidx` (each set as its object
        // begins, read only when the stream is written); none once it is
        // written (`os_stream_done`). The written stream's entries stay
        // behind, and differ after an edit that changed an object's length
        // in it (a link's `/Rect`): the test failed on them until the next
        // stream had as many objects.
        "pdf_os_objnum" | "pdf_os_objoff" => {
            if os_stream_done(g) {
                0
            } else {
                g.pdf_os_objidx + 1
            }
        }
        _ => return None,
    };
    Some(n.max(0) as usize)
}

/// A test's failure on the object stream being filled alone: its buffer,
/// its entries, its length (`pdf_ptr` while in object stream mode,
/// `pdf_os_ptr` out of it) differ (`os_pending_word`). The stream only grows
/// until `pdf_os_write_objstream` writes it, so no later test passes before
/// then; the run tests again at the first page after (`Obs::os_wait`). An
/// edit that moves a link on its line changes the link's `/Rect` in the
/// stream: on *Infinite Descent* x2's page 60 the run typeset 33 pages,
/// testing at 1, 2, 4, 8 and 16 pages on.
const OS_PENDING: &str = "the object stream being filled differs";

fn os_pending_word(g: &Globals, w: &crate::statediff::WordDiff) -> bool {
    matches!(w.region, "pdf_os_buf" | "pdf_os_objoff" | "pdf_os_objnum")
        || w.scalar == Some("pdf_os_ptr")
        || (w.scalar == Some("pdf_ptr") && g.pdf_os_mode)
}

/// No object stream is being filled: pdftex.web's `pdf_os_write_objstream`
/// wrote the last one (`pdf_os_cur_objnum := 0`, out of object stream
/// mode), and the next object stream object starts afresh
/// (`pdf_os_prepare_obj`: `pdf_os_objidx := 0`, `pdf_ptr := 0` right after
/// `pdf_os_switch` loaded `pdf_os_ptr`). Until then nothing reads the
/// stream's buffer, its entries or `pdf_os_ptr` (the end's
/// `pdf_os_switch(true)` and `pdf_os_write_objstream` return at once).
fn os_stream_done(g: &Globals) -> bool {
    g.pdf_os_cur_objnum == 0 && !g.pdf_os_mode
}

/// `warning_issued` and `error_message_issued` (tex.web §76).
const HISTORY_WARNING: i32 = crate::generated::consts::warning_issued;
const HISTORY_ERROR: i32 = crate::generated::consts::error_message_issued;

/// The value of `history` in its spilled word.
fn history_of(word: u64) -> i32 {
    word as u32 as i32
}

/// Whether a differing word is one nothing reads again: scratch and
/// bookkeeping listed below, or a word that lies wholly in the dead part of
/// its array (`live_len`), or differs only there: its elements below the
/// live length are equal.
fn dead_word(g: &Globals, w: &crate::statediff::WordDiff) -> bool {
    // L5's marks of the control sequences read so far: bookkeeping of the
    // read-set, rebuilt from it at a convergence (`readset::rebuild_seen`)
    if w.region == "rs_seen" {
        return true;
    }
    // READ-TRACK's watch (`crate::dormant`, `changes/checkpoint.ch`): set by
    // the host at each checkpoint and counted by `pop_input`, read only by
    // the host
    if matches!(w.scalar, Some("dorm_level" | "pop_watch" | "dorm_fired")) {
        return true;
    }
    // (The display list's side table, `dl_side`, is not dead: the jump
    // takes the old run's over, and a node still to be shipped keeps its
    // position from there. `same_words` hands its differing words to the
    // structural comparison, which requires a live node's to be equal.)
    // The intrinsics' recording scratch (`crate::intrinsics`: `intr_state`
    // elements `REC_SCRATCH`, 2..=28): the start of every
    // recording sets them all before anything reads them, and they are read
    // only while a recording is in progress -- none is when `S_REC_SLOT`
    // (element 1, compared like the rest) is 0. The recording's `tail`
    // stays behind in them and differs between runs that allocated
    // differently.
    // `intr_pre[p]`: what `eqtb[p]` held before the recording in progress
    // wrote it, read only for an entry that recording marked written (its
    // serial in `intr_seen`): dead while none is in progress.
    if w.region == "intr_pre" && g.intr_state[crate::intrinsics::REC_SLOT] == 0 {
        return true;
    }
    if w.region == "intr_state" && g.intr_state[crate::intrinsics::REC_SLOT] == 0 {
        let (r, rel) = g.arena.region_at(w.off);
        let elem = r.elem.max(1);
        for (lo, hi) in [
            crate::intrinsics::REC_SCRATCH,
            // (the stack shadows it lowered when it was fed, and its levels
            // then: set at every feed, read only at the recording's end)
            crate::intrinsics::REC_PEAK_SCRATCH,
        ] {
            if rel / elem >= lo && (rel + 7) / elem <= hi {
                return true;
            }
        }
    }
    // tex.web §79: `help_line[k]` is read only for `k < help_ptr` (`error`
    // prints them, counting `help_ptr` down to 0; `dg_error` reads them
    // there too), and each `help0`..`help6` sets `help_ptr` with the lines
    // it reads. With `help_ptr` 0 (compared) none is read before the next
    // help sets it: the last error's help stays behind there.
    if w.region == "help_line" && g.help_ptr == 0 {
        return true;
    }
    // (filled from level 0 by each search for a protruding character: see
    // `hlist_stack_level` below)
    if w.region == "hlist_stack" {
        return true;
    }
    match w.scalar {
        // pdftex.web: the length of the last stream, set by every
        // `pdf_end_stream` (or `write_zip`) before its one read there
        Some("pdf_stream_length") => return true,
        // The stacks' and the buffer's high-water marks (tex.web §31,
        // §216, §271, §321, §390, and \csname's §374): read only by the
        // statistics at the end of the log (§1334, "stack positions"),
        // which DESIGN.md §1.1 counts as accounting, not typesetting. No
        // overflow test depends on them: each compares the new pointer
        // itself with the size. An edit that lengthens the longest line
        // (a one-line paragraph) changes `max_buf_stack`, and the test
        // failed on it at every page to the end of the document.
        Some(
            "max_buf_stack" | "max_in_stack" | "max_nest_stack" | "max_param_stack"
            | "max_save_stack",
        ) => return true,
        // Their shadows (changes/stackpeak.ch, `crate::stackpeak`): read
        // only by the tests that raise them and the marks, and by a
        // recording, which lowers them first.
        Some(
            "pk_buf_stack" | "pk_in_stack" | "pk_nest_stack" | "pk_param_stack" | "pk_save_stack",
        ) => return true,
        // §970-§977, §1010: `vert_break` always sets it (its loop takes
        // at least the list's end as a champion) and the two callers read
        // it right after the call, in the same command (`\vsplit` and an
        // insertion split).
        Some("best_height_plus_depth") => return true,
        // pdftex.web §823, §1006 and §1058-§1064 (margin protrusion):
        // `find_protchar_left` and `_right` set `hlist_stack_level` to 0
        // before they push, and `char_pw` sets the last character of its
        // side before `new_margin_kern` or, after `total_pw` has called it
        // for both sides, `try_break` reads it, all within one paragraph.
        // The last paragraph's node addresses stay behind.
        Some("hlist_stack_level" | "last_leftmost_char" | "last_rightmost_char") => return true,
        // changes/boxmemo.ch: fresh numbers naming the state of the fonts'
        // parameters and of the hyphenation exceptions, read only by
        // BOX-MEMO's keys (src/boxmemo.rs), never by TeX; the arrays they
        // name are compared themselves. Two runs that both changed a font
        // after the restart point hold different numbers for equal arrays.
        Some("bm_font_version" | "bm_hyph_version") => return true,
        // pdftex.web l. 9384: `macro_call` sets it from the macro's
        // `eq_type` when it starts to scan parameters ("Scan the parameters
        // and make link(r) point to the macro body"), and it is read only
        // during that scan (l. 9410, 9461, 9523, and throughput.ch's
        // in-place copies of them), or written during one, by
        // `check_outer_validity` (l. 8479, `scanner_status=matching`) and the
        // runaway recovery (l. 9454). A scan is inside one command's
        // expansion, so at a checkpoint (a `big_switch`) none is in
        // progress and the next read follows the next scan's own set. Which
        // macro with parameters ran last (a `\long` one or not) differs
        // after an `.aux` read whose last such entry changed (the arXiv
        // paper's L5 patch: "long_state: 0x72 -> 0x73").
        Some("long_state") => return true,
        // tex.web §316-§318: `show_context` sets `base_ptr`, and its pseudo
        // printing `trick_count` (`begin_pseudoprint`) and `first_count`
        // (`set_trick_count`, which §318 makes sure ran), before it reads
        // them; `print_char` reads `trick_count` only while `selector` is
        // `pseudo`, which only `show_context` sets, for that printing.
        // `group_warning`, `if_warning`, `file_warning` and `do_endv`
        // (§1131) set `base_ptr` before they walk from it, and `error`'s `E` option reads the one its own
        // `show_context` set. Each is one command's scratch: an error
        // leaves the context it showed behind in them.
        Some("base_ptr" | "trick_count" | "first_count") => return true,
        // pdftex.web §693: outside text mode (`pdf_doing_text` false, which
        // is compared), `pdf_begin_string` calls `pdf_begin_text` before it
        // reads any of these, and `pdf_begin_text` sets them all (the first
        // three through `pdf_set_origin`); `adv_char_width` and
        // `pdf_set_font` run only after it. `pdf_delta_h` is not among them
        // (`pdf_begin_string` reads it first), nor `pdf_doing_string` (a
        // direct-mode literal reads it outside text mode).
        Some(
            "pdf_h" | "pdf_v" | "pdf_tj_start_h" | "pdf_f" | "pdf_last_f" | "pdf_last_fs"
            | "pdf_cur_Tm_a",
        ) => return !g.pdf_doing_text,
        // pdftex.web `pdf_os_switch`: where the object stream's `pdf_ptr`
        // waits while out of object stream mode, read only on the way in;
        // in the mode `pdf_ptr` is it (the way out sets it again), and once
        // the stream is written (`os_stream_done`) the next one starts at 0
        Some("pdf_os_ptr") => return g.pdf_os_mode || os_stream_done(g),
        // pdftex.web §620 (`@!g:pointer; {current glue specification}`):
        // set from the glue node being shipped before every read, in the
        // same node's case (`round_glue` in `hlist_out`, `pdf_hlist_out`
        // and `reverse`, then "Handle a glue node for mixed direction
        // typesetting"; "Move down without outputting leaders" in
        // `vlist_out`, `pdf_vlist_out` and `get_vpos`). No checkpoint is
        // taken inside a shipping (`\shipout` runs to its end within one
        // command), so the last page's last glue spec stays behind in it,
        // and a page whose nodes were allocated elsewhere leaves another
        // address there.
        Some("g") => return true,
        Some(_) => return false,
        None => {}
    }
    if pdf_mem_word_is(g, w, &[PdfMemField::DeadInWrittenForm]) {
        return true;
    }
    let Some(live) = live_len(g, w.region) else {
        return false;
    };
    let (r, rel) = g.arena.region_at(w.off);
    let elem = r.elem.max(1);
    let first = rel / elem;
    if first >= live {
        return true;
    }
    // Elements of 1, 2 or 4 bytes share the word: compare the live ones.
    if elem >= 8 {
        return false;
    }
    let per = 8 / elem;
    let mask_bits = (live - first).min(per) * elem * 8;
    let mask = if mask_bits >= 64 {
        u64::MAX
    } else {
        (1u64 << mask_bits) - 1
    };
    (w.old ^ w.new) & mask == 0
}

/// What the convergence test knows of an element of `pdf_mem`, pdfTeX's
/// per-object data (`obj_data_ptr`, pdftex.web's "PDF objects").
#[derive(PartialEq, Clone, Copy)]
enum PdfMemField {
    /// The box pointer of a form that has been written (`obj_xform_box`,
    /// `pdf_mem[obj_data_ptr + 3]`). It is read only when the form is
    /// shipped: by "Write out pending forms" for a form not yet written
    /// (`is_obj_written` false) and by `\immediate\pdfxform` right after
    /// `\pdfxform` set it. Shipping the form (`pdf_ship_out` with
    /// `shipping_page` false) flushes the box (`flush_node_list(p)`) but
    /// leaves the pointer, dangling where the run allocated the box (a pgf
    /// shading, which beamer's themes draw on every slide, is such a form).
    /// The attributes and resources (`+ 4`, `+ 5`) are not dead pointers:
    /// `delete_toks` sets them to null when it frees them (pdftex.web's
    /// "Write out Form stream header"), so they are compared like the width,
    /// height and depth, which stay live (`\pdfrefxform`, the whatsit
    /// display).
    DeadInWrittenForm,
    /// A field of a raw object, form, image or outline not yet written,
    /// which `crate::iso` (`Iso::object`) compares field by field, following
    /// the pointers among them (a form's box, an object's token lists).
    Walked,
    Other,
}

/// The class of `pdf_mem[idx]` in the live state. The test needs no more:
/// whether an object is written is compared (`obj_offset`: `position_only`
/// drops a difference only when both runs wrote the object), and so are
/// the object lists and each object's `obj_data_ptr` (unchanged words, or
/// `crate::iso`'s `objects`), so the two states agree on the class.
fn pdf_mem_field(g: &Globals, idx: usize) -> PdfMemField {
    use crate::generated::consts::{
        obj_type_obj, obj_type_outline, obj_type_xform, obj_type_ximage, pdfmem_obj_size,
        pdfmem_outline_size, pdfmem_xform_size, pdfmem_ximage_size,
    };
    for (t, size) in [
        (obj_type_xform, pdfmem_xform_size),
        (obj_type_obj, pdfmem_obj_size),
        (obj_type_ximage, pdfmem_ximage_size),
        (obj_type_outline, pdfmem_outline_size),
    ] {
        let mut k = g.head_tab[crate::ix::U((t - 1) as usize)];
        let mut steps = 0usize;
        while k > 0 && steps <= g.obj_ptr as usize {
            let e = &g.obj_tab.raw()[crate::ix::U(k as usize)];
            let b = e.int4 as usize;
            if e.int4 > 0 && (b..b + size as usize).contains(&idx) {
                let written = e.int2 > -1;
                return match (written, t == obj_type_xform && idx == b + 3) {
                    (false, _) => PdfMemField::Walked,
                    (true, true) => PdfMemField::DeadInWrittenForm,
                    (true, false) => PdfMemField::Other,
                };
            }
            k = e.int1;
            steps += 1;
        }
    }
    PdfMemField::Other
}

/// Whether each element of a differing `pdf_mem` word that differs is of
/// one of the `ok` classes.
fn pdf_mem_word_is(g: &Globals, w: &crate::statediff::WordDiff, ok: &[PdfMemField]) -> bool {
    let (r, rel) = g.arena.region_at(w.off);
    let elem = r.elem.max(1);
    if w.region != "pdf_mem" || elem != 4 {
        return false;
    }
    let first = rel / elem;
    (0..8 / elem).all(|i| {
        let differs = ((w.old ^ w.new) >> (i * elem * 8)) & 0xFFFF_FFFF != 0;
        !differs || ok.contains(&pdf_mem_field(g, first + i))
    })
}

/// `FLASHTEX_INCR_DEBUG`: the object whose `pdf_mem` block holds element
/// `idx` (or the next one, which shares the word), with its type and
/// whether it has been written.
fn pdf_mem_owner(g: &Globals, idx: usize) -> String {
    for t in 1..=crate::generated::consts::pdf_objtype_max {
        let mut k = g.head_tab[crate::ix::U((t - 1) as usize)];
        let mut steps = 0usize;
        while k > 0 && steps <= g.obj_ptr as usize {
            let e = &g.obj_tab.raw()[crate::ix::U(k as usize)];
            let b = e.int4 as usize;
            if e.int4 > 0 && b <= idx + 1 && idx < b + 8 {
                return format!(
                    "pdf_mem[{idx}]: object {k} of type {t}, field {} of the block at {b}, {}",
                    idx as i64 - b as i64,
                    if e.int2 > -1 {
                        "written"
                    } else {
                        "not written"
                    }
                );
            }
            k = e.int1;
            steps += 1;
        }
    }
    format!("pdf_mem[{idx}]: no object's block")
}

/// `path` without the `./` kpathsea puts before a file of the working
/// directory.
fn undotted(path: &str) -> &str {
    path.strip_prefix("./").unwrap_or(path)
}

/// Whether `path`, under any name `j` has for it (`x`, `./x`), is an
/// external command's scratch file, made and removed within the run
/// (`ReadLog::scratch`: minted's `.config.minted`): it is not changed, nor
/// is the lookup that found it.
fn is_scratch(j: &ReadLog, path: &str) -> bool {
    let name = undotted(path);
    j.shell_before.is_some()
        && j.files
            .iter()
            .map(|f| f.path.as_str())
            .chain(j.lookups.iter().filter_map(|l| l.found.as_deref()))
            .any(|p| undotted(p) == name && j.scratch(p))
}

/// The last bytes of a few paths, to pass over most of a book's thousands of
/// reads (fonts, chapters) without hashing them: `undotted` and
/// `system::out_key` change only what is before a path's last byte.
struct LastBytes([bool; 256]);

impl LastBytes {
    fn of<'a>(paths: impl Iterator<Item = &'a String>) -> LastBytes {
        let mut t = [false; 256];
        for b in paths.filter_map(|p| p.as_bytes().last()) {
            t[*b as usize] = true;
        }
        LastBytes(t)
    }

    fn may_have(&self, path: &str) -> bool {
        path.as_bytes().last().is_none_or(|b| self.0[*b as usize])
    }
}

/// The files a run read and has opened for output since (the `.aux` it
/// reads at `\begin{document}` and rewrites): an unfinished run's version
/// of them is its own partial output.
fn own_outputs(j: &ReadLog) -> Vec<String> {
    let outs: std::collections::HashSet<&str> = j.outputs.iter().map(|p| undotted(p)).collect();
    let ends = LastBytes::of(j.outputs.iter());
    let mut v: Vec<String> = j
        .files
        .iter()
        .filter(|f| !f.written_before && ends.may_have(&f.path) && outs.contains(undotted(&f.path)))
        .map(|f| f.path.clone())
        .collect();
    v.sort();
    v.dedup();
    v
}

/// A file's bytes, `None` where there are none to put back.
type KeptBytes = Option<std::sync::Arc<Vec<u8>>>;

/// What a compile's first pass found of the files its passes rewrite
/// (`Session::compile_base`): the files it read before writing them, as
/// it read them, and those it wrote without reading them first, which it
/// found missing. A later pass reads what an earlier one wrote; when it is
/// stopped and kept, or the pass before it comes back (`settle_paused`,
/// `abandon_paused`), the next compile still starts from the directory as
/// the last complete compile left it, which is what the first pass read.
struct CompileBase {
    /// Name, hash, and the bytes (`ReadLog::keep_content`).
    read: Vec<(String, [u64; 2], KeptBytes)>,
    created: Vec<String>,
    /// The files another program wrote since, taken up as they are
    /// (`take_up`), by `out_key`, with their signature then: not read again
    /// while it holds.
    taken_up: Vec<(String, Option<StatSig>)>,
}

impl CompileBase {
    fn of(j: &ReadLog) -> CompileBase {
        let own = own_outputs(j);
        let read = own
            .iter()
            .filter_map(|p| {
                let f = j.files.iter().find(|f| f.path == *p)?;
                Some((p.clone(), f.hash, f.content.clone()))
            })
            .collect();
        let read_keys: Vec<String> = own.iter().map(|p| system::out_key(p)).collect();
        let created = created_outputs(j)
            .into_iter()
            .filter(|k| !read_keys.contains(k))
            .collect();
        CompileBase {
            read,
            created,
            taken_up: vec![],
        }
    }

    /// Output file `k` (an `out_key`), which another program has written
    /// since the engine last did (`system::written_by_other`): the directory
    /// a run from scratch starts from has it as it is now, so that is what
    /// the last complete compile's view of it becomes (read once, while its
    /// signature holds).
    fn take_up(&mut self, k: &str) {
        let held = |p: &str| system::out_key(p) == k;
        if !self.read.iter().any(|(p, ..)| held(p)) && !self.created.iter().any(|p| held(p)) {
            return;
        }
        let sig = StatSig::of(k);
        if self
            .taken_up
            .iter()
            .any(|(p, s)| p == k && s.zip(sig).is_some_and(|(a, b)| a.same_fields(&b)))
        {
            return;
        }
        let Ok(bytes) = std::fs::read(crate::os::name_path(k)) else {
            return;
        };
        let bytes = Some(std::sync::Arc::new(bytes));
        let mut found = false;
        for (p, hash, c) in self.read.iter_mut().filter(|(p, ..)| held(p)) {
            system::file_trace(|| format!("compile base {p}: taken up as it is"));
            (*hash, *c, found) = ([0, 0], bytes.clone(), true);
        }
        if !found {
            self.created.retain(|p| !held(p));
            self.read.push((k.to_string(), [0, 0], bytes));
        }
        self.taken_up.retain(|(p, _)| p != k);
        self.taken_up.push((k.to_string(), sig));
    }

    /// The files the stopped run `j` read before writing them that the
    /// compile's first pass wrote: what `j` read is that pass's output,
    /// whether or not `j` had opened them for output yet (`own_outputs`).
    fn rewritten(&self, j: &ReadLog) -> Vec<String> {
        let ours = |p: &str| {
            let k = system::out_key(p);
            self.created.contains(&k) || self.read.iter().any(|(q, ..)| system::out_key(q) == k)
        };
        let mut v: Vec<String> = vec![];
        for f in j.files.iter().filter(|f| !f.written_before) {
            if !v.contains(&f.path) && ours(&f.path) {
                v.push(f.path.clone());
            }
        }
        v
    }

    /// The files of `fixed` (taken as the kept run `j` read them) that the
    /// first pass found otherwise: each with the first pass's content, or
    /// `None` where it found none. A file the first pass neither read nor
    /// wrote is taken as the kept run read it.
    fn differs(&self, j: &ReadLog, fixed: &[String]) -> Vec<(String, KeptBytes)> {
        let mut v = vec![];
        for p in fixed {
            let Some(f) = j.files.iter().find(|f| f.path == *p) else {
                continue;
            };
            match self.read.iter().find(|(q, ..)| q == p) {
                Some((_, hash, content)) => {
                    let same = match (content, &f.content) {
                        (Some(a), Some(b)) => {
                            std::sync::Arc::ptr_eq(a, b) || a.as_slice() == b.as_slice()
                        }
                        _ => *hash == f.hash && *hash != [0, 0],
                    };
                    // (without its bytes, outside the working directory
                    // (`ReadLog::keep_content`), it cannot be put back: as
                    // before, the kept run's read stands)
                    if let (false, Some(c)) = (same, content) {
                        v.push((p.clone(), Some(c.clone())));
                    }
                }
                None if self.created.contains(&system::out_key(p)) => v.push((p.clone(), None)),
                None => {}
            }
        }
        v
    }

    /// Every file the first pass read before writing it, with what it read
    /// (`base_force` for the pass that reads the files as the last complete
    /// compile left them: the one before it rewrote them all).
    fn all(&self) -> Vec<(String, KeptBytes)> {
        self.read
            .iter()
            .filter_map(|(p, _, c)| Some((p.clone(), Some(c.clone()?))))
            .collect()
    }
}

/// `v` with the files of `carry` (`Obs::fixed_carry`), sorted, once each.
fn with_carry(mut v: Vec<String>, carry: &[String]) -> Vec<String> {
    v.extend(carry.iter().cloned());
    v.sort();
    v.dedup();
    v
}

/// The files a run wrote (opened for output), as `system::out_key`s
/// (`Session::fixed_created`).
fn created_outputs(j: &ReadLog) -> Vec<String> {
    let mut v: Vec<String> = j.outputs.iter().map(|p| system::out_key(p)).collect();
    v.sort();
    v.dedup();
    v
}

/// The files of the old run's journal `old` that a stopped run (its reads
/// so far, `live`) has opened for output: what it holds on disk is the
/// stopped run's own partial output, whether or not the run has read it.
fn being_written(live: &ReadLog, old: &ReadLog) -> Vec<String> {
    let outs: std::collections::HashSet<&str> = live.outputs.iter().map(|p| undotted(p)).collect();
    let mut v: Vec<String> = old
        .files
        .iter()
        .filter(|f| outs.contains(undotted(&f.path)))
        .map(|f| f.path.clone())
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Lane BEAMER: `f`, a later read by the old run of a file the runs
/// write, opened it after the old run opened it for output again, after the
/// convergence point `o` (where it was open neither for input nor for
/// output): what `f` read, the old run wrote from its state at `o`, equal to
/// the new run's, and from input the test checks unchanged; and the jump
/// puts the old run's bytes of such a file back whole (`redo_to`). Beamer's
/// `.vrb`, which each fragile frame writes and then `\input`s: counted a
/// read of a file the runs write (DESIGN.md §5.3's barrier), it kept every
/// convergence's old pages only up to the next fragile frame, and an edit
/// before a deck's fragile frames re-typeset all of them.
fn reopened_after(g: &Globals, o: &ExtRecord, f: &system::FileRead) -> bool {
    if f.closed_at.is_some() {
        return false;
    }
    let k = system::out_key(&f.path);
    let open = o.files.iter().any(|s| match &s.stream {
        Stream::In { path, .. } | Stream::Out { path, .. } => system::out_key(path) == k,
        _ => false,
    });
    !open && g.old_reopened(&k, o.opens, f.opens)
}

/// Whether output file `p`, which the old run reads after its checkpoint
/// record `o`, holds the same bytes in the new run at `new` as in the old
/// run at `o`: both have it open, at its end, with the same length, and the
/// new run's bytes since the restore (on disk: a checkpoint flushes every
/// output stream first) are the old run's there (`pending_old_bytes`;
/// before the restore target's length both runs' bytes are the same, the
/// restore having cut the file to it). Then the convergence jump, which
/// puts the old run's later bytes after the new run's, leaves the file the
/// old run read. `false` when anything is unknown.
fn written_same(g: &Globals, o: &ExtRecord, new: &ExtRecord, p: &str) -> bool {
    let k = system::out_key(p);
    let out = |r: &ExtRecord| {
        let mut v = r.files.iter().filter_map(|f| match &f.stream {
            Stream::Out { path, len, at } if system::out_key(path) == k => {
                Some((path.clone(), *len, *at))
            }
            _ => None,
        });
        // (one stream on it, at its end)
        match (v.next(), v.next()) {
            (Some(s), None) if s.1 == s.2 => Some(s),
            _ => None,
        }
    };
    let (Some((path, lo, _)), Some((_, ln, _))) = (out(o), out(new)) else {
        return false;
    };
    let Some(base) = g.pending_old_base(&path) else {
        return false;
    };
    if lo != ln || base > lo {
        return false;
    }
    let (Ok(now), Some(old)) = (
        system::read_logical(&path),
        g.pending_old_bytes(&path, base, lo),
    ) else {
        return false;
    };
    now.get(base as usize..ln as usize) == Some(old.as_slice())
}

/// Whether the old run's later read `f` of a file the runs write (test
/// (b'), `Obs::test`) reads what the run that converges here would: the
/// file is open in neither run at the convergence point (no stream on it
/// in the old run's record `o` or the new one's), and it holds now what
/// the old run found there when its read opened it (`FileRead::seen`).
/// The two runs go on alike from here, so whatever the old run writes to
/// it before that read, the new run would write too (a closed file is
/// written again only from its start, `\openout`), and what it does not
/// write is on disk now. A close (`FileRead::closed_at`) reads nothing
/// more, once the read it ends is one of `before` (the old run's reads
/// from the convergence point up to `f`), which this test checked:
/// the file was not open here. `now` caches each file's hash now.
fn reread_same(
    o: &ExtRecord,
    new: &ExtRecord,
    before: &[std::sync::Arc<system::FileRead>],
    f: &system::FileRead,
    now: &mut HashMap<String, Option<[u64; 2]>>,
) -> bool {
    let k = system::out_key(&f.path);
    let open = |r: &ExtRecord| {
        r.files.iter().any(|s| match &s.stream {
            Stream::In { path, .. } | Stream::Out { path, .. } => system::out_key(path) == k,
            _ => false,
        })
    };
    !open(o) && !open(new) && reread_same_closed(before, f, now)
}

/// [`reread_same`], where the file is known to be open in neither run at
/// the convergence point (the XeTeX engine's test too: `flashtex_xetex::conv`).
pub fn reread_same_closed(
    before: &[std::sync::Arc<system::FileRead>],
    f: &system::FileRead,
    now: &mut HashMap<String, Option<[u64; 2]>>,
) -> bool {
    let k = system::out_key(&f.path);
    if f.closed_at.is_some() {
        return before
            .iter()
            .any(|r| r.closed_at.is_none() && system::out_key(&r.path) == k);
    }
    // (read before the old run opened it for output -- LaTeX's
    // `filecontents[overwrite]` looks for the file it is about to write --
    // it held what the run before had left: the journal's own hash, never
    // that of a file with an edit, which has none)
    let first =
        || Some(f.hash).filter(|h| *h != [0, 0] && f.content.is_some() && f.stamp.is_none());
    let Some(seen) = f.seen.or_else(first) else {
        return false;
    };
    *now.entry(k)
        .or_insert_with(|| system::content_hash(&f.path))
        == Some(seen)
}

/// Write each baseline's content back (`Session::baseline`), as the
/// engine's own output.
fn put_back<'a>(bs: impl Iterator<Item = &'a Baseline>) -> Result<(), String> {
    for b in bs {
        // (not over another program's file: `Session::take_up_outside_writes`
        // dropped those it found before the pass)
        if let Some(why) = system::written_by_other(&b.path) {
            system::file_trace(|| format!("not put back: {why}"));
            continue;
        }
        let Some(bytes) = &b.bytes else {
            system::file_trace(|| format!("put back {}: removed", b.path));
            system::remove_whole(&b.path)?;
            continue;
        };
        system::file_trace(|| format!("put back {} ({} bytes)", b.path, bytes.len()));
        system::write_whole(&b.path, bytes)?;
    }
    Ok(())
}

/// An observer that stops the run at the first checkpoint of a kind.
struct StopAt(Point);

impl Observer for StopAt {
    fn on_checkpoint(&mut self, _g: &mut Globals, _id: CheckpointId, why: Point) -> Action {
        if why == self.0 {
            Action::Stop
        } else {
            Action::Continue
        }
    }
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any> {
        self
    }
}

/// `empty_flag` (tex.web §124): the `link` of a free variable-size node.
const EMPTY_FLAG: u32 = 268_435_455;

/// The cells of `mem` that are free in a state (tex.web §115-§125): the
/// one-word nodes of the `avail` stack, the blocks of the variable-size
/// free ring from `rover`, and the unused middle and top of the array.
/// `word(p)` reads `mem[p]`. `None` if a list is malformed (then nothing
/// is taken to be free).
fn free_cells(
    word: &dyn Fn(usize) -> u64,
    avail: i32,
    rover: i32,
    lo_mem_max: i32,
    hi_mem_min: i32,
    mem_end: i32,
) -> Option<Vec<u64>> {
    let n = crate::generated::consts::mem_max as usize + 1;
    let mut bits = vec![0u64; n.div_ceil(64)];
    let set = |p: usize, bits: &mut Vec<u64>| bits[p >> 6] |= 1 << (p & 63);
    let rh = |w: u64| (w & 0xFFFF_FFFF) as u32 as i32;
    let lh = |w: u64| (w >> 32) as u32 as i32;
    let in_range = |p: i32| p > 0 && (p as usize) < n;
    // the avail stack (§120): one-word nodes in [hi_mem_min, mem_end]
    let mut p = avail;
    let mut steps = 0usize;
    while p != 0 {
        if !in_range(p) || p < hi_mem_min || p > mem_end || steps > n {
            return None;
        }
        set(p as usize, &mut bits);
        p = rh(word(p as usize));
        steps += 1;
    }
    // the variable-size ring (§124): link(p)=empty_flag, node_size(p)=info(p),
    // rlink(p)=link(p+1)
    if rover != 0 {
        let mut p = rover;
        let mut steps = 0usize;
        loop {
            if !in_range(p) || p >= lo_mem_max || steps > n {
                return None;
            }
            let w = word(p as usize);
            if rh(w) as u32 != EMPTY_FLAG {
                return None;
            }
            let size = lh(w);
            if size <= 0 || p + size > lo_mem_max {
                return None;
            }
            set_range(&mut bits, p as usize, (p + size) as usize);
            p = rh(word(p as usize + 1));
            steps += 1;
            if p == rover {
                break;
            }
        }
    }
    // unused: between the two areas, and above mem_end
    set_range(
        &mut bits,
        (lo_mem_max + 1).max(0) as usize,
        hi_mem_min.clamp(0, n as i32) as usize,
    );
    set_range(&mut bits, (mem_end + 1).max(0) as usize, n);
    Some(bits)
}

/// Set bits `lo..hi`.
fn set_range(bits: &mut [u64], lo: usize, hi: usize) {
    let mut i = lo;
    while i < hi {
        if i & 63 == 0 && i + 64 <= hi {
            bits[i >> 6] = u64::MAX;
            i += 64;
        } else {
            bits[i >> 6] |= 1 << (i & 63);
            i += 1;
        }
    }
}

/// The free `mem` cells of the two states `drop_free_mem` compared, as bit
/// sets (`None`: not worked out, or a free list that cannot be read).
type FreeSets = (Option<Vec<u64>>, Option<Vec<u64>>);

/// PREAMBLE-PATCH (`PrePatch`): whether the live state equals the old
/// run's checkpoint (`d`, their chunk diff) but for the meanings of some
/// control sequences, and the patch that puts the live meanings into the
/// old state (`before`: the meanings earlier patches put into it). Every
/// differing word must be
/// - dead (`dead_word`), or the allocator's bookkeeping of one-word cells
///   (`avail`, `dyn_used`, `hi_mem_min`, `mem_end`);
/// - a control sequence's `eqtb` word, the same name in both states;
/// - or a cell of `mem` that in each state is free (`free_cells`) or in the
///   token list of such a control sequence or of one in `read` (those the
///   new run read since the restart point: a list allocated at the same
///   place in both runs keeps its `eqtb` word), which no other reference
///   holds (its reference count is zero in both states);
/// - `def_ref`, pointing at the head of such a list in each state (the
///   list `scan_toks` made last).
///
/// Then the old state with those meanings put in (`readset::apply_patch`,
/// which builds each list in cells of its own) is the live one up to where
/// the lists lie, as after an L5 patch (`readset`'s module comment). No
/// structural walk is needed: nothing else differs. `Err`: what else does,
/// or what `then` says of the patch, which it is given before the free
/// cells are worked out (the costliest part).
fn meanings_delta(
    g: &mut Globals,
    d: &crate::arena::ChunkDiff,
    before: &crate::readset::Patch,
    read: &[i32],
    then: &mut dyn FnMut(&Globals, &crate::readset::Patch) -> Result<(), String>,
) -> Result<crate::readset::Patch, String> {
    let words = crate::statediff::words(g, d);
    if words.len() > PRE_PATCH_MAX_WORDS {
        return Err(format!(
            "{} words differ, more than {PRE_PATCH_MAX_WORDS}",
            words.len()
        ));
    }
    let g: &Globals = g;
    let mut slots: Vec<i32> = vec![];
    let mut cells: Vec<usize> = vec![];
    let mut def_ref = false;
    for w in &words {
        if w.region == "rs_seen" || dead_word(g, w) {
            continue;
        }
        match (w.region, w.scalar) {
            (_, Some("avail" | "dyn_used" | "hi_mem_min" | "mem_end")) => {}
            (_, Some("def_ref")) => def_ref = true,
            ("eqtb", None) if crate::readset::is_cs_slot(w.index as i32 + 1) => {
                slots.push(w.index as i32 + 1)
            }
            ("mem", None) => cells.push(w.index),
            _ => return Err(format!("{w}")),
        }
    }
    let old = crate::readset::View::old(g, d)?;
    let new = crate::readset::View::live(g)?;
    let mut names: Vec<crate::readset::Name> = vec![];
    for &p in &slots {
        let (a, b) = (old.name(p), new.name(p));
        if a != b {
            return Err(format!("eqtb slot {p} names {b:?}, the old run's {a:?}"));
        }
        if let Some(n) = a {
            if !names.contains(&n) {
                names.push(n);
            }
        }
    }
    // (and those read since the restart point whose list holds a differing
    // cell in either state, the same name in both: a list allocated at the
    // same place in both runs keeps its `eqtb` word)
    let differs: std::collections::HashSet<usize> = cells.iter().copied().collect();
    let mem_n = crate::generated::consts::mem_max as usize + 1;
    let holds = |v: &crate::readset::View, p: i32| -> bool {
        let w = v.eqtb(p);
        if !(CALL..=LONG_OUTER_CALL).contains(&((w >> 48) as i32)) {
            return false;
        }
        let (mut q, mut n) = (w as u32 as i32, 0);
        while q > 0 && (q as usize) < mem_n && n <= mem_n {
            if differs.contains(&(q as usize)) {
                return true;
            }
            q = v.mem(q).1;
            n += 1;
        }
        false
    };
    let mut more: Vec<crate::readset::Name> = vec![];
    if !differs.is_empty() {
        let mut seen = std::collections::HashSet::new();
        for &p in read {
            if p <= 0
                || !crate::readset::is_cs_slot(p)
                || slots.contains(&p)
                || !seen.insert(p)
                || !(holds(&old, p) || holds(&new, p))
            {
                continue;
            }
            if let (Some(a), Some(b)) = (old.name(p), new.name(p)) {
                if a == b && !names.contains(&a) && !more.contains(&a) {
                    more.push(a);
                }
            }
        }
    }
    // The cells of their lists in each state, held by them alone.
    const CALL: i32 = 114;
    const LONG_OUTER_CALL: i32 = 117;
    let list = |v: &crate::readset::View, n: &crate::readset::Name| -> Result<Vec<usize>, String> {
        let Some(p) = v.lookup(n) else {
            return Ok(vec![]);
        };
        let w = v.eqtb(p);
        if !(CALL..=LONG_OUTER_CALL).contains(&((w >> 48) as i32)) {
            return Ok(vec![]);
        }
        let head = w as u32 as i32;
        if head <= 0 || head as usize >= mem_n || v.mem(head).0 != 0 {
            return Err(format!("{n}: its list is shared"));
        }
        let mut out = vec![];
        let mut q = head;
        while q != 0 {
            if q < 0 || q as usize >= mem_n || out.len() > mem_n {
                return Err(format!("{n}: a broken list"));
            }
            out.push(q as usize);
            q = v.mem(q).1;
        }
        Ok(out)
    };
    let mut k_old = std::collections::HashSet::new();
    let mut k_new = std::collections::HashSet::new();
    for n in &names {
        k_old.extend(list(&old, n)?);
        k_new.extend(list(&new, n)?);
    }
    for n in more {
        // (a list that cannot be walked, or shared, is no explanation)
        let (Ok(a), Ok(b)) = (list(&old, &n), list(&new, &n)) else {
            continue;
        };
        k_old.extend(a);
        k_new.extend(b);
        names.push(n);
    }
    if k_old.len() + k_new.len() > 2 * PRE_PATCH_MAX_WORDS {
        return Err(format!(
            "the changed lists hold {} cells, more than {}",
            k_old.len() + k_new.len(),
            2 * PRE_PATCH_MAX_WORDS
        ));
    }
    if def_ref {
        let heads = |v: &crate::readset::View| -> Vec<i32> {
            names
                .iter()
                .filter_map(|n| v.lookup(n))
                .map(|p| v.eqtb(p) as u32 as i32)
                .collect()
        };
        let (a, b) = (old.scalar_i32("def_ref"), new.scalar_i32("def_ref"));
        if !a.is_some_and(|a| heads(&old).contains(&a))
            || !b.is_some_and(|b| heads(&new).contains(&b))
        {
            return Err("def_ref differs".into());
        }
    }
    // The patch: the names whose meaning differs (with `before`), as the
    // live state has them.
    let listed = names.len();
    for (n, _) in &before.defs {
        if !names.contains(n) {
            names.push(n.clone());
        }
    }
    let mut patch = crate::readset::Patch::default();
    for n in &names {
        let mo = match before.defs.iter().find(|(m, _)| m == n) {
            Some((_, m)) => m.clone(),
            None => match old.lookup(n) {
                Some(p) => old.meaning(p)?,
                None => crate::readset::Meaning::Undefined,
            },
        };
        let mn = match new.lookup(n) {
            Some(p) => new.meaning(p)?,
            None => crate::readset::Meaning::Undefined,
        };
        if mo != mn {
            patch.defs.push((n.clone(), mn));
        }
    }
    then(g, &patch)?;
    if !cells.is_empty() {
        let mem_off = g
            .arena
            .regions
            .iter()
            .find(|r| r.name == "mem")
            .ok_or("no mem")?
            .off;
        let s = |name: &str| old.scalar_i32(name).ok_or_else(|| format!("no {name}"));
        let ow = d.old_words(&g.arena);
        let old_word = |p: usize| ow.word(mem_off + p * 8);
        let new_word = |p: usize| g.mem[p].to_bits();
        let fo = free_cells(
            &old_word,
            s("avail")?,
            s("rover")?,
            s("lo_mem_max")?,
            s("hi_mem_min")?,
            s("mem_end")?,
        )
        .ok_or("the old run's free cells")?;
        let fnw = free_cells(
            &new_word,
            g.avail,
            g.rover,
            g.lo_mem_max,
            g.hi_mem_min,
            g.mem_end,
        )
        .ok_or("the free cells")?;
        let free = |f: &[u64], p: usize| f[p >> 6] >> (p & 63) & 1 == 1;
        for &c in &cells {
            if !(k_old.contains(&c) || free(&fo, c)) || !(k_new.contains(&c) || free(&fnw, c)) {
                return Err(format!(
                    "mem[{c}] differs outside the lists of {listed} names"
                ));
            }
        }
    }
    Ok(patch)
}

/// Drop from `left` the differing `mem` words whose cell is free in both
/// states, and the free lists' heads `avail` and `rover`: which free cell
/// comes next only decides where later nodes go, never what they hold,
/// and the jump keeps the old run's own lists. Every other word, and so
/// every word a live structure can reach, has been compared. When a free
/// list cannot be read, nothing is dropped.
fn drop_free_mem(
    g: &Globals,
    d: &crate::arena::ChunkDiff,
    layout: &[crate::statediff::ScalarSlot],
    left: Vec<crate::statediff::WordDiff>,
) -> (Vec<crate::statediff::WordDiff>, FreeSets) {
    if !left
        .iter()
        .any(|w| w.region == "mem" || matches!(w.scalar, Some("avail" | "rover")))
    {
        return (left, (None, None));
    }
    let mem_off = match g.arena.regions.iter().find(|r| r.name == "mem") {
        Some(r) => r.off,
        None => return (left, (None, None)),
    };
    let scalar = |name: &str| -> Option<i32> {
        let s = layout.iter().find(|s| s.name == name)?;
        let w = d.old_word(&g.arena, s.off & !7);
        Some(((w >> ((s.off & 7) * 8)) & 0xFFFF_FFFF) as u32 as i32)
    };
    let (Some(av), Some(ro), Some(lo), Some(hi), Some(me)) = (
        scalar("avail"),
        scalar("rover"),
        scalar("lo_mem_max"),
        scalar("hi_mem_min"),
        scalar("mem_end"),
    ) else {
        return (left, (None, None));
    };
    let ow = d.old_words(&g.arena);
    let old_word = |p: usize| ow.word(mem_off + p * 8);
    let new_word = |p: usize| g.mem[p].to_bits();
    let Some(fo) = free_cells(&old_word, av, ro, lo, hi, me) else {
        return (left, (None, None));
    };
    let Some(fnw) = free_cells(
        &new_word,
        g.avail,
        g.rover,
        g.lo_mem_max,
        g.hi_mem_min,
        g.mem_end,
    ) else {
        return (left, (Some(fo), None));
    };
    let free_both = |p: usize| (fo[p >> 6] & fnw[p >> 6]) >> (p & 63) & 1 == 1;
    let left = left
        .into_iter()
        .filter(|w| {
            if matches!(w.scalar, Some("avail" | "rover")) {
                return false;
            }
            !(w.region == "mem" && free_both(w.index))
        })
        .collect();
    (left, (Some(fo), Some(fnw)))
}

/// What the structural comparison (`crate::iso`) answers for: the arrays it
/// reads whole (their live parts; the rest is dead or relaxed before), and
/// the scalars it reads, holds dead between commands, or that only say
/// where the allocator will put the next node.
fn iso_covers(g: &Globals, w: &crate::statediff::WordDiff, strs: bool) -> bool {
    // the strings rule (`crate::iso::Iso::strings`, #2835): the walk
    // compares the strings by their texts and the names position by
    // position; the pool's and the hash's fill levels and the count of
    // names only say where the next string or name goes (and the count is
    // end-of-run accounting)
    if strs
        && (matches!(w.region, "str_pool" | "str_start" | "hash" | "dest_names")
            || matches!(
                w.scalar,
                Some("pool_ptr" | "str_ptr" | "hash_high" | "hash_used" | "cs_count")
            )
            || crate::iso::str_word(w.scalar, w.region)
            || named_obj_info(g, w))
    {
        return true;
    }
    // the objects' data not yet shipped (`Iso::object`)
    if pdf_mem_word_is(g, w, &[PdfMemField::Walked, PdfMemField::DeadInWrittenForm]) {
        return true;
    }
    match w.scalar {
        Some(n) => crate::iso::scalar_covered(n),
        None => {
            matches!(
                w.region,
                "save_stack"
                    | "nest"
                    | "input_stack"
                    | "param_stack"
                    | "cur_mark"
                    | "font_glue"
                    | "hyph_list"
                    | "disc_ptr"
                    | "sa_root"
                    | "if_stack"
                    | "pdf_link_stack"
                    // the intrinsics' recordings: their live words, with
                    // the token lists they point at (`Iso::intrinsics`)
                    | "intr_data"
            ) || (w.region == "eqtb" && {
                // regions 1 to 4, and the `hash_extra` control sequences
                // above `eqtb_size` that `crate::iso` walks too (up to the
                // live run's `hash_high`; a slot past it stays uncovered)
                let p = w.index as i32 + 1;
                let high = crate::readset::EQTB_SIZE + 1..=crate::readset::EQTB_SIZE + g.hash_high;
                p < crate::iso::INT_BASE || high.contains(&p)
            }) || (w.region == "obj_tab" && {
                // only the word holding obj_aux (int4) can hold a pointer;
                // it is compared with the structures
                let size = std::mem::size_of::<crate::generated::types::obj_entry>();
                let at = std::mem::offset_of!(crate::generated::types::obj_entry, int4);
                let (_, rel) = g.arena.region_at(w.off);
                rel % size == at & !7
            })
        }
    }
}

/// Under the strings rule: an `obj_tab` word that differs only in
/// `obj_info`, where both states hold a named object's (minus a string
/// number, which the walk compares by its text: `Iso::objects`).
fn named_obj_info(g: &Globals, w: &crate::statediff::WordDiff) -> bool {
    use crate::generated::types::obj_entry;
    if w.region != "obj_tab" {
        return false;
    }
    let size = std::mem::size_of::<obj_entry>();
    let at = std::mem::offset_of!(obj_entry, int0);
    let (_, rel) = g.arena.region_at(w.off);
    if rel % size != at & !7 {
        return false;
    }
    let shift = (at & 7) * 8;
    let mask = 0xffff_ffffu64 << shift;
    let (o, n) = (
        (w.old >> shift) as u32 as i32,
        (w.new >> shift) as u32 as i32,
    );
    w.old & !mask == w.new & !mask && o < 0 && n < 0
}

/// `FLASHTEX_CHECKMEM`: walk the live state from the roots and print the
/// allocated cells nothing reaches (a missing root or node field in
/// `crate::iso`) to stderr.
fn check_mem(g: &mut Globals, page: usize) {
    if let Ok(v) = std::env::var("FLASHTEX_CHECKMEM_PAGES") {
        if !v.split(',').any(|p| p.parse() == Ok(page)) {
            return;
        }
    }
    g.spill_scalars();
    let layout = crate::statediff::scalar_layout(g);
    let g: &Globals = g;
    let w = |p: usize| g.mem[p].to_bits();
    let Some(free) = free_cells(&w, g.avail, g.rover, g.lo_mem_max, g.hi_mem_min, g.mem_end) else {
        eprintln!("[checkmem] page {page}: the free lists cannot be read");
        return;
    };
    if std::env::var_os("FLASHTEX_CHECKMEM_CLASSIFY").is_some() {
        match crate::iso::Iso::classify_unreached(g, &layout, &free, g.hyph_list.len(), 12) {
            Err(e) => eprintln!("[checkmem] page {page}: walk failed: {e}"),
            Ok((nodes, missed, n_missed, n_leaked)) => {
                if n_missed > 0 {
                    let words: Vec<String> = missed
                        .iter()
                        .map(|&p| format!("{p}:{:#018x}", g.mem[p as usize].to_bits()))
                        .collect();
                    eprintln!(
                        "[checkmem] page {page}: {n_missed} cells referenced but unreached, {n_leaked} leaked ({nodes} nodes walked): {}",
                        words.join(" ")
                    );
                } else {
                    eprintln!(
                        "[checkmem] page {page}: ok ({nodes} nodes; {n_leaked} leaked cells)"
                    );
                }
            }
        }
        return;
    }
    match crate::iso::Iso::walk_one(g, &layout, &free, g.hyph_list.len(), 12) {
        Err(e) => {
            eprintln!("[checkmem] page {page}: walk failed: {e}");
            if let Some(v) = std::env::var_os("FLASHTEX_CHECKMEM_LIST") {
                let q: usize = v.to_string_lossy().parse().unwrap_or(0);
                let ws: Vec<String> = (q..q + 6)
                    .map(|p| format!("{p}:{:#018x}", g.mem[p].to_bits()))
                    .collect();
                eprintln!("[checkmem]   at {q}: {}", ws.join(" "));
                let refs = crate::iso::who_points(g, &layout, &[q as i32], 30);
                eprintln!("[checkmem]   refs: {}", refs.join(" "));
            }
        }
        Ok((nodes, missed, count)) => {
            if count > 0 {
                let words: Vec<String> = missed
                    .iter()
                    .map(|&p| format!("{p}:{:#018x}", g.mem[p as usize].to_bits()))
                    .collect();
                eprintln!(
                    "[checkmem] page {page}: {count} allocated cells unreached ({nodes} nodes walked): {}",
                    words.join(" ")
                );
                if std::env::var_os("FLASHTEX_CHECKMEM_WHO").is_some() {
                    let cnt = |lo: i32, hi: i32| {
                        (lo..=hi)
                            .filter(|&p| free[p as usize >> 6] >> (p as usize & 63) & 1 == 1)
                            .count()
                    };
                    let miss_lo = missed.len();
                    eprintln!(
                        "[checkmem]   lo: 0..={} free {} var_used {} | hi: {}..={} free {} dyn_used {} | missed shown {}",
                        g.lo_mem_max,
                        cnt(0, g.lo_mem_max),
                        g.var_used,
                        g.hi_mem_min,
                        g.mem_end,
                        cnt(g.hi_mem_min, g.mem_end),
                        g.lf_dyn_used(),
                        miss_lo
                    );
                    // the variable-size free ring
                    let mut ring = vec![];
                    let mut q = g.rover;
                    for _ in 0..40 {
                        let w = g.mem[q as usize].to_bits();
                        ring.push(format!("{q}+{}", (w >> 32) as u32));
                        q = g.mem[q as usize + 1].to_bits() as u32 as i32;
                        if q == g.rover {
                            break;
                        }
                    }
                    eprintln!(
                        "[checkmem]   rover {} lo_mem_max {} hi_mem_min {} ring: {}",
                        g.rover,
                        g.lo_mem_max,
                        g.hi_mem_min,
                        ring.join(" ")
                    );
                    if let Some(&p0) = missed.first() {
                        let ws: Vec<String> = (p0.max(4) - 4..p0 + 16)
                            .map(|p| format!("{p}:{:#018x}", g.mem[p as usize].to_bits()))
                            .collect();
                        eprintln!("[checkmem]   around {p0}: {}", ws.join(" "));
                    }
                    {
                        let top = crate::generated::consts::mem_max as usize;
                        let heads: Vec<String> = (top - 14..=top)
                            .map(|h| format!("{h}:{:x}", g.mem[h].to_bits()))
                            .collect();
                        eprintln!("[checkmem]   static heads: {}", heads.join(" "));
                        let mut ns = vec![];
                        for k in 0..g.nest_ptr as usize {
                            let r = &g.nest[k];
                            ns.push(format!(
                                "nest{k}: mode {} head {} tail {} aux {:x}",
                                r.mode_field,
                                r.head_field,
                                r.tail_field,
                                r.aux_field.to_bits()
                            ));
                        }
                        let r = &g.cur_list;
                        ns.push(format!(
                            "cur: mode {} head {} tail {}",
                            r.mode_field, r.head_field, r.tail_field
                        ));
                        eprintln!("[checkmem]   {}", ns.join(" | "));
                        eprintln!(
                            "[checkmem]   page_tail {} page_contents {} best_page_break {} save_ptr {} input_ptr {} cond_ptr {} align_ptr {}",
                            g.page_tail, g.page_contents, g.best_page_break, g.save_ptr, g.input_ptr, g.cond_ptr, g.align_ptr
                        );
                    }
                    if let Some(v) = std::env::var_os("FLASHTEX_CHECKMEM_BACK") {
                        // follow the only reference back while there is one
                        let mut t: i32 = v.to_string_lossy().parse().unwrap_or(0);
                        let mut path = vec![];
                        for _ in 0..20000 {
                            let refs = crate::iso::who_points(g, &layout, &[t], 8);
                            let mems: Vec<&String> = refs
                                .iter()
                                .filter(|r| r.contains("@mem[") && r.ends_with("+0"))
                                .collect();
                            if mems.len() == 1 {
                                let idx: i32 = mems[0]
                                    .split("@mem[")
                                    .nth(1)
                                    .unwrap()
                                    .split(']')
                                    .next()
                                    .unwrap()
                                    .parse()
                                    .unwrap();
                                path.push(idx);
                                t = idx;
                            } else {
                                eprintln!(
                                    "[checkmem]   back chain ends at {t}: refs {}",
                                    refs.join(" ")
                                );
                                break;
                            }
                        }
                        eprintln!(
                            "[checkmem]   back path: {:?}",
                            &path[path.len().saturating_sub(12)..]
                        );
                        let ws: Vec<String> = (t - 2..t + 8)
                            .map(|p| format!("{p}:{:#018x}", g.mem[p as usize].to_bits()))
                            .collect();
                        eprintln!("[checkmem]   at {t}: {}", ws.join(" "));
                    }
                    if let Some(v) = std::env::var_os("FLASHTEX_CHECKMEM_REFS") {
                        for t in v.to_string_lossy().split(',') {
                            let t: i32 = t.parse().unwrap_or(0);
                            let refs = crate::iso::who_points(g, &layout, &[t], 30);
                            eprintln!("[checkmem]   refs to {t}: {}", refs.join(" "));
                        }
                    }
                    if let Some(v) = std::env::var_os("FLASHTEX_CHECKMEM_EQTB") {
                        let i: usize = v.to_string_lossy().parse().unwrap_or(0);
                        let w = g.eqtb[i].to_bits();
                        eprintln!(
                            "[checkmem]   eqtb[{i}] = {w:#018x} (type {} level {} equiv {})",
                            w >> 48,
                            (w >> 32) & 0xFFFF,
                            w as u32
                        );
                    }
                    // FLASHTEX_CHECKMEM_LIST=p: print the node list from p
                    if let Some(v) = std::env::var_os("FLASHTEX_CHECKMEM_LIST") {
                        let mut q: i32 = v.to_string_lossy().parse().unwrap_or(0);
                        let mut out = vec![];
                        for _ in 0..60 {
                            if q <= 0 || q as usize >= g.mem.len() {
                                break;
                            }
                            let w = g.mem[q as usize].to_bits();
                            let (t, st, l) = ((w >> 48), ((w >> 32) & 0xFFFF), w as u32);
                            let w1 = g.mem[q as usize + 1].to_bits();
                            out.push(format!("{q}:t{t}s{st}[{:x}]", w1));
                            q = l as i32;
                        }
                        eprintln!("[checkmem]   list: {}", out.join(" -> "));
                    }
                    // follow references back from the first missed cell
                    if let (Some(&p0), true) = (missed.first(), page == 1) {
                        let mut cur = p0;
                        let mut chain = vec![];
                        let mut seen = std::collections::HashSet::new();
                        for _ in 0..40 {
                            // a mem cell whose link or info is `cur` (or a
                            // cell just before it: node heads)
                            let mut found = None;
                            'search: for back in 0..6 {
                                let t = cur - back;
                                if t < 0 {
                                    break;
                                }
                                let refs = crate::iso::who_points(g, &layout, &[t], 64);
                                for r in &refs {
                                    if let Some(rest) = r.split('@').nth(1) {
                                        if let Some(m) = rest.strip_prefix("mem[") {
                                            let idx: i32 = m
                                                .split(']')
                                                .next()
                                                .unwrap_or("0")
                                                .parse()
                                                .unwrap_or(0);
                                            if seen.insert(idx) {
                                                found = Some((t, idx, r.clone()));
                                                break 'search;
                                            }
                                        } else {
                                            chain.push(format!("ROOT? {r}"));
                                        }
                                    }
                                }
                            }
                            match found {
                                Some((t, idx, r)) => {
                                    chain.push(format!("{t}<-{r}"));
                                    cur = idx;
                                }
                                None => break,
                            }
                        }
                        eprintln!("[checkmem]   back from {p0}: {}", chain.join(" | "));
                    }
                    for &p in
                        missed
                            .iter()
                            .take(if std::env::var_os("FLASHTEX_CHECKMEM_ALL").is_some() {
                                3
                            } else {
                                0
                            })
                    {
                        let t: Vec<i32> = vec![p];
                        eprintln!(
                            "[checkmem]   near {p}: {}",
                            crate::iso::who_points(g, &layout, &t, 60).join(" ")
                        );
                    }
                }
            } else {
                eprintln!("[checkmem] page {page}: ok ({nodes} nodes)");
            }
        }
    }
}

/// The old run's checkpoint inside `\end{document}` (its newest, after
/// `last`, its last page's) that the end may go on from after the
/// convergence jump, when the end up to there read what the old run's did.
///
/// `\end{document}` re-runs after every jump (`end_point`): it re-reads the
/// `.aux` the pages wrote, which the convergence test does not compare
/// (`old_reads_end`). On *Infinite Descent* x2 that re-run was 1.5 G of a
/// late keystroke's 2.4 G instructions. After the jump every output file
/// holds the new run's bytes and then the old run's (`redo_to_remapped`),
/// so the `.aux` the end reads back is the old run's exactly when its hash
/// is the one the old run's read saw (`FileRead::seen`); every other file
/// the end read is the same when its signature is. Then the state at `last`
/// (the old run's, by the convergence) and the end's inputs are the old
/// run's, and so is its state at each of its checkpoints: the old run's
/// file positions in them are put right as in any old checkpoint after the
/// convergence point (`Session::reloc`), the extra characters and `history`
/// were put in from the convergence point on. Only the end's rest re-runs.
/// Not with a line shift (its checkpoints may hold moved line numbers),
/// READ-TRACK's dormant line, a changed lookup answer, an external effect
/// in the end, or a read the journal cannot vouch for.
fn end_kept(
    g: &mut Globals,
    jn: &system::ReadLog,
    obs: &Obs,
    last: CheckpointId,
    end: &EndFacts,
) -> Result<CheckpointId, String> {
    if end.unfinished {
        return Err("the old run is an unfinished one, kept".into());
    }
    if !obs.shifts.is_empty() || obs.dormant.is_some() || obs.changed_lookup_last.is_some() {
        return Err("a line shift, a dormant line or a changed lookup".into());
    }
    if !obs.end_same {
        return Err("the old run's end reads a file that differs".into());
    }
    let chain = g.checkpoints();
    let at = chain
        .iter()
        .position(|&i| i == last)
        .ok_or("the last page checkpoint is gone")?;
    let l = *chain[at + 1..]
        .last()
        .ok_or("no checkpoint inside the end")?;
    if end.page_cks.contains(&l) || end.ck_pages.get(&l).is_none_or(|&n| n < end.pages) {
        return Err(format!("checkpoint {l} is not past the last page"));
    }
    let (a, b) = (g.record_of(last)?, g.record_of(l)?);
    if a.effects_len != b.effects_len {
        return Err("an external effect in the end".into());
    }
    if b.reads.0 < a.reads.0 || b.reads.1 < a.reads.1 {
        return Err("the journal is shorter at the end's checkpoint".into());
    }
    let written = |p: &str| {
        let k = system::out_key(p);
        obs.old_outputs
            .iter()
            .chain(jn.outputs.iter())
            .any(|o| system::out_key(o) == k)
    };
    // (a file the runs write, open for input here: what the end reads on
    // from it, the convergence test did not compare)
    for f in &a.files {
        if let Stream::In { path, .. } = &f.stream {
            if written(path) {
                return Err(format!("{path}, which the runs write, is open for input"));
            }
        }
    }
    let reads = jn
        .files
        .get(a.reads.0..b.reads.0)
        .ok_or("the journal lacks the end's reads")?;
    // (`\pdffilemoddate`: the date the old run read is the one a run now
    // would, unless the file's time moved or a run writes it. LaTeX's tagging
    // attaches a style sheet of the distribution's at the end, with its date)
    if let Some(f) = reads.iter().find(|f| {
        f.stamp
            .is_some_and(|t| written(&f.path) || system::mtime_secs(&f.path) != Some(t))
    }) {
        return Err(format!("the end reads the date of {}", f.path));
    }
    // (a file looked for and not found that is there now: one the new run
    // created before the convergence point)
    let lookups = jn
        .lookups
        .get(a.reads.1..b.reads.1)
        .ok_or("the journal lacks the end's lookups")?;
    let mut verify = crate::lookupproof::Verifier::new();
    for k in lookups {
        if verify.lookup_again_deps(k).0 != k.found {
            return Err(format!("the end looks up {}, found otherwise now", k.name));
        }
    }
    Ok(l)
}

/// What `end_kept` needs of the session: the old run's page checkpoints and
/// the pages before each checkpoint, its page count, and whether it is an
/// unfinished run kept (`Session::settle_paused`), whose newest checkpoint
/// may be on a page.
struct EndFacts<'a> {
    page_cks: std::collections::HashSet<CheckpointId>,
    ck_pages: &'a HashMap<CheckpointId, usize>,
    pages: usize,
    unfinished: bool,
}

/// Whether a differing word only records where bytes went in the PDF file
/// (DESIGN.md §5.3: file positions are relocatable). No typesetting reads
/// them: they are written into the file's cross-reference table at the end,
/// which re-runs after the jump (from inside the end only where `end_kept`
/// finds it the old run's, and with the positions put right there too). A
/// word that is one of them is allowed to differ; the old run's checkpoints
/// after the jump are put right when one is restored (`Session::reloc`).
fn position_only(g: &Globals, w: &crate::statediff::WordDiff) -> bool {
    match w.scalar {
        Some("pdf_gone" | "pdf_save_offset" | "pdf_stream_length_offset") => true,
        Some(_) => false,
        None => {
            if w.region != "obj_tab" {
                return false;
            }
            // obj_offset is obj_entry's i64 `int2`
            let (_, rel) = g.arena.region_at(w.off);
            let size = std::mem::size_of::<crate::generated::types::obj_entry>();
            if rel % size != std::mem::offset_of!(crate::generated::types::obj_entry, int2) {
                return false;
            }
            // a byte offset only when the object is not in an object stream
            // (obj_os_idx = -1) in both runs
            let k = rel / size;
            let old_ptr = w.old as i64;
            let new_ptr = w.new as i64;
            let idx_new = g.obj_tab.get(k).map(|e| e.int3);
            idx_new == Some(-1) && old_ptr >= 0 && new_ptr >= 0
        }
    }
}

/// The run reads a file of `edits`, and at or before the first byte of each
/// in the files it reads ([`Obs::before_the_edit`]).
fn reads_before(g: &mut Globals, edits: &[Edit]) -> bool {
    let mut before = false;
    for j in 1..=g.in_open.max(0) {
        let Some(path) = crate::lineshift::level_file(g, j).map(str::to_string) else {
            continue;
        };
        let its = edits.iter().filter(|e| e.path == path);
        let Some(at) = its.map(|e| e.prefix).min() else {
            continue;
        };
        match g
            .input_file
            .get_mut(j as usize - 1)
            .and_then(|f| f.read_offset())
        {
            Some(off) if off <= at => before = true,
            _ => return false,
        }
    }
    before
}

impl Observer for Obs {
    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any> {
        self
    }

    fn shipped(&self) -> usize {
        self.pages_so_far()
    }

    /// Held back before the edited page: taken where newer work stops the
    /// run (`on_checkpoint` stops it there, as at any segment checkpoint),
    /// and before the run has read the edited line (`before_the_edit`).
    fn take_held_segment(&mut self, g: &mut Globals) -> bool {
        if self.preempt_now(g) {
            self.held_stop = true;
            return true;
        }
        let take = if self.first_incremental && !self.edit_out {
            self.before_the_edit(g)
        } else {
            // Elsewhere (a run from scratch, a later pass, the background
            // after the edited page): only where retention keeps it (`thin`:
            // segment checkpoints more than `dense` pages from the cursor
            // go). Taking, sealing and packing the others, then merging them
            // away, was most of the 10.8 % a cold open of Infinite Descent x2
            // spent on checkpoints (lane COLD-OPEN, 2026-10-24). Which
            // checkpoints exist changes nothing a run computes.
            self.in_end || self.pages_so_far().abs_diff(self.cursor) <= self.dense
        };
        if !take {
            self.ticks += 1;
        }
        take
    }

    /// Elsewhere than in an edit's first pass until the edited page has
    /// shipped (all taken there, as before), only within `dense` pages of
    /// the cursor: `thin` merges the others away at once (only page
    /// checkpoints stay farther out). In a cold open of Infinite Descent x2
    /// a heavy page took one every page, and their logs' merges were half
    /// of `thin` (lane COLD-FIRST-2). A held one counts as one taken for
    /// retention's pace, as a held segment does.
    fn take_held_timed(&mut self, _g: &mut Globals) -> bool {
        let take = (self.first_incremental && !self.edit_out)
            || self.in_end
            || self.pages_so_far().abs_diff(self.cursor) <= self.dense;
        if !take {
            self.ticks += 1;
        }
        take
    }

    /// (before every edit of the files being read, as a segment checkpoint)
    fn take_boxed(&mut self, g: &mut Globals) -> bool {
        self.before_the_edit(g)
    }

    fn newer_waits(&self) -> bool {
        let p = self.preempt.as_ref();
        p.is_some_and(|p| p(self.pass, self.new_pages.len()))
    }

    /// (`REQ_PREEMPT`: the checkpoint it takes stops the run, as a held
    /// segment taken for newer work does; `preempt_now` consumed the news)
    fn stops_now(&mut self, g: &mut Globals) -> bool {
        let stop = self.preempt_now(g);
        if stop {
            self.held_stop = true;
        }
        stop
    }

    fn on_checkpoint(&mut self, g: &mut Globals, id: CheckpointId, why: Point) -> Action {
        if let Some(p) = &self.progress {
            p(self.pass, self.pages_so_far(), g);
        }
        // (within the budget too: segment checkpoints far from the cursor
        // go, see `thin`). Not while newer work waits: the merges take
        // milliseconds that nothing stops (2.7 ms of queue wait on 3 of
        // full-1000 typing@100's keys, reference run 2026-10-21b), and the
        // run stops at this checkpoint or the next anyway. The next
        // checkpoint without newer work thins instead (lane T7-MARGIN).
        let due = std::mem::take(&mut self.thin_due);
        self.ticks += 1;
        let pace = self.ticks >= self.thin_at;
        if pace {
            self.thin_at = self.ticks + 32;
        }
        if due || pace {
            // Nor before the edited page is out (`edit_out`: at most
            // PROTECT_PAGES pages): the first keystroke after a cold open
            // of Infinite Descent x2 spent 124 of its 224 ms here, merging
            // the open's checkpoints around the new cursor, before its page.
            // Nor at a held stop (`held_stop`: the run stops here, and
            // `preempt_now` consumed the news): `newer_waiting` would ask
            // again, and the answer, about the compile that stopped this
            // one, stays in `newer_seen`. The wait above leaves a thinning
            // due at almost every checkpoint before the edited page, so a
            // held stop there nearly always asked; a compile that continued
            // the run (`finish`) inherited the answer and stopped at its
            // first checkpoint with nothing newer waiting (#2655, before
            // `finish` reset `newer_seen`). The wait is asked first, so
            // that it does not call the callback at every one of those
            // checkpoints either.
            if self.held_stop || (self.first_incremental && !self.edit_out) || self.newer_waiting(g)
            {
                self.thin_due = true;
            } else {
                self.thin(g);
                self.thin_pending(g);
            }
        }
        if why != Point::Shipout {
            self.taken.push((id, self.pages_so_far()));
            // PREAMBLE-PATCH: at `Q`
            if why == Point::PreambleLine && g.layer().pre_q_taking.take().is_some() {
                if let Some(pp) = self.pre_patch.take() {
                    let i0 = crate::os::thread_counts();
                    let r = self.pre_patch_test(g, id, &pp);
                    if self.debug {
                        let k = i0
                            .zip(crate::os::thread_counts())
                            .map_or(0, |(a, b)| (b.0 - a.0) / 1000);
                        match &r {
                            Ok(j) => eprintln!(
                                "[incr] preamble patch at {id} ({k}k instructions): {} meanings differ from the old run's {}; restart at {}",
                                j.patch.defs.len(),
                                j.old,
                                j.r
                            ),
                            Err(e) => eprintln!(
                                "[incr] preamble patch at {id} ({k}k instructions), none: {e}"
                            ),
                        }
                    }
                    let stop = r.is_ok();
                    self.pre_patch_result = Some(r);
                    if stop {
                        return Action::Stop;
                    }
                }
            }
            // READ-REVALIDATE at a `Point::FileRead` (`Session::revalidation`):
            // the one after as many reads as the old run's `P1` had made
            if why == Point::FileRead && self.probe.as_ref().is_some_and(|p| p.at.is_some()) {
                if let Some(pr) = self.probe.take() {
                    let r = g.record_of(id).and_then(|rec| {
                        let at = pr.at.unwrap_or(0);
                        if rec.reads.0 < at {
                            return Ok(None);
                        }
                        if rec.reads.0 > at {
                            return Err("past the old run's read point".to_string());
                        }
                        self.probe_test(g, &rec, &pr).map(|()| Some(pr.p2))
                    });
                    match r {
                        Ok(None) => self.probe = Some(pr),
                        r => {
                            crate::os::phase_mark('v');
                            let r = r.map(|p2| p2.unwrap_or(pr.p2));
                            if self.debug {
                                eprintln!("[incr] revalidation at the read point {id}: {r:?}");
                            }
                            let stop = r.is_ok() || pr.alone;
                            self.probe_result = Some(r);
                            if stop {
                                return Action::Stop;
                            }
                        }
                    }
                }
            }
            // (a comparison at the anchor: `Session::arm_window`)
            if self.probe.as_ref().is_some_and(|p| p.anchor == Some(why)) {
                if let Some(pr) = self.probe.take() {
                    let r = g
                        .record_of(id)
                        .and_then(|rec| self.probe_test(g, &rec, &pr))
                        .map(|()| pr.p2);
                    if self.debug {
                        eprintln!("[incr] the reads at the document's start, at the anchor: {r:?}");
                    }
                    let ok = r.is_ok();
                    self.probe_result = Some(r);
                    if ok {
                        return Action::Stop;
                    }
                }
            }
            if matches!(why, Point::Segment | Point::FileRead)
                && (std::mem::take(&mut self.held_stop) || self.preempt_now(g))
            {
                return Action::Stop;
            }
            return Action::Continue;
        }
        let rec = match g.record_of(id) {
            Ok(r) => r,
            Err(_) => return Action::Continue,
        };
        let (frame, frame_len) = self.frame(&rec);
        // (only where the run may test: a run from scratch or without
        // tests is never an old run that a test reads it from)
        let lists = if self.converge {
            crate::iso::page_lists_print(g)
        } else {
            None
        };
        self.new_pages.push(Page {
            ckpt: Some(id),
            frame,
            frame_len,
            lists,
        });
        let j = self.pages_so_far();
        self.taken.push((id, j));
        if self.checkmem {
            check_mem(g, j);
        }
        self.page_s = self.t0.elapsed().as_secs_f64();
        let cpu = thread_cpu_s() - self.cpu0;
        self.page_times.push((j, self.page_s, cpu));
        let unchanged = self.old_frames.get(j - 1) == Some(&frame);
        // (past an unfinished old run's last page there is no old page:
        // the jump would have gone on from there, as the live run does)
        if let Some((from, _)) = self.dead_verify {
            let past_old = self.old_unfinished && j > self.old_frames.len();
            if j > from && !unchanged && !past_old && self.dead_verify_bad.is_none() {
                self.dead_verify_bad = Some(format!(
                    "page {j}: its PDF bytes differ from the old run's ({} of {})",
                    frame_len,
                    self.old_frames.len()
                ));
            }
        }
        if (self.focus.is_some() || self.protect_edit) && self.shown.is_none() {
            self.note_focus(g, !unchanged);
        }
        if !self.edit_out
            && (self.edited.is_some() || !unchanged || self.pages_from_here() >= PROTECT_PAGES)
        {
            // the edited page is out (or none changed in the pages it could
            // be): restart points between pages again, where retention
            // keeps them (`take_held_segment`)
            self.edit_out = true;
        }
        if !unchanged {
            self.note_edited(g, j, cpu);
        }
        // READ-REVALIDATE: at its page, the comparison with the old run
        if let Some(pr) = self.probe.take() {
            // (a read point lies after `pr.page` pages, so that page's own
            // shipout comes before it when the restart point is a page
            // earlier: retention far from the cursor keeps one page in two)
            if j < pr.page || (pr.at.is_some() && j == pr.page) {
                self.probe = Some(pr);
            } else {
                let r = if pr.at.is_some() {
                    Err("past the old run's read point".into())
                } else if j == pr.page {
                    self.probe_test(g, &rec, &pr).map(|()| pr.p2)
                } else {
                    Err("past the page".into())
                };
                crate::os::phase_mark('v');
                if self.debug {
                    eprintln!("[incr] revalidation at page {j}: {r:?}");
                }
                let stop = r.is_ok() || pr.alone;
                self.probe_result = Some(r);
                if stop {
                    return Action::Stop;
                }
            }
        }
        // The page asked for (the window's top one) is out, unchanged, and
        // the edited page is still to come: the paragraph typed in starts
        // the page below it, or ends on it. The run goes straight on, as it
        // does when the page asked for is before the restart point: stopped
        // here, `finish` would compare every file again before the page
        // typed on.
        if self.stop_at == Some(j) && self.first_incremental && !self.edit_out {
            self.stop_at = None;
        }
        // newer work first: not even a convergence test
        if self.stop_at != Some(j) && self.preempt_now(g) {
            return Action::Stop;
        }
        // The edited page first (DESIGN.md §1.2): a restart just before
        // the edited paragraph ships the page before it again when the
        // paragraph starts the next page (TeX breaks the page once it has
        // read it), unchanged. The state there holds the edited paragraph
        // and rarely equals the old run's; the test (up to ~20 ms on a
        // 1,000-page hyperref document) would delay the edited page. So
        // the first unchanged page before the edited one is not tested;
        // an edit that changes no page costs one page more.
        let skip = self.edited.is_none() && unchanged && !self.skipped_unchanged;
        if skip {
            self.skipped_unchanged = true;
        }
        // (an object stream's difference stays until the stream is written)
        let due = match self.os_wait {
            Some(c) => g.pdf_os_cntr != c || os_stream_done(g),
            None => j >= self.next_test,
        };
        // (before the edit every test fails, the old run having the edited
        // text still to read; counted as misses, those of a long way to it
        // put off the first test after it by pages)
        if self.converge && due && !skip && !self.edit_ahead(g) {
            let old_page = self.old_pages.get(j - self.base - 1);
            if let Some(old) = old_page
                .and_then(|p| p.ckpt)
                .filter(|o| self.test_only.is_none_or(|t| t == *o))
                .filter(|o| g.pending_ids().contains(o))
            {
                // The page builder's lists or a box in `eqtb` differ from
                // the old run's here (`iso::page_lists_print`): the
                // comparison would fail, after a diff of the whole state.
                // At the edited page that is the rule when the rest of the
                // edited paragraph waits for the next page: on Infinite
                // Descent x2's late page, every keystroke's first test, a
                // quarter of its instructions in tests. It counts as the
                // failed test it is.
                let mut lists_differ = matches!(
                    (old_page.and_then(|p| p.lists), lists),
                    (Some(a), Some(b)) if a != b
                );
                // FLASHTEX_VERIFY_LISTS=1: the test is made all the same, and
                // one that holds stops the process (the sweeps' check that
                // the print reads only what the comparison compares exactly)
                if lists_differ && verify_lists() {
                    lists_differ = false;
                    self.verify_lists_at = Some(j);
                }
                if lists_differ && self.debug {
                    eprintln!("[incr] page {j}: the print of its lists differs from the old run's: no test");
                }
                // (interruptible at the requested page too: the page is out
                // before its test, and an interrupted test only failed)
                let settling = self.settling();
                self.interruptible = !settling;
                if !lists_differ && self.converged(g, &rec, old) {
                    if settling {
                        // (what it settled for: not given up for the time
                        // the test took)
                        self.settle_until = None;
                    }
                    if self.verify_lists_at == Some(j) {
                        eprintln!(
                            "FLASHTEX_VERIFY_LISTS: page {j} converged with a print of its lists that differs"
                        );
                        std::process::abort();
                    }
                    // Newer work came while the test ran: the jump (which
                    // cannot stop once it changes the state) waits; the run
                    // stops here as if the work had come before the test.
                    if !self.protecting() && self.preempt_now(g) {
                        return Action::Stop;
                    }
                    self.converged = Some((j, old));
                    self.positions = new_positions(g, self.pdf_len_r);
                    return Action::Stop;
                }
                if self.preempted && self.protecting() {
                    // newer work came during the test, but this run goes on
                    // to its edited page first: the test only failed (and
                    // is not counted as a miss)
                    self.preempted = false;
                    if self.stop_at == Some(j) {
                        return Action::Stop;
                    }
                    return Action::Continue;
                }
                if self.preempted {
                    // newer work came during the test
                    return Action::Stop;
                }
                // Back off (an edit that reflows the rest never converges):
                // the next page after each of the first two misses, then 2,
                // 4, ... pages on, 64 at most.
                if self.os_wait.is_none() {
                    self.fails += 1;
                    self.next_test = j + if self.fails < 3 {
                        1
                    } else {
                        1 << (self.fails - 2).min(6)
                    };
                }
            }
        }
        if self.stop_at == Some(j) {
            return Action::Stop;
        }
        Action::Continue
    }

    /// The page counts all the same (its files' bytes are not written out:
    /// `checkpoint.rs`'s `NoFlush`). It was left out of `new_pages`, and the
    /// host cut the document it shows to the pages there: a document that
    /// reads a file it has open for output lost its last pages, or all.
    fn on_page_without_checkpoint(&mut self, g: &mut Globals) {
        self.new_pages.push(Page {
            ckpt: None,
            frame: unlike_any_frame(),
            frame_len: 0,
            lists: None,
        });
        let j = self.pages_so_far();
        self.page_s = self.t0.elapsed().as_secs_f64();
        let cpu = thread_cpu_s() - self.cpu0;
        self.page_times.push((j, self.page_s, cpu));
        // (nothing says that it is as it was: it counts as changed)
        if (self.focus.is_some() || self.protect_edit) && self.shown.is_none() {
            self.note_focus(g, true);
        }
        self.edit_out = true;
        self.note_edited(g, j, cpu);
    }
}

/// The frame of a page whose PDF bytes cannot be read yet: no other page's,
/// of this process or of another (a reopen compares them with stored ones).
fn unlike_any_frame() -> [u64; 2] {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    hash128(format!("{} {now} {n}", std::process::id()).as_bytes())
}

impl Obs {
    /// Page `j`, just shipped, is the run's first that changed.
    fn note_edited(&mut self, g: &mut Globals, j: usize, cpu: f64) {
        if self.edited.is_some() {
            return;
        }
        self.edited = Some((j, self.page_s, cpu));
        crate::boxmemo::record_window_at_edited_page();
        let now = crate::os::thread_counts();
        if self.first_incremental {
            crate::os::perf_mark(false);
            crate::macroprof::window_close(g);
        }
        self.edited_instr = self.instr0.zip(now).map(|(a, b)| b.0 - a);
        self.edited_mark = now.map(|c| c.0);
        self.typeset_instr = self.instr_go.zip(now).map(|(a, b)| (b.0 - a.0, b.1 - a.1));
    }

    /// Newer work may not stop the run yet (`protect_edit`); a cancel
    /// always may.
    fn protecting(&self) -> bool {
        let held = match (self.shown, self.reached) {
            (Some(_), _) => self.settling(),
            (None, Some(n)) => self.new_pages.len() < n + PROTECT_PAGES,
            (None, None) => self.hold_until.is_none_or(|n| self.new_pages.len() < n),
        };
        self.protect_edit
            && held
            && !self
                .cancel
                .as_ref()
                .is_some_and(|c| c(self.pass, self.new_pages.len()))
    }

    /// The page typed on is out, after a long way to it (`SETTLE_PAGES`):
    /// the run may still converge before newer work stops it, for as long
    /// as the way took (a page of `\ce` formulas behind the one typed on
    /// took 2.4 s, which every key typed meanwhile waited).
    fn settling(&self) -> bool {
        self.settle
            && self.protect_edit
            && self.long_way()
            && !self.settled_in_vain()
            && self
                .settle_until
                .is_none_or(|t| std::time::Instant::now() < t)
    }

    /// The run has had its `SETTLE_PAGES` after the page typed on.
    fn settled_in_vain(&self) -> bool {
        self.shown
            .is_none_or(|n| self.new_pages.len() >= n + SETTLE_PAGES)
    }

    /// Protect the run to the page typed on at `focus`. `old`: the old
    /// run's reads (none for a run from the format); `complete`: those of
    /// the last complete run where the old one is unfinished
    /// (`Session::complete_reads`): a file only that one read is still to
    /// come, however far; one neither read is not waited for.
    fn aim(
        &mut self,
        focus: Option<(String, u64)>,
        old: Option<&ReadLog>,
        complete: Option<&ReadLog>,
    ) {
        let opens = |j: Option<&ReadLog>, from: usize| -> Vec<usize> {
            let Some((j, (path, _))) = j.zip(focus.as_ref()) else {
                return vec![];
            };
            let files = j.files.iter().enumerate().skip(from);
            files
                .filter(|(_, f)| f.closed_at.is_none() && system::out_key(&f.path) == *path)
                .map(|(i, _)| i)
                .collect()
        };
        let to_come = opens(old, self.focus_from);
        self.focus_read = to_come.first().copied();
        self.focus_opens = if opens(old, 0).is_empty() && !opens(complete, 0).is_empty() {
            usize::MAX
        } else {
            to_come.len()
        };
        self.focus = focus;
        self.aimed = std::time::Instant::now();
        self.reached = None;
        self.shown = None;
        self.settle_until = None;
        self.asks_again = false;
        self.hold_until = None;
    }

    /// The run has not read the edit it is protected to yet, and no
    /// convergence test passes before it has: the edit is one of the changes
    /// the old run has not seen (not one typed and taken back), and the old
    /// run reads its file from here on, or opens it before its end.
    fn edit_ahead(&self, g: &Globals) -> bool {
        let Some((path, _)) = &self.focus else {
            return false;
        };
        let same = |p: &str| system::out_key(p) == *path;
        self.reached.is_none()
            && self.changed.iter().any(|p| same(p))
            && (self
                .focus_read
                .is_some_and(|i| self.old_reads_end == 0 || i < self.old_reads_end)
                || (1..=g.in_open).any(|j| crate::lineshift::level_file(g, j).is_some_and(same)))
    }

    /// The run restarted `PROTECT_PAGES` pages or more before the edit it
    /// has now read.
    fn long_way(&self) -> bool {
        self.reached
            .is_some_and(|n| n >= self.went_back + PROTECT_PAGES)
    }

    /// At a page: whether the run has read the edit it is protected to, and
    /// then whether the page typed on is out (it differs from the old run's,
    /// `changed`, or the client did not hold it: typing a letter and deleting
    /// it again returns to the complete run's text, and no page differs from
    /// it).
    fn note_focus(&mut self, g: &mut Globals, changed: bool) {
        let painted = self.painted.as_ref().map_or(0, |p| p());
        if self.reached.is_none() {
            if !self.past_focus(g) {
                self.painted_before = painted;
                return;
            }
            self.reached = Some(self.new_pages.len() - 1);
        }
        if changed || painted > self.painted_before {
            self.shown = Some(self.new_pages.len());
            self.settle_until =
                Some(std::time::Instant::now() + self.aimed.elapsed().max(SETTLE_LEAST));
            self.awaiting.set(false);
        }
    }

    /// The run has read past `focus`: a level reads its file beyond it, a
    /// read since the restart closed at or beyond it (the lengths LaTeX
    /// takes of a chapter before it opens it, `FileRead::size`, are none),
    /// or no opening of it is left to come, by the old run's journal.
    fn past_focus(&self, g: &mut Globals) -> bool {
        let Some((path, at)) = &self.focus else {
            return true;
        };
        for j in 1..=g.in_open.max(0) {
            if crate::lineshift::level_file(g, j).is_none_or(|p| system::out_key(p) != *path) {
                continue;
            }
            let off = g
                .input_file
                .get_mut(j as usize - 1)
                .and_then(|f| f.read_offset());
            return off.is_none_or(|o| o > *at);
        }
        let mut opens = 0;
        let mut past = false;
        system::with_reads(self.focus_from, |f| {
            if system::out_key(&f.path) == *path {
                match f.closed_at {
                    None => opens += 1,
                    Some(n) => past |= n != u64::MAX && n >= *at,
                }
            }
        });
        past || opens >= self.focus_opens
    }

    /// Newer work waits and may stop the run (as `preempt_now` would ask,
    /// and only where it would: what the callback answers is acted on, at
    /// the next `preempt_now`).
    fn newer_waiting(&mut self, g: &mut Globals) -> bool {
        if self.newer_seen {
            return true;
        }
        if (self.preempt_after_s0 && g.layer().s0.is_none()) || self.protecting() {
            return false;
        }
        self.newer_seen = self
            .preempt
            .as_ref()
            .is_some_and(|p| p(self.pass, self.new_pages.len()));
        self.newer_seen
    }

    /// Newer work that waits while the run settles is hinted at again when
    /// its time for that is over: its own hint is answered, and a page of
    /// seconds would go on to its end.
    fn ask_again(&mut self) {
        let Some(until) = self.settle_until.filter(|_| !self.asks_again) else {
            return;
        };
        let waits = |p: &Preempt| p(self.pass, self.new_pages.len());
        if !self.settling() || !self.preempt.as_ref().is_some_and(waits) {
            return;
        }
        self.asks_again = true;
        let hint = move || {
            std::thread::sleep(until.saturating_duration_since(std::time::Instant::now()));
            crate::checkpoint::hint_preempt();
        };
        // (no thread: the next page or segment checkpoint asks)
        let _ = std::thread::Builder::new().spawn(hint);
    }

    /// Newer work waits: stop the run at this checkpoint. A run from the
    /// format goes on to S₀ first: stopped before it, the next compile
    /// would start from the format again (the whole preamble, and while
    /// the user types, again and again); stopped after it, the next
    /// compile restarts from S₀ or a later checkpoint of this run.
    fn preempt_now(&mut self, g: &mut Globals) -> bool {
        if self.preempt_after_s0 && g.layer().s0.is_none() {
            return false;
        }
        if self.protecting() {
            self.ask_again();
            return false;
        }
        let stop = std::mem::take(&mut self.newer_seen)
            || self
                .preempt
                .as_ref()
                .is_some_and(|p| p(self.pass, self.new_pages.len()));
        if stop {
            self.preempted = true;
        }
        stop
    }
}

/// CPU time of this thread, in seconds (the machine is shared: wall time
/// includes other processes' load, this does not).
pub fn thread_cpu_s() -> f64 {
    crate::os::thread_cpu_s()
}

fn read_range(path: &str, from: u64, to: u64) -> Option<Vec<u8>> {
    use std::io::{Read, Seek};
    let mut f = std::fs::File::open(crate::os::name_path(path)).ok()?;
    f.seek(std::io::SeekFrom::Start(from)).ok()?;
    let mut b = vec![0u8; to.saturating_sub(from) as usize];
    f.read_exact(&mut b).ok()?;
    Some(b)
}

/// A journal cut back to its first `n` files, lookups and outputs, at a
/// point after the run's first `effects` external effects.
/// `checked`: the lookup directories' signatures taken just before the
/// compile checked the journal's lookups (`Session::dirs_checked`).
fn truncate_journal(
    j: &ReadLog,
    n: (usize, usize, usize),
    effects: usize,
    checked: &[(String, StatSig)],
) -> ReadLog {
    let mut out = ReadLog::keeping_content();
    out.files = j.files[..n.0.min(j.files.len())].to_vec().into();
    out.lookups = j.lookups[..n.1.min(j.lookups.len())].to_vec().into();
    out.outputs = j.outputs[..n.2.min(j.outputs.len())].to_vec();
    out.barriers = j.barriers.clone();
    // The directory listing taken just before the run's first external
    // command (`ReadLog::scratch`) holds for the part kept when that
    // command is in it; a run from before it lists again.
    if effects > 0 {
        out.shell_before = j.shell_before.clone();
    }
    // The directories the kept lookups depend on, as they were just
    // before the compile checked the lookups against them. Not as they are
    // now (#1514): a file that appeared since would leave a signature newer
    // than the answers the journal keeps, and the next compile would take
    // the directories as unchanged and never look again. An older
    // signature only costs a recheck; a directory the check did not stat
    // gets none, which forces one.
    out.dirs = j
        .dirs
        .iter()
        .enumerate()
        .map(|(i, (d, _))| {
            // (the check went through the same list: mostly the same place)
            let at = checked.get(i).filter(|(x, _)| x == d);
            let s = at.or_else(|| checked.iter().find(|(x, _)| x == d));
            (d.clone(), s.map(|(_, s)| *s).unwrap_or_default())
        })
        .collect();
    out
}

/// The last look at every file the journal lists (`Session::changes`), for
/// the next one to ask only about what changed since (`fswatch::Asked`).
struct FilesAsked {
    asked: crate::fswatch::Asked,
    /// The files it was about, less those S₀'s key covered (`key_cover`).
    files: std::sync::Arc<Vec<std::sync::Arc<system::FileRead>>>,
    cover: (usize, Vec<String>),
    /// Those not as the journal had them, by index: asked about every time.
    stale: Vec<usize>,
}

/// So many files newer than the last look at them all (`FilesAsked`) ask
/// for another.
const FILES_ASKED_NEW: usize = 512;

/// One document's resident engine with L2-L4.
pub struct Session {
    pub g: Option<Box<Globals>>,
    first_line: Vec<u8>,
    clock: (i64, i32),
    /// The calendar day the runs took from `clock` (`host::same_day`).
    day: Option<(i32, i32, i32)>,
    s0: Option<host::S0>,
    /// The document's pages as the last complete run left them.
    pub pages: Vec<Page>,
    /// Pages shipped before each retained checkpoint.
    ck_pages: HashMap<CheckpointId, usize>,
    /// What the last complete run read.
    journal: Option<ReadLog>,
    pub opts: Options,
    /// A run stopped at its requested page (L4), with what it was doing.
    paused: Option<Paused>,
    /// The checkpoints and pages are an unfinished run's, kept by
    /// `settle_paused`, until a compile's end runs to the document's end
    /// again (`end_kept`).
    unfinished: bool,
    /// The page of the last edit (retention keeps checkpoints dense there).
    cursor: usize,
    /// Lane REOPEN: the first page whose checkpoints a run since
    /// [`Session::take_touched_from`] may have changed (a restart's page,
    /// 0 for a cold run, a restart before S₀ or an S₁ load; `usize::MAX`
    /// none): the S₁ ladder keeps the rungs up to it.
    touched_from: usize,
    /// The files found changed since [`Session::take_touched_files`]
    /// (`changes`).
    touched_files: Vec<String>,
    /// PDF file position corrections of checkpoints inherited from an old
    /// run at a convergence, applied after a restore: each convergence's
    /// (`Step`) composed into one per checkpoint (`Reloc`).
    reloc: HashMap<CheckpointId, Reloc>,
    /// `rs_seen`'s rebuild after such a restore, as the bytes it changed.
    seen_memo: SeenMemo,
    /// RECONVERGE (`reconverge_from`): what the run after a barrier takes
    /// from the run that converged before it, while `incremental` sets it
    /// up; and how many such runs are going on, one inside the other.
    recon: Option<Carry>,
    recon_depth: usize,
    /// L5: new meanings of `.aux` entries to put into a checkpoint's state
    /// after restoring it, in order (the checkpoints from `Point::AuxDone`
    /// to where a pass with a changed `.aux` restarted hold the meanings
    /// the `.aux` read gave before; `crate::readset`).
    defpatch: HashMap<CheckpointId, Vec<std::sync::Arc<crate::readset::Patch>>>,
    /// Newer work is waiting: a running pass stops at its next page or
    /// segment checkpoint (`set_preempt`).
    preempt: Option<Preempt>,
    /// `set_cancel`.
    cancel: Option<Preempt>,
    /// `set_painted`.
    painted: Option<Painted>,
    /// `set_next_key`.
    next_key: Option<NextKey>,
    /// How long the jump and the document's end take: the longest lately.
    end_takes: std::time::Duration,
    /// `set_protect_edit` (default on).
    protect_edit: bool,
    /// The pages before the restart point from which a key's run went
    /// `SETTLE_PAGES` on after the page typed on and did not converge (every
    /// later page changes): the runs from there no longer do, until one
    /// converges. They made each key wait for those pages.
    vain_from: Option<usize>,
    /// `set_focus`.
    focus: Option<(String, u64)>,
    /// `awaiting`.
    awaiting: std::rc::Rc<std::cell::Cell<bool>>,
    /// While the document is `unfinished`: what the last complete run read
    /// (`Obs::aim`: a file the unfinished one has not come to is still to
    /// be read).
    complete_reads: Option<ReadLog>,
    /// `set_on_continue`.
    on_continue: Option<std::rc::Rc<dyn Fn(usize)>>,
    /// The heartbeat every run reports to (`set_progress`).
    progress: Option<Progress>,
    /// The last incremental pass's restart point: the next edit, typed
    /// near the last, most likely restarts there (`prepare_next`).
    last_restart: Option<CheckpointId>,
    /// The edits of the last compile's first pass: where the user is typing.
    /// A later pass of that compile (an `.aux` pass from the `.aux` point)
    /// restarts far from them, and its restart point is not the next
    /// keystroke's (`prepare_next`).
    next_edits: Vec<Edit>,
    /// The last compile's first pass revalidated (`crate::revalidate`): its
    /// restart point `P0` and the restart `P2` it took instead. A keystroke
    /// in the same place restores to both, and `prepare_next` prepares the
    /// second as well (`Arena::prepare_also`).
    revalidated_to: Option<(CheckpointId, CheckpointId)>,
    /// READ-REVALIDATE's comparison held last for this `P0` and `P1`, at a
    /// read point: the next keystroke there goes on from `P2` on trust and
    /// compares once its run is complete (`owed`).
    window_held: Option<(CheckpointId, CheckpointId)>,
    /// The comparison a run that went on from `P2` on trust still owes
    /// (REVALIDATE.md §10): made when the compile's first pass is complete,
    /// before anything says so (`compare_owed`). It outlives a stopped run
    /// that is kept (`settle_paused`), and goes with one that is not.
    owed: Option<std::rc::Rc<crate::revalidate::Probe>>,
    /// The last compile stopped for newer work before it had made that
    /// comparison (`leave_owed`): the pass before it is complete, its run is
    /// the document's, and the compile is not (`is_paused`).
    owed_stopped: bool,
    /// The last run restarted at or before the window of `owed`.
    window_rerun: bool,
    /// External tools are due: no further pass before them (`set_defer`).
    defer: Option<Defer>,
    /// The pass being run (1 for the compile's first).
    pass: usize,
    /// Files a paused run was writing when a new compile arrived, which the
    /// run read before (the `.aux`): the next pass takes them as its run
    /// read them (`settle_paused`), not as the unfinished run left them.
    fixed_inputs: Vec<String>,
    /// Alongside `fixed_inputs`: the files that run wrote (`out_key`s).
    /// A lookup of one that found nothing then -- the `.aux` of a first
    /// compile, which `\document` looks for before the run writes it -- is
    /// taken as that run made it, not as finding the unfinished output; the
    /// pass after it sees the change (`dirty`).
    fixed_created: Vec<String>,
    /// What the first pass of the compiles since the last complete one
    /// found of the files their passes rewrite: the directory as the last
    /// complete compile left them (`CompileBase`; taken before a compile's
    /// second pass, kept while compiles are stopped, dropped once one is
    /// complete).
    compile_base: Option<CompileBase>,
    /// After a stopped compile was settled or abandoned (`compile`): the
    /// fixed inputs the kept run read otherwise than `compile_base` has
    /// them, with what it has (`None`: no file). The next pass reads them
    /// as the kept run did, so that it restarts at the edit (the pages
    /// before it are the kept run's); one before their read reads them as
    /// `compile_base` has them instead. Should that pass end the compile
    /// (a fatal error, the tools due) with any of them read as the kept
    /// run did, the compile does not end on it: one more pass restarts
    /// before their reads and reads them as `compile_base` has them
    /// (`base_force`, `more_passes`). Any other end is a pass on what the
    /// one before it wrote, which a run from scratch reaches too.
    base_redo: Vec<(String, KeptBytes)>,
    /// The pass about to run is that one more pass: it restarts before the
    /// first read of each of these and reads them as `compile_base` has
    /// them.
    base_force: Vec<(String, KeptBytes)>,
    /// The next pass is the first after a stopped compile was settled or
    /// abandoned: a file the kept run made after a lookup of it found
    /// nothing (`fixed_created`) is removed for a restart before that
    /// lookup, which then finds nothing again (`created_before`).
    stopped_base: bool,
    /// `changes` found an `.aux` where the last run found none (a first
    /// compile's next pass), and the pass about to run restarts at the
    /// anchor for it: no convergence tests (`incremental`).
    aux_appeared: bool,
    no_tests: bool,
    /// The pass about to run is one with no tests because an `.aux`
    /// appeared (`no_tests`), outside an S₁ opened from disk: the tools'
    /// follow-up, a user's compile's pass after a provisional one, or a first
    /// open's own next pass (in the app too, on Infinite Descent x2, the pass
    /// from the anchor after the tools is a compile's second). Its restore
    /// keeps the old run while that is small (`HOLD_SHARE`), so that a key
    /// typed while it runs abandons it: on Infinite Descent x2 keys during
    /// the open's next pass reached page 887 in 26 s (p50), 0.75 s with the
    /// hold, which held 167 MB of the old run's 435 MB (every 8th page's
    /// checkpoint) until the pass ended.
    hold_old: bool,
    /// The session as the running pass found it (`Before`).
    before_pass: Option<Before>,
    /// An abandoned run shipped pages from this checkpoint on, which the
    /// restored run's differ from: the next pass restarts there at the
    /// latest, so that they are shipped again (a display holds them).
    reemit_from: Option<CheckpointId>,
    /// How many pages abandoned runs shipped (0: none since a run last
    /// ended): the display holds their versions of pages up to here, so no
    /// run may converge before it has shipped them again (#2808). The
    /// convergence keeps the old run's later pages, which the host then
    /// takes as current where it last sent the abandoned run's: an undo
    /// during a long run left that run's text in the preview.
    reemit_pages: usize,
    /// `attend` runs, up to this many pages (`incr/attend.rs`), and the
    /// restart point it need not prepare again.
    attend_to: Option<usize>,
    attended: Option<CheckpointId>,
    /// Whether newer work waits, while one of its runs goes on.
    attend_newer: Option<std::rc::Rc<dyn Fn() -> bool>>,
    /// One of its runs went past the pages it was for (`Session::attend_for`).
    attend_ran_on: bool,
    /// Its last run read the caret's line on the last page it was for.
    attend_read_last: bool,
    /// The pages before the first one an abandoned run shipped, while
    /// `reemit_pages` is set: a READ-REVALIDATE jump to there or earlier
    /// ships them all again, one past it would leave some.
    reemit_after: usize,
    /// While a pass holds changes back (`held_back`): (`reemit_after`,
    /// `reemit_pages`) of the runs before it, whose pages the next pass
    /// ships again; the two fields are then the held passes' own. As one
    /// range the pages between the two places were owed too, and the pass
    /// for a letter at the first typeset every page up to the second.
    reemit_waits: (usize, usize),
    /// `arm_window`'s run from `\document`'s start: S₀, the key's cover,
    /// the pass's flag and the anchor's bookkeeping, put back when its
    /// comparison at the anchor holds.
    #[allow(clippy::type_complexity)]
    anchor_saved: Option<(
        Option<host::S0>,
        (usize, Vec<String>),
        bool,
        Option<crate::checkpoint::AnchorState>,
    )>,
    /// PREAMBLE-MIDLINE: the refill of the restart point `preamble_restart`
    /// chose, and the checkpoints such a refill left holding the old line
    /// (dropped after the run: `enforce_budget`).
    midline_refill: Option<(CheckpointId, crate::midline::Refill)>,
    stale_midline: Vec<CheckpointId>,
    /// PREAMBLE-PATCH (`PrePatch`): the first lookup of the journal whose
    /// answer changed, as `preamble_restart` found it.
    pre_bad: Option<usize>,
    /// The line of the last comparison that failed, and how many more
    /// keystrokes there skip one (a document that reads the title before
    /// `\begin{document}`'s end, as beamer's `pdftitle` does, fails them
    /// all; every [`PRE_PATCH_RETRY`]th keystroke tries again).
    pre_patch_miss: Option<(i32, u32)>,
    /// The directories the journal's lookups depend on (`Key::dirs`).
    lookup_dirs: Vec<(String, StatSig)>,
    /// The last lookup of the journal whose answer changed, as `changes`
    /// found it for this compile (the first is its restart bound).
    changed_lookup_last: Option<usize>,
    /// The line shifts of the edits `changes` found (DESIGN.md §5.3 rule
    /// (c), `crate::lineshift`), for the run it starts.
    line_shifts: Vec<crate::lineshift::Pending>,
    /// The lookup directories' signatures, taken just before the last
    /// `changes` checked the journal's lookups (`dirs_seen`), and those of
    /// the check that started the current pass (`dirs_checked`, which
    /// `truncate_journal` gives the run's journal).
    dirs_seen: Vec<(String, StatSig)>,
    /// What taking `dirs_seen` asked, where `lookup_dirs` were as recorded.
    dirs_asked: Option<crate::fswatch::Asked>,
    files_asked: Option<FilesAsked>,
    dirs_checked: Vec<(String, StatSig)>,
    /// What S₀'s key covers of the journal: the files read before S₀,
    /// less the input files open there.
    key_cover: (usize, Vec<String>),
    /// The job's command line (to set the process up for it again after a
    /// warm-up, `warm_up`).
    run_options: RunOptions,
    /// Output files a settled run truncated after its restart point
    /// (`settle_paused`), with what the last complete run left in them: a
    /// later restart before that truncation puts it back (`put_back`),
    /// since the run from there may never open the file again (a run that
    /// stops on a fatal error before its first page leaves the PDF as it
    /// was). Cleared when a pass completes.
    baseline: Vec<Baseline>,
    /// The next pass runs from the format, for this reason (a new day, a
    /// stopped run that read a file a checkpoint had written out ahead).
    force_cold: Option<String>,
    /// The compile under way is the one `mem_rerun` asked for.
    mem_rerunning: bool,
    /// S₁ (lane COLD-OPEN, `host::s1`), opened from disk: its checkpoint,
    /// while the history before it is not this process's (no checkpoint
    /// between S₀ and it but a ladder's rungs, no read-set of that
    /// stretch). A pass that restarts at S₀ then runs from it with nothing
    /// of the old run kept (`compile_pass_once`), but the fill, which
    /// converges with S₁'s run. Cleared once the fills are done, by a pass
    /// from S₀ that completes or is kept (`after_run`, `settle_paused`)
    /// and by a run from the format. Where the fills are skipped
    /// (`s1_fills_skipped`: a long document) it may stay set for the whole
    /// session, so it does not say that they are still to come:
    /// `s1_fills_pending` does.
    s1_open: Option<CheckpointId>,
    /// The fills (the pages before S₁) are still to run, after the
    /// compile's passes (`s1_fill`). `s1_filling`: one is running.
    s1_fill_due: bool,
    /// Lane REOPEN-2: the open loaded the single S₁ beside a ladder none
    /// of whose rungs held (`open_s1_or`'s fallback; `loaded_s1`).
    s1_fallback_used: bool,
    /// Lane REOPEN-3: how many times a run took S₀ (`take_s0`), so that
    /// the host persists it again when one took it after the last save
    /// (`s0_taken`).
    s0_taken: u64,
    /// Lane REOPEN-3: `paused_vs_changes` found the stopped run's restart
    /// point for the change after the checkpoint it started from: it has
    /// typeset something before the change, which a settle keeps.
    paused_ahead: bool,
    /// Whether the change is far from where the stopped run started, before
    /// it or after it (`paused_vs_changes`).
    paused_far: bool,
    /// The page of the restart point the last run was given, before
    /// revalidation moved it on (a change in the same file, read in one go
    /// from there, is given the same one: not `paused_far`).
    restart_page: Option<usize>,
    /// The pass running, or stopped, follows one of its compile that was
    /// given up (`Paused::dead`): stopped, it is no run to keep, whatever
    /// it typeset (it would end there too, a page or two on), and the last
    /// good run comes back.
    after_dead: bool,
    /// ... and where it may go back to instead of being settled: its own
    /// nearer checkpoint, with what it read as the files are now and the
    /// signatures of its lookups' directories (`go_back`).
    back_to: Option<back::BackTo>,
    /// Lane REOPEN-2 (`set_kept_pages`): the host's check of the pages it
    /// kept with the stored checkpoints, asked once the open loaded them;
    /// and whether the ladder's fills do not run because it took them (in
    /// a document of `host::s1::ladder_fills_below` pages or more).
    kept_pages: Option<KeptPages>,
    s1_fills_skipped: bool,
    /// Lane REOPEN-3: the host took them (with the fills or not).
    s1_kept_shown: bool,
    /// Lane REOPEN-2: the pages and checkpoints of the stored files the
    /// open loaded (`loaded_s1`; the fills do not clear it).
    s1_loaded: Vec<(usize, CheckpointId)>,
    s1_filling: bool,
    /// Lane REOPEN (an S₁ ladder, `host::s1::File::extends`): the rungs
    /// opened from disk, in page order (the last is `s1_open`), kept by
    /// retention while `s1_open` is set; and the fills still to run, each
    /// as the checkpoint it restarts at and the one it converges with
    /// (`None`: any). Two at most: from the rung before the viewport to the
    /// last rung, then from S₀ to that rung. A single S₁'s: from S₀ to it.
    s1_rungs: Vec<CheckpointId>,
    s1_segments: Vec<(CheckpointId, Option<CheckpointId>)>,
    /// The fill being run or stopped (put back in `s1_segments` when it is
    /// abandoned), and the old checkpoint it converges with (`None`: any).
    s1_fill_seg: Option<(CheckpointId, Option<CheckpointId>)>,
    fill_target: Option<CheckpointId>,
    /// The restart point of the pass being run (`None`: from the format).
    pass_restart: Option<CheckpointId>,
    /// `set_user_edit`: the next compile is the user's (an edit, not the
    /// tools' follow-up).
    user_edit: bool,
    /// `set_on_provisional` (`None`: no provisional pass is run).
    on_provisional: Option<OnProvisional>,
    /// The running compile's first pass left changes to the pass after it
    /// (`hold_back`), which is therefore due whatever the first one wrote.
    held_back: bool,
    /// The checkpoint such a pass goes on from (`near_edit`): from one before
    /// it, it could read what it is to leave out.
    held_from: Option<CheckpointId>,
    /// The compile's first pass is to take the last run's own outputs as
    /// fixed inputs and is provisional if they changed (`compile`).
    provisional_due: bool,
    /// The compile's first pass is provisional.
    provisional: bool,
    /// `changes` passed over a fixed input that differs from what the run
    /// read, or kept a lookup's stale answer (`fixed_created`).
    fixed_changed: bool,
    /// `reemit_from` held back from a provisional first pass (which
    /// restarts at the edit) for the passes after it, which take up the
    /// changed outputs from before it anyway.
    reemit_later: Option<CheckpointId>,
    /// The fixed inputs before `compile` added the last run's own outputs
    /// for a provisional pass: put back when they turn out unchanged, so
    /// that a compile after a converged run is as it was.
    fixed_before: Option<(Vec<String>, Vec<String>)>,
    /// The pass being run is a user's compile's first (`set_user_edit`),
    /// not background work (a later pass, the tools' follow-up).
    pass_user: bool,
    /// The pages before S₁ and in the run it was taken from, when the last
    /// open used it (the host's page count and stale pages).
    pub s1_info: Option<(usize, usize)>,
}

/// An output file as the last complete run left it, which a paused run
/// (kept by `Session::settle_paused`) truncated: at its `at`th output open
/// (`system::opens_len`).
struct Baseline {
    path: String,
    at: usize,
    /// `None`: the file did not exist (a run from scratch created it).
    bytes: Option<std::sync::Arc<Vec<u8>>>,
}

struct Paused {
    report: Report,
    t0: Instant,
    /// The run cannot be the document's: it ran on without end and was left
    /// in the middle of a command (`checkpoint::Layer::given_up`), it was to
    /// be made again as newer work came (`gives_way`), or TeX gave it up
    /// (`fatal_error_stop`; its report does not say `paused`). It is over, and
    /// never gone on with. It is kept beside the run it was replacing as a
    /// stopped one is, so that the next compile goes on from that run: its
    /// later pages, its checkpoints and its `.aux`.
    dead: bool,
}

/// What a pass changes in the session before it completes (`changes`
/// updates the journal, an L5 restart attaches patches): put back when a
/// paused pass is abandoned (`Session::abandon_paused`).
struct Before {
    /// The pass restarted before S₀ (`preamble_restart`): the old run's S₀
    /// is not the session's any more, so the pass is settled rather than
    /// abandoned (`abandon_paused`).
    s0_retaken: bool,
    journal: Option<ReadLog>,
    defpatch: HashMap<CheckpointId, Vec<std::sync::Arc<crate::readset::Patch>>>,
    cursor: usize,
    aux_done: Option<CheckpointId>,
    aux_close_rs: Option<usize>,
    /// The `.aux` point as the pass found it (a pass from the arm point
    /// moves it: `checkpoint::Layer::arm_point`).
    aux_point: (Option<CheckpointId>, Option<String>, bool, bool),
    /// `Session::s1_open` as the pass found it.
    s1_open: Option<CheckpointId>,
    /// `Session::owed` as the pass found it.
    owed: Option<std::rc::Rc<crate::revalidate::Probe>>,
    /// How the old run ended (`FATAL_ERROR_STOP`).
    history: i32,
}

impl Session {
    pub fn new(o: RunOptions, clock: Option<(i64, i32)>, opts: Options) -> Session {
        let clock = clock.or_else(host::pin_clock_from_env).unwrap_or_else(|| {
            let d = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            (d.as_secs() as i64, d.subsec_micros() as i32)
        });
        crate::pdftex::utils::pin_clock(Some(clock));
        let first_line = host::first_line_of(&o);
        system::configure(o.clone());
        system::capture_terminal(true);
        crate::diag::set_enabled(opts.diagnostics);
        crate::pdftex::writet1::set_cache_limit(opts.t1_cache);
        crate::fmtimage::set_allowed(opts.fmt_image);
        crate::diag::reset();
        crate::pdftex::set_preview(opts.preview);
        // a fatal run's PDF is set aside, not lost (system::remove_output)
        system::set_keep_removed(true);
        Session {
            run_options: o,
            g: None,
            first_line,
            clock,
            day: crate::pdftex::utils::calendar_day(clock.0),
            s0: None,
            pages: vec![],
            ck_pages: HashMap::new(),
            journal: None,
            opts,
            paused: None,
            unfinished: false,
            cursor: 0,
            touched_from: 0,
            touched_files: vec![],
            reloc: HashMap::new(),
            seen_memo: SeenMemo::default(),
            recon: None,
            recon_depth: 0,
            defpatch: HashMap::new(),
            preempt: None,
            cancel: None,
            painted: None,
            next_key: None,
            end_takes: std::time::Duration::from_millis(30),
            protect_edit: true,
            vain_from: None,
            focus: None,
            awaiting: Default::default(),
            complete_reads: None,
            on_continue: None,
            progress: None,
            last_restart: None,
            next_edits: vec![],
            revalidated_to: None,
            window_held: None,
            owed: None,
            owed_stopped: false,
            window_rerun: false,
            defer: None,
            pass: 1,
            fixed_inputs: vec![],
            fixed_created: vec![],
            compile_base: None,
            base_redo: vec![],
            base_force: vec![],
            stopped_base: false,
            user_edit: false,
            on_provisional: None,
            provisional_due: false,
            held_back: false,
            held_from: None,
            provisional: false,
            fixed_changed: false,
            reemit_later: None,
            fixed_before: None,
            pass_user: false,
            aux_appeared: false,
            no_tests: false,
            hold_old: false,
            before_pass: None,
            reemit_from: None,
            reemit_pages: 0,
            attend_to: None,
            attended: None,
            attend_newer: None,
            attend_ran_on: false,
            attend_read_last: false,
            reemit_after: 0,
            reemit_waits: (0, 0),
            anchor_saved: None,
            midline_refill: None,
            stale_midline: vec![],
            pre_bad: None,
            pre_patch_miss: None,
            lookup_dirs: vec![],
            changed_lookup_last: None,
            line_shifts: vec![],
            dirs_seen: vec![],
            dirs_asked: None,
            files_asked: None,
            dirs_checked: vec![],
            key_cover: (0, vec![]),
            baseline: vec![],
            force_cold: None,
            mem_rerunning: false,
            s1_open: None,
            s1_fill_due: false,
            s1_fallback_used: false,
            s0_taken: 0,
            paused_ahead: false,
            paused_far: false,
            restart_page: None,
            after_dead: false,
            back_to: None,
            kept_pages: None,
            s1_fills_skipped: false,
            s1_kept_shown: false,
            s1_loaded: Vec::new(),
            s1_filling: false,
            s1_rungs: vec![],
            s1_segments: vec![],
            s1_fill_seg: None,
            fill_target: None,
            pass_restart: None,
            s1_info: None,
        }
    }

    pub fn terminal(&self) -> Vec<u8> {
        system::terminal_bytes()
    }

    /// The diagnostics side channel's notes of the compile (the whole
    /// document's, as a run from scratch has them).
    pub fn notes(&self) -> Vec<std::sync::Arc<crate::diag::Note>> {
        crate::diag::notes()
    }

    /// What the last complete run read: its files and lookups (the host's
    /// external tools find the `.bbl` files a document asks for here,
    /// `crate::host::external`).
    pub fn journal(&self) -> Option<&ReadLog> {
        self.journal.as_ref()
    }

    /// Persist S₀ (DESIGN.md §5.1) to `path`: (bytes, bytes on disk).
    pub fn save_s0(&mut self, path: &str) -> Result<(u64, u64), String> {
        self.prepare_s0()?.write(path, &|| false)
    }

    /// Lane REOPEN-3: a count that changes whenever a run takes S₀ again
    /// (a run from the format; the `.aux` point becoming the anchor once
    /// the `.aux` is there, as after a first open with tools; a restart in
    /// the preamble) or its key takes a file's new length (an edit that
    /// changed the `.aux`): the stored S₀ is this session's only if it was saved
    /// since (an S₀ opened from disk is the stored one). S₁ is taken over
    /// the stored S₀, and refused over another ("the stored S0 is
    /// another").
    pub fn s0_taken(&self) -> u64 {
        self.s0_taken
    }

    /// S₀ taken out of the engine, to be written by another thread
    /// (`host::s0write`).
    pub fn prepare_s0(&mut self) -> Result<host::S0Image, String> {
        let s0 = self.s0.as_ref().ok_or("no S0 to save")?;
        let (id, key) = (s0.id, s0.key.clone());
        // (PREAMBLE-PATCH: its state lacks meanings a restore puts in)
        if self.defpatch.get(&id).is_some_and(|v| !v.is_empty()) {
            return Err("S0 holds meanings a restore patches in".into());
        }
        // (an S₀ opened from disk has no page before it: a document whose
        // preamble shipped one is not saved)
        if self.ck_pages.get(&id).is_some_and(|&n| n > 0) {
            return Err("pages were shipped before S0".into());
        }
        let g = self.g.as_mut().ok_or("no engine")?;
        host::prepare_s0(g, id, &key)
    }

    /// Warm the process up before a document is opened (DESIGN.md §1.2's
    /// reopen target): compile a one-page document in `dir`, which starts
    /// kpathsea (texmf.cnf, the `ls-R` databases) and parses the font map
    /// once for the process (`mapfile::MapCache`), then set the process up
    /// for this session's job again. Returns the seconds it took.
    pub fn warm_up(&mut self, dir: &str) -> Result<f64, String> {
        system::missfont_run_starts();
        let t = Instant::now();
        let here = std::env::current_dir().map_err(|e| e.to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| format!("{dir}: {e}"))?;
        std::fs::write(
            format!("{dir}/flashtex-warm.tex"),
            "\\documentclass{article}\\begin{document}Warm.\\end{document}\n",
        )
        .map_err(|e| format!("{dir}: {e}"))?;
        std::env::set_current_dir(dir).map_err(|e| format!("{dir}: {e}"))?;
        let mut o = self.run_options.clone();
        o.args = vec!["flashtex-warm.tex".into()];
        let mut w = Session::new(o, Some(self.clock), self.opts.clone());
        let r = w.compile(None).map(|_| ());
        drop(w);
        std::env::set_current_dir(&here).map_err(|e| e.to_string())?;
        system::configure(self.run_options.clone());
        crate::pdftex::utils::pin_clock(Some(self.clock));
        system::truncate_terminal(0);
        crate::diag::reset();
        self.g = None;
        self.s0 = None;
        r?;
        Ok(t.elapsed().as_secs_f64())
    }

    /// Open a persisted S₀ (`save_s0`, in this or another process) and run
    /// the body from it, stopping once page `stop_at` is shipped (L4; the
    /// rest with `finish`). `Err` if the file does not fit or its key no
    /// longer holds: the caller compiles instead.
    pub fn open_s0(&mut self, path: &str, stop_at: Option<usize>) -> Result<Report, String> {
        self.open_s1(path, None, stop_at)
    }

    /// [`open_s1`](Self::open_s1) from one stored S₁.
    pub fn open_s1_file(
        &mut self,
        path: &str,
        s1: Option<Result<host::s1::File, String>>,
        stop_at: Option<usize>,
    ) -> Result<Report, String> {
        self.open_s1(path, s1.map(|r| r.map(|f| vec![f])), stop_at)
    }

    /// [`open_s0`](Self::open_s0), then S₁ (`host::s1`, saved by
    /// `prepare_s1` in this or another process) from `s1` if it is there,
    /// holds and is before the viewport `stop_at`: the run goes on from S₁,
    /// and the pages before it are filled from S₀ once the compile's passes
    /// are done (`s1_fill`). Without S₁ (`Report::s1_error` says why), as
    /// `open_s0`. `s1` is the stored file as `host::s1::File::read` read it.
    ///
    /// Lane REOPEN: `s1` may be a ladder, several rungs of one run in page
    /// order (`host::s1::File::extends`), each checked as S₁ is. They are
    /// loaded in turn over S₀, each checkpointed, as the old run's page
    /// checkpoints; the run goes on from the last, wherever the viewport is.
    /// At most two fills ship the pages before it: from the rung before the
    /// viewport to the last rung, then from S₀ to that rung. They are
    /// skipped where the host kept those pages and the document is long
    /// (`host::s1::ladder_fills_below`). An edit restarts at the rung before
    /// it and converges with a later one.
    pub fn open_s1(
        &mut self,
        path: &str,
        s1: Option<Result<Vec<host::s1::File>, String>>,
        stop_at: Option<usize>,
    ) -> Result<Report, String> {
        self.open_s1_or(path, s1, None, stop_at)
    }

    /// [`open_s1`](Self::open_s1) from a stored ladder (`s1`), with the
    /// single S₁ stored beside it at `fallback`: when no rung holds (or
    /// none could be read), the reopen goes on from that S₁ if it holds,
    /// as without a ladder, not from S₀ (review of #2890: an S₁ written
    /// while the ladder was off, beside stale rungs).
    pub fn open_s1_or(
        &mut self,
        path: &str,
        s1: Option<Result<Vec<host::s1::File>, String>>,
        fallback: Option<&std::path::Path>,
        stop_at: Option<usize>,
    ) -> Result<Report, String> {
        // #2291 (Commander ruling): with `-recorder` every run is from the
        // format, with a `.fls` of its own; an open of S₀ would list only
        // the body's files, so it is refused and the caller compiles
        // (`compile_pass`: cold). Refused before S₀ is read, so nothing is
        // recorded for it.
        if self.run_options.recorder {
            return Err("-recorder: S0 is not opened, every run is cold (#2291)".into());
        }
        let _m = crate::memstat::scope(crate::memstat::tag::ENGINE);
        let t0 = Instant::now();
        let first_line = self.first_line.clone();
        let mut clock = self.clock;
        let mut day = self.day;
        // (whether the run that left S₀ or S₁ replayed is not known)
        crate::capacity::unknown_history();
        let (g, s0, orep) = host::read_s0_keeping(path, s1.is_some(), &mut |key| {
            // (a state of another day holds another `\today`: checked
            // before the clock is pinned, so a refusal leaves it as it was)
            host::same_day(key.day, host::clock_now())?;
            // (the signatures a check took once the output directory
            // settled: `host::settled`)
            host::settled::apply(&host::settled::path_for(std::path::Path::new(path)), key);
            // The session's clock is the one S₀ was taken with.
            clock = key.clock;
            day = key.day;
            crate::pdftex::utils::pin_clock(Some(key.clock));
            // (the switches, the resolver, the environment: #2058; first,
            // the cheapest, and it names what changed)
            key.check_config()?;
            // (what a host that ended while it rewrote them left)
            host::outs::mend(std::path::Path::new(path), key);
            crate::system::file_trace(|| "S0 key: check".into());
            key.check(key.clock, &first_line)?;
            crate::system::file_trace(|| "S0 key: checked".into());
            // (the format a full run loads now: `Key::check_format`)
            key.check_format()?;
            // (no checkpoint before S₀ here: a changed read at the
            // document's start refuses it, `Key::check_arm`)
            key.check_arm()
        })?;
        self.clock = clock;
        self.day = day;
        // BOX-MEMO records only in an edit's window, as after a run from the
        // format (`cold`): left unset, this thread's first run recorded every
        // registered call (the window's "anywhere", the command line's), and
        // on *Infinite Descent ×2* an open from S₁ recorded 65,000 calls.
        // A run's replays depend on what was recorded before them, so S₁'s
        // fill, replaying those, did not reach the state S₁'s writer had
        // (unreached cells allocated where it had them free: "mem[553]
        // differs outside what the walk compared") and ran to the end.
        crate::boxmemo::record_window(false);
        self.s1_open = None;
        self.s1_fill_due = false;
        self.s1_fills_skipped = false;
        self.s1_kept_shown = false;
        self.s1_info = None;
        let mut s1_error = None;
        let mut s1_ms: Vec<(&'static str, f64)> = vec![];
        let ms = |t: Instant| (t.elapsed().as_secs_f64() * 1e4).round() / 10.0;
        let mut g = g;
        let s1 = match s1 {
            Some(f) => {
                // (its reads as the run read them: before anything is
                // written, `host::s1::File::journal_reads`)
                let f = g.record_of(s0.id).and_then(|r0| {
                    let t = Instant::now();
                    let data = host::s1::s0_data_hash(path)?;
                    // (`ladder`: `f` is a stored ladder, not one S₁)
                    let pick = |f: Result<Vec<host::s1::File>, String>, ladder: bool| {
                        let fs = f?;
                        if fs.is_empty() {
                            return Err("no S1".to_string());
                        }
                        // (a ladder's run goes on from its last rung, wherever
                        // the viewport is: its fills ship the pages before. A
                        // rung that does not hold is left out: each holds or
                        // not by itself, and those kept are still one run's.
                        // Lane REOPEN-3: a ladder of one rung too, a short
                        // document's, whose pages kept with it are shown at
                        // once.)
                        let fs = if ladder {
                            let mut kept: Vec<host::s1::File> = Vec::with_capacity(fs.len());
                            let mut first_why = None;
                            for f in fs {
                                // (the first over S₀, each later one over the
                                // one before: a rung left out leaves out those
                                // stored over it)
                                let first = || match f.base {
                                    0 => Ok(()),
                                    _ => Err("a rung stored over one left out".to_string()),
                                };
                                let ok = kept.last().map_or_else(first, |p| f.extends(p)).and_then(
                                    |()| {
                                        f.check(
                                            &s0.key,
                                            data,
                                            &r0,
                                            clock,
                                            &first_line,
                                            Some(usize::MAX),
                                        )
                                    },
                                );
                                match ok {
                                    Ok(()) => kept.push(f),
                                    Err(e) => {
                                        if std::env::var_os("FLASHTEX_S1_LADDER_TRACE").is_some() {
                                            let k = f.head.pages;
                                            eprintln!("flashtex-host: rung at page {k} not loaded: {e}");
                                        }
                                        first_why.get_or_insert(e);
                                    }
                                }
                            }
                            if kept.is_empty() {
                                return Err(first_why.unwrap_or_else(|| "no rung".into()));
                            }
                            kept
                        } else {
                            fs
                        };
                        if !ladder {
                            fs[0].check(&s0.key, data, &r0, clock, &first_line, stop_at)?;
                        }
                        Ok(fs)
                    };
                    let fs = match (pick(f, fallback.is_some()), fallback) {
                        (Ok(fs), _) => fs,
                        (Err(e), Some(p)) if p.is_file() => {
                            self.s1_fallback_used = true;
                            let one = host::s1::File::read(&p.to_string_lossy()).map(|f| vec![f]);
                            pick(one, false).map_err(|e1| format!("{e}; the S1 beside it: {e1}"))?
                        }
                        (Err(e), _) => return Err(e),
                    };
                    s1_ms.push(("check", ms(t)));
                    let t = Instant::now();
                    // (each rung's reads past the one before's)
                    let mut reads = Vec::with_capacity(fs.len());
                    let mut had = 0;
                    for f in &fs {
                        let r = f.journal_reads()?;
                        let n = r.len();
                        reads.push(r.into_iter().skip(had).collect::<Vec<_>>());
                        had = n;
                    }
                    s1_ms.push(("reads", ms(t)));
                    Ok((fs, reads, fallback.is_some() && !self.s1_fallback_used))
                });
                f.map_err(|e| s1_error = Some(e)).ok()
            }
            None => None,
        };
        // The files the preamble wrote and closed, as it left them: a later
        // run (the last one before the host restarted) may have written them
        // again since, and the body reads what S₀ stands for (#1348).
        s0.key.rewrite_outputs()?;
        self.paused = None;
        self.pages.clear();
        self.ck_pages.clear();
        self.reloc.clear();
        self.seen_memo = SeenMemo::default();
        self.window_held = None;
        self.owed = None;
        // (an abandoned run's restart point is the old engine's id)
        self.reemit_from = None;
        let id = s0.id;
        let rec = g.record_of(id)?;
        // The journal from the key: what the run read before S₀, and the
        // input files open there as they are now (the key checked their
        // prefixes).
        let mut j = ReadLog::keeping_content();
        for (path, hash, stat) in &s0.key.files {
            j.push_file(FileRead {
                path: path.clone(),
                hash: *hash,
                stat: *stat,
                content: None,
                closed_at: None,
                written_before: false,
                seen: None,
                stamp: None,
                size: None,
                opens: 0,
            });
            j.mark_seen(path);
        }
        let mut open: Vec<String> = s0.key.arm.iter().map(|a| a.0.clone()).collect();
        for f in &rec.files {
            if let Stream::In { path, .. } = &f.stream {
                let err = |e: std::io::Error| format!("{path}: {e}");
                let (hash, content) = if system::keeps_content(path) {
                    let d = system::read_logical(path).map_err(err)?;
                    (hash128(&d), Some(std::sync::Arc::new(d)))
                } else {
                    (system::hash_logical(path).map_err(err)?, None)
                };
                j.push_file(FileRead {
                    path: path.clone(),
                    hash,
                    stat: StatSig::of(path).unwrap_or_default(),
                    content,
                    closed_at: None,
                    written_before: false,
                    seen: None,
                    stamp: None,
                    size: None,
                    opens: 0,
                });
                j.mark_seen(path);
                open.push(path.clone());
            }
        }
        // The reads at the document's start, after the open files' (the journal
        // checks them: `arm_window`, which has no checkpoint there now and
        // runs from the format when one changes)
        let arm_at = j.files.len();
        for (path, size, stamp, hash) in &s0.key.arm {
            // A read of the length or the time held (`Key::check_arm`): it is
            // the file as it is now that the run read, whose content the key
            // took when S₀ was (an `.aux` of an earlier pass, the same length,
            // which `changes` would take for a changed one)
            let hash = match (size, stamp) {
                (None, None) => *hash,
                _ => system::hash_logical(path).unwrap_or(*hash),
            };
            j.push_file(FileRead {
                path: path.clone(),
                hash,
                stat: StatSig::default(),
                content: None,
                closed_at: Some(u64::MAX),
                written_before: false,
                seen: None,
                stamp: *stamp,
                size: *size,
                opens: 0,
            });
            j.mark_seen(path);
        }
        if !s0.key.arm.is_empty() {
            let l = g.layer();
            l.arm_reads = Some(arm_at);
            l.arm_ck = None;
        }
        for (name, fmt, must, found) in &s0.key.lookups {
            j.push_lookup(system::Lookup {
                name: name.clone(),
                format: crate::resolver::Format::all()[*fmt as usize],
                must_exist: *must,
                found: found.clone(),
            });
        }
        j.dirs = s0.key.dirs.clone();
        // The files the preamble opened for output, closed since or still
        // open there (makeidx's `.idx`): the tools' rules, and the later
        // passes, ask what the run wrote (`external::snapshot`).
        j.outputs = s0.key.written.iter().map(|w| w.0.clone()).collect();
        for f in &rec.files {
            if let Stream::Out { path, .. } = &f.stream {
                if !j.outputs.contains(path) {
                    j.outputs.push(path.clone());
                }
            }
        }
        let counts = (j.files.len(), j.lookups.len(), j.outputs.len());
        g.set_record_reads(id, counts);
        self.key_cover = (counts.0, open);
        self.ck_pages.insert(id, 0);
        self.s0 = Some(s0);
        self.g = Some(g);
        system::record_reads_into(Some(j));
        // (what the files it truncates held, should newer work stop it)
        system::guard_every_output(true);
        let g = self.g.as_mut().unwrap();
        g.restore_discard(id)?;
        system::take_ahead_read();
        // L5: the anchor is the `.aux` point (its `.aux` open, unread): the
        // run's close of it begins the read-set
        if let Some(aux) = rec.files.iter().find_map(|f| match &f.stream {
            Stream::In { path, .. } if path.ends_with(".aux") => Some(path.clone()),
            _ => None,
        }) {
            let l = g.layer();
            l.aux_point = Some(id);
            l.aux_path = Some(aux);
            l.aux_armed = true;
        }
        self.pass_restart = Some(id);
        let mut base = 0;
        let mut s1 = s1;
        let ladder = s1.as_ref().is_some_and(|s| s.2);
        if let Some((fs, reads, _)) = s1.as_mut() {
            let t = Instant::now();
            base = self.load_s1(fs, std::mem::take(reads), ladder, stop_at)?;
            s1_ms.push(("load", ms(t)));
        }
        // (a ladder: the viewport is shipped by its fill, `s1_segments`)
        let stop_at = if ladder { None } else { stop_at };
        let mut obs = self.observer(t0, base, stop_at);
        obs.preempt = self.preempt.clone();
        obs.cancel = self.cancel.clone();
        obs.painted = self.painted.clone();
        let g = self.g.as_mut().unwrap();
        g.checkpoint_every_shipout(true);
        g.layer().timed_s = self.opts.timed_s;
        g.layer().timed_at_objects = false;
        g.checkpoint_segments(self.opts.segment_s);
        g.layer().preamble_line_s = self.opts.preamble_line_s;
        g.layer().segment_hold = self.opts.segment_hold;
        g.layer().before_edited.clear();
        g.layer().observer = Some(Box::new(obs));
        let status = g.resume_to_end().inspect_err(|_| {
            system::record_reads_into(None);
        })?;
        let mut rep = Report {
            mode: "open".into(),
            restore_s: orep.total_s,
            find_s: orep.config_s,
            s1_kept_pages: self.s1_kept_shown.then_some(base),
            s1_pages: s1.as_ref().map(|_| base),
            s1_error,
            s1_ms,
            ..Report::default()
        };
        self.after_run(t0, status, &mut rep)?;
        // (from S₁, whose record may carry the mark: lane REVIEW)
        if !rep.paused && crate::pdftex::take_garbage_read() {
            return self.garbage_redo(t0, stop_at);
        }
        // The passes after it, as `compile` runs them: a document closed in
        // the middle of a run left a `.toc` or `.aux` this run read and
        // wrote again (lane reopen-fix; a run stopped at its viewport has
        // them from `finish`). And a ladder's fills, the pages before its
        // last rung.
        if !rep.paused {
            rep.passes = 1;
            rep.pass_modes.push(rep.mode.clone());
            self.more_passes(t0, &mut rep)?;
        }
        if let Some(again) = self.mem_rerun(&rep, stop_at) {
            return again;
        }
        Ok(rep)
    }

    /// Put S₁ (`f`, checked) on top of S₀, just restored (`open_s1`): its
    /// state through the write barrier, its host state, the journal's
    /// reads up to it, its page frames; then take its checkpoint. Returns
    /// the pages before it.
    fn load_s1(
        &mut self,
        fs: &[host::s1::File],
        reads: Vec<Vec<FileRead>>,
        ladder: bool,
        stop_at: Option<usize>,
    ) -> Result<usize, String> {
        // (lane REOPEN-2: the stored files hold the states loaded, which
        // a save keeps until a run reaches them: `loaded_s1`)
        self.touched_from = usize::MAX;
        self.touched_files.clear();
        let s0 = self.s0.as_ref().map(|s| s.id).ok_or("no S0")?;
        let last = fs.len().checked_sub(1).ok_or("no S1")?;
        let mut rungs: Vec<(CheckpointId, usize)> = Vec::with_capacity(fs.len());
        for (i, (f, reads)) in fs.iter().zip(reads).enumerate() {
            let g = self.g.as_mut().ok_or("no engine")?;
            // (the PDF cut at the last rung's length only: the old run's
            // bytes after an earlier rung's are the later rungs')
            if !ladder {
                f.load_into_with(g, s0, true)?;
            } else {
                host::s1::File::load_chain(&fs[..=i], g, s0, i == last)?;
            }
            let (pieces, overrides) = f.head.reloc.clone();
            if !pieces.is_empty() || !overrides.is_empty() {
                let r = Reloc {
                    pieces,
                    overrides: overrides
                        .into_iter()
                        .map(|(o, a, b)| (o as usize, a, b))
                        .collect(),
                    count: 1,
                    ..Reloc::default()
                };
                r.apply_positions(g);
            }
            // (a ladder's rung: the old run's line journals between the rung
            // before and it, which its checkpoint's record takes now: the
            // convergence rules read what the old run read and touched
            // after a convergence point there, `host::s1::Input::lines`.
            // Loading put none in: `restore_ext` cleared them)
            if ladder {
                let l = &f.head.rec.lines;
                for r in &l.here {
                    crate::lineshift::journal_push(r.clone());
                }
                crate::lineshift::renote(&l.objs);
            }
            let mut j = system::record_reads_into(None).ok_or("no journal")?;
            f.extend_journal_after(&mut j, reads, i.checked_sub(1).map(|k| &fs[k]));
            system::record_reads_into(Some(j));
            // (the `.aux` was read before S₁: no read-set begins in this run)
            g.layer().aux_armed = false;
            let id = g.checkpoint()?;
            let n = f.head.pages as usize;
            self.ck_pages.insert(id, n);
            rungs.push((id, n));
        }
        let f = &fs[last];
        let (id, n) = rungs[last];
        // (lane fuzz-4: the forms the old run wrote before it, which this
        // process never builds)
        if let Some(g) = self.g.as_ref() {
            g.dl_keep_s1_forms(&f.head.forms);
        }
        self.pages = f
            .head
            .frames
            .iter()
            .map(|&(frame, frame_len)| Page {
                lists: None,
                ckpt: None,
                frame,
                frame_len,
            })
            .collect();
        for &(c, k) in &rungs {
            self.pages[k - 1].ckpt = Some(c);
        }
        // The fills: from the rung before the viewport (page `stop_at - 1`;
        // S₀ before the first) to the last rung, then from S₀ to that rung,
        // each converging with its end only (every fill re-runs the
        // document's end when it converges: two in all, as a single S₁'s
        // one). An edit before they are done converges with any rung.
        let v = stop_at.map_or(0, |s| s.saturating_sub(1));
        let from = rungs[..last]
            .iter()
            .rev()
            .find(|&&(_, k)| k <= v)
            .map(|&(c, _)| c);
        self.s1_segments = match from {
            Some(r) => vec![(r, Some(id)), (s0, Some(r))],
            None => vec![(s0, Some(id))],
        };
        self.s1_rungs = rungs.iter().map(|r| r.0).collect();
        self.s1_loaded = rungs.iter().map(|&(c, k)| (k, c)).collect();
        self.s1_fill_seg = None;
        self.s1_open = Some(id);
        self.s1_fill_due = true;
        // (lane REOPEN-2: the host sent the pages before the last rung as
        // it kept them with this run: no fill ships them again. The rungs
        // stay checkpoints, which an edit restarts at and converges with,
        // as during the fills)
        let frames = host::pages::frames_hash(
            &self.pages[..n]
                .iter()
                .map(|p| (p.frame, p.frame_len))
                .collect::<Vec<_>>(),
        );
        // (lane REOPEN-3: a short document's fills run all the same, the
        // pages shown: they cost what a single S₁'s fill does and leave a
        // page checkpoint at every page, which the first keystroke restarts
        // at, `host::s1::LADDER_FILLS_BELOW`; a page they ship as it was
        // kept is not sent again)
        if let (Some(mut k), Some(g)) = (self.kept_pages.take(), self.g.as_deref_mut()) {
            self.s1_kept_shown = ladder && k(n, frames, g);
            if self.s1_kept_shown && f.head.total as usize >= host::s1::ladder_fills_below() {
                self.s1_segments.clear();
                self.s1_fill_due = false;
                self.s1_fills_skipped = true;
            }
        }
        self.s1_info = Some((n, f.head.total as usize));
        self.pass_restart = Some(id);
        Ok(n)
    }

    /// S₁ (lane COLD-OPEN, `host::s1`) for a reopen at page `viewport`
    /// (0-based), taken out of the engine to be written by another thread
    /// (`host::s0write`): the newest page checkpoint of the last complete
    /// run at least [`S1_MARGIN`] pages before it, and [`S1_MIN_PAGES`]
    /// after the start, that a full run provably reaches with what is on
    /// disk (see `host::s1`), with the pages before it. `s0_file` is the
    /// stored S₀ it extends. `Err` says why there is none.
    /// With its page checkpoint and the font map table it names
    /// (`host::s1::MapTable`, stored by the caller).
    pub fn prepare_s1(
        &mut self,
        viewport: usize,
        s0_file: &str,
        stop: &dyn Fn() -> bool,
    ) -> Result<(usize, CheckpointId, host::S0Image, host::s1::MapTable), String> {
        self.prepare_s1_over(viewport, s0_file, None, false, stop)
            .map(|(k, id, img, _, map)| (k, id, img, map))
    }

    /// Lane REOPEN-2: the page count and checkpoint
    /// [`prepare_s1`](Self::prepare_s1) would take for `viewport`, without
    /// taking it (`Err`: why there is none), so that an idle save can keep
    /// the S₁ it stored when that is the one.
    pub fn s1_target(&mut self, viewport: usize) -> Result<(usize, CheckpointId), String> {
        self.s1_candidate(viewport, None, false)
            .map(|(k, id, _, _)| (k, id))
    }

    /// [`prepare_s1`](Self::prepare_s1), stored over the ladder's rung
    /// `base` (lane REOPEN: its checkpoint, pages and header as encoded)
    /// when given; with S₁'s checkpoint and header as encoded, hashed.
    #[allow(clippy::type_complexity)]
    fn prepare_s1_over(
        &mut self,
        viewport: usize,
        s0_file: &str,
        base: Option<(CheckpointId, usize, &[u8], bool)>,
        rung: bool,
        stop: &dyn Fn() -> bool,
    ) -> Result<
        (
            usize,
            CheckpointId,
            host::S0Image,
            (Vec<u8>, [u64; 2]),
            host::s1::MapTable,
        ),
        String,
    > {
        let (k, id, reloc, lines) = self.s1_candidate(viewport, base.map(|b| b.0), rung)?;
        let (s0_id, s0_key) = match self.s0.as_ref() {
            Some(s) => (s.id, s.key.clone()),
            None => return Err("no S0".into()),
        };
        let g = self.g.as_mut().ok_or("no engine")?;
        let journal = self.journal.as_ref().ok_or("no journal")?;
        let input = host::s1::Input {
            s0_id,
            s0_key: &s0_key,
            s0_file,
            id,
            pages: k,
            total: self.pages.len(),
            frames: self.pages[..k]
                .iter()
                .map(|p| (p.frame, p.frame_len))
                .collect(),
            journal,
            reloc,
            clock: self.clock,
            first_line: &self.first_line,
            base: base.map(|(id, pages, head, side_over)| host::s1::RungBase {
                id,
                pages,
                head,
                side_over,
            }),
            lines,
        };
        // (a refusal holds for every earlier checkpoint too)
        host::s1::prepare_with_head(g, input, stop).map(|(img, hb, map)| (k, id, img, hb, map))
    }

    /// The page checkpoint [`prepare_s1_over`](Self::prepare_s1_over) takes
    /// (over the rung whose checkpoint is `base`), with its corrections and,
    /// for a rung, its interval's line journals.
    #[allow(clippy::type_complexity)]
    fn s1_candidate(
        &mut self,
        viewport: usize,
        base: Option<CheckpointId>,
        rung: bool,
    ) -> Result<
        (
            usize,
            CheckpointId,
            host::s1::RelocParts,
            Option<crate::lineshift::Rec>,
        ),
        String,
    > {
        if self.is_paused() {
            return Err("a run is stopped".into());
        }
        // (lane REOPEN-2: a ladder whose kept pages the host sent runs no
        // fills, so its history before the last rung stays the old run's,
        // which its rungs hold: a page checkpoint after them is this
        // process's run from one of them, its state whole in the arena, its
        // reads, frames and line journals the loaded rungs' and the run's)
        if self.s1_open.is_some() && !self.s1_fills_skipped {
            return Err("the history before the stored S1 is not complete yet".into());
        }
        if self.force_cold.is_some()
            || !self.baseline.is_empty()
            || !self.fixed_inputs.is_empty()
            || !self.fixed_created.is_empty()
        {
            return Err("the last run is not complete".into());
        }
        let want = viewport.saturating_sub(S1_MARGIN);
        if want < S1_MIN_PAGES {
            return Err("the viewport is near the start".into());
        }
        // The run's `.aux` is the one it read, and nothing it read changed.
        if self.dirty().is_some() {
            return Err("the last run's inputs changed".into());
        }
        let s0_id = match self.s0.as_ref() {
            Some(s) => s.id,
            None => return Err("no S0".into()),
        };
        let g = self.g.as_mut().ok_or("no engine")?;
        if g.has_pending() {
            return Err("a restore is pending".into());
        }
        g.arena.materialize();
        let ids = g.checkpoints();
        let pos = |id: CheckpointId| ids.iter().position(|&i| i == id);
        // (after the `.aux` read: past its end where the session knows it,
        // and with no `.aux` open for input; before the last page, which
        // `\end{document}`'s re-read of the `.aux` may follow)
        let aux = g.layer().aux_done.and_then(pos);
        let mut why = "no page checkpoint before the viewport".to_string();
        // (each candidate skipped says why, the last one tried wins: what
        // DONE's `s1_save` shows)
        let mut kept = 0;
        let mut s0_rec = None;
        for k in (S1_MIN_PAGES..=want.min(self.pages.len().saturating_sub(1))).rev() {
            let Some(id) = self.pages[k - 1].ckpt else {
                continue;
            };
            kept += 1;
            if pos(id).is_none_or(|p| aux.is_some_and(|a| p <= a)) {
                why = format!("page {k}'s checkpoint is before the end of the .aux read");
                continue;
            }
            if self.ck_pages.get(&id) != Some(&k) {
                why = format!("page {k}'s checkpoint has another page count");
                continue;
            }
            let rec = g.record_of(id).ok();
            let reading_aux = rec.as_ref().is_some_and(|r| {
                r.files
                    .iter()
                    .any(|f| matches!(&f.stream, Stream::In { path, .. } if path.ends_with(".aux")))
            });
            if reading_aux {
                why = "an .aux is being read there".into();
                continue;
            }
            // (an image read and not yet written: a reopen refuses it)
            if s0_rec.is_none() {
                s0_rec = Some(g.record_of(s0_id));
            }
            if let (Some(r), Some(Ok(r0))) = (&rec, &s0_rec) {
                if let Err(e) = host::s1::images_held(r, r0) {
                    why = format!("page {k}'s checkpoint: {e}");
                    continue;
                }
            }
            if self.stale_midline.contains(&id) {
                why = format!("page {k}'s checkpoint holds a line read again");
                continue;
            }
            if !g.restorable(id) {
                why = format!(
                    "page {k}'s checkpoint is not restorable ({})",
                    g.unrestorable_why(id).unwrap_or_default()
                );
                continue;
            }
            // (L5: a state that lacks meanings its restores patch in)
            if self.defpatch.get(&id).is_some_and(|v| !v.is_empty()) {
                why = "it holds meanings a restore patches in".into();
                continue;
            }
            let reloc = match self.reloc.get(&id) {
                None => (vec![], vec![]),
                Some(r) if r.lines.is_empty() && r.rest.is_empty() => (
                    r.pieces.clone(),
                    r.overrides
                        .iter()
                        .map(|&(o, a, b)| (o as u64, a, b))
                        .collect(),
                ),
                Some(_) => {
                    why = "its corrections move lines".into();
                    continue;
                }
            };
            // (a ladder's rung: its whole interval's line journals, from
            // the rung before or S₀, `host::s1::Input::lines`)
            let lines = match rung {
                true => match g.lines_between(base.unwrap_or(s0_id), id) {
                    Some(l) => Some(l),
                    None => {
                        why = format!(
                            "page {k}'s checkpoint has no line journals since the rung before"
                        );
                        continue;
                    }
                },
                false => None,
            };
            return Ok((k, id, reloc, lines));
        }
        if kept == 0 {
            why = format!(
                "no page checkpoint of pages {S1_MIN_PAGES}..={want} is retained ({} pages)",
                self.pages.len()
            );
        }
        Err(why)
    }

    /// S₀'s key checked again, the host idle (`Key::check_refresh`): the
    /// key, when every signature it now holds is settled (not racy), for a
    /// reopen (`host::settled`); `None` while one is racy (the output
    /// directory changed within the racy window: ask again later). `Err`:
    /// nothing to store (no S₀, a run stopped, or the key no longer holds,
    /// which the next compile finds).
    pub fn refresh_s0_key(&mut self) -> Result<Option<host::Key>, String> {
        if self.is_paused() {
            return Err("a run is stopped".into());
        }
        let (clock, first_line) = (self.clock, self.first_line.clone());
        let s0 = self.s0.as_mut().ok_or("no S0")?;
        s0.key.check_refresh(clock, &first_line)?;
        Ok(host::settled::settled(&s0.key).then(|| s0.key.clone()))
    }

    /// Lane REOPEN: the first page whose checkpoints a run since the last
    /// call may have changed (`usize::MAX`: none), and start again. A
    /// checkpoint at or before it, still in the run's history, holds what
    /// it held then: a restart truncates after its point, and a
    /// convergence patches (`reloc`) only those it inherits after it.
    pub fn take_touched_from(&mut self) -> usize {
        std::mem::replace(&mut self.touched_from, usize::MAX)
    }

    /// The files found changed since the last call, and start again.
    pub fn take_touched_files(&mut self) -> Vec<String> {
        std::mem::take(&mut self.touched_files)
    }

    /// Whether the run read one of `files` between S₀ and checkpoint `id`.
    /// A stored S₁ or rung is keyed by those reads, and LaTeX's `\\input`
    /// takes the file's length before it opens it: a chapter's, by all of
    /// it. An edit further down leaves the checkpoint as it was
    /// (`crate::revalidate`), but no new process knows that: stored before
    /// the edit, it is refused.
    pub fn read_since_s0(&mut self, id: CheckpointId, files: &[String]) -> bool {
        if files.is_empty() {
            return false;
        }
        let s0 = self.s0.as_ref().map(|s| s.id);
        let (Some(s0), Some(j), Some(g)) = (s0, self.journal.as_ref(), self.g.as_mut()) else {
            return true;
        };
        let mut reads = |id| g.record_of(id).map(|r| r.reads.0.min(j.files.len()));
        match (reads(s0), reads(id)) {
            (Ok(a), Ok(b)) => (j.files[a.min(b)..b].iter()).any(|f| files.contains(&f.path)),
            _ => true,
        }
    }

    /// Lane REOPEN-2: the stored S₁ or ladder rungs the open loaded, each
    /// as (pages before it, its checkpoint), in page order (empty: none).
    /// Their files hold those states until a run reaches them
    /// ([`take_touched_from`](Self::take_touched_from)).
    pub fn loaded_s1(&self) -> Vec<(usize, CheckpointId)> {
        if self.s1_fallback_used {
            return vec![];
        }
        self.s1_loaded.clone()
    }

    /// Lane REOPEN-2: the page checkpoint after page `k` (`k` pages
    /// shipped) in the run's history, if one is kept.
    pub fn page_checkpoint(&self, k: usize) -> Option<CheckpointId> {
        let id = self.pages.get(k.checked_sub(1)?)?.ckpt?;
        (self.ck_pages.get(&id) == Some(&k) && self.is_live_checkpoint(id)).then_some(id)
    }

    /// The page count of the last page checkpoint before the run first asked
    /// for the file it reads after page `k`.
    pub fn page_before_file(&mut self, k: usize) -> Option<usize> {
        let id = self.page_checkpoint(k)?;
        let rec = self.g.as_mut()?.record_of(id).ok()?;
        let path = rec.files.iter().rev().find_map(|f| match &f.stream {
            Stream::In { path, .. } => Some(path),
            _ => None,
        })?;
        let asked = (self.journal.as_ref()?.files.iter()).position(|f| f.path == *path)?;
        (1..k).rev().find(|&n| {
            let id = self.page_checkpoint(n);
            id.zip(self.g.as_mut())
                .and_then(|(id, g)| g.record(id).ok())
                .is_some_and(|r| r.reads.0 <= asked)
        })
    }

    /// Lane REOPEN: whether checkpoint `id` is in the run's history (the
    /// live chain).
    pub fn is_live_checkpoint(&self, id: CheckpointId) -> bool {
        self.g
            .as_ref()
            .is_some_and(|g| g.checkpoints().contains(&id))
    }

    /// Lane REOPEN: a rung of the S₁ ladder (`host::s1::ladder_spacing`):
    /// [`prepare_s1`](Self::prepare_s1) for the newest page checkpoint at
    /// or before page `page`, stored over the rung `base` (its checkpoint,
    /// pages and header as encoded: `None` for the first, stored over S₀;
    /// and whether its side table may be the base's
    /// (`host::s1::RungBase::side_over`)); with its checkpoint and header
    /// as encoded, hashed, for the next.
    #[allow(clippy::type_complexity)]
    pub fn prepare_rung(
        &mut self,
        page: usize,
        s0_file: &str,
        base: Option<(CheckpointId, usize, &[u8], bool)>,
        stop: &dyn Fn() -> bool,
    ) -> Result<
        (
            usize,
            CheckpointId,
            host::S0Image,
            (Vec<u8>, [u64; 2]),
            host::s1::MapTable,
        ),
        String,
    > {
        if base.is_some_and(|(_, b, _, _)| page <= b) {
            return Err(format!("page {page} is not after the rung before"));
        }
        self.prepare_s1_over(page + S1_MARGIN, s0_file, base, true, stop)
    }

    /// Memory accounting (lane P4-MEMORY; DESIGN.md §5.2's budget): the
    /// process's resident bytes, the heap by tag (`crate::memstat`, with
    /// the feature `mem-stats`), the checkpoint layer's parts
    /// (`Globals::mem_stats`) and the session's own tables.
    pub fn mem_stats(&self) -> Vec<(String, i64)> {
        let mut v: Vec<(String, i64)> = vec![];
        if let Some((now, peak)) = crate::memstat::rss() {
            v.push(("rss".into(), now as i64));
            v.push(("rss_peak".into(), peak as i64));
        }
        if let Some((now, peak, by)) = crate::memstat::heap() {
            v.push(("heap".into(), now));
            v.push(("heap_peak".into(), peak));
            for (k, b) in crate::memstat::live_by_tag() {
                v.push((format!("heap_{k}"), b));
            }
            for (k, b) in by {
                v.push((format!("heap_peak_{k}"), b));
            }
        }
        if let Some((used, held)) = crate::memstat::malloc_in_use() {
            v.push(("malloc_in_use".into(), used as i64));
            v.push(("malloc_held".into(), held as i64));
        }
        // the host allocator's own mappings (`logalloc`: large blocks and
        // their spares, which `malloc_in_use` does not count)
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            let (mapped, spare) = crate::logalloc::mapped_stats();
            v.push(("mapped_bytes".into(), mapped as i64));
            v.push(("spare_bytes".into(), spare as i64));
            for (k, n) in crate::logalloc::counters() {
                v.push((k.into(), n as i64));
            }
        }
        if let Some(g) = &self.g {
            v.extend(g.mem_stats().into_iter().map(|(k, x)| (k.to_string(), x)));
            for (name, n) in g.arena.region_residency() {
                if n >= 1 << 20 {
                    v.push((format!("res_{name}"), n as i64));
                }
            }
            v.push(("old_cache".into(), g.arena.old_cache_bytes() as i64));
        }
        v.push(("pages".into(), self.pages.len() as i64));
        v.push((
            "branch_thinned".into(),
            BRANCH_THINNED.load(std::sync::atomic::Ordering::Relaxed) as i64,
        ));
        v.push(("defpatch".into(), self.defpatch.len() as i64));
        // checkpoints with corrections, the steps composed into them, and
        // the bytes they hold
        v.push(("reloc".into(), self.reloc.len() as i64));
        v.push((
            "reloc_steps".into(),
            self.reloc.values().map(|r| r.count).sum::<usize>() as i64,
        ));
        v.push((
            "reloc_bytes".into(),
            self.reloc.values().map(|r| r.heap_bytes()).sum::<usize>() as i64,
        ));
        v
    }

    /// Take a performance mode's retention knobs (`crate::profile`) between
    /// compiles. A smaller budget or dense window thins the checkpoints at
    /// once, unless a run is paused (its next compile's end does it then).
    /// Only which checkpoints are kept changes: every one kept stays exact,
    /// and a restart from an earlier one re-runs more, to the same result.
    pub fn apply_profile(&mut self, p: &crate::profile::Profile) {
        let shrinks = p.budget < self.opts.budget || p.dense < self.opts.dense;
        self.opts.apply_profile(p);
        crate::pdftex::writet1::set_cache_limit(self.opts.t1_cache);
        crate::fmtimage::set_allowed(self.opts.fmt_image);
        if shrinks && !self.is_paused() && self.g.is_some() {
            self.enforce_budget();
        }
    }

    /// `trim_caches`, and the spare tail buffers of the restores too (Low
    /// Memory's idle trim; `checkpoint::drop_spare_tails`).
    pub fn trim_caches_deep(&mut self, stop: &dyn Fn() -> bool) -> bool {
        let done = self.trim_caches(stop);
        if done {
            crate::checkpoint::drop_spare_tails();
        }
        done
    }

    /// The host has been idle a while: drop what only speeds up the next
    /// keystrokes and costs memory (the old checkpoints' kept chunks). It
    /// ends early, with `false`, once `stop` holds: what is left goes at the
    /// next trim.
    pub fn trim_caches(&mut self, stop: &dyn Fn() -> bool) -> bool {
        // (the loaded format's image: the next run from the format loads it)
        crate::fmtimage::forget();
        if let Some(g) = self.g.as_mut() {
            g.arena.drop_old_cache();
            // (a preparation newer work stopped: its copies of the chunks)
            g.arena.drop_stopped_preparation();
            // (pages TeX cleared: `hash`'s and `font_info`'s unused parts)
            // (most of the trim: 9-16 of 11-22 ms on *Infinite Descent*)
            if g.arena.release_zero_pages_unless(stop).is_none() {
                return false;
            }
            // (the undo-log slab's pages holding no chunk in use)
            g.arena.release_free_slab();
        }
        true
    }

    /// The convergence tests' old chunks kept and rewound
    /// (`Arena::old_cache_counts`) over the engine space's life; (0, 0)
    /// before there is one.
    pub fn old_cache_counts(&self) -> (u64, u64) {
        self.g
            .as_ref()
            .map_or((0, 0), |g| g.arena.old_cache_counts())
    }

    /// While the engine waits for the next edit: work out the restore to
    /// the last compile's restart point now (`Arena::prepare_restore`), so
    /// that the next compile, if it restarts there, copies the state in
    /// instead of rewinding the logs from the document's end. `stop` ends
    /// it early (a new request). Nothing it does changes what the engine
    /// computes; a restore elsewhere, or after anything that changed the
    /// checkpoints, does not use it.
    pub fn prepare_next(&mut self, stop: &mut dyn FnMut() -> bool) -> bool {
        let _m = crate::memstat::scope(crate::memstat::tag::PREPARE);
        // (the hosts change the working directory only between compiles)
        let _cwd = crate::os::cwd_scope();
        if self.is_paused() {
            return false;
        }
        let Some(last) = self.last_restart else {
            return false;
        };
        let t = Instant::now();
        // The next keystroke, typed where the last compile's first pass's
        // edits were, restarts where those edits would now: not where a
        // later pass of that compile restarted (an `.aux` pass from the
        // `.aux` point, which left a page count change re-typesetting the
        // whole document: plain-1000 split, lane P4-SPLIT-LATENCY).
        let r = if self.next_edits.is_empty() {
            last
        } else {
            let edits = self.next_edits.clone();
            let changed: Vec<String> = edits.iter().map(|e| e.path.clone()).collect();
            self.restart_point(&edits, &changed, None).unwrap_or(last)
        };
        let Some(g) = self.g.as_mut() else {
            return false;
        };
        // A keystroke in the place the last compile revalidated restores
        // twice: to `r` for the comparison, then, the comparison holding and
        // the old run reattached, to `P2`. That restore rewound the old
        // run's future from the document's end (on Infinite Descent x2's
        // late page 400 logs, 1.2 M entries, 31 M of a key's instructions;
        // lane EDITED-PAGE). Worked out now, it copies the state in, as the
        // first does; with `P2` after `r`, in the same pass through the logs
        // (`Arena::prepare_restores`: the logs after `P2` once, not twice).
        let second = match self.revalidated_to {
            Some((p0, p2)) if p0 == r => Some(p2),
            _ => None,
        };
        // (unless it goes on from `P2` on trust: that restore alone, and the
        // one for the comparison waits for no page, `owed`)
        let (r, second) = match second {
            Some(p2) if self.window_held.is_some_and(|(p0, _)| p0 == r) => (p2, None),
            _ => (r, second),
        };
        let (ok, also) = match second {
            Some(p2) => g.arena.prepare_restores(r, p2, stop),
            None => {
                let ok = g.arena.prepare_restore(r, stop);
                g.arena.drop_also();
                (ok, false)
            }
        };
        if self.opts.debug {
            eprintln!(
                "[incr] prepared the restore to {r}: {ok}, {:.2} ms",
                t.elapsed().as_secs_f64() * 1e3
            );
            if let Some(p2) = second {
                eprintln!("[incr] prepared the second restore, to {p2}: {also}");
            }
        }
        ok
    }

    /// Stop a running pass at its next page or segment checkpoint when
    /// `p(pass, pages the run shipped)` says newer work waits (the host: a
    /// newer COMPILE is queued, or the client cancelled). The compile then
    /// returns paused with `Report::preempted`; `finish` would continue it,
    /// and the next `compile` goes on with it, keeps what it typeset or
    /// gives it up for the complete run before it (`Report::paused_how`).
    pub fn set_preempt(&mut self, p: Option<Preempt>) {
        self.preempt = p;
    }

    /// Where the user typed last: the file as the request names it and the
    /// byte in it as it is now. Newer work waits for the next compile's page
    /// there (`Obs::protect_edit`); `None`: for the first changed page.
    pub fn set_focus(&mut self, at: Option<(&str, u64)>) {
        self.focus = at.map(|(p, n)| (system::out_key(p), n));
    }

    /// Set while a protected run (`Obs::protect_edit`) is on its way to the
    /// page typed on: newer work waits for that page, so the host sends the
    /// changed pages of a superseded compile until it is out.
    pub fn awaiting(&self) -> std::rc::Rc<std::cell::Cell<bool>> {
        self.awaiting.clone()
    }

    /// Whether newer work waits for the page typed on of an incremental
    /// compile (`Obs::protect_edit`; on unless turned off). Off, a preemption
    /// stops the run at the checkpoint it is asked at, as a cancel does:
    /// the soundness driver's interleaved edits (`compile-interrupt`) stop
    /// runs anywhere, before the edited page too, which a cancel still does.
    pub fn set_protect_edit(&mut self, on: bool) {
        self.protect_edit = on;
    }

    /// The client has been sent pages it did not hold (`p()` of them): one
    /// sent once the run has read the edit counts as the page typed on
    /// (`Obs::protect_edit`), changed or not. A changed page is one that
    /// differs from the last
    /// complete run; the client may hold another (typing a letter and
    /// deleting it again returns to the complete run's text, and then no
    /// page differs from it, and the run was held for [`PROTECT_PAGES`]
    /// pages after the page the client lacked had gone out: 190 ms on the
    /// hosted M1 at Infinite Descent x2's late page, lane TYPING-50MS).
    pub fn set_painted(&mut self, p: Option<Painted>) {
        self.painted = p;
    }

    /// The user is typing: a run that converged after the edited page, and
    /// would not be over by the next key (`end_takes`), waits for that key
    /// first. No key can stop the rest for milliseconds, and the key makes it
    /// void (the jump, the document's end with the PDF's: 26 of 144 keys at a
    /// usual pace waited 8 ms on average, inf-speed's six places in the app,
    /// 2026-12-27). A run that would be over goes on: the key after a whole
    /// run costs some 15 M instructions less.
    pub fn set_next_key(&mut self, k: Option<NextKey>) {
        self.next_key = k;
    }

    /// `set_next_key`'s wait, if this run is to make one. Whether newer work
    /// waits (`stop`).
    fn wait_for_key(&mut self, stop: &mut dyn FnMut() -> bool) -> bool {
        match &self.next_key {
            Some(k) if Instant::now() + self.end_takes > k.soonest => {
                // (one slow end is forgotten after some keys)
                self.end_takes = self.end_takes * 15 / 16;
                crate::checkpoint::wait_for_hint(k.latest, &k.gone, stop)
            }
            _ => stop(),
        }
    }

    /// The client cancelled the compile (`c(pass, pages)` says so): a run
    /// protected to the page typed on (`Obs::protect_edit`) stops all
    /// the same. `set_preempt`'s callback must say so too.
    pub fn set_cancel(&mut self, c: Option<Preempt>) {
        self.cancel = c;
    }

    /// A compile found nothing new against the run a newer keystroke had
    /// stopped (typing a letter and deleting it again): that run is this
    /// compile's and goes on (`finish`). Before it does, `c(pages)` is told
    /// how many pages it has shipped: they are this compile's already, and
    /// the caller hands them over at once (the host delivers them and says
    /// they are current), instead of when the run ships its next page (lane
    /// P4-TYPING-200WPM).
    pub fn set_on_continue(&mut self, c: Option<std::rc::Rc<dyn Fn(usize)>>) {
        self.on_continue = c;
    }

    /// Lane REOPEN-2 (`host::pages`): the next open from stored checkpoints
    /// asks `k(pages, frames)` once it has loaded them, with the pages before
    /// the last one and the hash of their frames (`host::pages::frames_hash`):
    /// `true` says the host sent those pages as it kept them with that run,
    /// and a ladder's fills, which would ship them again, do not run (but in
    /// a document shorter than `host::s1::ladder_fills_below`).
    pub fn set_kept_pages(&mut self, k: Option<KeptPages>) {
        self.kept_pages = k;
    }

    /// The next compile is the user's (an edit), not background work such
    /// as the tools' follow-up (`set_on_provisional`).
    pub fn set_user_edit(&mut self, on: bool) {
        self.user_edit = on;
    }

    /// Edits before the document has converged (DESIGN.md §5.4,
    /// "provisional page"): a user's compile (`set_user_edit`) whose last
    /// complete run's own outputs changed since that run read them (the
    /// `.aux` of a first open, whose next pass, or the tools' follow-up,
    /// re-typesets from near the start) runs its first pass on those
    /// outputs as that run read them (§5.5: the previous run's `.aux` is
    /// fixed input): it restarts at the edit and ships the edited page at
    /// once, instead of after every page before it. `c()` is told before
    /// that pass ships a page: its pages are provisional, and the passes
    /// after it, which take up the changed outputs, replace them
    /// (`Report::provisional`). `None` (the default): the first pass takes
    /// up every change, as before.
    pub fn set_on_provisional(&mut self, c: Option<OnProvisional>) {
        self.on_provisional = c;
    }

    /// `a` or `b`, whichever is the earlier retained checkpoint (for
    /// `reemit_from`: an earlier restart is always sound).
    fn earlier_ck(&self, a: Option<CheckpointId>, b: Option<CheckpointId>) -> Option<CheckpointId> {
        let (a, b) = match (a, b) {
            (Some(a), Some(b)) => (a, b),
            (a, b) => return a.or(b),
        };
        let ids = self.g.as_ref().map(|g| g.checkpoints()).unwrap_or_default();
        let pos = |id: CheckpointId| ids.iter().position(|&i| i == id);
        match (pos(a), pos(b)) {
            (Some(x), Some(y)) => Some(if x <= y { a } else { b }),
            (Some(_), None) => Some(a),
            (None, Some(_)) => Some(b),
            (None, None) => Some(a),
        }
    }

    /// The stopped run is `FAR_PAGES` or more before the edit typed now
    /// (`focus`), in a file it has not come to or further on in one it has
    /// open (`Later`), and the run it was replacing has a checkpoint there
    /// that read nothing after it of what the stopped run is for: that change
    /// can wait (`hold_back`).
    fn far_before_focus(&mut self) -> bool {
        let Some((path, typed)) = self.focus.clone() else {
            return false;
        };
        let Some(g) = self.g.as_mut() else {
            return false;
        };
        let Some(o) = g
            .layer()
            .observer
            .take()
            .and_then(|o| o.into_any().downcast::<Obs>().ok())
        else {
            return false;
        };
        let (from, at, theirs) = (o.focus_from, o.pages_so_far(), o.changed.clone());
        g.layer().observer = Some(o);
        let Some(j) = self.before_pass.as_ref().and_then(|b| b.journal.as_ref()) else {
            return false;
        };
        let read = j
            .files
            .iter()
            .enumerate()
            .skip(from)
            .find(|(_, f)| f.closed_at.is_none() && system::out_key(&f.path) == path);
        // (or the file is open, and typed in further on: `Later`)
        let later = || {
            let open = j.files.iter().enumerate().take(from).rev();
            let (i, f) = open
                .filter(|(_, f)| f.closed_at.is_none())
                .find(|(_, f)| system::out_key(&f.path) == path)?;
            let now = system::known_content(&f.path)
                .or_else(|| system::read_logical(&f.path).ok().map(std::sync::Arc::new))?;
            let l = Later::find(&f.path, f.content.clone()?, now, typed as usize)?;
            Some((i, l))
        };
        let (read, later) = match (read, later) {
            (Some((read, _)), _) => (read, None),
            (None, later) => match later() {
                Some((read, l)) => (read, Some(l)),
                None => return false,
            },
        };
        // the last checkpoint before the old run opened the file (their
        // reads only grow), or read on to the edit
        let before = |r: &ExtRecord| {
            r.reads.0 <= read
                || later.as_ref().is_some_and(|l| {
                    l.offset(r)
                        .is_some_and(|o| o <= l.edit.prefix.saturating_sub(1))
                })
        };
        let ids = g.pending_ids();
        let n = ids.partition_point(|&id| g.pending_record(id).is_some_and(|r| before(&r)));
        let Some((&id, rec)) = n
            .checked_sub(1)
            .and_then(|i| ids.get(i))
            .and_then(|id| Some((id, g.pending_record(*id)?)))
        else {
            return false;
        };
        let page = self.ck_pages.get(&id).copied();
        let far = page.is_some_and(|p| p >= at + FAR_PAGES)
            && later.as_ref().is_none_or(|l| l.covers(&rec))
            && theirs
                .iter()
                .all(|p| system::out_key(p) == path || unread_after(j, &rec, p));
        if self.opts.debug {
            eprintln!(
                "[incr] the stopped run is at page {at}, the edit after page {page:?}: {}",
                if far {
                    "given up for a run there"
                } else {
                    "it goes on"
                }
            );
        }
        far
    }

    /// The user types far after a change no complete run has taken up yet
    /// (an edit of another file, or pages an abandoned run shipped,
    /// `reemit`): the first pass is for the edit typed now alone, from
    /// beside it, and provisional; the rest is left out of `edits` and
    /// `changed`, and the pass after it takes it up (`held_back`). Its
    /// journal lists the files left out as the old run read them, so that
    /// they are changed files to that pass, and to the next compile if this
    /// one is stopped. Only where the run from there reads none of them.
    ///
    /// The earlier edit may be in the file typed in now (a paper in one
    /// file): the pass is then for the text that has the later edit alone
    /// (`Later`), and the journal says that it read that one.
    ///
    /// Without it each key's run began at the earlier edit and typeset every
    /// page up to the one typed on (Infinite Descent, from page 272 to page
    /// 443: 8.3 s; the old run's pages from there on had the old text, so
    /// that it did not converge before).
    fn hold_back(
        &mut self,
        edits: &mut Vec<Edit>,
        changed: &mut Vec<String>,
        reemit: Option<CheckpointId>,
        owed: (usize, usize),
    ) -> Result<(), String> {
        let (Some(on), Some((path, _))) = (self.on_provisional.clone(), self.focus.clone()) else {
            return Ok(());
        };
        let (here, rest): (Vec<String>, Vec<String>) = changed
            .iter()
            .cloned()
            .partition(|p| system::out_key(p) == path);
        let later = self.later_edit(&here);
        if here.is_empty() || (rest.is_empty() && reemit.is_none() && later.is_none()) {
            return Ok(());
        }
        // (what the run writes itself is taken as the old run read it by
        // the fixed inputs, with their own rules)
        let own = self.journal.as_ref().map(own_outputs).unwrap_or_default();
        if rest.iter().any(|p| own.contains(p)) {
            return Ok(());
        }
        let (mut e_here, e_rest): (Vec<Edit>, Vec<Edit>) =
            edits.iter().cloned().partition(|e| here.contains(&e.path));
        // Where a run for all of it begins.
        let first = match (&later, rest.is_empty()) {
            (Some(_), _) => self.restart_point(edits, changed, None),
            (None, true) => None,
            (None, false) => self.restart_point(&e_rest, &rest, None),
        };
        let Some(first) = self.earlier_ck(first, reemit) else {
            return Ok(());
        };
        let mut noted = None;
        if let (Some(l), Some(j)) = (&later, self.journal.as_mut()) {
            noted = Some(j.files.clone());
            for f in j.files_mut().iter_mut().filter(|f| f.path == here[0]) {
                let f = std::sync::Arc::make_mut(f);
                f.content = Some(l.text.clone());
                f.hash = [0, 0];
                f.stat = StatSig::default();
            }
            e_here = vec![l.edit.clone()];
        }
        // (the lines the pass has moved, and the pages owed to it)
        let mut shifts = self.line_shifts.clone();
        shifts.retain(|s| !rest.contains(&s.path) && (later.is_none() || s.path != here[0]));
        shifts.extend(later.as_ref().and_then(Later::line_shift));
        let shifts = std::mem::replace(&mut self.line_shifts, shifts);
        let all = (self.reemit_after, self.reemit_pages);
        (self.reemit_after, self.reemit_pages) = owed;
        let near = self.near_edit(&e_here, &here, &rest, later.as_ref(), first);
        (self.reemit_after, self.reemit_pages) = all;
        let near = near?;
        let (Some((a, b, from)), Some(j)) = (near, self.journal.as_mut()) else {
            self.line_shifts = shifts;
            if let (Some(files), Some(j)) = (noted, self.journal.as_mut()) {
                j.files = files;
            }
            return Ok(());
        };
        // (`changes` noted what they hold now)
        let before = self.before_pass.as_ref().and_then(|b| b.journal.as_ref());
        for (f, old) in j
            .files_mut()
            .iter_mut()
            .zip(before.iter().flat_map(|b| b.files.iter()))
        {
            if rest.contains(&f.path) {
                *f = old.clone();
            }
        }
        if let Some(l) = later {
            l.read_as();
        }
        *edits = e_here;
        *changed = here;
        self.held_back = true;
        self.held_from = Some(from);
        self.provisional = true;
        on(Some(a));
        if self.opts.debug {
            eprintln!(
                "[incr] typed after page {b}: {rest:?} from page {a} on is left to the next pass"
            );
        }
        Ok(())
    }

    /// `hold_back`: the pages before the restart point `first` of all the
    /// changes and before the one of `edits` (of the files `here`) alone,
    /// where that is `FAR_PAGES` or more on, and a run from there reads none
    /// of `rest`, nor of the text before `later`'s.
    ///
    /// A read of the whole file before it (LaTeX's `\include` takes its size,
    /// *Infinite Descent*'s sections) holds both restart points back to the
    /// file's start: the pass then goes on from the later one a
    /// READ-REVALIDATE finds, but only where it does so before the comparison
    /// (`trusts`), as every key typed at one place after the first does. Run
    /// from the file's start, it would read the earlier edit.
    fn near_edit(
        &mut self,
        edits: &[Edit],
        here: &[String],
        rest: &[String],
        later: Option<&Later>,
        first: CheckpointId,
    ) -> Result<Option<(usize, usize, CheckpointId)>, String> {
        let Some(mut near) = self.restart_point(edits, here, None) else {
            return Ok(None);
        };
        let far = |s: &Self, near| {
            let page = |id| s.ck_pages.get(&id).copied();
            let (a, b) = (page(first)?, page(near)?);
            (b >= a + FAR_PAGES).then_some((a, b))
        };
        if far(self, near).is_none() {
            let fixed = self.fixed_inputs.clone();
            // (as the pass finds it, `compile_pass_once`)
            let after_s0 =
                !self.s1_fills_pending() && self.s0.as_ref().is_some_and(|s| s.id != near);
            let alone = after_s0 && matches!(self.arm_window(edits, here, None), Ok(None));
            match self.revalidation(near, edits, here, None, &[]) {
                Some(pr) if alone && self.trusts(&pr, &fixed) => near = pr.p2,
                _ => return Ok(None),
            }
        }
        let Some((a, b)) = far(self, near) else {
            return Ok(None);
        };
        let rec = self.g.as_mut().ok_or("no engine")?.record_of(near)?;
        let before = self.before_pass.as_ref().and_then(|b| b.journal.as_ref());
        let ok = before.is_some_and(|j| rest.iter().all(|p| unread_after(j, &rec, p)))
            && later.is_none_or(|l| l.covers(&rec));
        Ok(ok.then_some((a, b, near)))
    }

    /// `hold_back`: the edit typed now, where the file `here` has an earlier
    /// one too.
    fn later_edit(&self, here: &[String]) -> Option<Later> {
        let [path] = here else {
            return None;
        };
        let of = |j: &ReadLog| {
            let mut texts = j.files.iter().filter(|f| f.path == *path);
            let text = texts.next()?.content.clone()?;
            // (read again as another text: not taken apart)
            texts
                .all(|f| f.content.as_ref().is_none_or(|c| *c == text))
                .then_some(text)
        };
        let old = of(self.before_pass.as_ref()?.journal.as_ref()?)?;
        let new = of(self.journal.as_ref()?)?;
        Later::find(path, old, new, self.focus.as_ref()?.1 as usize)
    }

    /// No run that left an earlier edit of its file out goes on (`Later`).
    fn read_files_as_they_are(&self) {
        system::read_as(None);
        crate::displaylist::read_as(None);
    }

    /// The pages the paused run has shipped (0: none paused).
    fn paused_pages(&mut self) -> usize {
        self.g
            .as_mut()
            .and_then(|g| g.layer().observer.as_ref().map(|o| o.shipped()))
            .unwrap_or(0)
    }

    /// The heartbeat every later run reports to (`None`: none).
    pub fn set_progress(&mut self, p: Option<Progress>) {
        self.progress = p;
    }

    /// Before each pass after a compile's first (DESIGN.md §5.5), ask
    /// `d` whether external tools are due on what the last pass wrote
    /// (the host: latexmk's rules, `host::external`). If so, the passes
    /// stop there (`Report::deferred`): the tools' outputs (a `.bbl`)
    /// would change what the next pass reads anyway, so the caller runs
    /// them first and compiles again, and one pass takes up both changes,
    /// in latexmk's order (a compile, the tools, a compile).
    pub fn set_defer(&mut self, d: Option<Defer>) {
        self.defer = d;
    }

    /// A new compile arrived while a run was paused (preempted, or stopped
    /// at a viewport page): keep what that run typeset -- its checkpoints,
    /// pages and journal become the document's -- and drop the old run's
    /// future it was converging towards. The document is then complete up
    /// to the paused point only; the next compile restarts at or before it
    /// like any other and, converging with it, runs the rest from its last
    /// page (`after_run`). Files the paused run was writing and had read
    /// (the `.aux`) are taken as it read them for the next pass
    /// (`fixed_inputs`): the unfinished run's partial output is not an
    /// input.
    fn settle_paused(&mut self) -> Result<(), String> {
        if self.paused.take().is_none() {
            return Ok(());
        }
        self.read_files_as_they_are();
        self.drop_owed_if_rerun();
        let was_complete = !std::mem::replace(&mut self.unfinished, true);
        let g = self.g.as_mut().ok_or("no engine")?;
        let obs: Box<Obs> = g
            .layer()
            .observer
            .take()
            .and_then(|o| o.into_any().downcast::<Obs>().ok())
            .ok_or("the paused run lost its observer")?;
        // The files it truncated after its restart point hold its partial
        // output, not the last complete run's: keep that run's content (the
        // branch the restore detached holds it) for a restart before them
        // (a run after a barrier: from where its pass started, what it wrote
        // before the barrier being this unfinished document's too)
        let from = match obs.recon_inner {
            true => self.pass_restart.or(obs.keep_r),
            false => obs.keep_r,
        };
        if let Some(start) = from.and_then(|r| g.record_of(r).ok()).map(|r| r.opens) {
            let mut seen = std::collections::HashSet::new();
            for (i, k) in system::opens_since(start).into_iter().enumerate() {
                let at = start + i;
                if k.is_empty() || !seen.insert(k.clone()) {
                    continue;
                }
                if let Some(b) = self.baseline.iter_mut().find(|b| b.path == k) {
                    // An earlier paused run's truncation after this run's
                    // restart point is gone; the content is still the last
                    // complete run's (put back at this run's restart).
                    if b.at >= start {
                        b.at = at;
                    }
                    continue;
                }
                if let Some(bytes) = g.pending_old_file(&k) {
                    system::file_trace(|| format!("baseline {k} at {at}: {} bytes", bytes.len()));
                    self.baseline.push(Baseline {
                        path: k,
                        at,
                        bytes: Some(std::sync::Arc::new(bytes)),
                    });
                } else if g.pending_old_absent(&k) {
                    // (one of the old run's commands removed it)
                    system::file_trace(|| format!("baseline {k} at {at}: no file"));
                    self.baseline.push(Baseline {
                        path: k,
                        at,
                        bytes: None,
                    });
                }
            }
        }
        // A run from the format or a stored S₀ (`cold`, `open_s0`) has no
        // complete run behind it to go back to: what the files it truncated
        // held before it (`system::guard_every_output`) is what the last
        // complete run left, put back as above by a restart before the
        // truncation (the next compile restarts at S₀ or later).
        if let Some(before) = system::guard_every_output(false) {
            self.baseline.clear();
            let mut seen = std::collections::HashSet::new();
            for (at, k) in system::opens_since(0).into_iter().enumerate() {
                if k.is_empty() || !seen.insert(k.clone()) {
                    continue;
                }
                if let Some(bytes) = before.get(&k) {
                    system::file_trace(|| {
                        format!(
                            "baseline {k} at {at}: {:?} bytes (before the run)",
                            bytes.as_ref().map(|b| b.len())
                        )
                    });
                    self.baseline.push(Baseline {
                        path: k,
                        at,
                        bytes: bytes.clone(),
                    });
                }
            }
        }
        // The pages of abandoned runs that this one, kept, has shipped again
        // are owed no more. (While they were, no jump went past the first
        // one: typing on to the next page, each key's run was stopped and
        // kept, none ended, and every one went the whole way to the edit.)
        if obs.base <= self.reemit_after {
            self.reemit_after = obs.pages_so_far();
            if self.reemit_after >= self.reemit_pages {
                self.reemit_pages = 0;
            }
        }
        let g = self.g.as_mut().unwrap();
        g.abandon_pending();
        self.s1_complete_if_from_s0();
        let mut pages: Vec<Page> = self.pages[..obs.base.min(self.pages.len())].to_vec();
        pages.extend(obs.new_pages.iter().cloned());
        self.pages = pages;
        for (id, n) in &obs.taken {
            self.ck_pages.insert(*id, *n);
        }
        let old = std::mem::replace(&mut self.journal, system::record_reads_into(None));
        if was_complete {
            self.complete_reads = old;
        }
        if let Some(j) = &self.journal {
            self.lookup_dirs = j.dirs.clone();
            // (a later pass from the format took no fixed inputs, and may
            // have stopped before it opened a file its compile rewrites:
            // an index read at the start and written at the end holds the
            // first pass's output, `CompileBase::rewritten`)
            let mut own = with_carry(own_outputs(j), &obs.fixed_carry);
            if let Some(b) = &self.compile_base {
                own = with_carry(own, &b.rewritten(j));
            }
            self.fixed_inputs = own;
            self.fixed_created = with_carry(created_outputs(j), &obs.created_carry);
        }
        let g = self.g.as_mut().unwrap();
        let ids: std::collections::HashSet<CheckpointId> = g.checkpoints().into_iter().collect();
        self.ck_pages.retain(|k, _| ids.contains(k));
        // and their corrections of meanings and positions (the pending
        // branch's too: they are reattached at a convergence). Without
        // this every checkpoint ever corrected kept its entry (lane
        // MEMORY-SAFETY, docs/evidence/mem-soak-2026-10-04/).
        let pending = g.pending_ids();
        self.reloc
            .retain(|k, _| ids.contains(k) || pending.contains(k));
        self.defpatch
            .retain(|k, _| ids.contains(k) || pending.contains(k));
        for p in self.pages.iter_mut() {
            if p.ckpt.is_some_and(|c| !ids.contains(&c)) {
                p.ckpt = None;
            }
        }
        Ok(())
    }

    /// The fixed inputs the paused run took (`Obs::fixed_carry`,
    /// `created_carry`).
    fn paused_carry(&mut self) -> (Vec<String>, Vec<String>) {
        let Some(g) = self.g.as_mut() else {
            return Default::default();
        };
        let Some(o) = g.layer().observer.take() else {
            return Default::default();
        };
        let o = match o.into_any().downcast::<Obs>() {
            Ok(o) => o,
            Err(_) => return Default::default(),
        };
        let r = (o.fixed_carry.clone(), o.created_carry.clone());
        g.layer().observer = Some(o);
        r
    }

    /// A paused run and the files as they are now: `Some(false)` if
    /// nothing changed since it read them. `Some(true)` if something did and
    /// the run is worth keeping: it took a checkpoint before the change, past
    /// its own start, that is not its newest (`back_to`), or it is a key's
    /// run that made pages on its way to the change. `None` where there is
    /// nothing to keep, or it cannot tell.
    fn paused_vs_changes(&mut self) -> Option<bool> {
        let live = system::reads_so_far()?;
        // (what it is writing itself, the `.aux`, is not a change; nor what
        // it took as fixed inputs, `Obs::fixed_carry`)
        let (carry, created_carry) = self.paused_carry();
        let own = with_carry(own_outputs(&live), &carry);
        let created = with_carry(created_outputs(&live), &created_carry);
        let saved = self.journal.replace(live);
        let saved_fixed = std::mem::replace(&mut self.fixed_inputs, own);
        let saved_created = std::mem::replace(&mut self.fixed_created, created);
        let r = self.changes();
        self.fixed_inputs = saved_fixed;
        self.fixed_created = saved_created;
        // the paused run's own restart point, and two more reasons to keep a
        // key's run (a later pass, which goes from near the start to the end,
        // is given up for one that starts at the edit, `set_on_provisional`)
        let keyed = self.pass_user;
        let (mut long, mut ahead) = (false, false);
        let (mut taken, mut base) = (vec![], 0);
        self.paused_far = false;
        let started = self.g.as_mut().and_then(|g| {
            let o = g.layer().observer.take()?;
            let o = o.into_any().downcast::<Obs>().ok()?;
            let k = o.keep_r;
            long = keyed && o.long_way();
            ahead = keyed && o.new_pages.len() >= PROTECT_PAGES;
            (taken, base) = (o.taken.clone(), o.base);
            g.layer().observer = Some(o);
            k
        });
        let ids = self.g.as_ref().map(|g| g.checkpoints()).unwrap_or_default();
        let pos = |id: CheckpointId| ids.iter().position(|&i| i == id);
        let newest = ids.last().copied();
        self.paused_ahead = false;
        self.back_to = None;
        let answer = match r {
            Ok((edits, changed, bad)) => {
                if changed.is_empty() && bad.is_none() {
                    Some(false)
                } else {
                    let rp = self.restart_point(&edits, &changed, bad);
                    self.paused_far = rp
                        .and_then(|r| {
                            let n = taken.iter().find(|t| t.0 == r).map(|t| t.1);
                            n.or_else(|| self.ck_pages.get(&r).copied())
                        })
                        .is_some_and(|n| {
                            n.abs_diff(base) > FAR_PAGES && Some(n) != self.restart_page
                        });
                    self.paused_ahead = rp.zip(started).is_some_and(|(rp, k)| pos(rp) > pos(k))
                        && self.change_before_next_rung(&edits, &changed, bad);
                    match (rp, newest, started) {
                        // a checkpoint the paused run took before the change
                        (Some(rp), Some(n), Some(k)) if rp != n && pos(rp) > pos(k) => {
                            self.back_to = Some(back::BackTo {
                                to: rp,
                                unread: edits,
                                reads: self.journal.take(),
                                dirs: self.dirs_seen.clone(),
                            });
                            Some(true)
                        }
                        // It has not reached the change, pages on from its
                        // restart: an earlier edit's run, whose later pages do
                        // not converge, and the user types beyond it now. Going
                        // back would make that way again at every key.
                        (Some(rp), Some(n), Some(k)) if ahead && rp == n && pos(rp) > pos(k) => {
                            Some(true)
                        }
                        // It made a long way to the edit and took checkpoints
                        // beside it, and only a whole read of the file before
                        // them (its length, `crate::revalidate`) holds the
                        // restart point back: they are what the next compile
                        // revalidates, where the complete run has none.
                        (Some(rp), Some(_), Some(k)) if long && pos(rp) >= pos(k) => Some(true),
                        _ => None,
                    }
                }
            }
            Err(_) => None,
        };
        self.journal = saved;
        answer
    }

    /// Lane REOPEN-3: for a stopped fill, whether the change comes before
    /// the stored rung after the checkpoint the fill started from (none: it
    /// fills up to S₁), so that the run it was replacing has no checkpoint
    /// between the fill's start and the change. With the old run's journal
    /// (`Before::journal`); `false` when it cannot tell.
    fn change_before_next_rung(
        &mut self,
        edits: &[Edit],
        changed: &[String],
        bad: Option<usize>,
    ) -> bool {
        let Some((start, _)) = self.s1_fill_seg else {
            return false;
        };
        let next = if self.s0.as_ref().is_some_and(|s| s.id == start) {
            self.s1_rungs.first().copied()
        } else {
            match self.s1_rungs.iter().position(|&r| r == start) {
                Some(i) => self.s1_rungs.get(i + 1).copied(),
                None => return false,
            }
        };
        let dbg = self.opts.debug;
        let Some(next) = next else {
            return true;
        };
        let Some(j) = self.before_pass.as_ref().and_then(|b| b.journal.as_ref()) else {
            if dbg {
                eprintln!("[incr] change before the next rung {next}: no journal");
            }
            return false;
        };
        // (the rung is the old run's, detached by the fill's restore)
        let rec = self
            .g
            .as_mut()
            .and_then(|g| g.record_of(next).ok().or_else(|| g.pending_record(next)));
        let Some(rec) = rec else {
            if dbg {
                eprintln!("[incr] change before the next rung {next}: no record");
            }
            return false;
        };
        let r = !consumed_nothing_changed(j, &first_reads(j, changed), &rec, edits, changed, bad);
        if dbg {
            eprintln!("[incr] change before the next rung {next}: {r} (changed {changed:?}, {} edits, journal {} files, rung reads {:?})", edits.len(), j.files.len(), rec.reads);
        }
        r
    }

    /// Abandon a paused run: the complete run it was replacing comes back
    /// whole (`Globals::reattach_pending`: its checkpoints, state, output
    /// files and terminal), with the session as that pass found it. Falls
    /// back to `settle_paused` where there is nothing to go back to. With
    /// `lazy`, for a compile that restores next, the word space's part of
    /// the reattach waits (`Globals::reattach_pending_lazily`). What it did:
    /// `abandoned` or `settled` (`Report::paused_how`).
    fn abandon_paused(&mut self, lazy: bool) -> Result<&'static str, String> {
        if !self.can_abandon() {
            return self.settle_paused().map(|()| "settled");
        }
        self.read_files_as_they_are();
        let g = self.g.as_mut().ok_or("no engine")?;
        self.paused = None;
        // (a pass that held the old run, `Session::hold_old`, kept what the
        // files it truncated held for a settle: the reattach puts the old
        // run's back instead)
        system::guard_every_output(false);
        let obs = g
            .layer()
            .observer
            .take()
            .and_then(|o| o.into_any().downcast::<Obs>().ok());
        let (carry, created_carry) = obs
            .as_ref()
            .map(|o| (o.fixed_carry.clone(), o.created_carry.clone()))
            .unwrap_or_default();
        if let Some(o) = obs.as_ref().filter(|o| !o.new_pages.is_empty()) {
            self.reemit_after = match self.reemit_pages {
                0 => o.base,
                _ => self.reemit_after.min(o.base),
            };
            self.reemit_pages = self.reemit_pages.max(o.pages_so_far());
        }
        // (a run that shipped none but was to ship an earlier one's again
        // leaves them owed)
        self.reemit_from = obs.filter(|_| self.reemit_pages > 0).and_then(|o| o.keep_r);
        // (the old run's output tails are put back cheaply: a tail the
        // restore kept in its file gets back only the bytes the abandoned
        // run wrote over, `system::put_back_kept`; #1608's deferral of the
        // rest to the next restore is not needed)
        let g = self.g.as_mut().unwrap();
        if lazy {
            g.reattach_pending_lazily()?;
        } else {
            g.reattach_pending()?;
        }
        system::record_reads_into(None);
        let b = self.before_pass.take().unwrap();
        self.journal = b.journal;
        self.defpatch = b.defpatch;
        self.cursor = b.cursor;
        // S₁'s history comes back as it was, the fill still to run; the
        // pages an abandoned fill shipped are a full run's (before S₁, where
        // nothing changed, or the restart is at S₀ anyway): not shipped again
        // from S₀
        self.s1_open = b.s1_open;
        self.owed = b.owed;
        if self.s1_open.is_some() {
            self.s1_fill_due = true;
            if let Some(seg) = self.s1_fill_seg.take() {
                if !self.s1_segments.contains(&seg) {
                    self.s1_segments.insert(0, seg);
                }
            }
            if self.reemit_from.is_some() && self.reemit_from == self.s0.as_ref().map(|s| s.id) {
                self.reemit_from = None;
            }
        }
        self.take_outputs_as_read(&carry, &created_carry);
        let g = self.g.as_mut().unwrap();
        let l = g.layer();
        l.aux_done = b.aux_done;
        l.aux_close_rs = b.aux_close_rs;
        (l.aux_point, l.aux_path, l.aux_at_arm, l.aux_moved) = b.aux_point;
        l.aux_armed = false;
        self.forget_dropped();
        Ok("abandoned")
    }

    /// The complete run is the document's again, the compile it was part of
    /// stopped before its next pass: what that pass was to read. `carry`,
    /// `created_carry`: the fixed inputs the stopped pass itself had.
    fn take_outputs_as_read(&mut self, carry: &[String], created_carry: &[String]) {
        // DESIGN §5.5, the previous run's `.aux` is fixed input: the next
        // pass takes the files that run read and rewrote (the `.aux` the
        // abandoned pass was to act on) as that run read them; the pass
        // after it sees the change
        // A run that stopped on a fatal error has no pass after it
        // (`more_passes`), nor has the next compile's after a fatal run of
        // its own: the files it cut short are what that compile finds, as
        // after a fatal compile that nothing abandoned (#2815; edit fuzz,
        // lane fuzz-2: a `.toc` the fatal run had emptied, read whole by
        // the next compile's restart as the run before it had read it).
        let fatal = self
            .g
            .as_ref()
            .is_some_and(|g| g.history == FATAL_ERROR_STOP);
        if fatal {
            self.fixed_inputs.clear();
            self.fixed_created.clear();
        } else {
            // (with the files the abandoned pass took as fixed inputs: an
            // earlier stopped run's partial output, `Obs::fixed_carry`)
            self.fixed_inputs = with_carry(
                self.journal.as_ref().map(own_outputs).unwrap_or_default(),
                carry,
            );
            self.fixed_created = with_carry(
                self.journal
                    .as_ref()
                    .map(created_outputs)
                    .unwrap_or_default(),
                created_carry,
            );
        }
    }

    /// The host ends with a run stopped: the output files it had begun to
    /// rewrite hold again what the complete run before it left. That run
    /// comes back (`abandon_paused`), or, where it is not in memory (a pass
    /// from S₀), what those files held was kept for a settle
    /// (`system::guard_every_output`). `false`: neither.
    pub fn give_back(&mut self) -> Result<bool, String> {
        if self.paused.is_none() {
            return Ok(false);
        }
        if self.can_abandon() {
            return self.abandon_paused(false).map(|_| true);
        }
        let Some(before) = system::guard_every_output(false) else {
            return Ok(false);
        };
        let files: Vec<Baseline> = before
            .into_iter()
            .map(|(path, bytes)| Baseline { path, at: 0, bytes })
            .collect();
        put_back(files.iter()).map(|()| true)
    }

    /// Whether `abandon_paused` can bring the complete run back (else it
    /// settles the paused run).
    fn can_abandon(&mut self) -> bool {
        let dead = self.is_dead();
        let Some(g) = self.g.as_mut() else {
            return false;
        };
        if dead {
            // (its unfinished PDF, set aside as it died)
            g.revive_pending_outputs();
        }
        !(g.pending_ids().is_empty()
            || self.before_pass.is_none()
            || g.reattach_blocked().is_some()
            || self.before_pass.as_ref().is_some_and(|b| b.s0_retaken))
    }

    /// Forget what the session keeps of checkpoints the engine no longer
    /// retains (after a reattach: the old run comes back without those of
    /// its checkpoints `Obs::thin_pending` merged away).
    fn forget_dropped(&mut self) {
        let Some(g) = self.g.as_mut() else {
            return;
        };
        let ids: std::collections::HashSet<CheckpointId> = g.checkpoints().into_iter().collect();
        self.ck_pages.retain(|k, _| ids.contains(k));
        // and their corrections of meanings and positions (the pending
        // branch's too: they are reattached at a convergence). Without
        // this every checkpoint ever corrected kept its entry (lane
        // MEMORY-SAFETY, docs/evidence/mem-soak-2026-10-04/).
        let pending = g.pending_ids();
        self.reloc
            .retain(|k, _| ids.contains(k) || pending.contains(k));
        self.defpatch
            .retain(|k, _| ids.contains(k) || pending.contains(k));
        for p in self.pages.iter_mut() {
            if p.ckpt.is_some_and(|c| !ids.contains(&c)) {
                p.ckpt = None;
            }
        }
    }

    /// For the idle save, after a complete run: S₀'s key, and the files
    /// the run read and rewrote (`host::outs::keep`).
    pub fn rewritten(&self) -> Option<(&host::Key, Vec<String>)> {
        let j = self.journal.as_ref().filter(|_| !self.is_paused())?;
        Some((&self.s0.as_ref()?.key, own_outputs(j)))
    }

    pub fn is_paused(&self) -> bool {
        self.paused.is_some() || self.owed_stopped
    }

    /// The next compile runs from the format, whatever has changed.
    pub fn typeset_whole(&mut self, why: &str) {
        self.force_cold = Some(why.into());
    }

    /// A reopen loaded a stored S₁ or ladder and the fills from it have not
    /// run (nor were they skipped for kept pages it confirmed): the pages
    /// before its last rung are not this process's yet, and the host may
    /// hold stale ones (`resident::show_kept_pages`).
    pub fn s1_fills_pending(&self) -> bool {
        self.s1_open.is_some() && !self.s1_fills_skipped
    }

    /// Compile the document as it is now. With `stop_at`, stop once that
    /// page has been shipped (L4); `finish` continues. A run that changed a
    /// file it read (the `.aux` its `\end{document}` rewrote, the `.toc`)
    /// is followed by further passes (`more_passes`, DESIGN.md §5.5).
    pub fn compile(&mut self, stop_at: Option<usize>) -> Result<Report, String> {
        self.mem_rerunning = false;
        self.compile_now(stop_at)
    }

    /// `compile`, for a new compile or `mem_rerun`'s.
    fn compile_now(&mut self, stop_at: Option<usize>) -> Result<Report, String> {
        let _m = crate::memstat::scope(crate::memstat::tag::ENGINE);
        // (the hosts change the working directory only between compiles)
        let _cwd = crate::os::cwd_scope();
        let t0 = Instant::now();
        self.awaiting.set(false);
        // (the commands run so far ran on the files as they were then:
        // `system::stale_command_before`)
        system::commands_stale_now();
        // the disk as it is now for this compile's lookups and checks (its
        // directories outside the document as the watches vouch for them)
        // (and the display list's font keys kept from before, as they vouch
        // for what those were made from, for this compile only)
        let fonts = {
            let _check = crate::fswatch::check();
            system::refresh_disk_dirs();
            crate::displaylist::compile_scope()
        };
        // A new calendar day since the session's clock was taken (DESIGN.md
        // §13, 2026-11-01): every state holds the old day's `\today`, so
        // this compile runs from the format with the clock of now, and its
        // S₀ replaces the stored one (`host::same_day`).
        // (no compile stopped: the last one was complete)
        let owed_stopped = std::mem::take(&mut self.owed_stopped);
        if self.paused.is_none() && !owed_stopped {
            self.compile_base = None;
            self.base_redo.clear();
        }
        let now = host::clock_now();
        let mut day_stop = false;
        if host::same_day(self.day, now).is_err() {
            if self.paused.is_some() {
                self.abandon_paused(false)?;
                day_stop = true;
            }
            self.clock = now;
            self.day = crate::pdftex::utils::calendar_day(now.0);
            crate::pdftex::utils::pin_clock(Some(now));
            self.force_cold = Some("a new day: the clock moved on".into());
        }
        // A font program the shipped pages were drawn with changed (lane
        // INCR-AUDIT-3): their font keys are stale, also before where this
        // compile would restart, so it runs from the format.
        if let Some(why) = fonts.font_changed() {
            if self.paused.is_some() {
                self.abandon_paused(false)?;
                day_stop = true;
            }
            self.force_cold = Some(why.to_string());
        }
        let i0 = crate::os::thread_counts();
        let f0 = crate::os::events();
        let mut paused_how = "";
        // (`abandon_paused` called, whether it abandoned or fell back to
        // settling: see `complete_run`)
        let mut abandoning = false;
        let user = std::mem::take(&mut self.user_edit);
        let after_dead = std::mem::take(&mut self.after_dead);
        let mut settled_provisional = false;
        // A run stopped for this compile (preempted, or at a viewport).
        let ahead = self.paused.as_ref().and_then(|_| system::take_ahead_read());
        if let Some(p) = ahead {
            let _busy = crate::busy::enter(crate::busy::Part::Paused);
            // It read a file a checkpoint had written out ahead of a run
            // from scratch (#1550, `after_run`): back to the complete run
            // it was replacing, and from the format with that file never
            // written out ahead.
            system::set_no_flush(&p);
            paused_how = self.abandon_paused(false)?;
            abandoning = true;
            self.force_cold = Some(format!("{p} was read while a checkpoint had it ahead"));
        } else if self.is_dead() {
            let _busy = crate::busy::enter(crate::busy::Part::Paused);
            let vs = self.paused_vs_changes();
            if self.opts.debug {
                eprintln!(
                    "[incr] a run given up, against the changes: {vs:?}, far {}",
                    self.paused_far
                );
            }
            // (a file it wrote changed or deleted since: the app deletes a
            // `.toc` that a run stopped in, #2793)
            let touched = system::closed_output_changed(usize::MAX, &[]);
            let given_up = self.paused.as_ref().is_some_and(|p| p.report.paused);
            if vs == Some(false)
                && !given_up
                && self.force_cold.is_none()
                && system::stale_command_before(usize::MAX).is_none()
                && touched.is_none()
            {
                // (it would end there again)
                let last = self.paused.as_ref().map(|p| &p.report);
                return Ok(Report {
                    mode: "unchanged".into(),
                    status: last.map_or(1, |r| r.status),
                    pages: last.map_or(0, |r| r.pages),
                    fatal: true,
                    total_s: t0.elapsed().as_secs_f64(),
                    ..Report::default()
                });
            }
            if let Some(why) = touched {
                if self.opts.debug {
                    eprintln!("[incr] the directory as it is now: {why}");
                }
                self.settle_paused()?;
                self.fixed_inputs.clear();
                self.fixed_created.clear();
                self.baseline.clear();
                self.compile_base = None;
                paused_how = "settled";
            } else if self.paused_far {
                // The document stays broken there while the user types
                // elsewhere (an `\input` file missing): from the run before
                // it, every key would typeset all the pages between.
                self.settle_paused()?;
                paused_how = "settled";
            } else {
                paused_how = self.abandon_paused(true)?;
                abandoning = true;
            }
        } else if self.paused.is_some() {
            let _busy = crate::busy::enter(crate::busy::Part::Paused);
            let vs = self.paused_vs_changes();
            if self.opts.debug {
                eprintln!(
                    "[incr] a stopped run against the changes: {vs:?}, {:.2} ms",
                    t0.elapsed().as_secs_f64() * 1e3
                );
            }
            // Lane REOPEN-3: a short document's fill, stopped by an edit
            // it read after it typeset pages before the change, with no
            // stored rung between its start and the change, is kept:
            // abandoned, the run it was replacing has no checkpoint nearer
            // the change than the fill's start, maybe S₀ (an edit 1 s after
            // a 10-page paper's reopen restarted there: 1,695 ms to its page
            // against 488-1,022 ms after an open from S₀, which a stop
            // keeps). Settled, it drops the rungs after it, which a short
            // document's edit runs past at little cost; a long one's fills
            // do not run after kept pages, and keep the rules below.
            let short_fill = user
                && vs != Some(false)
                && self.paused_ahead
                && self.s1_fill_seg.is_some()
                && self
                    .s1_info
                    .is_some_and(|(_, total)| total < host::s1::ladder_fills_below());
            if short_fill {
                self.settle_paused()?;
                self.s1_after_settle();
                paused_how = "settled";
            }
            match vs {
                _ if short_fill => {}
                // nothing new: it goes on (its pages so far are this
                // compile's: handed over first, `set_on_continue`)
                // A background pass (a later pass, the tools' follow-up)
                // that has not read the edited file yet sees nothing new,
                // and going on, it reaches the edit only after every page
                // before it: for a user's edit it is abandoned instead,
                // for a provisional pass at the edit (`set_on_provisional`)
                // A key's run far before the edit is, too, whatever else it
                // lacks (kept, it would be all there is of the document):
                // the first pass then starts beside the edit, and the change
                // that run was for waits for the next one (`hold_back`).
                Some(read)
                    if user
                        && self.on_provisional.is_some()
                        && self.can_abandon()
                        && (after_dead || !read && !self.pass_user || self.far_before_focus()) =>
                {
                    paused_how = self.abandon_paused(true)?;
                    abandoning = true;
                }
                Some(false) => {
                    if self.opts.debug && user && !self.pass_user && self.on_provisional.is_some() {
                        let b = self.before_pass.as_ref();
                        let g = self.g.as_mut();
                        eprintln!(
                            "[incr] a background pass not abandoned for the edit: before {}, S0 taken again {}, pending {}, reattach blocked {:?}",
                            b.is_some(),
                            b.is_some_and(|b| b.s0_retaken),
                            g.as_ref().is_some_and(|g| !g.pending_ids().is_empty()),
                            g.and_then(|g| g.reattach_blocked()),
                        );
                    }
                    // (a provisional run's pages stay provisional)
                    if self.paused.as_ref().is_some_and(|p| p.report.provisional) {
                        if let Some(c) = self.on_provisional.clone() {
                            c(None);
                        }
                    }
                    if let Some(c) = self.on_continue.clone() {
                        c(self.paused_pages());
                    }
                    let paused_s = t0.elapsed().as_secs_f64();
                    let paused_instr = i0.zip(crate::os::thread_counts()).map(|(a, b)| b.0 - a.0);
                    let paused_flt = f0
                        .zip(crate::os::events())
                        .map(|(a, b)| (b.0 - a.0, b.1 - a.1));
                    let mut rep = self.finish()?;
                    rep.paused_how = "continued";
                    rep.paused_s = paused_s;
                    rep.paused_instr = paused_instr;
                    rep.paused_flt = paused_flt;
                    return Ok(rep);
                }
                // it typeset pages before the change and goes on from there,
                // the run it was replacing still there to converge with
                Some(true) if user && self.go_back(t0, stop_at) => {
                    let paused_s = t0.elapsed().as_secs_f64();
                    let mut rep = self.finish()?;
                    if rep.mode == "continued" {
                        rep.mode = "incremental".into();
                    }
                    rep.paused_how = "went back";
                    rep.paused_s = paused_s;
                    rep.cursor = self.cursor;
                    return Ok(rep);
                }
                // it typeset pages before the change: they stay, unless
                // it read a destination's unset words in memory not a
                // scratch run's (`garbage_redo`; lane REVIEW): then back to
                // the complete run it was replacing
                // (a ladder's fill, stopped: settling it would drop the rungs
                // after it, which the change's run converges with; lane
                // REOPEN)
                Some(true) if self.s1_fill_seg.is_some() && self.s1_rungs.len() > 1 => {
                    paused_how = self.abandon_paused(true)?;
                    abandoning = true;
                }
                Some(true) if crate::pdftex::garbage_read_pending() => {
                    crate::pdftex::take_garbage_read();
                    paused_how = self.abandon_paused(true)?;
                    abandoning = true;
                }
                Some(true) => {
                    // (a provisional run kept: its pages stay provisional
                    // until the passes after this compile's first)
                    settled_provisional =
                        self.paused.as_ref().is_some_and(|p| p.report.provisional);
                    self.settle_paused()?;
                    paused_how = "settled";
                }
                // it has not reached the change, or all it did is after
                // the change (typing: the same paragraph again), or cannot
                // tell: back to the complete run it was replacing, whose
                // checkpoints are as near the change and whose later pages
                // can still be converged with
                None => {
                    paused_how = self.abandon_paused(true)?;
                    abandoning = true;
                }
            }
        } else if owed_stopped {
            // (as if the pass after that comparison had been abandoned)
            let (carry, created) = (self.fixed_inputs.clone(), self.fixed_created.clone());
            self.take_outputs_as_read(&carry, &created);
            paused_how = "abandoned";
            abandoning = true;
        }
        // The compile a stopped run was part of is not complete: the next
        // one starts from the directory as the last complete compile left
        // it. Its first pass read the files the passes rewrite as that
        // compile left them; the run kept (settled, or the pass before it
        // brought back) read them as an earlier pass of its own wrote them
        // when it is a later pass, or a compile's after such a stop
        // (`CompileBase`, `base_redo`).
        self.base_force.clear();
        self.stopped_base = !paused_how.is_empty() || day_stop;
        if self.stopped_base {
            self.base_redo = match (self.compile_base.as_ref(), self.journal.as_ref()) {
                (Some(base), Some(j)) => base.differs(j, &self.fixed_inputs),
                _ => vec![],
            };
        }
        let paused_s = t0.elapsed().as_secs_f64();
        let paused_instr = i0.zip(crate::os::thread_counts()).map(|(a, b)| b.0 - a.0);
        let paused_flt = f0
            .zip(crate::os::events())
            .map(|(a, b)| (b.0 - a.0, b.1 - a.1));
        if let Some(g) = self.g.as_mut() {
            g.layer().stats = Default::default();
        }
        self.pass = 1;
        self.pass_user = user;
        self.revalidated_to = None;
        // A user's edit before the document has converged (DESIGN.md §5.4,
        // "provisional page", `set_on_provisional`): the first pass takes
        // the last complete run's own outputs as that run read them (as a
        // settled or abandoned run's next pass does already), and whether
        // they changed decides, in `compile_pass_once`, whether its pages
        // are provisional.
        self.provisional = false;
        self.provisional_due = false;
        if settled_provisional {
            if let Some(c) = self.on_provisional.clone() {
                self.provisional = true;
                c(None);
            }
        }
        // (After an abandoned run the fixed inputs are already the complete
        // run's, which `reattach_pending` put back on disk. A settled run's
        // are its partial output, whose change says nothing: no provisional
        // pass then.)
        // (A run `abandon_paused` could only settle -- nothing to go back to:
        // a run from the format or S₀, or a pass whose hold was dropped,
        // `Session::hold_old` -- is taken as abandoned here, as before
        // `paused_how` said which it was.)
        let complete_run = paused_how.is_empty() || abandoning;
        // (Not after a compile that stopped on a fatal error: the files it
        // cut short are what the next compile reads, as a run from scratch
        // on the directory does (#2815), and no pass after a fatal one
        // would take up the change a provisional pass leaves for the next:
        // a contents page kept from before the stop, the `.toc` empty since;
        // edit fuzz, lane fuzz-3.)
        let after_fatal = self
            .g
            .as_ref()
            .is_some_and(|g| g.history == FATAL_ERROR_STOP);
        if user
            && complete_run
            && !after_fatal
            && self.on_provisional.is_some()
            && self.paused.is_none()
        {
            if let Some(j) = self.journal.as_ref() {
                if paused_how.is_empty() {
                    self.fixed_before =
                        Some((self.fixed_inputs.clone(), self.fixed_created.clone()));
                    self.fixed_inputs = with_carry(own_outputs(j), &self.fixed_inputs);
                    self.fixed_created = with_carry(created_outputs(j), &self.fixed_created);
                }
                self.provisional_due = true;
            }
        }
        if !self.provisional_due {
            let later = self.reemit_later.take();
            self.reemit_from = self.earlier_ck(self.reemit_from, later);
        }
        let r = self.compile_pass(t0, stop_at);
        self.provisional_due = false;
        self.fixed_before = None;
        // (a lazy reattach the pass did not restore from: whole again, lane
        // T7-MARGIN; nothing after this compile sees it)
        if let Some(g) = self.g.as_mut() {
            g.arena.materialize();
        }
        let mut rep = r?;
        if !paused_how.is_empty() {
            rep.paused_how = paused_how;
            rep.paused_s = paused_s;
            rep.paused_instr = paused_instr;
            rep.paused_flt = paused_flt;
        }
        rep.passes = 1;
        rep.provisional = self.provisional;
        rep.pass_modes.push(rep.mode.clone());
        if let Some(pp) = self.paused.as_mut().filter(|_| rep.paused) {
            // the report `finish` goes on from counts this pass too (else
            // the viewport path would allow one pass more than `MAX_PASSES`)
            pp.report.passes = 1;
            pp.report.provisional = rep.provisional;
            pp.report.pass_modes = rep.pass_modes.clone();
        }
        self.compare_owed(t0, &mut rep)?;
        if !rep.paused {
            rep.pass_s.push(rep.total_s);
            self.more_passes(t0, &mut rep)?;
        }
        if let Some(again) = self.mem_rerun(&rep, stop_at) {
            return again;
        }
        rep.cursor = self.cursor;
        self.reshipped_if_done();
        Ok(rep)
    }

    /// Before a pass: the output files another program has written since
    /// the engine last wrote them (`system::written_by_other`: the user's
    /// `.toc`, written by hand while a compile was stopped) are inputs as
    /// they are now, as for a run from scratch on the directory. They are
    /// not put back as an earlier run left them (`baseline`), nor taken as
    /// a run read them (`fixed_inputs`, `fixed_created`, `base_redo`,
    /// `base_force`), so that `changes` finds them changed and the pass
    /// restarts before their reads; and the last complete compile's view of
    /// them (`compile_base`) is what they hold now. Only the files those
    /// name are looked at, by their metadata (none on most keys: the lists
    /// are empty, or hold the few files the run rewrites); one is read only
    /// when another program wrote it and `compile_base` holds it.
    fn take_up_outside_writes(&mut self) {
        let mut keys: Vec<String> = vec![];
        {
            let mut add = |p: &str| {
                let k = system::out_key(p);
                if !keys.contains(&k) {
                    keys.push(k);
                }
            };
            self.baseline.iter().for_each(|b| add(&b.path));
            self.fixed_inputs.iter().for_each(|p| add(p));
            self.fixed_created.iter().for_each(|p| add(p));
            self.base_redo.iter().for_each(|(p, _)| add(p));
            self.base_force.iter().for_each(|(p, _)| add(p));
            if let Some(b) = &self.compile_base {
                b.read.iter().for_each(|(p, ..)| add(p));
                b.created.iter().for_each(|p| add(p));
            }
        }
        keys.retain(|k| system::written_by_other(k).is_some());
        if keys.is_empty() {
            return;
        }
        if self.opts.debug {
            eprintln!("[incr] written by another program, read as they are: {keys:?}");
        }
        let theirs = |p: &str| keys.contains(&system::out_key(p));
        self.baseline.retain(|b| !theirs(&b.path));
        self.fixed_inputs.retain(|p| !theirs(p));
        self.fixed_created.retain(|p| !theirs(p));
        self.base_redo.retain(|(p, _)| !theirs(p));
        self.base_force.retain(|(p, _)| !theirs(p));
        if let Some(b) = self.compile_base.as_mut() {
            for k in &keys {
                b.take_up(k);
            }
        }
    }

    /// Before a compile's second pass: what its first pass found of the
    /// files the passes rewrite (`CompileBase`), which a stopped later pass
    /// does not see (`base_force`).
    fn keep_compile_base(&mut self) {
        if self.compile_base.is_none() {
            self.compile_base = self.journal.as_ref().map(CompileBase::of);
        }
    }

    /// A compile whose runs ended (none paused) has shipped again what
    /// abandoned runs had shipped (`reemit_pages`, #2808), unless its last
    /// run left that to one that did not come (`owes_pages`).
    fn reshipped_if_done(&mut self) {
        if self.paused.is_none() && !self.owes_pages() {
            self.reemit_pages = 0;
        }
    }

    /// A display may hold an abandoned run's version of some pages, and no
    /// run has started that ships them again.
    fn owes_pages(&self) -> bool {
        self.reemit_from.or(self.reemit_later).is_some() && self.reemit_pages > 0
    }

    /// After a compile's runs ended (`rep`): a run that replayed calls and
    /// then stopped with `main memory size` did not stop where pdfTeX
    /// does, since a replay takes less of main memory than the call
    /// (`crate::capacity`, #2309); one that ended within an eighth of main
    /// memory's end may not have stopped where pdfTeX does, nor may one whose
    /// passes converged there with a debt, replays or not (#2566). The
    /// document is compiled again from the format with replays off, and that
    /// compile is the result. Replays come back with the first compile that
    /// ends below 7/8 of main memory.
    fn mem_rerun(
        &mut self,
        rep: &Report,
        stop_at: Option<usize>,
    ) -> Option<Result<Report, String>> {
        if rep.paused || !crate::capacity::take_rerun(self.mem_rerunning) {
            return None;
        }
        if self.is_dead() {
            if let Err(e) = self.settle_paused() {
                return Some(Err(e));
            }
        }
        let why = crate::capacity::rerun_why();
        if self.opts.debug {
            eprintln!("[incr] {why}: again without replays");
        }
        self.force_cold = Some(format!("{why}: again without replays (#2309)"));
        self.mem_rerunning = true;
        Some(self.compile_now(stop_at))
    }

    /// Whether a run may go on from `pr`'s `P2` before the comparison at
    /// `P1` is made (`owed`): it held for the last keystroke with the same
    /// `P0` and `P1`, a read point with no page between them; the edit
    /// moves no lines (`held_shifts` puts those of the window right from
    /// what the comparison found); the window read no file the pass takes
    /// as an earlier run read it (`fixed_inputs`, which the disk no longer
    /// holds when the comparison is made); no other window's is owed.
    fn trusts(&self, pr: &crate::revalidate::Probe, fixed: &[String]) -> bool {
        self.pass == 1
            && self.window_held == Some((pr.from, pr.p1))
            && pr.at.is_some()
            && self.ck_pages.get(&pr.from) == self.ck_pages.get(&pr.p1)
            && self.line_shifts.is_empty()
            && self.owed.as_ref().is_none_or(|o| o.p1 == pr.p1)
            && !pr.old_files.iter().any(|f| fixed.contains(&f.path))
            // (AUX-SHIFT: a `P1` whose kept state holds a correction is
            // refused by the comparison, `probe_test`)
            && self.defpatch.get(&pr.p1).is_none_or(|v| v.is_empty())
    }

    /// The run that just ended (or stopped, and is kept) ran the window of
    /// `owed` itself, having restarted at or before it (`window_rerun`)
    /// without converging before it (the old `P1` is gone): nothing is
    /// owed.
    fn drop_owed_if_rerun(&mut self) {
        let kept = |id| {
            self.g
                .as_ref()
                .is_some_and(|g| g.checkpoints().contains(&id))
        };
        if self.window_rerun && self.owed.as_ref().is_some_and(|o| !kept(o.p1)) {
            self.owed = None;
        }
    }

    /// The comparison a run that went on from `P2` on trust owes (`owed`),
    /// now that a pass is complete: the window run again on the files as
    /// they are, the state at `P1` compared as READ-REVALIDATE compares it,
    /// and the complete run back. Not equal (a size or a date the document
    /// shows after all): the pages from `P0` on are made again, by a pass
    /// that restarts there (`reemit_from`), before the compile ends.
    fn compare_owed(&mut self, t0: Instant, rep: &mut Report) -> Result<(), String> {
        // (a pass that left changes to the next one, `hold_back`: after
        // that one, `more_passes`)
        // (a run given up: the next compile's, if it is abandoned)
        if rep.paused || self.held_back || self.is_dead() {
            return Ok(());
        }
        self.drop_owed_if_rerun();
        let Some(o) = self.owed.clone() else {
            return Ok(());
        };
        if self.preempt.as_ref().is_some_and(|p| p(self.pass, 0)) {
            self.leave_owed(t0, rep);
            return Ok(());
        }
        let ids = self.g.as_ref().map(|g| g.checkpoints()).unwrap_or_default();
        let comparable = ids.contains(&o.from) && ids.contains(&o.p1);
        let held = match comparable.then_some(o.from) {
            Some(p0) => {
                let mut pr = (*o).clone();
                pr.alone = true;
                // (as the run that is complete now left them)
                if let (Some(j), Some(g)) = (self.journal.as_ref(), self.g.as_mut()) {
                    pr.p0 = g.record_of(p0)?;
                    let (a, b) = (pr.p0.reads, g.record_of(o.p1)?.reads);
                    let cut = |x: usize, y: usize, n: usize| x.min(n)..y.min(n);
                    pr.old_files = j.files[cut(a.0, b.0, j.files.len())].to_vec();
                    pr.old_lookups = j.lookups[cut(a.1, b.1, j.lookups.len())].to_vec();
                    pr.old_outputs = j.outputs[cut(a.2, b.2, j.outputs.len())].to_vec();
                    pr.later_outputs = j.outputs[b.2.min(j.outputs.len())..].to_vec();
                }
                let edits = self.next_edits.clone();
                let changed = edits.iter().map(|e| e.path.clone()).collect();
                let c = self.incremental(
                    t0,
                    p0,
                    edits,
                    changed,
                    None,
                    0.0,
                    None,
                    vec![],
                    false,
                    Some(pr),
                )?;
                if c.mode == "cold" {
                    // (the old run could not come back: a complete run from
                    // the format, `cold`)
                    let (passes, modes) = (rep.passes, std::mem::take(&mut rep.pass_modes));
                    let edited = (rep.edited, rep.edited_instr, rep.edited_mark);
                    *rep = c;
                    (rep.edited, rep.edited_instr, rep.edited_mark) = edited;
                    (rep.passes, rep.pass_modes) = (passes, modes);
                    return Ok(());
                }
                if c.preempted {
                    self.leave_owed(t0, rep);
                    return Ok(());
                }
                c.revalidated == Some(true)
            }
            None => false,
        };
        rep.revalidated = Some(held);
        rep.revalidated_at_read = true;
        if held {
            self.owed = None;
            rep.total_s = t0.elapsed().as_secs_f64();
            return Ok(());
        }
        // (`P0`, or, that one thinned away, the last of an earlier page)
        let again = ids
            .iter()
            .rev()
            .copied()
            .find(|id| *id == o.from || self.ck_pages.get(id).is_some_and(|&n| n < o.page));
        if self.opts.debug {
            eprintln!("[incr] the comparison after the run failed: again from {again:?}");
        }
        self.window_held = None;
        match again {
            Some(p) => self.reemit_from = self.earlier_ck(self.reemit_from, Some(p)),
            None => self.force_cold = Some("a window's checkpoint is not kept".into()),
        }
        self.pass = 2;
        self.pass_user = false;
        let p = self.compile_pass(Instant::now(), None)?;
        self.drop_owed_if_rerun();
        rep.pass_modes.push(p.mode.clone());
        rep.rerun_pages += p.rerun_pages;
        rep.tail_pages += p.tail_pages;
        rep.tests += p.tests;
        rep.test_s += p.test_s;
        (rep.status, rep.pages) = (p.status, p.pages);
        (rep.log_bytes, rep.checkpoints) = (p.log_bytes, p.checkpoints);
        rep.total_s = t0.elapsed().as_secs_f64();
        if p.paused {
            (rep.paused, rep.preempted) = (true, p.preempted);
            if let Some(pp) = self.paused.as_mut() {
                pp.report = rep.clone();
            }
        }
        Ok(())
    }

    /// Newer work came before the comparison was made: it stays owed, to the
    /// next compile that completes a pass (while the user types, that is the
    /// last key's), and this compile ends as one stopped at the start of its
    /// next pass and then abandoned. The key would else wait for the restore
    /// and the page or more the comparison typesets (22 ms of 37, inf-speed's
    /// six places in the app, 2026-12-26).
    fn leave_owed(&mut self, t0: Instant, rep: &mut Report) {
        if self.opts.debug {
            eprintln!("[incr] the comparison after the run waits: newer work");
        }
        self.keep_compile_base();
        self.owed_stopped = true;
        (rep.paused, rep.preempted) = (true, true);
        rep.total_s = t0.elapsed().as_secs_f64();
    }

    /// DESIGN.md §5.5: while the last pass changed a file it read (its
    /// `\end{document}` wrote an `.aux` other than the one it read, a
    /// `.toc` appeared), run another pass on what it wrote -- an ordinary
    /// incremental compile, which restarts before the first read of what
    /// changed -- up to `MAX_PASSES` (which says what is not counted), and
    /// stop early when the files the passes read repeat a state an earlier
    /// pass read (oscillation).
    /// These passes are the background's: the first pass's edited page is
    /// out before them (`Report::edited`, `page_times`).
    fn more_passes(&mut self, t0: Instant, rep: &mut Report) -> Result<(), String> {
        let mut seen: Vec<Vec<(String, [u64; 2])>> = vec![];
        // (what a provisional first pass held back is these passes')
        let later = self.reemit_later.take();
        self.reemit_from = self.earlier_ck(self.reemit_from, later);
        // (a provisional first pass took nothing up: not one of the passes
        // a document from scratch has)
        let mut max = MAX_PASSES + usize::from(rep.provisional);
        while rep.passes < max {
            // After a stopped compile (`base_redo`): a pass that would end
            // the compile on files read as the stopped compile's kept run
            // read them, not as the last complete compile left them, is
            // followed by one more, which reads them as that compile left
            // them, from before their reads (`base_force`); it takes
            // nothing else up, so it is not one of the passes a document
            // from scratch has. (A fatal error or the tools due: what a run
            // from scratch would end on is that compile's files.)
            let fatal = self
                .g
                .as_ref()
                .is_some_and(|g| g.history == FATAL_ERROR_STOP);
            let ends = !self.base_redo.is_empty()
                && !self.held_back
                && (fatal
                    || self.dirty().is_some()
                        && self
                            .defer
                            .as_ref()
                            .is_some_and(|d| d(self.journal.as_ref())));
            if self.is_dead() && (ends || self.held_back) {
                // (the pass after it goes on from the run before it)
                self.after_dead = self.abandon_paused(true)? == "abandoned";
            }
            if ends {
                // (every one of them: the pass before rewrote them all;
                // and what that compile made after finding none is not
                // found, `created_before`)
                self.base_redo.clear();
                let base = self.compile_base.as_ref();
                self.base_force = base.map(CompileBase::all).unwrap_or_default();
                self.fixed_inputs = self.base_force.iter().map(|(p, _)| p.clone()).collect();
                self.fixed_created = base.map(|b| b.created.clone()).unwrap_or_default();
                self.stopped_base = true;
                if self.opts.debug {
                    eprintln!(
                        "[incr] the compile would end on a stopped compile's files: one more pass"
                    );
                }
                max += 1;
                self.pass = rep.passes + 1;
                self.pass_user = false;
                let p = self.compile_pass(Instant::now(), None)?;
                rep.passes += 1;
                rep.pass_modes.push(p.mode.clone());
                if p.paused {
                    rep.paused = true;
                    rep.preempted = p.preempted;
                    rep.pages = p.pages;
                    rep.total_s = t0.elapsed().as_secs_f64();
                    if let Some(pp) = self.paused.as_mut() {
                        pp.report = rep.clone();
                    }
                    return Ok(());
                }
                rep.pass_s.push(p.total_s);
                rep.status = p.status;
                rep.pages = p.pages;
                rep.log_bytes = p.log_bytes;
                rep.checkpoints = p.checkpoints;
                rep.tests += p.tests;
                rep.test_s += p.test_s;
                rep.rerun_pages += p.rerun_pages;
                rep.tail_pages += p.tail_pages;
                seen.clear();
                continue;
            }
            // A pass that stopped on a fatal error (`history` is
            // `fatal_error_stop`: a missing `\input` file in nonstop mode,
            // `\end` never reached, an emergency stop) ends the compile, as
            // latexmk stops at a run with errors and the from-scratch chain
            // stops at such a run. The next pass would read what the stopped
            // run left (an `.aux` cut at the stop, a `.toc` opened and never
            // written) and typeset every page from the document's start
            // again, only to stop at the same place: an `\input` file
            // missing for a moment (a `git checkout`) cost two more passes
            // of the whole book (#2815). What the run left stays on disk, as
            // pdfTeX left it: the next compile reads it, as a run from
            // scratch on the directory would.
            // (A first pass that left changes to the next one, `hold_back`,
            // ends no compile, whatever it wrote and however it ended.)
            let held = self.held_back;
            if !held
                && self
                    .g
                    .as_ref()
                    .is_some_and(|g| g.history == FATAL_ERROR_STOP)
            {
                rep.fatal = true;
                break;
            }
            let dirty = if held { Some(true) } else { self.dirty() };
            // Nothing the run read has changed, but a provisional first pass
            // left an abandoned run's pages to the pass after it: this one
            // ships them again, and converges behind them.
            let mut reship = dirty.is_none() && self.owes_pages();
            if dirty.is_none() && !reship {
                // A provisional first pass wrote back what it read (a change
                // undone after a stopped run had written its own `.aux`): it
                // was the last pass, and its pages are the document's.
                rep.provisional &= rep.passes > 1;
                break;
            }
            if !held
                && !reship
                && self
                    .defer
                    .as_ref()
                    .is_some_and(|d| d(self.journal.as_ref()))
            {
                rep.deferred = true;
                break;
            }
            if dirty == Some(false) {
                if seen.is_empty() {
                    seen.push(self.read_state());
                }
                let now = self.disk_state();
                if seen.contains(&now) {
                    reship = self.owes_pages();
                    if !reship {
                        rep.provisional &= rep.passes > 1;
                        rep.oscillation = true;
                        break;
                    }
                }
            }
            max += usize::from(reship);
            // (this pass reads what the one before wrote: `base_redo` was
            // that one's)
            self.keep_compile_base();
            self.base_redo.clear();
            self.pass = rep.passes + 1;
            self.pass_user = false;
            let p = self.compile_pass(Instant::now(), None)?;
            rep.passes += 1;
            if p.paused {
                // preempted: `finish` goes on, or the next compile abandons
                // or settles it
                rep.pass_modes.push(p.mode.clone());
                rep.paused = true;
                rep.preempted = p.preempted;
                rep.pages = p.pages;
                // (the barriers it met: `finish` adds those after the stop)
                rep.reconverged.extend(p.reconverged.iter().copied());
                rep.total_s = t0.elapsed().as_secs_f64();
                if let Some(pp) = self.paused.as_mut() {
                    pp.report = rep.clone();
                }
                return Ok(());
            }
            // (the pass after one that left changes to it is the first to
            // take up all of the edits: the compile does not end on it
            // unless it read the files the passes rewrite as the last
            // complete compile left them)
            if held {
                if let (Some(b), Some(j)) = (self.compile_base.as_ref(), self.journal.as_ref()) {
                    self.base_redo = b.differs(j, &own_outputs(j));
                }
            }
            rep.pass_modes.push(p.mode.clone());
            rep.pass_s.push(p.total_s);
            rep.status = p.status;
            rep.pages = p.pages;
            rep.log_bytes = p.log_bytes;
            rep.checkpoints = p.checkpoints;
            rep.tests += p.tests;
            rep.test_s += p.test_s;
            rep.rerun_pages += p.rerun_pages;
            rep.tail_pages += p.tail_pages;
            rep.reconverged.extend(p.reconverged.iter().copied());
            rep.l5
                .extend(p.l5.iter().map(|s| format!("pass {}: {s}", rep.passes)));
            if rep.diffs.len() < 8 {
                rep.diffs
                    .extend(p.diffs.iter().take(8 - rep.diffs.len()).cloned());
            }
            if held {
                self.compare_owed(t0, rep)?;
                if rep.paused {
                    return Ok(());
                }
            }
            seen.push(self.read_state());
        }
        if !self.s1_fill(t0, rep)? {
            return Ok(());
        }
        // (the compile is complete: the next one starts from what it left,
        // or, the run given up, from what the last complete one left)
        if !self.is_dead() {
            self.compile_base = None;
            self.base_redo.clear();
        }
        rep.total_s = t0.elapsed().as_secs_f64();
        if let Some(g) = self.g.as_mut() {
            rep.ck_stats = g.layer().stats.json();
            rep.rs_events = g.layer().rs.len();
        }
        Ok(())
    }

    /// S₁, or a ladder of rungs, opened from disk (lane COLD-OPEN): once the
    /// compile's passes are done, the pages before the last rung, one pass
    /// for each stretch in `s1_segments` (from S₀ for a single S₁). Nothing
    /// has changed for such a pass: it converges with the rung it fills up
    /// to, or runs to the end. After the last one the history is this
    /// process's. None runs for a long document whose kept pages the host
    /// sent (`s1_fills_skipped`): `s1_open` then stays set. Background work
    /// like any later pass: newer work stops it. `false`: it was stopped
    /// (the compile is paused).
    fn s1_fill(&mut self, t0: Instant, rep: &mut Report) -> Result<bool, String> {
        if !self.s1_fill_due
            || self.s1_fills_skipped
            || self.s1_open.is_none()
            || self.paused.is_some()
            || rep.deferred
            || std::env::var("FLASHTEX_S1_FILL").as_deref() == Ok("off")
        {
            return Ok(true);
        }
        let Some(s0) = self.s0.as_ref().map(|s| s.id) else {
            return Ok(true);
        };
        // (a fill stopped and then gone on with by `finish` is done)
        self.s1_fill_seg = None;
        if self.s1_segments.is_empty() {
            self.s1_segments.push((s0, None));
        }
        while !self.s1_segments.is_empty() {
            if !self.s1_fill_one(t0, rep)? {
                return Ok(false);
            }
            if self.s1_open.is_none() {
                break;
            }
        }
        self.s1_fill_due = false;
        self.s1_segments.clear();
        // (every fill done: the history is this process's, as after a
        // single S₁'s fill from S₀)
        self.s1_open = None;
        self.s1_rungs.clear();
        Ok(true)
    }

    /// One fill of [`s1_fill`](Self::s1_fill)'s: the first of
    /// `s1_segments`.
    fn s1_fill_one(&mut self, t0: Instant, rep: &mut Report) -> Result<bool, String> {
        let seg = self.s1_segments.remove(0);
        self.s1_fill_seg = Some(seg);
        self.reemit_from = Some(seg.0);
        self.fill_target = seg.1;
        self.s1_filling = true;
        // (never a compile's first pass, even after an open whose report
        // counts none: that one is the edit's, which moves the retention
        // cursor, holds segment checkpoints, opens BOX-MEMO's recording
        // window until a changed page -- none, here: all 880 pages of
        // *Infinite Descent ×2*'s fill -- and is protected from newer work
        // until one ships: `Obs::protect_edit`)
        self.keep_compile_base();
        self.base_redo.clear();
        self.pass = rep.passes.max(1) + 1;
        self.pass_user = false;
        // (lane REOPEN-2: a fill typesets again what the stored files say,
        // no edit in it: once it converges with the rung it fills up to,
        // it has left every page's state as it was, the stored rungs' too,
        // which a save then keeps; an edit's pass says where it restarted
        // itself. A fill that ran on past that rung (a file read before it
        // changed since the reopen checked it) touched what it typeset,
        // as any pass does.)
        let touched = self.touched_from;
        let p = self.compile_pass(Instant::now(), None);
        if matches!(&p, Ok(p) if p.paused || p.converged_at.is_some()) {
            self.touched_from = touched;
        }
        self.s1_filling = false;
        let p = p?;
        rep.passes += 1;
        rep.pass_modes.push(format!("fill-{}", p.mode));
        rep.s1_fill_converged = p.converged_at;
        let ms = |s: f64| (s * 1e4).round() / 10.0;
        rep.s1_ms.extend([
            ("fill_find", ms(p.find_s)),
            ("fill_restore", ms(p.restore_s)),
            ("fill_test", ms(p.test_s)),
            ("fill", ms(p.total_s)),
        ]);
        if p.paused {
            rep.paused = true;
            rep.preempted = p.preempted;
            rep.pages = p.pages;
            rep.total_s = t0.elapsed().as_secs_f64();
            if let Some(pp) = self.paused.as_mut() {
                pp.report = rep.clone();
            }
            // (still due: `finish` goes on with the fills after this one)
            self.s1_fill_due = true;
            return Ok(false);
        }
        self.s1_fill_seg = None;
        rep.pass_s.push(p.total_s);
        rep.status = p.status;
        rep.pages = p.pages;
        rep.log_bytes = p.log_bytes;
        rep.checkpoints = p.checkpoints;
        rep.tests += p.tests;
        rep.test_s += p.test_s;
        rep.rerun_pages += p.rerun_pages;
        rep.tail_pages += p.tail_pages;
        if rep.diffs.len() < 8 {
            rep.diffs
                .extend(p.diffs.iter().take(8 - rep.diffs.len()).cloned());
        }
        Ok(true)
    }

    /// A pass from S₀ (or the format) completed or was kept: the history
    /// before S₁ is this process's from now on.
    fn s1_complete_if_from_s0(&mut self) {
        let s0 = self.s0.as_ref().map(|s| s.id);
        if self.pass_restart.is_none() || self.pass_restart == s0 {
            // (a ladder's later fills, from rungs the pass kept: still due,
            // and its history before them still not this process's)
            // (the old run's, detached until a convergence jump: kept)
            let ids: std::collections::HashSet<CheckpointId> = self
                .g
                .as_ref()
                .map(|g| {
                    let mut v = g.checkpoints();
                    v.extend(g.pending_ids());
                    v.into_iter().collect()
                })
                .unwrap_or_default();
            self.s1_segments.retain(|(c, t)| {
                ids.contains(c) && Some(*c) != s0 && t.is_none_or(|t| ids.contains(&t))
            });
            if self.s1_segments.is_empty() {
                self.s1_open = None;
                self.s1_fill_due = false;
                self.s1_rungs.clear();
            }
        }
    }

    /// Lane REOPEN-3: a fill was settled (`settle_paused`): it is done,
    /// and the fills whose checkpoints the settle dropped (the old run's
    /// after it) are gone with them; with none left the history is this
    /// process's.
    fn s1_after_settle(&mut self) {
        self.s1_fill_seg = None;
        let ids: std::collections::HashSet<CheckpointId> = self
            .g
            .as_ref()
            .map(|g| {
                let mut v = g.checkpoints();
                v.extend(g.pending_ids());
                v.into_iter().collect()
            })
            .unwrap_or_default();
        self.s1_segments
            .retain(|(c, t)| ids.contains(c) && t.is_none_or(|t| ids.contains(&t)));
        self.s1_rungs.retain(|r| ids.contains(r));
        if self.s1_segments.is_empty() {
            self.s1_open = None;
            self.s1_fill_due = false;
            self.s1_rungs.clear();
        }
    }

    /// Whether the files or lookups the last run read changed since it
    /// read them (`None`: nothing did), and if so whether through its key
    /// or a lookup (a file that appeared) rather than a file's content.
    /// Changes nothing the next pass reads (`changes` does, for the pass
    /// that follows), except S₀'s key's signatures, which a clean check
    /// refreshes (`Key::check_refresh`: what it verified another way).
    fn dirty(&mut self) -> Option<bool> {
        if self.paused.is_some() {
            return None;
        }
        // A command whose inputs the run changed after it: the next pass
        // runs it again on them, from a checkpoint before it (its compile's
        // commands are stale now too: `system::stale_command_before`), as
        // a run from scratch on what this one left does.
        if let Some(why) = system::command_input_moved() {
            if self.opts.debug {
                eprintln!("[incr] another pass: {why}");
            }
            system::commands_stale_now();
            return Some(true);
        }
        let (clock, first_line) = (self.clock, self.first_line.clone());
        match self.s0.as_mut() {
            Some(s0) => {
                if s0.key.check_refresh(clock, &first_line).is_err() {
                    return Some(true);
                }
            }
            // No S₀ (the run took none): no key covers the files read
            // before it, and the journal holds all the run read
            // (`key_cover` is empty), so `changes` checks them all. With no
            // journal either, nothing says the run's inputs are unchanged:
            // another pass, from the format.
            None if self.journal.is_none() => return Some(true),
            None => {}
        }
        let saved = self.journal.clone();
        // (what the last pass found missing and wrote is a change for the
        // next pass: `fixed_created` is the last pass's own)
        let created = std::mem::take(&mut self.fixed_created);
        // (without S₀ no key covers any of it)
        let cover = self
            .s0
            .is_none()
            .then(|| std::mem::take(&mut self.key_cover));
        let r = self.changes();
        if let Some(c) = cover {
            self.key_cover = c;
        }
        self.fixed_created = created;
        self.journal = saved;
        // A file the run wrote before it read it (beamer's `.vrb`) holds
        // what the run itself put there: not an input a pass sees change.
        let own = |p: &str| {
            self.journal.as_ref().is_some_and(|j| {
                j.files
                    .iter()
                    .find(|f| f.path == p)
                    .is_some_and(|f| f.written_before)
            })
        };
        match r {
            Ok((_, changed, bad)) => {
                if bad.is_some() {
                    Some(true)
                } else if changed.iter().all(|p| own(p)) {
                    None
                } else {
                    Some(false)
                }
            }
            Err(_) => Some(true),
        }
    }

    /// The files the last run read, each with the hash of what it read.
    fn read_state(&self) -> Vec<(String, [u64; 2])> {
        let mut v: Vec<(String, [u64; 2])> = vec![];
        if let Some(j) = &self.journal {
            for f in j.files.iter() {
                if f.closed_at.is_some() || f.written_before || v.iter().any(|(p, _)| *p == f.path)
                {
                    continue;
                }
                let h = match &f.content {
                    Some(c) => hash128(c),
                    None => f.hash,
                };
                v.push((f.path.clone(), h));
            }
        }
        v.sort();
        v
    }

    /// The same files as `read_state`, each with the hash of what it holds
    /// now.
    fn disk_state(&self) -> Vec<(String, [u64; 2])> {
        let mut v: Vec<(String, [u64; 2])> = self
            .read_state()
            .into_iter()
            .map(|(p, _)| {
                let h = system::hash_logical(&p).unwrap_or([0, 0]);
                (p, h)
            })
            .collect();
        v.sort();
        v
    }

    /// One pass: from scratch, or from the newest checkpoint before what
    /// changed.
    fn compile_pass(&mut self, t0: Instant, stop_at: Option<usize>) -> Result<Report, String> {
        // (a pass is a run of its own, whatever restores and redoes it
        // makes: what the last one noted in missfont.log stays)
        system::missfont_run_starts();
        crate::pdftex::take_garbage_read();
        let rep = self.compile_pass_once(t0, stop_at)?;
        if rep.paused || !crate::pdftex::take_garbage_read() {
            return Ok(rep);
        }
        self.garbage_redo(t0, stop_at)
    }

    /// The pass read a destination's unset words where its memory may hold
    /// other words than a run from scratch (`pdftex::garbage`: a comparison
    /// kept the old run's, or a BOX-MEMO replay left out its call's scratch
    /// nodes), so what it read, and its PDF, may differ from scratch's
    /// (lane REVIEW): the pass again from the format, with BOX-MEMO off for
    /// the rest of the session, so that its compiles do not redo themselves
    /// again.
    fn garbage_redo(&mut self, t0: Instant, stop_at: Option<usize>) -> Result<Report, String> {
        if self.opts.debug {
            eprintln!("[incr] a destination's unset words were read in memory not a scratch run's: from the format");
        }
        crate::boxmemo::disable();
        if self.is_dead() {
            self.settle_paused()?;
        }
        let r = self.cold(t0, stop_at, Some(GARBAGE_REDO.into()));
        crate::pdftex::take_garbage_read();
        r
    }

    /// What `abandon_paused` puts back should newer work stop the pass
    /// about to run.
    fn note_before_pass(&mut self) {
        self.before_pass = self
            .g
            .as_mut()
            .map(|g| {
                let history = g.history;
                let l = g.layer();
                (
                    l.aux_done,
                    l.aux_close_rs,
                    (l.aux_point, l.aux_path.clone(), l.aux_at_arm, l.aux_moved),
                    history,
                )
            })
            .map(|(aux_done, aux_close_rs, aux_point, history)| Before {
                s0_retaken: false,
                journal: self.journal.clone(),
                defpatch: self.defpatch.clone(),
                cursor: self.cursor,
                aux_done,
                aux_close_rs,
                aux_point,
                s1_open: self.s1_open,
                owed: self.owed.clone(),
                history,
            });
    }

    fn compile_pass_once(&mut self, t0: Instant, stop_at: Option<usize>) -> Result<Report, String> {
        system::file_trace(|| format!("pass {}", self.pass));
        let owed = (self.reemit_after, self.reemit_pages);
        self.read_files_as_they_are();
        self.held_from = None;
        let (near, rest) = match std::mem::take(&mut self.held_back) {
            true => (owed, std::mem::take(&mut self.reemit_waits)),
            false => ((0, 0), owed),
        };
        (self.reemit_after, self.reemit_pages) = match (near.1, rest.1) {
            (0, _) => rest,
            (_, 0) => near,
            _ => (near.0.min(rest.0), near.1.max(rest.1)),
        };
        self.take_up_outside_writes();
        self.note_before_pass();
        // (retention follows this pass's cursor)
        self.attended = None;
        // No run is paused here: `compile` continues, settles or abandons a
        // paused run before its first pass (each clears `paused`, or
        // returns), and `more_passes` runs a pass only after one that did
        // not pause (`paused` is set only with the report's `paused`, in
        // `after_run`, and the loop returns on it). (A cold run for "a
        // compile arrived while one was paused" stood here; no test ever
        // reached it, lane TEST-GAPS. The paused-run tests check this in
        // debug builds.)
        debug_assert!(self.paused.is_none(), "a pass began with a run paused");
        if let Some(why) = self.force_cold.take() {
            return self.cold(t0, stop_at, Some(why));
        }
        // The disk refused an output of the last run (a full disk): what
        // it left follows from no input, so no state of it is restored, and
        // a compile with nothing changed runs again (#1612)
        if let Some(why) = system::take_output_refused() {
            return self.cold(t0, stop_at, Some(why));
        }
        // #2291 (Commander ruling): with `-recorder` every pass runs from the
        // format, so its `.fls` lists every file a from-scratch run opens
        if system::run().recorder {
            return self.cold(t0, stop_at, Some("-recorder".into()));
        }
        let (clock, first_line) = (self.clock, self.first_line.clone());
        let Some(s0) = self.s0.as_mut() else {
            return self.cold(t0, stop_at, None);
        };
        // A restart before S₀ (an edit in the preamble), with what changed.
        // (merging #1551 with #1552: a clean check keeps the signatures it
        // verified another way, `Key::check_refresh`; a failed one, or a
        // file written before S₀ that another program changed, tries the
        // preamble's checkpoints before running cold)
        let mut pre: Option<(CheckpointId, Vec<Edit>, Vec<String>)> = None;
        let s0_check = s0.key.check_refresh(clock, &first_line);
        // (tests: a save that lands just after the check,
        // `FLASHTEX_TEST_SAVE_AFTER_KEY`: its `.next` file renamed over it)
        if let Some(p) = std::env::var_os("FLASHTEX_TEST_SAVE_AFTER_KEY") {
            let mut next = p.clone();
            next.push(".next");
            let _ = std::fs::rename(next, p);
        }
        if let Err(why) = s0_check.and_then(|()| self.written_before_s0_changed_outside()) {
            // (S₁ opened from disk: no checkpoint before S₀, and no history
            // before S₁ to converge with)
            if self.s1_open.is_some() {
                return self.cold(t0, stop_at, Some(why));
            }
            match self.preamble_restart() {
                Ok(p) => pre = Some(p),
                Err(no) => {
                    if self.opts.debug {
                        eprintln!("[incr] no restart in the preamble: {no}");
                    }
                    return self.cold(t0, stop_at, Some(why));
                }
            }
        }
        let key_s = t0.elapsed().as_secs_f64();
        let s0_id = self.s0.as_ref().map(|s| s.id).ok_or("no S0")?;
        let pre_r = pre.as_ref().map(|p| p.0);
        let changes = match pre {
            // (`preamble_restart` ran `changes`)
            Some((_, e, c)) => Ok((e, c, None)),
            None => self.changes(),
        };
        self.dirs_checked = self.dirs_seen.clone();
        // A provisional first pass (`compile`): its fixed inputs changed.
        // Otherwise what it held back of `reemit_from` is its own again.
        if self.pass == 1 && std::mem::take(&mut self.provisional_due) {
            if self.fixed_changed && changes.is_ok() {
                self.fixed_before = None;
                self.provisional = true;
                if self.opts.debug {
                    eprintln!(
                        "[incr] provisional: the last run's own outputs changed since it read them"
                    );
                }
                if let Some(c) = self.on_provisional.clone() {
                    c(None);
                }
            } else {
                let later = self.reemit_later.take();
                self.reemit_from = self.earlier_ck(self.reemit_from, later);
                // (unchanged, they changed nothing `changes` found)
                if let Some((f, c)) = self.fixed_before.take() {
                    self.fixed_inputs = f;
                    self.fixed_created = c;
                }
            }
        }
        // (cleared when this pass has run; a cold run below uses them)
        let fixed = self.fixed_inputs.clone();
        let (mut edits, mut changed, bad_lookup) = match changes {
            Ok(x) => x,
            Err(why) => return self.cold(t0, stop_at, Some(why)),
        };
        // A pass that may not end a compile on a stopped one's view
        // (`base_force`): the files the kept run read otherwise than the
        // last complete compile left them are changed files to it. It
        // restarts before their first read (not from the `.aux` point's
        // re-read, `l5_restart`, which reads the disk), and they are put
        // back as that compile left them. (Cleared when this pass has run,
        // as the fixed inputs; a cold run below takes them.)
        let force = self.base_force.clone();
        let stopped = self.stopped_base;
        let forced = !force.is_empty();
        for (p, _) in &force {
            if !changed.contains(p) {
                changed.push(p.clone());
            }
        }
        if self.opts.debug && forced {
            let what: Vec<(&str, bool)> = force
                .iter()
                .map(|(p, c)| (p.as_str(), c.is_some()))
                .collect();
            eprintln!(
                "[incr] as the last complete compile left them, from before their reads: {what:?}"
            );
        }
        let changes_s = t0.elapsed().as_secs_f64() - key_s;
        // S₀'s key was checked before `changes` looked again: a file open
        // at S₀ saved in between (an editor's save racing the compile) has
        // an edit S₀ consumed, which no restart at or after S₀ undoes, and
        // `changes` took the new text in, so the next key check finds it
        // too late (edit fuzz, lane fuzz-2: a `\usepackage` saved as a
        // beamer document's compile began, read at the old offsets)
        if pre_r.is_none() {
            if let Some(why) = self.s0_consumed_an_edit(&edits) {
                return self.cold(t0, stop_at, Some(why));
            }
        }
        // pages an abandoned run shipped are to be shipped again (from a
        // retained restart point of this engine at or after S₀, which has a
        // page count; where that one is no longer kept, or comes after an
        // owed page, from the last one that does not)
        let from = self.reemit_from.take();
        let ids = self.g.as_ref().map(|g| g.checkpoints()).unwrap_or_default();
        let ids = &ids[ids.iter().position(|&i| i == s0_id).unwrap_or(ids.len())..];
        let owes = self.reemit_pages > 0;
        let early = |id: &CheckpointId| {
            let n = self.ck_pages.get(id);
            n.is_some_and(|&n| !owes || n <= self.reemit_after)
        };
        let reemit = from
            .filter(|e| ids.contains(e) && early(e))
            .or_else(|| ids.iter().rev().copied().find(|id| owes && early(id)))
            .or(owes.then_some(s0_id));
        if self.pass == 1 && self.pass_user && pre_r.is_none() && !forced && bad_lookup.is_none() {
            self.hold_back(&mut edits, &mut changed, reemit, near)?;
            if self.held_back {
                self.reemit_waits = rest;
                (self.reemit_after, self.reemit_pages) = near;
            }
        }
        // A command an earlier compile ran reads what no journal lists: a
        // run from scratch runs it again, on the files as they are now
        // (`system::stale_command_before`). The run goes on from a
        // checkpoint before it (`Globals::restorable`), or from scratch.
        let stale_command = system::stale_command_before(usize::MAX);
        // An output the last run wrote that another program changed or
        // removed since (its PDF, its log, a file a page writes and never
        // reads) is no unchanged compile: a run from scratch writes it
        // again. The run goes on from a checkpoint that can give it back
        // (`Globals::restorable`), or from scratch.
        let outputs_changed = system::closed_output_changed(usize::MAX, &[]);
        if self.opts.debug {
            if let Some(why) = stale_command.as_ref().or(outputs_changed.as_ref()) {
                eprintln!("[incr] not unchanged: {why}");
            }
        }
        if changed.is_empty()
            && bad_lookup.is_none()
            && reemit.is_none()
            && self.reemit_pages == 0
            // (a stopped run was kept, and the text is again as it read it:
            // the rest of the document is still to be typeset)
            && !self.unfinished
            && stale_command.is_none()
            && outputs_changed.is_none()
        {
            // (no run takes the fixed inputs: what the last one wrote since it
            // read them is a change for the passes after this, `dirty`)
            self.fixed_inputs.clear();
            self.fixed_created.clear();
            self.stopped_base = false;
            // (the status the run kept ended with: an unchanged compile of
            // a document with errors has them still, as a run from
            // scratch reports; lane fuzz-3)
            let status = self.g.as_ref().map_or(0, |g| i32::from(g.history > 1));
            return Ok(Report {
                mode: "unchanged".into(),
                status,
                pages: self.pages.len(),
                total_s: t0.elapsed().as_secs_f64(),
                ..Report::default()
            });
        }
        let mut l5 = vec![];
        let l5r = match pre_r {
            Some(_) => None,
            // (S₁ opened from disk: the read-set before it is not this
            // process's; a changed `.aux` restarts at S₀)
            None if self.s1_open.is_some() => None,
            None if forced => None,
            None => self.l5_restart(&edits, &changed, bad_lookup, &mut l5),
        };
        let mut ordinary = None;
        let (mut r, mut patch) = match (pre_r, l5r) {
            (Some(r), _) => (r, None),
            (None, Some((r, p))) => (r, Some(p)),
            (None, None) => {
                let r = self
                    .restart_point(&edits, &changed, bad_lookup)
                    .unwrap_or(s0_id);
                ordinary = Some(r);
                (r, None)
            }
        };
        // A provisional pass with an edit to restart at leaves an earlier
        // re-send point (an abandoned background pass's, from near the
        // start) to the passes after it, which re-typeset from there anyway
        // (`reemit_later`); with nothing else changed it restarts there.
        let defer_reemit = self.provisional
            && self.pass == 1
            && !(edits.is_empty() && changed.is_empty() && bad_lookup.is_none());
        if let Some(e) = reemit {
            let g = self.g.as_mut().unwrap();
            let ids = g.checkpoints();
            let pos = |id: CheckpointId| ids.iter().position(|&i| i == id);
            // (a ladder's fill restarts at its rung, after S₀, when nothing
            // changed: lane REOPEN)
            let fill_at_rung = self.s1_filling
                && edits.is_empty()
                && changed.is_empty()
                && bad_lookup.is_none()
                && patch.is_none()
                && pos(e) > pos(r);
            if fill_at_rung {
                r = e;
            } else if pos(e) < pos(r) && defer_reemit {
                let later = self.reemit_later.take();
                self.reemit_later = self.earlier_ck(later, Some(e));
            } else if pos(e) < pos(r) {
                // (an earlier restart is always sound; one before the end of
                // the `.aux` read reads the `.aux` itself)
                let q = g.layer().aux_done.and_then(pos);
                if q.is_none_or(|q| pos(e) < Some(q)) {
                    patch = None;
                }
                r = e;
            }
        }
        self.restart_page = self.ck_pages.get(&r).copied();
        // A run from before a fixed input's read reads it: as the run it
        // stands for read it (not the unfinished run's rewrite)
        if self.opts.debug {
            eprintln!(
                "[incr] fixed inputs {fixed:?}, restart {r} (anchor {:?}; an .aux appeared: {}; bad lookup {bad_lookup:?}; changed {changed:?})",
                self.s0.as_ref().map(|s| s.id),
                self.aux_appeared
            );
        }
        // (written after the restore, in `incremental`: the restore keeps
        // the old run's bytes of the files it wrote from the disk, and a
        // fixed input it rewrote holds them until then)
        let mut fixed_writes: Vec<(String, KeptBytes)> = vec![];
        // (the fixed inputs the run from `r` reads from their start)
        let mut unread: Vec<String> = vec![];
        if !fixed.is_empty() {
            if let (Some(j), Some(g)) = (self.journal.as_ref(), self.g.as_mut()) {
                let rr = g.record_of(r)?.reads.0;
                if self.opts.debug {
                    let at: Vec<(usize, &str, bool)> = j
                        .files
                        .iter()
                        .enumerate()
                        .filter(|(_, f)| fixed.contains(&f.path))
                        .map(|(i, f)| (i, f.path.as_str(), f.content.is_some()))
                        .collect();
                    eprintln!("[incr] restart reads {rr}; fixed reads {at:?}");
                }
                let rec = g.record_of(r)?;
                for p in &fixed {
                    // the run reads it: open for input at the restart
                    // point, or opened again after it
                    let open = rec
                        .files
                        .iter()
                        .any(|f| matches!(&f.stream, Stream::In { path, .. } if path == p));
                    let later = j
                        .files
                        .iter()
                        .enumerate()
                        .any(|(i, f)| f.path == *p && f.closed_at.is_none() && i >= rr);
                    let content = j
                        .files
                        .iter()
                        .find(|f| f.path == *p)
                        .and_then(|f| f.content.clone());
                    // Open for output at the restart point (past
                    // `\begin{document}`'s read and `\openout` of the
                    // `.aux`): the run reads only what it writes itself
                    // from there, and the restore keeps the first bytes
                    // its stream wrote -- the content as read would put
                    // the previous pass's bytes in their place.
                    let written = rec.files.iter().any(|f| {
                        matches!(&f.stream, Stream::Out { path, .. }
                            if system::out_key(path) == system::out_key(p))
                    });
                    if written {
                        system::file_trace(|| format!("fixed {p}: open for output at {r}"));
                    }
                    if (open || later) && !written {
                        if let Some(c) = content {
                            fixed_writes.push((p.clone(), Some(c)));
                        }
                        if !open
                            && !j.files[..rr.min(j.files.len())]
                                .iter()
                                .any(|f| f.path == *p)
                        {
                            unread.push(p.clone());
                        }
                    }
                }
            }
        }
        // (the restart is before their first read)
        for (p, c) in force {
            fixed_writes.retain(|(q, _)| *q != p);
            fixed_writes.push((p, c));
        }
        // A file of `base_redo` the run from `r` reads from its start: as
        // the last complete compile left it (no pass more for it)
        let mut resolved: Vec<String> = vec![];
        for (p, c) in self.base_redo.iter().filter(|(p, _)| unread.contains(p)) {
            fixed_writes.retain(|(q, _)| q != p);
            fixed_writes.push((p.clone(), c.clone()));
            resolved.push(p.clone());
        }
        if stopped && !self.fixed_created.is_empty() {
            fixed_writes.extend(self.created_before(Some(r))?.into_iter().map(|p| (p, None)));
        }
        // A pass from the anchor because an `.aux` appeared where the last
        // run found none (a first compile's second pass, lane COLD-OPEN):
        // `\document`'s read of it defines what the last run never had
        // (LaTeX's `\@abspage@last`, the labels), which stays in the state,
        // so no later state is the last run's and every convergence test
        // would fail -- at up to ~50 ms each, a second of a 1,000-page pass.
        self.no_tests =
            self.aux_appeared && Some(r) == self.s0.as_ref().map(|s| s.id) && patch.is_none();
        self.hold_old = self.no_tests && self.s1_open.is_none();
        // S₁ or a ladder opened from disk (lane COLD-OPEN): the history
        // between S₀ and the first stored rung is not this process's. A
        // restart at S₀ runs from it keeping nothing of the old run (as a
        // fresh open of S₀ does), but the fill: the pages before a rung with
        // nothing changed, which converges with that rung's run like any run
        // (`s1_fill`). A restart after S₀ is at a stored rung or at a
        // checkpoint this process took, and runs as usual.
        let s1_open = self.s1_open.is_some();
        let mut from_stored = false;
        if s1_open && r == s0_id {
            let fill = self.s1_filling
                && edits.is_empty()
                && changed.is_empty()
                && bad_lookup.is_none()
                && patch.is_none();
            if !fill {
                self.no_tests = true;
                from_stored = true;
            }
        }
        let find_s = t0.elapsed().as_secs_f64();
        if pre_r.is_some() {
            // S₀ is taken again by this run (`after_run`, `take_s0`)
            self.s0 = None;
            self.key_cover = (0, vec![]);
            if let Some(b) = self.before_pass.as_mut() {
                b.s0_retaken = true;
            }
        }
        // READ-REVALIDATE: a later restart point, if what holds this one
        // back left nothing behind (`crate::revalidate`). Not while the pages
        // before a stored S₁ are still to be filled; where the fills are
        // skipped (a reopen that showed its kept pages) `s1_open` stays for
        // the whole session, and every key restarted where its chapter's
        // file is opened: page 261 for page 272 of Infinite Descent.
        let s1_pending = self.s1_fills_pending();
        let probe =
            if ordinary == Some(r) && patch.is_none() && !forced && !self.no_tests && !s1_pending {
                self.revalidation(r, &edits, &changed, bad_lookup, &[])
            } else {
                None
            };
        // A whole read between `\document`'s start and the anchor, left out
        // of S₀'s key (`host::whole_after_arm`), whose file changed: the run
        // restarts where `\document` starts, and keeps the restart above
        // only if it reaches the anchor in the old run's state
        // (`arm_window`). From an S₀ opened from disk there is nothing to
        // compare with: the run is from the format, and takes S₀ again. (It
        // went on from S₀, whose key kept the `.aux`'s old length: the next
        // open refused it and every point stored over it.)
        let arm = if pre_r.is_none() && (!self.no_tests || from_stored) {
            match self.arm_window(&edits, &changed, bad_lookup) {
                Ok(a) => a,
                Err(why) => return self.cold(t0, stop_at, Some(why)),
            }
        } else {
            None
        };
        // What held the last keystroke here back left nothing behind: this
        // one goes on from `P2` at once and compares when its run is
        // complete (`compare_owed`), after the edited page instead of
        // before it (REVALIDATE.md §10).
        let p0 = r;
        let (r, probe, trusted) = match probe {
            Some(pr) if arm.is_none() && self.trusts(&pr, &fixed) => {
                let p2 = pr.p2;
                if self.opts.debug {
                    eprintln!(
                        "[incr] restart at {p2} instead of {r}, the comparison after the run"
                    );
                }
                if self.pass == 1 && self.revalidated_to.is_none() {
                    self.revalidated_to = Some((r, p2));
                }
                let next = self.revalidation(p2, &edits, &changed, bad_lookup, &pr.windows);
                self.owed = Some(std::rc::Rc::new(pr));
                (p2, next, true)
            }
            probe => (r, probe, false),
        };
        if let Some(from) = self.held_from.take() {
            // (from `P0`, it may well go on from a later `P2`)
            if from != r && from != p0 {
                let why = format!("the typed edit's pass at {r}, not {from}");
                return self.cold(t0, stop_at, Some(why));
            }
            // (pages an abandoned run shipped before `P2` wait too)
            if trusted && reemit.is_some() {
                let later = self.reemit_later.take();
                self.reemit_later = self.earlier_ck(later, reemit);
            }
        }
        let rep = match arm {
            Some((a, mut pr)) => {
                pr.p2 = r;
                pr.then_patch = patch;
                pr.then_probe = probe.map(Box::new);
                // (S₀ is taken again, as by a preamble restart, unless the
                // comparison holds: then it is put back)
                let s0 = self.s0.take();
                let cover = std::mem::take(&mut self.key_cover);
                let retaken = self.before_pass.as_ref().is_some_and(|b| b.s0_retaken);
                if let Some(b) = self.before_pass.as_mut() {
                    b.s0_retaken = true;
                }
                let state = self.g.as_mut().map(|g| g.anchor_state());
                self.anchor_saved = Some((s0, cover, retaken, state));
                let rep = self.incremental(
                    t0,
                    a,
                    edits,
                    changed,
                    stop_at,
                    find_s,
                    None,
                    fixed_writes,
                    true,
                    Some(pr),
                );
                self.anchor_saved = None;
                rep
            }
            None => self.incremental(
                t0,
                r,
                edits,
                changed,
                stop_at,
                find_s,
                patch,
                fixed_writes,
                pre_r.is_some(),
                probe,
            ),
        };
        self.fixed_inputs.clear();
        self.fixed_created.clear();
        self.base_force.clear();
        self.stopped_base = false;
        self.base_redo.retain(|(p, _)| !resolved.contains(p));
        let mut rep = rep?;
        rep.revalidated_after = trusted;
        rep.key_s = key_s;
        rep.changes_s = changes_s;
        rep.l5 = l5;
        Ok(rep)
    }

    /// The files of `fixed_created` (made by the run this pass stands for,
    /// after a lookup of them found nothing) that the run from `r` looks
    /// for again: on disk they hold that unfinished compile's output, and
    /// the lookup must find nothing again, as the run it stands for found
    /// (a `.toc` a stopped compile's first pass made, `\tableofcontents`
    /// before the edit). `stopped_base`. `None`: a run from the format.
    fn created_before(&mut self, r: Option<CheckpointId>) -> Result<Vec<String>, String> {
        let from = match (r, self.g.as_mut()) {
            (Some(r), Some(g)) => g.record_of(r)?.reads.1,
            (Some(_), None) => return Ok(vec![]),
            (None, _) => 0,
        };
        let Some(j) = self.journal.as_ref() else {
            return Ok(vec![]);
        };
        let name_of = |p: &str| {
            std::path::Path::new(p)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        };
        let names: std::collections::HashSet<String> = self
            .fixed_created
            .iter()
            .filter_map(|k| name_of(k))
            .collect();
        let mut verify = crate::lookupproof::Verifier::new();
        let mut v: Vec<String> = vec![];
        for l in j.lookups.iter().skip(from) {
            if l.found.is_some()
                || !name_of(&l.name)
                    .is_some_and(|n| names.contains(&n) || names.contains(&format!("{n}.tex")))
            {
                continue;
            }
            if let Some(p) = verify.lookup_again_deps(l).0 {
                // (one another program has written since is not that
                // output, and is not the engine's to remove)
                if self.fixed_created.contains(&system::out_key(&p))
                    && !v.contains(&p)
                    && system::outside_change(&p).is_none()
                {
                    v.push(p);
                }
            }
        }
        if self.opts.debug && !v.is_empty() {
            eprintln!(
                "[incr] made by the stopped compile after a lookup the restart is before: {v:?}"
            );
        }
        Ok(v)
    }

    /// L5 (DESIGN.md §5.5; `crate::readset`): when files only the `.aux`
    /// read at the `.aux` point read have changed, re-run that read alone,
    /// find which entries' meanings changed, and restart at the newest
    /// checkpoint before the first read of one of them (and before every
    /// other change), with the new meanings put in. `None`: not
    /// applicable, or the change is not one `aux_delta` describes (`note`
    /// says why): the caller restarts from before the `.aux` read.
    fn l5_restart(
        &mut self,
        edits: &[Edit],
        changed: &[String],
        bad_lookup: Option<usize>,
        note: &mut Vec<String>,
    ) -> Option<(CheckpointId, std::sync::Arc<crate::readset::Patch>)> {
        if std::env::var_os("FLASHTEX_NO_L5").is_some() {
            return None;
        }
        let g = self.g.as_mut()?;
        let (p_aux, q) = {
            let l = g.layer();
            match (l.aux_point, l.aux_done) {
                (Some(a), Some(b)) => (a, b),
                (a, b) => {
                    if changed.iter().any(|p| p.ends_with(".aux")) {
                        note.push(format!(
                            "no .aux point ({a:?}) or no end of its read ({b:?})"
                        ));
                    }
                    return None;
                }
            }
        };
        let ids = g.checkpoints();
        let pos = |id: CheckpointId| ids.iter().position(|&i| i == id);
        let (Some(pp), Some(pq)) = (pos(p_aux), pos(q)) else {
            note.push("the .aux point or the end of its read is not retained".into());
            return None;
        };
        let rec_p = g.record_of(p_aux).ok()?;
        let rec_q = g.record_of(q).ok()?;
        let end = self.end_point()?;
        let g = self.g.as_mut()?;
        let old_end = g.record_of(end).ok()?.reads.0;
        let j = self.journal.as_ref()?;
        // a changed file read inside the `.aux` read and not after it (but
        // by `\end{document}`, which always re-runs); reads before the
        // `.aux` point are LaTeX's `\IfFileExists` tests, which the anchor
        // stands for (`restart_point` takes it as good)
        let aux_path = g.layer().aux_path.clone();
        let in_aux_read = |path: &str| {
            // the `.aux` the `.aux` point opened, or a file the read opened
            // (an `\include`d part's `.aux`)
            let entries: Vec<usize> = j
                .files
                .iter()
                .enumerate()
                .filter(|(i, f)| f.path == path && *i < old_end)
                .map(|(i, _)| i)
                .collect();
            let inside = |i: usize| rec_p.reads.0 <= i && i < rec_q.reads.0;
            (aux_path.as_deref() == Some(path)
                || entries
                    .iter()
                    .any(|&i| inside(i) && j.files[i].closed_at.is_none()))
                && entries.iter().all(|&i| i < rec_q.reads.0)
        };
        let (aux, others): (Vec<String>, Vec<String>) =
            changed.iter().cloned().partition(|p| in_aux_read(p));
        if aux.is_empty() {
            if changed.iter().any(|p| p.ends_with(".aux")) {
                let reads: Vec<(usize, &str, Option<u64>)> = j
                    .files
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| f.path.ends_with(".aux"))
                    .map(|(i, f)| (i, f.path.as_str(), f.closed_at))
                    .collect();
                note.push(format!(
                    "the changed .aux is read outside the .aux read [{}, {}) (end {old_end}): {reads:?}; changed {changed:?}",
                    rec_p.reads.0, rec_q.reads.0
                ));
            }
            return None;
        }
        let r_files = self.restart_point(edits, &others, bad_lookup)?;
        let g = self.g.as_mut()?;
        let ids = g.checkpoints();
        let pos = |id: CheckpointId| ids.iter().position(|&i| i == id);
        if pos(r_files)? < pq {
            // another change is before the `.aux` read ends: re-read it all
            note.push("another change is before the end of the .aux read".into());
            return None;
        }
        let _ = pp;
        let before = self
            .defpatch
            .get(&q)
            .map(|v| {
                v.iter()
                    .fold(crate::readset::Patch::default(), |a, p| a.then(p))
            })
            .unwrap_or_default();
        let t = Instant::now();
        let patch = match self.aux_patch(p_aux, q, &before) {
            Ok(p) => p,
            Err(e) => {
                note.push(format!("re-read from the .aux point: {e}"));
                return None;
            }
        };
        let g = self.g.as_mut()?;
        let keys = patch.keys();
        let (first, close) = {
            let l = g.layer();
            (
                l.rs.first_read(l.aux_close_rs.unwrap_or(usize::MAX), &keys),
                l.aux_close_rs,
            )
        };
        if std::env::var_os("FLASHTEX_L5_DEBUG").is_some() {
            let l = g.layer();
            for (n, _) in &patch.defs {
                let k = n.key();
                let at: Vec<usize> =
                    l.rs.events
                        .iter()
                        .enumerate()
                        .filter(|(_, e)| e.name == k)
                        .map(|(i, _)| i)
                        .collect();
                eprintln!(
                    "[l5] {n}: events {at:?} (close {close:?}, {} events)",
                    l.rs.len()
                );
            }
        }
        close?;
        let ids = g.checkpoints();
        let r_d = match first {
            Some(i) if i < rec_q.rs => {
                note.push(format!(
                    "{} entries changed; one is read right after the .aux read: re-read from the .aux point",
                    patch.defs.len()
                ));
                return None;
            }
            Some(i) => {
                // the newest checkpoint from Q on taken before event i
                let mut best = q;
                for &id in &ids[pq..] {
                    match g.record_of(id) {
                        Ok(rec) if rec.rs <= i => best = id,
                        _ => {}
                    }
                }
                best
            }
            None => self.end_point()?,
        };
        let r = if pos(r_d)? < pos(r_files)? {
            r_d
        } else {
            r_files
        };
        note.push(format!(
            "{} entries changed ({}), first read at event {:?}; restart at page {} ({:.1} ms to find)",
            patch.defs.len(),
            patch
                .defs
                .iter()
                .take(4)
                .map(|(n, _)| n.to_string())
                .collect::<Vec<_>>()
                .join(" "),
            first,
            self.ck_pages.get(&r).copied().unwrap_or(0),
            1000.0 * t.elapsed().as_secs_f64()
        ));
        Some((r, std::sync::Arc::new(patch)))
    }

    /// Re-run the `.aux` read alone (from the `.aux` point `p_aux` to
    /// `Point::AuxDone`), compare its end with the old run's `q`
    /// (`readset::aux_delta`), and go back to the old run.
    fn aux_patch(
        &mut self,
        p_aux: CheckpointId,
        q: CheckpointId,
        before: &crate::readset::Patch,
    ) -> Result<crate::readset::Patch, String> {
        let journal = self.journal.clone().ok_or("no journal")?;
        let g = self.g.as_mut().ok_or("no engine")?;
        let rec_p = g.record_of(p_aux)?;
        let (close0, done0) = {
            let l = g.layer();
            (l.aux_close_rs, l.aux_done)
        };
        system::record_reads_into(Some(truncate_journal(
            &journal,
            rec_p.reads,
            rec_p.effects_len,
            &self.dirs_checked,
        )));
        if let Err(e) = g.restore(p_aux) {
            system::record_reads_into(None);
            return Err(format!("cannot restore the .aux point: {e}"));
        }
        // (the meanings a restore of it puts in: PREAMBLE-PATCH's, `PrePatch`)
        for p in self.defpatch.get(&p_aux).cloned().unwrap_or_default() {
            if let Err(e) = crate::readset::apply_patch(g, &p) {
                system::record_reads_into(None);
                let _ = g.reattach_pending();
                return Err(format!("cannot patch the .aux point: {e}"));
            }
        }
        let rec_p_str = g.str_ptr;
        {
            let l = g.layer();
            l.aux_armed = true;
            l.aux_done = None;
        }
        let saved_obs = g.layer().observer.take();
        g.layer().observer = Some(Box::new(StopAt(Point::AuxDone)));
        let st = g.resume_to_end();
        g.layer().observer = saved_obs;
        let result = (|| -> Result<crate::readset::Patch, String> {
            let st = st?;
            if st != STOPPED {
                return Err("the .aux read did not end".into());
            }
            let q_new = g
                .layer()
                .aux_done
                .ok_or("no checkpoint after the .aux read")?;
            let new = g.record_of(q_new)?;
            let old = g
                .pending_record(q)
                .ok_or("no record of the old .aux read")?;
            if !new.cstate.same_as(&old.cstate)
                || new.effects_len != old.effects_len
                || new.tex_input_type != old.tex_input_type
                || new.files.len() != old.files.len()
            {
                return Err("the .aux read left other host state".into());
            }
            for (a, b) in new.files.iter().zip(&old.files) {
                match (&a.stream, &b.stream) {
                    (
                        Stream::Out {
                            path,
                            len: ln,
                            at: an,
                        },
                        Stream::Out {
                            path: p2,
                            len: lo,
                            at: ao,
                        },
                    ) => {
                        if path != p2 {
                            return Err(format!("{path} and {p2} open"));
                        }
                        if ln.checked_sub(*an) != lo.checked_sub(*ao) {
                            return Err(format!("a stream on {path} is elsewhere"));
                        }
                        let from = rec_p.files.iter().find_map(|f| match &f.stream {
                            Stream::Out { path: pp, len, .. } if pp == path => Some(*len),
                            _ => None,
                        });
                        let Some(from) = from else {
                            return Err(format!("{path} opened by the .aux read"));
                        };
                        let nb = read_range(path, from, *ln).ok_or("cannot read the output")?;
                        let ob = g
                            .pending_old_bytes(path, from, *lo)
                            .ok_or("the old output is not kept")?;
                        if nb != ob {
                            return Err(format!("the .aux read wrote other bytes to {path}"));
                        }
                    }
                    (x, y) => {
                        if (a.buf, &a.line, a.pos, a.have_line, a.at_eof, a.err)
                            != (b.buf, &b.line, b.pos, b.have_line, b.at_eof, b.err)
                        {
                            return Err("a file's lookahead differs".into());
                        }
                        match (x, y) {
                            (
                                Stream::In { path, offset },
                                Stream::In {
                                    path: p2,
                                    offset: o2,
                                },
                            ) => {
                                if path != p2 || offset != o2 {
                                    return Err(format!(
                                        "reading {path} at {offset}, the old run {p2} at {o2}"
                                    ));
                                }
                            }
                            (x, y) if x != y => return Err("a file stream differs".into()),
                            _ => {}
                        }
                    }
                }
            }
            let term = system::terminal_bytes();
            let nt = term
                .get(rec_p.terminal_len..new.terminal_len)
                .unwrap_or(&[])
                .to_vec();
            let ot = g
                .pending_old_terminal(rec_p.terminal_len, old.terminal_len)
                .ok_or("the old terminal is not kept")?;
            if nt != ot {
                return Err("the .aux read printed something else".into());
            }
            let d = g.diff_pending(q)?;
            let (patch, back) = crate::readset::aux_delta(g, &d, before, &|g, w| dead_word(g, w))?;
            if std::env::var_os("FLASHTEX_L5_DEBUG").is_some() {
                let old = crate::readset::View::old(g, &d)?;
                let new = crate::readset::View::live(g)?;
                let (so, sn) = (old.str_ptr(), new.str_ptr());
                let from = rec_p_str;
                let list = |v: &crate::readset::View, n: i32| -> Vec<String> {
                    (from..n)
                        .map(|s| String::from_utf8_lossy(&v.string_bytes(s)).into_owned())
                        .collect()
                };
                eprintln!(
                    "[l5] strings since the .aux point: old {:?}\n[l5]   new {:?}",
                    list(&old, so),
                    list(&new, sn)
                );
                for (n, m) in &back.defs {
                    eprintln!("[l5] back {n}: {m:?}");
                    // who else holds its old list
                    if let Some(p) = old.lookup(n) {
                        let e = old.eqtb(p) as u32 as i32;
                        let others: Vec<String> = (1..=crate::readset::EQTB_TOP)
                            .filter(|&q| crate::readset::is_cs_slot(q))
                            .filter(|&q| {
                                q != p
                                    && old.eqtb(q) as u32 as i32 == e
                                    && (old.eqtb(q) >> 48) >= 114
                            })
                            .map(|q| old.name(q).map_or(format!("{q}"), |x| x.to_string()))
                            .take(4)
                            .collect();
                        eprintln!("[l5]   old list {e} also held by {others:?}");
                    }
                }
            }
            let (olds, counts) = {
                let old = crate::readset::View::old(g, &d)?;
                let olds: Vec<Vec<u8>> = (rec_p_str..old.str_ptr())
                    .map(|s| old.string_bytes(s))
                    .collect();
                let c = (
                    old.scalar_i32("cs_count").unwrap_or(0),
                    old.scalar_i32("hash_used").unwrap_or(0),
                    old.scalar_i32("hash_high").unwrap_or(0),
                );
                (olds, c)
            };
            drop(d);
            // Verify: with the old run's meanings put back (and its order of
            // the names the read made), the state is the old run's up to
            // where things were allocated.
            crate::readset::apply_patch(g, &back)?;
            crate::readset::permute_strings(g, rec_p_str, &olds, counts)?;
            let mut chars = crate::marks::Changed::default();
            same_words(
                g,
                q,
                false,
                false,
                true,
                false,
                Box::new(|| false),
                &mut chars,
                None,
                None,
                None,
            )
            .and_then(|n| {
                // (no jump here to carry extra characters into the old
                // run's later states: the sets must be equal)
                if chars.is_empty() {
                    Ok(n)
                } else {
                    Err("pdf_char_used differs".to_string())
                }
            })
            .inspect(|_| {
                // (the old run's states go on with the patch: lane REVIEW)
                if last_lo_differed() {
                    g.taint_pending();
                }
            })
            .map_err(|e| format!("besides {} changed entries: {e}", back.defs.len()))?;
            Ok(patch)
        })();
        system::record_reads_into(None);
        g.reattach_pending()?;
        let l = g.layer();
        l.aux_close_rs = close0;
        l.aux_done = done0;
        l.aux_armed = false;
        self.forget_dropped();
        result
    }

    /// The files that changed since the last run: edits of the user's files
    /// (where their old content is known), every changed path, and the
    /// index of the first lookup that finds something else now.
    #[allow(clippy::type_complexity)]
    fn changes(&mut self) -> Result<(Vec<Edit>, Vec<String>, Option<usize>), String> {
        // (names resolve afresh in every compile: `lineshift::same_path`)
        crate::lineshift::forget_paths();
        // (the files and directories outside the document as the watches
        // vouch for them: `fswatch`)
        let _check = crate::fswatch::check();
        let (key_files, key_open) = self.key_cover.clone();
        let j = self.journal.as_mut().ok_or("no journal")?;
        let mut edits = vec![];
        let mut changed = vec![];
        let mut shifts = vec![];
        // A file the journal lists more than once (read again) is read once.
        let mut now_of: HashMap<String, Option<std::sync::Arc<Vec<u8>>>> = HashMap::new();
        // ... and its signature taken once, after that read (a file written
        // within the racy window, the `.aux`, the edited source, matches no
        // signature: each of its entries took a `stat`, lane T7-FULL10)
        let mut sig_of: HashMap<String, Option<StatSig>> = HashMap::new();
        let fixed = self.fixed_inputs.clone();
        let mut fixed_changed = false;
        // Lane BEAMER: a file every read of which the run had opened for
        // output before (beamer's `.vrb`, written and `\input` by each
        // fragile frame) holds what the run itself put there, not an input
        // the edit changed: a run from a restart point writes it again
        // before it reads it, or finds it as the restart point had it (a
        // checkpoint between two of its instances is restorable only with
        // the instance put back, `checkpoint::rewritten_since`). Its later
        // reads still bound a convergence (the test's `written_read`). One
        // another program changed is changed (`consumed_nothing_changed`).
        // Counted changed, it made every checkpoint after the first fragile
        // frame consumed a changed file: each edit restarted there.
        //
        // (Most entries are as they were, which is all that need be asked of
        // them: whether one is the run's own, or a command's scratch file, is
        // looked up only for the few that are not.)
        // (A file the run writes and reads back over and over is looked at
        // once: within the racy window each look is a `stat`.)
        let mut written: HashMap<&str, Option<StatSig>> = HashMap::new();
        let cover = (key_files, key_open);
        let held = self
            .files_asked
            .take()
            .filter(|h| h.cover == cover && h.asked.holds());
        let recording = held.is_none().then(crate::fswatch::record);
        let (key_files, key_open) = &cover;
        let mut asks = 0;
        let stale: Vec<usize> = j
            .files
            .iter()
            .enumerate()
            // S₀'s key checked the files read before it, except those still
            // open there (only their prefix is keyed).
            .filter(|(i, f)| i >= key_files || key_open.contains(&f.path))
            .filter(|(i, f)| {
                let as_it_was = held.as_ref().is_some_and(|h| {
                    h.files
                        .get(*i)
                        .is_some_and(|g| std::sync::Arc::ptr_eq(g, f))
                        && h.stale.binary_search(i).is_err()
                });
                if as_it_was {
                    return false;
                }
                asks += 1;
                let sig = || crate::fswatch::sig(&f.path);
                let now = match f.written_before {
                    true => *written.entry(f.path.as_str()).or_insert_with(sig),
                    false => sig(),
                };
                now.as_ref() != Some(&f.stat)
            })
            .map(|(i, _)| i)
            .collect();
        self.files_asked = match recording {
            Some(r) => r.finish().map(|asked| FilesAsked {
                asked,
                files: j.files.clone(),
                cover,
                stale: stale.clone(),
            }),
            None => held.filter(|_| asks < FILES_ASKED_NEW),
        };
        let mut own: HashMap<String, bool> = HashMap::new();
        for &i in &stale {
            let p = &j.files[i].path;
            if !own.contains_key(p) {
                let all = j.files.iter().all(|f| f.written_before || f.path != *p);
                own.insert(
                    p.clone(),
                    all && system::outside_change(p).is_none() || is_scratch(j, p),
                );
            }
        }
        // The journal's copy of a file already found to be what the file holds
        // now: one compared with it is done, and an equal one becomes it. (A
        // book's `.aux` is read some ten times by a run, and every run writes
        // it again, so each key compared all its reads, 5 MB for 592 pages.)
        let mut equal: HashMap<String, std::sync::Arc<Vec<u8>>> = HashMap::new();
        for i in stale {
            if own[&j.files[i].path] {
                continue;
            }
            let f = std::sync::Arc::make_mut(&mut j.files_mut()[i]);
            let is_fixed = fixed.contains(&f.path);
            // (a fixed input is taken as the run read it: only whether it
            // changed since is noted, `fixed_changed`)
            if is_fixed && fixed_changed {
                continue;
            }
            // (the host's copy of a file it wrote, else read)
            let now = now_of
                .entry(f.path.clone())
                .or_insert_with(|| {
                    system::known_content(&f.path)
                        .or_else(|| system::read_logical(&f.path).ok().map(std::sync::Arc::new))
                })
                .clone();
            // With the old content at hand, compare bytes (a 1,000-page
            // source is 4 MB: hashing it costs 1.5 ms, comparing 0.2).
            let same = match (&f.content, &now) {
                (Some(old), Some(new)) => {
                    std::sync::Arc::ptr_eq(old, new)
                        || equal
                            .get(&f.path)
                            .is_some_and(|e| std::sync::Arc::ptr_eq(old, e))
                        || old.as_slice() == new.as_slice()
                }
                _ => now.as_deref().map(|n| hash128(n)) == Some(f.hash),
            };
            // (the host's own copy stays: `system::known_edit` knows it)
            if let (true, Some(old), Some(new)) = (same, f.content.as_mut(), &now) {
                if !std::sync::Arc::ptr_eq(old, new) {
                    match equal.get(&f.path) {
                        Some(e) => *old = e.clone(),
                        None => {
                            equal.insert(f.path.clone(), old.clone());
                        }
                    }
                }
            }
            // (`\pdffilemoddate`'s read: the time changing alone changes it;
            // with the same content, an edit of nothing at the file's end,
            // which every whole read has consumed)
            let moved = f
                .stamp
                .is_some_and(|t| system::mtime_secs(&f.path) != Some(t));
            if is_fixed {
                fixed_changed |= !same || moved;
                continue;
            }
            let mut sig_now = || {
                *sig_of
                    .entry(f.path.clone())
                    .or_insert_with(|| StatSig::of(&f.path))
            };
            // (the display list's spans follow the text the run reads: also one
            // it knows, put back since the host moved them for an edit)
            if let (Some(_), Some(n)) = (&f.content, &now) {
                crate::displaylist::catch_up(&f.path, n);
            }
            if same && !moved {
                if let Some(s) = sig_now() {
                    f.stat = s;
                }
                continue;
            }
            if !changed.contains(&f.path) {
                changed.push(f.path.clone());
                match (&f.content, &now) {
                    (Some(old), Some(new)) => {
                        // (the host's edit, when it made `new` out of
                        // this very copy: `system::known_edit`)
                        let e = match system::known_edit(&f.path, old, new) {
                            Some((at, del, ins)) => diff_edit_at(&f.path, old, new, at, del, ins),
                            None => diff_edit(&f.path, old, new.as_slice()),
                        };
                        shifts.extend(crate::lineshift::Shift::pending(
                            &f.path,
                            old,
                            new,
                            e.prefix as usize,
                            e.old_end() as usize,
                            (e.prefix + e.new_mid) as usize,
                        ));
                        edits.push(e)
                    }
                    _ => edits.push(Edit {
                        path: f.path.clone(),
                        prefix: 0,
                        old_mid: u64::MAX / 4,
                        new_mid: u64::MAX / 4,
                    }),
                }
            }
            // The run about to start reads the file as it is now (a restart
            // point is before the change): the journal says so.
            if let Some(n) = now {
                f.stat = sig_now().unwrap_or_default();
                if f.content.is_some() {
                    f.content = Some(n);
                    // what the content hashes to, when a check needs it
                    f.hash = [0, 0];
                } else {
                    f.hash = hash128(&n);
                }
            }
        }
        for p in &changed {
            if !self.touched_files.contains(p) {
                self.touched_files.push(p.clone());
            }
        }
        // Lookups after S₀ (the key checked those before it).
        let s0_lookups = self
            .s0
            .as_ref()
            .and_then(|s| self.g.as_mut().map(|g| (s.id, g)))
            .and_then(|(id, g)| g.record_of(id).ok())
            .map_or(0, |r| r.reads.1);
        let mut bad = None;
        let mut bad_last = None;
        // (before the lookups below: an answer is never older than these)
        // (what `dirs_seen` holds, where nothing it was taken from changed
        // since and it is still about these directories)
        let same_dirs = |seen: &[(String, StatSig)]| {
            seen.len() == j.dirs.len()
                && seen.iter().zip(&j.dirs).all(|(s, d)| s.0 == d.0)
                && self.lookup_dirs.len() <= seen.len()
                && self.lookup_dirs.iter().zip(seen).all(|(l, s)| l == s)
        };
        let dirs_held = self
            .dirs_asked
            .take()
            .filter(|a| same_dirs(&self.dirs_seen) && a.holds());
        let (seen, dirs_same) = if dirs_held.is_some() {
            self.dirs_asked = dirs_held;
            (std::mem::take(&mut self.dirs_seen), true)
        } else {
            let recording = crate::fswatch::record();
            let seen: Vec<(String, StatSig)> = j
                .dirs
                .iter()
                .map(|(d, _)| (d.clone(), system::dep_sig(d).unwrap_or_default()))
                .collect();
            let same = !self.lookup_dirs.is_empty()
                && self
                    .lookup_dirs
                    .iter()
                    .all(|(d, s)| system::dep_sig(d).as_ref() == Some(s));
            self.dirs_asked = recording.finish().filter(|a| same && !a.racy);
            (seen, same)
        };
        if !dirs_same && std::env::var_os("FLASHTEX_FSWATCH_DEBUG").is_some() {
            for (d, s) in &self.lookup_dirs {
                let n = system::dep_sig(d);
                if n.as_ref() != Some(s) {
                    eprintln!("[fswatch] journal dir {d:?} differs: {s:?} now {n:?}");
                }
            }
        }
        // (a lookup the journal lists more than once is made again once)
        let mut again: HashMap<(&str, crate::resolver::Format, Option<bool>), Option<String>> =
            HashMap::new();
        // what the answers made again depend on now (#1562)
        let mut deps: Vec<(String, StatSig)> = vec![];
        // (LOOKUP-SKIP: each lookup checked against what it depends on,
        // and made again only where that does not show its answer)
        let mut verify = crate::lookupproof::Verifier::new();
        self.aux_appeared = false;
        // a lookup kept below with an answer that no longer holds
        // (`fixed_created`)
        let mut kept_stale = false;
        for (i, l) in j
            .lookups
            .iter()
            .enumerate()
            .skip(s0_lookups)
            .filter(|_| !dirs_same)
        {
            let now = again
                .entry((l.name.as_str(), l.format, l.must_exist))
                .or_insert_with(|| {
                    let (now, d) = verify.lookup_again_deps(l);
                    deps.extend(d);
                    now
                });
            if *now != l.found {
                if now.is_none() && l.found.as_deref().is_some_and(|p| is_scratch(j, p)) {
                    continue;
                }
                // (a file the run this pass stands for wrote, which it
                // looked for before and did not find: `fixed_created`)
                if l.found.is_none()
                    && now
                        .as_deref()
                        .is_some_and(|p| self.fixed_created.contains(&system::out_key(p)))
                {
                    kept_stale = true;
                    continue;
                }
                if l.found.is_none() && now.as_deref().is_some_and(|p| p.ends_with(".aux")) {
                    self.aux_appeared = true;
                }
                if self.opts.debug && bad.is_none() {
                    eprintln!(
                        "[incr] lookup {i} of {:?} changed: {:?} -> {now:?}",
                        l.name, l.found
                    );
                }
                // the first bounds the restart point; the last, the
                // convergence (`Obs::test`)
                bad.get_or_insert(i);
                bad_last = Some(i);
            }
        }
        drop(again);
        // A lookup kept with the same answer may depend on more than when
        // the run made it (a directory searched that appeared, an entry
        // kpathsea passes over put beside its answer): the journal, and the
        // signatures the run started now takes over, watch that too.
        let mut seen = seen;
        for (d, s) in deps {
            if !j.dirs.iter().any(|(x, _)| *x == d) {
                j.dirs.push((d.clone(), s));
            }
            if !seen.iter().any(|(x, _)| *x == d) {
                seen.push((d, s));
            }
        }
        // The journal keeps an answer for this pass that the directories,
        // as they are now, no longer give (the `.aux` a stopped first
        // compile wrote, which that run looked for and did not find): the
        // signatures taken above are newer than that answer, so they vouch
        // for no lookup. With them the next check, the directories
        // unchanged since (the pass rewrites the files, it creates none),
        // took every answer as holding and never made that lookup again:
        // the compile ended after one pass, the `.aux` unread (#2186, where
        // the signatures were not racy: more than `RACY_NS` after the
        // stopped run made its files). No signature forces the lookups
        // again (`truncate_journal`).
        if kept_stale {
            for (_, s) in seen.iter_mut() {
                *s = StatSig::default();
                s.racy = true;
            }
        }
        self.changed_lookup_last = bad_last;
        self.fixed_changed = fixed_changed || kept_stale;
        self.line_shifts = shifts;
        self.dirs_seen = seen;
        Ok((edits, changed, bad))
    }

    /// S₀ holds only while the files the run wrote before it, and reads
    /// (after it, or before it), are still the run's own: one another
    /// program changed since (review of #1551, #1578: `\input` of a file the
    /// preamble writes, `filecontents[overwrite]` edited in the editor) is
    /// read in the other program's version by a run from S₀, where a run
    /// from the start writes it again first. `Err` names it; the caller
    /// restarts before the write (`preamble_restart`) or from the format.
    fn written_before_s0_changed_outside(&mut self) -> Result<(), String> {
        let (Some(j), Some(s0), Some(g)) =
            (self.journal.as_ref(), self.s0.as_ref(), self.g.as_mut())
        else {
            return Ok(());
        };
        let n = g.record_of(s0.id)?.reads.2.min(j.outputs.len());
        if n == 0 {
            return Ok(());
        }
        // (a book's journal lists thousands of reads, and the preamble
        // writes a few dozen files, lane FIND-PHASE)
        let mut read: HashMap<String, bool> = j.outputs[..n]
            .iter()
            .map(|o| (system::out_key(o), false))
            .collect();
        let ends = LastBytes::of(j.outputs[..n].iter());
        for f in j.files.iter().filter(|f| ends.may_have(&f.path)) {
            if let Some(r) = read.get_mut(&*system::out_key_of(&f.path)) {
                *r = true;
            }
        }
        for o in &j.outputs[..n] {
            if read.get(&system::out_key(o)) == Some(&true) {
                if let Some(why) = system::outside_change(o) {
                    return Err(why);
                }
            }
        }
        Ok(())
    }

    /// An edit of a file still open at S₀ (only its prefix is keyed,
    /// `key_cover`) that S₀ had read past: the key passed on the text as
    /// it was before the edit. `Some`: why the pass runs cold.
    fn s0_consumed_an_edit(&mut self, edits: &[Edit]) -> Option<String> {
        let (_, open) = &self.key_cover;
        let edits: Vec<&Edit> = edits.iter().filter(|e| open.contains(&e.path)).collect();
        if edits.is_empty() {
            return None;
        }
        let s0 = self.s0.as_ref()?.id;
        let j = self.journal.as_ref()?;
        let rec = self.g.as_mut()?.record_of(s0).ok()?;
        for e in edits {
            let now = j
                .files
                .iter()
                .find(|f| f.path == e.path && f.content.is_some())
                .and_then(|f| f.content.as_deref())
                .map(|v| v.as_slice());
            for f in &rec.files {
                if let Stream::In { path, offset } = &f.stream {
                    if *path == e.path
                        && read_through(*offset, e, now) > e.prefix
                        && !(now.is_none() && self.prefix_as_keyed(path, *offset))
                    {
                        return Some(format!(
                            "{} changed at {} after S0's key was checked (S0 read it to {offset})",
                            e.path, e.prefix
                        ));
                    }
                }
            }
        }
        None
    }

    /// For `s0_consumed_an_edit`, a file the journal keeps no text of (the
    /// run's own `.aux`, which `\document` opens before S₀ and reads its
    /// first line of: the whole file is the edit): whether the version
    /// `changes` took in (`hash`, made from the bytes it read) begins with
    /// the `offset` bytes S₀'s key checked (`Key::prefixes`). Then S₀
    /// consumed nothing the edit changed, whenever the file changed. Without
    /// this, every pass after the one that rewrote the `.aux` ran from the
    /// format.
    fn prefix_as_keyed(&self, path: &str, offset: u64) -> bool {
        let (Some(j), Some(s0)) = (self.journal.as_ref(), self.s0.as_ref()) else {
            return false;
        };
        let Some(taken) = j
            .files
            .iter()
            .find(|f| f.path == path && f.content.is_none())
            .map(|f| f.hash)
        else {
            return false;
        };
        let Some(keyed) = s0
            .key
            .prefixes
            .iter()
            .find(|(p, len, _, _)| p == path && *len == offset)
            .map(|(_, _, h, _)| *h)
        else {
            return false;
        };
        let Ok(now) = std::fs::read(crate::os::name_path(path)) else {
            return false;
        };
        hash128(&now) == taken
            && now.len() as u64 >= offset
            && hash128(&now[..offset as usize]) == keyed
    }

    /// PREAMBLE-FAST: S₀'s key failed. If the run, its clock and its
    /// first line are the same and only the content of files the run read
    /// changed (an edit in the preamble), the newest retained checkpoint
    /// before S₀ that is what a run from the format reaches now: S₀'s key
    /// cut at it. Nothing it consumed changed (the files read before it,
    /// those still open there up to their offset; `consumed_nothing_changed`),
    /// every lookup before it still finds the same, no external command ran
    /// before it (the key's barriers), and it can be restored. With the
    /// edits and changed files over the whole journal. `Err`: why not (the
    /// caller runs from the format).
    fn preamble_restart(&mut self) -> Result<(CheckpointId, Vec<Edit>, Vec<String>), String> {
        self.midline_refill = None;
        if self.opts.preamble_line_s.is_none() {
            return Err("preamble restarts are off".into());
        }
        let s0 = self.s0.as_ref().ok_or("no S0")?;
        s0.key.check_run(self.clock, &self.first_line)?;
        let anchor = s0.id;
        // (the user's files as the last run read them, for `crate::midline`)
        let old: HashMap<String, std::sync::Arc<Vec<u8>>> = self
            .journal
            .as_ref()
            .map(|j| {
                j.files
                    .iter()
                    .filter_map(|f| Some((f.path.clone(), f.content.clone()?)))
                    .collect()
            })
            .unwrap_or_default();
        // every file the run read, those the key covers included
        let cover = std::mem::take(&mut self.key_cover);
        let r = self.changes();
        self.key_cover = cover;
        let (edits, changed, bad_after) = r?;
        if changed.is_empty() {
            return Err("no file the run read changed".into());
        }
        let g = self.g.as_mut().ok_or("no engine")?;
        let j = self.journal.as_ref().ok_or("no journal")?;
        // The lookups before S₀ (`changes` looks at those after it)
        let s0_lookups = g.record_of(anchor)?.reads.1.min(j.lookups.len());
        // Every one of them again, whatever the directories' signatures:
        // those the journal keeps (the working directory, the user files'
        // directories) do not cover every directory a lookup depends on (a
        // `TEXMFHOME` subtree, a dangling link's target: #1562), and a run
        // from the format, which a preamble edit made before this, looked
        // everything up again (review of #1551). Each (name, format, flag)
        // once.
        let mut again: HashMap<(&str, crate::resolver::Format, Option<bool>), Option<String>> =
            HashMap::new();
        let bad_before = j.lookups[..s0_lookups].iter().position(|l| {
            let now = again
                .entry((l.name.as_str(), l.format, l.must_exist))
                .or_insert_with(|| system::lookup_again(l));
            *now != l.found
        });
        let bad = bad_before.or(bad_after);
        self.pre_bad = bad;
        let ids = g.checkpoints();
        let lo = ids
            .iter()
            .position(|&i| i == anchor)
            .ok_or("S0 is not retained")?;
        let first_read = first_reads(j, &changed);
        for &id in ids[..lo].iter().rev() {
            if self.ck_pages.get(&id) != Some(&0) {
                continue;
            }
            let mut rec = g.record_of(id)?;
            // an external command before it: S₀'s key's barriers
            if !system::barriers_before(rec.effects_len).is_empty() {
                continue;
            }
            // PREAMBLE-MIDLINE: a checkpoint in the middle of the main
            // file's line, consumed up to the line's start and read again
            // from there (`crate::midline`)
            let mid = g
                .layer()
                .midlines
                .iter()
                .find(|(i, _)| *i == id)
                .map(|(_, m)| m.clone());
            let now = |p: &str| {
                j.files
                    .iter()
                    .find(|f| f.path == p && f.content.is_some())
                    .and_then(|f| f.content.as_deref())
                    .map(|v| v.as_slice())
            };
            let verdict = crate::midline::check(
                g,
                &rec,
                mid.as_ref(),
                &edits,
                |p| old.get(p).map(|v| v.as_slice()),
                now,
            );
            if self.opts.debug {
                if let Some(m) = &mid {
                    let at = rec.files.get(4).map(|f| &f.stream);
                    eprintln!(
                        "[incr] mid-line checkpoint {id} (line {}, column {}, {at:?}): {verdict:?}",
                        m.line,
                        m.loc - m.start
                    );
                }
            }
            let refill = match verdict {
                crate::midline::Verdict::Stale => continue,
                crate::midline::Verdict::Plain => None,
                crate::midline::Verdict::Refill(f) => {
                    if let Some(Stream::In { offset, .. }) =
                        rec.files.get_mut(4).map(|f| &mut f.stream)
                    {
                        *offset = f.at;
                    }
                    Some(f)
                }
            };
            if !consumed_nothing_changed(j, &first_read, &rec, &edits, &changed, bad) {
                continue;
            }
            if !g.restorable(id) {
                continue;
            }
            self.midline_refill = refill.map(|f| (id, f));
            if self.opts.debug {
                eprintln!(
                    "[incr] preamble restart at {id} ({} of {lo} checkpoints before S0)",
                    ids[..lo].iter().position(|&i| i == id).unwrap_or(0) + 1
                );
            }
            return Ok((id, edits, changed));
        }
        Err("no checkpoint before S0 precedes the change".into())
    }

    /// The newest retained checkpoint (S₀ or later) that consumed nothing
    /// changed: every changed file it had read is one it is still reading,
    /// at an offset at or before the change, or one of which it took nothing
    /// changed (`closed_before`), and every lookup it made still finds the
    /// same. Checkpoints are in the order the run took them, so
    /// their consumption only grows: a binary search finds the last good one
    /// (and a second one, within the edited file, where a read of it closed
    /// long before its `\input` leaves a gap of bad ones).
    fn restart_point(
        &mut self,
        edits: &[Edit],
        changed: &[String],
        bad_lookup: Option<usize>,
    ) -> Option<CheckpointId> {
        let t_rp = Instant::now();
        let debug = self.opts.debug;
        let s0 = self.s0.as_ref()?.id;
        let j = self.journal.as_ref()?;
        let g = self.g.as_mut()?;
        let ids = g.checkpoints();
        let lo = ids.iter().position(|&i| i == s0)?;
        let first_read = first_reads(j, changed);
        let good = |g: &mut Globals, id: CheckpointId| -> bool {
            g.record(id).is_ok_and(|r| {
                consumed_nothing_changed(j, &first_read, r, edits, changed, bad_lookup)
            })
        };
        // ids[lo] (S₀) is good (its key was checked); find the last good.
        let (mut a, mut b) = (lo, ids.len());
        while b - a > 1 {
            let m = (a + b) / 2;
            if good(g, ids[m]) {
                a = m;
            } else {
                b = m;
            }
        }
        // ... that can be restored: not one taken while a file the run
        // rewrites was open for output (beamer's `.vrb` inside a fragile
        // frame; `Globals::restorable`)
        let mut found = a;
        while a > lo && !g.restorable(ids[a]) {
            if debug && a == found {
                let why = g.unrestorable_why(ids[a]).unwrap_or_default();
                eprintln!("[incr] restart point: not {}: {why}", ids[a]);
            }
            a -= 1;
        }
        // The good checkpoints are not always a prefix: a file read long
        // before its `\input` and closed before the edit, in a way
        // `closed_before` does not know, makes the checkpoints between that
        // read and the `\input` bad (a changed file read before them, not
        // open), while those in the file before the edit are good, and the
        // search above stops before the gap. (A `\pdffilesize` read is a
        // read of the whole file, #1724. After it only an edit that keeps
        // the length finds a good checkpoint, and only while the file is not
        // open. LaTeX's `\includeonly` takes the chapter's size, so this
        // finds a point before that; `revalidation` may then find a later
        // one.)
        // With one edited file: the last checkpoint that has not read
        // the file past the edit (not opened yet, then open at or before
        // the edit, then past it: that order only grows), taken when it is
        // later, good and restorable. `good` decides soundness for each
        // checkpoint on its own; this only finds a later one.
        if let ([e], [p]) = (edits, changed) {
            if e.path == *p {
                let now = j
                    .files
                    .iter()
                    .find(|f| f.path == *p && f.content.is_some())
                    .and_then(|f| f.content.as_deref())
                    .map(|v| v.as_slice());
                let past = |g: &mut Globals, id: CheckpointId| -> bool {
                    let Ok(r) = g.record(id) else {
                        return true;
                    };
                    for f in &r.files {
                        if let Stream::In { path, offset } = &f.stream {
                            if path == p {
                                return read_through(*offset, e, now) > e.prefix;
                            }
                        }
                    }
                    j.files[..r.reads.0.min(j.files.len())]
                        .iter()
                        .any(|f| f.path == *p && f.closed_at.is_some_and(|n| n >= e.prefix))
                };
                let (mut c, mut d) = (found, ids.len());
                while d - c > 1 {
                    let m = (c + d) / 2;
                    if past(g, ids[m]) {
                        d = m;
                    } else {
                        c = m;
                    }
                }
                if c > found && good(g, ids[c]) && g.restorable(ids[c]) {
                    if debug {
                        eprintln!(
                            "[incr] restart point: {} of {} checkpoints, in {p} after a lookup of it",
                            c - lo,
                            ids.len() - lo
                        );
                    }
                    (a, found) = (c, c);
                }
            }
        }
        if debug {
            eprintln!(
                "[incr] restart point: {} of {} checkpoints, {} walked back, {:.3} ms",
                a - lo,
                ids.len() - lo,
                found - a,
                t_rp.elapsed().as_secs_f64() * 1e3
            );
        }
        Some(ids[a])
    }

    /// #1896: a revalidation from `p0` held at `P1` with the edits' line
    /// shifts `shifts` (`Obs::probe_shifts`), and the run restarts at `p2`.
    /// The old run's checkpoints after `p0` up to `p2` are now this run's,
    /// but they number lines as the old run did: an earlier opening of an
    /// edited file that the window read past a line-moving edit left lines
    /// of it in the state (a group, a paragraph or a conditional it began),
    /// which the new run holds moved. Each such checkpoint where every
    /// stream on an edited file is still before its edit (as at `p2`:
    /// `revalidate::streams_before_edits`) and where the shift can be put
    /// right (`Shift::dirty`) owes those lines' shift (`Shift::held_only`,
    /// applied at every restore, `p2`'s first); the others are dropped. So
    /// are the old run's diagnostics from `p0` to `p2` moved.
    fn held_shifts(
        &mut self,
        p0: CheckpointId,
        p2: CheckpointId,
        shifts: &[crate::lineshift::Shift],
        edits: &[Edit],
    ) -> Result<(), String> {
        let held: Vec<crate::lineshift::Shift> = shifts
            .iter()
            .filter(|s| !s.tags.is_empty())
            .map(|s| crate::lineshift::Shift {
                held_only: true,
                ..s.clone()
            })
            .collect();
        if held.is_empty() {
            return Ok(());
        }
        let now: HashMap<String, std::sync::Arc<Vec<u8>>> = self
            .journal
            .as_ref()
            .map(|j| {
                edits
                    .iter()
                    .filter_map(|e| {
                        let f = j
                            .files
                            .iter()
                            .find(|f| f.path == e.path && f.content.is_some())?;
                        Some((e.path.clone(), f.content.clone()?))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let g = self.g.as_mut().ok_or("no engine")?;
        let chain = g.checkpoints();
        let pos = |id: CheckpointId| chain.iter().position(|&i| i == id);
        let (Some(a), Some(b)) = (pos(p0), pos(p2)) else {
            return Err("a checkpoint of the window went".into());
        };
        if b <= a {
            return Err("P2 is not after P0".into());
        }
        let (n0, n2) = (g.record_of(p0)?.notes, g.record_of(p2)?.notes);
        let step = Step {
            threshold: 0,
            delta: 0,
            overrides: vec![],
            lines: held.clone(),
        };
        let mut gone = std::collections::HashSet::new();
        for &id in &chain[a + 1..=b] {
            let rec = g.record_of(id)?;
            let ok = crate::revalidate::streams_before_edits(&rec, edits, |p| now.get(p).cloned())
                && !shifts.iter().any(|s| s.dirty(&rec.lines));
            if ok {
                self.reloc.entry(id).or_default().push(&step);
            } else if id == p2 {
                return Err("P2's lines cannot be put right".into());
            } else {
                gone.insert(id);
            }
        }
        if !gone.is_empty() {
            if self.opts.debug {
                eprintln!(
                    "[incr] {} old checkpoints of the window dropped: lines the shift cannot correct",
                    gone.len()
                );
            }
            g.retain_checkpoints(&|i| !gone.contains(&i));
        }
        crate::diag::move_lines_in(n0, n2, &held);
        Ok(())
    }

    /// READ-REVALIDATE (`crate::revalidate`): for the restart point `p0`,
    /// a place `p1` after it to compare at, and the newest checkpoint `p2`
    /// that consumed nothing changed once the reads between `p0` and `p1`
    /// are left out, with every stream on a changed file still before its
    /// change. `p1` is the first that serves of the old run's read points
    /// (`Point::FileRead`) before its next page checkpoint, then that page
    /// checkpoint (within `revalidate::MAX_PAGES` pages). `p2` is after `p1`,
    /// and at least a page past it where `p1` is a page's. `None`: no such
    /// window.
    fn revalidation(
        &mut self,
        p0: CheckpointId,
        edits: &[Edit],
        changed: &[String],
        bad_lookup: Option<usize>,
        prior: &[(usize, usize)],
    ) -> Option<crate::revalidate::Probe> {
        if !crate::revalidate::enabled()
            || edits.is_empty()
            || prior.len() >= crate::revalidate::MAX_CHAIN
        {
            return None;
        }
        let debug = self.opts.debug;
        let base = *self.ck_pages.get(&p0)?;
        let page_p1 = self
            .pages
            .iter()
            .enumerate()
            .skip(base)
            .take(crate::revalidate::MAX_PAGES)
            .find_map(|(i, p)| p.ckpt.map(|c| (i + 1, c)));
        let j = self.journal.as_ref()?;
        let g = self.g.as_mut()?;
        let ids = g.checkpoints();
        let i0 = ids.iter().position(|&i| i == p0)?;
        let i_page = page_p1.and_then(|(_, c)| ids.iter().position(|&i| i == c));
        // The candidates for `P1`, the earliest first: the old run's
        // `Point::FileRead` checkpoints before the page's end (the first
        // `build_page` after a whole read of one of the user's files: both
        // runs reach it alike, and a run restarted at `P0` gets there long
        // before the page's end; lane LATE-EDIT), then that page's own.
        let read_points: std::collections::HashSet<CheckpointId> = g
            .layer()
            .taken
            .iter()
            .filter(|(_, why)| *why == Point::FileRead)
            .map(|(id, _)| *id)
            .collect();
        let until = i_page.unwrap_or_else(|| ids.len().min(i0 + 1));
        let mut candidates: Vec<(CheckpointId, bool)> = ids[(i0 + 1).min(until)..until]
            .iter()
            .filter(|id| read_points.contains(id))
            .map(|&id| (id, true))
            .collect();
        if let Some((_, c)) = page_p1 {
            candidates.push((c, false));
        }
        let now: HashMap<String, std::sync::Arc<Vec<u8>>> = edits
            .iter()
            .filter_map(|e| {
                let f = j
                    .files
                    .iter()
                    .find(|f| f.path == e.path && f.content.is_some())?;
                Some((e.path.clone(), f.content.clone()?))
            })
            .collect();
        let r0 = g.record_of(p0).ok()?;
        let mut chosen = None;
        for (p1, at_read) in candidates {
            let i1 = ids.iter().position(|&i| i == p1)?;
            if i1 <= i0 {
                continue;
            }
            let r1 = g.record_of(p1).ok()?;
            // (a lookup in the window whose answer changed: whether another
            // follows it is unknown)
            if bad_lookup.is_some_and(|b| b < r1.reads.1) {
                return None;
            }
            // (`good(p1)` below asks this too: first, without the journal's
            // copy, as at nearly every keystroke the file typed in is open
            // past the edit there)
            if !crate::revalidate::streams_before_edits(&r1, edits, |p| now.get(p).cloned()) {
                continue;
            }
            let mut windows = prior.to_vec();
            windows.push((r0.reads.0, r1.reads.0));
            let w = crate::revalidate::window_journal(j, &windows);
            let first_read = first_reads(&w, changed);
            let mut good = |id: CheckpointId| -> bool {
                g.record(id).is_ok_and(|r| {
                    consumed_nothing_changed(&w, &first_read, r, edits, changed, bad_lookup)
                        && crate::revalidate::streams_before_edits(r, edits, |p| {
                            now.get(p).cloned()
                        })
                })
            };
            // (a read point before the window's read of the changed file:
            // the next one)
            if !good(p1) {
                continue;
            }
            let (mut a, mut b) = (i1, ids.len());
            while b - a > 1 {
                let m = (a + b) / 2;
                if good(ids[m]) {
                    a = m;
                } else {
                    b = m;
                }
            }
            // (nor past the first page an abandoned run shipped, which a run
            // from there would not ship again: `reemit_after`)
            let ck_pages = &self.ck_pages;
            let owed = (self.reemit_pages > 0).then_some(self.reemit_after);
            let skips = |id| owed.is_some_and(|n| ck_pages.get(&id).is_none_or(|&p| p > n));
            while a > i1 && (skips(ids[a]) || !g.restorable(ids[a])) {
                a -= 1;
            }
            let p2 = ids[a];
            let gain = self.ck_pages.get(&p2).copied().unwrap_or(0);
            let page = if at_read {
                self.ck_pages.get(&p1).copied().unwrap_or(base)
            } else {
                page_p1.map_or(base, |(n, _)| n)
            };
            if debug {
                eprintln!(
                    "[incr] revalidation window: restart {p0} (page {base}), compare at {p1} ({} {page}), then {p2} (page {gain})",
                    if at_read { "a read point after page" } else { "page" }
                );
            }
            // (nothing to gain: P2 no later than the comparison)
            if a <= i1 || (!at_read && gain <= page) {
                continue;
            }
            chosen = Some((p1, r1, windows, page, p2, at_read));
            break;
        }
        let (p1, r1, windows, page, p2, at_read) = chosen?;
        Some(crate::revalidate::Probe {
            windows,
            bad_lookup,
            page,
            at: at_read.then_some(r1.reads.0),
            anchor: None,
            then_patch: None,
            then_probe: None,
            alone: false,
            from: p0,
            p1,
            p2,
            old_files: j.files[r0.reads.0.min(j.files.len())..r1.reads.0.min(j.files.len())]
                .to_vec(),
            old_lookups: j.lookups
                [r0.reads.1.min(j.lookups.len())..r1.reads.1.min(j.lookups.len())]
                .to_vec(),
            old_outputs: j.outputs
                [r0.reads.2.min(j.outputs.len())..r1.reads.2.min(j.outputs.len())]
                .to_vec(),
            later_outputs: j.outputs[r1.reads.2.min(j.outputs.len())..].to_vec(),
            p0: r0,
            now,
        })
    }

    /// Review of #1724: S₀'s key leaves out the whole reads made between
    /// `\document`'s start (`Layer::arm_reads`) and the anchor
    /// (`host::whole_after_arm`: `\document`'s `\IfFileExists{\jobname.aux}`
    /// takes the `.aux`'s size). When one of their files changed -- for a
    /// `\pdffilesize` read, its length; for a `\pdffilemoddate` one, its time
    /// -- `Some((A, probe))`: restart at `A`, the checkpoint where
    /// `\document` starts (`Layer::arm_ck`), and compare at the anchor with
    /// the old run's (`revalidate`, the probe's `anchor`). Equal, what those
    /// reads did left nothing behind and the compile restarts where it
    /// would have (`incremental`'s continuation); not equal, the run from
    /// `A` goes on, as a preamble restart does. `Err`: no such checkpoint
    /// (the caller runs from the format).
    #[allow(clippy::type_complexity)]
    fn arm_window(
        &mut self,
        edits: &[Edit],
        changed: &[String],
        bad_lookup: Option<usize>,
    ) -> Result<Option<(CheckpointId, crate::revalidate::Probe)>, String> {
        let (Some(s0), Some(j), Some(g)) = (
            self.s0.as_ref().map(|s| s.id),
            self.journal.as_ref(),
            self.g.as_mut(),
        ) else {
            return Ok(None);
        };
        let Some(arm) = g.layer().arm_reads else {
            return Ok(None);
        };
        let ra = g.record_of(s0)?;
        let end = ra.reads.0.min(j.files.len());
        let dirty = j.files[arm.min(end)..end].iter().find(|f| {
            f.closed_at == Some(u64::MAX)
                && changed.contains(&f.path)
                && match (f.size, f.stamp) {
                    (Some(n), _) => std::fs::metadata(&f.path).ok().map(|m| m.len()) != Some(n),
                    (_, Some(t)) => system::mtime_secs(&f.path) != Some(t),
                    _ => true,
                }
        });
        let Some(dirty) = dirty else {
            return Ok(None);
        };
        let why = format!("{} read at the document's start changed", dirty.path);
        let a = g
            .layer()
            .arm_ck
            .ok_or_else(|| format!("{why}, no checkpoint there"))?;
        if self.ck_pages.get(&a) != Some(&0) || !g.checkpoints().contains(&a) {
            return Err(format!("{why}, its checkpoint is not kept"));
        }
        let r0 = g.record_of(a)?;
        let first_read = first_reads(j, changed);
        if !consumed_nothing_changed(j, &first_read, &r0, edits, changed, bad_lookup)
            || !g.restorable(a)
        {
            return Err(format!("{why}, and so did a read before it"));
        }
        if self.opts.debug {
            eprintln!(
                "[incr] {why}: from the document's start ({a}), compared at the anchor ({s0})"
            );
        }
        let anchor = if g.layer().aux_point == Some(s0) {
            Point::Aux
        } else {
            Point::BeginDocument
        };
        let now: HashMap<String, std::sync::Arc<Vec<u8>>> = edits
            .iter()
            .filter_map(|e| {
                let f = j
                    .files
                    .iter()
                    .find(|f| f.path == e.path && f.content.is_some())?;
                Some((e.path.clone(), f.content.clone()?))
            })
            .collect();
        let cut = |n: usize, m: usize, len: usize| n.min(len)..m.min(len);
        Ok(Some((
            a,
            crate::revalidate::Probe {
                windows: vec![],
                bad_lookup,
                page: 0,
                at: None,
                anchor: Some(anchor),
                then_patch: None,
                then_probe: None,
                alone: false,
                from: a,
                p1: s0,
                p2: s0,
                old_files: j.files[cut(r0.reads.0, ra.reads.0, j.files.len())].to_vec(),
                old_lookups: j.lookups[cut(r0.reads.1, ra.reads.1, j.lookups.len())].to_vec(),
                old_outputs: j.outputs[cut(r0.reads.2, ra.reads.2, j.outputs.len())].to_vec(),
                later_outputs: j.outputs[ra.reads.2.min(j.outputs.len())..].to_vec(),
                p0: r0,
                now,
            },
        )))
    }

    fn observer(&self, t0: Instant, base: usize, stop_at: Option<usize>) -> Obs {
        Obs {
            keep_rungs: match self.s1_open {
                Some(_) => self.s1_rungs.clone(),
                None => vec![],
            },
            old_outputs: vec![],
            old_reads_end: 0,
            end_same: false,
            t0,
            base,
            new_pages: vec![],
            pdf: None,
            old_pages: vec![],
            edits: vec![],
            changed: vec![],
            old_journal_all: Default::default(),
            old_journal_lookups: Default::default(),
            old_lookups_end: None,
            fixed_created: vec![],
            converge: false,
            stop_at,
            converged: None,
            page_s: 0.0,
            taken: vec![],
            thin_due: false,
            newer_seen: false,
            tests: 0,
            verify_lists_at: None,
            test_s: 0.0,
            debug: self.opts.debug,
            diffs: vec![],
            dead_cells: 0,
            dead_verify: None,
            dead_verify_bad: None,
            positions: vec![],
            pdf_len_r: 0,
            relabel: self.opts.relabel,
            iso_s: 0.0,
            iso_nodes: 0,
            checkmem: std::env::var_os("FLASHTEX_CHECKMEM").is_some(),
            page_times: vec![],
            cpu0: thread_cpu_s(),
            instr0: crate::os::thread_counts().map(|c| c.0),
            edited_instr: None,
            edited_mark: None,
            test_instr: None,
            instr_go: None,
            typeset_instr: None,
            fails: 0,
            skipped_unchanged: false,
            test_only: self.fill_target.filter(|_| self.s1_filling),
            next_test: 0,
            os_wait: None,
            old_last_byte_reads_end: None,
            old_matrix_uses_end: None,
            old_unset_reads_end: None,
            old_effects_end: 0,
            old_effects: Default::default(),
            shifts: vec![],

            old_lines: HashMap::new(),
            changed_lookup_last: None,
            stopped_changed: vec![],
            recon_dirty: vec![],
            recon_inner: false,
            rerun_from: None,
            dormant: None,
            dormant_off: false,
            obj_jump: None,
            reg_jump: None,
            aux_jump: None,
            pool_break: false,
            probe: None,
            probe_result: None,
            probe_shifts: vec![],
            pre_patch: None,
            pre_patch_result: None,
            budget: self.opts.budget,
            dense: self.opts.dense,
            far: self.opts.far,
            cursor: self.cursor,
            in_end: false,
            s0: self.s0.as_ref().map(|s| s.id),
            keep_r: None,
            fixed_carry: self.fixed_inputs.clone(),
            created_carry: self.fixed_created.clone(),
            branch_window: self.opts.branch_window,
            known_pages: self
                .pages
                .iter()
                .enumerate()
                .filter_map(|(i, p)| p.ckpt.map(|c| (c, i + 1)))
                .collect(),
            known_ck: self.ck_pages.clone(),
            branch_ck: self.ck_pages.clone(),
            old_frames: self.pages.iter().map(|p| p.frame).collect(),
            old_unfinished: self.unfinished,
            edited: None,
            // (a patch of no entries -- an `.aux` that changed and gave every
            // entry the meaning it had -- leaves the old run's state as it
            // was: #2834, every test after a `\newpage` compile refused)
            patched: self
                .defpatch
                .iter()
                .filter(|(_, v)| v.iter().any(|p| !p.is_empty()))
                .map(|(&k, v)| (k, v.clone()))
                .collect(),
            preempt: None,
            cancel: None,
            painted: None,
            progress: self.progress.clone(),
            pass: self.pass,
            preempted: false,
            interruptible: false,
            chars: Default::default(),
            hist: None,
            preempt_after_s0: false,
            protect_edit: false,
            settle: self.opts.converge && self.vain_from != Some(base),
            focus: None,
            awaiting: self.awaiting.clone(),
            focus_opens: 0,
            focus_read: None,
            focus_from: 0,
            aimed: Instant::now(),
            settle_until: None,
            asks_again: false,
            reached: None,
            painted_before: 0,
            shown: None,
            hold_until: None,
            first_incremental: false,
            edit_out: false,
            keep_old: false,
            held_stop: false,
            ticks: 0,
            thin_at: 31,
            went_back: 0,
            unread: None,
        }
    }

    /// A full run from the format, taking S₀ and a checkpoint after every
    /// page.
    fn cold(
        &mut self,
        t0: Instant,
        stop_at: Option<usize>,
        reason: Option<String>,
    ) -> Result<Report, String> {
        if self.opts.debug {
            eprintln!("[incr] pass {} runs cold: {reason:?}", self.pass);
        }
        // (a pass that left an earlier edit of its file out, `hold_back`, and
        // could not go on: this run reads all of the file)
        self.read_files_as_they_are();
        self.touched_from = 0;
        self.window_held = None;
        self.owed = None;
        // (a run from the format: its memory is a scratch run's)
        crate::pdftex::set_garbage(false);
        crate::pdftex::set_unset_reads(0);
        // (a provisional pass not decided yet, `compile`: a run from the
        // format takes everything up, as before)
        if let Some((f, c)) = self.fixed_before.take() {
            self.fixed_inputs = f;
            self.fixed_created = c;
            self.provisional_due = false;
            let later = self.reemit_later.take();
            self.reemit_from = self.earlier_ck(self.reemit_from, later);
        }
        // The files a stopped run was rewriting are read as the run this
        // pass stands for read them (`fixed_inputs`): put back for a run
        // from scratch, which reads them all
        let fixed = std::mem::take(&mut self.fixed_inputs);
        // (after a stopped compile: as its first pass found them,
        // `base_force`, and what it made after finding nothing, removed)
        let mut force = std::mem::take(&mut self.base_force);
        for (p, c) in std::mem::take(&mut self.base_redo) {
            if !force.iter().any(|(q, _)| *q == p) {
                force.push((p, c));
            }
        }
        let made = if std::mem::take(&mut self.stopped_base) && !self.fixed_created.is_empty() {
            self.created_before(None)?
        } else {
            vec![]
        };
        self.fixed_created.clear();
        put_back(self.baseline.iter())?;
        // (no checkpoint before this run is restored again)
        system::forget_removed();
        if let Some(j) = &self.journal {
            for p in &fixed {
                // (not over another program's file: `take_up_outside_writes`)
                if force.iter().any(|(q, _)| q == p) || system::written_by_other(p).is_some() {
                    continue;
                }
                if let Some(c) = j
                    .files
                    .iter()
                    .find(|f| f.path == *p)
                    .and_then(|f| f.content.clone())
                {
                    system::write_whole(p, &c)?;
                }
            }
        }
        let gone = made.into_iter().map(|p| (p, None));
        for (p, c) in force.into_iter().chain(gone) {
            if let Some(why) = system::written_by_other(&p) {
                system::file_trace(|| format!("force {p}: left, {why}"));
                continue;
            }
            match c {
                Some(c) => {
                    system::write_whole(&p, &c)?;
                }
                None => system::remove_whole(&p)?,
            }
        }
        self.s0 = None;
        self.key_cover = (0, vec![]);
        self.last_restart = None;
        self.next_edits.clear();
        self.s1_open = None;
        self.s1_fill_due = false;
        self.s1_fills_skipped = false;
        self.s1_kept_shown = false;
        self.pass_restart = None;
        self.g = None;
        self.pages.clear();
        self.ck_pages.clear();
        self.journal = None;
        // Checkpoint ids start again with a new engine: an abandoned run's
        // restart point (`reemit_from`) would name another checkpoint of
        // it, one before S₀ even (a longer preamble), where a restart
        // drops S₀ (and every later restart point's page count); the pages
        // it shipped are shipped again anyway.
        self.reloc.clear();
        self.seen_memo = SeenMemo::default();
        self.defpatch.clear();
        self.reemit_from = None;
        self.reemit_later = None;
        crate::pdftex::reset_state();
        crate::pdftex::utils::arm_pinned_seed();
        // (a new run: a new `.fls`, #2291)
        system::reset_recorder();
        system::truncate_terminal(0);
        crate::diag::reset();
        system::truncate_external_effects(0);
        // (and its own missfont.log notes: none yet, not the last run's)
        system::set_missfont(&[]);
        system::truncate_opens(0);
        system::forget_logical();
        system::guard_outputs(vec![]);
        // (a new engine: no stream is open, none was read ahead)
        system::clear_ahead();
        system::take_ahead_read();
        // (what the files it truncates held, should newer work stop it)
        system::guard_every_output(true);
        system::record_reads_into(Some(ReadLog::keeping_content()));
        system::set_command_line(vec![self.first_line.clone()]);
        crate::capacity::new_run();
        let mut g = Globals::new();
        crate::boxmemo::record_window(false);
        g.arm_begin_document();
        g.layer().want_aux_point = self.opts.aux_point;
        // (with no `.aux` yet, the `.aux` point is where `\document` begins:
        // the passes after this one start there, not from the format)
        g.aux_point_at_arm(self.opts.aux_point);
        g.checkpoint_every_shipout(true);
        g.layer().timed_s = self.opts.timed_s;
        g.layer().timed_at_objects = false;
        g.checkpoint_segments(self.opts.segment_s);
        g.layer().preamble_line_s = self.opts.preamble_line_s;
        g.layer().segment_hold = self.opts.segment_hold;
        g.layer().before_edited.clear();
        let mut obs = self.observer(t0, 0, stop_at);
        // Newer work stops it once S₀ is taken (P4, Commander ruling): the
        // run is then kept like a stopped incremental one (`settle_paused`),
        // S₀ and the checkpoints it took with it.
        obs.preempt = self.preempt.clone();
        obs.cancel = self.cancel.clone();
        obs.painted = self.painted.clone();
        obs.preempt_after_s0 = true;
        g.layer().observer = Some(Box::new(obs));
        // (its new lookups remembered after it, off the first page's path:
        // `resolver::Memo`, "Deferred")
        system::defer_lookup_memo(true);
        let status = g.run_to_end();
        system::defer_lookup_memo(false);
        self.g = Some(g);
        let status = status.inspect_err(|_| {
            system::record_reads_into(None);
        })?;
        let mut rep = Report {
            mode: "cold".into(),
            cold_reason: reason,
            ..Report::default()
        };
        self.after_run(t0, status, &mut rep)?;
        Ok(rep)
    }

    #[allow(clippy::too_many_arguments)]
    fn incremental(
        &mut self,
        t0: Instant,
        r: CheckpointId,
        edits: Vec<Edit>,
        changed: Vec<String>,
        stop_at: Option<usize>,
        find_s: f64,
        patch: Option<std::sync::Arc<crate::readset::Patch>>,
        fixed_writes: Vec<(String, KeptBytes)>,
        before_s0: bool,
        probe: Option<crate::revalidate::Probe>,
    ) -> Result<Report, String> {
        // (what a restart at the revalidated point needs again)
        let chain = probe.as_ref().map(|p| (p.windows.clone(), p.bad_lookup));
        // (`Probe::alone`: this run only compares, and the complete run it
        // leaves comes back)
        let alone = probe.as_ref().is_some_and(|p| p.alone);
        let p1_at_read = probe.as_ref().filter(|p| p.at.is_some()).map(|p| p.p1);
        // (an anchor comparison's continuation: `arm_window`)
        let cont_was_anchor = probe.as_ref().is_some_and(|p| p.anchor.is_some());
        let cont = probe.as_ref().and_then(|p| {
            p.anchor
                .map(|_| (p.then_patch.clone(), p.then_probe.clone()))
        });
        let again = probe.as_ref().map(|_| {
            (
                edits.clone(),
                changed.clone(),
                self.line_shifts.clone(),
                fixed_writes.clone(),
            )
        });
        let base = *self
            .ck_pages
            .get(&r)
            .ok_or("restart point without a page count")?;
        // (RECONVERGE, `reconverge_from`: a run after a barrier, in the same
        // pass, is not where the pass or the user restarted)
        let recon = self.recon.take();
        let first_pass = self.pass == 1 && !alone && recon.is_none();
        if !alone && recon.is_none() {
            self.pass_restart = Some(r);
            self.window_rerun = self.owed.as_ref().is_some_and(|o| {
                let ids = self.g.as_ref().map(|g| g.checkpoints()).unwrap_or_default();
                let pos = |id: CheckpointId| ids.iter().position(|&i| i == id);
                match pos(o.from) {
                    Some(p0) => pos(r).is_some_and(|r| r <= p0),
                    None => base < o.page,
                }
            });
        }
        // The retention cursor (DESIGN.md §5.2: dense near it) is where the
        // user edits: the first pass's restart. A later pass restarts at
        // the `.aux` point or the first read of a changed entry, which is
        // not where the next keystroke comes (#1573's review: an `.aux`
        // pass moved it to page 0, and the edited page lost its segment
        // checkpoints).
        if first_pass {
            self.cursor = base;
        }
        // (a restart before S₀ may patch the preamble's state in every
        // checkpoint after it: `pre_patch_jump`)
        if !alone {
            self.touched_from = self.touched_from.min(if before_s0 { 0 } else { base });
        }
        if !alone && recon.is_none() {
            self.last_restart = Some(r);
        }
        if first_pass {
            self.next_edits = edits.clone();
        }
        if self.journal.is_none() {
            return Err("no journal".into());
        }
        let mut obs = self.observer(t0, base, stop_at);
        // The live state is the old run's end.
        obs.old_last_byte_reads_end = Some(crate::pdftex::last_byte_reads());
        obs.old_matrix_uses_end = Some(crate::pdftex::matrix_uses());
        obs.old_unset_reads_end = Some(crate::pdftex::unset_reads());
        obs.old_effects_end = system::external_effects_len();
        obs.old_effects = std::sync::Arc::new(system::external_effects());
        obs.changed_lookup_last = self.changed_lookup_last;
        // RECONVERGE: the old run's end is the one the run before the
        // barrier compared with (the live state is not that end here), and
        // its later lookups whose answer changed were all before that run's
        // convergence point (its test held there)
        if let Some(c) = &recon {
            obs.old_last_byte_reads_end = c.last_byte_reads_end;
            obs.old_matrix_uses_end = c.matrix_uses_end;
            obs.old_unset_reads_end = c.unset_reads_end;
            obs.old_effects_end = c.effects_end;
            obs.old_effects = c.effects.clone();
            obs.changed_lookup_last = None;
            obs.stopped_changed = c.stopped_changed.clone();
            obs.recon_dirty = c.dirty.clone();
            obs.recon_inner = true;
        }
        crate::os::phase_mark('f');
        let t1 = Instant::now();
        let i1 = crate::os::thread_counts();
        let f1 = crate::os::events();
        let end = self.end_point();
        let g = self.g.as_mut().unwrap();
        let rec = g.record_of(r)?;
        let next_gap: Option<i64> = {
            let ids = g.checkpoints();
            ids.iter()
                .position(|&i| i == r)
                .and_then(|p| ids.get(p + 1))
                .copied()
                .and_then(|n| g.record_of(n).ok())
                .and_then(|nr| {
                    edits
                        .iter()
                        .filter_map(|e| {
                            nr.files.iter().find_map(|f| match &f.stream {
                                Stream::In { path, offset } if *path == e.path => {
                                    Some(*offset as i64 - e.prefix as i64)
                                }
                                _ => None,
                            })
                        })
                        .min()
                })
        };
        let (old_reads_end, old_lookups_end) = match end {
            Some(e) => {
                let r = g.record_of(e)?;
                (r.reads.0, Some(r.reads.1))
            }
            None => (0, None),
        };
        // Output files written and closed before `r` are the new run's own
        // too: nothing to put back. Restore, keeping the old future: the
        // restore saves the old bytes of every output file open at `r` or at
        // the old run's end, and of every file the old run opened after `r`
        // (its journal says which), so the journal must be in place.
        system::record_reads_into(self.journal.clone());
        let busy_restore = crate::busy::enter(crate::busy::Part::Restore);
        // A pass that cannot converge (`no_tests`: an `.aux` appeared, a
        // first compile's next pass) does not keep the whole of the old
        // run's future: holding it next to the new run's would hold two
        // runs' undo logs
        // (on a 1,072-page book 2 x 807 MB, over the budget, and `thin`
        // merging the new run's: +4 % instructions, +320 MB peak RSS).
        // Without it the pass is a run with no complete run behind it, as
        // one from the format or a stored S0 (`open_s0`): newer work settles
        // it, and what the files it truncates held is what the last complete
        // run left (`guard_every_output`).
        //
        // The exception (DESIGN.md §5.4, a first open's next pass and the
        // tools' follow-up, `hold_old`): as much of the old run's future as a
        // share of the budget holds (`HOLD_SHARE`, `hold_bounded`) stays, so
        // that a user's edit typed while it runs abandons it
        // (`abandon_paused`: the complete run back whole, then a provisional
        // pass at the edit) instead of settling it, which left the edit's
        // compile only this pass's pages to restart from, and re-typesetting
        // every page before the edit. Nothing in the run reads it: it is
        // never a convergence target (`Obs::converge` is off), and the run's
        // end drops it (`after_run`). The outputs stay guarded too, for a
        // settle (newer work the hold cannot serve).
        // (not where keeping it would fail the restore: an output of the old
        // run's that another program changed, `restore`'s check)
        let hold = std::mem::take(&mut self.hold_old)
            && match g.later_outputs_changed(r) {
                None => true,
                Some(why) => {
                    if self.opts.debug {
                        eprintln!("[incr] hold the old run: no, {why}");
                    }
                    false
                }
            };
        let restored = if self.no_tests && hold {
            system::guard_every_output(true);
            // (not thinned behind the pass, `Obs::thin_pending`: its merges
            // serve a convergence, and cost a 900-page pass 12 %; the bound
            // below holds instead)
            obs.branch_window = None;
            let budget = self.opts.budget.saturating_sub(crate::fmtimage::bytes());
            g.restore(r).map(|()| {
                hold_bounded(
                    g,
                    budget / HOLD_SHARE,
                    &self.pages,
                    &self.ck_pages,
                    &[stop_at.map(|p| p.saturating_sub(1)), Some(self.cursor)],
                    &[r, end.unwrap_or(r)],
                    self.opts.debug,
                )
            })
        } else if self.no_tests {
            system::guard_every_output(true);
            g.restore_discard(r)
        } else {
            // (a READ-REVALIDATE: the restore to `p2` follows, if the
            // comparison holds)
            if let Some(p) = probe.as_ref().filter(|p| !p.alone) {
                g.arena.restore_via(p.p2);
            }
            g.restore(r)
        };
        crate::os::phase_mark('r');
        if let Err(e) = restored {
            // An output the restore needs is gone: a run that failed
            // removes its PDF (pdfTeX's "no output PDF file produced"),
            // which the checkpoints before it had open. Start again.
            return self.cold(t0, stop_at, Some(format!("cannot restore: {e}")));
        }
        // (a new run: nothing read ahead yet, `after_run`)
        system::take_ahead_read();
        // Now that the restore holds the old run's output: the files a
        // settled run truncated after `r` as the last complete run left
        // them, then the fixed inputs as the run they stand for read them.
        // A file opened for output before `r` too (written, closed and read
        // back again and again: fancyvrb's VerbatimOut, beamer's `.vrb`)
        // holds its own instance at `r`, which the restore put back
        // (`system::instances_at`); the last complete run's content is a
        // later instance (#2148: the rest of a read open at `r` found it).
        put_back(
            self.baseline
                .iter()
                .filter(|b| b.at >= rec.opens && !system::opened_before(rec.opens, &b.path)),
        )?;
        for (p, c) in &fixed_writes {
            // (opened for output before `r`, like the files above: `r` may be
            // later than the restart the list was made for (`revalidation`),
            // past an `\include`'s `\openout`, and the read's bytes would go
            // over those its stream wrote)
            if system::opened_before(rec.opens, &system::out_key(p)) {
                system::file_trace(|| format!("fixed {p}: opened for output before {r}"));
                continue;
            }
            // (not over another program's file, nor removing it:
            // `take_up_outside_writes`)
            if let Some(why) = system::written_by_other(p) {
                system::file_trace(|| format!("fixed {p}: left, {why}"));
                continue;
            }
            let Some(c) = c else {
                // (a file the run it stands for found missing, `base_force`,
                // `created_before`)
                system::file_trace(|| format!("fixed {p}: removed"));
                system::remove_whole(p)?;
                continue;
            };
            system::write_whole(p, c)?;
        }
        if let Some(rs) = self.reloc.get(&r) {
            rs.apply(g);
            if rs.count > 0 && g.rs_on {
                self.seen_memo.rebuild(g, r, rs.count);
            }
        }
        // (PREAMBLE-PATCH: the old run's, should this run go on from it)
        let old_anchor = before_s0.then(|| g.anchor_state());
        if before_s0 {
            // The run takes S₀ and the `.aux` point again, as a run from the
            // format does (the restored scalars arm them as they were at `r`)
            g.forget_anchor();
            obs.preempt_after_s0 = true;
        }
        // PREAMBLE-MIDLINE: the rest of the restart point's line read again
        // (`crate::midline`)
        let refill = self
            .midline_refill
            .take()
            .filter(|(id, _)| *id == r)
            .map(|(_, f)| f);
        let mut rec = rec;
        if before_s0 {
            if let Err(e) = g.midline_after_restore(r, refill.as_ref()) {
                return self.cold(
                    t0,
                    stop_at,
                    Some(format!("cannot read the line again: {e}")),
                );
            }
        }
        let midline = refill.is_some();
        if let Some(f) = refill {
            // the checkpoints that hold the old line: this one and those
            // before it on the line
            for id in g.checkpoints() {
                let same = g.record_of(id).is_ok_and(|c| {
                    matches!(c.files.get(4).map(|x| &x.stream),
                        Some(Stream::In { path, offset }) if *path == f.path && *offset == f.old_end)
                });
                if same {
                    self.stale_midline.push(id);
                }
                if id == r {
                    break;
                }
            }
            if let Some(x) = rec.files.get_mut(4) {
                x.stream = Stream::In {
                    path: f.path.clone(),
                    offset: f.end,
                };
                x.line = f.line.clone();
            }
        }
        if g.layer().aux_point == Some(r) {
            // the run reads the `.aux` again: its close begins the read-set
            g.layer().aux_armed = true;
        }
        if g.layer().arm_point == Some(r) {
            // from before `\document` looks for the `.aux`: an open of one
            // takes the `.aux` point there (`Layer::arm_point`)
            let l = g.layer();
            l.aux_at_arm = true;
            l.aux_moved = false;
            l.aux_path = None;
            l.aux_armed = false;
        }
        let mut patches = self.defpatch.get(&r).cloned().unwrap_or_default();
        patches.extend(patch.iter().cloned());
        for p in &patches {
            if let Err(e) = crate::readset::apply_patch(g, p) {
                return self.cold(
                    t0,
                    stop_at,
                    Some(format!("cannot patch the .aux entries: {e}")),
                );
            }
            crate::auxread::flag_patched(g, p);
        }
        if let Some(p) = patch.as_ref().filter(|p| !p.is_empty()) {
            // the checkpoints from the `.aux` read's end to here hold the
            // meanings it gave before
            let g = self.g.as_mut().unwrap();
            if let Some(q) = g.layer().aux_done {
                let ids = g.checkpoints();
                if let (Some(a), Some(b)) = (
                    ids.iter().position(|&i| i == q),
                    ids.iter().position(|&i| i == r),
                ) {
                    patch_kept(&mut self.defpatch, &ids[a..=b], p);
                }
            }
        }
        let g = self.g.as_mut().unwrap();
        // the edits' line shifts, their lines before the edit counted from
        // where the restart point reads each file
        let pending = std::mem::take(&mut self.line_shifts);
        obs.shifts = match &recon {
            // (RECONVERGE: the edits' shifts, resolved where the first run
            // restarted; the old run's later checkpoints are uncorrected)
            Some(c) => c.shifts.clone(),
            None => resolved_shifts(g, &rec, pending),
        };
        // (the definitions this run makes are in the new numbering)
        crate::diag::new_run();
        let jr = self.journal.as_ref().ok_or("no journal")?;
        system::record_reads_into(Some(truncate_journal(
            jr,
            rec.reads,
            rec.effects_len,
            &self.dirs_checked,
        )));
        let restore_s = t1.elapsed().as_secs_f64();
        drop(busy_restore);
        crate::os::phase_mark('k');
        let restore_instr = i1.zip(crate::os::thread_counts()).map(|(a, b)| b.0 - a.0);
        let restore_flt = f1
            .zip(crate::os::events())
            .map(|(a, b)| (b.0 - a.0, b.1 - a.1));
        obs.old_pages = self.pages[base..].to_vec();
        obs.old_lines = obs
            .old_pages
            .iter()
            .filter_map(|p| p.ckpt)
            .chain(probe.as_ref().map(|p| p.p1))
            .filter_map(|c| {
                let v = &self.reloc.get(&c)?.lines;
                (!v.is_empty()).then(|| (c, v.clone()))
            })
            .collect();
        obs.edits = edits;
        obs.changed = changed;
        obs.old_journal_all = jr.files.clone();
        obs.old_journal_lookups = jr.lookups.clone();
        obs.old_lookups_end = old_lookups_end;
        obs.fixed_created = self.fixed_created.clone();
        obs.old_outputs = jr
            .outputs
            .iter()
            .map(|p| p.strip_prefix("./").unwrap_or(p).to_string())
            .collect();
        obs.old_reads_end = old_reads_end;
        obs.converge = self.opts.converge && !std::mem::take(&mut self.no_tests) && !alone;
        // (the pages abandoned runs shipped are shipped again first, #2808)
        obs.next_test = obs.next_test.max(self.reemit_pages);
        obs.pdf = rec.files.iter().find_map(|f| match &f.stream {
            Stream::Out { path, len, .. } if path.ends_with(".pdf") => Some((path.clone(), *len)),
            _ => None,
        });
        obs.pdf_len_r = pdf_len(&rec);
        obs.keep_r = Some(r);
        // (a comparison alone is not a run that could be kept: stopped, it
        // is made again, `leave_owed`, and no page is waited for)
        obs.preempt = self.preempt.clone();
        if !alone {
            obs.cancel = self.cancel.clone();
            obs.painted = self.painted.clone();
        }
        obs.first_incremental = first_pass;
        obs.protect_edit = first_pass && self.protect_edit;
        // (`Session::attend`: nothing is edited, so the checkpoints between
        // pages are all taken, and the comparison waits for its last page)
        if let Some(to) = self.attend_to {
            obs.protect_edit = false;
            obs.edit_out = true;
            obs.skipped_unchanged = true;
            obs.next_test = to;
            obs.keep_old = true;
        }
        self.awaiting.set(obs.protect_edit);
        obs.focus_from = rec.reads.0;
        let before_edited = if obs.first_incremental && !obs.edit_out && self.opts.boxed {
            lines_before(&obs.edits, jr)
        } else {
            vec![]
        };
        if first_pass {
            obs.aim(
                focus_in_run(&self.focus),
                Some(jr),
                self.complete_reads.as_ref(),
            );
        }
        g.checkpoint_every_shipout(true);
        g.layer().timed_s = self.opts.timed_s;
        g.layer().timed_at_objects = false;
        g.checkpoint_segments(self.opts.segment_s);
        g.layer().preamble_line_s = self.opts.preamble_line_s;
        // Segment checkpoints (DESIGN.md §5.2) before the edited page only
        // where newer work stops the run (`Obs::take_held_segment`): the
        // preemption points stay, but the copies wait. The restart points
        // the run would take after the edit consumed the edited line, which
        // the next keystroke there edits again, and each one seals every
        // chunk the page wrote since the last (lane P4-PAGE-COST).
        // `Obs::on_checkpoint` ends that at the edited page; after it, as in
        // every other run, they are taken only near the cursor.
        g.layer().segment_hold = self.opts.segment_hold;
        g.layer().before_edited = before_edited;
        // The pages before `r` stay; the rest are the old run's until
        // redone.
        let gap = obs
            .edits
            .iter()
            .filter_map(|e| {
                rec.files.iter().find_map(|f| match &f.stream {
                    Stream::In { path, offset } if *path == e.path => {
                        Some(e.prefix.saturating_sub(*offset))
                    }
                    _ => None,
                })
            })
            .min()
            .unwrap_or(u64::MAX);
        let mid = !self.pages.iter().any(|p| p.ckpt == Some(r));
        let g = self.g.as_mut().unwrap();
        obs.instr_go = crate::os::thread_counts();
        crate::boxmemo::record_window(obs.first_incremental);
        if obs.first_incremental {
            crate::os::perf_mark(true);
            crate::macroprof::window_open(g);
        }
        // PREAMBLE-PATCH (`PrePatch`): a run restarted in the preamble reads
        // from here on and takes `Q` at the end of the line after the edited
        // ones, where it compares itself with the old run's `Q`
        g.layer().pre_force_line = None;
        g.layer().pre_q_taking = None;
        let q_line = if before_s0 && pre_patch_enabled() {
            pre_patch_line(&rec, &obs.edits, jr)
        } else {
            None
        };
        if let Some(line) = q_line {
            g.rs_on = true;
            g.layer().pre_force_line = Some(line);
            if probe.is_none()
                && fixed_writes.is_empty()
                && self.pass == 1
                && self.pre_bad.is_none()
                && !Self::pre_patch_skips(&mut self.pre_patch_miss, line)
                && self.changed_lookup_last.is_none()
            {
                let pending = g.pending_ids();
                let q = g
                    .layer()
                    .pre_qs
                    .iter()
                    .rev()
                    .find(|(i, l)| *l == line && pending.contains(i))
                    .map(|(i, _)| *i);
                if let (Some(q), Some(anchor)) = (q, old_anchor.as_ref().and_then(|a| a.anchor())) {
                    let before = self
                        .defpatch
                        .get(&q)
                        .map(|v| {
                            v.iter()
                                .fold(crate::readset::Patch::default(), |a, p| a.then(p))
                        })
                        .unwrap_or_default();
                    obs.pre_patch =
                        pre_patch_arm(g, q, before, anchor, &rec, jr, &obs).map(Box::new);
                }
            }
        }
        let pre_patching = obs.pre_patch.is_some();
        // (what the compile needs again after the comparison)
        let pre_again = pre_patching.then(|| (obs.edits.clone(), obs.changed.clone()));
        obs.probe = probe.map(Box::new);
        let probing = obs.probe.is_some();
        let probe_at_read = obs.probe.as_ref().is_some_and(|p| p.at.is_some());
        g.layer().observer = Some(Box::new(obs));
        let status = g.resume_to_end().inspect_err(|_| {
            system::record_reads_into(None);
        })?;
        let mut preamble_patched = None;
        if pre_patching {
            let g = self.g.as_mut().unwrap();
            if let Some(mut o) = g
                .layer()
                .observer
                .take()
                .and_then(|o| o.into_any().downcast::<Obs>().ok())
            {
                o.pre_patch = None;
                let outcome = o.pre_patch_result.take();
                let (edits, changed) = pre_again.ok_or("no edits")?;
                match (status == STOPPED, outcome) {
                    (true, Some(Ok(jump))) => {
                        self.pre_patch_miss = None;
                        let rep = self.pre_patch_jump(
                            t0, o, jump, old_anchor, edits, changed, stop_at, find_s,
                        );
                        return rep.map(|mut rep| {
                            rep.preamble_patched = Some(true);
                            rep.restart_preamble = true;
                            rep.restart_midline = midline;
                            rep
                        });
                    }
                    (_, outcome) => {
                        preamble_patched = outcome.map(|r| r.is_ok());
                        if preamble_patched == Some(false) {
                            self.pre_patch_miss = q_line.map(|l| (l, PRE_PATCH_RETRY - 1));
                        }
                        g.layer().observer = Some(o);
                    }
                }
            }
        }
        let mut revalidated = None;
        if probing {
            let g = self.g.as_mut().unwrap();
            if let Some(mut o) = g
                .layer()
                .observer
                .take()
                .and_then(|o| o.into_any().downcast::<Obs>().ok())
            {
                let outcome = o.probe_result.take();
                let preempted = (o.preempted || g.layer().given_up) && outcome.is_none();
                // (a run stopped before its page: no revalidation later)
                o.probe = None;
                if alone {
                    drop(o);
                    if let Err(e) = g.reattach_pending() {
                        return self.cold(t0, stop_at, Some(format!("revalidation: {e}")));
                    }
                    system::record_reads_into(None);
                    let held = matches!((status == STOPPED, &outcome), (true, Some(Ok(_))));
                    return Ok(Report {
                        mode: "compared".into(),
                        revalidated: Some(held),
                        preempted,
                        ..Report::default()
                    });
                }
                match (status == STOPPED, outcome) {
                    (true, Some(Ok(p2))) => {
                        // what the window read left nothing behind: the old
                        // run is this one's up to `p2` (`crate::revalidate`)
                        let held = std::mem::take(&mut o.probe_shifts);
                        drop(o);
                        let arm = g.layer().arm_reads;
                        let arm_now = system::reads_so_far()
                            .filter(|_| cont.is_some())
                            .map(|j| host::arm_reads(&j.files, 0, arm));
                        let (edits, changed, shifts, fixed_writes) = again.ok_or("no edits")?;
                        // (lazily: the restore to `p2` next takes the word
                        // space from it, `arena::Core::restore_after_lazy`;
                        // anything else first makes it whole)
                        if let Err(e) = g.reattach_pending_lazily() {
                            return self.cold(t0, stop_at, Some(format!("revalidation: {e}")));
                        }
                        if let Err(e) = self.held_shifts(r, p2, &held, &edits) {
                            return self.cold(t0, stop_at, Some(format!("revalidation: {e}")));
                        }
                        crate::os::phase_mark('j');
                        self.line_shifts = shifts;
                        if let Some((then_patch, then_probe)) = cont {
                            // the reads at the document's start left nothing
                            // behind: the anchor is the old run's again, and
                            // the restart is the one decided before
                            if let Some((mut s0, cover, retaken, state)) = self.anchor_saved.take()
                            {
                                // (and holds for those files as this run read
                                // them: S₀ persisted with the `.aux`'s old
                                // length was refused at the next open)
                                if let (Some(s), Some(a)) = (&mut s0, arm_now) {
                                    if a != s.key.arm
                                        && a.iter().map(|x| &x.0).eq(s.key.arm.iter().map(|x| &x.0))
                                    {
                                        s.key.arm = a;
                                        // (the stored S₀ has the old key: it
                                        // is to be persisted again, or every
                                        // S₁ after it is refused)
                                        self.s0_taken += 1;
                                    }
                                }
                                self.s0 = s0;
                                self.key_cover = cover;
                                if let Some(b) = self.before_pass.as_mut() {
                                    b.s0_retaken = retaken;
                                }
                                if let (Some(st), Some(g)) = (state, self.g.as_mut()) {
                                    g.set_anchor_state(st);
                                }
                            }
                            if self.opts.debug {
                                eprintln!("[incr] the document's start left nothing behind: restart at {p2}");
                            }
                            let rep = self.incremental(
                                t0,
                                p2,
                                edits,
                                changed,
                                stop_at,
                                find_s,
                                then_patch,
                                fixed_writes,
                                false,
                                then_probe.map(|b| *b),
                            );
                            return rep.map(|mut rep| {
                                rep.arm_revalidated = Some(true);
                                rep
                            });
                        }
                        if self.opts.debug {
                            eprintln!("[incr] revalidated: restart at {p2} instead of {r}");
                        }
                        if self.pass == 1 && self.revalidated_to.is_none() {
                            self.revalidated_to = Some((r, p2));
                            self.window_held = p1_at_read.map(|p1| (r, p1));
                        }
                        // (what a stopped run owed for it: just made)
                        if self.owed.as_ref().is_some_and(|o| Some(o.p1) == p1_at_read) {
                            self.owed = None;
                        }
                        // (the next window, from `p2`: `revalidate::MAX_CHAIN`)
                        let next = chain.and_then(|(windows, bad)| {
                            self.revalidation(p2, &edits, &changed, bad, &windows)
                        });
                        let rep = self.incremental(
                            t0,
                            p2,
                            edits,
                            changed,
                            stop_at,
                            find_s,
                            None,
                            fixed_writes,
                            before_s0,
                            next,
                        );
                        return rep.map(|mut rep| {
                            rep.revalidated = Some(true);
                            rep.revalidated_at_read = probe_at_read;
                            rep
                        });
                    }
                    (_, outcome) => {
                        revalidated = outcome.map(|r| r.is_ok());
                        if revalidated.is_none() && status != STOPPED {
                            revalidated = Some(false);
                        }
                        g.layer().observer = Some(o);
                    }
                }
            }
        }
        // (an anchor comparison that failed: `arm_window`'s, reported apart)
        let anchor_probe = probing && cont_was_anchor;
        let mut rep = Report {
            revalidated: if anchor_probe { None } else { revalidated },
            arm_revalidated: if anchor_probe { revalidated } else { None },
            preamble_patched,
            mode: "incremental".into(),
            restart_preamble: before_s0,
            restart_midline: midline,
            restart_mid_page: mid,
            restart_gap: gap,
            restart_next_gap: next_gap,
            restart_pages: base,
            find_s,
            restore_s,
            restore_instr,
            restore_flt,
            ..Report::default()
        };
        self.after_run(t0, status, &mut rep)?;
        Ok(rep)
    }

    /// PREAMBLE-PATCH: whether this keystroke on `line` skips the
    /// comparison (`Session::pre_patch_miss`, `miss`), counting it.
    fn pre_patch_skips(miss: &mut Option<(i32, u32)>, line: i32) -> bool {
        match miss.as_mut() {
            Some((l, n)) if *l == line && *n > 0 => {
                *n -= 1;
                true
            }
            _ => false,
        }
    }

    /// PREAMBLE-PATCH (`PrePatch`): the run from the preamble restart,
    /// stopped by its observer `o` at its `Q`, matched the old run's `Q`
    /// but for the meanings `jump.patch`. Jump to the old run as a
    /// convergence does (its `Q`, `jump.old`, takes the place of the new
    /// one, and its later checkpoints follow, their input positions moved
    /// by the edits), give the old checkpoints from there to `jump.r` the
    /// new meanings, put back the old run's anchor (`old_anchor`, which
    /// the restart had forgotten), and restart at `jump.r`.
    #[allow(clippy::too_many_arguments)]
    fn pre_patch_jump(
        &mut self,
        t0: Instant,
        o: Box<Obs>,
        jump: PreJump,
        old_anchor: Option<crate::checkpoint::AnchorState>,
        edits: Vec<Edit>,
        changed: Vec<String>,
        stop_at: Option<usize>,
        find_s: f64,
    ) -> Result<Report, String> {
        let g = self.g.as_mut().unwrap();
        if let Some(why) = g.jump_blocked() {
            return self.cold(t0, stop_at, Some(format!("cannot jump: {why}")));
        }
        let rec_old = g
            .pending_record(jump.old)
            .ok_or("no record at the preamble patch's comparison")?;
        let new_id = o.taken.last().map(|(i, _)| *i).ok_or("no checkpoint")?;
        let Some(mut anchor) = old_anchor else {
            return self.cold(t0, stop_at, Some("preamble patch: no anchor".into()));
        };
        // (the read-set: the new run's up to `Q`, then the old run's)
        anchor.shift_rs(g.record_of(new_id)?.rs as i64 - rec_old.rs as i64);
        let step = Step {
            threshold: pdf_len(&rec_old) as i64,
            delta: pdf_len(&g.record_of(new_id)?) as i64 - pdf_len(&rec_old) as i64,
            overrides: new_positions(g, o.pdf_len_r),
            lines: vec![],
        };
        let in_remap = |path: &str, off: u64| -> u64 {
            match edits.iter().find(|e| e.path == path) {
                Some(e) => e.remap(off),
                None => off,
            }
        };
        if let Err(e) = g.redo_to_remapped_with(jump.old, &in_remap, None) {
            return self.cold(t0, stop_at, Some(format!("preamble patch: {e}")));
        }
        let chain = g.checkpoints();
        let pos = |id: CheckpointId| chain.iter().position(|&i| i == id);
        let (Some(a), Some(b)) = (pos(jump.old), pos(jump.r)) else {
            return self.cold(
                t0,
                stop_at,
                Some("preamble patch: a checkpoint went".into()),
            );
        };
        // (the PDF positions of the objects either run wrote in the window,
        // as at a convergence: the bytes were compared equal)
        if step.delta != 0 || !step.overrides.is_empty() {
            for &id in &chain[a..] {
                self.reloc.entry(id).or_default().push(&step);
            }
        }
        // The journal: the new run's so far, then the old run's after the
        // comparison.
        let mut jn = system::record_reads_into(None).unwrap_or_default();
        if let Some(jo) = &self.journal {
            jn.extend_from(jo, rec_old.reads, jo.end());
        }
        self.journal = Some(jn);
        for (id, n) in &o.taken {
            if pos(*id).is_some() {
                self.ck_pages.insert(*id, *n);
            }
        }
        // The new meanings, for the old checkpoints from `Q` to the restart
        // point (a restore puts them in, after those they hold: composed
        // into one, as a keystroke after another patches them again).
        patch_kept(&mut self.defpatch, &chain[a..=b], &jump.patch);
        // The anchor is the old run's again (its key is taken again after
        // the run: `self.s0` is `None` since the preamble restart).
        g.set_anchor_state(anchor);
        let mut r = b;
        while r > a && !g.restorable(chain[r]) {
            r -= 1;
        }
        if self.opts.debug {
            eprintln!(
                "[incr] preamble patch: jumped to {}, restart at {} ({} meanings)",
                jump.old,
                chain[r],
                jump.patch.defs.len()
            );
        }
        drop(o);
        // The old run's later checkpoints read the edited files where they
        // are now (their positions moved): from the restart point on,
        // nothing changed but the meanings.
        let _ = changed;
        let rep = self.incremental(
            t0,
            chain[r],
            vec![],
            vec![],
            stop_at,
            find_s,
            None,
            vec![],
            false,
            None,
        );
        // (where the user is typing: `prepare_next`)
        self.next_edits = edits;
        rep
    }

    /// RECONVERGE: whether the run that goes on live from `m` after the
    /// convergence `obs` found a barrier may test again with the old run's
    /// checkpoints after `m` (`reconverge_from`). Not past a dormant line
    /// (READ-TRACK's correction reaches every later state), nor in an S₁
    /// fill or after a preempted old run.
    fn reconverge_ok(&mut self, m: CheckpointId, obs: &Obs, paged: bool) -> bool {
        if !reconverge_enabled()
            || !self.opts.converge
            || self.recon_depth >= RECON_MAX
            || obs.dormant.is_some()
            || obs.test_only.is_some()
            || self.unfinished
            || !paged
            // (an edit whose place is not known: `reconverge_from` places
            // the old run's positions past it)
            || obs.edits.iter().any(|e| e.old_mid >= u64::MAX / 4 || e.new_mid >= u64::MAX / 4)
        {
            return false;
        }
        self.g
            .as_mut()
            .is_some_and(|g| g.checkpoints().contains(&m))
    }

    /// RECONVERGE (DESIGN.md §5.3, #2834): after a convergence whose old run
    /// reads something that differs later (a barrier: `Obs::rerun_point`),
    /// the run goes on live from the old run's last page checkpoint before
    /// it, `m`, and tests convergence again with the old run's checkpoints
    /// after `m`, as a restart at `m` would (`incremental`). The jump that
    /// found the barrier put its corrections into the kept states up to `m`
    /// only, so those later checkpoints are the old run's own, but for the
    /// corrections that hold for every old state whatever it does (input
    /// positions, `redo_to_remapped_with`; PDF positions, the jump's `Step`);
    /// the next test finds every other difference again and checks it with
    /// the old run's future from there, as the first one did. On *Infinite
    /// Descent* x2 the book's second copy places destinations an edit in
    /// the first renumbered (a real barrier, OBJ-RENUMBER.md §10.4): a few
    /// pages after each, the run converges again.
    fn reconverge_from(
        &mut self,
        t0: Instant,
        m: CheckpointId,
        obs: &Obs,
        dirty: Vec<String>,
        rep: &mut Report,
    ) -> Result<(), String> {
        let from = self.ck_pages.get(&m).copied().unwrap_or(0);
        rep.rerun_from = Some(from);
        if obs.debug {
            eprintln!("[incr] reconverge: live from {m} (page {from})");
        }
        self.recon = Some(Carry {
            shifts: obs.shifts.clone(),
            last_byte_reads_end: obs.old_last_byte_reads_end,
            matrix_uses_end: obs.old_matrix_uses_end,
            unset_reads_end: obs.old_unset_reads_end,
            effects_end: obs.old_effects_end,
            effects: obs.old_effects.clone(),
            stopped_changed: obs.stopped_changed.clone(),
            dirty,
        });
        // The edits, in the old run's later checkpoints: their input
        // positions in an edited file are the new file's already (the jump's
        // `redo_to_remapped_with`), past the change, so an edit of nothing at
        // the change's end in the new file (a position before it, or another
        // one, is no convergence).
        let edits: Vec<Edit> = obs
            .edits
            .iter()
            .map(|e| Edit {
                path: e.path.clone(),
                prefix: e.prefix + e.new_mid,
                old_mid: 0,
                new_mid: 0,
            })
            .collect();
        // The document before this pass is gone (its journal with the edit's
        // pages would be no run's): stopped, this run is kept
        // (`settle_paused`), not given up for it.
        self.before_pass = None;
        self.recon_depth += 1;
        let r = self.incremental(
            t0,
            m,
            edits,
            obs.changed.clone(),
            None,
            rep.find_s,
            None,
            vec![],
            false,
            None,
        );
        self.recon_depth -= 1;
        self.recon = None;
        let r = r?;
        rep.reconverged.push((from, r.converged_at.unwrap_or(0)));
        rep.reconverged.extend(r.reconverged.iter().copied());
        if r.mode == "cold" {
            rep.mode = r.mode.clone();
            rep.cold_reason = r.cold_reason.clone();
        }
        // (`rerun_from` stays this run's barrier: where the old run's pages
        // stopped being kept first)
        rep.tail_from = r.tail_from;
        rep.tail_pages += r.tail_pages;
        rep.rerun_pages += r.rerun_pages;
        rep.tests += r.tests;
        rep.test_s += r.test_s;
        for d in &r.diffs {
            if rep.diffs.len() < 8 {
                rep.diffs.push(d.clone());
            }
        }
        rep.page_times.extend(r.page_times.iter().copied());
        rep.status = r.status;
        rep.paused = r.paused;
        rep.preempted = r.preempted;
        rep.pages = r.pages;
        rep.log_bytes = r.log_bytes;
        rep.checkpoints = r.checkpoints;
        rep.end_kept = r.end_kept;
        rep.total_s = t0.elapsed().as_secs_f64();
        Ok(())
    }

    /// Continue a run stopped at its requested page, to convergence or the
    /// end.
    pub fn finish(&mut self) -> Result<Report, String> {
        let r = self.finish_run();
        if r.is_ok() {
            self.reshipped_if_done();
        }
        r
    }

    fn finish_run(&mut self) -> Result<Report, String> {
        let _m = crate::memstat::scope(crate::memstat::tag::ENGINE);
        // (the hosts change the working directory only between compiles)
        let _cwd = crate::os::cwd_scope();
        if self.is_dead() {
            return Err("the run is over".into());
        }
        let Some(p) = self.paused.take() else {
            return Err("no run is paused".into());
        };
        // The files and lookups may have changed while the run was stopped
        // (#1514): it compared the old run's journal with them when it
        // started, and the convergence test (`Obs::test`) would keep the
        // old run's later pages on that answer. Compare again: a file the
        // old run reads later that changed since, or a later lookup whose
        // answer did, keeps the run from converging before it. (The run's
        // own reads so far are not checked here: `compile` settles or
        // abandons a stopped run whose reads changed.) What the stopped run
        // is writing itself is not a change, as in `paused_vs_changes`: the
        // `.aux` it reopened, and a file it writes and has yet to read back
        // (a book's hints written through its body and `\input` at its end:
        // on disk it holds the stopped run's part so far, not what the old
        // run read). The old run's later read of such a file is a barrier of
        // its own (`Obs::test`'s (b'), a file one of the runs writes): the
        // pages before it can be kept, and the run goes on live from there.
        // The journal is left as it was, as `dirty` leaves it.
        let saved = self.journal.clone();
        let carry = self.paused_carry();
        let again = self.changes_beside_paused(carry);
        self.journal = saved;
        let g = self.g.as_mut().unwrap();
        // The newer work is now this compile's (`set_preempt`): not the
        // stopped one's, which would stop it again at once.
        if let Some(mut o) = g
            .layer()
            .observer
            .take()
            .and_then(|o| o.into_any().downcast::<Obs>().ok())
        {
            o.preempt = self.preempt.clone();
            o.cancel = self.cancel.clone();
            o.painted = self.painted.clone();
            // (a stop the stopped run took the news for is not this one's,
            // nor news it saw at its last checkpoint: a held stop's
            // `on_checkpoint` may ask `newer_waiting` to thin after
            // `preempt_now` consumed the news, and the answer was about
            // this compile, then waiting. Kept, it stopped this run at its
            // first checkpoint with nothing newer waiting, and the `DONE`
            // held the paused run's pages so far: typing during the cold
            // open of a book left it at 31-1,130 pages, "recovered")
            o.held_stop = false;
            o.newer_seen = false;
            // The edit it is protected to is the newest one, which it has
            // not read (`paused_vs_changes`): protected to its first edit
            // still, it went one page on at every key and never came to the
            // page typed on. (Not where this compile only goes on after the
            // page it was asked for: with that page out, the run was held
            // for PROTECT_PAGES more, and every key waited for those.)
            o.painted_before = o.painted.as_ref().map_or(0, |p| p());
            let focus = focus_in_run(&self.focus);
            if focus.is_some() && focus != o.focus {
                o.aim(focus, self.journal.as_ref(), self.complete_reads.as_ref());
                o.protect_edit = self.protect_edit;
                o.hold_until = Some(o.new_pages.len() + FAR_PAGES);
            }
            self.awaiting.set(o.protect_edit && o.shown.is_none());
            match &again {
                Ok((_, changed, _)) => {
                    o.changed_lookup_last = o.changed_lookup_last.max(self.changed_lookup_last);
                    for p in changed {
                        if !o.changed.contains(p) {
                            o.changed.push(p.clone());
                        }
                        if !o.stopped_changed.contains(p) {
                            o.stopped_changed.push(p.clone());
                        }
                    }
                }
                // cannot tell: no convergence
                Err(_) => o.changed_lookup_last = Some(usize::MAX),
            }
            g.layer().observer = Some(o);
        }
        let status = g.resume_to_end().inspect_err(|_| {
            system::record_reads_into(None);
        })?;
        let mut rep = p.report;
        rep.mode = "continued".into();
        rep.paused = false;
        rep.preempted = false;
        self.after_run(p.t0, status, &mut rep)?;
        if rep.paused {
            return Ok(rep);
        }
        if crate::pdftex::take_garbage_read() {
            let (passes, modes) = (rep.passes, rep.pass_modes.clone());
            rep = self.garbage_redo(p.t0, None)?;
            if rep.paused {
                return Ok(rep);
            }
            rep.passes = passes.max(1);
            rep.pass_modes = modes;
        }
        self.compare_owed(p.t0, &mut rep)?;
        if rep.paused {
            return Ok(rep);
        }
        rep.pass_s.push(rep.total_s);
        self.more_passes(p.t0, &mut rep)?;
        if let Some(again) = self.mem_rerun(&rep, None) {
            return again;
        }
        Ok(rep)
    }

    /// `changes` against the old run's reads (`journal`) while a run is
    /// stopped that took the fixed inputs `carry` (`paused_carry`): what it
    /// writes itself is no change (`finish`).
    #[allow(clippy::type_complexity)]
    fn changes_beside_paused(
        &mut self,
        (carry, created_carry): (Vec<String>, Vec<String>),
    ) -> Result<(Vec<Edit>, Vec<String>, Option<usize>), String> {
        let live = system::reads_so_far();
        let own = live.as_ref().map(own_outputs).unwrap_or_default();
        let writing = live
            .as_ref()
            .zip(self.journal.as_ref())
            .map(|(l, j)| being_written(l, j))
            .unwrap_or_default();
        let mut fixed = self.fixed_inputs.clone();
        fixed.extend(own);
        fixed.extend(writing);
        fixed.extend(carry);
        let mut created = self.fixed_created.clone();
        created.extend(live.as_ref().map(created_outputs).unwrap_or_default());
        created.extend(created_carry);
        let saved_fixed = std::mem::replace(&mut self.fixed_inputs, fixed);
        let saved_created = std::mem::replace(&mut self.fixed_created, created);
        let changes = self.changes();
        self.fixed_inputs = saved_fixed;
        self.fixed_created = saved_created;
        changes
    }

    /// After a run returned: pause, converge or complete.
    fn after_run(&mut self, t0: Instant, status: i32, rep: &mut Report) -> Result<(), String> {
        let g = self.g.as_mut().unwrap();
        let obs = g.layer().observer.take();
        let obs: Box<Obs> = obs
            .and_then(|o| o.into_any().downcast::<Obs>().ok())
            .ok_or("the run lost its observer")?;
        rep.tests += obs.tests;
        rep.test_s += obs.test_s;
        rep.page_times.extend(obs.page_times.iter().copied());
        if rep.edited.is_none() {
            rep.edited = obs.edited;
            rep.edited_instr = obs.edited_instr;
            rep.edited_mark = obs.edited_mark;
            rep.typeset_instr = obs.typeset_instr.map(|c| c.0);
            rep.typeset_cycles = obs.typeset_instr.map(|c| c.1);
        }
        if let Some(t) = obs.test_instr {
            *rep.test_instr.get_or_insert(0) += t;
        }
        // The convergence jump's comparison of the states first, read-only
        // and stopped by newer work (`Globals::jump_adopt`): stopped, nothing
        // has changed, and the run is paused at the convergence point as if
        // preempted before its test (`finish` goes on from there, the next
        // compile settles or abandons it).
        let mut obs = obs;
        let mut adopt = None;
        let mut goes_on = None;
        if let Some((_, old)) = obs.converged {
            let g = self.g.as_mut().unwrap();
            // (newer work stops it only where it may stop the run at a
            // checkpoint: `Obs::preempt_now`'s rules)
            let may_stop = !obs.protecting() && !(obs.preempt_after_s0 && g.layer().s0.is_none());
            let pp = obs.preempt.clone().filter(|_| may_stop);
            let (pass, pages) = (obs.pass, obs.new_pages.len());
            let mut stop = move || pp.as_ref().is_some_and(|p| p(pass, pages));
            let _busy = crate::busy::enter(crate::busy::Part::Jump);
            match g.jump_adopt(old, &mut stop)? {
                // (and newer work that came while it compared stops the run
                // there too: the jump itself cannot be stopped, and takes
                // milliseconds on a long document, which the next keystroke
                // waited; lane T7-LAST12)
                // (while the user types, it waits for the next key first; not
                // where that key may not stop it: the key then waited too)
                Some(a)
                    if !(if obs.first_incremental && may_stop {
                        self.wait_for_key(&mut stop)
                    } else {
                        stop()
                    }) =>
                {
                    adopt = Some(a);
                    goes_on = Some(Instant::now());
                }
                _ => {
                    obs.converged = None;
                    obs.preempted = true;
                }
            }
        }
        if let Some((from, n)) = obs.dead_verify {
            let pages = obs.base + obs.new_pages.len();
            let bad = obs.dead_verify_bad.clone().or_else(|| {
                let old = obs.old_frames.len();
                (status != STOPPED && (pages < old || (pages > old && !obs.old_unfinished)))
                    .then(|| format!("{pages} pages, the old run {}", obs.old_frames.len()))
            });
            match bad {
                Some(why) => panic!(
                    "dead-cell verify FAILED: the convergence at page {from} ({n} words in dead cells) \
                     would have kept pages that differ from a live run: {why} (a root the walk lacks)"
                ),
                None if status != STOPPED && obs.old_unfinished => eprintln!(
                    "[dead-cells] verified: the convergence at page {from} ({n} words in dead cells) \
                     equals the live run to the unfinished old run's last page ({} of {pages} pages)",
                    obs.old_frames.len()
                ),
                None if status != STOPPED => eprintln!(
                    "[dead-cells] verified: the convergence at page {from} ({n} words in dead cells) \
                     equals the live run to its end ({pages} pages)"
                ),
                None => {}
            }
        }
        if obs.converged.is_some() {
            rep.dead_cells = obs.dead_cells;
        }
        rep.diffs.extend(obs.diffs.iter().cloned());
        rep.page_s = if rep.page_s > 0.0 {
            rep.page_s
        } else {
            obs.page_s
        };
        if status == STOPPED && obs.converged.is_none() {
            // Paused at the requested page, or preempted.
            let tried = obs.settle && obs.protect_edit && obs.long_way() && obs.shown.is_some();
            if tried && !obs.settling() {
                self.vain_from = Some(obs.base);
            }
            rep.status = status;
            rep.paused = true;
            rep.preempted = obs.preempted;
            rep.page_s = obs.page_s;
            rep.rerun_pages += obs.pages_from_here();
            rep.pages = obs.pages_so_far().max(self.pages.len());
            self.take_s0_of_stopped(&obs)?;
            obs.stop_at = None;
            let given_up = self.g.as_mut().is_some_and(|g| g.layer().given_up);
            rep.preempted |= given_up;
            // The pages so far are part of the document already (the
            // later ones are stale until the run goes on).
            self.keep_stopped(obs, t0, rep, given_up);
            return Ok(());
        }
        // #1550: the run read a file open for output whose bytes on disk a
        // checkpoint had written out ahead of a run from scratch (pdfTeX's
        // `fprintf` buffers them until the file is closed, the buffer is
        // full or the stream is opened again), so it may have read what a
        // run from scratch does not. Redo the pass from the format, with
        // that file never written out ahead, from its inputs as this pass
        // read them (its own outputs: the `.aux`).
        if let Some(p) = system::take_ahead_read() {
            system::set_no_flush(&p);
            if let Some(j) = system::reads_so_far() {
                self.fixed_inputs = own_outputs(&j);
                self.journal = Some(j);
            }
            *rep = self.cold(
                t0,
                None,
                Some(format!("{p} was read while a checkpoint had it ahead")),
            )?;
            return Ok(());
        }
        // A run that would be made again without replays (`mem_rerun`) while
        // newer work waits is no document to go on from (`Paused::dead`): an
        // environment without its `\end` in a long document
        // (`\begin{theorem}`, typed) takes the rest of it into memory, and
        // the last good run was gone at every such key.
        // (Where it took no S₀, in the preamble, there is nothing of it to
        // restart from: the next compile runs from the format, as after any
        // run without one. A reopen's own run, from S₁, is what its fills
        // converge with, `s1_fill`.)
        // Nor is one TeX gave up on (a `\begin{align}` typed in a slide without
        // its `\end`): the next compile would read the `.aux` it cut short.
        let again = self.gives_way(&obs);
        if obs.converged.is_none() && (again || self.gave_up()) && self.may_keep_dead() {
            if again {
                crate::capacity::forget_rerun();
                rep.paused = true;
                rep.preempted = true;
            }
            rep.status = status;
            rep.rerun_pages += obs.pages_from_here();
            rep.pages = obs.pages_so_far();
            if again {
                // (the later pages are stale until the next compile, as a
                // stopped run's are)
                rep.pages = rep.pages.max(self.pages.len());
            }
            self.take_s0_of_stopped(&obs)?;
            self.keep_stopped(obs, t0, rep, true);
            return Ok(());
        }
        // a complete run: its output files are the baseline now
        self.baseline.clear();
        // (from S₀ or the format: the history before S₁ is this process's;
        // not where a preparation from S₀ went on into a reopen's stored
        // rungs, whose own stretches nobody ran: `attend`)
        if !(self.s1_fills_skipped && rep.converged_at.is_some()) {
            self.s1_complete_if_from_s0();
        }
        system::guard_every_output(false);
        let base = obs.base;
        let mut pages: Vec<Page> = self.pages[..base.min(self.pages.len())].to_vec();
        pages.extend(obs.new_pages.iter().cloned());
        for (id, n) in &obs.taken {
            self.ck_pages.insert(*id, *n);
        }
        rep.rerun_pages += obs.pages_from_here();
        if let Some((j, old)) = obs.converged {
            let busy_jump = crate::busy::enter(crate::busy::Part::Jump);
            rep.converged_at = Some(j);
            let edits = obs.edits.clone();
            let g = self.g.as_mut().unwrap();
            // (an outside write to the old run's kept output: from scratch,
            // as for a restore)
            if let Some(why) = g.jump_blocked() {
                drop(busy_jump);
                *rep = self.cold(t0, None, Some(format!("cannot jump: {why}")))?;
                return Ok(());
            }
            let rec_old = g
                .pending_record(old)
                .ok_or("no record at the convergence point")?;
            let in_remap = |path: &str, off: u64| -> u64 {
                match edits.iter().find(|e| e.path == path) {
                    Some(e) => e.remap(off),
                    None => off,
                }
            };
            let new_id = obs.taken.last().map(|(i, _)| *i).ok_or("no checkpoint")?;
            let step = Step {
                threshold: pdf_len(&rec_old) as i64,
                delta: pdf_len(&g.record_of(new_id)?) as i64 - pdf_len(&rec_old) as i64,
                // (OBJ-RENUMBER: the offsets the jump puts in, last, so
                // that they win over earlier overrides of the same words)
                overrides: {
                    let mut o = obs.positions.clone();
                    if let Some(oj) = &obs.obj_jump {
                        o.extend(crate::objrows::offset_words(g, &oj.words));
                    }
                    o
                },
                lines: obs.shifts.clone(),
            };
            let notes_new = g.record_of(new_id)?.notes;
            // #2309 (the Commander's ruling on #2502's item 4): the room the
            // old run's history had at the convergence point, and the new
            // run's there (the convergence test does not compare
            // `lo_mem_max` and `hi_mem_min`, `iso::scalar_covered`)
            let rooms = (g.mem_room_of(old), g.mem_room_of(new_id));
            // RECONVERGE: the output files open here whose bytes up to here
            // are not the old run's (while the restore's old bytes are
            // still known: `written_same`); the PDF file always (nothing
            // the run reads, and too long to compare)
            let recon_dirty: Vec<String> = if obs.rerun_from.is_some() {
                let new_rec = g.record_of(new_id)?;
                let mut d = obs.recon_dirty.clone();
                for f in &rec_old.files {
                    if let Stream::Out { path, .. } = &f.stream {
                        let k = system::out_key(path);
                        if !d.contains(&k)
                            && (path.ends_with(".pdf")
                                || !written_same(g, &rec_old, &new_rec, path))
                        {
                            d.push(k);
                        }
                    }
                }
                d
            } else {
                vec![]
            };
            // The old run's bytes cannot be written after the new run's (a
            // full disk): from the format, where pdfTeX reports it itself
            // (`fwrite() failed`), from this pass's inputs as it read them.
            if let Err(e) = g.redo_to_remapped_with(old, &in_remap, adopt.take()) {
                drop(busy_jump);
                if let Some(j) = system::reads_so_far() {
                    self.fixed_inputs = own_outputs(&j);
                    self.journal = Some(j);
                }
                *rep = self.cold(t0, None, Some(format!("cannot jump: {e}")))?;
                return Ok(());
            }
            // RECONVERGE (`reconverge_from`): after a barrier the run goes on
            // from the old run's checkpoint before it and tests again with
            // the old run's later checkpoints, which then stay its own: the
            // corrections below that hold only while the old run does not
            // touch what differs reach that checkpoint and no further.
            let recon = obs
                .rerun_from
                .filter(|&m| self.reconverge_ok(m, &obs, self.ck_pages.contains_key(&m)));
            let g = self.g.as_mut().unwrap();
            if obs.debug {
                if let Some(m) = recon {
                    eprintln!("[incr] reconverge: the corrections reach {m}");
                }
            }
            // READ-TRACK (`crate::dormant`): the dormant line's new words in
            // every kept state from the convergence point on, before the
            // restore of `rerun_from` below
            if let Some(dj) = &obs.dormant {
                crate::dormant::apply(g, old, dj)?;
                rep.dormant = true;
            }
            // OBJ-RENUMBER (`crate::objrows`): the renumbered objects' rows
            // and `avl` entries, as the new run has them, in every kept state
            // from the convergence point on, before the restore below
            // A jump between string pools that differ keeps the new run's
            // states up to here and the old run's after: a string number
            // names another text on each side. A later renumbering that
            // puts names in must not reach past it (`objrows::POOL_BREAK`,
            // a touch of every name in the first old-run record after it).
            if obs.pool_break {
                let chain = g.arena.checkpoint_ids().to_vec();
                let at = chain
                    .iter()
                    .position(|&i| i == new_id)
                    .or_else(|| chain.iter().position(|&i| i == old));
                if obs.debug {
                    eprintln!(
                        "[incr] pool boundary: new {new_id} at {:?}, old {old} at {:?}, marks {:?}",
                        chain.iter().position(|&i| i == new_id),
                        chain.iter().position(|&i| i == old),
                        at.and_then(|a| chain.get(a + 1))
                    );
                }
                if let Some(&next) = at.and_then(|a| chain.get(a + 1)) {
                    g.patch_record(next, &mut |r| {
                        if r.lines.objs.last() != Some(&crate::objrows::POOL_BREAK) {
                            r.lines.objs.push(crate::objrows::POOL_BREAK);
                        }
                    });
                }
                if obs.debug {
                    eprintln!(
                        "[incr] pools differ at the jump: break before {:?}",
                        at.and_then(|a| chain.get(a + 1))
                    );
                }
            }
            // REG-SHIFT (`crate::regshift`): the shifted registers' values
            // and their marks' digits, and the old run's marked lists at the
            // convergence point (the record there is the new run's)
            match &obs.reg_jump {
                Some(v) => crate::regshift::apply(g, old, recon, &rec_old.lines.regs, v)?,
                None => {
                    let t = rec_old.lines.regs.taints.clone();
                    g.patch_record(old, &mut |r| r.lines.regs.taints = t.clone());
                }
            }
            if let Some(oj) = &obs.obj_jump {
                g.arena.set_upto(old, recon, &oj.words)?;
                // (each later stretch of another pool in its own numbering,
                // from its first checkpoint on: OBJ-RENUMBER.md §10.5)
                let chain = g.arena.checkpoint_ids().to_vec();
                let pos = |id: CheckpointId| chain.iter().position(|&i| i == id);
                let end = recon.and_then(pos);
                for (id, w) in &oj.segs {
                    if pos(*id).is_some_and(|p| end.is_none_or(|e| p <= e)) {
                        g.arena.set_upto(*id, recon, w)?;
                    }
                }
                let avl = oj.avl.clone();
                g.patch_records_upto(old, recon, &mut |r| r.cstate.avl.put(&avl));
                crate::pdftex::with_state(|s| s.avl.put(&avl));
            }
            // AUX-SHIFT: the new meanings of the `.aux` entries that differed,
            // in every kept state from the convergence point on, up to the
            // barrier's checkpoint (`rerun_from`) or the run's end; a restore
            // of one puts them in (`defpatch`)
            if let Some(p) = &obs.aux_jump {
                let chain = g.checkpoints();
                if let Some(a) = chain.iter().position(|&i| i == old) {
                    let b = obs
                        .rerun_from
                        .and_then(|m| chain.iter().position(|&i| i == m))
                        .unwrap_or(chain.len().saturating_sub(1));
                    let p = std::sync::Arc::new(p.clone());
                    patch_kept(&mut self.defpatch, &chain[a..=b.max(a)], &p);
                    if obs.debug {
                        eprintln!(
                            "[incr] aux-shift: {} meanings into {} kept checkpoints",
                            p.defs.len(),
                            b.max(a) + 1 - a
                        );
                    }
                }
            }
            // (the new run's checkpoint at the convergence point is that
            // point too: its counts are the old run's there, so that a later
            // test against it reads the old run's later records)
            g.patch_record(new_id, &mut |r| r.dorm = rec_old.dorm);
            // The old run's diagnostics from the convergence point on, in the
            // new numbering (DESIGN.md §5.3 rule (c), `crate::lineshift`).
            // (RECONVERGE: the notes after the barrier's checkpoint, the old
            // run's own, are moved by the jump that keeps them; and the
            // definition sites, all moved by the first jump of the pass)
            let notes_to = match recon {
                Some(m) => g.record_of(m)?.notes,
                None => usize::MAX,
            };
            crate::diag::move_lines_in(notes_new, notes_to, &obs.shifts);
            if !obs.recon_inner {
                crate::diag::move_def_lines(&obs.shifts);
            }
            // the characters only one run had used, into the old run's states
            // from the convergence point on (see `same_words`)
            g.carry_used_chars(old, &obs.chars)?;
            // `history`, where it differed (see `same_words`): the new run's
            // value from the convergence point on, `warning_issued` (if the
            // new run's is `spotless`) from the first old state after the old
            // run passed a place that raises it, and `error_message_issued`
            // from the first old state after an error the old run issued
            // since (applied last: it holds over a later warning).
            if let Some((off, word)) = obs.hist {
                let new = history_of(word);
                let set = |h: i32| move |v: u64| (v & !0xffff_ffff) | u64::from(h as u32);
                g.arena.map_from(old, off, &set(new))?;
                let mut live = new;
                if new < HISTORY_ERROR {
                    let base = g.record_of(old)?;
                    let (base_e, base_w) = (base.errors, base.warnings);
                    let chain = g.checkpoints();
                    let at = chain
                        .iter()
                        .position(|&i| i == old)
                        .ok_or("no convergence point")?;
                    let mut first = |more: &dyn Fn(&crate::checkpoint::ExtRecord) -> bool| {
                        chain[at + 1..]
                            .iter()
                            .copied()
                            .find(|&i| g.record_of(i).is_ok_and(|r| more(&r)))
                    };
                    let first_w = first(&|r| r.warnings > base_w);
                    let first_e = first(&|r| r.errors > base_e);
                    if new < HISTORY_WARNING {
                        if let Some(w) = first_w {
                            g.arena.map_from(w, off, &set(HISTORY_WARNING))?;
                        }
                        if crate::diag::warnings() > base_w {
                            live = HISTORY_WARNING;
                        }
                    }
                    if let Some(e) = first_e {
                        g.arena.map_from(e, off, &set(HISTORY_ERROR))?;
                    }
                    if crate::diag::errors() > base_e {
                        live = HISTORY_ERROR;
                    }
                }
                g.history = live;
                if self.opts.debug {
                    eprintln!("[incr] history {new} from the convergence point on (live {live})");
                }
            }
            // The old run's checkpoints from the convergence point on hold
            // its PDF file positions: correct them whenever one is restored.
            let chain = g.checkpoints();
            if let Some(at) = chain.iter().position(|&i| i == old) {
                // (RECONVERGE: after the barrier's checkpoint the old run's
                // checkpoints take the positions only, but those of the
                // renumbered rows, which the old run may have written since;
                // the next run's test shifts their lines, and its jump
                // corrects them as this one does)
                let end = recon
                    .and_then(|m| chain.iter().position(|&i| i == m))
                    .map_or(chain.len(), |e| e + 1);
                let later = Step {
                    threshold: step.threshold,
                    delta: step.delta,
                    overrides: match &obs.obj_jump {
                        Some(oj) => crate::objrows::overrides_outside(g, &oj.words, &obs.positions),
                        None => obs.positions.clone(),
                    },
                    lines: vec![],
                };
                for (k, &id) in chain.iter().enumerate().skip(at) {
                    let s = if k < end { &step } else { &later };
                    self.reloc.entry(id).or_default().push(s);
                }
                // #2309: those checkpoints now stand for a history that had
                // the new run's room at the convergence point, not the old
                // run's: what the new run took more (or less) is their
                // debt, so the end check of the run that finishes the
                // compile from one of them (`Globals::flashtex_cap_run_end`)
                // counts it, as the end check of a compile that did not
                // converge would. (Unknown for a checkpoint read from S₁'s
                // file: then none.)
                if let (Some(o), Some(n)) = rooms {
                    g.add_mem_debt(&chain[at..end.max(at)], o - n);
                }
            }
            // The journal: the new run's so far, then the old run's after
            // the convergence point.
            let mut jn = system::record_reads_into(None).unwrap_or_default();
            if let Some(jo) = &self.journal {
                jn.extend_from(jo, rec_old.reads, jo.end());
            }
            // The old run's later pages.
            let old_base = self.pages.len().min(j);
            pages.extend(self.pages[old_base..].iter().cloned());
            self.pages = pages;
            // The pages of abandoned runs are shipped again (no test comes
            // before the last of them, `next_test`): owed no more, whether
            // or not the end below is stopped.
            if obs.base <= self.reemit_after && j >= self.reemit_pages {
                self.reemit_pages = 0;
            }
            if obs.protect_edit && obs.long_way() {
                self.vain_from = None;
            }
            if let Some(m) = recon {
                // (the kept checkpoints the line shift cannot be put right
                // in, as below; those after `m` are the next run's to judge)
                if !obs.shifts.is_empty() {
                    let g = self.g.as_mut().unwrap();
                    let chain = g.checkpoints();
                    let at = |c: CheckpointId| chain.iter().position(|&i| i == c);
                    let between: std::collections::HashSet<CheckpointId> = match (at(old), at(m)) {
                        (Some(a), Some(b)) if a < b => chain[a + 1..b].iter().copied().collect(),
                        _ => Default::default(),
                    };
                    let dirty: std::collections::HashSet<CheckpointId> = g
                        .checkpoints_where(&|i, r| {
                            between.contains(&i) && obs.shifts.iter().any(|s| s.dirty(&r.lines))
                        })
                        .into_iter()
                        .collect();
                    if !dirty.is_empty() {
                        g.retain_checkpoints(&|i| !dirty.contains(&i));
                    }
                }
                self.journal = Some(jn);
                drop(busy_jump);
                return self.reconverge_from(t0, m, &obs, recon_dirty, rep);
            }
            // `\end{document}` re-runs: from the old run's last page's
            // checkpoint (later ones may be past its re-read of the .aux),
            // or from the last page checkpoint before the old run's first
            // later barrier, which the run then re-does (`Obs::rerun_point`).
            let mut last = match obs.rerun_from {
                Some(m) => m,
                None => self.end_point().ok_or("no checkpoint")?,
            };
            let g = self.g.as_mut().unwrap();
            if obs.rerun_from.is_none() {
                let facts = EndFacts {
                    page_cks: self.pages.iter().filter_map(|p| p.ckpt).collect(),
                    ck_pages: &self.ck_pages,
                    pages: self.pages.len(),
                    unfinished: self.unfinished,
                };
                match end_kept(g, &jn, &obs, last, &facts) {
                    Ok(l) => {
                        if self.opts.debug {
                            eprintln!("[incr] the end goes on from the old run's {l}, not {last}");
                        }
                        last = l;
                        rep.end_kept = true;
                    }
                    Err(why) => {
                        if self.opts.debug {
                            eprintln!("[incr] the end re-runs from {last}: {why}");
                        }
                    }
                }
            }
            let last_pages = *self.ck_pages.get(&last).unwrap_or(&self.pages.len());
            if obs.rerun_from.is_some() {
                rep.rerun_from = Some(last_pages);
                rep.tail_from = Some(last_pages);
            }
            let rec_last = g.record_of(last)?;
            if let Err(e) = g.restore_discard(last) {
                // (an output file open there was opened for output again
                // since: its content then is gone)
                *rep = self.cold(t0, None, Some(format!("cannot restore the end: {e}")))?;
                return Ok(());
            }
            let g = self.g.as_mut().unwrap();
            if let Some(rs) = self.reloc.get(&last) {
                rs.apply(g);
                if rs.count > 0 && g.rs_on {
                    self.seen_memo.rebuild(g, last, rs.count);
                }
            }
            // The old run's checkpoints after the convergence point that the
            // line shift cannot be put right in are never restored: their
            // pages stay, they go (`crate::lineshift::Shift::dirty`).
            if !obs.shifts.is_empty() {
                let chain = g.checkpoints();
                let after: std::collections::HashSet<CheckpointId> = chain
                    .iter()
                    .skip_while(|&&i| i != old)
                    .skip(1)
                    .filter(|&&i| i != last)
                    .copied()
                    .collect();
                let dirty: std::collections::HashSet<CheckpointId> = g
                    .checkpoints_where(&|i, r| {
                        after.contains(&i) && obs.shifts.iter().any(|s| s.dirty(&r.lines))
                    })
                    .into_iter()
                    .collect();
                if !dirty.is_empty() {
                    if self.opts.debug {
                        eprintln!(
                            "[incr] {} old checkpoints dropped: lines the shift cannot correct",
                            dirty.len()
                        );
                    }
                    g.retain_checkpoints(&|i| !dirty.contains(&i));
                }
            }
            for p in self.defpatch.get(&last).cloned().unwrap_or_default() {
                crate::readset::apply_patch(g, &p)?;
                crate::auxread::flag_patched(g, &p);
            }
            system::record_reads_into(Some(truncate_journal(
                &jn,
                rec_last.reads,
                rec_last.effects_len,
                &self.dirs_checked,
            )));
            // (READ-TRACK: after a dormant line the edited page is one the
            // run goes on to, compared with the old run's, from the compile's start)
            let frames: Vec<[u64; 2]> = self.pages.iter().map(|p| p.frame).collect();
            self.pages.truncate(last_pages);
            let mut o2 = self.observer(t0, last_pages, None);
            // (the rest of the same run: the files it took as fixed inputs
            // are still another stopped run's partial output)
            o2.fixed_carry = obs.fixed_carry.clone();
            o2.created_carry = obs.created_carry.clone();
            o2.in_end = obs.rerun_from.is_none() && !self.unfinished;
            if obs.dormant.is_some() {
                o2.old_frames = frames;
                o2.cpu0 = obs.cpu0;
                o2.instr0 = obs.instr0;
            }
            o2.pdf = rec_last.files.iter().find_map(|f| match &f.stream {
                Stream::Out { path, len, .. } if path.ends_with(".pdf") => {
                    Some((path.clone(), *len))
                }
                _ => None,
            });
            // (after an unfinished old run -- a preempted one kept by
            // `settle_paused` -- this is the rest of the document)
            o2.preempt = self.preempt.clone();
            o2.cancel = self.cancel.clone();
            let g = self.g.as_mut().unwrap();
            g.layer().timed_at_objects = o2.in_end;
            g.layer().observer = Some(Box::new(o2));
            drop(busy_jump);
            let st = g.resume_to_end().inspect_err(|_| {
                system::record_reads_into(None);
            })?;
            let o2: Box<Obs> = g
                .layer()
                .observer
                .take()
                .and_then(|o| o.into_any().downcast::<Obs>().ok())
                .ok_or("the run lost its observer")?;
            if let Some(t) = goes_on.filter(|_| st != STOPPED) {
                self.end_takes = t.elapsed().max(self.end_takes * 15 / 16);
            }
            if st == STOPPED {
                // preempted: `finish` completes it (`after_run` with this
                // observer), or the next compile settles it
                rep.status = st;
                rep.paused = true;
                rep.preempted = true;
                rep.rerun_pages += o2.new_pages.len();
                rep.pages = o2.pages_so_far();
                let given_up = self.g.as_mut().is_some_and(|g| g.layer().given_up);
                self.keep_stopped(o2, t0, rep, given_up);
                return Ok(());
            }
            rep.tail_pages += o2.new_pages.len();
            if self.gave_up() && self.may_keep_dead() {
                // (the rest of the document, `Paused::dead`)
                rep.status = st;
                rep.pages = o2.pages_so_far();
                self.keep_stopped(o2, t0, rep, true);
                return Ok(());
            }
            self.pages.extend(o2.new_pages.iter().cloned());
            for (id, n) in &o2.taken {
                self.ck_pages.insert(*id, *n);
            }
            if obs.dormant.is_some() && rep.edited.is_none() {
                rep.edited = o2.edited;
                rep.edited_instr = o2.edited_instr;
                rep.edited_mark = o2.edited_mark;
                rep.page_times.extend(o2.page_times.iter().copied());
            }
            rep.status = st;
        } else {
            self.pages = pages;
            rep.status = status;
            let g = self.g.as_mut().unwrap();
            g.abandon_pending();
        }
        // (the document is complete again, its newest checkpoints the end's)
        self.unfinished = false;
        self.complete_reads = None;
        self.journal = system::record_reads_into(None);
        if let Some(j) = &self.journal {
            self.lookup_dirs = j.dirs.clone();
        }
        // A pass from the arm point that read an `.aux` took the `.aux`
        // point at its open: the anchor from now on, as for a document
        // opened with its `.aux` (lane COLD-OPEN)
        let moved = self
            .g
            .as_mut()
            .is_some_and(|g| std::mem::take(&mut g.layer().aux_moved));
        if moved {
            self.s0 = None;
        }
        if self.s0.is_none() {
            if let Some(j) = self.journal.take() {
                let r = self.take_s0(&j);
                self.journal = Some(j);
                r?;
            }
        }
        let g = self.g.as_mut().unwrap();
        // Forget page counts of checkpoints no longer retained.
        let ids: std::collections::HashSet<CheckpointId> = g.checkpoints().into_iter().collect();
        self.ck_pages.retain(|k, _| ids.contains(k));
        // and their corrections of meanings and positions (the pending
        // branch's too: they are reattached at a convergence). Without
        // this every checkpoint ever corrected kept its entry (lane
        // MEMORY-SAFETY, docs/evidence/mem-soak-2026-10-04/).
        let pending = g.pending_ids();
        self.reloc
            .retain(|k, _| ids.contains(k) || pending.contains(k));
        self.defpatch
            .retain(|k, _| ids.contains(k) || pending.contains(k));
        for p in self.pages.iter_mut() {
            if p.ckpt.is_some_and(|c| !ids.contains(&c)) {
                p.ckpt = None;
            }
        }
        self.enforce_budget();
        let g = self.g.as_mut().unwrap();
        rep.pages = self.pages.len();
        rep.log_bytes = g.arena.log_bytes();
        rep.checkpoints = g.checkpoints().len();
        rep.total_s = t0.elapsed().as_secs_f64();
        if rep.page_s == 0.0 {
            rep.page_s = rep.total_s;
        }
        Ok(())
    }

    /// Whether TeX gave up on the run that just ended, and not on the one
    /// before it: that one is no better to go back to, and its `.aux`, cut
    /// short, is read from the document's start (`\include\end{frame}` on the
    /// way to `\includegraphics`: that run could not be undone).
    fn gave_up(&self) -> bool {
        let fatal = |h: i32| h == FATAL_ERROR_STOP;
        self.g.as_ref().is_some_and(|g| fatal(g.history))
            && self.before_pass.as_ref().is_some_and(|b| !fatal(b.history))
    }

    /// Whether the run that just ended is to be made again (`mem_rerun`) and
    /// newer work waits, which makes its own.
    fn gives_way(&self, obs: &Obs) -> bool {
        crate::capacity::rerun_due(self.mem_rerunning) && obs.newer_waits()
    }

    /// Whether the run that just ended can be kept as a stopped one
    /// (`Paused::dead`), beside the last good one.
    fn may_keep_dead(&mut self) -> bool {
        let Some(g) = self.g.as_mut() else {
            return false;
        };
        !self.s1_filling
            && (self.s0.is_some() || g.layer().s0.is_some())
            && (self.s1_open.is_none() || !g.pending_ids().is_empty())
    }

    /// The run kept is one TeX gave up on (`Paused::dead`).
    fn is_dead(&self) -> bool {
        self.paused.as_ref().is_some_and(|p| p.dead)
    }

    /// A run stopped (`rep` says how) is kept, with its observer, for the
    /// next compile to go on with, go back to, settle or abandon; a `dead`
    /// one to settle or abandon.
    fn keep_stopped(&mut self, mut obs: Box<Obs>, t0: Instant, rep: &mut Report, dead: bool) {
        rep.total_s = t0.elapsed().as_secs_f64();
        obs.preempted = false;
        // What the report has counted already.
        obs.tests = 0;
        obs.test_s = 0.0;
        obs.diffs.clear();
        obs.page_times.clear();
        if let Some(g) = self.g.as_mut() {
            g.layer().observer = Some(obs);
        }
        self.paused = Some(Paused {
            report: rep.clone(),
            t0,
            dead,
        });
    }

    /// A run from the format stopped past S₀ (it stops there no earlier):
    /// the next compile restarts from S₀ or later.
    fn take_s0_of_stopped(&mut self, obs: &Obs) -> Result<(), String> {
        if self.s0.is_some() {
            return Ok(());
        }
        let past_s0 = self.g.as_mut().is_some_and(|g| g.layer().s0.is_some());
        let Some(j) = system::reads_so_far().filter(|_| past_s0) else {
            return Ok(());
        };
        self.take_s0(&j)?;
        // (and the pages shipped before it: a page of the preamble)
        if let Some(id) = self.s0.as_ref().map(|s| s.id) {
            if let Some(&(_, n)) = obs.taken.iter().find(|(i, _)| *i == id) {
                self.ck_pages.insert(id, n);
            }
        }
        Ok(())
    }

    /// S₀'s key (DESIGN.md §5.1), after a run from the format: for the
    /// anchor of incremental runs it took, the `.aux` point if there was
    /// one (inside `\document`, before the `.aux` is read), else S₀. A file
    /// the run read before it is covered by the key; one read after it (the
    /// `.aux`) by the journal, like the document's own files. `j` is what
    /// the run read, all of it or (a run stopped past S₀) so far: the key
    /// takes what was read before the anchor only, and the commands run
    /// before it (`host::make_key`).
    fn take_s0(&mut self, j: &ReadLog) -> Result<(), String> {
        let g = self.g.as_mut().ok_or("no engine")?;
        let anchor = {
            let l = g.layer();
            let _ = l.s0_reads.take();
            l.aux_point.or(l.s0)
        };
        let Some(id) = anchor else {
            return Ok(());
        };
        let rec = g.record_of(id)?;
        match host::make_key(g, id, &rec, j, self.clock, &self.first_line) {
            Ok(key) => {
                self.s0 = Some(host::S0 { id, key });
                self.s0_taken += 1;
                // (the pages shipped before it, as the run counted them at
                // the anchor: none, unless the preamble shipped a page --
                // text before `\documentclass` -- which a restart at S₀
                // keeps)
                self.ck_pages.entry(id).or_insert(0);
                let mut open: Vec<String> = rec
                    .files
                    .iter()
                    .filter_map(|f| match &f.stream {
                        Stream::In { path, .. } => Some(path.clone()),
                        _ => None,
                    })
                    .collect();
                // (and the whole reads the key leaves to the journal)
                let arm = g.layer().arm_reads;
                for (i, f) in j.files[..rec.reads.0.min(j.files.len())].iter().enumerate() {
                    if host::whole_after_arm(arm, i, f) && !open.contains(&f.path) {
                        open.push(f.path.clone());
                    }
                }
                self.key_cover = (rec.reads.0, open);
            }
            Err(e) => eprintln!("flashtex-host: no S0: {e}"),
        }
        Ok(())
    }

    /// Where `\end{document}` re-runs from: the checkpoint of the newest
    /// page whose checkpoint is retained (checkpoints after the last page
    /// may be inside `\end{document}`, past its re-read of the `.aux`),
    /// else the anchor.
    fn end_point(&self) -> Option<CheckpointId> {
        self.pages
            .iter()
            .rev()
            .find_map(|p| p.ckpt)
            .or_else(|| self.s0.as_ref().map(|s| s.id))
    }

    /// Keep the undo logs within the budget (DESIGN.md §5.2); see [`thin`].
    fn enforce_budget(&mut self) {
        let cursor = self.cursor;
        let s0 = self.s0.as_ref().map(|s| s.id);
        // (the loaded format's image is held within the same budget)
        let budget = self.opts.budget.saturating_sub(crate::fmtimage::bytes());
        let (dense, far) = (self.opts.dense, self.opts.far);
        // (`attend`: newer work comes first; the compile it is does this)
        let newer = self.attend_newer.clone();
        let Some(g) = self.g.as_mut() else { return };
        // (`crate::midline`: the checkpoints a refill left holding the old line)
        let stale = std::mem::take(&mut self.stale_midline);
        if !stale.is_empty() {
            g.retain_checkpoints(&|id| !stale.contains(&id));
        }
        let pages: HashMap<CheckpointId, usize> = self
            .pages
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.ckpt.map(|c| (c, i + 1)))
            .collect();
        // (S₁ opened from disk stays while the history before it is not
        // this process's: the fill converges with it)
        // (and a ladder's rungs: its fills converge with them, lane REOPEN)
        let mut keep: Vec<CheckpointId> = self.s1_open.into_iter().collect();
        if self.s1_open.is_some() {
            keep.extend(&self.s1_rungs);
        }
        thin(
            g,
            budget,
            dense,
            far,
            cursor,
            s0,
            &keep,
            &pages,
            &self.ck_pages,
            &mut || newer.as_ref().is_some_and(|p| p()),
        );
        let ids: std::collections::HashSet<CheckpointId> = g.checkpoints().into_iter().collect();
        self.ck_pages.retain(|k, _| ids.contains(k));
        // and their corrections of meanings and positions (the pending
        // branch's too: they are reattached at a convergence). Without
        // this every checkpoint ever corrected kept its entry (lane
        // MEMORY-SAFETY, docs/evidence/mem-soak-2026-10-04/).
        let pending = g.pending_ids();
        self.reloc
            .retain(|k, _| ids.contains(k) || pending.contains(k));
        self.defpatch
            .retain(|k, _| ids.contains(k) || pending.contains(k));
        for p in self.pages.iter_mut() {
            if p.ckpt.is_some_and(|c| !ids.contains(&c)) {
                p.ckpt = None;
            }
        }
    }
}

/// A PREAMBLE-PATCH comparison gives up when more words differ than this,
/// or the changed meanings' lists hold more than twice as many cells: what
/// it saves is the end of the preamble and `\begin{document}`'s hooks (about
/// 400 M instructions on full-100t), and its cost grows with the difference.
/// Measured on full-100t with longer titles (mac-m1max-a): 74 differing
/// words cost 47 M; 1,787 cost 51 M; 8,676 (a 5,000-character title) cost
/// 58 M and saved 390 M; 51,782 (30,000 characters) cost 110 M here and
/// 465 M in review. A refused comparison costs 17-25 M, once in
/// `PRE_PATCH_RETRY` keystrokes.
const PRE_PATCH_MAX_WORDS: usize = 16384;

/// After a PREAMBLE-PATCH comparison failed, the keystrokes on its line
/// try one again every this many (`Session::pre_patch_miss`).
const PRE_PATCH_RETRY: u32 = 8;

/// S₁ (`Session::prepare_s1`) is taken at least this many pages before the
/// viewport (a reopen at a page or two earlier still uses it) and this many
/// after the start (closer, S₀ is as fast).
const S1_MARGIN: usize = 2;
const S1_MIN_PAGES: usize = 4;

/// PREAMBLE-PATCH is on (`FLASHTEX_PREAMBLE_PATCH=off`: not).
fn pre_patch_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FLASHTEX_PREAMBLE_PATCH").as_deref() != Ok("off"))
}

/// The line of the main file at whose end a run restarted in the preamble
/// at the point whose record is `rec` takes `Q` (`PrePatch`): the first
/// after the edit's, when the edit is the only one and in the main file
/// (`input_file[1]`, as `crate::midline` finds it), of known content (the
/// journal's `j`).
fn pre_patch_line(rec: &ExtRecord, edits: &[Edit], j: &ReadLog) -> Option<i32> {
    let Some(Stream::In { path, .. }) = rec.files.get(4).map(|f| &f.stream) else {
        return None;
    };
    let [e] = edits else { return None };
    if e.path != *path || e.old_mid >= u64::MAX / 4 {
        return None;
    }
    let now = j
        .files
        .iter()
        .find(|f| f.path == e.path)
        .and_then(|f| f.content.as_deref())?;
    let (line, _) = crate::texlines::line_of(now, (e.prefix + e.new_mid) as usize);
    i32::try_from(line + 1).ok()
}

/// A preamble restart's comparison (`PrePatch`) with the old run's `Q`,
/// `q`, for a run restored to the point whose record is `rec`, with the old
/// run's journal `j`: when every changed file is an edit of known content
/// that moves no line, and `q` is in the old run the restore detached.
fn pre_patch_arm(
    g: &mut Globals,
    q: CheckpointId,
    before: crate::readset::Patch,
    anchor: CheckpointId,
    rec: &ExtRecord,
    j: &ReadLog,
    obs: &Obs,
) -> Option<PrePatch> {
    let known = |p: &String| {
        obs.edits
            .iter()
            .any(|e| e.path == *p && e.old_mid < u64::MAX / 4)
    };
    if obs.edits.is_empty() || !obs.shifts.is_empty() || !obs.changed.iter().all(known) {
        return None;
    }
    if !g.pending_ids().contains(&q) {
        return None;
    }
    let o = g.pending_record(q)?;
    let cut = |a: usize, b: usize, n: usize| a.min(n)..b.min(n).max(a.min(n));
    let now: HashMap<String, std::sync::Arc<Vec<u8>>> = obs
        .edits
        .iter()
        .filter_map(|e| {
            let f = j
                .files
                .iter()
                .find(|f| f.path == e.path && f.content.is_some())?;
            Some((e.path.clone(), f.content.clone()?))
        })
        .collect();
    Some(PrePatch {
        probe: crate::revalidate::Probe {
            windows: vec![],
            bad_lookup: None,
            page: 0,
            at: None,
            anchor: None,
            then_patch: None,
            then_probe: None,
            alone: false,
            from: q,
            p1: q,
            p2: q,
            old_files: j.files[cut(rec.reads.0, o.reads.0, j.files.len())].to_vec(),
            old_lookups: j.lookups[cut(rec.reads.1, o.reads.1, j.lookups.len())].to_vec(),
            old_outputs: j.outputs[cut(rec.reads.2, o.reads.2, j.outputs.len())].to_vec(),
            later_outputs: j.outputs[o.reads.2.min(j.outputs.len())..].to_vec(),
            p0: rec.clone(),
            now,
        },
        before,
        anchor,
        changed_reads: j
            .files
            .iter()
            .enumerate()
            .filter(|(_, f)| obs.changed.contains(&f.path))
            .map(|(i, _)| i)
            .collect(),
    })
}

/// Each journal file's first read (its index in `j.files`), by path.
fn first_reads<'a>(j: &'a ReadLog, changed: &[String]) -> HashMap<&'a str, usize> {
    // (only the changed files': the callers look up nothing else, and a
    // journal lists hundreds of reads)
    let mut m = HashMap::new();
    for (i, f) in j.files.iter().enumerate() {
        if changed.contains(&f.path) {
            m.entry(f.path.as_str()).or_insert(i);
        }
    }
    m
}

/// Where the user typed (`Session::focus`), in the text the run reads
/// (`Later`).
fn focus_in_run(focus: &Option<(String, u64)>) -> Option<(String, u64)> {
    focus.clone().map(|(p, n)| {
        let shift = system::read_as_of(&p).map_or(0, |(_, s)| s);
        (p, n.saturating_add_signed(-shift))
    })
}

/// The edits' line shifts, their lines before the edit counted from where
/// the engine, at a checkpoint whose record is `rec`, reads each file.
/// One file under two names (a symlink, a case variant) is in the journal
/// twice, with the same edit: one shift (#1591). Only an identical edit is
/// merged, whatever the names say: two files that a stale or wrong
/// resolution takes for one keep their own shifts, `first` and all; and the
/// merged shift keeps every name, so that two byte-identical files edited
/// alike both keep their lines' shift.
fn resolved_shifts(
    g: &Globals,
    rec: &ExtRecord,
    shifts: Vec<crate::lineshift::Pending>,
) -> Vec<crate::lineshift::Shift> {
    let mut pending: Vec<crate::lineshift::Pending> = vec![];
    for p in shifts {
        match pending.iter_mut().find(|q| q.same_edit(&p)) {
            Some(q) => q.absorb(p),
            None => pending.push(p),
        }
    }
    let at = |p: crate::lineshift::Pending| {
        let (line, at) = crate::lineshift::level_at(g, rec, p.names());
        p.resolve(line, at)
    };
    pending.into_iter().map(at).collect()
}

/// Where the line before each edit begins in its file (up to the edit both
/// runs' files are the same): `Layer::before_edited`.
fn lines_before(edits: &[Edit], j: &ReadLog) -> Vec<(String, u64)> {
    let mut lines = vec![];
    for e in edits {
        let old = j.files.iter().find(|f| f.path == e.path);
        let before = old
            .and_then(|f| f.content.as_deref())
            .and_then(|c| c.get(..e.prefix as usize));
        // the newline that ends the line before, and where it begins
        let end = before.and_then(|b| b.iter().rposition(|&c| c == b'\n'));
        if let Some((b, end)) = before.zip(end) {
            let start = b[..end].iter().rposition(|&c| c == b'\n');
            lines.push((e.path.clone(), start.map_or(0, |i| i as u64 + 1)));
        }
    }
    lines
}

/// Whether the run with journal `j` read nothing of `path` after the
/// checkpoint whose record is `r`: not open there, nor opened again.
fn unread_after(j: &ReadLog, r: &ExtRecord, path: &str) -> bool {
    let key = system::out_key(path);
    !r.files
        .iter()
        .any(|f| matches!(&f.stream, Stream::In { path, .. } if system::out_key(path) == key))
        && !j
            .files
            .iter()
            .skip(r.reads.0)
            .any(|f| f.closed_at.is_none() && system::out_key(&f.path) == key)
}

/// How much of a file a reader open at `offset` has seen (review of
/// #1551): the bytes before `offset`, and one more where reading the line
/// that ends there looked at what follows it. `read_tex_line` ends a line at
/// `\r` only after peeking at the next byte (an `\n` would belong to the
/// line), and ends the last line, when the file does not end in `\n`, at the
/// end of the file: text appended there extends that line. So a reader at
/// the old end of a file whose last byte was not `\n`, or just after an
/// `\r`, has seen the byte at `offset` (or the end). `now` is the file as it
/// is now, the same as before the change `e` up to `e.prefix`; without it,
/// the conservative answer.
pub(crate) fn read_through(offset: u64, e: &Edit, now: Option<&[u8]>) -> u64 {
    if offset > e.prefix {
        return offset;
    }
    let Some(now) = now else {
        return offset + 1;
    };
    let old_len = (now.len() as u64 + e.old_mid).saturating_sub(e.new_mid);
    let before = offset
        .checked_sub(1)
        .and_then(|i| now.get(i as usize).copied());
    if before == Some(b'\r') || (offset == old_len && before != Some(b'\n')) {
        offset + 1
    } else {
        offset
    }
}

/// Whether what the reads of `path` in `files` took of it is as it was: each
/// a stream closed with fewer than `at` of its bytes consumed, or a question
/// for its length, still `len`. LaTeX's `\IfFileExists` asks that (minted, on
/// the first listing's page, for its cache's index, which `latexminted
/// clean` writes again at the end of every run: one name in it for another
/// of the same length). Such a read is two entries, the lookup and the
/// open, before its close; a read of another kind (an image) has no close,
/// and is taken as having consumed the file.
fn closed_before(
    files: &[std::sync::Arc<system::FileRead>],
    path: &str,
    at: u64,
    len: Option<u64>,
) -> bool {
    let mut opened = 0;
    for f in files.iter().filter(|f| f.path == path) {
        let Some(n) = f.closed_at else {
            opened += 1;
            continue;
        };
        let same = n < at || (f.size.is_some() && f.size == len);
        if opened != 2 || !same {
            return false;
        }
        opened = 0;
    }
    opened == 0
}

/// Whether the run had consumed nothing changed at the checkpoint whose
/// record is `r` (`Session::restart_point`): every changed file it had read
/// is one it is still reading, at an offset at or before the change, or one
/// that took nothing changed (`closed_before`), and every lookup it made
/// still finds the same (`bad_lookup`: the first that does not).
fn consumed_nothing_changed(
    j: &ReadLog,
    first_read: &HashMap<&str, usize>,
    r: &ExtRecord,
    edits: &[Edit],
    changed: &[String],
    bad_lookup: Option<usize>,
) -> bool {
    if bad_lookup.is_some_and(|b| r.reads.1 > b) {
        return false;
    }
    for p in changed {
        let Some(&i) = first_read.get(p.as_str()) else {
            continue;
        };
        // A file the run wrote before this checkpoint (and reads after it,
        // or read before it) that another program has changed since: a run
        // from here reads the other program's version, where a run from
        // the start writes the file again first (review of #1551: `\input`
        // of a file the preamble writes, `filecontents[overwrite]` edited in
        // the editor). The run's own rewrites (beamer's `.vrb`) are not
        // another program's.
        let key = system::out_key(p);
        let wrote_before = j.outputs[..r.reads.2.min(j.outputs.len())]
            .iter()
            .any(|o| system::out_key(o) == key);
        if wrote_before && system::outside_change(p).is_some() {
            return false;
        }
        if i >= r.reads.0 {
            continue; // read after this checkpoint
        }
        let e = edits.iter().find(|e| e.path == *p);
        // (the file as it is now: the same as before the change up to it)
        let now = j
            .files
            .iter()
            .find(|f| f.path == *p && f.content.is_some())
            .and_then(|f| f.content.as_deref())
            .map(|v| v.as_slice());
        let open_before = r.files.iter().any(|f| match &f.stream {
            Stream::In { path, offset } => {
                path == p && e.is_some_and(|e| read_through(*offset, e, now) <= e.prefix)
            }
            _ => false,
        });
        // A file read before and no longer open, or open past the
        // change, was consumed, unless what was read of it is the same.
        let upto = r.reads.0.min(j.files.len());
        if !open_before {
            // (text for as much other text. An edit of nothing stands for a
            // key to come (`Session::attend`), as the last key does for the
            // next (`prepare_next`): that one changes the length.)
            let len = now
                .filter(|_| e.is_some_and(|e| e.old_mid == e.new_mid && e.new_mid > 0))
                .map(|v| v.len() as u64);
            if e.is_some_and(|e| closed_before(&j.files[..upto], p, e.prefix, len)) {
                continue;
            }
            return false;
        }
        // Open twice at once: unknown.
        if r.files
            .iter()
            .filter(|f| matches!(&f.stream, Stream::In { path, .. } if path == p))
            .count()
            != 1
        {
            return false;
        }
        // An earlier read, closed by now (a file `\input` twice, a
        // `\IfFileExists` test), must have stopped before the change. A read
        // closed at the change has seen it: one closed at the file's end read
        // the end itself, and text appended there would have been read on
        // (review of #1551: `\input` twice in the preamble, text appended);
        // one closed early at `n` (`\endinput`) is taken as having read byte
        // `n`, the conservative answer.
        if j.files[..upto]
            .iter()
            .any(|f| f.path == *p && f.closed_at.is_some_and(|n| e.is_none_or(|e| n >= e.prefix)))
        {
            return false;
        }
    }
    true
}

/// Pages around the cursor whose checkpoints are all kept, by default
/// (`Options::dense`; Balanced's).
pub const DEFAULT_DENSE: usize = 16;

/// Segment checkpoints at least this far apart by default (seconds of
/// engine time). Measured on the benchmark documents
/// (docs/evidence/p4-l5-2026-09-29): every `build_page` with a line read
/// since the last checkpoint is ~15 checkpoints a page on the "full"
/// documents and costs more than it saves; 0.5 ms keeps two to three a
/// page there (one on "plain" pages) for ~3% more instructions, and a
/// restart re-runs about one paragraph before the edit instead of the
/// page's start.
pub const DEFAULT_SEGMENT_S: f64 = 0.0005;

/// Preamble line checkpoints at least this far apart by default (seconds of
/// engine time): one after every line that loads a package (a millisecond
/// or more each), none between the cheap lines after them (`\title`,
/// `\author`, which a restart re-runs in microseconds).
pub const DEFAULT_PREAMBLE_LINE_S: f64 = 0.001;

/// DESIGN.md §5.5: at most this many passes per compile. Not counted
/// (`Session::more_passes`): a provisional first pass, a pass that only ships
/// an abandoned run's pages again, the pass that reads the files as the last
/// complete compile left them, the fills (`Session::s1_fill`), and the runs
/// of `Session::compare_owed`.
pub const MAX_PASSES: usize = 5;

/// `fatal_error_stop` (tex.web §76).
const FATAL_ERROR_STOP: i32 = crate::generated::consts::fatal_error_stop;

/// Of the page checkpoints `d` pages from the cursor, beyond `dense`, the
/// one in `far_every(d)` kept always (`Options::far`): 1 within `2 dense`,
/// then 2, 4, ... by the octave of `d / dense`, at most `far`, rounded down
/// to a power of two: each spacing then divides the wider ones, so that no
/// two kept pages are further apart than `far` where the spacing changes.
fn far_every(d: usize, dense: usize, far: usize) -> usize {
    if far <= 1 || d <= 2 * dense.max(1) {
        return 1;
    }
    1 << (d / dense.max(1)).ilog2().min(far.ilog2())
}

#[cfg(test)]
#[test]
fn far_every_is_log_spaced_and_capped() {
    // within twice the dense window every page; then by octave, capped
    let e = |d| far_every(d, 16, 4);
    assert_eq!(
        [e(0), e(16), e(32), e(33), e(63), e(64), e(127), e(1000)],
        [1, 1, 1, 2, 2, 4, 4, 4]
    );
    assert_eq!(far_every(1000, 16, 1), 1);
    assert_eq!(far_every(1000, 0, 8), 8);
    assert_eq!(far_every(100, 4, 8), 8);
    // no two kept pages further apart than `far`, whatever it is
    for far in 1..=9 {
        for cursor in [0, 5, 300] {
            let kept: Vec<usize> = (1..2000)
                .filter(|j: &usize| j.is_multiple_of(far_every(j.abs_diff(cursor), 16, far)))
                .collect();
            assert!(kept.windows(2).all(|w| w[1] - w[0] <= far), "far {far}");
        }
    }
}

/// Drop checkpoints until the undo logs fit `budget` (DESIGN.md §5.2:
/// dense near the cursor, log-spaced elsewhere, the spacing driven by the
/// budget). Within the budget every checkpoint within `dense` pages of the
/// cursor stays, and further out one page checkpoint in `far_every` (an edit
/// there restarts at most `far - 1` pages earlier) and the page before each
/// read point. While the logs do not fit, further out only every
/// `s * 2^k`-th page of those stays, at a distance in
/// `[dense * 2^k, dense * 2^(k+1))`, with the base spacing `s` = 1, 2, 4,
/// 8, ... doubled an octave at a time, the farthest first, until the logs
/// fit (docs/evidence/p4-memory-2026-09-30/ measures what each budget
/// costs); from `s` = 2 on, near the cursor too only page checkpoints stay.
/// Always kept: S₀, `keep_also`, the `.aux` points and `\document`'s
/// checkpoint before them, the last page's checkpoint and the newest one
/// after it, the preamble's line checkpoints (`Point::PreambleLine`: a
/// preamble edit restarts at one) and the read points. `pages` maps a page
/// checkpoint to its page, `ck_pages` any checkpoint to the pages before it.
///
/// `stop` is asked after each merge (`Globals::retain_checkpoints_until`):
/// where it says so, thinning stops there, every checkpoint not yet looked
/// at kept. Whether it went through.
#[allow(clippy::too_many_arguments)]
fn thin(
    g: &mut Globals,
    budget: usize,
    dense: usize,
    far: usize,
    cursor: usize,
    s0: Option<CheckpointId>,
    keep_also: &[CheckpointId],
    pages: &HashMap<CheckpointId, usize>,
    ck_pages: &HashMap<CheckpointId, usize>,
    stop: &mut dyn FnMut() -> bool,
) -> bool {
    let (aux_done, aux_point) = (g.layer().aux_done, g.layer().aux_point);
    // (`\document`'s checkpoint before its `.aux` lookup, where
    // `Session::arm_window` restarts: the `.aux` point of a first compile
    // that found no `.aux`, which a later pass's `.aux` point replaces)
    let arm_ck = g.layer().arm_ck;
    // the last page's checkpoint: where `\end{document}` re-runs from
    let last_page = pages.iter().max_by_key(|(_, &j)| j).map(|(&c, _)| c);
    // ... and the newest checkpoint after it, inside `\end{document}`,
    // where it may go on from (`end_kept`)
    let end_ck = g.checkpoints().last().copied().filter(|id| {
        !pages.contains_key(id)
            && last_page.is_some_and(|lp| {
                ck_pages.get(id).copied().unwrap_or(0) >= pages.get(&lp).copied().unwrap_or(0)
            })
    });
    // The checkpoints between the preamble's lines (`Point::PreambleLine`):
    // a preamble edit restarts at one (`Session::preamble_restart`) wherever
    // the cursor is, and they have no pages before them, so the distance
    // rules below would drop them. They are few: one after each line that
    // loads a file (`Layer::preamble_file_closed`) or takes a millisecond.
    // So are the body's read points (`Point::FileRead`, one after each
    // `\input` LaTeX takes the size of): READ-REVALIDATE compares there
    // with a run restarted before the read, at an edit anywhere in the file.
    let preamble: std::collections::HashSet<CheckpointId> = g
        .layer()
        .taken
        .iter()
        .filter(|(_, why)| matches!(why, Point::PreambleLine | Point::FileRead))
        .map(|(id, _)| *id)
        .collect();
    // ... and the last page's before each read point, where that run starts:
    // from the page before it, which one page in `far` leaves for the other
    // parity, every key in the file typesets a whole page more. At most one
    // a page, so never more than every page's; where the logs do not fit the
    // budget the steps below thin these like any other page's.
    let reads: std::collections::HashSet<CheckpointId> = g
        .layer()
        .taken
        .iter()
        .filter(|(_, why)| *why == Point::FileRead)
        .map(|(id, _)| *id)
        .collect();
    let mut before_reads = std::collections::HashSet::new();
    let mut page = None;
    for id in g.checkpoints() {
        if pages.contains_key(&id) {
            page = Some(id);
        } else if reads.contains(&id) {
            before_reads.extend(page);
        }
    }
    // Within the budget too, only page checkpoints stay more than `dense`
    // pages from the cursor (the first step below, taken always). A segment
    // checkpoint there saves only the first edit at that place part of a
    // page of typesetting, and its log holds again the words the page's
    // other segments wrote: merged into the page's, the logs take 0.45–0.5
    // of the bytes (docs/evidence/mem-footprint-2026-10-04/).
    // (merging #1551 into #1573: the preamble's line checkpoints are pinned
    // here as in the budget steps below, far from the cursor or not)
    let pinned = |id: CheckpointId| {
        Some(id) == s0
            || keep_also.contains(&id)
            || Some(id) == aux_done
            || Some(id) == aux_point
            || Some(id) == arm_ck
            || Some(id) == last_page
            || Some(id) == end_ck
            || preamble.contains(&id)
            || before_reads.contains(&id)
    };
    // Far from the cursor, one page checkpoint in `far_every`: a far edit
    // restarts at most `far - 1` pages earlier, and its run takes the pages
    // between again, near the cursor then. Merged, never dropped: every
    // state kept stays exact (`retain_checkpoints`).
    let near = |id: CheckpointId| {
        pages.get(&id).is_some_and(|&j| {
            let d = j.abs_diff(cursor);
            d <= dense || j.is_multiple_of(far_every(d, dense, far))
        }) || ck_pages
            .get(&id)
            .is_some_and(|&p| p.abs_diff(cursor) <= dense)
    };
    if g.checkpoints().iter().any(|&id| !pinned(id) && !near(id))
        && !g.retain_checkpoints_until(&|id| pinned(id) || near(id), stop)
    {
        return false;
    }
    if g.arena.log_bytes() <= budget {
        return true;
    }
    // The octave of a page's distance from the cursor beyond `dense`.
    let octave = |d: usize| (usize::BITS - 1 - (d / dense.max(1)).leading_zeros()) as usize;
    let far = pages
        .values()
        .map(|&j| j.abs_diff(cursor))
        .filter(|&d| d > dense)
        .map(octave)
        .max()
        .unwrap_or(0);
    // The steps, each keeping a subset of what the one before kept, so that
    // they thin by as little as the budget needs (spacings that did not
    // divide each other, 2 then 3 then 4, compounded: 2, 6, 12):
    // `(s, kmin)` keeps every page checkpoint within `dense` of the cursor,
    // every `s << k`-th in octave `k >= kmin` and every `(s / 2) << k`-th
    // below `kmin`; `s` = 0 keeps every page checkpoint (and the segment
    // checkpoints near the cursor, which the steps with `s` = 1 keep too).
    let mut steps: Vec<(usize, usize)> = vec![(0, 0)];
    let mut s = 1usize;
    while s <= 1 << 20 {
        steps.extend((0..=far).rev().map(|kmin| (s, kmin)));
        s <<= 1;
    }
    for (s, kmin) in steps {
        let keep = |id: CheckpointId| -> bool {
            if Some(id) == s0
                || keep_also.contains(&id)
                || Some(id) == aux_done
                || Some(id) == aux_point
                || Some(id) == arm_ck
                || Some(id) == last_page
                || Some(id) == end_ck
                || preamble.contains(&id)
            {
                return true;
            }
            match pages.get(&id) {
                Some(&j) => {
                    let d = j.abs_diff(cursor);
                    if s == 0 || d <= dense {
                        return true;
                    }
                    let k = octave(d).min(40);
                    let every = if k >= kmin {
                        s << k
                    } else if s == 1 {
                        1
                    } else {
                        (s / 2) << k
                    };
                    j % every.max(1) == 0
                }
                None => ck_pages
                    .get(&id)
                    .is_some_and(|&p| s <= 1 && p.abs_diff(cursor) <= dense),
            }
        };
        if !g.retain_checkpoints_until(&keep, stop) {
            return false;
        }
        if g.arena.log_bytes() <= budget / 20 * 19 {
            break;
        }
    }
    true
}

/// The old run a pass that cannot converge holds (`Session::hold_old`,
/// right after its restore): kept whole if its future holds at most
/// `bound` bytes. Else only some of its checkpoints stay: those within
/// `HOLD_PAGES` pages of one of `near` (page counts: the viewport, the last
/// edit), `pinned` and the `.aux` points, and every `s`-th page's, `s` the
/// smallest power of two (at least `whole / bound`) for which the branch
/// fits (`Globals::retain_pending`, which merges the others' logs: a kept
/// checkpoint holds the chunks the old run changed since the one before it,
/// once each, far fewer bytes than the pages' logs). If even the nearest
/// alone hold more than `bound`, nothing is kept (a settle then, as without
/// the hold).
#[allow(clippy::too_many_arguments)]
fn hold_bounded(
    g: &mut Globals,
    bound: usize,
    pages: &[Page],
    ck_pages: &HashMap<CheckpointId, usize>,
    near: &[Option<usize>],
    pinned: &[CheckpointId],
    debug: bool,
) {
    let t0 = Instant::now();
    let whole = g.pending_bytes();
    let n = g.pending_ids().len();
    let mut thinned = None;
    if whole > bound {
        let (aux_done, aux_point) = (g.layer().aux_done, g.layer().aux_point);
        let page_of: HashMap<CheckpointId, usize> = pages
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.ckpt.map(|c| (c, i + 1)))
            .collect();
        let close = |k: usize| near.iter().flatten().any(|&v| k.abs_diff(v) <= HOLD_PAGES);
        let mut every = (whole / bound.max(1)).max(1).next_power_of_two().max(2);
        loop {
            // (each step keeps a subset of what the one before kept)
            g.retain_pending(&|id| {
                pinned.contains(&id)
                    || Some(id) == aux_done
                    || Some(id) == aux_point
                    || page_of
                        .get(&id)
                        .is_some_and(|&j| j.is_multiple_of(every) || close(j))
                    || ck_pages.get(&id).is_some_and(|&k| close(k))
            });
            let b = g.pending_bytes();
            thinned = Some((every, b, g.pending_ids().len()));
            if b <= bound || every > pages.len() {
                break;
            }
            every *= 2;
        }
        if thinned.is_some_and(|(_, b, _)| b > bound) {
            g.abandon_pending();
        }
    }
    if debug {
        eprintln!(
            "[incr] hold the old run: {n} checkpoints, {:.1} MB (bound {:.1} MB){}, {:.2} ms",
            whole as f64 / 1048576.0,
            bound as f64 / 1048576.0,
            match thinned {
                None => ", kept whole".to_string(),
                Some((every, b, k)) => format!(
                    "; near {near:?} and every {every} pages: {k} checkpoints, {:.1} MB, {}",
                    b as f64 / 1048576.0,
                    if b > bound { "dropped" } else { "kept" }
                ),
            },
            t0.elapsed().as_secs_f64() * 1e3
        );
    }
}

fn pdf_len(r: &ExtRecord) -> u64 {
    r.files
        .iter()
        .find_map(|f| match &f.stream {
            Stream::Out { path, len, .. } if path.ends_with(".pdf") => Some(*len),
            _ => None,
        })
        .unwrap_or(0)
}

/// The last `obj_tab` row that may hold an object: `sys_obj_ptr`, not
/// `obj_ptr`. pdfTeX takes an object stream's number from `sys_obj_ptr` and
/// moves `obj_ptr` back behind it (`pdf_os_prepare_obj`) until the next
/// object is made; a stream whose members were all numbered before it began
/// is written with its row past `obj_ptr`, and a checkpoint may be taken
/// there (LaTeX's tagging at the end of a paper). The position corrections
/// walked the rows up to `obj_ptr` and left that stream's offset as the old
/// run wrote it: its xref entry was off by the edit's delta (lane fuzz-4).
fn obj_rows(g: &Globals) -> usize {
    (g.sys_obj_ptr.max(g.obj_ptr).max(0) as usize).min(g.obj_tab.len().saturating_sub(1))
}

/// The `obj_offset` words (byte offset in the space, value) of every object
/// the live run wrote at or after `from` in the PDF file: where the run
/// that converges put them (`Reloc::overrides`).
fn new_positions(g: &Globals, from: u64) -> Vec<(usize, u64)> {
    let Some(r) = g.arena.regions.iter().find(|r| r.name == "obj_tab") else {
        return vec![];
    };
    let size = std::mem::size_of::<crate::generated::types::obj_entry>();
    let at = std::mem::offset_of!(crate::generated::types::obj_entry, int2);
    let n = obj_rows(g);
    (1..=n)
        .filter(|&k| g.obj_tab.raw()[k].int3 == -1 && g.obj_tab.raw()[k].int2 >= from as i64)
        .map(|k| (r.off + k * size + at, g.obj_tab.raw()[k].int2 as u64))
        .collect()
}

/// RECONVERGE (`Session::reconverge_from`): what a run that goes on live
/// after a barrier takes from the run that converged before it, for its
/// own convergence tests with the same old run's later checkpoints. The
/// old run's end is the same (its counts there), and so are the edits' line
/// shifts: the jump left the old run's checkpoints after the barrier as the
/// old run had them (but for the remapped input positions and the PDF
/// positions, `redo_to_remapped_with` and the jump's `Step`).
struct Carry {
    shifts: Vec<crate::lineshift::Shift>,
    last_byte_reads_end: Option<u64>,
    matrix_uses_end: Option<u64>,
    unset_reads_end: Option<u64>,
    effects_end: usize,
    effects: std::sync::Arc<Vec<system::ExternalEffect>>,
    stopped_changed: Vec<String>,
    /// `Obs::recon_dirty`.
    dirty: Vec<String>,
}

/// RECONVERGE: at most this many runs after barriers, one inside the other,
/// in one pass (each converged again and met another barrier).
const RECON_MAX: usize = 64;

/// RECONVERGE is on (`FLASHTEX_RECONVERGE=0`: not).
fn reconverge_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FLASHTEX_RECONVERGE").as_deref() != Ok("0"))
}

/// One convergence's PDF file position corrections for a checkpoint an old
/// run took after the point where a new run converged with it (DESIGN.md
/// §5.3: file positions are relocatable). In the spliced file the old run's
/// bytes from `threshold` (its length at the convergence point) on lie
/// `delta` further; the objects the new run wrote before converging lie
/// where it wrote them (`overrides`: their `obj_offset` words, from the
/// convergence test). And the edits' line shifts: the old run's line
/// numbers of the edited files in the checkpoint's state (DESIGN.md §5.3
/// rule (c)).
#[derive(Clone, Debug)]
struct Step {
    threshold: i64,
    delta: i64,
    overrides: Vec<(usize, u64)>,
    lines: Vec<crate::lineshift::Shift>,
}

impl Step {
    /// The correction alone, as each was applied before they were composed
    /// (`FLASHTEX_VERIFY_RELOC` compares the composition with these).
    fn apply_positions(&self, g: &mut Globals) {
        let (t, d) = (self.threshold, self.delta);
        let mv = |x: i64| if x >= t { x + d } else { x };
        if d != 0 {
            g.pdf_gone = mv(g.pdf_gone);
            if g.pdf_save_offset > 0 {
                g.pdf_save_offset = mv(g.pdf_save_offset);
            }
            if g.pdf_stream_length_offset > 0 {
                g.pdf_stream_length_offset = mv(g.pdf_stream_length_offset);
            }
            let n = obj_rows(g);
            for k in 1..=n {
                let e = g.obj_tab.raw()[k];
                if e.int3 == -1 && e.int2 >= t {
                    g.obj_tab.raw_mut()[k].int2 = e.int2 + d;
                }
            }
        }
        for &(off, v) in &self.overrides {
            g.arena.write_through(off, &v.to_le_bytes());
        }
    }
}

/// The corrections a checkpoint owes for every convergence it outlived
/// (`Step`), composed into one: a checkpoint that outlived n converged
/// compiles used to carry n of them, each a pass over every PDF object at
/// its restore and a copy in memory, so a long session's restores and
/// memory grew with every converged keystroke (lane P4-PAGE-COST).
///
/// - A file position `x` the steps shift becomes `x + delta` of the piece
///   holding `x` (`pieces`, by where each starts): a step splits a piece
///   only where its threshold falls in it. Repeated convergences at one
///   place add about a piece each; a step that would take the pieces past
///   [`RELOC_PIECES`] (deltas of both signs scattered over the file) is kept
///   whole instead (`rest`), and it and every later step are applied one
///   by one after the composed ones.
/// - An override writes its word whatever the entry; the later steps shift
///   it where they shift its entry (one not in an object stream: `int3`,
///   which no step changes). Each override keeps both values, the one it
///   wrote and the one the later steps make of it, and the last override
///   of a word wins.
/// - The line shifts are kept in order (`lines`).
/// - `rebuild_seen` runs once after the corrections: it sets `rs_seen` from
///   the read-set and the live names alone, which no correction touches.
#[derive(Clone, Debug, Default)]
struct Reloc {
    /// (first position of the piece, its delta), the first from `i64::MIN`;
    /// empty: no position moves.
    pieces: Vec<(i64, i64)>,
    /// (word's offset in the space, value written, value where its entry
    /// is shifted).
    overrides: Vec<(usize, u64, u64)>,
    /// (shared with the observer's `old_lines`, which took a copy of every
    /// old page's at each restore: 0.2 ms of a split's keystroke on a
    /// 1,000-page document, NixOS PC; lane T7-HEADROOM)
    lines: std::sync::Arc<Vec<crate::lineshift::Shift>>,
    /// Steps after the composed ones, applied one by one (see above).
    rest: Vec<Step>,
    /// Steps composed or kept.
    count: usize,
    /// The steps themselves, kept only under `FLASHTEX_VERIFY_RELOC`.
    steps: Vec<Step>,
}

/// After a restore of a checkpoint with corrections, `rs_seen` is rebuilt
/// from the read-set (`readset::rebuild_seen`: a name key per event, 0.3-1.1
/// ms at 10,000 events on a 1,000-page hyperref document, at every such
/// restore; lane P4-PAGE-COST). What it writes depends only on the
/// checkpoint's state, which every restore of it gives back the same (the
/// corrections touch no name), and on the read-set's events up to it: for
/// the same checkpoint, the same corrections and the same events, the bytes
/// it changed are written again (and the same segments: it takes the last
/// one's, `readset::ReadSet`). A few checkpoints are kept (typing restores
/// one again and again). The events are kept and compared whole (a hash
/// of them could collide: an FNV-1a hash cancels two changes in the same
/// top bit). `FLASHTEX_VERIFY_RELOC` rebuilds every time and compares.
#[derive(Default)]
struct SeenMemo {
    kept: Vec<SeenKept>,
}

/// One rebuild: its key and the bytes it changed.
struct SeenKept {
    id: CheckpointId,
    /// Corrections composed (`Reloc::count`).
    count: usize,
    /// Where the read-set's last segment begins.
    seg: usize,
    events: Vec<crate::readset::Event>,
    diff: Vec<(u32, u8)>,
}

impl SeenKept {
    fn matches(
        &self,
        id: CheckpointId,
        count: usize,
        seg: usize,
        events: &[crate::readset::Event],
    ) -> bool {
        self.id == id && self.count == count && self.seg == seg && self.events == events
    }
}

impl SeenMemo {
    const KEEP: usize = 8;

    fn rebuild(&mut self, g: &mut Globals, id: CheckpointId, count: usize) {
        let seg = g.layer().rs.seg();
        let hit = {
            let ev = crate::readset::events(g);
            self.kept.iter().position(|e| e.matches(id, count, seg, ev))
        };
        if let Some(i) = hit {
            if verify_reloc() {
                let fresh = crate::readset::rebuild_seen_diff(g);
                if fresh != self.kept[i].diff {
                    eprintln!(
                        "FLASHTEX_VERIFY_RELOC: rs_seen's rebuild at checkpoint {id} differs from the one kept ({} vs {} bytes)",
                        fresh.len(),
                        self.kept[i].diff.len()
                    );
                    std::process::abort();
                }
                return;
            }
            crate::readset::apply_seen_diff(g, &self.kept[i].diff);
            return;
        }
        let diff = crate::readset::rebuild_seen_diff(g);
        let events = crate::readset::events(g).to_vec();
        self.kept.retain(|e| e.id != id);
        if self.kept.len() >= Self::KEEP {
            self.kept.remove(0);
        }
        self.kept.push(SeenKept {
            id,
            count,
            seg,
            events,
            diff,
        });
    }
}

/// The most pieces a [`Reloc`] composes into.
const RELOC_PIECES: usize = 256;

fn verify_reloc() -> bool {
    static V: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::env::var_os("FLASHTEX_VERIFY_RELOC").is_some())
}

impl Reloc {
    /// The heap bytes this holds (`mem_stats`), steps kept apart included.
    fn heap_bytes(&self) -> usize {
        let step = |s: &Step| {
            std::mem::size_of::<Step>()
                + s.overrides.capacity() * std::mem::size_of::<(usize, u64)>()
                + s.lines.capacity() * std::mem::size_of::<crate::lineshift::Shift>()
        };
        self.pieces.capacity() * std::mem::size_of::<(i64, i64)>()
            + self.overrides.capacity() * std::mem::size_of::<(usize, u64, u64)>()
            + self.lines.capacity() * std::mem::size_of::<crate::lineshift::Shift>()
            + self.rest.iter().map(step).sum::<usize>()
            + self.steps.iter().map(step).sum::<usize>()
    }

    /// Compose step `s` after the ones this holds.
    fn push(&mut self, s: &Step) {
        if !s.lines.is_empty() {
            std::sync::Arc::make_mut(&mut self.lines).extend(s.lines.iter().cloned());
        }
        self.count += 1;
        if verify_reloc() {
            self.steps.push(s.clone());
        }
        let (t, d) = (s.threshold, s.delta);
        if !self.rest.is_empty() {
            self.rest.push(s.clone());
            return;
        }
        if d != 0 {
            if self.pieces.is_empty() {
                self.pieces.push((i64::MIN, 0));
            }
            let mut out: Vec<(i64, i64)> = Vec::with_capacity(self.pieces.len() + 1);
            let mut add = |a: i64, e: i64| {
                if out.last().is_none_or(|&(_, le)| le != e) {
                    out.push((a, e));
                }
            };
            for (i, &(a, e)) in self.pieces.iter().enumerate() {
                let b = self.pieces.get(i + 1).map(|p| p.0);
                // the piece's positions the step moves: x + e >= t
                let c = t.saturating_sub(e);
                if c <= a {
                    add(a, e + d);
                } else if b.is_some_and(|b| c >= b) {
                    add(a, e);
                } else {
                    add(a, e);
                    add(c, e + d);
                }
            }
            if out.len() > RELOC_PIECES {
                self.rest.push(s.clone());
                return;
            }
            self.pieces = out;
            for o in self.overrides.iter_mut() {
                if o.2 as i64 >= t {
                    o.2 = (o.2 as i64 + d) as u64;
                }
            }
        }
        for &(off, v) in &s.overrides {
            self.overrides.retain(|o| o.0 != off);
            self.overrides.push((off, v, v));
        }
    }

    /// Where the steps put file position `x` (tests: with the kept steps).
    #[cfg(test)]
    fn position(&self, x: i64) -> i64 {
        self.rest.iter().fold(self.moved(x), |x, s| {
            if s.delta != 0 && x >= s.threshold {
                x + s.delta
            } else {
                x
            }
        })
    }

    /// Where the composed steps put file position `x`.
    fn moved(&self, x: i64) -> i64 {
        let i = self.pieces.partition_point(|&(a, _)| a <= x);
        match i.checked_sub(1) {
            Some(i) => x + self.pieces[i].1,
            None => x,
        }
    }

    /// Apply the corrections to the state just restored.
    fn apply(&self, g: &mut Globals) {
        let before = verify_reloc().then(|| reloc_words(g));
        self.apply_positions(g);
        for s in &self.rest {
            s.apply_positions(g);
        }
        for s in self.lines.iter() {
            s.relocate(g);
        }
        if let Some(before) = before {
            self.verify(g, before);
        }
    }

    fn apply_positions(&self, g: &mut Globals) {
        if !self.pieces.is_empty() {
            g.pdf_gone = self.moved(g.pdf_gone);
            if g.pdf_save_offset > 0 {
                g.pdf_save_offset = self.moved(g.pdf_save_offset);
            }
            if g.pdf_stream_length_offset > 0 {
                g.pdf_stream_length_offset = self.moved(g.pdf_stream_length_offset);
            }
            let n = obj_rows(g);
            for k in 1..=n {
                let e = g.obj_tab.raw()[k];
                if e.int3 == -1 {
                    let y = self.moved(e.int2);
                    if y != e.int2 {
                        g.obj_tab.raw_mut()[k].int2 = y;
                    }
                }
            }
        }
        if self.overrides.is_empty() {
            return;
        }
        let tab = g
            .arena
            .regions
            .iter()
            .find(|r| r.name == "obj_tab")
            .map(|r| r.off);
        let size = std::mem::size_of::<crate::generated::types::obj_entry>();
        let at = std::mem::offset_of!(crate::generated::types::obj_entry, int2);
        let n = obj_rows(g);
        for &(off, raw, shifted) in &self.overrides {
            // its entry, if it is an entry's obj_offset word the steps
            // shift
            let k = tab
                .and_then(|r| off.checked_sub(r + at))
                .filter(|x| x % size == 0)
                .map(|x| x / size);
            let shifts = k.is_some_and(|k| (1..=n).contains(&k) && g.obj_tab.raw()[k].int3 == -1);
            let v = if shifts { shifted } else { raw };
            g.arena.write_through(off, &v.to_le_bytes());
        }
    }

    /// `FLASHTEX_VERIFY_RELOC`: the composed corrections leave the words the
    /// steps one by one would have (from `before`, the state the restore
    /// left); a verify mode, loud, so that a sweep fails.
    fn verify(&self, g: &Globals, before: RelocWords) {
        let mut w = before;
        for s in &self.steps {
            w.step(s);
        }
        let now = reloc_words(g);
        let words = w
            .words
            .iter()
            .all(|&(off, v)| g.arena.read(off, 8) == v.to_le_bytes());
        if w.scalars != now.scalars
            || w.objs != now.objs
            || !words
            || self.steps.len() != self.count
        {
            eprintln!(
                "FLASHTEX_VERIFY_RELOC: {} composed corrections differ from the steps ({} kept)",
                self.count,
                self.steps.len()
            );
            std::process::abort();
        }
    }
}

/// The words the position corrections touch, outside the space's barrier:
/// the three file position scalars, every object's (offset, stream index),
/// and the override words (for `Reloc::verify`).
struct RelocWords {
    scalars: [i64; 3],
    objs: Vec<(i64, i32)>,
    words: Vec<(usize, u64)>,
    tab: Option<usize>,
}

fn reloc_words(g: &Globals) -> RelocWords {
    let n = obj_rows(g);
    RelocWords {
        scalars: [g.pdf_gone, g.pdf_save_offset, g.pdf_stream_length_offset],
        objs: (0..=n)
            .map(|k| (g.obj_tab.raw()[k].int2, g.obj_tab.raw()[k].int3))
            .collect(),
        words: vec![],
        tab: g
            .arena
            .regions
            .iter()
            .find(|r| r.name == "obj_tab")
            .map(|r| r.off),
    }
}

impl RelocWords {
    /// `Step::apply_positions` on these words.
    fn step(&mut self, s: &Step) {
        let (t, d) = (s.threshold, s.delta);
        let mv = |x: i64| if x >= t { x + d } else { x };
        if d != 0 {
            self.scalars[0] = mv(self.scalars[0]);
            for v in self.scalars[1..].iter_mut() {
                if *v > 0 {
                    *v = mv(*v);
                }
            }
            for o in self.objs.iter_mut().skip(1) {
                if o.1 == -1 && o.0 >= t {
                    o.0 += d;
                }
            }
        }
        let size = std::mem::size_of::<crate::generated::types::obj_entry>();
        let at = std::mem::offset_of!(crate::generated::types::obj_entry, int2);
        for &(off, v) in &s.overrides {
            let k = self
                .tab
                .and_then(|r| off.checked_sub(r + at))
                .filter(|x| x % size == 0)
                .map(|x| x / size)
                .filter(|&k| k >= 1 && k < self.objs.len());
            match k {
                Some(k) => self.objs[k].0 = v as i64,
                None => self.words.push((off, v)),
            }
        }
    }
}

// Silence unused warnings for items only the host binary uses.
#[allow(dead_code)]
fn _unused(_: &FileRead, _: &Key) {}

#[cfg(test)]
mod tests {
    /// The rs_seen memo's key tells apart read-sets that differ only in the
    /// top bit of two names' keys, which an FNV-1a hash of them (the key
    /// this replaced) does not.
    #[test]
    fn seen_memo_tells_apart_events_that_differ_only_in_bit_63() {
        use crate::readset::Event;
        let a = vec![
            Event {
                name: 0x1234_5678_9abc_def0,
                p: 7,
            },
            Event {
                name: 0x0fed_cba9_8765_4321,
                p: 9,
            },
            Event { name: 42, p: 0 },
        ];
        let mut b = a.clone();
        b[0].name ^= 1 << 63;
        b[1].name ^= 1 << 63;
        let fnv = |ev: &[Event]| {
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for e in ev {
                for x in [e.name, e.p as u32 as u64] {
                    h ^= x;
                    h = h.wrapping_mul(0x0100_0000_01b3);
                }
            }
            (ev.len(), h)
        };
        assert_eq!(fnv(&a), fnv(&b), "the old key collides here");
        let kept = super::SeenKept {
            id: 3,
            count: 2,
            seg: 0,
            events: a.clone(),
            diff: vec![(7, 1)],
        };
        assert!(kept.matches(3, 2, 0, &a));
        assert!(!kept.matches(3, 2, 0, &b));
        assert!(!kept.matches(3, 1, 0, &a));
        assert!(!kept.matches(4, 2, 0, &a));
        assert!(!kept.matches(3, 2, 1, &a));
    }

    use super::diff_edit;

    /// A checkpoint's composed position corrections (`Reloc`) leave the
    /// state that applying its steps one after another leaves: every
    /// `obj_offset`, the three scalars, the override words, on random steps
    /// with overrides of written, unwritten and object-stream objects. End
    /// to end through `Reloc::apply` on a real `Globals`, beside
    /// `composed_relocations_equal_the_steps`' arithmetic (lane
    /// MEMORY-SAFETY, #1505; on P4-PAGE-COST's composition since).
    #[test]
    fn reloc_composes_exactly() {
        use super::{Reloc, Step};
        use crate::Globals;
        let mut seed = 99u64;
        let mut rnd = |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n.max(1)
        };
        let mut a = Globals::new();
        let mut b = Globals::new();
        let n = 60usize;
        a.obj_tab.alloc_len(n + 10);
        b.obj_tab.alloc_len(n + 10);
        let base = a
            .arena
            .regions
            .iter()
            .find(|r| r.name == "obj_tab")
            .unwrap()
            .off;
        let size = std::mem::size_of::<crate::generated::types::obj_entry>();
        let at = std::mem::offset_of!(crate::generated::types::obj_entry, int2);
        for round in 0..40 {
            // a checkpoint's state: objects at increasing file positions,
            // some in object streams, some not yet written
            for g in [&mut a, &mut b] {
                g.obj_ptr = n as i32;
            }
            let mut pos = 15i64;
            for k in 0..n + 10 {
                pos += 1 + (rnd(400) as i64);
                let int3 = if rnd(6) == 0 { rnd(3) as i32 } else { -1 };
                for g in [&mut a, &mut b] {
                    g.obj_tab.raw_mut()[k].int2 = pos;
                    g.obj_tab.raw_mut()[k].int3 = int3;
                }
            }
            let (gone, save, slen) = (
                pos + 100,
                [0, -1, pos / 2][round % 3],
                [0, pos / 3][round % 2],
            );
            for g in [&mut a, &mut b] {
                g.pdf_gone = gone;
                g.pdf_save_offset = save;
                g.pdf_stream_length_offset = slen;
            }
            let steps: Vec<Step> = (0..1 + rnd(30))
                .map(|_| Step {
                    threshold: rnd(pos as u64 + 200) as i64 - [0, 50][rnd(8).min(1) as usize],
                    delta: rnd(4001) as i64 - 2000,
                    overrides: (0..rnd(6))
                        .map(|_| {
                            let k = 1 + rnd(n as u64 + 8) as usize;
                            (base + k * size + at, rnd(pos as u64 * 2) + 1)
                        })
                        .collect(),
                    lines: vec![],
                })
                .collect();
            let mut r = Reloc::default();
            for s in &steps {
                s.apply_positions(&mut a);
                r.push(s);
            }
            r.apply(&mut b);
            assert_eq!(a.pdf_gone, b.pdf_gone, "round {round}: pdf_gone");
            assert_eq!(a.pdf_save_offset, b.pdf_save_offset, "round {round}: save");
            assert_eq!(
                a.pdf_stream_length_offset, b.pdf_stream_length_offset,
                "round {round}: stream length"
            );
            for k in 0..n + 10 {
                assert_eq!(
                    a.obj_tab[k].int2, b.obj_tab[k].int2,
                    "round {round}: object {k}"
                );
            }
        }
    }

    /// An object stream written with its row past `obj_ptr` (its number
    /// from `sys_obj_ptr`, every member numbered before it: `obj_rows`) is
    /// moved by the corrections and its offset is one the convergence keeps
    /// (lane fuzz-4).
    #[test]
    fn an_object_stream_row_past_obj_ptr_is_corrected() {
        use super::{new_positions, Reloc, Step};
        let mut g = crate::Globals::new();
        g.obj_tab.alloc_len(20);
        let (stream, at) = (11usize, 5_000i64);
        for k in 1..stream {
            g.obj_tab.raw_mut()[k].int2 = 7;
            g.obj_tab.raw_mut()[k].int3 = k as i32;
        }
        g.obj_tab.raw_mut()[stream].int2 = at;
        g.obj_tab.raw_mut()[stream].int3 = -1;
        g.obj_ptr = stream as i32 - 1;
        g.sys_obj_ptr = stream as i32;
        assert_eq!(new_positions(&g, 4_000).len(), 1);
        let mut r = Reloc::default();
        r.push(&Step {
            threshold: 4_000,
            delta: 3,
            overrides: vec![],
            lines: vec![],
        });
        r.apply(&mut g);
        assert_eq!(g.obj_tab.raw()[stream].int2, at + 3);
    }

    /// Edits that come back to the same places keep a checkpoint's composed
    /// corrections the size of those places, however many there were
    /// (lane MEMORY-SAFETY, #1505).
    #[test]
    fn reloc_stays_bounded() {
        use super::{Reloc, Step};
        let mut r = Reloc::default();
        let mut len = [10_000i64, 20_000, 30_000];
        for i in 0..10_000 {
            // typing at one of three pages: a letter in, a letter out
            let p = i % 3;
            let d = if (i / 3) % 2 == 0 { 7 } else { -7 };
            let step = Step {
                threshold: len[p],
                delta: d,
                overrides: vec![(64 * (p + 1), len[p] as u64 - 500)],
                lines: vec![],
            };
            for l in len.iter_mut().skip(p) {
                *l += d;
            }
            r.push(&step);
        }
        assert!(r.pieces.len() <= 4, "{:?}", r.pieces);
        assert!(r.rest.is_empty(), "{} steps kept apart", r.rest.len());
        assert_eq!(r.overrides.len(), 3);
        assert!(r.heap_bytes() < 4096, "{} bytes", r.heap_bytes());
    }

    /// `Reloc`'s composition against the steps applied one by one: every
    /// position, and every override word's two values (written, and shifted
    /// where its entry is), over random thresholds, deltas of both signs and
    /// overrides of the same words again.
    #[test]
    fn composed_relocations_equal_the_steps() {
        let mut seed = 0x51ed_270b_7a1c_9e33u64;
        let mut rnd = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        // (rounds of a few steps, and a few of hundreds, past the pieces'
        // cap; and repeated convergences at one place: positions shifted by
        // the steps before)
        for round in 0..3000 {
            let mut r = super::Reloc::default();
            let mut steps: Vec<super::Step> = vec![];
            let n = if round % 500 == 0 { 600 } else { rnd(14) };
            let same = round % 3 == 0;
            for _ in 0..n {
                let overrides = (0..rnd(3))
                    .map(|_| (8 * rnd(5) as usize, rnd(1400)))
                    .collect();
                let threshold = match steps.last() {
                    Some(p) if same => p.threshold + p.delta,
                    _ => rnd(1200) as i64,
                };
                let s = super::Step {
                    threshold,
                    delta: rnd(301) as i64 - 150,
                    overrides,
                    lines: vec![],
                };
                r.push(&s);
                steps.push(s);
            }
            assert!(r.pieces.len() <= super::RELOC_PIECES);
            if same {
                assert!(r.rest.is_empty() && r.pieces.len() <= steps.len() + 1);
            }
            for x in -5..1600i64 {
                let seq = steps.iter().fold(x, |x, s| {
                    if s.delta != 0 && x >= s.threshold {
                        x + s.delta
                    } else {
                        x
                    }
                });
                assert_eq!(r.position(x), seq, "position {x}");
            }
            if !r.rest.is_empty() {
                continue;
            }
            for off in (0..5).map(|k| 8 * k) {
                let (mut raw, mut val) = (None, None::<i64>);
                for s in &steps {
                    if let Some(v) = val.as_mut() {
                        if s.delta != 0 && *v >= s.threshold {
                            *v += s.delta;
                        }
                    }
                    if let Some(&(_, v)) = s.overrides.iter().rev().find(|o| o.0 == off) {
                        raw = Some(v);
                        val = Some(v as i64);
                    }
                }
                let got = r.overrides.iter().find(|o| o.0 == off);
                assert_eq!(got.map(|o| o.1), raw, "word {off}");
                assert_eq!(got.map(|o| o.2 as i64), val, "word {off}");
            }
        }
    }

    /// `diff_edit` against the byte-at-a-time definition, on edits of every
    /// kind near block boundaries and at the ends.
    #[test]
    fn diff_edit_matches_the_definition() {
        let naive = |old: &[u8], new: &[u8]| {
            let p = old.iter().zip(new).take_while(|(a, b)| a == b).count();
            let max_s = old.len().min(new.len()) - p;
            let s = old
                .iter()
                .rev()
                .zip(new.iter().rev())
                .take(max_s)
                .take_while(|(a, b)| a == b)
                .count();
            (
                p as u64,
                (old.len() - p - s) as u64,
                (new.len() - p - s) as u64,
            )
        };
        let mut seed = 12345u64;
        let mut rnd = |n: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n.max(1)
        };
        for len in [0usize, 1, 5, 255, 256, 257, 511, 512, 513, 1000, 4096] {
            let base: Vec<u8> = (0..len).map(|i| b"ab\nxy"[i % 5]).collect();
            for _ in 0..200 {
                let at = rnd(len + 1);
                let del = rnd(len - at + 1).min(3);
                let ins: Vec<u8> = (0..rnd(4)).map(|_| b"abx\n"[rnd(4)]).collect();
                let mut new = base.clone();
                new.splice(at..at + del, ins.iter().copied());
                let e = diff_edit("f", &base, &new);
                assert_eq!(
                    (e.prefix, e.old_mid, e.new_mid),
                    naive(&base, &new),
                    "len {len} at {at} del {del} ins {ins:?}"
                );
                let h = super::diff_edit_at("f", &base, &new, at, del, ins.len());
                assert_eq!(
                    (h.prefix, h.old_mid, h.new_mid),
                    (e.prefix, e.old_mid, e.new_mid),
                    "len {len} at {at} del {del} ins {ins:?}"
                );
            }
        }
    }

    /// `read_through` (review of #1551): a reader at the old end of a file
    /// whose last byte was not `\n`, or just after an `\r`, has seen one
    /// byte more (text appended there extends its line); elsewhere, the
    /// bytes before its offset.
    #[test]
    fn read_through_counts_the_byte_a_line_end_peeked_at() {
        use super::{read_through, Edit};
        let e = |prefix, old_mid, new_mid| Edit {
            path: "t.tex".into(),
            prefix,
            old_mid,
            new_mid,
        };
        // "ab\ncd" with "EF" appended: a reader at the old end
        let now = b"ab\ncdEF";
        assert_eq!(read_through(5, &e(5, 0, 2), Some(now)), 6);
        assert_eq!(read_through(5, &e(5, 0, 2), None), 6);
        // after a "\n" before the end: what is before it
        assert_eq!(read_through(3, &e(5, 0, 2), Some(now)), 3);
        // "ab\ncd\n" with "EF" appended: the last line had ended
        assert_eq!(read_through(6, &e(6, 0, 2), Some(b"ab\ncd\nEF")), 6);
        // just after an "\r": the byte after it was peeked at
        assert_eq!(read_through(3, &e(4, 1, 1), Some(b"ab\rcX")), 4);
        // past the change: as it is
        assert_eq!(read_through(9, &e(4, 1, 1), Some(b"ab\rcX")), 9);
    }

    /// A journal cut back at a keystroke shares its entries with the one it
    /// was cut from, and knows what it read: a file it still holds is listed
    /// again when read again, and one past the cut is read afresh. So does a
    /// journal joined with the old run's rest.
    #[test]
    fn a_cut_journal_shares_its_entries_and_knows_its_files() {
        use crate::system::{note_file, record_reads_into, ReadLog};
        let dir = std::env::temp_dir().join(format!("flashtex-cut-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |n: &str, text: &str| {
            let p = dir.join(n).to_string_lossy().into_owned();
            std::fs::write(&p, text).unwrap();
            p
        };
        let (a, b) = (file("a.tex", "a"), file("b.tex", "b"));
        let run = |log: ReadLog, reads: &[&String]| {
            let was = record_reads_into(Some(log));
            reads.iter().for_each(|p| note_file(p));
            record_reads_into(was).unwrap()
        };
        let old = run(ReadLog::keeping_content(), &[&a, &b, &a]);
        assert_eq!(old.files.len(), 3);

        let cut = super::truncate_journal(&old, (1, 0, 0), 0, &[]);
        assert!(std::sync::Arc::ptr_eq(&cut.files[0], &old.files[0]));
        std::fs::write(&b, "another b").unwrap();
        let new = run(cut, &[&a, &b, &b]);
        let paths: Vec<&String> = new.files.iter().map(|f| &f.path).collect();
        assert_eq!(paths, [&a, &a, &b, &b]);
        assert_eq!(new.files[2].hash, crate::persist::hash128(b"another b"));

        let mut joined = super::truncate_journal(&new, (1, 0, 0), 0, &[]);
        joined.extend_from(&old, (1, 0, 0), old.end());
        let joined = run(joined, &[&b]);
        assert_eq!(joined.files.len(), 4);
        assert_eq!(joined.files[3].hash, old.files[1].hash);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
