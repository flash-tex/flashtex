//! `dl3-keys`: keystroke-to-page latency through a running `flashtex-host`
//! (protocol 3.1, `"incremental": true`), measured on the client side of the
//! socket, as the app sees it.
//!
//!     dl3-keys --socket PATH --root DIR --main main.tex [--output-dir DIR]
//!         [--keys N] [--at FRACTION] [--gap-ms MS] [--overlap] [--no-viewport]
//!         [--page INDEX] [--where start|middle|end] [--sentence] [--includeonly NAME,...]
//!
//! Opens the document (compiles until nothing changes), picks a prose line
//! whose glyphs are on one page about FRACTION (default 0.5) into the
//! document, then types N keystrokes there (default 40): alternately a
//! letter inserted into a word and the same letter deleted, each sent as a
//! `COMPILE` with the edit and that page as the `viewport`, the next one
//! after the previous `DONE` (plus MS) -- or, with `--overlap`, as soon as
//! the previous keystroke's edited page has arrived, while that compile's
//! background work goes on (the host preempts it). Per keystroke it prints one JSON
//! line: time to the first `PAGE`, to the edited page, to `DONE` (ms from
//! sending `COMPILE`), the first page's index, and the host's `DONE`; then a
//! summary with the median, p95 and maximum.
//!
//! `--page INDEX` picks the prose line on (0-based) page INDEX nearest to it
//! instead of `--at`; `--where` types in the line's second word (`start`),
//! the first plain word after its middle (`middle`, the default) or its
//! last plain word (`end`); `--sentence` inserts twelve words there (a
//! change that reflows the paragraph) and deletes them again, instead of
//! one letter.
//!
//! `--line N` (1-based, with `--page INDEX` as the watched page) gives the
//! line to type in instead of searching for one. The search needs the
//! line's glyphs on exactly one page, which a beamer deck never offers: a
//! frame's body is collected as an argument and typeset at `\end{frame}`,
//! so every glyph of the frame carries the `\end{frame}` line (as pdfTeX's
//! SyncTeX records it), and an overlay repeats the frame on several pages.
//! A bad `--line`/`--page` (out of range, or a line the display list places
//! on other pages than `--page`), or a line with no plain word for the edit,
//! exits 2 with a message.
//!
//! `--attend MS` tells the host where the first key will be typed (`ATTEND`,
//! spec §6.10: the page as the viewport, the edit's byte as the caret) and
//! waits MS, as the app does between the user's click and the first key. A
//! host without `attend-v1` is only waited for.
//!
//! `--visible N` gives the page N after the edited one (N < 0: before it) as
//! the `viewport`: the app sends the topmost page that shows, even a sliver
//! of it, which is the one before when the line is near a page's top, and any
//! other when the preview was scrolled.
//!
//! `--interval-ms MS` types on a clock instead (keystroke k sent at k * MS,
//! whatever the host is doing, as a user types; with `--kind letter`, two
//! letters typed and deleted in turn, `--keys` a multiple of 4, so that no
//! keystroke's text is that of the three before it): each keystroke's latency
//! is the time to the watched page's first `PAGE` from its own compile or a
//! later one (what the app paints), so compiles superseded before their
//! edited page show as waiting keystrokes; `unpainted` counts those never
//! shown.
//!
//! `--burst` types as `--interval-ms` does, but its clock is the host's
//! progress: a keystroke is sent as soon as the one before has brought any
//! page (or its `DONE`), so it always arrives while that compile is still on
//! its way to the edited page when the restart point is pages before it. A
//! typist faster than the host, on any machine: `by` tells whether each
//! keystroke was painted by its own compile (lane inf-speed, 2026-12-26: at a
//! cold place of Infinite Descent, 39 of 40 keys 120 ms apart were not).
//!
//! `--burst --stop-rejoined LOG` stops compiles at the moment that made the
//! app stall at a place for good (lane inf-speed, 2026-12-26): from the fifth
//! keystroke on, each is sent when the compile before has just rejoined the
//! old run and is not done, which the host's own trace says (LOG: its stderr,
//! run with `FLASHTEX_INCR_DEBUG=1`). A compile that never rejoins is waited
//! for.
//!
//! `--external-tools auto` (a trusted project, as the app sends it: spec
//! §6.4) lets the host run makeindex, bibtex and biber; every compile then
//! lasts until the host's `TOOL` `settled` for it, so the follow-up compiles
//! the tools cause (same id) belong to it and its last `DONE` is its result.
//! Without it the host's default holds (tools off): a document whose index or
//! bibliography a tool makes has fewer pages than pdflatex's (infdesc-x2:
//! 1,140 without its four indexes, 1,152 with them, the oracle's count).
//! Not with `--overlap`.
//!
//! `--edit FILE` (relative to `--root`) types in another file of the project
//! than `--main`, e.g. a book chapter the main file `\input`s; the line search
//! and `--line` then look at that file.
//!
//! `--kind K` (DESIGN.md §8, T7's edit kinds) chooses what a keystroke
//! changes and the next changes back: `letter` (the default: a letter
//! inserted, then deleted), `sentence` (the same as `--sentence`; giving
//! both with another kind is an error), `newline` (the space after the word
//! becomes a line break and back: tools/incr-bench/edits.py's `newline`; the
//! output is the same, every later input line moves), `split` (that space
//! becomes a blank line, edits.py's `split`, and the next keystroke turns the
//! blank line back into the space, edits.py's `join` of that break), `words`
//! (words of a sentence typed after that plain word, one letter a keystroke,
//! nothing taken back: what a person types, so lines and pages move) or
//! `preamble` (a `\newcommand` line after the `\documentclass` line: S₀
//! changes, a full run from the format; page 1 is the watched page and the
//! viewport). `newline` and `split` take the first plain word from the
//! chosen one on whose following space edits.py's conditions hold here (a
//! space then a letter, outside inline math, braces balanced in the line).
//!
//! Each keystroke's line also says how the compile kept the client's pages
//! current (DESIGN.md §1.2, §5.4): `later_pages` (pages after the watched
//! one that arrived after it: the background refresh), `stale_marked` (a
//! `PAGES` marking pages stale arrived before the first of those, or there
//! were none), and `complete` (the last `PAGES` before `DONE` says all of
//! `DONE`'s pages are current). Open compiles' lines carry `first_page_ms`
//! too (`--keys 0`: open only, e.g. a reopen from a persisted S₀).
//!
//! `--tour N` measures the *first* keystroke at N places instead of many at
//! one: N pages spread over the document, each at a prose line of whichever
//! project file it was typeset from, visited out of order (so that no place
//! is prepared by the one before). At each it waits `--gap-ms`, then types
//! `--keys` (default 2) keystrokes, a letter and its deletion in turn; each
//! line also has `place`, `file` and `line`. With `--attend MS` the host is
//! told each place that long before its first keystroke. The summaries are
//! by keystroke number.
//!
//! `--open-once` opens with one compile and types from its first `DONE`
//! (with the tools on, before they have run): the keys come while the
//! document has not converged yet, as in the app right after a first open.
//!
//! `--during-open-ms MS` types while the open's compile still runs: MS after
//! its next pass has started over (a page arrives 100 or more before the
//! furthest one so far: a first open's pass from the start because its
//! `.aux` appeared, after the tools with `--external-tools auto`), the user
//! who types at a page while a cold open is still converging. The open's
//! `DONE` is not waited for; the keys preempt it.

