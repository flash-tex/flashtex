//! What the preview knows of the document it shows: its pages, what each
//! place on them was typed as, and TeX's messages.

use super::svg;
use super::talk::Marks;
use flashtex_display_list::border::{style, LinkBorder};
use flashtex_display_list::client::Event;
use flashtex_display_list::json::{obj, s, Json};
use flashtex_display_list::page::{flags, Dest, Item, Link, LinkKind, Page, NO_COLUMN};
use flashtex_display_list::resource::Sources;
use flashtex_display_list::sp_to_bp;
use hayro_svg::hayro_interpret::hayro_syntax::Pdf;
use hayro_svg::hayro_interpret::TransformExt;
use kurbo::{Affine, Point, Rect};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Something typed, where it is on its page (points of the PDF, y up).
struct Spot {
    span: u32,
    column: u16,
    x: f32,
    y: f32,
}

/// A page as the host last sent it: what is not in the PDF.
pub struct Held {
    /// The same for two pages that look the same.
    looks: String,
    /// The compile that sent it.
    sent: u64,
    /// The PDF's box: left, bottom, right, top.
    area: [f64; 4],
    spots: Vec<Spot>,
    links: Vec<Link>,
    borders: Vec<LinkBorder>,
    dests: Vec<Dest>,
}

/// What an incremental client keeps (docs/protocol/display-list-v3.md §5,
/// §6.4), as far as a preview needs it.
#[derive(Default, Clone)]
pub struct Kept {
    pages: BTreeMap<u32, Arc<Held>>,
    spans: Arc<HashMap<u32, (u32, u32)>>,
    files: Arc<HashMap<u32, PathBuf>>,
}

/// What one of the host's messages changes in what is kept.
pub enum Update {
    /// Nothing is kept from before.
    Afresh,
    Sources(Sources),
    Page(u32, Held),
    /// No more pages than this.
    Count(i64),
}

impl Update {
    pub fn of(e: &Event, compile: u64) -> Option<Update> {
        match e {
            Event::Started(j) => {
                (j.get("keep").and_then(Json::as_bool) != Some(true)).then_some(Update::Afresh)
            }
            Event::Sources(sources) => Some(Update::Sources(sources.clone())),
            Event::Page(p) => Some(Update::Page(p.index, held(p, compile))),
            Event::Pages(j) if j.get("complete").and_then(Json::as_bool) == Some(true) => {
                j.int_field("count").map(Update::Count)
            }
            Event::Done(j) if j.str_field("status") != Some("cancelled") => {
                j.int_field("pages").map(Update::Count)
            }
            _ => None,
        }
    }
}

impl Kept {
    /// In the order the messages came.
    pub fn apply(&mut self, u: Update) {
        match u {
            Update::Afresh => *self = Kept::default(),
            Update::Sources(sources) => {
                let files = Arc::make_mut(&mut self.files);
                files.extend(sources.files.into_iter().map(|(id, p)| (id, p.into())));
                let spans = Arc::make_mut(&mut self.spans);
                spans.extend(sources.spans.into_iter().map(|(n, f, l)| (n, (f, l))));
            }
            Update::Page(i, p) => {
                self.pages.insert(i, Arc::new(p));
            }
            Update::Count(n) => self.pages.retain(|&i, _| (i as i64) < n),
        }
    }

    pub fn len(&self) -> usize {
        self.pages.len()
    }

    /// How much of each page comes from each line of the sources.
    pub fn marks(&self) -> Vec<Marks> {
        let of = |p: &Arc<Held>| {
            let mut spans: HashMap<u32, usize> = HashMap::new();
            for s in &p.spots {
                *spans.entry(s.span).or_default() += 1;
            }
            let mut marks = Marks::new();
            for (span, n) in spans {
                let Some((file, line)) = self.spans.get(&span) else {
                    continue;
                };
                if let Some(file) = self.files.get(file) {
                    *marks.entry((file.clone(), *line)).or_default() += n;
                }
            }
            marks
        };
        self.pages.values().map(of).collect()
    }

    /// The file and line `(x, y)` of the page was typed in (the PDF's
    /// points), and the column when it is known.
    pub(crate) fn typed(&self, page: u32, at: Point) -> Option<(&Path, u32, Option<u16>)> {
        let p = self.pages.get(&page)?;
        // What is under the point, or the nearest to it: along the line
        // first (a click in the space after a word means the word).
        let away = |s: &Spot| {
            let (dx, dy) = (at.x - s.x as f64, at.y - s.y as f64);
            let across = if dx < 0.0 { -dx } else { (dx - 5.0).max(0.0) };
            let off = (dy - 7.0).max(-2.0 - dy).max(0.0);
            // (of letters as near, the one that starts last)
            across + 4.0 * off - 0.001 * s.x as f64
        };
        let best = p.spots.iter().min_by(|a, b| away(a).total_cmp(&away(b)))?;
        if away(best) > 60.0 {
            return None;
        }
        let (file, line) = self.spans.get(&best.span)?;
        let column = (best.column != NO_COLUMN).then_some(best.column);
        Some((self.files.get(file)?, *line, column))
    }

