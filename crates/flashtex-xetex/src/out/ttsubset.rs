//! The TrueType subset of a native font as xdvipdfmx embeds it
//! (`CIDFont_type2_dofont`, cidtype2.c; `tt_build_tables`, tt_glyf.c;
//! `sfnt_create_FontFile_stream`, sfnt.c), byte for byte:
//!
//! * the glyphs are `.notdef` and the used ones, each at its own glyph id
//!   (XeTeX's fonts are `Identity`: CID = GID), and the components of
//!   composite glyphs that are not among them, each put in the lowest free
//!   slot (`find_empty_slot`) with the composite rewritten to point there;
//! * `hmtx` has long metrics up to the last glyph whose advance differs
//!   from the last glyph's, and zero for the empty slots; `loca` is short
//!   when `glyf` is under 128 KiB;
//! * `head` (checksum adjustment 0, the `loca` format), `hhea` (the long
//!   metrics) and `maxp` (the glyph count) are the font's, repacked;
//! * the tables are `OS/2`, `head`, `hhea`, `loca`, `maxp`, `name`,
//!   `glyf`, `hmtx`, `fpgm`, `cvt ` and `prep`, those of them the font has,
//!   in the order of its table directory, a table the subset does not
//!   change keeping its checksum from there.

use std::collections::BTreeSet;

const REQUIRED: [&[u8; 4]; 11] = [
    b"OS/2", b"head", b"hhea", b"loca", b"maxp", b"name", b"glyf", b"hmtx", b"fpgm", b"cvt ",
    b"prep",
];
const MUST_EXIST: [&[u8; 4]; 7] = [
    b"head", b"hhea", b"loca", b"maxp", b"name", b"glyf", b"hmtx",
];

fn rd16(d: &[u8], o: usize) -> Result<u16, String> {
    d.get(o..o + 2)
        .map(|s| u16::from_be_bytes([s[0], s[1]]))
        .ok_or_else(|| "truncated TrueType table".to_string())
}

fn rd32(d: &[u8], o: usize) -> Result<u32, String> {
    d.get(o..o + 4)
        .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| "truncated TrueType table".to_string())
}

/// `sfnt_calc_checksum`.
fn checksum(d: &[u8]) -> u32 {
    let mut sum = 0u32;
    for (i, &b) in d.iter().enumerate() {
        sum = sum.wrapping_add((b as u32) << (8 * (3 - (i & 3))));
    }
    sum
}

struct Entry<'a> {
    tag: [u8; 4],
    sum: u32,
    data: &'a [u8],
}

