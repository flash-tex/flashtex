//! Convergence (DESIGN.md §5.3, docs/design/xetex/INCREMENTAL.md §4): a run restarted from S₀ or a page checkpoint compares its state
//! after each page with the last complete run's after the same page; where
//! they are the same up to where dynamic memory put things, the rest of the
//! old run stands.
//!
//! The test runs at the page checkpoints of a restarted run until it
//! passes; the run then takes the old run's later pages over and goes on
//! from the last of them (`Globals::conv_jump`).
//! `FLASHTEX_UNICODE_CONV=0` turns the test off, and `measure` tests without
//! the jump, the run going on to its end. `FLASHTEX_UNICODE_CONV_DEBUG=1`
//! prints notes to standard error, prefixed `[conv]`, and checks the claim at
//! the end of the run: every page after the convergence point must be the old
//! run's page (its display list frame).
//!
//! The test, after the pdfTeX engine's (`crates/flashtex-engine/src/incr.rs`
//! `IncrRun::test` and `same_words`):
//! 1. the file globals: the same files at the same places (an edited
//!    file's offset after the edit, moved by it), the same external
//!    effects and run state;
//! 2. the reads: the old run reads no changed file from here on, makes no
//!    lookup whose answer changed, and reads no file either run writes (up
//!    to its last page checkpoint; `\end{document}`'s reads would run live);
//! 3. the state outside the word space ([`Globals::host_vs`]);
//! 4. the word space: the differing words, less dead ones ([`dead_word`])
//!    and positions in the XDV stream (which only feeds the display list,
//!    page by page, in PDF mode), must be free cells or lie in what the
//!    structural comparison (`crate::iso`) walks, and that comparison must
//!    find the two states alike.

use crate::ckpt::Record;
use crate::generated::Globals;
use crate::iso::{EqtbScan, HostSide, Iso};
use crate::statediff::{ScalarSlot, WordDiff};
use crate::system::Stream;
use flashtex_engine::arena::{Branch, CheckpointId, ChunkDiff, CHUNK_BYTES};
use flashtex_engine::lineshift::{LineRead, Shift};
use flashtex_engine::system::{out_key_of, Instance, ReadLog};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

/// An old page checkpoint after the restart point.
pub struct OldPage {
    pub pages: usize,
    /// How many output opens the old run had made (`PageCk::opens`).
    pub opens: usize,
    pub id: CheckpointId,
    pub rec: Record,
    /// Its output's state (the document then).
    pub out: Option<Arc<crate::ckpt::OutSnap>>,
    pub reads: (usize, usize, usize),
    /// READ-TRACK (`crate::dormant`): its record of the counts.
    pub dorm: flashtex_engine::dormant::Dorm,
    /// The register log's length then (`PageCk::regs`).
    pub regs: usize,
    /// `PageCk::lines`.
    pub lines: crate::lineshift::At,
    /// `PageCk::warns`.
    pub warns: [u64; 2],
    /// `PageCk::fix`.
    pub fix: Arc<Vec<crate::regtrack::Fix>>,
}

/// An edit of a user's file: bytes `prefix..old_end` of the old text
/// became `prefix..old_end + delta` of the new.
#[derive(Clone, Debug)]
pub struct Edit {
    pub path: String,
    pub prefix: u64,
    pub old_end: u64,
    pub delta: i64,
}

impl Edit {
    /// The edit between `old` and `new`.
    pub fn between(path: &str, old: &[u8], new: &[u8]) -> Edit {
        let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        let room = old.len().min(new.len()) - prefix;
        let suffix = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(room)
            .take_while(|(a, b)| a == b)
            .count();
        Edit {
            path: path.to_string(),
            prefix: prefix as u64,
            old_end: (old.len() - suffix) as u64,
            delta: new.len() as i64 - old.len() as i64,
        }
    }
}

/// What the restarted run needs of the last complete one.
pub struct Old {
    /// (taken by the jump, which keeps the old run's checkpoints)
    pub branch: Option<Branch>,
    pub pages: Vec<OldPage>,
    /// The old run's pages as it built them (its newest page checkpoint's
    /// document), for the jump to build again ([`crate::out::replay_page`]).
    pub doc_pages: Vec<Arc<crate::out::doc::Built>>,
    /// That document's resource keys (`out::replay_page` sends a page's
    /// frame again where its resources are named alike).
    pub doc_keys: Option<crate::out::doc::DocKeys>,
    /// The old run's output files as it left them (those open at one of
    /// its page checkpoints), and its terminal.
    pub old_files: std::collections::HashMap<String, Arc<Vec<u8>>>,
    pub old_terminal: Arc<Vec<u8>>,
    /// The old run's diagnostics notes (`crate::diag`), at their offsets
    /// in `old_terminal`.
    pub old_notes: Arc<Vec<Arc<flashtex_engine::diag::Note>>>,
    /// Where the jump went: (the claim's page, the page it went on from).
    pub jumped: Option<(usize, usize)>,
    /// The output files as the jump wrote them: this run's bytes up to the
    /// convergence point, then the old run's to its end.
    pub joined_files: Vec<(String, Vec<u8>)>,
    /// The page checkpoint (an index into `pages`) this run is only to
    /// come to in the old run's state (`resident::Engine::nearer`).
    pub compare_at: Option<usize>,
    /// It then stops, for one from nearer the edit.
    pub go_back: bool,
    /// Whether it did.
    pub verified: Option<bool>,
    /// The reads by the last size read that is out of date
    /// (`resident::Engine::old_sizes`): no jump before it.
    pub old_sizes: usize,
    /// Whether the first test found the old run's state, with no value of
    /// its own that the old run does not read.
    pub alike: Option<bool>,
    /// The output files the old run opened, in order, and how many of them
    /// before the restart point.
    pub old_opens: Vec<String>,
    pub from_opens: usize,
    /// What each held when the old run opened the file again
    /// (`flashtex_engine::system::instances_since`).
    pub old_instances: Vec<Option<Instance>>,
    /// Those another program changed since (by `out_key`).
    pub foreign: HashSet<String>,
    /// Why the claim's jump was not made, if it was not.
    pub refused: Option<String>,
    /// The read journal's lengths at the restore target (files, lookups,
    /// outputs).
    pub from_reads: (usize, usize, usize),
    /// The user's files' edits, and every file read since S₀ that changed
    /// (an edit's or another's).
    pub edits: Vec<Edit>,
    /// The edits that moved lines (`crate::lineshift`), in the old run's
    /// numbering; where the old run read or printed one.
    pub shifts: Vec<Shift>,
    pub lines: Arc<Vec<LineRead>>,
    pub changed: HashSet<String>,
    /// The first lookup since S₀ whose answer changed (its index).
    pub lookup: Option<usize>,
    /// The old run's read journal.
    pub journal: Option<ReadLog>,
    /// The `eqtb` pointer entries of the restore target, and their macro
    /// bodies as far as known (`iso::Bodies`).
    pub eqtb_pointers: Arc<Vec<i32>>,
    pub eqtb_bodies: Arc<crate::iso::Bodies>,
    /// Where the test passed: (pages shipped, index into `pages`).
    pub claim: Option<(usize, usize)>,
    /// Each test: pages shipped, the answer, milliseconds.
    pub tests: Vec<(usize, Result<usize, String>, f64)>,
    /// READ-TRACK (`crate::dormant`): the claim's test passed but for a
    /// dormant line; what the jump puts in, and where it goes on from.
    pub dormant: Option<crate::dormant::Jump>,
    /// The old run's register log (`crate::regtrack`).
    pub regs: Arc<crate::regtrack::Log>,
    /// Its length at the restore target (where the live run's begins).
    pub regs_from: usize,
    /// The claim's test passed but for registers the old run does not read
    /// (`crate::regtrack`): their new words, and where the jump goes on
    /// from (an index into `pages`).
    pub reg_jump: Option<(Vec<(usize, u64)>, usize)>,
    /// Likewise for pointer values: skip registers, macros ([`PtrJump`]).
    pub glue_jump: Option<PtrJump>,
    /// The claim's test passed but for `history`, higher or lower in the
    /// new run ([`Raise`]).
    pub raise: Option<Raise>,
}

/// `history` (xetex.web §76) only rises during a run (`begin_diagnostic`
/// and `error` raise it to a level, and nothing reads it before the run's
/// end but `confusion` and the fatal stops, which end the run). Where it is
/// all that differs at the comparison point, each of the old run's later
/// states is the new run's with its `history` at the larger of the new
/// run's and the levels the old run raised it to since: the new run's
/// where that is higher than the old run's (the old run's later raises are
/// in both), else counted (`changes/history.ch`, `PageCk::warns`). The
/// jump puts it there (`Arena::map_from`).
#[derive(Clone, Copy, Debug)]
pub struct Raise {
    /// The word holding `history`, and the bit where it starts.
    pub off: usize,
    pub shift: u32,
    /// The new run's level.
    pub level: i32,
    /// Lower than the old run's.
    pub lower: bool,
}

impl Raise {
    /// Word `v` with its `history` `f` of what it is.
    fn with(&self, v: u64, f: impl Fn(i32) -> i32) -> u64 {
        let h = f((v >> self.shift) as u32 as i32);
        v & !(0xffff_ffffu64 << self.shift) | (h as u32 as u64) << self.shift
    }

    /// The level the old run raised `history` to between two page
    /// checkpoints (`PageCk::warns` there).
    pub fn raised(a: [u64; 2], b: [u64; 2]) -> i32 {
        if b[1] != a[1] {
            2
        } else if b[0] != a[0] {
            1
        } else {
            0
        }
    }
}

impl Globals {
    /// `history` is raised to at least `l` here (`changes/history.ch`).
    #[inline(never)]
    pub fn flashtex_warned(&mut self, l: i32) {
        let k = usize::from(l >= 2);
        self.host.warns[k] = self.host.warns[k].wrapping_add(1);
    }
}

impl Old {
    /// Where a jump from the old page checkpoint `i` goes on from: the
    /// newest old page checkpoint with its external effects (which only
    /// grow), where what each file held that the old run opened for output
    /// in between is known, before the old run reads or prints a line an
    /// edit moved, and whose lines can be put right. The old run's later
    /// reads, lookups and opens run live again, so the test reads only up to
    /// there.
    pub fn target(&self, i: usize) -> usize {
        let op = &self.pages[i];
        let since = &self.lines[op.lines.log.min(self.lines.len())..];
        let moved = |r: &LineRead| self.shifts.iter().any(|s| s.moves(r));
        let lines_to = match self.shifts.is_empty() {
            true => None,
            false => since.iter().position(moved).map(|n| op.lines.log + n),
        };
        (i..self.pages.len())
            .rev()
            .find(|&j| {
                let p = &self.pages[j];
                lines_to.is_none_or(|n| p.lines.log <= n)
                    && !self.shifts.iter().any(|s| p.lines.dirty(s))
                    && p.rec.effects == op.rec.effects
                    && self.opened_between(i, j).is_some()
            })
            .unwrap_or(i)
    }

    /// The files the old run opened for output between its page checkpoints
    /// `i` and `j`, with what each held at `j` (its stream's length cuts one
    /// open there): `None`, what it left at its end. Nothing where that is
    /// not known for one of them.
    fn opened_between(&self, i: usize, j: usize) -> Option<Vec<(&str, Option<&Instance>)>> {
        let (from, to) = (self.pages[i].opens, self.pages[j].opens);
        let open_at_i = |p: &str| {
            self.pages[i]
                .rec
                .files
                .iter()
                .any(|f| matches!(&f.stream, Stream::Out { path, .. } if out_key_of(path) == out_key_of(p)))
        };
        let mut out: Vec<(&str, Option<&Instance>)> = vec![];
        for n in (from..to).rev() {
            let p = self.old_opens.get(n)?.as_str();
            if out.iter().any(|(q, _)| out_key_of(q) == out_key_of(p)) {
                continue;
            }
            // (the PDF and the log are not kept, `Resident::guard_out`)
            let ext = std::path::Path::new(p).extension();
            if ext.is_some_and(|e| e == "pdf" || e == "log")
                || open_at_i(p)
                || self.foreign.contains(&*out_key_of(p))
            {
                return None;
            }
            let again = self.old_opens[to..]
                .iter()
                .any(|q| out_key_of(q) == out_key_of(p));
            let held = match again {
                true => Some(self.old_instances.get(n)?.as_ref()?),
                false => None,
            };
            out.push((p, held));
        }
        Some(out)
    }

