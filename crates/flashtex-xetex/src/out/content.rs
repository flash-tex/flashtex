//! PDF operators that specials write into the page (`pdf:code`,
//! `pdf:literal`, `pdf:content`), read as a PDF viewer reads them into
//! display-list items: the graphics state (`q`, `Q`, `cm`, line state,
//! colours, constant alpha through `gs`), paths and their painting and
//! clipping, and the shadings, soft masks and tiling patterns it carries
//! (spec §4.8, §4.10, §4.11). What the display list cannot express (other
//! shadings and patterns, inline images, text shown by the operators, other
//! `ExtGState` keys, XObjects not made by the specials) is an UNSUPPORTED
//! item whose operators the PDF writer copies ([`super::doc::Raw`]).

use super::doc::{Col, Named, Raw};
use super::page::{line, Builder, Metrics};
use super::pdfobj::{is_delim, is_white, Dict, Obj, Parser, Writer};
use super::special::scan_specials;
use flashtex_display_list::page::{paint, FillPattern, Item, Path, Seg, StreamKind};
use flashtex_engine::displaylist::fixed::{Fx, Mat};
use std::collections::HashMap;

/// A token of a content stream.
#[derive(Clone, Debug)]
enum Tok {
    Obj(Obj),
    Op(Vec<u8>),
}

fn tokens(s: &[u8]) -> Vec<(usize, usize, Tok)> {
    let mut out = Vec::new();
    let mut p = Parser::new(s);
    loop {
        p.skip_white();
        let st = p.i;
        if st >= s.len() {
            break;
        }
        let c = s[st];
        if c == b'[' || c == b'(' || c == b'<' || c == b'/' || c == b'@' {
            match p.object() {
                Some(o) => out.push((st, p.i, Tok::Obj(o))),
                None => {
                    p.i = st + 1;
                    out.push((st, p.i, Tok::Op(vec![c])));
                }
            }
            continue;
        }
        if c == b']' || c == b'>' || c == b')' || c == b'{' || c == b'}' {
            p.i += 1;
            out.push((st, p.i, Tok::Op(vec![c])));
            continue;
        }
        let mut e = st;
        while e < s.len() && !is_white(s[e]) && !is_delim(s[e]) {
            e += 1;
        }
        let w = &s[st..e];
        p.i = e;
        let t = if super::pdfobj::is_number(w) {
            Tok::Obj(Obj::Num(w.to_vec()))
        } else {
            match w {
                b"true" => Tok::Obj(Obj::Bool(true)),
                b"false" => Tok::Obj(Obj::Bool(false)),
                b"null" => Tok::Obj(Obj::Null),
                _ => Tok::Op(w.to_vec()),
            }
        };
        out.push((st, e, t));
    }
    out
}

fn num(o: &Obj) -> Option<f64> {
    o.as_num()
}

