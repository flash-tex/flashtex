//! A TrueType file as a simple (one-byte) font, the way xdvipdfmx writes a
//! TFM font whose map entry names a `.ttf` (`truetype.c`, `tt_glyf.c`,
//! `tt_cmap.c`, `tt_post.c` and `sfnt.c` of TeX Live 2026's
//! `texk/dvipdfm-x`, GPL-2.0-or-later).
//!
//! The glyphs the document uses are renumbered in the order their codes
//! first use them (`.notdef` stays 0, components of composite glyphs take
//! the lowest free ids after), the file is cut down to the tables in
//! `required_table[]`, and its `cmap` is replaced by one mapping each code
//! to its new glyph id: a (1,0) format 6 subtable and a (3,0) format 4 one
//! at `0xF000 + code`. A glyph is found by its name from the map's `.enc`
//! file (`do_custom_encoding`: the `post` table, then the font's Unicode
//! `cmap` through the glyph list), or, without an `.enc` file, by the code
//! in the font's Mac Roman `cmap` (`do_builtin_encoding`).
//!
//! Not ported: OpenType layout. xdvipdfmx asks the font's `GSUB` for a
//! glyph name's suffix (`a.sc`, `one.oldstyle`) and for ligatures named
//! `f_f_i` that neither `post` nor `cmap` finds; here the suffix is
//! dropped (xdvipdfmx's own fallback when the font has no such feature)
//! and such a ligature is not found.

use super::agl::{self, Agl};

fn rd16(d: &[u8], o: usize) -> Option<u16> {
    d.get(o..o + 2).map(|s| u16::from_be_bytes([s[0], s[1]]))
}

fn rd32(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4)
        .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

/// One table directory entry (`struct sfnt_table`): `data` is the file's
/// bytes until `sfnt_set_table` replaces them.
struct Table {
    tag: [u8; 4],
    check_sum: u32,
    data: Vec<u8>,
    required: bool,
}

/// `sfnt_read_table_directory` of face `index` (a `.ttc`'s `index`th
/// font, `ttc_read_offset`).
struct Sfnt {
    version: u32,
    tables: Vec<Table>,
}

impl Sfnt {
    fn read(data: &[u8], index: u32) -> Option<Sfnt> {
        let dir = match rd32(data, 0)? {
            0x7474_6366 => rd32(data, 12 + 4 * index as usize)? as usize,
            0x0001_0000 | 0x7472_7565 => 0,
            _ => return None, // OpenType (CFF) or not a font: not TrueType
        };
        let version = rd32(data, dir)?;
        let n = rd16(data, dir + 4)? as usize;
        let mut tables = Vec::with_capacity(n);
        for i in 0..n {
            let r = dir + 12 + 16 * i;
            let tag: [u8; 4] = data.get(r..r + 4)?.try_into().ok()?;
            let off = rd32(data, r + 8)? as usize;
            let len = rd32(data, r + 12)? as usize;
            tables.push(Table {
                tag,
                check_sum: rd32(data, r + 4)?,
                data: data.get(off..off.checked_add(len)?)?.to_vec(),
                required: false,
            });
        }
        Some(Sfnt { version, tables })
    }

    fn get(&self, tag: &[u8; 4]) -> Option<&[u8]> {
        self.tables
            .iter()
            .find(|t| &t.tag == tag)
            .map(|t| &t.data[..])
    }

    /// `sfnt_set_table`.
    fn set(&mut self, tag: &[u8; 4], data: Vec<u8>) {
        let check_sum = calc_checksum(&data);
        match self.tables.iter_mut().find(|t| &t.tag == tag) {
            Some(t) => {
                t.check_sum = check_sum;
                t.data = data;
            }
            None => self.tables.push(Table {
                tag: *tag,
                check_sum,
                data,
                required: false,
            }),
        }
    }

