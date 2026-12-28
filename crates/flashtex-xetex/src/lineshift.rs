//! Input line numbers shifted by an edit (DESIGN.md §5.3, rule (c)), the
//! pdfTeX engine's `flashtex_engine::lineshift` for XeTeX, whose types and
//! arithmetic this uses; that module says why each rule holds.
//!
//! An edit that adds or removes a line moves every later line of its file by
//! the same number. The convergence test (`crate::conv`) allows for that in
//! the lines the state holds, and keeps the old run's later pages only up to
//! the first place where it printed or computed with a line that moved
//! ([`Lines::log`], from the hooks of `changes/lineshift.ch`). The old
//! checkpoints it takes over keep the lines as the old run had them, and a
//! restore of one puts them right ([`At::owes`], [`Globals::move_lines`]);
//! one that holds a line of no known file that may have moved is not kept.
//!
//! The run's journal is one list with a length at each page checkpoint, as
//! the register log is (`crate::regtrack`). A run from S₀ starts with none
//! and no marked list: an edit that S₀ stands under is after every line read
//! by then.

use crate::generated::consts::{input_line_no_code, last_item, token_list};
use crate::generated::types::in_state_record;
use crate::generated::Globals;
use crate::statediff::{ScalarSlot, WordDiff};
use flashtex_engine::lineshift::{
    same_path, shifted, taint_bit, taint_state, Active, LineRead, Pending, Shift, Taint,
};
use std::collections::HashMap;
use std::sync::Arc;

/// The user's files by path.
pub type Texts = HashMap<String, Arc<Vec<u8>>>;

/// The shifts of the files `old` that are otherwise in `new`, one for a file
/// both know by two names.
pub fn between(old: &Texts, new: &Texts) -> Vec<Shift> {
    let mut found: Vec<Pending> = vec![];
    for (path, to) in new {
        let Some(from) = old.get(path).filter(|t| !Arc::ptr_eq(t, to)) else {
            continue;
        };
        let e = crate::conv::Edit::between(path, from, to);
        let (at, end) = (e.prefix as usize, e.old_end as usize);
        let new_end = (e.old_end as i64 + e.delta) as usize;
        let Some(p) = Shift::pending(path, from, to, at, end, new_end) else {
            continue;
        };
        match found.iter_mut().find(|q| q.same_edit(&p)) {
            Some(q) => q.absorb(p),
            None => found.push(p),
        }
    }
    found.into_iter().map(|p| p.resolve(0, 0)).collect()
}

/// What the run has read and printed of line numbers ([`crate::state::Host`]).
#[derive(Default)]
pub struct Lines {
    /// Each read or print, in order.
    pub log: Vec<LineRead>,
    /// The definitions alive that hold the digits of a line number.
    taints: Vec<Taint>,
    /// `\inputlineno`'s next read goes into a definition being scanned;
    /// those that did.
    confine: bool,
    def_reads: Vec<LineRead>,
}

/// A page checkpoint's part.
#[derive(Clone, Debug, Default)]
pub struct At {
    /// The length of [`Lines::log`].
    pub log: usize,
    /// The largest line the state holds without its file.
    marks: i32,
    taints: Vec<Taint>,
    /// The shifts a restore puts the state's lines right with, in order.
    pub owes: Arc<Vec<Shift>>,
}

impl At {
    /// Whether the state may hold a line `s` moved and nothing can correct.
    pub fn dirty(&self, s: &Shift) -> bool {
        s.dirty_in(self.marks, &self.taints)
    }

    /// This, `log` entries further along, owing `shifts` too.
    pub fn carried(&self, log: usize, shifts: &[Shift]) -> At {
        let mut at = At {
            log,
            ..self.clone()
        };
        if !shifts.is_empty() {
            Arc::make_mut(&mut at.owes).extend_from_slice(shifts);
        }
        at
    }
}

/// What named the files' lines before a run followed them
/// ([`Globals::follow_lines`]).
pub struct Followed {
    numbered: Texts,
    /// The source map's spans and the definition sites, if any line moved.
    tables: Option<(crate::dlsource::SpanLines, crate::diag::Defs)>,
}

