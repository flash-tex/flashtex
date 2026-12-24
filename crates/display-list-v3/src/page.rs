//! The `PAGE` and `FORM` bodies (spec §4): a fixed header, then tagged
//! sections. The item list is in painting order, as the PDF content stream
//! paints.
//!
//! Coordinates. Glyph origins, rules, links and destinations are in scaled
//! points (sp, 65536 per TeX point), x to the right from the left edge and y
//! down from the top edge of the page (or of the form's bounding box).
//! Matrices, path coordinates and colours are the PDF's own numbers (f64),
//! in the stream's PDF space: points (bp), origin at the bottom-left corner,
//! y up. A client that draws in a top-left, y-down space in points composes
//! every matrix with `[1 0 0 -1 0 H]`, H the box height in bp.

pub use crate::border::LinkBorder;
use crate::frame::{Cursor, Put};
use crate::sha256::Sha256;

/// Header flags.
pub mod flags {
    /// The stream used something this version cannot express (listed in
    /// the UNSUPPORTED section and marked in the items); drawing the items
    /// alone may differ from the PDF. A client may render the PDF page.
    pub const INCOMPLETE: u32 = 1;
    /// No geometry (\pdfdraftmode, or DVI mode): the items are empty.
    pub const NO_GEOMETRY: u32 = 2;
    /// FORM (`form-state`, spec §4.3): the form starts from the fill and
    /// stroke colour and the text render mode in force where it is drawn,
    /// as a PDF form does, not from a new page's. A client that does not
    /// know the bit starts it from a new page's state; the host then marks
    /// every stream that relies on the difference ([`FORM_STATE`]).
    pub const INHERITS: u32 = 4;
    /// PAGE or FORM: the stream draws a form in a fill or stroke colour or
    /// a text render mode other than a new page's. Exact for a client that
    /// takes `form-state`; to one that does not, the host sends the stream
    /// with INCOMPLETE ([`without_form_state`]).
    pub const FORM_STATE: u32 = 8;
    /// PAGE, bits 4–5: the page's `/Rotate` in quarter turns clockwise
    /// (spec §4.7), as a viewer turns the page to show it. The items stay
    /// in the unturned page's space.
    pub const ROTATE_MASK: u32 = 0x30;
    pub const ROTATE_SHIFT: u32 = 4;

    /// The ROTATE bits for `/Rotate degrees` (any multiple of 90; another
    /// value, as a viewer treats it, is 0).
    pub fn rotate(degrees: i64) -> u32 {
        if degrees % 90 != 0 {
            return 0;
        }
        ((degrees / 90).rem_euclid(4) as u32) << ROTATE_SHIFT
    }

    /// Quarter turns clockwise (0–3) in `flags`.
    pub fn quarter_turns(flags: u32) -> u32 {
        (flags & ROTATE_MASK) >> ROTATE_SHIFT
    }

    /// FORM, bit 6: a transparency group (its `/Group` has `/S
    /// /Transparency`, spec §4.9): the client paints it as PDF paints a
    /// group XObject, composited with alphas 1, then painted with the fill
    /// alpha (and under the soft mask) where it is drawn.
    pub const GROUP: u32 = 0x40;

    /// PAGE or FORM, bit 7: the stream draws an included PDF page (an IMAGE
    /// of type `pdf`) in a fill or stroke colour, text render mode or line
    /// state other than a new page's, which the page reads; each is told
    /// before the IMAGE (the line state by IMAGE_LINE_STATE). Exact for a
    /// client that takes `image-state`; to one that does not, the host
    /// sends the stream with INCOMPLETE ([`without_image_state`]).
    /// (Bits 4–5 are ROTATE, bit 6 GROUP.)
    pub const IMAGE_STATE: u32 = 0x80;
}

/// The body of a PAGE or FORM as a host sends it to a client that does not
/// accept `image-state` (spec §5.2): without its IMAGE_LINE_STATE items
/// (only an included page reads them, and that client draws one from a
/// new page's state), and INCOMPLETE when the stream draws an included
/// PDF page in a state other than a new page's ([`flags::IMAGE_STATE`]);
/// `None` when neither applies (send the body as it is). LINE_STATE, the
/// glyphs' pen, stays. The content hash stays: it names the full stream.
pub fn without_image_state(kind: StreamKind, body: &[u8]) -> Option<Vec<u8>> {
    let f = u32::from_le_bytes(body.get(4..8)?.try_into().ok()?);
    let flagged = f & flags::IMAGE_STATE != 0 && f & flags::INCOMPLETE == 0;
    if item_ops(body).ok()? & (1u64 << op::IMAGE_LINE_STATE) == 0 {
        if !flagged {
            return None;
        }
        // (only the header's flags change)
        let mut out = body.to_vec();
        out[4..8].copy_from_slice(&(f | flags::INCOMPLETE).to_le_bytes());
        return Some(out);
    }
    let mut p = Page::decode(kind, body).ok()?;
    p.items.retain(|it| !matches!(it, Item::ImageLineState(_)));
    if flagged {
        p.flags |= flags::INCOMPLETE;
    }
    Some(p.encode())
}

/// The body of a PAGE or FORM as a host sends it to a client that does not
/// accept `form-state` (spec §4.3): INCOMPLETE added when the stream draws
/// a form in a state other than a new page's ([`flags::FORM_STATE`]), else
/// `None` (send the body as it is). Only the header's flags change: the
/// content hash does not cover them (§4.6).
pub fn without_form_state(body: &[u8]) -> Option<Vec<u8>> {
    let f = u32::from_le_bytes(body.get(4..8)?.try_into().ok()?);
    if f & flags::FORM_STATE == 0 || f & flags::INCOMPLETE != 0 {
        return None;
    }
    let mut out = body.to_vec();
    out[4..8].copy_from_slice(&(f | flags::INCOMPLETE).to_le_bytes());
    Some(out)
}

/// Section tags.
pub mod section {
    pub const MATRICES: u32 = 1;
    pub const PATHS: u32 = 2;
    pub const ITEMS: u32 = 3;
    pub const LINKS: u32 = 4;
    pub const DESTS: u32 = 5;
    pub const UNSUPPORTED: u32 = 6;
    /// The exact origin of every GLYPH (spec §4.2): `u32 n`, then n ×
    /// `f64[2]`, stream space (bp, y up), in item order. Every Typst page
    /// carries it (spec §11.2).
    pub const ORIGINS: u32 = 7;
    /// 3.3 (spec §11.2): the page's metadata, UTF-8 JSON (`engine`,
    /// `number`, `label`, `bleed`, `trim`).
    pub const PAGE_META: u32 = 8;
    /// The exact geometry of every RULE (spec §4.4): `u32 n`, then n ×
    /// `f64[7]`, in item order.
    pub const RULE_GEOMETRY: u32 = 9;
    /// 3.3 (spec §11.3): the page's colour spaces, referenced 1..n by
    /// FILL_COLOR_CS / STROKE_COLOR_CS.
    pub const COLORSPACES: u32 = 10;
    /// The border a viewer draws round each link (spec §4.5): `u32 n`, then
    /// one entry per `LINKS` entry, in its order. Only on a page with a
    /// link whose border is drawn.
    pub const LINK_BORDERS: u32 = 11;
}

/// Item opcodes.
pub mod op {
    pub const GLYPH: u8 = 0x01;
    pub const RULE: u8 = 0x02;
    pub const PATH: u8 = 0x03;
    pub const CLIP: u8 = 0x04;
    pub const IMAGE: u8 = 0x05;
    pub const FORM: u8 = 0x06;
    pub const SAVE: u8 = 0x07;
    pub const RESTORE: u8 = 0x08;
    pub const FILL_COLOR: u8 = 0x09;
    pub const STROKE_COLOR: u8 = 0x0A;
    pub const MATRIX: u8 = 0x0B;
    pub const SPAN: u8 = 0x0C;
    pub const TEXT_RENDER: u8 = 0x0D;
    pub const UNSUPPORTED: u8 = 0x0E;
    /// 3.3, sent only to a client that accepts `color-spaces` (spec §11.3).
    pub const FILL_COLOR_CS: u8 = 0x0F;
    pub const STROKE_COLOR_CS: u8 = 0x10;
    pub const FILL_ALPHA: u8 = 0x11;
    pub const STROKE_ALPHA: u8 = 0x12;
    /// 3.3, sent only to a client that accepts `line-state` (spec §11.4).
    pub const LINE_STATE: u8 = 0x13;
    /// Sent only to a client that accepts `shading` (spec §4.8).
    pub const SHADING: u8 = 0x14;
    /// Sent only to a client that accepts `soft-mask` (spec §4.10).
    pub const SOFT_MASK: u8 = 0x15;
    /// Sent only to a client that accepts `pattern` (spec §4.11).
    pub const FILL_PATTERN: u8 = 0x16;
    /// Sent only to a client that accepts `image-state` (spec §5.2).
    pub const IMAGE_LINE_STATE: u8 = 0x17;
}

/// Unknown column (the node was not made while reading a file line).
pub const NO_COLUMN: u16 = 0xFFFF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleKind {
    /// `re f`: fill the rectangle.
    Fill = 0,
    /// A stroked horizontal line along the rectangle's middle, line width
    /// = its height, butt caps (pdfTeX's rule of at most 1 bp height).
    StrokeH = 1,
    /// A stroked vertical line along the middle, line width = its width.
    StrokeV = 2,
}

impl RuleKind {
    fn from(b: u8) -> Result<RuleKind, String> {
        Ok(match b {
            0 => RuleKind::Fill,
            1 => RuleKind::StrokeH,
            2 => RuleKind::StrokeV,
            _ => return Err(format!("unknown rule kind {b}")),
        })
    }
}

/// A colour: DeviceGray (1), DeviceRGB (3) or DeviceCMYK (4) components.
#[derive(Clone, Debug, PartialEq)]
pub struct Color(pub Vec<f64>);

