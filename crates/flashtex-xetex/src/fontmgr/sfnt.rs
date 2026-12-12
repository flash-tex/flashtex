//! The sfnt data XeTeX's font manager reads through FreeType and HarfBuzz,
//! read here from the font file's bytes with the same rules, so the lookup
//! needs neither library (font loading and shaping do; they are not here).
//!
//! * The table directory as FreeType 2.14.1 validates it
//!   (`tt_face_load_font_dir`, `tt_face_lookup_table`).
//! * The `name` records as FreeType keeps them (`tt_face_load_name`) and
//!   hands them out (`FT_Get_Sfnt_Name`), and the PostScript name as
//!   `FT_Get_Postscript_Name` derives it (`sfnt_get_ps_name`).
//! * `OS/2`, `head` and `post` as `FT_Get_Sfnt_Table` returns them, for
//!   `XeTeXFontMgr::getOpSizeRecAndStyleFlags`.
//! * The GPOS `size` feature as HarfBuzz 12.3.2's
//!   `hb_ot_layout_get_size_params` reports it after its sanitizer.
//!
//! Everything reads through [`Bytes`], a file or a slice, a few bytes at a
//! time: a lookup touches only the faces it adds to its maps, and a CJK
//! collection's GPOS can be megabytes.

use std::cell::RefCell;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

/// Random access to a font file's bytes.
pub trait Bytes {
    /// The file's size.
    fn size(&self) -> u64;
    /// `len` bytes at `off`, or `None` when they are not all there.
    fn read(&self, off: u64, len: usize) -> Option<Vec<u8>>;
}

impl Bytes for Vec<u8> {
    fn size(&self) -> u64 {
        self.len() as u64
    }
    fn read(&self, off: u64, len: usize) -> Option<Vec<u8>> {
        let start = usize::try_from(off).ok()?;
        self.get(start..start.checked_add(len)?).map(<[u8]>::to_vec)
    }
}

/// A font file read with seeks, or, for a WOFF file, the sfnt FreeType
/// unpacks it to (`woff_open_font`), in memory.
pub struct FileBytes {
    inner: Inner,
}

enum Inner {
    File { file: RefCell<File>, size: u64 },
    Mem(Vec<u8>),
}

impl FileBytes {
    pub fn open(path: &std::path::Path) -> std::io::Result<FileBytes> {
        let mut file = File::open(path)?;
        let size = file.metadata()?.len();
        let mut magic = [0u8; 4];
        if size >= 44 && file.read_exact(&mut magic).is_ok() && &magic == b"wOFF" {
            let mut all = Vec::with_capacity(size as usize);
            file.seek(SeekFrom::Start(0))?;
            file.read_to_end(&mut all)?;
            return woff_to_sfnt(&all)
                .map(|m| FileBytes {
                    inner: Inner::Mem(m),
                })
                .ok_or_else(|| std::io::Error::other("invalid WOFF file"));
        }
        Ok(FileBytes {
            inner: Inner::File {
                file: RefCell::new(file),
                size,
            },
        })
    }
}

impl Bytes for FileBytes {
    fn size(&self) -> u64 {
        match &self.inner {
            Inner::File { size, .. } => *size,
            Inner::Mem(m) => m.len() as u64,
        }
    }
    fn read(&self, off: u64, len: usize) -> Option<Vec<u8>> {
        match &self.inner {
            Inner::Mem(m) => m.read(off, len),
            Inner::File { file, size } => {
                if off.checked_add(len as u64)? > *size {
                    return None;
                }
                let mut f = file.borrow_mut();
                f.seek(SeekFrom::Start(off)).ok()?;
                let mut buf = vec![0u8; len];
                f.read_exact(&mut buf).ok()?;
                Some(buf)
            }
        }
    }
}

