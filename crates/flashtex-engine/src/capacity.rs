//! How much of TeX's buffer, string pool and string table a recorded call
//! uses (lane AUDIT-OVERFLOW, #2308): BOX-MEMO (`src/boxmemo.rs`) and D9
//! (`src/intrinsics.rs`) replay a call only where its normal path would not
//! stop with `! TeX capacity exceeded`.
//!
//! A replay does not run the call. Whatever the call put in the buffer above
//! the current line (`\csname`'s name, tex.web §374, and e-TeX's
//! `\ifcsname`), in the pool for a moment (`\the`, `\meaning`, `\string`
//! and the rest print into a new string, §464-§470; pdfTeX's
//! `tokens_to_string`, so `\pdfstrcmp`), or in the string table for a
//! moment (`make_string`, §43), it does not. The key holds no position in
//! any of them, so a call recorded with room to spare was replayed where its
//! normal path overflows: pdfTeX stops, and the replay went on.
//!
//! **What a recording measures.** Above each pointer (`first`, `pool_ptr`,
//! `str_ptr`) the call writes a run of places with no gap, from the pointer
//! up: §374's loop from `first`; `append_char` (§42) at `pool_ptr`, and
//! `id_lookup`'s move of the current string (§260) within what `str_room`
//! allowed; `make_string`'s `str_start[str_ptr]` as it raises `str_ptr`.
//! So the highest place it reaches is below the first place it did not
//! write. At its start a [`Probe`] puts a *marker*, a value TeX never stores
//! there ([`MARK`]: the buffer and the pool hold character codes,
//! `str_start` pool positions), at offsets 0, 1, 2, 4, 8, ... above each
//! pointer and at the array's last place: a few dozen writes. At the end,
//! the offset of the first marker still there bounds the places the call
//! used, within a factor of two. The places are dead memory: TeX reads none
//! of them before it writes them, and the convergence test does not compare
//! them (`incr::live_len`).
//!
//! **What an offer checks** ([`Need`]): each overflow test of the normal
//! path, with that bound put on top of the pointers as they are now.
//! - the buffer: §374 stops when the name reaches `buffer[buf_size-1]`, so
//!   a call that wrote `b` places above `first` overflows when
//!   `first+b >= buf_size`;
//! - the string table: `make_string` stops when `str_ptr=max_strings`, so
//!   a call that had `s` strings of its own at once overflows when
//!   `str_ptr+s > max_strings`. `end_name` (§517, a file name scanned)
//!   stops when `str_ptr+3 > max_strings`, whether it then makes three
//!   strings or one, so a call replays only where
//!   `str_ptr+s+STR_SLACK <= max_strings`;
//! - the pool: `str_room(n)` stops when `pool_ptr+n > pool_size`, and a
//!   print into a full pool drops the character (§58: `if
//!   pool_ptr<pool_size then append_char`; `tokens_to_string` stops at the
//!   top without a word). A call that wrote `p` places replays only where
//!   `pool_ptr+p+POOL_SLACK <= pool_size`: the slack covers a `str_room`
//!   that asks for more than is then written (`str_room(1)` before
//!   `make_string`).
//!
//! **Main memory** (#2309). The call's nodes and tokens come out of `mem`,
//! and a replay takes none of them, so a call could be replayed where its
//! normal path stops with `main memory size`. No entry keeps a bound on
//! the call's main memory: counting it would put work on every
//! allocation (`get_avail`, `get_node`), in every compile, replaying or
//! not. A whole run is checked instead, once, at its end ("Near the
//! limit" below): where the normal path would have stopped at a replayed
//! call, the room `hi_mem_min - lo_mem_max` there was less than the call
//! takes, and the room only shrinks, so the run ends with less than that.
//! A call that takes less than an eighth of main memory is therefore
//! caught there, as part of the residual below.
//!
//! **A `main memory size` after replays** depends on whether calls were
//! replayed: the normal path grows `lo_mem_max` for good and a replay does
//! not, so a run that replayed stops later than pdfTeX does. Such a run is
//! thrown away and made again without replays (#2309's second half, the
//! Commander's ruling), so a `main memory size` that reaches the log only
//! ever comes from the normal path:
//! - Nothing is added to the allocator: that overflow is seen at the run's
//!   end, by the check "Near the limit" describes
//!   ([`Globals::flashtex_cap_run_end`]). `get_avail` stops with it when
//!   `hi_mem_min <= lo_mem_max` (tex.web §120) and `get_node` when
//!   `lo_mem_max+2 >= hi_mem_min` (§125), so a run that stopped with it
//!   ends with at most [`FULL_ROOM`] words of room, far below an eighth.
//! - The command-line engine starts over at its end (`exit_process`): the
//!   same command line with `FLASHTEX_BOXMEMO=off FLASHTEX_INTRINSICS=off`
//!   ([`rerun_process`]). The files the first attempt wrote and a run
//!   reads (the `.aux`) are first put back as they were before it
//!   (`system::put_back_first`), so the second run reads what the first did.
//!   What the first attempt printed on the terminal, the overflow's message
//!   too, stays there.
//! - A resident engine (the hosts) lets the run end and tells its host
//!   ([`take_rerun`]), which runs the document again from the format with
//!   replays switched off ([`set_replays_off`]) until a compile ends
//!   without that overflow.
//!
//! **Near the limit** (#2309's third piece, the Commander's ruling of
//! 2026-11-15). A document pdfTeX stops on with `main memory size` can fit
//! here because replays left it the room: then nothing overflows and the
//! rule above never fires. So a run that replayed is also made again
//! without replays, the same way, when it ends using more than 7/8 of main
//! memory: when `hi_mem_min - lo_mem_max`, the room neither kind of node
//! has taken yet, is below `mem_max/8` ([`Globals::flashtex_cap_run_end`]).
//! That room only shrinks during a run (`get_avail` lowers `hi_mem_min`,
//! tex.web §120, `get_node` raises `lo_mem_max`, §125, and nothing else
//! writes them after `undump`), so its value at the end is the run's
//! peak. The rerun's own result is shipped whatever it is, and replays stay
//! off until a compile ends below 7/8 (a host), so a document that stays
//! near the limit is compiled once per edit, without replays.
//! A compile that converges ends in the old run's allocator, so the check
//! subtracts the debt its history carries ([`mem_debt`], BOX-MEMO.md §21):
//! a converged pass is checked as one that ran to its end. Such a pass is
//! compiled again from the format when it comes within an eighth with a
//! debt, replays or not (#2566): the old run's later pages, which it kept,
//! ran with more room than the edited document leaves them, and pdfTeX may
//! stop in them. That happens once per compile: a document whose passes
//! never settle can converge with a debt in the second compile too, and
//! its result is shipped.
//!
//! **Words pdfTeX leaves unset.** A replay also leaves other words in the
//! nodes it did not make, and pdfTeX reads some it never set: a line's glue
//! setting (changes/unsetglue.ch) and a destination's size under a
//! `\pdfsetmatrix`. A command-line run that reads one after a replay starts
//! over at its end, the same way ([`note_unset`]). (A host has its own
//! rules for both: REVALIDATE.md §8.)
//!
//! Not covered (the residual the ruling accepts, BOX-MEMO.md K8 and §21): a
//! document pdfTeX stops on only because the normal path's drift took more
//! than an eighth of main memory, while the replaying run stays below 7/8.
//!
//! Where a test would fail, or the bound is not tight enough to tell, the
//! call runs for real, which is always right. A recording that wrote an
//! array's last place, or came within the slack of the pool's or the string
//! table's top, may have been cut short there, so it is abandoned.

