//! One page of XeTeX's output stream into a display-list page.
//!
//! `ship_out` writes each page as XDV (`xetex.web`'s own DVI code, extended
//! by XeTeX with `define_native_font`, `set_glyphs` and
//! `set_text_and_glyphs`); everything else a page holds arrives as
//! `\special`s in dvipdfmx's language (PLAN.md §3.2). This module reads a
//! page's bytes, from its `bop` to its `eop`, as dvipdfmx reads them, and
//! builds the display-list page (positioned glyphs, rules, paths, images,
//! forms, links, destinations) plus, in a [`Supplement`], what the PDF
//! needs and the display list cannot carry.
//!
//! **Coordinates.** A DVI position (h, v) is, in dvipdfmx's user space,
//! (h·k, −v·k) bp, k the size of a DVI unit (1/65781.76 bp times `\mag`
//! over 1000); the page's content starts with dvipdfmx's
//! `1 0 0 1 72 H−72 cm` (TeX's origin one inch from the top left). The
//! current transformation matrix (CTM) is changed by the specials that
//! write PDF operators (`pdf:code`, `pdf:btrans`, `x:scale`, ...), and
//! `pdf:bcontent` moves the origin of later text to the current point;
//! every glyph, rule and image is placed through them, as the PDF draws
//! it. Positions are exact decimals ([`Fx`], 10⁻¹² bp), rounded once to
//! scaled points for the display list (spec §4.2).

use super::doc::{
    Annot, Built, Col, ColorWrite, DevFont, DevGlyph, DevRule, Doc, Look, Paint, Phantom, Raw,
    Supplement, XtxRun,
};
use super::fonts::{
    FontDef, FontRef, Locate, NativeDef, TfmDef, VF_NESTING_MAX, XDV_FLAG_COLORED,
    XDV_FLAG_EMBOLDEN, XDV_FLAG_EXTEND, XDV_FLAG_SLANT, XDV_FLAG_VERTICAL,
};
use super::pdfobj::{Dict, Obj};
use super::vf::{is_warning_special, sqxfw, Cmd, Packet};
use flashtex_display_list::page::{
    flags, paint, Color, Dest, Item, Link, LinkKind, Page, Path, RuleKind, Seg, StreamKind, Stroke,
    NO_COLUMN,
};
use flashtex_engine::displaylist::fixed::{Fx, Mat, ONE};
use std::collections::HashMap;

/// What the page reader needs of the engine: a TFM font's character
/// dimensions (DVI font number `k`, character `c`): width, height, depth in
/// DVI units.
pub trait Metrics {
    fn tfm_char(&self, k: i32, c: u32) -> Option<(i32, i32, i32)>;

    /// The whole path of native font `k`'s file. XDV's `define_native_font`
    /// gives the path's length in one byte, as XeTeX's `makeFontDef` writes
    /// it, so a path of 256 bytes or more arrives cut (and xdvipdfmx then
    /// cannot open the font). The writer takes the engine's own path then.
    fn native_path(&self, _k: i32) -> Option<Vec<u8>> {
        None
    }
}

/// The parts of the line state PDF operators set.
pub mod line {
    use flashtex_display_list::page::Stroke;

    pub const WIDTH: u8 = 1;
    pub const CAP: u8 = 2;
    pub const JOIN: u8 = 4;
    pub const MITER: u8 = 8;
    pub const DASH: u8 = 16;
    pub const ALL: u8 = 31;

    /// The parts of `s` that are not a new page's.
    pub fn changed(s: &Stroke) -> u8 {
        let part = |changed: bool, bit: u8| if changed { bit } else { 0 };
        part(s.width != 1.0, WIDTH)
            | part(s.cap != 0, CAP)
            | part(s.join != 0, JOIN)
            | part(s.miter != 10.0, MITER)
            | part(!s.dash.is_empty(), DASH)
    }
}

/// The graphics state of the stream being built.
#[derive(Clone, Debug)]
pub struct GState {
    pub ctm: Mat,
    /// dvipdfmx's own CTM (pdf_dev's graphics state): only what specials
    /// tell it (`pdf:btrans`, `x:scale`, `x:rotate`, `pdf:bcontent`), not
    /// the `cm` operators of literal PDF code, which dvipdfmx writes without
    /// reading. Annotation rectangles go through it (`pdf_dev_set_rect`,
    /// spc_pdfm.c's `set_rect_for_annot`), so a link inside `\rotatebox`
    /// gets the rotated box's bounds and one inside a TikZ `cm` does not.
    pub dev_ctm: Mat,
    /// The rest of dvipdfmx's own graphics state that inline PostScript
    /// draws with (the path, the current point, the line state): what
    /// `ps:` specials did to it, not literal PDF code.
    pub dev_draw: super::mpost::Draw,
    pub fill: Col,
    pub stroke: Col,
    pub fill_alpha: f64,
    pub stroke_alpha: f64,
    pub line_width: f64,
    pub cap: u8,
    pub join: u8,
    pub miter: f64,
    pub dash: Vec<f64>,
    pub phase: f64,
    /// The parts of the line state the stream has set ([`line`]).
    pub line_set: u8,
    /// The text rendering mode PDF operators set outside a text object
    /// (`1 Tr`): dvipdfmx writes them as they are and its glyphs follow
    /// it, stroked when it says so.
    pub tr: u8,
    /// A fill or stroke colour the display list cannot express (a pattern,
    /// a separation) is in effect.
    pub odd_fill: bool,
    pub odd_stroke: bool,
    /// `cs` named a pattern space the display list carries: its base's
    /// components (0: coloured patterns), until a colour is set.
    pub pattern_space: Option<u8>,
    /// That `cs`'s operators, while no item has them yet.
    pub pattern_cs: Vec<u8>,
    /// The odd fill colour is a pattern the reader has been told
    /// (FILL_PATTERN, spec §4.11), which paths alone are filled with.
    pub pattern: bool,
    // What the display list's reader has been told; SAVE/RESTORE restore
    // these with the state (spec §4.3).
    pub told_fill: Col,
    pub told_stroke: Col,
    pub told_fill_alpha: f64,
    pub told_stroke_alpha: f64,
    pub told_tr: u8,
    /// The line state stroked glyphs use (spec §11.4), once told.
    pub told_line: Option<Stroke>,
    /// The line state told for included PDF pages (IMAGE_LINE_STATE) is not
    /// a new page's.
    pub told_image_line: bool,
    /// A soft mask (an ExtGState's `/SMask`) is in effect.
    pub soft_mask: bool,
}

impl GState {
    fn new(ctm: Mat) -> GState {
        GState {
            ctm,
            dev_ctm: ctm,
            dev_draw: super::mpost::Draw::default(),
            fill: Col::black(),
            stroke: Col::black(),
            fill_alpha: 1.0,
            stroke_alpha: 1.0,
            line_width: 1.0,
            cap: 0,
            join: 0,
            miter: 10.0,
            dash: Vec::new(),
            phase: 0.0,
            line_set: 0,
            tr: 0,
            odd_fill: false,
            odd_stroke: false,
            pattern_space: None,
            pattern_cs: Vec::new(),
            pattern: false,
            told_fill: Col::black(),
            told_stroke: Col::black(),
            told_fill_alpha: 1.0,
            told_stroke_alpha: 1.0,
            told_tr: 0,
            told_line: None,
            told_image_line: false,
            soft_mask: false,
        }
    }

    /// Whether something is painted here under an alpha other than 1.
    pub fn has_alpha(&self) -> bool {
        self.fill_alpha != 1.0 || self.stroke_alpha != 1.0
    }

    pub fn stroke_params(&self) -> Stroke {
        Stroke {
            width: self.line_width,
            cap: self.cap,
            join: self.join,
            miter: self.miter,
            dash: self.dash.clone(),
            phase: self.phase,
        }
    }
}

/// A page or form being built.
pub struct Stream {
    pub dl: Page,
    pub sup: Supplement,
    mats: HashMap<[u64; 6], u32>,
    pub gs: GState,
    pub stack: Vec<GState>,
    /// `pdf:bcontent`'s coordinate stack (dvipdfmx user space, bp).
    pub coords: Vec<(Fx, Fx)>,
    /// dvipdfmx's own graphics-state stack (`pdf_dev_gsave`), the
    /// [`GState::dev_ctm`] and [`GState::dev_draw`] of each: pushed by
    /// `pdf:bcontent`, `pdf:btrans`, `x:gsave` and PostScript's `gsave`,
    /// popped by their ends. A literal `q`/`Q` never
    /// touches it, so pgf's `pdf:bcontent` ... `q` ... `pdf:econtent`
    /// (whose `Q` ends the literal `q`) still ends the `bcontent`.
    pub dev_stack: Vec<(Mat, super::mpost::Draw)>,
    /// A page whose own `q` (`pdf_dev_bop`'s gsave) is still on dvipdfmx's
    /// stack: a `pdf_dev_grestore` with nothing else saved pops it, writing
    /// `Q`, and leaves the initial state's CTM, which has no page origin.
    pub bop_gs: bool,
    /// The box height in bp: page-space y is `height − Y` (spec §4.2).
    pub height: Fx,
    /// The glyph matrix the reader has (`u32::MAX`: none yet, spec §4.3).
    told_matrix: u32,
    /// The last glyph matrix given to `sync_glyph_matrix` (its bits) and
    /// the matrix number it gave: the same input gives the same number,
    /// as [`Stream::matrix`] never forgets one.
    glyph_matrix_memo: Option<([u64; 4], u32)>,
    /// The span the reader has (spec §4.3 `SPAN`; 0: none yet).
    told_span: u32,
    pub fonts: Vec<u16>,
    pub images: Vec<u32>,
    pub forms: Vec<u32>,
    /// The current path of literal PDF operators (user space).
    pub path: Vec<Seg>,
    pub pending_clip: Option<u8>,
    /// Forms: the name, and the user-space point the form's origin is at.
    pub form_name: Option<Vec<u8>>,
    pub form_origin: (Fx, Fx),
    /// A form: the colour stack's top when it began (fill, stroke).
    pub form_colors: (Vec<f64>, Vec<f64>),
    /// A form: dvipdfmx's reference point when it began
    /// (`pdf_doc_begin_grabbing`'s `ref_x`, `ref_y`: the current point
    /// less the coordinate stack's top, which is the page's `pdf:bcontent`
    /// for a form begun inside one), bp.
    pub form_ref: (f64, f64),
    /// A form's number in dvipdfmx's image cache.
    pub form_ximage: u32,
    /// The resources given to the stream after the first operator whose
    /// name it did not have yet ([`Builder::later_resources`]).
    pub later_resources: Option<Vec<Dict>>,
}

impl Stream {
    pub fn new(kind: StreamKind, index: u32, height: Fx, ctm: Mat) -> Stream {
        Stream {
            dl: Page::new(kind, index),
            sup: Supplement::default(),
            mats: HashMap::new(),
            gs: GState::new(ctm),
            stack: Vec::new(),
            coords: Vec::new(),
            dev_stack: Vec::new(),
            bop_gs: false,
            height,
            told_matrix: u32::MAX,
            glyph_matrix_memo: None,
            told_span: 0,
            fonts: Vec::new(),
            images: Vec::new(),
            forms: Vec::new(),
            path: Vec::new(),
            pending_clip: None,
            form_name: None,
            form_origin: (Fx::ZERO, Fx::ZERO),
            form_colors: (Vec::new(), Vec::new()),
            form_ref: (0.0, 0.0),
            form_ximage: 0,
            later_resources: None,
        }
    }

    /// The index of matrix `m` in MATRICES (0 for the identity).
    pub fn matrix(&mut self, m: [f64; 6]) -> u32 {
        if m == [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] {
            return 0;
        }
        let k = m.map(f64::to_bits);
        if let Some(&n) = self.mats.get(&k) {
            return n;
        }
        self.dl.matrices.push(m);
        let n = self.dl.matrices.len() as u32;
        self.mats.insert(k, n);
        n
    }

    pub fn push(&mut self, it: Item) {
        self.dl.items.push(it);
    }

    pub fn save(&mut self) {
        self.stack.push(self.gs.clone());
        self.push(Item::Save);
    }

    /// dvipdfmx's `pdf_dev_gsave` with the stream's `q`.
    pub fn dev_save(&mut self) {
        self.dev_stack
            .push((self.gs.dev_ctm, self.gs.dev_draw.clone()));
        self.save();
    }

    /// dvipdfmx's `pdf_dev_grestore` with the stream's `Q`: its own CTM is
    /// the one of its last gsave, whatever literal `q`/`Q` came between.
    /// With nothing saved on a page, it pops the page's own gsave
    /// ([`Stream::bop_gs`]); with that gone too it warns and keeps its
    /// state, writing nothing.
    pub fn dev_restore(&mut self) -> bool {
        let dev = match self.dev_stack.pop() {
            Some(d) => d,
            None if self.bop_gs => {
                self.bop_gs = false;
                (Mat::IDENTITY, super::mpost::Draw::default())
            }
            None if self.dl.kind == StreamKind::Page => return false,
            None => {
                // (a form: as before)
                return self.restore();
            }
        };
        let ok = self.restore();
        self.gs.dev_ctm = dev.0;
        self.gs.dev_draw = dev.1;
        ok
    }

    /// A literal `Q`: the stream's state is restored; dvipdfmx's own is
    /// not (it writes literal PDF code without reading it).
    pub fn literal_restore(&mut self) -> bool {
        let (m, d) = (self.gs.dev_ctm, self.gs.dev_draw.clone());
        let ok = self.restore();
        self.gs.dev_ctm = m;
        self.gs.dev_draw = d;
        ok
    }

    /// The parts of the line state in effect that are not a new page's: as
    /// PDF operators set it, or as stroked glyphs left it.
    fn line_changed(&self) -> u8 {
        let glyphs = self.gs.told_line.as_ref();
        line::changed(&self.gs.stroke_params()) | glyphs.map_or(0, line::changed)
    }

    /// `Q`: false (and nothing done) when there is nothing to restore.
    pub fn restore(&mut self) -> bool {
        match self.stack.pop() {
            Some(g) => {
                self.gs = g;
                // PDF readers forget a clip no path operator has ended yet
                self.pending_clip = None;
                self.push(Item::Restore);
                true
            }
            None => false,
        }
    }

    /// Mark the stream incomplete with `what` (spec §4.7) and put an
    /// UNSUPPORTED item here, whose supplement entry is `raw`.
    pub fn unsupported(&mut self, what: String, raw: Option<Raw>) {
        self.dl.flags |= flags::INCOMPLETE;
        let n = self.dl.unsupported.len() as u32;
        self.dl.unsupported.push(what);
        self.sup.raw.push(raw);
        self.push(Item::Unsupported(n));
    }

    /// Tell the reader the fill colour and alpha `fill`/`alpha` (those of
    /// the state unless given) before something is painted with them.
    pub fn sync_fill(&mut self, fill: Option<&Col>, alpha: Option<f64>) {
        // a pattern or separation colour set by PDF operators is in effect:
        // what the operators set is drawn with, as in dvipdfmx (which writes
        // a colour only at a colour special)
        let keep = fill.is_none() && self.gs.odd_fill;
        if keep && self.gs.pattern {
            // (said once: the page is drawn from the PDF from here on)
            self.gs.pattern = false;
            self.unsupported("a glyph or rule filled with a pattern".into(), None);
        }
        let want = fill.cloned().unwrap_or_else(|| self.gs.fill.clone());
        if !keep && want != self.gs.told_fill {
            self.push(Item::FillColor(Color(want.0.clone())));
            self.gs.told_fill = want;
        }
        let a = alpha.unwrap_or(self.gs.fill_alpha);
        if a != self.gs.told_fill_alpha {
            self.push(Item::FillAlpha(a));
            self.gs.told_fill_alpha = a;
        }
    }

    /// Tell the reader the constant alphas of the state before an image
    /// or a form is drawn: `Do` paints under the graphics state's `ca`
    /// (an image, and a form's fills) and `CA` (a form's strokes), as
    /// xdvipdfmx's stream has them where pgf's `/pgf@ca.4 gs` set them.
    pub fn sync_alpha(&mut self, stroke: bool) {
        if self.gs.fill_alpha != self.gs.told_fill_alpha {
            self.push(Item::FillAlpha(self.gs.fill_alpha));
            self.gs.told_fill_alpha = self.gs.fill_alpha;
        }
        if stroke && self.gs.stroke_alpha != self.gs.told_stroke_alpha {
            self.push(Item::StrokeAlpha(self.gs.stroke_alpha));
            self.gs.told_stroke_alpha = self.gs.stroke_alpha;
        }
    }

    /// Before an included PDF page: it is a form, which starts from the
    /// state it is drawn in (IMAGE_STATE, spec §5.2). The colours and the
    /// text render mode are what the items told (the PDF is written from
    /// them); the line state is told here.
    pub fn sync_image_state(&mut self) {
        let pen = self.gs.stroke_params();
        let line = line::changed(&pen) != 0;
        if line || self.gs.told_image_line {
            self.push(Item::ImageLineState(Box::new(pen)));
            self.gs.told_image_line = line;
        }
        let g = &self.gs;
        let black = Col::black();
        let colors = g.told_fill != black || g.told_stroke != black;
        if line || colors || g.told_tr != 0 || g.has_alpha() {
            self.dl.flags |= flags::IMAGE_STATE;
        }
    }

