//! The typeset words of a document, in reading order, from its display
//! list (display-list-v3 §4–5): what `flashtex diff` compares.
//!
//! A glyph is a font and a code at an exact position (§4.2, the PDF's);
//! the font's encoding names it (§5.1, `glyphs`) and the PDF's `/Widths`
//! say where it ends. Glyphs are taken in painting order, which is TeX's
//! reading order (a page's head, its body column by column, footnotes,
//! foot), grouped into lines by their baselines and into words by the
//! gaps between them: a gap wider than 0.15 em is a space (TeX's
//! interword space shrinks to 0.22 em at most, kerns stay under 0.1 em), a
//! sub- or superscript is a word of its own. A line set sideways or upside
//! down (`\rotatebox`, a plot's axis label, vertical Chinese or Japanese)
//! is read the same way, along the direction it runs in. Then:
//!
//! - an OT1 accent drawn over its letter (`\'e`) is that letter with a
//!   combining mark, so it reads as `é` does in T1;
//! - a word hyphenated at a line's (or a page's) end is joined with the
//!   rest on the next line, so re-hyphenation is no change, and a word's
//!   hyphens are not part of what is compared ("co-author" = "coauthor");
//! - the page's furniture is left out: its first line when it is the
//!   topmost and its last when it is the lowest, if the line holds the
//!   page's number or recurs at the same height on other pages (digits
//!   aside) — running heads, page numbers, a beamer footline — so a change
//!   of pagination is no change of text;
//! - an included image is one word of its own, `[image: file]`, compared by
//!   the file's content (SHA-256), page and drawn size;
//! - an ideograph or kana (Chinese and Japanese have no spaces) is a word
//!   of its own, glued to its neighbours, so a changed character is one;
//! - a run of right-to-left words (painted in visual order, left to right)
//!   is turned into reading order.
//!
//! In Unicode mode the glyphs come from the PDF instead (`pdftext`); from
//! the glyphs on (`finish`) both modes are the same.

use super::glyphs;
use super::pdfdoc::FontMetrics;
use flashtex_display_list::json::Json;
use flashtex_display_list::page::{Item, Page};
use flashtex_display_list::resource::Font;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Scaled points per big point (display-list-v3 §4.2).
const SP_PER_BP: f64 = 65781.76;

/// What one export compile sent: its fonts' encodings, images, pages and
/// forms (font programs are dropped as they come).
#[derive(Default)]
pub struct Capture {
    pub fonts: HashMap<u16, FontInfo>,
    pub images: HashMap<u32, Json>,
    pub pages: Vec<Page>,
    pub forms: HashMap<u32, Page>,
}

pub struct FontInfo {
    pub pdf_name: String,
    pub names: Vec<Option<String>>,
}

impl Capture {
    pub fn font(&mut self, f: Font) {
        let names = (0..256u16)
            .map(|c| f.glyph_name(c).map(String::from))
            .collect();
        let pdf_name = f
            .info
            .str_field("pdf_name")
            .map(String::from)
            .unwrap_or_else(|| format!("F{}", f.id));
        self.fonts.insert(f.id, FontInfo { pdf_name, names });
    }

    /// A page; one sent again (the same index: a later, completed copy)
    /// replaces the earlier one.
    pub fn page(&mut self, p: Page) {
        match self.pages.iter_mut().rev().find(|q| q.index == p.index) {
            Some(q) => *q = p,
            None => self.pages.push(p),
        }
    }

    pub fn image(&mut self, j: Json) {
        if let Some(id) = j.int_field("id") {
            self.images.insert(id as u32, j);
        }
    }
}

/// A rectangle on a page: left, top, right, bottom, in points from the
/// page's top-left corner (y down).
pub type Rect = [f64; 4];

/// One word of the document.
#[derive(Clone, Debug)]
pub struct Word {
    /// As shown: the glyphs' text.
    pub text: String,
    /// What is compared.
    pub key: String,
    /// 0-based page.
    pub page: u32,
    /// Its glyphs' extent, one rectangle per line (two for a word
    /// hyphenated across lines).
    pub rects: Vec<(u32, Rect)>,
    pub image: Option<String>,
    /// No space before it: punctuation, a sub- or superscript.
    pub glued: bool,
}

/// Words as text, spaced as they were typeset.
pub fn join(ws: &[&Word]) -> String {
    let mut s = String::new();
    for (i, w) in ws.iter().enumerate() {
        if i > 0 && !w.glued {
            s.push(' ');
        }
        s.push_str(&w.text);
    }
    s
}

/// A document's words, and what extracting them noticed.
#[derive(Default)]
pub struct Doc {
    pub words: Vec<Word>,
    /// Each page's box height (bp): y in PDF space is `height - top`.
    pub heights: Vec<f64>,
    /// Lines left out as running heads, feet and page numbers.
    pub furniture: usize,
    /// Glyphs whose font had no width in the PDF (an estimate was used).
    pub unmeasured: usize,
    /// Glyphs with no Unicode text in the PDF (Unicode mode; compared by
    /// font and code).
    pub unmapped: usize,
    /// Words broken at a column's or a page's end whose rest is not on the
    /// next line: each one's index and the words that may be its rest.
    pub pending: Vec<(usize, Vec<usize>)>,
}

