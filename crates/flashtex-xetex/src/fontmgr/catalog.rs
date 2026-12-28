//! The fonts XeTeX's font manager can search: fontconfig's `allFonts`
//! (`XeTeXFontMgr_FC::initialize`) made platform-free. The file list comes
//! from `crates/font-discovery` (the installed and project fonts, PLAN.md
//! §3.1); every name is read here from the files, with FreeType's rules
//! (`sfnt.rs`), as `XeTeXFontMgr_FC::readNames` reads them.

use super::sfnt::{self, Face, FileBytes, NameRecord, SizeParams};
use flashtex_engine::system::StatSig;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// The catalog kept between runs (`system_cached`).
#[cfg(unix)]
mod kept;

// XeTeXFontMgr_FC.cpp's name ids.
const K_FONT_FAMILY_NAME: u16 = 1;
const K_FONT_STYLE_NAME: u16 = 2;
const K_FONT_FULL_NAME: u16 = 4;
const K_PREFERRED_FAMILY_NAME: u16 = 16;
const K_PREFERRED_SUBFAMILY_NAME: u16 = 17;

/// `XeTeXFontMgr::NameCollection`: what `readNames` collects for a face.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameCollection {
    pub family_names: Vec<String>,
    pub style_names: Vec<String>,
    pub full_names: Vec<String>,
    pub ps_name: String,
}

/// `XeTeXFontMgr::appendToList`: append a name unless already present.
pub(crate) fn append_to_list(list: &mut Vec<String>, s: &str) {
    if !list.iter().any(|x| x == s) {
        list.push(s.to_string());
    }
}

/// `XeTeXFontMgr::prependToList`: put a name first, removing it from later
/// in the list.
pub(crate) fn prepend_to_list(list: &mut Vec<String>, s: &str) {
    if let Some(k) = list.iter().position(|x| x == s) {
        list.remove(k);
    }
    list.insert(0, s.to_string());
}

/// `XeTeXFontMgr_FC::readNames` for an sfnt face, from FreeType's name
/// records (`records`, table order) and PostScript name (`ps_name`).
///
/// For ids 1, 2, 4, 16 and 17: a Macintosh Roman record in English
/// (platform 1, encoding 0, language 0) is decoded as Mac Roman and put
/// first; a Unicode (0) or Microsoft (3) record of any encoding and
/// language is decoded as UTF-16BE and appended; any other record is
/// ignored. Typographic family and subfamily names (16, 17), when there
/// are any, replace the legacy ones (1, 2). A face without a PostScript
/// name gets an empty collection (and `addToMaps` then skips it).
pub fn read_names(records: &[NameRecord], ps_name: Option<String>) -> NameCollection {
    let mut names = NameCollection::default();
    let Some(ps) = ps_name else { return names };
    names.ps_name = ps;
    let mut family_names: Vec<String> = Vec::new();
    let mut sub_family_names: Vec<String> = Vec::new();
    for r in records {
        if !matches!(
            r.name_id,
            K_FONT_FULL_NAME
                | K_FONT_FAMILY_NAME
                | K_FONT_STYLE_NAME
                | K_PREFERRED_FAMILY_NAME
                | K_PREFERRED_SUBFAMILY_NAME
        ) {
            continue;
        }
        let (utf8name, preferred) = if r.platform == 1 && r.encoding == 0 && r.language == 0 {
            (sfnt::decode_mac_roman(&r.bytes), true)
        } else if r.platform == 0 || r.platform == 3 {
            (sfnt::decode_utf16be(&r.bytes), false)
        } else {
            continue;
        };
        let list = match r.name_id {
            K_FONT_FULL_NAME => &mut names.full_names,
            K_FONT_FAMILY_NAME => &mut names.family_names,
            K_FONT_STYLE_NAME => &mut names.style_names,
            K_PREFERRED_FAMILY_NAME => &mut family_names,
            _ => &mut sub_family_names,
        };
        if preferred {
            prepend_to_list(list, &utf8name);
        } else {
            append_to_list(list, &utf8name);
        }
    }
    if !family_names.is_empty() {
        names.family_names = family_names;
    }
    if !sub_family_names.is_empty() {
        names.style_names = sub_family_names;
    }
    names
}

/// `XeTeXFontMgr_Mac::readNames` for an sfnt face: one name per list, the
/// name Core Text gives (`appendNameToList`: `CTFontCopyName`, then
/// `CTFontCopyLocalizedName`, which on an English system is the same
/// string, so `appendToList` keeps one). Not every name of the `name`
/// table, as fontconfig's `readNames` ([`read_names`]): TeX Live's macOS
/// `xetex` loads neither `"黑体-简"` nor `"Heiti SC-细体"`, and with the
/// localized style names a family's "regular bit" count (`findFont`)
/// counts one face many times.
///
/// Core Text's name for id `id`: the Macintosh Roman English record
/// (platform 1, encoding 0, language 0), else the Microsoft English one
/// (platform 3, language 0x409), else the first Unicode or Microsoft
/// record. Family is id 16 when the face has one, else id 1; style id 17,
/// else 2; full name id 4. Measured on macOS 26 (2026-12-25) with
/// `CTFontCopyName` on all 523 installed non-hidden sfnt faces: family
/// and style equal for 523 of 523, full name for 514; the other 9 are
/// variable fonts ([`core_text_faces`] names those) and PingFang's
/// collection, whose full names Core Text makes up from family and style.
pub fn core_text_names(records: &[NameRecord], ps_name: Option<String>) -> NameCollection {
    let Some(ps) = ps_name else {
        return NameCollection::default();
    };
    let pick = |id: u16| -> Option<String> {
        let find = |want: &dyn Fn(&NameRecord) -> bool| {
            records.iter().find(|r| r.name_id == id && want(r))
        };
        if let Some(r) = find(&|r| r.platform == 1 && r.encoding == 0 && r.language == 0) {
            return Some(sfnt::decode_mac_roman(&r.bytes));
        }
        find(&|r| r.platform == 3 && r.language == 0x409)
            .or_else(|| find(&|r| r.platform == 0 || r.platform == 3))
            .map(|r| sfnt::decode_utf16be(&r.bytes))
    };
    let one = |n: Option<String>| n.into_iter().collect::<Vec<_>>();
    NameCollection {
        family_names: one(pick(K_PREFERRED_FAMILY_NAME).or_else(|| pick(K_FONT_FAMILY_NAME))),
        style_names: one(pick(K_PREFERRED_SUBFAMILY_NAME).or_else(|| pick(K_FONT_STYLE_NAME))),
        full_names: one(pick(K_FONT_FULL_NAME)),
        ps_name: ps,
    }
}

/// The names fontconfig puts in a face's pattern (`FC_FULLNAME`,
/// `FC_FAMILY`, `FC_STYLE`), which `searchForHostPlatformFonts` and
/// `cacheFamilyMembers` compare a requested name with. Modelled on
/// fontconfig's sfnt query: full names from ids 4 and 18, families from
/// 1, 16 and 21, styles from 2, 17 and 22, every record readNames would
/// decode. Membership is what the search compares; the order is
/// fontconfig's (`FcFreeTypeQueryFaceInternal`: platforms Microsoft,
/// Unicode, Macintosh; name ids 21, 16, 1 for families, 18, 4 for full
/// names, 22, 17, 2 for styles; English first (measured: `FreeSansOblique.otf`'s
/// styles start `Oblique`, its 0x409 record, before 0x402's); then
/// encoding, language and table order),
/// which decides the spelling fontconfig keeps of two names equal but for
/// case and blanks, and so [`super::fclist`]'s hash.
///
/// `variable` marks fontconfig's pattern of a variable font itself
/// (`FcFreeTypeQueryAll`'s instance 0x8000: families only, its weight and
/// width ranges), listed besides the face's default instance and its named
/// instances (#2545).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PatternNames {
    pub full_names: Vec<String>,
    pub families: Vec<String>,
    pub styles: Vec<String>,
    pub variable: bool,
}

