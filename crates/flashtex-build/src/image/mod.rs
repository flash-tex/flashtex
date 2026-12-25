//! `flashtex image`: pages, or a formula, as pictures.
//!
//! ```text
//! flashtex image [<main.tex>|<dir>|FILE.pdf] -o FILE.svg|FILE.png
//!                [--pages 1,3-5] [--crop] [--dpi N] [--transparent]
//! flashtex image [<main.tex>|<dir>] --figure LABEL -o FILE.svg|FILE.png
//! flashtex image [<main.tex>|<dir>] --math 'E = mc^2' -o FILE.svg|FILE.png
//! flashtex image [<main.tex>|<dir>] --tex '\begin{tabular}…' -o …
//! ```
//!
//! - The pages are those of the PDF `flashtex build` writes, or of a PDF that
//!   is there. Several pages make a file each, `FILE-1.svg` and so on.
//! - `--crop` leaves out the empty space around what a page has.
//! - `--figure` is one figure or table of the document, by its `\label`,
//!   without its caption.
//! - `--math` and `--tex` typeset a formula, or any LaTeX, alone, and cropped.
//!   With a document they do so after its preamble, so its packages, macros
//!   and fonts are there; the document itself is not changed.
//! - An SVG has the letters as shapes: it needs no fonts, and is sharp at any
//!   size. A PNG has 300 dots an inch (`--dpi`) and says so, so that a word
//!   processor shows it as large as on paper.

pub(crate) mod figure;

use crate::diff::overlay;
use crate::pack::{strip::Rules, typeset};
use crate::preview::svg;
use crate::proofread::source::{find, mask};
use crate::{is_error, progress, usage, Opts, Progress, Project, Session, WorkDir};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::PremulRgba8;
use hayro::{RenderCache, RenderSettings};
use kurbo::Rect;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The most dots a side of a PNG may have.
const MOST: f64 = 20_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Format {
    Svg,
    Png,
}

/// What to typeset alone.
#[derive(Debug)]
pub(crate) enum Alone {
    Math(String),
    Tex(String),
    /// The one with this label.
    Figure(String),
    /// What is in it, in a box so wide; `what` it is a figure or a table.
    Float {
        what: &'static str,
        width: String,
        body: Vec<u8>,
    },
}

#[derive(Debug)]
struct ImageOpts {
    build: Opts,
    out: PathBuf,
    format: Format,
    pages: Option<Vec<(usize, usize)>>,
    alone: Option<Alone>,
    crop: bool,
    dpi: f64,
    transparent: bool,
}

impl ImageOpts {
    fn parse(args: &[String]) -> Result<ImageOpts, String> {
        let (mut pages, mut alone, mut dpi) = (None, None, None);
        let (mut crop, mut transparent) = (false, false);
        let mut rest = Vec::new();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            let mut value = |what| it.next().ok_or_else(|| format!("{a} needs {what}"));
            match a.as_str() {
                "--pages" | "--page" => pages = Some(ranges(value("pages: 3, or 1,4-6")?)?),
                "--math" | "--tex" | "--figure" if alone.is_some() => {
                    return Err("one thing at a time: --figure, --math or --tex, once".into())
                }
                "--math" => alone = Some(Alone::Math(value("a formula")?.clone())),
                "--tex" => alone = Some(Alone::Tex(value("some LaTeX")?.clone())),
                "--figure" => alone = Some(Alone::Figure(value("a \\label's name")?.clone())),
                "--dpi" => {
                    let v = value("a number")?;
                    let n = v.parse::<f64>().ok().filter(|n| (1.0..=9600.0).contains(n));
                    dpi = Some(n.ok_or_else(|| format!("--dpi: {v:?} is no number of dots"))?);
                }
                "--crop" => crop = true,
                "--transparent" => transparent = true,
                "--json" | "--interval" => return Err(format!("image takes no {a}")),
                _ => rest.push(a.clone()),
            }
        }
        let build = Opts::parse(&rest)?;
        let out = build
            .out
            .clone()
            .ok_or("image needs -o FILE.svg or FILE.png")?;
        let ending = out.extension().map(|e| e.to_ascii_lowercase());
        let format = match ending.as_ref().and_then(|e| e.to_str()) {
            Some("svg") => Format::Svg,
            Some("png") => Format::Png,
            _ => return Err(format!("{}: image writes .svg and .png", out.display())),
        };
        if dpi.is_some() && format == Format::Svg {
            return Err("--dpi is for a PNG: an SVG is sharp at any size".into());
        }
        if alone.is_some() && pages.is_some() {
            return Err("--pages is for a document, not for --figure, --math or --tex".into());
        }
        Ok(ImageOpts {
            out,
            format,
            crop: crop || alone.is_some(),
            pages,
            alone,
            dpi: dpi.unwrap_or(300.0),
            transparent,
            build,
        })
    }

    /// The PDF that is there, when it is one.
    fn pdf(&self) -> Option<&Path> {
        let t = self.build.target.as_deref()?;
        let pdf = t.extension()?.eq_ignore_ascii_case("pdf");
        (pdf && self.alone.is_none()).then_some(t)
    }
}

