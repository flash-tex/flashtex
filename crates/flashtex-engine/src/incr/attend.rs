//! The place the user will type next, prepared while the host is idle
//! (DESIGN.md §5.2 "Attention"; protocol `ATTEND`).
//!
//! Far from the last edit retention keeps one page checkpoint in
//! `Options::far` and none between pages, so the first key at a new place
//! typesets up to `far` pages before its own. Told where the caret or the
//! preview is, the session typesets those pages now, with nothing changed:
//! an ordinary incremental run from the restart point that a key there would
//! take, which takes the checkpoints near its cursor and converges with the
//! run it repeats at the next page checkpoint after the caret. The retention
//! cursor moves with it, so the budget holds as after an edit there. What the
//! document is does not change; newer work stops the run, and the complete
//! run comes back as it was (`abandon_paused`).

use super::*;

/// Where the user is looking (`Session::attend`).
#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// The caret: a file by any of its names, and the byte before which the
    /// next key goes in.
    Caret { path: String, offset: u64 },
    /// The page (0-based) the preview shows.
    Page(usize),
}

impl Place {
    /// Whether a key at `typed` goes in where this place's preparation helps:
    /// the caret moved by a few characters at most.
    pub fn near(&self, typed: &Place) -> bool {
        match (self, typed) {
            (
                Place::Caret { path, offset },
                Place::Caret {
                    path: p,
                    offset: at,
                },
            ) => at.abs_diff(*offset) <= NEAR && crate::lineshift::same_path(path, p),
            _ => false,
        }
    }
}

/// A key this many bytes from the prepared caret is typed there.
const NEAR: u64 = 80;

/// The most pages typeset for the read point after a file's opening.
const OPENING_PAGES: usize = 4;

/// What a preparation does after its last page: the comparison with the run
/// it repeats, the end of the document, retention (instructions).
const AFTER_PAGES: u64 = 300_000_000;

/// How far a preparation is, for a key at its place that may wait for it.
#[derive(Default)]
struct Preparing {
    /// Its instructions at the last checkpoint before the caret: what the
    /// key saves by starting there.
    saved: std::cell::Cell<u64>,
    /// How many pages were out then.
    page: std::cell::Cell<usize>,
    /// It has not read the caret's line yet.
    before: std::cell::Cell<bool>,
}

impl Preparing {
    /// Whether the key gains by waiting: the caret's line has been read, and
    /// what is left of the run, `done` instructions and `pages` of `all`
    /// pages on, is less than what the key then need not do. (Before that
    /// line nothing says how much more the run has to do.) Where all is read
    /// at once (a caret in the argument of a macro around pages), nothing is
    /// saved.
    fn worth(&self, done: u64, pages: usize, all: usize) -> bool {
        let a_page = 2 * done / (2 * pages as u64 + 1);
        let left = a_page * all.saturating_sub(pages) as u64 + AFTER_PAGES;
        !self.before.get() && self.saved.get() > left
    }
}

/// What [`Session::attend`] did.
#[derive(Clone, Debug, PartialEq)]
pub enum Attended {
    /// Restart points are near the place already.
    Already,
    /// The pages `from..to` (counts of pages shipped) typeset again.
    Prepared { from: usize, to: usize },
    /// Newer work came first; the session is as it was.
    Stopped,
    /// Nothing to do there, and why.
    No(String),
}

impl Session {
    /// Prepare the restart points for a key typed at `place`. `stop` is asked
    /// wherever a run may stop.
    pub fn attend(
        &mut self,
        place: &Place,
        stop: std::rc::Rc<dyn Fn() -> bool>,
    ) -> Result<Attended, String> {
        self.attend_for(place, stop, std::rc::Rc::new(|| false))
    }

