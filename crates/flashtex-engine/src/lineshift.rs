//! DESIGN.md §5.3, rule (c), the line half: input line numbers shifted by an
//! edit's line delta, with every read of a line number into output or state
//! kept a barrier.
//!
//! An edit that adds or removes line breaks (a newline typed, a paragraph
//! split or joined) moves every later line of its file by the same number,
//! δ. Nothing else about the rest of the document changes, but TeX's state
//! remembers line numbers, so the old run's state after the edit never equals
//! the new run's, and the edit used to re-typeset every later page. This
//! module says where the state holds a line number and what each one may do.
//! Lines are numbered as the old file has them: below [`Shift::first`] the
//! edit moved nothing; from [`Shift::after`] on, every line moved by δ; the
//! lines between hold the edit and have no single new number.
//!
//! * `line` and `line_stack[k]`: input level *j*'s line (`line` for the
//!   innermost level, `line_stack[j+1]` below it), and `input_file[j]` names
//!   the file. The convergence test allows new = old + δ for a level that
//!   reads the edited file (test (a) has put it past the edit); the old
//!   run's later checkpoints get the same correction whenever one is
//!   restored ([`Shift::relocate`], through `incr::Reloc`).
//! * The line each open semantic level (`mode_line`), group (e-TeX's saved
//!   line) and conditional (`if_line`, the condition stack) began on, with
//!   the file it was read from (changes/lineshift.ch: `ls_nest_tag`,
//!   `ls_grp_tag`, `ls_cond_tag`, the reading level's SyncTeX tag). A line
//!   of the edited file from `after` on must be the old one + δ in the new
//!   state (`crate::iso` asks [`held_ok`]), any other must be equal; the
//!   old run's later checkpoints are corrected by the same rule.
//!   Conditionals deeper than the tags reach have no file: their lines
//!   must be equal, and an old checkpoint where one may be a moved line is
//!   *dirty* ([`Rec::marks`]). So is one where `pack_begin_line` (a copy of
//!   a level's line, for the box reports) may be: it is corrected by no
//!   one, though a box report knows its file (`ls_pack_tag`).
//! * SyncTeX's file tag and line in nodes (changes/synctex.ch): written by
//!   `get_node`, copied by `copy_node_list`, read by nothing in a resident
//!   run (which writes no `.synctex` file, src/synctex.rs). `crate::iso`
//!   compares the tag and not the line.
//! * Reads into output or state: the run's *journal* (changes/lineshift.ch)
//!   records every `\inputlineno` read and every line number printed, with
//!   the file where TeX knows it. An entry of the old run after the
//!   convergence point that may be a moved line is a barrier: the old run's
//!   pages are kept up to the last checkpoint before it, and the run goes on
//!   live from there.
//! * The exception: `\the\inputlineno` read by `scan_toks`'s own `\the` in
//!   the body of a definition (LaTeX's `\begin`:
//!   `\edef\@currenvline{\on@line}`) puts its digits into that definition's
//!   token list and nowhere else. The list is marked (a [`Taint`]); a use of
//!   it (expanded, compared, shown) is a journal entry then, and freeing it
//!   ends the mark. A checkpoint where a marked list that may hold a moved
//!   line is alive is dirty.
//!
//! A dirty checkpoint of the old run is never restored after the
//! convergence (its page is kept; `incr` drops the checkpoint). The
//! journal's entries since the checkpoint before, the marks and the live
//! taints are part of each checkpoint's host record ([`Rec`],
//! `ExtRecord::lines`).

use crate::generated::Globals;
use std::cell::RefCell;

/// A line number read or printed: the SyncTeX tag of the file it counts
/// lines of (the opening of the file: changes/synctex.ch) when `known`, and
/// the number. `known` with tag 0: not a line of a source file (a
/// `\scantokens` pseudo file, the terminal), never moved by an edit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineRead {
    pub tag: i32,
    pub known: bool,
    pub line: i32,
}
crate::codec_struct!(LineRead { tag, known, line });

/// A token list holding the digits of `\inputlineno` reads: its reference
/// count's location and its first token's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Taint {
    pub head: i32,
    pub first: i32,
    pub reads: Vec<LineRead>,
}
crate::codec_struct!(Taint { head, first, reads });

/// A checkpoint's line state: the journal's entries since the checkpoint
/// before it (`here`: the run's reads and prints of line numbers between
/// the two), the largest line number of no known file the state holds
/// (`marks`), and the live taints. The journal lives in the records, an
/// interval each, so that it follows the checkpoints through every restore,
/// jump, pass and thinning (`Globals::retain_checkpoints` hands a dropped
/// checkpoint's entries to the next one kept).
///
/// `objs` is OBJ-RENUMBER's journal for the same interval
/// (`crate::objrows`): the `obj_tab` rows older than the checkpoint before
/// that the run read or wrote, and the hashes of the `avl` keys it looked
/// up or inserted, sorted, without repeats. A note's top bits say which it
/// is (`avl_note`, `avl_exist_note`, `avl_dup_note`, `row_dup_note`; none
/// set: a row), and `objrows::POOL_BREAK` is a note of its own. It lives
/// here so that it follows the checkpoints exactly as the line journal does.
/// `regs` is REG-SHIFT's (`crate::regshift`), likewise.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rec {
    pub here: Vec<LineRead>,
    pub marks: i32,
    pub taints: Vec<Taint>,
    pub objs: Vec<u64>,
    pub regs: crate::regshift::Rec,
    /// AUX-SHIFT's journal (`crate::auxread`): the keys of the flagged
    /// names the interval saw, sorted, once each; the comparisons outcome
    /// reads went into (`auxread::Out`, two words each); the flag sets the
    /// interval tracked throughout (one per merged interval, without
    /// repeats; empty or 0: nothing tracked); the set at the checkpoint.
    pub names: Vec<u64>,
    pub outs: Vec<u64>,
    pub gens: Vec<u64>,
    pub gen: u64,
}
crate::codec_struct!(Rec {
    here,
    marks,
    taints,
    objs,
    regs,
    names,
    outs,
    gens,
    gen
});

impl Rec {
    /// Move `other`'s interval journals in front of this record's: the
    /// checkpoint that held them was dropped, and this one, the next kept,
    /// now holds the whole interval.
    pub fn take_journals_before(&mut self, other: &mut Rec) {
        let mut here = std::mem::take(&mut other.here);
        here.append(&mut self.here);
        self.here = here;
        let mut objs = std::mem::take(&mut other.objs);
        objs.append(&mut self.objs);
        objs.sort_unstable();
        objs.dedup();
        self.objs = objs;
        self.regs.absorb_journal(&mut other.regs);
        let mut names = std::mem::take(&mut other.names);
        names.append(&mut self.names);
        names.sort_unstable();
        names.dedup();
        self.names = names;
        let mut outs: Vec<[u64; 2]> = other
            .outs
            .as_chunks::<2>()
            .0
            .iter()
            .chain(self.outs.as_chunks::<2>().0)
            .copied()
            .collect();
        outs.sort_unstable();
        outs.dedup();
        self.outs = outs.concat();
        other.outs.clear();
        for g in std::mem::take(&mut other.gens) {
            if !self.gens.contains(&g) {
                self.gens.push(g);
            }
        }
    }