use flashtex_display_list::client::{Client, CompileRequest, Edit, Event};
use flashtex_display_list::json::{s, Json};
use flashtex_display_list::page::Item;
use std::collections::HashMap;
use std::io::Write;
use std::time::{Duration, Instant};

struct Held {
    /// Page index -> the (file, line) of every span its items name.
    lines: HashMap<u32, Vec<(u32, u32)>>,
    spans: HashMap<u32, (u32, u32)>,
    files: HashMap<u32, String>,
    count: usize,
}

struct Result {
    first_page: Option<f64>,
    target_page: Option<f64>,
    first_index: Option<u32>,
    done_ms: f64,
    done: Json,
    /// Pages after the target that arrived after it (the background refresh).
    later_pages: u32,
    /// A `PAGES` with stale pages came before the first of `later_pages`
    /// (true when there were none).
    stale_marked: bool,
    /// The last `PAGES` before `DONE` was complete, with `DONE`'s count.
    complete: Option<bool>,
}

fn compile(c: &mut Client, held: &mut Held, req: &CompileRequest, target: Option<u32>) -> Result {
    compile_as(c, held, req, target, true, None)
}

/// `compile`; with `settle` false, the compile ends at its own first `DONE`
/// even with the tools on (`--open-once`: the tools and their follow-up
/// compile go on while the keys come).
fn compile_as(
    c: &mut Client,
    held: &mut Held,
    req: &CompileRequest,
    target: Option<u32>,
    settle: bool,
    cut: Option<Duration>,
) -> Result {
    let t0 = Instant::now();
    // `--during-open-ms`: stop reading `cut` after this compile's pass
    // started over (a page far before the furthest one so far)
    let (mut cut_at, mut furthest): (Option<Instant>, u32) = (None, 0);
    c.compile(req).expect("send COMPILE");
    // With the external tools on, the compile lasts until `TOOL` `settled`
    // for it; its follow-up compiles (same id) are part of it.
    let tools = settle && req.external_tools.as_deref() == Some("auto");
    let (mut last_done, mut settled): (Option<Json>, bool) = (None, false);
    let (mut first_page, mut target_page, mut first_index) = (None, None, None);
    let (mut later_pages, mut stale_seen, mut stale_marked) = (0u32, false, true);
    let mut last_pages: Option<Json> = None;
    let done = loop {
        if cut_at.is_some_and(|t| Instant::now() >= t) {
            // (the pages so far: the furthest the first pass sent; a `PAGES`
            // in the pass that started over counts that pass's)
            break Json::Obj(vec![
                ("cut".to_string(), Json::Bool(true)),
                ("pages".to_string(), Json::Int(furthest as i64 + 1)),
            ]);
        }
        let ev = c
            .next_event()
            .expect("read")
            .expect("host closed the connection");
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        match ev {
            Event::Started(j) => {
                if j.get("keep").and_then(Json::as_bool) != Some(true) {
                    held.lines.clear();
                }
            }
            Event::Sources(src) => {
                for (i, p) in src.files {
                    held.files.insert(i, p);
                }
                for (i, f, l) in src.spans {
                    held.spans.insert(i, (f, l));
                }
            }
            Event::Page(p) => {
                if cut.is_some() && cut_at.is_none() && p.index + 100 <= furthest {
                    cut_at = cut.map(|d| Instant::now() + d);
                }
                furthest = furthest.max(p.index);
                first_page.get_or_insert(ms);
                first_index.get_or_insert(p.index);
                if Some(p.index) == target {
                    target_page.get_or_insert(ms);
                } else if target_page.is_some() && target.is_some_and(|t| p.index > t) {
                    if later_pages == 0 && !stale_seen {
                        stale_marked = false;
                    }
                    later_pages += 1;
                }
                let lines = p
                    .items
                    .iter()
                    .filter_map(|it| match it {
                        Item::Span(s) if *s != 0 => held.spans.get(s).copied(),
                        _ => None,
                    })
                    .collect();
                held.lines.insert(p.index, lines);
            }
            Event::Error(e) => {
                eprintln!("dl3-keys: host error: {e}");
                std::process::exit(1)
            }
            Event::Pages(j) => {
                if j.get("stale")
                    .and_then(Json::as_array)
                    .is_some_and(|a| !a.is_empty())
                {
                    stale_seen = true;
                }
                last_pages = Some(j);
            }
            Event::Done(d) => {
                let mine = d.int_field("id") == Some(req.id);
                // (an earlier compile's follow-up, `--open-once`, is not this one's)
                if !tools && mine {
                    break d;
                }
                if !tools {
                    continue;
                }
                if mine {
                    last_done = Some(d);
                }
                if settled && last_done.is_some() {
                    break last_done.take().unwrap();
                }
            }
            Event::Tool(j)
                if tools
                    && j.int_field("id") == Some(req.id)
                    && j.str_field("event") == Some("settled") =>
            {
                settled = true;
                if let Some(d) = last_done.take() {
                    break d;
                }
            }
            _ => {}
        }
    };
    let complete = last_pages.map(|j| {
        j.get("complete").and_then(Json::as_bool) == Some(true)
            && j.int_field("count") == done.int_field("pages")
    });
    held.count = done.int_field("pages").unwrap_or(0) as usize;
    let n = held.count as u32;
    held.lines.retain(|&i, _| i < n);
    Result {
        first_page,
        target_page,
        first_index,
        done_ms: t0.elapsed().as_secs_f64() * 1e3,
        done,
        later_pages,
        stale_marked,
        complete,
    }
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if v.is_empty() {
        return f64::NAN;
    }
    v[((v.len() - 1) as f64 * p).round() as usize]
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let arg = |k: &str| {
        a.iter()
            .position(|x| x == k)
            .and_then(|i| a.get(i + 1))
            .cloned()
    };
    let (Some(socket), Some(root), Some(main)) = (arg("--socket"), arg("--root"), arg("--main"))
    else {
        eprintln!("usage: dl3-keys --socket PATH --root DIR --main FILE [--output-dir DIR] [--keys N] [--at FRACTION] [--gap-ms MS] [--edit FILE] [--page INDEX [--line N]] [--where start|middle|end] [--kind letter|sentence|newline|split|preamble | --sentence] [--overlap | --interval-ms MS] [--tour N] [--attend MS] [--no-viewport | --visible N] [--includeonly NAME,...] [--external-tools auto|off]");
        std::process::exit(2);
    };
    let tour = arg("--tour").and_then(|v| v.parse::<usize>().ok());
    let keys: usize = arg("--keys")
        .and_then(|v| v.parse().ok())
        .unwrap_or(if tour.is_some() { 2 } else { 40 });
    let at: f64 = arg("--at").and_then(|v| v.parse().ok()).unwrap_or(0.5);
    let gap = Duration::from_millis(arg("--gap-ms").and_then(|v| v.parse().ok()).unwrap_or(0));
    let mut c = Client::connect(socket.as_ref()).unwrap_or_else(|e| {
        eprintln!("dl3-keys: {socket}: {e}");
        std::process::exit(1)
    });
    let mut held = Held {
        lines: HashMap::new(),
        spans: HashMap::new(),
        files: HashMap::new(),
        count: 0,
    };
    let mut id = 0;
    let req = |id: i64| {
        let mut r = CompileRequest::new(id, &root, &main);
        r.output_dir = arg("--output-dir");
        r.incremental = true;
        r.external_tools = arg("--external-tools");
        // `--includeonly a,b`: a chapter focus (`\includeonly{a,b}`).
        r.includeonly = arg("--includeonly").map(|v| v.split(',').map(str::to_string).collect());
        r
    };
    // Open: until nothing changes (`--open-once`: one compile, its first
    // `DONE`; the keys then come while the document has not converged: its
    // `.aux` passes and the tools' follow-up still to run).
    let once = a.iter().any(|x| x == "--open-once");
    let during = arg("--during-open-ms")
        .and_then(|v| v.parse::<u64>().ok())
        .map(Duration::from_millis);
    for _ in 0..5 {
        id += 1;
        let r = compile_as(
            &mut c,
            &mut held,
            &req(id),
            None,
            !once && during.is_none(),
            during,
        );
        println!(
            "{}",
            Json::Obj(vec![
                ("open".into(), Json::Int(id)),
                (
                    "first_page_ms".into(),
                    r.first_page.map(Json::Num).unwrap_or(Json::Null),
                ),
                ("done_ms".into(), Json::Num(r.done_ms)),
                ("host".into(), r.done.clone()),
            ])
        );
        if once || during.is_some() || r.done.str_field("mode") == Some("unchanged") {
            break;
        }
    }
    // `--delay-ms MS`: the keys start MS after the open (with
    // `--open-once`: while the tools' follow-up runs, as in the app)
    if let Some(ms) = arg("--delay-ms").and_then(|v| v.parse::<u64>().ok()) {
        std::thread::sleep(Duration::from_millis(ms));
    }
    if keys == 0 {
        let _ = std::io::stdout().flush();
        let _ = c.bye();
        return;
    }
    if let Some(n) = tour {
        let places = tour_places(&held, std::path::Path::new(&root), n);
        let attend = arg("--attend").and_then(|v| v.parse().ok());
        tour_run(
            &mut c,
            &mut held,
            id,
            &req,
            &places,
            keys,
            (gap, attend.map(Duration::from_millis)),
        );
        let _ = std::io::stdout().flush();
        let _ = c.bye();
        return;
    }
    // `--edit FILE`: type in another file of the project (a book's chapter
    // under `\input`), relative to the root; the main file by default.
    let efile = arg("--edit").unwrap_or_else(|| main.clone());
    // A prose line on one page, about `at` into the document.
    let path = std::path::Path::new(&root).join(&efile);
    let text = std::fs::read_to_string(&path).expect("read the main file");
    let lines: Vec<&str> = text.split('\n').collect();
    let want = match arg("--page").and_then(|v| v.parse::<u32>().ok()) {
        Some(p) => p,
        None => (held.count as f64 * at) as u32,
    }
    .min(held.count.saturating_sub(1) as u32);
    // The edited file is the one whose path, resolved against the root, is
    // `root/efile` (canonical paths). A name suffix is not enough: in a
    // project with the same tree twice (infdesc-x2's `x2/book/...` copy),
    // `book/a.tex` is a suffix of `x2/book/a.tex`, every line then seems to
    // be on two pages, and no line qualifies.
    let target = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    let edited: HashMap<u32, bool> = held
        .files
        .iter()
        .map(|(&i, p)| {
            let p = std::path::Path::new(p.strip_prefix("./").unwrap_or(p));
            let full = if p.is_absolute() {
                p.to_path_buf()
            } else {
                std::path::Path::new(&root).join(p)
            };
            (i, std::fs::canonicalize(&full).unwrap_or(full) == target)
        })
        .collect();
    let main_file = |f: u32| edited.get(&f).copied().unwrap_or(false);
    let on_pages = |line: u32| -> Vec<u32> {
        let mut v: Vec<u32> = held
            .lines
            .iter()
            .filter(|(_, ls)| ls.iter().any(|&(f, l)| l == line && main_file(f)))
            .map(|(i, _)| *i)
            .collect();
        v.sort();
        v
    };
    // `--line N --page P`: the line and the watched page are given (see the
    // module comment: a beamer frame's glyphs all carry its `\end{frame}`
    // line, so no prose line is found on a page).
    let given = arg("--line").map(|v| {
        let page = arg("--page").and_then(|p| p.parse::<u32>().ok());
        let (Ok(l), Some(p)) = (v.parse::<u32>(), page) else {
            eprintln!("dl3-keys: --line {v} wants a line number and --page INDEX");
            std::process::exit(2)
        };
        if !(1..=lines.len() as u32).contains(&l) {
            eprintln!("dl3-keys: --line {l}: {main} has {} lines", lines.len());
            std::process::exit(2)
        }
        if p >= held.count as u32 {
            eprintln!(
                "dl3-keys: --page {p}: the document has {} pages (0-based)",
                held.count
            );
            std::process::exit(2)
        }
        // A line whose glyphs the display list places must be on the
        // watched page; a beamer frame's prose line has none (its glyphs
        // carry the `\end{frame}` line), so any page passes there.
        let on = on_pages(l);
        if !on.is_empty() && !on.contains(&p) {
            eprintln!("dl3-keys: --line {l} is on pages {on:?}, not on --page {p}");
            std::process::exit(2)
        }
        (l, p)
    });
    // A preamble edit types after `\documentclass` and watches page 0: it
    // needs no prose line, and a book's main file (only `\include`s) has none.
    let preamble = arg("--kind").as_deref() == Some("preamble");
    let (line, page) = given.unwrap_or_else(|| {
        if preamble {
            return (1, 0);
        }
        (1..=lines.len() as u32)
            .filter(|&l| lines[l as usize - 1].split(' ').count() > 40)
            .filter_map(|l| {
                let p = on_pages(l);
                (p.len() == 1).then(|| (l, p[0]))
            })
            .min_by_key(|&(_, p)| p.abs_diff(want))
            .unwrap_or_else(|| {
                eprintln!("dl3-keys: no prose line on one page");
                std::process::exit(1)
            })
    });
    let offset: usize = lines[..line as usize - 1].iter().map(|l| l.len() + 1).sum();
    let this = lines[line as usize - 1];
    // Inside a plain word: the first after the start of the line (its
    // second word), after its middle, or the last one.
    let plain = |w: &str| w.len() >= 4 && w.bytes().all(|c| c.is_ascii_lowercase());
    let starts: Vec<usize> = std::iter::once(0)
        .chain(this.match_indices(' ').map(|(i, _)| i + 1))
        .filter(|&i| plain(this[i..].split(' ').next().unwrap_or("")))
        .collect();
    let found = match arg("--where").as_deref().unwrap_or("middle") {
        "start" => starts.iter().copied().find(|&i| i > 0),
        "end" => starts.last().copied(),
        _ => starts.iter().copied().find(|&i| i > this.len() / 2),
    };
    // (a preamble edit types in no word: only the other kinds need one)
    let pos = || {
        found.unwrap_or_else(|| {
            eprintln!(
                "dl3-keys: line {line} has no plain lowercase word (4+ letters) where \
                 --where asks; give --line a prose line"
            );
            std::process::exit(2)
        })
    };
    let kind = match (a.iter().any(|x| x == "--sentence"), arg("--kind")) {
        (true, Some(k)) if k != "sentence" => {
            eprintln!("dl3-keys: --sentence and --kind {k} conflict");
            std::process::exit(2)
        }
        (true, _) => "sentence".to_string(),
        (false, k) => k.unwrap_or_else(|| "letter".into()),
    };
    // The space after the plain word at `from` or a later one where
    // edits.py's newline/split apply: a space then a letter, outside inline
    // math, braces balanced in the line up to it.
    let space_after = |from: usize| -> usize {
        starts
            .iter()
            .copied()
            .filter(|&i| i >= from)
            .map(|i| i + this[i..].split(' ').next().unwrap_or("").len())
            .find(|&q| {
                let before = &this[..q];
                this.as_bytes().get(q) == Some(&b' ')
                    && this
                        .as_bytes()
                        .get(q + 1)
                        .is_some_and(|c| c.is_ascii_alphabetic())
                    && before.matches('$').count().is_multiple_of(2)
                    && before.matches('{').count() == before.matches('}').count()
            })
            .unwrap_or_else(|| {
                eprintln!("dl3-keys: no space for a {kind} edit in line {line}");
                std::process::exit(1)
            })
    };
    // What a keystroke changes (`old` at `at_byte` becomes `new`; the next
    // keystroke changes it back), and the watched page.
    let (at_byte, old, new, page): (u64, String, String, u32) = match kind.as_str() {
        "letter" => ((offset + pos() + 2) as u64, String::new(), "x".into(), page),
        "sentence" => (
            (offset + pos() + 2) as u64,
            String::new(),
            "lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor ".into(),
            page,
        ),
        "words" => (
            (offset + space_after(pos()) + 1) as u64,
            String::new(),
            WORDS.into(),
            page,
        ),
        "newline" => (
            (offset + space_after(pos())) as u64,
            " ".into(),
            "\n".into(),
            page,
        ),
        "split" => (
            (offset + space_after(pos())) as u64,
            " ".into(),
            "\n\n".into(),
            page,
        ),
        "preamble" => {
            let dc = text.find("\\documentclass").unwrap_or_else(|| {
                eprintln!("dl3-keys: no \\documentclass for a preamble edit");
                std::process::exit(1)
            });
            let eol = text[dc..]
                .find('\n')
                .map(|i| dc + i + 1)
                .unwrap_or(text.len());
            (
                eol as u64,
                String::new(),
                "\\newcommand\\flashtexTsevenProbe{}\n".into(),
                0,
            )
        }
        k => {
            eprintln!("dl3-keys: unknown --kind {k}");
            std::process::exit(2)
        }
    };
    // `--interval-ms` with `--kind letter`: two letters typed and deleted in
    // turn ("x", "xy", "y", none; `--keys` a multiple of 4), so that no
    // keystroke's text is the one of two keystrokes before. With a letter
    // typed and deleted, every other keystroke's text is the one before
    // the last; when the host drops the compile in between (its key came
    // with the next one), the next compile's edited page is the one the
    // client holds already, and the host sends nothing: the client shows
    // the right text, but the key reads as not painted by its own compile
    // (lane TYPING-50MS). A user's keys rarely undo each other so.
    let burst = a.iter().any(|x| x == "--burst");
    // `--stop-rejoined LOG` (with `--burst`): see `Rejoined`.
    let rejoined_log = arg("--stop-rejoined");
    let cycle4 = kind == "letter" && (burst || arg("--interval-ms").is_some());
    if cycle4 && !keys.is_multiple_of(4) {
        eprintln!("dl3-keys: --interval-ms and --burst with --kind letter type 4 keys a cycle: --keys {keys} is not a multiple of 4");
        std::process::exit(2)
    }
    let edit = |k: usize| {
        if cycle4 {
            // (x inserted, y after it, x deleted, y deleted)
            let (off, delete, insert) = match k % 4 {
                0 => (at_byte, 0, "x"),
                1 => (at_byte + 1, 0, "y"),
                _ => (at_byte, 1, ""),
            };
            return Edit {
                path: efile.clone(),
                offset: off,
                delete,
                insert: insert.into(),
            };
        }
        if kind == "words" {
            let i = k % WORDS.len();
            return Edit {
                path: efile.clone(),
                offset: at_byte + k as u64,
                delete: 0,
                insert: WORDS[i..=i].into(),
            };
        }
        let (from, to) = if k.is_multiple_of(2) {
            (&old, &new)
        } else {
            (&new, &old)
        };
        Edit {
            path: efile.clone(),
            offset: at_byte,
            delete: from.len() as u64,
            insert: to.clone(),
        }
    };
    eprintln!(
        "dl3-keys: {} pages; {kind} on line {line} (page {page}), byte {at_byte}",
        held.count
    );
    if let Some(ms) = arg("--attend").and_then(|v| v.parse::<u64>().ok()) {
        let offered = c.hello.get("capabilities").and_then(Json::as_array);
        if offered.is_some_and(|v| {
            v.iter()
                .any(|x| x.as_str() == Some(flashtex_display_list::ATTEND_CAPABILITY))
        }) {
            c.attend(page, Some((&efile, at_byte)))
                .expect("send ATTEND");
        } else {
            eprintln!("dl3-keys: --attend: this host does not take ATTEND");
        }
        std::thread::sleep(Duration::from_millis(ms));
    }
    let (mut firsts, mut targets, mut dones) = (vec![], vec![], vec![]);
    let overlap = a.iter().any(|x| x == "--overlap");
    if overlap && arg("--external-tools").as_deref() == Some("auto") {
        eprintln!("dl3-keys: --overlap with --external-tools auto is not supported");
        std::process::exit(2)
    }
    // `--no-viewport`: no `viewport` in the COMPILE (as the app sends it
    // while page 1 is on screen).
    let visible = arg("--visible").map_or(0, |v| {
        v.parse::<i64>().unwrap_or_else(|_| {
            eprintln!("dl3-keys: --visible {v} is not a number of pages");
            std::process::exit(2)
        })
    });
    let last = (held.count as i64 - 1).max(0);
    let viewport = (!a.iter().any(|x| x == "--no-viewport"))
        .then(|| (page as i64 + visible).clamp(0, last) as u32);
    let mut cancelled = 0;
    // (overlap) DONEs still to come for keystrokes already answered
    let mut owed: Vec<i64> = vec![];
    // `--interval-ms MS`: a typist on a clock, as the app's user: keystroke
    // k is sent at k * MS whatever the host is doing, and its latency is
    // the time to the watched page's first `PAGE` from its compile or a
    // later one (the app's measure: the first commit that shows it). A
    // keystroke whose compile is superseded before that page waits for
    // the next compile's.
    let interval = arg("--interval-ms").and_then(|v| v.parse::<u64>().ok());
    if let Some(ms) = interval.or(burst.then_some(0)) {
        let reqs: Vec<CompileRequest> = (0..keys)
            .map(|k| {
                let mut r = req(id + 1 + k as i64);
                r.viewport = viewport;
                r.edits = vec![edit(k)];
                r
            })
            .collect();
        let first_id = id + 1;
        let last_id = id + keys as i64;
        let mut sender = c.canceller().expect("a sending handle");
        let t_start = Instant::now();
        // (each keystroke's send time, and how late it went after its due
        // time: `sent_late_ms`)
        let sent: std::sync::Arc<std::sync::Mutex<Vec<(Instant, f64)>>> = Default::default();
        let sent2 = sent.clone();
        // (`--burst`: the keystroke before brought a page, or is done)
        let (go, came) = std::sync::mpsc::channel::<()>();
        let mut gone = first_id - 1;
        let done_id = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(0));
        let done_seen = done_id.clone();
        let mut rejoined = rejoined_log.clone().map(|p| Rejoined::open(&p));
        let typist = std::thread::spawn(move || {
            clock_thread();
            for (k, r) in reqs.iter().enumerate() {
                let due = if burst {
                    if k > 0 {
                        let _ = came.recv();
                    }
                    if let Some(r) = rejoined.as_mut() {
                        if k > REJOIN_FROM {
                            r.wait(|| {
                                done_seen.load(std::sync::atomic::Ordering::Acquire)
                                    >= first_id + k as i64 - 1
                            });
                        }
                        r.skip();
                    }
                    Instant::now()
                } else {
                    t_start + Duration::from_millis(ms * k as u64)
                };
                wait_until(due);
                let now = Instant::now();
                let late = now.saturating_duration_since(due).as_secs_f64() * 1e3;
                sent2.lock().unwrap().push((now, late));
                sender.compile(r).expect("send COMPILE");
            }
        });
        let (mut started, mut covered, mut lat) = (0i64, 0usize, vec![]);
        let (mut cancelled, mut done_last) = (0, false);
        let tools = arg("--external-tools").as_deref() == Some("auto");
        let mut settled_last = !tools;
        while !(done_last && settled_last) {
            let ev = c
                .next_event()
                .expect("read")
                .expect("host closed the connection");
            let now = Instant::now();
            let brought = match &ev {
                Event::Page(_) => started,
                Event::Done(d) => d.int_field("id").unwrap_or(0),
                _ => 0,
            };
            if brought > gone {
                gone = brought;
                let _ = go.send(());
            }
            match ev {
                Event::Started(j) => started = j.int_field("id").unwrap_or(0),
                // A compile can find its keystroke's page already on screen:
                // the run a newer keystroke had stopped typeset this very
                // text (a letter typed and deleted again) and the client
                // holds that page. The host says so in `PAGES`' `current`
                // instead of sending the page again; for the user it is
                // painted then (lane P4-TYPING-200WPM).
                Event::Pages(j)
                    if started >= first_id
                        && j.int_field("id") == Some(started)
                        && j.get("current").and_then(Json::as_array).is_some_and(|rs| {
                            rs.iter().any(|r| {
                                r.as_array().is_some_and(|a| {
                                    a.len() == 2
                                        && a[0].as_i64().is_some_and(|lo| lo <= page as i64)
                                        && a[1].as_i64().is_some_and(|hi| page as i64 <= hi)
                                })
                            })
                        }) =>
                {
                    let upto = (started - first_id + 1) as usize;
                    let s = sent.lock().unwrap();
                    while covered < upto.min(s.len()) {
                        let l = (now - s[covered].0).as_secs_f64() * 1e3;
                        println!(
                            "{}",
                            Json::Obj(vec![
                                ("key".into(), Json::Int(covered as i64)),
                                ("edited_page_ms".into(), Json::Num(l)),
                                ("by".into(), Json::Int(started)),
                                ("sent_late_ms".into(), Json::Num(s[covered].1)),
                                ("current".into(), Json::Bool(true)),
                            ])
                        );
                        lat.push(l);
                        covered += 1;
                    }
                }
                Event::Page(p) if p.index == page && started >= first_id => {
                    let upto = (started - first_id + 1) as usize;
                    let s = sent.lock().unwrap();
                    while covered < upto.min(s.len()) {
                        let l = (now - s[covered].0).as_secs_f64() * 1e3;
                        println!(
                            "{}",
                            Json::Obj(vec![
                                ("key".into(), Json::Int(covered as i64)),
                                ("edited_page_ms".into(), Json::Num(l)),
                                ("by".into(), Json::Int(started)),
                                ("sent_late_ms".into(), Json::Num(s[covered].1)),
                            ])
                        );
                        lat.push(l);
                        covered += 1;
                    }
                }
                Event::Done(d) => {
                    done_id.fetch_max(
                        d.int_field("id").unwrap_or(0),
                        std::sync::atomic::Ordering::Release,
                    );
                    println!("{}", Json::Obj(vec![("done".into(), d.clone())]));
                    if d.str_field("status") == Some("cancelled") {
                        cancelled += 1;
                    }
                    done_last |= d.int_field("id") == Some(last_id);
                }
                Event::Tool(j)
                    if j.int_field("id") == Some(last_id)
                        && j.str_field("event") == Some("settled") =>
                {
                    settled_last = true;
                }
                Event::Error(e) => {
                    eprintln!("dl3-keys: host error: {e}");
                    std::process::exit(1)
                }
                _ => {}
            }
        }
        typist.join().expect("the typist");
        let unpainted = keys - covered;
        let mut late: Vec<f64> = sent.lock().unwrap().iter().map(|x| x.1).collect();
        let sum = |v: &mut Vec<f64>| {
            Json::Obj(vec![
                ("n".into(), Json::Int(v.len() as i64)),
                ("p50".into(), Json::Num(pct(v, 0.5))),
                ("p95".into(), Json::Num(pct(v, 0.95))),
                ("max".into(), Json::Num(pct(v, 1.0))),
            ])
        };
        println!(
            "{}",
            Json::Obj(vec![
                ("summary".into(), s(main.as_str())),
                ("kind".into(), s(kind.as_str())),
                ("interval_ms".into(), Json::Int(ms as i64)),
                ("pages".into(), Json::Int(held.count as i64)),
                ("edited_page".into(), Json::Int(page as i64)),
                ("edited_page_ms".into(), sum(&mut lat)),
                ("unpainted".into(), Json::Int(unpainted as i64)),
                ("cancelled".into(), Json::Int(cancelled)),
                ("sent_late_ms".into(), sum(&mut late)),
            ])
        );
        let _ = std::io::stdout().flush();
        let _ = c.bye();
        return;
    }
    for k in 0..keys {
        if overlap {
            id += 1;
            let mut r = req(id);
            r.viewport = viewport;
            r.edits = vec![edit(k)];
            let t0 = Instant::now();
            c.compile(&r).expect("send COMPILE");
            owed.push(id);
            let (mut mine, mut first, mut target) = (false, None, None);
            loop {
                let ev = c
                    .next_event()
                    .expect("read")
                    .expect("host closed the connection");
                let ms = t0.elapsed().as_secs_f64() * 1e3;
                match ev {
                    Event::Started(j) => {
                        mine = j.int_field("id") == Some(id);
                        if mine && j.get("keep").and_then(Json::as_bool) != Some(true) {
                            held.lines.clear();
                        }
                    }
                    Event::Page(p) => {
                        if mine {
                            first.get_or_insert(ms);
                            if p.index == page {
                                target = Some(ms);
                                break;
                            }
                        }
                    }
                    Event::Done(d) => {
                        let did = d.int_field("id").unwrap_or(-1);
                        println!("{}", Json::Obj(vec![("done".into(), d.clone())]));
                        owed.retain(|&x| x != did);
                        if d.str_field("status") == Some("cancelled") {
                            cancelled += 1;
                        }
                        if did == id {
                            dones.push(ms);
                            break;
                        }
                    }
                    Event::Error(e) => {
                        eprintln!("dl3-keys: host error: {e}");
                        std::process::exit(1)
                    }
                    _ => {}
                }
            }
            let n = |v: Option<f64>| v.map(Json::Num).unwrap_or(Json::Null);
            println!(
                "{}",
                Json::Obj(vec![
                    ("key".into(), Json::Int(k as i64)),
                    ("first_page_ms".into(), n(first)),
                    ("edited_page_ms".into(), n(target)),
                ])
            );
            if let Some(v) = first {
                firsts.push(v);
            }
            if let Some(v) = target {
                targets.push(v);
            }
            std::thread::sleep(gap);
            continue;
        }
        id += 1;
        let mut r = req(id);
        r.viewport = viewport;
        r.edits = vec![edit(k)];
        let res = compile(&mut c, &mut held, &r, Some(page));
        let n = |v: Option<f64>| v.map(Json::Num).unwrap_or(Json::Null);
        println!(
            "{}",
            Json::Obj(vec![
                ("key".into(), Json::Int(k as i64)),
                ("first_page_ms".into(), n(res.first_page)),
                ("edited_page_ms".into(), n(res.target_page)),
                ("done_ms".into(), Json::Num(res.done_ms)),
                (
                    "first_index".into(),
                    res.first_index
                        .map(|i| Json::Int(i as i64))
                        .unwrap_or(Json::Null)
                ),
                ("edited_page".into(), Json::Int(page as i64)),
                ("kind".into(), s(kind.as_str())),
                ("later_pages".into(), Json::Int(res.later_pages as i64)),
                ("stale_marked".into(), Json::Bool(res.stale_marked)),
                (
                    "complete".into(),
                    res.complete.map(Json::Bool).unwrap_or(Json::Null)
                ),
                ("host".into(), res.done.clone()),
            ])
        );
        if let Some(v) = res.first_page {
            firsts.push(v);
        }
        if let Some(v) = res.target_page {
            targets.push(v);
        }
        dones.push(res.done_ms);
        std::thread::sleep(gap);
    }
    let sum = |v: &mut Vec<f64>| {
        Json::Obj(vec![
            ("n".into(), Json::Int(v.len() as i64)),
            ("p50".into(), Json::Num(pct(v, 0.5))),
            ("p95".into(), Json::Num(pct(v, 0.95))),
            ("max".into(), Json::Num(pct(v, 1.0))),
        ])
    };
    println!(
        "{}",
        Json::Obj(vec![
            ("summary".into(), s(main.as_str())),
            ("kind".into(), s(kind.as_str())),
            ("pages".into(), Json::Int(held.count as i64)),
            ("edited_page".into(), Json::Int(page as i64)),
            ("first_page_ms".into(), sum(&mut firsts)),
            ("edited_page_ms".into(), sum(&mut targets)),
            ("done_ms".into(), sum(&mut dones)),
        ])
    );
    if overlap {
        // the last keystroke's DONE, and any other still owed
        while !owed.is_empty() {
            if let Some(Event::Done(d)) = c.next_event().expect("read") {
                let did = d.int_field("id").unwrap_or(-1);
                owed.retain(|&x| x != did);
                if d.str_field("status") == Some("cancelled") {
                    cancelled += 1;
                }
            }
        }
        println!(
            "{}",
            Json::Obj(vec![("cancelled".into(), Json::Int(cancelled))])
        );
    }
    let _ = std::io::stdout().flush();
    let _ = c.bye();
}