/// Later minor versions add items for clients that accept them (spec §3,
/// §11.7), so a match outside this crate needs a wildcard arm.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Item {
    /// Glyph `code` of font resource `font`, origin at (x, y) sp, drawn
    /// with the current glyph matrix, fill colour and text render mode.
    /// `col` is the source column (see `Span`), or [`NO_COLUMN`].
    Glyph {
        font: u16,
        code: u16,
        x: i32,
        y: i32,
        col: u16,
    },
    /// A rule: left x, top y, width, height (sp), painted with the fill
    /// colour (`Fill`) or the stroke colour (the stroked kinds).
    Rule {
        kind: RuleKind,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    },
    /// Paint path `n` of the PATHS section.
    Path(u32),
    /// Intersect the clip with path `n` (until the matching `Restore`).
    Clip(u32),
    /// Draw image resource `id` with matrix `m` (maps the unit square).
    Image {
        id: u32,
        matrix: u32,
    },
    /// Draw form `id` with matrix `m` (maps the form's PDF space).
    Form {
        id: u32,
        matrix: u32,
    },
    Save,
    Restore,
    FillColor(Color),
    StrokeColor(Color),
    /// The glyph matrix for the following glyphs: entries a, b, c, d of
    /// matrix `n` map text space (1 unit = 1 em) to PDF space.
    Matrix(u32),
    /// The source span of the following items (0 = none).
    Span(u32),
    /// PDF text render mode (0 fill, 1 stroke, 2 fill+stroke, 3 invisible).
    TextRender(u8),
    /// Something at this point was not expressed: entry `n` of UNSUPPORTED.
    Unsupported(u32),
    /// 3.3: the fill colour in colour space `cs` (1-based, COLORSPACES).
    FillColorCs {
        cs: u32,
        color: Color,
    },
    /// 3.3: the stroke colour in colour space `cs`.
    StrokeColorCs {
        cs: u32,
        color: Color,
    },
    /// 3.3: constant fill alpha (the PDF's `ca`).
    FillAlpha(f64),
    /// 3.3: constant stroke alpha (the PDF's `CA`).
    StrokeAlpha(f64),
    /// 3.3: the line state for stroked glyphs (text render modes 1, 2):
    /// their pen in stream space (spec §11.4).
    LineState(Box<Stroke>),
    /// The line state an included PDF page (an IMAGE of type `pdf`) drawn
    /// after it starts from, as the PDF's `w`, `J`, `j`, `M`, `d` set it:
    /// in user space, which the page's form space is under the IMAGE's
    /// matrix (spec §5.2, `image-state`). Graphics state; not LINE_STATE.
    ImageLineState(Box<Stroke>),
    /// Paint the clip with a PDF shading (`sh`, spec §4.8): `dict` is the
    /// shading dictionary as the PDF has it, `matrix` the CTM at `sh` (it
    /// maps the shading's space to stream space).
    Shading {
        matrix: u32,
        dict: Vec<u8>,
    },
    /// From here on, what is painted is masked by the luminosity of FORM
    /// `form` drawn under `matrix` on black (an ExtGState's `/SMask` with
    /// `/S /Luminosity`, spec §4.10); graphics state.
    SoftMask {
        form: u32,
        matrix: u32,
    },
    /// The fill colour is a tiling pattern (spec §4.11).
    FillPattern(Box<FillPattern>),
}

// A page has thousands of glyphs, and a host keeps its document's pages: the
// wide items are boxed.
const _: () = assert!(std::mem::size_of::<Item>() <= 32);

/// A tiling pattern (spec §4.11): its stream dictionary and its cell's
/// content stream, as the PDF has them, and the colour an uncoloured one
/// (`/PaintType 2`) paints in, DeviceGray, DeviceRGB or DeviceCMYK by its
/// length (empty for a coloured one).
#[derive(Clone, Debug, PartialEq)]
pub struct FillPattern {
    pub dict: Vec<u8>,
    pub content: Vec<u8>,
    pub color: Vec<f64>,
}

/// Alternate spaces of a Separation (spec §11.3): the Device spaces by
/// component count; any other value is an ICCBased entry of COLORSPACES.
pub mod alternate {
    pub const DEVICE_GRAY: u32 = 0x8000_0001;
    pub const DEVICE_RGB: u32 = 0x8000_0003;
    pub const DEVICE_CMYK: u32 = 0x8000_0004;
}

/// A 3.3 colour space (spec §11.3).
#[derive(Clone, Debug, PartialEq)]
pub enum ColorSpace {
    /// ICCBased: `n` components (1, 3 or 4) and the profile's bytes.
    Icc { n: u8, profile: Vec<u8> },
    /// Separation: the colorant, the alternate space ([`alternate`] or a
    /// 1-based ICCBased entry before this one), and the Type 2 tint
    /// transform `c0 + t^e (c1 - c0)`.
    Separation {
        name: String,
        alternate: u32,
        c0: Vec<f64>,
        c1: Vec<f64>,
        e: f64,
    },
}

impl ColorSpace {
    /// Components a colour in this space has.
    pub fn components(&self) -> usize {
        match self {
            ColorSpace::Icc { n, .. } => *n as usize,
            ColorSpace::Separation { .. } => 1,
        }
    }
}

/// Stroke parameters of a path.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub width: f64,
    pub cap: u8,
    pub join: u8,
    pub miter: f64,
    pub dash: Vec<f64>,
    pub phase: f64,
}

/// Path segment.
#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    Move(f64, f64),
    Line(f64, f64),
    Curve(f64, f64, f64, f64, f64, f64),
    Close,
}

/// Paint bits.
pub mod paint {
    pub const FILL: u8 = 1;
    pub const FILL_EVEN_ODD: u8 = 2;
    pub const STROKE: u8 = 4;
    pub const CLIP: u8 = 8;
    pub const CLIP_EVEN_ODD: u8 = 16;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    /// [`paint`] bits.
    pub paint: u8,
    /// The CTM (index into MATRICES; 0 = identity), mapping the segments'
    /// user space to PDF space.
    pub matrix: u32,
    pub stroke: Option<Stroke>,
    pub segs: Vec<Seg>,
}

/// A link annotation's action.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkKind {
    /// `goto name{..}`: a named destination.
    GotoName = 1,
    /// `goto num N`: a numbered destination (data: decimal).
    GotoNum = 2,
    /// `goto page N {..}` (data: "N" then the destination spec).
    GotoPage = 3,
    /// A URI (`user{/S/URI/URI(..)}`), data: the URI bytes.
    Uri = 4,
    /// Any other action: the action dictionary as pdfTeX writes it.
    Raw = 5,
    /// An article thread.
    Thread = 6,
}

impl LinkKind {
    fn from(b: u8) -> LinkKind {
        match b {
            1 => LinkKind::GotoName,
            2 => LinkKind::GotoNum,
            3 => LinkKind::GotoPage,
            4 => LinkKind::Uri,
            6 => LinkKind::Thread,
            _ => LinkKind::Raw,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    /// Rectangle (sp, y down): left, top, right, bottom.
    pub rect: [i32; 4],
    pub span: u32,
    pub kind: LinkKind,
    /// A file (`goto file(..)`), when the action names one.
    pub file: Vec<u8>,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dest {
    /// true: `name` is a name; false: a decimal number.
    pub named: bool,
    pub name: Vec<u8>,
    /// 0 xyz, 1 fit, 2 fith, 3 fitv, 4 fitb, 5 fitbh, 6 fitbv, 7 fitr.
    pub kind: u8,
    /// left, top, right, bottom (sp, y down): xyz has left/top, fith and
    /// fitbh top, fitv and fitbv left, fitr all four; the others are 0.
    pub rect: [i32; 4],
    /// xyz zoom in thousandths (0 = keep; 0 for the other kinds).
    pub zoom: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamKind {
    Page,
    Form,
}

/// A decoded page or form.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub kind: StreamKind,
    /// Page: 0-based ship-out index. Form: the form's id (pdfTeX's `/Fm` n).
    pub index: u32,
    pub flags: u32,
    /// Page: TeX's page width and height (sp). Form: box width and
    /// height + depth.
    pub width: i32,
    pub height: i32,
    /// \count0..\count9 at ship-out (pages; zero for forms).
    pub counts: [i32; 10],
    /// The PDF box: MediaBox (page) or BBox (form), in bp.
    pub pdf_box: [f64; 4],
    pub hash: [u8; 32],
    /// Matrices 1..=n (index 0 is the identity and is not stored).
    pub matrices: Vec<[f64; 6]>,
    pub paths: Vec<Path>,
    pub items: Vec<Item>,
    pub links: Vec<Link>,
    pub dests: Vec<Dest>,
    pub unsupported: Vec<String>,
    /// The exact origin (X, Y) of each GLYPH item, in item order, in stream
    /// space (bp, y up): the PDF's origin, of which the item's (x, y) is the
    /// sp rounding. Empty when the writer did not send ORIGINS; otherwise
    /// exactly one per GLYPH (a decoder refuses any other count).
    pub origins: Vec<[f64; 2]>,
    /// The geometry the PDF draws each RULE item with, in item order:
    /// `[e, f, x, y, w, h, 0]` for a FILL (`x y w h re` under the CTM's
    /// translation e, f), `[e, f, x0, y0, x1, y1, lw]` for a stroked rule
    /// (`x0 y0 m x1 y1 l`, line width lw); the item's rectangle is its sp
    /// rounding. Empty, or exactly one per RULE (a decoder refuses any
    /// other count).
    pub rule_geometry: Vec<[f64; 7]>,
    /// 3.3: the PAGE_META JSON text (spec §11.2), when the writer sent it.
    pub meta: Option<String>,
    /// 3.3: the COLORSPACES section (spec §11.3), referenced 1..n.
    pub colorspaces: Vec<ColorSpace>,
    /// LINK_BORDERS (spec §4.5): the border a viewer draws round each link,
    /// one per `links` entry. Empty when no link of the page has a border
    /// that is drawn (the section is then not sent); otherwise exactly one
    /// per link (a decoder refuses any other count).
    pub link_borders: Vec<LinkBorder>,
}

impl Page {
    pub fn new(kind: StreamKind, index: u32) -> Page {
        Page {
            kind,
            index,
            flags: 0,
            width: 0,
            height: 0,
            counts: [0; 10],
            pdf_box: [0.0; 4],
            hash: [0; 32],
            matrices: Vec::new(),
            paths: Vec::new(),
            items: Vec::new(),
            links: Vec::new(),
            dests: Vec::new(),
            unsupported: Vec::new(),
            origins: Vec::new(),
            rule_geometry: Vec::new(),
            meta: None,
            colorspaces: Vec::new(),
            link_borders: Vec::new(),
        }
    }

    /// Matrix `n` (0 = identity).
    pub fn matrix(&self, n: u32) -> [f64; 6] {
        if n == 0 {
            [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]
        } else {
            self.matrices
                .get(n as usize - 1)
                .copied()
                .unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0])
        }
    }

    /// Encode the body. The header's `hash` is written as given.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(256 + self.items.len() * 16);
        out.put_u32(self.index);
        out.put_u32(self.flags);
        out.put_i32(self.width);
        out.put_i32(self.height);
        for c in self.counts {
            out.put_i32(c);
        }
        for v in self.pdf_box {
            out.put_f64(v);
        }
        out.extend_from_slice(&self.hash);
        let mut sections: Vec<(u32, Vec<u8>)> = vec![
            (section::MATRICES, self.enc_matrices()),
            (section::PATHS, self.enc_paths()),
            (section::ITEMS, self.enc_items(false)),
            (section::LINKS, self.enc_links()),
            (section::DESTS, self.enc_dests()),
            (section::UNSUPPORTED, self.enc_unsupported()),
        ];
        if !self.origins.is_empty() {
            sections.push((section::ORIGINS, self.enc_origins()));
        }
        if !self.rule_geometry.is_empty() {
            sections.push((section::RULE_GEOMETRY, self.enc_rule_geometry()));
        }
        if let Some(m) = &self.meta {
            sections.push((section::PAGE_META, m.as_bytes().to_vec()));
        }
        if !self.colorspaces.is_empty() {
            sections.push((section::COLORSPACES, self.enc_colorspaces()));
        }
        if !self.link_borders.is_empty() {
            sections.push((section::LINK_BORDERS, self.enc_link_borders()));
        }
        // The body is kept (the host's page cache holds every page's), so it
        // gets the bytes it needs, not the slack of a doubled vector.
        out.reserve_exact(4 + sections.iter().map(|(_, d)| 8 + d.len()).sum::<usize>());
        out.put_u32(sections.len() as u32);
        for (tag, data) in sections {
            out.put_u32(tag);
            out.put_u32(data.len() as u32);
            out.extend_from_slice(&data);
        }
        out
    }