pub fn pattern_names(records: &[NameRecord]) -> PatternNames {
    let mut p = PatternNames::default();
    let platform_rank = |pl: u16| match pl {
        3 => 0,
        0 => 1,
        1 => 2,
        _ => 3,
    };
    let id_rank = |id: u16| match id {
        21 | 18 | 22 => 0,
        16 | 4 | 17 => 1,
        _ => 2,
    };
    let is_english = |r: &NameRecord| match r.platform {
        3 => r.language == 0x409,
        1 => r.language == 0,
        _ => false,
    };
    let mut sorted: Vec<(usize, &NameRecord)> = records.iter().enumerate().collect();
    sorted.sort_by_key(|(k, r)| {
        (
            platform_rank(r.platform),
            id_rank(r.name_id),
            !is_english(r),
            r.encoding,
            r.language,
            *k,
        )
    });
    for (_, r) in sorted {
        let list = match r.name_id {
            4 | 18 => &mut p.full_names,
            1 | 16 | 21 => &mut p.families,
            2 | 17 | 22 => &mut p.styles,
            _ => continue,
        };
        let s = if r.platform == 1 && r.encoding == 0 {
            sfnt::decode_mac_roman(&r.bytes)
        } else if r.platform == 0 || r.platform == 3 {
            sfnt::decode_utf16be(&r.bytes)
        } else {
            continue;
        };
        append_to_list(list, &s);
    }
    p
}

/// The pattern names of named instance `strid` (its `subfamilyNameID`):
/// `FcFreeTypeQueryFaceInternal` for a named instance skips name ids 4,
/// 17 and 22 and looks up the instance's name id where it looks up id 2,
/// so the instance's styles are that name's strings and its full names
/// those of id 18 only; without one, fontconfig makes the full name of
/// the English family (trailing blanks removed), a space and the English
/// style (leading blanks removed).
pub fn instance_pattern_names(records: &[NameRecord], strid: u16) -> PatternNames {
    let mut recs: Vec<NameRecord> = records
        .iter()
        .filter(|r| !matches!(r.name_id, 2 | 4 | 17 | 22))
        .cloned()
        .collect();
    recs.extend(
        records
            .iter()
            .filter(|r| r.name_id == strid)
            .map(|r| NameRecord {
                name_id: 2,
                ..r.clone()
            }),
    );
    let mut p = pattern_names(&recs);
    if p.styles.is_empty() {
        // FreeType's style name for the face, else fontconfig's default
        p.styles.push("Regular".to_string());
    }
    if p.full_names.is_empty() {
        // `FcFreeTypeQueryFaceInternal`'s first "en" value of each.
        let english = |ids: &[u16]| -> Option<String> {
            let mut c: Vec<&NameRecord> = recs
                .iter()
                .filter(|r| ids.contains(&r.name_id))
                .filter(|r| match r.platform {
                    3 => r.language & 0x3FF == 0x009,
                    1 => r.language == 0,
                    _ => false,
                })
                .collect();
            let rank = |r: &NameRecord| {
                (
                    match r.platform {
                        3 => 0,
                        0 => 1,
                        _ => 2,
                    },
                    ids.iter().position(|i| *i == r.name_id),
                )
            };
            c.sort_by_key(|r| rank(r));
            c.first().map(|r| {
                if r.platform == 1 {
                    sfnt::decode_mac_roman(&r.bytes)
                } else {
                    sfnt::decode_utf16be(&r.bytes)
                }
            })
        };
        let family = english(&[21, 16, 1]).or_else(|| p.families.first().cloned());
        let style = english(&[2]).or_else(|| p.styles.first().cloned());
        if let (Some(f), Some(st)) = (family, style) {
            p.full_names.push(format!(
                "{} {}",
                f.trim_end_matches(|c: char| c.is_ascii_whitespace()),
                st.trim_start_matches(|c: char| c.is_ascii_whitespace())
            ));
        }
    }
    p
}

/// What `XeTeXFontMgr::getOpSizeRecAndStyleFlags` reads from a face
/// through FreeType and HarfBuzz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyleData {
    /// `(usWeightClass, usWidthClass, fsSelection)` when FreeType has an
    /// `OS/2` table.
    pub os2: Option<(u16, u16, u16)>,
    pub mac_style: u16,
    /// `post.italicAngle`, 16.16.
    pub italic_angle: i32,
    /// `hb_ot_layout_get_size_params`.
    pub size: Option<SizeParams>,
}

/// One face of the catalog: fontconfig's `FcPattern` (file, index and
/// pattern names) plus what readNames and getOpSizeRecAndStyleFlags read.
#[derive(Debug)]
pub struct CatalogFace {
    pub path: PathBuf,
    pub index: u32,
    pub pattern: PatternNames,
    pub names: NameCollection,
    /// Read on first use (when the face is added to a manager's maps).
    style: OnceLock<Option<StyleData>>,
    /// [`CatalogFace::design_size`]'s, with the file's signature it was
    /// read under.
    design: Mutex<Option<(StatSig, f64)>>,
    /// A face of the bundle's font index: its file's basename, fetched
    /// from the bundle before the style is read ([`read_bundle_font_index`]).
    pub fetch: Option<String>,
}

