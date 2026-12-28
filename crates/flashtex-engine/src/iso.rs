//! Whether two engine states are the same up to where dynamic memory put
//! things (DESIGN.md §5.3: an address-independent comparison).
//!
//! The convergence test (`crate::incr`) compares the live state N with an
//! old run's checkpoint O. Where both runs allocated the same nodes at the
//! same places, the word spaces are equal but for free cells; where an edit
//! made the new run allocate differently (a paragraph with one more
//! character), every later node sits elsewhere and the comparison has to
//! relabel. [`Iso::check`] does that: it walks everything reachable from the
//! engine's roots in both states at once -- `eqtb`, the save stack parsed as
//! `show_save_groups` parses it, the semantic nest, the input stack, the
//! marks, the page builder's lists, the alignment and conditional stacks,
//! e-TeX's sparse arrays, pdfTeX's pending objects and lists -- pairing each
//! node of O with the node of N in the same place of the structure
//! (a bijection: a node is paired once), comparing every data field exactly
//! and following every pointer field. It then requires that every word that
//! differs between the two spaces lies in a node the walk compared (or in a
//! cell free in both), and that every pointer into the middle of a
//! structure (list tails, `loc`, `best_page_break`) points at paired nodes.
//!
//! The node formats are pdftex.web's, section by section: `flush_node_list`
//! and `copy_node_list` (§202, §206) list what every node type owns; the
//! whatsits are pdfTeX's (`Wipe out the whatsit node`); the roots are the
//! globals that hold pointers between two commands. [`Iso::walk_one`] walks
//! one state and says which allocated cells no root reaches: the test that
//! the root set is complete (`flashtex-host iserve` command `checkmem`).

use crate::arena::{ChunkDiff, CHUNK_BYTES, CHUNK_SHIFT};
use crate::generated::types::{in_state_record, list_state_record, obj_entry};
use crate::generated::Globals;
use crate::statediff::ScalarSlot;
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Constants of this build (tex.web values with web2c's sizes). The eqtb
// region boundaries are literals in the generated `show_eqtb`; a unit test
// checks them there.
// ---------------------------------------------------------------------------

const NULL: i32 = 0;
const MEM_BOT: i32 = 0;
const MEM_TOP: i32 = crate::generated::consts::mem_max;
const LO_MEM_STAT_MAX: i32 = 19; // fil_neg_glue + glue_spec_size - 1

// node sizes with SyncTeX's two words (changes/synctex.ch)
const SYNCTEX_FIELD_SIZE: i32 = 2;
// changes/lineshift.ch's `ls_cond_size`: conditionals whose line's file is
// known
const LS_COND_SIZE: i32 = 1000;
const BOX_NODE_SIZE: i32 = crate::generated::consts::box_node_size;
const RULE_NODE_SIZE: i32 = crate::generated::consts::rule_node_size;
const MEDIUM_NODE_SIZE: i32 = crate::generated::consts::medium_node_size;
const EMPTY_FLAG: i32 = 268_435_455;

thread_local! {
    /// `align_by_words`: the alignment preamble is compared by its words.
    static ALIGN_BY_WORDS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// `with_dormant`: the dormant input level (-1: none).
    static DORMANT: std::cell::Cell<i32> = const { std::cell::Cell::new(-1) };
    /// OBJ-RENUMBER (`crate::objrows`): `obj_tab` rows the comparison
    /// leaves out of the object lists (sorted): the convergence puts the
    /// new run's rows in (`with_renumber`).
    static SKIP_ROWS: std::cell::RefCell<Vec<i32>> = const { std::cell::RefCell::new(Vec::new()) };
    static RENUMBER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static RENAMED: std::cell::RefCell<Renamed> = std::cell::RefCell::new(Renamed::default());
    /// REG-SHIFT (`with_regshift`): the marked lists of each state by
    /// head, and what the walk found.
    static REGSHIFT: std::cell::RefCell<Option<RegShift>> = const { std::cell::RefCell::new(None) };
    static REGSHIFT_ON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The differing mem words the last `Iso::check` found only in dead
    /// cells (`garbage`).
    static DEAD_CELLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// `restricted`: the walk leaves out the `eqtb` entries in chunks
    /// neither state wrote (BOX-MEMO's full-state verifier).
    static RESTRICTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// `toks_scope`: the convergence test's walks may leave out macro
    /// bodies (`toks_first`).
    static TOKS_SCOPE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// `toks_first`'s first walk: leave the macro bodies out
    /// (`Iso::toks_only`); `TOKS_RETRY`: the last `check` did, and did not
    /// hold for want of them (`toks_failed`).
    static TOKS_LEFT_OUT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// AUX-SHIFT (`with_exempt`): `eqtb` entries the walk does not pair,
    /// whose macro bodies it covers in each state on its own.
    static EXEMPT: std::cell::RefCell<std::collections::HashSet<i32>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
    static TOKS_RETRY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The differing mem words the last successful `Iso::check` accepted only
/// because they lie in dead cells (0: none; `garbage`).
pub fn last_dead_cells() -> usize {
    DEAD_CELLS.with(|c| c.get())
}

/// The dead-cell rule (`garbage`) is on unless `FLASHTEX_NO_DEAD_CELLS` is
/// set (an A/B switch for the convergence tests).
pub fn dead_cells_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("FLASHTEX_NO_DEAD_CELLS").is_none())
}

/// The dead cells of one state (INFDESC-883): the allocated cells (neither
/// free nor reached by the walk, `cov`) that nothing can read again.
///
/// TeX leaks memory: pdfTeX discards some node lists without freeing them
/// (on *Infinite Descent* about 7,000 cells over a run with its `.aux`,
/// end-of-line `\rightskip` glue among them), and such a cell is never
/// read again: TeX reaches `mem` only through pointers from its roots, and
/// a leaked cell is on no free list. After an edit the restarted run
/// allocates at other addresses than the old run, so a cell it leaks later
/// differs from the old run's word there, which the walk cannot explain:
/// without this rule every later convergence test failed and the run
/// typeset the document to its end.
///
/// The walk's root model is complete (`Iso::roots`); this guards against a
/// root it lacks anyway. A cell is dead only if no word outside what the
/// walk interprets points into it, directly or through other unreached
/// cells: every unreached cell such a word points at is live, as are the
/// unreached cells after it up to the largest node's size (`NODE_SPAN`: a
/// node's later words hold pointers too), and so is everything a live
/// unreached cell's words point at, to a fixed point. The words scanned are
/// every array the walk does not interpret (`walked_region`)
/// that may hold a pointer by pdftex.web's types and uses (`plain_data`
/// lists those that cannot: strings, font, hyphenation and line-breaking
/// tables, buffers, `eqtb`'s integers and dimensions, object numbers, the
/// intrinsics' bookkeeping, stacks used within one command); a
/// stray integer equal to such an address makes the cells live, so the
/// rule errs only on the side of failing a test. The remaining trust is
/// the walk's own node model: a reached node's pointer fields are followed.
/// `FLASHTEX_DEAD_CELLS_VERIFY` checks the rule against live runs.
///
/// `stop` is asked every [`GARBAGE_STOP_EVERY`] cells or words scanned (two
/// scans of the whole of `mem` and of every region the walk does not
/// interpret, a third of a convergence test's time at *Infinite Descent*
/// x2's late page, which newer work waited for: lane TYPING-50MS); `None`
/// when it said to stop. The scans read and change nothing else.
fn garbage<S: Space>(
    regions: &[crate::arena::RegionInfo],
    s: &St<'_, S>,
    cov: &[u64],
    free: &[u64],
    why_p: Option<i32>,
    stop: &mut dyn FnMut() -> bool,
) -> Option<Vec<u64>> {
    // (`n` more cells or words scanned)
    let mut ticks = 0usize;
    let mut tick = |stop: &mut dyn FnMut() -> bool, n: usize| {
        ticks += n;
        if ticks < GARBAGE_STOP_EVERY {
            return false;
        }
        ticks = 0;
        stop()
    };
    let words = (MEM_TOP as usize + 64) / 64 + 1;
    let mut unr = vec![0u64; words];
    let (lo_max, hi_min, end) = (s.sc("lo_mem_max"), s.sc("hi_mem_min"), s.sc("mem_end"));
    let in_range = |p: i32| (MEM_BOT..=lo_max).contains(&p) || (hi_min..=end).contains(&p);
    // (the allocated cells neither reached nor free: 64 at a time)
    let mut any = false;
    for (a, b) in [
        (MEM_BOT, lo_max.min(MEM_TOP)),
        (hi_min.max(0), end.min(MEM_TOP)),
    ] {
        if a > b {
            continue;
        }
        let (a, b) = (a as usize, b as usize);
        for w in a >> 6..=b >> 6 {
            if tick(stop, 64) {
                return None;
            }
            let lo = if w == a >> 6 { a & 63 } else { 0 };
            let hi = if w == b >> 6 { b & 63 } else { 63 };
            let u = !(cov[w] | free[w]) & (u64::MAX >> (63 - hi)) & (u64::MAX << lo);
            unr[w] |= u;
            any |= u != 0;
        }
    }
    if !any {
        return Some(unr);
    }
    let is_unr = |p: i32| in_range(p) && (MEM_BOT..=MEM_TOP).contains(&p) && bit(&unr, p);
    // the unreached cells words outside the walk point at
    let mut live = vec![0u64; words];
    // (cell, how many cells after it are still the node's)
    let mut todo: Vec<(i32, i32)> = vec![];
    // (`why_p`: say why that cell is live)
    let mut parent: HashMap<i32, (i32, String)> = HashMap::new();
    let mark = |p: i32,
                span: i32,
                from: i32,
                what: &dyn Fn() -> String,
                live: &mut Vec<u64>,
                todo: &mut Vec<(i32, i32)>,
                parent: &mut HashMap<i32, (i32, String)>| {
        if !bit(live, p) {
            set(live, p);
            todo.push((p, span));
            if why_p.is_some() {
                parent.insert(p, (from, what()));
            }
        }
    };
    for r in regions {
        // (the scalars: the walk's roots are pdftex.web's pointer globals,
        // `ROOT_SCALARS`, and those it holds dead, `DEAD_SCALARS`; the
        // others hold integers, and a counter equal to a cell's address,
        // `max_param_stack` = 79, made every cell after it live)
        if r.name == "mem" || r.name == "(scalars)" || walked_region(r.name) || plain_data(r.name) {
            continue;
        }
        let end = scanned_bytes(r, s);
        if end < r.bytes && is_unr(0) {
            // (the zeros past the scanned part, as a word-by-word scan of
            // them would mark them)
            mark(
                0,
                NODE_SPAN,
                -1,
                &|| format!("{}+zeros", r.name),
                &mut live,
                &mut todo,
                &mut parent,
            );
        }
        // (an element of the region at byte `rel` holding `v`)
        let mut hit = |rel: usize, v: i32, live: &mut Vec<u64>, todo: &mut Vec<(i32, i32)>| {
            if is_unr(v) {
                let what = || {
                    format!(
                        "{}[{}]+{}",
                        r.name,
                        rel / r.elem.max(1),
                        rel % r.elem.max(1)
                    )
                };
                mark(v, NODE_SPAN, -1, &what, live, todo, &mut parent);
            }
        };
        if r.off & 7 == 0 {
            // (8 bytes at a time, as two 4-byte elements in their order;
            // a zero word is two zeros, which mark cell 0 if it is
            // unreached, and nothing once it is live: then the batch reads
            // the nonzero words only)
            // (in batches, `stop` asked before each)
            let zero = is_unr(0);
            let n = end / 8;
            let mut at = 0;
            while at < n {
                let m = (n - at).min(GARBAGE_STOP_EVERY / 2);
                if tick(stop, 2 * m) {
                    return None;
                }
                let mut each =
                    |i: usize, w: u64, live: &mut Vec<u64>, todo: &mut Vec<(i32, i32)>| {
                        let rel = (at + i) * 8;
                        hit(rel, w as u32 as i32, live, todo);
                        hit(rel + 4, (w >> 32) as u32 as i32, live, todo);
                    };
                if zero && !bit(&live, 0) {
                    s.sp.for_words(r.off + at * 8, m, |i, w| each(i, w, &mut live, &mut todo));
                } else {
                    s.sp.for_nonzero_words(r.off + at * 8, m, |i, w| {
                        each(i, w, &mut live, &mut todo)
                    });
                }
                at += m;
            }
            if end - n * 8 >= 4 {
                let w = s.sp.word(r.off + n * 8);
                hit(n * 8, w as u32 as i32, &mut live, &mut todo);
            }
        } else {
            let mut k = 0;
            while k + 4 <= end {
                if tick(stop, 1) {
                    return None;
                }
                let off = r.off + k;
                let w = s.sp.word(off & !7);
                hit(
                    k,
                    (w >> ((off & 7) * 8)) as u32 as i32,
                    &mut live,
                    &mut todo,
                );
                k += 4;
            }
        }
    }
    // to a fixed point: the rest of a live cell's node, and what its words
    // point at (both halves; a one-word node's info half is a token or a
    // character, not a pointer)
    while let Some((p, span)) = todo.pop() {
        if tick(stop, 1) {
            return None;
        }
        if span > 1 && p < hi_min && p < MEM_TOP && is_unr(p + 1) {
            mark(
                p + 1,
                span - 1,
                p,
                &|| "next".into(),
                &mut live,
                &mut todo,
                &mut parent,
            );
        }
        let w = s.mem(p);
        let (rh, lh) = (w as u32 as i32, (w >> 32) as u32 as i32);
        if is_unr(rh) {
            mark(
                rh,
                NODE_SPAN,
                p,
                &|| "rh".into(),
                &mut live,
                &mut todo,
                &mut parent,
            );
        }
        if p < hi_min && is_unr(lh) {
            mark(
                lh,
                NODE_SPAN,
                p,
                &|| "lh".into(),
                &mut live,
                &mut todo,
                &mut parent,
            );
        }
    }
    if let Some(q) = why_p {
        if bit(&unr, q) {
            let mut chain = vec![];
            let mut c = q;
            let mut steps = 0;
            while let Some((from, what)) = parent.get(&c) {
                chain.push(format!("{c}<-{what}"));
                steps += 1;
                if *from < 0 || steps > 100_000 {
                    break;
                }
                c = *from;
            }
            let n = chain.len();
            let short: Vec<&String> = chain
                .iter()
                .take(4)
                .chain(chain.iter().skip(n.saturating_sub(6)))
                .collect();
            eprintln!(
                "cell {q}: {} ({n} steps): {short:?}",
                if bit(&live, q) { "live" } else { "dead" }
            );
        } else {
            eprintln!("cell {q}: not unreached in this state");
        }
    }
    for (u, l) in unr.iter_mut().zip(&live) {
        *u &= !l;
    }
    Some(unr)
}

/// How many cells or words `garbage` scans between two questions to its
/// `stop` (a question is an atomic load and a lock in the host).
const GARBAGE_STOP_EVERY: usize = 1 << 16;

/// How much of region `r` `garbage` scans word by word: all of it but
/// `pdf_mem` past `pdf_mem_ptr`, which holds only zeros.
///
/// `pdf_mem` (pdftex.web §675) is 10 M words, of which *Infinite Descent*
/// x2 uses 16, and scanning it whole was 40 MB of each dead-cell pass, ~9 of
/// its ~13 ms there (two passes a keystroke on that book's late pages). Its words
/// past `pdf_mem_ptr` are zeros in every state the engine reaches:
/// `pdf_get_mem` is the only allocation and only moves `pdf_mem_ptr` up,
/// every write is into a block it returned (below `pdf_mem_ptr`), the
/// format's undump writes only `pdf_mem[1..pdf_mem_ptr)`, the region
/// starts zeroed, and a restore or a convergence jump puts back a state the
/// run had, with its own `pdf_mem_ptr`. Zeros mark nothing but cell 0, and
/// the caller marks that when the scan stops short. A space without the
/// scalar (the unit tests') is scanned whole. With
/// `FLASHTEX_DEAD_CELLS_VERIFY` the rest is read and checked.
fn scanned_bytes<S: Space>(r: &crate::arena::RegionInfo, s: &St<'_, S>) -> usize {
    if r.name != "pdf_mem" || !s.l.scalars.contains_key("pdf_mem_ptr") {
        return r.bytes;
    }
    let end = (s.sc("pdf_mem_ptr").max(0) as usize)
        .saturating_mul(r.elem.max(1))
        .min(r.bytes);
    if dead_cells_verify() {
        let mut k = end & !7;
        while k + 8 <= r.bytes {
            let w = s.sp.word(r.off + k);
            let w = if k < end { w >> ((end - k) * 8) } else { w };
            assert!(
                w == 0,
                "FLASHTEX_DEAD_CELLS_VERIFY: pdf_mem holds {w:#x} at byte {k}, past pdf_mem_ptr's {end}"
            );
            k += 8;
        }
    }
    end
}

fn dead_cells_verify() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("FLASHTEX_DEAD_CELLS_VERIFY").is_some())
}

/// The most words a node takes (pdfTeX's largest, a `\pdfstartlink` or
/// `\pdfannot` whatsit, with SyncTeX's two): a pointer into an unreached
/// node makes that many cells from it live.
const NODE_SPAN: i32 = 16;

/// The regions `Iso` interprets (`incr::iso_covers`): a pointer there is
/// followed by the walk.
fn walked_region(name: &str) -> bool {
    matches!(
        name,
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
            | "pdf_link_stack"
            | "intr_data"
            | "dl_side"
    )
}

/// Regions that hold no pointer into `mem` (pdftex.web's types and uses):
/// characters and strings, font, hyphenation and line-breaking tables,
/// buffers, file and line bookkeeping, object numbers and offsets (the one
/// `obj_tab` word that holds a pointer, `obj_aux`, is walked), and `eqtb`
/// (regions 1 to 4 and the `hash_extra` control sequences are walked by
/// eq_type; regions 5 and 6 hold integers and dimensions).
fn plain_data(name: &str) -> bool {
    name.starts_with("pdf_font_")
        || name.starts_with("trie")
        || name.starts_with("font_")
        || name.starts_with("vf_")
        || name.starts_with("ls_")
        || matches!(
            name,
            "eqtb"
            | "xeq_level"
            | "obj_tab"
            | "head_tab"
            | "dest_names"
            | "pdf_char_used"
            | "pdf_os_objnum"
            | "pdf_os_objoff"
            | "char_base"
            | "width_base"
            | "height_base"
            | "depth_base"
            | "italic_base"
            | "lig_kern_base"
            | "kern_base"
            | "exten_base"
            | "param_base"
            | "bchar_label"
            | "hyphen_char"
            | "skew_char"
            | "hyph_word"
            | "hc"
            | "hu"
            | "hyf"
            | "dig"
            | "ten_pow"
            | "two_to_the"
            | "randoms"
            | "spec_log"
            | "read_open"
            | "write_open"
            | "eof_seen"
            | "line_stack"
            | "grp_stack"
            | "help_line"
            | "full_source_filename_stack"
            | "op_start"
            | "active_width"
            | "cur_active_width"
            | "background"
            | "break_width"
            | "prev_active_width"
            | "minimal_demerits"
            | "best_place"
            | "best_pl_line"
            | "best_pl_glue"
            | "best_pl_short"
            | "disc_width"
            | "fill_width"
            | "page_so_far"
            | "total_stretch"
            | "total_shrink"
            | "pstack"
            | "rs_seen"
            | "bm_cand"
            // the intrinsics' bookkeeping (`Iso::intrinsics`: no pointers
            // there but the recording's `tail`, scratch that `cur_list`
            // holds too)
            | "intr_state"
            | "intr_watch"
            | "intr_cand"
            | "intr_seen"
            // pointers only within one command: `find_protchar_left` and
            // `_right` fill `hlist_stack` from level 0, a virtual font's
            // character `vf_stack`
            | "hlist_stack"
            | "vf_stack"
            | "xord"
            | "xchr"
            | "xprn"
            | "str_pool"
            | "str_start"
            | "font_info"
            | "trie_trl"
            | "trie_tro"
            | "trie_trc"
            | "trie"
            | "hyf_next"
            | "hyf_num"
            | "hyf_distance"
            | "buffer"
            | "pdf_op_buf"
            | "pdf_os_buf"
            | "trick_buf"
            | "dvi_buf"
            | "hash"
            | "prim"
        )
}

/// What the walk found renamed under OBJ-RENUMBER (`with_renumber`): rows
/// (and their types) and `dest_names` entries whose words are equal but
/// whose name, a string number, names another text in each pool.
#[derive(Clone, Debug, Default)]
pub struct Renamed {
    pub rows: Vec<(i32, i32)>,
    pub entries: Vec<usize>,
}

/// Run `f` under OBJ-RENUMBER (`crate::objrows`): the `obj_tab` rows `rows`
/// (sorted, the rows the jump puts in) are left out of the object lists'
/// walk, the `dest_names` entries whose words differ (all put in) are not
/// compared, and a named row or entry whose name's text differs is
/// collected (`Renamed`) for the jump to put in, not a difference.
pub(crate) fn with_renumber<R>(rows: &[i32], f: impl FnOnce() -> R) -> (R, Renamed) {
    SKIP_ROWS.with(|c| *c.borrow_mut() = rows.to_vec());
    RENUMBER.with(|c| c.set(true));
    RENAMED.with(|c| *c.borrow_mut() = Renamed::default());
    let r = f();
    RENUMBER.with(|c| c.set(false));
    SKIP_ROWS.with(|c| c.borrow_mut().clear());
    (r, RENAMED.with(|c| std::mem::take(&mut *c.borrow_mut())))
}

/// REG-SHIFT's part of the walk (`with_regshift`).
struct RegShift {
    o: std::collections::HashMap<i32, std::sync::Arc<crate::regshift::Taint>>,
    n: std::collections::HashMap<i32, std::sync::Arc<crate::regshift::Taint>>,
    found: crate::regshift::Found,
}

/// Run `f` under REG-SHIFT (`crate::regshift`): a sparse `\count`'s value
/// that differs is collected, not a difference, and so are the digits of a
/// mark (of the marked lists `o` of the old state and `n` of the new) where
/// the paired lists have the same marks. `crate::regshift::analyze` decides
/// whether what was found is a shift.
pub(crate) fn with_regshift<R>(
    o: &[std::sync::Arc<crate::regshift::Taint>],
    n: &[std::sync::Arc<crate::regshift::Taint>],
    f: impl FnOnce() -> R,
) -> (R, crate::regshift::Found) {
    REGSHIFT.with(|c| {
        *c.borrow_mut() = Some(RegShift {
            o: o.iter().map(|t| (t.head, t.clone())).collect(),
            n: n.iter().map(|t| (t.head, t.clone())).collect(),
            found: Default::default(),
        })
    });
    REGSHIFT_ON.with(|c| c.set(true));
    let r = f();
    REGSHIFT_ON.with(|c| c.set(false));
    let found = REGSHIFT
        .with(|c| c.borrow_mut().take())
        .map(|x| x.found)
        .unwrap_or_default();
    (r, found)
}

/// Run `f` with the `eqtb` entries `slots` left out of the pairing
/// (AUX-SHIFT, `crate::incr::Obs::test`, docs/design/engine-v2/AUX-SHIFT.md):
/// each is a macro in both states whose body no other reference holds (its
/// reference count null), and the walk covers the cells of each state's
/// body on its own (`Iso::exempt_entry`), so that the words they hold are
/// explained. The caller puts the new state's meanings into the old run's
/// states (`Session::defpatch`): with them the old state's entry is a new
/// list of the new state's tokens, which no other reference holds either.
/// An entry whose body another reference holds fails the walk.
pub(crate) fn with_exempt<R>(slots: &[i32], f: impl FnOnce() -> R) -> R {
    EXEMPT.with(|c| *c.borrow_mut() = slots.iter().copied().collect());
    let r = f();
    EXEMPT.with(|c| c.borrow_mut().clear());
    r
}

fn regshift_on() -> bool {
    REGSHIFT_ON.with(|c| c.get())
}

/// REG-SHIFT: forget what a walk found, before another walk of the same
/// states (`toks_first`'s full walk after the one without the bodies: the
/// second walk finds every register and mark again, and a register found
/// twice is refused, `regshift::analyze`).
fn regshift_forget() {
    REGSHIFT.with(|c| {
        if let Some(c) = c.borrow_mut().as_mut() {
            c.found = Default::default();
        }
    });
}

/// REG-SHIFT: whether the token list at `p` is marked in either state.
/// `toks_first`'s walk does not leave such a body out: a jump that put a
/// shift into the old run's states up to a barrier and no further
/// (RECONVERGE, `incr::Session::reconverge_from`) leaves a list made before
/// it with other digits in the new run's state than in the old run's later
/// ones, in cells after its first, which only the full walk of the body
/// compares (and pairs, for `regshift::analyze`).
fn marked_head(p: i32) -> bool {
    regshift_on()
        && REGSHIFT.with(|c| {
            c.borrow()
                .as_ref()
                .is_some_and(|c| c.o.contains_key(&p) || c.n.contains_key(&p))
        })
}

/// Whether token `t` is a decimal digit (`other_char`).
fn digit_tok(t: i32) -> bool {
    (0x0c30..=0x0c39).contains(&t)
}

fn skipped_row(k: i32) -> bool {
    SKIP_ROWS.with(|c| c.borrow().binary_search(&k).is_ok())
}

fn renumbering() -> bool {
    RENUMBER.with(|c| c.get())
}

/// Run `f` with input level `j`'s `limit`, and the stale `limit`s of the
/// token lists above it other than macros', left out of the comparison
/// (READ-TRACK, `crate::dormant`: the test of a dormant line).
pub(crate) fn with_dormant<R>(j: i32, f: impl FnOnce() -> R) -> R {
    DORMANT.with(|c| c.set(j));
    let r = f();
    DORMANT.with(|c| c.set(-1));
    r
}

/// Run `f` with the walk *restricted* (BOX-MEMO's full-state verifier,
/// `incr::same_state`). Both states come from one state C (the call's
/// admission point), so a chunk neither path wrote since C holds the same
/// words in both, and C's: an `eqtb` entry there is the same in both, and
/// so is the structure it reaches, but for words some path wrote, each of
/// which is in the differing words the walk must explain (`bad_mem`). The
/// restricted walk leaves those entries out (on beamer-polish their macro
/// bodies were 99 % of the walk: 770 k cells a call, of 3 k elsewhere). It
/// can only conclude "the same" when the full walk would:
///
/// * a differing word in a structure left out is reached in both states
///   only through what the walk compares; reached nowhere, it is
///   unexplained and the walk fails (`check`'s `bad_mem`);
/// * reached, it is a node at the same address in both states (the path to
///   it from the left-out entry is words neither path wrote): the walk
///   pairs it with itself, and compares it and what follows it as the full
///   walk does from there; a node paired with another address that lies in
///   a chunk neither state wrote (a node of C, which the full walk pairs
///   with itself through its own entry), or that a left-out entry points at
///   (a shared structure's first node, `left_out_heads`), is a conflict
///   (`pair`). Only entries whose structure is shared through its first
///   node alone are left out: a macro's or token register's list, a glue
///   specification, a shape. A box register is walked wherever it lies: a
///   box's nodes point at shared structures (glue specifications, mark and
///   write lists) that other roots reach without passing through the box;
/// * every other root (the static heads, the page, the save, nest and
///   input stacks, the arrays, the scalars) is walked in full.
///
/// A restricted walk that fails is not a verdict: the caller runs the full
/// walk then (`incr::same_state`).
pub(crate) fn restricted<R>(f: impl FnOnce() -> R) -> R {
    RESTRICTED.with(|c| c.set(true));
    let r = f();
    RESTRICTED.with(|c| c.set(false));
    r
}