/// `1,3-5,8-`: from and to, both in it.
fn ranges(list: &str) -> Result<Vec<(usize, usize)>, String> {
    let one = |s: &str| -> Option<(usize, usize)> {
        let (from, to) = match s.split_once('-') {
            None => (s, s),
            Some((from, to)) => (from, to),
        };
        let number = |s: &str, none| match s.trim() {
            "" => Some(none),
            s => s.parse().ok(),
        };
        let alone = s.trim() == "-" || s.trim().is_empty();
        let (from, to) = (number(from, 1)?, number(to, usize::MAX)?);
        (!alone && 0 < from && from <= to).then_some((from, to))
    };
    (list.split(','))
        .map(|s| {
            one(s).ok_or_else(|| format!("--pages: {s:?} is no page, and no pages such as 4-6"))
        })
        .collect()
}

pub fn run(args: &[String]) -> ExitCode {
    let o = match ImageOpts::parse(args) {
        Ok(o) => o,
        Err(e) => return usage(&e),
    };
    let p = Progress::new(progress::Mode::detect(o.build.progress, o.build.quiet));
    let made = images(&o, &p);
    p.end();
    match made {
        Ok((said, errors)) => {
            if !o.build.quiet {
                eprintln!("flashtex: {said}");
            }
            ExitCode::from(u8::from(errors > 0))
        }
        Err(e) => {
            eprintln!("flashtex: {e}");
            ExitCode::from(1)
        }
    }
}

