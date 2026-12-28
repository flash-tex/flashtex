//! dvipdfmx's `\special` language, as the `xetex` and `dvipdfmx` drivers of
//! real packages emit it (`xetex.def`, `l3backend-xetex.def`, `hxetex.def`,
//! `pgfsys-xetex.def`, xcolor), read from its documentation
//! (`dvipdfmx-special.pdf`, the dvipdfmx manual) and from what TeX Live
//! 2026's `xdvipdfmx` measurably does with it (PLAN.md §3.2). dvipdfmx is
//! not ported.
//!
//! Each special acts on the display list being built (colours, PDF
//! operators, transformations, images, forms, links, destinations) or on
//! the document (named objects, the outline, the document information).
//! A special that is not understood is counted by its first word
//! ([`Doc::unknown`]) and reported, never silently dropped.

use super::cmap::{reencode, CMap, ToUnicode};
use super::doc::{Col, Named, Outline, Paint, Phantom, Tracking};
use super::page::{fx, Builder, Metrics};
use super::pdfobj::{Dict, Obj, Parser};
use flashtex_display_list::page::{paint, Item, Path};
use flashtex_engine::displaylist::fixed::{Fx, Mat};

/// The specials of a page's bytes, in order, read as they are asked for
/// (for the scan dvipdfmx makes before a page: its size).
pub fn scan_specials(b: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut i = 0usize;
    let rd = move |i: usize, n: usize| -> Option<u32> {
        Some(
            b.get(i..i + n)?
                .iter()
                .fold(0u32, |a, &c| (a << 8) | c as u32),
        )
    };
    std::iter::from_fn(move || {
        while i < b.len() {
            let op = b[i];
            i += 1;
            let skip = match op {
                0..=127 | 138 | 140..=142 | 147 | 152 | 161 | 166 | 171..=234 => 0,
                // set1..4, put1..4, fnt1..4: 1 to 4 bytes
                128..=131 => op as usize - 127,
                133..=136 => op as usize - 132,
                235..=238 => op as usize - 234,
                132 | 137 => 8,
                139 => 44,
                143..=146 => op as usize - 142,
                148..=151 => op as usize - 147,
                153..=156 => op as usize - 152,
                157..=160 => op as usize - 156,
                162..=165 => op as usize - 161,
                167..=170 => op as usize - 166,
                239..=242 => {
                    let n = op as usize - 238;
                    let Some(k) = rd(i, n) else { break };
                    let st = i + n;
                    i = st + k as usize;
                    if let Some(s) = b.get(st..i) {
                        return Some(s);
                    }
                    0
                }
                243..=246 => {
                    let n = op as usize - 242;
                    let Some(a) = rd(i + n + 12, 1) else { break };
                    let Some(l) = rd(i + n + 13, 1) else { break };
                    n + 14 + a as usize + l as usize
                }
                247 => {
                    let Some(k) = rd(i + 13, 1) else { break };
                    14 + k as usize
                }
                252 => {
                    let Some(fl) = rd(i + 8, 2) else { break };
                    let Some(l) = rd(i + 10, 1) else { break };
                    let mut n = 11 + l as usize + 4;
                    for f in [0x0200, 0x1000, 0x2000, 0x4000] {
                        if fl & f != 0 {
                            n += 4;
                        }
                    }
                    n
                }
                253 => {
                    let Some(k) = rd(i + 4, 2) else { break };
                    6 + 10 * k as usize
                }
                254 => {
                    let Some(l) = rd(i, 2) else { break };
                    let j = i + 2 + 2 * l as usize;
                    let Some(k) = rd(j + 4, 2) else { break };
                    2 + 2 * l as usize + 6 + 10 * k as usize
                }
                _ => break,
            };
            i += skip;
        }
        None
    })
    .fuse()
}

/// What a special does to the paper, as dvi.c's `scan_special` reads it
/// before the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PaperOp {
    /// `pdf:pagesize width W`: this page's width (bp).
    Width(Fx),
    /// `pdf:pagesize height H`.
    Height(Fx),
    /// `pdf:pagesize default`: this page's size is the paper's.
    Default,
    /// `papersize=W,H` (also `pdf:papersize`, `x:papersize`): the paper,
    /// for this page and the pages after it.
    Paper(Fx, Fx),
    /// `landscape`: from this page on, the first time, the page on its side.
    Landscape,
}

