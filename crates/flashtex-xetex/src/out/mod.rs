//! Unicode mode's output (docs/design/xetex/PLAN.md §3.2, phase S2 part 2):
//! each page `ship_out` writes becomes a `display-list-v3` page, and the
//! document's PDF is written from the display list by FlashTeX's own
//! writer. There is no xdvipdfmx and no XDV file in this path.
//!
//! **How a page gets here.** `xetex.web`'s `ship_out` writes the page as
//! XDV into its DVI buffer whatever the output; in TeX Live, without
//! `-no-pdf`, `dvi_open_out` opens a pipe to xdvipdfmx and `ship_out` calls
//! `fflush` on it after each page. Here the "pipe" is memory: `dvi_open_out`
//! gives the DVI file a memory sink ([`crate::system::ByteFile`]), and at
//! that `fflush` [`page_done`] takes the page's bytes (`bop` to `eop`, some
//! still in `dvi_buf`) and reads them into a display-list page
//! ([`page::Builder`]): the XDV stream is the engine's interface to its
//! output, exactly as pdfTeX's content stream is Classic's (DESIGN.md
//! §6.1: positions are where the engine's own output code put them). The
//! bytes are dropped once read. `xetex.web` is not changed for this.
//!
//! * [`page`]: the XDV page reader and the display-list page it builds;
//! * [`special`]: dvipdfmx's `\special` language, from its documentation
//!   and measured behaviour (not ported);
//! * [`content`]: PDF operators the specials write, read into paths;
//! * [`fonts`], [`fontmap`], [`images`]: the `FONT` and `IMAGE` resources;
//! * [`doc`]: what lasts across pages (named objects, outline, forms);
//! * [`pdfobj`]: PDF object syntax of the specials;
//! * [`pdf`]: the PDF writer, and [`tounicode`] its glyphs' text (with [`agl`],
//!   the Adobe Glyph List), as xdvipdfmx derives it.
//!
//! The display list goes to `FLASHTEX_DISPLAY_LIST` (spec §6.6) as pages
//! complete; at the end [`pdf`] writes the PDF from the display list.

pub mod agl;
pub mod cffcid;
pub mod cffsimple;
pub mod cfg;
pub mod cmap;
pub mod content;
pub mod doc;
pub mod eps;
pub mod fontmap;
pub mod fonts;
pub mod images;
pub mod mpost;
pub mod num;
pub mod page;
pub mod pdf;
pub mod pdfdev;
pub mod pdfobj;
pub mod pkfont;
pub mod psinline;
pub mod pst;
pub mod special;
pub mod t1char;
pub mod t1native;
pub mod tounicode;
pub mod tpic;
pub mod ttsimple;
pub mod ttsubset;
pub mod type1c;
pub mod vf;
pub mod viewer;
pub mod vmetrics;

use crate::generated::consts::{dvi_buf_size, font_base};
use crate::generated::Globals;
use crate::system::ByteFile;
use doc::{Built, Doc};
use flashtex_display_list::frame::write_frame;
use flashtex_display_list::kind;
use flashtex_display_list::page::Item;
use flashtex_display_list::resource::Font;
use flashtex_engine::pdftex::utils::make_pdf_time;
use std::collections::{HashMap, HashSet};
use std::io::Write;

/// `n / d` rounded to nearest, halves away from zero (d > 0).
pub fn div_round(n: i128, d: i128) -> i128 {
    flashtex_engine::displaylist::fixed::div_round(n, d)
}

/// The output of one run in PDF mode.
pub struct Output {
    pub doc: Doc,
    /// The PDF file, opened by `dvi_open_out` (as xetex opens its pipe).
    pub pdf: Option<std::fs::File>,
    pub pdf_name: String,
    dl: Option<DlSink>,
    /// A resident engine's run: the output's reports (`FlashTeX output:
    /// ...` lines), which a run in a process of its own writes to its
    /// standard error.
    pub reports: Option<Vec<String>>,
    /// Compress the PDF's streams: not for a host's preview compiles
    /// (`FLASHTEX_UNICODE_PREVIEW=1`, `resident::Spec::preview`), whose PDF is the
    /// preview's, its streams stored, as the pdfTeX host's (spec §6.3);
    /// an export's is compressed.
    pub compress: bool,
}

/// Where display-list frames go, and what has been sent there.
struct DlSink {
    w: Box<dyn Write + Send>,
    /// What the client holds (an incremental client of the Unicode host,
    /// `host::compile::Held`): a page or form frame it holds is not sent.
    held: Option<HeldFrames>,
    fonts: HashSet<u16>,
    images: HashSet<u32>,
    forms: usize,
    /// Forms sent while still reserved (`pdf:uxobj` before `pdf:bxobj`,
    /// `page::Builder::reserve_form`: empty), to be sent again once they
    /// are made ([`send_page`]).
    reserved_sent: Vec<u32>,
    /// The source map's spans and files sent (spec §5.3).
    spans: HashSet<u32>,
    files: HashSet<u32>,
    /// `FLASHTEX_DISPLAY_LIST_FONT_FORMATS`: the font formats whose
    /// programs the reader takes (`None`: all).
    formats: Option<HashSet<String>>,
}

