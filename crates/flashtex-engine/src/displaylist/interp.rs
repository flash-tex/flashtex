//! The page's content stream, read as a PDF viewer reads it, into
//! display-list items.
//!
//! The bytes are exactly those pdfTeX's `pdf_hlist_out`/`pdf_vlist_out` wrote
//! for the page (or form), so every position here is the position in the
//! PDF: the text matrix after `Td`/`Tm` and each glyph's advance (the font's
//! `/Widths` entry, which pdfTeX computes as `divide_scaled(char_width,
//! pdf_font_size, 4)` tenths), the `TJ` adjustments, and the `cm`s of rules,
//! images, forms and literals, all in exact decimal arithmetic
//! ([`super::fixed`]), then rounded once to scaled points.
//!
//! What a node of the box contributed is known from the markers the
//! traversal left ([`Marker`]): each item takes the span of the last marker
//! at or before the byte that drew it.

use super::fixed::{viewer_read, Fx, Mat};
use flashtex_display_list::page::{
    flags, paint, Color, FillPattern, Item, Page, Path, RuleKind, Seg, StreamKind, Stroke,
    NO_COLUMN,
};
use std::collections::HashMap;
use std::sync::Arc;

/// A tiling pattern as the PDF has it (FILL_PATTERN, spec §4.11): its
/// stream dictionary and its cell's content stream.
#[derive(Clone, Debug, PartialEq)]
pub struct Pattern {
    pub dict: Vec<u8>,
    pub content: Vec<u8>,
}

/// Where the traversal was in the stream when it output a node.
#[derive(Clone, Copy, Debug)]
pub struct Marker {
    pub offset: u32,
    pub span: u32,
    pub col: u16,
}

/// The parts of the graphics state a PDF form takes from where it is
/// drawn (`Do`), as bits: what a form reads before it sets them
/// ([`Output::reads`]), and what differs from a new page's where a form is
/// drawn. A display-list FORM starts from a new page's state (spec §4.3), so
/// a form drawn in another state is the PDF's only when it reads none of
/// what differs.
pub mod state {
    pub const FILL: u32 = 1 << 0;
    pub const STROKE: u32 = 1 << 1;
    pub const TR: u32 = 1 << 2;
    pub const WIDTH: u32 = 1 << 3;
    pub const CAP: u32 = 1 << 4;
    pub const JOIN: u32 = 1 << 5;
    pub const MITER: u32 = 1 << 6;
    pub const DASH: u32 = 1 << 7;
    pub const TC: u32 = 1 << 8;
    pub const TW: u32 = 1 << 9;
    pub const TZ: u32 = 1 << 10;
    pub const TL: u32 = 1 << 11;
    pub const TS: u32 = 1 << 12;
    /// The constant alpha `ca` and `CA` (an ExtGState's, `gs`): whatever
    /// paints with the fill or stroke colour paints with it too.
    pub const FILL_ALPHA: u32 = 1 << 13;
    pub const STROKE_ALPHA: u32 = 1 << 14;
    /// What a stroke paints with besides its colour.
    pub const PEN: u32 = WIDTH | CAP | JOIN | MITER | DASH;
    pub const ALL: u32 = (1 << 15) - 1;
    /// Not a part of the state: the form draws an included PDF page while
    /// it still inherits a colour or the text render mode. The page paints
    /// with what it is drawn in, while the client's IMAGE starts black, so
    /// the form is the PDF's only where those are black (a FORM's
    /// INHERITS does not reach into an IMAGE).
    pub const STRICT: u32 = 1 << 15;
    /// Not a part of the state: a form paints, with an alpha it inherits,
    /// what cannot take that alpha item by item as a FORM does (§4.9): an
    /// included PDF page without a group. Drawn under an alpha other than
    /// 1, it is UNSUPPORTED ([`Output::reads`]).
    pub const WHOLE_ALPHA: u32 = 1 << 16;
}

/// What an ExtGState sets that the display list carries (`gs`, spec
/// §11.3): the constant alphas; a key it leaves out leaves the state as it
/// is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExtG {
    pub fill_alpha: Option<f64>,
    pub stroke_alpha: Option<f64>,
    /// `/SMask`: `Some(None)` for `/None`, `Some(Some(n))` for a luminosity
    /// mask whose group is the form XObject of object `n`.
    pub soft_mask: Option<Option<u32>>,
}