impl Doc {
    /// Joins each word broken across a float, a footnote or a page's head
    /// with its rest: the first candidate that makes a word `known` (one
    /// of either version's), else the first.
    pub fn resolve(&mut self, known: &HashSet<String>) {
        let mut gone = vec![false; self.words.len()];
        for (f, cands) in std::mem::take(&mut self.pending) {
            let stem: String = self.words[f].text.trim_end_matches('-').to_string();
            let free: Vec<usize> = cands.into_iter().filter(|&c| !gone[c] && c != f).collect();
            let pick = free
                .iter()
                .copied()
                .find(|&c| known.contains(&key_of(&format!("{stem}{}", self.words[c].text))))
                .or(free.first().copied());
            let Some(c) = pick else { continue };
            gone[c] = true;
            let rest = self.words[c].clone();
            let w = &mut self.words[f];
            w.text = format!("{stem}{}", rest.text);
            w.key = key_of(&w.text);
            w.rects.extend(rest.rects);
        }
        if gone.iter().any(|&g| g) {
            let mut i = 0;
            self.words.retain(|_| {
                i += 1;
                !gone[i - 1]
            });
        }
    }
}

/// Which way a glyph's line runs on the page: right, as text does, or
/// turned by a quarter or two.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Turn {
    #[default]
    Right,
    Down,
    Left,
    Up,
}

impl Turn {
    /// A page point (y down) as (along the line, down across lines) for
    /// lines that run this way.
    fn frame(self, x: f64, y: f64) -> (f64, f64) {
        match self {
            Turn::Right => (x, y),
            Turn::Down => (y, -x),
            Turn::Left => (-x, -y),
            Turn::Up => (-y, x),
        }
    }

    /// The page point `frame` came from.
    fn page(self, u: f64, v: f64) -> (f64, f64) {
        match self {
            Turn::Right => (u, v),
            Turn::Down => (-v, u),
            Turn::Left => (-u, -v),
            Turn::Up => (v, -u),
        }
    }
}

/// A glyph's extent on its page, from its font's metrics in text space.
pub(super) struct Placed {
    /// Left, top, right, bottom, y down.
    pub(super) rect: Rect,
    pub(super) base: f64,
    pub(super) em: f64,
    pub(super) turn: Turn,
}

/// Places a glyph drawn under `m` (its text space to the page's, y up) on
/// a page `page_h` high: `advance` along its line, `up` and `down` from the
/// baseline across it, all in units of the font size. `vertical`: a font
/// that writes downwards (`Identity-V`), whose baseline is its middle.
pub(super) fn place(
    m: &M,
    page_h: f64,
    advance: f64,
    (up, down): (f64, f64),
    vertical: bool,
) -> Placed {
    let em = (m[2] * m[2] + m[3] * m[3]).sqrt().max(0.01);
    let (ox, oy) = apply(m, 0.0, 0.0);
    // The way the line runs, y down.
    let (dx, dy) = if vertical {
        (-m[2], m[3])
    } else {
        (m[0], -m[1])
    };
    let len = dx.hypot(dy);
    // (A mirrored glyph, or one at another angle, is read as upright.)
    let square = |along: f64, across: f64| along > 0.0 && across.abs() < 0.01 * along;
    let turn = if m[0] * m[3] - m[1] * m[2] <= 0.0 || square(dx, dy) {
        Turn::Right
    } else if square(dy, dx) {
        Turn::Down
    } else if square(-dx, dy) {
        Turn::Left
    } else if square(-dy, dx) {
        Turn::Up
    } else {
        Turn::Right
    };
    let (u, base) = turn.frame(ox, page_h - oy);
    let adv = advance * if turn == Turn::Right { dx } else { len };
    let (u0, u1) = if adv >= 0.0 {
        (u, u + adv)
    } else {
        (u + adv, u)
    };
    let (ax, ay) = turn.page(u0, base - up * em);
    let (bx, by) = turn.page(u1, base + down * em);
    Placed {
        rect: [ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)],
        base,
        em,
        turn,
    }
}

/// A glyph (or an image) placed on its page.
#[derive(Clone, Debug)]
pub(super) struct G {
    pub(super) text: String,
    /// An OT1 accent: its combining mark.
    pub(super) mark: Option<char>,
    pub(super) x0: f64,
    pub(super) x1: f64,
    pub(super) top: f64,
    pub(super) bot: f64,
    /// Its baseline, across its line's direction (`Turn::frame`).
    pub(super) base: f64,
    pub(super) em: f64,
    pub(super) turn: Turn,
    pub(super) image: Option<(String, String)>,
}

impl G {
    /// Where it starts and ends along its line's direction.
    fn along(&self) -> (f64, f64) {
        match self.turn {
            Turn::Right => (self.x0, self.x1),
            Turn::Down => (self.top, self.bot),
            Turn::Left => (-self.x1, -self.x0),
            Turn::Up => (-self.bot, -self.top),
        }
    }
}

/// An affine map [a b c d e f] (PDF's order: x' = a x + c y + e).
type M = [f64; 6];

fn mul(m: &M, n: &M) -> M {
    // m then n.
    [
        m[0] * n[0] + m[1] * n[2],
        m[0] * n[1] + m[1] * n[3],
        m[2] * n[0] + m[3] * n[2],
        m[2] * n[1] + m[3] * n[3],
        m[4] * n[0] + m[5] * n[2] + n[4],
        m[4] * n[1] + m[5] * n[3] + n[5],
    ]
}

fn apply(m: &M, x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

struct Ctx<'a> {
    cap: &'a Capture,
    metrics: &'a HashMap<String, FontMetrics>,
    root: &'a Path,
    page_h: f64,
    hashes: &'a mut HashMap<String, String>,
    unmeasured: usize,
}

