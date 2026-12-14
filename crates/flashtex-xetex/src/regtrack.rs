//! The register log (lane xe-incr): every access to the count and dimen
//! registers 0..255, for the convergence test (`crate::conv`).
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
//! `FLASHTEX_REGTRACK=off` turns the rule off (nothing is logged).

use crate::generated::consts::{
    count_base, int_base, level_one, scaled_base, tracing_assigns_code,
};
use crate::generated::Globals;

/// One access to a register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ev {
    /// 0..=255: `\count`, 256..=511: `\dimen`.
    pub reg: u16,
    pub kind: u8,
    /// `save_ptr` then (a definition's save, a restore's slot).
    pub slot: u32,
    /// A definition's value.
    pub w: i32,
}

/// The value is read.
pub const READ: u8 = 1;
/// A word definition, with these bits: global; the register's save level
/// is the current level (no save); e-TeX mode (a definition to the value it
/// has does nothing); the old value is `w`.
pub const DEFINE: u8 = 2;
pub const GLOBAL: u8 = 4;
pub const LEVEL_EQ: u8 = 8;
pub const ETEX: u8 = 16;
pub const EQ_OLD: u8 = 32;
/// `unsave` at the register's save entry `slot`: restored (else retained:
/// a global definition in the group keeps its value).
pub const RESTORE: u8 = 64;
pub const RESTORED: u8 = 128;

/// At most this many events are kept per run (12 bytes each): past it the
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
    /// Each register's last event since the last page checkpoint was a
    /// read (another read adds nothing to [`follow`]).
    read_last: Vec<bool>,
}

