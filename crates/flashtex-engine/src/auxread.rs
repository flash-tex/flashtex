//! AUX-SHIFT's read journal (docs/design/engine-v2/AUX-SHIFT.md): every read
//! of a control sequence the `.aux` read defined, per checkpoint interval.
//!
//! L5's read-set (`crate::readset`) logs each name's *first* read after the
//! `.aux` read. AUX-SHIFT needs more: whether the old run reads a changed
//! entry again in a given stretch of its future, so that its states before
//! that read can be kept with the entry's new meaning put in.
//!
//! * **Which names.** At the `.aux` close (`Globals::note_aux_close`), the
//!   control sequences whose `eqtb` word the `.aux` read changed (the words
//!   of the `.aux` point's checkpoint against the live ones): the run's
//!   *flagged* names. Their set has an id, `gen`, a hash of their keys; the
//!   names behind each id are kept for the life of the process (`SETS`).
//! * **Every read.** A flagged name's `rs_seen` stays false, so every site
//!   that reads a meaning (`changes/readset.ch`, BOX-MEMO's and the
//!   intrinsics' replays) calls `flashtex_cs_read` or `flashtex_id_read`
//!   for each read of it, not only the first; those call [`note`], which
//!   puts the name's key into the interval's journal once.
//! * **The journal** lives in the checkpoints' line records
//!   (`lineshift::Rec::names`, with the ids of the flag sets in force,
//!   `Rec::gens`), so that it follows the checkpoints through every
//!   restore, jump, pass and thinning as the line journal does. A record
//!   that merged intervals holds every interval's ids: a name is tracked
//!   there only if every one of them flags it ([`tracks`]).
//! * **Restores.** A restore (and the jump, and a reattach) puts the flags
//!   of the record it restores back in. The restored state's `rs_seen` was
//!   kept under those flags (a flagged name is never seen); after a jump
//!   `readset::rebuild_seen` makes it again, leaving the flagged names out.

use crate::generated::Globals;
use crate::readset::Name;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

type Keys = HashMap<u64, u32, crate::iso::FastHash>;

#[derive(Default)]
struct St {
    /// The flag set in force (0: none).
    gen: u64,
    /// The flagged names' keys, and the epoch each was last noted in.
    keys: Keys,
    /// Bumped at every record and restore: a name is noted once an interval.
    epoch: u32,
    /// The keys noted since the last checkpoint.
    notes: Vec<u64>,
}

thread_local! {
    static ST: RefCell<St> = RefCell::new(St::default());
    /// Every flag set this process made: id -> its names and keys.
    static SETS: RefCell<HashMap<u64, Arc<Vec<(Name, u64)>>>> = RefCell::new(HashMap::new());
}

/// AUX-SHIFT is off unless `FLASHTEX_AUX_SHIFT=1` (work in progress: the
/// page count `\@abspage@last` is read by the kernel at every shipout, so
/// it never catches up on a page-count change; see the branch checkpoint).
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FLASHTEX_AUX_SHIFT").is_ok_and(|v| v == "1"))
}

/// Whether any name is flagged (the hooks' quick test).
pub fn any() -> bool {
    ST.with(|s| !s.borrow().keys.is_empty())
}

/// A read of the meaning of the name whose key is `k` (`readset`'s hooks):
/// `true` if it is flagged (the caller leaves its `rs_seen` false), noted
/// once in this interval.
pub fn note(k: u64) -> bool {
    ST.with(|s| {
        let s = &mut *s.borrow_mut();
        let epoch = s.epoch;
        let Some(e) = s.keys.get_mut(&k) else {
            return false;
        };
        if *e != epoch {
            *e = epoch;
            s.notes.push(k);
        }
        true
    })
}

/// Whether the name whose key is `k` is flagged (`readset::rebuild_seen`
/// leaves it unseen).
pub fn flagged(k: u64) -> bool {
    ST.with(|s| s.borrow().keys.contains_key(&k))
}

/// A checkpoint's record takes the interval's journal: the keys noted
/// (sorted, once each) and the flag set in force.
pub fn take() -> (Vec<u64>, u64) {
    ST.with(|s| {
        let s = &mut *s.borrow_mut();
        s.epoch = s.epoch.wrapping_add(1);
        let mut v = std::mem::take(&mut s.notes);
        v.sort_unstable();
        v.dedup();
        (v, s.gen)
    })
}

/// The newest checkpoint was dropped as if never taken: its notes go back.
pub fn put_back(mut notes: Vec<u64>) {
    ST.with(|s| {
        let s = &mut *s.borrow_mut();
        notes.append(&mut s.notes);
        s.notes = notes;
    })
}

/// A new job in this thread.
pub fn reset() {
    ST.with(|s| *s.borrow_mut() = St::default());
}

