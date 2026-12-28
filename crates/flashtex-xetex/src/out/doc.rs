//! What the output keeps across pages: fonts and images, the named objects
//! of the specials, the outline, the document information, the forms,
//! dvipdfmx's colour stack and the link annotation being tracked, and every
//! page built so far with what the display list cannot carry.

use super::fonts::Fonts;
use super::images::Images;
use super::pdfobj::{Dict, Obj};
use flashtex_display_list::page::Page;
use flashtex_engine::displaylist::fixed::Fx;
use std::collections::{BTreeMap, HashMap};

/// See [`Supplement::dpx_form`].
#[derive(Clone, Debug, PartialEq)]
pub struct DpxForm {
    pub fill: Vec<f64>,
    pub stroke: Vec<f64>,
    pub origin: (f64, f64),
}

/// A colour: DeviceGray, DeviceRGB or DeviceCMYK components.
#[derive(Clone, Debug, PartialEq)]
pub struct Col(pub Vec<f64>);

impl Col {
    pub fn black() -> Col {
        Col(vec![0.0])
    }
}

/// A named object (`pdf:obj @name ...`, `pdf:stream`, `pdf:bxobj`).
#[derive(Clone, Debug, PartialEq)]
pub enum Named {
    Obj(Obj),
    /// A stream: its dictionary and data.
    Stream(Dict, Vec<u8>),
    /// A form made by `pdf:bxobj`: display-list form `id`.
    Form(u32),
    /// An image made by `pdf:image @name`: display-list image `id`.
    Image(u32),
}

/// One outline entry (`pdf:outline [-] level <<dict>>`).
#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    pub level: i32,
    /// `[-]`: closed; `[]` or nothing: open (dvipdfmx's default, `-O 0`,
    /// is closed unless the special says `[]`).
    pub open: bool,
    pub dict: Dict,
    /// Its destination's new name ([`Doc::add_goto`]).
    pub goto: Option<Goto>,
}

/// dvipdfmx's destination optimisation (pdfdoc.c's `pdf_doc_add_goto`, on
/// unless `dvipdfmx:config C 0x0010`): a link's or outline entry's named
/// destination, `/Dest (name)` or `/A <</S/GoTo/D (name)>>`, is written
/// under a new name, the number of names renamed before it in hexadecimal
/// (`(0)`, `(1)`, …, `(a)`); only destinations so named are written, under
/// their new names. hyperref sets 0x0010, so its names stay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goto {
    /// In `/A`'s `/D` (else the dictionary's own `/Dest`).
    pub in_action: bool,
    pub name: Vec<u8>,
}

impl Goto {
    /// Write the new name into `d` (a copy of the dictionary as written).
    pub fn apply(&self, d: &mut Dict) {
        if self.in_action {
            if let Some(Obj::Dict(a)) = d.get_mut(b"A") {
                a.set(b"D", Obj::Str(self.name.clone()));
            }
        } else {
            d.set(b"Dest", Obj::Str(self.name.clone()));
        }
    }
}

/// An annotation of a page, beyond the display list's links: the whole
/// dictionary dvipdfmx writes, and its rectangle in stream space (bp).
#[derive(Clone, Debug)]
pub struct Annot {
    pub dict: Dict,
    pub rect: [f64; 4],
    /// The display-list link this annotation is, if it is one.
    pub link: Option<usize>,
    /// Its destination's new name in the PDF ([`Doc::add_goto`]); the
    /// display list keeps the name the special gave.
    pub goto: Option<Goto>,
    /// `pdf:ann @name` (and the first part of `pdf:bann @name`): the
    /// annotation is the named object `name` of [`Doc::named`], whose
    /// dictionary (with its `/Rect`, and whatever `pdf:put @name` adds
    /// later) is written once, for both the page's `/Annots` and every
    /// `@name` (an AcroForm's `/Fields`), as dvipdfmx's
    /// `spc_push_object` makes it one object.
    pub name: Option<Vec<u8>>,
}

/// Content of a page or form that the display list cannot express (an
/// `UNSUPPORTED` entry): the PDF operators, to be written as they are
/// under `ctm` (stream space). `paints` is false for operators that only
/// change the graphics state (a `gs`, a colour space), which are written
/// without a `q`/`Q` around them.
#[derive(Clone, Debug)]
pub struct Raw {
    pub ops: Vec<u8>,
    pub ctm: [f64; 6],
    pub paints: bool,
}

