//! AUX-SHIFT's journal (docs/design/engine-v2/AUX-SHIFT.md): what the run
//! does with the control sequences the `.aux` read defined, per checkpoint
//! interval, so that the convergence test can accept an old state that
//! differs from the live one only in their meanings.
//!
//! * **Which names** (*flagged*). At the `.aux` close
//!   (`Globals::note_aux_close`), the control sequences whose `eqtb` word
//!   the `.aux` read changed; later, the target of an `\edef` or `\xdef`
//!   whose body read a flagged name (*derived*: LaTeX's
//!   `\xdef\PreviousTotalPages{\@abspage@last}`). Each set of flagged names
//!   has an id (*gen*), a hash of its names and slots; `SETS` keeps every
//!   set this process made. The flagged slots are a bitmap outside the word
//!   space (`Host`), put back from the gen at every restore.
//! * **Every read.** A flagged name's `rs_seen` stays false, so every site
//!   that reads a meaning calls `flashtex_cs_read`/`flashtex_id_read`, which
//!   call [`Globals::ax_note`]. A read is one of:
//!   - *token only*: read while a macro's arguments are matched or a
//!     conditional's skipped text is passed (`scanner_status` `matching` or
//!     `skipping`), or looked up by `id_lookup` (`\csname`, `\ifcsname`,
//!     whose use of the meaning is a `get_next` read of its own). These use
//!     the token and, through `\outer`, the type: nothing (the test requires
//!     the same type in both states).
//!   - *an outcome*: a macro whose body is decimal digits (and no
//!     parameters), expanded, its digits consumed whole by one `scan_int`,
//!     possibly through a `\numexpr` of that one factor, as an operand of
//!     `\ifnum` (expl3's `\int_compare:nNnT \@abspage@last =
//!     \g_shipout_readonly_int`, at every shipout). The journal keeps the
//!     comparison: the relation, the other operand and the answer.
//!   - *seen*: anything else, and every assignment to a flagged name
//!     (`eq_define`, `geq_define`, `unsave`).
//! * **The journal** lives in the checkpoints' line records
//!   (`lineshift::Rec`: `names` seen, `outs`, `gens` tracked, `gen` at the
//!   checkpoint), so that it follows the checkpoints through every restore,
//!   jump, pass and thinning as the line journal does.
//!
//! The convergence test (`crate::incr`) leaves out the flagged entries that
//! differ (`crate::iso::with_exempt`); the old run's first interval after
//! the convergence point that sees one, compares one with another answer
//! under its new value, or did not track it, is a barrier.

use crate::generated::consts as k;
use crate::generated::Globals;
use crate::readset::Name;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

/// The flagged slots, outside the word space (`Globals::host`): the hooks'
/// fast tests.
#[derive(Default, Debug)]
pub struct Host {
    /// a digit macro's read is waiting for its `\ifnum` (`St::pend`)
    armed: Cell<bool>,
    /// any name is flagged
    on: bool,
    bits: Vec<u64>,
    /// the set `bits` holds (0: not known): a book's has thousands of names,
    /// and a keystroke restores several checkpoints of one set
    set: u64,
    /// the expanding definitions being scanned: whether each read a flagged
    /// name
    defs: Vec<bool>,
    /// what the interval's journals hold already
    held: RefCell<Held>,
}

/// The flagged slots whose key the interval's journal holds (`SEEN`) and
/// whose name the read-set's segment does (`LOGGED`), two bits each. The
/// `.aux` read leaves LaTeX's scratch macros flagged too, and a page reads
/// those thousands of times: once is enough for the journals.
#[derive(Default, Debug)]
struct Held {
    bits: Vec<u64>,
    /// a slot of each word in use
    slots: Vec<i32>,
}

const SEEN: u64 = 1;
const LOGGED: u64 = 2;

impl Held {
    #[inline(always)]
    fn has(&self, p: i32, what: u64) -> bool {
        let p = p as usize;
        self.bits
            .get(p >> 5)
            .is_some_and(|w| (w >> ((p & 31) * 2)) & what == what)
    }
    fn add(&mut self, p: i32, what: u64) {
        let i = p as usize;
        if self.bits.len() <= i >> 5 {
            self.bits.resize((i >> 5) + 1, 0);
        }
        if self.bits[i >> 5] == 0 {
            self.slots.push(p);
        }
        self.bits[i >> 5] |= what << ((i & 31) * 2);
    }
}