    fn enc_colorspaces(&self) -> Vec<u8> {
        let mut o = Vec::new();
        o.put_u32(self.colorspaces.len() as u32);
        for cs in &self.colorspaces {
            match cs {
                ColorSpace::Icc { n, profile } => {
                    o.put_u8(1);
                    o.put_u8(*n);
                    o.put_u32(profile.len() as u32);
                    o.extend_from_slice(profile);
                }
                ColorSpace::Separation {
                    name,
                    alternate,
                    c0,
                    c1,
                    e,
                } => {
                    o.put_u8(2);
                    let b = name.as_bytes();
                    let n = b.len().min(u16::MAX as usize);
                    o.put_u16(n as u16);
                    o.extend_from_slice(&b[..n]);
                    o.put_u32(*alternate);
                    // The tint transform's two ends have the alternate's
                    // component count each (spec §11.3).
                    assert_eq!(c0.len(), c1.len(), "Separation c0 and c1 differ in length");
                    o.put_u8(c0.len() as u8);
                    for v in c0.iter().chain(c1) {
                        o.put_f64(*v);
                    }
                    o.put_f64(*e);
                }
            }
        }
        o
    }

    fn enc_matrices(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(4 + self.matrices.len() * 48);
        o.put_u32(self.matrices.len() as u32);
        for m in &self.matrices {
            for v in m {
                o.put_f64(*v);
            }
        }
        o
    }

    fn enc_paths(&self) -> Vec<u8> {
        let mut o = Vec::new();
        o.put_u32(self.paths.len() as u32);
        for p in &self.paths {
            o.put_u8(p.paint);
            o.put_u32(p.matrix);
            if p.paint & paint::STROKE != 0 {
                let s = p.stroke.clone().unwrap_or(Stroke {
                    width: 1.0,
                    cap: 0,
                    join: 0,
                    miter: 10.0,
                    dash: vec![],
                    phase: 0.0,
                });
                enc_stroke(&mut o, &s);
            }
            o.put_u32(p.segs.len() as u32);
            for s in &p.segs {
                match s {
                    Seg::Move(x, y) => {
                        o.put_u8(0);
                        o.put_f64(*x);
                        o.put_f64(*y);
                    }
                    Seg::Line(x, y) => {
                        o.put_u8(1);
                        o.put_f64(*x);
                        o.put_f64(*y);
                    }
                    Seg::Curve(a, b, c, d, e, f) => {
                        o.put_u8(2);
                        for v in [a, b, c, d, e, f] {
                            o.put_f64(*v);
                        }
                    }
                    Seg::Close => o.put_u8(3),
                }
            }
        }
        o
    }

    /// The ITEMS section. With `for_hash`, spans and columns are left out
    /// (they locate the source; they do not change what is drawn).
    fn enc_items(&self, for_hash: bool) -> Vec<u8> {
        let mut o = Vec::with_capacity(self.items.len() * 15);
        for it in &self.items {
            match it {
                Item::Glyph {
                    font,
                    code,
                    x,
                    y,
                    col,
                } => {
                    o.put_u8(op::GLYPH);
                    o.put_u16(*font);
                    o.put_u16(*code);
                    o.put_i32(*x);
                    o.put_i32(*y);
                    o.put_u16(if for_hash { 0 } else { *col });
                }
                Item::Rule { kind, x, y, w, h } => {
                    o.put_u8(op::RULE);
                    o.put_u8(*kind as u8);
                    o.put_i32(*x);
                    o.put_i32(*y);
                    o.put_i32(*w);
                    o.put_i32(*h);
                }
                Item::Path(n) => {
                    o.put_u8(op::PATH);
                    o.put_u32(*n);
                }
                Item::Clip(n) => {
                    o.put_u8(op::CLIP);
                    o.put_u32(*n);
                }
                Item::Image { id, matrix } => {
                    o.put_u8(op::IMAGE);
                    o.put_u32(*id);
                    o.put_u32(*matrix);
                }
                Item::Form { id, matrix } => {
                    o.put_u8(op::FORM);
                    o.put_u32(*id);
                    o.put_u32(*matrix);
                }
                Item::Save => o.put_u8(op::SAVE),
                Item::Restore => o.put_u8(op::RESTORE),
                Item::FillColor(c) | Item::StrokeColor(c) => {
                    o.put_u8(if matches!(it, Item::FillColor(_)) {
                        op::FILL_COLOR
                    } else {
                        op::STROKE_COLOR
                    });
                    o.put_u8(c.0.len() as u8);
                    for v in &c.0 {
                        o.put_f64(*v);
                    }
                }
                Item::Matrix(n) => {
                    o.put_u8(op::MATRIX);
                    o.put_u32(*n);
                }
                Item::Span(n) => {
                    if !for_hash {
                        o.put_u8(op::SPAN);
                        o.put_u32(*n);
                    }
                }
                Item::TextRender(m) => {
                    o.put_u8(op::TEXT_RENDER);
                    o.put_u8(*m);
                }
                Item::Unsupported(n) => {
                    o.put_u8(op::UNSUPPORTED);
                    o.put_u32(*n);
                }
                Item::FillColorCs { cs, color } | Item::StrokeColorCs { cs, color } => {
                    o.put_u8(if matches!(it, Item::FillColorCs { .. }) {
                        op::FILL_COLOR_CS
                    } else {
                        op::STROKE_COLOR_CS
                    });
                    o.put_u32(*cs);
                    o.put_u8(color.0.len() as u8);
                    for v in &color.0 {
                        o.put_f64(*v);
                    }
                }
                Item::FillAlpha(a) => {
                    o.put_u8(op::FILL_ALPHA);
                    o.put_f64(*a);
                }
                Item::StrokeAlpha(a) => {
                    o.put_u8(op::STROKE_ALPHA);
                    o.put_f64(*a);
                }
                Item::LineState(s) => {
                    o.put_u8(op::LINE_STATE);
                    enc_stroke(&mut o, s);
                }
                Item::ImageLineState(s) => {
                    o.put_u8(op::IMAGE_LINE_STATE);
                    enc_stroke(&mut o, s);
                }
                Item::Shading { matrix, dict } => {
                    o.put_u8(op::SHADING);
                    o.put_u32(*matrix);
                    o.put_u32(dict.len() as u32);
                    o.extend_from_slice(dict);
                }
                Item::SoftMask { form, matrix } => {
                    o.put_u8(op::SOFT_MASK);
                    o.put_u32(*form);
                    o.put_u32(*matrix);
                }
                Item::FillPattern(p) => {
                    o.put_u8(op::FILL_PATTERN);
                    o.put_u32(p.dict.len() as u32);
                    o.extend_from_slice(&p.dict);
                    o.put_u32(p.content.len() as u32);
                    o.extend_from_slice(&p.content);
                    o.put_u8(p.color.len() as u8);
                    for &c in &p.color {
                        o.put_f64(c);
                    }
                }
            }
        }
        o
    }

    fn enc_origins(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(4 + self.origins.len() * 16);
        o.put_u32(self.origins.len() as u32);
        for [x, y] in &self.origins {
            o.put_f64(*x);
            o.put_f64(*y);
        }
        o
    }

    fn enc_rule_geometry(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(4 + self.rule_geometry.len() * 56);
        o.put_u32(self.rule_geometry.len() as u32);
        for g in &self.rule_geometry {
            for v in g {
                o.put_f64(*v);
            }
        }
        o
    }

    /// The number of RULE items.
    pub fn rule_count(&self) -> usize {
        self.items
            .iter()
            .filter(|i| matches!(i, Item::Rule { .. }))
            .count()
    }

    /// The number of GLYPH items.
    pub fn glyph_count(&self) -> usize {
        self.items
            .iter()
            .filter(|i| matches!(i, Item::Glyph { .. }))
            .count()
    }

    fn enc_links(&self) -> Vec<u8> {
        let mut o = Vec::new();
        o.put_u32(self.links.len() as u32);
        for l in &self.links {
            for v in l.rect {
                o.put_i32(v);
            }
            o.put_u32(l.span);
            o.put_u8(l.kind.clone() as u8);
            o.put_u32(l.file.len() as u32);
            o.extend_from_slice(&l.file);
            o.put_u32(l.data.len() as u32);
            o.extend_from_slice(&l.data);
        }
        o
    }

    fn enc_link_borders(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(4 + self.link_borders.len() * 36);
        o.put_u32(self.link_borders.len() as u32);
        for b in &self.link_borders {
            o.put_f64(b.width);
            o.put_u8(b.style);
            o.put_u16(b.dash.len() as u16);
            for d in &b.dash {
                o.put_f64(*d);
            }
            o.put_u8(b.color.len() as u8);
            for c in &b.color {
                o.put_f64(*c);
            }
        }
        o
    }

    /// Sets `link_borders` from one border per link (`borders[i]` is
    /// `links[i]`'s): kept only when some link's border is drawn, so that
    /// a page without one is encoded as before the section existed.
    pub fn set_link_borders(&mut self, borders: Vec<LinkBorder>) {
        debug_assert_eq!(borders.len(), self.links.len());
        self.link_borders = if borders.iter().any(LinkBorder::visible) {
            borders
                .into_iter()
                .map(|b| if b.visible() { b } else { LinkBorder::none() })
                .collect()
        } else {
            Vec::new()
        };
    }