/// The subset of face `index` of `data` with the glyphs of `used`.
pub fn subset(data: &[u8], index: u32, used: &BTreeSet<u16>) -> Result<Vec<u8>, String> {
    let dir = if data.get(0..4) == Some(b"ttcf") {
        rd32(data, 12 + 4 * index as usize)? as usize
    } else {
        0
    };
    let version = rd32(data, dir)?;
    let n = rd16(data, dir + 4)? as usize;
    let mut entries = Vec::with_capacity(n);
    for i in 0..n {
        let rec = dir + 12 + 16 * i;
        let tag: [u8; 4] = data
            .get(rec..rec + 4)
            .and_then(|t| t.try_into().ok())
            .ok_or("truncated table directory")?;
        let (sum, off, len) = (
            rd32(data, rec + 4)?,
            rd32(data, rec + 8)?,
            rd32(data, rec + 12)?,
        );
        let body = data
            .get(off as usize..off as usize + len as usize)
            .ok_or_else(|| format!("table {} out of the file", String::from_utf8_lossy(&tag)))?;
        entries.push(Entry {
            tag,
            sum,
            data: body,
        });
    }
    let get = |t: &[u8; 4]| entries.iter().find(|e| &e.tag == t).map(|e| e.data);
    for t in MUST_EXIST {
        if get(t).is_none() {
            return Err(format!(
                "required TrueType table ({}) does not exist",
                String::from_utf8_lossy(t)
            ));
        }
    }
    let (Some(head), Some(hhea), Some(maxp), Some(hmtx), Some(loca), Some(glyf)) = (
        get(b"head").and_then(|t| t.get(..54)),
        get(b"hhea").and_then(|t| t.get(..36)),
        get(b"maxp").and_then(|t| t.get(..32)),
        get(b"hmtx"),
        get(b"loca"),
        get(b"glyf"),
    ) else {
        return Err("a TrueType table is too short".into());
    };
    let (mut head, mut hhea, mut maxp) = (head.to_vec(), hhea.to_vec(), maxp.to_vec());
    if rd16(&hhea, 32)? != 0 {
        return Err("unknown metricDataFormat".into());
    }
    let num_glyphs = rd16(&maxp, 4)? as usize;
    let long = rd16(&hhea, 34)? as usize;
    // tt_read_longMetrics
    let mut metrics: Vec<(u16, i16)> = Vec::with_capacity(num_glyphs);
    let mut last = 0u16;
    for g in 0..num_glyphs {
        if g < long {
            last = rd16(hmtx, 4 * g)?;
            metrics.push((last, rd16(hmtx, 4 * g + 2)? as i16));
        } else {
            metrics.push((last, rd16(hmtx, 4 * long + 2 * (g - long))? as i16));
        }
    }
    let location = |g: usize| -> Result<usize, String> {
        match rd16(&head, 50)? {
            0 => Ok(2 * rd16(loca, 2 * g)? as usize),
            1 => Ok(rd32(loca, 4 * g)? as usize),
            _ => Err("unknown IndexToLocFormat".into()),
        }
    };

    // tt_build_init and the CIDs of cidtype2.c: (new gid, old gid)
    let mut gd: Vec<(u16, u16)> = vec![(0, 0)];
    let mut slots = vec![false; 65536];
    slots[0] = true;
    let mut last_gid = 0u16;
    for &g in used {
        if g == 0 {
            continue;
        }
        if slots[g as usize] {
            continue; // `Slot %u already used.`
        }
        gd.push((g, g));
        slots[g as usize] = true;
        last_gid = last_gid.max(g);
    }
    // the glyph programs, composite components added as they are found
    let mut programs: Vec<Vec<u8>> = Vec::new();
    let mut i = 0;
    while i < gd.len() {
        let og = gd[i].1 as usize;
        if og >= num_glyphs {
            return Err(format!("invalid glyph index (gid {og})"));
        }
        let (start, end) = (location(og)?, location(og + 1)?);
        let mut p = glyf
            .get(start..end.max(start))
            .ok_or_else(|| format!("glyph {og} out of glyf"))?
            .to_vec();
        if !p.is_empty() && p.len() < 10 {
            return Err(format!("invalid TrueType glyph data (gid {og})"));
        }
        if !p.is_empty() && (rd16(&p, 0)? as i16) < 0 {
            let mut q = 10;
            loop {
                let flags = rd16(&p, q)?;
                let cgid = rd16(&p, q + 2)?;
                if cgid as usize >= num_glyphs {
                    return Err(format!("invalid gid ({cgid}) in composite glyph {og}"));
                }
                // tt_find_glyph: 0 when not there (or .notdef)
                let mut new = gd.iter().find(|e| e.1 == cgid).map_or(0, |e| e.0);
                if new == 0 {
                    let slot = slots
                        .iter()
                        .position(|&s| !s)
                        .ok_or("no empty glyph slot available")?;
                    new = slot as u16;
                    gd.push((new, cgid));
                    slots[slot] = true;
                    last_gid = last_gid.max(new);
                }
                p[q + 2..q + 4].copy_from_slice(&new.to_be_bytes());
                q += 4;
                q += if flags & 0x0001 != 0 { 4 } else { 2 };
                q += if flags & 0x0008 != 0 {
                    2
                } else if flags & 0x0040 != 0 {
                    4
                } else if flags & 0x0080 != 0 {
                    8
                } else {
                    0
                };
                if flags & 0x0020 == 0 {
                    break;
                }
            }
        }
        programs.push(p);
        i += 1;
    }
    let mut order: Vec<usize> = (0..gd.len()).collect();
    order.sort_by_key(|&k| gd[k].0);
    let advance = |k: usize| metrics[gd[k].1 as usize].0;

    let last_adv = advance(*order.last().expect("has .notdef"));
    let pad = |len: usize| (4 - len % 4) % 4;
    let mut glyf_size = 0usize;
    let mut long_new: Option<usize> = None;
    for &k in order.iter().rev() {
        glyf_size += programs[k].len() + pad(programs[k].len());
        if long_new.is_none() && advance(k) != last_adv {
            long_new = Some(gd[k].0 as usize + 2);
        }
    }
    let long_new = long_new.unwrap_or(1);
    let short = glyf_size < 0x20000;
    let mut hmtx_out = Vec::new();
    let mut loca_out = Vec::new();
    let mut glyf_out: Vec<u8> = Vec::with_capacity(glyf_size);
    let put_loca = |loca_out: &mut Vec<u8>, off: usize| {
        if short {
            loca_out.extend_from_slice(&((off / 2) as u16).to_be_bytes());
        } else {
            loca_out.extend_from_slice(&(off as u32).to_be_bytes());
        }
    };
    let mut prev = 0usize;
    for &k in &order {
        let gid = gd[k].0 as usize;
        for j in 1..gid.saturating_sub(prev) {
            if prev + j == long_new - 1 {
                hmtx_out.extend_from_slice(&last_adv.to_be_bytes());
            } else if prev + j < long_new {
                hmtx_out.extend_from_slice(&0u16.to_be_bytes());
            }
            hmtx_out.extend_from_slice(&0i16.to_be_bytes());
            put_loca(&mut loca_out, glyf_out.len());
        }
        let (adv, lsb) = metrics[gd[k].1 as usize];
        if gid < long_new {
            hmtx_out.extend_from_slice(&adv.to_be_bytes());
        }
        hmtx_out.extend_from_slice(&lsb.to_be_bytes());
        put_loca(&mut loca_out, glyf_out.len());
        glyf_out.extend_from_slice(&programs[k]);
        glyf_out.resize(glyf_out.len() + pad(programs[k].len()), 0);
        prev = gid;
    }
    put_loca(&mut loca_out, glyf_out.len());
    head[8..12].fill(0);
    head[50..52].copy_from_slice(&(if short { 0i16 } else { 1 }).to_be_bytes());
    maxp[4..6].copy_from_slice(&(last_gid + 1).to_be_bytes());
    hhea[34..36].copy_from_slice(&(long_new as u16).to_be_bytes());

    // sfnt_create_FontFile_stream
    let kept: Vec<&Entry> = entries
        .iter()
        .filter(|e| REQUIRED.iter().any(|t| **t == e.tag))
        .collect();
    let count = kept.len();
    let mut sr = 1usize;
    while sr * 2 <= count {
        sr *= 2;
    }
    let mut out = Vec::new();
    out.extend_from_slice(&version.to_be_bytes());
    out.extend_from_slice(&(count as u16).to_be_bytes());
    out.extend_from_slice(&((sr * 16) as u16).to_be_bytes());
    out.extend_from_slice(&(sr.trailing_zeros() as u16).to_be_bytes());
    out.extend_from_slice(&((count * 16 - sr * 16) as u16).to_be_bytes());
    let mut body = Vec::new();
    let mut offset = 12 + 16 * count;
    for e in kept {
        let new: Option<&[u8]> = match &e.tag {
            b"hmtx" => Some(&hmtx_out),
            b"loca" => Some(&loca_out),
            b"glyf" => Some(&glyf_out),
            b"head" => Some(&head),
            b"hhea" => Some(&hhea),
            b"maxp" => Some(&maxp),
            _ => None,
        };
        let (bytes, sum) = match new {
            Some(b) => (b, checksum(b)),
            None => (e.data, e.sum),
        };
        if !offset.is_multiple_of(4) {
            let p = 4 - offset % 4;
            body.resize(body.len() + p, 0);
            offset += p;
        }
        out.extend_from_slice(&e.tag);
        out.extend_from_slice(&sum.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        body.extend_from_slice(bytes);
        offset += bytes.len();
    }
    out.extend_from_slice(&body);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up font (`testdata/ttsubset-in.ttf`: eight glyphs, glyph 4 a
    /// composite of 5 and 1, seven long metrics, a `post` table the subset
    /// leaves out) and its subset with glyphs 3 and 4, as dvipdfmx's
    /// tt_build_tables makes it (`testdata/ttsubset-out.ttf`, from a
    /// transcription of the C that gives xdvipdfmx's own subsets of
    /// macOS's STSong and STHeiti, TL's tikz-bagua manual, byte for byte):
    /// 5 and 1 go to the empty slots 1 and 2, the composite points there.
    #[test]
    fn a_truetype_subset_is_built_as_dvipdfmx_builds_it() {
        let font = include_bytes!("testdata/ttsubset-in.ttf");
        let want = include_bytes!("testdata/ttsubset-out.ttf");
        let used: BTreeSet<u16> = [3, 4].into_iter().collect();
        assert_eq!(subset(font, 0, &used).unwrap(), want.to_vec());
    }

    #[test]
    fn checksums_are_sfnt_calc_checksum() {
        assert_eq!(checksum(&[0, 0, 0, 1, 0, 0, 1]), 1 + 256);
        assert_eq!(checksum(&[0xFF; 8]), 0xFFFF_FFFEu32);
    }
}