    /// All the old run wrote of output file `path`, open after its first
    /// `opens` output opens: what it held when the run opened it again later
    /// (closed, read and written anew), else what the run left at its end.
    fn old_bytes(&self, path: &str, opens: usize) -> Option<&[u8]> {
        let same = |q: &String| out_key_of(q) == out_key_of(path);
        let (before, since) = self.old_opens.split_at_checked(opens)?;
        if !since.iter().any(same) {
            return self.old_files.get(path).map(|d| &d[..]);
        }
        match self.old_instances.get(before.iter().rposition(same)?)? {
            Some(Instance::Bytes(d)) => Some(&d[..]),
            _ => None,
        }
    }

    /// Where the jump from old page checkpoint `i` goes on from: [`target`](Self::target),
    /// or before the old run reads a dormant line (`crate::dormant`).
    pub fn jump_target(&self, i: usize) -> usize {
        let t = match &self.dormant {
            Some(d) => self.target(i).min(d.to),
            None => self.target(i),
        };
        let t = match &self.reg_jump {
            Some((_, to)) => t.min(*to),
            None => t,
        };
        match &self.glue_jump {
            Some(g) => t.min(g.to),
            None => t,
        }
    }

    /// Whether the old page checkpoint `i` comes before an edit in a file it
    /// reads: no test can pass there.
    fn before_edit(&self, i: usize) -> bool {
        let files = self.pages[i].rec.files.iter();
        files
            .filter_map(|f| match &f.stream {
                Stream::In { path, offset } => Some((path, *offset)),
                _ => None,
            })
            .any(|(p, at)| self.edits.iter().any(|e| e.path == *p && at < e.old_end))
    }

    pub fn summary(&self) -> String {
        let ms: f64 = self.tests.iter().map(|t| t.2).sum();
        let fails: Vec<String> = self
            .tests
            .iter()
            .filter_map(|(p, r, ms)| r.as_ref().err().map(|e| format!("p{p} {ms:.1}ms: {e}")))
            .take(6)
            .collect();
        format!(
            "{} tests, {:.1} ms; claim {:?}; {}",
            self.tests.len(),
            ms,
            self.claim.map(|c| c.0),
            fails.join(" | ")
        )
    }
}

impl Globals {
    /// `p` is a native character node that xetex.web made only to ask for
    /// its glyph (`compute_ot_math_accent_pos`, `make_scripts`'s OpenType
    /// math kerning) and never frees: from here on nothing reads it
    /// (changes/checkpoint.ch). Its words become
    /// [`crate::iso::DEAD_NODE_WORD`], which the convergence test reads as
    /// garbage; it stays allocated, as in xetex.
    pub fn flashtex_dead_node(&mut self, p: i32) {
        // native_size(p) == mem[p+4].qqqq.b0: the size it was allocated with
        let size = self.mem[crate::ix::U((p + 4) as usize)].qqqq().b0();
        let w = crate::generated::types::memory_word::from_bits(crate::iso::DEAD_NODE_WORD);
        for k in 0..size {
            self.mem[crate::ix::U((p + k) as usize)] = w;
        }
    }
}

/// Whether the test's notes are printed, and its claims checked
/// at the end of the run (`FLASHTEX_UNICODE_CONV_DEBUG=1`).
pub fn on() -> bool {
    std::env::var_os("FLASHTEX_UNICODE_CONV_DEBUG").is_some_and(|v| v != "0")
}

/// Whether a restarted run tests for convergence and jumps
/// (`FLASHTEX_UNICODE_CONV=0` turns it off; `=measure` tests without
/// jumping).
pub fn enabled() -> bool {
    std::env::var("FLASHTEX_UNICODE_CONV").map_or(true, |v| v != "0")
}

fn jumps() -> bool {
    std::env::var("FLASHTEX_UNICODE_CONV").map_or(true, |v| v != "0" && v != "measure")
}

impl Globals {
    /// After the page checkpoint of page `pages`: the test against the old
    /// run's, until one passes.
    pub(crate) fn conv_test(&mut self, pages: usize) {
        let Some(c) = self.host.resident.as_mut().and_then(|r| r.conv.take()) else {
            return;
        };
        let mut c = c;
        if let Some(i) = c.compare_at.filter(|&i| c.pages[i].pages <= pages) {
            let r = match c.pages[i].pages == pages {
                true => self.same_so_far(&c, i),
                false => Err("no page checkpoint there".into()),
            };
            if on() {
                eprintln!("[conv] page {pages}, before the edit: {r:?}");
            }
            c.verified = Some(r.is_ok());
            if r.is_err() || !c.go_back {
                c.compare_at = None;
            } else if let Some(r) = self.host.resident.as_mut() {
                r.conv = Some(c);
                std::panic::resume_unwind(Box::new(crate::resident::Cancelled));
            }
        }
        // (a test costs a few milliseconds: none where a jump could save
        // less than two pages, and none after eight have failed; nor before
        // the edit, which a run that restarted far before it reached with
        // its eight used up; nor before the page typed on is out, which would
        // wait for a test that fails)
        let typed_out = (self.host.resident.as_ref()).is_none_or(|r| r.typed.is_none());
        let worth =
            c.pages.last().is_some_and(|l| l.pages >= pages + 2) && c.tests.len() < 8 && typed_out;
        // (the openings of the edited files so far: no page a convergence
        // keeps opens one again)
        let tagged = (c.shifts.iter())
            .map(|s| crate::lineshift::with_tags(self, s))
            .collect::<Result<Vec<_>, _>>();
        let worth = worth && c.claim.is_none() && tagged.is_ok();
        c.shifts = tagged.unwrap_or(c.shifts);
        if worth {
            let old = c.pages.iter().position(|p| p.pages == pages);
            // (not where a jump goes no further: `Old::target`)
            if let Some(i) = old.filter(|&i| {
                !c.before_edit(i) && c.pages[i].reads.0 >= c.old_sizes && c.target(i) > i
            }) {
                let t = Instant::now();
                let mut dormant = None;
                let mut reg_jump = None;
                let mut raise = None;
                let mut glue_jump = None;
                let r = self.conv_check(
                    &c,
                    i,
                    &mut dormant,
                    &mut reg_jump,
                    &mut raise,
                    &mut glue_jump,
                );
                let ms = t.elapsed().as_secs_f64() * 1e3;
                if on() {
                    eprintln!("[conv] page {pages}: {r:?} ({ms:.2} ms)");
                    if let Some(d) = &dormant {
                        eprintln!(
                            "[conv]   a dormant line ({} words): kept to page {}",
                            d.words.len(),
                            c.pages[d.to].pages
                        );
                    }
                    if let Some(h) = &raise {
                        eprintln!("[conv]   history: {} from here on", h.level);
                    }
                    if let Some(g) = &glue_jump {
                        eprintln!(
                            "[conv]   {} pointer values the old run does not read: kept to page {}",
                            g.keys.len(),
                            c.pages[g.to].pages
                        );
                    }
                    if let Some((w, to)) = &reg_jump {
                        eprintln!(
                            "[conv]   {} registers the old run does not read: kept to page {}",
                            w.len(),
                            c.pages[*to].pages
                        );
                    }
                }
                let ok = r.is_ok();
                let same = dormant.is_none() && reg_jump.is_none() && glue_jump.is_none();
                c.alike.get_or_insert(ok && same && raise.is_none());
                c.tests.push((pages, r, ms));
                if ok {
                    c.claim = Some((pages, i));
                    c.dormant = dormant;
                    c.reg_jump = reg_jump;
                    c.glue_jump = glue_jump;
                    c.raise = raise;
                    if jumps() {
                        let t = Instant::now();
                        match self.conv_jump(&mut c, i) {
                            Ok(to) => {
                                c.jumped = Some((pages, to));
                                self.typed_out();
                                if on() {
                                    eprintln!(
                                        "[conv] jumped at page {pages} to page {to} ({:.2} ms)",
                                        t.elapsed().as_secs_f64() * 1e3
                                    );
                                }
                            }
                            Err(e) => {
                                if on() {
                                    eprintln!("[conv] no jump at page {pages}: {e}");
                                }
                                c.refused = Some(e);
                            }
                        }
                    }
                }
            }
        }
        if let Some(r) = self.host.resident.as_mut() {
            r.conv = Some(c);
        }
    }

    /// `FLASHTEX_UNICODE_CHECKMEM=1`: walk the live state from the roots
    /// (`Iso::walk_one`) and print the allocated cells nothing reaches: a
    /// root or node field the structural comparison misses (the pdfTeX
    /// engine's `checkmem`).
    pub(crate) fn check_mem(&mut self, page: usize) {
        if std::env::var_os("FLASHTEX_UNICODE_CHECKMEM").is_none() {
            return;
        }
        let layout = crate::statediff::scalar_layout(self);
        let g: &Globals = self;
        let w = |p: usize| g.mem[p].to_bits();
        let Some(free) = free_cells(&w, g.avail, g.rover, g.lo_mem_max, g.hi_mem_min, g.mem_end)
        else {
            eprintln!("[checkmem] page {page}: the free lists cannot be read");
            return;
        };
        if let Ok((nodes, missed, n_missed, n_leaked)) =
            Iso::classify_unreached(g, &layout, &free, g.hyph_list.len(), 12)
        {
            eprintln!(
                "[checkmem] page {page}: {n_missed} cells referenced but unreached {missed:?}, {n_leaked} leaked ({nodes} nodes)"
            );
        }
        match Iso::walk_one(g, &layout, &free, g.hyph_list.len(), 12) {
            Err(e) => eprintln!("[checkmem] page {page}: walk failed: {e}"),
            Ok((nodes, missed, count)) => {
                let cells: Vec<String> = missed
                    .iter()
                    .map(|&p| format!("{p}:{:#018x}", g.mem[p as usize].to_bits()))
                    .collect();
                eprintln!(
                    "[checkmem] page {page}: {count} allocated cells unreached ({nodes} nodes): {}",
                    cells.join(" ")
                );
                if count > 0 {
                    for &m in missed.iter().take(1) {
                        let who = crate::iso::who_points(g, &layout, &[m], 60);
                        eprintln!("[checkmem]   {m} pointed at from: {}", who.join(" "));
                    }
                }
            }
        }
    }

