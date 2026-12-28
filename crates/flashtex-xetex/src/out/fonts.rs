//! The fonts of the output: each font the XDV stream defines (a native
//! font's `define_native_font`, a TFM font's `fnt_def`), and the display
//! list's `FONT` resources that draw them (spec §5.1, §11.1).
//!
//! * A **native font** is a font instance: a file, a face in it (and the
//!   default variation instance). Its resource has `format` `opentype` with
//!   `glyph_ids` (spec §11.1): the glyphs of `set_glyphs` are glyph ids. The
//!   size, `extend` and `slant` go into each glyph's matrix, so every size
//!   of a face shares one resource.
//! * A **TFM font** is drawn by the Type 1 program its font map entry names
//!   (`pdftex.map`, as TeX Live's `dvipdfmx.cfg` reads it), re-encoded by
//!   the entry's `.enc` file or with the program's built-in encoding; the
//!   resource is Classic's `type1` resource (spec §5.1), with the same key.
//!
//!   A map entry naming a TrueType file (`.ttf`) makes a `truetype`
//!   resource drawn by that file with the entry's `.enc` names (or, with
//!   none, the file's Mac Roman `cmap`), written as xdvipdfmx writes it
//!   ([`super::ttsimple`]). One naming an OpenType (CFF) file makes an
//!   `opentype` resource with the encoding's names, written as xdvipdfmx's
//!   `Type1C` font ([`super::cffsimple`]).
//!
//!   A TFM font with no Type 1 program (no map entry and no VF file, or
//!   the program not found) is drawn from its PK bitmaps as a Type 3 font,
//!   as xdvipdfmx draws it ([`super::pkfont`]); its resource is Classic's
//!   `type3` one.
//!
//! * A **virtual font** is a TFM font with no map entry and a VF file
//!   ([`super::vf`], dvipdfm-x's `vf.c`). It has no resource of its own:
//!   each of its characters is a packet of DVI commands in the fonts its
//!   VF file names, which are located as xdvipdfmx's `dvi_locate_font`
//!   locates them ([`Fonts::located`]): TFM fonts with a map entry, or
//!   virtual fonts again.
//!
//! A font that cannot be drawn this way (a TFM font without a map entry,
//! program, VF file or PK file, a VF file that cannot be read, a native
//! font file that cannot be read) gets a resource with a `problem` (spec
//! §5.1), and the pages using it are flagged INCOMPLETE.

use super::agl::Agl;
use super::fontmap::{enc_name, parse_enc, FontMap, MapIndex, MapMode};
use super::vf::{sqxfw, Tfm, Vf, VfFontDef};
use flashtex_display_list::json::Json;
use flashtex_display_list::sha256::{hex, sha256, Sha256};
use flashtex_engine::displaylist::fixed::Fx;
use flashtex_engine::resolver::Format;
use flashtex_engine::system::StatSig;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// What the runs of a resident engine (`crate::resident`) share of their
/// fonts' output: the font map's index (46,000 lines of `pdftex.map`, a
/// third of a one-page article's keystroke when each run indexed it again)
/// and the font programs read, each kept while its file is unchanged (a
/// stat signature taken before it was read and still the same after; a
/// racy one, within the file system's time tick, keeps nothing); what the
/// output parses of each face of a program ([`FaceData`], by the program's
/// SHA-256 and the face index, so a function of the bytes alone); and the
/// Adobe Glyph List, kept while its files are the same and unchanged.
#[derive(Default)]
pub struct FontCache {
    map: Mutex<Option<(String, StatSig, Arc<MapIndex>)>>,
    programs: Mutex<HashMap<String, Program>>,
    /// By [`face_key`], with the program's SHA-256.
    faces: Mutex<HashMap<[u8; 32], KeptFace>>,
    agl: Mutex<Option<(AglFiles, Arc<Agl>)>>,
    /// By resource key: a simple font's widths as its PDF font has them
    /// ([`Fonts::width_table`]), and by key and code one code's
    /// ([`Fonts::code_width`]).
    width_tables: Mutex<HashMap<[u8; 32], WidthTable>>,
    code_widths: Mutex<CodeWidths>,
    /// What `type1c::load` made of each Type 1 program, by the program's
    /// address (its `Arc` kept with it, so no other program has it).
    type1: Mutex<HashMap<usize, KeptType1>>,
    /// Each Type 1 font used as a native font, made an OpenType font
    /// ([`super::t1native`]), by the Type 1 program's SHA-256.
    native_type1: Mutex<HashMap<[u8; 32], Made>>,
}

/// A font program made from another, and its SHA-256.
type Made = (Arc<Vec<u8>>, [u8; 32]);

/// [`FontCache::type1`]: the program and what loading it made.
type KeptType1 = (Arc<Vec<u8>>, Arc<Result<super::type1c::Loaded, String>>);

/// A simple PDF font's width of each code 0–255, as the PDF writes it
/// (`super::pdf::geometry`); `None` where the program cannot be read.
pub type WidthTable = Option<Arc<Vec<Fx>>>;

/// One code's width of a simple font, by resource key and code
/// ([`Fonts::code_width`]).
type CodeWidths = HashMap<([u8; 32], u16), Fx>;

type KeptFace = ([u8; 32], Arc<FaceData>);

/// The glyph list files found (`agl::LIST_FILES`, in order), each with its
/// signature when read.
type AglFiles = Vec<Option<(String, Option<StatSig>)>>;

/// What the output reads of one face of a font program: the parsed face
/// (`flashtex_pdf::truetype`), what a font's definition takes from it, and
/// the PDF writer's last answers for it (`super::pdf::FaceMemo`). All of it
/// is a function of the program's bytes and the face index.
pub struct FaceData {
    pub font: Result<flashtex_pdf::truetype::TrueTypeFont, String>,
    /// Each glyph's advance (font units); empty when `font` is an error.
    pub advances: Arc<Vec<u16>>,
    /// The `name` table's family (empty if none).
    pub family: String,
    pub memo: Mutex<super::pdf::FaceMemo>,
    /// Its vertical metrics, read the first time a vertical font asks
    /// ([`FaceData::vmetrics`]).
    vmetrics: std::sync::OnceLock<Arc<super::vmetrics::VMetrics>>,
}

impl FaceData {
    pub fn new(program: &Arc<Vec<u8>>, index: u32) -> FaceData {
        let font = flashtex_pdf::truetype::TrueTypeFont::parse_face_shared(program.clone(), index);
        let advances = match &font {
            Ok(f) => (0..f.num_glyphs()).map(|g| f.advance(g)).collect(),
            Err(_) => Vec::new(),
        };
        FaceData {
            font,
            advances: Arc::new(advances),
            family: family_name(program, index).unwrap_or_default(),
            memo: Mutex::default(),
            vmetrics: std::sync::OnceLock::new(),
        }
    }

    /// The vertical metrics of face `index` of `program` (this face's),
    /// read once.
    pub fn vmetrics(&self, program: &[u8], index: u32) -> Arc<super::vmetrics::VMetrics> {
        self.vmetrics
            .get_or_init(|| {
                let (upm, cff) = match &self.font {
                    Ok(f) => (
                        f.units_per_em,
                        f.outlines == flashtex_pdf::truetype::Outlines::Cff,
                    ),
                    Err(_) => (1000, true),
                };
                Arc::new(super::vmetrics::VMetrics::read(
                    program,
                    index,
                    upm,
                    &self.advances,
                    cff,
                ))
            })
            .clone()
    }
}

fn make_native_type1(program: &[u8]) -> Result<Made, String> {
    let made = super::t1native::opentype(program)?;
    let sha = sha256(&made);
    Ok((Arc::new(made), sha))
}

/// A face's key in [`FontCache`]: its program's SHA-256 and its index.
pub fn face_key(sha: &[u8; 32], index: u32) -> [u8; 32] {
    flashtex_display_list::resource::opentype_font_key(sha, index, &[])
}

/// A font file's signature when read, its bytes and their SHA-256.
type Program = (StatSig, Arc<Vec<u8>>, [u8; 32]);

/// A map entry's `.enc` file: its glyph names, and its file name and
/// `/Name` (as [`ResKind::Type1`]'s `enc`).
type MapEncoding = (Vec<Vec<u8>>, Arc<(Vec<u8>, Vec<u8>)>);

impl FontCache {
    /// The index of the map file at `path`.
    fn map_index(&self, path: &str) -> Option<Arc<MapIndex>> {
        let sig = StatSig::of(path);
        let mut kept = self.map.lock().unwrap_or_else(|e| e.into_inner());
        if let (Some((p, s, i)), Some(sig)) = (kept.as_ref(), sig.as_ref()) {
            if p == path && s == sig {
                return Some(i.clone());
            }
        }
        let index = Arc::new(MapIndex::from_vec(std::fs::read(path).ok()?));
        *kept = match sig {
            Some(s) if Some(s) == StatSig::of(path) => Some((path.to_string(), s, index.clone())),
            _ => None,
        };
        Some(index)
    }

    /// The bytes of the font file at `path`, and their SHA-256.
    fn program(&self, path: &str) -> Option<(Arc<Vec<u8>>, [u8; 32])> {
        let sig = StatSig::of(path);
        let mut kept = self.programs.lock().unwrap_or_else(|e| e.into_inner());
        if let (Some((s, d, h)), Some(sig)) = (kept.get(path), sig.as_ref()) {
            if s == sig {
                return Some((d.clone(), *h));
            }
        }
        let data = Arc::new(std::fs::read(path).ok()?);
        let sha = sha256(&data);
        match sig {
            Some(s) if Some(s) == StatSig::of(path) => {
                kept.insert(path.to_string(), (s, data.clone(), sha));
            }
            _ => {
                kept.remove(path);
            }
        }
        Some((data, sha))
    }

