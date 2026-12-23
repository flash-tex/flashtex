//! A page's MediaBox and `/Rotate` from `\pdfpageattr` and `\pdfpagesattr`
//! in the display list (#2473; docs/protocol/display-list-v3.md §4.1, §4.7).
//!
//! pdfTeX writes `\pdfpageattr` into the page object as it is, after its own
//! `/MediaBox [0 0 w h]` unless the text contains `/MediaBox` anywhere, and
//! `\pdfpagesattr` into the root `/Pages` node at the end of the document.
//! The display list's `box` must be the MediaBox the PDF gives the page, its
//! ROTATE the page's own `/Rotate` or the final `\pdfpagesattr`'s, and its
//! positions measured down from that box's top (spec §4.2). A page whose PDF
//! has no MediaBox of its own is INCOMPLETE; a CropBox changes nothing.
//!
//! What the PDF says is read from TeX Live 2026's pdfTeX's own output of the
//! same document. Skips where there is no TeX Live (e.g. CI).
#![cfg(feature = "kpathsea")]

mod common;

use flashtex_display_list::client::{decode_event, Event};
use flashtex_display_list::page::{flags, Item, Page};
use flashtex_engine::resolver::find_texlive_bin;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};

const TEX: &str = r"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\pdfoutput=1 \pdfcompresslevel=0 \pdfobjcompresslevel=0
\pdfpagewidth=100bp \pdfpageheight=90bp \pdfhorigin=0pt \pdfvorigin=0pt
\pdfpagesattr{/Rotate 90}
\def\p{\shipout\hbox{\kern5bp\vrule width 10bp height 12bp depth 0bp
  \pdfstartlink attr{/Border [0 0 0]} user{/S /URI /URI (x)}\vrule width 3bp height 4bp depth 1bp\pdfendlink}}
\p
\pdfpageattr{/MediaBox [-20 -10 80 80] /Rotate 90}\p
\pdfpageattr{/MediaBox [0 0 200 150.5]}\p
\pdfpageattr{/CropBox [10 10 50 50]}\p
\pdfpageattr{/Foo (/MediaBox [1 2 3 4])}\p
\pdfpageattr{/MediaBox [300 400 0 0] /Rotate 90 /Rotate 180}\p
\pdfpageattr{/Group << /MediaBox [1 2 3 4] >>}\p
\pdfpageattr{}\p
\pdfpagesattr{/Rotate 270 /CropBox [0 0 5 5]}
\end
";

/// Per page: the MediaBox the PDF gives it (`None`: it has none of its
/// own), and its `/Rotate` (the page's own, else the final
/// `\pdfpagesattr`'s 270).
const WANT: [(Option<[f64; 4]>, i64); 8] = [
    (Some([0.0, 0.0, 100.0, 90.0]), 270),
    (Some([-20.0, -10.0, 80.0, 80.0]), 90),
    (Some([0.0, 0.0, 200.0, 150.5]), 270),
    (Some([0.0, 0.0, 100.0, 90.0]), 270),
    (None, 270),
    (Some([0.0, 0.0, 300.0, 400.0]), 180),
    (None, 270),
    (Some([0.0, 0.0, 100.0, 90.0]), 270),
];