/// The flags of a record whose intervals ran under the sets `gens`: the
/// one set if there is one (and this process knows it), else none.
fn gen_of(gens: &[u64]) -> u64 {
    match gens {
        [g] if *g != 0 && SETS.with(|s| s.borrow().contains_key(g)) => *g,
        _ => 0,
    }
}

/// A restore of a checkpoint whose record ran under `gens`: its flags.
/// (It reads nothing of the word space: a lazy reattach restores the host
/// state before the space, `Globals::reattach_pending_lazily`.)
pub fn restore(gens: &[u64]) {
    set_flags(gen_of(gens));
}

fn set_flags(gen: u64) {
    ST.with(|s| {
        let s = &mut *s.borrow_mut();
        s.epoch = s.epoch.wrapping_add(1);
        s.notes.clear();
        if s.gen == gen {
            return;
        }
        s.gen = gen;
        s.keys = SETS
            .with(|x| x.borrow().get(&gen).cloned())
            .filter(|_| gen != 0)
            .map(|names| names.iter().map(|(_, k)| (*k, u32::MAX)).collect())
            .unwrap_or_default();
    });
}

/// At the `.aux` close: flag the control sequences whose `eqtb` word the
/// `.aux` read changed since the `.aux` point `at` (none if that checkpoint
/// is gone). The read-set's new segment has just cleared `rs_seen`.
pub fn flag_aux(g: &mut Globals, at: Option<crate::arena::CheckpointId>) {
    let changed = at.map(|id| changed_slots(g, id)).unwrap_or_default();
    let mut names: Vec<(Name, u64)> = vec![];
    if let Ok(v) = crate::readset::View::live(g) {
        for p in changed {
            if let Some(n) = v.name(p) {
                if matches!(n, Name::Multi(_)) {
                    let k = n.key();
                    names.push((n, k));
                }
            }
        }
    }
    names.sort_by_key(|x| x.1);
    names.dedup_by_key(|x| x.1);
    let gen = if names.is_empty() {
        0
    } else {
        // FNV-1a over the keys, never 0
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for (_, k) in &names {
            for b in k.to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
        h | 1
    };
    if gen != 0 {
        SETS.with(|s| {
            s.borrow_mut().entry(gen).or_insert_with(|| Arc::new(names));
        });
    }
    if std::env::var_os("FLASHTEX_INCR_DEBUG").is_some() {
        eprintln!(
            "[aux-shift] {} names flagged at the .aux close (set {gen:x})",
            SETS.with(|s| s.borrow().get(&gen).map_or(0, |v| v.len()))
        );
    }
    set_flags(gen);
}

/// The control-sequence slots whose `eqtb` word differs between checkpoint
/// `id` and the live state.
fn changed_slots(g: &Globals, id: crate::arena::CheckpointId) -> Vec<i32> {
    let Some(r) = g.arena.regions.iter().find(|r| r.name == "eqtb") else {
        return vec![];
    };
    let (lo, hi) = (r.off, r.off + r.bytes);
    let Ok(view) = g.arena.view_at(id) else {
        return vec![];
    };
    let cb = crate::arena::CHUNK_BYTES;
    let live = g.arena.bytes();
    let mut out = vec![];
    for &c in view.written_since() {
        let (a, b) = (c as usize * cb, (c as usize + 1) * cb);
        if b <= lo || a >= hi {
            continue;
        }
        let old = view.chunk(c as usize);
        let mut off = a.max(lo);
        while off + 8 <= b.min(hi) {
            let o = &old[off - a..off - a + 8];
            let n = &live[off..off + 8];
            if o != n {
                let p = ((off - lo) / 8) as i32 + 1;
                if crate::readset::is_cs_slot(p) {
                    out.push(p);
                }
            }
            off += 8;
        }
    }
    out
}

/// Whether every name of `keys` was tracked in an interval that ran under
/// the flag sets `gens`.
pub fn tracks(gens: &[u64], keys: &[u64]) -> bool {
    if gens.is_empty() || gens.contains(&0) {
        return false;
    }
    SETS.with(|s| {
        let s = s.borrow();
        gens.iter().all(|g| {
            s.get(g).is_some_and(|names| {
                keys.iter()
                    .all(|k| names.binary_search_by_key(k, |x| x.1).is_ok())
            })
        })
    })
}

/// The first record after `recs[at]` whose interval reads one of `keys`,
/// or that cannot say whether it does (a name it did not track): its index.
pub fn first_read(
    recs: &[(crate::arena::CheckpointId, crate::lineshift::Rec)],
    at: usize,
    keys: &[u64],
) -> Option<usize> {
    recs.iter()
        .enumerate()
        .skip(at + 1)
        .find(|(_, (_, r))| {
            !tracks(&r.gens, keys) || keys.iter().any(|k| r.names.binary_search(k).is_ok())
        })
        .map(|(i, _)| i)
}