    /// The stroke colour `c` in place of the graphics state's (a coloured
    /// font's run).
    pub fn sync_stroke_color(&mut self, c: &Col) {
        if *c != self.gs.told_stroke {
            self.push(Item::StrokeColor(Color(c.0.clone())));
            self.gs.told_stroke = c.clone();
        }
    }

    pub fn sync_stroke(&mut self) {
        if !self.gs.odd_stroke && self.gs.stroke != self.gs.told_stroke {
            self.push(Item::StrokeColor(Color(self.gs.stroke.0.clone())));
            self.gs.told_stroke = self.gs.stroke.clone();
        }
        if self.gs.stroke_alpha != self.gs.told_stroke_alpha {
            self.push(Item::StrokeAlpha(self.gs.stroke_alpha));
            self.gs.told_stroke_alpha = self.gs.stroke_alpha;
        }
    }

    /// Tell the reader the fill and stroke colours `f` and `s` now, as
    /// the writer takes them from a colour write or a page's start.
    fn tell_colors(&mut self, f: Col, s: Col) {
        if f != self.gs.told_fill {
            self.push(Item::FillColor(Color(f.0.clone())));
            self.gs.told_fill = f;
        }
        if s != self.gs.told_stroke {
            self.push(Item::StrokeColor(Color(s.0.clone())));
            self.gs.told_stroke = s;
        }
    }

    fn sync_text_render(&mut self, mode: u8) {
        if mode != self.gs.told_tr {
            self.push(Item::TextRender(mode));
            self.gs.told_tr = mode;
        }
    }

    /// Tell the reader how glyphs are painted: xdvipdfmx's `2 Tr` with
    /// the width of `bold` (an `embolden` font), else the mode PDF
    /// operators set; a mode that strokes (1, 2, 5, 6) brings the stroke
    /// colour and the line state, in stream space (spec §11.4). A coloured
    /// font's run strokes in its `color`, which `do_glyphs` pushes as the
    /// stroke colour too.
    pub fn sync_glyph_paint(&mut self, bold: Option<&Stroke>, color: Option<&Col>) {
        let mode = if bold.is_some() {
            // dvipdfmx ends its fake-bold `2 Tr` with `0 Tr`, at the next
            // font that is not bold and at `ET` (`dev_set_font`,
            // `pdf_dev_graphics_mode`): a mode PDF operators set before is
            // gone from then on, until a `Q` restores it
            self.gs.tr = 0;
            2
        } else {
            self.gs.tr
        };
        if matches!(mode, 1 | 2 | 5 | 6) {
            match color {
                Some(c) => self.sync_stroke_color(c),
                None => self.sync_stroke(),
            }
            let st = match bold {
                Some(st) => st.clone(),
                None => {
                    self.sup.line_reads |= line::ALL & !self.gs.line_set;
                    let [a, b, _, _, _, _] = self.gs.ctm.to_f64();
                    let k = (a * a + b * b).sqrt();
                    let mut st = self.gs.stroke_params();
                    st.width *= k;
                    st.dash.iter_mut().for_each(|d| *d *= k);
                    st.phase *= k;
                    st
                }
            };
            if self.gs.told_line.as_ref() != Some(&st) {
                self.push(Item::LineState(Box::new(st.clone())));
                self.gs.told_line = Some(st);
            }
        }
        self.sync_text_render(mode);
    }

    /// The source map: what follows is at `span` (spec §4.3 `SPAN`).
    fn sync_span(&mut self, span: u32) {
        if span != 0 && span != self.told_span {
            self.push(Item::Span(span));
            self.told_span = span;
        }
    }

    fn sync_glyph_matrix(&mut self, m: [f64; 4]) {
        // The text matrix as the PDF writer writes it (six decimals, `Tf`
        // size or `Tm`, src/out/pdf.rs), so that the preview draws each glyph
        // at the PDF's very size: 14.346195662749 against the PDF's
        // 14.346196 changed single pixels of section headings.
        let bits = m.map(f64::to_bits);
        let n = match self.glyph_matrix_memo {
            Some((b, n)) if b == bits => n,
            _ => {
                let m = m.map(|v| super::num::round_num(v, 6));
                let n = self.matrix([m[0], m[1], m[2], m[3], 0.0, 0.0]);
                self.glyph_matrix_memo = Some((bits, n));
                n
            }
        };
        if n != self.told_matrix {
            self.push(Item::Matrix(n));
            self.told_matrix = n;
        }
    }

    /// Stream space (bp, y up) to page space (sp, y down): spec §4.2.
    pub fn to_page(&self, x: Fx, y: Fx) -> (i32, i32) {
        (clamp_i32(x.to_sp()), clamp_i32((self.height - y).to_sp()))
    }

    fn use_font(&mut self, id: u16) {
        if !self.fonts.contains(&id) {
            self.fonts.push(id);
        }
    }

    pub fn use_image(&mut self, id: u32) {
        if !self.images.contains(&id) {
            self.images.push(id);
        }
    }

    pub fn use_form(&mut self, id: u32) {
        if !self.forms.contains(&id) {
            self.forms.push(id);
        }
    }

    /// The reader cannot draw this stream as the PDF does, for `what` (said
    /// once, with no item: the items are those the PDF writer counts).
    fn not_drawn(&mut self, what: &str) {
        self.dl.flags |= flags::INCOMPLETE;
        if !self.dl.unsupported.iter().any(|u| u == what) {
            self.dl.unsupported.push(what.into());
            self.sup.raw.push(None);
        }
    }

    /// `doc_fill_page_background`: at the page's end, the background
    /// colour (if any) fills the page's box under everything else. The
    /// display list draws it after the page's opening `SAVE`, in a state
    /// of its own; the PDF writer writes it as dvipdfmx does, in a content
    /// stream before the page's (see [`Supplement::background`]).
    pub fn fill_background(&mut self, bg: Option<Paint>) {
        let Some(bg) = bg else {
            return;
        };
        let mut at = None;
        if let Paint::Device(c) | Paint::Typed(c) = &bg {
            // (the display list's colour, rounded as dvipdfmx writes it)
            let c = dpx_rounded(Col(c.clone())).0;
            let [x0, y0, x1, y1] = self.dl.pdf_box;
            self.dl.paths.push(Path {
                paint: paint::FILL,
                matrix: 0,
                stroke: None,
                segs: rect_segs(x0, y0, x1 - x0, y1 - y0),
            });
            let n = self.dl.paths.len() as u32 - 1;
            let items = [
                Item::Save,
                Item::FillColor(Color(c)),
                Item::Path(n),
                Item::Restore,
            ];
            let i = 1.min(self.dl.items.len());
            let k = items.len();
            self.dl.items.splice(i..i, items);
            // what is noted by item index moves with the items
            self.sup.shift_items(i, k);
            at = Some(i);
        } else {
            self.not_drawn("a page background in a spot colour");
        }
        self.sup.background = Some((bg, at));
    }

    pub fn finish(mut self) -> Built {
        // (kept to the document's end: no spare room)
        self.dl.items.shrink_to_fit();
        self.sup.glyphs.shrink_to_fit();
        Built {
            dl: self.dl,
            sup: self.sup,
            fonts: self.fonts,
            images: self.images,
            forms: self.forms,
            frame: std::sync::OnceLock::new(),
            geometry: std::sync::OnceLock::new(),
            digest: std::sync::OnceLock::new(),
            forms_at: 0,
            replay: None,
            pdf: Default::default(),
            glyph_use: Default::default(),
        }
    }
}