    /// Hand this record's interval journals to `carry` (its checkpoint is
    /// dropped; the next one kept takes them, `take_journals_before`).
    pub fn give_journals(&mut self, carry: &mut Rec) {
        carry.here.append(&mut self.here);
        carry.objs.append(&mut self.objs);
        carry.regs.absorb_journal(&mut self.regs);
        carry.names.append(&mut self.names);
        carry.outs.append(&mut self.outs);
        for g in std::mem::take(&mut self.gens) {
            if !carry.gens.contains(&g) {
                carry.gens.push(g);
            }
        }
    }
}

/// `v` sorted, without repeats. A journal holds most notes many times
/// (each access to a row notes it again), and almost all of them are rows:
/// at the end of Infinite Descent x2, 102,000 of 104,000 notes, of 16,000
/// distinct ones, which `sort_unstable` took 14 M instructions to sort at
/// each keystroke's record. The rows, small numbers (below `obj_ptr`), go
/// into a bitmap instead, read back in order; the key hashes (top bit set,
/// so after every row) are sorted. A journal with a duplicate's note
/// (`avl_dup_note`, `row_dup_note`: top bit clear, a high one set) is sorted
/// whole: a bitmap up to that note would be too large.
fn sorted_distinct(mut v: Vec<u64>) -> Vec<u64> {
    let max_row = v.iter().filter(|&&x| x >> 63 == 0).max().copied();
    let Some(max_row) = max_row.filter(|&m| v.len() >= 1024 && m / 64 <= v.len() as u64) else {
        v.sort_unstable();
        v.dedup();
        return v;
    };
    let mut bits = vec![0u64; max_row as usize / 64 + 1];
    let mut keys = Vec::new();
    for &x in &v {
        if x >> 63 == 0 {
            bits[x as usize >> 6] |= 1 << (x & 63);
        } else {
            keys.push(x);
        }
    }
    keys.sort_unstable();
    keys.dedup();
    v.clear();
    for (w, &b) in bits.iter().enumerate() {
        let mut b = b;
        while b != 0 {
            v.push((w as u64) << 6 | b.trailing_zeros() as u64);
            b &= b - 1;
        }
    }
    v.extend_from_slice(&keys);
    v
}

#[derive(Default)]
struct St {
    /// The next `\inputlineno` read goes into the definition being scanned.
    confine: bool,
    /// The confined reads of the definition being scanned.
    def_reads: Vec<LineRead>,
    taints: Vec<Taint>,
    /// The journal's entries since the last checkpoint.
    events: Vec<LineRead>,
    /// The entries `record` has taken from `events` so far (BOX-MEMO's
    /// count of entries made, `journal_mark`).
    taken: u64,
    /// OBJ-RENUMBER's notes since the last checkpoint (`Rec::objs`).
    objs: Vec<u64>,
    /// The next `avl` lookup only asks whether its key exists
    /// (`Globals::objrows_exist`).
    exist_only: bool,
    /// `objs.len()` (plus `taken`) where `do_dest` began
    /// (`Globals::objrows_mark`).
    dest_mark: u64,
}

