//! A PDF page as one SVG, small enough to send on every change, and the
//! words on it.
//!
//! hayro reads the page and says what it draws; this file writes that with
//! each letter's outline once and its places as `<use>`s (hayro's own SVG
//! has an outline a place: 2.9 MB for a page of text, 120 KB here). What
//! this file does not draw (shadings, patterns, soft masks, blend modes)
//! makes the page hayro's own SVG instead, whole.

use hayro_svg::hayro_interpret::font::Glyph;
use hayro_svg::hayro_interpret::hayro_cmap::BfString;
use hayro_svg::hayro_interpret::hayro_syntax::object::dict::keys::{
    COLORSPACE, DECODE, MASK, SMASK,
};
use hayro_svg::hayro_interpret::hayro_syntax::object::{Name, Object};
use hayro_svg::hayro_interpret::hayro_syntax::page::Page;
use hayro_svg::hayro_interpret::hayro_syntax::{Filter, Pdf};
use hayro_svg::hayro_interpret::{
    interpret_page, BlendMode, CacheKey, ClipPath, Context, Device, FillRule, GlyphDrawMode, Image,
    ImageData, InterpreterSettings, LumaData, Paint, PathDrawMode, SoftMask, StrokeProps,
    TransformExt,
};
use hayro_svg::{RenderCache, SvgRenderSettings};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{DynamicImage, ImageBuffer};
use kurbo::{Affine, BezPath, Cap, Join, PathEl, Point, Rect, Shape};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

/// Text in a row on the page: words, each with where it starts and its
/// width along the row.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Where the row starts (points, from the shown page's top left).
    pub x: f64,
    pub y: f64,
    /// Degrees clockwise.
    pub turn: f64,
    pub size: f64,
    /// (from the row's start, width, text).
    pub words: Vec<(f64, f64, String)>,
}

pub struct Drawn {
    pub svg: String,
    pub rows: Vec<Row>,
}

/// The page as shown: turned and cropped as a viewer does.
pub fn size(page: &Page) -> (f64, f64) {
    let (w, h) = page.render_dimensions();
    (w as f64, h as f64)
}

fn write(page: &Page, d: &mut Writer) {
    let (w, h) = size(page);
    let interpreter = Default::default();
    let mut context = Context::new(
        page.initial_transform(true).to_kurbo(),
        Rect::new(0.0, 0.0, w, h),
        &interpreter,
        page.xref(),
        InterpreterSettings::default(),
    );
    interpret_page(page, &mut context, d);
    d.end_run();
}

pub fn draw(page: &Page) -> Drawn {
    let (w, h) = size(page);
    let mut d = Writer::default();
    write(page, &mut d);
    let svg = if d.beyond {
        hayro_svg::convert(
            page,
            &RenderCache::new(),
            &InterpreterSettings::default(),
            &SvgRenderSettings {
                bg_color: [255, 255, 255, 255],
            },
        )
    } else {
        d.svg(Rect::new(0.0, 0.0, w, h), 1.0)
    };
    d.rows.retain_mut(|r| {
        r.words.retain(|w| !w.2.trim().is_empty());
        !r.words.is_empty()
    });
    Drawn { svg, rows: d.rows }
}

/// Only the letters that start at these places of the page, and the lines
/// that go with them (a fraction's, a root's), a little larger.
pub fn cut(page: &Page, letters: &[Point]) -> Option<String> {
    let cut = |area, measured| Writer {
        cut: Some(Cut {
            letters: letters.to_vec(),
            area,
            measured,
            inside: false,
        }),
        ..Writer::default()
    };
    let mut d = cut(None, false);
    write(page, &mut d);
    let area = d.cut.take()?.area?;
    let mut d = cut(Some(area), true);
    write(page, &mut d);
    let area = d.cut.take()?.area?;
    (!d.beyond).then(|| d.svg(area.inflate(5.0, 5.0), 1.6))
}

/// A part of a page being cut out.
struct Cut {
    letters: Vec<Point>,
    /// What the letters cover; the lines too, once `measured`.
    area: Option<Rect>,
    measured: bool,
    /// One of the letters is being drawn (a bitmap or Type 3 one is made of
    /// pictures and paths).
    inside: bool,
}

impl Cut {
    fn add(&mut self, r: Rect) {
        self.area = Some(self.area.map_or(r, |a| a.union(r)));
    }

    /// Whether a letter at `m` is one of them.
    fn letter(&mut self, m: Affine, outline: Option<&BezPath>) -> bool {
        let c = m.as_coeffs();
        let at = Point::new(c[4], c[5]);
        // (a PDF's own numbers are rounded)
        let near = |p: &Point| (p.x - at.x).abs() < 0.06 && (p.y - at.y).abs() < 0.06;
        if !self.letters.iter().any(near) {
            return false;
        }
        let shape = match outline {
            Some(o) if o.is_empty() => return true,
            Some(o) => o.bounding_box(),
            None => Rect::new(0.0, 0.0, 600.0, 700.0),
        };
        self.add(m.transform_rect_bbox(shape));
        true
    }