impl Host {
    /// The flagged slots.
    pub fn slots(&self) -> impl Iterator<Item = i32> + '_ {
        self.bits.iter().enumerate().flat_map(|(i, &w)| {
            // (nearly every word is 0: a comparison lists these each time)
            std::iter::successors((w != 0).then_some(w), |w| {
                let rest = w & (w - 1);
                (rest != 0).then_some(rest)
            })
            .map(move |w| (i * 64) as i32 + w.trailing_zeros() as i32)
        })
    }
    /// Any name is flagged.
    pub fn has_any(&self) -> bool {
        self.on
    }
    #[inline(always)]
    pub fn has(&self, p: i32) -> bool {
        let p = p as usize;
        self.on
            && self
                .bits
                .get(p >> 6)
                .is_some_and(|w| w & (1 << (p & 63)) != 0)
    }
    fn set(&mut self, p: i32) {
        let p = p as usize;
        if self.bits.len() <= p >> 6 {
            self.bits.resize((p >> 6) + 1, 0);
        }
        self.bits[p >> 6] |= 1 << (p & 63);
        self.on = true;
        self.set = 0;
    }
    fn clear(&mut self) {
        self.bits.clear();
        self.on = false;
        self.set = 0;
        self.begin();
    }
    /// An interval begins at a restored checkpoint.
    fn begin(&mut self) {
        self.armed.set(false);
        self.defs.clear();
        self.forget();
    }
    /// The interval's journals were taken, or the read-set began a segment.
    pub fn forget(&self) {
        let h = &mut *self.held.borrow_mut();
        for p in h.slots.drain(..) {
            h.bits[p as usize >> 5] = 0;
        }
    }
    /// The read-set's segment has slot `p`'s name.
    pub(crate) fn logged(&self, p: i32) {
        self.held.borrow_mut().add(p, LOGGED);
    }
}

/// A comparison an outcome read went into (`Rec::outs`, two words each).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Out {
    pub key: u64,
    /// the flagged value went in negated
    pub neg: bool,
    /// `<`, `=` or `>`
    pub rel: u8,
    /// it was the right operand
    pub right: bool,
    /// the other operand
    pub other: i32,
    pub answer: bool,
}

impl Out {
    pub fn pack(&self) -> [u64; 2] {
        let rel = match self.rel {
            b'<' => 0u64,
            b'=' => 1,
            _ => 2,
        };
        [
            self.key,
            (self.other as u32 as u64)
                | rel << 32
                | (self.right as u64) << 34
                | (self.neg as u64) << 35
                | (self.answer as u64) << 36,
        ]
    }
    pub fn unpack(w: [u64; 2]) -> Out {
        Out {
            key: w[0],
            other: w[1] as u32 as i32,
            rel: b"<=>"[((w[1] >> 32) & 3).min(2) as usize],
            right: (w[1] >> 34) & 1 != 0,
            neg: (w[1] >> 35) & 1 != 0,
            answer: (w[1] >> 36) & 1 != 0,
        }
    }
    /// Its answer with the flagged value `v`.
    pub fn answer_with(&self, v: i64) -> bool {
        let t = if self.neg { -v } else { v };
        let o = self.other as i64;
        let (a, b) = if self.right { (o, t) } else { (t, o) };
        match self.rel {
            b'<' => a < b,
            b'=' => a == b,
            _ => a > b,
        }
    }
}

/// A read of a digit macro waiting to be an outcome.
struct Pend {
    id: i32,
    key: u64,
    slot: i32,
    /// the body's reference count, the level `macro_call` pushes starts there
    head: i32,
    /// the digits' nodes
    nodes: Vec<i32>,
    value: i64,
    /// `scan_expr` backed the first digit up into this node
    backed: Option<i32>,
    /// ... and `ax_back_pre` saw it read from the body
    pre: bool,
}

/// The tag of the last integer scanned (`scan_int`, `scan_expr`) when it
/// is the pending read's value.
#[derive(Clone, Copy)]
struct Tag {
    id: i32,
    neg: bool,
    expr: bool,
}

