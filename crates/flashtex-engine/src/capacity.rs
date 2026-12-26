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
//! **Main memory** (#2309, #2503, #2532). The call's nodes and tokens come
//! out of `mem`, and a replay takes only what the call leaves, so where the
//! free lists do not hold the call's scratch its normal path takes new
//! words (`get_avail` lowers `hi_mem_min`, `get_node` raises `lo_mem_max`)
//! and the replay did not: the end-of-job statistics' `words of memory`
//! were lower than pdfTeX's, and a call could be replayed where its normal
//! path stops with `main memory size`. `changes/memroom.ch` measures, while
//! a recording is in progress, how far into the one-word free list its
//! normal path goes ([`Need::one`], the peak of the nodes it took less
//! those it gave back, never counting back what a reference count or an
//! old value frees) and how many words of one free block its variable-size
//! nodes cover at once ([`Need::var`]: section 125 takes each node from the
//! top of a block, so the block loses the nodes taken up to the last one
//! still held). An offer replays only where the free list holds `one`
//! nodes and the free ring a stretch of `var + 2` free words, or blocks
//! holding `var` words beyond the largest node's size plus 2 each
//! ([`Globals::cap_mem_ok`], [`Globals::cap_free_room`]): there the normal
//! path takes no new word
//! (`get_avail` grows memory only when the free list is empty; section 127's
//! `get_node` takes from any block of `s + 2` words or more), so neither
//! path moves `hi_mem_min`, `mem_end` or `lo_mem_max`. Elsewhere the call
//! runs for real, which is pdfTeX's, overflow included. Both paths leave
//! the same number of nodes in use (the verifiers compare it), so the free
//! list's length after the call, which decides when `get_avail` next grows
//! memory, is pdfTeX's too. What a replay can still leave otherwise is the
//! layout of the variable-size ring (its free blocks lie where the replay's
//! nodes did not take them): the end check below stays for that.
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
//! stop in them.
//!
//! Not covered (the residual the ruling accepts, BOX-MEMO.md K8 and §21): a
//! document pdfTeX stops on only because the normal path's drift took more
//! than an eighth of main memory, while the replaying run stays below 7/8.
//!
//! Where a test would fail, or the bound is not tight enough to tell, the
//! call runs for real, which is always right. A recording that wrote an
//! array's last place, or came within the slack of the pool's or the string
//! table's top, may have been cut short there, so it is abandoned.

use crate::generated::consts::{buf_size, empty_flag, max_strings, mem_max, pool_size};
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

/// A recording's main memory when it is not known ([`Globals::cap_read_back`]):
/// more than main memory holds, so no offer replays it.
const UNKNOWN: i32 = 1 << 28;

/// The steps [`Globals::cap_free_room`] takes, from `rover`, beyond one
/// per two words it looks for.
const RING_LOOK: usize = 1024;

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
    /// The most one-word nodes the call holds at once beyond those it
    /// started with (`changes/memroom.ch`'s `mr_dyn_peak`).
    pub one: i32,
    /// The most words of one free block the call's variable-size nodes
    /// cover at once (`mr_var`).
    pub var: i32,
    /// The largest variable-size node the call takes.
    pub var_max: i32,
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
    /// [`MEM_FULL`] was set where the run's history had less room than its
    /// allocator shows ([`mem_debt`] above 0: a converged compile), #2566.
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
    /// Replays and recordings are switched off (`set_replays_off`).
    static OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// How many words less room than `hi_mem_min - lo_mem_max` the run's
    /// history had where the engine now is ([`mem_debt`]): set when a
    /// checkpoint is restored, from what a convergence left in it.
    static DEBT: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    /// The reference counts of the token lists the recording in progress
    /// made (`changes/memroom.ch`'s `mr_list`).
    static MADE: std::cell::RefCell<std::collections::HashSet<i32>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
    /// The variable-size nodes the recording in progress took
    /// (`changes/memroom.ch`'s `mr_var`).
    static VAR: std::cell::RefCell<VarNodes> = std::cell::RefCell::new(VarNodes::default());
    /// [`Globals::cap_free_room`]'s scratch: the end of the free stretch
    /// each block it walked lies in.
    static RUN_ENDS: std::cell::RefCell<std::collections::HashMap<i32, i32>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// The variable-size nodes a recording took, in the order taken, up to the
