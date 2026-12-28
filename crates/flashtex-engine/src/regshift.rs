//! REG-SHIFT (docs/design/engine-v2/REG-SHIFT.md): converging when an edit
//! shifts a counter that the old run's future only advances and copies.
//!
//! pgf numbers every picture (`\pgf@picture@serial@count`, a sparse e-TeX
//! `\count`). An edit that moves a page break can make framed.sty draw a
//! frame a different number of times, and from there to the end of the
//! document the counter differs by the same δ in the new run as in the old
//! one (#2834: 3773 against 3777, on Infinite Descent ×2). Its digits are
//! copied into names (`\pgfpictureid`, `\pgf@sh@pi@box`) and compared with
//! `\ifx`, and nothing the pages show depends on them. This module lets the
//! convergence test accept the difference when the old run's future cannot
//! tell: every access to the register there is a `\global\advance`, and
//! every digit of its value that reaches a token list goes in by `\the` in
//! a definition's body, is copied whole into other definitions, and is
//! compared only where both sides hold the same read.
//!
//! * **The journal** (every run, for every sparse `\count`): a register read
//!   or written any other way is *seen* in the checkpoint interval
//!   (`Rec::seen`); the values a `\global\advance` gives are kept as a range
//!   (`Rec::range`).
//! * **Marks** (`Taint`): a definition whose body got the digits of a
//!   register's value from `scan_toks`'s own `\the` (the confined read), or
//!   from expanding, in a definition's body, a marked macro whose text is
//!   letters and other characters only (a copy), carries a mark for each run
//!   of digits: where it is, which register, which value, and the nodes that
//!   hold the digits. Any other use of a marked macro (expanding it
//!   elsewhere, showing it, an `\ifx` whose answer could change) sees its
//!   registers.
//! * **The test** (`crate::iso` collects, [`analyze`] decides): the states
//!   may differ in a register's value, by δ, and in the digits of marks of
//!   that register, each by δ (marks made after the shift began) or not at
//!   all (marks made before it, all below a threshold T). Every mark must be
//!   the same in both states but for its value.
//! * **The barrier** ([`first_touch`]): the old run's first interval that
//!   sees a shifted register, or whose `\global\advance` gives a value the
//!   shift cannot carry (below T, not positive in both numberings, or
//!   with another number of digits in the other numbering).
//! * **The jump** ([`apply`], `incr`): every state of the old run from the
//!   convergence point to the barrier (or the end) gets the register's value
//!   plus δ and every mark's digits rewritten, and every record there its
//!   marks' values and ranges shifted.

use crate::generated::consts::{
    advance, call, cs_token_flag, end_match_token, end_template, letter, lo_mem_stat_max,
    long_outer_call, mem_bot, other_char, register,
};
use crate::generated::Globals;
use std::collections::HashMap;
use std::sync::Arc;

/// `Rec::seen`'s entry for "every register" (a BOX-MEMO replay whose own
/// journal is not known: [`Globals::rs_replayed`]).
pub const ALL: i32 = i32::MIN;

/// The registers the journal covers: e-TeX's sparse ones, 256..32767.
const REGS: usize = 32768;

/// A run of digit tokens in a definition's text: the decimal digits of
/// register `reg`'s value `val` (positive), as `\the` printed them, at
/// token `off` of the list (0: the token after the reference count), held
/// by `nodes`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    pub off: i32,
    pub reg: i32,
    pub val: i32,
    pub nodes: Vec<i32>,
}
crate::codec_struct!(Mark {
    off,
    reg,
    val,
    nodes
});

impl Mark {
    fn len(&self) -> i32 {
        self.nodes.len() as i32
    }
    /// The same place and register (the value aside).
    fn same_place(&self, o: &Mark) -> bool {
        (self.off, self.reg, self.len()) == (o.off, o.reg, o.len())
    }
}

/// A token list (a definition's) that holds marks: its reference count's
/// location and its first token's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Taint {
    pub head: i32,
    pub first: i32,
    pub marks: Vec<Mark>,
}
crate::codec_struct!(Taint { head, first, marks });

/// A checkpoint's register record: the registers seen in the interval
/// since the checkpoint before (sorted; [`ALL`] first when every one was),
/// the values `\global\advance` gave there (register, lowest, highest;
/// sorted), and the marked lists alive at the checkpoint.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rec {
    pub seen: Vec<i32>,
    pub range: Vec<(i32, i32, i32)>,
    pub taints: Arc<Vec<Arc<Taint>>>,
}
crate::codec_struct!(Rec {
    seen,
    range,
    taints
});

impl Rec {
    /// Take `other`'s interval journal in (a dropped checkpoint's, before or
    /// after this one's interval: the journal is a set).
    pub fn absorb_journal(&mut self, other: &mut Rec) {
        if !other.seen.is_empty() {
            self.seen.append(&mut other.seen);
            self.seen.sort_unstable();
            self.seen.dedup();
        }
        for (r, lo, hi) in std::mem::take(&mut other.range) {
            add_range(&mut self.range, r, lo, hi);
        }
    }

    /// Whether register `r` is seen in this interval.
    pub fn sees(&self, r: i32) -> bool {
        self.seen.first() == Some(&ALL) || self.seen.binary_search(&r).is_ok()
    }

    /// The values `\global\advance` gave register `r` in this interval.
    pub fn range_of(&self, r: i32) -> Option<(i32, i32)> {
        self.range
            .binary_search_by_key(&r, |x| x.0)
            .ok()
            .map(|i| (self.range[i].1, self.range[i].2))
    }
}

fn add_range(v: &mut Vec<(i32, i32, i32)>, r: i32, lo: i32, hi: i32) {
    match v.binary_search_by_key(&r, |x| x.0) {
        Ok(i) => {
            v[i].1 = v[i].1.min(lo);
            v[i].2 = v[i].2.max(hi);
        }
        Err(i) => v.insert(i, (r, lo, hi)),
    }
}

