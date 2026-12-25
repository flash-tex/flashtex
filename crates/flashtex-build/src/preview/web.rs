//! `flashtex web`: the document as one web page, a file to put anywhere.
//!
//! ```text
//! flashtex web [<main.tex>|<dir>] [-o paper.html] [--title TITLE]
//!              [--notes] [--no-tools] [--host PATH]
//!              [--mode classic|unicode] [-q]
//! flashtex web [<main.tex>|<dir>] --reflow|-o paper.epub [--lang TAG] …
//! ```
//!
//! The pages look as in the PDF: each is a drawing made from the very PDF
//! `flashtex build` writes (`svg.rs`), with its words over it, to find and
//! copy, and its links. The file needs nothing else, asks for nothing over
//! the network and works without scripts (they fit the words to the letters
//! they lie on, and show slides one at a time). With `--reflow` it is text
//! that fits the screen instead (`flow/`), and an `.epub` is an e-book.

use super::doc::{Doc, Kept};
use super::{escaped, svg, talk, with_show};
use crate::diff::overlay;
use crate::lsp::{index, words};
use crate::{flow, progress, usage, Opts, Progress, Project, Session, WorkDir};
use flashtex_display_list::json::Json;
use hayro_svg::hayro_interpret::hayro_syntax::object::{self, Dict, Object};
use hayro_svg::hayro_interpret::hayro_syntax::page::Page;
use hayro_svg::hayro_interpret::hayro_syntax::Pdf;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

const PAGE: &str = include_str!("web.html");

/// What `web` takes that `build` does not.
#[derive(Default)]
pub struct Asked {
    pub title: Option<String>,
    pub lang: Option<String>,
    notes: bool,
    /// `--overlay LIST`: files of the project replaced, as `diff` has it.
    pub overlay: Option<PathBuf>,
    /// `--progress`: a line on stderr when a stage begins, for a program.
    pub stages: bool,
}

pub fn run(args: &[String]) -> ExitCode {
    let mut rest = Vec::new();
    let (mut web, mut reflow) = (Asked::default(), false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--title" => match it.next() {
                Some(t) => web.title = Some(t.clone()),
                None => return usage("--title needs a title"),
            },
            "--notes" => web.notes = true,
            "--progress" => web.stages = true,
            "--overlay" => match it.next() {
                Some(list) => web.overlay = Some(list.into()),
                None => return usage("--overlay needs a list file"),
            },
            "--reflow" => reflow = true,
            "--lang" => match it.next().map(|l| crate::access::language_tag(l)) {
                Some(Ok(l)) => web.lang = Some(l),
                Some(Err(e)) => return usage(&e),
                None => return usage("--lang needs a language, like en-GB"),
            },
            "--json" | "--interval" => return usage(&format!("web takes no {a}")),
            _ => rest.push(a.clone()),
        }
    }
    let o = match Opts::parse(&rest) {
        Ok(o) => o,
        Err(e) => return usage(&e),
    };
    let reflow = reflow || flow::is_epub(&o);
    if reflow && web.notes {
        return usage("--notes is for pages: not with --reflow or an .epub");
    }
    if web.lang.is_some() && !reflow {
        return usage("--lang goes with --reflow or an .epub");
    }
    let p = Progress::new(progress::Mode::detect(o.progress, o.quiet));
    let made = match reflow {
        true => flow::write(&o, &web, ours, &p),
        false => write(&o, &web, &p),
    };
    p.end();
    made.unwrap_or_else(|e| {
        eprintln!("flashtex: {e}");
        ExitCode::from(1)
    })
}