/// Whether the walk compares by words (`align_by_words`: BOX-MEMO's
/// verifier), where the strings rule is off.
pub(crate) fn by_words() -> bool {
    ALIGN_BY_WORDS.with(|c| c.get())
}

/// Run `f` with the alignment preamble compared by its words rather than
/// walked (BOX-MEMO's full-state verifier, `incr::same_state`; see `roots`).
pub(crate) fn align_by_words<R>(f: impl FnOnce() -> R) -> R {
    ALIGN_BY_WORDS.with(|c| c.set(true));
    let r = f();
    ALIGN_BY_WORDS.with(|c| c.set(false));
    r
}

/// Run `f`, a convergence test (`incr::Obs::test`), with its structural
/// comparisons made by `toks_first`.
pub(crate) fn toks_scope<R>(f: impl FnOnce() -> R) -> R {
    TOKS_SCOPE.with(|c| c.set(true));
    let r = f();
    TOKS_SCOPE.with(|c| c.set(false));
    r
}

/// A convergence test's structural comparison, `walk` (an [`Iso::check`]):
/// first with the macro bodies of the `eqtb` entries in chunks neither
/// state wrote left out (`Iso::toks_only`), then, if that walk does not
/// hold, in full. On *Infinite Descent* x2's late page the full walk read
/// 64,000 token lists, 1.5 M tokens, for 131 M of a test's 280 M
/// instructions; the same bodies at the same addresses in both states.
///
/// The walk without them can only conclude "the same" when the full walk
/// would. Both states come from the restore target R (the new run restored
/// it, the old run went on from it), so a chunk neither run wrote since
/// holds the same words in both: the comparison of the chunks itself rests
/// on that (`Arena::diff_branch`). An entry left out is then the same word
/// in both states, and its body is a token list, whose cells lie in the
/// one-word region above `hi_mem_min` (tex.web §118, `get_avail`):
///
/// * a body whose words are the same in both is what the full walk pairs
///   with itself, cell by cell, comparing nothing it does not find equal
///   (`chain_from`'s equal tokens); the walk without it pairs each body's
///   first cell with itself only (`left_out`): another root that pairs it
///   with another address is a conflict (`pair`), as the full walk's own
///   pairing of it would make it;
/// * a body with a differing word: the full walk covers the word, this one
///   does not. Its first cell, the reference count, differs where a run
///   shared the list or stopped sharing it. Another cell differs where a
///   run defined the macro twice: the second text goes into the cells the
///   first one's list freed, which can be the list R's entry points at. The
///   entry's word is R's again (its chunk counts as written by neither run:
///   the logs hold the words that changed), and the text is new. A
///   differing first cell the walk did not cover, and a differing cell in
///   any body left out (`left_out_holds`), fail this walk, so the full walk
///   decides;
/// * the dead-cell rule (`garbage`) for every other differing word: the
///   cells the walk covers are the full walk's but for the bodies' (a
///   token list points at no node, nor into another list), and the cells
///   it leaves unreached can make more cells live, never fewer, so a word
///   dead here and in no body left out is dead in the full walk too. (On
///   the late page a leaked token cell is dead at every keystroke.)
///
/// Every other root is walked as in full: glue specifications and shapes
/// in `eqtb` (below `hi_mem_min`, shared with nodes), box registers, the
/// sparse registers. Under the strings rule (`strs`: a token names a
/// control sequence whose name differs, which every body's walk checks)
/// the walk is the full one.
///
/// A walk without the bodies that does not hold for any other reason than
/// those (`Iso::toks_failed`) met a difference the full walk meets too, and
/// is the test's answer. `FLASHTEX_TOKS_WALK=full` turns this off;
/// `FLASHTEX_TOKS_WALK=check` makes the full walk after every walk without
/// the bodies and aborts where the two disagree (the sweeps' check that
/// leaving the bodies out is no weaker, nor stricter but for want of them).
pub(crate) fn toks_first(mut walk: impl FnMut() -> Result<usize, String>) -> Result<usize, String> {
    let mode = toks_walk_mode();
    if !TOKS_SCOPE.with(|c| c.get()) || mode == ToksWalk::Full {
        return walk();
    }
    let renamed = RENAMED.with(|c| c.borrow().clone());
    TOKS_LEFT_OUT.with(|c| c.set(true));
    TOKS_RETRY.with(|c| c.set(false));
    let r = walk();
    TOKS_LEFT_OUT.with(|c| c.set(false));
    let retry = TOKS_RETRY.with(|c| c.replace(false));
    let debug = std::env::var_os("FLASHTEX_INCR_DEBUG").is_some();
    if debug && r.is_ok() {
        eprintln!("[incr] the walk without the macro bodies holds");
    }
    match r {
        // (a difference the full walk meets too: no second walk)
        Err(e) if e != STOPPED && retry => {
            if debug {
                eprintln!("[incr] the walk without the macro bodies: {e}; the full walk");
            }
            RENAMED.with(|c| *c.borrow_mut() = renamed);
            regshift_forget();
            walk()
        }
        // (`check`: after every walk, the walk without the bodies or not)
        Ok(n) if mode == ToksWalk::Check => {
            let kept = RENAMED.with(|c| c.borrow().clone());
            let dead = DEAD_CELLS.with(|c| c.get());
            RENAMED.with(|c| *c.borrow_mut() = renamed);
            // (the full walk finds what this one found, and more: what the
            // test decides on is the full walk's)
            regshift_forget();
            match walk() {
                Err(e) if e != STOPPED => {
                    eprintln!(
                        "FLASHTEX_TOKS_WALK=check: the walk without the macro bodies held, the full one: {e}"
                    );
                    std::process::abort();
                }
                _ => {}
            }
            RENAMED.with(|c| *c.borrow_mut() = kept);
            DEAD_CELLS.with(|c| c.set(dead));
            Ok(n)
        }
        // (`check`: a difference the full walk must meet too)
        Err(e) if e != STOPPED && mode == ToksWalk::Check => {
            RENAMED.with(|c| *c.borrow_mut() = renamed);
            regshift_forget();
            if walk().is_ok() {
                eprintln!(
                    "FLASHTEX_TOKS_WALK=check: the walk without the macro bodies met a difference the full one does not: {e}"
                );
                std::process::abort();
            }
            Err(e)
        }
        r => r,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToksWalk {
    On,
    Full,
    Check,
}

/// `FLASHTEX_TOKS_WALK`: `full` or `check` (`toks_first`), else on.
fn toks_walk_mode() -> ToksWalk {
    static M: std::sync::OnceLock<ToksWalk> = std::sync::OnceLock::new();
    *M.get_or_init(|| match std::env::var("FLASHTEX_TOKS_WALK").as_deref() {
        Ok("full") => ToksWalk::Full,
        Ok("check") => ToksWalk::Check,
        _ => ToksWalk::On,
    })
}

/// A page insertion record's type for an overflowed class (tex.web §981).
const SPLIT_UP: i32 = crate::generated::consts::split_up;

// the static heads (tex.web §162, pdftex.web)
const PAGE_INS_HEAD: i32 = MEM_TOP;
const CONTRIB_HEAD: i32 = MEM_TOP - 1;
const PAGE_HEAD: i32 = MEM_TOP - 2;
const TEMP_HEAD: i32 = MEM_TOP - 3;
const HOLD_HEAD: i32 = MEM_TOP - 4;
const ADJUST_HEAD: i32 = MEM_TOP - 5;
const ACTIVE: i32 = MEM_TOP - 7;
const ALIGN_HEAD: i32 = MEM_TOP - 8;
const END_SPAN: i32 = MEM_TOP - 9;
const OMIT_TEMPLATE: i32 = MEM_TOP - 10;
const NULL_LIST: i32 = MEM_TOP - 11;
const LIG_TRICK: i32 = MEM_TOP - 12;
const BACKUP_HEAD: i32 = MEM_TOP - 13;
const PRE_ADJUST_HEAD: i32 = MEM_TOP - 14;
const HI_MEM_STAT_MIN: i32 = MEM_TOP - 14;

// eqtb (positions as in pdftex.web; the Rust array is 0-based: index p-1)
pub(crate) const GLUE_BASE: i32 = crate::generated::consts::layout_glue_base;
pub(crate) const LOCAL_BASE: i32 = crate::generated::consts::layout_local_base;
pub(crate) const INT_BASE: i32 = crate::generated::consts::layout_int_base;
use crate::readset::EQTB_SIZE;

// command codes (pdftex.web §207-§210)
const TOKS_REGISTER: i32 = 71;
const REGISTER: i32 = 89;
const MAX_COMMAND: i32 = 103; // this build: call = 114, box_ref = 122 (generated eq_destroy)
const CALL: i32 = MAX_COMMAND + 11;
const LONG_OUTER_CALL: i32 = MAX_COMMAND + 14;
const GLUE_REF: i32 = MAX_COMMAND + 17;
const SHAPE_REF: i32 = MAX_COMMAND + 18;
const BOX_REF: i32 = MAX_COMMAND + 19;

// node types (§133-§160, pdftex.web, e-TeX)
const HLIST: i32 = 0;
const VLIST: i32 = 1;
const RULE: i32 = 2;
const INS: i32 = 3;
const MARK: i32 = 4;
const ADJUST: i32 = 5;
const LIGATURE: i32 = 6;
const DISC: i32 = 7;
const WHATSIT: i32 = 8;
const MATH: i32 = 9;
const GLUE: i32 = 10;
const KERN: i32 = 11;
const PENALTY: i32 = 12;
const UNSET: i32 = 13;
const STYLE: i32 = 14;
const CHOICE: i32 = 15;
const ORD_NOAD: i32 = 16;
const RADICAL_NOAD: i32 = 24;
const FRACTION_NOAD: i32 = 25;
const UNDER_NOAD: i32 = 26;
const ACCENT_NOAD: i32 = 28;
const VCENTER_NOAD: i32 = 29;
const LEFT_NOAD: i32 = 30;
const RIGHT_NOAD: i32 = 31;
const MARGIN_KERN: i32 = 40;

// math field types (§681)
const SUB_BOX: i32 = 2;
const SUB_MLIST: i32 = 3;

// whatsit subtypes (pdftex.web §1341 and pdfTeX's extensions)
const OPEN_NODE: i32 = 0;
const WRITE_NODE: i32 = 1;
const CLOSE_NODE: i32 = 2;
const SPECIAL_NODE: i32 = 3;
const LATESPECIAL_NODE: i32 = 4;
const LANGUAGE_NODE: i32 = 5;
const PDF_FIRST: i32 = 7;

/// [`Iso::check`]'s error when its `stop` said so.
pub const STOPPED: &str = "stopped for newer work";
/// Tasks between two questions to `stop` (a task is a node, a list, a token
/// list...: a few hundred nanoseconds each).
const STOP_EVERY: usize = 1024;
/// pdftex.web: `pdf_dest_fitr`, the destination type that sets its own
/// width, height and depth.
const PDF_DEST_FITR: i32 = 7;

// save stack (§268), groups (§269)
const RESTORE_OLD_VALUE: i32 = 0;
const RESTORE_ZERO: i32 = 1;
const INSERT_TOKEN: i32 = 2;
const LEVEL_BOUNDARY: i32 = 3;
const RESTORE_SA: i32 = 4;
const BOTTOM_LEVEL: i32 = 0;
const SIMPLE_GROUP: i32 = 1;
const HBOX_GROUP: i32 = 2;
const ADJUSTED_HBOX_GROUP: i32 = 3;
const VBOX_GROUP: i32 = 4;
const VTOP_GROUP: i32 = 5;
const ALIGN_GROUP: i32 = 6;
const NO_ALIGN_GROUP: i32 = 7;
const OUTPUT_GROUP: i32 = 8;
const MATH_GROUP: i32 = 9;
const DISC_GROUP: i32 = 10;
const INSERT_GROUP: i32 = 11;
const VCENTER_GROUP: i32 = 12;
const MATH_CHOICE_GROUP: i32 = 13;
const SEMI_SIMPLE_GROUP: i32 = 14;
const MATH_SHIFT_GROUP: i32 = 15;
const MATH_LEFT_GROUP: i32 = 16;

// modes (§211)
const VMODE: i32 = 1;
const HMODE: i32 = VMODE + MAX_COMMAND + 1;
const MMODE: i32 = HMODE + MAX_COMMAND + 1;

// input stack (§303, §307)
const TOKEN_LIST: i32 = 0;
const MACRO: i32 = 5;
const PARAMETER: i32 = 0;
const U_TEMPLATE: i32 = 1;
const V_TEMPLATE: i32 = 2;

// e-TeX sparse arrays
const INDEX_NODE_SIZE: i32 = 9;
const POINTER_NODE_SIZE: i32 = 2;
const WORD_NODE_SIZE: i32 = 3;
const MARK_CLASS_NODE_SIZE: i32 = 4;
const DIMEN_VAL_LIMIT: i32 = 0x20;
const MU_VAL_LIMIT: i32 = 0x40;
const BOX_VAL_LIMIT: i32 = 0x50;
const TOK_VAL_LIMIT: i32 = 0x60;
const MARK_VAL: i32 = 6;

// pdfTeX actions
const PDF_ACTION_SIZE: i32 = 4;
const PDF_ACTION_PAGE: i32 = 0;
const PDF_ACTION_USER: i32 = 3;

#[inline]
fn rh(w: u64) -> i32 {
    w as u32 as i32
}
#[inline]
fn lh(w: u64) -> i32 {
    (w >> 32) as u32 as i32
}
#[inline]
fn b0(w: u64) -> i32 {
    ((w >> 48) & 0xFFFF) as i32
}
#[inline]
fn b1(w: u64) -> i32 {
    ((w >> 32) & 0xFFFF) as i32
}
/// `.int`/`.sc`: the low half (the high half of such a word is left as it
/// was by `set_int`, so it is not part of the value).
#[inline]
fn int(w: u64) -> i32 {
    w as u32 as i32
}

/// A print of the page builder's two lists (the contribution list and the
/// current page) and of every box in `eqtb` (the box registers), at a
/// checkpoint: each node's type and subtype and the fields the structural
/// comparison compares exactly (`Iso::node`: a box's dimensions, glue order
/// and sign and glue set, a rule's dimensions, a kern's, math node's or
/// penalty's value, a glue node's spec, a character node's font and
/// character), the boxes' lists followed, in list order, without
/// addresses. The comparison walks all of them (`roots`): two states whose
/// prints differ differ there, and their comparison fails. A print that
/// differs where the comparison would hold only costs a test (the run goes
/// on to the next page); `FLASHTEX_VERIFY_LISTS` checks for one. `None`
/// when a link leaves the variable-size memory or the lists hold more than
/// 2^14 nodes (the comparison decides then; the print costs at most
/// some 16,000 nodes' walk a page).
pub fn page_lists_print(g: &Globals) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    struct W<'a> {
        g: &'a Globals,
        h: std::collections::hash_map::DefaultHasher,
        budget: u32,
    }
    impl W<'_> {
        fn word(&self, p: i32) -> Option<u64> {
            ((MEM_BOT..=MEM_TOP).contains(&p) && (p as usize) < self.g.mem.len())
                .then(|| self.g.mem[p as usize].to_bits())
        }
        fn list(&mut self, mut p: i32, depth: u32) -> Option<()> {
            if depth > 64 {
                return None;
            }
            let mut n = 0u32;
            while p != NULL {
                n += 1;
                self.budget = self.budget.checked_sub(1)?;
                let w0 = self.word(p)?;
                if p >= self.g.hi_mem_min {
                    (0u8, lh(w0)).hash(&mut self.h);
                } else {
                    let (t, st) = (b0(w0), b1(w0));
                    (1u8, t, st).hash(&mut self.h);
                    match t {
                        HLIST | VLIST | UNSET => {
                            for k in 1..=4 {
                                int(self.word(p + k)?).hash(&mut self.h);
                            }
                            let w5 = self.word(p + 5)?;
                            lh(w5).hash(&mut self.h);
                            let gs = self.word(p + 6)?;
                            if t == UNSET { int(gs) as u64 } else { gs }.hash(&mut self.h);
                            self.list(rh(w5), depth + 1)?;
                        }
                        RULE => {
                            for k in 1..=3 {
                                int(self.word(p + k)?).hash(&mut self.h);
                            }
                        }
                        MATH | KERN | PENALTY => int(self.word(p + 1)?).hash(&mut self.h),
                        GLUE => {
                            let q = lh(self.word(p + 1)?);
                            lh(self.word(q)?).hash(&mut self.h);
                            for k in 1..=3 {
                                int(self.word(q + k)?).hash(&mut self.h);
                            }
                        }
                        _ => {}
                    }
                }
                p = rh(w0);
            }
            (2u8, n).hash(&mut self.h);
            Some(())
        }
    }
    let mut w = W {
        g,
        h: std::collections::hash_map::DefaultHasher::new(),
        budget: 1 << 14,
    };
    for head in [CONTRIB_HEAD, PAGE_HEAD] {
        let p = rh(w.word(head)?);
        w.list(p, 0)?;
    }
    // the box registers (and any other eqtb entry holding a box)
    for p in LOCAL_BASE..INT_BASE {
        let x = g.eqtb[(p - 1) as usize].to_bits();
        if b0(x) == BOX_REF {
            (3u8, p).hash(&mut w.h);
            w.list(rh(x), 0)?;
        }
    }
    Some(w.h.finish())
}

// ---------------------------------------------------------------------------
// Reading the two states
// ---------------------------------------------------------------------------

/// A state's word space, read by byte offset.
pub trait Space {
    fn word(&self, off: usize) -> u64;
    /// `f(i, word)` for the `n` words from byte `off` (8-aligned), in order.
    fn for_words(&self, off: usize, n: usize, mut f: impl FnMut(usize, u64)) {
        for i in 0..n {
            f(i, self.word(off + i * 8));
        }
    }
    /// [`for_words`](Self::for_words) for the nonzero words only.
    fn for_nonzero_words(&self, off: usize, n: usize, mut f: impl FnMut(usize, u64)) {
        self.for_words(off, n, |i, w| {
            if w != 0 {
                f(i, w)
            }
        });
    }
}

/// `f(base + i, w)` for the nonzero words `w` of `ws` (at `i`), in order,
/// eight at a time past zeros: the dead-cell scan reads 5 MB of
/// `intr_pre` in both states of every convergence test, all zeros between
/// recordings, and a word-by-word pass took 5 M instructions in the live
/// space and 21 M through the old state's chunk table (Infinite Descent
/// x2's late pages).
fn nonzero_words(ws: &[u64], base: usize, f: &mut impl FnMut(usize, u64)) {
    let (blocks, rest) = ws.as_chunks::<8>();
    for (k, b) in blocks.iter().enumerate() {
        if b.iter().fold(0, |a, &w| a | w) == 0 {
            continue;
        }
        for (j, &w) in b.iter().enumerate() {
            if w != 0 {
                f(base + k * 8 + j, w);
            }
        }
    }
    let at = base + blocks.len() * 8;
    for (j, &w) in rest.iter().enumerate() {
        if w != 0 {
            f(at + j, w);
        }
    }
}

/// The live space.
pub struct Live<'a> {
    bytes: &'a [u8],
}

impl Space for Live<'_> {
    #[inline]
    fn word(&self, off: usize) -> u64 {
        u64::from_le_bytes(self.bytes[off..off + 8].try_into().unwrap())
    }
    fn for_words(&self, off: usize, n: usize, mut f: impl FnMut(usize, u64)) {
        for (i, b) in self.bytes[off..off + n * 8]
            .as_chunks::<8>()
            .0
            .iter()
            .enumerate()
        {
            f(i, u64::from_le_bytes(*b));
        }
    }
    fn for_nonzero_words(&self, off: usize, n: usize, mut f: impl FnMut(usize, u64)) {
        let (blocks, rest) = self.bytes[off..off + n * 8].as_chunks::<64>();
        for (k, b) in blocks.iter().enumerate() {
            let ws: [u64; 8] =
                std::array::from_fn(|j| u64::from_le_bytes(*b[j * 8..].first_chunk().unwrap()));
            nonzero_words(&ws, k * 8, &mut f);
        }
        let at = blocks.len() * 8;
        for (j, b) in rest.as_chunks::<8>().0.iter().enumerate() {
            let w = u64::from_le_bytes(*b);
            if w != 0 {
                f(at + j, w);
            }
        }
    }
}

/// The old run's space at a checkpoint, through a chunk table.
pub struct Old<'a> {
    table: &'a [*const u64],
    d: &'a ChunkDiff,
    g: &'a Globals,
}

impl Space for Old<'_> {
    #[inline]
    fn word(&self, off: usize) -> u64 {
        let c = off >> CHUNK_SHIFT;
        match self.table.get(c) {
            // SAFETY: the table holds chunk pointers of CHUNK_BYTES each,
            // valid while the arena and the branch are unchanged.
            Some(&p) if !p.is_null() => unsafe { *p.add((off & (CHUNK_BYTES - 1)) >> 3) },
            _ => self.d.old_word(&self.g.arena, off),
        }
    }
    fn for_words(&self, off: usize, n: usize, mut f: impl FnMut(usize, u64)) {
        let mut i = 0;
        while i < n {
            let o = off + i * 8;
            let at = (o & (CHUNK_BYTES - 1)) >> 3;
            let m = (CHUNK_BYTES / 8 - at).min(n - i);
            match self.table.get(o >> CHUNK_SHIFT) {
                Some(&p) if !p.is_null() => {
                    // SAFETY: as in `word`; `at + m` <= the chunk's words.
                    let ws = unsafe { std::slice::from_raw_parts(p.add(at), m) };
                    for (j, &w) in ws.iter().enumerate() {
                        f(i + j, w);
                    }
                }
                _ => {
                    for j in 0..m {
                        f(i + j, self.d.old_word(&self.g.arena, o + j * 8));
                    }
                }
            }
            i += m;
        }
    }
    fn for_nonzero_words(&self, off: usize, n: usize, mut f: impl FnMut(usize, u64)) {
        let mut i = 0;
        while i < n {
            let o = off + i * 8;
            let at = (o & (CHUNK_BYTES - 1)) >> 3;
            let m = (CHUNK_BYTES / 8 - at).min(n - i);
            match self.table.get(o >> CHUNK_SHIFT) {
                Some(&p) if !p.is_null() => {
                    // SAFETY: as in `word`; `at + m` <= the chunk's words.
                    let ws = unsafe { std::slice::from_raw_parts(p.add(at), m) };
                    nonzero_words(ws, i, &mut f);
                }
                _ => {
                    for j in 0..m {
                        let w = self.d.old_word(&self.g.arena, o + j * 8);
                        if w != 0 {
                            f(i + j, w);
                        }
                    }
                }
            }
            i += m;
        }
    }
}

/// Byte offsets of the arrays and scalars the walk reads.
struct Layout {
    mem: usize,
    eqtb: usize,
    save_stack: usize,
    nest: usize,
    input_stack: usize,
    param_stack: usize,
    cur_mark: usize,
    font_glue: usize,
    font_at: usize,
    hyph_list: usize,
    hyph_word: usize,
    disc_ptr: usize,
    sa_root: usize,
    if_stack: usize,
    pdf_mem: usize,
    obj_tab: usize,
    head_tab: usize,
    pdf_link_stack: usize,
    intr_state: usize,
    intr_data: usize,
    // the files the open levels', groups' and conditionals' lines are of
    // (changes/lineshift.ch)
    ls_nest_tag: usize,
    ls_grp_tag: usize,
    ls_cond_tag: usize,
    // the string pool, the control sequences' names and the named
    // destinations (`Strs`)
    str_pool: usize,
    str_start: usize,
    hash: usize,
    dest_names: usize,
    /// Every array by name: (byte offset, bytes).
    regions: HashMap<&'static str, (usize, usize)>,
    /// The display list's side table (`crate::displaylist`): its offset
    /// and element count, `usize::MAX`/0 without one.
    dl_side: (usize, usize),
    scalars: HashMap<&'static str, (usize, usize)>,
}

impl Layout {
    /// The space's chunk holding node `p`'s side-table entry.
    fn side_chunk(&self, p: i32) -> Option<u32> {
        let (off, n) = self.dl_side;
        if off == usize::MAX || p < 0 || p as usize >= n {
            return None;
        }
        Some(((off + p as usize * 8) >> CHUNK_SHIFT) as u32)
    }

    fn new(g: &Globals, slots: &[ScalarSlot]) -> Layout {
        let off = |n: &str| {
            g.arena
                .regions
                .iter()
                .find(|r| r.name == n)
                .map_or(usize::MAX, |r| r.off)
        };
        Layout {
            mem: off("mem"),
            eqtb: off("eqtb"),
            save_stack: off("save_stack"),
            nest: off("nest"),
            input_stack: off("input_stack"),
            param_stack: off("param_stack"),
            cur_mark: off("cur_mark"),
            font_glue: off("font_glue"),
            font_at: off("font_at"),
            hyph_list: off("hyph_list"),
            hyph_word: off("hyph_word"),
            disc_ptr: off("disc_ptr"),
            sa_root: off("sa_root"),
            if_stack: off("if_stack"),
            pdf_mem: off("pdf_mem"),
            obj_tab: off("obj_tab"),
            head_tab: off("head_tab"),
            pdf_link_stack: off("pdf_link_stack"),
            intr_state: off("intr_state"),
            intr_data: off("intr_data"),
            ls_nest_tag: off("ls_nest_tag"),
            ls_grp_tag: off("ls_grp_tag"),
            ls_cond_tag: off("ls_cond_tag"),
            str_pool: off("str_pool"),
            str_start: off("str_start"),
            hash: off("hash"),
            dest_names: off("dest_names"),
            regions: g
                .arena
                .regions
                .iter()
                .map(|r| (r.name, (r.off, r.bytes)))
                .collect(),
            dl_side: g
                .arena
                .regions
                .iter()
                .find(|r| r.name == "dl_side")
                .map_or((usize::MAX, 0), |r| (r.off, r.bytes / r.elem.max(1))),
            scalars: slots.iter().map(|s| (s.name, (s.off, s.size))).collect(),
        }
    }
}

/// One of the two states. Generic over the space, so that every word read
/// is a direct load the walk's loops inline (a `dyn Space` cost an indirect
/// call per word; P6-HYPEROPT).
struct St<'a, S: Space> {
    sp: &'a S,
    l: &'a Layout,
    hi_mem_min: i32,
}

