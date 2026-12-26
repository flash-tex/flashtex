//! FlashTeX's own content streams read back as the reference PDF viewer
//! reads them, for the display list (spec §4.2, §4.4): where each glyph
//! and rule the writer wrote is drawn in the PDF.
//!
//! The writer ([`super::pdf`]) places text as xdvipdfmx does
//! ([`super::pdfdev`]): `Td` moves written with three decimals, kerns in
//! thousandths of an em, and between them each glyph's advance from the
//! PDF font's own widths (`/W`, `/DW`, `/Widths`), which are not the XDV
//! advances. So a glyph is where the PDF puts it only by reading the
//! stream as a viewer does: the numbers as written, the widths as written,
//! under the `cm`s of the page and of the specials. The arithmetic is
//! Classic's reading of pdfTeX's streams (`flashtex_engine::displaylist::
//! interp`): exact decimals ([`Fx`]) for the glyph matrices and rule
//! edges, and the viewer's binary64 ([`F6`]) for the origins.
//!
//! The writer notes where in the stream it wrote each display-list item
//! ([`Mark`]): the byte where a glyph's code starts in its string, the
//! painting operator of a rule. Only those are read back; text that a
//! special's own operators show is not the display list's.

use flashtex_engine::displaylist::fixed::{Fx, Mat};
use flashtex_engine::displaylist::interp::{f6_then, f6_translate, F6, F6_IDENTITY};

/// What a [`Mark`] notes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    /// A glyph: `at` is the offset of its code in its string.
    Glyph,
    /// A rule (or a rule under a transformation): `at` is the offset of
    /// the operator that paints it (`f` or `S`).
    Rule,
    /// An image, form, shading or soft mask: `at` is the offset of its
    /// `Do`, `sh` or `gs`.
    Place,
    /// A path or clip (not a rule): `at` is the offset of the operator
    /// that paints it (with `W`, a path and its clip share one).
    Paint,
}

/// A display-list item the writer wrote at offset `at` of the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    pub at: usize,
    /// The item's index in the display list.
    pub item: usize,
    pub kind: MarkKind,
    /// A glyph's PDF font and its display-list code (for its width), and
    /// its display-list font (whose resource says a map entry's extend and
    /// slant: one PDF font may draw several, `create_font_alias`).
    pub font: u16,
    pub code: u16,
    pub res: u16,
}

impl Mark {
    /// A rule painted by the operator at `at`.
    pub fn rule(at: usize, item: usize) -> Mark {
        Mark {
            at,
            item,
            kind: MarkKind::Rule,
            font: 0,
            code: 0,
            res: 0,
        }
    }

    /// An image, form or shading drawn, or a soft mask set, by the
    /// operator at `at`.
    pub fn place(at: usize, item: usize) -> Mark {
        Mark {
            kind: MarkKind::Place,
            ..Mark::rule(at, item)
        }
    }

    /// A path or clip painted by the operator at `at`.
    pub fn paint(at: usize, item: usize) -> Mark {
        Mark {
            kind: MarkKind::Paint,
            ..Mark::rule(at, item)
        }
    }
}

/// A glyph as the viewer draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphSeen {
    pub item: usize,
    /// Its origin in stream space (bp, y up), in the viewer's binary64.
    pub origin: [f64; 2],
    /// Its origin, exact (for its scaled-point position).
    pub exact: (Fx, Fx),
    /// The linear part of the text rendering matrix, exact and then the
    /// nearest doubles: `[Tfs·Th 0 0 Tfs] × Tm × CTM` (spec §4.4).
    pub matrix: [f64; 4],
    /// The line width a stroked glyph is drawn with, in stream space.
    pub line_width: f64,
}

/// A rule's shape as the PDF paints it, in user space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// `x y w h re f`.
    Fill([Fx; 4]),
    /// `x0 y0 m x1 y1 l S` with line width `w`, butt caps and no dash.
    Line([Fx; 4], Fx),
}