impl Output {
    /// The output for a run, with the display list going where
    /// `FLASHTEX_DISPLAY_LIST` says (spec §6.6), if it is set.
    pub fn from_env() -> Output {
        use flashtex_display_list::endpoint::{Endpoint, ENV};
        let dl = match Endpoint::from_env() {
            None => None,
            Some(Err(e)) => {
                eprintln!("{e}");
                None
            }
            Some(Ok(ep)) => match ep.open_writer() {
                Ok(w) => Some(DlSink {
                    w,
                    held: None,
                    fonts: HashSet::new(),
                    images: HashSet::new(),
                    forms: 0,
                    reserved_sent: Vec::new(),
                    spans: HashSet::new(),
                    files: HashSet::new(),
                    formats: std::env::var("FLASHTEX_DISPLAY_LIST_FONT_FORMATS")
                        .ok()
                        .map(|s| {
                            s.split(',')
                                .map(|f| f.trim().to_string())
                                .filter(|f| !f.is_empty())
                                .collect()
                        }),
                }),
                Err(e) => {
                    eprintln!("{ENV}: {ep}: {e}");
                    None
                }
            },
        };
        let mut o = Output::with_sink(dl);
        o.compress = std::env::var("FLASHTEX_UNICODE_PREVIEW").map_or(true, |v| v != "1");
        o
    }

    /// The output of a resident engine's run (`crate::resident`): the
    /// display list goes to `w` (none: no display list), the programs of
    /// fonts in `formats` only (`None`: all), and the output's reports are
    /// kept ([`Output::reports`]) instead of going to the standard error.
    pub fn to_writer(
        w: Option<Box<dyn Write + Send>>,
        formats: Option<HashSet<String>>,
        cache: Option<std::sync::Arc<fonts::FontCache>>,
        held: Option<HeldFrames>,
    ) -> Output {
        let dl = w.map(|w| DlSink {
            w,
            held,
            fonts: HashSet::new(),
            images: HashSet::new(),
            forms: 0,
            reserved_sent: Vec::new(),
            spans: HashSet::new(),
            files: HashSet::new(),
            formats,
        });
        let mut o = Output::with_sink(dl);
        o.reports = Some(Vec::new());
        o.doc.fonts.cache = cache;
        o
    }

    fn with_sink(dl: Option<DlSink>) -> Output {
        let mut doc = Doc::new();
        doc.default_paper = Some(cfg::default_paper());
        Output {
            doc,
            pdf: None,
            pdf_name: String::new(),
            dl,
            reports: None,
            compress: true,
        }
    }

    /// A resident run restarted from a page checkpoint
    /// (`crate::ckpt::PageCk`): the document as it was there, its PDF file
    /// open again if it was, and its pages and forms sent again to the
    /// display list, in order (each compile's pages are the client's anew).
    /// `keep`: but for the pages an incremental client has, which may be
    /// newer than these (`resident::Engine::hold_back`).
    pub fn resume(
        &mut self,
        snap: &crate::ckpt::OutSnap,
        g: &crate::generated::Globals,
        keep: bool,
    ) -> Result<(), String> {
        let cache = self.doc.fonts.cache.take();
        self.doc = snap.doc.clone();
        self.doc.fonts.cache = cache;
        self.pdf_name = snap.pdf_name.clone();
        if snap.pdf_open {
            let f = std::fs::File::create(&self.pdf_name)
                .map_err(|e| format!("{}: {e}", self.pdf_name))?;
            self.pdf = Some(f);
        }
        let pages = self.doc.pages.clone();
        let held = self.dl.as_ref().and_then(|d| d.held.clone());
        for b in &pages {
            if let Some(h) = held.as_ref().filter(|_| keep) {
                let mut h = h.lock().unwrap();
                if matches!(h.pages.get(b.dl.index as usize), Some(Some(_))) {
                    h.seen += 1;
                    continue;
                }
            }
            // with the source map's files and spans (the engine's map is
            // the checkpoint's, which holds all those of these pages)
            send_page(self, b, |spans, sent, files| {
                g.dl_sources(spans, sent, files)
            });
        }
        Ok(())
    }

    /// A report of the output: kept (a resident engine's run), else on the
    /// standard error, where the host that started the run reads it.
    fn report(&mut self, line: String) {
        match self.reports.as_mut() {
            Some(r) => r.push(line),
            None => eprintln!("{line}"),
        }
    }
}

/// TFM character dimensions from the engine's font tables.
struct EngineMetrics<'g>(&'g Globals);