impl<S: Space> St<'_, S> {
    #[inline]
    fn mem(&self, p: i32) -> u64 {
        self.sp.word(self.l.mem + p as usize * 8)
    }
    /// A 4-byte scalar (or the first 4 bytes of a bigger one).
    fn sc(&self, name: &str) -> i32 {
        let Some(&(off, _)) = self.l.scalars.get(name) else {
            panic!("iso: no scalar {name}");
        };
        let w = self.sp.word(off & !7);
        (w >> ((off & 7) * 8)) as u32 as i32
    }
    /// The bytes of a scalar record (cur_list, cur_input).
    fn sc_bytes(&self, name: &str) -> Vec<u8> {
        let Some(&(off, size)) = self.l.scalars.get(name) else {
            panic!("iso: no scalar {name}");
        };
        let mut v = Vec::with_capacity(size + 8);
        let mut o = off & !7;
        while o < off + size {
            v.extend_from_slice(&self.sp.word(o).to_le_bytes());
            o += 8;
        }
        v[off & 7..(off & 7) + size].to_vec()
    }
    fn i32_at(&self, base: usize, index: usize) -> i32 {
        let off = base + index * 4;
        let w = self.sp.word(off & !7);
        (w >> ((off & 7) * 8)) as u32 as i32
    }
    fn eqtb(&self, p: i32) -> u64 {
        self.sp.word(self.l.eqtb + (p as usize - 1) * 8)
    }
    /// The display list's side-table entry of node `p` (0 without one).
    fn side(&self, p: i32) -> u64 {
        let (off, n) = self.l.dl_side;
        if off == usize::MAX || p < 0 || p as usize >= n {
            return 0;
        }
        self.sp.word(off + p as usize * 8)
    }
    fn save(&self, k: i32) -> u64 {
        self.sp.word(self.l.save_stack + k as usize * 8)
    }
    fn bytes_at(&self, off: usize, size: usize) -> Vec<u8> {
        let mut v = Vec::with_capacity(size + 16);
        let mut o = off & !7;
        while o < off + size {
            v.extend_from_slice(&self.sp.word(o).to_le_bytes());
            o += 8;
        }
        v[off & 7..(off & 7) + size].to_vec()
    }
    fn nest(&self, k: i32) -> list_state_record {
        let size = std::mem::size_of::<list_state_record>();
        rec_from(&self.bytes_at(self.l.nest + k as usize * size, size))
    }
    fn input(&self, k: i32) -> in_state_record {
        let size = std::mem::size_of::<in_state_record>();
        rec_from(&self.bytes_at(self.l.input_stack + k as usize * size, size))
    }
    fn obj(&self, k: i32) -> obj_entry {
        let size = std::mem::size_of::<obj_entry>();
        rec_from(&self.bytes_at(self.l.obj_tab + k as usize * size, size))
    }
    fn is_char(&self, p: i32) -> bool {
        p >= self.hi_mem_min
    }
    /// The string being built: `str_pool[str_start[str_ptr]..pool_ptr]`.
    fn building(&self) -> Vec<i32> {
        let a = self.i32_at(self.l.str_start, self.sc("str_ptr") as usize);
        (a..self.sc("pool_ptr").max(a))
            .map(|k| self.i32_at(self.l.str_pool, k as usize))
            .collect()
    }
    /// The text of string `s` (`None`: no such string).
    fn str_text(&self, s: i32) -> Option<Vec<u8>> {
        if s < 0 || s >= self.sc("str_ptr") {
            return None;
        }
        let a = self.i32_at(self.l.str_start, s as usize);
        let b = self.i32_at(self.l.str_start, s as usize + 1);
        if a < 0 || b < a {
            return None;
        }
        Some(
            (a..b)
                .map(|k| self.i32_at(self.l.str_pool, k as usize) as u8)
                .collect(),
        )
    }
    /// The string pool position `q` is in: the last string (up to
    /// `str_ptr`, the one being built) that starts at or before it.
    fn str_at(&self, q: i32) -> i32 {
        let (mut lo, mut hi) = (0, self.sc("str_ptr"));
        while lo < hi {
            let mid = lo + (hi - lo + 1) / 2;
            if self.i32_at(self.l.str_start, mid as usize) <= q {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        lo
    }
    /// `hash[p]` (`next` in the high half, `text` in the low).
    fn hash_word(&self, p: i32) -> u64 {
        self.sp.word(self.l.hash + (p - HASH_BASE) as usize * 8)
    }
}

/// A plain-data record from its bytes.
fn rec_from<T: Copy>(b: &[u8]) -> T {
    assert_eq!(b.len(), std::mem::size_of::<T>());
    // SAFETY: `T` is one of the generated plain-old-data records (integers
    // only), for which any bit pattern is a value.
    unsafe { std::ptr::read_unaligned(b.as_ptr() as *const T) }
}

// ---------------------------------------------------------------------------
// The walk
// ---------------------------------------------------------------------------

/// What a pointer points at.
#[derive(Clone, Copy, Debug)]
enum K {
    /// A node list (char nodes and variable-size nodes, by `link`).
    List,
    /// One node (not followed by its `link`: a box register's box, a
    /// leader, `incompleat_noad`).
    Node,
    /// A token list with a reference count (macro bodies, `\toks`, marks,
    /// `\write` texts): the count, then the tokens.
    Tok,
    /// Tokens without a reference-count node (macro parameters, backed-up
    /// lists): a chain of one-word nodes.
    Chain,
    Glue,
    /// A `\parshape` or e-TeX penalty array: `2 info(p) + 1` words.
    Shape,
    Action,
    /// e-TeX sparse array: an index node of the given level (1: the root,
    /// 4: the parents of the elements).
    SaIdx(u8),
    /// e-TeX sparse array element (register value or mark class).
    SaLeaf,
    /// A saved sparse-array item (the `sa_chain` list).
    SaChain,
    Cond,
    AlignStack,
    Pseudo,
    Lr,
    Hyph,
    Head,
}

pub struct Iso<'a, O: Space, N: Space> {
    o: St<'a, O>,
    n: St<'a, N>,
    /// Paired node heads: visited bits per state, and the partner of each
    /// relocated O node.
    head_o: Vec<u64>,
    head_n: Vec<u64>,
    fwd: HashMap<i32, i32, FastHash>,
    /// Cells of the nodes compared, per state.
    cov_o: Vec<u64>,
    cov_n: Vec<u64>,
    todo: Vec<(K, i32, i32)>,
    /// Pointers into structures, checked once the walk is done.
    deferred: Vec<(&'static str, i32, i32)>,
    /// Pointers to noad fields (the math_group's saved field).
    deferred_fields: Vec<(i32, i32)>,
    pub nodes: usize,
    err: Option<String>,
    /// Entries of `hyph_list`.
    hyph_len: usize,
    /// Debugging: report every pairing of this node, with the task.
    watch: i32,
    /// Nothing from here on reads the dimensions of a destination other
    /// than `fitr` (see `whatsit`).
    dest_dims_dead: bool,
    /// The scratch heads' links are dead (the convergence test): see
    /// `roots`.
    scratch_heads_dead: bool,
    /// Asked every [`STOP_EVERY`] tasks: newer work stops the walk
    /// ([`STOPPED`]).
    stop: Option<&'a mut dyn FnMut() -> bool>,
    /// The convergence test's side-table comparison (`check`): the chunks of
    /// the table either run wrote since the restore target, and the paired
    /// live nodes whose old entries lie there, with their live entries.
    side_written: Option<&'a [u64]>,
    side_later: Vec<(i32, u64)>,
    steps: usize,
    cur_task: Option<(K, i32, i32)>,
    /// The convergence test walks token lists last (`check`): while this
    /// is `Some`, `run` sets their tasks aside here.
    toks_later: Option<Vec<(K, i32, i32)>>,
    /// The convergence test (`check`): a token whose word is the same at
    /// the same address in both states is paired without a cover
    /// (`chain_from`), since only differing words are looked up in it.
    equal_tokens: bool,
    /// The restricted walk (`restricted`): the chunks either state wrote
    /// since the restore target, by chunk.
    written: Option<Vec<u64>>,
    /// The restricted walk: the nodes the `eqtb` entries it leaves out
    /// point at (the same in both states), by `mem` address.
    left_out: Option<Vec<u64>>,
    /// The restricted walk: the box registers in chunks neither state
    /// wrote, which it walks all the same (`left_out_heads`).
    boxes_in: Vec<i32>,
    /// `toks_first`'s walk: of the entries `written` lacks only the macro
    /// bodies are left out (`left_out_toks`); every other root is walked.
    toks_only: bool,
    /// The strings rule (`strings`): `None` while both states hold the
    /// same strings and names.
    strs: Option<Strs>,
}

/// The convergence test's strings rule (#2835): where the two states'
/// string pools or control-sequence names differ.
struct Strs {
    /// Every string before this one is the same in both states (the same
    /// text at the same number); from it on a string number is compared by
    /// its text.
    from: i32,
    /// The control-sequence positions whose name differs between the
    /// states (one may have none): each is undefined in both, and nothing
    /// in either state may name it.
    dead: std::collections::HashSet<i32>,
}

/// What the byte comparison found different in the string pool and the
/// hash ([`Iso::check`]'s strings rule): element indices of the
/// `str_start` and `str_pool` words, and the control-sequence positions of
/// the `hash` words.
#[derive(Default)]
pub struct StrDiff {
    pub start: Vec<usize>,
    pub pool: Vec<usize>,
    pub slots: Vec<i32>,
}

/// Under the strings rule: whether a differing word is a string number
/// `strings_after` compares by its text (`STR_SCALARS`, `STR_ARRAYS`).
pub(crate) fn str_word(scalar: Option<&str>, region: &str) -> bool {
    match scalar {
        Some(n) => STR_SCALARS.contains(&n),
        None => STR_ARRAYS.contains(&region),
    }
}

/// The `str_number` globals of pdftex.web, tex.ch and changes/ that the
/// walk does not otherwise read (`hyph_word` it does), and that may name a
/// string made after an edit: under the strings rule each is compared by
/// its text. `strings_globals_are_listed` checks this list against the
/// generated declarations.
const STR_SCALARS: &[&str] = &[
    "cur_name",
    "cur_area",
    "cur_ext",
    "job_name",
    "output_file_name",
    "log_name",
    "pdf_resname_prefix",
    "last_tokens_string",
    "pdftex_banner",
    "format_ident",
    "pdf_space_font_name",
    "max_reg_help_line",
];
const STR_ARRAYS: &[&str] = &[
    "mubyte_write",
    "help_line",
    "full_source_filename_stack",
    "font_name",
    "font_area",
    "pdf_font_attr",
    "ls_tag_file",
];
/// The other `str_number` globals: the string counts (where the next
/// string goes), and `hyph_word`, which the walk compares by text.
#[cfg(test)]
const STR_COUNTS: &[&str] = &["str_ptr", "init_str_ptr", "hyph_word"];

const HASH_BASE: i32 = crate::generated::consts::hash_base;
const CS_TOKEN_FLAG: i32 = crate::generated::consts::cs_token_flag;
use crate::readset::UNDEFINED_CONTROL_SEQUENCE;

/// The hasher of the relocation map (`Iso::fwd`, keyed by `mem` address,
/// looked up for every node the walk pairs again): a multiplicative hash
/// instead of SipHash. The keys are the engine's own addresses, not input
/// chosen to collide, and a collision costs time only.
#[derive(Clone, Copy, Default)]
pub struct FastHash;

impl std::hash::BuildHasher for FastHash {
    type Hasher = FastHasher;
    fn build_hasher(&self) -> FastHasher {
        FastHasher(0)
    }
}

#[derive(Default)]
pub struct FastHasher(u64);

impl std::hash::Hasher for FastHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.write_u64(b as u64);
        }
    }
    fn write_u64(&mut self, x: u64) {
        let h = (self.0.rotate_left(5) ^ x).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = h ^ (h >> 32);
    }
    fn write_i32(&mut self, x: i32) {
        self.write_u64(x as u32 as u64);
    }
}

fn bit(v: &[u64], p: i32) -> bool {
    v[p as usize >> 6] >> (p as usize & 63) & 1 == 1
}
fn set(v: &mut [u64], p: i32) {
    v[p as usize >> 6] |= 1 << (p as usize & 63)
}

/// A side-table entry for a message: the place it names.
fn place_name(e: u64) -> String {
    match crate::displaylist::entry_place(e) {
        Some((f, l, c)) => format!("{}:{l}:{c}", String::from_utf8_lossy(&f)),
        None => format!("{e:#x}"),
    }
}

/// Node `p` for a message: its type, subtype and first words.
fn node_name<S: Space>(s: &St<S>, p: i32) -> String {
    let w = s.mem(p);
    if s.is_char(p) {
        return format!("one-word node {p}, info {:#x} link {}", lh(w), rh(w));
    }
    let next = [s.mem(p + 1), s.mem(p + 2), s.mem(p + 3)];
    format!("node {p}, type {}/{}, words {next:x?}", b0(w), b1(w))
}

macro_rules! fail {
    ($s:expr, $($a:tt)*) => {{
        if $s.err.is_none() {
            $s.err = Some(format!("{} (walking {:?})", format!($($a)*), $s.cur_task));
        }
        return;
    }};
}