fn clamp_i32(v: i64) -> i32 {
    v.clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

/// The DVI registers.
#[derive(Clone, Copy, Debug, Default)]
pub struct Regs {
    pub h: i32,
    pub v: i32,
    pub w: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// The builder of one page.
pub struct Builder<'a, M: Metrics> {
    pub doc: &'a mut Doc,
    pub metrics: &'a M,
    /// `\mag`. xdvipdfmx reads DVI positions without it (dvi.c's
    /// `dvi2pts` is num/den alone) and magnifies the whole page instead:
    /// `pdf_doc_begin_page(dvi_tell_mag(), ...)` starts its content with
    /// `q m 0 0 m 72 H-72 cm` (TeX Live 2026 at `\mag=2000`: `q 2 0 0 2 72
    /// 326.506 cm`), so glyphs, rules, images, forms and literal PDF code
    /// all scale with it. `pdf:pagesize` lengths are magnified too, and
    /// an annotation's `width`/`height`/`depth` once more on top.
    pub mag: i32,
    /// The page's XDV commands, and where the one after the command being
    /// carried out starts ([`Builder::later_resources`]).
    pub(super) bytes: &'a [u8],
    pub(super) next: usize,
    /// What the rest of the page puts in dictionaries given by name
    /// ([`Builder::read_later_puts`]).
    pub(super) later_puts: Option<HashMap<Vec<u8>, Dict>>,
    pub r: Regs,
    pub stack: Vec<Regs>,
    pub font: Option<FontRef>,
    /// Inside a virtual font's character: how deep the stack was where the
    /// outermost one began (dvi.c's `marked_depth`, which a packet's pushes
    /// and pops do not move), and how many are being run, each for the one
    /// before (`num_saved_fonts`).
    vf_depth: Option<usize>,
    vf_nest: usize,
    /// The page at the bottom, a form being defined (`pdf:bxobj`) above.
    pub streams: Vec<Stream>,
    /// 1-based page number.
    pub page_no: u32,
    pub page_width: Fx,
    pub page_height: Fx,
    /// The source map's markers of this page (`crate::dlsource`): from
    /// byte offset `.0` of the page on, what is drawn is at span `.1`,
    /// column `.2`; the next one to take, and the position now.
    marks: Vec<(u32, u32, u16)>,
    mark_next: usize,
    here: (u32, u16),
    /// The columns of the next glyph string's glyphs, when its marker
    /// gave each its own (`crate::dlsource::NEXT_GLYPH`), else empty.
    here_glyphs: Vec<u16>,
    /// The page's own CTM (dvipdfmx's origin), and whether a special came
    /// since the last glyph (see [`DevGlyph`]).
    page_ctm: Mat,
    after_special: bool,
    /// dvipdfmx has a current font (`text_state.font_id`): a glyph was
    /// set since the page began, the last rule and (with `after_special`)
    /// the last special, each of which ends the text object.
    dpx_text_font: bool,
    /// A `pop` came with no current font since the glyph before (see
    /// [`DevGlyph::angle_reset`]).
    angle_reset: bool,
    /// The page content the special being carried out writes, as
    /// dvipdfmx writes it (`Some` while one runs on a page at `\mag`
    /// 1000, see [`super::doc::DpxOut`]), and whether it wrote any.
    pub dpx_buf: Option<Vec<u8>>,
    /// The special resets dvipdfmx's fonts after its bytes.
    pub dpx_reset_fonts: bool,
    /// The colour writes before the special's bytes, where the special
    /// wrote some itself before them (a MetaPost picture's load,
    /// `pdf_doc_end_grabbing`); else those before the special.
    pub dpx_cw: Option<usize>,
    /// The DVI command after the special being carried out is a `pst:`
    /// special (spc_dvips.c's `check_next_obj`).
    pub next_pst: bool,
}

/// spc_dvips.c's `check_next_obj`: `b` starts with a special whose bytes
/// start with `pst:` (an `xxx1` of fewer than 5 bytes is not one).
fn next_is_pst(b: &[u8]) -> bool {
    let at = match b.first() {
        Some(239) if b.get(1).is_some_and(|&n| n >= 5) => 2,
        Some(240) => 3,
        Some(241) => 4,
        Some(242) => 5,
        _ => return false,
    };
    b.get(at..at + 4) == Some(b"pst:")
}

/// dvipdfmx's default page origin: one inch from the left and from the
/// top (its `-x 1in -y 1in`).
pub const ORIGIN: i128 = 72 * ONE;

impl<'a, M: Metrics> Builder<'a, M> {
    /// Build page `page_no` (1-based) from its bytes, `bop` to `eop`.
    pub fn page(
        doc: &'a mut Doc,
        metrics: &'a M,
        mag: i32,
        page_no: u32,
        bytes: &'a [u8],
    ) -> Result<Built, String> {
        Self::page_marked(doc, metrics, mag, page_no, bytes, Vec::new())
    }

    /// [`Builder::page`] with the source map's markers of the page.
    pub fn page_marked(
        doc: &'a mut Doc,
        metrics: &'a M,
        mag: i32,
        page_no: u32,
        bytes: &'a [u8],
        marks: Vec<(u32, u32, u16)>,
    ) -> Result<Built, String> {
        let mag = if mag > 0 { mag } else { 1000 };
        let (w, h) = page_size(doc, bytes, page_no, mag);
        if page_no == 1 {
            let (flags, grow, version) = first_page_config(bytes);
            doc.check_gotos = flags & 0x10 == 0;
            doc.annot_grow = grow;
            doc.ask_version(version);
        }
        let mut b = Builder {
            doc,
            metrics,
            mag,
            bytes,
            next: 0,
            later_puts: None,
            r: Regs::default(),
            stack: Vec::new(),
            font: None,
            vf_depth: None,
            vf_nest: 0,
            streams: Vec::new(),
            page_no,
            page_width: w,
            page_height: h,
            marks,
            mark_next: 0,
            here: (0, NO_COLUMN),
            here_glyphs: Vec::new(),
            page_ctm: Mat::IDENTITY,
            after_special: false,
            dpx_text_font: false,
            angle_reset: false,
            dpx_buf: None,
            dpx_reset_fonts: false,
            dpx_cw: None,
            next_pst: false,
        };
        // dvipdfmx's MediaBox is the size to 0.01 bp; its content starts
        // with `q 1 0 0 1 72 H-72 cm`, H the size itself (measured).
        let (bw, bh) = (round_to(w, 2), round_to(h, 2));
        let mut page = Stream::new(StreamKind::Page, page_no - 1, bh, Mat::IDENTITY);
        page.coords = b.doc.coords.clone();
        page.save();
        page.bop_gs = true;
        let m = fx(mag as f64 / 1000.0);
        page.gs.ctm = Mat([m, Fx::ZERO, Fx::ZERO, m, Fx(ORIGIN), h - Fx(ORIGIN)]);
        page.gs.dev_ctm = page.gs.ctm;
        b.page_ctm = page.gs.ctm;
        if b.mag == 1000 {
            page.sup.origin = Some((72.0, (h - Fx(ORIGIN)).to_f64()));
            let (f, s) = b
                .doc
                .color_current()
                .unwrap_or((Col::black(), Col::black()));
            page.sup.bop_colors = Some((dpx_rounded(f).0, dpx_rounded(s).0));
        }
        page.dl.pdf_box = [0.0, 0.0, bw.to_f64(), bh.to_f64()];
        page.sup.media = [0.0, 0.0, w.to_f64(), h.to_f64()];
        page.dl.width = clamp_i32(w.to_sp());
        page.dl.height = clamp_i32(h.to_sp());
        b.streams.push(page);
        // The colour in effect (dvipdfmx's colour stack lasts across pages).
        let start = b.doc.color_current();
        b.cur().sup.start_colors = Some(start.clone().unwrap_or((Col::black(), Col::black())));
        if let Some((f, s)) = start {
            b.set_colors(Some(f), Some(s));
        }
        b.note_spot();
        // The writer starts a \mag 1000 page in the colour stack's top
        // (`pdf_dev_bop`, pdf.rs): so is the reader told.
        let cur = b.cur();
        if let Some((f, s)) = cur.sup.bop_colors.clone() {
            cur.tell_colors(Col(f), Col(s));
        }
        b.doc.pst.begin_page();
        b.doc.tpic.begin_page();
        b.run(bytes)?;
        b.doc.pst.end_page();
        // An annotation still open at the end of the page breaks here and
        // continues on the next page.
        b.break_annot();
        // A form left open by a page's end is closed with it.
        while b.streams.len() > 1 {
            b.doc.diag("pdf:bxobj without pdf:exobj on the page".into());
            b.end_form(None);
        }
        let mut page = b.streams.pop().expect("the page");
        b.doc.coords = std::mem::take(&mut page.coords);
        // pdf_doc_end_page: the background in effect, under the page
        page.fill_background(b.doc.bgcolor.clone());
        let open_saves = page.stack.len();
        let mut built = page.finish();
        built.sup.open_saves = open_saves;
        // `pdf_doc_finish_page`: the page keeps the bop and eop of now
        built.sup.bop = b.doc.bop.clone();
        built.sup.eop = b.doc.eop.clone();
        Ok(built)
    }

    /// For a glyph at DVI position (h, v): dvipdfmx's position (less
    /// `pdf:bcontent`'s origin) and its CTM relative to its origin, on a
    /// page at `\mag` 1000.
    fn dev_place(&self, h: i32, v: i32) -> (i32, i32, Option<[f64; 6]>) {
        let s = self.cur_ref();
        let d = super::pdfdev::dvi2pts();
        let (cx, cy) = match s.coords.last() {
            Some(&(x, y)) => (
                (x.to_f64() / d).round() as i32,
                (y.to_f64() / d).round() as i32,
            ),
            None => (0, 0),
        };
        let (xpos, ypos) = (h.wrapping_sub(cx), v.wrapping_neg().wrapping_sub(cy));
        if self.streams.len() != 1 || self.mag != 1000 {
            return (xpos, ypos, None);
        }
        let [a, b, c, dd, e, f] = s.gs.ctm.0;
        let [_, _, _, _, pe, pf] = self.page_ctm.0;
        let m = [
            a.to_f64(),
            b.to_f64(),
            c.to_f64(),
            dd.to_f64(),
            (e - pe).to_f64(),
            (f - pf).to_f64(),
        ];
        (xpos, ypos, Some(m))
    }

    pub fn cur(&mut self) -> &mut Stream {
        self.streams.last_mut().expect("a stream")
    }

    pub fn cur_ref(&self) -> &Stream {
        self.streams.last().expect("a stream")
    }

    /// DVI units to bp (exact to 10⁻¹² bp), unmagnified: the page's CTM
    /// carries `\mag` ([`Builder::mag`]).
    pub fn dvi_to_bp(&self, d: i32) -> Fx {
        dvi_to_bp(d, 1000)
    }

    /// The current point in dvipdfmx's user space (bp, relative to the
    /// page's origin, before any `pdf:bcontent`).
    pub fn user_point(&self) -> (Fx, Fx) {
        (self.dvi_to_bp(self.r.h), -self.dvi_to_bp(self.r.v))
    }

    /// The top of `pdf:bcontent`'s coordinate stack (0, 0 if empty), or a
    /// form's origin.
    pub fn coord_top(&self) -> (Fx, Fx) {
        let s = self.cur_ref();
        s.coords.last().copied().unwrap_or(s.form_origin)
    }

    /// User-space point (x, y) as the current CTM's input: relative to the
    /// coordinate stack's top.
    pub fn rel(&self, x: Fx, y: Fx) -> (Fx, Fx) {
        let (tx, ty) = self.coord_top();
        (x - tx, y - ty)
    }

    /// User-space point (x, y) as dvipdfmx's own CTM takes it: less
    /// `pdf:bcontent`'s origin (dvi.c's `compensation`), but not a form's
    /// reference point, which dvipdfmx puts in the form's `/Matrix`.
    pub fn dev_rel(&self, x: Fx, y: Fx) -> (Fx, Fx) {
        let (tx, ty) = self
            .cur_ref()
            .coords
            .last()
            .copied()
            .unwrap_or((Fx::ZERO, Fx::ZERO));
        (x - tx, y - ty)
    }

    /// The current point in stream space.
    pub fn stream_point(&self) -> (Fx, Fx) {
        let (x, y) = self.user_point();
        let (x, y) = self.rel(x, y);
        self.cur_ref().gs.ctm.apply(x, y)
    }

    // ---- the XDV stream ---------------------------------------------------

    fn run(&mut self, b: &[u8]) -> Result<(), String> {
        let mut i = 0usize;
        let rd = |i: &mut usize, n: usize| -> Result<u32, String> {
            let s = b.get(*i..*i + n).ok_or("XDV page truncated")?;
            *i += n;
            Ok(s.iter().fold(0u32, |a, &c| (a << 8) | c as u32))
        };
        let rds = |i: &mut usize, n: usize| -> Result<i32, String> {
            let s = b.get(*i..*i + n).ok_or("XDV page truncated")?;
            *i += n;
            let mut v: i32 = if s[0] & 0x80 != 0 { -1 } else { 0 };
            for &c in s {
                v = (v << 8) | c as i32;
            }
            Ok(v)
        };
        while i < b.len() {
            while self.mark_next < self.marks.len() && self.marks[self.mark_next].0 as usize <= i {
                let m = self.marks[self.mark_next];
                if m.1 & crate::dlsource::NEXT_GLYPH != 0 {
                    if self.here_glyphs.is_empty() {
                        self.here_glyphs.push(self.here.1);
                    }
                    self.here_glyphs.push(m.2);
                } else {
                    self.here = (m.1, m.2);
                    self.here_glyphs.clear();
                }
                self.mark_next += 1;
            }
            let op = b[i];
            i += 1;
            match op {
                0..=127 => self.set_char(op as u32, true),
                128..=131 => {
                    let c = rd(&mut i, (op - 127) as usize)?;
                    self.set_char(c, true);
                }
                132 | 137 => {
                    let a = rds(&mut i, 4)?;
                    let w = rds(&mut i, 4)?;
                    self.rule(a, w);
                    if op == 132 {
                        // dvi.c's `do_setrule`: `dvi_right(width)`
                        self.right(w);
                    }
                }
                133..=136 => {
                    let c = rd(&mut i, (op - 132) as usize)?;
                    self.set_char(c, false);
                }
                138 => {}
                139 => {
                    i += 44; // c0..c9, p
                    self.r = Regs::default();
                    self.stack.clear();
                    self.font = None;
                }
                140 => return Ok(()),
                141 => self.stack.push(self.r),
                142 => {
                    if let Some(r) = self.stack.pop() {
                        self.r = r;
                    }
                    self.set_dirmode();
                    self.after_pop();
                }
                143..=146 => {
                    let d = rds(&mut i, (op - 142) as usize)?;
                    self.right(d);
                }
                147 => self.right(self.r.w),
                148..=151 => {
                    self.r.w = rds(&mut i, (op - 147) as usize)?;
                    self.right(self.r.w);
                }
                152 => self.right(self.r.x),
                153..=156 => {
                    self.r.x = rds(&mut i, (op - 152) as usize)?;
                    self.right(self.r.x);
                }
                157..=160 => {
                    let d = rds(&mut i, (op - 156) as usize)?;
                    self.r.v = self.r.v.wrapping_add(d);
                }
                161 => self.r.v = self.r.v.wrapping_add(self.r.y),
                162..=165 => {
                    self.r.y = rds(&mut i, (op - 161) as usize)?;
                    self.r.v = self.r.v.wrapping_add(self.r.y);
                }
                166 => self.r.v = self.r.v.wrapping_add(self.r.z),
                167..=170 => {
                    self.r.z = rds(&mut i, (op - 166) as usize)?;
                    self.r.v = self.r.v.wrapping_add(self.r.z);
                }
                171..=238 => {
                    let k = if op <= 234 {
                        (op - 171) as i32
                    } else {
                        rd(&mut i, (op - 234) as usize)? as i32
                    };
                    self.select_font(k);
                }
                239..=242 => {
                    let k = rd(&mut i, (op - 238) as usize)? as usize;
                    let s = b.get(i..i + k).ok_or("XDV special truncated")?;
                    i += k;
                    self.after_special = true;
                    self.next = i;
                    self.next_pst = next_is_pst(&b[i..]);
                    self.special(s);
                    self.next_pst = false;
                }
                243..=246 => {
                    let k = rd(&mut i, (op - 242) as usize)? as i32;
                    let checksum = rd(&mut i, 4)?;
                    let size = rds(&mut i, 4)?;
                    let dsize = rds(&mut i, 4)?;
                    let a = rd(&mut i, 1)? as usize;
                    let l = rd(&mut i, 1)? as usize;
                    let n = b.get(i..i + a + l).ok_or("XDV fnt_def truncated")?;
                    i += a + l;
                    self.doc.fonts.define(
                        k,
                        FontDef::Tfm(TfmDef {
                            checksum,
                            size,
                            dsize,
                            name: n[a..].to_vec(),
                        }),
                    );
                }
                247 => {
                    // pre: i[1] num[4] den[4] mag[4] k[1] x[k]
                    i += 13;
                    let k = rd(&mut i, 1)? as usize;
                    i += k;
                }
                252 => {
                    let k = rd(&mut i, 4)? as i32;
                    let size = rds(&mut i, 4)?;
                    let fl = rd(&mut i, 2)? as u16;
                    let l = rd(&mut i, 1)? as usize;
                    let path = b
                        .get(i..i + l)
                        .ok_or("XDV define_native_font truncated")?
                        .to_vec();
                    i += l;
                    // a path the one-byte length cut (Metrics::native_path)
                    let path = match self.metrics.native_path(k) {
                        Some(full) if full.len() > 255 => full,
                        _ => path,
                    };
                    let index = rd(&mut i, 4)?;
                    let rgba = if fl & XDV_FLAG_COLORED != 0 {
                        Some(rd(&mut i, 4)?)
                    } else {
                        None
                    };
                    let extend = if fl & XDV_FLAG_EXTEND != 0 {
                        Some(rds(&mut i, 4)?)
                    } else {
                        None
                    };
                    let slant = if fl & XDV_FLAG_SLANT != 0 {
                        Some(rds(&mut i, 4)?)
                    } else {
                        None
                    };
                    let embolden = if fl & XDV_FLAG_EMBOLDEN != 0 {
                        Some(rds(&mut i, 4)?)
                    } else {
                        None
                    };
                    self.doc.fonts.define(
                        k,
                        FontDef::Native(NativeDef {
                            path,
                            index,
                            size,
                            flags: fl,
                            rgba,
                            extend,
                            slant,
                            embolden,
                        }),
                    );
                }
                253 | 254 => {
                    let mut text = Vec::new();
                    if op == 254 {
                        for _ in 0..rd(&mut i, 2)? {
                            text.push(rd(&mut i, 2)? as u16);
                        }
                    }
                    let w = rds(&mut i, 4)?;
                    let n = rd(&mut i, 2)? as usize;
                    let mut xy = Vec::with_capacity(n);
                    for _ in 0..n {
                        let x = rds(&mut i, 4)?;
                        let y = rds(&mut i, 4)?;
                        xy.push((x, y));
                    }
                    let mut gids = Vec::with_capacity(n);
                    for _ in 0..n {
                        gids.push(rd(&mut i, 2)? as u16);
                    }
                    // `pdf_dev_begin_actualtext` and its end leave the
                    // text object
                    if op == 254 {
                        self.after_special = true;
                        self.write_bytes(begin_actualtext(&text));
                    }
                    self.set_glyphs(&xy, &gids);
                    if op == 254 {
                        self.after_special = true;
                        self.write_bytes(b" EMC".to_vec());
                    }
                    // dvi.c's `do_glyphs`: `dvi_right(width)`
                    self.right(w);
                }
                248 => return Ok(()), // post: past the last page
                _ => return Err(format!("XDV opcode {op} in a page")),
            }
        }
        Ok(())
    }

    /// `bytes` in the page's content here, outside a text object. (Lost at
    /// another `\mag` than 1000, and in a form.)
    fn write_bytes(&mut self, bytes: Vec<u8>) {
        if self.mag != 1000 {
            return;
        }
        let s = self.cur();
        let at = s.dl.items.len();
        let cw = s.sup.color_writes.len();
        s.sup.dpx.push(super::doc::DpxOut {
            start: at,
            end: at,
            cw,
            bytes,
            reset_fonts: false,
        });
    }

    // ---- glyphs and rules -------------------------------------------------

    /// The glyph matrix for a font of `size` bp with `extend` and `slant`,
    /// under the current CTM: `[size·e 0 size·s size] × CTM` (linear part).
    fn glyph_matrix(&self, size: Fx, extend: f64, slant: f64) -> [f64; 4] {
        let s = size.to_f64();
        let (a, c, d) = (s * extend, s * slant, s);
        let [ma, mb, mc, md, _, _] = self.cur_ref().gs.ctm.to_f64();
        [a * ma, a * mb, c * ma + d * mc, c * mb + d * md]
    }

    /// The glyph matrix of a vertical font (`TEXT_WMODE_VH`'s text matrix,
    /// `dev_set_text_matrix`): `size·[slant 1 -extend 0] × CTM` (linear
    /// part), the glyph turned a quarter to the left.
    fn glyph_matrix_v(&self, size: Fx, extend: f64, slant: f64) -> [f64; 4] {
        let s = size.to_f64();
        let (a, b, c) = (s * slant, s, -s * extend);
        let [ma, mb, mc, md, _, _] = self.cur_ref().gs.ctm.to_f64();
        [a * ma + b * mc, a * mb + b * md, c * ma, c * mb]
    }

    /// dvi.c's `dvi_set` (`advance`) and `dvi_put`: character `c` of the
    /// current font, which is a font program's glyph or a virtual font's
    /// packet.
    ///
    /// The width it advances by is xdvipdfmx's for every character, of a
    /// font of the XDV stream (virtual or not) as of a font a VF file
    /// names: `sqxfw(size, fix word)` of its TFM file (`dvi_set`), which
    /// can differ from the engine's width, TeX's arithmetic, by 1 sp; the
    /// stream's positions then drift from TeX's as xdvipdfmx's do. A font
    /// of the XDV stream keeps the engine's dimensions otherwise.
    fn set_char(&mut self, c: u32, advance: bool) {
        let Some(k) = self.font else {
            if self.vf_nest > 0 {
                // a packet's character with no font: the VF file defines
                // none (fatal in dvi.c)
                self.doc.errors.push("No font selected!".into());
            }
            return;
        };
        // what is needed of the font, without a copy of its names
        let Some(l) = self.doc.fonts.font(k) else {
            return;
        };
        let FontDef::Tfm(t) = &l.def else {
            // a native font's characters come as glyphs
            return;
        };
        let (tsize, res, vf) = (t.size, l.res, l.vf);
        let problem = l.problem.clone();
        let dims = match (k, &l.tfm) {
            (FontRef::Dvi(k), _) => Ok(self.metrics.tfm_char(k, c)),
            // a virtual font's own font: its TFM file's fix words at its
            // size, `sqxfw(font->size, tfm_get_fw_width(...))`
            (FontRef::Located(_), Some(m)) => {
                let ch = c as i32;
                match (m.fw_width(ch), m.fw_height(ch), m.fw_depth(ch)) {
                    (Some(w), Some(h), Some(d)) => {
                        Ok(Some((sqxfw(tsize, w), sqxfw(tsize, h), sqxfw(tsize, d))))
                    }
                    // below the TFM file's first character (fatal in tfm.c)
                    _ => Err(format!("Invalid char: {ch}")),
                }
            }
            // (a font with a `problem`: no TFM file)
            (FontRef::Located(_), None) => Ok(None),
        };
        let (wd, ht, dp) = match dims {
            Ok(d) => d.unwrap_or((0, 0, 0)),
            Err(e) => {
                self.doc.errors.push(e);
                return;
            }
        };
        // dvi_set's width, which moves dvipdfmx's h: the TFM's fix_word
        // scaled by `sqxfw`, which can differ from TeX's scaling by a unit
        let dw = match (k, &l.tfm) {
            (FontRef::Dvi(_), Some(m)) => m.fw_width(c as i32).map_or(wd, |w| sqxfw(tsize, w)),
            _ => wd,
        };
        if let (None, Some(v)) = (&problem, vf) {
            // the packet draws what there is to draw, and its characters
            // widen a link, not this one's box
            self.vf_set_char(c as i32, v);
            if advance {
                // dvi.c's `dvi_set`: `dvi_right(width)`, with the virtual
                // font the current one again
                self.right(dw);
            }
            return;
        }
        if let Some(p) = problem {
            if let (FontRef::Located(_), Locate::Fatal(m)) = (k, &l.locate) {
                // (xdvipdfmx stops even where no packet uses the font)
                let m = m.clone();
                self.doc.fatal(m);
            }
            self.cur().unsupported(p, None);
        } else {
            if tsize > 0 {
                let w = wd as f64 / tsize as f64 * 1000.0;
                self.doc
                    .fonts
                    .widths
                    .entry(res)
                    .or_default()
                    .entry(c.min(0xFFFF) as u16)
                    .or_insert(w);
            }
            let size = self.dvi_to_bp(tsize);
            let m = self.glyph_matrix(size, 1.0, 0.0);
            let (x, y) = self.stream_point();
            let here = self.here;
            let s = self.cur();
            s.sync_fill(None, None);
            s.sync_glyph_paint(None, None);
            s.sync_glyph_matrix(m);
            s.use_font(res);
            s.sync_span(here.0);
            let (px, py) = s.to_page(x, y);
            s.push(Item::Glyph {
                font: res,
                code: c.min(0xFFFF) as u16,
                x: px,
                y: py,
                col: here.1,
            });
            let (xpos, ypos, ctm) = self.dev_place(self.r.h, self.r.v);
            let look = self.cur().sup.look(Look {
                size: tsize,
                extend: 1.0,
                slant: 0.0,
                bold: 0.0,
                vertical: false,
                ctm,
            });
            let g = DevGlyph {
                font: self.doc.fonts.dev_font(k),
                xpos,
                ypos,
                width: dw,
                look,
                after_special: std::mem::take(&mut self.after_special),
                angle_reset: std::mem::take(&mut self.angle_reset),
            };
            self.dpx_text_font = true;
            self.cur().sup.glyphs.push(g);
        }
        self.track(0, dw, ht, dp);
        if advance {
            // dvi.c's `dvi_set`: `dvi_right(width)`
            self.right(dw);
        }
    }

    /// `pdf_dev_set_string` for PostScript's `show`: the characters `s` of
    /// `font` from the point (`x`, `y`) of the form being drawn, or of the
    /// page. The width by the TFM file, for a size of 1.
    pub(super) fn set_string(&mut self, font: FontRef, s: &[u8], x: i32, y: i32) -> f64 {
        let (r, f) = (self.r, self.font);
        let (ox, oy) = self.coord_top();
        let d = super::pdfdev::dvi2pts();
        self.r.h = (ox.to_f64() / d).round() as i32 + x;
        self.r.v = -(oy.to_f64() / d).round() as i32 - y;
        self.font = Some(font);
        self.after_special = true;
        let tfm = self.doc.fonts.font(font).and_then(|l| l.tfm.clone());
        let mut width = 0.0;
        for &c in s {
            self.set_char(u32::from(c), true);
            let w = tfm.as_ref().and_then(|t| t.fw_width(i32::from(c)));
            width += f64::from(w.unwrap_or(0)) / f64::from(1 << 20);
        }
        self.after_special = true;
        (self.r, self.font) = (r, f);
        width
    }

    /// vf.c's `vf_set_char`: character `ch` of virtual font `vf` (its
    /// place in the run's virtual fonts) at the current point: its packet's
    /// commands, between `dvi_vf_init` and `dvi_vf_finish`. Every length of
    /// the packet is a fix word scaled by the font's size (`sqxfw`). Where
    /// xdvipdfmx stops with a fatal error (a packet cut short, an opcode a
    /// packet may not hold, a nesting too deep) the rest of the packet is
    /// left and the run fails, as its does (`Doc::errors`).
    fn vf_set_char(&mut self, ch: i32, vf: usize) {
        let Some(v) = self.doc.fonts.vfs.get(vf).cloned() else {
            return;
        };
        let msg = |what: std::fmt::Arguments| {
            format!("virtual font {}: {what}", String::from_utf8_lossy(&v.name))
        };
        let ptsize = v.ptsize;
        // dvi_vf_init: the state is pushed, w, x, y and z are zero, and
        // the font is the first the VF file defines (none if it has none)
        if self.vf_nest >= VF_NESTING_MAX {
            self.doc
                .errors
                .push("Virtual fonts nested too deeply!".into());
            return;
        }
        self.stack.push(self.r);
        self.r.w = 0;
        self.r.x = 0;
        self.r.y = 0;
        self.r.z = 0;
        let saved_font = self.font;
        let saved_depth = self.vf_depth;
        self.vf_nest += 1;
        if self.vf_depth.is_none() {
            self.vf_depth = Some(self.stack.len() - 1);
        }
        self.font = v.dev.first().map(|d| FontRef::Located(d.1));
        match v.vf.packet(ch) {
            None => self.doc.diag(msg(format_args!(
                "char=0x{ch:x}({ch}): Tried to set a nonexistent character in a virtual font"
            ))),
            Some(packet) => {
                let mut p = Packet::new(&packet);
                while let Some(cmd) = p.next() {
                    let cmd = match cmd {
                        Ok(c) => c,
                        Err(e) => {
                            self.doc.errors.push(msg(format_args!("{e}")));
                            break;
                        }
                    };
                    let sc = |d: i32| sqxfw(ptsize, d);
                    match cmd {
                        Cmd::Set(c) => self.set_char(c as u32, true),
                        Cmd::Put(c) => self.set_char(c as u32, false),
                        // vf_setrule, vf_putrule
                        Cmd::SetRule { height, width } => {
                            let w = sc(width);
                            self.rule(sc(height), w);
                            self.right(w);
                        }
                        Cmd::PutRule { height, width } => self.rule(sc(height), sc(width)),
                        Cmd::Nop => {}
                        Cmd::Push => self.stack.push(self.r),
                        Cmd::Pop => {
                            if let Some(r) = self.stack.pop() {
                                self.r = r;
                            }
                            self.set_dirmode();
                        }
                        Cmd::Right(d) => self.right(sc(d)),
                        Cmd::W0 => self.right(self.r.w),
                        Cmd::W(d) => {
                            self.r.w = sc(d);
                            self.right(self.r.w);
                        }
                        Cmd::X0 => self.right(self.r.x),
                        Cmd::X(d) => {
                            self.r.x = sc(d);
                            self.right(self.r.x);
                        }
                        Cmd::Down(d) => self.r.v = self.r.v.wrapping_add(sc(d)),
                        Cmd::Y0 => self.r.v = self.r.v.wrapping_add(self.r.y),
                        Cmd::Y(d) => {
                            self.r.y = sc(d);
                            self.r.v = self.r.v.wrapping_add(self.r.y);
                        }
                        Cmd::Z0 => self.r.v = self.r.v.wrapping_add(self.r.z),
                        Cmd::Z(d) => {
                            self.r.z = sc(d);
                            self.r.v = self.r.v.wrapping_add(self.r.z);
                        }
                        // vf_fnt: a number the file does not define leaves
                        // the font as it is
                        Cmd::Fnt(id) => match v.dev.iter().find(|d| d.0 == id) {
                            Some(d) => self.font = Some(FontRef::Located(d.1)),
                            None => self
                                .doc
                                .diag(msg(format_args!("Font_id: {id} not found in VF"))),
                        },
                        // vf_xxx
                        Cmd::Special(s) => {
                            if !is_warning_special(s) {
                                self.after_special = true;
                                self.special(s);
                            }
                        }
                        Cmd::BadSpecial(len) => self
                            .doc
                            .diag(msg(format_args!("VF: Special with {len} bytes???"))),
                        // pTeX's vertical writing
                        Cmd::Dir(0) => {}
                        Cmd::Dir(d) => self.cur().unsupported(
                            msg(format_args!("direction {d} (vertical writing)")),
                            None,
                        ),
                    }
                }
            }
        }
        // dvi_vf_finish: one pop, whatever the packet left on the stack
        if let Some(r) = self.stack.pop() {
            self.r = r;
        }
        self.set_dirmode();
        self.font = saved_font;
        self.vf_depth = saved_depth;
        self.vf_nest -= 1;
    }

    /// The stack's depth as dvipdfmx's links see it (dvi.c's
    /// `marked_depth`): that of the page's own pushes and pops, which a
    /// virtual font's character does not add to.
    pub fn depth(&self) -> usize {
        self.vf_depth.unwrap_or(self.stack.len())
    }

    /// `fnt`: dvi.c's `do_fnt`, which locates a font the first time a
    /// page selects it ([`Locate`]).
    fn select_font(&mut self, k: i32) {
        self.font = Some(FontRef::Dvi(k));
        self.doc.fonts.select(k);
        if !self.doc.selected.insert(k) {
            return;
        }
        let Some(l) = self.doc.fonts.get(k) else {
            return;
        };
        match (&l.locate, l.vf) {
            (Locate::Fatal(m), _) => {
                let m = m.clone();
                self.doc.fatal(m);
            }
            (Locate::Invalid, _) => {}
            // a virtual font has no device font: the fonts its file
            // defines are located (vf.c's `vf_locate_font`)
            (Locate::Ok, Some(v)) => self.locate_vf_dev(v, 0),
            (Locate::Ok, None) => {
                let dev = dev_font(l);
                self.doc.dev_fonts.insert(dev);
            }
        }
    }

    /// The device fonts of virtual font `v`'s fonts, the first time it is
    /// located (`depth` stops a file that names itself).
    fn locate_vf_dev(&mut self, v: usize, depth: usize) {
        let Some(vf) = self.doc.fonts.vfs.get(v).cloned() else {
            return;
        };
        if depth >= VF_NESTING_MAX {
            return;
        }
        for &(_, id) in &vf.dev {
            let Some(l) = self.doc.fonts.located.get(id) else {
                continue;
            };
            match l.vf {
                Some(sub) => self.locate_vf_dev(sub, depth + 1),
                None => {
                    let dev = dev_font(l);
                    self.doc.dev_fonts.insert(dev);
                }
            }
        }
    }

    fn set_glyphs(&mut self, xy: &[(i32, i32)], gids: &[u16]) {
        let Some(k) = self.font else {
            return;
        };
        let Some(l) = self.doc.fonts.font(k).cloned() else {
            return;
        };
        let FontDef::Native(n) = &l.def else {
            return;
        };
        if l.locate == Locate::Invalid && !gids.is_empty() {
            let n = self.doc.dev_fonts.len();
            self.doc.fatal(format!("Invalid font: -1 ({n})"));
        }
        if let Some(p) = &l.problem {
            let p = p.clone();
            self.cur().unsupported(p, None);
            return;
        }
        let size = self.dvi_to_bp(n.size);
        let (extend, slant, embolden) = l.transform();
        // `:vertical`: an `/Identity-V` font, set in its rotated text
        // matrix (`TEXT_WMODE_VH`); each glyph drawn at its horizontal
        // origin, its position less the PDF's position vector
        let vertical = n.flags & XDV_FLAG_VERTICAL != 0;
        // `embolden=` (fontspec's FakeBold): xdvipdfmx fills and strokes the
        // glyphs (`2 Tr`) with a line as wide as the XDV record's
        // `embolden`, which XeTeX has already scaled to the font: the
        // option's value times the size in TeX points over 100. Measured
        // against TeX Live 2026's xdvipdfmx: `embolden=1` at 20, 10 and
        // 4 pt (and `embolden=3` at 4 pt) is `0.199997 w`, `0.100006 w`
        // and `0.119995 w`; FakeBold=1.5 at 10 pt is `0.149994 w`. In
        // stream space for the display list (spec §11.4).
        let bold = (embolden != 0.0).then(|| {
            let w = embolden;
            let [a, b, _, _, _, _] = self.cur_ref().gs.ctm.to_f64();
            Stroke {
                width: w * (a * a + b * b).sqrt(),
                cap: 0,
                join: 0,
                miter: 10.0,
                dash: vec![],
                phase: 0.0,
            }
        });
        let m = if vertical {
            self.glyph_matrix_v(size, extend, slant)
        } else {
            self.glyph_matrix(size, extend, slant)
        };
        // A coloured font's RGB with 3 decimals, as dvipdfmx writes colour
        // components (measured, xeCJK's `mathblock` example: 36/255 is
        // `.141`, as for a `color` special's, `read_color`); the alpha as is.
        let color = n.rgba.map(|c| {
            let ch = |s: u32| ((c >> s) & 0xFF) as f64 / 255.0;
            let rgb = |s: u32| (ch(s) * 1000.0).round() / 1000.0;
            (Col(vec![rgb(24), rgb(16), rgb(8)]), ch(0))
        });
        let upm = l.upm.max(1) as f64;
        // A coloured font's run (do_glyphs): `pdf_color_push`, which leaves
        // the text object, then `q` and the opacity's `gs`; after it `Q`
        // and `pdf_color_pop`.
        let mut xtx_begun = false;
        if let Some((c, a)) = &color {
            self.after_special = true;
            let font = self.doc.fonts.loaded_index(k);
            let s = self.cur();
            if let Some(font) = font {
                let at = s.dl.items.len();
                s.sup.xtx.insert(
                    at,
                    XtxRun::Begin {
                        rgb: c.0.clone(),
                        alpha: *a,
                        font,
                    },
                );
                xtx_begun = true;
            }
            s.save();
        }
        // each glyph's own column, when the marker gave them (once)
        let cols = std::mem::take(&mut self.here_glyphs);
        let cols = (cols.len() == gids.len()).then_some(cols);
        for (gi, (&(dx, dy), &g)) in xy.iter().zip(gids).enumerate() {
            let (ux, uy) = (
                self.dvi_to_bp(self.r.h.wrapping_add(dx)),
                -self.dvi_to_bp(self.r.v.wrapping_add(dy)),
            );
            let (rx, ry) = self.rel(ux, uy);
            let (mut x, mut y) = self.cur_ref().gs.ctm.apply(rx, ry);
            if let Some(vm) = l.vmetrics.as_ref().filter(|_| vertical) {
                // less the position vector (a vertical glyph's own Type 0
                // font makes its CIDFont's vertical metrics)
                let (_, vx, vy) = vm.position(g, true);
                let (u, w) = (-vx / 1000.0, -vy / 1000.0);
                x = x + fx(u * m[0] + w * m[2]);
                y = y + fx(u * m[1] + w * m[3]);
            }
            let here = self.here;
            let s = self.cur();
            match &color {
                Some((c, a)) => s.sync_fill(Some(c), Some(*a)),
                None => s.sync_fill(None, None),
            }
            s.sync_glyph_paint(bold.as_ref(), color.as_ref().map(|(c, _)| c));
            s.sync_glyph_matrix(m);
            s.use_font(l.res);
            s.sync_span(here.0);
            let (px, py) = s.to_page(x, y);
            s.push(Item::Glyph {
                font: l.res,
                code: g,
                x: px,
                y: py,
                col: cols.as_ref().map_or(here.1, |c| c[gi]),
            });
            // dvi_locate_native_font's advance: 0 past the last glyph
            let width = match l.advances.get(g as usize) {
                Some(&a) => (n.size as f64 * (a as f64 / upm) * extend) as i32,
                None => 0,
            };
            let (xpos, ypos, ctm) =
                self.dev_place(self.r.h.wrapping_add(dx), self.r.v.wrapping_add(dy));
            let look = self.cur().sup.look(Look {
                size: n.size,
                extend,
                slant,
                bold: embolden,
                vertical,
                ctm,
            });
            let dg = DevGlyph {
                font: self.doc.fonts.dev_font(k),
                xpos,
                ypos,
                width,
                look,
                after_special: std::mem::take(&mut self.after_special),
                angle_reset: std::mem::take(&mut self.angle_reset),
            };
            self.dpx_text_font = true;
            self.cur().sup.glyphs.push(dg);
            if self.doc.tracking.is_some() {
                // dvipdfmx's box for a native glyph: its advance, and the
                // font's ascent and descent (`hhea`).
                let sz = size.to_f64();
                let adv = l.advance(g) as f64 * sz * extend / upm;
                let asc = l.ascent as f64 * sz / upm;
                let desc = -(l.descent as f64) * sz / upm;
                let (ux, uy) = (
                    self.dvi_to_bp(self.r.h.wrapping_add(dx)),
                    -self.dvi_to_bp(self.r.v.wrapping_add(dy)),
                );
                let r = self.dev_rect(ux, uy, rect_corners(0.0, -desc, adv, asc));
                self.expand_annot(r);
            }
        }
        if color.is_some() {
            let (fill, stroke) = self
                .doc
                .color_current()
                .map_or((Col::black(), Col::black()), |(f, s)| {
                    (dpx_rounded(f), dpx_rounded(s))
                });
            let s = self.cur();
            let at = s.dl.items.len();
            if xtx_begun {
                s.sup.xtx.insert(
                    at,
                    XtxRun::End {
                        fill: fill.0,
                        stroke: stroke.0,
                    },
                );
            }
            s.restore();
            self.after_special = true;
        }
    }

    /// A rule of height `a` and width `w` (DVI units) at the current point.
    fn rule(&mut self, a: i32, w: i32) {
        if a <= 0 || w <= 0 {
            return;
        }
        // (dvi_rule's set_rule leaves the text object)
        self.dpx_text_font = false;
        let (ux, uy) = self.user_point();
        let (x0, y0) = self.rel(ux, uy);
        let (wb, hb) = (self.dvi_to_bp(w), self.dvi_to_bp(a));
        let (xpos, ypos, dev_ctm) = self.dev_place(self.r.h, self.r.v);
        let ctm = self.cur_ref().gs.ctm;
        let dvi_w = w;
        // A rule does not widen a link: dvipdfmx's `dvi_rule` draws it and
        // never calls `pdf_doc_expand_box` (measured, TeX Live 2026: a link
        // around a rule alone has no annotation).
        // dvipdfmx strokes a rule whose smaller side is at most 5 bp along
        // its longer side, and fills the others (measured, TeX Live 2026).
        let five = Fx(5 * ONE);
        let (kind, stroke) = if hb <= wb && hb <= five {
            (RuleKind::StrokeH, true)
        } else if wb < hb && wb <= five {
            (RuleKind::StrokeV, true)
        } else {
            (RuleKind::Fill, false)
        };
        let here = self.here;
        let s = self.cur();
        s.sync_span(here.0);
        if stroke {
            s.sync_stroke();
        } else {
            s.sync_fill(None, None);
        }
        let [ca, cb, cc, cd, _, _] = ctm.0;
        if cb.is_zero() && cc.is_zero() && ca > Fx::ZERO && cd > Fx::ZERO {
            // a translation, or `\mag`'s scale on the page
            let (lx, by) = ctm.apply(x0, y0);
            let (sw, sh) = if ca == Fx::ONE && cd == Fx::ONE {
                (wb, hb)
            } else {
                (fx(wb.to_f64() * ca.to_f64()), fx(hb.to_f64() * cd.to_f64()))
            };
            let (l, b) = s.to_page(lx, by);
            let (r, t) = s.to_page(lx + sw, by + sh);
            s.sup.rules.push(DevRule {
                xpos,
                ypos,
                width: w,
                height: a,
                ctm: dev_ctm,
            });
            s.push(Item::Rule {
                kind,
                x: l,
                y: t,
                w: r - l,
                h: b - t,
            });
        } else {
            let (x, y, w, h) = (x0.to_f64(), y0.to_f64(), wb.to_f64(), hb.to_f64());
            let m = s.matrix(ctm.to_f64());
            let path = match kind {
                RuleKind::Fill => Path {
                    paint: paint::FILL,
                    matrix: m,
                    stroke: None,
                    segs: rect_segs(x, y, w, h),
                },
                RuleKind::StrokeH => Path {
                    paint: paint::STROKE,
                    matrix: m,
                    stroke: Some(Stroke {
                        width: h,
                        cap: 0,
                        join: 0,
                        miter: 10.0,
                        dash: vec![],
                        phase: 0.0,
                    }),
                    segs: vec![Seg::Move(x, y + h / 2.0), Seg::Line(x + w, y + h / 2.0)],
                },
                _ => Path {
                    paint: paint::STROKE,
                    matrix: m,
                    stroke: Some(Stroke {
                        width: w,
                        cap: 0,
                        join: 0,
                        miter: 10.0,
                        dash: vec![],
                        phase: 0.0,
                    }),
                    segs: vec![Seg::Move(x + w / 2.0, y), Seg::Line(x + w / 2.0, y + h)],
                },
            };
            s.dl.paths.push(path);
            let n = s.dl.paths.len() as u32 - 1;
            s.push(Item::Path(n));
            // (on a page, dvipdfmx's rule in its user space)
            if dev_ctm.is_some() {
                let i = s.dl.items.len() - 1;
                s.sup.path_rules.insert(
                    i,
                    DevRule {
                        xpos,
                        ypos,
                        width: dvi_w,
                        height: a,
                        ctm: dev_ctm,
                    },
                );
            }
        }
    }

    // ---- link annotations (pdf:bann ... pdf:eann) ---------------------------

    /// What is drawn at the current point, `wd` wide, `ht` high and `dp`
    /// deep (DVI units), widens the link being tracked. A negative size
    /// gives the box with its corners the other way round
    /// (`pdf_dev_set_rect` takes the least and greatest of each).
    fn track(&mut self, dx: i32, wd: i32, ht: i32, dp: i32) {
        if self.doc.tracking.is_none() {
            return;
        }
        let (ux, uy) = (
            self.dvi_to_bp(self.r.h.wrapping_add(dx)),
            -self.dvi_to_bp(self.r.v),
        );
        let w = self.dvi_to_bp(wd).to_f64();
        let h = self.dvi_to_bp(ht).to_f64();
        let d = self.dvi_to_bp(dp).to_f64();
        let r = self.dev_rect(ux, uy, rect_corners(0.0, -d, w, h));
        self.expand_annot(r);
    }

    /// The bounds in stream space (bp) of the quadrilateral whose corners
    /// are `offs` (bp) from user-space point (`ux`, `uy`), through
    /// dvipdfmx's own CTM ([`GState::dev_ctm`]): `pdf_dev_set_rect` and
    /// `set_rect_for_annot`, which transform the four corners and take the
    /// least and greatest of each coordinate.
    pub fn dev_rect(&self, ux: Fx, uy: Fx, offs: [(f64, f64); 4]) -> [f64; 4] {
        let (rx, ry) = self.dev_rel(ux, uy);
        let m = self.cur_ref().gs.dev_ctm;
        let (ox, oy) = m.apply(rx, ry);
        let (ox, oy) = (ox.to_f64(), oy.to_f64());
        let [a, b, c, d, _, _] = m.to_f64();
        let linear = a == 1.0 && b == 0.0 && c == 0.0 && d == 1.0;
        let mut r = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for (dx, dy) in offs {
            let (x, y) = if linear {
                (ox + dx, oy + dy)
            } else {
                (ox + a * dx + c * dy, oy + b * dx + d * dy)
            };
            r = [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)];
        }
        r
    }

    /// A move to the right by `d` (DVI's `right`, `w` and `x`, and the
    /// advance after a character, a set rule and a glyph run): dvipdfmx's
    /// `dvi_right`. With `dvipdfmx:catch_phantom` on, the box the move
    /// crosses widens the link being tracked.
    fn right(&mut self, d: i32) {
        if self.doc.tracking.is_some() {
            let box_ = match self.doc.phantom {
                Phantom::Off => None,
                // `loaded_fonts[current_font].size`, 0 with no font
                Phantom::FontSize => Some((self.font_size(), 0)),
                Phantom::Box { height, depth } => Some((height, depth)),
            };
            if let Some((ht, dp)) = box_ {
                self.track(0, d, ht, dp);
            }
        }
        self.r.h = self.r.h.wrapping_add(d);
    }

    /// The current font's size (DVI units), 0 when none is selected.
    fn font_size(&self) -> i32 {
        let Some(l) = self.font.and_then(|k| self.doc.fonts.font(k)) else {
            return 0;
        };
        match &l.def {
            FontDef::Tfm(t) => t.size,
            FontDef::Native(n) => n.size,
        }
    }

    pub fn expand_annot(&mut self, r: [f64; 4]) {
        let depth = self.depth();
        // dvipdfmx's `dvi_is_tracking_boxes`: a link is open, `pdf:nolink`
        // is not in effect, and this is the depth of `pdf:bann` or deeper.
        if self.doc.nolink {
            return;
        }
        let Some(t) = self.doc.tracking.as_mut() else {
            return;
        };
        if depth < t.depth {
            return;
        }
        t.rect = Some(match t.rect {
            None => r,
            Some(o) => [
                o[0].min(r[0]),
                o[1].min(r[1]),
                o[2].max(r[2]),
                o[3].max(r[3]),
            ],
        });
    }

    /// dvi.c's `pdf_dev_set_dirmode(0)` at a `pop` (`dvi_pop`, and a
    /// virtual font's): with no current font, the text matrix's angle is
    /// upright again (`TEXT_WMODE_HH`), so a vertical font's next text
    /// object gets no `Tm` after its `BT` (its `Tf` turns it).
    fn set_dirmode(&mut self) {
        if !self.dpx_text_font || self.after_special {
            self.angle_reset = true;
        }
    }

    /// A `pop` that leaves the level where `pdf:bann` was ends the part of
    /// the link on that line (dvipdfmx breaks a link at the end of the box
    /// it began in).
    fn after_pop(&mut self) {
        let depth = self.stack.len();
        if !self.doc.nolink
            && self
                .doc
                .tracking
                .as_ref()
                .is_some_and(|t| depth < t.depth && t.rect.is_some())
        {
            self.break_annot();
        }
    }

    /// Emit the part of the tracked link drawn so far on this page. The
    /// first part of a `pdf:bann @name` is the named object (with what
    /// `pdf:put @name` has added since), and the later parts copies of its
    /// dictionary as it is then (dvipdfmx's `pdf_doc_break_annot`).
    pub fn break_annot(&mut self) {
        let Some(t) = self.doc.tracking.as_mut() else {
            return;
        };
        let Some(r) = t.rect.take() else {
            return;
        };
        let name = t.name.take();
        let mut dict = t.dict.clone();
        if let Some(n) = &name {
            if let Some(super::doc::Named::Obj(Obj::Dict(d))) = self.doc.named.get(n) {
                dict = d.clone();
            }
            if let Some(t) = self.doc.tracking.as_mut() {
                t.dict = dict.clone();
            }
        }
        // `pdf_doc_add_annot(…, !broken)`: the first part's destination is
        // renamed; the later parts share it only through `/A`
        let first = self.doc.tracking.as_ref().is_some_and(|t| !t.broken);
        let goto = if first {
            let g = self.doc.add_goto(&dict);
            if let Some(t) = self.doc.tracking.as_mut() {
                t.broken = true;
                t.goto = g.clone().filter(|g| g.in_action);
            }
            g
        } else {
            self.doc.tracking.as_ref().and_then(|t| t.goto.clone())
        };
        // pdf_doc_break_annot: grown by `dvipdfmx:config g` (or `-g`)
        let (gx, gy) = self.doc.annot_grow;
        let r = [r[0] - gx, r[1] - gy, r[2] + gx, r[3] + gy];
        self.add_annot(dict, r, name, goto);
    }

    /// An annotation with rectangle `r` (stream space, bp) and its
    /// destination's new name ([`Doc::add_goto`]); with a name, it is that
    /// named object (`pdf:ann @name`), its `/Rect` (and new destination
    /// name) set in it as dvipdfmx's `pdf_doc_add_annot` sets them.
    pub fn add_annot(
        &mut self,
        dict: super::pdfobj::Dict,
        r: [f64; 4],
        name: Option<Vec<u8>>,
        goto: Option<super::doc::Goto>,
    ) {
        if let Some(n) = &name {
            let mut d = dict.clone();
            if let Some(g) = &goto {
                g.apply(&mut d);
            }
            d.set(
                b"Rect",
                Obj::Array(r.iter().map(|v| Obj::num(*v, 3)).collect()),
            );
            self.doc
                .named
                .insert(n.clone(), super::doc::Named::Obj(Obj::Dict(d)));
        }
        let page = self.streams.first_mut().expect("the page");
        let (l, t) = page.to_page(fx(r[0]), fx(r[3]));
        let (rr, b) = page.to_page(fx(r[2]), fx(r[1]));
        let (kind, file, data) = link_action(&dict);
        let link_index = if dict.get(b"Subtype").and_then(Obj::as_name) == Some(b"Link") {
            page.dl.links.push(Link {
                rect: [l, t, rr, b],
                span: 0,
                kind,
                file,
                data,
            });
            Some(page.dl.links.len() - 1)
        } else {
            None
        };
        page.sup.annots.push(Annot {
            dict,
            rect: r,
            link: link_index,
            goto,
            name,
        });
    }

    /// A named destination on this page: `name`, and the destination array
    /// (stream-space numbers, `@thispage` already resolved).
    pub fn add_dest(&mut self, name: Vec<u8>, arr: &[Obj]) {
        let kind_of = |n: &[u8]| -> Option<u8> {
            Some(match n {
                b"XYZ" => 0,
                b"Fit" => 1,
                b"FitH" => 2,
                b"FitV" => 3,
                b"FitB" => 4,
                b"FitBH" => 5,
                b"FitBV" => 6,
                b"FitR" => 7,
                _ => return None,
            })
        };
        let on_this_page = matches!(arr.first(), Some(Obj::Named(n)) if *n == format!("page{}", self.page_no).as_bytes());
        if let (true, Some(kind)) = (
            on_this_page,
            arr.get(1).and_then(Obj::as_name).and_then(kind_of),
        ) {
            let page = self.streams.first().expect("the page");
            let num = |i: usize| arr.get(i).and_then(Obj::as_num);
            let x = |v: Option<f64>| v.map_or(0, |v| clamp_i32(fx(v).to_sp()));
            let y = |v: Option<f64>| v.map_or(0, |v| clamp_i32((page.height - fx(v)).to_sp()));
            let (rect, zoom) = match kind {
                0 => (
                    [x(num(2)), y(num(3)), 0, 0],
                    num(4).map_or(0, |z| (z * 1000.0).round() as i32),
                ),
                2 | 5 => ([0, y(num(2)), 0, 0], 0),
                3 | 6 => ([x(num(2)), 0, 0, 0], 0),
                7 => ([x(num(2)), y(num(5)), x(num(4)), y(num(3))], 0),
                _ => ([0; 4], 0),
            };
            let page = self.streams.first_mut().expect("the page");
            page.dl.dests.push(Dest {
                named: true,
                name: name.clone(),
                kind,
                rect,
                zoom,
            });
        }
        std::sync::Arc::make_mut(&mut self.doc.dests).push((name, Obj::Array(arr.to_vec())));
    }

    // ---- colours -------------------------------------------------------------

    /// Set the fill and/or stroke colour as dvipdfmx's `pdf_dev_set_color`
    /// writes it: each value rounded to 0.001 (`pdf_color_to_string`).
    pub fn set_colors(&mut self, fill: Option<Col>, stroke: Option<Col>) {
        self.set_literal_colors(fill.map(dpx_rounded), stroke.map(dpx_rounded));
    }

    /// Set the fill and/or stroke colour as a literal's operators give it.
    pub fn set_literal_colors(&mut self, fill: Option<Col>, stroke: Option<Col>) {
        let s = self.cur();
        if let Some(f) = fill {
            s.gs.fill = f;
            s.gs.odd_fill = false;
            s.gs.pattern_space = None;
            s.gs.pattern = false;
        }
        if let Some(c) = stroke {
            s.gs.stroke = c;
            s.gs.odd_stroke = false;
        }
    }

    /// The colour stack's top is set again (`pdf_dev_reset_color`): after
    /// dvipdfmx's own `Q`, or `force`d by a colour stack's push or pop.
    pub fn reset_color(&mut self, force: bool) {
        let (f, s) = self
            .doc
            .color_current()
            .unwrap_or((Col::black(), Col::black()));
        self.set_colors(Some(f), Some(s));
        // after dvipdfmx's own `Q` (`x:grestore`, `pdf:econtent`, ...),
        // before the colour items the write may add
        let st = self.cur();
        if !force && matches!(st.dl.items.last(), Some(Item::Restore)) {
            let at = st.dl.items.len() - 1;
            st.sup.dpx_restores.insert(at);
        }
        self.note_color_write();
    }

    /// A spot colour on the colour stack's top is told as a grey of its tint
    /// (`read_color_or_spot`): not what the PDF paints with.
    fn note_spot(&mut self) {
        if self.doc.color_spot().is_some() {
            self.cur().not_drawn("a spot colour");
        }
    }

    /// Where dvipdfmx writes the colour stack's top (`pdf_dev_reset_color`).
    pub fn note_color_write(&mut self) {
        let (f, s) = self
            .doc
            .color_current()
            .unwrap_or((Col::black(), Col::black()));
        let (f, s) = (dpx_rounded(f), dpx_rounded(s));
        let spot = self.doc.color_spot();
        self.note_spot();
        let st = self.cur();
        let at = st.dl.items.len();
        st.sup.color_writes.push(ColorWrite {
            at,
            fill: f.0.clone(),
            stroke: s.0.clone(),
            spot,
        });
        // The writer's display-list colour is the written one from here
        // (pdf.rs `color_writes!`): tell the reader too, so that what it
        // was told and the writer agree. Else a paint in the colour told
        // before the write gets no FILL_COLOR, and the writer, holding the
        // written colour, writes that one in its place.
        st.tell_colors(f, s);
    }

    // ---- forms (pdf:bxobj ... pdf:exobj) ------------------------------------

    /// `pdf:bxobj @name` with the box `bbox` (user space relative to the
    /// current point, bp: llx, lly, urx, ury).
    pub fn begin_form(&mut self, name: Vec<u8>, bbox: [Fx; 4]) {
        let (ux, uy) = self.user_point();
        // The form's id is given when it is done (`end_form`).
        let mut f = Stream::new(StreamKind::Form, 0, bbox[3], Mat::IDENTITY);
        f.dl.pdf_box = bbox.map(Fx::to_f64);
        f.dl.width = clamp_i32((bbox[2] - bbox[0]).to_sp());
        f.dl.height = clamp_i32((bbox[3] - bbox[1]).to_sp());
        f.form_origin = (ux, uy);
        f.form_ref = self.dpx_point().1;
        // `pdf_doc_begin_grabbing`'s `pdf_ximage_defineresource`: a name
        // `pdf:uxobj` reserved keeps the number it was given then
        f.form_ximage = match self.doc.reserved_forms.get(&name) {
            Some(&(_, x)) => x,
            None => {
                self.doc.ximages += 1;
                self.doc.ximages - 1
            }
        };
        f.form_name = Some(name);
        // The PDF's form is written from these items (src/out/pdf.rs). A
        // FORM inherits what is not told at its start (spec §4.3,
        // `form-state`), but xdvipdfmx tells the colours: it forces the
        // colour stack's top at a form's start (pdfdoc.c
        // `pdf_doc_begin_grabbing`, `pdf_dev_reset_color(1)`), stroke then
        // fill. TeX Live 2026's form stream begins `0 G 0 g` (`0 0 1 RG 0 0
        // 1 rg` for one begun in blue), so its ink is black wherever the
        // form is drawn: a form drawn in red text is not red.
        f.dl.flags |= flags::INHERITS;
        let (fc, sc) = self
            .doc
            .color_current()
            .unwrap_or((Col::black(), Col::black()));
        f.form_colors = (dpx_rounded(fc.clone()).0, dpx_rounded(sc.clone()).0);
        f.push(Item::StrokeColor(Color(sc.0.clone())));
        f.push(Item::FillColor(Color(fc.0.clone())));
        f.gs.fill = fc.clone();
        f.gs.stroke = sc.clone();
        f.gs.told_fill = fc;
        f.gs.told_stroke = sc;
        self.streams.push(f);
        self.note_spot();
    }

    /// `pdf:exobj [<<dict>>]`: the form is done; it becomes the named form.
    pub fn end_form(&mut self, dict: Option<super::pdfobj::Dict>) {
        if self.streams.len() < 2 {
            self.doc.diag("pdf:exobj without pdf:bxobj".into());
            return;
        }
        let mut f = self.streams.pop().expect("a form");
        if let Some(d) = dict {
            f.sup.form_dict.merge(&d);
        }
        // A transparency group (pgf's `transparency group`): the reader
        // composites it whole, then paints it with the alpha (spec §4.9).
        let group = f.sup.form_dict.get(b"Group").map(|g| self.doc.deref(g));
        if let Some(s) = group.and_then(Obj::as_dict).and_then(|g| g.get(b"S")) {
            if self.doc.deref(s).as_name() == Some(b"Transparency") {
                f.dl.flags |= flags::GROUP;
            }
        }
        // Made only of specials' operators: written as dvipdfmx writes it
        // (else as the display list reads it, without those bytes).
        // (after the colours forced at its start, `begin_form`, which
        // `dpx_form` writes too)
        // A colour special's write is written among them, after the
        // specials before it (`pdf_dev_reset_color` writes into the form):
        // the colour items it made are its.
        let n = f.dl.items.len();
        let items = &f.dl.items;
        let mut writes = f.sup.color_writes.iter().map(|w| w.at).peekable();
        let mut past_writes = |mut at: usize| {
            while let Some(w) = writes.next_if(|&w| w <= at) {
                if w == at {
                    while matches!(
                        items.get(at),
                        Some(Item::FillColor(_) | Item::StrokeColor(_))
                    ) {
                        at += 1;
                    }
                }
            }
            at
        };
        let mut covered = past_writes(2);
        for d in &f.sup.dpx {
            if d.start > covered {
                break;
            }
            covered = past_writes(covered.max(d.end));
        }
        // (an empty form too, at any `\mag`: only its forced colours,
        // written about its reference point as dvipdfmx writes it)
        let empty = n == 2 && f.sup.color_writes.is_empty();
        if covered >= n && (empty || (self.mag == 1000 && !f.sup.dpx.is_empty())) {
            let (fill, stroke) = f.form_colors.clone();
            f.sup.dpx_form = Some(super::doc::DpxForm {
                fill,
                stroke,
                origin: f.form_ref,
            });
        } else {
            f.sup.dpx.clear();
            f.sup.dpx_saves.clear();
            f.sup.dpx_restores.clear();
            if self.mag == 1000 {
                f.sup.form_ref = Some(f.form_ref);
            }
        }
        let name = f.form_name.clone().unwrap_or_default();
        let form_ximage = f.form_ximage;
        // A reserved form takes the id its placements already use
        // (pdf_ximage_defineresource).
        let reserved = self.doc.reserved_forms.remove(&name).map(|(id, _)| id);
        // Whether the reader draws those placements as the PDF does: told
        // in the form, for the pages that have them may be gone.
        let drawn = reserved.and_then(|id| self.doc.reserved_drawn.remove(&id));
        if let Some((mask, line)) = drawn {
            let masks = |i: &Item| matches!(i, Item::SoftMask { .. } | Item::Form { .. });
            if mask && f.dl.items.iter().any(masks) || f.sup.line_reads & line != 0 {
                f.unsupported(
                    "a form that reads the state it was drawn in before".into(),
                    None,
                );
            }
        }
        let mut built = f.finish();
        let id = reserved.unwrap_or(self.doc.forms.len() as u32 + 1);
        built.dl.index = id;
        self.doc.form_names.insert(id, format!("Fm{}", form_ximage));
        match reserved {
            Some(id) => self.doc.forms[id as usize - 1] = std::sync::Arc::new(built),
            None => self.doc.forms.push(std::sync::Arc::new(built)),
        }
        self.doc.named.insert(name, super::doc::Named::Form(id));
    }

    /// `pdf:uxobj @name` before `pdf:bxobj @name` (`pdf_ximage_reserve`):
    /// the form gets its id and XObject number now and is empty until it
    /// is made. A page sent to the display list before then shows it empty.
    pub fn reserve_form(&mut self, name: Vec<u8>) -> u32 {
        let id = self.doc.forms.len() as u32 + 1;
        let x = self.doc.ximages;
        self.doc.ximages += 1;
        let mut f = Stream::new(StreamKind::Form, 0, Fx::ZERO, Mat::IDENTITY).finish();
        f.dl.index = id;
        self.doc.forms.push(std::sync::Arc::new(f));
        self.doc.form_names.insert(id, format!("Fm{x}"));
        self.doc.reserved_forms.insert(name.clone(), (id, x));
        self.doc.named.insert(name, super::doc::Named::Form(id));
        id
    }

    /// Whether form `id`, or one it draws, is `hit` in the graphics state it
    /// is drawn in. What a transparency group draws is not (the group is
    /// composited first); a form not made yet ([`Builder::reserve_form`])
    /// may be.
    fn form_inherits(&self, id: u32, depth: usize, hit: &dyn Fn(&Built) -> bool) -> bool {
        if self.doc.is_reserved(id) {
            return true;
        }
        let Some(f) = self.doc.forms.get((id as usize).wrapping_sub(1)) else {
            return false;
        };
        f.dl.flags & flags::GROUP == 0
            && (depth > 16
                || hit(f)
                || f.forms
                    .iter()
                    .any(|&g| self.form_inherits(g, depth + 1, hit)))
    }

    /// Whether form `id` draws an included PDF page under the alphas in
    /// effect here: the reader needs `image-state` for it (spec §5.2).
    fn form_page_alpha(&self, id: u32) -> bool {
        let pdf_page = |f: &Built| {
            f.images.iter().any(|&i| {
                let img = self.doc.images.get(i);
                img.is_some_and(|i| i.kind == super::images::Kind::Pdf)
            })
        };
        self.cur_ref().gs.has_alpha() && self.form_inherits(id, 0, &pdf_page)
    }

    /// Why the reader cannot draw form `id` here as the PDF does, if it
    /// cannot: a soft mask in place of the one in effect (the reader's is a
    /// clip), or strokes in a line state it has from here (the reader's
    /// paths have a new page's where the form sets none).
    fn form_problem(&self, id: u32, soft_mask: bool, line_changed: u8) -> Option<&'static str> {
        let mask = |f: &Built| {
            let items = &mut f.dl.items.iter();
            items.any(|i| matches!(i, Item::SoftMask { .. }))
        };
        if soft_mask && self.form_inherits(id, 0, &mask) {
            Some("a soft mask under another")
        } else if self.form_line_reads(id) & line_changed != 0 {
            Some("a form stroked in the line state it is drawn in")
        } else {
            None
        }
    }

    /// The parts of the line state form `id` strokes with as they are where
    /// it is drawn (all, for one not made yet).
    fn form_line_reads(&self, id: u32) -> u8 {
        if self.doc.is_reserved(id) {
            return line::ALL;
        }
        let f = self.doc.forms.get((id as usize).wrapping_sub(1));
        f.map_or(0, |f| f.sup.line_reads)
    }

    /// Draw form `id` (its origin) at the current point.
    pub fn draw_form(&mut self, id: u32, extra: Mat) {
        let (x, y) = self.user_point();
        let (x, y) = self.rel(x, y);
        let m = extra
            .then(&Mat::translate(x, y))
            .then(&self.cur_ref().gs.ctm);
        let (mask, line) = (self.cur_ref().gs.soft_mask, self.cur_ref().line_changed());
        let problem = if self.doc.is_reserved(id) {
            // not made yet: whether it reads that state, `end_form` sees
            let drawn = self.doc.reserved_drawn.entry(id).or_default();
            drawn.0 |= mask;
            drawn.1 |= line;
            None
        } else {
            self.form_problem(id, mask, line)
        };
        let reads = self.form_line_reads(id);
        let page_alpha = self.form_page_alpha(id);
        let s = self.cur();
        if page_alpha {
            s.dl.flags |= flags::IMAGE_STATE;
        }
        s.sup.line_reads |= reads & !s.gs.line_set;
        // What the PDF has in effect here is what the items told (the PDF is
        // written from them). A FORM inherits the alphas (spec §4.9), and
        // the colours and the text render mode (FORM_STATE: INCOMPLETE for
        // a client without `form-state`).
        let g = &s.gs;
        let black = Col::black();
        let other = g.told_fill != black || g.told_stroke != black || g.told_tr != 0;
        if let Some(why) = problem {
            s.unsupported(why.into(), None);
        } else if other {
            s.dl.flags |= flags::FORM_STATE;
        }
        let n = s.matrix(m.to_f64());
        s.use_form(id);
        s.sync_alpha(true);
        s.push(Item::Form { id, matrix: n });
    }
}