    /// Whether a path goes with them: a formula's lines stick out no more
    /// than a `\boxed`'s.
    fn path(&mut self, r: Rect) -> bool {
        if self.inside {
            return true;
        }
        let near = self.area.is_some_and(|a| {
            let a = a.inflate(6.0, 6.0);
            a.x0 <= r.x0 && a.y0 <= r.y0 && r.x1 <= a.x1 && r.y1 <= a.y1
        });
        if near && self.measured {
            self.add(r);
        }
        near && self.measured
    }
}

/// The id of a letter with no shape.
const BLANK: usize = usize::MAX;

#[derive(Default)]
struct Writer {
    defs: String,
    body: String,
    /// What `defs` holds, by its content's key: its id.
    ids: HashMap<u128, usize>,
    /// The open group of letters: their matrix (but for the place) and paint.
    run: Option<([f64; 4], [u8; 4])>,
    /// Its letters: which, and where in the group's own space.
    letters: Vec<(usize, f64, f64)>,
    rows: Vec<Row>,
    /// Where the last letter ended, and its text matrix.
    pen: Option<(Point, [f64; 4])>,
    /// Something drawn is not for this writer.
    beyond: bool,
    /// Only a part of the page is written.
    cut: Option<Cut>,
}

/// `x` with `places` decimals and no more than it needs.
fn num(out: &mut String, x: f64, places: usize) {
    let at = out.len();
    let _ = write!(out, "{x:.places$}");
    if out[at..].contains('.') {
        let kept = out.trim_end_matches('0').trim_end_matches('.').len();
        out.truncate(kept);
    }
    if &out[at..] == "-0" {
        out.replace_range(at.., "0");
    }
}

/// The decimals that keep a number a thousandth of a point exact under `t`.
fn places(t: Affine) -> usize {
    let c = t.as_coeffs();
    let scale = c[..4].iter().fold(0.0f64, |m, v| m.max(v.abs()));
    (scale.max(1e-9).log10().ceil() + 3.0).clamp(0.0, 9.0) as usize
}

/// An outline, each point from the one before it (letters are half as long
/// so), at places rounded as if each were written whole.
fn path_data(path: &BezPath, places: usize) -> String {
    let k = 10f64.powi(places as i32);
    let round = |p: Point| Point::new((p.x * k).round(), (p.y * k).round());
    let mut out = String::new();
    let (mut at, mut start, mut last) = (Point::ZERO, Point::ZERO, ' ');
    let mut put = |c: char, numbers: &[f64]| {
        // (a command again needs no letter)
        let mut apart = c == last && !numbers.is_empty();
        if !apart {
            out.push(c);
        }
        last = if c == 'm' { ' ' } else { c };
        for v in numbers {
            let from = out.len();
            num(&mut out, v / k, places);
            if out[from..].starts_with("0.") {
                out.remove(from);
            } else if out[from..].starts_with("-0.") {
                out.remove(from + 1);
            }
            if apart && !out[from..].starts_with('-') {
                out.insert(from, ' ');
            }
            apart = true;
        }
    };
    for (i, e) in path.elements().iter().enumerate() {
        // Now and then whole: a browser adds in single precision, and a
        // plot's line may have thousands of points.
        let from = if i % 32 == 0 { Point::ZERO } else { at };
        let case = |c: char| {
            if i % 32 == 0 {
                c.to_ascii_uppercase()
            } else {
                c
            }
        };
        let d = |p: Point| (p.x - from.x, p.y - from.y);
        match *e {
            PathEl::MoveTo(p) => {
                let p = round(p);
                let (x, y) = d(p);
                put(case('m'), &[x, y]);
                (at, start) = (p, p);
            }
            PathEl::LineTo(p) => {
                let p = round(p);
                let (x, y) = d(p);
                match (p.x == at.x, p.y == at.y) {
                    (false, true) => put(case('h'), &[x]),
                    (true, false) => put(case('v'), &[y]),
                    _ => put(case('l'), &[x, y]),
                }
                at = p;
            }
            PathEl::QuadTo(a, p) => {
                let p = round(p);
                let ((ax, ay), (x, y)) = (d(round(a)), d(p));
                put(case('q'), &[ax, ay, x, y]);
                at = p;
            }
            PathEl::CurveTo(a, b, p) => {
                let p = round(p);
                let ((ax, ay), (bx, by), (x, y)) = (d(round(a)), d(round(b)), d(p));
                put(case('c'), &[ax, ay, bx, by, x, y]);
                at = p;
            }
            PathEl::ClosePath => {
                put('z', &[]);
                at = start;
            }
        }
    }
    out
}

/// What a letter's outline is called: `a` to `Z`, then two letters.
fn name(id: usize) -> String {
    const LETTERS: &[u8; 52] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut out = String::new();
    let mut n = id + 1;
    while n > 0 {
        out.insert(0, LETTERS[(n - 1) % 52] as char);
        n = (n - 1) / 52;
    }
    out
}

fn matrix(t: Affine) -> String {
    let c = t.as_coeffs();
    let mut out = String::from("matrix(");
    for (i, v) in c.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        num(&mut out, *v, if i < 4 { 7 } else { 3 });
    }
    out.push(')');
    out
}