    /// The convergence jump (DESIGN.md §5.3): the live state is the old
    /// run's at its page checkpoint `c.pages[i]` (the test passed). Take the
    /// old run's state over and go on from its newest page checkpoint `L`
    /// with no external effect since (its later pages, and
    /// `\end{document}`, run live again):
    ///
    /// * the word space: the old run's state at `c.pages[i]` adopted whole
    ///   (the test allowed dead words, free cells and node addresses to
    ///   differ), the old run's checkpoints from there on kept
    ///   (`Arena::converge`), and `L` restored;
    /// * each output file open there: the new run's bytes so far, then the
    ///   old run's from its length at the convergence point; the terminal
    ///   likewise; the read journal likewise; a file the old run opened in
    ///   between (an `\include`'s `.aux`), what it held at `L`;
    /// * the source map: the old run's (spans and files keep their numbers
    ///   for the engine's life, `crate::dlsource`);
    /// * the document: the old run's pages after the convergence point
    ///   built again into this run's document from their XDV bytes
    ///   ([`crate::out::replay_page`]), and sent;
    /// * the old run's checkpoints after the convergence point up to `L`,
    ///   re-based (output lengths, edited files' offsets, the terminal, the
    ///   journal's counts, output opens; each with the document as
    ///   rebuilt), are this run's.
    ///
    /// `Err` before anything changed: no jump (the run goes on). A failure
    /// after the state began to change ends the run (a panic, which the
    /// resident engine reports as a failure and recovers from).
    fn conv_jump(&mut self, c: &mut Old, i: usize) -> Result<usize, String> {
        let op = &c.pages[i];
        // `L`: the newest old page checkpoint with the convergence point's
        // external effects (`Old::target`; and, past a dormant line, before
        // the old run reads it: `crate::dormant`)
        let j = c.jump_target(i);
        if j == i {
            return Err("no later page checkpoint to go on from".into());
        }
        let l = &c.pages[j];
        let (k, lp) = (op.pages, l.pages);
        let old_built = c
            .doc_pages
            .get(k..lp)
            .ok_or("the old run's pages are not kept")?;
        if old_built.iter().any(|b| b.replay.is_none()) {
            return Err("an old page's XDV is not kept".into());
        }
        if !self.has_saved(l.id) {
            return Err("no host state saved with the old checkpoint".into());
        }
        if !c.branch.as_ref().is_some_and(|b| b.ids().contains(&op.id)) {
            return Err("the old checkpoint is not in the branch".into());
        }
        let r = self.host.resident.as_ref().ok_or("not resident")?;
        let new_ck = r.pages.last().ok_or("no page checkpoint")?;
        let (new_rec, new_reads, new_opens) = (new_ck.rec.clone(), new_ck.reads, new_ck.opens);
        let new_regs = new_ck.regs;
        let new_lines = new_ck.lines.log;
        let new_warns = new_ck.warns;
        let out = self.host.out.as_ref().ok_or("no output")?;
        if out.doc.pages.len() != k || new_ck.pages != k {
            return Err("the document's pages are not the run's".into());
        }
        let (pdf_name, pdf_open) = (out.pdf_name.clone(), out.pdf.is_some());
        // READ-TRACK-3: where this run's document at the convergence point
        // is the old run's there (`out::same_doc`), building the old pages
        // again would make the old run's later documents. Then those are
        // taken over (`out::adopt_doc`), with the pages' frames, and the
        // carried checkpoints keep the old run's documents. Where only the
        // pages differ (an edit on them that left the rest of the document
        // as it was: `Doc::alike`), the same holds but for those pages, and
        // the carried checkpoints' documents get this run's pages up to `k`
        // (`patch`).
        let mut patch = false;
        let take_docs: Option<Vec<Arc<crate::ckpt::OutSnap>>> = op
            .out
            .as_ref()
            .filter(|at_k| {
                crate::out::same_doc(&out.doc, &at_k.doc)
                    || match out.doc.alike(&at_k.doc) {
                        Ok(()) => {
                            patch = true;
                            true
                        }
                        Err(what) => {
                            if on() {
                                eprintln!("[conv]   documents differ: {what}");
                            }
                            false
                        }
                    }
            })
            .and_then(|_| {
                c.pages[i + 1..=j]
                    .iter()
                    .map(|p| {
                        p.out
                            .clone()
                            .filter(|s| s.pdf_name == pdf_name && s.pdf_open == pdf_open)
                    })
                    .collect()
            })
            // (the same XDV is not the same images: a picture's file may
            // have changed since the old run loaded it, #2444)
            .filter(|snaps: &Vec<Arc<crate::ckpt::OutSnap>>| {
                snaps.last().is_none_or(|s| s.doc.images.fresh())
            });
        // the output files open at the convergence point: (path, new
        // length, old length), and their bytes after the jump
        let mut splice: Vec<(String, u64, u64)> = vec![];
        for (a, b) in op.rec.files.iter().zip(&new_rec.files) {
            if let (Stream::Out { path, len: ol, .. }, Stream::Out { len: nl, .. }) =
                (&a.stream, &b.stream)
            {
                if !splice.iter().any(|s| s.0 == *path) {
                    splice.push((path.clone(), *nl, *ol));
                }
            }
        }
        let mut contents = vec![];
        for (p, nl, ol) in &splice {
            let now = std::fs::read(p).map_err(|e| format!("{p}: {e}"))?;
            let old = (c.old_bytes(p, op.opens))
                .ok_or_else(|| format!("{p}: the old run's bytes are not kept"))?;
            if (now.len() as u64) < *nl || (old.len() as u64) < *ol {
                return Err(format!("{p} is shorter than the runs wrote"));
            }
            let mut v = now[..*nl as usize].to_vec();
            v.extend_from_slice(&old[*ol as usize..]);
            contents.push((p.clone(), v));
        }
        // the files the old run opened in between, as it had them at `L`;
        // and whole, one it did not open again
        let mut held: Vec<(String, Option<Vec<u8>>)> = vec![];
        let between = (c.opened_between(i, j)).ok_or("an output file is not kept")?;
        for (p, at_l) in between {
            match at_l {
                Some(Instance::Bytes(d)) => held.push((p.to_string(), Some(d.to_vec()))),
                Some(Instance::Gone) => held.push((p.to_string(), None)),
                None => contents.push((p.to_string(), r.left(p)?)),
            }
        }
        let new_opens_now = r.opens.len();
        if new_opens_now != new_opens {
            return Err("the output opens are not as the records say".into());
        }
        let old_opens = c.old_opens[op.opens..l.opens].to_vec();
        let old_instances = (op.opens..l.opens)
            .map(|n| c.old_instances.get(n).cloned().flatten())
            .collect::<Vec<_>>();
        let term_delta = new_rec.terminal_len as i64 - op.rec.terminal_len as i64;
        let notes_delta = new_rec.notes_len as i64 - op.rec.notes_len as i64;
        let reads_delta = (
            new_reads.0 as i64 - op.reads.0 as i64,
            new_reads.1 as i64 - op.reads.1 as i64,
            new_reads.2 as i64 - op.reads.2 as i64,
        );
        let opens_delta = new_opens as i64 - op.opens as i64;
        // (the missfont.log notes: this run's so far, then the old run's
        // from the convergence point on)
        let new_missfont = flashtex_engine::system::missfont_bytes();
        let remap = |rec: &Record| -> Result<Record, String> {
            let mut r = rec.clone();
            let mut m = new_missfont.clone();
            m.extend_from_slice(rec.missfont.get(op.rec.missfont.len()..).unwrap_or(&[]));
            r.missfont = m;
            for f in r.files.iter_mut() {
                match &mut f.stream {
                    Stream::Out { path, len, prefix } => {
                        let Some(s) = splice.iter().find(|s| s.0 == *path) else {
                            // (opened in between: the old run's bytes)
                            if prefix.is_none() && old_opens.contains(path) {
                                continue;
                            }
                            return Err(format!("{path} is no output file of the old run"));
                        };
                        if prefix.is_some() || *len < s.2 {
                            return Err(format!("{path}: not a page checkpoint's stream"));
                        }
                        *len = *len - s.2 + s.1;
                    }
                    Stream::In { path, offset } => {
                        if let Some(e) = c.edits.iter().find(|e| e.path == *path) {
                            if *offset < e.old_end {
                                return Err(format!("{path} is read before its edit later"));
                            }
                            *offset = (*offset as i64 + e.delta) as u64;
                        }
                    }
                    _ => {}
                }
            }
            r.terminal_len = (r.terminal_len as i64 + term_delta) as usize;
            r.notes_len = (r.notes_len as i64 + notes_delta) as usize;
            Ok(r)
        };
        let shift = |n: usize, d: i64| (n as i64 + d) as usize;
        let mut carried = vec![];
        for (n, p) in c.pages[i + 1..=j].iter().enumerate() {
            let rec = remap(&p.rec)?;
            carried.push(crate::ckpt::PageCk {
                id: p.id,
                pages: p.pages,
                rec,
                out: None,
                reads: (
                    shift(p.reads.0, reads_delta.0),
                    shift(p.reads.1, reads_delta.1),
                    shift(p.reads.2, reads_delta.2),
                ),
                opens: shift(p.opens, opens_delta),
                dorm: p.dorm,
                regs: p.regs - op.regs + new_regs,
                lines: (p.lines).carried(p.lines.log - op.lines.log + new_lines, &c.shifts),
                warns: [0, 1].map(|k| {
                    p.warns[k]
                        .wrapping_sub(op.warns[k])
                        .wrapping_add(new_warns[k])
                }),
                // (the pointer values the old run does not read: this
                // run's values, `crate::regtrack::Fix`)
                fix: match &c.glue_jump {
                    Some(g) => Arc::new(crate::regtrack::merge_fixes(
                        &p.fix,
                        &g.keys,
                        g.per.get(n).map_or(&[][..], |v| &v[..]),
                    )),
                    None => p.fix.clone(),
                },
            });
        }
        let op_dorm = op.dorm;
        let mut dormant_words: Vec<(usize, u64)> = c
            .dormant
            .as_ref()
            .map(|d| d.words.clone())
            .unwrap_or_default();
        // (and the registers the old run does not read: `crate::regtrack`)
        if let Some((w, _)) = &c.reg_jump {
            dormant_words.extend_from_slice(w);
        }
        if self.host.regs.ev.len() != new_regs || self.host.lines.log.len() != new_lines {
            return Err("the register log is not as the records say".into());
        }
        let mut lines = self.host.lines.log.clone();
        lines.extend_from_slice(&c.lines[op.lines.log..l.lines.log]);
        let l_lines = carried.last().map(|p| p.lines.clone());
        // (pages whose lines cannot be put right are not restored)
        let spoilt: Vec<CheckpointId> = (c.pages[i + 1..=j].iter())
            .filter(|p| c.shifts.iter().any(|s| p.lines.dirty(s)))
            .map(|p| p.id)
            .collect();
        let carried_warns = carried.last().map(|p| p.warns);
        let l_fix = carried.last().map(|p| p.fix.clone()).unwrap_or_default();
        let l_rec = carried
            .last()
            .map(|p| p.rec.clone())
            .ok_or("nothing carried")?;
        let mut term = self.term_out.captured_bytes().to_vec();
        if term.len() != new_rec.terminal_len
            || c.old_terminal.len() < op.rec.terminal_len
            || c.old_terminal.len() < l.rec.terminal_len
        {
            return Err("the terminal is not as the records say".into());
        }
        term.extend_from_slice(&c.old_terminal[op.rec.terminal_len..]);
        // the notes likewise: this run's so far, then the old run's from the
        // convergence point on, moved as the terminal is
        if self.host.diag.len() != new_rec.notes_len
            || c.old_notes.len() < op.rec.notes_len
            || c.old_notes.len() < l.rec.notes_len
        {
            return Err("the notes are not as the records say".into());
        }
        let mut notes = self.host.diag.notes_from(0);
        notes.extend(crate::diag::shifted(
            &c.old_notes[op.rec.notes_len..],
            term_delta,
            &c.shifts,
        ));
        let jo = c.journal.as_ref().ok_or("no journal of the old run")?;
        if flashtex_engine::system::reads_len() != new_reads
            || jo.files.len() < l.reads.0
            || jo.lookups.len() < l.reads.1
            || jo.outputs.len() < l.reads.2
        {
            return Err("the read journals are not as the records say".into());
        }
        // The old run's state at the convergence point, whole (copied out
        // before the space changes).
        let branch = c.branch.as_ref().ok_or("no branch")?;
        let d = self.arena.diff_branch_all(branch, op.id)?;
        let adopt: Vec<(usize, Vec<u8>)> = d
            .differing
            .iter()
            .map(|&(ch, old, _)| {
                // SAFETY: `old` points at a whole chunk of the old run's,
                // unchanged until `d` is dropped (below, before any write).
                let b = unsafe { std::slice::from_raw_parts(old as *const u8, CHUNK_BYTES) };
                (ch as usize * CHUNK_BYTES, b.to_vec())
            })
            .collect();
        drop(d);
        let (op_id, l_id) = (op.id, l.id);
        let (op_reads, l_reads) = (op.reads, l.reads);
        let (op_regs, l_regs) = (op.regs, l.regs);
        let raise = c.raise;
        let op_warns = op.warns;
        let raises: Vec<(CheckpointId, [u64; 2])> =
            c.pages[i + 1..=j].iter().map(|p| (p.id, p.warns)).collect();
        let branch = c.branch.take().expect("checked");
        c.joined_files = contents.clone();
        let open_then: Vec<String> = (new_rec.files.iter())
            .filter_map(|f| match &f.stream {
                Stream::Out { path, .. } => Some(out_key_of(path).into_owned()),
                _ => None,
            })
            .collect();

        // ---- from here on the state changes: a failure ends the run ----
        let t_jump = Instant::now();
        let fail = |what: &str, e: String| -> ! { panic!("the convergence jump: {what}: {e}") };
        for (off, b) in &adopt {
            self.arena.write_through(*off, b);
        }
        self.arena.checkpoint();
        if let Err(e) = self.arena.converge(branch, op_id) {
            fail("converge", e);
        }
        // READ-TRACK (`crate::dormant`): the dormant line's new words in every
        // kept state from the convergence point on, before the restore of `L`
        // (and the unread registers' new values, `crate::regtrack`)
        if let Err(e) = self.arena.set_from(op_id, &dormant_words) {
            fail("the dormant line", e);
        }
        // (and `history`: [`Raise`])
        if let Some(r) = raise {
            let mut put = |id, f: &dyn Fn(i32) -> i32| {
                if let Err(e) = self.arena.map_from(id, r.off, &|v| r.with(v, f)) {
                    fail("history", e);
                }
            };
            if r.lower {
                // the new run's level, then the old run's raises since
                put(op_id, &|_| r.level);
                let mut at = r.level;
                for (id, warns) in &raises {
                    let l = Raise::raised(op_warns, *warns);
                    if l > at {
                        at = l;
                        put(*id, &|h| h.max(l));
                    }
                }
            } else {
                put(op_id, &|h| h.max(r.level));
            }
        }
        // the output opens: this run's, then the old run's up to `L`
        let keys: Vec<String> = (old_opens.iter())
            .map(|p| out_key_of(p).into_owned())
            .collect();
        flashtex_engine::system::keep_instances_before_jump(new_opens, &keys, &open_then);
        flashtex_engine::system::append_opens_kept(&keys, &old_instances);
        if let Some(r) = self.host.resident.as_mut() {
            for p in &old_opens {
                r.guard_out(p);
            }
            r.opens.extend(old_opens);
        }
        let contents = contents.into_iter().map(|(p, v)| (p, Some(v)));
        for (p, v) in contents.chain(held) {
            let done = match v {
                Some(v) => std::fs::write(&p, v),
                None => std::fs::remove_file(&p),
            };
            if let Err(e) = done {
                fail(&p, e.to_string());
            }
            flashtex_engine::system::stamp_output(&p);
        }
        if let Err(e) = self.restore(l_id) {
            fail("restore", e);
        }
        // (`L`'s pointer values as this run has them: `crate::regtrack`)
        if !l_fix.is_empty() {
            self.put_fixes(&l_fix);
        }
        self.lines_from(l_lines.as_ref(), &lines);
        if let Err(e) = self.restore_record(&l_rec, Some(&term), Some(&notes)) {
            fail("restore the files", e);
        }
        let mut jn = flashtex_engine::system::record_reads_into(None).unwrap_or_default();
        let own = jn.files.len();
        jn.extend_from(jo, op_reads, l_reads);
        if opens_delta != 0 {
            for f in jn.files_mut().iter_mut().skip(own) {
                let f = Arc::make_mut(f);
                f.opens = shift(f.opens, opens_delta);
            }
        }
        flashtex_engine::system::record_reads_into(Some(jn));
        // the register log likewise (`crate::regtrack`; where either log
        // stopped, this run's stops here)
        if self.host.regs.full_at.is_none() && c.regs.whole(op_regs, l_regs) {
            self.host
                .regs
                .ev
                .extend_from_slice(&c.regs.ev[op_regs..l_regs]);
        } else {
            self.host.regs.full_at.get_or_insert(new_regs);
        }
        self.host.regs.at_checkpoint();
        // (and the raises of `history`, counted as the carried checkpoints
        // count them)
        if let Some(last) = carried_warns {
            self.host.warns = last;
        }
        // the old run's pages, taken over or built again into this run's
        // document
        let t_state = t_jump.elapsed();
        let (mut t_replay, mut t_snap) = (0.0, 0.0);
        let adopted = take_docs.is_some();
        if let Some(snaps) = take_docs {
            let t = Instant::now();
            let at_l = snaps.last().expect("a page carried");
            if let Err(e) = crate::out::adopt_doc(self, &at_l.doc, k) {
                fail("the old document", e);
            }
            let mine = match (patch, self.host.out.as_ref()) {
                (true, Some(o)) => Some(o.doc.pages[..k].to_vec()),
                _ => None,
            };
            for (ck, s) in carried.iter_mut().zip(snaps) {
                ck.out = Some(match &mine {
                    Some(pages) => {
                        let mut s = (*s).clone();
                        s.doc.pages[..k].clone_from_slice(pages);
                        Arc::new(s)
                    }
                    None => s,
                });
            }
            t_replay = t.elapsed().as_secs_f64() * 1e3;
        }
        for (n, b) in old_built.to_vec().iter().enumerate() {
            if adopted {
                break;
            }
            let page_no = k + n + 1;
            let t = Instant::now();
            if let Err(e) = crate::out::replay_page(self, b, page_no as u32, c.doc_keys.as_ref()) {
                fail("replay", e);
            }
            t_replay += t.elapsed().as_secs_f64() * 1e3;
            let t = Instant::now();
            if let Some(ck) = carried.iter_mut().find(|p| p.pages == page_no) {
                ck.out = self.host.out.as_ref().map(|o| {
                    Arc::new(crate::ckpt::OutSnap {
                        doc: o.doc.clone(),
                        pdf_name: pdf_name.clone(),
                        pdf_open,
                    })
                });
            }
            t_snap += t.elapsed().as_secs_f64() * 1e3;
        }
        if on() {
            eprintln!(
                "[conv]   jump: state {:.2} ms, {} pages {} {t_replay:.2} ms, their documents kept {t_snap:.2} ms",
                t_state.as_secs_f64() * 1e3,
                old_built.len(),
                match (adopted, patch) {
                    (true, false) => "taken over",
                    (true, true) => "taken over (pages before alike)",
                    _ => "built again",
                }
            );
        }
        if let Some(r) = self.host.resident.as_mut() {
            // (the new run's checkpoint at the convergence point is that
            // point too: the old run's counts there are the later records'
            // baseline, `crate::dormant`)
            if let Some(last) = r.pages.last_mut() {
                last.dorm = op_dorm;
            }
            carried.retain(|p| !spoilt.contains(&p.id));
            r.pages.extend(carried);
        }
        if !spoilt.is_empty() {
            self.retain_checkpoints(&|id| !spoilt.contains(&id));
        }
        Ok(lp)
    }

