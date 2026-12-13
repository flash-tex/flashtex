//! The semantic-state check of a guarded XeTeX call (`crate::intrinsics`).
//! The real path always runs and the run goes on from it; the replay runs
//! only in a state that is thrown away.
//!
//! At the call (`macro_call`, before the body is pushed): take checkpoint
//! C, replay the previous call's recording through TeX's own routines
//! (`eq_define`, `geq_define`, `eq_word_define`, `geq_word_define`,
//! `new_save_level`, `unsave`), capture that state I, restore C. When the
//! real path's body is used up (`big_switch`), its state N is compared with
//! I. **What is compared** (the pdfTeX verifier's rules,
//! `crates/flashtex-engine/src/intrinsics_verify.rs`):
//!
//! * every word of the word space either path wrote since C (the arena's
//!   open log), region by region, bit for bit, except the allocation and
//!   scratch regions `EXCLUDED_REGIONS`; `buffer` beyond `first`,
//!   `str_pool` beyond `pool_ptr`, `str_start` beyond `str_ptr`,
//!   `save_stack` beyond `save_ptr` and `nest` from `nest_ptr` on (the top
//!   is `cur_list`) are dead and skipped;
//! * every `eqtb` entry in those chunks, a macro or token-list value by its
//!   tokens (the two paths' lists are different nodes, or the same address
//!   holding other tokens), any other value bit for bit;
//! * every scalar global by name, except the scanner's result registers,
//!   the free lists and usage counts (`avail`, `rover`, `dyn_used`,
//!   `var_used`), pseudo-printing scratch, the input-stack pointers
//!   (compared below) and the intrinsics' and checkpoints' own bookkeeping
//!   (`EXCLUDED_SCALARS`). So the high-water marks the final statistics
//!   print and the extent of `mem` (`lo_mem_max`, `hi_mem_min`, `mem_end`)
//!   are compared: the guard admits a call only where its real path moves
//!   none of them (`crate::intrinsics`, `Needs`);
//! * the save stack above C's `save_ptr`, entry by entry, saved macro
//!   values by their tokens; the input levels still to be read (used-up
//!   token lists left out) and the macro parameters they use; the
//!   condition stack's entries; the log file's length;
//! * every `mem` word either path wrote, except in the cells either path
//!   allocated or freed (`flashtex_intr_cell`, `flashtex_intr_flush`) and
//!   those free in either state: a node the call found and changed in place
//!   (`\limits` sets `subtype(tail)`, `^` a noad's script) differs there,
//!   and so does a reference count (a `\let` the replay copies instead of
//!   sharing). The used-up token lists on top of the input stack are popped
//!   in both states first, as the next `get_next` pops them.
//!
//! **Not compared:** the contents of the cells a path allocated or freed,
//! beyond what reaches them from `eqtb`, the save stack, the input and
//! condition stacks (two paths' lists are different nodes). State
//! outside the word space (`Host`: fonts, native handles, the display
//! list's source map, open files other than the log's length) is not
//! compared; the replay neither reads nor writes it. A checkpoint taken
//! inside the window (S₀'s arming, a page checkpoint at `big_switch`)
//! opens a new log, so the real path's writes before it would not be among
//! the chunks compared: such a call counts as `unverified.checkpoint`.

use crate::generated::consts::{
    backed_up, eqtb_size, int_base, level_boundary, macro_, mem_top, restore_old_value, token_list,
    v_template,
};
use crate::generated::types::memory_word;
use crate::intrinsics::{Op, NULL};
use crate::Globals;
use flashtex_engine::arena::{CheckpointId, CHUNK_BYTES, CHUNK_WORDS};
use std::collections::{BTreeSet, HashMap};

/// Scratch and bookkeeping (the pdfTeX verifier's list). `warning_index`
/// is printed only while `scanner_status` is not normal, and whatever sets
/// such a status sets it first; `skip_line` is set before it is read. The
/// READ-TRACK watch (`dorm_*`, `pop_watch`) counts input pops, which the
/// replay does not make.
const EXCLUDED_SCALARS: &str = "cur_cmd cur_chr cur_cs cur_tok cur_val cur_val_level radix \
    cur_order def_ref long_state avail rover dyn_used var_used tally first_count \
    trick_count base_ptr input_ptr param_ptr cur_input warning_index skip_line \
    dorm_fired dorm_level pop_watch";

