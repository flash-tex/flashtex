//! `changes/throughput.ch` [12]: the tokens of a braced macro argument,
//! copied a run at a time.
//!
//! `macro_call` (tex.web §426) copies a braced argument token by token: a
//! word taken from the free list, linked after the last one, the token stored
//! in it, the next token read (in place where it can be, [6]). The words of
//! one run come off the free list in its own order, and there each already
//! links to the next: linking the copy again writes what the words hold. So a
//! run stores only its tokens, and sets the links where the run joins the
//! argument, where the free list goes on in its next segment
//! (`changes/lazyflush.ch`), and at the end. The proof is in
//! `changes/throughput.ch`.

use crate::generated::consts as k;
use crate::generated::Globals;

const MEM: usize = (k::mem_max - k::mem_min + 1) as usize;

impl Globals {
    /// Copy after `p`, the last word of the argument, the tokens that the
    /// loop of §426 would read in place next, but not the brace that closes
    /// the group (`unbalance` left braces are open): the copy's last word.
    /// `align_state` steps with each brace, as `unbalance` does.
    #[inline(never)]
    pub fn flashtex_arg_run(&mut self, p: i32, unbalance: i32) -> i32 {
        if self.write_noexpanding || self.intr_rec_on {
            return p;
        }
        let mut mem = self.mem.view::<MEM>();
        let (rec, rs, par) = (self.bm_rec_on, self.rs_on, self.par_token);
        let (mut loc, mut free) = (self.cur_input.loc_field, self.avail);
        let (mut align, mut open) = (self.align_state, unbalance);
        let mut last = p;
        // (`last` links to `free`: after the first word of a segment)
        let mut linked = false;
        while loc != k::null {
            let w = mem[loc as usize];
            let t = w.hh_lh();
            if rec && !self.flashtex_bm_quiet(t) {
                break;
            }
            let mut brace = 0;
            if t >= k::cs_token_flag {
                let q = t - k::cs_token_flag;
                let c = self.eqtb[(q - 1) as usize].hh_b0();
                if t == par
                    || c >= k::outer_call
                    || ((k::tab_mark..=k::car_ret).contains(&c) && align == 0)
                    || (rs && !self.rs_seen[q as usize])
                {
                    break;
                }
            } else {
                let c = t / 256;
                if c == k::out_param || (c == k::tab_mark && align == 0) {
                    break;
                }
                if t < k::right_brace_limit {
                    brace = match c {
                        k::left_brace => 1,
                        k::right_brace if open > 1 => -1,
                        _ => break,
                    };
                }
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
            mem[free as usize].set_hh_lh(t);
            last = free;
            free = mem[free as usize].hh_rh();
            align += brace;
            open += brace;
            loc = w.hh_rh();
        }
        if last != p {
            if free != k::null {
                mem[last as usize].set_hh_rh(k::null);
            }
            self.avail = free;
            self.cur_input.loc_field = loc;
            self.align_state = align;
            self.no_new_control_sequence = true;
        }
        last
    }
}