/// last one it still holds (`changes/memroom.ch`'s `mr_var`): what one free
/// block loses to them.
#[derive(Default)]
struct VarNodes {
    /// (where, words, still held)
    nodes: Vec<(i32, i32, bool)>,
    /// The place in `nodes` of each node still held.
    at: std::collections::HashMap<i32, usize>,
    /// The words of `nodes`.
    words: i32,
    /// The largest node taken.
    largest: i32,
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

/// The difference [`Globals::cap_mem_state`] shows between the normal path
/// (`n`) and the replay (`r`), as a verifier reports it; none while offers
/// do not check main memory (`FLASHTEX_MEM_GUARD=0`), whose replays may
/// leave it otherwise.
pub(crate) fn mem_state_diff(n: &[i32; 5], r: &[i32; 5]) -> Option<String> {
    (mem_guard_on() && n != r).then(|| {
        format!(
            "main memory (hi_mem_min, mem_end, lo_mem_max, dyn_used, var_used): normal path {n:?} replay {r:?}"
        )
    })
}

/// Whether an offer checks main memory ([`Globals::cap_mem_ok`];
/// `FLASHTEX_MEM_GUARD=0` turns it off, for the tests of the end check,
/// which need a replay that leaves main memory as the normal path does
/// not).
fn mem_guard_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FLASHTEX_MEM_GUARD").map_or(true, |v| v != "0"))
}

