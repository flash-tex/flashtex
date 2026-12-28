//! dvipdfmx's PostScript interpreter (mpost.c's `mp_parse_body` and
//! `do_operator`, drawing through pdfdraw.c's path and graphics state).
//! It runs in two places:
//!
//! - MetaPost pictures: xdvipdfmx draws one itself (pdfximage.c's
//!   `check_for_mp`, mpost.c's `mps_include_page`), interpreting the
//!   PostScript MetaPost writes into a form, in the picture's own
//!   coordinates, with its `%%BoundingBox` as the form's box. The form is
//!   handed to the image loader as a one-page PDF whose page is that box
//!   and that content ([`form`]).
//!   A picture with text is drawn by the page builder instead, which has
//!   the document's fonts ([`super::psinline`]).
//! - Inline PostScript, the `ps:` and `" ` specials (spc_dvips.c's
//!   `mps_exec_inline`), drawn into the page with the page's own graphics
//!   state ([`super::psinline`]).
//!
//! Both draw through a [`Device`]: what `pdf_dev_*` write, and the stack of
//! graphics states they keep. The operators are mpost.c's; anything else
//! (`def`'s procedures, `dup`, `load`, ...) is an unknown token, which
//! stops the interpretation as it stops dvipdfmx's.
//!
//! Not here: `startTexFig`/`endTexFig`, an error as an unknown token is.

use super::pdfdev::p_dtoa;
use super::pdfobj::{Dict, Obj, Parser};

/// pdfdev.c's precision (`-d 3`, xdvipdfmx's default).
const PREC: usize = 3;
/// `DEV_PRECISION_MAX`.
const PREC_MAX: usize = 8;
/// mpost.c's `DEVICE_RESOLUTION`: the device space `dtransform` assumes.
const DEVICE_RESOLUTION: f64 = 1000.0;
/// pdfdraw.c's `OUR_EPSILON`.
const EPSILON: f64 = 2.5e-16;
/// mpost.c's `PS_STACK_SIZE`.
const STACK_SIZE: usize = 1024;
/// `PDF_DASH_SIZE_MAX`.
const DASH_MAX: usize = 16;

/// An operand: a number (mpost.c's `pdf_new_number`), or an array, string,
/// name or dictionary as pdfparse.c reads them.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Num(f64),
    Obj(Obj),
}

/// A path element (pdfdraw.c's `pa_elem`): its operator and points.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pe {
    MoveTo([f64; 2]),
    LineTo([f64; 2]),
    CurveTo([f64; 6]),
    /// `v`: the first control point is the current point.
    CurveToV([f64; 4]),
    /// `y`: the second control point is the end point.
    CurveToY([f64; 4]),
    ClosePath,
}

impl Pe {
    fn points_mut(&mut self) -> &mut [f64] {
        match self {
            Pe::MoveTo(p) | Pe::LineTo(p) => p,
            Pe::CurveTo(p) => p,
            Pe::CurveToV(p) | Pe::CurveToY(p) => p,
            Pe::ClosePath => &mut [],
        }
    }

    fn points(&self) -> &[f64] {
        match self {
            Pe::MoveTo(p) | Pe::LineTo(p) => p,
            Pe::CurveTo(p) => p,
            Pe::CurveToV(p) | Pe::CurveToY(p) => p,
            Pe::ClosePath => &[],
        }
    }

    fn op(&self) -> u8 {
        match self {
            Pe::MoveTo(_) => b'm',
            Pe::LineTo(_) => b'l',
            Pe::CurveTo(_) => b'c',
            Pe::CurveToV(_) => b'v',
            Pe::CurveToY(_) => b'y',
            Pe::ClosePath => b'h',
        }
    }

    /// The point the element ends at, if it has one.
    fn end(&self) -> Option<[f64; 2]> {
        let p = self.points();
        (p.len() >= 2).then(|| [p[p.len() - 2], p[p.len() - 1]])
    }
}

/// `pdf_coord__equal`.
fn coord_eq(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 1.0e-7 && (a[1] - b[1]).abs() < 1.0e-7
}

/// pdfdraw.c's `pdf_gstate` less its CTM (which the [`Device`] keeps)
/// and its colours (which TeX Live 2026 writes whatever they were): the
/// current point, the path, and the line state its operators compare
/// against. A `pdf_dev_gsave` copies it, path and all.
#[derive(Clone, Debug, PartialEq)]
pub struct Draw {
    cp: [f64; 2],
    path: Vec<Pe>,
    linewidth: f64,
    linecap: i32,
    linejoin: i32,
    miterlimit: f64,
    /// mpost.c's `CURRENT_FONT()`, which `gsave` and `grestore` save and
    /// restore too: its name and size (bp).
    font: Option<(Vec<u8>, f64)>,
}

impl Default for Draw {
    /// `init_a_gstate`.
    fn default() -> Draw {
        Draw {
            cp: [0.0, 0.0],
            path: Vec::new(),
            linewidth: 1.0,
            linecap: 0,
            linejoin: 0,
            miterlimit: 10.0,
            font: None,
        }
    }
}

impl Draw {
    /// `pdf_dev_moveto` (`pdf_path__moveto`): a moveto after a moveto
    /// replaces it.
    pub fn moveto(&mut self, x: f64, y: f64) {
        self.cp = [x, y];
        match self.path.last_mut() {
            Some(Pe::MoveTo(p)) => *p = [x, y],
            _ => self.path.push(Pe::MoveTo([x, y])),
        }
    }