/// A place of `--tour`: a letter goes in at byte `at` of `file` (relative to
/// the root), on `line`, whose glyphs are on `page` only.
struct Place {
    file: String,
    line: u32,
    at: u64,
    page: u32,
}

/// `n` pages spread over the document, each with the prose line nearest its
/// middle, in an order that jumps about.
fn tour_places(held: &Held, root: &std::path::Path, n: usize) -> Vec<Place> {
    // every line's pages, for the lines of files under the root
    let mut pages: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
    for (&page, lines) in &held.lines {
        for &fl in lines {
            let v = pages.entry(fl).or_default();
            if !v.contains(&page) {
                v.push(page);
            }
        }
    }
    let real = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let texts: HashMap<u32, (String, String)> = held
        .files
        .iter()
        .filter_map(|(&i, p)| {
            let full = std::fs::canonicalize(root.join(p.strip_prefix("./").unwrap_or(p))).ok()?;
            let rel = full.strip_prefix(&real).ok()?.to_str()?.to_string();
            // (the sources only, not what the run writes and reads back)
            rel.ends_with(".tex")
                .then(|| Some((i, (rel, std::fs::read_to_string(&full).ok()?))))?
        })
        .collect();
    let on_page = |page: u32| -> Option<Place> {
        let mut found: Vec<Place> = pages
            .iter()
            .filter(|(_, v)| **v == [page])
            .filter_map(|(&(f, line), _)| {
                let (file, text) = texts.get(&f)?;
                let before: usize = text
                    .split('\n')
                    .take(line as usize - 1)
                    .map(|l| l.len() + 1)
                    .sum();
                let this = text.split('\n').nth(line as usize - 1)?;
                // (prose: no command takes the word as its argument)
                if this.split(' ').count() < 12 || this.trim_start().starts_with('\\') {
                    return None;
                }
                let word = this.match_indices(' ').map(|(i, _)| i + 1).find(|&i| {
                    let w = this[i..].split(' ').next().unwrap_or("");
                    i > this.len() / 3
                        && w.len() >= 4
                        && w.bytes().all(|b| b.is_ascii_lowercase())
                        && this[..i].matches('$').count().is_multiple_of(2)
                        && this[..i].matches('{').count() == this[..i].matches('}').count()
                })?;
                Some(Place {
                    file: file.clone(),
                    line,
                    at: (before + word + 2) as u64,
                    page,
                })
            })
            .collect();
        found.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
        let mid = found.len() / 2;
        (!found.is_empty()).then(|| found.swap_remove(mid))
    };
    let count = held.count;
    let mut places: Vec<Place> = vec![];
    for k in 0..n {
        let (lo, hi) = (count * k / n, count * (k + 1) / n);
        let mid = (lo + hi) / 2;
        let mut near: Vec<usize> = (lo..hi).collect();
        near.sort_by_key(|p| p.abs_diff(mid));
        places.extend(near.into_iter().find_map(|p| on_page(p as u32)));
    }
    // (a stride near the golden section, coprime to the count)
    let m = places.len();
    let gcd = |mut a: usize, mut b: usize| {
        while b > 0 {
            (a, b) = (b, a % b);
        }
        a
    };
    let stride = (m * 618 / 1000..m).find(|&s| gcd(s.max(1), m) == 1);
    let mut by: Vec<Option<Place>> = places.into_iter().map(Some).collect();
    (0..m)
        .filter_map(|i| by[i * stride.unwrap_or(1).max(1) % m].take())
        .collect()
}

