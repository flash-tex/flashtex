//! A TFM font with no outline program, drawn from its METAFONT bitmaps (a
//! PK file) as a Type 3 font, as xdvipdfmx's `pkfont.c` makes it: each
//! glyph used is a procedure that paints its bitmap as a 72 dpi image mask
//! (`pdf_font_load_pkfont`, `create_pk_CharProc_stream`).

use std::collections::BTreeSet;

/// pkfont.c's `PKFONT_DPI_DEFAULT` (xdvipdfmx's `-D`, not given by XeTeX).
pub const BASE_DPI: u32 = 600;

/// pkfont.c's `truedpi`: the resolution of the font at `point_size` with
/// design size `design_size` (both in big points; the design size from the
/// TFM file, `tfm_get_design_size`). `ROUND(base_dpi * point_size /
/// design_size, 1.0)`.
pub fn true_dpi(point_size: f64, design_size: f64) -> u32 {
    if design_size <= 0.0 {
        return BASE_DPI;
    }
    (BASE_DPI as f64 * point_size / design_size + 0.5).floor() as u32
}

/// The design size of a TFM file in big points (tfm.c's
/// `tfm_get_design_size`: the header's fix_word times 72/72.27).
pub fn tfm_design_size(tfm: &[u8]) -> Option<f64> {
    let b = tfm.get(28..32)?;
    let fw = i32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    Some(fw as f64 / (1 << 20) as f64 * (72.0 / 72.27))
}

/// A character packet (`struct pk_header_` and its raster).
struct Glyph<'a> {
    code: u8,
    /// The TFM width (fix_word).
    wd: i32,
    bm_wd: u32,
    bm_ht: u32,
    bm_hoff: i32,
    bm_voff: i32,
    dyn_f: i32,
    run_color: i32,
    raster: &'a [u8],
}

/// The Type 3 font of a PK file's glyphs.
pub struct Type3 {
    /// For each code used that the file has: its glyph name and procedure.
    pub procs: Vec<(u8, Vec<u8>, Vec<u8>)>,
    /// `/Encoding`'s `/Differences` array (without brackets), or `None`
    /// where the map's encoding names the glyphs (xdvipdfmx then writes no
    /// `/Encoding`).
    pub differences: Option<String>,
    pub first: u16,
    pub last: u16,
    /// `/Widths`, from `first` to `last`.
    pub widths: Vec<f64>,
    pub bbox: [f64; 4],
    /// `/FontMatrix`'s scale, `0.001 * pix2charu`.
    pub scale: f64,
}

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u32, String> {
        let b = *self.d.get(self.p).ok_or("the PK file ends early")?;
        self.p += 1;
        Ok(b as u32)
    }
    fn num(&mut self, n: usize) -> Result<u32, String> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 8) | self.byte()?;
        }
        Ok(v)
    }
    fn signed(&mut self, n: usize) -> Result<i32, String> {
        let v = self.num(n)?;
        let shift = 32 - 8 * n as u32;
        Ok(((v << shift) as i32) >> shift)
    }
    fn skip(&mut self, n: usize) -> Result<(), String> {
        if self.p + n > self.d.len() {
            return Err("the PK file ends early".into());
        }
        self.p += n;
        Ok(())
    }
}