const EXCLUDED_REGIONS: &str = "dig trick_buf pstack input_stack param_stack";

/// The reasons a recording stops (`crate::intrinsics`'s aborts and marks)
/// whose effect a check does not see: the input files' positions and
/// encodings (`FileInput`), files written and `\write`s (`FileOutput`), a
/// box's dimension and a sparse register, both in `mem` (`BoxDimen`,
/// `SparseRegister`, slice 3's `Sparse`), and output, of which the check
/// compares only the log's length (`Output`). Slice 3's allowlist adds the
/// two catch-alls that cover them: a command (`Command`: `\openin`,
/// `\read`, `\immediate\write`, `\wd`, `\fontdimen`, `\hyphenation`, ...)
/// or an expandable primitive (`Expandable`: `\input`, ...) the recorder
/// does not run. A real path with one of them is a difference whatever
/// the states (#2203).
const HIDDEN_EFFECTS: [&str; 8] = [
    "FileInput",
    "FileOutput",
    "BoxDimen",
    "SparseRegister",
    "Sparse",
    "Output",
    "Command",
    "Expandable",
];

/// Does a real path that stopped being recordable for `why` do something
/// a check does not see ([`HIDDEN_EFFECTS`])?
pub(crate) fn is_hidden_effect(why: &str) -> bool {
    HIDDEN_EFFECTS.contains(&why)
}

/// A check in progress: C and the replay's state I.
pub(crate) struct Pending {
    ck: CheckpointId,
    save_ptr0: i32,
    log0: u64,
    i: Snap,
    /// The `eqtb` entries the admitted variant reads or defines: compared
    /// even where neither path wrote their chunk (a `\let` that finds the
    /// meaning it makes writes only the list's reference count).
    named: Vec<i32>,
}

impl Pending {
    pub(crate) fn ck(&self) -> CheckpointId {
        self.ck
    }
}

/// The classes of `Snap::stacks`.
const STACKS: [&str; 3] = ["save_stack", "input", "conditions"];

struct Snap {
    /// The contents of the chunks the path wrote (I only).
    chunks: HashMap<u32, Vec<u64>>,
    touched: Vec<u32>,
    scalars: Vec<u8>,
    stacks: [Vec<String>; 3],
    log_len: u64,
    /// The references the used-up input levels at the top hold (lists
    /// `get_next` releases when it pops them), by list.
    held: HashMap<i32, i32>,
}

fn word(bytes: &[u8], k: usize) -> u64 {
    u64::from_le_bytes(bytes[8 * k..8 * k + 8].try_into().expect("8 bytes"))
}

impl Globals {
    /// Checkpoint, replay `ops`, capture, restore: the run goes on from C.
    pub(crate) fn intr_verify_begin(&mut self, ops: &[Op], named: Vec<i32>) -> Pending {
        let save_ptr0 = self.save_ptr;
        let log0 = self.intr_log_len();
        let ck = self.checkpoint();
        self.host.intrinsics.verifier_cks.push(ck);
        self.intr_churn_stop();
        self.intr_churn_set(1);
        self.intr_replay(ops);
        self.intr_pop_used_up();
        let i = self.intr_capture(save_ptr0, true);
        if let Err(e) = self.restore_in_call(ck) {
            // the replay's state cannot be the run's
            panic!("intrinsics verify: cannot restore the call's checkpoint: {e}");
        }
        self.intr_churn_set(2);
        Pending {
            ck,
            save_ptr0,
            log0,
            i,
            named,
        }
    }