    /// `pdf_path__next_pe` for a segment from `cp`: a moveto to it first
    /// where the path does not end there.
    fn next_pe(&mut self, cp: [f64; 2]) {
        match self.path.last_mut() {
            None => self.path.push(Pe::MoveTo(cp)),
            Some(Pe::MoveTo(p)) => *p = cp,
            Some(Pe::ClosePath) => self.path.push(Pe::MoveTo(cp)),
            Some(pe) => {
                if !pe.end().is_some_and(|e| coord_eq(e, cp)) {
                    self.path.push(Pe::MoveTo(cp));
                }
            }
        }
    }

    /// `pdf_path__lineto`.
    fn lineto(&mut self, x: f64, y: f64) {
        self.next_pe(self.cp);
        self.path.push(Pe::LineTo([x, y]));
        self.cp = [x, y];
    }

    /// `pdf_path__curveto` from `cp`: `v` where the first control point
    /// is it, `y` where the second is the end.
    fn curveto_from(&mut self, cp: [f64; 2], p: [f64; 6]) {
        self.next_pe(cp);
        let pe = if coord_eq(cp, [p[0], p[1]]) {
            Pe::CurveToV([p[2], p[3], p[4], p[5]])
        } else if coord_eq([p[2], p[3]], [p[4], p[5]]) {
            Pe::CurveToY([p[0], p[1], p[2], p[3]])
        } else {
            Pe::CurveTo(p)
        };
        self.path.push(pe);
    }

    fn curveto(&mut self, p: [f64; 6]) {
        self.curveto_from(self.cp, p);
        self.cp = [p[4], p[5]];
    }

    /// `pdf_path__closepath`: back to the last subpath's start.
    fn closepath(&mut self) -> R {
        let Some(Pe::MoveTo(start)) = self.path.iter().rev().find(|p| matches!(p, Pe::MoveTo(_)))
        else {
            return Err("closepath without a current point".into());
        };
        self.cp = *start;
        self.path.push(Pe::ClosePath);
        Ok(())
    }

    /// `pdf_path__elliptarc` of a circle (`pdf_dev_arc`, `pdf_dev_arcn`:
    /// `a_d` +1 or -1), angles in degrees.
    fn arc(&mut self, c: [f64; 2], r: f64, mut a_0: f64, mut a_1: f64, a_d: i32) -> R {
        let fail = || Err::<(), String>("arc: no radius or no angle".into());
        if r.abs() < EPSILON {
            return fail();
        }
        if a_d < 0 {
            while a_1 > a_0 {
                a_1 -= 360.0;
            }
        } else {
            while a_1 < a_0 {
                a_0 -= 360.0;
            }
        }
        let mut d_a = a_1 - a_0;
        let mut n_c = 1;
        while d_a.abs() > 90.0 * n_c as f64 {
            n_c += 1;
        }
        d_a /= n_c as f64;
        if d_a.abs() < EPSILON {
            return fail();
        }
        let deg = std::f64::consts::PI / 180.0;
        let (a_0, d_a) = (a_0 * deg, d_a * deg);
        // the axis rotation, 0: cos 0 = 1, -sin 0 = -0
        let (ta, tc) = (0.0f64.cos(), -(0.0f64.sin()));
        let (tb, td) = (-tc, ta);
        let tr = |p: [f64; 2]| [p[0] * ta + p[1] * tc, p[0] * tb + p[1] * td];
        let b = 4.0 * (1.0 - (0.5 * d_a).cos()) / (3.0 * (0.5 * d_a).sin());
        let (b_x, b_y) = (r * b, r * b);
        let p0 = tr([r * a_0.cos(), r * a_0.sin()]);
        let p0 = [p0[0] + c[0], p0[1] + c[1]];
        if self.path.is_empty() {
            self.moveto(p0[0], p0[1]);
        } else if !coord_eq(self.cp, p0) {
            self.lineto(p0[0], p0[1]);
        }
        for i in 0..n_c {
            let q = a_0 + i as f64 * d_a;
            let (e0, e1) = ([q.cos(), q.sin()], [(q + d_a).cos(), (q + d_a).sin()]);
            let p0 = tr([r * e0[0], r * e0[1]]);
            let p3 = tr([r * e1[0], r * e1[1]]);
            let p1 = tr([-b_x * e0[1], b_y * e0[0]]);
            let p2 = tr([b_x * e1[1], -b_y * e1[0]]);
            let p0 = [p0[0] + c[0], p0[1] + c[1]];
            let p3 = [p3[0] + c[0], p3[1] + c[1]];
            let p1 = [p1[0] + p0[0], p1[1] + p0[1]];
            let p2 = [p2[0] + p3[0], p2[1] + p3[1]];
            // (`pdf_path__curveto(pa, &p0, ...)`: from the arc's own start)
            self.curveto_from(p0, [p1[0], p1[1], p2[0], p2[1], p3[0], p3[1]]);
            self.cp = p3;
        }
        Ok(())
    }

    /// `pdf_dev_concat`'s `pdf_path__transform` and `pdf_coord__transform`
    /// by the inverse `w` of the matrix concatenated.
    pub fn transform(&mut self, w: &[f64; 6]) {
        for pe in &mut self.path {
            for p in pe.points_mut().chunks_mut(2) {
                transform(p, w);
            }
        }
        transform(&mut self.cp, w);
    }