/// What a page or form needs in its PDF beyond its display list.
#[derive(Clone, Debug, Default)]
pub struct Supplement {
    /// Pages: the page's box at its size (bp), which the MediaBox rounds
    /// to 0.01 bp (`pdf_doc_get_mediabox` gives it as it is).
    pub media: [f64; 4],
    pub annots: Vec<Annot>,
    /// By `UNSUPPORTED` entry: the operators, or `None` for an entry that
    /// has nothing to write (a feature that was dropped).
    pub raw: Vec<Option<Raw>>,
    /// By the index of an item made of PDF operators the writer copies (a
    /// SHADING's `sh`, a SOFT_MASK's `gs`), as it copies an UNSUPPORTED entry's: those.
    pub item_ops: std::collections::BTreeMap<usize, Raw>,
    /// The parts of the line state ([`super::page::line`]) that something
    /// is stroked with before the stream sets them: a form has them from
    /// where it is drawn.
    pub line_reads: u8,
    /// `pdf:put @resources <<...>>`.
    pub resources: Dict,
    /// `pdf:put @thispage <<...>>` (pages only).
    pub page_dict: Dict,
    /// `pdf:exobj <<...>>` (forms only).
    pub form_dict: Dict,
    /// A page: the `pdf:bop` and `pdf:eop` contents in effect when it
    /// ended ([`Doc::bop`]).
    pub bop: Option<std::sync::Arc<Vec<u8>>>,
    pub eop: Option<std::sync::Arc<Vec<u8>>>,
    /// A page: the fill and stroke colours in effect at its start, which
    /// dvipdfmx sets after the page's `q` (`pdf_dev_bop`:
    /// `pdf_dev_reset_color`), and the `q`s still open at its end, which
    /// it closes (`pdf_dev_eop`: `pdf_dev_grestore_to(0)`). Written only
    /// around a `pdf:bop` or `pdf:eop`, where they change what is drawn.
    pub start_colors: Option<(Col, Col)>,
    pub open_saves: usize,
    /// By `GLYPH` item, in order: the glyph as dvipdfmx's text
    /// positioning takes it (`super::pdfdev`).
    pub glyphs: Vec<DevGlyph>,
    /// What the glyphs are set with ([`DevGlyph::look`]).
    pub looks: Vec<Look>,
    /// Pages at `\mag` 1000: dvipdfmx's origin (`1 0 0 1 x y cm`), bp.
    pub origin: Option<(f64, f64)>,
    /// Pages: the colour stack's top at the page's start (fill, stroke),
    /// which dvipdfmx sets after its origin (`pdf_dev_bop`).
    pub bop_colors: Option<(Vec<f64>, Vec<f64>)>,
    /// A `pdf:bxobj` form made only of specials' operators on a page at
    /// `\mag` 1000, written as dvipdfmx writes it: the colour stack's top
    /// when it began (fill, stroke), which `pdf_dev_reset_color(1)` writes
    /// first, and its reference point (`pdf_doc_begin_grabbing`'s `ref_x`,
    /// `ref_y`, bp), which its `/Matrix` moves to its origin.
    pub dpx_form: Option<DpxForm>,
    /// Any other `pdf:bxobj` form on a page at `\mag` 1000: dvipdfmx's
    /// reference point when it began (bp). dvipdfmx draws a form's content
    /// about that point, so its `/BBox` is offset by it and its `/Matrix`
    /// moves it to the origin (`pdf_doc_make_xform`).
    pub form_ref: Option<(f64, f64)>,
    /// By `RULE` item, in order: the rule as `pdf_dev_set_rule` takes it.
    pub rules: Vec<DevRule>,
    /// By the index of a `SAVE` or `RESTORE` item: the start or end of a
    /// coloured font's run, as dvipdfmx's `do_glyphs` writes it.
    pub xtx: HashMap<usize, XtxRun>,
    /// In item order: where dvipdfmx writes the colour stack's top.
    pub color_writes: Vec<ColorWrite>,
    /// The indices of `RESTORE` items that are dvipdfmx's own `Q`
    /// (`pdf_dev_grestore`, which resets its text state's font).
    pub dpx_restores: std::collections::BTreeSet<usize>,
    /// Pages at `\mag` 1000, in item order: what dvipdfmx writes for a
    /// special that writes page content (`pdf:code`, `pdf:literal`,
    /// `pdf:content`, `pdf:bcontent`, `pdf:btrans`, `x:scale`, ...), as it
    /// writes it. The items the special made are the display list's
    /// reading of it; the writer writes these bytes in their place.
    pub dpx: Vec<DpxOut>,
    /// The indices of `SAVE` items that are dvipdfmx's own `q`
    /// (`pdf_dev_gsave`), whose `Q` is in [`Supplement::dpx_restores`].
    pub dpx_saves: std::collections::BTreeSet<usize>,
    /// Pages: the background dvipdfmx fills at the page's end
    /// (`doc_fill_page_background`), in a content stream of its own
    /// before the page's, and the index of the display list's reading of
    /// it (`SAVE`, `FILL_COLOR`, `PATH`, `RESTORE`), if it has one.
    pub background: Option<(Paint, Option<usize>)>,
    /// Pages at `\mag` 1000, by the index of a `PATH` item: a rule under a
    /// transformation (which the display list draws as a path), as
    /// `pdf_dev_set_rule` takes it.
    pub path_rules: std::collections::BTreeMap<usize, DevRule>,
}

/// A colour a background is filled with, as the special gave it (not yet
/// rounded: dvipdfmx rounds a colour when it writes it): device
/// components (gray, RGB or CMYK by their number); the same with their
/// colour space named (`pdf:bgcolor /DeviceRGB [r g b]`,
/// `PDF_COLORSPACE_TYPE_DEVICE*`, written `/DeviceRGB cs r g b sc`); or
/// a spot colour's name and tint (`spot NAME TINT`).
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Device(Vec<f64>),
    Typed(Vec<f64>),
    Spot(Vec<u8>, f64),
}

impl Paint {
    /// `pdf_color_is_white`, on the components as given: gray or RGB all
    /// 1, CMYK all 0. A colour with its space named and a spot colour
    /// never are (their types are not gray, RGB or CMYK there).
    pub fn is_white(&self) -> bool {
        match self {
            Paint::Device(v) if v.len() == 4 => v.iter().all(|&x| x == 0.0),
            Paint::Device(v) => v.iter().all(|&x| x == 1.0),
            Paint::Typed(_) | Paint::Spot(..) => false,
        }
    }
}

/// A special's page content as dvipdfmx writes it: `bytes` in place of
/// the items `start..end`, after the first `cw` entries of
/// [`Supplement::color_writes`] (and before the rest).
#[derive(Clone, Debug, PartialEq)]
pub struct DpxOut {
    pub start: usize,
    pub end: usize,
    pub cw: usize,
    pub bytes: Vec<u8>,
    /// After the bytes, dvipdfmx's text state forgets its font
    /// (`pdf_dev_reset_fonts`, as at `pdf:exobj`).
    pub reset_fonts: bool,
}