/// Core Text's faces of a variable font (TeX Live's macOS XeTeX,
/// `XeTeXFontMgr_Mac`), each with the names `readNames` gets from Core
/// Text: `None` when Core Text lists the face as the `name` table names it
/// (no `fvar`, no named instance at the default coordinates, or a face of
/// a collection).
///
/// Core Text lists each named instance but those at the default
/// coordinates as a face of its own, and names every face after its
/// instance: full name the `name` table's full name (id 4), a space and
/// the instance's subfamily name; style that subfamily name; PostScript
/// name the instance's (`postScriptNameID`) or the face's, `_` and the
/// subfamily name with blanks as `-`. The default face is named after the
/// instance at the default coordinates too, but its full name ends in the
/// `name` table's subfamily (id 2) and it keeps its own PostScript name.
/// So `STIXTwoText.ttf` is `STIX Two Text Regular` (`STIXTwoText`), `STIX
/// Two Text Medium` (`STIXTwoText_Medium`) ...,
/// `NotoSansSyriac-Regular.ttf` `Noto Sans Syriac Regular Regular`, and
/// TeX Live's `PennstanderVF.ttf` (id 4 `Pennstander Thin`, id 2
/// `Regular`, default instance `Thin`) `Pennstander Thin Regular` with
/// style `Thin`, as is its instance `Regular`.
/// Measured on macOS 26 (2026-12-13) through `NSFontManager`'s family
/// members and `CTFontCopyName`, as `XeTeXFontMgr_Mac` reads them, for
/// every installed variable font not hidden (STIX Two Text, Skia, Kefa III,
/// Noto Sans Syriac, Noto Sans Nag Mundari) and TeX Live's three
/// (Junicode VF, Pennstander) registered for the process.
///
/// XeTeX opens every one of these faces as face 0 of the file
/// (`getFileNameFromCTFont`: FreeType's face whose PostScript name is Core
/// Text's, searched only in a collection), so they share the file's face,
/// its `OS/2` data and the default instance's outlines; they differ only
/// in their names. In a collection no face carries an instance's
/// PostScript name, `getFileNameFromCTFont` fails and the instance cannot
/// be loaded; such instances are not listed (only hidden system fonts,
/// `.SF ...`, are variable collections on macOS 26).
fn core_text_faces(
    src: &FileBytes,
    face: &Face<'_>,
    records: &[NameRecord],
    names: &NameCollection,
) -> Option<Vec<(PatternNames, NameCollection)>> {
    if sfnt::face_count(src).unwrap_or(1) > 1 {
        return None;
    }
    let fvar = face.fvar()?;
    let default = fvar
        .instances
        .iter()
        .find(|n| n.coords.iter().zip(&fvar.axes).all(|(c, a)| *c == a.def))?;
    let full = names.full_names.first()?.clone();
    let english = |id: u16| -> Option<String> {
        let pick = |want: &dyn Fn(&NameRecord) -> bool| {
            records
                .iter()
                .find(|r| r.name_id == id && want(r))
                .map(|r| {
                    if r.platform == 1 {
                        sfnt::decode_mac_roman(&r.bytes)
                    } else {
                        sfnt::decode_utf16be(&r.bytes)
                    }
                })
        };
        pick(&|r| r.platform == 3 && r.language == 0x409)
            .or_else(|| pick(&|r| r.platform == 1 && r.encoding == 0 && r.language == 0))
            .or_else(|| pick(&|r| r.platform == 0 || r.platform == 3))
    };
    let pattern_families = pattern_names(records).families;
    let named = |style: String, full_style: &str, ps: String| {
        let full = format!("{full} {full_style}");
        let pattern = PatternNames {
            full_names: vec![full.clone()],
            families: pattern_families.clone(),
            styles: vec![style.clone()],
            variable: false,
        };
        let names = NameCollection {
            family_names: names.family_names.clone(),
            style_names: vec![style],
            full_names: vec![full],
            ps_name: ps,
        };
        (pattern, names)
    };
    let default_style = english(default.strid)?;
    let id2 = english(2).unwrap_or_else(|| default_style.clone());
    let mut out = vec![named(default_style, &id2, names.ps_name.clone())];
    for (_, ns) in fvar.listed_instances() {
        let Some(style) = english(ns.strid) else {
            continue;
        };
        let ps = (ns.psid != 0xFFFF)
            .then(|| english(ns.psid))
            .flatten()
            .unwrap_or_else(|| format!("{}_{}", names.ps_name, style.replace(' ', "-")));
        out.push(named(style.clone(), &style, ps));
    }
    Some(out)
}

impl CatalogFace {
    /// Reads the face's names; `None` when FreeType could not open it
    /// (`readNames` then returns an empty collection, and the face is
    /// never added; it is left out of the catalog altogether).
    pub fn read(path: &Path, index: u32) -> Option<CatalogFace> {
        CatalogFace::read_as(path, index, None).into_iter().next()
    }

    /// The patterns fontconfig lists for face `index` of the file at
    /// `path`, each as a catalog face (empty when FreeType could not open
    /// it): the face itself and, with `instances` (fontconfig's listing,
    /// Linux) and a variable font, `FcFreeTypeQueryAll`'s named instances
    /// at other than the default coordinates (face index `(i << 16) |
    /// index`; fontconfig's names for the instance, XeTeX's `readNames`
    /// reads the `name` table and FreeType's PostScript name of the
    /// instance) and the pattern of the variable font itself (face index
    /// `index`, the default's names; listed when it varies weight, width
    /// or optical size), in that order.
    ///
    /// Without `instances` (Core Text's listing, macOS), a variable font's
    /// faces are Core Text's ([`core_text_faces`]).
    pub fn read_listed(path: &Path, index: u32, instances: bool) -> Vec<CatalogFace> {
        CatalogFace::read_as(path, index, Some(instances))
    }

    /// [`CatalogFace::read_listed`] with fontconfig's listing
    /// (`Some(true)`), Core Text's (`Some(false)`), or the face alone with
    /// the `name` table's names (`None`, [`CatalogFace::read`]).
    fn read_as(path: &Path, index: u32, listing: Option<bool>) -> Vec<CatalogFace> {
        let instances = listing == Some(true);
        let Ok(src) = FileBytes::open(path) else {
            return Vec::new();
        };
        let Some(face) = Face::open(&src, index) else {
            return Vec::new();
        };
        if face.mac_style().is_none() {
            return Vec::new();
        }
        let records = face.name_records();
        let ps = face.postscript_name(&records);
        let make = |index: u32, pattern: PatternNames, names: NameCollection| CatalogFace {
            path: path.to_path_buf(),
            index,
            pattern,
            names,
            style: OnceLock::new(),
            design: Mutex::new(None),
            fetch: None,
        };
        if listing == Some(false) {
            // Core Text gives no font by name for the system's own faces,
            // whose PostScript name starts with a dot (`.SFNS-Regular`,
            // full name `System Font`): TeX Live 2026's xetex on macOS 26
            // finds none of the 283 names of the installed ones
            // (2026-12-27). AquaKana, whose PostScript name has no dot, is
            // found.
            if ps.as_deref().is_some_and(|n| n.starts_with('.')) {
                return Vec::new();
            }
            let names = core_text_names(&records, ps);
            if let Some(faces) = core_text_faces(&src, &face, &records, &names) {
                return faces
                    .into_iter()
                    .map(|(pattern, names)| make(index, pattern, names))
                    .collect();
            }
            return vec![make(index, pattern_names(&records), names)];
        }
        let names = read_names(&records, ps);
        let mut out = vec![make(index, pattern_names(&records), names.clone())];
        let fvar = if instances { face.fvar() } else { None };
        if let Some(fvar) = fvar {
            for (i, ns) in fvar.listed_instances() {
                let ps = sfnt::instance_postscript_name(&records, &fvar, i);
                out.push(make(
                    (i << 16) | index,
                    instance_pattern_names(&records, ns.strid),
                    read_names(&records, ps),
                ));
            }
            let varies = fvar.axes.iter().any(|a| {
                matches!(&a.tag.to_be_bytes(), b"wght" | b"wdth" | b"opsz") && a.min != a.max
            });
            if varies {
                let mut p = pattern_names(&records);
                p.full_names.clear();
                p.styles.clear();
                p.variable = true;
                out.push(make(index, p, names));
            }
        }
        out
    }

    /// A face whose names came from [`NameCache`]: its style data is read
    /// on first use, as for [`CatalogFace::read`].
    fn from_cache(path: PathBuf, index: u32, pattern: PatternNames, names: NameCollection) -> Self {
        CatalogFace {
            path,
            index,
            pattern,
            names,
            style: OnceLock::new(),
            design: Mutex::new(None),
            fetch: None,
        }
    }

    /// A face with given names and style data, no file (for tests and for
    /// callers that index fonts themselves).
    pub fn synthetic(
        path: PathBuf,
        index: u32,
        pattern: PatternNames,
        names: NameCollection,
        style: Option<StyleData>,
    ) -> CatalogFace {
        let cell = OnceLock::new();
        let _ = cell.set(style);
        CatalogFace {
            path,
            index,
            pattern,
            names,
            style: cell,
            design: Mutex::new(None),
            fetch: None,
        }
    }

    /// `getOpSizeRecAndStyleFlags`'s inputs (`createFont` failing gives
    /// `None`, and the face keeps the defaults).
    pub fn style(&self) -> Option<StyleData> {
        *self.style.get_or_init(|| {
            if let Some(name) = &self.fetch {
                fetch_bundle_font(name);
            }
            read_style(&self.path, self.index)
        })
    }
}