    /// The real path is done: compare, drop C. `bad`: why the real path is
    /// not replayable (the recording's abort or a mark it left changed), if
    /// it is not. `Ok`: identical, or unverified; `Err`: the classes and the
    /// first details of the differences.
    ///
    /// * A reason in [`HIDDEN_EFFECTS`]: the real path did something a
    ///   replay does not, outside the compared state, so equal states are
    ///   no pass: the check is a difference of the class `impure.<reason>`
    ///   (#2203).
    /// * Any other reason only means the recorder could not or would not
    ///   keep this path (`Capacity`, a glue, shape or box value, a tracing
    ///   write, a group, conditional, string or error left changed, ...),
    ///   and whatever such a path changed is in the compared state: a
    ///   difference found is one, and equal states are counted
    ///   `verify.unverified.<reason>`, neither a pass nor a difference
    ///   (REVIEW-C2 on #2205).
    pub(crate) fn intr_verify_end(
        &mut self,
        p: Pending,
        bad: Option<&'static str>,
    ) -> Result<(), (Vec<String>, Vec<String>)> {
        if self.arena.checkpoint_ids().last() != Some(&p.ck) {
            // A checkpoint taken inside the window (S₀'s arming, or a page
            // checkpoint at `big_switch`, which runs before
            // `flashtex_intr_switch`) opened a new log: the real path's
            // writes before it are not among the chunks compared, so the
            // call is not verified (REVIEW-B on #2140).
            self.intr_churn_stop();
            self.drop_checkpoint(p.ck);
            *self
                .host
                .intrinsics
                .stats
                .unverified
                .entry("checkpoint")
                .or_default() += 1;
            return Ok(());
        }
        self.intr_pop_used_up();
        let mut diffs = self.intr_compare(&p);
        self.intr_churn_stop();
        self.drop_checkpoint(p.ck);
        let mut classes: BTreeSet<String> = diffs.iter().map(|d| d.0.to_string()).collect();
        match bad {
            Some(w) if is_hidden_effect(w) => {
                classes.insert(format!("impure.{w}"));
                diffs.insert(
                    0,
                    ("impure", format!("the real path is not replayable ({w})")),
                );
            }
            Some(w) if diffs.is_empty() => {
                *self.host.intrinsics.stats.unverified.entry(w).or_default() += 1;
                return Ok(());
            }
            _ => {}
        }
        if diffs.is_empty() {
            let s = &mut self.host.intrinsics.stats;
            s.checked += 1;
            s.identical += 1;
            return Ok(());
        }
        Err((
            classes.into_iter().collect(),
            diffs.into_iter().map(|d| d.1).take(3).collect(),
        ))
    }

    /// `changes/intrinsics.ch`: cells `p..p+s` allocated or freed by the
    /// path being checked (`get_avail`, `fast_get_avail`, `free_avail`,
    /// `get_node`, `free_node`). Their words differ between the two paths
    /// where those allocate differently; the roots that reach them are
    /// compared by content instead.
    /// (`s > 0` allocates, `s < 0` frees; a recording counts them,
    /// `crate::intrinsics`.)
    pub fn flashtex_intr_cell(&mut self, p: i32, s: i32) {
        self.intr_rec_mem(p, s);
        let r = &mut self.host.intrinsics;
        if r.churn_on != 0 {
            let set = &mut r.churn[r.churn_on as usize - 1];
            set.extend(p..p.saturating_add(s.unsigned_abs().max(1) as i32));
        }
    }

    /// `flush_list(p)`: every cell of the list goes free.
    pub fn flashtex_intr_flush(&mut self, mut p: i32) {
        if self.host.intrinsics.churn_on == 0 && !self.intr_rec_on {
            return;
        }
        let mut n = 0;
        while p != NULL && p >= 0 && (p as usize) < self.mem.len() && n < self.mem.len() {
            self.flashtex_intr_cell(p, -1);
            p = self.mem[p as usize].hh().rh();
            n += 1;
        }
    }

    /// Pop the used-up token lists on top of the input stack (backed-up,
    /// inserted, macro and token-parameter lists), as the next `get_next`
    /// does at once: in both states before they are compared, so that the
    /// real path's body (popped by neither yet) and the levels `macro_call`
    /// popped to conserve stack space (which the replay did not pop) hold
    /// no reference, no cells and no level the other state lacks.
    fn intr_pop_used_up(&mut self) {
        while self.input_ptr > 0
            && self.cur_input.state_field == token_list
            && self.cur_input.loc_field == NULL
            && self.cur_input.index_field >= backed_up
        {
            self.end_token_list();
        }
    }

