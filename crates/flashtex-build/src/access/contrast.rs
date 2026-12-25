//! Text that is hard to read against what is behind it, as WCAG 2 counts it
//! (success criterion 1.4.3): the contrast of the two colours is from 1 to
//! 21, and text needs 4.5, large text 3.
//!
//! The page is read as a viewer draws it. What is behind a letter is the
//! last filled shape that covers its middle, else the white page. Where that
//! is a picture, a shading or a mix the text is not judged: no one colour
//! says how it is to be read.

use hayro_svg::hayro_interpret::font::Glyph;
use hayro_svg::hayro_interpret::hayro_cmap::BfString;
use hayro_svg::hayro_interpret::hayro_syntax::page::Page;
use hayro_svg::hayro_interpret::hayro_syntax::Pdf;
use hayro_svg::hayro_interpret::{
    interpret_page, BlendMode, CacheKey, ClipPath, Context, Device, FillRule, GlyphDrawMode, Image,
    InterpreterCache, InterpreterSettings, Paint, PathDrawMode, SoftMask, TransformExt,
};
use kurbo::{Affine, BezPath, Point, Rect, Shape};
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;

/// From 0 to 1, and how opaque.
type Color = [f64; 4];
type Rgb = [u8; 3];

/// A shape something was painted in, on the page.
struct Shaped {
    path: BezPath,
    rule: FillRule,
    /// Holds all of it.
    area: Rect,
}

impl Shaped {
    fn new(path: BezPath, rule: FillRule) -> Shaped {
        let area = path.bounding_box();
        Shaped { path, rule, area }
    }

    fn covers(&self, p: Point) -> bool {
        if !self.area.contains(p) {
            return false;
        }
        match self.rule {
            FillRule::NonZero => self.path.winding(p) != 0,
            FillRule::EvenOdd => self.path.winding(p) % 2 != 0,
        }
    }
}

struct Fill {
    shape: Shaped,
    within: Vec<Rc<Shaped>>,
    /// None: no one colour.
    color: Option<Color>,
}

struct Letter {
    /// Its middle.
    at: Point,
    /// Where it starts, and ends.
    from: Point,
    to: Point,
    size: f64,
    text: String,
    color: Rgb,
    behind: Rgb,
}

#[derive(Default)]
struct Reader {
    fills: Vec<Fill>,
    clips: Vec<Rc<Shaped>>,
    /// What is drawn now is mixed with what is there: by a mask, a blend
    /// mode, or the groups it is in.
    masked: bool,
    blended: bool,
    groups: Vec<bool>,
    letters: Vec<Letter>,
    /// The box of each font's letter, by its key: a page has few of them.
    boxes: HashMap<u128, Rect>,
}

impl Reader {
    fn mixed(&self) -> bool {
        self.masked || self.blended || self.groups.contains(&true)
    }

    fn solid(&self, p: &Paint) -> Option<Color> {
        match p {
            Paint::Color(c) if !self.mixed() => {
                Some(c.to_rgba().to_rgba8().map(|v| v as f64 / 255.0))
            }
            _ => None,
        }
    }

    fn fill(&mut self, path: BezPath, rule: FillRule, color: Option<Color>) {
        let shape = Shaped::new(path, rule);
        // (lines, and the dots of a plot: no text stands on them)
        if shape.area.width().min(shape.area.height()) < 2.0 {
            return;
        }
        // What it covers is not seen any more.
        if color.is_some_and(|c| c[3] == 1.0) && self.clips.is_empty() {
            self.letters.retain(|l| !shape.covers(l.at));
        }
        self.fills.push(Fill {
            shape,
            within: self.clips.clone(),
            color,
        });
    }

    fn behind(&self, p: Point) -> Option<[f64; 3]> {
        let mut over: Vec<Color> = Vec::new();
        for f in self.fills.iter().rev() {
            if !f.shape.covers(p) || !f.within.iter().all(|c| c.covers(p)) {
                continue;
            }
            let c = f.color?;
            over.push(c);
            if c[3] == 1.0 {
                break;
            }
        }
        Some((over.iter().rev()).fold([1.0; 3], |under, c| laid(*c, under)))
    }
}

/// A colour over another.
fn laid(c: Color, under: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| c[i] * c[3] + under[i] * (1.0 - c[3]))
}

fn rgb(c: [f64; 3]) -> Rgb {
    c.map(|v| (v * 255.0).round() as u8)
}

impl<'a> Device<'a> for Reader {
    fn set_soft_mask(&mut self, mask: Option<SoftMask<'a>>) {
        self.masked = mask.is_some();
    }

    fn set_blend_mode(&mut self, mode: BlendMode) {
        self.blended = mode != BlendMode::Normal;
    }

