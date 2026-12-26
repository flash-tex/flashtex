//! TPIC specials (`pn`, `pa`, `fp`, `ip`, `da`, `dt`, `sp`, `ar`, `ia`,
//! `sh`, `wh`, `bk`, `tx`) as xdvipdfmx draws them (spc_tpic.c): each
//! figure is ` q`, a flip about the current point, the line and fill
//! state, the path (pdfdraw.c's path compression) and its painting
//! operator, and ` Q`. The operators go into the page as `pdf:code`'s do,
//! and into the display list through [`Builder::literal`].

use super::page::{Builder, Metrics};

/// Milli-inches to PDF units (spc_tpic.c's `MI2DEV`, `pdf_dev_scale()`
/// being 1).
const MI2DEV: f64 = 0.072;

/// spc_tpic.c's `_tpic_state`, one for the document: the pen size lasts
/// from page to page, the path and the shading do not.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pen_size: f64,
    fill_shape: bool,
    fill_color: f64,
    points: Vec<(f64, f64)>,
}

impl Default for State {
    /// `spc_handler_tpic__init`.
    fn default() -> State {
        State {
            pen_size: 1.0,
            fill_shape: false,
            fill_color: 0.0,
            points: Vec::new(),
        }
    }
}

impl State {
    /// `tpic__clear`.
    fn clear(&mut self) {
        self.points.clear();
        self.fill_shape = false;
        self.fill_color = 0.0;
    }

    /// `spc_tpic_at_begin_page`.
    pub fn begin_page(&mut self) {
        self.clear();
    }
}

/// The TPIC command `t` names, if it is one (`spc_tpic_check_special`:
/// a C identifier after blanks, and the arguments after it). A `tpic:`
/// prefix is not taken here: TeX Live 2026 draws nothing for one.
fn command(t: &[u8]) -> Option<(&'static str, &[u8])> {
    const KEYS: [&str; 13] = [
        "pn", "pa", "fp", "ip", "da", "dt", "sp", "ar", "ia", "sh", "wh", "bk", "tx",
    ];
    let i = skip_blank(t, 0);
    let first = *t.get(i)?;
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return None;
    }
    let mut e = i;
    while e < t.len() && (t[e].is_ascii_alphanumeric() || t[e] == b'_') {
        e += 1;
    }
    let key = KEYS.into_iter().find(|k| k.as_bytes() == &t[i..e])?;
    Some((key, &t[skip_blank(t, e)..]))
}

/// `skip_blank`: spaces and tabs.
fn skip_blank(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && (s[i] == b' ' || s[i] == b'\t') {
        i += 1;
    }
    i
}

/// `parse_float_decimal` and `atof`: a sign, digits with one `.` and an
/// exponent, at least one digit; the position after it.
fn float_decimal(s: &[u8], start: usize) -> Option<(f64, usize)> {
    let mut p = start;
    if matches!(s.get(p), Some(b'+' | b'-')) {
        p += 1;
    }
    // 0: integer part, 1: after `.`, 2: after `e`, 3: after the
    // exponent's sign
    let (mut state, mut digits) = (0, 0);
    while p < s.len() {
        match s[p] {
            b'+' | b'-' if state == 2 => {
                state = 3;
                p += 1;
            }
            b'.' if state == 0 => {
                state = 1;
                p += 1;
            }
            b'0'..=b'9' => {
                digits += 1;
                p += 1;
            }
            b'E' | b'e' if digits != 0 && state < 2 => {
                state = 2;
                p += 1;
            }
            _ => break,
        }
    }
    if digits == 0 {
        return None;
    }
    Some((atof(&s[start..p]), p))
}

/// C's `atof`: the longest prefix that reads as a number.
fn atof(s: &[u8]) -> f64 {
    let s = std::str::from_utf8(s).unwrap_or("");
    (1..=s.len())
        .rev()
        .find_map(|n| s[..n].parse::<f64>().ok())
        .unwrap_or(0.0)
}

/// `n` numbers separated by blanks (the `pa`, `ar`, `ia` loops).
fn numbers<const N: usize>(a: &[u8]) -> Result<[f64; N], ()> {
    let mut v = [0.0; N];
    let mut p = 0;
    let mut i = 0;
    while i < N && p < a.len() {
        let (x, e) = float_decimal(a, p).ok_or(())?;
        v[i] = x;
        p = skip_blank(a, e);
        i += 1;
    }
    if i == N {
        Ok(v)
    } else {
        Err(())
    }
}

/// pdfdraw.c's path, as `pdf_dev__flushpath` writes it.
#[derive(Default)]
struct PathOut {
    elems: Vec<(u8, Vec<f64>)>,
    cp: (f64, f64),
}

