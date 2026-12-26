//! PDF mode's display list (docs/design/xetex/PLAN.md §3.2, `src/out`),
//! without TeX Live: INITEX ships a page with a native font, a colour, a
//! link, a destination, a rule and PDF operators, and the display list
//! `FLASHTEX_DISPLAY_LIST` receives is checked item by item. The parity of
//! whole documents with `xelatex`'s PDF is tools/xetex-pdfparity's.

use flashtex_display_list::frame::read_frame;
use flashtex_display_list::kind;
use flashtex_display_list::page::{Item, LinkKind, Page, RuleKind, StreamKind};
use flashtex_display_list::resource::Font;
use std::path::PathBuf;
use std::process::Command;

const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\pdfpagewidth=612bp \pdfpageheight=792bp
\font\x="[lmmono10-regular.otf]" at 10pt
\shipout\hbox{\special{pdf:dest (here) [@thispage /XYZ @xpos @ypos null]}%
\special{color push rgb 1 0 0}%
\special{pdf:bann <</Type/Annot/Subtype/Link/A<</S/URI/URI(https://example.com/)>>>>}%
\x AB\special{pdf:eann}\special{color pop}%
\vrule width 10bp height 2bp depth 0bp
\special{pdf:code q 0.5 w 0 0 m 10 10 l S Q}}
\end
"#;

fn run_dir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("flashtex-xetex-outdl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn pdf_mode_writes_the_display_list_of_a_page() {
    let dir = run_dir();
    let font =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/mac/Fonts/lmmono10-regular.otf");
    std::fs::copy(&font, dir.join("lmmono10-regular.otf")).unwrap();
    std::fs::write(dir.join("t.tex"), INPUT).unwrap();
    let dl = dir.join("t.dl3");
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .env("FLASHTEX_DISPLAY_LIST", &dl)
        .args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let log = std::fs::read_to_string(dir.join("t.log")).unwrap();
    assert!(log.contains("[0]"), "no page shipped:\n{log}");

    let mut r = std::io::BufReader::new(std::fs::File::open(&dl).unwrap());
    let mut fonts = Vec::new();
    let mut pages = Vec::new();
    let mut sources = Vec::new();
    while let Some((k, body)) = read_frame(&mut r).unwrap() {
        match k {
            kind::SOURCES => sources.push(String::from_utf8(body).unwrap()),
            kind::FONT => fonts.push(Font::decode(&body).unwrap()),
            kind::PAGE => pages.push(Page::decode(StreamKind::Page, &body).unwrap()),
            _ => {}
        }
    }
    let _ = out;
    assert_eq!(fonts.len(), 1);
    let f = &fonts[0];
    assert_eq!(f.info.str_field("format"), Some("opentype"));
    assert_eq!(f.info.str_field("ps_name"), Some("LMMono10-Regular"));
    assert_eq!(f.program, std::fs::read(&font).unwrap());
    assert_eq!(pages.len(), 1);
    let p = &pages[0];
    assert_eq!(p.pdf_box, [0.0, 0.0, 612.0, 792.0]);

    // the glyphs of `AB`: their glyph ids, the first at TeX's origin (one
    // inch from the left: 72 bp is 4736286.72 sp), the second where the
    // PDF puts it (spec §4.4): one advance of LM Mono (its `/W` 525) at the
    // PDF's size of 10 pt (`9.9626 Tf`) apart, 5.230365 bp
    let ttf = flashtex_pdf::truetype::TrueTypeFont::parse(std::fs::read(&font).unwrap()).unwrap();
    let glyphs: Vec<(u16, i32, i32)> = p
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Glyph { code, x, y, .. } => Some((*code, *x, *y)),
            _ => None,
        })
        .collect();
    assert_eq!(glyphs.len(), 2);
    assert_eq!(glyphs[0].0, ttf.glyph_id('A').unwrap());
    assert_eq!(glyphs[1].0, ttf.glyph_id('B').unwrap());
    assert_eq!(glyphs[0].1, 4_736_287);
    assert_eq!(glyphs[1].1 - glyphs[0].1, 344_062); // 344061.8 sp
                                                    // red, then black again for the rule
    let colors: Vec<&Vec<f64>> = p
        .items
        .iter()
        .filter_map(|i| match i {
            Item::FillColor(c) => Some(&c.0),
            _ => None,
        })
        .collect();
    assert_eq!(
        colors.first().map(|c| c.as_slice()),
        Some(&[1.0, 0.0, 0.0][..])
    );
    // the rule is 2 bp high: stroked, as dvipdfmx draws it
    let rule = p.items.iter().find_map(|i| match i {
        Item::Rule { kind, w, h, .. } => Some((*kind, *w, *h)),
        _ => None,
    });
    assert_eq!(rule.map(|r| r.0), Some(RuleKind::StrokeH));
    // the link around `AB`, and the destination at the box's start
    assert_eq!(p.links.len(), 1);
    assert_eq!(p.links[0].kind, LinkKind::Uri);
    assert_eq!(p.links[0].data, b"https://example.com/");
    assert_eq!(p.links[0].rect[0], 4_736_287);
    assert_eq!(p.links[0].rect[2] - p.links[0].rect[0], 2 * 344_064);
    assert_eq!(p.dests.len(), 1);
    assert_eq!(p.dests[0].name, b"here");
    // the path of `pdf:code`, under the page's CTM
    assert_eq!(p.paths.len(), 1);
    assert_eq!(p.paths[0].stroke.as_ref().unwrap().width, 0.5);
    // The source map (spec §5.3): `AB` is line 7 of t.tex, at bytes 3 and
    // 4 (`\x AB`), each glyph at its character's column, as the pdfTeX
    // engine's character nodes are; the rule is line 8.
    assert_eq!(sources.len(), 1, "one SOURCES, before the page");
    let src = flashtex_display_list::json::Json::parse(&sources[0]).unwrap();
    let src = flashtex_display_list::resource::Sources::from_json(&src).unwrap();
    assert_eq!(src.files.len(), 1);
    assert!(src.files[0].1.ends_with("/t.tex"), "{:?}", src.files);
    let line_of = |s: u32| src.spans.iter().find(|x| x.0 == s).map(|x| x.2);
    let mut span = 0;
    let mut glyph_at = vec![];
    let mut rule_line = None;
    for it in &p.items {
        match it {
            Item::Span(s) => span = *s,
            Item::Glyph { col, .. } => glyph_at.push((line_of(span), *col)),
            Item::Rule { .. } => rule_line = line_of(span),
            _ => {}
        }
    }
    assert_eq!(glyph_at, vec![(Some(7), 3), (Some(7), 4)]);
    assert_eq!(rule_line, Some(8));
    let _ = std::fs::remove_dir_all(&dir);
}

