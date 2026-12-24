//! dvipdfmx's text positioning (`pdfdev.c`, TeX Live 2026): the motion
//! state machine that writes a run of glyphs as `x y Td[<..> k <..>]TJ`,
//! relative moves from a reference point with kerns inside one `TJ` array,
//! rather than a matrix for every glyph.
//!
//! Positions are DVI units in dvipdfmx's user space (`dvi_state.h`,
//! `-dvi_state.v`), the page's content having set its origin with
//! `1 0 0 1 72 H-72 cm`. Numbers are written as `p_dtoa` writes them, with
//! xdvipdfmx's default precision of three decimals (`-d 3`); the rounding
//! error of each `Td` is carried into the reference point (`start_string`'s
//! error correction), so that the output is the same bytes as xdvipdfmx's.
//!
//! A vertical font (`wmode` 1: a native font loaded `:vertical`, written
//! `/Identity-V`) is set by the same machine in its rotated text matrix
//! (`TEXT_WMODE_VH`, `dev_set_text_matrix`), its moves and kerns
//! counter-rotated (`start_string`, `pdf_dev_set_string`). XeTeX's XDV has
//! no direction of its own (`dir_mode` 0; pTeX's `dir` is declined where it
//! is read, [`super::page`]), so of the six angles only `TEXT_WMODE_HH` and
//! `TEXT_WMODE_VH` are met; the others are ported with them (dvipdfmx's
//! `autorotate` is on, as it always is for XeTeX).

/// `pdf_dev`'s motion states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Motion {
    /// Not in a text object.
    Graphics,
    /// After `BT`, not in a string.
    Text,
    /// In a `[<...` (or `[(...`) array.
    String,
}

/// A device font as `pdf_dev_set_font` needs it (`struct dev_font`):
/// two glyphs are of one device font when these are equal.
#[derive(Clone, Debug, PartialEq)]
pub struct DevFont {
    /// The DVI font (dvipdfmx's `font_id`): two DVI fonts sharing a
    /// resource are still two fonts to `pdf_dev_set_string`.
    pub id: u32,
    /// The number in the resource's name (`/F{res}`).
    pub res: u32,
    /// The size in DVI units (`sptsize`).
    pub size: i32,
    pub extend: f64,
    pub slant: f64,
    /// Fake bold (`2 Tr` with this line width), 0 for none.
    pub bold: f64,
    /// A composite (Type 0) font: two-byte codes in hex strings.
    pub composite: bool,
    /// A vertical font (`wmode`, `pdf_get_font_wmode`): `/Identity-V`.
    pub vertical: bool,
}

/// `TEXT_WMODE_*`: a text matrix's angle, `(vert_font << 2) | vert_dir`.
pub const TEXT_WMODE_HH: i32 = 0;
pub const TEXT_WMODE_HV: i32 = 1;
pub const TEXT_WMODE_VH: i32 = 4;
pub const TEXT_WMODE_VV: i32 = 5;
pub const TEXT_WMODE_HD: i32 = 3;
pub const TEXT_WMODE_VD: i32 = 7;

/// `ANGLE_CHANGES(m1, m2)`: whether the two angles differ by other than a
/// multiple of 5 (`HH`/`VV`, `HV`, `VH` and the down-to-up ones).
fn angle_changes(m1: i32, m2: i32) -> bool {
    (m1 - m2).abs() % 5 != 0
}

/// `ROTATE_TEXT(m)`: a text matrix other than upright.
fn rotate_text(m: i32) -> bool {
    m != TEXT_WMODE_HH && m != TEXT_WMODE_VV
}

/// `struct text_state`.
#[derive(Clone, Debug)]
struct TextState {
    font: Option<DevFont>,
    offset: i32,
    ref_x: i32,
    ref_y: i32,
    /// `matrix.slant`, `matrix.extend` and `matrix.rotate`.
    slant: f64,
    extend: f64,
    rotate: i32,
    bold_param: f64,
    /// 0: horizontal; 1 top-to-bottom, 3 bottom-to-top (pTeX).
    dir_mode: i32,
    force_reset: bool,
    is_mb: bool,
}

/// `struct pdf_dev`'s text part, for one page.
#[derive(Clone, Debug)]
pub struct Dev {
    motion: Motion,
    ts: TextState,
    dvi2pts: f64,
    precision: usize,
    min_bp_val: i32,
}