    pub(crate) fn intr_churn_stop(&mut self) {
        self.intr_churn_set(0);
        let r = &mut self.host.intrinsics;
        r.churn[0].clear();
        r.churn[1].clear();
    }

    /// Which path's cells are being collected (0: none), in `Report` and
    /// in the flag the allocation hooks test.
    fn intr_churn_set(&mut self, k: u8) {
        self.host.intrinsics.churn_on = k;
        self.intr_churn = k != 0;
    }

    /// The free cells of `mem` in a state read through `w` (a word of `mem`
    /// by index), its allocation scalars from `sc` (`None` if the free
    /// lists are not well formed: then no word is free).
    fn intr_free(&self, w: &dyn Fn(usize) -> u64, sc: &dyn Fn(&str) -> i32) -> Vec<u64> {
        crate::conv::free_cells(
            w,
            sc("avail"),
            sc("rover"),
            sc("lo_mem_max"),
            sc("hi_mem_min"),
            sc("mem_end"),
        )
        .unwrap_or_default()
    }

    pub(crate) fn intr_log_len(&mut self) -> u64 {
        if !self.log_opened {
            return 0;
        }
        match self.log_file.snapshot(false) {
            Ok(s) => match s.stream {
                crate::system::Stream::Out { len, .. } => len,
                _ => 0,
            },
            Err(_) => u64::MAX,
        }
    }

    fn intr_capture(&mut self, save_ptr0: i32, keep: bool) -> Snap {
        self.spill_scalars();
        let touched = self.arena.open_log_chunks();
        let chunks = if keep {
            touched
                .iter()
                .map(|&c| (c, self.arena.chunk(c as usize).to_vec()))
                .collect()
        } else {
            HashMap::new()
        };
        Snap {
            chunks,
            touched,
            scalars: self
                .arena
                .read(0, crate::generated::globals::SCALAR_BYTES)
                .to_vec(),
            stacks: [
                self.intr_save_snap(save_ptr0),
                self.intr_input_snap(),
                self.intr_cond_snap(),
            ],
            log_len: self.intr_log_len(),
            held: self.intr_held_refs(),
        }
    }

    /// The token lists the used-up input levels at the top refer to (a
    /// token type from `macro` on holds a reference to its list, `start`):
    /// the real path is compared before its body level is popped, the
    /// replay before the levels `macro_call` would pop first.
    fn intr_held_refs(&self) -> HashMap<i32, i32> {
        let mut held = HashMap::new();
        let mut k = self.input_ptr;
        loop {
            let l = if k == self.input_ptr {
                self.cur_input
            } else {
                self.input_stack[k as usize]
            };
            if l.state_field != token_list || l.loc_field != NULL || l.index_field == v_template {
                break;
            }
            if l.index_field >= macro_ {
                *held.entry(l.start_field).or_default() += 1;
            }
            if k == 0 {
                break;
            }
            k -= 1;
        }
        held
    }

    /// The save stack above `save_ptr0`, top first.
    fn intr_save_snap(&self, save_ptr0: i32) -> Vec<String> {
        let mut out = vec![];
        let mut k = self.save_ptr - 1;
        while k >= save_ptr0 {
            let w = self.save_stack[k as usize].hh();
            let (ty, lv, ix) = (w.b0(), w.b1(), w.rh());
            if ty == restore_old_value && k > save_ptr0 {
                let v = self.save_stack[(k - 1) as usize].hh();
                let val = if self.intr_is_list(v.b0(), v.rh()) {
                    let toks = self.intr_tokens(self.mem[v.rh() as usize].hh().rh());
                    format!("type {} level {} tokens {toks:?}", v.b0(), v.b1())
                } else {
                    format!("word {:#x}", self.save_stack[(k - 1) as usize].to_bits())
                };
                out.push(format!("restore_old_value level {lv} p {ix}: {val}"));
                k -= 2;
            } else if ty == level_boundary && self.eTeX_mode == 1 && k > save_ptr0 {
                let line = self.save_stack[(k - 1) as usize].int();
                out.push(format!(
                    "level_boundary group {lv} boundary {ix} line {line}"
                ));
                k -= 2;
            } else {
                out.push(format!("type {ty} level {lv} index {ix}"));
                k -= 1;
            }
        }
        out
    }

