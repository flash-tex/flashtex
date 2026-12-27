//! OBJ-RENUMBER (docs/design/engine-v2/OBJ-RENUMBER.md): converging when an
//! edit renumbered PDF objects that the old run never touches again.
//!
//! This module holds the watched object table: `obj_tab` is a
//! [`Watched`] array (web2rust emits it), whose element accesses through
//! `Index`/`IndexMut` are noted in the line journal's record
//! (`crate::lineshift::note_obj_row`) when the row existed at the last
//! checkpoint. Code that is not the engine running (the convergence test,
//! the position relocation) reads through [`Watched::raw`] and notes
//! nothing.

use crate::arena::Arr;
use crate::ix::U;
use std::ops::{Deref, DerefMut, Index, IndexMut};

/// An array global whose element accesses are noted.
pub struct Watched<T>(Arr<T>);

impl<T> Watched<T> {
    pub fn new(a: Arr<T>) -> Self {
        Watched(a)
    }

    /// The array, unwatched.
    #[inline(always)]
    pub fn raw(&self) -> &Arr<T> {
        &self.0
    }

    /// The array, unwatched, for writing.
    #[inline(always)]
    pub fn raw_mut(&mut self) -> &mut Arr<T> {
        &mut self.0
    }
}

impl<T> Deref for Watched<T> {
    type Target = Arr<T>;
    #[inline(always)]
    fn deref(&self) -> &Arr<T> {
        &self.0
    }
}

impl<T> DerefMut for Watched<T> {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut Arr<T> {
        &mut self.0
    }
}

impl<T> Index<U> for Watched<T> {
    type Output = T;
    #[inline(always)]
    fn index(&self, i: U) -> &T {
        crate::lineshift::note_obj_row(i.0);
        &self.0[i]
    }
}

impl<T> IndexMut<U> for Watched<T> {
    #[inline(always)]
    fn index_mut(&mut self, i: U) -> &mut T {
        crate::lineshift::note_obj_row(i.0);
        &mut self.0[i]
    }
}

impl<T> Index<usize> for Watched<T> {
    type Output = T;
    #[inline(always)]
    fn index(&self, i: usize) -> &T {
        crate::lineshift::note_obj_row(i);
        &self.0[i]
    }
}

impl<T> IndexMut<usize> for Watched<T> {
    #[inline(always)]
    fn index_mut(&mut self, i: usize) -> &mut T {
        crate::lineshift::note_obj_row(i);
        &mut self.0[i]
    }
}

// ---------------------------------------------------------------------------
// The convergence rule (OBJ-RENUMBER.md §3)

use crate::generated::types::obj_entry;
use crate::generated::Globals;
use crate::statediff::WordDiff;
use std::collections::HashMap;

/// `FLASHTEX_OBJ_RENUMBER=off` turns the rule off (every renumbering then
/// fails the convergence test, as before it).
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("FLASHTEX_OBJ_RENUMBER").map_or(true, |v| v != "off"))
}

const ROW: usize = std::mem::size_of::<obj_entry>();
/// Where a row's (`obj_info`, `obj_link`) word starts: the generated record
/// is not `repr(C)`, so Rust lays it out as it likes (today `int2`,
/// `obj_offset`, first). `row_word`'s word 2 is (`obj_os_idx`, `obj_aux`).
const INFO_AT: usize = std::mem::offset_of!(obj_entry, int0);
const _: () = assert!(ROW == 24, "obj_entry is three words");
const _: () = assert!(
    INFO_AT.is_multiple_of(8)
        && std::mem::offset_of!(obj_entry, int1) == INFO_AT + 4
        && INFO_AT < 16,
    "obj_info and obj_link share a word, before the third"
);
const _: () = assert!(
    std::mem::offset_of!(obj_entry, int3) == 16 && std::mem::offset_of!(obj_entry, int4) == 20,
    "obj_os_idx is the low half of the third word, obj_aux the high half"
);

/// The row of an `obj_tab` word and which of its three words it is.
fn row_word(g: &Globals, w: &WordDiff) -> Option<(usize, usize)> {
    if w.region != "obj_tab" {
        return None;
    }
    let (_, rel) = g.arena.region_at(w.off);
    Some((rel / ROW, rel % ROW / 8))
}