    /// `sfnt_create_FontFile_stream`: the kept tables in directory order,
    /// each at a four-byte boundary; with `Length1`, the bytes up to the
    /// end of the last table.
    fn font_file(&self) -> Vec<u8> {
        let kept: Vec<&Table> = self.tables.iter().filter(|t| t.required).collect();
        let n = kept.len() as u32;
        let sr = max2floor(n) * 16;
        let mut out = Vec::new();
        out.extend_from_slice(&self.version.to_be_bytes());
        out.extend_from_slice(&(n as u16).to_be_bytes());
        out.extend_from_slice(&(sr as u16).to_be_bytes());
        out.extend_from_slice(&(log2floor(n) as u16).to_be_bytes());
        out.extend_from_slice(&((n * 16).wrapping_sub(sr) as u16).to_be_bytes());
        let mut offset = 12 + 16 * kept.len();
        for t in &kept {
            offset = offset.next_multiple_of(4);
            out.extend_from_slice(&t.tag);
            out.extend_from_slice(&t.check_sum.to_be_bytes());
            out.extend_from_slice(&(offset as u32).to_be_bytes());
            out.extend_from_slice(&(t.data.len() as u32).to_be_bytes());
            offset += t.data.len();
        }
        for t in &kept {
            out.resize(out.len().next_multiple_of(4), 0);
            out.extend_from_slice(&t.data);
        }
        out
    }
}

fn max2floor(mut n: u32) -> u32 {
    let mut v = 1;
    while n > 1 {
        n /= 2;
        v *= 2;
    }
    v
}

fn log2floor(mut n: u32) -> u32 {
    let mut v = 0;
    while n > 1 {
        n /= 2;
        v += 1;
    }
    v
}

/// `sfnt_calc_checksum`.
fn calc_checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    for (i, &b) in data.iter().enumerate() {
        sum = sum.wrapping_add((b as u32) << (8 * (3 - (i & 3))));
    }
    sum
}

/// A `cmap` subtable as `tt_cmap_read` reads it, for `tt_cmap_lookup`.
struct Cmap<'a> {
    format: u16,
    t: &'a [u8],
}

impl<'a> Cmap<'a> {
    /// `tt_cmap_read(sfont, platform, encoding)`.
    fn read(cmap: &'a [u8], platform: u16, encoding: u16) -> Option<Cmap<'a>> {
        let n = rd16(cmap, 2)? as usize;
        for i in 0..n {
            let r = 4 + 8 * i;
            if rd16(cmap, r)? == platform && rd16(cmap, r + 2)? == encoding {
                let t = cmap.get(rd32(cmap, r + 4)? as usize..)?;
                let format = rd16(t, 0)?;
                return matches!(format, 0 | 2 | 4 | 6 | 12).then_some(Cmap { format, t });
            }
        }
        None
    }

    /// `tt_cmap_lookup`: the glyph of `cc`, 0 for none.
    fn lookup(&self, cc: u32) -> u16 {
        if cc > 0xffff && self.format < 12 {
            return 0;
        }
        let t = self.t;
        let g = |o: usize| rd16(t, o).unwrap_or(0);
        match self.format {
            0 => {
                if cc > 255 {
                    0
                } else {
                    t.get(6 + cc as usize).copied().unwrap_or(0) as u16
                }
            }
            2 => {
                // lookup_cmap2: high byte through subHeaderKeys
                let (hi, lo) = ((cc >> 8) & 0xff, cc & 0xff);
                let key = |b: u32| g(6 + 2 * b as usize) / 8;
                let (i, c) = if key(hi) == 0 {
                    (0, cc & 0xff)
                } else {
                    (key(hi), lo)
                };
                if i == 0 && hi != 0 {
                    return 0;
                }
                let sh = 6 + 512 + 8 * i as usize;
                let (first, count) = (g(sh) as u32, g(sh + 2) as u32);
                let (delta, range) = (g(sh + 4), g(sh + 6) as usize);
                if c < first || c >= first + count {
                    return 0;
                }
                let gid = g(sh + 6 + range + 2 * (c - first) as usize);
                if gid == 0 {
                    0
                } else {
                    gid.wrapping_add(delta)
                }
            }
            4 => {
                let seg = g(6) as usize / 2;
                let end = 14;
                let start = end + 2 * seg + 2;
                let delta = start + 2 * seg;
                let range = delta + 2 * seg;
                let gia = range + 2 * seg;
                let cc = cc as u16;
                let mut i = seg;
                while i > 0 {
                    i -= 1;
                    if cc > g(end + 2 * i) {
                        break;
                    }
                    if cc >= g(start + 2 * i) {
                        let ro = g(range + 2 * i);
                        if ro == 0 {
                            return cc.wrapping_add(g(delta + 2 * i));
                        } else if cc == 0xffff && ro == 0xffff {
                            return 0;
                        }
                        let j = (ro as usize).wrapping_sub((seg - i) * 2) as u16;
                        let j = (cc - g(start + 2 * i)).wrapping_add(j / 2);
                        let gid = g(gia + 2 * j as usize);
                        return if gid == 0 {
                            0
                        } else {
                            gid.wrapping_add(g(delta + 2 * i))
                        };
                    }
                }
                0
            }
            6 => {
                let idx = (cc as u16).wrapping_sub(g(6));
                if idx < g(8) {
                    g(10 + 2 * idx as usize)
                } else {
                    0
                }
            }
            _ => {
                let n = rd32(t, 12).unwrap_or(0) as usize;
                let grp = |i: usize, k: usize| rd32(t, 16 + 12 * i + 4 * k).unwrap_or(0);
                let mut i = n;
                while i > 0 {
                    i -= 1;
                    if cc > grp(i, 1) {
                        break;
                    }
                    if cc >= grp(i, 0) {
                        return (cc - grp(i, 0)).wrapping_add(grp(i, 2)) as u16;
                    }
                }
                0
            }
        }
    }
}

/// `struct glyph_mapper`: the `post` table's names and the Unicode `cmap`.
struct Mapper<'a> {
    post: Vec<Option<Vec<u8>>>,
    unicode: Option<Cmap<'a>>,
    agl: &'a Agl,
}

