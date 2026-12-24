//! `flashtex web`: the document as one web page, a file to put anywhere.
//!
//! ```text
//! flashtex web [<main.tex>|<dir>] [-o paper.html] [--title TITLE]
//!              [--no-tools] [--host PATH] [--mode classic|unicode] [-q]
//! ```
//!
//! The pages look as in the PDF: each is a drawing made from the very PDF
//! `flashtex build` writes (`svg.rs`), with its words over it, to find and
//! copy, and its links. The file needs nothing else, asks for nothing over
//! the network and works without scripts (they only fit the words to the
//! letters they lie on).

use super::doc::{Doc, Update};
use super::{escaped, svg};
use crate::lsp::index;
use crate::{progress, usage, Opts, Progress, Session, HOST_LOST};
use flashtex_display_list::client::Event;
use flashtex_display_list::json::Json;
use hayro_svg::hayro_interpret::hayro_syntax::object::{self, Dict, Object};
use hayro_svg::hayro_interpret::hayro_syntax::Pdf;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::process::ExitCode;

const PAGE: &str = include_str!("web.html");

pub fn run(args: &[String]) -> ExitCode {
    let mut rest = Vec::new();
    let mut title = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--title" => match it.next() {
                Some(t) => title = Some(t.clone()),
                None => return usage("--title needs a title"),
            },
            "--json" | "--interval" => return usage(&format!("web takes no {a}")),
            _ => rest.push(a.clone()),
        }
    }
    let o = match Opts::parse(&rest) {
        Ok(o) => o,
        Err(e) => return usage(&e),
    };
    let p = Progress::new(progress::Mode::detect(o.progress, o.quiet));
    let made = Session::open(&o, false, &p).and_then(|mut s| write(&mut s, &o, title, &p));
    p.end();
    made.unwrap_or_else(|e| {
        eprintln!("flashtex: {e}");
        ExitCode::from(1)
    })
}