impl Ctx<'_> {
    /// The glyphs of `s` (a page or a form) drawn under `ctm` (its stream
    /// space to the page's), appended to `out`.
    fn walk(&mut self, s: &Page, ctm: &M, out: &mut Vec<G>, depth: usize) {
        if depth > 8 {
            return;
        }
        let h = s.pdf_box[3];
        let mut gm = [1.0, 0.0, 0.0, 1.0];
        let mut mode = 0u8;
        let mut modes: Vec<u8> = Vec::new();
        for it in &s.items {
            match it {
                Item::Matrix(n) => {
                    let m = s.matrix(*n);
                    gm = [m[0], m[1], m[2], m[3]];
                }
                Item::Save => modes.push(mode),
                Item::Restore => mode = modes.pop().unwrap_or(0),
                Item::TextRender(m) => mode = *m,
                Item::Glyph {
                    font, code, x, y, ..
                } => {
                    if mode == 3 {
                        continue; // invisible text
                    }
                    if let Some(g) = self.glyph(*font, *code, *x, *y, &gm, h, ctm) {
                        out.push(g);
                    }
                }
                Item::Image { id, matrix } => {
                    if let Some(g) = self.image(*id, &s.matrix(*matrix), ctm) {
                        out.push(g);
                    }
                }
                Item::Form { id, matrix } => {
                    if let Some(f) = self.cap.forms.get(id) {
                        let m = mul(&s.matrix(*matrix), ctm);
                        self.walk(f, &m, out, depth + 1);
                    }
                }
                _ => {}
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn glyph(
        &mut self,
        font: u16,
        code: u16,
        x: i32,
        y: i32,
        gm: &[f64; 4],
        h: f64,
        ctm: &M,
    ) -> Option<G> {
        let fi = self.cap.fonts.get(&font);
        let name = fi
            .and_then(|f| f.names.get(code as usize))
            .and_then(|n| n.as_deref());
        let mark = name.and_then(glyphs::combining);
        let text = match name {
            Some(n) => glyphs::text_of(n).unwrap_or_else(|| format!("⟨{n}⟩")),
            None => format!(
                "⟨{}:{code}⟩",
                fi.map(|f| f.pdf_name.as_str()).unwrap_or("?")
            ),
        };
        let m = fi.and_then(|f| self.metrics.get(&f.pdf_name));
        let w = match m.and_then(|m| m.width(code)) {
            Some(w) => w,
            None => {
                self.unmeasured += 1;
                0.5
            }
        };
        let (asc, desc) = m.map(|m| (m.ascent, m.descent)).unwrap_or((0.75, 0.25));
        // The origin in the stream's space (bp, y up), then the page's.
        let (sx, sy) = (x as f64 / SP_PER_BP, h - y as f64 / SP_PER_BP);
        // The glyph matrix under the CTM: text space to page space.
        let l = mul(&[gm[0], gm[1], gm[2], gm[3], sx, sy], ctm);
        let p = place(&l, self.page_h, w, (asc, desc), false);
        let [x0, top, x1, bot] = p.rect;
        Some(G {
            text,
            mark,
            x0,
            x1,
            top,
            bot,
            base: p.base,
            em: p.em,
            turn: p.turn,
            image: None,
        })
    }

    fn image(&mut self, id: u32, m: &M, ctm: &M) -> Option<G> {
        let j = self.cap.images.get(&id)?;
        let file = j.str_field("file").unwrap_or("");
        // PDF images: the form's space is the included page's box.
        let (bx0, by0, bx1, by1) = if j.str_field("type") == Some("pdf") {
            let num = |k: &str| {
                j.get(k)
                    .and_then(|v| match v {
                        Json::Int(i) => Some(*i as f64),
                        Json::Num(f) => Some(*f),
                        _ => None,
                    })
                    .unwrap_or(0.0)
            };
            let (mut ox, mut oy, mut w, mut hh) =
                (num("orig_x"), num("orig_y"), num("width"), num("height"));
            // Some hosts send these in sp, not bp (§5.2's note).
            if w.abs() > 14_400.0 || hh.abs() > 14_400.0 {
                ox /= SP_PER_BP;
                oy /= SP_PER_BP;
                w /= SP_PER_BP;
                hh /= SP_PER_BP;
            }
            (ox, oy, ox + w, oy + hh)
        } else {
            (0.0, 0.0, 1.0, 1.0)
        };
        let full = mul(m, ctm);
        let mut xs = [0.0f64; 4];
        let mut ys = [0.0f64; 4];
        for (i, (x, y)) in [(bx0, by0), (bx1, by0), (bx0, by1), (bx1, by1)]
            .into_iter()
            .enumerate()
        {
            let (px, py) = apply(&full, x, y);
            xs[i] = px;
            ys[i] = self.page_h - py;
        }
        let x0 = xs.iter().cloned().fold(f64::MAX, f64::min);
        let x1 = xs.iter().cloned().fold(f64::MIN, f64::max);
        let top = ys.iter().cloned().fold(f64::MAX, f64::min);
        let bot = ys.iter().cloned().fold(f64::MIN, f64::max);
        let digest =
            self.hashes
                .entry(file.to_string())
                .or_insert_with(|| match std::fs::read(file) {
                    Ok(b) => flashtex_display_list::sha256::hex(
                        &flashtex_display_list::sha256::sha256(&b),
                    ),
                    Err(_) => j.str_field("key").unwrap_or("?").to_string(),
                });
        let key = format!(
            "\u{1}image {digest} {} {} {}",
            j.int_field("page").unwrap_or(0),
            (x1 - x0).round(),
            (bot - top).round()
        );
        let label = shown(file, self.root);
        Some(G {
            text: format!("[image: {label}]"),
            mark: None,
            x0,
            x1,
            top,
            bot,
            base: bot,
            em: 10.0,
            turn: Turn::Right,
            image: Some((key, label)),
        })
    }
}

/// `file` relative to the project root, else its name.
fn shown(file: &str, root: &Path) -> String {
    let p = Path::new(file);
    let canon = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    for r in [root, canon.as_path()] {
        if let Ok(rest) = p.strip_prefix(r) {
            return rest.to_string_lossy().into_owned();
        }
    }
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| file.to_string())
}

/// Accents drawn over (or under) a neighbouring letter become that
/// letter's combining mark.
fn attach_accents(gs: Vec<G>) -> Vec<G> {
    let overlaps = |a: &G, b: &G| {
        let ((a0, a1), (b0, b1)) = (a.along(), b.along());
        a.turn == b.turn && a0 < b1 - 0.05 * b.em && b0 < a1 - 0.05 * a.em
    };
    let mut out: Vec<G> = Vec::with_capacity(gs.len());
    let mut i = 0;
    while i < gs.len() {
        let g = &gs[i];
        if let Some(mark) = g.mark {
            if let Some(next) = gs
                .get(i + 1)
                .filter(|n| n.image.is_none() && n.mark.is_none() && overlaps(g, n))
            {
                let mut n = next.clone();
                n.text.push(mark);
                if n.turn == Turn::Right {
                    n.top = n.top.min(g.top);
                }
                out.push(n);
                i += 2;
                continue;
            }
            if let Some(prev) = out
                .last_mut()
                .filter(|p| p.image.is_none() && overlaps(p, g))
            {
                prev.text.push(mark);
                if prev.turn == Turn::Right {
                    prev.bot = prev.bot.max(g.bot);
                }
                i += 1;
                continue;
            }
        }
        out.push(g.clone());
        i += 1;
    }
    out
}

/// A line of a page: its words.
struct Line {
    words: Vec<Word>,
    top: f64,
    bot: f64,
    /// Its baseline's place down the page (a turned line's lowest point).
    base: f64,
    /// Its extent across its direction.
    height: f64,
    turned: bool,
}

fn key_of(text: &str) -> String {
    if text.chars().any(char::is_alphabetic) {
        text.chars().filter(|&c| c != '-').collect()
    } else {
        text.to_string()
    }
}

fn word_of(gs: &[G], page: u32) -> Word {
    let text: String = gs.iter().map(|g| g.text.as_str()).collect();
    let mut r = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for g in gs {
        r[0] = r[0].min(g.x0);
        r[1] = r[1].min(g.top);
        r[2] = r[2].max(g.x1);
        r[3] = r[3].max(g.bot);
    }
    let (key, image) = match &gs[0].image {
        Some((k, label)) => (k.clone(), Some(label.clone())),
        None => (key_of(&text), None),
    };
    Word {
        text,
        key,
        page,
        rects: vec![(page, r)],
        image,
        glued: false,
    }
}

/// The page's glyphs as lines of words.
fn lines_of(gs: &[G], page: u32) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    // The current line's words, each with whether it is glued.
    let mut cur: Vec<(Vec<G>, bool)> = Vec::new();
    let mut word: Vec<G> = Vec::new();
    let mut glued = false;
    let flush_line = |cur: &mut Vec<(Vec<G>, bool)>, lines: &mut Vec<Line>| {
        if cur.is_empty() {
            return;
        }
        logical_order(cur);
        let words: Vec<Word> = cur
            .iter()
            .map(|(w, glued)| {
                let mut w = word_of(w, page);
                w.glued = *glued;
                w
            })
            .collect();
        let top = words
            .iter()
            .map(|w| w.rects[0].1[1])
            .fold(f64::MAX, f64::min);
        let bot = words
            .iter()
            .map(|w| w.rects[0].1[3])
            .fold(f64::MIN, f64::max);
        let g = &cur[0].0[0];
        let turned = g.turn != Turn::Right;
        let sideways = matches!(g.turn, Turn::Down | Turn::Up);
        let side = |i: usize| words.iter().map(move |w| w.rects[0].1[i]);
        let height = if sideways {
            side(2).fold(f64::MIN, f64::max) - side(0).fold(f64::MAX, f64::min)
        } else {
            bot - top
        };
        let base = if turned { bot } else { g.base };
        lines.push(Line {
            words,
            top,
            bot,
            base,
            height,
            turned,
        });
        cur.clear();
    };
    let mut prev: Option<&G> = None;
    for g in gs {
        if let Some(p) = prev {
            let em = p.em.max(g.em);
            let dy = g.base - p.base;
            let ((g0, _), (p0, p1)) = (g.along(), p.along());
            let new_line = g.image.is_some()
                || p.image.is_some()
                || g.turn != p.turn
                || dy.abs() > em
                || (g0 < p0 - em && dy.abs() > 0.2 * em);
            let gap = g0 - p1;
            let new_word =
                new_line || dy.abs() > 0.05 * em || gap > 0.15 * em || g0 < p0 - 0.1 * em;
            if new_word && !word.is_empty() {
                push_word(&mut cur, std::mem::take(&mut word), glued);
                glued = !new_line && gap <= 0.15 * em;
            }
            if new_line {
                flush_line(&mut cur, &mut lines);
            }
        }
        if !g.text.is_empty() || g.image.is_some() {
            word.push(g.clone());
            prev = Some(g);
        }
    }
    if !word.is_empty() {
        push_word(&mut cur, word, glued);
    }
    flush_line(&mut cur, &mut lines);
    lines
}