/// DVI units to bp for XeTeX's `num`/`den` (`do_scales`): the size of a
/// DVI unit at `\mag` 1000.
pub fn dvi2pts() -> f64 {
    (25_400_000.0f64 / 473_628_672.0) * (72.0 / 254_000.0)
}

const TEN_POW: [i32; 10] = [
    1, 10, 100, 1000, 10000, 100000, 1000000, 10000000, 100000000, 1000000000,
];
const TEN_POW_INV: [f64; 10] = [
    1.0,
    0.1,
    0.01,
    0.001,
    0.0001,
    0.00001,
    0.000001,
    0.0000001,
    0.00000001,
    0.000000001,
];
const DEV_PRECISION_MAX: usize = 8;

/// dpxutil's `ROUND(n, acc)`.
fn round_at(v: f64, acc: f64) -> f64 {
    (v / acc + 0.5).floor() * acc
}

/// `p_itoa`.
pub fn p_itoa(value: i32, out: &mut Vec<u8>) {
    let _ = std::io::Write::write_fmt(out, format_args!("{value}"));
}

/// `p_dtoa`: `value` with at most `prec` decimals, trailing zeros and a
/// leading zero dropped (`.5`, `-.25`), zero as `0`.
pub fn p_dtoa(value: f64, prec: usize, out: &mut Vec<u8>) {
    let start = out.len();
    let mut value = value;
    if value < 0.0 {
        value = -value;
        out.push(b'-');
    }
    let mut i = value.trunc();
    let f = value - i;
    let p = TEN_POW[prec];
    let mut g = (f * p as f64 + 0.5) as i32;
    if g == p {
        g = 0;
        i += 1.0;
    }
    if i != 0.0 {
        let _ = std::io::Write::write_fmt(out, format_args!("{i:.0}"));
    } else if g == 0 {
        out.truncate(start);
        out.push(b'0');
        return;
    }
    if g != 0 {
        out.push(b'.');
        let at = out.len();
        out.resize(at + prec, b'0');
        for j in (0..prec).rev() {
            out[at + j] = b'0' + (g % 10) as u8;
            g /= 10;
        }
        while out.last() == Some(&b'0') {
            out.pop();
        }
    }
}

impl Default for Dev {
    fn default() -> Self {
        Self::new()
    }
}

impl Dev {
    /// `pdf_init_device(dvi2pts, 3, 0)` and `pdf_dev_bop`'s text state:
    /// fonts reset, the matrix upright, no fake bold.
    pub fn new() -> Dev {
        let dvi2pts = dvi2pts();
        let precision = 3;
        let mut min_bp_val = round_at(1.0 / (TEN_POW[precision] as f64 * dvi2pts), 1.0) as i32;
        if min_bp_val < 0 {
            min_bp_val = -min_bp_val;
        }
        Dev {
            motion: Motion::Graphics,
            ts: TextState {
                font: None,
                offset: 0,
                ref_x: 0,
                ref_y: 0,
                slant: 0.0,
                extend: 1.0,
                rotate: TEXT_WMODE_HH,
                bold_param: 0.0,
                dir_mode: 0,
                force_reset: false,
                is_mb: false,
            },
            dvi2pts,
            precision,
            min_bp_val,
        }
    }

    /// In a text object (`BT` written, `ET` not yet).
    pub fn in_text(&self) -> bool {
        self.motion != Motion::Graphics
    }

    /// `dev_sprint_bp`: `value` in bp, and the rounding error in DVI units.
    fn sprint_bp(&self, out: &mut Vec<u8>, value: i32) -> i32 {
        let prec = self.precision;
        let value_in_bp = value as f64 * self.dvi2pts;
        let error_in_bp = value_in_bp - round_at(value_in_bp, TEN_POW_INV[prec]);
        let error = (error_in_bp / self.dvi2pts).round() as i32;
        p_dtoa(value_in_bp, prec, out);
        error
    }

