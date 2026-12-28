//! A stopped run goes back to a checkpoint of its own.
//!
//! The next key changes text that a stopped run has read, after a checkpoint
//! that run took nearer the change than the one it started from. Settled
//! (`settle_paused`), the run gives the next key that checkpoint, but the run
//! it was replacing goes, and with it every page after the stopped one's
//! last: a jump there typesets the whole way again (a 41-page paper, 1.1 s).
//! Going back keeps both: the run is put back to that checkpoint, with the
//! old run still detached behind it, and goes on from there with the text as
//! it is now.
//!
//! Why the pages are those of a run from the old run's text's restart point
//! `k` on the text as it is now. `to` read nothing that changed
//! (`restart_point`, on the run's own reads), so a run from `k` now comes by
//! `to` in the same state. What makes up that state, piece by piece:
//!
//! - node memory and every other engine word: `Globals::go_back` rewinds the
//!   run's own logs after `to`, as a restart at `to` does. The old run's logs
//!   and its latest state hang from `k`, before `to`, and are not touched.
//! - output files, terminal, notes, used characters: cut back to their
//!   lengths at `to`. Where the run opened a file for output after `to`, it
//!   does not go back (`go_back_blocked`). The old run's bytes the run wrote
//!   over are in memory since `k`.
//! - what the run has read (the `.aux`, the labels in it): its journal cut at
//!   `to`, with the files as they are now, as a settled run's is. Labels it
//!   defined are engine words.
//! - what the old run read, which the comparisons need: from its journal as
//!   the pass found it (`Before`), with the changes since then worked out
//!   again as a whole, the ones before `to` and the ones after it.
//! - what the run remembers about itself (`Obs`): set below as at its start,
//!   but for the pages it had shipped by `to`.
//!
//! Whatever is not covered by this (a comparison under way, a fill, a run
//! that left an earlier edit out, a preamble's restart) is settled as before.

use super::*;
use crate::revalidate::Probe;
use std::rc::Rc;

/// Where a stopped run may go back to (`Session::paused_vs_changes`).
pub(super) struct BackTo {
    pub to: CheckpointId,
    /// The changes since the run read the files.
    pub unread: Vec<Edit>,
    /// What it read, the files as they are now.
    pub reads: Option<ReadLog>,
    pub dirs: Vec<(String, StatSig)>,
    /// `to` is inside the file typed in, past where the run read its length:
    /// the comparison that shows it left nothing behind (`compare_owed`).
    pub owed: Option<Rc<Probe>>,
}

impl Session {
    /// For a key's stopped run whose newest checkpoint good for the change is
    /// `p0`: the window of the reads that alone hold it back there
    /// (`revalidation`, with the run's own pages, `its`: base, pages, taken),
    /// if it may go back past them and make the comparison when it is
    /// complete, as `trusts` allows a restart to. The last comparison is not
    /// asked for: a length the page does show is right again once the owed
    /// one is made, and one that failed ends this (`owed_failed`).
    pub(super) fn stopped_window(
        &mut self,
        p0: CheckpointId,
        edits: &[Edit],
        changed: &[String],
        bad_lookup: Option<usize>,
        (base, new_pages, taken): (usize, Vec<Page>, Vec<(CheckpointId, usize)>),
        fixed: &[String],
    ) -> Option<Probe> {
        if self.owed_failed || !self.line_shifts.is_empty() || self.s1_fills_pending() {
            return None;
        }
        let mut its: Vec<Page> = self.pages[..base.min(self.pages.len())].to_vec();
        its.extend(new_pages);
        let mut counts = self.ck_pages.clone();
        counts.extend(taken);
        let pages = std::mem::replace(&mut self.pages, its);
        let ck_pages = std::mem::replace(&mut self.ck_pages, counts);
        let pr = self.revalidation(p0, edits, changed, bad_lookup, &[]);
        self.pages = pages;
        let counts = std::mem::replace(&mut self.ck_pages, ck_pages);
        pr.filter(|pr| {
            pr.at.is_some()
                && counts.get(&pr.from) == counts.get(&pr.p1)
                && self.owed.as_ref().is_none_or(|o| o.p1 == pr.p1)
                && !pr.old_files.iter().any(|f| fixed.contains(&f.path))
                && self.defpatch.get(&pr.p1).is_none_or(|v| v.is_empty())
        })
    }