fn push_word(cur: &mut Vec<(Vec<G>, bool)>, w: Vec<G>, glued: bool) {
    let mut first = true;
    for piece in split_punctuation(w) {
        for part in split_ideographs(piece) {
            cur.push((part, glued || !first));
            first = false;
        }
    }
}

/// Whether `c` is written without spaces between words: Han ideographs,
/// kana, and CJK punctuation and full-width forms. Each is a word of its
/// own (glued to its neighbours), so that a changed character in a long
/// line of Chinese or Japanese is one change, not the whole line.
fn ideographic(c: char) -> bool {
    matches!(c as u32,
        0x2E80..=0x2FDF // radicals
        | 0x3000..=0x303F // CJK symbols and punctuation
        | 0x3040..=0x30FF // hiragana, katakana
        | 0x31F0..=0x31FF // katakana extensions
        | 0x3400..=0x4DBF // extension A
        | 0x4E00..=0x9FFF // unified ideographs
        | 0xF900..=0xFAFF // compatibility ideographs
        | 0xFE30..=0xFE4F // compatibility forms
        | 0xFF00..=0xFF60 // full-width forms
        | 0x20000..=0x3FFFF) // supplementary ideographs
}

fn split_ideographs(w: Vec<G>) -> Vec<Vec<G>> {
    if !w
        .iter()
        .any(|g| g.image.is_none() && g.text.chars().any(ideographic))
    {
        return vec![w];
    }
    let mut out: Vec<Vec<G>> = Vec::new();
    let mut run: Vec<G> = Vec::new();
    for g in w {
        if g.image.is_none() && g.text.chars().next().is_some_and(ideographic) {
            if !run.is_empty() {
                out.push(std::mem::take(&mut run));
            }
            out.push(vec![g]);
        } else {
            run.push(g);
        }
    }
    if !run.is_empty() {
        out.push(run);
    }
    out
}