impl Mapper<'_> {
    /// `findposttable`.
    fn post(&self, name: &[u8]) -> Option<u16> {
        let gid = self
            .post
            .iter()
            .position(|n| n.as_deref() == Some(name))
            .unwrap_or(0) as u16;
        (gid != 0).then_some(gid)
    }

    /// `findcomposite`: the `post` table, else a ligature of the
    /// components in `GSUB` (not ported: not found).
    fn composite(&self, name: &[u8]) -> Option<u16> {
        self.post(name)
    }

    /// `findparanoiac`: the glyph list's entries for `name` in turn until
    /// one is in the Unicode `cmap`; an entry with a suffix is looked up as
    /// its unsuffixed name (the `GSUB` variant xdvipdfmx then asks for is
    /// not ported: its own fallback, the unsuffixed glyph).
    fn paranoiac(&self, name: &[u8], depth: u32) -> Option<u16> {
        let (entries, base) = agl::entries(self.agl, name);
        let mut idx = 0;
        for e in entries {
            if idx != 0 {
                break;
            }
            if let Some(base) = &base {
                if depth > 8 {
                    return None;
                }
                idx = self.paranoiac(base, depth + 1)?;
            } else if e.len() == 1 {
                idx = self.unicode.as_ref()?.lookup(e[0] as u32);
            }
            // (more than one value: composeuchar, a ligature in GSUB, not
            // ported; the next entry is tried)
        }
        (idx != 0).then_some(idx)
    }

    /// `resolve_glyph`.
    fn resolve(&self, name: &[u8]) -> Option<u16> {
        if let Some(g) = self.post(name) {
            return Some(g);
        }
        let unicode = self.unicode.as_ref()?;
        // agl_chop_suffix
        let base = match name.iter().position(|&b| b == b'.') {
            Some(0) => return None, // .notdef, .foo
            Some(k) => &name[..k],
            None => name,
        };
        if agl::name_is_unicode(base) {
            let u = convert_unicode(base)?;
            let g = unicode.lookup(u);
            (g != 0).then_some(g)
        } else {
            self.paranoiac(base, 0)
        }
    }
}

/// `agl_name_convert_unicode` (its name already `agl_name_is_unicode`).
fn convert_unicode(g: &[u8]) -> Option<u32> {
    if g.len() > 7 && g[7] != b'.' {
        return None; // "Mapping to multiple Unicode characters not supported."
    }
    let digits = if g[1] == b'n' { &g[3..] } else { &g[1..] };
    let mut v: i32 = 0;
    for &c in digits.iter().take_while(|&&c| c != b'.') {
        let d = match c {
            b'0'..=b'9' => c - b'0',
            b'A'..=b'F' => c - b'A' + 10,
            _ => return None,
        };
        v = v.wrapping_shl(4).wrapping_add(d as i32);
    }
    // UC_is_valid
    let ok = (0..=0x10FFFF).contains(&v) && !(0xD800..=0xDFFF).contains(&v);
    ok.then_some(v as u32)
}