/// `pdf_coord__equal`.
fn coord_eq(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1.0e-7 && (a.1 - b.1).abs() < 1.0e-7
}

impl PathOut {
    /// `pdf_path__moveto`.
    fn moveto(&mut self, p: (f64, f64)) {
        self.cp = p;
        if let Some((b'm', v)) = self.elems.last_mut() {
            *v = vec![p.0, p.1];
            return;
        }
        self.elems.push((b'm', vec![p.0, p.1]));
    }

    /// `pdf_path__next_pe` for a segment starting at `cp`.
    fn next_pe(&mut self, cp: (f64, f64)) {
        let end = match self.elems.last_mut() {
            None => None,
            Some((b'm', v)) => {
                *v = vec![cp.0, cp.1];
                return;
            }
            Some((b'h', _)) => None,
            Some((_, v)) => Some((v[v.len() - 2], v[v.len() - 1])),
        };
        if end.is_none_or(|e| !coord_eq(e, cp)) {
            self.elems.push((b'm', vec![cp.0, cp.1]));
        }
    }

    /// `pdf_path__lineto`.
    fn lineto(&mut self, p: (f64, f64)) {
        self.next_pe(self.cp);
        self.elems.push((b'l', vec![p.0, p.1]));
        self.cp = p;
    }

    /// `pdf_path__curveto` from `cp` (`v` where the first control point
    /// is it, `y` where the second is the end).
    fn curveto(&mut self, cp: (f64, f64), p0: (f64, f64), p1: (f64, f64), p2: (f64, f64)) {
        self.next_pe(cp);
        let e = if coord_eq(cp, p0) {
            (b'v', vec![p1.0, p1.1, p2.0, p2.1])
        } else if coord_eq(p1, p2) {
            (b'y', vec![p0.0, p0.1, p1.0, p1.1])
        } else {
            (b'c', vec![p0.0, p0.1, p1.0, p1.1, p2.0, p2.1])
        };
        self.elems.push(e);
        self.cp = p2;
    }

    /// `pdf_dev_bspline`: the quadratic B-spline as a cubic.
    fn bspline(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, x2: f64, y2: f64) {
        let p1 = (x0 + 2.0 * (x1 - x0) / 3.0, y0 + 2.0 * (y1 - y0) / 3.0);
        let p2 = (x1 + (x2 - x1) / 3.0, y1 + (y2 - y1) / 3.0);
        self.curveto(self.cp, p1, p2, (x2, y2));
    }

    /// `pdf_path__elliptarc` with no axis rotation, counterclockwise
    /// (`pdf_dev_arcx(..., +1, 0.0)`), angles in degrees.
    fn arc(&mut self, c: (f64, f64), r_x: f64, r_y: f64, mut a_0: f64, a_1: f64) {
        const EPS: f64 = 2.5e-16;
        if r_x.abs() < EPS || r_y.abs() < EPS {
            return;
        }
        while a_1 < a_0 {
            a_0 -= 360.0;
        }
        let mut d_a = a_1 - a_0;
        let mut n_c = 1;
        while d_a.abs() > 90.0 * n_c as f64 {
            n_c += 1;
        }
        d_a /= n_c as f64;
        if d_a.abs() < EPS {
            return;
        }
        let deg = std::f64::consts::PI / 180.0;
        let a_0 = a_0 * deg;
        let d_a = d_a * deg;
        let xar = 0.0 * deg;
        let (ta, tc) = (f64::cos(xar), -f64::sin(xar));
        let (tb, td) = (-tc, ta);
        let tr = |p: (f64, f64)| (p.0 * ta + p.1 * tc, p.0 * tb + p.1 * td);
        let b = 4.0 * (1.0 - (0.5 * d_a).cos()) / (3.0 * (0.5 * d_a).sin());
        let (b_x, b_y) = (r_x * b, r_y * b);
        let p0 = tr((r_x * a_0.cos(), r_y * a_0.sin()));
        let p0 = (p0.0 + c.0, p0.1 + c.1);
        if self.elems.is_empty() {
            self.moveto(p0);
        } else if !coord_eq(self.cp, p0) {
            self.lineto(p0);
        }
        for i in 0..n_c {
            let q = a_0 + i as f64 * d_a;
            let e0 = (q.cos(), q.sin());
            let e1 = ((q + d_a).cos(), (q + d_a).sin());
            let p0 = tr((r_x * e0.0, r_y * e0.1));
            let p3 = tr((r_x * e1.0, r_y * e1.1));
            let p1 = tr((-b_x * e0.1, b_y * e0.0));
            let p2 = tr((b_x * e1.1, -b_y * e1.0));
            let p0 = (p0.0 + c.0, p0.1 + c.1);
            let p3 = (p3.0 + c.0, p3.1 + c.1);
            let p1 = (p1.0 + p0.0, p1.1 + p0.1);
            let p2 = (p2.0 + p3.0, p2.1 + p3.1);
            self.curveto(p0, p1, p2, p3);
        }
    }