    /// `dev_set_text_matrix`: the text matrix of angle `rotate` (a
    /// vertical font's slant negated, so that its right side is lower).
    fn set_text_matrix(
        &mut self,
        out: &mut Vec<u8>,
        xpos: i32,
        ypos: i32,
        slant: f64,
        extend: f64,
        rotate: i32,
    ) {
        let (a, b, c, d) = match rotate {
            // vertical font
            TEXT_WMODE_VH => (slant, 1.0, -extend, 0.0),
            // horizontal font
            TEXT_WMODE_HV => (0.0, -extend, 1.0, -slant),
            // vertical font
            TEXT_WMODE_VV => (1.0, -slant, 0.0, extend),
            // horizontal font
            TEXT_WMODE_HD => (0.0, extend, -1.0, slant),
            // vertical font
            TEXT_WMODE_VD => (-1.0, slant, 0.0, -extend),
            // TEXT_WMODE_HH: horizontal font
            _ => (extend, 0.0, slant, 1.0),
        };
        let prec2 = (self.precision + 2).min(DEV_PRECISION_MAX);
        let prec0 = self.precision.max(2);
        out.push(b' ');
        for v in [a, b, c, d] {
            p_dtoa(v, prec2, out);
            out.push(b' ');
        }
        p_dtoa(xpos as f64 * self.dvi2pts, prec0, out);
        out.push(b' ');
        p_dtoa(ypos as f64 * self.dvi2pts, prec0, out);
        out.extend_from_slice(b" Tm");
        self.ts.ref_x = xpos;
        self.ts.ref_y = ypos;
        self.ts.slant = slant;
        self.ts.extend = extend;
        self.ts.rotate = rotate;
    }

    /// `reset_text_state`: `BT`, and the line matrix when the font is
    /// slanted, extended or rotated.
    fn reset_text_state(&mut self, out: &mut Vec<u8>) {
        out.extend_from_slice(b" BT");
        if self.ts.force_reset
            || self.ts.slant != 0.0
            || self.ts.extend != 1.0
            || rotate_text(self.ts.rotate)
        {
            let (s, e, r) = (self.ts.slant, self.ts.extend, self.ts.rotate);
            self.set_text_matrix(out, 0, 0, s, e, r);
        }
        self.ts.ref_x = 0;
        self.ts.ref_y = 0;
        self.ts.offset = 0;
        self.ts.force_reset = false;
    }

    fn close_string(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(if self.ts.is_mb { b">]TJ" } else { b")]TJ" });
    }

    /// `pdf_dev_text_mode`.
    fn text_mode(&mut self, out: &mut Vec<u8>) {
        match self.motion {
            Motion::Text => {}
            Motion::String => self.close_string(out),
            Motion::Graphics => self.reset_text_state(out),
        }
        self.motion = Motion::Text;
        self.ts.offset = 0;
    }

    /// `pdf_dev_set_rule`: a rule whose smaller side is at most 5 bp is a
    /// line along its longer side, any other a filled rectangle. Returns
    /// the offset of the operator that paints it (`f` or `S`).
    pub fn set_rule(
        &mut self,
        out: &mut Vec<u8>,
        xpos: i32,
        ypos: i32,
        width: i32,
        height: i32,
    ) -> usize {
        self.graphics_mode(out);
        out.extend_from_slice(b" q ");
        let width_in_bp = width.min(height) as f64 * self.dvi2pts;
        let paint;
        if !(0.0..=5.0).contains(&width_in_bp) {
            for v in [xpos, ypos, width, height] {
                p_dtoa(self.dvi2pts * v as f64, self.precision, out);
                out.push(b' ');
            }
            out.extend_from_slice(b"re ");
            paint = out.len();
            out.push(b'f');
        } else {
            let (w, p0, p1) = if width > height {
                let y = ypos.wrapping_add(height / 2);
                (height, (xpos, y), (xpos.wrapping_add(width), y))
            } else {
                let x = xpos.wrapping_add(width / 2);
                (width, (x, ypos), (x, ypos.wrapping_add(height)))
            };
            // `dev_sprint_line`
            p_dtoa(
                w as f64 * self.dvi2pts,
                (self.precision + 1).min(DEV_PRECISION_MAX),
                out,
            );
            out.extend_from_slice(b" w ");
            for (v, op) in [
                (p0.0, None),
                (p0.1, Some(b'm')),
                (p1.0, None),
                (p1.1, Some(b'l')),
            ] {
                self.sprint_bp(out, v);
                out.push(b' ');
                if let Some(op) = op {
                    out.push(op);
                    out.push(b' ');
                }
            }
            paint = out.len();
            out.push(b'S');
        }
        out.extend_from_slice(b" Q");
        paint
    }