/// `struct tt_glyph_desc`.
#[derive(Clone, Default)]
struct Glyph {
    gid: u16,
    ogid: u16,
    advw: u16,
    lsb: i16,
    data: Vec<u8>,
}

/// `struct tt_glyphs`.
struct Glyphs {
    gd: Vec<Glyph>,
    used: Vec<bool>,
    last_gid: u16,
    emsize: u16,
}

impl Glyphs {
    /// `tt_build_init`.
    fn new() -> Glyphs {
        let mut g = Glyphs {
            gd: Vec::new(),
            used: vec![false; 65536],
            last_gid: 0,
            emsize: 1,
        };
        g.add(0, 0);
        g
    }

    /// `tt_find_glyph`.
    fn find(&self, gid: u16) -> u16 {
        self.gd.iter().find(|d| d.ogid == gid).map_or(0, |d| d.gid)
    }

    /// `tt_get_index`.
    fn index(&self, gid: u16) -> usize {
        self.gd.iter().position(|d| d.gid == gid).unwrap_or(0)
    }

    /// `tt_add_glyph`.
    fn add(&mut self, gid: u16, new_gid: u16) -> u16 {
        if !self.used[new_gid as usize] {
            self.gd.push(Glyph {
                gid: new_gid,
                ogid: gid,
                ..Glyph::default()
            });
            self.used[new_gid as usize] = true;
        }
        self.last_gid = self.last_gid.max(new_gid);
        new_gid
    }

    /// `find_empty_slot`.
    fn empty_slot(&self) -> Option<u16> {
        self.used.iter().position(|u| !u).map(|g| g as u16)
    }
}