    fn enc_dests(&self) -> Vec<u8> {
        let mut o = Vec::new();
        o.put_u32(self.dests.len() as u32);
        for d in &self.dests {
            o.put_u8(d.named as u8);
            o.put_u32(d.name.len() as u32);
            o.extend_from_slice(&d.name);
            o.put_u8(d.kind);
            for v in d.rect {
                o.put_i32(v);
            }
            o.put_i32(d.zoom);
        }
        o
    }

    fn enc_unsupported(&self) -> Vec<u8> {
        let mut o = Vec::new();
        o.put_u32(self.unsupported.len() as u32);
        for s in &self.unsupported {
            let b = s.as_bytes();
            let n = b.len().min(u16::MAX as usize);
            o.put_u16(n as u16);
            o.extend_from_slice(&b[..n]);
        }
        o
    }

    /// The content hash (spec §4.6): SHA-256 over what is drawn -- the box,
    /// the matrices, paths, items without spans and columns, the
    /// unsupported list, and the key of every font and image the items use
    /// (in order of first use), so that it is stable across compiles and
    /// sessions. Forms are referenced by id; a client caching a page that
    /// draws forms keys it with the forms' own hashes too. LINKS, DESTS and
    /// LINK_BORDERS are not in it: a page's raster does not show them (a
    /// client draws link borders above it, from the frame it holds).
    pub fn content_hash(
        &self,
        font_key: &dyn Fn(u16) -> [u8; 32],
        image_key: &dyn Fn(u32) -> [u8; 32],
    ) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"display-list-v3 content\0");
        h.update(&[(self.kind == StreamKind::Form) as u8]);
        let mut head = Vec::new();
        head.put_i32(self.width);
        head.put_i32(self.height);
        for v in self.pdf_box {
            head.put_f64(v);
        }
        h.update(&head);
        for data in [
            self.enc_matrices(),
            self.enc_paths(),
            self.enc_items(true),
            self.enc_unsupported(),
        ] {
            h.update(&(data.len() as u64).to_le_bytes());
            h.update(&data);
        }
        // Exact geometry moves pixels; a page without it hashes as before.
        if !self.origins.is_empty() {
            let data = self.enc_origins();
            h.update(&(data.len() as u64).to_le_bytes());
            h.update(&data);
        }
        if !self.rule_geometry.is_empty() {
            let data = self.enc_rule_geometry();
            h.update(&(data.len() as u64).to_le_bytes());
            h.update(&data);
        }
        // 3.3 (spec §4.6, §11): the metadata and the colour spaces, when
        // present; a page without them hashes as in 3.2.
        if let Some(m) = &self.meta {
            h.update(&(m.len() as u64).to_le_bytes());
            h.update(m.as_bytes());
        }
        if !self.colorspaces.is_empty() {
            let data = self.enc_colorspaces();
            h.update(&(data.len() as u64).to_le_bytes());
            h.update(&data);
        }
        let mut fonts: Vec<u16> = Vec::new();
        let mut images: Vec<u32> = Vec::new();
        for it in &self.items {
            match it {
                Item::Glyph { font, .. } if !fonts.contains(font) => fonts.push(*font),
                Item::Image { id, .. } if !images.contains(id) => images.push(*id),
                _ => {}
            }
        }
        for f in fonts {
            h.update(&f.to_le_bytes());
            h.update(&font_key(f));
        }
        for i in images {
            h.update(&i.to_le_bytes());
            h.update(&image_key(i));
        }
        h.finish()
    }

    /// Decode a PAGE (`kind` Page) or FORM body.
    pub fn decode(kind: StreamKind, body: &[u8]) -> Result<Page, String> {
        let mut c = Cursor::new(body);
        let mut p = Page::new(kind, c.u32()?);
        p.flags = c.u32()?;
        p.width = c.i32()?;
        p.height = c.i32()?;
        for v in &mut p.counts {
            *v = c.i32()?;
        }
        for v in &mut p.pdf_box {
            *v = c.f64()?;
        }
        p.hash.copy_from_slice(c.take(32)?);
        let n = c.count(8)?;
        for _ in 0..n {
            let tag = c.u32()?;
            let len = c.u32()? as usize;
            let data = c.take(len)?;
            let mut d = Cursor::new(data);
            match tag {
                section::MATRICES => {
                    let n = d.count(48)?;
                    for _ in 0..n {
                        let mut m = [0.0; 6];
                        for v in &mut m {
                            *v = d.f64()?;
                        }
                        p.matrices.push(m);
                    }
                }
                section::PATHS => p.paths = dec_paths(&mut d)?,
                section::ITEMS => p.items = dec_items(&mut d)?,
                section::LINKS => {
                    let n = d.count(29)?;
                    for _ in 0..n {
                        let mut rect = [0; 4];
                        for v in &mut rect {
                            *v = d.i32()?;
                        }
                        let span = d.u32()?;
                        let kind = LinkKind::from(d.u8()?);
                        let fl = d.u32()? as usize;
                        let file = d.take(fl)?.to_vec();
                        let dl = d.u32()? as usize;
                        let data = d.take(dl)?.to_vec();
                        p.links.push(Link {
                            rect,
                            span,
                            kind,
                            file,
                            data,
                        });
                    }
                }
                section::DESTS => {
                    let n = d.count(26)?;
                    for _ in 0..n {
                        let named = d.u8()? != 0;
                        let nl = d.u32()? as usize;
                        let name = d.take(nl)?.to_vec();
                        let kind = d.u8()?;
                        let mut rect = [0; 4];
                        for v in &mut rect {
                            *v = d.i32()?;
                        }
                        let zoom = d.i32()?;
                        p.dests.push(Dest {
                            named,
                            name,
                            kind,
                            rect,
                            zoom,
                        });
                    }
                }
                section::UNSUPPORTED => {
                    let n = d.count(2)?;
                    for _ in 0..n {
                        let l = d.u16()? as usize;
                        p.unsupported
                            .push(String::from_utf8_lossy(d.take(l)?).into_owned());
                    }
                }
                section::ORIGINS => {
                    let n = d.count(16)?;
                    p.origins.reserve(n);
                    for _ in 0..n {
                        p.origins.push([d.f64()?, d.f64()?]);
                    }
                }
                section::RULE_GEOMETRY => {
                    let n = d.count(56)?;
                    p.rule_geometry.reserve(n);
                    for _ in 0..n {
                        let mut g = [0.0; 7];
                        for v in &mut g {
                            *v = d.f64()?;
                        }
                        p.rule_geometry.push(g);
                    }
                }
                section::PAGE_META => {
                    p.meta = Some(
                        std::str::from_utf8(data)
                            .map_err(|_| "PAGE_META is not UTF-8".to_string())?
                            .to_string(),
                    );
                }
                section::COLORSPACES => p.colorspaces = dec_colorspaces(&mut d)?,
                section::LINK_BORDERS => {
                    let n = d.count(12)?;
                    p.link_borders.reserve(n);
                    for _ in 0..n {
                        let width = d.f64()?;
                        if !(width >= 0.0 && width.is_finite()) {
                            return Err(format!("LINK_BORDERS width {width}"));
                        }
                        let style = d.u8()?;
                        let k = d.u16()? as usize;
                        let mut dash = Vec::with_capacity(k.min(d.left() / 8));
                        for _ in 0..k {
                            dash.push(d.f64()?);
                        }
                        let nc = d.u8()?;
                        if !matches!(nc, 0 | 1 | 3 | 4) {
                            return Err(format!("LINK_BORDERS colour with {nc} components"));
                        }
                        let mut color = Vec::with_capacity(nc as usize);
                        for _ in 0..nc {
                            color.push(d.f64()?);
                        }
                        p.link_borders.push(LinkBorder {
                            width,
                            style,
                            dash,
                            color,
                        });
                    }
                }
                _ => {} // a later minor version's section: skipped
            }
        }
        if !p.origins.is_empty() && p.origins.len() != p.glyph_count() {
            return Err(format!(
                "ORIGINS has {} origins for {} glyphs",
                p.origins.len(),
                p.glyph_count()
            ));
        }
        if !p.rule_geometry.is_empty() && p.rule_geometry.len() != p.rule_count() {
            return Err(format!(
                "RULE_GEOMETRY has {} entries for {} rules",
                p.rule_geometry.len(),
                p.rule_count()
            ));
        }
        if !p.link_borders.is_empty() && p.link_borders.len() != p.links.len() {
            return Err(format!(
                "LINK_BORDERS has {} entries for {} links",
                p.link_borders.len(),
                p.links.len()
            ));
        }
        // Every reference must resolve (fail closed).
        for it in &p.items {
            match it {
                Item::Path(n) | Item::Clip(n) if *n as usize >= p.paths.len() => {
                    return Err(format!("item names path {n} of {}", p.paths.len()))
                }
                Item::Matrix(n)
                | Item::Image { matrix: n, .. }
                | Item::Form { matrix: n, .. }
                | Item::SoftMask { matrix: n, .. }
                    if *n as usize > p.matrices.len() =>
                {
                    return Err(format!("item names matrix {n} of {}", p.matrices.len()))
                }
                Item::Unsupported(n) if *n as usize >= p.unsupported.len() => {
                    return Err(format!("item names unsupported entry {n}"))
                }
                Item::FillColorCs { cs, color } | Item::StrokeColorCs { cs, color } => {
                    let space = (*cs as usize)
                        .checked_sub(1)
                        .and_then(|i| p.colorspaces.get(i))
                        .ok_or_else(|| {
                            format!("item names colour space {cs} of {}", p.colorspaces.len())
                        })?;
                    if color.0.len() != space.components() {
                        return Err(format!(
                            "colour of {} components in colour space {cs} of {}",
                            color.0.len(),
                            space.components()
                        ));
                    }
                }
                _ => {}
            }
        }
        for path in &p.paths {
            if path.matrix as usize > p.matrices.len() {
                return Err(format!("path names matrix {}", path.matrix));
            }
        }
        Ok(p)
    }
}

fn enc_stroke(o: &mut Vec<u8>, s: &Stroke) {
    o.put_f64(s.width);
    o.put_u8(s.cap);
    o.put_u8(s.join);
    o.put_f64(s.miter);
    o.put_u16(s.dash.len() as u16);
    for d in &s.dash {
        o.put_f64(*d);
    }
    o.put_f64(s.phase);
}