/// A mark of the definition being scanned: it starts `skip` tokens after
/// node `tail` of the list (`def_ref` itself: its first token), and holds
/// `len` digits of register `reg`'s value `val`.
#[derive(Clone, Copy, Debug)]
struct Pending {
    tail: i32,
    skip: i32,
    reg: i32,
    val: i32,
    len: i32,
}

/// The journal and the live marks, in `Globals::host` (the hooks read
/// `n` and `bits` on hot paths).
#[derive(Default, Debug)]
pub struct Fast {
    /// Marked lists alive.
    pub n: i32,
    /// A bit for each marked list's head and first token (`mem` location).
    bits: Vec<u64>,
    taints: HashMap<i32, Arc<Taint>>,
    /// The taints changed since the last record (else it shares `last`).
    changed: bool,
    last: Arc<Vec<Arc<Taint>>>,
    /// Registers seen since the last record: a bit each, and the list.
    seen_bits: Vec<u64>,
    seen: Vec<i32>,
    seen_all: bool,
    range: Vec<(i32, i32, i32)>,
    /// `scan_toks`'s `\the` in a definition's body has a sparse `\count`
    /// next (`ls_the_direct`).
    confine: bool,
    /// The tail of the definition being scanned (and `def_ref`) before
    /// `scan_toks`'s own `\the` (`rs_tail`).
    tail: (i32, i32),
    /// The marked macro `scan_toks` is about to expand in a definition's
    /// body (its reference count; 0: none), and the tail and `def_ref`
    /// then.
    direct: (i32, i32, i32),
    /// The marks of the definition being scanned.
    def_marks: Vec<Pending>,
    /// The journal of the call BOX-MEMO is recording (`rs_log`).
    log: Option<CallLog>,
}

/// What a call BOX-MEMO records journals, for its replay to journal again:
/// the registers it sees, the values its `\global\advance`s give, and the
/// marked lists it makes that are still alive (their reference counts).
#[derive(Default, Debug)]
struct CallLog {
    seen: Vec<i32>,
    range: Vec<(i32, i32, i32)>,
    made: Vec<i32>,
}

/// A mark's place and register: all of it but the value (part of BOX-MEMO's
/// key, or the replay's own digits) and the nodes.
pub type Place = (i32, i32, i32);

/// The marks of the macro a control sequence holds, by the control
/// sequence's location.
pub type MarkedCs = (i32, Vec<Place>);

/// A recorded call's register journal ([`Globals::rs_log_end`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Replay {
    /// The registers it sees ([`ALL`] first: every one).
    seen: Vec<i32>,
    /// The values its `\global\advance`s give (register, lowest, highest).
    range: Vec<(i32, i32, i32)>,
    /// The marked macros it leaves.
    made: Vec<MarkedCs>,
}

impl Replay {
    /// Its size, roughly (BOX-MEMO's budget).
    pub fn bytes(&self) -> usize {
        4 * self.seen.len()
            + 12 * self.range.len()
            + self.made.iter().map(|m| 32 + 12 * m.1.len()).sum::<usize>()
    }

    /// Whether the call, which found `old` in register `r`, does the same
    /// where it finds `now`, all its values of `r` and the digits it marks
    /// moved by the difference (REG-SHIFT.md §2, with T_r below them all):
    /// it only advances `r` or prints it into marked digits, and no value
    /// changes its number of digits.
    pub fn carries(&self, r: i32, old: i32, now: i32) -> bool {
        if self.seen.contains(&ALL) || self.seen.contains(&r) {
            return false;
        }
        let Some(by) = now.checked_sub(old) else {
            return false;
        };
        let n = ndigits(old);
        let ok = |v: i32| {
            v > 0 && ndigits(v) == n && v.checked_add(by).is_some_and(|w| w > 0 && ndigits(w) == n)
        };
        let mut advanced = self.range.iter().filter(|x| x.0 == r);
        ok(old) && advanced.all(|x| ok(x.1) && ok(x.2))
    }

    /// The marked macros the call leaves.
    pub fn made(&self) -> &[MarkedCs] {
        &self.made
    }

    /// The journal of the call replayed with registers moved `by` (register,
    /// difference); the marks are read from the digits it makes.
    pub fn moved(&self, by: &[(i32, i32)]) -> Replay {
        let mut m = self.clone();
        for x in &mut m.range {
            if let Some((_, d)) = by.iter().find(|b| b.0 == x.0) {
                x.1 += d;
                x.2 += d;
            }
        }
        m
    }
}

/// `list` with the digits at the marks of the registers in `by` moved;
/// `None` where it holds no such digits.
pub fn moved_list(list: &[i32], places: &[Place], by: &[(i32, i32)]) -> Option<Vec<i32>> {
    let mut l = list.to_vec();
    for &(off, reg, len) in places {
        let Some((_, d)) = by.iter().find(|b| b.0 == reg) else {
            continue;
        };
        let at = l.get_mut(off as usize..(off + len) as usize)?;
        let mut val = 0i32;
        for &t in at.iter() {
            let c = t - digit_token(0);
            if !(0..=9).contains(&c) {
                return None;
            }
            val = val.checked_mul(10)?.checked_add(c)?;
        }
        let to = val.checked_add(*d).filter(|&v| v > 0)?;
        let to = digit_tokens(to);
        if val <= 0 || ndigits(val) != len || to.len() != at.len() {
            return None;
        }
        at.copy_from_slice(&to);
    }
    Some(l)
}

impl Fast {
    #[inline(always)]
    pub fn has(&self, p: i32) -> bool {
        let p = p as usize;
        self.bits
            .get(p >> 6)
            .is_some_and(|w| w >> (p & 63) & 1 == 1)
    }

    fn set_bit(&mut self, p: i32) {
        let p = p as usize;
        if self.bits.len() <= p >> 6 {
            self.bits.resize((p >> 6) + 1, 0);
        }
        self.bits[p >> 6] |= 1 << (p & 63);
    }