    /// Whether this run, from before a changed file was first read, is at
    /// the old page checkpoint `i`, before the edit, what the old run was
    /// there: its state, its pages, its terminal and every output file it
    /// wrote. Then this run's work so far is the old run's, which is kept in
    /// its place. (Values the old run does not read later are no excuse here.)
    fn same_so_far(&mut self, c: &Old, i: usize) -> Result<(), String> {
        let op = &c.pages[i];
        let (mut dormant, mut regs, mut raise, mut glue) = (None, None, None, None);
        self.conv_check(c, i, &mut dormant, &mut regs, &mut raise, &mut glue)?;
        if dormant.is_some() || regs.is_some() || raise.is_some() || glue.is_some() {
            return Err("values the old run does not read differ".into());
        }
        let r = self.host.resident.as_ref().ok_or("not resident")?;
        let new = &r.pages.last().ok_or("no page checkpoint")?.rec;
        let out = self.host.out.as_ref().ok_or("no output")?;
        let old = op.out.as_ref().ok_or("no document kept")?;
        if !crate::out::same_doc(&out.doc, &old.doc)
            || out.pdf_name != old.pdf_name
            || out.pdf.is_some() != old.pdf_open
        {
            return Err("the pages differ".into());
        }
        let term = self.term_out.captured_bytes();
        if term.len() != op.rec.terminal_len
            || !c.old_terminal.starts_with(term)
            || new.notes_len != op.rec.notes_len
            || new.missfont != op.rec.missfont
        {
            return Err("the terminal differs".into());
        }
        if r.opens.len() != op.opens || !c.old_opens.starts_with(&r.opens) {
            return Err("other output files".into());
        }
        let mut open = HashSet::new();
        for (a, b) in op.rec.files.iter().zip(&new.files) {
            let (Stream::Out { path, len, .. }, Stream::Out { len: n, .. }) =
                (&a.stream, &b.stream)
            else {
                continue;
            };
            let now = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
            let old = (c.old_bytes(path, op.opens)).ok_or("its bytes are not kept")?;
            let len_of = |v: &[u8]| v.get(..*len as usize).map(<[u8]>::to_vec);
            if len != n || len_of(&now).is_none() || len_of(&now) != len_of(old) {
                return Err(format!("{path} differs"));
            }
            open.insert(path.as_str());
        }
        let opened = &c.old_opens[c.from_opens.min(op.opens)..op.opens];
        // (the PDF is made from the pages, at the run's end)
        open.insert(old.pdf_name.as_str());
        if let Some(p) = opened.iter().find(|p| !open.contains(p.as_str())) {
            return Err(format!("{p} was written and closed on the way"));
        }
        Ok(())
    }

