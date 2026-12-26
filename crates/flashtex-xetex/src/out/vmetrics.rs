//! The vertical metrics of a native font loaded `:vertical`, as xdvipdfmx
//! (TeX Live 2026's dvipdfm-x 20260317, third_party/dvipdfmx has the pin)
//! reads and writes them:
//!
//! * each glyph's advance, by which the device moves along the line
//!   (dvi.c's `dvi_locate_native_font`: `vmtx` when the font has one,
//!   else `hmtx`);
//! * the CIDFont's `/DW2` and `/W2` (`add_CIDVMetrics`, cidtype0.c, for
//!   CFF outlines, only with a `VORG` table; `add_TTCIDVMetrics`,
//!   cidtype2.c, with `tt_build_tables`' vertical metrics, tt_glyf.c, for
//!   TrueType outlines), from the `vhea`, `vmtx`, `VORG` and `OS/2`
//!   tables as tt_table.c reads them;
//! * and from those, what a PDF viewer makes of a glyph in `/Identity-V`
//!   (PDF 32000-1 §9.7.4.3): its vertical displacement `w1y` and its
//!   position vector `v`, from the glyph's own `/W2` entry or else from
//!   `/DW2` and half its horizontal width. The display list puts the glyph
//!   at its horizontal origin, the text position less `v` ([`super::page`],
//!   [`super::viewer`]).
//!
//! A function of the font program and face only, read once per face
//! ([`super::fonts::FaceData::vmetrics`]), and only for a vertical font.

use super::num::fmt_num;
use super::tounicode::table;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

fn rd16(d: &[u8], o: usize) -> Option<u16> {
    d.get(o..o + 2).map(|s| u16::from_be_bytes([s[0], s[1]]))
}

fn rd32(d: &[u8], o: usize) -> Option<u32> {
    d.get(o..o + 4)
        .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

/// What a face's tables say of its vertical metrics.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VMetrics {
    pub upm: u16,
    /// CFF outlines (`add_CIDVMetrics`), else TrueType
    /// (`add_TTCIDVMetrics`).
    pub cff: bool,
    /// `hmtx` advance of each glyph.
    hmtx: Vec<u16>,
    /// `vmtx` (advance height, top side bearing) of each glyph, when the
    /// face has `vhea` and `vmtx`.
    vmtx: Option<Vec<(u16, i16)>>,
    /// `VORG`: its default vertical origin and its glyphs' own.
    vorg: Option<(i16, Vec<(u16, i16)>)>,
    /// An `OS/2` table is there.
    has_os2: bool,
    /// `tt_read_os2__table`'s `sTypoAscender` and `sTypoDescender` (880
    /// and -120 without an `OS/2` table; 0 in one too short to have them).
    typo: (i16, i16),
    /// TrueType outlines: each glyph's `glyf` yMax and whether it has
    /// outline data (`tt_build_tables` reads a glyph's bounding box only
    /// then).
    glyf: Option<Vec<Option<i16>>>,
}

/// `tt_read_longMetrics`: `n` glyphs' (advance, side bearing) from a
/// `hmtx` or `vmtx` table with `long` long metrics, a glyph past them
/// repeating the last advance (and past the side bearings, the last one).
fn long_metrics(t: &[u8], n: usize, long: usize) -> Vec<(u16, i16)> {
    let ex = (t.len().saturating_sub(long * 4)) / 2;
    let mut m = Vec::with_capacity(n);
    let (mut adv, mut sb) = (0u16, 0i16);
    let mut at = 0usize;
    for g in 0..n {
        if g < long {
            adv = rd16(t, at).unwrap_or(0);
            at += 2;
        }
        if g < long + ex {
            sb = rd16(t, at).unwrap_or(0) as i16;
            at += 2;
        }
        m.push((adv, sb));
    }
    m
}