/// The paper operations of special `s`, in order (none if it is not a
/// paper special). As `scan_special`: `pdf:pagesize` takes the keywords
/// `width`, `height` and `default` (and the offsets, not kept), stopping
/// at what is not a C identifier; `landscape` and `papersize` may be in
/// any namespace; `papersize` takes
/// two lengths, `=` and a comma optional, quoted or not. `pdf:pagesize`'s
/// lengths are magnified by `\mag` (`*wd = tmp * dvi_tell_mag()`, a `true`
/// length divided by it first: `dpx_util_read_length(&tmp,
/// dvi_tell_mag(), ..)`), `papersize`'s are not.
pub fn paper_of(s: &[u8], mag: i32) -> Vec<PaperOp> {
    let t = trim(s);
    let ident = |p: &mut Parser| -> Option<Vec<u8>> {
        p.skip_white();
        let st = p.i;
        while p.i < p.s.len() && (p.s[p.i].is_ascii_alphanumeric() || p.s[p.i] == b'_') {
            if p.i == st && p.s[p.i].is_ascii_digit() {
                break;
            }
            p.i += 1;
        }
        (p.i > st).then(|| p.s[st..p.i].to_vec())
    };
    let mut p = Parser::new(t);
    let Some(mut q) = ident(&mut p) else {
        return Vec::new();
    };
    let mut ns_pdf = false;
    if matches!(q.as_slice(), b"pdf" | b"x" | b"dvipdfmx") {
        p.skip_white();
        if p.s.get(p.i) == Some(&b':') {
            ns_pdf = q == b"pdf";
            p.i += 1;
            match ident(&mut p) {
                Some(k) => q = k,
                None => return Vec::new(),
            }
        }
    }
    p.skip_white();
    let mut ops = Vec::new();
    if q == b"landscape" {
        ops.push(PaperOp::Landscape);
    } else if ns_pdf && q == b"pagesize" {
        let m = mag as f64 / 1000.0;
        p.mag = m;
        while let Some(k) = ident(&mut p) {
            match k.as_slice() {
                b"width" | b"height" | b"xoffset" | b"yoffset" => {
                    let Some(v) = p.dimension() else { break };
                    match k.as_slice() {
                        b"width" => ops.push(PaperOp::Width(fx(v * m))),
                        b"height" => ops.push(PaperOp::Height(fx(v * m))),
                        _ => {}
                    }
                }
                b"default" => ops.push(PaperOp::Default),
                _ => {}
            }
        }
    } else if q == b"papersize" {
        if p.s.get(p.i) == Some(&b'=') {
            p.i += 1;
        }
        p.skip_white();
        let quote = match p.s.get(p.i) {
            Some(&c @ (b'\'' | b'"')) => {
                p.i += 1;
                Some(c)
            }
            _ => None,
        };
        // the lengths, split at the comma (a dimension reads up to it)
        let rest = p.rest();
        let (a, b) = match rest.iter().position(|&c| c == b',') {
            Some(k) => (&rest[..k], &rest[k + 1..]),
            None => {
                let mut r = Parser::new(rest);
                let st = r.i;
                if r.dimension().is_none() {
                    return ops;
                }
                (&rest[st..r.i], &rest[r.i..])
            }
        };
        let b = match quote {
            Some(c) => match b.iter().position(|&x| x == c) {
                Some(k) => &b[..k],
                None => return ops,
            },
            None => b,
        };
        let (Some(w), Some(h)) = (Parser::new(a).dimension(), Parser::new(b).dimension()) else {
            return ops;
        };
        ops.push(PaperOp::Paper(fx(w), fx(h)));
    }
    ops
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum HtmlTag {
    Open,
    Close,
    Empty,
}

/// spc_html.c's read_html_tag: `<name key="value" key='value' ...>`,
/// `</name>`, `<name .../>`; the name and keys lowercased. An attribute
/// without a quoted value is an error (the whole tag is not read).
/// A tag's name, its attributes (key, value) and its kind.
type HtmlTagParts = (Vec<u8>, Vec<(Vec<u8>, Vec<u8>)>, HtmlTag);

fn html_tag(r: &[u8]) -> Option<HtmlTagParts> {
    let sp = |c: u8| c.is_ascii_whitespace() || c == 0x0b;
    let mut i = 0;
    let skip = |i: &mut usize| {
        while *i < r.len() && sp(r[*i]) {
            *i += 1;
        }
    };
    skip(&mut i);
    if r.get(i) != Some(&b'<') {
        return None;
    }
    i += 1;
    skip(&mut i);
    let mut kind = HtmlTag::Open;
    if r.get(i) == Some(&b'/') {
        kind = HtmlTag::Close;
        i += 1;
        skip(&mut i);
    }
    let delim = |c: u8| c == b'>' || c == b'/' || sp(c);
    let st = i;
    while i < r.len() && i - st < 127 && !delim(r[i]) {
        i += 1;
    }
    if i == st || i >= r.len() || !delim(r[i]) {
        return None;
    }
    let name = r[st..i].to_ascii_lowercase();
    skip(&mut i);
    let mut attrs = Vec::new();
    while i < r.len() && r[i] != b'/' && r[i] != b'>' {
        // parse_key_val
        let ks = i;
        while i < r.len() && (r[i].is_ascii_alphanumeric() || r[i] == b'-' || r[i] == b':') {
            i += 1;
        }
        if i == ks || i + 2 >= r.len() || r[i] != b'=' || !matches!(r[i + 1], b'"' | b'\'') {
            return None;
        }
        let key = r[ks..i].to_ascii_lowercase();
        let q = r[i + 1];
        i += 2;
        let vs = i;
        while i < r.len() && r[i] != q {
            i += 1;
        }
        if i >= r.len() {
            return None;
        }
        attrs.push((key, r[vs..i].to_vec()));
        i += 1;
        skip(&mut i);
    }
    if r.get(i) == Some(&b'/') {
        kind = HtmlTag::Empty;
        i += 1;
        skip(&mut i);
    }
    if r.get(i) != Some(&b'>') {
        return None;
    }
    Some((name, attrs, kind))
}

/// spc_html.c's fqurl: `name` after the `<base href>` (its trailing `/`
/// dropped, a `/` put between unless `name` starts with one).
fn fqurl(base: Option<&[u8]>, name: &[u8]) -> Vec<u8> {
    let mut q = Vec::new();
    if let Some(b) = base.filter(|b| !b.is_empty()) {
        q.extend_from_slice(b);
        if q.last() == Some(&b'/') {
            q.pop();
        }
        if !name.is_empty() && name[0] != b'/' {
            q.push(b'/');
        }
    }
    q.extend_from_slice(name);
    q
}

/// `dvipdfmx:config g X` or `g X,Y` (dvipdfmx.c's read_config_special,
/// then its `-g` option): the annotation margin, `(x, y)` in bp; `None` if
/// `s` is no such special. dpxutil.c's dpx_util_read_length reads each
/// length: a number, then a unit (bp without one; `true` allowed).
pub fn config_grow(s: &[u8]) -> Option<(f64, f64)> {
    let r = trim(s).strip_prefix(b"dvipdfmx:")?;
    let mut p = Parser::new(r);
    if !p.keyword(b"config") {
        return None;
    }
    p.skip_white();
    // parse_ident's characters
    let ident = |p: &mut Parser| -> Vec<u8> {
        let st = p.i;
        while p.i < p.s.len()
            && (p.s[p.i].is_ascii_alphanumeric() || b"!\"#$&'*+,-.:;=?@\\^_`|~".contains(&p.s[p.i]))
        {
            p.i += 1;
        }
        p.s[st..p.i].to_vec()
    };
    let opt = ident(&mut p);
    // getopt: `-g` takes the next argument, `-gX` the rest of the word
    let arg = match opt.as_slice() {
        b"g" => {
            p.skip_white();
            ident(&mut p)
        }
        [b'g', rest @ ..] => rest.to_vec(),
        _ => return None,
    };
    let len = |t: &[u8]| -> f64 {
        // parse_float_decimal and atof, then the unit
        let mut i = 0;
        if matches!(t.first(), Some(b'+' | b'-')) {
            i = 1;
        }
        while i < t.len() && (t[i].is_ascii_digit() || t[i] == b'.') {
            i += 1;
        }
        let v: f64 = std::str::from_utf8(&t[..i])
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or(0.0);
        let u = t[i..].strip_prefix(b"true").unwrap_or(&t[i..]);
        let k = match u {
            b"pt" => 72.0 / 72.27,
            b"in" => 72.0,
            b"cm" => 72.0 / 2.54,
            b"mm" => 72.0 / 25.4,
            b"pc" => 12.0 * 72.0 / 72.27,
            b"dd" => 1238.0 / 1157.0 * 72.0 / 72.27,
            b"cc" => 12.0 * 1238.0 / 1157.0 * 72.0 / 72.27,
            b"sp" => 72.0 / (72.27 * 65536.0),
            _ => 1.0,
        };
        v * k
    };
    Some(match arg.iter().position(|&c| c == b',') {
        Some(c) => (len(&arg[..c]), len(&arg[c + 1..])),
        None => {
            let g = len(&arg);
            (g, g)
        }
    })
}

fn trim(s: &[u8]) -> &[u8] {
    let st = s
        .iter()
        .position(|c| !c.is_ascii_whitespace())
        .unwrap_or(s.len());
    &s[st..]
}

/// Components with 3 decimals, as dvipdfmx writes them (measured: xcolor's
/// `rgb 0.7843 0.3921 0` is `.784 .392 0 rg`): pdfcolor.c's `ROUND(v,
/// 0.001)`, `floor(v / 0.001 + 0.5) * 0.001`, written with `%g`. Dividing
/// is not multiplying by 1000: `0.8855 / 0.001` is 885.4999…, so `.885`
/// (beamer's mirage theme), where `(0.8855 * 1000.0).round()` gave `.886`.
/// The thousandths are divided by 1000 (not multiplied by 0.001) so the
/// value is the decimal's nearest double, as `%g` prints it.
fn rounded(c: Col) -> Col {
    Col(c
        .0
        .into_iter()
        .map(|v| (v / 0.001 + 0.5).floor() / 1000.0)
        .collect())
}

/// A colour of a `color` or `background` special (spc_util.c's
/// spc_read_color_color): `rgb r g b`, `cmyk c m y k`, `gray g`,
/// `hsb h s b` or a colour name ([`named_color`]). Nothing else: not
/// `grey`, a bare number or an array.
pub fn read_color(p: &mut Parser) -> Option<Col> {
    read_color_exact(p).map(rounded)
}

/// [`read_color`]'s colour as given, not rounded. One with a value outside
/// 0 to 1 is black: pdf_color_rgbcolor and its like refuse it, which
/// spc_read_color_color does not look at, and the colour stays what it was
/// made as (color.sty's `\definecolor{x}{rgb}{255,0,0}`).
fn read_color_exact(p: &mut Parser) -> Option<Col> {
    let w = p.word()?.to_vec();
    let nums =
        |p: &mut Parser, n: usize| -> Option<Vec<f64>> { (0..n).map(|_| read_number(p)).collect() };
    let c = match w.as_slice() {
        b"rgb" => Col(nums(p, 3)?),
        b"cmyk" => Col(nums(p, 4)?),
        b"gray" => Col(nums(p, 1)?),
        b"hsb" => {
            let v = nums(p, 3)?;
            Col(hsb_to_rgb(v[0], v[1], v[2]).to_vec())
        }
        _ => named_color(&w)?,
    };
    let valid = c.0.iter().all(|v| (0.0..=1.0).contains(v));
    Some(if valid { c } else { Col::black() })
}

/// One number of spc_util.c's `spc_util_read_numbers`.
fn read_number(p: &mut Parser) -> Option<f64> {
    let (v, end) = parse_float_decimal(p.s, skip_blank(p.s, p.i));
    if v.is_some() {
        p.i = end;
    }
    v
}

/// A colour special's colour: [`read_color`]'s, or a spot colour
/// (`spot NAME TINT`, tint 0 to 1, pdf_color_spotcolor) with a grey of its
/// tint standing in for it in the display list.
fn read_color_or_spot(p: &mut Parser) -> Option<(Col, Option<super::doc::Spot>)> {
    let at = p.i;
    match read_spot(p) {
        Some(Paint::Spot(name, tint)) => Some((rounded(Col(vec![1.0 - tint])), Some((name, tint)))),
        Some(Paint::Device(c) | Paint::Typed(c)) => Some((Col(c), None)),
        None => {
            p.i = at;
            read_color(p).map(|c| (c, None))
        }
    }
}

/// `spot NAME TINT`, a spot colour of a `background` special (spc_util.c's
/// spc_read_color_color; `NAME` a C identifier, `parse_c_ident`); black for
/// a tint outside 0 to 1, as in [`read_color_exact`].
fn read_spot(p: &mut Parser) -> Option<Paint> {
    if p.word()? != b"spot" {
        return None;
    }
    let name = p.word()?.to_vec();
    let ident = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_';
    if name.is_empty() || name[0].is_ascii_digit() || !name.iter().all(ident) {
        return None;
    }
    let tint = read_number(p)?;
    Some(if (0.0..=1.0).contains(&tint) {
        Paint::Spot(name, tint)
    } else {
        Paint::Device(Col::black().0)
    })
}

/// A colour of a `pdf:` special (spc_util.c's spc_read_color_pdf): one,
/// three or four numbers (gray, RGB, CMYK), in `[...]` or not, or a
/// colour name; `/DeviceGray`, `/DeviceRGB`, `/DeviceCMYK` and their
/// components. What it tried to read is consumed when it fails, as the C
/// leaves it.
pub fn read_pdf_color(p: &mut Parser) -> Option<Col> {
    read_pdf_color_exact(p).map(|(c, _)| rounded(c))
}

/// [`read_pdf_color`]'s colour as given, not rounded, and whether its
/// colour space was named (`/DeviceRGB [...]`).
fn read_pdf_color_exact(p: &mut Parser) -> Option<(Col, bool)> {
    p.skip_white();
    let mut n = None;
    if p.peek() == Some(b'/') {
        n = match p.name()?.as_slice() {
            b"DeviceGray" => Some(1),
            b"DeviceRGB" => Some(3),
            b"DeviceCMYK" => Some(4),
            // `/Pattern`, `@colorspace`: not carried out
            _ => return None,
        };
    }
    let array = p.peek() == Some(b'[');
    if array {
        p.i += 1;
    }
    let mut v = Vec::new();
    while v.len() < n.unwrap_or(4) {
        match p.number() {
            Some(x) => v.push(x),
            None => break,
        }
    }
    let c = match (n, v.len()) {
        (Some(n), k) if k != n => return None,
        (_, 1 | 3 | 4) => Col(v),
        (Some(_), _) => return None,
        _ => named_color(p.word()?)?,
    };
    if array {
        if p.peek() != Some(b']') {
            return None;
        }
        p.i += 1;
    }
    Some((c, n.is_some()))
}

/// spc_util.c's rgb_color_from_hsv, as written (`h` = 1 is case 6).
fn hsb_to_rgb(h: f64, s: f64, v: f64) -> [f64; 3] {
    if s == 0.0 {
        return [v, v, v];
    }
    let h6 = h * 6.0;
    let i = h6 as i32;
    let f = h6 - i as f64;
    let (v1, v2, v3) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match i {
        0 => [v, v3, v1],
        1 => [v2, v, v1],
        2 => [v1, v, v3],
        3 => [v1, v2, v],
        4 => [v3, v1, v],
        5 | 6 => [v, v1, v2],
        _ => [v, v, v],
    }
}

/// The dvips colour names dvipdfmx knows (spc_util.c's `colordefs`, in
/// its order): CMYK, except `Gray`, `Black` and `White`, which are gray
/// (measured: `color push Black` is `0 g`). color.sty's `named` model
/// (xetex.def) writes these names into its `color` specials.
fn named_color(w: &[u8]) -> Option<Col> {
    let cmyk = |c: f64, m: f64, y: f64, k: f64| Some(Col(vec![c, m, y, k]));
    match w {
        b"GreenYellow" => cmyk(0.15, 0.0, 0.69, 0.0),
        b"Yellow" => cmyk(0.0, 0.0, 1.0, 0.0),
        b"Goldenrod" => cmyk(0.0, 0.1, 0.84, 0.0),
        b"Dandelion" => cmyk(0.0, 0.29, 0.84, 0.0),
        b"Apricot" => cmyk(0.0, 0.32, 0.52, 0.0),
        b"Peach" => cmyk(0.0, 0.5, 0.7, 0.0),
        b"Melon" => cmyk(0.0, 0.46, 0.5, 0.0),
        b"YellowOrange" => cmyk(0.0, 0.42, 1.0, 0.0),
        b"Orange" => cmyk(0.0, 0.61, 0.87, 0.0),
        b"BurntOrange" => cmyk(0.0, 0.51, 1.0, 0.0),
        b"Bittersweet" => cmyk(0.0, 0.75, 1.0, 0.24),
        b"RedOrange" => cmyk(0.0, 0.77, 0.87, 0.0),
        b"Mahogany" => cmyk(0.0, 0.85, 0.87, 0.35),
        b"Maroon" => cmyk(0.0, 0.87, 0.68, 0.32),
        b"BrickRed" => cmyk(0.0, 0.89, 0.94, 0.28),
        b"Red" => cmyk(0.0, 1.0, 1.0, 0.0),
        b"OrangeRed" => cmyk(0.0, 1.0, 0.5, 0.0),
        b"RubineRed" => cmyk(0.0, 1.0, 0.13, 0.0),
        b"WildStrawberry" => cmyk(0.0, 0.96, 0.39, 0.0),
        b"Salmon" => cmyk(0.0, 0.53, 0.38, 0.0),
        b"CarnationPink" => cmyk(0.0, 0.63, 0.0, 0.0),
        b"Magenta" => cmyk(0.0, 1.0, 0.0, 0.0),
        b"VioletRed" => cmyk(0.0, 0.81, 0.0, 0.0),
        b"Rhodamine" => cmyk(0.0, 0.82, 0.0, 0.0),
        b"Mulberry" => cmyk(0.34, 0.9, 0.0, 0.02),
        b"RedViolet" => cmyk(0.07, 0.9, 0.0, 0.34),
        b"Fuchsia" => cmyk(0.47, 0.91, 0.0, 0.08),
        b"Lavender" => cmyk(0.0, 0.48, 0.0, 0.0),
        b"Thistle" => cmyk(0.12, 0.59, 0.0, 0.0),
        b"Orchid" => cmyk(0.32, 0.64, 0.0, 0.0),
        b"DarkOrchid" => cmyk(0.4, 0.8, 0.2, 0.0),
        b"Purple" => cmyk(0.45, 0.86, 0.0, 0.0),
        b"Plum" => cmyk(0.5, 1.0, 0.0, 0.0),
        b"Violet" => cmyk(0.79, 0.88, 0.0, 0.0),
        b"RoyalPurple" => cmyk(0.75, 0.9, 0.0, 0.0),
        b"BlueViolet" => cmyk(0.86, 0.91, 0.0, 0.04),
        b"Periwinkle" => cmyk(0.57, 0.55, 0.0, 0.0),
        b"CadetBlue" => cmyk(0.62, 0.57, 0.23, 0.0),
        b"CornflowerBlue" => cmyk(0.65, 0.13, 0.0, 0.0),
        b"MidnightBlue" => cmyk(0.98, 0.13, 0.0, 0.43),
        b"NavyBlue" => cmyk(0.94, 0.54, 0.0, 0.0),
        b"RoyalBlue" => cmyk(1.0, 0.5, 0.0, 0.0),
        b"Blue" => cmyk(1.0, 1.0, 0.0, 0.0),
        b"Cerulean" => cmyk(0.94, 0.11, 0.0, 0.0),
        b"Cyan" => cmyk(1.0, 0.0, 0.0, 0.0),
        b"ProcessBlue" => cmyk(0.96, 0.0, 0.0, 0.0),
        b"SkyBlue" => cmyk(0.62, 0.0, 0.12, 0.0),
        b"Turquoise" => cmyk(0.85, 0.0, 0.2, 0.0),
        b"TealBlue" => cmyk(0.86, 0.0, 0.34, 0.02),
        b"Aquamarine" => cmyk(0.82, 0.0, 0.3, 0.0),
        b"BlueGreen" => cmyk(0.85, 0.0, 0.33, 0.0),
        b"Emerald" => cmyk(1.0, 0.0, 0.5, 0.0),
        b"JungleGreen" => cmyk(0.99, 0.0, 0.52, 0.0),
        b"SeaGreen" => cmyk(0.69, 0.0, 0.5, 0.0),
        b"Green" => cmyk(1.0, 0.0, 1.0, 0.0),
        b"ForestGreen" => cmyk(0.91, 0.0, 0.88, 0.12),
        b"PineGreen" => cmyk(0.92, 0.0, 0.59, 0.25),
        b"LimeGreen" => cmyk(0.5, 0.0, 1.0, 0.0),
        b"YellowGreen" => cmyk(0.44, 0.0, 0.74, 0.0),
        b"SpringGreen" => cmyk(0.26, 0.0, 0.76, 0.0),
        b"OliveGreen" => cmyk(0.64, 0.0, 0.95, 0.4),
        b"RawSienna" => cmyk(0.0, 0.72, 1.0, 0.45),
        b"Sepia" => cmyk(0.0, 0.83, 1.0, 0.7),
        b"Brown" => cmyk(0.0, 0.81, 1.0, 0.6),
        b"Tan" => cmyk(0.14, 0.42, 0.56, 0.0),
        b"Gray" => Some(Col(vec![0.5])),
        b"Black" => Some(Col(vec![0.0])),
        b"White" => Some(Col(vec![1.0])),
        _ => None,
    }
}

impl<M: Metrics> Builder<'_, M> {
    /// Carry out one special. On a page at `\mag` 1000, what it writes
    /// into the page as dvipdfmx writes it is kept with the items it made
    /// ([`super::doc::DpxOut`]).
    pub fn special(&mut self, s: &[u8]) {
        // (in a form too: kept if the form is made only of these)
        let depth = self.streams.len();
        let on_page = self.mag == 1000;
        let start = self.cur_ref().dl.items.len();
        let cw = self.cur_ref().sup.color_writes.len();
        self.dpx_buf = None;
        self.dpx_reset_fonts = false;
        self.dpx_cw = None;
        self.special_inner(s);
        if let Some(bytes) = self.dpx_buf.take() {
            if on_page && self.streams.len() == depth {
                let reset_fonts = self.dpx_reset_fonts;
                let cw = self.dpx_cw.take().unwrap_or(cw);
                let st = self.cur();
                let end = st.dl.items.len();
                st.sup.dpx.push(super::doc::DpxOut {
                    start,
                    end,
                    cw,
                    bytes,
                    reset_fonts,
                });
            }
        }
    }

    /// The special being carried out writes `b` into the page (claiming
    /// the items it makes for these bytes).
    pub(super) fn dpx(&mut self, b: &[u8]) {
        self.dpx_buf
            .get_or_insert_with(Vec::new)
            .extend_from_slice(b);
    }

    /// `pdf_dev_concat`'s ` a b c d e f cm` (none for the identity).
    fn dpx_concat(&mut self, m: [f64; 6]) -> bool {
        self.dpx(b"");
        let eps = 2.5e-16;
        // pdf_dev_concat refuses a matrix that is not invertible: no `cm`,
        // its CTM kept (TeX Live 2026: `x:scale 1e-9 1e-9` writes none,
        // `x:scale 1e-5 1e-5` does)
        if (m[0] * m[3] - m[1] * m[2]).abs() < eps {
            self.doc
                .diag("Transformation matrix not invertible.".into());
            return false;
        }
        if (m[0] - 1.0).abs() > eps
            || m[1].abs() > eps
            || m[2].abs() > eps
            || (m[3] - 1.0).abs() > eps
            || m[4].abs() > eps
            || m[5].abs() > eps
        {
            let mut b = vec![b' '];
            for (i, v) in m.iter().enumerate() {
                if i > 0 {
                    b.push(b' ');
                }
                super::pdfdev::p_dtoa(*v, if i < 4 { 5 } else { 3 }, &mut b);
            }
            b.extend_from_slice(b" cm");
            self.dpx(&b);
        }
        true
    }

    /// `pdf_dev_put_image` on a page at `\mag` 1000: ` q`, `ti->matrix`
    /// moved to the special's point (less `pdf:bcontent`'s origin) after
    /// `pdf_ximage_scale_image`'s `m1`, the clip `r` (`pdf_dev_rectclip`
    /// in the fitted space), ` /name Do` and ` Q`, which resets
    /// dvipdfmx's fonts.
    fn dpx_put(&mut self, ti: &Info, m1: &[f64; 6], r: Option<[f64; 4]>, name: &str) {
        if self.mag != 1000 {
            return;
        }
        let (_, (rx, ry)) = self.dpx_point();
        let mut m = ti.matrix;
        m[4] += rx;
        m[5] += ry;
        concat(&mut m, m1);
        self.dpx(b" q");
        let _ = self.dpx_concat(m);
        if let Some(r) = r {
            let mut b = b" n ".to_vec();
            for (i, v) in [r[0], r[1], r[2] - r[0], r[3] - r[1]].iter().enumerate() {
                if i > 0 {
                    b.push(b' ');
                }
                super::pdfdev::p_dtoa(*v, 3, &mut b);
            }
            b.extend_from_slice(b" re W n");
            self.dpx(&b);
        }
        self.dpx(format!(" /{name} Do Q").as_bytes());
        self.dpx_reset_fonts = true;
    }

    /// The colour stack's top as `pdf_doc_begin_grabbing` writes it at a
    /// form's start (fill, stroke).
    fn grab_colors(&self) -> (Vec<f64>, Vec<f64>) {
        let (f, s) = self
            .doc
            .color_current()
            .unwrap_or((Col::black(), Col::black()));
        (super::page::dpx_rounded(f).0, super::page::dpx_rounded(s).0)
    }

    /// Load picture `path`, named `ident` in the special, PDF page `page`
    /// and box `pagebox` as given: [`postscript_as_pdf`], then the image
    /// cache. A MetaPost picture is one form per name, page and box
    /// (`pdf_ximage_findresource`), drawn in the colour its first load
    /// grabbed (`mps_include_page`), and that load ends dvipdfmx's
    /// grabbing on the page ([`Self::grabbing_ended`]) before the
    /// picture is placed; one with text is a form of this document's
    /// ([`Self::mps_form`]). `dict`: the entries the special gives the image.
    fn load_picture(
        &mut self,
        ident: &str,
        path: &str,
        page: Option<i32>,
        pagebox: Option<i32>,
        dict: Option<Dict>,
    ) -> Result<Named, String> {
        // (a name no special can write)
        let form = [b"\0mps ", ident.as_bytes()].concat();
        if let Some(form) = self.doc.named.get(&form) {
            return Ok(form.clone());
        }
        let key = (ident.to_string(), page.unwrap_or(1), pagebox.unwrap_or(0));
        let known = self.doc.mps_colors.get(&key).cloned();
        let colors = known.clone().unwrap_or_else(|| self.grab_colors());
        let version = self.doc.filter_version();
        let (pdf, mps) = match postscript_as_pdf(path, version, colors.clone()) {
            Err(Picture::Text) => {
                let data = std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
                // (one that failed once is not tried again)
                let drawn = match known {
                    None => self.mps_form(form, &data),
                    Some(_) => Err("it cannot be drawn".into()),
                };
                match drawn {
                    Ok(id) => {
                        self.grabbing_ended();
                        self.dpx_cw = Some(self.cur_ref().sup.color_writes.len());
                        return Ok(Named::Form(id));
                    }
                    // "Try again with the distiller."
                    Err(e) => super::eps::convert(path, version)
                        .map(|p| (p, true))
                        .map_err(|c| format!("MetaPost picture {path}: {e}\n{c}"))?,
                }
            }
            Err(Picture::Failed(e)) => return Err(e),
            Ok(p) => p,
        };
        let id =
            self.doc
                .images
                .load(ident, &pdf, page.unwrap_or(1), pagebox.unwrap_or(0), dict)?;
        if mps && known.is_none() {
            self.doc.mps_colors.insert(key, colors);
            self.grabbing_ended();
            // (written before the picture is placed)
            self.dpx_cw = Some(self.cur_ref().sup.color_writes.len());
        }
        Ok(Named::Image(id))
    }

    /// `pdf_doc_end_grabbing` (`pdf:exobj`, a MetaPost picture's load):
    /// back on the page, dvipdfmx's fonts and colour are reset
    /// (`pdf_dev_reset_color(0)`); back in an outer form, the same is
    /// written into that form (a form made only of specials is written
    /// from these bytes).
    fn grabbing_ended(&mut self) {
        if self.streams.len() > 1 && self.mag == 1000 {
            let (f, s) = self
                .doc
                .color_current()
                .unwrap_or((Col::black(), Col::black()));
            let mut bytes = Vec::new();
            super::pdf::dpx_color(&mut bytes, &s.0, true);
            super::pdf::dpx_color(&mut bytes, &f.0, false);
            let st = self.cur();
            let at = st.dl.items.len();
            let cw = st.sup.color_writes.len();
            st.sup.dpx.push(super::doc::DpxOut {
                start: at,
                end: at,
                cw,
                bytes,
                reset_fonts: true,
            });
        } else if self.streams.len() == 1 && self.mag == 1000 {
            let s = self.cur();
            let at = s.dl.items.len();
            let cw = s.sup.color_writes.len();
            s.sup.dpx.push(super::doc::DpxOut {
                start: at,
                end: at,
                cw,
                bytes: Vec::new(),
                reset_fonts: true,
            });
            self.note_color_write();
        }
    }

    /// `pdf_dev_gsave`: ` q`, and the SAVE item made, dvipdfmx's own.
    pub(super) fn dpx_gsave(&mut self) {
        self.dpx(b" q");
        let s = self.cur();
        let at = s.dl.items.len();
        s.dev_save();
        s.sup.dpx_saves.insert(at);
    }

    /// The special's current point as dvipdfmx has it, `spe->x_user`,
    /// `spe->y_user` (bp, from DVI units in double precision), and less
    /// `pdf:bcontent`'s origin (`spc_get_current_point`). dvipdfmx's
    /// coordinate stack is one for the document: in a form begun inside
    /// the page's `pdf:bcontent`, the page's origin is its top.
    pub(super) fn dpx_point(&self) -> ((f64, f64), (f64, f64)) {
        let d = super::pdfdev::dvi2pts();
        let (x, y) = (self.r.h as f64 * d, -(self.r.v as f64) * d);
        // the coordinate as dvipdfmx pushed it, a point of DVI units in
        // bp: the same point less itself is 0 exactly (so a `pdf:literal`
        // there writes no `cm`)
        let top = self.streams.iter().rev().find_map(|s| s.coords.last());
        let (cx, cy) = top.map_or((0.0, 0.0), |&(x, y)| {
            ((x.to_f64() / d).round() * d, (y.to_f64() / d).round() * d)
        });
        ((x, y), (x - cx, y - cy))
    }

    fn special_inner(&mut self, s: &[u8]) {
        let t = trim(s);
        if let Some(r) = t.strip_prefix(b"pdf:") {
            self.pdf_special(r);
        } else if let Some(r) = t.strip_prefix(b"x:") {
            self.x_special(r);
        } else if t.starts_with(b"color") && t.get(5).is_none_or(|c| c.is_ascii_whitespace()) {
            self.color_special(&t[5..]);
        } else if let Some(r) = t.strip_prefix(b"background") {
            let mut p = Parser::new(r);
            match read_spot(&mut Parser::new(r)) {
                Some(spot) => self.set_bgcolor(spot),
                None => match read_color_exact(&mut p) {
                    Some(c) => self.set_bgcolor(Paint::Device(c.0)),
                    None => self.doc.diag(format!("bad colour in `{}'", lossy(t))),
                },
            }
        } else if let Some(r) = t.strip_prefix(b"html:") {
            self.html_special(r);
        } else if let Some(r) = t.strip_prefix(b"dvipdfmx:") {
            self.dvipdfmx_special(r);
        } else if t.starts_with(b"papersize=") || t.starts_with(b"landscape") {
            // read before the page (papersize) or configuration flags
        } else if t.starts_with(b"src:") {
            // source specials: no output
        } else if let Some(r) = t
            .strip_prefix(b"PSfile")
            .or_else(|| t.strip_prefix(b"psfile"))
        {
            self.ps_file(r);
        } else if let Some(r) = t
            .strip_prefix(b"header")
            .filter(|r| !r.first().is_some_and(u8::is_ascii_alphabetic))
        {
            self.ps_header(&r[skip_white_dpx(r, 0)..]);
        } else if let Some(r) = t.strip_prefix(b"PST:") {
            self.pst_cmd(&r[skip_white_dpx(r, 0)..]);
        } else if let Some(r) = t.strip_prefix(b"pst:") {
            self.pst_render(&r[skip_white_dpx(r, 0)..]);
        } else if let Some(r) = t
            .strip_prefix(b"ps:")
            .or_else(|| t.strip_prefix(b"PS:"))
            .filter(|r| !r.starts_with(b" plotfile "))
        {
            self.ps_literal(&r[super::mpost::skip_white(r, 0)..]);
        } else if let Some(r) = t.strip_prefix(b"\" ") {
            self.ps_default(&r[super::mpost::skip_white(r, 0)..]);
        } else if t.is_empty() || self.tpic_special(t) {
        } else {
            let w = t
                .split(|c| c.is_ascii_whitespace() || *c == b':')
                .next()
                .unwrap_or(t);
            let key = if t.get(w.len()) == Some(&b':') {
                format!("{}:", lossy(w))
            } else {
                lossy(w)
            };
            self.doc.unknown_special(&key);
        }
    }

    fn color_special(&mut self, r: &[u8]) {
        let mut p = Parser::new(r);
        if p.keyword(b"push") {
            let Some((c, spot)) = read_color_or_spot(&mut p) else {
                self.doc
                    .diag(format!("bad colour in `color push{}'", lossy(r)));
                return;
            };
            if self.doc.color_push_spot((c.clone(), c.clone()), spot) {
                self.set_colors(Some(c.clone()), Some(c));
                self.note_color_write();
            }
        } else if p.keyword(b"pop") {
            if self.doc.color_pop() {
                self.reset_color(true);
            }
        } else {
            let Some((c, spot)) = read_color_or_spot(&mut p) else {
                self.doc.diag(format!("bad colour in `color{}'", lossy(r)));
                return;
            };
            // `color SPEC` (pdf_color_clear_stack, pdf_color_set): the
            // stack is emptied and its bottom entry is that colour.
            self.doc.colors.clear();
            self.doc.color_spots.clear();
            self.doc.color_base = Some((c.clone(), c.clone()));
            self.doc.color_base_spot = spot;
            self.set_colors(Some(c.clone()), Some(c));
            self.note_color_write();
        }
    }

    /// The fill and stroke colours of `pdf:bcolor`/`pdf:scolor`
    /// (spc_pdfm.c): `fill C` and/or `stroke C`, or `C [C']` (fill, and
    /// stroke if given, else the fill). A colour that does not read is the
    /// current one (spc_util_read_pdfcolor's default), so the special
    /// still pushes; nothing at all where a colour is due is an error.
    fn pdf_colors(&mut self, p: &mut Parser) -> Option<(Col, Col)> {
        let (cf, cs) = self
            .doc
            .color_current()
            .unwrap_or((Col::black(), Col::black()));
        let read = |p: &mut Parser, default: &Col| -> Option<Col> {
            if p.at_end() {
                return None;
            }
            Some(read_pdf_color(p).unwrap_or_else(|| default.clone()))
        };
        if matches!(p.peek(), Some(b'f' | b's')) {
            let (mut f, mut s) = (cf.clone(), cs.clone());
            while !p.at_end() {
                if p.rest().starts_with(b"fill") {
                    p.i += 4;
                    f = read(p, &cf)?;
                } else if p.rest().starts_with(b"stroke") {
                    p.i += 6;
                    s = read(p, &cs)?;
                } else {
                    // the C loops here for ever
                    return None;
                }
            }
            return Some((f, s));
        }
        let f = read(p, &cf)?;
        let s = if p.at_end() { f.clone() } else { read(p, &cs)? };
        Some((f, s))
    }

    /// `background SPEC`, `pdf:bgcolor SPEC`, `x:backgroundcolor SPEC`
    /// (pdf_doc_set_bgcolor): the background of this page, filled when it
    /// ends ([`super::page::Stream::fill_background`]), and of the pages
    /// after it until another; white is none (pdf_color_is_white, on the
    /// colour as given: `gray 0.9996` is a background, written `1 g`).
    fn set_pdf_background(&mut self, p: &mut Parser) {
        if let Some((c, typed)) = read_pdf_color_exact(p) {
            self.set_bgcolor(if typed {
                Paint::Typed(c.0)
            } else {
                Paint::Device(c.0)
            });
        }
    }

    fn set_bgcolor(&mut self, p: Paint) {
        self.doc.bgcolor = if p.is_white() { None } else { Some(p) };
    }

    fn x_special(&mut self, r: &[u8]) {
        let mut p = Parser::new(r);
        p.mag = self.mag as f64 / 1000.0;
        let Some(cmd) = p.word().map(<[u8]>::to_vec) else {
            self.doc.unknown_special("x:");
            return;
        };
        match cmd.as_slice() {
            b"gsave" => self.xtx_gsave(),
            b"grestore" => self.xtx_grestore(),
            b"scale" => {
                let (Some(sx), Some(sy)) = (p.number(), p.number()) else {
                    self.doc.diag(format!("bad `x:{}'", lossy(r)));
                    return;
                };
                self.xtx_transform([sx, 0.0, 0.0, sy]);
            }
            b"bscale" => {
                // spc_handler_xtx_bscale: the slot taken before the numbers
                // are read
                let depth = self.doc.scale_depth + 1;
                self.doc.scale_depth = depth;
                if self.doc.scale_factors.len() < depth {
                    self.doc.scale_factors.resize(depth, (0.0, 0.0));
                }
                let (Some(sx), Some(sy)) = (p.number(), p.number()) else {
                    self.doc.diag(format!("bad `x:{}'", lossy(r)));
                    return;
                };
                if sx.abs() < 1e-7 || sy.abs() < 1e-7 {
                    self.doc.diag(format!("bad `x:{}'", lossy(r)));
                    return;
                }
                self.doc.scale_factors[depth - 1] = (1.0 / sx, 1.0 / sy);
                self.xtx_transform([sx, 0.0, 0.0, sy]);
            }
            b"escale" => {
                // spc_handler_xtx_escale: the last factors undone. With
                // none taken dvipdfmx reads before its array; TeX Live
                // 2026 measurably gets zeros there, a matrix it refuses
                // (no `cm`) but whose point it fixes.
                let (fx, fy) = match self.doc.scale_depth.checked_sub(1) {
                    Some(depth) => {
                        self.doc.scale_depth = depth;
                        self.doc.scale_factors[depth]
                    }
                    None => (0.0, 0.0),
                };
                self.xtx_transform([fx, 0.0, 0.0, fy]);
            }
            b"rotate" => {
                let Some(a) = p.number() else {
                    self.doc.diag(format!("bad `x:{}'", lossy(r)));
                    return;
                };
                let t = a * std::f64::consts::PI / 180.0;
                self.xtx_transform([t.cos(), t.sin(), -t.sin(), t.cos()]);
            }
            b"fontmapline" => {
                let line = trim(p.rest()).to_vec();
                self.doc.fonts.map_line(&line);
            }
            b"fontmapfile" => self.map_file(&p),
            b"backgroundcolor" => self.set_pdf_background(&mut p),
            b"papersize" => {} // read before the page
            b"renderingmode" => self.rendering_mode(&p),
            b"initoverlay" | b"clipoverlay" => {
                let name = trim(p.rest());
                if name.is_empty() {
                    self.doc.diag(format!("bad `x:{}'", lossy(r)));
                } else if cmd == b"initoverlay" {
                    self.doc.overlay = name.to_vec();
                } else {
                    self.clip_overlay(name);
                }
            }
            _ => self.doc.unknown_special(&format!("x:{}", lossy(&cmd))),
        }
    }

    /// `x:renderingmode N [OPERATORS]` (`spc_handler_xtx_renderingmode`):
    /// ` N Tr` and the operators, written as they are.
    fn rendering_mode(&mut self, p: &Parser) {
        let (n, end) = parse_float_decimal(p.s, skip_blank(p.s, p.i));
        let Some(n) = n.map(|n| n as i32) else {
            self.doc.diag("x:renderingmode without a number".into());
            return;
        };
        if !(0..=7).contains(&n) {
            self.doc.diag(format!("Invalid text rendering mode {n}."));
            return;
        }
        let mut ops = format!(" {n} Tr").into_bytes();
        let rest = trim(&p.s[end..]);
        if !rest.is_empty() {
            ops.push(b' ');
            ops.extend_from_slice(rest);
        }
        self.dpx(&ops);
        self.literal(&ops);
    }

    /// `x:clipoverlay NAME` (`spc_handler_xtx_clipoverlay`): what follows
    /// is seen only if NAME is `all` or the overlay `x:initoverlay` named
    /// (each compared as a prefix); an empty clip hides it otherwise.
    fn clip_overlay(&mut self, name: &[u8]) {
        self.dpx_grestore();
        self.dpx_gsave();
        if !name.starts_with(&self.doc.overlay) && !name.starts_with(b"all") {
            let ops = b" 0 0 m W n";
            self.dpx(ops);
            self.literal(ops);
        }
    }

    /// `pdf:mapfile`, `x:fontmapfile`.
    fn map_file(&mut self, p: &Parser) {
        if trim(p.rest()).is_empty() {
            return;
        }
        if let Err(e) = self.doc.fonts.map_file(p.rest()) {
            self.doc.diag(e);
        }
    }

    /// `x:scale`, `x:rotate` (spc_handler_xtx_do_transform): `[a b c d]`
    /// about the special's point as dvipdfmx has it, `spe->x_user`, which
    /// is not less `pdf:bcontent`'s origin.
    fn xtx_transform(&mut self, [a, b, c, d]: [f64; 4]) {
        self.xtx_do_transform([a, b, c, d, 0.0, 0.0]);
    }

    /// spc_xtx.c's `spc_handler_xtx_do_transform`: `m` about the current
    /// point, then the fixed point set to the point less the fixed point.
    fn xtx_do_transform(&mut self, [a, b, c, d, e, f]: [f64; 6]) {
        let about = |(x, y): (f64, f64)| {
            [
                a,
                b,
                c,
                d,
                ((1.0 - a) * x - c * y) + e,
                ((1.0 - d) * y - b * x) + f,
            ]
        };
        let ((x, y), _) = self.dpx_point();
        let concat = self.dpx_concat(about((x, y)));
        if concat {
            self.dev_draw_concat(about((x, y)));
        }
        let (px, py) = self.doc.fixed_points.last().copied().unwrap_or((0.0, 0.0));
        match self.doc.fixed_points.last_mut() {
            Some(t) => *t = (x - px, y - py),
            None => self.doc.fixed_points.push((x - px, y - py)),
        }
        if !concat {
            return;
        }
        // The display list's CTM takes points relative to a form's origin
        // (`rel`, as glyphs and literals take them; the form is written
        // with no /Matrix) and magnified: so is the pivot. Under
        // `pdf:bcontent` the stream's `cm` is about dvipdfmx's point, not
        // less its origin, and the display list follows the stream.
        let pivot = if self.cur_ref().coords.is_empty() {
            let (ux, uy) = self.user_point();
            let (rx, ry) = self.rel(ux, uy);
            (rx.to_f64(), ry.to_f64())
        } else {
            (x, y)
        };
        let snap = |v: f64| if v.abs() < 1e-12 { 0.0 } else { v };
        let m = Mat(about(pivot).map(|v| fx(snap(v))));
        // dvipdfmx's own CTM, about its point
        let md = Mat(about((x, y)).map(|v| fx(snap(v))));
        let s = self.cur();
        s.gs.ctm = m.then(&s.gs.ctm);
        s.gs.dev_ctm = md.then(&s.gs.dev_ctm);
    }

    /// Concatenate `m` to the CTM as a transformation about the current
    /// point (dvipdfmx's `pdf:btrans`).
    /// A matrix that cannot be inverted is not applied, with a warning:
    /// `pdf_dev_concat` refuses it (`fabs(detP(M)) < OUR_EPSILON`, 2.5e-16)
    /// because Adobe Reader erases the page under one (`x:scale 0 0`, which
    /// graphicx writes for an image scaled to nothing, then draws it at its
    /// own size).
    pub fn concat_about_point(&mut self, m: Mat) {
        let f = m.to_f64();
        if (f[0] * f[3] - f[1] * f[2]).abs() < 2.5e-16 {
            self.doc.diag(format!(
                "Transformation matrix not invertible: [{} {} {} {} {} {}]",
                f[0], f[1], f[2], f[3], f[4], f[5]
            ));
            return;
        }
        let (ux, uy) = self.user_point();
        let (x, y) = self.rel(ux, uy);
        let t = Mat::translate(-x, -y).then(&m).then(&Mat::translate(x, y));
        // dvipdfmx's `pdf_dev_concat`: its own CTM follows, about the
        // point as it has it (the same on a page)
        let (dx, dy) = self.dev_rel(ux, uy);
        let td = Mat::translate(-dx, -dy)
            .then(&m)
            .then(&Mat::translate(dx, dy));
        let s = self.cur();
        s.gs.ctm = t.then(&s.gs.ctm);
        s.gs.dev_ctm = td.then(&s.gs.dev_ctm);
    }

    fn pdf_special(&mut self, r: &[u8]) {
        let mut p = Parser::new(r);
        p.mag = self.mag as f64 / 1000.0;
        let Some(cmd) = p.word().map(<[u8]>::to_vec) else {
            self.doc.unknown_special("pdf:");
            return;
        };
        // spc_pdfm.c's `parse_pdf_dict_with_tounicode`: the dictionary of
        // these is read tainted after a `pdf:tounicode` of a Shift-JIS-like
        // CMap
        p.tainted = self.doc.tounicode.unescape_backslash
            && matches!(
                cmd.as_slice(),
                b"ann"
                    | b"annot"
                    | b"annotate"
                    | b"annotation"
                    | b"bann"
                    | b"bannot"
                    | b"beginann"
                    | b"outline"
                    | b"out"
                    | b"docinfo"
                    | b"docview"
            );
        match cmd.as_slice() {
            b"pagesize" | b"papersize" => {} // read before the page
            // read before the first page and nowhere else (dvi.c's
            // prescan, `Doc::ask_version`): spc_pdfm.c does nothing here
            b"majorversion" | b"minorversion" => {}
            // ` ` and the operators, written as they are
            // (spc_handler_pdfm_code); `pdf:page:` and `pdf:direct:` are
            // spc_pdfm.c's pdft_compat_handlers for the same
            b"code" | b"page:" | b"direct:" => {
                if !p.at_end() {
                    let ops = p.rest();
                    self.dpx(b" ");
                    self.dpx(ops);
                    self.literal(ops);
                }
            }
            // dvipdfmx reads it before the run (the trailer's /ID)
            b"trailerid" => self.doc.ignored_special("pdf:trailerid"),
            b"literal" => {
                // spc_handler_pdfm_literal: `reverse` and `direct` in any
                // order and number, matched as prefixes (as the C's
                // strncmp does); `reverse` is ignored with a warning
                let mut direct = false;
                loop {
                    p.skip_white();
                    if p.rest().starts_with(b"reverse") {
                        p.i += 7;
                        self.doc.ignored_special("pdf:literal reverse");
                    } else if p.rest().starts_with(b"direct") {
                        p.i += 6;
                        direct = true;
                    } else {
                        break;
                    }
                }
                if p.at_end() {
                    return;
                }
                let ops = p.rest();
                if direct {
                    self.dpx(b" ");
                    self.dpx(ops);
                    self.literal(ops);
                } else {
                    // the origin moved to the current point, and back
                    let (_, (cx, cy)) = self.dpx_point();
                    let _ = self.dpx_concat([1.0, 0.0, 0.0, 1.0, cx, cy]);
                    self.dpx(b" ");
                    self.dpx(ops);
                    let _ = self.dpx_concat([1.0, 0.0, 0.0, 1.0, -cx, -cy]);
                    let (x, y) = self.user_point();
                    let (x, y) = self.rel(x, y);
                    {
                        let s = self.cur();
                        s.gs.ctm = Mat::translate(x, y).then(&s.gs.ctm);
                    }
                    self.literal(ops);
                    let s = self.cur();
                    s.gs.ctm = Mat::translate(-x, -y).then(&s.gs.ctm);
                }
            }
            b"content" => {
                // ` q 1 0 0 1 x y cm `, the operators, ` Q`
                // (spc_handler_pdfm_content), x y the current point
                if p.at_end() {
                    return;
                }
                let ops = p.rest();
                let (_, (cx, cy)) = self.dpx_point();
                let mut b = b" q 1 0 0 1 ".to_vec();
                super::pdfdev::p_dtoa(cx, 3, &mut b);
                b.push(b' ');
                super::pdfdev::p_dtoa(cy, 3, &mut b);
                b.extend_from_slice(b" cm ");
                b.extend_from_slice(ops);
                b.extend_from_slice(b" Q");
                self.dpx(&b);
                let (x, y) = self.user_point();
                let (x, y) = self.rel(x, y);
                {
                    let s = self.cur();
                    s.save();
                    s.gs.ctm = Mat::translate(x, y).then(&s.gs.ctm);
                }
                self.literal(ops);
                self.cur().restore();
            }
            b"bcontent" => {
                // `pdf_dev_gsave`, then the origin moved to the current
                // point (from the coordinate stack's top), pushed
                let (_, (cx, cy)) = self.dpx_point();
                self.dpx_gsave();
                let _ = self.dpx_concat([1.0, 0.0, 0.0, 1.0, cx, cy]);
                self.dev_draw_concat([1.0, 0.0, 0.0, 1.0, cx, cy]);
                let (x, y) = self.user_point();
                let (tx, ty) = self.coord_top();
                let (dx, dy) = self.dev_rel(x, y);
                let s = self.cur();
                s.coords.push((x, y));
                s.gs.ctm = Mat::translate(x - tx, y - ty).then(&s.gs.ctm);
                s.gs.dev_ctm = Mat::translate(dx, dy).then(&s.gs.dev_ctm);
            }
            b"econtent" => {
                // the coordinate popped, `pdf_dev_grestore`, and the
                // colour stack's top (`pdf_dev_reset_color(0)`)
                let s = self.cur();
                s.coords.pop();
                let ok = s.dev_restore();
                self.dpx(if ok { b" Q" } else { b"" });
                self.reset_color(false);
            }
            b"btrans" | b"begintransform" | b"begintrans" | b"bt" => {
                // spc_handler_pdfm_btrans: about the current point; a
                // transformation that does not read (spc_read_dimtrns_pdfm's
                // error) saves nothing, so its `etrans` restores what was
                // saved before it
                let t = read_dims(&mut p);
                let ti = t.info();
                if t.bad || ti.error {
                    self.doc
                        .diag(format!("bad transformation in `pdf:{}'", lossy(r)));
                    return;
                }
                let (_, (cx, cy)) = self.dpx_point();
                let mut m = ti.matrix;
                m[4] += (1.0 - m[0]) * cx - m[2] * cy;
                m[5] += (1.0 - m[3]) * cy - m[1] * cx;
                self.dpx_gsave();
                if self.dpx_concat(m) {
                    self.dev_draw_concat(m);
                    self.concat_about_point(Mat(ti.matrix.map(fx)));
                }
            }
            b"etrans" | b"endtransform" | b"endtrans" | b"et" => {
                let ok = self.cur().dev_restore();
                self.dpx(if ok { b" Q" } else { b"" });
                self.reset_color(false);
            }
            b"bcolor" | b"begincolor" | b"bc" | b"begingray" | b"bgray" | b"bg" => {
                let Some((f, s)) = self.pdf_colors(&mut p) else {
                    self.doc.diag(format!("bad colour in `pdf:{}'", lossy(r)));
                    return;
                };
                if self.doc.color_push((f.clone(), s.clone())) {
                    self.set_colors(Some(f), Some(s));
                    self.note_color_write();
                }
            }
            b"scolor" | b"setcolor" | b"sc" => {
                let Some((f, s)) = self.pdf_colors(&mut p) else {
                    self.doc.diag(format!("bad colour in `pdf:{}'", lossy(r)));
                    return;
                };
                // the top entry, which is the bottom one when nothing is
                // pushed
                match self.doc.colors.last_mut() {
                    Some(top) => *top = (f.clone(), s.clone()),
                    None => self.doc.color_base = Some((f.clone(), s.clone())),
                }
                match self.doc.color_spots.last_mut() {
                    Some(top) => *top = None,
                    None => self.doc.color_base_spot = None,
                }
                self.set_colors(Some(f), Some(s));
                self.note_color_write();
            }
            b"ecolor" | b"endcolor" | b"ec" | b"endgray" | b"egray" | b"eg" => {
                if self.doc.color_pop() {
                    self.reset_color(true);
                }
            }
            b"bgcolor" | b"bgc" | b"bbc" | b"bbg" => self.set_pdf_background(&mut p),
            b"image" | b"img" | b"epdf" => self.image_special(&mut p, true),
            b"uxobj" | b"usexobj" => self.uxobj(&mut p),
            b"bxobj" | b"beginxobj" | b"bform" => self.bxobj(&mut p),
            b"exobj" | b"endxobj" | b"eform" => {
                let d = match p.object() {
                    Some(Obj::Dict(d)) => Some(self.fixup_dict(d)),
                    _ => None,
                };
                let open = self.streams.len() > 1;
                self.end_form(d);
                if open {
                    self.grabbing_ended();
                }
            }
            b"obj" | b"object" => {
                let Some(Obj::Named(name)) = p.object() else {
                    self.doc
                        .diag(format!("pdf:obj without a name: `{}'", lossy(r)));
                    return;
                };
                let o = match p.object() {
                    Some(Obj::Dict(d)) => match p.stream_of(&d) {
                        Some(data) => data.map(|data| Named::Stream(self.fixup_dict(d), data)),
                        None => Some(Named::Obj(Obj::Dict(self.fixup_dict(d)))),
                    },
                    o => o.map(|o| Named::Obj(self.fixup(o))),
                };
                match o {
                    Some(o) => self.define(name, o),
                    None => self
                        .doc
                        .diag(format!("pdf:obj @{} without an object", lossy(&name))),
                }
            }
            b"put" => self.put(&mut p),
            b"close" => {
                if let Some(Obj::Named(n)) = p.object() {
                    self.doc.closed.push(n);
                }
            }
            b"stream" | b"fstream" => self.stream_special(&cmd, &mut p),
            b"ann" | b"annot" | b"annotate" | b"annotation" => self.ann(&mut p),
            b"xann" | b"xannot" | b"extendann" => self.xann(&mut p),
            b"link" => self.doc.nolink = false,
            b"nolink" => self.doc.nolink = true,
            b"bann" | b"bannot" | b"beginann" => {
                // dvipdfmx's `spc_handler_pdfm_bann`: a link already open
                // stays open and this one is ignored
                if self.doc.tracking.is_some() {
                    self.doc
                        .diag("pdf:bann: Can't begin an annotation when one is pending.".into());
                    return;
                }
                let name = match p.peek() {
                    Some(b'@') => match p.object() {
                        Some(Obj::Named(n)) => Some(n),
                        _ => None,
                    },
                    _ => None,
                };
                let Some(Obj::Dict(d)) = p.object() else {
                    self.doc
                        .diag(format!("pdf:bann without a dictionary: `{}'", lossy(r)));
                    return;
                };
                let d = self.text_dict(d);
                if let Some(n) = &name {
                    self.doc
                        .named
                        .insert(n.clone(), Named::Obj(Obj::Dict(d.clone())));
                }
                self.doc.tracking = Some(Tracking {
                    dict: d,
                    depth: self.depth(),
                    rect: None,
                    name,
                    broken: false,
                    goto: None,
                });
            }
            b"eann" | b"eannot" | b"endann" => {
                self.break_annot();
                self.doc.tracking = None;
            }
            // spc_handler_pdfm_dest: a string and an array, or nothing
            b"dest" | b"destination" => {
                let Some(Obj::Str(name)) = p.object() else {
                    self.doc.diag(format!(
                        "pdf:dest: PDF string expected for destination name: `{}'",
                        lossy(r)
                    ));
                    return;
                };
                match p.object().map(|o| self.fixup(o)) {
                    Some(Obj::Array(a)) => self.add_dest(name, &a),
                    _ => self.doc.diag(format!(
                        "pdf:dest: Destination not specified as an array object: `{}'",
                        lossy(r)
                    )),
                }
            }
            b"names" => self.names_special(&mut p),
            b"outline" | b"out" => {
                // `[-]`: closed, `[]`: open; without either, dvipdfmx's
                // default (`-O 0`, TeX Live's `dvipdfmx.cfg`): closed.
                let mut open = false;
                if p.peek() == Some(b'[') {
                    let r = p.rest();
                    let close = r.iter().position(|&c| c == b']').unwrap_or(r.len());
                    open = !r[..close].contains(&b'-');
                    p.i += (close + 1).min(r.len());
                }
                let Some(level) = p.number().map(|n| n as i32) else {
                    self.doc
                        .diag("Missing number for outline item depth.".into());
                    return;
                };
                let Some(Obj::Dict(d)) = p.object() else {
                    self.doc
                        .diag(format!("pdf:outline without a dictionary: `{}'", lossy(r)));
                    return;
                };
                let d = self.text_dict(d);
                // `pdf_doc_bookmarks_add` ends with `pdf_doc_add_goto`
                let goto = self.doc.add_goto(&d);
                self.doc.outlines.push(Outline {
                    level,
                    open,
                    dict: d,
                    goto,
                });
            }
            b"docinfo" => {
                if let Some(Obj::Dict(d)) = p.object() {
                    let d = self.text_dict(d);
                    self.doc.docinfo.merge(&d);
                }
            }
            b"docview" => {
                if let Some(Obj::Dict(d)) = p.object() {
                    let d = self.text_dict(d);
                    docview(&mut self.doc.catalog, d);
                }
            }
            // dvipdfmx's `spc_handler_pdfm_bop`/`eop`: the rest of the
            // special (white space skipped) is the new stream's content;
            // nothing there changes nothing
            b"bop" | b"eop" => {
                p.skip_white();
                let r = p.rest();
                if !r.is_empty() {
                    let s = Some(std::sync::Arc::new(r.to_vec()));
                    if cmd == b"bop" {
                        self.doc.bop = s;
                    } else {
                        self.doc.eop = s;
                    }
                }
            }
            b"mapline" => {
                let line = trim(p.rest()).to_vec();
                self.doc.fonts.map_line(&line);
            }
            b"tounicode" => self.tounicode(&mut p),
            b"mapfile" => self.map_file(&p),
            b"encrypt" => self.doc.ignored_special("pdf:encrypt"),
            _ => self.doc.unknown_special(&format!("pdf:{}", lossy(&cmd))),
        }
    }

    /// `@thispage`, `@prevpage`, `@nextpage` as `@page<n>`; `@xpos` and
    /// `@ypos` as the current point (bp, page coordinates).
    pub fn fixup(&self, o: Obj) -> Obj {
        match o {
            Obj::Named(n) => match n.as_slice() {
                b"thispage" => Obj::Named(format!("page{}", self.page_no).into_bytes()),
                b"prevpage" => Obj::Named(
                    format!("page{}", self.page_no.saturating_sub(1).max(1)).into_bytes(),
                ),
                b"nextpage" => Obj::Named(format!("page{}", self.page_no + 1).into_bytes()),
                b"xpos" | b"ypos" => {
                    // specials.c: the DVI position through dvipdfmx's own
                    // CTM, `ROUND(…, .01)`
                    let (x, y) = self.stream_point_device();
                    let v = if n == b"xpos" { x } else { y };
                    let v = (v.to_f64() / 0.01 + 0.5).floor() * 0.01;
                    Obj::num(v, 2)
                }
                _ => Obj::Named(n),
            },
            Obj::Array(a) => Obj::Array(a.into_iter().map(|e| self.fixup(e)).collect()),
            Obj::Dict(d) => Obj::Dict(self.fixup_dict(d)),
            // xdvipdfmx keeps a number as a double (`0.5` is written `.5`)
            Obj::Num(t) => Obj::Num(super::pdfobj::special_number(&t)),
            o => o,
        }
    }

    pub fn fixup_dict(&self, d: Dict) -> Dict {
        Dict(d.0.into_iter().map(|(k, v)| (k, self.fixup(v))).collect())
    }

    /// The dictionary of `pdf:ann`, `pdf:bann`, `pdf:outline`,
    /// `pdf:docinfo` and `pdf:docview`: [`fixup_dict`](Self::fixup_dict),
    /// with its text strings made UTF-16BE ([`text_strings`]).
    fn text_dict(&mut self, mut d: Dict) -> Dict {
        let mut warn = Vec::new();
        match text_strings_with(&mut d, &self.doc.tounicode, &mut warn) {
            Ok(()) => {}
            Err(Stop::Failed(k)) => warn.push(format!(
                "Input string conversion (to UTF16BE) failed for {}...",
                lossy(&k)
            )),
            Err(Stop::Fatal(e)) => self.doc.errors.push(e),
        }
        for w in warn {
            self.doc.diag(w);
        }
        self.fixup_dict(d)
    }

    /// `pdf:tounicode CMAP [/Key ...]` (spc_pdfm.c's
    /// `spc_handler_pdfm_tounicode`): from now on the text strings of
    /// [`text_dict`](Self::text_dict) are decoded through the CMap, and the
    /// array's names are text keys too (for the rest of the document, even
    /// after another `pdf:tounicode`). A CMap that does not load leaves no
    /// CMap (strings are read as UTF-8 again) and adds no keys.
    fn tounicode(&mut self, p: &mut Parser) {
        const IDENT: &[u8] = b"!\"#$&'*+,-.0123456789:;=?@ABCDEFGHIJKLMNOPQRSTUVWXYZ\\^_`abcdefghijklmnopqrstuvwxyz|~";
        let tu = &mut self.doc.tounicode;
        tu.cmap = None;
        tu.unescape_backslash = false;
        if p.at_end() {
            self.doc.diag("Missing CMap name for pdf:tounicode.".into());
            return;
        }
        let st = p.i;
        while p.i < p.s.len() && IDENT.contains(&p.s[p.i]) {
            p.i += 1;
        }
        let name = p.s[st..p.i].to_vec();
        if name.is_empty() {
            self.doc.diag("Missing ToUnicode mapping name...".into());
            return;
        }
        let mut warn = Vec::new();
        let found = tu.cache.find(&name, &mut warn);
        for w in warn {
            self.doc.diag(w);
        }
        let tu = &mut self.doc.tounicode;
        match found {
            Err(e) => {
                self.doc.errors.push(e);
                return;
            }
            Ok(None) => {
                self.doc.diag(format!(
                    "Failed to load ToUnicode mapping: {}",
                    lossy(&name)
                ));
                return;
            }
            Ok(Some(id)) => tu.cmap = Some(id),
        }
        tu.unescape_backslash = [&b"RKSJ"[..], b"B5", b"GBK", b"KSC"]
            .iter()
            .any(|k| name.windows(k.len()).any(|w| w == *k));
        if p.at_end() {
            return;
        }
        match p.object() {
            Some(Obj::Array(a)) => {
                for k in a {
                    match k {
                        Obj::Name(n) => self.doc.tounicode.extra_keys.push(n),
                        _ => self
                            .doc
                            .diag("Invalid argument specified in pdf:tounicode special.".into()),
                    }
                }
            }
            Some(_) => self
                .doc
                .diag("Invalid argument specified in pdf:unicode special.".into()),
            None => {}
        }
    }

    /// The current point as `@xpos`/`@ypos` give it: the DVI position
    /// (`dvi_dev_xpos`, not less `pdf:bcontent`'s origin) through
    /// dvipdfmx's own CTM.
    fn stream_point_device(&self) -> (Fx, Fx) {
        let (x, y) = self.user_point();
        self.cur_ref().gs.dev_ctm.apply(x, y)
    }

    /// `pdf:put @resources <<...>>` (spc_pdfm.c's safeputresdict): each
    /// category's entries join the ones there, and an entry already there
    /// keeps its value ("Object ... already defined in dict! (ignored)");
    /// a category given by name (`/ExtGState @gs`) takes the entries there
    /// into that dictionary and replaces them by the name. A category that
    /// is neither a dictionary nor a name stops the special.
    fn put_resources(&mut self, d: Dict) {
        let lossy_k = |k: &[u8]| String::from_utf8_lossy(k).into_owned();
        for (cat, v) in d.0 {
            let old = self.cur_ref().sup.resources.get(&cat).cloned();
            // the entries of `from` that `into` lacks, added to it
            let join = |this: &mut Self, into: &mut Dict, from: Dict| {
                for (k, v) in from.0 {
                    if into.get(&k).is_some() {
                        this.doc.diag(format!(
                            "Object \"{}\" already defined in dict! (ignored)",
                            lossy_k(&k)
                        ));
                    } else {
                        into.0.push((k, v));
                    }
                }
            };
            match v {
                Obj::Dict(new) => match old {
                    Some(Obj::Dict(mut o)) => {
                        join(self, &mut o, new);
                        self.cur().sup.resources.set(&cat, Obj::Dict(o));
                    }
                    Some(Obj::Named(n)) => {
                        let mut o = self.doc.named_dict(&n).cloned().unwrap_or_default();
                        join(self, &mut o, new);
                        if let Some(Named::Obj(Obj::Dict(d))) = self.doc.named.get_mut(&n) {
                            *d = o;
                        }
                    }
                    _ => self.cur().sup.resources.set(&cat, Obj::Dict(new)),
                },
                Obj::Named(n) => {
                    if old.as_ref() == Some(&Obj::Named(n.clone())) {
                        continue;
                    }
                    let from = match old {
                        Some(Obj::Dict(o)) => Some(o),
                        Some(Obj::Named(m)) => self.doc.named_dict(&m).cloned(),
                        _ => None,
                    };
                    if let Some(from) = from {
                        let mut o = self.doc.named_dict(&n).cloned().unwrap_or_default();
                        join(self, &mut o, from);
                        if let Some(Named::Obj(Obj::Dict(d))) = self.doc.named.get_mut(&n) {
                            *d = o;
                        }
                    }
                    self.cur().sup.resources.set(&cat, Obj::Named(n));
                }
                _ => {
                    self.doc.diag(format!(
                        "Invalid type (not DICT) for page/form resource dict entry: key=\"{}\"",
                        lossy_k(&cat)
                    ));
                    return;
                }
            }
        }
    }

    fn put(&mut self, p: &mut Parser) {
        let Some(Obj::Named(name)) = p.object() else {
            self.doc.diag("pdf:put without a name".into());
            return;
        };
        let mut objs = Vec::new();
        while let Some(o) = p.object() {
            objs.push(self.fixup(o));
        }
        let first_dict = || objs.iter().find_map(|o| o.as_dict().cloned());
        match name.as_slice() {
            b"resources" => {
                if let Some(d) = first_dict() {
                    self.put_resources(d);
                }
            }
            b"thispage" => {
                if let Some(d) = first_dict() {
                    self.streams[0].sup.page_dict.merge(&d);
                }
            }
            b"catalog" => {
                if let Some(d) = first_dict() {
                    self.doc.catalog.merge(&d);
                }
            }
            b"names" => {
                if let Some(d) = first_dict() {
                    self.doc.names.merge(&d);
                }
            }
            b"docinfo" => {
                if let Some(d) = first_dict() {
                    self.doc.docinfo.merge(&d);
                }
            }
            _ => {
                if self.doc.closed.contains(&name) {
                    self.doc
                        .diag(format!("pdf:put to closed object @{}", lossy(&name)));
                    return;
                }
                match self.doc.named.get_mut(&name) {
                    Some(Named::Obj(Obj::Dict(d))) | Some(Named::Stream(d, _)) => {
                        if let Some(n) = objs.iter().find_map(Obj::as_dict) {
                            d.merge(n);
                        }
                    }
                    Some(Named::Obj(Obj::Array(a))) => a.extend(objs),
                    Some(_) => self.doc.diag(format!(
                        "pdf:put to @{}, which is not a dictionary or array",
                        lossy(&name)
                    )),
                    // spc_handler_pdfm_put: nothing is made
                    None => self
                        .doc
                        .diag(format!("Specified object not exist: {}", lossy(&name))),
                }
            }
        }
    }

    /// `pdf:names /Category [(key) value ...]` or `pdf:names /Category
    /// (key) value` (spc_pdfm.c's spc_handler_pdfm_names): entries of the
    /// catalog's name trees. `/Dests` entries are destinations as
    /// `pdf:dest` makes them; an unknown category, a key that is not a
    /// string or one already there stops the special (entries before it
    /// stay).
    fn names_special(&mut self, p: &mut Parser) {
        let Some(Obj::Name(cat)) = p.object() else {
            self.doc
                .diag("pdf:names: PDF name expected but not found.".into());
            return;
        };
        let pairs: Vec<(Obj, Obj)> = match p.object().map(|o| self.fixup(o)) {
            Some(Obj::Array(a)) => {
                if a.len() % 2 != 0 {
                    self.doc
                        .diag("pdf:names: Array size not multiple of 2 for pdf:names.".into());
                    return;
                }
                let mut it = a.into_iter();
                std::iter::from_fn(|| Some((it.next()?, it.next()?))).collect()
            }
            Some(Obj::Str(k)) => match p.object() {
                Some(v) => vec![(Obj::Str(k), self.fixup(v))],
                None => {
                    self.doc
                        .diag("pdf:names: PDF object expected but not found.".into());
                    return;
                }
            },
            _ => {
                self.doc
                    .diag("pdf:names: Invalid object type for pdf:names.".into());
                return;
            }
        };
        for (k, v) in pairs {
            let Obj::Str(k) = k else {
                self.doc
                    .diag("pdf:names: Name tree key must be string.".into());
                return;
            };
            if !NAME_CATEGORIES.contains(&cat.as_slice()) {
                self.doc.diag(format!(
                    "pdf:names: Unknown name dictionary category \"{}\".",
                    lossy(&cat)
                ));
                return;
            }
            if cat == b"Dests" {
                match v {
                    Obj::Array(a) => self.add_dest(k, &a),
                    o => std::sync::Arc::make_mut(&mut self.doc.dests).push((k, o)),
                }
                continue;
            }
            if self
                .doc
                .name_trees
                .get(&cat)
                .is_some_and(|t| t.contains_key(&k))
            {
                self.doc
                    .diag(format!("pdf:names: Object @{} already defined.", lossy(&k)));
                return;
            }
            self.doc
                .name_trees
                .entry(cat.clone())
                .or_default()
                .insert(k, v);
        }
    }

    fn stream_special(&mut self, cmd: &[u8], p: &mut Parser) {
        let Some(Obj::Named(name)) = p.object() else {
            self.doc.diag(format!("pdf:{} without a name", lossy(cmd)));
            return;
        };
        let Some(Obj::Str(s)) = p.object() else {
            self.doc.diag(format!(
                "pdf:{} @{} without a string",
                lossy(cmd),
                lossy(&name)
            ));
            return;
        };
        // spc_handler_pdfm_stream_with_type: the data is the stream's
        // decoded data; of the special's dictionary, /Length is dropped,
        // or else /Filter (a /Filter given with a /Length stays). A
        // dictionary that does not read loses the stream.
        let dict = if p.peek() == Some(b'<') {
            match p.object() {
                Some(Obj::Dict(d)) => {
                    let mut d = self.fixup_dict(d);
                    if d.remove(b"Length").is_none() {
                        d.remove(b"Filter");
                    }
                    d
                }
                _ => {
                    self.doc.diag(format!(
                        "pdf:{} @{}: Parsing dictionary failed.",
                        lossy(cmd),
                        lossy(&name)
                    ));
                    return;
                }
            }
        } else {
            Dict::default()
        };
        let data = if cmd == b"fstream" {
            let f = String::from_utf8_lossy(&s).into_owned();
            // only through the resolver: confinement (FLASHTEX_CONFINE_READS)
            // and the read set apply to it as to every other file
            let path =
                flashtex_engine::system::find_file(&f, flashtex_engine::resolver::Format::Pict);
            match path.and_then(|p| std::fs::read(p).ok()) {
                Some(d) => d,
                None => {
                    self.doc.diag(format!("pdf:fstream: cannot read {f}"));
                    return;
                }
            }
        } else {
            s
        };
        self.define(name, Named::Stream(dict, data));
    }

    /// `pdf:obj`, `pdf:stream`, `pdf:fstream` (specials.c's
    /// spc_push_object, pdfnames.c's pdf_names_add_object): a name already
    /// defined keeps its first object ("Object @name already defined.").
    fn define(&mut self, name: Vec<u8>, o: Named) {
        if self.doc.named.contains_key(&name) {
            self.doc
                .diag(format!("Object @{} already defined.", lossy(&name)));
            return;
        }
        self.doc.named.insert(name, o);
    }

    /// `pdf:ann [@name] dims|bbox <<dict>>`: an annotation at the current
    /// point.
    fn ann(&mut self, p: &mut Parser) {
        let name = match p.peek() {
            Some(b'@') => match p.object() {
                Some(Obj::Named(n)) => Some(n),
                _ => None,
            },
            _ => None,
        };
        let t = read_dims(p);
        if t.bbox.is_some() && (t.width.is_some() || t.height.is_some()) {
            self.doc
                .diag("pdf:ann: You can't specify both bbox and width/height.".into());
            return;
        }
        let Some(Obj::Dict(d)) = p.object() else {
            self.doc.diag("pdf:ann without a dictionary".into());
            return;
        };
        let d = self.text_dict(d);
        let r = self.annot_rect(&t);
        let goto = self.doc.add_goto(&d);
        self.add_annot(d, r, name, goto);
    }

    /// dvipdfmx's `set_rect_for_annot`: the box of `width`, `height` and
    /// `depth` (times `\mag`) or of `bbox` at the current point, through
    /// dvipdfmx's own CTM.
    fn annot_rect(&self, t: &Dims) -> [f64; 4] {
        let (x, y) = self.user_point();
        let offs = match t.bbox {
            Some(b) => [(b[0], b[1]), (b[2], b[1]), (b[2], b[3]), (b[0], b[3])],
            None => {
                let mag = self.mag as f64 / 1000.0;
                super::page::rect_corners(
                    0.0,
                    -mag * t.depth.unwrap_or(0.0),
                    mag * t.width.unwrap_or(0.0),
                    mag * t.height.unwrap_or(0.0),
                )
            }
        };
        self.dev_rect(x, y, offs)
    }

    /// `pdf:xann width … height … depth …` (or `bbox …`): the box at the
    /// current point widens the link being tracked, as for a `\phantom`
    /// inside it (dvipdfmx's `spc_handler_pdfm_xann`). Outside a link it
    /// is ignored silently, as dvipdfmx ignores it.
    fn xann(&mut self, p: &mut Parser) {
        if self.doc.tracking.is_none() || self.doc.nolink {
            return;
        }
        let t = read_dims(p);
        if t.bbox.is_some() && (t.width.is_some() || t.height.is_some()) {
            self.doc
                .diag("pdf:xann: You can't specify both bbox and width/height.".into());
            return;
        }
        let r = self.annot_rect(&t);
        self.expand_annot(r);
    }

    /// `html:<a href="...">`, `<a name="...">`, `</a>`, `<base href="...">`
    /// (spc_html.c's spc_handler_html_default). A link is a `pdf:bann`
    /// with `<</Type /Annot /Subtype /Link /C [0 0 1] /A <</Type /Action
    /// /S /URI /URI (url)>>>>` (or `/Dest (name)` for `#name` with no
    /// base), a name a destination `[@thispage /XYZ null y+24 null]`.
    /// Other tags are ignored, as the C ignores them.
    fn html_special(&mut self, r: &[u8]) {
        let Some((name, attrs, kind)) = html_tag(r) else {
            if !trim(r).is_empty() {
                self.doc.diag(format!("html: tag not read: `{}'", lossy(r)));
            }
            return;
        };
        let attr = |k: &[u8]| {
            attrs
                .iter()
                .rev()
                .find(|(a, _)| a == k)
                .map(|(_, v)| v.clone())
        };
        match (name.as_slice(), kind) {
            // spc_html.c defines HTML_TAG_TYPE_EMPTY and _OPEN both as 1,
            // so `<a .../>` opens an anchor exactly as `<a ...>` does and
            // its "Empty html anchor tag???" branch never runs.
            (b"a", HtmlTag::Open | HtmlTag::Empty) => {
                if self.doc.html_anchor.is_some() {
                    self.doc.diag("html: Nested html anchors found!".into());
                    return;
                }
                match (attr(b"href"), attr(b"name")) {
                    (Some(_), Some(_)) => self.doc.diag(
                        "html: Sorry, you can't have both \"href\" and \"name\" in anchor tag..."
                            .into(),
                    ),
                    (Some(href), None) => {
                        let url = fqurl(self.doc.html_base.as_deref(), &href);
                        let n = |v: &str| Obj::Num(v.as_bytes().to_vec());
                        let mut d = Dict(vec![
                            (b"Type".to_vec(), Obj::Name(b"Annot".to_vec())),
                            (b"Subtype".to_vec(), Obj::Name(b"Link".to_vec())),
                            (b"C".to_vec(), Obj::Array(vec![n("0"), n("0"), n("1")])),
                        ]);
                        match url.strip_prefix(b"#") {
                            Some(dest) => d.set(b"Dest", Obj::Str(dest.to_vec())),
                            None => d.set(
                                b"A",
                                Obj::Dict(Dict(vec![
                                    (b"Type".to_vec(), Obj::Name(b"Action".to_vec())),
                                    (b"S".to_vec(), Obj::Name(b"URI".to_vec())),
                                    (b"URI".to_vec(), Obj::Str(url)),
                                ])),
                            ),
                        }
                        if self.doc.tracking.is_some() {
                            self.break_annot();
                        }
                        self.doc.tracking = Some(Tracking {
                            dict: d,
                            depth: self.stack.len(),
                            rect: None,
                            name: None,
                            broken: false,
                            goto: None,
                        });
                        self.doc.html_anchor = Some(true);
                    }
                    (None, Some(nm)) => {
                        let (_, y) = self.stream_point_device();
                        let arr = [
                            Obj::Named(format!("page{}", self.page_no).into_bytes()),
                            Obj::Name(b"XYZ".to_vec()),
                            Obj::Null,
                            Obj::num(y.to_f64() + 24.0, 8),
                            Obj::Null,
                        ];
                        self.add_dest(nm, &arr);
                        self.doc.html_anchor = Some(false);
                    }
                    (None, None) => self
                        .doc
                        .diag("html: You should have \"href\" or \"name\" in anchor tag!".into()),
                }
            }
            (b"a", HtmlTag::Close) => match self.doc.html_anchor.take() {
                Some(true) => {
                    self.break_annot();
                    self.doc.tracking = None;
                }
                Some(false) => {}
                None => self
                    .doc
                    .diag("html: No corresponding opening tag for html anchor.".into()),
            },
            (b"base", HtmlTag::Close) => self.doc.diag("html: Close tag for \"base\"???".into()),
            (b"base", _) => match attr(b"href") {
                Some(h) => self.doc.html_base = Some(h),
                None => self
                    .doc
                    .diag("html: \"href\" not found for \"base\" tag!".into()),
            },
            (b"img", HtmlTag::Close) => self.doc.diag("html: Close tag for \"img\"???".into()),
            // A gap: spc_html.c (ENABLE_HTML_IMG_SUPPORT) places the image
            // via spc_put_image; it is counted as ignored here.
            (b"img", _) => self.doc.ignored_special("html:<img>"),
            _ => {}
        }
    }

    /// `dvipdfmx:` specials (dvipdfmx's spc_dvipdfmx.c): `config`, read
    /// before the run, and `catch_phantom`.
    fn dvipdfmx_special(&mut self, r: &[u8]) {
        let mut p = Parser::new(r);
        p.mag = self.mag as f64 / 1000.0;
        match p.word() {
            Some(b"config") => {}
            Some(b"catch_phantom") => self.catch_phantom(&mut p),
            _ => self.doc.unknown_special("dvipdfmx:"),
        }
    }

    /// `dvipdfmx:catch_phantom true|false [height h] [depth d]`: whether a
    /// move to the right inside a link widens it ([`Phantom`]). `true`
    /// alone uses the current font's size; with a height or a depth, that
    /// box (a depth alone has height 0). It stays in effect after the link.
    fn catch_phantom(&mut self, p: &mut Parser) {
        let on = if p.keyword(b"true") {
            true
        } else if p.keyword(b"false") {
            false
        } else {
            self.doc
                .diag("dvipdfmx:catch_phantom: a boolean value expected but not found".into());
            return;
        };
        self.doc.phantom = if on { Phantom::FontSize } else { Phantom::Off };
        if !on {
            return;
        }
        let t = read_dims(p);
        if t.height.is_some() || t.depth.is_some() {
            // `phantom_height / dvi2pts` assigned to an `spt_t`: truncated
            // to DVI units (dvi2pts from XeTeX's num/den, without mag).
            let dvi2pts = 25_400_000.0 / 473_628_672.0 * (72.0 / 254_000.0);
            let spt = |v: Option<f64>| (v.unwrap_or(0.0) / dvi2pts) as i32;
            self.doc.phantom = Phantom::Box {
                height: spt(t.height),
                depth: spt(t.depth),
            };
        }
    }

    fn bxobj(&mut self, p: &mut Parser) {
        let Some(Obj::Named(name)) = p.object() else {
            self.doc.diag("pdf:bxobj without a name".into());
            return;
        };
        let t = read_dims(p);
        let bbox = match t.bbox {
            Some(b) => b.map(fx),
            None => [
                Fx::ZERO,
                fx(-t.depth.unwrap_or(0.0)),
                fx(t.width.unwrap_or(0.0)),
                fx(t.height.unwrap_or(0.0)),
            ],
        };
        if bbox[0] == bbox[2] || bbox[1] == bbox[3] {
            // spc_handler_pdfm_bform: no form, so what follows stays on
            // the page
            self.doc.diag("Bounding box has a zero dimension.".into());
            return;
        }
        self.begin_form(name, bbox);
    }

    fn uxobj(&mut self, p: &mut Parser) {
        let Some(Obj::Named(name)) = p.object() else {
            self.doc.diag("pdf:uxobj without a name".into());
            return;
        };
        let t = read_dims(p);
        if t.info().error {
            // spc_util_read_dimtrns failed: nothing is drawn
            self.doc
                .diag(format!("pdf:uxobj: invalid options: `{}'", lossy(p.s)));
            return;
        }
        match self.doc.named.get(&name).cloned() {
            Some(Named::Form(id)) => self.place_form(id, &t),
            Some(Named::Image(id)) => self.place_image(id, &t),
            // spc_handler_pdfm_uxobj: an XObject not yet made is reserved
            // (pdf_ximage_reserve) and placed; its `pdf:bxobj` makes it
            None => {
                let id = self.reserve_form(name);
                self.place_form(id, &t);
            }
            Some(_) => self
                .doc
                .diag(format!("pdf:uxobj: no XObject @{}", lossy(&name))),
        }
    }

    /// `pdf:uxobj @form [dims]`: a `pdf:bxobj` form placed as
    /// `pdf_dev_put_image` places it (`scale_to_fit_F` over the form's
    /// box as `pdf_ximage_set_form` keeps it, then the options' matrix
    /// about the current point; `clip` with a `bbox`).
    fn place_form(&mut self, id: u32, t: &Dims) {
        let Some(f) = self.doc.forms.get((id as usize).wrapping_sub(1)) else {
            return;
        };
        let ti = t.info();
        let (m1, v) = if self.doc.reserved_forms.values().any(|&(r, _)| r == id) {
            // pdf_ximage_scale_image's "maybe reserved" case: no scaling,
            // the user's bbox or the unit square
            let v = if ti.has_bbox {
                ti.bbox
            } else {
                [0.0, 0.0, 1.0, 1.0]
            };
            ([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], v)
        } else {
            let attr = crate::pic::dpx_form_bounds(f.dl.pdf_box, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            scale_to_fit_f(&ti, attr)
        };
        let place = dev_concat(Mat(m1.map(fx)).then(&Mat(ti.matrix.map(fx))));
        if ti.clip {
            let (x, y) = self.user_point();
            let (x, y) = self.rel(x, y);
            let to_stream = place
                .then(&Mat::translate(x, y))
                .then(&self.cur_ref().gs.ctm);
            let s = self.cur();
            s.save();
            let m = s.matrix(to_stream.to_f64());
            s.dl.paths.push(Path {
                paint: paint::CLIP,
                matrix: m,
                stroke: None,
                segs: clip_rect_segs(v),
            });
            let n = s.dl.paths.len() as u32 - 1;
            s.push(Item::Clip(n));
        }
        if let Some(name) = self.doc.form_names.get(&id).cloned() {
            self.dpx_put(&ti, &m1, ti.clip.then_some(v), &name);
        }
        self.draw_form(id, place);
        if ti.clip {
            self.cur().restore();
        }
        if self.doc.tracking.is_some() {
            // the form's box, placed at the current point (device space)
            let (px, py) = self.stream_point_device();
            let to_dev = place.then(&Mat::translate(px, py));
            let mut r = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
            for (cx, cy) in [(v[0], v[1]), (v[2], v[1]), (v[0], v[3]), (v[2], v[3])] {
                let (qx, qy) = to_dev.apply(fx(cx), fx(cy));
                let (qx, qy) = (qx.to_f64(), qy.to_f64());
                r = [r[0].min(qx), r[1].min(qy), r[2].max(qx), r[3].max(qy)];
            }
            self.expand_annot(r);
        }
    }

    /// `pdf:image [@name] [dims] (file) [<<entries>>]`, the entries for the
    /// image's own dictionary (`/Interpolate`, `/Decode`: graphics' keys
    /// `interpolate` and `decodearray`).
    fn image_special(&mut self, p: &mut Parser, draw: bool) {
        let name = if p.peek() == Some(b'@') {
            match p.object() {
                Some(Obj::Named(n)) => Some(n),
                _ => None,
            }
        } else {
            None
        };
        let t = read_dims(p);
        if t.info().error {
            // spc_util_read_blahblah failed: "Reading option field in
            // pdf:image failed." and nothing is loaded
            self.doc
                .diag(format!("pdf:image: invalid options: `{}'", lossy(p.s)));
            return;
        }
        let Some(file) = p.literal_string() else {
            self.doc
                .diag(format!("pdf:image without a file name: `{}'", lossy(p.s)));
            return;
        };
        let dict = match p.object().map(|o| self.fixup(o)) {
            Some(Obj::Dict(d)) => Some(d),
            _ => None,
        };
        let f = String::from_utf8_lossy(&file).into_owned();
        // A path the engine's own picture lookup found (`\XeTeXpicfile`,
        // `\XeTeXpdffile`, which `pic_out` writes as `pdf:image`) is used as
        // it is; any other name goes through the resolver, so that
        // confinement (FLASHTEX_CONFINE_READS) and the read set apply to it.
        let path = if self.doc.pictures.contains(&f) {
            Some(f.clone())
        } else {
            flashtex_engine::system::find_file(&f, flashtex_engine::resolver::Format::Pict)
        };
        let Some(path) = path else {
            // pdfximage.c's `pdf_ximage_findresource`: xdvipdfmx stops
            // ("Image inclusion failed. Could not find file: …", a WARN
            // only in dvipdfm's compatibility mode). A confined read
            // (FlashTeX's own mode) refused it: noted, and the PDF is made.
            if !flashtex_engine::system::reads_are_confined() {
                self.doc
                    .fatal(format!("Image inclusion failed. Could not find file: {f}"));
                return;
            }
            self.doc.diag(format!("pdf:image: cannot find {f}"));
            self.cur().unsupported(format!("image {f} not found"), None);
            return;
        };
        let id = match self.load_picture(&f, &path, t.page, t.pagebox, dict) {
            Ok(Named::Image(id)) => id,
            Ok(form) => {
                if let (Named::Form(id), true) = (&form, draw && !t.hide) {
                    self.place_form(*id, &t);
                }
                if let Some(n) = name {
                    self.doc.named.entry(n).or_insert(form);
                }
                return;
            }
            Err(e) => {
                // (a page the PDF file does not have, `[page=99]`: xdvipdfmx
                // stops, as for a file that is not there)
                if e.contains(super::images::NO_PAGE)
                    && !flashtex_engine::system::reads_are_confined()
                {
                    let page = t.page.unwrap_or(1);
                    self.doc.fatal(format!(
                        "Image inclusion failed for \"{path}\" (page={page})."
                    ));
                    return;
                }
                self.doc.diag(e.clone());
                self.cur().unsupported(e, None);
                return;
            }
        };
        // `pdf_ximage_load_image` gives a file it has loaded its entry as
        // it is: the name is an image's only when this load makes it
        let first = !self.doc.image_names.contains_key(&id);
        // a name a `pdf:uxobj` reserved: the image is that entry, with its
        // number (`pdf_ximage_load_image`), and what placed it draws it
        if let Some(n) = &name {
            if first {
                if let Some((form, x)) = self.doc.reserved_forms.remove(n) {
                    let pdf = self
                        .doc
                        .images
                        .get(id)
                        .is_some_and(|i| i.kind == super::images::Kind::Pdf);
                    let prefix = if pdf { "Fm" } else { "Im" };
                    self.doc.image_names.insert(id, format!("{prefix}{x}"));
                    self.doc.form_images.insert(form, id);
                }
            }
        }
        self.name_image(id);
        if let Some(n) = name.filter(|_| first) {
            self.doc.named.insert(n, Named::Image(id));
        }
        if draw && !t.hide {
            self.place_image(id, &t);
        }
    }

    /// Image `id` takes the image cache's next number, the first time it
    /// is loaded (`pdf_ximage_load_image`): its XObject's name.
    fn name_image(&mut self, id: u32) {
        if !self.doc.image_names.contains_key(&id) {
            let pdf = self
                .doc
                .images
                .get(id)
                .is_some_and(|i| i.kind == super::images::Kind::Pdf);
            let n = self.doc.ximages;
            self.doc.ximages += 1;
            self.doc
                .image_names
                .insert(id, format!("{}{n}", if pdf { "Fm" } else { "Im" }));
        }
    }

    /// `x:gsave` (`spc_handler_xtx_gsave`): `pdf_dev_gsave` and the fixed
    /// point duplicated.
    fn xtx_gsave(&mut self) {
        self.dpx_gsave();
        let top = self.doc.fixed_points.last().copied().unwrap_or((0.0, 0.0));
        self.doc.fixed_points.push(top);
    }

    /// `x:grestore` (`spc_handler_xtx_grestore`): `pdf_dev_grestore`, the
    /// fixed point popped, the fonts and the colour stack's top.
    fn xtx_grestore(&mut self) {
        let ok = self.cur().dev_restore();
        self.dpx(if ok { b" Q" } else { b"" });
        self.doc.fixed_points.pop();
        self.reset_color(false);
    }

    /// `pdf_dev_concat` of `m` (in dvipdfmx's device space) by itself.
    fn dev_concat(&mut self, m: [f64; 6]) {
        if self.dpx_concat(m) {
            let m = Mat(m.map(fx));
            let s = self.cur();
            s.gs.ctm = m.then(&s.gs.ctm);
            s.gs.dev_ctm = m.then(&s.gs.dev_ctm);
        }
    }

    /// dvips's `header=FILE` (`spc_handler_ps_header`): a PostScript header
    /// for PSTricks' drawings.
    fn ps_header(&mut self, r: &[u8]) {
        if r.len() < 2 || r[0] != b'=' {
            self.doc
                .diag("No filename specified for PSfile special.".into());
            return;
        }
        let name = String::from_utf8_lossy(&r[1..]).into_owned();
        let found =
            flashtex_engine::system::find_file(&name, flashtex_engine::resolver::Format::PsHeader)
                .and_then(|p| std::fs::read(p).ok());
        match found {
            Some(data) => self.doc.pst.headers.push(data),
            None => self.doc.diag(format!("PS header {name} not found.")),
        }
    }

    /// dvipdfmx's own CTM (`pdf_dev_currentmatrix`), which starts with
    /// the page's origin.
    fn dev_matrix(&self) -> [f64; 6] {
        self.cur_ref().gs.dev_ctm.to_f64()
    }

    /// `pst:` (`spc_handler_ps_tricksobj`) and the drawing case of `PST:`
    /// (`spc_handler_ps_tricks_render`): the code added to the drawing, and
    /// unless a `pst:` follows, the drawing converted to PDF by Ghostscript
    /// and placed with the CTM undone at the device's origin.
    fn pst_render(&mut self, code: &[u8]) {
        let m = self.dev_matrix();
        let ((x, y), _) = self.dpx_point();
        let mut gs_in = match self.doc.pst.gs_in.take() {
            Some(g) => g,
            None => self.doc.pst.drawing_start(&m, x, y),
        };
        gs_in.extend_from_slice(b"\nsave\n");
        gs_in.extend_from_slice(code);
        gs_in.extend_from_slice(b"\ncount 1 sub {pop} repeat restore\n");
        if self.next_pst {
            self.doc.pst.gs_in = Some(gs_in);
            return;
        }
        gs_in.extend_from_slice(b" showpage\n");
        let loaded = super::pst::distill(&gs_in, self.doc.filter_version())
            .and_then(|path| self.doc.images.load(&path, &path, 1, 0, None));
        let id = match loaded {
            Ok(id) => id,
            Err(e) => {
                self.doc.diag(e.clone());
                self.cur().unsupported(e, None);
                return;
            }
        };
        self.name_image(id);
        let t = Dims {
            matrix: Some(invert(&m)),
            ..Dims::default()
        };
        // `spc_put_image(spe, form_id, &p, 0, 0)`: at the device's origin
        let at = (self.r.h, self.r.v);
        (self.r.h, self.r.v) = (0, 0);
        self.place_image(id, &t);
        (self.r.h, self.r.v) = at;
    }

    /// `PST:` (`spc_handler_ps_trickscmd`): what its code does is guessed
    /// from the words in it, as dvipdfmx guesses.
    fn pst_cmd(&mut self, code: &[u8]) {
        const RENDER: u32 = 1;
        const PAGE_DEF: u32 = 1 << 2;
        const NEW_TEMP: u32 = 1 << 3;
        const ADD_TEMP: u32 = 1 << 4;
        const BEGIN_PUT: u32 = 1 << 5;
        const END_PUT: u32 = 1 << 6;
        const BEGIN_ROTATE: u32 = 1 << 7;
        const END_ROTATE: u32 = 1 << 8;
        const PARSE: u32 = 1 << 9;
        const REQ_REF: u32 = 1 << 10;
        const TRANSFORM: u32 = 1 << 11;
        const KEYS: [(&[u8], u32); 21] = [
            (b"LPut", ADD_TEMP | REQ_REF),
            (b"HPutPos", ADD_TEMP | REQ_REF),
            (b"PutBegin", BEGIN_PUT),
            (b"RotBegin", BEGIN_ROTATE),
            (b"clip", PARSE),
            (b"NewNode", PAGE_DEF | REQ_REF),
            (b"InitNC", RENDER | NEW_TEMP),
            (b"/Glbx", ADD_TEMP),
            (b"NewtonSolving", ADD_TEMP),
            (b"tx@LightThreeDDict", PAGE_DEF),
            (b"PutEnd", END_PUT),
            (b"RotEnd", END_ROTATE),
            (b"mtrxc", PARSE),
            (b"stroke", RENDER),
            (b"fill", RENDER),
            (b"Fill", RENDER),
            (b" Glbx", REQ_REF),
            (b"TextPathShow", PARSE),
            (b"/rotAngle", PAGE_DEF),
            (b"NAngle", REQ_REF),
            (b"TMatrix", TRANSFORM),
        ];
        // (the C's strstr stops at a NUL)
        let text = &code[..code.iter().position(|&c| c == 0).unwrap_or(code.len())];
        let mut exec = 0;
        for (k, v) in KEYS {
            if find(text, k).is_some() {
                exec |= v;
            }
        }
        if exec & NEW_TEMP != 0 {
            let mut d = code.to_vec();
            d.push(b'\n');
            self.doc.pst.temp_defs = Some(d);
        }
        if exec & RENDER != 0 {
            self.pst_render(code);
        }
        if exec & PARSE != 0 {
            self.pst_parse_path(code);
        }
        if exec & BEGIN_PUT != 0 {
            self.pst_begin_put(code, exec & ADD_TEMP != 0, exec & REQ_REF != 0);
        }
        if exec & END_PUT != 0 {
            match self.doc.pst.put_stack.pop() {
                Some((x, y)) => self.dev_concat([1.0, 0.0, 0.0, 1.0, -x, -y]),
                None => self.doc.diag("PSTricks: PutEnd without PutBegin".into()),
            }
        }
        if exec & BEGIN_ROTATE != 0 {
            self.pst_begin_rotate(code);
        }
        if exec & END_ROTATE != 0 {
            match self.doc.pst.rangles.pop() {
                Some(v) => {
                    let (c, s) = rot_cos_sin(v);
                    self.xtx_do_transform([c, -s, s, c, 0.0, 0.0]);
                }
                None => self.doc.diag("PSTricks: RotEnd without RotBegin".into()),
            }
        }
        if exec & TRANSFORM != 0 {
            self.pst_transform(code);
        }
        if exec & PAGE_DEF != 0 || exec == 0 {
            self.pst_page_def(code);
        }
    }

    /// `spc_handler_ps_tricks_parse_path`: the path the code makes (its
    /// ` clip` made a ` stroke `), drawn by Ghostscript and copied into the
    /// page as a clip (`pdf_copy_clip`). Code with no ` clip` is put in
    /// `tx@TextPathDict` with `stroke` doing nothing and waits for the next
    /// drawing; after a drawing waiting so, the code is not used at all:
    /// the drawing is converted with `flattenpath stroke` after it.
    fn pst_parse_path(&mut self, code: &[u8]) {
        let m = self.dev_matrix();
        let mut gs_in = match self.doc.pst.gs_in.take() {
            None => {
                let ((x, y), _) = self.dpx_point();
                let mut g = self.doc.pst.drawing_start(&m, x, y);
                // (the C's strstr stops at a NUL)
                let text = &code[..code.iter().position(|&c| c == 0).unwrap_or(code.len())];
                let Some(k) = find(text, b" clip") else {
                    g.extend_from_slice(b"tx@TextPathDict begin /stroke {} def\n");
                    g.extend_from_slice(code);
                    g.extend_from_slice(b"\nend\n");
                    self.doc.pst.gs_in = Some(g);
                    return;
                };
                g.extend_from_slice(&code[..k]);
                g.extend_from_slice(b" stroke ");
                // skip_white, parse_ident: the word `clip` (and what an
                // identifier takes after it)
                let mut i = skip_white_dpx(code, k);
                while i < code.len()
                    && (code[i] == 0
                        || b"!\"#$&'*+,-.0123456789:;=?@ABCDEFGHIJKLMNOPQRSTUVWXYZ\\^_`abcdefghijklmnopqrstuvwxyz|~"
                            .contains(&code[i]))
                {
                    i += 1;
                }
                g.extend_from_slice(&code[i..]);
                g
            }
            Some(mut g) => {
                g.extend_from_slice(b"flattenpath stroke\n");
                g
            }
        };
        gs_in.extend_from_slice(b" showpage\n");
        let content = super::pst::distill(&gs_in, self.doc.filter_version()).and_then(|path| {
            let bytes = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
            let pdf =
                flashtex_pdf::reader::PdfFile::parse(&bytes).map_err(|e| format!("{path}: {e}"))?;
            let pages = pdf.pages().map_err(|e| format!("{path}: {e}"))?;
            let page = pages.first().ok_or_else(|| format!("{path}: no page"))?;
            pdf.page_content(page).map_err(|e| format!("{path}: {e}"))
        });
        let content = match content {
            Ok(c) => c,
            Err(e) => {
                self.doc.diag(e.clone());
                self.cur().unsupported(e, None);
                return;
            }
        };
        let (bytes, failed) = super::pst::copy_clip(&content, &invert(&m));
        if failed {
            self.doc
                .diag("PSTricks: Failed to parse the clipping path.".into());
        }
        self.dpx(&bytes);
        self.literal(&bytes);
    }

    /// `spc_handler_ps_tricks_pdef`: the code added to the page's
    /// definitions, under the CTM moved to the fixed point.
    fn pst_page_def(&mut self, code: &[u8]) {
        let mut m = self.dev_matrix();
        let (px, py) = self.doc.fixed_points.last().copied().unwrap_or((0.0, 0.0));
        concat(&mut m, &[1.0, 0.0, 0.0, 1.0, px, py]);
        let ((x, y), _) = self.dpx_point();
        let d = self.doc.pst.page_defs.get_or_insert_with(Vec::new);
        d.extend_from_slice(
            format!(
                "gsave initmatrix {} concat {} {} moveto\n",
                super::pst::matrix(&m),
                super::pst::f(x - px),
                super::pst::f(y - py)
            )
            .as_bytes(),
        );
        d.extend_from_slice(code);
        d.extend_from_slice(b"\ngrestore\n");
    }

    /// `spc_handler_ps_tricks_bput`: the translation `PutBegin` makes,
    /// computed by Ghostscript, concatenated and kept for `PutEnd`.
    fn pst_begin_put(&mut self, code: &[u8], must_def: bool, pre_def: bool) {
        let label = must_def
            && (find(code, b"LPut").is_some_and(|k| k + 4 < code.len())
                || find(code, b"HPutPos").is_some_and(|k| k + 7 < code.len()));
        if !pre_def {
            self.doc.pst.temp_defs = None;
        }
        let m = self.dev_matrix();
        let ((x, y), _) = self.dpx_point();
        let (mut fx_, mut fy_) = (x, y);
        if label {
            // `get_origin`: the page's origin
            let [_, _, _, _, ox, oy] = self.page_origin();
            fx_ += ox;
            fy_ += oy;
        }
        let head = format!(
            "{} concat {} {} moveto\n",
            super::pst::matrix(&m),
            super::pst::f(fx_),
            super::pst::f(fy_)
        );
        let mut formula = head.into_bytes();
        formula.extend_from_slice(code);
        let Some(k) = find(&formula, b"PutBegin") else {
            return;
        };
        formula.truncate(k);
        formula.extend_from_slice(b"exch = =");
        let tr = match self.doc.pst.calculate(&formula, 2) {
            Ok(v) => {
                self.doc.pst.put_stack.push((v[0], v[1]));
                (v[0], v[1])
            }
            Err(e) => {
                self.doc.diag(e.clone());
                self.cur().unsupported(e, None);
                (0.0, 0.0)
            }
        };
        self.dev_concat([1.0, 0.0, 0.0, 1.0, tr.0, tr.1]);
        if must_def {
            let d = self.doc.pst.temp_defs.get_or_insert_with(Vec::new);
            d.extend_from_slice(b"gsave\n");
            if !label {
                d.extend_from_slice(
                    format!(
                        "{} concat {} {} moveto\n",
                        super::pst::matrix(&m),
                        super::pst::f(x),
                        super::pst::f(y)
                    )
                    .as_bytes(),
                );
            }
            d.extend_from_slice(code);
            d.extend_from_slice(b"\ngrestore\n");
        }
    }

    /// `spc_handler_ps_tricks_brotate`: the angle `RotBegin` rotates by,
    /// computed by Ghostscript from the angles before, as `x:rotate`.
    fn pst_begin_rotate(&mut self, code: &[u8]) {
        let sum: f64 = self.doc.pst.rangles.iter().sum();
        let mut cmd =
            format!("tx@Dict begin /RAngle {{ {} }} def\n", super::pst::f(sum)).into_bytes();
        cmd.extend_from_slice(code);
        let Some(k) = find(&cmd, b"RotBegin") else {
            return;
        };
        cmd.truncate(k);
        cmd.extend_from_slice(b"= end");
        match self.doc.pst.calculate(&cmd, 1) {
            Ok(v) => {
                self.doc.pst.rangles.push(v[0]);
                let (c, s) = rot_cos_sin(v[0]);
                self.xtx_do_transform([c, s, -s, c, 0.0, 0.0]);
            }
            Err(e) => {
                self.doc.pst.rangles.push(0.0);
                self.doc.diag(e.clone());
                self.cur().unsupported(e, None);
            }
        }
    }

    /// `spc_handler_ps_tricks_transform`: with `concat`, the matrix it
    /// makes, computed by Ghostscript, as `x:gsave` then the
    /// transformation; without, `x:grestore`.
    fn pst_transform(&mut self, code: &[u8]) {
        let mut cmd = b"matrix setmatrix ".to_vec();
        cmd.extend_from_slice(code);
        let Some(k) = find(&cmd, b"concat") else {
            self.xtx_grestore();
            return;
        };
        cmd.truncate(k);
        cmd.extend_from_slice(b"concat matrix currentmatrix ==");
        if let Some(b) = cmd.iter().position(|&c| c == b'{') {
            cmd[b] = b' ';
        }
        match self.doc.pst.calculate(&cmd, 6) {
            Ok(v) => {
                self.xtx_gsave();
                self.xtx_do_transform([v[0], v[1], v[2], v[3], v[4], v[5]]);
            }
            Err(e) => {
                self.doc.diag(e.clone());
                self.cur().unsupported(e, None);
            }
        }
    }

    /// dvi.c's `get_origin`: the page's origin as dvipdfmx's CTM starts
    /// with it.
    fn page_origin(&self) -> [f64; 6] {
        self.streams[0]
            .sup
            .origin
            .map_or([1.0, 0.0, 0.0, 1.0, 72.0, 72.0], |(x, y)| {
                [1.0, 0.0, 0.0, 1.0, x, y]
            })
    }

    /// dvips's `PSfile=FILE` (or `psfile=`) with its dimensions and
    /// transformation (spc_dvips.c's `spc_handler_ps_file`): the file loaded
    /// as `pdf_ximage_load_image` loads it (PostScript converted to PDF,
    /// [`super::eps`]) and placed as `spc_put_image` places it.
    fn ps_file(&mut self, r: &[u8]) {
        let mut i = skip_white_dpx(r, 0);
        if i + 1 >= r.len() || r[i] != b'=' {
            self.doc
                .diag("No filename specified for PSfile special.".to_string());
            return;
        }
        i += 1;
        let Some((file, rest)) = parse_filename(&r[i..]) else {
            self.doc
                .diag("No filename specified for PSfile special.".to_string());
            return;
        };
        let Some(t) = read_dims_dvips(rest) else {
            self.doc.diag(format!(
                "PSfile: bad dimension/transformation in `{}'",
                lossy(r)
            ));
            return;
        };
        let f = String::from_utf8_lossy(file).into_owned();
        let path = flashtex_engine::system::find_file(&f, flashtex_engine::resolver::Format::Pict);
        let loaded = match path {
            Some(path) => self.load_picture(&f, &path, None, None, None),
            None => Err(format!("Failed to read image file: {f}")),
        };
        match loaded {
            Ok(Named::Image(id)) => {
                self.name_image(id);
                self.place_image(id, &t);
            }
            Ok(Named::Form(id)) => self.place_form(id, &t),
            Ok(_) => {}
            Err(e) => {
                self.doc.diag(e.clone());
                self.cur().unsupported(e, None);
            }
        }
    }

    /// Draw image `id` at the current point as `t` says: dvipdfmx's
    /// `pdf_dev_put_image`. `pdf_ximage_scale_image` fits the image
    /// (`scale_to_fit_I` for raster images, whose unit square it maps;
    /// `scale_to_fit_F` for PDF pages, in the form's space), then the
    /// options' matrix applies about the current point; `clip` (on by
    /// default with a `bbox`) clips to the box in the fitted space.
    fn place_image(&mut self, id: u32, t: &Dims) {
        let Some(img) = self.doc.images.get(id).cloned() else {
            return;
        };
        let ti = t.info();
        let raster = img.kind != super::images::Kind::Pdf;
        let (m1, r) = if raster {
            scale_to_fit_i(&ti, &img)
        } else {
            scale_to_fit_f(&ti, img.attr_bbox)
        };
        // image space -> user space with the reference point at (0, 0)
        let place = dev_concat(Mat(m1.map(fx)).then(&Mat(ti.matrix.map(fx))));
        // The display list's image is flashtex_pdf's form
        // (`from_pdf_page`), whose /Matrix for a rotated page is
        // xdvipdfmx's (`set_transform_matrix`, the PDF's form) less (llx,
        // lly): made up here; the clip and the link box are in xdvipdfmx's
        // space.
        let draw = if !raster && img.rotate != 0 {
            Mat::translate(fx(img.bbox[0]), fx(img.bbox[1])).then(&place)
        } else {
            place
        };
        let v = r;
        let (x, y) = self.user_point();
        let (x, y) = self.rel(x, y);
        let ctm = self.cur_ref().gs.ctm;
        let to_stream = place.then(&Mat::translate(x, y)).then(&ctm);
        let clip = ti.clip;
        // (a BMP is an image XObject too, as main writes it)
        let put = self.doc.image_names.get(&id).cloned();
        let s = self.cur();
        if clip {
            s.save();
            let m = s.matrix(to_stream.to_f64());
            s.dl.paths.push(Path {
                paint: paint::CLIP,
                matrix: m,
                stroke: None,
                segs: clip_rect_segs(v),
            });
            let n = s.dl.paths.len() as u32 - 1;
            s.push(Item::Clip(n));
        }
        let m = draw.then(&Mat::translate(x, y)).then(&ctm);
        let n = s.matrix(m.to_f64());
        s.use_image(id);
        // a raster is painted with the fill alpha; a PDF page is a
        // form, whose strokes have the stroke alpha too
        let pdf_page = img.kind == super::images::Kind::Pdf;
        s.sync_alpha(pdf_page);
        if pdf_page {
            s.sync_image_state();
        }
        s.push(Item::Image { id, matrix: n });
        if clip {
            s.restore();
        }
        if let Some(name) = put {
            self.dpx_put(&ti, &m1, clip.then_some(v), &name);
        }
        if self.doc.tracking.is_some() {
            // the image's box through the placement and dvipdfmx's own CTM
            // (`pdf_dev_put_image`'s `pdf_dev_set_rect` after its concat)
            let dev = self.cur_ref().gs.dev_ctm;
            let (ux, uy) = self.user_point();
            let (dx, dy) = self.dev_rel(ux, uy);
            let to_dev = place.then(&Mat::translate(dx, dy)).then(&dev);
            let mut r = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
            for (cx, cy) in [(v[0], v[1]), (v[2], v[1]), (v[0], v[3]), (v[2], v[3])] {
                let (qx, qy) = to_dev.apply(fx(cx), fx(cy));
                let (qx, qy) = (qx.to_f64(), qy.to_f64());
                r = [r[0].min(qx), r[1].min(qy), r[2].max(qx), r[3].max(qy)];
            }
            self.expand_annot(r);
        }
    }
}

/// Why [`postscript_as_pdf`] has no PDF of a picture.
enum Picture {
    Text,
    Failed(String),
}

/// A picture xdvipdfmx converts (PostScript, [`super::eps`]; MetaPost,
/// [`super::mpost`], drawn in `fill` and `stroke`) as the converted PDF's
/// path; any other picture's path as it is. With whether it is MetaPost.
/// A MetaPost picture that needs more than that interpreter, which has no
/// fonts, is [`Picture::Text`]: [`Builder::mps_form`] draws it, or else
/// Ghostscript (MetaPost's `prologues:=2` with a reencoded font).
fn postscript_as_pdf(
    path: &str,
    version: (u32, u32),
    (fill, stroke): (Vec<f64>, Vec<f64>),
) -> Result<(String, bool), Picture> {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(16 << 10).read_to_end(&mut head))
        .map_err(|e| Picture::Failed(format!("cannot read {path}: {e}")))?;
    if super::eps::is_metapost(&head) {
        // xdvipdfmx draws it itself, in its own coordinates (gs would move
        // its bounding box's corner to the origin)
        super::mpost::convert(path, &fill, &stroke)
            .map(|p| (p, true))
            .map_err(|_| Picture::Text)
    } else if super::eps::is_postscript(&head) {
        super::eps::convert(path, version)
            .map(|p| (p, false))
            .map_err(Picture::Failed)
    } else {
        Ok((path.to_string(), false))
    }
}