    /// `pdf_dev__flushpath` with `ignore_rule` (no TPIC path is closed,
    /// so none is a rectangle) and the nonzero rule.
    fn flush(&self, op: u8, b: &mut Vec<u8>) {
        for (o, v) in &self.elems {
            for &x in v {
                b.push(b' ');
                super::pdfdev::p_dtoa(x, 3, b);
            }
            b.push(b' ');
            b.push(*o);
        }
        b.push(b' ');
        b.push(op);
    }
}

/// `pdf_color_brighten_color`: white for 1, else each component
/// `(1 - f) c + f` (`(1 - f) c` in CMYK).
fn brighten(c: &[f64], f: f64) -> Vec<f64> {
    if f == 1.0 {
        return vec![1.0];
    }
    let f1 = if c.len() == 4 { 0.0 } else { f };
    c.iter().map(|&v| (1.0 - f) * v + f1).collect()
}

/// A figure: whether its outline is drawn (`f_vp`) and the dash length
/// (`da`: dashes > 0, dots < 0).
enum Figure {
    Polyline { visible: bool, da: f64 },
    Spline { da: f64 },
    Arc { visible: bool, v: [f64; 6] },
}

impl<M: Metrics> Builder<'_, M> {
    /// Carry out `t` if it is a TPIC special; false if it is not one.
    pub(super) fn tpic_special(&mut self, t: &[u8]) -> bool {
        let Some((key, a)) = command(t) else {
            return false;
        };
        let warn = |b: &mut Self, m: &str| b.doc.diag(format!("tpic: {m}"));
        match key {
            "pn" => match float_decimal(a, 0) {
                Some((v, _)) => self.doc.tpic.pen_size = v * MI2DEV,
                None => warn(self, "Invalid pen size specified?"),
            },
            "pa" => match numbers::<2>(a) {
                Ok([x, y]) => self.doc.tpic.points.push((x * MI2DEV, y * MI2DEV)),
                Err(()) => warn(self, "Invalid arg for TPIC \"pa\" command."),
            },
            "fp" | "ip" | "da" | "dt" => {
                let n = float_decimal(a, 0).map_or(0.0, |(v, _)| v);
                let da = match key {
                    "da" => n,
                    "dt" => -n,
                    _ => 0.0,
                };
                if self.doc.tpic.points.len() <= 1 {
                    warn(self, "Too few points (< 2) for polyline path.");
                    return true;
                }
                let visible = key != "ip";
                self.tpic_draw(Figure::Polyline { visible, da });
            }
            "sp" => {
                let da = float_decimal(a, 0).map_or(0.0, |(v, _)| v);
                if self.doc.tpic.points.len() <= 2 {
                    warn(self, "Too few points (< 3) for spline path.");
                    return true;
                }
                self.tpic_draw(Figure::Spline { da });
            }
            "ar" | "ia" => match numbers::<6>(a) {
                Ok(mut v) => {
                    for x in &mut v[..4] {
                        *x *= MI2DEV;
                    }
                    v[4] *= 180.0 / std::f64::consts::PI;
                    v[5] *= 180.0 / std::f64::consts::PI;
                    let visible = key == "ar";
                    self.tpic_draw(Figure::Arc { visible, v });
                }
                Err(()) => warn(self, &format!("Invalid arg for TPIC \"{key}\" command.")),
            },
            "sh" => {
                let tp = &mut self.doc.tpic;
                tp.fill_shape = true;
                tp.fill_color = 0.5;
                if let Some((g, _)) = float_decimal(a, 0) {
                    if (0.0..=1.0).contains(&g) {
                        self.doc.tpic.fill_color = g;
                    } else {
                        warn(self, &format!("Invalid fill color specified: {g}"));
                    }
                }
            }
            "wh" | "bk" => {
                let tp = &mut self.doc.tpic;
                tp.fill_shape = true;
                tp.fill_color = if key == "bk" { 1.0 } else { 0.0 };
            }
            _ => warn(self, "TPIC command \"tx\" not supported."),
        }
        true
    }

    /// `tpic__polyline`, `tpic__spline`, `tpic__arc`: the figure drawn if
    /// it shows (a pen, or a shaded closed path or full circle), and the
    /// path and shading cleared.
    fn tpic_draw(&mut self, fig: Figure) {
        let tp = std::mem::take(&mut self.doc.tpic.points);
        let st = &self.doc.tpic;
        let pn = st.pen_size;
        let (visible, da) = match fig {
            Figure::Polyline { visible, da } => (visible, da),
            Figure::Spline { da } => (true, da),
            Figure::Arc { visible, .. } => (visible, 0.0),
        };
        let shape_ok = match fig {
            Figure::Arc { v, .. } => ((v[4] - v[5]).abs() + 0.5).round() >= 360.0,
            // CLOSED_PATH
            _ => tp.first() == tp.last(),
        };
        let fill = st.fill_shape && shape_ok;
        let stroke = visible && pn > 0.0;
        let fill_color = st.fill_color;
        if stroke || fill {
            let ((x, y), _) = self.dpx_point();
            let mut b = b" q 1 0 0 -1 ".to_vec();
            super::pdfdev::p_dtoa(x, 3, &mut b);
            b.push(b' ');
            super::pdfdev::p_dtoa(y, 3, &mut b);
            b.extend_from_slice(b" cm");
            if stroke {
                // set_linestyle, against the state a ` q` copies
                b.extend_from_slice(b" 1 j 1.4 M");
                if pn != 1.0 {
                    b.push(b' ');
                    super::pdfdev::p_dtoa(pn, 3, &mut b);
                    b.extend_from_slice(b" w");
                }
                let dash = |b: &mut Vec<u8>, d: &[f64]| {
                    b.extend_from_slice(b" [");
                    for &v in d {
                        b.push(b' ');
                        super::pdfdev::p_dtoa(v, 3, b);
                    }
                    b.extend_from_slice(b"] 0 d");
                };
                if da > 0.0 {
                    dash(&mut b, &[da * 72.0]);
                } else if da < 0.0 {
                    dash(&mut b, &[pn, -da * 72.0]);
                    b.extend_from_slice(b" 1 J");
                }
            }
            if fill {
                // set_fillstyle in the solid mode: the fill colour
                // brightened by 1 - g
                let (fc, _) = self
                    .doc
                    .color_current()
                    .unwrap_or((super::doc::Col::black(), super::doc::Col::black()));
                let c = brighten(&fc.0, 1.0 - fill_color);
                super::pdf::dpx_color(&mut b, &c, false);
            }
            let mut path = PathOut::default();
            match fig {
                Figure::Polyline { .. } => {
                    path.moveto(tp[0]);
                    for &p in &tp {
                        path.lineto(p);
                    }
                }
                Figure::Spline { .. } => {
                    path.moveto(tp[0]);
                    path.lineto((0.5 * (tp[0].0 + tp[1].0), 0.5 * (tp[0].1 + tp[1].1)));
                    let n = tp.len();
                    for i in 1..n - 1 {
                        path.bspline(
                            0.5 * (tp[i - 1].0 + tp[i].0),
                            0.5 * (tp[i - 1].1 + tp[i].1),
                            tp[i].0,
                            tp[i].1,
                            0.5 * (tp[i].0 + tp[i + 1].0),
                            0.5 * (tp[i].1 + tp[i + 1].1),
                        );
                    }
                    path.lineto(tp[n - 1]);
                }
                Figure::Arc { v, .. } => {
                    // pdf_dev_newpath, then the arc
                    b.extend_from_slice(b" n");
                    path.arc((v[0], v[1]), v[2], v[3], v[4], v[5]);
                }
            }
            let op = match (stroke, fill) {
                (true, true) => b'b',
                (true, false) => b'S',
                _ => b'f',
            };
            if path.elems.is_empty() {
                // (an arc of no radius: nothing to paint)
            } else {
                path.flush(op, &mut b);
            }
            b.extend_from_slice(b" Q");
            self.dpx(&b);
            self.literal(&b);
            // pdf_dev_grestore
            self.dpx_reset_fonts = true;
        }
        self.doc.tpic.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_c_identifiers() {
        assert_eq!(command(b" pa 1 2").map(|c| c.0), Some("pa"));
        assert_eq!(command(b"pa1 2"), None);
        assert_eq!(command(b"tpic: pn 3"), None);
        assert_eq!(command(b"papersize=a4"), None);
    }

    #[test]
    fn numbers_read_as_parse_float_decimal_does() {
        assert_eq!(float_decimal(b"-1.5e2x", 0), Some((-150.0, 6)));
        assert_eq!(float_decimal(b".5", 0), Some((0.5, 2)));
        assert_eq!(float_decimal(b"x", 0), None);
        assert_eq!(numbers::<2>(b"1 2"), Ok([1.0, 2.0]));
        assert_eq!(numbers::<2>(b"1"), Err(()));
    }
}