impl<'a, O: Space, N: Space> Iso<'a, O, N> {
    fn new(o: St<'a, O>, n: St<'a, N>) -> Iso<'a, O, N> {
        let words = (MEM_TOP as usize + 64) / 64 + 1;
        Iso {
            o,
            n,
            head_o: vec![0; words],
            head_n: vec![0; words],
            fwd: HashMap::default(),
            cov_o: vec![0; words],
            cov_n: vec![0; words],
            todo: Vec::new(),
            deferred: Vec::new(),
            deferred_fields: Vec::new(),
            nodes: 0,
            err: None,
            hyph_len: 0,
            watch: std::env::var("FLASHTEX_ISO_WATCH")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(-1),
            cur_task: None,
            dest_dims_dead: false,
            scratch_heads_dead: false,
            stop: None,
            side_written: None,
            side_later: Vec::new(),
            steps: 0,
            toks_later: None,
            equal_tokens: false,
            written: None,
            left_out: None,
            boxes_in: Vec::new(),
            toks_only: false,
            strs: None,
        }
    }

    /// Whether control-sequence position `p` is one whose name differs
    /// between the states (`Strs::dead`).
    #[inline]
    fn dead_cs(&self, p: i32) -> bool {
        self.strs
            .as_ref()
            .is_some_and(|s| !s.dead.is_empty() && s.dead.contains(&p))
    }

    /// Whether token `t` is a control sequence of `dead_cs`.
    #[inline]
    fn dead_tok(&self, t: i32) -> bool {
        t >= CS_TOKEN_FLAG && self.dead_cs(t - CS_TOKEN_FLAG)
    }

    /// Two string numbers, O's `a` and N's `b`, that must name the same
    /// string: the same number before `Strs::from`, else the same text.
    fn same_str(&mut self, what: &str, a: i32, b: i32) {
        let Some(from) = self.strs.as_ref().map(|s| s.from) else {
            return self.eq(what, a, b);
        };
        if !self.same_text(a, b, from) {
            fail!(self, "{what} differs (string {a} vs {b})");
        }
    }

    /// Whether O's string `a` and N's string `b` name the same text (`same_str`
    /// without failing): without the strings rule, the same number.
    fn same_name(&self, a: i32, b: i32) -> bool {
        match self.strs.as_ref().map(|s| s.from) {
            Some(from) => self.same_text(a, b, from),
            None => a == b,
        }
    }

    /// Whether O's string `a` and N's string `b` are the same string: the
    /// same number before `from`; a single character (below 256) only as
    /// itself, since `print` prints one as the character and a longer
    /// string with the same text (`^^A`, pdftex.web §48) as that text
    /// (§59); else the same text. A number past both pools is a string
    /// flushed in both, which nothing reads again.
    fn same_text(&self, a: i32, b: i32, from: i32) -> bool {
        if a == b && a < from {
            return true;
        }
        if a < 256 || b < 256 {
            return a == b;
        }
        match (self.o.str_text(a), self.n.str_text(b)) {
            (Some(x), Some(y)) => x == y,
            (None, None) => a == b,
            _ => false,
        }
    }

    /// The strings rule (#2835), before the walk. TeX never shows a string's
    /// number, only its text, and a control sequence whose meaning is
    /// undefined acts the same whether or not its name is in the hash: a
    /// later `\csname` or `\ifcsname` of it finds it undefined either way
    /// (pdftex.web's `id_lookup` makes the entry, `eq_define` gives it
    /// `\relax`, and the group's end makes it undefined again). A
    /// `tikzpicture` whose node sits at a new angle looks up
    /// `\tikz@polar@dir@70` that way, inside its group: the new run's pool
    /// then holds five more strings, every later string (beamer's
    /// destination names) has another number, and no later state was the
    /// old run's, so every later page was typeset again.
    ///
    /// So where the pools differ the states are the same when: (a) every
    /// control-sequence position holds the same name in both, or is
    /// undefined in both (`Strs::dead`: its name differs, or one state has
    /// none); (b) nothing in
    /// either state names such a position (the walk's tokens, the save
    /// stack, the scalars: `dead_tok`, `strings_after`); and (c) every
    /// string number held anywhere names the same text in both
    /// (`same_str`: the walk's, `strings_after`'s). Whatever O's future
    /// does then, N's would do the same: the names and strings it reaches
    /// are the same, and the dead names only change where a new name goes.
    /// Only the end-of-run accounting (string and control-sequence counts)
    /// can differ from a run from scratch, which DESIGN §1.1's ruling N2
    /// reports and does not gate.
    fn strings(&mut self, d: &StrDiff) {
        let (spo, spn) = (self.o.sc("str_ptr"), self.n.sc("str_ptr"));
        let mut from = spo.min(spn);
        for &e in &d.start {
            from = from.min(e as i32 - 1);
        }
        for &q in &d.pool {
            from = from
                .min(self.o.str_at(q as i32))
                .min(self.n.str_at(q as i32));
        }
        let from = from.max(0);
        // the string being built: empty between commands, and only
        // `\csname` and file names expand while they build one
        if self.o.building() != self.n.building() {
            fail!(self, "the string being built differs");
        }
        self.strs = Some(Strs {
            from,
            dead: Default::default(),
        });
        let (undef_o, undef_n) = (
            self.o.eqtb(UNDEFINED_CONTROL_SEQUENCE),
            self.n.eqtb(UNDEFINED_CONTROL_SEQUENCE),
        );
        let high = self.o.sc("hash_high").max(self.n.sc("hash_high"));
        let top = HASH_BASE + (self.o.l.regions.get("hash").map_or(0, |r| r.1) / 8) as i32;
        let mut slots: Vec<i32> = d.slots.clone();
        for p in (HASH_BASE..UNDEFINED_CONTROL_SEQUENCE).chain(EQTB_SIZE + 1..=EQTB_SIZE + high) {
            if p >= top {
                break;
            }
            if rh(self.n.hash_word(p)) >= from || rh(self.o.hash_word(p)) >= from {
                slots.push(p);
            }
        }
        slots.sort_unstable();
        slots.dedup();
        let mut dead = std::collections::HashSet::new();
        for p in slots {
            if p < HASH_BASE || p >= top {
                fail!(self, "a hash word outside the names ({p})");
            }
            let (to, tn) = (rh(self.o.hash_word(p)), rh(self.n.hash_word(p)));
            if to == tn && to < from {
                continue;
            }
            if (to != 0 && self.o.str_text(to).is_none())
                || (tn != 0 && self.n.str_text(tn).is_none())
            {
                fail!(
                    self,
                    "control sequence {p}: its name is no string ({to}, {tn})"
                );
            }
            if (to == 0) == (tn == 0) && (to == 0 || self.same_text(to, tn, from)) {
                continue;
            }
            if self.o.eqtb(p) != undef_o || self.n.eqtb(p) != undef_n {
                let name = |t: Option<Vec<u8>>| {
                    String::from_utf8_lossy(&t.unwrap_or_default()).into_owned()
                };
                fail!(
                    self,
                    "control sequence {p}: its name differs ({:?} vs {:?}) and it has a meaning",
                    name(self.o.str_text(to)),
                    name(self.n.str_text(tn))
                );
            }
            dead.insert(p);
        }
        if let Some(s) = self.strs.as_mut() {
            s.dead = dead;
        }
    }

    /// The strings rule after the walk: the string numbers and control
    /// sequences the walk does not read (`strings`).
    fn strings_after(&mut self) {
        let Some(from) = self.strs.as_ref().map(|s| s.from) else {
            return;
        };
        let l = self.o.l;
        for &n in STR_SCALARS {
            // (one set before every read: `DEAD_SCALARS`)
            if l.scalars.contains_key(n) && !dead_scalar(n) {
                let (a, b) = (self.o.sc(n), self.n.sc(n));
                self.same_str(n, a, b);
            }
        }
        for &n in STR_ARRAYS {
            let Some(&(off, bytes)) = l.regions.get(n) else {
                continue;
            };
            // tex.web §79: `help_line[k]` is read only for `k < help_ptr`,
            // and `help1`..`help6` set the lines below the `help_ptr` they
            // set (`incr::dead_word`): the lines at and above it are the
            // last error's help, left behind, and another text, or none, in
            // a run without that error
            let live = if n == "help_line" {
                let p = self.o.sc("help_ptr").max(self.n.sc("help_ptr"));
                (p.clamp(0, 6) as usize).min(bytes / 4)
            } else {
                bytes / 4
            };
            for k in 0..live {
                let (a, b) = (self.o.i32_at(off, k), self.n.i32_at(off, k));
                if a == b && a < from {
                    continue;
                }
                self.same_str(n, a, b);
                if self.err.is_some() {
                    return;
                }
            }
        }
        // pdfTeX's named destinations, `dest_names[0..pdf_dest_names_ptr)`
        if l.dest_names != usize::MAX {
            let ptr = self.o.sc("pdf_dest_names_ptr");
            self.eq("pdf_dest_names_ptr", ptr, self.n.sc("pdf_dest_names_ptr"));
            use crate::generated::types::dest_name_entry;
            let size = std::mem::size_of::<dest_name_entry>();
            for k in 0..ptr.max(0) as usize {
                let x: dest_name_entry = rec_from(&self.o.bytes_at(l.dest_names + k * size, size));
                let y: dest_name_entry = rec_from(&self.n.bytes_at(l.dest_names + k * size, size));
                if renumbering() {
                    // OBJ-RENUMBER: a differing entry is put in; an equal
                    // one whose name is another text in each pool is too
                    if (x.objnum, x.objname) == (y.objnum, y.objname)
                        && !self.same_name(x.objname, y.objname)
                    {
                        RENAMED.with(|c| c.borrow_mut().entries.push(k));
                    }
                    continue;
                }
                self.eq("destination object", x.objnum, y.objnum);
                self.same_str("destination name", x.objname, y.objname);
                if self.err.is_some() {
                    return;
                }
            }
        }
        if self.strs.as_ref().is_some_and(|s| s.dead.is_empty()) {
            return;
        }
        // no scalar, and no word of the intrinsics' bookkeeping (plain
        // values the byte comparison compares; their recordings' live
        // values `intrinsics` checks), may name a dead control sequence:
        // such a number may be one (`cur_cs`, `warning_index`,
        // `after_token`), and a stray equal integer only fails the test
        let mut names: Vec<(&'static str, usize)> = l
            .scalars
            .iter()
            .filter(|(_, &(_, size))| size == 4)
            .map(|(&n, &(off, _))| (n, off))
            .collect();
        names.sort_unstable();
        for (n, off) in names {
            for v in [self.o.i32_at(off, 0), self.n.i32_at(off, 0)] {
                if self.dead_cs(v) || self.dead_tok(v) {
                    fail!(
                        self,
                        "{n} may name a control sequence whose name differs ({v})"
                    );
                }
            }
        }
        for r in ["intr_state"] {
            let Some(&(off, bytes)) = l.regions.get(r) else {
                continue;
            };
            for k in 0..bytes / 4 {
                for v in [self.o.i32_at(off, k), self.n.i32_at(off, k)] {
                    if self.dead_cs(v) || self.dead_tok(v) {
                        fail!(
                            self,
                            "{r}[{k}] may name a control sequence whose name differs ({v})"
                        );
                    }
                }
            }
        }
    }

    /// Whether either state wrote the chunk of byte offset `off` (always,
    /// outside the restricted walk).
    fn written_at(&self, off: usize) -> bool {
        self.written.as_ref().is_none_or(|w| {
            let c = off >> CHUNK_SHIFT;
            w.get(c >> 6).is_some_and(|x| x >> (c & 63) & 1 == 1)
        })
    }

    fn in_mem(p: i32) -> bool {
        (MEM_BOT..=MEM_TOP).contains(&p)
    }

    /// `toks_first`'s walk does not hold for want of the macro bodies it
    /// left out, where the full walk may: a conflict with a body's first
    /// cell, a pointer at nothing the walk reached, a differing word it
    /// did not cover. (Any other difference the full walk meets too: what
    /// this walk pairs and compares, it pairs and compares.)
    fn toks_failed(&self) {
        if self.toks_only {
            TOKS_RETRY.with(|c| c.set(true));
        }
    }

    /// Pair node `a` of O with `b` of N: `Some(true)` the first time,
    /// `Some(false)` if they were paired already, `None` on a conflict.
    fn pair(&mut self, a: i32, b: i32) -> Option<bool> {
        if !Self::in_mem(a) || !Self::in_mem(b) {
            return None;
        }
        if self.watch == a {
            eprintln!(
                "[iso] watch {a}: paired during {:?} (already: {})",
                self.cur_task,
                bit(&self.head_o, a)
            );
        }
        if bit(&self.head_o, a) {
            let partner = self.fwd.get(&a).copied().unwrap_or(a);
            return (partner == b).then_some(false);
        }
        if bit(&self.head_n, b) {
            return None;
        }
        // (the restricted walk: a node of a chunk neither state wrote is a
        // node of the admission point, which the full walk pairs with
        // itself where a left-out entry reaches it; so is a node a left-out
        // entry points at, wherever it lies)
        //
        // (`toks_first`'s walk leaves out macro bodies alone, which are
        // shared through their first cells only: those are the conflicts)
        if a != b
            && self.written.is_some()
            && ((!self.toks_only
                && !(self.written_at(self.o.l.mem + a as usize * 8)
                    && self.written_at(self.n.l.mem + b as usize * 8)))
                || self
                    .left_out
                    .as_ref()
                    .is_some_and(|h| bit(h, a) || bit(h, b)))
        {
            self.toks_failed();
            return None;
        }
        set(&mut self.head_o, a);
        set(&mut self.head_n, b);
        if a != b {
            self.fwd.insert(a, b);
        }
        self.nodes += 1;
        Some(true)
    }

    fn partner(&self, a: i32) -> Option<i32> {
        // (a pointer outside `mem` pairs with nothing: the check fails)
        (Self::in_mem(a) && bit(&self.head_o, a)).then(|| self.fwd.get(&a).copied().unwrap_or(a))
    }

    /// The SyncTeX words of a synchronized node of `size` words
    /// (changes/synctex.ch): the `int` halves of its last two words, the
    /// file tag and the line that `get_node` or a copy wrote there. The
    /// tag is compared. The line is not: only `get_node` writes it and only
    /// `copy_node_list` reads it, into another node's line, since a
    /// resident run writes no `.synctex` file (src/synctex.rs). So it is
    /// dead like a free cell's words, which it becomes when the node is
    /// freed. An edit that adds a line break moves the lines of every node made after it (DESIGN.md
    /// §5.3 rule (c), `crate::lineshift`).
    fn sync_fields(&mut self, a: i32, b: i32, size: i32) {
        let t = size - SYNCTEX_FIELD_SIZE;
        self.eq(
            "synctex tag",
            int(self.o.mem(a + t)),
            int(self.n.mem(b + t)),
        );
    }

    /// A line number the state holds, of the file whose reading level had
    /// SyncTeX tag `tag` (the new state's; the tags are compared as words):
    /// equal, or moved by an edit of that file (DESIGN.md §5.3 rule (c),
    /// `crate::lineshift::held_ok`).
    fn eq_line(&mut self, what: &'static str, tag: i32, x: i32, y: i32) {
        if x != y && !crate::lineshift::held_ok(tag, x, y) {
            self.eq(what, x, y);
        } else if x == y && !crate::lineshift::held_ok(tag, x, y) {
            fail!(
                self,
                "{what}: {x} is a line an edit moved, the same in both states"
            );
        }
    }

    /// The tag of `ls_*_tag[k]` in the new state (-1 outside it).
    fn line_tag(&self, base: usize, k: i32, max: i32) -> i32 {
        if base == usize::MAX || k < 0 || k > max {
            -1
        } else {
            self.n.i32_at(base, k as usize)
        }
    }

    fn cover(&mut self, a: i32, b: i32, size: i32) {
        for k in 0..size {
            if Self::in_mem(a + k) {
                set(&mut self.cov_o, a + k);
            }
            if Self::in_mem(b + k) {
                set(&mut self.cov_n, b + k);
            }
        }
    }

    /// Follow pointer fields `a` (O) and `b` (N) to structures of kind `k`.
    fn ptr(&mut self, k: K, a: i32, b: i32) {
        if a == NULL && b == NULL {
            return;
        }
        if a == NULL || b == NULL {
            fail!(self, "{k:?} pointer null in one state only ({a}, {b})");
        }
        self.todo.push((k, a, b));
    }

    /// A pointer into a structure the walk pairs elsewhere.
    fn later(&mut self, what: &'static str, a: i32, b: i32) {
        if a == NULL && b == NULL {
            return;
        }
        self.deferred.push((what, a, b));
    }

    fn eq(&mut self, what: &str, x: i32, y: i32) {
        if x != y {
            fail!(self, "{what} differs ({x} vs {y})");
        }
    }

    fn run(&mut self) {
        while let Some((k, a, b)) = self.todo.pop() {
            if self.err.is_some() {
                return;
            }
            self.steps += 1;
            if self.steps.is_multiple_of(STOP_EVERY) {
                if let Some(stop) = self.stop.as_mut() {
                    if stop() {
                        self.err = Some(STOPPED.into());
                        return;
                    }
                }
            }
            if let (K::Tok | K::Chain, Some(later)) = (k, self.toks_later.as_mut()) {
                later.push((k, a, b));
                continue;
            }
            self.cur_task = Some((k, a, b));
            match k {
                K::List => self.list(a, b),
                K::Node => self.node(a, b, false),
                K::Tok => self.tok(a, b),
                K::Chain => self.chain(a, b),
                K::Glue => self.glue(a, b),
                K::Shape => self.shape(a, b),
                K::Action => self.action(a, b),
                K::SaIdx(level) => self.sa_index(a, b, level),
                K::SaLeaf => self.sa_leaf(a, b),
                K::SaChain => self.sa_chain(a, b),
                K::Cond => self.cond(a, b),
                K::AlignStack => self.align_stack(a, b),
                K::Pseudo => self.pseudo(a, b),
                K::Lr => self.lr(a, b),
                K::Hyph => self.hyph(a, b),
                K::Head => self.head(a, b),
            }
        }
    }

    // ---- node lists -----------------------------------------------------

    fn list(&mut self, mut a: i32, mut b: i32) {
        loop {
            if a == NULL && b == NULL {
                return;
            }
            if a == NULL || b == NULL {
                fail!(self, "a list is longer in one state");
            }
            match self.pair(a, b) {
                None => fail!(self, "list node {a}/{b} paired inconsistently"),
                Some(false) => return, // the rest was walked already
                Some(true) => {}
            }
            self.node(a, b, true);
            if self.err.is_some() {
                return;
            }
            a = rh(self.o.mem(a));
            b = rh(self.n.mem(b));
        }
    }

    /// Compare node `a` of O with node `b` of N (already paired when
    /// `paired`) and queue what it points to.
    fn node(&mut self, a: i32, b: i32, paired: bool) {
        if !paired {
            match self.pair(a, b) {
                None => fail!(self, "node {a}/{b} paired inconsistently"),
                Some(false) => return,
                Some(true) => {}
            }
        }
        let (ca, cb) = (self.o.is_char(a), self.n.is_char(b));
        if ca != cb {
            fail!(self, "a char node in one state only");
        }
        // The node's source position (file, line, column) in the display
        // list's side table. Nothing TeX computes reads it, but the node is
        // live: a later page ships it, and its glyphs name that position,
        // which the convergence takes over from the old run. Spans are the
        // host's and move with their lines; an edited line's material has a
        // new span in each run, so entries are compared as places (file,
        // line, column: `displaylist::same_place`), not as span ids.
        if let Some(written) = self.side_written {
            // (the live state's entry; the old run's is the live one where
            // neither run wrote the table since the restore target, and is
            // rewound once the walk is done otherwise: `check`)
            let sn = self.n.side(b);
            match self.n.l.side_chunk(a) {
                Some(c) if bit(written, c as i32) => self.side_later.push((a, sn)),
                Some(_) => {
                    let so = self.n.side(a);
                    if !crate::displaylist::same_place(so, sn) {
                        fail!(
                            self,
                            "a node's source position differs ({} vs {}; {})",
                            place_name(so),
                            place_name(sn),
                            node_name(&self.n, b)
                        );
                    }
                }
                None => {}
            }
        }
        let w0o = self.o.mem(a);
        let w0n = self.n.mem(b);
        if ca {
            // font and character
            self.cover(a, b, 1);
            self.eq("char node", lh(w0o), lh(w0n));
            return;
        }
        let (t, st) = (b0(w0o), b1(w0o));
        self.eq("node type", t, b0(w0n));
        self.eq("node subtype", st, b1(w0n));
        if self.err.is_some() {
            return;
        }
        let w = |s: &Self, k: i32| (s.o.mem(a + k), s.n.mem(b + k));
        match t {
            HLIST | VLIST | UNSET => {
                self.cover(a, b, BOX_NODE_SIZE);
                self.sync_fields(a, b, BOX_NODE_SIZE);
                for k in 1..=4 {
                    let (x, y) = w(self, k);
                    self.eq("box dimension", int(x), int(y));
                }
                let (x, y) = w(self, 5);
                self.eq("glue order/sign", lh(x), lh(y));
                self.ptr(K::List, rh(x), rh(y));
                let (x, y) = w(self, 6);
                if t == UNSET {
                    self.eq("glue stretch", int(x), int(y));
                } else if x != y {
                    fail!(self, "glue set differs");
                }
            }
            RULE => {
                self.cover(a, b, RULE_NODE_SIZE);
                self.sync_fields(a, b, RULE_NODE_SIZE);
                for k in 1..=3 {
                    let (x, y) = w(self, k);
                    self.eq("rule dimension", int(x), int(y));
                }
            }
            INS => {
                self.cover(a, b, 5);
                for k in 1..=3 {
                    let (x, y) = w(self, k);
                    self.eq("ins field", int(x), int(y));
                }
                let (x, y) = w(self, 4);
                self.ptr(K::List, lh(x), lh(y));
                self.ptr(K::Glue, rh(x), rh(y));
            }
            MARK => {
                self.cover(a, b, 2);
                let (x, y) = w(self, 1);
                self.eq("mark class", lh(x), lh(y));
                self.ptr(K::Tok, rh(x), rh(y));
            }
            ADJUST => {
                self.cover(a, b, 2);
                let (x, y) = w(self, 1);
                self.ptr(K::List, int(x), int(y));
            }
            LIGATURE => {
                self.cover(a, b, 2);
                let (x, y) = w(self, 1);
                self.eq("ligature char", lh(x), lh(y));
                self.ptr(K::List, rh(x), rh(y));
            }
            DISC => {
                self.cover(a, b, 2);
                let (x, y) = w(self, 1);
                self.ptr(K::List, lh(x), lh(y));
                self.ptr(K::List, rh(x), rh(y));
            }
            WHATSIT => self.whatsit(a, b, st),
            MATH | KERN | PENALTY => {
                self.cover(a, b, MEDIUM_NODE_SIZE);
                self.sync_fields(a, b, MEDIUM_NODE_SIZE);
                let (x, y) = w(self, 1);
                self.eq("width/penalty", int(x), int(y));
            }
            GLUE => {
                self.cover(a, b, MEDIUM_NODE_SIZE);
                self.sync_fields(a, b, MEDIUM_NODE_SIZE);
                let (x, y) = w(self, 1);
                self.ptr(K::Glue, lh(x), lh(y));
                self.ptr(K::Node, rh(x), rh(y));
            }
            MARGIN_KERN => {
                self.cover(a, b, 3);
                let (x, y) = w(self, 1);
                self.eq("margin kern", int(x), int(y));
                let (x, y) = w(self, 2);
                self.ptr(K::Node, lh(x), lh(y));
            }
            STYLE => {
                self.cover(a, b, 3);
                for k in 1..=2 {
                    let (x, y) = w(self, k);
                    self.eq("style node", int(x), int(y));
                }
            }
            CHOICE => {
                self.cover(a, b, 3);
                for k in 1..=2 {
                    let (x, y) = w(self, k);
                    self.ptr(K::List, lh(x), lh(y));
                    self.ptr(K::List, rh(x), rh(y));
                }
            }
            ORD_NOAD..=RIGHT_NOAD => self.noad(a, b, t),
            _ => fail!(self, "unknown node type {t} at {a}/{b}"),
        }
    }

    /// A math field (§681): `math_type` in `link`; a pointer in `info` for
    /// `sub_box`/`sub_mlist`, else a family and character.
    fn field(&mut self, x: u64, y: u64) {
        let (mt, nt) = (rh(x), rh(y));
        self.eq("math type", mt, nt);
        if mt == SUB_BOX || mt == SUB_MLIST {
            self.ptr(K::List, lh(x), lh(y));
        } else {
            self.eq("math char", lh(x), lh(y));
        }
    }

    fn noad(&mut self, a: i32, b: i32, t: i32) {
        let size = match t {
            RADICAL_NOAD | ACCENT_NOAD => 5,
            FRACTION_NOAD => 6,
            _ => 4,
        };
        self.cover(a, b, size);
        let w = |s: &Self, k: i32| (s.o.mem(a + k), s.n.mem(b + k));
        match t {
            FRACTION_NOAD => {
                let (x, y) = w(self, 1);
                self.eq("fraction thickness", int(x), int(y));
                for k in 2..=3 {
                    let (x, y) = w(self, k);
                    self.field(x, y);
                }
                for k in 4..=5 {
                    let (x, y) = w(self, k);
                    if x != y {
                        fail!(self, "fraction delimiter differs");
                    }
                }
            }
            LEFT_NOAD | RIGHT_NOAD => {
                // delimiter in the nucleus word (four quarterwords)
                for k in 1..=3 {
                    let (x, y) = w(self, k);
                    if x != y {
                        fail!(self, "left/right noad differs");
                    }
                }
            }
            _ => {
                for k in 1..=3 {
                    let (x, y) = w(self, k);
                    self.field(x, y);
                }
                if t == RADICAL_NOAD {
                    let (x, y) = w(self, 4);
                    if x != y {
                        fail!(self, "radical delimiter differs");
                    }
                } else if t == ACCENT_NOAD {
                    let (x, y) = w(self, 4);
                    self.field(x, y);
                }
                let _ = (UNDER_NOAD, VCENTER_NOAD);
            }
        }
    }

    fn whatsit(&mut self, a: i32, b: i32, st: i32) {
        let w = |s: &Self, k: i32| (s.o.mem(a + k), s.n.mem(b + k));
        let data = |s: &mut Self, from: i32, to: i32| {
            for k in from..=to {
                let (x, y) = (s.o.mem(a + k), s.n.mem(b + k));
                if (int(x) != int(y) || lh(x) != lh(y)) && s.err.is_none() {
                    s.err = Some(format!(
                        "whatsit {st} word {k} differs ({:#x} at {a} vs {:#x} at {b}; walking {:?})",
                        x, y, s.cur_task
                    ));
                }
            }
        };
        // Words pdftex.web accesses only as `.sc`/`.int` (the low half; the
        // high half is whatever the memory held, and it differs between
        // runs that allocated differently).
        let ints = |s: &mut Self, from: i32, to: i32| {
            for k in from..=to {
                let (x, y) = (s.o.mem(a + k), s.n.mem(b + k));
                if int(x) != int(y) && s.err.is_none() {
                    s.err = Some(format!(
                        "whatsit {st} word {k} differs ({:#x} at {a} vs {:#x} at {b}; walking {:?})",
                        x, y, s.cur_task
                    ));
                }
            }
        };
        match st {
            OPEN_NODE => {
                self.cover(a, b, 3);
                if self.strs.is_some() {
                    // write_stream; open_name, open_area, open_ext: strings
                    let (x1, y1) = w(self, 1);
                    let (x2, y2) = w(self, 2);
                    self.eq("open stream", lh(x1), lh(y1));
                    self.same_str("open name", rh(x1), rh(y1));
                    self.same_str("open area", lh(x2), lh(y2));
                    self.same_str("open ext", rh(x2), rh(y2));
                } else {
                    data(self, 1, 2);
                }
            }
            WRITE_NODE | SPECIAL_NODE | LATESPECIAL_NODE => {
                self.cover(a, b, 2);
                let (x, y) = w(self, 1);
                self.eq("write stream", lh(x), lh(y));
                self.ptr(K::Tok, rh(x), rh(y));
            }
            CLOSE_NODE | LANGUAGE_NODE => {
                self.cover(a, b, 2);
                data(self, 1, 1);
            }
            _ => {
                let s = st - PDF_FIRST;
                match s {
                    // literal, lateliteral: data (link), mode (info)
                    0 | 1 => {
                        self.cover(a, b, 2);
                        let (x, y) = w(self, 1);
                        self.eq("literal mode", lh(x), lh(y));
                        self.ptr(K::Tok, rh(x), rh(y));
                    }
                    // refobj: `pdf_obj_objnum` is `info(p+1)` (the other half
                    // of the word is never set)
                    3 => {
                        self.cover(a, b, 2);
                        let (x, y) = w(self, 1);
                        self.eq("refobj objnum", lh(x), lh(y));
                    }
                    // refxform, refximage: width, height, depth (`.sc`),
                    // the object number in `info(p+4)`
                    5 | 7 => {
                        self.cover(a, b, 5);
                        ints(self, 1, 3);
                        let (x, y) = w(self, 4);
                        self.eq("xform/ximage objnum", lh(x), lh(y));
                    }
                    // annot: data in info(p+5), objnum in p+6. Words 1-3
                    // are `\pdfannot`'s width, height and depth (`.sc`);
                    // word 4 (`pdf_bottom`) is set only by `set_rect_dimens`
                    // at shipout, which writes it before any read.
                    8 => {
                        self.cover(a, b, 7);
                        ints(self, 1, 3);
                        let (x, y) = w(self, 5);
                        self.eq("annot word 5", rh(x), rh(y));
                        self.ptr(K::Tok, lh(x), lh(y));
                        ints(self, 6, 6);
                    }
                    // start_link: attr (info), action (link) in p+5; the
                    // rest as an annot's (`pdf_link_objnum` is `.int`)
                    9 => {
                        self.cover(a, b, 7);
                        ints(self, 1, 3);
                        let (x, y) = w(self, 5);
                        self.ptr(K::Tok, lh(x), lh(y));
                        self.ptr(K::Action, rh(x), rh(y));
                        ints(self, 6, 6);
                    }
                    // snapy_comp: `snapy_comp_ratio` (`.int`)
                    31 => {
                        self.cover(a, b, 2);
                        ints(self, 1, 1);
                    }
                    // end_link, end_thread, save_pos, snap_ref_point,
                    // interword_space on/off, fake_space, running_link
                    // off/on, save, restore: `small_node_size` nodes whose
                    // word 1 pdftex.web never sets or reads (it is copied
                    // with the node, as it is)
                    10 | 15 | 16 | 29 | 35 | 36 | 38 | 39 | 40 | 41 | 42 => {
                        self.cover(a, b, 2);
                    }
                    // dest: type/named_id/id in p+5, zoom/objnum in p+6
                    12 => {
                        self.cover(a, b, 7);
                        // Words 1-4 are `pdf_left` .. `pdf_bottom`, which
                        // `do_dest` writes when the page ships out
                        // (pdftex.web). Before that `\pdfdest` has set only
                        // a `fitr`'s `pdf_width`, `pdf_height` and
                        // `pdf_depth` (words 1-3); the rest holds whatever
                        // the memory held before `get_node` (the runs
                        // allocate differently, so it differs). The one
                        // read of those unset words before `do_dest` writes
                        // them is `set_rect_dimens`'s, with a
                        // `\pdfsetmatrix` in effect; word 4 is never read
                        // before it is written.
                        let (x, y) = w(self, 5);
                        let dims = if b0(x) == PDF_DEST_FITR {
                            3
                        } else if self.dest_dims_dead {
                            0
                        } else {
                            3
                        };
                        if dims > 0 {
                            ints(self, 1, dims);
                        }
                        self.eq("dest type/named", lh(x), lh(y));
                        if b1(x) > 0 {
                            self.ptr(K::Tok, rh(x), rh(y));
                        } else {
                            self.eq("dest id", rh(x), rh(y));
                        }
                        let (x, y) = w(self, 6);
                        if x != y && (lh(x), rh(x)) != (lh(y), rh(y)) {
                            fail!(self, "dest word 6 differs");
                        }
                    }
                    // thread, start_thread: named/id in p+5, attr in info(p+6)
                    13 | 14 => {
                        self.cover(a, b, 7);
                        // (words 1-4 as an annot's)
                        ints(self, 1, 3);
                        let (x, y) = w(self, 5);
                        self.eq("thread named", lh(x), lh(y));
                        if b1(x) > 0 {
                            self.ptr(K::Tok, rh(x), rh(y));
                        } else {
                            self.eq("thread id", rh(x), rh(y));
                        }
                        let (x, y) = w(self, 6);
                        self.eq("thread word 6", rh(x), rh(y));
                        self.ptr(K::Tok, lh(x), lh(y));
                    }
                    // snapy: snap_glue_ptr (info p+1), final_skip (p+2)
                    30 => {
                        self.cover(a, b, 3);
                        let (x, y) = w(self, 1);
                        self.eq("snapy word 1", rh(x), rh(y));
                        self.ptr(K::Glue, lh(x), lh(y));
                        let (x, y) = w(self, 2);
                        self.eq("final skip", int(x), int(y));
                    }
                    // colorstack: stack (link p+1), cmd (info p+1), data
                    // (link p+2) for a setter
                    33 => {
                        let (x, y) = w(self, 1);
                        self.eq("colorstack word 1", lh(x), lh(y));
                        self.eq("colorstack stack", rh(x), rh(y));
                        if lh(x) <= 1 {
                            self.cover(a, b, 3);
                            let (x, y) = w(self, 2);
                            self.ptr(K::Tok, rh(x), rh(y));
                        } else {
                            self.cover(a, b, 2);
                        }
                    }
                    // setmatrix: data (link p+1)
                    34 => {
                        self.cover(a, b, 2);
                        let (x, y) = w(self, 1);
                        self.ptr(K::Tok, rh(x), rh(y));
                    }
                    _ => fail!(self, "unknown whatsit subtype {st}"),
                }
            }
        }
    }

    // ---- token lists and small structures -------------------------------

    fn tok(&mut self, a: i32, b: i32) {
        match self.pair(a, b) {
            None => fail!(self, "token list {a}/{b} paired inconsistently"),
            Some(false) => return,
            Some(true) => {}
        }
        self.cover(a, b, 1);
        let (x, y) = (self.o.mem(a), self.n.mem(b));
        self.eq("token list reference count", lh(x), lh(y));
        if regshift_on() {
            if let Some(spans) = self.marked(a, b) {
                return self.chain_marked(rh(x), rh(y), &spans);
            }
        }
        self.chain_from(rh(x), rh(y));
    }

    /// REG-SHIFT: lists `a` and `b` (paired) where either is marked: the
    /// token spans whose digits may differ (the marks both have in the
    /// same places), the values collected. `None`: neither is marked, or
    /// their marks are not in the same places (then the walk compares
    /// every token, and a shift is refused, `regshift::analyze`).
    fn marked(&mut self, a: i32, b: i32) -> Option<Vec<(i32, i32)>> {
        REGSHIFT.with(|c| {
            let mut c = c.borrow_mut();
            let c = c.as_mut()?;
            let (to, tn) = (c.o.get(&a).cloned(), c.n.get(&b).cloned());
            if to.is_none() && tn.is_none() {
                return None;
            }
            c.found.visited.push((a, b));
            let (mo, mn) = match (&to, &tn) {
                (Some(x), Some(y)) => (&x.marks, &y.marks),
                _ => {
                    c.found.mismatch.get_or_insert_with(|| {
                        format!("token list {a}/{b} is marked in one state only")
                    });
                    return None;
                }
            };
            let same = mo.len() == mn.len()
                && mo
                    .iter()
                    .zip(mn.iter())
                    .all(|(x, y)| (x.off, x.reg, x.nodes.len()) == (y.off, y.reg, y.nodes.len()));
            if !same {
                c.found
                    .mismatch
                    .get_or_insert_with(|| format!("token list {a}/{b}: marks in other places"));
                return None;
            }
            for (x, y) in mo.iter().zip(mn.iter()) {
                c.found.marks.push((x.reg, x.val, y.val));
            }
            Some(
                mo.iter()
                    .map(|m| (m.off, m.off + m.nodes.len() as i32))
                    .collect(),
            )
        })
    }

    /// `chain_from` for a marked list: token `i` (0: the first) in one of
    /// `spans` may be another digit in each state.
    fn chain_marked(&mut self, mut a: i32, mut b: i32, spans: &[(i32, i32)]) {
        let mut i = 0;
        loop {
            if a == NULL && b == NULL {
                return;
            }
            if a == NULL || b == NULL {
                fail!(self, "a token list is longer in one state");
            }
            match self.pair(a, b) {
                None => fail!(self, "token {a}/{b} paired inconsistently"),
                Some(false) => return,
                Some(true) => {}
            }
            self.cover(a, b, 1);
            let (x, y) = (self.o.mem(a), self.n.mem(b));
            if lh(x) != lh(y)
                && !(digit_tok(lh(x))
                    && digit_tok(lh(y))
                    && spans.iter().any(|&(lo, hi)| (lo..hi).contains(&i)))
            {
                self.eq("token", lh(x), lh(y));
            }
            if self.dead_tok(lh(x)) {
                fail!(self, "a token names a control sequence whose name differs");
            }
            a = rh(x);
            b = rh(y);
            i += 1;
        }
    }

    fn chain(&mut self, a: i32, b: i32) {
        self.chain_from(a, b)
    }

    fn chain_from(&mut self, mut a: i32, mut b: i32) {
        loop {
            if a == NULL && b == NULL {
                return;
            }
            if a == NULL || b == NULL {
                fail!(self, "a token list is longer in one state");
            }
            // (READ-TRACK-2, the convergence test: a token at the same
            // address in both states whose word is the same in both is
            // paired with itself as `pair` pairs it, and the walk goes on to
            // the same successor, without covering the cell -- only a
            // differing word needs a cover, `bad_mem`, and this one is not)
            if self.equal_tokens && a == b && self.watch != a && Self::in_mem(a) {
                let x = self.o.mem(a);
                if x == self.n.mem(a) {
                    if self.dead_tok(lh(x)) {
                        fail!(self, "a token names a control sequence whose name differs");
                    }
                    if bit(&self.head_o, a) {
                        if self.fwd.contains_key(&a) {
                            fail!(self, "token {a}/{b} paired inconsistently");
                        }
                        return;
                    }
                    if bit(&self.head_n, a) {
                        fail!(self, "token {a}/{b} paired inconsistently");
                    }
                    set(&mut self.head_o, a);
                    set(&mut self.head_n, a);
                    self.nodes += 1;
                    a = rh(x);
                    b = a;
                    continue;
                }
            }
            match self.pair(a, b) {
                None => fail!(self, "token {a}/{b} paired inconsistently"),
                Some(false) => return,
                Some(true) => {}
            }
            self.cover(a, b, 1);
            let (x, y) = (self.o.mem(a), self.n.mem(b));
            self.eq("token", lh(x), lh(y));
            if self.dead_tok(lh(x)) {
                fail!(self, "a token names a control sequence whose name differs");
            }
            a = rh(x);
            b = rh(y);
        }
    }

    fn glue(&mut self, a: i32, b: i32) {
        match self.pair(a, b) {
            None => fail!(self, "glue spec {a}/{b} paired inconsistently"),
            Some(false) => return,
            Some(true) => {}
        }
        self.cover(a, b, 4);
        let (x, y) = (self.o.mem(a), self.n.mem(b));
        if (lh(x), rh(x)) != (lh(y), rh(y)) {
            fail!(self, "glue spec orders or reference count differ");
        }
        for k in 1..=3 {
            let (x, y) = (self.o.mem(a + k), self.n.mem(b + k));
            self.eq("glue component", int(x), int(y));
        }
    }

    fn shape(&mut self, a: i32, b: i32) {
        match self.pair(a, b) {
            None => fail!(self, "shape {a}/{b} paired inconsistently"),
            Some(false) => return,
            Some(true) => {}
        }
        let (x, y) = (self.o.mem(a), self.n.mem(b));
        let n = lh(x);
        self.eq("shape size", n, lh(y));
        if !(0..=1 << 20).contains(&n) {
            fail!(self, "bad shape size {n}");
        }
        self.cover(a, b, 2 * n + 1);
        for k in 1..=2 * n {
            let (x, y) = (self.o.mem(a + k), self.n.mem(b + k));
            self.eq("shape entry", int(x), int(y));
        }
    }

    fn action(&mut self, a: i32, b: i32) {
        match self.pair(a, b) {
            None => fail!(self, "action {a}/{b} paired inconsistently"),
            Some(false) => return,
            Some(true) => {}
        }
        self.cover(a, b, PDF_ACTION_SIZE);
        let w = |s: &Self, k: i32| (s.o.mem(a + k), s.n.mem(b + k));
        let (x, y) = w(self, 0);
        let (ty, named) = (b0(x), b1(x));
        self.eq("action type", ty, b0(y));
        // A `user` action is complete once `scan_action` has set its type,
        // file (null), reference count and tokens: it returns there, before
        // `pdf_action_named_id`, `pdf_action_id`, `pdf_action_new_window`
        // and `pdf_action_struct_id` are set, and every reader of those
        // (`delete_action_ref`, the whatsit display, `write_action`) tests
        // for `pdf_action_user` first. They keep what the node's memory
        // held before, which differs between runs that allocated
        // differently (beamer's navigation symbols are such actions).
        let user = ty == PDF_ACTION_USER;
        if !user {
            self.eq("action named", named, b1(y));
        }
        if !user && ty != PDF_ACTION_PAGE && named & 1 == 1 {
            self.ptr(K::Tok, rh(x), rh(y));
        } else if !user {
            self.eq("action id", rh(x), rh(y));
        }
        let (x, y) = w(self, 1);
        if !user {
            self.eq("action new window", rh(x), rh(y));
        }
        if user {
            self.eq("action file", lh(x), lh(y));
        } else {
            self.ptr(K::Tok, lh(x), lh(y));
        }
        let (x, y) = w(self, 2);
        self.eq("action reference count", rh(x), rh(y));
        if user || ty == PDF_ACTION_PAGE {
            self.ptr(K::Tok, lh(x), lh(y));
        }
        // (a `goto` or `thread` action's `info(p+2)`, the page tokens of a
        // `page` action, is never set or read: `scan_action` sets it only
        // for `page` and `user`, and the readers test the type first)
        let (x, y) = w(self, 3);
        if !user && named & 2 == 2 {
            self.ptr(K::Tok, rh(x), rh(y));
        } else if !user {
            self.eq("action struct id", rh(x), rh(y));
        }
        // (`info(p+3)` is not a field: pdftex.web never sets or reads it)
    }

    /// e-TeX's sparse arrays (pdftex.web "sparse arrays"): four levels of
    /// index nodes (`find_sa_element`), each with 16 child pointers and its
    /// parent in `link`; the elements below the fourth.
    fn sa_index(&mut self, a: i32, b: i32, level: u8) {
        if std::env::var_os("FLASHTEX_ISO_TRACE").is_some() {
            eprintln!(
                "[iso] sa index {a} level {level}: {:?}",
                (1..9)
                    .map(|k| self.o.mem(a + k))
                    .map(|w| (lh(w), rh(w)))
                    .collect::<Vec<_>>()
            );
        }
        match self.pair(a, b) {
            None => fail!(self, "sparse array index {a}/{b} paired inconsistently"),
            Some(false) => return,
            Some(true) => {}
        }
        let (x, y) = (self.o.mem(a), self.n.mem(b));
        self.eq("sa index/used", lh(x), lh(y));
        self.later("sa parent", rh(x), rh(y));
        self.cover(a, b, INDEX_NODE_SIZE);
        let k = if level >= 4 {
            K::SaLeaf
        } else {
            K::SaIdx(level + 1)
        };
        for j in 1..INDEX_NODE_SIZE {
            let (x, y) = (self.o.mem(a + j), self.n.mem(b + j));
            self.ptr(k, lh(x), lh(y));
            self.ptr(k, rh(x), rh(y));
        }
    }

    /// An element: count and dimen registers are word nodes, skip, muskip,
    /// box and toks registers pointer nodes, mark classes four-word nodes.
    fn sa_leaf(&mut self, a: i32, b: i32) {
        if std::env::var_os("FLASHTEX_ISO_TRACE").is_some() {
            eprintln!("[iso] sa leaf {a}");
        }
        match self.pair(a, b) {
            None => fail!(self, "sparse array element {a}/{b} paired inconsistently"),
            Some(false) => return,
            Some(true) => {}
        }
        let w = |s: &Self, k: i32| (s.o.mem(a + k), s.n.mem(b + k));
        let (x, y) = w(self, 0);
        self.eq("sa index/level", lh(x), lh(y));
        self.later("sa parent", rh(x), rh(y));
        let i = b0(x);
        if i / 16 == MARK_VAL {
            self.cover(a, b, MARK_CLASS_NODE_SIZE);
            for k in 1..=3 {
                let (x, y) = w(self, k);
                self.ptr(K::Tok, lh(x), lh(y));
                if k < 3 {
                    self.ptr(K::Tok, rh(x), rh(y));
                } else {
                    self.eq("mark class word 3", rh(x), rh(y));
                }
            }
            return;
        }
        let (x, y) = w(self, 1);
        self.eq("sa reference count", lh(x), lh(y));
        if i < DIMEN_VAL_LIMIT {
            self.cover(a, b, WORD_NODE_SIZE);
            self.eq("sa register number", rh(x), rh(y));
            let (x, y) = w(self, 2);
            if int(x) != int(y) && i < 0x10 && regshift_on() {
                // REG-SHIFT: collected (`with_regshift`)
                let r = rh(w(self, 1).0);
                REGSHIFT.with(|c| {
                    if let Some(c) = c.borrow_mut().as_mut() {
                        c.found.sa.push((r, a, int(x), int(y)));
                    }
                });
            } else if int(x) != int(y) {
                // (the register by its number: which one a document's
                // package allocated it as is for `\meaning` to say)
                let kind = if i < 0x10 { "count" } else { "dimen" };
                fail!(
                    self,
                    "sa value differs ({} vs {}): \\{kind}{}",
                    int(x),
                    int(y),
                    rh(w(self, 1).0)
                );
            }
        } else {
            self.cover(a, b, POINTER_NODE_SIZE);
            let k = match i / 16 {
                2 | 3 => K::Glue,
                4 => K::Node,
                _ => K::Tok,
            };
            let _ = (MU_VAL_LIMIT, BOX_VAL_LIMIT);
            self.ptr(k, rh(x), rh(y));
        }
    }

    /// The `sa_chain` of saved items: saved copies whose `sa_loc` points at
    /// the array element and whose `link` is the next saved item.
    fn sa_chain(&mut self, mut a: i32, mut b: i32) {
        loop {
            if a == NULL && b == NULL {
                return;
            }
            if a == NULL || b == NULL {
                fail!(self, "an sa_chain is longer in one state");
            }
            match self.pair(a, b) {
                None => fail!(self, "saved sa item {a}/{b} paired inconsistently"),
                Some(false) => return,
                Some(true) => {}
            }
            let (x, y) = (self.o.mem(a), self.n.mem(b));
            self.eq("saved sa index/level", lh(x), lh(y));
            let i = b0(x);
            let (x1, y1) = (self.o.mem(a + 1), self.n.mem(b + 1));
            // sa_loc: the element (paired by the tree walk)
            self.later("sa_loc", lh(x1), lh(y1));
            if i < DIMEN_VAL_LIMIT {
                self.cover(a, b, WORD_NODE_SIZE);
                self.eq("saved sa num", rh(x1), rh(y1));
                let (x2, y2) = (self.o.mem(a + 2), self.n.mem(b + 2));
                self.eq("saved sa value", int(x2), int(y2));
            } else if i == TOK_VAL_LIMIT {
                // a zero count/dimen saved as a pointer node
                self.cover(a, b, POINTER_NODE_SIZE);
                self.eq("saved sa zero", rh(x1), rh(y1));
            } else {
                self.cover(a, b, POINTER_NODE_SIZE);
                let k = match i / 16 {
                    2 | 3 => K::Glue,
                    4 => K::Node,
                    _ => K::Tok,
                };
                self.ptr(k, rh(x1), rh(y1));
            }
            a = rh(x);
            b = rh(y);
        }
    }

    /// The conditional stack (§489): `link` the enclosing one, type
    /// `if_limit`, subtype `cur_if`, then `if_line`.
    fn cond(&mut self, mut a: i32, mut b: i32) {
        // node j from the top holds conditional depth-1-j's line; a walk
        // that starts below the top (from `if_stack`) finds its place
        let depth = self.n.sc("ls_cond_depth");
        let mut k = {
            let (mut p, mut j) = (self.n.sc("cond_ptr"), 0);
            while p != NULL && p != b && j <= depth {
                p = rh(self.n.mem(p));
                j += 1;
            }
            if p == b {
                depth - 1 - j
            } else {
                -1
            }
        };
        loop {
            if a == NULL && b == NULL {
                return;
            }
            if a == NULL || b == NULL {
                fail!(self, "the conditional stacks differ in depth");
            }
            match self.pair(a, b) {
                None => fail!(self, "conditional {a}/{b} paired inconsistently"),
                Some(false) => return,
                Some(true) => {}
            }
            self.cover(a, b, 2);
            let (x, y) = (self.o.mem(a), self.n.mem(b));
            self.eq("conditional", lh(x), lh(y));
            let (x1, y1) = (self.o.mem(a + 1), self.n.mem(b + 1));
            let tag = self.line_tag(self.n.l.ls_cond_tag, k.max(0), LS_COND_SIZE);
            let tag = if k >= 1 { tag } else { -1 };
            self.eq_line("if_line", tag, int(x1), int(y1));
            k -= 1;
            a = rh(x);
            b = rh(y);
        }
    }

    /// The alignment stack (§772): saved `cur_align` (into the preamble),
    /// `preamble`, `cur_span`, `cur_loop`, `align_state`, `cur_head/tail`,
    /// `cur_pre_head/tail`.
    fn align_stack(&mut self, mut a: i32, mut b: i32) {
        loop {
            if a == NULL && b == NULL {
                return;
            }
            if a == NULL || b == NULL {
                fail!(self, "the alignment stacks differ in depth");
            }
            match self.pair(a, b) {
                None => fail!(self, "alignment {a}/{b} paired inconsistently"),
                Some(false) => return,
                Some(true) => {}
            }
            self.cover(a, b, 6);
            let w = |s: &Self, k: i32| (s.o.mem(a + k), s.n.mem(b + k));
            let (x, y) = w(self, 0);
            self.later("saved cur_align", lh(x), lh(y));
            let (x1, y1) = w(self, 1);
            if ALIGN_BY_WORDS.with(|c| c.get()) {
                // an enclosing alignment's preamble, saved while a nested
                // one runs: tabskip glue and alignrecords, whose `info` is no
                // node type, as the live one at `align_head` (`roots`), and
                // compared by its words the same way (lane AUDIT-MATH: a
                // call in a `\\vbox{\\halign}` in a cell, "unknown node type
                // 76")
                self.later("saved preamble", lh(x1), lh(y1));
            } else {
                self.ptr(K::List, lh(x1), lh(y1)); // the saved preamble
            }
            self.later("saved cur_span", rh(x1), rh(y1));
            let (x2, y2) = w(self, 2);
            self.later("saved cur_loop", int(x2), int(y2));
            let (x3, y3) = w(self, 3);
            self.eq("saved align_state", int(x3), int(y3));
            for k in 4..=5 {
                let (x, y) = w(self, k);
                self.ptr(K::Head, lh(x), lh(y)); // cur_head, cur_pre_head
                self.later("saved tail", rh(x), rh(y));
            }
            a = rh(x);
            b = rh(y);
        }
    }

    /// e-TeX's pseudo files (\scantokens): `link` the next file, `info`
    /// the list of lines, each a node of `info` words.
    fn pseudo(&mut self, mut a: i32, mut b: i32) {
        loop {
            if a == NULL && b == NULL {
                return;
            }
            if a == NULL || b == NULL {
                fail!(self, "pseudo files differ in number");
            }
            match self.pair(a, b) {
                None => fail!(self, "pseudo file {a}/{b} paired inconsistently"),
                Some(false) => return,
                Some(true) => {}
            }
            self.cover(a, b, 1);
            let (x, y) = (self.o.mem(a), self.n.mem(b));
            // the lines: nodes of size info(l), linked by link(l)
            let (mut l, mut m) = (lh(x), lh(y));
            loop {
                if l == NULL && m == NULL {
                    break;
                }
                if l == NULL || m == NULL {
                    fail!(self, "pseudo lines differ in number");
                }
                match self.pair(l, m) {
                    None => fail!(self, "pseudo line paired inconsistently"),
                    Some(false) => break,
                    Some(true) => {}
                }
                let (lx, ly) = (self.o.mem(l), self.n.mem(m));
                let sz = lh(lx);
                self.eq("pseudo line size", sz, lh(ly));
                if !(1..1 << 20).contains(&sz) {
                    fail!(self, "bad pseudo line size");
                }
                self.cover(l, m, sz);
                for k in 1..sz {
                    if self.o.mem(l + k) != self.n.mem(m + k) {
                        fail!(self, "pseudo line text differs");
                    }
                }
                l = rh(lx);
                m = rh(ly);
            }
            a = rh(x);
            b = rh(y);
        }
    }

    /// TeXXeT's LR stack: one-word nodes, `info` the LR type.
    fn lr(&mut self, a: i32, b: i32) {
        self.chain_from(a, b)
    }

    /// A one-word list head (`get_avail`, its `info` unused) and the node
    /// list after it (an alignment's adjust lists).
    fn head(&mut self, a: i32, b: i32) {
        match self.pair(a, b) {
            None => fail!(self, "head {a}/{b} paired inconsistently"),
            Some(false) => return,
            Some(true) => {}
        }
        self.cover(a, b, 1);
        let (x, y) = (self.o.mem(a), self.n.mem(b));
        self.ptr(K::List, rh(x), rh(y));
    }

    /// A hyphenation exception list: one-word nodes, `info` a position.
    fn hyph(&mut self, a: i32, b: i32) {
        self.chain_from(a, b)
    }
}