/// C's `strstr`: where `pat` first is in `s`.
fn find(s: &[u8], pat: &[u8]) -> Option<usize> {
    s.windows(pat.len()).position(|w| w == pat)
}

/// `cos` and `sin` of `deg` degrees, as spc_dvips.c computes them.
fn rot_cos_sin(deg: f64) -> (f64, f64) {
    let r = deg * std::f64::consts::PI / 180.0;
    (r.cos(), r.sin())
}

/// `pdf_invertmatrix` (the identity for a matrix with no inverse).
fn invert(m: &[f64; 6]) -> [f64; 6] {
    let det = m[0] * m[3] - m[1] * m[2];
    if det.abs() < 2.5e-16 {
        return [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    }
    [
        m[3] / det,
        -m[1] / det,
        -m[2] / det,
        m[0] / det,
        (m[2] * m[5] - m[3] * m[4]) / det,
        (m[1] * m[4] - m[0] * m[5]) / det,
    ]
}

/// dpxutil.c's `skip_white`.
fn skip_white_dpx(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\x0c' | b'\r' | b'\n' | 0) {
        i += 1;
    }
    i
}

/// spc_util.c's `skip_blank`: spaces and tabs.
fn skip_blank(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && matches!(s[i], b' ' | b'\t') {
        i += 1;
    }
    i
}