    fn rebuild_bits(&mut self) {
        for w in self.bits.iter_mut() {
            *w = 0;
        }
        let ps: Vec<i32> = self
            .taints
            .values()
            .flat_map(|t| [t.head, t.first])
            .collect();
        for p in ps {
            self.set_bit(p);
        }
        self.n = self.taints.len() as i32;
    }

    fn see(&mut self, r: i32) {
        if !(0..REGS as i32).contains(&r) {
            self.see_all();
            return;
        }
        if let Some(l) = &mut self.log {
            if !l.seen.contains(&r) {
                l.seen.push(r);
            }
        }
        if self.seen_bits.is_empty() {
            self.seen_bits = vec![0; REGS / 64];
        }
        let (w, b) = (r as usize >> 6, r as usize & 63);
        if self.seen_bits[w] >> b & 1 == 0 {
            self.seen_bits[w] |= 1 << b;
            self.seen.push(r);
        }
    }

    fn see_taint(&mut self, t: &Taint) {
        for m in &t.marks {
            self.see(m.reg);
        }
    }

    /// Every register is seen.
    pub fn see_all(&mut self) {
        self.seen_all = true;
        if let Some(l) = &mut self.log {
            l.seen = vec![ALL];
        }
    }

    /// A `\global\advance` gave register `r` values from `lo` to `hi`.
    fn advanced(&mut self, r: i32, lo: i32, hi: i32) {
        add_range(&mut self.range, r, lo, hi);
        if let Some(l) = &mut self.log {
            add_range(&mut l.range, r, lo, hi);
        }
    }

    fn insert(&mut self, t: Taint) {
        if let Some(l) = &mut self.log {
            l.made.push(t.head);
        }
        let t = Arc::new(t);
        self.set_bit(t.head);
        self.set_bit(t.first);
        self.taints.insert(t.head, t);
        self.n = self.taints.len() as i32;
        self.changed = true;
    }

    fn remove(&mut self, head: i32) {
        if self.taints.remove(&head).is_some() {
            if let Some(l) = &mut self.log {
                l.made.retain(|&h| h != head);
            }
            self.changed = true;
            self.rebuild_bits();
        }
    }

    fn by_first(&self, p: i32) -> Option<Arc<Taint>> {
        self.taints.values().find(|t| t.first == p).cloned()
    }

    /// This state's register record, for a checkpoint: the journal since
    /// the last one goes into it.
    pub fn record(&mut self) -> Rec {
        let mut seen = std::mem::take(&mut self.seen);
        for &r in &seen {
            self.seen_bits[r as usize >> 6] &= !(1 << (r & 63));
        }
        seen.sort_unstable();
        if std::mem::take(&mut self.seen_all) {
            seen.insert(0, ALL);
        }
        if self.changed {
            let mut v: Vec<Arc<Taint>> = self.taints.values().cloned().collect();
            v.sort_by_key(|t| t.head);
            self.last = Arc::new(v);
            self.changed = false;
        }
        Rec {
            seen,
            range: std::mem::take(&mut self.range),
            taints: self.last.clone(),
        }
    }

    /// The newest checkpoint was dropped as if never taken: its journal
    /// goes back.
    pub fn unrecord(&mut self, r: &Rec) {
        // (not the recorded call's: it is in the log already, or before it)
        let log = self.log.take();
        for &x in &r.seen {
            if x == ALL {
                self.seen_all = true;
            } else {
                self.see(x);
            }
        }
        for &(x, lo, hi) in &r.range {
            add_range(&mut self.range, x, lo, hi);
        }
        self.log = log;
    }

    /// Put a checkpoint's register record back: nothing has been read
    /// since it.
    pub fn restore(&mut self, r: &Rec) {
        for &x in &self.seen {
            self.seen_bits[x as usize >> 6] &= !(1 << (x & 63));
        }
        self.seen.clear();
        self.seen_all = false;
        self.range.clear();
        self.confine = false;
        self.direct = (0, 0, 0);
        self.def_marks.clear();
        self.log = None;
        self.taints = r.taints.iter().map(|t| (t.head, t.clone())).collect();
        self.last = r.taints.clone();
        self.changed = false;
        self.rebuild_bits();
    }

    pub fn reset(&mut self) {
        *self = Fast::default();
    }
}

/// Whether the convergence test applies the rule (`FLASHTEX_REGSHIFT=0`
/// turns it off; the journal is kept either way).
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FLASHTEX_REGSHIFT").map_or(true, |v| v != "0"))
}

/// The digits of positive `v`.
pub fn ndigits(v: i32) -> i32 {
    let mut n = 1;
    let mut x = v / 10;
    while x > 0 {
        n += 1;
        x /= 10;
    }
    n
}

/// Whether `t` is a digit's token, as `\the` makes it.
pub fn is_digit(t: i32) -> bool {
    (digit_token(0)..=digit_token(9)).contains(&t)
}

/// `other_char` token of decimal digit `d`.
fn digit_token(d: i32) -> i32 {
    other_char * 256 + b'0' as i32 + d
}

/// The digit tokens of positive `v`.
pub fn digit_tokens(v: i32) -> Vec<i32> {
    v.to_string()
        .bytes()
        .map(|c| digit_token((c - b'0') as i32))
        .collect()
}

// ---------------------------------------------------------------------------
// the hooks (changes/regshift.ch, and changes/lineshift.ch's through
// src/lineshift.rs)

impl Globals {
    /// The register number of sparse element `p`, when it is a `\count`.
    #[inline]
    fn rs_count(&self, p: i32) -> Option<i32> {
        if p <= 0 {
            return None;
        }
        let i = self.mem[p as usize].hh().b0();
        (i < 16).then(|| self.mem[(p + 1) as usize].hh_rh())
    }

    /// `\count` element `p` was read (`scan_something_internal`).
    pub fn rs_read(&mut self, p: i32) {
        let Some(r) = self.rs_count(p) else { return };
        if self.intr_rec_on {
            self.flashtex_intr_abort(0);
        }
        let v = self.mem[(p + 2) as usize].int();
        let rs = &mut self.host.rs;
        if std::mem::take(&mut rs.confine) && v > 0 && rs.tail.1 == self.def_ref {
            rs.def_marks.push(Pending {
                tail: rs.tail.0,
                skip: 0,
                reg: r,
                val: v,
                len: ndigits(v),
            });
        } else {
            rs.see(r);
        }
    }