/// Right-to-left scripts (Hebrew, Arabic, Syriac, Thaana, N'Ko and their
/// presentation forms).
fn rtl(c: char) -> bool {
    matches!(c as u32,
        0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF | 0x10800..=0x10FFF | 0x1E800..=0x1EFFF)
}

/// A word's direction, by its first strong character: `Some(true)` right
/// to left, `Some(false)` left to right, `None` neither (digits,
/// punctuation).
fn direction(w: &[G]) -> Option<bool> {
    w.iter()
        .filter(|g| g.image.is_none())
        .flat_map(|g| g.text.chars())
        .find(|c| c.is_alphabetic())
        .map(rtl)
}

/// A line's words in reading order: glyphs are painted in visual order,
/// left to right, so a run of right-to-left words (with the digits and
/// punctuation between them) is reversed, and so are each such word's
/// glyphs (a glyph's own text, a ligature's, is already in logical
/// order). The glue flags follow the gaps they stood for.
fn logical_order(cur: &mut [(Vec<G>, bool)]) {
    let dirs: Vec<Option<bool>> = cur.iter().map(|(w, _)| direction(w)).collect();
    if !dirs.contains(&Some(true)) {
        return;
    }
    let mut i = 0;
    while i < cur.len() {
        if dirs[i] != Some(true) {
            i += 1;
            continue;
        }
        // The run: from this right-to-left word to the last one before a
        // left-to-right word.
        let mut end = i;
        let mut j = i + 1;
        while j < cur.len() && dirs[j] != Some(false) {
            if dirs[j] == Some(true) {
                end = j;
            }
            j += 1;
        }
        // glued[k] is the gap before word k; reversed, the gap before the
        // new k-th word is the one after it before.
        let first_glue = cur[i].1;
        let glues: Vec<bool> = cur[i..=end].iter().map(|(_, g)| *g).collect();
        cur[i..=end].reverse();
        let n = end - i + 1;
        for k in 0..n {
            cur[i + k].1 = if k == 0 { first_glue } else { glues[n - k] };
        }
        for (k, (w, _)) in cur[i..=end].iter_mut().enumerate() {
            if dirs[end - k] == Some(true) {
                w.reverse();
            }
        }
        i = end + 1;
    }
}

/// Opening and closing punctuation as words of their own ("office." is
/// "office" and "."), so that a clause added after a word changes only
/// what was added.
fn split_punctuation(mut w: Vec<G>) -> Vec<Vec<G>> {
    let is = |g: &G, set: &[&str]| g.image.is_none() && set.contains(&g.text.as_str());
    const LEAD: [&str; 5] = ["(", "[", "‘", "“", "\""];
    const TRAIL: [&str; 11] = [".", ",", ";", ":", "!", "?", ")", "]", "’", "”", "\""];
    if !w.iter().any(|g| g.text.chars().any(char::is_alphanumeric)) {
        return vec![w];
    }
    let mut out = Vec::new();
    let lead = w.iter().take_while(|g| is(g, &LEAD)).count();
    for g in w.drain(..lead) {
        out.push(vec![g]);
    }
    let trail = w.iter().rev().take_while(|g| is(g, &TRAIL)).count();
    let tail: Vec<G> = w.split_off(w.len() - trail);
    if !w.is_empty() {
        out.push(w);
    }
    for g in tail {
        out.push(vec![g]);
    }
    out
}