    /// Type 1 `program` loaded (`type1c::load`, its warnings dropped),
    /// once while a run's fonts use it: a keystroke's PDF converts its
    /// Type 1 fonts again, and decrypting and reading them was most of
    /// that. (One nothing else holds any more is dropped at the next miss.)
    pub fn type1(&self, program: &Arc<Vec<u8>>) -> Arc<Result<super::type1c::Loaded, String>> {
        let mut kept = self.type1.lock().unwrap_or_else(|e| e.into_inner());
        let at = Arc::as_ptr(program) as usize;
        if let Some((p, l)) = kept.get(&at) {
            if Arc::ptr_eq(p, program) {
                return l.clone();
            }
        }
        kept.retain(|_, (p, _)| Arc::strong_count(p) > 1);
        let l = Arc::new(super::type1c::load(program, &mut Vec::new()));
        kept.insert(at, (program.clone(), l.clone()));
        l
    }

    /// Type 1 `program` (whose SHA-256 is `sha`) as the OpenType font a
    /// native font is drawn from, made once.
    fn native_type1(&self, program: &[u8], sha: &[u8; 32]) -> Result<Made, String> {
        let mut kept = self.native_type1.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(m) = kept.get(sha) {
            return Ok(m.clone());
        }
        let made = make_native_type1(program)?;
        kept.insert(*sha, made.clone());
        Ok(made)
    }

    /// Face `index` of `program` (whose SHA-256 is `sha`), parsed once.
    pub fn face(&self, sha: &[u8; 32], program: &Arc<Vec<u8>>, index: u32) -> Arc<FaceData> {
        let key = face_key(sha, index);
        let mut faces = self.faces.lock().unwrap_or_else(|e| e.into_inner());
        faces
            .entry(key)
            .or_insert_with(|| (*sha, Arc::new(FaceData::new(program, index))))
            .1
            .clone()
    }

    /// The Adobe Glyph List as `Agl::load` reads it now: the files it
    /// finds, read again when another file is found or one changed.
    pub fn agl(&self) -> Arc<Agl> {
        let found = Agl::find_files();
        let files: AglFiles = found
            .iter()
            .map(|f| f.as_ref().map(|p| (p.clone(), StatSig::of(p))))
            .collect();
        let mut kept = self.agl.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((k, agl)) = kept.as_ref() {
            // the same files, each with a signature that holds (a missing
            // or racy one equals none)
            let same = k.len() == files.len()
                && k.iter().zip(&files).all(|(a, b)| match (a, b) {
                    (None, None) => true,
                    (Some((p, Some(s))), Some((q, Some(t)))) => p == q && s == t,
                    _ => false,
                });
            if same {
                return agl.clone();
            }
        }
        let agl = Arc::new(Agl::load_files(&found));
        let after: AglFiles = found
            .iter()
            .map(|f| f.as_ref().map(|p| (p.clone(), StatSig::of(p))))
            .collect();
        *kept = (after == files).then(|| (files, agl.clone()));
        agl
    }

    /// Keep only the programs of `used` (the last run's fonts), and the
    /// faces of the programs kept.
    pub fn retain(&self, used: &HashSet<String>) {
        let mut programs = self.programs.lock().unwrap_or_else(|e| e.into_inner());
        programs.retain(|p, _| used.contains(p));
        let mut shas: HashSet<[u8; 32]> = programs.values().map(|(_, _, h)| *h).collect();
        drop(programs);
        let mut made = self.native_type1.lock().unwrap_or_else(|e| e.into_inner());
        made.retain(|from, _| shas.contains(from));
        shas.extend(made.values().map(|(_, h)| *h));
        drop(made);
        self.faces
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, (sha, _)| shas.contains(sha));
    }
}

/// `define_native_font`'s flags (XeTeX_ext.h).
pub const XDV_FLAG_VERTICAL: u16 = 0x0100;
pub const XDV_FLAG_COLORED: u16 = 0x0200;
pub const XDV_FLAG_EXTEND: u16 = 0x1000;
pub const XDV_FLAG_SLANT: u16 = 0x2000;
pub const XDV_FLAG_EMBOLDEN: u16 = 0x4000;

/// A native font as `define_native_font` defines it.
#[derive(Clone, Debug, PartialEq)]
pub struct NativeDef {
    /// The font file's path, as XeTeX recorded it.
    pub path: Vec<u8>,
    pub index: u32,
    /// The size in DVI units (scaled points).
    pub size: i32,
    pub flags: u16,
    /// `color=RRGGBBAA` (`XDV_FLAG_COLORED`).
    pub rgba: Option<u32>,
    /// `extend=`, `slant=`, `embolden=` as 16.16 fixed point.
    pub extend: Option<i32>,
    pub slant: Option<i32>,
    pub embolden: Option<i32>,
}

/// A TFM font as `fnt_def` defines it.
#[derive(Clone, Debug, PartialEq)]
pub struct TfmDef {
    pub checksum: u32,
    /// Scaled size and design size (DVI units).
    pub size: i32,
    pub dsize: i32,
    pub name: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FontDef {
    Native(NativeDef),
    Tfm(TfmDef),
}

/// A font of a page: one the XDV stream defines, by its DVI number, or
/// one a virtual font's file names, by its place in [`Fonts::located`]
/// (xdvipdfmx keeps both in `loaded_fonts`, with their `source`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontRef {
    Dvi(i32),
    Located(usize),
}

/// A virtual font at a size (vf.c's `struct vf`: xdvipdfmx has one for
/// each size a VF file is used at).
#[derive(Clone, Debug, PartialEq)]
pub struct VfLoaded {
    pub name: Vec<u8>,
    /// The size (DVI units) the packets' fix words are scaled by.
    pub ptsize: i32,
    pub vf: Arc<Vf>,
    /// The fonts the file defines, in its order: the number the packets
    /// select each by, and its place in [`Fonts::located`]. The first is
    /// a packet's font at its start.
    pub dev: Vec<(i32, usize)>,
}

/// What TeX Live's xdvipdfmx makes of a font when a page first selects
/// it (dvi.c `do_fnt`): XeTeX runs the PDF output through xdvipdfmx, and
/// where that stops, xetex writes no PDF (#2545: a `.woff` file or a
/// variable font's named instance, both of which fontconfig lists).
#[derive(Clone, Debug, PartialEq)]
pub enum Locate {
    /// Located: one more of pdfdev.c's device fonts.
    Ok,
    /// xdvipdfmx stops there with this message (`ERROR`).
    Fatal(String),
    /// Located as font id -1 (`pdf_dev_locate_font` found no resource for
    /// it): xdvipdfmx stops at the first string drawn with it
    /// (`pdf_dev_set_string`'s "Invalid font: -1 (n)").
    Invalid,
}

/// What the page builder needs of a defined font.
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub def: FontDef,
    /// What xdvipdfmx makes of it ([`Locate`]).
    pub locate: Locate,
    /// The display-list resource id (0: a virtual font, which has none).
    pub res: u16,
    /// A virtual font: its place in [`Fonts::vfs`].
    pub vf: Option<usize>,
    /// A font a virtual font names: its TFM file's fix words, which its
    /// characters advance by (the engine has the metrics of the XDV
    /// stream's own fonts only). A TFM font of the XDV stream: its TFM
    /// file too, whose widths dvi.c's `dvi_set` scales by `sqxfw` to move
    /// dvipdfmx's `h` (which can differ from TeX's scaling by a unit).
    pub tfm: Option<Arc<Tfm>>,
    /// Why its glyphs cannot be drawn, if they cannot.
    pub problem: Option<String>,
    /// Native fonts: units per em, `hhea` ascender and descender (font
    /// units, the descender negative), each glyph's advance (font units).
    pub upm: u16,
    pub ascent: i16,
    pub descent: i16,
    /// Each glyph's advance: along the line (`vmtx`'s, when it has one,
    /// for a vertical font: `dvi_locate_native_font`).
    pub advances: Arc<Vec<u16>>,
    /// A vertical native font: its face's vertical metrics.
    pub vmetrics: Option<Arc<super::vmetrics::VMetrics>>,
}

impl Loaded {
    /// `extend`, `slant` and `embolden` of a native font (1, 0, 0 if none).
    pub fn transform(&self) -> (f64, f64, f64) {
        match &self.def {
            FontDef::Native(n) => (
                n.extend.map_or(1.0, fix2d),
                n.slant.map_or(0.0, fix2d),
                n.embolden.map_or(0.0, fix2d),
            ),
            FontDef::Tfm(_) => (1.0, 0.0, 0.0),
        }
    }

    /// The advance of glyph `gid` in font units (0 if unknown).
    pub fn advance(&self, gid: u16) -> u16 {
        let a = &self.advances;
        match a.get(gid as usize) {
            Some(&w) => w,
            None => a.last().copied().unwrap_or(0),
        }
    }
}

pub fn fix2d(f: i32) -> f64 {
    f as f64 / 65536.0
}

