//! The engine host end to end, through the MIT client
//! (`flashtex_display_list::client`): start `flashtex-host`, connect,
//! compile a parity fixture (hyperref-toc: text, rules, links, destinations)
//! and receive every page as the engine ships it out; check that the pages
//! decode, that each one's fonts and source spans arrived before it, that
//! their number is the PDF's, that `DONE` reports the run; then cancel a
//! compile. Skips where there is no TeX Live (e.g. CI).
//!
//! Prints the socket round-trip timings (time to the first page, to DONE).
#![cfg(feature = "kpathsea")]

mod common;

use flashtex_display_list::client::{Client, CompileRequest, Event};
use flashtex_display_list::page::{flags, Item, LinkKind};
use flashtex_engine::resolver::find_texlive_bin;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Instant;

struct Host(Child, PathBuf);

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_file(&self.1);
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

#[test]
fn host_compiles_a_fixture_and_streams_every_page() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let engine = Path::new(env!("CARGO_BIN_EXE_flashtex-initex"));
    let host_bin = Path::new(env!("CARGO_BIN_EXE_flashtex-host"));
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let pool = manifest.join("pdftex.pool");
    let base = common::fresh_dir("flashtex-dl-host");
    let _ = std::fs::remove_dir_all(&base);
    let (fmt, proj) = (base.join("fmt"), base.join("proj"));
    std::fs::create_dir_all(&fmt).unwrap();
    // pdflatex.fmt, the fmtutil way.
    let st = Command::new(engine)
        .args([
            "-ini",
            "-jobname=pdflatex",
            "-progname=pdflatex",
            "-etex",
            "-translate-file=cp227.tcx",
            "pdflatex.ini",
        ])
        .current_dir(&fmt)
        .env("FLASHTEX_POOL", &pool)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(st.success(), "building pdflatex.fmt failed");
    copy_dir(
        &manifest.join("../../fixtures/real-world/hyperref-toc"),
        &proj,
    );

    let sock = base.join("host.sock");
    let mut child = Command::new(host_bin)
        .args([
            "--socket",
            sock.to_str().unwrap(),
            "--engine",
            engine.to_str().unwrap(),
        ])
        .env("FLASHTEX_POOL", &pool)
        .env("FLASHTEX_FORMATS", &fmt)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // The host prints what it prepared (one JSON line), then "listening".
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut prepared = String::new();
    out.read_line(&mut prepared).unwrap();
    assert!(prepared.contains(r#""status":"ready""#), "{prepared}");
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    assert!(line.contains("listening"), "{line}");
    let _host = Host(child, sock.clone());

    let mut c = Client::connect(&sock).unwrap();
    assert_eq!(c.hello.str_field("protocol"), Some("display-list-v3"));
    let texmf = c
        .hello
        .get("texmf")
        .expect("HELLO names the TeX Live and formats");
    assert!(texmf
        .get("formats")
        .and_then(|f| f.as_array())
        .is_some_and(|f| !f.is_empty()));
    let out_dir = base.join("out");
    let mut timings = vec![];
    // Three compiles: the first writes the .aux/.toc files, after which the
    // document is complete (TOC, links) and stable.
    let mut last = None;
    for id in 1..=3 {
        let mut req = CompileRequest::new(id, proj.to_str().unwrap(), "main.tex");
        req.output_dir = Some(out_dir.to_str().unwrap().into());
        let t0 = Instant::now();
        c.compile(&req).unwrap();
        let mut fonts = HashSet::new();
        let mut spans = HashSet::new();
        let mut pages = vec![];
        let mut first_page = None;
        let done = loop {
            match c.next_event().unwrap().expect("host closed the connection") {
                Event::Font(f) => {
                    assert!(!f.program.is_empty(), "font {} without its program", f.id);
                    assert_eq!(f.info.str_field("format"), Some("type1"));
                    fonts.insert(f.id);
                }
                Event::Sources(s) => spans.extend(s.spans.iter().map(|x| x.0)),
                Event::Page(p) => {
                    first_page.get_or_insert(t0.elapsed());
                    for it in &p.items {
                        match it {
                            Item::Glyph { font, .. } => {
                                assert!(fonts.contains(font), "font {font} not sent")
                            }
                            Item::Span(s) if *s != 0 => {
                                assert!(spans.contains(s), "span {s} not sent")
                            }
                            _ => {}
                        }
                    }
                    // In page order; a later `.aux` pass of the same
                    // compile sends the pages it typesets again (spec §6.4).
                    let i = p.index as usize;
                    if i < pages.len() {
                        pages[i] = p;
                    } else {
                        assert_eq!(i, pages.len());
                        pages.push(p);
                    }
                }
                Event::Done(d) => break d,
                Event::Error(e) => panic!("host error: {}", e),
                _ => {}
            }
        };
        let total = t0.elapsed();
        assert_eq!(done.str_field("status"), Some("ok"), "{}", done);
        assert_eq!(done.int_field("pages"), Some(pages.len() as i64));
        // As many pages as the PDF has.
        let log = std::fs::read_to_string(out_dir.join("main.log")).unwrap();
        // TeX breaks log lines at max_print_line (79), and the temporary
        // output path is long enough that "Output written on <path> (N pages"
        // can break inside the page count -- where it breaks depends on the
        // PID's digit count. Rejoin the broken lines before parsing.
        let log = log.replace('\n', "");
        let n: usize = log
            .split("Output written on ")
            .nth(1)
            .and_then(|t| t.split('(').nth(1))
            .and_then(|t| t.split(' ').next())
            .and_then(|t| t.parse().ok())
            .unwrap();
        assert_eq!(pages.len(), n);
        timings.push((first_page.unwrap(), total));
        last = Some(pages);
    }
    let pages = last.unwrap();
    // hyperref-toc: the table of contents links to its sections, which are
    // named destinations on later pages; body text has source spans.
    let links: Vec<_> = pages.iter().flat_map(|p| p.links.iter()).collect();
    let dests: HashMap<Vec<u8>, u32> = pages
        .iter()
        .flat_map(|p| p.dests.iter().map(move |d| (d.name.clone(), p.index)))
        .collect();
    assert!(
        links.iter().any(|l| l.kind == LinkKind::GotoName),
        "no named links"
    );
    for l in links.iter().filter(|l| l.kind == LinkKind::GotoName) {
        assert!(
            dests.contains_key(&l.data),
            "link to {} has no destination",
            String::from_utf8_lossy(&l.data)
        );
    }
    let glyphs_with_span = pages
        .iter()
        .map(|p| {
            let mut span = 0;
            p.items
                .iter()
                .filter(|it| {
                    if let Item::Span(s) = it {
                        span = *s;
                    }
                    matches!(it, Item::Glyph { .. }) && span != 0
                })
                .count()
        })
        .sum::<usize>();
    assert!(
        glyphs_with_span > 1000,
        "only {glyphs_with_span} glyphs have a source span"
    );
    for (i, (first, total)) in timings.iter().enumerate() {
        eprintln!(
            "compile {}: first page after {:.1} ms, DONE after {:.1} ms",
            i + 1,
            first.as_secs_f64() * 1e3,
            total.as_secs_f64() * 1e3
        );
    }

    // Cancel: DONE says so, and the connection stays usable.
    let mut req = CompileRequest::new(9, proj.to_str().unwrap(), "main.tex");
    req.output_dir = Some(out_dir.to_str().unwrap().into());
    c.compile(&req).unwrap();
    c.cancel(9).unwrap();
    let done = loop {
        if let Event::Done(d) = c.next_event().unwrap().unwrap() {
            break d;
        }
    };
    assert_eq!(done.int_field("id"), Some(9));
    assert!(
        matches!(done.str_field("status"), Some("cancelled") | Some("ok")),
        "{}",
        done.to_string()
    );
    c.bye().unwrap();
    let _ = std::fs::remove_dir_all(&base);
}

/// SHADING through the socket (spec §4.8): the host lists `shading`; a
/// client that accepts it gets pgf's `/Sh sh` forms as SHADING items, one
/// that does not gets each as UNSUPPORTED `sh` in an INCOMPLETE form, as
/// before the item existed.
#[test]
fn host_negotiates_shading() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let engine = Path::new(env!("CARGO_BIN_EXE_flashtex-initex"));
    let host_bin = Path::new(env!("CARGO_BIN_EXE_flashtex-host"));
    let pool = Path::new(env!("CARGO_MANIFEST_DIR")).join("pdftex.pool");
    let base = common::fresh_dir("flashtex-dl-shading");
    let _ = std::fs::remove_dir_all(&base);
    let (fmt, proj) = (base.join("fmt"), base.join("proj"));
    std::fs::create_dir_all(&fmt).unwrap();
    std::fs::create_dir_all(&proj).unwrap();
    let st = Command::new(engine)
        .args([
            "-ini",
            "-jobname=pdflatex",
            "-progname=pdflatex",
            "-etex",
            "-translate-file=cp227.tcx",
            "pdflatex.ini",
        ])
        .current_dir(&fmt)
        .env("FLASHTEX_POOL", &pool)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(st.success(), "building pdflatex.fmt failed");
    std::fs::write(
        proj.join("main.tex"),
        "\\documentclass{article}\n\\usepackage{pgf}\n\
         \\pgfdeclarehorizontalshading{h}{1cm}{rgb(0cm)=(1,0,0); rgb(2cm)=(0,0,1)}\n\
         \\pgfdeclareradialshading{b}{\\pgfpointorigin}{rgb(0cm)=(1,1,1); rgb(1cm)=(0,0,0.5)}\n\
         \\begin{document}\n\\pgfuseshading{h} \\pgfuseshading{b}\n\\end{document}\n",
    )
    .unwrap();
    // (short: a socket path must fit in SUN_LEN)
    let sock = PathBuf::from(format!("/tmp/ftshade-{}.sock", std::process::id()));
    let mut child = Command::new(host_bin)
        .args([
            "--socket",
            sock.to_str().unwrap(),
            "--engine",
            engine.to_str().unwrap(),
        ])
        .env("FLASHTEX_POOL", &pool)
        .env("FLASHTEX_FORMATS", &fmt)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    loop {
        let mut line = String::new();
        assert!(out.read_line(&mut line).unwrap() > 0, "the host exited");
        if line.contains("listening") {
            break;
        }
    }
    let _host = Host(child, sock.clone());
    // (forms with SHADING items, forms with UNSUPPORTED `sh`) of one compile
    let run = |accept: &[&str], id: i64| {
        let mut c = Client::connect_accepting(&sock, accept).unwrap();
        let caps = c.hello.get("capabilities").unwrap().to_string();
        assert!(caps.contains("\"shading\""), "{caps}");
        let mut req = CompileRequest::new(id, proj.to_str().unwrap(), "main.tex");
        req.output_dir = Some(base.join(format!("out{id}")).to_str().unwrap().into());
        c.compile(&req).unwrap();
        let (mut carried, mut refused) = (vec![], 0);
        loop {
            match c.next_event().unwrap().expect("host closed the connection") {
                Event::Form(f) => {
                    for it in &f.items {
                        match it {
                            Item::Shading { dict, .. } => carried.push(dict.clone()),
                            Item::Unsupported(k) if f.unsupported[*k as usize] == "sh" => {
                                assert_ne!(f.flags & flags::INCOMPLETE, 0);
                                refused += 1;
                            }
                            _ => {}
                        }
                    }
                }
                Event::Done(_) => break,
                _ => {}
            }
        }
        c.bye().unwrap();
        (carried, refused)
    };
    let (carried, refused) = run(&[flashtex_display_list::accept::SHADING], 1);
    assert_eq!((carried.len(), refused), (2, 0));
    assert!(carried[0].starts_with(b"<< /ShadingType 2 /ColorSpace /DeviceRGB"));
    assert!(carried[1].starts_with(b"<< /ShadingType 3 /ColorSpace /DeviceRGB"));
    let (carried, refused) = run(&[], 2);
    assert_eq!((carried.len(), refused), (0, 2));
    let _ = std::fs::remove_dir_all(&base);
}