use crate::generated::consts::{buf_size, max_strings, mem_max, pool_size};
use crate::generated::Globals;

/// Never a character code (`buffer`, `str_pool`) or a pool position
/// (`str_start`).
const MARK: i32 = -0x5a5a_5a5b;
/// More room than the call wrote, for a `str_room(n)` that asks for more
/// than it then writes.
const POOL_SLACK: i32 = 64;

/// More strings than the call had at once, for `end_name`'s test, which
/// asks for three whatever it then makes.
const STR_SLACK: i32 = 3;

/// The most room `hi_mem_min - lo_mem_max` a run can have left when
/// `get_avail` or `get_node` stops it with `main memory size` (module
/// documentation): the end check names a run that ends with no more
/// [`RAN_OUT`]. (A run that took the room down to that and then ended
/// would be named so too; only the message differs.)
const FULL_ROOM: i32 = 2;

/// Where a recording started: `first`, `pool_ptr`, `str_ptr`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    first: i32,
    pool: i32,
    str_ptr: i32,
}

/// How far above each pointer a call goes, at most: the places of the
/// buffer above `first`, the characters above `pool_ptr`, the strings
/// above `str_ptr`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Need {
    pub buf: i32,
    pub pool: i32,
    pub strings: i32,
}

/// The marked places of an array whose first free place is `lo` and whose
/// last is `top`, as offsets above `lo`: 0, 1, 2, 4, ..., and `top-lo`.
fn marks(lo: i32, top: i32) -> impl Iterator<Item = i32> {
    let span = top - lo;
    std::iter::once(0)
        .chain((0..31).map(|k| 1i32 << k))
        .take_while(move |&o| o < span)
        .chain((span >= 0).then_some(span))
}