/// One display-list `FONT` resource.
#[derive(Clone, Debug, PartialEq)]
pub struct FontRes {
    pub id: u16,
    pub key: [u8; 32],
    pub info: Json,
    pub program: Arc<Vec<u8>>,
    pub kind: ResKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ResKind {
    /// A face of an OpenType/TrueType file.
    Native {
        path: String,
        index: u32,
        cff: bool,
        ps_name: String,
        /// The program's SHA-256 (its [`FaceData`]'s key with `index`).
        sha: [u8; 32],
    },
    /// A Type 1 program for a TFM font, with its encoding.
    Type1 {
        path: String,
        ps_name: String,
        encoding: Arc<Vec<Vec<u8>>>,
        /// For an encoding from a `.enc` file: the file as the map names
        /// it and the encoding's own `/Name` (xdvipdfmx's `ident` and
        /// `enc_name`; the fonts of one file share an encoding). `None`:
        /// the program's built-in encoding.
        enc: Option<Arc<(Vec<u8>, Vec<u8>)>>,
        slant: i32,
        extend: i32,
        tfm: Vec<u8>,
    },
    /// A TFM font drawn from its PK bitmaps as a Type 3 font
    /// ([`super::pkfont`]); the resource's program is the display list's
    /// Type 3 bitmap program.
    Pk {
        /// The PK file.
        pk: Arc<Vec<u8>>,
        /// The size in big points (xdvipdfmx's `font_scale`).
        point_size: f64,
        /// The map's `.enc` file's glyph names (xdvipdfmx names the glyph
        /// procedures with them).
        encoding: Option<Arc<Vec<Vec<u8>>>>,
        /// The `.enc` file as the map names it and its `/Name`, as for
        /// [`ResKind::Type1`]'s `enc`: `pdf_close_fonts` gives the Type 3
        /// font that file's shared `/Encoding` and ToUnicode.
        enc: Option<Arc<(Vec<u8>, Vec<u8>)>>,
    },
    /// A TrueType program for a TFM font (xdvipdfmx's simple `TrueType`
    /// font, [`super::ttsimple`]).
    TrueType {
        path: String,
        /// The font's own PostScript name (`tt_get_ps_fontname`).
        ps_name: String,
        /// The map's `.enc` file's names (`None`: the font's Mac Roman
        /// `cmap`), and the file and its `/Name` as for `Type1`.
        encoding: Option<Arc<Vec<Vec<u8>>>>,
        enc: Option<Arc<(Vec<u8>, Vec<u8>)>>,
        slant: i32,
        extend: i32,
    },
    /// An OpenType (CFF) program for a TFM font (xdvipdfmx's `Type1C`
    /// font, [`super::cffsimple`]).
    Type1C {
        path: String,
        /// The CFF's font name (its Name INDEX).
        ps_name: String,
        /// The map's `.enc` names, else the CFF's own encoding's.
        encoding: Arc<Vec<Vec<u8>>>,
        /// For an `.enc` file, as for `Type1`.
        enc: Option<Arc<(Vec<u8>, Vec<u8>)>>,
        slant: i32,
        extend: i32,
    },
    /// Not drawable (see `problem` in its JSON).
    Missing,
}

/// The fonts of one run.
#[derive(Clone, Default)]
pub struct Fonts {
    /// By DVI font number.
    pub defined: HashMap<i32, Loaded>,
    /// The fonts located for virtual fonts ([`FontRef::Located`]).
    pub located: Vec<Loaded>,
    /// The virtual fonts read, each at each size used.
    pub vfs: Vec<Arc<VfLoaded>>,
    /// The VF and TFM files read for them, by font name (`None`: no such
    /// file).
    vf_files: HashMap<Vec<u8>, Option<Arc<Vf>>>,
    tfm_files: HashMap<Vec<u8>, Result<Arc<Tfm>, String>>,
    /// Resources, by id - 1. (Shared by the copies a resident run keeps
    /// at its page checkpoints until one adds a font: a resource's `info`
    /// is a tree, and copying them all was most of copying a document.)
    pub res: Arc<Vec<FontRes>>,
    by_key: HashMap<[u8; 32], u16>,
    map: Option<FontMap>,
    /// Map lines from `x:fontmapline`/`pdf:mapline`, applied once the map
    /// is read.
    pending_lines: Vec<Vec<u8>>,
    programs: HashMap<String, (Arc<Vec<u8>>, [u8; 32])>,
    /// TFM fonts' character widths by resource and code, in thousandths
    /// of the font's size (the PDF's `/Widths`), as the pages use them.
    pub widths: HashMap<u16, std::collections::BTreeMap<u16, f64>>,
    /// A resident engine's runs' shared cache.
    pub cache: Option<Arc<FontCache>>,
    /// Without one, the faces this run parsed ([`Fonts::face_data`]).
    faces: HashMap<[u8; 32], Arc<FaceData>>,
    /// Without one, the width tables made ([`Fonts::width_table`],
    /// [`Fonts::code_width`]), shared by the copies of the document.
    width_tables: Arc<Mutex<HashMap<[u8; 32], WidthTable>>>,
    code_widths: Arc<Mutex<CodeWidths>>,
    /// How many virtual fonts are being read, each for the one before.
    vf_loading: usize,
    /// xdvipdfmx's resource names (`F{n}`) by resource, see
    /// [`Fonts::select`].
    names: HashMap<u16, u32>,
    dpx_selected: std::collections::HashSet<i32>,
    /// dvipdfmx's `loaded_fonts` index of each DVI font selected.
    dpx_loaded: HashMap<i32, u32>,
    dpx_idents: std::collections::HashSet<Vec<u8>>,
    /// dvipdfmx's device font of each DVI font, numbered by font map key.
    dev_idents: HashMap<Vec<u8>, u32>,
    dev_font: HashMap<i32, u32>,
    dpx_count: u32,
    /// How many fonts dvipdfmx's `loaded_fonts` has.
    dpx_loaded_n: u32,
    /// The virtual fonts located ([`Fonts::vfs`] places), and the device
    /// fonts of their own fonts, by place in [`Fonts::located`].
    dpx_vfs: HashSet<usize>,
    dev_located: HashMap<usize, u32>,
    /// PDF fonts that are not one resource each (see [`Fonts::pdf_font`]):
    /// a resource drawn as another's font (a simple font of the same
    /// program and encoding, `create_font_alias`), ...
    pdf_alias: HashMap<u16, u16>,
    /// ... and the TrueType fonts of one resource's other font map keys,
    /// by device font: id [`VARIANT`]` | i` is `variants[i]`, its resource
    /// and its name's number.
    dev_variant: HashMap<u32, u16>,
    variants: Vec<(u16, u32)>,
    /// The PDF fonts (resources or [`VARIANT`]s) of a vertical font map
    /// key: Type 0 fonts with `/Identity-V` (`pdf_font_open_type0`'s
    /// `wmode`).
    vertical: HashSet<u16>,
    /// The [`VARIANT`]s that are a CFF resource's Type 0 font of its other
    /// writing mode: they share the resource's CIDFont (found again by
    /// `pdf_font_cidfont_lookup_cache`), each a Type 0 font of its own.
    shares_cid: HashSet<u16>,
    /// The resources whose CIDFont a vertical Type 0 font was opened on
    /// (`cid.need_vmetrics`): it has `/DW2` and `/W2`.
    need_vmetrics: HashSet<u16>,
}

/// dvi.c's `VF_NESTING_MAX`: how deep a virtual font's character may be
/// another virtual font's.
pub const VF_NESTING_MAX: usize = 16;

/// `kpse_find_file` for a format whose files have `suffix`: the name with
/// the suffix first (unless it has it), then the name as it is.
fn find_suffixed(name: &str, suffix: &str, format: Format) -> Option<String> {
    if !name.ends_with(suffix) {
        if let Some(p) = flashtex_engine::system::find_file(&format!("{name}{suffix}"), format) {
            return Some(p);
        }
    }
    flashtex_engine::system::find_file(name, format)
}

/// The bit of a PDF font id ([`Fonts::pdf_font`]) that is not a resource:
/// a TrueType font map key's own font of a resource.
pub const VARIANT: u16 = 0x8000;

impl Fonts {
    /// Whether a page built after `self` or after `old` reads the same and
    /// leaves the same, as far as the fonts go ([`super::doc::Doc::alike`];
    /// `Err`: the first field found to differ). Every field is named: one
    /// added later must be judged here.
    pub fn alike(&self, old: &Fonts) -> Result<(), &'static str> {
        let Fonts {
            defined,
            located,
            vfs,
            vf_files,
            tfm_files,
            res,
            by_key,
            map,
            pending_lines,
            programs,
            widths,
            // (a resident engine's cache, shared by its runs)
            cache: _,
            // (functions of a program's bytes, keyed by them)
            faces: _,
            width_tables: _,
            code_widths: _,
            vf_loading,
            names,
            dpx_selected,
            dpx_loaded,
            dpx_idents,
            dev_idents,
            dev_font,
            dpx_count,
            dpx_loaded_n,
            dpx_vfs,
            dev_located,
            pdf_alias,
            dev_variant,
            variants,
            vertical,
            shares_cid,
            need_vmetrics,
        } = self;
        // The files looked up and read by name: a page that finds one
        // already read does not look it up again, so the same names (and
        // the same answers) are needed for the same lookups later.
        fn same_keys<K: Eq + std::hash::Hash, V>(
            a: &HashMap<K, V>,
            b: &HashMap<K, V>,
            same: impl Fn(&V, &V) -> bool,
        ) -> bool {
            a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w)))
        }
        let same_vf = |a: &Option<Arc<Vf>>, b: &Option<Arc<Vf>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
            (None, None) => true,
            _ => false,
        };
        let same_tfm = |a: &Result<Arc<Tfm>, String>, b: &Result<Arc<Tfm>, String>| match (a, b) {
            (Ok(a), Ok(b)) => Arc::ptr_eq(a, b) || a == b,
            (Err(a), Err(b)) => a == b,
            _ => false,
        };
        if !same_keys(vf_files, &old.vf_files, same_vf) {
            return Err("fonts: vf_files");
        }
        if !same_keys(tfm_files, &old.tfm_files, same_tfm) {
            return Err("fonts: tfm_files");
        }
        if !same_keys(programs, &old.programs, |a, b| a.1 == b.1) {
            return Err("fonts: programs");
        }
        let same_map = match (map, &old.map) {
            (Some(a), Some(b)) => a.alike(b),
            (None, None) => true,
            _ => false,
        };
        if !same_map {
            return Err("fonts: map");
        }
        macro_rules! same {
            ($($f:ident),*) => {
                $(if *$f != old.$f {
                    return Err(concat!("fonts: ", stringify!($f)));
                })*
            };
        }
        if !(Arc::ptr_eq(res, &old.res) || **res == *old.res) {
            return Err("fonts: res");
        }
        same!(
            defined,
            located,
            vfs,
            by_key,
            pending_lines,
            widths,
            vf_loading,
            names,
            dpx_selected,
            dpx_loaded,
            dpx_idents,
            dev_idents,
            dev_font,
            dpx_count,
            dpx_loaded_n,
            dpx_vfs,
            dev_located,
            pdf_alias,
            dev_variant,
            variants,
            vertical,
            shares_cid,
            need_vmetrics
        );
        Ok(())
    }

    /// Define DVI font `k`; a redefinition with the same parameters keeps
    /// the existing entry.
    pub fn define(&mut self, k: i32, def: FontDef) {
        if self.defined.get(&k).is_some_and(|l| l.def == def) {
            return;
        }
        let mut loaded = match &def {
            FontDef::Native(n) => self.load_native(n),
            FontDef::Tfm(t) => self.load_tfm(t),
        };
        if let (FontDef::Tfm(t), None) = (&def, &loaded.tfm) {
            loaded.tfm = self.tfm_file(&t.name).ok();
        }
        let locate = match &def {
            FontDef::Native(n) => self.native_locate(n),
            // `load_tfm`'s own: a font with nothing to draw it stops
            FontDef::Tfm(_) => loaded.locate.clone(),
        };
        let loaded = Loaded {
            def,
            locate,
            ..loaded
        };
        self.defined.insert(k, loaded);
    }

    /// Font `k`'s device font (`pdf_dev_locate_font`'s, by font map key):
    /// DVI fonts of two TFMs aliasing one resource are two.
    pub fn dev_font(&self, k: FontRef) -> u32 {
        match k {
            FontRef::Dvi(k) => self
                .dev_font
                .get(&k)
                .copied()
                .unwrap_or(u32::MAX - k as u32),
            FontRef::Located(i) => self
                .dev_located
                .get(&i)
                .copied()
                .unwrap_or((u32::MAX / 2).wrapping_sub(i as u32)),
        }
    }

    /// Font `k`'s index in dvipdfmx's `loaded_fonts` (the order in which
    /// fonts were located: a DVI font when it is first selected, a virtual
    /// font's own fonts right after it).
    pub fn loaded_index(&self, k: FontRef) -> Option<u32> {
        match k {
            FontRef::Dvi(k) => self.dpx_loaded.get(&k).copied(),
            FontRef::Located(_) => None,
        }
    }

    /// DVI font `k` is selected (`fnt`). xdvipdfmx loads a font when it is
    /// first selected (dvi.c's `do_fnt`) and names it by its place in its
    /// font cache (`pdf_font_resource_name`): a Type 0 font takes two
    /// places, its CIDFont's and its own, a simple font one, and a simple
    /// font another identifier finds already loaded (another TFM of the
    /// same program and encoding) one place for its alias, keeping the
    /// first's name. A virtual font's own fonts are located when it is
    /// (vf.c's `read_a_font_def`), after its own place in `loaded_fonts`.
    pub fn select(&mut self, k: i32) {
        if !self.dpx_selected.insert(k) {
            return;
        }
        self.dpx_loaded.insert(k, self.dpx_loaded_n);
        self.dpx_loaded_n += 1;
        let Some(l) = self.defined.get(&k) else {
            return;
        };
        if l.problem.is_some() {
            return;
        }
        if let Some(v) = l.vf {
            self.select_vf(v);
            return;
        }
        self.locate_dev(FontRef::Dvi(k));
    }

    /// vf.c's `vf_locate_font` the first time virtual font `v` is located
    /// (at its size): `dvi_locate_font` for each font its file defines.
    fn select_vf(&mut self, v: usize) {
        if !self.dpx_vfs.insert(v) {
            return;
        }
        let Some(vf) = self.vfs.get(v).cloned() else {
            return;
        };
        for &(_, id) in &vf.dev {
            // its own place in `loaded_fonts`
            self.dpx_loaded_n += 1;
            let Some(l) = self.located.get(id) else {
                continue;
            };
            if l.problem.is_some() {
                continue;
            }
            match l.vf {
                Some(sub) => self.select_vf(sub),
                None => self.locate_dev(FontRef::Located(id)),
            }
        }
    }

    /// `pdf_dev_locate_font` (or `dvi_locate_native_font`) for font `k`:
    /// its device font, and its name's number the first time its
    /// identifier is located.
    fn locate_dev(&mut self, k: FontRef) {
        let Some(l) = self.font(k) else {
            return;
        };
        let res = l.res;
        // `dvi_locate_native_font`'s font map key, or the TFM's name (a
        // PK font's at its size: `pdf_dev_locate_font` looks a bitmap font
        // up again at another size)
        let vertical = matches!(&l.def, FontDef::Native(n) if n.flags & XDV_FLAG_VERTICAL != 0);
        let (ident, composite) = match &l.def {
            FontDef::Native(n) => {
                let mut id = n.path.clone();
                let v = vertical;
                id.extend_from_slice(
                    format!(
                        "/{}/{}/{}/{}/{}",
                        n.index,
                        if v { 'V' } else { 'H' },
                        n.extend.unwrap_or(0x10000),
                        n.slant.unwrap_or(0),
                        n.embolden.unwrap_or(0)
                    )
                    .as_bytes(),
                );
                (id, true)
            }
            FontDef::Tfm(t) => {
                let mut id = t.name.clone();
                let pk = self
                    .resource(res)
                    .is_some_and(|r| matches!(r.kind, ResKind::Pk { .. }));
                if pk {
                    id.extend_from_slice(format!("@{}", t.size).as_bytes());
                }
                (id, false)
            }
        };
        let cff = match &l.def {
            FontDef::Native(n) => {
                composite && self.names.contains_key(&res) && is_cff(&n.path, n.index)
            }
            FontDef::Tfm(_) => false,
        };
        // `pdf_dev_locate_font`'s font: one per font map key (and size)
        let n = self.dev_idents.len() as u32;
        let dev = *self.dev_idents.entry(ident.clone()).or_insert(n);
        match k {
            FontRef::Dvi(k) => self.dev_font.insert(k, dev),
            FontRef::Located(i) => self.dev_located.insert(i, dev),
        };
        if !self.dpx_idents.insert(ident) {
            return;
        }
        if vertical {
            self.need_vmetrics.insert(res);
        }
        if cff {
            // A CFF font differing in `extend`, `slant` or `embolden`:
            // `pdf_font_cidfont_lookup_cache` finds its CIDFont (it only
            // tells TrueType ones apart), and `pdf_font_load_font` the
            // Type 0 font of that CIDFont in the same writing mode, so the
            // Type 0 font is an alias (one place, the first's name). In the
            // other mode there is none yet: a new Type 0 font (one place,
            // its own name) of the same CIDFont.
            match self.mode_font(res, vertical) {
                Some(id) => {
                    if id != res {
                        self.dev_variant.insert(dev, id);
                    }
                }
                None if self.variants.len() < VARIANT as usize => {
                    let id = VARIANT | self.variants.len() as u16;
                    self.variants.push((res, self.dpx_count));
                    self.dev_variant.insert(dev, id);
                    self.shares_cid.insert(id);
                    if vertical {
                        self.vertical.insert(id);
                    }
                }
                None => {}
            }
            self.dpx_count += 1;
        } else if composite {
            // A new CIDFont and its Type 0 font. A TrueType font differing
            // in `extend`, `slant` or `embolden` is a font of its own (its
            // CIDFont is never found again with an Identity CMap), drawn
            // by this device font.
            if self.names.contains_key(&res)
                && res & VARIANT == 0
                && self.variants.len() < VARIANT as usize
            {
                let id = VARIANT | self.variants.len() as u16;
                self.variants.push((res, self.dpx_count + 1));
                self.dev_variant.insert(dev, id);
                if vertical {
                    self.vertical.insert(id);
                }
            } else {
                self.names.insert(res, self.dpx_count + 1);
                if vertical {
                    self.vertical.insert(res);
                }
            }
            self.dpx_count += 2;
        } else if self.names.contains_key(&res) {
            // `create_font_alias`
            self.dpx_count += 1;
        } else if let Some(first) = self.simple_font_of(res) {
            // the same program and encoding as a font loaded before (a
            // slanted or extended TFM of an upright one):
            // `pdf_font_load_font` finds that font and makes an alias,
            // which draws with the first's font and name
            self.pdf_alias.insert(res, first);
            self.dpx_count += 1;
        } else {
            self.names.insert(res, self.dpx_count);
            self.dpx_count += 1;
        }
    }

    /// A simple font resource with a name whose program and encoding are
    /// resource `res`'s (`pdf_font_load_font` compares the font file and
    /// the encoding of a Type 1, Type1C or TrueType font, not `slant` or
    /// `extend`).
    fn simple_font_of(&self, res: u16) -> Option<u16> {
        type Key<'a> = (
            u8,
            &'a String,
            Option<&'a Arc<Vec<Vec<u8>>>>,
            Option<&'a Arc<(Vec<u8>, Vec<u8>)>>,
        );
        let key = |r: u16| -> Option<Key<'_>> {
            match &self.resource(r)?.kind {
                ResKind::Type1 {
                    path,
                    encoding,
                    enc,
                    ..
                } => Some((0, path, Some(encoding), enc.as_ref())),
                ResKind::Type1C {
                    path,
                    encoding,
                    enc,
                    ..
                } => Some((1, path, Some(encoding), enc.as_ref())),
                ResKind::TrueType {
                    path,
                    encoding,
                    enc,
                    ..
                } => Some((2, path, encoding.as_ref(), enc.as_ref())),
                _ => None,
            }
        };
        let want = key(res)?;
        let mut named: Vec<u16> = self.names.keys().copied().collect();
        named.sort_unstable_by_key(|r| self.names[r]);
        named.into_iter().find(|&r| key(r) == Some(want))
    }

    /// The PDF font that draws a glyph of resource `res` through device
    /// font `dev` ([`super::doc::DevGlyph::font`]): usually `res` itself;
    /// another resource whose font it is an alias of; or, for a TrueType
    /// font map key other than the resource's first, its own font
    /// ([`VARIANT`]).
    pub fn pdf_font(&self, res: u16, dev: Option<u32>) -> u16 {
        if let Some(&v) = dev.and_then(|d| self.dev_variant.get(&d)) {
            return v;
        }
        self.pdf_alias.get(&res).copied().unwrap_or(res)
    }

    /// CFF resource `res`'s Type 0 font in writing mode `vertical`, if one
    /// is open: the resource's own, or a [`VARIANT`] sharing its CIDFont.
    fn mode_font(&self, res: u16, vertical: bool) -> Option<u16> {
        if self.vertical.contains(&res) == vertical {
            return Some(res);
        }
        (0..self.variants.len() as u16)
            .map(|i| VARIANT | i)
            .find(|id| {
                self.shares_cid.contains(id)
                    && self.variants[(id & !VARIANT) as usize].0 == res
                    && self.vertical.contains(id) == vertical
            })
    }

    /// PDF font `id` is a vertical font's (`/Identity-V`).
    pub fn is_vertical(&self, id: u16) -> bool {
        self.vertical.contains(&id)
    }

    /// The PDF font whose CIDFont PDF font `id` draws with: another's for
    /// a CFF font's Type 0 font of its second writing mode (the
    /// resource's), else its own.
    pub fn cid_owner(&self, id: u16) -> u16 {
        if self.shares_cid.contains(&id) {
            self.pdf_base(id)
        } else {
            id
        }
    }

    /// A vertical Type 0 font was opened on resource `res`'s CIDFont
    /// (`cid.need_vmetrics`): the CIDFont has vertical metrics.
    pub fn needs_vmetrics(&self, res: u16) -> bool {
        self.need_vmetrics.contains(&res)
    }

    /// The resource whose program and kind PDF font `id` has.
    pub fn pdf_base(&self, id: u16) -> u16 {
        if id & VARIANT != 0 {
            if let Some(&(r, _)) = self.variants.get((id & !VARIANT) as usize) {
                return r;
            }
        }
        id
    }

    /// The number in resource `id`'s name (`/F{n}`): xdvipdfmx's (its own
    /// id for a resource no page selected).
    pub fn name(&self, id: u16) -> u32 {
        if id & VARIANT != 0 {
            if let Some(&(_, n)) = self.variants.get((id & !VARIANT) as usize) {
                return n;
            }
        }
        self.names.get(&id).copied().unwrap_or(id as u32)
    }

    pub fn get(&self, k: i32) -> Option<&Loaded> {
        self.defined.get(&k)
    }

    /// The font `r` names.
    pub fn font(&self, r: FontRef) -> Option<&Loaded> {
        match r {
            FontRef::Dvi(k) => self.defined.get(&k),
            FontRef::Located(i) => self.located.get(i),
        }
    }

    pub fn resource(&self, id: u16) -> Option<&FontRes> {
        self.res.get((id as usize).checked_sub(1)?)
    }

    /// `x:fontmapline` / `pdf:mapline`.
    pub fn map_line(&mut self, line: &[u8]) {
        match self.map.as_mut() {
            Some(m) => m.apply_line(line),
            None => self.pending_lines.push(line.to_vec()),
        }
    }

    /// `x:fontmapfile` / `pdf:mapfile` (`\pdfmapfile`): `[+-]file`. An
    /// `Err` where there is no such map file, which changes nothing.
    pub fn map_file(&mut self, arg: &[u8]) -> Result<(), String> {
        let (mode, name) = MapMode::of(arg);
        let end = name.iter().position(u8::is_ascii_whitespace);
        let name = String::from_utf8_lossy(&name[..end.unwrap_or(name.len())]).into_owned();
        if name.is_empty() {
            return Err("No fontmap file specified.".into());
        }
        let data = find_suffixed(&name, ".map", Format::Map)
            .and_then(|p| std::fs::read(p).ok())
            .ok_or_else(|| format!("Couldn't open font map file \"{name}\"."))?;
        self.font_map();
        if let Some(m) = self.map.as_mut() {
            m.apply_file(mode, &data);
        }
        Ok(())
    }

    fn add(&mut self, key: [u8; 32], info: Json, program: Arc<Vec<u8>>, kind: ResKind) -> u16 {
        if let Some(&id) = self.by_key.get(&key) {
            return id;
        }
        let id = u16::try_from(self.res.len() + 1).unwrap_or(u16::MAX);
        Arc::make_mut(&mut self.res).push(FontRes {
            id,
            key,
            info,
            program,
            kind,
        });
        self.by_key.insert(key, id);
        id
    }

    fn missing(&mut self, what: &str, problem: String) -> Loaded {
        let mut h = Sha256::new();
        h.update(b"display-list-v3 font\0none\0");
        h.update(what.as_bytes());
        h.update(b"\0problem\0");
        h.update(problem.as_bytes());
        let key = h.finish();
        let info = Json::Obj(vec![
            ("format".into(), Json::Str("none".into())),
            ("tex_name".into(), Json::Str(what.into())),
            ("problem".into(), Json::Str(problem.clone())),
        ]);
        let res = self.add(key, info, Arc::new(Vec::new()), ResKind::Missing);
        Loaded {
            locate: Locate::Ok,
            def: FontDef::Tfm(TfmDef {
                checksum: 0,
                size: 0,
                dsize: 0,
                name: Vec::new(),
            }),
            res,
            vf: None,
            tfm: None,
            problem: Some(problem),
            upm: 1000,
            ascent: 0,
            descent: 0,
            advances: Arc::new(Vec::new()),
            vmetrics: None,
        }
    }

    fn read_program(&mut self, path: &str) -> Option<(Arc<Vec<u8>>, [u8; 32])> {
        if let Some(p) = self.programs.get(path) {
            return Some(p.clone());
        }
        let (data, sha) = match &self.cache {
            Some(c) => c.program(path)?,
            None => {
                let data = Arc::new(std::fs::read(path).ok()?);
                let sha = sha256(&data);
                (data, sha)
            }
        };
        self.programs.insert(path.to_string(), (data.clone(), sha));
        Some((data, sha))
    }

    /// What xdvipdfmx makes of native font `n` ([`Locate`]), as TeX Live
    /// 2026's dvi.c `dvi_locate_native_font` and cid.c's
    /// `CIDFont_cache_find` decide it: a file that is neither an OpenType
    /// (`OTTO`), TrueType (`0x00010000`, `true`), collection (`ttcf`) nor
    /// Type 1 (`.pfb`) file is not found (dpxfile.c's `qcheck_filetype`:
    /// a `.woff`); a collection's face index past its last face stops
    /// `ttc_read_offset`; any other file's face index above 0 (a named
    /// instance, `instance << 16`) opens no resource
    /// (cidtype2.c's "Invalid TTC index (not TTC font)").
    fn native_locate(&mut self, n: &NativeDef) -> Locate {
        let name = String::from_utf8_lossy(&n.path).into_owned();
        let not_found = || Locate::Fatal(format!("Cannot proceed without the font: {name}"));
        let Some((p, _)) = self.read_program(&name) else {
            return not_found();
        };
        match p.get(..4) {
            Some(b"ttcf") => {
                let faces = p
                    .get(8..12)
                    .map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
                if n.index >= faces {
                    Locate::Fatal("Invalid TTC index number".into())
                } else {
                    Locate::Ok
                }
            }
            Some(b"OTTO" | b"true" | [0, 1, 0, 0]) if n.index > 0 => Locate::Invalid,
            Some(b"OTTO" | b"true" | [0, 1, 0, 0]) => Locate::Ok,
            Some([0x80, 1, ..]) => Locate::Ok,
            _ => not_found(),
        }
    }

    /// Face `index` of the program whose SHA-256 is `sha`, parsed once (by
    /// the resident engine's cache, else once per run).
    pub fn face_data(
        &mut self,
        sha: &[u8; 32],
        program: &Arc<Vec<u8>>,
        index: u32,
    ) -> Arc<FaceData> {
        match &self.cache {
            Some(c) => c.face(sha, program, index),
            None => self
                .faces
                .entry(face_key(sha, index))
                .or_insert_with(|| Arc::new(FaceData::new(program, index)))
                .clone(),
        }
    }

    fn load_native(&mut self, n: &NativeDef) -> Loaded {
        let path = String::from_utf8_lossy(&n.path).into_owned();
        let Some((program, sha)) = self.read_program(&path) else {
            return self.missing(&path, format!("cannot read the font file {path}"));
        };
        let (program, sha) = if super::t1native::is_pfb(&program) {
            let made = match &self.cache {
                Some(c) => c.native_type1(&program, &sha),
                None => make_native_type1(&program),
            };
            match made {
                Ok(m) => m,
                Err(e) => return self.missing(&path, format!("{path}: {e}")),
            }
        } else {
            (program, sha)
        };
        let data = self.face_data(&sha, &program, n.index);
        let font = match &data.font {
            Ok(f) => f,
            Err(e) => return self.missing(&path, format!("{path}: {e}")),
        };
        let cff = font.outlines == flashtex_pdf::truetype::Outlines::Cff;
        let upm = font.units_per_em;
        let ps_name = super::ttsimple::ps_font_name(&program, n.index).map_or_else(
            || font.postscript_name.clone(),
            |n| String::from_utf8_lossy(&n).into_owned(),
        );
        let mut advances = data.advances.clone();
        let vmetrics = (n.flags & XDV_FLAG_VERTICAL != 0).then(|| data.vmetrics(&program, n.index));
        if let Some(a) = vmetrics.as_ref().and_then(|v| v.dvi_advances()) {
            advances = Arc::new(a);
        }
        let key = flashtex_display_list::resource::opentype_font_key(&sha, n.index, &[]);
        let family = data.family.clone();
        let info = Json::Obj(vec![
            ("format".into(), Json::Str("opentype".into())),
            ("glyph_ids".into(), Json::Bool(true)),
            ("face_index".into(), Json::Int(n.index as i64)),
            ("units_per_em".into(), Json::Int(upm as i64)),
            (
                "font_matrix".into(),
                Json::Str(format!("{0} 0 0 {0} 0 0", 1.0 / upm as f64)),
            ),
            (
                "outlines".into(),
                Json::Str(if cff { "cff" } else { "truetype" }.into()),
            ),
            ("variations".into(), Json::Arr(vec![])),
            ("family".into(), Json::Str(family)),
            ("ps_name".into(), Json::Str(ps_name.clone())),
            ("file".into(), Json::Str(path.clone())),
            ("program_sha256".into(), Json::Str(hex(&sha))),
            ("program_bytes".into(), Json::Int(program.len() as i64)),
        ]);
        let res = self.add(
            key,
            info,
            program,
            ResKind::Native {
                path,
                index: n.index,
                cff,
                ps_name,
                sha,
            },
        );
        Loaded {
            locate: Locate::Ok,
            def: FontDef::Native(n.clone()),
            res,
            vf: None,
            tfm: None,
            problem: None,
            upm,
            ascent: font.ascender,
            descent: font.descender,
            advances,
            vmetrics,
        }
    }

    /// Read the font map now rather than at the first TFM font (a hot
    /// spare, `crate::host::spare`, does it while it waits).
    pub fn prewarm(&mut self) {
        self.font_map();
    }

    fn font_map(&mut self) -> &FontMap {
        if self.map.is_none() {
            let path = flashtex_engine::system::find_file("pdftex.map", Format::Map);
            let mut m = match (&self.cache, path) {
                (Some(c), Some(p)) => c.map_index(&p).map(FontMap::over),
                (None, Some(p)) => std::fs::read(p).ok().map(FontMap::from_vec),
                (_, None) => None,
            }
            .unwrap_or_default();
            for l in std::mem::take(&mut self.pending_lines) {
                m.apply_line(&l);
            }
            self.map = Some(m);
        }
        self.map.as_ref().expect("just set")
    }

    /// Face `index` of the program whose SHA-256 is `sha`, if this run
    /// parsed it without a cache ([`Fonts::face_data`]).
    pub fn parsed_face(&self, sha: &[u8; 32], index: u32) -> Option<Arc<FaceData>> {
        self.faces.get(&face_key(sha, index)).cloned()
    }

    /// The width table of the resource whose key is `key` (made by `make`
    /// once, in the resident engine's cache when there is one, which its
    /// runs share; else once per run).
    pub fn width_table(&self, key: &[u8; 32], make: impl FnOnce() -> WidthTable) -> WidthTable {
        let mut tables = match &self.cache {
            Some(c) => c.width_tables.lock(),
            None => self.width_tables.lock(),
        }
        .unwrap_or_else(|e| e.into_inner());
        tables.entry(*key).or_insert_with(make).clone()
    }

    /// The width of code `code` of the resource whose key is `key` (made
    /// by `make` once, as [`Fonts::width_table`]).
    pub fn code_width(&self, key: &[u8; 32], code: u16, make: impl FnOnce() -> Fx) -> Fx {
        let mut widths = match &self.cache {
            Some(c) => c.code_widths.lock(),
            None => self.code_widths.lock(),
        }
        .unwrap_or_else(|e| e.into_inner());
        *widths.entry((*key, code)).or_insert_with(make)
    }

    /// The font files this run read.
    pub fn programs_read(&self) -> HashSet<String> {
        self.programs.keys().cloned().collect()
    }

    /// A TFM font of size `t.size`, as dvi.c's `dvi_locate_font` finds
    /// what draws it: with no font map entry a virtual font, with one
    /// the entry's font program. (xdvipdfmx then tries a PK font, made by
    /// `mktexpk`; this output has no bitmap fonts.)
    fn load_tfm(&mut self, t: &TfmDef) -> Loaded {
        let tfm = String::from_utf8_lossy(&t.name).into_owned();
        if self.font_map().get(&t.name).is_none() {
            return match self.vf_locate(&t.name, t.size) {
                Ok(Some(vf)) => Loaded {
                    locate: Locate::Ok,
                    def: FontDef::Tfm(t.clone()),
                    res: 0,
                    vf: Some(vf),
                    tfm: None,
                    problem: None,
                    upm: 1000,
                    ascent: 0,
                    descent: 0,
                    advances: Arc::new(Vec::new()),
                    vmetrics: None,
                },
                // pdf_font_findresource with no map entry (pdffont.c): the
                // TFM's name is the font file, a Type 1 program with its
                // built-in encoding if there is one, else (the last
                // resort) the PK bitmaps
                Ok(None) => {
                    // (kpathsea's `type1 fonts` suffix; a `.pfa` is no
                    // Type 1 program to dpx_find_type1_file)
                    let pfb = format!("{tfm}.pfb");
                    if flashtex_engine::system::find_file(&pfb, Format::Type1).is_some() {
                        let e = super::fontmap::MapEntry {
                            tfm: t.name.clone(),
                            font_file: Some(pfb.into_bytes()),
                            ..Default::default()
                        };
                        return self.load_entry(t, e);
                    }
                    let why = format!("TFM font {tfm}: no font map entry");
                    self.load_pk(t, &tfm, &tfm, None, why)
                }
                Err(e) => self.missing(&tfm, format!("TFM font {tfm}: its virtual font: {e}")),
            };
        }
        self.load_physical(t)
    }

    /// vf.c's `vf_locate_font`: the virtual font `name` at `ptsize`, read
    /// from its VF file unless it is there at that size already, with the
    /// fonts the file defines located (`read_a_font_def`). `Ok(None)`:
    /// there is no such VF file. An `Err` is where xdvipdfmx stops with a
    /// fatal error.
    fn vf_locate(&mut self, name: &[u8], ptsize: i32) -> Result<Option<usize>, String> {
        if let Some(i) = self
            .vfs
            .iter()
            .position(|v| v.name == name && v.ptsize == ptsize)
        {
            return Ok(Some(i));
        }
        let Some(vf) = self.vf_file(name)? else {
            return Ok(None);
        };
        // vf.c reads without a limit, and a file that names itself at a
        // growing size never ends there
        if self.vf_loading >= VF_NESTING_MAX {
            return Err("Virtual fonts nested too deeply!".into());
        }
        // "This code needs to be able to recurse": the font is there, by
        // name and size, while its own fonts are located
        let this = self.vfs.len();
        let mut loaded = VfLoaded {
            name: name.to_vec(),
            ptsize,
            vf: vf.clone(),
            dev: Vec::new(),
        };
        self.vfs.push(Arc::new(loaded.clone()));
        self.vf_loading += 1;
        for d in &vf.fonts {
            let id = self.locate(d, sqxfw(ptsize, d.size as i32));
            loaded.dev.push((d.font_id, id));
        }
        self.vf_loading -= 1;
        self.vfs[this] = Arc::new(loaded);
        Ok(Some(this))
    }

    /// `dvi_locate_font` for a font a VF file defines, at `ptsize`: its
    /// place in [`Fonts::located`].
    fn locate(&mut self, d: &VfFontDef, ptsize: i32) -> usize {
        let id = self.located.len();
        let t = TfmDef {
            checksum: d.checksum,
            size: ptsize,
            // a fix word of points, as DVI units
            dsize: (d.design_size >> 4) as i32,
            name: d.name.clone(),
        };
        // its place is taken before a virtual font's own fonts are located
        let name = String::from_utf8_lossy(&d.name).into_owned();
        self.located.push(Loaded {
            locate: Locate::Ok,
            def: FontDef::Tfm(t.clone()),
            res: 0,
            vf: None,
            tfm: None,
            problem: Some(format!("TFM font {name}: being located")),
            upm: 1000,
            ascent: 0,
            descent: 0,
            advances: Arc::new(Vec::new()),
            vmetrics: None,
        });
        // "TFM must exist here."
        let loaded = match self.tfm_file(&d.name) {
            Ok(tfm) => Loaded {
                tfm: Some(tfm),
                ..self.load_tfm(&t)
            },
            Err(e) => self.stops(&name, format!("TFM font {name}: {e}"), e),
        };
        self.located[id] = Loaded {
            def: FontDef::Tfm(t),
            ..loaded
        };
        id
    }

    /// mpost.c's `mp_setfont`: the font a MetaPost picture names, at `size`
    /// (DVI units), located as a virtual font's own fonts are.
    pub fn locate_named(&mut self, name: &[u8], size: i32) -> FontRef {
        let same =
            |l: &Loaded| matches!(&l.def, FontDef::Tfm(t) if t.name == name && t.size == size);
        if let Some(id) = self.located.iter().position(same) {
            return FontRef::Located(id);
        }
        let d = VfFontDef {
            name: name.to_vec(),
            ..VfFontDef::default()
        };
        let id = self.locate(&d, size);
        let l = &self.located[id];
        match (&l.problem, l.vf) {
            (Some(_), _) => {}
            (None, Some(v)) => self.select_vf(v),
            (None, None) => self.locate_dev(FontRef::Located(id)),
        }
        FontRef::Located(id)
    }

    /// mpost.c's `is_fontname`.
    pub fn is_font_name(&mut self, name: &[u8]) -> bool {
        self.font_map().get(name).is_some() || self.tfm_file(name).is_ok()
    }

    /// The VF file of font `name` (`kpse_vf_format`), read once.
    fn vf_file(&mut self, name: &[u8]) -> Result<Option<Arc<Vf>>, String> {
        if let Some(v) = self.vf_files.get(name) {
            return Ok(v.clone());
        }
        let n = String::from_utf8_lossy(name).into_owned();
        let read = find_suffixed(&n, ".vf", Format::Vf).and_then(|p| std::fs::read(p).ok());
        let vf = match read {
            Some(d) => Some(Arc::new(Vf::parse(&d)?)),
            None => None,
        };
        self.vf_files.insert(name.to_vec(), vf.clone());
        Ok(vf)
    }

    /// The TFM file of font `name` (tfm.c's `tfm_open`), read once.
    fn tfm_file(&mut self, name: &[u8]) -> Result<Arc<Tfm>, String> {
        if let Some(t) = self.tfm_files.get(name) {
            return t.clone();
        }
        let n = String::from_utf8_lossy(name).into_owned();
        let tfm = match find_suffixed(&n, ".tfm", Format::Tfm) {
            None => Err(format!("Unable to find TFM file \"{n}\".")),
            Some(p) => match std::fs::read(&p) {
                Err(_) => Err(format!("Could not open specified TFM/OFM file \"{n}\".")),
                Ok(d) => Tfm::parse(&d).map(Arc::new),
            },
        };
        self.tfm_files.insert(name.to_vec(), tfm.clone());
        tfm
    }

    /// The Type 1 program a TFM font's map entry names.
    fn load_physical(&mut self, t: &TfmDef) -> Loaded {
        let tfm = String::from_utf8_lossy(&t.name).into_owned();
        let Some(e) = self.font_map().get(&t.name) else {
            let why = format!("TFM font {tfm}: no font map entry");
            return self.load_pk(t, &tfm, &tfm, None, why);
        };
        self.load_entry(t, e)
    }

    /// The font program map entry `e` names for a TFM font.
    fn load_entry(&mut self, t: &TfmDef, e: super::fontmap::MapEntry) -> Loaded {
        let tfm = String::from_utf8_lossy(&t.name).into_owned();
        // (fill_in_defaults: an entry without a font file means the TFM's
        // name)
        let ff = e
            .font_file
            .as_ref()
            .map_or_else(|| tfm.clone(), |f| String::from_utf8_lossy(f).into_owned());
        let is_t1 = ff.ends_with(".pfb") || ff.ends_with(".pfa") || !ff.contains('.');
        if !is_t1 {
            return self.load_truetype(t, &tfm, &e, &ff);
        }
        let Some(path) = find_suffixed(&ff, ".pfb", Format::Type1) else {
            // (`lmroman10-regular`, a name that says no format)
            if !ff.contains('.') {
                return self.load_truetype(t, &tfm, &e, &ff);
            }
            let names = map_encoding(&e).ok().flatten();
            let why = format!("TFM font {tfm}: cannot find {ff}");
            return self.load_pk(t, &tfm, &ff, names, why);
        };
        let Some((program, sha)) = self.read_program(&path) else {
            return self.missing(&tfm, format!("TFM font {tfm}: cannot read {path}"));
        };
        let (names, enc): (Vec<Vec<u8>>, _) = match map_encoding(&e) {
            Ok(Some((n, enc))) => (n, Some(enc)),
            Ok(None) => (builtin_encoding(&program), None),
            Err(enc) => return self.missing(&tfm, format!("TFM font {tfm}: cannot read {enc}")),
        };
        let mut h = Sha256::new();
        h.update(b"display-list-v3 font\0");
        h.update(b"type1");
        h.update(&[0]);
        h.update(&sha);
        for g in &names {
            h.update(g);
            h.update(&[0]);
        }
        h.update(&e.slant.to_le_bytes());
        h.update(&e.extend.to_le_bytes());
        let key = h.finish();
        let ps_name = e
            .ps_name
            .as_ref()
            .map(|p| String::from_utf8_lossy(p).into_owned())
            .unwrap_or_default();
        let lossy = |b: &[u8]| Json::Str(String::from_utf8_lossy(b).into_owned());
        let info = Json::Obj(vec![
            ("tex_name".into(), Json::Str(tfm.clone())),
            ("tex_size".into(), Json::Int(t.size as i64)),
            ("ps_name".into(), Json::Str(ps_name.clone())),
            ("format".into(), Json::Str("type1".into())),
            ("file".into(), Json::Str(path.clone())),
            ("program_sha256".into(), Json::Str(hex(&sha))),
            ("program_bytes".into(), Json::Int(program.len() as i64)),
            ("slant".into(), Json::Int(e.slant as i64)),
            ("extend".into(), Json::Int(e.extend as i64)),
            (
                "font_matrix".into(),
                if e.slant != 0 || e.extend != 0 {
                    let ex = if e.extend != 0 {
                        e.extend as f64 / 1000.0
                    } else {
                        1.0
                    };
                    let sl = e.slant as f64 / 1000.0;
                    Json::Str(format!("{} 0 {} 0.001 0 0", 0.001 * ex, 0.001 * sl))
                } else {
                    Json::Null
                },
            ),
            (
                "encoding".into(),
                Json::Arr(names.iter().map(|g| lossy(g)).collect()),
            ),
        ]);
        let res = self.add(
            key,
            info,
            program,
            ResKind::Type1 {
                path,
                ps_name,
                encoding: Arc::new(names),
                enc,
                slant: e.slant,
                extend: e.extend,
                tfm: t.name.clone(),
            },
        );
        Loaded {
            locate: Locate::Ok,
            def: FontDef::Tfm(t.clone()),
            res,
            vf: None,
            tfm: None,
            problem: None,
            upm: 1000,
            ascent: 0,
            descent: 0,
            advances: Arc::new(Vec::new()),
            vmetrics: None,
        }
    }
}