/// FILL_ALPHA/STROKE_ALPHA (spec §4.9): pgf writes its ExtGState
/// dictionary at the end of the document, after the pages whose `gs` names
/// it, so the host sends those pages again once pdfTeX has written it; a
/// client that accepts `alpha` gets the alphas, one that does not gets the
/// page INCOMPLETE (`gs`).
#[test]
fn host_sends_alpha_and_soft_masks_once_pgf_writes_its_ext_gstate() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let engine = Path::new(env!("CARGO_BIN_EXE_flashtex-initex"));
    let host_bin = Path::new(env!("CARGO_BIN_EXE_flashtex-host"));
    let pool = Path::new(env!("CARGO_MANIFEST_DIR")).join("pdftex.pool");
    let base = common::fresh_dir("flashtex-dl-alpha");
    let _ = std::fs::remove_dir_all(&base);
    let (fmt, proj) = (base.join("fmt"), base.join("proj"));
    std::fs::create_dir_all(&fmt).unwrap();
    std::fs::create_dir_all(&proj).unwrap();
    let st = Command::new(engine)
        .args([
            "-ini",
            "-jobname=pdflatex",
            "-progname=pdflatex",
            "-etex",
            "-translate-file=cp227.tcx",
            "pdflatex.ini",
        ])
        .current_dir(&fmt)
        .env("FLASHTEX_POOL", &pool)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(st.success(), "building pdflatex.fmt failed");
    std::fs::write(
        proj.join("main.tex"),
        "\\documentclass{article}\n\\usepackage{tikz}\n\\usetikzlibrary{fadings}\n\
         \\begin{document}\n\
         \\tikz \\fill[red, opacity=0.5] (0,0) rectangle (1,1);\n\\newpage\n\
         \\tikz \\draw[blue, draw opacity=0.25] (0,0) -- (1,1);\n\\newpage\n\
         \\tikz \\fill[blue, path fading=east] (0,0) rectangle (2,1);\n\\end{document}\n",
    )
    .unwrap();
    let sock = PathBuf::from(format!("/tmp/ftalpha-{}.sock", std::process::id()));
    let mut child = Command::new(host_bin)
        .args([
            "--socket",
            sock.to_str().unwrap(),
            "--engine",
            engine.to_str().unwrap(),
        ])
        .env("FLASHTEX_POOL", &pool)
        .env("FLASHTEX_FORMATS", &fmt)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    loop {
        let mut line = String::new();
        assert!(out.read_line(&mut line).unwrap() > 0, "the host exited");
        if line.contains("listening") {
            break;
        }
    }
    let _host = Host(child, sock.clone());
    // Each page as it arrived last, and how many times pages arrived.
    let run = |accept: &[&str], id: i64| {
        let mut c = Client::connect_accepting(&sock, accept).unwrap();
        let caps = c.hello.get("capabilities").unwrap().to_string();
        assert!(caps.contains("\"alpha\""), "{caps}");
        let mut req = CompileRequest::new(id, proj.to_str().unwrap(), "main.tex");
        req.output_dir = Some(base.join(format!("out{id}")).to_str().unwrap().into());
        c.compile(&req).unwrap();
        let mut pages = std::collections::BTreeMap::new();
        let mut forms = std::collections::BTreeSet::new();
        let mut arrived = 0;
        loop {
            match c.next_event().unwrap().expect("host closed the connection") {
                Event::Page(p) => {
                    arrived += 1;
                    pages.insert(p.index, p);
                }
                Event::Form(f) => {
                    forms.insert(f.index);
                }
                Event::Done(_) => break,
                _ => {}
            }
        }
        c.bye().unwrap();
        (pages, arrived, forms)
    };
    let (alpha, mask) = (
        flashtex_display_list::accept::ALPHA,
        flashtex_display_list::accept::SOFT_MASK,
    );
    let (pages, arrived, forms) = run(&[alpha, mask], 1);
    assert_eq!(pages.len(), 3);
    assert!(arrived > 2, "the pages were not sent again ({arrived})");
    assert_eq!(
        pages[&0].flags & flags::INCOMPLETE,
        0,
        "{:?}",
        pages[&0].unsupported
    );
    assert!(pages[&0].items.contains(&Item::FillAlpha(0.5)));
    assert_eq!(
        pages[&1].flags & flags::INCOMPLETE,
        0,
        "{:?}",
        pages[&1].unsupported
    );
    assert!(pages[&1].items.contains(&Item::StrokeAlpha(0.25)));
    // The fading: a SOFT_MASK of its group's FORM, which was sent.
    assert_eq!(
        pages[&2].flags & flags::INCOMPLETE,
        0,
        "{:?}",
        pages[&2].unsupported
    );
    let group = pages[&2].items.iter().find_map(|i| match i {
        Item::SoftMask { form, .. } => Some(*form),
        _ => None,
    });
    assert!(
        group.is_some_and(|f| forms.contains(&f)),
        "{group:?} {forms:?}"
    );
    let (pages, _, _) = run(&[alpha], 2);
    assert_eq!(pages[&2].unsupported, vec!["gs /SMask".to_string()]);
    assert_ne!(pages[&2].flags & flags::INCOMPLETE, 0);
    let (pages, _, _) = run(&[], 3);
    assert_eq!(pages[&2].unsupported, vec!["gs /SMask".to_string()]);
    for p in pages.values().take(2) {
        assert_ne!(p.flags & flags::INCOMPLETE, 0);
        assert_eq!(p.unsupported, vec!["gs".to_string()]);
        assert!(!p
            .items
            .iter()
            .any(|i| matches!(i, Item::FillAlpha(_) | Item::StrokeAlpha(_))));
    }
    let _ = std::fs::remove_dir_all(&base);
}