#[derive(Default)]
struct St {
    /// the flag set in force (0: none)
    gen: u64,
    /// ... at the last checkpoint (what this interval tracked throughout)
    start_gen: u64,
    /// keys seen since the last checkpoint
    notes: Vec<u64>,
    /// comparisons since the last checkpoint
    outs: Vec<Out>,
    pend: Option<Pend>,
    last: Option<Tag>,
    ids: i32,
}

/// A flag set: its parent's names and one more, or (a root) the names the
/// `.aux` read defined.
struct Set {
    parent: u64,
    add: Vec<(Name, u64, i32)>,
}

thread_local! {
    static ST: RefCell<St> = RefCell::new(St::default());
    static SETS: RefCell<HashMap<u64, Set>> = RefCell::new(HashMap::new());
    /// gen -> its keys, sorted (made when asked)
    static KEYS: RefCell<HashMap<u64, Arc<Vec<u64>>>> = RefCell::new(HashMap::new());
}

/// AUX-SHIFT is off unless `FLASHTEX_AUX_SHIFT` is set to other than `0`.
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FLASHTEX_AUX_SHIFT").is_ok_and(|v| v != "0"))
}

fn debug() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("FLASHTEX_AUX_SHIFT_DEBUG").is_some())
}

/// Every (name, key, slot) of set `gen`.
fn members(gen: u64) -> Vec<(Name, u64, i32)> {
    SETS.with(|s| {
        let s = s.borrow();
        let mut out = vec![];
        let mut g = gen;
        while g != 0 {
            let Some(set) = s.get(&g) else {
                return vec![];
            };
            out.extend(set.add.iter().cloned());
            g = set.parent;
        }
        out
    })
}

/// Call `f` with each slot of set `gen`.
fn each_slot(gen: u64, mut f: impl FnMut(i32)) {
    SETS.with(|s| {
        let s = s.borrow();
        let mut g = gen;
        while let Some(set) = s.get(&g).filter(|_| g != 0) {
            for (_, _, p) in &set.add {
                f(*p);
            }
            g = set.parent;
        }
    })
}

/// The keys of set `gen`, sorted.
fn keys(gen: u64) -> Arc<Vec<u64>> {
    if let Some(k) = KEYS.with(|c| c.borrow().get(&gen).cloned()) {
        return k;
    }
    let mut v: Vec<u64> = members(gen).into_iter().map(|(_, k, _)| k).collect();
    v.sort_unstable();
    v.dedup();
    let v = Arc::new(v);
    KEYS.with(|c| c.borrow_mut().insert(gen, v.clone()));
    v
}

fn mix(mut h: u64, k: u64, p: i32) -> u64 {
    for b in k.to_le_bytes().into_iter().chain(p.to_le_bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h | 1
}

/// A new job in this thread.
pub fn reset() {
    ST.with(|s| *s.borrow_mut() = St::default());
}

/// A checkpoint's record takes the interval's journal: the keys seen
/// (sorted, once each), the comparisons (packed), the set the interval
/// tracked throughout and the set at its end. A read still waiting for its
/// comparison is seen.
pub fn take() -> (Vec<u64>, Vec<u64>, u64, u64) {
    ST.with(|s| {
        let s = &mut *s.borrow_mut();
        if let Some(p) = s.pend.take() {
            s.notes.push(p.key);
        }
        s.last = None;
        let mut v = std::mem::take(&mut s.notes);
        v.sort_unstable();
        v.dedup();
        let mut outs: Vec<[u64; 2]> = s.outs.drain(..).map(|o| o.pack()).collect();
        outs.sort_unstable();
        outs.dedup();
        let start = s.start_gen;
        s.start_gen = s.gen;
        (v, outs.concat(), start, s.gen)
    })
}

/// The newest checkpoint was dropped as if never taken: its journal goes
/// back.
pub fn put_back(mut notes: Vec<u64>, outs: Vec<u64>, start_gen: u64) {
    ST.with(|s| {
        let s = &mut *s.borrow_mut();
        notes.append(&mut s.notes);
        s.notes = notes;
        let mut o: Vec<Out> = outs
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&w| Out::unpack(w))
            .collect();
        o.append(&mut s.outs);
        s.outs = o;
        s.start_gen = start_gen;
    })
}