    fn conv_check(
        &mut self,
        c: &Old,
        i: usize,
        dormant: &mut Option<crate::dormant::Jump>,
        reg_jump: &mut Option<(Vec<(usize, u64)>, usize)>,
        raise: &mut Option<Raise>,
        glue_jump: &mut Option<PtrJump>,
    ) -> Result<usize, String> {
        let op = &c.pages[i];
        let new = &self
            .host
            .resident
            .as_ref()
            .and_then(|r| r.pages.last())
            .ok_or("no page checkpoint")?
            .rec;
        // READ-TRACK (`crate::dormant`): a dormant line may differ in its
        // unread rest (the edited file's reader keeps no copy of the line:
        // its record must be equal, as for any convergence)
        let level = if flashtex_engine::dormant::enabled() {
            crate::dormant::Level::of(self)
        } else {
            None
        };
        // 1. the file globals
        if op.rec.files.len() != new.files.len() {
            return Err("file globals differ".into());
        }
        for (a, b) in op.rec.files.iter().zip(&new.files) {
            if !a.alike_but_stream(b) {
                let mut x = format!("{a:?} vs {b:?}");
                x.truncate(400);
                return Err(format!("a file global differs: {x}"));
            }
            match (&a.stream, &b.stream) {
                (Stream::In { path, offset: x }, Stream::In { path: p, offset: y }) => {
                    if path != p {
                        return Err(format!("reading {p}, the old run {path}"));
                    }
                    match c.edits.iter().find(|e| e.path == *path) {
                        Some(e) if c.compare_at == Some(i) => {
                            if x != y || *x > e.prefix {
                                return Err(format!("{p}: at {y}, the old run at {x}"));
                            }
                        }
                        Some(e) => {
                            if *x < e.old_end || *x as i64 + e.delta != *y as i64 {
                                return Err(format!(
                                    "{p}: at {y}, the old run at {x} (edit {e:?})"
                                ));
                            }
                        }
                        None if c.changed.contains(path) => {
                            return Err(format!("reading the changed {p}"));
                        }
                        None => {
                            if x != y {
                                return Err(format!("{p}: at {y}, the old run at {x}"));
                            }
                        }
                    }
                }
                (Stream::Out { path, .. }, Stream::Out { path: p, .. }) => {
                    if path != p {
                        return Err(format!("writing {p}, the old run {path}"));
                    }
                }
                (Stream::Mem(_), Stream::Mem(_)) => {}
                (Stream::None, Stream::None) | (Stream::Terminal, Stream::Terminal) => {}
                _ => return Err("a file global's stream differs".into()),
            }
        }
        if op.rec.effects != new.effects {
            return Err("an external effect since the restart".into());
        }
        if op.rec.run != new.run {
            return Err("the run state differs".into());
        }
        let read = |e: &[(i32, (Option<String>, u32))]| -> Vec<(i32, (Option<String>, bool))> {
            e.iter()
                .map(|(h, s)| {
                    (
                        *h,
                        crate::native::layout::LayoutEngine::shaping_state_read(s),
                    )
                })
                .collect()
        };
        if read(&op.rec.engines) != read(&new.engines) {
            let (a, b) = (read(&op.rec.engines), read(&new.engines));
            let d: Vec<_> = a.iter().zip(&b).filter(|(x, y)| x != y).take(3).collect();
            return Err(format!(
                "a layout engine's shaping state differs ({} vs {}: {d:?})",
                a.len(),
                b.len()
            ));
        }
        // 2. the reads
        // (up to the jump's target, `Old::target`)
        // (before the edit, `same_so_far`: only to there)
        let to = if c.compare_at == Some(i) {
            i
        } else {
            c.target(i)
        };
        let last = c.pages[to].reads;
        if c.lookup.is_some_and(|l| l >= op.reads.1 && l < last.1) {
            return Err("the old run makes a lookup later whose answer changed".into());
        }
        // (only reads before the jump's target: the jump goes on from
        // there, and later reads run live again)
        let norm = |p: &str| p.strip_prefix("./").unwrap_or(p).to_string();
        if let Some(j) = &c.journal {
            let written: HashSet<String> = j.outputs.iter().map(|p| norm(p)).collect();
            let later = &j.files[op.reads.0.min(j.files.len())
                ..last.0.min(j.files.len()).max(op.reads.0.min(j.files.len()))];
            // A file the runs write that the old run reads later (a
            // `\tableofcontents` at the document's end reads the `.toc`
            // the last run's `\end{document}` wrote) is no barrier where
            // neither run opened it for output since the restore target,
            // and it holds now the bytes the old run read: then this run
            // reads it as the old run did (the pdfTeX engine's #1729 bound,
            // with its `written_same`).
            let mut opened: Option<HashSet<String>> = None;
            let mut now = HashMap::new();
            for (n, f) in later.iter().enumerate() {
                // (what the old run wrote after the point tested, this run
                // would write too: the two go on alike from there)
                let since = op.opens..f.opens.clamp(op.opens, c.old_opens.len());
                let key = out_key_of(&f.path);
                if c.old_opens[since].iter().any(|p| out_key_of(p) == key) {
                    continue;
                }
                if c.changed.contains(&f.path) {
                    return Err(format!("the old run reads the changed {} later", f.path));
                }
                let p = norm(&f.path);
                if written.contains(&p) {
                    let opened = opened.get_or_insert_with(|| {
                        let lo = c.from_reads.2.min(j.outputs.len());
                        let mut o: HashSet<String> = j.outputs
                            [lo..last.2.min(j.outputs.len()).max(lo)]
                            .iter()
                            .map(|p| norm(p))
                            .collect();
                        if let Some(n) = flashtex_engine::system::record_reads_into(None) {
                            let lo = c.from_reads.2.min(n.outputs.len());
                            o.extend(n.outputs[lo..].iter().map(|p| norm(p)));
                            flashtex_engine::system::record_reads_into(Some(n));
                        }
                        for r in [&op.rec, new] {
                            for s in &r.files {
                                if let Stream::Out { path, .. } = &s.stream {
                                    o.insert(norm(path));
                                }
                            }
                        }
                        o
                    });
                    // (one written since and closed again, beamer's `.vrb`:
                    // it holds what the old run found there)
                    let open = [&op.rec, new].iter().any(|r| {
                        r.files.iter().any(|s| match &s.stream {
                            Stream::Out { path, .. } | Stream::In { path, .. } => {
                                out_key_of(path) == key
                            }
                            _ => false,
                        })
                    });
                    let same = !opened.contains(&p)
                        && flashtex_engine::hashcache::hash_file(&f.path).ok() == Some(f.hash)
                        || !open
                            && flashtex_engine::incr::reread_same_closed(&later[..n], f, &mut now);
                    if !same {
                        return Err(format!(
                            "the old run reads {} later, which the runs write",
                            f.path
                        ));
                    }
                }
            }
        } else {
            return Err("no journal of the old run".into());
        }
        // 3. outside the word space, and 4. the word space
        let (old_handles, old_dl) = self.host_vs(op.id).map(|(h, d)| (h.clone(), d.clone()))?;
        let t0 = Instant::now();
        let d = self
            .arena
            .diff_branch(c.branch.as_ref().ok_or("no branch")?, op.id)?;
        let t_diff = t0.elapsed().as_secs_f64() * 1e3;
        let words = crate::statediff::words(self, &d);
        let n_words = words.len();
        let layout = crate::statediff::scalar_layout(self);
        let g: &Globals = self;
        // (the old state's lines as a restore would put them, then as the
        // edit moved them, which it has not before the edit)
        let mut stages = op.lines.owes.to_vec();
        if c.compare_at != Some(i) {
            stages.extend_from_slice(&c.shifts);
        }
        let shifts = flashtex_engine::lineshift::Active::new(&stages);
        let left: Vec<WordDiff> = words
            .into_iter()
            .filter(|w| !dead_word(g, w) && !position_only(w))
            .filter(|w| !crate::lineshift::shifted_word(g, w, &layout, &shifts))
            .collect();
        // (the unread rest of a dormant line, set aside)
        let (aside, left): (Vec<WordDiff>, Vec<WordDiff>) = match level {
            Some(l) => left.into_iter().partition(|w| l.set_aside(g, &layout, w)),
            None => (vec![], left),
        };
        // (registers 0..255 whose value the old run does not read from
        // here on, set aside: `crate::regtrack`)
        // (and e-TeX's sparse count and dimen registers likewise: the value
        // word of an element at the same place in both states, [`sa_words`])
        let regtrack = crate::regtrack::enabled();
        let sa = if regtrack && left.iter().any(|w| w.region == "mem") {
            sa_words(g, &d)
        } else {
            HashMap::new()
        };
        let reg_key = |w: &WordDiff| -> Option<u32> {
            match w.region {
                "eqtb" => crate::regtrack::key_of(w.index as i32 + 1)
                    .filter(|&k| crate::regtrack::is_word(k)),
                "mem" => sa.get(&w.index).copied(),
                _ => None,
            }
        };
        let (regs, mut left): (Vec<WordDiff>, Vec<WordDiff>) = left
            .into_iter()
            .partition(|w| regtrack && reg_key(w).is_some());
        // (skip registers 0..255 and macros whose value the old run does
        // not read from here on: compared with the old state as it would be
        // with the new run's values in them, [`ptr_fixes`])
        if !regtrack && !op.fix.is_empty() {
            return Err("pointer values held fixed, and the register log is off".into());
        }
        let (mut overlay, glue) = if regtrack {
            ptr_fixes(g, &d, &layout, c, op, &mut left)?
        } else {
            (crate::iso::Overlay::default(), vec![])
        };
        // (the walk compares a sparse register's value: the old state's as
        // the jump makes it)
        for w in regs.iter().filter(|w| w.region == "mem") {
            overlay.put(w.off, w.new);
        }
        // (`history`: [`Raise`])
        if let Some(h) = layout.iter().find(|s| s.name == "history") {
            let at = left.iter().position(|w| {
                w.scalar.is_some()
                    && h.size == 4
                    && h.off >= w.index
                    && h.off + 4 <= w.index + 8
                    && flashtex_engine::dormant::bytes_within(w.old ^ w.new, w.index, &[(h.off, 4)])
            });
            if let Some(k) = at {
                let w = left.remove(k);
                let shift = 8 * (h.off - w.index) as u32;
                let (old, new) = (
                    (w.old >> shift) as u32 as i32,
                    (w.new >> shift) as u32 as i32,
                );
                *raise = Some(Raise {
                    off: w.off,
                    shift,
                    level: new,
                    lower: new < old,
                });
            }
        }
        // (past a dormant line no state is equal, so an `eqtb` entry whose
        // type or level differs -- the structural comparison compares both
        // exactly -- ends the test before the walk)
        if !aside.is_empty() {
            if let Some(w) = left
                .iter()
                .find(|w| w.region == "eqtb" && (w.old ^ w.new) >> 32 != 0)
            {
                return Err(format!("a dormant line, and a meaning differs: {w}"));
            }
        }
        let (left, (free_o, free_n)) = drop_free_mem(g, &d, &layout, left);
        if let Some(w) = left.iter().find(|w| w.region != "mem" && !iso_covers(g, w)) {
            let n = left
                .iter()
                .filter(|w| w.region != "mem" && !iso_covers(g, w))
                .count();
            let some: Vec<String> = left
                .iter()
                .filter(|w| w.region != "mem" && !iso_covers(g, w))
                .take(6)
                .map(|w| w.to_string())
                .collect();
            let _ = w;
            return Err(format!(
                "{n} words differ outside what the structural comparison reads: {}",
                some.join(", ")
            ));
        }
        let bad_mem: Vec<usize> = left
            .iter()
            .filter(|w| w.region == "mem")
            .map(|w| w.index)
            .collect();
        if on() {
            eprintln!(
                "[conv]   left for the walk: {} words ({} set aside): {}",
                left.len(),
                aside.len(),
                crate::statediff::summary(&left)
            );
            for w in left.iter().take(12) {
                eprintln!("[conv]     {w}");
            }
        }
        let written = d.written();
        let mut written_bits = vec![0u64; g.arena.chunks().div_ceil(64) + 1];
        for &ch in &written {
            written_bits[ch as usize >> 6] |= 1 << (ch & 63);
        }
        let glyphs = |a: i32, b: i32| -> bool {
            match (old_handles.glyph_info(a), g.host.handles.glyph_info(b)) {
                (None, None) => a == 0 && b == 0,
                (Some(x), Some(y)) => Arc::ptr_eq(x, y) || **x == **y,
                _ => false,
            }
        };
        let side = |a: i32, b: i32| -> bool {
            let (x, y) = (old_dl.at(a), g.host.dl.at(b));
            x == y || g.host.dl.place(x) == g.host.dl.place(y)
        };
        let host = HostSide {
            glyphs: Some(&glyphs),
            side_eq: g.host.dl.on().then_some(&side as &dyn Fn(i32, i32) -> bool),
            eqtb_scan: Some(EqtbScan {
                written: &written,
                written_bits: &written_bits,
                pointers: &c.eqtb_pointers,
                bodies: Some(&c.eqtb_bodies),
            }),
            dormant: level.map_or(-1, |l| l.j),
            overlay: (!overlay.words.is_empty()).then_some(&overlay),
            lines: Some(crate::iso::MovedLines {
                shifts: &shifts,
                new: g,
            }),
        };
        // (newer work does not wait for the walk: the run stops at its next
        // poll)
        let r = self.host.resident.as_deref();
        let mut stopping = || r.is_some_and(|r| r.stopping());
        let t1 = Instant::now();
        // An equal state needs no walk (READ-TRACK-2). With no word left,
        // every word the walk reads is the same in both states, so it pairs
        // each node with itself, and all it could still find differs outside
        // the word space: a native word's glyphs (its handle's array) or a
        // node's source position (the side table's entry). Where both tables
        // agree entry for entry, it finds nothing; else it walks.
        let equal = left.is_empty()
            && match same_outside(g, &old_handles, &old_dl) {
                Ok(()) => true,
                Err(e) => {
                    if on() {
                        eprintln!("[conv]   no word left, but {e}: the walk");
                    }
                    false
                }
            };
        let r = if equal {
            Ok(0)
        } else {
            Iso::check(
                g,
                &d,
                &layout,
                free_o.as_deref(),
                free_n.as_deref(),
                &bad_mem,
                None,
                g.hyph_list.len(),
                host,
                &mut stopping,
            )
            .map_err(|e| format!("structures differ: {e}"))
        };
        if on() {
            eprintln!(
                "[conv]   diff {t_diff:.2} ms ({} chunks, {n_words} words), words {:.2} ms, {} {:.2} ms",
                d.differing.len(),
                (t1 - t0).as_secs_f64() * 1e3 - t_diff,
                if equal { "equal, no walk" } else { "walk" },
                t1.elapsed().as_secs_f64() * 1e3
            );
        }
        // READ-TRACK: equal but for a dormant line: the old run's pages are
        // the new run's up to its last page checkpoint before it reads the
        // line, prints one or opens a level (`dormant::target`)
        let r = match (r, level) {
            (Ok(n), Some(l)) if !aside.is_empty() => {
                let words = flashtex_engine::dormant::jump_words(
                    aside.iter().map(|w| (w.off, w.new)),
                    &self.arena,
                    std::mem::size_of_val(&self.buffer[0]),
                    l.loc,
                    self.first,
                );
                match crate::dormant::target(&c.pages, i, l.j, crate::dormant::grow(&aside)) {
                    _ if words.is_none() => Err("a dormant line: no buffer region".into()),
                    None => Err(format!(
                        "a dormant line ({} words): the old run uses it before its next page",
                        aside.len()
                    )),
                    // (the jump goes on live from the earlier of the two:
                    // worth it only where it keeps at least as many pages as
                    // it typesets again, `flashtex_engine::dormant::worth`)
                    Some(to)
                        if !flashtex_engine::dormant::worth(
                            c.pages[i].pages,
                            c.pages[c.target(i).min(to)].pages,
                            c.doc_pages.len(),
                        ) =>
                    {
                        Err(format!(
                            "a dormant line ({} words): the jump would typeset more pages \
                             than it keeps",
                            aside.len()
                        ))
                    }
                    Some(to) => {
                        *dormant = Some(crate::dormant::Jump {
                            words: words.unwrap_or_default(),
                            to,
                        });
                        Ok(n)
                    }
                }
            }
            (r, _) => r,
        };
        // the registers: the old run's pages are the new run's up to its
        // last page checkpoint before it reads one (`crate::regtrack`)
        // (followed only where nothing else differs: the log is long)
        let r = match r {
            Ok(n) if !regs.is_empty() => {
                let to = reach(
                    c,
                    i,
                    regs.iter().map(|w| {
                        let reg = reg_key(w).expect("a register");
                        // (the register's value: `int` of its word)
                        let v = crate::generated::types::memory_word::from_bits(w.new).int();
                        (reg, Some(v))
                    }),
                )?;
                let t = c
                    .target(i)
                    .min(to)
                    .min(dormant.as_ref().map_or(usize::MAX, |d| d.to));
                if t == i
                    || !flashtex_engine::dormant::worth(
                        c.pages[i].pages,
                        c.pages[t].pages,
                        c.doc_pages.len(),
                    )
                {
                    return Err(format!(
                        "{} registers differ, which the old run reads before page {}",
                        regs.len(),
                        c.pages[to].pages + 1
                    ));
                }
                *reg_jump = Some((regs.iter().map(|w| (w.off, w.new)).collect(), to));
                Ok(n)
            }
            r => r,
        };
        // the pointer values likewise (`crate::regtrack::Fix`)
        match r {
            Ok(n) if !glue.is_empty() => {
                let (to, per) = trace_fixes(c, i, &glue)?;
                let t = c
                    .target(i)
                    .min(to)
                    .min(dormant.as_ref().map_or(usize::MAX, |d| d.to))
                    .min(reg_jump.as_ref().map_or(usize::MAX, |r| r.1));
                if t == i
                    || !flashtex_engine::dormant::worth(
                        c.pages[i].pages,
                        c.pages[t].pages,
                        c.doc_pages.len(),
                    )
                {
                    return Err(format!(
                        "{} pointer values differ, which the old run reads before page {}",
                        glue.len(),
                        c.pages[to].pages + 1
                    ));
                }
                *glue_jump = Some(PtrJump {
                    keys: glue.iter().map(|x| x.key).collect(),
                    per,
                    to,
                });
                Ok(n)
            }
            r => r,
        }
    }
}