/// `v` rounded to `digits` decimals (halves away from zero).
pub fn round_to(v: Fx, digits: u32) -> Fx {
    let q = ONE / 10i128.pow(digits);
    Fx(super::div_round(v.0, q) * q)
}

pub fn fx(v: f64) -> Fx {
    Fx((v * ONE as f64).round() as i128)
}

pub fn rect_segs(x: f64, y: f64, w: f64, h: f64) -> Vec<Seg> {
    vec![
        Seg::Move(x, y),
        Seg::Line(x + w, y),
        Seg::Line(x + w, y + h),
        Seg::Line(x, y + h),
        Seg::Close,
    ]
}

/// A link annotation's action as the display list says it (spec §4.5).
fn link_action(d: &super::pdfobj::Dict) -> (LinkKind, Vec<u8>, Vec<u8>) {
    let raw = |o: &Obj| {
        let mut out = Vec::new();
        let mut named = |n: &[u8]| Some(format!("@{}", String::from_utf8_lossy(n)));
        super::pdfobj::Writer { named: &mut named }.write(o, &mut out);
        out
    };
    if let Some(dest) = d.get(b"Dest") {
        return match dest {
            Obj::Str(s) | Obj::Name(s) => (LinkKind::GotoName, Vec::new(), s.clone()),
            o => (LinkKind::Raw, Vec::new(), raw(o)),
        };
    }
    let Some(a) = d.get(b"A") else {
        return (LinkKind::Raw, Vec::new(), Vec::new());
    };
    let Some(ad) = a.as_dict() else {
        return (LinkKind::Raw, Vec::new(), raw(a));
    };
    match ad.get(b"S").and_then(Obj::as_name) {
        Some(b"GoTo") => match ad.get(b"D") {
            Some(Obj::Str(s) | Obj::Name(s)) => (LinkKind::GotoName, Vec::new(), s.clone()),
            _ => (LinkKind::Raw, Vec::new(), raw(a)),
        },
        Some(b"URI") => match ad.get(b"URI") {
            Some(Obj::Str(s)) => (LinkKind::Uri, Vec::new(), s.clone()),
            _ => (LinkKind::Raw, Vec::new(), raw(a)),
        },
        Some(b"GoToR") => {
            let file = match ad.get(b"F") {
                Some(Obj::Str(s)) => s.clone(),
                _ => Vec::new(),
            };
            match ad.get(b"D") {
                Some(Obj::Str(s) | Obj::Name(s)) => (LinkKind::GotoName, file, s.clone()),
                _ => (LinkKind::Raw, Vec::new(), raw(a)),
            }
        }
        _ => (LinkKind::Raw, Vec::new(), raw(a)),
    }
}