    /// `attend`, where the newer work `stop` sees may be a key at `place`
    /// (`its_key`): it waits for the run's end where
    /// that is quicker (`Preparing::worth`).
    pub fn attend_for(
        &mut self,
        place: &Place,
        stop: std::rc::Rc<dyn Fn() -> bool>,
        its_key: std::rc::Rc<dyn Fn() -> bool>,
    ) -> Result<Attended, String> {
        let _m = crate::memstat::scope(crate::memstat::tag::ENGINE);
        let _cwd = crate::os::cwd_scope();
        let t0 = Instant::now();
        let _fonts = {
            let _check = crate::fswatch::check();
            system::refresh_disk_dirs();
            crate::displaylist::compile_scope()
        };
        if let Some(why) = self.cannot_attend() {
            return Ok(Attended::No(why));
        }
        if let Some((r, to)) = self.opening_span(place) {
            let never = std::rc::Rc::new(|| false);
            let attended = self.attended;
            let done = self.attend_run(place, r, to, t0, &stop, never)?;
            // (the caret's own pages are still to come)
            self.attended = attended;
            if done == Attended::Stopped {
                if stop() {
                    return Ok(Attended::Stopped);
                }
            }
        }
        let (r, to) = match self.attend_span(place) {
            Ok(Some(x)) => x,
            Ok(None) => {
                self.aim(place);
                return Ok(Attended::Already);
            }
            Err(why) => return Ok(Attended::No(why)),
        };
        let mut done = self.attend_run(place, r, to, t0, &stop, its_key.clone())?;
        // After a reopen, from S₀ up to the first stored rung: a key can now
        // start nearer, from a checkpoint this run took.
        if self.before_rungs(r) && matches!(done, Attended::Prepared { .. }) {
            if let Ok(Some((r, to))) = self.attend_span(place) {
                if !stop() && !self.before_rungs(r) {
                    done = self.attend_run(place, r, to, t0, &stop, its_key)?;
                }
            }
        }
        let Attended::Prepared { from, to } = done else {
            return Ok(done);
        };
        // The caret's line was read on the last page: its paragraph may be on
        // the next one, which a key there typesets too. The key does not wait
        // for that: the calls recorded so far (`crate::boxmemo`) are its own.
        let next = (self.attend_read_last && !stop())
            .then(|| to.checked_sub(1).and_then(|i| self.pages.get(i)?.ckpt))
            .flatten();
        if let Some(r) = next {
            if let Ok(end) = self.attend_end(r, to + 1) {
                let never = std::rc::Rc::new(|| false);
                let next = self.attend_run(place, r, end, t0, &stop, never)?;
                if let Attended::Prepared { to, .. } = next {
                    return Ok(Attended::Prepared { from, to });
                }
            }
        }
        Ok(done)
    }

    /// Whether `r` is S₀ after a reopen, where a key's own run keeps nothing
    /// of the stored one (`compile_pass_once`) and typesets every page.
    fn before_rungs(&self, r: CheckpointId) -> bool {
        self.s1_open.is_some() && self.s0.as_ref().is_some_and(|s| s.id == r)
    }

    /// After a reopen, the pages between two stored rungs where the caret's
    /// file is opened, when they are few (`resident::save_s1` stores the page
    /// before it). A key restarts before the file is opened and compares at
    /// the read point just after (`Session::revalidation`); a stored run has
    /// none, and every key typeset those pages first.
    fn opening_span(&mut self, place: &Place) -> Option<(CheckpointId, usize)> {
        self.s1_open?;
        let (p0, _) = self.caret_restart(place).filter(|(_, p2)| p2.is_some())?;
        let from = *self.ck_pages.get(&p0)?;
        let to = self.attend_end(p0, from + 1).ok()?;
        let g = self.g.as_mut()?;
        let ids = g.checkpoints();
        let next = *ids.get(ids.iter().position(|&i| i == p0)? + 1)?;
        (to <= from + OPENING_PAGES && self.s1_rungs.contains(&p0) && self.s1_rungs.contains(&next))
            .then_some((p0, to))
    }