/// The map entry's `.enc` file: its 256 glyph names, and the file as the
/// map names it with the encoding's `/Name` (`ResKind::Type1`'s `enc`);
/// `Ok(None)` for none, `Err(file)` for one that cannot be read.
#[allow(clippy::type_complexity)]
fn map_encoding(
    e: &super::fontmap::MapEntry,
) -> Result<Option<(Vec<Vec<u8>>, Arc<(Vec<u8>, Vec<u8>)>)>, String> {
    let Some(file) = &e.enc_file else {
        return Ok(None);
    };
    let enc = String::from_utf8_lossy(file).into_owned();
    let data = find_suffixed(&enc, ".enc", Format::Enc).and_then(|p| std::fs::read(p).ok());
    let names = data.as_deref().and_then(parse_enc).ok_or(enc)?;
    // (no `/Name`: a NULL xdvipdfmx would crash on; the file's)
    let name = data
        .as_deref()
        .and_then(enc_name)
        .unwrap_or_else(|| file.clone());
    Ok(Some((names, Arc::new((file.clone(), name)))))
}

impl Fonts {
    /// A TFM font whose map entry names a font file that is not Type 1:
    /// pdffont.c's next tries for a simple font. An OpenType (CFF) file
    /// is a `Type1C` font ([`super::cffsimple`]), a TrueType file
    /// (`pdf_font_open_truetype`, [`super::ttsimple`]) a `TrueType` one;
    /// anything else falls to the PK bitmaps.
    fn load_truetype(
        &mut self,
        t: &TfmDef,
        tfm: &str,
        e: &super::fontmap::MapEntry,
        ff: &str,
    ) -> Loaded {
        // pdf_font_open_type1c: the file as an OpenType font, else as a
        // TrueType one, if it is a CFF font
        let otf = find_suffixed(ff, ".otf", Format::OpenType)
            .or_else(|| find_suffixed(ff, ".ttf", Format::TrueType))
            .and_then(|path| Some((self.read_program(&path)?, path)))
            .filter(|((program, _), _)| super::cffsimple::open(program, 0).is_some());
        if let Some(((program, sha), path)) = otf {
            return self.load_type1c(t, tfm, e, program, sha, path);
        }
        let found = find_suffixed(ff, ".ttf", Format::TrueType)
            .and_then(|path| Some((self.read_program(&path)?, path)))
            .filter(|((program, _), _)| super::ttsimple::is_truetype(program, 0));
        let Some(((program, sha), path)) = found else {
            let names = map_encoding(e).ok().flatten();
            let why = format!("TFM font {tfm}: cannot find {ff} as a TrueType font");
            return self.load_pk(t, tfm, ff, names, why);
        };
        let (names, enc) = match map_encoding(e) {
            Ok(Some((n, enc))) => (Some(Arc::new(n)), Some(enc)),
            Ok(None) => (None, None),
            Err(enc) => return self.missing(tfm, format!("TFM font {tfm}: cannot read {enc}")),
        };
        let ps_name = super::ttsimple::ps_font_name(&program, 0).map_or_else(
            || ff.to_string(),
            |n| String::from_utf8_lossy(&n).into_owned(),
        );
        let mut h = Sha256::new();
        h.update(b"display-list-v3 font\0");
        h.update(b"truetype");
        h.update(&[0]);
        h.update(&sha);
        for g in names.iter().flat_map(|n| n.iter()) {
            h.update(g);
            h.update(&[0]);
        }
        h.update(&e.slant.to_le_bytes());
        h.update(&e.extend.to_le_bytes());
        let key = h.finish();
        let lossy = |b: &[u8]| Json::Str(String::from_utf8_lossy(b).into_owned());
        let info = Json::Obj(vec![
            ("tex_name".into(), Json::Str(tfm.to_string())),
            ("tex_size".into(), Json::Int(t.size as i64)),
            ("ps_name".into(), Json::Str(ps_name.clone())),
            ("format".into(), Json::Str("truetype".into())),
            ("file".into(), Json::Str(path.clone())),
            ("program_sha256".into(), Json::Str(hex(&sha))),
            ("program_bytes".into(), Json::Int(program.len() as i64)),
            ("slant".into(), Json::Int(e.slant as i64)),
            ("extend".into(), Json::Int(e.extend as i64)),
            (
                "encoding".into(),
                names.as_ref().map_or(Json::Null, |n| {
                    Json::Arr(n.iter().map(|g| lossy(g)).collect())
                }),
            ),
        ]);
        let res = self.add(
            key,
            info,
            program,
            ResKind::TrueType {
                path,
                ps_name,
                encoding: names,
                enc,
                slant: e.slant,
                extend: e.extend,
            },
        );
        Loaded {
            locate: Locate::Ok,
            def: FontDef::Tfm(t.clone()),
            res,
            vf: None,
            tfm: None,
            problem: None,
            upm: 1000,
            ascent: 0,
            descent: 0,
            advances: Arc::new(Vec::new()),
            vmetrics: None,
        }
    }

