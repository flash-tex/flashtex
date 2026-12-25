//! `flashtex web --reflow` and `-o paper.epub`: the paper as text that fits
//! the screen it is read on, instead of pages.
//!
//! The paper is typeset with LaTeX's own tags, as `accessible` does
//! (`access/`), so what is a heading, a list, a table or a footnote is what
//! LaTeX says it is, with every macro already done. Text becomes text; a
//! formula or a picture is a drawing from the very PDF (`preview/svg.rs`),
//! as large as the text around it, with its LaTeX source as its name.

mod epub;
mod html;
mod tree;

use crate::access::{pdf, tagged, AccessOpts};
use crate::diff::{pdfdoc::walk, pdftext};
use crate::lsp::index;
use crate::preview::{escaped, svg};
use crate::{Opts, Progress};
use hayro_svg::hayro_interpret::hayro_syntax::Pdf;
use html::{Heading, Made, Paper, Place};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::process::ExitCode;

const PAGE: &str = include_str!("page.html");
const CSS: &str = include_str!("text.css");

/// Before the paper's first line: no word and no formula is broken at a
/// line's end, for the lines are not those that will be read.
/// Nor is the space in a formula stretched to fill a line. A TikZ picture is
/// tagged as one picture, not as the words in it.
const WHOLE: &str = "\\AddToHook{begindocument/end}{\\hyphenpenalty10000 \
    \\exhyphenpenalty10000 \\relpenalty10000 \\binoppenalty10000 \
    \\medmuskip4mu\\relax\\thickmuskip5mu\\relax}\
    \\AddToHook{package/url/after}{\\mathchardef\\UrlBreakPenalty=10000 \
    \\mathchardef\\UrlBigBreakPenalty=10000 }\
    \\IfSocketPlugExistsTF{tagsupport/tikz/picture/begin}{alt}{\
    \\AssignTaggingSocketPlug{tikz/picture/begin}{alt}\
    \\AssignTaggingSocketPlug{tikz/picture/end}{alt}}{}";

/// A paper to be read: its text and what the text is drawn with.
struct Read {
    title: String,
    author: Option<String>,
    lang: String,
    made: Made,
    defs: String,
}

/// Whether the output's name asks for an e-book.
pub fn is_epub(o: &Opts) -> bool {
    let ext = o.out.as_ref().and_then(|p| p.extension());
    ext.is_some_and(|e| e.eq_ignore_ascii_case("epub"))
}

pub fn write(
    o: &Opts,
    title: Option<String>,
    lang: Option<String>,
    ours: impl Fn(&[u8]) -> bool,
    p: &Progress,
) -> Result<ExitCode, String> {
    let mut access = AccessOpts::default();
    access.build = Opts {
        out: None,
        ..o.clone()
    };
    access.lang = lang;
    let t = tagged(&access, WHOLE, p)?;
    let target = match &o.out {
        Some(out) => out.clone(),
        None => t.mine.root.join(format!("{}.html", t.mine.jobname())),
    };
    if o.out.is_none() && std::fs::read(&target).is_ok_and(|b| !ours(&b)) {
        return Err(format!(
            "{} is there and not made by flashtex web: name the page with -o",
            target.display()
        ));
    }
    let file = &t.paper.file;
    let of_info = |key: &str| match file.info().and_then(|i| file.get(i, key)) {
        Some(flashtex_pdf::reader::Obj::String(s)) => {
            Some(tree::text(s)).filter(|t| !t.trim().is_empty())
        }
        _ => None,
    };
    let (made, defs) = made(&t.paper.bytes, file)?;
    let main = std::fs::read(t.mine.root.join(&t.mine.main)).unwrap_or_default();
    let read = Read {
        title: title
            .or_else(|| made.title.clone())
            // (`$` around what is a formula in it)
            .or_else(|| of_info("Title").map(|t| t.replace('$', "")))
            .or_else(|| index::title(&String::from_utf8_lossy(&main)))
            .unwrap_or_else(|| t.mine.jobname()),
        author: of_info("Author"),
        lang: t.lang.clone().unwrap_or_else(|| "en".into()),
        made,
        defs,
    };
    let bytes = match is_epub(o) {
        true => epub::write(&read)?,
        false => page(&read).into_bytes(),
    };
    std::fs::write(&target, &bytes).map_err(|e| format!("{}: {e}", target.display()))?;
    p.end();
    let errors = t.paper.errors.len();
    if !o.quiet {
        eprintln!(
            "flashtex: wrote {} ({}){}",
            target.display(),
            crate::preview::web::size(bytes.len()),
            match errors {
                0 => String::new(),
                n => format!(", {n} error(s)"),
            }
        );
        for e in t.paper.errors.iter().take(5) {
            eprintln!("flashtex: {e}");
        }
        for line in left(&pdf::pages(&t.paper.bytes, file)?.left) {
            eprintln!("flashtex: {line}");
        }
    }
    Ok(match errors {
        0 => ExitCode::SUCCESS,
        _ => ExitCode::from(1),
    })
}