/// `pdf_dev_reset_color` before the item `at`: the colour stack's top
/// (rounded as dvipdfmx writes it), always written (forced or not: TeX
/// Live 2026's `pdf_color_compare` never finds two colours equal).
#[derive(Clone, Debug, PartialEq)]
pub struct ColorWrite {
    pub at: usize,
    pub fill: Vec<f64>,
    pub stroke: Vec<f64>,
    /// A spot colour on top (`spot NAME TINT`), written as dvipdfmx
    /// writes it in place of `fill` and `stroke` (its stand-in, see
    /// [`Doc::color_spots`]).
    pub spot: Option<Spot>,
}

/// A spot colour of the colour stack (`color push spot NAME TINT`):
/// its colour space's resource name and its tint.
pub type Spot = (Vec<u8>, f64);

impl Supplement {
    /// The index of `look` in [`Supplement::looks`], put there if the last
    /// glyphs' are others.
    pub fn look(&mut self, look: Look) -> u32 {
        // (a line goes back and forth between a few fonts)
        let near = self.looks.len().saturating_sub(8);
        let i = match self.looks[near..].iter().rposition(|l| *l == look) {
            Some(i) => near + i,
            None => {
                self.looks.push(look);
                self.looks.len() - 1
            }
        };
        i as u32
    }

    /// `k` items were put in at index `at`: what is noted by the index of
    /// an item at or after it moves with it.
    pub fn shift_items(&mut self, at: usize, k: usize) {
        let mv = |i: usize| if i >= at { i + k } else { i };
        if let Some((_, Some(i))) = &mut self.background {
            *i = mv(*i);
        }
        self.path_rules = std::mem::take(&mut self.path_rules)
            .into_iter()
            .map(|(i, r)| (mv(i), r))
            .collect();
        self.item_ops = std::mem::take(&mut self.item_ops)
            .into_iter()
            .map(|(i, r)| (mv(i), r))
            .collect();
        self.xtx = std::mem::take(&mut self.xtx)
            .into_iter()
            .map(|(i, r)| (mv(i), r))
            .collect();
        for w in &mut self.color_writes {
            w.at = mv(w.at);
        }
        self.dpx_restores = std::mem::take(&mut self.dpx_restores)
            .into_iter()
            .map(mv)
            .collect();
        self.dpx_saves = std::mem::take(&mut self.dpx_saves)
            .into_iter()
            .map(mv)
            .collect();
        for d in &mut self.dpx {
            d.start = mv(d.start);
            d.end = mv(d.end);
        }
    }
}

/// A coloured native font's run of glyphs (`do_glyphs`).
#[derive(Clone, Debug, PartialEq)]
pub enum XtxRun {
    /// `pdf_color_push` of the font's RGB, `q`, and the `gs` of its
    /// opacity named for the font's `loaded_fonts` index.
    Begin {
        rgb: Vec<f64>,
        alpha: f64,
        font: u32,
    },
    /// `Q`, and `pdf_color_pop`: the colour stack's top (fill, stroke).
    End { fill: Vec<f64>, stroke: Vec<f64> },
}

/// A rule as `pdf_dev_set_rule` takes it: its lower left corner in
/// dvipdfmx's user space and its size (DVI units), and the CTM relative
/// to the origin as [`DevGlyph::ctm`] has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DevRule {
    pub xpos: i32,
    pub ypos: i32,
    pub width: i32,
    pub height: i32,
    pub ctm: Option<[f64; 6]>,
}

/// A glyph as `pdf_dev_set_string` takes it: its position in dvipdfmx's
/// user space (DVI units) and its advance (DVI units). A document's pages
/// are kept to its end, so what a run of glyphs shares is in a [`Look`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DevGlyph {
    /// The DVI font's device font ([`super::fonts::Fonts::dev_font`]).
    pub font: u32,
    pub xpos: i32,
    pub ypos: i32,
    pub width: i32,
    /// Its entry in [`Supplement::looks`].
    pub look: u32,
    /// A special came since the glyph before (dvipdfmx ends the text
    /// object for every special, `dvi_do_special`'s `graphics_mode`).
    pub after_special: bool,
    /// A DVI `pop` came, with dvipdfmx's text object ended, since the
    /// glyph before (or the page began): `pdf_dev_set_dirmode(0)`.
    pub angle_reset: bool,
}

/// What a [`DevGlyph`] is set with: its font's size (DVI units), a native
/// font's `extend`, `slant` and `embolden` (a TFM font's come from the font
/// map), and the transformation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub size: i32,
    pub extend: f64,
    pub slant: f64,
    pub bold: f64,
    /// A vertical font's (`wmode` 1).
    pub vertical: bool,
    /// On a page (not in a form, at `\mag` 1000): the CTM relative to
    /// dvipdfmx's origin (the specials' and literal code's `cm`s), the
    /// positions being less `pdf:bcontent`'s origin (dvi.c's
    /// `compensation`).
    pub ctm: Option<[f64; 6]>,
}