fn write(o: &Opts, web: &Asked, p: &Progress) -> Result<ExitCode, String> {
    let mine = Project::resolve(o.target.as_deref())?;
    let target = match &o.out {
        Some(out) => out.clone(),
        None => mine.target(None).with_extension("html"),
    };
    // (a page of the same name may be someone's work)
    if o.out.is_none() && std::fs::read(&target).is_ok_and(|b| !ours(&b)) {
        return Err(format!(
            "{} is there and not made by flashtex web: name the page with -o",
            target.display()
        ));
    }
    let (copy, mut o) = (WorkDir::new()?, o.clone());
    if let Some(list) = &web.overlay {
        let list = std::fs::read(list).map_err(|e| format!("{}: {e}", list.display()))?;
        o.project = Some(Project {
            root: overlay::shadow(&mine.root, &overlay::parse(&list)?, &copy.0.join("p"))?,
            main: mine.main.clone(),
        });
    }
    let stage = |what: &str| {
        if web.stages && !o.quiet {
            eprintln!("flashtex: web: {what}");
        }
    };
    stage("typesetting");
    let s = &mut Session::open(&o, false, p)?;
    let (made, kept) = s.typeset_pages(&o, p)?;
    let doc = document(&made, kept)?;
    stage("reading");
    let pdf = doc.pdf.as_ref().ok_or("TeX made no PDF")?;
    let main = std::fs::read(s.project.root.join(&s.project.main)).unwrap_or_default();
    let main = String::from_utf8_lossy(&main);
    let title = (web.title.clone())
        .or_else(|| pdf.metadata().title.as_deref().map(text))
        .filter(|t| !t.trim().is_empty())
        .or_else(|| index::title(&main))
        .unwrap_or_else(|| s.project.jobname());
    let lang = said_language(pdf).or_else(|| Some(language(&main)?.into()));
    let job = s.project.jobname();
    let notes = talk::of_pages(
        &doc.kept.marks(),
        &talk::frame_pages(&s.work.out(), &job),
        &s.project.root,
    );
    let some = notes.iter().any(|n| !n.is_empty());
    let html = page(
        &doc,
        pdf,
        &title,
        lang.as_deref(),
        if web.notes { &notes } else { &[] },
    );
    std::fs::write(&target, &html).map_err(|e| format!("{}: {e}", target.display()))?;
    p.end();
    let errors = made.errors();
    if !o.quiet {
        let size = size(html.len());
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
        // (whoever gets the page could read them)
        if some && !web.notes {
            eprintln!(
                "flashtex: the notes for the speaker are not in it (--notes puts them there)"
            );
        } else if web.notes && !some {
            eprintln!("flashtex: no slide has a \\note for the speaker");
        }
    }
    Ok(if errors == 0 && made.tool_failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

/// A file's size, for people.
pub(crate) fn size(bytes: usize) -> String {
    match bytes {
        n if n < 1_000_000 => format!("{} KB", n.div_ceil(1000)),
        n => format!("{:.1} MB", n as f64 / 1e6),
    }
}

/// Whether a file is a page this made.
fn ours(b: &[u8]) -> bool {
    let start = String::from_utf8_lossy(&b[..b.len().min(2000)]);
    start.contains("<meta name=\"generator\" content=\"FlashTeX\">")
}

/// The PDF `build` writes, and what the host says of its pages (`kept`).
fn document(out: &crate::Outcome, kept: Kept) -> Result<Doc, String> {
    let mut doc = Doc::default();
    doc.kept = kept;
    let made = matches!(out.status.as_str(), "ok" | "error");
    let pdf = out.pdf.as_ref().filter(|_| made);
    let bytes = pdf.and_then(|f| std::fs::read(f).ok());
    let bytes = bytes.ok_or_else(|| format!("no PDF ({})", out.status))?;
    if !doc.show(bytes) {
        return Err("the PDF does not have the pages the host told of".into());
    }
    Ok(doc)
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

/// Every page as a drawing, in order: each core takes the next there is.
fn drawn(pages: &[Page]) -> Vec<svg::Drawn> {
    let (next, all) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let draw = || loop {
        let n = next.fetch_add(1, Ordering::Relaxed);
        let Some(page) = pages.get(n) else { return };
        let made = svg::draw(page);
        let mut all = all.lock().unwrap_or_else(PoisonError::into_inner);
        all.push((n, made));
    };
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    // (a page that cannot be drawn ends the command, whichever thread has it)
    std::thread::scope(|s| {
        for _ in 1..cores.min(8).min(pages.len()) {
            // (the others do its pages when there is no room for it)
            let _ = std::thread::Builder::new()
                .stack_size(8 << 20)
                .spawn_scoped(s, draw);
        }
        draw();
    });
    let mut all = all.into_inner().unwrap_or_else(PoisonError::into_inner);
    all.sort_unstable_by_key(|(n, _)| *n);
    all.into_iter().map(|(_, d)| d).collect()
}

fn page(doc: &Doc, pdf: &Pdf, title: &str, lang: Option<&str>, notes: &[Vec<String>]) -> String {
    let pages = pdf.pages();
    let drawn = drawn(pages);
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
        contents = format!(
            "<details><summary lang=\"en\">Contents</summary><nav>{contents}</nav></details>"
        );
    }
    let count = match doc.pages.len() {
        1 => "1 page".into(),
        n => format!("{n} pages"),
    };
    let notes = talk::json(notes).to_string();
    // (the document's own words last: what they say is not looked at)
    let lang = lang.map_or(String::new(), |l| format!(" lang=\"{l}\""));
    with_show(PAGE)
        .replace("{LANG}", &lang)
        .replace("{SIZE}", &format!("{w}pt {h}pt"))
        .replace("{COUNT}", &count)
        // (as good in JSON, and no end of the script)
        .replace(
            "{NOTES}",
            &notes.replace('<', "\\u003c").replace('{', "\\u007b"),
        )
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
    if let Some(root) = catalog(pdf) {
        let top = root.get::<Dict<'_>>("Outlines");
        walk(top.and_then(|o| o.get("First")), 1, &mut out);
    }
    out
}

fn catalog(pdf: &Pdf) -> Option<Dict<'_>> {
    let x = pdf.xref();
    match x.get::<Object<'_>>(x.root_id())? {
        Object::Dict(root) => Some(root),
        _ => None,
    }
}