/// FreeType 2.14.1's `woff_open_font` (sfwoff.c): the sfnt a WOFF 1.0 file
/// holds, with FreeType's checks (`None` where it refuses the file): table
/// directory sorted by tag, the tables contiguous in offset order, each
/// zlib stream (`FT_Gzip_Uncompress`, a zlib or gzip header) unpacking to
/// its original length, and the sfnt laid out as FreeType lays it out.
/// FreeType reads WOFF files (it is built with its zlib), so fontconfig
/// lists them and TeX Live's XeTeX on Linux selects them like any other
/// font file (#2545: TeX Live's `Gentium-Regular.woff` beside its `.ttf`).
pub fn woff_to_sfnt(w: &[u8]) -> Option<Vec<u8>> {
    let u32w = |at: usize| u32_at(w, at);
    let u16w = |at: usize| u16_at(w, at);
    let flavor = u32w(4)?;
    let length = u64::from(u32w(8)?);
    let num_tables = u64::from(u16w(12)?);
    let reserved = u16w(14)?;
    let total = u64::from(u32w(16)?);
    let (meta_off, meta_len, meta_orig) = (
        u64::from(u32w(24)?),
        u64::from(u32w(28)?),
        u64::from(u32w(32)?),
    );
    let (priv_off, priv_len) = (u64::from(u32w(36)?), u64::from(u32w(40)?));
    let _ = reserved;
    if flavor == tag(b"wOFF") || flavor == tag(b"ttcf") {
        return None;
    }
    if length != w.len() as u64
        || num_tables == 0
        || num_tables > 0xFFF
        || 44 + num_tables * 20 >= length
        || 12 + num_tables * 16 >= total
        || total & 3 != 0
        || (meta_off == 0 && (meta_len != 0 || meta_orig != 0))
        || (meta_len != 0 && meta_orig == 0)
        || (priv_off == 0 && priv_len != 0)
    {
        return None;
    }
    struct T {
        tag: u32,
        off: u64,
        comp: u64,
        orig: u64,
        sum: u32,
        orig_off: u64,
    }
    let mut tables = Vec::new();
    let mut old_tag = 0u32;
    for n in 0..num_tables as usize {
        let at = 44 + 20 * n;
        let t = T {
            tag: u32w(at)?,
            off: u64::from(u32w(at + 4)?),
            comp: u64::from(u32w(at + 8)?),
            orig: u64::from(u32w(at + 12)?),
            sum: u32w(at + 16)?,
            orig_off: 0,
        };
        if t.tag <= old_tag {
            return None;
        }
        old_tag = t.tag;
        tables.push(t);
    }
    let mut order: Vec<usize> = (0..tables.len()).collect();
    order.sort_by_key(|&k| tables[k].off);
    let mut woff_offset = 44 + num_tables * 20;
    let mut sfnt_offset = 12 + num_tables * 16;
    for &k in &order {
        let t = &mut tables[k];
        if t.off != woff_offset
            || t.comp > length
            || t.off > length - t.comp
            || t.orig > total
            || sfnt_offset > total - t.orig
            || t.comp > t.orig
        {
            return None;
        }
        t.orig_off = sfnt_offset;
        woff_offset += (t.comp + 3) & !3;
        sfnt_offset += (t.orig + 3) & !3;
    }
    if meta_off != 0 {
        if meta_off != woff_offset || meta_off + meta_len > length {
            return None;
        }
        woff_offset += meta_len;
    }
    if priv_off != 0 {
        woff_offset = (woff_offset + 3) & !3;
        if priv_off != woff_offset || priv_off + priv_len > length {
            return None;
        }
        woff_offset += priv_len;
    }
    if sfnt_offset != total || woff_offset != length {
        return None;
    }
    let mut out = vec![0u8; total as usize];
    let n = num_tables as u16;
    let entry_selector = 15 - n.leading_zeros() as u16;
    let search_range = (1u16 << entry_selector) * 16;
    out[0..4].copy_from_slice(&flavor.to_be_bytes());
    out[4..6].copy_from_slice(&n.to_be_bytes());
    out[6..8].copy_from_slice(&search_range.to_be_bytes());
    out[8..10].copy_from_slice(&entry_selector.to_be_bytes());
    out[10..12].copy_from_slice(&(n * 16 - search_range).to_be_bytes());
    for (k, t) in tables.iter().enumerate() {
        let at = 12 + 16 * k;
        out[at..at + 4].copy_from_slice(&t.tag.to_be_bytes());
        out[at + 4..at + 8].copy_from_slice(&t.sum.to_be_bytes());
        out[at + 8..at + 12].copy_from_slice(&(t.orig_off as u32).to_be_bytes());
        out[at + 12..at + 16].copy_from_slice(&(t.orig as u32).to_be_bytes());
        let src = &w[t.off as usize..(t.off + t.comp) as usize];
        let dst = t.orig_off as usize..(t.orig_off + t.orig) as usize;
        if t.comp == t.orig {
            out[dst].copy_from_slice(src);
        } else {
            let data = flashtex_engine::bundle::gz::gunzip(src, t.orig as usize).ok()?;
            if data.len() as u64 != t.orig {
                return None;
            }
            out[dst].copy_from_slice(&data);
        }
    }
    Some(out)
}

pub(crate) fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*b.get(at)?, *b.get(at + 1)?]))
}

pub(crate) fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes([
        *b.get(at)?,
        *b.get(at + 1)?,
        *b.get(at + 2)?,
        *b.get(at + 3)?,
    ]))
}

const fn tag(t: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*t)
}