impl page::Metrics for EngineMetrics<'_> {
    fn native_path(&self, k: i32) -> Option<Vec<u8>> {
        let f = k + font_base + 1;
        if f < 0 || f > self.0.font_ptr {
            return None;
        }
        #[cfg(target_os = "macos")]
        if let Some(a) = self.0.aat_font(f) {
            return Some(a.file_path());
        }
        self.0.font_engine(f).map(|e| e.font.filename.clone())
    }

    fn tfm_char(&self, k: i32, c: u32) -> Option<(i32, i32, i32)> {
        let g = self.0;
        // dvi_font_def numbers font f as f - font_base - 1
        let f = (k + font_base + 1) as usize;
        if f > g.font_ptr as usize {
            return None;
        }
        let c = c as i32;
        if c < g.font_bc[f] || c > g.font_ec[f] {
            return None;
        }
        let ci = g.font_info[(g.char_base[f] + c) as usize];
        let wi = ci.qqqq_b0();
        if wi == 0 {
            return None;
        }
        let hd = ci.qqqq_b1();
        let w = g.font_info[(g.width_base[f] + wi) as usize].int();
        let h = g.font_info[(g.height_base[f] + hd / 16) as usize].int();
        let d = g.font_info[(g.depth_base[f] + hd % 16) as usize].int();
        Some((w, h, d))
    }
}

/// `ship_out` has written a page (its `fflush`): read it into the
/// display list.
pub fn page_done(g: &mut Globals, f: &mut ByteFile) {
    g.resident_poll();
    crate::passreport::page_done(g);
    let Some(mut out) = g.host.out.take() else {
        return;
    };
    let start = g.last_bop as i64;
    let end = g.dvi_offset as i64 + g.dvi_ptr as i64;
    let gone = g.dvi_gone as i64;
    let mut bytes = Vec::with_capacity((end - start).max(0) as usize);
    let mut missing = None;
    if let Some(m) = f.mem.as_mut() {
        let byte = |p: i64| -> Option<u8> {
            if p < gone {
                let i = usize::try_from(p - m.base as i64).ok()?;
                m.buf.get(i).copied()
            } else {
                let off = g.dvi_offset as i64;
                let i = if p >= off {
                    p - off
                } else {
                    p - off + dvi_buf_size as i64
                };
                usize::try_from(i)
                    .ok()
                    .filter(|&i| i < dvi_buf_size as usize)
                    .map(|i| g.dvi_buf[i] as u8)
            }
        };
        // The first page: the preamble's comment, which xdvipdfmx makes
        // the PDF's `/Creator`.
        if out.doc.dvi_comment.is_none() && byte(0) == Some(247) {
            if let Some(k) = byte(14) {
                out.doc.dvi_comment = (15..15 + k as i64).map(byte).collect();
            }
        }
        for p in start..end {
            match byte(p) {
                Some(b) => bytes.push(b),
                None => {
                    missing = Some(p);
                    break;
                }
            }
        }
        m.consumed(end as u64);
    }
    // (a resident run keeps what the page is built from: `Built::replay`)
    let resident = g.host.resident.is_some();
    let pictures: Vec<String> = if resident {
        g.host.pictures.iter().cloned().collect()
    } else {
        vec![]
    };
    out.doc.pictures.append(&mut g.host.pictures);
    // (the first page's, which the XDV file has: a later `\mag` is an error)
    let mag = g.mag_set;
    let page_no = g.total_pages as u32; // already counted
                                        // The source map's markers of this page, as offsets into its bytes
                                        // (`crate::dlsource`); each page starts unmarked.
    let marks: Vec<(u32, u32, u16)> = std::mem::take(&mut g.host.dl.markers)
        .into_iter()
        .filter(|m| (m.pos as i64) >= start && (m.pos as i64) < end)
        .map(|m| ((m.pos as i64 - start) as u32, m.span, m.col))
        .collect();
    g.host.dl.page_done();
    let keep = resident && missing.is_none();
    let (xdv, page_marks) = if keep {
        (bytes.clone(), marks.clone())
    } else {
        (vec![], vec![])
    };
    let reads = keep.then(flashtex_engine::system::reads_len);
    let built = match missing {
        Some(p) => Err(format!("byte {p} of the XDV stream is not in memory")),
        None => {
            page::Builder::page_marked(&mut out.doc, &EngineMetrics(g), mag, page_no, &bytes, marks)
        }
    };
    let replay = reads.map(|n| doc::Replay {
        xdv,
        marks: page_marks,
        mag,
        pictures,
        inputs: flashtex_engine::system::reads_since(n),
    });
    match built {
        Ok(mut b) => {
            b.forms_at = out.doc.forms.len();
            b.replay = replay.map(std::sync::Arc::new);
            let sent = send_page(&mut out, &b, |spans, sent, files| {
                g.dl_sources(spans, sent, files)
            });
            let typed = g.host.resident.as_mut().and_then(|r| r.typed.as_mut());
            if let Some(t) = typed.filter(|_| sent) {
                t.changed = true;
            }
            out.doc.pages.push(std::sync::Arc::new(b));
        }
        Err(e) => out.doc.errors.push(format!("page {page_no}: {e}")),
    }
    g.host.out = Some(out);
}