    /// `scan_toks`'s own `\the` is next; `t`, the list's tail.
    #[inline(always)]
    pub fn rs_tail(&mut self, t: i32) {
        self.host.rs.tail = (t, self.def_ref);
        self.host.rs.direct = (0, 0, 0);
    }

    /// `do_register_command` on `\count` element `l` (command `q`, prefix
    /// `a`): only `\global\advance` is not seen.
    pub fn rs_reg_cmd(&mut self, l: i32, q: i32, a: i32) {
        let Some(r) = self.rs_count(l) else { return };
        if self.intr_rec_on {
            self.flashtex_intr_abort(0);
        }
        if q != advance || a < 4 {
            self.host.rs.see(r);
        }
    }

    /// ... and it assigns `v` (a `\global\advance`: the range).
    pub fn rs_reg_set(&mut self, l: i32, q: i32, a: i32, v: i32) {
        if q != advance || a < 4 {
            return;
        }
        let Some(r) = self.rs_count(l) else { return };
        if (0..REGS as i32).contains(&r) {
            self.host.rs.advanced(r, v, v);
        } else {
            self.host.rs.see(r);
        }
    }

    /// `sa_restore` or `show_sa` reads or prints element `p`.
    pub fn rs_touch(&mut self, p: i32) {
        if let Some(r) = self.rs_count(p) {
            self.host.rs.see(r);
        }
    }

    /// `the_toks` of `scan_toks`'s `\the` in a definition's body has its
    /// token: a sparse `\count` read next is confined.
    pub fn rs_the_direct(&mut self) {
        let m = self.cur_chr;
        if self.cur_cmd == register
            && !(mem_bot..=lo_mem_stat_max).contains(&m)
            && self.mem[m as usize].hh().b0() < 16
        {
            self.host.rs.confine = true;
        }
    }

    /// `scan_toks` is about to expand the next token in a body (`d`: a
    /// definition's, whose tail is `t`).
    #[inline(always)]
    pub fn rs_def_expand(&mut self, d: bool, t: i32) {
        if self.host.rs.n != 0 {
            self.rs_def_expand_slow(d, t);
        }
    }

    #[inline(never)]
    fn rs_def_expand_slow(&mut self, d: bool, t: i32) {
        let p = self.cur_chr;
        self.host.rs.direct =
            if d && self.cur_cmd >= call && self.cur_cmd < end_template && self.host.rs.has(p) {
                (p, t, self.def_ref)
            } else {
                (0, 0, 0)
            };
    }

    /// `macro_call` or `\ifx` uses marked list `p` (its reference count),
    /// from `ls_use`; `ifx`: `\ifx`, which `rs_ifx` decides.
    #[inline(never)]
    pub fn rs_use_slow(&mut self, p: i32, ifx: bool) {
        let (dp, tail, dref) = std::mem::take(&mut self.host.rs.direct);
        let direct = dp == p && dref == self.def_ref;
        let Some(t) = self.host.rs.taints.get(&p).cloned() else {
            return;
        };
        if self.intr_rec_on {
            self.flashtex_intr_abort(0);
        }
        if ifx {
            return;
        }
        if direct && self.rs_copyable(p) {
            let rs = &mut self.host.rs;
            for m in &t.marks {
                // (token 0 is the end of the empty parameter text: the
                // body's first token goes right after `tail`)
                rs.def_marks.push(Pending {
                    tail,
                    skip: m.off - 1,
                    reg: m.reg,
                    val: m.val,
                    len: m.len(),
                });
            }
            return;
        }
        self.host.rs.see_taint(&t);
    }

    /// Whether macro `p`'s text is an empty parameter text and letters
    /// and other characters only: expanding it in a definition's body
    /// copies them there and does nothing else.
    fn rs_copyable(&self, p: i32) -> bool {
        let mut q = self.mem[p as usize].hh_rh();
        if q <= 0 || self.mem[q as usize].hh_lh() != end_match_token {
            return false;
        }
        q = self.mem[q as usize].hh_rh();
        while q > 0 {
            let t = self.mem[q as usize].hh_lh();
            if t >= cs_token_flag || !(t >> 8 == letter || t >> 8 == other_char) {
                return false;
            }
            q = self.mem[q as usize].hh_rh();
        }
        true
    }

    /// `\ifx` compared macros `p` and `q` (reference counts) and found `b`:
    /// marked lists whose answer could be another in a numbering where the
    /// marks hold other values see their registers.
    pub fn rs_ifx(&mut self, p: i32, q: i32, b: bool) {
        if self.host.rs.n == 0 || p == q {
            return;
        }
        let tp = self.host.rs.taints.get(&p).cloned();
        let tq = self.host.rs.taints.get(&q).cloned();
        if tp.is_none() && tq.is_none() {
            return;
        }
        fn marks(t: &Option<Arc<Taint>>) -> &[Mark] {
            t.as_ref().map_or(&[][..], |t| &t.marks[..])
        }
        let same = |a: &[Mark], c: &[Mark]| {
            a.len() == c.len()
                && a.iter()
                    .zip(c)
                    .all(|(x, y)| x.same_place(y) && x.val == y.val)
        };
        let invariant = if b {
            // equal lists stay equal when both hold the same reads
            same(marks(&tp), marks(&tq))
        } else {
            // unequal lists stay unequal when they differ outside every
            // mark (or in length: a rewrite keeps lengths)
            let inside = |i: i32| {
                marks(&tp)
                    .iter()
                    .chain(marks(&tq))
                    .any(|m| (m.off..m.off + m.len()).contains(&i))
            };
            let (mut x, mut y, mut i) = (
                self.mem[p as usize].hh_rh(),
                self.mem[q as usize].hh_rh(),
                0,
            );
            let mut outside = false;
            while x > 0 && y > 0 {
                if self.mem[x as usize].hh_lh() != self.mem[y as usize].hh_lh() && !inside(i) {
                    outside = true;
                    break;
                }
                x = self.mem[x as usize].hh_rh();
                y = self.mem[y as usize].hh_rh();
                i += 1;
            }
            outside || (x > 0) != (y > 0)
        };
        if !invariant {
            for t in [tp, tq].into_iter().flatten() {
                self.host.rs.see_taint(&t);
            }
        }
    }