/// What the interpreter needs from the engine.
pub trait Env {
    /// The `/Widths` entry of `code` in font `/F<font>`, in tenths of a
    /// glyph-space unit (pdfTeX writes `w/10` with one decimal), or `None`.
    fn width(&mut self, font: u32, code: u8) -> Option<i64>;
    /// The advance of `code` in font `/F<font>` for a font size of 1, as
    /// the fraction `n/d` of text space: the `/Widths` entry times the
    /// font's `/FontMatrix`. By default a font with pdfTeX's `/FontMatrix`
    /// of 0.001 (Type 1, TrueType, OpenType): `(width, 10_000)`; a PK font
    /// written as Type 3 has its own (writet3.rs).
    fn advance(&mut self, font: u32, code: u8) -> Option<(i64, i64)> {
        self.width(font, code).map(|w| (w, 10_000))
    }
    /// Why the glyphs of font `/F<font>` cannot be drawn from the display
    /// list, if they cannot: the page is then flagged incomplete where the
    /// font is first used.
    fn font_problem(&mut self, _font: u32) -> Option<String> {
        None
    }
    /// Whether TeX has typeset `code` in font `/F<font>` (pdfTeX's
    /// `pdf_char_marked`, on the font or on one sharing its PDF font
    /// object). A code it has not typeset, shown by a `\pdfliteral`, is not
    /// in the PDF's font subset, and outside `/FirstChar`..`/LastChar` its
    /// width is 0: the display list cannot draw it from the font program.
    /// By default, every code.
    fn typeset(&mut self, _font: u32, _code: u8) -> bool {
        true
    }
    /// Whether image `/Im<n>` is an included PDF page: pdfTeX writes it as
    /// a Form XObject (pdftoepdf), whose content inherits the graphics
    /// state it is drawn in, while the client draws the page from a new
    /// graphics state. By default, no.
    fn image_is_pdf_page(&mut self, _image: u32) -> bool {
        false
    }
    /// The resource-name prefix (`\pdfpkresolution`'s `pdf_resname_prefix`).
    fn resname_prefix(&self) -> &[u8];
    /// The dictionary of shading `/<name>` of this stream's resources, as
    /// the PDF has it, when v3 carries it (SHADING, spec §4.8); else `None`.
    fn shading(&mut self, _name: &[u8]) -> Option<Vec<u8>> {
        None
    }
    /// What form `/Fm<form>` reads of the state it is drawn in
    /// ([`Output::reads`], [`state`]), when the engine has written the form
    /// and its display list is known; else `None`.
    fn form_reads(&mut self, _form: u32) -> Option<u32> {
        None
    }
    /// What ExtGState `/<name>` of this stream's resources sets, or why the
    /// display list cannot carry it (the reason the page gives: `gs` when
    /// the engine does not know the dictionary).
    fn ext_gstate(&mut self, _name: &[u8]) -> Result<ExtG, String> {
        Err("gs".into())
    }
    /// The `/Fm` number of the form XObject that is object `obj` (a soft
    /// mask's group, `/G obj 0 R`), when pdfTeX has written it; else why
    /// the mask cannot be carried.
    fn soft_mask_form(&mut self, _obj: u32) -> Result<u32, String> {
        Err("gs /SMask".into())
    }
    /// Whether image `/Im<image>` is an included PDF page whose Form
    /// XObject is a transparency group (`Some(true)`) or is not
    /// (`Some(false)`); `None` for a raster image (or one not known).
    fn image_group(&mut self, _image: u32) -> Option<bool> {
        None
    }
    /// Colour space `/<name>` of this stream's resources, when it is a
    /// pattern space v3 carries: `[/Pattern /DeviceGray]`, `/DeviceRGB` or
    /// `/DeviceCMYK` (uncoloured patterns: the base's component count), or
    /// `/Pattern` (coloured: 0). Else `None`.
    fn pattern_space(&mut self, _name: &[u8]) -> Option<u8> {
        None
    }
    /// Pattern `/<name>` of this stream's resources, when v3 carries it (a
    /// tiling pattern whose cell needs no resources, spec §4.11), or why
    /// not.
    fn pattern(&mut self, _name: &[u8]) -> Result<Arc<Pattern>, String> {
        Err("fill colour space".into())
    }
    /// What image `/Im<image>` reads of the state it is drawn in, when it
    /// is an included PDF page (a Form XObject): what its content paints
    /// with before it sets it ([`super::reads`]). By default anything.
    fn image_reads(&mut self, _image: u32) -> u32 {
        state::ALL
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Obj {
    /// The value, and as the viewer reads the token (`viewer_read`, ORIGINS).
    Num(Fx, f64),
    Name(Vec<u8>),
    /// A string's bytes and the stream offset of each.
    Str(Vec<u8>, Vec<u32>),
    Arr(Vec<Obj>),
    Dict,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
struct Col {
    /// 1, 3 or 4 components; 0 for an unsupported space.
    n: u8,
    v: Vec<Fx>,
    /// In a pattern colour space (`cs`): the base's components (0 for a
    /// coloured pattern), and the pattern once `scn` names one v3 carries
    /// (`v` is then the uncoloured pattern's colour).
    space: Option<u8>,
    pat: Option<Arc<Pattern>>,
}

/// `Col::n` of the colour a form inherits from where it is drawn.
const INHERITED: u8 = 0xFF;
/// The text render mode a form inherits from where it is drawn.
const TR_INHERITED: u8 = 0xFF;

impl Col {
    fn black() -> Col {
        Col::device(1, vec![Fx::ZERO])
    }
    fn device(n: u8, v: Vec<Fx>) -> Col {
        Col {
            n,
            v,
            space: None,
            pat: None,
        }
    }
    /// A form's colour before it sets one: the colour where it is drawn
    /// (flags::INHERITS, spec §4.3).
    fn inherited() -> Col {
        Col::device(INHERITED, vec![])
    }
    fn wire(&self) -> Color {
        Color(self.v.iter().map(|x| x.to_f64()).collect())
    }
}

#[derive(Clone, Debug)]
struct GState {
    ctm: Mat,
    /// The CTM in binary64, as the viewer computes it (ORIGINS, [`F6`]).
    ctm_f: F6,
    fill: Col,
    stroke: Col,
    line_width: Fx,
    cap: u8,
    join: u8,
    miter: Fx,
    dash: Vec<Fx>,
    phase: Fx,
    // text state (part of the graphics state in PDF)
    tc: Fx,
    tw: Fx,
    tz: Fx,
    tl: Fx,
    font: Option<u32>,
    fs: Fx,
    tr: u8,
    ts: Fx,
    // what the client has been told (restored with the graphics state)
    told_fill: Col,
    told_stroke: Col,
    told_tr: u8,
    /// The pen stroked glyphs are drawn with that the client has been told
    /// (LINE_STATE, spec §11.4): a new graphics state's until one is sent.
    told_pen: Stroke,
    /// The line state an included PDF page starts from that the client has
    /// been told (IMAGE_LINE_STATE, `image-state`, spec §5.2): in user
    /// space, not stream space as `told_pen`; a new graphics state's until
    /// one is sent (a FORM starts from it too, as the client's FORM does).
    told_image_pen: Stroke,
    /// `ca` and `CA`, and what the client has been told of them.
    fill_alpha: f64,
    stroke_alpha: f64,
    told_fill_alpha: f64,
    told_stroke_alpha: f64,
    /// A SOFT_MASK is in effect (the client clips to it).
    soft_mask: bool,
    /// In a form: the parts of the state ([`state`]) it has not set, which
    /// the PDF takes from where the form is drawn. None on a page.
    inherited: u32,
}

impl GState {
    fn new(ctm: Mat) -> GState {
        GState {
            ctm,
            ctm_f: ctm.0.map(Fx::viewer_f64),
            fill: Col::black(),
            stroke: Col::black(),
            line_width: Fx::ONE,
            cap: 0,
            join: 0,
            miter: Fx::from_int(10),
            dash: vec![],
            phase: Fx::ZERO,
            tc: Fx::ZERO,
            tw: Fx::ZERO,
            tz: Fx::from_int(100),
            tl: Fx::ZERO,
            font: None,
            fs: Fx::ZERO,
            tr: 0,
            ts: Fx::ZERO,
            told_fill: Col::black(),
            told_stroke: Col::black(),
            told_tr: 0,
            told_pen: default_pen(),
            told_image_pen: default_pen(),
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            told_fill_alpha: 1.0,
            told_stroke_alpha: 1.0,
            soft_mask: false,
            inherited: 0,
        }
    }
}

/// The result: the page's items and tables, and the resources it used.
pub struct Output {
    pub page: Page,
    pub fonts: Vec<u32>,
    pub images: Vec<u32>,
    pub forms: Vec<u32>,
    /// Of a form: the parts of the state ([`state`]) it paints with before
    /// it sets them, which the PDF takes from where it is drawn.
    pub reads: u32,
    /// Of a form: the forms it draws that were not known yet (pdfTeX
    /// writes a nested form after the form that draws it), each with the
    /// parts of the state it inherits there; what they read of those parts
    /// this form reads too, once they are known.
    pub deferred: Vec<(u32, u32)>,
}

struct Interp<'a, E: Env> {
    env: &'a mut E,
    s: &'a [u8],
    i: usize,
    /// Box height in bp: y down = height - y.
    height: Fx,
    markers: &'a [Marker],
    mi: usize,
    page: Page,
    mats: HashMap<[i128; 6], u32>,
    gs: GState,
    stack: Vec<GState>,
    tm: Mat,
    tlm: Mat,
    /// The text and text line matrices in binary64 (ORIGINS, [`F6`]).
    tm_f: F6,
    tlm_f: F6,
    in_text: bool,
    path: Vec<Seg>,
    /// Path coordinates in Fx, for rule detection.
    fx_path: Vec<(u8, Fx, Fx)>,
    /// The path is exactly one `re`: (x, y, w, h).
    only_re: Option<(Fx, Fx, Fx, Fx)>,
    re_count: u32,
    clip_pending: Option<u8>,
    told_matrix: u32,
    told_span: u32,
    fonts: Vec<u32>,
    images: Vec<u32>,
    forms: Vec<u32>,
    /// [`Output::reads`].
    reads: u32,
    /// [`Output::deferred`].
    deferred: Vec<(u32, u32)>,
    unsupported: HashMap<String, u32>,
    /// The glyph advances of the current font at the current size.
    adv: AdvCache,
    /// The glyph matrix `show` last asked [`Self::matrix`] for, by what it
    /// is a function of: the font size, `Tz` and the text rendering
    /// matrix's linear part. A `TJ` shows each of its strings with the same
    /// one, and the product costs twelve 128-bit divisions.
    glyph_mat: Option<([Fx; 6], u32)>,
    /// The operands' buffers, kept for the next operator's (a page has
    /// thousands of strings and arrays: one allocation each, otherwise).
    pool: Pool,
}

/// Emptied buffers of operands an operator has used.
#[derive(Default)]
struct Pool {
    bytes: Vec<Vec<u8>>,
    offs: Vec<Vec<u32>>,
    arrs: Vec<Vec<Obj>>,
}

impl Pool {
    fn bytes(&mut self) -> Vec<u8> {
        self.bytes.pop().unwrap_or_default()
    }
    fn offs(&mut self) -> Vec<u32> {
        self.offs.pop().unwrap_or_default()
    }
    fn arr(&mut self) -> Vec<Obj> {
        self.arrs.pop().unwrap_or_default()
    }
    /// Take back `o`'s buffers, emptied.
    fn put(&mut self, o: Obj) {
        match o {
            Obj::Name(mut b) => {
                b.clear();
                self.bytes.push(b);
            }
            Obj::Str(mut b, mut offs) => {
                b.clear();
                offs.clear();
                self.bytes.push(b);
                self.offs.push(offs);
            }
            Obj::Arr(mut a) => {
                for x in a.drain(..) {
                    self.put(x);
                }
                self.arrs.push(a);
            }
            Obj::Num(..) | Obj::Dict | Obj::Other => {}
        }
    }
}

/// Each code's advance in font `font` at size `fs` (`Env::advance`, then
/// scaled exactly as `show` scales it), filled as glyphs are shown: the
/// interpreter asked the environment (thread-local tables behind hashed
/// look-ups) and divided in 128 bits for every glyph. The environment's
/// answer for a font and code does not change while a stream is read.
struct AdvCache {
    font: u32,
    fs: Fx,
    known: [bool; 256],
    val: Box<[Option<(Fx, f64)>; 256]>,
    /// `Env::typeset` of each code, asked with its advance.
    typeset: [bool; 256],
}

impl AdvCache {
    fn new() -> AdvCache {
        AdvCache {
            font: u32::MAX,
            fs: Fx::ZERO,
            known: [false; 256],
            val: Box::new([None; 256]),
            typeset: [true; 256],
        }
    }
    fn reset(&mut self, font: u32, fs: Fx) {
        self.font = font;
        self.fs = fs;
        self.known = [false; 256];
    }
    /// `Some(advance)` once known (the advance itself may be `None`).
    #[inline]
    fn get(&self, code: u8) -> Option<Option<(Fx, f64)>> {
        self.known[code as usize].then(|| self.val[code as usize])
    }
    fn set(&mut self, code: u8, a: Option<(Fx, f64)>, typeset: bool) {
        self.known[code as usize] = true;
        self.val[code as usize] = a;
        self.typeset[code as usize] = typeset;
    }
}

/// Read `stream` (a page's or form's content, `height` its box height in
/// bp, `ctm` the matrix in force at its start).
pub fn interpret<E: Env>(
    env: &mut E,
    kind: StreamKind,
    index: u32,
    stream: &[u8],
    height: Fx,
    ctm: Mat,
    markers: &[Marker],
) -> Output {
    let mut page = Page::new(kind, index);
    let mut gs = GState::new(ctm);
    if kind == StreamKind::Form {
        // A PDF form starts from the state where it is drawn (pdfTeX writes
        // no colour at a form's start): every colour and text render mode
        // the form sets is told, and until it sets one the client keeps
        // the one it draws the form in (flags::INHERITS, spec §4.3).
        page.flags |= flags::INHERITS;
        gs.fill = Col::inherited();
        gs.stroke = Col::inherited();
        gs.told_fill = Col::inherited();
        gs.told_stroke = Col::inherited();
        gs.tr = TR_INHERITED;
        gs.told_tr = TR_INHERITED;
        // (what it paints with before setting it, it reads: `Output::reads`)
        gs.inherited = state::ALL;
        // A FORM's alphas are those where it is drawn (spec §4.9): one it
        // sets is told whatever it is.
        gs.told_fill_alpha = f64::NAN;
        gs.told_stroke_alpha = f64::NAN;
    }
    let mut it = Interp {
        env,
        s: stream,
        i: 0,
        height,
        markers,
        mi: 0,
        page,
        mats: HashMap::new(),
        gs,
        stack: Vec::new(),
        tm: Mat::IDENTITY,
        tlm: Mat::IDENTITY,
        tm_f: F6_IDENTITY,
        tlm_f: F6_IDENTITY,
        in_text: false,
        path: Vec::new(),
        fx_path: Vec::new(),
        only_re: None,
        re_count: 0,
        clip_pending: None,
        told_matrix: 0,
        told_span: 0,
        fonts: Vec::new(),
        images: Vec::new(),
        forms: Vec::new(),
        reads: 0,
        deferred: Vec::new(),
        unsupported: HashMap::new(),
        adv: AdvCache::new(),
        glyph_mat: None,
        pool: Pool::default(),
    };
    it.run();
    Output {
        page: it.page,
        fonts: it.fonts,
        images: it.images,
        forms: it.forms,
        reads: it.reads,
        deferred: it.deferred,
    }
}

fn is_ws(c: u8) -> bool {
    matches!(c, b' ' | b'\n' | b'\r' | b'\t' | b'\x0c' | 0)
}

/// A matrix in binary64 for ORIGINS (spec §4.2): the glyph origins as the
/// reference PDF viewer (Core Graphics, DESIGN.md §6.2) evaluates the
/// content stream, in IEEE double arithmetic in its order of operations,
/// with numbers read by [`Fx::viewer_f64`] (but `TJ` adjustments and
/// `/Widths` as the nearest double). The exact decimal origin, which the sp
/// position rounds, differs from it by a few ulps; at a pixel edge those
/// ulps decide a pixel, so the preview draws this one.
pub type F6 = [f64; 6];

/// The pen a client strokes glyphs with until a LINE_STATE (spec §11.4): a
/// new graphics state's, in stream space.
fn default_pen() -> Stroke {
    Stroke {
        width: 1.0,
        cap: 0,
        join: 0,
        miter: 10.0,
        dash: vec![],
        phase: 0.0,
    }
}

pub const F6_IDENTITY: F6 = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `m × n` (apply `m`, then `n`), evaluated left to right.
pub fn f6_then(m: &F6, n: &F6) -> F6 {
    let [a, b, c, d, e, f] = *m;
    let [a2, b2, c2, d2, e2, f2] = *n;
    [
        a * a2 + b * c2,
        a * b2 + b * d2,
        c * a2 + d * c2,
        c * b2 + d * d2,
        e * a2 + f * c2 + e2,
        e * b2 + f * d2 + f2,
    ]
}

/// `[1 0 0 1 tx ty] × m`, as `CGAffineTransformTranslate(m, tx, ty)`.
pub fn f6_translate(m: &F6, tx: f64, ty: f64) -> F6 {
    let [a, b, c, d, e, f] = *m;
    [a, b, c, d, tx * a + ty * c + e, tx * b + ty * d + f]
}

/// The double nearest to `n / d` (d > 0).
fn nearest_ratio(n: i128, d: i128) -> f64 {
    const EXACT: u128 = 1 << 53;
    if n.unsigned_abs() <= EXACT && d.unsigned_abs() <= EXACT {
        n as f64 / d as f64
    } else {
        Fx(super::fixed::div_round(
            n.saturating_mul(super::fixed::ONE),
            d,
        ))
        .to_f64()
    }
}

fn is_delim(c: u8) -> bool {
    matches!(
        c,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

enum Tok<'a> {
    Obj(Obj),
    ArrOpen,
    ArrClose,
    DictOpen,
    DictClose,
    Op(&'a [u8]),
}

impl<'a, E: Env> Interp<'a, E> {
    fn run(&mut self) {
        let mut ops: Vec<Obj> = Vec::new();
        // Nested arrays under construction.
        let mut arrs: Vec<Vec<Obj>> = Vec::new();
        let mut dict_depth = 0u32;
        loop {
            let start = self.i;
            let Some(t) = self.token() else { break };
            let obj = match t {
                Tok::Obj(o) => o,
                Tok::ArrOpen => {
                    arrs.push(self.pool.arr());
                    continue;
                }
                Tok::ArrClose => match arrs.pop() {
                    Some(a) => Obj::Arr(a),
                    None => continue,
                },
                Tok::DictOpen => {
                    dict_depth += 1;
                    continue;
                }
                Tok::DictClose => {
                    dict_depth = dict_depth.saturating_sub(1);
                    if dict_depth == 0 {
                        // A whole dictionary is one operand (BDC's).
                        if let Some(a) = arrs.last_mut() {
                            a.push(Obj::Dict);
                        } else {
                            ops.push(Obj::Dict);
                        }
                    }
                    continue;
                }
                Tok::Op(op) => {
                    if dict_depth > 0 {
                        continue; // `true`, `null` inside a dictionary
                    }
                    if !arrs.is_empty() {
                        arrs.last_mut().unwrap().push(Obj::Other);
                        continue;
                    }
                    self.op(op, &ops, start as u32);
                    for o in ops.drain(..) {
                        self.pool.put(o);
                    }
                    continue;
                }
            };
            if dict_depth > 0 {
                continue;
            }
            if let Some(a) = arrs.last_mut() {
                a.push(obj);
            } else {
                ops.push(obj);
            }
        }
    }

    fn token(&mut self) -> Option<Tok<'a>> {
        let s = self.s;
        loop {
            while self.i < s.len() && is_ws(s[self.i]) {
                self.i += 1;
            }
            if self.i >= s.len() {
                return None;
            }
            if s[self.i] == b'%' {
                while self.i < s.len() && s[self.i] != b'\n' && s[self.i] != b'\r' {
                    self.i += 1;
                }
                continue;
            }
            break;
        }
        let c = s[self.i];
        match c {
            b'[' => {
                self.i += 1;
                Some(Tok::ArrOpen)
            }
            b']' => {
                self.i += 1;
                Some(Tok::ArrClose)
            }
            b'<' if s.get(self.i + 1) == Some(&b'<') => {
                self.i += 2;
                Some(Tok::DictOpen)
            }
            b'>' if s.get(self.i + 1) == Some(&b'>') => {
                self.i += 2;
                Some(Tok::DictClose)
            }
            b'<' => {
                self.i += 1;
                let mut bytes = self.pool.bytes();
                let mut offs = self.pool.offs();
                let mut hi: Option<u8> = None;
                let mut at = self.i as u32;
                while self.i < s.len() && s[self.i] != b'>' {
                    let h = s[self.i];
                    let v = match h {
                        b'0'..=b'9' => Some(h - b'0'),
                        b'a'..=b'f' => Some(h - b'a' + 10),
                        b'A'..=b'F' => Some(h - b'A' + 10),
                        _ => None,
                    };
                    if let Some(v) = v {
                        match hi {
                            None => {
                                hi = Some(v);
                                at = self.i as u32;
                            }
                            Some(x) => {
                                bytes.push(x * 16 + v);
                                offs.push(at);
                                hi = None;
                            }
                        }
                    }
                    self.i += 1;
                }
                if let Some(x) = hi {
                    bytes.push(x * 16);
                    offs.push(at);
                }
                self.i += 1;
                Some(Tok::Obj(Obj::Str(bytes, offs)))
            }
            b'(' => Some(Tok::Obj(self.literal_string())),
            b'/' => {
                self.i += 1;
                let st = self.i;
                while self.i < s.len() && !is_ws(s[self.i]) && !is_delim(s[self.i]) {
                    self.i += 1;
                }
                let mut name = self.pool.bytes();
                unescape_name(&s[st..self.i], &mut name);
                Some(Tok::Obj(Obj::Name(name)))
            }
            b')' | b'>' | b'{' | b'}' => {
                self.i += 1;
                Some(Tok::Obj(Obj::Other))
            }
            _ => {
                let st = self.i;
                while self.i < s.len() && !is_ws(s[self.i]) && !is_delim(s[self.i]) {
                    self.i += 1;
                }
                let w = &s[st..self.i];
                if let Some(v) = Fx::parse(w) {
                    let f = viewer_read(w).unwrap_or_else(|| v.viewer_f64());
                    Some(Tok::Obj(Obj::Num(v, f)))
                } else if w == b"BI" {
                    self.skip_inline_image();
                    Some(Tok::Op(b"BI"))
                } else {
                    Some(Tok::Op(w))
                }
            }
        }
    }

    fn literal_string(&mut self) -> Obj {
        let s = self.s;
        self.i += 1; // (
        let mut depth = 1;
        let mut bytes = self.pool.bytes();
        let mut offs = self.pool.offs();
        while self.i < s.len() {
            let at = self.i as u32;
            let c = s[self.i];
            self.i += 1;
            match c {
                b'(' => {
                    depth += 1;
                    bytes.push(c);
                    offs.push(at);
                }
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    bytes.push(c);
                    offs.push(at);
                }
                b'\\' => {
                    let Some(&e) = s.get(self.i) else { break };
                    self.i += 1;
                    let v = match e {
                        b'n' => Some(b'\n'),
                        b'r' => Some(b'\r'),
                        b't' => Some(b'\t'),
                        b'b' => Some(8),
                        b'f' => Some(12),
                        b'\r' => {
                            if s.get(self.i) == Some(&b'\n') {
                                self.i += 1;
                            }
                            None
                        }
                        b'\n' => None,
                        b'0'..=b'7' => {
                            let mut v = (e - b'0') as u32;
                            for _ in 0..2 {
                                match s.get(self.i) {
                                    Some(&d @ b'0'..=b'7') => {
                                        v = v * 8 + (d - b'0') as u32;
                                        self.i += 1;
                                    }
                                    _ => break,
                                }
                            }
                            Some((v & 0xff) as u8)
                        }
                        other => Some(other),
                    };
                    if let Some(v) = v {
                        bytes.push(v);
                        offs.push(at);
                    }
                }
                b'\r' => {
                    // An end of line in a string is a newline.
                    if s.get(self.i) == Some(&b'\n') {
                        self.i += 1;
                    }
                    bytes.push(b'\n');
                    offs.push(at);
                }
                _ => {
                    bytes.push(c);
                    offs.push(at);
                }
            }
        }
        Obj::Str(bytes, offs)
    }

    fn skip_inline_image(&mut self) {
        // To `ID`, then to an `EI` between white space.
        let s = self.s;
        while self.i + 1 < s.len() {
            if s[self.i] == b'I'
                && s[self.i + 1] == b'D'
                && (self.i == 0 || is_ws(s[self.i - 1]))
                && s.get(self.i + 2).is_none_or(|&c| is_ws(c))
            {
                self.i += 3;
                break;
            }
            self.i += 1;
        }
        while self.i + 1 < s.len() {
            if is_ws(s[self.i - 1])
                && s[self.i] == b'E'
                && s[self.i + 1] == b'I'
                && s.get(self.i + 2).is_none_or(|&c| is_ws(c))
            {
                self.i += 2;
                return;
            }
            self.i += 1;
        }
        self.i = s.len();
    }

    // ---------------------------------------------------------------------
    // output

    fn unsupported(&mut self, what: &str) {
        let n = match self.unsupported.get(what) {
            Some(&n) => n,
            None => {
                let n = self.page.unsupported.len() as u32;
                self.page.unsupported.push(what.to_string());
                self.unsupported.insert(what.to_string(), n);
                n
            }
        };
        self.page.flags |= flags::INCOMPLETE;
        self.page.items.push(Item::Unsupported(n));
    }

    fn matrix(&mut self, m: &Mat) -> u32 {
        if *m == Mat::IDENTITY {
            return 0;
        }
        let key = m.0.map(|x| x.0);
        if let Some(&n) = self.mats.get(&key) {
            return n;
        }
        self.page.matrices.push(m.to_f64());
        let n = self.page.matrices.len() as u32;
        self.mats.insert(key, n);
        n
    }

    /// The marker for stream offset `at`: (span, column).
    fn source(&mut self, at: u32) -> (u32, u16) {
        let m = self.markers;
        while self.mi + 1 < m.len() && m[self.mi + 1].offset <= at {
            self.mi += 1;
        }
        match m.get(self.mi) {
            Some(mk) if mk.offset <= at => (mk.span, mk.col),
            _ => (0, NO_COLUMN),
        }
    }

    fn set_span(&mut self, at: u32) -> u16 {
        let (span, col) = self.source(at);
        if span != self.told_span {
            self.page.items.push(Item::Span(span));
            self.told_span = span;
        }
        col
    }

    fn tell_fill_alpha(&mut self) {
        // (an alpha a form inherits, the reader's FORM inherits too)
        if self.gs.inherited & state::FILL_ALPHA == 0
            && self.gs.fill_alpha != self.gs.told_fill_alpha
        {
            self.page.items.push(Item::FillAlpha(self.gs.fill_alpha));
            self.gs.told_fill_alpha = self.gs.fill_alpha;
        }
    }

    fn tell_fill(&mut self) {
        self.tell_fill_as(false);
    }

    /// The fill colour for what follows; `path`: a PATH fills with it, the
    /// one item a fill in a pattern is sent for (spec §4.11: glyphs and
    /// rules in a pattern stay UNSUPPORTED).
    fn tell_fill_as(&mut self, path: bool) {
        self.tell_fill_alpha();
        if self.gs.fill.pat.is_some() && !path {
            self.unsupported("fill colour space");
            return;
        }
        if self.gs.fill != self.gs.told_fill {
            if let Some(p) = self.gs.fill.pat.clone() {
                self.page
                    .items
                    .push(Item::FillPattern(Box::new(FillPattern {
                        dict: p.dict.clone(),
                        content: p.content.clone(),
                        color: self.gs.fill.v.iter().map(|x| x.to_f64()).collect(),
                    })));
            } else if self.gs.fill.n == 0
                || self.gs.fill.n == INHERITED
                || self.gs.fill.space.is_some()
            {
                self.unsupported("fill colour space");
            } else {
                self.page.items.push(Item::FillColor(self.gs.fill.wire()));
            }
            self.gs.told_fill = self.gs.fill.clone();
        }
    }

    fn tell_stroke_alpha(&mut self) {
        if self.gs.inherited & state::STROKE_ALPHA == 0
            && self.gs.stroke_alpha != self.gs.told_stroke_alpha
        {
            self.page
                .items
                .push(Item::StrokeAlpha(self.gs.stroke_alpha));
            self.gs.told_stroke_alpha = self.gs.stroke_alpha;
        }
    }

    fn tell_stroke(&mut self) {
        self.tell_stroke_alpha();
        if self.gs.stroke != self.gs.told_stroke {
            if self.gs.stroke.n == 0 || self.gs.stroke.n == INHERITED {
                self.unsupported("stroke colour space");
            } else {
                self.page
                    .items
                    .push(Item::StrokeColor(self.gs.stroke.wire()));
            }
            self.gs.told_stroke = self.gs.stroke.clone();
        }
    }

    fn y_down(&self, y: Fx) -> i32 {
        clamp32((self.height - y).to_sp())
    }

    // ---------------------------------------------------------------------
    // operators

    fn nums<const N: usize>(ops: &[Obj]) -> Option<[Fx; N]> {
        if ops.len() < N {
            return None;
        }
        let mut out = [Fx::ZERO; N];
        for (k, o) in ops[ops.len() - N..].iter().enumerate() {
            match o {
                Obj::Num(v, _) => out[k] = *v,
                _ => return None,
            }
        }
        Some(out)
    }

    /// The last `N` operands as `nums` gives them, and each as the viewer
    /// reads its token (ORIGINS, [`F6`]).
    fn nums_f<const N: usize>(ops: &[Obj]) -> Option<([Fx; N], [f64; N])> {
        let v = Self::nums::<N>(ops)?;
        let mut f = [0.0; N];
        for (k, o) in ops[ops.len() - N..].iter().enumerate() {
            if let Obj::Num(_, x) = o {
                f[k] = *x;
            }
        }
        Some((v, f))
    }

    fn op(&mut self, op: &[u8], ops: &[Obj], at: u32) {
        match op {
            b"q" => {
                self.stack.push(self.gs.clone());
                self.page.items.push(Item::Save);
            }
            b"Q" => {
                if let Some(g) = self.stack.pop() {
                    self.gs = g;
                    self.page.items.push(Item::Restore);
                }
            }
            b"cm" => {
                if let Some((m, m_f)) = Self::nums_f::<6>(ops) {
                    self.gs.ctm = Mat(m).then(&self.gs.ctm);
                    self.gs.ctm_f = f6_then(&m_f, &self.gs.ctm_f);
                }
            }
            b"w" => {
                if let Some([v]) = Self::nums::<1>(ops) {
                    self.gs.line_width = v;
                    self.gs.inherited &= !state::WIDTH;
                }
            }
            b"J" => {
                if let Some([v]) = Self::nums::<1>(ops) {
                    self.gs.cap = (v.0 / super::fixed::ONE).clamp(0, 2) as u8;
                    self.gs.inherited &= !state::CAP;
                }
            }
            b"j" => {
                if let Some([v]) = Self::nums::<1>(ops) {
                    self.gs.join = (v.0 / super::fixed::ONE).clamp(0, 2) as u8;
                    self.gs.inherited &= !state::JOIN;
                }
            }
            b"M" => {
                if let Some([v]) = Self::nums::<1>(ops) {
                    self.gs.miter = v;
                    self.gs.inherited &= !state::MITER;
                }
            }
            b"d" => {
                if let (Some(Obj::Arr(a)), Some(Obj::Num(p, _))) = (ops.first(), ops.get(1)) {
                    self.gs.dash = a
                        .iter()
                        .filter_map(|o| if let Obj::Num(v, _) = o { Some(*v) } else { None })
                        .collect();
                    self.gs.phase = *p;
                    self.gs.inherited &= !state::DASH;
                }
            }
            b"ri" | b"i" => {}
            b"gs" => {
                let g = match ops.last() {
                    Some(Obj::Name(nm)) => self.env.ext_gstate(nm),
                    _ => Err("gs".into()),
                };
                match g {
                    Ok(g) => {
                        if let Some(a) = g.fill_alpha {
                            self.gs.fill_alpha = a;
                            self.gs.inherited &= !state::FILL_ALPHA;
                        }
                        if let Some(a) = g.stroke_alpha {
                            self.gs.stroke_alpha = a;
                            self.gs.inherited &= !state::STROKE_ALPHA;
                        }
                        match g.soft_mask {
                            None => {}
                            // The client's mask is a clip: Q ends it, a
                            // later `gs` cannot.
                            Some(None) if self.gs.soft_mask => self.unsupported("gs /SMask /None"),
                            Some(None) => {}
                            Some(Some(_)) if self.gs.soft_mask => self.unsupported("gs /SMask"),
                            Some(Some(obj)) => self.soft_mask(obj),
                        }
                    }
                    Err(why) => self.unsupported(&why),
                }
            }
            // path construction
            b"m" | b"l" => {
                if let Some([x, y]) = Self::nums::<2>(ops) {
                    self.only_re = None;
                    let k = if op == b"m" { 0 } else { 1 };
                    self.fx_path.push((k, x, y));
                    self.path.push(if k == 0 {
                        Seg::Move(x.to_f64(), y.to_f64())
                    } else {
                        Seg::Line(x.to_f64(), y.to_f64())
                    });
                    self.re_count = u32::MAX;
                }
            }
            b"c" | b"v" | b"y" => {
                let (x0, y0) = self.current_point();
                let pts: Option<[Fx; 6]> = match op {
                    b"c" => Self::nums::<6>(ops),
                    b"v" => Self::nums::<4>(ops).map(|[a, b, c, d]| [x0, y0, a, b, c, d]),
                    _ => Self::nums::<4>(ops).map(|[a, b, c, d]| [a, b, c, d, c, d]),
                };
                if let Some([a, b, c, d, e, f]) = pts {
                    self.fx_path.push((2, e, f));
                    self.path.push(Seg::Curve(
                        a.to_f64(),
                        b.to_f64(),
                        c.to_f64(),
                        d.to_f64(),
                        e.to_f64(),
                        f.to_f64(),
                    ));
                    self.only_re = None;
                    self.re_count = u32::MAX;
                }
            }
            b"h" => {
                self.path.push(Seg::Close);
                self.fx_path.push((3, Fx::ZERO, Fx::ZERO));
                self.only_re = None;
                self.re_count = u32::MAX;
            }
            b"re" => {
                if let Some([x, y, w, h]) = Self::nums::<4>(ops) {
                    self.re_count = if self.path.is_empty() { 1 } else { u32::MAX };
                    self.only_re = if self.re_count == 1 {
                        Some((x, y, w, h))
                    } else {
                        None
                    };
                    self.path.push(Seg::Move(x.to_f64(), y.to_f64()));
                    self.path.push(Seg::Line((x + w).to_f64(), y.to_f64()));
                    self.path
                        .push(Seg::Line((x + w).to_f64(), (y + h).to_f64()));
                    self.path.push(Seg::Line(x.to_f64(), (y + h).to_f64()));
                    self.path.push(Seg::Close);
                    self.fx_path.push((0, x, y));
                    self.fx_path.push((3, Fx::ZERO, Fx::ZERO));
                }
            }
            b"W" => self.clip_pending = Some(paint::CLIP),
            b"W*" => self.clip_pending = Some(paint::CLIP_EVEN_ODD),
            b"S" => self.paint(paint::STROKE, false, at),
            b"s" => self.paint(paint::STROKE, true, at),
            b"f" | b"F" => self.paint(paint::FILL, false, at),
            b"f*" => self.paint(paint::FILL_EVEN_ODD, false, at),
            b"B" => self.paint(paint::FILL | paint::STROKE, false, at),
            b"B*" => self.paint(paint::FILL_EVEN_ODD | paint::STROKE, false, at),
            b"b" => self.paint(paint::FILL | paint::STROKE, true, at),
            b"b*" => self.paint(paint::FILL_EVEN_ODD | paint::STROKE, true, at),
            b"n" => self.paint(0, false, at),
            // colour
            b"g" | b"G" | b"rg" | b"RG" | b"k" | b"K" => {
                let n = match op {
                    b"g" | b"G" => 1,
                    b"rg" | b"RG" => 3,
                    _ => 4,
                };
                let v: Option<Vec<Fx>> = match n {
                    1 => Self::nums::<1>(ops).map(|a| a.to_vec()),
                    3 => Self::nums::<3>(ops).map(|a| a.to_vec()),
                    _ => Self::nums::<4>(ops).map(|a| a.to_vec()),
                };
                if let Some(v) = v {
                    let c = Col::device(n, v);
                    if op[0].is_ascii_lowercase() {
                        self.gs.fill = c;
                        self.gs.inherited &= !state::FILL;
                    } else {
                        self.gs.stroke = c;
                        self.gs.inherited &= !state::STROKE;
                    }
                }
            }
            b"cs" | b"CS" => {
                let n = match ops.last() {
                    Some(Obj::Name(nm)) if nm == b"DeviceGray" => 1,
                    Some(Obj::Name(nm)) if nm == b"DeviceRGB" => 3,
                    Some(Obj::Name(nm)) if nm == b"DeviceCMYK" => 4,
                    _ => 0,
                };
                // A pattern space (pgf's `/pgfprgb cs`, `/Pattern cs`): the
                // fill's colour is the pattern `scn` names (spec §4.11).
                if op == b"cs" && n == 0 {
                    let space = match ops.last() {
                        Some(Obj::Name(nm)) if nm == b"Pattern" => Some(0),
                        Some(Obj::Name(nm)) => self.env.pattern_space(nm),
                        _ => None,
                    };
                    if space.is_some() {
                        self.gs.fill = Col {
                            space,
                            ..Col::device(0, vec![])
                        };
                        self.gs.inherited &= !state::FILL;
                        return;
                    }
                }
                // The space's initial colour: black.
                let v = match n {
                    1 => vec![Fx::ZERO],
                    3 => vec![Fx::ZERO; 3],
                    4 => vec![Fx::ZERO, Fx::ZERO, Fx::ZERO, Fx::ONE],
                    _ => vec![],
                };
                let c = Col::device(n, v);
                if op == b"cs" {
                    self.gs.fill = c;
                    self.gs.inherited &= !state::FILL;
                } else {
                    self.gs.stroke = c;
                    self.gs.inherited &= !state::STROKE;
                }
            }
            b"scn" if self.gs.fill.space.is_some() => {
                // `c1 … cn /P scn` (uncoloured) or `/P scn` (coloured)
                let base = self.gs.fill.space.unwrap_or(0);
                let (name, nums) = match ops.split_last() {
                    Some((Obj::Name(nm), rest)) => (Some(nm.clone()), rest),
                    _ => (None, ops),
                };
                let v: Vec<Fx> = nums
                    .iter()
                    .filter_map(|o| if let Obj::Num(v, _) = o { Some(*v) } else { None })
                    .collect();
                let pat = match name {
                    Some(nm) if v.len() == base as usize && nums.len() == v.len() => {
                        self.env.pattern(&nm).ok()
                    }
                    _ => None,
                };
                self.gs.fill = Col {
                    space: Some(base),
                    pat,
                    ..Col::device(base, v)
                };
                self.gs.inherited &= !state::FILL;
            }
            b"sc" | b"scn" | b"SC" | b"SCN" => {
                let fill = op[0] == b's';
                let n = if fill {
                    self.gs.fill.n
                } else {
                    self.gs.stroke.n
                };
                let v: Vec<Fx> = ops
                    .iter()
                    .filter_map(|o| if let Obj::Num(v, _) = o { Some(*v) } else { None })
                    .collect();
                let c = if n != 0 && v.len() == n as usize && ops.len() == v.len() {
                    Col::device(n, v)
                } else {
                    Col::device(0, vec![])
                };
                if fill {
                    self.gs.fill = c;
                    self.gs.inherited &= !state::FILL;
                } else {
                    self.gs.stroke = c;
                    self.gs.inherited &= !state::STROKE;
                }
            }
            // text
            b"BT" => {
                self.in_text = true;
                self.tm = Mat::IDENTITY;
                self.tlm = Mat::IDENTITY;
                self.tm_f = F6_IDENTITY;
                self.tlm_f = F6_IDENTITY;
            }
            b"ET" => self.in_text = false,
            b"Tc" => {
                if let Some([v]) = Self::nums::<1>(ops) {
                    self.gs.tc = v;
                    self.gs.inherited &= !state::TC;
                }
            }
            b"Tw" => {
                if let Some([v]) = Self::nums::<1>(ops) {
                    self.gs.tw = v;
                    self.gs.inherited &= !state::TW;
                }
            }
            b"Tz" => {
                if let Some([v]) = Self::nums::<1>(ops) {
                    self.gs.tz = v;
                    self.gs.inherited &= !state::TZ;
                }
            }
            b"TL" => {
                if let Some([v]) = Self::nums::<1>(ops) {
                    self.gs.tl = v;
                    self.gs.inherited &= !state::TL;
                }
            }
            b"Ts" => {
                if let Some([v]) = Self::nums::<1>(ops) {
                    self.gs.ts = v;
                    self.gs.inherited &= !state::TS;
                }
            }
            b"Tr" => {
                if let Some([v]) = Self::nums::<1>(ops) {
                    self.gs.tr = (v.0 / super::fixed::ONE).clamp(0, 7) as u8;
                    self.gs.inherited &= !state::TR;
                }
            }
            b"Tf" => {
                if let (Some(Obj::Name(nm)), Some([size])) = (ops.first(), Self::nums::<1>(ops)) {
                    self.gs.font = self.font_number(nm);
                    self.gs.fs = size;
                }
            }
            b"Td" | b"TD" => {
                if let Some(([tx, ty], [tx_f, ty_f])) = Self::nums_f::<2>(ops) {
                    if op == b"TD" {
                        self.gs.tl = -ty;
                        self.gs.inherited &= !state::TL;
                    }
                    self.tlm = Mat::translate(tx, ty).then(&self.tlm);
                    self.tm = self.tlm;
                    self.tlm_f = f6_translate(&self.tlm_f, tx_f, ty_f);
                    self.tm_f = self.tlm_f;
                }
            }
            b"Tm" => {
                if let Some((m, m_f)) = Self::nums_f::<6>(ops) {
                    self.tlm = Mat(m);
                    self.tm = self.tlm;
                    self.tlm_f = m_f;
                    self.tm_f = self.tlm_f;
                }
            }
            b"T*" => self.next_line(),
            b"Tj" => {
                if let Some(Obj::Str(b, o)) = ops.last() {
                    self.show(b, o);
                }
            }
            b"'" => {
                self.next_line();
                if let Some(Obj::Str(b, o)) = ops.last() {
                    self.show(b, o);
                }
            }
            b"\"" => {
                if let (Some([aw, ac]), Some(Obj::Str(b, o))) = (
                    Self::nums::<2>(&ops[..ops.len().saturating_sub(1)]),
                    ops.last(),
                ) {
                    self.gs.tw = aw;
                    self.gs.tc = ac;
                    self.gs.inherited &= !(state::TW | state::TC);
                    self.next_line();
                    self.show(b, o);
                }
            }
            b"TJ" => {
                if let Some(Obj::Arr(a)) = ops.last() {
                    // (`show` changes neither the size nor `Tz`)
                    let (fs, fs_f, tz_f) =
                        (self.gs.fs, self.gs.fs.viewer_f64(), self.gs.tz.viewer_f64());
                    for o in a {
                        match o {
                            Obj::Str(b, offs) => self.show(b, offs),
                            Obj::Num(n, _) => {
                                let tx = fs.times(*n).mul_div(-1, 1000);
                                let tx_f = -n.to_f64() / 1000.0 * fs_f;
                                self.advance_tz(tx, tx_f, tz_f);
                            }
                            _ => {}
                        }
                    }
                }
            }
            // XObjects
            b"Do" => {
                self.set_span(at);
                if let Some(Obj::Name(nm)) = ops.last() {
                    let prefix = self.env.resname_prefix().to_vec();
                    let num = |p: &[u8]| -> Option<u32> {
                        let rest = nm.strip_prefix(p)?;
                        let digits = rest.strip_suffix(prefix.as_slice()).unwrap_or(rest);
                        std::str::from_utf8(digits).ok()?.parse().ok()
                    };
                    let m = self.gs.ctm;
                    if let Some(n) = num(b"Im") {
                        if self.env.image_is_pdf_page(n) {
                            // As a form: the PDF draws the included page's
                            // ink in this colour, pen, text state. A client
                            // with `image-state` starts the page from the
                            // colours, text render mode and IMAGE_LINE_STATE
                            // told here (IMAGE_STATE, spec §5.2); the text state
                            // it cannot be told. In a form, what is not set
                            // yet comes from where the form is drawn: read
                            // it (`Output::reads`), the drawer checks it.
                            // What this form inherits, it reads; a colour
                            // or mode among it, strictly (state::STRICT).
                            // Only what the page reads matters: what its
                            // content paints with before it sets it
                            // (`Env::image_reads`, read from the file).
                            // (The alphas are the image's, below.)
                            let alphas = state::FILL_ALPHA | state::STROKE_ALPHA;
                            let mut reads = self.env.image_reads(n) & !alphas;
                            // a page that reads the text render mode strokes
                            // its text where it is drawn in a stroking one
                            // (as a form does, below)
                            if reads & state::TR != 0
                                && self.gs.tr != TR_INHERITED
                                && matches!(self.gs.tr & 3, 1 | 2)
                            {
                                reads |= state::STROKE | state::PEN;
                            }
                            let d = self.differs() & !self.rgb_black() & !self.gs.inherited & reads;
                            let g = &self.gs;
                            let text = state::TC | state::TW | state::TZ | state::TL | state::TS;
                            // (a pattern fill is not a colour the page can
                            // start from: §4.11 carries it for PATHs only)
                            let untold = d & text != 0
                                || (d & state::FILL != 0
                                    && (g.fill.n == 0 || g.fill.space.is_some()))
                                || (d & state::STROKE != 0 && g.stroke.n == 0)
                                || (d & state::TR != 0 && g.tr > 3);
                            if untold {
                                self.unsupported(
                                    "an included PDF page drawn in a state other than a new page's",
                                );
                            } else if d != 0 {
                                self.page.flags |= flags::IMAGE_STATE;
                            }
                            self.read(reads);
                            if self.gs.inherited & (state::FILL | state::STROKE | state::TR) & reads
                                != 0
                            {
                                self.reads |= state::STRICT;
                            }
                            // The state the page starts from, told: what it
                            // reads, as it stands here (the client draws
                            // every included page of an IMAGE_STATE stream
                            // from the told state, this one too, whether or
                            // not it differs from a new page's). What it does
                            // not read is not told (a stream that draws such
                            // a page stays as it was); a page the check above
                            // found cannot be told gets nothing (no second
                            // report).
                            if !untold {
                                // (an inherited colour is the drawer's: STRICT)
                                let device =
                                    |c: &Col| c.n != 0 && c.n != INHERITED && c.space.is_none();
                                if reads & state::FILL != 0 && device(&self.gs.fill) {
                                    self.tell_fill();
                                }
                                if reads & state::STROKE != 0 && device(&self.gs.stroke) {
                                    self.tell_stroke();
                                }
                                if reads & state::TR != 0
                                    && self.gs.tr != self.gs.told_tr
                                    && self.gs.tr <= 3
                                {
                                    self.page.items.push(Item::TextRender(self.gs.tr));
                                    self.gs.told_tr = self.gs.tr;
                                }
                                // The pen: the PDF's numbers, in user space
                                // (the page's form space under the IMAGE's
                                // matrix), by its own item; LINE_STATE is the
                                // glyphs' pen in stream space (§11.4), told
                                // apart.
                                let pen = self.image_pen();
                                if reads & state::PEN != 0 && pen != self.gs.told_image_pen {
                                    self.page
                                        .items
                                        .push(Item::ImageLineState(Box::new(pen.clone())));
                                    self.gs.told_image_pen = pen;
                                }
                            }
                        }
                        // A raster image is painted with the fill alpha, and
                        // so is an included PDF page whose form is a
                        // transparency group: composited, then painted with
                        // `ca` (the client's layer). One without a group
                        // paints each of its objects with `ca` (fills) or
                        // `CA` (strokes), which the client cannot draw:
                        // Core Graphics' drawPDFPage paints the page whole.
                        if self.env.image_group(n) == Some(false) {
                            self.read(state::FILL_ALPHA | state::STROKE_ALPHA);
                            if self.gs.fill_alpha != 1.0 || self.gs.stroke_alpha != 1.0 {
                                self.unsupported(
                                    "an included PDF page without a group under an alpha",
                                );
                            }
                            if self.gs.inherited & (state::FILL_ALPHA | state::STROKE_ALPHA) != 0 {
                                self.reads |= state::WHOLE_ALPHA;
                            }
                        } else {
                            self.read(state::FILL_ALPHA);
                        }
                        self.tell_fill_alpha();
                        let mi = self.matrix(&m);
                        if !self.images.contains(&n) {
                            self.images.push(n);
                        }
                        self.page.items.push(Item::Image { id: n, matrix: mi });
                    } else if let Some(n) = num(b"Fm") {
                        // The PDF draws the form in this state; it matters only
                        // where the form reads what differs here (`state`,
                        // b9c2c2075); a form not known yet may read anything.
                        // A FORM inherits the colours and the text render
                        // mode (INHERITS): reading those, the stream says it
                        // relies on that (FORM_STATE), and a client without
                        // `form-state` gets it INCOMPLETE. The pen and the
                        // text state are not inherited by a FORM. It inherits
                        // the alphas too, item by item, as the PDF's form
                        // does (told below), but for what cannot take them
                        // so (`WHOLE_ALPHA`).
                        let known = self.env.form_reads(n);
                        let mut reads = known.unwrap_or(state::ALL);
                        // a form that reads the text render mode strokes its
                        // text where it is drawn in a stroking one
                        if reads & state::TR != 0
                            && self.gs.tr != TR_INHERITED
                            && matches!(self.gs.tr & 3, 1 | 2)
                        {
                            reads |= state::STROKE | state::PEN;
                        }
                        let alphas = state::FILL_ALPHA | state::STROKE_ALPHA;
                        let differs = self.differs() & !self.gs.inherited & reads & !alphas;
                        let colours = state::FILL | state::STROKE | state::TR;
                        let g = &self.gs;
                        if differs & colours != 0 {
                            // (a pattern fill is not inherited by a FORM: §4.11)
                            if (differs & state::FILL != 0
                                && (g.fill.n == 0 || g.fill.space.is_some()))
                                || (differs & state::STROKE != 0 && g.stroke.n == 0)
                            {
                                self.unsupported(
                                    "a form drawn in a colour space v3 cannot express",
                                );
                            } else if differs & state::TR != 0 && g.tr > 3 && g.tr != TR_INHERITED {
                                self.unsupported("a form drawn in text clipping mode (Tr 4-7)");
                            } else {
                                self.page.flags |= flags::FORM_STATE;
                            }
                        }
                        if differs & !colours != 0 || !self.takes_alphas(reads) {
                            self.unsupported("a form drawn in a state other than a new page's");
                        }
                        if reads & state::STRICT != 0 {
                            // it draws an included PDF page in the colours
                            // and mode it inherits: they must be black here
                            let strict = self.differs() & !self.rgb_black() & !self.gs.inherited;
                            if strict & colours != 0 {
                                self.unsupported(
                                    "an included PDF page drawn in a state other than a new page's",
                                );
                            }
                            if self.gs.inherited & colours != 0 {
                                self.reads |= state::STRICT;
                            }
                        }
                        // What it reads of what this form inherits, this
                        // form reads too; of a form not known yet, once it
                        // is (`Output::deferred`; STRICT goes through where
                        // this form passes on colours it inherits, and
                        // WHOLE_ALPHA where it passes on alphas).
                        match known {
                            Some(_) => self.read(reads & !alphas),
                            None => {
                                let strict = if self.gs.inherited & colours != 0 {
                                    state::STRICT
                                } else {
                                    0
                                };
                                let passed = self.gs.inherited & !alphas;
                                self.defer(n, passed | self.whole_alpha() | strict);
                            }
                        }
                        // (which the FORM inherits, so the reader is told them)
                        self.tell_fill_alpha();
                        self.tell_stroke_alpha();
                        let mi = self.matrix(&m);
                        if !self.forms.contains(&n) {
                            self.forms.push(n);
                        }
                        // The client draws the form in the last told
                        // colours and mode: tell the pending ones first
                        // (unless the check above already said they
                        // cannot be told: no second report).
                        if self.gs.fill.n != 0 {
                            self.tell_fill();
                        }
                        if self.gs.stroke.n != 0 {
                            self.tell_stroke();
                        }
                        if self.gs.tr != self.gs.told_tr && self.gs.tr <= 3 {
                            self.page.items.push(Item::TextRender(self.gs.tr));
                            self.gs.told_tr = self.gs.tr;
                        }
                        self.page.items.push(Item::Form { id: n, matrix: mi });
                    } else {
                        let what = format!("Do /{}", String::from_utf8_lossy(nm));
                        self.unsupported(&what);
                    }
                }
            }
            b"BI" => {
                self.set_span(at);
                self.unsupported("inline image");
            }
            b"sh" => {
                self.set_span(at);
                // The PDF paints the clip with the shading, in the space of
                // the CTM; the client draws the dictionary itself (§4.8).
                let dict = match ops.last() {
                    Some(Obj::Name(nm)) => self.env.shading(nm),
                    _ => None,
                };
                match dict {
                    Some(dict) => {
                        self.read(state::FILL_ALPHA);
                        self.tell_fill_alpha();
                        let m = self.gs.ctm;
                        let matrix = self.matrix(&m);
                        self.page.items.push(Item::Shading { matrix, dict });
                    }
                    None => self.unsupported("sh"),
                }
            }
            b"d0" | b"d1" => {}
            // Optional content (`/OC /name BDC`, ocgx2, ocg-p, animate's
            // layers): whether it shows depends on the catalog's
            // /OCProperties, which the display list does not carry, and a
            // viewer that hides it also skips its `cm`s, so what follows
            // moves (Core Graphics; ocgx2's toggled layer).
            b"BDC" if matches!(ops.first(), Some(Obj::Name(n)) if n == b"OC") => {
                self.set_span(at);
                self.unsupported("optional content (BDC /OC)");
            }
            b"BMC" | b"BDC" | b"EMC" | b"MP" | b"DP" | b"BX" | b"EX" => {}
            // Every operator PDF defines is above (`ID`/`EI` are read with
            // `BI`). Anything else is not PDF: a viewer skips it with its
            // operands, and so does Core Graphics (it logs an error and
            // goes on with the next operator). pdfTeX writes such words
            // when a dvipdfmx `\special{pdf:put @resources ...}` (pgf's
            // colour spaces under the dvipdfmx driver) reaches it as a
            // `pdf:` literal.
            _ => {}
        }
    }

    /// `gs` sets a luminosity soft mask whose group is object `obj`: a
    /// SOFT_MASK of the group's FORM under the CTM (spec §4.10). The FORM
    /// starts from a new page's state, as at `Do`.
    fn soft_mask(&mut self, obj: u32) {
        let n = match self.env.soft_mask_form(obj) {
            Ok(n) => n,
            Err(why) => return self.unsupported(&why),
        };
        // (a group starts with alpha 1, whatever the state: PDF 11.6.6)
        if !self.draws_form(n, state::FILL_ALPHA | state::STROKE_ALPHA) {
            return self.unsupported("gs /SMask");
        }
        let m = self.gs.ctm;
        let matrix = self.matrix(&m);
        if !self.forms.contains(&n) {
            self.forms.push(n);
        }
        self.page.items.push(Item::SoftMask { form: n, matrix });
        self.gs.soft_mask = true;
    }

    fn font_number(&self, name: &[u8]) -> Option<u32> {
        let rest = name.strip_prefix(b"F")?;
        let prefix = self.env.resname_prefix();
        let digits = if !prefix.is_empty() {
            rest.strip_suffix(prefix).unwrap_or(rest)
        } else {
            rest
        };
        std::str::from_utf8(digits).ok()?.parse().ok()
    }

    /// The pen is a new graphics state's (width 1, miter joins, miter limit
    /// 10, no dash) under a CTM without scaling or rotation.
    /// The pen glyphs are stroked with, in stream space (spec §11.4): the
    /// line state's width times the scale `s` of a CTM whose linear part is
    /// a similarity, `s = sqrt(a·a + b·b)` in binary64 (the CTM as the
    /// viewer reads it); the cap, join and miter limit as they are. Only an
    /// undashed pen under a scale turned by a multiple of 90° (`[s 0 0 ±s]`,
    /// `[0 s ±s 0]`) is sent: Core Graphics dashes a PDF's stroked text
    /// otherwise than a context's (measured: up to 835 px apart), and
    /// strokes it turned by other angles up to 9 levels apart; those pages
    /// stay INCOMPLETE.
    fn glyph_pen(&self) -> Option<Stroke> {
        if self.plain_pen() {
            return Some(default_pen());
        }
        let g = &self.gs;
        let [a, b, c, d, _, _] = g.ctm_f;
        let axes = (b == 0.0 && c == 0.0 && d.abs() == a.abs())
            || (a == 0.0 && d == 0.0 && c.abs() == b.abs());
        if !axes || !g.dash.is_empty() {
            return None;
        }
        let s = (a * a + b * b).sqrt();
        let pen = Stroke {
            width: g.line_width.viewer_f64() * s,
            cap: g.cap,
            join: g.join,
            miter: g.miter.viewer_f64(),
            dash: g.dash.iter().map(|x| x.viewer_f64() * s).collect(),
            phase: g.phase.viewer_f64() * s,
        };
        (pen.width.is_finite() && pen.width > 0.0).then_some(pen)
    }

    /// The line state as the content stream set it (`w`, `J`, `j`, `M`,
    /// `d`), in user space: what an included PDF page drawn here starts
    /// from (IMAGE_LINE_STATE, spec §5.2). The numbers are the decimals'
    /// nearest doubles, as a viewer reads them.
    fn image_pen(&self) -> Stroke {
        let g = &self.gs;
        Stroke {
            width: g.line_width.to_f64(),
            cap: g.cap,
            join: g.join,
            miter: g.miter.to_f64(),
            dash: g.dash.iter().map(|d| d.to_f64()).collect(),
            phase: g.phase.to_f64(),
        }
    }

    fn plain_pen(&self) -> bool {
        let g = &self.gs;
        g.line_width == Fx::ONE
            && g.join == 0
            && g.miter == Fx::from_int(10)
            && g.dash.is_empty()
            && g.ctm.is_translation()
    }

    /// The parts of the graphics state ([`state`]) that are not a new
    /// page's (spec §4.3); the CTM, the clip and the font are not among
    /// them. A PDF form inherits the state it is drawn in (`Do`), while a
    /// display-list FORM starts from a new page's.
    fn differs(&self) -> u32 {
        let g = &self.gs;
        let black = Col::black();
        let mut d = 0;
        for (differs, bit) in [
            (g.fill != black, state::FILL),
            (g.stroke != black, state::STROKE),
            (g.tr != 0, state::TR),
            (g.line_width != Fx::ONE, state::WIDTH),
            (g.cap != 0, state::CAP),
            (g.join != 0, state::JOIN),
            (g.miter != Fx::from_int(10), state::MITER),
            (!g.dash.is_empty() || !g.phase.is_zero(), state::DASH),
            (!g.tc.is_zero(), state::TC),
            (!g.tw.is_zero(), state::TW),
            (g.tz != Fx::from_int(100), state::TZ),
            (!g.tl.is_zero(), state::TL),
            (!g.ts.is_zero(), state::TS),
            (g.fill_alpha != 1.0, state::FILL_ALPHA),
            (g.stroke_alpha != 1.0, state::STROKE_ALPHA),
        ] {
            if differs {
                d |= bit;
            }
        }
        d
    }

    /// The fill and the stroke ([`state`] bits) that are black in DeviceRGB
    /// (`0 0 0 rg`, as xcolor's rgb model writes it): drawn the same as a
    /// new page's DeviceGray black.
    fn rgb_black(&self) -> u32 {
        let black = |c: &Col| c.n == 3 && c.v.iter().all(|x| x.is_zero());
        let mut b = 0;
        if black(&self.gs.fill) {
            b |= state::FILL;
        }
        if black(&self.gs.stroke) {
            b |= state::STROKE;
        }
        b
    }

    /// Form `n`, not known yet, is drawn where this stream has `inherited`
    /// ([`state`]) from where it is drawn: what `n` reads of those, this
    /// stream reads too, once `n` is known ([`Output::deferred`]).
    fn defer(&mut self, n: u32, inherited: u32) {
        if inherited != 0 && !self.deferred.contains(&(n, inherited)) {
            self.deferred.push((n, inherited));
        }
    }

    /// Form `n` is drawn here as a soft mask's group, which the client
    /// draws from a new page's state: whether what it reads is as a new
    /// page has it, apart from `free`, so that the FORM draws as the PDF
    /// does. What it reads of what this stream inherits, this stream reads
    /// too; a form not known yet may read anything here, and what it reads
    /// of the inherited parts is known later ([`Output::deferred`]).
    fn draws_form(&mut self, n: u32, free: u32) -> bool {
        let differs = self.differs() & !self.gs.inherited & !free;
        match self.env.form_reads(n) {
            Some(reads) => {
                self.read(reads & !free);
                self.takes_alphas(reads) && reads & differs == 0
            }
            None => {
                self.defer(n, (self.gs.inherited & !free) | self.whole_alpha());
                differs == 0
            }
        }
    }

    /// What a form drawn here passes on of `WHOLE_ALPHA`: the alphas this
    /// stream inherits.
    fn whole_alpha(&self) -> u32 {
        if self.gs.inherited & (state::FILL_ALPHA | state::STROKE_ALPHA) != 0 {
            state::WHOLE_ALPHA
        } else {
            0
        }
    }

    /// A form drawn here that `reads` paints, with the alphas it inherits,
    /// what cannot take them item by item (`WHOLE_ALPHA`): whether the
    /// alphas set here are 1, and this stream reads those it inherits so.
    fn takes_alphas(&mut self, reads: u32) -> bool {
        if reads & state::WHOLE_ALPHA == 0 {
            return true;
        }
        self.reads |= self.whole_alpha();
        let set = !self.gs.inherited;
        !((set & state::FILL_ALPHA != 0 && self.gs.fill_alpha != 1.0)
            || (set & state::STROKE_ALPHA != 0 && self.gs.stroke_alpha != 1.0))
    }

    /// The stream paints with `parts` of the state: in a form, those it has
    /// not set come from where it is drawn ([`Output::reads`]).
    fn read(&mut self, mut parts: u32) {
        if parts & state::FILL != 0 {
            parts |= state::FILL_ALPHA;
        }
        if parts & state::STROKE != 0 {
            parts |= state::STROKE_ALPHA;
        }
        self.reads |= parts & self.gs.inherited;
    }

    fn current_point(&self) -> (Fx, Fx) {
        self.fx_path
            .iter()
            .rev()
            .find(|(k, _, _)| *k != 3)
            .map(|(_, x, y)| (*x, *y))
            .unwrap_or_default()
    }

    fn next_line(&mut self) {
        self.read(state::TL);
        self.tlm = Mat::translate(Fx::ZERO, -self.gs.tl).then(&self.tlm);
        self.tm = self.tlm;
        self.tlm_f = f6_translate(&self.tlm_f, 0.0, -self.gs.tl.viewer_f64());
        self.tm_f = self.tlm_f;
    }

    /// Move the text matrix by `tx` text-space units (already scaled by
    /// the font size): `Tm = [1 0 0 1 tx·Th 0] × Tm`, with `Tz` as a double
    /// already (`show` and `TJ` convert it once for all their glyphs).
    fn advance_tz(&mut self, tx: Fx, tx_f: f64, tz_f: f64) {
        let tx_f = tx_f * tz_f / 100.0;
        self.tm_f = f6_translate(&self.tm_f, tx_f, 0.0);
        let tx = if self.gs.tz == Fx::from_int(100) {
            tx
        } else {
            tx.times(self.gs.tz).mul_div(1, 100)
        };
        let [a, b, _, _, e, f] = self.tm.0;
        if a == Fx::ONE && b.is_zero() {
            self.tm.0[4] = e + tx;
        } else {
            self.tm.0[4] = e + tx.times(a);
            self.tm.0[5] = f + tx.times(b);
        }
    }

    fn show(&mut self, bytes: &[u8], offs: &[u32]) {
        let font = self.gs.font;
        if font.is_none() {
            if !bytes.is_empty() {
                self.unsupported("text without a pdfTeX font");
            }
            return;
        }
        let k = font.unwrap();
        if k > u16::MAX as u32 {
            self.unsupported("font number");
            return;
        }
        if !bytes.is_empty() {
            // A glyph is placed with the text state and painted as the
            // render mode says.
            // (an inherited mode is read as the client's 0; the form that
            // reads it strokes where it is drawn in a stroking one: `Do`)
            let paint = match self.gs.tr {
                TR_INHERITED => state::FILL,
                t => match t & 3 {
                    0 => state::FILL,
                    1 => state::STROKE | state::PEN,
                    2 => state::FILL | state::STROKE | state::PEN,
                    _ => 0,
                },
            };
            self.read(state::TR | state::TC | state::TW | state::TZ | state::TS | paint);
        }
        if !self.fonts.contains(&k) {
            self.fonts.push(k);
            if let Some(why) = self.env.font_problem(k) {
                self.set_span(offs.first().copied().unwrap_or(0));
                self.unsupported(&why);
            }
        }
        // Stroked glyphs (Tr 1, 2) are drawn with the client's pen, a new
        // graphics state's (width 1, miter joins, limit 10, no dash, in
        // stream space) until a LINE_STATE (spec §11.4) sets another. A pen
        // under a CTM that is not a similarity cannot be expressed. (In a
        // FORM that inherits its mode, the pen is told as for a stroking
        // one: the client strokes with it where it is drawn in one.)
        if matches!(self.gs.tr, 1 | 2 | TR_INHERITED) && !bytes.is_empty() {
            match self.glyph_pen() {
                Some(pen) => {
                    if pen != self.gs.told_pen {
                        self.page.items.push(Item::LineState(Box::new(pen.clone())));
                        self.gs.told_pen = pen;
                    }
                }
                None => {
                    self.set_span(offs.first().copied().unwrap_or(0));
                    self.unsupported("stroked text with a line state (LINE_STATE)");
                }
            }
        }
        let fs = self.gs.fs;
        // Nothing in the loop changes the graphics state, the font or the
        // linear part of the text matrix (`advance` moves only its
        // translation), so the glyphs' common values are computed once:
        // the matrix (from the first glyph, when `matrix` would first have
        // been asked) and the doubles of the text parameters.
        let mut glyph_matrix: Option<u32> = None;
        let (tc_f, tw_f, ts_f, tz_f) = (
            self.gs.tc.viewer_f64(),
            self.gs.tw.viewer_f64(),
            self.gs.ts.viewer_f64(),
            self.gs.tz.viewer_f64(),
        );
        if self.adv.font != k || self.adv.fs != fs {
            self.adv.reset(k, fs);
        }
        for (idx, &code) in bytes.iter().enumerate() {
            let at = offs.get(idx).copied().unwrap_or(0);
            let col = self.set_span(at);
            let trm = self.tm.then(&self.gs.ctm);
            let mi = match glyph_matrix {
                Some(mi) => mi,
                None => {
                    let tz = self.gs.tz;
                    let key = [fs, tz, trm.0[0], trm.0[1], trm.0[2], trm.0[3]];
                    let mi = match self.glyph_mat {
                        Some((k, mi)) if k == key => mi,
                        _ => {
                            // The linear part of the text rendering
                            // matrix, for these glyphs.
                            let th = tz.mul_div(1, 100);
                            let text =
                                Mat([fs.times(th), Fx::ZERO, Fx::ZERO, fs, Fx::ZERO, Fx::ZERO]);
                            let mut lin = text.then(&Mat([
                                trm.0[0],
                                trm.0[1],
                                trm.0[2],
                                trm.0[3],
                                Fx::ZERO,
                                Fx::ZERO,
                            ]));
                            lin.0[4] = Fx::ZERO;
                            lin.0[5] = Fx::ZERO;
                            let mi = self.matrix(&lin);
                            self.glyph_mat = Some((key, mi));
                            mi
                        }
                    };
                    glyph_matrix = Some(mi);
                    mi
                }
            };
            if mi != self.told_matrix {
                self.page.items.push(Item::Matrix(mi));
                self.told_matrix = mi;
            }
            if self.gs.tr != self.gs.told_tr {
                if self.gs.tr > 3 {
                    // (TR_INHERITED is told as it stands: never unequal)
                    self.unsupported("text clipping (Tr 4-7)");
                }
                self.page.items.push(Item::TextRender(self.gs.tr));
                self.gs.told_tr = self.gs.tr;
            }
            match self.gs.tr {
                TR_INHERITED => {
                    // the mode where the form is drawn: either colour
                    self.tell_fill();
                    self.tell_stroke();
                }
                t => match t & 3 {
                    0 => self.tell_fill(),
                    1 => self.tell_stroke(),
                    2 => {
                        self.tell_fill();
                        self.tell_stroke();
                    }
                    _ => {}
                },
            }
            let (x, y) = if self.gs.ts.is_zero() {
                trm.apply(Fx::ZERO, Fx::ZERO)
            } else {
                trm.apply(Fx::ZERO, self.gs.ts)
            };
            self.page.items.push(Item::Glyph {
                font: k as u16,
                code: code as u16,
                x: clamp32(x.to_sp()),
                y: self.y_down(y),
                col,
            });
            // The origin as the viewer computes it (ORIGINS, [`F6`]).
            let trm_f = f6_then(&self.tm_f, &self.gs.ctm_f);
            self.page
                .origins
                .push([ts_f * trm_f[2] + trm_f[4], ts_f * trm_f[3] + trm_f[5]]);
            // The advance: (w0·Tfs + Tc + Tw) · Th, w0 the width in text
            // space (/1000 for all but Type 3 fonts).
            let adv = match self.adv.get(code) {
                Some(a) => a,
                None => {
                    let a = self.env.advance(k, code).map(|(n, d)| {
                        // n/d is the advance at size 1: the /Widths entry W / 1000.
                        (
                            fs.mul_div(n, d),
                            nearest_ratio(n as i128 * 1000, d as i128) / 1000.0 * fs.viewer_f64(),
                        )
                    });
                    let typeset = self.env.typeset(k, code);
                    self.adv.set(code, a, typeset);
                    if !typeset {
                        // A literal's glyph: not in the subset, perhaps of width 0.
                        self.unsupported("a glyph TeX did not typeset in its font");
                    }
                    a
                }
            };
            let (w, w_f) = match adv {
                Some(a) => a,
                None => {
                    self.unsupported("glyph width");
                    (Fx::ZERO, 0.0)
                }
            };
            let mut tx = w + self.gs.tc;
            let mut tx_f = w_f + tc_f;
            if code == 32 {
                tx = tx + self.gs.tw;
                tx_f += tw_f;
            }
            self.advance_tz(tx, tx_f, tz_f);
        }
    }

    fn paint(&mut self, bits: u8, close: bool, at: u32) {
        if close {
            self.path.push(Seg::Close);
            self.fx_path.push((3, Fx::ZERO, Fx::ZERO));
            self.only_re = None;
        }
        let clip = self.clip_pending.take();
        let path = std::mem::take(&mut self.path);
        let fx_path = std::mem::take(&mut self.fx_path);
        let only_re = self.only_re.take();
        self.re_count = 0;
        if path.is_empty() {
            return;
        }
        if bits & (paint::FILL | paint::FILL_EVEN_ODD) != 0 {
            self.read(state::FILL);
        }
        if bits & paint::STROKE != 0 {
            self.read(state::STROKE | state::PEN);
        }
        self.set_span(at);
        let ctm = self.gs.ctm;
        let mut done = false;
        if bits != 0 && clip.is_none() && ctm.is_translation() && self.gs.fill.pat.is_none() {
            if let Some(r) = self.as_rule(bits, &fx_path, only_re, &ctm) {
                match r.0 {
                    RuleKind::Fill => self.tell_fill(),
                    _ => self.tell_stroke(),
                }
                let (kind, x, y, w, h, geometry) = r;
                self.page.items.push(Item::Rule { kind, x, y, w, h });
                self.page.rule_geometry.push(geometry);
                done = true;
            }
        }
        let mi = if (bits != 0 && !done) || clip.is_some() {
            self.matrix(&ctm)
        } else {
            0
        };
        if bits != 0 && !done {
            if bits & (paint::FILL | paint::FILL_EVEN_ODD) != 0 {
                self.tell_fill_as(true);
            }
            let stroke = if bits & paint::STROKE != 0 {
                self.tell_stroke();
                Some(Stroke {
                    width: self.gs.line_width.to_f64(),
                    cap: self.gs.cap,
                    join: self.gs.join,
                    miter: self.gs.miter.to_f64(),
                    dash: self.gs.dash.iter().map(|d| d.to_f64()).collect(),
                    phase: self.gs.phase.to_f64(),
                })
            } else {
                None
            };
            let n = self.page.paths.len() as u32;
            self.page.paths.push(Path {
                paint: bits,
                matrix: mi,
                stroke,
                segs: path.clone(),
            });
            self.page.items.push(Item::Path(n));
        }
        if let Some(c) = clip {
            let n = self.page.paths.len() as u32;
            self.page.paths.push(Path {
                paint: c,
                matrix: mi,
                stroke: None,
                segs: path,
            });
            self.page.items.push(Item::Clip(n));
        }
    }

    /// pdfTeX's rules (`pdf_set_rule`) and anything drawn like them: one
    /// `re` filled, or one horizontal or vertical line stroked with butt
    /// caps and no dash, under a CTM without rotation or scaling. With the
    /// rule's RULE_GEOMETRY (spec §4.4): the CTM's translation as the viewer
    /// computes it ([`F6`]) and the operands as it reads them.
    fn as_rule(
        &self,
        bits: u8,
        fx_path: &[(u8, Fx, Fx)],
        only_re: Option<(Fx, Fx, Fx, Fx)>,
        ctm: &Mat,
    ) -> Option<(RuleKind, i32, i32, i32, i32, [f64; 7])> {
        let (e, f) = (ctm.0[4], ctm.0[5]);
        let (ef, ff) = (self.gs.ctm_f[4], self.gs.ctm_f[5]);
        let v = Fx::viewer_f64;
        let edges = |x0: Fx, y0: Fx, x1: Fx, y1: Fx| {
            let (l, r) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
            let (b, t) = if y0 <= y1 { (y0, y1) } else { (y1, y0) };
            let left = clamp32((l + e).to_sp());
            let right = clamp32((r + e).to_sp());
            let top = self.y_down(t + f);
            let bottom = self.y_down(b + f);
            (left, top, right - left, bottom - top)
        };
        if bits == paint::FILL || bits == paint::FILL_EVEN_ODD {
            let (x, y, w, h) = only_re?;
            let g = [ef, ff, v(x), v(y), v(w), v(h), 0.0];
            let (l, t, w, h) = edges(x, y, x + w, y + h);
            return Some((RuleKind::Fill, l, t, w, h, g));
        }
        if bits == paint::STROKE && self.gs.cap == 0 && self.gs.dash.is_empty() {
            if let [(0, x0, y0), (1, x1, y1)] = fx_path {
                let hw = self.gs.line_width.mul_div(1, 2);
                let g = [
                    ef,
                    ff,
                    v(*x0),
                    v(*y0),
                    v(*x1),
                    v(*y1),
                    v(self.gs.line_width),
                ];
                if y0 == y1 && x0 != x1 {
                    let (l, t, w, h) = edges(*x0, *y0 - hw, *x1, *y0 + hw);
                    return Some((RuleKind::StrokeH, l, t, w, h, g));
                }
                if x0 == x1 && y0 != y1 {
                    let (l, t, w, h) = edges(*x0 - hw, *y0, *x0 + hw, *y1);
                    return Some((RuleKind::StrokeV, l, t, w, h, g));
                }
            }
        }
        None
    }
}

fn clamp32(v: i64) -> i32 {
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// The name `b` (after its `/`) with its `#xx` escapes decoded, into `out`.
fn unescape_name(b: &[u8], out: &mut Vec<u8>) {
    out.reserve(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'#' && i + 2 < b.len() {
            if let Ok(v) =
                u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
            {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestEnv;
    impl Env for TestEnv {
        fn width(&mut self, _font: u32, code: u8) -> Option<i64> {
            Some(if code == b'o' { 5000 } else { 2777 })
        }
        fn resname_prefix(&self) -> &[u8] {
            b""
        }
    }

    fn fx(s: &str) -> Fx {
        Fx::parse(s.as_bytes()).unwrap()
    }

    #[test]
    fn text_positions_are_exact() {
        let s =
            b"BT\n/F41 9.9626 Tf 86.944 710.037 Td [(oo)-357(o)]TJ -14.944 -11.955 Td [(o)]TJ\nET";
        let out = interpret(
            &mut TestEnv,
            StreamKind::Page,
            0,
            s,
            fx("792"),
            Mat::IDENTITY,
            &[],
        );
        let g: Vec<(i32, i32)> = out
            .page
            .items
            .iter()
            .filter_map(|i| {
                if let Item::Glyph { x, y, .. } = i {
                    Some((*x, *y))
                } else {
                    None
                }
            })
            .collect();
        // x of the 2nd o: 86.944 + 0.5*9.9626 = 91.9253 bp.
        assert_eq!(
            g[0],
            (
                fx("86.944").to_sp() as i32,
                (fx("792") - fx("710.037")).to_sp() as i32
            )
        );
        assert_eq!(g[1].0, fx("91.9253").to_sp() as i32);
        // 3rd: 86.944 + 2*4.9813 + 0.357*9.9626 = 100.4632482 bp.
        assert_eq!(g[2].0, fx("100.4632482").to_sp() as i32);
        // After Td: 86.944 - 14.944 = 72.
        assert_eq!(
            g[3],
            (
                fx("72").to_sp() as i32,
                (fx("792") - fx("698.082")).to_sp() as i32
            )
        );
        assert_eq!(out.fonts, vec![41]);
        assert_eq!(out.page.matrices[0][0], 9.9626);
    }

    /// Two fonts with different widths for the same code.
    struct TwoFonts;
    impl Env for TwoFonts {
        fn width(&mut self, font: u32, code: u8) -> Option<i64> {
            Some(match (font, code) {
                (1, b'o') => 5000,
                (2, b'o') => 3000,
                _ => 2777,
            })
        }
        fn resname_prefix(&self) -> &[u8] {
            b""
        }
    }

    /// `show` keeps each code's advance for the current font and size
    /// (`AdvCache`, P6-HYPEROPT #1496): a switch of font, of size, and back,
    /// between the strings of one text object, each takes the new advances.
    #[test]
    fn the_advance_cache_follows_font_and_size_switches() {
        let s = b"BT /F1 10 Tf [(oo)]TJ /F2 10 Tf [(o)-100(o)]TJ /F1 20 Tf [(oo)]TJ /F1 10 Tf (o)Tj /F2 10 Tf (o)Tj ET";
        let out = interpret(
            &mut TwoFonts,
            StreamKind::Page,
            0,
            s,
            fx("792"),
            Mat::IDENTITY,
            &[],
        );
        let x: Vec<i32> = out
            .page
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Glyph { x, .. } => Some(*x),
                _ => None,
            })
            .collect();
        // F1 10: 0, 5 (0.5 em); F2 10: 10, 10 + 3 + 1 (the -100 kern) = 14;
        // F1 20: 17, 27 (0.5 em of 20); F1 10: 37; F2 10: 42.
        let want: Vec<i32> = ["0", "5", "10", "14", "17", "27", "37", "42"]
            .iter()
            .map(|v| fx(v).to_sp() as i32)
            .collect();
        assert_eq!(x, want);
    }

    /// Optional content makes the page INCOMPLETE; other marked content
    /// (tagging's `/P <<...>> BDC`, `/Artifact BMC`) is drawn as before.
    #[test]
    fn optional_content_is_unsupported() {
        let page = |s: &[u8]| {
            interpret(
                &mut TestEnv,
                StreamKind::Page,
                0,
                s,
                fx("792"),
                Mat::IDENTITY,
                &[],
            )
            .page
        };
        let oc = page(b"/OC/rm@oc1 BDC 1 0 0 1 74.5 14.2 cm 0 0 1 rg 0 0 10 10 re f EMC");
        assert_ne!(oc.flags & flags::INCOMPLETE, 0);
        assert_eq!(
            oc.unsupported,
            vec!["optional content (BDC /OC)".to_string()]
        );
        let tagged = page(b"/P <</MCID 0>> BDC /Artifact BMC 0 0 10 10 re f EMC EMC");
        assert_eq!(tagged.flags & flags::INCOMPLETE, 0);
        assert!(tagged.unsupported.is_empty());
    }

    #[test]
    fn origins_are_the_viewers_binary64() {
        // proof-practice-21242 p11 (a glyph after Tm then Td): the viewer's
        // 237283 × 0.001 + 10516 × 0.001 is the double nearest to 247.799;
        // the nearest doubles to 237.283 and 10.516 sum one ulp lower.
        let s = b"BT /F75 7.9701 Tf 1 0 0 1 237.283 690.547 Tm [(o)]TJ 10.516 -10.46 Td [(o)-357(o)]TJ ET";
        let out = interpret(
            &mut TestEnv,
            StreamKind::Page,
            0,
            s,
            fx("792"),
            Mat::IDENTITY,
            &[],
        );
        let o = &out.page.origins;
        assert_eq!(o.len(), out.page.glyph_count());
        assert_eq!(o[0], [237283.0 * 0.001, 690547.0 * 0.001]);
        assert_ne!(o[0][0], 237.283);
        assert_eq!(o[1][0], 247.799);
        assert_ne!(237.283f64 + 10.516, 247.799);
        assert_eq!(o[1][1], -(1046.0 * 0.01) + 690547.0 * 0.001);
        // An advance: W / 1000 · size, then a TJ adjustment, in doubles.
        let tz = |t: f64| t * 100.0 / 100.0;
        let x2 = tz(500.0 / 1000.0 * 7.9701) + 247.799;
        assert_eq!(o[2][0], tz(357.0 / 1000.0 * 7.9701) + x2);
        // Each origin rounds to the item's sp position (spec §4.2).
        for (it, [x, _]) in out
            .page
            .items
            .iter()
            .filter(|i| matches!(i, Item::Glyph { .. }))
            .zip(o)
        {
            if let Item::Glyph { x: sp, .. } = it {
                assert!((x * 65781.76 - *sp as f64).abs() <= 0.5 + 1e-6);
            }
        }
    }

    /// #2609: pgf brackets a picture with `2000.02579 2000.02579 cm` and its
    /// inverse. Core Graphics reads a 9-digit number as the double nearest
    /// to it (not 200002579 × 1e-5), and a written trailing zero counts, so
    /// the simpleplus title lands one pixel lower at 1x than the 5-digit
    /// rule alone puts it (measured on Core Graphics' raster: the glyph is
    /// drawn as at the double below 152.999, a pixel edge).
    #[test]
    fn origins_read_numbers_as_the_viewer_does() {
        let origin = |s: &[u8]| {
            let out = interpret(
                &mut TestEnv,
                StreamKind::Page,
                0,
                s,
                fx("255.118"),
                Mat::IDENTITY,
                &[],
            );
            out.page.origins[0]
        };
        let pgf = b"1 0 0 1 21.818 172.275 cm 1 0 0 1 2000.02579 2000.02579 cm \
            1 0 0 1 -2000.02579 -2000.02579 cm 1 0 0 1 0 -10.974 cm 1 0 0 1 -21.818 -161.301 cm \
            BT /F75 11.9552 Tf 21.818 152.999 Td [(o)]TJ ET";
        let y = (((172275.0 * 0.001 + 2000.02579) - 2000.02579) + -(10974.0 * 0.001)
            + -(161301.0 * 0.001))
            + 152999.0 * 0.001;
        assert_eq!(origin(pgf)[1], y);
        assert!(y < 152.999);
        // Trailing zeros: `32.999000` is 32999000 × 1e-6 (8 digits), one ulp
        // below 32.999; `32.9990000` (9 digits) is 32.999.
        let o = origin(b"BT /F75 10 Tf 1 32.999000 Td [(o)]TJ ET");
        assert_eq!(o[1], 32999000.0 * 1e-6);
        assert!(o[1] < 32.999);
        assert_eq!(origin(b"BT /F75 10 Tf 1 32.9990000 Td [(o)]TJ ET")[1], 32.999);
    }

    #[test]
    fn rules_and_paths() {
        let s = b"q\n1 0 0 1 72 700 cm\n0 0 100 0.4 re f\nQ\nq\n1 0 0 1 72 690 cm\n[]0 d 0 J 0.398 w 0 0 m 50 0 l S\nQ\n0 0 1 rg 0 0 m 10 10 l 5 5 5 5 5 0 c f\n";
        let out = interpret(
            &mut TestEnv,
            StreamKind::Page,
            0,
            s,
            fx("792"),
            Mat::IDENTITY,
            &[],
        );
        let rules: Vec<&Item> = out
            .page
            .items
            .iter()
            .filter(|i| matches!(i, Item::Rule { .. }))
            .collect();
        assert_eq!(rules.len(), 2);
        if let Item::Rule { kind, x, y, w, h } = rules[0] {
            assert_eq!(*kind, RuleKind::Fill);
            assert_eq!(*x, fx("72").to_sp() as i32);
            assert_eq!(*y, (fx("792") - fx("700.4")).to_sp() as i32);
            assert_eq!(*w, fx("172").to_sp() as i32 - *x);
            assert_eq!(*h, (fx("92")).to_sp() as i32 - *y);
        }
        if let Item::Rule { kind, .. } = rules[1] {
            assert_eq!(*kind, RuleKind::StrokeH);
        }
        assert_eq!(out.page.paths.len(), 1);
        assert!(out
            .page
            .items
            .contains(&Item::FillColor(Color(vec![0.0, 0.0, 1.0]))));
    }

    fn incomplete(s: &[u8], env: &mut impl Env) -> Vec<String> {
        let out = interpret(env, StreamKind::Page, 0, s, fx("792"), Mat::IDENTITY, &[]);
        assert_eq!(
            out.page.flags & flags::INCOMPLETE != 0,
            !out.page.unsupported.is_empty()
        );
        out.page.unsupported
    }

    #[test]
    fn an_included_pdf_page_starts_from_the_state_it_is_drawn_in() {
        // \includegraphics of a PDF page is a Form XObject (/Im<n>) whose
        // content inherits the state it is drawn in: {\color{red}...} or a
        // \pdfliteral{4 w} pen paints a page without colour operators red,
        // or with a 4 bp pen (fixtures/preview-probes/pv-pdf-inclusion p9).
        // The colours, the mode and the pen are told before the IMAGE and
        // the stream is flagged IMAGE_STATE (spec §5.2); the text state is
        // not told (INCOMPLETE). A raster image does not paint with the state.
        struct Pdf;
        impl Env for Pdf {
            fn width(&mut self, _font: u32, _code: u8) -> Option<i64> {
                Some(5000)
            }
            fn image_is_pdf_page(&mut self, image: u32) -> bool {
                image == 1
            }
            fn resname_prefix(&self) -> &[u8] {
                b""
            }
        }
        let run = |pre: &str, im: u32| {
            interpret(
                &mut Pdf,
                StreamKind::Page,
                0,
                format!("{pre} q 1 0 0 1 10 10 cm /Im{im} Do Q").as_bytes(),
                fx("792"),
                Mat::IDENTITY,
                &[],
            )
        };
        let at = |pre: &str, im: u32| {
            incomplete(
                format!("{pre} q 1 0 0 1 10 10 cm /Im{im} Do Q").as_bytes(),
                &mut Pdf,
            )
        };
        let image_state = |pre: &str, im: u32| run(pre, im).page.flags & flags::IMAGE_STATE != 0;
        for pre in [
            "",
            "0 g 0 G",
            "q 1 0 0 rg Q",
            "2 0 0 2 0 0 cm",
            "0 0 0 rg 0 0 0 RG",
        ] {
            assert!(at(pre, 1).is_empty(), "{pre}");
            assert!(!image_state(pre, 1), "{pre}");
        }
        for pre in [
            "1 0 0 rg",
            "0 0 1 RG",
            "4 w",
            "1 J",
            "[2] 0 d",
            "3 Tr",
            "0 0 0 1 k",
        ] {
            assert!(at(pre, 1).is_empty(), "{pre}");
            assert!(image_state(pre, 1), "{pre}");
            assert!(at(pre, 2).is_empty(), "{pre}: a raster image");
            assert!(!image_state(pre, 2), "{pre}: a raster image");
        }
        for pre in ["1 Tc", "110 Tz", "2 Ts", "7 Tr"] {
            assert_eq!(
                at(pre, 1),
                vec!["an included PDF page drawn in a state other than a new page's".to_string()],
                "{pre}"
            );
        }
        // What the IMAGE starts from is told right before it.
        let items = run("1 0 0 rg 0 0 1 RG 4 w 1 J", 1).page.items;
        let k = items
            .iter()
            .position(|i| matches!(i, Item::Image { .. }))
            .expect("the IMAGE");
        assert!(
            items[..k].contains(&Item::FillColor(Color(vec![1.0, 0.0, 0.0]))),
            "{items:?}"
        );
        assert!(
            items[..k].contains(&Item::StrokeColor(Color(vec![0.0, 0.0, 1.0]))),
            "{items:?}"
        );
        let pen = Stroke {
            width: 4.0,
            cap: 1,
            ..default_pen()
        };
        assert!(
            items[..k].contains(&Item::ImageLineState(Box::new(pen))),
            "{items:?}"
        );
        // A page that cannot be drawn from what is told gets no IMAGE_LINE_STATE.
        let out = run("1 Tc 4 w", 1);
        assert_eq!(out.page.flags & flags::IMAGE_STATE, 0);
        assert!(!out
            .page
            .items
            .iter()
            .any(|i| matches!(i, Item::ImageLineState(_))));
        // A new page's pen is not told; after a restore it is told again.
        let items = run("q 4 w /Im1 Do Q /Im1 Do", 1).page.items;
        assert_eq!(
            items
                .iter()
                .filter(|i| matches!(i, Item::ImageLineState(_)))
                .count(),
            1,
            "{items:?}"
        );
        // In a form: what is not set yet is the drawer's, so it is read; a
        // colour or the mode not set yet strictly (the client's IMAGE starts
        // black, a FORM's inherited colour does not reach it). One set here
        // is checked here.
        let pen = state::PEN;
        let colours = state::FILL | state::STROKE | state::TR;
        let form = |s: &str| {
            let out = interpret(
                &mut Pdf,
                StreamKind::Form,
                1,
                s.as_bytes(),
                fx("20"),
                Mat::IDENTITY,
                &[],
            );
            (
                out.page.unsupported.len(),
                out.reads & (pen | colours | state::STRICT),
            )
        };
        assert_eq!(form("/Im1 Do"), (0, pen | colours | state::STRICT));
        assert_eq!(form("0 g 0 G 0 Tr /Im1 Do"), (0, pen));
        assert_eq!(form("0 0 0 rg 0 0 0 RG 0 Tr /Im1 Do"), (0, pen));
        assert_eq!(
            form("0 g /Im1 Do"),
            (0, pen | state::STROKE | state::TR | state::STRICT)
        );
        assert_eq!(form("0 g 0 G 0 Tr 1 w /Im1 Do"), (0, pen & !state::WIDTH));
        assert_eq!(form("0 g 0 G 0 Tr 4 w /Im1 Do"), (0, pen & !state::WIDTH));
        assert_eq!(form("1 0 0 rg 0 G 0 Tr /Im1 Do"), (0, pen));
        assert_eq!(form("/Im2 Do"), (0, 0));
    }

    #[test]
    fn a_form_with_an_included_pdf_page_is_drawn_in_black() {
        // Form 7 draws an included PDF page in the colours it inherits
        // (state::STRICT): the PDF paints the page red where the form is
        // drawn in red, the client's IMAGE black. A FORM's INHERITS covers
        // its own ink (form 8), not an IMAGE's.
        let strict = state::FILL | state::STROKE | state::TR | state::PEN | state::STRICT;
        let mut env = FormsEnv(HashMap::from([(7, strict), (8, state::FILL)]));
        let at = |pre: &str, form: u32, env: &mut FormsEnv| {
            incomplete(
                format!("{pre} q 1 0 0 1 10 10 cm /Fm{form} Do Q").as_bytes(),
                env,
            )
        };
        let no = vec!["an included PDF page drawn in a state other than a new page's".to_string()];
        assert!(at("", 7, &mut env).is_empty());
        assert!(at("0 0 0 rg 0 0 0 RG", 7, &mut env).is_empty());
        assert_eq!(at("1 0 0 rg", 7, &mut env), no);
        assert_eq!(at("0 0 1 RG", 7, &mut env), no);
        assert!(at("1 0 0 rg", 8, &mut env).is_empty());
        // A form drawing form 7 before it sets a colour reads it strictly.
        let out = interpret(
            &mut env,
            StreamKind::Form,
            1,
            b"/Fm7 Do",
            fx("20"),
            Mat::IDENTITY,
            &[],
        );
        assert!(out.page.unsupported.is_empty());
        assert_ne!(out.reads & state::STRICT, 0);
        let out = interpret(
            &mut env,
            StreamKind::Form,
            1,
            b"0 g 0 G 0 Tr /Fm7 Do",
            fx("20"),
            Mat::IDENTITY,
            &[],
        );
        assert_eq!(out.reads & (state::STRICT | state::FILL), 0);
    }

    #[test]
    fn a_form_drawn_in_another_state() {
        // pdfTeX writes no colour at a form's start (only a page starts with
        // the colour stacks' values), so the PDF draws the form's ink in the
        // colour, text render mode and pen it is drawn in
        // (fixtures/preview-probes/pv-form-state). A FORM inherits the
        // colours and the mode (INHERITS); the page says it relies on that
        // (FORM_STATE), so a client without `form-state` gets it INCOMPLETE.
        // The pen and the text state are not inherited: INCOMPLETE.
        let at = |pre: &str| {
            let s = format!("{pre} q 1 0 0 1 10 10 cm /Fm3 Do Q");
            let out = interpret(
                &mut TestEnv,
                StreamKind::Page,
                0,
                s.as_bytes(),
                fx("792"),
                Mat::IDENTITY,
                &[],
            );
            (
                out.page.flags & flags::FORM_STATE != 0,
                out.page.unsupported,
            )
        };
        for pre in ["", "0 g 0 G", "1 0 0 rg 0 g", "q 1 0 0 rg Q"] {
            assert_eq!(at(pre), (false, vec![]), "{pre}");
        }
        for pre in [
            "1 0 0 rg",
            "0 0 1 RG",
            "0 0 0 rg",
            "1 Tr",
            "3 Tr",
            "0 0 0 1 k",
        ] {
            assert_eq!(at(pre), (true, vec![]), "{pre}");
        }
        // (b9c2c2075's message: the FORM does not inherit what differs)
        let pen = "a form drawn in a state other than a new page's".to_string();
        for pre in ["2 w", "1 j", "[1] 0 d", "2 Tc", "90 Tz"] {
            assert_eq!(at(pre), (false, vec![pen.clone()]), "{pre}");
        }
        assert_eq!(
            at("7 Tr").1,
            vec!["a form drawn in text clipping mode (Tr 4-7)".to_string()]
        );
        assert_eq!(
            at("/Pattern cs /P1 scn").1,
            vec!["a form drawn in a colour space v3 cannot express".to_string()]
        );
    }

    #[test]
    fn a_form_tells_the_state_it_is_drawn_in() {
        // The client draws the form in the last TOLD colours and text
        // render mode, so the page tells the pending ones before each
        // FORM (the form itself sets no colour: pdfTeX writes none at a
        // form's start; see a_form_drawn_in_another_state).
        let told = |s: &[u8]| {
            let out = interpret(
                &mut TestEnv,
                StreamKind::Page,
                0,
                s,
                fx("792"),
                Mat::IDENTITY,
                &[],
            );
            assert!(out.page.unsupported.is_empty(), "{s:?}");
            out.page
                .items
                .iter()
                .filter(|i| {
                    matches!(
                        i,
                        Item::FillColor(_)
                            | Item::StrokeColor(_)
                            | Item::TextRender(_)
                            | Item::Form { .. }
                    )
                })
                .cloned()
                .collect::<Vec<_>>()
        };
        let form = |id: u32| Item::Form { id, matrix: 0 };
        let red = Item::FillColor(Color(vec![1.0, 0.0, 0.0]));
        assert_eq!(told(b"1 0 0 rg /Fm1 Do"), vec![red.clone(), form(1)]);
        assert_eq!(
            told(b"0 0 1 RG /Fm1 Do"),
            vec![Item::StrokeColor(Color(vec![0.0, 0.0, 1.0])), form(1)]
        );
        assert_eq!(told(b"1 Tr /Fm1 Do"), vec![Item::TextRender(1), form(1)]);
        // The second form re-tells the new colour ...
        assert_eq!(
            told(b"1 0 0 rg /Fm1 Do 0 0 1 rg /Fm1 Do"),
            vec![
                red.clone(),
                form(1),
                Item::FillColor(Color(vec![0.0, 0.0, 1.0])),
                form(1),
            ]
        );
        // ... while a form whose state is already told adds no items.
        assert_eq!(
            told(b"1 0 0 rg /Fm1 Do /Fm1 Do"),
            vec![red, form(1), form(1)]
        );
        // An unsupported fill (reported once, never told) does not keep a
        // valid pending stroke colour from being told before the form.
        let out = interpret(
            &mut TestEnv,
            StreamKind::Page,
            0,
            b"/Pattern cs /P1 scn 0 0 1 RG /Fm1 Do",
            fx("792"),
            Mat::IDENTITY,
            &[],
        );
        let strokes: Vec<_> = out
            .page
            .items
            .iter()
            .filter(|i| matches!(i, Item::StrokeColor(_) | Item::Form { .. }))
            .cloned()
            .collect();
        assert_eq!(
            strokes,
            vec![Item::StrokeColor(Color(vec![0.0, 0.0, 1.0])), form(1)]
        );
    }

    #[test]
    fn a_form_starts_from_where_it_is_drawn() {
        // In a form: no colour before its own, every colour it sets told
        // (0 g too: it may be drawn in red), and Tr likewise.
        let s = b"BT /F1 10 Tf 0 0 Td (o) Tj ET 0 0 5 5 re f 0 g 0 0 5 5 re f 1 Tr BT /F1 10 Tf (o) Tj ET 0 Tr q 1 0 0 1 3 3 cm /Fm2 Do Q";
        let out = interpret(
            &mut TestEnv,
            StreamKind::Form,
            1,
            s,
            fx("20"),
            Mat::IDENTITY,
            &[],
        );
        assert_eq!(
            out.page.flags & (flags::INHERITS | flags::INCOMPLETE | flags::FORM_STATE),
            flags::INHERITS
        );
        let told: Vec<&Item> = out
            .page
            .items
            .iter()
            .filter(|i| {
                matches!(
                    i,
                    Item::FillColor(_)
                        | Item::StrokeColor(_)
                        | Item::TextRender(_)
                        | Item::Glyph { .. }
                        | Item::Rule { .. }
                )
            })
            .collect();
        assert!(matches!(told[0], Item::Glyph { .. }), "{told:?}");
        assert!(matches!(told[1], Item::Rule { .. }), "{told:?}");
        assert_eq!(told[2], &Item::FillColor(Color(vec![0.0])));
        assert!(matches!(told[3], Item::Rule { .. }), "{told:?}");
        assert_eq!(told[4], &Item::TextRender(1));
        // Tr 1 strokes with the stroke colour still the inherited one.
        assert!(matches!(told[5], Item::Glyph { .. }), "{told:?}");
        // A page draws in a new page's state: no INHERITS on pages.
        let page = interpret(
            &mut TestEnv,
            StreamKind::Page,
            0,
            b"/Fm1 Do",
            fx("792"),
            Mat::IDENTITY,
            &[],
        );
        assert_eq!(page.page.flags, 0);
    }

    /// An environment that knows what each form reads.
    struct FormsEnv(HashMap<u32, u32>);
    impl Env for FormsEnv {
        fn width(&mut self, font: u32, code: u8) -> Option<i64> {
            TestEnv.width(font, code)
        }
        fn resname_prefix(&self) -> &[u8] {
            b""
        }
        fn form_reads(&mut self, form: u32) -> Option<u32> {
            self.0.get(&form).copied()
        }
    }

    /// An environment whose image `/Im1` is an included PDF page that
    /// fills with the colour it inherits.
    struct PdfPageEnv;
    impl Env for PdfPageEnv {
        fn width(&mut self, font: u32, code: u8) -> Option<i64> {
            TestEnv.width(font, code)
        }
        fn resname_prefix(&self) -> &[u8] {
            b""
        }
        fn image_is_pdf_page(&mut self, image: u32) -> bool {
            image == 1
        }
        fn image_reads(&mut self, image: u32) -> u32 {
            if image == 1 {
                state::FILL
            } else {
                0
            }
        }
    }

    #[test]
    fn a_pdf_page_drawn_in_a_colour_it_reads_is_not_the_pdfs() {
        // An included PDF page is a Form XObject: it takes the state where it
        // is drawn, while the IMAGE item is drawn from a new page's.
        let run = |kind: StreamKind, s: &str| {
            interpret(
                &mut PdfPageEnv,
                kind,
                0,
                s.as_bytes(),
                fx("20"),
                Mat::IDENTITY,
                &[],
            )
        };
        let image_state = |out: &Output| out.page.flags & flags::IMAGE_STATE != 0;
        assert!(run(StreamKind::Page, "/Im1 Do").page.unsupported.is_empty());
        assert!(!image_state(&run(StreamKind::Page, "/Im1 Do")));
        // (`image-state`: the colour it reads is told, the stream flagged
        // IMAGE_STATE; INCOMPLETE for a client without it, as it was)
        let out = run(StreamKind::Page, "1 0 0 rg /Im1 Do");
        assert!(out.page.unsupported.is_empty());
        assert!(image_state(&out));
        let old =
            flashtex_display_list::page::without_image_state(StreamKind::Page, &out.page.encode())
                .expect("INCOMPLETE for a client without image-state");
        assert_ne!(
            Page::decode(StreamKind::Page, &old).unwrap().flags & flags::INCOMPLETE,
            0
        );
        // what it does not read may differ; a raster image reads nothing
        let out = run(StreamKind::Page, "2 w 0 0 1 RG /Im1 Do");
        assert!(out.page.unsupported.is_empty());
        assert!(!image_state(&out));
        assert!(run(StreamKind::Page, "1 0 0 rg /Im2 Do")
            .page
            .unsupported
            .is_empty());
        // xcolor's rgb black (`0 0 0 rg`) draws as a new page's gray black
        assert!(run(StreamKind::Page, "0 0 0 rg /Im1 Do")
            .page
            .unsupported
            .is_empty());
        // in a form, what the page reads the form reads (a colour strictly:
        // the IMAGE starts black, a FORM's inherited colour does not reach
        // it), and the fill alpha the image is painted with
        assert_eq!(
            run(StreamKind::Form, "/Im1 Do").reads,
            state::FILL | state::FILL_ALPHA | state::STRICT
        );
        assert_eq!(
            run(StreamKind::Form, "0 g /Im1 Do").reads,
            state::FILL_ALPHA
        );
    }

    /// Image 1 is an included PDF page that may read anything; `/F1` a
    /// font (TestEnv's widths).
    struct PageAndFontEnv;
    impl Env for PageAndFontEnv {
        fn width(&mut self, font: u32, code: u8) -> Option<i64> {
            TestEnv.width(font, code)
        }
        fn resname_prefix(&self) -> &[u8] {
            b""
        }
        fn image_is_pdf_page(&mut self, image: u32) -> bool {
            image == 1
        }
    }

    #[test]
    fn an_included_pages_pen_is_not_the_glyphs_pen() {
        // LINE_STATE is the pen stroked glyphs are drawn with, in stream
        // space (§11.4); IMAGE_LINE_STATE the line state an included page
        // starts from, as the PDF set it, in user space (§5.2). Under `2 0
        // 0 2 0 0 cm` a `3 w` pen is 6 for the glyphs and 3 for the page:
        // each is told by its own item, and neither is told again for the
        // other's sake.
        let pens = |s: &[u8]| {
            let out = interpret(
                &mut PageAndFontEnv,
                StreamKind::Page,
                0,
                s,
                fx("792"),
                Mat::IDENTITY,
                &[],
            );
            assert!(
                out.page.unsupported.is_empty(),
                "{:?}",
                out.page.unsupported
            );
            assert_ne!(out.page.flags & flags::IMAGE_STATE, 0);
            out.page
                .items
                .into_iter()
                .filter(|i| matches!(i, Item::LineState(_) | Item::ImageLineState(_)))
                .collect::<Vec<_>>()
        };
        let glyphs = Item::LineState(Box::new(Stroke {
            width: 6.0,
            ..default_pen()
        }));
        let page = Item::ImageLineState(Box::new(Stroke {
            width: 3.0,
            ..default_pen()
        }));
        let text = "BT /F1 10 Tf 0 0 Td (o) Tj ET";
        assert_eq!(
            pens(format!("2 0 0 2 0 0 cm 3 w 1 Tr {text} /Im1 Do {text}").as_bytes()),
            vec![glyphs.clone(), page.clone()]
        );
        assert_eq!(
            pens(format!("2 0 0 2 0 0 cm 3 w 1 Tr /Im1 Do {text} /Im1 Do").as_bytes()),
            vec![page, glyphs]
        );
        // A stream with stroked glyphs and a page in a new page's pen tells
        // the page nothing (its told pen is a new graphics state's).
        let out = interpret(
            &mut PageAndFontEnv,
            StreamKind::Page,
            0,
            format!("2 0 0 2 0 0 cm 1 Tr {text} /Im1 Do").as_bytes(),
            fx("792"),
            Mat::IDENTITY,
            &[],
        );
        assert!(!out
            .page
            .items
            .iter()
            .any(|i| matches!(i, Item::ImageLineState(_))));
    }

    /// Image 1 is an included PDF page that reads `.0` ([`state`]); the
    /// pattern space and pattern of [`a_fill_in_a_pattern_is_a_fill_pattern`].
    struct ReadsEnv(u32);
    impl Env for ReadsEnv {
        fn width(&mut self, font: u32, code: u8) -> Option<i64> {
            TestEnv.width(font, code)
        }
        fn resname_prefix(&self) -> &[u8] {
            b""
        }
        fn image_is_pdf_page(&mut self, image: u32) -> bool {
            image == 1
        }
        fn image_reads(&mut self, _image: u32) -> u32 {
            self.0
        }
        fn pattern_space(&mut self, name: &[u8]) -> Option<u8> {
            (name == b"pgfprgb").then_some(3)
        }
        fn pattern(&mut self, name: &[u8]) -> Result<Arc<Pattern>, String> {
            if name == b"pgfpat3" {
                Ok(Arc::new(Pattern {
                    dict: b"<< /PatternType 1 >>".to_vec(),
                    content: b"0 0 1 1 re f".to_vec(),
                }))
            } else {
                Err("fill colour space".into())
            }
        }
    }

    #[test]
    fn an_included_page_is_told_only_what_it_reads() {
        // With `image-state` the page starts from the told state (§5.2).
        // What it does not read is neither checked (#2637) nor told: the
        // stream is as before. What it reads is told as it stands, and
        // what cannot be told makes it INCOMPLETE, once.
        let run = |reads: u32, s: &str| {
            let out = interpret(
                &mut ReadsEnv(reads),
                StreamKind::Page,
                0,
                s.as_bytes(),
                fx("20"),
                Mat::IDENTITY,
                &[],
            );
            let k = out
                .page
                .items
                .iter()
                .position(|i| matches!(i, Item::Image { .. }))
                .expect("the IMAGE");
            let told: Vec<Item> = out.page.items[..k].to_vec();
            (
                out.page.flags & flags::IMAGE_STATE != 0,
                told,
                out.page.unsupported,
            )
        };
        let red = Item::FillColor(Color(vec![1.0, 0.0, 0.0]));
        let blue = Item::StrokeColor(Color(vec![0.0, 0.0, 1.0]));
        let pen = |w: f64| {
            Item::ImageLineState(Box::new(Stroke {
                width: w,
                ..default_pen()
            }))
        };
        let none: Vec<String> = vec![];
        // Nothing it reads differs: nothing told, not flagged.
        assert_eq!(
            run(state::FILL, "0 0 1 RG 4 w 1 J 2 Tr /Im1 Do"),
            (false, vec![], none.clone())
        );
        assert_eq!(
            run(0, "1 0 0 rg 0 0 1 RG 4 w /Im1 Do"),
            (false, vec![], none.clone())
        );
        // What it reads, and only that.
        assert_eq!(
            run(state::FILL, "1 0 0 rg 0 0 1 RG 4 w /Im1 Do"),
            (true, vec![red.clone()], none.clone())
        );
        assert_eq!(
            run(
                state::STROKE | state::WIDTH,
                "1 0 0 rg 0 0 1 RG 4 w 2 Tr /Im1 Do"
            ),
            (true, vec![blue.clone(), pen(4.0)], none.clone())
        );
        // Reading the mode, in a stroking one: the stroke and the pen too.
        assert_eq!(
            run(state::TR, "1 0 0 rg 0 0 1 RG 3 w 1 Tr /Im1 Do"),
            (
                true,
                vec![blue.clone(), Item::TextRender(1), pen(3.0)],
                none.clone()
            )
        );
        // ... and a stroke it cannot be told is INCOMPLETE.
        let untold =
            vec!["an included PDF page drawn in a state other than a new page's".to_string()];
        assert_eq!(
            run(state::TR, "/Foo CS 1 Tr /Im1 Do"),
            (false, vec![Item::Unsupported(0)], untold.clone())
        );
        // A pattern fill (FILL_PATTERN is for PATHs, §4.11): nothing to
        // report where the page does not read the fill, INCOMPLETE (once)
        // where it does.
        let pattern = "/pgfprgb cs 0.5 0.25 1 /pgfpat3 scn 0 0 1 RG";
        assert_eq!(
            run(state::STROKE, &format!("{pattern} /Im1 Do")),
            (true, vec![blue.clone()], none.clone())
        );
        assert_eq!(
            run(state::FILL, &format!("{pattern} /Im1 Do")),
            (false, vec![Item::Unsupported(0)], untold.clone())
        );
        assert_eq!(
            run(state::FILL, "/Pattern cs /pgfpat3 scn /Im1 Do").2,
            untold
        );
        // A new page's state is told too, where the client's differs: the
        // client draws every included page of an IMAGE_STATE stream from
        // what is told, whether or not that page is drawn in another state.
        let (flagged, told, unsupported) = run(
            state::FILL | state::WIDTH,
            "1 0 0 rg 4 w BT /F1 10 Tf 2 Tr (o) Tj ET 0 g 1 w 0 Tr /Im1 Do",
        );
        assert!(!flagged && unsupported.is_empty(), "{unsupported:?}");
        assert_eq!(told.last(), Some(&Item::FillColor(Color(vec![0.0]))));
        // (the glyphs' pen is LINE_STATE's; the page's is a new one's: untold)
        assert!(
            !told.iter().any(|i| matches!(i, Item::ImageLineState(_))),
            "{told:?}"
        );
        let (_, told, _) = run(state::FILL | state::WIDTH, "4 w /Im1 Do 1 w /Im1 Do");
        assert_eq!(
            told.iter()
                .filter(|i| matches!(i, Item::ImageLineState(_)))
                .count(),
            1
        );
    }

    #[test]
    fn a_form_reads_what_it_paints_with_before_setting_it() {
        // A PDF form takes from where it is drawn the parts of the state it
        // has not set; `reads` says which of them it paints with (here
        // without the alphas, which go with the colours:
        // `an_ext_gstate_sets_the_alphas_it_names`).
        let alpha = state::FILL_ALPHA | state::STROKE_ALPHA;
        let reads = |s: &str, env: &mut FormsEnv| {
            interpret(
                env,
                StreamKind::Form,
                1,
                s.as_bytes(),
                fx("20"),
                Mat::IDENTITY,
                &[],
            )
            .reads
                & !alpha
        };
        let mut none = FormsEnv(HashMap::new());
        let pen = state::PEN;
        let text = state::TR | state::TC | state::TW | state::TZ | state::TS;
        for (s, want) in [
            ("", 0),
            ("0 0 5 5 re f", state::FILL),
            ("0 0 1 rg 0 0 5 5 re f", 0),
            ("/DeviceRGB cs 1 0 0 sc 0 0 5 5 re f", 0),
            ("0 0 5 5 re W n", 0),
            ("0 0 m 5 5 l S", state::STROKE | pen),
            ("2 w 0 G 0 0 m 5 5 l S", pen & !state::WIDTH),
            ("q 2 w Q 0 0 m 5 5 l S", state::STROKE | pen),
            ("0 0 5 5 re B", state::FILL | state::STROKE | pen),
            ("BT /F1 10 Tf 1 0 0 1 0 0 Tm (o) Tj ET", text | state::FILL),
            (
                "1 Tr BT /F1 10 Tf (o) Tj ET",
                text & !state::TR | state::STROKE | pen,
            ),
            (
                "BT /F1 10 Tf (o) Tj T* (o) Tj ET",
                text | state::FILL | state::TL,
            ),
            (
                "BT /F1 10 Tf 0 -12 TD (o) Tj T* (o) Tj ET",
                text | state::FILL,
            ),
            ("0 Tc 0 Tw 100 Tz 0 Ts 0 Tr 0 g BT /F1 10 Tf (o) Tj ET", 0),
            ("/Sh sh", 0),
            ("/Im3 Do", 0),
        ] {
            assert_eq!(reads(s, &mut none), want, "{s}");
        }
        // A form not known yet (pdfTeX writes a nested form after the one
        // that draws it) may read anything it inherits: what it reads of
        // that is known later (`Output::deferred`). Passing on a colour or
        // the mode it inherits, it passes on STRICT too (the nested form may
        // draw an included PDF page in them). (Not the alphas: a FORM
        // inherits them, as the PDF's form does; but whether it paints what
        // cannot take them item by item, `WHOLE_ALPHA`.)
        for (s, inherited) in [
            (
                "/Fm2 Do",
                state::ALL & !alpha | state::WHOLE_ALPHA | state::STRICT,
            ),
            (
                "0 g 0 G /Fm2 Do",
                state::ALL & !(state::FILL | state::STROKE | alpha)
                    | state::WHOLE_ALPHA
                    | state::STRICT,
            ),
            (
                "0 g 0 G 0 Tr /Fm2 Do",
                state::ALL & !(state::FILL | state::STROKE | state::TR | alpha)
                    | state::WHOLE_ALPHA,
            ),
        ] {
            let out = interpret(
                &mut none,
                StreamKind::Form,
                1,
                s.as_bytes(),
                fx("20"),
                Mat::IDENTITY,
                &[],
            );
            assert_eq!(out.reads, 0, "{s}");
            assert_eq!(out.deferred, vec![(2, inherited)], "{s}");
        }
        // A known form's reads pass through what this one inherits.
        let mut known = FormsEnv(HashMap::from([(2, state::FILL | state::WIDTH)]));
        assert_eq!(reads("/Fm2 Do", &mut known), state::FILL | state::WIDTH);
        assert_eq!(reads("1 0 0 rg /Fm2 Do", &mut known) & state::FILL, 0);
        // ... and one drawn here in a colour it reads relies on INHERITS
        // (FORM_STATE), in a pen it reads is not the PDF's.
        let out = interpret(
            &mut known,
            StreamKind::Form,
            1,
            b"1 0 0 rg /Fm2 Do",
            fx("20"),
            Mat::IDENTITY,
            &[],
        );
        assert!(
            out.page.unsupported.is_empty(),
            "{:?}",
            out.page.unsupported
        );
        assert_ne!(out.page.flags & flags::FORM_STATE, 0);
        let out = interpret(
            &mut known,
            StreamKind::Form,
            1,
            b"2 w /Fm2 Do",
            fx("20"),
            Mat::IDENTITY,
            &[],
        );
        assert_eq!(
            out.page.unsupported,
            vec!["a form drawn in a state other than a new page's".to_string()]
        );
        // A page inherits nothing.
        let page = interpret(
            &mut none,
            StreamKind::Page,
            0,
            b"0 0 5 5 re f",
            fx("20"),
            Mat::IDENTITY,
            &[],
        );
        assert_eq!(page.reads, 0);
    }

    #[test]
    fn a_form_drawn_in_a_state_it_does_not_read() {
        // pgf's shadings are forms that only `sh`, and TikZ draws them
        // with its pen (`0.4 w`) and colours set: the PDF's form ignores
        // them, and so does the FORM. A form reading what differs is
        // still not the PDF's.
        let mut env = FormsEnv(HashMap::from([
            (3, 0),
            (4, state::FILL),
            (5, state::STROKE | state::PEN),
            (7, state::TR | state::FILL),
        ]));
        let at = |pre: &str, form: u32, env: &mut FormsEnv| {
            incomplete(
                format!("{pre} q 1 0 0 1 10 10 cm /Fm{form} Do Q").as_bytes(),
                env,
            )
        };
        let no = vec!["a form drawn in a state other than a new page's".to_string()];
        for pre in [
            "1 0 0 rg", "0 0 1 RG", "0.4 w", "1 j", "[1] 0 d", "2 Tc", "1 Tr",
        ] {
            assert!(at(pre, 3, &mut env).is_empty(), "{pre}");
        }
        // (a colour it reads: drawn, relying on INHERITS, FORM_STATE)
        assert!(at("1 0 0 rg", 4, &mut env).is_empty());
        assert!(at("0 0 1 RG 0.4 w", 4, &mut env).is_empty());
        assert_eq!(at("0.4 w", 5, &mut env), no);
        assert!(at("1 0 0 rg", 5, &mut env).is_empty());
        // Text in the mode where it is drawn: a stroking one strokes it
        // with the pen there, which a FORM does not inherit.
        assert!(at("1 Tr", 7, &mut env).is_empty());
        assert!(at("0.4 w", 7, &mut env).is_empty());
        assert_eq!(at("1 Tr 0.4 w", 7, &mut env), no);
        // A form the engine has not written (or not seen) may read anything.
        assert_eq!(at("0.4 w", 6, &mut env), no);
        assert!(at("", 6, &mut env).is_empty());
    }

    #[test]
    fn a_shading_of_the_resources_is_drawn() {
        // `sh` paints the clip with the shading in the CTM's space: a
        // SHADING with the CTM and the dictionary the engine gives
        // (`Env::shading`, spec §4.8); one it does not give is `sh`.
        struct ShEnv;
        impl Env for ShEnv {
            fn width(&mut self, _font: u32, _code: u8) -> Option<i64> {
                Some(5000)
            }
            fn resname_prefix(&self) -> &[u8] {
                b""
            }
            fn shading(&mut self, name: &[u8]) -> Option<Vec<u8>> {
                (name == b"Sh").then(|| b"<< /ShadingType 2 >>".to_vec())
            }
        }
        let out = interpret(
            &mut ShEnv,
            StreamKind::Form,
            1,
            b"q 1 0 0 rg 2 0 0 2 3 4 cm /Sh sh Q /Other sh",
            fx("20"),
            Mat::IDENTITY,
            &[],
        );
        let sh: Vec<&Item> = out
            .page
            .items
            .iter()
            .filter(|i| matches!(i, Item::Shading { .. } | Item::Unsupported(_)))
            .collect();
        assert_eq!(sh.len(), 2);
        let Item::Shading { matrix, dict } = sh[0] else {
            panic!("{sh:?}")
        };
        assert_eq!(dict, b"<< /ShadingType 2 >>");
        assert_eq!(
            out.page.matrices[*matrix as usize - 1],
            [2.0, 0.0, 0.0, 2.0, 3.0, 4.0]
        );
        assert_eq!(out.page.unsupported, vec!["sh".to_string()]);
        // The colour set before it is not told: a shading has its own.
        assert!(!out
            .page
            .items
            .iter()
            .any(|i| matches!(i, Item::FillColor(_))));
    }

    #[test]
    fn an_ext_gstate_sets_the_alphas_it_names() {
        // `gs`: the ExtGState's `ca`/`CA` (`Env::ext_gstate`) reach the
        // client as FILL_ALPHA/STROKE_ALPHA before what paints with them,
        // scoped by q/Q; one the engine cannot give is its reason.
        struct GsEnv;
        impl Env for GsEnv {
            fn width(&mut self, _font: u32, _code: u8) -> Option<i64> {
                Some(5000)
            }
            fn resname_prefix(&self) -> &[u8] {
                b""
            }
            fn ext_gstate(&mut self, name: &[u8]) -> Result<ExtG, String> {
                match name {
                    b"a" => Ok(ExtG {
                        fill_alpha: Some(0.5),
                        ..ExtG::default()
                    }),
                    b"b" => Ok(ExtG {
                        stroke_alpha: Some(0.25),
                        ..ExtG::default()
                    }),
                    b"one" => Ok(ExtG {
                        fill_alpha: Some(1.0),
                        ..ExtG::default()
                    }),
                    _ => Err("gs /SMask".into()),
                }
            }
            fn form_reads(&mut self, _form: u32) -> Option<u32> {
                Some(state::FILL | state::FILL_ALPHA)
            }
        }
        let out = interpret(
            &mut GsEnv,
            StreamKind::Page,
            0,
            b"q /a gs /b gs 0 0 5 5 re f 0 0 m 5 5 l S Q 0 0 5 5 re f /m gs",
            fx("20"),
            Mat::IDENTITY,
            &[],
        );
        let alpha: Vec<&Item> = out
            .page
            .items
            .iter()
            .filter(|i| {
                matches!(
                    i,
                    Item::FillAlpha(_) | Item::StrokeAlpha(_) | Item::Save | Item::Restore
                )
            })
            .collect();
        assert_eq!(
            alpha,
            vec![
                &Item::Save,
                &Item::FillAlpha(0.5),
                &Item::StrokeAlpha(0.25),
                &Item::Restore
            ]
        );
        assert_eq!(out.page.unsupported, vec!["gs /SMask".to_string()]);
        // A form reads the alpha of where it is drawn when it paints.
        let form = interpret(
            &mut GsEnv,
            StreamKind::Form,
            1,
            b"1 0 0 rg 0 0 5 5 re f",
            fx("20"),
            Mat::IDENTITY,
            &[],
        );
        assert_eq!(form.reads & state::FILL_ALPHA, state::FILL_ALPHA);
        let set = interpret(
            &mut GsEnv,
            StreamKind::Form,
            1,
            b"/a gs 0 0 5 5 re f",
            fx("20"),
            Mat::IDENTITY,
            &[],
        );
        assert_eq!(set.reads & state::FILL_ALPHA, 0);
        // A FORM inherits the alphas where it is drawn (spec §4.9): one that
        // paints with them tells none, one that sets one tells it, even 1.
        let fills = |s: &[u8]| -> Vec<Item> {
            interpret(
                &mut GsEnv,
                StreamKind::Form,
                1,
                s,
                fx("20"),
                Mat::IDENTITY,
                &[],
            )
            .page
            .items
            .into_iter()
            .filter(|i| matches!(i, Item::FillAlpha(_) | Item::StrokeAlpha(_)))
            .collect()
        };
        assert_eq!(fills(b"0 0 5 5 re f 0 0 m 5 5 l S"), vec![]);
        assert_eq!(fills(b"/a gs 0 0 5 5 re f"), vec![Item::FillAlpha(0.5)]);
        assert_eq!(fills(b"/one gs 0 0 5 5 re f"), vec![Item::FillAlpha(1.0)]);
        assert_eq!(fills(b"q /a gs Q 0 0 5 5 re f"), vec![]);
        // ... so a form drawn under an alpha is drawn as the PDF draws it.
        let page = interpret(
            &mut GsEnv,
            StreamKind::Page,
            0,
            b"/a gs /Fm2 Do",
            fx("20"),
            Mat::IDENTITY,
            &[],
        );
        assert!(
            page.page.unsupported.is_empty(),
            "{:?}",
            page.page.unsupported
        );
        // (the reader is told the alpha the FORM inherits)
        assert!(page.page.items.contains(&Item::FillAlpha(0.5)));
    }

    #[test]
    fn a_luminosity_soft_mask_is_its_group_form() {
        // `gs` with `/SMask << /S /Luminosity /G n 0 R >>`: a SOFT_MASK of
        // the form that object n is, under the CTM (spec §4.10); one whose
        // group the engine does not know, or set again, is UNSUPPORTED.
        struct SmEnv;
        impl Env for SmEnv {
            fn width(&mut self, _font: u32, _code: u8) -> Option<i64> {
                Some(5000)
            }
            fn resname_prefix(&self) -> &[u8] {
                b""
            }
            fn ext_gstate(&mut self, name: &[u8]) -> Result<ExtG, String> {
                let obj = match name {
                    b"m" => 12,
                    b"none" => {
                        return Ok(ExtG {
                            soft_mask: Some(None),
                            ..ExtG::default()
                        })
                    }
                    _ => 99,
                };
                Ok(ExtG {
                    soft_mask: Some(Some(obj)),
                    ..ExtG::default()
                })
            }
            fn soft_mask_form(&mut self, obj: u32) -> Result<u32, String> {
                if obj == 12 {
                    Ok(3)
                } else {
                    Err("gs /SMask".into())
                }
            }
            fn form_reads(&mut self, _form: u32) -> Option<u32> {
                Some(state::FILL_ALPHA)
            }
        }
        let out = interpret(
            &mut SmEnv,
            StreamKind::Page,
            0,
            b"q 2 0 0 2 5 6 cm /m gs 0 0 5 5 re f Q q /none gs /x gs Q q /m gs /none gs Q",
            fx("20"),
            Mat::IDENTITY,
            &[],
        );
        let masks: Vec<&Item> = out
            .page
            .items
            .iter()
            .filter(|i| matches!(i, Item::SoftMask { .. }))
            .collect();
        assert_eq!(masks.len(), 2);
        let Item::SoftMask { form, matrix } = masks[0] else {
            unreachable!()
        };
        assert_eq!(*form, 3);
        assert_eq!(
            out.page.matrices[*matrix as usize - 1],
            [2.0, 0.0, 0.0, 2.0, 5.0, 6.0]
        );
        assert_eq!(out.forms, vec![3]);
        assert_eq!(
            out.page.unsupported,
            vec!["gs /SMask".to_string(), "gs /SMask /None".to_string()]
        );
    }

    #[test]
    fn an_included_pdf_page_without_a_group_under_an_alpha_is_incomplete() {
        // pdfTeX includes a PDF page as a Form XObject. With a /Group
        // (graphicx gives every PDF one) it is composited, then painted
        // with `ca`: the client's layer. Without one, each of its objects is
        // painted with `ca` or `CA` (Core Graphics' rendering of the PDF);
        // the client's drawPDFPage paints the page whole, 1177-2354 px off
        // at 2 px/pt (review of #2634), so the page is INCOMPLETE.
        struct ImEnv;
        impl Env for ImEnv {
            fn width(&mut self, _font: u32, _code: u8) -> Option<i64> {
                Some(5000)
            }
            fn resname_prefix(&self) -> &[u8] {
                b""
            }
            fn ext_gstate(&mut self, name: &[u8]) -> Result<ExtG, String> {
                Ok(match name {
                    b"a" => ExtG {
                        fill_alpha: Some(0.5),
                        ..ExtG::default()
                    },
                    _ => ExtG {
                        stroke_alpha: Some(0.3),
                        ..ExtG::default()
                    },
                })
            }
            fn image_group(&mut self, image: u32) -> Option<bool> {
                match image {
                    1 => Some(true),
                    2 => Some(false),
                    _ => None,
                }
            }
            fn form_reads(&mut self, form: u32) -> Option<u32> {
                (form == 5).then_some(state::WHOLE_ALPHA | state::FILL_ALPHA | state::STROKE_ALPHA)
            }
        }
        let run = |kind: StreamKind, s: &str| {
            interpret(
                &mut ImEnv,
                kind,
                1,
                s.as_bytes(),
                fx("20"),
                Mat::IDENTITY,
                &[],
            )
        };
        for (s, incomplete) in [
            ("/a gs /Im1 Do", false),
            ("/b gs /Im1 Do", false),
            ("/a gs /Im3 Do", false),
            ("/Im2 Do", false),
            ("/a gs /Im2 Do", true),
            ("/b gs /Im2 Do", true),
        ] {
            let out = run(StreamKind::Page, s);
            assert_eq!(!out.page.unsupported.is_empty(), incomplete, "{s}");
        }
        // In a form, the page without a group reads both alphas.
        let both = state::FILL_ALPHA | state::STROKE_ALPHA;
        assert_eq!(run(StreamKind::Form, "/Im2 Do").reads & both, both);
        assert_eq!(
            run(StreamKind::Form, "/Im1 Do").reads & both,
            state::FILL_ALPHA
        );
        // A FORM takes the alphas where it is drawn item by item (§4.9): a
        // form that draws such a page with an alpha it inherits says so
        // (`WHOLE_ALPHA`), and is UNSUPPORTED under an alpha, as the page.
        let whole = |out: &Output| out.reads & state::WHOLE_ALPHA != 0;
        assert!(whole(&run(StreamKind::Form, "/Im2 Do")));
        assert!(!whole(&run(StreamKind::Form, "/Im1 Do")));
        assert!(!whole(&run(StreamKind::Form, "/a gs /b gs /Im2 Do")));
        for (s, incomplete) in [
            ("/Fm5 Do", false),
            ("/a gs /Fm5 Do", true),
            ("/b gs /Fm5 Do", true),
        ] {
            let out = run(StreamKind::Page, s);
            assert_eq!(!out.page.unsupported.is_empty(), incomplete, "{s}");
        }
        assert!(whole(&run(StreamKind::Form, "/Fm5 Do")));
    }

    #[test]
    fn stroked_text_with_a_pen_is_incomplete() {
        // The pdfrender package's \pdfliteral{1 Tr 0.3 w}: the client
        // strokes with a new graphics state's pen (no LINE_STATE, §11.4).
        // (fixtures/preview-probes/pv-stroke-text)
        let text = |pre: &str| {
            incomplete(
                format!("{pre} BT /F1 10 Tf 72 700 Td (oo) Tj ET").as_bytes(),
                &mut TestEnv,
            )
        };
        for pre in [
            "",
            "1 Tr",
            "2 Tr",
            "3 Tr",
            "0.3 w",
            "2 0 0 2 0 0 cm",
            "1 0 0 1 5 5 cm 1 Tr",
        ] {
            assert!(text(pre).is_empty(), "{pre}");
        }
        // Another undashed pen, or one an unturned scale scales, is a
        // LINE_STATE in stream space (§11.4); dashes, a turn or any other
        // CTM are not sent.
        for pre in [
            "1 Tr 0.3 w",
            "2 Tr 1.5 w",
            "1 Tr 1 j",
            "1 Tr 2 M",
            "2 0 0 2 0 0 cm 1 Tr",
            "2 0 0 -2 0 0 cm 1 Tr",
            "0 -1 1 0 0 0 cm 1 Tr 1.99252 w",
        ] {
            assert!(text(pre).is_empty(), "{pre}");
        }
        for pre in [
            "2 0 0 1 0 0 cm 1 Tr",
            "1 0 0.5 1 0 0 cm 2 Tr",
            "1 Tr 0 w",
            "1 Tr [2 1] 0 d",
            "1 Tr 0.866 0.5 -0.5 0.866 0 0 cm",
        ] {
            assert_eq!(
                text(pre),
                vec!["stroked text with a line state (LINE_STATE)".to_string()],
                "{pre}"
            );
        }
    }

    #[test]
    fn stroked_glyphs_get_their_pen_in_stream_space() {
        // bookcover's title: `q 1 j 1 J 1 Tr 1.99252 w` under a scale.
        let items = |s: &str| {
            interpret(
                &mut TestEnv,
                StreamKind::Page,
                0,
                s.as_bytes(),
                fx("20"),
                Mat::IDENTITY,
                &[],
            )
            .page
            .items
        };
        let pens = |s: &str| -> Vec<Stroke> {
            items(s)
                .into_iter()
                .filter_map(|i| match i {
                    Item::LineState(p) => Some(*p),
                    _ => None,
                })
                .collect()
        };
        let s = 2.04861f64;
        let got = pens(
            "2.04861 0 0 2.04861 0 0 cm q 1 j 1 J 1 Tr 1.99252 w BT /F1 10 Tf 0 0 Td (o) Tj ET Q",
        );
        assert_eq!(
            got,
            vec![Stroke {
                width: 1.99252 * s,
                cap: 1,
                join: 1,
                miter: 10.0,
                dash: vec![],
                phase: 0.0,
            }]
        );
        // Told once; back to the plain pen after RESTORE needs nothing,
        // a plain pen after another needs it said again.
        let got =
            pens("1 Tr 2 w BT /F1 10 Tf 0 0 Td (o) Tj (o) Tj ET 1 w BT /F1 10 Tf 0 0 Td (o) Tj ET");
        assert_eq!(got.len(), 2);
        assert_eq!(got[1].width, 1.0);
        let got =
            pens("q 1 Tr 2 w BT /F1 10 Tf 0 0 Td (o) Tj ET Q 1 Tr BT /F1 10 Tf 0 0 Td (o) Tj ET");
        assert_eq!(got.len(), 1);
        // Filled glyphs need no pen.
        assert!(pens("2 w BT /F1 10 Tf 0 0 Td (o) Tj ET").is_empty());
        // A FORM that inherits its render mode (form-state, §4.3) tells its
        // own pen: the client strokes with it where the form is drawn in a
        // stroking mode, and fills, as the PDF does, where it is not.
        let form = |s: &str| {
            interpret(
                &mut TestEnv,
                StreamKind::Form,
                0,
                s.as_bytes(),
                fx("20"),
                Mat::IDENTITY,
                &[],
            )
        };
        let out = form("2 w BT /F1 10 Tf 0 0 Td (o) Tj ET");
        assert!(
            out.page.unsupported.is_empty(),
            "{:?}",
            out.page.unsupported
        );
        assert!(out
            .page
            .items
            .iter()
            .any(|i| matches!(i, Item::LineState(p) if p.width == 2.0)));
        assert!(!form("[2 1] 0 d BT /F1 10 Tf 0 0 Td (o) Tj ET")
            .page
            .unsupported
            .is_empty());
    }

    #[test]
    fn a_glyph_tex_did_not_typeset_is_incomplete() {
        // `\pdfliteral direct{(xyz) Tj}` with y and z typeset nowhere: not in
        // the font subset, and past /LastChar their width is 0 (positions
        // differed by 5.26 bp; fixtures/preview-probes/pv-literal-modes).
        struct Marked;
        impl Env for Marked {
            fn width(&mut self, _font: u32, _code: u8) -> Option<i64> {
                Some(5000)
            }
            fn typeset(&mut self, _font: u32, code: u8) -> bool {
                code != b'z'
            }
            fn resname_prefix(&self) -> &[u8] {
                b""
            }
        }
        let s = |t: &str| format!("BT /F1 10 Tf 72 700 Td ({t}) Tj ET");
        assert!(incomplete(s("xy").as_bytes(), &mut Marked).is_empty());
        assert_eq!(
            incomplete(s("xyz").as_bytes(), &mut Marked),
            vec!["a glyph TeX did not typeset in its font".to_string()]
        );
    }

    #[test]
    fn words_that_are_not_pdf_operators_are_skipped() {
        // pgf's dvipdfmx driver under pdfTeX: `\special{pdf:put @resources
        // << /ColorSpace @pgfcolorspaces >>}` reaches the page as a literal
        // (arXiv 2207.11649, every page). Core Graphics skips the words and
        // their operands and draws the rest (measured: `0 0 1 put` then
        // `40 40 20 20 re f` fills the square in the colour before).
        let junk = b"put @resources << /ColorSpace @pgfcolorspaces >> 0 0 1 rg 0 0 5 5 re f";
        assert!(incomplete(junk, &mut TestEnv).is_empty());
        let items = |s: &[u8]| {
            interpret(
                &mut TestEnv,
                StreamKind::Page,
                0,
                s,
                fx("20"),
                Mat::IDENTITY,
                &[],
            )
            .page
            .items
        };
        assert_eq!(items(junk), items(b"0 0 1 rg 0 0 5 5 re f"));
        assert_eq!(
            items(b"1 0 0 rg 0 0 1 put 0 0 5 5 re f"),
            items(b"1 0 0 rg 0 0 5 5 re f")
        );
    }

    #[test]
    fn a_fill_in_a_pattern_is_a_fill_pattern() {
        // pgf's `pattern=...`: `/pgfprgb cs r g b /pgfpat3 scn`, the space
        // `[/Pattern /DeviceRGB]` and the pattern a tiling `\pdfobj stream`
        // (beautybook's page backgrounds).
        struct PatEnv;
        impl Env for PatEnv {
            fn width(&mut self, font: u32, code: u8) -> Option<i64> {
                TestEnv.width(font, code)
            }
            fn resname_prefix(&self) -> &[u8] {
                b""
            }
            fn pattern_space(&mut self, name: &[u8]) -> Option<u8> {
                (name == b"pgfprgb").then_some(3)
            }
            fn pattern(&mut self, name: &[u8]) -> Result<Arc<Pattern>, String> {
                if name == b"pgfpat3" {
                    Ok(Arc::new(Pattern {
                        dict: b"<< /PatternType 1 >>".to_vec(),
                        content: b"0 0 1 1 re f".to_vec(),
                    }))
                } else {
                    Err("fill colour space".into())
                }
            }
        }
        let run = |s: &str| {
            interpret(
                &mut PatEnv,
                StreamKind::Page,
                0,
                s.as_bytes(),
                fx("20"),
                Mat::IDENTITY,
                &[],
            )
        };
        let out = run("/pgfprgb cs 0.5 0.25 1 /pgfpat3 scn 0 0 m 5 0 l 5 5 l h f 0 0 5 5 re f");
        assert!(
            out.page.unsupported.is_empty(),
            "{:?}",
            out.page.unsupported
        );
        let pat = Item::FillPattern(Box::new(FillPattern {
            dict: b"<< /PatternType 1 >>".to_vec(),
            content: b"0 0 1 1 re f".to_vec(),
            color: vec![0.5, 0.25, 1.0],
        }));
        assert_eq!(out.page.items.iter().filter(|i| **i == pat).count(), 1);
        // the rectangle stays a PATH (a RULE has no pattern)
        assert_eq!(
            out.page
                .items
                .iter()
                .filter(|i| matches!(i, Item::Path(_)))
                .count(),
            2
        );
        assert!(!out
            .page
            .items
            .iter()
            .any(|i| matches!(i, Item::Rule { .. })));
        // A coloured pattern (`/Pattern cs /P scn`) carries no colour.
        let out = run("/Pattern cs /pgfpat3 scn 0 0 5 5 re f");
        assert!(out.page.unsupported.is_empty());
        assert!(out
            .page
            .items
            .iter()
            .any(|i| matches!(i, Item::FillPattern(p) if p.color.is_empty())));
        // A pattern v3 does not carry, a glyph or a rule in one, a stroke
        // in a pattern space: as before.
        for s in [
            "/pgfprgb cs 0.5 0.25 1 /other scn 0 0 5 5 re f",
            "/pgfprgb cs 0.5 0.25 1 /pgfpat3 scn BT /F1 10 Tf 1 1 Td (o) Tj ET",
            "/pgfprgb CS 0.5 0.25 1 /pgfpat3 SCN 0 0 m 5 5 l S",
            "/pgfprgb cs 0.5 /pgfpat3 scn 0 0 5 5 re f",
        ] {
            assert!(!run(s).page.unsupported.is_empty(), "{s}");
        }
        // Back to a device colour: a plain fill again.
        let out = run("/pgfprgb cs 0.5 0.25 1 /pgfpat3 scn 0 0 5 5 re f 1 0 0 rg 0 0 5 5 re f");
        assert!(out.page.unsupported.is_empty());
        assert!(out
            .page
            .items
            .iter()
            .any(|i| matches!(i, Item::FillColor(_))));
    }

    #[test]
    fn markers_give_spans() {
        let s = b"BT /F1 10 Tf 0 0 Td [(oo)]TJ ET";
        let at = s.iter().position(|&c| c == b'(').unwrap() as u32;
        let m = [
            Marker {
                offset: at + 1,
                span: 5,
                col: 1,
            },
            Marker {
                offset: at + 2,
                span: 5,
                col: 2,
            },
        ];
        let out = interpret(
            &mut TestEnv,
            StreamKind::Page,
            0,
            s,
            fx("792"),
            Mat::IDENTITY,
            &m,
        );
        let cols: Vec<u16> = out
            .page
            .items
            .iter()
            .filter_map(|i| {
                if let Item::Glyph { col, .. } = i {
                    Some(*col)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(cols, vec![1, 2]);
        assert!(out.page.items.contains(&Item::Span(5)));
    }
}