impl CatalogFace {
    /// [`design_size_of_file`] of this face's file and index, read again
    /// only when the file changed: the value read is kept with the file's
    /// [`StatSig`] taken before and after the read (a racy one keeps
    /// nothing), and used while the file has that signature. A lookup by
    /// name asks it at every `\font` (`FontMgr::locate_with`), and a
    /// resident engine's catalog outlives its runs.
    pub fn design_size(&self) -> f64 {
        let path = self.path.to_string_lossy();
        let before = StatSig::of(&path);
        let mut kept = self.design.lock().unwrap_or_else(|e| e.into_inner());
        if let (Some((sig, d)), Some(now)) = (kept.as_ref(), before.as_ref()) {
            if sig == now {
                return *d;
            }
        }
        let d = design_size_of_file(&self.path, self.index);
        *kept = match before {
            Some(sig) if Some(sig) == StatSig::of(&path) => Some((sig, d)),
            _ => None,
        };
        d
    }
}

/// The style data of face `index` of the file at `path`.
pub fn read_style(path: &Path, index: u32) -> Option<StyleData> {
    let src = FileBytes::open(path).ok()?;
    let face = Face::open(&src, index)?;
    Some(StyleData {
        os2: face.os2(),
        mac_style: face.mac_style()?,
        italic_angle: face.italic_angle(),
        size: face.size_params(),
    })
}

/// `XeTeXFontMgr::getDesignSize` for face `index` of the file at `path`:
/// the `size` feature's design size in TeX points, else 10.0 (also for a
/// file that is no sfnt, such as a Type 1 font).
pub fn design_size_of_file(path: &Path, index: u32) -> f64 {
    read_style(path, index)
        .and_then(|s| s.size)
        .map_or(10.0, |p| decipoints_to_tex(p.design_size))
}

/// `getOpSize`'s conversion: PostScript decipoints to TeX points.
pub fn decipoints_to_tex(v: u16) -> f64 {
    f64::from(v) * 72.27 / 72.0 / 10.0
}

/// Font directories the system's font service enumerates beyond
/// `font-discovery`'s [`default_dirs`](flashtex_font_discovery::default_dirs).
///
/// On macOS: the fonts Core Text downloads on demand, under
/// `/System/Library/AssetsV2/com_apple_MobileAsset_Font*/<asset>/AssetData/`
/// (PingFang, Hannotate, Osaka, ...). Measured: `xetex` finds them by name
/// once downloaded (`PingFang SC` resolves to `PingFang.ttc` there). They
/// belong in `default_dirs`; they are added here because this lane does not
/// change `crates/font-discovery`. Elsewhere: none.
pub fn os_extra_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if cfg!(target_os = "macos") {
        let assets = Path::new("/System/Library/AssetsV2");
        if let Ok(entries) = std::fs::read_dir(assets) {
            let mut dirs: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name().is_some_and(|n| {
                        n.to_string_lossy()
                            .starts_with("com_apple_MobileAsset_Font")
                    })
                })
                .collect();
            dirs.sort();
            out.extend(dirs);
        }
    }
    out
}

/// Whether the catalog lists the installed fonts as TeX Live's XeTeX on
/// this platform sees them through fontconfig (`XeTeXFontMgr_FC`, Linux):
/// paths as found, fontconfig's names for variable fonts' named instances
/// and `FcFontList`'s order (#2545). Elsewhere TeX Live's XeTeX asks Core
/// Text (`core_text_faces`).
pub const FC_LISTING: bool = cfg!(target_os = "linux");

/// The listing TeX Live's XeTeX has on this platform, for
/// [`CatalogFace::read_listed`]: fontconfig's on Linux (`Some(true)`), Core
/// Text's on macOS (`Some(false)`), and elsewhere (TeX Live's Windows
/// build uses fontconfig, not modelled there) each face alone (`None`).
const PLATFORM_LISTING: Option<bool> = if cfg!(target_os = "linux") {
    Some(true)
} else if cfg!(target_os = "macos") {
    Some(false)
} else {
    None
};

/// `font-discovery`'s scan of `dirs`, with its `.woff` files: fontconfig
/// lists them (FreeType reads WOFF), and so does Core Text (measured,
/// macOS 26, 2026-12-13: TeX Live 2026's `xetex` with TeX Live's
/// `Gentium-Regular.woff` registered in Core Text for the process finds
/// `Gentium` and `Gentium-Regular` and loads it; `.woff2` files Core Text
/// lists too, but TeX Live's FreeType cannot open them, so such a font is
/// "not loadable" as one not found).
fn scan_index(
    dirs: &[PathBuf],
    on_dir: &mut dyn FnMut(&Path),
) -> flashtex_font_discovery::FontIndex {
    flashtex_font_discovery::FontIndex::scan_traced_woff(dirs, on_dir)
}

/// The (file, face) pairs of a scan: its fonts' faces, then its `.woff`
/// files (one face each: WOFF 1.0 holds no collection).
fn listed_files(index: &flashtex_font_discovery::FontIndex) -> Vec<(PathBuf, u32)> {
    index
        .files()
        .iter()
        .map(|f| (f.path.clone(), f.face_index))
        .chain(index.woff_files().iter().map(|p| (p.clone(), 0)))
        .collect()
}

/// The path a file of the scan is listed under, or `None` for a face
/// listed already. Without fontconfig's listing a symbolic link is listed
/// as its target, and a face once whichever path reaches it (Core Text);
/// with it every path string once (fontconfig's directories).
fn listed_path(
    path: PathBuf,
    index: u32,
    fc: bool,
    seen: &mut std::collections::HashSet<(PathBuf, u32)>,
) -> Option<PathBuf> {
    if fc {
        return seen.insert((path.clone(), index)).then_some(path);
    }
    let is_link = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink());
    // One face per real file: duplicates are found through the canonical
    // path (a linked directory too), but only a linked file is renamed.
    let real = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    let path = if is_link { real.clone() } else { path };
    seen.insert((real, index)).then_some(path)
}

/// fontconfig's `allFonts`: every face XeTeX can find by name, in search
/// order.
#[derive(Debug, Default)]
pub struct FontCatalog {
    faces: Vec<CatalogFace>,
    /// Each font file's [`Stamp`] when its faces' names were read (or the
    /// identity the kept catalog was checked against): a file rewritten in
    /// place since no longer holds what the catalog says it does (#2504).
    stamps: std::collections::HashMap<PathBuf, Stamp>,
    /// [`FontCatalog::stamps_hash`], made once: asked for at every key.
    hash: std::sync::OnceLock<[u64; 2]>,
}

impl FontCatalog {
    /// The faces of the given files, in the given order; a face FreeType
    /// could not open is left out.
    ///
    /// On macOS (Core Text), a file that is a symbolic link is listed
    /// under the path it resolves to, once: the face of a link and of its
    /// target is one face, and Core Text reports the target (measured:
    /// macOS's `/Library/Fonts/Arial Unicode.ttf` links to the copy in
    /// `/System/Library/Fonts/Supplemental`, which is the path `xetex`
    /// writes). On Linux (fontconfig's listing, [`FC_LISTING`]) every path
    /// is kept as found, as fontconfig's `FC_FILE` is, and a variable
    /// font's named instances and variable pattern are faces too
    /// ([`CatalogFace::read_listed`]).
    pub fn from_files<I: IntoIterator<Item = (PathBuf, u32)>>(files: I) -> FontCatalog {
        FontCatalog::from_files_listing(files, PLATFORM_LISTING)
    }

    /// [`FontCatalog::from_files`] with fontconfig's listing (`fc`) or
    /// Core Text's, whatever the platform.
    pub fn from_files_as<I: IntoIterator<Item = (PathBuf, u32)>>(
        files: I,
        fc: bool,
    ) -> FontCatalog {
        FontCatalog::from_files_listing(files, Some(fc))
    }