/// The first page's `dvipdfmx:config` specials as dvipdfmx's
/// `read_config_special` reads them (dvipdfmx.c, before it opens the
/// document): the `C` flags, a negative value replacing them and another
/// or-ed in (they decide `check_gotos`), and `g`, the annotation grow
/// amount (`-g x[,y]`, `dpx_util_read_length`, bp; y is x when not
/// given), the last one given; and `pdf:majorversion`, `pdf:minorversion`
/// (dvi.c's `scan_special`: the number's integer part).
fn first_page_config(bytes: &[u8]) -> (i64, (f64, f64), super::doc::AskedVersion) {
    let mut flags: i64 = 0;
    let mut grow = (0.0, 0.0);
    let mut version = (None, None);
    for s in super::special::scan_specials(bytes) {
        let mut p = super::pdfobj::Parser::new(s);
        let Some(w) = p.word() else { continue };
        let which = match w {
            b"pdf:majorversion" => Some(0),
            b"pdf:minorversion" => Some(1),
            b"pdf:" if p.keyword(b"majorversion") => Some(0),
            b"pdf:" if p.keyword(b"minorversion") => Some(1),
            _ => None,
        };
        if let Some(k) = which {
            let r = p.rest();
            let r = r.strip_prefix(b"=").unwrap_or(r);
            let t = String::from_utf8_lossy(r);
            let t = t.trim_start();
            let n = t
                .char_indices()
                .take_while(|&(i, c)| c.is_ascii_digit() || (i == 0 && (c == '-' || c == '+')))
                .count();
            if let Ok(v) = t[..n].parse::<i64>() {
                // (`(int)strtol(...)`)
                let v = Some(v as i32);
                if k == 0 {
                    version.0 = v;
                } else {
                    version.1 = v;
                }
            }
            continue;
        }
        let rest = match w {
            b"dvipdfmx:config" => p.rest(),
            b"dvipdfmx:" if p.keyword(b"config") => p.rest(),
            _ => continue,
        };
        let mut q = super::pdfobj::Parser::new(rest);
        match q.word() {
            Some(b"C") => {
                let Some(v) = q.word().and_then(strtol0) else {
                    continue;
                };
                if v < 0 {
                    flags = -v;
                } else {
                    flags |= v;
                }
            }
            Some(b"g") => {
                let Some(arg) = q.word() else { continue };
                let arg = String::from_utf8_lossy(arg).into_owned();
                let g = match arg.split_once(',') {
                    Some((x, y)) => read_length(x).zip(read_length(y)),
                    None => read_length(&arg).map(|x| (x, x)),
                };
                if let Some(g) = g {
                    grow = g;
                }
            }
            _ => {}
        }
    }
    (flags, grow, version)
}