/// A restore of a checkpoint whose record ended under set `gen`: its flags.
/// (It reads nothing of the word space: a lazy reattach restores the host
/// state before the space. The restored `rs_seen` was kept under these
/// flags, or `readset::rebuild_seen` makes it again after a jump.)
pub fn restore(g: &mut Globals, gen: u64) {
    let known = gen != 0 && SETS.with(|s| s.borrow().contains_key(&gen));
    let gen = if known { gen } else { 0 };
    if gen != 0 && g.host.ax.set == gen {
        g.host.ax.begin();
    } else {
        g.host.ax.clear();
        let ax = &mut g.host.ax;
        each_slot(gen, |p| ax.set(p));
        g.host.ax.set = gen;
    }
    ST.with(|s| {
        let s = &mut *s.borrow_mut();
        s.gen = gen;
        s.start_gen = gen;
        s.notes.clear();
        s.outs.clear();
        s.pend = None;
        s.last = None;
    });
}

/// At the `.aux` close: flag the control sequences whose `eqtb` word the
/// `.aux` read changed since the `.aux` point `at` (none if that checkpoint
/// is gone). The read-set's new segment has just cleared `rs_seen`.
pub fn flag_aux(g: &mut Globals, at: Option<crate::arena::CheckpointId>) {
    let changed = at.map(|id| changed_slots(g, id)).unwrap_or_default();
    let mut names: Vec<(Name, u64, i32)> = vec![];
    if let Ok(v) = crate::readset::View::live(g) {
        for p in changed {
            if let Some(n) = v.name(p) {
                if matches!(n, Name::Multi(_)) {
                    let k = n.key();
                    names.push((n, k, p));
                }
            }
        }
    }
    names.sort_by_key(|x| (x.1, x.2));
    names.dedup_by_key(|x| x.1);
    let gen = names
        .iter()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, (_, k, p)| mix(h, *k, *p));
    let gen = if names.is_empty() { 0 } else { gen };
    if debug() {
        eprintln!(
            "[aux-shift] {} names flagged at the .aux close (set {gen:x})",
            names.len()
        );
    }
    if gen != 0 {
        SETS.with(|s| {
            s.borrow_mut().entry(gen).or_insert(Set {
                parent: 0,
                add: names,
            });
        });
    }
    restore(g, gen);
    // (the interval that holds the `.aux` read tracked nothing before it)
    ST.with(|s| s.borrow_mut().start_gen = 0);
}

/// After `patch` was put into a restored state: its names are flagged too,
/// from this interval on. A name the first `.aux` lacked (one a stopped
/// compile cut short has no page count) is in no checkpoint's set, and the
/// passes that patch it in never close an `.aux` read that would flag it.
pub fn flag_patched(g: &mut Globals, patch: &crate::readset::Patch) {
    if !enabled() || !g.rs_on {
        return;
    }
    let mut names: Vec<(Name, u64, i32)> = vec![];
    if let Ok(v) = crate::readset::View::live(g) {
        for (n, _) in &patch.defs {
            if !matches!(n, Name::Multi(_)) {
                continue;
            }
            if let Some(p) = v.lookup(n).filter(|&p| !g.host.ax.has(p)) {
                names.push((n.clone(), n.key(), p));
            }
        }
    }
    if names.is_empty() {
        return;
    }
    names.sort_by_key(|x| (x.1, x.2));
    names.dedup_by_key(|x| x.1);
    for &(_, _, p) in &names {
        g.host.ax.set(p);
        if g.rs_seen[p as usize] {
            g.rs_seen[p as usize] = false;
        }
    }
    ST.with(|s| {
        let s = &mut *s.borrow_mut();
        let parent = s.gen;
        let gen = names.iter().fold(parent, |h, (_, k, p)| mix(h, *k, *p));
        if debug() {
            eprintln!(
                "[aux-shift] {} names flagged at a patched restore (set {gen:x})",
                names.len()
            );
        }
        SETS.with(|x| {
            x.borrow_mut()
                .entry(gen)
                .or_insert(Set { parent, add: names });
        });
        s.gen = gen;
        // (the restore began an interval, which has read nothing yet)
        s.start_gen = gen;
        g.host.ax.set = gen;
    });
}