fn run(bin: &Path, dir: &Path, ours: bool) {
    std::fs::write(dir.join("t.tex"), TEX).unwrap();
    let mut c = Command::new(bin);
    c.args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .current_dir(dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if ours {
        c.env(
            "FLASHTEX_POOL",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("pdftex.pool"),
        )
        .env("FLASHTEX_DISPLAY_LIST", dir.join("t.dl3"));
    }
    c.status().unwrap();
}

/// The objects of an uncompressed PDF, by number: their text.
fn objects(pdf: &[u8]) -> BTreeMap<u32, String> {
    let s = String::from_utf8_lossy(pdf);
    let mut out = BTreeMap::new();
    let mut rest = &s[..];
    while let Some(i) = rest.find(" 0 obj") {
        let head = &rest[..i];
        let n = head
            .rsplit(|c: char| !c.is_ascii_digit())
            .next()
            .and_then(|d| d.parse().ok());
        let body = &rest[i + 6..];
        let end = body.find("endobj").unwrap_or(body.len());
        if let Some(n) = n {
            out.insert(n, body[..end].to_string());
        }
        rest = &body[end..];
    }
    out
}

/// Thousandths of a bp, from a PDF number with at most three decimals.
fn milli(t: &str) -> i128 {
    let (neg, t) = t.strip_prefix('-').map_or((false, t), |r| (true, r));
    let (i, f) = t.split_once('.').unwrap_or((t, ""));
    let f = format!("{f:0<3}");
    let v = i.parse::<i128>().unwrap() * 1000 + f[..3].parse::<i128>().unwrap();
    if neg {
        -v
    } else {
        v
    }
}

/// `m` thousandths of a bp in sp, rounded to nearest, halves away from zero.
fn sp(m: i128) -> i32 {
    let n = m * 6_578_176;
    let d = 100_000;
    let q = n / d;
    let r = n % d;
    (if 2 * r.abs() >= d { q + n.signum() } else { q }) as i32
}

#[test]
fn the_display_list_has_the_pdfs_page_boxes() {
    let Some(texbin) = find_texlive_bin() else {
        common::no_texlive();
        return;
    };
    let base = common::fresh_dir("flashtex-dl-page-boxes");
    let (a, b) = (base.join("ours"), base.join("tex"));
    for d in [&a, &b] {
        std::fs::create_dir_all(d).unwrap();
    }
    let ours = a.join("pdftex");
    common::link_engine(Path::new(env!("CARGO_BIN_EXE_flashtex-initex")), &ours);
    run(&ours, &a, true);
    run(&texbin.join("pdftex"), &b, false);

    // pdfTeX's PDF: the page objects in order, each with its content stream.
    let pdf = std::fs::read(b.join("t.pdf")).expect("pdftex wrote t.pdf");
    let objs = objects(&pdf);
    let pages: Vec<&String> = objs
        .values()
        .filter(|o| o.contains("/Type /Page\n"))
        .collect();
    assert_eq!(pages.len(), 8, "pdftex's pages");
    let root = objs
        .values()
        .find(|o| o.contains("/Type /Pages") && !o.contains("/Parent"))
        .unwrap();
    assert!(root.contains("/Rotate 270 /CropBox [0 0 5 5]"), "{root}");
    // what each page dictionary says of its MediaBox, as WANT has it
    for (k, p) in pages.iter().enumerate() {
        let own_line = p.lines().any(|l| l.starts_with("/MediaBox ["));
        assert_eq!(
            own_line,
            WANT[k].0.is_some(),
            "pdftex's page {}:\n{p}",
            k + 1
        );
    }
    assert!(pages[1].contains("\n/MediaBox [-20 -10 80 80] /Rotate 90\n"));
    assert!(!pages[1].contains("[0 0 100 90]"));
    assert!(pages[3].contains("/MediaBox [0 0 100 90]\n/CropBox [10 10 50 50]"));

    // The display list: the last of each page (a page may be sent again).
    let dl = std::fs::read(a.join("t.dl3")).expect("a display list");
    let mut r = std::io::Cursor::new(dl);
    let mut got: BTreeMap<u32, Page> = BTreeMap::new();
    while let Ok(Some((k, body))) = flashtex_display_list::frame::read_frame(&mut r) {
        if let Ok(Event::Page(p)) = decode_event(k, body) {
            got.insert(p.index, p);
        }
    }
    assert_eq!(got.len(), 8, "the display list's pages");
    let mut failures = vec![];
    for (k, p) in got.values().enumerate() {
        let (media, rotate) = WANT[k];
        let incomplete = p.flags & flags::INCOMPLETE != 0;
        let turns = flags::quarter_turns(p.flags) as i64;
        if turns != rotate.rem_euclid(360) / 90 {
            failures.push(format!(
                "page {}: {turns} quarter turns, not {rotate}",
                k + 1
            ));
        }
        let Some(m) = media else {
            if !incomplete {
                failures.push(format!(
                    "page {}: no MediaBox in the PDF, not INCOMPLETE",
                    k + 1
                ));
            }
            continue;
        };
        if incomplete {
            failures.push(format!("page {}: INCOMPLETE {:?}", k + 1, p.unsupported));
        }
        if p.pdf_box != m {
            failures.push(format!("page {}: box {:?}, not {m:?}", k + 1, p.pdf_box));
        }
        // The rules where the PDF draws them, measured down from the box's
        // top (pdfTeX: `1 0 0 1 tx ty cm` then `x y w h re f`, the rule's
        // top at ty + y + h).
        let top = milli(&format!("{}", m[3]));
        let contents: u32 = pages[k]
            .split("/Contents ")
            .nth(1)
            .and_then(|t| t.split(' ').next())
            .and_then(|n| n.parse().ok())
            .unwrap();
        let stream = &objs[&contents];
        let lines: Vec<&str> = stream.lines().collect();
        let want_rules: Vec<(i32, i32)> = lines
            .windows(2)
            .filter_map(|w| {
                let t = w[0].strip_prefix("1 0 0 1 ")?.strip_suffix(" cm")?;
                let r = w[1].strip_suffix(" re f")?;
                let t: Vec<&str> = t.split(' ').collect();
                let r: Vec<&str> = r.split(' ').collect();
                let x = milli(t[0]) + milli(r[0]);
                let y = milli(t[1]) + milli(r[1]) + milli(r[3]);
                Some((sp(x), sp(top - y)))
            })
            .collect();
        let rules: Vec<(i32, i32)> = p
            .items
            .iter()
            .filter_map(|it| match it {
                Item::Rule { x, y, .. } => Some((*x, *y)),
                _ => None,
            })
            .collect();
        if rules != want_rules || rules.is_empty() {
            failures.push(format!(
                "page {}: rules at {rules:?}, not {want_rules:?}",
                k + 1
            ));
        }
        // The link's rectangle, as the PDF's annotation has it (the same
        // on every page, in the page's user space).
        let annot = objs.values().find(|o| o.contains("/URI (x)")).unwrap();
        let rect: Vec<f64> = annot
            .split("/Rect [")
            .nth(1)
            .and_then(|t| t.split(']').next())
            .unwrap()
            .split_whitespace()
            .map(|v| v.parse().unwrap())
            .collect();
        let bp = |v: i32| v as f64 / 65781.76;
        match p.links.first() {
            Some(l) => {
                let (t, bottom) = (m[3] - bp(l.rect[1]), m[3] - bp(l.rect[3]));
                if (t - rect[3]).abs() > 2e-3 || (bottom - rect[1]).abs() > 2e-3 {
                    failures.push(format!(
                        "page {}: link at {:?}, the PDF's /Rect {rect:?}",
                        k + 1,
                        l.rect
                    ));
                }
            }
            None => failures.push(format!("page {}: no link", k + 1)),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let _ = std::fs::remove_dir_all(&base);
}