/// What was written, and how many errors TeX found.
fn images(o: &ImageOpts, p: &Progress) -> Result<(String, usize), String> {
    let (bytes, errors) = match o.pdf() {
        Some(f) => {
            let bytes = std::fs::read(f).map_err(|e| format!("{}: {e}", f.display()))?;
            (bytes, 0)
        }
        None => typeset_for(o, p)?,
    };
    let bytes = Arc::new(bytes);
    let read = || Pdf::new(bytes.clone()).map_err(|e| format!("reading the PDF: {e:?}"));
    let pdf = read()?;
    let pages = pdf.pages();
    let chosen: Vec<usize> = match &o.pages {
        None => (0..pages.len()).collect(),
        Some(list) => (0..pages.len())
            .filter(|n| {
                list.iter()
                    .any(|(from, to)| (*from..=*to).contains(&(n + 1)))
            })
            .collect(),
    };
    if let Some((from, _)) = (o.pages.iter().flatten()).find(|r| r.0 > pages.len()) {
        return Err(format!(
            "there is no page {from}: the document has {}",
            count(pages.len(), "page")
        ));
    }
    let names: Vec<PathBuf> = match chosen.len() {
        1 => vec![o.out.clone()],
        _ => (chosen.iter())
            .map(|n| numbered(&o.out, n + 1, pages.len()))
            .collect(),
    };
    let size = Mutex::new(String::new());
    let next = AtomicUsize::new(0);
    let failed: Mutex<Option<(usize, String)>> = Mutex::new(None);
    // Each takes the next page there is, until one fails.
    let draw = |pdf: &Pdf| {
        let cache = RenderCache::new();
        while lock(&failed).is_none() {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let (Some(&n), Some(target)) = (chosen.get(i), names.get(i)) else {
                break;
            };
            let made = image(&pdf.pages()[n], &cache, o)
                .map_err(|e| match &o.alone {
                    Some(_) => format!("it {e}"),
                    None => format!("page {} {e}", n + 1),
                })
                .and_then(|(made, size)| {
                    let written = std::fs::write(target, made);
                    written.map_err(|e| format!("{}: {e}", target.display()))?;
                    Ok(size)
                });
            match made {
                Ok(s) => *lock(&size) = s,
                Err(e) => {
                    let mut failed = lock(&failed);
                    if failed.as_ref().is_none_or(|f| i < f.0) {
                        *failed = Some((i, e));
                    }
                }
            }
        }
    };
    let largest = chosen.iter().map(|n| dots_of(&pages[*n], o)).max();
    std::thread::scope(|s| {
        for _ in 1..workers(chosen.len(), largest.unwrap_or(0)) {
            // (the others do its pages when there is no room for it)
            let _ = std::thread::Builder::new()
                .stack_size(8 << 20)
                .spawn_scoped(s, || {
                    if let Ok(pdf) = read() {
                        draw(&pdf);
                    }
                });
        }
        draw(&pdf);
    });
    if let Some((_, e)) = lock(&failed).take() {
        return Err(e);
    }
    let size = lock(&size).clone();
    let mut said = match names.as_slice() {
        [one] => format!("wrote {} ({size})", one.display()),
        [first, .., last] => format!(
            "wrote {}, {} to {}",
            count(names.len(), "picture"),
            first.display(),
            last.file_name().unwrap_or_default().to_string_lossy()
        ),
        [] => return Err("the PDF has no pages".into()),
    };
    if errors > 0 {
        said.push_str(&format!(", {}", count(errors, "error")));
    }
    Ok((said, errors))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How many pages are drawn at once: a dot takes some five bytes meanwhile,
/// so that all of them together take half a gigabyte at most, or one does.
fn workers(pages: usize, dots: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let room = 100_000_000 / dots.max(1);
    cores.min(8).min(pages).min(room).max(1)
}

/// How many dots a page is drawn with.
fn dots_of(page: &Page<'_>, o: &ImageOpts) -> usize {
    let (w, h) = svg::size(page);
    let scale = match o.format {
        Format::Png => o.dpi / 72.0,
        Format::Svg if o.crop => crop_scale(w, h),
        Format::Svg => 0.0,
    };
    (w * scale * h * scale) as usize
}

/// An SVG's page is drawn to see where something is: a quarter of a point is
/// near enough.
fn crop_scale(w: f64, h: f64) -> f64 {
    (8000.0 / w.max(h)).min(4.0)
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// `talk.svg`'s page 3 of 12: `talk-03.svg`, so that names sort as pages do.
fn numbered(out: &Path, page: usize, pages: usize) -> PathBuf {
    let digits = pages.to_string().len();
    let mut name = out.file_stem().unwrap_or_default().to_os_string();
    name.push(format!("-{page:0digits$}."));
    name.push(out.extension().unwrap_or_default());
    out.with_file_name(name)
}

/// The document's PDF, or that of what is typeset alone; and how many errors
/// it has.
fn typeset_for(o: &ImageOpts, p: &Progress) -> Result<(Vec<u8>, usize), String> {
    let mut build = o.build.clone();
    let copy = WorkDir::new()?;
    if let Some(alone) = &o.alone {
        build.project = Some(
            match (&build.target, Project::resolve(build.target.as_deref())) {
                (_, Ok(mine)) => {
                    let at = mine.root.join(&mine.main);
                    let text = std::fs::read(&at).map_err(|e| format!("{}: {e}", at.display()))?;
                    let from = copy.0.join("main");
                    let found;
                    let alone = match alone {
                        Alone::Figure(label) => {
                            found = figure::labelled(&mine.root, &mine.main, label)?;
                            &found
                        }
                        a => a,
                    };
                    let text = document(Some(&text), alone)
                        .ok_or_else(|| format!("{}: no \\begin{{document}} in it", mine.main))?;
                    std::fs::write(&from, text).map_err(|e| format!("{}: {e}", from.display()))?;
                    let entry = overlay::Entry {
                        rel: PathBuf::from(&mine.main),
                        from,
                    };
                    Project {
                        root: overlay::shadow(&mine.root, &[entry], &copy.0.join("p"))?,
                        main: mine.main,
                    }
                }
                // (no document here: it needs none)
                (None, Err(_)) if !matches!(alone, Alone::Figure(_)) => {
                    let text = document(None, alone).unwrap_or_default();
                    let at = copy.0.join("formula.tex");
                    std::fs::write(&at, text).map_err(|e| format!("{}: {e}", at.display()))?;
                    Project::resolve(Some(&at))?
                }
                (_, Err(e)) => return Err(e),
            },
        );
    }
    let mut s = Session::open(&build, false, p)?;
    let project = s.project.clone();
    let out = s.work.out();
    let made = typeset(&mut s, p, &project.root, &project.main, &out, build.tools)?;
    if o.alone.is_some() {
        // (its lines are of no file the user has)
        if let Some(d) = made.diags.iter().find(|d| is_error(d)) {
            return Err(d.message.trim_end().into());
        }
    }
    p.end();
    if !build.quiet {
        for e in made.errors.iter().take(5) {
            eprintln!("{e}");
        }
    }
    Ok((made.bytes, made.errors.len()))
}

/// A document of one page with only this on it, an inch from its edges.
fn document(of: Option<&[u8]>, alone: &Alone) -> Option<Vec<u8>> {
    const BEGIN: &[u8] = b"\\begin{document}";
    let mut out = match of {
        None => {
            b"\\documentclass{article}\n\\usepackage{amsmath,amssymb,graphicx,xcolor}\n".to_vec()
        }
        Some(text) => {
            let mut rules = Rules::default();
            rules.learn(text);
            let at = *find(&mask(text, &rules, false), BEGIN).first()?;
            text[..at].to_vec()
        }
    };
    out.extend(b"\\newsavebox\\flashteximage\n");
    out.extend(BEGIN);
    out.extend(b"\n\\begin{lrbox}{\\flashteximage}%\n");
    // (what sticks out of a paragraph is still on the page)
    let (width, more) = match alone {
        Alone::Math(_) | Alone::Figure(_) => ("", 2),
        Alone::Tex(_) => ("\\textwidth", 8),
        Alone::Float { width, .. } => (width.as_str(), 8),
    };
    if !width.is_empty() {
        out.extend(format!("\\begin{{minipage}}{{{width}}}\n").bytes());
    }
    match alone {
        Alone::Math(code) => out.extend(format!("$\\displaystyle {code}\n$%\n").bytes()),
        Alone::Tex(code) => out.extend(code.bytes()),
        Alone::Float { what, body, .. } => {
            // (for the captions of its parts)
            out.extend(
                format!("\\expandafter\\def\\csname @captype\\endcsname{{{what}}}%\n").bytes(),
            );
            out.extend(body);
        }
        Alone::Figure(_) => {}
    }
    if !width.is_empty() {
        out.extend(b"\n\\end{minipage}%\n");
    }
    out.extend(
        format!(
            "\\end{{lrbox}}%
\\hoffset=0pt \\voffset=0pt
\\pdfpagewidth=\\dimexpr\\wd\\flashteximage+{more}in\\relax
\\pdfpageheight=\\dimexpr\\ht\\flashteximage+\\dp\\flashteximage+2in\\relax
\\shipout\\vbox{{\\box\\flashteximage}}
\\end{{document}}
"
        )
        .bytes(),
    );
    Some(out)
}

/// The page as a picture, and how large it is.
fn image<'a>(
    page: &'a Page<'a>,
    cache: &RenderCache<'a>,
    o: &ImageOpts,
) -> Result<(Vec<u8>, String), String> {
    let (w, h) = svg::size(page);
    match o.format {
        Format::Svg => {
            let mut area = Rect::new(0.0, 0.0, w, h);
            if o.crop {
                let scale = crop_scale(w, h);
                let drawn = Dots::of(page, cache, scale)?;
                let (x, y, wide, high) = drawn.ink().ok_or("has nothing on it")?;
                let [x, y, wide, high] = [x, y, wide, high].map(|v| v as f64 / scale);
                area = Rect::new(x, y, x + wide, y + high)
                    .inflate(0.5, 0.5)
                    .intersect(area);
            }
            let made = svg::picture(page, area, !o.transparent);
            let size = format!("{:.0} by {:.0} points", area.width(), area.height());
            Ok((made.into_bytes(), size))
        }
        Format::Png => {
            let mut drawn = Dots::of(page, cache, o.dpi / 72.0)?;
            if o.crop {
                let ink = drawn.ink().ok_or("has nothing on it")?;
                drawn = drawn.part(ink);
            }
            let size = format!("{} by {} dots", drawn.wide, drawn.high);
            Ok((drawn.png(o.dpi, o.transparent)?, size))
        }
    }
}

/// A drawn page, on nothing; the colours are multiplied by what is there.
struct Dots {
    wide: usize,
    high: usize,
    dots: Vec<PremulRgba8>,
}

impl Dots {
    fn of<'a>(page: &'a Page<'a>, cache: &RenderCache<'a>, scale: f64) -> Result<Dots, String> {
        let (w, h) = svg::size(page);
        // (612 points are 2550 dots, and not one more for the rounding)
        let [wide, high] = [w, h].map(|v| (v * scale - 0.01).ceil().max(1.0));
        if wide.max(high) > MOST {
            return Err(format!(
                "would be {wide} by {high} dots, and {MOST} a side are the most: a smaller --dpi"
            ));
        }
        let settings = RenderSettings {
            x_scale: scale as f32,
            y_scale: scale as f32,
            width: Some(wide as u16),
            height: Some(high as u16),
            ..RenderSettings::default()
        };
        let drawn = hayro::render(page, cache, &InterpreterSettings::default(), &settings);
        Ok(Dots {
            wide: wide as usize,
            high: high as usize,
            dots: drawn.take(),
        })
    }

    /// Where there is something to see on white: x, y, width and height.
    fn ink(&self) -> Option<(usize, usize, usize, usize)> {
        let seen = |c: &PremulRgba8| [c.r, c.g, c.b] != [c.a; 3];
        let (mut x0, mut x1, mut y0, mut y1) = (usize::MAX, 0, usize::MAX, 0);
        for (y, row) in self.dots.chunks(self.wide).enumerate() {
            let Some(first) = row.iter().position(seen) else {
                continue;
            };
            let last = row.iter().rposition(seen).unwrap_or(first);
            (x0, x1) = (x0.min(first), x1.max(last));
            (y0, y1) = (y0.min(y), y);
        }
        (x0 <= x1).then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
    }

    fn part(&self, (x, y, wide, high): (usize, usize, usize, usize)) -> Dots {
        let rows = self.dots.chunks(self.wide).skip(y).take(high);
        Dots {
            wide,
            high,
            dots: rows.flat_map(|r| &r[x..x + wide]).copied().collect(),
        }
    }

    fn png(&self, dpi: f64, transparent: bool) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut e = png::Encoder::new(&mut out, self.wide as u32, self.high as u32);
        e.set_depth(png::BitDepth::Eight);
        let metre = (dpi / 0.0254).round() as u32;
        e.set_pixel_dims(Some(png::PixelDimensions {
            xppu: metre,
            yppu: metre,
            unit: png::Unit::Meter,
        }));
        // On a page of text rows pack best as they are, and with less effort;
        // a photograph or a shading needs both.
        let white = self
            .dots
            .iter()
            .filter(|c| c.r == c.a && c.g == c.a && c.b == c.a);
        if 5 * white.count() > 4 * self.dots.len() {
            e.set_filter(png::Filter::NoFilter);
            e.set_deflate_compression(png::DeflateCompression::Level(4));
        }
        let data: Vec<u8> = if transparent {
            e.set_color(png::ColorType::Rgba);
            let own = |v: u8, a: u8| ((v as u32 * 255 + a as u32 / 2) / a.max(1) as u32) as u8;
            (self.dots.iter())
                .flat_map(|c| [own(c.r, c.a), own(c.g, c.a), own(c.b, c.a), c.a])
                .collect()
        } else if self.dots.iter().all(|c| c.r == c.g && c.g == c.b) {
            // (most pages: a third of the file)
            e.set_color(png::ColorType::Grayscale);
            self.dots.iter().map(|c| c.r + (255 - c.a)).collect()
        } else {
            e.set_color(png::ColorType::Rgb);
            (self.dots.iter())
                .flat_map(|c| [c.r, c.g, c.b].map(|v| v + (255 - c.a)))
                .collect()
        };
        let say = |e: png::EncodingError| format!("could not be written: {e}");
        let mut w = e.write_header().map_err(say)?;
        w.write_image_data(&data).map_err(say)?;
        w.finish().map_err(say)?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &str) -> Result<ImageOpts, String> {
        ImageOpts::parse(&args.split(' ').map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn options_that_make_sense_together() {
        let o = parsed("p.tex --pages 1,3-5 --crop --dpi 150 -o a.PNG").unwrap();
        assert_eq!((o.format, o.dpi, o.crop), (Format::Png, 150.0, true));
        assert_eq!(o.pages, Some(vec![(1, 1), (3, 5)]));
        assert!(o.pdf().is_none());
        assert!(parsed("p.pdf -o a.svg").unwrap().pdf().is_some());
        assert!(parsed("--math x -o a.svg").unwrap().crop);
        for (args, says) in [
            ("p.tex", "needs -o"),
            ("p.tex -o a.jpg", ".svg and .png"),
            ("p.tex -o a.svg --dpi 100", "sharp"),
            ("p.tex -o a.png --dpi 0", "no number of dots"),
            ("-o a.png --math x --tex y", "one thing at a time"),
            ("-o a.png --figure x --page 2", "--pages is for a document"),
            ("-o a.png --math", "needs a formula"),
            ("-o a.png --json", "takes no --json"),
        ] {
            let e = parsed(args).unwrap_err();
            assert!(e.contains(says), "{args}: {e}");
        }
    }

    #[test]
    fn page_lists() {
        const END: usize = usize::MAX;
        assert_eq!(
            ranges("2, 4-6,8-,-3").unwrap(),
            [(2, 2), (4, 6), (8, END), (1, 3)]
        );
        for bad in ["", "0", "x", "5-3", "-", "1,,2", "1-2-3"] {
            assert!(ranges(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn files_of_pages_sort_as_the_pages_do() {
        let n = |page, pages| numbered(Path::new("d/talk.x.svg"), page, pages);
        assert_eq!(n(3, 9), Path::new("d/talk.x-3.svg"));
        assert_eq!(n(3, 120), Path::new("d/talk.x-003.svg"));
    }

    #[test]
    fn large_pages_are_drawn_one_at_a_time() {
        assert_eq!(workers(1, 1000), 1);
        assert_eq!(workers(500, 200_000_000), 1);
        assert!((1..=8).contains(&workers(500, 8_000_000)));
    }

    #[test]
    fn what_is_alone_follows_the_preamble() {
        let text = b"\\documentclass{book}\n% \\begin{document}\n\\newcommand\\R{r}\n\\begin{document}Text";
        let made = document(Some(text), &Alone::Math("\\R % note".into())).unwrap();
        let made = String::from_utf8(made).unwrap();
        assert!(
            made.starts_with("\\documentclass{book}\n% \\begin{document}\n\\newcommand\\R{r}\n")
        );
        assert!(made.contains("$\\displaystyle \\R % note\n$%\n") && !made.contains("Text"));
        assert!(document(Some(b"no document"), &Alone::Math("x".into())).is_none());
    }

    fn dot([r, g, b, a]: [u8; 4]) -> PremulRgba8 {
        PremulRgba8 { r, g, b, a }
    }

    /// A 4 by 3 picture on nothing with a red dot at (2, 1), half a black
    /// one at (1, 1), and a white one in the corner.
    fn dots() -> Dots {
        let mut dots = vec![dot([0; 4]); 12];
        dots[0] = dot([255; 4]);
        dots[5] = dot([0, 0, 0, 128]);
        dots[6] = dot([255, 0, 0, 255]);
        Dots {
            wide: 4,
            high: 3,
            dots,
        }
    }

    #[test]
    fn a_picture_is_cropped_to_what_is_seen() {
        let d = dots();
        assert_eq!(d.ink(), Some((1, 1, 2, 1)));
        let part = d.part((1, 1, 2, 1));
        assert_eq!(part.dots, [dot([0, 0, 0, 128]), dot([255, 0, 0, 255])]);
        let blank = Dots {
            wide: 1,
            high: 1,
            dots: vec![dot([255; 4])],
        };
        assert_eq!(blank.ink(), None);
    }

    fn read(png: Vec<u8>) -> (png::ColorType, Vec<u8>, u32) {
        let mut r = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut data = vec![0; r.output_buffer_size().unwrap()];
        r.next_frame(&mut data).unwrap();
        (r.info().color_type, data, r.info().pixel_dims.unwrap().xppu)
    }

    #[test]
    fn a_png_says_how_large_it_is() {
        let part = dots().part((1, 1, 2, 1));
        let (color, data, dots) = read(part.png(300.0, false).unwrap());
        assert_eq!(color, png::ColorType::Rgb);
        assert_eq!((data, dots), (vec![127, 127, 127, 255, 0, 0], 11811));
        let half = Dots {
            wide: 2,
            high: 1,
            dots: vec![dot([64, 0, 0, 128]), dot([0; 4])],
        };
        let (color, data, _) = read(half.png(72.0, true).unwrap());
        assert_eq!(color, png::ColorType::Rgba);
        assert_eq!(data, [128, 0, 0, 128, 0, 0, 0, 0]);
        let (color, data, _) = read(part.part((0, 0, 1, 1)).png(72.0, false).unwrap());
        assert_eq!((color, data), (png::ColorType::Grayscale, vec![127]));
    }
}