    /// `show_token_list` shows list `p` (head or first token).
    #[inline(never)]
    pub fn rs_show_slow(&mut self, p: i32) {
        let t = self
            .host
            .rs
            .taints
            .get(&p)
            .cloned()
            .or_else(|| self.host.rs.by_first(p));
        if let Some(t) = t {
            if self.intr_rec_on {
                self.flashtex_intr_abort(0);
            }
            self.host.rs.see_taint(&t);
        }
    }

    /// List `p` (its reference count) is freed.
    #[inline(never)]
    pub fn rs_free_slow(&mut self, p: i32) {
        self.host.rs.remove(p);
    }

    /// `scan_toks` is done (`d`: a definition, whose list is `def_ref`):
    /// the marks of its digits go on it.
    pub fn rs_toks_done(&mut self, d: bool) {
        let rs = &mut self.host.rs;
        rs.confine = false;
        rs.direct = (0, 0, 0);
        if rs.def_marks.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut rs.def_marks);
        if !d {
            // (a nested `scan_toks` of no definition, `\expanded` in a
            // body: the marks are not followed)
            for x in &pending {
                rs.see(x.reg);
            }
            return;
        }
        let head = self.def_ref;
        // the list's nodes, `def_ref` first
        let mut nodes = vec![head];
        let mut q = self.mem[head as usize].hh_rh();
        while q > 0 {
            nodes.push(q);
            q = self.mem[q as usize].hh_rh();
        }
        let at: HashMap<i32, usize> = nodes.iter().enumerate().map(|(i, &n)| (n, i)).collect();
        let mut marks: Vec<Mark> = vec![];
        for x in pending {
            let want = digit_tokens(x.val);
            // (token `off` is node `off + 1`)
            let place = at
                .get(&x.tail)
                .map(|&i| i + 1 + x.skip.max(0) as usize)
                .filter(|_| x.skip >= 0 && x.len as usize == want.len());
            let ok = place.is_some_and(|k| {
                nodes.get(k..k + want.len()).is_some_and(|s| {
                    s.iter()
                        .zip(&want)
                        .all(|(&n, &w)| self.mem[n as usize].hh_lh() == w)
                })
            });
            let Some(k) = place.filter(|_| ok) else {
                self.host.rs.see(x.reg);
                continue;
            };
            let m = Mark {
                off: k as i32 - 1,
                reg: x.reg,
                val: x.val,
                nodes: nodes[k..k + want.len()].to_vec(),
            };
            // (two reads at one place: the list does not say which)
            if marks
                .iter()
                .any(|o| o.off < m.off + m.len() && m.off < o.off + o.len())
            {
                self.host.rs.see(x.reg);
                continue;
            }
            marks.push(m);
        }
        if marks.is_empty() {
            return;
        }
        marks.sort_by_key(|m| m.off);
        let first = nodes.get(1).copied().unwrap_or(0);
        self.host.rs.insert(Taint { head, first, marks });
    }

    /// The marks of the macro control sequence `p` holds, when it is marked.
    pub fn rs_marks_of(&self, p: i32) -> Option<Vec<Place>> {
        if self.host.rs.n == 0 {
            return None;
        }
        let w = self.eqtb[(p - 1) as usize].hh();
        let h = w.rh();
        if !(call..=long_outer_call).contains(&w.b0()) || !self.host.rs.has(h) {
            return None;
        }
        let t = self.host.rs.taints.get(&h)?;
        Some(t.marks.iter().map(|m| (m.off, m.reg, m.len())).collect())
    }

    /// BOX-MEMO records a call: its journal is kept aside too.
    pub fn rs_log(&mut self) {
        self.host.rs.log = Some(CallLog::default());
    }

    /// BOX-MEMO gave the recording up.
    pub fn rs_log_drop(&mut self) {
        self.host.rs.log = None;
    }

    /// The recorded call's journal. `defs`: the control sequences its replay
    /// defines, among which each marked macro the call leaves is looked up;
    /// one held some other way sees its registers instead.
    pub fn rs_log_end(&mut self, defs: impl Iterator<Item = i32>) -> Replay {
        let Some(l) = self.host.rs.log.take() else {
            return Replay {
                seen: vec![ALL],
                ..Default::default()
            };
        };
        let CallLog {
            mut seen,
            range,
            made: mut left,
        } = l;
        let mut made: Vec<MarkedCs> = vec![];
        if !left.is_empty() {
            for p in defs {
                let h = self.eqtb[(p - 1) as usize].hh().rh();
                if let Some(i) = left.iter().position(|&x| x == h) {
                    if let Some(m) = self.rs_marks_of(p) {
                        left.swap_remove(i);
                        made.push((p, m));
                    }
                }
            }
        }
        for h in left {
            if let Some(t) = self.host.rs.taints.get(&h) {
                seen.extend(t.marks.iter().map(|m| m.reg));
            }
        }
        seen.sort_unstable();
        seen.dedup();
        Replay { seen, range, made }
    }

    /// BOX-MEMO replayed a call, which runs no hook: it journals what the
    /// call did, and the macros it left marked are marked again. `same`:
    /// the macros the call read are marked as they were when it was
    /// recorded; else what it would journal is not known, and it sees every
    /// register.
    pub fn rs_replayed(&mut self, r: &Replay, same: bool) {
        if !same {
            return self.host.rs.see_all();
        }
        for &x in &r.seen {
            if x == ALL {
                self.host.rs.see_all();
            } else {
                self.host.rs.see(x);
            }
        }
        for &(x, lo, hi) in &r.range {
            self.host.rs.advanced(x, lo, hi);
        }
        for (p, places) in &r.made {
            if !self.rs_mark_again(*p, places) {
                for m in places {
                    self.host.rs.see(m.1);
                }
            }
        }
    }

    /// Mark the macro control sequence `p` holds at `places`, whose digits
    /// give the values; false when it does not hold digits there.
    fn rs_mark_again(&mut self, p: i32, places: &[Place]) -> bool {
        let w = self.eqtb[(p - 1) as usize].hh();
        let head = w.rh();
        if !(call..=long_outer_call).contains(&w.b0()) || head <= 0 {
            return false;
        }
        let mut nodes = vec![];
        let mut q = self.mem[head as usize].hh_rh();
        while q > 0 {
            nodes.push(q);
            q = self.mem[q as usize].hh_rh();
        }
        let mut marks = vec![];
        for &(off, reg, len) in places {
            let Some(ns) = nodes.get(off as usize..(off + len) as usize) else {
                return false;
            };
            let mut val = 0i32;
            for &n in ns {
                let d = self.mem[n as usize].hh_lh() - digit_token(0);
                if !(0..=9).contains(&d) {
                    return false;
                }
                val = val.wrapping_mul(10).wrapping_add(d);
            }
            if val <= 0 || ndigits(val) != len {
                return false;
            }
            marks.push(Mark {
                off,
                reg,
                val,
                nodes: ns.to_vec(),
            });
        }
        let first = nodes.first().copied().unwrap_or(0);
        self.host.rs.insert(Taint { head, first, marks });
        true
    }

    /// `FLASHTEX_BOXMEMO=verify`: whether a replay's journal says at least
    /// what the call's own did (`normal`, its checkpoint's record), and
    /// leaves the same marked macros.
    pub fn rs_covers(&self, normal: &Rec) -> Result<(), String> {
        let rs = &self.host.rs;
        if rs.seen_all {
            return Ok(());
        }
        if let Some(r) = normal.seen.iter().find(|r| !rs.seen.contains(r)) {
            return Err(format!("the replay does not say the call sees \\count{r}"));
        }
        for &(r, lo, hi) in &normal.range {
            let ok = rs.range.iter().any(|x| x.0 == r && x.1 <= lo && x.2 >= hi);
            if !ok {
                return Err(format!(
                    "\\count{r} from {lo} to {hi} is not in the replay's"
                ));
            }
        }
        let key = |t: &Taint| -> Vec<(Place, i32)> {
            t.marks
                .iter()
                .map(|m| ((m.off, m.reg, m.len()), m.val))
                .collect()
        };
        let mut a: Vec<_> = normal.taints.iter().map(|t| key(t)).collect();
        let mut b: Vec<_> = rs.taints.values().map(|t| key(t)).collect();
        a.sort_unstable();
        b.sort_unstable();
        // (a macro it could not mark sees its registers instead)
        let missing = a
            .iter()
            .filter(|m| !b.contains(m))
            .flatten()
            .find(|m| !rs.seen.contains(&m.0 .1));
        if let Some(m) = missing {
            return Err(format!("the replay leaves out a mark: {m:?}"));
        }
        if let Some(m) = b.iter().find(|m| !a.contains(m)) {
            return Err(format!("the replay makes a mark: {m:?}"));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// the test

/// What the structural comparison found (`crate::iso`): `sa`, the `\count`
/// elements whose values differ (register, old element, old value, new
/// value); `marks`, the value of each mark in both states, for every pair
/// of marked lists it paired (register, old value, new value); `visited`,
/// the heads it paired (old, new); `mismatch`, a pair whose marks are not
/// in the same places.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub sa: Vec<(i32, i32, i32, i32)>,
    pub marks: Vec<(i32, i32, i32)>,
    pub visited: Vec<(i32, i32)>,
    pub mismatch: Option<String>,
}

/// A register the jump shifts: by `delta`, values of marks from `t` on
/// (below it, marks made before the shift keep theirs); `vo`, its old
/// value, in element `leaf` of the old state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shift {
    pub reg: i32,
    pub delta: i32,
    pub t: i32,
    pub vo: i32,
    pub leaf: i32,
}