    /// `pdf_path__isarect`.
    fn isarect(&self, ignore_rule: bool) -> bool {
        let [Pe::MoveTo(p0), Pe::LineTo(p1), Pe::LineTo(p2), Pe::LineTo(p3), Pe::ClosePath] =
            self.path[..]
        else {
            return false;
        };
        if p1[1] - p0[1] == 0.0 && p2[0] - p1[0] == 0.0 && p3[1] - p2[1] == 0.0 {
            p1[0] - p0[0] == p2[0] - p3[0]
        } else if ignore_rule
            && p1[0] - p0[0] == 0.0
            && p2[1] - p1[1] == 0.0
            && p3[0] - p2[0] == 0.0
        {
            p1[1] - p0[1] == p2[1] - p3[1]
        } else {
            false
        }
    }

    /// `pdf_dev__flushpath`: the path (as ` x y w h re` if a rectangle)
    /// and the operator; nothing for no path.
    fn write_path(&self, op: &[u8], even_odd: bool, ignore_rule: bool) -> Option<Vec<u8>> {
        if self.path.is_empty() {
            return None;
        }
        let mut out = Vec::new();
        if self.isarect(ignore_rule) {
            let (p0, p2) = (self.path[0].points(), self.path[2].points());
            for v in [p0[0], p0[1], p2[0] - p0[0], p2[1] - p0[1]] {
                out.push(b' ');
                p_dtoa(v, PREC, &mut out);
            }
            out.extend_from_slice(b" re");
        } else {
            for pe in &self.path {
                for &v in pe.points() {
                    out.push(b' ');
                    p_dtoa(v, PREC, &mut out);
                }
                out.push(b' ');
                out.push(pe.op());
            }
        }
        out.push(b' ');
        out.extend_from_slice(op);
        if even_odd {
            out.push(b'*');
        }
        Some(out)
    }
}

/// `pdf_concatmatrix(M, N)`: M := N x M.
pub(super) fn concat_matrix(m: &mut [f64; 6], n: &[f64; 6]) {
    let [a, b, c, d, e, f] = *m;
    *m = [
        n[0] * a + n[1] * c,
        n[0] * b + n[1] * d,
        n[2] * a + n[3] * c,
        n[2] * b + n[3] * d,
        n[4] * a + n[5] * c + e,
        n[4] * b + n[5] * d + f,
    ];
}

/// `inversematrix`.
pub(super) fn inverse(m: &[f64; 6]) -> [f64; 6] {
    let det = m[0] * m[3] - m[1] * m[2];
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    let e = (m[2] * m[5] - m[3] * m[4]) / det;
    let f = (m[1] * m[4] - m[0] * m[5]) / det;
    [a, b, c, d, e, f]
}

/// `pdf_coord__transform`.
fn transform(p: &mut [f64], m: &[f64; 6]) {
    let (x, y) = (p[0], p[1]);
    p[0] = x * m[0] + y * m[2] + m[4];
    p[1] = x * m[1] + y * m[3] + m[5];
}

/// What `pdf_dev_*` draw into: a form's content (a MetaPost picture) or
/// the page (inline PostScript), with its stack of graphics states.
pub(super) trait Device {
    /// The current graphics state's [`Draw`].
    fn draw(&mut self) -> &mut Draw;
    /// The current graphics state's CTM (`pdf_dev_currentmatrix`).
    fn ctm(&self) -> [f64; 6];
    /// `pdf_doc_add_page_content` of operators that neither save,
    /// restore nor transform (path, painting, line state, colours).
    fn put(&mut self, b: &[u8]);
    /// `pdf_dev_gsave`: ` q`, the state copied.
    fn gsave(&mut self);
    /// `pdf_dev_grestore`: ` Q`, the state before the last gsave; false
    /// (and nothing written) with nothing saved ("Too many grestores.").
    fn grestore(&mut self) -> bool;
    /// `pdf_dev_concat`'s ` M cm` (`b`) and its CTM concatenated with `m`.
    fn cm(&mut self, b: &[u8], m: [f64; 6]);
    /// `is_fontname`: a font map entry or a TFM file has this name.
    fn is_font(&mut self, _name: &[u8]) -> bool {
        false
    }
    /// `pdf_dev_set_string` of `s` at (`x`, `y`) in the font `name` at
    /// `size` bp: the width (`tfm_string_width`), bp.
    fn show(
        &mut self,
        _name: &[u8],
        _size: f64,
        _s: &[u8],
        _x: f64,
        _y: f64,
    ) -> Result<f64, String> {
        Err("no fonts here".into())
    }
}

/// `pdf_dev_concat`: ` M cm` unless the identity; the path and the current
/// point carried into the new space. A matrix that cannot be inverted is
/// refused.
pub(super) fn dev_concat<D: Device + ?Sized>(dev: &mut D, m: [f64; 6]) -> R {
    if (m[0] * m[3] - m[1] * m[2]).abs() < EPSILON {
        return Err(format!(
            "Transformation matrix not invertible. --- M = [{} {} {} {} {} {}]",
            m[0], m[1], m[2], m[3], m[4], m[5]
        ));
    }
    if (m[0] - 1.0).abs() > EPSILON
        || m[1].abs() > EPSILON
        || m[2].abs() > EPSILON
        || (m[3] - 1.0).abs() > EPSILON
        || m[4].abs() > EPSILON
        || m[5].abs() > EPSILON
    {
        let prec2 = (PREC + 2).min(PREC_MAX);
        let prec0 = PREC.max(2);
        let mut b = Vec::new();
        for (i, &v) in m.iter().enumerate() {
            b.push(b' ');
            p_dtoa(v, if i < 4 { prec2 } else { prec0 }, &mut b);
        }
        b.extend_from_slice(b" cm");
        dev.cm(&b, m);
    }
    dev.draw().transform(&inverse(&m));
    Ok(())
}