/// The convergence jump (`crate::conv`): page `page_no` built again into
/// this run's document from what the converged run built it from
/// ([`doc::Built::replay`]), and sent to the display list, as `page_done`
/// does. The engine's state is the converged run's after the page (its
/// fonts are loaded).
///
/// `keys`: the old run's document's resource keys. Where the page built
/// again has the old one's display list and every id both documents have
/// names the same resource, its frame is the old one's (`encode` makes it
/// from these alone), and is not made again (READ-TRACK-2).
pub fn replay_page(
    g: &mut Globals,
    old: &doc::Built,
    page_no: u32,
    keys: Option<&doc::DocKeys>,
) -> Result<(), String> {
    let r = old.replay.clone().ok_or("the page's XDV was not kept")?;
    let mut out = g.host.out.take().ok_or("no output")?;
    out.doc.pictures.extend(r.pictures.iter().cloned());
    let reads = flashtex_engine::system::reads_len();
    let built = page::Builder::page_marked(
        &mut out.doc,
        &EngineMetrics(g),
        r.mag,
        page_no,
        &r.xdv,
        r.marks.clone(),
    );
    // (what this build read: the old one's, unless the files differ now)
    let inputs = flashtex_engine::system::reads_since(reads);
    let r = if inputs == r.inputs {
        r
    } else {
        std::sync::Arc::new(doc::Replay {
            xdv: r.xdv.clone(),
            marks: r.marks.clone(),
            mag: r.mag,
            pictures: r.pictures.clone(),
            inputs,
        })
    };
    match built {
        Ok(mut b) => {
            b.forms_at = out.doc.forms.len();
            b.replay = Some(r);
            if let (Some(f), Some(k), Some(at)) = (old.frame.get(), keys, old.geometry.get()) {
                // (the frame has the glyphs where the PDF draws them, which
                // the page's supplement and fonts decide too)
                if b.dl == old.dl && k.agree(&out.doc) {
                    let seen = pdf::geometry(&out.doc, &b);
                    let _ = b.geometry.set(seen.digest());
                    let _ = b.frame.set(if b.geometry.get() == Some(at) {
                        f.clone()
                    } else {
                        make_frame(&out.doc, &b, &seen)
                    });
                }
            }
            send_page(&mut out, &b, |spans, sent, files| {
                g.dl_sources(spans, sent, files)
            });
            out.doc.pages.push(std::sync::Arc::new(b));
        }
        Err(e) => out.doc.errors.push(format!("page {page_no}: {e}")),
    }
    g.host.out = Some(out);
    Ok(())
}

/// Whether two resident runs' documents are alike, judged by how they were
/// made (READ-TRACK-3). Every such document is `Doc::new`'s, then the pages
/// built in turn ([`page_done`]; a run from a page checkpoint goes on from
/// a copy of that checkpoint's document), and the builder is a function of
/// the document, the page's XDV bytes, its markers, `\mag`, the pictures
/// found for it, the files it reads and the lookups it makes (a
/// `pdf:fstream`, a font program: [`doc::Inputs`]) and the engine's metrics
/// of the fonts the XDV names (the same fonts: the XDV defines them, here
/// or on an earlier page). So two documents are alike when they have the
/// same pages, each the same one or built from the same inputs
/// ([`Replay`](doc::Replay)) after the same
/// number of forms, and the same paper, XDV comment and pictures. A
/// document with an error is never alike: a page that could not be built
/// leaves an error, not a page, and may have changed the document.
pub fn same_doc(new: &doc::Doc, old: &doc::Doc) -> bool {
    let same_page = |a: &std::sync::Arc<Built>, b: &std::sync::Arc<Built>| {
        std::sync::Arc::ptr_eq(a, b)
            || a.forms_at == b.forms_at
                && match (&a.replay, &b.replay) {
                    (Some(x), Some(y)) => {
                        std::sync::Arc::ptr_eq(x, y)
                            || x.mag == y.mag
                                && x.xdv == y.xdv
                                && x.marks == y.marks
                                && x.pictures == y.pictures
                                && x.inputs == y.inputs
                    }
                    _ => false,
                }
    };
    new.pages.len() == old.pages.len()
        && new.forms.len() == old.forms.len()
        && new.errors.is_empty()
        && old.errors.is_empty()
        && new.dvi_comment == old.dvi_comment
        && new.default_paper == old.default_paper
        && new.pictures == old.pictures
        // (from the last page: a page this run built is likelier to differ)
        && new
            .pages
            .iter()
            .rev()
            .zip(old.pages.iter().rev())
            .all(|(a, b)| same_page(a, b))
}