/// The item opcodes a PAGE or FORM body uses, as a bit set (bit `op`), read
/// without decoding it: the items are stepped over by their sizes, as
/// [`Page::decode`] reads them, and the other sections by their lengths.
/// A forwarder that leaves out the items a client did not accept (spec
/// §11.7) needs only this where none of those are used. `Err` where the
/// body is not read so (the caller decodes it).
pub fn item_ops(body: &[u8]) -> Result<u64, String> {
    let mut c = Cursor::new(body);
    // index, flags, width, height, \count0..9, the PDF box, the hash
    c.take(4 * 4 + 10 * 4 + 4 * 8 + 32)?;
    let n = c.count(8)?;
    let mut ops = 0u64;
    for _ in 0..n {
        let tag = c.u32()?;
        let len = c.u32()? as usize;
        let data = c.take(len)?;
        if tag != section::ITEMS {
            continue;
        }
        let mut d = Cursor::new(data);
        while d.left() > 0 {
            let o = d.u8()?;
            ops |= 1u64 << (o & 63);
            let skip = match o {
                op::GLYPH => 14,
                op::RULE => 17,
                op::PATH | op::CLIP | op::MATRIX | op::SPAN | op::UNSUPPORTED => 4,
                op::IMAGE | op::FORM | op::SOFT_MASK => 8,
                op::SAVE | op::RESTORE => 0,
                op::TEXT_RENDER => 1,
                op::FILL_ALPHA | op::STROKE_ALPHA => 8,
                op::FILL_COLOR | op::STROKE_COLOR | op::FILL_COLOR_CS | op::STROKE_COLOR_CS => {
                    if matches!(o, op::FILL_COLOR_CS | op::STROKE_COLOR_CS) {
                        d.u32()?;
                    }
                    let k = d.u8()?;
                    if !matches!(k, 1 | 3 | 4) {
                        return Err(format!("colour with {k} components"));
                    }
                    8 * k as usize
                }
                op::FILL_PATTERN => {
                    let n = d.u32()? as usize;
                    d.take(n)?;
                    let n = d.u32()? as usize;
                    d.take(n)?;
                    let k = d.u8()?;
                    if !matches!(k, 0 | 1 | 3 | 4) {
                        return Err(format!("pattern colour with {k} components"));
                    }
                    8 * k as usize
                }
                op::LINE_STATE | op::IMAGE_LINE_STATE => {
                    // width, cap, join, miter, the dashes, the phase
                    d.take(8 + 1 + 1 + 8)?;
                    let nd = d.u16()? as usize;
                    8 * nd + 8
                }
                op::SHADING => {
                    d.u32()?;
                    d.u32()? as usize
                }
                _ => return Err(format!("unknown item opcode {o:#04x} at byte {}", d.i - 1)),
            };
            d.take(skip)?;
        }
    }
    Ok(ops)
}

/// The reason a stream gives for a `sh` it does not send (spec §4.7).
pub const SH_UNSUPPORTED: &str = "sh";

/// `body` (a PAGE or FORM) for a reader that does not accept `shading`
/// (spec §4.8): each SHADING item becomes an UNSUPPORTED one, `sh`, and the
/// stream is INCOMPLETE, as for a writer without SHADING. The content hash
/// stays: it names the full stream, of which this is a function. `None`
/// when the body has no SHADING (or does not decode: sent as it is).
pub fn without_shadings(kind: StreamKind, body: &[u8]) -> Option<Vec<u8>> {
    without(kind, body, 1u64 << op::SHADING, SH_UNSUPPORTED, |i| {
        matches!(i, Item::Shading { .. })
    })
}

/// The reason a stream gives for a `gs` it does not send (spec §4.7).
pub const GS_UNSUPPORTED: &str = "gs";

/// `body` for a reader that accepts neither `alpha` nor `color-spaces`
/// (spec §11.3, §4.9): each FILL_ALPHA and STROKE_ALPHA item becomes an
/// UNSUPPORTED one, `gs`, and the stream is INCOMPLETE, as
/// [`without_shadings`] does.
pub fn without_alpha(kind: StreamKind, body: &[u8]) -> Option<Vec<u8>> {
    let ops = 1u64 << op::FILL_ALPHA | 1u64 << op::STROKE_ALPHA;
    without(kind, body, ops, GS_UNSUPPORTED, |i| {
        matches!(i, Item::FillAlpha(_) | Item::StrokeAlpha(_))
    })
}

/// The reason a stream gives for a soft mask it does not send (§4.10).
pub const SMASK_UNSUPPORTED: &str = "gs /SMask";

/// The reason a stream gives for stroked glyphs whose pen it does not send.
pub const PEN_UNSUPPORTED: &str = "stroked text with a line state (LINE_STATE)";

/// `body` for a reader that does not accept `line-state` (spec §11.4):
/// each LINE_STATE item becomes an UNSUPPORTED one, as for a writer
/// without LINE_STATE.
pub fn without_line_state(kind: StreamKind, body: &[u8]) -> Option<Vec<u8>> {
    without(kind, body, 1u64 << op::LINE_STATE, PEN_UNSUPPORTED, |i| {
        matches!(i, Item::LineState(_))
    })
}

/// The reason a stream gives for a fill in a pattern it does not send.
pub const PATTERN_UNSUPPORTED: &str = "fill colour space";

/// `body` for a reader that does not accept `pattern` (spec §4.11): each
/// FILL_PATTERN item becomes an UNSUPPORTED one, `fill colour space`, as
/// for a writer without FILL_PATTERN.
pub fn without_patterns(kind: StreamKind, body: &[u8]) -> Option<Vec<u8>> {
    without(
        kind,
        body,
        1u64 << op::FILL_PATTERN,
        PATTERN_UNSUPPORTED,
        |i| matches!(i, Item::FillPattern(_)),
    )
}

/// Whether a FILL_PATTERN's pattern is a shading pattern (spec §4.11): its
/// dictionary, as the host writes it, starts `<< /PatternType 2`.
pub fn is_shading_pattern(dict: &[u8]) -> bool {
    dict.starts_with(b"<< /PatternType 2 ")
}

/// `body` for a reader that does not accept `shading-pattern` (spec
/// §4.11): each FILL_PATTERN of a shading pattern becomes an UNSUPPORTED
/// item, `fill colour space`, as for a writer without them; tiling ones
/// stay.
pub fn without_shading_patterns(kind: StreamKind, body: &[u8]) -> Option<Vec<u8>> {
    let p = Page::decode(kind, body).ok()?;
    let any = p
        .items
        .iter()
        .any(|i| matches!(i, Item::FillPattern(p) if is_shading_pattern(&p.dict)));
    if !any {
        return None;
    }
    without(
        kind,
        body,
        1u64 << op::FILL_PATTERN,
        PATTERN_UNSUPPORTED,
        |i| matches!(i, Item::FillPattern(p) if is_shading_pattern(&p.dict)),
    )
}

/// `body` for a reader that does not accept `soft-mask` (spec §4.10): each
/// SOFT_MASK item becomes an UNSUPPORTED one, `gs /SMask`, as
/// [`without_shadings`] does.
pub fn without_soft_masks(kind: StreamKind, body: &[u8]) -> Option<Vec<u8>> {
    without(kind, body, 1u64 << op::SOFT_MASK, SMASK_UNSUPPORTED, |i| {
        matches!(i, Item::SoftMask { .. })
    })
}

/// `body` with each item `hit` takes (of opcodes `ops`) UNSUPPORTED
/// `reason`, INCOMPLETE, the content hash kept; `None` when it has none.
fn without(
    kind: StreamKind,
    body: &[u8],
    ops: u64,
    reason: &str,
    hit: fn(&Item) -> bool,
) -> Option<Vec<u8>> {
    if item_ops(body).ok()? & ops == 0 {
        return None;
    }
    let mut p = Page::decode(kind, body).ok()?;
    let k = match p.unsupported.iter().position(|u| u == reason) {
        Some(k) => k,
        None => {
            p.unsupported.push(reason.to_string());
            p.unsupported.len() - 1
        }
    } as u32;
    for it in p.items.iter_mut() {
        if hit(it) {
            *it = Item::Unsupported(k);
        }
    }
    p.flags |= flags::INCOMPLETE;
    Some(p.encode())
}

fn dec_stroke(d: &mut Cursor) -> Result<Stroke, String> {
    let width = d.f64()?;
    let cap = d.u8()?;
    let join = d.u8()?;
    let miter = d.f64()?;
    let nd = d.u16()? as usize;
    let mut dash = Vec::with_capacity(nd);
    for _ in 0..nd {
        dash.push(d.f64()?);
    }
    let phase = d.f64()?;
    Ok(Stroke {
        width,
        cap,
        join,
        miter,
        dash,
        phase,
    })
}

fn dec_colorspaces(d: &mut Cursor) -> Result<Vec<ColorSpace>, String> {
    let n = d.count(2)?;
    let mut out: Vec<ColorSpace> = Vec::with_capacity(n);
    for i in 0..n {
        out.push(match d.u8()? {
            1 => {
                let n = d.u8()?;
                if !matches!(n, 1 | 3 | 4) {
                    return Err(format!("ICCBased colour space of {n} components"));
                }
                let len = d.u32()? as usize;
                ColorSpace::Icc {
                    n,
                    profile: d.take(len)?.to_vec(),
                }
            }
            2 => {
                let len = d.u16()? as usize;
                let name = String::from_utf8_lossy(d.take(len)?).into_owned();
                let alternate = d.u32()?;
                let comps = match alternate {
                    alternate::DEVICE_GRAY => 1,
                    alternate::DEVICE_RGB => 3,
                    alternate::DEVICE_CMYK => 4,
                    a => match (a as usize).checked_sub(1).and_then(|j| out.get(j)) {
                        Some(ColorSpace::Icc { n, .. }) if (a as usize) <= i => *n as usize,
                        _ => return Err(format!("Separation alternate {a:#x} is not a space")),
                    },
                };
                let m = d.u8()? as usize;
                if m != comps {
                    return Err(format!("Separation tint of {m} components for {comps}"));
                }
                let mut c0 = Vec::with_capacity(m);
                let mut c1 = Vec::with_capacity(m);
                for _ in 0..m {
                    c0.push(d.f64()?);
                }
                for _ in 0..m {
                    c1.push(d.f64()?);
                }
                ColorSpace::Separation {
                    name,
                    alternate,
                    c0,
                    c1,
                    e: d.f64()?,
                }
            }
            k => return Err(format!("unknown colour space kind {k}")),
        });
    }
    Ok(out)
}