/// The claim's test passed but for pointer values -- skip registers,
/// macros -- the old run does not read (`crate::regtrack::Fix`): their
/// locations, the fixes of each old page checkpoint after the claim's (the
/// new run's values where each checkpoint holds them, up to where the old
/// run drops them), and where the jump goes on from (an index into
/// `Old::pages`). The old run's page checkpoints the jump takes over keep
/// the old run's values in their word space, with these as their fixes
/// (`PageCk::fix`); a restore of one puts them in.
#[derive(Clone, Debug)]
pub struct PtrJump {
    pub keys: Vec<u32>,
    pub per: Vec<Vec<crate::regtrack::Fix>>,
    pub to: usize,
}

/// A pointer value that differs (`ptr_fixes`): its location, where it is
/// at the comparison point, the new value for `regtrack::trace` and the
/// fixes.
#[derive(Clone, Debug)]
pub struct PtrItem {
    pub key: u32,
    pub start: crate::regtrack::Loc,
    pub v_new: Option<i32>,
    pub val: crate::regtrack::Val,
}

/// XeTeX's `null` (`min_halfword`): a glue specification's or a token
/// list's reference count when one pointer holds it.
const NULL: i32 = crate::regtrack::NULL;

/// The longest token list [`ptr_fixes`] puts in another state.
const MAX_TOKS: usize = 1 << 16;

/// The pointer values that differ between the old state at `op` and the
/// live one, or that `op` holds fixed (`PageCk::fix`): skip registers
/// 0..255 in `eqtb`, and macro meanings in `eqtb` or saved on the save stack
/// (`iso::saved_words`), where each state's value is one the location alone
/// holds (a static glue specification, or a specification or token list
/// whose reference count is `null`: `regtrack::Val`) and the type and level
/// are the same. Returns the old state's words as they would be with each
/// location holding the new run's value instead (an
/// [`crate::iso::Overlay`] for the structural comparison: the old value's
/// reference dropped -- a static specification's count lowered, an own
/// specification's or token list's words dead, `iso::DEAD_NODE_WORD` -- and
/// the new value's taken -- a static specification's count raised, or its
/// words put in cells above `lo_mem_max`, which no state reads), with `left`
/// amended to the words that then differ; and each value for
/// `regtrack::trace`. A value that differs otherwise is left in `left` (the
/// comparison reads it as it is); one `op` holds fixed must be followed:
/// `Err` where it cannot.
#[allow(clippy::type_complexity)]
fn ptr_fixes(
    g: &Globals,
    d: &ChunkDiff,
    layout: &[ScalarSlot],
    c: &Old,
    op: &OldPage,
    left: &mut Vec<WordDiff>,
) -> Result<(crate::iso::Overlay, Vec<PtrItem>), String> {
    use crate::generated::consts::{call, long_outer_call};
    use crate::regtrack::{
        hh, is_cs, is_glue, key_of, lh_of, name_of, rh_of, static_glue, with_rh, At, GlueVal, Loc,
        Val,
    };
    let mut ov = crate::iso::Overlay::default();
    let mut out = vec![];
    let off_of = |n: &str| g.arena.regions.iter().find(|r| r.name == n).map(|r| r.off);
    let (Some(mem_off), Some(eqtb_off), Some(save_off)) =
        (off_of("mem"), off_of("eqtb"), off_of("save_stack"))
    else {
        return Ok((ov, out));
    };
    // the save stack's saved meanings (read only where one differs)
    let saved = crate::iso::saved_words(g, layout)?;
    let saved_at = |s: i32| -> Result<Option<i32>, String> {
        Ok(saved.iter().find(|x| x.0 == s).map(|x| x.1))
    };
    // (key, where)
    let mut locs: Vec<(u32, At)> = vec![];
    for w in left.iter() {
        match w.region {
            "eqtb" => {
                let p = w.index as i32 + 1;
                if let Some(k) = key_of(p).filter(|&k| is_glue(k) || is_cs(k)) {
                    locs.push((k, At::Eqtb(p)));
                }
            }
            "save_stack" => {
                let s = w.index as i32;
                if let Some(p) = saved_at(s)? {
                    if let Some(k) = key_of(p).filter(|&k| is_cs(k)) {
                        locs.push((k, At::Save(s)));
                    }
                }
            }
            _ => {}
        }
    }
    for f in op.fix.iter() {
        if !locs.iter().any(|l| l.1 == f.at) {
            locs.push((f.key, f.at));
        }
    }
    let old_word = |off: usize| d.old_word(&g.arena, off);
    let live_word =
        |off: usize| u64::from_le_bytes(g.arena.read(off, 8).try_into().expect("8 bytes"));
    let old_scalar = |name: &str| -> Option<i32> {
        let s = layout.iter().find(|s| s.name == name)?;
        let w = old_word(s.off & !7);
        Some(((w >> ((s.off & 7) * 8)) & 0xFFFF_FFFF) as u32 as i32)
    };
    let mem = |p: i32| mem_off + p as usize * 8;
    let in_mem =
        |p: i32| p > crate::generated::consts::lo_mem_stat_max && (p as usize) < g.mem.len();
    // a pointer's value in a state, `None` where another pointer shares it
    let glue_value = |word: &dyn Fn(usize) -> u64, p: i32| -> Option<GlueVal> {
        if static_glue(p) {
            return Some(GlueVal::Static(p));
        }
        if !in_mem(p) {
            return None;
        }
        let w = [0, 1, 2, 3].map(|k| word(mem(p) + k * 8));
        (rh_of(w[0]) == NULL).then_some(GlueVal::Spec(w))
    };
    // a token list's tokens and cells, and whether one pointer holds it
    let toks = |word: &dyn Fn(usize) -> u64, p: i32| -> Option<(Vec<i32>, Vec<i32>, bool)> {
        if !in_mem(p) {
            return None;
        }
        let sole = lh_of(word(mem(p))) == NULL;
        let (mut ts, mut cells) = (vec![], vec![p]);
        let mut q = rh_of(word(mem(p)));
        while q != NULL {
            if !in_mem(q) || ts.len() >= MAX_TOKS {
                return None;
            }
            let w = word(mem(q));
            ts.push(lh_of(w));
            cells.push(q);
            q = rh_of(w);
        }
        Some((ts, cells, sole))
    };
    // (orders and the three dimensions: what a specification means)
    let same_glue = |a: &GlueVal, b: &GlueVal| match (a, b) {
        (GlueVal::Static(x), GlueVal::Static(y)) => x == y,
        (GlueVal::Spec(x), GlueVal::Spec(y)) => {
            x[0] >> 32 == y[0] >> 32 && (1..4).all(|k| x[k] as u32 == y[k] as u32)
        }
        _ => false,
    };
    // (and a macro whose list is at the same place in both states, its
    // tokens not: one defined or restored since the restore target in either
    // run, from the logs, or saved on the save stack)
    let macro_word = |w: u64| (call..=long_outer_call).contains(&((w >> 48) as u16 as i32));
    let differs_in_place = |off: usize| {
        let (xo, xn) = (old_word(off), live_word(off));
        xo == xn
            && macro_word(xo)
            && match (toks(&old_word, rh_of(xo)), toks(&live_word, rh_of(xn))) {
                (Some(a), Some(b)) => a.0 != b.0,
                _ => false,
            }
    };
    let mut cands: HashSet<u32> = HashSet::new();
    let (a, b) = (c.regs_from, op.regs);
    let logs = [
        c.regs.ev.get(a..b.min(c.regs.ev.len())),
        g.host.regs.ev.get(a..),
    ];
    for e in logs.into_iter().flatten().flatten() {
        if e.kind & (crate::regtrack::DEFINE | crate::regtrack::RESTORE) != 0 && is_cs(e.key) {
            cands.insert(e.key);
        }
    }
    for k in cands {
        let at = At::Eqtb(k as i32);
        if !locs.iter().any(|l| l.1 == at) && differs_in_place(eqtb_off + (k as usize - 1) * 8) {
            locs.push((k, at));
        }
    }
    for &(s, p) in &saved {
        let at = At::Save(s);
        if let Some(k) = key_of(p).filter(|&k| is_cs(k)) {
            if !locs.iter().any(|l| l.1 == at) && differs_in_place(save_off + s as usize * 8) {
                locs.push((k, at));
            }
        }
    }
    let (Some(lo), Some(hi)) = (old_scalar("lo_mem_max"), old_scalar("hi_mem_min")) else {
        return Err("pointer values: no memory bounds".into());
    };
    let mut gap = lo + 1;
    struct Macro {
        key: u32,
        at: At,
        start: Loc,
        wo: usize,
        xo: u64,
        po: i32,
        pn: i32,
        tn: Vec<i32>,
        forced: bool,
    }
    let mut macros: Vec<Macro> = vec![];
    for (key, at) in locs {
        let forced = op.fix.iter().any(|f| f.at == at);
        let skip = |why: &str| -> Result<(), String> {
            if forced {
                Err(format!("{} (held fixed): {why}", name_of(key)))
            } else {
                Ok(())
            }
        };
        let (wo, start) = match at {
            At::Eqtb(p) => (eqtb_off + (p as usize - 1) * 8, Loc::Eqtb),
            At::Save(s) => {
                // (the same entry above it in both states: the position's
                // restore, `iso::saved_words` read it in the live one)
                let e = save_off + (s as usize + 1) * 8;
                if old_word(e) != live_word(e) || saved_at(s)? != Some(key as i32) {
                    skip("its save entry differs")?;
                    continue;
                }
                (save_off + s as usize * 8, Loc::Slot(s as u32))
            }
        };
        let (xo, xn) = (ov.get(wo).unwrap_or_else(|| old_word(wo)), live_word(wo));
        if xo >> 32 != xn >> 32 {
            skip("its type or level differs")?;
            continue;
        }
        let (po, pn) = (rh_of(xo), rh_of(xn));
        if is_glue(key) {
            let (Some(vo), Some(vn)) = (glue_value(&old_word, po), glue_value(&live_word, pn))
            else {
                skip("a shared specification")?;
                continue;
            };
            if !forced && same_glue(&vo, &vn) {
                continue;
            }
            let adj = |ov: &mut crate::iso::Overlay, s: i32, by: i32| {
                let off = mem(s);
                let w = ov.get(off).unwrap_or_else(|| old_word(off));
                ov.put(off, with_rh(w, rh_of(w).wrapping_add(by)));
            };
            // the new value's reference
            let to = match (&vo, &vn) {
                (_, GlueVal::Static(s)) => {
                    adj(&mut ov, *s, 1);
                    *s
                }
                (GlueVal::Spec(_), GlueVal::Spec(w)) => {
                    for (k, &b) in w.iter().enumerate() {
                        ov.put(mem(po) + k * 8, b);
                    }
                    po
                }
                (GlueVal::Static(_), GlueVal::Spec(w)) => {
                    if gap + 4 >= hi {
                        skip("no room above lo_mem_max")?;
                        continue;
                    }
                    let a = gap;
                    gap += 4;
                    for (k, &b) in w.iter().enumerate() {
                        ov.put(mem(a) + k * 8, b);
                    }
                    a
                }
            };
            // the old value's
            match (&vo, &vn) {
                (GlueVal::Static(s), _) => adj(&mut ov, *s, -1),
                (GlueVal::Spec(_), GlueVal::Static(_)) => {
                    for k in 0..4 {
                        ov.put(mem(po) + k * 8, crate::iso::DEAD_NODE_WORD);
                    }
                }
                (GlueVal::Spec(_), GlueVal::Spec(_)) => {}
            }
            ov.put(wo, with_rh(xo, to));
            if on() {
                eprintln!(
                    "[conv]   {}: {vo:?} -> {vn:?}{}",
                    name_of(key),
                    if forced { " (held fixed)" } else { "" }
                );
            }
            let v_new = match vn {
                GlueVal::Static(s) => Some(s),
                GlueVal::Spec(_) => None,
            };
            out.push(PtrItem {
                key,
                start,
                v_new,
                val: Val::Glue(vn),
            });
        } else {
            // a macro's meaning (`call` .. `long_outer_call`): decided
            // below, with the others that share its lists
            let t = (xo >> 48) as u16 as i32;
            if !(call..=long_outer_call).contains(&t) {
                skip("not a macro")?;
                continue;
            }
            let (Some((to_, _, _)), Some((tn, _, _))) = (toks(&old_word, po), toks(&live_word, pn))
            else {
                skip("not a token list")?;
                continue;
            };
            if !forced && to_ == tn {
                continue;
            }
            if on() {
                eprintln!(
                    "[conv]   {} at {at:?}: {} tokens -> {}{}",
                    name_of(key),
                    to_.len(),
                    tn.len(),
                    if forced { " (held fixed)" } else { "" }
                );
            }
            macros.push(Macro {
                key,
                at,
                start,
                wo,
                xo,
                po,
                pn,
                tn,
                forced,
            });
        }
    }
    // The macros' new values: a list only they hold (each reference to it
    // in the live state is one of theirs) is put above `lo_mem_max`, with
    // its reference count; a list others hold too must be in the old state
    // at the same place (their references to it there), and gains theirs.
    let count = |ov: &mut crate::iso::Overlay, q: i32, by: i32| {
        let w = ov.get(mem(q)).unwrap_or_else(|| old_word(mem(q)));
        ov.put(mem(q), hh(lh_of(w).wrapping_add(by), rh_of(w)));
    };
    let mut news: Vec<i32> = macros.iter().map(|m| m.pn).collect();
    news.sort_unstable();
    news.dedup();
    let mut to_of: HashMap<i32, (i32, Option<i32>)> = HashMap::new();
    for pn in news {
        let k = macros.iter().filter(|m| m.pn == pn).count() as i32;
        let refs = lh_of(live_word(mem(pn))).wrapping_sub(NULL) + 1;
        let tn = &macros.iter().find(|m| m.pn == pn).expect("one").tn;
        if on() {
            eprintln!("[conv]   new list {pn}: {k} of its {refs} references differ");
        }
        if k == refs {
            let len = tn.len() as i32 + 1;
            if gap + len >= hi {
                continue;
            }
            let a = gap;
            gap += len;
            for j in 0..len {
                let next = if j + 1 < len { a + j + 1 } else { NULL };
                let info = if j == 0 {
                    lh_of(live_word(mem(pn)))
                } else {
                    tn[j as usize - 1]
                };
                ov.put(mem(a + j), hh(info, next));
            }
            to_of.insert(pn, (a, None));
        } else {
            // (the old state's list the comparison pairs with it: at the
            // same place, or where another location that differs only in
            // the list's place points)
            let same = |q: i32| {
                q != NULL
                    && !macros.iter().any(|m| m.po == q)
                    && toks(&old_word, q).is_some_and(|(t, _, _)| t == *tn)
            };
            let q = if same(pn) {
                Some(pn)
            } else {
                left.iter()
                    .filter(|w| {
                        matches!(w.region, "eqtb" | "save_stack")
                            && rh_of(w.new) == pn
                            && w.old >> 32 == w.new >> 32
                    })
                    .map(|w| rh_of(w.old))
                    .find(|&q| same(q))
            };
            if let Some(q) = q {
                count(&mut ov, q, k);
                to_of.insert(pn, (q, Some(pn)));
            }
        }
    }
    let mut olds: HashMap<i32, i32> = HashMap::new();
    for m in macros {
        let Some(&(a, v_new)) = to_of.get(&m.pn) else {
            if m.forced {
                return Err(format!(
                    "{} (held fixed): a token list others hold",
                    name_of(m.key)
                ));
            }
            continue;
        };
        *olds.entry(m.po).or_default() += 1;
        ov.put(m.wo, with_rh(m.xo, a));
        let _ = m.at;
        out.push(PtrItem {
            key: m.key,
            start: m.start,
            v_new,
            val: Val::Toks(m.tn),
        });
    }
    // and their old values' references dropped: a list only they held is
    // dead
    for (po, drops) in olds {
        let w = ov.get(mem(po)).unwrap_or_else(|| old_word(mem(po)));
        let refs = lh_of(w).wrapping_sub(NULL) + 1;
        if drops >= refs {
            if let Some((_, cells, _)) = toks(&old_word, po) {
                for q in cells {
                    ov.put(mem(q), crate::iso::DEAD_NODE_WORD);
                }
            }
        } else {
            count(&mut ov, po, -drops);
        }
    }
    // `left`: the words that differ with the overlay's in the old state
    for (&off, &v) in &ov.words {
        let live = live_word(off);
        match left.iter().position(|w| w.off == off) {
            Some(k) if v == live => {
                left.remove(k);
            }
            Some(k) => left[k].old = v,
            None if v != live => {
                let (r, rel) = g.arena.region_at(off);
                left.push(WordDiff {
                    off,
                    old: v,
                    new: live,
                    region: r.name,
                    index: rel / r.elem.max(1),
                    scalar: None,
                });
            }
            None => {}
        }
    }
    Ok((ov, out))
}