    /// The stopped run went back to `back_to`; `finish` goes on with it.
    /// `false`: it did not, and nothing has changed (or the engine could not,
    /// and the next pass runs from the format, `force_cold`).
    pub(super) fn go_back(&mut self, t0: Instant, stop_at: Option<usize>) -> bool {
        let Some(back) = self.back_to.take() else {
            return false;
        };
        let to = back.to;
        let obs = self.g.as_mut().and_then(|g| g.layer().observer.take());
        let Some(mut obs) = obs.and_then(|o| o.into_any().downcast::<Obs>().ok()) else {
            return false;
        };
        let r = self.go_back_with(back, &mut obs, t0, stop_at);
        if self.opts.debug {
            eprintln!("[incr] the stopped run goes back to {to}: {r:?}");
        }
        if self.paused.is_some() {
            if let Some(g) = self.g.as_mut() {
                g.layer().observer = Some(obs);
            }
        }
        r.is_ok()
    }

    /// `Err`: why the stopped run, with `at` pages shipped at `to`, is
    /// settled instead.
    fn may_go_back(
        &mut self,
        to: CheckpointId,
        at: usize,
        obs: &Obs,
        owes: Option<&Probe>,
    ) -> Result<(), String> {
        let plain = obs.first_incremental
            && obs.pass == 1
            && obs.converge
            && !obs.preempt_after_s0
            && !obs.recon_inner
            && !obs.keep_old
            && !obs.in_end
            && obs.probe.is_none()
            && obs.pre_patch.is_none()
            && obs.dead_verify.is_none()
            && obs.test_only.is_none();
        let other = self.held_back
            // (skipped fills leave `s1_open` set for the whole session: beside
            // the edit the stored rungs after it are worth keeping)
            || self.s1_open.is_some() && (owes.is_none() || self.s1_fills_pending())
            || self.s1_filling
            || self.s1_fill_seg.is_some()
            || (self.owed.as_ref()).is_some_and(|o| owes.is_none_or(|w| w.p1 != o.p1))
            || self.attend_to.is_some()
            || self.force_cold.is_some()
            || self.reloc.contains_key(&to)
            || self.defpatch.contains_key(&to)
            || system::run().recorder
            || crate::pdftex::garbage_read_pending();
        if !plain || other || !self.can_abandon() {
            return Err("not a plain run".into());
        }
        // (what is lost either way: settled, the old run's pages after this
        // one's last; going back, this one's after `to`)
        let shipped = obs.pages_so_far();
        if self.pages.len().saturating_sub(shipped) <= shipped - at {
            return Err("the old run has no more pages than it has".into());
        }
        let g = self.g.as_mut().ok_or("no engine")?;
        g.go_back_blocked(to).map_or(Ok(()), Err)
    }