thread_local! {
    /// A run of this thread stopped with `main memory size`, or ended within
    /// an eighth of it ([`Globals::flashtex_cap_run_end`]).
    static MEM_FULL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// [`MEM_FULL`] was set by the end check alone (the third piece, "Near
    /// the limit"), not by an overflow.
    static MEM_NEAR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The last rerun [`take_rerun`] asked for was the third piece's
    /// ([`rerun_why`]).
    static RERUN_NEAR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// A run came within an eighth where its history had less room than its
    /// allocator shows ([`mem_debt`] above 0: a converged compile), #2566.
    /// Any pass of a compile sets it, not only the first that came near.
    static MEM_OWED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The last rerun [`take_rerun`] asked for was for [`MEM_OWED`] alone,
    /// with no replay behind the run.
    static RERUN_OWED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Calls replayed (BOX-MEMO and D9, not their verify modes) by the
    /// engines of this thread since [`new_run`]. Never restored with a
    /// checkpoint: it counts the replays of abandoned runs too, and a state
    /// opened from disk counts as one ([`unknown_history`]), which only
    /// errs towards running again.
    static REPLAYS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The run read words pdfTeX leaves unset, after a replay ([`note_unset`]).
    static UNSET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Replays and recordings are switched off (`set_replays_off`).
    static OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// How many words less room than `hi_mem_min - lo_mem_max` the run's
    /// history had where the engine now is ([`mem_debt`]): set when a
    /// checkpoint is restored, from what a convergence left in it.
    static DEBT: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

/// The words of main memory a state's allocator shows free less than the
/// history it stands for had ("Near the limit", converged compiles): a
/// compile that converges keeps the old run's states from the convergence
/// point on, whose `lo_mem_max` and `hi_mem_min` are the old run's,
/// while the new run had taken more of main memory (or less) by that point.
/// Each checkpoint keeps the debt the run had when it was taken
/// (`Globals::checkpoint`); a convergence adds the difference to the old
/// run's later ones (`crate::incr`), and a restore sets the debt to its
/// checkpoint's. A run from the format has none.
pub fn mem_debt() -> i32 {
    DEBT.with(|d| d.get())
}

/// See [`mem_debt`].
pub fn set_mem_debt(d: i32) {
    DEBT.with(|c| c.set(d));
}

/// A call was replayed.
pub(crate) fn note_replay() {
    REPLAYS.with(|r| r.set(r.get() + 1));
}

/// A command-line run reads words pdfTeX leaves unset: after a replay they
/// may not be pdfTeX's, so it starts over at its end (module documentation).
pub(crate) fn note_unset() {
    if REPLAYS.with(|r| r.get()) > 0 {
        UNSET.with(|u| u.set(true));
    }
}

impl Need {
    /// The larger of the two, place by place.
    pub(crate) fn max(&self, o: &Need) -> Need {
        Need {
            buf: self.buf.max(o.buf),
            pool: self.pool.max(o.pool),
            strings: self.strings.max(o.strings),
        }
    }
}

/// A run from the format begins: no state it leaves has a replay behind it
/// yet.
pub fn new_run() {
    REPLAYS.with(|r| r.set(0));
    DEBT.with(|d| d.set(0));
    MEM_FULL.with(|f| f.set(false));
    MEM_NEAR.with(|f| f.set(false));
    MEM_OWED.with(|f| f.set(false));
}

/// Why a run is made again without replays, in its message: the second
/// piece (it stopped with `main memory size`) or the third (it ended within
/// an eighth of main memory's end without stopping), so that a test can
/// tell which one fired.
pub const RAN_OUT: &str = "main memory ran out after replayed calls";
/// See [`RAN_OUT`].
pub const NEARLY_RAN_OUT: &str =
    "main memory nearly ran out (less than an eighth left) after replayed calls";
/// See [`RAN_OUT`]: a converged compile with no replay behind it came
/// within an eighth, counting its history's debt (#2566).
pub const NEARLY_RAN_OUT_CONVERGED: &str =
    "main memory nearly ran out (less than an eighth left) in a converged compile";

/// Why a command-line run is made again without replays ([`note_unset`]).
pub const READ_UNSET: &str = "words pdfTeX leaves unset were read after replayed calls";

/// A host's report mode for the rerun: `cold-after-memory` (second
/// piece) or `cold-after-memory-near` (third).
pub fn rerun_mode() -> &'static str {
    if RERUN_NEAR.with(|n| n.get()) {
        "cold-after-memory-near"
    } else {
        "cold-after-memory"
    }
}