// ---------------------------------------------------------------------------
// The roots
// ---------------------------------------------------------------------------

/// Scalars holding pointers between two commands, and what they point at.
/// (`List`: owned lists; the rest are deferred pointers into structures.)
const ROOT_SCALARS: &[(&str, Option<K>)] = &[
    ("cond_ptr", Some(K::Cond)),
    ("align_ptr", Some(K::AlignStack)),
    ("pseudo_files", Some(K::Pseudo)),
    ("LR_ptr", Some(K::Lr)),
    ("sa_chain", Some(K::SaChain)),
    // pdfTeX's token lists kept for the end
    ("pdf_info_toks", Some(K::Chain)),
    ("pdf_catalog_toks", Some(K::Chain)),
    ("pdf_names_toks", Some(K::Chain)),
    ("pdf_trailer_toks", Some(K::Chain)),
    ("pdf_trailer_id_toks", Some(K::Chain)),
    // pdfTeX's rule node for images in draft mode (a permanent node)
    ("alt_rule", Some(K::Node)),
    // pointers into lists walked from elsewhere
    ("page_tail", None),
    ("best_page_break", None),
    ("cur_align", None),
    ("cur_span", None),
    ("cur_loop", None),
    ("cur_tail", None),
    ("cur_pre_tail", None),
    ("cur_head", None),
    ("cur_pre_head", None),
    ("adjust_tail", None),
    ("pre_adjust_tail", None),
    ("last_glue", None),
];

/// Whether the structural comparison answers for scalar `n` (it reads and
/// compares it, it is dead between commands, or it only says where the
/// allocator puts the next node).
pub fn scalar_covered(n: &str) -> bool {
    ROOT_SCALARS.iter().any(|(r, _)| *r == n)
        || DEAD_SCALARS.contains(&n)
        || matches!(
            n,
            "avail"
                | "rover"
                | "lo_mem_max"
                | "hi_mem_min"
                | "mem_end"
                | "cur_list"
                | "cur_input"
                | "cur_head"
                | "cur_pre_head"
                // statistics only: printed in the `\tracingstats` memory
                // lines and the end-of-run memory accounting, which P-T1
                // reports separately (DESIGN §1.1, ruling N2); they differ
                // by the cells leaked before the restart point
                | "var_used"
                | "dyn_used"
                // a filter of the taints' token lists (src/lineshift.rs,
                // `taint_state`), whose locations the walk relates; the
                // taints are the host record's
                | "ls_taint_bits"
        )
}

/// Whether scalar `n` holds a value only while a command runs
/// (`DEAD_SCALARS`).
pub fn dead_scalar(n: &str) -> bool {
    DEAD_SCALARS.contains(&n)
}

/// Scalars that hold pointers only while a command runs (tex.web: set
/// before every use), so their values between commands are not state.
const DEAD_SCALARS: &[&str] = &[
    // the file of `pack_begin_line` (changes/lineshift.ch): `line_break`
    // and `fin_align` set it with that line, and a box report reads it
    // only while the line is not 0 (`Globals::ls_box_lines`). Both end
    // with the line at 0 again, so between commands it names nothing: a
    // call with an alignment, replayed in another file than the one it
    // was recorded in, left the recording's (the full verifier's
    // `ls_pack_tag: 0x2 -> 0x1`, fuzz seeds 700664 and 700759)
    "ls_pack_tag",
    // tex.web §494: set by `pass_text` when skipping begins, read only by
    // the "Incomplete \if" message of that skip
    "skip_line",
    // the file name just scanned (tex.web §512): every reader runs after a
    // `scan_file_name` or an explicit setting in the same command
    // (`start_input`, `new_font`, `\openin`, `\openout` and `write_out`,
    // `prompt_file_name` with filenames.ch's saved copies, pdfTeX's file
    // objects). `new_font` reusing a loaded font sets `cur_name` to that
    // font's name, which a replayed BOX-MEMO call (LaTeX's `\pickup@font`)
    // does not (lane AUDIT-MATH)
    "cur_name",
    "cur_area",
    "cur_ext",
    // §305, §389, §473: set by `macro_call` and `scan_toks` before the scan
    // whose runaway message prints it
    "warning_index",
    // `line_break`'s scalars (§833, §847, §872), set in each call before
    // they are read (§834, §848, §874, §875)
    "minimum_demerits",
    "easy_line",
    "last_special_line",
    "first_width",
    "second_width",
    "first_indent",
    "second_indent",
    "fewest_demerits",
    "best_line",
    "actual_looseness",
    "line_diff",
    "temp_ptr",
    // NOT dead: a letter due an auto kern after an empty discretionary
    // tests `link(prev_tail) = tail` (pdftex.web, "If |tmp_k1| is not null
    // then append that kern"), and the `tail_append` of an earlier command
    // set it. It is an address, so it is not compared here. A replay sets
    // it (`Entry::prev_tail` in boxmemo.rs). A run is joined to an old one
    // only after `build_page`, where no horizontal list is open, and a
    // paragraph's first node is appended with `tail_append` or follows the
    // list's head, which is no discretionary (lane restart-audit's reading,
    // 2026-12-28; not tested). Verification should compare whether
    // `link(prev_tail) = tail` holds: not done yet.
    "prev_tail",
    "def_ref",
    "cur_box",
    "cur_mlist",
    // `mlist_to_hlist`'s style, size, mu and penalties (tex.web §719,
    // §726): every caller sets `cur_mlist`, `cur_style` and
    // `mlist_penalties` right before it (`after_math` §1194, §1196,
    // §1199; `clean_box` §720; a nucleus's sub-mlist §754, with the running
    // conversion's own style), which sets `cur_size` and `cur_mu` from
    // `cur_style` (§703) before anything reads them; all of it within
    // the one command that ends the formula. Lane AUDIT-MATH: a replayed
    // call left the last formula's style before it (the full verifier's
    // `cur_style: 0x0 -> 0x6`)
    "cur_style",
    "cur_size",
    "cur_mu",
    "mlist_penalties",
    "just_box",
    "passive",
    "printed_node",
    // tex.web §864: zeroed with `printed_node` before each pass's first
    // `try_break`, its only reader
    "pass_number",
    // `line_break`'s pass state (#2447): it sets each before it reads it,
    // in every call, and the only other readers (`try_break`,
    // `finite_shrink`) run only inside it. `no_shrink_error_yet` (tex.web
    // §816) and e-TeX's `do_last_line_fit`/`active_node_size` are set
    // unconditionally at its start, `threshold`, `second_pass` and
    // `final_pass` on either branch of its `\pretolerance` test (§863),
    // `auto_breaking` before the first pass (§863)
    "no_shrink_error_yet",
    "do_last_line_fit",
    "active_node_size",
    "threshold",
    "second_pass",
    "final_pass",
    "auto_breaking",
    // read only by `short_display` (tex.web §174), whose every outermost
    // caller sets it first: `hpack`'s box report (§663) and `line_break`
    // (§864, unconditionally, with `pass_number`) to `null_font`, a
    // ligature in `show_box` to the ligature's font, and pdfTeX's
    // `short_display_n` to `null_font` (#2447)
    "font_in_short_display",
    "prev_p",
    "first_p",
    "prev_char_p",
    "next_char_p",
    "try_prev_break",
    "prev_legal",
    "prev_prev_legal",
    "rejected_cur_p",
    "before_rejected_cur_p",
    "cur_p",
    "best_bet",
    "last_line_fill",
    "ha",
    "hb",
    "init_list",
    "lig_stack",
    "cur_q",
    "main_p",
    "cur_cs",
    "cur_cmd",
    "cur_chr",
    "cur_tok",
    "cur_val",
    "cur_val_level",
    "cur_ptr",
    "save_tail",
    "cur_l",
    "cur_r",
    "cur_f",
    "cur_c",
    "cur_i",
    "main_f",
    "main_i",
    "main_j",
    "main_k",
    "main_s",
    "bchar",
    "false_bchar",
    "cancel_boundary",
    "ins_disc",
    "ligature_present",
    "lft_hit",
    "rt_hit",
    "hn",
    "hf",
    "hyf_char",
    "hyf_bchar",
    "init_lig",
    "init_lft",
    "hyphen_passed",
    // the language of the paragraph being broken (#2312). tex.web §816
    // (pdftex.web l.24229) sets the `init_` three from `prev_graf` as each
    // `line_break` starts, and §891 (l.26144) reads them only there, in
    // the same call, copying them to `cur_lang`, `l_hyf` and `r_hyf`
    // before the hyphenation pass; its language whatsits (§1362, §1363,
    // l.36007, l.36018) change them only after that. Every other reader
    // sets `cur_lang` first: `new_hyph_exceptions` (§934, l.26912),
    // `new_patterns` (§960, l.27382), `new_graf` (§1091, l.29930) and
    // `resume_after_display` (§1200, l.31412). e-TeX's `hyph_index` is
    // set by `set_hyph_index` after each (l.26145, l.26914, l.26917,
    // l.36019) and read only by `set_lc_code` in the same command. A
    // replayed paragraph leaves them as the previous one left them.
    "init_cur_lang",
    "init_l_hyf",
    "init_r_hyf",
    "cur_lang",
    "l_hyf",
    "r_hyf",
    "hyph_index",
    "pdf_stream_length",
    // pdfTeX's per-page lists: reset as `pdf_ship_out` begins ("Reset
    // resource lists"), flushed as it ends, not reset then
    "pdf_obj_list",
    "pdf_xform_list",
    "pdf_ximage_list",
    "pdf_annot_list",
    "pdf_link_list",
    "pdf_dest_list",
    "pdf_bead_list",
    "pdf_font_list",
    "pdf_append_list_arg",
    "ff",
    "last_tokens_string",
    "tmp_w",
];