/// `tt_build_tables`: the glyphs' `glyf`, `loca` and `hmtx`, and `head`,
/// `hhea` and `maxp` to match. `Err` where xdvipdfmx stops.
fn build_tables(sf: &mut Sfnt, g: &mut Glyphs) -> Result<(), String> {
    let head = sf.get(b"head").ok_or("no head table")?.to_vec();
    let hhea = sf.get(b"hhea").ok_or("no hhea table")?.to_vec();
    let maxp = sf.get(b"maxp").ok_or("no maxp table")?.to_vec();
    if rd16(&hhea, 32) != Some(0) {
        return Err("unknown metricDataFormat".into());
    }
    g.emsize = rd16(&head, 18).ok_or("bad head table")?;
    let num_glyphs = rd16(&maxp, 4).ok_or("bad maxp table")? as usize;
    let num_hm = rd16(&hhea, 34).ok_or("bad hhea table")? as usize;
    let hmtx = sf.get(b"hmtx").ok_or("no hmtx table")?;
    let num_esb = (hmtx.len().wrapping_sub(num_hm * 4) / 2) as u16 as usize;
    // tt_read_longMetrics
    let mut metrics = Vec::with_capacity(num_glyphs);
    let (mut adv, mut esb) = (0u16, 0i16);
    let mut p = 0;
    for gid in 0..num_glyphs {
        if gid < num_hm {
            adv = rd16(hmtx, p).unwrap_or(0);
            p += 2;
        }
        if gid < num_hm + num_esb {
            esb = rd16(hmtx, p).unwrap_or(0) as i16;
            p += 2;
        }
        metrics.push((adv, esb));
    }
    let loca = sf.get(b"loca").ok_or("no loca table")?;
    let long = match rd16(&head, 50) {
        Some(0) => false,
        Some(1) => true,
        _ => return Err("Unknown IndexToLocFormat.".into()),
    };
    let location = |i: usize| -> usize {
        if long {
            rd32(loca, 4 * i).unwrap_or(0) as usize
        } else {
            2 * rd16(loca, 2 * i).unwrap_or(0) as usize
        }
    };
    let glyf = sf.get(b"glyf").ok_or("no glyf table")?;
    let mut i = 0;
    while i < g.gd.len() {
        let gid = g.gd[i].ogid as usize;
        if gid >= num_glyphs {
            return Err(format!("Invalid glyph index (gid {gid})"));
        }
        let loc = location(gid);
        let len = location(gid + 1).wrapping_sub(loc);
        g.gd[i].advw = metrics[gid].0;
        g.gd[i].lsb = metrics[gid].1;
        if len == 0 {
            i += 1;
            continue;
        } else if len < 10 {
            return Err(format!("Invalid TrueType glyph data (gid {gid})."));
        }
        let mut data = glyf
            .get(loc..loc + len)
            .ok_or_else(|| format!("Invalid TrueType glyph data (gid {gid})."))?
            .to_vec();
        if (rd16(&data, 0).unwrap_or(0) as i16) < 0 {
            // fix the component glyph ids of a composite glyph
            let mut q = 10;
            loop {
                let (Some(flags), Some(cgid)) = (rd16(&data, q), rd16(&data, q + 2)) else {
                    return Err(format!(
                        "Invalid TrueType glyph data (gid {gid}): {len} bytes"
                    ));
                };
                if cgid as usize >= num_glyphs {
                    return Err(format!("Invalid gid ({cgid}) in composite glyph {gid}."));
                }
                let mut new_gid = g.find(cgid);
                if new_gid == 0 {
                    let slot = g.empty_slot().ok_or("No empty glyph slot available.")?;
                    new_gid = g.add(cgid, slot);
                }
                data[q + 2..q + 4].copy_from_slice(&new_gid.to_be_bytes());
                q += 4;
                q += if flags & 1 != 0 { 4 } else { 2 };
                if flags & 8 != 0 {
                    q += 2;
                } else if flags & 0x40 != 0 {
                    q += 4;
                } else if flags & 0x80 != 0 {
                    q += 8;
                }
                if flags & 0x20 == 0 {
                    break;
                }
            }
        }
        g.gd[i].data = data;
        i += 1;
    }
    g.gd.sort_by_key(|d| d.gid);
    let last_advw = g.gd.last().map_or(0, |d| d.advw);
    let mut glyf_size = 0;
    let mut num_hm_new = None;
    for d in g.gd.iter().rev() {
        glyf_size += d.data.len().next_multiple_of(4);
        if num_hm_new.is_none() && last_advw != d.advw {
            num_hm_new = Some(d.gid as usize + 2);
        }
    }
    let num_hm = num_hm_new.unwrap_or(1);
    let short = glyf_size < 0x20000;
    let mut hmtx = Vec::with_capacity(num_hm * 2 + (g.last_gid as usize + 1) * 2);
    let mut loca = Vec::new();
    let mut glyf = Vec::with_capacity(glyf_size);
    let put_loca = |loca: &mut Vec<u8>, off: usize| {
        if short {
            loca.extend_from_slice(&((off / 2) as u16).to_be_bytes());
        } else {
            loca.extend_from_slice(&(off as u32).to_be_bytes());
        }
    };
    let mut prev = 0usize;
    for d in &g.gd {
        let gap = (d.gid as usize).wrapping_sub(prev).wrapping_sub(1) as i32;
        for j in 1..=gap.max(0) as usize {
            if prev + j == num_hm - 1 {
                hmtx.extend_from_slice(&last_advw.to_be_bytes());
            } else if prev + j < num_hm {
                hmtx.extend_from_slice(&0u16.to_be_bytes());
            }
            hmtx.extend_from_slice(&0i16.to_be_bytes());
            put_loca(&mut loca, glyf.len());
        }
        if (d.gid as usize) < num_hm {
            hmtx.extend_from_slice(&d.advw.to_be_bytes());
        }
        hmtx.extend_from_slice(&d.lsb.to_be_bytes());
        put_loca(&mut loca, glyf.len());
        glyf.extend_from_slice(&d.data);
        glyf.resize(glyf.len().next_multiple_of(4), 0);
        prev = d.gid as usize;
    }
    put_loca(&mut loca, glyf.len());
    sf.set(b"hmtx", hmtx);
    sf.set(b"loca", loca);
    sf.set(b"glyf", glyf);
    // tt_pack_*_table: the tables' fixed fields as read, these changed
    let packed = |t: &[u8], size: usize| {
        let mut v = t.to_vec();
        v.resize(size, 0);
        v
    };
    let mut maxp = packed(&maxp, 32);
    maxp[4..6].copy_from_slice(&(g.last_gid.wrapping_add(1)).to_be_bytes());
    let mut hhea = packed(&hhea, 36);
    hhea[34..36].copy_from_slice(&(num_hm as u16).to_be_bytes());
    let mut head = packed(&head, 54);
    head[8..12].fill(0);
    head[50..52].copy_from_slice(&u16::from(!short).to_be_bytes());
    sf.set(b"maxp", maxp);
    sf.set(b"hhea", hhea);
    sf.set(b"head", head);
    Ok(())
}