/// The number of faces in a font file: a `ttcf` collection's count, 1 for
/// a single sfnt, `None` for anything else (Type 1, a damaged file).
pub fn face_count(src: &dyn Bytes) -> Option<u32> {
    let head = src.read(0, 12)?;
    match u32_at(&head, 0)? {
        t if t == tag(b"ttcf") => u32_at(&head, 8),
        0x0001_0000 | 0x0002_0000 => Some(1),
        t if t == tag(b"OTTO") || t == tag(b"true") || t == tag(b"typ1") => Some(1),
        _ => None,
    }
}

/// One table directory entry that survived FreeType's checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Table {
    pub tag: u32,
    pub offset: u64,
    pub length: u64,
}

/// One face of an sfnt file: its validated table directory.
pub struct Face<'a> {
    pub src: &'a dyn Bytes,
    tables: Vec<Table>,
}

impl<'a> Face<'a> {
    /// `FT_Open_Face(path, index)`'s sfnt part: the face `index` of a
    /// collection (0 for a single font), with the table directory as
    /// `tt_face_load_font_dir` keeps it: an entry starting past the end of
    /// the file or running past it is dropped (`hmtx`/`vmtx` are cut to fit
    /// instead), and of two entries with one tag the first wins.
    ///
    /// `index` may carry a variable font's named instance in its upper 16
    /// bits (`(instance << 16) | face`, fontconfig's and FreeType's face
    /// index): the instance's tables are the face's own.
    pub fn open(src: &'a dyn Bytes, index: u32) -> Option<Face<'a>> {
        let index = index & 0xFFFF;
        let head = src.read(0, 12)?;
        let mut dir = 0u64;
        if u32_at(&head, 0)? == tag(b"ttcf") {
            let count = u32_at(&head, 8)?;
            if index >= count {
                return None;
            }
            dir = u64::from(u32_at(&src.read(12 + 4 * u64::from(index), 4)?, 0)?);
        } else if index != 0 {
            return None;
        }
        let header = src.read(dir, 12)?;
        match u32_at(&header, 0)? {
            0x0001_0000 | 0x0002_0000 => {}
            t if t == tag(b"OTTO") || t == tag(b"true") || t == tag(b"typ1") => {}
            _ => return None,
        }
        let n = usize::from(u16_at(&header, 4)?);
        let records = src.read(dir + 12, 16 * n)?;
        let size = src.size();
        let mut tables: Vec<Table> = Vec::with_capacity(n);
        for r in records.chunks(16) {
            let t = u32_at(r, 0)?;
            let offset = u64::from(u32_at(r, 8)?);
            let mut length = u64::from(u32_at(r, 12)?);
            if offset > size {
                continue;
            } else if length > size - offset {
                if t == tag(b"hmtx") || t == tag(b"vmtx") {
                    length = (size - offset) & !3;
                } else {
                    continue;
                }
            }
            if tables.iter().any(|e| e.tag == t) {
                continue;
            }
            tables.push(Table {
                tag: t,
                offset,
                length,
            });
        }
        Some(Face { src, tables })
    }

    /// `tt_face_lookup_table`: a zero-length table counts as missing.
    pub fn table(&self, t: &[u8; 4]) -> Option<Table> {
        let t = tag(t);
        self.tables
            .iter()
            .find(|e| e.tag == t && e.length != 0)
            .copied()
    }

    /// The whole of a table (for the small ones: `head`, `OS/2`, `post`).
    pub fn table_data(&self, t: &[u8; 4]) -> Option<Vec<u8>> {
        let e = self.table(t)?;
        self.src.read(e.offset, usize::try_from(e.length).ok()?)
    }

    /// `tt_face_load_name` then `FT_Get_Sfnt_Name` for every index: the
    /// records FreeType keeps, in table order, with their strings. A record
    /// is dropped when its string is empty or outside the storage area, or
    /// (format 1) when its language tag is invalid.
    pub fn name_records(&self) -> Vec<NameRecord> {
        let Some(e) = self.table(b"name") else {
            return Vec::new();
        };
        let Some(hdr) = self.src.read(e.offset, 6) else {
            return Vec::new();
        };
        let format = u16_at(&hdr, 0).unwrap_or(0);
        let count = u64::from(u16_at(&hdr, 2).unwrap_or(0));
        let storage_offset = u64::from(u16_at(&hdr, 4).unwrap_or(0));
        let mut storage_start = e.offset + 6 + 12 * count;
        let storage_limit = e.offset + e.length;
        if storage_start > storage_limit {
            return Vec::new();
        }
        let Some(recs) = self.src.read(e.offset + 6, 12 * count as usize) else {
            return Vec::new();
        };
        // Format 1's language-tag records follow the name records.
        let mut lang_tags: Vec<u16> = Vec::new();
        if format == 1 {
            let Some(n) = self.src.read(storage_start, 2).and_then(|b| u16_at(&b, 0)) else {
                return Vec::new();
            };
            let Some(lt) = self.src.read(storage_start + 2, 4 * usize::from(n)) else {
                return Vec::new();
            };
            lang_tags = lt.chunks(4).map(|c| u16_at(c, 0).unwrap_or(0)).collect();
            storage_start += 2 + 4 * u64::from(n);
        }
        let mut out = Vec::new();
        for r in recs.chunks(12) {
            let (
                Some(platform),
                Some(encoding),
                Some(language),
                Some(name_id),
                Some(len),
                Some(off),
            ) = (
                u16_at(r, 0),
                u16_at(r, 2),
                u16_at(r, 4),
                u16_at(r, 6),
                u16_at(r, 8),
                u16_at(r, 10),
            )
            else {
                continue;
            };
            if len == 0 {
                continue;
            }
            let start = u64::from(off) + e.offset + storage_offset;
            if start < storage_start || start + u64::from(len) > storage_limit {
                continue;
            }
            if format == 1 && language >= 0x8000 {
                match lang_tags.get(usize::from(language - 0x8000)) {
                    Some(&l) if l != 0 => {}
                    _ => continue,
                }
            }
            let Some(bytes) = self.src.read(start, usize::from(len)) else {
                continue;
            };
            out.push(NameRecord {
                platform,
                encoding,
                language,
                name_id,
                bytes,
            });
        }
        out
    }

    /// `head.macStyle`, as `TT_Header.Mac_Style`. FreeType refuses a face
    /// without a 54-byte `head` (`tt_face_load_head`), so does this.
    pub fn mac_style(&self) -> Option<u16> {
        let e = self.table(b"head")?;
        let head = self.src.read(e.offset, 54)?;
        u16_at(&head, 44)
    }

    /// `FT_Get_Sfnt_Table(face, ft_sfnt_os2)`: `(usWeightClass,
    /// usWidthClass, fsSelection)`, or `None` where FreeType sets the
    /// table's version to 0xFFFF (missing, or its fields could not be read:
    /// `tt_face_load_os2` reads 78 bytes, 8 more from version 1, 10 more
    /// from version 2 and 4 more from version 5, from the file -- not
    /// bounded by the table's own length).
    pub fn os2(&self) -> Option<(u16, u16, u16)> {
        let e = self.table(b"OS/2")?;
        let base = self.src.read(e.offset, 78)?;
        let version = u16_at(&base, 0)?;
        let need = match version {
            0 => 78,
            1 => 86,
            2..=4 => 96,
            _ => 100,
        };
        if need > 78 {
            self.src.read(e.offset, need)?;
        }
        Some((u16_at(&base, 4)?, u16_at(&base, 6)?, u16_at(&base, 62)?))
    }

    /// `TT_Postscript.italicAngle` (16.16): FreeType's `face->postscript`
    /// is always returned, zero when `post` is missing or shorter than its
    /// 32-byte header.
    pub fn italic_angle(&self) -> i32 {
        self.table(b"post")
            .and_then(|e| self.src.read(e.offset, 32))
            .and_then(|b| u32_at(&b, 4))
            .map_or(0, |v| v as i32)
    }

    /// `hb_ot_layout_get_size_params` (HarfBuzz 12.3.2, hb-ot-layout.cc)
    /// on the face's GPOS as HarfBuzz's sanitizer leaves it.
    pub fn size_params(&self) -> Option<SizeParams> {
        let e = self.table(b"GPOS")?;
        size_params(self.src, e.offset, e.length)
    }

    /// The variation data FreeType 2.14.1 gives fontconfig for this face:
    /// `None` unless `sfnt_init_face` accepts the `fvar` table (version
    /// 1.0, 20-byte axes, instance records of `4 + 4 * axes` or `6 + 4 *
    /// axes` bytes, all within the table) and the face is not a CFF font
    /// without `glyf` and `CFF2` (FreeType does not vary those). The named
    /// instances are `FT_Get_MM_Var`'s: the table's, then the default
    /// instance FreeType synthesizes when none of them has the default
    /// coordinates (`face->style_flags >> 16` counts it too).
    pub fn fvar(&self) -> Option<Fvar> {
        let e = self.table(b"fvar")?;
        let len = e.length;
        if len < 20 {
            return None;
        }
        let h = self.src.read(e.offset, 16)?;
        let version = u32_at(&h, 0)?;
        let offset = u64::from(u16_at(&h, 4)?);
        let num_axes = u64::from(u16_at(&h, 8)?);
        let axis_size = u64::from(u16_at(&h, 10)?);
        let num_instances = u64::from(u16_at(&h, 12)?);
        let instance_size = u64::from(u16_at(&h, 14)?);
        if version != 0x0001_0000
            || axis_size != 20
            || num_axes == 0
            || num_axes > 0x3FFE
            || !(instance_size == 4 + 4 * num_axes || instance_size == 6 + 4 * num_axes)
            || num_instances > 0x7EFF
            || offset + axis_size * num_axes + instance_size * num_instances > len
        {
            return None;
        }
        if self.table(b"glyf").is_none()
            && self.table(b"CFF2").is_none()
            && self.table(b"CFF ").is_some()
        {
            return None;
        }
        let base = e.offset + offset;
        let mut axes = Vec::new();
        for i in 0..num_axes {
            let a = self.src.read(base + 20 * i, 20)?;
            let (min, def, max) = (
                u32_at(&a, 4)? as i32,
                u32_at(&a, 8)? as i32,
                u32_at(&a, 12)? as i32,
            );
            // TT_Get_MM_Var: an axis whose default is out of its range is
            // pinned to the default.
            let (min, max) = if min > def || def > max {
                (def, def)
            } else {
                (min, max)
            };
            axes.push(VarAxis {
                tag: u32_at(&a, 0)?,
                min,
                def,
                max,
            });
        }
        let use_ps = instance_size == 6 + 4 * num_axes;
        let mut instances = Vec::new();
        let ibase = base + 20 * num_axes;
        for i in 0..num_instances {
            let r = self
                .src
                .read(ibase + instance_size * i, instance_size as usize)?;
            let coords: Vec<i32> = (0..num_axes as usize)
                .map(|j| u32_at(&r, 4 + 4 * j).map(|v| v as i32))
                .collect::<Option<_>>()?;
            instances.push(NamedInstance {
                strid: u16_at(&r, 0)?,
                psid: if use_ps {
                    u16_at(&r, 4 + 4 * num_axes as usize)?
                } else {
                    0xFFFF
                },
                coords,
            });
        }
        // sfnt_init_face compares the raw bytes with the axes' defaults.
        let defaults: Vec<i32> = (0..num_axes)
            .map(|i| {
                self.src
                    .read(base + 20 * i + 8, 4)
                    .and_then(|b| u32_at(&b, 0))
                    .map_or(0, |v| v as i32)
            })
            .collect();
        if !instances.iter().any(|n| n.coords == defaults) {
            instances.push(NamedInstance {
                strid: 0xFFFF,
                psid: 0xFFFF,
                coords: axes.iter().map(|a| a.def).collect(),
            });
        }
        Some(Fvar { axes, instances })
    }

    /// `FT_Get_Postscript_Name` for a (non-variation) sfnt face:
    /// `sfnt_get_ps_name`.
    pub fn postscript_name(&self, records: &[NameRecord]) -> Option<String> {
        postscript_name(records)
    }
}

/// One variation axis as `FT_Get_MM_Var` reports it (16.16 values).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VarAxis {
    pub tag: u32,
    pub min: i32,
    pub def: i32,
    pub max: i32,
}