    /// `attend_for`'s run from the checkpoint `r` up to page `to`.
    fn attend_run(
        &mut self,
        place: &Place,
        r: CheckpointId,
        to: usize,
        t0: Instant,
        stop: &std::rc::Rc<dyn Fn() -> bool>,
        its_key: std::rc::Rc<dyn Fn() -> bool>,
    ) -> Result<Attended, String> {
        let from = self.ck_pages.get(&r).copied().unwrap_or(0);

        // What an abandoned run must leave as it was.
        let kept = (
            self.last_restart,
            self.next_edits.clone(),
            self.revalidated_to,
            self.fixed_inputs.clone(),
            self.fixed_created.clone(),
        );
        self.note_before_pass();
        self.pass = 1;
        self.pass_user = false;
        self.revalidated_to = None;
        self.attend_to = Some(to);
        self.attend_newer = Some(stop.clone());
        // Newer work stops it while the complete run can come back, and so
        // does going past `to` without converging: a barrier later in the
        // document (a command, a clock read) keeps it from that
        // (`Obs::keep_old`).
        // (after a reopen, up to the page checkpoint after `to`: `to` may be
        // a stored rung, whose state need not be this run's again)
        let most = match self.s1_open {
            Some(_) => self.attend_end(r, to + 1).unwrap_or(to),
            None => to,
        } - from
            + 1;
        let i0 = crate::os::thread_counts();
        // (not in a document where such a run has gone past `to`: the key
        // would wait for nothing)
        let waits = self
            .opts
            .attend_waits
            .or(self.attend_ran_on.then_some(false));
        let on = std::rc::Rc::new(Preparing::default());
        let done = move || {
            i0.zip(crate::os::thread_counts())
                .map_or(0, |(a, b)| b.0 - a.0)
        };
        let (caret, o, read) = (self.caret_edit(place), on.clone(), on.clone());
        let caret: Vec<Edit> = caret.into_iter().collect();
        let progress = move |_: usize, pages: usize, g: &mut Globals| {
            o.before.set(reads_before(g, &caret));
            if o.before.get() {
                o.page.set(pages);
                o.saved.set(done());
            }
        };
        // (a key would run these pages itself, and all the others)
        let first = self.before_rungs(r);
        let ran_on = std::rc::Rc::new(std::cell::Cell::new(false));
        let (s1, over) = (stop.clone(), ran_on.clone());
        let stops = move |pages: usize| {
            if pages > most {
                over.set(true);
                return true;
            }
            let worth = || first || waits.unwrap_or_else(|| on.worth(done(), pages, to - from));
            s1() && !(its_key() && pages <= to - from && worth())
        };
        self.attend_read_last = false;
        let callbacks = (
            self.preempt
                .replace(std::rc::Rc::new(move |_, pages| stops(pages))),
            self.cancel.take(),
            self.painted.take(),
            self.progress.replace(std::rc::Rc::new(progress)),
            // (no page is waited for: nothing was typed)
            self.focus.take(),
        );
        system::missfont_run_starts();
        crate::pdftex::take_garbage_read();
        let mut rep = self.incremental(t0, r, vec![], vec![], None, 0.0, None, vec![], false, None);
        // The complete run cannot come back (stopped while `\end{document}`
        // ran again, this one has joined it; or another program wrote a file
        // of theirs meanwhile): settled, as before a compile, this one would
        // stand for the document with its end missing.
        if rep.as_ref().is_ok_and(|r| r.paused) && !self.can_abandon() {
            self.preempt = None;
            rep = self.finish();
        }
        (
            self.preempt,
            self.cancel,
            self.painted,
            self.progress,
            self.focus,
        ) = callbacks;
        self.attend_to = None;
        self.attend_newer = None;
        self.attend_ran_on |= ran_on.get();
        self.attend_read_last = read.page.get() + 1 >= to;
        let rep = rep?;
        if rep.paused {
            self.abandon_paused(false)?;
            // The complete run is back whole, and no client was sent
            // anything of the abandoned one: nothing to ship again.
            self.reemit_from = None;
            self.reemit_pages = 0;
            (
                self.last_restart,
                self.next_edits,
                self.revalidated_to,
                self.fixed_inputs,
                self.fixed_created,
            ) = kept;
            if !stop() {
                self.attended = Some(r);
            }
            return Ok(Attended::Stopped);
        }
        if let Some(g) = self.g.as_mut() {
            g.arena.materialize();
        }
        if crate::pdftex::take_garbage_read() {
            self.garbage_redo(t0, None)?;
        } else if let Some(again) = self.mem_rerun(&rep, None) {
            again?;
        }
        // (a key that waits says its place itself)
        if !stop() {
            self.aim(place);
        }
        if self.opts.debug {
            eprintln!(
                "[incr] attended {place:?}: pages {from}..{to} from {r}, converged at {:?}, {:.1} ms",
                rep.converged_at,
                t0.elapsed().as_secs_f64() * 1e3
            );
        }
        Ok(Attended::Prepared { from, to })
    }