    /// Where on the pages line `line` of `file` shows: its letter nearest
    /// `column`, or the nearest line's that shows any.
    fn shown(&self, file: &Path, line: u32, column: usize) -> Option<(u32, Point)> {
        let near = |l: u32| line.abs_diff(l) * 2 + (l > line) as u32;
        let ids: Vec<u32> = (self.files.iter())
            .filter(|(_, f)| super::super::same_file(f, file))
            .map(|(id, _)| *id)
            .collect();
        let mut lines: HashMap<u32, u32> = HashMap::new();
        for (span, (f, l)) in self.spans.iter() {
            if ids.contains(f) && line.abs_diff(*l) <= 12 {
                lines.insert(*span, near(*l));
            }
        }
        let mut best: Option<((u32, usize), u32, &Spot)> = None;
        for (i, p) in &self.pages {
            for spot in &p.spots {
                let Some(far) = lines.get(&spot.span) else {
                    continue;
                };
                let off = if *far == 0 && spot.column != NO_COLUMN {
                    column.abs_diff(spot.column as usize)
                } else {
                    0
                };
                if best.as_ref().is_none_or(|(b, ..)| (*far, off) < *b) {
                    best = Some(((*far, off), *i, spot));
                }
            }
        }
        best.map(|(_, i, s)| (i, Point::new(s.x as f64, s.y as f64)))
    }
}

fn held(p: &Page, compile: u64) -> Held {
    let [left, bottom, _, top] = p.pdf_box;
    let (mut span, mut forms) = (0, false);
    let mut spots = Vec::new();
    let mut put = |span: u32, column: u16, x: f64, y: f64| {
        if span != 0 {
            let (x, y) = (x as f32, y as f32);
            spots.push(Spot { span, column, x, y });
        }
    };
    for item in &p.items {
        match item {
            Item::Span(n) => span = *n,
            Item::Glyph { x, y, col, .. } => {
                put(span, *col, left + sp_to_bp(*x), top - sp_to_bp(*y))
            }
            // A picture: enough places in it that a click finds one.
            Item::Image { matrix, .. } => {
                let m = Affine::new(p.matrix(*matrix));
                let across = (m.as_coeffs()[0].hypot(m.as_coeffs()[1]) / 20.0).clamp(1.0, 40.0);
                let up = (m.as_coeffs()[2].hypot(m.as_coeffs()[3]) / 9.0).clamp(1.0, 80.0);
                for i in 0..=across as u32 {
                    for j in 0..=up as u32 {
                        let q = m * Point::new(i as f64 / across, j as f64 / up);
                        put(span, NO_COLUMN, left + q.x, bottom + q.y);
                    }
                }
            }
            Item::Form { .. } | Item::SoftMask { .. } => forms = true,
            _ => {}
        }
    }
    let mut looks: String = p.hash[..12].iter().map(|b| format!("{b:02x}")).collect();
    // (the hash has a form's number, not what the form draws; and a stream
    // the display list cannot say all of may differ in what it left out)
    if forms || p.flags & flags::INCOMPLETE != 0 {
        looks.push_str(&format!("-{compile}"));
    }
    Held {
        looks,
        sent: compile,
        area: p.pdf_box,
        spots,
        links: p.links.clone(),
        borders: p.link_borders.clone(),
        dests: p.dests.clone(),
    }
}

/// A page of the PDF being shown.
#[derive(Clone)]
pub struct Shown {
    pub w: f64,
    pub h: f64,
    pub looks: String,
    pub sent: u64,
    /// From the PDF's points to the shown page's.
    to_page: Affine,
}

/// One of TeX's messages, and where.
#[derive(Clone, PartialEq)]
pub struct Message {
    pub error: bool,
    /// Only a line or a page that did not fill well.
    pub fit: bool,
    pub text: String,
    pub detail: String,
    /// The host's name for its kind: `tex/undefined-control-sequence`.
    pub code: String,
    /// The file as TeX names it, the line, the byte column in it.
    pub place: Option<(PathBuf, u32, Option<usize>)>,
    /// The byte column where what it is about ends.
    pub until: Option<usize>,
}

