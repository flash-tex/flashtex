//! The register log (lane xe-incr): every access to the count, dimen, skip
//! and muskip registers, and to macros' meanings, for the convergence test
//! (`crate::conv`).
//!
//! An edit can leave a register with another value at a page checkpoint
//! where the two runs are otherwise the same: xeCJK keeps the last kern and
//! bound of its punctuation in `\l__xeCJK_last_kern_dim` and
//! `\l__xeCJK_last_bound_dim`, which a paragraph that starts with full-width
//! punctuation sets at the outer level, and which later text only sets
//! inside groups (saving and restoring the outer value). The runs then never
//! compare equal, and typing at such a place typesets every later page.
//!
//! The old run's later pages are still the new run's while the old run does
//! not read the value it had: `changes/regtrack.ch` reports every read of a
//! register's value, every word definition and every restore at a group's
//! end ([`Globals::flashtex_reg_read`], [`Globals::flashtex_reg_define`],
//! [`Globals::flashtex_reg_restore`]); the run's [`Log`] keeps them in
//! order, and each page checkpoint its length (`PageCk::regs`).
//! [`follow`] takes the differing value through the old run's events from
//! the comparison point: a local definition in a group saves it on the save
//! stack and the group's end puts it back, a definition at its own level or
//! a global one ends it. The old run's checkpoints up to the first event
//! that reads it, or up to one that holds it anywhere but in its register,
//! are the new run's with the register set to the new value (the jump puts
//! it there, `Arena::set_from`).
//!
//! Skip and muskip registers 0..255 (lane xe-incr-2) hold glue pointers
//! (xeCJK's `\l__xeCJK_last_skip`, `\skip52`), logged alike
//! ([`Globals::flashtex_reg_define_ptr`] for `eq_define`). A pointer cannot
//! be put into every kept state with one word: the jump leaves the old
//! run's value there and gives each checkpoint it takes over a [`Fix`],
//! which a restore puts in ([`Globals::put_fixes`]). Macros' token lists
//! (xeCJK's and expl3's scratch macros) are followed alike: their reads are
//! where the program uses the tokens ([`Globals::flashtex_cs_read`]), and a
//! group's end is logged ([`Globals::flashtex_reg_group_end`]), where a
//! definition e-TeX did not save in the old run, because the location had
//! that value, gives the new run's saved value back ([`Loc::NewSlot`]).
//!
//! e-TeX's sparse count and dimen registers (above 255, xeCJK's last
//! penalty) are elements in `mem`, known by their address ([`sa_key`]),
//! with their own hooks ([`Globals::flashtex_sa_read`],
//! [`Globals::flashtex_sa_define`], [`Globals::flashtex_sa_restore`]): a
//! saved value is restored at its group's level.
//!
//! `FLASHTEX_REGTRACK=off` turns the rule off (nothing is logged).

use crate::generated::consts::{
    active_base, count_base, eqtb_size, glue_base, int_base, level_one, lo_mem_stat_max,
    mu_skip_base, scaled_base, skip_base, tracing_assigns_code,
};
use crate::generated::Globals;

/// One access to a register or a control sequence's meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ev {
    /// The `eqtb` location ([`key_of`]), a sparse register's element
    /// ([`sa_key`]), or 0 for a group's end.
    pub key: u32,
    pub kind: u8,
    /// `save_ptr` then (a definition's save, a restore's slot); for a
    /// sparse register, the group's level.
    pub slot: u32,
    /// A definition's value (a pointer's: the pointer).
    pub w: i32,
}

/// The value is read.
pub const READ: u8 = 1;
/// A definition, with these bits: global; no save (the location's save
/// level is the current level, or the level is one); e-TeX mode (a
/// definition to the value it has does nothing); the old value is `w`.
pub const DEFINE: u8 = 2;
pub const GLOBAL: u8 = 4;
pub const LEVEL_EQ: u8 = 8;
pub const ETEX: u8 = 16;
pub const EQ_OLD: u8 = 32;
/// `unsave` at the location's save entry `slot`: restored (else retained:
/// a global definition in the group keeps its value).
pub const RESTORE: u8 = 64;
pub const RESTORED: u8 = 128;
/// `unsave` ends a group (key 0; `slot`: `save_ptr` after), with
/// `\tracingrestores` on ([`TRACED`]).
pub const GROUP_END: u8 = 8;
pub const TRACED: u8 = 16;

/// At most this many events are kept per run (16 bytes each): past it the
/// log stops and the rule refuses (`Log::full_at`).
const CAP: usize = 1 << 23;