/// A page or form as built.
#[derive(Clone, Debug)]
pub struct Built {
    pub dl: Page,
    pub sup: Supplement,
    /// Resources the display list uses, in order of first use.
    pub fonts: Vec<u16>,
    pub images: Vec<u32>,
    pub forms: Vec<u32>,
    /// Its `PAGE`/`FORM` body (`out::encode`), once made: a resident run
    /// restarted after this page sends it again (`Output::resume`).
    pub frame: std::sync::OnceLock<Vec<u8>>,
    /// The digest of where FlashTeX's PDF draws its glyphs and rules
    /// (`viewer::Seen::digest`), once read: the frame places them so.
    pub geometry: std::sync::OnceLock<[u64; 2]>,
    /// The digest of `frame` (`out::digest`), once made: what an
    /// incremental client is known to hold is compared with it
    /// (`out::FrameDigests`).
    pub digest: std::sync::OnceLock<u64>,
    /// A page: how many forms had been made when it shipped.
    pub forms_at: usize,
    /// A resident run's page: what it was built from, so that a later run
    /// that converges with this one builds it again into its own document
    /// (`crate::conv`, `out::replay_page`).
    pub replay: Option<std::sync::Arc<Replay>>,
    /// A page: its content stream as the last PDF written of it made it,
    /// for a later PDF to take where it holds (`pdf::PdfMemo`).
    pub pdf: super::pdf::PdfMemo,
    /// The glyphs it draws by font, once read ([`Built::glyph_use`]).
    pub glyph_use: GlyphUse,
}

/// The codes of the glyphs a page or form draws, by display-list font and
/// device font (the glyph's [`DevGlyph::font`], `None` past the
/// supplement's glyphs), each set sorted: a function of the page alone.
/// The PDF writer reads it at every PDF to know what each PDF font draws;
/// a resident run's later PDFs read the same pages again, and a 166-page
/// book has some 400,000 glyphs. A copy of a page starts without one.
#[derive(Default)]
pub struct GlyphUse(std::sync::OnceLock<Vec<FontGlyphs>>);

/// A display-list font and device font, and the sorted codes of the glyphs
/// a page draws in them ([`GlyphUse`]).
pub type FontGlyphs = ((u16, Option<u32>), Vec<u16>);

impl Clone for GlyphUse {
    fn clone(&self) -> Self {
        GlyphUse::default()
    }
}

impl std::fmt::Debug for GlyphUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GlyphUse")
    }
}

impl Built {
    /// The codes of the glyphs it draws, by display-list font and device
    /// font ([`GlyphUse`]).
    pub fn glyph_use(&self) -> &[FontGlyphs] {
        self.glyph_use.0.get_or_init(|| {
            let mut by: HashMap<(u16, Option<u32>), std::collections::BTreeSet<u16>> =
                HashMap::new();
            let mut g = 0;
            for it in &self.dl.items {
                if let flashtex_display_list::page::Item::Glyph { font, code, .. } = it {
                    let dev = self.sup.glyphs.get(g).map(|d| d.font);
                    g += 1;
                    by.entry((*font, dev)).or_default().insert(*code);
                }
            }
            let mut v: Vec<_> = by
                .into_iter()
                .map(|(k, codes)| (k, codes.into_iter().collect()))
                .collect();
            v.sort_unstable_by_key(|(k, _)| *k);
            v
        })
    }
}

/// The keys of a document's fonts and images by id (`out::encode` hashes a
/// page's resources by these): a run's, for a later run that sends its pages
/// again (`out::replay_page`). Both tables only grow, so an id keeps its key.
#[derive(Clone, Debug, Default)]
pub struct DocKeys {
    pub fonts: Vec<[u8; 32]>,
    pub images: Vec<[u8; 32]>,
}

impl DocKeys {
    pub fn of(doc: &Doc) -> DocKeys {
        DocKeys {
            fonts: doc.fonts.res.iter().map(|r| r.key).collect(),
            images: doc.images.res.iter().map(|i| i.key).collect(),
        }
    }

    /// Whether every id both documents have gives the same key in `doc`
    /// as here: a page that names the same ids (the same display list) then
    /// encodes alike in both.
    pub fn agree(&self, doc: &Doc) -> bool {
        let (f, i) = (&doc.fonts.res, &doc.images.res);
        self.fonts.iter().zip(f.iter()).all(|(k, r)| *k == r.key)
            && self.images.iter().zip(i).all(|(k, r)| *k == r.key)
    }
}

/// What a page was built from ([`Built::replay`]): its XDV bytes, the
/// source map's markers in them, `\mag`, the pictures the engine's
/// lookup found for it, and what the builder read for it.
#[derive(Debug)]
pub struct Replay {
    pub xdv: Vec<u8>,
    pub marks: Vec<(u32, u32, u16)>,
    pub mag: i32,
    pub pictures: Vec<String>,
    pub inputs: Inputs,
}

/// What building a page read beyond its XDV and the document: the files
/// (each path with its content's hash) and the lookups, as the read journal
/// lists them (`reads_since`): a `pdf:fstream`'s file, a font program, its
/// encoding, the font map, a VF, a CMap, a picture. Two builds of the same
/// XDV into the same document that read different bytes make different
/// documents (the old profile of an output intent, the old font program).
pub type Inputs = (
    Vec<(String, [u64; 2])>,
    Vec<flashtex_engine::system::Lookup>,
);

/// A link annotation being tracked between `pdf:bann` and `pdf:eann`.
#[derive(Clone, Debug, PartialEq)]
pub struct Tracking {
    pub dict: Dict,
    /// The DVI stack depth at `pdf:bann`.
    pub depth: usize,
    /// The rectangle so far on this page (stream space, bp): llx, lly,
    /// urx, ury, or `None` when nothing has been drawn yet.
    pub rect: Option<[f64; 4]>,
    /// `pdf:bann @name`, until the link's first part is written: that part
    /// is the named object, and later parts are copies of its dictionary
    /// (dvipdfmx's `pdf_doc_break_annot`).
    pub name: Option<Vec<u8>>,
    /// A part has been written (dvipdfmx's `breaking_state.broken`): only
    /// the first goes through `pdf_doc_add_goto`.
    pub broken: bool,
    /// The first part's new destination name when it is in `/A`, which the
    /// later parts' copies share (`pdf_merge_dict` links `/A`); a renamed
    /// `/Dest` is the first part's own.
    pub goto: Option<Goto>,
}