impl VMetrics {
    /// Face `index` of `program`, whose glyphs advance by `hmtx`.
    pub fn read(program: &[u8], index: u32, upm: u16, hmtx: &[u16], cff: bool) -> VMetrics {
        let n = hmtx.len();
        let t = |tag: &[u8; 4]| table(program, index, tag);
        // `tt_read_vhea_table`: numOfLongVerMetrics at 34; the side
        // bearings, the rest of `vmtx`
        let vmtx = match (t(b"vhea"), t(b"vmtx")) {
            (Some(vhea), Some(vmtx)) => {
                let long = rd16(vhea, 34).unwrap_or(0) as usize;
                Some(long_metrics(vmtx, n, long))
            }
            _ => None,
        };
        // `tt_read_VORG_table` (version 1.0 only; dvipdfmx stops on another)
        let vorg = t(b"VORG").and_then(|v| {
            if rd16(v, 0)? != 1 || rd16(v, 2)? != 0 {
                return None;
            }
            let default = rd16(v, 4)? as i16;
            let k = rd16(v, 6)? as usize;
            let mut m = Vec::with_capacity(k);
            for i in 0..k {
                let o = 8 + 4 * i;
                m.push((rd16(v, o)?, rd16(v, o + 2)? as i16));
            }
            Some((default, m))
        });
        let os2 = t(b"OS/2");
        let typo = match os2 {
            Some(o) if o.len() >= 78 => (
                rd16(o, 68).unwrap_or(0) as i16,
                rd16(o, 70).unwrap_or(0) as i16,
            ),
            Some(_) => (0, 0),
            None => (880, -120),
        };
        let glyf = (!cff).then(|| glyf_ymax(program, index, n));
        VMetrics {
            upm: upm.max(1),
            cff,
            hmtx: hmtx.to_vec(),
            vmtx,
            vorg,
            has_os2: os2.is_some(),
            typo,
            glyf,
        }
    }

    /// Each glyph's advance as `dvi_locate_native_font` reads it for a
    /// vertical font (font units): `vmtx`'s, when the face has one.
    pub fn dvi_advances(&self) -> Option<Vec<u16>> {
        self.vmtx
            .as_ref()
            .map(|m| m.iter().map(|&(a, _)| a).collect())
    }

    fn hmtx(&self, g: u16) -> u16 {
        self.hmtx.get(g as usize).copied().unwrap_or(0)
    }

    /// `PDFUNIT`: font units in thousandths of an em, rounded.
    fn pdfunit(&self, v: f64) -> f64 {
        (1000.0 * v / self.upm as f64 + 0.5).floor()
    }

    /// The `/DW2` defaults (vertical origin, advance height) and each
    /// glyph's own `/W2` values (advance height, origin x, origin y), in
    /// thousandths of an em; `None` where the CIDFont has none (CFF
    /// outlines without `VORG`, `add_CIDVMetrics`).
    fn defaults(&self) -> Option<(f64, f64)> {
        if self.cff {
            let (vorg_default, _) = self.vorg.as_ref()?;
            // (sic: `add_CIDVMetrics` reads `OS/2` only when the font
            // has none, its defaults, and otherwise takes an em)
            if !self.has_os2 {
                let (a, d) = self.typo;
                Some((self.pdfunit(a as f64), self.pdfunit(a as f64 - d as f64)))
            } else {
                Some((self.pdfunit(*vorg_default as f64), 1000.0))
            }
        } else {
            // `tt_build_tables`: default_advh and default_tsb from `OS/2`
            let (a, d) = self.typo;
            let advh = a as i32 - d as i32;
            let tsb = advh - a as i32;
            Some((self.pdfunit((advh - tsb) as f64), self.pdfunit(advh as f64)))
        }
    }