thread_local! {
    /// `obj_tab` rows below this existed at the last checkpoint: an access
    /// to one is noted (`note_obj_row`). 0: nothing is noted.
    static OBJ_BELOW: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// OBJ-RENUMBER (`crate::objrows`): the engine read or wrote `obj_tab` row
/// `k`. A row that existed at the last checkpoint goes into the journal.
#[inline(always)]
pub fn note_obj_row(k: usize) {
    if k < OBJ_BELOW.with(|b| b.get()) {
        note_obj_row_cold(k);
    }
}

#[cold]
#[inline(never)]
fn note_obj_row_cold(k: usize) {
    with(|s| s.objs.push(k as u64));
}

/// OBJ-RENUMBER: the engine looked up or inserted the `avl` key whose hash
/// is `h` (62 bits): `avl_note(h)`, or `avl_exist_note(h)` for the lookup
/// `Globals::objrows_exist` announced, whose answer is used only as found
/// or not.
pub fn note_avl_key(h: u64) {
    with(|s| {
        let n = if std::mem::take(&mut s.exist_only) {
            avl_exist_note(h)
        } else {
            avl_note(h)
        };
        s.objs.push(n)
    });
}

/// An insertion (`pdf_create_obj` after a lookup found nothing) is never
/// only a question.
pub fn note_avl_put(h: u64) {
    with(|s| s.objs.push(avl_note(h)));
}

/// For BOX-MEMO: how many object notes the journal holds since the last
/// checkpoint (`objs_since`).
pub fn objs_len() -> usize {
    with(|s| s.objs.len())
}

/// For BOX-MEMO: the object notes made since there were `n` (a recorded
/// call's), or `None` when a checkpoint took them meanwhile.
pub fn objs_since(n: usize) -> Option<Vec<u64>> {
    with(|s| s.objs.get(n..).map(|v| v.to_vec()))
}

/// For BOX-MEMO: a replay notes what its recorded call noted, as if the
/// call had run (OBJ-RENUMBER's journal of the rows and keys it touched).
pub fn renote(notes: &[u64]) {
    if !notes.is_empty() {
        with(|s| s.objs.extend_from_slice(notes));
    }
}

/// OBJ-RENUMBER's note for an `avl` key `h` (as `note_avl_key` stores it).
pub fn avl_note(h: u64) -> u64 {
    h | 1 << 63
}

/// ... and for a lookup of it that only asks whether it exists.
pub fn avl_exist_note(h: u64) -> u64 {
    h | 3 << 62
}

/// ... and for a duplicate destination's lookup (`Globals::objrows_dup`):
/// the hash's 61 low bits (fewer bits: a collision too many, never one too
/// few).
pub fn avl_dup_note(h: u64) -> u64 {
    h & ((1 << 61) - 1) | 3 << 61
}

/// The note of a duplicate destination's read of row `k`
/// (`Globals::objrows_dup`).
pub fn row_dup_note(k: u64) -> u64 {
    k | 1 << 62
}

impl Globals {
    /// `write_action` looks a named destination or thread up only to make
    /// it if it does not exist (`get_obj`; the action names it, not its
    /// object): `true` just before, for its one `avl_find_obj`, `false`
    /// after (a flag the lookup did not take would mark another; so does
    /// a restore and a new job: `restore`, `reset`).
    pub fn objrows_exist(&mut self, b: bool) {
        with(|s| s.exist_only = b);
    }

    /// A duplicate destination's check begins: it looks the destination
    /// up and reads whether its row's `obj_dest_ptr` is null
    /// (changes/objexist.ch: `\pdfdest` as it is scanned, `do_dest`).
    pub fn objrows_mark(&mut self) {
        with(|s| s.dest_mark = s.taken + s.objs.len() as u64);
    }

    /// ... and that is all it observed: whether the key exists and whether
    /// its row's `obj_dest_ptr` is null (a duplicate is ignored with a
    /// warning that names it by its name or number, never its object's).
    /// Its notes since `objrows_mark` become the notes that say so
    /// (`avl_dup_note`, `row_dup_note`), which the convergence test counts
    /// as touches only where the two states answer differently
    /// (`crate::objrows::dup_touches`).
    pub fn objrows_dup(&mut self) {
        with(|s| {
            let Some(from) = s.dest_mark.checked_sub(s.taken) else {
                return;
            };
            for n in s.objs.iter_mut().skip(from as usize) {
                *n = match *n {
                    // `avl_note` (not exist-only, not `POOL_BREAK`)
                    v if v >> 62 == 2 => avl_dup_note(v & !(3 << 62)),
                    // a row
                    v if v >> 62 == 0 => row_dup_note(v),
                    v => v,
                };
            }
        });
    }
}

fn set_obj_below(g: &Globals) {
    let n = g.sys_obj_ptr.max(g.obj_ptr).max(0) as usize + 1;
    OBJ_BELOW.with(|b| b.set(n));
}

thread_local! {
    static ST: RefCell<St> = RefCell::new(St::default());
}

fn with<R>(f: impl FnOnce(&mut St) -> R) -> R {
    ST.with(|s| f(&mut s.borrow_mut()))
}

/// A new job in this thread (`crate::pdftex::reset_state`).
pub fn reset() {
    with(|s| *s = St::default());
    crate::auxread::reset();
    OBJ_BELOW.with(|b| b.set(0));
}

/// This state's line record, for a checkpoint (or the record of a run's
/// end, or of a convergence point, which become checkpoints' records too):
/// the journal's entries since the last checkpoint go into it.
pub fn record(g: &Globals) -> Rec {
    let marks = marks(g);
    set_obj_below(g);
    with(|s| Rec {
        here: {
            s.taken += s.events.len() as u64;
            std::mem::take(&mut s.events)
        },
        marks,
        taints: s.taints.clone(),
        objs: {
            s.taken += s.objs.len() as u64;
            sorted_distinct(std::mem::take(&mut s.objs))
        },
        regs: Default::default(),
        names: Vec::new(),
        outs: Vec::new(),
        gens: Vec::new(),
        gen: 0,
    })
    .with_names(g)
}

impl Rec {
    /// `record`'s AUX-SHIFT journal (`crate::auxread::take`).
    fn with_names(mut self, g: &Globals) -> Rec {
        let (names, outs, start, gen) = crate::auxread::take();
        g.host.ax.forget();
        self.names = names;
        self.outs = outs;
        self.gens = vec![start];
        self.gen = gen;
        self
    }
}

/// The newest checkpoint was dropped as if never taken
/// (`Globals::drop_checkpoint`): the journal entries `record` took for it
/// go back in front of those made since.
pub fn unrecord(mut here: Vec<LineRead>, mut objs: Vec<u64>, aux: (Vec<u64>, Vec<u64>, u64)) {
    crate::auxread::put_back(aux.0, aux.1, aux.2);
    with(|s| {
        s.taken -= here.len() as u64;
        here.append(&mut s.events);
        s.events = here;
        s.taken -= objs.len() as u64;
        objs.append(&mut s.objs);
        s.objs = objs;
    })
}

/// For BOX-MEMO (src/boxmemo.rs): the journal entries made so far, the
/// live taints, and whether a definition is confining reads. A recorded
/// call whose run changes any of them is not replayed (a replay would mark
/// no list), but for a span whose new entries are all reads of its own
/// file's lines ([`journal_since`]): its replay makes them again
/// ([`journal_push`]).
pub fn journal_mark() -> (u64, Vec<(i32, i32)>, bool) {
    with(|s| {
        (
            s.taken + s.events.len() as u64,
            s.taints.iter().map(|t| (t.head, t.first)).collect(),
            s.confine || !s.def_reads.is_empty(),
        )
    })
}

/// For BOX-MEMO's spans (docs/design/engine-v2/BOX-MEMO.md §19.4): the
/// journal entries made since `mark` (a [`journal_mark`]'s count), when no
/// checkpoint's record has taken any of them since.
pub fn journal_since(mark: u64) -> Option<Vec<LineRead>> {
    with(|s| {
        let from = mark.checked_sub(s.taken)? as usize;
        s.events.get(from..).map(<[LineRead]>::to_vec)
    })
}

/// A span's replay makes the journal entries its normal path made.
pub fn journal_push(r: LineRead) {
    with(|s| s.events.push(r));
}

/// Put a checkpoint's line record back: nothing has been read since it.
pub fn restore(g: &mut Globals, r: &Rec) {
    set_obj_below(g);
    with(|s| {
        s.events.clear();
        s.objs.clear();
        s.taints = r.taints.clone();
        s.confine = false;
        s.def_reads.clear();
        s.exist_only = false;
        s.dest_mark = u64::MAX;
    });
    (g.ls_taints, g.ls_taint_bits) = taint_state(&r.taints);
    g.ls_the_def = false;
    g.ls_def_reads = false;
    crate::auxread::restore(g, r.gen);
}

/// The bit of [`Globals::ls_taint_bits`] for token-list location `p`.
#[inline(always)]
pub fn taint_bit(p: i32) -> i32 {
    1 << ((p as u32).wrapping_mul(0x9e37_79b1) >> 27)
}

/// `ls_taints` and `ls_taint_bits` for `taints`: their number, and the
/// bits of their heads and first tokens. A hook whose list's bit is clear
/// has no taint to look for and stays out of the thread-local (lane
/// COLD-FIRST: `ls_use` looked through the taints at every macro call while
/// LaTeX's `\@currenvline` is tainted, which is always, and `ls_free` at
/// every list freed). The bits are derived from the taints, which the host
/// record holds, so the convergence test does not compare them
/// (`iso::scalar_covered`).
pub fn taint_state(taints: &[Taint]) -> (i32, i32) {
    let bits = taints
        .iter()
        .fold(0, |b, t| b | taint_bit(t.head) | taint_bit(t.first));
    (taints.len() as i32, bits)
}

/// The largest line number the state holds without a file:
/// `pack_begin_line`, and the lines of conditionals nested deeper than
/// `ls_cond_size` (absolute values: a negative line is an alignment's).
pub fn marks(g: &Globals) -> i32 {
    let mut m = g.pack_begin_line.unsigned_abs();
    let d = g.ls_cond_depth;
    let size = ls_cond_size(g);
    if d > size {
        // the current conditional's line and those the nodes keep, from
        // the top (node j holds conditional d-1-j's)
        m = m.max(g.if_line.unsigned_abs());
        let mut p = g.cond_ptr;
        let mut k = d - 1;
        while p > 0 && k > size {
            let (Some(w), Some(l)) = (g.mem.get(p as usize), g.mem.get(p as usize + 1)) else {
                return i32::MAX;
            };
            m = m.max(l.int().unsigned_abs());
            p = w.hh_rh();
            k -= 1;
        }
    }
    m.min(i32::MAX as u32) as i32
}

/// Whether `marks` reads `mem` (conditionals deeper than their tags).
pub fn marks_read_mem(g: &Globals) -> bool {
    g.ls_cond_depth > ls_cond_size(g)
}

fn ls_cond_size(g: &Globals) -> i32 {
    g.ls_cond_tag.len() as i32 - 1
}

// ---------------------------------------------------------------------------
// the shift of one edit

/// One edited file's line shift (line numbers as the old file has them):
/// lines from `after` on moved by `delta`; lines before `first` did not
/// move; the lines between hold the edit.
/// `tags`: the SyncTeX tags of every opening of the edited file so far
/// ([`Shift::with_tags`]; changes/lineshift.ch's `ls_tag_file`), which say
/// which lines are the file's: a level's, group's or conditional's line is
/// the file of the tag it was begun under, even once that opening is closed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shift {
    pub path: String,
    /// The edited file's other names: files whose edit was this one's
    /// (`Pending::same_edit`) -- one file under two names, or two files
    /// that are byte for byte the same and were edited the same way. Their
    /// openings are this shift's as `path`'s are.
    pub others: Vec<String>,
    pub delta: i32,
    pub first: i32,
    pub after: i32,
    pub tags: Vec<i32>,
    /// [`Shift::relocate`] moves only the held lines, no input
    /// level's: the correction a READ-REVALIDATE restart point owes, where
    /// every stream on the edited file is still before the edit (#1896).
    pub held_only: bool,
}