/// The control-sequence slots whose `eqtb` word differs between checkpoint
/// `id` and the live state.
fn changed_slots(g: &Globals, id: crate::arena::CheckpointId) -> Vec<i32> {
    let Some(r) = g.arena.regions.iter().find(|r| r.name == "eqtb") else {
        return vec![];
    };
    let (lo, hi) = (r.off, r.off + r.bytes);
    let Ok(view) = g.arena.view_at(id) else {
        return vec![];
    };
    let cb = crate::arena::CHUNK_BYTES;
    let live = g.arena.bytes();
    let mut out = vec![];
    for &c in view.written_since() {
        let (a, b) = (c as usize * cb, (c as usize + 1) * cb);
        if b <= lo || a >= hi {
            continue;
        }
        let old = view.chunk(c as usize);
        let mut off = a.max(lo);
        while off + 8 <= b.min(hi) {
            let o = &old[off - a..off - a + 8];
            let n = &live[off..off + 8];
            if o != n {
                let p = ((off - lo) / 8) as i32 + 1;
                if crate::readset::is_cs_slot(p) {
                    out.push(p);
                }
            }
            off += 8;
        }
    }
    out
}

/// Whether every name of `keys` was tracked throughout an interval that
/// began under the sets `gens` (several: merged intervals).
pub fn tracks(gens: &[u64], keys: &[u64]) -> bool {
    if gens.is_empty() || gens.contains(&0) {
        return false;
    }
    gens.iter().all(|&g| {
        SETS.with(|s| s.borrow().contains_key(&g)) && {
            let ks = self::keys(g);
            keys.iter().all(|k| ks.binary_search(k).is_ok())
        }
    })
}

/// The first record after `recs[at]` whose interval sees one of the names
/// of `new` (key -> its new value, if a digit macro), compares one with
/// another answer under its new value, or did not track one: its index.
pub fn first_read(
    recs: &[(crate::arena::CheckpointId, crate::lineshift::Rec)],
    at: usize,
    new: &HashMap<u64, Option<i64>>,
) -> Option<usize> {
    recs.iter()
        .enumerate()
        .skip(at + 1)
        .find(|(_, (_, r))| reads(r, new))
        .map(|(i, _)| i)
}

/// Whether record `r`'s interval sees one of the names of `new`, compares
/// one with another answer under its new value, or did not track one.
pub fn reads(r: &crate::lineshift::Rec, new: &HashMap<u64, Option<i64>>) -> bool {
    let keys: Vec<u64> = new.keys().copied().collect();
    !tracks(&r.gens, &keys)
        || keys.iter().any(|k| r.names.binary_search(k).is_ok())
        || r.outs.as_chunks::<2>().0.iter().any(|w| {
            let o = Out::unpack([w[0], w[1]]);
            match new.get(&o.key) {
                None => false,
                Some(None) => true,
                Some(Some(v)) => o.answer_with(*v) != o.answer,
            }
        })
}

/// The value of a digit macro's body (`readset::Meaning`'s tokens): an
/// empty parameter text and 1 to 10 decimal digits, at most 2^31-1.
pub fn digits_value(toks: &[crate::readset::Tok]) -> Option<i64> {
    use crate::readset::Tok;
    let (first, rest) = toks.split_first()?;
    if *first != Tok::Char(k::end_match_token) || rest.is_empty() || rest.len() > 10 {
        return None;
    }
    let mut v: i64 = 0;
    for t in rest {
        match t {
            Tok::Char(c) if (k::zero_token..=k::zero_token + 9).contains(c) => {
                v = v * 10 + (c - k::zero_token) as i64;
            }
            _ => return None,
        }
    }
    (v <= 0x7FFF_FFFF).then_some(v)
}

impl Globals {
    /// A read of flagged slot `p`'s meaning that adds nothing to the
    /// interval's journals: they hold the name, and no read waits for its
    /// comparison. (A comparison of a name the interval has seen adds
    /// nothing either: `reads` answers by the name.)
    #[inline]
    pub(crate) fn ax_again(&mut self, p: i32) -> bool {
        let ax = &mut self.host.ax;
        if ax.armed.get() || !ax.held.borrow().has(p, SEEN | LOGGED) {
            return false;
        }
        if self.scanner_status != k::matching && self.scanner_status != k::skipping {
            if let Some(d) = ax.defs.last_mut() {
                *d = true;
            }
        }
        true
    }