    /// An OpenType (CFF) file for a TFM font: `Type1C`, drawn with the
    /// map's `.enc` names, else the CFF's own encoding (which xdvipdfmx
    /// cannot read when it is a predefined one: no font then).
    fn load_type1c(
        &mut self,
        t: &TfmDef,
        tfm: &str,
        e: &super::fontmap::MapEntry,
        program: Arc<Vec<u8>>,
        sha: [u8; 32],
        path: String,
    ) -> Loaded {
        let Some((cff, name)) = super::cffsimple::open(&program, 0) else {
            return self.missing(tfm, format!("TFM font {tfm}: {path} is not a CFF font"));
        };
        let (names, enc) = match map_encoding(e) {
            Ok(Some((n, enc))) => (n, Some(enc)),
            Ok(None) => match super::cffsimple::builtin_encoding(cff) {
                Some(n) => (n, None),
                None => {
                    return self.missing(
                        tfm,
                        format!("TFM font {tfm}: {path} has a predefined CFF encoding"),
                    )
                }
            },
            Err(enc) => return self.missing(tfm, format!("TFM font {tfm}: cannot read {enc}")),
        };
        let ps_name = String::from_utf8_lossy(&name).into_owned();
        let mut h = Sha256::new();
        h.update(b"display-list-v3 font\0");
        h.update(b"opentype");
        h.update(&[0]);
        h.update(&sha);
        for g in &names {
            h.update(g);
            h.update(&[0]);
        }
        h.update(&e.slant.to_le_bytes());
        h.update(&e.extend.to_le_bytes());
        let key = h.finish();
        let lossy = |b: &[u8]| Json::Str(String::from_utf8_lossy(b).into_owned());
        let info = Json::Obj(vec![
            ("tex_name".into(), Json::Str(tfm.to_string())),
            ("tex_size".into(), Json::Int(t.size as i64)),
            ("ps_name".into(), Json::Str(ps_name.clone())),
            ("format".into(), Json::Str("opentype".into())),
            ("file".into(), Json::Str(path.clone())),
            ("program_sha256".into(), Json::Str(hex(&sha))),
            ("program_bytes".into(), Json::Int(program.len() as i64)),
            ("slant".into(), Json::Int(e.slant as i64)),
            ("extend".into(), Json::Int(e.extend as i64)),
            (
                "encoding".into(),
                Json::Arr(names.iter().map(|g| lossy(g)).collect()),
            ),
        ]);
        let res = self.add(
            key,
            info,
            program,
            ResKind::Type1C {
                path,
                ps_name,
                encoding: Arc::new(names),
                enc,
                slant: e.slant,
                extend: e.extend,
            },
        );
        Loaded {
            locate: Locate::Ok,
            def: FontDef::Tfm(t.clone()),
            res,
            vf: None,
            tfm: None,
            problem: None,
            upm: 1000,
            ascent: 0,
            descent: 0,
            advances: Arc::new(Vec::new()),
            vmetrics: None,
        }
    }