/// `read_pk_char_header` and the packet after it.
fn read_glyph<'a>(r: &mut Reader<'a>, opcode: u32) -> Result<Glyph<'a>, String> {
    let (pkt_len, code, wd, bm_wd, bm_ht, bm_hoff, bm_voff);
    if opcode & 4 == 0 {
        // short
        let len = (opcode & 3) << 8 | r.byte()?;
        code = r.byte()? as i32;
        wd = r.num(3)? as i32;
        r.skip(1)?; // dx
        bm_wd = r.byte()?;
        bm_ht = r.byte()?;
        bm_hoff = r.signed(1)?;
        bm_voff = r.signed(1)?;
        pkt_len = len.checked_sub(8);
    } else if opcode & 7 == 7 {
        // long
        let len = r.num(4)?;
        code = r.signed(4)?;
        wd = r.signed(4)?;
        r.skip(8)?; // dx, dy
        bm_wd = r.num(4)?;
        bm_ht = r.num(4)?;
        bm_hoff = r.signed(4)?;
        bm_voff = r.signed(4)?;
        pkt_len = len.checked_sub(28);
    } else {
        // extended short
        let len = (opcode & 3) << 16 | r.num(2)?;
        code = r.byte()? as i32;
        wd = r.num(3)? as i32;
        r.skip(2)?; // dx
        bm_wd = r.num(2)?;
        bm_ht = r.num(2)?;
        bm_hoff = r.signed(2)?;
        bm_voff = r.signed(2)?;
        pkt_len = len.checked_sub(13);
    }
    let pkt_len = pkt_len.ok_or("a PK packet shorter than its header")? as usize;
    if !(0..=0xff).contains(&code) {
        return Err(format!(
            "Unable to handle long characters in PK files: code=0x{code:04x}"
        ));
    }
    let start = r.p;
    r.skip(pkt_len)?;
    Ok(Glyph {
        code: code as u8,
        wd,
        bm_wd,
        bm_ht,
        bm_hoff,
        bm_voff,
        dyn_f: (opcode / 16) as i32,
        run_color: ((opcode & 8) != 0) as i32,
        raster: &r.d[start..r.p],
    })
}

/// `pk_packed_num`: the packed number at nybble `*np`.
fn packed_num(np: &mut usize, dyn_f: i32, dp: &[u8]) -> u32 {
    let pl = dp.len();
    let mut i = *np;
    let nyb_at = |i: usize| -> u32 {
        if i % 2 == 1 {
            (dp[i / 2] & 0x0f) as u32
        } else {
            ((dp[i / 2] >> 4) & 0x0f) as u32
        }
    };
    if i / 2 == pl {
        return 0;
    }
    let dyn_f = dyn_f as u32;
    let mut nyb = nyb_at(i);
    i += 1;
    let mut nmbr: u32;
    if nyb == 0 {
        let mut j = 0;
        loop {
            if i / 2 == pl {
                break;
            }
            nyb = nyb_at(i);
            i += 1;
            j += 1;
            if nyb != 0 {
                break;
            }
        }
        nmbr = nyb;
        while j > 0 {
            j -= 1;
            if i / 2 == pl {
                break;
            }
            nyb = nyb_at(i);
            i += 1;
            nmbr = nmbr.wrapping_mul(16).wrapping_add(nyb);
        }
        nmbr = nmbr
            .wrapping_add((13 - dyn_f) * 16 + dyn_f)
            .wrapping_sub(15);
    } else if nyb <= dyn_f {
        nmbr = nyb;
    } else if nyb < 14 {
        if i / 2 == pl {
            return 0;
        }
        nmbr = (nyb - dyn_f - 1) * 16 + nyb_at(i) + dyn_f + 1;
        i += 1;
    } else {
        nmbr = 0;
    }
    *np = i;
    nmbr
}

/// `fill_black_run`: bits `left..left + n` cleared (a 0 bit is ink).
fn fill_black(row: &mut [u8], left: u32, n: u32) -> u32 {
    const MASK: [u8; 8] = [127, 191, 223, 239, 247, 251, 253, 254];
    for b in left..left + n {
        row[(b / 8) as usize] &= MASK[(b % 8) as usize];
    }
    n
}