/// The document as the browsers see it.
#[derive(Default)]
pub struct Doc {
    /// What the host counts on.
    pub kept: Kept,
    /// The same for the pages shown: after a compile that made none, those
    /// are still there to click on.
    seen: Kept,
    pub pdf: Option<Arc<Pdf>>,
    pub pages: Vec<Shown>,
}

impl Doc {
    /// Shows the PDF a compile made; `false` when it is not the pages the
    /// host told of (another compile is writing it: that one will be shown).
    pub fn show(&mut self, bytes: Vec<u8>) -> bool {
        let Ok(pdf) = Pdf::new(bytes) else {
            return false;
        };
        let pages: Vec<Shown> = (pdf.pages().iter().zip(self.kept.pages.values()))
            .map(|(p, k)| {
                let (w, h) = svg::size(p);
                Shown {
                    w,
                    h,
                    looks: k.looks.clone(),
                    sent: k.sent,
                    to_page: p.initial_transform(true).to_kurbo(),
                }
            })
            .collect();
        if pages.len() != pdf.pages().len() || pages.len() != self.kept.len() {
            return false;
        }
        self.seen = self.kept.clone();
        self.pages = pages;
        self.pdf = Some(Arc::new(pdf));
        true
    }

    /// Where a place on a shown page was typed.
    pub fn typed(&self, page: usize, x: f64, y: f64) -> Option<(PathBuf, u32, Option<u16>)> {
        let at = self.pages.get(page)?.to_page.inverse() * Point::new(x, y);
        let (file, line, column) = self.seen.typed(page as u32, at)?;
        Some((file.to_path_buf(), line, column))
    }

    /// The place on a shown page of what was typed there.
    pub fn shown(&self, file: &Path, line: u32, column: usize) -> Option<(usize, f64, f64)> {
        let (page, at) = self.seen.shown(file, line, column)?;
        let at = self.pages.get(page as usize)?.to_page * at;
        Some((page as usize, at.x, at.y))
    }

    /// The letters typed between two places (a line, a byte column) of a
    /// file: the first page that has them, and where each starts on it.
    pub fn letters(
        &self,
        file: &Path,
        from: (u32, usize),
        to: (u32, usize),
    ) -> Option<(usize, Vec<Point>)> {
        let k = &self.seen;
        let ids: Vec<u32> = (k.files.iter())
            .filter(|(_, f)| super::super::same_file(f, file))
            .map(|(id, _)| *id)
            .collect();
        let line = |s: &Spot| {
            let (f, l) = k.spans.get(&s.span)?;
            (ids.contains(f) && (from.0..=to.0).contains(l)).then_some(*l)
        };
        let within = |s: &Spot| {
            line(s).is_some_and(|l| {
                s.column != NO_COLUMN && (from..to).contains(&(l, s.column as usize))
            })
        };
        let (page, held) = (k.pages.iter()).find(|(_, p)| p.spots.iter().any(within))?;
        let to_page = self.pages.get(*page as usize)?.to_page;
        let letters = held.spots.iter().filter(|s| within(s));
        let at = |s: &Spot| to_page * Point::new(s.x as f64, s.y as f64);
        Some((*page as usize, letters.map(at).collect()))
    }

    /// Where link `n` of a page goes in the document: a page and a height on it.
    pub fn target(&self, page: usize, n: usize) -> Option<(usize, f64)> {
        let link = self.seen.pages.get(&(page as u32))?.links.get(n)?;
        match link.kind {
            LinkKind::GotoName | LinkKind::GotoNum => {
                self.destination(link.kind == LinkKind::GotoName, &link.data)
            }
            LinkKind::GotoPage => {
                let data = String::from_utf8_lossy(&link.data).into_owned();
                let n: usize = data.split_whitespace().next()?.parse().ok()?;
                let p = n.checked_sub(1)?;
                self.height(p, self.seen.pages.get(&(p as u32))?.area[3])
            }
            _ => None,
        }
    }

    /// Where the destination called `name` is.
    pub fn named(&self, name: &[u8]) -> Option<(usize, f64)> {
        self.destination(true, name)
    }

    fn destination(&self, named: bool, name: &[u8]) -> Option<(usize, f64)> {
        let (to, top) = (self.seen.pages.iter()).find_map(|(i, p)| {
            let d = (p.dests.iter()).find(|d| d.named == named && d.name == name)?;
            // (a destination that says no height: the page's top)
            let top = matches!(d.kind, 0 | 2 | 5 | 7).then(|| p.area[3] - sp_to_bp(d.rect[1]));
            Some((*i as usize, top.unwrap_or(p.area[3])))
        })?;
        self.height(to, top)
    }