/// A [`Shift`] whose lines before the edit are not counted yet: the edit
/// (`Session::changes`) and the file as it is now, whose bytes before the
/// edit are the old ones.
#[derive(Clone, Debug)]
pub struct Pending {
    pub path: String,
    /// The other names (`Shift::others`, `Pending::absorb`).
    others: Vec<String>,
    delta: i32,
    /// Where the count of the lines before the edit stops (see `of`).
    s: usize,
    /// Line ends in the edited bytes (old), from `s` on.
    mid: i64,
    /// The edit ends where a line starts.
    at_start: bool,
    /// Byte `s` of the old file is a line end.
    s_ends: bool,
    new: std::sync::Arc<Vec<u8>>,
}

impl Pending {
    /// Whether `o` is the same edit: the same bytes changed the same way,
    /// so that the lines it moves are this one's (`resolve` reads only the
    /// new bytes before the edit and a level's count there). Two names of
    /// one file (a link, a case variant) give the same edit; two files that
    /// are byte for byte the same may too. Either way one shift serves
    /// both, with both names (`absorb`).
    pub fn same_edit(&self, o: &Pending) -> bool {
        (self.delta, self.s, self.mid, self.at_start, self.s_ends)
            == (o.delta, o.s, o.mid, o.at_start, o.s_ends)
            && (std::sync::Arc::ptr_eq(&self.new, &o.new) || *self.new == *o.new)
    }

    /// Take `o` (the same edit, `same_edit`) in: its names become this
    /// shift's too.
    pub fn absorb(&mut self, o: Pending) {
        for n in std::iter::once(o.path).chain(o.others) {
            if n != self.path && !self.others.contains(&n) {
                self.others.push(n);
            }
        }
    }

    /// Every name of the edited file.
    pub fn names(&self) -> impl Iterator<Item = &str> + Clone {
        std::iter::once(self.path.as_str()).chain(self.others.iter().map(|s| s.as_str()))
    }

    /// The shift, given that TeX's line at byte `at` of the file (just past
    /// a line end, before the edit) is `line`: what a level reading it has
    /// counted there ((0, 0): the file's start).
    pub fn resolve(self, line: i64, at: usize) -> Shift {
        // the line ends before byte `s`
        let before = if at <= self.s {
            line + line_ends(&self.new, at, self.s) as i64
        } else if at == self.s + 1 {
            // (byte `s` is a line end or not by the old byte after it)
            line - self.s_ends as i64
        } else {
            line - line_ends(&self.new, self.s, at) as i64
        };
        Shift {
            path: self.path,
            others: self.others,
            delta: self.delta,
            first: clamp(1 + before),
            // the first line that starts at or after the edit's end
            after: clamp(1 + before + self.mid + if self.at_start { 0 } else { 1 }),
            tags: vec![],
            held_only: false,
        }
    }
}

/// The line count and the byte offset where input level `j` of `g` (just
/// restored to checkpoint `rec`) reads the file named one of `names`: (0,
/// 0) when no level does.
pub fn level_at<'a>(
    g: &Globals,
    rec: &crate::checkpoint::ExtRecord,
    names: impl Iterator<Item = &'a str> + Clone,
) -> (i64, usize) {
    for j in (1..=g.in_open.max(0)).rev() {
        if !level_file(g, j).is_some_and(|p| names.clone().any(|n| same_path(p, n))) {
            continue;
        }
        // the record's files: term_in, term_out, pool_file, log_file, then
        // input_file[1..] (`Globals::visit_files`)
        if let Some(crate::system::Stream::In { offset, .. }) =
            rec.files.get(3 + j as usize).map(|f| &f.stream)
        {
            return (level_line(g, j) as i64, *offset as usize);
        }
    }
    (0, 0)
}

/// Line ends in `b[lo..hi]` as `read_tex_line` counts them: a LF, a CR not
/// followed by a LF (the next byte looked at even past `hi`), a CR LF once.
pub fn line_ends(b: &[u8], lo: usize, hi: usize) -> usize {
    let hi = hi.min(b.len());
    if lo >= hi {
        return 0;
    }
    let s = &b[lo..hi];
    let lf = s.iter().filter(|&&c| c == b'\n').count();
    if !s.contains(&b'\r') {
        return lf;
    }
    let cr_alone = (lo..hi)
        .filter(|&i| b[i] == b'\r' && b.get(i + 1) != Some(&b'\n'))
        .count();
    lf + cr_alone
}