/// e-TeX's sparse count and dimen registers (`sa_root[int_val]`,
/// `sa_root[dimen_val]`): the live state's elements, by their value word
/// (`sa_int`, the element's third), each with its key
/// (`regtrack::sa_key`), where the old state has the element's first two
/// words (its index, level and link; its reference count and number) as
/// the live one has them.
fn sa_words(g: &Globals, d: &ChunkDiff) -> HashMap<usize, u32> {
    use crate::generated::consts::{dimen_val, index_node_size, int_val};
    let mut out = HashMap::new();
    let Some(mem_off) = g
        .arena
        .regions
        .iter()
        .find(|r| r.name == "mem")
        .map(|r| r.off)
    else {
        return out;
    };
    let ok = |p: i32| p > crate::generated::consts::lo_mem_stat_max && (p as usize) < g.mem.len();
    let mut todo: Vec<(i32, u8)> = [int_val, dimen_val]
        .iter()
        .map(|&t| (g.sa_root[t as usize], 1u8))
        .collect();
    while let Some((q, level)) = todo.pop() {
        if q == NULL || !ok(q) {
            continue;
        }
        if level > 4 {
            let same = (0..2).all(|k| {
                d.old_word(&g.arena, mem_off + (q as usize + k) * 8)
                    == g.mem[q as usize + k].to_bits()
            });
            if same && ok(q + 2) {
                out.insert(q as usize + 2, crate::regtrack::sa_key(q));
            }
            continue;
        }
        for j in 1..index_node_size {
            let w = g.mem[(q + j) as usize].to_bits();
            todo.push((crate::regtrack::lh_of(w), level + 1));
            todo.push((crate::regtrack::rh_of(w), level + 1));
        }
    }
    out
}

/// How far the old run's page checkpoints after `c.pages[i]` hold the
/// differing pointer values `items` unread (`crate::regtrack::trace`, each
/// through the old run's register log), and where each checkpoint holds
/// them: the last such checkpoint (an index into `c.pages`), and the fixes
/// of each checkpoint after `c.pages[i]` up to there. A value the old run
/// drops needs no fix after that, and does not bound the jump. `Err` where
/// the old run's log is not whole.
fn trace_fixes(
    c: &Old,
    i: usize,
    items: &[PtrItem],
) -> Result<(usize, Vec<Vec<crate::regtrack::Fix>>), String> {
    use crate::regtrack::{name_of, trace, At, Fix, Loc, Stop};
    let t = c.target(i);
    let (a, b) = (c.pages[i].regs, c.pages[t].regs);
    if !c.regs.whole(a, b) {
        return Err(format!(
            "{} pointer values differ, and the old run's register log is not whole",
            items.len()
        ));
    }
    let bounds: Vec<usize> = c.pages[i + 1..=t].iter().map(|p| p.regs - a).collect();
    let ev = &c.regs.ev[a..b];
    let mut to = t;
    let mut per: Vec<Vec<Fix>> = vec![vec![]; t - i];
    for it in items {
        let (locs, stop) = trace(ev, &bounds, it.key, it.v_new, it.start);
        if on() {
            eprintln!(
                "[conv]   {}: unread to page {} ({stop:?})",
                name_of(it.key),
                c.pages[i + locs.len()].pages
            );
        }
        if stop != Stop::Killed {
            to = to.min(i + locs.len());
        }
        for (k, l) in locs.iter().enumerate() {
            let at = match *l {
                Loc::Eqtb => At::Eqtb(it.key as i32),
                Loc::Slot(s) => At::Save(s as i32),
                Loc::Gone | Loc::NewSlot(_) | Loc::OldSlot(_) => {
                    unreachable!("trace stops where a checkpoint holds no value of its own")
                }
            };
            per[k].push(Fix {
                key: it.key,
                at,
                val: it.val.clone(),
            });
        }
    }
    per.truncate(to - i);
    Ok((to, per))
}

/// How far the old run's page checkpoints after `c.pages[i]` hold the
/// differing registers `regs` unread, in their registers only
/// (`crate::regtrack::follow`, each through the old run's register log):
/// the last such checkpoint, an index into `c.pages`. `Err` where the old
/// run drops a value later (from there the runs can compare equal: no jump
/// now), or its log is not whole.
fn reach(
    c: &Old,
    i: usize,
    regs: impl Iterator<Item = (u32, Option<i32>)> + Clone,
) -> Result<usize, String> {
    let n_regs = regs.clone().count();
    let t = c.target(i);
    let (a, b) = (c.pages[i].regs, c.pages[t].regs);
    if !c.regs.whole(a, b) {
        return Err(format!(
            "{n_regs} registers differ, and the old run's register log is not whole"
        ));
    }
    let bounds: Vec<usize> = c.pages[i + 1..=t].iter().map(|p| p.regs - a).collect();
    let ev = &c.regs.ev[a..b];
    let mut to = t;
    for (reg, v_new) in regs {
        let (n, stop) = crate::regtrack::follow(ev, &bounds, reg, v_new);
        let name = crate::regtrack::name_of(reg);
        if on() {
            eprintln!(
                "[conv]   register {name}: new {v_new:?}, unread to page {} ({stop:?})",
                c.pages[i + n].pages
            );
        }
        if stop == crate::regtrack::Stop::Killed {
            return Err(format!(
                "\\{name} differs, which the old run sets again after page {}",
                c.pages[i + n].pages
            ));
        }
        to = to.min(i + n);
    }
    Ok(to)
}

/// What the structural comparison reads outside the word space, for a state
/// whose words are all equal (`Globals::conv_check`): every glyph-info
/// handle the same array in both runs' tables (`Handles::same_glyphs`), and,
/// with a source map, every side-table entry the same place
/// (`DlSnap::side_diffs`, with the live run numbering its spans and files as
/// the old run had at the checkpoint; an entry that differs is compared as
/// the walk compares it, by place in each run's tables). `Err`: what may
/// differ, for the walk to decide.
fn same_outside(
    g: &Globals,
    old_handles: &crate::state::Handles,
    old_dl: &crate::dlsource::DlSnap,
) -> Result<(), String> {
    if !old_handles.same_glyphs(&g.host.handles) {
        return Err("a glyph-info handle differs".into());
    }
    let dl = &g.host.dl;
    if !dl.on() {
        return Ok(());
    }
    let diffs = old_dl
        .side_diffs(dl, 256)
        .ok_or("over 256 side-table entries differ")?;
    for p in diffs {
        let (x, y) = (old_dl.at(p as i32), dl.at(p as i32));
        if dl.place(x) != dl.place(y) {
            return Err(format!(
                "the side table's entry {p} differs ({x:#x} vs {y:#x})"
            ));
        }
    }
    Ok(())
}

/// Arrays whose elements from a pointer on are dead between two commands
/// (the pdfTeX engine's `live_len`, with XeTeX's arrays).
fn live_len(g: &Globals, region: &str) -> Option<usize> {
    let n = match region {
        "str_pool" => g.pool_ptr,
        "buffer" => g.first,
        // (`str_start` is indexed from the first string after the 65536
        // characters)
        "str_start" => g.str_ptr - 65536 + 1,
        "save_stack" => g.save_ptr,
        "input_stack" => g.input_ptr,
        "nest" => g.nest_ptr,
        "param_stack" => g.param_ptr,
        "pstack" | "trick_buf" => 0,
        "active_width" | "cur_active_width" | "background" | "break_width" | "minimal_demerits"
        | "best_place" | "best_pl_line" | "disc_width" => 0,
        // (`hyf`: set by `hyphenate`, l. 22260, and by `\patterns`
        // and `\hyphenation` as they scan, before they read it)
        "hc" | "hu" | "hyf" => 0,
        // XeTeX: the text of the native word being collected
        "native_text" => g.native_len,
        // changes/lineshift.ch: the files of the open semantic levels',
        // groups' and conditionals' lines, set as each begins, and of every
        // SyncTeX tag given so far
        "ls_nest_tag" => g.nest_ptr + 1,
        "ls_grp_tag" => g.cur_level + 1,
        "ls_cond_tag" => g.ls_cond_depth + 1,
        "ls_tag_file" => g.synctex_tag_counter + 1,
        // changes/ext.ch: `apply_mapping`'s result, read by its caller
        // right after it (xetex.web's `new_native_character` and the main
        // loop's `collected:`), in the same command
        "mapped_text" => 0,
        // the XDV stream: in PDF mode it only feeds the display list, page
        // by page (`out::page_done` takes each page's bytes), and
        // `xdv_buffer` is `ship_out`'s scratch
        "dvi_buf" | "xdv_buffer" => 0,
        _ => return None,
    };
    Some(n.max(0) as usize)
}