/// `--tour`: at each place wait `gap`, say the caret is there and wait
/// `attend` (where given), then `keys` keystrokes.
fn tour_run(
    c: &mut Client,
    held: &mut Held,
    mut id: i64,
    req: &dyn Fn(i64) -> CompileRequest,
    places: &[Place],
    keys: usize,
    (gap, attend): (Duration, Option<Duration>),
) {
    let mut by_key: Vec<Vec<f64>> = vec![vec![]; keys];
    for (i, p) in places.iter().enumerate() {
        std::thread::sleep(gap);
        if let Some(before) = attend {
            c.attend(p.page, Some((&p.file, p.at)))
                .expect("send ATTEND");
            std::thread::sleep(before);
        }
        for (k, painted) in by_key.iter_mut().enumerate() {
            id += 1;
            let mut r = req(id);
            r.viewport = Some(p.page);
            let typed = k.is_multiple_of(2);
            r.edits = vec![Edit {
                path: p.file.clone(),
                offset: p.at,
                delete: u64::from(!typed),
                insert: if typed { "x".into() } else { String::new() },
            }];
            let res = compile(c, held, &r, Some(p.page));
            let n = |v: Option<f64>| v.map(Json::Num).unwrap_or(Json::Null);
            painted.extend(res.target_page);
            println!(
                "{}",
                Json::Obj(vec![
                    ("place".into(), Json::Int(i as i64)),
                    ("key".into(), Json::Int(k as i64)),
                    ("file".into(), s(p.file.as_str())),
                    ("line".into(), Json::Int(p.line as i64)),
                    ("edited_page".into(), Json::Int(p.page as i64)),
                    ("first_page_ms".into(), n(res.first_page)),
                    ("edited_page_ms".into(), n(res.target_page)),
                    ("done_ms".into(), Json::Num(res.done_ms)),
                    ("host".into(), res.done),
                ])
            );
        }
    }
    for (k, v) in by_key.iter_mut().enumerate() {
        println!(
            "{}",
            Json::Obj(vec![
                ("places".into(), Json::Int(places.len() as i64)),
                ("key".into(), Json::Int(k as i64)),
                ("n".into(), Json::Int(v.len() as i64)),
                ("p50".into(), Json::Num(pct(v, 0.5))),
                ("p95".into(), Json::Num(pct(v, 0.95))),
                ("max".into(), Json::Num(pct(v, 1.0))),
            ])
        );
    }
}