impl<M: Metrics> Builder<'_, M> {
    /// Interpret PDF operators `s` at this point of the stream.
    pub fn literal(&mut self, s: &[u8]) {
        let toks = tokens(s);
        let mut ops: Vec<Obj> = Vec::new();
        let mut ops_start = 0usize;
        let mut i = 0;
        while i < toks.len() {
            let (st, en, t) = &toks[i];
            match t {
                Tok::Obj(o) => {
                    if ops.is_empty() {
                        ops_start = *st;
                    }
                    ops.push(o.clone());
                }
                Tok::Op(op) => {
                    let start = if ops.is_empty() { *st } else { ops_start };
                    // A text object or an inline image runs to its end.
                    if op == b"BT" || op == b"BI" {
                        let end_op: &[u8] = if op == b"BT" { b"ET" } else { b"EI" };
                        let mut j = i + 1;
                        while j < toks.len() && !matches!(&toks[j].2, Tok::Op(o) if o == end_op) {
                            j += 1;
                        }
                        let end = toks.get(j).map_or(s.len(), |t| t.1);
                        let what = if op == b"BT" {
                            // in the rendering mode set before it
                            self.cur().sync_glyph_paint(None, None);
                            "text shown by PDF operators"
                        } else {
                            "an inline image"
                        };
                        self.raw(what, &s[start..end], true);
                        ops.clear();
                        i = j + 1;
                        continue;
                    }
                    self.operator(op, &ops, &s[start..*en]);
                    ops.clear();
                }
            }
            i += 1;
        }
    }

    /// An UNSUPPORTED item for operators `ops` (written as they are).
    fn raw(&mut self, what: &str, ops: &[u8], paints: bool) {
        let ctm = self.cur_ref().gs.ctm.to_f64();
        self.cur().unsupported(
            what.to_string(),
            Some(Raw {
                ops: ops.to_vec(),
                ctm,
                paints,
            }),
        );
    }

    fn operator(&mut self, op: &[u8], a: &[Obj], text: &[u8]) {
        let n = |i: usize| a.get(i).and_then(num);
        let pt = |i: usize| Some((n(i)?, n(i + 1)?));
        match op {
            b"q" => self.cur().save(),
            b"Q" => {
                // PDF readers forget a clip no path operator has ended yet
                self.cur().pending_clip = None;
                self.cur().literal_restore();
            }
            b"cm" => {
                if a.len() == 6 {
                    let m: Option<Vec<Fx>> = a
                        .iter()
                        .map(|o| match o {
                            Obj::Num(t) => Fx::parse(t),
                            _ => None,
                        })
                        .collect();
                    if let Some(m) = m {
                        let m = Mat([m[0], m[1], m[2], m[3], m[4], m[5]]);
                        let s = self.cur();
                        s.gs.ctm = m.then(&s.gs.ctm);
                    }
                }
            }
            b"w" => {
                if let Some(v) = n(0) {
                    self.cur().gs.line_width = v;
                    self.cur().gs.line_set |= line::WIDTH;
                }
            }
            b"J" => {
                if let Some(v) = n(0) {
                    self.cur().gs.cap = v as u8;
                    self.cur().gs.line_set |= line::CAP;
                }
            }
            b"j" => {
                if let Some(v) = n(0) {
                    self.cur().gs.join = v as u8;
                    self.cur().gs.line_set |= line::JOIN;
                }
            }
            b"M" => {
                if let Some(v) = n(0) {
                    self.cur().gs.miter = v;
                    self.cur().gs.line_set |= line::MITER;
                }
            }
            b"d" => {
                if let (Some(Obj::Array(d)), Some(ph)) = (a.first(), n(1)) {
                    let d: Vec<f64> = d.iter().filter_map(num).collect();
                    let s = self.cur();
                    s.gs.dash = d;
                    s.gs.phase = ph;
                    s.gs.line_set |= line::DASH;
                }
            }
            b"m" => {
                if let Some((x, y)) = pt(0) {
                    self.cur().path.push(Seg::Move(x, y));
                }
            }
            b"l" => {
                if let Some((x, y)) = pt(0) {
                    self.cur().path.push(Seg::Line(x, y));
                }
            }
            b"c" => {
                if let (Some((x1, y1)), Some((x2, y2)), Some((x3, y3))) = (pt(0), pt(2), pt(4)) {
                    self.cur().path.push(Seg::Curve(x1, y1, x2, y2, x3, y3));
                }
            }
            b"v" => {
                if let (Some((x2, y2)), Some((x3, y3))) = (pt(0), pt(2)) {
                    let (x1, y1) = current_point(&self.cur_ref().path);
                    self.cur().path.push(Seg::Curve(x1, y1, x2, y2, x3, y3));
                }
            }
            b"y" => {
                if let (Some((x1, y1)), Some((x3, y3))) = (pt(0), pt(2)) {
                    self.cur().path.push(Seg::Curve(x1, y1, x3, y3, x3, y3));
                }
            }
            b"h" => self.cur().path.push(Seg::Close),
            b"re" => {
                if let (Some((x, y)), Some((w, h))) = (pt(0), pt(2)) {
                    self.cur().path.extend(super::page::rect_segs(x, y, w, h));
                }
            }
            b"S" => self.paint(paint::STROKE, false),
            b"s" => self.paint(paint::STROKE, true),
            b"f" | b"F" => self.paint(paint::FILL, false),
            b"f*" => self.paint(paint::FILL_EVEN_ODD, false),
            b"B" => self.paint(paint::FILL | paint::STROKE, false),
            b"B*" => self.paint(paint::FILL_EVEN_ODD | paint::STROKE, false),
            b"b" => self.paint(paint::FILL | paint::STROKE, true),
            b"b*" => self.paint(paint::FILL_EVEN_ODD | paint::STROKE, true),
            b"n" => self.paint(0, false),
            b"W" => self.cur().pending_clip = Some(paint::CLIP),
            b"W*" => self.cur().pending_clip = Some(paint::CLIP_EVEN_ODD),
            b"g" | b"G" | b"rg" | b"RG" | b"k" | b"K" => {
                let v: Option<Vec<f64>> = a.iter().map(num).collect();
                let want = match op {
                    b"g" | b"G" => 1,
                    b"rg" | b"RG" => 3,
                    _ => 4,
                };
                if let Some(v) = v.filter(|v| v.len() == want) {
                    let c = Col(v);
                    if op[0].is_ascii_lowercase() {
                        self.set_literal_colors(Some(c), None);
                    } else {
                        self.set_literal_colors(None, Some(c));
                    }
                }
            }
            b"cs" | b"CS" => {
                let fill = op == b"cs";
                let device = matches!(
                    a.first().and_then(Obj::as_name),
                    Some(b"DeviceGray" | b"DeviceRGB" | b"DeviceCMYK")
                );
                if device {
                    let c = match a.first().and_then(Obj::as_name) {
                        Some(b"DeviceGray") => Col(vec![0.0]),
                        Some(b"DeviceRGB") => Col(vec![0.0; 3]),
                        _ => Col(vec![0.0, 0.0, 0.0, 1.0]),
                    };
                    if fill {
                        self.set_literal_colors(Some(c), None);
                    } else {
                        self.set_literal_colors(None, Some(c));
                    }
                } else if let Some(n) = fill.then(|| self.pattern_space(a.first())).flatten() {
                    // (its pattern, which `scn` names, makes the item)
                    let gs = &mut self.cur().gs;
                    gs.odd_fill = true;
                    gs.told_fill = Col(Vec::new());
                    gs.pattern = false;
                    gs.pattern_space = Some(n);
                    gs.pattern_cs = text.to_vec();
                } else {
                    let s = self.cur();
                    if fill {
                        s.gs.odd_fill = true;
                        s.gs.pattern_space = None;
                        s.gs.pattern = false;
                        // the reader no longer knows the colour: the next one set is
                        // told again
                        s.gs.told_fill = Col(Vec::new());
                    } else {
                        s.gs.odd_stroke = true;
                        s.gs.told_stroke = Col(Vec::new());
                    }
                    self.raw("a colour space other than the Device spaces", text, false);
                }
            }
            b"sc" | b"scn" | b"SC" | b"SCN" => {
                let fill = op[0] == b's';
                let odd = if fill {
                    self.cur_ref().gs.odd_fill
                } else {
                    self.cur_ref().gs.odd_stroke
                };
                let v: Option<Vec<f64>> = a.iter().map(num).collect();
                match v {
                    Some(v) if !odd && matches!(v.len(), 1 | 3 | 4) => {
                        let c = Col(v);
                        if fill {
                            self.set_literal_colors(Some(c), None);
                        } else {
                            self.set_literal_colors(None, Some(c));
                        }
                    }
                    None if fill && self.fill_pattern(a, text) => {}
                    _ => {
                        self.pattern_cs_as_is(fill);
                        let s = self.cur();
                        if fill {
                            s.gs.odd_fill = true;
                            s.gs.pattern = false;
                            // the reader no longer knows the colour: the next one set is
                            // told again
                            s.gs.told_fill = Col(Vec::new());
                        } else {
                            s.gs.odd_stroke = true;
                            s.gs.told_stroke = Col(Vec::new());
                        }
                        self.raw("a pattern or separation colour", text, false);
                    }
                }
            }
            b"gs" => self.ext_gstate(a.first(), text),
            b"Do" => {
                let name = a.first().and_then(Obj::as_name).map(<[u8]>::to_vec);
                self.raw(
                    &format!(
                        "XObject {} drawn by PDF operators",
                        name.map(|n| String::from_utf8_lossy(&n).into_owned())
                            .unwrap_or_default()
                    ),
                    text,
                    true,
                );
            }
            b"sh" => match self.carried_shading(a.last()) {
                Some(dict) => {
                    // The PDF paints the clip with the shading, in the space
                    // of the CTM; the reader draws the dictionary itself
                    // (spec §4.8), as from pdfTeX's `sh`.
                    // It paints under the fill alpha (`ca`), told first.
                    let ctm = self.cur_ref().gs.ctm.to_f64();
                    let s = self.cur();
                    s.sync_alpha(false);
                    let matrix = s.matrix(ctm);
                    let at = s.dl.items.len();
                    s.sup.item_ops.insert(
                        at,
                        Raw {
                            ops: text.to_vec(),
                            ctm,
                            paints: true,
                        },
                    );
                    s.push(Item::Shading { matrix, dict });
                }
                None => self.raw("a shading (sh)", text, true),
            },
            // Optional content (ocgx2, ocg-p, animate's layers): whether it
            // shows depends on the catalog's /OCProperties, which the
            // display list does not carry (as in the pdfTeX engine's
            // `displaylist::interp`).
            b"BDC" if matches!(a.first().and_then(Obj::as_name), Some(b"OC")) => {
                let what = "optional content (BDC /OC)".to_string();
                self.cur().unsupported(what, None);
            }
            b"BMC" | b"BDC" | b"EMC" | b"MP" | b"DP" | b"ri" | b"i" | b"d0" | b"d1" | b"BX"
            | b"EX" => {}
            b"Tr" => {
                if let Some(v) = n(0) {
                    self.cur().gs.tr = v as u8;
                }
            }
            b"Tc" | b"Tw" | b"Tz" | b"TL" | b"Tf" | b"Ts" => {
                // text state outside a text object: kept for later text
                self.raw("text state set by PDF operators", text, false);
            }
            _ => {
                let what = format!("PDF operator `{}'", String::from_utf8_lossy(op));
                self.raw(&what, text, true);
            }
        }
    }

    /// The components of the base of `name`, a pattern space the display
    /// list carries (spec §4.11): `/Pattern` (0), or one of the stream's
    /// `/ColorSpace` resources (pgf's `/pgfprgb`: `[/Pattern /DeviceRGB]`).
    fn pattern_space(&mut self, name: Option<&Obj>) -> Option<u8> {
        let name = name?.as_name()?;
        if name == b"Pattern" {
            return Some(0);
        }
        let space = self.resource(b"ColorSpace", name)?;
        let space = Obj::Dict(Dict(vec![(b"S".to_vec(), self.direct(&space, 0)?)]));
        flashtex_engine::displaylist::carried_pattern_space(&written(&space), b"S")
    }

    /// `c1 ... cn /P scn` in a pattern space, when the display list carries
    /// the pattern: a FILL_PATTERN item (spec §4.11), written as the
    /// operators are. False for any other colour or pattern.
    fn fill_pattern(&mut self, a: &[Obj], text: &[u8]) -> bool {
        let Some(n) = self.cur_ref().gs.pattern_space else {
            return false;
        };
        let Some((Obj::Name(name), nums)) = a.split_last() else {
            return false;
        };
        let color: Vec<f64> = nums.iter().filter_map(num).collect();
        if color.len() != n as usize || nums.len() != color.len() {
            return false;
        }
        let Some((dict, content)) = self.carried_pattern(name) else {
            return false;
        };
        let s = self.cur();
        s.gs.odd_fill = true;
        s.gs.told_fill = Col(Vec::new());
        s.gs.pattern = true;
        let mut ops = std::mem::take(&mut s.gs.pattern_cs);
        if !ops.is_empty() {
            ops.push(b' ');
        }
        ops.extend_from_slice(text);
        let ctm = s.gs.ctm.to_f64();
        let at = s.dl.items.len();
        let ops = Raw {
            ops,
            ctm,
            paints: false,
        };
        s.sup.item_ops.insert(at, ops);
        s.push(Item::FillPattern(Box::new(FillPattern {
            dict,
            content,
            color,
        })));
        true
    }

    /// The dictionary and cell of pattern `/name` of the stream's resources
    /// (pgf's `pdf:stream @pgfpatternobject...`, or a pattern of a mesh
    /// shading: pgfplots' `shader=interp`), when the display list carries it. A pattern's `/Matrix` maps it to the space the stream's
    /// content is written in; a form's is about dvipdfmx's reference point,
    /// where the display list's is about the form's origin.
    fn carried_pattern(&mut self, name: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
        let found = self.resource(b"Pattern", name)?;
        let doc = &*self.doc;
        let stream = |o: &Obj| match o {
            Obj::Named(n) => match doc.named.get(n.as_slice()) {
                Some(Named::Stream(d, data)) => Some((d.clone(), data)),
                _ => None,
            },
            _ => None,
        };
        let (d, cell, mesh) = match found {
            Obj::Dict(mut d) => {
                let (mut s, data) = stream(&d.remove(b"Shading")?)?;
                s.remove(b"Length");
                (d, data, Some(self.direct(&Obj::Dict(s), 0)?))
            }
            o => {
                let (d, data) = stream(&o)?;
                (d, data, None)
            }
        };
        let Obj::Dict(mut d) = self.direct(&Obj::Dict(d), 0)? else {
            return None;
        };
        if self.cur_ref().dl.kind == StreamKind::Form && self.mag == 1000 {
            let (x, y) = self.cur_ref().form_ref;
            let mut m = match d.get(b"Matrix") {
                None => vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                Some(Obj::Array(a)) => a.iter().filter_map(num).collect(),
                Some(_) => return None,
            };
            if m.len() != 6 {
                return None;
            }
            m[4] -= x;
            m[5] -= y;
            let mut text = Vec::new();
            push_matrix(&mut text, &[m[0], m[1], m[2], m[3], m[4], m[5]]);
            let nums = text.split(|&c| c == b' ').map(|t| Obj::Num(t.to_vec()));
            d.set(b"Matrix", Obj::Array(nums.collect()));
        }
        fn inside(dict: &[u8]) -> Option<&[u8]> {
            dict.strip_prefix(b"<<")?.strip_suffix(b">>")
        }
        if let Some(mesh) = mesh {
            d.set(b"Shading", Obj::Ref(1, 0)); // (which one: `mesh`)
            return flashtex_engine::displaylist::carried_shading_pattern(
                &written(&Obj::Dict(d)),
                inside(&written(&mesh))?,
                cell,
            );
        }
        let dict = written(&Obj::Dict(d));
        flashtex_engine::displaylist::carried_tiling_pattern(inside(&dict)?)
            .then(|| (dict.clone(), cell.clone()))
    }

    /// A pattern space's `cs` no item has yet, written as it is before
    /// operators the display list cannot express.
    fn pattern_cs_as_is(&mut self, fill: bool) {
        if fill && !self.cur_ref().gs.pattern_cs.is_empty() {
            let cs = std::mem::take(&mut self.cur().gs.pattern_cs);
            self.raw("a pattern or separation colour", &cs, false);
        }
    }

    /// Paint the current path (`bits`: fill/stroke), closing it first for
    /// `close`, and clip with it when a `W`/`W*` came before.
    fn paint(&mut self, bits: u8, close: bool) {
        let s = self.cur();
        let mut segs = std::mem::take(&mut s.path);
        if close {
            segs.push(Seg::Close);
        }
        let clip = s.pending_clip.take();
        if segs.is_empty() {
            return;
        }
        let fill = bits & (paint::FILL | paint::FILL_EVEN_ODD) != 0;
        self.pattern_cs_as_is(fill);
        let s = self.cur();
        let odd = (fill && s.gs.odd_fill && !s.gs.pattern)
            || (bits & paint::STROKE != 0 && s.gs.odd_stroke);
        let m = s.matrix(s.gs.ctm.to_f64());
        if bits != 0 {
            if fill && s.gs.pattern {
                s.sync_alpha(false);
            } else if fill {
                s.sync_fill(None, None);
            }
            if bits & paint::STROKE != 0 {
                s.sup.line_reads |= line::ALL & !s.gs.line_set;
                s.sync_stroke();
            }
            if odd {
                // painted with a colour the display list cannot express:
                // the reader is told so where it is drawn
                s.dl.flags |= flashtex_display_list::page::flags::INCOMPLETE;
                s.dl.unsupported
                    .push("a path painted with a pattern or separation colour".into());
                s.sup.raw.push(None);
                let k = s.dl.unsupported.len() as u32 - 1;
                s.push(Item::Unsupported(k));
            }
            let stroke = (bits & paint::STROKE != 0).then(|| s.gs.stroke_params());
            s.dl.paths.push(Path {
                paint: bits,
                matrix: m,
                stroke,
                segs: segs.clone(),
            });
            let k = s.dl.paths.len() as u32 - 1;
            s.push(Item::Path(k));
        }
        if let Some(c) = clip {
            s.dl.paths.push(Path {
                paint: c,
                matrix: m,
                stroke: None,
                segs,
            });
            let k = s.dl.paths.len() as u32 - 1;
            s.push(Item::Clip(k));
        }
    }

    /// Shading `/name` of the stream's resources as the display list
    /// carries it ([`flashtex_engine::displaylist::carried_shading`]), its
    /// `@name` references put in place; `None` for one it does not carry.
    fn carried_shading(&self, name: Option<&Obj>) -> Option<Vec<u8>> {
        let name = name?.as_name()?;
        let res = &self.cur_ref().sup.resources;
        let shadings = self.doc.deref(res.get(b"Shading")?);
        let sh = self.doc.deref(shadings.as_dict()?.get(name)?);
        let sh = self.direct(sh, 0)?;
        // (as the inside of a resources dictionary)
        let mut text = b"/Shading <</S ".to_vec();
        text.extend(written(&sh));
        text.extend_from_slice(b">>");
        flashtex_engine::displaylist::carried_shading(&text, b"S")
    }

    /// `o` with every `@name` reference replaced by the object it names;
    /// `None` when something stays indirect (an `n g R`, a stream).
    fn direct(&self, o: &Obj, depth: usize) -> Option<Obj> {
        if depth > 16 {
            return None;
        }
        Some(match self.doc.deref(o) {
            Obj::Named(_) | Obj::Ref(..) => return None,
            Obj::Array(a) => Obj::Array(
                a.iter()
                    .map(|e| self.direct(e, depth + 1))
                    .collect::<Option<_>>()?,
            ),
            Obj::Dict(d) => {
                let mut out = d.clone();
                for (_, v) in out.0.iter_mut() {
                    *v = self.direct(v, depth + 1)?;
                }
                Obj::Dict(out)
            }
            x => x.clone(),
        })
    }

    /// The resources the current stream is still to get: a `pdf:put
    /// @resources` holds for the whole stream, and pgf gives a transparency
    /// group its resources just before `pdf:exobj`. Read once for each
    /// stream that needs it, up to the stream's end.
    fn later_resources(&mut self) -> Vec<Dict> {
        if let Some(l) = &self.cur_ref().later_resources {
            return l.clone();
        }
        let mut found = Vec::new();
        let mut inner = 0;
        for s in scan_specials(self.bytes.get(self.next..).unwrap_or_default()) {
            let Some(r) = s.trim_ascii_start().strip_prefix(b"pdf:") else {
                continue;
            };
            let mut p = Parser::new(r);
            match p.word() {
                Some(b"bxobj" | b"beginxobj" | b"bform") => inner += 1,
                Some(b"exobj" | b"endxobj" | b"eform") if inner == 0 => break,
                Some(b"exobj" | b"endxobj" | b"eform") => inner -= 1,
                Some(b"put") if inner == 0 => {
                    if p.object() != Some(Obj::Named(b"resources".to_vec())) {
                        continue;
                    }
                    if let Some(Obj::Dict(d)) = p.object() {
                        found.push(d);
                    }
                }
                _ => {}
            }
        }
        self.cur().later_resources = Some(found.clone());
        found
    }

    /// Resource `/name` of the stream's `kind` (`ExtGState`, `Pattern`):
    /// what it is now, else what the stream or the named dictionary it is
    /// in gets later on the page. A reference to anything but an object
    /// (a stream) stays one.
    fn resource(&mut self, kind: &[u8], name: &[u8]) -> Option<Obj> {
        let entry = |this: &Self, o: &Obj| {
            let e = this.doc.deref(o).as_dict()?.get(name)?;
            Some(this.doc.deref(e).clone())
        };
        let now = self.cur_ref().sup.resources.get(kind).cloned();
        if let Some(d) = now.as_ref().and_then(|o| entry(self, o)) {
            return Some(d);
        }
        let later = self.later_resources();
        let later = later.iter().filter_map(|r| r.get(kind));
        if let Some(d) = later.clone().find_map(|o| entry(self, o)) {
            return Some(d);
        }
        self.read_later_puts();
        let puts = self.later_puts.as_ref()?;
        now.iter().chain(later).find_map(|o| match o {
            Obj::Named(n) if !self.doc.closed.contains(n) => {
                self.doc.named_dict(n)?;
                Some(self.doc.deref(puts.get(n)?.get(name)?).clone())
            }
            _ => None,
        })
    }

    /// What the rest of the page puts in the dictionaries made with
    /// `pdf:obj @name`. Such a dictionary is one object of the PDF, so an
    /// entry holds wherever the name is used: pgf fills `@pgfextgs` after
    /// the transparency groups that use it. Read once for a page that
    /// needs it.
    fn read_later_puts(&mut self) {
        if self.later_puts.is_some() {
            return;
        }
        let mut puts: HashMap<Vec<u8>, Dict> = HashMap::new();
        for s in scan_specials(self.bytes.get(self.next..).unwrap_or_default()) {
            let Some(r) = s.trim_ascii_start().strip_prefix(b"pdf:") else {
                continue;
            };
            let mut p = Parser::new(r);
            if p.word() != Some(b"put") {
                continue;
            }
            if let (Some(Obj::Named(n)), Some(Obj::Dict(d))) = (p.object(), p.object()) {
                puts.entry(n).or_default().merge(&d);
            }
        }
        self.later_puts = Some(puts);
    }

    /// `/name gs`: the constant alphas and line width of the ExtGState in
    /// the stream's resources; any other key cannot be expressed.
    fn ext_gstate(&mut self, name: Option<&Obj>, text: &[u8]) {
        let Some(name) = name.and_then(Obj::as_name) else {
            return;
        };
        let d = self.resource(b"ExtGState", name);
        if d.is_none() {
            // A name the page never gets does nothing in the PDF (the
            // page's bytes have the `gs`); a dictionary given by name may
            // still get it on a later page.
            let by_name = |r: &Dict| matches!(r.get(b"ExtGState"), Some(Obj::Named(_)));
            let copied = self.cur_ref().dl.kind == StreamKind::Page
                && self.mag == 1000
                && self.dpx_buf.is_some();
            let now = by_name(&self.cur_ref().sup.resources);
            if copied && !now && !self.later_resources().iter().any(by_name) {
                return;
            }
        }
        let Some(Obj::Dict(d)) = d else {
            self.raw(
                &format!("ExtGState /{} not found", String::from_utf8_lossy(name)),
                text,
                false,
            );
            return;
        };
        let mut mask = None;
        // A form starts with the alphas where it is drawn (spec §4.9): one it
        // sets is told, even 1 (NaN: the reader's is not known).
        let in_form = self.cur_ref().dl.kind == StreamKind::Form;
        let mut other = false;
        for (k, v) in &d.0 {
            let v = self.doc.deref(v).clone();
            match k.as_slice() {
                b"ca" => {
                    if let Some(a) = v.as_num() {
                        let s = self.cur();
                        s.gs.fill_alpha = a;
                        if in_form {
                            s.gs.told_fill_alpha = f64::NAN;
                        }
                    }
                }
                b"CA" => {
                    if let Some(a) = v.as_num() {
                        let s = self.cur();
                        s.gs.stroke_alpha = a;
                        if in_form {
                            s.gs.told_stroke_alpha = f64::NAN;
                        }
                    }
                }
                b"LW" => {
                    if let Some(w) = v.as_num() {
                        self.cur().gs.line_width = w;
                        self.cur().gs.line_set |= line::WIDTH;
                    }
                }
                b"Type" => {}
                b"AIS" if v == Obj::Bool(false) => {}
                b"BM" if matches!(v.as_name(), Some(b"Normal" | b"Compatible")) => {}
                // (a reader's mask is a clip: it cannot widen one in effect,
                // which a form may have from where it is drawn)
                b"SMask" if !self.cur_ref().gs.soft_mask => {
                    if v.as_name() != Some(b"None") {
                        mask = Some(self.luminosity_form(&v));
                        self.cur().gs.soft_mask = true;
                    } else if in_form {
                        other = true;
                    }
                }
                _ => other = true,
            }
        }
        // The PDF writer copies the `gs` of a mask or of a key it cannot
        // express, and the alphas in it: the next paint tells them again.
        if (mask.is_some() || other) && (d.get(b"ca").is_some() || d.get(b"CA").is_some()) {
            let s = self.cur();
            s.gs.told_fill_alpha = f64::NAN;
            s.gs.told_stroke_alpha = f64::NAN;
        }
        // (an entry that sets something else too is copied whole)
        let mask = match mask {
            Some(Some(form)) if !other => Some(form),
            m => {
                other |= m.is_some();
                None
            }
        };
        if let Some(form) = mask {
            let ctm = self.cur_ref().gs.ctm.to_f64();
            let s = self.cur();
            let matrix = s.matrix(ctm);
            s.use_form(form);
            let at = s.dl.items.len();
            let ops = Raw {
                ops: self.mask_ops(text),
                ctm,
                paints: false,
            };
            let s = self.cur();
            s.sup.item_ops.insert(at, ops);
            s.push(Item::SoftMask { form, matrix });
        }
        if other {
            let smask = d
                .get(b"SMask")
                .is_some_and(|v| self.doc.deref(v).as_name() != Some(b"None"));
            let ops = if smask {
                self.mask_ops(text)
            } else {
                text.to_vec()
            };
            self.raw(
                &format!(
                    "ExtGState /{} beyond constant alpha",
                    String::from_utf8_lossy(name)
                ),
                &ops,
                false,
            );
        }
    }

    /// The form a luminosity soft mask draws (spec §4.10): `v`, an
    /// ExtGState's `/SMask`, is `<< /S /Luminosity /G @form >>`, and the
    /// form is made. Any other key (`/BC`, `/TR`) is not carried.
    fn luminosity_form(&self, v: &Obj) -> Option<u32> {
        let d = v.as_dict()?;
        let known = |k: &[u8]| matches!(k, b"Type" | b"S" | b"G");
        if !d.0.iter().all(|(k, _)| known(k)) {
            return None;
        }
        if self.doc.deref(d.get(b"S")?).as_name() != Some(b"Luminosity") {
            return None;
        }
        let Obj::Named(g) = d.get(b"G")? else {
            return None;
        };
        // (its text would start in the page's text render mode)
        let gs = &self.cur_ref().gs;
        if gs.told_tr != 0 || gs.told_line.is_some() {
            return None;
        }
        match self.doc.named.get(g.as_slice())? {
            Named::Form(id) if !self.doc.is_reserved(*id) => Some(*id),
            _ => None,
        }
    }

    /// `text`, a `gs` that sets a soft mask, as the PDF writer writes it. A
    /// soft mask's coordinates are those of the CTM in effect when `gs`
    /// sets it (PDF 32000 11.6.5.2): in xdvipdfmx's stream that is the CTM
    /// the specials built (pgf's shadows: `cm /pgfsmaskN gs`). The writer
    /// keeps the CTM in its own state and writes a state-only `gs` at the
    /// stream's own, so the mask is set under the CTM and the stream's put
    /// back after it.
    fn mask_ops(&self, text: &[u8]) -> Vec<u8> {
        let ctm = self.cur_ref().gs.ctm;
        let inv = (ctm != Mat::IDENTITY).then(|| invert(&ctm.to_f64()));
        let Some(inv) = inv.flatten() else {
            return text.to_vec();
        };
        let mut o = Vec::new();
        push_matrix(&mut o, &ctm.to_f64());
        o.extend_from_slice(b" cm ");
        o.extend_from_slice(text);
        o.push(b' ');
        push_matrix(&mut o, &inv);
        o.extend_from_slice(b" cm");
        o
    }
}