fn clamp(x: i64) -> i32 {
    x.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

impl Shift {
    /// Every name of the edited file (`others`).
    pub fn names(&self) -> impl Iterator<Item = &str> + Clone {
        std::iter::once(self.path.as_str()).chain(self.others.iter().map(|s| s.as_str()))
    }

    /// The shift of `old` → `new`, whose bytes differ only in
    /// `prefix..old_end` (old) and `prefix..new_end` (new); `None` when the
    /// edit moves no line.
    pub fn of(
        path: &str,
        old: &[u8],
        new: &[u8],
        prefix: usize,
        old_end: usize,
        new_end: usize,
    ) -> Option<Shift> {
        let new = std::sync::Arc::new(new.to_vec());
        Some(Shift::pending(path, old, &new, prefix, old_end, new_end)?.resolve(0, 0))
    }

    /// [`Shift::of`] without counting the lines before the edit, which
    /// [`Pending::resolve`] counts from a place in the file whose line TeX
    /// knows (a 1,000-page source is 2-4 MB; the restart point is a page
    /// or less before the edit).
    pub fn pending(
        path: &str,
        old: &[u8],
        new: &std::sync::Arc<Vec<u8>>,
        prefix: usize,
        old_end: usize,
        new_end: usize,
    ) -> Option<Pending> {
        if old_end > old.len() || new_end > new.len() || prefix > old_end.min(new_end) {
            return None;
        }
        // A CR at prefix-1 is a line end or not by the byte after it, which
        // the edit may change: count from there. Every line end before it,
        // and every one from the edit's end on, is the same in both files.
        let s = prefix.saturating_sub(1);
        let delta = line_ends(new, s, new_end) as i64 - line_ends(old, s, old_end) as i64;
        if delta == 0 {
            return None;
        }
        Some(Pending {
            path: path.to_string(),
            others: vec![],
            delta: clamp(delta),
            s,
            mid: line_ends(old, s, old_end) as i64,
            at_start: old_end == 0 || line_ends(old, old_end - 1, old_end) == 1,
            s_ends: line_ends(old, s, s + 1) == 1,
            new: new.clone(),
        })
    }

    /// Whether `r` may be a line this shift moved: a line of the edited
    /// file (one of `tags`), or of a file TeX does not know, at or after
    /// `first`.
    pub fn moves(&self, r: &LineRead) -> bool {
        r.line != 0
            && r.line.unsigned_abs() as i64 >= self.first as i64
            && (!r.known || self.tags.contains(&r.tag))
    }

    /// This shift with `tags` set from the state `g`: every tag given to an
    /// opening of the edited file (`ls_tag_file`). `Err` when the tags have
    /// run past what `ls_tag_file` keeps.
    pub fn with_tags(&self, g: &Globals) -> Result<Shift, String> {
        let n = g.synctex_tag_counter.max(0);
        let size = g.ls_tag_file.len() as i32 - 1;
        if n > size {
            return Err(format!(
                "{n} files opened: their tags are not all kept ({size})"
            ));
        }
        let mut tags = vec![];
        for t in 1..=n {
            let s = g.ls_tag_file[t as usize];
            if s > 0 && s < g.str_ptr {
                let name = String::from_utf8_lossy(&g.str_bytes(s)).into_owned();
                if self.names().any(|n| same_path(&name, n)) {
                    tags.push(t);
                }
            }
        }
        Ok(Shift {
            tags,
            ..self.clone()
        })
    }

    /// Whether a checkpoint with this line record holds a line of no known
    /// file that this shift may have moved, or a marked list that may: then
    /// restoring it cannot give the new numbering.
    pub fn dirty(&self, r: &Rec) -> bool {
        self.dirty_in(r.marks, &r.taints)
    }

    /// [`dirty`](Self::dirty) of a checkpoint with these marks and taints.
    pub fn dirty_in(&self, marks: i32, taints: &[Taint]) -> bool {
        marks as i64 >= self.first as i64
            || taints
                .iter()
                .any(|t| t.reads.iter().any(|x| self.moves(x)))
    }

    /// Correct a restored state of the old run's (taken at or after the
    /// convergence point) to the new numbering. Every file level that
    /// reads the edited file is past the edit (the convergence test saw it
    /// there, and the old run read nothing of a changed file again), so its
    /// line moves by `delta`; so does every open level's, group's and
    /// conditional's line of that file from `after` on.
    ///
    /// A `held_only` shift moves the held lines alone, no input level's: a
    /// READ-REVALIDATE restart point owes that (`incr::held_shifts`). Every
    /// stream on the edited file there is still before the edit
    /// (`revalidate::streams_before_edits`), so its line is the same in both
    /// numberings, while an earlier opening of the file, read past the edit
    /// in the window the comparison held over, left lines in the state that
    /// the edit moved (#1896: the group a chapter's first reading began,
    /// below a newline typed earlier in the chapter).
    pub fn relocate(&self, g: &mut Globals) {
        let d = self.delta;
        let tags = &self.tags;
        for j in (1..=g.in_open.max(0)).filter(|_| !self.held_only) {
            if level_file(g, j).is_none() || !level_tag(g, j).is_some_and(|t| tags.contains(&t)) {
                continue;
            }
            if j == g.in_open {
                g.line += d;
            } else if let Some(&x) = g.line_stack.get(j as usize) {
                // line_stack[j+1] is element j
                g.line_stack[j as usize] = x + d;
            }
        }
        if tags.is_empty() {
            return;
        }
        let moved = |tag: i32, v: i32| -> Option<i32> {
            (tags.contains(&tag) && v.unsigned_abs() as i64 >= self.after as i64)
                .then(|| shifted(v, d))
        };
        // the semantic levels
        let np = g.nest_ptr.max(0);
        for k in 0..np {
            let t = g.ls_nest_tag.get(k as usize).copied().unwrap_or(-1);
            let v = g.nest[k as usize].ml_field;
            if let Some(v) = moved(t, v) {
                g.nest[k as usize].ml_field = v;
            }
        }
        let t = g.ls_nest_tag.get(np as usize).copied().unwrap_or(-1);
        if let Some(v) = moved(t, g.cur_list.ml_field) {
            g.cur_list.ml_field = v;
        }
        // e-TeX's group lines, saved below each boundary
        if g.eTeX_mode == 1 {
            let mut b = g.cur_boundary;
            let mut lvl = g.cur_level;
            let mut steps = 0;
            while b > 0 && steps < 1 << 16 {
                let t = g.ls_grp_tag.get(lvl.max(0) as usize).copied().unwrap_or(-1);
                let v = g.save_stack[b as usize - 1].int();
                if let Some(v) = moved(t, v) {
                    g.save_stack[b as usize - 1].set_int(v);
                }
                b = g.save_stack[b as usize].hh_rh();
                lvl -= 1;
                steps += 1;
            }
        }
        // the conditionals: the current one's, then those the nodes keep
        // (node j from the top holds conditional depth-1-j's)
        let depth = g.ls_cond_depth;
        let tag = |g: &Globals, k: i32| -> i32 {
            if k >= 1 && k <= ls_cond_size(g) {
                g.ls_cond_tag[k as usize]
            } else {
                -1
            }
        };
        if let Some(v) = moved(tag(g, depth), g.if_line) {
            g.if_line = v;
        }
        let mut p = g.cond_ptr;
        let mut k = depth - 1;
        while p > 0 && k >= 1 {
            let t = tag(g, k);
            let v = g.mem[p as usize + 1].int();
            if let Some(v) = moved(t, v) {
                g.mem[p as usize + 1].set_int(v);
            }
            p = g.mem[p as usize].hh_rh();
            k -= 1;
        }
    }
}

/// A line `v` moved by `d` (a negative line is an alignment's: its
/// absolute value moves).
pub fn shifted(v: i32, d: i32) -> i32 {
    if v < 0 {
        v - d
    } else {
        v + d
    }
}

/// The same file named two ways (`./a.tex`, `a.tex`, its absolute name): the
/// names resolved against the working directory the run opens files from,
/// links followed where the file exists (cached per name).
pub fn same_path(a: &str, b: &str) -> bool {
    a == b || canonical(a) == canonical(b)
}

thread_local! {
    /// `canonical`'s answers, until `forget_paths`.
    static CANONICAL: RefCell<std::collections::HashMap<String, std::path::PathBuf>> =
        RefCell::new(std::collections::HashMap::new());
}

/// Forget every name's resolution (`same_path`): a compile resolves names
/// afresh, since a link may have become a directory, or the working
/// directory another job's, since the last.
pub fn forget_paths() {
    CANONICAL.with(|c| c.borrow_mut().clear());
}

fn canonical(p: &str) -> std::path::PathBuf {
    use CANONICAL as CACHE;
    if let Some(c) = CACHE.with(|c| c.borrow().get(p).cloned()) {
        return c;
    }
    let path = std::path::Path::new(p);
    let c = std::fs::canonicalize(path).unwrap_or_else(|_| {
        // (a name that does not resolve: its lexical form, made absolute)
        let abs = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir().unwrap_or_default().join(path)
        };
        let mut out = std::path::PathBuf::new();
        for c in abs.components() {
            match c {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    out.pop();
                }
                c => out.push(c),
            }
        }
        out
    });
    CACHE.with(|m| m.borrow_mut().insert(p.to_string(), c.clone()));
    c
}