fn paint_of(name: &str, c: [u8; 4]) -> String {
    let mut out = format!(" {name}=\"#{:02x}{:02x}{:02x}\"", c[0], c[1], c[2]);
    if c[3] < 255 {
        let _ = write!(out, " {name}-opacity=\"{:.3}\"", c[3] as f64 / 255.0);
    }
    out
}

impl Writer {
    /// What was written, as a picture of this part of the page.
    fn svg(&self, area: Rect, scale: f64) -> String {
        let [x, y, w, h] = [area.x0, area.y0, area.width(), area.height()].map(|v| {
            let mut n = String::new();
            num(&mut n, v, 3);
            n
        });
        let (wide, high) = (area.width() * scale, area.height() * scale);
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" \
             viewBox=\"{x} {y} {w} {h}\" width=\"{wide}\" height=\"{high}\"><defs>{}</defs>\
             <rect x=\"{x}\" y=\"{y}\" width=\"100%\" height=\"100%\" fill=\"#fff\"/>{}</svg>",
            self.defs, self.body
        )
    }

    fn color(&mut self, p: &Paint) -> [u8; 4] {
        match p {
            Paint::Color(c) => c.to_rgba().to_rgba8(),
            Paint::Pattern(_) => {
                self.beyond = true;
                [0, 0, 0, 255]
            }
        }
    }

    fn end_run(&mut self) {
        if self.run.take().is_none() {
            return;
        }
        // (the letters of a line share its height)
        for line in self.letters.chunk_by(|a, b| a.2 == b.2) {
            let y = line[0].2;
            let once = line.len() > 3 && y != 0.0;
            if once {
                self.body.push_str("<g transform=\"translate(0 ");
                num(&mut self.body, y, 0);
                self.body.push_str(")\">");
            }
            for (id, x, _) in line {
                let _ = write!(self.body, "<use href=\"#{}\" x=\"", name(*id));
                num(&mut self.body, *x, 0);
                if !once && y != 0.0 {
                    self.body.push_str("\" y=\"");
                    num(&mut self.body, y, 0);
                }
                self.body.push_str("\"/>");
            }
            if once {
                self.body.push_str("</g>");
            }
        }
        self.letters.clear();
        self.body.push_str("</g>");
    }

    /// The id of what `key` names, written into `defs` the first time.
    fn define(&mut self, key: u128, write: impl FnOnce(usize) -> String) -> usize {
        if let Some(id) = self.ids.get(&key) {
            return *id;
        }
        let id = self.ids.len();
        self.defs.push_str(&write(id));
        self.ids.insert(key, id);
        id
    }

    fn stroke(&self, s: &StrokeProps, color: [u8; 4], places: usize) -> String {
        let mut out = String::from(" fill=\"none\"");
        out.push_str(&paint_of("stroke", color));
        // (a hairline is the thinnest line a device has: here a tenth of a point)
        let thinnest = 10f64.powi(2 - places as i32);
        let mut set = |name: &str, v: f64| {
            let _ = write!(out, " {name}=\"");
            num(&mut out, v, places);
            out.push('"');
        };
        set("stroke-width", (s.line_width as f64).max(thinnest));
        if s.line_join == Join::Miter && s.miter_limit != 4.0 {
            set("stroke-miterlimit", s.miter_limit as f64);
        }
        if !s.dash_array.is_empty() && s.dash_array.iter().any(|d| *d > 0.0) {
            if s.dash_offset != 0.0 {
                set("stroke-dashoffset", s.dash_offset as f64);
            }
            out.push_str(" stroke-dasharray=\"");
            for (i, d) in s.dash_array.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                num(&mut out, *d as f64, places);
            }
            out.push('"');
        }
        match s.line_cap {
            Cap::Butt => {}
            Cap::Round => out.push_str(" stroke-linecap=\"round\""),
            Cap::Square => out.push_str(" stroke-linecap=\"square\""),
        }
        match s.line_join {
            Join::Miter => {}
            Join::Round => out.push_str(" stroke-linejoin=\"round\""),
            Join::Bevel => out.push_str(" stroke-linejoin=\"bevel\""),
        }
        out
    }

    /// One letter's text, at `m` (its 1000-unit em to the page).
    fn text(&mut self, m: Affine, advance: Option<f32>, text: Option<BfString>) {
        let c = m.as_coeffs();
        let linear = [c[0], c[1], c[2], c[3]];
        let start = Point::new(c[4], c[5]);
        let em = 1000.0 * c[0].hypot(c[1]);
        if em <= 0.0 || !em.is_finite() {
            return;
        }
        let (ux, uy) = (1000.0 * c[0] / em, 1000.0 * c[1] / em);
        let width = advance.map_or(0.5, |a| a as f64 / 1000.0) * em;
        let text = match text {
            Some(BfString::Char(c)) => c.to_string(),
            Some(BfString::String(s)) => s,
            None => String::new(),
        };
        // (how far along the row, and off it, from where the last one ended)
        let gap = self.pen.and_then(|(p, l)| {
            let (dx, dy) = (start.x - p.x, start.y - p.y);
            let (along, off) = (dx * ux + dy * uy, dy * ux - dx * uy);
            let turned = (l[0] * c[1] - l[1] * c[0]).abs() > 1e-3 * (em / 1000.0).powi(2);
            (!turned && off.abs() < 0.6 * em && (-0.5 * em..3.0 * em).contains(&along))
                .then_some(along)
        });
        self.pen = Some((start + (ux * width, uy * width), linear));
        let blank = text.trim().is_empty();
        match (gap, self.rows.last_mut()) {
            (Some(gap), Some(row)) => {
                let at = (start.x - row.x) * uxy(row).0 + (start.y - row.y) * uxy(row).1;
                match row.words.last_mut() {
                    Some(w) if gap < 0.15 * em && !blank => {
                        w.1 = (at + width - w.0).max(w.1);
                        w.2.push_str(&text);
                    }
                    _ if !blank => row.words.push((at, width, text)),
                    // (a space the PDF has: the next letter starts a word)
                    _ => row.words.push((at, 0.0, String::new())),
                }
            }
            _ => self.rows.push(Row {
                x: start.x,
                y: start.y,
                turn: uy.atan2(ux).to_degrees(),
                size: em,
                words: vec![(0.0, width, text)],
            }),
        }
    }

    fn place_image(
        &mut self,
        key: u128,
        data: impl FnOnce() -> Option<String>,
        size: (u32, u32),
        t: Affine,
    ) {
        let (w, h) = size;
        let key = key ^ 0x1u128;
        if !self.ids.contains_key(&key) {
            let Some(url) = data() else { return };
            // A picture shown larger than it is keeps its pixels, as viewers do.
            let c = t.as_coeffs();
            let enlarged = c[0].hypot(c[1]).min(c[2].hypot(c[3])) > 2.0;
            let how = if enlarged {
                " style=\"image-rendering:pixelated\""
            } else {
                ""
            };
            self.define(key, |id| {
                format!(
                    "<image id=\"{}\" width=\"{w}\" height=\"{h}\" preserveAspectRatio=\"none\"{how} href=\"{url}\"/>",
                    name(id)
                )
            });
        }
        let id = self.ids[&key];
        let _ = write!(
            self.body,
            "<use href=\"#{}\" transform=\"{}\"/>",
            name(id),
            matrix(t)
        );
    }
}