/// LINK_BORDERS (display-list-v3 §4.5): the border a viewer draws round
/// each link, from the annotation's `/Border`, `/BS` and `/C` as the PDF
/// writes them. No `/Border`: the PDF's default, 1 bp solid black;
/// `/Border[0 0 0]` (hyperref's `hidelinks`): none; and with every link's
/// border invisible the page has no section at all.
#[test]
fn pdf_mode_sends_the_borders_of_links() {
    use flashtex_display_list::page::LinkBorder;
    let dir = run_dir().with_extension("borders");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let font =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/mac/Fonts/lmmono10-regular.otf");
    std::fs::copy(&font, dir.join("lmmono10-regular.otf")).unwrap();
    let input = r#"\catcode`\{=1 \catcode`\}=2 \catcode`\#=6
\pdfpagewidth=612bp \pdfpageheight=792bp
\font\x="[lmmono10-regular.otf]" at 10pt
\shipout\hbox{\x
\special{pdf:bann <</Type/Annot/Subtype/Link/A<</S/URI/URI(https://a.org/)>>>>}A\special{pdf:eann} %
\special{pdf:bann <</Type/Annot/Subtype/Link/Border[0 0 0]/A<</S/URI/URI(https://b.org/)>>>>}B\special{pdf:eann} %
\special{pdf:bann <</Type/Annot/Subtype/Link/Border[0 0 2]/C[0 1 1]/A<</S/URI/URI(https://c.org/)>>>>}C\special{pdf:eann}}
\shipout\hbox{\x
\special{pdf:bann <</Type/Annot/Subtype/Link/Border[0 0 0]/A<</S/URI/URI(https://d.org/)>>>>}D\special{pdf:eann}}
\end
"#;
    std::fs::write(dir.join("t.tex"), input).unwrap();
    let dl = dir.join("t.dl3");
    let _ = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .env("FLASHTEX_DISPLAY_LIST", &dl)
        .args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let log = std::fs::read_to_string(dir.join("t.log")).unwrap();
    assert!(
        log.contains("[0] [0]") || log.contains("[0][0]"),
        "two pages not shipped:\n{log}"
    );
    let mut r = std::io::BufReader::new(std::fs::File::open(&dl).unwrap());
    let mut pages = Vec::new();
    while let Some((k, body)) = read_frame(&mut r).unwrap() {
        if k == kind::PAGE {
            pages.push(Page::decode(StreamKind::Page, &body).unwrap());
        }
    }
    assert_eq!(pages.len(), 2);
    let data: Vec<&[u8]> = pages[0].links.iter().map(|l| &l.data[..]).collect();
    assert_eq!(
        data,
        [&b"https://a.org/"[..], b"https://b.org/", b"https://c.org/"]
    );
    let black = LinkBorder {
        width: 1.0,
        style: 0,
        dash: vec![],
        color: vec![0.0],
    };
    let cyan = LinkBorder {
        width: 2.0,
        style: 0,
        dash: vec![],
        color: vec![0.0, 1.0, 1.0],
    };
    assert_eq!(pages[0].link_borders, [black, LinkBorder::none(), cyan]);
    assert_eq!(pages[1].links.len(), 1);
    assert!(
        pages[1].link_borders.is_empty(),
        "{:?}",
        pages[1].link_borders
    );
}

/// Lane fuzz-4: a form placed (`pdf:uxobj`) on a page before it is made
/// (`pdf:bxobj` on a later page; tkz-tab's shadings) is sent empty with
/// that page, and sent again once it is made: a run resumed after it was
/// made sent it whole, and the edit fuzz found the compile that made it
/// different from such a run.
#[test]
fn a_form_used_before_it_is_made_is_sent_again_once_made() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-outdl-res-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        r#"\catcode`\{=1 \catcode`\}=2
\pdfpagewidth=612bp \pdfpageheight=792bp
\shipout\hbox{\special{pdf:uxobj @f}}
\shipout\hbox{\special{pdf:bxobj @f width 20bp height 10bp depth 0bp}\vrule width 10bp height 10bp depth 0bp\special{pdf:exobj}}
\end
"#,
    )
    .unwrap();
    let dl = dir.join("t.dl3");
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .env("FLASHTEX_DISPLAY_LIST", &dl)
        .args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let log = std::fs::read_to_string(dir.join("t.log")).unwrap_or_default();
    assert!(log.contains("[0] [0]"), "not two pages:\n{log}\n{out:?}");
    let mut r = std::io::BufReader::new(std::fs::File::open(&dl).unwrap());
    let mut forms = Vec::new();
    while let Some((k, body)) = read_frame(&mut r).unwrap() {
        if k == kind::FORM {
            forms.push(Page::decode(StreamKind::Form, &body).unwrap());
        }
    }
    let last = forms
        .iter()
        .rev()
        .find(|f| f.index == 1)
        .expect("form 1 sent");
    assert!(
        last.items.iter().any(|i| matches!(i, Item::Rule { .. })),
        "form 1 was last sent empty: {forms:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