/// One named instance as `FT_Get_MM_Var` reports it: its subfamily and
/// PostScript name ids (0xFFFF: none) and design coordinates (16.16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedInstance {
    pub strid: u16,
    pub psid: u16,
    pub coords: Vec<i32>,
}

/// A face's variation axes and named instances ([`Face::fvar`]). Named
/// instance `i` (from 1) is face index `(i << 16) | face`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fvar {
    pub axes: Vec<VarAxis>,
    pub instances: Vec<NamedInstance>,
}

impl Fvar {
    /// The named instances fontconfig lists as faces of their own
    /// (`FcFreeTypeQueryAll`): every one but those at the default
    /// coordinates, with its number (from 1).
    pub fn listed_instances(&self) -> impl Iterator<Item = (u32, &NamedInstance)> {
        self.instances
            .iter()
            .enumerate()
            .filter(|(_, n)| n.coords.iter().zip(&self.axes).any(|(c, a)| *c != a.def))
            .map(|(i, n)| (i as u32 + 1, n))
    }
}

/// FreeType's `tt_face_get_name` (sfobjs.c): the string of name id
/// `nameid` FreeType picks (a Windows Unicode, symbol or UCS-4 record,
/// English preferred, unless only an English Apple record competes with a
/// non-English Windows one; else the Apple English or Roman record; else a
/// Unicode-platform one), converted to ASCII as FreeType converts it (a
/// character outside 32..=127 becomes `?`; a NUL ends it).
pub fn tt_face_get_name(records: &[NameRecord], nameid: u16) -> Option<String> {
    let (mut apple_roman, mut apple_english, mut win, mut unicode) = (None, None, None, None);
    let mut is_english = false;
    for (n, r) in records.iter().enumerate() {
        if r.name_id != nameid || r.bytes.is_empty() {
            continue;
        }
        match r.platform {
            0 | 2 => unicode = Some(n),
            1 => {
                if r.language == 0 {
                    apple_english = Some(n);
                } else if r.encoding == 0 {
                    apple_roman = Some(n);
                }
            }
            3 if (win.is_none() || r.language & 0x3FF == 0x009)
                && matches!(r.encoding, 0 | 1 | 10) =>
            {
                is_english = r.language & 0x3FF == 0x009;
                win = Some(n);
            }
            _ => {}
        }
    }
    let apple = apple_english.or(apple_roman);
    let utf16 = |r: &NameRecord| -> String {
        let mut s = String::new();
        for p in r.bytes.as_chunks::<2>().0 {
            let code = u16::from_be_bytes(*p);
            if code == 0 {
                break;
            }
            s.push(if (32..=127).contains(&code) {
                code as u8 as char
            } else {
                '?'
            });
        }
        s
    };
    let other = |r: &NameRecord| -> String {
        let mut s = String::new();
        for &c in &r.bytes {
            if c == 0 {
                break;
            }
            s.push(if (32..=127).contains(&c) {
                c as char
            } else {
                '?'
            });
        }
        s
    };
    if let (Some(w), false) = (win, apple.is_some() && !is_english) {
        let r = &records[w];
        // Windows symbol, Unicode BMP and UCS-4 records are all UTF-16BE.
        return Some(utf16(r));
    }
    if let Some(a) = apple {
        return Some(other(&records[a]));
    }
    if let Some(u) = unicode {
        return Some(utf16(&records[u]));
    }
    None
}