/// `pk_decode_packed`: the run-length raster as image mask rows.
fn decode_packed(out: &mut Vec<u8>, wd: u32, ht: u32, dyn_f: i32, mut run_color: i32, dp: &[u8]) {
    let pl = dp.len();
    let rowbytes = wd.div_ceil(8) as usize;
    let mut row = vec![0xffu8; rowbytes];
    let mut np = 0usize;
    let mut run_count: u32 = 0;
    let mut i = 0;
    while i < ht {
        let mut repeat_count: u32 = 0;
        row.fill(0xff);
        let mut left = wd;
        // a run left over from the row before
        if run_count > 0 {
            let nbits = left.min(run_count);
            if run_color == 0 {
                left -= fill_black(&mut row, 0, nbits);
            } else {
                left -= nbits;
            }
            run_count -= nbits;
        }
        while np / 2 < pl && left > 0 {
            let nyb = if np % 2 == 1 {
                dp[np / 2] & 0x0f
            } else {
                (dp[np / 2] >> 4) & 0x0f
            };
            if nyb == 14 {
                np += 1;
                repeat_count = packed_num(&mut np, dyn_f, dp);
            } else if nyb == 15 {
                np += 1;
                repeat_count = 1;
            } else {
                run_count = packed_num(&mut np, dyn_f, dp);
                let nbits = left.min(run_count);
                run_color = (run_color == 0) as i32;
                run_count -= nbits;
                if run_color == 0 {
                    left -= fill_black(&mut row, wd - left, nbits);
                } else {
                    left -= nbits;
                }
            }
        }
        out.extend_from_slice(&row);
        i += 1;
        while i < ht && repeat_count > 0 {
            out.extend_from_slice(&row);
            repeat_count -= 1;
            i += 1;
        }
    }
}

/// `pk_decode_bitmap`: the raw raster (rows not byte-aligned) as image
/// mask rows, its bits flipped.
fn decode_bitmap(out: &mut Vec<u8>, wd: u32, ht: u32, run_color: i32, dp: &[u8]) -> bool {
    const MASK: [u8; 8] = [0x80, 0x40, 0x20, 0x10, 0x08, 0x04, 0x02, 0x01];
    let total = wd as usize * ht as usize;
    if run_color == 0 && dp.len() < total.div_ceil(8) {
        // "Insufficient bitmap pk data."
        return false;
    }
    let rowbytes = wd.div_ceil(8) as usize;
    let mut row = vec![0u8; rowbytes];
    let mut j = 0;
    for i in 0..total {
        let c = dp.get(i / 8).copied().unwrap_or(0) & MASK[i % 8];
        if c == 0 {
            row[j / 8] |= MASK[i % 8];
        }
        j += 1;
        if j == wd as usize {
            out.extend_from_slice(&row);
            row.fill(0);
            j = 0;
        }
    }
    true
}

/// `create_pk_CharProc_stream`: the glyph's procedure.
fn char_proc(g: &Glyph, charwidth: f64) -> Vec<u8> {
    let llx = -g.bm_hoff;
    let lly = g.bm_voff - g.bm_ht as i32;
    let urx = g.bm_wd as i32 - g.bm_hoff;
    let ury = g.bm_voff;
    let mut s = super::num::fmt_num(charwidth, 8).into_bytes();
    s.extend_from_slice(format!(" 0 {llx} {lly} {urx} {ury} d1\n").as_bytes());
    if g.bm_wd != 0 && g.bm_ht != 0 && !g.raster.is_empty() {
        s.extend_from_slice(format!("q\n{} 0 0 {} {llx} {lly} cm\n", g.bm_wd, g.bm_ht).as_bytes());
        s.extend_from_slice(
            format!("BI\n/W {}\n/H {}\n/IM true\n/BPC 1\nID ", g.bm_wd, g.bm_ht).as_bytes(),
        );
        if g.dyn_f == 14 {
            decode_bitmap(&mut s, g.bm_wd, g.bm_ht, g.run_color, g.raster);
        } else {
            decode_packed(&mut s, g.bm_wd, g.bm_ht, g.dyn_f, g.run_color, g.raster);
        }
        s.extend_from_slice(b"\nEI\nQ");
    }
    s
}

