//! MetaPost pictures: xdvipdfmx draws one itself (pdfximage.c's
//! `check_for_mp`, mpost.c's `mps_include_page`), interpreting the
//! PostScript MetaPost writes into a form, in the picture's own
//! coordinates, with its `%%BoundingBox` as the form's box. This is that
//! interpreter (mpost.c's `mp_parse_body` and `do_operator`, with pdfdraw.c's
//! path and graphics state), writing the form's content as dvipdfmx's
//! `pdf_dev_*` functions write it. The form is handed to the image loader
//! as a one-page PDF whose page is that box and that content.
//!
//! Not here: text (`fshow`, `show` and the font operators, which need
//! dvipdfmx's fonts) and arcs; a picture using them is refused, as before.

use super::pdfdev::p_dtoa;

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

/// An operand.
#[derive(Clone, Debug)]
enum Val {
    Num(f64),
    /// An array (of numbers; another element is `None`).
    Arr(Vec<Option<f64>>),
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

/// pdfdraw.c's `pdf_gstate`, as far as MetaPost's operators use it.
#[derive(Clone, Debug)]
struct Gs {
    ctm: [f64; 6],
    cp: [f64; 2],
    path: Vec<Pe>,
    linewidth: f64,
    linecap: i32,
    linejoin: i32,
    miterlimit: f64,
}

impl Gs {
    /// `init_a_gstate`.
    fn new() -> Gs {
        Gs {
            ctm: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            cp: [0.0, 0.0],
            path: Vec::new(),
            linewidth: 1.0,
            linecap: 0,
            linejoin: 0,
            miterlimit: 10.0,
        }
    }
}

/// `pdf_concatmatrix(M, N)`: M := N x M.
fn concat(m: &mut [f64; 6], n: &[f64; 6]) {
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
fn inverse(m: &[f64; 6]) -> [f64; 6] {
    let det = m[0] * m[3] - m[1] * m[2];
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    [a, b, c, d, -(m[4] * a + m[5] * c), -(m[4] * b + m[5] * d)]
}

/// `pdf_coord__transform`.
fn transform(p: &mut [f64], m: &[f64; 6]) {
    let (x, y) = (p[0], p[1]);
    p[0] = x * m[0] + y * m[2] + m[4];
    p[1] = x * m[1] + y * m[3] + m[5];
}

struct Interp {
    out: Vec<u8>,
    stack: Vec<Val>,
    gs: Vec<Gs>,
}

type R = Result<(), String>;

impl Interp {
    fn gs(&mut self) -> &mut Gs {
        self.gs.last_mut().expect("a graphics state")
    }

    fn push(&mut self, v: Val) -> R {
        if self.stack.len() >= STACK_SIZE {
            return Err("PS stack overflow including MetaPost file or inline PS code".into());
        }
        self.stack.push(v);
        Ok(())
    }

    /// `pop_get_numbers`: `n` numbers, the last pushed last.
    fn nums<const N: usize>(&mut self) -> Result<[f64; N], String> {
        let mut v = [0.0; N];
        for k in (0..N).rev() {
            match self.stack.pop() {
                Some(Val::Num(x)) => v[k] = x,
                _ => return Err("Stack underflow or not a number.".into()),
            }
        }
        Ok(v)
    }

    /// `cvr_array`: an array of `N` numbers.
    fn array<const N: usize>(v: Option<Val>) -> Result<[f64; N], String> {
        match v {
            Some(Val::Arr(a)) if a.len() == N && a.iter().all(Option::is_some) => {
                let mut m = [0.0; N];
                for (d, s) in m.iter_mut().zip(a) {
                    *d = s.unwrap_or(0.0);
                }
                Ok(m)
            }
            _ => Err("Missing array.".into()),
        }
    }

    fn write_num(&mut self, v: f64, prec: usize) {
        p_dtoa(v, prec, &mut self.out);
    }

    // ---- pdfdraw.c ---------------------------------------------------------

    /// `pdf_path__moveto`: a moveto after a moveto replaces it.
    fn moveto(&mut self, x: f64, y: f64) {
        let gs = self.gs();
        gs.cp = [x, y];
        match gs.path.last_mut() {
            Some(Pe::MoveTo(p)) => *p = [x, y],
            _ => gs.path.push(Pe::MoveTo([x, y])),
        }
    }

    /// `pdf_path__next_pe`: a moveto to the current point first where the
    /// path does not end there.
    fn next_pe(&mut self) {
        let gs = self.gs();
        let cp = gs.cp;
        match gs.path.last_mut() {
            None => gs.path.push(Pe::MoveTo(cp)),
            Some(Pe::MoveTo(p)) => *p = cp,
            Some(Pe::ClosePath) => gs.path.push(Pe::MoveTo(cp)),
            Some(pe) => {
                if pe.end() != Some(cp) {
                    gs.path.push(Pe::MoveTo(cp));
                }
            }
        }
    }

    fn lineto(&mut self, x: f64, y: f64) {
        self.next_pe();
        let gs = self.gs();
        gs.path.push(Pe::LineTo([x, y]));
        gs.cp = [x, y];
    }

    /// `pdf_path__curveto`: `v` where the first control point is the
    /// current point, `y` where the second is the end.
    fn curveto(&mut self, p: [f64; 6]) {
        self.next_pe();
        let gs = self.gs();
        let pe = if gs.cp == [p[0], p[1]] {
            Pe::CurveToV([p[2], p[3], p[4], p[5]])
        } else if [p[2], p[3]] == [p[4], p[5]] {
            Pe::CurveToY([p[0], p[1], p[2], p[3]])
        } else {
            Pe::CurveTo(p)
        };
        gs.path.push(pe);
        gs.cp = [p[4], p[5]];
    }

    /// `pdf_path__closepath`: back to the last subpath's start.
    fn closepath(&mut self) -> R {
        let gs = self.gs();
        let Some(Pe::MoveTo(start)) = gs.path.iter().rev().find(|p| matches!(p, Pe::MoveTo(_)))
        else {
            return Err("closepath without a current point".into());
        };
        gs.cp = *start;
        gs.path.push(Pe::ClosePath);
        Ok(())
    }

    /// `pdf_path__isarect`.
    fn isarect(path: &[Pe], ignore_rule: bool) -> bool {
        let [Pe::MoveTo(p0), Pe::LineTo(p1), Pe::LineTo(p2), Pe::LineTo(p3), Pe::ClosePath] = path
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
    /// and the operator.
    fn flush(&mut self, op: &[u8], even_odd: bool, ignore_rule: bool) {
        let path = std::mem::take(&mut self.gs().path);
        if path.is_empty() {
            return;
        }
        if Self::isarect(&path, ignore_rule) {
            let (p0, p2) = (path[0].points(), path[2].points());
            let r = [p0[0], p0[1], p2[0] - p0[0], p2[1] - p0[1]];
            for v in r {
                self.out.push(b' ');
                self.write_num(v, PREC);
            }
            self.out.extend_from_slice(b" re");
        } else {
            for pe in &path {
                for &v in pe.points() {
                    self.out.push(b' ');
                    self.write_num(v, PREC);
                }
                self.out.push(b' ');
                self.out.push(pe.op());
            }
        }
        self.out.push(b' ');
        self.out.extend_from_slice(op);
        if even_odd {
            self.out.push(b'*');
        }
        self.gs().path = path;
    }

    /// `pdf_dev_flushpath`: painted, and the path cleared.
    fn paint(&mut self, op: &[u8]) {
        self.flush(op, false, true);
        self.gs().path.clear();
    }

    /// `pdf_dev_clip`/`pdf_dev_eoclip`: the path and ` W`, the path kept
    /// (TeX Live 2026 writes no ` n` after it; the next `newpath` does).
    fn clip(&mut self, even_odd: bool) {
        self.flush(b"W", even_odd, false);
    }

    /// `pdf_dev_concat`: ` M cm` unless the identity; the path and the
    /// current point carried into the new space.
    fn concat(&mut self, m: [f64; 6]) -> R {
        if (m[0] * m[3] - m[1] * m[2]).abs() < EPSILON {
            return Err("Transformation matrix not invertible.".into());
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
            for (i, &v) in m.iter().enumerate() {
                self.out.push(b' ');
                self.write_num(v, if i < 4 { prec2 } else { prec0 });
            }
            self.out.extend_from_slice(b" cm");
            concat(&mut self.gs().ctm, &m);
        }
        let w = inverse(&m);
        let gs = self.gs();
        for pe in &mut gs.path {
            for p in pe.points_mut().chunks_mut(2) {
                transform(p, &w);
            }
        }
        transform(&mut gs.cp, &w);
        Ok(())
    }

    /// `pdf_dev_set_color` for both, stroke then fill: always written (TeX
    /// Live 2026's `pdf_color_compare` never finds two colours equal).
    fn set_color(&mut self, v: &[f64]) {
        super::pdf::dpx_color(&mut self.out, v, true);
        super::pdf::dpx_color(&mut self.out, v, false);
    }

    // ---- mpost.c -----------------------------------------------------------

    fn operator(&mut self, token: &[u8]) -> R {
        match token {
            b"add" => {
                let [a, b] = self.nums()?;
                self.push(Val::Num(a + b))
            }
            b"mul" => {
                let [a, b] = self.nums()?;
                self.push(Val::Num(a * b))
            }
            b"neg" => {
                let [a] = self.nums()?;
                self.push(Val::Num(-a))
            }
            b"sub" => {
                let [a, b] = self.nums()?;
                self.push(Val::Num(a - b))
            }
            b"div" => {
                let [a, b] = self.nums()?;
                self.push(Val::Num(a / b))
            }
            b"truncate" => {
                let [a] = self.nums()?;
                self.push(Val::Num(a.trunc()))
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
                    return Err("Stack underflow.".into());
                }
                self.stack.swap(n - 1, n - 2);
                Ok(())
            }
            b"moveto" | b"m" => {
                let [x, y] = self.nums()?;
                self.moveto(x, y);
                Ok(())
            }
            b"rmoveto" => {
                let [x, y] = self.nums()?;
                let cp = self.gs().cp;
                self.moveto(cp[0] + x, cp[1] + y);
                Ok(())
            }
            b"lineto" | b"l" => {
                let [x, y] = self.nums()?;
                self.lineto(x, y);
                Ok(())
            }
            b"rlineto" | b"r" => {
                let [x, y] = self.nums()?;
                let cp = self.gs().cp;
                self.lineto(cp[0] + x, cp[1] + y);
                Ok(())
            }
            b"curveto" | b"c" => {
                let p = self.nums::<6>()?;
                self.curveto(p);
                Ok(())
            }
            b"rcurveto" => {
                let mut p = self.nums::<6>()?;
                let cp = self.gs().cp;
                for k in 0..6 {
                    p[k] += cp[k % 2];
                }
                self.curveto(p);
                Ok(())
            }
            b"closepath" | b"p" => self.closepath(),
            b"newpath" | b"n" => {
                self.gs().path.clear();
                self.out.extend_from_slice(b" n");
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
                let top = self.gs().clone();
                self.gs.push(top);
                self.out.extend_from_slice(b" q");
                Ok(())
            }
            b"grestore" | b"Q" => {
                if self.gs.len() <= 1 {
                    return Err("Too many grestores.".into());
                }
                self.gs.pop();
                self.out.extend_from_slice(b" Q");
                Ok(())
            }
            b"concat" | b"t" => {
                let v = self.stack.pop();
                self.concat(Self::array::<6>(v)?)
            }
            b"scale" | b"s" => {
                let [x, y] = self.nums()?;
                self.concat([x, 0.0, 0.0, y, 0.0, 0.0])
            }
            b"rotate" => {
                // MP_CMODE_MPOST: clockwise
                let [a] = self.nums()?;
                let a = a * std::f64::consts::PI / 180.0;
                self.concat([a.cos(), -a.sin(), a.sin(), a.cos(), 0.0, 0.0])
            }
            b"translate" => {
                let [x, y] = self.nums()?;
                self.concat([1.0, 0.0, 0.0, 1.0, x, y])
            }
            b"setdash" | b"sd" => {
                let [offset] = self.nums()?;
                let Some(Val::Arr(pattern)) = self.stack.pop() else {
                    return Err("setdash without an array".into());
                };
                if pattern.len() > 16 {
                    return Err("Too many dashes...".into());
                }
                let pattern: Vec<f64> = pattern
                    .into_iter()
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
                if self.gs().linecap != v {
                    self.out.extend_from_slice(format!(" {v} J").as_bytes());
                    self.gs().linecap = v;
                }
                Ok(())
            }
            b"setlinejoin" | b"lj" => {
                let [v] = self.nums()?;
                let v = v as i32;
                if self.gs().linejoin != v {
                    self.out.extend_from_slice(format!(" {v} j").as_bytes());
                    self.gs().linejoin = v;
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
                if self.gs().miterlimit != v {
                    self.out.push(b' ');
                    self.write_num(v, PREC);
                    self.out.extend_from_slice(b" M");
                    self.gs().miterlimit = v;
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
                let cp = self.gs().cp;
                self.push(Val::Num(cp[0]))?;
                self.push(Val::Num(cp[1]))
            }
            b"dtransform" => self.dtransform(false),
            b"idtransform" => self.dtransform(true),
            b"hlw" => self.run(b"0 dtransform exch truncate exch idtransform pop setlinewidth"),
            b"vlw" => self.run(b"0 exch dtransform truncate idtransform setlinewidth pop"),
            b"B" => self.run(b"gsave fill grestore"),
            b"def" => {
                self.stack.pop();
                self.stack.pop();
                Ok(())
            }
            _ => Err(format!(
                "MetaPost operator `{}' not supported",
                String::from_utf8_lossy(token)
            )),
        }
    }

    /// `pdf_dev_setlinewidth`.
    fn setlinewidth(&mut self, v: f64) {
        if self.gs().linewidth != v {
            self.out.push(b' ');
            self.write_num(v, PREC);
            self.out.extend_from_slice(b" w");
            self.gs().linewidth = v;
        }
    }

    /// `pdf_dev_setdash`: always written.
    fn setdash(&mut self, pattern: &[f64], offset: f64) {
        self.out.extend_from_slice(b" [");
        for &v in pattern {
            self.out.push(b' ');
            self.write_num(v, PREC);
        }
        self.out.extend_from_slice(b"] ");
        self.write_num(offset, PREC);
        self.out.extend_from_slice(b" d");
    }

    /// `dtransform` and `idtransform`: by the matrix given, else by the
    /// CTM in mpost.c's device space (`ps_dev_CTM`).
    fn dtransform(&mut self, inverse_of: bool) -> R {
        let m = match self.stack.last() {
            Some(Val::Arr(_)) => {
                let v = self.stack.pop();
                Self::array::<6>(v)?
            }
            _ => self.gs().ctm.map(|v| v * DEVICE_RESOLUTION),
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
        self.push(Val::Num(x))?;
        self.push(Val::Num(y))
    }

    /// `mp_parse_body`.
    fn run(&mut self, s: &[u8]) -> R {
        let mut i = skip_white(s, 0);
        while i < s.len() {
            let c = s[i];
            if c.is_ascii_digit() || (i + 1 < s.len() && matches!(c, b'+' | b'-' | b'.')) {
                let (v, next) = strtod(s, i);
                if next < s.len() && !b"<([{/%".contains(&s[next]) && !s[next].is_ascii_whitespace()
                {
                    return Err("Unkown PostScript operator.".into());
                }
                self.push(Val::Num(v))?;
                i = next;
            } else if c == b'[' {
                let (a, next) = parse_array(s, i).ok_or("bad array")?;
                self.push(a)?;
                i = next;
            } else if matches!(c, b'(' | b'<' | b'/') {
                return Err("MetaPost strings and names (text) not supported".into());
            } else {
                let start = i;
                while i < s.len() && !is_delim(s[i]) && !is_space(s[i]) {
                    i += 1;
                }
                if i == start {
                    return Err("bad token".into());
                }
                self.operator(&s[start..i])?;
            }
            i = skip_white(s, i);
        }
        Ok(())
    }
}

/// pdfparse.c's `is_space` (PDF white space, NUL among it).
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\x0c' | b'\r' | b'\n' | 0)
}

/// pdfparse.c's `is_delim`.
fn is_delim(c: u8) -> bool {
    matches!(
        c,
        b'(' | b')' | b'/' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'%'
    )
}

/// pdfparse.c's `skip_white`: white space and comments.
fn skip_white(s: &[u8], mut i: usize) -> usize {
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

/// pdfparse.c's `parse_pdf_array`, for MetaPost's arrays of numbers.
fn parse_array(s: &[u8], start: usize) -> Option<(Val, usize)> {
    let mut i = start + 1;
    let mut a = Vec::new();
    loop {
        i = skip_white(s, i);
        match s.get(i)? {
            b']' => return Some((Val::Arr(a), i + 1)),
            b'[' => {
                let (_, next) = parse_array(s, i)?;
                a.push(None);
                i = next;
            }
            _ => {
                let (v, next) = strtod(s, i);
                if next == i {
                    return None;
                }
                a.push(Some(v));
                i = next;
            }
        }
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

/// `mps_include_page`: the form's box (the picture's `%%BoundingBox`) and
/// content, which begins with the colour stack's top (`fill`, `stroke`,
/// `pdf_doc_begin_grabbing`'s `pdf_dev_reset_color(1)`).
pub fn form(data: &[u8], fill: &[f64], stroke: &[f64]) -> Result<([f64; 4], Vec<u8>), String> {
    let (bbox, _) = scan_bbox(data)
        .ok_or("Error occured while scanning MetaPost file headers: Could not find BoundingBox.")?;
    let body = &data[skip_prolog(data)..];
    let mut it = Interp {
        out: Vec::new(),
        stack: Vec::new(),
        gs: vec![Gs::new(), Gs::new()],
    };
    super::pdf::dpx_color(&mut it.out, stroke, true);
    super::pdf::dpx_color(&mut it.out, fill, false);
    it.run(body)
        .map_err(|e| format!("Errors occured while interpreting MPS file: {e}"))?;
    // `pdf_dev_grestore_to`: what is left open closed
    for _ in 2..it.gs.len() {
        it.out.extend_from_slice(b" Q");
    }
    Ok((bbox, it.out))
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
    fn text_is_refused() {
        let mps = b"%!PS\n%%BoundingBox: 0 0 1 1\n%%EndProlog\n(a) cmr10 9.96 fshow\n";
        assert!(form(mps, &[0.0], &[0.0]).is_err());
    }
}