    /// Glyph `g`'s `(advance height, vertOriginX, vertOriginY)` as
    /// `add_CIDVMetrics` or `add_TTCIDVMetrics` computes them.
    fn glyph(&self, g: u16) -> (f64, f64, f64) {
        let (dvy, dadv) = self.defaults().unwrap_or((880.0, 1000.0));
        if self.cff {
            let adv = match &self.vmtx {
                Some(m) => self.pdfunit(m.get(g as usize).map_or(0, |e| e.0) as f64),
                None => dadv,
            };
            let vx = self.pdfunit(self.hmtx(g) as f64 * 0.5);
            let mut vy = dvy;
            if let Some((_, m)) = &self.vorg {
                for &(gid, y) in m {
                    if g < gid {
                        break;
                    }
                    if g == gid {
                        vy = self.pdfunit(y as f64);
                    }
                }
            }
            (adv, vx, vy)
        } else {
            let (a, d) = self.typo;
            let default_advh = a as i32 - d as i32;
            let default_tsb = default_advh - a as i32;
            let ury = self
                .glyf
                .as_ref()
                .and_then(|y| y.get(g as usize).copied().flatten());
            let (advh, tsb) = match &self.vmtx {
                Some(m) => {
                    let (adv, tsb) = m.get(g as usize).copied().unwrap_or((0, 0));
                    (adv as i32, tsb as i32)
                }
                None => match ury {
                    // vertOriginY == sTypoAscender
                    Some(y) => (default_advh, default_advh - default_tsb - y as i32),
                    None => (default_advh, default_tsb),
                },
            };
            let ury = ury.unwrap_or(0) as i32;
            (
                self.pdfunit(advh as f64),
                self.pdfunit(0.5 * self.hmtx(g) as f64),
                self.pdfunit((tsb + ury) as f64),
            )
        }
    }

    /// The CIDFont's `/DW2` and `/W2` (`c c w1y vx vy` for each CID whose
    /// metrics are not the defaults), as xdvipdfmx writes them, for the
    /// CIDs `by_code` (CID to glyph id) the font draws. CFF outlines also
    /// have `.notdef`'s (`add_CIDVMetrics` goes through the CIDs from 0);
    /// TrueType outlines the used ones only.
    pub fn dw2_w2(&self, by_code: &BTreeMap<u16, u16>) -> (Option<String>, Option<String>) {
        let Some((dvy, dadv)) = self.defaults() else {
            return (None, None);
        };
        let mut w2 = String::new();
        // (CID 0 is `.notdef`, glyph 0, whatever glyph the page drew as
        // CID 0: one past the font's last glyph has no CID)
        let notdef = self.cff.then_some((0u16, 0u16));
        let cids = by_code
            .iter()
            .map(|(&c, &g)| (c, g))
            .filter(|&(c, _)| !(self.cff && c == 0));
        for (c, g) in notdef.into_iter().chain(cids) {
            if c != 0 && g == 0 {
                continue;
            }
            let (adv, vx, vy) = self.glyph(g);
            if vy != dvy || adv != dadv {
                let _ = write!(
                    w2,
                    " {c} {c} {} {} {}",
                    fmt_num(-adv, 8),
                    fmt_num(vx, 8),
                    fmt_num(vy, 8)
                );
            }
        }
        let dw2 = (dvy != 880.0 || dadv != 1000.0)
            .then(|| format!("[{} {}]", fmt_num(dvy, 8), fmt_num(-dadv, 8)));
        let w2 = (!w2.is_empty()).then(|| format!("[{w2} ]"));
        (dw2, w2)
    }

    /// What a viewer makes of glyph `g` in this font's vertical CIDFont:
    /// `(w1y, vx, vy)`, its vertical displacement and its position
    /// vector, in thousandths of an em, from its own `/W2` entry or else
    /// `/DW2` (whose default is `[880 -1000]`) and half its horizontal
    /// width `w0` (its `/W` or `/DW` entry, the `PDFUNIT` of its
    /// advance). `has_vmetrics`: the CIDFont has `/DW2` and `/W2`
    /// (`cid.need_vmetrics`).
    pub fn position(&self, g: u16, has_vmetrics: bool) -> (f64, f64, f64) {
        let w0 = self.pdfunit(self.hmtx(g) as f64);
        let defaults = if has_vmetrics { self.defaults() } else { None };
        let Some((dvy, dadv)) = defaults else {
            return (-1000.0, w0 / 2.0, 880.0);
        };
        let (adv, vx, vy) = self.glyph(g);
        if vy != dvy || adv != dadv {
            (-adv, vx, vy)
        } else {
            (-dadv, w0 / 2.0, dvy)
        }
    }
}