fn roman(mut n: i32, upper: bool) -> String {
    if n <= 0 || n > 3999 {
        return String::new();
    }
    let table = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut s = String::new();
    for (v, r) in table {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    if upper {
        s.to_uppercase()
    } else {
        s
    }
}

fn line_text(l: &Line) -> String {
    l.words
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Extract the words of a compile, in reading order.
pub fn extract(cap: &Capture, metrics: &HashMap<String, FontMetrics>, root: &Path) -> Doc {
    let mut hashes = HashMap::new();
    let mut unmeasured = 0;
    let mut glyph_pages = Vec::with_capacity(cap.pages.len());
    for p in &cap.pages {
        let h = p.pdf_box[3];
        let mut ctx = Ctx {
            cap,
            metrics,
            root,
            page_h: h,
            hashes: &mut hashes,
            unmeasured: 0,
        };
        let mut gs = Vec::new();
        let identity = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        ctx.walk(p, &identity, &mut gs, 0);
        unmeasured += ctx.unmeasured;
        glyph_pages.push(GlyphPage {
            height: h,
            number: p.counts[0],
            glyphs: gs,
        });
    }
    let mut doc = finish(glyph_pages);
    doc.unmeasured = unmeasured;
    doc
}

/// One page's glyphs in painting order, its box height and its number
/// (`\count0`, for telling a page number from text).
pub(super) struct GlyphPage {
    pub height: f64,
    pub number: i32,
    pub glyphs: Vec<G>,
}

/// The words of pages of glyphs: lines, words, furniture left out,
/// hyphenated words joined.
pub(super) fn finish(glyph_pages: Vec<GlyphPage>) -> Doc {
    let mut doc = Doc::default();
    let mut numbers = Vec::with_capacity(glyph_pages.len());
    let mut pages: Vec<Vec<Line>> = Vec::with_capacity(glyph_pages.len());
    for (pi, gp) in glyph_pages.into_iter().enumerate() {
        doc.heights.push(gp.height);
        numbers.push(gp.number);
        pages.push(lines_of(&attach_accents(gp.glyphs), pi as u32));
    }
    // Furniture: a page's first line if topmost, its last if lowest.
    // A line's text with its numbers (tokens without letters) as '#', so
    // that "4 Methods" and "12 Methods" are one head.
    let norm = |s: &str| -> String {
        let mut out = String::new();
        for (i, t) in s.split(' ').enumerate() {
            if i > 0 {
                out.push(' ');
            }
            if t.chars().any(char::is_alphabetic) {
                out.push_str(t);
                continue;
            }
            let mut digits = false;
            for c in t.chars() {
                if c.is_ascii_digit() {
                    if !digits {
                        out.push('#');
                    }
                    digits = true;
                } else {
                    out.push(c);
                    digits = false;
                }
            }
        }
        out
    };
    // Whether a page's line stands apart from the rest by more than body
    // lines are (a head above the text, a foot below it), not a body line
    // that happens to be first or last: the gap to the next line is more
    // than 1.8 times the page's usual line height (its glyphs' ascent and
    // descent, about an em, where the body's baselines are some 1.2 em
    // apart).
    let apart = |lines: &[Line], li: usize, top: bool| -> bool {
        let mut heights: Vec<f64> = lines
            .iter()
            .map(|l| l.height)
            .filter(|&h| h > 0.0)
            .collect();
        if lines.len() < 2 || heights.is_empty() {
            return true;
        }
        heights.sort_by(f64::total_cmp);
        let height = heights[heights.len() / 2];
        let me = lines[li].base;
        let gap = lines
            .iter()
            .map(|l| if top { l.base - me } else { me - l.base })
            .filter(|&d| d > 0.5)
            .fold(f64::MAX, f64::min);
        gap > 1.8 * height
    };
    // page, line, normalised text, baseline, at the top, apart
    let mut candidates: Vec<(usize, usize, String, i64, bool, bool)> = Vec::new();
    for (pi, lines) in pages.iter().enumerate() {
        let text = |l: &Line| l.words.iter().all(|w| w.image.is_none());
        if lines.iter().filter(|l| text(l)).count() < 2 {
            continue;
        }
        // (A page of turned lines keeps its head and foot upright.)
        let text_lines: Vec<usize> = (0..lines.len())
            .filter(|&i| text(&lines[i]) && !lines[i].turned)
            .collect();
        if text_lines.is_empty() {
            continue;
        }
        let top = lines.iter().map(|l| l.top).fold(f64::MAX, f64::min);
        let bot = lines.iter().map(|l| l.bot).fold(f64::MIN, f64::max);
        let first = text_lines[0];
        let last = *text_lines.last().unwrap_or(&first);
        let at_top = lines[first].top <= top + 0.5;
        if at_top {
            let far = apart(lines, first, true);
            candidates.push((
                pi,
                first,
                norm(&line_text(&lines[first])),
                lines[first].base.round() as i64,
                true,
                far,
            ));
        }
        if (last != first || !at_top) && lines[last].bot >= bot - 0.5 {
            let far = apart(lines, last, false);
            candidates.push((
                pi,
                last,
                norm(&line_text(&lines[last])),
                lines[last].base.round() as i64,
                false,
                far,
            ));
        }
    }
    let mut seen: HashMap<(&str, i64), HashSet<usize>> = HashMap::new();
    for (pi, _, n, y, ..) in &candidates {
        seen.entry((n.as_str(), *y)).or_default().insert(*pi);
    }
    // Which candidates look like furniture, by where they stand (the top
    // or the bottom, at one height).
    let mut furniture: HashSet<(usize, usize)> = HashSet::new();
    // (at the top, baseline) -> (lines there, those that look like furniture)
    type Place = (usize, Vec<(usize, usize)>);
    let mut places: HashMap<(bool, i64), Place> = HashMap::new();
    for (pi, li, n, y, top, far) in &candidates {
        // A line that recurs at one height: a running head with a number
        // in it, or one on a good share of the pages (a document that
        // repeats a passage may put the same line at a page's foot twice).
        let count = seen.get(&(n.as_str(), *y)).map(HashSet::len).unwrap_or(0);
        let repeated = count >= 2 && (n.contains('#') || count * 10 >= pages.len() * 3);
        let num = numbers[*pi];
        let numbers = [num.to_string(), roman(num, false), roman(num, true)];
        let line = &pages[*pi][*li];
        let has_number = line.words.iter().any(|w| {
            numbers
                .iter()
                .any(|n| !n.is_empty() && w.text.trim_matches(|c: char| !c.is_alphanumeric()) == n)
        });
        let only_numbers = line
            .words
            .iter()
            .all(|w| w.text.chars().all(|c| !c.is_alphabetic()));
        if *far && has_number && only_numbers {
            // The page's number alone ("7", "– 7 –", "7 / 12").
            furniture.insert((*pi, *li));
        }
        let place = places.entry((*top, *y)).or_default();
        place.0 += 1;
        if *far && (repeated || has_number) {
            place.1.push((*pi, *li));
        }
    }
    // A place is the pages' head or foot when it is used on many pages
    // (at least 30% of them) and most lines there look so: body lines at
    // the bottom of a page that happen to recur (two equations of one
    // shape), or to hold the page's number ("(5)" on page 5), are not
    // furniture; the other lines there are ordinary text.
    let share = (pages.len() * 3).div_ceil(10).max(2);
    for (all, looks) in places.into_values() {
        if all >= share && looks.len() * 2 > all {
            furniture.extend(looks);
        }
    }
    doc.furniture = furniture.len();
    // The words in order, hyphenated words joined across lines: with the
    // next line when that starts with a lower-case letter. A word broken
    // at a column's or a page's end may instead continue after a float or
    // a footnote at the column's foot, or after the next page's head: the
    // lines that start with a lower-case letter in the next column (higher
    // on the page) or on a later page, within a few lines, are its
    // candidates, and `resolve` picks one once both versions' words are
    // known.
    let mut line_end = false;
    // The broken words waiting: each one's index, the lines since, its
    // page and baseline, its candidates.
    let mut dangling: Vec<(usize, usize, u32, f64, Vec<usize>)> = Vec::new();
    for (pi, lines) in pages.into_iter().enumerate() {
        for (li, line) in lines.into_iter().enumerate() {
            if furniture.contains(&(pi, li)) {
                continue;
            }
            let base = line.base;
            for (wi, w) in line.words.into_iter().enumerate() {
                if wi == 0 && line_end {
                    let lower =
                        w.image.is_none() && w.text.chars().next().is_some_and(char::is_lowercase);
                    if lower && dangling.last().is_some_and(|d| d.1 == 0) {
                        if let Some((i, ..)) = dangling.pop() {
                            let prev = &mut doc.words[i];
                            prev.text.pop();
                            prev.text.push_str(&w.text);
                            prev.key = key_of(&prev.text);
                            prev.rects.extend(w.rects);
                            continue;
                        }
                    }
                    if lower {
                        let at = doc.words.len();
                        for d in dangling.iter_mut() {
                            if d.1 > 0 && (pi as u32 > d.2 || base < d.3 - 1.0) {
                                d.4.push(at);
                            }
                        }
                    }
                }
                doc.words.push(w);
            }
            for d in dangling.iter_mut() {
                d.1 += 1;
            }
            let (done, waiting): (Vec<_>, Vec<_>) = dangling.into_iter().partition(|d| d.1 > 40);
            dangling = waiting;
            doc.pending.extend(
                done.into_iter()
                    .filter(|d| !d.4.is_empty())
                    .map(|d| (d.0, d.4)),
            );
            // Does this line end in a hyphenated word?
            if let Some(last) = doc.words.last() {
                let broken = last.image.is_none()
                    && last.text.ends_with('-')
                    && last
                        .text
                        .chars()
                        .rev()
                        .nth(1)
                        .is_some_and(char::is_alphabetic);
                let i = doc.words.len() - 1;
                if broken && dangling.last().is_none_or(|d| d.0 != i) {
                    dangling.push((i, 0, pi as u32, base, Vec::new()));
                }
            }
            line_end = true;
        }
    }
    doc.pending.extend(
        dangling
            .into_iter()
            .filter(|d| !d.4.is_empty())
            .map(|d| (d.0, d.4)),
    );
    doc
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(text: &str, x0: f64, x1: f64, base: f64) -> G {
        G {
            text: text.into(),
            mark: None,
            x0,
            x1,
            top: base - 7.0,
            bot: base + 2.0,
            base,
            em: 10.0,
            turn: Turn::Right,
            image: None,
        }
    }

    fn texts(lines: &[Line]) -> Vec<Vec<String>> {
        lines
            .iter()
            .map(|l| l.words.iter().map(|w| w.text.clone()).collect())
            .collect()
    }

    /// Glyphs side by side on one baseline, a space where `text` has one.
    fn run(text: &str) -> Vec<G> {
        let mut x = 10.0;
        let mut out = Vec::new();
        for c in text.chars() {
            if c == ' ' {
                x += 4.0;
                continue;
            }
            out.push(g(&c.to_string(), x, x + 5.0, 100.0));
            x += 5.0;
        }
        out
    }

    #[test]
    fn ideographs_are_words_of_their_own() {
        let lines = lines_of(&run("吾輩は猫である。ABC 名"), 0);
        assert_eq!(
            texts(&lines),
            vec![vec![
                "吾", "輩", "は", "猫", "で", "あ", "る", "。", "ABC", "名"
            ]]
        );
        let glued: Vec<bool> = lines[0].words.iter().map(|w| w.glued).collect();
        assert_eq!(
            glued,
            [false, true, true, true, true, true, true, true, true, false]
        );
        assert_eq!(
            join(&lines[0].words.iter().collect::<Vec<_>>()),
            "吾輩は猫である。ABC 名"
        );
    }

    /// "Axis label" and a second line under it, set in each direction: read
    /// alike, and boxed where they are drawn.
    #[test]
    fn a_turned_line_is_read_along_its_direction() {
        for (turn, m) in [
            (Turn::Right, [10.0, 0.0, 0.0, 10.0]),
            (Turn::Up, [0.0, 10.0, -10.0, 0.0]),
            (Turn::Left, [-10.0, 0.0, 0.0, -10.0]),
            (Turn::Down, [0.0, -10.0, 10.0, 0.0]),
        ] {
            let mut gs = Vec::new();
            for (n, line) in ["Axis label", "re-read"].iter().enumerate() {
                let mut u = 0.0;
                for c in line.chars() {
                    if c != ' ' {
                        // `u` along the line and 1.2 em down for each line
                        let v = -1.2 * n as f64;
                        let (x, y) = (u * m[0] + v * m[2], u * m[1] + v * m[3]);
                        let at = [m[0], m[1], m[2], m[3], 100.0 + x, 100.0 + y];
                        let p = place(&at, 200.0, 0.5, (0.7, 0.2), false);
                        assert_eq!(p.turn, turn);
                        let [x0, top, x1, bot] = p.rect;
                        gs.push(G {
                            text: c.to_string(),
                            mark: None,
                            x0,
                            x1,
                            top,
                            bot,
                            base: p.base,
                            em: p.em,
                            turn: p.turn,
                            image: None,
                        });
                    }
                    u += if c == ' ' { 0.3 } else { 0.5 };
                }
            }
            let lines = lines_of(&gs, 0);
            assert_eq!(texts(&lines), [vec!["Axis", "label"], vec!["re-read"]]);
            // "Axis": 20 along the line from (100, 100), 7 up and 2 down.
            let want = match turn {
                Turn::Right => [100.0, 93.0, 120.0, 102.0],
                Turn::Up => [93.0, 80.0, 102.0, 100.0],
                Turn::Left => [80.0, 98.0, 100.0, 107.0],
                Turn::Down => [98.0, 100.0, 107.0, 120.0],
            };
            let got = lines[0].words[0].rects[0].1;
            assert!(
                got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9),
                "{turn:?}: {got:?}"
            );
            assert!((lines[0].height - 9.0).abs() < 1e-9);
        }
    }

    #[test]
    fn right_to_left_runs_read_in_logical_order() {
        // Painted left to right: "The" then, visually, the Hebrew words
        // "שלום עולם" reversed ("םלוע םולש"), a number, then "end".
        let lines = lines_of(&run("The םלוע 42 םולש end"), 0);
        assert_eq!(
            texts(&lines),
            vec![vec!["The", "שלום", "42", "עולם", "end"]]
        );
        let lines = lines_of(&run("abc"), 0);
        assert_eq!(texts(&lines), vec![vec!["abc"]]);
    }

    #[test]
    fn gaps_make_words_and_baselines_lines() {
        let gs = vec![
            g("H", 10.0, 17.0, 100.0),
            g("i", 17.2, 20.0, 100.0),
            g("y", 23.5, 28.0, 100.0), // a 0.35 em space
            g("o", 28.0, 33.0, 100.0),
            g("2", 33.2, 36.0, 96.0),  // a superscript
            g("n", 10.0, 15.0, 112.0), // the next line
            g("e", 15.0, 19.0, 112.0),
        ];
        assert_eq!(
            texts(&lines_of(&gs, 0)),
            vec![vec!["Hi", "yo", "2"], vec!["ne"]]
        );
        let gs = vec![
            g("(", 10.0, 13.0, 100.0),
            g("a", 13.0, 18.0, 100.0),
            g(")", 18.0, 21.0, 100.0),
            g(".", 21.0, 23.0, 100.0),
            g(".", 30.0, 32.0, 100.0),
        ];
        assert_eq!(
            texts(&lines_of(&gs, 0)),
            vec![vec!["(", "a", ")", ".", "."]]
        );
    }

    #[test]
    fn an_accent_over_its_letter_combines() {
        let mut acute = g("´", 20.0, 25.0, 100.0);
        acute.mark = Some('\u{301}');
        let gs = vec![
            g("c", 10.0, 14.5, 100.0),
            g("a", 14.5, 19.5, 100.0),
            g("f", 19.5, 22.5, 100.0),
            acute,
            g("e", 22.5, 27.0, 100.0),
        ];
        let out = attach_accents(gs);
        let lines = lines_of(&out, 0);
        assert_eq!(texts(&lines), vec![vec!["cafe\u{301}"]]);
    }

    #[test]
    fn keys_ignore_hyphens_in_words() {
        assert_eq!(key_of("co-author"), "coauthor");
        assert_eq!(key_of("1-2"), "1-2");
        assert_eq!(roman(14, false), "xiv");
    }
}