    fn from_files_listing<I: IntoIterator<Item = (PathBuf, u32)>>(
        files: I,
        listing: Option<bool>,
    ) -> FontCatalog {
        let fc = listing == Some(true);
        let mut seen = std::collections::HashSet::new();
        let mut faces = Vec::new();
        let mut stamps = std::collections::HashMap::new();
        for (path, index) in files {
            let Some(path) = listed_path(path, index, fc, &mut seen) else {
                continue;
            };
            let stamp = file_stamp(&path);
            let read = CatalogFace::read_as(&path, index, listing);
            if !read.is_empty() {
                if let Some(st) = stamp {
                    stamps.insert(path.clone(), st);
                }
            }
            faces.extend(read);
        }
        let c = FontCatalog {
            faces,
            stamps,
            hash: Default::default(),
        };
        if fc {
            c.fc_list_ordered()
        } else {
            c
        }
    }

    /// [`FontCatalog::from_files`] with the names of each face taken from
    /// `cache` when its file has the size and modification time the cache
    /// recorded, else read (and recorded). The result is the same faces with
    /// the same names: the cache only saves reading them.
    pub fn from_files_cached<I: IntoIterator<Item = (PathBuf, u32)>>(
        files: I,
        cache: &mut NameCache,
    ) -> FontCatalog {
        let fc = FC_LISTING;
        let listing = PLATFORM_LISTING;
        let mut seen = std::collections::HashSet::new();
        let mut faces = Vec::new();
        let mut stamps = std::collections::HashMap::new();
        for (path, index) in files {
            let Some(path) = listed_path(path, index, fc, &mut seen) else {
                continue;
            };
            let stamp = file_stamp(&path);
            if let Some(st) = stamp {
                stamps.insert(path.clone(), st);
            }
            if let Some(pats) = stamp.and_then(|st| cache.get(&path, index, st)) {
                for (i, pattern, names) in pats {
                    faces.push(CatalogFace::from_cache(path.clone(), i, pattern, names));
                }
                continue;
            }
            let read = CatalogFace::read_as(&path, index, listing);
            if let Some(st) = stamp {
                if !read.is_empty() {
                    cache.put(&path, index, st, &read);
                }
            }
            faces.extend(read);
        }
        let c = FontCatalog {
            faces,
            stamps,
            hash: Default::default(),
        };
        if fc {
            c.fc_list_ordered()
        } else {
            c
        }
    }

    /// This catalog in `FcFontList`'s order ([`super::fclist`], #2545):
    /// the order TeX Live's Linux XeTeX walks the installed faces in, so a
    /// name two faces share selects the one fontconfig lists first.
    pub fn fc_list_ordered(self) -> FontCatalog {
        let faces =
            super::fclist::fc_list_order(self.faces, |f| (f.path.as_path(), f.index, &f.pattern));
        FontCatalog {
            faces,
            stamps: self.stamps,
            hash: Default::default(),
        }
    }

    /// [`FontCatalog::system`] through the name cache at
    /// [`NameCache::default_path`] (none if there is no cache directory):
    /// a cold lookup by name otherwise reads every installed face's names
    /// (about 1,400 faces, 0.3-1 s on macOS, measured 2026-10-04).
    ///
    /// The catalog itself is also kept between runs (`catalog/kept.rs`,
    /// beside the name cache): while no directory the walk lists and no
    /// font file it visits has changed, a run takes the whole catalog from
    /// there and opens no font file.
    pub fn system_cached(project_root: Option<&Path>) -> FontCatalog {
        let Some(cache_path) = NameCache::default_path() else {
            return FontCatalog::system(project_root);
        };
        let mut dirs = flashtex_font_discovery::scan_dirs(project_root);
        for d in os_extra_dirs() {
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
        #[cfg(unix)]
        return kept::system(&cache_path, &dirs);
        #[cfg(not(unix))]
        FontCatalog::scan_named(&cache_path, &dirs, &mut |_| {}).0
    }

    /// The catalog of `dirs`, its names through the name cache at
    /// `cache_path`, and the scan it was made from; `on_dir` sees every
    /// directory the scan lists, before it is listed.
    fn scan_named(
        cache_path: &Path,
        dirs: &[PathBuf],
        on_dir: &mut dyn FnMut(&Path),
    ) -> (FontCatalog, flashtex_font_discovery::FontIndex) {
        let index = scan_index(dirs, on_dir);
        let mut cache = NameCache::load(cache_path);
        let catalog = FontCatalog::from_files_cached(listed_files(&index), &mut cache);
        cache.save(cache_path);
        (catalog, index)
    }

    /// The catalog of the fonts in `dirs`, in `font-discovery`'s scan order
    /// (directories in the order given, entries sorted, `.otf`, `.ttf` and
    /// `.ttc`, then `.woff`), on Linux in `FcFontList`'s order.
    pub fn scan(dirs: &[PathBuf]) -> FontCatalog {
        FontCatalog::from_files_listing(
            listed_files(&scan_index(dirs, &mut |_| {})),
            PLATFORM_LISTING,
        )
    }

    /// [`FontCatalog::scan`] with fontconfig's listing (`fc`) or Core
    /// Text's, whatever the platform.
    pub fn scan_as(dirs: &[PathBuf], fc: bool) -> FontCatalog {
        FontCatalog::from_files_as(listed_files(&scan_index(dirs, &mut |_| {})), fc)
    }

    /// The installed fonts and a project's own `fonts/` directory:
    /// `font-discovery`'s [`scan_dirs`](flashtex_font_discovery::scan_dirs)
    /// (`FLASHTEX_FONT_DIRS`, the project, then the system's directories),
    /// then [`os_extra_dirs`].
    pub fn system(project_root: Option<&Path>) -> FontCatalog {
        let mut dirs = flashtex_font_discovery::scan_dirs(project_root);
        for d in os_extra_dirs() {
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
        FontCatalog::scan(&dirs)
    }

    /// This catalog with `faces` after its own (the bundle's fonts after the
    /// installed ones).
    pub fn with_faces(mut self, faces: Vec<CatalogFace>) -> FontCatalog {
        self.faces.extend(faces);
        self.hash = Default::default();
        self
    }

    /// The catalog a lookup by name searches: the installed fonts
    /// ([`FontCatalog::system_cached`]), then, with no TeX Live, the
    /// bundle's ([`bundle_faces`], #1783). Every engine, spare and resident
    /// one, makes it here. The bundle is fixed for a process's life, so the
    /// font directories alone still decide when a kept catalog is stale.
    pub fn for_lookup() -> FontCatalog {
        FontCatalog::system_cached(None).with_faces(bundle_faces())
    }

    /// A catalog of faces built by the caller.
    pub fn from_faces(faces: Vec<CatalogFace>) -> FontCatalog {
        FontCatalog {
            faces,
            stamps: Default::default(),
            hash: Default::default(),
        }
    }

    /// Whether the font file at `path` is as it was when this catalog read
    /// its names: its size, modification time and status-change time are
    /// the same (a file the catalog has no stamp for, a bundle face, is
    /// taken as it is). One status call (#2504).
    pub fn still_reads(&self, path: &Path) -> bool {
        match self.stamps.get(path) {
            None => true,
            Some(st) => file_stamp(path).as_ref() == Some(st),
        }
    }

    /// Whether every font file this catalog has a stamp for is as it was
    /// when the catalog read its names (a status call a file): what a
    /// lookup that found nothing depends on (#2504).
    pub fn all_still_read(&self) -> bool {
        self.stamps
            .iter()
            .all(|(p, st)| file_stamp(p).as_ref() == Some(st))
    }

    /// A hash of the faces' files and their stamps: the same for two
    /// catalogs made from the same files as they were, in this process or
    /// another (#2504).
    pub fn stamps_hash(&self) -> [u64; 2] {
        *self.hash.get_or_init(|| {
            let mut seen = std::collections::BTreeMap::new();
            for f in &self.faces {
                seen.entry(&f.path)
                    .or_insert_with(|| self.stamps.get(&f.path));
            }
            flashtex_engine::persist::hash128(format!("{seen:?}").as_bytes())
        })
    }

    pub fn faces(&self) -> &[CatalogFace] {
        &self.faces
    }

    pub fn len(&self) -> usize {
        self.faces.len()
    }

    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// The families a lookup by name finds, one name each, sorted (ignoring
    /// case) and without repeats: what the Mac app's Fonts sheet and its
    /// `\setmainfont{` completion offer (`flashtex-host-unicode
    /// --list-fonts`, app-parity row A9). Each face's first family name
    /// ([`read_names`]' order), which `addToMaps` keys the face's family
    /// under, so `\setmainfont{<it>}` resolves to that face. With
    /// `math_only`, only the families with a face carrying an OpenType
    /// `MATH` table (what `\setmathfont` needs); a bundle face not fetched
    /// yet has no file to look in and is left out of that list.
    pub fn family_names(&self, math_only: bool) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for f in &self.faces {
            let Some(family) = f.names.family_names.first() else {
                continue;
            };
            if family.trim().is_empty() || seen.contains(family.as_str()) {
                continue;
            }
            if math_only && !has_math_table(&f.path, f.index) {
                continue;
            }
            seen.insert(family.clone());
            out.push(family.clone());
        }
        out.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()).then(a.cmp(b)));
        out
    }
}