    /// A read of flagged slot `p`'s meaning (`readset`'s hooks): `id` for
    /// `id_lookup`'s. Returns whether `p` is flagged (the caller leaves its
    /// `rs_seen` false).
    pub(crate) fn ax_note(&mut self, p: i32, key: u64, id: bool) -> bool {
        if !self.host.ax.has(p) {
            return false;
        }
        if id || self.scanner_status == k::matching || self.scanner_status == k::skipping {
            return true;
        }
        let digits = self.ax_digit_body(p);
        if let Some(d) = self.host.ax.defs.last_mut() {
            *d = true;
        }
        let held = &mut *self.host.ax.held.borrow_mut();
        let armed = ST.with(|s| {
            let s = &mut *s.borrow_mut();
            if let Some(old) = s.pend.take() {
                s.notes.push(old.key);
                held.add(old.slot, SEEN);
            }
            s.last = None;
            match digits {
                Some((head, nodes, value)) => {
                    s.ids = s.ids.wrapping_add(1).max(1);
                    s.pend = Some(Pend {
                        id: s.ids,
                        key,
                        slot: p,
                        head,
                        nodes,
                        value,
                        backed: None,
                        pre: false,
                    });
                    true
                }
                None => {
                    s.notes.push(key);
                    held.add(p, SEEN);
                    false
                }
            }
        });
        self.host.ax.armed.set(armed);
        true
    }

    /// Slot `p`'s value as a digit macro in the live state (`digits_value`).
    pub(crate) fn ax_live_digits(&self, p: i32) -> Option<i64> {
        let t = self.eqtb[(p - 1) as usize].hh_b0();
        if !(k::call..=k::long_outer_call).contains(&t) {
            return None;
        }
        let mut q = self.mem[self.eqtb[(p - 1) as usize].hh_rh() as usize].hh_rh();
        if q == 0 || self.mem[q as usize].hh_lh() != k::end_match_token {
            return None;
        }
        q = self.mem[q as usize].hh_rh();
        let (mut v, mut n) = (0i64, 0);
        while q != 0 {
            let c = self.mem[q as usize].hh_lh();
            if !(k::zero_token..=k::zero_token + 9).contains(&c) || n == 10 {
                return None;
            }
            v = v * 10 + (c - k::zero_token) as i64;
            n += 1;
            q = self.mem[q as usize].hh_rh();
        }
        (n > 0 && v <= 0x7FFF_FFFF).then_some(v)
    }

    /// Slot `p`'s macro, if its body is digits only and expanding it prints
    /// nothing (`\tracingmacros`): the body's head, its digits' nodes and
    /// value.
    fn ax_digit_body(&self, p: i32) -> Option<(i32, Vec<i32>, i64)> {
        let t = self.eqtb[(p - 1) as usize].hh_b0();
        if !(k::call..=k::long_outer_call).contains(&t) {
            return None;
        }
        if self.eqtb[(k::int_base + k::tracing_macros_code - 1) as usize].int() > 0 {
            return None;
        }
        let head = self.eqtb[(p - 1) as usize].hh_rh();
        let mut q = self.mem[head as usize].hh_rh();
        if q == 0 || self.mem[q as usize].hh_lh() != k::end_match_token {
            return None;
        }
        q = self.mem[q as usize].hh_rh();
        let mut nodes = vec![];
        let mut v: i64 = 0;
        while q != 0 {
            let c = self.mem[q as usize].hh_lh();
            if !(k::zero_token..=k::zero_token + 9).contains(&c) || nodes.len() == 10 {
                return None;
            }
            v = v * 10 + (c - k::zero_token) as i64;
            nodes.push(q);
            q = self.mem[q as usize].hh_rh();
        }
        (!nodes.is_empty() && v <= 0x7FFF_FFFF).then_some((head, nodes, v))
    }

    /// An assignment to `eqtb` slot `p` (`eq_define`, `geq_define`,
    /// `unsave`).
    #[inline(always)]
    pub fn ax_write(&mut self, p: i32) {
        if self.host.ax.has(p) {
            self.ax_write_slow(p);
        }
    }