/// A run's register log.
#[derive(Clone, Debug, Default)]
pub struct Log {
    /// Logging (a resident run that takes page checkpoints).
    pub on: bool,
    pub ev: Vec<Ev>,
    /// Where the log stopped, if it did.
    pub full_at: Option<usize>,
    /// Each location's last event since the last page checkpoint was a
    /// read (another read adds nothing to [`follow`]), by key; the words of
    /// it set since.
    read_last: Vec<u64>,
    dirty: Vec<u32>,
    /// The locations defined to the value they had since the last page
    /// checkpoint (`EQ_OLD`): a group's end can give the new run's saved
    /// value back there ([`Loc::NewSlot`]), so it makes their next read
    /// count again.
    eq_old: Vec<u32>,
}

impl Log {
    /// A read of `key`'s value.
    #[inline]
    pub fn read(&mut self, key: u32) {
        let (w, b) = ((key >> 6) as usize, 1u64 << (key & 63));
        if self.read_last.get(w).is_some_and(|x| x & b != 0) {
            return;
        }
        self.push(Ev {
            key,
            kind: READ,
            slot: 0,
            w: 0,
        });
    }

    #[cold]
    fn push(&mut self, e: Ev) {
        if self.full_at.is_some() {
            return;
        }
        let (w, b) = ((e.key >> 6) as usize, 1u64 << (e.key & 63));
        if self.read_last.len() <= w {
            self.read_last.resize(w + 1, 0);
        }
        if e.key == 0 {
            for &k in &self.eq_old {
                self.read_last[(k >> 6) as usize] &= !(1u64 << (k & 63));
            }
        } else if e.kind & DEFINE != 0 && e.kind & EQ_OLD != 0 && !self.eq_old.contains(&e.key) {
            self.eq_old.push(e.key);
        }
        let x = &mut self.read_last[w];
        if e.kind == READ {
            if *x & b != 0 {
                return;
            }
            if *x == 0 {
                self.dirty.push(w as u32);
            }
            *x |= b;
        } else {
            *x &= !b;
        }
        if self.ev.len() >= CAP {
            self.full_at = Some(self.ev.len());
            return;
        }
        self.ev.push(e);
    }

    /// The log up to `n` events, to go on recording into.
    pub fn prefix(&self, n: usize) -> Log {
        let n = n.min(self.ev.len());
        Log {
            on: true,
            ev: self.ev[..n].to_vec(),
            full_at: self.full_at.filter(|&f| f <= n),
            read_last: vec![],
            dirty: vec![],
            eq_old: vec![],
        }
    }

    /// A page checkpoint: [`follow`] may start here, so the next read of
    /// each location is logged.
    pub fn at_checkpoint(&mut self) {
        for &w in &self.dirty {
            self.read_last[w as usize] = 0;
        }
        self.dirty.clear();
        self.eq_old.clear();
    }

    /// Whether the events `a..b` are all kept. (A page checkpoint taken
    /// after the log stopped records its length, which is where it stopped:
    /// a range that ends there may have lost events, so it is not whole.)
    pub fn whole(&self, a: usize, b: usize) -> bool {
        a <= b && b <= self.ev.len() && self.full_at.is_none_or(|f| f > b)
    }
}

/// Whether the rule is on (`FLASHTEX_REGTRACK=off` turns it off).
pub fn enabled() -> bool {
    std::env::var("FLASHTEX_REGTRACK").as_deref() != Ok("off")
}

/// The key the log knows `eqtb` location `p` by, if it knows it: the count,
/// dimen, skip and muskip registers 0..255 and the control sequences
/// (regions 1 and 2, and those above `eqtb_size`).
pub fn key_of(p: i32) -> Option<u32> {
    let reg = |b: i32| (b..b + 256).contains(&p);
    (reg(count_base)
        || reg(scaled_base)
        || reg(skip_base)
        || reg(mu_skip_base)
        || (active_base..glue_base).contains(&p)
        || p > eqtb_size)
        .then_some(p as u32)
}

/// Sparse count and dimen registers (e-TeX's, above 255) are known by
/// their element's address in `mem` plus this.
pub const SA_BASE: u32 = 1 << 24;

/// The key of sparse register element `q`.
pub fn sa_key(q: i32) -> u32 {
    SA_BASE + q as u32
}

/// Whether `key` is a count or dimen register (a word), 0..255.
pub fn is_word(key: u32) -> bool {
    let p = key as i32;
    (count_base..count_base + 256).contains(&p) || (scaled_base..scaled_base + 256).contains(&p)
}

/// Whether `key` is a skip or muskip register (a glue pointer).
pub fn is_glue(key: u32) -> bool {
    let p = key as i32;
    (skip_base..skip_base + 256).contains(&p) || (mu_skip_base..mu_skip_base + 256).contains(&p)
}

/// Whether `key` is a control sequence's meaning.
pub fn is_cs(key: u32) -> bool {
    let p = key as i32;
    (active_base..glue_base).contains(&p) || p > eqtb_size
}