/// Each glyph's `glyf` yMax, `None` for a glyph with no outline data.
fn glyf_ymax(program: &[u8], index: u32, n: usize) -> Vec<Option<i16>> {
    let (Some(head), Some(loca), Some(glyf)) = (
        table(program, index, b"head"),
        table(program, index, b"loca"),
        table(program, index, b"glyf"),
    ) else {
        return vec![None; n];
    };
    let long = rd16(head, 50) == Some(1);
    let at = |g: usize| -> Option<(usize, usize)> {
        let (s, e) = if long {
            (rd32(loca, 4 * g)?, rd32(loca, 4 * g + 4)?)
        } else {
            (
                2 * rd16(loca, 2 * g)? as u32,
                2 * rd16(loca, 2 * g + 2)? as u32,
            )
        };
        Some((s as usize, e as usize))
    };
    (0..n)
        .map(|g| {
            let (s, e) = at(g)?;
            if e <= s {
                return None;
            }
            rd16(glyf, s + 8).map(|v| v as i16)
        })
        .collect()
}

/// The glyphs `used` with their CIDs, for [`VMetrics::dw2_w2`].
pub fn by_code(used: &BTreeSet<u16>, code_of: impl Fn(u16) -> u16) -> BTreeMap<u16, u16> {
    used.iter().map(|&g| (code_of(g), g)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vm(cff: bool) -> VMetrics {
        VMetrics {
            upm: 1000,
            cff,
            hmtx: vec![500, 1000, 1000, 600],
            vmtx: Some(vec![(1000, 100), (1000, 120), (900, 50), (1000, 0)]),
            vorg: cff.then(|| (880, vec![(2, 860)])),
            has_os2: true,
            typo: (880, -120),
            glyf: (!cff).then(|| vec![Some(700), Some(760), None, Some(880)]),
        }
    }

    #[test]
    fn cff_w2_has_the_glyphs_unlike_the_default() {
        let v = vm(true);
        let used: BTreeMap<u16, u16> = [(1, 1), (2, 2)].into_iter().collect();
        // VORG's default is 880 and the em 1000: no /DW2; glyph 2 has its
        // own origin and advance, .notdef (CID 0) is the default
        let (dw2, w2) = v.dw2_w2(&used);
        assert_eq!(dw2, None);
        assert_eq!(w2.as_deref(), Some("[ 2 2 -900 500 860 ]"));
        assert_eq!(v.position(1, true), (-1000.0, 500.0, 880.0));
        assert_eq!(v.position(2, true), (-900.0, 500.0, 860.0));
        // without a vertical Type 0 font on the CIDFont: the PDF's defaults
        assert_eq!(v.position(2, false), (-1000.0, 500.0, 880.0));
    }

    #[test]
    fn a_cff_font_without_vorg_has_no_vertical_metrics() {
        let mut v = vm(true);
        v.vorg = None;
        let used: BTreeMap<u16, u16> = [(2, 2)].into_iter().collect();
        assert_eq!(v.dw2_w2(&used), (None, None));
        assert_eq!(v.position(3, true), (-1000.0, 300.0, 880.0));
    }

    #[test]
    fn truetype_origins_are_the_top_side_bearing_over_the_glyph() {
        let v = vm(false);
        let used: BTreeMap<u16, u16> = [(0, 0), (1, 1), (3, 3)].into_iter().collect();
        // .notdef: 100 + 700; glyph 1: 120 + 760 = 880 (the default);
        // glyph 3: 0 + 880
        let (dw2, w2) = v.dw2_w2(&used);
        assert_eq!(dw2, None);
        assert_eq!(w2.as_deref(), Some("[ 0 0 -1000 250 800 ]"));
        assert_eq!(v.position(3, true), (-1000.0, 300.0, 880.0));
    }

    #[test]
    fn a_truetype_font_without_vmtx_uses_its_typographic_extent() {
        let mut v = vm(false);
        v.vmtx = None;
        v.typo = (760, -240);
        let used: BTreeMap<u16, u16> = [(1, 1), (2, 2)].into_iter().collect();
        // a glyph with an outline: its origin the ascender; one without:
        // -descender
        let (dw2, w2) = v.dw2_w2(&used);
        assert_eq!(dw2.as_deref(), Some("[760 -1000]"));
        assert_eq!(w2.as_deref(), Some("[ 2 2 -1000 500 240 ]"));
    }
}