/// What is on the pages but not in the text: LaTeX did not say what it is.
fn left(left: &[(usize, pdf::Left)]) -> Vec<String> {
    let mut out = Vec::new();
    for (kind, what) in [
        (pdf::Left::Text, "text"),
        (pdf::Left::Picture, "a picture"),
        (pdf::Left::Drawing, "a drawing"),
    ] {
        let mut pages: Vec<String> = (left.iter())
            .filter(|l| l.1 == kind)
            .map(|l| l.0.to_string())
            .collect();
        let more = pages.len().saturating_sub(8);
        pages.truncate(8);
        if !pages.is_empty() {
            out.push(format!(
                "not in it: {what} of the PDF's page {}{}, which a package set without a tag",
                pages.join(", "),
                match more {
                    0 => String::new(),
                    n => format!(" and {n} more"),
                }
            ));
        }
    }
    out
}

/// The text of a tagged PDF, and what its drawings are made of.
fn made(bytes: &[u8], file: &flashtex_pdf::reader::PdfFile) -> Result<(Made, String), String> {
    let tagged = tree::read(file).ok_or("the PDF has no tags")?;
    let mut nums = Vec::new();
    let root = file.catalog()?.get("Pages").ok_or("no /Pages")?;
    walk(file, root, &mut nums, 0)?;
    let letters = pdftext::letters(file, &nums)?;
    let mut wanted: Vec<HashMap<i32, usize>> = vec![HashMap::new(); nums.len()];
    let mut places: HashMap<tree::Id, Vec<Place>> = HashMap::new();
    let mut parts = 0;
    let frames = frames(&tagged, &letters.nested);
    // (a formula in a picture is of the picture)
    let mut inside = HashSet::new();
    tagged.each(&tagged.kids, &mut |n| {
        let node = &tagged.nodes[n];
        if inside.contains(&n) || !matches!(node.role.as_str(), "Formula" | "Figure") {
            return;
        }
        if frames.values().any(|f| *f == n) {
            return;
        }
        tagged.each(&node.kids, &mut |k| {
            inside.insert(k);
        });
        let mut marks = Vec::new();
        tagged.marks(&node.kids, &html::is_label, &mut marks);
        let mut of_page: HashMap<usize, usize> = HashMap::new();
        for (page, mark) in marks {
            let part = *of_page.entry(page).or_insert_with(|| {
                places
                    .entry(n)
                    .or_default()
                    .push(Place { part: parts, page });
                parts += 1;
                parts - 1
            });
            if let Some(w) = wanted.get_mut(page) {
                w.insert(mark, part);
            }
        }
    });
    let pdf = Pdf::new(bytes.to_vec()).map_err(|e| format!("the PDF cannot be read: {e:?}"))?;
    let drawn = svg::parts(&pdf, &wanted, parts);
    let made = html::write(&Paper {
        tagged: &tagged,
        letters: &letters,
        parts: &drawn.parts,
        rules: &drawn.rules,
        places: &places,
        frames: &frames,
    });
    Ok((made, drawn.defs))
}

