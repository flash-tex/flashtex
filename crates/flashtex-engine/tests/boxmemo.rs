//! BOX-MEMO (docs/design/engine-v2/BOX-MEMO.md, src/boxmemo.rs): a
//! registered macro call that typesets only what it throws away is recorded
//! and replayed while its key holds. These tests run INITEX on small files
//! with `FLASHTEX_BOXMEMO_NAMES` naming the macro, and check that
//!
//! * the log is byte-identical with BOX-MEMO off, on, and in the
//!   both-paths verification mode, and the verifier finds no difference;
//! * calls with an equal key are replayed;
//! * the key falls back exactly when it must: a parameter, a register, a
//!   macro it reads, a name it looked up and did not find, a font
//!   parameter, an argument;
//! * a call outside the model (output, a box it did not make, the outer
//!   list) is never replayed.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn scratch(tag: &str) -> PathBuf {
    let d = common::fresh_dir(&format!("flashtex-bm-{tag}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

thread_local! {
    /// More of the environment for this test's engines (each test runs on a
    /// thread of its own).
    static ENV: std::cell::RefCell<Vec<(&'static str, &'static str)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

struct Run {
    log: String,
    stats: String,
    /// The PDF, when the test made one.
    pdf: Option<Vec<u8>>,
    /// Standard error.
    err: String,
    /// The exit status.
    code: Option<i32>,
}

/// Run `\input t` in INITEX with BOX-MEMO in `mode`, offering the macros
/// `names` and the environments `spans` (§19).
fn run_spans(dir: &Path, mode: &str, names: &str, spans: &str) -> Run {
    let pool = Path::new(env!("CARGO_MANIFEST_DIR")).join("pdftex.pool");
    let stats = dir.join(format!("stats-{mode}.txt"));
    let _ = std::fs::remove_file(&stats);
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-initex"))
        .args(["-ini", "-etex", "\\input t"])
        .current_dir(dir)
        .env("FLASHTEX_POOL", pool)
        .env("FLASHTEX_RESOLVER", "cwd")
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_BOXMEMO", mode)
        .env("FLASHTEX_BOXMEMO_NAMES", names)
        .env("FLASHTEX_BOXMEMO_SPANS", spans)
        .env("FLASHTEX_BOXMEMO_STATS", &stats)
        .env("FLASHTEX_BOXMEMO_VERIFY_FAIL", "1")
        .envs(ENV.with(|e| e.borrow().clone()))
        .stdin(Stdio::null())
        .output()
        .expect("run flashtex-initex");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("boxmemo verify"), "{err}");
    let pdf = std::fs::read(dir.join("t.pdf")).ok();
    let _ = std::fs::remove_file(dir.join("t.pdf"));
    Run {
        log: std::fs::read_to_string(dir.join("t.log")).unwrap(),
        stats: std::fs::read_to_string(&stats).unwrap_or_default(),
        pdf,
        err: err.into_owned(),
        code: out.status.code(),
    }
}

fn stat(stats: &str, key: &str) -> u64 {
    stats
        .lines()
        .find_map(|l| {
            let l = l.trim().trim_end_matches(',');
            let (k, v) = l.split_once(':')?;
            (k.trim().trim_matches('"') == key).then(|| v.trim().parse().ok())?
        })
        .unwrap_or(0)
}

/// Run `src` off, on and verify; the logs must agree and the verifier find
/// nothing. Returns the "on" statistics.
fn check(tag: &str, src: &str) -> String {
    check_files(tag, &[("t.tex", src)], "")
}

/// [`check`] with more files beside `t.tex`, offering `spans`; the files
/// are written afresh before each run (a run may rewrite one).
fn check_files(tag: &str, files: &[(&str, &str)], spans: &str) -> String {
    check_in(&scratch(tag), tag, files, spans).0
}

/// [`check_files`] in the directory `d`, which may hold other files;
/// returns the "on" statistics and the log.
fn check_in(d: &Path, tag: &str, files: &[(&str, &str)], spans: &str) -> (String, String) {
    let write = || {
        for (n, src) in files {
            std::fs::write(d.join(n), src).unwrap();
        }
    };
    write();
    let off = run_spans(d, "off", "measure", spans);
    write();
    let on = run_spans(d, "on", "measure", spans);
    write();
    let verify = run_spans(d, "verify", "measure", spans);
    assert_eq!(off.log, on.log, "{tag}: log with BOX-MEMO on differs");
    assert!(off.pdf == on.pdf, "{tag}: PDF with BOX-MEMO on differs");
    assert!(
        off.pdf == verify.pdf,
        "{tag}: PDF in verification mode differs"
    );
    assert_eq!(
        off.log, verify.log,
        "{tag}: log in verification mode differs"
    );
    assert_eq!(
        stat(&verify.stats, "verify_differences"),
        0,
        "{tag}: {}",
        verify.stats
    );
    // the comparisons leave no checkpoint behind (#2141)
    assert_eq!(
        stat(&verify.stats, "checkpoints_at_end"),
        0,
        "{tag}: {}",
        verify.stats
    );
    // every admitted call is also compared on the whole engine state
    assert_eq!(
        stat(&verify.stats, "full_verified"),
        stat(&verify.stats, "verified"),
        "{tag}: {}",
        verify.stats
    );
    assert_eq!(
        stat(&verify.stats, "full_differences"),
        0,
        "{tag}: {}",
        verify.stats
    );
    assert_eq!(
        stat(&verify.stats, "verified"),
        stat(&on.stats, "hits") - stat(&on.stats, "nested_hits"),
        "{tag}: {}\n{}",
        verify.stats,
        on.stats
    );
    (on.stats, off.log)
}

/// [`check`] with `files` (name, bytes) next to `t.tex`.
fn check_with(tag: &str, src: &str, files: &[(&str, Vec<u8>)]) -> String {
    check_log(tag, src, files).0
}

/// [`check_with`], returning the "on" statistics and the log.
fn check_log(tag: &str, src: &str, files: &[(&str, Vec<u8>)]) -> (String, String) {
    let d = scratch(tag);
    for (n, b) in files {
        std::fs::write(d.join(n), b).unwrap();
    }
    check_in(&d, tag, &[("t.tex", src)], "")
}

/// `\measure{W}` measures what a frame adds around a rule of width W, in a
/// box it throws away (framed.sty's `\fb@sizeofframe` in miniature), and
/// keeps two global dimensions; on the way it makes local and global
/// assignments of every kind the log replays.
const PRELUDE: &str = "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
    \\countdef\\n=1 \\dimendef\\w=2 \\dimendef\\h=3 \\skipdef\\s=4 \\toksdef\\t=5\n\
    \\def\\pad{3pt}\\def\\frame#1{\\hbox{\\vrule width 1pt\\kern\\pad\\vbox{\\hrule\\kern\\pad#1\\kern\\pad\\hrule}\\kern\\pad\\vrule width 1pt}}\n\
    \\def\\measure#1{\\begingroup\\setbox0\\vbox{\\frame{\\hbox{\\vrule width #1 height 4pt depth 1pt}}}%\n\
    \\global\\w=\\wd0 \\global\\h=\\ht0 \\global\\advance\\n by 1 \\global\\s=1pt plus 2pt\n\
    \\def\\inner{x}\\xdef\\last{\\the\\w/\\the\\h}\\global\\let\\copy\\last\\global\\t{\\inner}\n\
    \\ifcsname absent\\endcsname\\global\\advance\\n by 100 \\fi\\endgroup}\n\
    \\def\\show{\\message{[\\the\\w|\\the\\h|\\the\\n|\\the\\s|\\meaning\\last|\\meaning\\copy|\\the\\t|\\the\\badness]}}\n";

#[test]
fn replays_and_matches() {
    let s = check(
        "basic",
        &[
            PRELUDE,
            "\\n=0 \\measure{5pt}\\show\\n=0 \\measure{5pt}\\show\\n=0 \\measure{5pt}\\show\
             \\n=0 \\measure{5pt}\\show\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn the_key_falls_back() {
    // a different argument, a register it reads changed (\n), a macro it
    // reads redefined (\pad), a parameter changed (\baselineskip... here
    // \boxmaxdepth), a name it looked up defined: each is a miss, and the
    // logs still agree
    let s = check(
        "fallback",
        &[
            PRELUDE,
            "\\n=0 \\measure{5pt}\\show\\n=0 \\measure{6pt}\\show\
             \\n=7 \\measure{5pt}\\show\\n=0 \\def\\pad{4pt}\\measure{5pt}\\show\
             \\n=0 \\boxmaxdepth=0pt \\measure{5pt}\\show\
             \\n=0 \\def\\absent{}\\measure{5pt}\\show\
             \\n=0 \\measure{5pt}\\show\\n=0 \\measure{5pt}\\show\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 1, "{s}");
}

#[test]
fn a_replay_keeps_the_normal_paths_capacity_errors() {
    // (lane AUDIT-GROUPS, #2265) a replay pushes none of TeX's stacks, and
    // the key holds no stack position: a call recorded with room to spare
    // was replayed where its normal path stops with `TeX capacity
    // exceeded` -- here six groups 250 levels deep (grouping levels=255),
    // and four macro levels 9993 deep (input stack size=10000). On main the
    // replay went on (`[survived 250]`). The parameter and save stacks
    // follow
    let s = check(
        "capacity-levels",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure{\\begingroup\\begingroup\\begingroup\\begingroup\\begingroup\\begingroup\
         \\setbox0\\hbox{\\vrule width 2pt}\\global\\dimen1=\\wd0 \\endgroup\\endgroup\\endgroup\\endgroup\\endgroup\\endgroup}\n\
         \\measure\\measure\\measure\n\
         \\def\\nest{\\begingroup\\ifnum\\currentgrouplevel<250 \\expandafter\\nest\\fi}\n\
         \\nest\\measure\\message{[survived \\the\\currentgrouplevel]}\\end\n",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
    // (the offer 250 levels deep is a miss of its own kind)
    assert_eq!(stat(&s, "Room"), 1, "{s}");
    let s = check(
        "capacity-input",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\ia{\\ib\\relax}\\def\\ib{\\ic\\relax}\\def\\ic{\\id\\relax}\\def\\id{\\ie\\relax}\n\
         \\def\\ie{\\if\\relax\\relax\\global\\dimen1=2pt\\fi\\relax}\n\
         \\def\\measure{\\begingroup\\ia\\endgroup}\n\
         \\measure\\measure\\measure\n\
         \\def\\r{\\ifnum\\count1<9993 \\advance\\count1 1 \\expandafter\\r\\else\\count1=0 \\expandafter\\measure\\fi\\relax}\n\
         \\r\\message{[survived]}\\end\n",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
    assert_eq!(stat(&s, "Room"), 1, "{s}");
    // the parameter stack (parameter stack size=20000): `\ia`'s nine
    // arguments, under 2222 calls of `\r` that each hold nine
    let s = check(
        "capacity-param",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\ia#1#2#3#4#5#6#7#8#9{\\global\\dimen1=2pt\\relax}\n\
         \\def\\measure{\\begingroup\\ia123456789\\endgroup}\n\
         \\measure\\measure\\measure\n\
         \\def\\r#1#2#3#4#5#6#7#8#9{\\ifnum\\count1<2221 \\advance\\count1 1 \\expandafter\\rr\\else\\count1=0 \\expandafter\\measure\\fi\\relax}\n\
         \\def\\rr{\\r123456789}\n\
         \\rr\\message{[survived]}\\end\n",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
    assert_eq!(stat(&s, "Room"), 1, "{s}");
    // the save stack (save size=200000): the call saves 510 registers in
    // its group, 195 groups deep that each saved as many (1024 words a
    // group, which leaves 313). Each group sets them to 1 and back to 0:
    // e-TeX saves nothing for a value assigned again, and the registers
    // must be what they were where the call was recorded (its key)
    let s = check(
        "capacity-save",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\setall{\\ifnum\\count255<255 \\count\\count255=1 \\dimen\\count255=1sp \\advance\\count255 1 \\expandafter\\setall\\fi}\n\
         \\def\\zeroall{\\ifnum\\count255<255 \\count\\count255=0 \\dimen\\count255=0sp \\advance\\count255 1 \\expandafter\\zeroall\\fi}\n\
         \\def\\measure{\\begingroup\\count255=0 \\setall\\setbox0\\hbox{\\vrule width 2pt}\\global\\dimen255=\\wd0 \\endgroup}\n\
         \\measure\\measure\\measure\n\
         \\def\\nest{\\begingroup\\count255=0 \\setall\\count255=0 \\zeroall\\count255=0 \\ifnum\\currentgrouplevel<195 \\expandafter\\nest\\fi}\n\
         \\nest\\measure\\message{[survived \\the\\currentgrouplevel]}\\end\n",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
    assert_eq!(stat(&s, "Room"), 1, "{s}");
}

#[test]
fn a_call_whose_inner_groups_save_much_replays() {
    // (§19.14) a local assignment may save two more words on another path
    // than on the recorded one, but only while its group is open: the
    // group's `unsave` pops them on either path. Counted all at once, the
    // call's 200 inner groups of 766 local assignments each (153,401 in
    // all, two words each: more than the save stack holds) were a `Room`
    // miss at every offer, and the call was recorded again each time, as
    // pgfplots' and TikZ's pictures were
    let s = check(
        "save-inner-groups",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\setall{\\ifnum\\count255<255 \\count\\count255=1 \\dimen\\count255=1sp \\advance\\count255 1 \\expandafter\\setall\\fi}\n\
         \\def\\inner{\\begingroup\\count255=0 \\setall\\endgroup}\n\
         \\def\\many{\\ifnum\\count254<200 \\advance\\count254 1 \\inner\\expandafter\\many\\fi}\n\
         \\def\\measure{\\begingroup\\count254=0 \\many\\setbox0\\hbox{\\vrule width 2pt}\\global\\dimen255=\\wd0 \\endgroup}\n\
         \\measure\\measure\\measure\\message{[\\the\\dimen255]}\\end\n",
    );
    assert_eq!(stat(&s, "Room"), 0, "{s}");
    assert!(stat(&s, "hits") >= 2, "{s}");
}

/// `n` control sequence names, `\qaaa` on.
fn names(n: usize) -> Vec<String> {
    (0..n)
        .map(|i| {
            let l = |d: usize| (b'a' + ((i / d) % 26) as u8) as char;
            format!("\\q{}{}{}", l(676), l(26), l(1))
        })
        .collect()
}

#[test]
fn a_replay_keeps_the_save_stacks_overflow_of_nested_groups() {
    // (§19.14) the words another path may save beyond the recorded one add
    // up over every group open at once, not only the innermost: the call
    // `\let`s 2000 names in its group and 2000 more in a group inside it.
    // Recorded where each `\let` assigns the meaning the name has (e-TeX's
    // "reassigning": no word saved; the key holds the names only as
    // tokens), it is offered 189 groups and 193,536 words deep in the save
    // stack (1,024 a group, as in `a_replay_keeps_the_normal_paths_capacity_errors`)
    // after the names were given another meaning. The normal path then
    // saves two words for each, 8,004 in all, and stops with `TeX capacity
    // exceeded` (save size=200000); the 4,004 of its inner group alone
    // fit. A replay admitted by that count went on (`[survived ..]`)
    let n = names(4000);
    let lets = |v: &[String]| -> String { v.iter().map(|c| format!("\\let{c}\\relax")).collect() };
    let glet: String = n.iter().map(|c| format!("\\global\\let{c}\\par")).collect();
    let src = format!(
        "\\catcode`\\{{=1 \\catcode`\\}}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\setall{{\\ifnum\\count255<255 \\count\\count255=1 \\dimen\\count255=1sp \\advance\\count255 1 \\expandafter\\setall\\fi}}\n\
         \\def\\zeroall{{\\ifnum\\count255<255 \\count\\count255=0 \\dimen\\count255=0sp \\advance\\count255 1 \\expandafter\\zeroall\\fi}}\n\
         \\def\\measure{{\\begingroup{a}\\begingroup{b}\\global\\dimen1=2pt\\endgroup\\endgroup}}\n\
         {r}\\measure\\measure\\measure\n{glet}\n\
         \\def\\nest{{\\begingroup\\count255=0 \\setall\\count255=0 \\zeroall\\count255=0 \\ifnum\\currentgrouplevel<189 \\expandafter\\nest\\fi}}\n\
         \\nest\\measure\\message{{[survived \\the\\currentgrouplevel]}}\\end\n",
        a = lets(&n[..2000]),
        b = lets(&n[2000..]),
        r = n
            .iter()
            .map(|c| format!("\\let{c}\\relax"))
            .collect::<String>(),
    );
    let s = check("save-nested-groups", &src);
    assert_eq!(stat(&s, "hits"), 2, "{s}");
    assert_eq!(stat(&s, "Room"), 1, "{s}");
}

#[test]
fn outside_the_model_never_replays() {
    // output, the contents of a box register it did not make (`\\copy`),
    // and the main vertical list: recorded calls are abandoned, so nothing
    // replays
    let s = check(
        "impure",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\setbox9\\hbox{\\vrule width 2pt}\n\
         \\def\\measure#1{\\begingroup\\message{#1}\\endgroup}\n\
         \\measure{a}\\measure{a}\\measure{a}\n\
         \\def\\measure#1{\\begingroup\\setbox0\\copy9 \\global\\dimen1=\\wd0 \\endgroup}\n\
         \\measure{a}\\measure{a}\\measure{a}\n\
         \\def\\measure#1{\\kern#1}\n\
         \\measure{1pt}\\measure{1pt}\\measure{1pt}\\showlists\\end\n",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

#[test]
fn lastbox_in_a_box_context_never_takes_the_outer_list() {
    // (lane AUDIT-MATH) `\\setbox3\\lastbox` reaches `begin_box` through
    // `scan_box`, not as a command of its own: it took the box the call
    // was offered after off the outer list, and `\\endgroup` freed it
    // (`link` of the recorded tail, read at the end, was a freed node's)
    let s = check(
        "lastbox-outer",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0\n\
         \\def\\measure{\\begingroup\\setbox3\\lastbox\\global\\dimen1=\\wd3 \\endgroup}\n\
         \\def\\one#1{\\setbox1#1{\\hbox{\\vrule width 1pt}\\relax\\measure}\\showbox1 }\n\
         \\one\\hbox\\one\\hbox\\one\\hbox\\one\\vbox\\one\\vbox\\one\\vbox\\end\n",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

#[test]
fn void_box_reads_are_part_of_the_key() {
    let s = check(
        "void",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure#1{\\begingroup\\setbox0\\copy9 \\global\\dimen1=\\wd0 \\endgroup}\n\
         \\measure{a}\\measure{a}\\measure{a}\\message{[\\the\\dimen1]}\n\
         \\setbox9\\hbox{\\vrule width 2pt}\\measure{a}\\message{[\\the\\dimen1]}\\end\n",
    );
    assert!(stat(&s, "hits") >= 1, "{s}");
}

#[test]
fn the_error_count_is_part_of_the_key() {
    // (#2294, lane FUZZ-REPLAY) a paragraph's end sets `error_count` to 0
    // (`end_graf`, tex.web §1096). A call recorded at 0 replayed after an
    // error left the count at 1, and the 99 errors after it then stopped
    // the run at 100 ("That makes 100 errors"), where pdfTeX goes on
    let s = check(
        "error-count",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\hsize=100pt \\parfillskip=0pt plus 1fil\n\
         \\def\\measure#1{\\setbox0\\vbox{\\noindent\\vrule\\par}\\global\\dimen1=\\ht0 \\setbox0\\hbox{}}\n\
         \\def\\e#1{\\ifnum#1>0 \\errmessage{e}\\expandafter\\e\\expandafter{\\number\\numexpr#1-1\\relax}\\fi}\n\
         \\errmessage{s}\\noindent\\par\n\
         \\measure{1}\\measure{1}\\measure{1}\\errmessage{a}\\measure{1}\\e{99}\\message{[done]}\\end\n",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn a_true_dimension_replays_once_the_magnification_is_set() {
    // `prepare_mag` (tex.web §288): the first `true` dimension sets
    // `mag_set`, which no key holds (not recorded); later ones only find
    // `\\mag` equal to it. `\\mag` changed is an error at the next one, and
    // put back
    let s = check(
        "true-dimen",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure{\\begingroup\\dimen0=1truein \\setbox2\\hbox to\\dimen0{}\\global\\dimen3=\\wd2 \\endgroup}\n\
         \\def\\one{\\measure\\message{[\\the\\dimen3,\\the\\mag]}}\n\
         \\mag=1200 \\one\\one\\one\\one\\mag=1440 \\one\\one\\one\\end\n",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
    let s = check(
        "true-dimen-group",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure{\\begingroup\\mag=1200 \\dimen0=1truein \\setbox2\\hbox to\\dimen0{}\\global\\dimen3=\\wd2 \\endgroup}\n\
         \\def\\one{\\measure\\message{[\\the\\dimen3,\\the\\mag]}}\n\
         \\one\\one\\one\\dimen0=1truept \\one\\one\\end\n",
    );
    assert!(s.contains("offers"), "{s}");
}

#[test]
fn draw_calls_replay_with_their_hole() {
    // a call in restricted horizontal mode that moves a box out of a
    // register it did not make (`\\box9`) and appends a frame around it:
    // replayed, the box of the moment goes into the recorded frame; a box
    // of other dimensions is another key
    let s = check(
        "draw",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0\n\
         \\def\\measure#1{\\begingroup\\dimen0=#1\\relax\\vrule width\\dimen0\\vbox{\\hrule height 1pt\\kern 2pt\\box9\\kern2pt\\hrule}\\kern3pt\\penalty7\\hskip 1pt plus 2pt\\endgroup}\n\
         \\def\\one#1{\\setbox9\\hbox{\\vrule width #1 height 2pt}\\setbox1\\hbox{\\measure{1pt}}\\showbox1 \\showbox9 }\n\
         \\one{3pt}\\one{3pt}\\one{3pt}\\one{4pt}\\one{4pt}\\one{3pt}\\end\n",
    );
    assert!(stat(&s, "hits") >= 3, "{s}");
}

/// A draw call `\\one` offers in an `\\hbox` after `#1` sets its hole,
/// `\\box9`, to one of two boxes of the same dimensions, `\\a` and `\\b`.
const HOLE_PRELUDE: &str = "\\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0\n\
    \\def\\one#1{#1\\setbox1\\hbox{\\relax\\measure}\\showbox1 }\n";

#[test]
fn holes_changed_or_read_past_their_key_never_replay() {
    // (lane AUDIT-MATH) a replay splices in the register's box of the
    // moment as it is, so the call may neither change the hole (`\\raise`:
    // `box_end` shifts it) nor read its contents: `\\copy` of a box the call
    // made around it, or of the hole itself taken back with `\\lastbox`
    let s = check(
        "hole-changed",
        &[
            "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n",
            HOLE_PRELUDE,
            "\\def\\a{\\setbox9\\hbox{\\vrule width 2pt height 1pt}}\n\
             \\def\\b{\\setbox9\\hbox{\\kern2pt\\vrule width 0pt height 1pt}}\n\
             \\def\\measure{\\raise2pt\\box9\\relax}\\one\\a\\one\\a\\one\\a\n\
             \\def\\measure{\\begingroup\\setbox2\\hbox{\\box9}\\copy2\\box2\\endgroup}\\one\\a\\one\\a\\one\\b\n\
             \\def\\measure{\\begingroup\\box9\\setbox3\\lastbox\\copy3\\box3\\endgroup}\\one\\a\\one\\a\\one\\b\n\
             \\end\n",
        ]
        .concat(),
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
    // a box the call made around the hole may still be measured and
    // unboxed: that moves the hole node, unread
    let s = check(
        "hole-unboxed",
        &[
            "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n",
            HOLE_PRELUDE,
            "\\def\\a{\\setbox9\\hbox{\\vrule width 2pt height 1pt}}\n\
             \\def\\b{\\setbox9\\hbox{\\kern2pt\\vrule width 0pt height 1pt}}\n\
             \\def\\measure{\\begingroup\\setbox2\\hbox{\\box9}\\dimen0=\\wd2 \\unhbox2\\kern\\dimen0\\endgroup}\n\
             \\one\\a\\one\\a\\one\\a\\one\\b\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn a_dimension_of_a_box_around_the_hole_may_be_assigned() {
    // pgf's `\\pgfsys@hboxsynced`: the box the call makes around the hole
    // gets no size. The hole is unread and unchanged: `\\b`'s contents go
    // into the frame recorded with `\\a`'s. The width read back is the one
    // assigned, and the box may be inside another
    let prelude = "\\def\\a{\\setbox9\\hbox{\\vrule width 2pt height 1pt}}\n\
         \\def\\b{\\setbox9\\hbox{\\kern2pt\\vrule width 0pt height 1pt}}\n\
         \\def\\c{\\setbox9\\hbox{\\vrule width 3pt height 1pt}}\n";
    let cats = "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n";
    for (i, body) in [
        "\\begingroup\\setbox2\\hbox{\\hskip1pt\\raise3pt\\hbox{\\box9}\\hskip0pt minus 1fil}\\wd2=0pt \\ht2=0pt \\dp2=0pt \\box2\\endgroup",
        "\\begingroup\\setbox2\\hbox{\\box9}\\wd2=7pt \\dimen0=\\wd2 \\setbox3\\hbox{\\kern\\dimen0\\box2}\\ht3=4pt \\box3\\endgroup",
        "\\begingroup\\setbox300\\hbox{\\box9}\\wd300=0pt \\box300\\endgroup",
    ]
    .iter()
    .enumerate()
    {
        let s = check(
            &format!("hole-around-dimen-{i}"),
            &[
                cats,
                HOLE_PRELUDE,
                prelude,
                "\\def\\measure{",
                body,
                "}\\one\\a\\one\\a\\one\\a\\one\\b\\one\\c\\one\\c\\one\\a\\end\n",
            ]
            .concat(),
        );
        assert!(stat(&s, "hits") >= 3, "{i}: {s}");
    }
    // read after the call, from a register the call set at its own level
    // and gave a size: a call that moves a hole never leaves one (refused),
    // with or without the hole in it; without a hole the call replays, and
    // the box has the size it had at the end
    for (i, (body, hits)) in [
        ("\\setbox2\\hbox{\\box9}\\wd2=5pt \\ht2=0pt ", false),
        ("\\setbox2\\hbox{\\box9}\\wd2=5pt \\setbox3\\hbox{\\box2}\\dp3=1pt \\box3 \\setbox2\\hbox{\\vrule width 4pt}\\wd2=6pt ", false),
        ("\\setbox2\\hbox{\\vrule width 4pt}\\wd2=6pt \\ht2=0pt \\kern1pt ", true),
    ]
    .iter()
    .enumerate()
    {
        let s = check(
            &format!("hole-around-dimen-after-{i}"),
            &[
                cats,
                "\\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0\n\
                 \\def\\one#1{#1\\setbox1\\hbox{\\relax\\measure\\global\\dimen7=\\wd2 \\global\\dimen8=\\ht2 \\global\\setbox4\\copy2 }\\showbox1 \\showbox4 \\showthe\\dimen7 \\showthe\\dimen8 }\n",
                prelude,
                "\\def\\measure{",
                body,
                "}\\one\\a\\one\\a\\one\\a\\one\\b\\one\\c\\end\n",
            ]
            .concat(),
        );
        assert_eq!(stat(&s, "hits") >= 1, *hits, "{i}: {s}");
    }
    // the hole's own dimension assigned changes the hole; a copy of the box
    // around it reads its contents
    for (i, body) in [
        "\\begingroup\\setbox2\\box9 \\wd2=0pt \\box2\\endgroup",
        "\\begingroup\\setbox2\\hbox{\\box9}\\wd2=0pt \\copy2\\box2\\endgroup",
    ]
    .iter()
    .enumerate()
    {
        let s = check(
            &format!("hole-own-dimen-{i}"),
            &[
                cats,
                HOLE_PRELUDE,
                prelude,
                "\\def\\measure{",
                body,
                "}\\one\\a\\one\\a\\one\\b\\one\\b\\end\n",
            ]
            .concat(),
        );
        assert_eq!(stat(&s, "hits"), 0, "{i}: {s}");
    }
}

#[test]
fn holes_in_a_formula_never_replay() {
    // (lane AUDIT-MATH) a box moved into a formula is a noad's `sub_box`:
    // `make_scripts` widens and shifts it (tex.web §756), and `clean_box`
    // frees the kern of a box that is a character and a kern (§721)
    let Some((files, fonts)) = math_fonts() else {
        common::no_texlive();
        return;
    };
    let s = check_with(
        "hole-math",
        &[
            "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\$=3 \\catcode`\\^=7 \\scrollmode\n",
            fonts,
            HOLE_PRELUDE,
            "\\def\\a{\\setbox9\\hbox{\\r f\\kern1pt}}\\def\\b{\\setbox9\\hbox{\\kern1pt\\r f}}\n\
             \\def\\measure{$x^{\\box9}$}\\one\\a\\one\\a\\one\\a\n\
             \\def\\measure{$\\mathop{\\box9}\\limits$}\\one\\b\\one\\b\\one\\a\\end\n",
        ]
        .concat(),
        &files,
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

/// (lane DRAFTS-BM2) `\setbox2\box9` makes the hole itself the box of a
/// register the call wrote. `measure` uses it; each call is offered with
/// the hole's contents `calls` names (`\a` and `\b` have the same key and
/// other contents), and none may replay.
fn hole_set_to_a_register(tag: &str, measure: &str, calls: &str, math: bool) {
    let mut files = vec![];
    let mut fonts = "";
    if math {
        let Some((f, m)) = math_fonts() else {
            common::no_texlive();
            return;
        };
        files = f;
        fonts = m;
    }
    let s = check_with(
        tag,
        &[
            "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\$=3 \\catcode`\\^=7 \\scrollmode\n",
            fonts,
            HOLE_PRELUDE,
            if math {
                "\\def\\a{\\setbox9\\hbox{\\r f\\kern1pt}}\\def\\b{\\setbox9\\hbox{\\kern1pt\\r f}}\n"
            } else {
                "\\def\\a{\\setbox9\\hbox{\\vrule width 2pt height 1pt}}\n\
                 \\def\\b{\\setbox9\\hbox{\\kern2pt\\vrule width 0pt height 1pt}}\n"
            },
            "\\def\\measure{",
            measure,
            "}",
            calls,
            "\\end\n",
        ]
        .concat(),
        &files,
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

#[test]
fn a_copy_of_a_register_set_to_the_hole_never_replays() {
    // `\\copy2` copies the hole's contents into the output by value
    hole_set_to_a_register(
        "hole-own-copy",
        "\\begingroup\\setbox2\\box9\\copy2\\box2\\endgroup",
        "\\one\\a\\one\\a\\one\\b",
        false,
    );
}

#[test]
fn an_unhbox_of_a_register_set_to_the_hole_never_replays() {
    // `\\unhbox2` moves the hole's list, its contents, into the output and
    // frees the hole node (`unpackage`, tex.web §1110)
    hole_set_to_a_register(
        "hole-own-unhbox",
        "\\begingroup\\setbox2\\box9\\unhbox2\\endgroup",
        "\\one\\a\\one\\a\\one\\b",
        false,
    );
}

#[test]
fn a_register_set_to_the_hole_moved_into_a_formula_never_replays() {
    // `\\box2` in math mode makes the hole a noad's `sub_box`; `make_op`'s
    // `clean_box` frees the kern of a box that is a character and a kern
    // (tex.web §721), which the key does not see
    hole_set_to_a_register(
        "hole-own-math",
        "\\begingroup\\setbox2\\box9 $\\mathop{\\box2}\\limits$\\endgroup",
        "\\one\\b\\one\\b\\one\\a",
        true,
    );
}

#[test]
fn a_freed_hole_is_never_taken_for_a_box_made_after_it() {
    // (lane DRAFTS-BM2) setting again the register the call set to the hole,
    // or to a box around it, frees the hole; the next box node takes its
    // address, and the end took that box for the hole: a replay spliced the
    // register's box in its place (with BOX-MEMO on, `\\kern 2.0` and a
    // `0.0` rule where pdfTeX has the call's own 2pt rule)
    let rule = "\\hbox to 2pt{\\vrule width 2pt height 1pt}";
    for (i, setup) in [
        "\\begingroup\\setbox2\\box9 \\setbox2\\hbox{}\\endgroup",
        "\\begingroup\\setbox2\\hbox{\\box9}\\setbox2\\hbox{}\\endgroup",
    ]
    .iter()
    .enumerate()
    {
        let s = check(
            &format!("hole-freed-{i}"),
            &[
                "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n",
                HOLE_PRELUDE,
                "\\def\\a{\\setbox9\\hbox{\\vrule width 2pt height 1pt}}\n\
                 \\def\\b{\\setbox9\\hbox{\\kern2pt\\vrule width 0pt height 1pt}}\n\
                 \\def\\measure{",
                setup,
                rule,
                rule,
                "}\\one\\a\\one\\a\\one\\b\\one\\b\\end\n",
            ]
            .concat(),
        );
        assert_eq!(stat(&s, "hits"), 0, "{setup}: {s}");
    }
}

#[test]
fn an_italic_correction_of_the_tail_before_the_call_never_replays() {
    // (lane AUDIT-GROUPS, #2267) `\\/` reads its list's tail (tex.web
    // §1113): as a draw call's first node, the tail from before the call,
    // which no key holds. On main the kern of the recording's `f` was
    // replayed after an `x` and after a box. After the call's own `f` it
    // reads only the call's node, and replays
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let s = check_with(
        "italcorr",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0\n\
         \\font\\f=cmr10 \\f\n\
         \\def\\one#1{\\setbox1\\hbox{#1\\relax\\measure{1pt}}\\showbox1 }\n\
         \\def\\measure#1{\\/\\kern#1\\relax}\n\
         \\one{f}\\one{f}\\one{x}\\one{\\hbox{}}\n\
         \\def\\measure#1{f\\/\\kern#1\\relax}\n\
         \\one{f}\\one{x}\\one{\\hbox{}}\\end\n",
        &[("cmr10.tfm", tfm)],
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn a_space_adjusted_by_the_tail_before_the_call_never_replays() {
    // (REVIEW-D on #2283) under `\pdfadjustinterwordglue` a space reads
    // its list's tail too: `adjust_interword_glue` widens the glue by the
    // `\knbscode` of the character there, or of the one before an auto
    // kern there, which it finds through `save_tail`.
    // 1. The call's first node is a space: on main the glue after the
    //    recording's `y` was replayed after an `x`.
    // 2. After the call's own `x` the space reads only the call's node,
    //    and replays.
    // 3. The call ends in `x` and its auto kern (`\pdfappendkern`): the
    //    space after the call reads `save_tail`, which a replay left null.
    // 4. The call sets a character in a box of its own, which makes
    //    `save_tail` null; the space after it then leaves the auto kern
    //    from before the call alone. On main a replay left `save_tail` at
    //    the `x`, and the glue was widened.
    // (The first `\hbox{y y}` makes the font's glue, `font_glue`: a call
    // that makes it is abandoned for that, `Fonts`.)
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let s = check_with(
        "interword-glue",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0\n\
         \\font\\f=cmr10 \\f \\pdfadjustinterwordglue=1 \\knbscode\\f`x=500\n\
         \\setbox1\\hbox{y y}\n\
         \\def\\one#1{\\setbox1\\hbox{#1\\relax\\measure{1pt} y}\\showbox1 }\n\
         \\def\\measure#1{ \\kern#1\\relax}\n\
         \\one{y}\\one{y}\\one{x}\n\
         \\def\\measure#1{x \\kern#1\\relax}\n\
         \\one{y}\\one{y}\\one{x}\n\
         \\pdfappendkern=1 \\knaccode\\f`x=100\n\
         \\def\\measure#1{\\kern#1 x\\relax}\n\
         \\one{}\\one{}\\one{}\n\
         \\def\\measure#1{\\begingroup\\setbox0\\hbox{y\\kern#1}\\global\\dimen1=\\wd0 \\endgroup}\n\
         \\one{x}\\one{x}\\one{x}\\end\n",
        &[("cmr10.tfm", tfm)],
    );
    // (cases 2 and 4 replay)
    assert!(stat(&s, "hits") >= 4, "{s}");
}

#[test]
fn calls_ending_in_expansions_replay() {
    // (lane EDITED-PAGE) a body whose last tokens only expand -- LaTeX's
    // `\end`: `\if@endpe ... \fi` and its hooks after the last
    // `\endgroup` -- is used up inside `big_switch`'s `get_x_token`, which
    // then reads the token after the call: the recording ends where the
    // last level is popped (`flashtex_bm_popped`), a draw call (a frame
    // around a box it moves, followed by `\hss`) and a measure call alike,
    // and replays
    let s = check(
        "tail",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0 \\let\\ifendpe\\iffalse\n\
         \\def\\measure#1{\\begingroup\\vrule width#1\\vbox{\\hrule\\kern 2pt\\box9\\kern2pt\\hrule}\\endgroup\\ifendpe\\relax\\fi\\ifx aa\\fi}\n\
         \\def\\one#1{\\setbox9\\hbox{\\vrule width #1 height 2pt}\\setbox1\\hbox{\\hss\\measure{1pt}\\hss}\\showbox1 }\n\
         \\one{3pt}\\one{3pt}\\one{3pt}\\one{4pt}\\one{3pt}\n\
         \\def\\measure#1{\\begingroup\\setbox0\\hbox{\\vrule width#1}\\global\\dimen1=\\wd0 \\endgroup\\ifx aa\\fi}\n\
         \\measure{2pt}\\measure{2pt}\\measure{2pt}\\message{[\\the\\dimen1]}\\end\n",
    );
    assert!(stat(&s, "hits") >= 4, "{s}");
}

#[test]
fn a_tail_that_reads_past_the_call_never_replays() {
    // the same bodies, but their last expansion takes the token after the
    // call as a parameter (`\gobble`) or a primitive reads past it
    // (`\number` looking for more digits): the read abandons the recording
    // (`Level`), as before, and nothing replays
    let s = check(
        "tail-reads",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\gobble#1{}\n\
         \\def\\measure#1{\\begingroup\\setbox0\\hbox{\\vrule width#1}\\global\\dimen1=\\wd0 \\endgroup\\gobble}\n\
         \\measure{2pt}x\\measure{2pt}x\\measure{2pt}x\\message{[\\the\\dimen1]}\n\
         \\def\\measure#1{\\begingroup\\setbox0\\hbox{\\vrule width#1}\\global\\dimen1=\\wd0 \\endgroup\\count1=\\number 1}\n\
         \\measure{2pt}2\\measure{2pt}2\\measure{2pt}2\\message{[\\the\\dimen1|\\the\\count1]}\\end\n",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

#[test]
fn material_left_at_the_adjust_heads_is_dead() {
    // (#2264, lane FUZZ-REPLAY) a paragraph's line (tex.web §888), an
    // `\\hbox` in vertical mode (§1076) and pdfTeX's `\\vadjust pre` move
    // their `\\vadjust` material to `adjust_head` (`pre_adjust_head`) and
    // leave its link pointing there; the box is freed later, at other
    // places on the two paths. The full verifier walked those dead links
    // and reported `box dimension differs` on a correct replay
    for (tag, body) in [
        ("adjust-par", "\\noindent\\vadjust{\\kern3pt}\\par"),
        ("adjust-pre", "\\noindent\\vadjust pre{\\kern3pt}\\par"),
        ("adjust-hbox", "\\hbox{\\vadjust{\\kern3pt}}"),
    ] {
        let s = check(
            tag,
            &[
                "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
                 \\hsize=100pt \\tolerance=10000 \\parfillskip=0pt plus 1fil\n\
                 \\def\\measure#1{\\setbox0\\vbox{",
                body,
                "}\\global\\dimen1=\\ht0 \\setbox0\\hbox{}}\n\
                 \\measure{1}\\message{[\\the\\dimen1]}\\measure{1}\\message{[\\the\\dimen1]}\
                 \\measure{1}\\message{[\\the\\dimen1]}\\end\n",
            ]
            .concat(),
        );
        assert!(stat(&s, "hits") >= 2, "{tag}: {s}");
    }
}

#[test]
fn the_page_discards_tail_is_dead_once_the_list_is_flushed() {
    // (#2433, lane FUZZ-ALIGN) the second page keeps its top \parskip in
    // e-TeX's page_disc (\savingvdiscards=1); the third page break flushes
    // the list, leaving tail_page_disc at a freed node. The full verifier
    // walked it as a list and compared the free list's links there, which
    // the normal path's call and the replay leave differently. The second
    // page's \vss is an error ("Infinite glue shrinkage found on current
    // page"), and the error count is in the key (#2294): an empty paragraph
    // sets it back to 0 before the third call, so that the call can replay
    // a recording made at 0
    let s = check(
        "page-disc-tail",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\&=4 \\scrollmode\n\
         \\hsize=100pt \\vsize=100pt \\hbadness=10000 \\vbadness=10000 \\hfuzz=16000pt \\vfuzz=16000pt\n\
         \\count254=1000 \\dimen254=500pt \\skip254=12pt plus 4pt minus 4pt\n\
         \\def\\out{\\shipout\\vbox{\\box255 \\ifvoid254\\else\\unvbox254\\fi}}\n\
         \\output={\\out}\n\
         \\def\\measure{\\begingroup\\setbox0\\vbox to 30pt{\\halign to 100pt{##\\hfil&\\tabskip=0pt \\hfil##\\hfil\\crcr }}\
         \\global\\dimen1=\\wd0 \\endgroup}%\n\
         \\measure\\message{[\\the\\dimen1]}\n\
         10pt{\\hrule\\par} \\savingvdiscards=1 \\vfill\\penalty-20000\n\
         x{\\penalty100 \\vss} \\savingvdiscards=0\n\
         \\measure\\message{[\\the\\dimen1]}\n\
         \\penalty-20000\\deadcycles=0 \\output={\\out}\n\
         \\noindent\\par\n\
         \\measure\\message{[\\the\\dimen1]}\n\
         \\end\n",
    );
    assert!(stat(&s, "hits") >= 1, "{s}");
}

#[test]
fn a_par_over_waiting_contributions_is_not_the_one_over_none() {
    // (lane AUDIT-MATH) in the main vertical list a `\\par` builds the page
    // (tex.web §1091): with nothing waiting on the contribution list that
    // changes nothing, and a call recorded there was replayed as nothing
    // after a `\\vskip` that was waiting, which stayed off the page:
    // `\\pagetotal` after it was 0pt and 10pt where pdfTeX has 10pt and 30pt
    let s = check(
        "par-contrib",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\vsize=100pt \\maxdepth=2pt \\output={\\global\\setbox9\\box255 \\deadcycles=0 }\n\
         \\def\\measure{\\par}\n\
         \\hbox{}\\measure\\message{[\\the\\pagetotal]}\n\
         \\hbox{}\\vskip10pt\\relax\\measure\\message{[\\the\\pagetotal]}\n\
         \\hbox{}\\vskip20pt\\relax\\measure\\message{[\\the\\pagetotal]}\n\
         \\hbox{}\\measure\\message{[\\the\\pagetotal]}\\end\n",
    );
    // the last call, over no contributions again, is the first's
    assert_eq!(stat(&s, "hits"), 1, "{s}");
}

#[test]
fn a_penalty_over_waiting_contributions_is_not_the_one_over_none() {
    // (REVIEW-4 on #2544) `\\penalty` in the main vertical list builds the
    // page too (tex.web §1103), as do a box and an insertion: the key follows
    // `build_page` itself, not `\\par`. A call recorded over nothing waiting
    // replayed as nothing over a waiting `\\vskip`: on printed [0.0pt]
    // [0.0pt] [10.0pt] where off and TL2026 `pdftex -ini -etex` print
    // [0.0pt] [10.0pt] [30.0pt]
    check(
        "pen-contrib",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\vsize=100pt \\maxdepth=2pt \\output={\\global\\setbox9\\box255 \\deadcycles=0 }\n\
         \\def\\measure{\\penalty0 }\n\
         \\prevdepth=0pt \\measure\\message{[\\the\\pagetotal]}\n\
         \\hbox{}\\vskip10pt\\relax\\measure\\message{[\\the\\pagetotal]}\n\
         \\hbox{}\\vskip20pt\\relax\\measure\\message{[\\the\\pagetotal]}\\end\n",
    );
}

#[test]
fn the_page_builder_over_waiting_contributions_is_never_recorded() {
    // (x-review on #2544) a call that runs the page builder while something
    // waits on the contribution list is refused, whoever put it there: a
    // lone waiting `\\kern` stays where it is (tex.web §1000), so the call
    // seemed to do nothing and replayed as nothing over a `\\kern` and a
    // `\\vskip` (on [0.0pt], TL2026 `pdftex -ini -etex` [15.0pt]); glue or
    // a penalty the call adds on an empty page is discarded, and replayed
    // as nothing on a page with a box (on [0.0pt] [0.0pt], pdfTeX [0.0pt]
    // [10.0pt]) or after another penalty (`\\lastpenalty` on [50], pdfTeX
    // [0])
    let head = "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
        \\vsize=100pt \\maxdepth=2pt \\output={\\global\\setbox9\\box255 \\deadcycles=0 }\n";
    for (tag, def, body) in [
        (
            "kern-waits",
            "\\def\\measure{\\par}",
            "\\hbox{}\\kern5pt\\relax\\par \\measure \\vskip10pt\\relax \\measure \\message{[\\the\\pagetotal]}",
        ),
        (
            "glue-discarded",
            "\\def\\measure{\\vskip10pt\\penalty0 }",
            "\\prevdepth=0pt \\measure\\message{[\\the\\pagetotal]} \\hbox{}\\measure\\message{[\\the\\pagetotal]}",
        ),
        (
            "penalty-discarded",
            "\\def\\measure{\\penalty0 }",
            "\\measure \\penalty50 \\measure \\message{[\\the\\lastpenalty]}",
        ),
    ] {
        let s = check(tag, &format!("{head}{def}\n{body}\\end\n"));
        assert_eq!(stat(&s, "hits"), 0, "{tag}: {s}");
    }
}

/// pdfTeX's output in INITEX: pages of rules, a link's object, a form.
const PDF_PRELUDE: &str = "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
    \\pdfoutput=1 \\pdfpagewidth=100pt \\pdfpageheight=100pt \\pdfcompresslevel=0\n";

#[test]
fn links_replay_with_their_objects() {
    // a draw call that makes two links (beamer's navigation symbols): a
    // replay makes the links' objects again, in order, writes them into the
    // rebuilt nodes and sets \pdflastlink; the pages' annotations are the
    // normal path's, byte for byte
    let s = check(
        "links",
        &[
            PDF_PRELUDE,
            "\\def\\measure#1{\\begingroup\\pdfstartlink user{/S /URI /URI (#1)}\\vrule width 2pt height 1pt\\pdfendlink\
             \\kern1pt\\pdfstartlink attr{/Border[0 0 0]} goto page 1 {/Fit}\\vrule width 3pt height 1pt\\pdfendlink\\endgroup}\n\
             \\def\\one{\\setbox1\\hbox{\\measure{a}}\\message{[\\the\\pdflastlink]}\\shipout\\box1 }\n\
             \\one\\one\\one\\one\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn a_call_in_a_paragraph_replays_its_text() {
    // cleveref's `\\@cref`: a call that appends characters, glue, boxes
    // and links to a paragraph. The space factor and the language of the
    // list are the key's; the characters after it do not kern with its
    // last one, on either path; the lines break and hyphenate as the
    // normal path's
    let Some((files, fonts)) = math_fonts() else {
        common::no_texlive();
        return;
    };
    let text = "\\one a\\one, fi\\one fi \\one\\ V\\one A. \\one\\/ \\setlanguage1 \\one{} \\one\\setlanguage0 \
                \\one\\- \\one-\\one x\\par ";
    let (s, log) = check_log(
        "paragraph",
        &[
            "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\$=3 \\scrollmode\n\
             \\pdfoutput=1 \\pdfcompresslevel=0 \\pdfobjcompresslevel=0 \\hsize=60pt \\parindent=0pt \\parfillskip=0pt plus1fil\n\
             \\lefthyphenmin=1 \\righthyphenmin=1 \\tolerance=9999 \\patterns{1a 1f a1b}\\sfcode`.=3000 \\baselineskip=12pt\n\
             \\showboxdepth=100 \\showboxbreadth=1000 \\tracingonline=0 \\tracingparagraphs=1\n",
            &fonts.replace("\\font\\r=cmr10", "\\font\\r=cmr10 \\hyphenchar\\r=45 "),
            "\\r\n\
             \\def\\measure#1{\\unhbox8 \\begingroup\\def\\x{#1}\\pdfstartlink user{/S /URI /URI (#1)}Sec. 1\\x aba\\pdfendlink{\\kern1pt}\\hbox{f}fi.\\endgroup}\n\
             \\def\\one{\\measure{ab}\\message{[\\the\\spacefactor]}}\n\
             \\long\\def\\all#1{\\setbox1\\vbox{#1}\\showbox1 \\message{[\\the\\pdflastlink]}}\n",
            "\\all{", text, "}\\all{", text, "}\\all{", text, "}\\end\n",
        ]
        .concat(),
        &files,
    );
    assert!(stat(&s, "hits") >= 6, "{s}");
    assert!(log.contains("\\discretionary"), "{log}");
    // a call that ends its paragraph, begins one or displays a formula in
    // it writes to an outer list: never replayed. (`\\relax`: a call right
    // after a character is expanded by the main loop's look-ahead and not
    // offered)
    let s = check_with(
        "paragraph-ended",
        &[
            "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\$=3 \\scrollmode\n\
             \\hsize=60pt \\showboxdepth=100 \\showboxbreadth=1000 \\tracingonline=0\n",
            fonts,
            "\\r\n\
             \\def\\one{\\setbox1\\vbox{ab\\relax\\measure c\\par}\\showbox1 }\n\
             \\def\\measure{x\\par y}\\one\\one\\one\n\
             \\def\\measure{x\\par}\\one\\one\\one\n\
             \\def\\measure{x$$y$$z}\\one\\one\\one\\end\n",
        ]
        .concat(),
        &files,
    );
    assert_eq!(stat(&s, "Command"), 3, "{s}");
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

#[test]
fn a_call_in_a_vbox_replays_what_it_appends() {
    // geometry's `\\Gm@pageframes`: a call in internal vertical mode. The
    // glue above its first box is made from the depth before it
    // (`prev_depth`, the list's `aux`, in the key), and it leaves its own
    // for the box after it; a box it moves out of a register is spliced in
    let s = check(
        "vbox",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0 \\baselineskip=12pt \\lineskip=1pt\n\
         \\def\\b#1#2{\\hbox{\\vrule width 3pt height #1 depth #2}}\n\
         \\def\\measure#1{\\begingroup\\dimen0=#1\\b{\\dimen0}{2pt}\\kern1pt\\setbox9\\b{1pt}{1pt}\\moveright2pt\\box9 \\hrule\\b{4pt}{3pt}\\endgroup}\n\
         \\def\\one#1#2{\\setbox1\\vbox{\\b{1pt}{#1}\\measure{#2}\\message{[\\the\\prevdepth]}\\b{20pt}{0pt}\\b{1pt}{#1}}\\showbox1 }\n\
         \\one{1pt}{5pt}\\one{1pt}{5pt}\\one{4pt}{5pt}\\one{4pt}{5pt}\\one{4pt}{14pt}\\one{1pt}{5pt}\\one{4pt}{14pt}\n\
         \\def\\measure#1{\\vskip#1\\box8 \\penalty3 }\n\
         \\def\\hole#1{\\setbox8\\b{#1}{1pt}}\n\
         \\hole{2pt}\\one{1pt}{5pt}\\hole{2pt}\\one{1pt}{5pt}\\hole{3pt}\\one{1pt}{5pt}\\hole{2pt}\\one{1pt}{5pt}\\one{1pt}{5pt}\n\
         \\def\\measure#1{\\prevdepth=#1 \\b{1pt}{1pt}}\\one{1pt}{5pt}\\one{1pt}{5pt}\\one{1pt}{5pt}\\end\n",
    );
    assert!(stat(&s, "hits") >= 5, "{s}");
}

#[test]
fn links_recorded_after_an_object_stream_began() {
    // With object streams, a shipout takes the stream's number from
    // `sys_obj_ptr` and leaves `obj_ptr` one behind (pdftex.web: "object
    // stream is not accessible to user"); the next object made puts them
    // level again. A call recorded there (beamer-30's first block frame,
    // whose footline links follow the shipout that began a stream) makes
    // its links' objects from `sys_obj_ptr` on, and is recorded; counted
    // by `obj_ptr` it seemed to make one more and was refused for good.
    let s = check(
        "links-os",
        &[
            PDF_PRELUDE,
            "\\pdfminorversion=5 \\pdfobjcompresslevel=2 \\shipout\\hbox{\\vrule width 1pt height 1pt}\n\
             \\def\\measure#1{\\begingroup\\pdfstartlink user{/S /URI /URI (#1)}\\vrule width 2pt height 1pt\\pdfendlink\
             \\kern1pt\\pdfstartlink attr{/Border[0 0 0]} goto page 1 {/Fit}\\vrule width 3pt height 1pt\\pdfendlink\\endgroup}\n\
             \\def\\one{\\setbox1\\hbox{\\measure{a}}\\message{[\\the\\pdflastlink]}\\shipout\\box1 }\n\
             \\one\\one\\one\\one\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 3, "{s}");
}

#[test]
fn calls_in_inserts_and_vadjusts_compare_their_save_stack() {
    // (lane AUDIT-MATH) pdfTeX's `\\insert` and `\\vadjust` save two words
    // below their group's boundary (the number and `\\vadjust pre`'s flag);
    // the full verifier read one and took the flag for a restore entry of
    // the group around them. Whether that misread failed depended on what
    // the save stack held there before: the box group of an `\\hbox` with a
    // character in it, as plain.tex's `\\p@renwd` leaves it, makes it fail
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let s = check_with(
        "insert-group",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\font\\f=cmr10 \\setbox0=\\hbox{\\f B}\n\
         \\def\\measure{\\dimen0=1pt\\relax}\n\
         \\setbox1\\vbox{\\insert100{\\measure x}\\insert100{\\measure x}\\insert100{\\measure x}}\n\
         \\setbox1\\vbox{\\noindent\\f x\\vadjust{\\measure x}\\vadjust pre{\\measure x}\\par}\\end\n",
        &[("cmr10.tfm", tfm)],
    );
    assert!(stat(&s, "hits") >= 3, "{s}");
}

#[test]
fn form_references_are_part_of_the_key() {
    // \pdfrefxform of an existing form (a pgf shading's): the node copies
    // the form's dimensions, so the form joins the key; another form is
    // another key
    let s = check(
        "forms",
        &[
            PDF_PRELUDE,
            "\\setbox2\\hbox{\\vrule width 5pt height 2pt}\\immediate\\pdfxform2 \\edef\\f{\\the\\pdflastxform}\n\
             \\def\\measure#1{\\begingroup\\pdfrefxform\\f\\kern#1\\endgroup}\n\
             \\def\\one{\\setbox1\\hbox{\\measure{1pt}}\\shipout\\box1 }\n\
             \\one\\one\\one\n\
             \\setbox2\\hbox{\\vrule width 7pt height 2pt}\\immediate\\pdfxform2 \\edef\\f{\\the\\pdflastxform}\n\
             \\one\\one\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn lastskip_glue_and_local_groups() {
    // `\\skip0=\\lastskip` of a glue the call made (beamer's
    // `\\reset@color`), removed and put back, and a group whose
    // assignments are all local (a replay skips it); both replay to the
    // normal path's state
    let s = check(
        "lastskip",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0\n\
         \\def\\measure#1{\\begingroup\\begingroup\\def\\a{#1}\\count5=3 \\dimen5=\\a pt\\endgroup\
         \\hbox{\\hskip 3pt plus 1pt\\skip0=\\lastskip\\unskip\\vrule width 1pt\\hskip\\skip0}\\endgroup}\n\
         \\def\\one{\\setbox1\\hbox{\\measure{2}}\\showbox1 }\n\
         \\one\\one\\one\\end\n",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn a_glue_spec_the_state_held_is_not_rebuilt_fresh() {
    // An alignment's tabskip glue shares `\tabskip`'s specification; the
    // call then sets `\tabskip` globally, so at its end its nodes hold the
    // old specification alone and the fragment kept it as its own, rebuilt
    // fresh at a replay. Before the third call `\skip3=\tabskip` shares it
    // too, which the key (by value) does not see: the normal path's node
    // still shares it with `\skip3`, and `\skip3=\lastskip` of that node is
    // e-TeX's "reassigning" (pdfTeX's log), a fresh copy "changing". A
    // specification the call made itself (`\measure{1}`) is still replayed.
    let s = check(
        "state-glue",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\&=4 \\scrollmode\n\
         \\tracingonline=0\n\
         \\def\\measure#1{\\ifnum#1=1 \\tabskip=2pt plus 1fil\\fi\
         \\valign{##\\cr \\hrule height 2pt\\cr \\hrule height 3pt\\cr}\
         \\global\\tabskip=0pt plus 2fil\\relax}\n\
         \\def\\one#1{\\setbox4\\hbox{\\measure{#1}}}\n\
         \\def\\t{\\global\\tabskip=1pt plus 1fil }\n\
         \\def\\last{\\setbox6\\hbox{\\unhcopy4 \\global\\setbox7\\lastbox}\
         \\setbox8\\vbox{\\unvbox7 \\global\\skip5=\\lastskip}\
         {\\tracingassigns=1 \\skip3=\\skip5}}\n\
         \\t\\one0\\t\\one0\\t\\skip3=\\tabskip \\one0\\last\n\
         \\t\\one1\\t\\one1\\t\\skip3=\\tabskip \\one1\\last\n\
         \\end\n",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn changes_a_call_makes_to_its_list_in_place() {
    // (lane AUDIT-GROUPS, #2266) commands that change the call's list
    // without appending to it: `\\over` on an empty math list sets
    // `incompleat_noad` (tex.web §1181); `\\limits` sets the tail op
    // noad's subtype (§1159); `^` fills the tail noad's script, with a
    // group's list at its `}` (§1176, §1186); a letter `\\nullfont` lacks
    // sets `space_factor` (§1034), in a box and in a paragraph. On main a
    // replay left them all as they were: the math calls are refused now,
    // and the space factor is replayed. (INITEX has no math fonts, so each
    // formula is an error; the empty paragraph after them sets the error
    // count back to 0, without which no call is recorded: BOX-MEMO.md §17)
    let s = check(
        "in-place",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\$=3 \\catcode`\\^=7 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0\n\
         \\def\\measure#1{\\begingroup\\setbox0\\hbox{\\vrule width 2pt}\\global\\dimen1=\\wd0 \\endgroup#1}\n\
         \\def\\m#1{\\setbox1\\hbox{$#1\\showlists$}}\n\
         \\m{\\measure\\over}\\m{\\measure\\over}\\m{\\measure\\over}\n\
         \\m{\\mathop{x}\\measure\\limits}\\m{\\mathop{x}\\measure\\limits}\\m{\\mathop{x}\\measure\\limits}\n\
         \\m{x\\measure{^y}}\\m{x\\measure{^y}}\\m{x\\measure{^y}}\n\
         \\m{x\\measure{^{yy}}}\\m{x\\measure{^{yy}}}\\m{x\\measure{^{yy}}}\\noindent\\par\n\
         \\def\\h{\\setbox1\\hbox{\\spacefactor=1234 \\measure A\\message{[\\the\\spacefactor]}}}\n\
         \\h\\h\\h\n\
         \\def\\p{\\setbox1\\vbox{\\noindent\\spacefactor=1234 \\measure A\\message{[\\the\\spacefactor]}}}\n\
         \\p\\p\\p\\end\n",
    );
    // (the space factor's calls replay, in the box and in the paragraph)
    assert!(stat(&s, "hits") >= 4, "{s}");
}

#[test]
fn font_parameters_are_part_of_the_key() {
    // a call that reads a font parameter: a \fontdimen assignment makes the
    // fonts' next version, so the call after it is another key; versions
    // are named by their changes (`next_version`), and the logs agree
    let s = check(
        "fontdimen",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure#1{\\begingroup\\dimen0=\\fontdimen2\\nullfont\\advance\\dimen0 by #1\\global\\dimen1=\\dimen0 \\endgroup}\n\
         \\def\\show{\\message{[\\the\\dimen1]}}\n\
         \\measure{1pt}\\show\\measure{1pt}\\show\\fontdimen2\\nullfont=3pt \\measure{1pt}\\show\
         \\measure{1pt}\\show\\fontdimen2\\nullfont=4pt \\measure{1pt}\\show\\measure{1pt}\\show\\end\n",
    );
    assert!(stat(&s, "hits") >= 3, "{s}");
    assert!(stat(&s, "recordings") >= 3, "{s}");
}

/// A font identifier's name is no `eqtb` entry (`font_id_text`, the text
/// of the frozen location `\the\font`'s token names), and `\font` changes
/// it: `\font\b=cmr10` after `\font\a=cmr10` finds the font loaded and
/// names its identifier `\b` (tex.web §1260, §1257); a `\font` whose file
/// is not found does the same to the null font's. `\string`, `\meaning` and
/// every printed token list show that name. Before, nothing in the key held
/// it, and the calls after the `\font` replayed the old name.
#[test]
fn a_font_identifiers_name_is_part_of_the_key() {
    // the null font, renamed by a \font that finds no file (an error, the
    // same on every path); \relax ends the scan for `at`/`scaled`, which
    // would otherwise expand the call inside \font. \show resets \y, which
    // the call's \xdef keys on, so that the second call of each pair hits.
    // The empty paragraph after each \font sets the error count back to 0
    // (`end_graf`): no call is recorded while it is not (BOX-MEMO.md §17).
    let s = check(
        "fontname",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure{\\begingroup\\edef\\x{\\the\\font}\\setbox0\\hbox{}%\n\
         \\xdef\\y{\\meaning\\x/\\expandafter\\string\\x/\\detokenize\\expandafter{\\x}}\\endgroup}\n\
         \\def\\show{\\message{[\\y]}\\global\\let\\y\\relax}\\let\\y\\relax\n\
         \\measure\\show\\measure\\show\\font\\renamed=nosuchfontfile \\relax\\noindent\\par\n\
         \\measure\\show\\measure\\show\\font\\again=nosuchfontfile \\relax\\noindent\\par\n\
         \\measure\\show\\measure\\show\\end\n",
    );
    assert_eq!(stat(&s, "hits"), 3, "{s}");
    assert_eq!(stat(&s, "recordings"), 3, "{s}");
    // a font loaded before, found again under another name; the same name
    // again changes nothing
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let s = check_with(
        "fontname-tfm",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\font\\fa=cmr10 \\fa\n\
         \\def\\measure{\\begingroup\\edef\\x{\\the\\font}\\setbox0\\hbox{\\expandafter\\string\\x}%\n\
         \\global\\dimen1=\\wd0 \\xdef\\y{\\meaning\\x}\\endgroup}\n\
         \\def\\show{\\message{[\\y|\\the\\dimen1]}\\global\\let\\y\\relax}\\let\\y\\relax\n\
         \\measure\\show\\measure\\show\\font\\longername=cmr10 \\relax\n\
         \\measure\\show\\measure\\show\\font\\longername=cmr10 \\relax\n\
         \\measure\\show\\font\\fa=cmr10 \\relax\\measure\\show\\measure\\show\\end\n",
        &[("cmr10.tfm", tfm)],
    );
    assert_eq!(stat(&s, "hits"), 4, "{s}");
    assert_eq!(stat(&s, "recordings"), 3, "{s}");
}

/// A call that renames a font loaded before (`\font\x=cmr10` when the
/// font is `\a`'s) is not recorded: a replay redoes the call's `eqtb`
/// defines but not `font_id_text`, nor the move of the fonts' version, so
/// in the host a replay at the recorded version (an edit's restore to
/// before the call) would leave the identifier named `\a` where pdfTeX has
/// `\x` (REVIEW-4 of #2518). A call that runs `\font` at all is refused
/// (#2188), so none of these is replayed; the output must still be pdfTeX's.
#[test]
fn a_call_that_renames_a_font_is_not_recorded() {
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let s = check_with(
        "fontname-in-call",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\font\\a=cmr10 \\a\n\
         \\def\\measure{\\begingroup\\font\\x=cmr10 \\setbox0\\hbox{x}\\global\\dimen1=\\wd0 \\endgroup}\n\
         \\def\\show{\\message{[\\expandafter\\meaning\\the\\font|\\the\\dimen1]}}\n\
         \\measure\\show\\font\\a=cmr10 \\relax\\measure\\show\\font\\a=cmr10 \\relax\\measure\\show\n\
         \\measure\\show\\measure\\show\\end\n",
        &[("cmr10.tfm", tfm)],
    );
    // #2188 (#2184) refuses every call that runs `\font` at the command,
    // before it could rename a font, so no call is kept: the first four are
    // abandoned (`Command`) and the fifth finds the fourth's refusal. (With
    // #2518 alone the first three were abandoned as `FontName` and the
    // fifth replayed the fourth.)
    assert_eq!(stat(&s, "Command"), 4, "{s}");
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

/// `\\toks0` (and `\\toks4`): `\\kern.1pt` (`0 `) doubled 15 (16) times,
/// lists longer than the key's `MAX_LIST` (65,536 tokens).
const LONG_PRELUDE: &str = "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
    \\toks0={\\kern.1pt}\\toks4={0 }\n\
    \\def\\dbl#1{\\edef\\x{\\the\\toks#1 \\the\\toks#1}\\toks#1=\\expandafter{\\x}}\n\
    \\def\\dbls#1{\\dbl#1\\dbl#1\\dbl#1\\dbl#1\\dbl#1\\dbl#1\\dbl#1\\dbl#1}\n\
    \\dbls0\\dbl0\\dbl0\\dbl0\\dbl0\\dbl0\\dbl0\\dbl0 \\dbls4\\dbls4\n\
    \\def\\show{\\message{[\\the\\dimen1|\\the\\count1]}}\n";

#[test]
fn long_token_lists_are_never_keys() {
    // (#2194) a token list longer than `MAX_LIST` was kept as one value,
    // -2, that every other such list matched: a `\\toks` register the call
    // reads (KR) and its argument (K1), each one `\\kern.1pt` longer after
    // the second call, replayed the old width. Such a call is never
    // replayed
    let s = check(
        "long-lists",
        &[
            LONG_PRELUDE,
            "\\def\\measure#1{\\begingroup\\setbox0\\hbox{\\the\\toks0}\\global\\dimen1=\\wd0 \\endgroup}\n\
             \\measure{a}\\show\\measure{a}\\show\\toks0=\\expandafter{\\the\\toks0\\kern.1pt}\
             \\measure{a}\\show\\measure{a}\\show\n\
             \\def\\measure#1{\\begingroup\\setbox0\\hbox{#1}\\global\\dimen1=\\wd0 \\endgroup}\n\
             \\edef\\go{\\noexpand\\measure{\\the\\toks0}}\\go\\show\\go\\show\
             \\edef\\go{\\noexpand\\measure{\\the\\toks0\\kern.1pt}}\\go\\show\\go\\show\\end\n",
        ]
        .concat(),
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

#[test]
fn long_shapes_are_never_keys() {
    // (#2194) the same for a shape in K2: e-TeX's `\\widowpenalties` with
    // 65,541 entries, whose first one the penalty between a two-line
    // paragraph's lines takes, changed from 100 to 200
    let s = check(
        "long-shapes",
        &[
            LONG_PRELUDE,
            "\\hsize=10pt \\tolerance=10000 \\hbadness=10000 \\vbadness=10000\n\
             \\def\\measure#1{\\begingroup\\setbox0\\vbox{\\noindent\\vrule width 5pt\\penalty-10000 \\vrule width 5pt\\par\
             \\setbox3\\lastbox\\unskip\\global\\count1=\\lastpenalty}\\endgroup}\n\
             \\widowpenalties 65541 100 \\the\\toks4 0 0 0 0 \\measure{a}\\show\\measure{a}\\show\n\
             \\widowpenalties 65541 200 \\the\\toks4 0 0 0 0 \\measure{a}\\show\\measure{a}\\show\n\
             \\widowpenalties 3 300 0 0 \\measure{a}\\show\\measure{a}\\show\\end\n",
        ]
        .concat(),
    );
    // (the short shape's calls replay)
    assert_eq!(stat(&s, "hits"), 1, "{s}");
}

#[test]
fn call_level_runs_aftergroup_and_fis_before_a_trailing_ignorespaces() {
    // BOX-MEMO.md §18: a call that defines one macro again and again at the
    // level it is called at (the run is replayed as one assignment), `\let`s
    // from it in between (which ends the run), saves an `\aftergroup` token
    // at that level, and ends in `\ignorespaces` before its own `\fi`. With
    // `\tracingrestores` on, the caller's group end shows every save-stack
    // entry the call left, in order, and the saved token runs after it.
    let call = "{\\measure{q} \\message{[in \\meaning\\tmp|\\meaning\\y|\\the\\count1]}}\n";
    let s = check(
        "calllevel",
        &[
            "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
             \\tracingrestores=1 \\tracingonline=0\n\
             \\def\\tmp{old}\\def\\other{old}\\let\\y\\relax\n\
             \\def\\measure#1{\\def\\tmp{a}\\def\\tmp{#1}\\def\\other{b}\\def\\tmp{#1#1}\\let\\y\\tmp\
             \\def\\tmp{c}\\def\\tmp{#1c}\\count1=5 \\count1=6 \\aftergroup\\done\\ifnum1=1 \\ignorespaces\\fi}\n\
             \\def\\done{\\message{[after \\meaning\\tmp|\\meaning\\y|\\meaning\\other|\\the\\count1]}}\n",
            call,
            call,
            call,
            call,
            "\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn calls_with_a_long_log_keep_only_what_they_leave() {
    // (§26) a frame around a picture makes 10^4 to 10^6 assignments and
    // leaves a few: 27,000 here, whose `\global\let`s of what their group
    // defined are taken by value (as a span's, §19.5). The entry kept them
    // all, and the store filled up with them
    let s = check(
        "long-log",
        &[
            PRELUDE,
            r"\vsize=900pt \countdef\k=4 \countdef\m=6 \showboxdepth=9 \showboxbreadth=99
\def\step{{\m=1 \def\a{x}\edef\b{\a\a}\global\let\c\b \let\d\a \global\advance\n1 }\advance\k-1 \ifnum\k>0 \expandafter\step\fi}
\def\measure#1{\hbox{\k=3000 \step\vrule width #1 height\n sp depth 0pt}}
\def\row{\hbox{\n=0 \measure{1pt}\n=0 \measure{2pt}\n=0 \measure{3pt}\n=0 \measure{4pt}\message{[\the\n|\the\k|\meaning\c]}}}
\row\row\n=0 \setbox1\row\showbox1\row\end
",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 8, "{s}");
    assert!(stat(&s, "bytes") < 1_000_000, "{s}");
}

#[test]
fn calls_after_ignorespaces_replay_there() {
    // a call fed by `\ignorespaces`'s look-ahead (an array cell's first
    // token comes after one): the body's spaces before its first command
    // are skipped, and that command ends the look-ahead; a body with no
    // command leaves it reading on, past the spaces after the call. The
    // same call where `big_switch` reads it runs its spaces: kept apart
    let s = check_files(
        "ign-calls",
        &[(
            "t.tex",
            &[
                SPAN_PRELUDE,
                "\\def\\measure#1{ #1}\n\
                 \\def\\row{\\n=0 x\\ignorespaces\\measure{\\vrule width 1pt\\global\\advance\\n1 } y\
                 \\ignorespaces\\measure{} \\measure{}  z\\ignorespaces \\begin{pic}\\vrule width 2pt\\end{pic} w\
                 \\measure{\\vrule width 1pt\\global\\advance\\n1 }v\\measure{}u\
                 \\message{[\\the\\n|\\the\\dimen1|\\the\\lastskip]}}\n\
                 \\row\\row\\row\\row\\par\\showlists\\stop\n",
            ]
            .concat(),
        )],
        "pic",
    );
    assert!(stat(&s, "span_hits") >= 3, "{s}");
    assert!(stat(&s, "hits") >= 9, "{s}");
}

#[test]
fn a_call_whose_own_ignorespaces_reads_past_it_is_not_cut_short() {
    // (review) a body that runs `\ignorespaces` before its end, which is
    // not its last command (`\else..\fi` still to come), whose look-ahead
    // then pops the body and swallows the spaces after the call: called
    // where `big_switch` reads it, and after another `\ignorespaces` whose
    // look-ahead its `\relax` ends. Neither may end the recording without
    // that `\ignorespaces`
    let s = check_files(
        "ign-inner",
        &[(
            "t.tex",
            &[
                SPAN_PRELUDE,
                "\\def\\measure#1{\\iftrue#1\\ignorespaces\\else\\relax\\fi}\n\
                 \\def\\row{\\n=0 a\\measure{}   b\\ignorespaces\\measure{\\relax}   c\
                 \\message{[\\the\\lastskip]}}\n\
                 \\row\\row\\row\\row\\par\\showlists\\stop\n",
            ]
            .concat(),
        )],
        "pic",
    );
    let _ = s;
}

#[test]
fn a_span_abandoned_at_its_place_is_not_recorded_again() {
    // a picture that writes to the log (a character missing from
    // \nullfont, with \tracinglostchars on: `Output`) and reads a register
    // the caller changes between calls, so no doomed entry's key holds
    // again. Its lines and context are the same: recorded once, not at
    // every call
    let s = check_files(
        "span-abandoned",
        &[
            (
                "p.tex",
                "\\begin{pic}\\vrule width\\count6 sp{\\nullfont ;}\\kern1pt\n\\end{pic}\n",
            ),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    "\\tracinglostchars=1 \\count6=1 \\one\\count6=2 \\one\\count6=3 \\one\
                     \\count6=4 \\one\\count6=5 \\one\\par\\showlists\\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    assert_eq!(stat(&s, "Output"), 1, "{s}");
}

#[test]
fn a_picture_that_reads_a_data_file_is_keyed_by_what_it_holds() {
    // drawn twice; the run writes the file anew: drawn twice more, from the
    // new content; then as at first
    let write = |w: &str| {
        format!("\\immediate\\openout3=d.dat \\immediate\\write3{{{w}}}\\immediate\\closeout3\n")
    };
    let files = |tail: &str| {
        let pic = format!(
            "\\begin{{pic}}\\openin1=none.dat \\ifeof1 \\kern1pt\\fi\\openin1=d.dat\n\
             \\read1 to\\x \\vrule width\\x \\loop\\ifeof1 \\else\\read1 to\\x \\repeat{tail}\n\
             \\end{{pic}}\n"
        );
        let text = [
            SPAN_PRELUDE,
            "\\def\\loop#1\\repeat{\\def\\body{#1\\expandafter\\body\\fi}\\body}\n\\let\\repeat\\fi\n",
            "\\one\\one",
            &write("5pt"),
            "\\one\\one",
            &write("3pt"),
            "\\one\\par\\showlists\\stop\n",
        ]
        .concat();
        [
            ("d.dat", "3pt\n".to_string()),
            ("p.tex", pic),
            ("t.tex", text),
        ]
    };
    let run = |tag: &str, tail: &str| {
        let f = files(tail);
        let f: Vec<(&str, &str)> = f.iter().map(|(n, t)| (*n, t.as_str())).collect();
        check_files(tag, &f, "pic")
    };
    let s = run("span-data", "\\closein1 ");
    assert_eq!(stat(&s, "hits"), 3, "{s}");
    // a stream left open is not the picture's alone
    let s = run("span-data-open", "\\openin1=d.dat ");
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

#[test]
fn what_a_picture_writes_to_an_open_file_is_written_again() {
    // (pgfplots' `legend to name` writes to the `.aux`)
    let pic = "\\begin{pic}\\immediate\\write4{\\string\\kern\\the\\count9 pt\\X}\n\
               \\vrule width3pt\n\\immediate\\write4{\\string\\kern4pt}\n\\end{pic}\n";
    let text = [
        SPAN_PRELUDE,
        "\\def\\X{ }\\count9=2 \\immediate\\openout4=w.dat\n",
        "\\one\\immediate\\write4{\\string\\kern1pt}\\one\\one\\count9=3 \\one\\one\n",
        "\\immediate\\openout4=v.dat \\one\\immediate\\closeout4 \\one\n",
        "\\input w.dat \\input v.dat \\par\\showlists\\stop\n",
    ]
    .concat();
    let s = check_files("span-writes", &[("p.tex", pic), ("t.tex", &text)], "pic");
    // drawn for each number, and where the stream has no file
    assert_eq!(stat(&s, "hits"), 4, "{s}");
}

#[test]
fn a_picture_with_a_link_target_is_replayed_until_a_page_has_the_name() {
    // (a `\label` in a picture, with hyperref) once a page has placed the
    // name, `\pdfdest` leaves nothing and warns
    let pic = "\\begin{pic}\\pdfdest name{a} xyz\n\\vrule width3pt\n\\end{pic}\n";
    let text = [
        SPAN_PRELUDE,
        "\\pdfoutput=1 \\pdfcompresslevel=0 \\pdfobjcompresslevel=0\n",
        "\\setbox1\\vbox{\\one\\one\\one\\par}\\showbox1\n",
        "\\setbox2\\vbox{\\pdfdest name{a} fit\\hbox{}}\\shipout\\box2\n",
        "\\setbox1\\vbox{\\one\\one\\par}\\showbox1\\stop\n",
    ]
    .concat();
    let s = check_files("span-dest", &[("p.tex", pic), ("t.tex", &text)], "pic");
    assert_eq!(stat(&s, "hits"), 2, "{s}");
}

#[test]
fn a_run_of_refused_pictures_turns_no_other_picture_off() {
    // 70 pictures that add to the page, which is refused, each at its own
    // line; then one in a paragraph, that can be put back
    let refused = "\\begin{pic}\\kern1pt\n\\end{pic}\n".repeat(70);
    let good = "\\begin{pic}\\vrule width1pt\n\\end{pic}\n";
    let s = check_files(
        "span-refused-run",
        &[
            ("p.tex", good),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    &refused,
                    "\\one\\one\\one\\par\\showlists\\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    assert_eq!(stat(&s, "Page"), 70, "{s}");
    assert_eq!(stat(&s, "hits"), 2, "{s}");
}

#[test]
fn a_picture_is_read_again_once_a_category_code_it_was_read_with_changed() {
    // `?` as itself, then as a character to skip: in the picture's own line,
    // and in the line it reads from a data file
    for (tag, pic) in [
        (
            "cat-line",
            "\\begin{pic}\\count1=4?\\vrule width3pt\n\\end{pic}\n",
        ),
        (
            "cat-read",
            "\\begin{pic}\\openin1=d.dat \\read1 to\\x\\closein1 \\x\\vrule width3pt\n\\end{pic}\n",
        ),
    ] {
        let text = [
            SPAN_PRELUDE,
            "\\setbox1\\vbox{\\one\\one\\catcode`\\?=9 \\one\\one\\par}\\showbox1\\stop\n",
        ]
        .concat();
        let files = [
            ("d.dat", "\\count1=4?%\n"),
            ("p.tex", pic),
            ("t.tex", &text),
        ];
        let s = check_files(tag, &files, "pic");
        assert_eq!(stat(&s, "hits"), 2, "{tag}: {s}");
    }
}

#[test]
fn a_picture_that_scans_its_text_again_is_replayed() {
    // (tikz's `babel` library reads each node's text with `\scantokens`);
    // its line breaks, an `\everyeof`, one in another; a group that ends in
    // another file than it began in, and `\tracingscantokens`, print; the
    // line number there is not one of the picture's
    for (tag, body, hits) in [
        (
            "plain",
            "\\scantokens{\\vrule width3pt \\count1=4?}\\vrule width\\count1 pt",
            3,
        ),
        (
            "lines",
            "\\newlinechar=`! \\scantokens{\\kern1pt!\\kern2pt!}",
            3,
        ),
        ("eof", "\\everyeof{\\kern5pt}\\scantokens{\\kern1pt}", 3),
        (
            "nested",
            "\\scantokens{\\kern1pt\\scantokens{\\hbox{\\kern2pt}}\\kern3pt}",
            3,
        ),
        (
            "warns",
            "\\tracingnesting=1 \\scantokens{\\begingroup}\\endgroup",
            0,
        ),
        ("line", "\\scantokens{\\count1=\\inputlineno}", 0),
        ("traced", "\\tracingscantokens=1 \\scantokens{\\kern1pt}", 0),
    ] {
        let pic = format!("\\begin{{pic}}{body}\n\\end{{pic}}\n");
        let text = [
            SPAN_PRELUDE,
            "\\setbox1\\vbox{\\one\\one\\catcode`\\?=9 \\one\\one\\one\\par}\\showbox1\\stop\n",
        ]
        .concat();
        let s = check_files(
            &format!("span-scan-{tag}"),
            &[("p.tex", &pic), ("t.tex", &text)],
            "pic",
        );
        assert_eq!(stat(&s, "hits"), hits, "{tag}: {s}");
    }
}

/// The calls below define `\reserved@a` before they read it, as LaTeX's
/// `\@ifnextchar` and expl3's `\tl_set:Nn` do; between the calls the
/// document gives it other meanings (BOX-MEMO.md §17).
const RESERVED: &str =
    "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\@=11 \\scrollmode\n\
    \\def\\show{\\message{[\\the\\dimen1|\\the\\count1|\\meaning\\reserved@a|\\meaning\\tmp]}}\n";

#[test]
fn a_meaning_assigned_before_it_is_read_is_not_keyed() {
    // `\def\reserved@a` first: what it held is not an input (its first
    // access is a write), so a call hits whatever the document left there;
    // its new meaning, read later in the call, is the call's own
    let s = check(
        "write-first",
        &[
            RESERVED,
            "\\def\\measure#1{\\def\\reserved@a{#1}\\begingroup\\setbox0\\hbox{\\vrule width\\reserved@a}\
             \\global\\dimen1=\\wd0 \\endgroup}\n\
             \\def\\reserved@a{x}\\measure{1pt}\\show\\def\\reserved@a{yy}\\measure{1pt}\\show\
             \\let\\reserved@a\\relax\\measure{1pt}\\show\\def\\reserved@a{2pt}\\measure{1pt}\\show\
             \\measure{2pt}\\show\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 3, "{s}");
    assert!(stat(&s, "k3_written_first") >= 1, "{s}");
}

#[test]
fn a_target_passed_as_an_argument_is_not_keyed() {
    // expl3's `\tl_set:Nn \l__cmd_tmpa_tl {..}`: the control sequence is
    // matched as an argument, then defined; neither reads its meaning
    let s = check(
        "write-first-arg",
        &[
            RESERVED,
            "\\def\\set#1#2{\\def#1{#2}}\n\
             \\def\\measure#1{\\set\\reserved@a{#1}\\begingroup\\setbox0\\hbox{\\vrule width\\reserved@a}\
             \\global\\dimen1=\\wd0 \\endgroup}\n\
             \\def\\reserved@a{x}\\measure{1pt}\\show\\def\\reserved@a{yy}\\measure{1pt}\\show\
             \\let\\reserved@a\\relax\\measure{1pt}\\show\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn a_meaning_read_before_it_is_assigned_is_keyed() {
    // `\ifx\reserved@a\relax` reads it before the `\def`, and an `\edef`
    // reads its target in its own body: both keep the meaning in the key,
    // so a call after a change is a miss (and the logs agree)
    let s = check(
        "read-first",
        &[
            RESERVED,
            "\\def\\measure#1{\\ifx\\reserved@a\\relax\\gdef\\tmp{R}\\else\\gdef\\tmp{M}\\fi\\def\\reserved@a{#1}\
             \\begingroup\\setbox0\\hbox{\\vrule width\\reserved@a}\\global\\dimen1=\\wd0 \\endgroup}\n\
             \\let\\reserved@a\\relax\\measure{1pt}\\show\\let\\reserved@a\\relax\\measure{1pt}\\show\
             \\def\\reserved@a{x}\\measure{1pt}\\show\\let\\reserved@a\\relax\\measure{1pt}\\show\n\
             \\def\\measure#1{\\edef\\tmp{\\tmp#1}\\begingroup\\setbox0\\hbox{\\vrule width 1pt}\
             \\global\\dimen1=\\wd0 \\endgroup}\n\
             \\def\\tmp{a}\\measure{b}\\show\\def\\tmp{a}\\measure{b}\\show\\def\\tmp{c}\\measure{b}\\show\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 3, "{s}");
}

#[test]
fn a_meaning_an_endgroup_brings_back_is_keyed() {
    // a local `\def` in a group of the call's own is undone at its
    // `\endgroup`: the read after it sees what the document left, which is
    // then an input of the call
    let s = check(
        "restored",
        &[
            RESERVED,
            "\\def\\measure#1{\\begingroup\\def\\reserved@a{#1}\\endgroup\
             \\begingroup\\setbox0\\hbox{\\vrule width\\reserved@a}\\global\\dimen1=\\wd0 \\endgroup}\n\
             \\def\\reserved@a{1pt}\\measure{9pt}\\show\\measure{9pt}\\show\
             \\def\\reserved@a{2pt}\\measure{9pt}\\show\\measure{9pt}\\show\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn a_register_a_group_assigns_first_is_not_keyed() {
    // color's `\c@lor@arg`: `\dimen@` as scratch space in a group. What the
    // register held at the call (in framed.sty, the space left on the page)
    // is not an input: the call hits whatever that is. Classic and sparse
    // registers of each type
    let s = check(
        "register-write-first",
        &[
            RESERVED,
            "\\def\\measure#1{\\begingroup\\dimen0=#1\\relax \\skip2=#1 plus 1pt\\relax \\toks1={#1}\\count2=7\
             \\dimen300=#1\\relax \\skip300=#1 minus 1pt\\relax \\toks300={#1}\\count300=8 \
             \\setbox0\\hbox{\\vrule width\\dimen0 height\\dimen300 \\hskip\\skip2 \\hskip\\skip300 \
             \\kern\\the\\toks1 \\kern\\the\\toks300 \\kern\\count2pt\\kern\\count300pt}\\global\\dimen1=\\wd0 \\endgroup}\n\
             \\def\\left#1{\\dimen0=#1pt \\skip2=#1pt \\toks1={#1}\\count2=#1 \
             \\dimen300=#1pt \\skip300=#1pt \\toks300={#1}\\count300=#1 }\n\
             \\def\\after{\\message{[\\the\\dimen0,\\the\\skip2,\\the\\toks1,\\the\\count2,\\the\\dimen300,\\the\\skip300,\\the\\toks300,\\the\\count300]}}\n\
             \\left1\\measure{2pt}\\show\\after\\left2\\measure{2pt}\\show\\after\\left3\\measure{2pt}\\show\\after\
             \\left4\\measure{2pt}\\show\\after\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 3, "{s}");
}

#[test]
fn a_register_value_an_endgroup_brings_back_is_keyed() {
    // read after the group: what the document left there is an input, by
    // `\the`, by `\advance`, and in a group that assigns it again
    for (i, (write, read)) in [
        ("\\dimen0=9pt ", "\\dimen0"),
        ("\\dimen300=9pt ", "\\dimen300"),
        ("\\skip0=9pt plus 1fil ", "\\skip0"),
        ("\\skip300=9pt plus 1fil ", "\\skip300"),
        ("\\count0=9 ", "\\count0 pt"),
        ("\\count300=9 ", "\\count300 pt"),
        ("\\toks0={9pt}", "\\the\\toks0"),
        ("\\toks300={9pt}", "\\the\\toks300"),
    ]
    .iter()
    .enumerate()
    {
        let reg = write.split(['=']).next().unwrap();
        let set = |n: &str| match reg {
            r if r.starts_with("\\count") => format!("{r}={n} "),
            r if r.starts_with("\\toks") => format!("{r}={{{n}pt}}"),
            // (`\relax`: a glue's scan would expand the call after it)
            r => format!("{r}={n}pt\\relax "),
        };
        let add = if reg.starts_with("\\toks") {
            String::new()
        } else {
            format!("\\begingroup{write}\\endgroup\\begingroup\\advance{reg} by {reg} \\setbox0\\hbox{{\\vrule width {read}}}\\global\\dimen2=\\wd0 \\endgroup")
        };
        for (j, body) in [
            format!("\\begingroup{write}\\endgroup\\begingroup\\setbox0\\hbox{{\\vrule width {read}}}\\global\\dimen1=\\wd0 \\endgroup"),
            // the call's own value in the outer group, the document's after it
            format!("\\begingroup{write}\\begingroup{write}\\endgroup\\setbox0\\hbox{{\\vrule width {read}}}\\global\\dimen1=\\wd0 \\endgroup\
                     \\begingroup\\setbox0\\hbox{{\\vrule width {read}}}\\global\\dimen2=\\wd0 \\endgroup"),
            // a global assignment inside the group stays
            format!("\\begingroup{write}\\global{write}\\endgroup\\begingroup\\setbox0\\hbox{{\\vrule width {read}}}\\global\\dimen1=\\wd0 \\endgroup"),
            add,
        ]
        .iter()
        .enumerate()
        .filter(|(_, b)| !b.is_empty())
        {
            let (one, two) = (set("1"), set("2"));
            let s = check(
                &format!("register-restored-{i}-{j}"),
                &[
                    RESERVED,
                    &format!(
                        "\\def\\measure{{{body}}}\\def\\one{{\\measure\\show\\message{{[\\the\\dimen2]}}}}\n\
                         {one}\\one{one}\\one{two}\\one{two}\\one{one}\\one\\end\n"
                    ),
                ]
                .concat(),
            );
            assert!(stat(&s, "hits") >= 2, "{i} {j}: {s}");
        }
    }
}

#[test]
fn a_macro_only_saved_or_named_is_not_keyed() {
    // pgf: a picture keeps `\pgfsyssoftpath@lastmoveto` by a `\let`, puts it
    // back by another, and names the node it defines by `\noexpand` and
    // `\csname`. Which macros they held is not an input, and the call leaves
    // each document's own `\last` there
    let s = check(
        "macro-saved",
        &[
            RESERVED,
            "\\def\\measure#1{\\begingroup\\let\\kept\\last \\gdef\\last{own}\\setbox0\\hbox{\\vrule width #1}\
             \\global\\dimen1=\\wd0 \\global\\let\\last\\kept \
             \\edef\\set{\\noexpand\\gdef\\expandafter\\noexpand\\csname node\\endcsname}\\set{#1}\\endgroup}\n\
             \\def\\go#1{\\def\\last{#1}\\def\\node{before #1}\\measure{2pt}\\show\\message{[\\last,\\node]}}\n\
             \\go{a}\\go{b}\\go{c}\\go{d}\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 3, "{s}");
}

#[test]
fn macros_copied_to_each_other_in_turn_are_kept_once() {
    // forty rounds: a list of copies that doubled at each would never end
    let s = check(
        "macro-copied-in-turn",
        &[
            RESERVED,
            "\\count5=0 \\def\\turn{\\let\\a\\b \\let\\b\\a \\advance\\count5 by 1 \\ifnum\\count5<40 \\let\\next\\turn \\else\\let\\next\\relax \\fi\\next}\n\
             \\def\\measure#1{\\begingroup\\count5=0 \\def\\a{}\\turn\\setbox0\\hbox{\\vrule width \\a}\\global\\dimen1=\\wd0 \\endgroup}\n\
             \\def\\go#1{\\def\\b{#1pt}\\measure{2pt}\\show}\n\
             \\go1\\go1\\go2\\go2\\go1\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn a_saved_macro_that_is_read_is_keyed() {
    let width = |w: &str| format!("\\setbox0\\hbox{{\\vrule width {w}}}\\global\\dimen1=\\wd0 ");
    for (i, body) in [
        format!("\\let\\kept\\last {}", width("\\kept")),
        // a copy of the copy, whose own source changed since
        format!(
            "\\let\\kept\\last \\let\\again\\kept \\def\\kept{{9pt}}{}",
            width("\\again")
        ),
        // put back, then read
        format!(
            "\\let\\kept\\last \\def\\last{{9pt}}\\let\\last\\kept {}",
            width("\\last")
        ),
        // the copy comes back at an `\endgroup`
        format!(
            "\\let\\kept\\last \\begingroup\\def\\kept{{9pt}}\\endgroup{}",
            width("\\kept")
        ),
        // the source read, then assigned, before the copy is read
        format!(
            "\\let\\kept\\last {}\\def\\last{{9pt}}{}",
            width("\\last"),
            width("\\kept")
        ),
        // assigned another copy, then put back by an `\endgroup`
        format!(
            "\\let\\kept\\last \\begingroup\\let\\last\\two\\let\\again\\last\\endgroup{}",
            width("\\kept")
        ),
        // the name of the copy was read before
        format!("\\kept\\let\\kept\\last {}", width("\\kept")),
        // compared, not expanded
        format!(
            "\\let\\kept\\last \\ifx\\kept\\two {}\\else{}\\fi",
            width("3pt"),
            width("4pt")
        ),
        format!("\\edef\\x{{\\noexpand\\last}}{}", width("\\x")),
        width("\\csname last\\endcsname"),
    ]
    .iter()
    .enumerate()
    {
        let s = check(
            &format!("macro-saved-read-{i}"),
            &[
                RESERVED,
                &format!(
                    "\\def\\kept{{}}\\def\\two{{2pt}}\\def\\measure{{\\begingroup{body}\\endgroup}}\n\
                     \\def\\go#1{{\\def\\last{{#1pt}}\\measure\\show}}\n\
                     \\go1\\go1\\go2\\go2\\go1\\end\n"
                ),
            ]
            .concat(),
        );
        assert!(stat(&s, "hits") >= 2, "{i}: {s}");
    }
}

/// `\measure`, as pgf numbers its pictures, then `more` with the new name
/// in `\id`: the calls replayed with the number moved, of four at 10, 11,
/// 12, 40 and two around 99 and 100.
fn numbered(tag: &str, more: &str) -> (u64, String) {
    let s = check(
        &format!("numbered-{tag}"),
        &[
            RESERVED,
            "\\countdef\\serial=300 \\countdef\\other=301 \\serial=10 \\def\\held{}\\def\\last{}\\def\\old{pid11}\n\
             \\def\\measure{\\begingroup\\global\\advance\\serial by 1 \\edef\\id{pid\\the\\serial}\
             \\xdef\\last{\\id}\\ifx\\last\\id\\else\\errmessage{bad}\\fi\\setbox0\\hbox{\\vrule width 2pt}\
             \\global\\dimen1=\\wd0 ",
            more,
            "\\endgroup}\n\
             \\def\\after{\\show\\message{[\\the\\serial,\\meaning\\last,\\meaning\\held]}}\n\
             \\measure\\after\\measure\\after\\measure\\after\\global\\serial=40 \\measure\\after\n\
             \\serial=98 \\measure\\after\\measure\\after\\edef\\x{\\last}\\message{\\x}\\end\n",
        ]
        .concat(),
    );
    (stat(&s, "moved"), s)
}

#[test]
fn a_call_that_only_numbers_something_replays_at_another_number() {
    // 11, 12, 40 and 98 (whose number after it is 99); 99 becomes 100
    let (n, s) = numbered("plain", "");
    assert_eq!(n, 4, "{s}");
    // the name copied again, and by a `\let`
    let (n, s) = numbered("copied", "\\xdef\\held{\\last}");
    assert_eq!(n, 4, "{s}");
    numbered("let", "\\global\\let\\held\\last ");
    // twice in one call
    let (n, s) = numbered(
        "twice",
        "\\global\\advance\\serial by 1 \\edef\\id{(\\the\\serial)}\\xdef\\held{\\id}",
    );
    assert_eq!(n, 3, "{s}");
}

#[test]
fn a_call_that_reads_its_number_never_replays_at_another() {
    for (tag, more) in [
        ("tested", "\\ifnum\\serial>11 \\global\\dimen1=3pt \\fi"),
        (
            "typeset",
            "\\setbox0\\hbox{\\the\\serial}\\global\\dimen1=\\wd0 ",
        ),
        ("compared", "\\ifx\\last\\old \\global\\dimen1=3pt \\fi"),
        (
            "named",
            "\\expandafter\\gdef\\csname at\\id\\endcsname{}\\global\\dimen1=3pt ",
        ),
        (
            "copied-number",
            "\\global\\other=\\serial \\global\\dimen1=\\other sp ",
        ),
        ("local", "\\advance\\serial by 1 "),
        ("printed", "\\message{\\last}"),
    ] {
        let (n, s) = numbered(tag, more);
        assert_eq!(n, 0, "{tag}: {s}");
    }
    // a name from before the call, which keeps its own number
    let s = check(
        "numbered-before",
        &[
            RESERVED,
            "\\countdef\\serial=300 \\serial=10 \\edef\\kept{pid\\the\\serial}\n\
             \\def\\measure{\\begingroup\\global\\advance\\serial by 1 \\xdef\\last{\\kept}\
             \\setbox0\\hbox{\\vrule width 2pt}\\global\\dimen1=\\wd0 \\endgroup}\n\
             \\def\\after{\\show\\message{[\\the\\serial,\\meaning\\last]}}\n\
             \\measure\\after\\measure\\after\\measure\\after\\end\n",
        ]
        .concat(),
    );
    assert_eq!(stat(&s, "moved"), 0, "{s}");
}

#[test]
fn a_saved_name_that_is_no_macro_now_is_a_miss() {
    // kept, put back and named as above, but `\last` holds a macro, then a
    // primitive, a character, nothing, and a macro again
    check(
        "macro-saved-kind",
        &[
            RESERVED,
            "\\def\\measure{\\begingroup\\let\\kept\\last \\gdef\\last{own}\\setbox0\\hbox{\\vrule width 2pt}\
             \\global\\dimen1=\\wd0 \\global\\let\\last\\kept \\endgroup\
             \\begingroup\\edef\\x{\\noexpand\\last}\\ifcsname last\\endcsname\\setbox0\\hbox{\\vrule width 5pt}\
             \\global\\dimen2=\\wd0 \\fi\\endgroup}\n\
             \\def\\after{\\show\\message{[\\meaning\\last,\\the\\dimen2]}\\dimen2=0pt }\n\
             \\def\\last{a}\\measure\\after\\let\\last\\relax\\measure\\after\\let\\last=x\\measure\\after\
             \\let\\last\\nothing\\measure\\after\\def\\last{b}\\measure\\after\\end\n",
        ]
        .concat(),
    );
}

#[test]
fn an_argument_that_turns_outer_is_a_miss() {
    // `\x`, an argument of `\set` inside the call, is read only as a token:
    // the key holds that it is not `\outer` (nor `#`, `&`, `\if`, `\fi`).
    // Once it is, matching `\set`'s argument is an error, so that call must
    // not be replayed
    let s = check(
        "token-outer",
        &[
            RESERVED,
            "\\def\\set#1{\\def\\tmp{#1}}\n\
             \\def\\measure#1{\\set\\x\\begingroup\\setbox0\\hbox{\\vrule width #1}\
             \\global\\dimen1=\\wd0 \\endgroup}\n\
             \\let\\x\\relax\\measure{1pt}\\show\\measure{1pt}\\show\\def\\x{}\\measure{1pt}\\show\
             \\outer\\def\\x{}\\measure{1pt}\\show\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
    assert!(stat(&s, "k3_tokens") >= 1, "{s}");
}

#[test]
fn a_token_that_turns_into_a_parameter_is_a_miss() {
    // `\x` in a body that is not expanded is read only as a token: the key
    // holds that it is not a `#` (nor `\outer`, `&`, `\if`, `\fi`). Once it
    // is one, `\def` takes it as a parameter (an error here), so that call
    // must not be replayed. changes/throughput.ch [7] read the body's tokens
    // in place, unseen by the recording: with that, this log differs. (The
    // `\vbox` of a paragraph after the error: no call is offered until a
    // paragraph's end sets `error_count` back to 0)
    let s = check(
        "token",
        &[
            RESERVED,
            "\\def\\measure#1{\\def\\tmp{\\x #1}\\begingroup\\setbox0\\hbox{\\vrule width 1pt}\
             \\global\\dimen1=\\wd0 \\endgroup}\n\
             \\let\\x\\relax\\measure{1}\\show\\measure{1}\\show\\let\\x=#\\measure{1}\\show\
             \\setbox9\\vbox{\\indent\\par}\\let\\x\\relax\\measure{1}\\show\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
    assert!(stat(&s, "k3_tokens") >= 1, "{s}");
}

#[test]
fn a_meaning_defined_twice_at_the_call_level_is_not_keyed() {
    // `\@ifnextchar`'s shape, twice in one call: the first `\def` frees
    // what `\reserved@a` held (the free list then begins with its nodes),
    // and the second's token list is made of them, at the old address. A
    // read after that finds the call's own meaning, not the old one come
    // back: no `\endgroup` of the call could bring it back
    let s = check(
        "write-twice",
        &[
            RESERVED,
            "\\def\\measure#1{\\def\\reserved@a{#1}\\def\\reserved@a{#1}\
             \\begingroup\\setbox0\\hbox{\\vrule width\\reserved@a}\\global\\dimen1=\\wd0 \\endgroup}\n\
             \\def\\reserved@a{x}\\measure{1pt}\\show\\def\\reserved@a{yy}\\measure{1pt}\\show\
             \\def\\reserved@a{zzz}\\measure{1pt}\\show\\def\\reserved@a{2pt}\\measure{1pt}\\show\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 3, "{s}");
}

#[test]
fn a_formula_before_a_replayed_call_is_not_state() {
    // (lane AUDIT-MATH) a call that typesets a formula leaves
    // `mlist_to_hlist`'s style, size, mu and penalties as its formula ended;
    // a replay leaves the last formula's before it. Every conversion sets
    // them before it reads them, so the full verifier holds them dead, as
    // it holds `cur_mlist`
    let Some((files, fonts)) = math_fonts() else {
        common::no_texlive();
        return;
    };
    let s = check_with(
        "math-scratch",
        &[
            "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\$=3 \\catcode`\\^=7 \\scrollmode\n",
            fonts,
            "\\def\\measure{\\begingroup\\setbox0\\hbox{$x^2$}\\global\\dimen1=\\wd0 \\endgroup}\n\
             \\long\\def\\one#1{#1\\global\\dimen1=0pt \\measure\\message{[\\the\\dimen1]}}\n\
             \\one{}\\one{}\\one{\\setbox3\\hbox{$\\scriptscriptstyle u$}}\n\
             \\one{\\setbox3\\vbox{\\hsize=100pt \\noindent$a$\\par}}\\one{\\setbox3\\hbox{$\\scriptstyle u$}}\\end\n",
        ]
        .concat(),
        &files,
    );
    assert!(stat(&s, "hits") >= 3, "{s}");
}

#[test]
fn boxes_set_at_the_calls_level_replay() {
    // (lane FANCYHDR) fancyhdr's head and foot run `\normalsize` at the
    // call's own level, whose `\size@update` sets `\strutbox` there: a box
    // that outlives the call. Taken by value at the end of the call (after
    // its own changes to it: `\wd`, an inner `\setbox` undone, a second
    // `\setbox`), it is made again by the replay, and what reads it after
    // the call -- in the same box and after it, `\showbox` -- sees the
    // normal path's box
    let s = check(
        "outer-box",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0\n\
         \\setbox8\\hbox{\\vrule width 9pt}\n\
         \\def\\measure#1{\\setbox8\\hbox{\\vrule height 7pt depth 3pt width 0pt}\\wd8=#1\
         \\begingroup\\setbox8\\hbox{\\kern1pt}\\endgroup\\vrule width\\wd8\\copy8\
         \\setbox7\\hbox{\\kern 2pt\\vrule}\\setbox7\\hbox{\\kern 3pt\\vrule\\penalty5}\\unhcopy7 }\n\
         \\def\\one#1{\\setbox1\\hbox{\\measure{#1}\\vrule height\\ht8 depth\\dp8\\showbox8 \\showbox7 }\\showbox1 \\showbox8 \\showbox7 }\n\
         \\one{1pt}\\one{1pt}\\one{1pt}\\one{2pt}\\one{2pt}\\one{1pt}\\end\n",
    );
    assert!(stat(&s, "hits") >= 3, "{s}");
}

#[test]
fn a_call_whose_command_reads_a_parameter_after_it_never_replays() {
    // (lane AUDIT-MATH) a body ending in `\\let#1= ` (expl3's
    // `\\cs_set_eq:NN`) leaves `\\let` to read its source after the call:
    // here a parameter of the macro the call is in, whose `out_param`
    // pushes the argument's list at the level the body had. Before, the
    // recording did not see the read past it and kept `a`; the next call
    // replayed `\\let\\x=a` and left `b` to be typeset
    let s = check(
        "read-past-param",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure#1{\\let#1= }\\def\\caller#1{\\measure\\x#1}\n\
         \\def\\show{\\message{[\\meaning\\x]}\\let\\x\\relax}\\let\\x\\relax\n\
         \\caller a\\show\\caller b\\show\\caller c\\show\\end\n",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
    assert_eq!(stat(&s, "Level"), 1, "{s}");
}

#[test]
fn boxes_at_the_calls_level_not_its_own_never_replay() {
    // a box left at the call's level that is not the call's alone: one
    // moved out of a register it did not make (`\\box9`, a hole), one whose
    // glue is a register's (`\\hskip\\skip3` shares the specification).
    // Each is abandoned, and nothing replays
    let s = check(
        "outer-box-shared",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0 \\skip3=4pt plus 1pt\n\
         \\def\\measure#1{\\setbox8\\box9 \\kern#1\\relax}\n\
         \\def\\one{\\setbox9\\hbox{\\vrule width 2pt}\\setbox1\\hbox{\\measure{1pt}\\showbox8 }\\showbox1 }\n\
         \\one\\one\\one\n\
         \\def\\measure#1{\\setbox8\\hbox{\\hskip\\skip3 \\kern#1}}\n\
         \\def\\one{\\setbox1\\hbox{\\measure{1pt}\\showbox8 }\\showbox1 }\n\
         \\one\\one\\one\\end\n",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

#[test]
fn a_box_the_call_moved_out_again_leaves_its_register_void() {
    // (§27) graphics' `\\rotatebox`: `\\box8` voids the register behind
    // `eq_define`'s back. The call leaves it void to the end of the group it
    // is in, which gives back the box of before the call (or none): with a
    // box there, void, set at this level or another, moved out in a group
    // of the call's, set and moved twice, and called inside another call
    let s = check(
        "outer-box-gone",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0\n\
         \\def\\measure#1{\\setbox8\\hbox{\\kern#1}\\begingroup\\setbox8\\hbox{\\kern2pt\\box8 }\\box8 \\endgroup\
         \\setbox7\\hbox{\\kern3pt}\\box7 \\setbox7\\hbox{\\kern#1}\\unhbox7 }\n\
         \\def\\one{\\setbox1\\hbox{\\measure{1pt}\\showbox8 \\showbox7 \\setbox8\\hbox{\\kern5pt}\\measure{1pt}\\showbox8 {\\measure{1pt}\\showbox7 }\\showbox8 }\\showbox1 \\showbox8 \\showbox7 }\n\
         \\one\\one\\setbox8\\hbox{\\kern9pt}\\one\\one\\setbox7\\hbox{\\kern8pt}\\one{\\one\\showbox8 }\\one\\end\n",
    );
    assert!(stat(&s, "hits") >= 6, "{s}");
}

#[test]
fn a_call_that_ends_its_paragraph_never_replays() {
    // (lane AUDIT-GROUPS, #2268) `\\par\\noindent` in a call made in an
    // empty paragraph: `end_graf` pops the paragraph and frees its head,
    // which the next paragraph's `push_nest` takes back from `get_avail`,
    // so the end check found the same list; the `\\parskip` glue went to
    // the enclosing `\\vbox`. On main a replay dropped it
    let s = check(
        "repar",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0 \\parskip=3pt\n\
         \\def\\measure{\\par\\noindent}\n\
         \\def\\one{\\setbox1\\vbox{\\hrule\\noindent\\measure\\vrule width 1pt\\par}\\showbox1 }\n\
         \\one\\one\\one\\end\n",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

#[test]
fn a_box_made_in_a_group_is_not_the_calls_after_it() {
    // (lane FANCYHDR, a hole found on the way) a box register the call sets
    // inside a group gets back its old box when the group ends; read after
    // that (`\\wd0`), it is the box of before the call, an input of the
    // call, which must be keyed as one: the later keys' box 0 is wider,
    // and the call must not replay the first width. Nested groups and
    // e-TeX's sparse registers (above 255) alike
    let s = check(
        "group-box",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure#1{\\begingroup{\\setbox0\\hbox{\\kern1pt}}\\global\\dimen1=\\wd0\
         \\setbox300\\hbox{\\kern2pt}{\\setbox300\\hbox{\\kern3pt}{\\setbox300\\hbox{}}}\\global\\dimen2=\\wd300\
         {\\setbox301\\hbox{\\kern2pt}}\\global\\dimen3=\\wd301 \\endgroup}\n\
         \\def\\show{\\message{[\\the\\dimen1|\\the\\dimen2|\\the\\dimen3]}}\n\
         \\setbox0\\hbox{\\vrule width 1pt}\\setbox301\\hbox{\\vrule width 7pt}\\measure{a}\\show\\measure{a}\\show\\measure{a}\\show\n\
         \\setbox0\\hbox{\\vrule width 5pt}\\measure{a}\\show\\measure{a}\\show\n\
         \\setbox301\\hbox{\\vrule width 8pt}\\measure{a}\\show\\measure{a}\\show\\end\n",
    );
    assert!(stat(&s, "hits") >= 3, "{s}");
}

#[test]
fn everyeof_read_past_the_call_is_not_the_calls() {
    // (#2199) `\\count1=5` reads on past the body for more digits. At the
    // end of `u.tex`, whose last token is the call, e-TeX pushes
    // `\\everyeof` at the input level the body had, so its `7` and
    // `\\relax` looked like the call's own. They are not in its key: once
    // `\\everyeof` is `8\\relax` the call reads 58, not the recorded 57.
    // Such a read is past the call and abandons the recording
    let s = check_with(
        "everyeof",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure{\\global\\count1=5}\\def\\show{\\message{[\\the\\count1]}}\n\
         \\everyeof{7\\relax}\\input u \\show\\input u \\show\\input u \\show\n\
         \\everyeof{8\\relax}\\input u \\show\\input u \\show\\end\n",
        &[("u.tex", b"\\measure\n".to_vec())],
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
    assert!(stat(&s, "Level") >= 1, "{s}");
}

/// TeX Live's `cmr10.tfm`, or `None` (the test then passes with a note).
fn cmr10() -> Option<Vec<u8>> {
    tex_file("cmr10.tfm")
}

/// TeX Live's file `name`, or `None` (the test then passes with a note).
fn tex_file(name: &str) -> Option<Vec<u8>> {
    let bin = flashtex_engine::resolver::find_texlive_bin()?;
    let out = Command::new(bin.join("kpsewhich"))
        .arg(name)
        .output()
        .ok()?;
    std::fs::read(String::from_utf8_lossy(&out.stdout).trim()).ok()
}

/// Files for [`check_with`]: (name, bytes).
type Files = Vec<(&'static str, Vec<u8>)>;

/// Plain TeX's four text-size fonts, as files for [`check_with`], and the
/// lines that load them into families 0-3 at every size.
fn math_fonts() -> Option<(Files, &'static str)> {
    let mut files = vec![];
    for n in ["cmr10.tfm", "cmmi10.tfm", "cmsy10.tfm", "cmex10.tfm"] {
        files.push((n, tex_file(n)?));
    }
    Some((
        files,
        "\\font\\r=cmr10 \\font\\i=cmmi10 \\font\\s=cmsy10 \\font\\e=cmex10\n\
         \\textfont0=\\r \\scriptfont0=\\r \\scriptscriptfont0=\\r\n\
         \\textfont1=\\i \\scriptfont1=\\i \\scriptscriptfont1=\\i\n\
         \\textfont2=\\s \\scriptfont2=\\s \\scriptscriptfont2=\\s\n\
         \\textfont3=\\e \\scriptfont3=\\e \\scriptscriptfont3=\\e\n",
    ))
}

#[test]
fn protrusion_around_a_replayed_call_is_the_normal_paths() {
    // (lane FANCYHDR) pdfTeX's protrusion keeps the character `char_pw`
    // last looked at (`last_leftmost_char`, `last_rightmost_char`). A call
    // that breaks a paragraph with protrusion on (fancyhdr's head: its
    // `\\parbox`es under microtype) leaves them set; a replay does not.
    // Every read is right after a `char_pw` on the same path (`total_pw`
    // then try_break's margin-kern variations; post_line_break's margin
    // kerns), so they are the verifier's scratch. The paragraphs broken
    // before and after the call, with protrusion and expansion, must be
    // the normal path's, and the whole state otherwise agree
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let s = check_with(
        "protrusion",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=1000 \\tracingonline=0 \\pdfoutput=1\n\
         \\font\\f=cmr10 \\f \\rpcode\\f`.=700 \\lpcode\\f`A=600 \\rpcode\\f`d=200\n\
         \\efcode\\f`A=1000 \\efcode\\f`d=1000 \\pdffontexpand\\f 30 30 10 autoexpand\n\
         \\pdfprotrudechars=2 \\pdfadjustspacing=2 \\parindent=0pt \\tolerance=10000 \\hsize=80pt\n\
         \\hbadness=10000 \\vbadness=10000 \\hfuzz=16383pt \\vfuzz=16383pt\n\
         \\def\\body#1{\\hsize=45pt A word and A word. #1 And A word.\\par}\n\
         \\setbox9\\vbox{\\body{x}\\body{yy}}\n\
         \\def\\measure#1{\\begingroup\\setbox0\\vbox{\\body{#1}}\\global\\dimen1=\\ht0 \\endgroup}\n\
         \\def\\one#1{\\setbox1\\vbox{A b dd. A c dd.\\par\\measure{#1}A d and A word dd. A b.\\par}\\showbox1 \\message{[\\the\\dimen1]}}\n\
         \\one{x}\\one{x}\\one{x}\\one{yy}\\one{x}\\end\n",
        &[("cmr10.tfm", tfm)],
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

/// Lines whose glue setting pdfTeX's `hpack` leaves unset (`\tight`: font
/// expansion is on, and the line is too wide by so little that the expansion
/// rounds to 0), after calls that can be replayed. Such a line shows what its
/// node held before, which a replay changes.
fn lines_with_unset_glue() -> String {
    let mut src = String::from(
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=1000 \\parindent=0pt \\vsize=16000pt\n\
         \\tolerance=10000 \\hbadness=10000 \\hfuzz=9pt\n\
         \\font\\f=cmr10 \\f \\pdffontexpand\\f 30 30 10 autoexpand \\pdfadjustspacing=2\n\
         \\def\\text{some words that a paragraph breaks into a few lines of text, and a few more of them.}\n\
         \\def\\measure#1{\\begingroup\\setbox0\\vbox{\\hsize=#1 \\text\\par}\\global\\dimen1=\\ht0 \\endgroup}\n\
         \\def\\tight{\\setbox0\\hbox{Words on one line.}\\setbox0\\vbox{\\hsize=\\wd0 \\advance\\hsize by -1sp \\unhbox0 \\par}\\showbox0 }\n",
    );
    // (the paragraphs left on the page use up the memory never used yet, so
    // that the lines after them are made of freed nodes)
    for i in 0..40 {
        src.push_str(&format!(
            "\\measure{{{}pt}}\\setbox4\\vbox{{\\hsize={}pt \\text\\par}}\\text\\par\\tight\n",
            90 + 20 * (i % 2),
            100 + 7 * i
        ));
    }
    src + "\\end\n"
}

/// The preview sets such a line without stretch or shrink
/// (changes/unsetglue.ch).
#[test]
fn a_line_whose_glue_pdftex_leaves_unset_does_not_show_a_replay() {
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    ENV.with(|e| e.borrow_mut().push(("FLASHTEX_PREVIEW", "1")));
    let s = check_with(
        "unset-glue",
        &lines_with_unset_glue(),
        &[("cmr10.tfm", tfm)],
    );
    assert!(stat(&s, "hits") >= 30, "{s}");
}

/// The command line leaves it as pdfTeX does, so a run that replayed a call
/// before one starts over without replays (`capacity::note_unset`).
#[test]
fn a_command_line_run_that_reads_unset_glue_after_a_replay_starts_over() {
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let d = scratch("unset-glue-export");
    std::fs::write(d.join("cmr10.tfm"), tfm).unwrap();
    std::fs::write(d.join("t.tex"), lines_with_unset_glue()).unwrap();
    let run = |mode| run_spans(&d, mode, "measure", "");
    let off = run("off");
    let on = run("on");
    assert!(!off.err.contains("running again"), "{}", off.err);
    assert!(
        on.err.contains(flashtex_engine::capacity::READ_UNSET),
        "{}",
        on.err
    );
    assert!(off.log == on.log, "the run made again is not pdfTeX's");
    // (the rule is needed: the first run alone shows the replay)
    ENV.with(|e| e.borrow_mut().push(("FLASHTEX_MEM_RERUN", "0")));
    assert!(off.log != run("on").log);
}

/// (lane TESTGAPS2, #1977's loops [5]-[7]) `\measure`'s body reads `\foo`
/// in place (changes/throughput.ch) in the way `read` says, after
/// `defs`; three calls, then `\foo` becomes `\outer`, which makes the
/// fourth call's reading of it an error ("Forbidden control sequence
/// found while scanning ..."). A replay that kept the recording would
/// skip the error: the log with BOX-MEMO on would lack it. `\foo` is in
/// the key only because #1977 has those loops stand aside while a
/// recording is in progress; calls 2 and 3 replay, call 4 misses.
fn an_outer_control_sequence_read_in_place(tag: &str, defs: &str, read: &str) {
    let s = check(
        tag,
        &format!(
            "\\catcode`\\{{=1 \\catcode`\\}}=2 \\catcode`\\#=6 \\scrollmode\n\
             \\def\\foo{{}}{defs}\n\
             \\def\\measure#1{{\\begingroup\\setbox0\\hbox{{{read}\\vrule width #1}}\
             \\global\\dimen1=\\wd0 \\endgroup}}\n\
             \\measure{{1pt}}\\message{{[\\the\\dimen1]}}\\measure{{1pt}}\\message{{[\\the\\dimen1]}}\
             \\measure{{1pt}}\\message{{[\\the\\dimen1]}}\n\
             \\outer\\def\\foo{{}}\n\
             \\measure{{1pt}}\\message{{[\\the\\dimen1]}}\\end\n"
        ),
    );
    assert!(stat(&s, "recordings") >= 1, "{tag}: {s}");
    assert_eq!(stat(&s, "hits"), 2, "{tag}: {s}");
}

#[test]
fn an_outer_control_sequence_in_a_delimited_argument_is_in_the_key() {
    // [5]: `macro_call`'s delimited parameter, matched in place. The
    // loop starts after the argument's first stored token, which
    // `get_token` reads as before; so `\foo` comes second.
    an_outer_control_sequence_read_in_place("outer-delimited", "\\def\\eat#1.{}", "\\eat x\\foo.");
}

#[test]
fn an_outer_control_sequence_in_a_braced_argument_is_in_the_key() {
    // [6]: `macro_call`'s undelimited argument, a group copied in place
    an_outer_control_sequence_read_in_place("outer-braced", "\\def\\eat#1{}", "\\eat{\\foo}");
}

#[test]
fn an_outer_control_sequence_in_a_definition_is_in_the_key() {
    // [7]: `scan_toks`'s body of a `\def`, copied in place
    an_outer_control_sequence_read_in_place("outer-def", "", "\\def\\tmp{\\foo}");
}

#[test]
fn a_font_identifier_made_by_a_call_never_replays() {
    // (#2184) `\\font\\b=cmr10` of a font already loaded makes `\\b` the
    // font's identifier (`eqtb[font_id_base+f]`, `font_id_text(f)`, what
    // `\\the\\font` and box displays name) outside `eq_define`; `\\font\\c`
    // between the calls makes it `\\c`. A replay would leave `\\c` where the
    // call makes it `\\b` again, so the recording is abandoned and nothing
    // replays
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let s = check_with(
        "font-id",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0\n\
         \\font\\a=cmr10 \\a\n\
         \\def\\measure#1{\\begingroup\\font\\b=cmr10 \\setbox0\\hbox{\\b #1}\\global\\dimen1=\\wd0 \\endgroup}\n\
         \\def\\show{\\setbox1\\hbox{x}\\showbox1 \\message{[\\expandafter\\string\\the\\font|\\the\\dimen1]}}\n\
         \\measure{x}\\show\\measure{x}\\show\\font\\c=cmr10 \\show\\measure{x}\\show\
         \\font\\c=cmr10 \\measure{x}\\show\\measure{x}\\show\\end\n",
        &[("cmr10.tfm", tfm)],
    );
    // (`0` pins this fix's refusal. A later change that replays `\\font`
    // and sets the identifier itself, #2184's other option, changes it)
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

#[test]
fn a_font_identifiers_name_a_call_prints_is_keyed() {
    // (x-review's lead on #2188) the reader side of #2184: `\\font\\c=cmr10`
    // *outside* the call renames the loaded font's identifier
    // (`font_id_text(f)`) without an `eq_define` the call reads. A call
    // recorded while the name was `\\a` that prints it must not replay
    // after the rename: pdfTeX gives `\\c`. K3 already misses there
    // ("Meanings"), and the printed name is in the key too
    // (`flashtex_bm_print_cs`, #2102)
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let s = check_with(
        "font-id-read",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\font\\a=cmr10 \\a \\def\\x{}\n\
         \\def\\measure#1{\\begingroup\\setbox0\\hbox{}\\xdef\\x{\\expandafter\\string\\the\\font}\\endgroup}\n\
         \\def\\show{\\message{[\\x]}}\\def\\three{\\measure{}\\show\\measure{}\\show\\measure{}\\show}\n\
         \\three\\font\\c=cmr10 \\three\\end\n",
        &[("cmr10.tfm", tfm)],
    );
    // (off and on print the same names: `check_with`) and the calls on
    // each side of the rename replay
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn a_callers_parameter_read_past_the_call_is_not_the_calls() {
    // (#2198) `\\count1=5` reads on past the body for more digits. The
    // `#1` after `\\measure` in the caller pushes the caller's argument at
    // the input level the body had, so its `7` and `\\relax` looked like the
    // call's own. They are not in its key: once the argument is `8\\relax`
    // the count is 58, not the recorded 57. Such a read is past the call
    // and abandons the recording
    let s = check(
        "caller-param",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure{\\global\\count1=5}\\def\\caller#1{\\measure#1}\n\
         \\def\\show{\\message{[\\the\\count1]}}\n\
         \\caller{7\\relax}\\show\\caller{7\\relax}\\show\\caller{7\\relax}\\show\n\
         \\caller{8\\relax}\\show\\caller{8\\relax}\\show\\end\n",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
    assert!(stat(&s, "Level") >= 1, "{s}");
}

#[test]
fn a_replayed_paragraph_in_another_language_matches_the_normal_path() {
    // (#2312, lane AUDIT-HYPH) `line_break` leaves `cur_lang`, `l_hyf`,
    // `r_hyf`, their `init_` copies and e-TeX's `hyph_index` as its
    // paragraph's language set them; a replay leaves the previous call's.
    // Each is written before every read within one command, so the whole
    // state otherwise agrees. The calls alternate two languages (the first
    // with saved hyphenation codes) and hyphen minima; the third and fourth
    // replay the first and second. The measured heights are TeX Live 2026
    // pdfTeX 1.40.29's (`pdftex -ini -etex`, macOS arm64).
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let src = "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\lefthyphenmin=2 \\righthyphenmin=3\n\
         \\savinghyphcodes=1 \\language=1 \\patterns{1a1 1e1 1i1}\n\
         \\savinghyphcodes=0 \\language=0 \\patterns{a1b}\n\
         \\font\\tenrm=cmr10 \\tenrm \\hyphenchar\\tenrm=`-\n\
         \\def\\measure#1{\\begingroup\\setbox0\\vbox{\\hsize=1pt \\hbadness10000 \\hfuzz16000pt\n\
         \\pretolerance-1 \\hyphenpenalty=0 \\hskip0pt #1}\\global\\dimen1=\\ht0 \\endgroup}\n\
         \\def\\show{\\message{[\\the\\dimen1]}}\n\
         \\measure{abacabab}\\show\n\
         \\language=1 \\lefthyphenmin=1 \\righthyphenmin=1 \\measure{abacabab}\\show\n\
         \\language=0 \\lefthyphenmin=2 \\righthyphenmin=3 \\measure{abacabab}\\show\n\
         \\language=1 \\lefthyphenmin=1 \\righthyphenmin=1 \\measure{abacabab}\\show\n\
         \\end\n";
    let s = check_with("language", src, &[("cmr10.tfm", tfm.clone())]);
    assert!(stat(&s, "hits") >= 2, "{s}");
    // the heights pdfTeX measures: language 0 breaks the word once, language
    // 1 at every vowel
    let d = scratch("language-oracle");
    std::fs::write(d.join("cmr10.tfm"), tfm).unwrap();
    std::fs::write(d.join("t.tex"), src).unwrap();
    let log = run_spans(&d, "on", "measure", "").log.replace('\n', "");
    assert!(
        log.contains("[13.88889pt] [42.36104pt] [13.88889pt] [42.36104pt]"),
        "{log}"
    );
}

#[test]
fn a_watermark_behind_every_page_replays() {
    // `\DraftwatermarkStdMark` in miniature, where draftwatermark calls it:
    // in the output routine, in a box that `\put` then places, whose
    // `\unskip` takes back glue from before it. `\rotatebox` and
    // `\scalebox` set boxes 0 and 2 at the call's level and move them out
    // again. Every page has the same one; another text is another call
    let s = check(
        "watermark",
        &[
            PRELUDE,
            r"\pdfoutput=1 \hsize=100pt \vsize=90pt \topskip=0pt \maxdepth=2pt \parindent=0pt
\def\rotate#1{\setbox0\hbox{{#1}}\begingroup\dimen0=\wd0 \setbox0\hbox{\kern\dimen0 \raise1pt\hbox{\pdfsave\pdfsetmatrix{0 1 -1 0}\box0 \pdfrestore}}\ht0=9pt \wd0=5pt \box0 \endgroup}
\def\scale#1{\setbox0\hbox{{#1}}\setbox2\hbox{\pdfsave\pdfsetmatrix{2 0 0 2}\hbox to0pt{\copy0 \hss}\pdfrestore}\ht2=2\ht0 \hbox to2\wd0{\box2 \kern2\wd0 \hss}}
\def\measure#1{\rotate{\scale{\begingroup\pdfliteral{0.9 g}\vrule width #1 height 4pt\endgroup}}}
\def\put#1{\unskip\raise-20pt\hbox to0pt{\kern30pt #1\hss}\ignorespaces}
\def\printwm{\setbox5\hbox{\raise2pt\hbox{\measure{\mark}}}\put{\copy5 }}
\def\mark{9pt}
\output={\shipout\vbox{\hbox{\kern1pt\hskip3pt\printwm  \vrule width\wd5 height\ht5}\box255}\global\advance\count0 1 }
\def\page{\hrule height 20pt \vfil\penalty-10000 }
\page\page\page\page
\def\mark{5pt}\page\page\end
",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 3, "{s}");
}

#[test]
fn whatsits_of_a_call_act_at_its_shipout() {
    // (lane AUDIT-WHATSIT) the shipout-time whatsits a recorded call
    // leaves, replayed: a `\\write` and a `\\special shipout` /
    // `\\pdfliteral shipout` keep their tokens unexpanded and expand them
    // at the shipout with the definitions of then (`\\x` changes after the
    // call); every `\\pdfliteral` mode; a link, a colour push and a
    // `\\pdfsave` begun in the call and ended after it, and the reverse
    // (ended in the call, begun before it); `\\setlanguage` (the list's
    // `clang`); a link in a box the call throws away (its object is made
    // again, `\\pdflastlink` read after the call). Logs and PDFs are the
    // normal path's, and pdfTeX's (TeX Live 2026, by hand)
    let s = check(
        "whatsits",
        &[
            PDF_PRELUDE,
            "\\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0 \\def\\x{X}\n\
             \\pdfobj reserveobjnum \\def\\in{\\pdfstartlink goto page 1 {/Fit}\\vrule width 1pt height 1pt\
             \\pdfcolorstack0 push{0 0 1 rg}\\pdfsave}\\def\\out{\\pdfrestore\\pdfcolorstack0 pop\\pdfendlink}\n\
             \\def\\measure#1{\\out\\write-1{w:\\x:#1}\\special{s:#1}\\special shipout{sl:\\x}\
             \\pdfliteral{0 0 m}\\pdfliteral direct{1 0 m}\\pdfliteral page{2 0 m}\\pdfliteral shipout{\\x}\
             \\pdfcolorstack0 current\\setlanguage3 \\begingroup\\setbox0\\hbox{\\pdfstartlink user{/S/URI/URI(#1)}\\pdfendlink}\\endgroup\
             \\pdfstartlink user{/S/URI/URI(#1)}\\vrule width 2pt height 1pt\\pdfcolorstack0 push{1 0 0 rg}\
             \\pdfsave\\pdfsetmatrix{1 0 0 1}\\kern1pt\\relax}\n\
             \\def\\one#1{\\setbox1\\hbox{\\in\\measure{a}\\message{[\\the\\pdflastlink]}\\out\\vrule width 1pt}\\showbox1 \
             \\def\\x{#1}\\shipout\\box1 \\def\\x{X}}\n\
             \\one{A}\\one{B}\\one{C}\\one{D}\\end\n",
        ]
        .concat(),
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn objects_and_immediate_whatsits_in_a_call_never_replay() {
    // (lane AUDIT-WHATSIT) what a call may not do with pdfTeX's objects and
    // files, in a draw call and in a box it throws away: an annotation, a
    // destination, a thread, an object and a reference to one (reserved
    // outside the call), a form, `\\immediate\\write`, `\\pdfsavepos` in the
    // output, `\\pdflastlink` read: each abandons the recording, and the
    // logs and PDFs are the normal path's
    let bodies = [
        "\\pdfannot width 1pt height 1pt depth 0pt{/Subtype/Text}",
        "\\pdfdest name{d\\the\\count9} xyz",
        "\\pdfthread width 1pt height 1pt depth 0pt name{t}",
        "\\pdfobj{(o)}\\pdfrefobj\\pdflastobj",
        "\\pdfrefobj\\res",
        "\\immediate\\write-1{i:\\x}",
        "\\setbox0\\hbox{\\kern1pt}\\pdfxform0 ",
        "\\pdfstartlink user{/S/URI/URI(h)}\\kern1pt\\pdfendlink\\xdef\\l{\\the\\pdflastlink}",
        "\\pdfsavepos",
        "\\begingroup\\setbox0\\hbox{\\pdfdest num 99 fit\\pdfrefobj\\res}\\global\\dimen1=\\wd0 \\endgroup",
    ];
    for (i, b) in bodies.iter().enumerate() {
        let s = check(
            &format!("objects-{i}"),
            &[
                PDF_PRELUDE,
                "\\def\\x{X}\\pdfobj reserveobjnum \\edef\\res{\\the\\pdflastobj}\n\\def\\measure{",
                b,
                "\\kern1pt\\relax}\n\
                 \\def\\one{\\advance\\count9 1 \\setbox1\\hbox{\\measure}\
                 \\message{[\\the\\pdflastlink|\\the\\pdflastannot|\\the\\pdflastobj|\\the\\pdflastxform]}\\shipout\\box1 }\n\
                 \\one\\one\\one\\one\\pdfobj useobjnum\\res{(r)}\\end\n",
            ]
            .concat(),
        );
        assert_eq!(stat(&s, "hits"), 0, "{b}: {s}");
    }
}

#[test]
fn calls_in_math_groups_compare_their_save_stack() {
    // (lane FANCYHDR) a call in a math group (`{...}` in math mode) of a
    // display, and of a display's `\\eqno` (cleveref's prefix under
    // `\\label` in `equation`). The full verifier walks the save stack
    // group by group as `show_save_groups` does; it took the display's
    // nest level for inline math under a math group, read the `$$` as an
    // `\\eqno` with a saved word, and misread every entry below. (A `\\par`
    // after each: INITEX has no math fonts, which is an error, and no call
    // is offered until a paragraph's end sets `error_count` back to 0)
    let s = check(
        "math-group",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\$=3 \\scrollmode\n\
         \\hsize=100pt \\tracingonline=0\n\
         \\def\\measure#1{\\begingroup\\setbox0\\hbox{\\vrule width #1}\\global\\dimen1=\\wd0 \\endgroup}\n\
         \\def\\one{\\begingroup\\count1=1 $$ {\\measure{2pt}} \\eqno {\\measure{3pt}} $$\\endgroup\\message{[\\the\\dimen1]}}\n\
         \\one\\par\\one\\par\\one\\par\\end\n",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

/// #2211's review (REVIEW-C2 M1): a replay that swaps which control
/// sequence shares which of two equal lists. Normal path: `\IntrR` shares
/// `\IntrSrcX`'s list, `\IntrS` `\IntrSrcY`'s; the replay
/// (FLASHTEX_BOXMEMO_FAULT=swap-let): `\IntrR` shares `\IntrSrcY`'s,
/// `\IntrS` `\IntrSrcX`'s. Both lists have two references in both states,
/// so no word of either differs: only the pairing of each list with itself
/// through `\IntrSrcX` and `\IntrSrcY`, entries neither path wrote, shows
/// it. The full walk finds it; the restricted walk must not hold where the
/// full one does not (FLASHTEX_BOXMEMO_WALK_CHECK=1 aborts if it does).
///
/// The names keep the sources' `eqtb` entries out of the chunks the call
/// writes: `\IntrR` and `\IntrS` hash to 3336 and 3337 (chunk 26 of 128
/// entries), `\IntrSrcX` and `\IntrSrcY` to 6838 and 6839 (chunk 53).
/// With sources next to `\IntrR` (`\IntrX`, 3342) their chunk is written,
/// the restricted walk walks them, and the test cannot fail.
///
/// (The review's own example, a share and a copy swapped, changes a
/// reference count: the shared list has two, the copy one, so the
/// restricted walk already fails there on the count.)
#[test]
fn a_swapped_share_is_found_by_the_restricted_walk_too() {
    swapped_share(
        "swap-let",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\IntrSrcX{abc}\\def\\IntrSrcY{abc}\n\
         \\def\\share#1{\\begingroup\\setbox0\\hbox{#1}\\global\\let\\IntrR\\IntrSrcX\\global\\let\\IntrS\\IntrSrcY\\endgroup}\n\
         \\share{x}\\share{x}\\share{x}\\share{x}\\message{[\\meaning\\IntrR|\\meaning\\IntrS]}\\end\n",
    );
}

/// The same through a box register (#2211: the restricted walk walks every
/// box register). Before each call `\prep` makes `\skip10` and `\skip11`
/// equal fresh glue specifications and `\box150` an `\hbox` of two glue
/// nodes that share them. The call shares them into `\skip20` and
/// `\skip21` and sets `\skip10` and `\skip11` to zero; the replay
/// (FLASHTEX_BOXMEMO_FAULT=swap-glue) shares them the other way round.
/// Each specification has two references in both states (a glue node of
/// the box and one register), and no register holds it but `\skip20` or
/// `\skip21`: only the box's glue nodes, which pair each with itself, show
/// the swap. `\box150`'s `eqtb` entry is 150 entries (1,200 bytes) above
/// `\box0`'s, which the call writes, so it lies in a chunk neither path
/// writes: a restricted walk that leaves it out holds where the full walk
/// does not.
#[test]
fn a_swapped_share_through_a_box_is_found_by_the_restricted_walk_too() {
    swapped_share(
        "swap-glue",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\prep{\\global\\skip10=1pt plus 1fil \\global\\skip11=1pt plus 1fil \\global\\setbox150=\\hbox{\\hskip\\skip10 \\hskip\\skip11}}\n\
         \\def\\share#1{\\begingroup\\setbox0\\hbox{#1}\\global\\skip20=\\skip10 \\global\\skip21=\\skip11 \\global\\skip10=0pt \\global\\skip11=0pt \\endgroup}\n\
         \\prep\\share{x}\\prep\\share{x}\\prep\\share{x}\\prep\\share{x}\\message{[\\the\\skip20|\\the\\skip21]}\\end\n",
    );
}

/// `\share`'s replays with FLASHTEX_BOXMEMO_FAULT=`fault` and
/// FLASHTEX_BOXMEMO_WALK_CHECK=1: with the full walk on every call, and
/// with the restricted one on every call but the first. Both report the
/// swap, and the restricted walk meets it and does not hold.
fn swapped_share(fault: &str, tex: &str) {
    let d = scratch(fault);
    std::fs::write(d.join("t.tex"), tex).unwrap();
    let pool = Path::new(env!("CARGO_MANIFEST_DIR")).join("pdftex.pool");
    let go = |every: &str| {
        let stats = d.join(format!("stats-{every}.txt"));
        let _ = std::fs::remove_file(&stats);
        let out = Command::new(env!("CARGO_BIN_EXE_flashtex-initex"))
            .args(["-ini", "-etex", "\\input t"])
            .current_dir(&d)
            .env("FLASHTEX_POOL", &pool)
            .env("FLASHTEX_RESOLVER", "cwd")
            .env("SOURCE_DATE_EPOCH", "0")
            .env("FORCE_SOURCE_DATE", "1")
            .env("FLASHTEX_BOXMEMO", "verify")
            .env("FLASHTEX_BOXMEMO_NAMES", "share")
            .env("FLASHTEX_BOXMEMO_STATS", &stats)
            .env("FLASHTEX_BOXMEMO_FAULT", fault)
            .env("FLASHTEX_BOXMEMO_FULL_EVERY", every)
            .env("FLASHTEX_BOXMEMO_WALK_CHECK", "1")
            .env_remove("FLASHTEX_BOXMEMO_VERIFY_FAIL")
            .stdin(Stdio::null())
            .output()
            .expect("run flashtex-initex");
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        (
            out.status.code(),
            err,
            std::fs::read_to_string(&stats).unwrap_or_default(),
        )
    };
    // the full walk alone (as before #2211) finds the swap
    let (code, err, s) = go("1");
    assert!(stat(&s, "full_verified") >= 1, "{code:?} {err}\n{s}");
    assert!(
        stat(&s, "full_differences") >= 1,
        "the full walk missed the swap: {err}\n{s}"
    );
    // the restricted walk on every call but the first (whose replay the
    // fault leaves whole): it meets the swap, and must not hold where the
    // full walk does not
    let (code, err, s) = go("1000000000");
    assert!(!err.contains("WALK_CHECK"), "{code:?}: {err}");
    assert_eq!(code, Some(0), "{err}");
    assert!(stat(&s, "full_verified") >= 2, "{err}\n{s}");
    assert!(
        stat(&s, "full_differences") >= 1,
        "the swap went unreported: {err}\n{s}"
    );
    // and it was the restricted walk that met the swap, and did not hold
    assert!(
        err.contains("the restricted walk did not hold"),
        "{err}\n{s}"
    );
}

#[test]
fn a_replay_keeps_the_buffers_and_the_pools_overflows() {
    // (lane AUDIT-OVERFLOW, #2308) a replay puts neither the call's
    // `\csname` name in the buffer nor its `\meaning` in the pool: a call
    // recorded with room to spare was replayed where its normal path stops
    // with `TeX capacity exceeded` (on main: `[survived]`, exit 0)
    let body = "\\setbox0\\hbox{\\vrule width 2pt}\\global\\dimen1=\\wd0 ";
    for (i, (want, src)) in common::capacity_cases("measure", body, 20_000, 6183)
        .into_iter()
        .enumerate()
    {
        let tag = format!("capacity-cap{i}");
        let d = scratch(&tag);
        std::fs::write(d.join("t.tex"), &src).unwrap();
        let off = run_spans(&d, "off", "measure", "");
        assert!(off.log.contains(want), "{tag}: {}", off.log);
        let s = check(&tag, &src);
        assert!(stat(&s, "hits") >= 2, "{tag}: {s}");
    }
}

#[test]
fn a_control_sequence_ending_an_alignment_entry_is_keyed() {
    // (#2183) a control sequence meaning `\\cr` read at `align_state=0`
    // ends the entry: `get_next` inserts the v-template and reads on, and
    // never reaches the exit where a recording notes each control sequence
    // read. Its meaning is part of the key all the same: once `\\x` is
    // `\\cr\\noalign{\\kern5pt}`, the call is another key and the box is
    // 7pt high, not the recorded 2pt
    let s = check(
        "align-cs",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure#1{\\setbox0\\vbox{\\halign{##\\cr #1\\x}}\\global\\dimen1=\\ht0 }\n\
         \\def\\show{\\message{[\\the\\dimen1]}}\n\
         \\let\\x\\cr \\measure{\\vrule height 2pt}\\show\\measure{\\vrule height 2pt}\\show\\measure{\\vrule height 2pt}\\show\n\
         \\def\\x{\\cr\\noalign{\\kern5pt}}\\measure{\\vrule height 2pt}\\show\\measure{\\vrule height 2pt}\\show\\end\n",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn saved_discards_are_never_replayed() {
    // e-TeX's \splitdiscards and \pagediscards move the items the last
    // \vsplit or page break discarded (`disc_ptr`, kept while
    // \savingvdiscards>0) into the current list, and leave none. A call
    // recorded while there were none read nothing its key holds, so it was
    // replayed once there were some: its box kept the recorded height, and
    // the items stayed kept where the normal path takes them.
    let s = check(
        "discards",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode \\savingvdiscards=1\n\
         \\def\\measure#1{\\begingroup\\setbox0\\vbox{#1}\\global\\dimen1=\\ht0 \\endgroup}\n\
         \\def\\show{\\message{[\\the\\dimen1]}}\n\
         \\def\\split{\\setbox1\\vbox{\\hrule height 1pt\\penalty0\\vskip 5pt\\hrule height 1pt}\\setbox2\\vsplit1 to 1pt }\n\
         \\measure{\\splitdiscards}\\show\\measure{\\splitdiscards}\\show\\measure{\\splitdiscards}\\show\n\
         \\split\\measure{\\splitdiscards}\\show\\measure{\\splitdiscards}\\show\n\
         \\vsize=100pt \\maxdepth=0pt \\output={\\measure{\\pagediscards}\\show\\setbox0\\box255 \\deadcycles=0 }\n\
         \\hrule height 1pt\\penalty-10000 \\vskip 7pt\\hrule height 1pt\\penalty-10000\n\
         \\vskip 7pt\\hrule height 1pt\\penalty-10000 \\end\n",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

#[test]
fn a_call_that_starts_an_empty_paragraph_never_replays() {
    // (lane AUDIT-WRITES) `\\noindent\\par` at the call's own vertical level,
    // on an empty list (here a `\\vbox` whose one line `\\lastbox` took
    // back), appends nothing, but `new_graf` sets that list's `prev_graf` to
    // 0 (tex.web §1091) outside `eq_define`, and `\\prevgraf` reads it. On
    // main a replay left the line count: off `[0] [0] [0]`, on `[0] [1] [1]`
    let s = check(
        "prevgraf",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure#1{\\begingroup\\noindent\\par\\endgroup}\n\
         \\def\\one{\\setbox2\\vbox{x\\par\\setbox3\\lastbox\\measure{}\\message{[\\the\\prevgraf]}}}\n\
         \\one\\one\\one\\end\n",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

#[test]
fn line_breaks_pass_scalars_are_dead_between_commands() {
    // (#2447, lane FUZZ-ALIGN) the call's paragraph needs the second pass
    // and the one between the calls does not: the normal path leaves
    // `second_pass` true, the replay leaves it false, and `line_break`
    // sets it again before any read. The full verifier compared it
    let s = check(
        "dead-pass",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\hbadness=10000 \\vbadness=10000 \\hfuzz=16000pt \\pretolerance=100 \\tolerance=10000\n\
         \\def\\measure{\\begingroup\\setbox0\\vbox{\\hsize=20pt \\noindent\\vrule width 15pt\
         \\hskip 0pt plus 1pt\\vrule width 15pt\\par}\\global\\dimen1=\\ht0 \\endgroup}\n\
         \\measure\\message{[\\the\\dimen1]}\n\
         \\setbox1\\vbox{\\hsize=100pt \\parfillskip=0pt plus 1fil \\noindent\\vrule\\par}\n\
         \\measure\\message{[\\the\\dimen1]}\n\
         \\end\n",
    );
    assert!(stat(&s, "hits") >= 1, "{s}");
}

#[test]
fn a_call_that_ends_a_paragraph_is_not_replayed_after_an_error() {
    // (beamer-polish, sound-a in verify mode: `\@oddhead` after an edit
    // that made errors) a call that ends a paragraph -- here in a `\vbox`,
    // beamer's head in its `\parbox`es -- sets `error_count` to 0
    // (`end_graf`), which a replay does not. Recorded at 0, then offered
    // after 99 scrolled errors: replayed, the count stayed at 99 and the
    // next error was the hundredth ("That makes 100 errors"), where the
    // normal path counts it as the first. No call is offered while the
    // count is not 0 (BOX-MEMO.md §17, errors)
    let s = check(
        "error-count",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\hsize=100pt \\parfillskip=0pt plus 1fil \\tolerance=10000 \\hbadness=10000 \\vbadness=10000\n\
         \\hfuzz=16383pt \\vfuzz=16383pt\n\
         \\def\\measure#1{\\begingroup\\setbox0\\vbox{\\noindent\\vrule width #1 height 2pt\\par}\
         \\global\\dimen1=\\ht0 \\endgroup}\n\
         \\def\\errs{\\ifnum\\count9<99 \\advance\\count9 by 1 \\undefinedx\\expandafter\\errs\\fi}\n\
         \\measure{1pt}\\measure{1pt}\\errs\\measure{1pt}\\undefinedx\\message{[\\the\\count9|\\the\\dimen1]}\
         \\measure{1pt}\\end\n",
    );
    assert!(stat(&s, "hits") >= 1, "{s}");
}

#[test]
fn a_call_that_changes_the_noad_before_it_never_replays() {
    // (lane AUDIT-MATH) in the math list a call began in, `\\limits` and
    // `\\nolimits` change the subtype of the operator before the call
    // (tex.web §1159), and a script fills a field of the noad before it
    // (§1176, §1186), with the tail where it was: before, the recording
    // saw no change, and a replay left the operator's limits and the
    // scripts out. No fonts: the null font with 22 parameters is every
    // family's, and boxes stand for the characters
    let s = check(
        "math-tail",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\^=7 \\catcode`\\_=8 \\catcode`\\$=3 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=1000 \\tracingonline=0 \\fontdimen22\\nullfont=1pt \\scriptspace=1pt\n\
         \\def\\x{\\hbox{}}\\def\\one#1{\\setbox1\\hbox{$#1$}\\showbox1 }\n\
         \\def\\measure{\\limits}\n\
         \\one{\\mathop{\\x}\\measure_{\\x}\\x}\\one{\\mathop{\\x}\\measure_{\\x}\\x}\n\
         \\def\\measure{\\nolimits}\n\
         \\one{\\displaystyle\\mathop{\\x}\\measure_{\\x}\\x}\\one{\\displaystyle\\mathop{\\x}\\measure_{\\x}\\x}\n\
         \\def\\measure{^{\\x}}\n\
         \\one{\\x\\measure}\\one{\\x\\measure}\n\
         \\def\\measure{_{\\x\\x}}\n\
         \\one{\\x\\measure}\\one{\\x\\measure}\\end\n",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
    assert_eq!(stat(&s, "Command"), 4, "{s}");
}

#[test]
fn an_italic_correction_after_the_calls_character_never_replays() {
    // (lane AUDIT-MATH) `\\/` appends the italic correction of the
    // character the list ends with (tex.web §1113): one before the call is
    // read, and was not in the key, so `f`'s was replayed after an `x` and
    // in an empty box. After the call's own character it is the call's
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let s = check_with(
        "italic-correction",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=1000 \\tracingonline=0 \\font\\f=cmr10 \\f\n\
         \\def\\one#1{\\setbox1\\hbox{#1\\relax\\measure}\\showbox1 }\n\
         \\def\\measure{\\/}\\one{f}\\one{f}\\one{x}\\one{}\n\
         \\def\\measure{x\\/}\\one{f}\\one{f}\\end\n",
        &[("cmr10.tfm", tfm)],
    );
    assert_eq!(stat(&s, "hits"), 1, "{s}");
    assert_eq!(stat(&s, "Command"), 1, "{s}");
}

#[test]
fn a_call_that_ends_its_paragraph_and_starts_one_never_replays() {
    // (#2449, REVIEW-D's probe on #2223) a call in horizontal mode on an
    // empty paragraph inside a `\\vbox`: `\\par` pops the empty hlist,
    // `\\noindent` sets the vbox's `prev_graf` to 0 (tex.web §1091) and
    // pushes a list whose head `get_avail` hands back, so `nest_ptr`, the
    // mode and `tail` end as they started. On main a replay left the line
    // count: off `[0] [0] [0]`, on `[0] [1] [1]`. (The `\\par` ends the
    // paragraph the call was made in, which main refuses as it comes, by
    // `Command` (#2268), before the end check's `OuterList` could)
    let s = check(
        "outerpar",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure#1{\\par\\noindent}\n\
         \\def\\one{\\setbox2\\vbox{x\\par\\noindent\\prevgraf=1 \\measure{}\\par\\message{[\\the\\prevgraf]}}}\n\
         \\one\\one\\one\\end\n",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
    assert!(stat(&s, "Command") >= 1, "{s}");
}

#[test]
fn a_replay_keeps_main_memorys_overflow() {
    // (#2309) a replay builds none of the call's nodes: a call that makes a
    // box of 20,000 kerns (40,000 words), recorded with room to spare, was
    // replayed where about 18,000 words are left and its normal path stops
    // with `main memory size` (before #2309: `[survived]`, exit 0). `\box1`
    // takes up the words the first calls freed. No entry bounds a call's
    // main memory (`src/capacity.rs`): the replaying run ends with less
    // than an eighth of main memory left, so it is made again without
    // replays, once, and the log is the normal path's
    let src = common::memory_case(
        "measure",
        "\\def\\kloop{\\ifnum\\count3<20000 \\advance\\count3 1 \\kern0.1pt \\expandafter\\kloop\\fi}\n\
         \\def\\measure{\\begingroup\\setbox0\\hbox{\\count3=0 \\kloop}\\global\\dimen1=\\wd0 \\endgroup}",
        "\\count3=0 \\setbox1\\hbox{\\kloop}",
        485,
    );
    let d = scratch("capacity-mem");
    std::fs::write(d.join("t.tex"), &src).unwrap();
    let off = run_spans(&d, "off", "measure", "");
    assert!(off.log.contains(common::MEMORY_FULL), "{}", off.log);
    assert!(!off.err.contains(common::MEMORY_AGAIN), "{}", off.err);
    let on = run_spans(&d, "on", "measure", "");
    assert_eq!(off.log, on.log, "capacity-mem: on differs");
    assert_eq!(off.code, on.code, "{}", on.err);
    // made again once, by the end check: the replay did not overflow
    let again = on.err.matches(common::MEMORY_AGAIN).count();
    assert_eq!(again, 1, "{}", on.err);
    assert!(on.err.contains(common::MEMORY_NEARLY), "{}", on.err);
    assert!(!on.err.contains(common::MEMORY_RAN_OUT), "{}", on.err);
    let verify = run_spans(&d, "verify", "measure", "");
    assert_eq!(off.log, verify.log, "capacity-mem: verify differs");
}

#[test]
fn a_run_that_replayed_and_runs_out_of_main_memory_is_made_again() {
    // (#2309, the ruling's second half) the fourth call has room, so it is
    // replayed, and a replay does not grow `lo_mem_max` by the 40,000 words
    // of the call's kerns, which stay variable-size memory for good. The
    // macros that follow therefore ran out of memory twelve of them later
    // than with BOX-MEMO off (step 487, not 475). The engine now starts
    // over without replays when a run that replayed stops with `main
    // memory size`, so the log is the normal path's
    let src = common::memory_drift_case(
        "measure",
        "\\def\\kloop{\\ifnum\\count3<20000 \\advance\\count3 1 \\kern0.1pt \\expandafter\\kloop\\fi}\n\
         \\def\\measure{\\begingroup\\setbox0\\hbox{\\count3=0 \\kloop}\\global\\dimen1=\\wd0 \\endgroup}",
        "\\count3=0 \\setbox1\\hbox{\\kloop}",
        "\\expandafter\\edef\\csname m\\the\\count1\\endcsname{\\T}",
    );
    let d = scratch("memory-drift");
    std::fs::write(d.join("t.tex"), &src).unwrap();
    let off = run_spans(&d, "off", "measure", "");
    assert!(off.log.contains(common::MEMORY_FULL), "{}", off.log);
    assert!(!off.err.contains(common::MEMORY_AGAIN), "{}", off.err);
    let on = run_spans(&d, "on", "measure", "");
    assert_eq!(off.log, on.log, "log with BOX-MEMO on differs");
    // once: the run made again has no replays, so it is not made a third
    // time, and its overflow is reported once
    let again = on.err.matches(common::MEMORY_AGAIN).count();
    assert_eq!(again, 1, "{}", on.err);
    let full = on.log.matches(common::MEMORY_FULL).count();
    assert_eq!(full, 1, "{}", on.log);
    // the second piece fired (the replaying run overflowed), not the third
    assert!(on.err.contains(common::MEMORY_RAN_OUT), "{}", on.err);
    assert!(!on.err.contains(common::MEMORY_NEARLY), "{}", on.err);
}

#[test]
fn a_run_that_replayed_and_ends_near_main_memorys_end_is_made_again() {
    // (#2309, the ruling's third piece) the case above with its steps
    // stopped at 480, #2309's `memdrift` probe: the normal path runs out of
    // memory at step 475 and so does pdfTeX, but with the fourth call
    // replayed the run reached step 480 with room left (it would have run
    // out at 487) and said `[survived]`, exit 0. Nothing overflowed, so the
    // second piece did not fire. The run ended within an eighth of main
    // memory's end, though, so it is made again without replays, and the
    // log and the exit status are pdfTeX's
    let src = common::memory_drift_case_to(
        "measure",
        "\\def\\kloop{\\ifnum\\count3<20000 \\advance\\count3 1 \\kern0.1pt \\expandafter\\kloop\\fi}\n\
         \\def\\measure{\\begingroup\\setbox0\\hbox{\\count3=0 \\kloop}\\global\\dimen1=\\wd0 \\endgroup}",
        "\\count3=0 \\setbox1\\hbox{\\kloop}",
        "\\expandafter\\edef\\csname m\\the\\count1\\endcsname{\\T}",
        480,
    );
    let d = scratch("memory-near");
    std::fs::write(d.join("t.tex"), &src).unwrap();
    let off = run_spans(&d, "off", "measure", "");
    assert!(off.log.contains(common::MEMORY_FULL), "{}", off.log);
    assert!(!off.log.contains("[survived]"), "{}", off.log);
    assert_eq!(off.code, Some(1), "{}", off.err);
    assert!(!off.err.contains(common::MEMORY_AGAIN), "{}", off.err);
    let on = run_spans(&d, "on", "measure", "");
    assert_eq!(off.log, on.log, "log with BOX-MEMO on differs");
    assert_eq!(on.code, Some(1), "{}", on.err);
    // once: the run made again has no replays, so it is not made a third
    // time, and its overflow is reported once
    let again = on.err.matches(common::MEMORY_AGAIN).count();
    assert_eq!(again, 1, "{}", on.err);
    let full = on.log.matches(common::MEMORY_FULL).count();
    assert_eq!(full, 1, "{}", on.log);
    // the third piece fired (the replaying run survived), not the second
    assert!(on.err.contains(common::MEMORY_NEARLY), "{}", on.err);
    assert!(!on.err.contains(common::MEMORY_RAN_OUT), "{}", on.err);
}

#[test]
fn a_run_made_again_reads_the_files_the_first_attempt_read() {
    // (#2309) the document reads `t.aux` and `t.new`, then writes both, as
    // LaTeX does its `.aux` and `.toc`, and ends near main memory's end. The
    // run made again without replays read what the first attempt had
    // written, a pass ahead of pdfTeX; the files are now put back first:
    // `t.aux` as it was, and `t.new`, which the first attempt made, gone
    let mut src = common::memory_drift_case_to(
        "measure",
        "\\def\\kloop{\\ifnum\\count3<20000 \\advance\\count3 1 \\kern0.1pt \\expandafter\\kloop\\fi}\n\
         \\def\\measure{\\begingroup\\setbox0\\hbox{\\count3=0 \\kloop}\\global\\dimen1=\\wd0 \\endgroup}",
        "\\count3=0 \\setbox1\\hbox{\\kloop}",
        "\\expandafter\\edef\\csname m\\the\\count1\\endcsname{\\T}",
        460,
    );
    let at = src.find("\\def\\kloop").unwrap();
    src.insert_str(
        at,
        "\\def\\try#1{\\openin1=#1 \\ifeof1 \\message{[no #1]}\\else\\closein1 \\input #1 \\fi}\n\
         \\try{t.aux}\\try{t.new}\n\
         \\immediate\\openout1=t.aux \\immediate\\openout2=t.new\n\
         \\immediate\\write1{\\string\\message{[aux written]}}\n\
         \\immediate\\write2{\\string\\message{[new written]}}\n",
    );
    let d = scratch("memory-near-aux");
    std::fs::write(d.join("t.tex"), &src).unwrap();
    let go = |mode: &str| {
        std::fs::write(d.join("t.aux"), "\\message{[aux before]}\n").unwrap();
        let _ = std::fs::remove_file(d.join("t.new"));
        let r = run_spans(&d, mode, "measure", "");
        let files = ["t.aux", "t.new"].map(|f| std::fs::read_to_string(d.join(f)).unwrap());
        (r, files)
    };
    let (off, off_files) = go("off");
    assert!(off.log.contains("[survived]"), "{}", off.log);
    assert!(off.log.contains("[aux before]"), "{}", off.log);
    assert!(off.log.contains("[no t.new]"), "{}", off.log);
    assert!(!off.err.contains(common::MEMORY_AGAIN), "{}", off.err);
    let (on, on_files) = go("on");
    assert!(on.err.contains(common::MEMORY_NEARLY), "{}", on.err);
    assert_eq!(off.log, on.log, "log with BOX-MEMO on differs");
    assert_eq!(off_files, on_files);
    assert!(on_files[0].contains("[aux written]"), "{on_files:?}");
}

#[test]
fn negative_globaldefs_and_a_pending_afterassignment_are_misses() {
    // K6 (BOX-MEMO.md §3): `\globaldefs<0` makes the call's `\global`
    // assignments local (tex.web §1214), like `\globaldefs>0` makes its
    // local ones global; and a pending `\afterassignment` fires inside the
    // call on the normal path (here after its `\setbox`). Each offer is a
    // miss, and the logs agree
    let s = check(
        "k6",
        &[
            PRELUDE,
            "\\n=0 \\measure{5pt}\\show\\n=0 \\measure{5pt}\\show\
             \\w=1pt \\h=1pt {\\globaldefs=-1 \\n=0 \\measure{5pt}\\show\\n=0 \\measure{5pt}\\show}\\show\
             \\def\\after{\\message{[after]}}\\n=0 \\afterassignment\\after\\measure{5pt}\\show\
             \\n=0 \\measure{5pt}\\show\\end\n",
        ]
        .concat(),
    );
    assert_eq!(stat(&s, "Preconditions"), 3, "{s}");
    assert!(stat(&s, "hits") >= 1, "{s}");
}

#[test]
fn a_call_that_selects_a_loaded_font_leaves_no_file_name_to_compare() {
    // (lane AUDIT-MATH) `cur_name` is scratch between commands: `\font` of
    // a font loaded before sets it to that font's name, and a replay after
    // an `\openin` of another name leaves that name. The full verifier
    // reported "cur_name: 0x82c -> 0x82f" for such a replay
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let s = check_with(
        "file-scratch",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\font\\a=cmr10\n\
         \\def\\measure{\\font\\x=cmr10 \\x}\n\
         \\measure \\openin1=nofile \\closein1 \\measure \\openin1=otherfile \\closein1 \\measure\\end\n",
        &[("cmr10.tfm", tfm)],
    );
    // (#2188 refuses a call that runs `\\font`, which renames a loaded
    // font's identifier outside `eq_define`: then nothing replays, and
    // the logs agree all the same. Once #2188 is on main this is
    // `Command` alone)
    assert!(stat(&s, "hits") >= 1 || stat(&s, "Command") >= 1, "{s}");
}

#[test]
fn the_space_factor_at_a_draw_call_is_part_of_the_key() {
    // the context's `aux` (BOX-MEMO.md §3): a draw call whose first space
    // is typeset at the space factor of the moment (`\xspaceskip` from
    // 2000 on, tex.web §1043) appends other glue at another space factor
    let s = check(
        "aux",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0 \\spaceskip=1pt \\xspaceskip=5pt\n\
         \\def\\space{ }\\def\\measure#1{\\begingroup\\space\\vrule width #1\\endgroup}\n\
         \\def\\one#1{\\setbox1\\hbox{\\vrule width 1pt\\spacefactor=#1 \\measure{2pt}}\\showbox1 }\n\
         \\one{1000}\\one{1000}\\one{1000}\\one{2000}\\one{2000}\\one{1000}\\end\n",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn hyphenation_exceptions_are_part_of_the_key() {
    // K5's `bm_hyph_version` (BOX-MEMO.md §3): a `\hyphenation` between
    // two calls that break the same paragraph gives the second call other
    // break points, here 1 line before and 4 after
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let s = check_with(
        "hyph",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\font\\f=cmr10 \\hyphenchar\\f=45 \\pretolerance=-1 \\tolerance=10000 \\hyphenpenalty=0\n\
         \\hbadness=10000 \\vbadness=10000 \\hfuzz=16383pt \\vfuzz=16383pt \\parindent=0pt \\baselineskip=12pt\n\
         \\def\\measure#1{\\begingroup\\setbox0\\vbox{\\hsize=12pt \\f\\noindent\\hskip0pt #1\\par}\\global\\dimen1=\\ht0 \\endgroup}\n\
         \\def\\show{\\message{[\\the\\dimen1]}}\n\
         \\measure{abcdefgh}\\show\\measure{abcdefgh}\\show\\measure{abcdefgh}\\show\n\
         \\hyphenation{ab-cd-ef-gh}\\measure{abcdefgh}\\show\\measure{abcdefgh}\\show\\end\n",
        &[("cmr10.tfm", tfm)],
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn calls_in_a_nested_alignment_compare_the_outer_preamble_by_words() {
    // (lane AUDIT-MATH) an alignment in a cell of another (amsmath's
    // `pmatrix` in `align`) saves the outer preamble on the alignment
    // stack; its alignrecords' `info` is no node type, and the full
    // verifier walked it as a node list ("unknown node type 76") for
    // every call replayed in the inner alignment
    let s = check(
        "nested-align",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\&=4 \\scrollmode\n\
         \\def\\measure{\\dimen0=1pt\\relax}\n\
         \\setbox1\\vbox{\\halign{#&#\\cr a&\\vbox{\\halign{#\\cr\\relax\\measure x\\cr\\relax\\measure y\\cr\
         \\relax\\measure z\\cr}}\\cr}}\n\
         \\setbox1\\vbox{\\halign{#\\cr\\vbox{\\halign{#&#\\cr\\relax\\measure x&\\relax\\measure y\\cr\
         \\relax\\measure z&w\\cr}}\\cr}}\\end\n",
    );
    assert!(stat(&s, "hits") >= 4, "{s}");
}

/// e-TeX's penalty arrays are K2 values kept by content, not by pointer
/// (BOX-MEMO.md §3): `\clubpenalties` set three times, the third array is
/// allocated where the first one was freed, and a call that breaks a
/// paragraph reads its other penalty. (Not `\interlinepenalties`: e-TeX's
/// `normal_paragraph` resets it at the paragraph's end, a write that
/// abandons the recording.)
#[test]
fn etex_penalty_arrays_are_compared_by_content() {
    let s = check(
        "etexpen",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure#1{\\begingroup\\setbox0\\vbox{\\hsize=10pt \\tolerance=10000 \\hbadness=10000 \
         \\noindent\\hbox to 10pt{}\\hskip 0pt\\hbox to #1{}\\par\\setbox2\\lastbox\\unskip\
         \\global\\count1=\\lastpenalty}\\endgroup}\n\
         \\def\\show{\\message{[\\the\\count1]}}\n\
         \\clubpenalties=1 100 \\measure{10pt}\\show\\measure{10pt}\\show\n\
         \\clubpenalties=1 5000 \\measure{10pt}\\show\\measure{10pt}\\show\n\
         \\clubpenalties=1 7000 \\measure{10pt}\\show\\measure{10pt}\\show\n\
         {\\clubpenalties=1 300 \\measure{10pt}\\show\\measure{10pt}\\show}\n\
         {\\clubpenalties=1 400 \\measure{10pt}\\show\\measure{10pt}\\show}\\end\n",
    );
    assert!(stat(&s, "hits") >= 3, "{s}");
}

#[test]
fn a_call_that_ends_no_paragraph_is_replayed_after_an_error() {
    // (#2433's test, REVIEW-3 on #2041) only a call that ends a paragraph
    // resets `error_count`; one that does not is replayed at any count.
    // Calls 3 and 4 come after an undefined control sequence, with the
    // count at 1: replayed (3 hits), where refusing every offer at a
    // nonzero count replayed only call 2
    let s = check(
        "error-no-par",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure#1{\\begingroup\\setbox0\\hbox{\\vrule width #1 height 2pt}\\global\\dimen1=\\wd0 \\endgroup}\n\
         \\measure{1pt}\\measure{1pt}\\undefinedx\\measure{1pt}\\measure{1pt}\\message{[\\the\\dimen1]}\\end\n",
    );
    assert!(stat(&s, "hits") >= 3, "{s}");
}

#[test]
fn a_control_sequence_skipped_by_a_false_conditional_is_in_the_key() {
    // (lane REVIEW, #1977) the call's body skips `\foo` in a false
    // conditional, read in place (changes/throughput.ch [4]); then `\foo`
    // becomes a conditional, which nests the skipped text: the call no
    // longer draws its rule (and leaves `\iftrue` open). A replay that kept
    // the recording would draw it. Before #1977 (boxmemo.ch reading the
    // in-place tokens through `get_next`) the fourth call replayed: the log
    // with BOX-MEMO on said `[1.0pt]` where off said `[0.0pt]`
    let s = check(
        "skipped-in-place",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\let\\foo\\relax\n\
         \\def\\measure#1{\\begingroup\\setbox0\\hbox{\\iftrue\\iffalse\\foo\\fi\\vrule width #1\\fi}\
         \\global\\dimen1=\\wd0 \\endgroup}\n\
         \\measure{1pt}\\message{[\\the\\dimen1]}\\measure{1pt}\\message{[\\the\\dimen1]}\
         \\measure{1pt}\\message{[\\the\\dimen1]}\n\
         \\let\\foo\\iftrue\n\
         \\measure{1pt}\\message{[\\the\\dimen1]}\\end\n",
    );
    assert!(stat(&s, "recordings") >= 1, "{s}");
    // (review of #2153) calls 2 and 3 replay, and call 4 misses: without
    // this the test passes with nothing replayed
    assert_eq!(stat(&s, "hits"), 2, "{s}");
}

#[test]
fn a_meaning_from_before_the_call_read_after_its_groups_is_in_the_key() {
    // (x-review on #2064) `\x` is assigned in the call's groups, read as a
    // token while it holds what it held before the call, then assigned
    // again; after the outer `\endgroup` the call tests what `\x` held
    // before it. That meaning was never keyed: the second call, with `\x`
    // another macro, replayed `[R]` where TeX Live 2026 `pdftex -ini -etex`
    // prints `[R] [M]`
    let (s, log) = check_log(
        "pre-token-read",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure#1{\\begingroup\\def\\x{A}\\begingroup\\let\\x\\relax\\def\\tmp{\\x}\\endgroup\
         \\def\\x{B}\\endgroup\\ifx\\x\\relax\\gdef\\out{R}\\else\\gdef\\out{M}\\fi\
         \\begingroup\\setbox0\\hbox{\\vrule width #1}\\global\\dimen1=\\wd0 \\endgroup}\n\
         \\let\\x\\relax \\measure{1pt}\\message{[\\out]}\\def\\x{Z}\\measure{1pt}\\message{[\\out]}\n\
         \\let\\x\\relax \\measure{1pt}\\message{[\\out]}\\end\n",
        &[],
    );
    assert!(log.contains("[R] [M] [R]"), "{log}");
    // the third call, `\x` from before the call `\relax` again, is the first's
    assert_eq!(stat(&s, "hits"), 1, "{s}");
}

#[test]
fn an_active_math_character_is_part_of_the_key() {
    // (lane AUDIT-MATH) a character of math code "8000 in a formula stands
    // for its active character, whose meaning tex.web §1152 reads directly
    // (`eq_type(cur_cs)`), not through `get_next`: from `set_math_char` (`!`)
    // and from `scan_math` (`?`, a superscript). Each is redefined between
    // two calls; the call after it must measure the formula with the new
    // meaning
    let Some((files, fonts)) = math_fonts() else {
        common::no_texlive();
        return;
    };
    let s = check_with(
        "active-math",
        &[
            "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\$=3 \\catcode`\\^=7 \\scrollmode\n",
            fonts,
            "\\mathcode`\\!=\"8000 \\mathcode`\\?=\"8000\n\
             {\\catcode`\\!=13 \\gdef!{x}\\catcode`\\?=13 \\gdef?{y}}\n\
             \\def\\measure{\\begingroup\\setbox0\\hbox{$a!b^?$}\\global\\dimen1=\\wd0 \\endgroup}\n\
             \\def\\one{\\global\\dimen1=0pt \\measure\\message{[\\the\\dimen1]}}\n\
             \\one\\one\\one {\\catcode`\\!=13 \\gdef!{xxxx}}\\one\\one\n\
             {\\catcode`\\?=13 \\gdef?{yyyy}}\\one\\one\\end\n",
        ]
        .concat(),
        &files,
    );
    assert!(stat(&s, "hits") >= 4, "{s}");
}

#[test]
fn a_fraction_at_the_calls_level_never_replays() {
    // (#2556, REVIEW-4 on #2523) `\over`, `\atop`, `\above` and the
    // `\...withdelims` forms (`math_fraction`, tex.web §1181) at the call's
    // own math level set `incompleat_noad` and move the list made so far into
    // the numerator: on an empty list `tail = head` before and after, so the
    // finished recording saw no change, and a replay (which restores `aux`
    // only with a fragment) dropped the fraction. The log with BOX-MEMO on
    // showed `\mathon\hbox\mathoff` where off shows the fraction
    let head = "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\$=3 \\scrollmode\n\
        \\showboxdepth=100 \\showboxbreadth=1000 \\tracingonline=0 \\fontdimen22\\nullfont=1pt\n\
        \\def\\x{\\hbox{}}";
    for (tag, body, before) in [
        ("over-empty", "\\over", ""),
        ("atop-empty", "\\atop", ""),
        ("above-empty", "\\above 1pt", ""),
        (
            "overwithdelims-empty",
            "\\overwithdelims\\delimiter0 \\delimiter0 ",
            "",
        ),
        ("over-after-list", "\\over", "\\x"),
    ] {
        let src = format!(
            "{head}\\def\\measure{{{body}}}\n\
             \\setbox1\\hbox{{${before}\\measure\\x$}}\\showbox1 \
             \\setbox1\\hbox{{${before}\\measure\\x$}}\\showbox1 \
             \\setbox1\\hbox{{${before}\\measure\\x$}}\\showbox1 \\end\n"
        );
        let s = check(tag, &src);
        assert_eq!(stat(&s, "hits"), 0, "{tag}: {s}");
        assert!(stat(&s, "Command") >= 1, "{tag}: {s}");
    }
    // a fraction in a math list the call made is the call's: it still
    // replays
    let s = check(
        "over-in-own-list",
        &format!(
            "{head}\\def\\measure{{\\setbox1\\hbox{{$\\x\\over\\x$}}}}\n\
             \\measure\\showbox1 \\measure\\showbox1 \\measure\\showbox1 \\end\n"
        ),
    );
    assert!(stat(&s, "hits") >= 1, "{s}");
}

#[test]
fn interword_glue_adjusted_by_the_char_before_the_call_never_replays() {
    // (#2450) with `\\pdfadjustinterwordglue>0`, `append_normal_space`
    // widens a space by the `\\knbscode` of the character at `tail` (or
    // before an auto kern, through `save_tail`). A space that is a call's
    // first node reads the tail from before the call, which no key holds
    // (nor its kind): a call recorded after a kern or after `y` must not be
    // replayed after `x`, whose space is widened. With the parameter 0 the
    // same calls replay. (`\\setbox9` makes the font's space glue first: a
    // recording that makes it is abandoned.)
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    for (tag, space) in [("iwg-spacer", " "), ("iwg-ex-space", "\\ ")] {
        for iwg in [1, 0] {
            let tag = format!("{tag}-{iwg}");
            let s = check_with(
                &tag,
                &format!(
                    "\\catcode`\\{{=1 \\catcode`\\}}=2 \\catcode`\\#=6 \\scrollmode\n\
                     \\showboxdepth=100 \\showboxbreadth=1000 \\tracingonline=0\n\
                     \\font\\f=cmr10 \\f \\pdfadjustinterwordglue={iwg} \\knbscode\\f`x=500\n\
                     \\def\\measure#1{{{space}\\kern#1\\relax}}\\setbox9\\hbox{{a b}}\n\
                     \\setbox1\\hbox{{\\kern1pt\\measure{{1pt}}}}\\showbox1\n\
                     \\setbox1\\hbox{{\\kern1pt\\measure{{1pt}}}}\\showbox1\n\
                     \\setbox1\\hbox{{y\\relax\\measure{{1pt}}}}\\showbox1\n\
                     \\setbox1\\hbox{{y\\relax\\measure{{1pt}}}}\\showbox1\n\
                     \\setbox1\\hbox{{x\\relax\\measure{{1pt}}}}\\showbox1\n\
                     \\end\n"
                ),
                &[("cmr10.tfm", tfm.clone())],
            );
            if iwg > 0 {
                assert_eq!(stat(&s, "hits"), 0, "{tag}: {s}");
            } else {
                assert!(stat(&s, "hits") >= 2, "{tag}: {s}");
            }
        }
    }
}

#[test]
fn a_display_on_an_empty_paragraph_is_never_left_out() {
    // (#2495, found by REVIEW-1) on an empty paragraph `init_math` pops the
    // call's level and `push_math` pushes the display at the same level;
    // `after_math` appends the display to the list below and `resume_par`
    // pushes the paragraph again (tex.web §1145, §1199, §1200). The end saw
    // the level, the mode and the tail as at the start, so the call was
    // committed without its display: on replay `[ht 0.0pt]` and
    // `\\prevgraf` 1. TeX Live 2026 pdfTeX 1.40.29 (`pdftex -ini -etex`,
    // macOS arm64) gives `[ht 5.0pt]` and `[4]` every time
    let src = "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\catcode`\\$=3 \\scrollmode\n\
         \\fontdimen22\\nullfont=0pt \\abovedisplayskip=3pt \\belowdisplayskip=4pt\n\
         \\def\\measure#1{$$\\hbox{\\vrule height 5pt width #1}$$ }\n\
         \\def\\one{\\setbox2\\vbox{\\hsize=100pt \\noindent\\measure{2pt}\\par}\\message{[ht \\the\\ht2]}}\n\
         \\one\\one\\one\n\
         \\def\\measure#1{$$ $$ }\n\
         \\def\\two{\\setbox2\\vbox{\\hsize=100pt \\noindent\\prevgraf=1 \\measure{}\\par\\message{[\\the\\prevgraf]}}}\n\
         \\two\\two\\two\\end\n";
    let s = check("display-empty-par", src);
    assert_eq!(stat(&s, "hits"), 0, "{s}");
    let d = scratch("display-empty-par-oracle");
    std::fs::write(d.join("t.tex"), src).unwrap();
    let log = run_spans(&d, "on", "measure", "").log.replace('\n', "");
    assert!(
        log.contains("[ht 5.0pt] [ht 5.0pt] [ht 5.0pt] [4] [4] [4]"),
        "{log}"
    );
}

#[test]
fn a_call_that_starts_a_paragraph_where_prevgraf_was_zero_never_replays() {
    // (x-review on #2223) the end check compares `prev_graf`, but a call
    // recorded where it was 0 already (`new_graf` set it to 0 again) was
    // saved, and replayed where `\prevgraf=1`: on printed [1] where TeX Live
    // 2026 `pdftex -ini -etex` prints [0]. A call that starts a paragraph at
    // its own level is refused
    let (s, log) = check_log(
        "prevgraf-zero",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\def\\measure#1{\\begingroup\\noindent\\par\\endgroup}\n\
         \\setbox2\\vbox{\\measure{}}\\setbox2\\vbox{\\prevgraf=1 \\measure{}\\message{[\\the\\prevgraf]}}\\end\n",
        &[],
    );
    assert!(log.contains("[0]"), "{log}");
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

/// A LaTeX-like `\begin`/`\end` in INITEX: `\begin{pic}` opens a group and
/// a box in the paragraph, `\end{pic}` closes them; the picture is read
/// from its own file (`p.tex`), as `\input` of a TikZ picture is.
const SPAN_PRELUDE: &str = "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
    \\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0 \\hsize=200pt \\parindent=0pt\n\
    \\countdef\\n=1 \\let\\stop\\end \\let\\bgroup={ \\let\\egroup=}\n\
    \\def\\begin#1{\\begingroup\\csname#1\\endcsname}\\def\\end#1{\\csname end#1\\endcsname\\endgroup}\n\
    \\def\\pic{\\setbox0\\hbox\\bgroup}\\def\\endpic{\\egroup\\global\\dimen1=\\wd0 \\box0 }\n\
    \\def\\one{\\n=0 x \\input p y \\message{[\\the\\n|\\the\\dimen1]}}\n";

/// The picture: two lines of drawing between `\begin{pic}` and `\end{pic}`.
const SPAN_PIC: &str = "\\begin{pic}\\vrule width 3pt height 2pt\\kern2pt\n\
    \\vrule height 5pt width 1pt\\global\\advance\\n by 1 \\def\\x{y}\n\
    \\end{pic}\n";

#[test]
fn spans_replay_in_a_paragraph() {
    // a picture read from its file in horizontal mode, four times with the
    // same state: replayed, the file is read past its lines and the
    // paragraph is the normal path's
    let s = check_files(
        "span",
        &[
            ("p.tex", SPAN_PIC),
            (
                "t.tex",
                &[SPAN_PRELUDE, "\\one\\one\\one\\one\\par\\showlists\\stop\n"].concat(),
            ),
        ],
        "pic",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn spans_begin_paragraphs() {
    // a picture that starts a paragraph (`\indent`, LaTeX's
    // `\leavevmode`) in vertical mode: on the main vertical list (the page
    // builder runs), inside a `\vbox`, and after a paragraph skip that
    // changed; the paragraph is still open at the span's end (§19.3)
    let s = check_files(
        "span-graf",
        &[
            ("p.tex", SPAN_PIC),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    "\\vsize=60pt \\parskip=1pt plus 1pt \\baselineskip=12pt \\output={\\showbox255 \\shipout\\box255}\n\
                     \\def\\pic{\\indent\\setbox0\\hbox\\bgroup}\n\
                     \\def\\two{\\n=0 \\input p z\\par\\message{[\\the\\n|\\the\\dimen1]}}\n\
                     \\two\\two\\two\\two\\two\\two\\parskip=2pt \\two\\two\n\
                     \\setbox3\\vbox{\\two\\two\\two}\\showbox3 \\setbox3\\vbox{\\two\\two}\\showbox3\n\
                     \\showlists\\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    // (seven: the main vertical list's inputs miss, and are another place
    // than the boxes' by their mode, which they would otherwise hold back,
    // §19.15)
    assert!(stat(&s, "hits") >= 7, "{s}");
}

#[test]
fn a_span_that_ends_the_paragraph_it_began_never_replays() {
    // (#2223's prev_graf fix, for spans) the picture begins and ends an
    // empty paragraph at its own level (`\\noindent\\par` in a `\\vbox`):
    // `new_graf` sets that list's `\\prevgraf` to 0, which no key holds, and
    // the paragraph is not open at the span's end, where a replay would
    // begin it again. Recorded where `\\prevgraf` was 0 and offered where it
    // is 1, a replay would leave 1 where pdfTeX gives 0. Such a span is
    // refused at its end; one whose paragraph stays open replays
    // (`spans_begin_paragraphs`). (The picture appends nothing, and the
    // null font's space glue is made first, so that nothing else refuses it)
    let s = check_files(
        "span-prevgraf",
        &[
            ("p.tex", SPAN_PIC),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    "\\def\\pic{\\noindent\\par\\setbox0\\hbox\\bgroup}\\def\\endpic{\\egroup\\global\\dimen1=\\wd0 }\n\
                     \\def\\two{\\n=0 \\input p \\relax\\message{[\\the\\prevgraf]}}\n\
                     \\setbox9\\hbox{x x}\\setbox3\\vbox{\\two}\\setbox3\\vbox{\\two}\n\
                     \\setbox3\\vbox{\\prevgraf=1 \\two}\\setbox3\\vbox{\\prevgraf=1 \\two}\n\
                     \\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

#[test]
fn spans_on_a_page_that_shrinks_to_fit_are_replayed() {
    // the page's natural height is past \vsize from its third picture on,
    // but its glue shrinks more than that: the page builder ends the page
    // only where the shrink is used up (tex.web §1007), and the pictures
    // before that are replayed
    let s = check_files(
        "span-tight-page",
        &[
            ("p.tex", SPAN_PIC),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    "\\vsize=30pt \\parskip=2pt \\baselineskip=12pt \\output={\\shipout\\box255}\n\
                     \\def\\pic{\\indent\\setbox0\\hbox\\bgroup}\n\
                     \\def\\two{\\n=0 \\vskip0pt minus 9pt \\input p z\\par\\message{[\\the\\n|\\the\\pagetotal]}}\n\
                     \\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\n\
                     \\showlists\\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    // (one hit fewer if a break is allowed for after the skip as well)
    assert!(stat(&s, "hits") >= 6, "{s}");
}

#[test]
fn spans_where_the_page_breaks() {
    // pictures that begin paragraphs on the main vertical list, pages of
    // five lines: where the page builder's run at a paragraph's start
    // fires the output routine, a replay would typeset the picture with
    // the output still to run; it is read normally there
    let s = check_files(
        "span-page",
        &[
            ("p.tex", SPAN_PIC),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    "\\vsize=60pt \\parskip=1pt \\baselineskip=12pt \\output={\\shipout\\box255}\n\
                     \\def\\pic{\\indent\\setbox0\\hbox\\bgroup}\n\
                     \\def\\two{\\n=0 \\input p z\\par\\message{[\\the\\n|\\the\\dimen1|\\the\\pagetotal]}}\n\
                     \\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\n\
                     \\showlists\\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    assert!(stat(&s, "hits") >= 6, "{s}");
}

#[test]
fn spans_change_a_foreign_boxs_dimension() {
    // amsmath's `\resetMathstrut@` in miniature: the picture sets the
    // height of a box it did not make (`\ht9`) from one it made, then
    // copies it; and it reads a box register after a group that assigned
    // it ended (the register holds the caller's box again: keyed). The
    // caller changes box 9 between pictures: replayed only when it is as
    // recorded, and the logs agree
    let pic = "\\begin{pic}\\setbox0\\hbox{\\vrule height 7pt}\\ht9=\\ht0 \\copy9\n\
               {\\setbox8\\hbox{\\vrule width 1pt}}\\kern\\wd8 \\global\\dimen2=\\ht9\n\
               \\end{pic}\n";
    let s = check_files(
        "span-boxdim",
        &[
            ("p.tex", pic),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    "\\setbox9\\hbox{\\vrule width 2pt height 3pt}\\setbox8\\hbox{\\vrule width 4pt}\n\
                     \\def\\three{\\n=0 x \\input p y \\message{[\\the\\dimen1|\\the\\dimen2|\\the\\ht9]}}\n\
                     \\three\\three\\three\\setbox9\\hbox{\\vrule width 5pt height 3pt}\\three\\three\n\
                     \\setbox8\\hbox{\\vrule width 6pt}\\three\\three\\par\\showlists\\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    // the first recording keys box 9 before its `\ht` changed (3pt), so the
    // second call misses and records it as it stays (7pt); the third
    // replays. A new box 9 and a new box 8 (read after its group ended)
    // each cost one recording more
    assert_eq!(stat(&s, "hits"), 2, "{s}");
}

#[test]
fn spans_in_a_macros_argument() {
    // `\scalebox{..}{\begin{pic}..\end{pic}}` in miniature: the picture is
    // read token by token from the argument (a token list), then the
    // argument goes on; and from a macro's body, whose picture may read a
    // parameter (`#1`, keyed). Another argument is not replayed
    let s = check_files(
        "span-toks",
        &[(
            "t.tex",
            &[
                SPAN_PRELUDE,
                "\\def\\wrap#1{[\\hbox{#1}]}\n\
                 \\def\\body#1{\\begin{pic}\\vrule width 2pt\\kern#1\\end{pic}}\n\
                 \\def\\fixed{\\begin{pic}\\vrule width 4pt height 1pt\\global\\advance\\n1 \\end{pic}z}\n\
                 \\def\\one#1{\\n=0 x\\wrap{\\begin{pic}\\vrule width #1 height 2pt\\global\\advance\\n1 \\end{pic}y}\\message{[\\the\\n|\\the\\dimen1]}}\n\
                 \\one{3pt}\\one{3pt}\\one{3pt}\\one{5pt}\\one{3pt}\n\
                 \\n=0 \\fixed\\n=0 \\fixed\\n=0 \\fixed\\body{1pt}\\body{1pt}\\body{2pt}\\par\\showlists\\stop\n",
            ]
            .concat(),
        )],
        "pic",
    );
    assert!(stat(&s, "hits") >= 4, "{s}");
}

#[test]
fn spans_read_a_macros_parameters() {
    // a picture in a macro's body that reads the macro's parameters
    // (`#1`, twice, and `#2`), as a tikz picture drawn by a document's
    // own `\newcommand` does: the arguments are part of the key. The
    // same arguments replay; another first or second argument does not
    let s = check_files(
        "span-params",
        &[(
            "t.tex",
            &[
                SPAN_PRELUDE,
                "\\def\\body#1#2{\\begin{pic}\\vrule width #1 height #2\\kern#1\\global\\advance\\n1 \\end{pic} }\n\
                 \\def\\two#1#2{\\n=0 x\\body{#1}{#2}y\\message{[\\the\\n|\\the\\dimen1]}}\n\
                 \\two{1pt}{2pt}\\two{1pt}{2pt}\\two{1pt}{2pt}\\two{1pt}{3pt}\\two{2pt}{2pt}\\two{1pt}{2pt}\n\
                 \\two{1pt}{3pt}\\par\\showlists\\stop\n",
            ]
            .concat(),
        )],
        "pic",
    );
    assert!(stat(&s, "span_hits") >= 3, "{s}");
}

#[test]
fn spans_that_are_the_last_of_a_macros_body_are_replayed() {
    // (§25) arXiv 2406.11852v2's table of plots, `\newcommand\plot[9]{..
    // \begin{tikzpicture}..#1..\end{tikzpicture}%\n}`: nothing follows the
    // picture in the macro, so `\end`, having read its argument, finds the
    // macro's level used up and ends it. Also the last of an argument
    // (`\scalebox`), with the next token a macro, a blank, a group's end or
    // a cell's, and called by a macro that has nothing left either (which
    // TeX ends too: read normally). Another argument is another picture,
    // and so is one with a token after it
    let s = check_files(
        "span-last",
        &[(
            "t.tex",
            &[
                SPAN_PRELUDE,
                r"\vsize=900pt \catcode`\&=4 \tabskip=0pt
\def\end#1{\csname end#1\endcsname\endgroup\ifnum0=1 \fi}
\def\plot#1#2{\kern1pt\relax\begin{pic}\vrule width #1 height #2\global\advance\n1 \end{pic}}
\def\more#1#2{\kern1pt\relax\begin{pic}\vrule width #1 height #2\global\advance\n1 \end{pic}\kern3pt}
\def\wrap#1{[\hbox{#1}]}\def\last#1{\plot{#1}{4pt}}\def\after{\message{[\the\n|\the\dimen1]}}
\def\row{\n=0 \plot{1pt}{2pt}\after\n=0 \plot{1pt}{2pt} \n=0 {\plot{3pt}{2pt}}\after
\n=0 \wrap{\begin{pic}\vrule width 7pt\end{pic}}\n=0 \last{1pt}\after\n=0 \more{1pt}{2pt}\after}
\row\par\row\par\row\par
\def\tab{\halign{\hfil##\hfil&##&##\cr\n=0 \plot{1pt}{2pt}&\n=0 \plot{2pt}{2pt}&\n=0 \plot{1pt}{2pt}\cr
\n=0 \plot{1pt}{2pt} &\n=0 \more{2pt}{2pt}&\n=0 \plot{2pt}{2pt}\cr}\after}
\tab\tab\tab\showlists\stop
",
            ]
            .concat(),
        )],
        "pic",
    );
    assert!(stat(&s, "span_hits") >= 12, "{s}");
}

#[test]
fn a_span_that_cannot_be_kept_does_not_stop_the_next_of_its_macro() {
    // (§25) two pictures one macro draws on a line: the first is never kept
    // (it writes to the terminal, as one that loads a font), and is not tried
    // again. The second is another picture, and is replayed
    let s = check_files(
        "span-args",
        &[(
            "t.tex",
            &[
                SPAN_PRELUDE,
                r"\def\plot#1{\begin{pic}#1\vrule width 3pt height 2pt\end{pic}}
\def\row{\hbox{\global\dimen1=0pt \plot{\message{o}}\global\dimen1=0pt \plot{\kern1pt}}}
\vsize=900pt \row\row\row\row\row\showlists\stop
",
            ]
            .concat(),
        )],
        "pic",
    );
    assert!(stat(&s, "span_hits") >= 3, "{s}");
}

#[test]
fn a_span_whose_macro_level_is_ended_for_another_call_is_not_kept() {
    // (review) the picture's macro body ends in `#3`, which calls the same
    // macro again: `macro_call` ends the used-up level F and makes the new
    // call's at its place, same body, same `param_start`, other arguments.
    // The picture ends in the new call. Its arguments must not key the
    // picture the first call drew (1pt), or the second line's picture
    // (2pt) would replay it
    let s = check_files(
        "span-tailcall",
        &[(
            "t.tex",
            &[
                SPAN_PRELUDE,
                "\\def\\skipbody#1;{}\n\
                 \\def\\go#1#2#3{#1\\begin{pic}\\vrule width #2\\relax;#3}\n\
                 \\def\\two{x\\go{\\relax}{1pt}{\\go{\\skipbody}{2pt}{\\end{pic}\\relax}}\\message{[\\the\\dimen1]}\
                 \\go{\\relax}{2pt}{\\end{pic}\\relax}\\message{[\\the\\dimen1]}}\n\
                 \\two\\two\\two\\par\\showlists\\stop\n",
            ]
            .concat(),
        )],
        "pic",
    );
    let _ = s;
}

/// A paragraph of four inputs of `p.tex`; `pre` runs before the fourth.
fn span_copy_case(tag: &str, pic: &str, setup: &str, pre: &str) -> String {
    check_files(
        tag,
        &[
            ("p.tex", pic),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    setup,
                    "\\def\\cp{\\n=0 x \\input p y \\message{[\\the\\n|\\the\\dimen1]}}\n\\cp\\cp\\cp",
                    pre,
                    "\\cp\\par\\showlists\\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    )
}

#[test]
fn spans_box_set_in_a_group_is_the_callers_again() {
    // (review of #1997, daniel-parent) a `\setbox5` inside a group of the
    // picture, then `\copy5` after the group: the copy is of the caller's
    // box, which changes before the fourth picture
    let s = span_copy_case(
        "span-grpbox",
        "\\begin{pic}{\\setbox5\\hbox{\\vrule width 2pt height 1pt}}\\copy5\\kern1pt\n\\end{pic}\n",
        "\\setbox5\\hbox{\\vrule width 1pt height 1pt}\n",
        "\\setbox5\\hbox{\\vrule width 7pt height 1pt}",
    );
    assert!(stat(&s, "hits") >= 1, "{s}");
}

#[test]
fn spans_copy_a_box_made_elsewhere() {
    // (review of #1997) a `\copy` of a box made in another file: its
    // nodes keep that file's SyncTeX tag
    let s = span_copy_case(
        "span-copytag",
        "\\begin{pic}\\copy5\\kern1pt\n\\end{pic}\n",
        "\\setbox5\\hbox{\\vrule width 1pt height 1pt}\n",
        "",
    );
    assert!(stat(&s, "hits") >= 1, "{s}");
}

#[test]
fn spans_raise_a_copy() {
    // (review of #2014) `\raise2pt\copy9`: `box_end` shifts the copy
    let s = span_copy_case(
        "span-raisecopy",
        "\\begin{pic}\\vrule width 1pt\\raise2pt\\copy9 \\lower1pt\\copy9 \\end{pic}\n",
        "\\setbox9\\hbox{\\vrule width 2pt height 3pt}\n",
        "",
    );
    assert!(stat(&s, "hits") >= 1, "{s}");
}

#[test]
fn spans_after_an_endinput_on_their_line_are_not_replayed() {
    // (#2185, REVIEW-A on #1997) a picture file that begins
    // `\ifdefined\figsoff\endinput\fi\begin{tikzpicture}`: with the flag
    // set, `\endinput` has ended the file at this line (`force_eof`), and
    // the normal path reads none of the picture's other lines. A recording
    // made without the flag would replay all of them (`[1|6.0pt]` instead
    // of `[0|5.0pt]`, and the caller's `\end{pic}` would close no group).
    // The flag goes on and off again: replayed without it, refused with it
    const P: &str =
        "\\ifx\\stopnow\\relax\\endinput\\fi\\begin{pic}\\vrule width 3pt height 2pt\\kern2pt\n\
        \\vrule height 5pt width 1pt\\global\\advance\\n by 1 \\def\\x{y}\n\
        \\end{pic}\n";
    let s = check_files(
        "span-endinput",
        &[
            ("p.tex", P),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    "\\one\\one\\let\\stopnow\\relax\n\
                     \\n=0 x \\input p \\end{pic} y \\message{[\\the\\n|\\the\\dimen1]}\n\
                     \\n=0 x \\input p \\end{pic} y \\message{[\\the\\n|\\the\\dimen1]}\n\
                     \\let\\stopnow\\undefined \\one\\one\\par\\showlists\\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    // (the second `\one` and the last two: the picture without the flag)
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn spans_that_reach_the_files_end_are_not_replayed() {
    // (lane AUDIT-SPANS) e-TeX's `\everyeof`: at the end of the picture's
    // file its tokens are read and the file stays open (`eof_seen`, a fake
    // empty line); here they end the picture. Its recording reads no line
    // the file ends with, so a replay neither knows the file must end there
    // (rewritten with a third line, the normal path reads it inside the
    // picture) nor leaves `eof_seen` set (the normal path then closes the
    // file; a replay reads `\everyeof` a second time, an extra `\end{pic}`)
    let pic = "\\begin{pic}\\vrule width 3pt height 2pt\\kern2pt\n\
               \\vrule height 5pt width 1pt\\global\\advance\\n by 1 \\def\\x{y}\n";
    let s = check_files(
        "span-eof",
        &[
            ("p.tex", pic),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    "\\everyeof{\\end{pic}}\\one\\one\n\
                     \\toks0={\\begin{pic}\\vrule width 3pt height 2pt\\kern2pt}\
                     \\toks2={\\vrule height 5pt width 1pt\\global\\advance\\n by 1 \\def\\x{y}}\
                     \\toks4={\\vrule height 6pt width 4pt}\n\
                     \\immediate\\openout3=p.tex \\immediate\\write3{\\the\\toks0}\
                     \\immediate\\write3{\\the\\toks2}\\immediate\\write3{\\the\\toks4}\\immediate\\closeout3\n\
                     \\one\\one\\par\\showlists\\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
    assert!(stat(&s, "SpanEof") >= 1, "{s}");
}

#[test]
fn spans_with_a_savepos_are_not_replayed() {
    // (REVIEW-A on #1997) a `remember picture` picture: its `\pdfsavepos`
    // node is not one `boxfrag` keeps, so the span is never recorded
    // (`WhatsitKind`) and every picture takes the normal path
    let s = check_files(
        "span-savepos",
        &[
            (
                "p.tex",
                "\\begin{pic}\\vrule width 3pt height 2pt\\pdfsavepos\n\
                 \\kern2pt\\vrule height 5pt width 1pt\\global\\advance\\n by 1\n\
                 \\end{pic}\n",
            ),
            (
                "t.tex",
                &[SPAN_PRELUDE, "\\one\\one\\one\\par\\showlists\\stop\n"].concat(),
            ),
        ],
        "pic",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
    assert!(stat(&s, "WhatsitKind") >= 1, "{s}");
}

#[test]
fn spans_copy_taken_apart_keeps_its_glue_shared() {
    // (review of #3040) a copy of a foreign box taken apart (`\unhbox` of
    // the copy frees the copied box node, so it is no `Node::Copy`), then
    // the register voided: the copied glue's specification is the
    // fragment's own, rebuilt fresh at a replay. Before the fourth picture
    // `\skip3` shares that specification with box 9's glue, which the key
    // cannot miss: box 9 is keyed by its contents, and contents whose glue
    // is used from outside are refused (`SharedGlue`), so the call runs for
    // real and the copy's glue is still `\skip3`'s ("reassigning", as
    // `pdftex -ini -etex` logs it)
    let pic = "\\mkbox\n\
               \\begin{pic}\\setbox2\\copy9 \\unhbox2 \\global\\setbox9=\\box3 \\end{pic}%\n";
    let src = [
        SPAN_PRELUDE,
        "\\def\\last{\\setbox4\\lastbox \\setbox6\\hbox{\\unhcopy4 \\global\\skip5=\\lastskip}\
         {\\tracingassigns=1 \\skip3=\\skip5}\\box4 }\n\
         \\def\\cp{\\n=0 x \\input p \\last y}\n\
         \\def\\mkbox{\\skip7=1pt plus 1fil \\skip\\count9=\\skip7 \\setbox9\\hbox{\\hskip\\skip7}\
         \\skip7=0pt \\skip8=0pt\\relax}\n\
         \\count9=8 \\cp\\cp\\cp\n\\count9=3 \\cp\\par\\stop\n",
    ]
    .concat();
    let d = scratch("span-copyglue");
    let (s, log) = check_in(
        &d,
        "span-copyglue",
        &[("p.tex", pic), ("t.tex", &src)],
        "pic",
    );
    assert_eq!(stat(&s, "span_hits"), 2, "{s}");
    assert_eq!(
        log.matches("{reassigning \\skip3=1.0pt plus 1.0fil}")
            .count(),
        1,
        "{log}"
    );
}

#[test]
fn spans_copy_then_global_void_is_not_replayed() {
    // (#1997) `\copy9` of a foreign box, then `\global\setbox9=\box3`
    // (box 3 void): the replay rebuilds the copies after every logged op,
    // so it copied the already-voided box and lost the hbox (3 hits, each
    // replayed picture only `\kern 1.0`). The record-time guard refuses a
    // global box assignment after a copy — as a BoxDim after a copy is
    // refused — trading the hit for correctness: hits is 0.
    let pic = "\\begin{pic}\\copy9 \\global\\setbox9=\\box3 \\kern1pt\n\\end{pic}\n";
    let src = [
        SPAN_PRELUDE,
        "\\def\\cp{\\setbox9\\hbox{\\vrule width 2pt height 3pt}\
         \\n=0 x \\input p y \\message{[\\the\\n|\\the\\dimen1]}}\n\
         \\cp\\cp\\cp\\cp\\par\\showlists\\stop\n",
    ]
    .concat();
    let files = [("p.tex", pic), ("t.tex", src.as_str())];
    let d = scratch("span-copyvoid");
    let write = || {
        for (n, src) in &files {
            std::fs::write(d.join(n), src).unwrap();
        }
    };
    write();
    let off = run_spans(&d, "off", "measure", "pic");
    write();
    let on = run_spans(&d, "on", "measure", "pic");
    write();
    let verify = run_spans(&d, "verify", "measure", "pic");
    assert_eq!(off.log, on.log, "log with BOX-MEMO on differs");
    assert_eq!(off.log, verify.log, "log in verification mode differs");
    assert_eq!(
        stat(&verify.stats, "verify_differences"),
        0,
        "{}",
        verify.stats
    );
    assert_eq!(
        stat(&verify.stats, "full_differences"),
        0,
        "{}",
        verify.stats
    );
    // rules in the `\showlists` transcript: 8 is pdftex's count
    // (`pdftex -ini -etex` on this input) and the BOX-MEMO-off run's — the
    // expected value never comes from the memoised run. Before the fix the
    // memoised run held 2.
    let rules = |log: &str| log.matches("\\rule").count();
    assert_eq!(rules(&off.log), 8, "pdftex counts 8 rules");
    assert_eq!(rules(&on.log), 8, "{}", on.stats);
    assert_eq!(rules(&verify.log), 8, "{}", verify.stats);
    assert_eq!(stat(&on.stats, "hits"), 0, "{}", on.stats);
    // the refusal is what keeps the span from replaying: a recording
    // abandoned as `BoxContent`, so a change that re-enables the hit
    // without making the replay right shows here as well as in `hits`
    assert!(stat(&on.stats, "BoxContent") >= 1, "{}", on.stats);
}

#[test]
fn spans_fall_back_when_the_file_changed() {
    // the same file name and first line, its next line rewritten by
    // `\write` between the inputs: the recorded lines are not the file's,
    // so it is read normally; then the state it reads changed (\n)
    let s = check_files(
        "span-file",
        &[
            ("p.tex", SPAN_PIC),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    "\\one\\one\n\
                     \\toks0={\\begin{pic}\\vrule width 3pt height 2pt\\kern2pt}\
                     \\toks2={\\vrule height 6pt width 4pt\\global\\advance\\n by 1 \\def\\x{y}}\
                     \\toks4={\\end{pic}}\n\
                     \\immediate\\openout3=p.tex \\immediate\\write3{\\the\\toks0}\
                     \\immediate\\write3{\\the\\toks2}\\immediate\\write3{\\the\\toks4}\\immediate\\closeout3\n\
                     \\one\\one\\n=5 x \\input p y \\message{[\\the\\n|\\the\\dimen1]}\\par\\showlists\\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    // the second input before the rewrite, the second after it
    assert_eq!(stat(&s, "hits"), 2, "{s}");
}

#[test]
fn spans_that_never_hit_are_recorded_less_and_less() {
    // (§19.15) the picture reads `\count3`, another at every input: no
    // recording is ever replayed. After three, the place is recorded only
    // once it let 2, 4, 8 .. offers go by: of 24 offers, the 1st to 3rd,
    // 6th, 11th and 20th
    let s = check_files(
        "span-fruitless",
        &[
            (
                "p.tex",
                "\\begin{pic}\\vrule width \\count3 sp height 2pt\\kern2pt\n\
                 \\vrule height 5pt width 1pt\\global\\advance\\n by 1 \\def\\x{y}\n\
                 \\end{pic}\n",
            ),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    "\\count3=65536 \\def\\two{\\global\\advance\\count3 by 1 \\one}\n\
                     \\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\n\
                     \\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\two\\par\\showlists\\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
    assert_eq!(stat(&s, "recordings"), 6, "{s}");
    assert_eq!(stat(&s, "fruitless"), 18, "{s}");
}

#[test]
fn spans_that_hit_are_always_recorded() {
    // (§19.15) the picture reads `\count3`, which keeps each value for two
    // inputs: each recording is replayed at the next input, and a hit
    // forgets the place's count, so all five values are recorded
    let s = check_files(
        "span-fruitful",
        &[
            (
                "p.tex",
                "\\begin{pic}\\vrule width \\count3 sp height 2pt\\kern2pt\n\
                 \\vrule height 5pt width 1pt\\global\\advance\\n by 1 \\def\\x{y}\n\
                 \\end{pic}\n",
            ),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    "\\count3=65536 \\def\\two{\\global\\advance\\count3 by 1 \\one\\one}\n\
                     \\two\\two\\two\\two\\two\\par\\showlists\\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    assert_eq!(stat(&s, "recordings"), 5, "{s}");
    assert_eq!(stat(&s, "hits"), 5, "{s}");
}

#[test]
fn spans_edited_in_their_lines_are_recorded_once_the_lines_settle() {
    // (§19.15) the picture's second line is written anew before each of
    // seven inputs, then kept for three: recorded at the 1st to 3rd and
    // 6th input, not at the 7th; at the 8th its lines are those of the 7th
    // and not of the last recording: it is recorded, and the 9th and 10th
    // replay it. (Waiting for the gap alone, the 8th to 10th would not be
    // recorded)
    let s = check_files(
        "span-settle",
        &[
            ("p.tex", SPAN_PIC),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    "\\toks0={\\begin{pic}\\vrule width 3pt height 2pt\\kern2pt}\\toks4={\\end{pic}}\n\
                     \\def\\rw#1{\\immediate\\openout3=p.tex \\immediate\\write3{\\the\\toks0}\
                     \\immediate\\write3{\\vrule height 5pt width #1pt\\global\\advance\\n by 1 }\
                     \\immediate\\write3{\\the\\toks4}\\immediate\\closeout3 }\n\
                     \\rw1\\one\\rw2\\one\\rw3\\one\\rw4\\one\\rw5\\one\\rw6\\one\\rw7\\one\n\
                     \\one\\one\\one\\par\\showlists\\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    assert_eq!(stat(&s, "recordings"), 5, "{s}");
    assert_eq!(stat(&s, "hits"), 2, "{s}");
}

#[test]
fn spans_whose_settled_lines_miss_are_recorded_less_and_less() {
    // (§19.15) twelve files of the same lines: each input's are those of
    // the one before, but a variant is taken only from its own file, and
    // none is. Lines that settle on those of the last recording do not
    // record it again: the 1st to 3rd, 6th and 11th
    let names: Vec<String> = (1..=12).map(|i| format!("p{i}.tex")).collect();
    let mut files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), SPAN_PIC)).collect();
    let main = [
        SPAN_PRELUDE,
        "\\def\\in#1{\\n=0 x \\input #1 y \\message{[\\the\\n|\\the\\dimen1]}}\n\
         \\in{p1}\\in{p2}\\in{p3}\\in{p4}\\in{p5}\\in{p6}\n\
         \\in{p7}\\in{p8}\\in{p9}\\in{p10}\\in{p11}\\in{p12}\\par\\showlists\\stop\n",
    ]
    .concat();
    files.push(("t.tex", &main));
    let s = check_files("span-settled-miss", &files, "pic");
    assert_eq!(stat(&s, "hits"), 0, "{s}");
    assert_eq!(stat(&s, "recordings"), 5, "{s}");
    assert_eq!(stat(&s, "fruitless"), 7, "{s}");
}

#[test]
fn spans_edited_on_their_line_are_one_place() {
    // (§19.15) a picture on one line, written anew before each of twelve
    // inputs: K1 holds the line's text and is another each time, the place
    // is not: recorded at the 1st to 3rd, 6th and 11th
    let s = check_files(
        "span-one-line",
        &[
            ("p.tex", "\\begin{pic}\\vrule width 1pt\\end{pic}\n"),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    "\\def\\rw#1{\\immediate\\openout3=p.tex \\immediate\\write3{\\noexpand\\begin{pic}\
                     \\vrule width #1pt height 2pt\\global\\advance\\n by 1 \\noexpand\\end{pic}}\
                     \\immediate\\closeout3 }\n\
                     \\rw1\\one\\rw2\\one\\rw3\\one\\rw4\\one\\rw5\\one\\rw6\\one\n\
                     \\rw7\\one\\rw8\\one\\rw9\\one\\rw{10}\\one\\rw{11}\\one\\rw{12}\\one\\par\\showlists\\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
    assert_eq!(stat(&s, "recordings"), 5, "{s}");
}

#[test]
fn spans_whose_lines_settle_and_change_again_wait_for_the_gap() {
    // (§19.15) seven inputs of new lines, then five pairs of inputs of the
    // same lines: the 9th, the first pair's second, is recorded because the
    // lines settled, and missed again; after that only the gap would record
    // (the 18th), not each pair's second: the 1st to 3rd, 6th and 9th
    let s = check_files(
        "span-settle-again",
        &[
            ("p.tex", SPAN_PIC),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    "\\toks0={\\begin{pic}\\vrule width 3pt height 2pt\\kern2pt}\\toks4={\\end{pic}}\n\
                     \\def\\rw#1{\\immediate\\openout3=p.tex \\immediate\\write3{\\the\\toks0}\
                     \\immediate\\write3{\\vrule height 5pt width #1pt\\global\\advance\\n by 1 }\
                     \\immediate\\write3{\\the\\toks4}\\immediate\\closeout3 }\n\
                     \\rw1\\one\\rw2\\one\\rw3\\one\\rw4\\one\\rw5\\one\\rw6\\one\\rw7\\one\n\
                     \\rw8\\one\\one\\rw9\\one\\one\\rw{10}\\one\\one\\rw{11}\\one\\one\\rw{12}\\one\\one\
                     \\par\\showlists\\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
    assert_eq!(stat(&s, "recordings"), 5, "{s}");
}

#[test]
fn spans_on_one_line_keep_the_text_before_them() {
    // (lane AUDIT-SPANS) a picture that ends on the line it began on reads
    // no line, and its key holds the line from `\begin{pic}` on, not the
    // text before it. With that text rewritten between inputs (to the same
    // length: `\relax` to `\empty`) the picture replays, and must leave the
    // buffer's line as the file has it: `\show`'s error context after it on
    // that line prints the line ("l.1 \empty ...", short enough to be
    // printed whole), not the recorded run's
    let s = check_files(
        "span-prefix",
        &[(
            "t.tex",
            &[
                SPAN_PRELUDE,
                "\\def\\empty{}\n\
                 \\def\\pv#1{\\toks0={#1\\begin{pic}\\end{pic}\\show a}\
                 \\immediate\\openout3=p.tex \\immediate\\write3{\\the\\toks0}\\immediate\\closeout3 }\n\
                 \\pv\\relax\\one\\one\\pv\\empty\\one\\one\\par\\showlists\\stop\n",
            ]
            .concat(),
        )],
        "pic",
    );
    // the second input before the rewrite, both after it
    assert_eq!(stat(&s, "hits"), 3, "{s}");
}

#[test]
fn spans_followed_by_a_macro_on_their_line_end_before_it() {
    // (§19.14) LaTeX's `\end` leaves expandable tokens after its
    // `\endgroup` (`\if@endpe..\fi`, `\if@ignore..\fi`), so no command
    // finds the body used up before the next token is read: with a macro
    // next on the line (`\end{tikzpicture}\end{center}`) the recording read
    // on into that macro and its command (here `\message`) refused it. A span
    // ends where `big_switch`'s `get_x_token` pops its last level with the
    // call's group level back, before the macro
    const P: &str = "\\begin{pic}\\vrule width 3pt height 2pt\\kern2pt\n\
        \\vrule height 5pt width 1pt\\global\\advance\\n by 1 \\def\\x{y}\n\
        \\end{pic}\\after\n";
    let s = check_files(
        "span-macro-after",
        &[
            ("p.tex", P),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    "\\def\\end#1{\\csname end#1\\endcsname\\endgroup\\ifnum0=1 \\fi}\n\
                     \\def\\after{\\message{[after \\the\\n]}}\n\
                     \\one\\one\\one\\one\\par\\showlists\\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn spans_end_only_where_nothing_reads_on() {
    // (§19.14) a span ends where its last level above the file is popped
    // only when that pop is `big_switch`'s own `get_x_token` reading the
    // next command, as at the end of `\\end{pic}\\after`. `\\end`'s body
    // here ends with something that reads on into the file, and pops the
    // body while it does: a macro's argument (`\\eat x`: `macro_call`
    // matching), a command's dimension (`\\kern 2pt`: `scan_dimen`, after
    // `big_switch`), an expansion's number (`\\romannumeral 0`: `expand`).
    // Ended there, a replay would skip the macro, the command or the
    // expansion. Nor where a macro of the file's that called `\\end` has
    // tokens left (`\\stoppic`: its `\\count9=7`)
    for (tag, tail, end) in [
        ("span-end-arg", "\\eat", "\\end{pic}x"),
        ("span-end-command", "\\kern", "\\end{pic}2pt "),
        ("span-end-expand", "\\romannumeral", "\\end{pic}0 "),
        ("span-end-wrapped", "", "\\stoppic"),
    ] {
        let p = format!(
            "\\begin{{pic}}\\vrule width 3pt height 2pt\\kern2pt\n\
             \\vrule height 5pt width 1pt\\global\\advance\\n by 1 \\def\\x{{y}}\n\
             {end}\\message{{[after \\the\\n|\\the\\count9]}}\n"
        );
        let t = [
            SPAN_PRELUDE,
            &format!(
                "\\def\\end#1{{\\csname end#1\\endcsname\\endgroup{tail}}}\\def\\eat#1{{}}\n\
                 \\def\\stoppic{{\\end{{pic}}\\count9=7 }}\n"
            ),
            "\\one\\one\\one\\one\\par\\showlists\\stop\n",
        ]
        .concat();
        let s = check_files(tag, &[("p.tex", &p), ("t.tex", &t)], "pic");
        // (each still a span: it ends at the next command)
        assert!(stat(&s, "hits") >= 2, "{tag}: {s}");
    }
}

/// The bracketed messages of a log, its lines joined.
fn messages(log: &str) -> String {
    let log = log.replace('\n', "");
    let mut out = vec![];
    let mut rest = log.as_str();
    while let Some(a) = rest.find('[') {
        let Some(b) = rest[a..].find(']') else { break };
        out.push(&rest[a..a + b + 1]);
        rest = &rest[a + b + 1..];
    }
    out.join(" ")
}

/// A span that begins a paragraph on the main vertical list, then sets
/// something the page builder reads (§19.3): `\two` makes that run's
/// picture with the page builder's run at `\indent` reading what the
/// argument `#1` leaves. The picture is read from `p.tex`.
fn span_page_case(tag: &str, setup: &str, calls: &str) -> (String, String) {
    let pic = "\\begin{pic}\\vrule width 3pt height 2pt\\kern2pt\n\
               \\vrule height 5pt width 1pt\\global\\advance\\n by 1 \\def\\x{y}\n\
               \\end{pic}\n";
    let t = [SPAN_PRELUDE, setup, calls, "\\stop\n"].concat();
    check_in(&scratch(tag), tag, &[("p.tex", pic), ("t.tex", &t)], "pic")
}

#[test]
fn spans_page_builder_keeps_the_discards_of_the_paragraph_start() {
    // `\global\savingvdiscards=1` after `\indent`: the paragraph skip the
    // page builder throws away on the empty page there is freed, not kept
    // for `\pagediscards` (pdfTeX: 0 7 7 7 7). A replay ran the page builder
    // after the whole log, which keeps it (0 7 8 8 8; verification: "List
    // pointer null in one state only")
    let (_, log) = span_page_case(
        "span-page-disc",
        "\\vsize=60pt \\parskip=1pt plus 1pt \\baselineskip=12pt \\output={\\setbox9\\box255 \\deadcycles=0 }\n\
         \\def\\pic{\\indent\\global\\savingvdiscards=1 \\setbox0\\hbox\\bgroup}\n\
         \\def\\two{\\n=0 \\input p z\\par\\setbox5\\vbox{\\pagediscards}\\message{[disc \\the\\ht5]}\\global\\savingvdiscards=0 \\penalty-10000 }\n",
        "\\setbox9\\hbox{x x}\\two\\two\\two\\two\\two\n",
    );
    let m = messages(&log);
    assert!(
        m.contains("[disc 0.0pt] [] [] [disc 7.0pt] [] [] [disc 7.0pt] [] [] [disc 7.0pt] [] [] [disc 7.0pt]"),
        "{m}"
    );
}

#[test]
fn spans_page_builder_prints_with_the_newlinechar_of_the_paragraph_start() {
    // `\tracingpages=1`: where the page ends in a box, the paragraph skip
    // is a breakpoint and its cost is printed, with the `\newlinechar` of
    // `\indent`'s time (pdfTeX prints `% t=0.0 g=60.0 b=10000 p=0
    // c=100000#` whole, twice). The span recorded over a page ending in a
    // penalty, which prints nothing; replayed, its page builder printed
    // with the `\newlinechar` the span set after `\indent`, `=`
    let (_, log) = span_page_case(
        "span-page-nlc",
        "\\vsize=60pt \\parskip=1pt \\baselineskip=12pt \\tracingpages=1 \\output={\\setbox9\\box255 \\deadcycles=0 }\n\
         \\def\\pic{\\indent\\global\\newlinechar=`= \\setbox0\\hbox\\bgroup}\n\
         \\def\\two#1{#1\\n=0 \\input p z\\par\\global\\newlinechar=-1 \\penalty-10000 }\n",
        "\\two{\\hbox{}\\penalty10000 }\\two{\\hbox{}\\penalty10000 }\\two{\\hbox{}\\penalty10000 }\\two{\\hbox{}}\\two{\\hbox{}}\n",
    );
    assert_eq!(
        log.matches("% t=0.0 g=60.0 b=10000 p=0 c=100000#").count(),
        2,
        "{log}"
    );
}

#[test]
fn spans_that_set_the_page_goal_before_the_paragraph_are_read_normally() {
    // `\global\vsize=5pt` before `\indent`: the page builder's run there
    // fires the output routine when a waiting 8pt rule overfills the page.
    // The span was recorded where a 1pt rule did not, and offered where
    // `bm_page_quiet` found the page quiet with the `\vsize` of the call
    // (60pt); its replay's page builder, run with 5pt, fired the output
    // routine inside the replay ("a span's file level is not the current
    // level"). pdfTeX's order of the picture and the output routines:
    let (_, log) = span_page_case(
        "span-page-vsize",
        "\\vsize=60pt \\parskip=1pt \\baselineskip=12pt \\output={\\message{[output \\the\\badness]}\\setbox9\\box255 \\deadcycles=0 }\n\
         \\def\\pic{\\global\\vsize=5pt \\indent\\setbox0\\hbox\\bgroup}\n\
         \\def\\two#1{\\hrule height #1 \\n=0 \\input p z\\message{[\\the\\n|\\the\\dimen1]}\\par\\global\\vsize=60pt \\penalty-10000 }\n",
        "\\two{1pt}\\two{1pt}\\two{8pt}\\two{1pt}\\two{8pt}\n",
    );
    let m = messages(&log);
    assert!(
        m.contains(
            "[1|6.0pt] [] [] [output 10000] [output 10000] [1|6.0pt] [] [] [output 10000] \
             [output 10000] [output 1000000] [1|6.0pt] [] [] [output 0] [1|6.0pt] [] [] \
             [output 10000] [output 10000] [output 1000000] [1|6.0pt] [] [] [output 0]"
        ),
        "{m}"
    );
}

#[test]
fn spans_that_set_the_max_depth_after_the_paragraph_starts_are_read_normally() {
    // `\global\maxdepth=2pt` after `\indent`, where a waiting rule of depth
    // 5pt makes the page builder freeze the page: its depth is cut to the
    // `\maxdepth` of `\indent`'s time, 0pt (pdfTeX: total 7pt, depth 0pt)
    let (_, log) = span_page_case(
        "span-page-maxdepth",
        "\\vsize=60pt \\maxdepth=0pt \\parskip=1pt \\baselineskip=12pt \\output={\\setbox9\\box255 \\deadcycles=0 }\n\
         \\def\\pic{\\indent\\global\\maxdepth=2pt \\setbox0\\hbox\\bgroup}\n\
         \\def\\two{\\hrule height 1pt depth 5pt \\n=0 \\input p z\\message{[page \\the\\pagetotal|\\the\\pagedepth]}\\par\\global\\maxdepth=0pt \\penalty-10000 }\n",
        "\\two\\two\\two\\two\n",
    );
    assert_eq!(
        messages(&log).matches("[page 7.0pt|0.0pt]").count(),
        4,
        "{log}"
    );
}

#[test]
fn spans_whose_paragraph_skip_shrinks_infinitely_are_read_normally() {
    // a `\parskip` of infinite shrink is thrown away on an empty page, and
    // on a page ending in a box is `build_page`'s error, whose context is
    // the picture's input: pdfTeX shows `\pic ->\indent` and `l.1
    // \begin{pic}`, twice. A replay's error would show the replay's
    let (_, log) = span_page_case(
        "span-page-shrink",
        "\\vsize=60pt \\parskip=0pt minus 1fil \\baselineskip=12pt \\output={\\setbox9\\box255 \\deadcycles=0 }\n\
         \\def\\pic{\\indent\\setbox0\\hbox\\bgroup}\n\
         \\def\\two#1{#1\\n=0 \\input p z\\par\\penalty-10000 }\n",
        "\\two{}\\two{}\\two{}\\two{\\hbox{}}\\two{\\hbox{}}\n",
    );
    assert_eq!(
        log.matches("! Infinite glue shrinkage found on current page.\n\\pic ->\\indent ")
            .count(),
        2,
        "{log}"
    );
}

#[test]
fn spans_read_in_place_only_what_their_key_holds() {
    // (§19.21) a picture in a macro's body reads tokens of a token list
    // above its own level (`\inner`'s, `\skipit`'s) in place, as
    // changes/throughput.ch's loops do outside a recording: a
    // delimited argument, a group and a definition's body (skipped
    // conditional text goes through `get_next`). A control sequence read
    // there whose meaning the key does not yet hold goes to `get_next`,
    // and joins the key: `\c`, read only in arguments the macros throw
    // away, `\outer` or not (the normal path's error), `\h`, read only in
    // a definition's body, a `#` or not, and `\b`, read only in skipped
    // text, an `\else` or not. Each changes what the picture does, so a
    // replay of the call before is wrong
    let s = check_files(
        "span-in-place",
        &[(
            "t.tex",
            &[
                SPAN_PRELUDE,
                "\\def\\a{\\vrule width 2pt height 1pt}\\let\\b\\relax\\let\\c\\relax\\let\\h\\relax\n\
                 \\def\\skipit{\\iffalse\\a\\b\\a\\fi\\kern1pt\\relax}\n\
                 \\def\\delim#1.{\\hbox{\\a}}\\def\\grp#1{\\hbox{\\a}}\n\
                 \\def\\inner{\\delim\\a\\c\\a.\\grp{\\a\\c\\a}\\gdef\\e##1{\\a\\h1\\a}}\n\
                 \\def\\one{\\n=0 x\\begin{pic}\\a\\skipit\\inner\\global\\advance\\n1 \\end{pic}y\
                 \\message{[\\the\\n|\\the\\dimen1|\\meaning\\e]}}\n\
                 \\one\\one\\one\\let\\b\\else\\one\\one\\one\\let\\b\\relax\\one\\one\
                 \\let\\h=#\\one\\one\\one\\let\\h\\relax\\one\\one\
                 \\outer\\def\\c{}\\one\\one\\let\\c\\relax\\one\\one\\par\\showlists\\stop\n",
            ]
            .concat(),
        )],
        "pic",
    );
    assert!(stat(&s, "hits") >= 6, "{s}");
}

/// `t.tex`'s `\pfile` writes `p.tex` afresh from `\toks0`, `\toks2` and
/// `\toks4`, one line each.
const SPAN_PFILE: &str =
    "\\def\\pfile{\\immediate\\openout3=p.tex \\immediate\\write3{\\the\\toks0}\
    \\immediate\\write3{\\the\\toks2}\\immediate\\write3{\\the\\toks4}\\immediate\\closeout3 }\n\
    \\toks2={pt\\vrule height 5pt width 1pt\\global\\advance\\n by 1 }\\toks4={\\end{pic}}\n";

#[test]
fn a_spans_key_holds_its_lines_last_byte() {
    // read with `\endlinechar=-1`, a line's last byte is its last
    // character, not the end-of-line character: the first line of the
    // picture rewritten to end in `\kern 2` for `\kern 1` (the next line
    // begins with `pt`) is another key
    let s = check_files(
        "span-lastbyte",
        &[(
            "t.tex",
            &[
                SPAN_PRELUDE,
                SPAN_PFILE,
                "\\toks0={\\begin{pic}\\vrule width 3pt height 2pt\\kern1}\\pfile\n\
                 \\endlinechar=-1 \\one\\one\\endlinechar=13\n\
                 \\toks0={\\begin{pic}\\vrule width 3pt height 2pt\\kern2}\\pfile\n\
                 \\endlinechar=-1 \\one\\one\\endlinechar=13\n\
                 \\par\\showlists\\stop\n",
            ]
            .concat(),
        )],
        "pic",
    );
    assert_eq!(stat(&s, "hits"), 2, "{s}");
}

#[test]
fn a_spans_last_line_is_compared() {
    // the picture's last line rewritten (`\kern` before `\end{pic}`), the
    // lines before it as they were: the recorded lines are not the file's
    let s = check_files(
        "span-lastline",
        &[(
            "t.tex",
            &[
                SPAN_PRELUDE,
                SPAN_PFILE,
                "\\toks0={\\begin{pic}\\vrule width 3pt height 2pt\\kern1}\\toks2={pt\\vrule width 1pt}\n\
                 \\toks4={\\kern1pt\\end{pic}}\\pfile \\one\\one\n\
                 \\toks4={\\kern4pt\\end{pic}}\\pfile \\one\\one\n\
                 \\par\\showlists\\stop\n",
            ]
            .concat(),
        )],
        "pic",
    );
    assert_eq!(stat(&s, "hits"), 2, "{s}");
}

#[test]
fn a_spans_line_number_is_part_of_its_key() {
    // two equal pictures in one file, on lines 1-3 and 4-6: each is its
    // own key, and the line after each picture is the normal path's
    // (`\inputlineno`). (No `\advance\n` in them: the second would read
    // another `\n`.)
    let pic = "\\begin{pic}\\vrule width 3pt height 2pt\\kern2pt\n\
               \\vrule height 5pt width 1pt\\def\\x{y}\n\
               \\end{pic}\\message{[\\the\\inputlineno]}\n";
    let s = check_files(
        "span-lineno",
        &[
            ("p.tex", &[pic, pic].concat()),
            (
                "t.tex",
                &[SPAN_PRELUDE, "\\one\\one\\one\\par\\showlists\\stop\n"].concat(),
            ),
        ],
        "pic",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn a_span_in_a_longer_buffer_raises_its_high_mark() {
    // `max_buf_stack` ("b" in `\tracingstats`' memory usage): recorded
    // below the buffer's high mark, the picture is read again from a file
    // begun after a long line, where its lines raise the mark; it is not
    // replayed there
    let long = "x".repeat(300);
    let s = check_files(
        "span-highmark",
        &[
            ("p.tex", SPAN_PIC),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    &format!("%{long}\n"),
                    "\\one\\one\\one\n",
                    &format!("\\one\\one %{}\n", &long[..290]),
                    "\\one\\par\\showlists\\tracingstats=1 \\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn a_box_copied_to_itself_is_what_its_copy_is() {
    let s = check(
        "self-copy",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
         \\showboxdepth=100 \\showboxbreadth=100 \\tracingonline=0\n\
         \\def\\measure{\\begingroup\\setbox2\\hbox{\\vrule width 1pt}\\dimen0=\\wd2 \\endgroup}\n\
         \\def\\show#1{\\showbox#1 \\message{[\\the\\wd#1,\\the\\ht#1,\\the\\dp#1]}}\n\
         \\def\\fill#1{\\setbox#1\\vbox{\\hbox{\\vrule width 2pt height 3pt\\hskip 1pt plus 1fil\\special{a}\\mark{m}}\n\
           \\penalty3\\hrule\\insert7{\\hbox{}}\\kern2pt\\write3{\\a b}}}\n\
         \\def\\try#1{\\fill#1 \\setbox#1=\\copy#1 \\ht#1=9pt \\show#1\n\
           {\\setbox#1=\\copy#1 \\ht#1=8pt \\show#1 \\setbox#1=\\copy#1 \\wd#1=7pt \\show#1 }\\show#1\n\
           {\\global\\setbox#1=\\copy#1 \\dp#1=1pt }\\show#1\n\
           {\\setbox#1=\\copy#1 \\global\\setbox#1=\\copy#1 \\wd#1=2pt }\\show#1\n\
           {\\fill#1 \\setbox#1=\\copy#1 \\setbox0=\\box#1 \\show#1 }\\show#1\n\
           {\\globaldefs=1 \\setbox#1=\\copy#1 }{\\globaldefs=-1 \\global\\setbox#1=\\copy#1 \\wd#1=1pt }\\show#1\n\
           \\setbox1=\\copy#1 \\setbox#1=\\copy1 \\setbox#1=\\copy#1 \\wd1=0pt \\show#1\n\
           {\\tracingassigns=1 \\setbox#1=\\copy#1 }\\setbox#1=\\box9 \\setbox#1=\\copy#1 \\show#1 }\n\
         \\measure\\measure\\try{5}\\try{255}\\try{300}\\try{30000}\\measure\\end\n",
    );
    assert!(stat(&s, "hits") >= 1, "{s}");
}

/// A block (BOX-MEMO.md §24): an environment between two paragraphs, with
/// what LaTeX's lists and theorems do around theirs.
const BLOCK: &str = "\\begin{thm}\\w\\w\\hbox{\\w}\\w\\hfil\\penalty-10000 \\w\n\
    \\special{s}\\global\\advance\\n by 1 \\def\\x{y}\n\
    \n\
    \\noindent\\setbox2\\hbox{\\vrule height 9pt depth 3pt width 1pt}\\copy2 \\w\\g\\w\\w\\w\\w\\w\\par\\kern1pt\\penalty10000 \\vskip2pt\n\
    \\end{thm}\n";

/// `\block` reads it once; `thm` puts back a skip before it, sets
/// `\everypar` and a flag for the next paragraph, and reads the page.
const BLOCK_PRELUDE: &str =
    "\\def\\w{\\vrule width23pt height7pt\\hskip3pt plus2pt\\relax}\\def\\g{\\vrule width9pt height4pt depth2pt\\hskip3pt\\relax}\n\
     \\hsize=120pt \\parindent=10pt \\baselineskip=12pt \\lineskip=1pt\n\
     \\parskip=1pt plus 1pt \\maxdepth=2pt \\topskip=10pt \\tolerance=10000 \\hbadness=10000\n\
     \\output={\\message{[page \\the\\pagetotal]}\\showbox255 \\shipout\\box255}\n\
     \\def\\aftertrue{\\let\\ifafter\\iftrue}\\def\\afterfalse{\\let\\ifafter\\iffalse}\\afterfalse\n\
     \\def\\thm{\\par\\ifdim\\lastskip<5pt \\vskip-\\lastskip\\vskip5pt minus1pt \\fi\\penalty-51 \\parindent=0pt }\n\
     \\def\\endthm{\\par\\ifdim\\lastskip>0pt \\vskip-\\lastskip \\fi\\penalty-50 \\vskip4pt plus1pt \\prevdepth=1pt\n\
       \\global\\aftertrue\\global\\everypar{\\setbox0\\lastbox\\global\\afterfalse\\global\\everypar{}}}\n\
     \\def\\block{\\n=0 \\input p \\message{[\\the\\n|\\the\\lastskip|\\the\\lastpenalty|\\the\\prevdepth|\\ifafter y\\else n\\fi]}}\n";

fn check_block(tag: &str, block: &str, setup: &str, calls: &str) -> String {
    check_files(
        tag,
        &[
            ("p.tex", block),
            (
                "t.tex",
                &[
                    SPAN_PRELUDE,
                    BLOCK_PRELUDE,
                    setup,
                    "\n",
                    calls,
                    "\\par\\showlists\\vfill\\penalty-10000 \\stop\n",
                ]
                .concat(),
            ),
        ],
        "pic,*",
    )
}

#[test]
fn blocks_replay_between_paragraphs() {
    // the page's glue, \prevdepth, \everypar and the flags the block leaves
    // for the next paragraph, a paragraph or another block after it
    let s = check_block(
        "block",
        BLOCK,
        "\\vsize=400pt",
        "\\w\\par\\block \\w\\par\\block \\w\\par\\block \\w\\par\\block \\w\\par\\block\\block\\block\\block \\w\\par\n",
    );
    assert!(stat(&s, "hits") >= 3, "{s}");
}

#[test]
fn blocks_after_another_skip_or_depth_are_other_calls() {
    let s = check_block(
        "block-before",
        BLOCK,
        "\\vsize=900pt \\long\\def\\four#1{#1\\block#1\\block#1\\block#1\\block}",
        "\\w\\par\\four{\\w\\par}\\four{\\w\\par\\vskip3pt\\par}\\four{\\w\\par\\vskip7pt\\penalty4 }\\four{\\g\\par\\kern2pt\\penalty0 }\\four{\\w\\par\\prevdepth=-1000pt }\n",
    );
    assert!(stat(&s, "hits") >= 5, "{s}");
}

#[test]
fn blocks_where_the_page_ends() {
    // pages a few blocks long: replayed where the page goes on after them,
    // read normally where it ends in them, and its sums the normal ones
    for v in ["95pt", "110pt", "131pt", "150pt"] {
        let s = check_block(
            &format!("block-page-{v}"),
            BLOCK,
            &format!("\\vsize={v}"),
            &"\\w\\par\\block \\w\\w\\w\\w\\w\\w\\w\\w\\w\\par\\block ".repeat(12),
        );
        assert!(stat(&s, "hits") >= 1, "{s}");
    }
}

#[test]
fn blocks_that_read_the_page_are_for_that_page() {
    let s = check_block(
        "block-reads-page",
        "\\begin{thm}\\w\\par\\ifdim\\pagetotal>60pt \\vskip9pt \\fi \\w\\par\n\\end{thm}\n",
        "\\vsize=300pt",
        &"\\w\\par\\block ".repeat(12),
    );
    assert_eq!(stat(&s, "hits"), 0, "{s}");
}

#[test]
fn blocks_replay_the_calls_in_them_while_they_are_recorded() {
    // a picture and a measured call, seen before the block, are replayed
    // inside the block's recording: the block's entry reads and leaves what
    // they do
    let inner = "\\measure{\\vrule width 1pt\\global\\advance\\n1 \\def\\x{y}}";
    let s = check_block(
        "block-nested",
        &format!(
            "\\begin{{thm}}\\w{inner}\\w \\begin{{pic}}\\vrule width 3pt height 2pt\\kern2pt\n\
             \\vrule height 5pt width 1pt\\global\\advance\\n by 1 \\def\\x{{y}}\n\\end{{pic}}\n\
             \\w{inner}\\par\n\\end{{thm}}\n"
        ),
        "\\vsize=900pt \\def\\measure#1{\\begingroup\\setbox2\\hbox{#1}\\dimen0=\\wd2 \\box2 \\endgroup}\\def\\q{1}",
        "\\w\\par\\block \\w\\par\\block \\w\\par\\block \\w\\par\\block\n\
         \\def\\q{2}\\w\\par\\block \\message{\\meaning\\x}\\w\\par\\block \\w\\par\\block\\block\\block\n",
    );
    assert!(stat(&s, "hits") >= 6, "{s}");
}

#[test]
fn blocks_around_one_that_reads_the_page_are_for_that_page() {
    // the outer block reads nothing of the page itself. While its first line
    // is typed in (`\make`), only the inner one is recorded; then the outer
    // one is, the inner one replayed in it; and then the page is another
    // line down. The inner one shows `\pagetotal`, or asks for room as
    // needspace.sty does
    for (tag, inner) in [
        ("total", "\\hbox{\\vrule width\\pagetotal height1pt}"),
        (
            "needspace",
            "\\dimen3=\\pagegoal \\advance\\dimen3-\\pagetotal \\hbox{\\vrule width\\dimen3 height1pt}\\ifdim\\dimen3<152pt \\vskip9pt \\fi",
        ),
    ] {
        let s = check_block(
            &format!("block-inner-page-{tag}"),
            "",
            &format!(
                "\\vsize=200pt \\def\\inn{{\\par}}\\def\\endinn{{\\par}}\\long\\def\\pg#1{{#1\\block\\vfill\\penalty-10000 }}\\outputpenalty=-10000\n\
                 \\long\\def\\line#1{{\\immediate\\write3{{#1}}}}\\def\\make#1{{\\immediate\\openout3=p\\relax\n\
                 \\line{{\\string\\begin{{thm}}\\string\\def\\string\\z{{#1}}\\unexpanded{{\\w\\par}}}}\\line{{\\string\\begin{{inn}}\\unexpanded{{\\w\\par{inner}\\par}}}}\n\
                 \\line{{\\string\\end{{inn}}}}\\line{{\\unexpanded{{\\w\\par}}}}\\line{{\\string\\end{{thm}}}}\\immediate\\closeout3 }}"
            ),
            "\\make1\\pg{\\w\\par}\\make2\\pg{\\w\\par}\\make3\\pg{\\w\\par}\\make4\\pg{\\w\\par}\\pg{\\w\\par}\\pg{\\w\\par}\
             \\pg{\\w\\par\\w\\par}\\pg{\\w\\par\\w\\par}\\pg{\\w\\par\\w\\par\\w\\par}\\pg{\\w\\par}\n",
        );
        assert!(stat(&s, "nested_hits") >= 1, "{tag}: {s}");
        assert!(stat(&s, "hits") > stat(&s, "nested_hits") + 1, "{tag}: {s}");
    }
}

#[test]
fn blocks_that_read_the_page_are_for_its_maximum_depth() {
    // two pages with the same sums, begun with another \maxdepth: a deep
    // box moves \pagetotal by another amount
    let s = check_block(
        "block-page-depth",
        "\\begin{thm}\\w\\par\\hbox{\\vrule height4pt depth6pt width1pt}\\dimen3=\\pagetotal \\hbox{\\vrule width\\dimen3 height1pt}\\par\n\\end{thm}\n",
        "\\vsize=200pt \\def\\pg#1{\\maxdepth=#1\\w\\par\\maxdepth=2pt \\block\\vfill\\penalty-10000 }",
        "\\pg{2pt}\\pg{2pt}\\pg{2pt}\\pg{2pt}\\pg{9pt}\\pg{9pt}\\pg{2pt}\n",
    );
    assert!(stat(&s, "hits") >= 1, "{s}");
}

#[test]
fn blocks_with_a_destination_keep_its_rectangle_and_its_name() {
    // `fitr`'s rectangle: a replayed block's is the first of its name
    // shipped out, the page of the recorded ones thrown away
    let pdf = "\\vsize=300pt \\pdfoutput=1 \\pdfcompresslevel=0 \\pdfobjcompresslevel=0 \
               \\def\\drop{\\global\\setbox1\\box255 }\\def\\ship{\\shipout\\box255 }\\output={\\showbox255 \\out}\\let\\out\\drop\\outputpenalty=-10000 ";
    let s = check_block(
        "block-fitr",
        "\\begin{thm}\\pdfdest name{a} fitr width 11pt height 12pt depth 13pt\\w\\par\n\\end{thm}\n",
        pdf,
        "\\w\\par\\block\\w\\par\\block\\w\\par\\block\\vfill\\penalty-10000 \\let\\out\\ship\\w\\par\\block\\w\\par\\vfill\\penalty-10000 \n",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
    // a name a page has placed: `\pdfdest` complains where it is read and
    // leaves nothing, so what was recorded before that page is another call
    let s = check_block(
        "block-dest-twice",
        "\\begin{thm}\\w\\pdfdest name{a} fit\\w\\par\n\\end{thm}\n",
        pdf,
        "\\w\\par\\block\\w\\par\\block\\w\\par\\block\\vfill\\penalty-10000 \\let\\out\\ship\\w\\par\\block\\vfill\\penalty-10000 \
         \\w\\par\\block\\w\\par\\block\\vfill\\penalty-10000 \n",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn blocks_copy_a_foreign_boxs_list_and_take_back_a_skip() {
    // LaTeX's `\\strut` (`\\unhcopy` of a box made elsewhere, in another
    // file: its nodes keep that file's SyncTeX tag) and `\\unskip` of the
    // block's own last skip, and with nothing of its own there; another
    // strut is another call
    let s = check_block(
        "block-strut",
        "\\begin{thm}\\w\\par\\vskip4pt\\unskip\\penalty5 \\unskip\\unhcopy9 \\w\\unhcopy9 \\par\\kern3pt\\unkern\n\\end{thm}\n",
        "\\vsize=900pt \\setbox9\\hbox{\\vrule height9pt depth4pt width0pt}",
        "\\w\\par\\block \\w\\par\\block \\w\\par\\block \\w\\par\\block\n\
         \\setbox9\\hbox{\\vrule height8pt depth3pt width0pt}\\w\\par\\block \\w\\par\\block \\w\\par\\block \\w\\par\\block\n",
    );
    assert!(stat(&s, "hits") >= 4, "{s}");
}

#[test]
fn blocks_with_an_error_or_a_warning_are_read_normally() {
    for (tag, b) in [
        ("error", "\\begin{thm}\\w\\undefinedcs\\par\n\\end{thm}\n"),
        (
            "overfull",
            "\\begin{thm}\\hbadness=0 \\hbox to 1pt{\\vrule width 9pt}\\par\n\\end{thm}\n",
        ),
        ("mark", "\\begin{thm}\\w\\mark{m}\\par\n\\end{thm}\n"),
        (
            "insert",
            "\\begin{thm}\\w\\insert7{\\hbox{y}}\\par\n\\end{thm}\n",
        ),
        ("open", "\\begin{thm}\\w\\par\n\\end{thm}\\noindent\n"),
    ] {
        let s = check_block(
            &format!("block-{tag}"),
            b,
            "\\vsize=300pt",
            &"\\w\\par\\block ".repeat(6),
        );
        let hits = if tag == "open" { 6 } else { 0 };
        assert!(stat(&s, "hits") <= hits, "{tag}: {s}");
    }
}

#[test]
fn a_font_stretched_elsewhere_does_not_miss() {
    // (§29) A paragraph makes stretched fonts between the calls. The first
    // call sets letters without breaking a line, so it holds whatever
    // stretched fonts there are; the second breaks lines that stretch, so
    // it holds only with the ones it found
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let run = |tag: &str, body: &str| {
        let s = check_with(
            tag,
            &format!(
                "\\catcode`\\{{=1 \\catcode`\\}}=2 \\catcode`\\#=6 \\scrollmode\n\
                 \\font\\f=cmr10 \\f \\pdffontexpand\\f 30 30 1 autoexpand\n\
                 \\pdfadjustspacing=2 \\parindent=0pt \\tolerance=10000\n\
                 \\hbadness=10000 \\vbadness=10000 \\hfuzz=16383pt \\vfuzz=16383pt\n\
                 \\def\\para#1{{\\setbox1\\vbox{{\\hsize=#1 A word and a word and another word.\\par}}}}\n\
                 \\def\\measure{{\\begingroup\\setbox0{body}\\global\\dimen1=\\wd0 \\endgroup}}\n\
                 \\def\\show{{\\measure\\message{{[\\the\\dimen1]}}}}\n\
                 \\show\\para{{60pt}}\\show\\para{{63pt}}\\show\\para{{67pt}}\\show\\end\n"
            ),
            &[("cmr10.tfm", tfm.clone())],
        );
        stat(&s, "hits")
    };
    assert_eq!(run("stretch-elsewhere", "\\hbox{Aword}"), 3);
    let lines = "\\vbox{\\hsize=60pt A word and a word and another word.\\par}";
    assert!(run("stretch-inside", lines) < 3);
}

#[test]
fn a_fonts_limits_given_again_are_no_change() {
    // (§29; microtype gives them at every font it sets up) the same limits
    // again change nothing; another font's are a change
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let s = check_with(
        "limits-again",
        "\\catcode`\\{=1 \\catcode`\\}=2 \\scrollmode\n\
         \\font\\f=cmr10 \\f \\def\\limits{\\pdffontexpand\\f 30 30 1 autoexpand }\\limits\n\
         \\def\\measure{\\begingroup\\setbox0\\hbox{Aword}\\global\\dimen1=\\wd0 \\endgroup}\n\
         \\def\\show{\\measure\\message{[\\the\\dimen1]}}\n\
         \\show\\limits\\show\\limits\\show\n\
         \\font\\g=cmr10 at 9pt \\pdffontexpand\\g 20 20 1 autoexpand \\show\\show\\end\n",
        &[("cmr10.tfm", tfm)],
    );
    assert_eq!(stat(&s, "hits"), 3, "{s}");
}

#[test]
fn a_table_whose_cells_assign_a_million_times_is_replayed() {
    // (§31) each cell's group takes its assignments back; what they leave
    // is a counter, a macro and a macro let to another. The whole log is
    // past the bound, and was given up. (The names the cells make, the list
    // two macros share and the glue of the font are what a log shortened on
    // the way could lose.)
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let d = scratch("long-log");
    std::fs::write(d.join("cmr10.tfm"), tfm).unwrap();
    let src = "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode \\let\\bgroup={ \\let\\egroup=} \\let\\stop\\end \\font\\f=cmr10 \\f\n\
        \\def\\begin#1{\\begingroup\\csname#1\\endcsname}\\def\\end#1{\\csname end#1\\endcsname\\endgroup}\n\
        \\def\\ten#1{#1#1#1#1#1#1#1#1#1#1}\n\
        \\def\\cell{{\\ten{\\ten{\\dimen1=1pt \\def\\a{x}}}\\global\\advance\\count5 by1 \
        \\ifnum\\count5<20 \\expandafter\\gdef\\csname c\\the\\count5\\endcsname{\\a}\\fi \
        \\xdef\\b{\\the\\count5}\\global\\let\\d\\b \\skip3=\\fontdimen2\\f}}\n\
        \\def\\pic{\\setbox0\\hbox\\bgroup\\ten{\\ten{\\ten{\\ten{\\cell}}}}}\n\
        \\def\\endpic{\\egroup\\box0 }\n\
        \\def\\one{\\global\\count5=0 \\setbox1\\hbox{A \\begin{pic}\\vrule width 3pt\\end{pic}}%\n\
        \\message{[\\the\\count5|\\meaning\\d|\\ifx\\b\\d same\\fi|\\expandafter\\meaning\\csname c7\\endcsname]}}\n\
        \\one\\one\\one\\stop\n";
    let (s, log) = check_in(&d, "long-log", &[("t.tex", src)], "pic");
    assert!(
        log.contains("[10000|macro:->10000|same|macro:->\\a ]"),
        "{log}"
    );
    assert!(stat(&s, "span_hits") >= 1, "{s}");
}

#[test]
fn a_calls_alignment_names_no_file_once_it_is_set() {
    // a call that sets an alignment (or breaks a paragraph) leaves the file
    // its box reports would have named, `ls_pack_tag`, which nothing reads
    // once the alignment is set. Recorded in `t.tex` and replayed in
    // `u.tex`, the replay left the first file's where the normal path
    // leaves the second's, and the whole-state verifier called that a
    // difference (tools/fuzz-replay, seeds 700664 and 700759)
    let s = check_files(
        "pack-tag",
        &[
            ("u.tex", "\\measure{5pt}\\show\n"),
            (
                "t.tex",
                "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode \\dimendef\\h=3\n\
                 \\def\\measure#1{\\setbox0\\vbox{\\halign{##\\cr\\vrule height #1\\cr}}\\global\\h=\\ht0 }\n\
                 \\def\\show{\\message{[\\the\\h]}}\n\
                 \\measure{5pt}\\show\\measure{5pt}\\show\\input u \\show\\end\n",
            ),
        ],
        "",
    );
    assert!(stat(&s, "hits") >= 2, "{s}");
}

#[test]
fn a_margin_kerns_unset_halves_are_no_difference() {
    // pdfTeX's `new_margin_kern` leaves half of the width's word and half
    // of the character's as the memory had them. A picture with a paragraph
    // whose lines end in protruding commas, drawn again after other nodes
    // were freed, had other leftovers there than its recording, and
    // verification stopped on them (the pages were equal).
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let d = scratch("margin-kern");
    std::fs::write(d.join("cmr10.tfm"), tfm).unwrap();
    let src = "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode \\let\\bgroup={ \\let\\egroup=} \\let\\stop\\end\n\
        \\def\\begin#1{\\begingroup\\csname#1\\endcsname}\\def\\end#1{\\csname end#1\\endcsname\\endgroup}\n\
        \\font\\rm=cmr10 \\rm \\baselineskip=12pt \\tolerance=10000 \\hsize=60pt \\parindent=0pt \\pdfoutput=1\n\
        \\hbadness=10000 \\hfuzz=100pt \\pdfprotrudechars=2 \\rpcode\\rm`\\,=500 \\showboxdepth=9 \\showboxbreadth=99\n\
        \\def\\pic{\\setbox0\\hbox\\bgroup\\vbox\\bgroup}\\def\\endpic{\\par\\egroup\\egroup\\box0 }\n\
        \\def\\one{\\setbox8\\hbox{x \\input p y}\\showbox8 }\n\
        \\def\\junk{\\setbox4\\vbox{a, a, a, a, a, a, a, a, a, a, a, a, a, a, a, a, a, a,\\par}\\setbox4\\hbox{\\penalty1 \\kern2pt \\penalty3 \\kern4pt}\\setbox4\\hbox{}}\n\
        \\one\\junk\\one\\junk\\one\\stop\n";
    let pic = "\\begin{pic}a, a, a, a, a, a,\na, a, a, a, a, a, a, a, a, a, a,\n\\end{pic}\n";
    let (s, log) = check_in(&d, "margin-kern", &[("p.tex", pic), ("t.tex", src)], "pic");
    assert!(log.contains("\\kern"), "{log}");
    assert!(stat(&s, "span_hits") >= 2, "{s}");
}

#[test]
fn a_replay_leaves_prev_tail_where_the_call_does() {
    // pdfTeX's `prev_tail`, the tail before the last `tail_append`: a
    // letter due an auto kern after an empty discretionary tests
    // `link(prev_tail) = tail` to put the kern before the discretionary.
    // A replay appended the call's nodes and left `prev_tail` where it
    // was, so the kern came after the discretionary. (And a call whose
    // first node is such a letter reads the list from before it.)
    let Some(tfm) = cmr10() else {
        common::no_texlive();
        return;
    };
    let d = scratch("prev-tail");
    std::fs::write(d.join("cmr10.tfm"), tfm).unwrap();
    let src = "\\catcode`\\{=1 \\catcode`\\}=2 \\catcode`\\#=6 \\scrollmode\n\
        \\showboxdepth=100 \\showboxbreadth=1000 \\hsize=200pt \\tolerance=10000 \\font\\rm=cmr10 \\rm\n\
        \\pdfoutput=1 \\knbccode\\rm`b=300 \\pdfprependkern=1\n\
        \\def\\measure#1{a\\discretionary{}{}{}#1}\\def\\first#1{b#1}\n\
        \\setbox3\\hbox{\\measure{}b \\measure{}b \\measure{}b \\measure{\\kern1pt}b \\measure{\\kern1pt}b\n\
        \\measure{\\kern1pt\\unkern}b \\measure{\\kern1pt\\unkern}b}\\showbox3\n\
        \\let\\measure\\first \\setbox3\\hbox{a\\discretionary{}{}{}\\measure{}c a\\discretionary{}{}{}\\measure{}c\n\
        a\\discretionary{}{}{}\\measure{}c}\\showbox3\n\
        \\def\\measure#1{a\\discretionary{}{}{}}\\def\\late{\\pdfprependkern=0 \\measure{}\\pdfprependkern=1 b}\n\
        \\setbox3\\hbox{\\late\\late\\late\\late}\\showbox3 \\end\n";
    let (s, log) = check_in(&d, "prev-tail", &[("t.tex", src)], "");
    assert!(
        log.contains("\\kern 3.0 (for \\pdfprependkern/\\pdfappendkern)\n.\\discretionary"),
        "{log}"
    );
    assert!(stat(&s, "hits") >= 4, "{s}");
}