    /// The input levels `get_next` would still read from, and the macro
    /// parameters they use (used-up token lists at the top left out, as
    /// the next `get_next` pops them).
    fn intr_input_snap(&self) -> Vec<String> {
        let mut levels: Vec<_> = (0..self.input_ptr)
            .map(|k| self.input_stack[k as usize])
            .collect();
        levels.push(self.cur_input);
        let mut param_ptr = self.param_ptr;
        while let Some(l) = levels.last() {
            if l.state_field != token_list || l.loc_field != NULL || l.index_field == v_template {
                break;
            }
            if l.index_field == macro_ {
                param_ptr = l.limit_field;
            }
            levels.pop();
        }
        let mut out: Vec<String> = levels
            .iter()
            .map(|l| {
                if l.state_field == token_list {
                    format!(
                        "list type {} name {} tokens {:?}",
                        l.index_field,
                        l.name_field,
                        self.intr_tokens(l.loc_field)
                    )
                } else {
                    let f = (l.state_field, l.index_field, l.start_field, l.loc_field);
                    format!("file {f:?} limit {} name {}", l.limit_field, l.name_field)
                }
            })
            .collect();
        for k in 0..param_ptr.max(0) {
            out.push(format!(
                "param {k}: {:?}",
                self.intr_tokens(self.param_stack[k as usize])
            ));
        }
        out
    }

    /// The condition stack's entries: type, subtype (`if_limit`), line.
    fn intr_cond_snap(&self) -> Vec<String> {
        let mut v = vec![];
        let mut p = self.cond_ptr;
        while p >= 0 && (p as usize) < self.mem.len() && v.len() < self.mem.len() {
            let w = self.mem[p as usize].hh();
            let line = self.mem[(p + 1) as usize].int();
            v.push(format!("{:?}", (w.b0(), w.b1(), line)));
            p = w.rh();
        }
        v
    }

    /// Tokens, roughly as TeX shows them, for the report.
    fn intr_show_tokens(&self, ts: &[i32]) -> String {
        let flag = crate::generated::consts::cs_token_flag;
        ts.iter()
            .take(24)
            .map(|&t| {
                if t >= flag {
                    format!("\\{} ", self.intr_cs_name(t - flag))
                } else {
                    char::from_u32((t & 0x1f_ffff) as u32).map_or("?".into(), |c| c.to_string())
                }
            })
            .collect()
    }

    /// Byte offset of an array global's element in the word space.
    fn intr_off<T>(&self, x: &T) -> usize {
        x as *const T as usize - self.arena.bytes().as_ptr() as usize
    }