/// Whether a differing word is one the rule may put in: an `obj_tab` row's
/// `obj_info`/`obj_link` word or its `obj_offset`, or a `dest_names` entry.
/// A row's third word (`obj_os_idx`, `obj_aux`) goes with them only for a
/// row one of the others puts in (`split`): alone it is a pointer the
/// structural walk relabels.
fn set_aside(g: &Globals, w: &WordDiff) -> bool {
    w.region == "dest_names" || row_word(g, w).is_some_and(|(_, k)| k < 2)
}

/// The differing words the rule may put in, and the rest. A third word
/// whose `obj_os_idx` differs goes too (with its row): the structural walk
/// compares a listed object's, but no other's.
pub fn split(g: &Globals, words: Vec<WordDiff>) -> (Vec<WordDiff>, Vec<WordDiff>) {
    let os_idx = |w: &WordDiff| {
        row_word(g, w).is_some_and(|(_, k)| k == 2) && (w.old ^ w.new) & 0xffff_ffff != 0
    };
    let (aside, rest): (Vec<_>, Vec<_>) = words
        .into_iter()
        .partition(|w| set_aside(g, w) || os_idx(w));
    let rows: std::collections::HashSet<usize> = aside
        .iter()
        .filter_map(|w| row_word(g, w).map(|(r, _)| r))
        .collect();
    let (third, rest): (Vec<_>, Vec<_>) = rest
        .into_iter()
        .partition(|w| row_word(g, w).is_some_and(|(r, k)| k == 2 && rows.contains(&r)));
    let mut aside = aside;
    aside.extend(third);
    (aside, rest)
}

/// What the rule found: the new run's words to put in, and the rows.
#[derive(Clone, Debug, Default)]
pub struct Aside {
    pub words: Vec<(usize, u64)>,
    /// The rows put in (sorted).
    pub rows: Vec<i32>,
    /// Each row's type in the new run (0: in no list).
    ty_new: HashMap<i32, i32>,
    /// The old run's first word (`obj_info`, `obj_link`) of each row put in.
    old_first: HashMap<i32, u64>,
    /// Whether each row put in has a non-null `obj_dest_ptr`, in the new
    /// run and in the old.
    dest_set: HashMap<i32, (bool, bool)>,
}

/// The notes a duplicate destination's check makes
/// (`Globals::objrows_dup`) that touch what differs between the two
/// states: those of a key in one state alone, or whose rows answer
/// differently whether `obj_dest_ptr` is null (`avl`), and those of a row
/// put in (`a`) that answers so differently and is no such key's row in
/// the old run. The check observes nothing else, so the others are no
/// touch.
///
/// The old run's check read the row its key maps to there. For a key of
/// `avl`, that row is the key's `other`, and the key's note decides. For
/// any other key, the row is the same in both states, and the row's note
/// decides. (A row is one key's in a state, so a row that is a key of
/// `avl`'s `other` was read through that key.)
pub fn dup_touches(
    g: &Globals,
    a: Option<&Aside>,
    avl: &[crate::pdftex::avlstuff::KeyDiff],
) -> Vec<u64> {
    let live = |k: i32| {
        g.obj_tab
            .raw()
            .get(k.max(0) as usize)
            .is_some_and(|e| e.int4 != 0)
    };
    // (a row outside those put in is the same in both states)
    let set = |k: i32, old: bool| match a.and_then(|a| a.dest_set.get(&k)) {
        Some(&(new, o)) => {
            if old {
                o
            } else {
                new
            }
        }
        None => live(k),
    };
    let mut out = vec![];
    let keyed: std::collections::HashSet<i32> = avl.iter().map(|d| d.other).collect();
    for &k in a.map(|a| a.rows.as_slice()).unwrap_or_default() {
        if !keyed.contains(&k) && set(k, false) != set(k, true) {
            out.push(crate::lineshift::row_dup_note(k as u64));
        }
    }
    for d in avl {
        if d.this == 0 || d.other == 0 || set(d.this, false) != set(d.other, true) {
            out.push(d.dup_note());
        }
    }
    out
}