    /// `pdf_dev_graphics_mode`: end the string and the text object.
    pub fn graphics_mode(&mut self, out: &mut Vec<u8>) {
        match self.motion {
            Motion::Graphics => {}
            Motion::String | Motion::Text => {
                if self.motion == Motion::String {
                    self.close_string(out);
                }
                if self.ts.bold_param != 0.0 {
                    // fake bold's `2 Tr` is still in effect
                    out.extend_from_slice(b" 0 Tr");
                    self.ts.bold_param = 0.0;
                }
                out.extend_from_slice(b" ET");
                self.ts.force_reset = false;
                self.ts.font = None;
            }
        }
        self.motion = Motion::Graphics;
    }

    /// `start_string`: the move to (xpos, ypos) from the reference point,
    /// in the text matrix of angle `rotate` (its inverse applied), its
    /// rounding error, in device space, kept in the reference point.
    #[allow(clippy::too_many_arguments)]
    fn start_string(
        &mut self,
        out: &mut Vec<u8>,
        xpos: i32,
        ypos: i32,
        slant: f64,
        extend: f64,
        rotate: i32,
    ) {
        let delx = xpos.wrapping_sub(self.ts.ref_x);
        let dely = ypos.wrapping_sub(self.ts.ref_y);
        let (error_delx, error_dely);
        out.push(b' ');
        match rotate {
            TEXT_WMODE_VH => {
                // vertical font in horizontal mode: rot = +90
                let desired_delx = dely;
                let desired_dely = (-(delx as f64 - dely as f64 * slant) / extend) as i32;
                error_dely = self.sprint_bp(out, desired_delx);
                out.push(b' ');
                error_delx = -self.sprint_bp(out, desired_dely);
            }
            TEXT_WMODE_HV => {
                // horizontal font in vertical mode: rot = -90
                let desired_delx = (-(dely as f64 + delx as f64 * slant) / extend) as i32;
                let desired_dely = delx;
                error_dely = -self.sprint_bp(out, desired_delx);
                out.push(b' ');
                error_delx = self.sprint_bp(out, desired_dely);
            }
            TEXT_WMODE_VV => {
                // vertical font in vertical mode
                let desired_delx = delx;
                let desired_dely = ((dely as f64 + delx as f64 * slant) / extend) as i32;
                error_delx = self.sprint_bp(out, desired_delx);
                out.push(b' ');
                error_dely = self.sprint_bp(out, desired_dely);
            }
            TEXT_WMODE_HD => {
                // horizontal font in down-to-up mode: rot = +90
                let desired_delx = -((-(dely as f64 + delx as f64 * slant) / extend) as i32);
                let desired_dely = delx.wrapping_neg();
                error_dely = -self.sprint_bp(out, desired_delx);
                out.push(b' ');
                error_delx = -self.sprint_bp(out, desired_dely);
            }
            TEXT_WMODE_VD => {
                // vertical font in down-to-up mode: rot = 180
                let desired_delx = delx.wrapping_neg();
                let desired_dely = -(((dely as f64 + delx as f64 * slant) / extend) as i32);
                error_delx = -self.sprint_bp(out, desired_delx);
                out.push(b' ');
                error_dely = -self.sprint_bp(out, desired_dely);
            }
            _ => {
                // TEXT_WMODE_HH: horizontal font in horizontal mode
                let desired_delx = ((delx as f64 - dely as f64 * slant) / extend) as i32;
                let desired_dely = dely;
                error_delx = self.sprint_bp(out, desired_delx);
                out.push(b' ');
                error_dely = self.sprint_bp(out, desired_dely);
            }
        }
        out.extend_from_slice(if self.ts.is_mb { b" Td[<" } else { b" Td[(" });
        // error correction
        self.ts.ref_x = xpos.wrapping_sub(error_delx);
        self.ts.ref_y = ypos.wrapping_sub(error_dely);
        self.ts.offset = 0;
    }

    /// `pdf_dev_string_mode`.
    #[allow(clippy::too_many_arguments)]
    fn string_mode(
        &mut self,
        out: &mut Vec<u8>,
        xpos: i32,
        ypos: i32,
        slant: f64,
        extend: f64,
        rotate: i32,
    ) {
        match self.motion {
            Motion::String => {}
            Motion::Graphics | Motion::Text => {
                if self.motion == Motion::Graphics {
                    self.reset_text_state(out);
                }
                if self.ts.force_reset {
                    self.set_text_matrix(out, xpos, ypos, slant, extend, rotate);
                    out.extend_from_slice(if self.ts.is_mb { b"[<" } else { b"[(" });
                    self.ts.force_reset = false;
                } else {
                    self.start_string(out, xpos, ypos, slant, extend, rotate);
                }
            }
        }
        self.motion = Motion::String;
    }