/// The convergence jump (`crate::conv`) where this run's document at page
/// `k`, the convergence point, is the old run's there ([`same_doc`]), or is
/// but for its pages ([`doc::Doc::alike`]): the
/// old run's document at its later checkpoint, `at_l`, is what building its
/// pages after `k` again would make. It is taken over, with this run's
/// pages up to `k` and its font cache, and the pages after `k` are sent
/// with the frames they were sent with.
pub fn adopt_doc(g: &mut Globals, at_l: &doc::Doc, k: usize) -> Result<(), String> {
    let mut out = g.host.out.take().ok_or("no output")?;
    if out.doc.pages.len() != k || at_l.pages.len() < k {
        g.host.out = Some(out);
        return Err("the documents' pages are not the jump's".into());
    }
    let mut d = at_l.clone();
    d.fonts.cache = out.doc.fonts.cache.take();
    d.pages[..k].clone_from_slice(&out.doc.pages);
    out.doc = d;
    let later: Vec<std::sync::Arc<Built>> = out.doc.pages[k..].to_vec();
    for b in &later {
        send_page(&mut out, b, |spans, sent, files| {
            g.dl_sources(spans, sent, files)
        });
    }
    g.host.out = Some(out);
    Ok(())
}

/// The end of the run (`dvi_close`): the PDF. 0, or a nonzero driver
/// return code.
pub fn finish(g: &mut Globals) -> i32 {
    let Some(mut out) = g.host.out.take() else {
        return 0;
    };
    let mut rc = 0;
    if let Some(dl) = out.dl.as_mut() {
        if dl.w.flush().is_err() {
            out.dl = None;
        }
    }
    let mut reports = vec![];
    for (what, n) in &out.doc.unknown {
        reports.push(format!("FlashTeX output: {n} unknown special(s) `{what}'"));
    }
    for d in &out.doc.diagnostics {
        reports.push(format!("FlashTeX output: {d}"));
    }
    for e in &out.doc.errors {
        reports.push(format!("! FlashTeX output: {e}"));
        rc = 1;
    }
    if let Some(m) = out.doc.fatal.clone() {
        // where TeX Live's xdvipdfmx stops (`fonts::Locate`): its message
        // on the standard error as error.c's `ERROR` writes it, no PDF
        // (the file xetex opened is left, empty), and xetex's
        // "Error 256 (driver return code)", the wait status of exit(1)
        if out.pdf.take().is_some() {
            reports.push(String::new());
            reports.push(format!("xdvipdfmx:fatal: {m}"));
            reports.push(String::new());
            reports.push("No output PDF file written.".into());
            rc = 256;
        }
    }
    if let Some(mut file) = out.pdf.take() {
        let opts = pdf::Options {
            producer: format!("FlashTeX (Unicode mode, {})", crate::system::BANNER),
            date: pdf_date(g.host.clock.map(|c| c.0)),
            compress: out.compress,
        };
        match pdf::write(&out.doc, &opts) {
            Ok((bytes, warnings)) => {
                for w in warnings {
                    reports.push(format!("FlashTeX output: {w}"));
                }
                if let Err(e) = file.write_all(&bytes).and_then(|_| file.flush()) {
                    // an error (`!`): no PDF was made (a full disk, #1612)
                    reports.push(format!("! FlashTeX output: writing {}: {e}", out.pdf_name));
                    rc = 1;
                }
            }
            Err(e) => {
                // an error too: the PDF was not made (a BMP image, a
                // broken Type 1 font)
                reports.push(format!("! FlashTeX output: {e}"));
                rc = 1;
            }
        }
    }
    for r in reports {
        out.report(r);
    }
    g.host.out = Some(out);
    rc
}

/// `/CreationDate` as xdvipdfmx writes it (dpxutil.c's
/// `dpx_util_format_asn_date` with its time zone): `SOURCE_DATE_EPOCH`,
/// when it is valid (`dpx_util_get_unique_time_if_given`, with or without
/// `FORCE_SOURCE_DATE`), in UTC with `Z`; else `session` (the pinned
/// clock, `Host::clock`) or now, in local time with its offset
/// (`+09'00'`, or `Z` at UTC).
fn pdf_date(session: Option<i64>) -> Option<String> {
    if let Some(t) =
        std::env::var_os("SOURCE_DATE_EPOCH").and_then(|v| source_date_epoch(v.as_encoded_bytes()))
    {
        return String::from_utf8(make_pdf_time(t, true)).ok();
    }
    let now = session.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64)
    });
    String::from_utf8(make_pdf_time(now, false)).ok()
}

/// `SOURCE_DATE_EPOCH` as dvipdfmx reads it: `strtoll(s, &end, 10)` must
/// end the string, not overflow and not be negative. strtoll skips leading
/// white space and takes a sign; with no digits it reads nothing, so the
/// empty string is 0 and white space alone is not a number.
fn source_date_epoch(s: &[u8]) -> Option<i64> {
    if s.is_empty() {
        return Some(0);
    }
    let mut i = 0;
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let neg = match s.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    let digits = &s[i..];
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let mut v: i64 = 0;
    for &d in digits {
        // an overflow sets ERANGE: not valid
        v = v.checked_mul(10)?.checked_add(i64::from(d - b'0'))?;
    }
    if neg {
        v = -v;
    }
    (v >= 0).then_some(v)
}