impl<O: Space, N: Space> Iso<'_, O, N> {
    /// Every root of both states, queued or compared.
    fn roots(&mut self) {
        let (o, n) = (&self.o, &self.n);
        // the static heads' links
        let heads = [
            (CONTRIB_HEAD, K::List),
            (PAGE_HEAD, K::List),
            (HOLD_HEAD, K::List),
            (ADJUST_HEAD, K::List),
            (PRE_ADJUST_HEAD, K::List),
            (ALIGN_HEAD, K::List),
            (TEMP_HEAD, K::List),
            (BACKUP_HEAD, K::Chain),
        ];
        let mut q = vec![];
        for (h, k) in heads {
            // Three scratch heads' links are dead between two commands, where
            // every checkpoint is taken (`big_switch`, changes/checkpoint.ch;
            // no procedure that uses them is on the stack there), so the
            // convergence test does not follow them. pdftex.web reads each
            // only after writing it in the same command:
            // * `link(temp_head)`: `macro_call` sets it before scanning each
            //   argument (and `runaway` prints it only while that scan is
            //   matching); `str_toks` and `the_toks` set it, and their
            //   callers (`ins_the_toks`, `conv_toks`, the pdfTeX string
            //   primitives, `show_whatever`, the `\edef` expansion loop)
            //   read it at once; `mlist_to_hlist` sets it, and its callers
            //   read the hlist at once; `line_break` moves the paragraph
            //   there and `post_line_break` (with e-TeX's LR nodes)
            //   consumes it; `prune_page_top`, `insert_dollar_sign` and
            //   e-TeX's `scan_general_text` set it before they read it.
            // * `link(backup_head)`: `scan_keyword` sets it to null before
            //   it stores the tokens it matched there, and backs them up or
            //   flushes them before it returns; `expand` saves and restores
            //   it around a nested expansion (§366).
            // * `link(hold_head)`: the scan of an alignment's templates sets
            //   it to null before each (§783, §784), `init_span`'s periodic
            //   preamble makes a list there and takes it (§794), `fin_align`
            //   reads it only where it appended to it (§808), `reconstitute`
            //   sets it to null first (§906) and `fire_up` too (§1014, read
            //   in §1017 before the output routine starts); `runaway` prints
            //   it only inside a template's scan.
            // Each is left pointing at the list it last held, freed or
            // reused since (a paragraph's line, the matched keyword's
            // tokens): after an edit the runs had different nodes there,
            // and every later test failed until the allocations met again
            // (plain-100: 33 pages re-typeset per keystroke instead of 2;
            // P6-HYPEROPT). `hold_head`'s is most often an alignment's last
            // template: tokens, walked here as nodes, whose cells' source
            // positions are what the memory held before, so a read point's
            // comparison failed on equal states and *Infinite Descent*'s
            // first key typeset up to 13 pages before its own (INF-FIRST).
            if matches!(h, TEMP_HEAD | BACKUP_HEAD | HOLD_HEAD) && self.scratch_heads_dead {
                continue;
            }
            // The migration heads' links are dead the same way while their
            // tails are null (#2264). `hpack` writes `link(adjust_tail)` as
            // it moves material there, and pdftex.web reads `link(adjust_head)`
            // and `link(pre_adjust_head)` only where the tail is not the head
            // (tex.web §888 a paragraph's line, §1076 `box_end` after §1085's
            // `\hbox`, §1205 a display after §1199's `hpack`), in the command
            // that set the tail to the head; the tail is null again by the
            // command's end (alignments' `fin_col` uses `cur_tail` and its
            // own head instead). Each link is left pointing at the
            // material it last moved (a paragraph's `\vadjust`, freed with
            // its box since): two paths that freed it at different places
            // differed there (BOX-MEMO's verifier, a false difference).
            if (h == ADJUST_HEAD || h == PRE_ADJUST_HEAD)
                && self.scratch_heads_dead
                && o.sc("adjust_tail") == NULL
                && n.sc("adjust_tail") == NULL
                && o.sc("pre_adjust_tail") == NULL
                && n.sc("pre_adjust_tail") == NULL
            {
                continue;
            }
            // Inside an alignment the preamble (`link(align_head)`) alternates
            // tabskip glue and alignrecords, whose `info` is `end_span` or a
            // span list, not a node type (tex.web §770, §801): this walk does
            // not know them. BOX-MEMO's verifier (`align_by_words`), which
            // compares a call's two paths from one state, takes the preamble
            // by its words instead: neither path made it, so its nodes are at
            // the same places in both, and a word either path changed there
            // is left unexplained by any pairing and reported. (The
            // convergence test still walks it, and fails, as before.)
            if h == ALIGN_HEAD
                && ALIGN_BY_WORDS.with(|c| c.get())
                && o.sc("align_ptr") != NULL
                && n.sc("align_ptr") != NULL
            {
                continue;
            }
            q.push((k, rh(o.mem(h)), rh(n.mem(h))));
        }
        let _ = (ACTIVE, END_SPAN, NULL_LIST, LIG_TRICK, HI_MEM_STAT_MIN);
        for (k, a, b) in q {
            self.ptr(k, a, b);
        }
        // Walk these lists first. The page builder's lists hold the page
        // being built, which is where a run that has not converged yet
        // usually differs (the rest of a reflowed paragraph); queued with
        // the other roots they were walked last, after every macro body in
        // `eqtb`, so a failing test cost a whole walk. Whether the walk
        // succeeds does not depend on its order: a pair is made where both
        // states reach a node from the same place, and reaching it again
        // from elsewhere only checks the pairing (`pair`).
        self.run();
        if self.err.is_some() {
            return;
        }
        // the static words themselves compare equal apart from those links
        for p in HI_MEM_STAT_MIN..=MEM_TOP {
            let (x, y) = (self.o.mem(p), self.n.mem(p));
            // `info(end_span)` is scratch, dead between two commands like
            // the scratch heads' links (the convergence test): only
            // `fin_align` reads it, after setting it to the preamble's next
            // record ("Update width entry for spanned columns": `s:=end_span;
            // info(s):=p`), and leaves it pointing there once the preamble is
            // freed. After an edit the runs had their preambles at different
            // places, and every test failed until a spanned alignment put
            // them at the same one (lane COLD-OPEN: a persisted S₁ and its
            // fill from S₀). Its link, `max_quarterword+1` since
            // initialization, still compares.
            let (x, y) = if p == END_SPAN && self.scratch_heads_dead {
                (rh(x) as u64, rh(y) as u64)
            } else {
                (x, y)
            };
            if (p == OMIT_TEMPLATE || p == END_SPAN || p == NULL_LIST) && x != y {
                fail!(self, "static word {p} differs");
            }
        }
        self.cover_static();
        // the page insertions (§980): a circular list from page_ins_head
        self.page_ins();
        // eqtb
        self.eqtb();
        self.save_stack();
        self.nest();
        self.input();
        self.arrays();
        self.intrinsics();
        let in_align = self.o.sc("align_ptr") != NULL;
        self.eq(
            "align_ptr null",
            in_align as i32,
            (self.n.sc("align_ptr") != NULL) as i32,
        );
        let page_empty = self.o.sc("page_contents") == 0;
        self.eq(
            "page_contents",
            self.o.sc("page_contents"),
            self.n.sc("page_contents"),
        );
        for &(name, k) in ROOT_SCALARS {
            let (a, b) = (self.o.sc(name), self.n.sc(name));
            // alignment state is live only inside an alignment; the best
            // break only while the page has contents
            let dead = (!in_align
                && matches!(
                    name,
                    "cur_align"
                        | "cur_span"
                        | "cur_loop"
                        | "cur_tail"
                        | "cur_pre_tail"
                        | "cur_head"
                        | "cur_pre_head"
                ))
                || (page_empty && name == "best_page_break");
            if dead {
                continue;
            }
            if name == "cur_head" || name == "cur_pre_head" {
                self.ptr(K::Head, a, b);
                continue;
            }
            match k {
                Some(k) => self.ptr(k, a, b),
                None => {
                    if name == "last_glue" {
                        let max_halfword = EMPTY_FLAG;
                        if a == max_halfword || b == max_halfword {
                            self.eq("last_glue", a, b);
                        } else {
                            self.ptr(K::Glue, a, b);
                        }
                    } else {
                        self.later(name, a, b);
                    }
                }
            }
        }
    }

    fn cover_static(&mut self) {
        // the one-word dummy at lo_mem_max (tex.web §164)
        let (lo, ln) = (self.o.sc("lo_mem_max"), self.n.sc("lo_mem_max"));
        if Self::in_mem(lo) {
            set(&mut self.cov_o, lo);
        }
        if Self::in_mem(ln) {
            set(&mut self.cov_n, ln);
        }
        for p in MEM_BOT..=LO_MEM_STAT_MAX {
            set(&mut self.cov_o, p);
            set(&mut self.cov_n, p);
        }
        for p in HI_MEM_STAT_MIN..=MEM_TOP {
            set(&mut self.cov_o, p);
            set(&mut self.cov_n, p);
        }
        // the static glue specs: reference counts and values
        for g in (MEM_BOT..=LO_MEM_STAT_MAX).step_by(4) {
            let _ = self.pair(g, g);
            for k in 0..4 {
                let (x, y) = (self.o.mem(g + k), self.n.mem(g + k));
                if (lh(x), rh(x)) != (lh(y), rh(y)) {
                    fail!(self, "static glue {g} differs");
                }
            }
        }
    }

    fn page_ins(&mut self) {
        let (mut a, mut b) = (rh(self.o.mem(PAGE_INS_HEAD)), rh(self.n.mem(PAGE_INS_HEAD)));
        let _ = self.pair(PAGE_INS_HEAD, PAGE_INS_HEAD);
        let mut steps = 0;
        while a != PAGE_INS_HEAD || b != PAGE_INS_HEAD {
            if a == PAGE_INS_HEAD || b == PAGE_INS_HEAD || steps > 1 << 20 {
                fail!(self, "the page insertion lists differ");
            }
            steps += 1;
            match self.pair(a, b) {
                None => fail!(self, "page insertion {a}/{b} paired inconsistently"),
                Some(false) => fail!(self, "page insertion list loops"),
                Some(true) => {}
            }
            self.cover(a, b, 4);
            let (x, y) = (self.o.mem(a), self.n.mem(b));
            self.eq("page insertion type/box", lh(x), lh(y));
            // (an overflowed class's only: `broken_ptr` and `broken_ins` are
            // read only when `type(r)=split_up`, tex.web §986 and §1021,
            // and an `inserting` record holds there what `get_node` left,
            // §1008-§1009: memory the allocation order decides)
            let (x1, y1) = (self.o.mem(a + 1), self.n.mem(b + 1));
            if b0(x) == SPLIT_UP {
                self.later("broken_ptr", rh(x1), rh(y1));
                self.later("broken_ins", lh(x1), lh(y1));
            }
            let (x2, y2) = (self.o.mem(a + 2), self.n.mem(b + 2));
            self.later("last_ins_ptr", rh(x2), rh(y2));
            self.later("best_ins_ptr", lh(x2), lh(y2));
            let (x3, y3) = (self.o.mem(a + 3), self.n.mem(b + 3));
            self.eq("page insertion height", int(x3), int(y3));
            a = rh(x);
            b = rh(y);
        }
    }

    /// An eqtb word below `int_base` (or one saved on the save stack for
    /// position `p`): eq_type, eq_level and equiv, the equiv followed by
    /// its eq_type (`eq_destroy`, §275 and e-TeX).
    fn eqtb_word(&mut self, x: u64, y: u64) {
        let (t, ty) = (b0(x), b0(y));
        self.eq("eq_type", t, ty);
        self.eq("eq_level", b1(x), b1(y));
        self.equiv(t, rh(x), rh(y));
    }

    /// The `equiv` fields `a` (O) and `b` (N) of an entry of `eq_type` `t`
    /// (equal in both).
    fn equiv(&mut self, t: i32, a: i32, b: i32) {
        match t {
            CALL..=LONG_OUTER_CALL => self.ptr(K::Tok, a, b),
            GLUE_REF => self.ptr(K::Glue, a, b),
            SHAPE_REF => self.ptr(K::Shape, a, b),
            BOX_REF => self.ptr(K::Node, a, b),
            TOKS_REGISTER | REGISTER if !(MEM_BOT..=LO_MEM_STAT_MAX).contains(&a) => {
                self.later("sparse register", a, b)
            }
            _ => self.eq("equiv", a, b),
        }
    }

    /// The guarded intrinsics' recordings (`crate::intrinsics`): every word
    /// of `intr_data` they can read again (`intrinsics::live_words`), the
    /// `mem` pointers among them (a watch record's wanted non-macro
    /// meaning, a `K_DEF` value) followed like `eqtb`'s, everything else
    /// compared exactly, including the token store that holds copies of the
    /// lists a recording read or defined (#2039: no recording holds a node
    /// of `mem`). The rest of `intr_data`
    /// is dead (nothing reads it before writing it). `intr_state` is
    /// compared word for word outside the walk (`incr::dead_word` knows
    /// its scratch), and so are `intr_watch`, `intr_cand` and `intr_seen`,
    /// which hold no pointers.
    fn intrinsics(&mut self) {
        let l = self.o.l;
        if l.intr_state == usize::MAX || l.intr_data == usize::MAX {
            return;
        }
        let slot = crate::intrinsics::REC_SLOT;
        let (ro, rn) = (
            self.o.i32_at(l.intr_state, slot),
            self.n.i32_at(l.intr_state, slot),
        );
        if ro != 0 || rn != 0 {
            // its scratch (`intr_pre`, the list tail) holds pointers the
            // walk does not follow
            fail!(self, "a recording is in progress ({ro}, {rn})");
        }
        // (the same words in both: their bookkeeping is plain values)
        let (mut live, mut live_n) = (vec![], vec![]);
        let ro = crate::intrinsics::live_words(
            &|i| self.o.i32_at(l.intr_state, i),
            &|i| self.o.i32_at(l.intr_data, i),
            &mut |w| live.push(w),
        );
        let rn = crate::intrinsics::live_words(
            &|i| self.n.i32_at(l.intr_state, i),
            &|i| self.n.i32_at(l.intr_data, i),
            &mut |w| live_n.push(w),
        );
        if let Err(e) = ro.and(rn) {
            fail!(self, "{e}");
        }
        if live != live_n {
            fail!(self, "the intrinsics' recordings differ in shape");
        }
        use crate::intrinsics::LiveWord;
        for w in live {
            let ao = |s: &Self, i: usize| s.o.i32_at(l.intr_data, i);
            let an = |s: &Self, i: usize| s.n.i32_at(l.intr_data, i);
            match w {
                LiveWord::Value(i) => {
                    let v = ao(self, i);
                    self.eq("intrinsics word", v, an(self, i));
                    if self.dead_cs(v) || self.dead_tok(v) {
                        fail!(self, "an intrinsics word may name a control sequence whose name differs ({v})");
                    }
                }
                LiveWord::Equiv { ty, at: i } => {
                    let t = ao(self, ty);
                    self.eq("intrinsics eq_type", t, an(self, ty));
                    self.equiv(t, ao(self, i), an(self, i));
                }
            }
            if self.err.is_some() {
                return;
            }
        }
    }

    fn eqtb(&mut self) {
        // regions 1 to 4, and tex.ch's control sequences above `eqtb_size`
        let (ho, hn) = (self.o.sc("hash_high"), self.n.sc("hash_high"));
        // (under the strings rule the names past the lower one are dead in
        // both, `strings`: undefined, as is every slot never used)
        if self.strs.is_none() {
            self.eq("hash_high", ho, hn);
        }
        let high = EQTB_SIZE + 1..=EQTB_SIZE + ho.max(hn);
        // (the restricted walk: only the entries in chunks either state
        // wrote, `restricted`)
        let ps: Vec<i32> = match &self.written {
            None => (1..INT_BASE).chain(high).collect(),
            // (`toks_first`: every entry but a macro's in a chunk neither
            // state wrote, the same word in both)
            Some(w) if self.toks_only => {
                let base = self.o.l.eqtb;
                (1..INT_BASE)
                    .chain(high)
                    .filter(|&p| {
                        let c = (base + (p as usize - 1) * 8) >> CHUNK_SHIFT;
                        let written = w.get(c >> 6).is_some_and(|x| x >> (c & 63) & 1 == 1);
                        written || {
                            let (x, y) = (self.o.eqtb(p), self.n.eqtb(p));
                            x != y || !matches!(b0(x), CALL..=LONG_OUTER_CALL) || marked_head(rh(x))
                        }
                    })
                    .collect()
            }
            Some(w) => {
                let base = self.o.l.eqtb;
                // (entries are whole words inside a chunk: the region and
                // the chunks are 8-aligned)
                debug_assert!(base.is_multiple_of(8) && CHUNK_BYTES.is_multiple_of(8));
                let mut ps = vec![];
                for (i, &x) in w.iter().enumerate() {
                    let mut x = x;
                    while x != 0 {
                        let c = i * 64 + x.trailing_zeros() as usize;
                        x &= x - 1;
                        let (lo, hi) = (c << CHUNK_SHIFT, (c + 1) << CHUNK_SHIFT);
                        if hi <= base {
                            continue;
                        }
                        let first = (lo.max(base) - base).div_ceil(8) as i32 + 1;
                        let last = ((hi - base) / 8) as i32;
                        ps.extend(
                            (first..=last)
                                .filter(|p| (1..INT_BASE).contains(p) || high.contains(p)),
                        );
                    }
                }
                ps.extend_from_slice(&self.boxes_in);
                ps
            }
        };
        let exempt = EXEMPT.with(|c| c.borrow().clone());
        for p in ps {
            let (x, y) = (self.o.eqtb(p), self.n.eqtb(p));
            if !exempt.is_empty() && exempt.contains(&p) {
                self.exempt_entry(p, x, y);
                if self.err.is_some() {
                    return;
                }
                continue;
            }
            if x == y {
                let t = b0(x);
                let pointer = matches!(t, CALL..=LONG_OUTER_CALL | GLUE_REF | SHAPE_REF | BOX_REF)
                    || (matches!(t, TOKS_REGISTER | REGISTER)
                        && !(MEM_BOT..=LO_MEM_STAT_MAX).contains(&rh(x)));
                if !pointer {
                    continue;
                }
            }
            self.eqtb_word(x, y);
            if self.err.is_some() {
                return;
            }
        }
        let _ = (GLUE_BASE, LOCAL_BASE);
    }

    /// AUX-SHIFT (`with_exempt`): entry `p`, `x` in O and `y` in N, is
    /// not paired: each must be a macro whose body no other reference
    /// holds, and the cells of each body are covered in its own state.
    fn exempt_entry(&mut self, p: i32, x: u64, y: u64) {
        for (w, old) in [(x, true), (y, false)] {
            if !matches!(b0(w), CALL..=LONG_OUTER_CALL) {
                fail!(self, "exempt entry {p} is not a macro ({})", b0(w));
            }
            let head = rh(w);
            if !Self::in_mem(head) || head == NULL {
                fail!(self, "exempt entry {p}: no body ({head})");
            }
            let mem = |s: &Self, q: i32| if old { s.o.mem(q) } else { s.n.mem(q) };
            if lh(mem(self, head)) != NULL {
                fail!(self, "exempt entry {p}: its body has other references");
            }
            let mut cells = vec![];
            let mut q = head;
            while q != NULL {
                if !Self::in_mem(q) || cells.len() > 1 << 20 {
                    fail!(self, "exempt entry {p}: a body ends outside mem");
                }
                cells.push(q);
                q = rh(mem(self, q));
            }
            let cov = if old {
                &mut self.cov_o
            } else {
                &mut self.cov_n
            };
            for q in cells {
                set(cov, q);
            }
        }
    }

    /// The restricted walk: the nodes the `eqtb` entries it leaves out (in
    /// chunks `written` lacks, the same word in both states) point at, by
    /// `mem` address. A structure is shared through its first node (a
    /// token list's reference count, a glue specification's, a shape's), so
    /// a node the full walk would pair with itself through such an entry
    /// and the restricted walk might pair with another address through
    /// another root is one of these (review of #2211, REVIEW-C2 M1: a
    /// replay that swaps which of two macros shares a third's list).
    ///
    /// A box register there is not left out but listed for the walk
    /// (`boxes_in`): what a box reaches is not shared through the box node
    /// alone (a glue node's specification, a mark's or a write's list are
    /// shared with other lists and registers), so the full walk's pairing
    /// of those with themselves through the box is kept only by walking it.
    fn left_out_heads(&self, written: &[u64]) -> (Vec<u64>, Vec<i32>) {
        let words = (MEM_TOP as usize + 64) / 64 + 1;
        let mut h = vec![0u64; words];
        let mut boxes = vec![];
        let ho = self.o.sc("hash_high").max(self.n.sc("hash_high"));
        let base = self.o.l.eqtb;
        for p in (1..INT_BASE).chain(EQTB_SIZE + 1..=EQTB_SIZE + ho) {
            let off = base + (p as usize - 1) * 8;
            let c = off >> CHUNK_SHIFT;
            if written.get(c >> 6).is_some_and(|x| x >> (c & 63) & 1 == 1) {
                continue;
            }
            let x = self.o.eqtb(p);
            let t = b0(x);
            let q = rh(x);
            if t == BOX_REF {
                if q != NULL {
                    boxes.push(p);
                }
                continue;
            }
            let pointer = matches!(t, CALL..=LONG_OUTER_CALL | GLUE_REF | SHAPE_REF)
                || (matches!(t, TOKS_REGISTER | REGISTER)
                    && !(MEM_BOT..=LO_MEM_STAT_MAX).contains(&q));
            if pointer && Self::in_mem(q) {
                set(&mut h, q);
            }
        }
        (h, boxes)
    }

    /// `toks_first`'s walk: the first cells of the macro bodies of the
    /// `eqtb` entries in chunks `written` lacks (the same word in both
    /// states), by `mem` address.
    fn left_out_toks(&self, written: &[u64]) -> Vec<u64> {
        let words = (MEM_TOP as usize + 64) / 64 + 1;
        let mut h = vec![0u64; words];
        let ho = self.o.sc("hash_high").max(self.n.sc("hash_high"));
        let base = self.o.l.eqtb;
        for p in (1..INT_BASE).chain(EQTB_SIZE + 1..=EQTB_SIZE + ho) {
            let c = (base + (p as usize - 1) * 8) >> CHUNK_SHIFT;
            if written.get(c >> 6).is_some_and(|x| x >> (c & 63) & 1 == 1) {
                continue;
            }
            let (x, y) = (self.o.eqtb(p), self.n.eqtb(p));
            if x == y
                && matches!(b0(x), CALL..=LONG_OUTER_CALL)
                && Self::in_mem(rh(x))
                && !marked_head(rh(x))
            {
                set(&mut h, rh(x));
            }
        }
        h
    }

    /// Whether the body of a macro `toks_first`'s walk left out has one of
    /// `cells`, which differ between the states and which the walk reached
    /// in neither. The new state's lists answer for both: a body starts at
    /// the same cell in both, so the first of its cells that differs is in
    /// both lists.
    fn left_out_holds(&self, cells: &[i32]) -> bool {
        let Some(heads) = &self.left_out else {
            return false;
        };
        let mut want = vec![0u64; heads.len()];
        for &p in cells {
            set(&mut want, p);
        }
        // (no list is longer than the region: a loop is no text)
        let mut left = MEM_TOP as usize;
        for (w, &bits) in heads.iter().enumerate() {
            let mut bits = bits;
            while bits != 0 {
                let head = (w * 64) as i32 + bits.trailing_zeros() as i32;
                bits &= bits - 1;
                let mut q = rh(self.n.mem(head));
                while Self::in_mem(q) && q != 0 {
                    if bit(&want, q) || left == 0 {
                        return true;
                    }
                    left -= 1;
                    q = rh(self.n.mem(q));
                }
            }
        }
        false
    }

    /// The save stack, group by group as `show_save_groups` reads it:
    /// above each group's boundary its restore entries, below it e-TeX's
    /// saved line and the group's own saved words.
    fn save_stack(&mut self) {
        let (so, sn) = (self.o.sc("save_ptr"), self.n.sc("save_ptr"));
        self.eq("save_ptr", so, sn);
        let (bo, bn) = (self.o.sc("cur_boundary"), self.n.sc("cur_boundary"));
        self.eq("cur_boundary", bo, bn);
        let (go, gn) = (self.o.sc("cur_group"), self.n.sc("cur_group"));
        self.eq("cur_group", go, gn);
        if self.err.is_some() {
            return;
        }
        let etex = self.o.sc("eTeX_mode") == 1;
        let mut lvl = self.n.sc("cur_level");
        let mut top = so; // the entries of the current group are below this
        let mut bnd = bo;
        let mut grp = go;
        let mut p = self.o.sc("nest_ptr");
        let mut a: i32 = 1;
        let mut steps = 0;
        loop {
            steps += 1;
            if steps > 100_000 {
                fail!(self, "save stack groups do not end");
            }
            // restore entries: (bnd, top)
            self.restore_entries(bnd + 1, top);
            if self.err.is_some() || grp == BOTTOM_LEVEL {
                return;
            }
            // the group's saved words below its boundary
            let mut m;
            loop {
                m = if p >= 0 && p <= self.o.sc("nest_ptr") {
                    if p == self.o.sc("nest_ptr") {
                        let r: list_state_record = rec_from(&self.o.sc_bytes("cur_list"));
                        r.mode_field
                    } else {
                        self.o.nest(p).mode_field
                    }
                } else {
                    VMODE
                };
                if p > 0 {
                    p -= 1;
                } else {
                    m = VMODE;
                }
                if m != HMODE {
                    break;
                }
            }
            let extras = match grp {
                SIMPLE_GROUP | SEMI_SIMPLE_GROUP => {
                    p += 1;
                    0
                }
                HBOX_GROUP | ADJUSTED_HBOX_GROUP | VBOX_GROUP | VTOP_GROUP => 3,
                ALIGN_GROUP => {
                    if a == 0 {
                        a = 1;
                        2
                    } else {
                        if p >= a {
                            p -= a;
                        }
                        a = 0;
                        0
                    }
                }
                NO_ALIGN_GROUP => {
                    p += 1;
                    a = -1;
                    0
                }
                OUTPUT_GROUP | MATH_LEFT_GROUP => 0,
                // Each of these owns a nest level (`push_math`, `push_nest`),
                // which the walk above has passed: `show_save_groups` goes
                // on from the next one down without `incr(p)` (pdftex.web,
                // "math_group: goto found2", and the same for
                // `disc_group`, `math_choice_group` and `insert_group`).
                // With the `incr`, a math group in a display read the
                // display's level as inline math's below it, took the `$$`
                // for an `\eqno`, and misread the save stack below
                // (`\label` in `equation`: full-100, sweep budget-d's
                // verify mode).
                MATH_GROUP | DISC_GROUP | MATH_CHOICE_GROUP => 1,
                // pdfTeX's `begin_insert_or_adjust` saves two words, the
                // insertion number and `\vadjust pre`'s flag (pdftex.web
                // `save_ptr := save_ptr + 2`, and `- 2` at the group's end;
                // `show_save_groups` still reads TeX's one). With one, the
                // flag was read as the enclosing group's restore entry
                // (lane AUDIT-MATH: "save entry 5 of type 123" for a call
                // replayed in a footnote)
                INSERT_GROUP => 2,
                VCENTER_GROUP => 2,
                MATH_SHIFT_GROUP => {
                    let inner_mm =
                        p >= 0 && p < self.o.sc("nest_ptr") && self.o.nest(p).mode_field == MMODE;
                    if m != MMODE && inner_mm {
                        1
                    } else {
                        0
                    }
                }
                _ => fail!(self, "unknown group code {grp}"),
            };
            let base = bnd - if etex { 1 } else { 0 };
            if etex {
                let (x, y) = (self.o.save(bnd - 1), self.n.save(bnd - 1));
                let tag = self.line_tag(self.n.l.ls_grp_tag, lvl, 255);
                self.eq_line("saved line", tag, int(x), int(y));
            }
            lvl -= 1;
            for k in 1..=extras {
                let (x, y) = (self.o.save(base - k), self.n.save(base - k));
                if grp == MATH_GROUP {
                    // a pointer to a field of a noad
                    self.deferred_fields.push((int(x), int(y)));
                } else {
                    self.eq("saved group word", int(x), int(y));
                }
            }
            let (bx, by) = (self.o.save(bnd), self.n.save(bnd));
            if b0(bx) != LEVEL_BOUNDARY || bx != by {
                fail!(
                    self,
                    "save stack boundary at {bnd} differs or is no boundary"
                );
            }
            top = base - extras;
            grp = b1(bx);
            bnd = rh(bx);
        }
    }

    /// Typed entries in `[lo, hi)` (§268): read from the top.
    fn restore_entries(&mut self, lo: i32, hi: i32) {
        let mut t = hi - 1;
        while t >= lo {
            let (x, y) = (self.o.save(t), self.n.save(t));
            let ty = b0(x);
            self.eq("save type", ty, b0(y));
            self.eq("save level", b1(x), b1(y));
            match ty {
                RESTORE_OLD_VALUE => {
                    self.eq("saved position", rh(x), rh(y));
                    let pos = rh(x);
                    if self.dead_cs(pos) {
                        fail!(
                            self,
                            "a group restores a control sequence whose name differs"
                        );
                    }
                    let (sx, sy) = (self.o.save(t - 1), self.n.save(t - 1));
                    if !(INT_BASE..=EQTB_SIZE).contains(&pos) {
                        self.eqtb_word(sx, sy);
                    } else {
                        self.eq("saved value", int(sx), int(sy));
                    }
                    t -= 2;
                }
                RESTORE_ZERO | INSERT_TOKEN => {
                    self.eq("save index", rh(x), rh(y));
                    let v = rh(x);
                    if (ty == RESTORE_ZERO && self.dead_cs(v))
                        || (ty == INSERT_TOKEN && self.dead_tok(v))
                    {
                        fail!(
                            self,
                            "a group's entry names a control sequence whose name differs"
                        );
                    }
                    t -= 1;
                }
                RESTORE_SA => {
                    self.ptr(K::SaChain, rh(x), rh(y));
                    t -= 1;
                }
                _ => fail!(self, "save entry {t} of type {ty}"),
            }
            if self.err.is_some() {
                return;
            }
        }
    }

    fn nest_record(&mut self, k: i32, x: &list_state_record, y: &list_state_record) {
        self.eq("mode", x.mode_field, y.mode_field);
        self.eq("prev_graf", x.pg_field, y.pg_field);
        let tag = self.line_tag(self.n.l.ls_nest_tag, k, i32::MAX);
        self.eq_line("mode_line", tag, x.ml_field, y.ml_field);
        self.ptr(K::List, x.head_field, y.head_field);
        self.later("tail", x.tail_field, y.tail_field);
        let m = x.mode_field.abs();
        let (ax, ay) = (x.aux_field.to_bits(), y.aux_field.to_bits());
        match m {
            HMODE => {
                // LR_save: an LR stack
                self.ptr(K::Lr, x.eTeX_aux_field, y.eTeX_aux_field);
                self.eq("space_factor", lh(ax), lh(ay));
                self.eq("clang", rh(ax), rh(ay));
            }
            MMODE => {
                if x.mode_field == MMODE {
                    // LR_box: a display's prototype box
                    self.ptr(K::Node, x.eTeX_aux_field, y.eTeX_aux_field);
                } else {
                    // delim_ptr: into the current mlist
                    self.later("delim_ptr", x.eTeX_aux_field, y.eTeX_aux_field);
                }
                // incompleat_noad
                self.ptr(K::Node, int(ax), int(ay));
            }
            _ => {
                self.eq("eTeX_aux", x.eTeX_aux_field, y.eTeX_aux_field);
                self.eq("prev_depth", int(ax), int(ay));
            }
        }
    }

    fn nest(&mut self) {
        let (po, pn) = (self.o.sc("nest_ptr"), self.n.sc("nest_ptr"));
        self.eq("nest_ptr", po, pn);
        if self.err.is_some() {
            return;
        }
        for k in 0..po {
            let (x, y) = (self.o.nest(k), self.n.nest(k));
            self.nest_record(k, &x, &y);
        }
        let x: list_state_record = rec_from(&self.o.sc_bytes("cur_list"));
        let y: list_state_record = rec_from(&self.n.sc_bytes("cur_list"));
        self.nest_record(po, &x, &y);
    }

    /// Input level `k` (`input_ptr` for `cur_input`) of both states.
    fn input_record(&mut self, k: i32, x: &in_state_record, y: &in_state_record) {
        let dormant = DORMANT.with(|c| c.get());
        // (`with_dormant`: a dormant level's `limit`, or a stale copy above it)
        let skip_limit = dormant >= 0 && k >= dormant;
        self.eq("input state", x.state_field, y.state_field);
        self.eq("input index", x.index_field, y.index_field);
        if x.state_field != TOKEN_LIST && x.name_field > 19 && y.name_field > 19 {
            // a file level's name: its file name's string (pdftex.web §303:
            // 0 the terminal, up to 17 a `\read`, 18 and 19 `\scantokens`)
            self.same_str("input name", x.name_field, y.name_field);
        } else if x.state_field == TOKEN_LIST && x.index_field != MACRO {
            // (not a macro's token list: `begin_token_list` never sets
            // `name`, which keeps the level below's, and TeX reads it only
            // for a macro's, pdftex.web §314. A file's below, opened after
            // the edit, has another string number in each run when their
            // string counts differ: review lane x-review-6)
        } else {
            // (a token list's: the control sequence of the macro it runs)
            self.eq("input name", x.name_field, y.name_field);
            if x.state_field == TOKEN_LIST && self.dead_cs(x.name_field) {
                fail!(
                    self,
                    "an input level names a control sequence whose name differs"
                );
            }
        }
        self.eq(
            "input synctex tag",
            x.synctex_tag_field,
            y.synctex_tag_field,
        );
        self.eq(
            "input synctex node tag",
            x.synctex_node_tag_field,
            y.synctex_node_tag_field,
        );
        if x.state_field == TOKEN_LIST {
            let t = x.index_field;
            if t >= MACRO {
                self.ptr(K::Tok, x.start_field, y.start_field);
            } else if t == U_TEMPLATE || t == V_TEMPLATE {
                // a template of the preamble
                self.later("template", x.start_field, y.start_field);
            } else {
                self.ptr(K::Chain, x.start_field, y.start_field);
            }
            self.later("loc", x.loc_field, y.loc_field);
            if t == MACRO {
                self.eq("param_start", x.limit_field, y.limit_field);
            } else if !skip_limit {
                self.eq("limit", x.limit_field, y.limit_field);
            }
            let _ = PARAMETER;
        } else {
            self.eq("start", x.start_field, y.start_field);
            self.eq("loc", x.loc_field, y.loc_field);
            if !(skip_limit && k == dormant) {
                self.eq("limit", x.limit_field, y.limit_field);
            }
        }
    }

    fn input(&mut self) {
        let (po, pn) = (self.o.sc("input_ptr"), self.n.sc("input_ptr"));
        self.eq("input_ptr", po, pn);
        if self.err.is_some() {
            return;
        }
        for k in 0..po {
            let (x, y) = (self.o.input(k), self.n.input(k));
            self.input_record(k, &x, &y);
        }
        let x: in_state_record = rec_from(&self.o.sc_bytes("cur_input"));
        let y: in_state_record = rec_from(&self.n.sc_bytes("cur_input"));
        self.input_record(po, &x, &y);
        let (qo, qn) = (self.o.sc("param_ptr"), self.n.sc("param_ptr"));
        self.eq("param_ptr", qo, qn);
        for k in 0..qo.max(0) as usize {
            let (a, b) = (
                self.o.i32_at(self.o.l.param_stack, k),
                self.n.i32_at(self.n.l.param_stack, k),
            );
            self.ptr(K::Chain, a, b);
        }
    }

    fn arrays(&mut self) {
        let l = self.o.l;
        // cur_mark[0..4] (the Rust array starts at top_mark_code = 0)
        for k in 0..5 {
            let (a, b) = (self.o.i32_at(l.cur_mark, k), self.n.i32_at(l.cur_mark, k));
            self.ptr(K::Tok, a, b);
        }
        // disc_ptr[copy_code..vsplit_code], at Rust indices 0..3 (code - 1;
        // the array has three elements, generated/globals.rs). etex.ch
        // names them tail_page_disc, page_disc and split_disc. The two
        // discard lists are owned; tail_page_disc is the last node of
        // page_disc's list, a pointer into it. The page builder reads it
        // only when page_disc is not null (it appends there, e-TeX's
        // "Recycle node p"), and nothing resets it when the list goes:
        // `fire_up` (and the end of an output routine) flush page_disc,
        // and \pagediscards moves it, leaving tail_page_disc at a freed
        // node or at a node of another list. So it is dead while
        // page_disc is null (#2433: walked as an owned list it read a
        // freed node, whose free-list links two correct paths leave
        // differently, a false `box dimension differs` / `synctex tag
        // differs`).
        let disc = |s: &Self, k: usize| (s.o.i32_at(l.disc_ptr, k), s.n.i32_at(l.disc_ptr, k));
        let (page_disc, split_disc) = (disc(self, 1), disc(self, 2));
        self.ptr(K::List, page_disc.0, page_disc.1);
        self.ptr(K::List, split_disc.0, split_disc.1);
        if page_disc != (NULL, NULL) {
            let (a, b) = disc(self, 0);
            self.later("tail_page_disc", a, b);
        }
        // sa_root[int_val..mark_val]
        for k in 0..=MARK_VAL as usize {
            let (a, b) = (self.o.i32_at(l.sa_root, k), self.n.i32_at(l.sa_root, k));
            self.ptr(K::SaIdx(1), a, b);
        }
        // if_stack[0..in_open]: the conditional at each file level
        let io = self.o.sc("in_open");
        for k in 0..=io.max(0) as usize {
            let (a, b) = (self.o.i32_at(l.if_stack, k), self.n.i32_at(l.if_stack, k));
            self.later("if_stack", a, b);
        }
        // font_glue[font_base..font_ptr]
        let fp = self.o.sc("font_ptr");
        self.eq("font_ptr", fp, self.n.sc("font_ptr"));
        for i in 0..=fp.max(0) as usize {
            // (`font_at` is the same in both, or the states differ)
            let k = self.o.i32_at(l.font_at, i) as usize;
            let (a, b) = (self.o.i32_at(l.font_glue, k), self.n.i32_at(l.font_glue, k));
            self.ptr(K::Glue, a, b);
        }
        // hyph_list[0..hyph_size]
        let hs = self
            .o
            .l
            .scalars
            .get("hyph_size")
            .map(|_| self.o.sc("hyph_size"))
            .unwrap_or(0);
        let _ = hs;
        let n_hyph = self.hyph_len;
        for k in 0..n_hyph {
            // a list only where the slot holds a word (hyph_word 0: empty,
            // its list pointer stale)
            let (wo, wn) = (self.o.i32_at(l.hyph_word, k), self.n.i32_at(l.hyph_word, k));
            if wo == 0 || wn == 0 {
                self.eq("hyph_word", wo, wn);
            } else {
                self.same_str("hyph_word", wo, wn);
            }
            if wo == 0 {
                continue;
            }
            let (a, b) = (self.o.i32_at(l.hyph_list, k), self.n.i32_at(l.hyph_list, k));
            self.ptr(K::Hyph, a, b);
        }
        // pdfTeX's link stack
        let lp = self.o.sc("pdf_link_stack_ptr");
        self.eq("pdf_link_stack_ptr", lp, self.n.sc("pdf_link_stack_ptr"));
        let size = std::mem::size_of::<crate::generated::types::pdf_link_stack_record>();
        for k in 1..=lp.max(0) as usize {
            let rx: crate::generated::types::pdf_link_stack_record =
                rec_from(&self.o.bytes_at(l.pdf_link_stack + k * size, size));
            let ry: crate::generated::types::pdf_link_stack_record =
                rec_from(&self.n.bytes_at(l.pdf_link_stack + k * size, size));
            self.eq("link nesting level", rx.nesting_level, ry.nesting_level);
            self.ptr(K::Node, rx.link_node, ry.link_node);
            self.later("ref_link_node", rx.ref_link_node, ry.ref_link_node);
        }
        self.objects();
    }

    /// pdfTeX's objects that point into mem: raw objects' data, forms'
    /// boxes and token lists, images' attributes, annotations, links,
    /// destinations, threads and beads (`obj_aux`, `pdf_mem`).
    fn objects(&mut self) {
        let l = self.o.l;
        let op = self.o.sc("obj_ptr");
        self.eq("obj_ptr", op, self.n.sc("obj_ptr"));
        let sp = self.o.sc("sys_obj_ptr");
        self.eq("sys_obj_ptr", sp, self.n.sc("sys_obj_ptr"));
        if self.err.is_some() {
            return;
        }
        // each type's list: head_tab[t] (the Rust array starts at 1)
        for t in 1..=crate::generated::consts::pdf_objtype_max {
            let (mut ko, mut kn) = (
                self.o.i32_at(l.head_tab, t as usize - 1),
                self.n.i32_at(l.head_tab, t as usize - 1),
            );
            let mut steps = 0;
            loop {
                // OBJ-RENUMBER: rows the convergence puts in are left out
                // (`crate::objrows::check` compared the lists without them)
                while ko != 0 && skipped_row(ko) && steps <= 1 << 24 {
                    steps += 1;
                    ko = self.o.obj(ko).int1;
                }
                while kn != 0 && skipped_row(kn) && steps <= 1 << 24 {
                    steps += 1;
                    kn = self.n.obj(kn).int1;
                }
                if ko == 0 && kn == 0 {
                    break;
                }
                steps += 1;
                if ko != kn || steps > 1 << 24 {
                    fail!(self, "object lists of type {t} differ");
                }
                let (eo, en) = (self.o.obj(ko), self.n.obj(kn));
                if eo.int0 < 0 && en.int0 < 0 && renumbering() {
                    // OBJ-RENUMBER: a row named another text in each pool
                    // is put in, under the old pool's string for the text
                    if !self.same_name(-eo.int0, -en.int0) {
                        RENAMED.with(|c| c.borrow_mut().rows.push((ko, t)));
                    }
                } else if eo.int0 < 0 && en.int0 < 0 {
                    // a named object: minus its name's string number
                    self.same_str("obj_info", -eo.int0, -en.int0);
                } else {
                    self.eq("obj_info", eo.int0, en.int0);
                }
                self.eq("obj_os_idx", eo.int3, en.int3);
                self.object(t, &eo, &en);
                if self.err.is_some() {
                    return;
                }
                ko = eo.int1;
                kn = en.int1;
            }
        }
    }

    fn pdf_mem<S: Space>(&self, s: &St<S>, k: i32) -> i32 {
        s.i32_at(s.l.pdf_mem, k as usize)
    }

    fn object(&mut self, t: i32, eo: &obj_entry, en: &obj_entry) {
        const OUTLINE: i32 = 4;
        const DEST: i32 = 5;
        const STRUCT_DEST: i32 = 6;
        const OBJ: i32 = 7;
        const XFORM: i32 = 8;
        const XIMAGE: i32 = 9;
        const THREAD: i32 = 10;
        let (ao, an) = (eo.int4, en.int4);
        match t {
            DEST | STRUCT_DEST => {
                // obj_dest_ptr: null while the destination is undefined;
                // else its whatsit, in a list until the page with it is
                // written, after which only its being non-null is read
                // (pdf_fix_dest)
                self.eq(
                    "obj_dest_ptr null",
                    (ao == NULL) as i32,
                    (an == NULL) as i32,
                );
                if eo.int2 < 0 {
                    self.later("obj_dest_ptr", ao, an);
                }
            }
            // obj_thread_first: an index into pdf_mem
            THREAD => self.eq("obj_thread_first", ao, an),
            OBJ | XFORM | XIMAGE | OUTLINE => {
                // obj_aux: a pdf_mem block (its index is data)
                self.eq("obj_data_ptr", ao, an);
                if ao <= 0 || eo.int2 > -1 {
                    return;
                }
                let po = |s: &Self, k: i32| (s.pdf_mem(&s.o, ao + k), s.pdf_mem(&s.n, an + k));
                match t {
                    OBJ => {
                        // data (a token list or string), is_stream,
                        // stream_attr, is_file
                        let (x, y) = po(self, 0);
                        let (sx, sy) = po(self, 1);
                        self.eq("obj is_stream", sx, sy);
                        let (fx, fy) = po(self, 3);
                        self.eq("obj is_file", fx, fy);
                        self.ptr(K::Chain, x, y);
                        let (x, y) = po(self, 2);
                        self.ptr(K::Chain, x, y);
                    }
                    XFORM => {
                        for k in 0..3 {
                            let (x, y) = po(self, k);
                            self.eq("xform dimension", x, y);
                        }
                        let (x, y) = po(self, 3);
                        self.ptr(K::Node, x, y);
                        for k in 4..6 {
                            let (x, y) = po(self, k);
                            self.ptr(K::Chain, x, y);
                        }
                    }
                    XIMAGE => {
                        for k in 0..3 {
                            let (x, y) = po(self, k);
                            self.eq("ximage dimension", x, y);
                        }
                        let (x, y) = po(self, 3);
                        self.ptr(K::Chain, x, y);
                        let (x, y) = po(self, 4);
                        self.eq("ximage data", x, y);
                    }
                    _ => {
                        // outlines: the title is an object number, the
                        // links are object numbers, the attributes a token
                        // list (or 0)
                        for k in 0..8 {
                            let (x, y) = po(self, k);
                            if k == 7 {
                                self.ptr(K::Chain, x, y);
                            } else {
                                self.eq("outline field", x, y);
                            }
                        }
                    }
                }
            }
            _ => self.eq("obj_aux", ao, an),
        }
    }
}