/// dpxutil.c's `dpx_util_read_length` with no magnification: a decimal
/// number and an optional unit (`true` allowed before it), in bp; `None`
/// for no number or an unknown unit.
pub(super) fn read_length(s: &str) -> Option<f64> {
    let s = s.trim_start();
    let n = s
        .char_indices()
        .take_while(|&(i, c)| c.is_ascii_digit() || c == '.' || (i == 0 && (c == '-' || c == '+')))
        .count();
    let v: f64 = s[..n].parse().ok()?;
    let unit = s[n..].trim();
    let unit = unit.strip_prefix("true").map_or(unit, str::trim_start);
    let u = match unit {
        "" => 1.0,
        "pt" => 72.0 / 72.27,
        "in" => 72.0,
        "cm" => 72.0 / 2.54,
        "mm" => 72.0 / 25.4,
        "bp" => 1.0,
        "pc" => 12.0 * 72.0 / 72.27,
        "dd" => 1238.0 / 1157.0 * 72.0 / 72.27,
        "cc" => 12.0 * 1238.0 / 1157.0 * 72.0 / 72.27,
        "sp" => 72.0 / (72.27 * 65536.0),
        _ => return None,
    };
    Some(v * u)
}

/// C's `strtol(s, NULL, 0)` of a whole word: an optional sign, then `0x`
/// hexadecimal, `0` octal or decimal digits (the leading digits only).
fn strtol0(w: &[u8]) -> Option<i64> {
    let s = std::str::from_utf8(w).ok()?;
    let (neg, s) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let (radix, digits) = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        (16, h)
    } else if s.len() > 1 && s.starts_with('0') {
        (8, &s[1..])
    } else {
        (10, s)
    };
    let end = digits
        .find(|c: char| !c.is_digit(radix))
        .unwrap_or(digits.len());
    if end == 0 {
        return (radix == 8).then_some(0);
    }
    let v = i64::from_str_radix(&digits[..end], radix).ok()?;
    Some(if neg { -v } else { v })
}

/// The page's size, as dvipdfmx.c's `do_dvi_pages` and dvi.c's
/// `scan_special` find it before the page: the paper's, changed by the
/// page's `pdf:pagesize` specials (XeTeX's own `pdf:pagesize default`
/// starts every page without `\pdfpagewidth`), where a `papersize`
/// special also sets the paper for the pages after it. The first page is
/// scanned once, before the document, and its specials set the paper
/// itself. A page with `landscape` is turned on its side when none was
/// before; on the first page, that is the paper.
fn page_size(doc: &mut Doc, bytes: &[u8], page_no: u32, mag: i32) -> (Fx, Fx) {
    use super::special::{paper_of, PaperOp};
    let ops = super::special::scan_specials(bytes).flat_map(|s| paper_of(s, mag));
    let mut paper = doc
        .paper
        .or(doc.default_paper)
        .unwrap_or((Fx(612 * ONE), Fx(792 * ONE)));
    let mut size = paper;
    let mut landscape = doc.landscape;
    for op in ops {
        match op {
            PaperOp::Width(w) => size.0 = w,
            PaperOp::Height(h) => size.1 = h,
            PaperOp::Default if page_no == 1 => {}
            PaperOp::Default => (size, landscape) = (paper, doc.landscape),
            PaperOp::Paper(w, h) => {
                paper = (w, h);
                size = paper;
            }
            PaperOp::Landscape => landscape = true,
        }
    }
    if landscape != doc.landscape {
        size = (size.1, size.0);
        doc.landscape = landscape;
    }
    doc.paper = Some(if page_no == 1 { size } else { paper });
    size
}

/// pdfdev.c's `pdf_dev_begin_actualtext`: a marked-content sequence whose
/// `/ActualText` is a word as typed (`\XeTeXgenerateactualtext`), in
/// PDFDocEncoding if its characters are the same there, else UTF-16.
fn begin_actualtext(text: &[u16]) -> Vec<u8> {
    let mut out = b"\n/Span << /ActualText (".to_vec();
    let doc_encoding = text.iter().all(|c| matches!(c, 0..=0x7f | 0xa1..=0xff));
    if !doc_encoding {
        out.extend(b"\xfe\xff");
    }
    for c in text {
        let [high, low] = c.to_be_bytes();
        for b in (!doc_encoding).then_some(high).into_iter().chain([low]) {
            match b {
                b'(' | b')' | b'\\' => out.extend([b'\\', b]),
                0..=0x1f => out.extend(format!("\\{b:03o}").bytes()),
                _ => out.push(b),
            }
        }
    }
    out.extend(b") >> BDC");
    out
}