/// `o`, which has no references ([`Builder::direct`]), as PDF text.
fn written(o: &Obj) -> Vec<u8> {
    let mut text = Vec::new();
    Writer {
        named: &mut |_| None,
    }
    .write(o, &mut text);
    text
}

/// The inverse of the affine matrix `m` (`a b c d e f`), if it has one.
fn invert(m: &[f64; 6]) -> Option<[f64; 6]> {
    let [a, b, c, d, e, f] = *m;
    let det = a * d - b * c;
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let (ia, ib, ic, id) = (d / det, -b / det, -c / det, a / det);
    Some([ia, ib, ic, id, -(e * ia + f * ic), -(e * ib + f * id)])
}

/// `a b c d e f` as the PDF writer writes a matrix (8 decimals for the
/// linear part, 6 for the translation).
fn push_matrix(out: &mut Vec<u8>, m: &[f64; 6]) {
    for (i, v) in m.iter().enumerate() {
        if i > 0 {
            out.push(b' ');
        }
        super::num::push_num(out, *v, if i < 4 { 8 } else { 6 });
    }
}

fn current_point(path: &[Seg]) -> (f64, f64) {
    let mut start = (0.0, 0.0);
    let mut cur = (0.0, 0.0);
    for s in path {
        match *s {
            Seg::Move(x, y) => {
                start = (x, y);
                cur = (x, y);
            }
            Seg::Line(x, y) => cur = (x, y),
            Seg::Curve(_, _, _, _, x, y) => cur = (x, y),
            Seg::Close => cur = start,
        }
    }
    cur
}