/// What a viewer draws for a link annotation whose dictionary, as the PDF
/// has it, is `d`: (width, style, dash, colour), read here on its own from
/// the PDF's bytes (ISO 32000-1 §12.5.2, §12.5.4), none as `(0, 0, [], [])`.
fn border_in_pdf(d: &str) -> (f64, u8, Vec<f64>, Vec<f64>) {
    // The numbers of the `[...]` after the first `key` an array follows (a
    // nested `[` ends them), and what follows them.
    fn array_after<'a>(d: &'a str, key: &str) -> Option<(Vec<f64>, &'a str)> {
        d.match_indices(key).find_map(|(at, _)| {
            let rest = d[at + key.len()..].trim_start().strip_prefix('[')?;
            let end = rest.find([']', '['])?;
            let nums = rest[..end]
                .split_whitespace()
                .map(|t| t.parse().unwrap())
                .collect();
            Some((nums, &rest[end..]))
        })
    }
    let none = (0.0, 0, vec![], vec![]);
    if d.contains("/AP") {
        return none;
    }
    let color = match array_after(d, "/C") {
        Some((c, _)) => c,
        None => vec![0.0],
    };
    let (width, style, dash) = if let Some(at) = d.find("/BS") {
        let bs = &d[at..at + d[at..].find(">>").unwrap()];
        let w = bs.split("/W").nth(1).map_or(1.0, |t| {
            t.split_whitespace().next().unwrap().parse().unwrap()
        });
        let style = if bs.contains("/S/U") || bs.contains("/S /U") {
            2
        } else if bs.contains("/S/D") || bs.contains("/S /D") {
            1
        } else {
            0
        };
        let dash = if style == 1 {
            array_after(bs, "/D").map_or(vec![3.0], |a| a.0)
        } else {
            vec![]
        };
        (w, style, dash)
    } else if let Some((b, rest)) = array_after(d, "/Border") {
        // `[hr vr w [dash]]`: the dash array, when one follows `w`
        let dash: Vec<f64> = rest
            .strip_prefix('[')
            .map(|r| {
                r[..r.find(']').unwrap()]
                    .split_whitespace()
                    .map(|t| t.parse().unwrap())
                    .collect()
            })
            .unwrap_or_default();
        if dash.iter().any(|x| *x > 0.0) {
            (b[2], 1, dash)
        } else {
            (b[2], 0, vec![])
        }
    } else {
        (1.0, 0, vec![])
    };
    if width <= 0.0 || color.is_empty() {
        return none;
    }
    (width, style, dash, color)
}