/// The convergence's part of the jump: the words to put into every kept
/// state of the old run, and the `avl` entries into every kept record.
#[derive(Clone, Debug, Default)]
pub struct Jump {
    pub words: Vec<(usize, u64)>,
    pub avl: Vec<crate::pdftex::avlstuff::KeyDiff>,
    /// The words for each later stretch of kept states whose pool is
    /// another run's, from its first checkpoint on (`translate_at`).
    pub segs: Vec<(crate::arena::CheckpointId, Vec<(usize, u64)>)>,
}

const DEST: i32 = crate::generated::consts::obj_type_dest;
const STRUCT_DEST: i32 = crate::generated::consts::obj_type_struct_dest;
const PAGE: i32 = crate::generated::consts::obj_type_page;
const PAGES: i32 = crate::generated::consts::obj_type_pages;

/// OBJ-RENUMBER.md §3 items 2 and 3 for the words set aside (`aside`, from
/// the comparison of the live state with an old checkpoint) and every
/// differing `obj_tab` word's old value (`obj_old`: offset to value):
/// every row put in is a page, a pages node, an unchained object or a
/// destination whose `obj_dest_ptr` is dead in both states; and every
/// object list is the same sequence of rows in both once those rows are
/// left out.
pub fn check(
    g: &Globals,
    aside: &[WordDiff],
    obj_old: &HashMap<usize, u64>,
) -> Result<Aside, String> {
    let mut rows: Vec<i32> = aside
        .iter()
        .filter_map(|w| row_word(g, w).map(|(r, _)| r as i32))
        .collect();
    rows.sort_unstable();
    rows.dedup();
    let base = g
        .arena
        .regions
        .iter()
        .find(|r| r.name == "obj_tab")
        .ok_or("no obj_tab region")?
        .off;
    let live = g.arena.bytes();
    let n = g.obj_tab.len();
    let row = |k: i32, old: bool| -> obj_entry {
        let k = k as usize;
        if k >= n {
            return obj_entry::default();
        }
        let at = base + k * ROW;
        let mut b = [0u8; ROW];
        b.copy_from_slice(&live[at..at + ROW]);
        if old {
            for j in 0..3 {
                if let Some(v) = obj_old.get(&(at + j * 8)) {
                    b[j * 8..j * 8 + 8].copy_from_slice(&v.to_le_bytes());
                }
            }
        }
        // SAFETY: `obj_entry` is a generated plain-old-data record
        // (integers only), for which any bit pattern is a value.
        unsafe { std::ptr::read_unaligned(b.as_ptr() as *const obj_entry) }
    };
    let put = |k: i32| rows.binary_search(&k).is_ok();
    // each row's type in each state (0: in no list)
    let mut ty: HashMap<(i32, bool), i32> = HashMap::new();
    for t in 1..=crate::generated::consts::pdf_objtype_max {
        let head = g.head_tab[(t - 1) as usize];
        let mut seq: [Vec<i32>; 2] = [vec![], vec![]];
        for (s, old) in [(0, false), (1, true)] {
            let mut k = head;
            let mut steps = 0usize;
            while k != 0 {
                steps += 1;
                if steps > n + 1 {
                    return Err(format!("the object list of type {t} does not end"));
                }
                if put(k) {
                    ty.insert((k, old), t);
                } else {
                    seq[s].push(k);
                }
                k = row(k, old).int1;
            }
        }
        if seq[0] != seq[1] {
            return Err(format!(
                "the object lists of type {t} differ outside the renumbered rows"
            ));
        }
    }
    for &k in &rows {
        for old in [false, true] {
            let t = ty.get(&(k, old)).copied().unwrap_or(0);
            let e = row(k, old);
            let ok = match t {
                0 | PAGE | PAGES => true,
                // obj_dest_ptr null, or the destination written: then only
                // its being non-null is read (`pdf_fix_dest`)
                DEST | STRUCT_DEST => e.int4 == 0 || e.int2 > -1,
                _ => false,
            };
            if !ok {
                return Err(format!(
                    "renumbered object {k} is of type {t} in the {} run",
                    if old { "old" } else { "new" }
                ));
            }
        }
    }
    let mut words: Vec<(usize, u64)> = aside.iter().map(|w| (w.off, w.new)).collect();
    // A named row can be here for its position or its stream index alone,
    // its `obj_info` the same number in both states. Under the strings rule
    // that number may name another text in each pool, and the walk, which
    // finds such a row elsewhere (`add_renamed`), leaves the rows put in
    // out: so its name always goes in, translated. Left as it was, the row
    // kept another destination's name, which the next jump's `translate`
    // read as that object's string and wrote over a third one's.
    for &k in &rows {
        let at = base + k as usize * ROW + INFO_AT;
        let e = row(k, false);
        if e.int0 < 0 && !words.iter().any(|w| w.0 == at) {
            words.push((at, e.int0 as u32 as u64 | (e.int1 as u32 as u64) << 32));
        }
    }
    Ok(Aside {
        words,
        ty_new: rows
            .iter()
            .map(|&k| (k, ty.get(&(k, false)).copied().unwrap_or(0)))
            .collect(),
        old_first: rows
            .iter()
            .map(|&k| {
                let e = row(k, true);
                (k, e.int0 as u32 as u64 | (e.int1 as u32 as u64) << 32)
            })
            .collect(),
        dest_set: rows
            .iter()
            .map(|&k| (k, (row(k, false).int4 != 0, row(k, true).int4 != 0)))
            .collect(),
        rows,
    })
}