/// A register's name, for notes (`count12`), or a control sequence's
/// location (`cs1180000`).
pub fn name_of(key: u32) -> String {
    if key >= SA_BASE {
        return format!("sparse register at {}", key - SA_BASE);
    }
    let p = key as i32;
    for (b, n) in [
        (count_base, "count"),
        (scaled_base, "dimen"),
        (skip_base, "skip"),
        (mu_skip_base, "muskip"),
    ] {
        if (b..b + 256).contains(&p) {
            return format!("{n}{}", p - b);
        }
    }
    format!("cs{p}")
}

/// Whether glue pointer `p` is one of the static specifications
/// (`zero_glue` .. `fil_neg_glue`, xetex.web §162), which no run allocates.
pub fn static_glue(p: i32) -> bool {
    (0..=lo_mem_stat_max).contains(&p)
}

impl Globals {
    fn eqtb_int(&self, p: i32) -> i32 {
        self.eqtb[crate::ix::U((p - 1) as usize)].int()
    }

    fn xeq(&self, p: i32) -> u16 {
        self.xeq_level[crate::ix::U((p - int_base) as usize)] as u16
    }

    /// `eqtb[p]`'s value is read (`changes/regtrack.ch`).
    #[inline(never)]
    pub fn flashtex_reg_read(&mut self, p: i32) {
        if !self.host.regs.on {
            return;
        }
        if let Some(key) = key_of(p) {
            self.host.regs.read(key);
        }
    }

    /// Control sequence `p`'s meaning is read (`get_next` and the few
    /// others that look one up, `changes/regtrack.ch`): the fast path of
    /// [`flashtex_reg_read`](Self::flashtex_reg_read), for every token.
    #[inline]
    pub fn flashtex_cs_read(&mut self, p: i32) {
        if self.host.regs.on && p >= active_base {
            self.host.regs.read(p as u32);
        }
    }

    /// `eq_word_define(p, w)` (`g = 0`) or `geq_word_define(p, w)` (`g =
    /// 1`) begins. (`\tracingassigns` shows the old value first: a read.)
    #[inline(never)]
    pub fn flashtex_reg_define(&mut self, p: i32, w: i32, g: i32) {
        if !self.host.regs.on {
            return;
        }
        let Some(key) = key_of(p) else {
            return;
        };
        if self.eqtb_int(int_base + tracing_assigns_code) > 0 {
            self.host.regs.read(key);
        }
        let mut kind = DEFINE;
        if g == 1 {
            kind |= GLOBAL;
        }
        if self.xeq(p) == self.cur_level as u16 {
            kind |= LEVEL_EQ;
        }
        if self.eTeX_mode == 1 {
            kind |= ETEX;
        }
        if self.eqtb_int(p) == w {
            kind |= EQ_OLD;
        }
        let slot = self.save_ptr as u32;
        self.host.regs.push(Ev { key, kind, slot, w });
    }

    /// `eq_define(p, t, e)` (`g = 0`) or `geq_define(p, t, e)` (`g = 1`)
    /// begins, at a skip register's or a control sequence's location: as
    /// [`flashtex_reg_define`](Self::flashtex_reg_define), with the
    /// pointer `e` for the value (e-TeX's test: the same type and pointer).
    /// (`eq_define` saves nothing at level one.)
    #[inline(never)]
    pub fn flashtex_reg_define_ptr(&mut self, p: i32, t: i32, e: i32, g: i32) {
        if !self.host.regs.on {
            return;
        }
        let Some(key) = key_of(p) else {
            return;
        };
        if self.eqtb_int(int_base + tracing_assigns_code) > 0 {
            self.host.regs.read(key);
        }
        let hh = self.eqtb[crate::ix::U((p - 1) as usize)].hh();
        let mut kind = DEFINE;
        if g == 1 {
            kind |= GLOBAL;
        }
        if hh.b1() == self.cur_level || self.cur_level == level_one {
            kind |= LEVEL_EQ;
        }
        if self.eTeX_mode == 1 {
            kind |= ETEX;
        }
        if hh.b0() == t && hh.rh() == e {
            kind |= EQ_OLD;
        }
        let slot = self.save_ptr as u32;
        self.host.regs.push(Ev {
            key,
            kind,
            slot,
            w: e,
        });
    }

    /// `unsave` has ended a group (`changes/regtrack.ch`).
    #[inline(never)]
    pub fn flashtex_reg_group_end(&mut self) {
        if !self.host.regs.on {
            return;
        }
        let mut kind = GROUP_END;
        if self.eqtb_int(int_base + crate::generated::consts::tracing_restores_code) > 0 {
            kind |= TRACED;
        }
        let slot = self.save_ptr as u32;
        self.host.regs.push(Ev {
            key: 0,
            kind,
            slot,
            w: self.cur_level,
        });
    }