/// The source file input level `j` (1..=`in_open`) reads, as the run
/// opened it: `None` for a level that is not a file's (`\scantokens`, the
/// terminal, `\read`), which `begin_file_reading` marks with no full name.
pub fn level_file(g: &Globals, j: i32) -> Option<&str> {
    if j < 1 || j > g.in_open {
        return None;
    }
    if g.full_source_filename_stack
        .get(j as usize)
        .copied()
        .unwrap_or(0)
        == 0
    {
        return None;
    }
    g.input_file
        .get(j as usize - 1)
        .and_then(|f| f.opened_path())
}

/// The SyncTeX tag of input level `j`: its record's (the current one, or
/// the input stack's that is not a token list and has that index).
fn level_tag(g: &Globals, j: i32) -> Option<i32> {
    const TOKEN_LIST: i32 = 0;
    let is = |r: &crate::generated::types::in_state_record| {
        r.state_field != TOKEN_LIST && r.index_field == j
    };
    if is(&g.cur_input) {
        return Some(g.cur_input.synctex_tag_field);
    }
    (0..g.input_ptr.max(0) as usize)
        .rev()
        .filter_map(|k| g.input_stack.get(k))
        .find(|r| is(r))
        .map(|r| r.synctex_tag_field)
}

/// Level `j`'s line now.
fn level_line(g: &Globals, j: i32) -> i32 {
    if j == g.in_open {
        g.line
    } else {
        g.line_stack.get(j as usize).copied().unwrap_or(0)
    }
}

fn level_read(g: &Globals, j: i32) -> LineRead {
    LineRead {
        tag: if level_file(g, j).is_some() {
            level_tag(g, j).unwrap_or(0)
        } else {
            0
        },
        known: true,
        line: level_line(g, j),
    }
}

// ---------------------------------------------------------------------------
// the convergence test's view of the state

/// The shifts a convergence test allows, in order: those the old
/// checkpoint still owes (`incr::Reloc`: it is stored as an earlier run
/// numbered its lines, and corrected only when restored), then the edit's;
/// each with its tags ([`Shift::with_tags`]).
#[derive(Clone, Debug, Default)]
pub struct Active {
    stages: Vec<Shift>,
}

impl Active {
    pub fn new(shifts: &[Shift]) -> Active {
        Active {
            stages: shifts.to_vec(),
        }
    }

    /// The new numbering of a line `o` of the file whose opening had
    /// SyncTeX tag `tag`: each shift of that file moves it from its `after`
    /// on.
    pub fn held(&self, tag: i32, o: i32) -> i32 {
        let mut v = o;
        for s in &self.stages {
            if s.tags.contains(&tag) && v.unsigned_abs() as i64 >= s.after as i64 {
                v = shifted(v, s.delta);
            }
        }
        v
    }

    /// The shift of input level `j`'s line: every shift of the file it
    /// reads.
    fn level(&self, g: &Globals, j: i32) -> i64 {
        if level_file(g, j).is_none() {
            return 0;
        }
        level_tag(g, j).map_or(0, |t| self.level_of(t))
    }

    /// The shift of the line of an input level with SyncTeX tag `t`.
    pub fn level_of(&self, t: i32) -> i64 {
        self.stages
            .iter()
            .filter(|s| !s.held_only && s.tags.contains(&t))
            .map(|s| s.delta as i64)
            .sum()
    }

    /// Whether no line moves.
    pub fn is_empty(&self) -> bool {
        self.stages.is_empty()
    }
}

thread_local! {
    /// The shifts the convergence test in progress allows (`Obs::test`).
    static ACTIVE: RefCell<Active> = RefCell::new(Active::default());
}

/// Run `f` with `a` allowed by [`shifted_word`] and [`held_ok`].
pub fn with_active<R>(a: Active, f: impl FnOnce() -> R) -> R {
    ACTIVE.with(|x| *x.borrow_mut() = a);
    let r = f();
    ACTIVE.with(|x| *x.borrow_mut() = Active::default());
    r
}

/// Whether a line the old state holds as `o` and the new one as `n` is the
/// same line: `n` is `o` in the new numbering (for a line of an edited file,
/// its reading level's SyncTeX tag `tag`, from the shift's `after` on: moved
/// by δ, which it must be then; any other line: equal).
pub fn held_ok(tag: i32, o: i32, n: i32) -> bool {
    ACTIVE.with(|a| n == a.borrow().held(tag, o))
}

/// Whether a differing word of the live state (`new`) and the old run's
/// (`old`) holds only line numbers that differ as the shift says: `line`
/// and `line_stack` elements (dead above `in_open`: `begin_file_reading`
/// sets `line_stack[index]` before `end_file_reading` reads it, tex.web
/// §328-§329) by the shift of the file they count, `if_line` by
/// [`held_ok`].
pub fn shifted_word(
    g: &Globals,
    w: &crate::statediff::WordDiff,
    layout: &[crate::statediff::ScalarSlot],
) -> bool {
    ACTIVE.with(|a| {
        let a = a.borrow();
        if a.stages.is_empty() {
            return false;
        }
        let i32s = |x: u64| [x as u32 as i32, (x >> 32) as u32 as i32];
        if w.region == "line_stack" {
            let (o, n) = (i32s(w.old), i32s(w.new));
            for k in 0..2 {
                if o[k] == n[k] {
                    continue;
                }
                // element e is Pascal's line_stack[e+1]: level e's line
                let e = (w.index + k) as i32;
                if e >= g.in_open {
                    continue;
                }
                if n[k] as i64 != o[k] as i64 + a.level(g, e) {
                    return false;
                }
            }
            return true;
        }
        if w.region != "(scalars)" {
            return false;
        }
        // every scalar slot in the word: only `line` and `if_line` may
        // differ
        let (wo, wn) = (w.old.to_le_bytes(), w.new.to_le_bytes());
        let base = w.index & !7;
        for s in layout {
            if s.off + s.size <= base || s.off >= base + 8 {
                continue;
            }
            let lo = s.off.max(base) - base;
            let hi = (s.off + s.size).min(base + 8) - base;
            if wo[lo..hi] == wn[lo..hi] {
                continue;
            }
            if s.size != 4 || s.off < base || s.off + 4 > base + 8 {
                return false;
            }
            let (o, n) = (
                i32::from_le_bytes(wo[lo..hi].try_into().unwrap()),
                i32::from_le_bytes(wn[lo..hi].try_into().unwrap()),
            );
            let ok = match s.name {
                "line" => n as i64 == o as i64 + a.level(g, g.in_open),
                "if_line" => {
                    let k = g.ls_cond_depth;
                    let tag = if k >= 1 && k <= ls_cond_size(g) {
                        g.ls_cond_tag[k as usize]
                    } else {
                        -1
                    };
                    n == a.held(tag, o)
                }
                _ => false,
            };
            if !ok {
                return false;
            }
        }
        true
    })
}