/// Whether face `index` of the file at `path` has an OpenType `MATH`
/// table (only the table directory is read).
pub fn has_math_table(path: &Path, index: u32) -> bool {
    FileBytes::open(path)
        .ok()
        .and_then(|src| Face::open(&src, index).map(|f| f.table(b"MATH").is_some()))
        .unwrap_or(false)
}

/// A file's size, modification time and status-change time (nanoseconds
/// since the epoch), the key a cached face's names are valid for. The
/// status-change time is set by every write and cannot be set back: a file
/// rewritten in place with another font of the same size, its old
/// modification time put back (`cp -p`), is read again (#2296).
type Stamp = (u64, u128, i128);

fn file_stamp(path: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(path).ok()?;
    let t = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some((
        m.len(),
        t.as_nanos(),
        flashtex_engine::os::file_stat(&m).ctime_ns,
    ))
}

/// The names read from each face, kept between runs in a JSON file: by
/// (path, face index), with the file's [`Stamp`]. A face
/// whose file changed is read again. Only entries used by the last scan are
/// kept, so the file does not grow with fonts that were removed.
#[derive(Default)]
pub struct NameCache {
    old: std::collections::HashMap<(PathBuf, u32), Entry>,
    new: Vec<((PathBuf, u32), Entry)>,
    changed: bool,
}

/// The patterns of one (file, face): ([`CatalogFace::read_listed`]) each
/// face index with its pattern and names.
type Pats = Vec<(u32, PatternNames, NameCollection)>;

#[derive(Clone)]
struct Entry {
    stamp: Stamp,
    pats: Pats,
}

/// The format of the cache file; another version is ignored (2: the
/// file's ctime in its stamp, #2504; 3: a face's named instances and
/// variable pattern, #2545; 4: Core Text's names and named instances of a
/// variable font; 5: both; 6: on macOS one Core Text name per list,
/// `core_text_names`; 7: without macOS's hidden faces).
const NAME_CACHE_VERSION: &str = "flashtex-xetex font names 7";