/// sfdriver.c's `sfnt_is_alphanumeric`.
fn sfnt_is_alphanumeric(c: u8) -> bool {
    c.is_ascii_alphanumeric()
}

/// sfdriver.c's `sfnt_get_name_id` then `get_win_string` /
/// `get_apple_string` with a character filter: the Windows record of
/// `id` (platform 3, encoding 0 or 1; US English preferred, else the
/// first) before the Macintosh Roman one (language 0 preferred), keeping
/// only the characters `keep` allows; a string left empty counts as absent.
fn sfnt_name_filtered(records: &[NameRecord], id: u16, keep: fn(u8) -> bool) -> Option<String> {
    let (mut win, mut apple) = (None, None);
    for (n, r) in records.iter().enumerate() {
        if r.name_id == id && !r.bytes.is_empty() {
            if r.platform == 3
                && (r.encoding == 1 || r.encoding == 0)
                && (r.language == 0x409 || win.is_none())
            {
                win = Some(n);
            }
            if r.platform == 1 && r.encoding == 0 && (r.language == 0 || apple.is_none()) {
                apple = Some(n);
            }
        }
    }
    let win_string = |r: &NameRecord| {
        let s: String = r
            .bytes
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|p| p[0] == 0 && keep(p[1]))
            .map(|p| p[1] as char)
            .collect();
        (!s.is_empty()).then_some(s)
    };
    let apple_string = |r: &NameRecord| {
        let s: String = r
            .bytes
            .iter()
            .filter(|&&c| keep(c))
            .map(|&c| c as char)
            .collect();
        (!s.is_empty()).then_some(s)
    };
    win.and_then(|n| win_string(&records[n]))
        .or_else(|| apple.and_then(|n| apple_string(&records[n])))
}

