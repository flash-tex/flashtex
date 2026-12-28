//! Whether two XeTeX engine states are the same up to where dynamic memory
//! put things (DESIGN.md §5.3: an address-independent comparison).
//!
//! The pdfTeX engine's `crate::iso` (crates/flashtex-engine/src/iso.rs),
//! adapted to xetex.web: its command codes, SyncTeX's one word
//! (changes/synctex.ch), the native whatsits (native words, glyphs,
//! pictures, `\pdfsavepos`), whose glyph-info handles (changes/ext.ch) are
//! compared by the objects they refer to; no pdfTeX objects or
//! intrinsics; `eqtb`'s regions 1 to 4 (8M words in XeTeX) read only where
//! either run wrote since the restore target, plus the pointer entries of
//! the target elsewhere ([`EqtbScan`]). Below, the pdfTeX engine's text.
//!
//! The convergence test (`crate::conv`) compares the live state N with an
//! old run's checkpoint O. Where both runs allocated the same nodes at the
//! same places, the word spaces are equal but for free cells; where an edit
//! made the new run allocate differently (a paragraph with one more
//! character), every later node sits elsewhere and the comparison has to
//! relabel. [`Iso::check`] does that: it walks everything reachable from the
//! engine's roots in both states at once -- `eqtb`, the save stack parsed as
//! `show_save_groups` parses it, the semantic nest, the input stack, the
//! marks, the page builder's lists, the alignment and conditional stacks,
//! e-TeX's sparse arrays -- pairing each node of O with the node of N in
//! the same place of the structure
//! (a bijection: a node is paired once), comparing every data field exactly
//! and following every pointer field. It then requires that every word that
//! differs between the two spaces lies in a node the walk compared (or in a
//! cell free in both), and that every pointer into the middle of a
//! structure (list tails, `loc`, `best_page_break`) points at paired nodes.
//!
//! The node formats are xetex.web's, section by section: `flush_node_list`
//! and `copy_node_list` (§202, §206) list what every node type owns, the
//! whatsits included (`Wipe out the whatsit node`); the roots are the
//! globals that hold pointers between two commands. [`Iso::walk_one`] walks
//! one state and says which allocated cells no root reaches: the test that
//! the root set is complete (`FLASHTEX_UNICODE_CHECKMEM=1`, `crate::conv`).

use crate::generated::types::{in_state_record, list_state_record};
use crate::generated::Globals;
use crate::statediff::ScalarSlot;
use flashtex_engine::arena::{ChunkDiff, CHUNK_BYTES, CHUNK_SHIFT};
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Constants of this build (tex.web values with web2c's sizes). The eqtb
// region boundaries are literals in the generated `show_eqtb`; a unit test
// checks them there.
// ---------------------------------------------------------------------------

// xetex.web: `null==min_halfword`, tex.ch's -"FFFFFFF
const NULL: i32 = -0x0FFF_FFFF;
const MEM_BOT: i32 = 0;
const MEM_TOP: i32 = crate::generated::consts::mem_max;
const LO_MEM_STAT_MAX: i32 = 19; // fil_neg_glue + glue_spec_size - 1

// node sizes with SyncTeX's one word (changes/synctex.ch)
const SYNCTEX_FIELD_SIZE: i32 = 1;
const BOX_NODE_SIZE: i32 = crate::generated::consts::box_node_size;
const RULE_NODE_SIZE: i32 = crate::generated::consts::rule_node_size;
const MEDIUM_NODE_SIZE: i32 = crate::generated::consts::medium_node_size;
const EMPTY_FLAG: i32 = 0x3FFF_FFFF; // xetex.ch: max_halfword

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
pub(crate) const EQTB_SIZE: i32 = crate::generated::consts::eqtb_size;

// command codes (pdftex.web §207-§210)
const TOKS_REGISTER: i32 = 72;
const REGISTER: i32 = 91;
const MAX_COMMAND: i32 = crate::generated::consts::max_command; // 103 (changes/): call = 114, box_ref = 122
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
// xetex.web's native whatsits
const NATIVE_WORD: i32 = 40;
const NATIVE_WORD_AT: i32 = 41;
const GLYPH: i32 = 42;
const PIC: i32 = 43;
const PDF_NODE: i32 = 44;
/// `pdftex_first_extension_code + 16`
const PDF_SAVE_POS: i32 = 23;
const NATIVE_NODE_SIZE: i32 = 6;
const GLYPH_NODE_SIZE: i32 = 5;
const PIC_NODE_SIZE: i32 = 9;

/// What every word of a dead native character node holds
/// (`Globals::flashtex_dead_node`, changes/checkpoint.ch): a node xetex.web
/// makes only to ask for its glyph and never frees. Garbage, so the test
/// reads a cell that holds this in either state as it reads a free cell.
/// Its link half (`0x0BADF00D`) is not `empty_flag`, so the allocator never
/// takes the node for a free one, and no live word the walk would have to
/// compare is expected to hold this 64-bit value.
pub const DEAD_NODE_WORD: u64 = 0x5EAD_DEAD_0BAD_F00D;
/// [`Iso::check`]'s error when its `stop` said so.
pub const STOPPED: &str = "stopped for newer work";
/// Tasks between two questions to `stop` (a task is a node, a list, a token
/// list...: a few hundred nanoseconds each).
const STOP_EVERY: usize = 1024;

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
const INDEX_NODE_SIZE: i32 = crate::generated::consts::index_node_size; // XeTeX: 64 children
const POINTER_NODE_SIZE: i32 = 2;
const WORD_NODE_SIZE: i32 = 3;
const MARK_CLASS_NODE_SIZE: i32 = 4;
const DIMEN_VAL_LIMIT: i32 = crate::generated::consts::dimen_val_limit;
const MU_VAL_LIMIT: i32 = crate::generated::consts::mu_val_limit;
const BOX_VAL_LIMIT: i32 = crate::generated::consts::box_val_limit;
const TOK_VAL_LIMIT: i32 = crate::generated::consts::tok_val_limit;
const MARK_VAL: i32 = crate::generated::consts::mark_val;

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

// ---------------------------------------------------------------------------
// Reading the two states
// ---------------------------------------------------------------------------

/// A state's word space, read by byte offset.
pub trait Space {
    fn word(&self, off: usize) -> u64;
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
}

/// The old run's space at a checkpoint, through a chunk table.
pub struct Old<'a> {
    table: &'a [*const u64],
    d: &'a ChunkDiff,
    g: &'a Globals,
    /// Words read otherwise than the old run has them ([`HostSide::overlay`]).
    overlay: Option<&'a Overlay>,
}