    /// Sparse register element `q` if it is a count or dimen register's.
    fn sa_word(&self, q: i32) -> Option<u32> {
        use crate::generated::consts::dimen_val_limit;
        if q <= lo_mem_stat_max || q as usize >= self.mem.len() {
            return None;
        }
        let i = self.mem[crate::ix::U(q as usize)].hh().b0();
        (i < dimen_val_limit).then(|| sa_key(q))
    }

    /// A sparse count or dimen register's value is read
    /// (`changes/regtrack.ch`).
    #[inline(never)]
    pub fn flashtex_sa_read(&mut self, q: i32) {
        if !self.host.regs.on {
            return;
        }
        if let Some(key) = self.sa_word(q) {
            self.host.regs.read(key);
        }
    }

    /// `sa_w_def(q, w)` (`g = 0`) or `gsa_w_def(q, w)` (`g = 1`) begins:
    /// as [`flashtex_reg_define`](Self::flashtex_reg_define), for an
    /// element of e-TeX's sparse arrays, which saves the value with the
    /// group's level (`sa_level`, the restore's slot) and compares it
    /// first in every mode.
    #[inline(never)]
    pub fn flashtex_sa_define(&mut self, q: i32, w: i32, g: i32) {
        if !self.host.regs.on {
            return;
        }
        let Some(key) = self.sa_word(q) else {
            return;
        };
        if self.eqtb_int(int_base + tracing_assigns_code) > 0 {
            self.host.regs.read(key);
        }
        let ix = crate::ix::U(q as usize);
        let mut kind = DEFINE | ETEX;
        if g == 1 {
            kind |= GLOBAL;
        }
        if self.mem[ix].hh().b1() == self.cur_level {
            kind |= LEVEL_EQ;
        }
        if self.mem[crate::ix::U(q as usize + 2)].int() == w {
            kind |= EQ_OLD;
        }
        let slot = self.cur_level as u32;
        self.host.regs.push(Ev { key, kind, slot, w });
    }

    /// `sa_restore` comes to sparse register element `q`'s saved value
    /// (of the group at `sa_level`): restores it, or keeps the global one.
    #[inline(never)]
    pub fn flashtex_sa_restore(&mut self, q: i32) {
        if !self.host.regs.on {
            return;
        }
        let Some(key) = self.sa_word(q) else {
            return;
        };
        let mut kind = RESTORE;
        if self.mem[crate::ix::U(q as usize)].hh().b1() != level_one {
            kind |= RESTORED;
        }
        let slot = self.sa_level as u32;
        self.host.regs.push(Ev {
            key,
            kind,
            slot,
            w: 0,
        });
    }

    /// `unsave` comes to the save entry of `eqtb[p]` (at `save_ptr`):
    /// restores it, or keeps the global value.
    #[inline(never)]
    pub fn flashtex_reg_restore(&mut self, p: i32) {
        if !self.host.regs.on {
            return;
        }
        let Some(key) = key_of(p) else {
            return;
        };
        let mut kind = RESTORE;
        let level = if !(int_base..=eqtb_size).contains(&p) {
            self.eqtb[crate::ix::U((p - 1) as usize)].hh().b1() as u16
        } else {
            self.xeq(p)
        };
        if level != level_one as u16 {
            kind |= RESTORED;
        }
        let slot = self.save_ptr as u32;
        self.host.regs.push(Ev {
            key,
            kind,
            slot,
            w: 0,
        });
    }
}

/// A skip register's value as a run that took over another run's page
/// checkpoints has it (`crate::conv`): a static specification, or the four
/// words of a specification of its own (its reference count `null`: the
/// register holds the only reference).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GlueVal {
    Static(i32),
    Spec([u64; 4]),
}

/// A pointer value a [`Fix`] puts in: a skip register's glue, or a macro's
/// token list (its tokens, after the reference count, which is `null`: the
/// location holds the only reference).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Val {
    Glue(GlueVal),
    Toks(Vec<i32>),
}

/// Where a [`Fix`]'s value is: in `eqtb`, or saved on the save stack (the
/// word at that position) by a definition in a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    Eqtb(i32),
    Save(i32),
}

/// A kept page checkpoint's pointer value (a skip register's, a macro's
/// meaning) whose word-space value is the old run's while the run that
/// owns the checkpoint has `val` there: the convergence jump took the old
/// run's later states over where the old run never reads it
/// (`crate::conv`), and a restore of the checkpoint puts `val` in
/// ([`Globals::put_fixes`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    /// The `eqtb` location whose value it is ([`key_of`]).
    pub key: u32,
    pub at: At,
    pub val: Val,
}

/// A memory word's `rh` half (`link`, `equiv`, a glue reference count).
pub fn rh_of(w: u64) -> i32 {
    w as u32 as i32
}

/// A memory word's `lh` half (`info`, a token list's reference count).
pub fn lh_of(w: u64) -> i32 {
    (w >> 32) as u32 as i32
}