    fn go_back_with(
        &mut self,
        back: BackTo,
        obs: &mut Obs,
        t0: Instant,
        stop_at: Option<usize>,
    ) -> Result<(), String> {
        let to = back.to;
        let reads = back.reads.ok_or("no reads")?;
        let taken = obs.taken.iter().position(|t| t.0 == to);
        let taken = taken.ok_or("no page count")?;
        let (at, shipped) = (obs.taken[taken].1, obs.pages_so_far());
        self.may_go_back(to, at, obs, back.owed.as_deref())?;
        // What a pass checks before it restarts anywhere (`compile_pass_once`)
        let (clock, first_line) = (self.clock, self.first_line.clone());
        let s0 = self.s0.as_mut().ok_or("no S0")?;
        s0.key.check_refresh(clock, &first_line)?;
        self.written_before_s0_changed_outside()?;
        if let Some(why) = system::take_output_refused() {
            self.force_cold = Some(why.clone());
            return Err(why);
        }
        // All that changed since the old run, as a pass from its restart
        // point would find it now.
        let before = self.before_pass.as_ref().and_then(|b| b.journal.clone());
        let mine = self.journal.replace(before.ok_or("no old journal")?);
        let carry = (obs.fixed_carry.clone(), obs.created_carry.clone());
        let found = self.changes_beside_paused(carry).and_then(|c| match c.2 {
            Some(_) => Err("a lookup finds something else".into()),
            None => match self.s0_consumed_an_edit(&c.0) {
                Some(why) => Err(why),
                // (one it started with that is no change now: taken back,
                // or it writes that file itself and so took it as changed)
                None if obs.changed.iter().any(|p| !c.1.contains(p)) => {
                    Err("a file it took as changed is not".into())
                }
                None => Ok((c.0, c.1)),
            },
        });
        let (edits, changed) = match found {
            Ok(c) => c,
            Err(why) => {
                self.journal = mine;
                return Err(why);
            }
        };
        self.dirs_checked = self.dirs_seen.clone();
        let g = self.g.as_mut().ok_or("no engine")?;
        let rec = g.record_of(to)?;
        if let Err(why) = g.go_back(to) {
            // (half way: neither run is whole)
            g.abandon_pending();
            system::record_reads_into(None);
            self.paused = None;
            self.force_cold = Some(format!("cannot go back: {why}"));
            return Err(why);
        }
        system::record_reads_into(Some(truncate_journal(
            &reads,
            rec.reads,
            rec.effects_len,
            &back.dirs,
        )));
        system::take_ahead_read();
        // The pages it shipped after `to` are out: it ships them again before
        // it keeps the old run's (`reemit_pages`).
        self.reemit_after = match self.reemit_pages {
            0 => at,
            _ => self.reemit_after.min(at),
        };
        self.reemit_pages = self.reemit_pages.max(shipped);
        self.cursor = at;
        self.last_restart = Some(to);
        if back.owed.is_some() {
            self.owed = back.owed;
            self.window_rerun = false;
        }
        self.next_edits = back.unread.clone();
        self.pass_user = true;

        // The run as at its start, but for the pages up to `to`.
        obs.taken.truncate(taken + 1);
        obs.new_pages.truncate(at - obs.base);
        obs.went_back = obs.new_pages.len();
        obs.pdf = rec.files.iter().find_map(|f| match &f.stream {
            Stream::Out { path, len, .. } if path.ends_with(".pdf") => Some((path.clone(), *len)),
            _ => None,
        });
        let j = self.journal.as_ref().ok_or("no journal")?;
        obs.old_journal_all = j.files.clone();
        obs.old_journal_lookups = j.lookups.clone();
        obs.changed_lookup_last = obs.changed_lookup_last.max(self.changed_lookup_last);
        // (`edits` place all of the change now)
        obs.stopped_changed.clear();
        obs.shifts = resolved_shifts(g, &rec, std::mem::take(&mut self.line_shifts));
        g.layer().before_edited = match self.opts.boxed {
            true => lines_before(&back.unread, j),
            false => vec![],
        };
        g.layer().pre_force_line = None;
        g.layer().pre_q_taking = None;
        obs.edits = edits;
        obs.changed = changed;
        obs.unread = Some(back.unread);
        // (its reads of a line are counted from `to` on only: `crate::dormant`)
        obs.dormant_off = true;
        obs.fails = 0;
        obs.next_test = self.reemit_pages;
        obs.os_wait = None;
        obs.skipped_unchanged = false;
        obs.edit_out = false;
        obs.thin_due = false;
        obs.cursor = at;
        obs.edited = None;
        obs.edited_instr = None;
        obs.edited_mark = None;
        obs.typeset_instr = None;
        obs.t0 = t0;
        obs.cpu0 = thread_cpu_s();
        obs.instr0 = crate::os::thread_counts().map(|c| c.0);
        obs.instr_go = crate::os::thread_counts();
        obs.stop_at = stop_at;
        obs.settle = self.opts.converge && self.vain_from != Some(obs.base);
        obs.protect_edit = self.protect_edit;
        obs.aim(
            focus_in_run(&self.focus),
            Some(j),
            self.complete_reads.as_ref(),
        );
        crate::boxmemo::record_window(true);
        crate::os::perf_mark(true);
        crate::macroprof::window_open(g);
        if let Some(p) = self.paused.as_mut() {
            p.t0 = t0;
            p.report = Report {
                restart_pages: at,
                passes: 1,
                pass_modes: vec!["incremental".into()],
                provisional: p.report.provisional,
                ..Report::default()
            };
            // (its pages stay provisional, as a settled run's)
            let provisional = self.on_provisional.as_ref();
            if let Some(c) = provisional.filter(|_| p.report.provisional) {
                c(None);
            }
        }
        Ok(())
    }
}