    #[cold]
    #[inline(never)]
    fn ax_write_slow(&mut self, p: i32) {
        if !self.rs_on || self.host.ax.held.borrow().has(p, SEEN) {
            return;
        }
        let key = crate::readset::name_key_of(self, p);
        self.host.ax.held.borrow_mut().add(p, SEEN);
        ST.with(|s| s.borrow_mut().notes.push(key));
    }

    /// `scan_int`, `scan_expr` and `\ifnum` ask whether a digit macro's
    /// read is waiting (the hooks below run only then).
    #[inline(always)]
    pub fn ax_armed(&self) -> bool {
        self.host.ax.armed.get()
    }

    /// `true` if the input level is the pending read's body.
    fn ax_ours(&self, l: &crate::generated::types::in_state_record, p: &Pend) -> bool {
        l.state_field == k::token_list
            && l.index_field == k::macro_
            && l.start_field == p.head
            && l.name_field == p.slot
    }

    /// `scan_int` accumulates a digit, the `q`th of its run that came from
    /// the pending read's body: whether this one did too, in its place.
    pub fn ax_digit(&mut self, q: i32) -> bool {
        let q = q.max(0) as usize;
        ST.with(|s| {
            let s = s.borrow();
            let Some(p) = s.pend.as_ref() else {
                return false;
            };
            if q >= p.nodes.len() || self.cur_tok != self.mem[p.nodes[q] as usize].hh_lh() {
                return false;
            }
            let after = p.nodes.get(q + 1).copied().unwrap_or(0);
            let ci = &self.cur_input;
            if self.ax_ours(ci, p) && ci.loc_field == after {
                return true;
            }
            // the first, backed up by `scan_expr`'s factor (`ax_backed`):
            // the body below, with the second next, or gone (one digit)
            q == 0
                && p.backed.is_some_and(|b| b == ci.start_field)
                && ci.state_field == k::token_list
                && ci.index_field == k::backed_up
                && ci.loc_field == 0
                && (after == 0
                    || (self.input_ptr > 0 && {
                        let below = self.input_stack[(self.input_ptr - 1) as usize];
                        self.ax_ours(&below, p) && below.loc_field == after
                    }))
        })
    }

    /// `scan_int` ends: `kind` 1 a numeric constant of `d` digits, `q` of
    /// them the pending read's in order; 2 a `\numexpr`; 0 anything else.
    /// `cur_val` is the answer (negated if `negative`).
    pub fn ax_int_end(&mut self, kind: i32, q: i32, d: i32, negative: bool) {
        let v = self.cur_val as i64;
        ST.with(|s| {
            let s = &mut *s.borrow_mut();
            let Some(p) = s.pend.as_ref() else {
                s.last = None;
                return;
            };
            let n = p.nodes.len() as i32;
            s.last = match (kind, s.last) {
                (1, _) if q == n && d == n && v == if negative { -p.value } else { p.value } => {
                    Some(Tag {
                        id: p.id,
                        neg: negative,
                        expr: false,
                    })
                }
                (2, Some(t)) if t.expr && t.id == p.id => Some(Tag {
                    id: p.id,
                    neg: t.neg != negative,
                    expr: false,
                }),
                _ => None,
            };
        })
    }

    /// Right after a `scan_int` (an `\ifnum` operand, a `\numexpr` factor):
    /// its answer's tag (± the read's id) if it is the pending read's
    /// value, else 0.
    pub fn ax_take(&mut self) -> i32 {
        ST.with(|s| {
            let s = &mut *s.borrow_mut();
            match s.last.take() {
                Some(t) if !t.expr && s.pend.as_ref().is_some_and(|p| p.id == t.id) => {
                    if t.neg {
                        -t.id
                    } else {
                        t.id
                    }
                }
                _ => 0,
            }
        })
    }

    /// `scan_expr`'s factor is about to back its first token up: note
    /// whether it is the pending body's first digit, just read from it.
    pub fn ax_back_pre(&mut self) {
        ST.with(|s| {
            let s = &mut *s.borrow_mut();
            let Some(p) = s.pend.as_mut() else {
                return;
            };
            let after = p.nodes.get(1).copied().unwrap_or(0);
            let ci = &self.cur_input;
            p.pre = self.cur_tok == self.mem[p.nodes[0] as usize].hh_lh()
                && ci.state_field == k::token_list
                && ci.index_field == k::macro_
                && ci.start_field == p.head
                && ci.name_field == p.slot
                && ci.loc_field == after;
            p.backed = None;
        })
    }