/// spc_dvips.c's `parse_filename`: quoted by `"` or `'`, or up to a space;
/// the name and what follows it.
fn parse_filename(s: &[u8]) -> Option<(&[u8], &[u8])> {
    let (q, start) = match s.first() {
        None => return None,
        Some(&c) if c == b'"' || c == b'\'' => (c, 1),
        Some(_) => (b' ', 0),
    };
    let end = s[start..]
        .iter()
        .position(|&c| c == q)
        .map_or(s.len(), |k| start + k);
    let next = if q != b' ' {
        if end >= s.len() {
            return None;
        }
        end + 1
    } else {
        end
    };
    if end == start {
        return None;
    }
    Some((&s[start..end], &s[next..]))
}

/// dpxutil.c's `parse_float_decimal`: the number's text, `None` without a
/// digit; and where it stops.
fn parse_float_decimal(s: &[u8], mut i: usize) -> (Option<f64>, usize) {
    let st = i;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        i += 1;
    }
    let (mut state, mut digits) = (0i32, 0);
    while i < s.len() && state >= 0 {
        match s[i] {
            b'+' | b'-' if state == 2 => {
                state = 3;
                i += 1;
            }
            b'.' if state <= 0 => {
                state = 1;
                i += 1;
            }
            b'0'..=b'9' => {
                digits += 1;
                i += 1;
            }
            b'E' | b'e' if digits != 0 && state != 2 => {
                state = 2;
                i += 1;
            }
            _ => state = -1,
        }
    }
    if digits == 0 {
        return (None, i);
    }
    (Some(atof(&s[st..i])), i)
}