fn uxy(row: &Row) -> (f64, f64) {
    let (s, c) = row.turn.to_radians().sin_cos();
    (c, s)
}

pub(crate) fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() {
                LETTERS[(n >> (18 - 6 * i)) as usize & 63] as char
            } else {
                '='
            });
        }
    }
    out
}

/// A picture file: its size in words, and itself small enough for a hint
/// that an editor shows (a `data:` address).
pub(crate) struct Look {
    pub size: String,
    pub picture: Option<String>,
}

/// None: no picture of a kind known here, or one too large to read for this.
pub(crate) fn look(file: &Path) -> Option<Look> {
    let kind = file.extension()?.to_str()?.to_ascii_lowercase();
    if std::fs::metadata(file).ok()?.len() > 40_000_000 {
        return None;
    }
    let bytes = std::fs::read(file).ok()?;
    // (VS Code cuts what is longer)
    let short = |p: &String| p.len() < 90_000;
    if kind == "pdf" {
        let see = || {
            let pdf = Pdf::new(bytes).ok()?;
            let page = pdf.pages().first()?;
            let (w, h) = size(page);
            let more = match pdf.pages().len() {
                1 => String::new(),
                n => format!(", {n} pages"),
            };
            let svg = draw(page).svg;
            Some(Look {
                size: format!("{:.1} × {:.1} cm{more}", w / 72.0 * 2.54, h / 72.0 * 2.54),
                picture: Some(format!(
                    "data:image/svg+xml;base64,{}",
                    base64(svg.as_bytes())
                ))
                .filter(short),
            })
        };
        return catch_unwind(AssertUnwindSafe(see)).ok()?;
    }
    if !["png", "jpg", "jpeg"].contains(&kind.as_str()) {
        return None;
    }
    let read = || {
        image::ImageReader::new(std::io::Cursor::new(&bytes))
            .with_guessed_format()
            .ok()
    };
    let (w, h) = read()?.into_dimensions().ok()?;
    let see = || {
        let mut image = read()?;
        let mut most = image::Limits::default();
        most.max_alloc = Some(256 << 20);
        image.limits(most);
        let image = image.decode().ok()?;
        // (one full of detail has to be smaller)
        [(360, 270), (200, 150), (100, 75)]
            .iter()
            .filter_map(|(w, h)| {
                hint(image.thumbnail(*w.min(&image.width()), *h.min(&image.height())))
            })
            .find(short)
    };
    Some(Look {
        size: format!("{w} × {h} pixels"),
        picture: catch_unwind(AssertUnwindSafe(see)).ok()?,
    })
}

/// `image` as a `data:` address: a JPEG, or a PNG if one can see through it.
fn hint(image: DynamicImage) -> Option<String> {
    if image.color().has_alpha() {
        let size = (image.width(), image.height());
        return png(image, size);
    }
    let mut out = Vec::new();
    let e = JpegEncoder::new_with_quality(&mut out, 85);
    image.to_rgb8().write_with_encoder(e).ok()?;
    Some(format!("data:image/jpeg;base64,{}", base64(&out)))
}