impl Log {
    fn push(&mut self, e: Ev) {
        if self.full_at.is_some() {
            return;
        }
        if self.read_last.is_empty() {
            self.read_last = vec![false; 512];
        }
        let r = &mut self.read_last[e.reg as usize];
        if e.kind == READ && *r {
            return;
        }
        *r = e.kind == READ;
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
        }
    }

    /// A page checkpoint: [`follow`] may start here, so the next read of
    /// each register is logged.
    pub fn at_checkpoint(&mut self) {
        self.read_last.fill(false);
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

/// The register at `eqtb` location `p`, if it is one of 0..255.
pub fn reg_of(p: i32) -> Option<u16> {
    if (count_base..count_base + 256).contains(&p) {
        Some((p - count_base) as u16)
    } else if (scaled_base..scaled_base + 256).contains(&p) {
        Some((p - scaled_base + 256) as u16)
    } else {
        None
    }
}

/// The `eqtb` location of register `r` (the inverse of [`reg_of`]).
pub fn loc_of(r: u16) -> i32 {
    if r < 256 {
        count_base + r as i32
    } else {
        scaled_base + r as i32 - 256
    }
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
        if let Some(reg) = reg_of(p) {
            self.host.regs.push(Ev {
                reg,
                kind: READ,
                slot: 0,
                w: 0,
            });
        }
    }

    /// `eq_word_define(p, w)` (`g = 0`) or `geq_word_define(p, w)` (`g =
    /// 1`) begins. (`\tracingassigns` shows the old value first: a read.)
    #[inline(never)]
    pub fn flashtex_reg_define(&mut self, p: i32, w: i32, g: i32) {
        if !self.host.regs.on {
            return;
        }
        let Some(reg) = reg_of(p) else {
            return;
        };
        if self.eqtb_int(int_base + tracing_assigns_code) > 0 {
            self.host.regs.push(Ev {
                reg,
                kind: READ,
                slot: 0,
                w: 0,
            });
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
        self.host.regs.push(Ev { reg, kind, slot, w });
    }

    /// `unsave` comes to the save entry of `eqtb[p]` (at `save_ptr`):
    /// restores it, or keeps the global value.
    #[inline(never)]
    pub fn flashtex_reg_restore(&mut self, p: i32) {
        if !self.host.regs.on {
            return;
        }
        let Some(reg) = reg_of(p) else {
            return;
        };
        let mut kind = RESTORE;
        if self.xeq(p) != level_one as u16 {
            kind |= RESTORED;
        }
        let slot = self.save_ptr as u32;
        self.host.regs.push(Ev {
            reg,
            kind,
            slot,
            w: 0,
        });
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
    /// The old run defines the register at the value's level, or drops the
    /// value at a group's end: the runs are the same again from there.
    Killed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Loc {
    Eqtb,
    Slot(u32),
    Gone,
}

/// Follow register `reg`'s value at the comparison point, which the new
/// run has as `v_new` and the old run otherwise, through the old run's
/// events `ev` from there on. `bounds[k]`: how many of `ev` come before the
/// old run's `k+1`th later page checkpoint. Returns how many of those
/// checkpoints come before anything reads the value, each with it in the
/// register (`eqtb`) and nowhere else, and why it stops there.
pub fn follow(ev: &[Ev], bounds: &[usize], reg: u16, v_new: i32) -> (usize, Stop) {
    let mut loc = Loc::Eqtb;
    let mut at = 0;
    for (k, &b) in bounds.iter().enumerate() {
        for e in ev[at.min(b)..b].iter().filter(|e| e.reg == reg) {
            if e.kind == READ {
                if loc == Loc::Eqtb {
                    return (k, Stop::Read);
                }
            } else if e.kind & DEFINE != 0 {
                if loc != Loc::Eqtb {
                    continue;
                }
                if e.kind & (GLOBAL | LEVEL_EQ) != 0 {
                    // (in e-TeX mode a definition to the value the register
                    // has does nothing: the value is `w` in both runs)
                    loc = Loc::Gone;
                } else if e.kind & ETEX != 0 && (e.kind & EQ_OLD != 0 || e.w == v_new) {
                    return (k, Stop::Equal);
                } else {
                    loc = Loc::Slot(e.slot);
                }
            } else if e.kind & RESTORE != 0 {
                let restored = e.kind & RESTORED != 0;
                loc = match loc {
                    Loc::Slot(s) if s == e.slot => {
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
                return (k, Stop::Killed);
            }
        }
        at = b;
        if loc != Loc::Eqtb {
            return (k, Stop::Saved);
        }
    }
    (bounds.len(), Stop::End)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: u8, slot: u32, w: i32) -> Ev {
        Ev {
            reg: 7,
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
        assert_eq!(follow(&es, &[3, 5], 7, 1), (2, Stop::End));
        // (another register's events do not count)
        let other = [Ev {
            reg: 8,
            ..ev(READ, 0, 0)
        }];
        assert_eq!(follow(&other, &[1], 7, 1), (1, Stop::End));
    }

    #[test]
    fn a_read_a_kill_or_a_checkpoint_in_the_group_stops_it() {
        let local = DEFINE | ETEX;
        assert_eq!(follow(&[ev(READ, 0, 0)], &[0, 1], 7, 1), (1, Stop::Read));
        assert_eq!(
            follow(&[ev(DEFINE | LEVEL_EQ, 3, 2)], &[1], 7, 1),
            (0, Stop::Killed)
        );
        assert_eq!(
            follow(&[ev(DEFINE | GLOBAL, 3, 2)], &[1], 7, 1),
            (0, Stop::Killed)
        );
        assert_eq!(follow(&[ev(local, 3, 2)], &[1], 7, 1), (0, Stop::Saved));
        // the old run's value, or the new one, is the definition's: one run
        // saves, the other not
        assert_eq!(
            follow(&[ev(local | EQ_OLD, 3, 2)], &[1], 7, 1),
            (0, Stop::Equal)
        );
        assert_eq!(follow(&[ev(local, 3, 1)], &[1], 7, 1), (0, Stop::Equal));
        // a global definition in the group: the group's end keeps it
        let es = [
            ev(local, 3, 2),
            ev(DEFINE | GLOBAL, 5, 4),
            ev(RESTORE, 3, 0),
        ];
        assert_eq!(follow(&es, &[3], 7, 1), (0, Stop::Killed));
        // a restore of an enclosing group's entry overwrites the register
        assert_eq!(
            follow(&[ev(RESTORE | RESTORED, 2, 0)], &[1], 7, 1),
            (0, Stop::Killed)
        );
        // a read of the group's own value is no read of the old one
        let es = [
            ev(local, 3, 2),
            ev(READ, 0, 0),
            ev(RESTORE | RESTORED, 3, 0),
            ev(READ, 0, 0),
        ];
        assert_eq!(follow(&es, &[3, 4], 7, 1), (1, Stop::Read));
    }

    #[test]
    fn registers_map_to_their_locations() {
        for r in [0u16, 255, 256, 511] {
            assert_eq!(reg_of(loc_of(r)), Some(r));
        }
        assert_eq!(reg_of(count_base - 1), None);
        assert_eq!(reg_of(count_base + 256), None);
        assert_eq!(reg_of(scaled_base + 256), None);
    }
}