/// C's `atof` on what `parse_float_decimal` accepted: the longest prefix
/// that is a number.
fn atof(s: &[u8]) -> f64 {
    let t = String::from_utf8_lossy(s);
    (1..=t.len())
        .rev()
        .find_map(|n| t[..n].parse::<f64>().ok())
        .unwrap_or(0.0)
}

/// spc_util.c's `spc_read_dimtrns_dvips`: `hoffset voffset hsize vsize
/// hscale vscale angle clip llx lly urx ury rwi rhi` (`rwi`, `rhi` in
/// tenths of a bp), `key=value` or `key='value'`; the transformation is
/// `make_transmatrix(hoffset, voffset, hscale/100, vscale/100, angle)`.
/// Clipping only with `clip`. `None` where the C fails (an unknown key, a
/// missing value).
pub fn read_dims_dvips(s: &[u8]) -> Option<Dims> {
    let mut t = Dims {
        sxy: (1.0, 1.0),
        clip: Some(false),
        ..Dims::default()
    };
    let (mut xoff, mut yoff, mut xs, mut ys, mut rot) = (0.0, 0.0, 1.0, 1.0, 0.0);
    let mut bbox: Option<[f64; 4]> = None;
    let mut i = skip_blank(s, 0);
    while i < s.len() {
        // parse_c_ident
        if !(s[i].is_ascii_alphabetic() || s[i] == b'_') {
            break;
        }
        let st = i;
        while i < s.len() && (s[i].is_ascii_alphanumeric() || s[i] == b'_') {
            i += 1;
        }
        let key = &s[st..i];
        i = skip_blank(s, i);
        if key == b"clip" {
            t.clip = Some(true);
            continue;
        }
        if !matches!(
            key,
            b"hoffset"
                | b"voffset"
                | b"hsize"
                | b"vsize"
                | b"hscale"
                | b"vscale"
                | b"angle"
                | b"llx"
                | b"lly"
                | b"urx"
                | b"ury"
                | b"rwi"
                | b"rhi"
        ) {
            return None;
        }
        if i < s.len() && s[i] == b'=' {
            i = skip_blank(s, i + 1);
        }
        let v;
        if i < s.len() && (s[i] == b'\'' || s[i] == b'"') {
            let q = s[i];
            let (x, j) = parse_float_decimal(s, skip_blank(s, i + 1));
            let j = skip_blank(s, j);
            if x.is_some() && s.get(j) != Some(&q) {
                return None;
            }
            v = x;
            i = j + 1;
        } else {
            let (x, j) = parse_float_decimal(s, i);
            v = x;
            i = j;
        }
        let v = v?;
        match key {
            b"hoffset" => xoff = v,
            b"voffset" => yoff = v,
            b"hsize" => t.width = Some(v),
            b"vsize" => t.height = Some(v),
            b"hscale" => xs = v / 100.0,
            b"vscale" => ys = v / 100.0,
            b"angle" => rot = std::f64::consts::PI * v / 180.0,
            b"llx" => bbox.get_or_insert([0.0; 4])[0] = v,
            b"lly" => bbox.get_or_insert([0.0; 4])[1] = v,
            b"urx" => bbox.get_or_insert([0.0; 4])[2] = v,
            b"ury" => bbox.get_or_insert([0.0; 4])[3] = v,
            b"rwi" => t.width = Some(v / 10.0),
            _ => t.height = Some(v / 10.0),
        }
        i = skip_blank(s, i);
    }
    t.bbox = bbox;
    let (c, sn) = (rot.cos(), rot.sin());
    t.matrix = Some([xs * c, xs * sn, -ys * sn, ys * c, xoff, yoff]);
    Some(t)
}