impl Shift {
    /// A mark's value in the new numbering.
    pub fn map(&self, v: i32) -> i32 {
        if v >= self.t {
            v + self.delta
        } else {
            v
        }
    }

    /// Whether a value the old run's future gives the register (or holds at
    /// the convergence point) is one the shift carries: at or above `t`,
    /// positive in both numberings, with as many digits in each.
    pub fn carries(&self, v: i32) -> bool {
        let w = v as i64 + self.delta as i64;
        v >= self.t && v > 0 && w > 0 && w <= i32::MAX as i64 && ndigits(v) == ndigits(w as i32)
    }

    /// ... every value from `lo` to `hi`.
    pub fn carries_range(&self, lo: i32, hi: i32) -> bool {
        if !(self.carries(lo) && self.carries(hi)) {
            return false;
        }
        // (no power of ten crossed by one numbering and not the other)
        let w = |v: i32| v as i64 + self.delta as i64;
        let mut p: i64 = 10;
        while p <= i32::MAX as i64 * 10 {
            let crosses_o = (lo as i64) < p && hi as i64 >= p;
            let crosses_n = w(lo) < p && w(hi) >= p;
            if crosses_o || crosses_n {
                return false;
            }
            p *= 10;
        }
        true
    }
}

/// The shifts the comparison's findings `f` allow, given the marked lists
/// of the old state `o` and of the new `n`; empty when no register differs.
pub fn analyze(f: &Found, o: &[Arc<Taint>], n: &[Arc<Taint>]) -> Result<Vec<Shift>, String> {
    if f.sa.is_empty() {
        if let Some(&(r, a, b)) = f.marks.iter().find(|m| m.1 != m.2) {
            return Err(format!(
                "a mark of \\count{r} holds {a} in the old state and {b} in the new, and the register is equal"
            ));
        }
        return Ok(vec![]);
    }
    if let Some(why) = &f.mismatch {
        return Err(why.clone());
    }
    // every marked list the comparison did not pair is the same list in
    // both states, at the same place, with the same marks
    let vo: std::collections::HashSet<i32> = f.visited.iter().map(|v| v.0).collect();
    let vn: std::collections::HashSet<i32> = f.visited.iter().map(|v| v.1).collect();
    let by_head = |s: &[Arc<Taint>], h: i32| s.iter().find(|t| t.head == h).cloned();
    let mut unshifted: Vec<(i32, i32)> = vec![];
    for t in o.iter().filter(|t| !vo.contains(&t.head)) {
        match by_head(n, t.head) {
            Some(u) if u.first == t.first && u.marks == t.marks => {
                unshifted.extend(t.marks.iter().map(|m| (m.reg, m.val)));
            }
            _ => {
                return Err(format!(
                    "a marked list at {} of the old state is not the new state's",
                    t.head
                ))
            }
        }
    }
    for t in n.iter().filter(|t| !vn.contains(&t.head)) {
        if !o
            .iter()
            .any(|u| u.head == t.head && u.first == t.first && u.marks == t.marks)
        {
            return Err(format!(
                "a marked list at {} of the new state is not the old state's",
                t.head
            ));
        }
    }
    let mut out = vec![];
    for &(reg, leaf, vo, vn) in &f.sa {
        if out.iter().any(|s: &Shift| s.reg == reg) {
            return Err(format!("\\count{reg} paired twice"));
        }
        let delta = vn
            .checked_sub(vo)
            .ok_or_else(|| format!("\\count{reg}: {vo} to {vn} overflows"))?;
        let mut lo_shifted = vo;
        let mut hi_unshifted = i32::MIN;
        for &(_, a, b) in f.marks.iter().filter(|m| m.0 == reg) {
            if b as i64 == a as i64 + delta as i64 && delta != 0 {
                lo_shifted = lo_shifted.min(a);
            } else if a == b {
                hi_unshifted = hi_unshifted.max(a);
            } else {
                return Err(format!(
                    "a mark of \\count{reg} holds {a} and {b}, the register {vo} and {vn}"
                ));
            }
        }
        for &(_, a) in unshifted.iter().filter(|m| m.0 == reg) {
            hi_unshifted = hi_unshifted.max(a);
        }
        let t = hi_unshifted.saturating_add(1);
        if t > lo_shifted {
            return Err(format!(
                "marks of \\count{reg} made before and after its shift overlap ({hi_unshifted} unshifted, {lo_shifted} shifted)"
            ));
        }
        let s = Shift {
            reg,
            delta,
            t,
            vo,
            leaf,
        };
        if !s.carries(vo) {
            return Err(format!(
                "\\count{reg} holds {vo}, which the shift by {delta} cannot carry"
            ));
        }
        out.push(s);
    }
    // a mark of a register that does not differ must not either
    for &(r, a, b) in &f.marks {
        if a != b && !out.iter().any(|s| s.reg == r) {
            return Err(format!(
                "a mark of \\count{r} holds {a} in the old state and {b} in the new"
            ));
        }
    }
    Ok(out)
}

