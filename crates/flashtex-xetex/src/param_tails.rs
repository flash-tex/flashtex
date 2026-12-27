//! Freeing a macro's arguments in constant time (`changes/throughput.ch`
//! [10]).
//!
//! `flush_list` walks a list to find its last cell and to count its cells.
//! `macro_call` knows both when it has just made an argument, so they are
//! kept beside `param_stack` until `end_token_list` frees it. An
//! argument's cells are not changed in between, so the walk would find
//! the same: `avail`, its links and `dyn_used` end up as `flush_list`
//! leaves them.
//!
//! The table is outside the word space. A restored state's `param_stack`
//! has other lists in it, maybe at the same addresses, so every restore
//! empties the table (`Globals::fill_scalars`), and an argument without an
//! entry is walked.

use crate::Globals;

/// An argument's first and last cells and its length; `head` 0: unknown.
#[derive(Clone, Copy, Default)]
struct Known {
    head: i32,
    tail: i32,
    len: i32,
}

#[derive(Default)]
pub struct ParamTails {
    /// The arguments `macro_call` is scanning, by number (its `pstack`).
    scanned: [Known; 9],
    /// By `param_stack` index.
    at: Vec<Known>,
}

impl ParamTails {
    /// The state is another one now.
    pub fn forget(&mut self) {
        self.at.clear();
    }
}

impl Globals {
    /// `pstack[n]` has `len` cells, the last of them `tail` (when it has any).
    #[inline(always)]
    pub fn flashtex_param_note(&mut self, n: i32, tail: i32, len: i32) {
        let head = self.pstack[n as usize];
        self.host.param_tails.scanned[n as usize] = Known { head, tail, len };
    }

    /// `pstack[0..n]` are `param_stack[k..k + n]` now.
    #[inline(always)]
    pub fn flashtex_param_push(&mut self, k: i32, n: i32) {
        let (k, n) = (k as usize, n as usize);
        let t = &mut self.host.param_tails;
        if t.at.len() < k + n {
            t.at.resize((k + n).next_power_of_two(), Known::default());
        }
        t.at[k..k + n].copy_from_slice(&t.scanned[..n]);
    }

    /// `flush_list(param_stack[k])`.
    #[inline(always)]
    pub fn flashtex_param_flush(&mut self, k: i32) {
        let p = self.param_stack[k as usize];
        match self.host.param_tails.at.get(k as usize) {
            Some(e) if e.head == p && p > 0 && !self.intr_churn => {
                let e = *e;
                debug_assert_eq!(self.param_walk(p), (e.tail, e.len));
                self.mem[e.tail as usize].set_hh_rh(self.avail);
                self.avail = p;
                self.dyn_used = self.dyn_used.wrapping_sub(e.len);
            }
            _ => self.flush_list(p),
        }
    }

    /// The last cell and the length of the list at `p`.
    fn param_walk(&self, mut p: i32) -> (i32, i32) {
        let mut len = 1;
        while self.mem[p as usize].hh_rh() != crate::intrinsics::NULL {
            p = self.mem[p as usize].hh_rh();
            len += 1;
        }
        (p, len)
    }
}