/// dvipdfmx's dimension and transformation keywords.
#[derive(Clone, Debug, Default)]
pub struct Dims {
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub depth: Option<f64>,
    pub scale: Option<f64>,
    pub xscale: Option<f64>,
    pub yscale: Option<f64>,
    pub rotate: Option<f64>,
    pub bbox: Option<[f64; 4]>,
    pub matrix: Option<[f64; 6]>,
    pub clip: Option<bool>,
    pub page: Option<i32>,
    pub pagebox: Option<i32>,
    pub hide: bool,
    /// The C's `xscale` and `yscale` after the keys in their order (`scale`
    /// sets both, `xscale`/`yscale` one), from 1.
    pub sxy: (f64, f64),
    /// The C's key loop failed ("Unrecognized key or invalid value for
    /// dimension/transformation"): a key without its value, or a word
    /// that is not a key (simplecd's `rotate \c@sc@backsheetspinerot`).
    pub bad: bool,
}

/// `transform_info` as `spc_util_read_blahblah` (and
/// `spc_read_dimtrns_pdfm`) leave it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Info {
    pub width: f64,
    pub height: f64,
    pub depth: f64,
    /// `INFO_HAS_WIDTH`, `INFO_HAS_HEIGHT` (set by `height` and by `depth`),
    /// `INFO_HAS_USER_BBOX`, `INFO_DO_CLIP`.
    pub has_width: bool,
    pub has_height: bool,
    pub has_bbox: bool,
    pub clip: bool,
    pub bbox: [f64; 4],
    pub matrix: [f64; 6],
    /// The consistency check failed ("Can't supply overall scale along
    /// with axis scales."): the special does nothing.
    pub error: bool,
}