/// Words of the old state replaced for the comparison (`crate::conv`'s
/// registers and macros: the old state with one holding the new run's
/// value), by byte offset; the chunks they lie in, for a quick miss.
#[derive(Clone, Debug, Default)]
pub struct Overlay {
    pub words: HashMap<usize, u64>,
    pub chunks: Vec<usize>,
}

impl Overlay {
    pub fn put(&mut self, off: usize, w: u64) {
        self.words.insert(off, w);
        let c = off >> CHUNK_SHIFT;
        if !self.chunks.contains(&c) {
            self.chunks.push(c);
        }
    }
    #[inline]
    pub fn get(&self, off: usize) -> Option<u64> {
        if !self.chunks.contains(&(off >> CHUNK_SHIFT)) {
            return None;
        }
        self.words.get(&off).copied()
    }
}

impl Space for Old<'_> {
    #[inline]
    fn word(&self, off: usize) -> u64 {
        if let Some(w) = self.overlay.and_then(|o| o.get(off)) {
            return w;
        }
        let c = off >> CHUNK_SHIFT;
        match self.table.get(c) {
            // SAFETY: the table holds chunk pointers of CHUNK_BYTES each,
            // valid while the arena and the branch are unchanged.
            Some(&p) if !p.is_null() => unsafe { *p.add((off & (CHUNK_BYTES - 1)) >> 3) },
            _ => self.d.old_word(&self.g.arena, off),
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
    hyph_list: usize,
    hyph_word: usize,
    disc_ptr: usize,
    sa_root: usize,
    if_stack: usize,
    /// A side table in the word space, as the pdfTeX engine's display list
    /// has: its offset and element count, `usize::MAX`/0 without one. (This
    /// engine's is outside the word space, `crate::dlsource`.)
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
            hyph_list: off("hyph_list"),
            hyph_word: off("hyph_word"),
            disc_ptr: off("disc_ptr"),
            sa_root: off("sa_root"),
            if_stack: off("if_stack"),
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
    fn is_char(&self, p: i32) -> bool {
        p >= self.hi_mem_min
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
    /// Whether a native word's glyph-info handle in O refers to the same
    /// object as one in N (changes/ext.ch; `None`: the same handle).
    glyphs: Option<&'a dyn Fn(i32, i32) -> bool>,
    /// Whether node `a` of O and node `b` of N have the same source
    /// position (the display list's side table, `crate::dlsource`).
    side_eq: Option<&'a dyn Fn(i32, i32) -> bool>,
    /// Where `eqtb` is read ([`EqtbScan`]; `None`: everywhere).
    eqtb_scan: Option<EqtbScan<'a>>,
    /// The scratch heads' links are dead (the convergence test): see
    /// `roots`.
    scratch_heads_dead: bool,
    /// READ-TRACK (`crate::dormant`): the dormant input level (-1: none),
    /// whose `limit`, and the stale `limit`s of the token lists above it other
    /// than macros', the comparison leaves out.
    dormant: i32,
    /// [`HostSide::lines`].
    lines: Option<MovedLines<'a>>,
    /// Asked every [`STOP_EVERY`] tasks: newer work stops the walk
    /// ([`STOPPED`]).
    stop: Option<&'a mut dyn FnMut() -> bool>,
    /// The convergence test's side-table comparison (`check`): the chunks of
    /// the table either run wrote since the restore target, and the paired
    /// live nodes whose old entries lie there, with their live entries.
    side_written: Option<&'a [u64]>,
    side_later: Vec<(i32, u64)>,
    steps: usize,
    /// The save stack's saved `eqtb` words below `int_base` (or above
    /// `eqtb_size`) as the walk met them: (position, location).
    saved: Vec<(i32, i32)>,
    cur_task: Option<(K, i32, i32)>,
    /// The convergence test (`check`): a token whose word is the same at
    /// the same address in both states is paired without a cover
    /// (`chain_from`), since only differing words are looked up in it.
    equal_tokens: bool,
    /// The convergence test: the chunks where the two states may differ,
    /// by chunk (those either run wrote since the restore target, and the
    /// overlay's). Elsewhere both states hold the same words.
    differ: Option<Vec<u64>>,
    /// Its first walk ([`EqtbScan::bodies`]): the macro bodies of the
    /// target's `eqtb` entries that lie wholly in chunks the two states
    /// share are not followed.
    skip_bodies: bool,
    /// Bodies not followed.
    skipped: usize,
    /// A node in a shared chunk was paired with another node than itself:
    /// where the walk found the states the same, a body not followed could
    /// have shown them different, so the walk is made again in full.
    skip_doubt: bool,
    /// A pointer checked after the walk found no partner: a body not
    /// followed could explain it, so the walk is made again in full. (Any
    /// other difference a walk finds stands: not following a body only
    /// leaves out pairs, and the words it compares are compared the same.)
    skip_unpaired: bool,
}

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
            glyphs: None,
            side_eq: None,
            eqtb_scan: None,
            scratch_heads_dead: false,
            dormant: -1,
            lines: None,
            equal_tokens: false,
            differ: None,
            skip_bodies: false,
            skipped: 0,
            skip_doubt: false,
            skip_unpaired: false,
            stop: None,
            side_written: None,
            side_later: Vec::new(),
            steps: 0,
            saved: Vec::new(),
        }
    }

    fn in_mem(p: i32) -> bool {
        (MEM_BOT..=MEM_TOP).contains(&p)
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
        set(&mut self.head_o, a);
        set(&mut self.head_n, b);
        if a != b {
            // (a body not followed holds only cells of shared chunks, each
            // paired with itself)
            if self.skip_bodies && (self.shared(a) || self.shared(b)) {
                self.skip_doubt = true;
            }
            self.fwd.insert(a, b);
        }
        self.nodes += 1;
        Some(true)
    }

    /// Whether `mem` cell `p` lies in a chunk the two states share
    /// ([`Iso::differ`]).
    fn shared(&self, p: i32) -> bool {
        self.shared_chunk((self.n.l.mem + p as usize * 8) >> CHUNK_SHIFT)
    }

    /// Whether chunk `c` is one the two states share ([`Iso::differ`]).
    fn shared_chunk(&self, c: usize) -> bool {
        self.differ
            .as_ref()
            .is_some_and(|bits| bits.get(c >> 6).is_some_and(|w| w >> (c & 63) & 1 == 0))
    }

    /// The chunks the token list at `a` (its reference count, then its
    /// tokens) lies in, read in the live state, if every one is shared
    /// ([`Iso::shared`]); else the first that is not (or `u32::MAX`).
    fn shared_body(&self, a: i32) -> Result<Box<[u32]>, u32> {
        let mut cs: Vec<u32> = vec![];
        let (mut q, mut steps) = (a, 0usize);
        while q != NULL {
            if !Self::in_mem(q) || steps > 1 << 22 {
                return Err(u32::MAX);
            }
            let c = ((self.n.l.mem + q as usize * 8) >> CHUNK_SHIFT) as u32;
            if cs.last() != Some(&c) {
                if !self.shared_chunk(c as usize) {
                    return Err(c);
                }
                cs.push(c);
            }
            q = rh(self.n.mem(q));
            steps += 1;
        }
        cs.sort_unstable();
        cs.dedup();
        Ok(cs.into_boxed_slice())
    }

    fn partner(&self, a: i32) -> Option<i32> {
        // (a pointer outside `mem` pairs with nothing: the check fails)
        (Self::in_mem(a) && bit(&self.head_o, a)).then(|| self.fwd.get(&a).copied().unwrap_or(a))
    }

    /// The SyncTeX word of a synchronized node of `size` words
    /// (changes/synctex.ch): the two halves of its last word, the
    /// file tag and the line that `get_node` or a copy wrote there. The
    /// tag is compared. The line is not: only `get_node` writes it and only
    /// `copy_node_list` reads it, into another node's line, since a
    /// resident run writes no `.synctex` file (src/synctex.rs). So it is dead like a free cell's
    /// words, which it becomes when the node is freed. An edit that adds a
    /// line break moves the lines of every node made after it (DESIGN.md
    /// §5.3 rule (c), `crate::lineshift`).
    fn sync_fields(&mut self, a: i32, b: i32, size: i32) {
        // (XeTeX: the tag is the word's `lh`, the line its `rh`)
        let t = size - SYNCTEX_FIELD_SIZE;
        self.eq("synctex tag", lh(self.o.mem(a + t)), lh(self.n.mem(b + t)));
    }

    /// A line number the state holds, of the file whose reading level had
    /// SyncTeX tag `tag` (the new state's; the tags are compared as words):
    /// equal, or moved by an edit of that file (DESIGN.md §5.3 rule (c),
    /// `flashtex_engine::lineshift::Active::held`).
    fn eq_line(&mut self, what: &'static str, tag: i32, x: i32, y: i32) {
        match &self.lines {
            Some(l) if l.shifts.held(tag, x) == y => {}
            Some(_) if x == y => fail!(self, "{what}: an edit moved line {x}, the same in both"),
            _ => self.eq(what, x, y),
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
            self.cur_task = Some((k, a, b));
            match k {
                K::List => self.list(a, b),
                K::Node => self.node(a, b, false),
                K::Tok => self.tok(a, b),
                K::Chain => self.chain(a, b),
                K::Glue => self.glue(a, b),
                K::Shape => self.shape(a, b),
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
        // host's and move with their lines, so equal entries are the same
        // place.
        if let Some(f) = self.side_eq {
            if !f(a, b) {
                fail!(self, "a node's source position differs ({a}/{b})");
            }
        }
        if let Some(written) = self.side_written {
            // (the live state's entry; the old run's is the live one where
            // neither run wrote the table since the restore target, and is
            // rewound once the walk is done otherwise: `check`)
            let sn = self.n.side(b);
            match self.n.l.side_chunk(a) {
                Some(c) if bit(written, c as i32) => self.side_later.push((a, sn)),
                Some(_) => {
                    let so = self.n.side(a);
                    if so != sn {
                        fail!(
                            self,
                            "a node's source position differs ({so:#x} vs {sn:#x})"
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
                data(self, 1, 2);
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
            NATIVE_WORD | NATIVE_WORD_AT => {
                // xetex.web: width, depth, height (`.sc`); size, font,
                // length and glyph count (`.qqqq`); the glyph-info handle
                // (changes/ext.ch); the text, four UTF-16 units a word
                let (x, y) = w(self, 4);
                if x != y {
                    fail!(self, "native word header differs ({x:#x} vs {y:#x})");
                }
                let size = (x & 0xFFFF) as i32;
                let len = ((x >> 32) & 0xFFFF) as i32;
                if size < NATIVE_NODE_SIZE || NATIVE_NODE_SIZE + (len + 3) / 4 > size {
                    fail!(self, "bad native word size {size} (length {len})");
                }
                self.cover(a, b, size);
                ints(self, 1, 3);
                let (x, y) = w(self, 5);
                let same = match self.glyphs {
                    Some(f) => f(int(x), int(y)),
                    None => int(x) == int(y),
                };
                if !same {
                    fail!(
                        self,
                        "a native word's glyphs differ ({}, {})",
                        int(x),
                        int(y)
                    );
                }
                // the text's units; the rest of its last word is dead
                for u in 0..len {
                    let k = NATIVE_NODE_SIZE + u / 4;
                    let sh = (u % 4) * 16;
                    let (x, y) = w(self, k);
                    if (x >> sh) & 0xFFFF != (y >> sh) & 0xFFFF {
                        fail!(self, "native word text differs");
                    }
                }
            }
            GLYPH => {
                // width, depth, height; the font (`b1`) and glyph (`b2`) of
                // word 4 (its `b0` and `b3` keep what `get_node`'s SyncTeX
                // line and tag left there)
                self.cover(a, b, GLYPH_NODE_SIZE);
                ints(self, 1, 3);
                let (x, y) = w(self, 4);
                if (x >> 16) & 0xFFFF_FFFF != (y >> 16) & 0xFFFF_FFFF {
                    fail!(self, "glyph node differs");
                }
            }
            PIC | PDF_NODE => {
                // width, depth, height; path length and page (`lh` of word
                // 4); the transform (words 5-7); the PDF box (`b0` of word
                // 8); the path's bytes
                let (x, y) = w(self, 4);
                self.eq("picture path length/page", lh(x), lh(y));
                let len = ((x >> 48) & 0xFFFF) as i32;
                let size = PIC_NODE_SIZE + (len + 7) / 8;
                self.cover(a, b, size);
                ints(self, 1, 3);
                for k in 5..=7 {
                    let (x, y) = w(self, k);
                    if (lh(x), rh(x)) != (lh(y), rh(y)) {
                        fail!(self, "picture transform differs");
                    }
                }
                let (x, y) = w(self, 8);
                self.eq("picture box", b0(x), b0(y));
                for i in 0..len {
                    let k = PIC_NODE_SIZE + i / 8;
                    let sh = (i % 8) * 8;
                    let (x, y) = w(self, k);
                    if (x >> sh) & 0xFF != (y >> sh) & 0xFF {
                        fail!(self, "picture path differs");
                    }
                }
            }
            // `small_node_size`, word 1 never set or read
            PDF_SAVE_POS => self.cover(a, b, 2),
            _ => fail!(self, "unknown whatsit subtype {st}"),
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
        self.chain_from(rh(x), rh(y));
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
                // (in a chunk the states share the words are the same: O's
                // is not read)
                let x = self.n.mem(a);
                if self.shared(a) || x == self.o.mem(a) {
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

    /// e-TeX's sparse arrays (pdftex.web "sparse arrays"): four levels of
    /// index nodes (`find_sa_element`), each with 64 child pointers and its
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
        if i / 64 == MARK_VAL {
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
            self.eq("sa value", int(x), int(y));
        } else {
            self.cover(a, b, POINTER_NODE_SIZE);
            let k = match i / 64 {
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
                let k = match i / 64 {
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
        // the conditional whose line node `b` keeps: from the top, the
        // `ls_cond_depth - 1`st on down (a walk may start below the top,
        // from `if_stack`)
        let mut k = self.lines.as_ref().map_or(0, |l| {
            let (mut p, mut k) = (l.new.cond_ptr, l.new.ls_cond_depth - 1);
            while p != NULL && p != b {
                p = rh(self.n.mem(p));
                k -= 1;
            }
            k
        });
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
            let tag = self
                .lines
                .as_ref()
                .map_or(-1, |l| crate::lineshift::cond_tag(l.new, k));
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
            self.ptr(K::List, lh(x1), lh(y1)); // the saved preamble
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
    // tex.web §494: set by `pass_text` when skipping begins, read only by
    // the "Incomplete \if" message of that skip
    "skip_line",
    // the file name just scanned (tex.web §512): every reader runs after a
    // `scan_file_name` or an explicit setting in the same command
    // (`start_input`, `new_font`, `\openin`, `\openout` and `write_out`,
    // `prompt_file_name`, `\XeTeXpicfile`). `new_font` reusing a loaded font
    // sets `cur_name` to that font's name, which a run that did not select
    // it there does not (the pdfTeX engine's #2552, lane AUDIT-MATH)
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
    "prev_tail",
    "def_ref",
    "cur_box",
    "cur_mlist",
    "just_box",
    "passive",
    "printed_node",
    // tex.web §864: zeroed with `printed_node` before each pass's first
    // `try_break`, its only reader
    "pass_number",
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
            // Two scratch heads' links are dead between two commands, where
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
            // Each is left pointing at the list it last held, freed or
            // reused since (a paragraph's line, the matched keyword's
            // tokens): after an edit the runs had different nodes there,
            // and every later test failed until the allocations met again
            // (plain-100: 33 pages re-typeset per keystroke instead of 2;
            // P6-HYPEROPT).
            if (h == TEMP_HEAD || h == BACKUP_HEAD) && self.scratch_heads_dead {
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
            let (x1, y1) = (self.o.mem(a + 1), self.n.mem(b + 1));
            self.later("broken_ptr", rh(x1), rh(y1));
            self.later("broken_ins", lh(x1), lh(y1));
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

    fn eqtb(&mut self) {
        // regions 1 to 4, and tex.ch's control sequences above `eqtb_size`
        let (ho, hn) = (self.o.sc("hash_high"), self.n.sc("hash_high"));
        self.eq("hash_high", ho, hn);
        let high = EQTB_SIZE + 1..=EQTB_SIZE + ho.max(hn);
        let in_range = |p: i32| p < INT_BASE || high.contains(&p);
        let Some(scan) = self.eqtb_scan else {
            for p in (1..INT_BASE).chain(high.clone()) {
                self.eqtb_at(p);
                if self.err.is_some() {
                    return;
                }
            }
            return;
        };
        // every entry in the chunks either run wrote since the restore
        // target, and elsewhere (the same words in both states, and in the
        // target) the target's pointer entries
        let base = self.o.l.eqtb;
        let chunk_of = |p: i32| ((base + (p as usize - 1) * 8) >> CHUNK_SHIFT) as u32;
        // The target's pointer entries are queued first and the entries in
        // the written chunks after them, so that the walk, which takes the
        // newest task first, compares the entries either run wrote (where
        // runs that have not converged differ: a box register, a macro
        // defined since) before the thousands of macro bodies the two
        // states share. Whether it succeeds does not depend on its order
        // (`roots`).
        // (the first walk of a convergence test: a macro body that lies
        // wholly in shared chunks is not followed, [`EqtbScan::bodies`])
        let mut bodies = scan
            .bodies
            .filter(|_| self.skip_bodies)
            .map(|b| b.lock().unwrap_or_else(|e| e.into_inner()));
        if let Some(b) = bodies.as_mut() {
            if b.0 != self.n.l.mem || b.1.len() != scan.pointers.len() {
                **b = (self.n.l.mem, vec![Body::Unread; scan.pointers.len()]);
            }
        }
        for (k, &p) in scan.pointers.iter().enumerate() {
            if in_range(p) && !bit(scan.written_bits, chunk_of(p) as i32) {
                if let Some(b) = bodies.as_mut() {
                    if self.skip_body(&mut b.1[k], p) {
                        continue;
                    }
                }
                self.eqtb_at(p);
                if self.err.is_some() {
                    return;
                }
            }
        }
        drop(bodies);
        for &c in scan.written {
            let lo = (c as usize) << CHUNK_SHIFT;
            let hi = lo + CHUNK_BYTES;
            if hi <= base {
                continue;
            }
            let first = if lo > base {
                (lo - base).div_ceil(8) + 1
            } else {
                1
            };
            let last = (hi - base).div_ceil(8);
            for p in first as i32..=last.min(i32::MAX as usize) as i32 {
                if p > EQTB_SIZE + ho.max(hn) {
                    break;
                }
                if in_range(p) {
                    self.eqtb_at(p);
                    if self.err.is_some() {
                        return;
                    }
                }
            }
        }
        let _ = (GLUE_BASE, LOCAL_BASE);
    }

    /// Whether `eqtb` entry `p` is a macro the same in both states whose
    /// body lies wholly in shared chunks, not followed ([`EqtbScan::bodies`]);
    /// `body` is what an earlier test found for the entry.
    fn skip_body(&mut self, body: &mut Body, p: i32) -> bool {
        let x = self.o.eqtb(p);
        if x != self.n.eqtb(p) || !(CALL..=LONG_OUTER_CALL).contains(&b0(x)) {
            return false;
        }
        let a = rh(x);
        let kept = match body {
            Body::Shared(h, cs) if *h == a => cs.iter().all(|&c| self.shared_chunk(c as usize)),
            // (still through a chunk where the states may differ)
            Body::Not(h, c) if *h == a && !self.shared_chunk(*c as usize) => false,
            _ => match self.shared_body(a) {
                Ok(cs) => {
                    *body = Body::Shared(a, cs);
                    true
                }
                Err(c) => {
                    *body = Body::Not(a, c);
                    false
                }
            },
        };
        self.skipped += kept as usize;
        kept
    }

    /// One `eqtb` entry below `int_base` (or above `eqtb_size`).
    fn eqtb_at(&mut self, p: i32) {
        let (x, y) = (self.o.eqtb(p), self.n.eqtb(p));
        if x == y && !eqtb_pointer(x) {
            return;
        }
        self.eqtb_word(x, y);
    }

    /// The save stack, group by group as `show_save_groups` reads it:
    /// above each group's boundary its restore entries, below it e-TeX's
    /// saved line and the group's own saved words.
    fn save_stack(&mut self) {
        let (so, sn) = (self.o.sc("save_ptr"), self.n.sc("save_ptr"));
        self.eq("save_ptr", so, sn);
        let (bo, bn) = (self.o.sc("cur_boundary"), self.n.sc("cur_boundary"));
        self.eq("cur_boundary", bo, bn);
        let mut level = self.n.sc("cur_level");
        let (go, gn) = (self.o.sc("cur_group"), self.n.sc("cur_group"));
        self.eq("cur_group", go, gn);
        if self.err.is_some() {
            return;
        }
        let etex = self.o.sc("eTeX_mode") == 1;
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
                MATH_GROUP => {
                    p += 1;
                    1
                }
                DISC_GROUP | MATH_CHOICE_GROUP => {
                    p += 1;
                    1
                }
                // `begin_insert_or_adjust` saves two words, the insertion
                // number and `\vadjust pre`'s flag (xetex.web `save_ptr :=
                // save_ptr + 2`, and `- 2` at the group's end;
                // `show_save_groups` still reads TeX's one). With one, the
                // number was read as the enclosing group's restore entry,
                // and its stale high half as an entry's type (the pdfTeX
                // engine's #2534, lane AUDIT-MATH)
                INSERT_GROUP => {
                    p += 1;
                    2
                }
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
                let tag = self
                    .lines
                    .as_ref()
                    .map_or(-1, |l| crate::lineshift::group_tag(l.new, level));
                self.eq_line("saved line", tag, int(x), int(y));
            }
            level -= 1;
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
                    let (sx, sy) = (self.o.save(t - 1), self.n.save(t - 1));
                    if !(INT_BASE..=EQTB_SIZE).contains(&pos) {
                        self.saved.push((t - 1, pos));
                        self.eqtb_word(sx, sy);
                    } else {
                        self.eq("saved value", int(sx), int(sy));
                    }
                    t -= 2;
                }
                RESTORE_ZERO | INSERT_TOKEN => {
                    self.eq("save index", rh(x), rh(y));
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
        let tag = self
            .lines
            .as_ref()
            .map_or(-1, |l| crate::lineshift::nest_tag(l.new, k));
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
        // (a dormant level's `limit`, or a stale copy above it)
        let skip_limit = self.dormant >= 0 && k >= self.dormant;
        self.eq("input state", x.state_field, y.state_field);
        self.eq("input index", x.index_field, y.index_field);
        self.eq("input name", x.name_field, y.name_field);
        self.eq(
            "input synctex tag",
            x.synctex_tag_field,
            y.synctex_tag_field,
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
            if !(skip_limit && k == self.dormant) {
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
        // three elements): tail_page_disc, page_disc, split_disc (etex.ch).
        // tail_page_disc points into page_disc's list and is dead while
        // page_disc is null: nothing resets it when fire_up, the end of an
        // output routine or \pagediscards takes the list (#2433, the
        // pdfTeX side's iso.rs).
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
        for k in 0..=fp.max(0) as usize {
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
            self.eq("hyph_word", wo, wn);
            if wo == 0 {
                continue;
            }
            let (a, b) = (self.o.i32_at(l.hyph_list, k), self.n.i32_at(l.hyph_list, k));
            self.ptr(K::Hyph, a, b);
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
                    // states is safe, and only for a static head
                    if !(a == b && (a >= HI_MEM_STAT_MIN || a <= LO_MEM_STAT_MAX)) {
                        // (perhaps into a body not followed)
                        self.skip_unpaired = true;
                        fail!(self, "{what}: {a}/{b} points at nothing the walk reached");
                    }
                }
            }
        }
        let fields = std::mem::take(&mut self.deferred_fields);
        for (a, b) in fields {
            let ok = (1..=5).any(|k| self.partner(a - k) == Some(b - k));
            if !ok {
                self.skip_unpaired = true;
                fail!(self, "a saved math field {a}/{b} is not in paired noads");
            }
        }
    }
}

/// Whether an `eqtb` word below `int_base` points into `mem` (its equiv
/// is followed by the walk, `Iso::equiv`).
pub(crate) fn eqtb_pointer(x: u64) -> bool {
    let t = b0(x);
    matches!(t, CALL..=LONG_OUTER_CALL | GLUE_REF | SHAPE_REF | BOX_REF)
        || (matches!(t, TOKS_REGISTER | REGISTER) && !(MEM_BOT..=LO_MEM_STAT_MAX).contains(&rh(x)))
}

/// Where [`Iso::check`] reads `eqtb` (regions 1 to 4 and the control
/// sequences above `eqtb_size`): every entry of the space's chunks either
/// run wrote since the restore target (`written`, also as a bitmap by
/// chunk), and elsewhere, where both states hold the target's words, the
/// target's pointer entries (`pointers`, from [`eqtb_pointers`]): the
/// entries a whole scan would not skip.
#[derive(Clone, Copy)]
pub struct EqtbScan<'a> {
    pub written: &'a [u32],
    pub written_bits: &'a [u64],
    pub pointers: &'a [i32],
    /// The macro bodies of `pointers` as the target has them, as far as
    /// known ([`Bodies`]); `None`: every body is followed.
    pub bodies: Option<&'a Bodies>,
}

/// The macro bodies of a restore target's `eqtb` entries ([`eqtb_pointers`],
/// by index) the convergence tests from it read (and where `mem` lay in the
/// arena then). A body read in the live state wholly in chunks neither run wrote
/// since the target is the target's, so it is kept for every later test
/// from that target (a checkpoint does not change): while those chunks are
/// still shared, the body at that cell is the same.
///
/// A convergence test's first walk does not follow a body that still lies
/// wholly in chunks the two states share: there both states hold the same
/// words, so the walk would pair each of its cells with itself. Nothing is
/// lost by not marking those pairs as long as no other pair takes one of
/// those cells, and no pointer checked after the walk needs one: the walk
/// notes any pair of two different cells where one lies in a shared chunk
/// (`Iso::skip_doubt`: if it found the states the same) and any such
/// pointer without a partner (`Iso::skip_unpaired`), and then walks again
/// following every body. The bodies' cells are in no differing word, so the
/// cover check does not need them.
pub type Bodies = std::sync::Mutex<(usize, Vec<Body>)>;

/// What a convergence test found for one `eqtb` entry's macro body
/// ([`Bodies`]): by its first cell, the chunks it lies in, or one chunk
/// that was not shared then (only a hint: read again once it is).
#[derive(Clone, Default)]
pub enum Body {
    #[default]
    Unread,
    Shared(i32, Box<[u32]>),
    Not(i32, u32),
}

/// The `eqtb` entries of the live state that point into `mem`
/// ([`EqtbScan::pointers`]).
pub fn eqtb_pointers(g: &Globals) -> Vec<i32> {
    use crate::generated::consts::{cat_code_base, math_code_base};
    // (over the space's bytes, a word an entry). The character code tables
    // (`\catcode`, `\lccode`, `\uccode`, `\sfcode`, `\mathcode`: 4.5M of
    // XeTeX's entries) never hold a pointer: xetex.web initialises them
    // with `eq_type` `data` (§232, "eq_type(cat_code_base):=data") and
    // `def_code` and `XeTeX_def_code` assign them only with
    // `define(p,data,...)` (§1232), so they are not read.
    let Some(r) = g.arena.regions.iter().find(|r| r.name == "eqtb") else {
        return vec![];
    };
    let bytes = &g.arena.bytes()[r.off..r.off + r.bytes];
    let char_sub_code_base = math_code_base + 0x110000;
    let ranges = [
        (1, cat_code_base),
        (char_sub_code_base, INT_BASE),
        (EQTB_SIZE + 1, EQTB_SIZE + 1 + g.hash_high),
    ];
    let mut out = vec![];
    for (lo, hi) in ranges {
        let (a, b) = (
            (lo - 1) as usize * 8,
            ((hi - 1) as usize * 8).min(bytes.len()),
        );
        if a >= b {
            continue;
        }
        let (words, _) = bytes[a..b].as_chunks::<8>();
        for (i, w) in words.iter().enumerate() {
            let x = u64::from_le_bytes(*w);
            // (most entries hold no pointer: their type is checked first)
            if b0(x) >= TOKS_REGISTER && eqtb_pointer(x) {
                out.push(lo + i as i32);
            }
        }
    }
    out
}

/// Whether the character code tables hold no pointer entry, as
/// [`eqtb_pointers`] assumes (checked with `FLASHTEX_UNICODE_CONV_DEBUG=1`).
pub fn eqtb_codes_hold_no_pointer(g: &Globals) -> bool {
    use crate::generated::consts::{cat_code_base, math_code_base};
    (cat_code_base..math_code_base + 0x110000)
        .all(|p| !eqtb_pointer(g.eqtb[(p - 1) as usize].to_bits()))
}

/// What [`Iso::check`] reads outside the word space.
#[derive(Clone, Copy, Default)]
pub struct HostSide<'a> {
    pub glyphs: Option<&'a dyn Fn(i32, i32) -> bool>,
    pub side_eq: Option<&'a dyn Fn(i32, i32) -> bool>,
    pub eqtb_scan: Option<EqtbScan<'a>>,
    /// READ-TRACK (`crate::dormant`): the dormant input level, or -1.
    pub dormant: i32,
    /// The old state's words read as these instead (`crate::conv`'s
    /// registers and macros).
    pub overlay: Option<&'a Overlay>,
    /// The lines an edit moved.
    pub lines: Option<MovedLines<'a>>,
}

/// The line shifts the comparison allows (`crate::lineshift`), and the new
/// state, whose tags say which file each line is of.
#[derive(Clone, Copy)]
pub struct MovedLines<'a> {
    pub shifts: &'a flashtex_engine::lineshift::Active,
    pub new: &'a Globals,
}

/// A side table in the word space for [`Iso::check`]: the chunks of it
/// either run wrote since the restore target (a bitmap by chunk), and how to
/// get the old run's value of some of them. This engine has none
/// (`crate::conv` passes `None`).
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
        host: HostSide<'a>,
        stop: &'a mut dyn FnMut() -> bool,
    ) -> Result<usize, String> {
        let l = Layout::new(g, slots);
        let live = Live {
            bytes: g.arena.bytes(),
        };
        let old = Old {
            table: d.table(&g.arena),
            d,
            g,
            overlay: host.overlay,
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
        let mut fetch = None;
        let mut side_written = None;
        if let Some(sd) = side {
            side_written = Some(sd.written);
            fetch = Some(sd.fetch);
        }
        // (the chunks where the states may differ: [`EqtbScan::bodies`])
        let differ = host.eqtb_scan.filter(|s| s.bodies.is_some()).and_then(|s| {
            let mut bits = s.written_bits.to_vec();
            for &c in host.overlay.map_or(&[][..], |o| &o.chunks[..]) {
                *bits.get_mut(c >> 6)? |= 1 << (c & 63);
            }
            Some(bits)
        });
        let mut skip = differ.is_some();
        let w = loop {
            let mut w = Iso::new(St { ..o }, St { ..n });
            w.hyph_len = hyph_len;
            w.glyphs = host.glyphs;
            w.side_eq = host.side_eq;
            w.eqtb_scan = host.eqtb_scan;
            w.scratch_heads_dead = true;
            w.equal_tokens = true;
            w.dormant = host.dormant;
            w.lines = host.lines;
            w.stop = Some(&mut *stop);
            w.side_written = side_written;
            w.differ = differ.clone();
            w.skip_bodies = std::mem::take(&mut skip);
            w.roots();
            w.finish();
            // (bodies not followed, and something they could explain: in
            // full)
            let again = match &w.err {
                None => w.skip_doubt,
                Some(e) => w.skip_unpaired && e != STOPPED,
            };
            if w.skipped > 0 && again {
                if crate::conv::on() {
                    eprintln!(
                        "[conv]   walk again with every body ({} not followed): {}",
                        w.skipped,
                        w.err.as_deref().unwrap_or("a shared cell paired elsewhere")
                    );
                }
                continue;
            }
            if crate::conv::on() && w.skipped > 0 {
                eprintln!("[conv]   {} macro bodies shared, not followed", w.skipped);
            }
            break w;
        };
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
                if so != sn {
                    return Err(format!(
                        "a node's source position differs ({so:#x} vs {sn:#x}, node {a})"
                    ));
                }
            }
        }
        for &p in bad_mem {
            let p = p as i32;
            // (a word past the walk's range: nothing explains it)
            if !Self::in_mem(p) {
                return Err(format!("mem[{p}] differs outside the walked range"));
            }
            // (a dead native character's word: garbage, `DEAD_NODE_WORD`)
            let ok_o = bit(&w.cov_o, p)
                || free_o.is_some_and(|f| bit(f, p))
                || w.o.mem(p) == DEAD_NODE_WORD;
            let ok_n = bit(&w.cov_n, p)
                || free_n.is_some_and(|f| bit(f, p))
                || w.n.mem(p) == DEAD_NODE_WORD;
            if !(ok_o && ok_n) {
                return Err(format!(
                    "mem[{p}] differs outside what the walk compared ({})",
                    if ok_o { "new" } else { "old" }
                ));
            }
        }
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
        let unreached = |p: i32| {
            !bit(&w.cov_o, p) && !bit(free, p) && g.mem[p as usize].to_bits() != DEAD_NODE_WORD
        };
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
            if !bit(&w.cov_o, p) && !bit(free, p) && g.mem[p as usize].to_bits() != DEAD_NODE_WORD {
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

/// The live state's saved `eqtb` words below `int_base` or above
/// `eqtb_size` (a meaning, a skip register's glue: a word with a pointer
/// type a group's end puts back): (save stack position, `eqtb` location),
/// read as the structural comparison reads the save stack.
pub fn saved_words(g: &Globals, slots: &[ScalarSlot]) -> Result<Vec<(i32, i32)>, String> {
    let l = Layout::new(g, slots);
    let live = Live {
        bytes: g.arena.bytes(),
    };
    let st = || St {
        sp: &live,
        l: &l,
        hi_mem_min: g.hi_mem_min,
    };
    let mut w = Iso::new(st(), st());
    w.save_stack();
    match w.err {
        Some(e) => Err(e),
        None => Ok(w.saved),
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
    use crate::generated::types::memory_word;

    /// Walk the live state's save stack against itself (`Iso::save_stack`).
    fn walk_save_stack(g: &mut Globals) -> Option<String> {
        g.spill_scalars();
        let slots = crate::statediff::scalar_layout(g);
        let g: &Globals = g;
        let l = Layout::new(g, &slots);
        let live = Live {
            bytes: g.arena.bytes(),
        };
        let st = || St {
            sp: &live,
            l: &l,
            hi_mem_min: g.hi_mem_min,
        };
        let mut w = Iso::new(st(), st());
        w.save_stack();
        w.err
    }

    fn word(b0: i32, b1: i32, rh: i32) -> memory_word {
        memory_word::from_bits(((b0 as u64) << 48) | ((b1 as u64) << 32) | rh as u32 as u64)
    }

    #[test]
    fn an_insert_group_saves_two_words() {
        // `{\insert100{` (lane AUDIT-MATH, the pdfTeX engine's #2534): a
        // simple group's boundary at 0, the insert's two words (the number,
        // `\vadjust pre`'s flag) at 1 and 2, its boundary at 3. `set_int`
        // writes the low half only: the number's word keeps the high half
        // of what was there before, here an earlier group's boundary. Read
        // as one word, the number was the simple group's restore entry, of
        // type `level_boundary`
        let mut g = Globals::new();
        g.save_stack[0] = word(LEVEL_BOUNDARY, BOTTOM_LEVEL, 0);
        g.save_stack[1] = word(LEVEL_BOUNDARY, SIMPLE_GROUP, 0);
        g.save_stack[1].set_int(100);
        g.save_stack[2] = memory_word::default();
        g.save_stack[3] = word(LEVEL_BOUNDARY, SIMPLE_GROUP, 0);
        g.save_ptr = 4;
        g.cur_boundary = 3;
        g.cur_group = INSERT_GROUP as _;
        g.cur_level = 2;
        assert_eq!(walk_save_stack(&mut g), None);
    }

    /// A macro's body that lies wholly in chunks the two states share is not
    /// followed by the convergence test's first walk, and what the test
    /// found is kept for the next one, until a chunk of the body may differ
    /// (`Iso::skip_body`, [`Bodies`]); a pair of two different cells where
    /// one lies in a shared chunk makes the test walk again in full.
    #[test]
    fn a_macro_body_in_shared_chunks_is_not_followed() {
        let mut g = Globals::new();
        // `\def\x{ab}`'s body: the reference count, then two tokens, far
        // apart so that the second lies in a chunk of its own
        let per_chunk = (CHUNK_BYTES / 8) as i32;
        let (q, t1, t2) = (
            HI_MEM_STAT_MIN - 4 * per_chunk,
            HI_MEM_STAT_MIN - 4 * per_chunk + 1,
            HI_MEM_STAT_MIN - per_chunk,
        );
        g.mem[q as usize] = word(0, 0, t1);
        g.mem[t1 as usize] = word(0, 0x61, t2);
        g.mem[t2 as usize] = word(0, 0x62, NULL);
        let p = 1000;
        // (the arena's `eqtb` starts at entry 1, `St::eqtb`)
        g.eqtb[p as usize - 1] = word(CALL, 1, q);
        g.spill_scalars();
        let slots = crate::statediff::scalar_layout(&mut g);
        let g = &g;
        let l = Layout::new(g, &slots);
        let live = Live {
            bytes: g.arena.bytes(),
        };
        let st = || St {
            sp: &live,
            l: &l,
            hi_mem_min: g.hi_mem_min,
        };
        let mut w = Iso::new(st(), st());
        assert_eq!(rh(w.n.eqtb(p)), q, "the entry as the walk reads it");
        assert_eq!(rh(w.n.mem(t1)), t2);
        w.differ = Some(vec![0; g.arena.chunks().div_ceil(64) + 1]);
        w.skip_bodies = true;
        let chunk = |a: i32| (l.mem + a as usize * 8) >> CHUNK_SHIFT;
        let mut body = Body::Unread;
        assert!(w.skip_body(&mut body, p));
        assert!(
            matches!(&body, Body::Shared(h, cs) if *h == q && cs.contains(&(chunk(t2) as u32)))
        );
        // the next test reads only the kept chunks
        assert!(w.skip_body(&mut body, p));
        assert_eq!(w.skipped, 2);
        // the second token's chunk may differ: followed, and noted
        let c = chunk(t2);
        w.differ.as_mut().unwrap()[c >> 6] |= 1 << (c & 63);
        assert!(!w.skip_body(&mut body, p));
        assert!(matches!(body, Body::Shared(..)), "still the target's body");
        // (read for the first time: the chunk is noted, and not read again
        // while it may differ)
        let mut fresh = Body::Unread;
        assert!(!w.skip_body(&mut fresh, p));
        assert!(matches!(fresh, Body::Not(h, n) if h == q && n as usize == c));
        assert!(!w.skip_body(&mut fresh, p));
        assert_eq!(w.skipped, 2);
        // a shared cell paired with another: the walk is not to be trusted
        assert!(!w.skip_doubt);
        assert_eq!(w.pair(t1, t1), Some(true));
        assert!(!w.skip_doubt);
        assert_eq!(w.pair(q, q + 7), Some(true));
        assert!(w.skip_doubt);
    }

    #[test]
    fn the_last_scanned_file_name_is_not_compared() {
        // (lane AUDIT-MATH, the pdfTeX engine's #2552) `cur_name`,
        // `cur_area` and `cur_ext` are scratch between commands: `\font` of
        // a font loaded before sets `cur_name` to that font's name, so two
        // runs that last scanned different names differ there though
        // nothing reads it before setting it again; the convergence test
        // left such a word unexplained and found the states different
        for n in ["cur_name", "cur_area", "cur_ext"] {
            assert!(dead_scalar(n) && scalar_covered(n), "{n}");
        }
    }
}