// ---------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------

impl<O: Space, N: Space> Iso<'_, O, N> {
    fn finish(&mut self) {
        self.run();
        if self.err.is_some() {
            return;
        }
        let deferred = std::mem::take(&mut self.deferred);
        for (what, a, b) in deferred {
            if a == NULL && b == NULL {
                continue;
            }
            match self.partner(a) {
                Some(p) if p == b => {}
                Some(_) => fail!(self, "{what}: {a} is paired with another node than {b}"),
                None => {
                    // not reached by the walk: only the same address in both
                    // states is safe, and only for a static head -- or, for
                    // BOX-MEMO's verifier (`align_by_words`), anywhere: its
                    // two states come from one, so an address not reached
                    // holds what it held there unless a path wrote it, and
                    // a word a path wrote that no pairing explains is
                    // reported by the word comparison (the templates and
                    // the alignment's pointers into the preamble, which it
                    // compares by its words)
                    let by_words = ALIGN_BY_WORDS.with(|c| c.get());
                    if !(a == b && (by_words || a >= HI_MEM_STAT_MIN || a <= LO_MEM_STAT_MAX)) {
                        // (perhaps into a macro body left out)
                        self.toks_failed();
                        fail!(self, "{what}: {a}/{b} points at nothing the walk reached");
                    }
                }
            }
        }
        let fields = std::mem::take(&mut self.deferred_fields);
        for (a, b) in fields {
            let ok = (1..=5).any(|k| self.partner(a - k) == Some(b - k));
            if !ok {
                fail!(self, "a saved math field {a}/{b} is not in paired noads");
            }
        }
    }
}

/// The display list's side table for [`Iso::check`]: the chunks of it either
/// run wrote since the restore target (a bitmap by chunk), and how to get
/// the old run's value of some of them (`Globals::pending_old_chunks`).
pub struct SideOld<'a> {
    pub written: &'a [u64],
    pub fetch: &'a mut OldChunks<'a>,
}

/// The old run's chunks `cs` by chunk (`None`: stopped for newer work).
pub type OldChunks<'a> = dyn FnMut(&[u32]) -> Result<Option<HashMap<u32, Vec<u64>>>, String> + 'a;

/// The entry points (the walk's types are chosen here).
impl<'a> Iso<'a, Old<'a>, Live<'a>> {
    /// Compare O (the old run's checkpoint, through `d`) with the live state.
    /// `Ok(nodes compared)` or `Err(why not the same)`. `bad_mem` are the
    /// differing mem words left by the byte comparison: each must lie in a
    /// cell the walk compared in both states, or free in both.
    #[allow(clippy::too_many_arguments)]
    pub fn check(
        g: &Globals,
        d: &ChunkDiff,
        slots: &[ScalarSlot],
        free_o: Option<&[u64]>,
        free_n: Option<&[u64]>,
        bad_mem: &[usize],
        side: Option<SideOld<'a>>,
        hyph_len: usize,
        dest_dims_dead: bool,
        strs: Option<&StrDiff>,
        stop: &'a mut dyn FnMut() -> bool,
    ) -> Result<usize, String> {
        DEAD_CELLS.with(|c| c.set(0));
        let l = Layout::new(g, slots);
        let live = Live {
            bytes: g.arena.bytes(),
        };
        let old = Old {
            table: d.table(&g.arena),
            d,
            g,
        };
        let o = St {
            sp: &old,
            l: &l,
            hi_mem_min: 0,
        };
        let n = St {
            sp: &live,
            l: &l,
            hi_mem_min: 0,
        };
        let (ho, hn) = (o.sc("hi_mem_min"), n.sc("hi_mem_min"));
        let o = St {
            hi_mem_min: ho,
            ..o
        };
        let n = St {
            hi_mem_min: hn,
            ..n
        };
        let mut w = Iso::new(o, n);
        w.hyph_len = hyph_len;
        w.dest_dims_dead = dest_dims_dead;
        w.scratch_heads_dead = true;
        w.equal_tokens = true;
        w.stop = Some(stop);
        let mut fetch = None;
        if let Some(sd) = side {
            w.side_written = Some(sd.written);
            fetch = Some(sd.fetch);
        }
        // Token lists (macro bodies, token registers: most of what the walk
        // reads, and seldom where a run that has not converged differs)
        // last: first every other structure, then the side table's entries
        // of the nodes, which a token list never adds to. A failing test
        // then usually stops before the macro bodies (full-100: a reflowed
        // page's glue, a node of the edited line). As for the page builder's
        // lists first (`roots`), the outcome does not depend on the order:
        // the pairs are those both states reach from the same places, and a
        // token list's walk reads and pairs only its own tokens.
        if RESTRICTED.with(|c| c.get()) {
            let mut v = vec![0u64; g.arena.chunks().div_ceil(64)];
            for c in d.written() {
                v[c as usize >> 6] |= 1 << (c & 63);
            }
            let (heads, boxes) = w.left_out_heads(&v);
            w.left_out = Some(heads);
            w.boxes_in = boxes;
            w.written = Some(v);
        } else if TOKS_LEFT_OUT.with(|c| c.get()) && strs.is_none() {
            // (`toks_first`)
            let mut v = vec![0u64; g.arena.chunks().div_ceil(64)];
            for c in d.written() {
                v[c as usize >> 6] |= 1 << (c & 63);
            }
            w.left_out = Some(w.left_out_toks(&v));
            w.written = Some(v);
            w.toks_only = true;
        }
        if let Some(sd) = strs {
            w.strings(sd);
            if let Some(e) = w.err {
                return Err(e);
            }
        }
        w.toks_later = Some(Vec::new());
        w.roots();
        if w.err.is_none() {
            w.run();
        }
        if let Some(e) = w.err {
            return Err(e);
        }
        // The old run's side-table entries of the live nodes in chunks
        // either run wrote: those chunks alone rewound.
        if let Some(fetch) = fetch.filter(|_| !w.side_later.is_empty()) {
            let l = w.n.l;
            let mut cs: Vec<u32> = w
                .side_later
                .iter()
                .filter_map(|&(a, _)| l.side_chunk(a))
                .collect();
            cs.sort_unstable();
            cs.dedup();
            let Some(old) = fetch(&cs)? else {
                return Err(STOPPED.into());
            };
            for &(a, sn) in &w.side_later {
                let (off, _) = l.dl_side;
                let at = off + a as usize * 8;
                let c = (at >> CHUNK_SHIFT) as u32;
                let so = old[&c][(at & (CHUNK_BYTES - 1)) >> 3];
                if !crate::displaylist::same_place(so, sn) {
                    return Err(format!(
                        "a node's source position differs ({} vs {}; {})",
                        place_name(so),
                        place_name(sn),
                        node_name(&w.n, a)
                    ));
                }
            }
        }
        let toks = w.toks_later.take().unwrap_or_default();
        w.todo.extend(toks);
        w.finish();
        w.strings_after();
        if let Some(e) = w.err {
            return Err(e);
        }
        // Dead cells (INFDESC-883): allocated cells no root reaches and
        // nothing outside the walk points at (`garbage`), computed once per
        // side when a differing word needs it; newer work stops it.
        let dead_rule = dead_cells_enabled() && !ALIGN_BY_WORDS.with(|c| c.get());
        let mut never = || false;
        let stop: &mut dyn FnMut() -> bool = match w.stop.take() {
            Some(s) => s,
            None => &mut never,
        };
        // (outer: computed yet; inner: the free lists could be read)
        type Dead = Option<Option<Vec<u64>>>;
        let (mut dead_o, mut dead_n): (Dead, Dead) = (None, None);
        let mut n_dead = 0usize;
        // (`toks_first`: the one-word region of either state, where the
        // bodies left out lie)
        let toks_from = w.o.hi_mem_min.min(w.n.hi_mem_min);
        // (... and the differing cells there that look dead in both, which
        // the cells of a body left out do too)
        let mut unreached: Vec<i32> = vec![];
        for &p in bad_mem {
            let p = p as i32;
            // (a word past the walk's range: nothing explains it)
            if !Self::in_mem(p) {
                return Err(format!("mem[{p}] differs outside the walked range"));
            }
            let mut ok_o = bit(&w.cov_o, p) || free_o.is_some_and(|f| bit(f, p));
            let mut ok_n = bit(&w.cov_n, p) || free_n.is_some_and(|f| bit(f, p));
            if w.toks_only
                && !(ok_o && ok_n)
                && p >= toks_from
                && w.left_out.as_ref().is_some_and(|h| bit(h, p))
            {
                w.toks_failed();
                return Err(format!(
                    "mem[{p}] differs, the first cell of a macro body the walk left out"
                ));
            }
            if !(ok_o && ok_n) && dead_rule {
                if w.toks_only && !ok_o && !ok_n && p >= toks_from {
                    unreached.push(p);
                }
                if !ok_o {
                    if dead_o.is_none() {
                        dead_o = Some(match free_o {
                            Some(f) => Some(
                                garbage(&g.arena.regions, &w.o, &w.cov_o, f, None, stop)
                                    .ok_or_else(|| STOPPED.to_string())?,
                            ),
                            None => None,
                        });
                    }
                    ok_o = dead_o.as_ref().unwrap().as_ref().is_some_and(|d| bit(d, p));
                }
                if !ok_n {
                    if dead_n.is_none() {
                        dead_n = Some(match free_n {
                            Some(f) => Some(
                                garbage(&g.arena.regions, &w.n, &w.cov_n, f, None, stop)
                                    .ok_or_else(|| STOPPED.to_string())?,
                            ),
                            None => None,
                        });
                    }
                    ok_n = dead_n.as_ref().unwrap().as_ref().is_some_and(|d| bit(d, p));
                }
                if ok_o && ok_n {
                    n_dead += 1;
                }
            }
            if !(ok_o && ok_n) {
                // (the cells left unreached can make more cells live)
                w.toks_failed();
                if dead_rule && std::env::var_os("FLASHTEX_DEAD_CELLS_WHY").is_some() {
                    if let (false, Some(f)) = (ok_o, free_o) {
                        eprint!("[dead-cells] old: ");
                        garbage(&g.arena.regions, &w.o, &w.cov_o, f, Some(p), &mut || false);
                    }
                    if let (false, Some(f)) = (ok_n, free_n) {
                        eprint!("[dead-cells] new: ");
                        garbage(&g.arena.regions, &w.n, &w.cov_n, f, Some(p), &mut || false);
                    }
                }
                return Err(format!(
                    "mem[{p}] differs outside what the walk compared ({})",
                    if ok_o { "new" } else { "old" }
                ));
            }
        }
        if !unreached.is_empty() && w.left_out_holds(&unreached) {
            w.toks_failed();
            return Err("the text of a macro the walk left out differs".into());
        }
        DEAD_CELLS.with(|c| c.set(n_dead));
        Ok(w.nodes)
    }

    /// Walk the live state alone and sort the allocated cells no root
    /// reaches (`free` = the free cells) into leaked ones -- nothing points
    /// at the node they belong to but other unreached cells or data (hash
    /// texts, token values, font and character codes) -- and missed ones,
    /// which something the walk did not follow points at: a missing root
    /// or node field. Returns (nodes walked, missed cells (at most `max`),
    /// missed count, leaked count).
    pub fn classify_unreached(
        g: &Globals,
        slots: &[ScalarSlot],
        free: &[u64],
        hyph_len: usize,
        max: usize,
    ) -> Result<(usize, Vec<i32>, usize, usize), String> {
        let l = Layout::new(g, slots);
        let live = Live {
            bytes: g.arena.bytes(),
        };
        let o = St {
            sp: &live,
            l: &l,
            hi_mem_min: g.hi_mem_min,
        };
        let n = St {
            sp: &live,
            l: &l,
            hi_mem_min: g.hi_mem_min,
        };
        let mut w = Iso::new(o, n);
        w.hyph_len = hyph_len;
        w.roots();
        w.finish();
        if let Some(e) = w.err {
            return Err(e);
        }
        let unreached = |p: i32| !bit(&w.cov_o, p) && !bit(free, p);
        let cells: Vec<i32> = (MEM_BOT..=g.lo_mem_max)
            .chain(g.hi_mem_min..=g.mem_end)
            .filter(|&p| unreached(p))
            .collect();
        if cells.is_empty() {
            return Ok((w.nodes, vec![], 0, 0));
        }
        // Every 32-bit value in the space that is an unreached cell, and
        // where it is: which unreached cells something reaches.
        let mut target = vec![0u64; (MEM_TOP as usize + 64) / 64 + 1];
        for &p in &cells {
            set(&mut target, p);
        }
        let bytes = g.arena.bytes();
        let mut pointed_from_outside = vec![0u64; target.len()];
        let refs_dbg = std::env::var_os("FLASHTEX_CHECKMEM_REFS").is_some();
        let mut first_ref: HashMap<i32, String> = HashMap::new();
        let data_region = |name: &str| {
            matches!(
                name,
                "xord"
                    | "xchr"
                    | "str_pool"
                    | "str_start"
                    | "font_info"
                    | "trie_trl"
                    | "trie_tro"
                    | "trie_trc"
                    | "trie"
                    | "hyf_next"
                    | "hyf_num"
                    | "hyf_distance"
                    | "buffer"
                    | "pdf_op_buf"
                    | "pdf_os_buf"
                    | "hash"
                    | "prim"
                    | "trick_buf"
                    | "dvi_buf"
                    | "(scalars)"
            )
        };
        let mem_off = l.mem;
        for c in 0..g.arena.chunks() {
            if !g.arena.touched(c) {
                continue;
            }
            let base = c * CHUNK_BYTES;
            for k in (0..CHUNK_BYTES).step_by(4) {
                let off = base + k;
                let v = i32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
                if !Self::in_mem(v) || !bit(&target, v) {
                    continue;
                }
                let (r, rel) = g.arena.region_at(off);
                if r.name == "mem" {
                    let cell = ((off - mem_off) / 8) as i32;
                    let high = (off - mem_off) % 8 == 4;
                    // from another unreached cell, from a free cell, or from
                    // the info half of a one-word node (a token, a character)
                    if unreached(cell) || bit(free, cell) || (high && cell >= g.hi_mem_min) {
                        continue;
                    }
                } else if r.name == "(scalars)" {
                    // a scalar the walk holds dead (a stale pointer)
                    let name = slots
                        .iter()
                        .rev()
                        .find(|s| s.off <= rel)
                        .map_or("", |s| s.name);
                    if DEAD_SCALARS.contains(&name) {
                        continue;
                    }
                } else if data_region(r.name) {
                    continue;
                }
                set(&mut pointed_from_outside, v);
                if refs_dbg && first_ref.len() < 1 << 16 {
                    let what = if r.name == "(scalars)" {
                        slots
                            .iter()
                            .rev()
                            .find(|s| s.off <= rel)
                            .map_or(String::new(), |s| s.name.to_string())
                    } else {
                        format!(
                            "{}[{}]+{}",
                            r.name,
                            rel / r.elem.max(1),
                            rel % r.elem.max(1)
                        )
                    };
                    first_ref.entry(v).or_insert(what);
                }
            }
        }
        if refs_dbg {
            let mut shown = 0;
            let mut prev = MEM_BOT - 2;
            for &p in &cells {
                let start = !(p > MEM_BOT && p - 1 == prev);
                prev = p;
                if let Some(w) = first_ref.get(&p) {
                    if shown < 40 {
                        shown += 1;
                        let ws: Vec<String> = (p..p + 4)
                            .map(|q| format!("{:#018x}", g.mem[q as usize].to_bits()))
                            .collect();
                        eprintln!(
                            "[checkmem]   missed {p}{} <- {w}: {}",
                            if start { " (run start)" } else { "" },
                            ws.join(" ")
                        );
                    }
                }
            }
        }
        // A node is referenced at its first cell; an unreached cell counts as
        // missed if the start of its run of unreached cells is referenced.
        let mut missed = vec![];
        let (mut n_missed, mut n_leaked) = (0usize, 0usize);
        let mut run_missed = false;
        for &p in &cells {
            if !(p > MEM_BOT && unreached(p - 1)) {
                run_missed = false;
            }
            if bit(&pointed_from_outside, p) {
                run_missed = true;
            }
            if run_missed {
                n_missed += 1;
                if missed.len() < max {
                    missed.push(p);
                }
            } else {
                n_leaked += 1;
            }
        }
        Ok((w.nodes, missed, n_missed, n_leaked))
    }