/// The corners of a box `w` wide from `x` and from `y0` up to `y1` (bp
/// offsets), in `pdf_dev_set_rect`'s order.
pub fn rect_corners(x: f64, y0: f64, w: f64, y1: f64) -> [(f64, f64); 4] {
    [(x, y0), (x + w, y0), (x + w, y1), (x, y1)]
}

/// DVI units at magnification `mag` to bp (exact to 10⁻¹² bp):
/// `d·10¹⁴·mag / 6578176000`, rounded half away from zero.
fn dvi_to_bp(d: i32, mag: i32) -> Fx {
    // The same rational in lowest terms, `d·mag·5¹¹ / 3212` (6578176000 =
    // 2¹⁶·5³·803, 10¹⁴ = 2¹⁴·5¹⁴), so the same rounding: in 64 bits where
    // the product fits, as a page's coordinates do at any usual
    // magnification (a 128-bit division is a library call, at every glyph).
    if let Some(n) = (i64::from(d) * i64::from(mag)).checked_mul(48_828_125) {
        const D: i64 = 3212;
        let (q, r) = (n / D, n % D);
        return Fx((if 2 * r.abs() >= D { q + n.signum() } else { q }) as i128);
    }
    let n = d as i128 * ONE * 100 * mag as i128;
    Fx(super::div_round(n, 6_578_176 * 1000))
}

/// A colour as dvipdfmx writes it: each value rounded to 0.001
/// (pdfcolor.c's `ROUND(v, 0.001)`, as `special::rounded` has it).
pub(super) fn dpx_rounded(c: Col) -> Col {
    Col(c
        .0
        .into_iter()
        .map(|v| (v / 0.001 + 0.5).floor() / 1000.0)
        .collect())
}

/// pdfdev.c's device font of a located font ([`DevFont`]).
fn dev_font(l: &super::fonts::Loaded) -> DevFont {
    match &l.def {
        FontDef::Native(n) => DevFont::Native(
            n.path.clone(),
            n.index,
            n.flags & XDV_FLAG_VERTICAL != 0,
            n.extend.unwrap_or(0x10000),
            n.slant.unwrap_or(0),
            n.embolden.unwrap_or(0),
            n.size,
        ),
        FontDef::Tfm(t) => DevFont::Tfm(t.name.clone(), t.size),
    }
}

#[cfg(test)]
pub(crate) mod tests {