    /// `pdf_dev_reset_fonts(0)`, which dvipdfmx's own `Q` calls
    /// (`pdf_dev_grestore`): no font, the matrix upright.
    pub fn reset_fonts(&mut self) {
        self.ts.font = None;
        self.ts.slant = 0.0;
        self.ts.extend = 1.0;
        self.ts.rotate = TEXT_WMODE_HH;
        self.ts.is_mb = false;
    }

    /// `pdf_dev_set_dirmode`: the writing direction (0 horizontal, 1
    /// top-to-bottom, 3 bottom-to-top), and the angle it makes with the
    /// current font's mode, which `dvi_pop` sets again: with no current
    /// font the angle is upright. XeTeX's pages are all direction 0
    /// (pTeX's `dir` is declined), so only the tests set another.
    pub fn set_dirmode(&mut self, text_dir: i32) {
        let vert_font = i32::from(self.ts.font.as_ref().is_some_and(|f| f.vertical));
        // autorotate
        let text_rotate = (vert_font << 2) | text_dir;
        if self.ts.font.is_some() && angle_changes(text_rotate, self.ts.rotate) {
            self.ts.force_reset = true;
        }
        self.ts.rotate = text_rotate;
        self.ts.dir_mode = text_dir;
    }

    /// `pdf_dev_set_font`: `/F{res} size Tf`, and fake bold's `Tr`.
    fn set_font(&mut self, out: &mut Vec<u8>, font: &DevFont) {
        // text_mode() must come before is_mb changes
        self.text_mode(out);
        self.ts.is_mb = font.composite;
        // autorotate: the direction's angle
        let text_rotate = (i32::from(font.vertical) << 2) | self.ts.dir_mode;
        if font.slant != self.ts.slant
            || font.extend != self.ts.extend
            || angle_changes(text_rotate, self.ts.rotate)
        {
            self.ts.force_reset = true;
        }
        self.ts.slant = font.slant;
        self.ts.extend = font.extend;
        self.ts.rotate = text_rotate;
        let font_scale = font.size as f64 * self.dvi2pts;
        out.extend_from_slice(b" /F");
        let _ = std::io::Write::write_fmt(out, format_args!("{}", font.res));
        out.push(b' ');
        p_dtoa(font_scale, (self.precision + 1).min(DEV_PRECISION_MAX), out);
        out.extend_from_slice(b" Tf");
        if font.bold > 0.0 || font.bold != self.ts.bold_param {
            if font.bold <= 0.0 {
                out.extend_from_slice(b" 0 Tr");
            } else {
                let _ = std::io::Write::write_fmt(out, format_args!(" 2 Tr {:.6} w", font.bold));
            }
        }
        self.ts.bold_param = font.bold;
        self.ts.font = Some(font.clone());
    }

    /// `pdf_dev_set_string`: the string `code` (a glyph's code, one byte
    /// for a simple font, two for a composite one) of `font` at (xpos,
    /// ypos), `width` its advance (DVI units). Returns the offset in `out`
    /// where the code is written (in its string).
    pub fn set_string(
        &mut self,
        out: &mut Vec<u8>,
        xpos: i32,
        ypos: i32,
        code: &[u8],
        width: i32,
        font: &DevFont,
    ) -> usize {
        if self.ts.font.as_ref() != Some(font) {
            self.set_font(out, font);
        }
        let text_xorigin = self.ts.ref_x;
        let text_yorigin = self.ts.ref_y;
        let (delh, delv) = match self.ts.dir_mode {
            // left-to-right
            0 => (
                text_xorigin.wrapping_add(self.ts.offset).wrapping_sub(xpos),
                ypos.wrapping_sub(text_yorigin),
            ),
            // top-to-bottom
            1 => (
                ypos.wrapping_sub(text_yorigin).wrapping_add(self.ts.offset),
                xpos.wrapping_sub(text_xorigin),
            ),
            // bottom-to-top
            _ => (
                ypos.wrapping_add(text_yorigin).wrapping_add(self.ts.offset),
                xpos.wrapping_add(text_xorigin),
            ),
        };
        // white space of more than 3 em ends the string
        let word_space_max = (3.0 * font.extend * font.size as f64) as i32;
        let kern = if self.ts.force_reset
            || (delv as i64).abs() > self.min_bp_val as i64
            || (delh as i64).abs() > word_space_max as i64
        {
            self.text_mode(out);
            0
        } else {
            (1000.0 / font.extend * delh as f64 / font.size as f64) as i32
        };
        if self.motion != Motion::String {
            let rotate = self.ts.rotate;
            self.string_mode(out, xpos, ypos, font.slant, font.extend, rotate);
        } else if kern != 0 {
            self.ts.offset -= (kern as f64 * font.extend * (font.size as f64 / 1000.0)) as i32;
            out.push(if self.ts.is_mb { b'>' } else { b')' });
            // a vertical font's kern is along its own (downward) axis
            p_itoa(if font.vertical { -kern } else { kern }, out);
            out.push(if self.ts.is_mb { b'<' } else { b'(' });
        }
        let at = out.len();
        if self.ts.is_mb {
            for &b in code {
                let (first, second) = (b >> 4, b & 0x0f);
                out.push(if first >= 10 {
                    first + b'W'
                } else {
                    first + b'0'
                });
                out.push(if second >= 10 {
                    second + b'W'
                } else {
                    second + b'0'
                });
            }
        } else {
            escape_str(code, out);
        }
        self.ts.offset = self.ts.offset.wrapping_add(width);
        at
    }
}