    /// A TFM font with no virtual font, no font program and no PK file:
    /// `pdf_font_findresource` gives -1 and dvi.c's `dvi_locate_font`
    /// stops ("Cannot proceed without .vf or \"physical\" font for PDF
    /// output...") when a page first selects it. Under FlashTeX's confined
    /// reads (its own mode) the font is only noted and the PDF is made.
    fn no_physical(&mut self, tfm: &str, problem: String) -> Loaded {
        let stop = "Cannot proceed without .vf or \"physical\" font for PDF output...";
        self.stops(tfm, problem, stop.into())
    }

    /// A font xdvipdfmx stops at with `stop`.
    fn stops(&mut self, tfm: &str, problem: String, stop: String) -> Loaded {
        let mut l = self.missing(tfm, problem);
        if !flashtex_engine::system::reads_are_confined() {
            l.locate = Locate::Fatal(stop);
        }
        l
    }

    /// pdffont.c's last resort for a simple font, `pdf_font_open_pkfont`:
    /// the PK file of `ident` (the map's font file, or the TFM name) at
    /// pkfont.c's `truedpi`, found as `kpse_find_glyph` finds it (mktexpk
    /// may make it); `problem` if there is none.
    fn load_pk(
        &mut self,
        t: &TfmDef,
        tfm: &str,
        ident: &str,
        encoding: Option<MapEncoding>,
        problem: String,
    ) -> Loaded {
        let (encoding, enc) = match encoding {
            Some((names, enc)) => (Some(names), Some(enc)),
            None => (None, None),
        };
        // dvi.c's `font_scale`: the size in big points (XeTeX's num/den)
        let dvi2pts = 25_400_000.0 / 473_628_672.0 * (72.0 / 254_000.0);
        let point_size = t.size as f64 * dvi2pts;
        if point_size <= 0.0 {
            return self.missing(tfm, problem);
        }
        let design = flashtex_engine::system::find_file(ident, Format::Tfm)
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|d| super::pkfont::tfm_design_size(&d));
        let dpi = design.map_or(super::pkfont::BASE_DPI, |d| {
            super::pkfont::true_dpi(point_size, d)
        });
        // (`dpx_open_pk_font_at` drops a `.pfb` suffix)
        let name = match ident.len().checked_sub(4) {
            Some(k) if ident.is_char_boundary(k) && ident[k..].eq_ignore_ascii_case(".pfb") => {
                &ident[..k]
            }
            _ => ident,
        };
        flashtex_engine::system::pk_init(super::pkfont::BASE_DPI, None);
        let Some(g) = flashtex_engine::system::find_pk(name, dpi) else {
            return self.no_physical(tfm, problem);
        };
        let path = g.path.to_string_lossy().into_owned();
        let Some((pk, sha)) = self.read_program(&path) else {
            return self.no_physical(tfm, problem);
        };
        // the display list's Type 3 bitmap program (§5.1.1)
        let Some(program) = super::pkfont::bitmap_program(pk.as_ref().clone()) else {
            return self.missing(tfm, format!("TFM font {tfm}: {path} is not a PK file"));
        };
        let scale = 0.001 * (72.0 * 1000.0 / super::pkfont::BASE_DPI as f64 / point_size);
        let matrix = format!(
            "{} 0 0 {} 0 0",
            super::num::fmt_num(scale, 8),
            super::num::fmt_num(scale, 8)
        );
        let mut h = Sha256::new();
        h.update(b"display-list-v3 font\0");
        h.update(b"type3 xdvipdfmx"); // (not pdfTeX's of the same file)
        h.update(&[0]);
        h.update(&sha);
        for g in encoding.iter().flatten() {
            h.update(g);
            h.update(&[0]);
        }
        h.update(b"\0matrix\0");
        h.update(matrix.as_bytes());
        let key = h.finish();
        let lossy = |b: &[u8]| Json::Str(String::from_utf8_lossy(b).into_owned());
        let info = Json::Obj(vec![
            ("tex_name".into(), Json::Str(tfm.to_string())),
            ("tex_size".into(), Json::Int(t.size as i64)),
            ("ps_name".into(), Json::Str(String::new())),
            ("format".into(), Json::Str("type3".into())),
            ("file".into(), Json::Str(path.clone())),
            ("program_sha256".into(), Json::Str(hex(&sha256(&program)))),
            ("program_bytes".into(), Json::Int(program.len() as i64)),
            ("slant".into(), Json::Int(0)),
            ("extend".into(), Json::Int(0)),
            ("font_matrix".into(), Json::Str(matrix)),
            (
                "encoding".into(),
                encoding
                    .as_ref()
                    .map(|n| Json::Arr(n.iter().map(|g| lossy(g)).collect()))
                    .unwrap_or(Json::Null),
            ),
            ("dpi".into(), Json::Int(g.dpi as i64)),
        ]);
        let res = self.add(
            key,
            info,
            Arc::new(program),
            ResKind::Pk {
                pk,
                point_size,
                encoding: encoding.map(Arc::new),
                enc,
            },
        );
        Loaded {
            locate: Locate::Ok,
            def: FontDef::Tfm(t.clone()),
            res,
            vf: None,
            tfm: None,
            problem: None,
            upm: 1000,
            ascent: 0,
            descent: 0,
            advances: Arc::new(Vec::new()),
            vmetrics: None,
        }
    }
}