    /// Why the session is in no state to repeat part of its run: it must be
    /// complete, with nothing changed since, no work owed to the next compile
    /// and the history before its pages its own.
    fn cannot_attend(&mut self) -> Option<String> {
        let no = |s: &str| Some(s.to_string());
        if self.paused.is_some() || self.unfinished || self.g.is_none() || self.journal.is_none() {
            return no("no complete run");
        }
        // (a reopen that showed its kept pages fills nothing in: its stored
        // rungs stand for the history before each, `s1_open` for good)
        if self.s0.is_none() || self.s1_fills_pending() {
            return no("the run's history is not whole");
        }
        if self.force_cold.is_some()
            || self.reemit_from.is_some()
            || self.reemit_pages > 0
            || self.reemit_later.is_some()
            || self.held_back
            || self.owed.is_some()
            || !self.base_redo.is_empty()
        {
            return no("work is owed to the next compile");
        }
        if system::run().recorder {
            return no("-recorder");
        }
        if host::same_day(self.day, host::clock_now()).is_err() {
            return no("a new day");
        }
        if let Some(why) = system::stale_command_before(usize::MAX)
            .or_else(|| system::closed_output_changed(usize::MAX, &[]))
        {
            return Some(why);
        }
        self.dirty().map(|_| "a file changed".to_string())
    }