/// The marked contents inside a picture that are of the text: the picture is
/// a box drawn around them (tcolorbox, mdframed), and no picture. Each with
/// the picture's element.
fn frames(t: &tree::Tagged, nested: &[Vec<(i32, i32)>]) -> HashMap<(usize, i32), tree::Id> {
    let mut of: HashMap<(usize, i32), tree::Id> = HashMap::new();
    let mut own: HashSet<(usize, i32)> = HashSet::new();
    t.each(&t.kids, &mut |n| {
        for k in &t.nodes[n].kids {
            if let tree::Kid::Mark(page, mark) = k {
                own.insert((*page, *mark));
                if t.nodes[n].role == "Figure" {
                    of.insert((*page, *mark), n);
                }
            }
        }
    });
    let mut out = HashMap::new();
    for (page, all) in nested.iter().enumerate() {
        for (outer, inner) in all {
            let inner = (page, *inner);
            // (a box in a box is of the outer one)
            let frame = (out.get(&(page, *outer))).or_else(|| of.get(&(page, *outer)));
            if let Some(f) = frame.filter(|_| own.contains(&inner)) {
                out.insert(inner, *f);
            }
        }
    }
    out
}

/// The headings as lists in lists.
fn contents(headings: &[Heading], href: impl Fn(&str) -> String) -> String {
    let mut out = String::new();
    let mut open: Vec<usize> = Vec::new();
    for h in headings {
        while open.len() > 1 && open.last().is_some_and(|l| *l > h.level) {
            // (an outer list only if this belongs in it)
            if open[open.len() - 2] < h.level {
                break;
            }
            open.pop();
            out.push_str("</li></ol>");
        }
        match open.last() {
            Some(l) if *l >= h.level => out.push_str("</li>"),
            _ => {
                out.push_str("<ol>");
                open.push(h.level);
            }
        }
        let _ = write!(out, "<li><a href=\"{}\">{}</a>", href(&h.id), h.html);
    }
    for _ in &open {
        out.push_str("</li></ol>");
    }
    out
}

fn page(r: &Read) -> String {
    let contents = match r.made.headings.len() {
        0 | 1 => String::new(),
        _ => format!(
            "<details><summary lang=\"en\">Contents</summary><nav>{}</nav></details>",
            contents(&r.made.headings, |id| format!("#{id}")).replace('{', "&#123;")
        ),
    };
    PAGE.replace("{LANG}", &format!(" lang=\"{}\"", r.lang))
        .replace("{CSS}", CSS)
        .replace("{TITLE}", &escaped(&r.title).replace('{', "&#123;"))
        .replace("{CONTENTS}", &contents)
        .replace("{DEFS}", &r.defs)
        .replace("{TEXT}", &r.made.html)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(level: usize, id: &str) -> Heading {
        Heading {
            level,
            id: id.into(),
            html: id.into(),
        }
    }

    #[test]
    fn contents_nest_by_level() {
        let list = |hs: &[Heading]| {
            contents(hs, |id| id.into())
                .replace("<ol>", "(")
                .replace("</ol>", ")")
                .replace("</li>", "")
                .replace("</a>", "")
                .replace("<li><a href=", "")
        };
        let flat = list(&[h(1, "a"), h(2, "b"), h(2, "c"), h(1, "d")]);
        assert_eq!(flat, "(\"a\">a(\"b\">b\"c\">c)\"d\">d)");
        // A first heading of a low level does not break the lists.
        let odd = list(&[h(3, "a"), h(1, "b"), h(3, "c"), h(2, "d")]);
        assert_eq!(odd.matches('(').count(), odd.matches(')').count());
        assert_eq!(contents(&[], |id| id.into()), "");
    }
}