    /// ... and has: the node it backed up into.
    pub fn ax_backed(&mut self) {
        ST.with(|s| {
            let s = &mut *s.borrow_mut();
            let Some(p) = s.pend.as_mut() else {
                return;
            };
            let ci = &self.cur_input;
            if p.pre && ci.state_field == k::token_list && ci.index_field == k::backed_up {
                p.backed = Some(ci.start_field);
            }
            p.pre = false;
        })
    }

    /// `scan_expr` ends, having scanned `f` factors and subexpressions, the
    /// first's tag `t` (`ax_take`).
    pub fn ax_expr_end(&mut self, f: i32, t: i32) {
        let (v, level) = (self.cur_val as i64, self.cur_val_level);
        ST.with(|s| {
            let s = &mut *s.borrow_mut();
            s.last = match s.pend.as_ref() {
                Some(p)
                    if f == 1
                        && t != 0
                        && t.abs() == p.id
                        && level == k::int_val
                        && v == if t < 0 { -p.value } else { p.value } =>
                {
                    Some(Tag {
                        id: p.id,
                        neg: t < 0,
                        expr: true,
                    })
                }
                _ => None,
            };
        })
    }

    /// `\ifnum` compared `n` (tag `l`) with `v` (tag `r`) by relation `rel`
    /// (the character) and answered `b`.
    pub fn ax_cmp(&mut self, l: i32, n: i32, rel: i32, r: i32, v: i32, b: bool) {
        let armed = ST.with(|s| {
            let s = &mut *s.borrow_mut();
            let Some(p) = s.pend.as_ref() else {
                return false;
            };
            let (right, t, other) = if l != 0 && l.abs() == p.id && r.abs() != p.id {
                (false, l, v)
            } else if r != 0 && r.abs() == p.id && l.abs() != p.id {
                (true, r, n)
            } else {
                return true;
            };
            let rel = match rel {
                0x3C => b'<',
                0x3D => b'=',
                0x3E => b'>',
                _ => return true,
            };
            let o = Out {
                key: p.key,
                neg: t < 0,
                rel,
                right,
                other,
                answer: b,
            };
            if o.answer_with(p.value) != b {
                return true;
            }
            s.outs.push(o);
            s.pend = None;
            s.last = None;
            false
        });
        self.host.ax.armed.set(armed);
    }

    /// An `\edef` or `\xdef` begins scanning its body.
    #[inline(always)]
    pub fn ax_def_begin(&mut self) {
        if self.host.ax.on {
            self.host.ax.defs.push(false);
        }
    }

    /// ... and has defined `p`: derived, if the body read a flagged name.
    #[inline(always)]
    pub fn ax_def_end(&mut self, p: i32) {
        if self.host.ax.on {
            self.ax_def_end_slow(p);
        }
    }

    #[cold]
    #[inline(never)]
    fn ax_def_end_slow(&mut self, p: i32) {
        let hit = self.host.ax.defs.pop().unwrap_or(false);
        if !hit || !self.rs_on || self.host.ax.has(p) {
            return;
        }
        let Some(name) = crate::readset::View::live(self)
            .ok()
            .and_then(|v| v.name(p))
        else {
            return;
        };
        if !matches!(name, Name::Multi(_)) {
            return;
        }
        let key = name.key();
        let gen = ST.with(|s| {
            let s = &mut *s.borrow_mut();
            let gen = mix(s.gen, key, p);
            let parent = s.gen;
            SETS.with(|x| {
                x.borrow_mut().entry(gen).or_insert(Set {
                    parent,
                    add: vec![(name, key, p)],
                });
            });
            s.gen = gen;
            gen
        });
        if debug() {
            eprintln!("[aux-shift] derived {p} (set {gen:x})");
        }
        self.host.ax.set(p);
        self.host.ax.set = gen;
        if self.rs_seen[p as usize] {
            self.rs_seen[p as usize] = false;
        }
    }
}