/// A note in a checkpoint's record (`lineshift::Rec::objs`) that touches
/// every name: the first old-run checkpoint after a jump that compared string
/// pools that differ (#2851's strings rule). The states before it number the
/// strings as one run did, the states from it on as another; a name put in
/// (`translate`) holds the first's numbers.
pub const POOL_BREAK: u64 = u64::MAX;

impl Aside {
    /// Whether a word put in holds a string number: a named row's
    /// `obj_info` or a `dest_names` entry.
    pub fn puts_names(&self, g: &Globals) -> bool {
        let base = |name: &str| {
            g.arena
                .regions
                .iter()
                .find(|r| r.name == name)
                .map(|r| r.off)
        };
        let (obj, dest) = (
            base("obj_tab").unwrap_or(usize::MAX),
            base("dest_names").unwrap_or(usize::MAX),
        );
        let dest_end = dest.saturating_add(g.dest_names.len() * 8);
        self.words.iter().any(|&(off, v)| {
            (off >= dest && off < dest_end)
                || (off >= obj && (off - obj) % ROW == INFO_AT && (v as u32 as i32) < 0)
        })
    }
}

/// Rows and `dest_names` entries the structural walk found renamed
/// (`crate::iso::Renamed`: equal words, but each pool has another text
/// under the name's string number) join R: the jump puts their words in,
/// translated (`translate`), and the old run must not touch the rows later
/// (`first_touch`). A renamed row is in the same list in both states (the
/// walk found it at the same place), so the lists outside R stay equal.
pub fn add_renamed(
    g: &Globals,
    a: &mut Aside,
    renamed: &crate::iso::Renamed,
) -> Result<(), String> {
    let base = |name: &str| {
        g.arena
            .regions
            .iter()
            .find(|r| r.name == name)
            .map(|r| r.off)
            .ok_or_else(|| format!("no {name} region"))
    };
    let tab = g.obj_tab.raw();
    for &(k, t) in &renamed.rows {
        let e = tab.get(k as usize).copied().unwrap_or_default();
        let ok = match t {
            PAGE | PAGES => true,
            DEST | STRUCT_DEST => e.int4 == 0 || e.int2 > -1,
            _ => false,
        };
        if !ok {
            return Err(format!("renamed object {k} is of type {t}"));
        }
        if let Err(at) = a.rows.binary_search(&k) {
            a.rows.insert(at, k);
        }
        let first = e.int0 as u32 as u64 | (e.int1 as u32 as u64) << 32;
        a.ty_new.insert(k, t);
        a.old_first.insert(k, first);
        a.words
            .push((base("obj_tab")? + k as usize * ROW + INFO_AT, first));
    }
    if !renamed.entries.is_empty() {
        let dest = base("dest_names")?;
        let size = std::mem::size_of::<crate::generated::types::dest_name_entry>();
        let live = g.arena.bytes();
        for &k in &renamed.entries {
            let at = dest + k * size;
            for j in (0..size).step_by(8) {
                let mut b = [0u8; 8];
                b.copy_from_slice(&live[at + j..at + j + 8]);
                a.words.push((at + j, u64::from_le_bytes(b)));
            }
        }
    }
    Ok(())
}

