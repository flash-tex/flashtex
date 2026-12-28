//! `changes/throughput.ch` [4], [12], [13] and [14]: runs of a token list's
//! tokens, read at once: those of a braced macro argument
//! ([`Globals::flashtex_arg_run`]), of a definition's body
//! ([`Globals::flashtex_text_run`]) and of a `\csname`
//! ([`Globals::flashtex_name_run`]), and those a false conditional skips
//! ([`Globals::flashtex_skip_run`]).
//!
//! `macro_call` copies a braced argument token by token (tex.web §426): a
//! word taken from the free list, linked after the last one, the token stored
//! in it, the next token read (in place where it can be, [6]). The words of
//! one run come off the free list in its own order, and there each already
//! links to the next: linking the copy again writes what the words hold. So a
//! run stores only its tokens, and sets the links where the run joins the
//! argument, where the free list goes on in its next segment
//! (`changes/lazyflush.ch`), and at the end. The proof is in
//! `changes/throughput.ch`.
//!
//! A processor guesses badly whether the next token is a character or a
//! control sequence, so no loop here asks: each works out for every token
//! whether it ends the run, and branch on that alone.

use crate::generated::consts as k;
use crate::generated::Globals;

const MEM: usize = (k::mem_max - k::mem_min + 1) as usize;
const EQTB: usize = k::eqtb_top as usize;

/// A token of a token list, taken apart without a branch.
struct Token {
    /// Its control sequence; 1, to be ignored, for a character.
    cs: i32,
    is_cs: bool,
    /// The command code of a character token; above every one of those for a
    /// control sequence.
    cmd: i32,
}

impl Token {
    #[inline(always)]
    fn of(t: i32) -> Token {
        let is_cs = t >= k::cs_token_flag;
        Token {
            cs: std::hint::select_unpredictable(is_cs, t - k::cs_token_flag, 1),
            is_cs,
            cmd: t >> 8,
        }
    }

    /// What a brace adds to `align_state`.
    #[inline(always)]
    fn brace(&self) -> i32 {
        i32::from(self.cmd == k::left_brace) - i32::from(self.cmd == k::right_brace)
    }
}

impl Globals {
    /// Copy after `p`, the last word of a list, the current token list's
    /// next tokens, up to the first that `stops` or closes the group with
    /// `open` left braces open: the copy's last word. `align_state` steps with each brace. Nothing else of what
    /// `get_next` sets for a token is set: the caller reads one more there.
    #[inline(always)]
    fn copy_run(
        &mut self,
        p: i32,
        open: i32,
        stops: impl Fn(&Globals, i32, &Token) -> bool,
    ) -> i32 {
        let mut mem = self.mem.view::<MEM>();
        let (mut loc, mut free, mut now) = (self.cur_input.loc_field, self.avail, open);
        let mut last = p;
        // (`last` links to `free`: after the first word of a segment)
        let mut linked = false;
        while loc != k::null {
            let w = mem[loc as usize];
            let t = w.hh_lh();
            let x = Token::of(t);
            let next = now + x.brace();
            if stops(self, t, &x) | (next == 0) {
                break;
            }
            if free == k::null {
                // the free list's next segment, as `get_avail` takes it
                if self.seg_ptr == 0 {
                    break;
                }
                self.seg_ptr -= 1;
                free = self.seg_stack[self.seg_ptr as usize];
                self.seg_stack[self.seg_ptr as usize] = k::null;
                linked = false;
            }
            if !linked {
                mem[last as usize].set_hh_rh(free);
                linked = true;
            }
            let word = &mut mem[free as usize];
            word.set_hh_lh(t);
            last = free;
            free = word.hh_rh();
            now = next;
            loc = w.hh_rh();
        }
        if last != p {
            if free != k::null {
                mem[last as usize].set_hh_rh(k::null);
            }
            self.avail = free;
            self.cur_input.loc_field = loc;
            self.align_state += now - open;
            self.no_new_control_sequence = true;
        }
        last
    }

    /// Whether `get_next` would do more for the token than read it: the
    /// control sequence's command is above `most` or its meaning's first
    /// read is to be noted, the character stands for a parameter, or an
    /// alignment could end its entry here (`cells`: `align_state` may be 0).
    #[inline(always)]
    fn token_stops(&self, x: &Token, most: i32, cells: bool) -> bool {
        let c = self.eqtb.view::<EQTB>()[(x.cs - 1) as usize].hh_b0();
        let seen = self.rs_seen.view::<{ EQTB + 1 }>()[x.cs as usize];
        let cs = (c > most)
            | (self.rs_on & !seen)
            | (cells & (c >= k::tab_mark) & (c <= k::car_ret));
        let char = (x.cmd == k::out_param) | (cells & (x.cmd == k::tab_mark));
        (x.is_cs & cs) | (!x.is_cs & char)
    }