/// Whether the font `path` (face `index` of a collection) has CFF outlines
/// (an `OTTO` sfnt).
fn is_cff(path: &[u8], index: u32) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(p) = std::str::from_utf8(path) else {
        return false;
    };
    let Ok(mut f) = std::fs::File::open(p) else {
        return false;
    };
    let mut tag = [0u8; 4];
    if f.read_exact(&mut tag).is_err() {
        return false;
    }
    if &tag == b"ttcf" {
        let mut off = [0u8; 4];
        if f.seek(SeekFrom::Start(12 + 4 * index as u64)).is_err()
            || f.read_exact(&mut off).is_err()
        {
            return false;
        }
        if f.seek(SeekFrom::Start(u32::from_be_bytes(off) as u64))
            .is_err()
            || f.read_exact(&mut tag).is_err()
        {
            return false;
        }
    }
    &tag == b"OTTO"
}

/// A Type 1 program's built-in encoding (its clear-text `/Encoding`), as
/// 256 glyph names (`.notdef` where none).
pub fn builtin_encoding(program: &[u8]) -> Vec<Vec<u8>> {
    let clear: &[u8] = if program.first() == Some(&0x80) && program.len() >= 6 {
        let len = u32::from_le_bytes([program[2], program[3], program[4], program[5]]) as usize;
        program.get(6..6 + len).unwrap_or(&program[6..])
    } else {
        program
    };
    super::type1c::builtin_encoding(clear)
        .unwrap_or_else(|| vec![None; 256])
        .into_iter()
        .map(|n| n.unwrap_or_else(|| b".notdef".to_vec()))
        .collect()
}