    /// The replay's state I against the live state N; each difference with
    /// its class.
    fn intr_compare(&mut self, p: &Pending) -> Vec<(&'static str, String)> {
        let mut d: Vec<(&'static str, String)> = vec![];
        let n = self.intr_capture(p.save_ptr0, false);
        let i = &p.i;
        let layout = crate::statediff::scalar_layout(self);
        for sl in &layout {
            if EXCLUDED_SCALARS.split_whitespace().any(|s| s == sl.name)
                || sl.name.starts_with("intr_")
                || sl.name.starts_with("ckpt_")
            {
                continue;
            }
            let r = sl.off..sl.off + sl.size;
            if i.scalars[r.clone()] != n.scalars[r] {
                d.push(("scalar", format!("scalar {}", sl.name)));
            }
        }
        let view = match self.arena.view_at(p.ck) {
            Ok(v) => v,
            Err(e) => return vec![("checkpoint", format!("cannot view C: {e}"))],
        };
        // I's word at byte offset `off`: the replay's chunk, else C's
        let iword = |off: usize| -> u64 {
            let (c, k) = (off / CHUNK_BYTES, (off % CHUNK_BYTES) / 8);
            match i.chunks.get(&(c as u32)) {
                Some(v) => v[k],
                None => word(view.chunk(c), k),
            }
        };
        let mem0 = self.intr_off(&self.mem[0]);
        let eqtb0 = self.intr_off(&self.eqtb[0]);
        let itokens = |e: i32| -> Vec<i32> {
            let mut v = vec![];
            let mut q = memory_word::from_bits(iword(mem0 + 8 * e as usize)).hh_rh();
            // (to the end, as `intr_tokens`: #2258)
            while q >= 0 && (q as usize) < self.mem.len() && v.len() < self.mem.len() {
                let w = memory_word::from_bits(iword(mem0 + 8 * q as usize));
                v.push(w.hh_lh());
                q = w.hh_rh();
            }
            v
        };
        // `mem`: a word either path wrote in a cell neither allocated or
        // freed, and that is free in neither state, is a node the call found
        // and changed in place (`\limits`' `subtype(tail)`): compared. The
        // rest is reached from the roots compared below by content.
        let isc = |name: &str| -> i32 {
            layout
                .iter()
                .find(|sl| sl.name == name)
                .map(|sl| i32::from_le_bytes(i.scalars[sl.off..sl.off + 4].try_into().unwrap()))
                .unwrap_or(0)
        };
        let free_i = self.intr_free(&|k| iword(mem0 + 8 * k), &isc);
        let live_mem = |k: usize| self.mem[k].to_bits();
        let (av, ro, lo, hi, me) = (
            self.avail,
            self.rover,
            self.lo_mem_max,
            self.hi_mem_min,
            self.mem_end,
        );
        let nsc = |name: &str| match name {
            "avail" => av,
            "rover" => ro,
            "lo_mem_max" => lo,
            "hi_mem_min" => hi,
            _ => me,
        };
        let free_n = self.intr_free(&live_mem, &nsc);
        let is_free = |f: &[u64], k: i32| {
            k >= 0
                && f.get(k as usize >> 6)
                    .is_some_and(|b| b >> (k & 63) & 1 == 1)
        };
        let churn = &self.host.intrinsics.churn;
        // (scratch heads, set before they are read in the command that
        // uses them, as the convergence test's walk treats them, `crate::iso`:
        // `temp_head`, `garbage`, `backup_head`)
        let scratch = [mem_top - 3, mem_top - 12, mem_top - 13];
        let mem_dead = |k: i32| {
            scratch.contains(&k)
                || churn[0].contains(&k)
                || churn[1].contains(&k)
                || is_free(&free_i, k)
                || is_free(&free_n, k)
        };
        let mut all: BTreeSet<u32> = n.touched.iter().copied().collect();
        all.extend(i.touched.iter().copied());
        let (first, pool_ptr, str_ptr, save_ptr, nest_ptr) = (
            self.first,
            self.pool_ptr,
            self.str_ptr,
            self.save_ptr,
            self.nest_ptr,
        );
        // every `eqtb` entry in a written chunk: a list both paths allocated
        // may sit at the same address with other tokens
        let mut eqtb_locs = vec![];
        for c in all {
            let live = self.arena.chunk(c as usize);
            for (k, &nw) in live.iter().enumerate().take(CHUNK_WORDS) {
                let off0 = c as usize * CHUNK_BYTES + 8 * k;
                let (r0, rel0) = self.arena.region_at(off0);
                if r0.name == "eqtb" {
                    eqtb_locs.push((rel0 / 8) as i32 + 1);
                    continue;
                }
                let iw = iword(off0);
                if iw == nw {
                    continue;
                }
                // a word holds one element of 8 bytes or more, or two of 4
                let parts: &[(usize, u64)] = if r0.elem == 4 {
                    &[(0, 0xffff_ffff), (4, 0xffff_ffff_0000_0000)]
                } else {
                    &[(0, u64::MAX)]
                };
                for &(boff, mask) in parts {
                    if iw & mask == nw & mask {
                        continue;
                    }
                    let (r, rel) = self.arena.region_at(off0 + boff);
                    let idx = (rel / r.elem.max(1)) as i32;
                    let name = r.name;
                    let skip = name == "(scalars)"
                        || EXCLUDED_REGIONS.split(' ').any(|s| s == name)
                        || match name {
                            "buffer" => idx >= first,
                            "str_pool" => idx >= pool_ptr,
                            "str_start" => idx > str_ptr - 65536,
                            "save_stack" => idx >= p.save_ptr0 || idx >= save_ptr,
                            // (`cur_list` is the top: `nest[nest_ptr]` is
                            // the copy `push_nest`, `alter_prev_graf` and
                            // reading `\prevgraf` leave there)
                            "nest" => idx >= nest_ptr,
                            "mem" => mem_dead(idx),
                            _ => false,
                        };
                    if skip {
                        continue;
                    }
                    d.push((
                        name,
                        format!(
                            "{name}[{idx}]: replay {:#x} real {:#x}",
                            iw & mask,
                            nw & mask
                        ),
                    ));
                }
            }
        }
        eqtb_locs.extend(p.named.iter().copied());
        eqtb_locs.sort_unstable();
        eqtb_locs.dedup();
        for q in eqtb_locs {
            let (iv, nv) = (
                iword(eqtb0 + 8 * (q - 1) as usize),
                self.eqtb[(q - 1) as usize].to_bits(),
            );
            let (a, b) = (memory_word::from_bits(iv), memory_word::from_bits(nv));
            // (the hash's extension, past `eqtb_size`, holds control sequences)
            if !(int_base..=eqtb_size).contains(&q)
                && a.hh_b0() == b.hh_b0()
                && a.hh_b1() == b.hh_b1()
                && self.intr_is_list(a.hh_b0(), a.hh_rh())
                && self.intr_is_list(b.hh_b0(), b.hh_rh())
            {
                let real = self.intr_tokens(self.mem[b.hh_rh() as usize].hh().rh());
                let replay = itokens(a.hh_rh());
                if replay == real {
                    // the lists' references, less those of used-up levels
                    let refs = |w: u64, held: &HashMap<i32, i32>, e: i32| {
                        memory_word::from_bits(w).hh_lh() as i64
                            - *held.get(&e).unwrap_or(&0) as i64
                    };
                    let ri = refs(iword(mem0 + 8 * a.hh_rh() as usize), &i.held, a.hh_rh());
                    let rn = refs(self.mem[b.hh_rh() as usize].to_bits(), &n.held, b.hh_rh());
                    if ri != rn {
                        d.push((
                            "refs",
                            format!(
                                "\\{}: references replay {ri} real {rn}",
                                self.intr_cs_name(q)
                            ),
                        ));
                    }
                    continue;
                }
                let k = replay.iter().zip(&real).take_while(|(x, y)| x == y).count();
                let show = |v: &[i32]| self.intr_show_tokens(&v[k.min(v.len())..]);
                d.push((
                    "eqtb",
                    format!(
                        "\\{}: tokens from {k}: replay {:.80} real {:.80}",
                        self.intr_cs_name(q),
                        show(&replay),
                        show(&real)
                    ),
                ));
                continue;
            }
            if iv == nv {
                continue;
            }
            d.push((
                "eqtb",
                format!("\\{}: replay {iv:#x} real {nv:#x}", self.intr_cs_name(q)),
            ));
        }
        drop(view);
        for ((&class, a), b) in STACKS.iter().zip(&i.stacks).zip(&n.stacks) {
            if a != b {
                let (a, b) = (a.join(" / "), b.join(" / "));
                d.push((class, format!("{class}: replay {a:.160} real {b:.160}")));
            }
        }
        if i.log_len != n.log_len || n.log_len != p.log0 {
            let l = (p.log0, i.log_len, n.log_len);
            d.push(("log", format!("log length (C, replay, real): {l:?}")));
        }
        d
    }
}