/// `pdfobj_escape_str`: a literal string's bytes, three octal digits for
/// a byte outside 32..126.
pub fn escape_str(s: &[u8], out: &mut Vec<u8>) {
    for &ch in s {
        if !(32..=126).contains(&ch) {
            let _ = std::io::Write::write_fmt(out, format_args!("\\{ch:03o}"));
        } else {
            match ch {
                b'(' | b')' | b'\\' => {
                    out.push(b'\\');
                    out.push(ch);
                }
                _ => out.push(ch),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dtoa(v: f64, p: usize) -> String {
        let mut o = Vec::new();
        p_dtoa(v, p, &mut o);
        String::from_utf8(o).unwrap()
    }

    #[test]
    fn numbers_are_written_as_p_dtoa_writes_them() {
        assert_eq!(dtoa(0.0, 3), "0");
        assert_eq!(dtoa(-0.0001, 3), "0");
        assert_eq!(dtoa(0.5, 3), ".5");
        assert_eq!(dtoa(-0.25, 3), "-.25");
        assert_eq!(dtoa(76.7124, 3), "76.712");
        assert_eq!(dtoa(9.99960, 3), "10");
        assert_eq!(dtoa(9.96264, 4), "9.9626");
        assert_eq!(dtoa(720.0, 3), "720");
    }

    #[test]
    fn a_run_is_one_tj_array_with_kerns() {
        let mut d = Dev::new();
        let f = DevFont {
            id: 0,
            res: 1,
            size: 655360,
            extend: 1.0,
            slant: 0.0,
            bold: 0.0,
            composite: true,
            vertical: false,
        };
        let mut o = Vec::new();
        // two glyphs 5pt wide, the second 1pt further than the advance
        d.set_string(&mut o, 0, 0, &[0, 0x3e], 327680, &f);
        d.set_string(&mut o, 327680 + 65536, 0, &[0, 0x32], 327680, &f);
        // a new line: past the reference point's vertical slack
        d.set_string(&mut o, 0, -786432, &[0, 0x48], 327680, &f);
        d.graphics_mode(&mut o);
        assert_eq!(
            String::from_utf8(o).unwrap(),
            " BT /F1 9.9626 Tf 0 0 Td[<003e>-100<0032>]TJ 0 -11.955 Td[<0048>]TJ ET"
        );
    }

    fn font(res: u32, vertical: bool) -> DevFont {
        DevFont {
            id: res,
            res,
            size: 655360,
            extend: 1.0,
            slant: 0.0,
            bold: 0.0,
            composite: true,
            vertical,
        }
    }

    fn run(d: &mut Dev, glyphs: &[(i32, i32, &DevFont)]) -> String {
        let mut o = Vec::new();
        for (k, &(x, y, f)) in glyphs.iter().enumerate() {
            d.set_string(&mut o, x, y, &[0, 0x10 + k as u8], 655360, f);
        }
        d.graphics_mode(&mut o);
        String::from_utf8(o).unwrap()
    }

    #[test]
    fn a_vertical_font_turns_the_text_matrix_and_negates_its_kerns() {
        // (TEXT_WMODE_VH: XeTeX's pages are direction 0, a vertical
        // font's run goes along x and its glyphs are turned +90 degrees)
        let (v, h) = (font(1, true), font(2, false));
        let mut d = Dev::new();
        assert_eq!(
            run(
                &mut d,
                &[
                    (0, 0, &v),
                    // the advance on: one string
                    (655360, 0, &v),
                    // 1pt more: the kern moves down the line, positive
                    (2 * 655360 + 65536, 0, &v),
                    // a horizontal font: the angle changes, a new matrix
                    (4 * 655360, 0, &h),
                    // and back
                    (6 * 655360, 0, &v),
                ]
            ),
            " BT /F1 9.9626 Tf 0 1 -1 0 0 0 Tm[<00100011>100<0012>]TJ \
             /F2 9.9626 Tf 1 0 0 1 39.851 0 Tm[<0013>]TJ \
             /F1 9.9626 Tf 0 1 -1 0 59.776 0 Tm[<0014>]TJ ET"
        );
    }

    #[test]
    fn a_vertical_line_moves_in_the_turned_text_space() {
        // the next line, 12pt down the page and 3pt across: Td's operands
        // are text space's, rotated back (start_string's VH case), and a
        // slanted, extended font's matrix is [slant 1 -extend 0]
        let mut v = font(1, true);
        let mut d = Dev::new();
        assert_eq!(
            run(&mut d, &[(0, 0, &v), (196608, -786432, &v)]),
            " BT /F1 9.9626 Tf 0 1 -1 0 0 0 Tm[<0010>]TJ -11.955 -2.989 Td[<0011>]TJ ET"
        );
        v.extend = 0.9;
        v.slant = 0.2;
        let mut d = Dev::new();
        assert_eq!(
            run(&mut d, &[(0, 0, &v), (196608, -786432, &v)]),
            " BT /F1 9.9626 Tf .2 1 -.9 0 0 0 Tm[<0010>]TJ -11.955 -5.978 Td[<0011>]TJ ET"
        );
    }

    #[test]
    fn a_restored_graphics_state_starts_the_vertical_matrix_again() {
        // `Q` (pdf_dev_reset_fonts): the text matrix is upright again, so
        // the next vertical glyph gets its own `Tm` after `BT`
        let v = font(1, true);
        let mut d = Dev::new();
        let mut o = run(&mut d, &[(0, 0, &v)]);
        d.reset_fonts();
        o += &run(&mut d, &[(655360, 0, &v)]);
        assert_eq!(
            o,
            " BT /F1 9.9626 Tf 0 1 -1 0 0 0 Tm[<0010>]TJ ET \
             BT /F1 9.9626 Tf 0 1 -1 0 9.963 0 Tm[<0010>]TJ ET"
        );
    }

    #[test]
    fn the_writing_directions_dvipdfmx_has_for_ptex() {
        // pdf_dev_set_dirmode: direction 1 (top to bottom) makes a
        // horizontal font's matrix turn -90 (HV, written at `BT`, before
        // the font) and a vertical font's stay upright (VV), whose kerns
        // go down the page
        let (v, h) = (font(1, true), font(2, false));
        let mut d = Dev::new();
        d.set_dirmode(1);
        assert_eq!(
            run(&mut d, &[(0, 0, &h), (0, -655360, &h)]),
            " BT 0 -1 1 0 0 0 Tm /F2 9.9626 Tf 0 0 Td[<00100011>]TJ ET"
        );
        let mut d = Dev::new();
        d.set_dirmode(1);
        assert_eq!(
            run(&mut d, &[(0, 0, &v), (0, -655360 - 65536, &v)]),
            " BT 0 -1 1 0 0 0 Tm /F1 9.9626 Tf 1 0 0 1 0 0 Tm[<0010>100<0011>]TJ ET"
        );
    }

    #[test]
    fn a_thin_rule_is_a_line_and_a_thick_one_a_rectangle() {
        let mut d = Dev::new();
        let mut o = Vec::new();
        // \rule{100pt}{0.4pt}, then a 10pt square
        d.set_rule(&mut o, 0, 0, 6553600, 26214);
        d.set_rule(&mut o, 0, 0, 655360, 655360);
        assert_eq!(
            String::from_utf8(o).unwrap(),
            " q .3985 w 0 .199 m 99.626 .199 l S Q q 0 0 9.963 9.963 re f Q"
        );
    }
}