/// `--interval-ms`'s typist keeps its clock (lane BEAMER, 2026-11-01). A
/// thread sleeping in a process macOS runs in the background band
/// (`PRIO_DARWIN_BG`) has its timers coalesced: on the hosted M1 the typist
/// woke 100 ms and more late and sent two to four keystrokes at once, and
/// each burst counted every key but its last as not painted by its own
/// compile (18 of the 18-20 such keys of each typing@50ms beamer row). This
/// takes the thread out of the background band and to the user-interactive
/// QoS, as the app's key events are; `wait_until` spins the last stretch.
fn clock_thread() {
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn setpriority(which: i32, who: u32, prio: i32) -> i32;
            fn pthread_set_qos_class_self_np(qos: u32, relpri: i32) -> i32;
        }
        const PRIO_DARWIN_THREAD: i32 = 3;
        const PRIO_DARWIN_PROCESS: i32 = 4;
        const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;
        // SAFETY: plain system calls on this thread and process, no pointers.
        unsafe {
            setpriority(PRIO_DARWIN_PROCESS, 0, 0);
            setpriority(PRIO_DARWIN_THREAD, 0, 0);
            pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
        }
    }
}

/// What `--kind words` types (one byte a letter).
const WORDS: &str =
    "we note that this also holds for every other case in the same way because the sum is finite ";