/// A rule as the viewer draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RuleSeen {
    pub item: usize,
    pub shape: Shape,
    /// The CTM, exact and as the viewer computes it.
    pub ctm: Mat,
    pub ctm_f: F6,
}

/// An image, form, shading or soft mask, a path or a clip, as the viewer
/// draws it: under the CTM of its `Do`, `sh`, `gs` or painting operator (exact, then the nearest
/// doubles, as Classic's MATRIX entries are).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedSeen {
    pub item: usize,
    pub ctm: [f64; 6],
}

/// What [`read`] found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub glyphs: Vec<GlyphSeen>,
    pub rules: Vec<RuleSeen>,
    /// Images, forms, shadings and soft masks.
    pub placed: Vec<PlacedSeen>,
    /// Paths and clips.
    pub painted: Vec<PlacedSeen>,
}

impl Seen {
    /// 128 bits of two multiply-rotate hashes over all of it (`out::digest`'s,
    /// at memory speed): a kept page is compared by this, as the glyphs' 96
    /// bytes each are too much to keep for every page.
    pub fn digest(&self) -> [u64; 2] {
        const K: [u64; 2] = [0x9E37_79B9_7F4A_7C15, 0xC2B2_AE3D_27D4_EB4F];
        let mut h = [0x5851_F42D_4C95_7F2D, 0x1656_67B1_9E37_79F9];
        let mut put = |w: u64| {
            for (h, k) in h.iter_mut().zip(K) {
                *h = (*h ^ w).wrapping_mul(k).rotate_left(29);
            }
        };
        macro_rules! fx {
            ($($x:expr),*) => { for x in [$($x),*] { put(x.0 as u64); put((x.0 >> 64) as u64); } };
        }
        for n in [
            self.glyphs.len(),
            self.rules.len(),
            self.placed.len(),
            self.painted.len(),
        ] {
            put(n as u64);
        }
        for g in &self.glyphs {
            put(g.item as u64);
            fx!(g.exact.0, g.exact.1);
            for v in g.origin.iter().chain(&g.matrix) {
                put(v.to_bits());
            }
            put(g.line_width.to_bits());
        }
        for r in &self.rules {
            put(r.item as u64);
            match r.shape {
                Shape::Fill([a, b, c, d]) => {
                    put(0);
                    fx!(a, b, c, d);
                }
                Shape::Line([a, b, c, d], w) => {
                    put(1);
                    fx!(a, b, c, d, w);
                }
            }
            for x in r.ctm.0 {
                fx!(x);
            }
            for v in r.ctm_f {
                put(v.to_bits());
            }
        }
        for p in self.placed.iter().chain(&self.painted) {
            put(p.item as u64);
            for v in p.ctm {
                put(v.to_bits());
            }
        }
        h.map(|h| h ^ (h >> 31))
    }
}

/// What [`read`] is told of a glyph's PDF font.
#[derive(Clone, Copy, Debug, Default)]
pub struct GlyphFont {
    /// The glyph's advance at a font size of 1 in thousandths of text
    /// space (the font's width entry; for a Type 3 font times its
    /// `FontMatrix`'s a and 1000), and whether it is the single-byte code
    /// 32 (word spacing); `None`: no advance.
    pub width: Option<(Fx, bool)>,
    /// A font map entry's ExtendFont and SlantFont (e, s), which
    /// xdvipdfmx puts into the text matrix (`e 0 s 1 x y Tm`) and the
    /// display list into the font's resource (`font_matrix`, spec §5.1):
    /// the glyph matrix is the text rendering matrix without them.
    pub extend_slant: Option<(Fx, Fx)>,
    /// A vertical font's glyph (`/Identity-V`, PDF 32000-1 §9.7.4.3): its
    /// vertical displacement `w1y` and position vector (vx, vy), in
    /// thousandths of text space at size 1 (its `/W2` entry, or `/DW2`
    /// and half its `/W` width). It is drawn with its horizontal origin at
    /// the text position less v, and moves the text position down by
    /// `w1y` (and a `TJ` number down, not along the line).
    pub vertical: Option<[Fx; 3]>,
}