/// What a host does after a run of its engine ended (not one it stopped):
/// `true` when the run stopped with `main memory size`, or ended within an
/// eighth of it, after replays or in a converged compile with a debt
/// (#2566), and replays are now off: the host runs the document again from
/// the format. A run that ended below that switches replays back on.
pub fn take_rerun() -> bool {
    let full = MEM_FULL.with(|f| f.replace(false));
    let near = MEM_NEAR.with(|f| f.replace(false));
    let owed = MEM_OWED.with(|f| f.replace(false));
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
                MEM_OWED.with(|f| f.set(mem_debt() > 0));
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

    /// Start measuring (a recording's start): put the markers, and start
    /// `changes/memroom.ch`'s counts of main memory.
    pub(crate) fn cap_probe(&mut self) -> Probe {
        self.mr_dyn = 0;
        self.mr_dyn_peak = 0;
        self.mr_var = 0;
        self.mr_level = self.cur_level;
        MADE.with(|m| m.borrow_mut().clear());
        VAR.with(|v| *v.borrow_mut() = VarNodes::default());
        let p = Probe::at(self.first, self.pool_ptr, self.str_ptr);
        for (a, (lo, top)) in p.spans().into_iter().enumerate() {
            for o in marks(lo, top) {
                self.cap_mark(a, lo + o);
            }
        }
        p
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
            one: self.mr_dyn_peak,
            var: self.mr_var,
            var_max: VAR.with(|v| v.borrow().largest),
        };
        if p.pool + need.pool + POOL_SLACK > pool_size
            || p.str_ptr + need.strings + STR_SLACK > max_strings
        {
            return None;
        }
        Some(need)
    }

    /// Whether a call that uses `n` would pass every one of these overflow
    /// tests if it ran now, and take no new word of main memory.
    pub(crate) fn cap_room_ok(&self, n: &Need) -> bool {
        self.cap_arrays_ok(n) && self.cap_mem_ok(n.one, n.var, n.var_max)
    }

    /// [`Globals::cap_room_ok`] for the buffer, the pool and the string
    /// table only.
    pub(crate) fn cap_arrays_ok(&self, n: &Need) -> bool {
        (n.buf == 0 || self.first + n.buf < buf_size)
            && self.pool_ptr + n.pool + POOL_SLACK <= pool_size
            && self.str_ptr + n.strings + STR_SLACK <= max_strings
    }

    /// Whether a call whose normal path holds at most `one` one-word nodes
    /// at once beyond those it started with, and whose variable-size nodes
    /// (none larger than `var_max` words) cover at most `var` words of one
    /// free block at once, takes no new word of main memory if it runs now
    /// (module documentation, "Main memory"): the free list holds `one`
    /// nodes, and the free ring room for `var` words
    /// ([`Globals::cap_free_room`]).
    pub(crate) fn cap_mem_ok(&self, one: i32, var: i32, var_max: i32) -> bool {
        !mem_guard_on()
            || one < UNKNOWN
                && var < UNKNOWN
                && self.cap_free_nodes_at_least(one)
                && (var <= 0 || self.cap_free_room(var, var_max))
    }

    /// `changes/memroom.ch`: the recording in progress made the token list
    /// whose reference count is `p`.
    pub fn flashtex_mr_list(&mut self, p: i32) {
        MADE.with(|m| m.borrow_mut().insert(p));
    }

    /// `changes/memroom.ch`: the recording in progress took the
    /// variable-size node `p` of `s` words.
    pub fn flashtex_mr_get(&mut self, p: i32, s: i32) {
        if self.mr_var >= UNKNOWN {
            return;
        }
        let words = VAR.with(|v| {
            let mut v = v.borrow_mut();
            let i = v.nodes.len();
            v.nodes.push((p, s, true));
            v.at.insert(p, i);
            v.words += s;
            v.largest = v.largest.max(s);
            v.words
        });
        self.mr_var = self.mr_var.max(words);
    }

    /// `changes/memroom.ch`: the recording in progress frees the
    /// variable-size node `p`; one it took gives its words back with the
    /// free nodes taken before it, once those taken after it are free too.
    pub fn flashtex_mr_free(&mut self, p: i32, _s: i32) {
        VAR.with(|v| {
            let mut v = v.borrow_mut();
            let Some(i) = v.at.remove(&p) else { return };
            v.nodes[i].2 = false;
            while let Some(&(_, w, false)) = v.nodes.last() {
                v.nodes.pop();
                v.words -= w;
            }
        });
    }

    /// `changes/memroom.ch`: whether the nodes of the token list whose
    /// reference count is `p`, which `delete_token_ref` frees, are not
    /// counted back: a recording is in progress and did not make it (its
    /// last reference may go here and not where the call is replayed).
    pub fn flashtex_mr_held(&mut self, p: i32) -> bool {
        (self.intr_rec_on || self.bm_rec_on) && !MADE.with(|m| m.borrow().contains(&p))
    }

    /// The word space was read back (a restore, a format image) while a
    /// recording is in progress: [`MADE`] is not the restored recording's,
    /// so its main memory is no longer known, and it is never replayed.
    pub(crate) fn cap_read_back(&mut self) {
        if self.intr_rec_on || self.bm_rec_on {
            self.mr_dyn_peak = UNKNOWN;
            self.mr_var = UNKNOWN;
        }
    }

    /// What the verifiers compare of main memory after a call and after its
    /// replay (module documentation, "Main memory"): `hi_mem_min`,
    /// `mem_end`, `lo_mem_max`, and the one-word and variable-size words in
    /// use (pdfTeX's `dyn_used`, `var_used`). Equal extents and equal counts
    /// in use leave the free list as long as the normal path leaves it.
    pub(crate) fn cap_mem_state(&self) -> [i32; 5] {
        [
            self.hi_mem_min,
            self.mem_end,
            self.lo_mem_max,
            self.lf_dyn_used(),
            self.var_used,
        ]
    }

    /// Whether the one-word free list (`avail`'s chain, then the pending
    /// segments from the top down, `changes/lazyflush.ch`) holds `k` nodes:
    /// walks at most `k` of them.
    fn cap_free_nodes_at_least(&self, k: i32) -> bool {
        let mut left = k;
        let chain = |mut p: i32, left: &mut i32| {
            while *left > 0 && p != 0 {
                *left -= 1;
                p = self.mem[p as usize].hh().rh();
            }
        };
        chain(self.avail, &mut left);
        let mut s = self.seg_ptr;
        while left > 0 && s > 0 {
            s -= 1;
            chain(self.seg_stack[s as usize], &mut left);
        }
        left <= 0
    }

    /// Whether every `get_node` of a call whose nodes (none larger than
    /// `big` words) cover at most `var` words of one free block at once
    /// finds room in the free ring as it is now, so that `lo_mem_max` does
    /// not move. Either holds:
    /// - one stretch of free words, merged as section 127 merges them, has
    ///   `var + 2` words: the call's nodes taken from it lie below its top
    ///   (module documentation), and a block of `s + 2` words takes a node
    ///   of `s`;
    /// - the free blocks hold `var` words beyond `big + 2` each: a `get_node`
    ///   fails only where every block has fewer than `s + 2` words left,
    ///   and what the call took from the blocks and has not given back is at
    ///   most `var` (it is the words below each block's top up to the last
    ///   node still held there, never more than the count over all blocks
    ///   in the order taken). Merges only add to a block.
    ///
    /// Walks the ring from `rover`, at most [`RING_LOOK`] blocks beyond
    /// `var / 2`, remembering where each stretch ends: a ring freed in
    /// descending order, a discarded box's nodes, would otherwise cost the
    /// square of its length.
    fn cap_free_room(&self, var: i32, big: i32) -> bool {
        let w = var + 2;
        RUN_ENDS.with(|ends| {
            let mut ends = ends.borrow_mut();
            ends.clear();
            let mut budget = RING_LOOK as i64 + i64::from(var) / 2;
            let mut walked: Vec<i32> = vec![];
            let mut spare: i64 = 0;
            let mut p = self.rover;
            loop {
                spare += i64::from((self.mem[p as usize].hh().lh() - big - 2).max(0));
                if spare >= i64::from(var) {
                    return true;
                }
                if !ends.contains_key(&p) {
                    walked.clear();
                    let mut q = p;
                    let end = loop {
                        if let Some(&e) = ends.get(&q) {
                            break e;
                        }
                        if q != p && self.mem[q as usize].hh().rh() != empty_flag {
                            break q;
                        }
                        walked.push(q);
                        q += self.mem[q as usize].hh().lh();
                        budget -= 1;
                        if budget <= 0 {
                            return false;
                        }
                    };
                    if end - p >= w {
                        return true;
                    }
                    for &b in &walked {
                        ends.insert(b, end);
                    }
                }
                p = self.mem[(p + 1) as usize].hh().rh();
                budget -= 1;
                if p == self.rover || budget <= 0 {
                    return false;
                }
            }
        })
    }
}