/// `dvipdfmx:catch_phantom` (dvipdfmx's dvi.c, `catch_phantom`): whether a
/// move to the right inside a link widens the link, and how high and deep
/// the box it crosses is. hyperref's `hdvipdfmx` and beamer's navigation
/// symbols set it so that a link over empty space has a rectangle. Like
/// dvipdfmx's, it lasts past the link and the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phantom {
    /// `catch_phantom false`, and dvipdfmx's start.
    #[default]
    Off,
    /// `catch_phantom true` alone: the current font's size high, 0 deep.
    FontSize,
    /// `catch_phantom true height … depth …` (DVI units, truncated as
    /// dvipdfmx's `spt_t` assignment truncates).
    Box { height: i32, depth: i32 },
}

/// A `pdf:majorversion` and a `pdf:minorversion`, each if given.
pub type AskedVersion = (Option<i32>, Option<i32>);

/// A MetaPost picture's colours by name, page and box: (fill, stroke).
pub type MpsColors = HashMap<(String, i32, i32), (Vec<f64>, Vec<f64>)>;

/// The document. A resident engine's page checkpoint keeps a copy
/// (`crate::ckpt`): the pages and forms are shared, so a copy costs a
/// pointer a page.
#[derive(Clone, Default)]
pub struct Doc {
    pub fonts: Fonts,
    pub images: Images,
    /// dvipdfmx's XObject names (`Im%d` for a raster image, `Fm%d` for a
    /// PDF page or a `pdf:bxobj` form), numbered in the order its image
    /// cache gets them: by image id, and by form id.
    pub image_names: HashMap<u32, String>,
    pub form_names: HashMap<u32, String>,
    /// The MetaPost pictures loaded, by the name as the special wrote it,
    /// page and box (`pdf_ximage_findresource`'s key): the colour stack's
    /// top (fill, stroke) its first load grabbed (`mps_include_page` runs
    /// once per image, in `pdf_doc_begin_grabbing`), which every later
    /// use of the picture draws.
    pub mps_colors: MpsColors,
    pub ximages: u32,
    pub named: HashMap<Vec<u8>, Named>,
    /// Forms a `pdf:uxobj` used before their `pdf:bxobj` (dvipdfmx's
    /// `pdf_ximage_reserve`): name to form id and XObject number. The id
    /// holds an empty form until the form is made, under that id; until
    /// then it is placed with no scaling.
    pub reserved_forms: HashMap<Vec<u8>, (u32, u32)>,
    /// What the reserved forms were drawn in: whether under a soft mask,
    /// and the parts of the line state that were not a new page's.
    pub reserved_drawn: HashMap<u32, (bool, u8)>,
    /// Reserved forms a `pdf:image @name` filled (`pdf_ximage_load_image`
    /// fills the reserved entry of its name): form id to image id. What
    /// placed the form draws the image, under the reserved name.
    pub form_images: HashMap<u32, u32>,
    /// Named objects closed by `pdf:close`.
    pub closed: Vec<Vec<u8>>,
    pub outlines: Vec<Outline>,
    pub docinfo: Dict,
    /// `pdf:docview` and `pdf:put @catalog`.
    pub catalog: Dict,
    /// `pdf:put @names`.
    pub names: Dict,
    /// Named destinations, in order: the name and the destination array
    /// (with `@page<n>` for its page).
    pub dests: std::sync::Arc<Vec<(Vec<u8>, Obj)>>,
    /// `pdf:names` entries of the other name trees, by category (the
    /// first entry of a key is kept).
    pub name_trees: BTreeMap<Vec<u8>, BTreeMap<Vec<u8>, Obj>>,
    /// Forms by id - 1.
    pub forms: Vec<std::sync::Arc<Built>>,
    /// `pdf:majorversion`, `pdf:minorversion` (dvipdfmx's default 1.7 is
    /// TeX Live's `dvipdfmx.cfg`'s `V 7`).
    pub version: (u32, u32),
    /// The first page's `pdf:majorversion` and `pdf:minorversion` as
    /// dvipdfmx reads them (dvi.c's `dvi_scan_specials` of page 0).
    pub version_asked: AskedVersion,
    /// dvipdfmx's colour stack: (fill, stroke). It lasts across pages.
    pub colors: Vec<(Col, Col)>,
    /// `pdf:bcontent`'s coordinate stack (specials.c's `coords`, user
    /// space, bp) as a page left it: it lasts across pages, so a
    /// `pdf:bcontent` a page does not end puts the next pages' glyphs
    /// and rules less its point.
    pub coords: Vec<(Fx, Fx)>,
    /// The page background (pdfdoc.c's static `bgcolor`): set by
    /// `background`, `pdf:bgcolor`, `x:backgroundcolor`, kept for the
    /// following pages, filled at the end of each page; `None` is white
    /// (no fill, `pdf_doc_set_bgcolor`).
    pub bgcolor: Option<Paint>,
    /// The stack's bottom entry (pdfcolor.c's `color_stack.fill[0]`): set
    /// by `color SPEC` and by `pdf:scolor` with nothing pushed; `None` is
    /// black.
    pub color_base: Option<(Col, Col)>,
    /// By entry of [`Doc::colors`]: the spot colour it is, if one
    /// (pdfcolor.c's `spot_color_name`). Its `Col` is a stand-in grey of
    /// its tint for the display list, which has no spot colours.
    pub color_spots: Vec<Option<Spot>>,
    /// [`Doc::color_base`]'s spot colour, if one.
    pub color_base_spot: Option<Spot>,
    pub tracking: Option<Tracking>,
    /// `dvipdfmx:catch_phantom`'s mode.
    pub phantom: Phantom,
    /// `html:` specials (spc_html.c): the anchor open (`Some(true)` a link,
    /// `Some(false)` a name) and the `<base href>`, both lasting across
    /// pages.
    pub html_anchor: Option<bool>,
    pub html_base: Option<Vec<u8>>,
    /// `pdf:nolink` (until `pdf:link`): what is drawn does not widen the
    /// link being tracked (dvipdfmx's `link_annot` off).
    pub nolink: bool,
    /// dvipdfmx's destination optimisation is on ([`Goto`]): no
    /// `dvipdfmx:config C` with 0x0010 on the first page (dvipdfmx.c reads
    /// the first page's config specials before it opens the document).
    pub check_gotos: bool,
    /// dvipdfmx's annotation grow amount (`dvipdfmx:config g` on the first
    /// page, bp): a tracked link's rectangle is this much larger on each
    /// side (`pdf_doc_break_annot`).
    pub annot_grow: (f64, f64),
    /// The destinations renamed so far: old name to new.
    pub gotos: HashMap<Vec<u8>, Vec<u8>>,
    /// Specials not understood, by their first word, with their count.
    pub unknown: BTreeMap<String, u32>,
    /// Specials understood but not carried out, by name, with their count.
    pub ignored: BTreeMap<String, u32>,
    pub diagnostics: Vec<String>,
    /// The paper size of a page without `pdf:pagesize` (bp).
    pub default_paper: Option<(Fx, Fx)>,
    /// dvipdfmx's paper (`paper_width`, `paper_height`) once a page set
    /// it: the default paper, or the last `papersize` special's.
    pub paper: Option<(Fx, Fx)>,
    /// Whether a page has had `landscape` (dvipdfmx.c's `landscape_mode`).
    pub landscape: bool,
    pub pages: Vec<std::sync::Arc<Built>>,
    /// The XDV preamble's comment (` XeTeX output ...`): xdvipdfmx's
    /// `/Creator` when the document gives none.
    pub dvi_comment: Option<Vec<u8>>,
    /// The picture files the engine's own lookup found (`find_pic_file`):
    /// `pdf:image` takes these paths as they are.
    pub pictures: std::collections::BTreeSet<String>,
    /// What went wrong reading the output: the run fails (a page that
    /// cannot be read is never dropped silently).
    pub errors: Vec<String>,
    /// `pdf:bop` and `pdf:eop` (pdfdoc.c's `pages.bop`/`pages.eop`): the
    /// content stream written before and after every page's own. Each
    /// special makes a new stream (one object, shared by the pages that
    /// ended while it was in effect); one without content changes nothing.
    /// Only the PDF has them: the display list (and so the live preview)
    /// shows the page without them.
    pub bop: Option<std::sync::Arc<Vec<u8>>>,
    pub eop: Option<std::sync::Arc<Vec<u8>>>,
    /// `pdf:tounicode`'s CMap and taint keys (spc_pdfm.c's `struct
    /// tounicode`), which last across pages.
    pub tounicode: super::cmap::ToUnicode,
    /// Where TeX Live's xdvipdfmx would have stopped (its first `ERROR`
    /// message): no PDF, as xetex writes none (`fonts::Locate`).
    pub fatal: Option<String>,
    /// The DVI font numbers pages have selected (dvi.c's `used`).
    pub selected: std::collections::HashSet<i32>,
    /// pdfdev.c's device fonts: one per font name and size located.
    pub dev_fonts: std::collections::HashSet<DevFont>,
    /// spc_dvips.c's PSTricks state.
    pub pst: super::pst::State,
    /// spc_tpic.c's state.
    pub tpic: super::tpic::State,
    /// specials.c's `pt_fixee`: the points `x:` transformations fix, a
    /// stack `x:gsave` and `x:grestore` push and pop (empty: (0, 0)).
    pub fixed_points: Vec<(f64, f64)>,
    /// spc_xtx.c's `scaleFactors`: by `x:bscale`, the factors its
    /// `x:escale` undoes. The slots outlive `scale_depth`, the entries in
    /// use (`scaleFactorCount + 1`): a `x:bscale` that fails still takes
    /// one and leaves what it held.
    pub scale_factors: Vec<(f64, f64)>,
    pub scale_depth: usize,
    /// spc_xtx.c's `overlay_name` (`x:initoverlay`): the overlay
    /// `x:clipoverlay` shows, among the others it hides.
    pub overlay: Vec<u8>,
}