/// The input level's record's line is a file's: its SyncTeX tag.
fn level_tag(g: &Globals, j: i32) -> Option<i32> {
    let named = g.full_source_filename_stack.get(j as usize);
    if j < 1 || j > g.in_open || named.is_none_or(|&s| s == 0) {
        return None;
    }
    let is = |r: &in_state_record| r.state_field != token_list && r.index_field == j;
    if is(&g.cur_input) {
        return Some(g.cur_input.synctex_tag_field);
    }
    (0..g.input_ptr.max(0) as usize)
        .rev()
        .filter_map(|k| g.input_stack.get(k))
        .find(|r| is(r))
        .map(|r| r.synctex_tag_field)
}

fn level_read(g: &Globals, j: i32) -> LineRead {
    LineRead {
        tag: level_tag(g, j).unwrap_or(0),
        known: true,
        line: match j == g.in_open {
            true => g.line,
            false => g.line_stack.get(j.max(0) as usize).copied().unwrap_or(0),
        },
    }
}

/// The file tags of a state's nest levels, groups and conditionals
/// (`changes/lineshift.ch`); -1 for one that has none.
pub fn nest_tag(g: &Globals, k: i32) -> i32 {
    tag_in(&g.ls_nest_tag, k)
}

pub fn group_tag(g: &Globals, level: i32) -> i32 {
    tag_in(&g.ls_grp_tag, level)
}

pub fn cond_tag(g: &Globals, k: i32) -> i32 {
    match k {
        1.. => tag_in(&g.ls_cond_tag, k),
        _ => -1,
    }
}

fn tag_in(tags: &[i32], k: i32) -> i32 {
    let k = usize::try_from(k).ok();
    k.and_then(|k| tags.get(k)).copied().unwrap_or(-1)
}

/// `s` with the tags of every opening of its file so far.
pub fn with_tags(g: &Globals, s: &Shift) -> Result<Shift, String> {
    let n = g.synctex_tag_counter.max(0);
    if n as usize >= g.ls_tag_file.len() {
        return Err(format!("{n} files opened: their tags are not all kept"));
    }
    let named = |t: &i32| {
        let name = crate::diag::str_bytes(g, g.ls_tag_file[*t as usize]);
        let name = String::from_utf8_lossy(&name).into_owned();
        s.names().any(|n| same_path(&name, n))
    };
    Ok(Shift {
        tags: (1..=n).filter(named).collect(),
        ..s.clone()
    })
}

/// Whether a differing word holds only line numbers that differ as `a` says:
/// the input levels' and the current conditional's (the others are the
/// structural comparison's, `Iso::eq_line`).
pub fn shifted_word(g: &Globals, w: &WordDiff, layout: &[ScalarSlot], a: &Active) -> bool {
    if a.is_empty() {
        return false;
    }
    let halves = |x: u64| [x as u32 as i32, (x >> 32) as u32 as i32];
    let level = |j: i32| level_tag(g, j).map_or(0, |t| a.level_of(t));
    if w.region == "line_stack" {
        // (element e is level e's line, dead from `in_open` on)
        let (o, n) = (halves(w.old), halves(w.new));
        return (0..2).all(|k| {
            let e = (w.index + k) as i32;
            o[k] == n[k] || e >= g.in_open || n[k] as i64 == o[k] as i64 + level(e)
        });
    }
    // (a scalar has a word of its own)
    let (o, n) = (halves(w.old)[0], halves(w.new)[0]);
    let whole = layout.iter().any(|s| s.off == w.index && s.size == 4);
    match w.scalar {
        Some("line") if whole => n as i64 == o as i64 + level(g.in_open),
        Some("if_line") if whole => n == a.held(cond_tag(g, g.ls_cond_depth), o),
        _ => false,
    }
}

impl Globals {
    /// The run reads the files `texts`: what names their lines from before
    /// goes with them. What it was, for a run that is undone
    /// ([`Self::unfollow_lines`]).
    pub fn follow_lines(&mut self, texts: &Texts) -> Followed {
        let host = &mut self.host;
        let moved = between(&host.numbered, texts);
        let before = Followed {
            numbered: host.numbered.clone(),
            tables: (!moved.is_empty()).then(|| (host.dl.lines(), host.diag.defs())),
        };
        for s in &moved {
            host.dl.move_lines(s);
        }
        host.diag.move_lines(&moved);
        let seen = texts.iter().map(|(p, t)| (p.clone(), t.clone()));
        host.numbered.extend(seen);
        before
    }