/// The display list's bitmap program of PK file `pk` (spec §5.1.1): the
/// pdfTeX engine's, each glyph where [`char_proc`] puts it. pdfTeX's
/// `writepk` has the rows' reference point at the bottom of its pixel,
/// xdvipdfmx at the top: its glyphs are one pixel lower.
pub fn bitmap_program(pk: Vec<u8>) -> Option<Vec<u8>> {
    let program = flashtex_engine::pdftex::writet3::type3_bitmap_program(pk)?;
    let mut t = flashtex_display_list::resource::Type3Bitmaps::decode(&program).ok()?;
    for g in t.glyphs.iter_mut().filter(|g| g.width > 0) {
        g.lly -= 1;
    }
    Some(t.encode())
}

/// `pk_char2name`.
fn char_name(code: u8) -> Vec<u8> {
    format!("x{code:02X}").into_bytes()
}

/// `pdf_font_load_pkfont`: the Type 3 font of PK file `pk` for the codes
/// `used`, at `point_size` big points; `enc`, the map's encoding, names
/// the glyphs.
pub fn load(
    pk: &[u8],
    used: &BTreeSet<u16>,
    point_size: f64,
    enc: Option<&[Vec<u8>]>,
) -> Result<Type3, String> {
    let is_used = |c: u8| used.contains(&(c as u16));
    let pix2charu = 72.0 * 1000.0 / BASE_DPI as f64 / point_size;
    let mut widths = [0.0f64; 256];
    let mut bbox = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut procs: Vec<(u8, Vec<u8>, Vec<u8>)> = Vec::new();
    let name_of = |c: u8| -> Vec<u8> {
        enc.and_then(|e| e.get(c as usize))
            .filter(|n| !n.is_empty() && n.as_slice() != b".notdef")
            .cloned()
            .unwrap_or_else(|| char_name(c))
    };
    let mut r = Reader { d: pk, p: 0 };
    while r.p < pk.len() {
        let op = r.byte()?;
        if op == 245 {
            break; // PK_POST
        }
        if op < 240 {
            let g = read_glyph(&mut r, op)?;
            if !is_used(g.code) {
                continue;
            }
            // ROUND(1000.0 * wd / ((1 << 20) * pix2charu), 0.1)
            let w = 1000.0 * g.wd as f64 / ((1u32 << 20) as f64 * pix2charu);
            let charwidth = (w / 0.1 + 0.5).floor() * 0.1;
            widths[g.code as usize] = charwidth;
            bbox[0] = bbox[0].min(-g.bm_hoff as f64);
            bbox[1] = bbox[1].min(g.bm_voff as f64 - g.bm_ht as f64);
            bbox[2] = bbox[2].max(g.bm_wd as f64 - g.bm_hoff as f64);
            bbox[3] = bbox[3].max(g.bm_voff as f64);
            let proc = char_proc(&g, charwidth);
            // `pdf_add_dict` replaces a name already there
            let name = name_of(g.code);
            match procs.iter_mut().find(|p| p.1 == name) {
                Some(p) => *p = (g.code, name, proc),
                None => procs.push((g.code, name, proc)),
            }
        } else {
            match op {
                240..=243 => {
                    let len = r.num((op - 239) as usize)?;
                    r.skip(len as usize)?;
                }
                244 => r.skip(4)?,
                247 => {
                    // do_preamble
                    if r.byte()? != 89 {
                        return Err("PK ID byte is incorrect".into());
                    }
                    let k = r.byte()?;
                    r.skip(k as usize + 16)?;
                }
                _ => {}
            }
        }
    }
    let codes: Vec<u16> = used.iter().copied().filter(|&c| c < 256).collect();
    let (Some(&first), Some(&last)) = (codes.first(), codes.last()) else {
        return Err("no character of the PK font is used".into());
    };
    let differences = match enc {
        Some(_) => None,
        None => {
            let mut d = String::new();
            let mut prev = -2i32;
            for &c in &codes {
                if c as i32 != prev + 1 {
                    d.push_str(&format!(" {c}"));
                }
                d.push_str(&format!(
                    " /{}",
                    String::from_utf8_lossy(&char_name(c as u8))
                ));
                prev = c as i32;
            }
            Some(d)
        }
    };
    let widths = (first..=last)
        .map(|c| {
            if used.contains(&c) {
                widths[c as usize]
            } else {
                0.0
            }
        })
        .collect();
    Ok(Type3 {
        procs,
        differences,
        first,
        last,
        widths,
        bbox,
        scale: 0.001 * pix2charu,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Glyphs of ccr6.600pk (`mktexpk` of TL2026, mode ljfour) chosen for
    /// their encodings: packed with each start colour, raw bitmaps (`'`,
    /// `,`), repeat counts.
    const PK: &[u8] = include_bytes!("testdata/ccr6.600pk");

    /// xdvipdfmx 20260317's (TL2026) `-z0` procedures for the same glyphs
    /// at 6pt (`\font\x=ccr6`), the bitmap bytes as hex.
    const WANT: &str = include_str!("testdata/ccr6-type3.txt");

    /// The preview's glyphs are the PDF's: the same bitmap, size and place.
    #[test]
    fn the_bitmap_program_is_where_the_pdf_has_it() {
        let used: BTreeSet<u16> = "Dae,gx'=[-W".bytes().map(u16::from).collect();
        let pdf = load(PK, &used, 6.0, None).unwrap();
        let program = bitmap_program(PK.to_vec()).unwrap();
        let t = flashtex_display_list::resource::Type3Bitmaps::decode(&program).unwrap();
        for (code, _, proc) in &pdf.procs {
            let g = t.glyphs.iter().find(|g| g.code == *code).unwrap();
            let cm = format!("\n{} 0 0 {} {} {} cm\n", g.width, g.height, g.llx, g.lly);
            let proc = String::from_utf8_lossy(proc);
            assert!(proc.contains(&cm), "{code}: {cm} in {}", &proc[..60]);
        }
        assert_eq!(pdf.procs.len(), used.len());
    }

    #[test]
    fn type3_glyphs_are_xdvipdfmx_s() {
        let used: BTreeSet<u16> = "Dae,gx'=[-W".bytes().map(u16::from).collect();
        // 6pt in big points, as xdvipdfmx has it (dvi2pts)
        let size = 393216.0 * (25400000.0 / 473628672.0 * (72.0 / 254000.0));
        let t = load(PK, &used, size, None).unwrap();
        let mut got = String::new();
        for (code, name, proc) in &t.procs {
            got.push_str(&format!("{code} /{}\n", String::from_utf8_lossy(name)));
            let (head, rest) = match proc.windows(3).position(|w| w == b"ID ") {
                Some(k) => (&proc[..k + 3], &proc[k + 3..]),
                None => (&proc[..], &[][..]),
            };
            got.push_str(&String::from_utf8_lossy(head));
            if !rest.is_empty() {
                let end = rest.len() - b"\nEI\nQ".len();
                for b in &rest[..end] {
                    got.push_str(&format!("{b:02x}"));
                }
                got.push_str(&String::from_utf8_lossy(&rest[end..]));
            }
            got.push('\n');
        }
        let nums = |v: &[f64]| {
            v.iter()
                .map(|&x| super::super::num::fmt_num(x, 8))
                .collect::<Vec<_>>()
                .join(" ")
        };
        got.push_str(&format!(
            "Differences [{} ]\nFontBBox [{}]\nWidths [{}]\nFontMatrix {}\nFirstChar {} LastChar {}\n",
            t.differences.as_deref().unwrap_or(""),
            nums(&t.bbox),
            nums(&t.widths),
            super::super::num::fmt_num(t.scale, 7),
            t.first,
            t.last
        ));
        assert_eq!(got, WANT);
    }
}