/// The link annotations of each page of an uncompressed PDF, as its pages'
/// `/Annots` list them: each one's `/Rect` and dictionary text.
fn pdf_link_annots(pdf: &[u8]) -> Vec<Vec<([f64; 4], String)>> {
    let s = String::from_utf8_lossy(pdf);
    let mut objs = HashMap::new();
    let mut order = vec![];
    let mut at = 0;
    while let Some(o) = s[at..].find(" 0 obj") {
        let start = at + o;
        let num_start = s[..start]
            .rfind(|c: char| !c.is_ascii_digit())
            .map_or(0, |i| i + 1);
        let n: u32 = s[num_start..start].parse().unwrap_or(0);
        let end = start + s[start..].find("endobj").unwrap();
        objs.insert(n, s[start + 6..end].to_string());
        order.push(n);
        at = end;
    }
    let mut pages = vec![];
    for n in order {
        let o = &objs[&n];
        if !o.contains("/Type /Page\n")
            && !o.contains("/Type /Page/")
            && !o.contains("/Type /Page ")
        {
            continue;
        }
        let mut annots = vec![];
        if let Some(a) = o.find("/Annots [") {
            let list = &o[a + 9..a + o[a..].find(']').unwrap()];
            let refs: Vec<u32> = list
                .split_whitespace()
                .filter(|t| *t != "0" && *t != "R")
                .map(|t| t.parse().unwrap())
                .collect();
            for r in refs {
                let d = &objs[&r];
                if !d.contains("/Subtype /Link") && !d.contains("/Subtype/Link") {
                    continue;
                }
                let at = d.find("/Rect [").unwrap() + 7;
                let v: Vec<f64> = d[at..at + d[at..].find(']').unwrap()]
                    .split_whitespace()
                    .map(|t| t.parse().unwrap())
                    .collect();
                annots.push(([v[0], v[1], v[2], v[3]], d.clone()));
            }
        }
        pages.push(annots);
    }
    pages
}