    /// Copy after `p`, the last word of the argument, the tokens that the
    /// loop of §426 would read in place next, but not the brace that closes
    /// the group (`unbalance` left braces are open): the copy's last word.
    /// `align_state` steps with each brace, as `unbalance` does.
    #[inline(never)]
    pub fn flashtex_arg_run(&mut self, p: i32, unbalance: i32) -> i32 {
        if self.write_noexpanding || self.intr_rec_on {
            return p;
        }
        // (`align_state` is the braces open and this, so with this at least
        // 0 it is not 0 in the group)
        let cells = self.align_state < unbalance;
        let par = self.par_token;
        let most = k::outer_call - 1;
        if self.bm_rec_on {
            return self.copy_run(p, unbalance, |g, t, x| {
                !g.flashtex_bm_quiet(t) || (t == par) | g.token_stops(x, most, cells)
            });
        }
        self.copy_run(p, unbalance, |g, t, x| {
            (t == par) | g.token_stops(x, most, cells)
        })
    }

    /// The same for the text of a definition or of a token parameter (§477;
    /// `xpand`: `\edef`'s): the tokens that are stored as they are read,
    /// but for `#`.
    #[inline(never)]
    pub fn flashtex_text_run(&mut self, p: i32, unbalance: i32, xpand: bool) -> i32 {
        if self.write_noexpanding || self.intr_rec_on || self.bm_rec_on {
            return p;
        }
        let cells = self.align_state < unbalance;
        let most = if xpand {
            k::max_command
        } else {
            k::outer_call - 1
        };
        self.copy_run(p, unbalance, |g, _, x| {
            let c = g.eqtb.view::<EQTB>()[(x.cs - 1) as usize].hh_b0();
            g.token_stops(x, most, cells)
                | (x.cmd == k::mac_param)
                | (x.is_cs & (c == k::mac_param))
        })
    }

    /// The same for the characters of a `\\csname` (§372), up to the first
    /// control sequence or brace.
    #[inline(never)]
    pub fn flashtex_name_run(&mut self, p: i32) -> i32 {
        if self.write_noexpanding || self.intr_rec_on || self.bm_rec_on {
            return p;
        }
        self.copy_run(p, i32::MAX - 1, |_, t, x| {
            x.is_cs
                | (t < k::right_brace_limit)
                | (x.cmd == k::tab_mark)
                | (x.cmd == k::out_param)
        })
    }

    /// §374: the characters of list `r` in the buffer from `first` on: where
    /// they end; -1 where that is past the most it has held.
    #[inline(never)]
    pub fn flashtex_name_chars(&mut self, r: i32) -> i32 {
        let mem = self.mem.view::<MEM>();
        let (mut j, end) = (self.first, self.pk_buf_stack);
        let mut p = mem[r as usize].hh_rh();
        while p != k::null {
            if j >= end {
                return -1;
            }
            let w = mem[p as usize];
            self.buffer[j as usize] = w.hh_lh() & 0xFF;
            j += 1;
            p = w.hh_rh();
        }
        j
    }

    /// Skip the tokens that `pass_text` (§494) would read next from the
    /// current token list, `l` conditionals inside the one it skips: the
    /// conditionals it is inside then. Before a token that takes more than
    /// that, the `\fi`, `\else` or `\or` it looks for among them, it stops.
    #[inline(never)]
    pub fn flashtex_skip_run(&mut self, l: i32) -> i32 {
        if self.intr_rec_on || self.bm_rec_on {
            return l;
        }
        let mem = self.mem.view::<MEM>();
        let eqtb = self.eqtb.view::<EQTB>();
        let seen = self.rs_seen.view::<{ EQTB + 1 }>();
        let unread = !self.rs_on;
        let (mut loc, mut align, mut level) = (self.cur_input.loc_field, self.align_state, l);
        while loc != k::null {
            let w = mem[loc as usize];
            let x = Token::of(w.hh_lh());
            let e = eqtb[(x.cs - 1) as usize];
            let c = std::hint::select_unpredictable(x.is_cs, e.hh_b0(), x.cmd);
            let ends = c == k::fi_or_else;
            // (`tab_mark`, and `car_ret`, which is `out_param`, are rare
            // here: `get_next` sees what each of them is)
            if (c >= k::outer_call)
                | ((c >= k::tab_mark) & (c <= k::car_ret))
                | (ends & (level == 0))
                | (x.is_cs & !(unread | seen[x.cs as usize]))
            {
                break;
            }
            level += i32::from(c == k::if_test) - i32::from(ends & (e.hh_rh() == k::fi_code));
            align += x.brace();
            loc = w.hh_rh();
        }
        self.cur_input.loc_field = loc;
        self.align_state = align;
        level
    }
}