    /// The run is undone and the one before it stands, in the files as that
    /// one read them: the lines are again what they were. Following the texts
    /// back would not do: what names a line the edit removed stayed where it
    /// was, and cannot be told from what names the lines after it.
    pub fn unfollow_lines(&mut self, before: Followed) {
        self.host.numbered = before.numbered;
        if let Some((spans, defs)) = before.tables {
            self.host.dl.set_lines(spans);
            self.host.diag.set_defs(defs);
        }
    }

    /// Another engine goes on for the same client: the source map's names,
    /// which the client has, are `to`'s from here on.
    pub fn hand_names(&mut self, to: &mut Globals) {
        to.host.numbered = self.host.numbered.clone();
        self.host.dl.hand_names(&mut to.host.dl);
    }

    /// The state's part of a page checkpoint.
    pub fn lines_at(&self) -> At {
        let mut marks = self.pack_begin_line.unsigned_abs();
        let size = self.ls_cond_tag.len() as i32 - 1;
        if self.ls_cond_depth > size {
            marks = marks.max(self.if_line.unsigned_abs());
            let (mut p, mut k) = (self.cond_ptr, self.ls_cond_depth - 1);
            while p > 0 && k > size {
                marks = marks.max(self.mem[p as usize + 1].int().unsigned_abs());
                p = self.mem[p as usize].hh().rh();
                k -= 1;
            }
        }
        At {
            log: self.host.lines.log.len(),
            marks: marks.min(i32::MAX as u32) as i32,
            taints: self.host.lines.taints.clone(),
            owes: Arc::default(),
        }
    }

    /// A run goes on from checkpoint `at` (none: from before any page), just
    /// restored, after `log`.
    pub fn lines_from(&mut self, at: Option<&At>, log: &[LineRead]) {
        self.host.lines = Lines {
            log: log.to_vec(),
            taints: at.map(|a| a.taints.clone()).unwrap_or_default(),
            ..Lines::default()
        };
        (self.ls_taints, self.ls_taint_bits) = taint_state(&self.host.lines.taints);
        self.ls_the_def = false;
        self.ls_def_reads = false;
        for s in at.iter().flat_map(|a| a.owes.iter()) {
            self.move_lines(s);
        }
    }

    /// The lines of the state, of a checkpoint after the edit of `s`, in the
    /// new numbering (the pdfTeX engine's `Shift::relocate`).
    fn move_lines(&mut self, s: &Shift) {
        let d = s.delta;
        for j in 1..=self.in_open.max(0) {
            if !level_tag(self, j).is_some_and(|t| s.tags.contains(&t)) {
                continue;
            }
            if j == self.in_open {
                self.line += d;
            } else {
                self.line_stack[j as usize] += d;
            }
        }
        let moved = |tag: i32, v: i32| match s.tags.contains(&tag)
            && v.unsigned_abs() as i64 >= s.after as i64
        {
            true => shifted(v, d),
            false => v,
        };
        let np = self.nest_ptr.max(0);
        for k in 0..np {
            let v = moved(nest_tag(self, k), self.nest[k as usize].ml_field);
            self.nest[k as usize].ml_field = v;
        }
        self.cur_list.ml_field = moved(nest_tag(self, np), self.cur_list.ml_field);
        // (e-TeX's group lines, saved below each boundary)
        if self.eTeX_mode == 1 {
            let (mut b, mut level) = (self.cur_boundary, self.cur_level);
            while b > 0 {
                let v = self.save_stack[b as usize - 1].int();
                let v = moved(group_tag(self, level), v);
                self.save_stack[b as usize - 1].set_int(v);
                b = self.save_stack[b as usize].hh().rh();
                level -= 1;
            }
        }
        // (the current conditional's, then those the nodes keep)
        let mut k = self.ls_cond_depth;
        self.if_line = moved(cond_tag(self, k), self.if_line);
        let mut p = self.cond_ptr;
        while p > 0 {
            k -= 1;
            let v = moved(cond_tag(self, k), self.mem[p as usize + 1].int());
            self.mem[p as usize + 1].set_int(v);
            p = self.mem[p as usize].hh().rh();
        }
    }

    /// A line number is read or printed.
    fn ls_note(&mut self, r: LineRead) {
        self.host.lines.log.push(r);
    }