/// Send a page, and the forms and resources it needs first, to the
/// display-list sink: the forms made since the last page, which were
/// `b.forms_at` when it shipped (a page sent again by `Output::resume`
/// comes after the forms it came after), and before them the source map's
/// files and spans they use (`sources`: `Globals::dl_sources`). Whether the
/// page went out: the client may hold it already.
fn send_page(
    out: &mut Output,
    b: &Built,
    sources: impl FnOnce(&[u32], &mut HashSet<u32>, &mut HashSet<u32>) -> Option<Vec<u8>>,
) -> bool {
    let Some(dl) = out.dl.as_mut() else {
        return false;
    };
    let mut sent = false;
    let doc = &out.doc;
    // The source map's spans of the page and of the forms sent with it,
    // declared before them (spec §5.3).
    let forms_to = b.forms_at.min(doc.forms.len());
    let mut spans: Vec<u32> = doc.forms[dl.forms.min(forms_to)..forms_to]
        .iter()
        .map(|f| &**f)
        .chain(std::iter::once(b))
        .flat_map(|x| x.dl.items.iter())
        .filter_map(|it| match it {
            Item::Span(s) => Some(*s),
            _ => None,
        })
        .collect();
    spans.sort_unstable();
    spans.dedup();
    let src = sources(&spans, &mut dl.spans, &mut dl.files);
    let mut ok = true;
    let mut send = |k: u8, body: &[u8], w: &mut Box<dyn Write + Send>| {
        if ok && write_frame(w, k, body).is_err() {
            ok = false;
        }
    };
    if let Some(src) = src {
        send(kind::SOURCES, &src, &mut dl.w);
    }
    let reserved = |id: u32| doc.reserved_forms.values().any(|&(r, _)| r == id);
    // Forms made since the last page.
    while dl.forms < b.forms_at.min(doc.forms.len()) {
        let form = &doc.forms[dl.forms];
        dl.forms += 1;
        if reserved(dl.forms as u32) {
            dl.reserved_sent.push(dl.forms as u32);
        }
        send_resources(dl, doc, form, &mut send);
        let body = frame(doc, form);
        if !dl
            .held
            .as_ref()
            .is_some_and(|h| h.lock().unwrap().holds_form(form, body))
        {
            send(kind::FORM, body, &mut dl.w);
        }
    }
    // Forms sent empty, reserved, and made since (lane fuzz-4: tkz-tab's
    // shadings, a `pdf:uxobj` on page 1 and the `pdf:bxobj` later): their
    // pages showed them empty in the compile that made them, where a run
    // resumed after the form was made sent it whole.
    let made: Vec<u32> = dl
        .reserved_sent
        .iter()
        .copied()
        .filter(|&id| !reserved(id))
        .collect();
    if !made.is_empty() {
        dl.reserved_sent.retain(|id| !made.contains(id));
        for id in made {
            let Some(form) = doc.forms.get(id as usize - 1) else {
                continue;
            };
            send_resources(dl, doc, form, &mut send);
            send(kind::FORM, frame(doc, form), &mut dl.w);
        }
    }
    send_resources(dl, doc, b, &mut send);
    let body = frame(doc, b);
    if !dl
        .held
        .as_ref()
        .is_some_and(|h| h.lock().unwrap().holds_page(b, body))
    {
        send(kind::PAGE, body, &mut dl.w);
        sent = true;
    }
    if !ok || dl.w.flush().is_err() {
        out.dl = None;
    }
    flashtex_page_sent();
    sent
}

/// A page's frame has been written to the display-list sink. It does
/// nothing: it is a marker at which a profiler can take its counts
/// (`tools/incr-bench/unicode.py --callgrind` runs the host under callgrind
/// with `--dump-after=flashtex_page_sent`, so the instructions up to each
/// page are known exactly, on the engine's own thread).
#[no_mangle]
#[inline(never)]
pub extern "C" fn flashtex_page_sent() {
    std::hint::black_box(());
}

fn send_resources(
    dl: &mut DlSink,
    doc: &Doc,
    b: &Built,
    send: &mut impl FnMut(u8, &[u8], &mut Box<dyn Write + Send>),
) {
    for &id in &b.fonts {
        if !dl.fonts.insert(id) {
            continue;
        }
        let Some(r) = doc.fonts.resource(id) else {
            continue;
        };
        let format = r.info.str_field("format").unwrap_or("none");
        let withheld = dl
            .formats
            .as_ref()
            .is_some_and(|ok| !matches!(format, "type1" | "none") && !ok.contains(format))
            || dl
                .held
                .as_ref()
                .is_some_and(|h| h.lock().unwrap().programs.contains(&r.key));
        let font = Font {
            id,
            key: r.key,
            info: r.info.clone(),
            program: if withheld {
                Vec::new()
            } else {
                r.program.to_vec()
            },
        };
        send(kind::FONT, &font.encode(), &mut dl.w);
    }
    for &id in &b.images {
        if !dl.images.insert(id) {
            continue;
        }
        let Some(img) = doc.images.get(id) else {
            continue;
        };
        send(kind::IMAGE, img.info.to_string().as_bytes(), &mut dl.w);
    }
}