/// Word `w` with its `rh` half `v`.
pub fn with_rh(w: u64, v: i32) -> u64 {
    w & !0xffff_ffff | v as u32 as u64
}

/// A memory word of halves `lh` and `rh`.
pub fn hh(lh: i32, rh: i32) -> u64 {
    (lh as u32 as u64) << 32 | rh as u32 as u64
}

/// `fixes` with `keys`' fixes replaced by `new`.
pub fn merge_fixes(fixes: &[Fix], keys: &[u32], new: &[Fix]) -> Vec<Fix> {
    let mut v: Vec<Fix> = fixes
        .iter()
        .filter(|f| !keys.contains(&f.key))
        .cloned()
        .collect();
    v.extend_from_slice(new);
    v
}

/// XeTeX's `null` (`min_halfword`).
pub const NULL: i32 = -0x0FFF_FFFF;

impl Globals {
    /// Put each fix's value where it is, as a definition puts a value: the
    /// new value's reference taken (a static specification's count raised;
    /// a specification of the value's words allocated with `get_node`, a
    /// token list with `get_avail`), the old one's dropped
    /// (`delete_glue_ref`, `delete_token_ref`). The type and level stay.
    pub fn put_fixes(&mut self, fixes: &[Fix]) {
        use crate::generated::consts::glue_spec_size;
        use crate::generated::types::memory_word;
        for f in fixes {
            let word = match f.at {
                At::Eqtb(p) => self.eqtb[crate::ix::U((p - 1) as usize)].to_bits(),
                At::Save(s) => self.save_stack[crate::ix::U(s as usize)].to_bits(),
            };
            let old = rh_of(word);
            let new = match &f.val {
                Val::Glue(GlueVal::Static(s)) => {
                    // (`add_glue_ref`: the count is the word's `rh`)
                    let ix = crate::ix::U(*s as usize);
                    let w = self.mem[ix].to_bits();
                    self.mem[ix] = memory_word::from_bits(with_rh(w, rh_of(w).wrapping_add(1)));
                    *s
                }
                Val::Glue(GlueVal::Spec(ws)) => {
                    let q = self.get_node(glue_spec_size);
                    for (k, &b) in ws.iter().enumerate() {
                        self.mem[crate::ix::U(q as usize + k)] = memory_word::from_bits(b);
                    }
                    q
                }
                Val::Toks(ts) => {
                    let q = self.get_avail();
                    self.mem[crate::ix::U(q as usize)] = memory_word::from_bits(hh(NULL, NULL));
                    let mut r = q;
                    for &t in ts {
                        let s = self.get_avail();
                        self.mem[crate::ix::U(s as usize)] = memory_word::from_bits(hh(t, NULL));
                        let w = self.mem[crate::ix::U(r as usize)].to_bits();
                        self.mem[crate::ix::U(r as usize)] = memory_word::from_bits(with_rh(w, s));
                        r = s;
                    }
                    q
                }
            };
            let w = memory_word::from_bits(with_rh(word, new));
            match f.at {
                At::Eqtb(p) => self.eqtb[crate::ix::U((p - 1) as usize)] = w,
                At::Save(s) => self.save_stack[crate::ix::U(s as usize)] = w,
            }
            match f.val {
                Val::Glue(_) => self.delete_glue_ref(old),
                Val::Toks(_) => self.delete_token_ref(old),
            }
        }
    }
}

/// Why [`follow`] stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// At the last checkpoint given.
    End,
    /// The old run reads the value.
    Read,
    /// A definition in a group where one run would save the value and the
    /// other not (one of them defines it to the value it has).
    Equal,
    /// A checkpoint holds the value on the save stack.
    Saved,
    /// The old run defines the location at the value's level, or drops the
    /// value at a group's end: the runs are the same again from there.
    Killed,
}

/// Where the followed value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loc {
    Eqtb,
    /// Saved on the save stack, at this position.
    Slot(u32),
    /// Saved at this position in the new run only: the old run defined the
    /// location to the value it had, which e-TeX does not save, in a group
    /// where both runs now have that value. The group's end
    /// ([`GROUP_END`]) puts it back.
    NewSlot(u32),
    /// Saved at this position in the old run only: the old run defined the
    /// location to the new run's value.
    OldSlot(u32),
    Gone,
}