/// `--stop-rejoined`: the keystrokes up to this one come as `--burst` sends
/// them, so that no compile at the place has finished before the first is
/// stopped after it rejoined.
const REJOIN_FROM: usize = 3;

/// The host's trace, read as it grows, for the line it prints when a compile
/// has rejoined the old run and only its end is left.
struct Rejoined(std::fs::File);

impl Rejoined {
    fn open(path: &str) -> Self {
        let f = std::fs::File::open(path).unwrap_or_else(|e| {
            eprintln!("dl3-keys: --stop-rejoined {path}: {e}");
            std::process::exit(2)
        });
        let mut r = Rejoined(f);
        r.skip();
        r
    }

    /// Forget what is written so far.
    fn skip(&mut self) {
        let _ = std::io::Seek::seek(&mut self.0, std::io::SeekFrom::End(0));
    }

    /// Until the line comes, or `done`.
    fn wait(&mut self, done: impl Fn() -> bool) {
        let mut seen = Vec::new();
        loop {
            let last = done(); // (then what is written is all there is)
            let _ = std::io::Read::read_to_end(&mut self.0, &mut seen);
            if last || String::from_utf8_lossy(&seen).contains("[incr] the end re-runs from") {
                return;
            }
            std::thread::sleep(Duration::from_micros(300));
        }
    }
}

/// Sleep until `due`, spinning the last 2 ms (a timer's leeway alone made
/// keystrokes late).
fn wait_until(due: Instant) {
    const SPIN: Duration = Duration::from_millis(2);
    if let Some(d) = due.checked_duration_since(Instant::now()) {
        if d > SPIN {
            std::thread::sleep(d - SPIN);
        }
    }
    while Instant::now() < due {
        std::hint::spin_loop();
    }
}