// ---------------------------------------------------------------------------
// the hooks (changes/lineshift.ch)

impl Globals {
    /// `\inputlineno` was read (`cur_val:=line`).
    pub fn ls_line_read(&mut self) {
        let r = level_read(self, self.in_open);
        let confined = with(|s| {
            if std::mem::take(&mut s.confine) {
                s.def_reads.push(r);
                true
            } else {
                s.events.push(r);
                false
            }
        });
        if confined {
            self.ls_def_reads = true;
        }
    }

    /// `scan_toks`'s `\the` is about to call `the_toks`; `d`: in the body
    /// of a definition.
    #[inline(always)]
    pub fn ls_the_begin(&mut self, d: bool) {
        self.ls_the_def = d;
    }

    /// `the_toks` starts: whether it is `scan_toks`'s `\the` in the body of
    /// a definition (and no `the_toks` nested inside it).
    #[inline(always)]
    pub fn ls_the_take(&mut self) -> bool {
        std::mem::replace(&mut self.ls_the_def, false)
    }

    /// That `the_toks` has its token: `\inputlineno` itself, read next by
    /// its `scan_something_internal` and printed into the definition (or a
    /// sparse `\count`, `crate::regshift`).
    pub fn ls_the_direct(&mut self) {
        use crate::generated::consts::{input_line_no_code, last_item};
        if self.cur_cmd == last_item && self.cur_chr == input_line_no_code {
            with(|s| s.confine = true);
        }
        self.rs_the_direct();
    }

    /// `scan_toks` is done; `d`: a definition, whose list is `def_ref`.
    pub fn ls_toks_done(&mut self, d: bool) {
        self.rs_toks_done(d);
        let reads = with(|s| {
            s.confine = false;
            std::mem::take(&mut s.def_reads)
        });
        self.ls_def_reads = false;
        if reads.is_empty() {
            return;
        }
        if !d {
            // (cannot happen: only a definition confines a read)
            with(|s| s.events.extend(reads));
            return;
        }
        let head = self.def_ref;
        let first = self.mem.get(head as usize).map_or(0, |w| w.hh_rh());
        (self.ls_taints, self.ls_taint_bits) = with(|s| {
            s.taints.push(Taint { head, first, reads });
            taint_state(&s.taints)
        });
    }

    /// Token list `p` (its reference count) is expanded or compared.
    #[inline(always)]
    pub fn ls_use(&mut self, p: i32) {
        if self.ls_taints != 0 && self.ls_taint_bits & taint_bit(p) != 0 {
            self.ls_use_slow(p, false);
        }
        if self.host.rs.n != 0 && self.host.rs.has(p) {
            self.rs_use_slow(p, false);
        }
    }

    /// `\ifx` compares list `p` (its reference count) with another:
    /// `ls_use` for the line journal; REG-SHIFT decides by the answer
    /// (`rs_ifx`).
    #[inline(always)]
    pub fn ls_use_ifx(&mut self, p: i32) {
        if self.ls_taints != 0 && self.ls_taint_bits & taint_bit(p) != 0 {
            self.ls_use_slow(p, false);
        }
        if self.host.rs.n != 0 && self.host.rs.has(p) {
            self.rs_use_slow(p, true);
        }
    }

    /// `show_token_list(p)`: `p` a list's first token (or its head). While
    /// a definition holding confined reads is being scanned, any list shown
    /// may be its unfinished body (`runaway`, tex.web §306): its reads are
    /// journalled.
    #[inline(always)]
    pub fn ls_show(&mut self, p: i32) {
        if self.ls_def_reads {
            with(|s| {
                let r = s.def_reads.clone();
                s.events.extend(r)
            });
        }
        if self.ls_taints != 0 && self.ls_taint_bits & taint_bit(p) != 0 {
            self.ls_use_slow(p, true);
        }
        if self.host.rs.n != 0 && self.host.rs.has(p) {
            self.rs_show_slow(p);
        }
    }

    #[inline(never)]
    fn ls_use_slow(&mut self, p: i32, first_too: bool) {
        if p <= 0 {
            return;
        }
        let used = with(|s| {
            let mut used = false;
            for t in &s.taints {
                if t.head == p || (first_too && t.first == p) {
                    s.events.extend(t.reads.iter().cloned());
                    used = true;
                }
            }
            used
        });
        // a recording intrinsic would replay the use without these hooks
        if used && self.intr_rec_on {
            self.flashtex_intr_abort(0);
        }
    }

    /// Token list `p` (its reference count) is freed.
    #[inline(always)]
    pub fn ls_free(&mut self, p: i32) {
        if self.ls_taints != 0 && self.ls_taint_bits & taint_bit(p) != 0 {
            self.ls_free_slow(p);
        }
        if self.host.rs.n != 0 && self.host.rs.has(p) {
            self.rs_free_slow(p);
        }
    }

    #[inline(never)]
    fn ls_free_slow(&mut self, p: i32) {
        (self.ls_taints, self.ls_taint_bits) = with(|s| {
            s.taints.retain(|t| t.head != p);
            taint_state(&s.taints)
        });
    }

    /// File level `j`'s line is printed.
    pub fn ls_print_level(&mut self, j: i32) {
        self.midline_note_shown(j);
        self.dorm_note_shown();
        let r = level_read(self, j);
        with(|s| s.events.push(r));
    }

    /// A line number `v` of a file TeX does not know is printed.
    pub fn ls_print_unknown(&mut self, v: i32) {
        if v != 0 {
            with(|s| {
                s.events.push(LineRead {
                    tag: 0,
                    known: false,
                    line: v,
                })
            });
        }
    }