/// `FT_Get_Postscript_Name` of named instance `instance` (from 1) of a
/// face with these records and `fvar`: sfdriver.c's
/// `sfnt_get_var_ps_name` for a named instance. The prefix is name id 25,
/// else 16, else 1 (alphanumerics only, at most 91 characters); the name
/// is the instance's `postScriptNameID` string when it has one (6 or
/// 256..32767) that FreeType finds, else the prefix, `-` and the
/// alphanumerics of its subfamily name. `None` where FreeType gives no
/// name, and for a name over 127 bytes (FreeType then hashes it with
/// MurmurHash3, not modelled).
pub fn instance_postscript_name(
    records: &[NameRecord],
    fvar: &Fvar,
    instance: u32,
) -> Option<String> {
    let mut prefix = sfnt_name_filtered(records, 25, sfnt_is_alphanumeric)
        .or_else(|| sfnt_name_filtered(records, 16, sfnt_is_alphanumeric))
        .or_else(|| sfnt_name_filtered(records, 1, sfnt_is_alphanumeric))?;
    prefix.truncate(127 - (1 + 32 + 3));
    let ns = fvar.instances.get(instance.checked_sub(1)? as usize)?;
    let name = if ns.psid == 6 || (256..32768).contains(&ns.psid) {
        tt_face_get_name(records, ns.psid)
    } else {
        None
    };
    let name = match name {
        Some(n) => n,
        None => {
            // `construct_instance_name` (no subfamily name) is not
            // modelled.
            let sub = tt_face_get_name(records, ns.strid)?;
            let mut n = prefix;
            n.push('-');
            n.extend(sub.chars().filter(char::is_ascii_alphanumeric));
            n
        }
    };
    (name.len() < 127).then_some(name)
}