    fn draw_path(&mut self, path: &BezPath, t: Affine, paint: &Paint<'a>, mode: &PathDrawMode) {
        match mode {
            PathDrawMode::Fill(rule) => {
                let color = self.solid(paint);
                self.fill(t * path, *rule, color);
            }
            // (a line as thick as a letter is high: where it goes exactly
            // is not worked out)
            PathDrawMode::Stroke(s) => {
                let pen = s.line_width as f64 * t.determinant().abs().sqrt();
                if pen >= 4.0 {
                    let area = (t * path).bounding_box().inflate(pen / 2.0, pen / 2.0);
                    self.fill(area.to_path(0.1), FillRule::NonZero, None);
                }
            }
        }
    }

    fn push_clip_path(&mut self, clip: &ClipPath) {
        (self.clips).push(Rc::new(Shaped::new(clip.path.clone(), clip.fill)));
    }

    fn pop_clip_path(&mut self) {
        self.clips.pop();
    }

    fn push_transparency_group(&mut self, opacity: f32, mask: Option<SoftMask<'a>>, m: BlendMode) {
        (self.groups).push(opacity < 1.0 || mask.is_some() || m != BlendMode::Normal);
    }

    fn pop_transparency_group(&mut self) {
        self.groups.pop();
    }

    fn draw_glyph(
        &mut self,
        glyph: &Glyph<'a>,
        t: Affine,
        glyph_t: Affine,
        paint: &Paint<'a>,
        mode: &GlyphDrawMode,
    ) {
        if matches!(mode, GlyphDrawMode::Invisible) {
            return;
        }
        let Some(ink) = self.solid(paint) else {
            return;
        };
        // (most letters are: dark, on the bare page)
        if self.fills.is_empty() && contrast(rgb(laid(ink, [1.0; 3])), [255; 3]) >= needs(false) {
            return;
        }
        // (its em is 1000)
        let m = t * glyph_t;
        let c = m.as_coeffs();
        let size = 1000.0 * c[2].hypot(c[3]);
        let (middle, wide, text) = match glyph {
            Glyph::Outline(g) => {
                let key = g.identifier().cache_key();
                let area = *(self.boxes.entry(key)).or_insert_with(|| g.outline().bounding_box());
                if area.area() == 0.0 {
                    return;
                }
                let wide = g.advance_width().unwrap_or(500.0) as f64;
                (area.center(), wide, g.as_unicode())
            }
            Glyph::Type3(g) => (Point::new(250.0, 250.0), 500.0, g.as_unicode()),
        };
        let text = match text {
            Some(BfString::Char(c)) => c.to_string(),
            Some(BfString::String(s)) => s,
            None => return,
        };
        let at = m * middle;
        if !(size.is_finite() && self.clips.iter().all(|c| c.covers(at))) {
            return;
        }
        let Some(behind) = self.behind(at) else {
            return;
        };
        self.letters.push(Letter {
            at,
            from: m * Point::ZERO,
            to: m * Point::new(wide, 0.0),
            size,
            text,
            color: rgb(laid(ink, behind)),
            behind: rgb(behind),
        });
    }

    fn draw_image(&mut self, image: Image<'a, '_>, t: Affine) {
        let area = Rect::new(0.0, 0.0, image.width() as f64, image.height() as f64);
        self.fill(t * area.to_path(0.1), FillRule::NonZero, None);
    }
}

/// Text that is hard to read, on a page (from 1).
#[derive(Debug, PartialEq)]
pub struct Faint {
    pub page: usize,
    /// Some of its words.
    text: String,
    color: Rgb,
    behind: Rgb,
    large: bool,
}

impl Faint {
    /// What to say of it; `first` is where this was seen first.
    pub fn message(&self, first: &Faint) -> String {
        let need = needs(self.large);
        let better = near(self.color, self.behind, need);
        format!(
            "\u{201c}{}\u{201d} is {} on {}, a contrast of {:.1} to 1, and {} text needs {need}{}",
            first.text,
            name(self.color),
            name(self.behind),
            // (4.49 is not 4.5)
            (contrast(self.color, self.behind) * 10.0).floor() / 10.0,
            if self.large { "large" } else { "small" },
            better.map_or(String::new(), |c| format!(": {} has it", name(c))),
        )
    }

    pub fn like(&self, other: &Faint) -> bool {
        (self.color, self.behind, self.large) == (other.color, other.behind, other.large)
    }
}

fn needs(large: bool) -> f64 {
    if large {
        3.0
    } else {
        4.5
    }
}