/// What an incremental client of the Unicode host holds of a connection's
/// frames (`host::compile::Held`, which shares it with the runs it starts in
/// its own process): the last `PAGE` frame it was sent at each index and
/// `FORM` frame for each id. A run that has it sends a page or form only
/// when its frame is not the one the client holds (and records what it
/// sends), so a page before the restart point or after convergence, sent
/// again from the cache, costs nothing.
///
/// "The one the client holds" is byte equality, not a hash's: the 64-bit
/// [`digest`] only rules out most frames that differ before the bytes are
/// compared, so no two different frames can be taken for each other
/// (REVIEW-B on #2109). A frame's own 32-byte content hash would not do:
/// it covers what the page draws, not its links, destinations, text or
/// source spans, which a client also shows.
#[derive(Debug, Default)]
pub struct FrameDigests {
    /// Per page index: the frame the client holds, if any.
    pub pages: Vec<Option<HeldFrame>>,
    /// Per form id: the frame the client holds.
    pub forms: HashMap<u32, HeldFrame>,
    /// The pages the run passed to the display list (sent or held): the
    /// document's, at the end of a run.
    pub seen: u32,
    /// The keys of the fonts whose program the client holds (`host::compile`
    /// sets them before a run): a font resource of one of these goes to the
    /// host without its program, which the host would take off anyway (a
    /// CJK font's is megabytes, at every compile).
    pub programs: HashSet<[u8; 32]>,
}

/// A frame a client holds: its [`digest`] and its bytes.
#[derive(Debug, Clone)]
pub struct HeldFrame {
    pub digest: u64,
    pub bytes: std::sync::Arc<[u8]>,
}

impl HeldFrame {
    fn new(digest: u64, frame: &[u8]) -> HeldFrame {
        HeldFrame {
            digest,
            bytes: frame.into(),
        }
    }

    /// Whether this is `frame` (whose digest is `d`): the digests, then
    /// every byte.
    fn is(&self, d: u64, frame: &[u8]) -> bool {
        self.digest == d && *self.bytes == *frame
    }
}

pub type HeldFrames = std::sync::Arc<std::sync::Mutex<FrameDigests>>;

impl FrameDigests {
    /// Whether the client holds `frame` (digest `d`) as the page at
    /// `index`; records it as held either way (it is sent when not).
    pub fn page(&mut self, index: usize, d: u64, frame: &[u8]) -> bool {
        self.seen += 1;
        if self.pages.len() <= index {
            self.pages.resize(index + 1, None);
        }
        let slot = &mut self.pages[index];
        if slot.as_ref().is_some_and(|h| h.is(d, frame)) {
            return true;
        }
        *slot = Some(HeldFrame::new(d, frame));
        false
    }

    pub fn form(&mut self, id: u32, d: u64, frame: &[u8]) -> bool {
        if self.forms.get(&id).is_some_and(|h| h.is(d, frame)) {
            return true;
        }
        self.forms.insert(id, HeldFrame::new(d, frame));
        false
    }

    fn holds_page(&mut self, b: &Built, frame: &[u8]) -> bool {
        let d = *b.digest.get_or_init(|| digest(frame));
        self.page(b.dl.index as usize, d, frame)
    }

    fn holds_form(&mut self, b: &Built, frame: &[u8]) -> bool {
        let d = *b.digest.get_or_init(|| digest(frame));
        self.form(b.dl.index, d, frame)
    }
}

/// A frame's digest: 64 bits of a multiply-rotate hash over its words and
/// its length (a page is some 100 KB, hashed at memory speed; made once a
/// page, `Built::digest`). Not collision-resistant (each step is a
/// bijection of the word, so frames of one length that agree after
/// differing words are easy to make): [`FrameDigests`] compares the bytes
/// after it.
pub fn digest(b: &[u8]) -> u64 {
    const K: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut h = (b.len() as u64).wrapping_mul(K) ^ 0x5851_F42D_4C95_7F2D;
    let (words, rest) = b.as_chunks::<8>();
    for c in words {
        h = (h ^ u64::from_le_bytes(*c)).wrapping_mul(K).rotate_left(29);
    }
    let mut last = [0u8; 8];
    last[..rest.len()].copy_from_slice(rest);
    h = (h ^ u64::from_le_bytes(last)).wrapping_mul(K);
    // (a digest is never 0, which is "none")
    (h ^ (h >> 31)).max(1)
}