    /// The restart point for a key at `place` and the page count up to which
    /// to typeset from it; `None`: checkpoints between pages are there, or
    /// this restart point was prepared already (`attended`).
    fn attend_span(&mut self, place: &Place) -> Result<Option<(CheckpointId, usize)>, String> {
        let r = match place {
            Place::Caret { .. } => self
                .caret_restart(place)
                .map(|(p0, p2)| p2.unwrap_or(p0))
                .ok_or("the run does not read there")?,
            Place::Page(v) => {
                let s0 = self.s0.as_ref().map(|s| s.id);
                let ck_pages = &self.ck_pages;
                let g = self.g.as_mut().ok_or("no engine")?;
                let ids = g.checkpoints();
                let lo = ids.iter().position(|&i| Some(i) == s0).ok_or("no S0")?;
                ids[lo..]
                    .iter()
                    .rev()
                    .copied()
                    .find(|id| {
                        // (the page's first paragraph may begin on the one before)
                        ck_pages.get(id).is_some_and(|&n| n < (*v).max(1)) && g.restorable(*id)
                    })
                    .ok_or("no restart point before the page")?
            }
        };
        if self.attended == Some(r) {
            return Ok(None);
        }
        let counts: HashMap<CheckpointId, usize> = self
            .pages
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.ckpt.map(|c| (c, i + 1)))
            .collect();
        let from = *self.ck_pages.get(&r).ok_or("no page count")?;
        let g = self.g.as_mut().ok_or("no engine")?;
        let ids = g.checkpoints();
        let at = ids.iter().position(|&i| i == r).ok_or("dropped")?;
        // Dense already where there is a checkpoint between pages before the
        // next page's: not a read point, kept everywhere, which at the start
        // of a chapter comes first after the page before it.
        let between: std::collections::HashSet<CheckpointId> = g
            .layer()
            .taken
            .iter()
            .filter(|(_, why)| matches!(why, Point::Segment | Point::Timed))
            .map(|(id, _)| *id)
            .collect();
        if ids[at + 1..]
            .iter()
            .take_while(|id| !counts.contains_key(id))
            .any(|id| between.contains(id))
        {
            return Ok(None);
        }
        let least = match place {
            Place::Caret { .. } => from + 1,
            Place::Page(v) => v + 1,
        };
        Ok(Some((r, self.attend_end(r, least)?)))
    }

    /// The page count of the first page checkpoint after `r` with at least
    /// `least` pages before it, if the pages up to it can be typeset again.
    fn attend_end(&mut self, r: CheckpointId, least: usize) -> Result<usize, String> {
        let counts: HashMap<CheckpointId, usize> = self
            .pages
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.ckpt.map(|c| (c, i + 1)))
            .collect();
        let from = *self.ck_pages.get(&r).ok_or("no page count")?;
        let last = self.pages.iter().rev().find_map(|p| p.ckpt);
        let g = self.g.as_mut().ok_or("no engine")?;
        let ids = g.checkpoints();
        let at = ids.iter().position(|&i| i == r).ok_or("dropped")?;
        let (to, end) = ids[at + 1..]
            .iter()
            .filter_map(|id| counts.get(id).map(|&n| (n, *id)))
            .find(|&(n, _)| n >= least)
            .ok_or_else(|| {
                format!(
                    "no page checkpoint after {r} (page {from}): {} checkpoints after it, {} of pages",
                    ids.len() - at - 1,
                    ids[at + 1..].iter().filter(|id| counts.contains_key(id)).count()
                )
            })?;
        // A shell command must not run again for this, neither on these pages
        // nor in `\end{document}`, which every run makes again.
        let effects = |g: &mut Globals, id| g.record_of(id).map(|r| r.effects_len);
        let last = effects(g, last.ok_or("no last page")?)?;
        if effects(g, r)? != effects(g, end)? || last != system::external_effects_len() {
            return Err("the pages run a command".into());
        }
        if let Some(why) = g.later_outputs_changed(r) {
            return Err(why);
        }
        Ok(to)
    }

    /// Where a key at the caret restarts: the restart point the ordinary
    /// test finds, and the later one a READ-REVALIDATE goes on from.
    fn caret_restart(&mut self, place: &Place) -> Option<(CheckpointId, Option<CheckpointId>)> {
        let edit = self.caret_edit(place)?;
        let (edits, changed) = (vec![edit.clone()], vec![edit.path]);
        let p0 = self.restart_point(&edits, &changed, None)?;
        let (mut p2, mut windows) = (None, vec![]);
        while let Some(pr) = self.revalidation(p2.unwrap_or(p0), &edits, &changed, None, &windows) {
            // Past the caret's file: a window over all of a short file. A
            // key's run never gets there, for its text differs in between.
            let open = self.g.as_mut()?.record_of(pr.p2).is_ok_and(|r| {
                r.files.iter().any(
                    |f| matches!(&f.stream, system::Stream::In { path, .. } if *path == changed[0]),
                )
            });
            if !open {
                break;
            }
            p2 = Some(pr.p2);
            windows = pr.windows;
        }
        Some((p0, p2))
    }

    /// An edit of nothing at the caret, in the file as the journal names it.
    fn caret_edit(&self, place: &Place) -> Option<Edit> {
        let Place::Caret { path, offset } = place else {
            return None;
        };
        let j = self.journal.as_ref()?;
        let f = j
            .files
            .iter()
            .find(|f| f.content.is_some() && crate::lineshift::same_path(&f.path, path))?;
        let len = f.content.as_ref()?.len() as u64;
        Some(Edit {
            path: f.path.clone(),
            prefix: (*offset).min(len),
            old_mid: 0,
            new_mid: 0,
        })
    }

    /// The next key is expected at `place`: what `prepare_next` prepares, and
    /// the restart point that needs no preparing again.
    fn aim(&mut self, place: &Place) {
        self.attended = match self.attend_span(place) {
            Ok(Some((r, _))) => Some(r),
            _ => self.attended,
        };
        let Some(edit) = self.caret_edit(place) else {
            return;
        };
        let Some((p0, _)) = self.caret_restart(place) else {
            return;
        };
        let changed = vec![edit.path.clone()];
        let first = self.revalidation(p0, std::slice::from_ref(&edit), &changed, None, &[]);
        self.last_restart = Some(p0);
        self.next_edits = vec![edit];
        self.revalidated_to = first.map(|pr| (p0, pr.p2));
    }
}