fn write(
    s: &mut Session,
    o: &Opts,
    title: Option<String>,
    p: &Progress,
) -> Result<ExitCode, String> {
    let target = match &o.out {
        Some(out) => out.clone(),
        None => s.project.target(None).with_extension("html"),
    };
    // (a page of the same name may be someone's work)
    if o.out.is_none() && std::fs::read(&target).is_ok_and(|b| !ours(&b)) {
        return Err(format!(
            "{} is there and not made by flashtex web: name the page with -o",
            target.display()
        ));
    }
    let first = s.settle(o, p)?;
    let doc = exported(s)?;
    let pdf = doc.pdf.as_ref().ok_or("TeX made no PDF")?;
    let title = title
        .or_else(|| pdf.metadata().title.as_deref().map(text))
        .filter(|t| !t.trim().is_empty())
        .or_else(|| {
            let main = std::fs::read(s.project.root.join(&s.project.main)).ok()?;
            index::title(&String::from_utf8_lossy(&main))
        })
        .unwrap_or_else(|| s.project.jobname());
    let html = page(&doc, pdf, &title);
    std::fs::write(&target, &html).map_err(|e| format!("{}: {e}", target.display()))?;
    p.end();
    let errors = first.errors();
    if !o.quiet {
        let size = match html.len() {
            n if n < 1_000_000 => format!("{} KB", n.div_ceil(1000)),
            n => format!("{:.1} MB", n as f64 / 1e6),
        };
        let pages = doc.pages.len();
        eprintln!(
            "flashtex: wrote {} ({pages} page{}, {size}){}",
            target.display(),
            if pages == 1 { "" } else { "s" },
            match errors {
                0 => String::new(),
                n => format!(", {n} error(s)"),
            }
        );
    }
    Ok(if errors == 0 && first.tool_failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

/// Whether a file is a page this made.
fn ours(b: &[u8]) -> bool {
    let start = String::from_utf8_lossy(&b[..b.len().min(2000)]);
    start.contains("<meta name=\"generator\" content=\"FlashTeX\">")
}

/// The PDF `build` writes, and what the host says of its pages.
fn exported(s: &mut Session) -> Result<Doc, String> {
    let req = s.request(false, true);
    let lost = |e: String| format!("{HOST_LOST}{e}");
    s.client.compile(&req).map_err(|e| lost(e.to_string()))?;
    let mut doc = Doc::default();
    loop {
        let e = s.client.next_event().map_err(|e| lost(e.to_string()))?;
        let e = e.ok_or_else(|| lost("the host closed the connection".into()))?;
        let done = match &e {
            Event::Done(j) if j.int_field("id") == Some(req.id) => Some(j.clone()),
            Event::Error(j) if j.int_field("id").is_none_or(|i| i == req.id) => {
                return Err(j.str_field("message").unwrap_or("the host failed").into());
            }
            _ => None,
        };
        if let Some(u) = Update::of(e, 1) {
            doc.kept.apply(u);
        }
        let Some(j) = done else { continue };
        let status = j.str_field("status").unwrap_or("?");
        let pdf = j
            .str_field("pdf")
            .filter(|_| matches!(status, "ok" | "error"));
        let bytes = pdf.and_then(|p| std::fs::read(p).ok());
        let bytes = bytes.ok_or_else(|| format!("no PDF ({status})"))?;
        if !doc.show(bytes) {
            return Err("the PDF does not have the pages the host told of".into());
        }
        return Ok(doc);
    }
}

fn number(j: &Json) -> f64 {
    match j {
        Json::Num(n) => *n,
        Json::Int(n) => *n as f64,
        _ => 0.0,
    }
}

/// A part of `all`, in percent, short.
fn share(v: f64, all: f64) -> f64 {
    (v / all * 1e4).round() / 100.0
}

fn page(doc: &Doc, pdf: &Pdf, title: &str) -> String {
    let pages = pdf.pages();
    let drawn: Vec<svg::Drawn> = pages.iter().map(svg::draw).collect();
    // What links and contents go to: a page, and a height on it.
    let mut goals: BTreeSet<(usize, u32)> = BTreeSet::new();
    let mut goal = |(page, y): (usize, f64)| {
        let g = (
            page,
            (y.max(0.0) / doc.pages[page].h * 1000.0).min(999.0) as u32,
        );
        goals.insert(g);
        format!("#p{}-{}", g.0 + 1, g.1)
    };
    let mut contents = String::new();
    let (all, mut depth) = (outline(pdf), 0);
    for (deep, name, to) in &all {
        let Some(to) = doc.named(to) else { continue };
        // (an entry's own entries are inside it)
        let deep = (*deep).min(depth + 1);
        if deep > depth {
            contents.push_str("<ol>");
            depth = deep;
        } else {
            contents.push_str("</li>");
            contents.push_str(&"</ol></li>".repeat(depth - deep));
            depth = deep;
        }
        let _ = write!(
            contents,
            "<li><a href=\"{}\">{}</a>",
            goal(to),
            escaped(name)
        );
    }
    contents.push_str(&"</li></ol>".repeat(depth));
    let mut over: Vec<String> = Vec::new();
    for (n, d) in drawn.iter().enumerate() {
        let (w, h) = (doc.pages[n].w, doc.pages[n].h);
        let mut out = String::new();
        let said = doc.over(n, &d.rows);
        let list = |key| {
            said.as_ref()
                .and_then(|o| o.get(key)?.as_array())
                .unwrap_or(&[])
        };
        for r in list("rows") {
            let Some([x, y, turn, em, width, Json::Str(words)]) = r.as_array() else {
                continue;
            };
            let [x, y, turn, em, width] = [x, y, turn, em, width].map(number);
            let _ = write!(
                out,
                "<p style=\"left:{}%;top:{}%;font-size:{}cqw{}\" data-w=\"{:.3}\">{}</p>",
                share(x, w),
                share(y - 0.8 * em, h),
                share(em, w),
                if turn == 0.0 {
                    String::new()
                } else {
                    format!(";rotate:{turn}deg")
                },
                width / em.max(0.01),
                escaped(words)
            );
        }
        for l in list("links") {
            let Some([x, y, wide, high, to, Json::Str(border)]) = l.as_array() else {
                continue;
            };
            let [x, y, wide, high] = [x, y, wide, high].map(number);
            let (to, name) = match to {
                Json::Str(u) => (escaped(u), escaped(u)),
                Json::Int(i) => match doc.target(n, *i as usize) {
                    Some(t) => (goal(t), format!("Page {}", t.0 + 1)),
                    None => continue,
                },
                _ => continue,
            };
            let _ = write!(
                out,
                "<a href=\"{to}\" title=\"{name}\" style=\"left:{}%;top:{}%;width:{}%;height:{}%;{border}\"></a>",
                share(x, w),
                share(y, h),
                share(wide, w),
                share(high, h),
            );
        }
        over.push(out);
    }
    let mut body = String::new();
    for (n, (d, over)) in drawn.iter().zip(&over).enumerate() {
        let (w, h) = (doc.pages[n].w, doc.pages[n].h);
        let _ = write!(
            body,
            "<section id=\"p{0}\" aria-label=\"Page {0}\" style=\"--w:{w};--h:{h}\"><img alt=\"\" src=\"data:image/svg+xml,",
            n + 1
        );
        quoted(&d.svg, &mut body);
        body.push_str("\">");
        for (_, y) in goals.iter().filter(|g| g.0 == n) {
            let _ = write!(
                body,
                "<i id=\"p{}-{y}\" style=\"top:{}%\"></i>",
                n + 1,
                *y as f64 / 10.0
            );
        }
        body.push_str(over);
        body.push_str("</section>\n");
    }
    let (w, h) = doc.pages.first().map_or((612.0, 792.0), |p| (p.w, p.h));
    if !contents.is_empty() {
        contents = format!("<details><summary>Contents</summary><nav>{contents}</nav></details>");
    }
    let count = match doc.pages.len() {
        1 => "1 page".into(),
        n => format!("{n} pages"),
    };
    // (the document's own words last: what they say is not looked at)
    PAGE.replace("{SIZE}", &format!("{w}pt {h}pt"))
        .replace("{COUNT}", &count)
        .replace("{TITLE}", &escaped(title).replace('{', "&#123;"))
        .replace("{CONTENTS}", &contents.replace('{', "&#123;"))
        .replace("{PAGES}", &body)
}

/// An SVG in a `data:` address in an attribute.
fn quoted(svg: &str, out: &mut String) {
    for c in svg.chars() {
        match c {
            // (as good, and not to be written as three letters)
            '"' => out.push('\''),
            '\'' => out.push_str("%27"),
            '%' => out.push_str("%25"),
            '#' => out.push_str("%23"),
            '&' => out.push_str("%26"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            '\n' | '\r' | '\t' => out.push(' '),
            c => out.push(c),
        }
    }
}

/// The PDF's outline (hyperref's bookmarks): how deep, the name, and the
/// name of the place.
fn outline(pdf: &Pdf) -> Vec<(usize, String, Vec<u8>)> {
    fn walk(first: Option<Dict<'_>>, deep: usize, out: &mut Vec<(usize, String, Vec<u8>)>) {
        let mut next = first;
        while let Some(d) = next {
            // (a file may say that an entry follows itself)
            if deep > 8 || out.len() > 5000 {
                return;
            }
            let to = d.get::<object::String<'_>>("Dest").or_else(|| {
                let a = d.get::<Dict<'_>>("A")?;
                a.get::<object::String<'_>>("D")
            });
            if let (Some(name), Some(to)) = (d.get::<object::String<'_>>("Title"), to) {
                out.push((deep, text(name.as_bytes()), to.as_bytes().to_vec()));
            }
            walk(d.get("First"), deep + 1, out);
            next = d.get("Next");
        }
    }
    let mut out = Vec::new();
    let x = pdf.xref();
    let root = x.get::<Object<'_>>(x.root_id());
    if let Some(Object::Dict(root)) = root {
        let top = root.get::<Dict<'_>>("Outlines");
        walk(top.and_then(|o| o.get("First")), 1, &mut out);
    }
    out
}

/// A PDF's text string.
fn text(b: &[u8]) -> String {
    if let Some(wide) = b.strip_prefix(&[0xfe, 0xff]) {
        let units: Vec<u16> = (wide.chunks_exact(2))
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(utf8) = b.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8_lossy(utf8).into_owned();
    }
    // PDFDocEncoding: Latin 1, but for these.
    const FROM_80: &str = "•†‡…—–ƒ⁄‹›−‰„“”‘’‚™ﬁﬂŁŒŠŸŽıłœšž";
    const FROM_18: &str = "˘ˇˆ˙˝˛˚˜";
    let one = |c: &u8| match c {
        0x18..=0x1f => FROM_18.chars().nth(*c as usize - 0x18),
        0x80..=0x9e => FROM_80.chars().nth(*c as usize - 0x80),
        0xa0 => Some('€'),
        c => Some(*c as char),
    };
    b.iter().filter_map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_own_pages_are_known() {
        assert!(ours(PAGE.as_bytes()));
        assert!(!ours(b"<html><p>Mine</p></html>"));
    }

    #[test]
    fn a_pdfs_text_is_read() {
        assert_eq!(text(b"plain"), "plain");
        assert_eq!(text(b"\x8dq\x8e \xe9 \x93"), "“q” é ﬁ");
        assert_eq!(text(b"\xfe\xff\x00G\x00\xf6\x03\xb1"), "Göα");
    }

    #[test]
    fn a_drawing_is_an_address() {
        let mut out = String::new();
        quoted("<a b=\"#c\">&amp; 50%'\n</a>", &mut out);
        assert_eq!(out, "%3Ca b='%23c'%3E%26amp; 50%25%27 %3C/a%3E");
    }
}