fn dec_paths(d: &mut Cursor) -> Result<Vec<Path>, String> {
    let n = d.count(9)?;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let paint = d.u8()?;
        let matrix = d.u32()?;
        let stroke = if paint & paint::STROKE != 0 {
            Some(dec_stroke(d)?)
        } else {
            None
        };
        let ns = d.count(1)?;
        let mut segs = Vec::with_capacity(ns);
        for _ in 0..ns {
            segs.push(match d.u8()? {
                0 => Seg::Move(d.f64()?, d.f64()?),
                1 => Seg::Line(d.f64()?, d.f64()?),
                2 => Seg::Curve(d.f64()?, d.f64()?, d.f64()?, d.f64()?, d.f64()?, d.f64()?),
                3 => Seg::Close,
                o => return Err(format!("unknown path segment {o}")),
            });
        }
        out.push(Path {
            paint,
            matrix,
            stroke,
            segs,
        });
    }
    Ok(out)
}

fn dec_items(d: &mut Cursor) -> Result<Vec<Item>, String> {
    let mut out = Vec::with_capacity(d.left() / 12);
    while d.left() > 0 {
        let o = d.u8()?;
        out.push(match o {
            op::GLYPH => Item::Glyph {
                font: d.u16()?,
                code: d.u16()?,
                x: d.i32()?,
                y: d.i32()?,
                col: d.u16()?,
            },
            op::RULE => Item::Rule {
                kind: RuleKind::from(d.u8()?)?,
                x: d.i32()?,
                y: d.i32()?,
                w: d.i32()?,
                h: d.i32()?,
            },
            op::PATH => Item::Path(d.u32()?),
            op::CLIP => Item::Clip(d.u32()?),
            op::IMAGE => Item::Image {
                id: d.u32()?,
                matrix: d.u32()?,
            },
            op::FORM => Item::Form {
                id: d.u32()?,
                matrix: d.u32()?,
            },
            op::SAVE => Item::Save,
            op::RESTORE => Item::Restore,
            op::FILL_COLOR | op::STROKE_COLOR => {
                let n = d.u8()?;
                if !matches!(n, 1 | 3 | 4) {
                    return Err(format!("colour with {n} components"));
                }
                let mut v = Vec::with_capacity(n as usize);
                for _ in 0..n {
                    v.push(d.f64()?);
                }
                if o == op::FILL_COLOR {
                    Item::FillColor(Color(v))
                } else {
                    Item::StrokeColor(Color(v))
                }
            }
            op::MATRIX => Item::Matrix(d.u32()?),
            op::SPAN => Item::Span(d.u32()?),
            op::TEXT_RENDER => Item::TextRender(d.u8()?),
            op::UNSUPPORTED => Item::Unsupported(d.u32()?),
            op::FILL_COLOR_CS | op::STROKE_COLOR_CS => {
                let cs = d.u32()?;
                let n = d.u8()?;
                if !matches!(n, 1 | 3 | 4) {
                    return Err(format!("colour with {n} components"));
                }
                let mut v = Vec::with_capacity(n as usize);
                for _ in 0..n {
                    v.push(d.f64()?);
                }
                let color = Color(v);
                if o == op::FILL_COLOR_CS {
                    Item::FillColorCs { cs, color }
                } else {
                    Item::StrokeColorCs { cs, color }
                }
            }
            op::FILL_ALPHA => Item::FillAlpha(d.f64()?),
            op::STROKE_ALPHA => Item::StrokeAlpha(d.f64()?),
            op::LINE_STATE => Item::LineState(Box::new(dec_stroke(d)?)),
            op::IMAGE_LINE_STATE => Item::ImageLineState(Box::new(dec_stroke(d)?)),
            op::SHADING => {
                let matrix = d.u32()?;
                let n = d.u32()? as usize;
                Item::Shading {
                    matrix,
                    dict: d.take(n)?.to_vec(),
                }
            }
            op::SOFT_MASK => Item::SoftMask {
                form: d.u32()?,
                matrix: d.u32()?,
            },
            op::FILL_PATTERN => {
                let n = d.u32()? as usize;
                let dict = d.take(n)?.to_vec();
                let n = d.u32()? as usize;
                let content = d.take(n)?.to_vec();
                let k = d.u8()?;
                if !matches!(k, 0 | 1 | 3 | 4) {
                    return Err(format!("pattern colour with {k} components"));
                }
                let mut color = Vec::with_capacity(k as usize);
                for _ in 0..k {
                    color.push(d.f64()?);
                }
                Item::FillPattern(Box::new(FillPattern {
                    dict,
                    content,
                    color,
                }))
            }
            _ => return Err(format!("unknown item opcode {o:#04x} at byte {}", d.i - 1)),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The opcodes of `items`, as `item_ops` gives them.
    fn ops_of(items: &[Item]) -> u64 {
        items.iter().fold(0, |m, it| {
            m | 1u64
                << match it {
                    Item::Glyph { .. } => op::GLYPH,
                    Item::Rule { .. } => op::RULE,
                    Item::Path(_) => op::PATH,
                    Item::Clip(_) => op::CLIP,
                    Item::Image { .. } => op::IMAGE,
                    Item::Form { .. } => op::FORM,
                    Item::Save => op::SAVE,
                    Item::Restore => op::RESTORE,
                    Item::FillColor(_) => op::FILL_COLOR,
                    Item::StrokeColor(_) => op::STROKE_COLOR,
                    Item::Matrix(_) => op::MATRIX,
                    Item::Span(_) => op::SPAN,
                    Item::TextRender(_) => op::TEXT_RENDER,
                    Item::Unsupported(_) => op::UNSUPPORTED,
                    Item::FillColorCs { .. } => op::FILL_COLOR_CS,
                    Item::StrokeColorCs { .. } => op::STROKE_COLOR_CS,
                    Item::FillAlpha(_) => op::FILL_ALPHA,
                    Item::StrokeAlpha(_) => op::STROKE_ALPHA,
                    Item::LineState(_) => op::LINE_STATE,
                    Item::ImageLineState(_) => op::IMAGE_LINE_STATE,
                    Item::Shading { .. } => op::SHADING,
                    Item::SoftMask { .. } => op::SOFT_MASK,
                    Item::FillPattern(_) => op::FILL_PATTERN,
                }
        })
    }

    /// SHADING (spec §4.8) round-trips, and a reader without `shading`
    /// gets it as an UNSUPPORTED `sh` in an INCOMPLETE stream.
    #[test]
    fn shadings_and_a_reader_without_them() {
        let dict = b"<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 1 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >>".to_vec();
        let mut p = Page::new(StreamKind::Form, 7);
        p.matrices.push([1.0, 0.0, 0.0, 1.0, 5.0, 6.0]);
        p.unsupported.push("gs".into());
        p.items = vec![
            Item::Save,
            Item::Shading {
                matrix: 1,
                dict: dict.clone(),
            },
            Item::Restore,
            Item::Shading { matrix: 1, dict },
        ];
        p.hash = [9; 32];
        let body = p.encode();
        assert_eq!(Page::decode(StreamKind::Form, &body).unwrap(), p);
        assert_eq!(item_ops(&body), Ok(ops_of(&p.items)));
        let plain = without_shadings(StreamKind::Form, &body).unwrap();
        let q = Page::decode(StreamKind::Form, &plain).unwrap();
        assert_eq!(q.flags, flags::INCOMPLETE);
        assert_eq!(q.unsupported, vec!["gs".to_string(), "sh".to_string()]);
        assert_eq!(
            q.items,
            vec![
                Item::Save,
                Item::Unsupported(1),
                Item::Restore,
                Item::Unsupported(1)
            ]
        );
        assert_eq!(q.hash, p.hash);
        // Without SHADING, nothing to change.
        p.items.retain(|i| !matches!(i, Item::Shading { .. }));
        assert_eq!(without_shadings(StreamKind::Form, &p.encode()), None);
    }

    #[test]
    fn alpha_and_a_reader_without_it() {
        let mut p = Page::new(StreamKind::Page, 2);
        p.unsupported.push("gs".into());
        p.items = vec![
            Item::Save,
            Item::FillAlpha(0.5),
            Item::StrokeAlpha(0.25),
            Item::Restore,
        ];
        let body = p.encode();
        let q = Page::decode(
            StreamKind::Page,
            &without_alpha(StreamKind::Page, &body).unwrap(),
        )
        .unwrap();
        assert_eq!(q.flags, flags::INCOMPLETE);
        assert_eq!(q.unsupported, vec!["gs".to_string()]);
        assert_eq!(
            q.items,
            vec![
                Item::Save,
                Item::Unsupported(0),
                Item::Unsupported(0),
                Item::Restore
            ]
        );
        p.items
            .retain(|i| !matches!(i, Item::FillAlpha(_) | Item::StrokeAlpha(_)));
        assert_eq!(without_alpha(StreamKind::Page, &p.encode()), None);
    }

    /// FILL_PATTERN (spec §4.11) round-trips, uncoloured and coloured, and
    /// a reader without `pattern` gets it as an UNSUPPORTED `fill colour
    /// space` in an INCOMPLETE stream.
    #[test]
    fn patterns_and_a_reader_without_them() {
        let dict = b"<< /Type /Pattern /PatternType 1 /PaintType 2 /TilingType 1 /BBox [0 0 4 4] /XStep 4 /YStep 4 /Matrix [1 0 0 1 0 0] /Resources << /Pattern << >> >> >>".to_vec();
        let mut p = Page::new(StreamKind::Page, 0);
        p.paths.push(Path {
            paint: paint::FILL,
            matrix: 0,
            stroke: None,
            segs: vec![Seg::Move(0.0, 0.0), Seg::Line(5.0, 0.0), Seg::Close],
        });
        p.items = vec![
            Item::FillPattern(Box::new(FillPattern {
                dict: dict.clone(),
                content: b"0 0 2 2 re f".to_vec(),
                color: vec![0.5, 0.25, 1.0],
            })),
            Item::Path(0),
            Item::FillPattern(Box::new(FillPattern {
                dict,
                content: b"1 0 0 rg 0 0 2 2 re f".to_vec(),
                color: vec![],
            })),
            Item::Path(0),
        ];
        let body = p.encode();
        assert_eq!(Page::decode(StreamKind::Page, &body).unwrap(), p);
        assert_eq!(item_ops(&body), Ok(ops_of(&p.items)));
        let q = Page::decode(
            StreamKind::Page,
            &without_patterns(StreamKind::Page, &body).unwrap(),
        )
        .unwrap();
        assert_eq!(q.flags, flags::INCOMPLETE);
        assert_eq!(q.unsupported, vec!["fill colour space".to_string()]);
        assert_eq!(q.items[0], Item::Unsupported(0));
        assert_eq!(q.items[2], Item::Unsupported(0));
        assert!(without_patterns(StreamKind::Page, &q.encode()).is_none());
    }

    /// A reader without `shading-pattern` gets a FILL_PATTERN of a shading
    /// pattern as UNSUPPORTED; tiling ones stay (spec §4.11).
    #[test]
    fn shading_patterns_and_a_reader_without_them() {
        let tiling =
            b"<< /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 4 4] /XStep 4 /YStep 4 >>"
                .to_vec();
        let shading = b"<< /PatternType 2 /Matrix [1 0 0 1 0 22.27989] /Shading 6 0 R >>".to_vec();
        assert!(is_shading_pattern(&shading) && !is_shading_pattern(&tiling));
        let mut p = Page::new(StreamKind::Form, 0);
        p.paths.push(Path {
            paint: paint::FILL,
            matrix: 0,
            stroke: None,
            segs: vec![Seg::Move(0.0, 0.0), Seg::Line(5.0, 0.0), Seg::Close],
        });
        p.items = vec![
            Item::FillPattern(Box::new(FillPattern {
                dict: tiling,
                content: b"0 0 2 2 re f".to_vec(),
                color: vec![],
            })),
            Item::Path(0),
            Item::FillPattern(Box::new(FillPattern {
                dict: shading,
                content: b"<< /ShadingType 4 /Length 1 >>\nstream\n\x00\nendstream".to_vec(),
                color: vec![],
            })),
            Item::Path(0),
        ];
        let body = p.encode();
        let q = Page::decode(
            StreamKind::Form,
            &without_shading_patterns(StreamKind::Form, &body).unwrap(),
        )
        .unwrap();
        assert_eq!(q.flags, flags::INCOMPLETE);
        assert_eq!(q.unsupported, vec!["fill colour space".to_string()]);
        assert_eq!(q.items[0], p.items[0]);
        assert_eq!(q.items[2], Item::Unsupported(0));
        assert!(without_shading_patterns(StreamKind::Form, &q.encode()).is_none());
    }

    /// A reader without `line-state` gets LINE_STATE as an UNSUPPORTED
    /// item in an INCOMPLETE stream (spec §11.4).
    #[test]
    fn line_states_and_a_reader_without_them() {
        let mut p = Page::new(StreamKind::Page, 0);
        let pen = Stroke {
            width: 4.08,
            cap: 1,
            join: 1,
            miter: 10.0,
            dash: vec![],
            phase: 0.0,
        };
        p.items = vec![Item::TextRender(1), Item::LineState(Box::new(pen))];
        let body = p.encode();
        assert_eq!(Page::decode(StreamKind::Page, &body).unwrap(), p);
        let q = Page::decode(
            StreamKind::Page,
            &without_line_state(StreamKind::Page, &body).unwrap(),
        )
        .unwrap();
        assert_eq!(q.flags, flags::INCOMPLETE);
        assert_eq!(q.unsupported, vec![PEN_UNSUPPORTED.to_string()]);
        assert_eq!(q.items[1], Item::Unsupported(0));
        assert!(without_line_state(StreamKind::Page, &q.encode()).is_none());
    }

    #[test]
    fn soft_masks_and_a_reader_without_them() {
        let mut p = Page::new(StreamKind::Page, 0);
        p.matrices.push([2.0, 0.0, 0.0, 2.0, 1.0, 1.0]);
        p.items = vec![
            Item::Save,
            Item::SoftMask { form: 4, matrix: 1 },
            Item::Restore,
        ];
        let body = p.encode();
        assert_eq!(Page::decode(StreamKind::Page, &body).unwrap(), p);
        assert_eq!(item_ops(&body), Ok(ops_of(&p.items)));
        let q = Page::decode(
            StreamKind::Page,
            &without_soft_masks(StreamKind::Page, &body).unwrap(),
        )
        .unwrap();
        assert_eq!(q.flags, flags::INCOMPLETE);
        assert_eq!(q.unsupported, vec!["gs /SMask".to_string()]);
        assert_eq!(q.items[1], Item::Unsupported(0));
        // A matrix it does not have is a corrupt page.
        p.items[1] = Item::SoftMask { form: 4, matrix: 2 };
        assert!(Page::decode(StreamKind::Page, &p.encode()).is_err());
    }

    #[test]
    fn page_round_trip() {
        let mut p = Page::new(StreamKind::Page, 3);
        p.width = 100;
        p.height = 200;
        p.counts[0] = 4;
        p.pdf_box = [0.0, 0.0, 612.0, 792.0];
        p.matrices.push([9.9626, 0.0, 0.0, 9.9626, 0.0, 0.0]);
        p.paths.push(Path {
            paint: paint::STROKE | paint::FILL,
            matrix: 1,
            stroke: Some(Stroke {
                width: 0.4,
                cap: 1,
                join: 0,
                miter: 10.0,
                dash: vec![3.0, 2.0],
                phase: 0.5,
            }),
            segs: vec![
                Seg::Move(0.0, 0.0),
                Seg::Curve(1.0, 2.0, 3.0, 4.0, 5.0, 6.0),
                Seg::Close,
            ],
        });
        p.unsupported.push("sh".into());
        p.items = vec![
            Item::Span(7),
            Item::Matrix(1),
            Item::FillColor(Color(vec![0.0, 0.0, 1.0])),
            Item::Glyph {
                font: 41,
                code: 65,
                x: 5,
                y: 6,
                col: 3,
            },
            Item::Rule {
                kind: RuleKind::StrokeH,
                x: 1,
                y: 2,
                w: 3,
                h: 4,
            },
            Item::Save,
            Item::Clip(0),
            Item::Path(0),
            Item::Image { id: 1, matrix: 1 },
            Item::Form { id: 2, matrix: 0 },
            Item::Restore,
            Item::TextRender(3),
            Item::Unsupported(0),
        ];
        p.links.push(Link {
            rect: [1, 2, 3, 4],
            span: 7,
            kind: LinkKind::GotoName,
            file: vec![],
            data: b"sec.1".to_vec(),
        });
        p.dests.push(Dest {
            named: true,
            name: b"sec.1".to_vec(),
            kind: 0,
            rect: [1, 2, 0, 0],
            zoom: 0,
        });
        let k = |_: u16| [1u8; 32];
        let ik = |_: u32| [2u8; 32];
        p.hash = p.content_hash(&k, &ik);
        let q = Page::decode(StreamKind::Page, &p.encode()).unwrap();
        assert_eq!(p, q);
        assert_eq!(item_ops(&p.encode()), Ok(ops_of(&p.items)));
        // Spans and columns do not change the hash; positions do.
        let mut r = q.clone();
        r.items[0] = Item::Span(9);
        if let Item::Glyph { col, .. } = &mut r.items[3] {
            *col = 99;
        }
        assert_eq!(r.content_hash(&k, &ik), p.hash);
        if let Item::Glyph { x, .. } = &mut r.items[3] {
            *x = 6;
        }
        assert_ne!(r.content_hash(&k, &ik), p.hash);
        // Corrupt input fails closed.
        let mut bad = p.encode();
        bad.truncate(bad.len() - 3);
        assert!(Page::decode(StreamKind::Page, &bad).is_err());
    }

    /// LINK_BORDERS (spec §4.5): one entry per link, round trip, no section
    /// on a page whose links draw no border (its bytes and hash as before),
    /// not in the content hash, and refused when malformed.
    #[test]
    fn link_borders_round_trip_and_fail_closed() {
        let link = |data: &[u8]| Link {
            rect: [10, 20, 30, 40],
            span: 3,
            kind: LinkKind::GotoName,
            file: vec![],
            data: data.to_vec(),
        };
        let mut p = Page::new(StreamKind::Page, 0);
        p.pdf_box = [0.0, 0.0, 612.0, 792.0];
        p.links = vec![link(b"a"), link(b"b"), link(b"c")];
        let k = |_: u16| [1u8; 32];
        let ik = |_: u32| [2u8; 32];
        let before = p.encode();
        let hash = p.content_hash(&k, &ik);
        // Borders that are not drawn leave the page as it was.
        let hidden = LinkBorder::of_annot(b"/Border[0 0 0]/H/I/C[1 0 0]");
        p.set_link_borders(vec![hidden.clone(), LinkBorder::none(), hidden]);
        assert!(p.link_borders.is_empty());
        assert_eq!(p.encode(), before);
        // One drawn: every link has an entry, the undrawn ones none().
        let red = LinkBorder::of_annot(b"/Border[0 0 1]/H/I/C[1 0 0]");
        let dashed = LinkBorder::of_annot(b"/BS<</S/D/D[2 1]/W 0.5>>/C[0 0 0 1]");
        p.set_link_borders(vec![
            red.clone(),
            LinkBorder::of_annot(b"/C[]"),
            dashed.clone(),
        ]);
        assert_eq!(p.link_borders, vec![red, LinkBorder::none(), dashed]);
        let body = p.encode();
        let q = Page::decode(StreamKind::Page, &body).unwrap();
        assert_eq!(q, p);
        assert_eq!(q.encode(), body);
        // Not in the hash: the raster is the same page.
        assert_eq!(p.content_hash(&k, &ik), hash);
        // A reader before the section skips it (tag 11 is unknown to it):
        // LINKS is byte for byte what it was.
        let links = |b: &[u8]| {
            let mut c = Cursor::new(b);
            c.take(124).unwrap();
            let n = c.u32().unwrap();
            let mut out = None;
            for _ in 0..n {
                let (tag, len) = (c.u32().unwrap(), c.u32().unwrap() as usize);
                let d = c.take(len).unwrap();
                if tag == section::LINKS {
                    out = Some(d.to_vec());
                }
            }
            out
        };
        assert_eq!(links(&body), links(&before));
        // Malformed: a count other than the links', a colour of 2
        // components, a negative width, a short section.
        let mut r = p.clone();
        r.link_borders.pop();
        assert!(Page::decode(StreamKind::Page, &r.encode()).is_err());
        let mut r = p.clone();
        r.link_borders[0].color = vec![1.0, 0.0];
        assert!(Page::decode(StreamKind::Page, &r.encode()).is_err());
        let mut r = p.clone();
        r.link_borders[0].width = -1.0;
        assert!(Page::decode(StreamKind::Page, &r.encode()).is_err());
        let mut bad = body.clone();
        bad.truncate(bad.len() - 1);
        assert!(Page::decode(StreamKind::Page, &bad).is_err());
        // The canonical text lists them.
        let text = crate::canonical::canonical(crate::kind::PAGE, body).unwrap();
        assert!(text.contains(
            "\nlb 3ff0000000000000 0 0 3 3ff0000000000000 0000000000000000 0000000000000000\n"
        ));
        assert!(text.contains("\nlb 0000000000000000 0 0 0\n"));
    }

    #[test]
    fn origins_round_trip_hash_and_fail_closed() {
        let mut p = Page::new(StreamKind::Page, 0);
        p.pdf_box = [0.0, 0.0, 612.0, 792.0];
        let g = |x| Item::Glyph {
            font: 1,
            code: 65,
            x,
            y: 10,
            col: NO_COLUMN,
        };
        p.items = vec![g(5), Item::Save, g(6)];
        let k = |_: u16| [1u8; 32];
        let ik = |_: u32| [2u8; 32];
        // A writer without ORIGINS: no section, and the hash is unchanged.
        let old = p.content_hash(&k, &ik);
        assert_eq!(Page::decode(StreamKind::Page, &p.encode()).unwrap(), p);
        p.origins = vec![[72.0001, 700.5], [80.25, 700.5]];
        let q = Page::decode(StreamKind::Page, &p.encode()).unwrap();
        assert_eq!(q.origins, p.origins);
        assert_ne!(p.content_hash(&k, &ik), old);
        let mut r = p.clone();
        r.origins[1][0] = 80.250000001;
        assert_ne!(r.content_hash(&k, &ik), p.content_hash(&k, &ik));
        // One origin per glyph, or the page is refused.
        r.origins.pop();
        assert!(Page::decode(StreamKind::Page, &r.encode()).is_err());
        // RULE_GEOMETRY: likewise one per rule.
        let mut s = p.clone();
        s.items.push(Item::Rule {
            kind: RuleKind::StrokeH,
            x: 1,
            y: 2,
            w: 3,
            h: 4,
        });
        s.rule_geometry = vec![[56.16, 487.034, 0.0, 0.0, 499.68, 0.0, 0.249]];
        let t = Page::decode(StreamKind::Page, &s.encode()).unwrap();
        assert_eq!(t.rule_geometry, s.rule_geometry);
        assert_ne!(s.content_hash(&k, &ik), {
            let mut u = s.clone();
            u.rule_geometry[0][6] = 0.25;
            u.content_hash(&k, &ik)
        });
        s.rule_geometry.clear();
        s.rule_geometry.push([0.0; 7]);
        s.rule_geometry.push([0.0; 7]);
        assert!(Page::decode(StreamKind::Page, &s.encode()).is_err());
    }

    /// 3.3 (spec §11): PAGE_META, COLORSPACES and the new items round-trip,
    /// enter the hash only when present, and fail closed on a colour space
    /// that does not exist or a colour of the wrong component count.
    #[test]
    fn v33_sections_and_items_round_trip_and_fail_closed() {
        let k = |_: u16| [1u8; 32];
        let ik = |_: u32| [2u8; 32];
        let mut p = Page::new(StreamKind::Page, 0);
        p.pdf_box = [0.0, 0.0, 595.0, 842.0];
        p.items = vec![Item::Glyph {
            font: 0,
            code: 7,
            x: 1,
            y: 2,
            col: NO_COLUMN,
        }];
        let plain = p.content_hash(&k, &ik);

        p.meta = Some(r#"{"engine":"typst","number":3}"#.into());
        let with_meta = p.content_hash(&k, &ik);
        assert_ne!(with_meta, plain);
        p.colorspaces = vec![
            ColorSpace::Icc {
                n: 3,
                profile: vec![9; 40],
            },
            ColorSpace::Separation {
                name: "PANTONE 300 C".into(),
                alternate: 1,
                c0: vec![1.0, 1.0, 1.0],
                c1: vec![0.0, 0.37, 0.72],
                e: 1.0,
            },
            ColorSpace::Separation {
                name: "Spot".into(),
                alternate: alternate::DEVICE_CMYK,
                c0: vec![0.0; 4],
                c1: vec![1.0, 0.0, 0.0, 0.0],
                e: 1.0,
            },
        ];
        p.items.splice(
            0..0,
            [
                Item::Save,
                Item::FillColorCs {
                    cs: 1,
                    color: Color(vec![0.2, 0.4, 0.6]),
                },
                Item::StrokeColorCs {
                    cs: 2,
                    color: Color(vec![0.5]),
                },
                Item::FillAlpha(0.5019607843137255),
                Item::StrokeAlpha(1.0),
                Item::LineState(Box::new(Stroke {
                    width: 0.5,
                    cap: 1,
                    join: 2,
                    miter: 4.0,
                    dash: vec![1.0, 2.0],
                    phase: 0.25,
                })),
                Item::TextRender(2),
                Item::Restore,
            ],
        );
        p.hash = p.content_hash(&k, &ik);
        assert_ne!(p.hash, with_meta);
        let q = Page::decode(StreamKind::Page, &p.encode()).unwrap();
        assert_eq!(q, p);
        assert_eq!(item_ops(&p.encode()), Ok(ops_of(&p.items)));
        let mut bad = p.encode();
        bad.truncate(bad.len() - 3);
        assert!(item_ops(&bad).is_err());

        // A 3.2 writer's page (no meta, no colour spaces) hashes as before.
        let mut r = q.clone();
        r.meta = None;
        r.colorspaces.clear();
        r.items.retain(|i| matches!(i, Item::Glyph { .. }));
        assert_eq!(r.content_hash(&k, &ik), plain);

        // Fail closed: an unknown space, a wrong component count, a
        // Separation whose alternate is not an earlier ICCBased entry.
        for bad in [
            Item::FillColorCs {
                cs: 4,
                color: Color(vec![0.0]),
            },
            Item::FillColorCs {
                cs: 0,
                color: Color(vec![0.0]),
            },
            Item::StrokeColorCs {
                cs: 1,
                color: Color(vec![0.0]),
            },
            Item::FillColorCs {
                cs: 3,
                color: Color(vec![0.0, 0.0, 0.0]),
            },
        ] {
            let mut s = p.clone();
            s.items.push(bad.clone());
            assert!(
                Page::decode(StreamKind::Page, &s.encode()).is_err(),
                "{bad:?}"
            );
        }
        let mut s = p.clone();
        s.colorspaces[1] = ColorSpace::Separation {
            name: "x".into(),
            alternate: 2,
            c0: vec![1.0],
            c1: vec![0.0],
            e: 1.0,
        };
        assert!(Page::decode(StreamKind::Page, &s.encode()).is_err());
    }

    #[test]
    fn a_form_state_stream_is_incomplete_without_form_state() {
        let mut p = Page::new(StreamKind::Page, 3);
        p.items.push(Item::Form { id: 1, matrix: 0 });
        assert_eq!(without_form_state(&p.encode()), None);
        p.flags = flags::FORM_STATE;
        let body = p.encode();
        let old = without_form_state(&body).expect("patched");
        let d = Page::decode(StreamKind::Page, &old).unwrap();
        assert_eq!(d.flags, flags::FORM_STATE | flags::INCOMPLETE);
        // Only the flags change: same items, same hash.
        assert_eq!(d.items, p.items);
        assert_eq!(d.hash, Page::decode(StreamKind::Page, &body).unwrap().hash);
        assert_eq!(without_form_state(&old), None);
    }

    #[test]
    fn an_image_state_stream_is_incomplete_without_its_line_states() {
        let mut p = Page::new(StreamKind::Page, 3);
        let pen = Stroke {
            width: 4.0,
            cap: 0,
            join: 0,
            miter: 10.0,
            dash: vec![],
            phase: 0.0,
        };
        // the glyphs' pen (LINE_STATE, stream space) and the included
        // page's (IMAGE_LINE_STATE, user space): two items, two opcodes
        let glyphs = Item::LineState(Box::new(Stroke {
            width: 8.0,
            ..pen.clone()
        }));
        p.items.push(glyphs.clone());
        p.items.push(Item::ImageLineState(Box::new(pen.clone())));
        p.items.push(Item::Image { id: 1, matrix: 0 });
        let body = p.encode();
        assert_eq!(
            Page::decode(StreamKind::Page, &body).unwrap().items,
            p.items
        );
        assert_ne!(item_ops(&body).unwrap() & (1u64 << op::IMAGE_LINE_STATE), 0);
        assert_eq!(ops_of(&p.items), item_ops(&body).unwrap());
        // Not flagged: the page pen is left out, nothing else changes.
        let old = without_image_state(StreamKind::Page, &body).expect("patched");
        let d = Page::decode(StreamKind::Page, &old).unwrap();
        assert_eq!(d.flags, 0);
        assert_eq!(
            d.items,
            vec![glyphs.clone(), Item::Image { id: 1, matrix: 0 }]
        );
        p.flags = flags::IMAGE_STATE;
        let body = p.encode();
        let old = without_image_state(StreamKind::Page, &body).expect("patched");
        let d = Page::decode(StreamKind::Page, &old).unwrap();
        assert_eq!(d.flags, flags::IMAGE_STATE | flags::INCOMPLETE);
        // (a client without `image-state` does not take IMAGE_LINE_STATE;
        // LINE_STATE, the glyphs' pen, is not the page's and stays)
        assert_eq!(d.items, vec![glyphs, Item::Image { id: 1, matrix: 0 }]);
        assert_eq!(d.hash, Page::decode(StreamKind::Page, &body).unwrap().hash);
        // Flagged without a pen: only the header changes.
        let mut q = Page::new(StreamKind::Page, 3);
        q.items.push(Item::FillColor(Color(vec![1.0, 0.0, 0.0])));
        q.items.push(Item::Image { id: 1, matrix: 0 });
        assert_eq!(without_image_state(StreamKind::Page, &q.encode()), None);
        q.flags = flags::IMAGE_STATE;
        let old = without_image_state(StreamKind::Page, &q.encode()).expect("patched");
        let d = Page::decode(StreamKind::Page, &old).unwrap();
        assert_eq!(d.flags, flags::IMAGE_STATE | flags::INCOMPLETE);
        assert_eq!(d.items, q.items);
        assert_eq!(old[8..], q.encode()[8..]);
        // A pen alone (no IMAGE_STATE) is not a reason for INCOMPLETE, and
        // a stream already INCOMPLETE stays so.
        let mut r = Page::new(StreamKind::Page, 3);
        r.items.push(Item::ImageLineState(Box::new(pen)));
        r.flags = flags::IMAGE_STATE | flags::INCOMPLETE;
        let old = without_image_state(StreamKind::Page, &r.encode()).expect("patched");
        let d = Page::decode(StreamKind::Page, &old).unwrap();
        assert_eq!(d.flags, flags::IMAGE_STATE | flags::INCOMPLETE);
        assert!(d.items.is_empty());
    }
}