/// The first record of the old run after record `at` whose interval sees a
/// shifted register or gives one a value its shift cannot carry: the old
/// run's pages are kept up to the checkpoint before it.
pub fn first_touch(
    recs: &[(crate::arena::CheckpointId, crate::lineshift::Rec)],
    at: usize,
    shifts: &[Shift],
) -> Option<usize> {
    recs.iter()
        .enumerate()
        .skip(at + 1)
        .find(|(_, (_, r))| {
            shifts.iter().any(|s| {
                r.regs.sees(s.reg)
                    || r.regs
                        .range_of(s.reg)
                        .is_some_and(|(lo, hi)| !s.carries_range(lo, hi))
            })
        })
        .map(|(i, _)| i)
}

/// One marked list's rewrite (`digit_spans`): the first and last record
/// that hold it, and its digits' nodes with their new tokens.
pub type DigitSpan = (usize, usize, Vec<(i32, i32)>);

/// The jump's rewrite of the marks' digits: for each marked list of the
/// kept records `recs` (the convergence point's first) that holds a value
/// the shifts change, the records it lives in (the first and last of a run
/// of records that hold it) and its digits' nodes with their tokens in the
/// new numbering.
pub fn digit_spans(recs: &[Rec], shifts: &[Shift]) -> Vec<DigitSpan> {
    let holds = |r: &Rec, t: &Taint| {
        r.taints
            .binary_search_by_key(&t.head, |u| u.head)
            .is_ok_and(|i| *r.taints[i] == *t)
    };
    let mut out = vec![];
    for (j, r) in recs.iter().enumerate() {
        for t in r.taints.iter() {
            let digits: Vec<(i32, i32)> = t
                .marks
                .iter()
                .filter_map(|m| {
                    let s = shifts.iter().find(|s| s.reg == m.reg)?;
                    let v = s.map(m.val);
                    (v != m.val).then(|| m.nodes.iter().copied().zip(digit_tokens(v)))
                })
                .flatten()
                .collect();
            if digits.is_empty() || (j > 0 && holds(&recs[j - 1], t)) {
                continue;
            }
            let mut j2 = j;
            while j2 + 1 < recs.len() && holds(&recs[j2 + 1], t) {
                j2 += 1;
            }
            out.push((j, j2, digits));
        }
    }
    out
}