#[cfg(test)]
mod tests {
    use super::super::doc::Doc;
    use super::super::page::tests::{page_bytes, special, NoTfm};
    use super::super::page::Builder;
    use super::super::pdf::{geometry, place};
    use super::push_matrix;
    use flashtex_display_list::page::{flags, paint, Item};

    #[test]
    fn tikz_like_paths_colours_and_alpha() {
        let mut doc = Doc::new();
        let mut body = Vec::new();
        for s in [
            "pdf:obj @pgfextgs <<>>",
            "pdf:put @resources << /ExtGState @pgfextgs >>",
            "pdf:put @pgfextgs << /pgf@ca0.5 << /ca 0.5 >> >>",
            "pdf:bcontent",
            "pdf:code q 0.3985 w",
            "color push rgb 1 0 0",
            "pdf:code 0.0 0.0 m 84.36938 28.12314 l S",
            "pdf:code /pgf@ca0.5 gs 0 0 10 10 re f",
            "color pop",
            "pdf:code Q",
            "pdf:econtent",
            "pdf:code /Sh sh",
        ] {
            body.extend(special(s));
        }
        let built = Builder::page(&mut doc, &NoTfm, 1000, 1, &page_bytes(&body)).unwrap();
        let paths = &built.dl.paths;
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0].paint, paint::STROKE);
        assert_eq!(paths[0].stroke.as_ref().unwrap().width, 0.3985);
        assert_eq!(paths[1].paint, paint::FILL);
        let m = built.dl.matrix(paths[0].matrix);
        assert_eq!(m, [1.0, 0.0, 0.0, 1.0, 72.0, 720.0]);
        assert!(built.dl.items.contains(&Item::FillAlpha(0.5)));
        assert!(built
            .dl
            .items
            .iter()
            .any(|i| matches!(i, Item::StrokeColor(c) if c.0 == vec![1.0, 0.0, 0.0])));
        assert_eq!(built.dl.unsupported, vec!["a shading (sh)".to_string()]);
        assert_eq!(built.sup.raw[0].as_ref().unwrap().ops, b"/Sh sh");
    }

    /// ocgx2's layers: a hidden one must not show in the preview as if it
    /// were visible. Other marked content is drawn as before.
    #[test]
    fn optional_content_is_unsupported() {
        let build = |ops: &str| {
            let page = page_bytes(&special(ops));
            Builder::page(&mut Doc::new(), &NoTfm, 1000, 1, &page).unwrap()
        };
        let layer = build("pdf:literal direct /OC /oc1 BDC 0 0 9 9 re f EMC");
        assert_eq!(layer.dl.unsupported, ["optional content (BDC /OC)"]);
        let tagged = build("pdf:literal direct /P <</MCID 0>> BDC 0 0 9 9 re f EMC");
        assert!(tagged.dl.unsupported.is_empty());
    }

    /// A `W` and a `Q` with no path operator between them clip nothing, as in
    /// Poppler and Preview (MetaPost clips an empty picture so). The rest of
    /// the page was clipped.
    #[test]
    fn an_unfinished_clip_ends_with_its_state() {
        let clips = |ops: &str| {
            let page = page_bytes(&special(ops));
            let page = Builder::page(&mut Doc::new(), &NoTfm, 1000, 1, &page).unwrap();
            let is_clip = |i: &&Item| matches!(i, Item::Clip(_));
            page.dl.items.iter().filter(is_clip).count()
        };
        assert_eq!(clips("pdf:code q 0 0 9 9 re W Q n 0 0 99 99 re f"), 0);
        assert_eq!(clips("pdf:code q 0 0 9 9 re W n 0 0 99 99 re f Q"), 1);
    }

    /// `pdf:put @resources` holds for the whole stream: pgf's `transparency
    /// group` gets its resources after its content. A name the page never
    /// gets does nothing, as in a PDF viewer; one a dictionary given by
    /// name may still get is not expressed.
    #[test]
    fn a_gstate_given_after_its_use_is_found() {
        let build = |specials: &[&str]| {
            let mut doc = Doc::new();
            let body: Vec<u8> = specials.iter().flat_map(|s| special(s)).collect();
            let page = Builder::page(&mut doc, &NoTfm, 1000, 1, &page_bytes(&body)).unwrap();
            (doc, page)
        };
        // each stream has a `/half` of its own, given at its end
        let (doc, page) = build(&[
            "pdf:obj @gs << /half << /ca 0.5 >> >>",
            "pdf:bxobj @outer width 10pt height 10pt",
            "pdf:code q /half gs 0 0 5 5 re f Q",
            "pdf:bxobj @inner width 10pt height 10pt",
            "pdf:code q /half gs 0 0 5 5 re f Q",
            "pdf:put @resources << /ExtGState << /half << /ca 0.25 >> >> >>",
            "pdf:exobj",
            "pdf:code q /half gs 0 0 5 5 re f Q",
            "pdf:put @resources << /ExtGState @gs >>",
            "pdf:exobj",
            "pdf:code q /half gs 0 0 5 5 re f Q",
            "pdf:put @resources << /ExtGState << /half << /ca 0.75 >> >> >>",
        ]);
        let alphas = |b: &super::super::doc::Built| -> Vec<f64> {
            assert_eq!(b.dl.unsupported, Vec::<String>::new());
            let of = |i: &Item| match i {
                Item::FillAlpha(a) => Some(*a),
                _ => None,
            };
            b.dl.items.iter().filter_map(of).collect()
        };
        let mut forms: Vec<_> = doc.forms.iter().map(|f| alphas(f)).collect();
        forms.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(forms, [vec![0.25], vec![0.5, 0.5]]);
        assert_eq!(alphas(&page), [0.75]);

        // a dictionary given by name gets its entries after the streams
        // that use it, as pgf's `@pgfextgs` does
        let (doc, page) = build(&[
            "pdf:obj @gs <<>>",
            "pdf:bxobj @outer width 10pt height 10pt",
            "pdf:bxobj @inner width 10pt height 10pt",
            "pdf:code q /half gs 0 0 5 5 re f Q",
            "pdf:put @resources << /ExtGState @gs >>",
            "pdf:exobj",
            "pdf:code q /third gs 0 0 5 5 re f Q",
            "pdf:put @resources << /ExtGState @gs >>",
            "pdf:exobj",
            "pdf:put @other << /third << /ca 0.1 >> >>",
            "pdf:put @gs << /half << /ca 0.5 >> >>",
            "pdf:put @gs << /third << /ca 0.3 >> >>",
        ]);
        let mut forms: Vec<_> = doc.forms.iter().map(|f| alphas(f)).collect();
        forms.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(forms, [[0.3], [0.5]]);
        assert_eq!(alphas(&page), Vec::<f64>::new());

        let (_, page) = build(&["pdf:code /half gs 0 0 5 5 re f"]);
        assert_eq!(page.dl.unsupported, Vec::<String>::new());
        assert!(!page
            .dl
            .items
            .iter()
            .any(|i| matches!(i, Item::FillAlpha(_))));

        let (_, page) = build(&[
            "pdf:obj @gs <<>>",
            "pdf:put @resources << /ExtGState @gs >>",
            "pdf:code /half gs 0 0 5 5 re f",
        ]);
        assert_eq!(page.dl.unsupported, ["ExtGState /half not found"]);
    }

    /// A form made only of specials is previewed where the PDF draws it:
    /// about its reference point, in numbers of three decimals.
    #[test]
    fn a_form_of_specials_is_drawn_where_the_pdf_draws_it() {
        let mut doc = Doc::new();
        // (100000 sp: 1.52017... bp)
        let right = [146, 0, 1, 0x86, 0xA0];
        let mut body = right.to_vec();
        body.extend(special("pdf:bxobj @f width 10pt height 10pt"));
        body.extend(right);
        for s in [
            "pdf:bcontent",
            "pdf:code 0 0 5 5 re f",
            "pdf:econtent",
            "pdf:exobj",
        ] {
            body.extend(special(s));
        }
        Builder::page(&mut doc, &NoTfm, 1000, 1, &page_bytes(&body)).unwrap();
        let form = &doc.forms[0];
        assert!(form.sup.dpx_form.is_some());
        let x = |p: &flashtex_display_list::page::Page| p.matrix(p.paths[0].matrix)[4];
        assert!((x(&form.dl) - 1.520178).abs() < 1e-6);
        let mut placed = form.dl.clone();
        place(&mut placed, &geometry(&doc, form));
        assert_eq!(x(&placed), 1.52);
    }

    /// A form is drawn under the alphas in effect (spec §4.9): one it sets
    /// is told, even 1; pgf's `transparency group` is a GROUP.
    #[test]
    fn a_form_takes_the_alphas_where_it_is_drawn() {
        let mut doc = Doc::new();
        let mut body = Vec::new();
        for s in [
            "pdf:obj @gs << /half << /ca 0.5 >> /one << /ca 1 >> >>",
            "pdf:put @resources << /ExtGState @gs >>",
            "pdf:bxobj @f width 10pt height 10pt",
            "pdf:put @resources << /ExtGState @gs >>",
            "pdf:code 0 0 1 1 re f /one gs 0 0 5 5 re f",
            "pdf:exobj",
            "pdf:bxobj @g width 10pt height 10pt",
            "pdf:code 0 0 5 5 re f",
            "pdf:exobj <</Group << /S /Transparency /I false /K false>> >>",
            "pdf:code q /half gs 0 0 5 5 re f",
            "pdf:uxobj @f",
            "pdf:uxobj @g",
            "pdf:code Q",
        ] {
            body.extend(special(s));
        }
        let built = Builder::page(&mut doc, &NoTfm, 1000, 1, &page_bytes(&body)).unwrap();
        assert_eq!(built.dl.unsupported, Vec::<String>::new());
        assert_eq!(doc.forms.len(), 2);
        let alphas = |f: &super::super::doc::Built| -> Vec<Item> {
            let items = f.dl.items.iter();
            items
                .filter(|i| matches!(i, Item::FillAlpha(_) | Item::Path(_)))
                .cloned()
                .collect()
        };
        assert_eq!(
            alphas(&doc.forms[0]),
            [Item::Path(0), Item::FillAlpha(1.0), Item::Path(1)]
        );
        let group = |k: usize| doc.forms[k].dl.flags & flags::GROUP != 0;
        assert!(!group(0) && group(1));
    }

    /// The page of specials `list` at magnification `mag`.
    fn page_of(doc: &mut Doc, mag: i32, list: &[&str]) -> super::super::doc::Built {
        let body: Vec<u8> = list.iter().flat_map(|s| special(s)).collect();
        Builder::page(doc, &NoTfm, mag, 1, &page_bytes(&body)).unwrap()
    }

    /// A form drawn in a changed line state is what the display list draws
    /// unless it, or a form it draws, strokes in a part of it before
    /// setting that part.
    #[test]
    fn a_form_needs_the_line_state_it_strokes_in() {
        for (form, inherits) in [
            ("pdf:code 0 0 5 5 re f", false),
            ("pdf:code 1 w 0 0 m 5 5 l S", false),
            ("pdf:code q 1 w Q 0 0 m 5 5 l S", true),
            ("pdf:code 1 J 0 0 m 5 5 l S", true),
        ] {
            let mut doc = Doc::new();
            let built = page_of(
                &mut doc,
                1000,
                &[
                    "pdf:bxobj @f width 10pt height 10pt",
                    form,
                    "pdf:exobj",
                    "pdf:bxobj @g width 10pt height 10pt",
                    "pdf:uxobj @f",
                    "pdf:exobj",
                    "pdf:uxobj @g",
                    "pdf:code 3 w",
                    "pdf:uxobj @g",
                ],
            );
            assert_eq!(built.dl.unsupported.len(), inherits as usize, "{form}");
            // drawn before it is made, as a shading in a background put in
            // at shipout is
            let mut doc = Doc::new();
            let built = page_of(
                &mut doc,
                1000,
                &[
                    "pdf:code 3 w",
                    "pdf:uxobj @g",
                    "pdf:bxobj @f width 10pt height 10pt",
                    form,
                    "pdf:exobj",
                    "pdf:bxobj @g width 10pt height 10pt",
                    "pdf:uxobj @f",
                    "pdf:exobj",
                ],
            );
            assert!(built.dl.unsupported.is_empty());
            let told: usize = doc.forms.iter().map(|f| f.dl.unsupported.len()).sum();
            assert_eq!(told, inherits as usize, "{form}");
        }
    }

    /// A spot colour has no place in the display list: the page is drawn
    /// from the PDF, on the page after too while the colour lasts.
    #[test]
    fn a_spot_colour_is_not_drawn_as_another() {
        let mut doc = Doc::new();
        let mut incomplete =
            |list: &[&str]| page_of(&mut doc, 1000, list).dl.flags & flags::INCOMPLETE != 0;
        assert!(incomplete(&["background spot Blue 1.0"]));
        assert!(!incomplete(&["background gray 1"]));
        assert!(incomplete(&["color push spot Blue 1.0"]));
        assert!(incomplete(&["pdf:code 0 0 5 5 re f"]));
        incomplete(&["color pop"]);
        assert!(!incomplete(&["pdf:code 0 0 5 5 re f"]));
    }

    const PGF_SHADING: &str =
        "pdf:obj @pgfsh1 << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 10 0] \
         /Domain [0 1] /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> \
         /Extend [true true] >>";

    /// pgf's shadings through the dvipdfmx driver: a shading of the
    /// stream's resources (an `@name` object, its function inline) is a
    /// SHADING item with the dictionary written out, as pdfTeX's `sh` is;
    /// the PDF writer keeps the `sh` it read.
    #[test]
    fn a_carried_shading_is_a_shading_item() {
        let mut doc = Doc::new();
        let built = page_of(
            &mut doc,
            1000,
            &[
                PGF_SHADING,
                "pdf:put @resources << /Shading << /pgfsh1 @pgfsh1 /pgfsh2 << /ShadingType 1 >> >> \
                 /ExtGState << /half << /ca 0.5 >> >> >>",
                "pdf:code q 2 0 0 2 0 0 cm /half gs /pgfsh1 sh Q",
                "pdf:code /pgfsh2 sh",
            ],
        );
        let items = &built.dl.items;
        let sh: Vec<usize> = (0..items.len())
            .filter(|&k| matches!(items[k], Item::Shading { .. }))
            .collect();
        assert_eq!(sh.len(), 1, "{items:?}");
        let Item::Shading { matrix, dict } = &items[sh[0]] else {
            unreachable!()
        };
        let d = String::from_utf8_lossy(dict);
        assert!(
            d.starts_with("<</ShadingType 2/ColorSpace /DeviceRGB"),
            "{d}"
        );
        assert!(d.contains("/Function <</FunctionType 2"), "{d}");
        assert_eq!(built.dl.matrix(*matrix), [2.0, 0.0, 0.0, 2.0, 72.0, 720.0]);
        assert_eq!(items[sh[0] - 1], Item::FillAlpha(0.5));
        assert_eq!(built.sup.item_ops[&sh[0]].ops, b"/pgfsh1 sh");
        // a type 1 (function-based) shading is not carried
        assert_eq!(built.dl.unsupported, vec!["a shading (sh)".to_string()]);
    }

    /// pgf's `pattern=`: a path filled after `/pgfprgb cs r g b /pgfpat1
    /// scn` is preceded by a FILL_PATTERN item with the pattern's
    /// dictionary and cell; the PDF keeps the operators. In a form the
    /// pattern is moved as dvipdfmx's reference point is.
    #[test]
    fn a_tiling_pattern_is_a_fill_pattern_item() {
        let pattern = "pdf:stream @pat (0 0 m 3 3 l S) << /Type /Pattern /PatternType 1 \
                       /PaintType 2 /TilingType 1 /BBox [0 0 3 3] /XStep 3 /YStep 3 \
                       /Matrix [1 0 0 1 2 0] /Resources <</Pattern <<>>>> >>";
        let resources = "pdf:put @resources << /Pattern @pats \
                         /ColorSpace << /pgfprgb [/Pattern /DeviceRGB] >> >>";
        let fill = "pdf:code q /pgfprgb cs 1 0 0 /pgfpat1 scn 0 0 9 9 re f Q";
        let mut doc = Doc::new();
        let built = page_of(
            &mut doc,
            1000,
            &[
                pattern,
                "pdf:obj @pats <<>>",
                resources,
                fill,
                "pdf:bxobj @f width 10pt height 10pt",
                resources,
                fill,
                "pdf:exobj",
                "pdf:uxobj @f",
                // (pgf fills the dictionary at the end of the page)
                "pdf:put @pats << /pgfpat1 @pat >>",
            ],
        );
        let form = &doc.forms[0];
        for b in [&built, form] {
            assert_eq!(b.dl.unsupported, Vec::<String>::new());
            let items = &b.dl.items;
            let at = items.iter().position(|i| matches!(i, Item::FillPattern(_)));
            let at = at.expect("a FILL_PATTERN");
            let Item::FillPattern(p) = &items[at] else {
                unreachable!()
            };
            assert_eq!(p.color, [1.0, 0.0, 0.0]);
            assert_eq!(p.content, b"0 0 m 3 3 l S");
            let (x, y) = b.sup.dpx_form.as_ref().map_or((0.0, 0.0), |f| f.origin);
            let mut m = b"/Matrix [".to_vec();
            push_matrix(&mut m, &[1.0, 0.0, 0.0, 1.0, 2.0 - x, 0.0 - y]);
            let m = String::from_utf8_lossy(&m);
            let d = String::from_utf8_lossy(&p.dict);
            assert!(d.contains(&*m), "{d} has {m}");
            assert!(matches!(items[at + 1], Item::Path(_)), "{items:?}");
            let ops = b"/pgfprgb cs 1 0 0 /pgfpat1 scn";
            assert_eq!(b.sup.item_ops[&at].ops, ops);
        }
        assert!(form.sup.dpx_form.is_some());
    }

    /// pgfplots' `shader=interp`: `pdf:obj` of a dictionary and a stream,
    /// and a pattern of that mesh shading.
    #[test]
    fn a_mesh_shading_object_is_a_stream_and_its_pattern_an_item() {
        let mesh = |data: &str, len: usize| {
            format!(
                "pdf: object @sh << /ShadingType 5 /BitsPerCoordinate 8 /BitsPerComponent 8 \
                 /VerticesPerRow 2 /ColorSpace /DeviceRGB /Decode [0 9 0 9 0 1 0 1 0 1] \
                 /Filter /ASCIIHexDecode /Length {len} >> stream\n{data}endstream"
            )
        };
        for (len, whole) in [(4, true), (3, false)] {
            let mut doc = Doc::new();
            let built = page_of(
                &mut doc,
                1000,
                &[
                    &mesh("00ff", len),
                    "pdf: object @pat << /Type /Pattern /PatternType 2 \
                     /Matrix [1 0 0 1 0 5] /Shading @sh >>",
                    "pdf:put @resources << /Pattern << /P1 @pat >> >>",
                    "pdf:code q /Pattern cs /P1 scn 0 0 9 9 re f Q",
                ],
            );
            if !whole {
                assert!(!doc.named.contains_key(&b"sh"[..]));
                assert!(!built.dl.unsupported.is_empty());
                continue;
            }
            assert!(matches!(&doc.named[&b"sh"[..]], super::Named::Stream(_, d) if d == b"00ff"));
            assert_eq!(built.dl.unsupported, Vec::<String>::new());
            let p = built.dl.items.iter().find_map(|i| match i {
                Item::FillPattern(p) => Some(p),
                _ => None,
            });
            let p = p.expect("a FILL_PATTERN");
            let dict = b"<< /PatternType 2 /Matrix [1 0 0 1 0 5] /Shading 6 0 R >>";
            assert_eq!(p.dict, dict);
            assert!(p
                .content
                .ends_with(b"/Length 4 >>\nstream\n00ff\nendstream"));
        }
    }

    /// The display list draws a shading and sets a soft mask under the CTM
    /// the PDF has at its `sh` or `gs`, whose translations xdvipdfmx writes
    /// with three decimals.
    #[test]
    fn a_shading_and_a_mask_are_where_the_pdf_has_them() {
        for mag in [1000, 1200] {
            let mut doc = Doc::new();
            // (right 100000 sp: 1.52016... bp)
            let mut body = vec![146, 0, 1, 0x86, 0xA0];
            for s in [
                PGF_SHADING,
                "pdf:bxobj @f width 10pt height 10pt",
                "pdf:exobj <</Group <</S/Transparency /CS/DeviceGray>> >>",
                "pdf:put @resources << /Shading << /pgfsh1 @pgfsh1 >> \
                 /ExtGState << /m << /SMask << /S /Luminosity /G @f >> >> >> >>",
                "pdf:bcontent",
                "pdf:code q /m gs /pgfsh1 sh Q",
                "pdf:econtent",
            ] {
                body.extend(special(s));
            }
            let built = Builder::page(&mut doc, &NoTfm, mag, 1, &page_bytes(&body)).unwrap();
            let x = |p: &flashtex_display_list::page::Page| {
                let xs = p.items.iter().filter_map(|i| match i {
                    Item::Shading { matrix, .. } | Item::SoftMask { matrix, .. } => {
                        Some(p.matrix(*matrix)[4])
                    }
                    _ => None,
                });
                let xs: Vec<f64> = xs.collect();
                // (the writer goes to the mask's CTM and back in rounded
                // numbers: the shading after it is some 1e-7 bp off)
                assert_eq!(xs.len(), 2);
                assert!((xs[0] - xs[1]).abs() < 1e-6, "{xs:?}");
                xs[0]
            };
            let mut page = built.dl.clone();
            place(&mut page, &geometry(&doc, &built));
            let exact = 100_000.0 / 65536.0 * 72.0 / 72.27 * f64::from(mag) / 1000.0 + 72.0;
            assert!((x(&built.dl) - exact).abs() < 1e-6, "{mag}");
            if mag == 1000 {
                assert_eq!(x(&page), 73.52);
            } else {
                assert!((x(&page) - exact).abs() < 1e-3, "{mag}");
            }
        }
    }

    /// A page background puts items in before the shading's: its `sh` moves
    /// with it, so the PDF (away from `\mag` 1000, where the writer does
    /// not copy the special's bytes) still paints it.
    #[test]
    fn a_page_background_keeps_the_shading_in_the_pdf() {
        let mut doc = Doc::new();
        let built = page_of(
            &mut doc,
            2000,
            &[
                "background rgb 1 1 0",
                PGF_SHADING,
                "pdf:put @resources << /Shading << /pgfsh1 @pgfsh1 >> >>",
                "pdf:code q 0 0 10 10 re W n /pgfsh1 sh Q",
            ],
        );
        assert!(built.sup.background.is_some());
        let k = *built.sup.item_ops.keys().next().unwrap();
        assert!(
            matches!(built.dl.items[k], Item::Shading { .. }),
            "{:?}",
            built.dl.items
        );
        doc.pages.push(std::sync::Arc::new(built));
        let opts = super::super::pdf::Options {
            producer: String::new(),
            date: None,
            compress: false,
        };
        let pdf = super::super::pdf::write(&doc, &opts).unwrap().0;
        assert!(pdf.windows(10).any(|w| w == b"/pgfsh1 sh"));
    }

    /// pgf's fadings: an ExtGState's luminosity `/SMask` is a SOFT_MASK of
    /// the group's form under the CTM; the reader cannot put a second mask
    /// in place of the one in effect.
    #[test]
    fn a_fading_is_a_soft_mask_item() {
        let mut doc = Doc::new();
        let built = page_of(
            &mut doc,
            1000,
            &[
                "pdf:obj @gs <<>>",
                "pdf:bxobj @pgfsmask1 width 10pt height 10pt",
                "pdf:code 0.5 g 0 0 5 5 re f",
                "pdf:exobj <</Group <</S/Transparency /CS/DeviceGray>> >>",
                "pdf:put @resources << /ExtGState @gs >>",
                "pdf:put @gs << /pgfsmask1 << /SMask << /S /Luminosity /G @pgfsmask1 >> >> >>",
                "pdf:code q 2 0 0 2 0 0 cm /pgfsmask1 gs 0 0 9 9 re f Q",
                "pdf:code q /pgfsmask1 gs /pgfsmask1 gs Q",
            ],
        );
        let items = built.dl.items.iter().enumerate();
        let masks: Vec<_> = items
            .filter_map(|(k, i)| match i {
                Item::SoftMask { form, matrix } => Some((k, *form, built.dl.matrix(*matrix))),
                _ => None,
            })
            .collect();
        assert_eq!(masks.len(), 2);
        assert_eq!(masks[0].1, 1);
        assert_eq!(masks[0].2, [2.0, 0.0, 0.0, 2.0, 72.0, 720.0]);
        assert_eq!(built.forms, [1]);
        let ops = &built.sup.item_ops[&masks[0].0].ops;
        assert!(ops.windows(13).any(|w| w == b"/pgfsmask1 gs"));
        assert_eq!(
            built.dl.unsupported,
            ["ExtGState /pgfsmask1 beyond constant alpha"]
        );
    }

    /// One `gs` that sets a mask and an alpha: the PDF writer copies it, so
    /// an alpha set back after it is told, though the reader has it already.
    #[test]
    fn an_alpha_set_with_a_mask_is_told_again() {
        let mut doc = Doc::new();
        let built = page_of(
            &mut doc,
            2000,
            &[
                "pdf:bxobj @m width 10pt height 10pt",
                "pdf:code 1 g 0 0 9 9 re f",
                "pdf:exobj <</Group <</S/Transparency /CS/DeviceGray>> >>",
                "pdf:put @resources << /ExtGState << /one << /ca 1 >> \
                 /both << /ca 0.5 /SMask << /S /Luminosity /G @m >> >> >> >>",
                "pdf:code q /both gs /one gs 0 0 9 9 re f Q",
            ],
        );
        let items = &built.dl.items;
        let at = |i: &Item| items.iter().position(|x| x == i);
        let mask = items
            .iter()
            .position(|i| matches!(i, Item::SoftMask { .. }));
        assert!(
            mask.is_some() && mask < at(&Item::FillAlpha(1.0)),
            "{items:?}"
        );
        assert_eq!(built.dl.unsupported, Vec::<String>::new());
    }
}