/// `required_table[]`: the tables kept, and whether each must exist.
const REQUIRED: [(&[u8; 4], bool); 12] = [
    (b"OS/2", false),
    (b"head", true),
    (b"hhea", true),
    (b"loca", true),
    (b"maxp", true),
    (b"name", true),
    (b"glyf", true),
    (b"hmtx", true),
    (b"fpgm", false),
    (b"cvt ", false),
    (b"prep", false),
    (b"cmap", true),
];

/// What xdvipdfmx writes for the font: the `FontFile2` program (its
/// `Length1` is its length) and the `Widths` of codes 0–255 (0 for codes
/// not used).
pub struct Simple {
    pub font_file: Vec<u8>,
    pub widths: [f64; 256],
}

/// Whether face `index` of `data` is a TrueType font xdvipdfmx opens as
/// one (`pdf_font_open_truetype`: an sfnt with TrueType outlines, and a
/// `post` table, without which `tt_get_fontdesc` fails).
pub fn is_truetype(data: &[u8], index: u32) -> bool {
    Sfnt::read(data, index).is_some_and(|s| {
        s.get(b"post")
            .and_then(super::tounicode::post_names)
            .is_some()
    })
}

/// `tt_get_ps_fontname`: the PostScript name (name id 6) of face `index`:
/// Mac Roman, else Windows Unicode English (its low bytes), else Windows
/// Wansung Korean; else any Mac Roman language; else the Mac Roman family
/// name (id 1). NULs dropped; `None` when empty.
pub fn ps_font_name(data: &[u8], index: u32) -> Option<Vec<u8>> {
    let sf = Sfnt::read(data, index)?;
    let name = sf.get(b"name")?;
    let get = |pid: u16, eid: u16, lid: u16, nid: u16| -> Option<Vec<u8>> {
        let count = rd16(name, 2)? as usize;
        let strings = rd16(name, 4)? as usize;
        for i in 0..count {
            let r = 6 + 12 * i;
            let (p, e, l, n) = (
                rd16(name, r)?,
                rd16(name, r + 2)?,
                rd16(name, r + 4)?,
                rd16(name, r + 6)?,
            );
            if p == pid && e == eid && (lid == 0xffff || l == lid) && n == nid {
                let utf16 = pid == 3 && eid == 1 && lid == 0x409 && nid == 6;
                let mut len = rd16(name, r + 8)? as usize;
                let off = strings + rd16(name, r + 10)? as usize;
                if utf16 {
                    len /= 2;
                }
                len = len.min(254);
                let s: Vec<u8> = if utf16 {
                    (0..len)
                        .map(|j| name.get(off + 2 * j + 1).copied().unwrap_or(0))
                        .collect()
                } else {
                    name.get(off..off + len)?.to_vec()
                };
                return (!s.is_empty()).then_some(s);
            }
        }
        None
    };
    let s = get(1, 0, 0, 6)
        .or_else(|| get(3, 1, 0x409, 6))
        .or_else(|| get(3, 5, 0x412, 6))
        .or_else(|| get(1, 0, 0xffff, 6))
        .or_else(|| get(1, 0, 0, 1))?;
    // the C string stops at a NUL; its loop then drops embedded ones
    let s: Vec<u8> = s.into_iter().take_while(|&b| b != 0).collect();
    (!s.is_empty()).then_some(s)
}