fn luminance(c: Rgb) -> f64 {
    let [r, g, b] = c.map(|v| match v as f64 / 255.0 {
        v if v <= 0.04045 => v / 12.92,
        v => ((v + 0.055) / 1.055).powf(2.4),
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// WCAG's contrast ratio: 1 (the same) to 21 (black on white).
fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The nearest shade of `c` that can be read on `behind`: darker where it is
/// darker already, else lighter. None: there is none, or `c` is no shade.
fn near(c: Rgb, behind: Rgb, need: f64) -> Option<Rgb> {
    let end = match luminance(c) < luminance(behind) {
        true => 0.0,
        false => 255.0,
    };
    (1..=100).find_map(|n| {
        let part = n as f64 / 100.0;
        let shade = c.map(|v| (v as f64 + (end - v as f64) * part).round() as u8);
        (contrast(shade, behind) >= need).then_some(shade)
    })
}

fn name(c: Rgb) -> String {
    match c {
        [0, 0, 0] => "black".into(),
        [255, 255, 255] => "white".into(),
        [r, g, b] => format!("#{r:02x}{g:02x}{b:02x}"),
    }
}

/// The text of a PDF that is hard to read: once a page for each pair of
/// colours.
pub fn faint(pdf: Vec<u8>) -> Vec<Faint> {
    let Ok(pdf) = Pdf::new(pdf) else {
        return Vec::new();
    };
    // (fonts are read once, not once a page)
    let read = InterpreterCache::new();
    let mut r = Reader::default();
    let mut out = Vec::new();
    for (n, page) in pdf.pages().iter().enumerate() {
        r = Reader {
            boxes: std::mem::take(&mut r.boxes),
            ..Reader::default()
        };
        // (a figure may be anything: one that cannot be read is not judged)
        let on = || on(page, n + 1, &read, &mut r);
        out.extend(catch_unwind(AssertUnwindSafe(on)).unwrap_or_default());
    }
    out
}

fn on<'a>(
    page: &'a Page<'a>,
    number: usize,
    read: &InterpreterCache<'a>,
    r: &mut Reader,
) -> Vec<Faint> {
    let (w, h) = page.render_dimensions();
    let area = Rect::new(0.0, 0.0, w as f64, h as f64);
    let mut context = Context::new(
        page.initial_transform(true).to_kurbo(),
        area,
        read,
        page.xref(),
        InterpreterSettings::default(),
    );
    interpret_page(page, &mut context, r);
    let mut out: Vec<Faint> = Vec::new();
    // The last letter that was put into each.
    let mut last: Vec<usize> = Vec::new();
    for (i, l) in r.letters.iter().enumerate() {
        // (bold text counts as large from 14 points, and which font is bold
        // is not known here: so all text does)
        let large = l.size >= 13.95;
        // What has the colour of the page is hidden on purpose.
        if l.color == l.behind || contrast(l.color, l.behind) >= needs(large) {
            continue;
        }
        // A watermark is no text to read.
        let (dx, dy) = ((l.to.x - l.from.x).abs(), (l.to.y - l.from.y).abs());
        if !area.contains(l.at) || l.size > 40.0 && dx.min(dy) > 0.05 * dx.max(dy) {
            continue;
        }
        let f = Faint {
            page: number,
            text: l.text.clone(),
            color: l.color,
            behind: l.behind,
            large,
        };
        match out.iter().position(|o| o.like(&f)) {
            Some(n) => {
                let before = &r.letters[last[n]];
                if before.to.distance(l.from) > 0.15 * l.size {
                    out[n].text.push(' ');
                }
                out[n].text.push_str(&l.text);
                last[n] = i;
            }
            None => {
                out.push(f);
                last.push(i);
            }
        }
    }
    // (a bullet or a dot is no text)
    out.retain(|f| f.text.chars().any(char::is_alphanumeric));
    for f in &mut out {
        f.text = some(&f.text);
    }
    out
}

/// The first words of a text.
fn some(text: &str) -> String {
    const MOST: usize = 40;
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let Some((cut, _)) = text.char_indices().nth(MOST) else {
        return text;
    };
    let cut = text[..cut].rfind(' ').unwrap_or(cut);
    format!("{}\u{2026}", &text[..cut])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is found on a 200 by 100 page with this content.
    fn found(content: &str) -> Vec<(String, String, String)> {
        let objects = [
            "<</Type/Catalog/Pages 2 0 R>>".to_string(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".into(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 4 0 R/Resources<</ExtGState<</H<</ca .5>>/M<</BM/Multiply>>>>/Font<</F<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>>>>>>>".into(),
            format!("<</Length {}>>stream\n{content}\nendstream", content.len()),
        ];
        let mut pdf = String::from("%PDF-1.4\n");
        let mut at = Vec::new();
        for (i, o) in objects.iter().enumerate() {
            at.push(pdf.len());
            pdf.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1));
        }
        let xref = pdf.len();
        pdf.push_str("xref\n0 5\n0000000000 65535 f \n");
        for a in &at {
            pdf.push_str(&format!("{a:010} 00000 n \n"));
        }
        pdf.push_str(&format!(
            "trailer<</Root 1 0 R/Size 5>>\nstartxref\n{xref}\n%%EOF\n"
        ));
        (faint(pdf.into_bytes()).into_iter())
            .map(|f| (f.text, name(f.color), name(f.behind)))
            .collect()
    }

    fn says(content: &str) -> String {
        let all: Vec<String> = (found(content).into_iter())
            .map(|(t, a, b)| format!("{t}: {a} on {b}"))
            .collect();
        all.join("; ")
    }

    #[test]
    fn the_numbers_are_wcags() {
        let about = |a, b, r: f64| assert!((contrast(a, b) - r).abs() < 0.005, "{a:?} {b:?}");
        about([0; 3], [255; 3], 21.0);
        about([119; 3], [255; 3], 4.48);
        about([255, 0, 0], [255; 3], 4.0);
        about([255; 3], [0, 255, 0], 1.37);
        // The nearest that will do does, and the one before it does not.
        assert_eq!(near([119; 3], [255; 3], 4.5), Some([118; 3]));
        let c = near([0, 255, 0], [255; 3], 4.5).unwrap();
        assert!(c[0] == 0 && c[2] == 0 && (4.5..4.7).contains(&contrast(c, [255; 3])));
        // On a dark ground it is a lighter one.
        assert!(near([90; 3], [20; 3], 4.5).unwrap()[0] > 90);
        // White cannot be whiter: the ground is what to change.
        assert_eq!(near([255; 3], [255, 128, 0], 4.5), None);
    }

    #[test]
    fn text_is_read_against_what_is_behind_it() {
        let t = "BT /F 10 Tf 20 50 Td (Some words) Tj ET";
        assert_eq!(says(t), "");
        assert_eq!(says(&format!(".7 g {t}")), "Some words: #b3b3b3 on white");
        // White on a dark box, on a pale one, and beside one.
        let on = |b: &str, area: &str| says(&format!("{b} g {area} re f 1 g {t}"));
        assert_eq!(on("0", "10 40 100 30"), "");
        assert_eq!(on(".8", "10 40 100 30"), "Some words: white on #cccccc");
        assert_eq!(on(".8", "10 80 100 10"), ""); // (hidden on purpose)
                                                  // The last box counts, and only where its clip lets it be seen.
        assert_eq!(
            says(&format!(
                "0 g 0 0 200 100 re f .9 g 10 40 100 30 re f 1 g {t}"
            )),
            "Some words: white on #e6e6e6"
        );
        assert_eq!(
            says(&format!(
                "0 g 0 0 200 100 re f q 0 0 5 5 re W n .9 g 10 40 100 30 re f Q 1 g {t}"
            )),
            ""
        );
        // What is under a box is not seen.
        assert_eq!(says(&format!(".7 g {t} 1 g 10 40 100 30 re f")), "");
    }

    #[test]
    fn see_through_colours_are_what_they_look_like() {
        let t = "BT /F 10 Tf 20 50 Td (Some words) Tj ET";
        assert_eq!(says(&format!("/H gs {t}")), "Some words: #7f7f7f on white");
        assert_eq!(
            says(&format!("q /H gs 0 g 10 40 100 30 re f Q 1 g {t}")),
            "Some words: white on #7f7f7f"
        );
        // A mix that is not worked out is not judged.
        assert_eq!(says(&format!("/M gs .7 g {t}")), "");
    }

    #[test]
    fn only_text_to_read_counts() {
        let t = |size: u32, m: &str, s: &str| {
            says(&format!(".55 g BT /F {size} Tf {m} 30 30 Tm ({s}) Tj ET"))
        };
        assert_eq!(t(10, "1 0 0 1", "Words"), "Words: #8c8c8c on white");
        // Large text may be paler.
        assert_eq!(t(18, "1 0 0 1", "Words"), "");
        assert_eq!(t(10, "1 0 0 1", "***"), "");
        let mark = |g: &str| format!("{g} g BT /F 50 Tf .7 .7 -.7 .7 30 10 Tm (DRAFT) Tj ET");
        assert_eq!(says(&mark(".8")), "");
        assert_eq!(some("one two"), "one two");
        assert_eq!(
            some("a sentence that is longer than what a line can show"),
            "a sentence that is longer than what a\u{2026}"
        );
    }

    #[test]
    fn what_is_no_pdf_has_nothing() {
        assert_eq!(faint(b"%PDF-1.4 nothing".to_vec()), []);
    }
}