/// LINK_BORDERS (spec §4.5): for a hyperref document in each of its border
/// option sets, every page's section says what the `/Border`, `/BS` and
/// `/C` of its `/Annots` in the PDF the engine wrote draw, link for link
/// in their order; a page none of whose links has a border drawn has no
/// section; and an edit that changes `linkbordercolor` sends the page
/// again with the new colour, its content hash unchanged (the raster is
/// the same).
#[test]
fn host_sends_link_borders_as_the_pdf_draws_them() {
    if find_texlive_bin().is_none() {
        common::no_texlive();
        return;
    }
    let engine = Path::new(env!("CARGO_BIN_EXE_flashtex-initex"));
    let host_bin = Path::new(env!("CARGO_BIN_EXE_flashtex-host"));
    let pool = Path::new(env!("CARGO_MANIFEST_DIR")).join("pdftex.pool");
    let base = common::fresh_dir("flashtex-dl-borders");
    let _ = std::fs::remove_dir_all(&base);
    let fmt = base.join("fmt");
    std::fs::create_dir_all(&fmt).unwrap();
    let st = Command::new(engine)
        .args([
            "-ini",
            "-jobname=pdflatex",
            "-progname=pdflatex",
            "-etex",
            "-translate-file=cp227.tcx",
            "pdflatex.ini",
        ])
        .current_dir(&fmt)
        .env("FLASHTEX_POOL", &pool)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(st.success(), "building pdflatex.fmt failed");
    let sock = PathBuf::from(format!("/tmp/ftborder-{}.sock", std::process::id()));
    let mut child = Command::new(host_bin)
        .args([
            "--socket",
            sock.to_str().unwrap(),
            "--engine",
            engine.to_str().unwrap(),
        ])
        .env("FLASHTEX_POOL", &pool)
        .env("FLASHTEX_FORMATS", &fmt)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    loop {
        let mut line = String::new();
        assert!(out.read_line(&mut line).unwrap() > 0, "the host exited");
        if line.contains("listening") {
            break;
        }
    }
    let _host = Host(child, sock.clone());
    // Page 1: hyperref's links (internal, URL, cite, mail); page 2:
    // pdfTeX's own (no attr: the PDF default; a `user` link with a dashed
    // `/Border` in CMYK; a `\pdfannot` link in grey).
    let doc = |options: &str, body_setup: &str| {
        format!(
            "\\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n\
             \\documentclass{{article}}\n\\usepackage[{options}]{{hyperref}}\n\
             \\begin{{document}}\n{body_setup}\n\
             \\section{{One}}\\label{{s1}}\n\
             See section~\\ref{{s1}}, \\url{{https://example.org/}} and \\cite{{k}}.\n\
             \\href{{mailto:a@b.c}}{{mail}}\n\
             \\begin{{thebibliography}}{{1}}\\bibitem{{k}} K.\\end{{thebibliography}}\n\
             \\newpage\n\
             \\leavevmode\\pdfstartlink goto name{{s1}}plain\\pdfendlink\\par\n\
             \\leavevmode\\pdfstartlink attr{{/Border[0 0 2 [3 1]]/C[0 0 0 1]}} \
             user{{/Subtype/Link/A<</S/URI/URI(http://x.org/)>>}}user\\pdfendlink\\par\n\
             \\leavevmode\\pdfannot width 20pt height 10pt depth 0pt \
             {{/Subtype/Link/Border[0 0 .5]/C[.5]/A<</S/URI/URI(http://y.org/)>>}}\n\
             \\end{{document}}\n"
        )
    };
    // Each page a compile sent, as it arrived last.
    let compile = |c: &mut Client, id: i64, proj: &Path, text: &str| {
        let mut req = CompileRequest::new(id, proj.to_str().unwrap(), "main.tex");
        req.output_dir = Some(proj.join("out").to_str().unwrap().into());
        req.incremental = true;
        req.buffers = vec![("main.tex".into(), text.into())];
        c.compile(&req).unwrap();
        let mut pages = std::collections::BTreeMap::new();
        loop {
            match c.next_event().unwrap().expect("host closed the connection") {
                Event::Page(p) => {
                    pages.insert(p.index, p);
                }
                Event::Done(d) => {
                    assert_eq!(d.str_field("status"), Some("ok"), "{d}");
                    break;
                }
                _ => {}
            }
        }
        pages
    };
    type Seen = (f64, u8, Vec<f64>, Vec<f64>);
    let options = [
        "",
        "colorlinks",
        "hidelinks",
        "pdfborder={0 0 0}",
        "pdfborderstyle={/S/U/W 1}",
        "pdfborderstyle={/S/D/D[2 1]/W 1.5},citebordercolor={0 0 1}",
    ];
    let mut first_pages: Vec<Vec<Seen>> = vec![];
    for (n, o) in options.iter().enumerate() {
        let proj = base.join(format!("p{n}"));
        std::fs::create_dir_all(&proj).unwrap();
        let text = doc(o, "");
        std::fs::write(proj.join("main.tex"), &text).unwrap();
        let mut c = Client::connect(&sock).unwrap();
        // (an incremental compile sends only the pages that changed)
        let mut pages = compile(&mut c, 1, &proj, &text);
        pages.extend(compile(&mut c, 2, &proj, &text));
        c.bye().unwrap();
        let pdf = std::fs::read(proj.join("out/main.pdf")).unwrap();
        let annots = pdf_link_annots(&pdf);
        assert_eq!(annots.len(), pages.len(), "{o}");
        let mut seen_first = vec![];
        for (k, p) in pages.values().enumerate() {
            let a = &annots[k];
            assert_eq!(p.links.len(), a.len(), "{o}: page {k}");
            let h = p.pdf_box[3];
            let mut want = vec![];
            for (l, (r, d)) in p.links.iter().zip(a) {
                // the same annotation: its rectangle (sp, y down; bp, y up)
                let bp = |v: i32| v as f64 / 65781.76;
                for (got, pdf) in [
                    bp(l.rect[0]),
                    h - bp(l.rect[3]),
                    bp(l.rect[2]),
                    h - bp(l.rect[1]),
                ]
                .iter()
                .zip(r)
                {
                    assert!((got - pdf).abs() < 2e-3, "{o}: {:?} against {r:?}", l.rect);
                }
                want.push(border_in_pdf(d));
            }
            let got: Vec<Seen> = if p.link_borders.is_empty() {
                vec![(0.0, 0, vec![], vec![]); p.links.len()]
            } else {
                assert_eq!(p.link_borders.len(), p.links.len());
                p.link_borders
                    .iter()
                    .map(|b| (b.width, b.style, b.dash.clone(), b.color.clone()))
                    .collect()
            };
            assert_eq!(got, want, "{o}: page {k}: {a:?}");
            // No section where no border is drawn.
            let drawn = want.iter().any(|w| w.0 > 0.0);
            assert_eq!(!p.link_borders.is_empty(), drawn, "{o}: page {k}");
            if k == 0 {
                seen_first = want;
            }
        }
        // Page 2 is pdfTeX's own links, whatever hyperref's options.
        let two = &pages[&1].link_borders;
        assert_eq!(
            two.iter()
                .map(|b| (b.width, b.style, b.color.len()))
                .collect::<Vec<_>>(),
            vec![(0.5, 0, 1), (1.0, 0, 1), (2.0, 1, 4)],
            "{o}"
        );
        first_pages.push(seen_first);
    }
    // hyperref's defaults: red internal, cyan URL and mail, green cite,
    // 1 bp solid; colorlinks, hidelinks and pdfborder={0 0 0}: none;
    // pdfborderstyle: underlined, dashed (its own citebordercolor).
    let (red, cyan, green, blue) = (
        vec![1.0, 0.0, 0.0],
        vec![0.0, 1.0, 1.0],
        vec![0.0, 1.0, 0.0],
        vec![0.0, 0.0, 1.0],
    );
    let solid = |c: &Vec<f64>| (1.0, 0u8, vec![], c.clone());
    assert_eq!(
        first_pages[0],
        vec![solid(&red), solid(&cyan), solid(&green), solid(&cyan)]
    );
    for f in &first_pages[1..4] {
        assert!(f.iter().all(|b| b.0 == 0.0), "{f:?}");
    }
    assert!(first_pages[4].iter().all(|b| (b.0, b.1) == (1.0, 2)));
    assert_eq!(first_pages[5][2], (1.5, 1, vec![2.0, 1.0], blue.clone()));

    // An edit that changes `linkbordercolor`: the page arrives again with
    // the new colour; its pixels, so its hash, are the same.
    let proj = base.join("edit");
    std::fs::create_dir_all(&proj).unwrap();
    let text = doc("", "\\hypersetup{linkbordercolor={1 0 0}}");
    std::fs::write(proj.join("main.tex"), &text).unwrap();
    let mut c = Client::connect(&sock).unwrap();
    let mut before = compile(&mut c, 1, &proj, &text);
    before.extend(compile(&mut c, 2, &proj, &text));
    let edited = text.replace("linkbordercolor={1 0 0}", "linkbordercolor={0 0 1}");
    let after = compile(&mut c, 3, &proj, &edited);
    c.bye().unwrap();
    let (b, a) = (
        &before[&0],
        after.get(&0).expect("the edited page was not sent"),
    );
    assert_eq!(b.link_borders[0].color, red);
    assert_eq!(a.link_borders[0].color, blue);
    assert_eq!(a.link_borders[1..], b.link_borders[1..]);
    assert_eq!(a.hash, b.hash);
    let _ = std::fs::remove_dir_all(&base);
}