/// A pdfdev.c device font: `pdf_dev_locate_font`'s name (a native font's
/// dvi.c `fontmap_key`: path, face index, direction, `extend`, `slant`,
/// `embolden`; a TFM font's name) and size.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DevFont {
    Native(Vec<u8>, u32, bool, i32, i32, i32, i32),
    Tfm(Vec<u8>, i32),
}

impl Doc {
    /// Whether this document and `old` are the same for every page built
    /// after them, whatever their pages hold (the convergence jump,
    /// `crate::conv`): the page builder reads and changes everything here
    /// but the pages, of which it only adds one (it never reads an earlier
    /// page). So two documents with the same number of pages, the same
    /// forms (the same objects) and everything else equal become the same
    /// document but for those pages when the same later pages are built
    /// into both. `Err`: the first field found to differ. Every field is
    /// named: one added later must be judged here.
    pub fn alike(&self, old: &Doc) -> Result<(), &'static str> {
        let Doc {
            fonts,
            images,
            image_names,
            form_names,
            ximages,
            named,
            reserved_forms,
            reserved_drawn,
            form_images,
            closed,
            outlines,
            docinfo,
            catalog,
            names,
            dests,
            name_trees,
            forms,
            version,
            colors,
            coords,
            bgcolor,
            color_base,
            color_spots,
            color_base_spot,
            tracking,
            scale_factors,
            scale_depth,
            overlay,
            phantom,
            html_anchor,
            html_base,
            nolink,
            check_gotos,
            annot_grow,
            gotos,
            unknown,
            ignored,
            diagnostics,
            default_paper,
            paper,
            landscape,
            pages,
            dvi_comment,
            pictures,
            errors,
            bop,
            eop,
            tounicode,
            fatal,
            selected,
            dev_fonts,
            version_asked,
            pst,
            tpic,
            fixed_points,
            mps_colors,
        } = self;
        // (a page that could not be built may have changed the document)
        if !errors.is_empty() || !old.errors.is_empty() {
            return Err("errors");
        }
        if pages.len() != old.pages.len() {
            return Err("pages");
        }
        if forms.len() != old.forms.len()
            || !forms
                .iter()
                .zip(&old.forms)
                .all(|(a, b)| std::sync::Arc::ptr_eq(a, b))
        {
            return Err("forms");
        }
        fonts.alike(&old.fonts)?;
        if !images.alike(&old.images) {
            return Err("images");
        }
        tounicode.alike(&old.tounicode)?;
        macro_rules! same {
            ($($f:ident),*) => {
                $(if *$f != old.$f {
                    return Err(stringify!($f));
                })*
            };
        }
        same!(
            image_names,
            form_names,
            ximages,
            named,
            reserved_forms,
            reserved_drawn,
            form_images,
            closed,
            outlines,
            docinfo,
            catalog,
            names,
            dests,
            name_trees,
            version,
            colors,
            coords,
            bgcolor,
            color_base,
            color_spots,
            color_base_spot,
            tracking,
            scale_factors,
            scale_depth,
            overlay,
            phantom,
            html_anchor,
            html_base,
            nolink,
            check_gotos,
            annot_grow,
            gotos,
            unknown,
            ignored,
            diagnostics,
            default_paper,
            paper,
            landscape,
            dvi_comment,
            pictures,
            bop,
            eop,
            fatal,
            selected,
            dev_fonts,
            version_asked,
            pst,
            tpic,
            fixed_points,
            mps_colors
        );
        Ok(())
    }

    /// xdvipdfmx stops with `msg`, unless it has stopped already.
    pub fn fatal(&mut self, msg: String) {
        if self.fatal.is_none() {
            self.fatal = Some(msg);
        }
    }

    pub fn new() -> Doc {
        Doc {
            version: (1, 7),
            check_gotos: true,
            ..Doc::default()
        }
    }

    /// The first page's `pdf:majorversion` and `pdf:minorversion`, read
    /// before the page (dvipdfmx.c's `dvi_scan_specials(0, ...)`): the
    /// version for the whole document, writer and filters alike, as no
    /// other page's and no later reading changes it (spc_pdfm.c's handlers
    /// do nothing). Each replaces its half of the configured 1.7
    /// (`dvipdfmx.cfg`'s `V 7`), and pdfobj.c's `pdf_out_set_version` takes
    /// the pair where `10 * major + minor` is in 13..=20
    /// (`PDF_VERSION_MIN`, `PDF_VERSION_MAX`); else it warns and keeps
    /// `pdf_out_init_struct`'s 1 and `PDF_VERSION_DEFAULT`, 15, as the
    /// minor version: TeX Live writes `%PDF-1.?` (`'0' + 15`) for
    /// `pdf:majorversion 2` alone.
    pub fn ask_version(&mut self, asked: AskedVersion) {
        self.version_asked = asked;
        let (maj, min) = (asked.0.unwrap_or(1), asked.1.unwrap_or(7));
        let v = i64::from(maj) * 10 + i64::from(min);
        self.version = if (13..=20).contains(&v) {
            (maj as u32, min as u32)
        } else {
            self.diag(format!("Unsupported PDF version {maj}.{min} ... Ignoring."));
            (1, 15)
        };
    }

    /// The version dvipdfmx has (`pdf_get_version`), which its `D`
    /// command's `%v` gives Ghostscript: the writer's.
    pub fn filter_version(&self) -> (u32, u32) {
        self.version
    }

    /// pdfcolor.c's pdf_color_push: at most `DEV_COLOR_STACK_MAX` (128)
    /// entries with the bottom one; a push beyond is ignored (`false`).
    pub fn color_push(&mut self, c: (Col, Col)) -> bool {
        if self.colors.len() >= 127 {
            self.diag("Color stack overflow. Just ignore.".into());
            return false;
        }
        self.colors.push(c);
        self.color_spots.push(None);
        true
    }

    /// [`Doc::color_push`] of a spot colour (its stand-in `c`).
    pub fn color_push_spot(&mut self, c: (Col, Col), spot: Option<Spot>) -> bool {
        if !self.color_push(c) {
            return false;
        }
        if let Some(top) = self.color_spots.last_mut() {
            *top = spot;
        }
        true
    }

    /// The colour stack's top's spot colour, if it is one.
    pub fn color_spot(&self) -> Option<Spot> {
        match self.colors.len() {
            0 => self.color_base_spot.clone(),
            n => self.color_spots.get(n - 1).cloned().flatten(),
        }
    }

    /// pdfcolor.c's pdf_color_pop: the bottom entry is not popped (and
    /// then nothing is written: `false`).
    pub fn color_pop(&mut self) -> bool {
        if self.colors.pop().is_none() {
            self.diag("Color stack underflow. Just ignore.".into());
            return false;
        }
        self.color_spots.truncate(self.colors.len());
        true
    }

    /// The colour stack's top: (fill, stroke), `None` for the black it
    /// starts with.
    pub fn color_current(&self) -> Option<(Col, Col)> {
        self.colors
            .last()
            .cloned()
            .or_else(|| self.color_base.clone())
    }

    /// pdfdoc.c's `pdf_doc_add_goto` for a link annotation's or an outline
    /// entry's dictionary `d`: its named destination's new name, or none
    /// (the optimisation off, not a link, a destination array, or another
    /// action). `@name` references are followed as `pdf_deref_obj` follows
    /// them: a `/Dest @n` or `/D @n` naming a string is replaced in `d` (the
    /// returned [`Goto`]); an `/A @n` is the named action itself, renamed in
    /// place in [`Doc::named`] (so a second link to it finds the new name,
    /// which no destination has, and takes another: measured, xdvipdfmx
    /// does the same); a reference to an object not yet made is left (the
    /// "Cannot optimize" case).
    pub fn add_goto(&mut self, d: &Dict) -> Option<Goto> {
        if !self.check_gotos {
            return None;
        }
        let unknown = |doc: &mut Doc| {
            doc.diag("Unknown PDF annotation format. Output file may be broken.".into());
            None
        };
        let undefined = |doc: &mut Doc| {
            doc.diag(
                "Cannot optimize PDF annotations. Output file may be broken. \
                 Please restart with option \"-C 0x10\""
                    .into(),
            );
            None
        };
        // `pdf_deref_obj`: Err for a reference to an object not made yet
        let deref = |doc: &Doc, o: Option<&Obj>| -> Result<Option<Obj>, ()> {
            match o {
                Some(Obj::Named(n)) => match doc.named.get(n) {
                    Some(Named::Obj(o)) => Ok(Some(o.clone())),
                    Some(Named::Stream(..)) | Some(Named::Form(_)) | Some(Named::Image(_)) => {
                        Ok(Some(Obj::Null))
                    }
                    None => Err(()),
                },
                o => Ok(o.cloned()),
            }
        };
        match deref(self, d.get(b"Subtype")) {
            Err(()) => return undefined(self),
            Ok(None) => {}
            Ok(Some(Obj::Name(n))) if n == b"Link" => {}
            Ok(Some(Obj::Name(_))) => return None,
            Ok(Some(_)) => return unknown(self),
        }
        let Ok(dest) = deref(self, d.get(b"Dest")) else {
            return undefined(self);
        };
        // where the new name goes: `d` itself, its direct `/A`, or the
        // named action `/A @n`
        let named_action = match d.get(b"A") {
            Some(Obj::Named(n)) => Some(n.clone()),
            _ => None,
        };
        let (in_action, dv) = match deref(self, d.get(b"A")) {
            Err(()) => return undefined(self),
            Ok(None) => (false, dest),
            Ok(Some(Obj::Dict(a))) if dest.is_none() => match deref(self, a.get(b"S")) {
                Err(()) => return undefined(self),
                Ok(Some(Obj::Name(s))) if s == b"GoTo" => match deref(self, a.get(b"D")) {
                    Err(()) => return undefined(self),
                    Ok(dv) => (true, dv),
                },
                Ok(Some(Obj::Name(_))) => return None,
                Ok(_) => return unknown(self),
            },
            Ok(Some(_)) => return unknown(self),
        };
        let old = match dv {
            Some(Obj::Str(s)) => s,
            Some(Obj::Array(_)) => return None,
            _ => return unknown(self),
        };
        let n = self.gotos.len();
        let name = self
            .gotos
            .entry(old)
            .or_insert_with(|| format!("{n:x}").into_bytes())
            .clone();
        if let (true, Some(an)) = (in_action, &named_action) {
            if let Some(Named::Obj(Obj::Dict(a))) = self.named.get_mut(an) {
                a.set(b"D", Obj::Str(name));
            }
            return None;
        }
        Some(Goto { in_action, name })
    }

    pub fn unknown_special(&mut self, what: &str) {
        *self.unknown.entry(what.to_string()).or_insert(0) += 1;
    }

    pub fn ignored_special(&mut self, what: &str) {
        *self.ignored.entry(what.to_string()).or_insert(0) += 1;
    }

    pub fn diag(&mut self, msg: String) {
        if self.diagnostics.len() < 1000 && !self.diagnostics.contains(&msg) {
            self.diagnostics.push(msg);
        }
    }

    /// Whether form `id` is one a `pdf:uxobj` used and no `pdf:bxobj` made
    /// yet ([`Doc::reserved_forms`]).
    pub fn is_reserved(&self, id: u32) -> bool {
        self.reserved_forms.values().any(|&(r, _)| r == id)
    }

    /// The dictionary of named object `n`, if it is a dictionary.
    pub fn named_dict(&self, n: &[u8]) -> Option<&Dict> {
        match self.named.get(n)? {
            Named::Obj(Obj::Dict(d)) => Some(d),
            Named::Stream(d, _) => Some(d),
            _ => None,
        }
    }

    /// `o` with a `@name` reference replaced by the object it names (one
    /// level), for reading values such as an ExtGState's `ca`.
    pub fn deref<'a>(&'a self, o: &'a Obj) -> &'a Obj {
        match o {
            Obj::Named(n) => match self.named.get(n.as_slice()) {
                Some(Named::Obj(x)) => x,
                _ => o,
            },
            _ => o,
        }
    }
}