pub(super) type R = Result<(), String>;

/// mpost.c's interpreter over device `D`, with its operand stack (which
/// dvipdfmx keeps from one `ps:` special to the next until the page ends,
/// `mps_eop_cleanup`).
pub(super) struct Ps<'a, D: Device + ?Sized> {
    pub dev: &'a mut D,
    pub stack: &'a mut Vec<Val>,
}

impl<D: Device + ?Sized> Ps<'_, D> {
    fn push(&mut self, v: Val) -> R {
        if self.stack.len() >= STACK_SIZE {
            return Err("PS stack overflow including MetaPost file or inline PS code".into());
        }
        self.stack.push(v);
        Ok(())
    }

    fn num(&mut self, v: f64) -> R {
        self.push(Val::Num(v))
    }

    /// `pop_get_numbers`: `n` numbers, the last pushed last.
    fn nums<const N: usize>(&mut self) -> Result<[f64; N], String> {
        let mut v = [0.0; N];
        for k in (0..N).rev() {
            match self.stack.pop() {
                Some(Val::Num(x)) => v[k] = x,
                None => return Err("mpost: Stack underflow.".into()),
                Some(_) => return Err("mpost: Not a number!".into()),
            }
        }
        Ok(v)
    }

    /// `cvr_array`: an array of `N` numbers.
    fn array<const N: usize>(v: Option<Val>) -> Result<[f64; N], String> {
        let Some(Val::Obj(Obj::Array(a))) = v else {
            return Err("mpost: Not an array!".into());
        };
        let mut m = [0.0; N];
        for (k, d) in m.iter_mut().enumerate().rev() {
            *d = a
                .get(k)
                .and_then(Obj::as_num)
                .ok_or("mpost: Not a number!")?;
        }
        Ok(m)
    }

    fn put_num(&mut self, b: &mut Vec<u8>, v: f64) {
        b.push(b' ');
        p_dtoa(v, PREC, b);
    }

    /// `pdf_dev_flushpath`: painted, and the path cleared.
    fn paint(&mut self, op: &[u8]) {
        if let Some(b) = self.dev.draw().write_path(op, false, true) {
            self.dev.put(&b);
        }
        self.dev.draw().path.clear();
    }

    /// `pdf_dev_clip`/`pdf_dev_eoclip`: the path and ` W`, the path kept
    /// (TeX Live 2026 writes no ` n` after it; the next `newpath` does).
    fn clip(&mut self, even_odd: bool) {
        if let Some(b) = self.dev.draw().write_path(b"W", even_odd, false) {
            self.dev.put(&b);
        }
    }

    /// `pdf_dev_set_color` for both, stroke then fill: always written (TeX
    /// Live 2026's `pdf_color_compare` never finds two colours equal).
    fn set_color(&mut self, v: &[f64]) {
        let mut b = Vec::new();
        super::pdf::dpx_color(&mut b, v, true);
        super::pdf::dpx_color(&mut b, v, false);
        self.dev.put(&b);
    }

    fn operator(&mut self, token: &[u8]) -> R {
        match token {
            b"add" => {
                let [a, b] = self.nums()?;
                self.num(a + b)
            }
            b"mul" => {
                let [a, b] = self.nums()?;
                self.num(a * b)
            }
            b"neg" => {
                let [a] = self.nums()?;
                self.num(-a)
            }
            b"sub" => {
                let [a, b] = self.nums()?;
                self.num(a - b)
            }
            b"div" => {
                let [a, b] = self.nums()?;
                self.num(a / b)
            }
            b"truncate" => {
                let [a] = self.nums()?;
                self.num(a.trunc())
            }
            b"clear" => {
                self.stack.clear();
                Ok(())
            }
            b"pop" => {
                self.stack.pop();
                Ok(())
            }
            b"exch" => {
                let n = self.stack.len();
                if n < 2 {
                    return Err("exch: stack underflow".into());
                }
                self.stack.swap(n - 1, n - 2);
                Ok(())
            }
            b"moveto" | b"m" => {
                let [x, y] = self.nums()?;
                self.dev.draw().moveto(x, y);
                Ok(())
            }
            b"rmoveto" => {
                let [x, y] = self.nums()?;
                let d = self.dev.draw();
                d.moveto(d.cp[0] + x, d.cp[1] + y);
                Ok(())
            }
            b"lineto" | b"l" => {
                let [x, y] = self.nums()?;
                self.dev.draw().lineto(x, y);
                Ok(())
            }
            b"rlineto" | b"r" => {
                let [x, y] = self.nums()?;
                let d = self.dev.draw();
                d.lineto(d.cp[0] + x, d.cp[1] + y);
                Ok(())
            }
            b"curveto" | b"c" => {
                let p = self.nums::<6>()?;
                self.dev.draw().curveto(p);
                Ok(())
            }
            b"rcurveto" => {
                let mut p = self.nums::<6>()?;
                let d = self.dev.draw();
                for (k, v) in p.iter_mut().enumerate() {
                    *v += d.cp[k % 2];
                }
                d.curveto(p);
                Ok(())
            }
            b"closepath" | b"p" => self.dev.draw().closepath(),
            b"arc" | b"arcn" => {
                let [x, y, r, a0, a1] = self.nums()?;
                let a_d = if token == b"arc" { 1 } else { -1 };
                self.dev.draw().arc([x, y], r, a0, a1, a_d)
            }
            b"newpath" | b"n" => {
                self.dev.draw().path.clear();
                self.dev.put(b" n");
                Ok(())
            }
            b"stroke" | b"S" => {
                self.paint(b"S");
                Ok(())
            }
            b"fill" | b"F" => {
                self.paint(b"f");
                Ok(())
            }
            b"clip" | b"W" => {
                self.clip(false);
                Ok(())
            }
            b"eoclip" => {
                self.clip(true);
                Ok(())
            }
            b"gsave" | b"q" => {
                self.dev.gsave();
                Ok(())
            }
            b"grestore" | b"Q" => {
                if self.dev.grestore() {
                    Ok(())
                } else {
                    Err("Too many grestores.".into())
                }
            }
            b"concat" | b"t" => {
                let v = self.stack.pop();
                let m = Self::array::<6>(v)
                    .map_err(|e| format!("{e} Missing array before \"concat\"."))?;
                dev_concat(self.dev, m)
            }
            b"scale" | b"s" => {
                let [x, y] = self.nums()?;
                dev_concat(self.dev, [x, 0.0, 0.0, y, 0.0, 0.0])
            }
            b"rotate" => {
                // MP_CMODE_MPOST and MP_CMODE_DVIPSK alike: clockwise
                let [a] = self.nums()?;
                let a = a * std::f64::consts::PI / 180.0;
                dev_concat(self.dev, [a.cos(), -a.sin(), a.sin(), a.cos(), 0.0, 0.0])
            }
            b"translate" => {
                let [x, y] = self.nums()?;
                dev_concat(self.dev, [1.0, 0.0, 0.0, 1.0, x, y])
            }
            b"setdash" | b"sd" => {
                let [offset] = self.nums()?;
                let Some(Val::Obj(Obj::Array(pattern))) = self.stack.pop() else {
                    return Err("setdash without an array".into());
                };
                if pattern.len() > DASH_MAX {
                    return Err("Too many dashes...".into());
                }
                let pattern: Vec<f64> = pattern
                    .iter()
                    .map(Obj::as_num)
                    .collect::<Option<_>>()
                    .ok_or("a dash that is not a number")?;
                self.setdash(&pattern, offset);
                Ok(())
            }
            b"rd" => {
                self.setdash(&[], 0.0);
                Ok(())
            }
            b"setlinecap" | b"lc" => {
                let [v] = self.nums()?;
                let v = v as i32;
                if self.dev.draw().linecap != v {
                    self.dev.put(format!(" {v} J").as_bytes());
                    self.dev.draw().linecap = v;
                }
                Ok(())
            }
            b"setlinejoin" | b"lj" => {
                let [v] = self.nums()?;
                let v = v as i32;
                if self.dev.draw().linejoin != v {
                    self.dev.put(format!(" {v} j").as_bytes());
                    self.dev.draw().linejoin = v;
                }
                Ok(())
            }
            b"setlinewidth" => {
                let [v] = self.nums()?;
                self.setlinewidth(v);
                Ok(())
            }
            b"setmiterlimit" | b"ml" => {
                let [v] = self.nums()?;
                if self.dev.draw().miterlimit != v {
                    let mut b = Vec::new();
                    self.put_num(&mut b, v);
                    b.extend_from_slice(b" M");
                    self.dev.put(&b);
                    self.dev.draw().miterlimit = v;
                }
                Ok(())
            }
            b"setcmykcolor" | b"C" => {
                let v = self.nums::<4>()?;
                self.set_color(&v);
                Ok(())
            }
            b"setgray" | b"G" => {
                let v = self.nums::<1>()?;
                self.set_color(&v);
                Ok(())
            }
            b"setrgbcolor" | b"R" => {
                let v = self.nums::<3>()?;
                self.set_color(&v);
                Ok(())
            }
            b"showpage" | b"P" => Ok(()),
            b"currentpoint" => {
                let cp = self.dev.draw().cp;
                self.num(cp[0])?;
                self.num(cp[1])
            }
            b"dtransform" => self.dtransform(false),
            b"idtransform" => self.dtransform(true),
            b"findfont" => self.findfont(),
            b"scalefont" => self.scalefont(),
            b"setfont" => {
                let font = self.font_operand().ok_or("setfont: not a font")?;
                self.dev.draw().font = Some(font);
                Ok(())
            }
            b"currentfont" => {
                let font = self.dev.draw().font.clone();
                let (name, size) = font.ok_or("Currentfont undefined...")?;
                self.push_font(name, size)
            }
            b"show" => {
                let font = self.dev.draw().font.clone();
                let (name, size) = font.ok_or("Currentfont not set.")?;
                let Some(Val::Obj(Obj::Str(s))) = self.stack.pop() else {
                    return Err("show: not a string".into());
                };
                let [x, y] = self.dev.draw().cp;
                let w = self.dev.show(&name, size, &s, x, y)?;
                self.dev.draw().moveto(x + w, y);
                Ok(())
            }
            b"stringwidth" => Err("stringwidth not supported".into()),
            b"fshow" => self.run(b"exch findfont exch scalefont setfont show"),
            b"startTexFig" | b"endTexFig" => Err("TeX figures (startTexFig) not supported".into()),
            b"hlw" => self.run(b"0 dtransform exch truncate exch idtransform pop setlinewidth"),
            b"vlw" => self.run(b"0 exch dtransform truncate idtransform setlinewidth pop"),
            b"B" => self.run(b"gsave fill grestore"),
            b"def" => {
                // not implemented in dvipdfmx: its operands dropped
                self.stack.pop();
                self.stack.pop();
                Ok(())
            }
            _ if self.dev.is_font(token) => self.push(Val::Obj(Obj::Name(token.to_vec()))),
            _ => Err(format!(
                "Unknown token \"{}\"",
                String::from_utf8_lossy(token)
            )),
        }
    }

    /// `pdf_dev_setlinewidth`.
    fn setlinewidth(&mut self, v: f64) {
        if self.dev.draw().linewidth != v {
            let mut b = Vec::new();
            self.put_num(&mut b, v);
            b.extend_from_slice(b" w");
            self.dev.put(&b);
            self.dev.draw().linewidth = v;
        }
    }

    /// `pdf_dev_setdash`: always written.
    fn setdash(&mut self, pattern: &[f64], offset: f64) {
        let mut b = b" [".to_vec();
        for &v in pattern {
            self.put_num(&mut b, v);
        }
        b.extend_from_slice(b"] ");
        p_dtoa(offset, PREC, &mut b);
        b.extend_from_slice(b" d");
        self.dev.put(&b);
    }

    /// `dtransform` and `idtransform`: by the matrix given, else by the
    /// CTM in mpost.c's device space (`ps_dev_CTM`).
    fn dtransform(&mut self, inverse_of: bool) -> R {
        let m = match self.stack.last() {
            Some(Val::Obj(Obj::Array(_))) => {
                let v = self.stack.pop();
                Self::array::<6>(v)?
            }
            _ => self.dev.ctm().map(|v| v * DEVICE_RESOLUTION),
        };
        let [x, y] = self.nums()?;
        let (x, y) = if inverse_of {
            let det = m[0] * m[3] - m[1] * m[2];
            if det.abs() < EPSILON {
                return Err("Transformation matrix not invertible.".into());
            }
            ((x * m[3] - y * m[2]) / det, (y * m[0] - x * m[1]) / det)
        } else {
            (x * m[0] + y * m[2], x * m[1] + y * m[3])
        };
        self.num(x)?;
        self.num(y)
    }

    /// `do_findfont`: a font dictionary of the name, scale 1.
    fn findfont(&mut self) -> R {
        let name = match self.stack.pop() {
            Some(Val::Obj(Obj::Str(s) | Obj::Name(s))) => s,
            _ => return Err("findfont: not a name".into()),
        };
        self.push_font(name, 1.0)
    }

    fn push_font(&mut self, name: Vec<u8>, scale: f64) -> R {
        let mut d = Dict::default();
        d.set(b"Type", Obj::Name(b"Font".to_vec()));
        d.set(b"FontName", Obj::Name(name));
        d.set(b"FontScale", Obj::num(scale, PREC_MAX));
        self.push(Val::Obj(Obj::Dict(d)))
    }

    /// The font dictionary on the stack (`is_fontdict`): name and scale.
    fn font_operand(&mut self) -> Option<(Vec<u8>, f64)> {
        let Some(Val::Obj(Obj::Dict(d))) = self.stack.pop() else {
            return None;
        };
        d.get(b"Type")
            .filter(|t| t.as_name() == Some(&b"Font"[..]))?;
        let name = d.get(b"FontName").and_then(Obj::as_name)?.to_vec();
        Some((name, d.get(b"FontScale").and_then(Obj::as_num)?))
    }

    /// `do_scalefont`: the dictionary's scale multiplied.
    fn scalefont(&mut self) -> R {
        let [scale] = self.nums()?;
        let (name, s) = self.font_operand().ok_or("scalefont: not a font")?;
        self.push_font(name, s * scale)
    }

    /// `mps_exec_inline`: the current point moved to (`x`, `y`), the
    /// code run.
    pub fn exec(&mut self, s: &[u8], x: f64, y: f64) -> R {
        self.dev.draw().moveto(x, y);
        self.run(s)
    }

    /// `mp_parse_body`.
    pub fn run(&mut self, s: &[u8]) -> R {
        let mut i = skip_white(s, 0);
        while i < s.len() {
            let c = s[i];
            if c.is_ascii_digit() || (i + 1 < s.len() && matches!(c, b'+' | b'-' | b'.')) {
                let (v, next) = strtod(s, i);
                if next < s.len() && !b"<([{/%".contains(&s[next]) && !s[next].is_ascii_whitespace()
                {
                    return Err("Unkown PostScript operator.".into());
                }
                self.num(v)?;
                i = next;
            } else if let Some((o, next)) = matches!(c, b'[' | b'(' | b'<' | b'/')
                .then(|| object(s, i))
                .flatten()
            {
                self.push(Val::Obj(o))?;
                i = next;
            } else {
                let start = i;
                while i < s.len() && IDENT.contains(&s[i]) {
                    i += 1;
                }
                if i == start {
                    return Err(format!(
                        "Unknown token \"{}\"",
                        String::from_utf8_lossy(&s[start..start + 1])
                    ));
                }
                self.operator(&s[start..i])?;
            }
            i = skip_white(s, i);
        }
        Ok(())
    }
}