/// Which of [`RAN_OUT`] and [`NEARLY_RAN_OUT`] the last rerun
/// [`take_rerun`] asked for was for.
pub fn rerun_why() -> &'static str {
    if RERUN_OWED.with(|n| n.get()) {
        NEARLY_RAN_OUT_CONVERGED
    } else if RERUN_NEAR.with(|n| n.get()) {
        NEARLY_RAN_OUT
    } else {
        RAN_OUT
    }
}

/// The engine goes on from a state another process left (S₀, S₁): whether
/// a replay is behind it is not known.
pub fn unknown_history() {
    note_replay();
}

/// Whether offers are refused: BOX-MEMO and D9 neither replay nor record.
pub fn replays_off() -> bool {
    OFF.with(|o| o.get())
}

/// Switch replays and recordings off or back on, for every engine of this
/// thread. Only between runs.
pub fn set_replays_off(off: bool) {
    OFF.with(|o| o.set(off));
}

/// Whether the rule is on (`FLASHTEX_MEM_RERUN=0` turns it off, to see the
/// run it replaces).
fn rerun_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FLASHTEX_MEM_RERUN").map_or(true, |v| v != "0"))
}

/// What a host does after a run of its engine ended (not one it stopped):
/// `true` when the run stopped with `main memory size`, or ended within an
/// eighth of it, after replays or in a converged compile with a debt
/// (#2566), and replays are now off: the host runs the document again from
/// the format. A run that ended below that switches replays back on.
/// `is_rerun`: the run was itself made for this, so a debt does not ask for
/// another one, which would end the same way.
pub fn take_rerun(is_rerun: bool) -> bool {
    let full = MEM_FULL.with(|f| f.replace(false));
    let near = MEM_NEAR.with(|f| f.replace(false));
    let owed = MEM_OWED.with(|f| f.replace(false)) && !is_rerun;
    if !rerun_enabled() {
        return false;
    }
    if !full {
        set_replays_off(false);
        return false;
    }
    let replayed = !replays_off() && REPLAYS.with(|r| r.get()) > 0;
    if !replayed && !owed {
        // (the normal path's own overflow, from the format or from a state
        // whose history had the room it shows: pdfTeX's)
        return false;
    }
    set_replays_off(true);
    RERUN_NEAR.with(|n| n.set(near));
    RERUN_OWED.with(|n| n.set(!replayed));
    true
}