impl Dims {
    /// The C's checks after the keys: `xscale` with a width, else `yscale`
    /// with a height or depth, is ignored; else `scale` with an axis scale
    /// is an error. `matrix` replaces scales and rotation
    /// (`make_transmatrix` only without it). Clipping is on by default,
    /// and only with a `bbox`.
    pub fn info(&self) -> Info {
        let has_width = self.width.is_some();
        let has_height = self.height.is_some() || self.depth.is_some();
        let (mut xs, mut ys) = self.sxy;
        let mut error = false;
        if self.xscale.is_some() && has_width {
            xs = 1.0;
        } else if self.yscale.is_some() && has_height {
            ys = 1.0;
        } else if self.scale.is_some() && (self.xscale.is_some() || self.yscale.is_some()) {
            error = true;
        }
        let matrix = match self.matrix {
            Some(m) => m,
            None => {
                // make_transmatrix(M, 0, 0, xscale, yscale, M_PI * rotate / 180)
                let r = std::f64::consts::PI * self.rotate.unwrap_or(0.0) / 180.0;
                let (c, s) = (r.cos(), r.sin());
                [xs * c, xs * s, -ys * s, ys * c, 0.0, 0.0]
            }
        };
        Info {
            width: self.width.unwrap_or(0.0),
            height: self.height.unwrap_or(0.0),
            depth: self.depth.unwrap_or(0.0),
            has_width,
            has_height,
            has_bbox: self.bbox.is_some(),
            clip: self.clip.unwrap_or(true) && self.bbox.is_some(),
            bbox: self.bbox.unwrap_or([0.0; 4]),
            matrix,
            error,
        }
    }
}

/// `pdf_dev_concat`'s check: a matrix whose determinant is below
/// `OUR_EPSILON` (2.5e-16) is not concatenated ("Transformation matrix not
/// invertible."), so the image is drawn as if it were the identity
/// (measured: a picture XeTeX sized to nothing, `pdf:image matrix 0.0 0.0
/// 0.0 0.0 0.0 0.0`, is drawn as the unit square at the current point).
fn dev_concat(m: Mat) -> Mat {
    let [a, b, c, d, _, _] = m.to_f64();
    if (a * d - b * c).abs() < 2.5e-16 {
        Mat::IDENTITY
    } else {
        m
    }
}

/// `pdf_dev_rectclip(r.llx, r.lly, r.urx - r.llx, r.ury - r.lly)` as
/// `pdf_dev__rectshape` writes it: the corner and the two lengths, each
/// to the device's 3 decimals, in the fitted space (a raster image's unit
/// square, where the rounding shows at the image's size).
fn clip_rect_segs(v: [f64; 4]) -> Vec<flashtex_display_list::page::Seg> {
    let r = |x: f64| super::num::round_num(x, 3);
    super::page::rect_segs(r(v[0]), r(v[1]), r(v[2] - v[0]), r(v[3] - v[1]))
}

/// `scale_to_fit_I` (pdfximage.c): the matrix that maps a raster image's
/// unit square, and the clip rectangle in that square. Natural sizes come
/// from the pixels and the density; a width or height alone keeps the
/// *pixel* aspect ratio, as the C does.
pub fn scale_to_fit_i(p: &Info, img: &super::images::Image) -> ([f64; 6], [f64; 4]) {
    let (w_px, h_px) = (img.pixels.0 as f64, img.pixels.1 as f64);
    // I->attr.width * I->attr.xdensity
    let (nat_w, nat_h) = (img.bbox[2] - img.bbox[0], img.bbox[3] - img.bbox[1]);
    let (mut wd0, mut ht0, xscale, yscale, d_x, d_y);
    if p.has_bbox {
        wd0 = p.bbox[2] - p.bbox[0];
        ht0 = p.bbox[3] - p.bbox[1];
        xscale = nat_w / wd0;
        yscale = nat_h / ht0;
        d_x = -p.bbox[0] / wd0;
        d_y = -p.bbox[1] / ht0;
    } else {
        wd0 = nat_w;
        ht0 = nat_h;
        xscale = 1.0;
        yscale = 1.0;
        d_x = 0.0;
        d_y = 0.0;
    }
    if wd0 == 0.0 {
        wd0 = 1.0;
    }
    if ht0 == 0.0 {
        ht0 = 1.0;
    }
    let (s_x, s_y, dp);
    if p.has_width && p.has_height {
        s_x = p.width * xscale;
        s_y = (p.height + p.depth) * yscale;
        dp = p.depth * yscale;
    } else if p.has_width {
        s_x = p.width * xscale;
        s_y = s_x * (h_px / w_px);
        dp = 0.0;
    } else if p.has_height {
        s_y = (p.height + p.depth) * yscale;
        s_x = s_y * (w_px / h_px);
        dp = p.depth * yscale;
    } else {
        s_x = wd0;
        s_y = ht0;
        dp = 0.0;
    }
    let m = [
        s_x,
        0.0,
        0.0,
        s_y,
        d_x * s_x / xscale,
        d_y * s_y / yscale - dp,
    ];
    let r = if p.has_bbox {
        [
            p.bbox[0] / nat_w,
            p.bbox[1] / nat_h,
            p.bbox[2] / nat_w,
            p.bbox[3] / nat_h,
        ]
    } else {
        [0.0, 0.0, 1.0, 1.0]
    };
    (m, r)
}

/// `scale_to_fit_F` (pdfximage.c): the matrix for a form (a PDF page, or a
/// `pdf:bxobj` form) whose box is `attr` (`I->attr.bbox`), and the clip
/// rectangle in the form's space.
pub fn scale_to_fit_f(p: &Info, attr: [f64; 4]) -> ([f64; 6], [f64; 4]) {
    let (mut wd0, mut ht0, d_x, d_y);
    if p.has_bbox {
        wd0 = p.bbox[2] - p.bbox[0];
        ht0 = p.bbox[3] - p.bbox[1];
        d_x = -p.bbox[0];
        d_y = -p.bbox[1];
    } else {
        wd0 = attr[2] - attr[0];
        ht0 = attr[3] - attr[1];
        d_x = 0.0;
        d_y = 0.0;
    }
    if wd0 == 0.0 {
        wd0 = 1.0;
    }
    if ht0 == 0.0 {
        ht0 = 1.0;
    }
    let (s_x, s_y, dp);
    if p.has_width && p.has_height {
        s_x = p.width / wd0;
        s_y = (p.height + p.depth) / ht0;
        dp = p.depth;
    } else if p.has_width {
        s_x = p.width / wd0;
        s_y = s_x;
        dp = 0.0;
    } else if p.has_height {
        s_y = (p.height + p.depth) / ht0;
        s_x = s_y;
        dp = p.depth;
    } else {
        s_x = 1.0;
        s_y = 1.0;
        dp = 0.0;
    }
    let m = [s_x, 0.0, 0.0, s_y, s_x * d_x, s_y * d_y - dp];
    let r = if p.has_bbox { p.bbox } else { attr };
    (m, r)
}

pub fn read_dims(p: &mut Parser) -> Dims {
    let mut t = Dims {
        sxy: (1.0, 1.0),
        ..Dims::default()
    };
    loop {
        let save = p.i;
        let Some(w) = p.word() else { break };
        match w {
            b"width" => t.width = p.dimension(),
            b"height" => t.height = p.dimension(),
            b"depth" => t.depth = p.dimension(),
            b"scale" => {
                t.scale = p.number();
                if let Some(v) = t.scale {
                    t.sxy = (v, v);
                }
            }
            b"xscale" => {
                t.xscale = p.number();
                if let Some(v) = t.xscale {
                    t.sxy.0 = v;
                }
            }
            b"yscale" => {
                t.yscale = p.number();
                if let Some(v) = t.yscale {
                    t.sxy.1 = v;
                }
            }
            b"rotate" => {
                t.rotate = p.number();
                t.bad |= t.rotate.is_none();
            }
            b"bbox" => {
                let v: Option<Vec<f64>> = (0..4).map(|_| p.number()).collect();
                t.bbox = v.map(|v| [v[0], v[1], v[2], v[3]]);
            }
            b"matrix" => {
                let v: Option<Vec<f64>> = (0..6).map(|_| p.number()).collect();
                t.matrix = v.map(|v| [v[0], v[1], v[2], v[3], v[4], v[5]]);
            }
            b"clip" => t.clip = p.number().map(|v| v != 0.0),
            b"page" => t.page = p.number().map(|v| v as i32),
            // strcasecmp; no box name: pdf_page_boundary__auto
            b"pagebox" => {
                t.pagebox = p
                    .word()
                    .map(|w| super::images::pagebox_code(&w.to_ascii_lowercase()).unwrap_or(0))
            }
            b"hide" => t.hide = true,
            // (parse_c_ident: a word that does not start like an
            // identifier ends the keys without an error)
            w => {
                t.bad |= w[0].is_ascii_alphabetic() || w[0] == b'_';
                p.i = save;
                break;
            }
        }
        t.bad |= match w {
            b"width" => t.width.is_none(),
            b"height" => t.height.is_none(),
            b"depth" => t.depth.is_none(),
            b"scale" => t.scale.is_none(),
            b"xscale" => t.xscale.is_none(),
            b"yscale" => t.yscale.is_none(),
            b"bbox" => t.bbox.is_none(),
            b"matrix" => t.matrix.is_none(),
            b"clip" => t.clip.is_none(),
            _ => false,
        };
    }
    t
}

/// `pdf:btrans`'s transformation: `ti.matrix` of `spc_read_dimtrns_pdfm`
/// ([`Dims::info`]): `matrix a b c d e f` if given, else the scales and
/// `rotate` (`make_transmatrix`).
pub fn read_transform(p: &mut Parser) -> Mat {
    Mat(read_dims(p).info().matrix.map(fx))
}

/// The name trees dvipdfmx writes (pdfdoc.c's `name_dict_categories`, in
/// its order).
pub const NAME_CATEGORIES: [&[u8]; 10] = [
    b"Dests",
    b"AP",
    b"JavaScript",
    b"Pages",
    b"Templates",
    b"IDS",
    b"URLS",
    b"EmbeddedFiles",
    b"AlternatePresentations",
    b"Renditions",
];

/// `pdf:docview <<...>>` into the catalog (spc_pdfm.c's
/// spc_handler_pdfm_docview): a `/ViewerPreferences` dictionary merges
/// into the one the catalog has ("Avoid overriding whole
/// ViewerPreferences"), every other entry replaces.
fn docview(catalog: &mut Dict, mut d: Dict) {
    if let Some(Obj::Dict(old)) = catalog.get_mut(b"ViewerPreferences") {
        if let Some(Obj::Dict(add)) = d.get(b"ViewerPreferences") {
            old.merge(add);
            d.remove(b"ViewerPreferences");
        }
    }
    catalog.merge(&d);
}

/// The keys whose string values dvipdfmx takes for text strings
/// (spc_pdfm.c's `default_taintkeys`).
const TEXT_KEYS: [&[u8]; 11] = [
    b"Title",
    b"Author",
    b"Subject",
    b"Keywords",
    b"Creator",
    b"Producer",
    b"Contents",
    b"Subj",
    b"TU",
    b"T",
    b"TM",
];

/// dvipdfmx's `modify_strings` for an XDV file (spc_pdfm.c): every string
/// under a text key ([`TEXT_KEYS`]; in an array, under the array's key;
/// in a nested dictionary, under that dictionary's keys) that has a byte
/// above 127 and no UTF-16BE byte order mark is read as UTF-8 and written
/// as UTF-16BE with the mark. A string that is not UTF-8 stops the walk,
/// as the C's error does (strings after it stay as they are); its key is
/// the error.
pub fn text_strings(d: &mut Dict) -> Result<(), Vec<u8>> {
    match text_strings_with(d, &ToUnicode::default(), &mut Vec::new()) {
        Ok(()) => Ok(()),
        Err(Stop::Failed(k)) => Err(k),
        Err(Stop::Fatal(_)) => unreachable!("no CMap"),
    }
}

/// Why [`text_strings_with`] stopped.
pub enum Stop {
    /// A string under this key did not convert (the C's warning).
    Failed(Vec<u8>),
    /// A fatal dvipdfmx error: the run fails.
    Fatal(String),
}

/// `modify_strings` with `pdf:tounicode`'s state ([`ToUnicode`]): the text
/// keys are the default ones and those `pdf:tounicode` added; with a CMap
/// in effect, every string under one that does not start with the byte
/// order mark, ASCII or not, is decoded through the CMap
/// ([`super::cmap::reencode`]), else it is read as UTF-8 as
/// [`text_strings`] says. `warn` gets the CMap's warnings.
pub fn text_strings_with(d: &mut Dict, tu: &ToUnicode, warn: &mut Vec<String>) -> Result<(), Stop> {
    let cmap = tu.cmap.map(|id| tu.cache.get(id).clone());
    let cx = (tu, cmap.as_deref());
    for (k, v) in d.0.iter_mut() {
        text_strings_of(k, v, cx, warn)?;
    }
    Ok(())
}

fn text_strings_of(
    k: &[u8],
    v: &mut Obj,
    cx: (&ToUnicode, Option<&CMap>),
    warn: &mut Vec<String>,
) -> Result<(), Stop> {
    match v {
        Obj::Str(s) => {
            let (tu, cmap) = cx;
            let key = TEXT_KEYS.contains(&k) || tu.extra_keys.iter().any(|x| x == k);
            if !key || s.starts_with(b"\xfe\xff") {
                return Ok(());
            }
            if let Some(cmap) = cmap {
                match reencode(cmap, s, warn) {
                    Ok(Some(u)) => *s = u,
                    Ok(None) => return Err(Stop::Failed(k.to_vec())),
                    Err(e) => return Err(Stop::Fatal(e)),
                }
            } else if s.iter().any(|&c| c > 127) {
                match utf8_to_utf16be(s) {
                    Some(u) => *s = u,
                    None => return Err(Stop::Failed(k.to_vec())),
                }
            }
            Ok(())
        }
        Obj::Array(a) => a
            .iter_mut()
            .try_for_each(|e| text_strings_of(k, e, cx, warn)),
        Obj::Dict(d) => {
            d.0.iter_mut()
                .try_for_each(|(k, v)| text_strings_of(k, v, cx, warn))
        }
        _ => Ok(()),
    }
}

/// `reencode_string_from_utf8_to_utf16be`: the C's UTF-8 reader
/// (unicode.c's `UC_UTF8_decode_char`: overlong forms accepted, 5- and
/// 6-byte forms read but out of range), `None` for a string it rejects.
fn utf8_to_utf16be(s: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![0xfe, 0xff];
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        i += 1;
        let (mut u, n) = match c {
            0..=0x7f => (c as u32, 0),
            _ if c & 0xe0 == 0xc0 => ((c & 31) as u32, 1),
            _ if c & 0xf0 == 0xe0 => ((c & 0x0f) as u32, 2),
            _ if c & 0xf8 == 0xf0 => ((c & 0x07) as u32, 3),
            _ if c & 0xfc == 0xf8 => ((c & 0x03) as u32, 4),
            _ if c & 0xfe == 0xfc => ((c & 0x01) as u32, 5),
            _ => return None,
        };
        let cont = s.get(i..i + n)?;
        for &b in cont {
            if b & 0xc0 != 0x80 {
                return None;
            }
            u = (u << 6) | (b & 0x3f) as u32;
        }
        i += n;
        if u > 0x10ffff || (0xd800..=0xdfff).contains(&u) {
            return None;
        }
        if u <= 0xffff {
            out.extend_from_slice(&(u as u16).to_be_bytes());
        } else {
            let v = u - 0x10000;
            out.extend_from_slice(&((0xd800 + (v >> 10)) as u16).to_be_bytes());
            out.extend_from_slice(&((0xdc00 + (v & 0x3ff)) as u16).to_be_bytes());
        }
    }
    Some(out)
}