impl NameCache {
    /// `$FLASHTEX_CACHE_DIR`, else the user's cache directory
    /// (`~/Library/Caches` on macOS, `$XDG_CACHE_HOME` or `~/.cache`
    /// elsewhere, `%LOCALAPPDATA%` on Windows) under `flashtex/`.
    pub fn default_path() -> Option<PathBuf> {
        let var = |k: &str| {
            std::env::var_os(k)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let dir = if let Some(d) = var("FLASHTEX_CACHE_DIR") {
            d
        } else if cfg!(target_os = "macos") {
            var("HOME")?.join("Library/Caches/flashtex")
        } else if cfg!(windows) {
            var("LOCALAPPDATA")?.join("flashtex")
        } else if let Some(x) = var("XDG_CACHE_HOME") {
            x.join("flashtex")
        } else {
            var("HOME")?.join(".cache/flashtex")
        };
        Some(dir.join("xetex-font-names.json"))
    }

    /// The cache at `path`; empty if it is missing, unreadable or of
    /// another version.
    pub fn load(path: &Path) -> NameCache {
        use flashtex_font_discovery::json::{parse, Value};
        let mut c = NameCache::default();
        let Ok(text) = std::fs::read_to_string(path) else {
            return c;
        };
        let Ok(v) = parse(&text) else {
            return c;
        };
        if v.get("version").and_then(Value::as_str) != Some(NAME_CACHE_VERSION) {
            return c;
        }
        let strs = |v: Option<&Value>| -> Option<Vec<String>> {
            v?.as_arr()?
                .iter()
                .map(|s| s.as_str().map(str::to_string))
                .collect()
        };
        for e in v.get("faces").and_then(Value::as_arr).unwrap_or(&[]) {
            let entry = (|| {
                let path = PathBuf::from(e.get("path")?.as_str()?);
                let index = e.get("index")?.as_u64()? as u32;
                let size = e.get("size")?.as_u64()?;
                let mtime: u128 = e.get("mtime")?.as_str()?.parse().ok()?;
                let ctime: i128 = e.get("ctime")?.as_str()?.parse().ok()?;
                let mut pats = Vec::new();
                for p in e.get("pats")?.as_arr()? {
                    let pattern = PatternNames {
                        full_names: strs(p.get("pfull"))?,
                        families: strs(p.get("pfam"))?,
                        styles: strs(p.get("pstyle"))?,
                        variable: p.get("var").is_some(),
                    };
                    let names = NameCollection {
                        family_names: strs(p.get("fam"))?,
                        style_names: strs(p.get("style"))?,
                        full_names: strs(p.get("full"))?,
                        ps_name: p.get("ps")?.as_str()?.to_string(),
                    };
                    pats.push((p.get("index")?.as_u64()? as u32, pattern, names));
                }
                Some((
                    (path, index),
                    Entry {
                        stamp: (size, mtime, ctime),
                        pats,
                    },
                ))
            })();
            if let Some((k, v)) = entry {
                c.old.insert(k, v);
            }
        }
        c
    }

    fn get(&mut self, path: &Path, index: u32, stamp: Stamp) -> Option<Pats> {
        let key = (path.to_path_buf(), index);
        let e = self.old.get(&key).filter(|e| e.stamp == stamp)?.clone();
        let out = e.pats.clone();
        self.new.push((key, e));
        Some(out)
    }

    fn put(&mut self, path: &Path, index: u32, stamp: Stamp, faces: &[CatalogFace]) {
        self.changed = true;
        self.new.push((
            (path.to_path_buf(), index),
            Entry {
                stamp,
                pats: faces
                    .iter()
                    .map(|f| (f.index, f.pattern.clone(), f.names.clone()))
                    .collect(),
            },
        ));
    }

    /// Write the entries the last scan used, if any face was read or one
    /// went away (best effort, through a temporary file and a rename).
    pub fn save(&self, path: &Path) {
        use flashtex_font_discovery::json::{write, Value};
        use std::collections::BTreeMap;
        if !self.changed && self.new.len() == self.old.len() {
            return;
        }
        let arr = |v: &[String]| Value::Arr(v.iter().cloned().map(Value::Str).collect());
        let faces = self
            .new
            .iter()
            .map(|((p, i), e)| {
                let mut m = BTreeMap::new();
                m.insert("path".into(), Value::Str(p.to_string_lossy().into_owned()));
                m.insert("index".into(), Value::Num(f64::from(*i)));
                m.insert("size".into(), Value::Num(e.stamp.0 as f64));
                m.insert("mtime".into(), Value::Str(e.stamp.1.to_string()));
                m.insert("ctime".into(), Value::Str(e.stamp.2.to_string()));
                let pats = e
                    .pats
                    .iter()
                    .map(|(index, pattern, names)| {
                        let mut m = BTreeMap::new();
                        m.insert("index".into(), Value::Num(f64::from(*index)));
                        if pattern.variable {
                            m.insert("var".into(), Value::Num(1.0));
                        }
                        m.insert("pfull".into(), arr(&pattern.full_names));
                        m.insert("pfam".into(), arr(&pattern.families));
                        m.insert("pstyle".into(), arr(&pattern.styles));
                        m.insert("fam".into(), arr(&names.family_names));
                        m.insert("style".into(), arr(&names.style_names));
                        m.insert("full".into(), arr(&names.full_names));
                        m.insert("ps".into(), Value::Str(names.ps_name.clone()));
                        Value::Obj(m)
                    })
                    .collect();
                m.insert("pats".into(), Value::Arr(pats));
                Value::Obj(m)
            })
            .collect();
        let mut top = BTreeMap::new();
        top.insert("version".into(), Value::Str(NAME_CACHE_VERSION.into()));
        top.insert("faces".into(), Value::Arr(faces));
        let mut out = String::new();
        write(&Value::Obj(top), &mut out);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension(format!("json.{}", std::process::id()));
        if std::fs::write(&tmp, out).is_ok() && std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

// ---- the bundle's fonts by name (no-TeX-Live mode) ---------------------------
//
// With no TeX Live, the bundle's OpenType and TrueType fonts can be named
// (`\setmainfont{TeX Gyre Pagella}`), as xelatex finds TeX Live's fonts on
// Linux and Windows through fontconfig. This deliberately differs from
// xelatex on macOS, whose Core Text search does not see TeX Live's trees
// (owner direction, #1783). With a TeX Live the bundle is not used and
// lookups are as before. The bundle is fetched file by file, so its fonts'
// names cannot be read lazily: `texbundle.py pack` has this program write an
// index of every face it packs ([`write_bundle_font_index`]), stored in the
// bundle as FlashTeX's own generated file (TeX Live's files stay as they
// are), and a face's file is fetched only when a lookup selects its family.

/// The index's basename, which the bundle's resolver finds.
pub const BUNDLE_FONT_INDEX: &str = "flashtex-xetex-fonts.json";
/// Where the index lives in the bundle's tree.
/// (`fonts/misc` of `TEXMFVAR`: kpathsea's `misc fonts` path finds it.)
pub const BUNDLE_FONT_INDEX_PATH: &str = "texmf-var/fonts/misc/flashtex/flashtex-xetex-fonts.json";
const BUNDLE_INDEX_VERSION: &str = "flashtex-xetex bundle fonts 1";

/// The index of the faces of `files` (absolute paths in the tree at
/// `root`; other than `.otf`, `.ttf` and `.ttc` files are skipped), with the
/// names [`CatalogFace::read`] reads, in the order given; paths are written
/// relative to `root`. Deterministic: the same files give the same bytes.
pub fn write_bundle_font_index(root: &Path, files: &[PathBuf]) -> String {
    use flashtex_font_discovery::json::{write, Value};
    use std::collections::BTreeMap;
    let arr = |v: &[String]| Value::Arr(v.iter().cloned().map(Value::Str).collect());
    let mut faces = vec![];
    for f in files {
        let ext = f
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "otf" | "ttf" | "ttc") {
            continue;
        }
        let Ok(rel) = f.strip_prefix(root) else {
            continue;
        };
        let n = FileBytes::open(f)
            .ok()
            .and_then(|src| sfnt::face_count(&src))
            .unwrap_or(1);
        for index in 0..n {
            let Some(face) = CatalogFace::read(f, index) else {
                continue;
            };
            let mut m = BTreeMap::new();
            m.insert(
                "path".into(),
                Value::Str(rel.to_string_lossy().replace('\\', "/")),
            );
            m.insert("index".into(), Value::Num(f64::from(index)));
            m.insert("pfull".into(), arr(&face.pattern.full_names));
            m.insert("pfam".into(), arr(&face.pattern.families));
            m.insert("pstyle".into(), arr(&face.pattern.styles));
            m.insert("fam".into(), arr(&face.names.family_names));
            m.insert("style".into(), arr(&face.names.style_names));
            m.insert("full".into(), arr(&face.names.full_names));
            m.insert("ps".into(), Value::Str(face.names.ps_name.clone()));
            faces.push(Value::Obj(m));
        }
    }
    let mut top = BTreeMap::new();
    top.insert("version".into(), Value::Str(BUNDLE_INDEX_VERSION.into()));
    top.insert("faces".into(), Value::Arr(faces));
    let mut out = String::new();
    write(&Value::Obj(top), &mut out);
    out
}

/// The faces of a bundle font index whose tree is at `tree`: each is
/// fetched from the bundle when its style is first read
/// ([`CatalogFace::style`]), which happens only for the family a lookup
/// selects. Empty for a text of another version.
pub fn read_bundle_font_index(tree: &Path, text: &str) -> Vec<CatalogFace> {
    use flashtex_font_discovery::json::{parse, Value};
    let Ok(v) = parse(text) else { return vec![] };
    if v.get("version").and_then(Value::as_str) != Some(BUNDLE_INDEX_VERSION) {
        return vec![];
    }
    let strs = |v: Option<&Value>| -> Option<Vec<String>> {
        v?.as_arr()?
            .iter()
            .map(|s| s.as_str().map(str::to_string))
            .collect()
    };
    let mut out = vec![];
    for e in v.get("faces").and_then(Value::as_arr).unwrap_or(&[]) {
        let face = (|| {
            let rel = e.get("path")?.as_str()?;
            // a relative path inside the tree only
            if rel.starts_with('/') || rel.split('/').any(|c| c == ".." || c.is_empty()) {
                return None;
            }
            let mut f = CatalogFace::from_cache(
                tree.join(rel),
                e.get("index")?.as_u64()? as u32,
                PatternNames {
                    full_names: strs(e.get("pfull"))?,
                    families: strs(e.get("pfam"))?,
                    styles: strs(e.get("pstyle"))?,
                    variable: false,
                },
                NameCollection {
                    family_names: strs(e.get("fam"))?,
                    style_names: strs(e.get("style"))?,
                    full_names: strs(e.get("full"))?,
                    ps_name: e.get("ps")?.as_str()?.to_string(),
                },
            );
            f.fetch = Some(rel.rsplit('/').next()?.to_string());
            Some(f)
        })();
        out.extend(face);
    }
    out
}

/// The bundle's faces, when the engine's files come from a bundle that has
/// the index; none otherwise (with a TeX Live, or a bundle before
/// texbundle-tl2026-4).
pub fn bundle_faces() -> Vec<CatalogFace> {
    use flashtex_engine::resolver::Format;
    let Some(found) = flashtex_engine::system::find_file(BUNDLE_FONT_INDEX, Format::MiscFonts)
    else {
        return vec![];
    };
    let found = found.replace('\\', "/");
    let Some(tree) = found.strip_suffix(BUNDLE_FONT_INDEX_PATH) else {
        return vec![];
    };
    let Ok(text) = std::fs::read_to_string(&found) else {
        return vec![];
    };
    read_bundle_font_index(Path::new(tree), &text)
}

/// Fetches a bundle face's file (by its basename, through the engine's
/// resolver, which fetches from the bundle); its path, if it is there.
pub fn fetch_bundle_font(name: &str) -> Option<PathBuf> {
    use flashtex_engine::resolver::Format;
    flashtex_engine::system::find_file(name, Format::OpenType)
        .or_else(|| flashtex_engine::system::find_file(name, Format::TrueType))
        .map(PathBuf::from)
}

#[cfg(test)]
mod bundle_index_tests {
    use super::*;

    /// The index holds every face of the font files given, with the names
    /// the catalog reads from the files; read back under another tree it
    /// gives the same names at the same relative paths, other files and
    /// paths that leave the tree are skipped.
    #[test]
    fn the_index_round_trips() {
        let dir = std::env::temp_dir().join(format!("ftx-bfi-{}", std::process::id()));
        let fonts = dir.join("texmf-dist/fonts/opentype/x");
        std::fs::create_dir_all(&fonts).unwrap();
        let src = [
            "/System/Library/Fonts/Supplemental/Georgia.ttf",
            "/System/Library/Fonts/Menlo.ttc",
        ];
        let mut files = vec![];
        for s in src {
            let s = Path::new(s);
            if !s.is_file() {
                eprintln!("skipped: no {}", s.display());
                return;
            }
            let d = fonts.join(s.file_name().unwrap());
            std::fs::copy(s, &d).unwrap();
            files.push(d);
        }
        std::fs::write(fonts.join("README"), "x").unwrap();
        files.push(fonts.join("README"));
        let text = write_bundle_font_index(&dir, &files);
        assert_eq!(text, write_bundle_font_index(&dir, &files), "deterministic");
        let tree = Path::new("/elsewhere/tree");
        let faces = read_bundle_font_index(tree, &text);
        // the index holds every platform's names as `CatalogFace::read`
        // reads them (fontconfig's `readNames`), not this platform's listing
        let direct: Vec<CatalogFace> = files[..2]
            .iter()
            .flat_map(|f| {
                let n = FileBytes::open(f)
                    .ok()
                    .and_then(|s| sfnt::face_count(&s))
                    .unwrap();
                (0..n).filter_map(move |i| CatalogFace::read(f, i))
            })
            .collect();
        assert_eq!(faces.len(), direct.len());
        assert!(faces.len() >= 3, "Georgia and Menlo's faces");
        for (a, b) in faces.iter().zip(&direct) {
            assert_eq!(a.names, b.names);
            assert_eq!(a.pattern, b.pattern);
            assert_eq!(a.index, b.index);
            assert_eq!(a.path, tree.join(b.path.strip_prefix(&dir).unwrap()));
            assert!(a.fetch.is_some());
        }
        let bad = text.replace("texmf-dist/fonts", "../fonts");
        assert!(read_bundle_font_index(tree, &bad).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    /// A catalog built through the cache has the faces and names of one
    /// built from the files, both when the cache is empty and when it is
    /// read back; a changed file is read again.
    #[test]
    fn name_cache_round_trip() {
        let fonts: Vec<PathBuf> = [
            "/System/Library/Fonts/Helvetica.ttc",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
        ]
        .iter()
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .collect();
        if fonts.is_empty() {
            eprintln!("skipped: no system fonts to read");
            return;
        }
        let files: Vec<(PathBuf, u32)> = fonts.iter().map(|p| (p.clone(), 0)).collect();
        let plain = FontCatalog::from_files(files.clone());
        let dir = std::env::temp_dir().join(format!("xetex-name-cache-{}", std::process::id()));
        let cache_path = dir.join("names.json");
        let mut c = NameCache::load(&cache_path);
        let first = FontCatalog::from_files_cached(files.clone(), &mut c);
        c.save(&cache_path);
        let mut c2 = NameCache::load(&cache_path);
        assert_eq!(c2.old.len(), plain.len());
        let second = FontCatalog::from_files_cached(files.clone(), &mut c2);
        for cat in [&first, &second] {
            assert_eq!(cat.len(), plain.len());
            for (a, b) in cat.faces().iter().zip(plain.faces()) {
                assert_eq!((&a.path, a.index), (&b.path, b.index));
                assert_eq!(a.names, b.names);
                assert_eq!(a.pattern, b.pattern);
            }
        }
        // An entry whose stamp does not match is not used.
        let key = (fonts[0].clone(), 0);
        let mut c3 = NameCache::load(&cache_path);
        let st = c3.old[&key].stamp;
        assert!(c3.get(&fonts[0], 0, (st.0 + 1, st.1, st.2)).is_none());
        assert!(c3.get(&fonts[0], 0, (st.0, st.1, st.2 + 1)).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod family_list_tests {
    use super::*;

    /// The Latin Modern faces the app bundles (`apps/mac/Fonts`, in the
    /// repository, so the test needs no TeX and no system font).
    fn lm() -> FontCatalog {
        FontCatalog::scan(&[Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/mac/Fonts")])
    }

    /// `--list-fonts` (app-parity row A9): one name per family, sorted,
    /// each a name XeTeX finds by name. The oracle: TeX Live 2025's `xetex`
    /// (3.141592653-2.6-0.999997) with fontconfig pointed at `apps/mac/Fonts`
    /// alone loaded every name below with `\font\x="<name>" at 10pt` (none
    /// "not loadable"; `\fontname` gave the face's full name), and
    /// `\fontdimen22` (a MATH constant) was non-zero for exactly the two
    /// math families (2026-10-21, on the NixOS PC).
    #[test]
    fn the_families_are_the_names_xelatex_finds() {
        let families = lm().family_names(false);
        assert_eq!(families, EXPECTED_FAMILIES, "{families:?}");
        assert_eq!(
            lm().family_names(true),
            ["Latin Modern Math", "NewComputerModernMath"]
        );
    }

    /// A face with no family name is not listed, a family is listed once,
    /// and a math list looks at the file: a synthetic face has none.
    #[test]
    fn repeats_and_nameless_faces_are_left_out() {
        let face = |fam: &[&str]| {
            CatalogFace::synthetic(
                PathBuf::from("/nonexistent.otf"),
                0,
                PatternNames::default(),
                NameCollection {
                    family_names: fam.iter().map(|s| s.to_string()).collect(),
                    ps_name: "X".into(),
                    ..Default::default()
                },
                None,
            )
        };
        let c = FontCatalog::from_faces(vec![
            face(&["beta"]),
            face(&[]),
            face(&["Alpha", "A"]),
            face(&["beta"]),
        ]);
        assert_eq!(c.family_names(false), ["Alpha", "beta"]);
        assert!(c.family_names(true).is_empty());
    }

    const EXPECTED_FAMILIES: &[&str] = &[
        "Latin Modern Math",
        "Latin Modern Mono",
        "Latin Modern Mono Caps",
        "Latin Modern Mono Light",
        "Latin Modern Mono Slanted",
        "Latin Modern Roman",
        "Latin Modern Roman Caps",
        "Latin Modern Roman Demi",
        "Latin Modern Roman Slanted",
        "Latin Modern Roman Unslanted",
        "Latin Modern Sans",
        "Latin Modern Sans Demi Cond",
        "NewComputerModernMath",
        "TeX Gyre Cursor",
        "TeX Gyre Heros",
        "TeX Gyre Termes",
    ];
}