#[derive(Clone, Debug)]
enum Operand {
    Num(Fx),
    Name,
    /// A string's byte range in the stream.
    Str(usize, usize),
    Arr(Vec<Operand>),
    /// The start of an array or dictionary not yet closed.
    Open(bool),
    Dict,
}

#[derive(Clone)]
struct GState {
    ctm: Mat,
    ctm_f: F6,
    tc: Fx,
    tw: Fx,
    tz: Fx,
    tl: Fx,
    ts: Fx,
    fs: Fx,
    lw: Fx,
    cap: u8,
    dash: bool,
}

#[derive(Clone, Copy, Debug)]
enum Seg {
    Move(Fx, Fx),
    Line(Fx, Fx),
    Re([Fx; 4]),
    Other,
}

fn is_ws(c: u8) -> bool {
    matches!(c, b' ' | b'\n' | b'\r' | b'\t' | b'\x0c' | 0)
}

fn is_delim(c: u8) -> bool {
    matches!(
        c,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

struct Reader<'a, W: FnMut(&Mark) -> GlyphFont> {
    s: &'a [u8],
    marks: &'a [Mark],
    /// The next mark not yet reached.
    mi: usize,
    width: W,
    gs: GState,
    stack: Vec<GState>,
    tm: Mat,
    tlm: Mat,
    tm_f: F6,
    tlm_f: F6,
    path: Vec<Seg>,
    /// The last glyph matrix: its key and value.
    lin: Option<([Fx; 6], [f64; 4])>,
    /// The font shown last is a vertical one (until the next `Tf`): a `TJ`
    /// number then moves down.
    vmode: bool,
    seen: Seen,
}

/// Read stream `s`, which the writer wrote with `marks` (in offset order),
/// as the viewer does. `width` tells of a glyph mark's font ([`GlyphFont`]);
/// `ctm` is the CTM at the stream's start.
pub fn read(s: &[u8], marks: &[Mark], ctm: Mat, width: impl FnMut(&Mark) -> GlyphFont) -> Seen {
    let mut r = Reader {
        s,
        marks,
        mi: 0,
        width,
        gs: GState {
            ctm,
            ctm_f: ctm.0.map(Fx::viewer_f64),
            tc: Fx::ZERO,
            tw: Fx::ZERO,
            tz: Fx::from_int(100),
            tl: Fx::ZERO,
            ts: Fx::ZERO,
            fs: Fx::ZERO,
            lw: Fx::ONE,
            cap: 0,
            dash: false,
        },
        stack: Vec::new(),
        tm: Mat::IDENTITY,
        tlm: Mat::IDENTITY,
        tm_f: F6_IDENTITY,
        tlm_f: F6_IDENTITY,
        path: Vec::new(),
        lin: None,
        vmode: false,
        seen: Seen::default(),
    };
    r.run();
    r.seen
}

impl<W: FnMut(&Mark) -> GlyphFont> Reader<'_, W> {
    fn run(&mut self) {
        let s = self.s;
        scan(s, |w, at, ops| self.op(w, at, ops));
    }

    fn nums<const N: usize>(ops: &[Operand]) -> Option<[Fx; N]> {
        if ops.len() < N {
            return None;
        }
        let mut out = [Fx::ZERO; N];
        for (o, v) in out.iter_mut().zip(&ops[ops.len() - N..]) {
            match v {
                Operand::Num(n) => *o = *n,
                _ => return None,
            }
        }
        Some(out)
    }

    fn op(&mut self, op: &[u8], at: usize, ops: &[Operand]) {
        match op {
            b"q" => self.stack.push(self.gs.clone()),
            b"Q" => {
                if let Some(g) = self.stack.pop() {
                    self.gs = g;
                }
            }
            b"cm" => {
                if let Some(m) = Self::nums::<6>(ops) {
                    self.gs.ctm = Mat(m).then(&self.gs.ctm);
                    self.gs.ctm_f = f6_then(&m.map(Fx::viewer_f64), &self.gs.ctm_f);
                }
            }
            b"w" => {
                if let Some([v]) = Self::nums::<1>(ops) {
                    self.gs.lw = v;
                }
            }
            b"J" => {
                if let Some([v]) = Self::nums::<1>(ops) {
                    self.gs.cap =
                        (v.0 / flashtex_engine::displaylist::fixed::ONE).clamp(0, 2) as u8;
                }
            }
            b"d" => {
                self.gs.dash = matches!(ops.first(), Some(Operand::Arr(a)) if !a.is_empty());
            }
            b"BT" => {
                self.tm = Mat::IDENTITY;
                self.tlm = Mat::IDENTITY;
                self.tm_f = F6_IDENTITY;
                self.tlm_f = F6_IDENTITY;
            }
            b"Tc" | b"Tw" | b"Tz" | b"TL" | b"Ts" => {
                if let Some([v]) = Self::nums::<1>(ops) {
                    let g = &mut self.gs;
                    *match op {
                        b"Tc" => &mut g.tc,
                        b"Tw" => &mut g.tw,
                        b"Tz" => &mut g.tz,
                        b"TL" => &mut g.tl,
                        _ => &mut g.ts,
                    } = v;
                }
            }
            b"Tf" => {
                if let Some([v]) = Self::nums::<1>(ops) {
                    self.gs.fs = v;
                }
                self.vmode = false;
            }
            b"Td" | b"TD" => {
                if let Some([tx, ty]) = Self::nums::<2>(ops) {
                    if op == b"TD" {
                        self.gs.tl = -ty;
                    }
                    self.tlm = Mat::translate(tx, ty).then(&self.tlm);
                    self.tm = self.tlm;
                    self.tlm_f = f6_translate(&self.tlm_f, tx.viewer_f64(), ty.viewer_f64());
                    self.tm_f = self.tlm_f;
                }
            }
            b"Tm" => {
                if let Some(m) = Self::nums::<6>(ops) {
                    self.tlm = Mat(m);
                    self.tm = self.tlm;
                    self.tlm_f = m.map(Fx::viewer_f64);
                    self.tm_f = self.tlm_f;
                }
            }
            b"T*" => self.next_line(),
            b"Tj" => {
                if let Some(&Operand::Str(a, b)) = ops.last() {
                    self.show(a, b);
                }
            }
            b"'" => {
                self.next_line();
                if let Some(&Operand::Str(a, b)) = ops.last() {
                    self.show(a, b);
                }
            }
            b"\"" => {
                if let (Some([aw, ac]), Some(&Operand::Str(a, b))) = (
                    Self::nums::<2>(&ops[..ops.len().saturating_sub(1)]),
                    ops.last(),
                ) {
                    self.gs.tw = aw;
                    self.gs.tc = ac;
                    self.next_line();
                    self.show(a, b);
                }
            }
            b"TJ" => {
                if let Some(Operand::Arr(arr)) = ops.last() {
                    let (fs, fs_f, tz_f) =
                        (self.gs.fs, self.gs.fs.viewer_f64(), self.gs.tz.viewer_f64());
                    for o in arr {
                        match *o {
                            Operand::Str(a, b) => self.show(a, b),
                            Operand::Num(n) => {
                                let tx = fs.times(n).mul_div(-1, 1000);
                                let tx_f = -n.to_f64() / 1000.0 * fs_f;
                                if self.vmode {
                                    self.advance_v(tx, tx_f);
                                } else {
                                    self.advance(tx, tx_f, tz_f);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            b"m" | b"l" => {
                if let Some([x, y]) = Self::nums::<2>(ops) {
                    self.path.push(if op == b"m" {
                        Seg::Move(x, y)
                    } else {
                        Seg::Line(x, y)
                    });
                }
            }
            b"re" => {
                if let Some(r) = Self::nums::<4>(ops) {
                    self.path.push(Seg::Re(r));
                }
            }
            b"c" | b"v" | b"y" | b"h" => self.path.push(Seg::Other),
            b"Do" | b"sh" | b"gs" => {
                while let Some(m) = self.next_mark(at, at + 2, MarkKind::Place) {
                    let ctm = self.gs.ctm.to_f64();
                    self.seen.placed.push(PlacedSeen { item: m.item, ctm });
                }
            }
            b"f" | b"F" | b"f*" | b"S" | b"s" | b"B" | b"B*" | b"b" | b"b*" | b"n" => {
                let path = std::mem::take(&mut self.path);
                while let Some(m) = self.next_mark(at, at + op.len(), MarkKind::Paint) {
                    let ctm = self.gs.ctm.to_f64();
                    self.seen.painted.push(PlacedSeen { item: m.item, ctm });
                }
                let Some(m) = self.next_mark(at, at + op.len(), MarkKind::Rule) else {
                    return;
                };
                let shape = match (op, path.as_slice()) {
                    (b"f" | b"F" | b"f*", [Seg::Re(r)]) => Some(Shape::Fill(*r)),
                    (b"S", [Seg::Move(x0, y0), Seg::Line(x1, y1)])
                        if self.gs.cap == 0 && !self.gs.dash =>
                    {
                        Some(Shape::Line([*x0, *y0, *x1, *y1], self.gs.lw))
                    }
                    _ => None,
                };
                if let Some(shape) = shape {
                    self.seen.rules.push(RuleSeen {
                        item: m.item,
                        shape,
                        ctm: self.gs.ctm,
                        ctm_f: self.gs.ctm_f,
                    });
                }
            }
            _ => {}
        }
    }

    /// The next mark of kind `kind` in `start..end`, passing those before.
    fn next_mark(&mut self, start: usize, end: usize, kind: MarkKind) -> Option<Mark> {
        while self.mi < self.marks.len() && self.marks[self.mi].at < start {
            self.mi += 1;
        }
        let m = *self.marks.get(self.mi)?;
        if m.at >= end || m.kind != kind {
            return None;
        }
        self.mi += 1;
        Some(m)
    }

    fn next_line(&mut self) {
        let tl = self.gs.tl;
        self.tlm = Mat::translate(Fx::ZERO, -tl).then(&self.tlm);
        self.tm = self.tlm;
        self.tlm_f = f6_translate(&self.tlm_f, 0.0, -tl.viewer_f64());
        self.tm_f = self.tlm_f;
    }

    /// `Tm = [1 0 0 1 tx·Th 0] × Tm` (Classic's `advance_tz`).
    fn advance(&mut self, tx: Fx, tx_f: f64, tz_f: f64) {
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

    /// `Tm = [1 0 0 1 0 ty] × Tm`: a vertical font's displacement.
    fn advance_v(&mut self, ty: Fx, ty_f: f64) {
        self.tm_f = f6_translate(&self.tm_f, 0.0, ty_f);
        let [_, _, c, d, e, f] = self.tm.0;
        self.tm.0[4] = e + ty.times(c);
        self.tm.0[5] = f + ty.times(d);
    }

    /// The string at `a..b` shown: the glyphs the writer marked in it.
    fn show(&mut self, a: usize, b: usize) {
        let gs = self.gs.clone();
        let (fs, fs_f) = (gs.fs, gs.fs.viewer_f64());
        let (tc_f, tw_f, ts_f, tz_f) = (
            gs.tc.viewer_f64(),
            gs.tw.viewer_f64(),
            gs.ts.viewer_f64(),
            gs.tz.viewer_f64(),
        );
        while let Some(m) = self.next_mark(a, b, MarkKind::Glyph) {
            let font = (self.width)(&m);
            self.vmode = font.vertical.is_some();
            // the origin, as the viewer computes it: a vertical glyph's
            // horizontal one, less its position vector
            let trm_f = f6_then(&self.tm_f, &gs.ctm_f);
            let trm = self.tm.then(&gs.ctm);
            let (origin, exact) = match font.vertical {
                None => (
                    [ts_f * trm_f[2] + trm_f[4], ts_f * trm_f[3] + trm_f[5]],
                    trm.apply(Fx::ZERO, gs.ts),
                ),
                Some([_, vx, vy]) => {
                    // (v in glyph space: its x scaled by Th, as w0 is)
                    let mut u = fs.times(vx).mul_div(-1, 1000);
                    if gs.tz != Fx::from_int(100) {
                        u = u.times(gs.tz).mul_div(1, 100);
                    }
                    let w = fs.times(vy).mul_div(-1, 1000);
                    let u_f = -vx.to_f64() / 1000.0 * fs_f * tz_f / 100.0;
                    let w_f = ts_f - vy.to_f64() / 1000.0 * fs_f;
                    (
                        [
                            u_f * trm_f[0] + w_f * trm_f[2] + trm_f[4],
                            u_f * trm_f[1] + w_f * trm_f[3] + trm_f[5],
                        ],
                        trm.apply(u, gs.ts + w),
                    )
                }
            };
            // the glyph matrix, exact: without a map entry's extend and
            // slant where the text matrix is them
            let es = font.extend_slant;
            let plain = es.filter(|&(e, s)| {
                let [a, b, c, d, ..] = self.tm.0;
                [a, b, c, d] == [e, Fx::ZERO, s, Fx::ONE]
            });
            let lin_of = match plain {
                Some(_) => gs.ctm,
                None => trm,
            };
            let key = [
                fs,
                gs.tz,
                lin_of.0[0],
                lin_of.0[1],
                lin_of.0[2],
                lin_of.0[3],
            ];
            let matrix = match self.lin {
                Some((k, v)) if k == key => v,
                _ => {
                    let th = gs.tz.mul_div(1, 100);
                    let text = Mat([fs.times(th), Fx::ZERO, Fx::ZERO, fs, Fx::ZERO, Fx::ZERO]);
                    let lin = text.then(&Mat([
                        lin_of.0[0],
                        lin_of.0[1],
                        lin_of.0[2],
                        lin_of.0[3],
                        Fx::ZERO,
                        Fx::ZERO,
                    ]));
                    let v = [lin.0[0], lin.0[1], lin.0[2], lin.0[3]].map(Fx::to_f64);
                    self.lin = Some((key, v));
                    v
                }
            };
            // (a text matrix of another kind with them: taken out in
            // binary64, `[1/e 0 -s/e 1] × M`)
            let matrix = match (es, plain) {
                (Some((e, s)), None) => {
                    let (e, s) = (e.to_f64(), s.to_f64());
                    let [a, b, c, d] = matrix;
                    [a / e, b / e, c - s * a / e, d - s * b / e]
                }
                _ => matrix,
            };
            let [ca, cb, ..] = gs.ctm.to_f64();
            let line_width = if ca == 1.0 && cb == 0.0 {
                gs.lw.to_f64()
            } else {
                gs.lw.to_f64() * (ca * ca + cb * cb).sqrt()
            };
            self.seen.glyphs.push(GlyphSeen {
                item: m.item,
                origin,
                exact,
                matrix,
                line_width,
            });
            if let Some([w1y, _, _]) = font.vertical {
                // the displacement: w1y·Tfs + Tc (no Tw: two-byte codes)
                let ty = fs.times(w1y).mul_div(1, 1000) + gs.tc;
                let ty_f = w1y.to_f64() / 1000.0 * fs_f + tc_f;
                self.advance_v(ty, ty_f);
                continue;
            }
            // the advance: (w0·Tfs + Tc [+ Tw]) · Th
            let (w, space) = font.width.unwrap_or((Fx::ZERO, false));
            let w_f = w.to_f64() / 1000.0 * fs_f;
            let mut tx = fs.times(w).mul_div(1, 1000) + gs.tc;
            let mut tx_f = w_f + tc_f;
            if space {
                tx = tx + gs.tw;
                tx_f += tw_f;
            }
            self.advance(tx, tx_f, tz_f);
        }
    }
}

/// The operators of content stream `s`, each with its offset and
/// operands, to `on_op` (an inline image skipped).
fn scan<'a>(s: &'a [u8], mut on_op: impl FnMut(&'a [u8], usize, &[Operand])) {
    let mut i = 0;
    let mut ops: Vec<Operand> = Vec::new();
    while i < s.len() {
        let c = s[i];
        if is_ws(c) {
            i += 1;
            continue;
        }
        match c {
            b'%' => {
                while i < s.len() && s[i] != b'\n' && s[i] != b'\r' {
                    i += 1;
                }
            }
            b'(' => {
                let st = i;
                let mut depth = 0usize;
                while i < s.len() {
                    match s[i] {
                        b'\\' => i += 1,
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                i = (i + 1).min(s.len());
                ops.push(Operand::Str(st, i));
            }
            b'<' if s.get(i + 1) == Some(&b'<') => {
                ops.push(Operand::Open(false));
                i += 2;
            }
            b'>' if s.get(i + 1) == Some(&b'>') => {
                close(&mut ops, false);
                i += 2;
            }
            b'<' => {
                let st = i;
                while i < s.len() && s[i] != b'>' {
                    i += 1;
                }
                i = (i + 1).min(s.len());
                ops.push(Operand::Str(st, i));
            }
            b'[' => {
                ops.push(Operand::Open(true));
                i += 1;
            }
            b']' => {
                close(&mut ops, true);
                i += 1;
            }
            b'/' => {
                i += 1;
                while i < s.len() && !is_ws(s[i]) && !is_delim(s[i]) {
                    i += 1;
                }
                ops.push(Operand::Name);
            }
            b'{' | b'}' | b')' | b'>' => i += 1,
            _ => {
                let st = i;
                while i < s.len() && !is_ws(s[i]) && !is_delim(s[i]) {
                    i += 1;
                }
                let w = &s[st..i];
                if matches!(w[0], b'0'..=b'9' | b'+' | b'-' | b'.') {
                    if let Some(v) = Fx::parse(w) {
                        ops.push(Operand::Num(v));
                        continue;
                    }
                }
                if w == b"BI" {
                    i = skip_inline_image(s, i);
                } else {
                    on_op(w, st, &ops);
                }
                ops.clear();
            }
        }
    }
}

/// The operators of content stream `s` with their offsets.
pub fn operators(s: &[u8]) -> Vec<(usize, &[u8])> {
    let mut out = Vec::new();
    scan(s, |w, at, _| out.push((at, w)));
    out
}

/// `]` or `>>`: the operands since the matching open become one.
fn close(ops: &mut Vec<Operand>, array: bool) {
    let Some(k) = ops.iter().rposition(|o| matches!(o, Operand::Open(_))) else {
        return;
    };
    let items = ops.split_off(k + 1);
    let open = ops.pop();
    ops.push(match open {
        Some(Operand::Open(true)) if array => Operand::Arr(items),
        _ => Operand::Dict,
    });
}

/// After `BI`: past the image's `EI` (its data, after `ID` and one white
/// space byte, ends at an `EI` between white space).
fn skip_inline_image(s: &[u8], mut i: usize) -> usize {
    // to `ID`
    while i + 1 < s.len() {
        if s[i] == b'I'
            && s[i + 1] == b'D'
            && (i == 0 || is_ws(s[i - 1]) || is_delim(s[i - 1]))
            && s.get(i + 2).is_none_or(|&c| is_ws(c))
        {
            i += 3;
            break;
        }
        i += 1;
    }
    while i + 1 < s.len() {
        if s[i] == b'E'
            && s[i + 1] == b'I'
            && i > 0
            && is_ws(s[i - 1])
            && s.get(i + 2).is_none_or(|&c| is_ws(c) || is_delim(c))
        {
            return i + 2;
        }
        i += 1;
    }
    s.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fx(s: &str) -> Fx {
        Fx::parse(s.as_bytes()).unwrap()
    }

    #[test]
    fn glyphs_advance_by_the_pdf_widths_and_kerns() {
        // xdvipdfmx's text: the origin `cm`, a `Td` and a `TJ` with a kern
        let s = b" q 1 0 0 1 72 769.89 cm BT /F1 9.9626 Tf 61.768 -62.765 Td[<0052>-1000<003e0032>]TJ ET Q";
        let at = |pat: &[u8]| s.windows(pat.len()).position(|w| w == pat).unwrap() + 1;
        let marks = [
            Mark {
                at: at(b"<0052"),
                item: 3,
                kind: MarkKind::Glyph,
                font: 1,
                code: 0x52,
                res: 1,
            },
            Mark {
                at: at(b"<003e"),
                item: 4,
                kind: MarkKind::Glyph,
                font: 1,
                code: 0x3e,
                res: 1,
            },
            Mark {
                at: at(b"<003e") + 4,
                item: 5,
                kind: MarkKind::Glyph,
                font: 1,
                code: 0x32,
                res: 1,
            },
        ];
        let seen = read(s, &marks, Mat::IDENTITY, |m| GlyphFont {
            width: Some((Fx::from_int(if m.code == 0x52 { 500 } else { 250 }), false)),
            extend_slant: None,
            vertical: None,
        });
        assert_eq!(seen.glyphs.len(), 3);
        let x0 = 72.0 + 61.768;
        assert_eq!(seen.glyphs[0].exact.0, fx("133.768"));
        assert!((seen.glyphs[0].origin[0] - x0).abs() < 1e-12);
        // 500/1000 em, then 1000/1000 em more
        assert_eq!(
            seen.glyphs[1].exact.0,
            fx("133.768") + fx("4.9813") + fx("9.9626")
        );
        assert_eq!(
            seen.glyphs[2].exact.0,
            seen.glyphs[1].exact.0 + fx("2.49065")
        );
        assert_eq!(seen.glyphs[0].matrix, [9.9626, 0.0, 0.0, 9.9626]);
        assert_eq!(seen.glyphs[2].exact.1, fx("707.125"));
    }

    #[test]
    fn rules_are_read_under_their_ctm() {
        let s = b" q 1 0 0 1 72 769.89 cm q 0 0 9.963 9.963 re f Q q .3985 w 0 .199 m 99.626 .199 l S Q Q";
        let f = s.iter().position(|&c| c == b'f').unwrap();
        let st = s.iter().position(|&c| c == b'S').unwrap();
        let marks = [
            Mark {
                at: f,
                item: 1,
                kind: MarkKind::Rule,
                font: 0,
                code: 0,
                res: 0,
            },
            Mark {
                at: st,
                item: 2,
                kind: MarkKind::Rule,
                font: 0,
                code: 0,
                res: 0,
            },
        ];
        let seen = read(s, &marks, Mat::IDENTITY, |_| GlyphFont::default());
        assert_eq!(seen.rules.len(), 2);
        assert_eq!(
            seen.rules[0].shape,
            Shape::Fill([fx("0"), fx("0"), fx("9.963"), fx("9.963")])
        );
        assert_eq!(seen.rules[0].ctm_f[4], 72.0);
        assert_eq!(
            seen.rules[1].shape,
            Shape::Line([fx("0"), fx(".199"), fx("99.626"), fx(".199")], fx(".3985"))
        );
    }
}