/// pdfparse.c's `parse_ident`'s characters.
const IDENT: &[u8] =
    b"!\"#$&'*+,-.0123456789:;=?@ABCDEFGHIJKLMNOPQRSTUVWXYZ\\^_`abcdefghijklmnopqrstuvwxyz|~";

/// `parse_pdf_array`, `parse_pdf_dict`, `parse_pdf_string` or
/// `parse_pdf_name` at `i` (mp_parse_body's order: an array, a
/// dictionary, a string, a name), and where it ends.
fn object(s: &[u8], i: usize) -> Option<(Obj, usize)> {
    let mut p = Parser::new(&s[i..]);
    let o = p.object()?;
    let ok = matches!(
        (&o, s[i]),
        (Obj::Array(_), b'[')
            | (Obj::Name(_), b'/')
            | (Obj::Dict(_) | Obj::Str(_), b'<')
            | (Obj::Str(_), b'(')
    );
    ok.then_some((o, i + p.i))
}

/// pdfparse.c's `is_space` (PDF white space, NUL among it).
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\x0c' | b'\r' | b'\n' | 0)
}

/// pdfparse.c's `skip_white`: white space and comments.
pub(super) fn skip_white(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && (is_space(s[i]) || s[i] == b'%') {
        if s[i] == b'%' {
            while i < s.len() && s[i] != b'\n' && s[i] != b'\r' {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    i
}

/// C's `strtod` on decimal numbers: the value and where it stopped (where
/// it started if nothing reads).
fn strtod(s: &[u8], start: usize) -> (f64, usize) {
    let mut i = start;
    if i < s.len() && matches!(s[i], b'+' | b'-') {
        i += 1;
    }
    let digits = |i: &mut usize| {
        let k = *i;
        while *i < s.len() && s[*i].is_ascii_digit() {
            *i += 1;
        }
        *i - k
    };
    let mut n = digits(&mut i);
    if i < s.len() && s[i] == b'.' {
        i += 1;
        n += digits(&mut i);
    }
    if n == 0 {
        return (0.0, start);
    }
    if i < s.len() && matches!(s[i], b'e' | b'E') {
        let mut j = i + 1;
        if j < s.len() && matches!(s[j], b'+' | b'-') {
            j += 1;
        }
        if digits(&mut j) > 0 {
            i = j;
        }
    }
    let v = std::str::from_utf8(&s[start..i])
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(0.0);
    (v, i)
}

/// A MetaPost picture's form being drawn: its content and its graphics
/// states (`pdf_doc_begin_grabbing`'s two: the page's and the form's).
struct Form {
    out: Vec<u8>,
    gs: Vec<([f64; 6], Draw)>,
}

impl Form {
    fn top(&self) -> &([f64; 6], Draw) {
        self.gs.last().expect("a graphics state")
    }
}

impl Device for Form {
    fn draw(&mut self) -> &mut Draw {
        &mut self.gs.last_mut().expect("a graphics state").1
    }

    fn ctm(&self) -> [f64; 6] {
        self.top().0
    }

    fn put(&mut self, b: &[u8]) {
        self.out.extend_from_slice(b);
    }

    fn gsave(&mut self) {
        let top = self.top().clone();
        self.gs.push(top);
        self.out.extend_from_slice(b" q");
    }

    fn grestore(&mut self) -> bool {
        if self.gs.len() <= 1 {
            return false;
        }
        self.gs.pop();
        self.out.extend_from_slice(b" Q");
        true
    }

    fn cm(&mut self, b: &[u8], m: [f64; 6]) {
        self.out.extend_from_slice(b);
        let top = self.gs.last_mut().expect("a graphics state");
        concat_matrix(&mut top.0, &m);
    }
}

/// `mps_scan_bbox`: `%%BoundingBox:` among the header's comment lines.
fn scan_bbox(s: &[u8]) -> Option<([f64; 4], usize)> {
    let mut i = 0;
    while i < s.len() && s[i].is_ascii_whitespace() {
        i += 1;
    }
    while i < s.len() && s[i] == b'%' {
        if s[i..].starts_with(b"%%BoundingBox:") && i + 14 < s.len() {
            let mut j = i + 14;
            let mut v = [0.0; 4];
            for x in &mut v {
                j = skip_white(s, j);
                // pdfparse.c's parse_number: sign, digits, a point, digits
                let k = j;
                if j < s.len() && matches!(s[j], b'+' | b'-') {
                    j += 1;
                }
                while j < s.len() && s[j].is_ascii_digit() {
                    j += 1;
                }
                if j < s.len() && s[j] == b'.' {
                    j += 1;
                    while j < s.len() && s[j].is_ascii_digit() {
                        j += 1;
                    }
                }
                *x = std::str::from_utf8(&s[k..j]).ok()?.parse().ok()?;
            }
            return Some((v, i));
        }
        // pdfparse_skip_line
        while i < s.len() && s[i] != b'\n' && s[i] != b'\r' {
            i += 1;
        }
        if i < s.len() && s[i] == b'\r' && s.get(i + 1) == Some(&b'\n') {
            i += 1;
        }
        i += 1;
        while i < s.len() && s[i].is_ascii_whitespace() {
            i += 1;
        }
    }
    None
}

/// `skip_prolog`: past `%%EndProlog`, else nothing skipped (a `%%Page:`
/// before any `%%EndProlog` ends the search, and the picture is read from
/// its start, as `*start = save` does).
fn skip_prolog(s: &[u8]) -> usize {
    let mut i = 0;
    while i < s.len() {
        if s[i] != b'%' {
            i = skip_white(s, i);
        }
        if i >= s.len() {
            break;
        }
        let found = s[i..].starts_with(b"%%EndProlog");
        let page = s[i..].starts_with(b"%%Page:");
        while i < s.len() && s[i] != b'\n' && s[i] != b'\r' {
            i += 1;
        }
        if i < s.len() && s[i] == b'\r' && s.get(i + 1) == Some(&b'\n') {
            i += 1;
        }
        i += 1;
        if found {
            return i.min(s.len());
        }
        if page {
            return 0;
        }
    }
    0
}

/// A picture's box and the PostScript to interpret.
pub(super) fn picture(data: &[u8]) -> Result<([f64; 4], &[u8]), String> {
    let (bbox, _) = scan_bbox(data)
        .ok_or("Error occured while scanning MetaPost file headers: Could not find BoundingBox.")?;
    Ok((bbox, &data[skip_prolog(data)..]))
}

/// `mps_include_page`: the form's box (the picture's `%%BoundingBox`) and
/// content, which begins with the colour stack's top (`fill`, `stroke`,
/// `pdf_doc_begin_grabbing`'s `pdf_dev_reset_color(1)`).
pub fn form(data: &[u8], fill: &[f64], stroke: &[f64]) -> Result<([f64; 4], Vec<u8>), String> {
    let (bbox, body) = picture(data)?;
    let identity = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut dev = Form {
        out: Vec::new(),
        gs: vec![(identity, Draw::default()), (identity, Draw::default())],
    };
    super::pdf::dpx_color(&mut dev.out, stroke, true);
    super::pdf::dpx_color(&mut dev.out, fill, false);
    let mut stack = Vec::new();
    Ps {
        dev: &mut dev,
        stack: &mut stack,
    }
    .run(body)
    .map_err(|e| format!("Errors occured while interpreting MPS file: {e}"))?;
    // `pdf_dev_grestore_to`: what is left open closed
    for _ in 2..dev.gs.len() {
        dev.out.extend_from_slice(b" Q");
    }
    Ok((bbox, dev.out))
}

/// [`form`] as a one-page PDF: the page is the box, its content the form's.
pub fn to_pdf(data: &[u8], fill: &[f64], stroke: &[f64]) -> Result<Vec<u8>, String> {
    let (b, content) = form(data, fill, stroke)?;
    let num = |v: f64| {
        let mut o = Vec::new();
        p_dtoa(v, PREC_MAX, &mut o);
        String::from_utf8(o).unwrap_or_default()
    };
    let media = format!("{} {} {} {}", num(b[0]), num(b[1]), num(b[2]), num(b[3]));
    let mut objs: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [{media}] /Resources << >> /Contents 4 0 R >>"
        )
        .into_bytes(),
    ];
    let mut s = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    s.extend_from_slice(&content);
    s.extend_from_slice(b"\nendstream");
    objs.push(s);
    let mut out = b"%PDF-1.5\n".to_vec();
    let mut offsets = Vec::new();
    for (k, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", k + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    Ok(out)
}

/// `input` (a MetaPost picture) as a PDF file of [`to_pdf`]: its path,
/// kept under the temporary directory by the picture's bytes and the
/// colour, so a later run reuses it.
pub fn convert(input: &str, fill: &[f64], stroke: &[f64]) -> Result<String, String> {
    let data = std::fs::read(input).map_err(|e| format!("cannot read {input}: {e}"))?;
    let pdf = to_pdf(&data, fill, stroke).map_err(|e| format!("MetaPost picture {input}: {e}"))?;
    let mut h = flashtex_display_list::sha256::Sha256::new();
    h.update(&pdf);
    let key = flashtex_display_list::sha256::hex(&h.finish());
    let dir = std::env::temp_dir().join("flashtex-mps");
    let out = dir.join(format!("{key}.pdf"));
    if out.is_file() {
        return Ok(out.to_string_lossy().into_owned());
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let part = dir.join(format!("{key}.{}.part", std::process::id()));
    std::fs::write(&part, &pdf).map_err(|e| format!("{}: {e}", part.display()))?;
    std::fs::rename(&part, &out).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(out.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MPS: &[u8] = b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 18 19 \n\
        %%Creator: MetaPost 1.504\n%%Pages: 1\n%%BeginProlog\n%%EndProlog\n%%Page: 1 1\n\
        gsave newpath 0.5 18.5 moveto\n17.5 18.5 lineto\n17.5 0.5 lineto\n0.5 0.5 lineto\n\
        closepath clip\n 0 0 0 setrgbcolor\nnewpath 2 3 moveto\n2.5 3 3.4 4.5 3.2 4.7 curveto\n\
        closepath fill\n 0 0.5 dtransform truncate idtransform setlinewidth pop\n\
        newpath 1 1 moveto 5 1 lineto 5 4 lineto 1 4 lineto closepath stroke\n\
        grestore\nshowpage\n%%EOF\n";

    #[test]
    fn a_metapost_picture_is_drawn_as_dvipdfmx_draws_it() {
        let (bbox, c) = form(MPS, &[0.0], &[0.0]).unwrap();
        assert_eq!(bbox, [0.0, 0.0, 18.0, 19.0]);
        assert_eq!(
            String::from_utf8(c).unwrap(),
            concat!(
                " 0 G 0 g q n .5 18.5 17 -18 re W",
                " 0 0 0 RG 0 0 0 rg n 2 3 m 2.5 3 3.4 4.5 3.2 4.7 c h f",
                " .5 w n 1 1 4 3 re S Q"
            )
        );
    }

    #[test]
    fn text_needs_the_document_s_fonts() {
        let mps = b"%!PS\n%%BoundingBox: 0 0 1 1\n%%EndProlog\n(a) cmr10 9.96 fshow\n";
        assert!(form(mps, &[0.0], &[0.0]).is_err());
    }
}