/// Whether a differing word is dead between two commands.
fn dead_word(g: &Globals, w: &WordDiff) -> bool {
    match w.scalar {
        // READ-TRACK's watch (`crate::dormant`, `changes/checkpoint.ch`): set
        // by the host at each page checkpoint and counted by `pop_input`,
        // read only by the host
        Some("dorm_level" | "pop_watch" | "dorm_fired") => return true,
        // changes/lineshift.ch: how the hooks find a marked definition fast;
        // the list of them is the host's, a checkpoint's own
        Some("ls_taints" | "ls_taint_bits") => return true,
        Some(
            "max_buf_stack"
            | "max_in_stack"
            | "max_nest_stack"
            | "max_param_stack"
            | "max_save_stack"
            | "best_height_plus_depth"
            | "long_state",
        ) => return true,
        // xetex.web: `line_break`'s copy of `prev_p` for `total_pw`, set by
        // `update_prev_p` as "Find optimal breakpoints" begins, before any
        // `try_break`; the main loop's list registers for native words, set
        // (`main_pp:=tail`, `main_ppp:=head`) before each use, in the
        // command that collects the word
        Some("global_prev_p" | "main_pp" | "main_ppp") => return true,
        // xetex.web (as tex.web): `line_break`'s globals, set as it starts
        // (`init_l_hyf`, `init_r_hyf`, `init_cur_lang` from `prev_graf`
        // and the language, l. 19750) or as each pass starts (`threshold`,
        // `second_pass`, `final_pass`, l. 20828; `l_hyf`, `r_hyf`,
        // l. 21462) before they are read; `disc_width`, set before each
        // `try_break` after a discretionary (l. 20977); `show_context`'s
        // `trick_count` and `first_count` (l. 8092)
        Some(
            "init_l_hyf" | "init_r_hyf" | "init_cur_lang" | "threshold" | "second_pass"
            | "final_pass" | "l_hyf" | "r_hyf" | "disc_width" | "trick_count" | "first_count",
        ) => return true,
        // xetex.web: the box display's limits, read only by `show_node_list`
        // and `print_subsidiary_data` (within it), whose every entry sets
        // them first (`show_box`, `short_display_n`, `show_eqtb`'s and
        // `show_sa`'s box registers); `short_display`'s font, read only by
        // `short_display`, set by each caller before it (`hpack`'s box
        // report, `line_break`'s pass before any `try_break` prints, a
        // ligature's display); `ship_out`'s glue specification `g` (§619),
        // set (`round_glue`, `g:=glue_ptr(..)`) before each read in
        // `hlist_out`, `vlist_out` and `reverse`. A new box report, or a
        // body's glue specification at another address, left them
        // different for the rest of the document.
        Some("depth_threshold" | "breadth_max" | "font_in_short_display" | "g") => return true,
        Some(_) => return false,
        None => {}
    }
    let Some(live) = live_len(g, w.region) else {
        return false;
    };
    let (r, rel) = g.arena.region_at(w.off);
    let elem = r.elem.max(1);
    let first = rel / elem;
    if first >= live {
        return true;
    }
    if elem >= 8 {
        return false;
    }
    let per = 8 / elem;
    let mask_bits = (live - first).min(per) * elem * 8;
    let mask = if mask_bits >= 64 {
        u64::MAX
    } else {
        (1u64 << mask_bits) - 1
    };
    (w.old ^ w.new) & mask == 0
}

/// Positions in the XDV stream (PDF mode: the display list takes each page
/// from `last_bop` to `dvi_offset + dvi_ptr` as it ships; no byte count is
/// printed), and the page-local state of `ship_out` (set as each page
/// starts).
fn position_only(w: &WordDiff) -> bool {
    matches!(
        w.scalar,
        Some(
            "dvi_ptr"
                | "dvi_offset"
                | "dvi_gone"
                | "last_bop"
                | "dvi_limit"
                | "half_buf"
                | "max_h"
                | "max_v"
                | "max_push"
                | "dvi_h"
                | "dvi_v"
                | "dvi_f"
        )
    )
}

/// The structural comparison's share (`crate::iso`).
fn iso_covers(g: &Globals, w: &WordDiff) -> bool {
    match w.scalar {
        Some(n) => crate::iso::scalar_covered(n),
        None => {
            matches!(
                w.region,
                "save_stack"
                    | "nest"
                    | "input_stack"
                    | "param_stack"
                    | "cur_mark"
                    | "font_glue"
                    | "hyph_list"
                    | "disc_ptr"
                    | "sa_root"
                    | "if_stack"
            ) || (w.region == "eqtb" && {
                let p = w.index as i32 + 1;
                let high = crate::iso::EQTB_SIZE + 1..=crate::iso::EQTB_SIZE + g.hash_high;
                p < crate::iso::INT_BASE || high.contains(&p)
            })
        }
    }
}

type FreeSets = (Option<Vec<u64>>, Option<Vec<u64>>);

/// The free cells of a state (the pdfTeX engine's `free_cells`).
pub(crate) fn free_cells(
    word: &dyn Fn(usize) -> u64,
    avail: i32,
    rover: i32,
    lo_mem_max: i32,
    hi_mem_min: i32,
    mem_end: i32,
) -> Option<Vec<u64>> {
    const EMPTY_FLAG: u32 = 0x3FFF_FFFF;
    let n = crate::generated::consts::mem_max as usize + 1;
    let mut bits = vec![0u64; n.div_ceil(64)];
    let set = |p: usize, bits: &mut Vec<u64>| bits[p >> 6] |= 1 << (p & 63);
    let rh = |w: u64| (w & 0xFFFF_FFFF) as u32 as i32;
    let lh = |w: u64| (w >> 32) as u32 as i32;
    let in_range = |p: i32| p > 0 && (p as usize) < n;
    let mut p = avail;
    let mut steps = 0usize;
    while p != -0x0FFF_FFFF {
        if !in_range(p) || p < hi_mem_min || p > mem_end || steps > n {
            return None;
        }
        set(p as usize, &mut bits);
        p = rh(word(p as usize));
        steps += 1;
    }
    if rover != 0 {
        let mut p = rover;
        let mut steps = 0usize;
        loop {
            if !in_range(p) || p >= lo_mem_max || steps > n {
                return None;
            }
            let w = word(p as usize);
            if rh(w) as u32 != EMPTY_FLAG {
                return None;
            }
            let size = lh(w);
            if size <= 0 || p + size > lo_mem_max {
                return None;
            }
            set_range(&mut bits, p as usize, (p + size) as usize);
            p = rh(word(p as usize + 1));
            steps += 1;
            if p == rover {
                break;
            }
        }
    }
    set_range(
        &mut bits,
        (lo_mem_max + 1).max(0) as usize,
        hi_mem_min.clamp(0, n as i32) as usize,
    );
    set_range(&mut bits, (mem_end + 1).max(0) as usize, n);
    Some(bits)
}

fn set_range(bits: &mut [u64], lo: usize, hi: usize) {
    let mut i = lo;
    while i < hi {
        if i & 63 == 0 && i + 64 <= hi {
            bits[i >> 6] = u64::MAX;
            i += 64;
        } else {
            bits[i >> 6] |= 1 << (i & 63);
            i += 1;
        }
    }
}

/// Drop the differing `mem` words free in both states, and `avail` and
/// `rover` (the pdfTeX engine's `drop_free_mem`).
fn drop_free_mem(
    g: &Globals,
    d: &ChunkDiff,
    layout: &[ScalarSlot],
    left: Vec<WordDiff>,
) -> (Vec<WordDiff>, FreeSets) {
    if !left
        .iter()
        .any(|w| w.region == "mem" || matches!(w.scalar, Some("avail" | "rover")))
    {
        return (left, (None, None));
    }
    let Some(mem_off) = g
        .arena
        .regions
        .iter()
        .find(|r| r.name == "mem")
        .map(|r| r.off)
    else {
        return (left, (None, None));
    };
    let scalar = |name: &str| -> Option<i32> {
        let s = layout.iter().find(|s| s.name == name)?;
        let w = d.old_word(&g.arena, s.off & !7);
        Some(((w >> ((s.off & 7) * 8)) & 0xFFFF_FFFF) as u32 as i32)
    };
    let (Some(av), Some(ro), Some(lo), Some(hi), Some(me)) = (
        scalar("avail"),
        scalar("rover"),
        scalar("lo_mem_max"),
        scalar("hi_mem_min"),
        scalar("mem_end"),
    ) else {
        return (left, (None, None));
    };
    let ow = d.old_words(&g.arena);
    let old_word = |p: usize| ow.word(mem_off + p * 8);
    let new_word = |p: usize| g.mem[p].to_bits();
    let Some(fo) = free_cells(&old_word, av, ro, lo, hi, me) else {
        return (left, (None, None));
    };
    let Some(fnw) = free_cells(
        &new_word,
        g.avail,
        g.rover,
        g.lo_mem_max,
        g.hi_mem_min,
        g.mem_end,
    ) else {
        return (left, (Some(fo), None));
    };
    let free_both = |p: usize| (fo[p >> 6] & fnw[p >> 6]) >> (p & 63) & 1 == 1;
    let left = left
        .into_iter()
        .filter(|w| {
            if matches!(w.scalar, Some("avail" | "rover")) {
                return false;
            }
            !(w.region == "mem" && free_both(w.index))
        })
        .collect();
    (left, (Some(fo), Some(fnw)))
}

/// At the end of a measured run: whether the claim holds. `new` are the
/// run's pages, `old` the last complete run's.
pub fn truth(
    c: &Old,
    new: &[Arc<crate::out::doc::Built>],
    old: &[Arc<crate::out::doc::Built>],
) -> String {
    let frame = |b: &crate::out::doc::Built| b.frame.get().cloned();
    // the first page from which on every page is the old run's
    let mut from = new.len();
    if new.len() == old.len() {
        while from > 0
            && frame(&new[from - 1]).is_some()
            && frame(&new[from - 1]) == frame(&old[from - 1])
        {
            from -= 1;
        }
    }
    if new.iter().chain(old).any(|b| b.frame.get().is_none()) {
        return format!(
            "claim {:?}, unchecked (no display list frames)",
            c.claim.map(|c| c.0)
        );
    }
    let verdict = match c.claim {
        None => "no claim".to_string(),
        Some((k, i)) => {
            let lp = c.pages[c.jump_target(i)].pages;
            let held = new.len() == old.len()
                && (k..lp.min(new.len())).all(|m| frame(&new[m]) == frame(&old[m]));
            if from > k && c.jumped.is_none() && c.refused.is_some() {
                // (a refused jump's claim: the old run's pages after it can
                // differ where the jump checks what the test does not, as
                // the source map's numbering)
                format!(
                    "claim at page {k}, jump refused ({}); the pages from {from} are not the old run's",
                    c.refused.as_deref().unwrap_or("")
                )
            } else if new.len() != old.len() {
                format!(
                    "UNSOUND: claim at page {k}, but {} pages vs the old run's {}",
                    new.len(),
                    old.len()
                )
            } else if held {
                // (pages after the jump's target are typeset live again)
                format!("claim at page {k} holds (to page {lp})")
            } else if from <= k {
                format!("claim at page {k} holds")
            } else {
                let (a, b) = (frame(&new[from - 1]), frame(&old[from - 1]));
                let at = match (&a, &b) {
                    (Some(a), Some(b)) => {
                        let i = a.iter().zip(b).take_while(|(x, y)| x == y).count();
                        format!(
                            "{} vs {} bytes, first difference at {i}: {:?} vs {:?}",
                            a.len(),
                            b.len(),
                            String::from_utf8_lossy(
                                &a[i.saturating_sub(40)..(i + 40).min(a.len())]
                            ),
                            String::from_utf8_lossy(
                                &b[i.saturating_sub(40)..(i + 40).min(b.len())]
                            )
                        )
                    }
                    _ => "no frame".into(),
                };
                format!("UNSOUND: claim at page {k}, but page {from} differs ({at})")
            }
        }
    };
    format!(
        "{verdict}; the old run's pages stand from page {} of {}",
        from + 1,
        new.len()
    )
}