fn lossy(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// `pdf_concatmatrix(M, N)`: M becomes N then M.
fn concat(m: &mut [f64; 6], n: &[f64; 6]) {
    let [a, b, c, d, _, _] = *m;
    m[0] = n[0] * a + n[1] * c;
    m[1] = n[0] * b + n[1] * d;
    m[2] = n[2] * a + n[3] * c;
    m[3] = n[2] * b + n[3] * d;
    m[4] += n[4] * a + n[5] * c;
    m[5] += n[4] * b + n[5] * d;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `put1` and `fnt1` have one byte of parameter, like `set1` (dvi.c's
    /// dvi_scan_specials): a special after them is found. TL's tkz-tab
    /// manual switches fonts with `fnt1` before hyperref's `dvipdfmx:config
    /// C 0x0010` on page 1; the scan lost its place there, the flag was
    /// missed, and every link's destination was renamed (`(0)`, `(1)`, ...)
    /// where xdvipdfmx keeps hyperref's names.
    #[test]
    fn specials_after_put_and_fnt_are_scanned() {
        let mut b = vec![235, 5, 239, 3, b'a', b'b', b'c', 133, 65, 239, 1, b'x'];
        b.extend([236, 0, 5, 134, 0, 65, 239, 1, b'y', 128, 66, 239, 1, b'z']);
        assert_eq!(
            scan_specials(&b).collect::<Vec<_>>(),
            [&b"abc"[..], b"x", b"y", b"z"]
        );
    }

    #[test]
    fn paper_specials() {
        let ops = paper_of(b"pdf:pagesize width 614.295pt height 794.96999pt", 1000);
        let [PaperOp::Width(w), PaperOp::Height(h)] = ops[..] else {
            panic!("{ops:?}");
        };
        assert!((w.to_f64() - 612.0).abs() < 1e-3 && (h.to_f64() - 792.0).abs() < 1e-3);
        assert_eq!(
            paper_of(b"pdf:pagesize default", 1000),
            vec![PaperOp::Default]
        );
        let ops = paper_of(b"papersize=597.50787pt,845.04684pt", 1000);
        let [PaperOp::Paper(w, _)] = ops[..] else {
            panic!("{ops:?}");
        };
        assert!((w.to_f64() - 595.2756).abs() < 1e-3);
        assert_eq!(paper_of(b"pdf:papersize 100bp 200bp", 1000).len(), 1);
        assert_eq!(paper_of(b"x:papersize=\"100bp,200bp\"", 1000).len(), 1);
        // not keywords scan_special knows
        assert!(paper_of(b"pdf:pagesize letter", 1000).is_empty());
        assert!(paper_of(b"pagesize width 100bp", 1000).is_empty());
        assert!(paper_of(b"pdf:dest (x) [@thispage /Fit]", 1000).is_empty());
        // at \mag 2000: pagesize's lengths magnified, a `true` one not
        // (TeX Live 2026 xdvipdfmx, tests/output_mag.rs); papersize's not
        let ops = paper_of(b"pdf:pagesize width 300bp height 200truebp", 2000);
        assert_eq!(
            ops,
            vec![PaperOp::Width(fx(600.0)), PaperOp::Height(fx(200.0))]
        );
        let ops = paper_of(b"papersize=300bp,200bp", 2000);
        assert_eq!(ops, vec![PaperOp::Paper(fx(300.0), fx(200.0))]);
    }

    /// Measured (TeX Live 2026 xdvipdfmx): `dvipdfmx:config g 2.5pt` on
    /// the first page grows the links of every page by 2.4907 bp (`/Rect
    /// [74.74 704.239 90.182 722.491]` for a box 77.23 706.73 87.691 720),
    /// a `g 10` on the second page changes nothing.
    #[test]
    fn config_grow_lengths() {
        let g = |s: &str| config_grow(s.as_bytes());
        let (x, y) = g("dvipdfmx:config g 2.5pt").unwrap();
        assert!((x - 2.4906600).abs() < 1e-6 && x == y);
        assert_eq!(g("dvipdfmx:config g 10"), Some((10.0, 10.0)));
        assert_eq!(g("dvipdfmx:config g 1bp,2bp"), Some((1.0, 2.0)));
        assert_eq!(g("dvipdfmx:config C 0x0010"), None);
        assert_eq!(g("pdf:config g 1"), None);
    }

    #[test]
    fn html_tags() {
        let (n, a, k) = html_tag(b" <A HREF=\"https://e.x/\" target='t'>").unwrap();
        assert_eq!((n.as_slice(), k), (&b"a"[..], HtmlTag::Open));
        assert_eq!(a[0], (b"href".to_vec(), b"https://e.x/".to_vec()));
        assert_eq!(a[1], (b"target".to_vec(), b"t".to_vec()));
        assert_eq!(html_tag(b"</a>").unwrap().2, HtmlTag::Close);
        assert_eq!(html_tag(b"<base href=\"x\"/>").unwrap().2, HtmlTag::Empty);
        assert!(html_tag(b"<a href=x>").is_none());
        assert!(html_tag(b"<a href=\"x\"").is_none());
        // measured: base http://b.example/dir/ makes #here and page.html
        // http://b.example/dir/#here and http://b.example/dir/page.html
        let b = Some(&b"http://b.example/dir/"[..]);
        assert_eq!(fqurl(b, b"#here"), b"http://b.example/dir/#here");
        assert_eq!(fqurl(b, b"page.html"), b"http://b.example/dir/page.html");
        assert_eq!(fqurl(b, b"/abs"), b"http://b.example/dir/abs");
        assert_eq!(fqurl(None, b"#here"), b"#here");
    }

    #[test]
    fn colors() {
        let c = |s: &str| read_color(&mut Parser::new(s.as_bytes()));
        assert_eq!(c("rgb 1 0 0.5"), Some(Col(vec![1.0, 0.0, 0.5])));
        assert_eq!(c("cmyk 0.1 0.8 0.2 0.05").unwrap().0.len(), 4);
        assert_eq!(c("gray 0.5"), Some(Col(vec![0.5])));
        assert_eq!(c("Red"), Some(Col(vec![0.0, 1.0, 1.0, 0.0])));
        assert_eq!(c("hsb 0 1 1"), Some(Col(vec![1.0, 0.0, 0.0])));
        // spc_util.c's case 6: h = 1 is not red
        assert_eq!(c("hsb 1 1 1"), Some(Col(vec![1.0, 0.0, 1.0])));
        // measured (TeX Live 2026 xdvipdfmx): `color push Apricot` is
        // `0 0.32 0.52 0 k`, `Gray` is `0.5 g`; `grey 0.5`, a bare `0.25`
        // and arrays are not colours of a `color` special (no colour set)
        assert_eq!(c("Apricot"), Some(Col(vec![0.0, 0.32, 0.52, 0.0])));
        assert_eq!(c("Gray"), Some(Col(vec![0.5])));
        assert_eq!(c("Black"), Some(Col(vec![0.0])));
        assert_eq!(c("grey 0.5"), None);
        assert_eq!(c("0.25"), None);
        assert_eq!(c("[1]"), None);
        let q = |s: &str| read_pdf_color(&mut Parser::new(s.as_bytes()));
        assert_eq!(q("[1]"), Some(Col(vec![1.0])));
        assert_eq!(q("[0 0.5 1]"), Some(Col(vec![0.0, 0.5, 1.0])));
        assert_eq!(q("0 0.5 1"), Some(Col(vec![0.0, 0.5, 1.0])));
        // measured: `pdf:bcolor MidnightBlue` is `0.98 0.13 0 0.43 k`
        assert_eq!(q("MidnightBlue"), Some(Col(vec![0.98, 0.13, 0.0, 0.43])));
        // measured: `[0.12345 0.0005 0.9996]` is `0.123 0.001 1 rg`
        assert_eq!(
            q("[0.12345 0.0005 0.9996]"),
            Some(Col(vec![0.123, 0.001, 1.0]))
        );
        // measured (beamer's mirage theme, xcolor's mix): `color push rgb
        // 0.80518 0.84157 0.8855` is `0.805 0.842 0.885 rg`
        let c3 = |s: &str| {
            read_color(&mut Parser::new(s.as_bytes())).map(|c| {
                let mut b = Vec::new();
                for v in c.0 {
                    super::super::num::push_num(&mut b, v, 5);
                    b.push(b' ');
                }
                String::from_utf8(b).unwrap()
            })
        };
        assert_eq!(
            c3("rgb 0.80518 0.84157 0.8855").as_deref(),
            Some("0.805 0.842 0.885 ")
        );
        assert_eq!(
            q("/DeviceCMYK [0 0 0 1]"),
            Some(Col(vec![0.0, 0.0, 0.0, 1.0]))
        );
        assert_eq!(q("[0 1]"), None);
        assert_eq!(q("[1 0 0"), None);
    }

    /// Text strings as TeX Live 2026's xdvipdfmx writes them (measured:
    /// `pdf:docinfo <</Title (Café ü) /Author (plain) /Subject <FEFF00E9>
    /// /Custom (é)>>` gives `/Title <feff00430061006600e9002000fc>`,
    /// `/Author (plain)`, `/Subject <feff00e9>`, `/Custom <c3a9>`;
    /// `pdf:outline 1 <</Title (Sécond) /X <</T (é)>> >>` gives
    /// `<feff005300e90063006f006e0064>` and `/T <feff00e9>`; `pdf:ann`'s
    /// `/Contents (Ünï) /NM (é)`, `<feff00dc006e00ef>` and `<c3a9>`).
    #[test]
    fn text_strings_are_utf16() {
        let mut d = match Parser::new(
            "<</Title (Café ü) /Author (plain) /Subject <FEFF00E9> /Custom (é) \
             /X <</T (é)>> /Contents [(Ünï)] /NM (é)>>"
                .as_bytes(),
        )
        .object()
        {
            Some(Obj::Dict(d)) => d,
            o => panic!("{o:?}"),
        };
        assert_eq!(text_strings(&mut d), Ok(()));
        let s = |k: &[u8]| d.get(k).unwrap().as_str().unwrap().to_vec();
        assert_eq!(
            s(b"Title"),
            b"\xfe\xff\x00C\x00a\x00f\x00\xe9\x00 \x00\xfc".to_vec()
        );
        assert_eq!(s(b"Author"), b"plain".to_vec());
        assert_eq!(s(b"Subject"), b"\xfe\xff\x00\xe9".to_vec());
        assert_eq!(s(b"Custom"), "é".as_bytes().to_vec());
        assert_eq!(s(b"NM"), "é".as_bytes().to_vec());
        let x = d.get(b"X").unwrap().as_dict().unwrap();
        assert_eq!(x.get(b"T").unwrap().as_str().unwrap(), b"\xfe\xff\x00\xe9");
        let c = d.get(b"Contents").unwrap().as_array().unwrap();
        assert_eq!(c[0].as_str().unwrap(), b"\xfe\xff\x00\xdc\x00n\x00\xef");
        // beyond the BMP: a surrogate pair; not UTF-8: the key is the error
        assert_eq!(
            utf8_to_utf16be("𝔸".as_bytes()),
            Some(b"\xfe\xff\xd8\x35\xdd\x38".to_vec())
        );
        let mut bad = Dict(vec![(b"T".to_vec(), Obj::Str(vec![0xff]))]);
        assert_eq!(text_strings(&mut bad), Err(b"T".to_vec()));
    }

    /// Measured (TeX Live 2026 xdvipdfmx): `pdf:docview <</ViewerPreferences
    /// <</HideToolbar true /FitWindow true>> /PageMode /UseOutlines>>`, then
    /// `pdf:docview <</ViewerPreferences <</HideMenubar true>> >>`, gives a
    /// catalog with `/PageMode /UseOutlines` and all three preferences.
    #[test]
    fn docview_merges_viewer_preferences() {
        let dict = |s: &str| match Parser::new(s.as_bytes()).object() {
            Some(Obj::Dict(d)) => d,
            o => panic!("{o:?}"),
        };
        let mut cat = Dict::default();
        docview(
            &mut cat,
            dict("<</ViewerPreferences <</HideToolbar true /FitWindow true>> /PageMode /UseOutlines>>"),
        );
        docview(
            &mut cat,
            dict("<</ViewerPreferences <</HideMenubar true>> >>"),
        );
        assert_eq!(
            cat.get(b"PageMode"),
            Some(&Obj::Name(b"UseOutlines".to_vec()))
        );
        let vp = cat.get(b"ViewerPreferences").unwrap().as_dict().unwrap();
        for k in [&b"HideToolbar"[..], b"FitWindow", b"HideMenubar"] {
            assert_eq!(vp.get(k), Some(&Obj::Bool(true)), "{}", lossy(k));
        }
    }

    #[test]
    fn dvips_dimensions() {
        // graphicx's xetex.def: `PSfile="f.eps" llx=0 lly=0 urx=467 ury=87 rwi=1757`
        let t = read_dims_dvips(b" llx=0 lly=0 urx=467 ury=87 rwi=1757 ").unwrap();
        let i = t.info();
        assert!(i.has_width && !i.has_height && i.has_bbox && !i.clip);
        assert!((i.width - 175.7).abs() < 1e-9);
        assert_eq!(i.bbox, [0.0, 0.0, 467.0, 87.0]);
        assert_eq!(i.matrix, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        // quoted values, scales in percent, offsets, clip without a value
        let t = read_dims_dvips(b"hscale='50' vscale=200 hoffset=3 voffset=-4 clip llx=1 rhi=20")
            .unwrap();
        let i = t.info();
        assert!(i.clip && i.has_height && (i.height - 2.0).abs() < 1e-9);
        assert_eq!(i.matrix, [0.5, 0.0, 0.0, 2.0, 3.0, -4.0]);
        assert_eq!(i.bbox, [1.0, 0.0, 0.0, 0.0]);
        // an unknown key or a missing value: the special fails
        assert!(read_dims_dvips(b"width=3").is_none());
        assert!(read_dims_dvips(b"rwi=").is_none());
        assert_eq!(
            parse_filename(b"'a b.eps' llx=1"),
            Some((&b"a b.eps"[..], &b" llx=1"[..]))
        );
        assert_eq!(
            parse_filename(b"f.eps llx=1"),
            Some((&b"f.eps"[..], &b" llx=1"[..]))
        );
        assert_eq!(parse_filename(b"\"f.eps"), None);
    }

    #[test]
    fn transforms() {
        let m = read_transform(&mut Parser::new(b"rotate 30"));
        let [a, b, c, d, _, _] = m.to_f64();
        assert!((a - 0.866025).abs() < 1e-6 && (b - 0.5).abs() < 1e-9);
        assert!((c + 0.5).abs() < 1e-9 && (d - 0.866025).abs() < 1e-6);
        let m = read_transform(&mut Parser::new(
            b"matrix 1.0 0.0 0.0 1.0 88.75949 26.16994",
        ));
        assert_eq!(m.to_f64()[4], 88.75949);
    }

    /// A 7 x 5 pixel raster image at `dpi`.
    fn raster(dpi: (f64, f64)) -> super::super::images::Image {
        let (w, h) = (7.0 * 72.0 / dpi.0, 5.0 * 72.0 / dpi.1);
        super::super::images::Image {
            id: 1,
            key: [0; 32],
            kind: super::super::images::Kind::Png,
            path: String::new(),
            bbox: [0.0, 0.0, w, h],
            pixels: (7, 5),
            res: dpi,
            page: 1,
            page_box: "crop",
            rotate: 0,
            matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            attr_bbox: [0.0, 0.0, w, h],
            dict: None,
            info: flashtex_display_list::json::Json::Null,
        }
    }

    fn info(s: &str) -> Info {
        read_dims(&mut Parser::new(s.as_bytes())).info()
    }

    fn close(a: &[f64], b: &[f64], tol: f64) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tol)
    }

    /// Expected values: TeX Live 2026 xetex -ini + xdvipdfmx 20260317
    /// (macOS arm64), each `\special{pdf:image ...}` on its own page, the
    /// image's `cm` and clip `re` read from the PDF (lane AUDIT-DVIPDFMX).
    #[test]
    fn pdf_image_fits_as_xdvipdfmx() {
        let img = raster((72.0, 72.0));
        let fit = |s: &str, img: &super::super::images::Image| {
            let ti = info(s);
            let (m1, r) = scale_to_fit_i(&ti, img);
            let m = Mat(m1.map(fx)).then(&Mat(ti.matrix.map(fx))).to_f64();
            (m, r, ti)
        };
        // `bbox` without a size: the whole image at the box's size,
        // clipped by default ("q 3 0 0 2 -.429 -.4 cm n .143 .2 .429 .4 re W n")
        let (m, r, ti) = fit("bbox 1 1 4 3", &img);
        assert!(
            close(&m, &[3.0, 0.0, 0.0, 2.0, -0.428571, -0.4], 1e-5),
            "{m:?}"
        );
        assert!(ti.clip);
        let segs = clip_rect_segs(r);
        assert_eq!(
            segs,
            super::super::page::rect_segs(0.143, 0.2, 0.429, 0.4),
            "the rectangle as `.143 .2 .429 .4 re`"
        );
        // `clip 0` turns it off
        assert!(!info("bbox 1 1 4 3 clip 0").clip);
        // no bbox: no clip
        assert!(!info("width 3pt").clip);
        // `depth` alone is a height: "13.948 0 0 9.963 ... -9.963"
        let (m, _, _) = fit("depth 10pt", &img);
        assert!(
            close(&m, &[13.9477, 0.0, 0.0, 9.9626, 0.0, -9.9626], 1e-3),
            "{m:?}"
        );
        // `xscale` with `width` is ignored: "29.888 0 0 21.349"
        let (m, _, _) = fit("width 30pt xscale 2", &img);
        assert!(
            close(&m, &[29.888, 0.0, 0.0, 21.349, 0.0, 0.0], 1e-3),
            "{m:?}"
        );
        // `scale` with `xscale` is an error: no image
        assert!(info("scale 2 xscale 3").error);
        // `matrix` replaces `scale`: "7 0 0 5 5 6"
        let (m, _, _) = fit("matrix 1 0 0 1 5 6 scale 2", &img);
        assert!(close(&m, &[7.0, 0.0, 0.0, 5.0, 5.0, 6.0], 1e-9), "{m:?}");
        // a width alone keeps the pixel aspect ratio, not the density's:
        // 144 x 300 dpi, "49.8132 0 0 35.58086"
        let dpi = raster((144.0, 300.0));
        let (m, _, _) = fit("width 50pt", &dpi);
        assert!(
            close(&m, &[49.8132, 0.0, 0.0, 35.58086, 0.0, 0.0], 1e-4),
            "{m:?}"
        );
        // and a height alone: "69.73848 0 0 49.8132"
        let (m, _, _) = fit("height 50pt", &dpi);
        assert!(
            close(&m, &[69.73848, 0.0, 0.0, 49.8132, 0.0, 0.0], 1e-4),
            "{m:?}"
        );
    }

    /// Forms (`scale_to_fit_F`): a `pdf:bxobj @f1 bbox 10 10 80 50` form
    /// placed `height 40bp` is scaled by 40/50, not 40/40, because
    /// `pdf_ximage_set_form` never sets its second corner's y (measured 0
    /// on the ruling build); `width 35bp` by 35/70. A PDF page's /Rotate
    /// 270 over CropBox [10 10 80 50]: /Matrix [0 1 -1 0 60 0].
    #[test]
    fn forms_fit_as_xdvipdfmx() {
        let id = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        let attr = crate::pic::dpx_form_bounds([10.0, 10.0, 80.0, 50.0], id);
        assert_eq!(attr, [10.0, 0.0, 80.0, 50.0]);
        let (m, r) = scale_to_fit_f(&info("height 40bp"), attr);
        assert!(close(&m, &[0.8, 0.0, 0.0, 0.8, 0.0, 0.0], 1e-12), "{m:?}");
        assert_eq!(r, attr);
        let (m, _) = scale_to_fit_f(&info("width 35bp"), attr);
        assert!(close(&m, &[0.5, 0.0, 0.0, 0.5, 0.0, 0.0], 1e-12), "{m:?}");
        // a user bbox moves the form by its corner: [1 0 0 1 -0 -0]
        let (m, r) = scale_to_fit_f(&info("bbox 0 0 10 10"), attr);
        assert!(close(&m, &[1.0, 0.0, 0.0, 1.0, 0.0, 0.0], 1e-12), "{m:?}");
        assert_eq!(r, [0.0, 0.0, 10.0, 10.0]);
        let rot = [0.0, 1.0, -1.0, 0.0, 60.0, 0.0];
        assert_eq!(
            crate::pic::dpx_form_bounds([10.0, 10.0, 80.0, 50.0], rot),
            [10.0, 10.0, 60.0, 80.0]
        );
    }

    /// dvipdfmx's own CTM follows its own gsave stack, not literal `q`/`Q`:
    /// pgf's `pdf:bcontent`, `q -1 0 0 -1 0 0 cm q`, `pdf:econtent` (whose
    /// `Q` ends the literal `q`) leaves it as it was, so `@xpos`/`@ypos`
    /// after it are where they were before (TeX Live's PixelArtTikz manual:
    /// xdvipdfmx's `DTLrow.1` is at `[28.22 409]`, ours was at `[-30.74
    /// -273.49]`).
    #[test]
    fn xpos_follows_dvipdfmx_gsaves_not_literal_q() {
        use super::super::doc::{Doc, Named};
        use super::super::page::tests::{page_bytes, special, NoTfm};
        use super::super::page::Builder;
        let mut doc = Doc::new();
        let mut body = special("pdf:obj @before [@xpos @ypos]");
        for s in [
            "pdf:bcontent",
            "pdf:code q -1 0 0 -1 0 0 cm q",
            "pdf:econtent",
            "pdf:bcontent",
            "pdf:code -1 0 0 -1 0 0 cm",
            "pdf:code q",
            "pdf:econtent",
            "pdf:btrans matrix 1 0 0 1 5 7",
            "pdf:code q",
            "pdf:etrans",
            "pdf:obj @after [@xpos @ypos]",
            "pdf:code Q Q Q",
        ] {
            body.extend(special(s));
        }
        Builder::page(&mut doc, &NoTfm, 1000, 1, &page_bytes(&body)).unwrap();
        let get = |n: &[u8]| match doc.named.get(n) {
            Some(Named::Obj(o)) => o.clone(),
            o => panic!("{o:?}"),
        };
        assert_eq!(get(b"after"), get(b"before"));
    }
}