    /// A box report prints `pack_begin_line` (when not 0) and `line`.
    ///
    /// `pack_begin_line`, when not 0, is a copy `line_break` or `fin_align`
    /// made of a semantic level's `mode_line`, and `ls_pack_tag` that
    /// level's file (changes/lineshift.ch). A state where it may hold a
    /// moved line is never restored after a convergence (`Rec::marks`), so
    /// the copy is never older than the line it copied.
    pub fn ls_box_lines(&mut self) {
        let v = self.pack_begin_line;
        match self.ls_pack_tag {
            t if v != 0 && t >= 0 => {
                with(|s| {
                    s.events.push(LineRead {
                        tag: t,
                        known: true,
                        line: v,
                    })
                });
            }
            _ => self.ls_print_unknown(v),
        }
        let j = self.in_open;
        self.ls_print_level(j);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `sorted_distinct` is `sort_unstable` then `dedup`: for short
    /// journals, for long ones of rows (many times each, the bitmap's case)
    /// and key hashes, of keys alone, and of rows too far apart to map.
    #[test]
    fn a_records_notes_are_sorted_without_repeats() {
        let mut x = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        for n in [0usize, 1, 100, 1023, 1024, 4096, 99_000] {
            for (rows_in, spread) in [(15, 1), (0, 1), (16, 1), (16, 1 << 40)] {
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    let r = next();
                    // (about one distinct row in six, as on Infinite Descent)
                    let k = r % (n as u64 / 6 + 1);
                    v.push(if r >> 60 < rows_in {
                        k * spread
                    } else {
                        avl_note(k.wrapping_mul(0x9E37_79B9))
                    });
                }
                let mut want = v.clone();
                want.sort_unstable();
                want.dedup();
                assert_eq!(
                    sorted_distinct(v),
                    want,
                    "{n} notes, {rows_in}/16 rows, spread {spread}"
                );
            }
        }
    }

    #[test]
    fn line_ends_count_as_tex_reads_lines() {
        assert_eq!(line_ends(b"a\nb\r\nc\rd", 0, 8), 3);
        // a CR LF split by the range's end: the CR is not a line end
        assert_eq!(line_ends(b"a\r\nb", 0, 2), 0);
        assert_eq!(line_ends(b"a\r\nb", 0, 3), 1);
        assert_eq!(line_ends(b"a\rb", 0, 2), 1);
    }

    #[test]
    fn shift_of_edits() {
        // a space becomes a line break in line 2: line 2 holds the edit,
        // line 3 on moved by one
        let old = b"x\nfoo bar\nbaz\n";
        let new = b"x\nfoo\nbar\nbaz\n";
        let s = Shift::of("f", old, new, 5, 6, 6).unwrap();
        assert_eq!((s.delta, s.first, s.after), (1, 2, 3));
        // a blank line (paragraph split)
        let new2 = b"x\nfoo\n\nbar\nbaz\n";
        let s = Shift::of("f", old, new2, 5, 6, 7).unwrap();
        assert_eq!(s.delta, 2);
        // a letter: no shift
        assert!(Shift::of("f", old, b"x\nfoO bar\nbaz\n", 4, 5, 5).is_none());
        // a join (line break becomes a space): line 3 of the old file holds
        // it, line 4 moved back
        let s = Shift::of("f", new, old, 5, 6, 6).unwrap();
        assert_eq!((s.delta, s.first, s.after), (-1, 2, 3));
        // a line inserted between lines: the next line starts at the
        // edit's end and moves whole
        let s = Shift::of("f", b"a\nb\n", b"a\nx\nb\n", 2, 2, 4).unwrap();
        assert_eq!((s.delta, s.first, s.after), (1, 1, 2));
        // CR LF: typing an LF after a CR changes nothing
        assert!(Shift::of("f", b"a\rb", b"a\r\nb", 2, 2, 3).is_none());
        // ... a CR typed before an LF neither
        assert!(Shift::of("f", b"a\nb", b"a\r\nb", 1, 1, 2).is_none());
    }

    #[test]
    fn pending_shifts_count_from_any_line_start() {
        // every line start up to the edit gives what a count from the file's
        // start gives, CR, LF and CR LF alike, an edit after a CR included
        let old: &[u8] = b"a\nb\r\nc\rd e f\ng\r\nh\n";
        for (prefix, old_end, ins) in [(9, 10, &b"\n"[..]), (7, 7, b"\n\n"), (8, 8, b"\n")] {
            let mut new = old[..prefix].to_vec();
            new.extend_from_slice(ins);
            new.extend_from_slice(&old[old_end..]);
            let new_end = prefix + ins.len();
            let whole = Shift::of("f", old, &new, prefix, old_end, new_end).unwrap();
            let arc = std::sync::Arc::new(new.clone());
            for x in 0..=prefix {
                let starts = x == 0 || line_ends(old, x - 1, x) == 1;
                if !starts {
                    continue;
                }
                let line = line_ends(old, 0, x) as i64;
                let p = Shift::pending("f", old, &arc, prefix, old_end, new_end).unwrap();
                assert_eq!(
                    p.resolve(line, x),
                    whole,
                    "edit at {prefix}, counted from {x}"
                );
            }
        }
    }

    #[test]
    fn moved_reads() {
        let s = Shift {
            path: "./main.tex".into(),
            others: vec![],
            delta: 1,
            first: 10,
            after: 11,
            tags: vec![1, 7],
            held_only: false,
        };
        let r = |tag, known, line| LineRead { tag, known, line };
        assert!(s.moves(&r(1, true, 10)));
        assert!(s.moves(&r(7, true, 12)));
        assert!(!s.moves(&r(1, true, 9)));
        assert!(!s.moves(&r(3, true, 50)));
        assert!(!s.moves(&r(0, true, 50)));
        assert!(s.moves(&r(0, false, -50)));
        assert!(!s.moves(&r(0, false, 0)));
    }

    #[test]
    fn held_lines() {
        let sh = |delta, after| Shift {
            path: "a.tex".into(),
            others: vec![],
            delta,
            first: after - 1,
            after,
            tags: vec![3],
            held_only: false,
        };
        let a = Active {
            stages: vec![sh(2, 11)],
        };
        with_active(a, || {
            assert!(held_ok(3, 12, 14));
            assert!(held_ok(3, -12, -14));
            assert!(!held_ok(3, 12, 12));
            assert!(held_ok(3, 10, 10));
            assert!(!held_ok(3, 10, 12));
            assert!(held_ok(4, 12, 12));
            assert!(!held_ok(4, 12, 14));
        });
        assert!(!held_ok(3, 12, 14));
        // a checkpoint that owes a shift (+1 from line 20 on), then the
        // edit's (-1 from line 31 on, in the numbering after the first)
        let a = Active {
            stages: vec![sh(1, 20), sh(-1, 31)],
        };
        with_active(a, || {
            assert!(held_ok(3, 19, 19));
            assert!(held_ok(3, 25, 26));
            assert!(held_ok(3, 30, 30));
            assert!(held_ok(3, 40, 40));
        });
    }

    #[test]
    fn same_paths() {
        assert!(same_path("./a.tex", "a.tex"));
        let cwd = std::env::current_dir().unwrap();
        let abs = cwd.join("a.tex");
        assert!(same_path(abs.to_str().unwrap(), "./a.tex"));
        assert!(same_path("sub/../a.tex", "a.tex"));
        // a namesake elsewhere is another file
        let other = cwd.join("sub").join("a.tex");
        assert!(!same_path(other.to_str().unwrap(), "a.tex"));
        assert!(!same_path("/x/ya.tex", "a.tex"));
        assert!(!same_path("b.tex", "a.tex"));
        assert!(!same_path("chap/a.tex", "a.tex"));
    }
}