/// A built page's or form's `PAGE`/`FORM` body, with its content hash
/// (made once a page: `Built::frame`), without a copy.
fn frame<'a>(doc: &Doc, b: &'a Built) -> &'a [u8] {
    b.frame.get_or_init(|| {
        let seen = pdf::geometry(doc, b);
        let _ = b.geometry.set(seen.digest());
        make_frame(doc, b, &seen)
    })
}

/// [`frame`]'s body, for a page or form drawn as `seen` says.
fn make_frame(doc: &Doc, b: &Built, seen: &viewer::Seen) -> Vec<u8> {
    let mut page = b.dl.clone();
    // The glyphs, rules, paths, images and forms where FlashTeX's PDF
    // draws them (spec §4.2, §4.4).
    pdf::place(&mut page, seen);
    // The border a viewer draws round each link (spec §4.5).
    page.set_link_borders(link_borders(doc, b));
    let font_key = |id: u16| doc.fonts.resource(id).map_or([0; 32], |r| r.key);
    let image_key = |id: u32| doc.images.get(id).map_or([0; 32], |i| i.key);
    page.hash = page.content_hash(&font_key, &image_key);
    page.encode()
}

/// One border per display-list link of `b` (`LINK_BORDERS`, spec §4.5):
/// read from the dictionary its annotation is written with (a named one's
/// as `pdf:put @name` has left it by now).
fn link_borders(doc: &Doc, b: &Built) -> Vec<flashtex_display_list::page::LinkBorder> {
    use flashtex_display_list::page::LinkBorder;
    let mut out = vec![LinkBorder::none(); b.dl.links.len()];
    for a in &b.sup.annots {
        let Some(slot) = a.link.and_then(|i| out.get_mut(i)) else {
            continue;
        };
        let named = a.name.as_ref().and_then(|n| match doc.named.get(n) {
            Some(doc::Named::Obj(o @ pdfobj::Obj::Dict(_))) => Some(o.clone()),
            _ => None,
        });
        let dict = named.unwrap_or_else(|| pdfobj::Obj::Dict(a.dict.clone()));
        let mut bytes = Vec::new();
        let mut none = |_: &[u8]| None;
        pdfobj::Writer { named: &mut none }.write(&dict, &mut bytes);
        *slot = LinkBorder::of_annot(&bytes);
    }
    out
}

/// A built page's or form's `PAGE`/`FORM` body ([`frame`]), copied.
pub fn encode(doc: &Doc, b: &Built) -> Vec<u8> {
    frame(doc, b).to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    struct Shared(Arc<Mutex<Vec<u8>>>);
    impl Write for Shared {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A font whose program the client holds goes to the host without it
    /// (the host would take it off: a CJK font's is megabytes, at every
    /// compile); another goes with it.
    #[test]
    fn a_program_the_client_holds_is_not_sent_to_the_host() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../apps/mac/Fonts/texgyrecursor-regular.otf"
        );
        for holds in [false, true] {
            let held = HeldFrames::default();
            let sent = Arc::new(Mutex::new(Vec::new()));
            let mut out = Output::to_writer(
                Some(Box::new(Shared(sent.clone()))),
                None,
                None,
                Some(held.clone()),
            );
            out.doc.fonts.define(
                0,
                fonts::FontDef::Native(fonts::NativeDef {
                    path: path.as_bytes().to_vec(),
                    index: 0,
                    size: 10 << 16,
                    flags: 0,
                    rgba: None,
                    extend: None,
                    slant: None,
                    embolden: None,
                }),
            );
            let res = out.doc.fonts.get(0).unwrap().res;
            let key = out.doc.fonts.resource(res).unwrap().key;
            if holds {
                held.lock().unwrap().programs.insert(key);
            }
            let b = Built {
                dl: flashtex_display_list::page::Page::new(
                    flashtex_display_list::page::StreamKind::Page,
                    0,
                ),
                sup: doc::Supplement::default(),
                fonts: vec![res],
                images: vec![],
                forms: vec![],
                frame: std::sync::OnceLock::new(),
                geometry: std::sync::OnceLock::new(),
                digest: std::sync::OnceLock::new(),
                forms_at: 0,
                replay: None,
                pdf: Default::default(),
                glyph_use: Default::default(),
            };
            send_page(&mut out, &b, |_, _, _| None);
            let bytes = sent.lock().unwrap().clone();
            let mut r = &bytes[..];
            let mut program = None;
            while let Some((k, body)) = flashtex_display_list::frame::read_frame(&mut r).unwrap() {
                if k == kind::FONT {
                    let f = Font::decode(&body).unwrap();
                    assert_eq!(f.key, key);
                    program = Some(f.program.len());
                }
            }
            let program = program.expect("a FONT frame");
            assert_eq!(
                program == 0,
                holds,
                "program of {program} bytes (held: {holds})"
            );
        }
    }
}