/// The language the PDF says it is in (hyperref's `pdflang`).
fn said_language(pdf: &Pdf) -> Option<String> {
    let said = text(catalog(pdf)?.get::<object::String<'_>>("Lang")?.as_bytes());
    let good = |c: char| c.is_ascii_alphanumeric() || c == '-';
    ((2..36).contains(&said.len()) && said.chars().all(good)).then_some(said)
}

/// Languages as babel and polyglossia name them, and as a web page does.
const LANGUAGES: &str = "acadian fr-CA, afrikaans af, albanian sq, american en-US, arabic ar, \
    armenian hy, australian en-AU, austrian de-AT, bahasa id, basque eu, belarusian be, \
    bengali bn, bosnian bs, brazil pt-BR, brazilian pt-BR, breton br, british en-GB, \
    bulgarian bg, canadian en-CA, canadien fr-CA, catalan ca, chinese zh, croatian hr, czech cs, \
    danish da, dutch nl, english en, esperanto eo, estonian et, farsi fa, finnish fi, \
    francais fr, french fr, frenchb fr, galician gl, georgian ka, german de, germanb de, \
    greek el, hebrew he, hindi hi, hungarian hu, icelandic is, indonesian id, irish ga, \
    italian it, japanese ja, kazakh kk, khmer km, korean ko, kurmanji ku, latin la, latvian lv, \
    lithuanian lt, macedonian mk, magyar hu, malay ms, marathi mr, mongolian mn, naustrian de-AT, \
    newzealand en-NZ, ngerman de, norsk nb, norwegian nb, nswissgerman de-CH, nynorsk nn, \
    occitan oc, persian fa, polish pl, portuges pt-PT, portuguese pt-PT, romanian ro, russian ru, \
    scottish gd, serbian sr-Latn, serbianc sr-Cyrl, slovak sk, slovene sl, slovenian sl, \
    spanish es, swedish sv, swissgerman de-CH, tamil ta, telugu te, thai th, turkish tr, \
    ukenglish en-GB, ukrainian uk, urdu ur, usenglish en-US, vietnamese vi, welsh cy";

/// The language a document is mainly in, as its preamble says with babel,
/// polyglossia or ctex. None: it does not say.
fn language(source: &str) -> Option<&'static str> {
    let code = |name: &str| {
        let name = name.trim().to_ascii_lowercase();
        let of = |l: &'static str| l.trim().split_once(' ').filter(|l| l.0 == name);
        LANGUAGES.split(',').find_map(of).map(|l| l.1)
    };
    let preamble = source.split("\\begin{document}").next()?;
    let plain: String = (preamble.lines())
        .map(|l| &l[..words::comment(l).unwrap_or(l.len())])
        .collect::<Vec<_>>()
        .join("\n");
    // Each time a command is given: its options, and what is in its braces.
    let given = |command: &str| -> Vec<(&str, &str)> {
        let one = |(i, _): (usize, &str)| {
            let t = plain[i + command.len()..].trim_start();
            let (options, t) = match t.strip_prefix('[') {
                Some(t) => t.split_once(']')?,
                None => ("", t),
            };
            Some((
                options,
                t.trim_start().strip_prefix('{')?.split_once('}')?.0,
            ))
        };
        plain.match_indices(command).filter_map(one).collect()
    };
    // The one that `main=` names, else the last.
    let main = |options: &str| {
        let named = |o: &str| {
            code(
                o.trim()
                    .strip_prefix("main")?
                    .trim_start()
                    .strip_prefix('=')?,
            )
        };
        (options.split(',').find_map(named)).or_else(|| options.split(',').rev().find_map(code))
    };
    for command in ["\\setdefaultlanguage", "\\setmainlanguage"] {
        if let Some((_, name)) = given(command).first() {
            return code(name);
        }
    }
    let provided = given("\\babelprovide");
    let provided = provided
        .iter()
        .find(|p| p.0.split(',').any(|o| o.trim() == "main"));
    if let Some((_, name)) = provided {
        return code(name);
    }
    let (packages, classes) = (given("\\usepackage"), given("\\documentclass"));
    let load = |name: &str| {
        packages
            .iter()
            .find(|p| p.1.split(',').any(|n| n.trim() == name))
    };
    if let Some((options, _)) = load("babel") {
        return main(options).or_else(|| main(classes.first()?.0));
    }
    let chinese = load("ctex").is_some() || classes.iter().any(|c| c.1.starts_with("ctex"));
    chinese.then_some("zh")
}