    /// Walk the live state alone: the allocated cells no root reaches
    /// (`free` = the free cells), at most `max` of them, with the count.
    pub fn walk_one(
        g: &Globals,
        slots: &[ScalarSlot],
        free: &[u64],
        hyph_len: usize,
        max: usize,
    ) -> Result<(usize, Vec<i32>, usize), String> {
        let l = Layout::new(g, slots);
        let live = Live {
            bytes: g.arena.bytes(),
        };
        let o = St {
            sp: &live,
            l: &l,
            hi_mem_min: g.hi_mem_min,
        };
        let n = St {
            sp: &live,
            l: &l,
            hi_mem_min: g.hi_mem_min,
        };
        let mut w = Iso::new(o, n);
        w.hyph_len = hyph_len;
        w.roots();
        w.finish();
        if let Some(e) = w.err {
            return Err(e);
        }
        let mut missed = vec![];
        let mut count = 0;
        let hi_end = g.mem_end;
        let mut ranges: Vec<(i32, i32)> = vec![];
        for p in (MEM_BOT..=g.lo_mem_max).chain(g.hi_mem_min..=hi_end) {
            if !bit(&w.cov_o, p) && !bit(free, p) {
                count += 1;
                if missed.len() < max {
                    missed.push(p);
                }
                match ranges.last_mut() {
                    Some(r) if r.1 + 1 == p => r.1 = p,
                    _ => ranges.push((p, p)),
                }
            }
        }
        if std::env::var_os("FLASHTEX_CHECKMEM_RANGES").is_some() {
            let roots: Vec<String> = (0..7)
                .map(|k| {
                    let r = g.sa_root[k];
                    format!("{k}:{r}:{}", if r > 0 { bit(&w.head_o, r) } else { false })
                })
                .collect();
            eprintln!("[checkmem]   sa_root {}", roots.join(" "));
            let lo: Vec<String> = ranges
                .iter()
                .take(80)
                .map(|&(a, b)| {
                    let x = g.mem[a as usize].to_bits();
                    format!("{a}-{b}[t{} s{} l{}]", b0(x), b1(x), rh(x))
                })
                .collect();
            eprintln!("[checkmem]   {} ranges: {}", ranges.len(), lo.join(" "));
        }
        Ok((w.nodes, missed, count))
    }
}

/// Debugging `checkmem`: where in the live space a 32-bit value equal to
/// one of `targets` appears (array and element, or scalar), at most `max`.
pub fn who_points(g: &Globals, slots: &[ScalarSlot], targets: &[i32], max: usize) -> Vec<String> {
    let bytes = g.arena.bytes();
    let mut out = vec![];
    for c in 0..g.arena.chunks() {
        if !g.arena.touched(c) {
            continue;
        }
        let base = c * CHUNK_BYTES;
        for k in (0..CHUNK_BYTES).step_by(4) {
            let off = base + k;
            let v = i32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
            if targets.contains(&v) {
                let (r, rel) = g.arena.region_at(off);
                if matches!(
                    r.name,
                    "xord"
                        | "xchr"
                        | "str_pool"
                        | "str_start"
                        | "font_info"
                        | "trie_trl"
                        | "trie_tro"
                        | "trie_trc"
                        | "buffer"
                        | "pdf_op_buf"
                        | "pdf_os_buf"
                ) {
                    continue;
                }
                let what = if r.name == "(scalars)" {
                    slots
                        .iter()
                        .rev()
                        .find(|s| s.off <= rel)
                        .map(|s| s.name.to_string())
                        .unwrap_or_default()
                } else {
                    format!(
                        "{}[{}]+{}",
                        r.name,
                        rel / r.elem.max(1),
                        rel % r.elem.max(1)
                    )
                };
                out.push(format!("{v}@{what}"));
                if out.len() >= max {
                    return out;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The strings rule (#2835) compares every `str_number` global by its
    /// text: each one the generated declarations name is in its lists.
    #[test]
    fn strings_globals_are_listed() {
        let src = include_str!("generated/globals.rs");
        let mut missing = vec![];
        for line in src.lines() {
            let t = line.trim();
            let Some(rest) = t.strip_prefix("pub ") else {
                continue;
            };
            let Some((name, ty)) = rest.split_once(": ") else {
                continue;
            };
            let ty = ty.trim_end_matches(',');
            if ty == "str_number" || ty == "crate::arena::Arr<str_number>" {
                let listed = STR_SCALARS.contains(&name)
                    || STR_ARRAYS.contains(&name)
                    || STR_COUNTS.contains(&name);
                if !listed {
                    missing.push(name.to_string());
                }
            }
        }
        assert!(
            missing.is_empty(),
            "str_number globals not listed: {missing:?}"
        );
    }

    const INSERTING: i32 = crate::generated::consts::inserting;

    /// A word space holding only the words a test puts in `mem` (every
    /// other word 0).
    #[derive(Default)]
    struct Words(HashMap<usize, u64>);

    impl Space for Words {
        fn word(&self, off: usize) -> u64 {
            self.0.get(&off).copied().unwrap_or(0)
        }
    }

    impl Words {
        fn put(&mut self, p: i32, w: u64) {
            self.0.insert(p as usize * 8, w);
        }
    }

    fn hh(b0: i32, b1: i32, rh: i32) -> u64 {
        ((b0 as u64) << 48) | ((b1 as u64 & 0xFFFF) << 32) | rh as u32 as u64
    }

    fn halves(lh: i32, rh: i32) -> u64 {
        ((lh as u32 as u64) << 32) | rh as u32 as u64
    }

    /// `mem` at offset 0, nothing else.
    fn layout() -> Layout {
        let none = usize::MAX;
        Layout {
            mem: 0,
            eqtb: none,
            save_stack: none,
            nest: none,
            input_stack: none,
            param_stack: none,
            cur_mark: none,
            font_glue: none,
            font_at: none,
            hyph_list: none,
            hyph_word: none,
            disc_ptr: none,
            sa_root: none,
            if_stack: none,
            pdf_mem: none,
            obj_tab: none,
            head_tab: none,
            pdf_link_stack: none,
            intr_state: none,
            intr_data: none,
            ls_nest_tag: none,
            ls_grp_tag: none,
            ls_cond_tag: none,
            str_pool: none,
            str_start: none,
            hash: none,
            dest_names: none,
            regions: HashMap::new(),
            dl_side: (none, 0),
            scalars: HashMap::new(),
        }
    }

    /// A page insertion list of one record at `r` (class 100, height 10pt)
    /// of `kind`, its `broken_ptr` and `broken_ins` as given.
    fn page_ins_list(r: i32, kind: i32, broken_ptr: i32, broken_ins: i32) -> Words {
        let mut w = Words::default();
        w.put(PAGE_INS_HEAD, hh(0, 0, r));
        w.put(r, hh(kind, 100, PAGE_INS_HEAD));
        w.put(r + 1, halves(broken_ins, broken_ptr));
        w.put(r + 2, halves(NULL, NULL));
        w.put(r + 3, 10 << 16);
        w
    }

    fn compare(o: &Words, n: &Words) -> Result<(), String> {
        let l = layout();
        let so = St {
            sp: o,
            l: &l,
            hi_mem_min: HI_MEM_STAT_MIN,
        };
        let sn = St {
            sp: n,
            l: &l,
            hi_mem_min: HI_MEM_STAT_MIN,
        };
        let mut w = Iso::new(so, sn);
        w.page_ins();
        w.finish();
        w.err.map_or(Ok(()), Err)
    }

    /// Walk the structure of kind `k` at `a` in O and at `b` in N.
    fn compare_at(k: K, o: &Words, a: i32, n: &Words, b: i32) -> Result<(), String> {
        let l = layout();
        let so = St {
            sp: o,
            l: &l,
            hi_mem_min: HI_MEM_STAT_MIN,
        };
        let sn = St {
            sp: n,
            l: &l,
            hi_mem_min: HI_MEM_STAT_MIN,
        };
        let mut w = Iso::new(so, sn);
        w.todo.push((k, a, b));
        w.finish();
        w.err.map_or(Ok(()), Err)
    }

    /// An empty hbox at `p`: 10pt wide, 1pt deep, 2pt high, shifted by
    /// `shift` (sp), its glue sign and order the halves of `sign_order`.
    fn hbox_at(p: i32, shift: i32, sign_order: i32) -> Words {
        let mut w = Words::default();
        w.put(p, hh(HLIST, 0, NULL));
        w.put(p + 1, 10 << 16);
        w.put(p + 2, 1 << 16);
        w.put(p + 3, 2 << 16);
        w.put(p + 4, shift as u32 as u64);
        w.put(p + 5, halves(sign_order, NULL));
        w
    }

    /// The walk compares every field of the nodes it pairs (DESIGN.md
    /// §5.3): two states whose lists sit at other addresses are the same
    /// only when each node holds the same values. A box's shift
    /// (`shift_amount`, its fourth dimension) and its glue sign and order
    /// are read by `ship_out` and `\showbox`.
    #[test]
    fn a_relocated_box_is_compared_field_by_field() {
        let same = compare_at(
            K::List,
            &hbox_at(1000, 0, 0),
            1000,
            &hbox_at(2000, 0, 0),
            2000,
        );
        assert_eq!(same, Ok(()));
        let e = compare_at(
            K::List,
            &hbox_at(1000, 0, 0),
            1000,
            &hbox_at(2000, 3 << 16, 0),
            2000,
        )
        .expect_err("boxes shifted differently");
        assert!(e.contains("box dimension"), "{e}");
        let e = compare_at(
            K::List,
            &hbox_at(1000, 0, 0),
            1000,
            &hbox_at(2000, 0, 1 << 16),
            2000,
        )
        .expect_err("boxes with another glue sign");
        assert!(e.contains("glue order/sign"), "{e}");
    }

    /// A glue specification's three dimensions, its shrink too.
    #[test]
    fn a_relocated_glue_spec_is_compared_field_by_field() {
        let spec = |p: i32, shrink: i32| {
            let mut w = Words::default();
            w.put(p, halves(0, 1));
            w.put(p + 1, 5 << 16);
            w.put(p + 2, 1 << 16);
            w.put(p + 3, shrink as u32 as u64);
            w
        };
        assert_eq!(
            compare_at(
                K::Glue,
                &spec(1000, 1 << 15),
                1000,
                &spec(2000, 1 << 15),
                2000
            ),
            Ok(())
        );
        let e = compare_at(
            K::Glue,
            &spec(1000, 1 << 15),
            1000,
            &spec(2000, 1 << 14),
            2000,
        )
        .expect_err("glue specs that shrink differently");
        assert!(e.contains("glue component"), "{e}");
    }

    /// A mark node's class (e-TeX's `\marks`): `\topmarks`, `\firstmarks` and
    /// `\botmarks` of one class never see another class's marks.
    #[test]
    fn a_relocated_marks_class_is_compared() {
        let mark = |p: i32, class: i32| {
            let mut w = Words::default();
            w.put(p, hh(MARK, 0, NULL));
            w.put(p + 1, halves(class, NULL));
            w
        };
        assert_eq!(
            compare_at(K::List, &mark(1000, 3), 1000, &mark(2000, 3), 2000),
            Ok(())
        );
        let e = compare_at(K::List, &mark(1000, 3), 1000, &mark(2000, 4), 2000)
            .expect_err("marks of different classes");
        assert!(e.contains("mark class"), "{e}");
    }

    /// A `\parshape` of n lines holds 2n words after its size: each line's
    /// indentation and length, the last line's length too.
    #[test]
    fn a_relocated_parshape_is_compared_to_its_last_word() {
        let shape = |p: i32, last: i32| {
            let mut w = Words::default();
            w.put(p, halves(2, NULL));
            w.put(p + 1, 1 << 16);
            w.put(p + 2, 100 << 16);
            w.put(p + 3, 2 << 16);
            w.put(p + 4, last as u32 as u64);
            w
        };
        assert_eq!(
            compare_at(
                K::Shape,
                &shape(1000, 90 << 16),
                1000,
                &shape(2000, 90 << 16),
                2000
            ),
            Ok(())
        );
        let e = compare_at(
            K::Shape,
            &shape(1000, 90 << 16),
            1000,
            &shape(2000, 80 << 16),
            2000,
        )
        .expect_err("shapes whose last line differs");
        assert!(e.contains("shape entry"), "{e}");
    }

    /// The fields of an `inserting` record hold what `get_node` left
    /// (tex.web §1008-§1009) and are never read: two runs whose records
    /// differ there only are the same state (it failed before `506b33c4a`:
    /// "broken_ptr: ... points at nothing the walk reached").
    #[test]
    fn an_inserting_records_stale_broken_fields_are_not_compared() {
        let o = page_ins_list(1000, INSERTING, 4_677_821, 2_345_678);
        let n = page_ins_list(1000, INSERTING, 3_122_334, 1_234_567);
        assert_eq!(compare(&o, &n), Ok(()));
    }

    /// A `split_up` record's are read where its class is broken (tex.web
    /// §1021): different ones are different states.
    #[test]
    fn a_split_up_records_broken_fields_are_compared() {
        let o = page_ins_list(1000, SPLIT_UP, 4_677_821, 2_345_678);
        let n = page_ins_list(1000, SPLIT_UP, 3_122_334, 1_234_567);
        let e = compare(&o, &n).expect_err("split_up records with different broken fields");
        assert!(e.contains("broken_"), "{e}");
        // ... and equal ones (pointing at nothing the walk reaches here) are
        // still followed: the same address in both is not enough
        let o = page_ins_list(1000, SPLIT_UP, 4_000, 4_001);
        let n = page_ins_list(1000, SPLIT_UP, 4_000, 4_001);
        assert!(compare(&o, &n).is_err());
        // (and an `inserting` record with null fields, as always)
        let o = page_ins_list(1000, INSERTING, NULL, NULL);
        assert_eq!(compare(&o, &o), Ok(()));
    }

    // INFDESC-883's dead cells (`garbage`). The space: `mem` cells 0..=LO_MAX
    // and HI_MIN..=MEM_END, the scalars that bound them after mem, and a
    // `pdf_mem` region (words the walk does not interpret here) after
    // those.
    const LO_MAX: i32 = 5000;
    const HI_MIN: i32 = 9000;
    const MEM_END: i32 = 9999;
    const SCALARS: usize = (MEM_TOP as usize + 1) * 8;
    const STACK: usize = SCALARS + 64;

    fn dead_space() -> (Words, Layout, Vec<crate::arena::RegionInfo>) {
        let mut l = layout();
        let mut w = Words::default();
        for (k, (name, v)) in [
            ("lo_mem_max", LO_MAX),
            ("hi_mem_min", HI_MIN),
            ("mem_end", MEM_END),
        ]
        .into_iter()
        .enumerate()
        {
            l.scalars.insert(name, (SCALARS + k * 8, 4));
            w.0.insert(SCALARS + k * 8, v as u32 as u64);
        }
        let regions = vec![
            crate::arena::RegionInfo {
                name: "mem",
                off: 0,
                bytes: SCALARS,
                elem: 8,
            },
            crate::arena::RegionInfo {
                name: "pdf_mem",
                off: STACK,
                bytes: 64,
                elem: 4,
            },
        ];
        (w, l, regions)
    }

    /// What `garbage` finds dead in `w`, where the walk reached `reached`
    /// and every other cell but `alloc` is free.
    fn dead_of(
        w: &Words,
        l: &Layout,
        regions: &[crate::arena::RegionInfo],
        alloc: &[i32],
    ) -> Vec<u64> {
        let words = (MEM_TOP as usize + 64) / 64 + 1;
        let (cov, mut free) = (vec![0u64; words], vec![0u64; words]);
        for p in (MEM_BOT..=LO_MAX).chain(HI_MIN..=MEM_END) {
            if !alloc.contains(&p) {
                set(&mut free, p);
            }
        }
        let s = St {
            sp: w,
            l,
            hi_mem_min: HI_MIN,
        };
        garbage(regions, &s, &cov, &free, None, &mut || false).expect("never stopped")
    }

    /// A line's end TeX leaked (pdfTeX does, for a link broken across lines:
    /// pdflatex's `\tracingstats=2` shows the words never given back): a
    /// `\rightskip` glue node and the character before it, which nothing
    /// points at. Its cells are dead, so a convergence test may ignore
    /// their words (before INFDESC-883 every later test failed on them).
    #[test]
    fn a_leaked_line_end_is_dead() {
        let (mut w, l, regions) = dead_space();
        // a character node (hi mem) linked to the glue node at 3000
        w.put(9500, halves(0x0001_0041, 3000));
        // glue node, subtype right_skip_code + 1, link null; glue_ptr zero_glue
        w.put(3000, hh(10, 9, NULL));
        w.put(3001, halves(NULL, 0));
        let dead = dead_of(&w, &l, &regions, &[9500, 3000, 3001]);
        for p in [9500, 3000, 3001] {
            assert!(bit(&dead, p), "cell {p} is dead");
        }
    }

    /// A cell that a word the walk does not interpret points at (a root the
    /// walk would lack) is live, as is what it points at in turn: its
    /// difference must still fail the convergence test.
    #[test]
    fn a_cell_a_word_outside_the_walk_points_at_is_live() {
        let (mut w, l, regions) = dead_space();
        w.put(9500, halves(0x0001_0041, 3000));
        w.put(3000, hh(10, 9, NULL));
        w.put(3001, halves(NULL, 0));
        // an unrelated leaked node
        w.put(4000, hh(10, 9, NULL));
        // the hidden root: pdf_mem[1] = 9500
        w.0.insert(STACK, (9500u64) << 32);
        let dead = dead_of(&w, &l, &regions, &[9500, 3000, 3001, 4000]);
        for p in [9500, 3000, 3001] {
            assert!(!bit(&dead, p), "cell {p} is live (pdf_mem -> 9500 -> 3000)");
        }
        assert!(bit(&dead, 4000), "the unrelated node is still dead");
    }

    /// A zero word outside the walk points at cell 0: when cell 0 is
    /// unreached, the scan's zeros make it live, and a pointer after them
    /// still keeps its cell live (the scan reads the nonzero words only once
    /// cell 0 is live).
    #[test]
    fn zero_words_keep_cell_0_live_and_the_scan_goes_on() {
        let (mut w, l, mut regions) = dead_space();
        regions[1].bytes = 8 * 40;
        w.put(0, hh(10, 9, NULL));
        // (linked to itself: a null link would point at cell 0 too)
        w.put(4000, hh(10, 9, 4000));
        w.put(4100, hh(10, 9, 4100));
        w.put(4500, hh(10, 9, NULL));
        // pdf_mem: zeros, 4000 twice in word 20, zeros, 4100 twice in word 39
        w.0.insert(STACK + 8 * 20, 4000u64 << 32 | 4000);
        w.0.insert(STACK + 8 * 39, 4100u64 << 32 | 4100);
        let dead = dead_of(&w, &l, &regions, &[0, 4000, 4100, 4500]);
        assert!(!bit(&dead, 0), "the zeros keep cell 0 live");
        assert!(!bit(&dead, 4000), "pdf_mem's word 20 keeps 4000 live");
        assert!(!bit(&dead, 4100), "pdf_mem's last word keeps 4100 live");
        assert!(bit(&dead, 4500), "nothing points at 4500");
        // with no zero in the region (its words name the free cell 4000),
        // cell 0 is dead like any other
        let (mut w, l, regions) = dead_space();
        w.put(0, hh(10, 9, NULL));
        for k in 0..8 {
            w.0.insert(STACK + 8 * k, 4000u64 << 32 | 4000);
        }
        let dead = dead_of(&w, &l, &regions, &[0]);
        assert!(bit(&dead, 0), "nothing points at cell 0");
    }

    /// `for_nonzero_words` gives what `for_words` gives, less the zeros,
    /// in the live space (eight words at a time past zeros) and in the
    /// default one, for spans that start and end anywhere in a block.
    #[test]
    fn nonzero_words_are_the_words_less_the_zeros() {
        let mut bytes = vec![0u8; 8 * 300];
        let mut x = 0x2545_f491_4f6c_dd1du64;
        for k in 0..300 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            // (runs of zeros: a nonzero word one time in five)
            if x.is_multiple_of(5) {
                bytes[8 * k..8 * k + 8].copy_from_slice(&(x | 1).to_le_bytes());
            }
        }
        let live = Live { bytes: &bytes };
        let mut words = Words::default();
        for k in 0..300 {
            words.0.insert(8 * k, live.word(8 * k));
        }
        for (a, n) in [(0, 300), (0, 7), (3, 64), (5, 200), (299, 1), (17, 0)] {
            let mut want = vec![];
            live.for_words(8 * a, n, |i, w| {
                if w != 0 {
                    want.push((i, w))
                }
            });
            let mut got = vec![];
            live.for_nonzero_words(8 * a, n, |i, w| got.push((i, w)));
            assert_eq!(got, want, "live, {n} words from {a}");
            let mut got = vec![];
            words.for_nonzero_words(8 * a, n, |i, w| got.push((i, w)));
            assert_eq!(got, want, "default, {n} words from {a}");
        }
        let mut got = vec![];
        let ws: Vec<u64> = (0..300).map(|k| live.word(8 * k)).collect();
        nonzero_words(&ws[3..250], 3, &mut |i, w| got.push((i, w)));
        let mut want = vec![];
        live.for_nonzero_words(24, 247, |i, w| want.push((i + 3, w)));
        assert_eq!(got, want, "nonzero_words, from word 3");
    }

    /// `pdf_mem` is scanned up to `pdf_mem_ptr` only (`scanned_bytes`): a
    /// word below it still keeps what it points at live, and the region
    /// past it (zeros in every state the engine reaches; a word put there
    /// here only shows that it is not read) does not.
    #[test]
    fn pdf_mem_is_scanned_up_to_its_pointer() {
        let (mut w, mut l, regions) = dead_space();
        // pdf_mem_ptr = 2: elements 0 and 1 are the used part
        l.scalars.insert("pdf_mem_ptr", (SCALARS + 3 * 8, 4));
        w.0.insert(SCALARS + 3 * 8, 2);
        w.put(3000, hh(10, 9, NULL));
        w.put(3001, halves(NULL, 0));
        w.put(4000, hh(10, 9, NULL));
        w.put(4001, halves(NULL, 0));
        // pdf_mem[1] = 3000 (used); pdf_mem[2] = 4000 (past the pointer)
        w.0.insert(STACK, 3000u64 << 32);
        w.0.insert(STACK + 8, 4000);
        let dead = dead_of(&w, &l, &regions, &[3000, 3001, 4000, 4001]);
        assert!(!bit(&dead, 3000), "pdf_mem[1] keeps 3000 live");
        assert!(
            bit(&dead, 4000),
            "pdf_mem[2], past pdf_mem_ptr, is not read"
        );
    }

    /// The region scan, which reads 8 bytes at a time in batches, still
    /// asks `stop` every `GARBAGE_STOP_EVERY` elements, and gives up when
    /// it says to (as the cell-by-cell scan it replaced did).
    #[test]
    fn the_region_scan_asks_stop_in_batches() {
        let (mut w, l, mut regions) = dead_space();
        // an unreached cell, so that the scans run
        w.put(3000, hh(10, 9, NULL));
        w.put(3001, halves(NULL, 0));
        let elems = 4 * GARBAGE_STOP_EVERY;
        regions[1].bytes = elems * 4;
        let words = (MEM_TOP as usize + 64) / 64 + 1;
        let (cov, mut free) = (vec![0u64; words], vec![0u64; words]);
        for p in (MEM_BOT..=LO_MAX).chain(HI_MIN..=MEM_END) {
            if p != 3000 && p != 3001 {
                set(&mut free, p);
            }
        }
        let s = St {
            sp: &w,
            l: &l,
            hi_mem_min: HI_MIN,
        };
        let mut asked = 0;
        let dead = garbage(&regions, &s, &cov, &free, None, &mut || {
            asked += 1;
            false
        })
        .expect("never stopped");
        assert!(bit(&dead, 3000));
        assert!(
            asked >= elems / GARBAGE_STOP_EVERY,
            "asked {asked} times over {elems} elements"
        );
        assert!(garbage(&regions, &s, &cov, &free, None, &mut || true).is_none());
    }

    /// `garbage` over a `mem` of `lo_max + 1` low cells and 10,001 high
    /// cells (no root reaches any: every cell but 3000's node is free),
    /// with `stop` asked as it goes. Returns what it found and how many
    /// times it asked.
    fn scan_big(lo_max: i32, mut stop: impl FnMut(usize) -> bool) -> (Option<Vec<u64>>, usize) {
        let (hi_min, end) = (lo_max + 50_000, lo_max + 60_000);
        let (mut w, l, regions) = dead_space();
        for (k, v) in [lo_max, hi_min, end].into_iter().enumerate() {
            w.0.insert(SCALARS + k * 8, v as u32 as u64);
        }
        w.put(3000, hh(10, 9, NULL));
        w.put(3001, halves(NULL, 0));
        let words = (MEM_TOP as usize + 64) / 64 + 1;
        let (cov, mut free) = (vec![0u64; words], vec![0u64; words]);
        for p in (MEM_BOT..=lo_max).chain(hi_min..=end) {
            if p != 3000 && p != 3001 {
                set(&mut free, p);
            }
        }
        let s = St {
            sp: &w,
            l: &l,
            hi_mem_min: hi_min,
        };
        let mut asked = 0;
        let r = garbage(&regions, &s, &cov, &free, None, &mut || {
            asked += 1;
            stop(asked)
        });
        (r, asked)
    }

    /// Newer work stops the dead-cells scan (#2001, lane TYPING-50MS): over
    /// more than [`GARBAGE_STOP_EVERY`] cells `garbage` asks its `stop`,
    /// and when it says so returns `None` (which `Iso::check` turns into
    /// [`STOPPED`]), never a partial set a test could take as converged.
    #[test]
    fn newer_work_stops_the_dead_cells_scan() {
        // 100,001 + 10,001 cells: asked once in the first scan
        let (r, asked) = scan_big(100_000, |_| true);
        assert!(r.is_none(), "a stopped scan returns no dead cells");
        assert_eq!(
            asked, 1,
            "asked at the {GARBAGE_STOP_EVERY}th cell, then stopped"
        );
        // not stopped: the same scan ends with the leaked node dead, asked
        // once per GARBAGE_STOP_EVERY cells or words
        let (r, asked) = scan_big(100_000, |_| false);
        let dead = r.expect("not stopped");
        assert!(
            bit(&dead, 3000) && bit(&dead, 3001),
            "the leaked node is dead"
        );
        assert!(asked >= 110_002 / GARBAGE_STOP_EVERY, "asked {asked} times");
        // a stop that comes later in the scan stops it there
        let (r, asked) = scan_big(300_000, |n| n == 3);
        assert!(r.is_none());
        assert_eq!(asked, 3);
        // a scan of fewer cells never asks (the question costs a lock)
        let (r, asked) = scan_big(40_000, |_| true);
        assert!(r.is_some_and(|d| bit(&d, 3000)));
        assert_eq!(asked, 0, "{} cells: never asked", 40_001 + 10_001);
    }
}