/// One `name` record and its raw string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameRecord {
    pub platform: u16,
    pub encoding: u16,
    pub language: u16,
    pub name_id: u16,
    pub bytes: Vec<u8>,
}

/// sfdriver.c's `sfnt_ps_map`: the ASCII characters allowed in a
/// PostScript name (bit `c & 7` of byte `c >> 3`).
const SFNT_PS_MAP: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0xDE, 0x7C, 0xFF, 0xAF, 0xFF, 0xFF, 0xFF, 0xD7, 0xFF, 0xFF, 0xFF, 0x57,
];

/// sfdriver.c's `sfnt_is_postscript`.
fn sfnt_is_postscript(c: u8) -> bool {
    c < 0x80 && SFNT_PS_MAP[usize::from(c >> 3)] & (1 << (c & 7)) != 0
}

/// sfdriver.c's `sfnt_get_ps_name` (no variation instance): name id 6,
/// the Windows record (platform 3, encoding 0 or 1; US English preferred,
/// else the first) before the Macintosh Roman one (language 0 preferred),
/// keeping only the characters `sfnt_is_postscript` allows; a string left
/// empty counts as absent (`get_win_string`, `get_apple_string`).
pub fn postscript_name(records: &[NameRecord]) -> Option<String> {
    let (mut win, mut apple) = (None, None);
    for (n, r) in records.iter().enumerate() {
        if r.name_id == 6 && !r.bytes.is_empty() {
            if r.platform == 3
                && (r.encoding == 1 || r.encoding == 0)
                && (r.language == 0x409 || win.is_none())
            {
                win = Some(n);
            }
            if r.platform == 1 && r.encoding == 0 && (r.language == 0 || apple.is_none()) {
                apple = Some(n);
            }
        }
    }
    let win_string = |r: &NameRecord| {
        let s: String = r
            .bytes
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|p| p[0] == 0 && sfnt_is_postscript(p[1]))
            .map(|p| p[1] as char)
            .collect();
        (!s.is_empty()).then_some(s)
    };
    let apple_string = |r: &NameRecord| {
        let s: String = r
            .bytes
            .iter()
            .filter(|&&c| sfnt_is_postscript(c))
            .map(|&c| c as char)
            .collect();
        (!s.is_empty()).then_some(s)
    };
    win.and_then(|n| win_string(&records[n]))
        .or_else(|| apple.and_then(|n| apple_string(&records[n])))
}

/// ICU's `macintosh` converter (Apple's Mac OS Roman, `macos-0_2-10.2`)
/// for bytes 0x80..=0xFF.
const MAC_ROMAN_HIGH: [u16; 128] = [
    0x00C4, 0x00C5, 0x00C7, 0x00C9, 0x00D1, 0x00D6, 0x00DC, 0x00E1, 0x00E0, 0x00E2, 0x00E4, 0x00E3,
    0x00E5, 0x00E7, 0x00E9, 0x00E8, 0x00EA, 0x00EB, 0x00ED, 0x00EC, 0x00EE, 0x00EF, 0x00F1, 0x00F3,
    0x00F2, 0x00F4, 0x00F6, 0x00F5, 0x00FA, 0x00F9, 0x00FB, 0x00FC, 0x2020, 0x00B0, 0x00A2, 0x00A3,
    0x00A7, 0x2022, 0x00B6, 0x00DF, 0x00AE, 0x00A9, 0x2122, 0x00B4, 0x00A8, 0x2260, 0x00C6, 0x00D8,
    0x221E, 0x00B1, 0x2264, 0x2265, 0x00A5, 0x00B5, 0x2202, 0x2211, 0x220F, 0x03C0, 0x222B, 0x00AA,
    0x00BA, 0x03A9, 0x00E6, 0x00F8, 0x00BF, 0x00A1, 0x00AC, 0x221A, 0x0192, 0x2248, 0x2206, 0x00AB,
    0x00BB, 0x2026, 0x00A0, 0x00C0, 0x00C3, 0x00D5, 0x0152, 0x0153, 0x2013, 0x2014, 0x201C, 0x201D,
    0x2018, 0x2019, 0x00F7, 0x25CA, 0x00FF, 0x0178, 0x2044, 0x20AC, 0x2039, 0x203A, 0xFB01, 0xFB02,
    0x2021, 0x00B7, 0x201A, 0x201E, 0x2030, 0x00C2, 0x00CA, 0x00C1, 0x00CB, 0x00C8, 0x00CD, 0x00CE,
    0x00CF, 0x00CC, 0x00D3, 0x00D4, 0xF8FF, 0x00D2, 0x00DA, 0x00DB, 0x00D9, 0x0131, 0x02C6, 0x02DC,
    0x00AF, 0x02D8, 0x02D9, 0x02DA, 0x00B8, 0x02DD, 0x02DB, 0x02C7,
];