/// Follow location `key`'s value at the comparison point, which is at
/// `start` there and which the new run has as `v_new` (and the old run
/// otherwise), through the old run's events `ev` from there on. (A
/// pointer's `v_new` is the pointer where that is a static glue
/// specification, which a definition can name too; else `None`: a value of
/// the new run's own, which nothing but a read could hand to a definition.)
/// `bounds[k]`: how many of `ev` come before the old run's `k+1`th later
/// page checkpoint. Returns where the value is at each of those checkpoints
/// before anything reads it, and why it stops there; after a
/// [`Stop::Killed`] the value is nowhere.
pub fn trace(
    ev: &[Ev],
    bounds: &[usize],
    key: u32,
    v_new: Option<i32>,
    start: Loc,
) -> (Vec<Loc>, Stop) {
    let mut loc = start;
    let mut at = 0;
    let mut locs = vec![];
    for &b in bounds {
        for e in ev[at.min(b)..b]
            .iter()
            .filter(|e| e.key == key || e.key == 0)
        {
            if e.key == 0 {
                // a group's end: the new run's own save comes back
                if e.kind & GROUP_END != 0 {
                    if let Loc::NewSlot(s) = loc {
                        // (never a sparse register's: see the definition)
                        if e.slot < s {
                            if e.kind & TRACED != 0 {
                                return (locs, Stop::Read);
                            }
                            loc = Loc::Eqtb;
                        }
                    }
                }
                continue;
            }
            if e.kind == READ {
                if loc == Loc::Eqtb {
                    return (locs, Stop::Read);
                }
            } else if e.kind & DEFINE != 0 {
                if e.kind & GLOBAL != 0 && matches!(loc, Loc::NewSlot(_) | Loc::OldSlot(_)) {
                    loc = Loc::Gone;
                } else if loc != Loc::Eqtb {
                    continue;
                } else if e.kind & (GLOBAL | LEVEL_EQ) != 0 {
                    // (in e-TeX mode a definition to the value the location
                    // has does nothing: the value is `w` in both runs)
                    loc = Loc::Gone;
                } else if e.kind & ETEX != 0 && (e.kind & EQ_OLD != 0 || Some(e.w) == v_new) {
                    // one run saves the value and the other not. A sparse
                    // register's save is a node in `mem` (`sa_save`), made
                    // on the definition's line: in one run only, it moves
                    // the display list's span numbers after it (and `mem`'s
                    // layout), which the other run's later pages keep
                    if key >= SA_BASE {
                        return (locs, Stop::Equal);
                    }
                    loc = if e.kind & EQ_OLD != 0 {
                        Loc::NewSlot(e.slot)
                    } else {
                        Loc::OldSlot(e.slot)
                    };
                } else {
                    loc = Loc::Slot(e.slot);
                }
            } else if e.kind & RESTORE != 0 {
                let restored = e.kind & RESTORED != 0;
                loc = match loc {
                    Loc::Slot(s) | Loc::OldSlot(s) if s == e.slot => {
                        if restored {
                            Loc::Eqtb
                        } else {
                            Loc::Gone
                        }
                    }
                    Loc::Eqtb if restored => Loc::Gone,
                    l => l,
                };
            }
            if loc == Loc::Gone {
                return (locs, Stop::Killed);
            }
        }
        at = b;
        // (a checkpoint inside the group: the runs' save stacks differ)
        if matches!(loc, Loc::NewSlot(_) | Loc::OldSlot(_)) {
            return (locs, Stop::Equal);
        }
        locs.push(loc);
    }
    (locs, Stop::End)
}