/// `image` as a PNG, no finer than `most` pixels a side.
fn png(image: DynamicImage, most: (u32, u32)) -> Option<String> {
    let image = if image.width() > most.0 || image.height() > most.1 {
        image.thumbnail_exact(image.width().min(most.0), image.height().min(most.1))
    } else {
        image
    };
    let mut out = Vec::new();
    let e = PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Adaptive);
    image.write_with_encoder(e).ok()?;
    Some(format!("data:image/png;base64,{}", base64(&out)))
}

fn rgba(image: ImageData, alpha: Option<LumaData>) -> Option<DynamicImage> {
    let (w, h, rgb) = match image {
        ImageData::Rgb(i) => (i.width, i.height, i.data),
        ImageData::Luma(i) if alpha.is_none() => {
            return ImageBuffer::from_raw(i.width, i.height, i.data).map(DynamicImage::ImageLuma8)
        }
        ImageData::Luma(i) => (
            i.width,
            i.height,
            i.data.iter().flat_map(|g| [*g, *g, *g]).collect(),
        ),
    };
    let image = ImageBuffer::from_raw(w, h, rgb)?;
    let Some(a) = alpha else {
        return Some(DynamicImage::ImageRgb8(image));
    };
    let mut a: image::GrayImage = ImageBuffer::from_raw(a.width, a.height, a.data)?;
    let mut image = image;
    // The finer of the two gives the size.
    let (tw, th) = (w.max(a.width()), h.max(a.height()));
    if a.dimensions() != (tw, th) {
        a = image::imageops::resize(&a, tw, th, image::imageops::FilterType::Triangle);
    }
    if (w, h) != (tw, th) {
        image = image::imageops::resize(&image, tw, th, image::imageops::FilterType::Triangle);
    }
    let both = image
        .pixels()
        .zip(a.pixels())
        .flat_map(|(p, a)| [p[0], p[1], p[2], a[0]])
        .collect();
    ImageBuffer::from_raw(tw, th, both).map(DynamicImage::ImageRgba8)
}

impl<'a> Device<'a> for Writer {
    fn set_soft_mask(&mut self, mask: Option<SoftMask<'a>>) {
        self.beyond |= mask.is_some() && self.cut.is_none();
    }

    fn set_blend_mode(&mut self, mode: BlendMode) {
        self.beyond |= mode != BlendMode::Normal && self.cut.is_none();
    }

    fn draw_path(&mut self, path: &BezPath, t: Affine, paint: &Paint<'a>, mode: &PathDrawMode) {
        self.end_run();
        if let Some(c) = &mut self.cut {
            let pen = match mode {
                PathDrawMode::Stroke(s) => s.line_width as f64 / 2.0,
                PathDrawMode::Fill(_) => 0.0,
            };
            if !c.path(t.transform_rect_bbox(path.bounding_box().inflate(pen, pen))) {
                return;
            }
        }
        let color = self.color(paint);
        let n = places(t);
        let how = match mode {
            PathDrawMode::Fill(FillRule::NonZero) => paint_of("fill", color),
            PathDrawMode::Fill(FillRule::EvenOdd) => {
                paint_of("fill", color) + " fill-rule=\"evenodd\""
            }
            PathDrawMode::Stroke(s) => self.stroke(s, color, n),
        };
        let at = if t == Affine::IDENTITY {
            String::new()
        } else {
            format!(" transform=\"{}\"", matrix(t))
        };
        let _ = write!(self.body, "<path d=\"{}\"{how}{at}/>", path_data(path, n));
    }

    fn push_clip_path(&mut self, clip: &ClipPath) {
        self.end_run();
        let rule = match clip.fill {
            FillRule::NonZero => "",
            FillRule::EvenOdd => " clip-rule=\"evenodd\"",
        };
        let id = self.define(clip.cache_key() ^ 0x2u128, |id| {
            format!(
                "<clipPath id=\"{}\"><path d=\"{}\"{rule}/></clipPath>",
                name(id),
                path_data(&clip.path, 3)
            )
        });
        let _ = write!(self.body, "<g clip-path=\"url(#{})\">", name(id));
    }

    fn pop_clip_path(&mut self) {
        self.end_run();
        self.body.push_str("</g>");
    }

    fn push_transparency_group(
        &mut self,
        opacity: f32,
        mask: Option<SoftMask<'a>>,
        mode: BlendMode,
    ) {
        self.end_run();
        self.beyond |= (mask.is_some() || mode != BlendMode::Normal) && self.cut.is_none();
        if opacity < 1.0 {
            let _ = write!(self.body, "<g opacity=\"{opacity:.3}\">");
        } else {
            self.body.push_str("<g>");
        }
    }

    fn pop_transparency_group(&mut self) {
        self.end_run();
        self.body.push_str("</g>");
    }

    fn draw_glyph(
        &mut self,
        glyph: &Glyph<'a>,
        t: Affine,
        glyph_t: Affine,
        paint: &Paint<'a>,
        mode: &GlyphDrawMode,
    ) {
        let m = t * glyph_t;
        if let Some(c) = &mut self.cut {
            let outline = match glyph {
                Glyph::Outline(g) => Some(g.outline()),
                Glyph::Type3(_) => None,
            };
            if !c.inside && !c.letter(m, outline.as_ref()) {
                return;
            }
            c.inside = true;
        }
        self.glyph(glyph, t, glyph_t, paint, mode);
        if let Some(c) = &mut self.cut {
            c.inside = false;
        }
    }

