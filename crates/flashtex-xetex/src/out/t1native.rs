//! A Type 1 font loaded as a native font (`\font\x="[cmr10]"`, fontspec's
//! `\setmainfont{foo.pfb}`). XeTeX sets it by FreeType's glyph numbers, and
//! xdvipdfmx (cidtype0.c, `CIDFont_type0_open_from_t1`) embeds it as a CID
//! font of its charstrings made Type 2. The writer and the display list
//! already do that for an OpenType font with CFF outlines, so the program is
//! made one: its glyphs in FreeType's order (`super::type1c::whole`), with
//! the few tables a face needs. The text of a glyph comes from its name.

use super::type1c;

/// Is `program` a Type 1 font (`.pfb`), as dpxfile.c's `is_pfb` has it?
pub fn is_pfb(program: &[u8]) -> bool {
    matches!(program, [0x80, 1, ..])
}

/// The Type 1 font `pfb` as an OpenType font whose glyph `g` is FreeType's.
pub fn opentype(pfb: &[u8]) -> Result<Vec<u8>, String> {
    let l = type1c::load(pfb, &mut Vec::new())?;
    let n = l.glyphs.len();
    if n == 0 || n > u16::MAX as usize {
        return Err(format!("Type 1 font with {n} glyphs"));
    }
    // FreeType's `parse_charstrings`: `.notdef` and the program's first glyph
    // change places. `l.glyphs` has `.notdef` taken out and put first.
    let order: Vec<usize> = (0..n)
        .map(|g| match g {
            0 => 0,
            _ if g == l.notdef_at => 1,
            _ if g < l.notdef_at => g + 1,
            _ => g,
        })
        .collect();
    let upem = l
        .top
        .get("FontMatrix", 0)
        .filter(|m| *m > 0.0)
        .map_or(1000.0, |m| (1.0 / m).round())
        .clamp(16.0, 16384.0) as u16;
    let mut hmtx = Vec::with_capacity(4 * n);
    let mut widest = 0u16;
    for &g in &order {
        let m = l.metrics(g, &mut Vec::new())?;
        let w = m.sbw[2].round().clamp(0.0, u16::MAX as f64) as u16;
        widest = widest.max(w);
        hmtx.extend_from_slice(&w.to_be_bytes());
        hmtx.extend_from_slice(&(m.bbox[0].round() as i16).to_be_bytes());
    }
    let bbox: Vec<i16> = (0..4)
        .map(|i| l.top.get("FontBBox", i).unwrap_or(0.0).round() as i16)
        .collect();
    let italic = (l.top.get("ItalicAngle", 0).unwrap_or(0.0) * 65536.0) as i32;
    let name = l.font_name.clone();

    let mut head = Vec::new();
    head.extend_from_slice(&[
        0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0x5F, 0x0F, 0x3C, 0xF5, 0, 3,
    ]);
    head.extend_from_slice(&upem.to_be_bytes());
    head.extend_from_slice(&[0; 16]);
    for v in &bbox {
        head.extend_from_slice(&v.to_be_bytes());
    }
    head.extend_from_slice(&[0, 0, 0, 3, 0, 2, 0, 0, 0, 0]);

    let mut hhea = vec![0, 1, 0, 0];
    hhea.extend_from_slice(&bbox[3].to_be_bytes());
    hhea.extend_from_slice(&bbox[1].to_be_bytes());
    hhea.extend_from_slice(&[0, 0]);
    hhea.extend_from_slice(&widest.to_be_bytes());
    hhea.resize(34, 0);
    hhea.extend_from_slice(&(n as u16).to_be_bytes());

    let mut maxp = vec![0, 0, 0x50, 0];
    maxp.extend_from_slice(&(n as u16).to_be_bytes());

    // a format 12 subtable (3, 10) with no group: the names give the text
    let mut cmap = vec![0, 0, 0, 1, 0, 3, 0, 10, 0, 0, 0, 12, 0, 12, 0, 0];
    cmap.extend_from_slice(&[0, 0, 0, 16, 0, 0, 0, 0, 0, 0, 0, 0]);

    let mut post = vec![0, 3, 0, 0];
    post.extend_from_slice(&italic.to_be_bytes());
    post.resize(32, 0);

    // the family, full and PostScript names (1, 4, 6), Mac Roman
    let mut names = vec![0, 0, 0, 3, 0, 42];
    for id in [1u8, 4, 6] {
        names.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, id]);
        names.extend_from_slice(&(name.len() as u16).to_be_bytes());
        names.extend_from_slice(&[0, 0]);
    }
    names.extend_from_slice(&name);

    let cff = type1c::whole(l, &order)?;
    Ok(sfnt(&[
        (b"CFF ", cff),
        (b"cmap", cmap),
        (b"head", head),
        (b"hhea", hhea),
        (b"hmtx", hmtx),
        (b"maxp", maxp),
        (b"name", names),
        (b"post", post),
    ]))
}

/// An `OTTO` file of `tables` (in tag order), with their checksums.
fn sfnt(tables: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let n = tables.len() as u16;
    let log2 = n.ilog2() as u16;
    let range = 16u16 << log2;
    let mut out = b"OTTO".to_vec();
    for v in [n, range, log2, 16 * n - range] {
        out.extend_from_slice(&v.to_be_bytes());
    }
    let mut at = 12 + 16 * tables.len();
    for (tag, t) in tables {
        let sum = t.chunks(4).fold(0u32, |s, c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            s.wrapping_add(u32::from_be_bytes(w))
        });
        out.extend_from_slice(*tag);
        for v in [sum, at as u32, t.len() as u32] {
            out.extend_from_slice(&v.to_be_bytes());
        }
        at += t.len().next_multiple_of(4);
    }
    for (_, t) in tables {
        out.extend_from_slice(t);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}