/// `pdf_font_load_truetype` for the `used` codes: with `encoding` (an
/// `.enc` file's 256 names) `do_custom_encoding`, else
/// `do_builtin_encoding`; then the required tables written out.
pub fn build(
    data: &[u8],
    index: u32,
    encoding: Option<&[Vec<u8>]>,
    used: &[bool; 256],
    agl: &Agl,
) -> Result<Simple, String> {
    let mut sf = Sfnt::read(data, index).ok_or("not a TrueType font")?;
    let mut cmap = vec![0u8; 1086];
    {
        let mut put = |o: usize, v: u16| cmap[o..o + 2].copy_from_slice(&v.to_be_bytes());
        put(2, 2);
        put(4, 1); // (1, 0)
        put(10, 20);
        put(12, 3); // (3, 0)
        put(18, 542);
        put(20, 6);
        put(22, 522);
        put(28, 256);
        put(542, 4);
        put(544, 544);
        put(548, 4);
        put(550, 4);
        put(552, 1);
        put(556, 0xf0ff);
        put(558, 0xffff);
        put(562, 0xf000);
        put(564, 0xffff);
        put(568, 1);
        put(570, 4);
    }
    let mut glyphs = Glyphs::new();
    let mut code_to_idx = [0u16; 256];
    let mut count: u16 = 1;
    let orig_cmap = sf.get(b"cmap").ok_or("no cmap table")?.to_vec();
    match encoding {
        Some(enc) => {
            let unicode = Cmap::read(&orig_cmap, 3, 10).or_else(|| Cmap::read(&orig_cmap, 3, 1));
            // (`is_truetype`: the table is there and xdvipdfmx reads it)
            let post = sf
                .get(b"post")
                .and_then(super::tounicode::post_names)
                .ok_or("no post table")?;
            let gm = Mapper { post, unicode, agl };
            for code in 0..256 {
                if !used[code] {
                    continue;
                }
                let name = enc.get(code).map_or(&b".notdef"[..], |n| &n[..]);
                let idx = if name == b".notdef" {
                    0
                } else {
                    // (xdvipdfmx looks in `post` first, which leaves its
                    // `gid` 0 when a name is not found anywhere)
                    let gid = if name.contains(&b'_') {
                        gm.composite(name)
                    } else {
                        gm.resolve(name)
                    }
                    .unwrap_or(0);
                    let mut idx = glyphs.find(gid);
                    if idx == 0 {
                        idx = glyphs.add(gid, count);
                        count = count.wrapping_add(1);
                    }
                    idx
                };
                code_to_idx[code] = idx;
                cmap[30 + 2 * code..32 + 2 * code].copy_from_slice(&idx.to_be_bytes());
                cmap[574 + 2 * code..576 + 2 * code].copy_from_slice(&idx.to_be_bytes());
            }
        }
        None => {
            let mac = Cmap::read(&orig_cmap, 1, 0)
                .ok_or("Could not read Mac-Roman TrueType cmap table...")?;
            for code in 0..256 {
                if !used[code] {
                    continue;
                }
                let gid = mac.lookup(code as u32);
                let idx = if gid == 0 {
                    0
                } else {
                    match glyphs.find(gid) {
                        0 => glyphs.add(gid, count),
                        i => i,
                    }
                };
                code_to_idx[code] = idx;
                cmap[30 + 2 * code..32 + 2 * code].copy_from_slice(&idx.to_be_bytes());
                cmap[574 + 2 * code..576 + 2 * code].copy_from_slice(&idx.to_be_bytes());
                count = count.wrapping_add(1);
            }
        }
    }
    build_tables(&mut sf, &mut glyphs)?;
    let mut widths = [0.0; 256];
    for code in 0..256 {
        if used[code] {
            let d = &glyphs.gd[glyphs.index(code_to_idx[code])];
            // PDFUNIT
            widths[code] = (1000.0 * d.advw as f64 / glyphs.emsize as f64 + 0.5).floor();
        }
    }
    sf.set(b"cmap", cmap);
    for (tag, must) in REQUIRED {
        match sf.tables.iter_mut().find(|t| &t.tag == tag) {
            Some(t) => t.required = true,
            None if must => {
                return Err(format!(
                    "Required TrueType table \"{}\" does not exist",
                    String::from_utf8_lossy(tag)
                ))
            }
            None => {}
        }
    }
    Ok(Simple {
        font_file: sf.font_file(),
        widths,
    })
}