/// Whether [`take_rerun`] would ask for a rerun now.
pub fn rerun_due(is_rerun: bool) -> bool {
    let replayed = !replays_off() && REPLAYS.with(|r| r.get()) > 0;
    let owed = MEM_OWED.with(|f| f.get()) && !is_rerun;
    rerun_enabled() && MEM_FULL.with(|f| f.get()) && (replayed || owed)
}

/// The run that asked for a rerun is thrown away, and what it asked for with
/// it: the compile after it is newer.
pub fn forget_rerun() {
    MEM_FULL.with(|f| f.set(false));
    MEM_NEAR.with(|f| f.set(false));
    MEM_OWED.with(|f| f.set(false));
}

/// The command-line engine starts over without replays (module
/// documentation). Returns only if it could not.
fn rerun_process(why: &str) {
    use std::io::Write;
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut args = std::env::args_os();
    let arg0 = args.next();
    eprintln!("flashtex: {why}; running again without replays");
    let _ = std::io::stdout().flush();
    crate::system::put_back_first();
    let mut c = std::process::Command::new(exe);
    c.args(args)
        .env("FLASHTEX_BOXMEMO", "off")
        .env("FLASHTEX_INTRINSICS", "off");
    c.envs(crate::host::passreport::asked_for());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // (the name it was called by chooses the format: `pdflatex`)
        if let Some(a) = arg0 {
            c.arg0(a);
        }
        let e = c.exec();
        eprintln!("flashtex: could not run again: {e}");
    }
    #[cfg(not(unix))]
    {
        let _ = arg0;
        if let Ok(st) = c.status() {
            std::process::exit(st.code().unwrap_or(1));
        }
    }
    // (it could not: this run's result stands)
    crate::system::put_back_first();
}

/// Whether a command-line run may start over at its end ([`rerun_process`]):
/// not with BOX-MEMO and D9 both off, as in the run it starts.
pub(crate) fn may_start_over() -> bool {
    static MAY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *MAY.get_or_init(|| {
        let off = |v: &str| matches!(std::env::var(v).as_deref(), Ok("off") | Ok("0"));
        rerun_enabled() && !(off("FLASHTEX_BOXMEMO") && off("FLASHTEX_INTRINSICS"))
    })
}

impl Probe {
    /// The probe of a recording that started with these pointers (D9 keeps
    /// them in the word space, so that a restore inside a recording finds
    /// its markers again).
    pub(crate) fn at(first: i32, pool_ptr: i32, str_ptr: i32) -> Probe {
        Probe {
            first,
            pool: pool_ptr,
            str_ptr,
        }
    }

    /// (lo, top) of the buffer, the pool and `str_start`: `make_string`
    /// writes `str_start[str_ptr]` after raising it, so `str_start`'s
    /// first free place is `str_ptr+1`.
    fn spans(&self) -> [(i32, i32); 3] {
        [
            (self.first, buf_size - 1),
            (self.pool, pool_size - 1),
            (self.str_ptr + 1, max_strings),
        ]
    }
}

impl Globals {
    /// A run ended, or stopped (`exit_process` for the command-line engine,
    /// `catch_exit` for a resident one, not a run its host paused): if it
    /// came within an eighth of main memory's end, it is treated as one that
    /// ran out (module documentation, "Near the limit"), and if it has no
    /// more than [`FULL_ROOM`] words left, as one that stopped with `main
    /// memory size` ("A `main memory size` after replays").
    /// The room counts the run's history ([`mem_debt`]): a compile that
    /// converged ends in the old run's allocator, less what the new run
    /// had taken more by the convergence point.
    pub fn flashtex_cap_run_end(&mut self) {
        if UNSET.with(|u| u.get()) && !crate::system::is_resident() && rerun_enabled() {
            rerun_process(READ_UNSET);
        }
        let room = self.cap_room();
        if i64::from(room) - i64::from(mem_debt()) < i64::from(mem_max / 8) {
            self.cap_mem_full(room > FULL_ROOM);
        }
    }

    /// The words neither kind of node has taken yet, `hi_mem_min -
    /// lo_mem_max` (module documentation, "Near the limit").
    pub fn cap_room(&self) -> i32 {
        self.hi_mem_min - self.lo_mem_max
    }