    /// The 64-bit form of `dvi_to_bp` is the 128-bit rational's rounding,
    /// halves and the ends of the range included.
    #[test]
    fn dvi_to_bp_in_64_bits_is_the_exact_rounding() {
        let exact = |d: i32, mag: i32| {
            let n = d as i128 * ONE * 100 * mag as i128;
            Fx(super::super::div_round(n, 6_578_176 * 1000))
        };
        let mut ds: Vec<i32> = vec![
            0,
            1,
            -1,
            2,
            -2,
            803,
            -803,
            1606,
            3212,
            -3212,
            i32::MAX,
            i32::MIN,
        ];
        let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
        for _ in 0..200_000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            ds.push(x as i32);
            ds.push((x as i32) >> (x % 31));
        }
        for mag in [1, 500, 999, 1000, 1001, 1200, 2000, 32768, i32::MAX] {
            for &d in &ds {
                assert_eq!(dvi_to_bp(d, mag).0, exact(d, mag).0, "d {d} mag {mag}");
            }
        }
        // (ties: 3212 / 2 = 1606 over the reduced denominator)
        for d in -5000..5000 {
            assert_eq!(dvi_to_bp(d, 1000).0, exact(d, 1000).0, "d {d}");
        }
    }

    use super::*;

    pub struct NoTfm;
    impl Metrics for NoTfm {
        fn tfm_char(&self, _k: i32, _c: u32) -> Option<(i32, i32, i32)> {
            Some((65536 * 5, 65536 * 7, 65536 * 2))
        }
    }

    pub fn page_bytes(body: &[u8]) -> Vec<u8> {
        let mut b = vec![139];
        b.extend_from_slice(&[0; 44]);
        b.extend_from_slice(body);
        b.push(140);
        b
    }

    pub fn special(s: &str) -> Vec<u8> {
        let mut v = vec![239, s.len() as u8];
        v.extend_from_slice(s.as_bytes());
        v
    }

    #[test]
    fn a_page_that_cannot_be_read_is_an_error_not_dropped() {
        let mut doc = Doc::new();
        // an opcode XDV does not have
        let bad = page_bytes(&[250]);
        let e = Builder::page(&mut doc, &NoTfm, 1000, 1, &bad).unwrap_err();
        assert!(e.contains("opcode 250"), "{e}");
        // a rule cut short
        let mut cut = vec![139];
        cut.extend_from_slice(&[0; 44]);
        cut.extend_from_slice(&[137, 0, 0]);
        let e = Builder::page(&mut doc, &NoTfm, 1000, 1, &cut).unwrap_err();
        assert!(e.contains("truncated"), "{e}");
    }

    /// `define_native_font` `k` (`path`, face `index`, `pt` points),
    /// selected, then one glyph drawn with it.
    fn native_glyph(k: u8, path: &str, index: u32, pt: i32) -> Vec<u8> {
        let mut v = vec![252, 0, 0, 0, k];
        v.extend_from_slice(&(pt << 16).to_be_bytes());
        v.extend_from_slice(&[0, 0, path.len() as u8]);
        v.extend_from_slice(path.as_bytes());
        v.extend_from_slice(&index.to_be_bytes());
        v.push(171 + k);
        // set_glyphs: width, one glyph at (0, 0), glyph 3
        v.extend_from_slice(&[253, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3]);
        v
    }

    /// #2545: where TeX Live 2026's xdvipdfmx stops on a font fontconfig
    /// lists and XeTeX selects, the output does too. Measured on the NixOS
    /// PC (2026-12-13, `xetex -ini` with `\shipout`s): Gentium-Regular.woff
    /// selected stops with "Cannot proceed without the font: <path>";
    /// a named instance of a TrueType font (index 458752) with "Invalid
    /// font: -1 (n)" at its first glyph, n the fonts located so far
    /// (FreeSerif at 12 pt twice, at 10 pt, FreeSans at 12 pt: 3); a face
    /// index past a collection's last face with "Invalid TTC index number".
    #[test]
    fn xdvipdfmxs_fatal_font_errors_are_kept() {
        let dir = std::env::temp_dir().join(format!("flashtex-locate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, head: &[u8]| {
            let p = dir.join(name);
            let mut b = head.to_vec();
            b.resize(64, 0);
            std::fs::write(&p, b).unwrap();
            p.to_string_lossy().into_owned()
        };
        let woff = file("a.woff", b"wOFF\0\x01\0\0");
        let serif = file("serif.otf", b"OTTO");
        let sans = file("sans.ttf", &[0, 1, 0, 0]);
        let ttc = file("two.ttc", b"ttcf\0\x01\0\0\0\0\0\x02");
        let build = |pages: &[Vec<u8>]| {
            let mut doc = Doc::new();
            for (n, body) in pages.iter().enumerate() {
                Builder::page(&mut doc, &NoTfm, 1000, n as u32 + 1, &page_bytes(body)).unwrap();
            }
            doc.fatal
        };
        let mut one = native_glyph(0, &serif, 0, 12);
        one.extend(native_glyph(1, &serif, 0, 10));
        one.extend(native_glyph(2, &serif, 0, 12));
        let mut two = native_glyph(3, &sans, 0, 12);
        two.extend(native_glyph(4, &sans, 7 << 16, 9));
        assert_eq!(build(&[one.clone()]), None);
        assert_eq!(
            build(&[one.clone(), two]).as_deref(),
            Some("Invalid font: -1 (3)")
        );
        // the instance selected, no glyph drawn: no error
        let mut quiet = native_glyph(4, &sans, 7 << 16, 9);
        quiet.truncate(quiet.len() - 17);
        assert_eq!(build(&[quiet]), None);
        assert_eq!(
            build(&[
                native_glyph(0, &woff, 0, 12),
                native_glyph(1, &sans, 1 << 16, 12)
            ]),
            Some(format!("Cannot proceed without the font: {woff}"))
        );
        assert_eq!(
            build(&[
                native_glyph(0, &sans, 1 << 16, 12),
                native_glyph(1, &woff, 0, 12)
            ])
            .as_deref(),
            Some("Invalid font: -1 (0)")
        );
        assert_eq!(build(&[native_glyph(0, &ttc, 1, 12)]), None);
        assert_eq!(
            build(&[native_glyph(0, &ttc, 2 | 3 << 16, 12)]).as_deref(),
            Some("Invalid TTC index number")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rules_are_placed_and_classified_as_dvipdfmx_draws_them() {
        let mut doc = Doc::new();
        // \hrule height 2bp width 100bp at v = 10bp; a 10bp-high rule.
        let bp = |x: f64| (x * 65781.76).round() as i32;
        let mut body = special("pdf:pagesize width 614.295pt height 794.96999pt");
        body.push(160); // down4
        body.extend_from_slice(&bp(10.0).to_be_bytes());
        body.push(137); // put_rule
        body.extend_from_slice(&bp(2.0).to_be_bytes());
        body.extend_from_slice(&bp(100.0).to_be_bytes());
        body.push(137);
        body.extend_from_slice(&bp(10.0).to_be_bytes());
        body.extend_from_slice(&bp(100.0).to_be_bytes());
        let built = Builder::page(&mut doc, &NoTfm, 1000, 1, &page_bytes(&body)).unwrap();
        let rules: Vec<_> = built
            .dl
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Rule { kind, x, y, w, h } => Some((*kind, *x, *y, *w, *h)),
                _ => None,
            })
            .collect();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].0, RuleKind::StrokeH);
        assert_eq!(rules[1].0, RuleKind::Fill);
        // left at 72bp, bottom at 72 + 10bp from the top
        assert_eq!(rules[0].1, bp(72.0));
        // the bottom edge, rounded once: 72 bp (4736286.72 sp) + v
        assert_eq!(
            rules[0].2 + rules[0].4,
            (4736286.72 + bp(10.0) as f64).round() as i32
        );
        assert!((built.dl.pdf_box[2] - 612.0).abs() < 1e-3);
    }

    /// xdvipdfmx (TeX Live 2026) starts a form's stream with the colour
    /// stack's top, stroke then fill: `0 G 0 g` for a form begun in black
    /// and drawn in red text (its ink stays black), `0 0 1 RG 0 0 1 rg` for
    /// one begun in blue. The FORM tells the same colours first, so the
    /// preview does not draw it in the colour where it is used (#2099).
    #[test]
    fn a_form_starts_with_the_colour_where_it_is_begun_not_where_it_is_drawn() {
        let mut doc = Doc::new();
        let bp = |x: f64| (x * 65781.76).round() as i32;
        let rule = |b: &mut Vec<u8>| {
            b.push(137); // put_rule
            b.extend_from_slice(&bp(5.0).to_be_bytes());
            b.extend_from_slice(&bp(10.0).to_be_bytes());
        };
        let mut body = special("pdf:bxobj @f width 50pt height 10pt depth 0pt");
        rule(&mut body);
        body.extend(special("pdf:exobj"));
        body.extend(special("color push rgb 0 0 1"));
        body.extend(special("pdf:bxobj @g width 50pt height 10pt depth 0pt"));
        rule(&mut body);
        body.extend(special("pdf:exobj"));
        body.extend(special("color pop"));
        body.extend(special("color push rgb 1 0 0"));
        body.extend(special("pdf:uxobj @f"));
        body.extend(special("pdf:uxobj @g"));
        body.extend(special("color pop"));
        Builder::page(&mut doc, &NoTfm, 1000, 1, &page_bytes(&body)).unwrap();
        assert_eq!(doc.forms.len(), 2);
        let start = |i: usize| doc.forms[i].dl.items[..3].to_vec();
        let black = Color(vec![0.0]);
        let blue = Color(vec![0.0, 0.0, 1.0]);
        assert_eq!(
            start(0)[..2],
            [Item::StrokeColor(black.clone()), Item::FillColor(black)]
        );
        assert!(matches!(start(0)[2], Item::Rule { .. }), "{:?}", start(0));
        assert_eq!(
            start(1)[..2],
            [Item::StrokeColor(blue.clone()), Item::FillColor(blue)]
        );
        assert!(matches!(start(1)[2], Item::Rule { .. }), "{:?}", start(1));
    }

    fn right4(v: i32) -> Vec<u8> {
        let mut b = vec![146];
        b.extend_from_slice(&v.to_be_bytes());
        b
    }

    fn link(uri: &str) -> Vec<u8> {
        special(&format!(
            "pdf:bann <</Type/Annot/Subtype/Link/Border[0 0 0]/A<</S/URI/URI({uri})>>>>"
        ))
    }

    /// The links of a page: (URI, rect in stream space, bp).
    fn links(built: &Built) -> Vec<(String, [f64; 4])> {
        built
            .sup
            .annots
            .iter()
            .map(|a| {
                let uri = match a.dict.get(b"A") {
                    Some(Obj::Dict(d)) => match d.get(b"URI") {
                        Some(Obj::Str(s)) => String::from_utf8_lossy(s).into_owned(),
                        _ => String::new(),
                    },
                    _ => String::new(),
                };
                (uri, a.rect)
            })
            .collect()
    }

    /// The first page's `pdf:majorversion` and `pdf:minorversion` are the
    /// version dvipdfmx has from the start (dvi.c's prescan of page 0), the
    /// writer's and the one its `D` command gives Ghostscript as `%v` (TeX
    /// Live 2026 on TL's psvectorian manual: PSTricks drawn by
    /// `-dCompatibilityLevel=2.0`, `0.498047 g` where 1.7 draws `0.5 g`).
    /// On a later page they are no version at all (TeX Live writes PDF 1.7
    /// with `pdf:minorversion 5` on page 2). A version outside 1.3 to 2.0
    /// leaves pdfobj.c's 1 and `PDF_VERSION_DEFAULT` (15): TeX Live 2026
    /// (`xetex -ini`, MacTeX, 2026-12-26) writes `%PDF-2.0` for 2 and 0,
    /// `%PDF-1.9` for 1 and 9, `%PDF-1.5` for a minor 5 alone, and
    /// `%PDF-1.?` for 2 and 1, 3 and 0, 1 and 2, a major 2 alone and a
    /// minor 0 alone.
    #[test]
    fn the_first_pages_version_is_the_documents() {
        let v = |specials: &[&str], page_no| {
            let mut doc = Doc::new();
            let mut body = Vec::new();
            for s in specials {
                body.extend(special(s));
            }
            if page_no == 2 {
                Builder::page(&mut doc, &NoTfm, 1000, 1, &page_bytes(&special("x:none"))).unwrap();
            }
            Builder::page(&mut doc, &NoTfm, 1000, page_no, &page_bytes(&body)).unwrap();
            assert_eq!(doc.filter_version(), doc.version);
            doc.version
        };
        let two = ["x:none", "pdf:majorversion 2", "pdf:minorversion 0"];
        assert_eq!(v(&two, 1), (2, 0));
        assert_eq!(v(&two, 2), (1, 7));
        assert_eq!(v(&["pdf:minorversion 5"], 1), (1, 5));
        assert_eq!(v(&["pdf:majorversion 1", "pdf:minorversion 9"], 1), (1, 9));
        for bad in [
            &["pdf:majorversion 2", "pdf:minorversion 1"][..],
            &["pdf:majorversion 3", "pdf:minorversion 0"],
            &["pdf:majorversion 1", "pdf:minorversion 2"],
            &["pdf:majorversion 2"],
            &["pdf:minorversion 0"],
        ] {
            assert_eq!(v(bad, 1), (1, 15), "{bad:?}");
        }
        assert!(super::super::pdf::header((1, 15)).starts_with(b"%PDF-1.?\n"));
        assert!(super::super::pdf::header((2, 0)).starts_with(b"%PDF-2.0\n"));
        assert_eq!(
            super::super::eps::command_args("gs -dCompatibilityLevel=%v", "i", "o", (1, 15)),
            ["gs", "-dCompatibilityLevel=2.5"]
        );
    }

    /// `dvipdfmx:config g 1.0pt` on the first page grows every tracked
    /// link by 1 pt on each side (dvipdfmx's `-g`, pdf_doc_break_annot), as
    /// on page 2; `g 2pt,3pt` gives the two sides their own amounts. TL's
    /// hvextern manual sets it: xdvipdfmx's links were 1 pt larger all
    /// round than the port's.
    #[test]
    fn links_grow_by_the_first_pages_config_g() {
        let pt = |x: f64| (x * 65536.0).round() as i32;
        let bp = 72.0 / 72.27;
        let close = |a: f64, b: f64| (a - b).abs() < 2e-5;
        let page = |config: &str| {
            let mut body = special(config);
            body.extend(special(
                "dvipdfmx:catch_phantom true height 8pt depth 1.5pt",
            ));
            body.extend(link("a"));
            body.extend(right4(pt(20.0)));
            body.extend(special("pdf:eann"));
            body
        };
        let mut doc = Doc::new();
        let plain = Builder::page(&mut doc, &NoTfm, 1000, 1, &page_bytes(&page("x:none"))).unwrap();
        let r0 = links(&plain)[0].1;
        let mut doc = Doc::new();
        let b1 = Builder::page(
            &mut doc,
            &NoTfm,
            1000,
            1,
            &page_bytes(&page("dvipdfmx:config g 1.0pt")),
        )
        .unwrap();
        let b2 = Builder::page(&mut doc, &NoTfm, 1000, 2, &page_bytes(&page("x:none"))).unwrap();
        for b in [&b1, &b2] {
            let r = links(b)[0].1;
            for i in 0..4 {
                let d = if i < 2 { -bp } else { bp };
                assert!(close(r[i], r0[i] + d), "{r:?} {r0:?}");
            }
        }
        let mut doc = Doc::new();
        let b = Builder::page(
            &mut doc,
            &NoTfm,
            1000,
            1,
            &page_bytes(&page("dvipdfmx:config g 2pt,3pt")),
        )
        .unwrap();
        let r = links(&b)[0].1;
        assert!(
            close(r[0], r0[0] - 2.0 * bp) && close(r[1], r0[1] - 3.0 * bp),
            "{r:?}"
        );
        assert!(
            close(r[2], r0[2] + 2.0 * bp) && close(r[3], r0[3] + 3.0 * bp),
            "{r:?}"
        );
        // config specials after the first page change nothing
        let mut doc = Doc::new();
        let _ = Builder::page(&mut doc, &NoTfm, 1000, 1, &page_bytes(&page("x:none"))).unwrap();
        let b = Builder::page(
            &mut doc,
            &NoTfm,
            1000,
            2,
            &page_bytes(&page("dvipdfmx:config g 1pt")),
        )
        .unwrap();
        assert_eq!(links(&b)[0].1, r0);
    }

    /// `dvipdfmx:catch_phantom`, rules and `pdf:nolink` inside
    /// `pdf:bann`/`pdf:eann`, as TeX Live 2026's xdvipdfmx treats them
    /// (measured on plain XeTeX: a link around a rule alone has no
    /// annotation; `catch_phantom true height 8pt depth 1.5pt` over a
    /// `\kern20pt` gives a 19.925 by 9.465 bp rectangle; the mode lasts
    /// across links and pages; `true` alone is the font's size high, and a
    /// depth alone is 0 high; a move under `pdf:nolink` does not count and
    /// one after `pdf:link` does; `pdf:xann width 50pt height 8pt depth 1pt`
    /// is a 50 by 9 pt rectangle). beamer's navigation symbols are such links
    /// (the export gate's u11-beamer-fontspec).
    /// A TFM font's character advances with `dvi_right` (dvi.c `dvi_set`),
    /// so under `catch_phantom` its advance widens a link to the phantom's
    /// height and depth, not only to the glyph's box. TeX Live 2026 on
    /// `\font\x=cmr10 \x a` inside a link under `dvipdfmx:catch_phantom
    /// true height 20pt depth 5pt`: `/Rect [133.768 652.254 138.75
    /// 677.161]`, 25 pt high (issue #2485, review of #2493).
    #[test]
    fn a_tfm_characters_advance_catches_the_phantom() {
        let mut doc = Doc::new();
        let pt = |x: f64| (x * 65536.0).round() as i32;
        let mut body = Vec::new();
        // fnt_def1 0: a TFM font at 10 pt (NoTfm: 5 pt wide, 7 high, 2 deep).
        // A font with a map entry: a name with none falls back to its PK
        // bitmaps, and kpathsea notes the mktexpk that fails in the working
        // directory's missfont.log (the crate directory under cargo test).
        body.extend_from_slice(&[243, 0]);
        body.extend_from_slice(&[0; 4]);
        body.extend_from_slice(&pt(10.0).to_be_bytes());
        body.extend_from_slice(&pt(10.0).to_be_bytes());
        body.extend_from_slice(&[0, 5]);
        body.extend_from_slice(b"cmr10");
        body.push(171);
        body.extend(special("dvipdfmx:catch_phantom true height 20pt depth 5pt"));
        body.extend(link("a"));
        body.push(b'a');
        body.extend(special("pdf:eann"));
        let built = Builder::page(&mut doc, &NoTfm, 1000, 1, &page_bytes(&body)).unwrap();
        let got = links(&built);
        assert_eq!(got.len(), 1);
        let bp = 72.0 / 72.27;
        let r = got[0].1;
        let close = |a: f64, b: f64| (a - b).abs() < 2e-5;
        assert!(close(r[2] - r[0], 5.0 * bp), "{r:?}");
        assert!(close(r[3] - r[1], 25.0 * bp), "{r:?}");
    }

    #[test]
    fn links_widen_by_phantom_moves_and_not_by_rules() {
        let mut doc = Doc::new();
        let pt = |x: f64| (x * 65536.0).round() as i32;
        let mut body = special("pdf:pagesize width 614.295pt height 794.96999pt");
        // a rule alone: no annotation
        body.extend(link("rule"));
        body.push(137);
        body.extend_from_slice(&pt(10.0).to_be_bytes());
        body.extend_from_slice(&pt(20.0).to_be_bytes());
        body.extend(special("pdf:eann"));
        // a move without catch_phantom: none either
        body.extend(link("kern0"));
        body.extend(right4(pt(20.0)));
        body.extend(special("pdf:eann"));
        body.extend(special(
            "dvipdfmx:catch_phantom true height 8pt depth 1.5pt",
        ));
        body.extend(link("kern2"));
        body.extend(right4(pt(20.0)));
        body.extend(special("pdf:eann"));
        // a move left: the same box, corners swapped
        body.extend(link("left"));
        body.extend(right4(pt(-5.0)));
        body.extend(special("pdf:eann"));
        // pdf:nolink suspends the widening, pdf:link resumes it
        body.extend(link("nolink"));
        body.extend(special("pdf:nolink"));
        body.extend(right4(pt(30.0)));
        body.extend(special("pdf:link"));
        body.extend(right4(pt(10.0)));
        body.extend(special("pdf:eann"));
        // pdf:xann widens the link by its box at the current point
        body.extend(link("xann"));
        body.extend(special("pdf:xann width 50pt height 8pt depth 1pt"));
        body.extend(special("pdf:eann"));
        body.extend(special("dvipdfmx:catch_phantom true depth 3pt"));
        body.extend(link("kern3"));
        body.extend(right4(pt(20.0)));
        body.extend(special("pdf:eann"));
        let built = Builder::page(&mut doc, &NoTfm, 1000, 1, &page_bytes(&body)).unwrap();
        let got = links(&built);
        let names: Vec<&str> = got.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["kern2", "left", "nolink", "xann", "kern3"]);
        let bp = 72.0 / 72.27;
        let close = |a: f64, b: f64| (a - b).abs() < 2e-5;
        let size = |r: [f64; 4]| (r[2] - r[0], r[3] - r[1]);
        // from 20 pt along the line (after kern0's move) to 40 pt
        let r = got[0].1;
        assert!(close(r[0], 72.0 + 20.0 * bp), "{r:?}");
        let (w, h) = size(r);
        assert!(close(w, 20.0 * bp) && close(h, 9.5 * bp), "{w} {h}");
        let r = got[1].1;
        assert!(
            close(r[0], 72.0 + 35.0 * bp) && close(size(r).0, 5.0 * bp),
            "{r:?}"
        );
        // the 30 pt under pdf:nolink do not count, the 10 pt after do
        let r = got[2].1;
        assert!(
            close(r[0], 72.0 + 65.0 * bp) && close(size(r).0, 10.0 * bp),
            "{r:?}"
        );
        let r = got[3].1;
        let (w, h) = size(r);
        assert!(close(w, 50.0 * bp) && close(h, 9.0 * bp), "{w} {h}");
        // a depth alone: 0 high
        let r = got[4].1;
        let (w, h) = size(r);
        assert!(close(w, 20.0 * bp) && close(h, 3.0 * bp), "{w} {h}");

        // the mode lasts to the next page; `true` alone is the font's size
        // (0 with no font), `false` turns it off
        let mut body = link("page2");
        body.extend(right4(pt(20.0)));
        body.extend(special("pdf:eann"));
        body.extend(special("dvipdfmx:catch_phantom false"));
        body.extend(link("off"));
        body.extend(right4(pt(20.0)));
        body.extend(special("pdf:eann"));
        let built = Builder::page(&mut doc, &NoTfm, 1000, 2, &page_bytes(&body)).unwrap();
        let got = links(&built);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].0, "page2");
        assert!(close(size(got[0].1).1, 3.0 * bp));
        assert_eq!(doc.phantom, Phantom::Off);
    }

    /// A move inside a box nested in the link widens it; leaving the
    /// link's own level ends the part of the link drawn so far (dvipdfmx's
    /// `dvi_mark_depth`), and a move after that does not widen it.
    #[test]
    fn phantom_moves_follow_the_link_depth() {
        let mut doc = Doc::new();
        let pt = |x: f64| (x * 65536.0).round() as i32;
        let mut body = special("dvipdfmx:catch_phantom true height 8pt");
        body.push(141); // push
        body.extend(link("nest"));
        body.push(141);
        body.extend(right4(pt(15.0)));
        body.push(142);
        body.push(142); // leaves the link's level: the part ends
        body.extend(right4(pt(40.0)));
        body.extend(special("pdf:eann"));
        let built = Builder::page(&mut doc, &NoTfm, 1000, 1, &page_bytes(&body)).unwrap();
        let got = links(&built);
        assert_eq!(got.len(), 1, "{got:?}");
        let r = got[0].1;
        let bp = 72.0 / 72.27;
        assert!((r[2] - r[0] - 15.0 * bp).abs() < 2e-5, "{r:?}");
        assert!((r[3] - r[1] - 8.0 * bp).abs() < 2e-5, "{r:?}");
    }

    /// Annotation rectangles go through dvipdfmx's own CTM, which follows
    /// `x:rotate`, `pdf:btrans` and `pdf:bcontent` but not the `cm` of
    /// literal PDF code; `pdf:ann @name` makes the annotation that named
    /// object. The rectangles are TeX Live 2026's xetex and xdvipdfmx's, as
    /// written (3 decimals), for a plain XeTeX file with `pdf:pagesize
    /// width 614.295pt height 794.96999pt` and each special in its own
    /// `\hbox{\kern30pt …}` line (baselines 10, 22, 46 and 58 pt down):
    /// `x:rotate 90` around `pdf:ann width 20pt height 10pt depth 2pt`; the
    /// same after `pdf:literal 1 0 0 1 50 0 cm`; `pdf:btrans rotate 30`
    /// around `pdf:ann bbox 0 -2 20 10`; and, inside `pdf:bcontent`, the
    /// named `@w`, which has `pdf:put @w`'s keys and is the object `@w`
    /// names.
    #[test]
    fn annotation_rects_follow_dvipdfmx_ctm() {
        let mut doc = Doc::new();
        let pt = |x: f64| (x * 65536.0).round() as i32;
        let ann = |name: &str| {
            special(&format!(
                "pdf:ann width 20pt height 10pt depth 2pt <</Subtype/Link/A<</S/URI/URI({name})>>>>"
            ))
        };
        // one line: push, down to its baseline, the kern, the specials, pop
        let line = |down: f64, specials: &[Vec<u8>]| {
            let mut b = vec![141, 160];
            b.extend_from_slice(&pt(down).to_be_bytes());
            b.extend(right4(pt(30.0)));
            for s in specials {
                b.extend_from_slice(s);
            }
            b.push(142);
            b
        };
        let mut body = special("pdf:pagesize width 614.295pt height 794.96999pt");
        body.extend(line(
            10.0,
            &[
                special("x:gsave"),
                special("x:rotate 90"),
                ann("rot"),
                special("x:grestore"),
            ],
        ));
        body.extend(line(
            22.0,
            &[
                special("pdf:literal 1 0 0 1 50 0 cm"),
                ann("lit"),
                special("pdf:literal -1 0 0 -1 50 0 cm"),
            ],
        ));
        body.extend(line(
            46.0,
            &[
                special("pdf:btrans rotate 30"),
                special("pdf:ann bbox 0 -2 20 10 <</Subtype/Link/A<</S/URI/URI(bbox)>>>>"),
                special("pdf:etrans"),
            ],
        ));
        body.extend(line(
            58.0,
            &[
                special("pdf:bcontent"),
                special(
                    "pdf:ann @w width 20pt height 10pt depth 2pt <</Subtype/Widget/FT/Tx/T(w)>>",
                ),
                special("pdf:econtent"),
                special("pdf:put @w <</V(filled)>>"),
            ],
        ));
        let built = Builder::page(&mut doc, &NoTfm, 1000, 1, &page_bytes(&body)).unwrap();
        let a = &built.sup.annots;
        assert_eq!(a.len(), 4);
        // xdvipdfmx's PDF (measured)
        let want = [
            [91.925, 710.037, 103.88, 729.963],
            [101.888, 696.09, 121.813, 708.045],
            [96.888, 672.44, 120.208, 692.832],
            [101.888, 660.224, 121.813, 672.179],
        ];
        for (got, want) in a.iter().zip(want) {
            let r = got.rect.map(|v| (v * 1000.0).round() / 1000.0);
            assert!(
                r.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9),
                "{r:?}, xdvipdfmx {want:?}"
            );
        }
        assert_eq!(a[3].name.as_deref(), Some(&b"w"[..]));
        let Some(super::super::doc::Named::Obj(Obj::Dict(d))) = doc.named.get(&b"w"[..]) else {
            panic!("@w is not a dictionary");
        };
        assert!(d.get(b"Rect").is_some() && d.get(b"V").is_some(), "{d:?}");
        assert!(a[1].dict.get(b"Type").is_none());
    }

    /// A `pdf:bann` while a link is open is ignored (spc_pdfm.c: "Can't
    /// begin an annotation when one is pending."): the first link goes on
    /// and the `pdf:eann` ends it (measured, the plain XeTeX file of
    /// `annotation_rects_follow_dvipdfmx_ctm`: one GoTo link over both
    /// letters).
    #[test]
    fn a_link_begun_inside_a_link_is_ignored() {
        let mut doc = Doc::new();
        let pt = |x: f64| (x * 65536.0).round() as i32;
        let mut body = special("dvipdfmx:catch_phantom true height 8pt");
        body.extend(link("first"));
        body.extend(right4(pt(10.0)));
        body.extend(link("second"));
        body.extend(right4(pt(10.0)));
        body.extend(special("pdf:eann"));
        body.extend(right4(pt(10.0)));
        let built = Builder::page(&mut doc, &NoTfm, 1000, 1, &page_bytes(&body)).unwrap();
        let got = links(&built);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].0, "first");
        let bp = 72.0 / 72.27;
        assert!(
            (got[0].1[2] - got[0].1[0] - 20.0 * bp).abs() < 2e-5,
            "{got:?}"
        );
    }

    /// `pdf:bcolor`/`pdf:scolor` with `fill` and `stroke` (spc_pdfm.c),
    /// measured with TeX Live 2026's xetex and xdvipdfmx (plain XeTeX,
    /// rules and stroked lines): `fill [1 0 0] stroke [0 0 1]` is `0 0 1 RG
    /// 1 0 0 rg`; `stroke [0 1 0]` alone keeps the fill in effect (black);
    /// `scolor fill 0.7` after `bcolor [0.2]` keeps the 0.2 stroke; both
    /// keywords in either order; `fill` with no colour is an error and
    /// pushes nothing.
    #[test]
    fn colours_by_fill_and_stroke_keywords() {
        let mut doc = Doc::new();
        let run = |doc: &mut Doc, n: u32, specials: &[&str]| {
            let mut body = Vec::new();
            for s in specials {
                body.extend(special(s));
            }
            Builder::page(doc, &NoTfm, 1000, n, &page_bytes(&body)).unwrap();
            doc.colors.last().map(|(f, s)| (f.0.clone(), s.0.clone()))
        };
        let c = |f: &[f64], s: &[f64]| Some((f.to_vec(), s.to_vec()));
        let got = run(&mut doc, 1, &["pdf:bcolor fill [1 0 0] stroke [0 0 1]"]);
        assert_eq!(got, c(&[1.0, 0.0, 0.0], &[0.0, 0.0, 1.0]));
        let got = run(&mut doc, 2, &["pdf:ecolor", "pdf:bcolor stroke [0 1 0]"]);
        assert_eq!(got, c(&[0.0], &[0.0, 1.0, 0.0]));
        let got = run(
            &mut doc,
            3,
            &["pdf:ecolor", "pdf:bcolor [0.2]", "pdf:scolor fill 0.7"],
        );
        assert_eq!(got, c(&[0.7], &[0.2]));
        let got = run(&mut doc, 4, &["pdf:scolor stroke [1 0 1] fill [0 1 1]"]);
        assert_eq!(got, c(&[0.0, 1.0, 1.0], &[1.0, 0.0, 1.0]));
        let depth = doc.colors.len();
        run(&mut doc, 5, &["pdf:bcolor fill"]);
        assert_eq!(doc.colors.len(), depth, "pushed nothing");
    }
}