/// [`trace`] from the location itself, up to the first checkpoint that
/// holds the value elsewhere ([`Stop::Saved`]): how many checkpoints hold
/// it unread in its location, and why it stops there.
pub fn follow(ev: &[Ev], bounds: &[usize], key: u32, v_new: Option<i32>) -> (usize, Stop) {
    let (locs, stop) = trace(ev, bounds, key, v_new, Loc::Eqtb);
    match locs.iter().position(|l| *l != Loc::Eqtb) {
        Some(k) => (k, Stop::Saved),
        None => (locs.len(), stop),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: u8, slot: u32, w: i32) -> Ev {
        Ev {
            key: 7,
            kind,
            slot,
            w,
        }
    }

    #[test]
    fn a_log_that_stopped_is_not_whole_to_a_later_checkpoint() {
        // (lane fuzz-xe: a TikZ-heavy document filled the log before its
        // last pages; their checkpoints recorded the length it stopped at,
        // and the range to them passed as whole, so reads it dropped there
        // were missed and the jump kept the old run's value)
        let mut log = Log {
            on: true,
            ..Log::default()
        };
        for k in 0..CAP {
            log.push(ev(DEFINE | GLOBAL, 0, k as i32));
        }
        assert_eq!(log.full_at, None);
        assert!(log.whole(0, CAP));
        // a read past the cap is dropped; a later checkpoint records CAP
        log.push(ev(READ, 0, 0));
        assert_eq!(log.full_at, Some(CAP));
        assert!(!log.whole(0, log.ev.len()));
        assert!(log.whole(0, CAP - 1));
    }

    #[test]
    fn a_value_saved_and_restored_in_groups_stays_unread() {
        let local = DEFINE | ETEX;
        let es = [
            ev(local, 10, 5),
            ev(READ, 0, 0),
            ev(RESTORE | RESTORED, 10, 0),
            ev(local, 12, 6),
            ev(RESTORE | RESTORED, 12, 0),
        ];
        assert_eq!(follow(&es, &[3, 5], 7, Some(1)), (2, Stop::End));
        // (another register's events do not count)
        let other = [Ev {
            key: 8,
            ..ev(READ, 0, 0)
        }];
        assert_eq!(follow(&other, &[1], 7, Some(1)), (1, Stop::End));
    }

    #[test]
    fn a_read_a_kill_or_a_checkpoint_in_the_group_stops_it() {
        let local = DEFINE | ETEX;
        assert_eq!(
            follow(&[ev(READ, 0, 0)], &[0, 1], 7, Some(1)),
            (1, Stop::Read)
        );
        assert_eq!(
            follow(&[ev(DEFINE | LEVEL_EQ, 3, 2)], &[1], 7, Some(1)),
            (0, Stop::Killed)
        );
        assert_eq!(
            follow(&[ev(DEFINE | GLOBAL, 3, 2)], &[1], 7, Some(1)),
            (0, Stop::Killed)
        );
        assert_eq!(
            follow(&[ev(local, 3, 2)], &[1], 7, Some(1)),
            (0, Stop::Saved)
        );
        // the old run's value, or the new one, is the definition's: one run
        // saves, the other not
        assert_eq!(
            follow(&[ev(local | EQ_OLD, 3, 2)], &[1], 7, Some(1)),
            (0, Stop::Equal)
        );
        assert_eq!(
            follow(&[ev(local, 3, 1)], &[1], 7, Some(1)),
            (0, Stop::Equal)
        );
        // a global definition in the group: the group's end keeps it
        let es = [
            ev(local, 3, 2),
            ev(DEFINE | GLOBAL, 5, 4),
            ev(RESTORE, 3, 0),
        ];
        assert_eq!(follow(&es, &[3], 7, Some(1)), (0, Stop::Killed));
        // a restore of an enclosing group's entry overwrites the register
        assert_eq!(
            follow(&[ev(RESTORE | RESTORED, 2, 0)], &[1], 7, Some(1)),
            (0, Stop::Killed)
        );
        // a read of the group's own value is no read of the old one
        let es = [
            ev(local, 3, 2),
            ev(READ, 0, 0),
            ev(RESTORE | RESTORED, 3, 0),
            ev(READ, 0, 0),
        ];
        assert_eq!(follow(&es, &[3, 4], 7, Some(1)), (1, Stop::Read));
    }

    #[test]
    fn a_sparse_register_saved_in_one_run_only_stops_it() {
        // (its save is a node in `mem`, made in one run only)
        let local = DEFINE | ETEX;
        let sa = |kind: u8, w: i32| Ev {
            key: SA_BASE + 1165,
            kind,
            slot: 2,
            w,
        };
        let new_only = [
            sa(local | EQ_OLD, 0),
            Ev {
                key: 0,
                kind: GROUP_END,
                slot: 0,
                w: 1,
            },
        ];
        assert_eq!(
            follow(&new_only, &[2], SA_BASE + 1165, Some(7)),
            (0, Stop::Equal)
        );
        let old_only = [sa(local, 7)];
        assert_eq!(
            follow(&old_only, &[1], SA_BASE + 1165, Some(7)),
            (0, Stop::Equal)
        );
        // (a register 0..255's is a save stack entry: followed to the end)
        let es = [
            ev(local | EQ_OLD, 3, 2),
            Ev {
                key: 0,
                kind: GROUP_END,
                slot: 2,
                w: 1,
            },
        ];
        assert_eq!(follow(&es, &[2], 7, Some(1)), (1, Stop::End));
    }

    #[test]
    fn a_saved_value_is_followed_through_its_restore() {
        let local = DEFINE | ETEX;
        // saved at slot 4 at the start, restored, then defined at its level
        let es = [
            ev(local, 6, 2),
            ev(RESTORE | RESTORED, 6, 0),
            ev(RESTORE | RESTORED, 4, 0),
            ev(DEFINE | LEVEL_EQ, 2, 3),
        ];
        assert_eq!(
            trace(&es, &[3, 4], 7, None, Loc::Slot(4)),
            (vec![Loc::Eqtb], Stop::Killed)
        );
        // a read while it is saved reads the group's value
        let es = [ev(READ, 0, 0), ev(RESTORE | RESTORED, 4, 0)];
        assert_eq!(
            trace(&es, &[1, 2], 7, None, Loc::Slot(4)),
            (vec![Loc::Slot(4), Loc::Eqtb], Stop::End)
        );
        // a global definition in the group: the saved value is dropped
        let es = [ev(DEFINE | GLOBAL, 5, 4), ev(RESTORE, 4, 0)];
        assert_eq!(
            trace(&es, &[2], 7, None, Loc::Slot(4)),
            (vec![], Stop::Killed)
        );
    }

    #[test]
    fn a_definition_to_one_run_s_value_is_followed_to_the_group_s_end() {
        let local = DEFINE | ETEX;
        // the old run's value again: the new run saves its own at 3
        let es = [
            ev(local | EQ_OLD, 3, 2),
            ev(READ, 0, 0),
            ev(local, 5, 4),
            ev(RESTORE | RESTORED, 5, 0),
            Ev {
                key: 0,
                ..ev(GROUP_END, 4, 0)
            },
            Ev {
                key: 0,
                ..ev(GROUP_END, 2, 0)
            },
        ];
        assert_eq!(
            trace(&es, &[6], 7, None, Loc::Eqtb),
            (vec![Loc::Eqtb], Stop::End)
        );
        // a checkpoint inside the group stops it
        assert_eq!(
            trace(&es, &[1, 6], 7, None, Loc::Eqtb),
            (vec![], Stop::Equal)
        );
        // the group's end traced: the new run would show its restore
        let mut traced = es;
        traced[5].kind |= TRACED;
        assert_eq!(
            trace(&traced, &[6], 7, None, Loc::Eqtb),
            (vec![], Stop::Read)
        );
        // the new run's value: the old run saves its own, and restores it
        let es = [
            ev(local, 3, 1),
            ev(READ, 0, 0),
            ev(RESTORE | RESTORED, 3, 0),
        ];
        assert_eq!(
            trace(&es, &[3], 7, Some(1), Loc::Eqtb),
            (vec![Loc::Eqtb], Stop::End)
        );
    }

    #[test]
    fn a_sparse_register_is_followed_by_its_group_s_level() {
        let key = sa_key(1570);
        let at = |kind, slot, w| Ev { key, kind, slot, w };
        let end = |level| Ev {
            key: 0,
            kind: GROUP_END,
            slot: 99,
            w: level,
        };
        // saved at level 3 (`sa_level`), restored at that group's end: an
        // inner group's end (to level 3) leaves it saved
        let es = [
            at(DEFINE | ETEX, 3, 1),
            at(READ, 0, 0),
            end(3),
            at(RESTORE | RESTORED, 3, 0),
            end(2),
            at(READ, 0, 0),
        ];
        assert_eq!(trace(&es, &[6], key, None, Loc::Eqtb), (vec![], Stop::Read));
        assert_eq!(
            trace(&es, &[5], key, None, Loc::Eqtb),
            (vec![Loc::Eqtb], Stop::End)
        );
        // the old run's value again at level 3: the new run would save its
        // own in a node of `mem` the old run does not have (`sa_save`), so
        // it stops there
        let es = [
            at(DEFINE | ETEX | EQ_OLD, 3, 2),
            end(3),
            at(READ, 0, 0),
            end(2),
        ];
        assert_eq!(
            trace(&es, &[4], key, None, Loc::Eqtb),
            (vec![], Stop::Equal)
        );
        assert_eq!(
            trace(&es, &[2, 4], key, None, Loc::Eqtb),
            (vec![], Stop::Equal)
        );
        assert!(name_of(key).contains("1570"));
    }

    #[test]
    fn a_read_after_a_group_s_end_counts_again_after_a_definition_to_the_old_value() {
        // (the old run's value again in a group: the new run saves its own,
        // which the group's end gives back; the read after it is the one
        // that reads the differing value)
        let mut log = Log {
            on: true,
            ..Log::default()
        };
        log.push(ev(DEFINE | ETEX | EQ_OLD, 3, 2));
        log.read(7);
        log.push(Ev {
            key: 0,
            ..ev(GROUP_END, 2, 0)
        });
        log.read(7);
        let n = log.ev.len();
        assert_eq!(
            trace(&log.ev, &[n], 7, None, Loc::Eqtb),
            (vec![], Stop::Read)
        );
    }

    #[test]
    fn locations_have_keys() {
        for p in [
            count_base,
            count_base + 255,
            scaled_base,
            skip_base + 3,
            mu_skip_base,
        ] {
            assert_eq!(key_of(p), Some(p as u32));
        }
        assert!(is_glue(key_of(skip_base + 52).unwrap()));
        assert!(is_word(key_of(scaled_base + 1).unwrap()));
        assert!(is_cs(key_of(active_base + 65).unwrap()));
        assert!(is_cs(key_of(eqtb_size + 1).unwrap()));
        assert_eq!(key_of(count_base + 256), None);
        // (past the dimen registers, `eqtb_size`: the hash's extra
        // control sequences)
        assert!(is_cs(key_of(scaled_base + 256).unwrap()));
        assert_eq!(key_of(glue_base), None);
        assert_eq!(name_of((skip_base + 52) as u32), "skip52");
    }
}