/// The family name (name id 16, else 1) of face `index`, for display.
fn family_name(data: &[u8], index: u32) -> Option<String> {
    let rd16 = |o: usize| data.get(o..o + 2).map(|s| u16::from_be_bytes([s[0], s[1]]));
    let rd32 = |o: usize| {
        data.get(o..o + 4)
            .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
    };
    let dir = if rd32(0)? == 0x7474_6366 {
        rd32(12 + 4 * index as usize)? as usize
    } else {
        0
    };
    let n = rd16(dir + 4)? as usize;
    let mut name_off = None;
    for i in 0..n {
        let rec = dir + 12 + 16 * i;
        if data.get(rec..rec + 4)? == b"name" {
            name_off = Some(rd32(rec + 8)? as usize);
        }
    }
    let t = name_off?;
    let count = rd16(t + 2)? as usize;
    let strings = t + rd16(t + 4)? as usize;
    let mut best: Option<(u8, String)> = None;
    for i in 0..count {
        let r = t + 6 + 12 * i;
        let (pid, eid, nid) = (rd16(r)?, rd16(r + 2)?, rd16(r + 6)?);
        let (len, off) = (rd16(r + 8)? as usize, rd16(r + 10)? as usize);
        let rank = match nid {
            16 => 2,
            1 => 1,
            _ => continue,
        };
        let raw = data.get(strings + off..strings + off + len)?;
        let s = if pid == 3 || (pid == 0) {
            let u: Vec<u16> = raw
                .chunks(2)
                .filter(|c| c.len() == 2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&u)
        } else if pid == 1 && eid == 0 {
            raw.iter().map(|&b| b as char).collect()
        } else {
            continue;
        };
        if best.as_ref().is_none_or(|(r, _)| rank > *r) {
            best = Some((rank, s));
        }
    }
    best.map(|(_, s)| s)
}