/// Where a row's `obj_offset` word starts.
const OFFSET_AT: usize = std::mem::offset_of!(obj_entry, int2);

/// The `obj_offset` words of rows in R that the test left to the position
/// corrections (`incr::position_only`: an offset in the file in both runs).
/// A renumbered row's offset is another object's, so it goes in with the
/// rest of the row.
pub fn take_positions(g: &Globals, a: &mut Aside, pos: &[WordDiff]) {
    for w in pos {
        if let Some((k, _)) = row_word(g, w) {
            if a.rows.binary_search(&(k as i32)).is_ok() && !a.words.iter().any(|x| x.0 == w.off) {
                a.words.push((w.off, w.new));
            }
        }
    }
}

/// The `obj_offset` words among `words`. The jump makes them position
/// overrides of its correction step (`incr::Step`): a checkpoint that
/// outlived an earlier convergence holds an override of the word (the
/// earlier new run's position), which its restore writes after the words
/// put in; the last override of a word wins, and later convergences shift
/// it as they shift every position.
pub fn offset_words(g: &Globals, words: &[(usize, u64)]) -> Vec<(usize, u64)> {
    let Some(base) = g
        .arena
        .regions
        .iter()
        .find(|r| r.name == "obj_tab")
        .map(|r| r.off)
    else {
        return vec![];
    };
    let end = base + g.obj_tab.len() * ROW;
    words
        .iter()
        .copied()
        .filter(|&(off, _)| off >= base && off < end && (off - base) % ROW == OFFSET_AT)
        .collect()
}

/// RECONVERGE (`Session::after_run`): the position overrides `over` but
/// those of the rows the jump's `words` put in. The old run's states after
/// a barrier keep those rows as it wrote them; the other objects the new
/// run wrote before converging lie where it wrote them in every later state.
pub fn overrides_outside(
    g: &Globals,
    words: &[(usize, u64)],
    over: &[(usize, u64)],
) -> Vec<(usize, u64)> {
    let Some(base) = g
        .arena
        .regions
        .iter()
        .find(|r| r.name == "obj_tab")
        .map(|r| r.off)
    else {
        return over.to_vec();
    };
    let end = base + g.obj_tab.len() * ROW;
    let row = |off: usize| (off >= base && off < end).then(|| (off - base) / ROW);
    let rows: std::collections::HashSet<usize> = words.iter().filter_map(|w| row(w.0)).collect();
    over.iter()
        .copied()
        .filter(|w| row(w.0).is_none_or(|r| !rows.contains(&r)))
        .collect()
}

/// OBJ-RENUMBER.md §3 item 4: the words to put in, with every name (a named
/// object's `obj_info`, minus a string number, and a `dest_names` entry's
/// `objname`) as the old state's string of the same text. The two string
/// pools may number the same texts differently (#2851's strings rule); the
/// old state's `avl` (`old_avl`) finds the old object of each name, whose
/// `obj_info` holds the old string. A name the old state lacks fails.
pub fn translate(
    g: &Globals,
    a: &Aside,
    old_avl: &crate::pdftex::avlstuff::State,
) -> Result<Vec<(usize, u64)>, String> {
    translate_with(g, a, old_avl, &|y| {
        Ok(match a.old_first.get(&y) {
            Some(&w) => w as u32 as i32,
            None => g.obj_tab.raw().get(y as usize).map_or(0, |e| e.int0),
        })
    })
}