    /// `near`: the run did not stop with `main memory size` (a reason
    /// already noted in this compile keeps its own).
    fn cap_mem_full(&mut self, near: bool) {
        if crate::system::is_resident() {
            if !MEM_FULL.with(|f| f.replace(true)) {
                MEM_NEAR.with(|f| f.set(near));
            }
            if mem_debt() > 0 {
                MEM_OWED.with(|f| f.set(true));
            }
        } else if rerun_enabled() && !replays_off() && REPLAYS.with(|r| r.get()) > 0 {
            rerun_process(if near { NEARLY_RAN_OUT } else { RAN_OUT });
        }
    }

    fn cap_at(&self, a: usize, i: i32) -> i32 {
        let i = i as usize;
        match a {
            0 => self.buffer[i],
            1 => self.str_pool[i],
            _ => self.str_start[i],
        }
    }

    fn cap_mark(&mut self, a: usize, i: i32) {
        let i = i as usize;
        match a {
            0 => self.buffer[i] = MARK,
            1 => self.str_pool[i] = MARK,
            _ => self.str_start[i] = MARK,
        }
    }

    /// Start measuring (a recording's start): put the markers.
    pub(crate) fn cap_probe(&mut self) -> Probe {
        let p = Probe::at(self.first, self.pool_ptr, self.str_ptr);
        for (a, (lo, top)) in p.spans().into_iter().enumerate() {
            for o in marks(lo, top) {
                self.cap_mark(a, lo + o);
            }
        }
        p
    }

    /// What a call that uses `n` from here uses since `p`.
    pub(crate) fn cap_since(&self, p: &Probe, n: &Need) -> Need {
        Need {
            buf: (self.first - p.first).max(0) + n.buf,
            pool: (self.pool_ptr - p.pool).max(0) + n.pool,
            strings: (self.str_ptr - p.str_ptr).max(0) + n.strings,
        }
    }

    /// What the call used since `p` (a recording's end), or `None` when it
    /// may have been cut short: it wrote an array's last place, came within
    /// the slack of the pool's or the string table's top, or moved `first`.
    pub(crate) fn cap_need(&self, p: &Probe) -> Option<Need> {
        self.cap_need_in(p, false)
    }

    /// [`Globals::cap_need`] of a BOX-MEMO span (BOX-MEMO.md §19), which
    /// reads its file's next lines into the buffer at its file level's
    /// `start` and so moves `first`: its lines are in its key, and the
    /// buffer's high mark it reaches (`max_buf_stack`, which §374's names
    /// raise too) is compared at each offer (`SpanEnd::max_buf0`), so its
    /// buffer is measured there; the pool and the string table here.
    pub(crate) fn cap_need_span(&self, p: &Probe) -> Option<Need> {
        self.cap_need_in(p, self.first != p.first)
    }

    fn cap_need_in(&self, p: &Probe, lines_read: bool) -> Option<Need> {
        if self.first != p.first && !lines_read {
            return None;
        }
        let mut n = [0i32; 3];
        for (a, (lo, top)) in p.spans().into_iter().enumerate() {
            if a == 0 && lines_read {
                continue;
            }
            // (the first marker still there: the call wrote below it only)
            n[a] = marks(lo, top).find(|&o| self.cap_at(a, lo + o) == MARK)?;
        }
        let need = Need {
            buf: n[0],
            pool: n[1],
            strings: n[2],
        };
        if p.pool + need.pool + POOL_SLACK > pool_size
            || p.str_ptr + need.strings + STR_SLACK > max_strings
        {
            return None;
        }
        Some(need)
    }

    /// Whether a call that uses `n` would pass every one of these overflow
    /// tests if it ran now.
    pub(crate) fn cap_room_ok(&self, n: &Need) -> bool {
        (n.buf == 0 || self.first + n.buf < buf_size)
            && self.pool_ptr + n.pool + POOL_SLACK <= pool_size
            && self.str_ptr + n.strings + STR_SLACK <= max_strings
    }
}