    fn draw_image(&mut self, image: Image<'a, '_>, t: Affine) {
        if self.cut.as_ref().is_none_or(|c| c.inside) {
            self.image(image, t);
        }
    }
}

impl Writer {
    fn glyph<'a>(
        &mut self,
        glyph: &Glyph<'a>,
        t: Affine,
        glyph_t: Affine,
        paint: &Paint<'a>,
        mode: &GlyphDrawMode,
    ) {
        let m = t * glyph_t;
        match glyph {
            Glyph::Outline(g) => {
                self.text(m, g.advance_width(), g.as_unicode());
                match mode {
                    GlyphDrawMode::Invisible => return,
                    GlyphDrawMode::Stroke(s) => {
                        let mode = PathDrawMode::Stroke(s.clone());
                        return self.draw_path(&(glyph_t * g.outline()), t, paint, &mode);
                    }
                    GlyphDrawMode::Fill => {}
                }
                let color = self.color(paint);
                let c = m.as_coeffs();
                let linear = [c[0], c[1], c[2], c[3]];
                if m.determinant() == 0.0 {
                    return;
                }
                let key = g.identifier().cache_key();
                let id = match self.ids.get(&key) {
                    Some(id) => *id,
                    None => {
                        let path = path_data(&g.outline(), 1);
                        if path.is_empty() {
                            self.ids.insert(key, BLANK);
                            BLANK
                        } else {
                            self.define(key, |id| {
                                format!("<path id=\"{}\" d=\"{path}\"/>", name(id))
                            })
                        }
                    }
                };
                if id == BLANK {
                    return;
                }
                if self.run != Some((linear, color)) {
                    self.end_run();
                    let _ = write!(
                        self.body,
                        "<g transform=\"{}\"{}>",
                        matrix(Affine::new([c[0], c[1], c[2], c[3], 0.0, 0.0])),
                        paint_of("fill", color)
                    );
                    self.run = Some((linear, color));
                }
                // The place, in the group's own space (a thousandth of an em).
                let at = Affine::new([c[0], c[1], c[2], c[3], 0.0, 0.0]).inverse()
                    * Point::new(c[4], c[5]);
                self.letters.push((id, at.x.round(), at.y.round()));
            }
            Glyph::Type3(g) => {
                self.text(m, None, g.as_unicode());
                if !matches!(mode, GlyphDrawMode::Invisible) {
                    self.end_run();
                    g.interpret(self, t, glyph_t, paint);
                }
            }
        }
    }

    fn image(&mut self, image: Image<'_, '_>, t: Affine) {
        self.end_run();
        // (`cache_key` is of the image's dictionary only: two letters of a
        // bitmap font may share theirs)
        let key = |data: &[u8]| {
            use std::hash::{DefaultHasher, Hash, Hasher};
            let mut h = DefaultHasher::new();
            data.hash(&mut h);
            image.cache_key() ^ (h.finish() as u128) << 64
        };
        let key = match &image {
            Image::Raster(r) => key(&r.stream().raw_data()),
            Image::Stencil(s) => {
                let mut k = 0;
                s.with_stencil(|i, _| k = key(&i.data), None);
                k
            }
        };
        // Four pixels a point are more than a screen shows.
        let c = t.as_coeffs();
        let most = |n: u32, scale: f64| ((n as f64 * scale * 4.0).ceil().max(1.0)) as u32;
        match image {
            Image::Raster(r) => {
                let (w, h) = (r.width(), r.height());
                if let Some(jpeg) = plain_jpeg(&r) {
                    let url = || Some(format!("data:image/jpeg;base64,{}", base64(&jpeg)));
                    return self.place_image(key, url, (w, h), t);
                }
                r.with_rgba(
                    |i, alpha| {
                        let (w, h) = (i.width(), i.height());
                        let (sx, sy) = i.scale_factors();
                        let t = t * Affine::scale_non_uniform(sx as f64, sy as f64);
                        let most = (
                            most(w, c[0].hypot(c[1]) * sx as f64),
                            most(h, c[2].hypot(c[3]) * sy as f64),
                        );
                        // (its alpha is part of it, and `cache_key` the stream's)
                        self.place_image(
                            key,
                            || rgba(i, alpha).and_then(|i| png(i, most)),
                            (w, h),
                            t,
                        );
                    },
                    None,
                );
            }
            Image::Stencil(s) => s.with_stencil(
                |i, paint| {
                    let color = self.color(paint);
                    let t = t * Affine::scale_non_uniform(
                        i.scale_factors.0 as f64,
                        i.scale_factors.1 as f64,
                    );
                    let ink = i
                        .data
                        .iter()
                        .flat_map(|d| {
                            [
                                color[0],
                                color[1],
                                color[2],
                                if *d == 255 { color[3] } else { 0 },
                            ]
                        })
                        .collect();
                    let key = key ^ (u32::from_be_bytes(color) as u128) << 32;
                    let (w, h) = (i.width, i.height);
                    let image = || ImageBuffer::from_raw(w, h, ink).map(DynamicImage::ImageRgba8);
                    self.place_image(key, || image().and_then(|i| png(i, (w, h))), (w, h), t);
                },
                None,
            ),
        }
    }
}