/// The jump (`incr`): put the shifts in every kept state of the old run
/// from the convergence point `old` up to the barrier's checkpoint `upto`
/// (`None`: to the end) -- each register's value, every mark's digits while
/// its list lives -- and in the records. `rec_old` is
/// the old run's record at `old` (the jump's record there is the new
/// run's, whose lists are at other places).
pub fn apply(
    g: &mut Globals,
    old: crate::arena::CheckpointId,
    upto: Option<crate::arena::CheckpointId>,
    rec_old: &Rec,
    shifts: &[Shift],
) -> Result<(), String> {
    let base = g
        .arena
        .regions
        .iter()
        .find(|r| r.name == "mem")
        .map(|r| r.off)
        .ok_or("REG-SHIFT: no mem region")?;
    let word = |p: i32| base + p as usize * 8;
    for s in shifts {
        let d = s.delta;
        g.arena
            .map_upto(old, upto, word(s.leaf + 2), &move |v: u64| {
                (v & !0xffff_ffff) | u64::from((v as u32 as i32).wrapping_add(d) as u32)
            })?;
    }
    let chain = g.checkpoints();
    let at = chain
        .iter()
        .position(|&i| i == old)
        .ok_or("REG-SHIFT: the convergence point is not in the chain")?;
    // (RECONVERGE: the old run's states after a barrier `upto` stay its own)
    let end = match upto {
        Some(t) => {
            chain
                .iter()
                .position(|&i| i == t)
                .ok_or("REG-SHIFT: the barrier is not in the chain")?
                + 1
        }
        None => chain.len(),
    };
    let mut recs = vec![rec_old.clone()];
    for &id in &chain[at + 1..end.max(at + 1)] {
        recs.push(g.record_of(id)?.lines.regs);
    }
    for (j1, j2, digits) in digit_spans(&recs, shifts) {
        let offs: Vec<usize> = digits.iter().map(|d| word(d.0)).collect();
        let toks: Vec<u64> = digits.iter().map(|d| u64::from(d.1 as u32) << 32).collect();
        g.arena
            .map_span(chain[at + j1], chain[at + j2], &offs, &|i, v| {
                (v & 0xffff_ffff) | toks[i]
            })?;
    }
    let first = shifted(rec_old, shifts).taints;
    g.patch_record(old, &mut |r| r.lines.regs.taints = first.clone());
    g.patch_records_upto(old, upto, &mut |r| {
        r.lines.regs = shifted(&r.lines.regs, shifts)
    });
    Ok(())
}

/// A record's register part in the new numbering (the jump's patch of the
/// kept records).
pub fn shifted(r: &Rec, shifts: &[Shift]) -> Rec {
    let mut out = r.clone();
    for x in out.range.iter_mut() {
        if let Some(s) = shifts.iter().find(|s| s.reg == x.0) {
            x.1 += s.delta;
            x.2 += s.delta;
        }
    }
    let changes = |t: &Taint| {
        t.marks.iter().any(|m| {
            shifts
                .iter()
                .any(|s| s.reg == m.reg && s.map(m.val) != m.val)
        })
    };
    if r.taints.iter().any(|t| changes(t)) {
        out.taints = Arc::new(
            r.taints
                .iter()
                .map(|t| {
                    if !changes(t) {
                        return t.clone();
                    }
                    let mut u = (**t).clone();
                    for m in u.marks.iter_mut() {
                        if let Some(s) = shifts.iter().find(|s| s.reg == m.reg) {
                            m.val = s.map(m.val);
                        }
                    }
                    Arc::new(u)
                })
                .collect(),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_and_carries() {
        assert_eq!(ndigits(7), 1);
        assert_eq!(ndigits(3773), 4);
        assert_eq!(ndigits(10000), 5);
        assert_eq!(digit_tokens(307), vec![3123, 3120, 3127]);
        let s = Shift {
            reg: 1,
            delta: 4,
            t: 100,
            vo: 3773,
            leaf: 0,
        };
        assert!(s.carries(3773));
        assert!(!s.carries(9997)); // 10001: five digits
        assert!(!s.carries(99)); // below t
        assert!(s.carries_range(3773, 9995));
        assert!(!s.carries_range(3773, 9996));
        assert!(!s.carries_range(9000, 10050)); // both cross
        assert_eq!(s.map(3773), 3777);
        assert_eq!(s.map(50), 50);
        let back = Shift { delta: -4, ..s };
        assert!(!back.carries(10002)); // 9998
        assert!(back.carries_range(10004, 20000));
    }

    #[test]
    fn analyze_finds_the_threshold() {
        let t = |head, reg, val| {
            Arc::new(Taint {
                head,
                first: head + 1,
                marks: vec![Mark {
                    off: 5,
                    reg,
                    val,
                    nodes: vec![0; ndigits(val) as usize],
                }],
            })
        };
        // an old mark (12, equal and unvisited), a shifted one (paired)
        let o = vec![t(10, 7, 12), t(20, 7, 3770)];
        let n = vec![t(10, 7, 12), t(30, 7, 3774)];
        let f = Found {
            sa: vec![(7, 99, 3773, 3777)],
            marks: vec![(7, 3770, 3774)],
            visited: vec![(20, 30)],
            mismatch: None,
        };
        let s = analyze(&f, &o, &n).unwrap();
        assert_eq!(
            s,
            vec![Shift {
                reg: 7,
                delta: 4,
                t: 13,
                vo: 3773,
                leaf: 99
            }]
        );
        // a mark shifted by another amount
        let f2 = Found {
            marks: vec![(7, 3770, 3772)],
            ..f.clone()
        };
        assert!(analyze(&f2, &o, &n).is_err());
        // an unshifted mark above a shifted one
        let o3 = vec![t(10, 7, 3771), t(20, 7, 3770)];
        let n3 = vec![t(10, 7, 3771), t(30, 7, 3774)];
        assert!(analyze(&f, &o3, &n3).is_err());
        // a marked list of the new state the old lacks
        let n4 = vec![t(10, 7, 12), t(30, 7, 3774), t(40, 7, 5)];
        assert!(analyze(&f, &o, &n4).is_err());
        // no register differs: nothing to check
        let f5 = Found {
            sa: vec![],
            marks: vec![(7, 5, 5)],
            visited: vec![],
            mismatch: Some("x".into()),
        };
        assert_eq!(analyze(&f5, &o, &n4).unwrap(), vec![]);
    }
}
