//! BOX-MEMO (docs/design/engine-v2/BOX-MEMO.md, lane P6-INFDESC-PAGE):
//! guarded replay of macro calls and of whole environments (*spans*, §19).
//!
//! framed.sty's `\fb@sizeofframe` measures a frame by drawing it (on
//! *Infinite Descent*, a whole TikZ picture) around a rule in a box it then
//! discards; it keeps two `\global` dimensions. It was 14-44 % of an edited
//! page's work there (docs/evidence/p6-infdesc-page-2026-10-06/). A call of
//! a registered macro like it is *recorded* once: the normal expansion,
//! observed through `changes/boxmemo.ch`'s hooks, which note what it reads
//! and every assignment and group it makes, and abandon it at anything
//! outside the model (BOX-MEMO.md §4.1). A later call whose **key** holds
//! (§3: the macro and its arguments; every `eqtb` entry outside the control
//! sequences and the registers; the meaning of every control sequence and
//! the value of every register the recording read; the font and hyphenation
//! versions; the context) is *replayed*: the body is popped as `get_next`
//! pops a used-up level, what the recorded assignments and groups leave is
//! made again through TeX's own `eq_define` & co., in order, the nodes the
//! call appended to its list are rebuilt (`crate::boxfrag`), and
//! `last_badness` is set. A span's key also holds the lines it read, and
//! its replay moves the file past them.
//!
//! The recordings live here, outside the word space: an edit's restore
//! rolls the word space back to before the edited window, and the keys are
//! checked by value in full, so they stay sound across restores. No entry
//! holds an address into `mem`; token lists, glue and shapes are kept by
//! value.
//!
//! `FLASHTEX_BOXMEMO=on|verify|off` (unset: on in the engine host,
//! [`set_default_on`], off on the command line);
//! `FLASHTEX_BOXMEMO_NAMES=a,b` (unset: [`DEFAULT_NAMES`]);
//! `FLASHTEX_BOXMEMO_SPANS=a,b` (unset: [`DEFAULT_SPANS`]);
//! `FLASHTEX_BOXMEMO_STATS=FILE`; `FLASHTEX_BOXMEMO_DEBUG=1`;
//! `FLASHTEX_BOXMEMO_DUMP=1` (each recording's compressed operations, on
//! stderr).
//! In `verify` a call the guard admits is expanded normally under a fresh
//! recording, and its assignments, groups and `last_badness` are compared
//! with the replay's (`verify_differences`); `FLASHTEX_BOXMEMO_VERIFY_FAIL=1`
//! makes a difference fatal (exit status 3, at once).

use crate::boxpool::{Pieces, Pool, Size};
use crate::generated::consts as k;
use crate::generated::Globals;
use crate::pdftex::avlstuff::DestKey;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

const BOX_BASE: i32 = k::box_base;
const GLUE_BASE: i32 = k::glue_base;
const LOCAL_BASE: i32 = k::local_base;
const INT_BASE: i32 = k::int_base;
const EQTB_SIZE: i32 = k::eqtb_size;
const UNDEFINED_CS: i32 = k::undefined_control_sequence;
const PAR_SHAPE_LOC: i32 = k::par_shape_loc;
const OUTPUT_ROUTINE_LOC: i32 = k::output_routine_loc;
const TOKS_BASE: i32 = k::toks_base;
const ETEX_PEN_BASE: i32 = k::etex_pen_base;
const ETEX_PENS: i32 = k::etex_pens;
const CALL: i32 = k::call;
const LONG_OUTER_CALL: i32 = k::long_outer_call;
const GLUE_REF: i32 = k::glue_ref;
const SHAPE_REF: i32 = k::shape_ref;
const BOX_REF: i32 = k::box_ref;
const REGISTER: i32 = k::register;
const TOKS_REGISTER: i32 = k::toks_register;
const LO_MEM_STAT_MAX: i32 = k::lo_mem_stat_max;
const GLUE_SPEC_SIZE: i32 = k::glue_spec_size;
const CONTRIB_HEAD: i32 = k::contrib_head;
const PAGE_HEAD: i32 = k::page_head;
const TOKEN_LIST: i32 = k::token_list;
const V_TEMPLATE: i32 = k::v_template;

const INT_VAL: i32 = k::int_val;
const DIMEN_VAL: i32 = k::dimen_val;
const GLUE_VAL: i32 = k::glue_val;
const MU_VAL: i32 = k::mu_val;
const BOX_VAL: i32 = k::box_val;
const TOK_VAL: i32 = k::tok_val;

/// The longest token list or shape kept by value (a longer one abandons).
const MAX_LIST: usize = 1 << 16;
/// Variants kept per macro, least recently used dropped first.
/// (A page of *Infinite Descent* measures a dozen frames, each with its
/// own key, and a typed letter alternates two states of each: 8 thrashed.)
const MAX_VARIANTS: usize = 1024;
/// Bytes of recordings kept in all, roughly. A store smaller than one
/// page's entries thrashes: each key records them all again and replays
/// none (a table of tikz trees in tikz-paper takes 34-49 MB per key, and
/// at 32 MB its middle page cost ten times main's, §19.24).
const MAX_BYTES: usize = 64 << 20;
/// The most one entry may take of it (§19.5, §26): 8 MB, a quarter of
/// the store's first budget, so that one plot cannot evict the store.
const MAX_SPAN_BYTES: usize = 8 << 20;
/// A call's log of more operations than this is compressed as a span's
/// (§26): a frame around a plot logs some 10^5.
const LARGE_CALL: usize = 20_000;
/// In verification mode, the most the store may take with the span logs
/// that only verification keeps (§19.18): within it, the store keeps the
/// entries it would keep without verification.
const MAX_VERIFY_BYTES: usize = 512 << 20;
/// The most a recording's log may hold while it is made: the room of its
/// operations and the lists they made. A log that reaches it is shortened
/// (`Rec::shorten`, §31); one still over half of it then is given up
/// (`Log`, §19.19). On the DSP lecture the largest log that compresses to
/// an entry holds 40 MB (5·10^5 assignments, 2 MB once compressed); two
/// pictures whose global box ends up refused (`GlobalBoxHole`) had grown
/// to 0.8·10^6 and 1.8·10^6 operations, some 170 MB, before the refusal at
/// their end. Half of it (32 MB) costs 87 of 239 replays there.
const MAX_LOG_BYTES: usize = 64 << 20;

/// What `o` holds outside the log (its lists), roughly.
fn op_heap_bytes(o: &Op) -> usize {
    match o {
        Op::Def { v, .. } | Op::Sa { v, .. } => match v {
            Val::FreshList(l) | Val::Shared(_, l) => 16 + 4 * l.len(),
            Val::FreshShape(l) => 16 + 4 * l.len(),
            _ => 0,
        },
        Op::NewCs { name, .. } => 16 + 4 * name.capacity(),
        Op::OpenIn { name } => 16 + 4 * name.capacity(),
        _ => 0,
    }
}
/// Recordings abandoned in a row before a macro is not recorded, and how
/// many of them each edit forgives: it is tried again at the next one, so
/// no stretch of refusals turns a name off for the session.
const ABORT_BUDGET: u32 = 64;
const ABORTS_FORGIVEN: u32 = 4;
/// A span's place (§19.15): the recordings it makes without a hit before
/// it is recorded only now and then, and the most offers it lets go by
/// between two recordings then.
const FRUITLESS_FREE: u32 = 3;
const FRUITLESS_GAP: u32 = 16;
/// The places kept, at most (all are forgotten past it).
const FRUITLESS_PLACES: usize = 4096;

// ---------------------------------------------------------------------------
// Configuration and statistics
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Off,
    On,
    Verify,
}

struct Config {
    mode: Mode,
    names: Vec<Vec<u8>>,
    /// The environments offered as spans (§19): `FLASHTEX_BOXMEMO_SPANS`
    /// (empty: none), [`DEFAULT_SPANS`] when it is unset.
    spans: Vec<Vec<u8>>,
    stats_out: Option<String>,
    debug: bool,
    verify_fail: bool,
    /// `FLASHTEX_BOXMEMO_FULL_VERIFY_HOST`: measurement only (§19.12), the
    /// whole-state verifier in the host too.
    full_in_host: bool,
    /// Test only (FLASHTEX_BOXMEMO_FAULT=swap-let or swap-glue): the replay
    /// swaps which control sequence shares which list, or which skip
    /// register shares which glue specification, on purpose (`bm_swap`), to
    /// show that the full-state verifier sees it.
    fault_swap: Option<Swap>,
}

/// `Config::fault_swap`: what `Globals::bm_swap` swaps.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Swap {
    /// The sources of the first two `\let`s of a control sequence to a
    /// macro.
    Let,
    /// The sources of the first two assignments that share a skip
    /// register's glue specification (`\skip1=\skip2`).
    Glue,
}

/// The macros offered by default (BOX-MEMO.md §2, §11): framed.sty's frame
/// measurement and ntheorem's frame commands; xcolor's `\colorlet` body,
/// which beamer's `\usebeamercolor` calls hundreds of times a slide; pgf's
/// length and point computations; LaTeX's page head and foot (beamer's
/// headline, sidebars, navigation symbols and footline, as draw calls);
/// beamer's head and foot measurement and its frame title.
pub const DEFAULT_NAMES: &[&str] = &[
    "fb@sizeofframe",
    "*@framecommand",
    "XC@col@rlet",
    "pgfmathsetlength",
    "pgf@process",
    "pgfpoint",
    "@oddhead",
    "@oddfoot",
    "beamer@typesetheadorfoot",
    "beamer@@tmpl@frametitle",
    // (lane T7-LAST12) pgf's shading functions, parsed again at each
    // declaration: Madrid's block shadow declares four shadings at every
    // block (its `\pdfxform`s run for real, after the parse); beamer's
    // colour templates; a path's use (its PDF literals are a draw call's
    // fragment)
    "pgf@parsefunc",
    "beamer@thc@docolor",
    "beamer@thc@usecolor",
    "pgfusepath",
    // hyperref's per-`\pdfstringdef` hook, which siunitx fills (about 25 M
    // instructions a call): recorded anywhere and taken from the intrinsics
    // (`RECORD_ANYWHERE`, §12.2)
    "pdfstringdefPreHook",
    // (lane FANCYHDR) fancyhdr's head and foot: LaTeX's `\@thehead` is
    // `\let` to `\@oddhead` or `\@evenhead`, which fancyhdr makes call
    // these (a draw call each, whose `\normalsize` leaves `\strutbox` set
    // at the call's level, §16)
    "f@nch@head",
    "f@nch@foot",
    // geometry's `showcrop` and `showframe` marks and hyperref's page
    // label, made again at every `\shipout`
    "Gm@pageframes",
    "HyPL@EveryPage",
    // draftwatermark's mark, scaled and rotated again behind every page.
    // (Not `\draftwatermark@printwm` around it: that ends in `\put`, whose
    // `\unskip` reads the list from before the call)
    "DraftwatermarkStdMark",
    // cleveref's counter prefix, made again at every `\refstepcounter` and
    // `\label` (the reset lists walked by `\cref@isinresetlist`): only
    // assignments, 1-3 M instructions a call
    "cref@constructprefix",
    // and its reference: the links and text of a `\cref`, about 2 M
    // instructions, appended to a paragraph
    "@cref",
    // (lane BEAMER-FRAME) xkeyval's `\setkeys` after its options are read:
    // `\beamercolorbox` calls it three times for its defaults and options,
    // which was 46 % of metropolis's Blocks frame (BOX-MEMO.md §18)
    "XKV@setkeys",
    // beamer's `\usebeamercolor` after its optional argument: eight
    // `\colorlet`s and a `\color`, whose `\aftergroup\reset@color` and
    // trailing `\ignorespaces` a recording now takes (§18.2, §18.3)
    "\\beamer@usebeamercolor",
    // LaTeX's maths fonts for a size and a maths version (`\glb@settings`
    // calls it at every change of size): 33 names built and looked up, for
    // assignments only. amsmath's `\text` with a formula in it changes the
    // size four times (BOX-MEMO.md §22).
    "mv@normal",
    "mv@bold",
];

/// The environments offered as spans (§19) when `FLASHTEX_BOXMEMO_SPANS`
/// is unset: TikZ's pictures, tikz-cd's diagrams and tables of them (§31). One that is not
/// replayed is recorded less and less (`bm_span_fruitful`, §19.15), which
/// bounds what an edit inside one costs (§19.16).
/// `*` is every other environment that is a block (§24): between two
/// paragraphs, on the main vertical list.
pub const DEFAULT_SPANS: &[&str] = &["tikzpicture", "tikzcd", "tabularx", "*"];

/// Whether BOX-MEMO is on when `FLASHTEX_BOXMEMO` does not say: in the
/// engine host (`set_default_on`, where it records only in an edit's
/// window), not on the command line.
static DEFAULT_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The engine host: BOX-MEMO is on unless `FLASHTEX_BOXMEMO=off`. Call
/// before the first engine starts.
pub fn set_default_on() {
    DEFAULT_ON.store(true, std::sync::atomic::Ordering::Relaxed);
}

#[derive(Default, Debug)]
pub struct Stats {
    pub offers: u64,
    pub hits: u64,
    /// Of them, those inside a recording (§23).
    pub nested_hits: u64,
    pub replayed_ops: u64,
    pub recordings: u64,
    pub committed: u64,
    pub verified: u64,
    pub verify_differences: u64,
    /// Calls compared on the whole engine state (BOX-MEMO.md §7), and how
    /// many differed.
    pub full_verified: u64,
    pub full_differences: u64,
    /// Of those, the comparisons the restricted walk settled, and those
    /// the full walk did (`incr::same_state`: periodic, or the restricted
    /// one did not hold).
    pub restricted_walks: u64,
    pub full_walks: u64,
    /// The word space's checkpoints at the end of the run: the full
    /// verification leaves none of its own (#2141).
    pub checkpoints_at_end: u64,
    /// Control sequences a replay entered again (`Op::NewCs`, §12.3).
    pub entered: u64,
    /// K3's macro bodies compared token by token, the comparisons §12.4's
    /// entries answered, and the times the entries were emptied.
    pub meanings_walked: u64,
    pub meanings_seen: u64,
    pub seen_cleared: u64,
    /// Control sequences recordings assigned before reading their meaning
    /// (not in K3), and those read only as tokens (K3 keeps
    /// [`Meaning::Token`]), BOX-MEMO.md §17.
    pub k3_written_first: u64,
    pub k3_tokens: u64,
    /// Hits with a counter moved ([`Moved`]).
    pub moved: u64,
    /// Span offers not recorded because their place's recordings were
    /// not replayed (§19.15).
    pub fruitless: u64,
    /// The spans' own share of the counts above (§19.17): offers, hits,
    /// recordings kept, misses and abandoned recordings by reason, and the
    /// offers not recorded because their environment's recordings were
    /// abandoned [`ABORT_BUDGET`] times, or outside the host's edit window.
    pub span_offers: u64,
    pub span_hits: u64,
    /// Span replays admitted and compared with the normal path instead, in
    /// verification mode.
    pub span_verified: u64,
    /// Of those, the ones whose recording ends by assigning a box the span
    /// left in a register globally, kept by value (§19.18).
    pub span_verified_boxes: u64,
    pub span_committed: u64,
    pub span_refused: u64,
    /// Span misses not recorded because the host's edit window was closed
    /// (and the run was not in the pages after the edited one, `TAIL`).
    pub span_outside: u64,
    pub span_misses: BTreeMap<String, u64>,
    pub span_abandoned: BTreeMap<String, u64>,
    pub abandoned: BTreeMap<String, u64>,
    pub misses: BTreeMap<String, u64>,
    pub verify_details: Vec<String>,
    pub entries: usize,
    pub bytes: usize,
}

// ---------------------------------------------------------------------------
// Recordings
// ---------------------------------------------------------------------------

/// A token list a log holds ([`Val::FreshList`], [`Val::Shared`]): one
/// copy of each list the store's entries hold, however many hold it
/// ([`intern_lists`], §19.20).
type List = std::rc::Rc<[i32]>;

/// A value an assignment stored, kept by value.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Val {
    /// An integer or dimension (`eq_word_define`, `sa_w_def`).
    Word(i32),
    /// An `equiv` that is not a pointer the assignment made.
    Plain(i32),
    /// One of the static glue specifications (`zero_glue` & co.), whose
    /// reference count the assignment takes one of.
    StaticGlue(i32),
    /// A glue specification made for the assignment: width, stretch, shrink,
    /// stretch order, shrink order.
    FreshGlue([i32; 5]),
    /// A token list made for the assignment (`\def`, `\edef`, `\toks`).
    FreshList(List),
    /// A span's compressed log (§19.5): the token list the log's operation
    /// `.0` made, which a `\let` may have shared; a replay makes it at the
    /// first operation with this `.0` and shares it at the others, so the
    /// lists are shared as on the normal path (their reference counts).
    Shared(u32, List),
    /// The meaning of a control sequence as it is when the assignment is
    /// made (`\let`, `\futurelet`).
    LetCs(i32),
    /// A `\parshape` specification made for the assignment, by its words.
    /// (Not a vector: an operation's size is its largest value's, §19.20.)
    FreshShape(Box<[i32]>),
    /// The glue specification a skip register holds when the assignment is
    /// made (`\skip1=\skip2` shares it): an `eqtb` location, or a sparse
    /// register (type, number) as `(-type, number)`, or font `f`'s
    /// interword glue as `(0, f)` (beamer's `\beamer@lastskip=\lastskip`
    /// after an interword space).
    GlueFrom(i32, i32),
    /// A box a local `\setbox` at the call's own level put in a register
    /// (fancyhdr's `\normalsize`: `\size@update` sets `\strutbox`), by value:
    /// the box the register holds when the call ends, which nothing outside
    /// the call made or shares (§16). A replay makes it fresh, as the
    /// normal path's `box_end` made it.
    Box(std::rc::Rc<KeptBox>),
    /// While recording, such a box by its node; `bm_finish` takes it by
    /// value ([`Val::Box`]) or abandons the recording. Never in an entry.
    BoxNode(i32),
    /// Such a box that the call moved out of the register again (`\box0`
    /// voids it behind `eq_define`'s back): the register is left void,
    /// with the save-stack entry the box's assignment made (§27).
    Gone,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Op {
    Begin(i32),
    End,
    /// `eqtb[p]`: kind 0 `eq_define`, 1 `eq_word_define`, 2 `geq_define`,
    /// 3 `geq_word_define`.
    Def {
        p: i32,
        t: i32,
        v: Val,
        kind: i32,
    },
    /// A sparse register (type, number): kind 0 `sa_def`, 1 `sa_w_def`,
    /// 2 `gsa_def`, 3 `gsa_w_def`.
    Sa {
        t: i32,
        n: i32,
        v: Val,
        kind: i32,
    },
    /// A control sequence entered (`id_lookup` making `name`, which a
    /// `\csname` looked up for the first time) at `p` (§12.3): a replay
    /// enters it again through `id_lookup`, where an offer has worked out it
    /// lands at `p` (`bm_new_cs_placeable`).
    NewCs {
        p: i32,
        name: Vec<i32>,
    },
    /// `\openin` of the file `name` (its characters, the quotes left out),
    /// closed again before the span ends (§34): a replay looks the file up
    /// and opens it as the normal path did, for the strings its name makes
    /// and the run's record of the files it read.
    OpenIn {
        name: Vec<i32>,
    },
    /// `save_for_after(t)` at the call's own level (`\\aftergroup`, §18.3).
    AfterGroup(i32),
    /// A span's `\ht`/`\wd`/`\dp` assignment to box register `n`, which it
    /// did not make (amsmath's `\resetMathstrut@`): word `c` of the box
    /// node becomes `v`, as `alter_box_dimen` does; no group takes it back
    /// (§19.6).
    BoxDim {
        n: i32,
        c: i32,
        v: i32,
    },
}

thread_local! {
    static POOLS: RefCell<Pools> = RefCell::default();
    /// Is the recording's span's F a token list (§19.10)?
    static SPAN_TOKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// During a replay, the lists its `Val::Shared` operations made, by
    /// the recorded operation that made each.
    static SHARED: RefCell<HashMap<u32, i32>> = RefCell::new(HashMap::new());
}

/// What the store's entries share (`crate::boxpool`): each value is held
/// once, and counted once in `MAX_BYTES`.
#[derive(Default)]
struct Pools {
    /// The macro bodies the kept keys read (K3): a beamer slide's
    /// `\colorlet` calls read the same few hundred xcolor and beamer
    /// macros.
    tokens: Pool<[i32]>,
    /// The operations' token lists (`Val::FreshList`, `Val::Shared`). (A
    /// pgfplots axis's entries held 122,000 lists, 2.8 M tokens, of 2,800
    /// distinct lists of 400,000; §19.20.)
    lists: Pool<[i32]>,
    ops: Pool<[Op]>,
    meanings: Pool<[(i32, Meaning)]>,
    boxes: Pool<crate::boxfrag::Frag>,
    /// The lists of the logs only verification keeps, which `verify_bytes`
    /// counts where they are held: among `lists` they would take the
    /// entries' room.
    verify_lists: Pool<[i32]>,
}

impl Pools {
    fn bytes(&self) -> usize {
        self.tokens.bytes()
            + self.lists.bytes()
            + self.ops.bytes()
            + self.meanings.bytes()
            + self.boxes.bytes()
    }

    /// Let go of what no entry holds (the holders of the others first).
    fn prune(&mut self) {
        self.ops.prune();
        self.meanings.prune();
        self.boxes.prune();
        self.tokens.prune();
        self.lists.prune();
        self.verify_lists.prune();
    }
}

impl Size for [i32] {
    fn size(&self) -> usize {
        32 + 4 * self.len()
    }
}

impl Size for [Op] {
    fn size(&self) -> usize {
        16 + ops_bytes(self, false)
    }
}

impl Size for [(i32, Meaning)] {
    fn size(&self) -> usize {
        16 + std::mem::size_of_val(self)
    }
}

impl Size for crate::boxfrag::Frag {
    fn size(&self) -> usize {
        self.bytes()
    }
}

fn pools<R>(f: impl FnOnce(&mut Pools) -> R) -> R {
    POOLS.with(|p| f(&mut p.borrow_mut()))
}

/// `v`, shared with the pool's equal body if there is one.
fn intern_tokens(v: Vec<i32>) -> List {
    pools(|p| p.tokens.share(v))
}

/// A set of locations, read out in increasing order: a list while it is
/// short; past [`LocSet::LIST`] values, a bit for each of `eqtb`'s
/// locations (any other value, which no location is, kept aside). (A bit
/// set costs its size to clear and to read, more than sorting a short list:
/// a registered call's recording assigns a few locations.)
struct LocSet {
    list: Vec<i32>,
    bits: Vec<u64>,
    other: Vec<i32>,
}

impl LocSet {
    const LIST: usize = 4096;

    fn new() -> LocSet {
        LocSet {
            list: vec![],
            bits: vec![],
            other: vec![],
        }
    }

    #[inline]
    fn insert(&mut self, p: i32) {
        if self.bits.is_empty() {
            self.list.push(p);
            if self.list.len() >= Self::LIST {
                self.spill();
            }
            return;
        }
        self.set(p);
    }

    #[inline]
    fn set(&mut self, p: i32) {
        match self.bits.get_mut((p as u32 as usize) >> 6) {
            Some(w) if p >= 0 => *w |= 1 << (p & 63),
            _ => self.other.push(p),
        }
    }

    /// The list, past [`LocSet::LIST`] values, becomes the bit set.
    #[cold]
    fn spill(&mut self) {
        self.bits = vec![0; (k::eqtb_top as usize + 1).div_ceil(64)];
        for p in std::mem::take(&mut self.list) {
            self.set(p);
        }
    }

    fn remove(&mut self, p: i32) {
        if self.bits.is_empty() {
            self.list.retain(|&q| q != p);
            return;
        }
        match self.bits.get_mut((p as u32 as usize) >> 6) {
            Some(w) if p >= 0 => *w &= !(1 << (p & 63)),
            _ => self.other.retain(|&q| q != p),
        }
    }

    /// Each location once, in increasing order, without spare room.
    fn into_sorted(self) -> Vec<i32> {
        if self.bits.is_empty() {
            let mut v = self.list;
            v.sort_unstable();
            v.dedup();
            v.shrink_to_fit();
            return v;
        }
        let n = self
            .bits
            .iter()
            .map(|w| w.count_ones() as usize)
            .sum::<usize>();
        let mut v = Vec::with_capacity(n + self.other.len());
        for (i, &w) in self.bits.iter().enumerate() {
            let mut w = w;
            while w != 0 {
                v.push((i * 64) as i32 + w.trailing_zeros() as i32);
                w &= w - 1;
            }
        }
        if !self.other.is_empty() {
            v.extend(self.other);
            v.sort_unstable();
            v.dedup();
            v.shrink_to_fit();
        }
        v
    }
}

/// The lists of `ops`, shared with the pool's equal ones.
fn intern_lists(ops: &mut [Op], pool: &mut Pool<[i32]>) {
    for o in ops {
        if let Op::Def {
            v: Val::FreshList(l) | Val::Shared(_, l),
            ..
        }
        | Op::Sa {
            v: Val::FreshList(l) | Val::Shared(_, l),
            ..
        } = o
        {
            *l = pool.share(l.clone());
        }
    }
    pool.prune_if_grown();
}

/// The size of `ops`, roughly; with their token lists (`lists`), or without
/// (the entries' are counted once, [`Pools`]).
fn ops_bytes(ops: &[Op], lists: bool) -> usize {
    ops.iter()
        .map(|o| match o {
            Op::Def {
                v: Val::FreshList(l) | Val::Shared(_, l),
                ..
            }
            | Op::Sa {
                v: Val::FreshList(l) | Val::Shared(_, l),
                ..
            } if lists => 32 + 4 * l.len(),
            Op::Def {
                v: Val::FreshShape(l),
                ..
            } => 32 + 4 * l.len(),
            // (and once more in `Entry::new_cs`)
            Op::NewCs { name, .. } | Op::OpenIn { name } => 2 * (32 + 4 * name.len()),
            Op::Def { v: Val::Box(b), .. } => 32 + b.bytes(),
            _ => std::mem::size_of::<Op>(),
        })
        .sum()
}

/// How many more save-stack words than the recorded path another path of
/// the same log may hold at once (`bm_room_of`): two for each local
/// assignment made in a group still open, the call's own level included,
/// at the point where those are most. A group's words are popped by its
/// `unsave` on every path, so the assignments of a group that has ended
/// count no more (pgfplots' and TikZ's pictures make thousands in inner
/// groups: counted all at once, they asked for more than `save_size` and
/// were never replayed, §19.14). A log whose groups do not nest (an `End`
/// with no group open, which `flashtex_bm_unsave` abandons) counts every
/// local assignment, as before.
fn save_words_more(ops: &[Op]) -> i32 {
    // (local assignments so far at the call's level, then in each open
    // group; their sum, and its most)
    let local = |o: &Op| matches!(o, Op::Def { kind, .. } | Op::Sa { kind, .. } if *kind < 2);
    let mut open: Vec<i32> = vec![0];
    let (mut now, mut most) = (0i32, 0i32);
    for o in ops {
        match o {
            Op::Begin(_) => open.push(0),
            Op::End => {
                if open.len() < 2 {
                    return 2 * ops.iter().filter(|o| local(o)).count() as i32;
                }
                now -= open.pop().unwrap_or(0);
            }
            o if local(o) => {
                *open.last_mut().unwrap() += 2;
                now += 2;
                most = most.max(now);
            }
            _ => {}
        }
    }
    most
}

/// Whether a store of `bytes` (its pooled bodies included), of which
/// `verify_bytes` are logs only verification keeps, is over its
/// budget: `MAX_BYTES` without those logs, so that verification keeps the
/// entries a run without it keeps, and `MAX_VERIFY_BYTES` with them.
/// Outside verification `verify_bytes` is 0 and this is `MAX_BYTES` alone.
fn over_budget(bytes: usize, verify_bytes: usize) -> bool {
    bytes - verify_bytes.min(bytes) > MAX_BYTES || bytes > MAX_VERIFY_BYTES
}

/// Keep `entry` among `cs`'s variants: the least recently used is dropped
/// past `MAX_VARIANTS`, and the least recently used of all past the
/// budget ([`over_budget`]).
fn insert_entry(s: &mut State, cs: i32, entry: Entry) {
    s.bytes += entry.bytes;
    s.verify_bytes += entry.verify_bytes;
    s.stale.insert(cs);
    let v = s.store.entry(cs).or_default();
    if v.len() >= MAX_VARIANTS {
        let (i, _) = v
            .iter()
            .enumerate()
            .min_by_key(|(_, e)| e.last_used)
            .unwrap();
        let old = v.remove(i);
        s.bytes = s.bytes.saturating_sub(old.bytes);
        s.verify_bytes = s.verify_bytes.saturating_sub(old.verify_bytes);
    }
    s.store.entry(cs).or_default().push(entry);
    // over the budget: drop the least recently used entries (the pooled
    // bodies first pruned of the ones only dropped entries held)
    if over_budget(s.bytes + pools(|p| p.bytes()), s.verify_bytes) {
        pools(Pools::prune);
    }
    while over_budget(s.bytes + pools(|p| p.bytes()), s.verify_bytes) {
        let victim = s
            .store
            .iter()
            .flat_map(|(&cs, v)| v.iter().enumerate().map(move |(i, e)| (e.last_used, cs, i)))
            .min();
        let Some((_, cs, i)) = victim else { break };
        s.stale.insert(cs);
        let e = s.store.get_mut(&cs).unwrap().remove(i);
        s.bytes = s.bytes.saturating_sub(e.bytes);
        s.verify_bytes = s.verify_bytes.saturating_sub(e.verify_bytes);
        drop(e);
        pools(Pools::prune);
    }
}

/// A register the recording read: an `eqtb` location (`\count` & co. 0-255,
/// and the `\countdef` and kin that name them), or an e-TeX sparse register
/// by (type, number).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RegId {
    Eqtb(i32),
    Sa(i32, i32),
}

impl RegId {
    /// One word naming the register, for the recording's sets of them (one
    /// hash step, not a `SipHash` of the enum; a register read is checked
    /// against them, 10^5 times a picture): an `eqtb` location in the low
    /// half, a sparse register's type (0 to `tok_val`) plus one in the high.
    fn key(self) -> u64 {
        match self {
            RegId::Eqtb(p) => u64::from(p as u32),
            RegId::Sa(t, n) => ((u64::from(t as u32) + 1) << 32) | u64::from(n as u32),
        }
    }
}

/// A control sequence's meaning as the key keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Meaning {
    Plain(i32, i32),
    /// The control sequence a `\csname` (`id_lookup`) found by this name:
    /// the name must still lead to this location. A name's place in the
    /// hash depends on the order names were made in (a colliding name takes
    /// the next free slot, tex.web §260), which two runs can differ in --
    /// the same `\csname` then names another location, which the meaning
    /// at the recorded location cannot show (sweep C, framed-tikz-theorems,
    /// verify mode).
    Name(List),
    /// A macro's type and its tokens, shared by every variant that read
    /// the same body (`intern_tokens`).
    Macro(i32, std::rc::Rc<[i32]>),
    /// A `\countdef` (and kin) of an e-TeX sparse register: the command,
    /// the register's type and number.
    Sparse(i32, i32, i32),
    /// A control sequence read only as a token: the control sequence being
    /// defined (`get_r_token`), a parameter text or a body that is not
    /// expanded (`scan_toks`), a macro's argument (`macro_call`, scanner
    /// status `matching`), a conditional's skipped text (`pass_text`,
    /// `skipping`). There its meaning matters only in being one of
    /// [`token_matters`]'s or not (BOX-MEMO.md §17).
    Token,
    /// A macro that is not `\outer`, whichever: `\csname` and `\ifcsname`
    /// found it defined, `\noexpand` kept it from expanding, or a `\let`
    /// copied it ([`Rec::copies_of`]; the replay's `\let` copies what is
    /// there, [`Val::LetCs`]). BOX-MEMO.md §17.
    AnyMacro,
}

/// A `\let` of the call gave a control sequence the macro another held at
/// the call (pgf's `\pgfinterruptpath` keeps `\pgfsyssoftpath@lastmoveto`
/// so, and puts it back). Which macro that is becomes part of the key only
/// when the copy is read ([`Globals::bm_note_copied`], BOX-MEMO.md §17).
/// [`Rec::copies_of`]'s key: control sequence `p` holding list `e`. (Not
/// `p` alone: pgf copies hundreds of macros in turn to the same few names.)
fn copy_key(p: i32, e: i32) -> u64 {
    (p as u64) << 32 | e as u32 as u64
}

/// What the source of such a copy held at the call: its meaning, and the
/// digits REG-SHIFT follows in it.
type Held = (Meaning, Option<Vec<crate::regshift::Place>>);

/// An entry replayed where sparse `\count`s its call only advances, or
/// prints into digits REG-SHIFT follows, hold other values than its key says
/// (pgf's picture serial after a picture more or less before the call):
/// BOX-MEMO.md §17.
struct Moved {
    /// The registers, with what is added to each.
    by: Vec<(i32, i32)>,
    /// The operations of [`Entry::fast`] that change, by index.
    fast: Vec<(usize, Op)>,
}

/// The operations of `ops` that change where the registers are moved `by`;
/// `None` where one cannot be moved.
fn moved_ops<'a>(
    ops: impl Iterator<Item = &'a Op> + Clone,
    rs: &crate::regshift::Replay,
    by: &[(i32, i32)],
) -> Option<Vec<(usize, Op)>> {
    use crate::regshift::moved_list;
    let made: Vec<_> = (rs.made().iter())
        .filter(|(_, m)| m.iter().any(|x| by.iter().any(|b| b.0 == x.1)))
        .collect();
    // (a list several operations share is moved for all of them)
    let mut shared: HashMap<u32, List> = HashMap::new();
    for o in ops.clone() {
        if let Op::Def { p, v, .. } = o {
            if let Some((_, places)) = made.iter().find(|m| m.0 == *p) {
                match v {
                    Val::FreshList(_) => {}
                    Val::Shared(i, l) => {
                        shared.insert(*i, moved_list(l, places, by)?.into());
                    }
                    _ => return None,
                }
            }
        }
    }
    let mut out = vec![];
    for (i, o) in ops.enumerate() {
        let new = match o {
            Op::Sa { t: 0, n, v, kind } => {
                let Some(b) = by.iter().find(|b| b.0 == *n) else {
                    continue;
                };
                let Val::Word(v) = v else {
                    return None;
                };
                Op::Sa {
                    t: 0,
                    n: *n,
                    v: Val::Word(v.checked_add(b.1)?),
                    kind: *kind,
                }
            }
            Op::Def { p, t, v, kind } => {
                let v = match v {
                    Val::Shared(i, _) => match shared.get(i) {
                        Some(l) => Val::Shared(*i, l.clone()),
                        None => continue,
                    },
                    Val::FreshList(l) => match made.iter().find(|m| m.0 == *p) {
                        Some((_, places)) => Val::FreshList(moved_list(l, places, by)?.into()),
                        None => continue,
                    },
                    _ => continue,
                };
                Op::Def {
                    p: *p,
                    t: *t,
                    v,
                    kind: *kind,
                }
            }
            _ => continue,
        };
        out.push((i, new));
    }
    Some(out)
}

/// Whether two operations define the same macro but for its digits.
fn same_but_digits(a: &Op, b: &Op) -> bool {
    let (Op::Def { v: x, .. }, Op::Def { v: y, .. }) = (a, b) else {
        return false;
    };
    let (Val::FreshList(l) | Val::Shared(_, l), Val::FreshList(m) | Val::Shared(_, m)) = (x, y)
    else {
        return false;
    };
    let digit = |t: &i32| crate::regshift::is_digit(*t);
    let same =
        l.len() == m.len() && (l.iter().zip(m.iter())).all(|(t, u)| t == u || digit(t) && digit(u));
    let mut c = b.clone();
    if let Op::Def { v, .. } = &mut c {
        *v = x.clone();
    }
    same && same_op(a, &c)
}

/// Whether `(t, e)` is a meaning that [`Meaning::AnyMacro`] stands for.
fn any_macro(t: i32, e: i32) -> bool {
    (CALL..k::outer_call).contains(&t) && e != 0
}

/// Whether a control sequence read only as a token ([`Meaning::Token`])
/// acts on what it is read by, by its command `t`: `get_next` checks an
/// `\outer` one (`check_outer_validity`) and inserts an alignment template
/// at a `&` or `\cr` (tex.web §336, §342); `scan_toks` takes a `#` as a
/// parameter (§476, §479); `pass_text` counts the `\if`s and `\fi`s it
/// skips (§494).
fn token_matters(t: i32) -> bool {
    (k::tab_mark..=k::mac_param).contains(&t)
        || t == k::if_test
        || t == k::fi_or_else
        || t >= k::outer_call
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Context {
    /// The call is fed inside `\\ignorespaces`'s look-ahead (tex.web
    /// §1045, `bm_in_ign`), not by `big_switch`'s `get_x_token`. There the
    /// spaces the body gives before its first command are skipped, not
    /// run, and if the body gives no command the look-ahead reads on past
    /// it: a recording made in one place is replayed only in the same.
    ign: bool,
    mode: i32,
    interaction: i32,
    align_state: i32,
    scanner_status: i32,
    par_token: i32,
    /// The fonts' version, but for the stretched ones ([`main_version`],
    /// [`Entry::stretched`]).
    font_version: i32,
    hyph_version: i32,
    /// The current list's `aux` (`\spacefactor` and `clang`, or
    /// `\prevdepth`) at the call: a draw call's first spaces and lines
    /// depend on it.
    aux: u64,
    /// Whether pdfTeX's `save_tail` is null at the call. It names the node
    /// before the last auto kern (`\pdfappendkern`, `\pdfprependkern`),
    /// which `adjust_interword_glue` reads through for a space after the
    /// kern. A call changes it only by appending a character (to null) or
    /// an auto kern (to a node of its own), so what it leaves depends on
    /// this alone ([`Entry::clear_save_tail`]).
    save_tail_null: bool,
    /// pdfTeX's color stacks (`colorstackused`): `\pdfcolorstack <n>`
    /// checks `n` against them, and a draw call's whatsits name one. Only
    /// `\pdfcolorstackinit` (refused in a call) adds one, and a restore can
    /// take one away.
    color_stacks: i32,
}

/// How K2 keeps the value at one `eqtb` location.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum K2Kind {
    Glue,
    Shape,
    List,
    Equiv,
    Int,
}

/// K2's locations, `glue_base..=eqtb_size` in order, as runs `[a, b)` of
/// one kind ([`Globals::bm_k2_kind`]), the locations it leaves out
/// skipped.
fn k2_plan() -> &'static [(i32, i32, K2Kind)] {
    static PLAN: std::sync::OnceLock<Vec<(i32, i32, K2Kind)>> = std::sync::OnceLock::new();
    PLAN.get_or_init(|| {
        let mut v: Vec<(i32, i32, K2Kind)> = vec![];
        for p in GLUE_BASE..=EQTB_SIZE {
            let Some(k) = Globals::bm_k2_kind(p) else {
                continue;
            };
            match v.last_mut() {
                Some((_, b, kk)) if *b == p && *kk == k => *b = p + 1,
                _ => v.push((p, p + 1, k)),
            }
        }
        v
    })
}

/// Whether each word's low half (`hh().rh()`, `int()`) is the value at
/// its place in `want`: the comparison of K2's runs of equivalents and
/// integers, a few thousand words at every offer (beamer-30's slide: 6 %
/// of the edited page's typesetting compared one by one), made 16 words at
/// a time with no exit inside a block (lane T7-LETTERSTART).
fn low_halves_eq(words: &[crate::generated::types::memory_word], want: &[i32]) -> bool {
    if words.len() != want.len() {
        return false;
    }
    let (wb, wt) = words.as_chunks::<16>();
    let (vb, vt) = want.as_chunks::<16>();
    for (a, b) in wb.iter().zip(vb) {
        let mut d = 0u32;
        for k in 0..16 {
            d |= (a[k].0 as u32) ^ (b[k] as u32);
        }
        if d != 0 {
            return false;
        }
    }
    wt.iter().zip(vt).all(|(x, &y)| x.0 as u32 == y as u32)
}

/// A hash of K2, kept as values.
fn k2_hash_of(k2: &[i32]) -> u64 {
    let mut h: u64 = 0x243f_6a88_85a3_08d3;
    for &x in k2 {
        h = (h ^ x as u32 as u64)
            .wrapping_mul(0x0100_0000_01b3)
            .rotate_left(23);
    }
    h
}

/// A span's place (§19.15): its key from `bm_span_offer` without what an
/// edit of its line changes, the line's end and its text after `\begin`
/// (a picture on one line edited there is the same place), and the mode
/// (the main vertical list's page builder can keep one place missing where
/// the same lines in a box would hit); and, in a macro's body, the arguments
/// it goes on with (`args`, [`Globals::bm_span_args`]): each plot of a
/// table drawn by one macro is a place of its own (§25).
fn span_place(key: &[i32], mode: i32, args: u64) -> u64 {
    let kept = if key.first() == Some(&-7) {
        // (-7, line, loc, limit, state, index, in_open, the buffer..)
        [key[0], key[1], key[2], key[4], key[5], key[6], mode]
    } else {
        // (-8, line, index, name, in_open)
        [key[0], key[1], key[2], key[3], key[4], 0, mode]
    };
    kept.iter().fold(0x9e37_79b9_7f4a_7c15u64 ^ args, |h, &x| {
        (h ^ x as u32 as u64)
            .wrapping_mul(0x0100_0000_01b3)
            .rotate_left(23)
    })
}

/// A hash of K1, the context, K2 and K4: a variant is compared in full only
/// when its hash matches (a filter; the comparison decides).
fn key_hash(k1: &[i32], ctx: &Context, k2: &[i32], k4: &[i32]) -> u64 {
    let mut h: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut mix = |x: i32| {
        h = (h ^ x as u32 as u64)
            .wrapping_mul(0x0100_0000_01b3)
            .rotate_left(23);
    };
    for &x in k1.iter().chain(k2).chain(k4) {
        mix(x);
    }
    for x in [
        ctx.mode,
        ctx.interaction,
        ctx.align_state,
        ctx.scanner_status,
        ctx.par_token,
        ctx.font_version,
        ctx.hyph_version,
        ctx.aux as i32,
        (ctx.aux >> 32) as i32,
        ctx.save_tail_null as i32,
        ctx.color_stacks,
        ctx.ign as i32,
        k1.len() as i32,
        k2.len() as i32,
        k4.len() as i32,
    ] {
        mix(x);
    }
    h
}

struct Entry {
    /// A recording of this key was abandoned (`bm_abort`): the call reads
    /// the same values up to the same refusal, so a call that matches it is
    /// expanded for real without recording again, and the calls inside it
    /// are offered. Its operations are empty.
    doomed: bool,
    /// Calls inside it were replayed while it was recorded (§23): its
    /// operations are theirs, compressed, not the normal path's.
    nested: bool,
    /// How far above `first`, `pool_ptr` and `str_ptr` the call goes: an
    /// offer replays only where its normal path would not overflow the
    /// buffer, the pool or the string table (`crate::capacity`, #2308).
    cap: crate::capacity::Need,
    hash: u64,
    /// `k2_hash_of` K2.
    k2hash: u64,
    /// K1: the macro's body and its arguments.
    k1: Vec<i32>,
    ctx: Context,
    /// K2 and K4, as one stream of values. K2 is shared by the variants
    /// of a macro recorded in the same state (a typed letter's two states,
    /// recorded at each call), so it is kept once and compared once per
    /// offer.
    k2: std::rc::Rc<[i32]>,
    k4: Vec<i32>,
    /// K3: the meanings looked at, by location.
    k3: Pieces<(i32, Meaning)>,
    /// Names looked up (`\ifcsname`) and not found.
    absent: Vec<Absent>,
    /// KR: the registers read, by value, first read first.
    kr: Vec<(RegId, Vec<i32>)>,
    /// Box registers read before written, void when read (LaTeX's
    /// `\voidb@x`).
    voids: Vec<i32>,
    /// `line` when the recording read `\inputlineno` (LaTeX's `\begin`).
    line: Option<i32>,
    /// The job name when the recording expanded `\jobname`: one run's
    /// constant, but a host serves several documents on one thread, which
    /// share the store and, from the same format, the fonts' first version
    /// (lane REVIEW-BOXMEMO, BOX-MEMO.md §20).
    job: Option<Vec<i32>>,
    /// The names the call printed that a location does not always hold
    /// (`flashtex_bm_print_cs`): location, name.
    names: Vec<(i32, Vec<i32>)>,
    /// `cur_level` and `cur_group` at the call when the recording read
    /// `\currentgrouplevel` or `\currentgrouptype`.
    group: Option<(i32, i32)>,
    /// When the call ran the page builder (any caller: `\par`, `\penalty`,
    /// a box, ...): whether contributions waited at the call. With
    /// none it did nothing (with some the recording is refused:
    /// `flashtex_bm_build_page`), so the entry holds only in the same case
    /// (lane AUDIT-MATH: a replay over waiting ones left them off the page,
    /// and `\pagetotal` after it was the normal path's of before them).
    contrib: Option<bool>,
    /// The stretched fonts the recording's lines took, and those of its
    /// output and of the boxes it copied, each with what it is
    /// ([`Globals::bm_stretched_is`]): part of the key. pdfTeX makes one
    /// when a line first needs its ratio (`expand_font`, from `hpack`), with
    /// no control sequence that K3 could see: a call recorded after another
    /// paragraph made those it needs makes none; after a restore that took
    /// them away, the normal path makes them inside the call, and a replay
    /// would not (lane AUDIT-VF, x-review on #2272). Whatever other
    /// stretched fonts there are, the recording does not look at them (§29,
    /// §36).
    stretched: Vec<(i32, [i32; STRETCHED])>,
    /// The font and ratio of a copy a line needed and did not find, which
    /// refused the recording: the call is refused while there is none
    /// (another paragraph may make it before).
    lacks: Option<(i32, i32)>,
    /// Foreign box registers read for their dimensions or kind, and those
    /// moved into the output (the holes, in order): by `bm_box_key`.
    kb: Vec<(i32, Vec<i32>)>,
    /// Foreign box registers a span copied, by contents (§19.6).
    kc: Vec<(i32, BoxContents)>,
    holes: Vec<(i32, Vec<i32>)>,
    /// A draw call's output: the nodes it appended to the current list,
    /// and the list's `aux` after them.
    frag: Option<std::rc::Rc<crate::boxfrag::Frag>>,
    aux: u64,
    /// The call set `save_tail` to null where it was not (it appended a
    /// character, in a box of its own or in its output): a replay does too
    /// ([`Context::save_tail_null`]).
    clear_save_tail: bool,
    /// Where pdfTeX's `prev_tail` is after the call, when the call moved
    /// it: `Some(k)`, the `k`-th node after the tail the list had at the
    /// call (0: that tail); `Some(-1)`, anywhere else. `tail_append` sets
    /// it to the tail before the node it appends, and a letter due an auto
    /// kern (`\\pdfprependkern`, `\\pdfappendkern`) after an empty
    /// discretionary tests `link(prev_tail) = tail` to put the kern before
    /// the discretionary (pdftex.web, "If |tmp_k1| is not null then append
    /// that kern"). A replay appends without `tail_append`, and left it
    /// where it was: the kern then came after the discretionary.
    prev_tail: Option<i32>,
    /// A last `\\ignorespaces` (its token), run after the replay.
    trailer: Option<i32>,
    /// The normal path ran a command ([`Rec::commanded`]). Fed inside
    /// `\\ignorespaces`'s look-ahead ([`Context::ign`]), its first command
    /// ended that look-ahead, and a replay ends it too (`bm_ign_stop`);
    /// with none, the look-ahead reads on past the call either way.
    commanded: bool,
    ops: Vec<Op>,
    /// What a replay makes: `ops` without the groups that leave nothing
    /// behind or are known by their effect ([`compress_groups`]).
    fast: Pieces<Op>,
    /// The control sequences the call entered (`Op::NewCs`: name,
    /// location), in order: an offer checks they would land where they
    /// did (`bm_new_cs_placeable`).
    new_cs: Vec<(Vec<i32>, i32)>,
    /// Existing forms and images the call referred to (`\pdfrefxform`,
    /// `\pdfrefximage`): each must still be one of its type with the same
    /// dimensions (part of the key).
    obj_refs: Vec<ObjRef>,
    /// The destinations `\pdfdest` looked up, and whether a page had placed
    /// each: it then complains, and leaves none.
    dests: Vec<(DestKey, bool)>,
    /// Objects the call made (a `\pdfstartlink`'s), made again by a replay.
    new_objs: usize,
    /// The `obj_tab` rows and `avl` keys the call noted (OBJ-RENUMBER's
    /// journal, `crate::lineshift::note_obj_row`): a replay notes them again.
    obj_notes: Vec<u64>,
    /// What the call journaled for REG-SHIFT (`crate::regshift`: the sparse
    /// `\count`s it read or assigned, the macros it left with their digits):
    /// a replay, which runs no hook, journals it again.
    rs: crate::regshift::Replay,
    /// The macros of `k3` that held such digits when the call read them
    /// (`Rec::k3_marked`).
    k3_marked: Vec<crate::regshift::MarkedCs>,
    /// Fonts whose interword glue the call shares (an assignment's
    /// `GlueFrom(0, f)`, a fragment's `Spec::Font`), with its fields: each
    /// must be there with the same fields (part of the key).
    font_glues: Vec<(i32, [i32; 5])>,
    /// `\pdflastlink` after the call, when the call set it: the `i`-th of
    /// its new objects.
    last_link: Option<usize>,
    /// The control sequences a replay reports to the L5 read-set: the
    /// macro, K3's, and every one `ops` assigns or `\let`s from.
    rs_locs: Vec<i32>,
    /// `last_badness` after the call, when the call packed a box: a call that
    /// packs none leaves it as it was, which a replay must then do too (it
    /// is the state's, not the call's).
    last_badness: Option<i32>,
    /// A span's file and what it left (§19).
    span: Option<Box<SpanEntry>>,
    /// How far above the call's start its normal path takes each of TeX's
    /// stacks (`Room`): an offer replays only where the normal path would
    /// not overflow one (#2265).
    room: Room,
    /// The call ended a paragraph (`end_graf`), which sets `error_count` to
    /// 0 (tex.web §1096) where a replay leaves it: replayed only while the
    /// count is 0 (BOX-MEMO.md §17, errors).
    ends_graf: bool,
    /// A `true` dimension was read (`prepare_mag`, tex.web §288) with this
    /// `mag_set`, equal to `\mag`: it did nothing, and does nothing again
    /// while both are the same (`\mag` is in K2).
    mag_set: Option<i32>,
    last_used: u64,
    hits: u64,
    bytes: usize,
    /// Of `bytes`, a span's whole log, which only verification keeps.
    verify_bytes: usize,
    /// The stack peaks the call's normal path reached, relative to where it
    /// was offered (`crate::stackpeak`): a replay raises the statistics'
    /// high-water marks to them.
    peaks: crate::stackpeak::Marks,
}

/// How far above its start a call takes TeX's stacks, as their overflow
/// tests check them: the deepest group level at which it opens a group
/// (`new_save_level`, tex.web §274), and `save_ptr` (§273), `input_ptr`
/// (§321), `param_ptr` (§390) and `nest_ptr` (§216) where their tests
/// look. Each but the first is bounded by the high-water mark the
/// statistics keep (`max_save_stack` & co. at the call's end, less the
/// pointer at its start): exact when the call raised it, more than enough
/// when it did not. A replay pushes none of them, and the key holds no
/// stack position, so a call recorded with room to spare would replay where
/// its normal path stops with `TeX capacity exceeded`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Room {
    /// The deepest `cur_level` a group opens at, above the start's; -1 if
    /// the call opens no group.
    level: i32,
    save: i32,
    input: i32,
    param: i32,
    nest: i32,
}

/// The state a recording compares at its end with its start.
#[derive(PartialEq, Eq, Debug, Clone)]
struct Frame {
    cur_level: i32,
    save_ptr: i32,
    cond: (i32, i32, i32, i32),
    align_state: i32,
    strings: (i32, i32, i32),
    errors: (i32, i32),
    nest_ptr: i32,
    mode: i32,
    tail: i32,
    /// pdfTeX's `save_tail` ([`Context::save_tail_null`]).
    save_tail: i32,
    /// pdfTeX's `prev_tail` ([`Entry::prev_tail`]).
    prev_tail: i32,
    /// The call's list's `prev_graf` (`\\prevgraf` of a vertical list):
    /// `new_graf` sets it to 0 outside `eq_define` (tex.web §1091), even
    /// for an empty paragraph that appends nothing (`\\noindent\\par`).
    prev_graf: i32,
    page: Vec<i64>,
    fonts: (i32, i32),
    font_glue: Vec<i32>,
    marks: Vec<i32>,
    /// `obj_ptr` and `sys_obj_ptr` (pdftex.web: an object stream's number
    /// is taken from `sys_obj_ptr` with `obj_ptr` left behind it, "not
    /// accessible to user", until the next object makes them equal again).
    obj_ptr: (i32, i32),
    interaction: i32,
    arm: (i32, i32),
    outputs: (i32, i32, u64, usize, usize),
    /// `selector`, and how many notes and warnings the run has given the
    /// host so far (`crate::diag`), and errors.
    said: (i32, usize, u64, u64),
    /// The line-shift journal (`crate::lineshift::journal_mark`).
    lines: (u64, Vec<(i32, i32)>, bool),
    /// The call's list's `aux` and `eTeX_aux`, and in math mode the words of
    /// its tail noad: commands that change the list in place, appending
    /// nothing (#2266). `\over` on an empty math list sets
    /// `incompleat_noad` (tex.web §1181); `\limits` sets the tail op noad's
    /// subtype (§1159), and `^`, `_` fill its scripts (§1176, §1186); a
    /// letter the font lacks sets `space_factor` (§1034, §1036).
    aux: u64,
    eaux: i32,
    tail_noad: Vec<u64>,
    /// Its object notes (`crate::lineshift::objs_len`).
    obj_notes: usize,
}

/// An existing object a recording referred to: its type, its number, and
/// its width, height and depth (`obj_xform_width` & co.).
#[derive(Clone, Debug, PartialEq, Eq)]
struct ObjRef {
    t: i32,
    n: i32,
    dims: [i32; 3],
}

/// What a span (§19) read of its file: the lines `input_ln` read, each raw
/// with the stream's offset after it, counted from the offset at the call.
/// Part of the key: the file must hold the same lines there now.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SpanFile {
    /// The file level's file, as the run opened it.
    path: String,
    lines: Vec<(Vec<u8>, u64)>,
}

/// A file a span opened with `\openin` (§34): its name as TeX looked it up,
/// and what it held, `None` for a file not found. Part of the key: a file
/// the run wrote before the call counts by what it holds there.
type DataFile = (Vec<u8>, Option<std::rc::Rc<[u8]>>);
/// The most a span's files may hold together to be kept in its key.
const MAX_DATA_BYTES: usize = 1 << 20;

/// Where a span left its file level (§19), counted from its `start`: when
/// the span read a line, the line in the buffer (`buffer[start..=limit]`;
/// else empty: the buffer is as it was); `loc`, `limit`, the state; `first`
/// and, when the span read a line, `last` and the buffer's high mark;
/// `line`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SpanEnd {
    buf: Vec<i32>,
    loc: i32,
    limit: i32,
    state: i32,
    first: i32,
    last: Option<i32>,
    max_buf: Option<i32>,
    /// `max_buf_stack` at the call: with `max_buf` `None` the span's own
    /// high mark is at most this, so a replay needs `max_buf_stack` at
    /// least this (a restored checkpoint can leave it lower); comparisons
    /// compare the high mark each leaves instead ([`SpanEnd::same`]).
    max_buf0: i32,
    line: i32,
    /// The line-shift journal's entries the span made (`\inputlineno`
    /// reads of its file level's lines, tikz-cd's `\tikzcd@lineno`), each
    /// as its line's distance from the span's first.
    journal: Vec<i32>,
}

impl SpanEnd {
    /// The buffer's high mark a replay of `self` leaves after a call at
    /// which it was `at` (both counted from the line's start).
    fn high_mark(&self, at: i32) -> i32 {
        self.max_buf.map_or(at, |m| m.max(at))
    }

    /// Does a replay of the recorded `self` leave the state the normal
    /// path's `b` (of a call at the same place) left? Equal but for the
    /// high mark, where each leaves the same one from `b`'s call.
    fn same(&self, b: &SpanEnd) -> bool {
        let strip = |e: &SpanEnd| SpanEnd {
            max_buf: None,
            max_buf0: 0,
            ..e.clone()
        };
        strip(self) == strip(b)
            && (self.max_buf.is_some() || self.max_buf0 <= b.max_buf0)
            && self.high_mark(b.max_buf0) == b.high_mark(b.max_buf0)
    }
}

/// A span begun in vertical mode inside a box (§19.3): it started a
/// paragraph (`new_graf`), which is still open at its end. The nodes it
/// appended to the box's list before (the paragraph skip), the paragraph's
/// level (`mode_line`, `prev_graf`, `aux`) and its list.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Graf {
    outer: crate::boxfrag::Frag,
    inner: crate::boxfrag::Frag,
    ml: i32,
    pg: i32,
    aux: u64,
}

/// The source positions of a span's output nodes (§19.4), in the order
/// [`Globals::bm_nodes`] visits them: the outer fragment's (or the draw
/// fragment's), then the paragraph's list head and its fragment's.
type Positions = Vec<crate::displaylist::SidePos>;

/// What a span read of a token list's F (§19.10): its tokens (`None`: F is a
/// file), and the arguments its `out_param` tokens name.
type SpanRead = (Option<Vec<i32>>, Vec<(i32, Vec<i32>)>);

/// A box a call left in a register, by value: what [`Val::Box`] makes again.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct KeptBox {
    frag: crate::boxfrag::Frag,
    /// Its nodes' source positions and SyncTeX fields where a span made it,
    /// which reads many lines (empty for a macro call, whose nodes all have
    /// the call's).
    pos: Positions,
    lines: Synced,
}

impl KeptBox {
    fn bytes(&self) -> usize {
        self.frag.bytes() + std::mem::size_of_val(&self.pos[..]) + 8 * self.lines.len()
    }
}

/// The SyncTeX tag and line of each of those nodes: [`OWN_TAG`] for the tag
/// `get_node` writes at the span's file level, with line 0 where the node
/// has neither.
type Synced = Vec<(i32, i32)>;
const OWN_TAG: i32 = -1;

/// A box by its contents and positions; and its SyncTeX fields, where the
/// span's output has them (a copy of its list; else none here: a `\\copy` is
/// made again from the box).
type BoxContents = (crate::boxfrag::Frag, Positions, Synced);

/// One of the nodes a block gave the page, as the page builder reads it
/// (tex.web §1000 ff.): enough to say where the page would end
/// ([`Globals::bm_block_quiet`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PageItem {
    /// A box or a rule: its height and depth.
    Box(i32, i32),
    /// A whatsit.
    Mark,
    /// Its natural width and its (finite) shrink.
    Glue(i32, i32),
    Kern(i32),
    Penalty(i32),
}

/// What a block reads of the page it goes on: what `\\lastskip`,
/// `\\lastkern`, `\\lastpenalty` and `\\lastnodetype` are there before its
/// first node (the page builder's, with no contribution waiting), and the
/// main vertical list's `\\prevgraf`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BlockStart {
    skip: Option<[i32; 5]>,
    kern: i32,
    penalty: i32,
    node_type: i32,
    pg: i32,
    /// `ls_pack_tag` (`crate::lineshift`) names the block's file.
    pack: bool,
}

/// A block: a span on the main vertical list, an environment between two
/// paragraphs (§24).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Block {
    start: BlockStart,
    /// `\\pagegoal`, `\\pagetotal` & co. at the call, when it read one
    /// ([`Globals::bm_page_sums`]).
    page: Option<[i32; 9]>,
    /// The nodes the page builder took; the others of its output wait on
    /// the contribution list.
    items: Vec<PageItem>,
    /// `\\prevgraf` after it, and [`BlockStart::pack`].
    pg: i32,
    pack: bool,
}

/// A block's recording ([`Block`]).
struct BlockRec {
    start: BlockStart,
    page0: [i32; 9],
    page_read: bool,
    /// `page_tail`, `insert_penalties`, `dead_cycles` and `total_pages` at
    /// the call.
    page_tail: i32,
    pages: [i32; 3],
}

/// What a span keeps besides a call's entry (§19).
#[derive(Clone, Debug)]
struct SpanEntry {
    block: Option<Block>,
    file: SpanFile,
    end: SpanEnd,
    graf: Option<Graf>,
    pos: Positions,
    /// The nodes' SyncTeX fields: `get_node` gives a rebuilt node the line
    /// of the span's first, and a list copied out of a foreign box
    /// (`\\unhcopy`) keeps that box's.
    lines: Synced,
    /// The foreign box registers whose `\copy` its output holds
    /// (`Node::Copy`, in order, §19.6).
    copies: Vec<i32>,
    /// A token list's F (§19.10): the tokens the span read from it.
    toks: Option<Vec<i32>>,
    /// F a macro's body: the arguments its `out_param` tokens among
    /// `toks` name (the parameter's number, 1-9, and its tokens), each
    /// once, in number order (§19.10).
    params: Vec<(i32, Vec<i32>)>,
    /// Those tokens were F's last and TeX ended F inside the span (§25).
    ended: bool,
    /// What it printed.
    said: Option<Box<Said>>,
    /// [`Rec::files`].
    files: Option<Vec<DataFile>>,
    /// [`Rec::unopened`].
    unopened: u16,
    /// What it wrote to each output stream with a file open.
    wrote: Vec<(usize, Vec<u8>)>,
}

/// What a span printed on the terminal and in the log (§32): the reports of
/// a table's overfull and underfull boxes, a package's messages. A replay
/// writes the same bytes, so it must begin as the recording did: with the
/// same `selector` and `history`, and at the same place of the output's
/// line; or, where the text begins with a new line, at any but the first.
#[derive(Clone, Debug, PartialEq)]
struct Said {
    log: Vec<u8>,
    term: Vec<u8>,
    selector: i32,
    history: i32,
    /// `history` after it: a print may be the run's first warning.
    history1: i32,
    /// `file_offset` and `term_offset` at the start (-1: any but 0) and at
    /// the end.
    at: (i32, i32),
    after: (i32, i32),
    /// The host's notes of the reports, their places in the terminal's text
    /// counted from the recording's start, and where the first and last
    /// character of each report's box come from (a number of a place in
    /// the source does not stay, §19.4).
    notes: Vec<(crate::diag::Note, [crate::displaylist::SidePos; 2])>,
    warnings: u64,
}

impl Said {
    fn bytes(&self) -> usize {
        let note = |n: &crate::diag::Note| {
            let frames = n.frames.iter();
            256 + n.text.len()
                + frames
                    .map(|f| 160 + f.name.len() + f.before.len() + f.after.len())
                    .sum::<usize>()
        };
        128 + self.log.len()
            + self.term.len()
            + self.notes.iter().map(|(n, _)| note(n)).sum::<usize>()
    }
}

/// A paragraph skip a span's `new_graf` appended to the main vertical
/// list (§19.3), as it was then: the node, its glue specification and that
/// specification's words, and its source position. The page builder took
/// it at once (and may have thrown it away), so it is kept from here.
#[derive(Clone)]
struct GlueRec {
    p: i32,
    words: [u64; 2],
    spec: i32,
    spec_words: [u64; 4],
    pos: crate::displaylist::SidePos,
    sync: (i32, i32),
}

/// What a span's recording noted of the paragraphs `new_graf` began on the
/// main vertical list (§19.3). LaTeX begins every paragraph twice (ltpara:
/// `\everypar` ends the paragraph `new_graf` began, empty, and begins it
/// again with `\noindent`), and each time the page builder runs: the
/// paragraph skips, in order, the outer list's tail after the page builder's
/// last run, and the page's state then with the parameters it read (each
/// run's the same).
struct GrafNote {
    glues: Vec<GlueRec>,
    tail: i32,
    page: Option<(Vec<i64>, PageParams)>,
}

/// What the page builder reads of `eqtb` ([`Globals::bm_page_params`]).
type PageParams = [i64; 10];

/// A span's recording: the file level's input-stack index and file.
struct SpanRec {
    block: Option<BlockRec>,
    f: i32,
    index: i32,
    file: SpanFile,
    /// A token list's F (§19.10): its list (`start`) and `loc` at the call.
    toks: Option<(i32, i32)>,
    /// Where TeX read at the call, for a token list's F ([`Globals::bm_pos`]);
    /// else `SidePos::Raw(0)`.
    here: crate::displaylist::SidePos,
    /// F was used up and TeX ended it (`flashtex_bm_list_ended`, §25): what
    /// the span read of it. The level at F's place is from then on the
    /// span's own, and the span ends on the level below.
    ended: Option<SpanRead>,
    /// The stream's offset at the call, and `max_buf_stack`.
    at: u64,
    max_buf: i32,
    graf: Option<GrafNote>,
    /// The current list's `eTeX_aux` at the call.
    etex_aux: i32,
    /// `line` at the call, and the line-shift journal's count of entries.
    line0: i32,
    journal: u64,
    /// Between `new_graf`'s hooks 0 and 1 on the main vertical list
    /// (`flashtex_bm_new_graf`): the page builder's run there is the
    /// paragraph's, which [`GrafNote`] notes and the replay runs again
    /// (§19.3), not one `flashtex_bm_build_page` refuses.
    in_graf_page: bool,
    /// [`Globals::bm_page_params`] at the call. A replay runs the page
    /// builder with the values the whole log leaves, and offers the span
    /// where `bm_page_quiet` finds it quiet with the values at the call;
    /// the normal path ran it with those at `new_graf`. All three must
    /// be the same (§19.3).
    params0: PageParams,
    /// A file's F: e-TeX's `eof_seen` for it at the call.
    eof0: bool,
}

impl SpanRec {
    /// The level the span ends on: F, or the one below if F was ended.
    fn level(&self) -> i32 {
        self.f - i32::from(self.ended.is_some())
    }
}

struct Rec {
    /// A command ran during the recording (`flashtex_bm_command`).
    commanded: bool,
    /// A span's place ([`span_place`]), where its abandon is noted
    /// ([`Fruit::abandoned`]).
    place: Option<u64>,
    cs: i32,
    /// The macro called: `cs` itself, or for a span `\begin` (`cs` is then
    /// the environment's control sequence, the store's key).
    call: i32,
    span: Option<SpanRec>,
    /// A span set its own level's `prev_graf` to 0 (`new_graf`): kept only
    /// if the paragraph is still open at its end ([`Globals::bm_new_graf_start`]).
    pg_zeroed: bool,
    /// Where the call started in the buffer, the pool and the string
    /// table, whose markers measure it (`crate::capacity`).
    cap: crate::capacity::Probe,
    obj_refs: Vec<ObjRef>,
    dests: Vec<(DestKey, bool)>,
    new_objs: Vec<i32>,
    last_link: i32,
    /// The input level of the body.
    base: i32,
    /// `save_scanner_status`: the status the body runs with.
    scanner: i32,
    start: Frame,
    k1: Vec<i32>,
    ctx: Context,
    k2: Vec<i32>,
    k4: Vec<i32>,
    k3: Vec<(i32, Meaning)>,
    /// Those whose macro held digits of a sparse `\count` that REG-SHIFT
    /// follows (`Globals::rs_marks_of`), as the call read it.
    k3_marked: Vec<crate::regshift::MarkedCs>,
    /// The locations `k3` holds a [`Meaning::Token`] for, and its
    /// [`Meaning::Name`]s: whether it holds one already, without a search
    /// (a span reads thousands, §19.14).
    k3_tokens: IntSet,
    /// (By location: a name `id_lookup` finds at `p` is `text(p)`'s, the
    /// same at every look-up, so `(p, name)` pairs are told by `p`.)
    k3_names: IntSet,
    /// Those `k3` holds a [`Meaning::AnyMacro`] for.
    k3_any: IntSet,
    /// Those of `sources` whose meaning at the call `k3` holds: they or a
    /// copy of them were read.
    k3_copied: IntSet,
    /// The sources of [`Rec::copies_of`], with what each held at the call:
    /// none while it holds it still (`bm_keep_source`).
    sources: HashMap<i32, Option<Held>, IntHash>,
    /// The sources of the copies of macros from before the call that a
    /// `\let` of it made ([`copy_key`]).
    copies_of: HashMap<u64, Vec<i32>, IntHash>,
    absent: Vec<Absent>,
    voids: Vec<i32>,
    kr: Vec<(RegId, Vec<i32>)>,
    /// The registers `kr` holds ([`RegId::key`]), without a search.
    kr_ids: HashSet<u64, IntHash>,
    /// Registers the call assigned globally: read after that, they hold
    /// what the call put there ([`RegId::key`]).
    gwritten: HashSet<u64, IntHash>,
    /// Registers a group of the call assigned before anything read them:
    /// what they held at the call. Part of the key only once a read finds
    /// that value again (`bm_note_reg`, BOX-MEMO.md §17).
    reg_pre: HashMap<u64, Vec<i32>, IntHash>,
    line_read: bool,
    /// The stretched fonts the call's lines took (`flashtex_bm_stretch`).
    stretch: Vec<i32>,
    /// `Entry::lacks`.
    lacks: Option<(i32, i32)>,
    /// The call ran the page builder (`flashtex_bm_build_page`), and
    /// whether contributions waited at the call (`Entry::contrib`).
    built_page: bool,
    contrib_waits: bool,
    /// The call expanded `\jobname` (`Entry::job`).
    job_read: bool,
    names: Vec<(i32, Vec<i32>)>,
    names_seen: HashSet<i32>,
    group_read: bool,
    /// `cur_level` and `cur_group` at the call.
    group0: (i32, i32),
    /// (register, box) for each box the call put in a register (or made
    /// void by moving its box out, box 0): read, a register holding one of
    /// them is the call's own, not an input; a register holding a box the
    /// call did not put there (a group ended) is foreign.
    boxes: HashSet<(i32, i32)>,
    /// `boxes` as it was where each open group of the call began: the
    /// group's `unsave` puts back every register it saved, and with it
    /// whether the register is the call's (`flashtex_bm_unsave`).
    box_stack: Vec<HashSet<(i32, i32)>>,
    /// Box registers assigned globally: the replay assigns each what it
    /// holds when the call ends, at the end of the log: void, or a box a
    /// span left there, by value (§19.18). Any other box is refused.
    gboxes: Vec<i32>,
    /// A foreign box register just fetched, waiting for what is done with
    /// it (`flashtex_bm_box_use`): (register, box).
    pending_box: Option<(i32, i32)>,
    /// A register the call wrote, just fetched, whose box is or holds a
    /// hole: only its dimensions, a test or a move may follow (`\copy`
    /// would read the hole's contents, which the key does not hold).
    /// (register, whether its box is the hole itself)
    pending_own: Option<(i32, bool)>,
    /// A foreign box register whose dimension a span is assigning, until
    /// the value is scanned (`flashtex_bm_box_dimen`).
    alter: Option<i32>,
    kb: Vec<(i32, Vec<i32>)>,
    /// Foreign box registers a span copied (`\copy`), by contents (§19.6).
    kc: Vec<(i32, BoxContents)>,
    /// (register, copy) of each `\copy` of a foreign register a span made,
    /// and the register of the one being made (§19.6).
    copies: Vec<(i32, i32)>,
    copying: Option<i32>,
    /// The SyncTeX tags in the foreign boxes whose lists the span copied
    /// (`\\unhcopy`, `\\unvcopy`): its output may hold them.
    tags: Vec<i32>,
    /// (register, box node, key) of each box moved out of a foreign register
    holes: Vec<(i32, i32, Vec<i32>)>,
    ops: Vec<Op>,
    /// The log's size, for its bound.
    whole: WholeLog,
    /// What the log said before it was last shortened ([`Rec::shorten`]).
    cut: Cut,
    /// The control sequences the call entered (`Op::NewCs`), in order.
    created: Vec<i32>,
    /// The strings those and the names of the files it opened made, in order.
    strs: Vec<i32>,
    /// The files it opened with `\openin` (§34); `Some` once it used an
    /// input stream, all 16 of which were closed at the call.
    files: Option<Vec<DataFile>>,
    /// The streams it wrote to with `\immediate\write` that no `\openout`
    /// had open, a bit each: the text went to the terminal and the log, or
    /// (stream 17, `\write-1`) the log alone, and is what the call printed
    /// (`Said`, §32).
    unopened: u16,
    /// The streams it wrote to with `\immediate\write` whose files were
    /// open, and how long each file was before.
    wrote: Vec<(usize, u64)>,
    /// It ran `\scantokens`.
    scanned: bool,
    /// The call packed a box (`hpack`, `vpackage`), so it set `last_badness`.
    packed: bool,
    /// A call was replayed inside the recording ([`Entry::nested`]); the
    /// room the replayed ones take from the recording's start, on TeX's
    /// stacks and in the buffer, the pool and the string table.
    nested: bool,
    nest_room: Room,
    nest_cap: crate::capacity::Need,
    /// The deepest `cur_level` above the start's at which the call opened a
    /// group (`flashtex_bm_group`), -1 for none; and `param_ptr` at the
    /// start ([`Room`]).
    peak_level: i32,
    param0: i32,
    /// The call ended a paragraph (`flashtex_bm_end_graf`).
    ends_graf: bool,
    /// [`Entry::mag_set`].
    mag_set: Option<i32>,
    /// Verifying the entry of this index (of `store[cs]`), its registers
    /// moved by these ([`Moved::by`]).
    verify: Option<usize>,
    moved: Vec<(i32, i32)>,
    /// The stack shadows it lowered at its start, and its levels then
    /// (`crate::stackpeak`); the peaks, once it ended.
    pk_saved: crate::stackpeak::Marks,
    pk_base: crate::stackpeak::Marks,
    pk_rel: Option<crate::stackpeak::Marks>,
}

/// What a finished recording takes from its whole log, kept of the
/// operations [`Rec::shorten`] leaves out.
#[derive(Default)]
struct Cut {
    /// How often it was shortened, and the operations it had each time,
    /// added up.
    times: u32,
    ops: u32,
    /// [`save_words_more`] of the log each time: the most.
    more: i32,
    /// [`log_locs`] and [`log_glue_fonts`].
    locs: HashSet<i32, IntHash>,
    glue_fonts: Vec<i32>,
}

/// The first name [`Rec::shorten`] gives a list several operations share
/// ([`Val::Shared`]): past every place in a log.
const CUT_IDS: u32 = 1 << 30;

impl Rec {
    /// Log `o`; or, where the log would grow past [`MAX_LOG_BYTES`], even
    /// shortened, log nothing and say so: the caller gives the recording up
    /// (`Log`).
    fn log(&mut self, o: Op) -> bool {
        let cap = self.whole.cap;
        if !self.whole.grow(&o) {
            self.shorten();
            // (one that stays long would be shortened again and again)
            if self.whole.bytes() > MAX_LOG_BYTES / 2 || !self.whole.grow(&o) {
                return false;
            }
        }
        // (the log grows by doubling up to the bound, not past it)
        if self.whole.cap != cap {
            self.ops
                .reserve_exact(self.whole.cap.saturating_sub(self.ops.len()));
        }
        self.ops.push(o);
        true
    }

    /// Put each group that ended in the place of its effect, as the end of
    /// the recording does ([`compress_groups_with`]; BOX-MEMO.md §31). A
    /// table of plots assigns some 10^6 times in its cells' groups, and a
    /// few thousand assignments outlive them.
    #[cold]
    fn shorten(&mut self) {
        let ops = std::mem::take(&mut self.ops);
        self.cut.more = self.cut.more.max(save_words_more(&ops));
        self.cut.locs.extend(log_locs(&ops));
        for f in log_glue_fonts(&ops) {
            if !self.cut.glue_fonts.contains(&f) {
                self.cut.glue_fonts.push(f);
            }
        }
        let n = ops.len() as u32;
        let mut names_first = ops;
        new_cs_first_in_place(&mut names_first);
        let mut ops = compress_groups_with(&names_first, true);
        // (it names a shared list by its place in the log it was given,
        // where the next time another list may be)
        let base = CUT_IDS + self.cut.ops;
        for o in &mut ops {
            if let Op::Def {
                v: Val::Shared(id, _),
                ..
            } = o
            {
                if *id < CUT_IDS {
                    *id += base;
                }
            }
        }
        self.cut.times += 1;
        self.cut.ops += n;
        self.whole = WholeLog::default();
        for o in &ops {
            self.whole.grow(o);
        }
        self.ops = ops;
    }
}

/// The locations `ops` assign, and those whose meanings they take.
fn log_locs(ops: &[Op]) -> impl Iterator<Item = i32> + '_ {
    ops.iter()
        .filter_map(|o| match o {
            Op::Def { p, v, .. } => Some((
                *p,
                match v {
                    Val::LetCs(s) => Some(*s),
                    _ => None,
                },
            )),
            _ => None,
        })
        .flat_map(|(p, s)| std::iter::once(p).chain(s))
}

/// The fonts whose interword glue `ops` share ([`Val::GlueFrom`]).
fn log_glue_fonts(ops: &[Op]) -> impl Iterator<Item = i32> + '_ {
    ops.iter().filter_map(|o| match o {
        Op::Def {
            v: Val::GlueFrom(0, f),
            ..
        }
        | Op::Sa {
            v: Val::GlueFrom(0, f),
            ..
        } => Some(*f),
        _ => None,
    })
}

/// The size of a recording's log, for its bound ([`Rec::log`]), counted as
/// the log was kept when the bound was set (§19.18): its operations at
/// [`WHOLE_OP_BYTES`] each, the room made for them (doubling up to the
/// bound), and their lists as vectors grown token by token hold them. Its
/// operations and lists smaller (§19.20), the log holds less; counted so,
/// the same recordings are given up, at the same operation, as before.
#[derive(Default)]
struct WholeLog {
    len: usize,
    cap: usize,
    heap: usize,
}

/// An operation's size when the bound was set (a list's vector in it).
const WHOLE_OP_BYTES: usize = 48;

impl WholeLog {
    /// What `o` held outside the log when the bound was set: a list as a
    /// vector grown by `push` holds it (the vectors `bm_tokens` made).
    fn heap(o: &Op) -> usize {
        let pushed = |n: usize| {
            if n == 0 {
                0
            } else {
                n.next_power_of_two().max(4)
            }
        };
        match o {
            Op::Def {
                v: Val::FreshList(l) | Val::Shared(_, l),
                ..
            }
            | Op::Sa {
                v: Val::FreshList(l) | Val::Shared(_, l),
                ..
            } => 16 + 4 * pushed(l.len()),
            _ => op_heap_bytes(o),
        }
    }

    fn bytes(&self) -> usize {
        self.len * WHOLE_OP_BYTES + self.heap
    }

    /// One operation more: whether the whole log stays within
    /// [`MAX_LOG_BYTES`].
    fn grow(&mut self, o: &Op) -> bool {
        let (heap, size) = (Self::heap(o), WHOLE_OP_BYTES);
        let room = MAX_LOG_BYTES.saturating_sub(self.heap + heap) / size;
        if self.len == self.cap {
            if room <= self.len {
                return false;
            }
            self.cap = (2 * self.cap).max(4).min(room);
        } else if self.cap > room {
            return false;
        }
        self.heap += heap;
        self.len += 1;
        true
    }
}

#[derive(Default)]
struct State {
    store: HashMap<i32, Vec<Entry>>,
    /// Per macro, its variants' indices by the hash of K1 and the context
    /// (`Entry::hash`), made again from `store` after a variant is added
    /// or dropped (`stale`).
    index: HashMap<i32, HashMap<u64, Vec<usize>>>,
    stale: HashSet<i32>,
    /// Macros' recordings abandoned since one was kept ([`ABORT_BUDGET`]).
    /// A span has its place's instead (`Fruit::abandoned`).
    aborts: HashMap<i32, u32>,
    /// A span's recordings since its place last hit (§19.15), by the
    /// environment and [`span_place`].
    fruit: HashMap<(i32, u64), Fruit>,
    /// The offer's next lines of F, as `bm_span_pick` read them: their
    /// hash (§19.15).
    span_lines: Option<u64>,
    /// The offer under way is a span's (its misses are counted as the
    /// spans' too).
    span_offer: bool,
    rec: Option<Rec>,
    clock: u64,
    bytes: usize,
    /// Of `bytes`, the entries' `verify_bytes`.
    verify_bytes: usize,
    stats: Stats,
    stats_dirty: u64,
}

/// What a span's place did since it last hit (§19.15).
#[derive(Default)]
struct Fruit {
    /// Recordings begun there since.
    recorded: u32,
    /// Offers not recorded since the last recording.
    skipped: u32,
    /// What the last offer read, and the last recording: K1 and the
    /// context, and F's next lines if they were read (`State::span_lines`).
    seen: Option<u64>,
    seen_recorded: Option<u64>,
    /// A recording made because the lines settled, since the last hit.
    settled: bool,
    /// What a recording abandoned there read (`seen_recorded` then): an
    /// offer that reads the same is not recorded again, as a doomed entry
    /// (`Entry::doomed`) would make it. That entry holds the whole key up
    /// to the refusal; a picture refused for what it does (it writes to the
    /// log, `Output`; its log outgrows `MAX_LOG_BYTES`, `Log`) read
    /// hundreds of thousands of operations first, and a key that differs
    /// in any of them cost that again at every keystroke (§19.23).
    abandoned: Option<u64>,
    /// ... and what that recording lacked (`Entry::lacks`).
    lacks: Option<(i32, i32)>,
    /// A block's text at the last offer that found no entry (§24): it is
    /// recorded only once it is offered with the same text again.
    text: Option<u64>,
}

/// The recording's hot state, outside `ST`'s `RefCell` borrow: the body's
/// input level, and what it has done with each control sequence
/// (`seen[p] - stamp`, one of [`SEEN_READ`], [`SEEN_TOKEN`],
/// [`SEEN_WRITTEN`], [`SEEN_COPY`], [`SEEN_MACRO`]; any other value: nothing
/// yet), so that `get_next`'s hook costs a load and a compare. `stamp`
/// moves on by 8 at each recording.
///
/// It is the engine's (`Globals::host`, outside the word space, which no
/// checkpoint restores, as no restore touched the thread's copy it was
/// before), so that the hook's test of a token that changes nothing is
/// made where `get_next` reads it ([`Globals::flashtex_bm_next`]), with no
/// call and no thread-local look-up: some 10^7 tokens a first key at a
/// picture, a third of what recording it cost (BOX-MEMO.md §19.21).
#[derive(Default, Debug)]
pub struct Fast {
    base: i32,
    /// A span's file level (`base - 1`), else -1: the one level below the
    /// body the recording may read (§19).
    span_f: i32,
    stamp: u32,
    seen: Vec<u32>,
    /// The control sequences the recording assigned before it read their
    /// meaning ([`SEEN_WRITTEN`]), with what each held then, `(p, eq_type,
    /// equiv)`. A read that finds it there again (an `\endgroup` brought it
    /// back) is a first read (BOX-MEMO.md §17). (A list searched from its
    /// end, once: a pgfplots span assigns thousands before it reads them,
    /// and the search was a sixth of its recording, §19.14.)
    pre: IntMap<(i32, i32)>,
    /// How many control sequences the recording assigned before it read
    /// them (`Stats::k3_written_first`).
    written_first: u32,
    /// The glue specifications the state held where the recording began
    /// (`eqtb`'s glue entries, e-TeX's sparse glue registers, the fonts'
    /// interword glue), sorted: [`Globals::bm_spec_from_state`].
    start_specs: Vec<i32>,
    /// A call is being replayed inside the recording ([`Globals::bm_nest`]):
    /// the value the operation being replayed assigns, for the observer of
    /// its assignment; and why the recording is to be given up after it.
    nesting: bool,
    /// The span offered last is a block (§24), and so is the recording in
    /// progress.
    block_offer: bool,
    /// The span offered last: [`Globals::bm_span_args`].
    span_args: u64,
    block: bool,
    nest_val: Option<Val>,
    nest_why: Option<&'static str>,
}

/// `p`'s meaning is in K3 in full (or it is the macro itself).
const SEEN_READ: u32 = 0;
/// `p` was read only as a token: K3 has [`Meaning::Token`].
const SEEN_TOKEN: u32 = 1;
/// `p` was assigned before anything read its meaning: what it held is in
/// `Fast::pre`, and not in the key.
const SEEN_WRITTEN: u32 = 2;
/// ... and a `\let` of the call gave it a copy of a macro from before the
/// call ([`Rec::copies_of`]): written too.
const SEEN_COPY: u32 = 3;
/// `p` was read only for the macro it holds: K3 has [`Meaning::AnyMacro`]
/// (which says what [`Meaning::Token`] does too).
const SEEN_MACRO: u32 = 4;

/// Whether `d` is a mark of a control sequence the recording assigned
/// (`d` is any other number, mostly a large one, where it did nothing).
fn written(d: u32) -> bool {
    d == SEEN_WRITTEN || d == SEEN_COPY
}

/// A key by location (`bm_key_by_loc`): each location and its values.
type KeyByLoc = Vec<(i32, Vec<i32>)>;

thread_local! {
    /// Debugging misses: the key by location of the last recording, per macro.
    static LAST_KEY: RefCell<HashMap<i32, KeyByLoc>> = RefCell::new(HashMap::new());
    static CONFIG: RefCell<Option<Config>> = const { RefCell::new(None) };
    static ST: RefCell<State> = RefCell::new(State::default());
}

fn with_config<R>(f: impl FnOnce(&Config) -> R) -> R {
    CONFIG.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_none() {
            let mode = match std::env::var("FLASHTEX_BOXMEMO").as_deref() {
                Ok("on") | Ok("1") => Mode::On,
                Ok("verify") => Mode::Verify,
                Ok("off") | Ok("0") => Mode::Off,
                _ if DEFAULT_ON.load(std::sync::atomic::Ordering::Relaxed) => Mode::On,
                _ => Mode::Off,
            };
            let names = match std::env::var("FLASHTEX_BOXMEMO_NAMES") {
                Ok(v) => v
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(|s| s.as_bytes().to_vec())
                    .collect(),
                Err(_) => DEFAULT_NAMES
                    .iter()
                    .map(|s| s.as_bytes().to_vec())
                    .collect(),
            };
            let spans = std::env::var("FLASHTEX_BOXMEMO_SPANS")
                .map(|v| {
                    v.split(',')
                        .filter(|s| !s.is_empty())
                        .map(|s| s.as_bytes().to_vec())
                        .collect()
                })
                .unwrap_or_else(|_| {
                    DEFAULT_SPANS
                        .iter()
                        .map(|s| s.as_bytes().to_vec())
                        .collect()
                });
            *c = Some(Config {
                mode,
                names,
                spans,
                stats_out: std::env::var("FLASHTEX_BOXMEMO_STATS").ok(),
                debug: std::env::var_os("FLASHTEX_BOXMEMO_DEBUG").is_some(),
                verify_fail: std::env::var_os("FLASHTEX_BOXMEMO_VERIFY_FAIL").is_some(),
                full_in_host: std::env::var_os("FLASHTEX_BOXMEMO_FULL_VERIFY_HOST").is_some(),
                fault_swap: match std::env::var("FLASHTEX_BOXMEMO_FAULT").as_deref() {
                    Ok("swap-let") => Some(Swap::Let),
                    Ok("swap-glue") => Some(Swap::Glue),
                    _ => None,
                },
            });
        }
        f(c.as_ref().unwrap())
    })
}

pub fn mode() -> Mode {
    with_config(|c| c.mode)
}

/// BOX-MEMO off on this thread from now on, whatever the environment says
/// (`crate::incr`: a compile that read a destination's unset words after a
/// replay is redone from scratch without it, and the session keeps it off,
/// so that the next compile does not redo itself again; lane REVIEW).
pub fn disable() {
    with_config(|_| ());
    CONFIG.with(|c| {
        if let Some(c) = c.borrow_mut().as_mut() {
            c.mode = Mode::Off;
        }
    });
}

/// Macros BOX-MEMO records anywhere, not only in an edit's window (§6), and
/// takes from the intrinsics wherever it is on (`owns`): hyperref's
/// `\pdfstringdefPreHook` (§12.2). Its calls hit on every later page, a
/// cold pass's included, and its entries survive the restores that take
/// the intrinsics' recordings away. And pgf's `\pgf@parsefunc` (§14): a
/// shading declaration around it is refused (its `\pdfxform`), and a call
/// inside another's recording is never recorded itself, so in the window it
/// was first recorded at the second key on a frame; recorded where the
/// open's cold run first parses each function, it hits from the first.
pub const RECORD_ANYWHERE: &[&str] = &["pdfstringdefPreHook", "pgf@parsefunc"];

fn record_anywhere() -> &'static [Vec<u8>] {
    static R: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        RECORD_ANYWHERE
            .iter()
            .map(|s| s.as_bytes().to_vec())
            .collect()
    })
}

/// Whether BOX-MEMO, on and offering `name`, takes it from the intrinsics
/// (`intrinsics::config`): one of [`RECORD_ANYWHERE`]. One owner per macro
/// in a session, so that every run of the session leaves the intrinsics'
/// state alike (the convergence test compares it, §12.2).
pub fn owns(name: &[u8]) -> bool {
    RECORD_ANYWHERE.iter().any(|n| n.as_bytes() == name)
        && with_config(|c| c.mode != Mode::Off && c.names.iter().any(|x| x == name))
}

fn debug() -> bool {
    with_config(|c| c.debug)
}

/// Counts over the session, for the host's `DONE` (`stages.boxmemo`):
/// offers, hits, recordings committed, control sequences a replay entered.
pub fn counts() -> [u64; 4] {
    ST.with(|s| {
        let s = s.borrow();
        [
            s.stats.offers,
            s.stats.hits,
            s.stats.committed,
            s.stats.entered,
        ]
    })
}

/// The statistics so far.
pub fn stats() -> String {
    ST.with(|s| {
        let s = s.borrow();
        let mut st = format!("{:#?}", s.stats);
        st.push('\n');
        st
    })
}

/// With `FLASHTEX_BOXMEMO_VERIFY_FAIL`, a difference ends the process at
/// once with status 3 (a host too: the gates see it as a crash).
fn fail_now() {
    if fail_on_difference() {
        write_stats(true);
        eprintln!("boxmemo: a verification found a difference; exiting with status 3");
        std::process::exit(3);
    }
}

/// `FLASHTEX_BOXMEMO_VERIFY_FAIL` is set and a verification found a
/// difference: the run's exit status becomes 3.
pub fn fail_on_difference() -> bool {
    mode() == Mode::Verify && with_config(|c| c.verify_fail) && differences() > 0
}

/// Did any verification find a difference?
pub fn differences() -> u64 {
    ST.with(|s| s.borrow().stats.verify_differences)
}

fn write_stats(force: bool) {
    let Some(out) = with_config(|c| c.stats_out.clone()) else {
        return;
    };
    let text = ST.with(|s| {
        let mut s = s.borrow_mut();
        s.stats_dirty += 1;
        // (nor from a thread that never offered a call: the host's other
        // threads, which would write over the engine thread's counts)
        if (!force && s.stats_dirty % 32 != 0) || s.stats.offers == 0 {
            return None;
        }
        s.stats.entries = s.store.values().map(|v| v.len()).sum();
        s.stats.bytes = s.bytes + pools(|p| p.bytes());
        [
            s.stats.meanings_walked,
            s.stats.meanings_seen,
            s.stats.seen_cleared,
        ] = seen_counts();
        Some(format!("{:#?}\n", s.stats))
    });
    if let Some(t) = text {
        let _ = std::fs::write(out, t);
    }
}

/// A fresh version number, never used before in this process.
fn fresh_version() -> i32 {
    use std::sync::atomic::{AtomicI32, Ordering};
    static NEXT: AtomicI32 = AtomicI32::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The version that names format file `path` as it is now: its path and
/// signature (length, modification time, identity), interned; a fresh one
/// when there is no path or the signature is racy (it then proves nothing,
/// `StatSig::racy`).
fn format_version(path: Option<&str>) -> i32 {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static TABLE: Mutex<Option<HashMap<String, i32>>> = Mutex::new(None);
    let Some(p) = path else {
        return fresh_version();
    };
    let Some(s) = crate::system::StatSig::of(p) else {
        return fresh_version();
    };
    if s.racy {
        return fresh_version();
    }
    let key = format!("{p}\t{}\t{}\t{}", s.len, s.mtime_ns, s.ino);
    let mut t = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    *t.get_or_insert_with(HashMap::new)
        .entry(key)
        .or_insert_with(fresh_version)
}

/// The fonts' version after the change `change` (what changed, and the
/// value it got) to version `parent`: the same number for the same parent
/// and change, a fresh one otherwise. A version thus names the sequence of
/// changes since the engine's start (whose version is fresh), so two runs
/// that make the same changes -- an edit's window typed in again, which
/// loads the same font and sets its `\hyphenchar` again -- reach the same
/// version, and equal versions name equal font arrays. (A fresh number at
/// every change, as revision 1 had it, kept every call after a font load
/// in the window from ever hitting.)
fn next_version(parent: i32, change: [i32; 4], stretched: bool) -> i32 {
    use std::collections::HashMap;
    use std::sync::Mutex;
    type Versions = HashMap<(i32, [i32; 4]), i32>;
    static TABLE: Mutex<Option<Versions>> = Mutex::new(None);
    let named = |parent| {
        let mut t = TABLE.lock().unwrap_or_else(|e| e.into_inner());
        *t.get_or_insert_with(HashMap::new)
            .entry((parent, change))
            .or_insert_with(fresh_version)
    };
    let (v, main) = (named(parent), main_version(parent));
    let main = if stretched { main } else { named(main) };
    if main != v {
        MAIN_VERSION
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(v, main);
    }
    v
}

/// The main version of each version that is not its own
/// ([`main_version`]).
static MAIN_VERSION: std::sync::LazyLock<std::sync::Mutex<HashMap<i32, i32>>> =
    std::sync::LazyLock::new(Default::default);

/// What version `v` of the fonts says without the stretched fonts line
/// breaking made: two states with the same one have the same other fonts,
/// with the same parameters, codes, names and limits, at the same numbers
/// (a number that is a stretched font's in one is no other font's in the
/// other), and may differ in which stretched fonts there are.
fn main_version(v: i32) -> i32 {
    *MAIN_VERSION
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&v)
        .unwrap_or(&v)
}

/// How many words name a stretched font ([`Globals::bm_stretched_is`]).
const STRETCHED: usize = 8;

/// The number that names font key `key` (`Globals::bm_font_key`): the same
/// number for the same words and another for any other key, the keys
/// compared in full (an interned table, as `next_version`'s is; BOX-MEMO.md
/// §3: no hash stands for a key, so two fonts cannot share a number).
fn font_key_number(key: Vec<u64>) -> i32 {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static TABLE: Mutex<Option<HashMap<Box<[u64]>, i32>>> = Mutex::new(None);
    let mut t = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    let t = t.get_or_insert_with(HashMap::new);
    let n = t.len() as i32;
    *t.entry(key.into_boxed_slice()).or_insert(n)
}

thread_local! {
    /// The font first made at each font number on this thread, by its key's
    /// number (`font_key_number`; `Globals::flashtex_bm_font_new`). An entry
    /// is never replaced: a version that no font made at `f` has changed
    /// then says that `f`, if it is there, is this font.
    static FONT_FIRST: RefCell<HashMap<i32, (i32, bool)>> = RefCell::new(HashMap::new());
}

/// The number that names a font identifier's name `name`: the same number
/// for the same characters and another for any others (an interned table,
/// as `next_version`'s is: a string's number in the pool names it in one
/// timeline only, and no hash stands for a key, BOX-MEMO.md §3).
fn font_name_number(name: &[i32]) -> i32 {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static TABLE: Mutex<Option<HashMap<Box<[i32]>, i32>>> = Mutex::new(None);
    let mut t = TABLE.lock().unwrap_or_else(|e| e.into_inner());
    let t = t.get_or_insert_with(HashMap::new);
    let n = t.len() as i32;
    *t.entry(name.into()).or_insert(n)
}

/// The longest block that is recorded, in lines of its file (§24).
const MAX_BLOCK_LINES: usize = 512;

thread_local! {
    /// The name the first font made at each font number on this thread got,
    /// by its number (`font_name_number`; `Globals::flashtex_bm_font_named`).
    /// An entry is never replaced: a version in which no font made at `f`
    /// was named otherwise says that `f`, if it is there, has this name.
    ///
    /// Nor is the table cleared (`flashtex_bm_loaded` included): the
    /// versions (`next_version`'s table) and the store outlive a document,
    /// so a second document on this thread whose first font at `f` gets
    /// another name must count that as a rename, or one version would name
    /// two states. That costs such a document a miss, never a wrong replay,
    /// and the table holds at most one entry per font number (`font_max`).
    static FONT_NAMED_FIRST: RefCell<std::collections::HashMap<i32, i32>> =
        RefCell::new(std::collections::HashMap::new());
}

thread_local! {
    /// Where BOX-MEMO may record (replays are allowed everywhere): `None`
    /// (the command line) anywhere; in the host, only in an edit's window,
    /// from the engine's resumption to the edited page's shipout -- the
    /// calls the next keystroke runs again -- and for spans in the pages
    /// after it (`TAIL`); [`RECORD_ANYWHERE`]'s macros always. A cold pass
    /// records no others: few of its calls come again in it (BOX-MEMO.md
    /// §10.2), and each recording costs more than its call.
    static WINDOW: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    /// The window was closed at the edited page of the run going on: the
    /// pages after it are typeset again until the run converges, and the
    /// next keystroke's run usually typesets them again with the same
    /// state. Spans are recorded there too (BOX-MEMO.md §19.17); a cold
    /// pass, or a pass after the first, has no window and records none.
    static TAIL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The host: an edit's window opens (`true`) or closes (a run with none:
/// a cold one, a pass after the first). At a close the statistics are
/// written (`FLASHTEX_BOXMEMO_STATS`): the host does not end the process
/// where the command line writes them.
pub fn record_window(open: bool) {
    WINDOW.with(|w| w.set(Some(open)));
    TAIL.with(|t| t.set(false));
    if open {
        ST.with(|s| forgive(&mut s.borrow_mut().aborts));
    } else {
        write_stats(true);
    }
}

/// An edit begins: [`ABORTS_FORGIVEN`].
fn forgive(aborts: &mut HashMap<i32, u32>) {
    aborts.retain(|_, n| {
        *n = n.saturating_sub(ABORTS_FORGIVEN);
        *n > 0
    });
}

/// The host: the run's edited page is out. Its window closes; if it was
/// open, the pages after it are the run's tail (`TAIL`), where spans are
/// still recorded.
pub fn record_window_at_edited_page() {
    let was = WINDOW.with(|w| w.replace(Some(false)));
    // (an edited page found again in the run keeps it the tail: beamer's)
    if was == Some(true) {
        TAIL.with(|t| t.set(true));
    }
    write_stats(true);
}

/// `incr::same_state` settled a full-state comparison by the restricted
/// walk (`true`) or the full one.
pub(crate) fn note_walk(restricted: bool) {
    ST.with(|s| {
        let mut s = s.borrow_mut();
        if restricted {
            s.stats.restricted_walks += 1;
        } else {
            s.stats.full_walks += 1;
        }
    });
}

/// A full verification in progress (command line only, BOX-MEMO.md §7):
/// the checkpoint taken where the call was admitted, and the warning index
/// `macro_call` restores at its exit.
struct FullVerify {
    ck: crate::arena::CheckpointId,
    warn: i32,
}

thread_local! {
    static FULL: RefCell<Option<FullVerify>> = const { RefCell::new(None) };
}

/// The scalars a command reads only after writing them (D9's verifier's
/// `EXCLUDED_SCALARS`, which every convergence point also has equal): the
/// replay leaves them as the normal path did.
#[derive(Clone)]
struct Scratch {
    // scratch arrays, written before they are read (D9's list)
    dig: Vec<i32>,
    trick_buf: Vec<i32>,
    pstack: Vec<i32>,
    // `hpack`'s and `vpack`'s glue totals: each pack zeroes all four orders
    // before it adds to them (tex.web §650, §668) and reads them only after
    total_stretch: Vec<i32>,
    total_shrink: Vec<i32>,
    cur_cmd: i32,
    cur_chr: i32,
    cur_cs: i32,
    cur_tok: i32,
    cur_val: i32,
    cur_val_level: i32,
    radix: i32,
    cur_order: i32,
    def_ref: i32,
    long_state: i32,
    // `x_over_n`'s and `xn_over_d`'s remainder (tex.web §106, §107): read
    // only right after the call that sets it (§458, §461, §716, §717)
    remainder: i32,
    // pdfTeX's protrusion: `char_pw` sets the character it looked at
    // (`left_pw`, `right_pw`), and both are read only right after, in the
    // same line break (`total_pw` then try_break's "Calculate variations of
    // marginal kerns", post_line_break's `new_margin_kern`). fancyhdr's head
    // breaks its `\parbox`es with microtype's protrusion on (a replay of
    // `\@oddhead`, proof-practice-21242 in sweep A's verify mode)
    last_leftmost_char: i32,
    last_rightmost_char: i32,
    // pdfTeX's `divide_scaled` remainder, read only right after a call of it
    // (`adv_char_width`, `pdf_set_origin`, `pdf_set_textmatrix`,
    // `pdf_use_font`, `pdf_begin_string` after their `divide_scaled` or
    // `pdf_print_bp`); font expansion's packing sets it
    scaled_out: i32,
    // font expansion's ratio: `hpack(cal_expand_ratio)` zeroes and computes
    // it, and only the `hpack(subst_ex_font)` it then calls reads it
    font_expand_ratio: i32,
    // a paragraph's expansion limits and step: `line_break` sets all three
    // as it starts (pdftex.web "Get ready to start line breaking", when
    // `pdf_adjust_spacing > 1`), and only that line break reads them
    // (`check_expand_pars`, try_break's shortfall), under the same test
    max_stretch_ratio: i32,
    max_shrink_ratio: i32,
    cur_font_step: i32,
    // pseudo-printing scratch (D9's list)
    tally: i32,
    first_count: i32,
    trick_count: i32,
    base_ptr: i32,
    // `big_switch`'s flags, set before each `get_x_token`
    intr_at_switch: bool,
    bm_at_switch: bool,
    // `\\ignorespaces`'s look-ahead's flags (changes/boxmemo.ch, §1045):
    // the run goes on where the normal path ended, inside the look-ahead
    // or after it; the admission point C was inside it
    bm_in_ign: bool,
    bm_ign_stop: bool,
    // `mlist_penalties`: every caller of `mlist_to_hlist` (`clean_box`, its
    // own sub-list case, `after_math`'s three) sets it just before the
    // call, which reads it on entry and nowhere else (pdftex.web; found by
    // a span's full verification, BOX-MEMO.md §19)
    mlist_penalties: bool,
    // `cur_style`, `cur_size`, `cur_mu`: likewise every caller of
    // `mlist_to_hlist` sets `cur_style` before the call, which sets the
    // other two from it; only it and its helpers read them (pdftex.web,
    // `clean_box` to `make_scripts`; a span in display math, §19)
    cur_style: i32,
    cur_size: i32,
    cur_mu: i32,
    // The current list's head's `info`: `push_nest`'s `get_avail` leaves
    // what the cell held, and nothing reads it (pdftex.web reads a list's
    // head only by `link` and as `tail=head`; `\lastpenalty` & co. test it
    // with `is_char_node`). A span that began a paragraph (§19) got its
    // head from another cell than its replay.
    head_info: i32,
}

impl Scratch {
    fn take(g: &Globals) -> Scratch {
        Scratch {
            dig: (0..g.dig.len()).map(|i| g.dig[i]).collect(),
            trick_buf: (0..g.trick_buf.len()).map(|i| g.trick_buf[i]).collect(),
            pstack: (0..g.pstack.len()).map(|i| g.pstack[i]).collect(),
            total_stretch: (0..g.total_stretch.len())
                .map(|i| g.total_stretch[i])
                .collect(),
            total_shrink: (0..g.total_shrink.len())
                .map(|i| g.total_shrink[i])
                .collect(),
            cur_cmd: g.cur_cmd,
            cur_chr: g.cur_chr,
            cur_cs: g.cur_cs,
            cur_tok: g.cur_tok,
            cur_val: g.cur_val,
            cur_val_level: g.cur_val_level,
            radix: g.radix,
            cur_order: g.cur_order,
            def_ref: g.def_ref,
            long_state: g.long_state,
            remainder: g.remainder,
            last_leftmost_char: g.last_leftmost_char,
            last_rightmost_char: g.last_rightmost_char,
            scaled_out: g.scaled_out,
            font_expand_ratio: g.font_expand_ratio,
            max_stretch_ratio: g.max_stretch_ratio,
            max_shrink_ratio: g.max_shrink_ratio,
            cur_font_step: g.cur_font_step,
            tally: g.tally,
            first_count: g.first_count,
            trick_count: g.trick_count,
            base_ptr: g.base_ptr,
            intr_at_switch: g.intr_at_switch,
            bm_at_switch: g.bm_at_switch,
            bm_in_ign: g.bm_in_ign,
            bm_ign_stop: g.bm_ign_stop,
            mlist_penalties: g.mlist_penalties,
            cur_style: g.cur_style,
            cur_size: g.cur_size,
            cur_mu: g.cur_mu,
            head_info: g.mem[g.cur_list.head_field as usize].hh().lh(),
        }
    }
    fn put(self, g: &mut Globals) {
        for (i, &v) in self.dig.iter().enumerate() {
            if g.dig[i] != v {
                g.dig[i] = v;
            }
        }
        for (i, &v) in self.trick_buf.iter().enumerate() {
            if g.trick_buf[i] != v {
                g.trick_buf[i] = v;
            }
        }
        for (i, &v) in self.pstack.iter().enumerate() {
            if g.pstack[i] != v {
                g.pstack[i] = v;
            }
        }
        for (i, &v) in self.total_stretch.iter().enumerate() {
            if g.total_stretch[i] != v {
                g.total_stretch[i] = v;
            }
        }
        for (i, &v) in self.total_shrink.iter().enumerate() {
            if g.total_shrink[i] != v {
                g.total_shrink[i] = v;
            }
        }
        g.cur_cmd = self.cur_cmd;
        g.cur_chr = self.cur_chr;
        g.cur_cs = self.cur_cs;
        g.cur_tok = self.cur_tok;
        g.cur_val = self.cur_val;
        g.cur_val_level = self.cur_val_level;
        g.radix = self.radix;
        g.cur_order = self.cur_order;
        g.def_ref = self.def_ref;
        g.long_state = self.long_state;
        g.remainder = self.remainder;
        g.last_leftmost_char = self.last_leftmost_char;
        g.last_rightmost_char = self.last_rightmost_char;
        g.scaled_out = self.scaled_out;
        g.font_expand_ratio = self.font_expand_ratio;
        g.max_stretch_ratio = self.max_stretch_ratio;
        g.max_shrink_ratio = self.max_shrink_ratio;
        g.cur_font_step = self.cur_font_step;
        g.tally = self.tally;
        g.first_count = self.first_count;
        g.trick_count = self.trick_count;
        g.base_ptr = self.base_ptr;
        g.intr_at_switch = self.intr_at_switch;
        g.bm_at_switch = self.bm_at_switch;
        g.bm_in_ign = self.bm_in_ign;
        g.bm_ign_stop = self.bm_ign_stop;
        g.mlist_penalties = self.mlist_penalties;
        g.cur_style = self.cur_style;
        g.cur_size = self.cur_size;
        g.cur_mu = self.cur_mu;
        let h = g.cur_list.head_field;
        if h >= g.hi_mem_min && g.mem[h as usize].hh().lh() != self.head_info {
            g.mem[h as usize].set_hh_lh(self.head_info);
        }
    }
}

/// Whether two logged operations are the same: a box by value (§16) in
/// the bits the program reads (`boxfrag::frag_diff`), the rest exactly.
fn same_op(a: &Op, b: &Op) -> bool {
    match (a, b) {
        (
            Op::Def {
                p,
                t,
                v: Val::Box(x),
                kind,
            },
            Op::Def {
                p: q,
                t: u,
                v: Val::Box(y),
                kind: l,
            },
        ) => {
            p == q
                && t == u
                && kind == l
                && crate::boxfrag::frag_diff(&x.frag, &y.frag).is_none()
                && x.pos == y.pos
                && x.lines == y.lines
        }
        _ => a == b,
    }
}

/// [`Globals::bm_pos`] of position `v`.
fn pos_from(
    v: crate::displaylist::SidePos,
    here: crate::displaylist::SidePos,
) -> crate::displaylist::SidePos {
    use crate::displaylist::SidePos;
    match v {
        SidePos::At(..) if v == here => SidePos::Here,
        v => v,
    }
}

/// A value whose word does not depend on the state where it is made: the
/// assignment makes the same `equiv` (or word) wherever it is replayed.
/// `\let` (`LetCs`, the meaning there) and a shared glue (`GlueFrom`, the
/// specification there) take theirs from the state.
fn by_value(v: &Val) -> bool {
    !matches!(v, Val::LetCs(_) | Val::GlueFrom(..))
}

/// A span's log with its entered control sequences first, in their order
/// (§19.5), so that [`compress_groups`] can take the groups holding them by
/// their effect. `id_lookup` making a name changes the hash and the string
/// pool and nothing a later assignment or group reads: no `unsave` takes a
/// name away, no assignment reads the hash (a `\let`'s meaning is read from
/// `eqtb`, which entering a name leaves as it was, undefined), and a name is
/// assigned only after it is entered. Only the names' order among
/// themselves decides where each lands, and that is kept. A pgfplots axis
/// enters a few dozen names in the outermost group and makes some 10^5
/// assignments to a few hundred locations.
fn new_cs_first(ops: &[Op]) -> Vec<Op> {
    let mut v: Vec<Op> = ops.iter().filter(|o| enters_string(o)).cloned().collect();
    v.extend(ops.iter().filter(|o| !enters_string(o)).cloned());
    v
}

/// `o` may put a string into the pool: a new name, or a file's (whose
/// `\openin` changes nothing else a later assignment or group reads).
fn enters_string(o: &Op) -> bool {
    matches!(o, Op::NewCs { .. } | Op::OpenIn { .. })
}

/// [`new_cs_first`] in the log's own buffer, for a log that is not kept
/// (§19.18): no copy of its 10^5 operations and their token lists, and no
/// buffer larger than the log's. The names are few; the rest move down in
/// their order.
fn new_cs_first_in_place(ops: &mut Vec<Op>) {
    let names: Vec<Op> = ops.iter().filter(|o| enters_string(o)).cloned().collect();
    if names.is_empty() {
        return;
    }
    ops.retain(|o| !enters_string(o));
    // (in the room the names left)
    ops.splice(0..0, names);
}

/// The operations a replay makes: `ops` with every group (`Begin` .. its
/// `End`) whose net effect can be told from its operations alone replaced
/// by that effect (BOX-MEMO.md §11.2, §12.5).
///
/// At its `unsave` a group puts back every location it assigned locally:
/// `eq_save` kept the word the location held, `unsave` restores it and
/// `eq_destroy`s the group's value (tex.web §283; e-TeX's `restore_sa`
/// likewise), and a reassignment of the value a location already holds
/// (e-TeX's "reassigning") saves nothing and changes nothing. A location
/// the group assigned globally (`geq_define`, `geq_word_define`: level one)
/// is kept ("retaining"), with the value of the group's *last* global
/// assignment to it: a local assignment after that one saved the global
/// value, which `unsave` puts back. So the group's net effect on `eqtb`
/// and the save stack is one global assignment per location it assigned
/// globally, the last one, made where the group was; a group with none
/// leaves nothing (revision 2's elision). What it changes besides is memory
/// the program does not read back: the free lists and the usage statistics
/// (`var_used`, `dyn_used`, `max_save_stack`), which DESIGN.md §1.1 counts
/// as accounting and the convergence test treats as dead. The recording
/// refuses everything else a group could leave (an `\aftergroup` token,
/// output, tracing).
///
/// A global value from the state ([`by_value`]: a `\let`'s meaning, a
/// shared glue) is the one where the group was when nothing in the group
/// assigned what it reads before it; it is then made there, before what
/// the group assigns after it. A group is replayed as recorded (its own
/// groups replaced in turn) when such a value reads what the group
/// assigned (inside the group the state is the group's own), or a font's
/// glue or a sparse register, when it assigns a sparse register globally,
/// or when it enters a control sequence (no `unsave` takes it away); less
/// its local assignments to every location no such value in it reads,
/// which its `unsave` takes back unread.
fn compress_groups(ops: &[Op]) -> Vec<Op> {
    compress_groups_with(ops, false)
}

/// The location of sparse register (type `t`, number `n`) among
/// [`compress_groups_with`]'s, below every `eqtb` location.
fn sa_loc(t: i32, n: i32) -> i32 {
    -(t * 65536 + n) - 1
}

/// [`compress_groups`]; with `sparse`, a span's (§19.5), a group that
/// assigns e-TeX's sparse registers globally by value is taken by its
/// effect too: e-TeX's `sa_save`/`sa_restore` keep a location of level one
/// at the group's end and put back the others, as `eq_save` and `unsave`
/// do for `eqtb` (etex.ch, "retaining"/"restoring"), so a sparse register
/// is one more location, its net effect its last global assignment. (pgf's
/// counters above 255 are sparse: every picture's serial is one.)
fn compress_groups_with(ops: &[Op], sparse: bool) -> Vec<Op> {
    /// A group's `net`: its effect, or `None`.
    enum Net {
        Done(Vec<Op>),
        Failed,
    }
    /// What the walks ask of the log, by where in it (§19.22).
    struct Log<'a> {
        ops: &'a [Op],
        /// Each `Begin`'s `End` (`usize::MAX`: none).
        end: Vec<usize>,
        /// Of each location a value from the state reads: where.
        at: IntMap<At>,
        /// Whether each operation assigns one of those.
        read: Vec<bool>,
        /// Where each box register is assigned (when the log has a
        /// `BoxDim`, which changes the box a register holds then).
        boxes: IntMap<Vec<usize>>,
        sparse: bool,
    }
    /// What the locations a group assigned hold at a place in it, as values
    /// (`None`: one that is none).
    type Now = IntMap<Option<(i32, Val)>>;
    /// One location's operations, in order.
    #[derive(Default)]
    struct At {
        /// The values from the state that read it.
        reads: Vec<usize>,
        /// Its assignments.
        writes: Vec<usize>,
    }
    /// Whether one of the positions `at` is past `b` and before `e`.
    fn between(at: &[usize], b: usize, e: usize) -> bool {
        at.get(at.partition_point(|&j| j <= b))
            .is_some_and(|&j| j < e)
    }
    impl Log<'_> {
        /// Whether an operation between `b` and `i` assigns `p`, a
        /// location some value from the state reads.
        fn assigned(&self, p: i32, b: usize, i: usize) -> bool {
            self.at.get(&p).is_some_and(|a| between(&a.writes, b, i))
        }
        /// (a value from the state is the group's entry state's when nothing
        /// in the group assigned what it reads before it: it is then made
        /// where the group was, before what the group assigns after it)
        fn is_from_entry(&self, v: &Val, b: usize, i: usize) -> bool {
            match v {
                Val::LetCs(q) => !self.assigned(*q, b, i),
                Val::GlueFrom(a, _) => *a > 0 && !self.assigned(*a, b, i),
                _ => true,
            }
        }
        /// `o`, at `i` in the group ops[b] begins, by a value that is not
        /// the group's own; `None` when it has none. (With `sparse`, one
        /// from the state is then what the group's entry state gives, §31.)
        fn resolve(&self, o: &Op, b: usize, i: usize, cur: &Now) -> Option<Op> {
            let Op::Def { p, kind, v, t } = o else {
                return Some(o.clone());
            };
            if !self.sparse {
                return self.is_from_entry(v, b, i).then(|| o.clone());
            }
            let q = match v {
                Val::LetCs(q) => *q,
                Val::GlueFrom(q, _) if *q > 0 => *q,
                Val::GlueFrom(..) => return None,
                _ => return Some(o.clone()),
            };
            match cur.get(&q) {
                // (not assigned, or in groups that ended and only locally:
                // it holds what it held at the group's start)
                None => Some(o.clone()),
                Some(None) => None,
                Some(Some((t1, v1))) => Some(Op::Def {
                    p: *p,
                    t: if matches!(v, Val::LetCs(_)) { *t1 } else { *t },
                    v: v1.clone(),
                    kind: *kind,
                }),
            }
        }
        /// Whether a value from the state reads `p`.
        fn is_read(&self, p: i32) -> bool {
            self.at.get(&p).is_some_and(|a| !a.reads.is_empty())
        }
    }
    // (`walk`'s `kept` and a group's `net` ask of a location whether an
    // operation between two others reads or assigns it: by its positions,
    // not by a set made of each group's operations, which a picture's
    // nested groups cost their depth times over, §19.18. Only locations
    // that a value from the state reads are ever asked about, few of a
    // log's, §19.22)
    let n = ops.len();
    let mut log = Log {
        ops,
        end: vec![usize::MAX; n],
        at: IntMap::default(),
        read: vec![false; n],
        boxes: IntMap::default(),
        sparse,
    };
    let mut stack = vec![];
    let mut box_dims = false;
    for (i, o) in ops.iter().enumerate() {
        match o {
            Op::Begin(_) => stack.push(i),
            Op::End => {
                if let Some(b) = stack.pop() {
                    log.end[b] = i;
                }
            }
            // (a sparse register may take a skip register's glue)
            Op::Def {
                v: Val::LetCs(a) | Val::GlueFrom(a, _),
                ..
            }
            | Op::Sa {
                v: Val::LetCs(a) | Val::GlueFrom(a, _),
                ..
            } if *a > 0 => log.at.entry(*a).or_default().reads.push(i),
            Op::BoxDim { .. } => box_dims = true,
            _ => {}
        }
    }
    if !log.at.is_empty() || box_dims {
        for (i, o) in ops.iter().enumerate() {
            match o {
                Op::Def { p, .. } => {
                    if let Some(a) = log.at.get_mut(p) {
                        a.writes.push(i);
                        log.read[i] = true;
                    }
                    if box_dims && (BOX_BASE..BOX_BASE + 256).contains(p) {
                        log.boxes.entry(*p - BOX_BASE).or_default().push(i);
                    }
                }
                Op::Sa { t, n, .. } if box_dims && *t == BOX_VAL => {
                    log.boxes.entry(*n).or_default().push(i);
                }
                _ => {}
            }
        }
    }
    let log = &log;
    // The net global assignments of the group ops[b] begins, in the order
    // of their last assignment; `None` when it is replayed as recorded. Each group's is made once (§19.15):
    // `memo` keeps a group's until the group around it takes it, or, where
    // that one is replayed as recorded, until `walk` does; and every group
    // found `None`. (Made again at each level, a picture's groups inside
    // one replayed as recorded cost their depth times over.)
    fn net(log: &Log, b: usize, memo: &mut IntMap<Net>) -> bool {
        if let Some(m) = memo.get(&(b as i32)) {
            return matches!(m, Net::Done(_));
        }
        let mut inner = vec![];
        let r = net_of(log, b, memo, &mut inner);
        let done = r.is_some();
        if done {
            // (taken: `walk` never reads inside a group taken by its effect)
            for i in inner {
                memo.remove(&(i as i32));
            }
        }
        memo.insert(b as i32, r.map_or(Net::Failed, Net::Done));
        done
    }
    fn net_of(
        log: &Log,
        b: usize,
        memo: &mut IntMap<Net>,
        inner: &mut Vec<usize>,
    ) -> Option<Vec<Op>> {
        let e = log.end[b];
        if e == usize::MAX {
            return None;
        }
        // (in the order of each location's last assignment: a location's
        // earlier one is left as `None`, found by `at`; a pgfplots group
        // makes 10^5 assignments to a few thousand locations)
        let mut last: Vec<Option<Op>> = vec![];
        let mut at: IntMap<usize> = IntMap::default();
        // (what `o` reads of the entry state is still there where it is
        // made: no other one of these assigns it, or by the value it had.
        // pgf's scopes put `\pgf@strokecolor@global` back so)
        let put = |p: i32, o: Op, last: &mut Vec<Option<Op>>, at: &mut IntMap<usize>| {
            if let Op::Def {
                v: Val::LetCs(q) | Val::GlueFrom(q, _),
                ..
            } = &o
            {
                let same = |i: &usize| matches!(&last[*i], Some(Op::Def { v: Val::LetCs(r) | Val::GlueFrom(r, _), .. }) if r == q);
                if log.sparse && *q != p && !at.get(q).is_none_or(same) {
                    return None;
                }
            }
            if let Some(i) = at.insert(p, last.len()) {
                last[i] = None;
            }
            last.push(Some(o));
            Some(())
        };
        // (a span's, §19.5: `cur` holds what each control sequence the
        // group assigned holds now, as a value; a `\let` from one of them
        // takes that value, as the normal path's `\let` takes the meaning
        // it has then. Two locations that shared a token list then hold
        // equal lists: a memory difference only, DESIGN.md §1.1. pgfplots'
        // `\global\let`s of macros its group defined kept every plot's
        // outermost group whole. Only what a `\let` reads is held)
        let mut cur: Now = IntMap::default();
        // (does the group assign box register `n`? a `BoxDim` changes the
        // box it holds then)
        let assigns_box = |n: i32| log.boxes.get(&n).is_some_and(|w| between(w, b, e));
        let mut i = b + 1;
        while i < e {
            match &log.ops[i] {
                Op::Begin(_) => {
                    if !net(log, i, memo) {
                        return None;
                    }
                    inner.push(i);
                    let Some(Net::Done(v)) = memo.get(&(i as i32)) else {
                        unreachable!()
                    };
                    // (what the inner group assigns only locally holds
                    // again what it held before it)
                    for o in v {
                        let o = log.resolve(o, b, i, &cur)?;
                        let p = match &o {
                            Op::Def { p, t, v, .. } => {
                                if log.sparse && log.is_read(*p) {
                                    cur.insert(*p, Some((*t, v.clone())));
                                }
                                *p
                            }
                            Op::Sa { t, n, .. } => sa_loc(*t, *n),
                            Op::BoxDim { n, .. } => {
                                if assigns_box(*n) {
                                    return None;
                                }
                                last.push(Some(o));
                                continue;
                            }
                            _ => unreachable!(),
                        };
                        put(p, o, &mut last, &mut at)?;
                    }
                    i = log.end[i] + 1;
                    continue;
                }
                // (a local assignment to what no value from the state reads:
                // the group's end takes it back)
                Op::Def { kind, .. } if *kind <= 1 && !log.read[i] => {}
                Op::Def { p, kind, t, v } => {
                    let r = match v {
                        // (a list made here: named by where, for its sharers)
                        Val::FreshList(l) if log.sparse => Some(Op::Def {
                            p: *p,
                            t: *t,
                            v: Val::Shared(i as u32, l.clone()),
                            kind: *kind,
                        }),
                        _ => log.resolve(&log.ops[i], b, i, &cur),
                    };
                    if log.sparse && log.read[i] && log.is_read(*p) {
                        match &r {
                            Some(Op::Def { t, v, .. }) => {
                                cur.insert(*p, Some((*t, v.clone())));
                            }
                            _ => {
                                cur.insert(*p, None);
                            }
                        }
                    }
                    if *kind > 1 {
                        put(*p, r?, &mut last, &mut at)?;
                    }
                }
                Op::Sa { t, n, v, kind } if *kind > 1 => {
                    if !log.sparse || !by_value(v) {
                        return None;
                    }
                    put(sa_loc(*t, *n), log.ops[i].clone(), &mut last, &mut at)?;
                }
                Op::Sa { .. } => {}
                Op::BoxDim { n, .. } => {
                    // (no group takes it back: it stays, in its order
                    // among the others, unless the group assigns the
                    // register, whose box it changes)
                    if assigns_box(*n) {
                        return None;
                    }
                    last.push(Some(log.ops[i].clone()));
                }
                Op::NewCs { .. } | Op::OpenIn { .. } | Op::End | Op::AfterGroup(_) => {
                    return None;
                }
            }
            i += 1;
        }
        Some(last.into_iter().flatten().collect())
    }
    // `kept`: inside a group replayed as recorded, the group (its `Begin`
    // and its `End`; `None` at the call's level). There a local assignment
    // to a location no value from the state reads anywhere in the group is
    // left out: the group's `unsave` takes it back, and nothing in the
    // group reads it.
    fn walk(
        log: &Log,
        from: usize,
        to: usize,
        kept: Option<(usize, usize)>,
        out: &mut Vec<Op>,
        memo: &mut IntMap<Net>,
    ) {
        let mut i = from;
        while i < to {
            match &log.ops[i] {
                Op::Begin(_) if log.end[i] != usize::MAX => {
                    let e = log.end[i];
                    net(log, i, memo);
                    match memo.remove(&(i as i32)) {
                        Some(Net::Done(v)) => out.extend(v),
                        _ => {
                            out.push(log.ops[i].clone());
                            walk(log, i + 1, e, Some((i, e)), out, memo);
                            out.push(Op::End);
                        }
                    }
                    i = e + 1;
                    continue;
                }
                Op::Def { p, kind, .. }
                    if *kind <= 1
                        // (a `BoxDim` in the group may change this box, not
                        // the one behind it)
                        && !log.boxes.contains_key(&(*p - BOX_BASE))
                        && kept.is_some_and(|(b, e)| {
                            !log.read[i] || log.at.get(p).is_none_or(|a| !between(&a.reads, b, e))
                        }) => {}
                o => out.push(o.clone()),
            }
            i += 1;
        }
    }
    let mut out = Vec::with_capacity(n);
    let mut memo = IntMap::default();
    walk(log, 0, n, None, &mut out, &mut memo);
    if sparse {
        // (a list only one operation holds is its own)
        let mut uses: IntMap<u32> = IntMap::default();
        for o in &out {
            if let Op::Def {
                v: Val::Shared(id, _),
                ..
            } = o
            {
                *uses.entry(*id as i32).or_default() += 1;
            }
        }
        for o in &mut out {
            if let Op::Def { v, .. } = o {
                if let Val::Shared(id, l) = v {
                    if uses[&(*id as i32)] == 1 {
                        *v = Val::FreshList(l.clone());
                    }
                }
            }
        }
        // (a span's log, kept as long as its entry: without the room made
        // for every operation of the log, §19.17. A log of 10^4 to 10^5
        // operations replays a tenth of them or less; on a TikZ document
        // edited inside a picture that room was half the heap, 146 MB)
        out.shrink_to_fit();
    }
    out
}

/// A value made fresh for its assignment: a pointer no location holds yet,
/// so `eq_define` never finds it already there (e-TeX's "reassigning"
/// compares `equiv` with it), and its word does not depend on the state.
fn fresh(v: &Val) -> bool {
    matches!(
        v,
        Val::FreshList(_) | Val::FreshGlue(_) | Val::FreshShape(_)
    )
}

/// [`compress_groups`]' operations with each run of local assignments of
/// fresh values to one location at one level made as one: the first of
/// them, with the value of the last (BOX-MEMO.md §18); and each global
/// assignment that a later global assignment of the same kind to the same
/// location overwrites, nothing between them reading or assigning the
/// location or beginning or ending a group, left out (§18.7). xkeyval's
/// `\setkeys` defines its scratch macros (`\XKV@tempa`, `\XKV@resa`, the
/// key's name and family, ...) again for every key, at the level it was
/// called at: 24 k operations a key on metropolis's Blocks frame, of which
/// a few hundred values survive. LaTeX's `\reserved@a` and `\reserved@b`,
/// defined again and again inside the groups a headline keeps, were 1,700
/// of the 3,000 operations of long-deck's `\@oddhead`; pgf's protocol,
/// `\xdef`'d again for every path command, 60 of a `\pgfusepath`'s.
///
/// Local runs. The first `eq_define` of such a run decides the location's
/// save-stack entry: `eq_save` when the location was last assigned at
/// another level, else `eq_destroy` of its value (tex.web §277; a fresh
/// value is never "reassigning"). Every later one finds the location at
/// the run's level and `eq_destroy`s the run's previous value. So the run
/// leaves the save entry of its first assignment, where it was made among
/// the others, and the value of its last; the values in between are made
/// and freed again, which changes only the free lists and the usage
/// statistics, as §11.2's elision does. A run is at one depth of the
/// call's groups (the level its assignments are made at) and ends (the
/// next assignment starts another) at anything else that touches or reads
/// the location: an assignment of another kind or of a value from the
/// state, a value from the state that reads it (`\let` of it, a glue it
/// holds), an assignment of it in a group inside, a control sequence
/// entered there, and the `End` of its group (at the call's own level, of
/// the caller's group: it ends every run there).
///
/// Global ones. `geq_define` and `geq_word_define` `eq_destroy` the value
/// they find and put theirs at level one, touching no save entry (tex.web
/// §279; e-TeX's "reassigning" is the same in effect: the value already
/// there stays, with one reference fewer). So of two in a row to one
/// location the second leaves its value at level one whether the first
/// was made or not, and the first's value is made and freed again. Between
/// them nothing may read the location (the second's value is still read
/// where it is), assign it otherwise (a local assignment's save entry
/// depends on the level the first left), enter a control sequence there,
/// or begin or end a group (an `unsave` decides by the level).
fn compress_call_level(ops: Vec<Op>) -> Vec<Op> {
    fn reads(v: &Val) -> Option<i32> {
        match v {
            Val::LetCs(q) => Some(*q),
            Val::GlueFrom(a, _) if *a > 0 => Some(*a),
            _ => None,
        }
    }
    type Runs = HashMap<i32, usize, IntHash>;
    fn end_runs(open: &mut [Runs], p: i32) {
        for m in open.iter_mut() {
            m.remove(&p);
        }
    }
    let mut out: Vec<Option<Op>> = Vec::with_capacity(ops.len());
    // (each location's local run at each depth of the call's groups: the
    // index in `out` of its first assignment)
    let mut open: Vec<Runs> = vec![Runs::default()];
    // (each location's last global assignment since the last group
    // boundary, while nothing has touched the location since: its index)
    let mut globals = Runs::default();
    for o in ops {
        match &o {
            Op::Begin(_) => {
                open.push(Runs::default());
                globals.clear();
            }
            Op::End => {
                if open.len() == 1 {
                    // the caller's group ends: the call's level is another
                    open[0].clear();
                } else {
                    open.pop();
                }
                globals.clear();
            }
            Op::Def { p, v, kind, .. } => {
                if let Some(q) = reads(v) {
                    end_runs(&mut open, q);
                    globals.remove(&q);
                }
                let d = open.len() - 1;
                if *kind <= 1 && fresh(v) {
                    globals.remove(p);
                    if let Some(&j) = open[d].get(p) {
                        if matches!(&out[j], Some(Op::Def { kind: k0, .. }) if *k0 == *kind) {
                            out[j] = Some(o);
                            continue;
                        }
                    }
                    end_runs(&mut open[..d], *p);
                    open[d].insert(*p, out.len());
                } else if *kind >= 2 {
                    end_runs(&mut open, *p);
                    if let Some(j) = globals.remove(p) {
                        if matches!(&out[j], Some(Op::Def { kind: k0, .. }) if *k0 == *kind) {
                            out[j] = None;
                        }
                    }
                    globals.insert(*p, out.len());
                } else {
                    end_runs(&mut open, *p);
                    globals.remove(p);
                }
            }
            Op::Sa { v, .. } => {
                if let Some(q) = reads(v) {
                    end_runs(&mut open, q);
                    globals.remove(&q);
                }
            }
            Op::NewCs { p, .. } => {
                end_runs(&mut open, *p);
                globals.remove(p);
            }
            // (no `eqtb` location; the last two are a span's, and
            // `compress_call_level` runs on macro calls only)
            Op::AfterGroup(_) | Op::BoxDim { .. } | Op::OpenIn { .. } => {}
        }
        out.push(Some(o));
    }
    out.into_iter().flatten().collect()
}

/// Leave the used-up token lists at the top of the input stack, as the
/// next `get_next` would.
fn pop_used_up(g: &mut Globals) {
    while g.cur_input.state_field == TOKEN_LIST
        && g.cur_input.loc_field == 0
        && g.cur_input.index_field != V_TEMPLATE
        && g.input_ptr > 0
    {
        g.end_token_list();
    }
}

/// Whether a span is being recorded (§19.4). The host holds a timed
/// checkpoint back until it ends: a checkpoint's record takes the
/// line-shift journal's entries, after which the span cannot tell its own
/// (`journal_since`) and is abandoned (`LineShift`), and, verified, its
/// normal path then disagrees with the guard that let a replay through.
///
/// A replay's fast-forward over the span's lines counts them as the normal
/// path's reads did, with the checkpoint held back as there
/// (`SPAN_FORWARD`): else the replay alone asks for one, a difference of
/// the whole-state verifier's (`ckpt_request`, §19.12).
pub fn span_recording(g: &Globals) -> bool {
    (g.bm_rec_on && g.host.bm.span_f >= 0) || SPAN_FORWARD.with(|c| c.get())
}

thread_local! {
    /// A span's replay is moving the file past its lines (`bm_span_forward`).
    static SPAN_FORWARD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A stored image was put into `g`: the host's S₀ or S₁, read from a file
/// that any process may have written (`host::read_s0`,
/// `host::s1::File::load_into`). The image holds its writer's version
/// words, and a version is a number of the process that took it
/// (`fresh_version` counts from 1 in each): here it would be equal to a
/// version this process gives another state, the first font change after
/// an open at the latest (it gave `next_version` its first number, which
/// was the stored one's), and a call recorded before the change replayed
/// after it. So the state just read is named afresh, before its checkpoint
/// is taken: nothing this process recorded describes it (lane F-FONTKEY).
pub fn opened(g: &mut Globals) {
    g.bm_font_version = fresh_version();
    g.bm_hyph_version = fresh_version();
}

/// What the word space holds after its scalars were read back.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Now {
    /// This checkpoint's state.
    At(crate::arena::CheckpointId),
    /// The old run's later state, reached by a jump.
    OldRun,
    /// Any other state (an image read in).
    Other,
}

/// The engine restored a checkpoint (`Globals::fill_scalars`): a recording
/// in progress, in this timeline or in the one left, cannot continue.
pub fn after_restore(g: &mut Globals, now: Now) {
    // (the word space is another state: §12.4's entries say nothing of it
    // but what a checkpoint restored again keeps)
    seen_restored(g, now);
    if g.bm_rec_on {
        g.bm_rec_on = false;
    }
    ST.with(|s| {
        let mut s = s.borrow_mut();
        if s.rec.take().is_some() {
            *s.stats.abandoned.entry("Restore".into()).or_default() += 1;
        }
    });
}

// ---------------------------------------------------------------------------
// Meanings found equal (§12.4)
// ---------------------------------------------------------------------------

type IntHash = std::hash::BuildHasherDefault<crate::iso::FastHasher>;
/// Sets and maps of locations (`compress_groups_with`, `Fast::pre`): a
/// lookup only, never iterated where the order matters.
type IntSet = HashSet<i32, IntHash>;
type IntMap<V> = HashMap<i32, V, IntHash>;

/// One location's entry in [`Seen`]: its type, its list, the kept body.
#[derive(Default, Clone)]
struct Slot {
    t: i32,
    e: i32,
    body: Option<std::rc::Rc<[i32]>>,
    /// (in `Seen::used`)
    listed: bool,
    /// The list was not freed between the restore to `Seen::base` and this
    /// entry.
    since: bool,
}

/// The words of `Seen::made`, a power of two. A page of plots enters some
/// thousand names (pgfplots makes them for each axis): most of 1,024 bits
/// were then set, and every name an entry holds was looked up at every
/// offer.
const MADE_WORDS: usize = 1024;

/// A name a call looked up and did not find.
#[derive(Clone, Debug)]
struct Absent {
    name: Vec<i32>,
    /// The `Seen::epoch` in which it was found absent (0: none).
    known: std::cell::Cell<u64>,
}

impl Absent {
    fn new(name: Vec<i32>) -> Self {
        Absent {
            name,
            known: std::cell::Cell::new(0),
        }
    }

    /// The bit that stands for a name in `Seen::made`.
    fn bit(name: &[i32]) -> (usize, u64) {
        let h = name.iter().fold(0u32, |h, &c| {
            (h ^ c as u32).wrapping_mul(0x9e37_79b1).rotate_left(5)
        });
        (h as usize >> 6 & (MADE_WORDS - 1), 1 << (h & 63))
    }
}

/// The macro bodies K3 found equal (BOX-MEMO.md §12.4): location `p` held
/// type `t` and the list at reference count `e`, whose tokens were the kept
/// body. A macro's list does not change while it is referenced (TeX makes a
/// new one for every definition), and a list freed (`delete_token_ref`
/// reaching zero, `flashtex_bm_freed`) takes the entries naming it with it,
/// so while `eqtb[p]` still holds `t` and `e` its tokens are still that body
/// and the walk is not made again. A restore to the checkpoint the entries
/// were made from keeps those that hold there (`keep_for_base`); after any
/// other they wait, unused, for the next restore to it. An image read in, a
/// format load, another engine on this thread (`owner`) and [`WAIT_MAX`]
/// comparisons made meanwhile empty them.
#[derive(Default)]
struct Seen {
    owner: usize,
    /// The entries, by location (`eqtb` and the hash's extra locations: a
    /// look-up is an index, not a hash; BOX-MEMO.md §18.4).
    at: Vec<Slot>,
    /// The locations that have an entry (what `clear` empties).
    used: Vec<i32>,
    /// The locations whose entry names list `e`.
    by_list: HashMap<i32, Vec<i32>, IntHash>,
    /// The lists some entry names, a bit each by `mem` index: the free
    /// hook's test.
    bits: Vec<u64>,
    /// The checkpoint restored last, if the entries are of the run from it.
    base: Option<crate::arena::CheckpointId>,
    /// The word space is another state: the entries wait for the next
    /// restore to `base`, and the comparisons made meanwhile (their number)
    /// neither use nor make any.
    waiting: Option<u32>,
    /// `Arena::macros_rewritten` when `base` was restored last.
    rewritten: u64,
    /// A number for `base`'s runs together (`Absent::known`).
    epoch: u64,
    /// The names entered since the restore, a bit each (`Absent::bit`).
    made: Vec<u64>,
    /// The lists freed since the restore, a bit each, and their numbers.
    freed: Vec<u64>,
    freed_lists: Vec<i32>,
    hits: u64,
    walks: u64,
    clears: u64,
}

impl Seen {
    fn clear(&mut self) {
        self.clears += 1;
        for &e in self.by_list.keys() {
            if let Some(w) = self.bits.get_mut(e as usize / 64) {
                *w = 0;
            }
        }
        for &p in &self.used {
            self.at[p as usize] = Slot::default();
        }
        self.used.clear();
        self.by_list.clear();
        self.base = None;
        self.waiting = None;
        self.epoch = 0;
        self.fresh_run();
    }

    /// Nothing is freed or entered yet.
    fn fresh_run(&mut self) {
        self.made.clear();
        self.made.resize(MADE_WORDS, 0);
        for e in self.freed_lists.drain(..) {
            self.freed[e as usize / 64] = 0;
        }
    }

    fn note_freed(&mut self, e: i32) {
        let w = e as usize / 64;
        if self.freed.len() <= w {
            self.freed.resize(w + 1, 0);
        }
        // (once each: a long run frees the same words tens of millions of
        // times)
        let bit = 1u64 << (e as usize % 64);
        if self.freed[w] & bit == 0 {
            self.freed[w] |= bit;
            self.freed_lists.push(e);
        }
    }

    fn was_freed(&self, e: i32) -> bool {
        self.freed
            .get(e as usize / 64)
            .is_some_and(|w| w & (1u64 << (e as usize % 64)) != 0)
    }

    /// The word space is `base` again (BOX-MEMO.md §12.4): of the entries
    /// made in the runs from it, those stay whose location holds that list
    /// in `base` too, if the list was not freed before the entry was made.
    /// The list was then alive at `base` and until the entry, so its tokens
    /// are the same.
    fn keep_for_base(&mut self, g: &Globals) {
        let mut used = std::mem::take(&mut self.used);
        used.retain(|&p| {
            let s = &self.at[p as usize];
            let (e, some) = (s.e, s.body.is_some());
            let w = g.bm_eq(p).hh();
            if some && s.since && (w.b0(), w.rh()) == (s.t, e) {
                return true;
            }
            if some {
                self.forget_at(p, e);
            }
            self.at[p as usize].listed = false;
            false
        });
        self.used = used;
        self.waiting = None;
        self.fresh_run();
    }

    /// Whether no name `n` leads anywhere, as found before in a run from
    /// `base` (names are only entered, so it is absent at `base` too, and
    /// here if none like it was entered since).
    fn is_absent(&self, n: &Absent) -> bool {
        self.epoch != 0
            && self.waiting.is_none()
            && n.known.get() == self.epoch
            && !self.was_made(&n.name)
    }

    fn was_made(&self, name: &[i32]) -> bool {
        let (w, b) = Absent::bit(name);
        self.made.get(w).is_none_or(|m| m & b != 0)
    }

    fn has_bit(&self, e: i32) -> bool {
        self.bits
            .get(e as usize / 64)
            .is_some_and(|w| w & (1u64 << (e as usize % 64)) != 0)
    }

    /// `p`'s entry, which names list `e`, goes.
    fn forget_at(&mut self, p: i32, e: i32) {
        if let Some(slot) = self.at.get_mut(p as usize) {
            slot.body = None;
        }
        if let Some(l) = self.by_list.get_mut(&e) {
            l.retain(|&q| q != p);
            if l.is_empty() {
                self.by_list.remove(&e);
                if let Some(w) = self.bits.get_mut(e as usize / 64) {
                    *w &= !(1u64 << (e as usize % 64));
                }
            }
        }
    }

    /// Whether `p` holding `t` and `e` was found equal to `toks` since.
    #[inline]
    fn is(&mut self, p: i32, t: i32, e: i32, toks: &std::rc::Rc<[i32]>) -> bool {
        if self.waiting.is_some() {
            return false;
        }
        let ok = self.at.get(p as usize).is_some_and(|s| {
            s.e == e
                && s.t == t
                && s.body
                    .as_ref()
                    .is_some_and(|b| std::rc::Rc::ptr_eq(b, toks))
        });
        if ok {
            self.hits += 1;
        }
        ok
    }

    /// What `p` holding `t` and `e` was found equal to since.
    fn body(&self, p: i32, t: i32, e: i32) -> Option<std::rc::Rc<[i32]>> {
        if self.waiting.is_some() {
            return None;
        }
        let s = self.at.get(p as usize)?;
        if s.e == e && s.t == t {
            s.body.clone()
        } else {
            None
        }
    }

    /// `p` holding `t` and `e` was just found equal to `toks` (`mem_len`:
    /// the size of `mem`, for the bits).
    fn note(&mut self, p: i32, t: i32, e: i32, toks: &std::rc::Rc<[i32]>, mem_len: usize) {
        if self.waiting.is_some() {
            return;
        }
        let i = p as usize;
        if self.at.len() <= i {
            self.at.resize(i + 1, Slot::default());
        }
        if self.at[i].body.is_some() {
            let e0 = self.at[i].e;
            self.forget_at(p, e0);
        }
        if !self.at[i].listed {
            self.used.push(p);
        }
        let w = e as usize / 64;
        if self.bits.len() <= w {
            let n = (w + 1).max(mem_len / 64 + 1);
            self.bits.resize(n, 0);
        }
        self.bits[w] |= 1u64 << (e as usize % 64);
        self.by_list.entry(e).or_default().push(p);
        self.at[i] = Slot {
            t,
            e,
            body: Some(toks.clone()),
            listed: true,
            since: self.base.is_some() && !self.was_freed(e),
        };
    }
}

thread_local! {
    static SEEN: RefCell<Seen> = RefCell::new(Seen::default());
    /// Some entry is kept, or the lists freed are noted (the free hook's
    /// first test).
    static SEEN_ANY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The last `Seen::epoch` given.
    static EPOCHS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn owner_of(g: &Globals) -> usize {
    g as *const Globals as usize
}

/// `f` with the entries, emptied first when another engine noted them.
fn with_seen<R>(g: &Globals, f: impl FnOnce(&mut Seen) -> R) -> R {
    SEEN.with(|s| {
        let mut s = s.borrow_mut();
        if s.owner != owner_of(g) {
            s.clear();
            s.owner = owner_of(g);
        }
        // (a long run from elsewhere makes its own entries)
        if s.waiting.is_some_and(|n| n > WAIT_MAX) {
            s.clear();
        }
        f(&mut s)
    })
}

/// The comparisons made elsewhere before the entries kept for a checkpoint
/// give way (typing goes on at another place).
const WAIT_MAX: u32 = 4096;

/// Every entry goes (a format load).
fn seen_clear() {
    SEEN_ANY.with(|a| a.set(false));
    SEEN.with(|s| s.borrow_mut().clear());
}

/// The word space changed to another state.
fn seen_restored(g: &Globals, now: Now) {
    SEEN.with(|s| {
        let mut s = s.borrow_mut();
        let gen = g.arena.macros_rewritten;
        let mine = s.owner == owner_of(g) && s.base.is_some() && s.rewritten == gen;
        match now {
            Now::At(id) if mine && s.base == Some(id) => s.keep_for_base(g),
            // (the settled key's other stops: the passes over the pages a
            // moved label is on, and the last page's)
            Now::At(_) | Now::OldRun if mine && !s.used.is_empty() => {
                s.waiting.get_or_insert(0);
            }
            Now::At(id) => {
                s.clear();
                s.owner = owner_of(g);
                s.base = Some(id);
                s.rewritten = gen;
                EPOCHS.with(|e| e.set(e.get() + 1));
                s.epoch = EPOCHS.with(|e| e.get());
            }
            Now::OldRun | Now::Other => s.clear(),
        }
        SEEN_ANY.with(|a| a.set(s.base.is_some() && s.waiting.is_none()));
    });
}

/// K3's walks, the comparisons the entries answered, and the times they
/// were emptied (`Stats`).
fn seen_counts() -> [u64; 3] {
    SEEN.with(|s| {
        let s = s.borrow();
        [s.walks, s.hits, s.clears]
    })
}

// ---------------------------------------------------------------------------
// Reading the state
// ---------------------------------------------------------------------------

impl Globals {
    #[inline]
    fn bm_eq(&self, p: i32) -> crate::generated::types::memory_word {
        self.eqtb[(p - 1) as usize]
    }
    #[inline]
    fn bm_link(&self, p: i32) -> i32 {
        self.mem[p as usize].hh().rh()
    }
    #[inline]
    fn bm_info(&self, p: i32) -> i32 {
        self.mem[p as usize].hh().lh()
    }

    /// The tokens of the list after `p` (a reference count or a body).
    fn bm_tokens(&self, mut p: i32, out: &mut Vec<i32>) -> bool {
        let start = out.len();
        while p != 0 {
            if out.len() - start > MAX_LIST {
                return false;
            }
            out.push(self.bm_info(p));
            p = self.bm_link(p);
        }
        true
    }

    /// [`Self::bm_tokens`] of `p` as a [`List`], made at its size (counted
    /// first, then filled in one allocation; a vector grown token by token
    /// and then copied was 6 % of a first key's cost at a pgfplots axis,
    /// BOX-MEMO.md §19.21); `None` where `bm_tokens` gives `false`.
    fn bm_list(&self, p: i32) -> Option<List> {
        let (mut n, mut q) = (0, p);
        while q != 0 {
            if n > MAX_LIST {
                return None;
            }
            n += 1;
            q = self.bm_link(q);
        }
        let mut q = p;
        Some(
            (0..n)
                .map(|_| {
                    let t = self.bm_info(q);
                    q = self.bm_link(q);
                    t
                })
                .collect(),
        )
    }

    /// A token list value (its reference count node `e`), by its tokens.
    fn bm_push_list(&self, e: i32, out: &mut Vec<i32>) {
        if e == 0 {
            out.push(-1);
            return;
        }
        let at = out.len();
        out.push(0);
        if !self.bm_tokens(self.bm_link(e), out) {
            out.truncate(at);
            out.push(-2);
            return;
        }
        out[at] = (out.len() - at - 1) as i32;
    }

    fn bm_glue_fields(&self, e: i32) -> [i32; 5] {
        [
            self.mem[(e + 1) as usize].int(),
            self.mem[(e + 2) as usize].int(),
            self.mem[(e + 3) as usize].int(),
            self.mem[e as usize].hh().b0(),
            self.mem[e as usize].hh().b1(),
        ]
    }

    fn bm_shape_words(&self, e: i32) -> Option<Vec<i32>> {
        if e == 0 {
            return Some(vec![]);
        }
        let n = self.bm_info(e);
        if n < 0 || (2 * n + 1) as usize > MAX_LIST {
            return None;
        }
        // info(p) = n, then the indentations and lengths (`sc`)
        Some(
            std::iter::once(n)
                .chain((1..=2 * n).map(|i| self.mem[(e + i) as usize].int()))
                .collect(),
        )
    }

    /// Is a shape in K2 (`\\parshape`, e-TeX's penalty arrays) longer than
    /// `MAX_LIST` (`-2` in K2, #2194)?
    fn bm_long_shape(&self) -> bool {
        std::iter::once(PAR_SHAPE_LOC)
            .chain(ETEX_PEN_BASE..ETEX_PENS)
            .any(|p| {
                // (`bm_shape_words`'s test, without the copy)
                let e = self.bm_eq(p).hh().rh();
                e != 0 && {
                    let n = self.bm_info(e);
                    n < 0 || (2 * n + 1) as usize > MAX_LIST
                }
            })
    }

    /// K2: every `eqtb` entry from `glue_base` to `eqtb_size` but the
    /// registers (boxes: §3; the others are KR), pointers by what they
    /// point to.
    fn bm_k2(&self) -> Vec<i32> {
        let mut v = Vec::with_capacity(8192);
        self.bm_k2_each(|x| {
            v.push(x);
            true
        });
        v
    }

    /// Whether K2 now is `want`, compared as it is made (no copy of the
    /// state is built), stopping at the first difference.
    fn bm_k2_is(&self, want: &[i32]) -> bool {
        // (`bm_k2_each`'s walk, a run of fixed-width values compared as one
        // slice)
        let mut at = 0usize;
        let mut take = |n: usize| -> Option<&[i32]> {
            let s = want.get(at..at + n)?;
            at += n;
            Some(s)
        };
        for &(a, b, kind) in k2_plan() {
            let words = &self.eqtb[(a - 1) as usize..(b - 1) as usize];
            match kind {
                // (`rh` and `int` are both a word's low half)
                K2Kind::Equiv | K2Kind::Int => match take(words.len()) {
                    Some(w) if low_halves_eq(words, w) => {}
                    _ => return false,
                },
                K2Kind::Glue => {
                    for x in words {
                        let e = x.hh().rh();
                        let ok = if e <= LO_MEM_STAT_MAX {
                            take(2) == Some(&[-1, e][..])
                        } else {
                            take(5) == Some(&self.bm_glue_fields(e)[..])
                        };
                        if !ok {
                            return false;
                        }
                    }
                }
                K2Kind::Shape => {
                    for x in words {
                        let ok = match self.bm_shape_words(x.hh().rh()) {
                            Some(v) => {
                                take(1) == Some(&[v.len() as i32][..])
                                    && take(v.len()) == Some(&v[..])
                            }
                            // a shape longer than `MAX_LIST` is `-2` in a
                            // kept K2, which every other such shape would
                            // match: it never matches (#2194)
                            None => false,
                        };
                        if !ok {
                            return false;
                        }
                    }
                }
                K2Kind::List => {
                    for x in words {
                        let e = x.hh().rh();
                        if e == 0 {
                            if take(1) != Some(&[-1][..]) {
                                return false;
                            }
                            continue;
                        }
                        let mut q = self.bm_link(e);
                        while q != 0 {
                            if take(1) != Some(&[self.bm_info(q)][..]) {
                                return false;
                            }
                            q = self.bm_link(q);
                        }
                        if take(1) != Some(&[-3][..]) {
                            return false;
                        }
                    }
                }
            }
        }
        at == want.len()
    }

    /// K2's values in order, each handed to `f` until it returns false;
    /// false then. A token list is its tokens and the end marker -3 (a
    /// token is never negative), the null list -1; a glue specification
    /// -1 and the pointer when it is static, else its five fields. The
    /// locations are walked by runs of one kind ([`k2_plan`]).
    fn bm_k2_each(&self, mut f: impl FnMut(i32) -> bool) -> bool {
        for &(a, b, kind) in k2_plan() {
            let words = &self.eqtb[(a - 1) as usize..(b - 1) as usize];
            match kind {
                K2Kind::Glue => {
                    for w in words {
                        let e = w.hh().rh();
                        if e <= LO_MEM_STAT_MAX {
                            if !(f(-1) && f(e)) {
                                return false;
                            }
                        } else if !self.bm_glue_fields(e).into_iter().all(&mut f) {
                            return false;
                        }
                    }
                }
                K2Kind::Shape => {
                    for w in words {
                        let ok = match self.bm_shape_words(w.hh().rh()) {
                            Some(v) => f(v.len() as i32) && v.into_iter().all(&mut f),
                            None => f(-2),
                        };
                        if !ok {
                            return false;
                        }
                    }
                }
                K2Kind::List => {
                    for w in words {
                        let e = w.hh().rh();
                        if e == 0 {
                            if !f(-1) {
                                return false;
                            }
                            continue;
                        }
                        let mut q = self.bm_link(e);
                        while q != 0 {
                            if !f(self.bm_info(q)) {
                                return false;
                            }
                            q = self.bm_link(q);
                        }
                        if !f(-3) {
                            return false;
                        }
                    }
                }
                K2Kind::Equiv => {
                    for w in words {
                        if !f(w.hh().rh()) {
                            return false;
                        }
                    }
                }
                K2Kind::Int => {
                    for w in words {
                        if !f(w.int()) {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    /// The kind of K2 value at `eqtb` location `p`, `None` for a location
    /// K2 leaves out (the box registers, and the registers KR keys
    /// precisely, BOX-MEMO.md §10.1).
    fn bm_k2_kind(p: i32) -> Option<K2Kind> {
        if (BOX_BASE..BOX_BASE + 256).contains(&p) || Self::bm_is_register(p) {
            None
        } else if p < LOCAL_BASE {
            Some(K2Kind::Glue)
        } else if p == PAR_SHAPE_LOC || (ETEX_PEN_BASE..ETEX_PENS).contains(&p) {
            Some(K2Kind::Shape)
        } else if (OUTPUT_ROUTINE_LOC..TOKS_BASE + 256).contains(&p) {
            Some(K2Kind::List)
        } else if p < INT_BASE {
            Some(K2Kind::Equiv)
        } else {
            Some(K2Kind::Int)
        }
    }

    /// Debugging misses: K2 and the registers by location (`eqtb` location,
    /// or `-(type*65536+number)` for a sparse register), each value as the
    /// key keeps it.
    fn bm_key_by_loc(&self) -> Vec<(i32, Vec<i32>)> {
        let mut out = vec![];
        for p in GLUE_BASE..=EQTB_SIZE {
            if (BOX_BASE..BOX_BASE + 256).contains(&p) {
                continue;
            }
            let w = self.bm_eq(p);
            let mut v = vec![];
            if p < LOCAL_BASE {
                let e = w.hh().rh();
                if e <= LO_MEM_STAT_MAX {
                    v.push(e);
                } else {
                    v.extend_from_slice(&self.bm_glue_fields(e));
                }
            } else if (OUTPUT_ROUTINE_LOC..TOKS_BASE + 256).contains(&p) {
                self.bm_push_list(w.hh().rh(), &mut v);
            } else if p < INT_BASE {
                v.push(w.hh().rh());
            } else {
                v.push(w.int());
            }
            out.push((p, v));
        }
        for t in [INT_VAL, DIMEN_VAL, GLUE_VAL, MU_VAL, TOK_VAL] {
            let mut items: Vec<(i32, i32)> = vec![];
            self.bm_sa_walk(t, &mut |n, e| items.push((n, e)));
            for (n, e) in items {
                let v = match t {
                    INT_VAL | DIMEN_VAL => vec![self.mem[(e + 2) as usize].int()],
                    GLUE_VAL | MU_VAL => {
                        let q = self.bm_link(e + 1);
                        if q <= LO_MEM_STAT_MAX {
                            vec![q]
                        } else {
                            self.bm_glue_fields(q).to_vec()
                        }
                    }
                    _ => {
                        let mut v = vec![];
                        self.bm_push_list(self.bm_link(e + 1), &mut v);
                        v
                    }
                };
                out.push((-(t * 65536 + n), v));
            }
        }
        out
    }

    fn bm_loc_name(&self, p: i32) -> String {
        if p < 0 {
            let (t, n) = ((-p) / 65536, (-p) % 65536);
            let kind = ["count", "dimen", "skip", "muskip", "box", "toks"][t as usize];
            return format!("\\{kind}{n}");
        }
        let regs = [
            (k::count_base, "count"),
            (k::scaled_base, "dimen"),
            (k::skip_base, "skip"),
            (k::mu_skip_base, "muskip"),
            (TOKS_BASE, "toks"),
        ];
        for (b, n) in regs {
            if (b..b + 256).contains(&p) {
                return format!("\\{n}{}", p - b);
            }
        }
        format!("eqtb[{p}]")
    }

    /// The sparse array elements of type `t`, in order: (number, element).
    pub(crate) fn bm_sa_walk(&self, t: i32, f: &mut dyn FnMut(i32, i32)) {
        let root = self.sa_root[t as usize];
        if root == 0 {
            return;
        }
        let get = |q: i32, i: i32| -> i32 {
            let w = self.mem[(q + i / 2 + 1) as usize].hh();
            if i % 2 == 1 {
                w.rh()
            } else {
                w.lh()
            }
        };
        for d1 in 0..16 {
            let q1 = get(root, d1);
            if q1 == 0 {
                continue;
            }
            for d2 in 0..16 {
                let q2 = get(q1, d2);
                if q2 == 0 {
                    continue;
                }
                for d3 in 0..16 {
                    let q3 = get(q2, d3);
                    if q3 == 0 {
                        continue;
                    }
                    for d4 in 0..16 {
                        let e = get(q3, d4);
                        if e != 0 {
                            f(((d1 * 16 + d2) * 16 + d3) * 16 + d4, e);
                        }
                    }
                }
            }
        }
    }

    /// Is `eqtb` location `p` a register (`\count`, `\dimen`, `\skip`,
    /// `\muskip`, `\toks` 0-255)? Registers are read only explicitly,
    /// never by a primitive behind the scenes, so the key holds those the
    /// recording read (KR) rather than all of them.
    #[inline]
    fn bm_is_register(p: i32) -> bool {
        (k::count_base..k::count_base + 256).contains(&p)
            || (k::scaled_base..k::scaled_base + 256).contains(&p)
            || (k::skip_base..k::skip_base + 256).contains(&p)
            || (k::mu_skip_base..k::mu_skip_base + 256).contains(&p)
            || (TOKS_BASE..TOKS_BASE + 256).contains(&p)
    }

    /// A register's value as KR keeps it.
    fn bm_reg_value(&self, r: RegId) -> Vec<i32> {
        let mut v = vec![];
        match r {
            RegId::Eqtb(p) => {
                let w = self.bm_eq(p);
                if (k::skip_base..k::mu_skip_base + 256).contains(&p) {
                    let e = w.hh().rh();
                    if e <= LO_MEM_STAT_MAX {
                        v.push(-1);
                        v.push(e);
                    } else {
                        v.extend_from_slice(&self.bm_glue_fields(e));
                    }
                } else if (TOKS_BASE..TOKS_BASE + 256).contains(&p) {
                    self.bm_push_list(w.hh().rh(), &mut v);
                } else {
                    v.push(w.int());
                }
            }
            RegId::Sa(t, n) => {
                let e = self.bm_sa_find(t, n);
                match t {
                    INT_VAL | DIMEN_VAL => v.push(if e == 0 {
                        0
                    } else {
                        self.mem[(e + 2) as usize].int()
                    }),
                    GLUE_VAL | MU_VAL => {
                        let q = if e == 0 {
                            k::zero_glue
                        } else {
                            self.bm_link(e + 1)
                        };
                        if q <= LO_MEM_STAT_MAX {
                            v.push(-1);
                            v.push(q);
                        } else {
                            v.extend_from_slice(&self.bm_glue_fields(q));
                        }
                    }
                    _ => self.bm_push_list(if e == 0 { 0 } else { self.bm_link(e + 1) }, &mut v),
                }
            }
        }
        v
    }

    /// Whether [`bm_push_list`](Self::bm_push_list) of `e` would make
    /// `want`, compared in place (an offer's KR check makes nothing).
    fn bm_list_is(&self, e: i32, want: &[i32]) -> bool {
        if e == 0 {
            return want == [-1];
        }
        let mut p = self.bm_link(e);
        match want.split_first() {
            // (more than `bm_tokens` keeps)
            Some((&-2, [])) => {
                let mut n = 0usize;
                while p != 0 {
                    n += 1;
                    if n > MAX_LIST + 1 {
                        return true;
                    }
                    p = self.bm_link(p);
                }
                false
            }
            Some((&n, toks)) if n >= 0 && toks.len() == n as usize => {
                for &x in toks {
                    if p == 0 || self.bm_info(p) != x {
                        return false;
                    }
                    p = self.bm_link(p);
                }
                p == 0
            }
            _ => false,
        }
    }

    /// Whether `glue` (a specification) is kept as `want`: `[-1, e]` for a
    /// static one, else its fields (as [`bm_reg_value`](Self::bm_reg_value)).
    fn bm_glue_is(&self, q: i32, want: &[i32]) -> bool {
        if q <= LO_MEM_STAT_MAX {
            want == [-1, q]
        } else {
            want == self.bm_glue_fields(q)
        }
    }

    /// `bm_reg_value(r) == want`, without making the value.
    fn bm_reg_is(&self, r: RegId, want: &[i32]) -> bool {
        match r {
            RegId::Eqtb(p) => {
                let w = self.bm_eq(p);
                if (k::skip_base..k::mu_skip_base + 256).contains(&p) {
                    self.bm_glue_is(w.hh().rh(), want)
                } else if (TOKS_BASE..TOKS_BASE + 256).contains(&p) {
                    self.bm_list_is(w.hh().rh(), want)
                } else {
                    want == [w.int()]
                }
            }
            RegId::Sa(t, n) => {
                let e = self.bm_sa_find(t, n);
                match t {
                    INT_VAL | DIMEN_VAL => {
                        want == [if e == 0 {
                            0
                        } else {
                            self.mem[(e + 2) as usize].int()
                        }]
                    }
                    GLUE_VAL | MU_VAL => self.bm_glue_is(
                        if e == 0 {
                            k::zero_glue
                        } else {
                            self.bm_link(e + 1)
                        },
                        want,
                    ),
                    _ => self.bm_list_is(if e == 0 { 0 } else { self.bm_link(e + 1) }, want),
                }
            }
        }
    }

    /// The sparse array element of type `t` and number `n`, or 0, found as
    /// `find_sa_element(t,n,false)` finds it, without changing anything.
    fn bm_sa_find(&self, t: i32, n: i32) -> i32 {
        let get = |q: i32, i: i32| -> i32 {
            let w = self.mem[(q + i / 2 + 1) as usize].hh();
            if i % 2 == 1 {
                w.rh()
            } else {
                w.lh()
            }
        };
        let mut q = self.sa_root[t as usize];
        for i in [n / 4096, (n / 256) % 16, (n / 16) % 16, n % 16] {
            if q == 0 {
                return 0;
            }
            q = get(q, i);
        }
        q
    }

    /// The recording read register `r`. One it assigned globally before
    /// holds the call's own value: not an input. One a group of it assigned
    /// first holds that too, unless it is what it held at the call
    /// (`Rec::reg_pre`), which an `\endgroup` may have brought back.
    fn bm_note_reg(&mut self, r: RegId) {
        let known = ST.with(|s| {
            let s = s.borrow();
            s.rec.as_ref().is_none_or(|rec| {
                rec.gwritten.contains(&r.key())
                    || rec.kr_ids.contains(&r.key())
                    || (rec.reg_pre.get(&r.key())).is_some_and(|v| !self.bm_reg_is(r, v))
            })
        });
        if known {
            return;
        }
        let v = self.bm_reg_value(r);
        // a token list longer than `MAX_LIST` is `-2`, which every other
        // such list would match: never part of a key (#2194)
        let toks = match r {
            RegId::Eqtb(p) => (TOKS_BASE..TOKS_BASE + 256).contains(&p),
            RegId::Sa(t, _) => t == TOK_VAL,
        };
        if toks && v == [-2] {
            return self.bm_abort("Long");
        }
        self.bm_with_rec(|rec| {
            rec.kr_ids.insert(r.key());
            rec.kr.push((r, v));
        });
    }

    /// The recording assigns register `r` in a group of its own, before the
    /// change: if nothing read it yet, what it holds is not an input
    /// (`bm_note_cs_write`, for control sequences).
    fn bm_note_reg_write(&mut self, r: RegId) {
        let known = self
            .bm_with_rec(|rec| {
                let k = r.key();
                rec.gwritten.contains(&k) || rec.kr_ids.contains(&k) || rec.reg_pre.contains_key(&k)
            })
            .unwrap_or(true);
        if known {
            return;
        }
        let v = self.bm_reg_value(r);
        self.bm_with_rec(|rec| rec.reg_pre.insert(r.key(), v));
    }

    /// `\count`-like register `n` of type `t` (`int_val` .. `tok_val`)
    /// is read by number.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_reg_read(&mut self, t: i32, n: i32) {
        if n > 255 {
            return self.bm_note_reg(RegId::Sa(t, n));
        }
        let base = match t {
            INT_VAL => k::count_base,
            DIMEN_VAL => k::scaled_base,
            GLUE_VAL => k::skip_base,
            MU_VAL => k::mu_skip_base,
            _ => TOKS_BASE,
        };
        self.bm_note_reg(RegId::Eqtb(base + n));
    }

    /// A sparse register element is read through a `\countdef` (and kin).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_sa_read(&mut self, p: i32) {
        let t = self.mem[p as usize].hh().b0() / 16;
        let n = if t <= DIMEN_VAL {
            self.bm_link(p + 1)
        } else {
            self.bm_sa_number(p)
        };
        self.bm_note_reg(RegId::Sa(t, n));
    }

    /// `\advance`, `\multiply`, `\divide` read their register: `eqtb`
    /// location `l`, or the sparse element `l` when `e`.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_reg_loc(&mut self, l: i32, e: bool) {
        if e {
            self.flashtex_bm_sa_read(l)
        } else if Self::bm_is_register(l) {
            self.bm_note_reg(RegId::Eqtb(l))
        }
    }

    /// Sparse registers are keyed precisely (KR): K4 is empty.
    fn bm_k4(&self) -> Vec<i32> {
        vec![]
    }

    /// The register number of sparse element `p` (from its place in the
    /// tree: each index node keeps its four-bit digit in `sa_index`).
    fn bm_sa_number(&self, p: i32) -> i32 {
        let mut n = self.mem[p as usize].hh().b0() % 16;
        let mut q = self.bm_link(p);
        let mut shift = 4;
        for _ in 0..3 {
            n += (self.mem[q as usize].hh().b0() % 16) << shift;
            shift += 4;
            q = self.bm_link(q);
        }
        n
    }

    /// K3: the meaning of control sequence `p`, or `None` if it cannot be
    /// kept by value (a macro longer than `MAX_LIST`).
    fn bm_meaning(&self, p: i32) -> Option<Meaning> {
        let w = self.bm_eq(p).hh();
        let (t, e) = (w.b0(), w.rh());
        if (CALL..=LONG_OUTER_CALL).contains(&t) && e != 0 {
            // (found before, and its list not freed since: §12.4's entries,
            // which tell an offer so, save the recording the copy)
            if let Some(toks) = with_seen(self, |s| s.body(p, t, e)) {
                return Some(Meaning::Macro(t, toks));
            }
            let mut v = vec![];
            if !self.bm_tokens(self.bm_link(e), &mut v) {
                return None;
            }
            let toks = intern_tokens(v);
            with_seen(self, |s| s.note(p, t, e, &toks, self.mem.len()));
            SEEN_ANY.with(|a| a.set(true));
            return Some(Meaning::Macro(t, toks));
        }
        if (t == REGISTER || t == TOKS_REGISTER) && e > LO_MEM_STAT_MAX {
            let st = self.mem[e as usize].hh().b0() / 16;
            let n = if st <= DIMEN_VAL {
                self.bm_link(e + 1)
            } else {
                self.bm_sa_number(e)
            };
            return Some(Meaning::Sparse(t, st, n));
        }
        Some(Meaning::Plain(t, e))
    }

    /// Whether the meaning of `p` is `m` ([`bm_meaning`](Self::bm_meaning)
    /// compared in place, without copying a macro's tokens).
    fn bm_meaning_is(&self, p: i32, m: &Meaning) -> bool {
        with_seen(self, |s| self.bm_meaning_is_in(s, p, m))
    }

    /// K3: every kept meaning holds now (one borrow of the entries for all).
    fn bm_k3_holds(&self, k3: &Pieces<(i32, Meaning)>) -> bool {
        with_seen(self, |s| {
            k3.iter().all(|(p, m)| self.bm_meaning_is_in(s, *p, m))
        })
    }

    /// [`bm_meaning_is`](Self::bm_meaning_is) with the entries borrowed.
    fn bm_meaning_is_in(&self, seen: &mut Seen, p: i32, m: &Meaning) -> bool {
        if let Meaning::Token = m {
            return !token_matters(self.bm_eq(p).hh().b0());
        }
        if let Meaning::AnyMacro = m {
            let w = self.bm_eq(p).hh();
            return any_macro(w.b0(), w.rh());
        }
        if let Meaning::Name(n) = m {
            // A location of the hash's chains holds the name `id_lookup`
            // finds there: it enters a name only where it found none, in
            // that name's chain (tex.web §259-260), and a location's text
            // stays (the frozen locations, whose texts repeat names, are
            // looked up as before).
            let chains = (k::hash_base..k::frozen_control_sequence).contains(&p)
                || (k::eqtb_size < p && p <= k::hash_top);
            if chains && n.len() >= 2 {
                let t = self.hash[(p - k::hash_base) as usize].rh();
                if t <= 0 || t >= self.str_ptr {
                    return false;
                }
                let (a, b) = (
                    self.str_start[t as usize] as usize,
                    self.str_start[t as usize + 1] as usize,
                );
                return self.str_pool[a..b] == n[..];
            }
            return self.bm_find_cs(n) == Some(p);
        }
        let w = self.bm_eq(p).hh();
        let (t, e) = (w.b0(), w.rh());
        if (CALL..=LONG_OUTER_CALL).contains(&t) && e != 0 {
            let Meaning::Macro(mt, toks) = m else {
                return false;
            };
            if *mt != t {
                return false;
            }
            if seen.is(p, t, e, toks) {
                return true;
            }
            seen.walks += 1;
            if let Some(n) = &mut seen.waiting {
                *n += 1;
            }
            let mut q = self.bm_link(e);
            for &x in toks.iter() {
                if q == 0 || self.bm_info(q) != x {
                    return false;
                }
                q = self.bm_link(q);
            }
            if q == 0 {
                seen.note(p, t, e, toks, self.mem.len());
                SEEN_ANY.with(|a| a.set(true));
            }
            return q == 0;
        }
        self.bm_meaning(p).as_ref() == Some(m)
    }

    /// Every name a call did not find is no control sequence now, or an
    /// undefined one.
    fn bm_absent_hold(&self, names: &[Absent]) -> bool {
        if names.is_empty() {
            return true;
        }
        with_seen(self, |s| {
            names.iter().all(|n| {
                if s.is_absent(n) {
                    return true;
                }
                match self.bm_find_cs(&n.name) {
                    None => {
                        if s.waiting.is_none() {
                            n.known.set(s.epoch);
                        }
                        true
                    }
                    Some(p) => self.bm_eq(p).hh().b0() == k::undefined_cs,
                }
            })
        })
    }

    /// The control sequence named `name` (internal codes, two or more), as
    /// `id_lookup` finds it, without entering it.
    fn bm_find_cs(&self, name: &[i32]) -> Option<i32> {
        if name.len() < 2 {
            return None;
        }
        let prime = k::hash_prime as i64;
        let mut h = name[0] as i64;
        for &c in &name[1..] {
            h = h + h + c as i64;
            while h >= prime {
                h -= prime;
            }
        }
        let hb = k::hash_base;
        let mut p = h as i32 + hb;
        loop {
            let w = self.hash[(p - hb) as usize];
            let t = w.rh();
            if t > 0 && t < self.str_ptr {
                let (a, b) = (
                    self.str_start[t as usize] as usize,
                    self.str_start[t as usize + 1] as usize,
                );
                if b - a == name.len()
                    && self.str_pool[a..b].iter().zip(name).all(|(&c, &n)| c == n)
                {
                    return Some(p);
                }
            }
            let next = w.lh();
            if next == 0 {
                return None;
            }
            p = next;
        }
    }

    fn bm_is_cs(p: i32) -> bool {
        (1..GLUE_BASE).contains(&p) || p > EQTB_SIZE
    }

    fn bm_k1(&self, cs: i32, n: i32) -> Vec<i32> {
        let mut v = vec![];
        let w = self.bm_eq(cs).hh();
        v.push(w.b0());
        self.bm_push_list(w.rh(), &mut v);
        for i in 0..n {
            let l = self.param_stack[(self.param_ptr - n + i) as usize];
            v.push(-3);
            let at = v.len();
            v.push(0);
            if !self.bm_tokens(l, &mut v) {
                v.truncate(at);
                v.push(-2);
                continue;
            }
            v[at] = (v.len() - at - 1) as i32;
        }
        v
    }

    fn bm_ctx(&self, scanner: i32) -> Context {
        Context {
            // (once a replay ended the look-ahead, the rest of its
            // `get_x_token` is `big_switch`'s: the next token it gives is
            // run, a space too)
            ign: self.bm_in_ign && !self.bm_ign_stop,
            mode: self.cur_list.mode_field,
            interaction: self.interaction,
            align_state: self.align_state,
            scanner_status: scanner,
            par_token: self.par_token,
            font_version: main_version(self.bm_font_version),
            hyph_version: self.bm_hyph_version,
            aux: self.cur_list.aux_field.0,
            save_tail_null: self.save_tail == 0,
            color_stacks: crate::pdftex::utils::color_stacks_used(),
        }
    }

    fn bm_log_len(&mut self) -> u64 {
        if !self.log_opened {
            return 0;
        }
        match self.log_file.snapshot() {
            Ok(s) => match s.stream {
                crate::system::Stream::Out { len, .. } => len,
                _ => 0,
            },
            Err(_) => u64::MAX,
        }
    }

    fn bm_frame(&mut self) -> Frame {
        let page: Vec<i64> = (0..8)
            .map(|i| self.page_so_far[i] as i64)
            .chain([
                self.page_tail as i64,
                self.page_contents as i64,
                self.best_page_break as i64,
                self.least_page_cost as i64,
                self.best_size as i64,
                self.page_max_depth as i64,
                self.last_glue as i64,
                self.last_penalty as i64,
                self.last_kern as i64,
                self.insert_penalties as i64,
                self.output_active as i64,
                self.dead_cycles as i64,
                self.bm_link(CONTRIB_HEAD) as i64,
                self.bm_link(PAGE_HEAD) as i64,
            ])
            .collect();
        let font_glue = (self.fonts_made())
            .map(|f| self.font_glue[f as usize])
            .collect();
        let mut marks: Vec<i32> = (0..5).map(|i| self.cur_mark[i]).collect();
        marks.extend((0..2).map(|i| self.disc_ptr[i + 1]));
        marks.push(self.sa_root[k::mark_val as usize]);
        let log = self.bm_log_len();
        Frame {
            cur_level: self.cur_level,
            save_ptr: self.save_ptr,
            cond: (self.cond_ptr, self.if_limit, self.cur_if, self.if_line),
            align_state: self.align_state,
            strings: (self.str_ptr, self.pool_ptr, self.hash_used),
            errors: (self.error_count, self.history),
            nest_ptr: self.nest_ptr,
            mode: self.cur_list.mode_field,
            tail: self.cur_list.tail_field,
            save_tail: self.save_tail,
            prev_tail: self.prev_tail,
            prev_graf: self.cur_list.pg_field,
            page,
            fonts: (self.font_ptr, self.fmem_ptr),
            font_glue,
            marks,
            obj_ptr: (self.obj_ptr, self.sys_obj_ptr),
            interaction: self.interaction,
            arm: (self.ckpt_arm_cs, self.ckpt_arm_level),
            outputs: (
                self.file_offset,
                self.term_offset,
                log,
                crate::system::terminal_len(),
                crate::system::external_effects_len(),
            ),
            said: (
                self.selector,
                crate::diag::len(),
                crate::diag::warnings(),
                crate::diag::errors(),
            ),
            lines: crate::lineshift::journal_mark(),
            aux: self.cur_list.aux_field.0,
            eaux: self.cur_list.eTeX_aux_field,
            tail_noad: self.bm_tail_noad(),
            obj_notes: crate::lineshift::objs_len(),
        }
    }

    /// The words of the current list's tail noad, in math mode ([`Frame`]).
    ///
    /// A tail that is no noad (a style, a choice, glue, a kern, a penalty,
    /// a whatsit) has no words here, and needs none: no command changes
    /// such a tail in place at the call's own level. `sub_sup` (tex.web
    /// §1176) and `math_limit_switch` (§1159) test for a noad first, and
    /// otherwise append one or complain; `build_choices` (§1174),
    /// `\\middle` and `\\right` (§1191) change their lists only through an
    /// `unsave` of a group older than the call, which is `Group`.
    fn bm_tail_noad(&self) -> Vec<u64> {
        let l = &self.cur_list;
        if l.mode_field.abs() != k::mmode || l.tail_field == l.head_field {
            return vec![];
        }
        let p = l.tail_field;
        let t = self.mem[p as usize].hh().b0();
        let size = match t {
            t if t == k::fraction_noad => k::fraction_noad_size,
            t if t == k::radical_noad => k::radical_noad_size,
            t if t == k::accent_noad => k::accent_noad_size,
            t if (k::ord_noad..=k::right_noad).contains(&t) => k::noad_size,
            _ => return vec![],
        };
        (p..p + size).map(|i| self.mem[i as usize].0).collect()
    }
}

// ---------------------------------------------------------------------------
// The engine's hooks (changes/boxmemo.ch)
// ---------------------------------------------------------------------------

impl Globals {
    /// `Set init`: is BOX-MEMO switched on?
    pub fn flashtex_bm_enabled(&mut self) -> bool {
        mode() != Mode::Off
    }

    /// After a format is loaded: mark the registered macros it defines.
    pub fn flashtex_bm_loaded(&mut self) {
        seen_clear();
        // The fonts' and the exceptions' first versions name the format
        // file loaded (`format_version`): the same unchanged file gives the
        // same versions, so two loads leave the same state (COLD-FIXED's
        // image stands for the second), and another format other versions.
        let v = format_version(self.fmt_file.path());
        self.bm_font_version = v;
        self.bm_hyph_version = v;
        let names = with_config(|c| c.names.clone());
        let spans = with_config(|c| !c.spans.is_empty());
        self.bm_span_cs = 0;
        for p in 1..=k::eqtb_top {
            if !Self::bm_is_cs(p) || p < k::hash_base {
                continue;
            }
            if self.bm_name_is(p, &names) {
                self.bm_cand[p as usize] = true;
            }
            // (§19: LaTeX's `\begin` offers the environments named)
            if spans && self.bm_name_is(p, &[b"begin".to_vec()]) {
                self.bm_cand[p as usize] = true;
                self.bm_span_cs = p;
            }
        }
    }

    fn bm_name_is(&self, p: i32, names: &[Vec<u8>]) -> bool {
        let i = p - k::hash_base;
        if i < 0 || i as usize >= self.hash.len() {
            return false;
        }
        let t = self.hash[i as usize].rh();
        if t <= 0 || t >= self.str_ptr {
            return false;
        }
        let (a, b) = (
            self.str_start[t as usize] as usize,
            self.str_start[t as usize + 1] as usize,
        );
        names.iter().any(|n| {
            // `*suffix`: every name that ends with it (ntheorem's
            // `\<env>@framecommand`)
            if let Some(suf) = n.strip_prefix(b"*") {
                return b - a >= suf.len()
                    && self.str_pool[b - suf.len()..b]
                        .iter()
                        .zip(suf)
                        .all(|(&c, &d)| c == d as i32);
            }
            b - a == n.len()
                && self.str_pool[a..b]
                    .iter()
                    .zip(n)
                    .all(|(&c, &d)| c == d as i32)
        })
    }

    /// `delete_token_ref` frees the token list at reference count `p`: the
    /// meanings found equal to it go (§12.4). (Out of line: `get_next` and
    /// `macro_call` free lists, and with the thread-local in them would ask
    /// for its address at each call.)
    #[inline(never)]
    pub fn flashtex_bm_freed(&mut self, p: i32) {
        if !SEEN_ANY.with(|a| a.get()) {
            return;
        }
        SEEN.with(|s| {
            let mut s = s.borrow_mut();
            if s.base.is_some() {
                s.note_freed(p);
            }
            if !s.has_bit(p) {
                return;
            }
            for q in s.by_list.get(&p).cloned().unwrap_or_default() {
                s.forget_at(q, p);
            }
        });
    }

    /// A control sequence was just entered into the hash.
    pub fn flashtex_bm_new_cs(&mut self, p: i32) {
        // (the names compared where they are kept: siunitx's first
        // `\pdfstringdef` makes some 250 control sequences)
        if with_config(|c| self.bm_name_is(p, &c.names)) {
            self.bm_cand[p as usize] = true;
        }
        if self.bm_span_cs == 0
            && with_config(|c| !c.spans.is_empty())
            && self.bm_name_is(p, &[b"begin".to_vec()])
        {
            self.bm_cand[p as usize] = true;
            self.bm_span_cs = p;
        }
        if SEEN_ANY.with(|a| a.get()) {
            let t = self.hash[(p - k::hash_base) as usize].rh() as usize;
            let (a, b) = (self.str_start[t] as usize, self.str_start[t + 1] as usize);
            let (w, bit) = Absent::bit(&self.str_pool[a..b]);
            SEEN.with(|s| {
                // (none before the first restore: every name is looked up)
                if let Some(m) = s.borrow_mut().made.get_mut(w) {
                    *m |= bit;
                }
            });
        }
        if self.bm_rec_on {
            self.bm_note_new_cs(p);
        }
    }

    /// A recording entered control sequence `p` (§12.3): an operation, if
    /// no string was being built (`id_lookup` moves one up past the new
    /// name, and a replay could not tell where it stood).
    #[cold]
    #[inline(never)]
    fn bm_note_new_cs(&mut self, p: i32) {
        if self.pool_ptr != self.str_start[self.str_ptr as usize] {
            return self.bm_abort("NewCs");
        }
        let t = self.hash[(p - k::hash_base) as usize].rh();
        let (a, b) = (
            self.str_start[t as usize] as usize,
            self.str_start[t as usize + 1] as usize,
        );
        let name: Vec<i32> = self.str_pool[a..b].to_vec();
        let logged = self.bm_with_rec(|r| {
            r.created.push(p);
            r.strs.push(t);
            r.log(Op::NewCs { p, name })
        });
        if logged == Some(false) {
            self.bm_abort("Log");
        }
    }

    /// At a recording's end, with the string or hash counters moved: whether
    /// all the call left in the pool is the names of the control sequences
    /// it entered, one string each, in order, with no string being built at
    /// its start or end. `hash_used` and `hash_high` may have moved only for
    /// those; a replay enters them again (`Op::NewCs`).
    fn bm_strings_are_new_names(&self, start: &Frame, end: &Frame) -> bool {
        let (s0, p0, _) = start.strings;
        let (s1, p1, _) = end.strings;
        self.str_start[s0 as usize] == p0
            && self.str_start[s1 as usize] == p1
            && self.bm_with_rec(|r| r.strs.iter().copied().eq(s0..s1)) == Some(true)
    }

    /// Whether the control sequences an entry enters (`Op::NewCs`, in order)
    /// are entered at their recorded locations if entered now: each name is
    /// absent, and `id_lookup`'s search for a free location (tex.web §259,
    /// web2c's `hash_extra`) ends where the recording's did, given the ones
    /// before it. Nothing is changed.
    fn bm_new_cs_placeable(&self, made: &[(Vec<i32>, i32)]) -> bool {
        if made.is_empty() {
            return true;
        }
        let hb = k::hash_base;
        let mut taken: HashMap<i32, usize> = HashMap::new();
        let mut links: HashMap<i32, i32> = HashMap::new();
        let (mut used, mut high) = (self.hash_used, self.hash_high);
        let text = |q: i32| self.hash[(q - hb) as usize].rh();
        let occupied = |taken: &HashMap<i32, usize>, q: i32| taken.contains_key(&q) || text(q) > 0;
        for (i, (name, want)) in made.iter().enumerate() {
            if name.is_empty() || self.first + name.len() as i32 >= k::buf_size {
                return false;
            }
            // tex.web §261
            let prime = k::hash_prime as i64;
            let mut h = name[0] as i64;
            for &c in &name[1..] {
                h = h + h + c as i64;
                while h >= prime {
                    h -= prime;
                }
            }
            let mut p = h as i32 + hb;
            loop {
                // (an earlier one of these, or a name in the table)
                match taken.get(&p) {
                    Some(&j) if made[j].0 == *name => return false,
                    Some(_) => {}
                    None => {
                        let t = text(p);
                        if t > 0 && t < self.str_ptr {
                            let (a, b) = (
                                self.str_start[t as usize] as usize,
                                self.str_start[t as usize + 1] as usize,
                            );
                            if b - a == name.len()
                                && self.str_pool[a..b].iter().zip(name).all(|(&c, &n)| c == n)
                            {
                                return false;
                            }
                        }
                    }
                }
                let next = links
                    .get(&p)
                    .copied()
                    .unwrap_or_else(|| self.hash[(p - hb) as usize].lh());
                if next != 0 {
                    p = next;
                    continue;
                }
                // §260: where it goes
                let at = if occupied(&taken, p) {
                    let q = if high < k::hash_extra {
                        high += 1;
                        high + k::eqtb_size
                    } else {
                        loop {
                            if used == hb {
                                return false;
                            }
                            used -= 1;
                            if !occupied(&taken, used) {
                                break used;
                            }
                        }
                    };
                    links.insert(p, q);
                    q
                } else {
                    p
                };
                if at != *want {
                    return false;
                }
                taken.insert(at, i);
                break;
            }
        }
        true
    }

    /// A replay enters `name` as the normal path's `\csname` did: through
    /// `id_lookup` on the buffer above the current line (tex.web §374),
    /// where `bm_new_cs_placeable` worked out it lands at `p`.
    fn bm_make_cs(&mut self, p: i32, name: &[i32]) {
        let first = self.first;
        for (i, &c) in name.iter().enumerate() {
            self.buffer[(first + i as i32) as usize] = c;
        }
        let j = first + name.len() as i32;
        if j > self.max_buf_stack {
            self.max_buf_stack = j;
        }
        let save = self.no_new_control_sequence;
        self.no_new_control_sequence = false;
        let q = self.id_lookup(first, name.len() as i32);
        self.no_new_control_sequence = save;
        // (an offer checked it: anything else is a broken invariant, and
        // going on would leave the state wrong)
        assert_eq!(
            q, p,
            "boxmemo: a replayed control sequence landed elsewhere"
        );
        ST.with(|s| s.borrow_mut().stats.entered += 1);
    }

    /// The dimensions of object `n` (a form or an image) as pdfTeX keeps
    /// them (`obj_xform_width` & co.: `pdf_mem` at its `obj_data_ptr`).
    fn bm_obj_dims(&self, n: i32) -> [i32; 3] {
        let d = self.obj_tab[n as usize].int4;
        [
            self.pdf_mem[d as usize],
            self.pdf_mem[(d + 1) as usize],
            self.pdf_mem[(d + 2) as usize],
        ]
    }

    /// Whether object `n` is one of type `t` (`pdf_check_obj`'s walk).
    fn bm_obj_is(&self, t: i32, n: i32) -> bool {
        if n <= 0 || n > self.obj_ptr {
            return false;
        }
        let mut k = self.head_tab[(t - 1) as usize];
        while k != 0 && k != n {
            k = self.obj_tab[k as usize].int1;
        }
        k == n
    }

    /// A recording referred to existing object `n` of type `t` (pdftex.web's
    /// `\pdfrefxform`, `\pdfrefximage`; changes/boxmemo.ch): the node
    /// copied its dimensions, so the object joins the key.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_obj_ref(&mut self, t: i32, n: i32) {
        let r = ObjRef {
            t,
            n,
            dims: self.bm_obj_dims(n),
        };
        self.bm_with_rec(|rec| {
            if !rec.obj_refs.contains(&r) {
                rec.obj_refs.push(r);
            }
        });
    }

    /// A recording's `\pdfdest` looked destination `d` up. The key holds
    /// what it found: nothing is shipped out while a call is recorded, so
    /// it is what a lookup at the call finds.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_dest(&mut self, d: DestKey) {
        let placed = self.dest_placed(&d);
        self.bm_with_rec(|r| {
            if !r.dests.iter().any(|x| x.0 == d) {
                r.dests.push((d, placed));
            }
        });
    }

    /// A recording packed a box (changes/boxmemo.ch: `hpack`, `vpackage`).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_packed(&mut self) {
        self.bm_with_rec(|r| r.packed = true);
    }

    /// A recording starts a paragraph (`new_graf`'s `prev_graf:=0`,
    /// `flashtex_bm_new_graf(2)`, changes/boxmemo.ch). At the call's own nest
    /// level that sets the enclosing vertical list's `prev_graf` to 0
    /// (tex.web §1091) outside `eq_define`, and no key holds what it was:
    /// the end check (`Frame::prev_graf`) sees no change when it was 0
    /// already, and a replay where it was not leaves it (x-review on #2223:
    /// `\\prevgraf=1` then the call, on `[1]` where pdfTeX gives `[0]`).
    /// Such a call is refused. A span is refused at its end instead
    /// (`Rec::pg_zeroed`), unless the paragraph is still open there: its
    /// replay begins that paragraph as `new_graf` did, `prev_graf:=0`
    /// included (§19.3).
    fn bm_new_graf_start(&mut self) {
        let Some((outer, span)) = self.bm_with_rec(|r| (r.start.nest_ptr, r.span.is_some())) else {
            return;
        };
        if self.nest_ptr <= outer {
            if span {
                self.bm_with_rec(|r| r.pg_zeroed = true);
            } else {
                self.bm_abort("OuterList");
            }
        }
    }

    /// A recording ran the page builder (changes/boxmemo.ch, at `build_page`'s
    /// start): every caller, `\\par` (tex.web §1091, §1094), `\\penalty`
    /// (§1103), a box (§1076), an insertion (§1100), `\\end` (§1054). With
    /// nothing waiting on the contribution list it does nothing, and the
    /// entry holds only where nothing waits at the call (`Entry::contrib`;
    /// REVIEW-4 on #2544: a `\\penalty0` call recorded over none replayed
    /// as nothing over a waiting `\\vskip`). With something waiting,
    /// whoever put it there, the recording is refused: what the page builder
    /// does with it depends on the page so far and on the items after it,
    /// which no key holds, and it may do nothing visible to the end check
    /// (x-review on #2544: a lone waiting `\\kern` stays where it is; glue
    /// or a penalty the call adds is discarded on an empty page, and
    /// `\\lastpenalty` keeps the discarded one).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_build_page(&mut self) {
        // (a span's paragraph begun on the main vertical list: its page
        // builder's run is the span's own business, §19.3; its replay runs
        // it again where `bm_page_quiet` proves it fires nothing)
        if self
            .bm_with_rec(|r| r.span.as_ref().is_some_and(|s| s.in_graf_page))
            .unwrap_or(false)
        {
            return;
        }
        if self.host.bm.block {
            // (a block begins with nothing waiting and may give the page
            // what it likes, §24; every run reads the same parameters)
            let params = self.bm_page_params();
            let same = self.bm_with_rec(|r| r.span.as_ref().is_some_and(|s| s.params0 == params));
            if same != Some(true) || self.output_active {
                self.bm_abort("Page");
            }
            return;
        }
        // (first: the refusal's entry is keyed by `contrib` too, so it
        // does not turn away the same call where nothing waits)
        self.bm_with_rec(|r| r.built_page = true);
        if self.bm_contrib_waits() {
            self.bm_abort("Page");
        }
    }

    /// Whether contributions wait on the main vertical list's contribution
    /// list (`link(contrib_head)`), at whatever level the call runs.
    fn bm_contrib_waits(&self) -> bool {
        self.bm_link(CONTRIB_HEAD) != k::null
    }

    /// A recording ended a paragraph (`end_graf` set `error_count` to 0;
    /// changes/boxmemo.ch): its entry is replayed only while the count is 0.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_end_graf(&mut self) {
        self.bm_with_rec(|r| r.ends_graf = true);
    }

    /// A recording made object `n` (a `\pdfstartlink`'s `pdf_new_objnum`;
    /// changes/boxmemo.ch): a replay makes its own.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_new_obj(&mut self, n: i32) {
        self.bm_with_rec(|rec| rec.new_objs.push(n));
    }

    /// A font parameter was set (changes/boxmemo.ch): `n` -1 for
    /// `\fontdimen` (`a` its place in `font_info`, named here by the font and
    /// the parameter's number: the place moves with the fonts loaded
    /// before), else `assign_font_int`'s
    /// code (`a` the font, `b` the character), and `v` the value.
    /// `n` -4 (lane F-FONTKEY): `get_expand_font` linked expanded font `b`
    /// of ratio `v` into font `a`'s list, after `load_expand_font` made it
    /// or found it made for another font of the same name and size and
    /// `copy_expand_params` handed it over (its back link, step and code
    /// tables are then `a`'s). What that leaves is a function of the state
    /// before and the three numbers, so the change is named by them.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_font_set(&mut self, n: i32, mut a: i32, mut b: i32, v: i32) {
        if n == -1 {
            // (a stretched copy shares its font's: the first made is that)
            let of = self.fonts_made().find(|&f| {
                let i = a - self.param_base[f as usize];
                i > 0 && i <= self.font_params[f as usize]
            });
            if let Some(f) = of {
                (a, b) = (f, a - self.param_base[f as usize]);
            } else {
                b = -1;
            }
        }
        self.bm_font_version = next_version(self.bm_font_version, [n, a, b, v], n == -4);
    }

    /// Line breaking takes font `f` stretched by `e` (`expand_font`; one not
    /// made yet ends the recording): the recording holds only with it.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_stretch(&mut self, f: i32, e: i32) {
        let c = self.bm_stretched_by(f, e);
        self.bm_with_rec(|r| {
            if c == k::null_font {
                r.lacks = Some((f, e));
            } else if !r.stretch.contains(&c) {
                r.stretch.push(c);
            }
        });
    }

    /// Font `f`'s copy stretched by `e` (the null font: none is made).
    fn bm_stretched_by(&self, f: i32, e: i32) -> i32 {
        let mut c = self.pdf_font_elink[f as usize];
        while c != k::null_font && self.pdf_font_expand_ratio[c as usize] != e {
            c = self.pdf_font_elink[c as usize];
        }
        c
    }

    /// What stretched font `f` is (`None`: there is none of that number):
    /// the font it is a copy of, whose own state every key holds
    /// ([`main_version`]), the ratio, and what `auto_expand_font` and
    /// `copy_expand_params` copied when they made it, as far as the font may
    /// have another value by now.
    fn bm_stretched_is(&self, f: i32) -> Option<[i32; STRETCHED]> {
        let fu = f as usize;
        let b = self.pdf_font_blink[fu];
        if self.font_seq[fu] == 0 || b == k::null_font {
            return None;
        }
        let p = self.param_base[fu];
        // (the font whose tables it shares: another of the same name and
        // size where `tfm_lookup` found the copy made)
        let of = (self.fonts_made()).find(|&g| self.param_base[g as usize] == p);
        let bu = b as usize;
        let same = [
            &self.pdf_font_lp_base,
            &self.pdf_font_rp_base,
            &self.pdf_font_ef_base,
            &self.pdf_font_kn_bs_base,
            &self.pdf_font_st_bs_base,
            &self.pdf_font_sh_bs_base,
            &self.pdf_font_kn_bc_base,
            &self.pdf_font_kn_ac_base,
        ];
        let same = (same.iter()).fold(0, |v, a| 2 * v + (a[fu] == a[bu]) as i32);
        Some([
            b,
            of.unwrap_or(-1),
            self.pdf_font_expand_ratio[fu],
            2 * self.pdf_font_step[fu] + self.pdf_font_auto_expand[fu] as i32,
            self.hyphen_char[fu],
            self.skew_char[fu],
            self.font_params[fu],
            same,
        ])
    }

    /// `\pdffontexpand` gave font `f` its limits, step and way of
    /// stretching: what a paragraph set in it reads of them, with or
    /// without a line that stretches.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_font_limits(&mut self, f: i32) {
        let fu = f as usize;
        let ratio = |k: i32| self.pdf_font_expand_ratio[k as usize];
        let (most, least) = (
            ratio(self.pdf_font_stretch[fu]),
            ratio(self.pdf_font_shrink[fu]),
        );
        let (step, own) = (self.pdf_font_step[fu], ratio(f));
        let auto = self.pdf_font_auto_expand[fu] as i32;
        for change in [[-6, f, most, least], [-7, f, 2 * step + auto, own]] {
            self.bm_font_version = next_version(self.bm_font_version, change, false);
        }
    }

    /// The stretched fonts `rec`'s lines took, and those in a box it copied
    /// or in its output (`frag`): `Entry::stretched`. (A box in a register
    /// names its fonts by number.)
    fn bm_stretched_at(
        &self,
        rec: &Rec,
        frag: Option<&crate::boxfrag::Frag>,
    ) -> Vec<(i32, [i32; STRETCHED])> {
        let fonts = RefCell::new(rec.stretch.clone());
        let note = |f: i32| {
            let mut v = fonts.borrow_mut();
            if self.pdf_font_blink[f as usize] != k::null_font && !v.contains(&f) {
                v.push(f);
            }
            false
        };
        for f in rec.kc.iter().map(|(_, c)| &c.0).chain(frag) {
            f.has_font(&note);
        }
        // (one that is no stretched font now is none at a replay either)
        let is = |f| (f, self.bm_stretched_is(f).unwrap_or([-1; STRETCHED]));
        fonts.into_inner().into_iter().map(is).collect()
    }

    /// Font `f` was made (`read_font_info`, pdfTeX's `auto_expand_font`,
    /// `letter_space_font`, `copy_font_info`; lane AUDIT-SPANS), and `w` is
    /// the first word of `font_info` made for it. A font number names a font
    /// only in its timeline: an edit's restore takes the fonts made after
    /// its checkpoint away, and the run after it may make another font at
    /// the same number, while the version, which names only the changes
    /// made to fonts (`\hyphenchar` on each, as NFSS sets it), stays what
    /// it was. So a font is named by what it is (`bm_font_key`, compared in
    /// full), and the first font made at each number on this thread leaves
    /// the version alone (a cold run's calls keep their hits across its
    /// font loads), while another one at that number is a change, named by
    /// the number and the key: two states with one version made the same
    /// fonts at the same numbers.
    ///
    /// The first font stays the first (lane F-FONTKEY): were the entry
    /// replaced by the latest font, a timeline that made that one again
    /// would leave the version alone too, and one version would name two
    /// fonts at `f`.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_font_new(&mut self, f: i32, w: i32) {
        if f == k::null_font {
            // (`letter_space_font` when its `read_font_info` found no file:
            // it then writes on the null font, which no key describes)
            self.bm_font_version = fresh_version();
            return;
        }
        self.bm_font_made(f, w, false);
    }

    /// Line breaking or a font's limits made font `f`, stretched
    /// (`auto_expand_font`): [`Globals::flashtex_bm_font_new`], but it
    /// changes only the whole version where the first font at this number
    /// was a stretched one too ([`main_version`]).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_font_stretched(&mut self, f: i32, w: i32) {
        self.bm_font_made(f, w, true);
    }

    fn bm_font_made(&mut self, f: i32, w: i32, stretched: bool) {
        let made = (font_key_number(self.bm_font_key(f, w)), stretched);
        let first = FONT_FIRST.with(|t| *t.borrow_mut().entry(f).or_insert(made));
        if first != made {
            self.bm_font_version = next_version(
                self.bm_font_version,
                [-3, f, made.0, 0],
                stretched && first.1,
            );
        }
    }

    /// What font `f` is, as the place that made it left it, by value and in
    /// full (lane F-FONTKEY; it was a 64-bit hash of some of this, which
    /// two fonts could share, and which left the ligature and kerning
    /// program, the kerns and the extensible recipes out):
    /// - its name and area, by their characters;
    /// - every entry the font arrays hold for it: sizes, check sum,
    ///   `\hyphenchar` and `\skewchar` (a load takes them from the
    ///   defaults), the boundary characters, the nine bases and
    ///   `bchar_label` as they are (places in `font_info`: an expanded font
    ///   shares its parent's characters, heights, depths, programs and
    ///   parameters, and the places say whose they are), pdfTeX's font type
    ///   and expansion entries, and its local fonts when it is a virtual
    ///   font (a letter-spaced font's is the font it spaces);
    /// - every word of `font_info` made for it, `w` to `fmem_ptr`: for a
    ///   font read or copied all of it (character words, widths, heights,
    ///   depths, italic corrections, the ligature and kerning program, the
    ///   kerns, the extensible recipes and the parameters), for an expanded
    ///   font its widths, italic corrections and kerns.
    ///
    /// Left out: `font_glue` (a call that shares a font's glue keys its
    /// fields, `Entry::font_glues`) and what only a shipout reads or sets
    /// (`font_used`, the PDF resource entries, a virtual font's packets).
    fn bm_font_key(&self, f: i32, w: i32) -> Vec<u64> {
        let fu = f as usize;
        // Where its tables lie, from `w`: `font_info` fills up in the order
        // the fonts are made. A stretched copy has its own widths, italic
        // corrections and kerns; the rest is its font's, named by number.
        let of = (self.param_base[fu] < w).then(|| {
            let p = self.param_base[fu];
            let mut fonts = self.fonts_made();
            fonts.find(|&g| self.param_base[g as usize] == p)
        });
        let own = |x: i32| x.wrapping_sub(w);
        let from = |x: i32| of.map_or(own(x), |g| g.unwrap_or(-1));
        let n = |x: i32| x as u32 as u64;
        let end = self.fmem_ptr.max(w);
        let mut k: Vec<u64> = Vec::with_capacity(64 + (end - w) as usize);
        for s in [self.font_name[fu], self.font_area[fu]] {
            if s >= 0 && s < self.str_ptr {
                let (a, b) = (self.str_start[s as usize], self.str_start[s as usize + 1]);
                k.push(n(b - a));
                k.extend((a..b).map(|i| n(self.str_pool[i as usize])));
            } else {
                // (no length is this large)
                k.push(u64::MAX);
                k.push(n(s));
            }
        }
        k.extend(
            [
                self.font_size[fu],
                self.font_dsize[fu],
                self.font_check[fu].0 as i32,
                self.font_params[fu],
                self.font_bc[fu],
                self.font_ec[fu],
                self.hyphen_char[fu],
                self.skew_char[fu],
                self.font_bchar[fu],
                self.font_false_bchar[fu],
                self.bchar_label[fu],
                from(self.char_base[fu]),
                own(self.width_base[fu]),
                from(self.height_base[fu]),
                from(self.depth_base[fu]),
                own(self.italic_base[fu]),
                from(self.lig_kern_base[fu]),
                own(self.kern_base[fu]),
                from(self.exten_base[fu]),
                from(self.param_base[fu]),
                self.pdf_font_type[fu],
                self.pdf_font_blink[fu],
                self.pdf_font_elink[fu],
                self.pdf_font_stretch[fu],
                self.pdf_font_shrink[fu],
                self.pdf_font_step[fu],
                self.pdf_font_expand_ratio[fu],
                self.pdf_font_auto_expand[fu] as i32,
                self.pdf_font_lp_base[fu],
                self.pdf_font_rp_base[fu],
                self.pdf_font_ef_base[fu],
                self.pdf_font_kn_bs_base[fu],
                self.pdf_font_st_bs_base[fu],
                self.pdf_font_sh_bs_base[fu],
                self.pdf_font_kn_bc_base[fu],
                self.pdf_font_kn_ac_base[fu],
                self.vf_default_font[fu],
                self.vf_local_font_num[fu],
            ]
            .map(n),
        );
        let (d, m) = (self.vf_default_font[fu], self.vf_local_font_num[fu]);
        for i in d..d.saturating_add(m) {
            for a in [&self.vf_e_fnts, &self.vf_i_fnts] {
                k.push(if i >= 0 && (i as usize) < a.len() {
                    n(a[i as usize])
                } else {
                    u64::MAX
                });
            }
        }
        k.push(n(end - w));
        k.extend((w..end).map(|i| self.font_info[i as usize].0));
        k
    }

    /// Font `f`'s identifier is about to be named by string `t`
    /// (changes/boxmemo.ch: `\\font`, `\\letterspacefont` and
    /// `\\pdfcopyfont`, before they write `eqtb[font_id_base+f]` and
    /// `font_id_text(f)`; lane AUDIT-MATH). The name is what `\\string`,
    /// `\\meaning` and every printed token list show for the token
    /// `\\the\\font` makes, and no `eqtb` entry holds it: `\\font\\b=cmr10`
    /// after `\\font\\a=cmr10` finds the font loaded and renames it
    /// (tex.web §1260, §1257), and a `\\font` whose file is not found
    /// renames the null font. So a name that changes is a change of the
    /// fonts, named by the font and the new name's characters.
    ///
    /// A font being made (its identifier is no `set_font` yet) had no name
    /// to read. The first one made at each number on this thread leaves the
    /// version alone, as its making does; one made there under another name
    /// (an edit's restore took the first away, and the run after it named
    /// the font otherwise) is a change, so that two states with one version
    /// have the same names at the same numbers.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_font_named(&mut self, f: i32, t: i32) {
        let p = k::font_id_base + f;
        let id = font_name_number(self.bm_str(t));
        if self.bm_eq(p).hh().b0() != k::set_font {
            let first = FONT_NAMED_FIRST.with(|m| *m.borrow_mut().entry(f).or_insert(id) == id);
            if first {
                return;
            }
        } else if self.bm_str(self.hash[(p - k::hash_base) as usize].rh()) == self.bm_str(t) {
            return;
        }
        // (-5: -4 is `flashtex_bm_font_set`'s expanded-font link, #2500,
        // -3 a font made at another font's number, -1 `\\fontdimen`)
        self.bm_font_version = next_version(self.bm_font_version, [-5, f, id, 0], false);
        // A replay redoes a call's `eqtb` defines but not `font_id_text(f)`
        // nor this move of the version (REVIEW-4 of #2518): a call that
        // renames a font is not recorded, nor is an intrinsic hook's run.
        if self.bm_rec_on {
            self.bm_abort("FontName");
        }
        if self.intr_rec_on {
            self.flashtex_intr_abort(6);
        }
    }

    /// The characters of string `t` (none for a number that names no
    /// string).
    fn bm_str(&self, t: i32) -> &[i32] {
        if t < 0 || t >= self.str_ptr {
            return &[];
        }
        let (a, b) = (
            self.str_start[t as usize] as usize,
            self.str_start[t as usize + 1] as usize,
        );
        &self.str_pool[a..b]
    }

    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_hyph_changed(&mut self) {
        self.bm_hyph_version = fresh_version();
    }

    /// `macro_call` fed the body of a registered macro (`warning_index`)
    /// and its `n` arguments; the body runs with scanner status `scanner`.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_call(&mut self, n: i32, scanner: i32, warn: i32) {
        // Never inside a recording of the intrinsics' (the boundary with
        // MACRO-REPLAY, BOX-MEMO.md §1); never with ML\TeX or encTeX on,
        // whose state the recorder does not observe (see
        // `flashtex_intr_call`).
        if self.intr_rec_on || self.mltex_enabled_p || self.enctex_enabled_p {
            return;
        }
        // Inside one of BOX-MEMO's, a call is only replayed, never recorded
        // (§23); not where the recording verifies an entry, which compares
        // the normal path.
        let nested = self.bm_rec_on;
        if nested && self.bm_with_rec(|r| r.verify.is_some()) != Some(false) {
            return;
        }
        // (a run made again after `main memory size`: `crate::capacity`)
        if crate::capacity::replays_off() {
            return;
        }
        let call = self.warning_index;
        // the body must be the top level, as `Feed` left it
        if self.cur_input.state_field != TOKEN_LIST || self.cur_input.index_field != k::macro_ {
            return;
        }
        if call == self.ckpt_arm_cs || self.ckpt_arm_level == self.input_ptr {
            return;
        }
        let m = mode();
        // (switched off on this thread since the engine started: `disable`;
        // before a span's offer, which counts and refuses as an offer does)
        if m == Mode::Off {
            return;
        }
        // A span (§19): `\begin` of an environment named, read from a
        // file; its entries are kept under the environment's control
        // sequence.
        let mut cs = call;
        let mut span_key: Option<Vec<i32>> = None;
        if call == self.bm_span_cs && call != 0 {
            let r = self.bm_span_offer(n);
            if debug() {
                if let Err(Some(w)) = &r {
                    eprintln!("boxmemo: span not offered: {w} (line {})", self.line);
                } else if r.is_ok() {
                    eprintln!("boxmemo: span offered at line {}", self.line);
                }
            }
            match r {
                Ok((env, key)) => {
                    cs = env;
                    span_key = Some(key);
                }
                Err(None) => return,
                Err(Some(why)) => {
                    ST.with(|s| {
                        let mut s = s.borrow_mut();
                        s.stats.offers += 1;
                        s.stats.span_offers += 1;
                        s.span_offer = true;
                    });
                    return self.bm_miss(why);
                }
            }
        }
        ST.with(|s| {
            let mut s = s.borrow_mut();
            s.stats.offers += 1;
            s.span_offer = span_key.is_some();
            s.stats.span_offers += u64::from(s.span_offer);
        });
        // preconditions (K6). `error_count` (BOX-MEMO.md §17, errors): a
        // call that ends a paragraph (a `\parbox`, a `\vbox` of text) sets
        // it to 0 (`end_graf`, tex.web §1096), which a replay does not.
        // Replayed after a scrolled error, the count stayed where the normal
        // path makes it 0, and the hundredth error came early. Such an
        // entry (`ends_graf`, which the recording learns from `end_graf`
        // itself) is replayed only at 0, where the reset changes nothing;
        // any other is replayed at any count. No call is recorded while the
        // count is not 0 (below).
        let globaldefs = self.bm_eq(INT_BASE + k::global_defs_code).int();
        if globaldefs != 0 || self.after_token != 0 {
            return self.bm_miss("Preconditions");
        }
        let errors = self.error_count != 0;
        let mut k1 = self.bm_k1(call, n);
        // the body or an argument longer than `MAX_LIST` is `-2` (no token,
        // length or other marker is), which every other such list would
        // match: such a call is never a key, and is not recorded (#2194)
        if k1.contains(&-2) || self.bm_long_shape() {
            return self.bm_miss("Long");
        }
        if let Some(sk) = &span_key {
            k1.extend_from_slice(sk);
        }
        let ctx = self.bm_ctx(scanner);
        // K1 and the context select the variants (by their hash, then in
        // full); K2 and the rest are compared in place, without a copy of
        // the state: an offer that hits builds no key.
        let hash = key_hash(&k1, &ctx, &[], &[]);
        let k4_now = self.bm_k4();
        // contributions wait in the main vertical list (`Entry::contrib`)
        let contrib_waits = self.bm_contrib_waits();
        let own_tag = self.bm_level_tag((self.input_ptr - 1).max(0));
        let here = if span_key.is_some() {
            let f = self.input_stack[(self.input_ptr - 1) as usize];
            self.bm_here(&f)
        } else {
            crate::displaylist::SidePos::Raw(0)
        };
        // (the most recent variant whose whole key holds; whether one held
        // up to K3 or K7 but not them)
        ST.with(|s| {
            let mut s = s.borrow_mut();
            if s.stale.remove(&cs) {
                let mut ix: HashMap<u64, Vec<usize>> = HashMap::new();
                for (i, e) in s.store.get(&cs).into_iter().flatten().enumerate() {
                    ix.entry(e.hash).or_default().push(i);
                }
                s.index.insert(cs, ix);
            }
        });
        let spanning = span_key.is_some();
        if spanning {
            ST.with(|s| s.borrow_mut().span_lines = None);
        }
        let files_now = if spanning {
            self.bm_files_now(cs, hash)
        } else {
            None
        };
        let (found, partial, fits, no_room, mut moves) = ST.with(|s| {
            let s = s.borrow();
            let (Some(v), Some(ix)) = (
                s.store.get(&cs),
                s.index.get(&cs).and_then(|ix| ix.get(&hash)),
            ) else {
                return (None, None, vec![], false, vec![]);
            };
            let mut best: Option<(u64, usize)> = None;
            let mut partial = None;
            // (a span's variants whose key holds but for the file, which is
            // read after: §19)
            let mut fits: Vec<(u64, usize)> = vec![];
            // (those whose key holds but for counters that can be moved: taken
            // where no whole key holds)
            let mut moves: Vec<(u64, usize, Moved)> = vec![];
            let mut no_room = false;
            let mut k2_seen: Vec<(*const i32, bool)> = vec![];
            for (i, e) in ix.iter().map(|&i| (i, &v[i])) {
                if !spanning && best.is_some_and(|(u, _)| u >= e.last_used) {
                    continue;
                }
                if e.hash != hash
                    || (errors && e.ends_graf)
                    || e.mag_set.is_some_and(|m| m != self.mag_set)
                    || e.k1 != k1
                    || e.ctx != ctx
                    || e.k4 != k4_now
                    || !e.line.is_none_or(|l| l == self.line)
                    || !e.job.as_ref().is_none_or(|j| *j == self.bm_job_name())
                    || !e.names.iter().all(|(p, t)| self.bm_text_is(*p, t))
                    || !e
                        .group
                        .is_none_or(|g| g == (self.cur_level, self.cur_group))
                    || !e.contrib.is_none_or(|w| w == contrib_waits)
                    || (e.lacks).is_some_and(|(f, e)| self.bm_stretched_by(f, e) != k::null_font)
                    || !(e.stretched.iter()).all(|(f, is)| self.bm_stretched_is(*f) == Some(*is))
                {
                    continue;
                }
                if !self.bm_room_ok(&e.room) {
                    no_room = true;
                    continue;
                }
                // (K2 in place, once per kept K2)
                let k2p = std::rc::Rc::as_ptr(&e.k2) as *const i32;
                let k2_ok = match k2_seen.iter().find(|(q, _)| *q == k2p) {
                    Some(&(_, ok)) => ok,
                    None => {
                        let ok = self.bm_k2_is(&e.k2);
                        k2_seen.push((k2p, ok));
                        ok
                    }
                };
                if !k2_ok {
                    continue;
                }
                let mut by = vec![];
                let rest_ok = self.bm_absent_hold(&e.absent)
                    && e.voids.iter().all(|&n| self.bm_box_value(n) == 0)
                    && e.kr.iter().all(|(r, v)| {
                        let ok = self.bm_reg_is(*r, v);
                        debug_assert_eq!(ok, self.bm_reg_value(*r) == *v);
                        ok || self.bm_reg_moved(e, *r, v).map(|b| by.push(b)).is_some()
                    })
                    && e.kb
                        .iter()
                        .chain(&e.holes)
                        .all(|(n, v)| self.bm_box_key(self.bm_box_value(*n)) == *v)
                    && self.bm_k3_holds(&e.k3)
                    && e.kc.iter().all(|(n, (f, pos, sync))| {
                        let b = self.bm_box_value(*n);
                        b != 0
                            && self.bm_box_contents(b, here).is_ok_and(|(g, ps, _)| {
                                crate::boxfrag::frag_diff(f, &g).is_none() && ps == *pos
                            })
                            && (sync.is_empty() || *sync == self.bm_box_sync(b, own_tag))
                    })
                    && e.obj_refs
                        .iter()
                        .all(|r| self.bm_obj_is(r.t, r.n) && self.bm_obj_dims(r.n) == r.dims)
                    && e.dests.iter().all(|(d, v)| self.dest_placed(d) == *v)
                    && e.font_glues.iter().all(|(f, w)| {
                        let q = self.font_glue[*f as usize];
                        q > LO_MEM_STAT_MAX && self.bm_glue_fields(q) == *w
                    })
                    && (e.span.as_ref()).is_none_or(|s| {
                        (0..16).all(|j| s.unopened >> j & 1 == 0 || !self.write_open[j])
                            && s.wrote.iter().all(|w| self.write_open[w.0])
                    })
                    && (e.span.as_ref().and_then(|s| s.files.as_ref())).is_none_or(|fs| {
                        let now = files_now.as_deref();
                        now.is_some_and(|now| fs.iter().all(|f| now.contains(f)))
                    })
                    && self.cap_room_ok(&e.cap)
                    && self.sys_obj_ptr + e.new_objs as i32 <= k::sup_obj_tab_size
                    && self.bm_new_cs_placeable(&e.new_cs);
                if rest_ok && !by.is_empty() {
                    if let Some(fast) = moved_ops(e.fast.iter(), &e.rs, &by) {
                        if (m != Mode::Verify || moved_ops(e.ops.iter(), &e.rs, &by).is_some())
                            && self.bm_marked_same(e)
                        {
                            moves.push((e.last_used, i, Moved { by, fast }));
                            continue;
                        }
                    }
                }
                let rest_ok = rest_ok && by.is_empty();
                if rest_ok && spanning {
                    fits.push((e.last_used, i));
                } else if rest_ok {
                    best = Some((e.last_used, i));
                } else if partial.is_none_or(|(u, _)| u < e.last_used) {
                    partial = Some((e.last_used, i));
                }
            }
            (
                best.map(|b| b.1),
                partial.map(|p| p.1),
                fits,
                no_room,
                moves,
            )
        });
        let (found, partial) = if spanning {
            match self.bm_span_pick(cs, fits) {
                Ok(i) => (Some(i), partial),
                Err(p) => (None, p.or(partial)),
            }
        } else {
            (found, partial)
        };
        let mut moved = None;
        let found = found.or_else(|| {
            let i = if spanning {
                let fits = moves.iter().map(|x| (x.0, x.1)).collect();
                self.bm_span_pick(cs, fits).ok()?
            } else {
                moves.iter().max_by_key(|x| x.0)?.1
            };
            let at = moves.iter().position(|x| x.1 == i)?;
            moved = Some(moves.swap_remove(at).2);
            Some(i)
        });
        // (an entry kept back only by its room on the stacks is its own
        // reason, `Room`: the call runs for real, and is recorded again
        // with the room it takes from here)
        let mut why = if no_room { "Room" } else { "NotRecorded" };
        let doomed = found
            .is_some_and(|i| ST.with(|s| s.borrow().store.get(&cs).is_some_and(|v| v[i].doomed)));
        if doomed {
            return self.bm_miss("Doomed");
        }
        if nested {
            if let Some(i) = found.filter(|&i| moved.is_none() && self.bm_nests(cs, i)) {
                self.bm_nest(cs, i, scanner, ctx.ign);
            }
            return;
        }
        if let Some(i) = found {
            if let Some(place) = span_key
                .as_deref()
                .map(|k| span_place(k, ctx.mode, self.host.bm.span_args))
            {
                ST.with(|s| s.borrow_mut().fruit.remove(&(cs, place)));
            }
            if m == Mode::Verify {
                // the full verifier, on the command line only. Its
                // admission checkpoint stays the base of the state the run
                // goes on from, so it cannot be dropped after the
                // comparison; in the host it was left among the restart
                // points with no page count (the verify sweep: "restart
                // point without a page count" on beamer-fragile, a compile
                // interrupted by the next edit), and its restore replaced
                // the edit's pending branch. The host verifies each
                // admitted call's operation log and output (`bm_verified`).
                // `FLASHTEX_BOXMEMO_FULL_VERIFY_HOST` (measurement only,
                // §19.12) runs it in the host anyway, restart points at risk.
                if WINDOW.with(|w| w.get()).is_none() || with_config(|c| c.full_in_host) {
                    if let Ok(ck) = self.checkpoint() {
                        FULL.with(|f| *f.borrow_mut() = Some(FullVerify { ck, warn }));
                    }
                }
                // (used now, as a replay would use it: the store's order
                // of eviction, and which variant is found, stay those of a
                // run without verification, §19.18)
                ST.with(|s| {
                    let mut s = s.borrow_mut();
                    s.clock += 1;
                    let now = s.clock;
                    if let Some(e) = s.store.get_mut(&cs).and_then(|v| v.get_mut(i)) {
                        e.last_used = now;
                        e.hits += 1;
                    }
                });
                let (k2, k4) = (self.bm_k2(), k4_now);
                self.bm_start(cs, call, spanning, scanner, k1, ctx, k2, k4, Some(i));
                if let Some(m) = moved {
                    self.bm_with_rec(|r| r.moved = m.by);
                }
                return;
            }
            // (the normal path would stop with `TeX capacity exceeded`: let
            // it)
            let peaks = ST.with(|s| s.borrow().store[&cs][i].peaks);
            if self.peaks_overflow(self.stack_levels(), peaks) {
                return self.bm_miss("Stack");
            }
            crate::capacity::note_replay();
            // (in `\\ignorespaces`'s look-ahead: it ends where the normal
            // path's first command ended it, `Entry::commanded`)
            if ctx.ign && ST.with(|s| s.borrow().store[&cs][i].commanded) {
                self.bm_ign_stop = true;
            }
            if let Some(t) = self.bm_replay(cs, i, moved) {
                self.cur_tok = t;
                self.back_input();
            }
            return;
        }
        // (a recording at a nonzero count would be abandoned if the call
        // ended a paragraph, and keyed as doomed without the count: the
        // same call at 0 would then never be recorded)
        if errors {
            return self.bm_miss("Errors");
        }
        if let Some(i) = partial {
            why = "Meanings";
            if debug() {
                let (bad, regs) = ST.with(|s| {
                    let s = s.borrow();
                    let e = &s.store[&cs][i];
                    let bad: Vec<String> =
                        e.k3.iter()
                            .filter(|(p, m)| !self.bm_meaning_is(*p, m))
                            .take(4)
                            .map(|(p, m)| {
                                format!(
                                    "\\{} was {m:?} now {:?}",
                                    self.cs_name_string(*p),
                                    self.bm_meaning(*p)
                                )
                            })
                            .collect();
                    let regs: Vec<String> = e
                        .kr
                        .iter()
                        .filter(|(r, v)| self.bm_reg_value(*r) != *v)
                        .take(6)
                        .map(|(r, v)| format!("{r:?} was {v:?} now {:?}", self.bm_reg_value(*r)))
                        .collect();
                    (bad, regs)
                });
                eprintln!(
                    "boxmemo: \\{} key differs: {bad:?}; registers {regs:?}",
                    self.cs_name_string(cs)
                );
            }
        }
        self.bm_miss(why);
        if debug() && matches!(why, "NotRecorded" | "Room") {
            let now = self.bm_key_by_loc();
            let diff: Vec<String> = LAST_KEY.with(|l| {
                l.borrow().get(&cs).map_or(vec![], |old| {
                    let om: HashMap<i32, &Vec<i32>> = old.iter().map(|(p, v)| (*p, v)).collect();
                    now.iter()
                        .filter(|(p, v)| om.get(p).is_none_or(|o| *o != v))
                        .map(|(p, v)| {
                            format!("{}={:?}", self.bm_loc_name(*p), &v[..v.len().min(3)])
                        })
                        .take(12)
                        .collect()
                })
            });
            if !diff.is_empty() {
                eprintln!(
                    "boxmemo: \\{} miss, key differs at {diff:?}",
                    self.cs_name_string(cs)
                );
            }
            LAST_KEY.with(|l| l.borrow_mut().insert(cs, now));
        }
        if WINDOW.with(|w| w.get()) == Some(false)
            && !(spanning && TAIL.with(|t| t.get()))
            && !self.bm_name_is(cs, record_anywhere())
        {
            ST.with(|s| {
                let mut s = s.borrow_mut();
                s.stats.span_outside += u64::from(s.span_offer);
            });
            return;
        }
        let refused = ST.with(|s| {
            let mut s = s.borrow_mut();
            let refused = s.aborts.get(&cs).copied().unwrap_or(0) >= ABORT_BUDGET;
            s.stats.span_refused += u64::from(refused && s.span_offer);
            refused
        });
        if refused {
            return;
        }
        let place = span_key
            .as_deref()
            .map(|k| span_place(k, ctx.mode, self.host.bm.span_args));
        if let Some(place) = place {
            if self.host.bm.block_offer && !self.bm_block_settled(cs, place) {
                return;
            }
            if !self.bm_span_fruitful(cs, place, hash) {
                return;
            }
        }
        let (k2, k4) = (self.bm_k2(), k4_now);
        self.bm_start(cs, call, spanning, scanner, k1, ctx, k2, k4, None);
        if place.is_some() {
            self.bm_with_rec(|r| r.place = place);
        }
    }

    /// Whether a span that missed at its place (environment `cs`, `place`:
    /// [`span_place`]) is recorded (BOX-MEMO.md §19.15). A place whose
    /// recordings are replayed is recorded every time: a hit forgets it. One
    /// that made [`FRUITLESS_FREE`] recordings without a hit is recorded
    /// again only once it has let 2, 4, 8 .. [`FRUITLESS_GAP`] offers go by;
    /// or, once until its next hit, where what the offer read (`hash`, K1
    /// and the context, and F's next lines if a variant's key held) is what
    /// the offer before read (an edit in the picture is over) and not what
    /// its last recording read. This chooses only whether to record; the
    /// normal path runs either way.
    fn bm_span_fruitful(&self, cs: i32, place: u64, hash: u64) -> bool {
        ST.with(|s| {
            let mut s = s.borrow_mut();
            let read = hash ^ s.span_lines.map_or(0, |l| l.rotate_left(29) | 1);
            if s.fruit.len() >= FRUITLESS_PLACES && !s.fruit.contains_key(&(cs, place)) {
                s.fruit.clear();
            }
            let f = s.fruit.entry((cs, place)).or_default();
            let made = |(f, e)| self.bm_stretched_by(f, e) != k::null_font;
            if f.abandoned == Some(read) && !f.lacks.is_some_and(made) {
                f.seen = Some(read);
                f.skipped += 1;
                s.stats.fruitless += 1;
                return false;
            }
            let settled = !f.settled && Some(read) == f.seen && Some(read) != f.seen_recorded;
            f.seen = Some(read);
            let gap = if f.recorded < FRUITLESS_FREE {
                0
            } else {
                (1u32 << (f.recorded - FRUITLESS_FREE + 1).min(5)).min(FRUITLESS_GAP)
            };
            let due = f.skipped >= gap;
            if due || settled {
                f.recorded += 1;
                f.skipped = 0;
                f.seen_recorded = Some(read);
                f.settled |= !due;
                true
            } else {
                f.skipped += 1;
                s.stats.fruitless += 1;
                false
            }
        })
    }

    fn bm_miss(&mut self, why: &str) {
        if debug() && !matches!(why, "NotRecorded" | "Meanings" | "Room") {
            eprintln!(
                "boxmemo: \\{} not replayed or recorded: {why}",
                self.cs_name_string(self.warning_index)
            );
        }
        ST.with(|s| {
            let mut s = s.borrow_mut();
            *s.stats.misses.entry(why.into()).or_default() += 1;
            if s.span_offer {
                *s.stats.span_misses.entry(why.into()).or_default() += 1;
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn bm_start(
        &mut self,
        cs: i32,
        call: i32,
        spanning: bool,
        scanner: i32,
        k1: Vec<i32>,
        ctx: Context,
        k2: Vec<i32>,
        k4: Vec<i32>,
        verify: Option<usize>,
    ) {
        let start = self.bm_frame();
        self.host.bm.block = spanning && self.host.bm.block_offer;
        let span = if spanning {
            // (`bm_span_offer` checked the level below the body)
            let f = self.input_ptr - 1;
            let fl = self.input_stack[f as usize];
            let index = fl.index_field;
            let here = self.bm_here(&fl);
            let (path, at, toks) = if fl.state_field == TOKEN_LIST {
                (String::new(), 0, Some((fl.start_field, fl.loc_field)))
            } else {
                let file = &mut self.input_file[(index - 1) as usize];
                let (Some(path), Some(at)) =
                    (file.opened_path().map(str::to_string), file.read_offset())
                else {
                    return self.bm_miss("SpanFile");
                };
                (path, at, None)
            };
            Some(SpanRec {
                block: self.host.bm.block.then(|| BlockRec {
                    start: self.bm_block_start(),
                    page0: self.bm_page_sums(),
                    page_read: false,
                    page_tail: self.page_tail,
                    pages: [self.insert_penalties, self.dead_cycles, self.total_pages],
                }),
                f,
                index,
                file: SpanFile {
                    path,
                    lines: vec![],
                },
                toks,
                here,
                ended: None,
                at,
                max_buf: self.max_buf_stack,
                graf: None,
                etex_aux: self.cur_list.eTeX_aux_field,
                line0: self.line,
                journal: crate::lineshift::journal_mark().0,
                in_graf_page: false,
                params0: self.bm_page_params(),
                eof0: toks.is_none() && self.eof_seen[(index - 1) as usize],
            })
        } else {
            None
        };
        let span_f = span.as_ref().map_or(-1, |s| s.f);
        SPAN_TOKS.with(|t| t.set(span.as_ref().is_some_and(|s| s.toks.is_some())));
        let pk_base = self.stack_levels();
        let pk_saved = self.peaks_begin();
        let rec = Rec {
            commanded: false,
            place: None,
            pk_saved,
            pk_base,
            pk_rel: None,
            cs,
            call,
            span,
            pg_zeroed: false,
            cap: self.cap_probe(),
            obj_refs: vec![],
            dests: vec![],
            new_objs: vec![],
            last_link: self.pdf_last_link,
            base: self.input_ptr,
            scanner,
            start,
            k1,
            ctx,
            k2,
            k4,
            k3: vec![],
            k3_marked: vec![],
            k3_tokens: IntSet::default(),
            k3_names: IntSet::default(),
            k3_any: IntSet::default(),
            k3_copied: IntSet::default(),
            sources: HashMap::default(),
            copies_of: HashMap::default(),
            absent: vec![],
            voids: vec![],
            kr: vec![],
            kr_ids: HashSet::default(),
            gwritten: HashSet::default(),
            reg_pre: HashMap::default(),
            line_read: false,
            stretch: vec![],
            lacks: None,
            job_read: false,
            names: vec![],
            names_seen: HashSet::new(),
            group_read: false,
            group0: (self.cur_level, self.cur_group),
            built_page: false,
            contrib_waits: self.bm_contrib_waits(),
            boxes: HashSet::new(),
            box_stack: vec![],
            gboxes: vec![],
            pending_box: None,
            pending_own: None,
            alter: None,
            kb: vec![],
            kc: vec![],
            copies: vec![],
            copying: None,
            tags: vec![],
            holes: vec![],
            ops: vec![],
            whole: WholeLog::default(),
            cut: Cut::default(),
            created: vec![],
            strs: vec![],
            files: None,
            unopened: 0,
            wrote: vec![],
            scanned: false,
            packed: false,
            nested: false,
            nest_room: Room::default(),
            nest_cap: Default::default(),
            peak_level: -1,
            param0: self.param_ptr,
            ends_graf: false,
            mag_set: None,
            verify,
            moved: vec![],
        };
        // the macro's own meaning is part of K1; mark it seen
        let base = self.input_ptr;
        let size = (k::eqtb_top + 1) as usize;
        let start_specs = self.bm_state_specs();
        {
            let f = &mut self.host.bm;
            f.start_specs = start_specs;
            f.base = base;
            f.span_f = span_f;
            f.stamp = f.stamp.wrapping_add(8);
            if f.stamp == 0 || f.seen.len() < size {
                f.seen = vec![0; size];
                f.stamp = 8;
            }
            let st = f.stamp;
            f.seen[call as usize] = st + SEEN_READ;
            f.pre.clear();
            f.written_first = 0;
        }
        ST.with(|s| {
            let mut s = s.borrow_mut();
            s.stats.recordings += 1;
            s.rec = Some(rec);
        });
        self.rs_log();
        self.bm_weak = false;
        self.bm_rec_on = true;
    }

    fn bm_abort(&mut self, why: &'static str) {
        if !self.bm_rec_on {
            return;
        }
        self.bm_rec_on = false;
        if self.host.bm.nesting {
            // (the store must not change under the replay: `bm_nest`)
            self.host.bm.nest_why = Some(why);
            return;
        }
        self.rs_log_drop();
        let dbg = debug();
        let rec = ST.with(|s| s.borrow_mut().rec.take());
        let Some(mut rec) = rec else { return };
        self.bm_rec_peaks_end(&mut rec);
        if rec.verify.is_some() {
            if let Some(fv) = FULL.with(|f| f.borrow_mut().take()) {
                self.drop_checkpoint(fv.ck);
            }
        }
        if dbg {
            eprintln!(
                "boxmemo: recording of \\{} abandoned: {why} (cmd {} chr {} cs {}), {} operations",
                self.cs_name_string(rec.cs),
                self.cur_cmd,
                self.cur_chr,
                if self.cur_cs > 0 {
                    self.cs_name_string(self.cur_cs)
                } else {
                    String::new()
                },
                rec.ops.len()
            );
        }
        ST.with(|s| {
            let mut s = s.borrow_mut();
            *s.stats.abandoned.entry(why.into()).or_default() += 1;
            if rec.span.is_some() {
                *s.stats.span_abandoned.entry(why.into()).or_default() += 1;
            }
            if rec.verify.is_some() {
                s.stats.verified += 1;
                s.stats.verify_differences += 1;
                s.stats.full_differences += 1;
                if s.stats.verify_details.len() < 20 {
                    s.stats.verify_details.push(format!(
                        "normal path not pure after the guard passed: {why}"
                    ));
                }
                // drop the entry: the guard let through a call it should not have
                s.stale.insert(rec.cs);
                if let Some(v) = s.store.get_mut(&rec.cs) {
                    if let Some(i) = rec.verify {
                        if i < v.len() {
                            let e = v.remove(i);
                            s.bytes = s.bytes.saturating_sub(e.bytes);
                            s.verify_bytes = s.verify_bytes.saturating_sub(e.verify_bytes);
                        }
                    }
                }
            } else {
                let block = rec.span.as_ref().is_some_and(|s| s.block.is_some());
                if let Some(f) = rec.place.and_then(|p| s.fruit.get_mut(&(rec.cs, p))) {
                    // (a page that ends in a block may end elsewhere at the
                    // next key, with nothing the block read changed)
                    if !(block && why == "Page") {
                        f.abandoned = f.seen_recorded;
                        f.lacks = rec.lacks;
                    }
                }
                if block {
                    // (an environment's blocks are as many different calls)
                    return;
                }
                if rec.place.is_none() {
                    let n = s.aborts.entry(rec.cs).or_default();
                    *n = (*n + 1).min(ABORT_BUDGET);
                }
                // (what the call read up to the refusal is its key: the same
                // reads take it to the same refusal)
                s.clock += 1;
                let now = s.clock;
                let k2hash = k2_hash_of(&rec.k2);
                let bytes = 4 * (rec.k1.len() + rec.k2.len()) + 64;
                let stretched = self.bm_stretched_at(&rec, None);
                let entry = Entry {
                    peaks: crate::stackpeak::NO_PEAKS,
                    doomed: true,
                    nested: rec.nested,
                    cap: Default::default(),
                    hash: key_hash(&rec.k1, &rec.ctx, &[], &[]),
                    k2hash,
                    k1: rec.k1,
                    ctx: rec.ctx,
                    k2: s
                        .store
                        .get(&rec.cs)
                        .and_then(|v| {
                            v.iter()
                                .find(|e| e.k2hash == k2hash && *e.k2 == rec.k2[..])
                                .map(|e| e.k2.clone())
                        })
                        .unwrap_or_else(|| rec.k2.into()),
                    k4: rec.k4,
                    k3: pools(|p| Pieces::new(rec.k3, &mut p.meanings)),
                    absent: rec.absent,
                    kr: rec.kr,
                    kb: rec.kb,
                    kc: rec.kc,
                    holes: rec.holes.iter().map(|h| (h.0, h.2.clone())).collect(),
                    frag: None,
                    aux: 0,
                    clear_save_tail: false,
                    prev_tail: None,
                    trailer: None,
                    commanded: rec.commanded,
                    voids: rec.voids,
                    line: (rec.line_read && rec.span.is_none()).then_some(self.line),
                    job: rec.job_read.then(|| self.bm_job_name()),
                    names: rec.names,
                    group: rec.group_read.then_some(rec.group0),
                    contrib: rec.built_page.then_some(rec.contrib_waits),
                    stretched,
                    lacks: rec.lacks,
                    fast: Pieces::default(),
                    new_cs: vec![],
                    last_link: None,
                    obj_refs: rec.obj_refs,
                    dests: rec.dests,
                    new_objs: 0,
                    obj_notes: vec![],
                    rs: Default::default(),
                    k3_marked: vec![],
                    font_glues: vec![],
                    rs_locs: vec![],
                    ops: vec![],
                    last_badness: None,
                    // (a span's lines read up to the refusal: the same
                    // lines take it there again)
                    span: rec.span.map(|sp| {
                        Box::new(SpanEntry {
                            block: None,
                            file: sp.file,
                            end: SpanEnd {
                                buf: vec![],
                                loc: 0,
                                limit: 0,
                                state: 0,
                                first: 0,
                                last: None,
                                max_buf: None,
                                max_buf0: 0,
                                line: 0,
                                journal: vec![],
                            },
                            graf: None,
                            pos: vec![],
                            lines: vec![],
                            copies: vec![],
                            toks: None,
                            files: None,
                            unopened: 0,
                            wrote: vec![],
                            params: vec![],
                            ended: false,
                            said: None,
                        })
                    }),
                    // (expanded for real: needs no room)
                    room: Room {
                        level: -1,
                        ..Room::default()
                    },
                    ends_graf: rec.ends_graf,
                    mag_set: rec.mag_set,
                    last_used: now,
                    hits: 0,
                    bytes,
                    verify_bytes: 0,
                };
                insert_entry(&mut s, rec.cs, entry);
            }
        });
        write_stats(false);
        fail_now();
    }

    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_abort(&mut self, r: i32) {
        match r {
            // `prepare_mag`: once `mag_set` is `\mag` it changes nothing
            // and says nothing (`Entry::mag_set`); else it sets `mag_set`,
            // which no operation logs, or reports an error
            1 => {
                let m = self.mag_set;
                if m > 0 && m <= 32768 && self.bm_eq(INT_BASE + k::mag_code).int() == m {
                    self.bm_with_rec(|r| r.mag_set = Some(m));
                } else {
                    // (the doomed entry holds only while `mag_set` is this:
                    // the same call once it is `\mag` can be recorded)
                    self.bm_with_rec(|r| r.mag_set = Some(m));
                    self.bm_abort("Mag");
                }
            }
            // `get_expand_font` found no font of this ratio in the font's
            // list (lane F-FONTKEY): `load_expand_font` makes one, which the
            // end's frame refuses anyway (`Fonts`), or finds the one another
            // font of the same name and size made (a font and its
            // `\pdfcopyfont` copy) and `copy_expand_params` hands it over to
            // this font: its back link, ratio and code tables, and both
            // fonts' lists. Those writes are in no operation log, so a replay
            // would skip them, and a later shipout writes the expanded font
            // with the PDF font of the font it is linked to.
            2 => self.bm_abort("FontLinks"),
            _ => self.bm_abort("Other"),
        }
    }

    fn bm_with_rec<R>(&self, f: impl FnOnce(&mut Rec) -> R) -> Option<R> {
        ST.with(|s| s.borrow_mut().rec.as_mut().map(f))
    }

    /// Log `o` in the recording, or give the recording up where its log,
    /// even shortened, would grow past [`MAX_LOG_BYTES`].
    fn bm_log(&mut self, o: Op) {
        if self.bm_with_rec(|r| r.log(o)) == Some(false) {
            self.bm_abort("Log");
        }
    }

    fn bm_set_seen(&mut self, p: i32, state: u32) {
        let f = &mut self.host.bm;
        f.seen[p as usize] = f.stamp + state;
    }

    /// The recording reads control sequence `p`'s meaning: in full, or only
    /// as a token (`token`, [`Meaning::Token`]). Its meaning is an input,
    /// part of K3, at the first such read before any assignment to `p`,
    /// and at the first after an `\endgroup` brought back what `p` held
    /// before the call (BOX-MEMO.md §17).
    fn bm_note_cs(&mut self, p: i32, token: bool) {
        if !Self::bm_is_cs(p) {
            return;
        }
        let f = &self.host.bm;
        let d = f.seen[p as usize].wrapping_sub(f.stamp);
        self.bm_note_cs_seen(p, token, d);
    }

    /// [`bm_note_cs`](Self::bm_note_cs) once `seen[p] - stamp` is `d`.
    fn bm_note_cs_seen(&mut self, p: i32, token: bool, d: u32) {
        if d == SEEN_READ || (token && (d == SEEN_TOKEN || d == SEEN_MACRO)) {
            return;
        }
        let w = self.bm_eq(p).hh();
        let (t, e) = (w.b0(), w.rh());
        if written(d) {
            if d == SEEN_COPY && !token {
                self.bm_note_copied(p, (t, e));
            }
            // the call's own value, unless it is the one from before
            let back = self.host.bm.pre.get(&p).is_some_and(|x| *x == (t, e));
            if !back {
                return;
            }
        }
        if token && !token_matters(t) {
            if written(d) {
                // what `p` held before the call is back (an `\\endgroup`),
                // but the call's own value is still saved in a group of it:
                // `p` stays [`SEEN_WRITTEN`], so a later read finds the
                // call's values as its own and the one from before by `pre`
                // (x-review on #2064: made [`SEEN_TOKEN`] here, a later
                // local write pushed the call's value to `pre`, and the full
                // read after the outer `\\endgroup` keyed nothing)
                self.bm_with_rec(|r| {
                    if r.k3_tokens.insert(p) {
                        r.k3.push((p, Meaning::Token));
                    }
                });
                return;
            }
            self.bm_set_seen(p, SEEN_TOKEN);
            self.bm_with_rec(|r| {
                r.k3_tokens.insert(p);
                r.k3.push((p, Meaning::Token));
            });
            return;
        }
        match self.bm_meaning(p) {
            Some(m) => {
                self.bm_set_seen(p, SEEN_READ);
                let marked = self.rs_marks_of(p);
                self.bm_with_rec(|r| {
                    r.k3_marked.extend(marked.map(|m| (p, m)));
                    r.k3.push((p, m));
                    // (a copy of it needs no more, whatever `p` holds then)
                    if r.sources.contains_key(&p) {
                        r.k3_copied.insert(p);
                    }
                });
            }
            None => self.bm_abort("SparseMeaning"),
        }
    }

    /// The recording asks of control sequence `p` only that it holds a macro
    /// ([`Meaning::AnyMacro`]); any other meaning is read in full.
    fn bm_note_any_macro(&mut self, p: i32) {
        if !Self::bm_is_cs(p) {
            return;
        }
        let w = self.bm_eq(p).hh();
        let word = (w.b0(), w.rh());
        if !any_macro(word.0, word.1) {
            return self.bm_note_cs(p, false);
        }
        let f = &self.host.bm;
        let d = f.seen[p as usize].wrapping_sub(f.stamp);
        if d == SEEN_READ || d == SEEN_MACRO {
            return;
        }
        if !written(d) {
            self.bm_set_seen(p, SEEN_MACRO);
        } else if f.pre.get(&p) != Some(&word) {
            return;
        }
        self.bm_with_rec(|r| {
            if r.k3_any.insert(p) {
                r.k3.push((p, Meaning::AnyMacro));
            }
        });
    }

    /// The recording reads in full `p`, which holds `word` since the call
    /// assigned it: where that is a copy a `\let` made of a macro from
    /// before the call, that macro's meaning is an input now.
    fn bm_note_copied(&mut self, p: i32, word: (i32, i32)) {
        let copies: Vec<(i32, Option<Held>)> = self
            .bm_with_rec(|r| {
                let held = r.copies_of.get(&copy_key(p, word.1)).into_iter().flatten();
                held.filter(|c| r.k3_copied.insert(**c))
                    .map(|c| (*c, r.sources.get(c).cloned().flatten()))
                    .collect()
            })
            .unwrap_or_default();
        for (src, held) in copies {
            // (not kept aside: `src` still holds it)
            let Some((m, marked)) = held.or_else(|| self.bm_held(src)) else {
                return self.bm_abort("SparseMeaning");
            };
            self.bm_with_rec(|r| {
                r.k3_marked.extend(marked.map(|m| (src, m)));
                r.k3.push((src, m));
            });
        }
    }

    /// What control sequence `src` holds, by value.
    fn bm_held(&self, src: i32) -> Option<Held> {
        Some((self.bm_meaning(src)?, self.rs_marks_of(src)))
    }

    /// The macros from before the call that a `\let` giving `word` copies
    /// from the control sequence just read (`bm_val`'s source); none when
    /// the key holds its meaning already, or it is the call's own.
    fn bm_let_copies(&mut self, word: (i32, i32)) -> Vec<i32> {
        let src = self.cur_cs;
        if src == 0 || !any_macro(word.0, word.1) || self.bm_info(word.1) == 0 {
            return vec![];
        }
        let w = self.bm_eq(src).hh();
        if (w.b0(), w.rh()) != word {
            return vec![];
        }
        let f = &self.host.bm;
        let d = f.seen[src as usize].wrapping_sub(f.stamp);
        if d == SEEN_READ {
            return vec![];
        }
        let first = !written(d);
        let before = first || f.pre.get(&src) == Some(&word);
        let mut copies: Vec<i32> = vec![];
        if d == SEEN_COPY {
            copies = self
                .bm_with_rec(|r| r.copies_of.get(&copy_key(src, word.1)).cloned())
                .flatten()
                .unwrap_or_default();
        }
        if before {
            // Its meaning is kept when the call first assigns `src`
            // (`bm_note_cs_write`). Assigned already, and back since (an
            // `\endgroup`): now, before it is assigned again.
            let known = self.bm_with_rec(|r| {
                let known = r.sources.contains_key(&src);
                if !known {
                    r.sources.insert(src, None);
                }
                known || first
            });
            if known == Some(false) {
                self.bm_keep_source(src);
            }
            copies.push(src);
        }
        copies
    }

    /// Keep what `src`, of [`Rec::sources`], held at the call, and holds
    /// still.
    #[cold]
    fn bm_keep_source(&mut self, src: i32) {
        match self.bm_held(src) {
            Some(h) => {
                self.bm_with_rec(|r| r.sources.insert(src, Some(h)));
            }
            None => self.bm_abort("SparseMeaning"),
        }
    }

    /// The recording assigns control sequence `p` (`flashtex_bm_def`, before
    /// the change). If nothing read its meaning yet, what it holds is not an
    /// input: the replay's `eq_define` & co. treat whatever is there as the
    /// normal path did (BOX-MEMO.md §17).
    ///
    /// `fin`: the assignment is global or at the call's own level. Then
    /// what `p` held before the call never comes back inside it (no group
    /// of the call saved it: `unsave` at the call's own groups restores the
    /// call's values, and keeps a global one), so no later read keys it.
    /// Without this, a later local `\def` whose token list landed where the
    /// overwritten one was freed (the free list hands back the node it was
    /// just given) looked like that value come back and keyed the call's
    /// own meaning: `\@ifnextchar`'s `\reserved@b` in beamer's
    /// `\usebeamercolor`, a miss at every offer.
    fn bm_note_cs_write(&mut self, p: i32, fin: bool) {
        let w = self.bm_eq(p).hh();
        let f = &mut self.host.bm;
        let st = f.stamp;
        let d = f.seen[p as usize].wrapping_sub(st);
        if d == SEEN_READ {
            return;
        }
        if !written(d) {
            f.written_first += 1;
            // (what a `\let` copied from it, if one did, before it goes)
            if self.bm_with_rec(|r| matches!(r.sources.get(&p), Some(None))) == Some(true) {
                self.bm_keep_source(p);
            }
        }
        let f = &mut self.host.bm;
        if fin {
            f.seen[p as usize] = st + SEEN_WRITTEN;
            f.pre.remove(&p);
        } else if !written(d) {
            f.seen[p as usize] = st + SEEN_WRITTEN;
            f.pre.insert(p, (w.b0(), w.rh()));
        }
    }

    /// `get_next` popped a used-up token list, during a recording. When it
    /// was the last of the call's levels and `big_switch`'s own
    /// `get_x_token` popped it -- `bm_at_switch`, no `expand` in progress,
    /// no macro's parameters being scanned -- the call is over: the token
    /// `get_next` reads next is the first after it, which the next command
    /// reads as it would after a replay. The recording ends here, before
    /// that token is read (`bm_finish`'s checks as at `big_switch`).
    ///
    /// Without this, a body whose last tokens only expand (LaTeX's `\end`:
    /// `\if@endpe ... \fi`, the `env/.../after` hook, `\if@ignore ...
    /// \fi` after its last `\endgroup`) was used up inside that
    /// `get_x_token`, not at `big_switch`, and the read of the next token
    /// abandoned it (`Level`): every frame on Infinite Descent (ntheorem's
    /// `*@framecommand`, a TikZ picture ending in `\end{tikzpicture}`),
    /// about a third of an edited page's instructions there (lane
    /// EDITED-PAGE). A read past the call anywhere else -- a primitive's
    /// look-ahead, a macro's parameters, an expansion's scan -- still
    /// abandons it, here: `get_next` goes on to read the token after the
    /// call. `flashtex_bm_next`'s level test alone missed one that came
    /// from a parameter of the macro the call is in (`\\let#1= ` as the
    /// body's end, called as `\\measure\\x#1`, expl3's `\\cs_set_eq:NN`): its
    /// `out_param` pushes the argument's list at the body's old level, and
    /// the recording took the value `\let` read there as its own (lane
    /// AUDIT-MATH).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_popped(&mut self) {
        let Some((base, span, level)) = self.bm_with_rec(|r| {
            let span = r.span.as_ref().map(|s| (s.level(), s.ended.is_some()));
            (r.base, span, r.start.cur_level)
        }) else {
            return;
        };
        // A span reads its file level F below `base` and ends at its
        // environment's end (§19): where `big_switch`'s own `get_x_token`
        // pops the last level above F with the call's group level back, as
        // `flashtex_bm_switch` would find it at the next command. Ended
        // only there, a picture followed by a macro on its line
        // (`\end{tikzpicture}\end{center}`) read on into that macro's
        // expansion, whose `\par` refused it (§19.14).
        if let Some((f, ended)) = span {
            if self.input_ptr == f
                && self.cur_level == level
                && self.bm_at_switch
                && self.expand_depth_count == 0
                && self.scanner_status == k::normal
            {
                self.bm_finish(None);
            } else if ended && self.input_ptr <= f {
                // (the next token is not the span's: F had no more, §25)
                self.bm_abort("SpanFile");
            }
            return;
        }
        if self.input_ptr < base {
            if self.bm_at_switch && self.expand_depth_count == 0 && self.scanner_status == k::normal
            {
                self.bm_finish(None);
            } else {
                self.bm_abort("Level");
            }
        }
    }

    /// `back_input` or `macro_call` is about to end the used-up token
    /// list `cur_input` (tex.web §325, §390: "conserve stack space"),
    /// during a recording. A span's token-list level F ended so is gone
    /// for good: the level a later `begin_token_list` makes at its place
    /// may be another call of the same macro, with the same body and
    /// `param_start` but other arguments, which `bm_finish` could not tell
    /// from F (§19.10). So what the span read of F, all it had left, is
    /// taken here, and the span goes on without it (§25): a macro whose
    /// body ends with the picture (`\\newcommand\\plot[4]{..\\end{tikzpicture}}`)
    /// loses its level where `\\end` reads its argument. (`get_next`'s own
    /// pop is `flashtex_bm_popped`'s, and `bm_finish` finds F gone.)
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_list_ended(&mut self) {
        let Some((f, level)) = self
            .bm_with_rec(|r| r.span.as_ref().map(|s| (s.f, s.level())))
            .flatten()
        else {
            return;
        };
        if self.input_ptr > level {
            return;
        }
        if level < f || !self.bm_may_end(self.input_ptr - 1) {
            return self.bm_abort("SpanFile");
        }
        let read = self.bm_with_rec(|r| {
            let s = r.span.as_ref()?;
            (s.toks.is_some() && s.block.is_none()).then(|| self.bm_span_toks(s))
        });
        match read.flatten() {
            Some(Ok(read)) => {
                self.bm_with_rec(|r| {
                    r.base = f;
                    if let Some(s) = r.span.as_mut() {
                        s.ended = Some(read);
                    }
                });
                self.host.bm.base = f;
            }
            Some(Err(w)) => self.bm_abort(w),
            None => self.bm_abort("SpanFile"),
        }
    }

    /// Whether TeX, having ended the level above input level `f`, goes on at
    /// `f` with its fields for SyncTeX unchanged: `f` is not a used-up token
    /// list too, which "conserve stack space" would end next.
    fn bm_may_end(&self, f: i32) -> bool {
        if f < 1 {
            return false;
        }
        let (l, c) = (self.input_stack[f as usize], self.cur_input);
        !(l.state_field == TOKEN_LIST && l.loc_field == 0)
            && l.synctex_tag_field == c.synctex_tag_field
            && l.synctex_node_tag_field == c.synctex_node_tag_field
    }

    /// The end of `get_next`, during a recording.
    ///
    /// Most tokens a recording reads change nothing here: a character or a
    /// control sequence whose meaning the key already holds
    /// ([`SEEN_READ`]), from a token list at the body's level or above.
    /// That test is made in place (9 of 10 tokens, a first key at a
    /// picture); every other token takes [`Self::bm_next_slow`], which makes
    /// it again. It answers "nothing to do" only where `bm_next_slow` would:
    /// `input_ptr >= base` and a token list (no `Level`, no `File`), and
    /// either no control sequence or one that is not a mark whose `seen` is
    /// the recording's stamp (`d == SEEN_READ`; a location that is not a
    /// control sequence has no such `seen`, and `bm_next_slow` returns for
    /// it too).
    #[inline(always)]
    pub fn flashtex_bm_next(&mut self) {
        let p = self.cur_cs;
        let f = &self.host.bm;
        if self.input_ptr >= f.base
            && self.cur_input.state_field == TOKEN_LIST
            && (p == 0
                || (self.cur_cmd != k::top_bot_mark && f.seen.get(p as usize) == Some(&f.stamp)))
        {
            return;
        }
        self.bm_next_slow();
    }

    /// Token `t`, next in the current token list, is one that
    /// [`Self::flashtex_bm_next`] would let pass with nothing to do once
    /// `get_next` had read it (`cur_cs` its control sequence or 0,
    /// `cur_cmd` its `eq_type`, the token list still the current level):
    /// changes/throughput.ch's loops that read a token list's tokens in
    /// place ([5] [6] [7]) read it so during a recording too, and give
    /// every other token to `get_next` (changes/boxmemo.ch; [5] and [7]
    /// run a copy of their loop during a recording, so that the one
    /// outside it is as it was). All three look only at the token
    /// (`matching`, `intr_weak`), so a control sequence the key holds as a
    /// token ([`SEEN_TOKEN`], [`SEEN_MACRO`]) passes as one it holds in
    /// full does.
    #[inline(always)]
    pub fn flashtex_bm_quiet(&self, t: i32) -> bool {
        let f = &self.host.bm;
        self.input_ptr >= f.base
            && (t < k::cs_token_flag || {
                let p = t - k::cs_token_flag;
                (f.seen.get(p as usize)).is_some_and(|&s| {
                    let d = s.wrapping_sub(f.stamp);
                    d == SEEN_READ || d == SEEN_TOKEN || d == SEEN_MACRO
                }) && self.bm_eq(p).hh_b0() != k::top_bot_mark
            })
    }

    /// [`Self::flashtex_bm_next`] for a token that may change something.
    #[cold]
    #[inline(never)]
    fn bm_next_slow(&mut self) {
        let p = self.cur_cs;
        // the body's level, the span's file level, and what the recording
        // did with `p`
        let f = &self.host.bm;
        let d = if Self::bm_is_cs(p) {
            f.seen[p as usize].wrapping_sub(f.stamp)
        } else {
            SEEN_READ
        };
        let (base, span_f) = (f.base, f.span_f);
        if self.input_ptr < base {
            // a span reads its file level (§19): its lines are the key's
            if self.input_ptr != span_f
                || (self.cur_input.state_field == TOKEN_LIST) != SPAN_TOKS.with(|t| t.get())
            {
                return self.bm_abort("Level");
            }
        } else if self.cur_input.state_field != TOKEN_LIST
            // (a line `\\read` takes from the call's own file,
            // `flashtex_bm_read_ln`; or `\scantokens`)
            && !matches!(self.cur_input.name_field, 1..=16 | 18)
        {
            return self.bm_abort("File");
        }
        if p != 0 {
            if self.cur_cmd == k::top_bot_mark {
                return self.bm_abort("Mark");
            }
            if d == SEEN_READ {
                return;
            }
            // `\noexpand`'s token, as it is taken and as it comes back
            // (`dont_expand`, tex.web §358), and what a `\let` copies
            if self.bm_weak || (self.cur_cmd == k::relax && self.cur_chr == k::no_expand_flag) {
                return self.bm_note_any_macro(p);
            }
            // `get_next`'s callers that look only at the token: those that
            // set `intr_weak` (changes/intrinsics.ch: `get_r_token`, and
            // `scan_toks` reading a parameter text or a body it does not
            // expand), `macro_call` matching an argument, `pass_text`
            let token = self.intr_weak
                || self.scanner_status == k::matching
                || self.scanner_status == k::skipping;
            self.bm_note_cs_seen(p, token, d);
        }
    }

    /// `\csname` and `\ifcsname` looked `p` up, or a math character of
    /// math code `"8000` stands for active character `p` (tex.web §1152,
    /// which reads its meaning without `get_next`).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_read(&mut self, p: i32) {
        // a name not found is noted by `flashtex_bm_id`; the names ask only
        // whether `p` is defined
        if p < k::single_base {
            self.bm_note_cs(p, false);
        } else if p != UNDEFINED_CS {
            self.bm_note_any_macro(p);
        }
    }

    /// `id_lookup` looked `buffer[j..j+l)` up and returns `p`.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_id(&mut self, j: i32, l: i32, p: i32) {
        if p != UNDEFINED_CS {
            // the name leads to `p` (part of the key), and `p`'s meaning;
            // not for a name the call entered itself (`Op::NewCs`: an offer
            // checks that it is absent and lands at `p`)
            let new = self.bm_with_rec(|r| !r.created.contains(&p) && !r.k3_names.contains(&p));
            if new == Some(true) {
                let name: List = (j..j + l).map(|i| self.buffer[i as usize]).collect();
                self.bm_with_rec(|r| {
                    r.k3.push((p, Meaning::Name(name)));
                    r.k3_names.insert(p);
                });
            }
            // (the look-up tells only whether it is defined: its callers that
            // go on to use the meaning read it, `flashtex_bm_next`)
            return self.bm_note_any_macro(p);
        }
        let name: Vec<i32> = (j..j + l).map(|i| self.buffer[i as usize]).collect();
        self.bm_with_rec(|r| {
            if !r.absent.iter().any(|n| n.name == name) {
                r.absent.push(Absent::new(name));
            }
        });
    }

    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_group(&mut self, c: i32) {
        let level = self.cur_level;
        let logged = self.bm_with_rec(|r| {
            // (`new_save_level` tests `cur_level` before it raises it)
            r.peak_level = r.peak_level.max(level - r.start.cur_level);
            r.box_stack.push(r.boxes.clone());
            r.log(Op::Begin(c))
        });
        if logged == Some(false) {
            self.bm_abort("Log");
        }
    }

    /// The box registers the `unsave` about to run puts back (tex.web §282,
    /// e-TeX's `sa_restore`): those the group saved, unless their value is
    /// now a global one ("retaining").
    fn bm_restored_boxes(&self) -> Vec<i32> {
        let mut v = vec![];
        let mut j = self.save_ptr - 1;
        while j >= 0 {
            let w = self.save_stack[j as usize].hh();
            let t = w.b0();
            if t == k::level_boundary {
                break;
            }
            let p = w.rh();
            if (t == k::restore_old_value || t == k::restore_zero)
                && (BOX_BASE..BOX_BASE + 256).contains(&p)
                && self.bm_eq(p).hh().b1() != k::level_one
            {
                v.push(p - BOX_BASE);
            }
            j -= if t == k::restore_old_value { 2 } else { 1 };
        }
        if self.sa_level == self.cur_level {
            let mut c = self.sa_chain;
            while c != 0 {
                let q = self.mem[(c + 1) as usize].hh().lh();
                let h = self.mem[q as usize].hh();
                if h.b0() / 16 == BOX_VAL && h.b1() != k::level_one {
                    v.push(self.bm_sa_number(q));
                }
                c = self.bm_link(c);
            }
        }
        v
    }

    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_unsave(&mut self) {
        let level = self.bm_with_rec(|r| r.start.cur_level).unwrap_or(0);
        if self.cur_level <= level {
            return self.bm_abort("Group");
        }
        // A register the group saved gets back the box it held where the
        // group began, which is the call's own only if it was then: a box
        // the call made in the group and read after it would otherwise be
        // taken for the call's, and the register's box of before the call
        // read unkeyed.
        let restored = self.bm_restored_boxes();
        let logged = self.bm_with_rec(|r| {
            let before = r.box_stack.pop().unwrap_or_default();
            for n in restored {
                r.boxes.retain(|&(m, _)| m != n);
                r.boxes.extend(before.iter().filter(|&&(m, _)| m == n));
            }
            r.log(Op::End)
        });
        if logged == Some(false) {
            self.bm_abort("Log");
        }
    }

    /// `save_for_after(t)` (`\\aftergroup`), during a recording: a token
    /// saved at the call's own level outlives the call (it is inserted when
    /// the caller's group ends: xcolor's `\\set@color` saves
    /// `\\reset@color`), an effect the replay's `save_for_after` makes
    /// again, in its place among the save-stack entries (§18.3). One saved
    /// in a group of the call is inserted at that group's end, inside it.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_after(&mut self, t: i32) {
        let level = self.bm_with_rec(|r| r.start.cur_level).unwrap_or(0);
        if self.cur_level == level {
            self.bm_log(Op::AfterGroup(t));
        }
    }

    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_pop_cond(&mut self) {
        let c = self.bm_with_rec(|r| r.start.cond.0).unwrap_or(-1);
        if self.cond_ptr == c {
            self.bm_abort("Cond");
        }
    }

    /// The value assignment `(t, e)` stores, kept by value.
    fn bm_val(&mut self, p: i32, t: i32, e: i32) -> Result<Val, &'static str> {
        // (a replay inside the recording: the operation's own, §23)
        if let Some(v) = self.host.bm.nest_val.take() {
            return Ok(v);
        }
        if t == GLUE_REF {
            if e <= LO_MEM_STAT_MAX {
                return Ok(Val::StaticGlue(e));
            }
            if self.bm_link(e) != 0 {
                let mut src = self.bm_glue_source(e);
                // `\skip49=\lastskip` (beamer's `\reset@color`): the last
                // glue of the current list, which is a list the call made
                // (`flashtex_bm_internal` refuses the call's outer one), so
                // only the call's own nodes share the specification. Made
                // fresh by the replay, it is shared as the normal path
                // shares it from then on: a node the call's output keeps
                // takes it from the register (`boxfrag`'s `Spec::Eqtb`) or
                // as its own.
                if src.is_none() && self.cur_cmd == k::last_item && self.cur_chr == GLUE_VAL {
                    src = Some(Val::FreshGlue(self.bm_glue_fields(e)));
                }
                if src.is_none() && debug() {
                    eprintln!(
                        "boxmemo: {} gets a shared glue specification ({e}, {} more references) of no single register",
                        self.bm_loc_name(p),
                        self.bm_link(e)
                    );
                }
                return src.ok_or("SharedGlue");
            }
            return Ok(Val::FreshGlue(self.bm_glue_fields(e)));
        }
        if t == SHAPE_REF {
            if (ETEX_PEN_BASE..ETEX_PENS).contains(&p) {
                return Err("PenaltyShape");
            }
            return match self.bm_shape_words(e) {
                Some(w) if !w.is_empty() => Ok(Val::FreshShape(w.into())),
                Some(_) => Ok(Val::Plain(0)),
                None => Err("LongShape"),
            };
        }
        if (CALL..=LONG_OUTER_CALL).contains(&t) && e != 0 {
            if self.bm_info(e) == 0 {
                return match self.bm_list(self.bm_link(e)) {
                    Some(l) => Ok(Val::FreshList(l)),
                    None => Err("LongList"),
                };
            }
            let src = self.cur_cs;
            if src != 0 {
                let w = self.bm_eq(src).hh();
                if w.b0() == t && w.rh() == e {
                    return Ok(Val::LetCs(src));
                }
            }
            return Err("SharedList");
        }
        if (t == REGISTER || t == TOKS_REGISTER) && e > LO_MEM_STAT_MAX {
            // `\let` of a sparse register's `\countdef` (and kin): shares
            // the element, as `\let` does (`add_sa_ref`)
            let src = self.cur_cs;
            if src != 0 {
                let w = self.bm_eq(src).hh();
                if w.b0() == t && w.rh() == e {
                    return Ok(Val::LetCs(src));
                }
            }
            return Err("SparseRef");
        }
        Ok(Val::Plain(e))
    }

    /// A shared glue specification `e` being assigned: the one register
    /// that holds it (the one `scan_glue` just read, which took a reference
    /// to it), or `None` when it is not exactly one.
    fn bm_glue_source(&self, e: i32) -> Option<Val> {
        // The register `scan_glue` just read is still the current token's
        // (`\skipdef`'d: `assign_glue` with its location; e-TeX's sparse one:
        // `register` with its element).
        let (c, chr) = (self.cur_cmd, self.cur_chr);
        if (c == k::assign_glue || c == k::assign_mu_glue)
            && (GLUE_BASE..LOCAL_BASE).contains(&chr)
            && self.bm_eq(chr).hh().rh() == e
        {
            return Some(Val::GlueFrom(chr, 0));
        }
        if c == REGISTER && chr > LO_MEM_STAT_MAX && self.bm_link(chr + 1) == e {
            let t = self.mem[chr as usize].hh().b0() / 16;
            if t == GLUE_VAL || t == MU_VAL {
                return Some(Val::GlueFrom(-t, self.bm_sa_number(chr)));
            }
        }
        let mut found: Vec<Val> = vec![];
        for p in GLUE_BASE..LOCAL_BASE {
            if self.bm_eq(p).hh().rh() == e {
                found.push(Val::GlueFrom(p, 0));
            }
        }
        for t in [GLUE_VAL, MU_VAL] {
            self.bm_sa_walk(t, &mut |n, q| {
                if self.bm_link(q + 1) == e {
                    found.push(Val::GlueFrom(-t, n));
                }
            });
        }
        if found.is_empty() {
            for f in self.fonts_made() {
                if self.font_glue[f as usize] == e {
                    found.push(Val::GlueFrom(0, f));
                }
            }
        }
        if found.len() > 1 {
            // (several registers hold it, as `\z@skip` and another after an
            // assignment between them: the one the recording read is the
            // source `scan_glue` took it from, as it is in LaTeX's
            // `\parskip\z@skip\relax`, where the current token is past it)
            let read: Vec<RegId> = self
                .bm_with_rec(|r| r.kr.iter().map(|x| x.0).collect())
                .unwrap_or_default();
            found.retain(|v| match v {
                Val::GlueFrom(p, 0) if *p > 0 => read.contains(&RegId::Eqtb(*p)),
                Val::GlueFrom(t, n) if *t < 0 => read.contains(&RegId::Sa(-*t, *n)),
                _ => false,
            });
        }
        if found.len() == 1 {
            found.pop()
        } else {
            None
        }
    }

    /// `eq_define` (0), `eq_word_define` (1), `geq_define` (2),
    /// `geq_word_define` (3), before they change `eqtb[p]`.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_def(&mut self, p: i32, t: i32, e: i32, kind: i32) {
        let level = self.bm_with_rec(|r| r.start.cur_level).unwrap_or(0);
        let global = kind >= 2;
        // A local assignment at the call's own level outlives the call (to
        // the end of the group it was called in): an effect like a global
        // one, which the replay's `eq_define` at the same level makes again
        // with the same save-stack entry (LaTeX's `\begin` defines
        // `\reserved@a` before its `\begingroup`). A box assigned there is
        // logged by its node, taken by value when the call ends (§16).
        let outer = !global && self.cur_level == level;
        if outer && (BOX_BASE..BOX_BASE + 256).contains(&p) {
            if t != BOX_REF {
                return self.bm_abort("OuterBox");
            }
            self.bm_with_rec(|r| r.boxes.insert((p - BOX_BASE, e)));
            if !self.bm_rec_on {
                return;
            }
            let v = if e == 0 {
                Val::Plain(0)
            } else {
                Val::BoxNode(e)
            };
            self.bm_log(Op::Def { p, t, v, kind });
            return;
        }
        if (BOX_BASE..BOX_BASE + 256).contains(&p) {
            // A box made inside the call stays inside it (its local
            // assignments are undone by its groups). What a global one
            // leaves is seen at the end (`Rec::gboxes`): void (TikZ's
            // `\tikz@figbox`), or a span's box, kept by value.
            if global {
                // (a copy made before it is made again from the box after
                // the void: refused, as a BoxDim after a copy is)
                if self
                    .bm_with_rec(|r| r.copies.iter().any(|c| c.0 == p - BOX_BASE))
                    .unwrap_or(false)
                {
                    return self.bm_abort("BoxContent");
                }
                self.bm_with_rec(|r| {
                    if !r.gboxes.contains(&(p - BOX_BASE)) {
                        r.gboxes.push(p - BOX_BASE)
                    }
                });
            }
            self.bm_with_rec(|r| r.boxes.insert((p - BOX_BASE, e)));
            return;
        }
        if t == BOX_REF {
            return self.bm_abort("BoxRef");
        }
        // The old value of what an assignment overwrites is not an input:
        // the replay's own `eq_define` & co. treat whatever is there as the
        // normal path did. A control sequence's is kept aside, and a later
        // read that finds it again (brought back by an `\endgroup`) keys it
        // then (`bm_note_cs`, BOX-MEMO.md §17). So is a register's
        // (`bm_note_reg_write`); after a global assignment, or one at the
        // call's level, later reads find the call's own value.
        if Self::bm_is_cs(p) {
            let copies = self.bm_let_copies((t, e));
            self.bm_note_cs_write(p, global || outer);
            if !copies.is_empty() {
                // (a later read of `p` must come to `bm_note_cs_seen`)
                self.bm_set_seen(p, SEEN_COPY);
                self.bm_with_rec(|r| {
                    // (each once: two names copied to each other in turn
                    // would double the list each time; what a source held
                    // at the call is one meaning. A copy that is gone stays
                    // here: a list of the call's own made where that one
                    // was freed only keys more than it must)
                    let held = r.copies_of.entry(copy_key(p, e)).or_default();
                    for c in copies {
                        if !held.contains(&c) {
                            held.push(c);
                        }
                    }
                });
            }
        } else if global || outer {
            if Self::bm_is_register(p) {
                self.bm_with_rec(|r| r.gwritten.insert(RegId::Eqtb(p).key()));
            }
        } else if Self::bm_is_register(p) {
            self.bm_note_reg_write(RegId::Eqtb(p));
        }
        if !self.bm_rec_on {
            return;
        }
        let v = if kind == 1 || kind == 3 {
            Val::Word(e)
        } else {
            match self.bm_val(p, t, e) {
                Ok(v) => v,
                Err(w) => return self.bm_abort(w),
            }
        };
        self.bm_log(Op::Def { p, t, v, kind });
    }

    /// e-TeX's `sa_def` (0), `sa_w_def` (1), `gsa_def` (2), `gsa_w_def` (3).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_sa_def(&mut self, p: i32, e: i32, kind: i32) {
        let level = self.bm_with_rec(|r| r.start.cur_level).unwrap_or(0);
        let global = kind >= 2;
        let outer = !global && self.cur_level == level;
        let t = self.mem[p as usize].hh().b0() / 16;
        let n = if t <= DIMEN_VAL {
            self.bm_link(p + 1)
        } else {
            self.bm_sa_number(p)
        };
        if t == BOX_VAL {
            if outer {
                return self.bm_abort("OuterBox");
            }
            if global {
                // (a copy made before it is made again from the box after
                // the void: refused, as a BoxDim after a copy is)
                if self
                    .bm_with_rec(|r| r.copies.iter().any(|c| c.0 == n))
                    .unwrap_or(false)
                {
                    return self.bm_abort("BoxContent");
                }
                self.bm_with_rec(|r| {
                    if !r.gboxes.contains(&n) {
                        r.gboxes.push(n)
                    }
                });
            }
            self.bm_with_rec(|r| r.boxes.insert((n, e)));
            return;
        }
        if global || outer {
            self.bm_with_rec(|r| r.gwritten.insert(RegId::Sa(t, n).key()));
        } else {
            self.bm_note_reg_write(RegId::Sa(t, n));
        }
        let v = if kind == 1 || kind == 3 {
            Val::Word(e)
        } else {
            let ty = if t == TOK_VAL { CALL } else { GLUE_REF };
            match self.bm_val(0, ty, e) {
                Ok(v) => v,
                Err(w) => return self.bm_abort(w),
            }
        };
        self.bm_log(Op::Sa { t, n, v, kind });
    }

    /// `fetch_box`: box register `n` is read. One the call wrote is its
    /// own; one it did not is part of the key: that it is void (LaTeX's
    /// `\voidb@x`), else what its use reads (`flashtex_bm_box_use`, which
    /// abandons the recording where the key cannot hold that).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_box(&mut self, n: i32) {
        let pending = self
            .bm_with_rec(|r| r.pending_box.is_some() || r.pending_own.is_some())
            .unwrap_or(false);
        if pending {
            // the previous fetch was not a dimension, a test or a move: the
            // box's contents were read (`\copy`, `\unhbox`, `\vsplit`, ...)
            return self.bm_abort("BoxContent");
        }
        let p = self.bm_box_value(n);
        let written = self
            .bm_with_rec(|r| r.boxes.contains(&(n, p)))
            .unwrap_or(false);
        if written {
            let holes: Vec<i32> = self
                .bm_with_rec(|r| r.holes.iter().map(|h| h.1).collect())
                .unwrap_or_default();
            let p = self.bm_box_value(n);
            if !holes.is_empty() && p != 0 {
                // (`\\setbox2\\box9` makes the hole itself the register's box)
                let own = if holes.contains(&p) {
                    Some((n, true))
                } else if self.bm_holds_hole(p, &holes) {
                    Some((n, false))
                } else {
                    None
                };
                if own.is_some() {
                    self.bm_with_rec(|r| r.pending_own = own);
                }
            }
            return;
        }
        if p == 0 {
            self.bm_with_rec(|r| {
                if !r.voids.contains(&n) {
                    r.voids.push(n);
                }
            });
            return;
        }
        self.bm_with_rec(|r| r.pending_box = Some((n, p)));
    }

    /// `free_node` frees a node of a box's size at `p` during a recording,
    /// by whatever path: `flush_node_list`, `\\unhbox` and `\\unvbox`
    /// (`unpackage`, which moves the list out first), the math routines'
    /// `rebox` and `make_op`, `vsplit` (which a recording refuses). A hole
    /// or a copy freed leaves its address to the next node of its size: a
    /// box the call then makes there would be taken for it at the end, and
    /// a replay would splice the register's box, or a copy of it, in its
    /// place (lane DRAFTS-BM2; BOX-MEMO.md §19.6).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_free_box(&mut self, p: i32) {
        let hole = self
            .bm_with_rec(|r| r.holes.iter().any(|h| h.1 == p))
            .unwrap_or(false);
        if hole {
            return self.bm_abort("HoleFreed");
        }
        // A span's copy of a foreign box freed (pgfplots measures a label
        // with amsmath's strut copied in it, and drops it): the replay has
        // nothing to make again, and its address is the next box's of its
        // size, which would be taken for the copy (§19.6).
        self.bm_with_rec(|r| r.copies.retain(|c| c.1 != p));
    }

    /// `copy_node_list` made `c`, a `\copy` of box register `n`, during a
    /// recording: of a foreign one a span copies, kept (§19.6).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_copied(&mut self, n: i32, c: i32) {
        self.bm_with_rec(|r| {
            if r.copying.take() == Some(n) {
                r.copies.push((n, c));
            }
        });
    }

    /// `alter_box_dimen` scanned the value `v` for word `c` of a box node,
    /// during a recording: of a foreign register's box (`r.alter`), an
    /// operation (§19.6).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_box_dimen(&mut self, c: i32, v: i32) {
        let logged = self.bm_with_rec(|r| match r.alter.take() {
            Some(n) => r.log(Op::BoxDim { n, c, v }),
            None => true,
        });
        if logged == Some(false) {
            self.bm_abort("Log");
        }
    }

    /// The box register a recording just fetched is used: `k` 1 for a
    /// dimension (`\wd` & co.), 2 for a test (`\ifvoid`, `\ifhbox`), 3 for a
    /// move (`\box`, which voids the register), 4 a copy, 5 a dimension
    /// assigned, 6 a move of its list (`\unhbox`, `\unvbox`, which void it
    /// too), 7 a copy of its list (`\unhcopy`, `\unvcopy`).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_box_use(&mut self, n: i32, k: i32) {
        // (a register the call wrote, holding a hole: a move takes the hole
        // node along, its contents unread)
        if let Some(Some((m, is_hole))) = self.bm_with_rec(|r| r.pending_own.take()) {
            if m != n || k == 4 || k == 7 || (is_hole && (k == 5 || k == 6)) {
                // (`\\unhbox` of the hole itself moves its list into the
                // output, and `\\copy` copies the hole: the contents, which
                // the key does not hold; a dimension assigned to the hole
                // itself changes it. One assigned to a box the call made
                // around it changes only that box, whose node the recorded
                // output holds as it is at the end: pgf's
                // `\\pgfsys@hboxsynced` gives the box around every node's
                // text no size)
                self.bm_abort("BoxContent");
            } else if k == 3 && self.cur_list.mode_field.abs() == k::mmode {
                // (into a formula: as for a foreign box, below)
                self.bm_abort("MathHole");
            }
            return;
        }
        let Some(Some((m, p))) = self.bm_with_rec(|r| r.pending_box.take()) else {
            return;
        };
        // a foreign box's list moved into the call's output is its contents,
        // which the key does not hold
        if m != n || k == 6 {
            return self.bm_abort("BoxContent");
        }
        // A box moved into a formula becomes a noad's `sub_box`, and
        // `mlist_to_hlist` reads more of it than the key holds: `clean_box`
        // takes it as it is and "simplifies a trivial box" by its list (a
        // character and a kern: the kern is freed, tex.web §721), and
        // `make_scripts` and `make_op` change its width and shift (§756,
        // §750); `rebox` frees it
        if k == 3 && self.cur_list.mode_field.abs() == k::mmode {
            return self.bm_abort("MathHole");
        }
        if k == 5 {
            // `\ht n=..` & co. on a box the call did not make: a span keys
            // the box as it is now and replays the assignment
            // (`Op::BoxDim`, §19.6)
            if !self.bm_with_rec(|r| r.span.is_some()).unwrap_or(false) {
                return self.bm_abort("BoxContent");
            }
            // (a copy made before it is made again from the box after it)
            if self
                .bm_with_rec(|r| r.copies.iter().any(|c| c.0 == n))
                .unwrap_or(false)
            {
                return self.bm_abort("BoxContent");
            }
            let key = self.bm_box_key(p);
            self.bm_with_rec(|r| {
                if !r.kb.iter().any(|(x, _)| *x == n) {
                    r.kb.push((n, key));
                }
                r.alter = Some(n);
            });
            return;
        }
        if k == 7 {
            // `\unhcopy` or `\unvcopy` of one (LaTeX's `\strut`): keyed
            // the same way, its list then by value in the output, with the
            // SyncTeX fields it has in the box
            let Some((f, here)) = self
                .bm_with_rec(|r| r.span.as_ref().map(|s| (s.level(), s.here)))
                .flatten()
            else {
                return self.bm_abort("BoxContent");
            };
            let mut key = match self.bm_box_contents(p, here) {
                Ok(key) => key,
                Err(w) => return self.bm_abort(w),
            };
            key.2 = self.bm_box_sync(p, self.bm_level_tag(f));
            self.bm_with_rec(|r| {
                for &(t, _) in key.2.iter().filter(|x| x.0 != OWN_TAG) {
                    if !r.tags.contains(&t) {
                        r.tags.push(t);
                    }
                }
                match r.kc.iter_mut().find(|x| x.0 == n) {
                    Some(old) => old.1 .2 = key.2,
                    None => r.kc.push((n, key)),
                }
            });
            return;
        }
        if k == 4 {
            // `\copy` of a box the call did not make: a span keys the box
            // by its contents (amsmath's `\Mathstrut@` copies
            // `\Mathstrutbox@` into every pgfplots label, §19.6)
            if !self.bm_with_rec(|r| r.span.is_some()).unwrap_or(false) {
                return self.bm_abort("BoxContent");
            }
            self.bm_with_rec(|r| r.copying = Some(n));
            let known = self
                .bm_with_rec(|r| r.kc.iter().any(|(x, _)| *x == n))
                .unwrap_or(false);
            if known {
                return;
            }
            let here = self.bm_with_rec(|r| r.span.as_ref().map(|s| s.here));
            let here = here
                .flatten()
                .unwrap_or(crate::displaylist::SidePos::Raw(0));
            let key = match self.bm_box_contents(p, here) {
                Ok(key) => key,
                Err(w) => return self.bm_abort(w),
            };
            self.bm_with_rec(|r| r.kc.push((n, key)));
            return;
        }
        let key = self.bm_box_key(p);
        self.bm_with_rec(|r| {
            if k == 3 {
                r.holes.push((n, p, key));
                // void now, and the call's own from here on
                r.boxes.insert((n, 0));
            } else if !r.kb.iter().any(|(x, _)| *x == n) {
                r.kb.push((n, key));
            }
        });
    }

    /// Whether box `p` holds one of `holes` anywhere in its lists (the
    /// lists `boxfrag` takes: a box's, a glue's leaders, a discretionary's).
    fn bm_holds_hole(&self, p: i32, holes: &[i32]) -> bool {
        let mut stack = vec![self.mem[(p + 5) as usize].hh().rh()];
        while let Some(mut q) = stack.pop() {
            while q != 0 {
                if q < self.hi_mem_min {
                    let t = self.mem[q as usize].hh().b0();
                    if t == k::hlist_node || t == k::vlist_node || t == k::unset_node {
                        if holes.contains(&q) {
                            return true;
                        }
                        stack.push(self.mem[(q + 5) as usize].hh().rh());
                    } else if t == k::glue_node {
                        stack.push(self.mem[(q + 1) as usize].hh().rh());
                    } else if t == k::disc_node {
                        let d = self.mem[(q + 1) as usize].hh();
                        stack.push(d.lh());
                        stack.push(d.rh());
                    }
                }
                q = self.mem[q as usize].hh().rh();
            }
        }
        false
    }

    /// The glue specifications the state holds now that a recording's
    /// nodes can share without making them: `eqtb`'s glue entries (a
    /// parameter, a register), e-TeX's sparse glue registers and the fonts'
    /// interword glue. Sorted, each once.
    fn bm_state_specs(&self) -> Vec<i32> {
        let mut v: Vec<i32> = (k::glue_base..LOCAL_BASE)
            .map(|p| self.bm_eq(p).hh().rh())
            .collect();
        for t in [k::glue_val, k::mu_val] {
            self.bm_sa_walk(t, &mut |_, e| v.push(self.bm_link(e + 1)));
        }
        v.extend(self.fonts_made().map(|f| self.font_glue[f as usize]));
        v.retain(|&q| q > LO_MEM_STAT_MAX);
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Glue specification `q`, which a fragment would keep as its own
    /// (`boxfrag`'s `Spec::Own`: rebuilt fresh at the replay), was held by
    /// the state where the recording began. The call did not make it: its
    /// nodes share it with whatever held it then, and on another path the
    /// same value may be held by other locations too (`\skip3=\tabskip`),
    /// whose sharing the key does not hold. A fresh copy is then told apart
    /// by e-TeX's "reassigning" (`\skip3=\lastskip`, `\tracingassigns`).
    pub(crate) fn bm_spec_from_state(&self, q: i32) -> bool {
        self.host.bm.start_specs.binary_search(&q).is_ok()
    }

    /// What a box's surroundings can see of it without reading its
    /// contents (`hpack` and `vpack` read a box node's width, height, depth
    /// and shift, tex.web §653, §669; `\ifhbox` its type).
    fn bm_box_key(&self, p: i32) -> Vec<i32> {
        if p == 0 {
            return vec![-1];
        }
        let m = |o: i32| self.mem[(p + o) as usize].int();
        vec![self.mem[p as usize].hh().b0(), m(1), m(2), m(3), m(4)]
    }

    /// The place every node of a span made in level `f`, a token list, has
    /// on the normal path: the file is not read while the list is, so that
    /// is where it was read up to at the call. `SidePos::Raw(0)` for a file.
    fn bm_here(
        &mut self,
        f: &crate::generated::types::in_state_record,
    ) -> crate::displaylist::SidePos {
        if f.state_field == TOKEN_LIST {
            self.dl_here_pos()
        } else {
            crate::displaylist::SidePos::Raw(0)
        }
    }

    /// Node `q`'s source position, as an entry keeps it: `Here` where it is
    /// the call's own (`here`, [`Self::bm_here`]), so that the same call
    /// in another file, or further along its line, has its own (§33).
    fn bm_pos(&self, q: i32, here: crate::displaylist::SidePos) -> crate::displaylist::SidePos {
        pos_from(self.dl_side_pos(q), here)
    }

    /// Box `p` (a register's) by value, with its nodes' source positions:
    /// what a `\copy` of it reads (§19.6).
    fn bm_box_contents(
        &self,
        p: i32,
        here: crate::displaylist::SidePos,
    ) -> Result<BoxContents, &'static str> {
        let f = self.frag_take(p, self.bm_link(p), &[], &[])?;
        let pos = if crate::displaylist::enabled() {
            let mut at = vec![];
            self.bm_nodes_one(p, &mut at);
            at.iter().map(|&q| self.bm_pos(q, here)).collect()
        } else {
            vec![]
        };
        Ok((f, pos, vec![]))
    }

    /// The SyncTeX fields of box `p` and what it holds, `own` the span's tag.
    fn bm_box_sync(&self, p: i32, own: i32) -> Synced {
        let mut at = vec![];
        self.bm_nodes_one(p, &mut at);
        at.iter()
            .map(|&q| self.bm_node_sync(q, Some(own)))
            .collect()
    }

    /// The SyncTeX tag `get_node` writes at input level `f`.
    fn bm_level_tag(&self, f: i32) -> i32 {
        if self.input_ptr == f {
            self.cur_input.synctex_node_tag_field
        } else {
            self.input_stack[f as usize].synctex_node_tag_field
        }
    }

    /// Node `p` and what it holds, in `bm_nodes`'s order.
    fn bm_nodes_one(&self, p: i32, out: &mut Vec<i32>) {
        let next = self.bm_link(p);
        // (`bm_nodes` on a list of `p` alone)
        let mut v = vec![];
        self.bm_nodes(p, &[], &mut v);
        let stop = if next == 0 {
            v.len()
        } else {
            v.iter().position(|&q| q == next).unwrap_or(v.len())
        };
        out.extend_from_slice(&v[..stop]);
    }

    /// `change_box(null)`: box register `n` becomes void at its level
    /// (tex.web §1079, e-TeX's `set_sa_box`).
    fn bm_void_box(&mut self, n: i32) {
        if n < 256 {
            let i = (BOX_BASE + n - 1) as usize;
            self.eqtb[i].set_hh_rh(0);
        } else {
            self.find_sa_element(BOX_VAL, n, false);
            let q = self.cur_ptr;
            if q != 0 {
                self.mem[(q + 1) as usize].set_hh_rh(0);
                let r = self.mem[(q + 1) as usize].hh().lh() + 1;
                self.mem[(q + 1) as usize].set_hh_lh(r);
                self.delete_sa_ref(q);
            }
        }
    }

    /// `box(n)` (a sparse one looked up without creating anything).
    fn bm_box_value(&self, n: i32) -> i32 {
        if n < 256 {
            return self.bm_eq(BOX_BASE + n).hh().rh();
        }
        let get = |q: i32, i: i32| -> i32 {
            let w = self.mem[(q + i / 2 + 1) as usize].hh();
            if i % 2 == 1 {
                w.rh()
            } else {
                w.lh()
            }
        };
        let mut q = self.sa_root[BOX_VAL as usize];
        for i in [n / 4096, (n / 256) % 16, (n / 16) % 16, n % 16] {
            if q == 0 {
                return 0;
            }
            q = get(q, i);
        }
        if q == 0 {
            0
        } else {
            self.bm_link(q + 1)
        }
    }

    /// `expand`, at `reswitch`, during a recording.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_expand(&mut self) {
        let (c, chr) = (self.cur_cmd, self.cur_chr);
        let ok = match c {
            c if (CALL..k::end_template).contains(&c) => true,
            c if c == k::end_template => true,
            c if c == k::expand_after || c == k::no_expand || c == k::cs_name => true,
            c if c == k::fi_or_else || c == k::the => true,
            // (`\\ifeof`: `flashtex_bm_eof`)
            c if c == k::if_test => true,
            c if c == k::convert => [
                k::number_code,
                k::roman_numeral_code,
                k::string_code,
                k::meaning_code,
                k::font_name_code,
                k::eTeX_revision_code,
                k::pdftex_revision_code,
                k::pdftex_banner_code,
                k::pdf_strcmp_code,
                k::pdf_escape_string_code,
                k::pdf_escape_name_code,
                k::pdf_escape_hex_code,
                k::pdf_unescape_hex_code,
                k::expanded_code,
                k::job_name_code,
            ]
            .contains(&chr),
            // `\scantokens`: its pseudo file is made and closed inside the
            // call; what is left of it is the buffer's `last` (`bm_span_end`)
            c if c == k::input && chr == 2 => {
                self.bm_with_rec(|r| {
                    r.scanned = r.span.is_some();
                    r.scanned
                }) == Some(true)
            }
            _ => false,
        };
        if !ok {
            return self.bm_abort("Expandable");
        }
        if c == k::convert && chr == k::job_name_code {
            self.bm_with_rec(|r| r.job_read = true);
        }
    }

    /// `print_cs` or `sprint_cs` prints control sequence `p` during a
    /// recording (`\string`, `\meaning`, `\detokenize`, `\pdfstrcmp`'s
    /// operands): its name joins the key. A token is a location, and the
    /// key compares tokens by location, but the name there is not always
    /// the same:
    /// - a name entered after a restore point takes the location its hash
    ///   and the order of entry give it (tex.web §259-260, web2c's
    ///   `hash_extra`), so after the restore another new name can be there
    ///   with the same meaning (`\qqXa` and `\qqaO` hash alike);
    /// - a font identifier's name (`font_id_text`) is what the last `\font`
    ///   of that font called it.
    ///
    /// A name the format entered is the same in every run from the format
    /// (no restore goes before it, and the format names the fonts' first
    /// version), and the call's own new names are `Op::NewCs`'s.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_print_cs(&mut self, p: i32) {
        if p < k::hash_base
            || (k::undefined_control_sequence..=k::eqtb_size).contains(&p)
            || p > k::eqtb_top
            || (k::prim_eqtb_base..k::frozen_null_font).contains(&p)
        {
            return;
        }
        let font_id = (k::font_id_base..=k::font_id_base + k::font_max).contains(&p);
        let t = self.hash[(p - k::hash_base) as usize].rh();
        if !font_id && (0..self.init_str_ptr).contains(&t) {
            return;
        }
        let name = self.bm_str_key(t);
        self.bm_with_rec(|r| {
            if !r.created.contains(&p) && r.names_seen.insert(p) {
                r.names.push((p, name));
            }
        });
    }

    /// Whether the name at `p` is `want` (`flashtex_bm_print_cs`'s,
    /// compared in place).
    fn bm_text_is(&self, p: i32, want: &[i32]) -> bool {
        let s = self.hash[(p - k::hash_base) as usize].rh();
        if s < 0 || s >= self.str_ptr {
            return want == [-1];
        }
        let (a, b) = (
            self.str_start[s as usize] as usize,
            self.str_start[s as usize + 1] as usize,
        );
        self.str_pool[a..b] == *want
    }

    /// The characters of string `s` (`[-1]` for no string), as a key part.
    fn bm_str_key(&self, s: i32) -> Vec<i32> {
        if s < 0 || s >= self.str_ptr {
            return vec![-1];
        }
        let (a, b) = (
            self.str_start[s as usize] as usize,
            self.str_start[s as usize + 1] as usize,
        );
        self.str_pool[a..b].to_vec()
    }

    /// The job name, as `\jobname` prints it (`Entry::job`).
    fn bm_job_name(&self) -> Vec<i32> {
        self.bm_str_key(self.job_name)
    }

    /// `scan_something_internal`, during a recording.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_internal(&mut self) {
        let (c, chr) = (self.cur_cmd, self.cur_chr);
        let outer = self.bm_with_rec(|r| r.start.nest_ptr).unwrap_or(i32::MAX);
        if c == k::last_item {
            let ok = match chr {
                // \lastpenalty \lastkern \lastskip \lastnodetype: of a list
                // the call made, never the one it was called in (a block's
                // key holds what they are before its first node)
                0..=3 => self.nest_ptr > outer || self.host.bm.block,
                // \pdftexversion, \eTeXversion, \gluestretchorder,
                // \glueshrinkorder, \fontchar.., \parshape..,
                // \gluestretch, \glueshrink, \mutoglue, \gluetomu, the
                // \..expr scanners
                6 | 20 | 26..=42 => true,
                // \inputlineno: `line` joins the key (the call reads no
                // file, so it is the same throughout)
                4 => {
                    self.bm_with_rec(|r| r.line_read = true);
                    true
                }
                // \currentgrouplevel, \currentgrouptype: the call's level
                // and group join the key (inside its own groups the call
                // makes both)
                21 | 22 => {
                    self.bm_with_rec(|r| r.group_read = true);
                    true
                }
                _ => false,
            };
            if !ok {
                self.bm_abort("LastItem");
            }
        } else if (c == k::assign_int
            || c == k::assign_dimen
            || c == k::assign_glue
            || c == k::assign_mu_glue
            || c == k::assign_toks)
            && Self::bm_is_register(chr)
        {
            self.bm_note_reg(RegId::Eqtb(chr));
        } else if c == k::set_page_dimen && self.host.bm.block {
            self.bm_with_rec(|r| {
                if let Some(b) = r.span.as_mut().and_then(|s| s.block.as_mut()) {
                    b.page_read = true;
                }
            });
        } else if c == k::set_page_dimen || c == k::set_page_int || c == k::set_prev_graf {
            self.bm_abort("Page");
        } else if c == k::set_aux && self.nest_ptr <= outer && !self.host.bm.block {
            self.bm_abort("OuterList");
        }
    }

    /// `pop_nest`, during a recording: the call leaves its own semantic
    /// level. Abandoned there, not at the end: `init_math` on an empty
    /// paragraph pops it and `push_math` pushes the display at the same
    /// level, and `after_math` appends the display to the list below and
    /// `resume_par` pushes the paragraph again (tex.web §1145, §1199,
    /// §1200), so the end saw the level, the mode and the tail as at the
    /// start and committed a call without its display (#2495).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_pop_nest(&mut self) {
        let n = self.nest_ptr;
        let below = self.bm_with_rec(|r| n < r.start.nest_ptr).unwrap_or(false);
        if below {
            self.bm_abort("OuterList");
        }
    }

    /// `main_control` at `reswitch`, and `prefixed_command`, during a
    /// recording.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_command(&mut self) {
        let (c, chr) = (self.cur_cmd, self.cur_chr);
        self.bm_with_rec(|r| r.commanded = true);
        let block = self.host.bm.block;
        if block && self.output_active {
            // (the page ended inside it)
            return self.bm_abort("Page");
        }
        // `\\ignorespaces` as the body's last command reads the tokens after
        // the call: the recording ends before it runs (`bm_finish`'s
        // trailer), and a replay runs it again
        if c == k::ignore_spaces && chr == 0 {
            let (base, span, level) = self
                .bm_with_rec(|r| (r.base, r.span.is_some(), r.start.cur_level))
                .unwrap_or((i32::MAX, false, 0));
            // (the body's last tokens may be `\\fi`s, which `\\ignorespaces`
            // expands before it reads past the body: xcolor's `\\color` ends
            // in `\\ignorespaces`, and beamer's `\\usebeamercolor` calls it in
            // a conditional, `\\else\\color{#1}\\fi`. They are expanded here, as
            // its `get_x_token` would, and then the recording ends: §18.2. A
            // span ends only at its own group level, and is left as it was.)
            if base != i32::MAX && !span && !self.bm_exhausted(base) && self.bm_only_fis_left(base)
            {
                // (`main_control` then goes on with the `\\ignorespaces`)
                self.bm_expand_fis(base);
                if !self.bm_rec_on {
                    return;
                }
            }
            if base != i32::MAX && self.bm_exhausted(base) && (!span || self.cur_level == level) {
                let tok = self.cur_tok;
                return self.bm_finish(Some(tok));
            }
        }
        let outer = self.bm_with_rec(|r| r.start.nest_ptr).unwrap_or(i32::MAX);
        // a list below the call's level is the current one again: the call
        // ended its own paragraph (`end_graf` popped it), and whatever runs
        // now writes to an outer list. `new_graf` sets that list's
        // `prev_graf` to 0 and may append `\parskip` to it, and its
        // `push_nest` can get the same head back from `get_avail`, so
        // `nest_ptr`, the mode and `tail` at the end may all match the
        // start (#2449)
        if outer != i32::MAX && self.nest_ptr < outer {
            return self.bm_abort("OuterList");
        }
        if (c == k::in_stream || c == k::read_to_cs) && !self.bm_streams() {
            return self.bm_abort("Stream");
        }
        let ok = if c == k::extension {
            [
                k::open_node,
                k::write_node,
                k::close_node,
                k::special_node,
                k::set_language_code,
                k::pdf_literal_node,
                k::pdf_colorstack_node,
                k::pdf_setmatrix_node,
                k::pdf_save_node,
                k::pdf_restore_node,
                k::pdf_save_pos_node,
                // a link: its object is made again by a replay; an
                // existing form or image: part of the key
                k::pdf_start_link_node,
                k::pdf_end_link_node,
                k::pdf_refxform_node,
                k::pdf_refximage_node,
                // (`flashtex_bm_immediate`)
                k::immediate_code,
            ]
            .contains(&chr)
                || (chr == k::pdf_dest_node && self.bm_with_rec(|r| r.span.is_some()) == Some(true))
        } else if [
            k::stop,
            k::set_interaction,
            k::hyph_data,
            k::assign_font_dimen,
            k::assign_font_int,
            k::message,
            k::xray,
            k::set_page_dimen,
            k::set_page_int,
            k::set_prev_graf,
            // `\\font`, `\\letterspacefont`, `\\pdfcopyfont` make the font's
            // identifier the one just defined (`eqtb[font_id_base+f]`,
            // `font_id_text(f)`, which `\\the\\font` and box displays show)
            // outside `eq_define`, which a replay would not do again (#2184)
            k::def_font,
            k::letterspace_font,
            k::pdf_copy_font,
        ]
        .contains(&c)
        {
            false
        } else if (c == k::par_end || c == k::math_shift)
            && self.nest_ptr == outer
            && self.cur_list.mode_field == k::hmode
        {
            // the paragraph the call was made in ends (`end_graf`, or a
            // display's `line_break`, tex.web §1096, §1145): `pop_nest`
            // frees its head, which the next paragraph's `push_nest` takes
            // back from `get_avail`, so the end check would find the same
            // list where its lines and `\\parskip` went to the enclosing
            // one (#2268)
            false
        } else if c == k::leader_ship {
            chr != k::a_leaders - 1
        } else if c == k::un_vbox && chr > k::copy_code {
            // e-TeX's \pagediscards and \splitdiscards (`unpackage`'s
            // "Handle saved items"): they move `disc_ptr`'s items, which no
            // key holds, into the list and leave none. A call recorded
            // while there were none would be replayed once a \vsplit or a
            // page break has kept some (the end check sees no change then)
            false
        } else if c == k::remove_item || c == k::set_aux || c == k::above {
            // `\over`, `\atop`, `\above` and the `\...withdelims` forms
            // (`math_fraction`, tex.web §1181) at the call's own level set
            // `incompleat_noad` and move the list so far into the
            // numerator: on an empty list `tail = head` before and after
            // (#2556; `bm_finish`'s `aux` comparison, #2266, refuses them
            // too)
            // (a block's key holds `\\prevdepth`; and `\\unskip` & co. there
            // take a node still waiting to go on the page, the block's own,
            // or with none do nothing or complain by `last_glue` & co., which
            // its key holds too)
            self.nest_ptr > outer || (block && c != k::above)
        } else if c == k::limit_switch || c == k::sup_mark || c == k::sub_mark {
            // (lane AUDIT-MATH) in the list the call began in, these change
            // the node before the call in place: `\\limits` its subtype
            // (tex.web §1159), a script its field (§1176), filled while the
            // tail stays where it was (#2522; `bm_finish`'s tail-noad
            // comparison, #2266, refuses them too)
            self.nest_ptr > outer
        } else if c == k::ital_corr
            || ((c == k::spacer || c == k::ex_space)
                && self
                    .bm_eq(INT_BASE + k::pdf_adjust_interword_glue_code)
                    .int()
                    > 0)
            // (a character due an auto kern, where the tail is a
            // discretionary, looks at `prev_tail` and may link the kern in
            // before that tail: `Entry::prev_tail`)
            || ((c == k::letter || c == k::other_char || c == k::char_given || c == k::char_num)
                && self.cur_list.mode_field.abs() == k::hmode
                && {
                    let t = self.cur_list.tail_field;
                    t < self.hi_mem_min && self.mem[t as usize].hh().b0() == k::disc_node
                }
                && (self.bm_eq(INT_BASE + k::pdf_prepend_kern_code).int() > 0
                    || self.bm_eq(INT_BASE + k::pdf_append_kern_code).int() > 0))
        {
            // `\\/` reads its list's tail (tex.web §1113): before the call's
            // first node there, that is a node from before the call, which
            // no key holds (#2267). So does a space under
            // `\\pdfadjustinterwordglue` (pdftex.web's "Append a normal
            // inter-word space": `adjust_interword_glue(tail, temp_ptr)`
            // widens the glue by the `\\knbscode`, `\\stbscode` and
            // `\\shbscode` of the character at the tail, or of the one
            // before an auto kern there, through `save_tail`)
            let start_tail = self.bm_with_rec(|r| r.start.tail).unwrap_or(0);
            !(self.nest_ptr == outer && self.cur_list.tail_field == start_tail)
        } else {
            // (`\\lastbox` and `\\vsplit`: `flashtex_bm_begin_box`, which
            // `\\setbox`, `\\raise` and the other box contexts reach too)
            true
        };
        if !ok {
            self.bm_abort("Command");
        }
    }

    /// `begin_box`, during a recording, for every box context: a command
    /// (`\\lastbox`), `\\setbox`, `\\raise` and kin, `\\leaders`. `\\vsplit`
    /// is refused; `\\lastbox` may take a box only off a list the call made
    /// (tex.web §1080: the box leaves the list, and `\\setbox` may free it
    /// at the end of a group).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_begin_box(&mut self) {
        let outer = self.bm_with_rec(|r| r.start.nest_ptr).unwrap_or(i32::MAX);
        let ok = if self.cur_chr == k::vsplit_code {
            false
        } else if self.cur_chr == k::last_box_code {
            // nor a hole: it would go into a register the call wrote,
            // whose contents the call may then read (`\\copy`)
            let t = self.cur_list.tail_field;
            self.nest_ptr > outer
                && !self
                    .bm_with_rec(|r| r.holes.iter().any(|h| h.1 == t))
                    .unwrap_or(false)
        } else {
            true
        };
        if !ok {
            self.bm_abort("Command");
        }
    }

    /// [`Entry::prev_tail`] at a recording's end: the list's tail at the
    /// call's start was `tail0`, and `prev_tail` then `prev0`.
    fn bm_prev_tail_at(&self, tail0: i32, prev0: i32) -> Option<i32> {
        let q = self.prev_tail;
        let (mut p, mut n) = (tail0, 0);
        while p != 0 {
            if p == q {
                return Some(n);
            }
            p = self.bm_link(p);
            n += 1;
        }
        (q != prev0).then_some(-1)
    }

    /// Whether node `q` is one the call appended to its list, whose tail
    /// at the call's start was `tail0`.
    fn bm_appended(&self, tail0: i32, q: i32) -> bool {
        let mut p = self.bm_link(tail0);
        while p != 0 {
            if p == q {
                return true;
            }
            p = self.bm_link(p);
        }
        false
    }

    /// The save-stack entries a call left at its own level: only those of
    /// local assignments (`eq_save`'s `restore_old_value` and
    /// `restore_zero`, e-TeX's `restore_sa`) and `\\aftergroup` tokens
    /// (`insert_token`, each an `Op::AfterGroup`), not a group boundary. Walked down from the top as `unsave` pops them.
    fn bm_saves_only(&self, lo: i32, hi: i32) -> bool {
        let mut k = hi - 1;
        while k >= lo {
            let w = self.save_stack[k as usize].hh();
            match w.b0() {
                t if t == k::restore_old_value => k -= 2,
                // (and `\\aftergroup` tokens, `Op::AfterGroup`)
                t if t == k::restore_zero || t == k::restore_sa || t == k::insert_token => k -= 1,
                _ => return false,
            }
        }
        k == lo - 1
    }

    /// Is the recorded body used up (every input level from the body's on
    /// a token list with nothing left)?
    fn bm_exhausted(&self, base: i32) -> bool {
        if self.input_ptr < base {
            return true;
        }
        (base..=self.input_ptr).all(|j| {
            let l = if j == self.input_ptr {
                self.cur_input
            } else {
                self.input_stack[j as usize]
            };
            l.state_field == TOKEN_LIST && l.loc_field == 0 && l.index_field != V_TEMPLATE
        })
    }

    /// Whether every token left in the input levels from the body's on is a
    /// control sequence that means `\\fi` now (a primitive's location, or a
    /// `\let` of it), and no level is a file or an alignment template.
    fn bm_only_fis_left(&self, base: i32) -> bool {
        (base..=self.input_ptr).all(|j| {
            let l = if j == self.input_ptr {
                self.cur_input
            } else {
                self.input_stack[j as usize]
            };
            if l.state_field != TOKEN_LIST || l.index_field == V_TEMPLATE {
                return false;
            }
            let mut q = l.loc_field;
            let mut n = 0;
            while q != 0 {
                let t = self.bm_info(q);
                if t < k::cs_token_flag || n > 64 {
                    return false;
                }
                let w = self.bm_eq(t - k::cs_token_flag).hh();
                if w.b0() != k::fi_or_else || w.rh() != k::fi_code {
                    return false;
                }
                q = self.bm_link(q);
                n += 1;
            }
            true
        })
    }

    /// `big_switch`, during a recording: finish it when the body is done --
    /// a span's when its group is closed again too (§19: until then the
    /// call reads on from its file).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_switch(&mut self) {
        let Some((base, span, level)) =
            self.bm_with_rec(|r| (r.base, r.span.is_some(), r.start.cur_level))
        else {
            self.bm_rec_on = false;
            return;
        };
        // (the body's last tokens may be `\\fi`s, which `big_switch`'s
        // `get_x_token` expands and then reads past the body: beamer's
        // `\\usebeamercolor` without its optional argument ends in its own
        // `\\fi`. They are expanded here, as that `get_x_token` would, and
        // the recording ends: §18.2. A span ends only at its own group
        // level, and is left as it was.)
        if !span && !self.bm_exhausted(base) && self.bm_only_fis_left(base) {
            self.bm_expand_fis(base);
            if !self.bm_rec_on {
                return;
            }
        }
        if !self.bm_exhausted(base) || (span && self.cur_level != level) {
            return;
        }
        self.bm_finish(None);
    }

    /// Expand the `\\fi`s left in the input levels from the body's on
    /// ([`bm_only_fis_left`](Self::bm_only_fis_left)), each a `get_next`
    /// and an `expand` as `get_x_token` makes them, with the recording's
    /// observers on; `cur_tok` & co. are left as they were.
    fn bm_expand_fis(&mut self, base: i32) {
        let now = (self.cur_tok, self.cur_cmd, self.cur_chr, self.cur_cs);
        while self.bm_rec_on && !self.bm_exhausted(base) {
            self.get_next();
            if self.cur_cmd != k::fi_or_else {
                // (not reached: `bm_only_fis_left`) the token goes back
                self.back_input();
                self.bm_abort("Trailer");
                break;
            }
            self.expand();
        }
        (self.cur_tok, self.cur_cmd, self.cur_chr, self.cur_cs) = now;
    }

    /// `input_ln` read a line of the current file level (tex.web §362),
    /// during a recording: a span's file level's line is kept (§19).
    /// (A file level above it is refused at its first token.)
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_line_read(&mut self) {
        let Some(Some((f, at))) = self.bm_with_rec(|r| r.span.as_ref().map(|s| (s.f, s.at))) else {
            return;
        };
        if self.input_ptr != f {
            return;
        }
        let index = self.cur_input.index_field;
        let file = &mut self.input_file[(index - 1) as usize];
        let (Some(line), Some(off)) = (file.read_line().map(<[u8]>::to_vec), file.read_offset())
        else {
            return self.bm_abort("SpanFile");
        };
        self.bm_with_rec(|r| {
            if let Some(s) = r.span.as_mut() {
                s.file.lines.push((line, off - at));
            }
        });
    }

    /// The recording is done: its body is used up, and `trailer` is the
    /// token of a last command that reads past the body (an `\\ignorespaces`
    /// that `main_control` is about to run), left out of the recording and
    /// run again after a replay.
    fn bm_finish(&mut self, trailer: Option<i32>) {
        // (the stack peaks first: what follows pushes nothing)
        if let Some(mut rec) = ST.with(|s| s.borrow_mut().rec.take()) {
            self.bm_rec_peaks_end(&mut rec);
            ST.with(|s| s.borrow_mut().rec = Some(rec));
        }
        let end = self.bm_frame();
        let (start, scanner) = self.bm_with_rec(|r| (r.start.clone(), r.scanner)).unwrap();
        let block = self.host.bm.block;
        // A span (§19): its file level must still be there; begun in
        // vertical mode inside a box, it may leave a paragraph begun (§19.3)
        let (span_f, start_aux, start_etex, span_toks) = self
            .bm_with_rec(|r| {
                (
                    r.span.as_ref().map(|s| (s.level(), s.index, s.etex_aux)),
                    r.ctx.aux,
                    r.span.as_ref().map_or(0, |s| s.etex_aux),
                    r.span.as_ref().and_then(|s| s.toks),
                )
            })
            .unwrap();
        let ended = self
            .bm_with_rec(|r| r.span.as_ref().is_some_and(|s| s.ended.is_some()))
            .unwrap_or(false);
        let span_f = span_f.map(|(f, i, _)| (f, i));
        let span_lost = span_f.is_some_and(|(f, index)| {
            if self.input_ptr < f || ended {
                // (F ended: nothing was read of the level below it)
                return self.input_ptr < f;
            }
            let l = if self.input_ptr == f {
                self.cur_input
            } else {
                self.input_stack[f as usize]
            };
            (l.state_field == TOKEN_LIST) != span_toks.is_some()
                || l.index_field != index
                || span_toks.is_some_and(|(list, _)| l.start_field != list)
        });
        // (on the main vertical list the page builder ran where the
        // paragraph began: the page is as it left it, and so are the
        // parameters it read)
        let page_then = self
            .bm_with_rec(|r| {
                r.span
                    .as_ref()
                    .and_then(|s| s.graf.as_ref())
                    .and_then(|g| g.page.clone())
            })
            .flatten()
            .filter(|(_, params)| *params == self.bm_page_params())
            .map(|(page, _)| page);
        let graf = span_f.is_some()
            && start.mode.abs() == k::vmode
            && (start.nest_ptr > 0 || page_then.is_some())
            && end.nest_ptr == start.nest_ptr + 1
            && end.mode == k::hmode
            && self.cur_list.eTeX_aux_field == 0
            && self.nest[start.nest_ptr as usize].aux_field.0 == start_aux;
        // (a span that read to its file's end, which `\everyeof` keeps open
        // with a fake empty line: its recorded lines do not say the file
        // ends after them, and a replay would not set `eof_seen`)
        let span_eof = span_f.is_some_and(|(_, index)| {
            span_toks.is_none()
                && self
                    .bm_with_rec(|r| r.span.as_ref().map(|s| s.eof0))
                    .flatten()
                    .is_some_and(|e0| self.eof_seen[(index - 1) as usize] != e0)
        });
        let said = (span_f.is_some() && end.outputs != start.outputs)
            .then(|| self.bm_said(&start, &end))
            .flatten();
        let why = if span_lost {
            Some("SpanFile")
        } else if span_eof {
            Some("SpanEof")
        } else if span_f.is_some() && self.force_eof {
            // (an `\endinput` inside the span: the file ends after the
            // line it is on, which the replay would not make so)
            Some("ForceEof")
        } else if end.cur_level != start.cur_level
            || end.save_ptr < start.save_ptr
            || !self.bm_saves_only(start.save_ptr, end.save_ptr)
        {
            Some("Group")
        } else if end.cond != start.cond {
            Some("Cond")
        } else if end.align_state != start.align_state {
            Some("Unbalanced")
        } else if end.strings != start.strings && !self.bm_strings_are_new_names(&start, &end) {
            Some("NewCs")
        } else if end.errors != start.errors
            && !(said.is_some()
                && end.errors == (start.errors.0, k::warning_issued)
                && start.errors.1 == k::spotless)
        {
            Some("Error")
        } else if !self.bm_streams_closed() && self.bm_with_rec(|r| r.files.is_some()) == Some(true)
        {
            Some("Stream")
        } else if self.after_token != 0 || self.scanner_status != scanner {
            Some("State")
        } else if (end.nest_ptr != start.nest_ptr
            || end.mode != start.mode
            || (!block
                && (end.prev_graf != start.prev_graf
                    || self.bm_with_rec(|r| r.pg_zeroed).unwrap_or(false))))
            && !graf
        {
            Some("OuterList")
        } else if end.tail != start.tail
            && !block
            && start.mode.abs() != k::hmode
            && (start.mode != -k::vmode || span_f.is_some())
            && !(span_f.is_some() && (start.mode.abs() == k::mmode || graf))
        {
            // only in horizontal and internal vertical mode may a call
            // append: no page builder (a paragraph the call ends pops its
            // list, refused there; a span also in math, and one that begins
            // a paragraph, but not in a `\vbox`, §19.3)
            Some("OuterList")
        } else if span_f.is_some()
            && start.mode.abs() == k::mmode
            && (self.cur_list.aux_field.0 != start_aux
                || self.cur_list.eTeX_aux_field != start_etex)
        {
            // (in math the list's `aux` is `incompleat_noad` and its
            // `eTeX_aux` the display's box or `delim_ptr`: pointers, which a
            // replay cannot make again; the call must leave them alone)
            Some("OuterList")
        } else if (if graf {
            // (a span that began a paragraph: its outer list is saved)
            self.nest[start.nest_ptr as usize].eTeX_aux_field
        } else {
            end.eaux
        }) != start.eaux
            || !(start.tail..)
                .zip(&start.tail_noad)
                .all(|(p, w)| self.mem[p as usize].0 == *w)
            || (end.aux != start.aux && start.mode.abs() == k::mmode && span_f.is_none())
        {
            // (a scalar `aux` the replay sets: `Entry::aux`; the list's old
            // tail noad as it was, also under what a span appended after it)
            Some("OuterList")
        } else if self
            .bm_with_rec(|r| r.pending_box.is_some() || r.pending_own.is_some())
            .unwrap_or(false)
        {
            Some("BoxContent")
        } else if if block {
            !self.bm_block_page_ok()
        } else {
            end.page != *page_then.as_ref().filter(|_| graf).unwrap_or(&start.page)
        } {
            Some("Page")
        } else if end.fonts != start.fonts || end.font_glue != start.font_glue {
            Some("Fonts")
        } else if end.marks != start.marks {
            Some("Marks")
        } else if end.save_tail != 0
            && (end.save_tail != start.save_tail || self.bm_appended(start.tail, end.save_tail))
        {
            // the call's last auto kern (`\\pdfappendkern`,
            // `\\pdfprependkern`) left `save_tail` at a node of its own,
            // which a space after the call reads through
            // (`adjust_interword_glue`): a replay makes that node again
            // somewhere else. Null, the replay sets
            // (`Entry::clear_save_tail`); as it was, the call did not set it
            Some("SaveTail")
        } else if !self
            .bm_with_rec(|r| {
                // only the links' objects, made one after the other: counted
                // by `sys_obj_ptr`, which every object moves. `obj_ptr` is
                // behind it after an object stream's number was taken (a
                // shipout's `pdf_os_prepare_obj`, before the call), and the
                // call's first object makes them equal again, as the replay's
                // `pdf_new_objnum` does; with none, it stays where it was.
                let ((p0, s0), (p1, s1)) = (start.obj_ptr, end.obj_ptr);
                r.new_objs.len() as i32 == s1 - s0
                    && r.new_objs.iter().zip(s0 + 1..).all(|(&o, n)| o == n)
                    && p1 == if r.new_objs.is_empty() { p0 } else { s1 }
                    && (self.pdf_last_link == r.last_link
                        || r.new_objs.contains(&self.pdf_last_link))
            })
            .unwrap_or(false)
        {
            Some("Objects")
        } else if end.interaction != start.interaction || end.arm != start.arm {
            Some("State")
        } else if end.outputs != start.outputs && said.is_none() {
            Some("Output")
        } else if (end.lines != start.lines
            && (span_f.is_none()
                || end.lines.1 != start.lines.1
                || end.lines.2 != start.lines.2
                || self
                    .bm_with_rec(|r| r.span.as_ref().map(|s| (s.level(), s.line0, s.journal)))
                    .flatten()
                    .and_then(|(f, l, m)| self.bm_span_journal(f, l, m))
                    .is_none()))
            || crate::lineshift::objs_since(start.obj_notes).is_none()
        {
            // (a span's `\inputlineno` reads of its own lines are made
            // again by its replay, §19.4)
            Some("LineShift")
        } else {
            None
        };
        if let Some(w) = why {
            return self.bm_abort(w);
        }
        let gboxes = self.bm_with_rec(|r| r.gboxes.clone()).unwrap_or_default();
        // A box a span leaves in a register it assigned globally is kept by
        // value, if it is the register's value at level one (no local one
        // on top) and one of `eqtb`'s 256 (§19.18); any other box left is
        // refused.
        let spanning = self.bm_with_rec(|r| r.span.is_some()).unwrap_or(false);
        let kept = |g: &Self, n: i32| {
            spanning && n < 256 && g.bm_eq(BOX_BASE + n).hh().b1() == k::level_one
        };
        if gboxes
            .iter()
            .any(|&n| self.bm_box_value(n) != 0 && !kept(self, n))
        {
            if debug() {
                let left: Vec<i32> = gboxes
                    .iter()
                    .copied()
                    .filter(|&n| self.bm_box_value(n) != 0)
                    .collect();
                eprintln!("boxmemo: global boxes left: {left:?}");
            }
            return self.bm_abort("GlobalBox");
        }
        self.bm_rec_on = false;
        let mut rec = ST.with(|s| s.borrow_mut().rec.take()).unwrap();
        // (how much of the buffer, the pool and the string table it used:
        // unknown when it may have been cut short at the top, #2308)
        if self.bm_cap_need(&rec).is_none() {
            return self.bm_abort_taken(rec, "Capacity");
        }
        if rec.scanned && !rec.tags.contains(&0) {
            // (what a pseudo file's nodes have)
            rec.tags.push(0);
        }
        let own = rec.span.as_ref().map(|s| self.bm_level_tag(s.level()));
        let here = (rec.span.as_ref()).map_or(crate::displaylist::SidePos::Raw(0), |s| s.here);
        for n in gboxes {
            if n < 256 {
                let e = self.bm_box_value(n);
                let v = if e == 0 {
                    Val::Plain(0)
                } else {
                    match self.bm_global_box(&rec, n, e) {
                        Ok(f) => self.bm_kept_box(e, f, own, here),
                        Err(w) => return self.bm_abort_taken(rec, w),
                    }
                };
                rec.ops.push(Op::Def {
                    p: BOX_BASE + n,
                    t: BOX_REF,
                    v,
                    kind: 2,
                });
            } else {
                rec.ops.push(Op::Sa {
                    t: BOX_VAL,
                    n,
                    v: Val::Plain(0),
                    kind: 2,
                });
            }
        }
        // (a span's foreign copies are holes too, §19.6)
        if let Err(w) = self.bm_outer_boxes(
            &mut rec.ops,
            rec.holes.is_empty() && rec.new_objs.is_empty() && rec.copies.is_empty(),
            own,
            here,
        ) {
            return self.bm_abort_taken(rec, w);
        }
        // a span's paragraph (§19.3): the paragraph skip appended to the
        // box's list, and the paragraph's own list, with the holes
        let mut span_graf = None;
        let mut pos: Positions = vec![];
        let mut lines: Synced = vec![];
        let dl = crate::displaylist::enabled();
        // (a span's `\copy`s of foreign boxes, and the SyncTeX tag
        // `get_node` writes at its file level, which every other node it
        // made carries, §19.6. That is `synctex_node_tag`, not the file's
        // own `synctex_tag`: once the SyncTeX controller is off, a file
        // keeps the node tag of the level that opened it, changes/synctex.ch)
        let copied: Vec<i32> = rec.copies.iter().map(|c| c.1).collect();
        // (.. or one of a foreign box's whose list it copied)
        let tags: Option<Vec<i32>> =
            own.map(|t| std::iter::once(t).chain(rec.tags.iter().copied()).collect());
        let span_tags = tags.as_deref();
        if graf {
            let holes: Vec<i32> = rec.holes.iter().map(|h| h.1).collect();
            let skip: Vec<i32> = holes.iter().chain(&copied).copied().collect();
            let note = rec.span.as_mut().and_then(|s| s.graf.take());
            // the paragraph skips: on the outer list still (a box's), or
            // as the main vertical list's noted them
            let outer = if start.nest_ptr > 0 {
                let first = self.bm_link(start.tail);
                let mut q = first;
                while q != 0 {
                    if q >= self.hi_mem_min || self.mem[q as usize].hh().b0() != k::glue_node {
                        return self.bm_abort_taken(rec, "OuterList");
                    }
                    q = self.bm_link(q);
                }
                let mut at = vec![];
                self.bm_nodes(first, &[], &mut at);
                lines = at.iter().map(|&p| self.bm_node_sync(p, own)).collect();
                if dl {
                    pos = at.iter().map(|&p| self.bm_pos(p, here)).collect();
                }
                match self.frag_take(first, 0, &[], &rec.new_objs) {
                    Ok(f) => f,
                    Err(w) => return self.bm_abort_taken(rec, w),
                }
            } else {
                let Some(note) = note else {
                    return self.bm_abort_taken(rec, "OuterList");
                };
                lines = note.glues.iter().map(|g| g.sync).collect();
                if dl {
                    pos = note.glues.iter().map(|g| pos_from(g.pos, here)).collect();
                }
                match self.bm_graf_glues(&note.glues) {
                    Ok(f) => f,
                    Err(w) => return self.bm_abort_taken(rec, w),
                }
            };
            let head = self.cur_list.head_field;
            let inner = match self.frag_take_span(
                self.bm_link(head),
                0,
                &holes,
                &copied,
                &rec.new_objs,
                span_tags,
            ) {
                Ok(f) => f,
                Err(w) => return self.bm_abort_taken(rec, w),
            };
            let mut at = vec![head];
            self.bm_nodes(self.bm_link(head), &skip, &mut at);
            lines.extend(at.iter().map(|&p| self.bm_node_sync(p, own)));
            if dl {
                pos.extend(at.iter().map(|&p| self.bm_pos(p, here)));
            }
            span_graf = Some(Graf {
                outer,
                inner,
                ml: self.cur_list.ml_field,
                pg: self.cur_list.pg_field,
                aux: self.cur_list.aux_field.0,
            });
        }
        // a draw call's output, with its holes
        let mut frag = None;
        // (a block's: on the page and the contribution list, §24)
        let mut block_out = None;
        if block {
            if !rec.holes.is_empty() {
                return self.bm_abort_taken(rec, "Hole");
            }
            match self.bm_block_take(&rec, &copied, own, span_tags) {
                Ok((f, p, l, b)) => (frag, pos, lines, block_out) = (f, p, l, Some(b)),
                Err(w) => return self.bm_abort_taken(rec, w),
            }
        }
        if !block && !graf && (end.tail != start.tail || !rec.holes.is_empty()) {
            let holes: Vec<i32> = rec.holes.iter().map(|h| h.1).collect();
            if end.tail == start.tail {
                return self.bm_abort_taken(rec, "Hole");
            }
            // A replay splices in the register's box of the moment as it is
            // (`frag_make`), so the normal path must have left the hole as
            // the key saw it: `box_end` shifts a box moved by `\raise`,
            // `\lower`, `\moveleft` or `\moveright` (tex.web §1076)
            if rec
                .holes
                .iter()
                .any(|(_, p, key)| self.bm_box_key(*p) != *key)
            {
                return self.bm_abort_taken(rec, "HoleChanged");
            }
            let first = self.bm_link(start.tail);
            let skip: Vec<i32> = holes.iter().chain(&copied).copied().collect();
            match self.frag_take_span(first, 0, &holes, &copied, &rec.new_objs, span_tags) {
                Ok(f) if self.cur_list.tail_field == end.tail => frag = Some(f),
                Ok(_) => return self.bm_abort_taken(rec, "Tail"),
                Err(w) => return self.bm_abort_taken(rec, w),
            }
            if rec.span.is_some() {
                let mut at = vec![];
                self.bm_nodes(first, &skip, &mut at);
                lines = at.iter().map(|&p| self.bm_node_sync(p, own)).collect();
                if dl {
                    pos = at.iter().map(|&p| self.bm_pos(p, here)).collect();
                }
            }
        }
        let aux = self.cur_list.aux_field.0;
        let last_badness = rec.packed.then_some(self.last_badness);
        let (span_read, span_params) = match rec.span.as_ref() {
            Some(s) => match self.bm_span_toks(s) {
                Ok(t) => t,
                Err(w) => return self.bm_abort_taken(rec, w),
            },
            None => (None, vec![]),
        };
        let mut wrote = vec![];
        for &(j, from) in &rec.wrote {
            let f = &mut self.write_file[j];
            match f.output_len().and_then(|to| f.written(from, to)) {
                Some(b) => wrote.push((j, b)),
                None => return self.bm_abort_taken(rec, "Write"),
            }
        }
        let span = rec.span.as_ref().map(|s| {
            Box::new(SpanEntry {
                block: block_out,
                file: s.file.clone(),
                end: self.bm_span_end(s, rec.files.is_some() || rec.scanned),
                graf: span_graf,
                pos,
                lines,
                copies: rec.copies.iter().map(|c| c.0).collect(),
                toks: span_read,
                params: span_params,
                ended: s.ended.is_some(),
                said: said.clone(),
                files: rec.files.clone(),
                unopened: rec.unopened,
                wrote: wrote.clone(),
            })
        });
        if let Some(i) = rec.verify {
            let (cs, scanner, by) = (rec.cs, rec.scanner, rec.moved.clone());
            self.bm_verified(rec, i, last_badness, &frag, trailer, &span);
            return self.bm_verify_full(cs, i, scanner, by);
        }
        // (`Entry::prev_tail`: a place among the call's nodes must be one of
        // those a replay puts back, or the entry is not kept)
        let vertical = span
            .as_ref()
            .is_some_and(|s| s.graf.is_some() || s.block.is_some());
        if let Some(n) = self.bm_prev_tail_at(rec.start.tail, rec.start.prev_tail) {
            let most = frag.as_ref().map_or(0, |f| f.nodes.len());
            if !vertical && n > most as i32 {
                return self.bm_abort_taken(rec, "PrevTail");
            }
        }
        self.bm_commit(rec, last_badness, frag, aux, trailer, span);
    }

    /// The recording `rec` ends: the stack peaks it reached
    /// (`crate::stackpeak`), once.
    fn bm_rec_peaks_end(&mut self, rec: &mut Rec) {
        if rec.pk_rel.is_none() {
            rec.pk_rel = Some(self.peaks_end(rec.pk_saved, rec.pk_base));
        }
    }

    /// The boxes the call left in registers at its own level
    /// (`Val::BoxNode`, §16), taken by value. Each such register's last
    /// assignment must be the box it holds now (nothing moved it out or
    /// replaced it since; or moved out, with nothing put in its place: the
    /// register is void, `Val::Gone`), and the box must be the call's alone:
    /// no hole (`alone`: the call moved no foreign box and made no object), and
    /// nothing in it shared with the state ([`crate::boxfrag::self_contained`]),
    /// so that it can be rebuilt where its assignment is replayed. Every
    /// earlier assignment of the register at that level is replayed with the
    /// same box: the next one at the level destroys it (`eq_destroy`) on both
    /// paths, and a fresh box is never "reassigning".
    fn bm_outer_boxes(
        &self,
        ops: &mut [Op],
        alone: bool,
        own: Option<i32>,
        here: crate::displaylist::SidePos,
    ) -> Result<(), &'static str> {
        let mut regs: Vec<i32> = ops
            .iter()
            .filter_map(|o| match o {
                Op::Def {
                    p,
                    v: Val::BoxNode(_),
                    ..
                } => Some(*p),
                _ => None,
            })
            .collect();
        if regs.is_empty() {
            return Ok(());
        }
        if !alone {
            return Err("OuterBox");
        }
        regs.sort_unstable();
        regs.dedup();
        for p in regs {
            let last = ops
                .iter()
                .rposition(|o| matches!(o, Op::Def { p: q, .. } if *q == p))
                .expect("a box assignment");
            let Op::Def {
                v: Val::BoxNode(e), ..
            } = &ops[last]
            else {
                return Err("OuterBox");
            };
            let e = *e;
            let left = match self.bm_eq(p).hh().rh() {
                0 => Val::Gone,
                b if b == e => {
                    let f = self.frag_take(e, self.bm_link(e), &[], &[])?;
                    if f.nodes.len() != 1 || !crate::boxfrag::self_contained(&f) {
                        return Err("OuterBoxShared");
                    }
                    self.bm_kept_box(e, f, own, here)
                }
                _ => return Err("OuterBox"),
            };
            for o in ops.iter_mut() {
                if let Op::Def { p: q, v, .. } = o {
                    if *q == p && matches!(v, Val::BoxNode(_)) {
                        *v = left.clone();
                    }
                }
            }
        }
        Ok(())
    }

    /// Box `e`, taken as `frag`, as an operation's value; `own` the SyncTeX
    /// tag of the span that made it, if one did.
    fn bm_kept_box(
        &self,
        e: i32,
        frag: crate::boxfrag::Frag,
        own: Option<i32>,
        here: crate::displaylist::SidePos,
    ) -> Val {
        let mut at = vec![];
        if own.is_some() {
            self.bm_nodes_one(e, &mut at);
        }
        let pos = if crate::displaylist::enabled() {
            at.iter().map(|&p| self.bm_pos(p, here)).collect()
        } else {
            vec![]
        };
        let lines = at.iter().map(|&p| self.bm_node_sync(p, own)).collect();
        Val::Box(std::rc::Rc::new(KeptBox { frag, pos, lines }))
    }

    /// The box `e` a span leaves in register `n`, which it assigned
    /// globally, by value (BOX-MEMO.md §19.18): its replay's last
    /// operation assigns a box made from it, globally, as the normal path's
    /// last global assignment did; what the normal path's assignments did
    /// on the way (each one's `eq_destroy` of the box before it) leaves no
    /// word that differs but memory freed. Refused unless the box is the
    /// span's own: none of its holes or copies of foreign boxes in it
    /// (`GlobalBoxHole`), no object it made, glue, token list or action
    /// shared with anything outside it ([`crate::boxfrag::self_contained`]),
    /// every node of it made at the span's file level (`SyncTag`), and the
    /// register's box before the span not read.
    fn bm_global_box(
        &self,
        rec: &Rec,
        n: i32,
        e: i32,
    ) -> Result<crate::boxfrag::Frag, &'static str> {
        // (the register's box before the span is not read: not moved out,
        // copied, keyed or altered. Its replay destroys that box at its end,
        // where the normal path did at its first global assignment)
        if rec
            .ops
            .iter()
            .any(|o| matches!(o, Op::BoxDim { n: m, .. } if *m == n))
            || rec.holes.iter().any(|h| h.0 == n)
            || rec.copies.iter().any(|c| c.0 == n)
            || rec.kb.iter().any(|b| b.0 == n)
            || rec.kc.iter().any(|b| b.0 == n)
        {
            return Err("GlobalBox");
        }
        let s = rec.span.as_ref().ok_or("GlobalBox")?;
        let tag = self.bm_level_tag(s.level());
        let foreign: Vec<i32> = rec
            .holes
            .iter()
            .map(|h| h.1)
            .chain(rec.copies.iter().map(|c| c.1))
            .collect();
        let f = self.frag_take_own(e, self.bm_link(e), &foreign, &rec.new_objs, Some(&[tag]))?;
        if f.nodes.len() != 1 || !crate::boxfrag::self_contained(&f) {
            return Err("GlobalBoxShared");
        }
        Ok(f)
    }

    /// The room a finished recording took on TeX's stacks ([`Room`]). What
    /// a local assignment saves depends on its location's level and on
    /// whether it holds that very value already, which the key does not
    /// hold (`eq_define`, tex.web §277, `eq_save`, §276, and e-TeX's
    /// "reassigning"): nothing where the location's level is the current
    /// one, the call is at level one, or the same pointer is assigned
    /// again (`\\let\\a\\b` twice); one word for a location at
    /// `level_zero` (a control sequence never defined); two otherwise. So
    /// each local assignment, at the call's own level or in a group of its
    /// own, may take up to two more words on another path, for as long as
    /// that group is open: its `unsave` pops them on either path
    /// ([`save_words_more`]).
    fn bm_room_of(&self, rec: &Rec) -> Room {
        let more = save_words_more(&rec.ops).max(rec.cut.more);
        let s = &rec.start;
        let n = &rec.nest_room;
        Room {
            level: rec.peak_level,
            save: n.save.max((self.max_save_stack - s.save_ptr).max(0) + more),
            input: n.input.max(self.max_in_stack - rec.base),
            param: n.param.max(self.max_param_stack - rec.param0),
            nest: n.nest.max(self.max_nest_stack - s.nest_ptr),
        }
    }

    /// Whether a call with this room, made now, stays within every one of
    /// TeX's stacks, as its normal path's overflow tests decide
    /// (`new_save_level` and `check_full_save_stack`, `push_input`,
    /// `macro_call`, `push_nest`).
    fn bm_room_ok(&self, r: &Room) -> bool {
        (r.level < 0 || self.cur_level + r.level < k::max_quarterword)
            && self.save_ptr + r.save <= k::save_size - 7
            && self.input_ptr + r.input < k::stack_size
            && self.param_ptr + r.param <= k::param_size
            && self.nest_ptr + r.nest < k::nest_size
    }

    /// What a recording used of the buffer, the pool and the string table
    /// (`crate::capacity`), a span's buffer measured by its high mark
    /// instead (`Globals::cap_need_span`).
    fn bm_cap_need(&self, rec: &Rec) -> Option<crate::capacity::Need> {
        let n = if rec.span.is_some() || rec.call != rec.cs {
            self.cap_need_span(&rec.cap)
        } else {
            self.cap_need(&rec.cap)
        };
        n.map(|n| n.max(&rec.nest_cap))
    }

    /// Abandon a recording already taken out of the state (its end check).
    fn bm_abort_taken(&mut self, rec: Rec, why: &'static str) {
        ST.with(|s| s.borrow_mut().rec = Some(rec));
        self.bm_rec_on = true;
        self.bm_abort(why);
    }

    fn bm_commit(
        &mut self,
        rec: Rec,
        last_badness: Option<i32>,
        frag: Option<crate::boxfrag::Frag>,
        aux: u64,
        trailer: Option<i32>,
        span: Option<Box<SpanEntry>>,
    ) {
        let mut rec = rec;
        // (a span's `\inputlineno` reads are of the lines its key holds)
        let line = self.line;
        let room = self.bm_room_of(&rec);
        let line_read = rec.line_read && span.is_none();
        let stretched = self.bm_stretched_at(&rec, frag.as_ref());
        // An entry keeps its whole log only to be verified (§19.5, §26): a
        // pgfplots axis makes some 10^5 to 10^6 operations.
        let keep_ops = mode() == Mode::Verify;
        let fast = if span.is_some() || rec.ops.len() > LARGE_CALL || rec.cut.times > 0 {
            let t0 = std::time::Instant::now();
            // (what is read from the log below is the same in either order:
            // the names among themselves, the rest among themselves)
            let f = if keep_ops {
                compress_groups_with(&new_cs_first(&rec.ops), true)
            } else {
                new_cs_first_in_place(&mut rec.ops);
                compress_groups_with(&rec.ops, true)
            };
            if debug() {
                eprintln!(
                    "boxmemo: log of {} operations ({} bytes as counted) and {} left out before, compressed in {:?}",
                    rec.ops.len(),
                    rec.whole.cap * WHOLE_OP_BYTES + rec.whole.heap,
                    rec.cut.ops,
                    t0.elapsed()
                );
            }
            f
        } else {
            compress_call_level(compress_groups(&rec.ops))
        };
        let mut fast = fast;
        let mut ops_cost = 0;
        pools(|p| {
            intern_lists(&mut fast, &mut p.lists);
            for (_, m) in &mut rec.k3 {
                if let Meaning::Name(l) = m {
                    *l = p.lists.share(l.clone());
                }
            }
            if keep_ops {
                intern_lists(&mut rec.ops, &mut p.verify_lists);
                ops_cost = ops_bytes(&rec.ops, true);
            }
        });
        // (the store keeps the entries it would keep without them)
        let verify_bytes = ops_cost;
        let span_bytes = span.as_ref().map_or(0, |s| {
            s.file.lines.iter().map(|l| 40 + l.0.len()).sum::<usize>()
                + 4 * s.end.buf.len()
                + 16 * s.pos.len()
                + (s.files.iter().flatten())
                    .map(|f| 64 + f.0.len() + f.1.as_ref().map_or(0, |b| b.len()))
                    .sum::<usize>()
                + 8 * s.lines.len()
                + s.said.as_ref().map_or(0, |t| t.bytes())
                + s.wrote.iter().map(|w| 32 + w.1.len()).sum::<usize>()
                + s.block
                    .as_ref()
                    .map_or(0, |b| std::mem::size_of_val(&b.items[..]) + 256)
                + s.graf
                    .as_ref()
                    .map_or(0, |g| g.outer.bytes() + g.inner.bytes() + 64)
        });
        // (what `Pools` holds is counted there, once)
        let mut bytes = span_bytes
            + 4 * (rec.k1.len() + rec.k2.len() + rec.k4.len())
            + (rec.kc.iter())
                .map(|(_, c)| c.0.bytes() + 16 * c.1.len() + 8 * c.2.len())
                .sum::<usize>()
            + rec.dests.iter().map(|d| d.0.bytes()).sum::<usize>()
            + ops_cost;
        // (the size it has where it shares nothing and is not verified)
        let whole = bytes - ops_cost
            + frag.as_ref().map_or(0, |f| f.bytes())
            + std::mem::size_of_val(&rec.k3[..])
            + ops_bytes(&fast, true);
        let name = if debug() {
            Some(self.cs_name_string(rec.cs))
        } else {
            None
        };
        if std::env::var_os("FLASHTEX_BOXMEMO_DUMP").is_some() {
            let fast = compress_call_level(compress_groups(&rec.ops));
            let mut d = String::new();
            for o in &fast {
                let line = match o {
                    Op::Begin(c) => format!("begin {c}"),
                    Op::End => "end".into(),
                    Op::Def { p, t, v, kind } => {
                        let loc = if (k::hash_base..k::glue_base).contains(p) || *p > k::eqtb_size {
                            self.cs_name_string(*p)
                        } else {
                            self.bm_loc_name(*p)
                        };
                        let val = match v {
                            Val::FreshList(l) => format!("list {}", l.len()),
                            Val::LetCs(s) => format!("let {}", self.cs_name_string(*s)),
                            other => format!("{:?}", other).chars().take(40).collect(),
                        };
                        format!("def{kind} {loc} t{t} {val}")
                    }
                    Op::Sa { t, n, kind, .. } => format!("sa{kind} {t}/{n}"),
                    Op::NewCs { name, .. } => format!("newcs {}", name.len()),
                    Op::AfterGroup(t) => format!("aftergroup {t}"),
                    Op::OpenIn { name } => format!("openin {}", name.len()),
                    Op::BoxDim { n, c, v } => format!("boxdim {n} {c} {v}"),
                };
                d.push_str("  ");
                d.push_str(&line);
                d.push('\n');
            }
            eprintln!(
                "boxmemo dump \\{}: {} ops -> {}\n{d}",
                self.cs_name_string(rec.cs),
                rec.ops.len(),
                fast.len()
            );
        }
        if whole > MAX_SPAN_BYTES {
            if let Some(n) = &name {
                eprintln!(
                    "boxmemo: \\{n} too large to keep: {} bytes, {} operations replayed",
                    whole,
                    fast.len()
                );
            }
            return self.bm_abort_taken(rec, "Large");
        }
        let rs = self.rs_log_end(rec.ops.iter().filter_map(|o| match o {
            Op::Def { p, .. } => Some(*p),
            _ => None,
        }));
        bytes += rs.bytes() + 48 * rec.k3_marked.len();
        ST.with(|s| {
            let mut s = s.borrow_mut();
            s.clock += 1;
            let now = s.clock;
            s.aborts.remove(&rec.cs);
            // (`bm_finish` checked it can tell)
            let cap = self.bm_cap_need(&rec).unwrap_or_default();
            let k2hash = k2_hash_of(&rec.k2);
            let k2: std::rc::Rc<[i32]> = s
                .store
                .get(&rec.cs)
                .and_then(|v| {
                    v.iter()
                        .find(|e| e.k2hash == k2hash && *e.k2 == rec.k2[..])
                        .map(|e| e.k2.clone())
                })
                .inspect(|k2| bytes -= 4 * k2.len())
                .unwrap_or_else(|| rec.k2.into());
            let font_glues: Vec<(i32, [i32; 5])> = {
                let mut fs: Vec<i32> = frag.as_ref().map(|f| f.fonts.clone()).unwrap_or_default();
                for f in log_glue_fonts(&rec.ops).chain(rec.cut.glue_fonts.iter().copied()) {
                    if !fs.contains(&f) {
                        fs.push(f);
                    }
                }
                fs.into_iter()
                    .map(|f| (f, self.bm_glue_fields(self.font_glue[f as usize])))
                    .collect()
            };
            let rs_locs = {
                // (a pgfplots axis's log assigns a few thousand locations
                // some 10^5 times: each is marked in a bit set of `eqtb`'s
                // locations, read out in order; sorted down as it went, as
                // before, the list was 4 % of a first key's cost, §19.21.
                // The same sorted list, of each location once.)
                let mut bits = LocSet::new();
                for (p, _) in &rec.k3 {
                    bits.insert(*p);
                }
                bits.insert(rec.call);
                for p in log_locs(&rec.ops).chain(rec.cut.locs.iter().copied()) {
                    bits.insert(p);
                }
                // (the ones it entered: the replay's `id_lookup` tells the
                // read-set, as the normal path's did, once they exist)
                for p in &rec.created {
                    bits.remove(*p);
                }
                let v = bits.into_sorted();
                bytes += 4 * v.len();
                v
            };
            let (k3, fast) = pools(|p| {
                p.ops.prune_if_grown();
                p.meanings.prune_if_grown();
                p.boxes.prune_if_grown();
                (
                    Pieces::new(rec.k3, &mut p.meanings),
                    Pieces::new(fast, &mut p.ops),
                )
            });
            bytes += k3.bytes() + fast.bytes();
            let entry = Entry {
                peaks: rec.pk_rel.unwrap_or(crate::stackpeak::NO_PEAKS),
                doomed: false,
                nested: rec.nested,
                cap,
                hash: key_hash(&rec.k1, &rec.ctx, &[], &[]),
                k2hash,
                k1: rec.k1,
                ctx: rec.ctx,
                k2,
                k4: rec.k4,
                k3,
                absent: rec.absent,
                kr: rec.kr,
                kb: rec.kb,
                kc: rec.kc,
                holes: rec.holes.iter().map(|h| (h.0, h.2.clone())).collect(),
                frag: frag.map(|f| pools(|p| p.boxes.share(f))),
                aux,
                // (`bm_finish` let it through: null, or as it was)
                clear_save_tail: self.save_tail == 0 && rec.start.save_tail != 0,
                // (a block's nodes go to the page, and a picture that
                // begins a paragraph ends in another list than it began in:
                // no place is counted there, and in vertical mode none is
                // read)
                prev_tail: match self.bm_prev_tail_at(rec.start.tail, rec.start.prev_tail) {
                    Some(n)
                        if n > 0
                            && span
                                .as_ref()
                                .is_some_and(|s| s.graf.is_some() || s.block.is_some()) =>
                    {
                        Some(-1)
                    }
                    p => p,
                },
                trailer,
                commanded: rec.commanded,
                voids: rec.voids,
                line: line_read.then_some(line),
                job: rec.job_read.then(|| self.bm_job_name()),
                names: rec.names,
                group: rec.group_read.then_some(rec.group0),
                contrib: rec.built_page.then_some(rec.contrib_waits),
                stretched,
                lacks: None,
                fast,
                new_cs: rec
                    .ops
                    .iter()
                    .filter_map(|o| match o {
                        Op::NewCs { p, name } => Some((name.clone(), *p)),
                        _ => None,
                    })
                    .collect(),
                last_link: (self.pdf_last_link != rec.last_link)
                    .then(|| rec.new_objs.iter().position(|&o| o == self.pdf_last_link))
                    .flatten(),
                obj_refs: rec.obj_refs,
                dests: rec.dests,
                new_objs: rec.new_objs.len(),
                obj_notes: crate::lineshift::objs_since(rec.start.obj_notes).unwrap_or_default(),
                rs,
                k3_marked: rec.k3_marked,
                font_glues,
                rs_locs,
                ops: if keep_ops {
                    rec.ops.shrink_to_fit();
                    rec.ops
                } else {
                    vec![]
                },
                last_badness,
                span,
                room,
                ends_graf: rec.ends_graf,
                mag_set: rec.mag_set,
                last_used: now,
                hits: 0,
                bytes,
                verify_bytes,
            };
            if let Some(n) = &name {
                // (what the replay makes: groups kept, assignments at the
                // call's level, and those from the state)
                let mut depth = 0;
                let (mut groups, mut top, mut state) = (0, 0, 0);
                for o in entry.fast.iter() {
                    match o {
                        Op::Begin(_) => {
                            groups += usize::from(depth == 0);
                            depth += 1;
                        }
                        Op::End => depth -= 1,
                        Op::Def { v, .. } => {
                            top += usize::from(depth <= 0);
                            state += usize::from(!by_value(v));
                        }
                        _ => {}
                    }
                }
                eprintln!(
                    "boxmemo: recorded \\{n}: {} ops ({} replayed: {groups} groups kept, {top} at the call's level, {state} from the state), {} meanings, {} bytes",
                    entry.ops.len(),
                    entry.fast.len(),
                    entry.k3.len(),
                    bytes
                );
            }
            if name.is_some() && entry.span.is_some() {
                let (mut newcs, mut glob, mut loc, mut grp, mut toks) = (0, 0, 0, 0, 0usize);
                let mut locs = HashSet::new();
                for o in entry.fast.iter() {
                    match o {
                        Op::NewCs { .. } => newcs += 1,
                        Op::Begin(_) => grp += 1,
                        Op::Def { p, kind, v, .. } => {
                            locs.insert(*p);
                            if *kind >= 2 { glob += 1 } else { loc += 1 }
                            if let Val::FreshList(l) | Val::Shared(_, l) = v { toks += l.len() }
                        }
                        Op::Sa { kind, .. } => {
                            if *kind >= 2 { glob += 1 } else { loc += 1 }
                        }
                        _ => {}
                    }
                }
                eprintln!(
                    "boxmemo: span log: {newcs} entered, {glob} global and {loc} local assignments to {} locations, {grp} groups, {toks} tokens",
                    locs.len()
                );
            }
            let tokens = entry
                .k3
                .iter()
                .filter(|(_, m)| matches!(m, Meaning::Token))
                .count() as u64;
            s.stats.span_committed += u64::from(entry.span.is_some());
            insert_entry(&mut s, rec.cs, entry);
            s.stats.committed += 1;
            s.stats.k3_tokens += tokens;
            s.stats.k3_written_first += self.host.bm.written_first as u64;
        });
        write_stats(false);
    }

    /// The normal path of a call the guard admitted, re-recorded: compare.
    fn bm_verified(
        &mut self,
        rec: Rec,
        i: usize,
        last_badness: Option<i32>,
        frag: &Option<crate::boxfrag::Frag>,
        trailer: Option<i32>,
        span: &Option<Box<SpanEntry>>,
    ) {
        let name = self.cs_name_string(rec.cs);
        let fail = with_config(|c| c.verify_fail);
        ST.with(|s| {
            let mut s = s.borrow_mut();
            s.stats.verified += 1;
            s.stats.span_verified += u64::from(span.is_some());
            // (a replay that ends by assigning a box kept by value, §19.18)
            let boxes = span.is_some()
                && s.store
                    .get(&rec.cs)
                    .and_then(|v| v.get(i))
                    .is_some_and(|e| {
                        e.ops.iter().any(|o| {
                            matches!(
                                o,
                                Op::Def {
                                    v: Val::Box(_),
                                    kind: 2,
                                    ..
                                }
                            )
                        })
                    });
            s.stats.span_verified_boxes += u64::from(boxes);
            let Some(e) = s.store.get(&rec.cs).and_then(|v| v.get(i)) else {
                return;
            };
            let mut diffs = vec![];
            if e.nested {
                // (its operations are the replayed calls', §23: only what it
                // leaves can be compared)
            } else if e.ops.len() != rec.ops.len() {
                diffs.push(format!(
                    "operations: recorded {} normal path {}",
                    e.ops.len(),
                    rec.ops.len()
                ));
            }
            let moved: HashMap<usize, Op> = (!rec.moved.is_empty())
                .then(|| moved_ops(e.ops.iter(), &e.rs, &rec.moved))
                .flatten()
                .into_iter()
                .flatten()
                .collect();
            let ops = if e.nested { &[][..] } else { &e.ops[..] };
            for (j, (a, b)) in ops.iter().zip(&rec.ops).enumerate() {
                let (a, inner) = match moved.get(&j) {
                    Some(m) => (m, false),
                    None => (a, !rec.moved.is_empty()),
                };
                // (a moved entry's macros that the call does not leave keep
                // the recording's digits: nothing reads them)
                if !same_op(a, b) && !(inner && same_but_digits(a, b)) {
                    diffs.push(format!("op {j}: recorded {a:?} normal path {b:?}"));
                    break;
                }
            }
            let fd = match (&e.frag, frag) {
                (Some(a), Some(b)) => crate::boxfrag::frag_diff(a, b),
                (None, None) => None,
                (a, b) => Some(format!(
                    "output {} normal path {}",
                    a.is_some(),
                    b.is_some()
                )),
            };
            if let Some(d) = fd {
                diffs.push("the output nodes differ".to_string());
                diffs.push(d.chars().take(400).collect());
            }
            if e.trailer != trailer {
                diffs.push("the last \\ignorespaces differs".to_string());
            }
            // a span's file, where it left the file level, its paragraph
            // and its nodes' source positions (§19)
            match (&e.span, span) {
                (None, None) => {}
                (Some(a), Some(b)) => {
                    if a.file != b.file
                        || a.toks != b.toks
                        || a.params != b.params
                        || a.ended != b.ended
                        || a.block != b.block
                        || a.copies != b.copies
                    {
                        diffs.push("the span's lines differ".to_string());
                    }
                    if !a.end.same(&b.end) {
                        diffs.push(
                            format!(
                                "the span's end: recorded {:?} normal path {:?}",
                                a.end, b.end
                            )
                            .chars()
                            .take(400)
                            .collect(),
                        );
                    }
                    match (&a.graf, &b.graf) {
                        (None, None) => {}
                        (Some(x), Some(y)) => {
                            if (x.ml, x.pg, x.aux) != (y.ml, y.pg, y.aux) {
                                diffs.push(format!(
                                    "the span's paragraph: recorded {:?} normal path {:?}",
                                    (x.ml, x.pg, x.aux),
                                    (y.ml, y.pg, y.aux)
                                ));
                            }
                            for (what, f, g) in
                                [("skip", &x.outer, &y.outer), ("list", &x.inner, &y.inner)]
                            {
                                if let Some(d) = crate::boxfrag::frag_diff(f, g) {
                                    diffs.push(
                                        format!("the span's paragraph {what} differs: {d}")
                                            .chars()
                                            .take(400)
                                            .collect(),
                                    );
                                }
                            }
                        }
                        _ => diffs.push("the span's paragraph: one path began one".to_string()),
                    }
                    if (&a.files, a.unopened) != (&b.files, b.unopened) {
                        diffs.push("the streams the span used differ".to_string());
                    }
                    if a.wrote != b.wrote {
                        diffs.push("what the span wrote to files differs".to_string());
                    }
                    if a.said != b.said {
                        diffs.push("what the span printed differs".to_string());
                    }
                    if a.pos != b.pos || a.lines != b.lines {
                        diffs.push("the span's source positions differ".to_string());
                    }
                }
                _ => diffs.push("one path is a span".to_string()),
            }
            if e.last_badness != last_badness {
                diffs.push(format!(
                    "last_badness: recorded {:?} normal path {last_badness:?}",
                    e.last_badness
                ));
            }
            if diffs.is_empty() && debug() {
                eprintln!("boxmemo: verified \\{name}");
            }
            if !diffs.is_empty() {
                s.stats.verify_differences += 1;
                eprintln!("boxmemo verify: \\{name}: {diffs:?}");
                if s.stats.verify_details.len() < 20 {
                    s.stats
                        .verify_details
                        .push(format!("\\{name}: {:?}", &diffs[..diffs.len().min(4)]));
                }
                if fail {
                    eprintln!("boxmemo verify: FLASHTEX_BOXMEMO_VERIFY_FAIL is set: exit 3");
                }
            }
        });
        write_stats(false);
        fail_now();
    }

    fn bm_null_hold_head(&mut self) {
        let h = k::hold_head as usize;
        if self.mem[h].hh().rh() != 0 {
            self.mem[h].set_hh_rh(0);
        }
    }

    /// Debugging a full-state difference: where the lists the message names
    /// hang (the static heads, the box registers, the semantic nest).
    fn bm_locate_debug(&self, msg: &str) {
        let ptrs: Vec<i32> = msg
            .split(|c: char| !c.is_ascii_digit())
            .filter_map(|t| t.parse::<i32>().ok())
            .filter(|&p| p > 1000)
            .collect();
        let heads = [
            ("contrib_head", k::contrib_head),
            ("page_head", k::page_head),
            ("temp_head", k::temp_head),
            ("hold_head", k::hold_head),
            ("adjust_head", k::adjust_head),
            ("align_head", k::align_head),
            ("backup_head", k::backup_head),
        ];
        let mut out = vec![];
        for (n, h) in heads {
            out.push(format!("{n}->{}", self.bm_link(h)));
        }
        for &p in &ptrs {
            for b in 0..256 {
                if self.bm_eq(BOX_BASE + b).hh().rh() == p {
                    out.push(format!("{p} = box{b}"));
                }
            }
            for j in 0..=self.nest_ptr {
                let l = if j == self.nest_ptr {
                    self.cur_list
                } else {
                    self.nest[j as usize]
                };
                if self.bm_link(l.head_field) == p || l.head_field == p {
                    out.push(format!("{p} = nest[{j}] list"));
                }
            }
        }
        eprintln!("boxmemo verify debug: {out:?}");
    }

    /// The full verifier (BOX-MEMO.md §7): the normal path is done; take
    /// its state N, restore the admission point C, replay, and compare the
    /// replay's state with N by the convergence test's comparison. The run
    /// goes on from the replay.
    fn bm_verify_full(&mut self, cs: i32, i: usize, scanner: i32, by: Vec<(i32, i32)>) {
        let Some(fv) = FULL.with(|f| f.borrow_mut().take()) else {
            return;
        };
        let name = self.cs_name_string(cs);
        pop_used_up(self);
        let scratch = Scratch::take(self);
        // `link(hold_head)` is written before every read within a command
        // (pdftex.web: the alignment preamble scan §779-§784 and `init_span`
        // §789 set it first; `fin_col` §808; `reconstitute` §905 and the
        // hyphenation loop §913-§918 set it to null first), so between two
        // commands it is a dangling pointer to cells either path may have
        // reused: made null on both paths (the convergence test's
        // `temp_head` and `backup_head` rule, iso.rs, for one more head)
        self.bm_null_hold_head();
        // The page builder's best break so far: between the page builder's
        // runs it may point at a node `iso.rs` does not reach from its roots
        // (it is compared only where pages ship, where it is dead). Left out
        // of that comparison, compared by its place on the page, and put
        // back as the replay left it (a block's nodes are made again).
        let place = self.bm_break_place();
        let mut bpb = self.best_page_break;
        self.best_page_break = 0;
        let result = (|| -> Result<usize, String> {
            let n = self.checkpoint()?;
            let normal = self.record_of(n)?.lines.regs;
            self.restore(fv.ck)?;
            // `macro_call`'s exit, which the normal path ran
            let moved = ST.with(|s| {
                let s = s.borrow();
                let e = s.store.get(&cs)?.get(i).filter(|_| !by.is_empty())?;
                let fast = moved_ops(e.fast.iter(), &e.rs, &by)?;
                Some(Moved { by, fast })
            });
            self.bm_replay(cs, i, moved);
            self.scanner_status = scanner;
            self.warning_index = fv.warn;
            pop_used_up(self);
            scratch.put(self);
            self.bm_null_hold_head();
            let same_break = self.bm_break_place() == place;
            bpb = std::mem::take(&mut self.best_page_break);
            let r = same_break
                .then_some(())
                .ok_or_else(|| "the best page break differs".to_string())
                .and_then(|()| self.rs_covers(&normal))
                .and_then(|()| crate::incr::same_state(self, n));
            if r.is_err() && debug() {
                self.bm_locate_debug(r.as_ref().err().unwrap());
            }
            self.abandon_pending();
            r
        })();
        self.best_page_break = bpb;
        let ck = fv.ck;
        self.drop_checkpoint(ck);
        let fail = with_config(|c| c.verify_fail);
        ST.with(|s| {
            let mut s = s.borrow_mut();
            s.stats.full_verified += 1;
            if let Err(e) = &result {
                s.stats.full_differences += 1;
                s.stats.verify_differences += 1;
                eprintln!("boxmemo verify (full state): \\{name}: {e}");
                if s.stats.verify_details.len() < 20 {
                    s.stats
                        .verify_details
                        .push(format!("full state \\{name}: {e}"));
                }
                if fail {
                    eprintln!("boxmemo verify: FLASHTEX_BOXMEMO_VERIFY_FAIL is set: exit 3");
                }
            }
        });
        write_stats(false);
        fail_now();
    }

    // -- spans (§19) ---------------------------------------------------------

    /// `\begin` was called with `n` arguments: is it a span? `Ok`: the
    /// environment's control sequence (the store's key) and the part of the
    /// key the file level's buffer holds (its line, where it stands in it,
    /// and the rest of the line). `Err(None)`: not an environment offered
    /// (no offer); `Err(Some(why))`: one offered that cannot be a span here.
    fn bm_span_offer(&mut self, n: i32) -> Result<(i32, Vec<i32>), Option<&'static str>> {
        if n != 1 || self.param_ptr < 1 {
            return Err(None);
        }
        let mut arg = vec![];
        if !self.bm_tokens(self.param_stack[(self.param_ptr - 1) as usize], &mut arg)
            || arg.is_empty()
            || arg.len() > 64
        {
            return Err(None);
        }
        // letters and other characters (`cmd*256+chr`, cmd 11 or 12)
        if arg.iter().any(|&t| !(11 * 256..13 * 256).contains(&t)) {
            return Err(None);
        }
        let name: Vec<i32> = arg.iter().map(|&t| t % 256).collect();
        let is =
            |s: &[u8]| s.len() == name.len() && s.iter().zip(&name).all(|(&a, &b)| a as i32 == b);
        let (named, any) = with_config(|c| {
            (
                c.spans.iter().any(|s| is(s)),
                c.spans.iter().any(|s| s == b"*"),
            )
        });
        self.host.bm.block_offer = !named && any && !is(b"document") && self.bm_block_place();
        if !named && !self.host.bm.block_offer {
            return Err(None);
        }
        let Some(env) = self.bm_find_cs(&name) else {
            return Err(Some("SpanEnv"));
        };
        // the level below the body: a file's line (not the terminal, a
        // `\read` or a pseudo file)
        if self.input_ptr < 1 {
            return Err(Some("SpanLevel"));
        }
        // An `\endinput` already done on the file's current line
        // (`force_eof`, a figure's `\ifdefined\figsoff\endinput\fi`): the
        // normal path reads no line of it after this one, which a span's
        // key does not hold (its lines are the file's), and a replay would
        // move the file past lines it never reads. Refused (§19.1).
        if self.force_eof {
            return Err(Some("ForceEof"));
        }
        let fl = self.input_stack[(self.input_ptr - 1) as usize];
        self.host.bm.span_args = 0;
        if fl.state_field == TOKEN_LIST {
            // (or a token list: a macro's argument, `\scalebox{..}{\begin..}`,
            // or body, read token by token, §19.10)
            if ![k::parameter, k::backed_up, k::inserted, k::macro_].contains(&fl.index_field)
                || fl.loc_field == 0
            {
                return Err(Some("SpanLevel"));
            }
            if self.span_in_preamble() {
                return Err(Some("SpanPreamble"));
            }
            self.host.bm.span_args = self.bm_span_args(&fl);
            return Ok((
                env,
                vec![-8, self.line, fl.index_field, fl.name_field, self.in_open],
            ));
        }
        if fl.name_field <= 19 || fl.index_field < 1 {
            return Err(Some("SpanLevel"));
        }
        if self.span_in_preamble() {
            return Err(Some("SpanPreamble"));
        }
        let mut key = vec![
            -7,
            self.line,
            fl.loc_field - fl.start_field,
            fl.limit_field - fl.start_field,
            fl.state_field,
            fl.index_field,
            self.in_open,
        ];
        for j in fl.loc_field..=fl.limit_field {
            key.push(self.buffer[j as usize]);
        }
        Ok((env, key))
    }

    /// A hash of the arguments the rest of macro level `fl`'s body names (0:
    /// none, or another kind of level).
    fn bm_span_args(&self, fl: &crate::generated::types::in_state_record) -> u64 {
        use std::hash::{Hash, Hasher};
        if fl.index_field != k::macro_ {
            return 0;
        }
        let (mut q, mut arg) = (fl.loc_field, vec![]);
        for _ in 0..1 << 14 {
            if q == 0 {
                break;
            }
            let t = self.bm_info(q);
            let i = fl.limit_field + t % 256 - 1;
            if t < k::cs_token_flag && t / 256 == k::out_param && (0..self.param_ptr).contains(&i) {
                arg.push(t);
                self.bm_tokens(self.param_stack[i as usize], &mut arg);
            }
            q = self.bm_link(q);
        }
        if arg.is_empty() {
            return 0;
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        arg.hash(&mut h);
        h.finish()
    }

    /// Of a span's variants whose key holds but for the file (`fits`), the
    /// most recent whose lines the file level's file holds next; else
    /// `Err` with the most recent of them.
    fn bm_span_pick(
        &mut self,
        cs: i32,
        mut fits: Vec<(u64, usize)>,
    ) -> Result<usize, Option<usize>> {
        if fits.is_empty() {
            return Err(None);
        }
        fits.sort_unstable_by(|a, b| b.cmp(a));
        let most = fits[0].1;
        let want: Vec<(usize, String, usize)> = ST.with(|s| {
            let s = s.borrow();
            let v = &s.store[&cs];
            fits.iter()
                .filter_map(|&(_, i)| {
                    let sp = v[i].span.as_ref()?;
                    Some((i, sp.file.path.clone(), sp.file.lines.len()))
                })
                .collect()
        });
        let fl = self.input_stack[(self.input_ptr - 1) as usize];
        if fl.state_field == TOKEN_LIST {
            // (§19.10: the list's next tokens are the recorded ones)
            let high = self.max_buf_stack;
            // (whether TeX would end this list alone, used up, §25)
            let under = self.input_ptr - 2;
            let ends = under >= 1 && {
                let l = self.input_stack[under as usize];
                !(l.state_field == TOKEN_LIST && l.loc_field == 0)
                    && l.synctex_tag_field == fl.synctex_tag_field
                    && l.synctex_node_tag_field == fl.synctex_node_tag_field
            };
            let found = ST.with(|s| {
                let s = s.borrow();
                let v = &s.store[&cs];
                fits.iter().find_map(|&(_, i)| {
                    let sp = v[i].span.as_ref()?;
                    let t = sp.toks.as_ref()?;
                    let mut q = fl.loc_field;
                    for &x in t {
                        if q == 0 || self.bm_info(q) != x {
                            return None;
                        }
                        q = self.bm_link(q);
                    }
                    (!(sp.ended && (q != 0 || !ends))
                        && (sp.end.max_buf.is_some() || sp.end.max_buf0 <= high)
                        && self.bm_span_params_hold(&fl, &sp.params)
                        && sp.said.as_ref().is_none_or(|t| self.bm_said_holds(t))
                        && sp
                            .graf
                            .as_ref()
                            .is_none_or(|_| self.nest_ptr != 0 || self.bm_page_quiet()))
                    .then_some(i)
                })
            });
            return found.ok_or(Some(most));
        }
        let n = want.iter().map(|w| w.2).max().unwrap_or(0);
        let (index, high) = (fl.index_field, self.max_buf_stack - fl.start_field);
        let file = &mut self.input_file[(index - 1) as usize];
        let Some(path) = file.opened_path().map(str::to_string) else {
            return Err(Some(most));
        };
        let Some(next) = file.peek_lines(n) else {
            return Err(Some(most));
        };
        let lines = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            next.hash(&mut h);
            h.finish()
        };
        ST.with(|s| s.borrow_mut().span_lines = Some(lines));
        let found = ST.with(|s| {
            let s = s.borrow();
            let v = &s.store[&cs];
            want.iter().find_map(|(i, p, len)| {
                let sp = v[*i].span.as_ref()?;
                // (the buffer's high mark: see `SpanEnd::max_buf0`)
                (*p == path
                    && next.len() >= *len
                    && next[..*len] == sp.file.lines[..]
                    && (sp.end.max_buf.is_some() || sp.end.max_buf0 <= high)
                    // (a paragraph begun on the main vertical list: the
                    // page builder's run there must fire nothing, §19.3)
                    && self.bm_block_holds(sp.block.as_ref())
                    && sp.said.as_ref().is_none_or(|t| self.bm_said_holds(t))
                    && sp
                        .graf
                        .as_ref()
                        .is_none_or(|_| self.nest_ptr != 0 || self.bm_page_quiet()))
                .then_some(*i)
            })
        });
        found.ok_or(Some(most))
    }

    /// `new_graf` began a paragraph, during a recording: at its start
    /// (`k` 2, [`Self::bm_new_graf_start`]), and before (`k` 0) and after (1)
    /// the page builder's run on the main vertical list, where a span's
    /// paragraph on its own level is noted (§19.3).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_new_graf(&mut self, k: i32) {
        if k == 2 {
            return self.bm_new_graf_start();
        }
        if self.host.bm.block {
            // (a block's nodes on the page are taken at its end)
            return;
        }
        let Some(Some((n0, tail0))) = self.bm_with_rec(|r| {
            r.span.as_ref().map(|s| {
                (
                    r.start.nest_ptr,
                    s.graf.as_ref().map_or(r.start.tail, |g| g.tail),
                )
            })
        }) else {
            return;
        };
        if debug() {
            eprintln!(
                "boxmemo: span new_graf {k}: nest {} (call's {n0}), line {}",
                self.nest_ptr, self.line
            );
        }
        // (a box's paragraph skips stay on its list, and are taken at the
        // end; a paragraph inside one of the call's own boxes is the call's)
        if self.nest_ptr != 1 || n0 != 0 {
            return;
        }
        if k == 0 {
            // what the main vertical list got since the call, or since the
            // page builder's last run: only paragraph skips
            let mut glues = vec![];
            let mut q = self.bm_link(tail0);
            while q != 0 {
                if q >= self.hi_mem_min || self.mem[q as usize].hh().b0() != k::glue_node {
                    return self.bm_abort("OuterList");
                }
                let w = |i: i32| self.mem[(q + i) as usize].0;
                let spec = self.mem[(q + 1) as usize].hh().lh();
                if self.mem[(q + 1) as usize].hh().rh() != 0 {
                    return self.bm_abort("OuterList");
                }
                let sw = |i: i32| self.mem[(spec + i) as usize].0;
                // (glue of infinite shrink on a page that is not empty is
                // `build_page`'s error, whose context is the input stack:
                // a replay's is not the normal path's)
                if self.bm_infinite_shrink(spec) {
                    return self.bm_abort("Page");
                }
                glues.push(GlueRec {
                    p: q,
                    words: [w(0), w(1)],
                    spec,
                    spec_words: [sw(0), sw(1), sw(2), sw(3)],
                    pos: self.dl_side_pos(q),
                    sync: (OWN_TAG, self.bm_node_sync(q, None).1),
                });
                q = self.bm_link(q);
            }
            self.bm_with_rec(|r| {
                if let Some(s) = r.span.as_mut() {
                    s.in_graf_page = true;
                    let g = s.graf.get_or_insert(GrafNote {
                        glues: vec![],
                        tail: 0,
                        page: None,
                    });
                    g.glues.extend(glues);
                }
            });
        } else {
            self.bm_with_rec(|r| {
                if let Some(s) = r.span.as_mut() {
                    s.in_graf_page = false;
                }
            });
            // (the page builder took the contributions and fired nothing,
            // and no insertion is on the page: it read no insertion's
            // registers; each run read the same parameters)
            if self.output_active || self.bm_link(k::page_ins_head) != k::page_ins_head {
                return self.bm_abort("Page");
            }
            let page = self.bm_frame().page;
            let params = self.bm_page_params();
            let tail = self.nest[0].tail_field;
            let same = self
                .bm_with_rec(|r| {
                    let s = r.span.as_mut()?;
                    let at_call = s.params0 == params;
                    let g = s.graf.as_mut()?;
                    let same = at_call && g.page.as_ref().is_none_or(|(_, p)| *p == params);
                    g.page = Some((page, params));
                    g.tail = tail;
                    Some(same)
                })
                .flatten();
            if same != Some(true) {
                self.bm_abort("Page");
            }
        }
    }

    /// The paragraph skips a span appended to the main vertical list
    /// (§19.3), as a fragment: each specification as the replay must share
    /// it, decided now (the call's end, where the replay rebuilds them): the
    /// static ones, one an `eqtb` glue location, a sparse register or a
    /// font holds now with the same words, else the fragment's own -- when
    /// every reference to it is one of these nodes still on the page (one
    /// the page builder threw away is made again to be thrown away again).
    fn bm_graf_glues(&self, glues: &[GlueRec]) -> Result<crate::boxfrag::Frag, &'static str> {
        use crate::boxfrag::{Field, Frag, Node, Ref, Spec};
        let mut on_page = HashSet::new();
        let mut q = self.bm_link(k::page_head);
        while q != 0 && q != k::page_head {
            on_page.insert(q);
            q = self.bm_link(q);
        }
        let alive = |g: &GlueRec| {
            on_page.contains(&g.p)
                && self.mem[g.p as usize].hh().b0() == k::glue_node
                && self.mem[(g.p + 1) as usize].hh().lh() == g.spec
        };
        let same_words = |q: i32, w: &[u64; 4]| {
            (0..4).all(|i| {
                let x = self.mem[(q + i) as usize].0;
                // (word 0's link half is the reference count)
                if i == 0 {
                    x >> 32 == w[0] >> 32
                } else {
                    x == w[i as usize]
                }
            })
        };
        let mut f = Frag::default();
        let mut own: HashMap<i32, usize> = HashMap::new();
        for g in glues {
            let q = g.spec;
            let spec = if q <= LO_MEM_STAT_MAX {
                Spec::Static(q)
            } else if let Some(e) = (GLUE_BASE..LOCAL_BASE)
                .find(|&e| self.bm_eq(e).hh().rh() == q && same_words(q, &g.spec_words))
            {
                Spec::Eqtb(e)
            } else if let Some(n) = {
                let mut found = None;
                self.bm_sa_walk(k::glue_val, &mut |n, e| {
                    if found.is_none() && self.bm_link(e + 1) == q {
                        found = Some(n);
                    }
                });
                found.filter(|_| same_words(q, &g.spec_words))
            } {
                Spec::Sparse(k::glue_val, n)
            } else if let Some(i) = own.get(&q) {
                f.specs[*i].1 += 1;
                Spec::Own(*i)
            } else {
                let refs = glues.iter().filter(|x| x.spec == q && alive(x)).count();
                if alive(g) && self.mem[q as usize].hh().rh() as usize + 1 != refs {
                    // (shared with something not named: a register beyond
                    // `eqtb`'s, another list)
                    return Err("SharedGlue");
                }
                f.specs.push((g.spec_words, 1));
                own.insert(q, f.specs.len() - 1);
                Spec::Own(f.specs.len() - 1)
            };
            // (as `boxfrag` keeps a glue node: its first two words, the link
            // and both pointer fields set again; SyncTeX's two are
            // `get_node`'s)
            let words = vec![g.words[0] & !0xffff_ffffu64, 0];
            f.nodes.push(Node::Big {
                size: k::medium_node_size,
                copy: k::medium_node_size - 2,
                words,
                fields: vec![
                    Field {
                        word: 1,
                        left: true,
                        to: Ref::Spec(spec),
                    },
                    Field {
                        word: 1,
                        left: false,
                        to: Ref::Null,
                    },
                ],
            });
        }
        Ok(f)
    }

    /// What the page builder reads of `eqtb` when no insertion, no output
    /// routine and no error is involved (pdftex.web's `build_page` and
    /// `freeze_page_specs`, §19.3): `\vsize`, `\maxdepth`, `\topskip`
    /// (its glue on an empty page: width, stretch, shrink and the orders'
    /// word), e-TeX's `\savingvdiscards` (an item discarded on an empty page
    /// is kept in `page_disc` or freed), and what its printing reads:
    /// `\tracingpages` (the goal and the break costs), `\tracingonline`
    /// (`begin_diagnostic`) and `\newlinechar` (`print`, also for pdfTeX's
    /// "snap node being discarded").
    fn bm_page_params(&self) -> PageParams {
        let t = self.bm_eq(GLUE_BASE + k::top_skip_code).hh().rh();
        let w = |i: i32| self.mem[(t + i) as usize].int() as i64;
        let int = |c: i32| self.bm_eq(INT_BASE + c).int() as i64;
        [
            self.bm_eq(k::dimen_base + k::vsize_code).int() as i64,
            self.bm_eq(k::dimen_base + k::max_depth_code).int() as i64,
            int(k::tracing_pages_code),
            w(1),
            w(2),
            w(3),
            (self.mem[t as usize].0 >> 32) as i64,
            int(k::saving_vdiscards_code),
            int(k::tracing_online_code),
            int(k::new_line_char_code),
        ]
    }

    /// Glue specification `q` shrinks infinitely: on a page that is not
    /// empty, `build_page` (§1004) stops with "Infinite glue shrinkage
    /// found on current page".
    fn bm_infinite_shrink(&self, q: i32) -> bool {
        self.mem[q as usize].hh().b1() != k::normal && self.mem[(q + 3) as usize].int() != 0
    }

    /// Will the page builder, run on the main vertical list's
    /// contributions and then a paragraph's skips, fire nothing and take
    /// no insertion (§19.3)? A span begun
    /// there replays its run only then: its recording's paragraph was
    /// typeset with no output routine between. Sufficient, not necessary:
    /// no penalty that forces a break, no insertion, no glue of infinite
    /// shrink (an error, [`Globals::bm_infinite_shrink`]), no snap node
    /// (its glue is made from the page), and at every legal breakpoint
    /// (tex.web §1000: a glue after a box or the like, a kern, a penalty
    /// below 10000) the page's total, with every height, depth and natural
    /// width before it (each at least 0), past the goal by at most the
    /// shrink before it. Only beyond that is `b = awful_bad` (§1007), and
    /// with it `c`.
    fn bm_page_quiet(&self) -> bool {
        if self.output_active
            || self.bm_link(k::page_ins_head) != k::page_ins_head
            || self.insert_penalties >= k::inf_penalty
            || self.nest_ptr != 0
        {
            return false;
        }
        let sc = |p: i32| (self.mem[p as usize].int() as i64).max(0);
        // (`precedes_break`)
        let breaks_after = |t: i32| t < k::math_node;
        let empty = self.page_contents == k::empty;
        let (goal, mut h, mut shrink) = if empty {
            let t = self.bm_eq(GLUE_BASE + k::top_skip_code).hh().rh();
            (
                self.bm_eq(k::dimen_base + k::vsize_code).int() as i64,
                sc(t + 1),
                0,
            )
        } else {
            (self.page_so_far[0] as i64, 0, self.page_so_far[6] as i64)
        };
        h += self.page_so_far[1] as i64 + (self.page_so_far[7] as i64).max(0);
        // (before the page's first box nothing is a breakpoint, and glues,
        // kerns and penalties are dropped)
        let mut boxed = self.page_contents == k::box_there;
        let mut after_box = boxed && breaks_after(self.mem[self.page_tail as usize].hh().b0());
        let mut p = self.bm_link(CONTRIB_HEAD);
        let mut n = 0;
        while p != 0 {
            n += 1;
            if p >= self.hi_mem_min || n > 10_000 {
                return false;
            }
            let fits = h - shrink <= goal;
            let t = self.mem[p as usize].hh().b0();
            if t == k::hlist_node || t == k::vlist_node || t == k::rule_node {
                h += sc(p + 3) + sc(p + 2);
                boxed = true;
            } else if t == k::ins_node || (t == k::whatsit_node && self.bm_snaps(p)) {
                return false;
            } else if !boxed {
                // (dropped)
            } else if t == k::glue_node {
                let q = self.mem[(p + 1) as usize].hh().lh();
                if self.bm_infinite_shrink(q) || (after_box && !fits) {
                    return false;
                }
                h += sc(q + 1);
                shrink += self.mem[(q + 3) as usize].int() as i64;
            } else if t == k::kern_node {
                if !fits {
                    return false;
                }
                h += sc(p + 1);
            } else if t == k::penalty_node {
                let pi = self.mem[(p + 1) as usize].int();
                if pi <= -k::inf_penalty || (pi < k::inf_penalty && !fits) {
                    return false;
                }
            }
            after_box = boxed && breaks_after(t);
            if p == self.cur_list.tail_field {
                break;
            }
            p = self.bm_link(p);
        }
        // (of the paragraph's skips only the first can follow a box)
        !after_box || h - shrink <= goal
    }

    // -- blocks (§24) --------------------------------------------------------

    /// Whether an environment that begins here can be a block: on the main
    /// vertical list, on a page with a box on it (nothing is discarded, the
    /// goal is set), with nothing waiting to go on the page, no insertion
    /// there, and no output routine at work.
    fn bm_block_place(&self) -> bool {
        self.cur_list.mode_field == k::vmode
            && self.nest_ptr == 0
            && !self.output_active
            && self.page_contents == k::box_there
            && !self.bm_contrib_waits()
            && self.bm_link(k::page_ins_head) == k::page_ins_head
            && self.insert_penalties < k::inf_penalty
            && self.input_stack[(self.input_ptr - 1).max(0) as usize].state_field != TOKEN_LIST
    }

    /// `\pagegoal`, `\pagetotal`, .., `\pagedepth` (`page_so_far`), and the
    /// maximum depth the page began with (`page_max_depth`), by which the
    /// next deep box moves the total.
    fn bm_page_sums(&self) -> [i32; 9] {
        std::array::from_fn(|i| match i {
            8 => self.page_max_depth,
            _ => self.page_so_far[i],
        })
    }

    fn bm_block_start(&self) -> BlockStart {
        let file = &self.input_stack[(self.input_ptr - 1).max(0) as usize];
        let g = self.last_glue;
        BlockStart {
            skip: (g != k::max_halfword).then(|| self.bm_glue_fields(g)),
            kern: self.last_kern,
            penalty: self.last_penalty,
            node_type: self.last_node_type,
            pg: self.cur_list.pg_field,
            pack: self.ls_pack_tag == file.synctex_tag_field,
        }
    }

    /// Whether the page is as a block's entry saw it, and would not end in
    /// the block (an entry that is none: yes).
    fn bm_block_holds(&self, b: Option<&Block>) -> bool {
        b.is_none_or(|b| {
            self.host.bm.block_offer
                && b.start == self.bm_block_start()
                && b.page.is_none_or(|p| p == self.bm_page_sums())
                && self.bm_block_quiet(&b.items)
        })
    }

    /// Whether the page builder, given `items` on the page as it is now,
    /// would not end it: tex.web §1000-§1007 with the page's own sums. It
    /// ends a page at a legal breakpoint where the page is past its goal by
    /// more than it can shrink (`b=awful_bad`), and at a penalty that
    /// forces a break.
    fn bm_block_quiet(&self, items: &[PageItem]) -> bool {
        let p = self.bm_page_sums().map(|x| x as i64);
        let (goal, mut total, mut shrink, mut depth) = (p[0], p[1], p[6], p[7]);
        let max_depth = p[8];
        // (`precedes_break(page_tail)`)
        let mut after_box = self.mem[self.page_tail as usize].hh().b0() < k::math_node;
        for (i, &x) in items.iter().enumerate() {
            let breaks = match x {
                PageItem::Glue(..) => after_box,
                PageItem::Kern(_) => matches!(items.get(i + 1), Some(PageItem::Glue(..))),
                PageItem::Penalty(p) if p <= -k::inf_penalty => return false,
                PageItem::Penalty(p) => p < k::inf_penalty,
                _ => false,
            };
            if breaks && total - goal > shrink {
                return false;
            }
            match x {
                PageItem::Box(h, d) => {
                    total += depth + h as i64;
                    depth = d as i64;
                }
                PageItem::Glue(w, s) => {
                    shrink += s as i64;
                    total += depth + w as i64;
                    depth = 0;
                }
                PageItem::Kern(w) => {
                    total += depth + w as i64;
                    depth = 0;
                }
                PageItem::Mark | PageItem::Penalty(_) => {}
            }
            if depth > max_depth {
                total += depth - max_depth;
                depth = max_depth;
            }
            after_box = matches!(x, PageItem::Box(..) | PageItem::Mark);
        }
        true
    }

    /// The page after a block's recording: the same page, still open, with
    /// the parameters the page builder read at the call.
    fn bm_block_page_ok(&mut self) -> bool {
        let params = self.bm_page_params();
        let now = [self.insert_penalties, self.dead_cycles, self.total_pages];
        !self.output_active
            && self.page_contents == k::box_there
            && self.bm_link(k::page_ins_head) == k::page_ins_head
            && self.bm_with_rec(|r| {
                let s = r.span.as_ref()?;
                Some(s.params0 == params && s.block.as_ref()?.pages == now)
            }) == Some(Some(true))
    }

    /// How many nodes of the page `best_page_break` stands after; `None`
    /// where it is not on it.
    fn bm_break_place(&self) -> Option<usize> {
        std::iter::successors(Some(self.bm_link(PAGE_HEAD)), |&p| {
            Some(self.bm_link(p)).filter(|&q| p != 0 && q != PAGE_HEAD)
        })
        .take_while(|&p| p != 0)
        .position(|p| p == self.best_page_break)
    }

    /// Node `p` as the page builder reads it.
    fn bm_page_item(&self, p: i32) -> Result<PageItem, &'static str> {
        if p >= self.hi_mem_min {
            return Err("Page");
        }
        let int = |i: i32| self.mem[(p + i) as usize].int();
        Ok(match self.mem[p as usize].hh().b0() {
            // (width, depth, height)
            t if t == k::hlist_node || t == k::vlist_node || t == k::rule_node => {
                PageItem::Box(int(3), int(2))
            }
            t if t == k::whatsit_node && !self.bm_snaps(p) => PageItem::Mark,
            t if t == k::glue_node => {
                let q = self.mem[(p + 1) as usize].hh().lh();
                if self.bm_infinite_shrink(q) {
                    return Err("Page");
                }
                PageItem::Glue(
                    self.mem[(q + 1) as usize].int(),
                    self.mem[(q + 3) as usize].int(),
                )
            }
            t if t == k::kern_node => PageItem::Kern(int(1)),
            t if t == k::penalty_node => PageItem::Penalty(int(1)),
            _ => return Err("Page"),
        })
    }

    /// The word that holds node `p`'s SyncTeX line, if it has one.
    fn bm_sync_line(&self, p: i32) -> Option<i32> {
        if p >= self.hi_mem_min {
            return None;
        }
        let t = self.mem[p as usize].hh().b0();
        let size = if t == k::hlist_node || t == k::vlist_node || t == k::unset_node {
            k::box_node_size
        } else if t == k::rule_node {
            k::rule_node_size
        } else if t == k::glue_node
            || t == k::kern_node
            || t == k::math_node
            || t == k::penalty_node
        {
            k::medium_node_size
        } else {
            return None;
        };
        Some(p + size - 1)
    }

    /// Node `p`'s SyncTeX fields ([`Synced`]), `own` the span's tag.
    fn bm_node_sync(&self, p: i32, own: Option<i32>) -> (i32, i32) {
        let Some(w) = self.bm_sync_line(p) else {
            return (OWN_TAG, 0);
        };
        let (tag, line) = (self.mem[(w - 1) as usize].int(), self.mem[w as usize].int());
        (if own == Some(tag) { OWN_TAG } else { tag }, line)
    }

    /// Give the nodes a span's replay rebuilt (in `bm_nodes`'s order) the
    /// SyncTeX fields the normal path gave them.
    fn bm_put_lines(&mut self, at: &[i32], lines: &[(i32, i32)]) {
        for (&p, &(t, l)) in at.iter().zip(lines) {
            if let Some(w) = self.bm_sync_line(p) {
                if t != OWN_TAG {
                    self.mem[(w - 1) as usize].set_int(t);
                }
                self.mem[w as usize].set_int(l);
            }
        }
    }

    /// What a block's recording left on the main vertical list: the nodes
    /// after the call's `page_tail`, on the page and then waiting to go
    /// there.
    #[allow(clippy::type_complexity)]
    fn bm_block_take(
        &mut self,
        rec: &Rec,
        copied: &[i32],
        own: Option<i32>,
        tags: Option<&[i32]>,
    ) -> Result<(Option<crate::boxfrag::Frag>, Positions, Synced, Block), &'static str> {
        let span = rec.span.as_ref().ok_or("Page")?;
        let here = span.here;
        let b = span.block.as_ref().ok_or("Page")?;
        let first = self.bm_link(b.page_tail);
        let waiting = self.bm_link(CONTRIB_HEAD);
        let mut items = vec![];
        let (mut q, mut last) = (first, b.page_tail);
        while q != 0 {
            items.push(self.bm_page_item(q)?);
            last = q;
            q = self.bm_link(q);
        }
        // (a kern the page builder took only because something followed it:
        // a replay's run would leave it waiting)
        let kern = waiting != 0 && matches!(items.last(), Some(PageItem::Kern(_)));
        if last != self.page_tail || kern {
            return Err("Page");
        }
        let block = Block {
            start: b.start,
            page: b.page_read.then_some(b.page0),
            items,
            pg: self.cur_list.pg_field,
            pack: self.ls_pack_tag
                == if self.input_ptr == span.f {
                    self.cur_input.synctex_tag_field
                } else {
                    self.input_stack[span.f as usize].synctex_tag_field
                },
        };
        if first == 0 && waiting == 0 {
            return Ok((None, vec![], vec![], block));
        }
        // (one list while it is taken; and `last_glue`'s own reference,
        // which the page builder makes again, is not another list's)
        self.mem[last as usize].set_hh_rh(waiting);
        let glue = Some(self.last_glue).filter(|&g| g != k::max_halfword);
        if let Some(g) = glue {
            let n = self.bm_link(g) - 1;
            self.mem[g as usize].set_hh_rh(n);
        }
        let list = if first != 0 { first } else { waiting };
        let frag = self.frag_take_span(list, 0, &[], copied, &rec.new_objs, tags);
        let mut at = vec![];
        self.bm_nodes(list, copied, &mut at);
        if let Some(g) = glue {
            let n = self.bm_link(g) + 1;
            self.mem[g as usize].set_hh_rh(n);
        }
        self.mem[last as usize].set_hh_rh(0);
        let lines = at.iter().map(|&p| self.bm_node_sync(p, own)).collect();
        let pos = if crate::displaylist::enabled() {
            at.iter().map(|&p| self.bm_pos(p, here)).collect()
        } else {
            vec![]
        };
        Ok((Some(frag?), pos, lines, block))
    }

    /// A block's replay, its nodes appended to the contribution list: the
    /// page builder takes those it took on the normal path, in one run
    /// (it keeps nothing between runs but the page's own state).
    fn bm_block_page(&mut self, b: &Block) {
        self.cur_list.pg_field = b.pg;
        if b.pack {
            self.ls_pack_tag = self.cur_input.synctex_tag_field;
        }
        if b.items.is_empty() {
            return;
        }
        let mut last = CONTRIB_HEAD;
        for _ in &b.items {
            last = self.bm_link(last);
        }
        let (rest, tail) = (self.bm_link(last), self.cur_list.tail_field);
        self.mem[last as usize].set_hh_rh(0);
        self.cur_list.tail_field = last;
        self.build_page();
        assert!(
            self.page_tail == last && self.bm_link(CONTRIB_HEAD) == 0 && !self.output_active,
            "boxmemo: a replayed block's page is not the normal path's"
        );
        if rest != 0 {
            self.mem[CONTRIB_HEAD as usize].set_hh_rh(rest);
            self.cur_list.tail_field = tail;
        }
    }

    /// Whether a block that found no entry is offered with the text it had
    /// at its last offer: the environment being edited is not recorded at
    /// every key, only one that stays as it is.
    fn bm_block_settled(&mut self, cs: i32, place: u64) -> bool {
        let Some(text) = self.bm_block_text() else {
            return false;
        };
        ST.with(|s| {
            let mut s = s.borrow_mut();
            // (`bm_span_fruitful` tells one text from another by it)
            s.span_lines = Some(text);
            if s.fruit.len() >= FRUITLESS_PLACES && !s.fruit.contains_key(&(cs, place)) {
                s.fruit.clear();
            }
            let f = s.fruit.entry((cs, place)).or_default();
            f.text.replace(text) == Some(text)
        })
    }

    /// A hash of the block's lines, from its `\begin` to the first
    /// `\end` of the same name; `None` if there is none within
    /// [`MAX_BLOCK_LINES`].
    fn bm_block_text(&mut self) -> Option<u64> {
        use std::hash::{Hash, Hasher};
        let fl = self.input_stack[(self.input_ptr - 1) as usize];
        let mut arg = vec![];
        if !self.bm_tokens(self.param_stack[(self.param_ptr - 1) as usize], &mut arg) {
            return None;
        }
        let end: Vec<u8> = (b"\\end{".iter().copied())
            .chain(arg.iter().map(|&t| (t % 256) as u8))
            .chain(*b"}")
            .collect();
        let ends = |l: &[u8]| l.windows(end.len()).any(|w| w == end);
        let line: Vec<u8> = (fl.loc_field..=fl.limit_field)
            .map(|j| self.buffer[j as usize] as u8)
            .collect();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        line.hash(&mut h);
        if ends(&line) {
            return Some(h.finish());
        }
        let file = &mut self.input_file[(fl.index_field - 1) as usize];
        let mut n = 32;
        loop {
            let next = file.peek_lines(n)?;
            if let Some(i) = next.iter().position(|(l, _)| ends(l)) {
                next[..=i].hash(&mut h);
                return Some(h.finish());
            }
            if next.len() < n || n >= MAX_BLOCK_LINES {
                return None;
            }
            n *= 4;
        }
    }

    /// Whatsit `p` is a snap node (pdfTeX's `\\pdfsnapy`, `\\pdfsnapycomp`).
    fn bm_snaps(&self, p: i32) -> bool {
        let s = self.mem[p as usize].hh().b1();
        s == k::pdf_snapy_node || s == k::pdf_snapy_comp_node
    }

    /// A token list's F (§19.10): the tokens the span read from it, from
    /// `loc` at the call to `loc` now, and the arguments its macro
    /// parameters (`out_param`) name: get_next pushes `param_stack[limit +
    /// n - 1]` (tex.web §359), a list the span reads as its own, so its
    /// tokens are part of the key ([`SpanEntry::params`]). A parameter of
    /// any other kind of list, or an argument too long to keep, is refused.
    #[allow(clippy::type_complexity)]
    fn bm_span_toks(
        &self,
        s: &SpanRec,
    ) -> Result<(Option<Vec<i32>>, Vec<(i32, Vec<i32>)>), &'static str> {
        let Some((_, loc0)) = s.toks else {
            return Ok((None, vec![]));
        };
        if let Some(read) = &s.ended {
            return Ok(read.clone());
        }
        let l = if self.input_ptr == s.f {
            self.cur_input
        } else {
            self.input_stack[s.f as usize]
        };
        let mut v = vec![];
        let mut params: Vec<(i32, Vec<i32>)> = vec![];
        let mut q = loc0;
        while q != l.loc_field {
            if q == 0 || v.len() >= 1 << 20 {
                return Err("SpanToks");
            }
            let t = self.bm_info(q);
            if t < k::cs_token_flag && t / 256 == k::out_param {
                let n = t % 256;
                if !params.iter().any(|(m, _)| *m == n) {
                    let mut arg = vec![];
                    if l.index_field != k::macro_
                        || !(1..=9).contains(&n)
                        || l.limit_field + n > self.param_ptr
                        || !self
                            .bm_tokens(self.param_stack[(l.limit_field + n - 1) as usize], &mut arg)
                    {
                        return Err("SpanParam");
                    }
                    params.push((n, arg));
                }
            }
            v.push(t);
            q = self.bm_link(q);
        }
        params.sort_unstable_by_key(|(n, _)| *n);
        Ok((Some(v), params))
    }

    /// Whether the arguments a span's `out_param` tokens name
    /// ([`SpanEntry::params`]) are those of the macro level `fl` now.
    fn bm_span_params_hold(
        &self,
        fl: &crate::generated::types::in_state_record,
        params: &[(i32, Vec<i32>)],
    ) -> bool {
        params.iter().all(|(n, want)| {
            let i = fl.limit_field + n - 1;
            if fl.index_field != k::macro_ || i < 0 || i >= self.param_ptr {
                return false;
            }
            let mut p = self.param_stack[i as usize];
            for &x in want {
                if p == 0 || self.bm_info(p) != x {
                    return false;
                }
                p = self.bm_link(p);
            }
            p == 0
        })
    }

    /// Where a span's recording leaves its file level (§19).
    fn bm_span_end(&self, s: &SpanRec, files: bool) -> SpanEnd {
        let l = if self.input_ptr == s.f {
            self.cur_input
        } else {
            self.input_stack[s.f as usize]
        };
        if s.toks.is_some() {
            // (a token list: its tokens, `bm_span_toks`; reading it moves
            // nothing in the buffer or the file, and the buffer's high mark
            // is counted from 0)
            return SpanEnd {
                buf: vec![],
                loc: 0,
                limit: 0,
                state: TOKEN_LIST,
                first: 0,
                // (`\\read`'s line, the buffer's at `first`)
                last: files.then_some(self.last - self.first),
                max_buf: (self.max_buf_stack > s.max_buf).then_some(self.max_buf_stack),
                max_buf0: s.max_buf,
                line: self.line,
                journal: self
                    .bm_span_journal(s.level(), s.line0, s.journal)
                    .unwrap_or_default(),
            };
        }
        let st = l.start_field;
        let read = !s.file.lines.is_empty();
        SpanEnd {
            // (the last line read, which `bm_span_pick` compared with the
            // file; a span that read none leaves the line it began on as it
            // was, and the text before the call is not in the key: a replay
            // must not put the recorded run's back, which an error's context
            // prints)
            buf: if read {
                (st..=l.limit_field)
                    .map(|j| self.buffer[j as usize])
                    .collect()
            } else {
                vec![]
            },
            loc: l.loc_field - st,
            limit: l.limit_field - st,
            state: l.state_field,
            first: self.first - st,
            last: (read || files).then_some(self.last - st),
            max_buf: (self.max_buf_stack > s.max_buf).then_some(self.max_buf_stack - st),
            max_buf0: s.max_buf - st,
            line: self.line,
            journal: self
                .bm_span_journal(s.level(), s.line0, s.journal)
                .unwrap_or_default(),
        }
    }

    /// What the recording printed between `start` and `end` (§32); `None`
    /// where a replay could not say it again: something other than the
    /// terminal or the log was written, there is no captured terminal to
    /// take it from, `selector` changed, an error was reported, or a note
    /// holds more than the key does.
    fn bm_said(&mut self, start: &Frame, end: &Frame) -> Option<Box<Said>> {
        let ((f0, t0, l0, c0, x0), (f1, t1, l1, c1, x1)) = (start.outputs, end.outputs);
        let ((sel0, n0, w0, e0), (sel1, _, w1, e1)) = (start.said, end.said);
        if x0 != x1
            || (sel0, e0) != (sel1, e1)
            || !crate::system::terminal_captured()
            || !(k::term_only..=k::term_and_log).contains(&sel0)
        {
            return None;
        }
        let (line0, toks) = self.bm_with_rec(|r| {
            let s = r.span.as_ref()?;
            Some((s.line0, s.toks.is_some()))
        })??;
        // (a token list's: the notes show the levels below it)
        if toks && !crate::diag::notes_from(n0).is_empty() {
            return None;
        }
        let log = self.log_file.written(l0, l1)?;
        let term = crate::system::terminal_slice(c0, c1);
        let any = |at: i32, text: &[u8]| {
            if at > 0 && text.first().is_none_or(|&b| b == b'\n') {
                -1
            } else {
                at
            }
        };
        let mut notes = vec![];
        for n in crate::diag::notes_from(n0) {
            let mut n = (*n).clone();
            // (the key holds the span's first line from `loc` on, and no
            // place where a macro was defined: a package's stays, and so
            // does one in the span's other lines)
            let in_key = n.pos.as_ref().is_some_and(|p| p.line > line0);
            let defs = n.frames.iter().filter_map(|f| f.def.as_ref());
            let file = n.pos.as_ref().map(|p| &p.file);
            let stays = |p: &crate::diag::Pos| {
                (Some(&p.file) == file && (line0 + 1..=self.line).contains(&p.line))
                    || p.file.first() == Some(&b'/') && p.file.windows(6).any(|w| w == b"/texmf")
            };
            if !in_key || !defs.into_iter().all(stays) || n.at < c0 {
                return None;
            }
            let at = [n.first, n.last].map(|(s, c)| crate::displaylist::span_place(s, c));
            (n.at, n.end) = (n.at - c0, n.end - c0);
            (n.first, n.last) = Default::default();
            notes.push((n, at));
        }
        Some(Box::new(Said {
            at: (any(f0, &log), any(t0, &term)),
            after: (f1, t1),
            log,
            term,
            selector: sel0,
            history: start.errors.1,
            history1: self.history,
            notes,
            warnings: w1 - w0,
        }))
    }

    /// Whether what a span printed is what it would print here.
    fn bm_said_holds(&self, t: &Said) -> bool {
        let at = |want: i32, now: i32| if want < 0 { now > 0 } else { now == want };
        (self.selector, self.history) == (t.selector, t.history)
            && at(t.at.0, self.file_offset)
            && at(t.at.1, self.term_offset)
    }

    /// The recording comes to use an input stream (`\openin`, `\closein`,
    /// `\read`, `\ifeof`): whether it may, as a span's that found all of
    /// them closed (§34).
    fn bm_streams(&mut self) -> bool {
        let closed = self.bm_streams_closed();
        self.bm_with_rec(|r| {
            if r.span.is_some() && (closed || r.files.is_some()) {
                r.files.get_or_insert_default();
            }
            r.files.is_some()
        }) == Some(true)
    }

    /// Every input stream `\read` can take a line from is closed.
    fn bm_streams_closed(&self) -> bool {
        (0..16).all(|n| self.read_open[n] == k::closed)
    }

    /// `\ifeof n`, during a recording. (18 is `\write18`'s switch.)
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_eof(&mut self, n: i32) {
        if n > 15 || !self.bm_streams() {
            self.bm_abort("Stream");
        }
    }

    /// `\read` is about to take a line of stream `m`, during a recording:
    /// only from a file, which the call opened then (`bm_streams`).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_read_ln(&mut self, m: i32) {
        if m > 15 || self.read_open[m as usize] == k::closed {
            self.bm_abort("Stream");
        }
    }

    /// `\openin n` looked `name_of_file` up during a recording, and opened
    /// it if it is there (§34).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_open_in(&mut self, n: i32) {
        let found = self.read_open[n as usize] != k::closed;
        let path = self.read_file[n as usize].opened_path().map(str::to_string);
        // (a pipe has no path; the string being built is `bm_note_new_cs`'s)
        if found != path.is_some() || self.pool_ptr != self.str_start[self.str_ptr as usize] {
            return self.bm_abort("Stream");
        }
        let held = match path.map(std::fs::read) {
            Some(Ok(v)) => Some(v.into()),
            Some(Err(_)) => return self.bm_abort("Stream"),
            None => None,
        };
        let (mut name, mut strs) = (vec![], vec![]);
        for s in [self.cur_area, self.cur_name, self.cur_ext] {
            let at = |i: i32| self.str_start[i as usize] as usize;
            if s >= 256 {
                strs.push(s);
                name.extend_from_slice(&self.str_pool[at(s)..at(s + 1)]);
            }
        }
        name.retain(|&c| c != i32::from(b'"'));
        let file: DataFile = (self.bm_file_name(), held);
        let logged = self.bm_with_rec(|r| {
            let s0 = r.start.strings.0;
            for s in strs {
                if s >= s0 && !r.strs.contains(&s) {
                    r.strs.push(s);
                }
            }
            let files = r.files.get_or_insert_default();
            files.push(file);
            files
                .iter()
                .filter_map(|f| f.1.as_ref())
                .map(|b| b.len())
                .sum::<usize>()
                <= MAX_DATA_BYTES
                && r.log(Op::OpenIn { name })
        });
        if logged == Some(false) {
            self.bm_abort("Log");
        }
    }

    /// `\immediate`, during a recording, before the command it takes:
    /// `\write` alone, which `flashtex_bm_write` checks.
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_immediate(&mut self) {
        if (self.cur_cmd, self.cur_chr) != (k::extension, k::write_node) {
            self.bm_abort("Command");
        }
    }

    /// `write_out` writes to stream `j` during a recording, or a replay
    /// inside one does. It runs no command (18).
    #[cold]
    #[inline(never)]
    pub fn flashtex_bm_write(&mut self, j: i32) {
        if j == 18 {
            self.bm_abort("Command");
        } else if self.write_open[j as usize] {
            // (a macro's own recording keeps no text)
            let j = j as usize;
            let known = self.bm_with_rec(|r| {
                let known = r.wrote.iter().any(|w| w.0 == j);
                r.span.is_some().then_some(known)
            });
            match (known.flatten(), self.write_file[j].output_len()) {
                (Some(true), _) => {}
                (Some(false), Some(n)) => {
                    self.bm_with_rec(|r| r.wrote.push((j, n)));
                }
                _ => self.bm_abort("Write"),
            }
        } else if j < 16 {
            self.bm_with_rec(|r| r.unopened |= 1 << j);
        }
    }

    /// `name_of_file`, without the spaces after it.
    fn bm_file_name(&self) -> Vec<u8> {
        self.name_of_file[..self.name_length as usize].to_vec()
    }

    /// A replay's `\openin` of `name` ([`Op::OpenIn`]): `scan_file_name`'s
    /// strings from the characters it was given, and the file looked up,
    /// opened and closed.
    fn bm_open_in(&mut self, name: &[i32]) {
        let save = self.stop_at_space;
        self.stop_at_space = false;
        self.begin_name();
        for &c in name {
            self.more_name(c);
        }
        self.stop_at_space = save;
        self.end_name();
        self.pack_file_name(self.cur_name, self.cur_area, self.cur_ext);
        self.set_tex_input_type(false);
        let mut f = std::mem::take(&mut self.read_file[0]);
        if self.kpse_in_name_ok() && self.a_open_in(&mut f) {
            self.read_open[0] = k::just_open;
        }
        self.read_file[0] = f;
        if self.bm_rec_on {
            // (every stream is closed: `bm_files_now`, or this recording's
            // own replays inside it)
            if self.bm_streams() {
                self.flashtex_bm_open_in(0);
            } else {
                self.bm_abort("Stream");
            }
        }
        if self.read_open[0] != k::closed {
            let mut f = std::mem::take(&mut self.read_file[0]);
            self.a_close(&mut f);
            self.read_file[0] = f;
            self.read_open[0] = k::closed;
        }
    }

    /// What the files the spans of `cs` with key hash `hash` opened hold
    /// now, each looked up as `\openin` would here; `None` where an input
    /// stream is open.
    fn bm_files_now(&mut self, cs: i32, hash: u64) -> Option<Vec<DataFile>> {
        let mut names: Vec<Vec<u8>> = ST.with(|s| {
            let s = s.borrow();
            let at = s.index.get(&cs).and_then(|ix| ix.get(&hash));
            at.into_iter()
                .flatten()
                .filter_map(|&i| s.store.get(&cs)?[i].span.as_ref()?.files.as_ref())
                .flatten()
                .map(|f| f.0.clone())
                .collect()
        });
        if !self.bm_streams_closed() {
            return None;
        }
        names.sort_unstable();
        names.dedup();
        if names.is_empty() {
            return Some(vec![]);
        }
        let (save, len) = (self.name_of_file.to_vec(), self.name_length);
        let mut now = vec![];
        for name in names {
            self.name_of_file.fill(b' ');
            self.name_of_file[..name.len()].copy_from_slice(&name);
            self.name_length = name.len() as i32;
            self.set_tex_input_type(false);
            let mut f = Default::default();
            let mut held = None;
            if self.kpse_in_name_ok() && self.a_open_in(&mut f) {
                held = f.opened_path().and_then(|p| std::fs::read(p).ok());
                self.a_close(&mut f);
            }
            now.push((name, held.map(Into::into)));
        }
        self.name_of_file.copy_from_slice(&save);
        self.name_length = len;
        Some(now)
    }

    /// Entry `i` of `cs` is replayed: write what it wrote to files, and
    /// print what it printed.
    fn bm_say(&mut self, cs: i32, i: usize) {
        let (said, wrote) = ST.with(|s| {
            let s = &mut *s.borrow_mut();
            let Some(span) = s.store.get(&cs).and_then(|v| v.get(i)?.span.as_ref()) else {
                return Default::default();
            };
            if let Some(r) = &mut s.rec {
                r.unopened |= span.unopened;
                r.scanned |= span.end.last.is_some();
            }
            (span.said.clone(), span.wrote.clone())
        });
        for (j, text) in wrote {
            if self.bm_rec_on {
                self.flashtex_bm_write(j as i32);
            }
            for b in text {
                crate::system::wr_char(&mut self.write_file[j], b);
            }
        }
        let Some(t) = said else { return };
        let from = crate::system::terminal_len();
        for &b in &t.log {
            crate::system::wr_char(&mut self.log_file, b);
        }
        for &b in &t.term {
            crate::system::wr_char(&mut self.term_out, b);
        }
        (self.file_offset, self.term_offset) = t.after;
        self.history = t.history1;
        let notes: Vec<_> = (t.notes.into_iter())
            .map(|(mut n, at)| {
                (n.at, n.end) = (n.at + from, n.end + from);
                [n.first, n.last] = at.map(crate::displaylist::place_span);
                std::sync::Arc::new(n)
            })
            .collect();
        crate::diag::append(&notes, 0);
        crate::diag::set_warnings(crate::diag::warnings() + t.warnings);
    }

    /// The line-shift journal's entries since `mark`, each a read of the
    /// span's file level's line (its SyncTeX tag, the file), as its line's
    /// distance from the span's first line; `None` when one is not, or a
    /// checkpoint took some (§19.4).
    fn bm_span_journal(&self, f: i32, line0: i32, mark: u64) -> Option<Vec<i32>> {
        let l = if self.input_ptr == f {
            self.cur_input
        } else {
            self.input_stack[f as usize]
        };
        crate::lineshift::journal_since(mark)?
            .iter()
            .map(|r| (r.known && r.tag == l.synctex_tag_field).then_some(r.line - line0))
            .collect()
    }

    /// The nodes of list `p` in pre-order, character nodes included,
    /// through boxes' lists, leaders, ligatures' characters and
    /// discretionaries' texts, as `boxfrag` keeps them; a hole and what it
    /// holds left out (its nodes are not the call's).
    fn bm_nodes(&self, mut p: i32, holes: &[i32], out: &mut Vec<i32>) {
        while p != 0 {
            if !holes.contains(&p) {
                out.push(p);
                if p < self.hi_mem_min {
                    let t = self.mem[p as usize].hh().b0();
                    let w1 = self.mem[(p + 1) as usize].hh();
                    if t == k::hlist_node || t == k::vlist_node || t == k::unset_node {
                        self.bm_nodes(self.mem[(p + 5) as usize].hh().rh(), holes, out);
                    } else if t == k::glue_node || t == k::ligature_node {
                        self.bm_nodes(w1.rh(), holes, out);
                    } else if t == k::margin_kern_node {
                        self.bm_nodes(self.mem[(p + 2) as usize].hh().lh(), holes, out);
                    } else if t == k::disc_node {
                        self.bm_nodes(w1.lh(), holes, out);
                        self.bm_nodes(w1.rh(), holes, out);
                    } else if (k::ord_noad..=k::inner_noad).contains(&t)
                        || t == k::under_noad
                        || t == k::over_noad
                        || t == k::vcenter_noad
                    {
                        // (`boxfrag`'s noads: a field's sub-box or sub-list)
                        for w in 1..=3 {
                            let f = self.mem[(p + w) as usize].hh();
                            if f.rh() == k::sub_box || f.rh() == k::sub_mlist {
                                self.bm_nodes(f.lh(), holes, out);
                            }
                        }
                    }
                }
            }
            p = self.bm_link(p);
        }
    }

    /// Give the nodes of the lists a replay rebuilt (in `bm_nodes`'s order)
    /// the source positions the normal path gave them.
    fn bm_put_positions(&mut self, at: &[i32], pos: &[crate::displaylist::SidePos]) {
        if at.len() != pos.len() {
            debug_assert!(
                false,
                "boxmemo: a span's nodes and positions differ in number"
            );
            return;
        }
        for (&p, &v) in at.iter().zip(pos) {
            self.dl_side_put(p, v);
        }
    }

    /// A span's replay leaves its file level as the normal path did: the
    /// `n` lines it read are read again (as `input_ln` reads them) and the
    /// level's buffer, positions and state, `first`, `last` and `line` set.
    /// The file level is the current one (the body is popped).
    fn bm_span_forward(&mut self, n: usize, end: &SpanEnd) {
        let index = self.cur_input.index_field;
        assert!(
            self.cur_input.state_field != TOKEN_LIST && index >= 1,
            "boxmemo: a span's file level is not the current level"
        );
        let ok = self.input_file[(index - 1) as usize].skip_lines(n);
        assert!(ok, "boxmemo: a span's file ended before its lines");
        let st = self.cur_input.start_field;
        for (j, &v) in end.buf.iter().enumerate() {
            self.buffer[st as usize + j] = v;
        }
        self.cur_input.loc_field = st + end.loc;
        self.cur_input.limit_field = st + end.limit;
        self.cur_input.state_field = end.state;
        self.first = st + end.first;
        if let Some(l) = end.last {
            self.last = st + l;
        }
        if let Some(m) = end.max_buf {
            self.max_buf_stack = self.max_buf_stack.max(st + m);
        }
        self.line = end.line;
        // (each line `input_ln` read counts towards the next checkpoint)
        if self.arena.extra.is_some() {
            SPAN_FORWARD.with(|c| c.set(true));
            for _ in 0..n {
                self.maybe_request_timed_checkpoint(None);
            }
            SPAN_FORWARD.with(|c| c.set(false));
        }
    }

    /// A token list's F (§19.10): a span's replay leaves it as the normal
    /// path did, `n` tokens further on (the body is popped).
    fn bm_span_forward_toks(&mut self, n: usize, end: &SpanEnd) {
        assert!(
            self.cur_input.state_field == TOKEN_LIST,
            "boxmemo: a span's token list is not the current level"
        );
        for _ in 0..n {
            let q = self.cur_input.loc_field;
            assert!(
                q != 0,
                "boxmemo: a span's token list ended before its tokens"
            );
            self.cur_input.loc_field = self.bm_link(q);
        }
        if let Some(l) = end.last {
            self.last = self.first + l;
        }
        if let Some(m) = end.max_buf {
            self.max_buf_stack = self.max_buf_stack.max(m);
        }
        self.line = end.line;
    }

    // -- replay --------------------------------------------------------------

    fn bm_make_list(&mut self, toks: &[i32]) -> i32 {
        let head = self.get_avail();
        self.mem[head as usize].set_hh_lh(0);
        let mut q = head;
        for &t in toks {
            let n = self.get_avail();
            self.mem[n as usize].set_hh_lh(t);
            self.mem[q as usize].set_hh_rh(n);
            q = n;
        }
        self.mem[q as usize].set_hh_rh(0);
        head
    }

    /// The `equiv` a recorded value stands for now.
    fn bm_value(&mut self, v: &Val) -> (Option<i32>, i32) {
        match v {
            Val::Word(w) | Val::Plain(w) => (None, *w),
            Val::StaticGlue(e) => {
                let r = self.bm_link(*e) + 1;
                self.mem[*e as usize].set_hh_rh(r);
                (None, *e)
            }
            Val::FreshGlue(f) => {
                let q = self.get_node(GLUE_SPEC_SIZE);
                self.mem[q as usize].set_hh_rh(0);
                self.mem[q as usize].set_hh_b0(f[3]);
                self.mem[q as usize].set_hh_b1(f[4]);
                self.mem[(q + 1) as usize].set_int(f[0]);
                self.mem[(q + 2) as usize].set_int(f[1]);
                self.mem[(q + 3) as usize].set_int(f[2]);
                (None, q)
            }
            Val::FreshList(l) => (None, self.bm_make_list(l)),
            Val::Shared(id, l) => match SHARED.with(|s| s.borrow().get(id).copied()) {
                Some(e) => {
                    // (`add_token_ref`, as the normal path's `\let`)
                    let r = self.bm_info(e) + 1;
                    self.mem[e as usize].set_hh_lh(r);
                    (None, e)
                }
                None => {
                    let e = self.bm_make_list(l);
                    SHARED.with(|s| s.borrow_mut().insert(*id, e));
                    (None, e)
                }
            },
            Val::GlueFrom(a, b) => {
                let e = if *a > 0 {
                    self.bm_eq(*a).hh().rh()
                } else if *a == 0 {
                    // (the key holds it: `font_glues`)
                    self.font_glue[*b as usize]
                } else {
                    self.find_sa_element(-*a, *b, false);
                    let q = self.cur_ptr;
                    if q == 0 {
                        k::zero_glue
                    } else {
                        self.bm_link(q + 1)
                    }
                };
                let r = self.bm_link(e) + 1;
                self.mem[e as usize].set_hh_rh(r);
                (None, e)
            }
            Val::LetCs(src) => {
                let w = self.bm_eq(*src).hh();
                let (t, e) = (w.b0(), w.rh());
                if (CALL..=LONG_OUTER_CALL).contains(&t) && e != 0 {
                    let r = self.bm_info(e) + 1;
                    self.mem[e as usize].set_hh_lh(r);
                } else if (t == REGISTER || t == TOKS_REGISTER) && e > LO_MEM_STAT_MAX {
                    // sa_ref(e) = info(e+1)
                    let r = self.bm_info(e + 1) + 1;
                    self.mem[(e + 1) as usize].set_hh_lh(r);
                }
                (Some(t), e)
            }
            Val::FreshShape(words) => {
                let q = self.get_node(words.len() as i32);
                self.mem[q as usize].set_hh_lh(words[0]);
                for (i, &w) in words.iter().enumerate().skip(1) {
                    self.mem[q as usize + i].set_int(w);
                }
                (None, q)
            }
            Val::Box(kept) => {
                // (as the draw calls' fragments are made: SyncTeX's and the
                // display list's fields are `get_node`'s, at the call's
                // place, which a macro call's nodes have on the normal path
                // too, and a span's do not)
                let save = self.scanner_status;
                self.scanner_status = 0;
                let (b, _) = self.frag_make(&kept.frag, &[], &[]);
                self.scanner_status = save;
                if !kept.lines.is_empty() {
                    let mut at = vec![];
                    self.bm_nodes_one(b, &mut at);
                    self.bm_put_lines(&at, &kept.lines);
                    if crate::displaylist::enabled() && !kept.pos.is_empty() {
                        self.bm_put_positions(&at, &kept.pos);
                    }
                }
                (None, b)
            }
            Val::BoxNode(_) => unreachable!("boxmemo: a box by its node in an entry"),
            // (`bm_replay` takes it out again)
            Val::Gone => (None, self.new_null_box()),
        }
    }

    /// Test only (FLASHTEX_BOXMEMO_FAULT=swap-let): the first two `\let`s
    /// of a control sequence to a macro swap their sources. With
    /// `\let\R\X \let\S\Y`, `X` and `Y` macros with equal bodies, the
    /// replay gives `R` `Y`'s list and `S` `X`'s: every reference count is
    /// what the normal path leaves, so no word of either list differs; only
    /// the pairing of each list with itself through `X` and `Y`, entries
    /// neither path wrote, shows it (review of #2211, REVIEW-C2 M1).
    ///
    /// FLASHTEX_BOXMEMO_FAULT=swap-glue does the same to the first two
    /// assignments that share a skip register's glue specification
    /// (`\skip1=\skip2`, `Val::GlueFrom`): with equal specifications held
    /// by a box register too, only the box's glue nodes, which pair each
    /// specification with itself, show it.
    ///
    /// The first replay of the job is left whole: the job's first
    /// comparison is a full walk (`incr::same_state`'s periodic one), and a
    /// difference ends the entry's replays, so the swap is met by the
    /// restricted walk.
    fn bm_swap(mut ops: Vec<Op>, what: Swap) -> Vec<Op> {
        static SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        if SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {
            return ops;
        }
        let lets: Vec<usize> = (0..ops.len())
            .filter(|&i| match what {
                Swap::Let => matches!(&ops[i], Op::Def { t, v: Val::LetCs(_), .. }
                    if (CALL..=LONG_OUTER_CALL).contains(t)),
                Swap::Glue => matches!(
                    &ops[i],
                    Op::Def {
                        v: Val::GlueFrom(..),
                        ..
                    }
                ),
            })
            .collect();
        if let [i, j, ..] = lets[..] {
            let (Op::Def { t: ti, v: vi, .. }, Op::Def { t: tj, v: vj, .. }) =
                (ops[i].clone(), ops[j].clone())
            else {
                unreachable!()
            };
            if let Op::Def { t, v, .. } = &mut ops[i] {
                (*t, *v) = (tj, vj);
            }
            if let Op::Def { t, v, .. } = &mut ops[j] {
                (*t, *v) = (ti, vi);
            }
        }
        ops
    }

    /// Whether the macros entry `e`'s call read hold the digits REG-SHIFT
    /// follows where they did when it was recorded (the key holds their
    /// tokens, which do not say it).
    fn bm_marked_same(&self, e: &Entry) -> bool {
        let read =
            |m: &Meaning| !matches!(m, Meaning::Token | Meaning::AnyMacro | Meaning::Name(_));
        let mut then = e.k3_marked.iter();
        let mut now = (e.k3.iter())
            .filter(|(_, m)| read(m))
            .filter_map(|(p, _)| self.rs_marks_of(*p).map(|m| (*p, m)));
        now.all(|x| then.next() == Some(&x)) && then.next().is_none()
    }

    /// Where register `r` holds another value than entry `e`'s key says
    /// (`was`): what to add to the entry's values of it, if that is all the
    /// difference makes ([`crate::regshift::Replay::carries`]). A macro from
    /// before the call that holds digits of `r` keeps its own, so an entry
    /// that read one cannot be moved.
    fn bm_reg_moved(&self, e: &Entry, r: RegId, was: &[i32]) -> Option<(i32, i32)> {
        let (RegId::Sa(0, n), &[was]) = (r, was) else {
            return None;
        };
        let &[now] = &self.bm_reg_value(r)[..] else {
            return None;
        };
        let read = e.k3_marked.iter().any(|m| m.1.iter().any(|x| x.1 == n));
        (!read && e.rs.carries(n, was, now)).then_some((n, now - was))
    }

    // -- replays inside a recording (§23) ------------------------------------

    /// Whether entry `i` of `cs`, whose key holds, can be replayed inside
    /// the recording in progress: everything it reads and does is something
    /// the recording's observers can be told ([`Self::bm_nest`]). Not one
    /// that copied a foreign box or changed its dimensions; and a span that
    /// reads a file's lines only from the file level the recording, a span
    /// too, reads itself.
    fn bm_nests(&self, cs: i32, i: usize) -> bool {
        let level = self.input_ptr - 1;
        ST.with(|s| {
            let s = s.borrow();
            let e = &s.store[&cs][i];
            let own_file = s
                .rec
                .as_ref()
                .and_then(|r| r.span.as_ref())
                .is_some_and(|o| o.f == level && o.toks.is_none());
            e.span.as_ref().is_none_or(|p| {
                // (a paragraph begun on the main vertical list is
                // noted where `new_graf` begins it, or a block's)
                p.copies.is_empty()
                    && (p.toks.is_some() || own_file)
                    && (p.graf.is_none() || self.nest_ptr != 0 || self.host.bm.block)
            }) && !e.fast.iter().any(|o| matches!(o, Op::BoxDim { .. }))
        })
    }

    /// Replay entry `i` of `cs` inside the recording in progress (§23), at
    /// the call `macro_call` just fed (its body's scanner status `scanner`).
    /// The recording is told what the call would have read (its key), and
    /// its observers see the replay's assignments, groups and boxes as they
    /// would the call's. A recording given up on the way is given up once
    /// the replay is done: that puts an entry in the store.
    fn bm_nest(&mut self, cs: i32, i: usize, scanner: i32, ign: bool) {
        let peaks = ST.with(|s| s.borrow().store[&cs][i].peaks);
        if self.peaks_overflow(self.stack_levels(), peaks) {
            return;
        }
        crate::capacity::note_replay();
        self.host.bm.nesting = true;
        self.bm_nest_reads(cs, i);
        if ign && ST.with(|s| s.borrow().store[&cs][i].commanded) {
            self.bm_ign_stop = true;
        }
        let trailer = self.bm_replay(cs, i, None);
        self.host.bm.nesting = false;
        if let Some(why) = self.host.bm.nest_why.take() {
            self.bm_rec_on = true;
            self.bm_abort(why);
        }
        // (the call was the last thing in the recorded body: the recording
        // ends here, as `flashtex_bm_popped` ends it on the normal path)
        let over = self
            .bm_with_rec(|r| match &r.span {
                Some(s) => (s.level(), r.start.cur_level),
                None => (r.base - 1, r.start.cur_level),
            })
            .is_some_and(|(f, level)| self.input_ptr <= f && self.cur_level == level);
        if over && self.bm_rec_on {
            let save = self.scanner_status;
            self.scanner_status = scanner;
            self.bm_finish(trailer);
            self.scanner_status = save;
        }
        if let Some(t) = trailer {
            self.cur_tok = t;
            self.back_input();
        }
    }

    /// Tell the recording what entry `i` of `cs` reads: each part of its key
    /// is an input of the recording too, unless the recording made it.
    fn bm_nest_reads(&mut self, cs: i32, i: usize) {
        struct Key {
            k3: Pieces<(i32, Meaning)>,
            kr: Vec<RegId>,
            absent: Vec<Absent>,
            boxes: Vec<(i32, i32)>,
            names: Vec<i32>,
            built_page: bool,
        }
        let (depth, input) = (self.cur_level, self.input_ptr);
        let (save, param, nest) = (self.save_ptr, self.param_ptr, self.nest_ptr);
        let at = self.input_stack[(input - 1) as usize].index_field;
        let at = match self.input_file.get_mut((at - 1).max(0) as usize) {
            Some(f) if self.input_stack[(input - 1) as usize].state_field != TOKEN_LIST => {
                f.read_offset()
            }
            _ => None,
        };
        let mut page = true;
        let key = ST.with(|s| {
            let mut s = s.borrow_mut();
            let s = &mut *s;
            let e = &s.store[&cs][i];
            let r = s.rec.as_mut()?;
            r.nested = true;
            r.commanded |= e.commanded;
            r.line_read |= e.line.is_some();
            for (f, _) in &e.stretched {
                if !r.stretch.contains(f) {
                    r.stretch.push(*f);
                }
            }
            r.job_read |= e.job.is_some();
            r.group_read |= e.group.is_some();
            r.packed |= e.last_badness.is_some();
            r.ends_graf |= e.ends_graf;
            r.mag_set = r.mag_set.or(e.mag_set);
            for o in &e.obj_refs {
                if !r.obj_refs.contains(o) {
                    r.obj_refs.push(o.clone());
                }
            }
            for d in &e.dests {
                if !r.dests.contains(d) {
                    r.dests.push(d.clone());
                }
            }
            // (a block for this page only: so is the one around it)
            if (e.span.as_ref()).is_some_and(|p| p.block.as_ref().is_some_and(|b| b.page.is_some()))
            {
                match r.span.as_mut().and_then(|s| s.block.as_mut()) {
                    Some(b) => b.page_read = true,
                    None => page = false,
                }
            }
            if e.room.level >= 0 {
                r.peak_level = r.peak_level.max(depth - r.start.cur_level + e.room.level);
            }
            let n = &mut r.nest_room;
            n.save = n.save.max(save - r.start.save_ptr + e.room.save);
            n.input = n.input.max(input - r.base + e.room.input);
            n.param = n.param.max(param - r.param0 + e.room.param);
            n.nest = n.nest.max(nest - r.start.nest_ptr + e.room.nest);
            r.nest_cap = r.nest_cap.max(&self.cap_since(&r.cap, &e.cap));
            // (the lines a span reads of the recording's own file level)
            if let (Some(o), Some(p)) = (r.span.as_mut(), e.span.as_ref()) {
                if p.toks.is_none() {
                    let by = at? - o.at;
                    let lines = p.file.lines.iter().map(|(l, x)| (l.clone(), by + x));
                    o.file.lines.extend(lines);
                }
            }
            Some(Key {
                k3: e.k3.clone(),
                kr: e.kr.iter().map(|r| r.0).collect(),
                absent: e.absent.clone(),
                // (each as the call used it: void, measured, moved out)
                boxes: (e.voids.iter().map(|&n| (n, 0)))
                    .chain(e.kb.iter().map(|b| (b.0, 1)))
                    .chain(e.kc.iter().map(|b| (b.0, 7)))
                    .chain(e.holes.iter().map(|b| (b.0, 3)))
                    .collect(),
                names: e.names.iter().map(|n| n.0).collect(),
                built_page: e.contrib.is_some(),
            })
        });
        let Some(key) = key else {
            return self.bm_abort("SpanFile");
        };
        if !page {
            return self.bm_abort("Page");
        }
        for (p, m) in key.k3.iter() {
            let p = *p;
            match m {
                Meaning::Name(name) => {
                    self.bm_with_rec(|r| {
                        if !r.created.contains(&p) && r.k3_names.insert(p) {
                            r.k3.push((p, Meaning::Name(name.clone())));
                        }
                    });
                }
                Meaning::Token => self.bm_note_cs(p, true),
                Meaning::AnyMacro => self.bm_note_any_macro(p),
                _ => self.bm_note_cs(p, false),
            }
        }
        for r in key.kr {
            self.bm_note_reg(r);
        }
        self.bm_with_rec(|r| {
            for a in key.absent {
                if !r.absent.iter().any(|n| n.name == a.name) {
                    r.absent.push(a);
                }
            }
        });
        for p in key.names {
            self.flashtex_bm_print_cs(p);
        }
        for (n, k) in key.boxes {
            self.flashtex_bm_box(n);
            if k != 0 {
                self.flashtex_bm_box_use(n, k);
            }
        }
        if key.built_page {
            self.flashtex_bm_build_page();
        }
    }

    /// The operation being replayed inside a recording assigns `v`: what the
    /// observer of its assignment logs ([`Self::bm_val`]), and the control
    /// sequence a `\let` copies. (Two names that share a list are logged
    /// with a list each: a difference in memory only.)
    fn bm_nest_val(&mut self, v: &Val) {
        self.cur_cs = match v {
            Val::LetCs(p) => *p,
            _ => 0,
        };
        self.host.bm.nest_val = match v {
            Val::Shared(_, l) => Some(Val::FreshList(l.clone())),
            Val::Box(_) | Val::Gone => None,
            v => Some(v.clone()),
        };
    }

    /// Replay entry `i` of `cs`, its counters `moved`; its trailer token, if any, for the caller
    /// to back up (`main_control` then runs it).
    fn bm_replay(&mut self, cs: i32, i: usize, moved: Option<Moved>) -> Option<i32> {
        let t0 = std::time::Instant::now();
        // (inside a recording, whose observers see what the replay does: §23)
        let nesting = self.host.bm.nesting;
        let cur_cs = self.cur_cs;
        // Take the entry's operations (an entry is never replayed inside
        // itself: a replay reads no token, so it offers no call).
        let marked_same = ST.with(|s| {
            let s = s.borrow();
            let e = s.store.get(&cs).and_then(|v| v.get(i));
            e.is_none_or(|e| self.bm_marked_same(e))
        });
        let taken = ST.with(|s| {
            let mut s = s.borrow_mut();
            s.clock += 1;
            let now = s.clock;
            let e = s.store.get_mut(&cs)?.get_mut(i)?;
            e.last_used = now;
            e.hits += 1;
            Some((
                e.fast.clone(),
                e.last_badness,
                std::mem::take(&mut e.rs_locs),
            ))
        });
        let (mut ops, last_badness, rs_locs) = taken?;
        // (the operations of moved counters in their place)
        for (j, o) in moved.iter().flat_map(|m| &m.fast) {
            ops.set(*j, o.clone());
        }
        // the stack marks the normal path would raise from here
        // (`crate::stackpeak`; an offer checked it would not overflow)
        let peaks = ST.with(|s| s.borrow().store[&cs][i].peaks);
        let levels = self.stack_levels();
        self.peaks_raise(levels, peaks);
        SHARED.with(|s| s.borrow_mut().clear());
        // (the call's scratch nodes are neither made nor freed: the
        // variable-size memory may then hold, where the normal path left
        // them, other words; a destination's unset words show them,
        // `pdftex::garbage`, lane REVIEW)
        crate::pdftex::set_garbage(true);
        // the body, used up: as `get_next` pops it
        self.end_token_list();
        // the L5 read-set (DESIGN.md §5.5), as D9's `intr_report_reads`
        if self.rs_on {
            for &p in &rs_locs {
                if Self::bm_is_cs(p) && !self.rs_seen[p as usize] {
                    self.flashtex_cs_read(p);
                }
            }
        }
        if let Some(what) = with_config(|c| c.fault_swap) {
            let swapped = Self::bm_swap(ops.iter().cloned().collect(), what);
            ops = pools(|p| Pieces::new(swapped, &mut p.ops));
        }
        for o in ops.iter() {
            match o {
                Op::Begin(c) => self.new_save_level(*c),
                Op::End => self.unsave(),
                Op::Def { p, t, v, kind } => {
                    let (lt, e) = self.bm_value(v);
                    let t = lt.unwrap_or(*t);
                    if nesting {
                        self.bm_nest_val(v);
                    }
                    match kind {
                        0 => self.eq_define(*p, t, e),
                        1 => self.eq_word_define(*p, e),
                        2 => self.geq_define(*p, t, e),
                        _ => self.geq_word_define(*p, e),
                    }
                    if matches!(v, Val::Gone) {
                        self.bm_void_box(*p - BOX_BASE);
                        self.free_node(e, k::box_node_size);
                    }
                    // a macro the call defined (`\def`, `\xdef`): its
                    // definition site, as the normal path's `\def` noted it
                    if matches!(v, Val::FreshList(_))
                        && *kind != 1
                        && *kind != 3
                        && Self::bm_is_cs(*p)
                        && (k::call..=k::long_outer_call).contains(&t)
                    {
                        self.dg_def_replayed(e);
                    }
                }
                Op::Sa { t, n, v, kind } => {
                    self.find_sa_element(*t, *n, true);
                    let q = self.cur_ptr;
                    let (_, e) = self.bm_value(v);
                    if nesting {
                        self.bm_nest_val(v);
                    }
                    match kind {
                        0 => self.sa_def(q, e),
                        1 => self.sa_w_def(q, e),
                        2 => self.gsa_def(q, e),
                        _ => self.gsa_w_def(q, e),
                    }
                }
                Op::NewCs { p, name } => self.bm_make_cs(*p, name),
                Op::OpenIn { name } => self.bm_open_in(name),
                Op::AfterGroup(t) => self.save_for_after(*t),
                Op::BoxDim { n, c, v } => {
                    let b = self.bm_box_value(*n);
                    if b != 0 {
                        self.mem[(b + c) as usize].set_int(*v);
                    }
                }
            }
        }
        if nesting {
            self.host.bm.nest_val = None;
            self.cur_cs = cur_cs;
        }
        if let Some(b) = last_badness {
            self.last_badness = b;
        }
        // a draw call: the boxes it moved out of their registers, then its
        // output appended to the current list
        let draw = ST.with(|s| {
            let s = s.borrow();
            let e = s.store.get(&cs)?.get(i)?;
            Some((
                e.holes.clone(),
                e.frag.clone(),
                e.aux,
                e.new_objs,
                e.last_link,
            ))
        });
        // (OBJ-RENUMBER: the rows and keys the call noted, as if it ran;
        // REG-SHIFT: its registers and marks)
        ST.with(|s| {
            let s = s.borrow();
            if let Some(e) = s.store.get(&cs).and_then(|v| v.get(i)) {
                crate::lineshift::renote(&e.obj_notes);
                match &moved {
                    Some(m) => self.rs_replayed(&e.rs.moved(&m.by), marked_same),
                    None => self.rs_replayed(&e.rs, marked_same),
                }
            }
        });
        // a span (§19): its paragraph, its nodes' positions, where it left
        // its file level
        let span = ST.with(|s| {
            let s = s.borrow();
            let sp = s.store.get(&cs)?.get(i)?.span.as_ref()?;
            Some((
                sp.file.lines.len(),
                sp.end.clone(),
                sp.graf.clone(),
                sp.pos.clone(),
                sp.copies.clone(),
                sp.toks.as_ref().map(Vec::len),
                sp.block.clone(),
                sp.lines.clone(),
                sp.ended,
            ))
        });
        let dl = crate::displaylist::enabled();
        // (a span's copies of foreign boxes, made as `\copy` made them, of
        // the boxes as they are now: after its `BoxDim`s, before a box is
        // moved, §19.6)
        let copies: Vec<i32> = span
            .as_ref()
            .map(|sp| {
                sp.4.iter()
                    .map(|&n| {
                        let b = self.bm_box_value(n);
                        self.copy_node_list(b)
                    })
                    .collect()
            })
            .unwrap_or_default();
        // the links' objects, as `pdf_new_objnum` made them on the normal
        // path (nothing else the call did makes or reads an object)
        let mut objs = vec![];
        if let Some((_, _, _, n, last)) = &draw {
            objs = (0..*n).map(|_| self.pdf_new_objnum()).collect();
            if nesting {
                self.bm_with_rec(|r| r.new_objs.extend(&objs));
            }
            if let Some(l) = last {
                self.pdf_last_link = objs[*l];
            }
        }
        let tail0 = self.cur_list.tail_field;
        if let Some((holes, Some(frag), aux, _, _)) = &draw {
            let mut nodes = vec![];
            for (n, _) in holes {
                nodes.push(self.bm_box_value(*n));
                self.bm_void_box(*n);
            }
            let save = self.scanner_status;
            self.scanner_status = 0;
            let (first, last) = self.frag_make_span(frag, &nodes, &copies, &objs);
            self.scanner_status = save;
            if first != 0 {
                let t = self.cur_list.tail_field;
                self.mem[t as usize].set_hh_rh(first);
                self.cur_list.tail_field = last;
            }
            self.cur_list.aux_field = crate::generated::types::memory_word(*aux);
            if let Some((_, _, _, pos, _, _, _, lines, _)) = &span {
                let mut at = vec![];
                let skip: Vec<i32> = nodes.iter().chain(&copies).copied().collect();
                self.bm_nodes(first, &skip, &mut at);
                self.bm_put_lines(&at, lines);
                if dl && !pos.is_empty() {
                    self.bm_put_positions(&at, pos);
                }
            }
        } else if let Some((_, None, aux, _, _)) = &draw {
            // a scalar `aux` the call changed in place (a letter the font
            // lacks sets `space_factor`, appending nothing: #2266); math
            // mode's is a pointer, which the call left as it was; a span
            // that began a paragraph sets its outer list's level below
            if self.cur_list.mode_field.abs() != k::mmode
                && !span.as_ref().is_some_and(|sp| sp.2.is_some())
            {
                self.cur_list.aux_field = crate::generated::types::memory_word(*aux);
            }
        }
        if let Some((_, _, _, _, _, _, Some(b), _, _)) = &span {
            self.bm_block_page(b);
        }
        if let (Some((holes, None, _, _, _)), Some((_, _, Some(g), pos, _, _, _, lines, _))) =
            (&draw, &span)
        {
            // §19.3: the paragraph skip on the box's list, then the
            // paragraph `new_graf` began, its list with the holes
            let mut nodes = vec![];
            for (n, _) in holes {
                nodes.push(self.bm_box_value(*n));
                self.bm_void_box(*n);
            }
            let save = self.scanner_status;
            self.scanner_status = 0;
            // (`new_graf`: `prev_graf:=0` on the outer level, its skip,
            // `push_nest`, the paragraph's level; and on the main vertical
            // list the page builder, which reads only what the key and the
            // recording's checks hold, §19.3)
            if nesting {
                self.bm_new_graf_start();
            }
            self.cur_list.pg_field = 0;
            let (first, last) = self.frag_make(&g.outer, &[], &objs);
            if first != 0 {
                let t = self.cur_list.tail_field;
                self.mem[t as usize].set_hh_rh(first);
                self.cur_list.tail_field = last;
            }
            // (the skips' positions now: the page builder may free them)
            let mut at = vec![];
            self.bm_nodes(first, &[], &mut at);
            let n_outer = at.len().min(lines.len());
            self.bm_put_lines(&at[..n_outer], &lines[..n_outer]);
            if dl && !pos.is_empty() {
                self.bm_put_positions(&at[..n_outer], &pos[..n_outer]);
            }
            self.push_nest();
            self.cur_list.mode_field = k::hmode;
            self.cur_list.aux_field = crate::generated::types::memory_word(g.aux);
            self.cur_list.pg_field = g.pg;
            self.cur_list.ml_field = g.ml;
            if self.nest_ptr == 1 {
                self.build_page();
            }
            let head = self.cur_list.head_field;
            let (ifirst, ilast) = self.frag_make_span(&g.inner, &nodes, &copies, &objs);
            self.scanner_status = save;
            if ifirst != 0 {
                self.mem[head as usize].set_hh_rh(ifirst);
                self.cur_list.tail_field = ilast;
            }
            let mut at = vec![head];
            let skip: Vec<i32> = nodes.iter().chain(&copies).copied().collect();
            self.bm_nodes(ifirst, &skip, &mut at);
            self.bm_put_lines(&at, &lines[n_outer..]);
            if dl && !pos.is_empty() {
                self.bm_put_positions(&at, &pos[n_outer..]);
            }
        }
        self.bm_say(cs, i);
        if let Some((n, end, _, _, _, toks, _, _, ended)) = &span {
            // (the line-shift journal's entries, as the normal path made
            // them: reads of the file level's lines, whose first is `line`
            // now, the key's)
            let tag = self.cur_input.synctex_tag_field;
            for &d in &end.journal {
                crate::lineshift::journal_push(crate::lineshift::LineRead {
                    tag,
                    known: true,
                    line: self.line + d,
                });
            }
            match toks {
                Some(t) => self.bm_span_forward_toks(*t, end),
                None => self.bm_span_forward(*n, end),
            }
            if *ended {
                // (the list is used up: TeX ended it at `\\end`, §25)
                if nesting {
                    self.flashtex_bm_list_ended();
                }
                self.end_token_list();
            }
        }
        let n = ops.len() as u64;
        let (clear_save_tail, prev_tail) = ST.with(|s| {
            let mut s = s.borrow_mut();
            let mut clear = false;
            let mut span = false;
            let mut prev = None;
            if let Some(e) = s.store.get_mut(&cs).and_then(|v| v.get_mut(i)) {
                e.rs_locs = rs_locs;
                clear = e.clear_save_tail;
                prev = e.prev_tail;
                span = e.span.is_some();
            }
            s.stats.hits += 1;
            s.stats.nested_hits += u64::from(nesting);
            s.stats.moved += u64::from(moved.is_some());
            s.stats.span_hits += u64::from(span);
            s.stats.replayed_ops += n;
            (clear, prev)
        });
        if clear_save_tail {
            self.save_tail = 0;
        }
        match prev_tail {
            None => {}
            // (`omit_template`'s link is null for good, tex.web §790: no
            // tail is ever the node after it)
            Some(-1) => self.prev_tail = k::omit_template,
            Some(n) => {
                // (never past the list's end: the entry was kept only
                // with its place among the nodes just put back)
                let mut p = tail0;
                for _ in 0..n {
                    if p == 0 {
                        break;
                    }
                    p = self.bm_link(p);
                }
                self.prev_tail = if p != 0 { p } else { k::omit_template };
            }
        }
        if debug() {
            eprintln!(
                "boxmemo: replayed \\{} ({n} ops{}) in {:?}",
                self.cs_name_string(cs),
                if moved.is_some() { ", moved" } else { "" },
                t0.elapsed()
            );
        }
        write_stats(false);
        ST.with(|s| {
            s.borrow()
                .store
                .get(&cs)
                .and_then(|v| v.get(i))
                .and_then(|e| e.trailer)
        })
    }

    /// The end of the run: the statistics.
    pub fn flashtex_bm_finish(&mut self) {
        let n = self.arena.checkpoint_ids().len() as u64;
        ST.with(|s| s.borrow_mut().stats.checkpoints_at_end = n);
        write_stats(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_lets_a_refused_macro_be_tried_again() {
        let mut aborts = HashMap::from([(1, ABORT_BUDGET), (2, 1)]);
        forgive(&mut aborts);
        assert_eq!(aborts, HashMap::from([(1, 60)]));
    }

    /// What `ops` do to a state, by tex.web's rules (`eq_define`, §277;
    /// `geq_define`, §279; `unsave`, §281 ff.; e-TeX's for the sparse
    /// registers): each location's value and level, called at level 5 with
    /// the locations at level 1, 3 or 5. `None`: an `End` of no group.
    fn effect(ops: &[Op]) -> Option<HashMap<i32, (String, i32)>> {
        type State = HashMap<i32, (String, i32)>;
        fn at(s: &State, p: i32) -> (String, i32) {
            let level = [1, 3, 5][p.unsigned_abs() as usize % 3];
            s.get(&p).cloned().unwrap_or((format!("old{p}"), level))
        }
        let mut s = State::new();
        let mut saved: Vec<Vec<(i32, (String, i32))>> = vec![];
        for o in ops {
            let level = 5 + saved.len() as i32;
            let (p, v, kind) = match o {
                Op::Begin(_) => {
                    saved.push(vec![]);
                    continue;
                }
                Op::End => {
                    for (p, old) in saved.pop()?.into_iter().rev() {
                        if at(&s, p).1 != 1 {
                            s.insert(p, old);
                        }
                    }
                    continue;
                }
                Op::BoxDim { n, c, v } => {
                    let p = BOX_BASE + n;
                    let (b, l) = at(&s, p);
                    s.insert(p, (format!("{b}[{c}:{v}]"), l));
                    continue;
                }
                Op::Def { p, v, kind, .. } => (*p, v, *kind),
                Op::Sa { t, n, v, kind } if *t == BOX_VAL => (BOX_BASE + n, v, *kind),
                Op::Sa { t, n, v, kind } => (sa_loc(*t, *n), v, *kind),
                Op::NewCs { .. } | Op::OpenIn { .. } | Op::AfterGroup(_) => continue,
            };
            let v = match v {
                Val::LetCs(q) => at(&s, *q).0,
                Val::GlueFrom(q, _) if *q > 0 => at(&s, *q).0,
                Val::FreshList(l) | Val::Shared(_, l) => format!("{l:?}"),
                v => format!("{v:?}"),
            };
            if kind > 1 {
                s.insert(p, (v, 1));
            } else {
                let old = at(&s, p);
                if old.1 != level {
                    if let Some(g) = saved.last_mut() {
                        g.push((p, old));
                    }
                }
                s.insert(p, (v, level));
            }
        }
        Some(s)
    }

    fn def(p: i32, w: i32, kind: i32) -> Op {
        Op::Def {
            p,
            t: 0,
            v: Val::Word(w),
            kind,
        }
    }

    /// Random logs of nested groups.
    fn random_log(seed: u64) -> Vec<Op> {
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut next = move |m: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % m) as i32
        };
        let len = 4 + next(120) as usize;
        let (mut ops, mut depth) = (vec![], 0);
        for _ in 0..len {
            let p = 1 + next(12);
            let kind = next(4);
            let v = match next(5) {
                0 => Val::LetCs(1 + next(12)),
                1 => Val::GlueFrom(next(12), 0),
                2 => Val::FreshList(vec![next(9)].into()),
                _ => Val::Word(next(9)),
            };
            ops.push(match next(40) {
                0..=7 if depth < 7 => {
                    depth += 1;
                    Op::Begin(1)
                }
                8..=14 if depth > 0 => {
                    depth -= 1;
                    Op::End
                }
                15..=17 => Op::Sa {
                    t: if next(2) == 0 { BOX_VAL } else { INT_VAL },
                    n: next(3),
                    v,
                    kind,
                },
                18 => Op::BoxDim {
                    n: next(3),
                    c: 0,
                    v: next(9),
                },
                19 => Op::Def {
                    p: BOX_BASE + next(3),
                    t: 0,
                    v,
                    kind,
                },
                20 if next(4) == 0 => Op::NewCs { p, name: vec![p] },
                21 if next(4) == 0 => Op::AfterGroup(p),
                22 if next(8) == 0 => Op::End,
                _ => Op::Def { p, t: 0, v, kind },
            });
        }
        // (most logs close their groups; some do not)
        if next(5) != 0 {
            ops.extend((0..depth).map(|_| Op::End));
        }
        ops
    }

    #[test]
    fn a_shortened_log_does_what_the_whole_one_does() {
        // (§11.2, §19.5, §31)
        let (mut folded, mut kept) = (0, 0);
        for seed in 0..40_000 {
            let ops = random_log(seed);
            let Some(whole) = effect(&ops) else { continue };
            for sparse in [false, true] {
                let new = compress_groups_with(&ops, sparse);
                let short = effect(&new).unwrap();
                for p in whole.keys().chain(short.keys()) {
                    let level = [1, 3, 5][p.unsigned_abs() as usize % 3];
                    let old = (format!("old{p}"), level);
                    assert_eq!(
                        short.get(p).unwrap_or(&old),
                        whole.get(p).unwrap_or(&old),
                        "seed {seed}, {p}: {ops:?}\n{new:?}"
                    );
                }
                if new.iter().any(|o| matches!(o, Op::Begin(_))) {
                    kept += 1;
                } else if ops.iter().any(|o| matches!(o, Op::Begin(_))) {
                    folded += 1;
                }
            }
        }
        // (both kinds of group are common among them)
        assert!(folded > 2_000 && kept > 2_000, "{folded} {kept}");
    }

    #[test]
    fn a_log_is_given_up_where_it_was_with_vectors() {
        // (§19.20) a list's size as `bm_tokens` made it, a vector grown
        // token by token
        for n in [1, 3, 4, 5, 17, 1000, 1024, 1025] {
            let mut v: Vec<i32> = vec![];
            (0..n).for_each(|i| v.push(i));
            let o = Op::Def {
                p: 3,
                t: 0,
                v: Val::FreshList(v.as_slice().into()),
                kind: 0,
            };
            assert_eq!(WholeLog::heap(&o), 16 + 4 * v.capacity(), "{n}");
        }
        // groups of a list each: given up at the operation where the log,
        // kept as it was, passed the bound
        let list = |i: i32| Op::Def {
            p: 3,
            t: 0,
            v: Val::FreshList((0..1000).map(|j| i + j).collect::<Vec<_>>().into()),
            kind: 0,
        };
        let mut whole = WholeLog::default();
        // (the log as it was kept: its slots, 48 bytes each, grown by doubling up to
        // the room the lists leave, and the lists' vectors)
        let (mut len, mut slots, mut lists) = (0usize, 0usize, 0usize);
        let op = |i: i32| match i % 3 {
            0 => (Op::Begin(1), 0),
            1 => (list(i), 16 + 4 * 1024),
            _ => (Op::End, 0),
        };
        let mut i = 0;
        loop {
            let (o, h) = op(i);
            let room = MAX_LOG_BYTES.saturating_sub(lists + h) / 48;
            if len == slots {
                if room <= len {
                    break;
                }
                slots = (2 * slots).max(4).min(room);
            } else if slots > room {
                break;
            }
            (len, lists) = (len + 1, lists + h);
            assert!(whole.grow(&o), "given up at {i}, before the log was");
            i += 1;
        }
        assert!(i > 40_000, "{i}");
        assert!(!whole.grow(&op(i).0), "not given up at {i}");
    }

    #[test]
    fn the_stores_lists_are_held_once() {
        // (§19.20) equal lists in two entries' operations are one allocation
        let mk = |tok: i32| Op::Def {
            p: 3,
            t: 0,
            v: Val::FreshList(vec![tok, 1, 2].into()),
            kind: 0,
        };
        let (mut a, mut b) = (vec![mk(5), mk(6)], vec![mk(5)]);
        let mut pool = Pool::default();
        intern_lists(&mut a, &mut pool);
        intern_lists(&mut b, &mut pool);
        let list = |o: &Op| match o {
            Op::Def {
                v: Val::FreshList(l),
                ..
            } => l.clone(),
            _ => unreachable!(),
        };
        assert!(std::rc::Rc::ptr_eq(&list(&a[0]), &list(&b[0])));
        assert!(!std::rc::Rc::ptr_eq(&list(&a[0]), &list(&a[1])));
        assert_eq!(pool.bytes(), 2 * (32 + 4 * 3));
        drop(a);
        pool.prune();
        assert!(!pool.holds(&[6, 1, 2]) && pool.holds(&[5, 1, 2]));
        // (an operation holds no more than its largest value: a list's
        // vector no longer sets it)
        assert!(
            std::mem::size_of::<Op>() <= 40,
            "{}",
            std::mem::size_of::<Op>()
        );
        assert!(std::mem::size_of::<(i32, Meaning)>() <= 32);
    }

    /// Verification keeps every span's whole log, which a run without it
    /// drops: the store's budget leaves those logs out (§19.18), up to
    /// `MAX_VERIFY_BYTES`, so that the store keeps the same entries and
    /// about as many replays are compared as there are hits without
    /// verification. Without logs (outside verification) it is
    /// `MAX_BYTES` exactly.
    #[test]
    fn the_stores_budget_leaves_out_the_logs_only_verification_keeps() {
        for b in [0, 1, MAX_BYTES - 1, MAX_BYTES] {
            assert!(!over_budget(b, 0), "{b}");
        }
        for b in [MAX_BYTES + 1, MAX_VERIFY_BYTES, MAX_VERIFY_BYTES + 1] {
            assert!(over_budget(b, 0), "{b}");
        }
        // (logs of three times the budget: the entries fit without them)
        let logs = 3 * MAX_BYTES;
        assert!(!over_budget(MAX_BYTES + logs, logs));
        assert!(over_budget(MAX_BYTES + logs + 1, logs));
        // (and the store's whole size stays bounded)
        assert!(over_budget(MAX_VERIFY_BYTES + 1, MAX_VERIFY_BYTES));
        assert!(!over_budget(MAX_VERIFY_BYTES, MAX_VERIFY_BYTES - MAX_BYTES));
        // (more logs counted than bytes: never below 0)
        assert!(!over_budget(10, 20));
    }

    #[test]
    fn a_log_not_kept_puts_its_names_first_in_its_own_buffer() {
        // (§19.18) the order `new_cs_first` makes, with no second buffer
        let mut with_names = 0;
        for seed in 0..5_000 {
            let mut ops = random_log(seed);
            let want = new_cs_first(&ops);
            with_names += usize::from(want.first().is_some_and(enters_string));
            let (at, cap) = (ops.as_ptr(), ops.capacity());
            new_cs_first_in_place(&mut ops);
            assert_eq!(ops, want, "seed {seed}");
            assert_eq!((ops.as_ptr(), ops.capacity()), (at, cap), "seed {seed}");
        }
        assert!(with_names > 100, "{with_names}");
    }

    #[test]
    fn a_spans_compressed_log_keeps_no_room_for_what_it_left_out() {
        // (§19.17) a group of 1 000 local assignments folds to nothing; the
        // global one after it stays
        let mut ops = vec![Op::Begin(1)];
        ops.extend((0..1_000).map(|i| def(i % 7 + 1, 1, 0)));
        ops.push(Op::End);
        ops.push(def(9, 1, 2));
        let out = compress_groups_with(&ops, true);
        assert_eq!(out, vec![def(9, 1, 2)]);
        assert_eq!(out.capacity(), out.len());
    }

    #[test]
    fn save_words_more_counts_the_groups_open_at_once() {
        // (§19.14) two words a local assignment, while its group is open:
        // the call's own level (2), a group of 3 inside it ended before the
        // next of 1 with a group of 2 inside it: at most 2 + 2 * (1 + 2)
        let ops = vec![
            def(1, 1, 0),
            Op::Begin(1),
            def(2, 1, 0),
            def(3, 1, 0),
            def(4, 1, 1),
            Op::End,
            Op::Begin(1),
            def(2, 1, 0),
            Op::Begin(1),
            def(3, 1, 0),
            def(4, 1, 0),
            // (global assignments save nothing)
            def(5, 1, 2),
            def(6, 1, 3),
            Op::End,
            Op::End,
        ];
        assert_eq!(save_words_more(&ops), 2 + 2 * 3);
        // an `End` with no group open: every local assignment
        let odd = vec![def(1, 1, 0), Op::End, def(2, 1, 1)];
        assert_eq!(save_words_more(&odd), 4);
    }

    #[test]
    fn low_halves_compare_as_the_word_by_word_loop() {
        use crate::generated::types::memory_word;
        // each length around the blocks of 16, each place changed, in the
        // low half (a difference) and in the high half (none)
        for n in [0usize, 1, 15, 16, 17, 31, 32, 33, 100] {
            let words: Vec<memory_word> = (0..n)
                .map(|i| memory_word(((i as u64 * 7919) << 32) | (i as u64 * 31 + 5)))
                .collect();
            let want: Vec<i32> = words.iter().map(|w| w.int()).collect();
            assert!(low_halves_eq(&words, &want));
            assert!(!low_halves_eq(&words, &want[..n.saturating_sub(1)]) || n == 0);
            for k in 0..n {
                let mut w2 = want.clone();
                w2[k] ^= 1 << (k % 32);
                assert!(!low_halves_eq(&words, &w2), "{n} {k}");
                let mut words2 = words.clone();
                words2[k].0 ^= 1 << 40;
                assert!(low_halves_eq(&words2, &want), "{n} {k}");
                assert_eq!(
                    low_halves_eq(&words, &w2),
                    words.iter().map(|x| x.hh().rh()).eq(w2.iter().copied())
                );
            }
        }
    }

    #[test]
    fn groups_stand_for_their_last_global_assignments() {
        // a local group goes; a group with globals leaves the last global
        // value of each location, where the group was
        let ops = vec![
            def(1, 10, 1),
            Op::Begin(1),
            def(2, 20, 1),
            def(3, 30, 3),
            Op::Begin(1),
            def(3, 31, 3),
            def(4, 40, 3),
            Op::End,
            def(3, 32, 1),
            Op::End,
            Op::Begin(1),
            def(5, 50, 1),
            Op::End,
            def(6, 60, 1),
        ];
        assert_eq!(
            compress_groups(&ops),
            vec![def(1, 10, 1), def(3, 31, 3), def(4, 40, 3), def(6, 60, 1)]
        );
    }

    #[test]
    fn meanings_found_equal_are_kept_by_location_until_their_list_goes() {
        let body: std::rc::Rc<[i32]> = vec![1, 2, 3].into();
        let other: std::rc::Rc<[i32]> = vec![1, 2, 3].into();
        let mut s = Seen::default();
        assert!(!s.is(70000, 111, 500, &body));
        s.note(70000, 111, 500, &body, 1 << 12);
        s.note(600, 111, 500, &body, 1 << 12);
        assert!(s.is(70000, 111, 500, &body) && s.is(600, 111, 500, &body));
        // another type, list or body (the same tokens, another kept body)
        assert!(!s.is(70000, 112, 500, &body) && !s.is(70000, 111, 501, &body));
        assert!(!s.is(70000, 111, 500, &other));
        // the list freed: both entries naming it go
        assert!(s.has_bit(500));
        for q in s.by_list.get(&500).cloned().unwrap_or_default() {
            s.forget_at(q, 500);
        }
        assert!(!s.has_bit(500) && !s.is(70000, 111, 500, &body) && !s.is(600, 111, 500, &body));
        // a location noted again, then everything cleared
        s.note(600, 111, 502, &body, 1 << 12);
        s.note(600, 111, 503, &body, 1 << 12);
        assert!(!s.has_bit(502) && s.has_bit(503) && s.is(600, 111, 503, &body));
        assert_eq!(s.used, vec![70000, 600]);
        s.clear();
        assert!(!s.is(600, 111, 503, &body) && !s.has_bit(503) && s.used.is_empty());
        s.note(600, 111, 503, &body, 1 << 12);
        assert_eq!(s.used, vec![600]);
    }

    fn list(p: i32, tok: i32) -> Op {
        Op::Def {
            p,
            t: 111,
            v: Val::FreshList(vec![tok].into()),
            kind: 0,
        }
    }

    #[test]
    fn a_run_of_fresh_local_values_is_its_first_assignment_with_its_last_value() {
        // \def\a{1}\def\b{1}\def\a{2}\def\a{3}: \a's entry where its first
        // assignment made it, with its last value
        let ops = vec![list(1, 1), list(2, 1), list(1, 2), list(1, 3)];
        assert_eq!(compress_call_level(ops), vec![list(1, 3), list(2, 1)]);
        // a \let of \a reads the value it has there: the run ends before it
        let let_a = Op::Def {
            p: 5,
            t: 0,
            v: Val::LetCs(1),
            kind: 0,
        };
        let ops = vec![
            list(1, 1),
            list(1, 2),
            let_a.clone(),
            list(1, 3),
            list(1, 4),
        ];
        assert_eq!(
            compress_call_level(ops),
            vec![list(1, 2), let_a.clone(), list(1, 4)]
        );
        // a word (it may be the value already there: "reassigning", no save
        // entry), a global assignment, a kept group that assigns it, a
        // control sequence entered there: each ends the run
        let word = def(1, 7, 1);
        let global = Op::Def {
            p: 1,
            t: 111,
            v: Val::FreshList(vec![9].into()),
            kind: 2,
        };
        let ops = vec![
            list(1, 1),
            list(1, 2),
            global.clone(),
            list(1, 3),
            Op::Begin(1),
            list(1, 4),
            Op::End,
            list(1, 5),
            list(1, 6),
            Op::NewCs {
                p: 1,
                name: vec![1, 2],
            },
            list(1, 7),
        ];
        assert_eq!(
            compress_call_level(ops),
            vec![
                list(1, 2),
                global,
                list(1, 3),
                Op::Begin(1),
                list(1, 4),
                Op::End,
                list(1, 6),
                Op::NewCs {
                    p: 1,
                    name: vec![1, 2]
                },
                list(1, 7),
            ]
        );
        let ops = vec![def(3, 1, 1), def(3, 2, 1), word.clone(), word.clone()];
        assert_eq!(compress_call_level(ops.clone()), ops);
        // a group that leaves \a alone does not end its run; the caller's
        // group ending ends every run
        let ops = vec![
            list(1, 1),
            Op::Begin(1),
            list(2, 1),
            Op::End,
            list(1, 2),
            Op::End,
            list(1, 3),
            list(1, 4),
        ];
        assert_eq!(
            compress_call_level(ops),
            vec![
                list(1, 2),
                Op::Begin(1),
                list(2, 1),
                Op::End,
                Op::End,
                list(1, 4),
            ]
        );
    }

    fn glist(p: i32, tok: i32) -> Op {
        Op::Def {
            p,
            t: 111,
            v: Val::FreshList(vec![tok].into()),
            kind: 2,
        }
    }

    #[test]
    fn runs_inside_a_group_and_overwritten_global_assignments_are_left_out() {
        // \begingroup\def\a{1}\def\b{1}\def\a{2}\endgroup: the run inside
        // the group is one assignment, at the group's level
        let ops = vec![Op::Begin(1), list(1, 1), list(2, 1), list(1, 2), Op::End];
        assert_eq!(
            compress_call_level(ops),
            vec![Op::Begin(1), list(1, 2), list(2, 1), Op::End]
        );
        // \xdef\p{1}\def\b{1}\xdef\p{2}: the first \xdef is overwritten
        let ops = vec![glist(1, 1), list(2, 1), glist(1, 2)];
        assert_eq!(compress_call_level(ops), vec![list(2, 1), glist(1, 2)]);
        // a \global\let of \p between reads the first value; a local
        // assignment between, or a group boundary, keeps it too
        let let_p = Op::Def {
            p: 5,
            t: 0,
            v: Val::LetCs(1),
            kind: 2,
        };
        for between in [let_p, list(1, 7), Op::Begin(1), Op::End] {
            let ops = vec![glist(1, 1), between.clone(), glist(1, 2)];
            assert_eq!(compress_call_level(ops.clone()), ops, "{between:?}");
        }
        // a word assigned globally twice: the first left out; a global
        // assignment of another kind to the location is not overwritten by it
        let gword = |w| Op::Def {
            p: 3,
            t: 0,
            v: Val::Word(w),
            kind: 3,
        };
        assert_eq!(
            compress_call_level(vec![gword(1), gword(2)]),
            vec![gword(2)]
        );
        let ops = vec![glist(3, 1), gword(2)];
        assert_eq!(compress_call_level(ops.clone()), ops);
    }

    #[test]
    fn a_value_from_the_state_keeps_its_group() {
        let let_global = Op::Def {
            p: 7,
            t: 0,
            v: Val::LetCs(8),
            kind: 2,
        };
        let ops = vec![
            Op::Begin(1),
            def(8, 1, 1),
            def(10, 5, 1),
            let_global.clone(),
            Op::Begin(1),
            def(9, 2, 1),
            Op::End,
            Op::End,
        ];
        assert_eq!(
            compress_groups(&ops),
            vec![Op::Begin(1), def(8, 1, 1), let_global.clone(), Op::End]
        );
        // a `\let` of what the group has not assigned yet reads the state
        // where the group was: made there
        let early = vec![Op::Begin(1), let_global.clone(), def(8, 1, 1), Op::End];
        assert_eq!(compress_groups(&early), vec![let_global]);
        // a group the call does not close, and an `End` of the caller's
        // group, are replayed as recorded
        let open = vec![Op::Begin(1), def(1, 1, 3), Op::End, Op::End, Op::Begin(2)];
        assert_eq!(
            compress_groups(&open),
            vec![def(1, 1, 3), Op::End, Op::Begin(2)]
        );
    }

    #[test]
    fn a_spans_let_takes_the_value_its_group_assigned() {
        // §19.5: `\def\q{..}` (local) then `\global\let\p\q`: in a span's
        // log the `\let` takes the list; elsewhere the group is kept
        let list = |p: i32, kind: i32, l: Vec<i32>| Op::Def {
            p,
            t: 111,
            v: Val::FreshList(l.into()),
            kind,
        };
        let let_ = |p: i32, q: i32, kind: i32| Op::Def {
            p,
            t: 111,
            v: Val::LetCs(q),
            kind,
        };
        let ops = vec![
            Op::Begin(1),
            list(8, 0, vec![1, 2]),
            let_(7, 8, 2),
            Op::Begin(1),
            list(8, 0, vec![3]),
            let_(6, 8, 2),
            Op::End,
            let_(5, 8, 2),
            Op::End,
        ];
        // (\p and \r share \q's list, as on the normal path; \s's is its own)
        let shared = |p: i32| Op::Def {
            p,
            t: 111,
            v: Val::Shared(1, vec![1, 2].into()),
            kind: 2,
        };
        assert_eq!(
            compress_groups_with(&ops, true),
            vec![shared(7), list(6, 2, vec![3]), shared(5)]
        );
        assert_eq!(compress_groups_with(&ops, false), ops);
        // a `\let` from one the inner group assigned only locally: it holds
        // what it held (§31)
        let ops2 = vec![
            Op::Begin(1),
            Op::Begin(1),
            list(8, 0, vec![3]),
            Op::End,
            let_(5, 8, 2),
            Op::End,
        ];
        assert_eq!(compress_groups_with(&ops2, true), vec![let_(5, 8, 2)]);
        // of a `\let` whose source changed since: what that was
        let ops3 = vec![
            Op::Begin(1),
            let_(8, 9, 0),
            list(9, 0, vec![4]),
            let_(5, 8, 2),
            Op::End,
        ];
        assert_eq!(compress_groups_with(&ops3, true), vec![let_(5, 9, 2)]);
        // one put back to what it was, and one that takes what another
        // was before the group assigned it for good: that is kept
        let ops4 = vec![
            Op::Begin(1),
            let_(8, 9, 0),
            list(9, 2, vec![4]),
            let_(9, 8, 2),
            Op::End,
        ];
        assert_eq!(compress_groups_with(&ops4, true), vec![let_(9, 9, 2)]);
        let ops5 = vec![
            Op::Begin(1),
            let_(8, 9, 0),
            list(9, 2, vec![4]),
            let_(5, 8, 2),
            Op::End,
        ];
        assert_eq!(compress_groups_with(&ops5, true), ops5);
    }

    #[test]
    fn the_read_set_locations_are_the_list_sorted_down_as_before() {
        // (§19.21) the bit set gives the list the old code made: the
        // locations sorted, each once, less those the call entered; with
        // values no location is (negative, past `eqtb_top`) among them
        let old = |vals: &[i32], created: &[i32]| {
            let mut v: Vec<i32> = vec![];
            let mut bound = 4096;
            for &p in vals {
                v.push(p);
                if v.len() >= bound {
                    v.sort_unstable();
                    v.dedup();
                    bound = 2 * v.len() + 4096;
                }
            }
            v.sort_unstable();
            v.dedup();
            v.retain(|p| !created.contains(p));
            v
        };
        let mut x = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move |m: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x % m
        };
        for round in 0..200 {
            let n = next(if round % 10 == 0 { 50_000 } else { 300 }) as usize;
            let span = 1 + next(k::eqtb_top as u64 + 200);
            let vals: Vec<i32> = (0..n)
                .map(|_| match next(50) {
                    0 => -(next(5) as i32) - 1,
                    1 => k::eqtb_top + next(70) as i32 - 3,
                    _ => next(span) as i32,
                })
                .collect();
            let created: Vec<i32> = (0..next(6))
                .map(|_| match vals.len() {
                    0 => 7,
                    l => vals[next(l as u64) as usize],
                })
                .collect();
            let mut set = LocSet::new();
            for &p in &vals {
                set.insert(p);
            }
            for &p in &created {
                set.remove(p);
            }
            let v = set.into_sorted();
            assert_eq!(v, old(&vals, &created), "round {round}");
            assert_eq!(v.capacity(), v.len(), "round {round}");
        }
    }

    #[test]
    fn a_registers_key_names_it_alone() {
        // (§19.21) `RegId::key` is one to one over the registers a
        // recording reads: `eqtb` locations and sparse registers of each
        // type
        let mut seen = std::collections::HashMap::new();
        let mut regs = vec![];
        for p in (0..=k::eqtb_top).step_by(97).chain([0, 1, k::eqtb_top]) {
            regs.push(RegId::Eqtb(p));
        }
        for t in 0..=TOK_VAL {
            for n in (0..=65535).step_by(61).chain([0, 255, 256, 32767, 65535]) {
                regs.push(RegId::Sa(t, n));
            }
        }
        for r in regs {
            if let Some(q) = seen.insert(r.key(), r) {
                assert_eq!(q, r, "{q:?} and {r:?} share a key");
            }
        }
    }

    #[test]
    fn a_list_made_at_its_size_holds_what_bm_tokens_reads() {
        // (§19.21) `bm_list` against `bm_tokens`: the same tokens, and
        // `None` exactly where `bm_tokens` gives up (a list longer than
        // `MAX_LIST + 1`)
        let mut g = Globals::new();
        let base = 1000;
        for n in [
            0,
            1,
            2,
            7,
            1000,
            MAX_LIST,
            MAX_LIST + 1,
            MAX_LIST + 2,
            MAX_LIST + 9,
        ] {
            for i in 0..n {
                let q = base + i;
                g.mem[q].set_hh_lh(0x100 + (i as i32 % 5000));
                g.mem[q].set_hh_rh(if i + 1 < n { (base + i + 1) as i32 } else { 0 });
            }
            let p = if n == 0 { 0 } else { base as i32 };
            let mut v = vec![];
            let ok = g.bm_tokens(p, &mut v);
            let l = g.bm_list(p);
            assert_eq!(ok, l.is_some(), "{n}");
            if let Some(l) = l {
                assert_eq!(&l[..], &v[..], "{n}");
            }
        }
    }

    #[test]
    fn what_a_checkpoint_restored_again_keeps_is_true_there() {
        // (§12.4) three macros and two names, over runs from checkpoint 7
        const HELD: i32 = 600; // the checkpoint's own
        const LATE: i32 = 601; // defined in the run, in a cell then free
        const REUSED: i32 = 602; // freed in the run, its cell used again
        fn define(g: &mut Globals, p: i32, e: i32, toks: &[i32]) {
            for (i, &t) in toks.iter().enumerate() {
                let q = e as usize + 1 + i;
                g.mem[q].set_hh_lh(t);
                g.mem[q].set_hh_rh(if i + 1 < toks.len() { q as i32 + 1 } else { 0 });
            }
            g.mem[e as usize].set_hh_rh(e + 1);
            g.eqtb[p as usize - 1].set_hh_b0(CALL);
            g.eqtb[p as usize - 1].set_hh_rh(e);
        }
        fn is(g: &Globals, p: i32, toks: &[i32]) -> bool {
            g.bm_meaning_is(p, &Meaning::Macro(CALL, intern_tokens(toks.to_vec())))
        }
        let walks = || seen_counts()[0];
        let mut g = Globals::new();
        let at_7 = |g: &mut Globals| {
            define(g, HELD, 1000, &[1, 2, 3]);
            define(g, REUSED, 3000, &[4, 5]);
            g.eqtb[LATE as usize - 1].set_hh_b0(k::undefined_cs);
            g.eqtb[LATE as usize - 1].set_hh_rh(0);
            after_restore(g, Now::At(7));
        };
        at_7(&mut g);
        assert!(is(&g, HELD, &[1, 2, 3]));
        define(&mut g, LATE, 2000, &[6]);
        assert!(is(&g, LATE, &[6]));
        g.flashtex_bm_freed(3000);
        g.flashtex_bm_freed(3000);
        assert_eq!(with_seen(&g, |s| s.freed_lists.len()), 1, "a list is noted once");
        define(&mut g, REUSED, 3000, &[7]);
        assert!(is(&g, REUSED, &[7]));
        let names = [Absent::new(vec![97, 98]), Absent::new(vec![98, 99])];
        assert!(g.bm_absent_hold(&names));

        // the old run's state, where an entry says nothing
        after_restore(&mut g, Now::OldRun);
        define(&mut g, HELD, 1000, &[8]);
        assert!(!is(&g, HELD, &[1, 2, 3]));

        at_7(&mut g);
        let n = walks();
        assert!(is(&g, HELD, &[1, 2, 3]));
        assert_eq!(walks(), n, "the checkpoint's own macro is not read again");
        assert!(is(&g, REUSED, &[4, 5]) && !is(&g, REUSED, &[7]));
        define(&mut g, LATE, 2000, &[9]);
        assert!(!is(&g, LATE, &[6]) && is(&g, LATE, &[9]));
        assert!(names.iter().all(|n| with_seen(&g, |s| s.is_absent(n))));
        // the first name is entered, as a macro
        let p = k::hash_base + 2 * 97 + 98;
        g.str_ptr = 2;
        g.str_start[1] = 0;
        g.str_start[2] = 2;
        g.str_pool[0] = 97;
        g.str_pool[1] = 98;
        g.hash[(p - k::hash_base) as usize].set_rh(1);
        define(&mut g, p, 4000, &[1]);
        g.flashtex_bm_new_cs(p);
        assert!(!g.bm_absent_hold(&names[..1]) && g.bm_absent_hold(&names[1..]));

        // another checkpoint uses nothing of it, and leaves it
        at_7(&mut g);
        after_restore(&mut g, Now::At(8));
        let n = walks();
        assert!(is(&g, HELD, &[1, 2, 3]));
        assert_eq!(walks(), n + 1);
        at_7(&mut g);
        assert!(is(&g, HELD, &[1, 2, 3]));
        assert_eq!(walks(), n + 1);
        // a kept state's macros were rewritten in place
        g.arena.macros_rewritten += 1;
        at_7(&mut g);
        assert!(is(&g, HELD, &[1, 2, 3]));
        assert_eq!(walks(), n + 2);
    }
}