/// OBJ-RENUMBER.md §10.5: [`translate`] for the stretch of the old run's
/// kept states that begins at its checkpoint `at`, after a pool boundary
/// (`POOL_BREAK` in `at`'s record): those states are another run's, whose
/// string pool numbers the names otherwise. Each name is that stretch's
/// string of the same text, read from the state at `at`: the object its
/// `avl` finds for the text, and that object's `obj_info` there.
pub fn translate_at(
    g: &Globals,
    a: &Aside,
    at: crate::arena::CheckpointId,
) -> Result<Vec<(usize, u64)>, String> {
    use crate::arena::CHUNK_BYTES;
    let rec = g
        .pending_record(at)
        .ok_or_else(|| format!("no record of checkpoint {at}"))?;
    let obj_base = g
        .arena
        .regions
        .iter()
        .find(|r| r.name == "obj_tab")
        .map(|r| r.off)
        .ok_or("no obj_tab region")?;
    let chunks: std::cell::RefCell<HashMap<u32, Vec<u64>>> = Default::default();
    let int0_of = |y: i32| -> Result<i32, String> {
        let off = obj_base + y.max(0) as usize * ROW + INFO_AT;
        let c = (off / CHUNK_BYTES) as u32;
        if !chunks.borrow().contains_key(&c) {
            let m = g
                .pending_old_chunks(at, &[c], &mut || false)?
                .ok_or("stopped")?;
            chunks.borrow_mut().extend(m);
        }
        let b = chunks.borrow();
        let w = b
            .get(&c)
            .and_then(|v| v.get((off % CHUNK_BYTES) / 8))
            .ok_or_else(|| format!("no chunk {c} at checkpoint {at}"))?;
        Ok(*w as u32 as i32)
    };
    translate_with(g, a, &rec.cstate.avl, &int0_of)
}

/// [`translate`] with the old state's `obj_info` of an object given by
/// `int0_of`.
fn translate_with(
    g: &Globals,
    a: &Aside,
    old_avl: &crate::pdftex::avlstuff::State,
    int0_of: &dyn Fn(i32) -> Result<i32, String>,
) -> Result<Vec<(usize, u64)>, String> {
    let base = |name: &str| {
        g.arena
            .regions
            .iter()
            .find(|r| r.name == name)
            .map(|r| r.off)
            .ok_or_else(|| format!("no {name} region"))
    };
    let (obj_base, dest_base) = (base("obj_tab")?, base("dest_names").unwrap_or(usize::MAX));
    let old_string = |t: i32, s: i32| -> Result<i32, String> {
        let text = g.str_bytes(s);
        let y = old_avl.find_name(t, &text).ok_or_else(|| {
            format!(
                "the old run has no object of type {t} named {:?}",
                String::from_utf8_lossy(&text)
            )
        })?;
        let int0 = int0_of(y)?;
        if int0 >= 0 {
            return Err(format!("the old run's object {y} has no name"));
        }
        Ok(-int0)
    };
    let mut out = Vec::with_capacity(a.words.len());
    for &(off, v) in &a.words {
        let lo = v as u32 as i32;
        let hi = v & !0xffff_ffff;
        let v = if off >= obj_base
            && off < obj_base + g.obj_tab.len() * ROW
            && (off - obj_base) % ROW == INFO_AT
        {
            let k = ((off - obj_base) / ROW) as i32;
            match a.ty_new.get(&k) {
                Some(&t) if lo < 0 && t != 0 => hi | (-old_string(t, -lo)?) as u32 as u64,
                _ if lo < 0 => return Err(format!("named object {k} in no list")),
                _ => v,
            }
        } else if off >= dest_base && (off - dest_base) % 8 == 0 && lo > 0 {
            hi | old_string(DEST, lo)? as u32 as u64
        } else {
            v
        };
        out.push((off, v));
    }
    Ok(out)
}

/// OBJ-RENUMBER.md §3 item 5: the place, among `recs` (the old run's
/// checkpoints' line records in the order it took them), of the first
/// after position `at` whose interval touches a row in `rows` or looks up
/// a key whose note is in `keys` (sorted). `None`: none does.
pub fn first_touch(
    recs: &[(crate::arena::CheckpointId, crate::lineshift::Rec)],
    at: usize,
    rows: &[i32],
    keys: &[u64],
) -> Option<usize> {
    recs.iter()
        .enumerate()
        .skip(at + 1)
        .find(|(_, (_, r))| {
            rows.iter()
                .any(|&k| r.objs.binary_search(&(k as u64)).is_ok())
                || keys.iter().any(|h| r.objs.binary_search(h).is_ok())
        })
        .map(|(i, _)| i)
}