/// `convertToUtf8(macRomanConv, ...)` as a `std::string`: the string ends
/// at its first NUL, as the C string it is copied from does.
pub fn decode_mac_roman(bytes: &[u8]) -> String {
    let s: String = bytes
        .iter()
        .map(|&b| {
            if b < 0x80 {
                b as char
            } else {
                char::from_u32(u32::from(MAC_ROMAN_HIGH[usize::from(b - 0x80)]))
                    .unwrap_or('\u{FFFD}')
            }
        })
        .collect();
    cut_at_nul(s)
}

/// `convertToUtf8(utf16beConv, ...)`: UTF-16BE, a lone surrogate or a
/// trailing odd byte becoming U+FFFD (ICU's substitution), cut at the
/// first NUL.
pub fn decode_utf16be(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_be_bytes(c))
        .collect();
    let mut s = String::from_utf16_lossy(&units);
    if bytes.len() % 2 == 1 {
        s.push('\u{FFFD}');
    }
    cut_at_nul(s)
}

fn cut_at_nul(mut s: String) -> String {
    if let Some(k) = s.find('\0') {
        s.truncate(k);
    }
    s
}

/// The `size` feature's parameters (OpenType `FeatureParamsSize`), in
/// decipoints as stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeParams {
    pub design_size: u16,
    pub subfamily_id: u16,
    pub subfamily_name_id: u16,
    pub range_start: u16,
    pub range_end: u16,
}

/// `hb_ot_layout_get_size_params` over the GPOS table at `off` (`len`
/// bytes) of `src`, with what HarfBuzz's sanitizer does to the structures
/// it walks on the way:
///
/// * only a version 1.x GPOS has features (`GSUBGPOS::get_feature_list`);
/// * a FeatureList whose record array runs past the table is neutered
///   (offset set to 0: no features); a Feature table that does not fit,
///   or whose lookup-index array does not, likewise (a Null feature);
/// * a `size` FeatureParams that does not fit or fails
///   `FeatureParamsSize::sanitize` is neutered (a Null params, design size
///   0, so the search goes on to the next `size` feature).
///
/// The first `size` feature with a non-zero design size wins. Not modelled
/// (a belief: none occurs in a font that loads): damage elsewhere in GPOS
/// that makes HarfBuzz drop the whole table (more than 32 neuterings, a
/// broken ScriptList or LookupList that cannot be neutered).
pub fn size_params(src: &dyn Bytes, off: u64, len: u64) -> Option<SizeParams> {
    let rd = |at: u64, n: usize| -> Option<Vec<u8>> {
        if at.checked_add(n as u64)? > len {
            return None;
        }
        src.read(off + at, n)
    };
    let header = rd(0, 10)?;
    if u16_at(&header, 0)? != 1 {
        return None;
    }
    let list = u64::from(u16_at(&header, 6)?);
    if list == 0 {
        return None;
    }
    let count = usize::from(u16_at(&rd(list, 2)?, 0)?);
    let records = rd(list + 2, 6 * count)?;
    for r in records.chunks(6) {
        if r[0..4] != *b"size" {
            continue;
        }
        let feature = u16_at(r, 4)?;
        if feature == 0 {
            continue;
        }
        let feature = list + u64::from(feature);
        let Some(fh) = rd(feature, 4) else { continue };
        let lookups = u64::from(u16_at(&fh, 2)?);
        if rd(feature + 4, 2 * lookups as usize).is_none() {
            continue;
        }
        let params = u16_at(&fh, 0)?;
        if params == 0 {
            continue;
        }
        let Some(p) = rd(feature + u64::from(params), 10) else {
            continue;
        };
        let sp = SizeParams {
            design_size: u16_at(&p, 0)?,
            subfamily_id: u16_at(&p, 2)?,
            subfamily_name_id: u16_at(&p, 4)?,
            range_start: u16_at(&p, 6)?,
            range_end: u16_at(&p, 8)?,
        };
        if !feature_params_size_sane(&sp) {
            continue;
        }
        if sp.design_size != 0 {
            return Some(sp);
        }
    }
    None
}

/// `FeatureParamsSize::sanitize` (hb-ot-layout-common.hh): a design size,
/// and either no range at all or a range around it with a menu name id in
/// 256..=32767.
fn feature_params_size_sane(p: &SizeParams) -> bool {
    if p.design_size == 0 {
        false
    } else if p.subfamily_id == 0
        && p.subfamily_name_id == 0
        && p.range_start == 0
        && p.range_end == 0
    {
        true
    } else {
        !(p.design_size < p.range_start
            || p.design_size > p.range_end
            || p.subfamily_name_id < 256
            || p.subfamily_name_id > 32767)
    }
}