    /// `\inputlineno` was read.
    pub fn ls_line_read(&mut self) {
        let r = level_read(self, self.in_open);
        if std::mem::take(&mut self.host.lines.confine) {
            self.host.lines.def_reads.push(r);
            self.ls_def_reads = true;
        } else {
            self.ls_note(r);
        }
    }

    /// `scan_toks` is about to expand a `\the`; `d`: in the body of a
    /// definition.
    #[inline(always)]
    pub fn ls_the_begin(&mut self, d: bool) {
        self.ls_the_def = d;
    }

    /// `the_toks` starts: whether it is that `\the`.
    #[inline(always)]
    pub fn ls_the_take(&mut self) -> bool {
        std::mem::replace(&mut self.ls_the_def, false)
    }

    /// That `the_toks` has its token.
    pub fn ls_the_direct(&mut self) {
        if self.cur_cmd == last_item && self.cur_chr == input_line_no_code {
            self.host.lines.confine = true;
        }
    }

    /// `scan_toks` is done; `d`: a definition, whose list is `def_ref`.
    pub fn ls_toks_done(&mut self, d: bool) {
        self.host.lines.confine = false;
        if !std::mem::replace(&mut self.ls_def_reads, false) {
            return;
        }
        let reads = std::mem::take(&mut self.host.lines.def_reads);
        if !d {
            // (cannot happen: only a definition confines a read)
            self.host.lines.log.extend(reads);
            return;
        }
        let head = self.def_ref;
        let first = self.mem[head as usize].hh().rh();
        self.host.lines.taints.push(Taint { head, first, reads });
        (self.ls_taints, self.ls_taint_bits) = taint_state(&self.host.lines.taints);
    }

    /// Token list `p` (its reference count) is expanded or compared.
    #[inline(always)]
    pub fn ls_use(&mut self, p: i32) {
        if self.ls_taints != 0 && self.ls_taint_bits & taint_bit(p) != 0 {
            self.ls_used(p, false);
        }
    }

    /// Token list `p` (its first token, or its head) is shown: while a
    /// definition holding confined reads is scanned, it may be that one.
    #[inline(always)]
    pub fn ls_show(&mut self, p: i32) {
        if self.ls_def_reads {
            let r = self.host.lines.def_reads.clone();
            self.host.lines.log.extend(r);
        }
        if self.ls_taints != 0 && self.ls_taint_bits & taint_bit(p) != 0 {
            self.ls_used(p, true);
        }
    }

    #[inline(never)]
    fn ls_used(&mut self, p: i32, first_too: bool) {
        let l = &mut self.host.lines;
        let before = l.log.len();
        for t in &l.taints {
            if p > 0 && (t.head == p || first_too && t.first == p) {
                l.log.extend(t.reads.iter().cloned());
            }
        }
        // (a recorded call would be replayed without the note)
        if self.host.lines.log.len() != before && self.intr_rec_on {
            self.flashtex_intr_abort(0);
        }
    }

    /// Token list `p` (its reference count) is freed.
    #[inline(always)]
    pub fn ls_free(&mut self, p: i32) {
        if self.ls_taints != 0 && self.ls_taint_bits & taint_bit(p) != 0 {
            self.host.lines.taints.retain(|t| t.head != p);
            (self.ls_taints, self.ls_taint_bits) = taint_state(&self.host.lines.taints);
        }
    }

    /// File level `j`'s line is printed.
    pub fn ls_print_level(&mut self, j: i32) {
        self.ls_note(level_read(self, j));
    }

    /// A line number `v` of a file TeX does not know is printed.
    pub fn ls_print_unknown(&mut self, v: i32) {
        if v != 0 {
            self.ls_note(LineRead {
                tag: 0,
                known: false,
                line: v,
            });
        }
    }

    /// A box report prints `pack_begin_line`, a copy of the line of the
    /// semantic level of the file `ls_pack_tag`, if not 0, and `line`.
    pub fn ls_box_lines(&mut self) {
        if self.pack_begin_line != 0 {
            self.ls_note(LineRead {
                tag: self.ls_pack_tag,
                known: self.ls_pack_tag >= 0,
                line: self.pack_begin_line,
            });
        }
        self.ls_print_level(self.in_open);
    }
}