/// A PDF's text string.
fn text(b: &[u8]) -> String {
    if let Some(wide) = b.strip_prefix(&[0xfe, 0xff]) {
        let units: Vec<u16> = (wide.as_chunks().0.iter())
            .map(|c| u16::from_be_bytes(*c))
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
    fn a_documents_language_is_known() {
        let of = |t: &str| {
            language(&format!(
                "{t}\n\\begin{{document}}\n\\usepackage[thai]{{babel}}"
            ))
        };
        for (t, l) in [
            ("\\documentclass{article}", None),
            ("\\usepackage[english, ngerman]{babel}", Some("de")),
            ("\\usepackage[main=french,english]{babel}", Some("fr")),
            ("\\usepackage[main = UKenglish, german]{babel}", Some("en-GB")),
            ("\\documentclass[11pt,brazil,a4paper]{article}\n\\usepackage{babel}", Some("pt-BR")),
            ("\\documentclass[ngerman]{article}", None),
            ("\\usepackage[ngerman,\n  shorthands=off]{babel}", Some("de")),
            ("%\\usepackage[ngerman]{babel}", None),
            ("\\usepackage[klingon]{babel}", None),
            ("\\usepackage[english]{babel}\n\\babelprovide[import, main]{hindi}", Some("hi")),
            ("\\usepackage{polyglossia}\\setdefaultlanguage[variant=us]{english}\\setotherlanguage{greek}", Some("en")),
            ("\\setmainlanguage{russian}", Some("ru")),
            ("\\documentclass[UTF8]{ctexart}", Some("zh")),
            ("\\usepackage[english", None),
        ] {
            assert_eq!(of(t), l, "{t}");
        }
        let names: Vec<_> = LANGUAGES
            .split(',')
            .map(|l| l.trim().split(' ').next())
            .collect();
        assert!(names.is_sorted() && names.iter().all(|n| n.is_some()));
    }

    #[test]
    fn a_drawing_is_an_address() {
        let mut out = String::new();
        quoted("<a b=\"#c\">&amp; 50%'\n</a>", &mut out);
        assert_eq!(out, "<a b='%23c'>%26amp; 50%25%27 </a>");
    }
}