    /// A height on a page, from its top as shown.
    fn height(&self, to: usize, top: f64) -> Option<(usize, f64)> {
        let to_page = self.pages.get(to)?.to_page;
        Some((to, (to_page * Point::new(0.0, top)).y.max(0.0)))
    }

    /// The words and links of a page, for the browser to put over it.
    pub fn over(&self, page: usize, rows: &[svg::Row]) -> Option<Json> {
        let (shown, held) = (self.pages.get(page)?, self.seen.pages.get(&(page as u32))?);
        let round = |v: f64| Json::Num((v * 100.0).round() / 100.0);
        let rows = rows
            .iter()
            .map(|r| {
                let last = &r.words[r.words.len() - 1];
                let text: Vec<&str> = r.words.iter().map(|w| w.2.as_str()).collect();
                let from = r.words[0].0;
                let (sin, cos) = r.turn.to_radians().sin_cos();
                Json::Arr(vec![
                    round(r.x + from * cos),
                    round(r.y + from * sin),
                    round(r.turn),
                    round(r.size),
                    round(last.0 + last.1 - from),
                    s(text.join(" ")),
                ])
            })
            .collect();
        let none = LinkBorder::none();
        let links = held
            .links
            .iter()
            .enumerate()
            .filter_map(|(n, l)| {
                let [x0, y0, x1, y1] = l.rect.map(sp_to_bp);
                let r = Rect::new(
                    held.area[0] + x0,
                    held.area[3] - y0,
                    held.area[0] + x1,
                    held.area[3] - y1,
                );
                let r = shown.to_page.transform_rect_bbox(r);
                let b = held.borders.get(n).unwrap_or(&none);
                // (a border's middle is on the rectangle's edge)
                let out = if b.visible() { b.width / 2.0 } else { 0.0 };
                let r = r.inflate(out, out);
                let to = match l.kind {
                    LinkKind::Uri => s(web(&l.data)?),
                    LinkKind::GotoName | LinkKind::GotoNum | LinkKind::GotoPage
                        if l.file.is_empty() =>
                    {
                        Json::Int(n as i64)
                    }
                    _ => return None,
                };
                Some(Json::Arr(vec![
                    round(r.x0),
                    round(r.y0),
                    round(r.width()),
                    round(r.height()),
                    to,
                    s(border(b)),
                ]))
            })
            .collect();
        Some(obj([
            ("rows", Json::Arr(rows)),
            ("links", Json::Arr(links)),
        ]))
    }
}

/// A link's address, when it is one a browser may follow from here (no
/// `javascript:` or `file:`).
fn web(uri: &[u8]) -> Option<String> {
    let u = String::from_utf8_lossy(uri).into_owned();
    let scheme = u.split_once(':')?.0.to_ascii_lowercase();
    ["http", "https", "mailto"]
        .contains(&scheme.as_str())
        .then_some(u)
}

/// The border a viewer draws round a link, as CSS.
fn border(b: &LinkBorder) -> String {
    if !b.visible() {
        return String::new();
    }
    let c = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let (r, g, bl) = match b.color.as_slice() {
        [g] => (c(*g), c(*g), c(*g)),
        [r, g, b] => (c(*r), c(*g), c(*b)),
        [cy, m, y, k] => (
            c((1.0 - cy) * (1.0 - k)),
            c((1.0 - m) * (1.0 - k)),
            c((1.0 - y) * (1.0 - k)),
        ),
        _ => return String::new(),
    };
    let how = if b.style == style::DASHED {
        "dashed"
    } else {
        "solid"
    };
    let side = if b.style == style::UNDERLINE {
        "border-bottom"
    } else {
        "border"
    };
    format!("{side}:{:.2}px {how} rgb({r},{g},{bl})", b.width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_are_followed() {
        assert_eq!(
            web(b"https://a.example/x").as_deref(),
            Some("https://a.example/x")
        );
        assert!(web(b"mailto:a@b.example").is_some());
        for bad in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "JavaScript:x",
            "data:text/html,x",
            "x",
        ] {
            assert_eq!(web(bad.as_bytes()), None, "{bad}");
        }
    }

    #[test]
    fn a_links_border_is_css() {
        let mut b = LinkBorder {
            width: 1.0,
            style: style::SOLID,
            dash: vec![],
            color: vec![1.0, 0.0, 0.0],
        };
        assert_eq!(border(&b), "border:1.00px solid rgb(255,0,0)");
        b.style = style::UNDERLINE;
        b.color = vec![0.0, 1.0, 1.0, 0.0];
        assert_eq!(border(&b), "border-bottom:1.00px solid rgb(255,0,0)");
        assert_eq!(border(&LinkBorder::none()), "");
    }
}