/// The image's own bytes, when they are a JPEG the browser shows as the
/// page does.
fn plain_jpeg(r: &hayro_svg::hayro_interpret::RasterImage) -> Option<Vec<u8>> {
    let s = r.stream();
    let d = s.dict();
    let device = d
        .get::<Name>(COLORSPACE)
        .is_some_and(|n| matches!(&*n, b"DeviceRGB" | b"DeviceGray"));
    let altered = [SMASK, MASK, DECODE]
        .iter()
        .any(|k| d.get::<Object>(k).is_some());
    (s.filters().as_slice() == [Filter::DctDecode] && device && !altered)
        .then(|| s.raw_data().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PDF of one 200 by 100 page with this content and these resources
    /// (objects from 5 on).
    fn page(content: &str, resources: &str, more: &[&str]) -> Drawn {
        draw(&pdf(content, resources, more).pages()[0])
    }

    fn pdf(content: &str, resources: &str, more: &[&str]) -> Pdf {
        let mut objects = vec![
            "<</Type/Catalog/Pages 2 0 R>>".to_string(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".into(),
            format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 4 0 R/Resources<<{resources}>>>>"),
            format!("<</Length {}>>stream\n{content}\nendstream", content.len()),
        ];
        objects.extend(more.iter().map(|o| o.to_string()));
        let mut pdf = String::from("%PDF-1.4\n");
        let mut at = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            at.push(pdf.len());
            pdf.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1));
        }
        let xref = pdf.len();
        pdf.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", at.len() + 1));
        for a in &at {
            pdf.push_str(&format!("{a:010} 00000 n \n"));
        }
        pdf.push_str(&format!(
            "trailer<</Root 1 0 R/Size {}>>\nstartxref\n{xref}\n%%EOF\n",
            at.len() + 1
        ));
        Pdf::new(pdf.into_bytes()).unwrap()
    }

    const HELV: &str = "/Font<</F<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>>>";

    #[test]
    fn a_letter_is_drawn_once_and_placed_each_time() {
        let d = page(
            "BT /F 10 Tf 20 50 Td (abab) Tj 40 0 Td (a cab) Tj 0 -20 Td (b) Tj ET",
            HELV,
            &[],
        );
        assert_eq!(d.svg.matches("<path id").count(), 3, "{}", d.svg);
        // (a space is a letter with no shape)
        assert_eq!(d.svg.matches("<use").count(), 9, "{}", d.svg);
        assert!(d.svg.contains("viewBox=\"0 0 200 100\""));
        let words: Vec<Vec<&str>> = d
            .rows
            .iter()
            .map(|r| r.words.iter().map(|w| &*w.2).collect())
            .collect();
        assert_eq!(words, [vec!["abab", "a", "cab"], vec!["b"]]);
        assert!((d.rows[0].x - 20.0).abs() < 1e-3 && (d.rows[0].y - 50.0).abs() < 1e-3);
        assert!((d.rows[0].size - 10.0).abs() < 1e-3);
    }

    #[test]
    fn a_part_is_cut_out_with_its_lines() {
        let content = "BT /F 10 Tf 20 50 Td (abc) Tj 100 0 Td (d) Tj ET \
                       20 46 5 1 re f 0 0 200 100 re f 150 46 5 1 re f";
        let pdf = pdf(content, HELV, &[]);
        let page = &pdf.pages()[0];
        let svg = cut(page, &[Point::new(20.0, 50.0)]).unwrap();
        assert_eq!(svg.matches("<use").count(), 1, "{svg}");
        // (the line under it: not one elsewhere, nor the page's ground)
        assert_eq!(svg.matches("<path d=").count(), 1, "{svg}");
        let size = svg.split("viewBox=\"").nth(1).unwrap();
        let size: Vec<f64> = (size.split('"').next().unwrap().split(' '))
            .map(|n| n.parse().unwrap())
            .collect();
        assert!(size[0] > 14.0 && size[1] < 42.0, "{size:?}");
        assert!(size[2] < 17.0 && size[1] + size[3] >= 59.0, "{size:?}");
        assert_eq!(cut(page, &[Point::new(21.0, 50.0)]), None);
    }

    #[test]
    fn two_letters_of_a_bitmap_font_differ_though_their_headers_do_not() {
        let letter = |bits: &str| {
            let t = format!("10 0 0 0 8 8 d1 8 0 0 8 0 0 cm BI /W 8 /H 8 /BPC 1 /IM true /D [1 0] /F /AHx ID {bits}> EI");
            format!("<</Length {}>>stream\n{t}\nendstream", t.len())
        };
        let font = "<</Type/Font/Subtype/Type3/FontMatrix[.1 0 0 .1 0 0]/FontBBox[0 0 8 8]\
                    /FirstChar 97/LastChar 98/Widths[10 10]/Resources<<>>\
                    /Encoding<</Differences[97/a/b]>>/CharProcs<</a 6 0 R/b 7 0 R>>>>";
        let d = page(
            "BT /T 10 Tf 20 50 Td (aba) Tj ET",
            "/Font<</T 5 0 R>>",
            &[
                font,
                &letter("FF818181818181FF"),
                &letter("1818181818181818"),
            ],
        );
        assert_eq!(d.svg.matches("<image id").count(), 2, "{}", d.svg);
        assert_eq!(d.svg.matches("<use").count(), 3, "{}", d.svg);
    }

    #[test]
    fn what_is_beyond_this_writer_is_drawn_whole() {
        let shading = "/Shading<</S<</ShadingType 2/ColorSpace/DeviceRGB/Coords[0 0 200 0]\
                       /Function<</FunctionType 2/Domain[0 1]/C0[1 0 0]/C1[0 0 1]/N 1>>>>>>";
        let d = page("/S sh 0 0 10 10 re f", shading, &[]);
        assert!(
            d.svg.contains("Gradient") || d.svg.contains("<image"),
            "{}",
            d.svg
        );
        // …and the page's ink outside it is still there
        assert!(d.svg.contains("<path"), "{}", d.svg);
    }

    #[test]
    fn letters_of_a_line_share_its_height() {
        let d = page("BT /F 10 Tf 20 50 Td (abab) Tj 5 Ts (cc) Tj ET", HELV, &[]);
        assert_eq!(d.svg.matches("<use").count(), 6, "{}", d.svg);
        assert_eq!(
            d.svg.matches("<g transform=\"translate(0 ").count(),
            1,
            "{}",
            d.svg
        );
        assert_eq!(d.svg.matches("\" y=\"").count(), 1 + 2, "{}", d.svg);
        assert_eq!(d.svg.matches("<g").count(), d.svg.matches("</g>").count());
        assert_eq!(
            [0, 25, 26, 51, 52, 53, 103, 104, 2755].map(name).join(" "),
            "a z A Z aa ab aZ ba ZZ"
        );
    }

    #[test]
    fn an_outline_goes_from_point_to_point() {
        let of = |t: &str, n| path_data(&BezPath::from_svg(t).unwrap(), n);
        assert_eq!(
            of("M10 10L20 10L20 5L22 7ZM1 1L2 3", 0),
            "M10 10h10v-5l2 2zm-9-9l1 2"
        );
        assert_eq!(
            of("M0 0C1 2 3 4 5 6C6 5 8 9 9 9Q1 1 0 0", 1),
            "M0 0c1 2 3 4 5 6 1-1 3 3 4 3q-8-8-9-9"
        );
        // Rounded where it is, not step by step.
        assert_eq!(of("M0 0L.4 0L.8 0L1.2 0L1.6 0", 0), "M0 0l0 0h1l0 0h1");
        assert_eq!(
            of("M.25 -.25L.5 .5", 2),
            "M.25-.25l.25.75".replace(".25.75", ".25 .75")
        );
        // Whatever it is written as, it is the same outline.
        let mut long = BezPath::new();
        long.move_to((3.0, 4.0));
        for i in 0..200 {
            let f = i as f64;
            match i % 5 {
                0 => long.line_to((f * 1.37, f.sin() * 90.0)),
                1 => long.quad_to((f, 2.0), (f.cos() * 7.0, -f)),
                2 => long.curve_to((f, 1.0), (-f, 9.5), (f * 0.01, 0.01 * f)),
                3 => long.close_path(),
                _ => long.move_to((f, f)),
            }
        }
        let back = BezPath::from_svg(&path_data(&long, 3)).unwrap();
        assert_eq!(back.elements().len(), long.elements().len());
        let near = |a: Point, b: Point| a.distance(b) < 1e-3;
        for (a, b) in long.elements().iter().zip(back.elements()) {
            let same = match (*a, *b) {
                (PathEl::MoveTo(a), PathEl::MoveTo(b)) | (PathEl::LineTo(a), PathEl::LineTo(b)) => {
                    near(a, b)
                }
                (PathEl::QuadTo(a, p), PathEl::QuadTo(b, q)) => near(a, b) && near(p, q),
                (PathEl::CurveTo(a, p, c), PathEl::CurveTo(b, q, d)) => {
                    near(a, b) && near(p, q) && near(c, d)
                }
                (a, b) => a == b,
            };
            assert!(same, "{a:?} {b:?}");
        }
    }

    #[test]
    fn numbers_are_short_and_exact_enough() {
        let n = |x, places| {
            let mut s = String::from("1");
            num(&mut s, x, places);
            s[1..].to_string()
        };
        assert_eq!(n(1.5, 3), "1.5");
        assert_eq!(n(100.0, 0), "100");
        assert_eq!(n(100.0, 2), "100");
        assert_eq!(n(-0.0001, 3), "0");
        assert_eq!(places(Affine::scale(0.01)), 1);
        assert_eq!(places(Affine::scale(1000.0)), 6);
    }

    #[test]
    fn base64_is_the_standard_one() {
        for (b, t) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
        ] {
            assert_eq!(base64(b.as_bytes()), t);
        }
    }
}
