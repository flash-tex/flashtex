//! External tools for the Unicode host (spec §6.4, "External tools"):
//! bibtex, biber and makeindex, when latexmk's rules say a compile needs
//! them, then a follow-up compile. bibtex and makeindex are the engine's
//! own ports, run in a child of this program (`proc::builtin`), so they
//! need no TeX Live, as in the pdfTeX host, and so is makeglossaries'
//! makeindex mode (`flashtex_engine::makeglossaries`, #2704); biber is the
//! user's TeX Live program.
//!
//! The rules (latexmk 4.87's, as the pdfTeX host applies them; the pdfTeX
//! host's own implementation, `flashtex_engine::host::external`, is bound
//! to its resident engine): **biber** when the run wrote `JOB.bcf`;
//! otherwise **bibtex** when `JOB.aux` names `\bibdata`, unless a `.bib`
//! file it names is missing (the document keeps its `.bbl`); **makeindex**
//! for `JOB.idx`. A rule runs when what its program reads changed since
//! its last run on this connection, or its output is missing.

use super::compile::Running;
use super::compile::{send_json, Job, Out};
use super::proc::{kill_group, Children};
use flashtex_display_list::json::{obj, s as js, Json};
use flashtex_display_list::kind;
use flashtex_display_list::sha256::sha256;
use flashtex_engine::host::contain::{self, Contained};
use flashtex_engine::host::external::{self, Programs};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the connection remembers of each rule: the state of its sources
/// at its last run, or when it was last reported skipped.
#[derive(Default)]
pub struct Memory {
    last: HashMap<String, [u8; 32]>,
    said: HashMap<String, [u8; 32]>,
}

impl Memory {
    /// How many programs a `skip` was said of that still holds: 0 takes the
    /// client's note of one down (`settled`'s `skipped`).
    pub fn skipped(&self) -> usize {
        self.said.len()
    }
}

struct Rule {
    tool: &'static str,
    /// The source, relative to the output directory.
    file: String,
    state: [u8; 32],
    /// The outputs it makes (a glossary per `\@newglossary` for
    /// makeglossaries), then its transcript.
    outputs: Vec<String>,
    log: String,
    /// `.bib` files it needs that do not exist.
    missing: Vec<String>,
    argv: Vec<String>,
    /// Why it is never run (a `skip`): a glossary made with xindy.
    refused: Option<&'static str>,
}

impl Rule {
    /// Its name in [`Memory`].
    fn key(&self) -> String {
        format!("{}:{}", self.tool, self.file)
    }
}

/// Why `r` is to run now, if it is; `have`: its outputs are there.
fn reason(r: &Rule, memory: &Memory, have: bool) -> Option<&'static str> {
    match memory.last.get(&r.key()) {
        None if have => Some("first run"),
        Some(s) if *s != r.state => Some("its sources changed"),
        _ if !have => Some("its output is missing"),
        _ => None,
    }
}

/// Whether [`after_compile`] would run a tool now. (Not one whose program
/// is still to be fetched: the passes go on without it.)
pub fn due(job: &Job, auto: bool, programs: &Programs, memory: &Memory) -> bool {
    auto && rules(job).iter().any(|r| {
        r.refused.is_none()
            && r.missing.is_empty()
            && reason(r, memory, outputs_state(job, &r.outputs).is_some()).is_some()
            && (super::proc::builtin(r.tool)
                || program(programs, r.tool).is_some()
                || (r.tool == "makeglossaries" && makeglossaries(programs).is_some()))
    })
}

/// The hash of a rule's outputs as they are, or `None` when there is none.
fn outputs_state(job: &Job, outputs: &[String]) -> Option<[u8; 32]> {
    let mut h = vec![];
    let mut any = false;
    for o in outputs {
        h.extend_from_slice(o.as_bytes());
        h.push(0);
        if let Some(d) = read_output(job, o) {
            any = true;
            h.extend_from_slice(&sha256(&d));
        }
        h.push(1);
    }
    any.then(|| sha256(&h))
}

/// makeglossaries' rule for JOB (latexmk's `glossaries_latexmkrc`, as the
/// pdfTeX host applies it, `host::external`): when `JOB.aux` names
/// glossaries (`\@newglossary{type}{log}{out}{in}`) and the run wrote the
/// main glossary's or the acronyms' input (`JOB.glo`, `JOB.acn`). Its state
/// is what makeglossaries reads of the `.aux`, each glossary's input and
/// the style.
fn glossaries_rule(job: &Job, aux: &str) -> Option<Rule> {
    let jn = &job.jobname;
    let mut state = vec![];
    let (mut outputs, mut inputs) = (vec![], vec![]);
    let mut ist = None;
    for l in aux.lines() {
        let keep = [
            "\\@newglossary{",
            "\\@istfilename{",
            "\\@glsorder{",
            "\\@xdylanguage{",
            "\\@gls@codepage{",
            "\\@gls@extramakeindexopts{",
        ];
        if !keep.iter().any(|k| l.starts_with(k)) {
            continue;
        }
        state.extend_from_slice(l.as_bytes());
        state.push(b'\n');
        let args: Vec<&str> = l
            .split('{')
            .skip(1)
            .map(|a| a.trim_end().trim_end_matches('}'))
            .collect();
        if l.starts_with("\\@newglossary{") && args.len() == 4 {
            inputs.push(format!("{jn}.{}", args[3]));
            outputs.push(format!("{jn}.{}", args[2]));
        } else if l.starts_with("\\@istfilename{") && args.len() == 1 {
            ist = Some(args[0].to_string());
        }
    }
    let wrote = [format!("{jn}.glo"), format!("{jn}.acn")];
    if outputs.is_empty()
        || !wrote
            .iter()
            .any(|f| inputs.contains(f) && read_output(job, f).is_some())
    {
        return None;
    }
    for f in inputs.iter().chain(ist.iter()) {
        state.extend_from_slice(f.as_bytes());
        state.push(0);
        if let Some(d) = read_output(job, f) {
            state.extend_from_slice(&sha256(&d));
        }
    }
    // xindy's style is a program the document writes: never run, said
    // (as the pdfTeX host says it)
    let xindy = ist
        .as_deref()
        .is_some_and(|s| s.trim_end_matches('"').ends_with(".xdy"));
    Some(Rule {
        tool: "makeglossaries",
        file: format!("{jn}.glo"),
        state: sha256(&state),
        outputs,
        log: format!("{jn}.glg"),
        missing: vec![],
        argv: vec![jn.clone()],
        refused: xindy.then_some(external::XINDY_REFUSED),
    })
}

/// What bibtex reads of the `.aux`: `\citation`, `\bibdata`, `\bibstyle`
/// and `\@input` lines.
fn aux_lines(aux: &str) -> (String, Vec<String>) {
    let mut rel = String::new();
    let mut bibs = vec![];
    for l in aux.lines() {
        if l.starts_with("\\citation")
            || l.starts_with("\\bibstyle")
            || l.starts_with("\\@input")
            || l.starts_with("\\bibdata")
        {
            rel.push_str(l);
            rel.push('\n');
            if let Some(d) = l
                .strip_prefix("\\bibdata{")
                .and_then(|r| r.strip_suffix('}'))
            {
                bibs.extend(
                    d.split(',')
                        .map(|b| b.trim().to_string())
                        .filter(|b| !b.is_empty()),
                );
            }
        }
    }
    (rel, bibs)
}

/// Where bibtex finds database `name` (with its `.bib`), as the pdfTeX
/// host's rule looks (`host::external`, latexmk's `$bibtex_fudge`): the
/// project, the output directory (biblatex's `JOB-blx.bib` with
/// `backend=bibtex`), then the TeX tree through the engine's resolver (the
/// bundle's without a TeX Live: `xampl.bib`, `biblatex-examples.bib`).
///
/// Under read confinement (`FLASHTEX_CONFINE_READS`) the pdfTeX host's
/// rules apply (`system::host_tool_read_ok`): an absolute, `~`, `$` or `..`
/// name is refused, and what is found must lie in the project, the output
/// directory or a confinement root, or be a TeX tree file. A refused name
/// is missing: it is neither read nor hashed, and bibtex is not run.
///
/// The rules are checked on the canonical path of the file actually opened
/// and read through that handle (`external::read_checked`), so a link
/// swapped between the check and the read is refused (REVIEW-SEC2 on #2403).
/// A search hit counts as a TeX tree file only if its path has no link.
fn read_bib(job: &Job, name: &str) -> Option<Vec<u8>> {
    if !flashtex_engine::system::input_name_confined_ok(name) {
        return None;
    }
    let read = |p: &Path, searched: bool| {
        external::read_checked(p, |real| {
            flashtex_engine::system::host_tool_read_ok(
                name,
                real,
                searched && real == p,
                &[&job.root, &job.output_dir],
            )
        })
    };
    let p = Path::new(name);
    if p.is_absolute() {
        return read(p, false);
    }
    for d in [&job.root, &job.output_dir] {
        let c = d.join(p);
        if c.is_file() {
            return read(&c, false);
        }
    }
    flashtex_engine::system::with_resolver_for("xelatex", |r| {
        r.find_ex(name, flashtex_engine::resolver::Format::Bib, true)
            .0
    })
    .filter(|p| p.is_absolute())
    .and_then(|p| read(&p, true))
}

/// A file in the output directory (a tool's output or log), read through
/// the capped, handle-checked reader; confined, it must resolve into the
/// project or the output directory.
fn read_output(job: &Job, name: &str) -> Option<Vec<u8>> {
    external::read_checked(&job.output_dir.join(name), |real| {
        flashtex_engine::system::host_tool_read_ok(name, real, false, &[&job.root, &job.output_dir])
    })
}

/// The data sources a `.bcf` names that biber would read. Confined, a
/// source that is not a plain file (`location=remote`, a URL) or not found
/// within the rules is missing, so biber does not run; unconfined nothing
/// is missing (biber resolves them itself), and found ones are hashed.
fn bcf_state(job: &Job, d: &[u8]) -> ([u8; 32], Vec<String>) {
    let confined = !flashtex_engine::system::input_name_confined_ok("/");
    let mut state = sha256(d).to_vec();
    let mut missing = vec![];
    for l in String::from_utf8_lossy(d).lines() {
        let l = l.trim();
        if !l.starts_with("<bcf:datasource") {
            continue;
        }
        let name = match (l.find('>'), l.rfind("</bcf:datasource>")) {
            (Some(a), Some(b)) if a < b => l[a + 1..b].to_string(),
            _ => l.to_string(),
        };
        let file = l.contains("type=\"file\"");
        match file.then(|| read_bib(job, &name)).flatten() {
            Some(b) => state.extend_from_slice(&sha256(&b)),
            None if confined && !missing.contains(&name) => missing.push(name),
            None => {}
        }
    }
    (sha256(&state), missing)
}

/// The bibtex rule for `base` (`base.aux`, whose text is `aux`), if it
/// names `\bibdata`.
fn bibtex_rule(job: &Job, base: &str, aux: &str) -> Option<Rule> {
    let (rel, bibs) = aux_lines(aux);
    if bibs.is_empty() {
        return None;
    }
    let mut state = rel.into_bytes();
    let mut missing = vec![];
    for b in &bibs {
        let name = if b.ends_with(".bib") {
            b.clone()
        } else {
            format!("{b}.bib")
        };
        match read_bib(job, &name) {
            Some(d) => state.extend_from_slice(&sha256(&d)),
            None => missing.push(name),
        }
    }
    Some(Rule {
        tool: "bibtex",
        file: format!("{base}.aux"),
        state: sha256(&state),
        outputs: vec![format!("{base}.bbl")],
        log: format!("{base}.blg"),
        missing,
        argv: vec![base.to_string()],
        refused: None,
    })
}

/// The `.bbl` files a log says the run read (`(DIR/X.bbl`, any directory:
/// `./` in the working directory, the `-output-directory`'s own path
/// otherwise, e.g. `(/abs/out/X.bbl` or `(out/X.bbl`) or looked for
/// (`No file X.bbl.`), by base name. TeX wraps log lines at
/// `max_print_line` (79 characters, counted as XeTeX counts them: one per
/// character, not byte), splitting a name in place (`(/abs/out/bu1` then
/// `.bbl)`), so a line of exactly 79 characters continues on the next one,
/// as latexmk rejoins them.
fn bbls_of_log(log: &str) -> Vec<String> {
    const MAX_PRINT_LINE: usize = 79;
    let mut v: Vec<String> = vec![];
    let mut add = |b: &str| {
        if !b.is_empty() && !b.contains(['/', '\\', ' ', '(', ')']) && !v.iter().any(|x| x == b) {
            v.push(b.to_string());
        }
    };
    let mut lines: Vec<String> = vec![];
    let mut cont = false;
    for l in log.lines() {
        match lines.last_mut() {
            Some(last) if cont => last.push_str(l),
            _ => lines.push(l.to_string()),
        }
        cont = l.chars().count() == MAX_PRINT_LINE;
    }
    for l in &lines {
        if let Some(rest) = l.strip_prefix("No file ") {
            let name = rest.trim_end().trim_end_matches('.');
            if let Some(b) = name.strip_prefix("./").unwrap_or(name).strip_suffix(".bbl") {
                add(b);
            }
        }
        // each `X.bbl` that ends a file name (then `)`, a space, `[`, or
        // the line's end) inside an open `(`: its base name is what lies
        // between the last `/`, `\` or `(` and `.bbl`
        let mut at = 0;
        while let Some(i) = l[at..].find(".bbl") {
            let dot = at + i;
            at = dot + 4;
            if !matches!(l.as_bytes().get(at), None | Some(b')' | b' ' | b'[')) {
                continue;
            }
            let Some(open) = l[..dot].rfind('(') else {
                continue;
            };
            let path = &l[open + 1..dot];
            let b = path.rsplit(['/', '\\']).next().unwrap_or(path);
            add(b);
        }
    }
    v
}

/// Whether the log says the run opened `file` (`(DIR/doc.sty`; TeX breaks a
/// long line anywhere).
fn log_names(log: &[u8], file: &str) -> bool {
    let text = String::from_utf8_lossy(log).replace(['\n', '\r'], "");
    text.contains(&format!("/{file}"))
}

fn rules(job: &Job) -> Vec<Rule> {
    let out = &job.output_dir;
    let jn = &job.jobname;
    let mut v = vec![];
    let bcf = out.join(format!("{jn}.bcf"));
    let aux =
        external::read(&out.join(format!("{jn}.aux"))).and_then(|d| String::from_utf8(d).ok());
    // Every source goes through the pdfTeX host's reader (`external::read`):
    // a regular file of at most the tools' 64 MiB limit, else missing.
    if let Some(d) = external::read(&bcf) {
        let (state, missing) = bcf_state(job, &d);
        v.push(Rule {
            tool: "biber",
            file: format!("{jn}.bcf"),
            state,
            outputs: vec![format!("{jn}.bbl")],
            log: format!("{jn}.blg"),
            missing,
            argv: vec![
                "--input-directory".into(),
                job.root.to_string_lossy().into_owned(),
                "--output-directory".into(),
                out.to_string_lossy().into_owned(),
                jn.clone(),
            ],
            refused: None,
        });
    } else if let Some(aux) = &aux {
        v.extend(bibtex_rule(job, jn, aux));
    }
    // multibib, bibunits, chapterbib: bibtex for each other `X.bbl` the run
    // read or looked for (its log, as latexmk reads it: `No file X.bbl.`,
    // `(DIR/X.bbl`) whose `X.aux` names `\bibdata`
    if external::read(&bcf).is_none() {
        let log = read_output(job, &format!("{jn}.log"))
            .map(|d| String::from_utf8_lossy(&d).into_owned())
            .unwrap_or_default();
        for base in bbls_of_log(&log) {
            if base == *jn || v.iter().any(|r| r.argv == [base.clone()]) {
                continue;
            }
            let Some(aux) = external::read(&out.join(format!("{base}.aux")))
                .and_then(|d| String::from_utf8(d).ok())
            else {
                continue;
            };
            v.extend(bibtex_rule(job, &base, &aux));
        }
    }
    // (with biber as with bibtex: latexmk's glossaries rule does not
    // depend on the bibliography's)
    // LaTeX's doc package (a `.dtx` file): its index and changes, with its
    // styles, as the pdfTeX host makes them (`external::uses_doc`). JOB.glo
    // is the changes unless the glossaries package wrote its style.
    let doc = read_output(job, &format!("{jn}.log")).is_some_and(|d| log_names(&d, "doc.sty"));
    let changes = doc
        && !aux
            .as_deref()
            .is_some_and(|a| a.contains("\\@istfilename{"));
    let gls = aux
        .as_deref()
        .filter(|_| !changes)
        .and_then(|a| glossaries_rule(job, a));
    // A file a glossary makes is makeglossaries' (glossaries.sty's
    // `numbers` glossary is JOB.nlo -> JOB.nls, its `index` JOB.idx ->
    // JOB.ind): makeindex with nomencl.ist (or the default style) accepts
    // none of its `\glossaryentry` lines and would leave an empty file.
    let made_by_glossaries: Vec<String> = gls.iter().flat_map(|g| g.outputs.clone()).collect();
    let glossary_makes = |f: &str| made_by_glossaries.iter().any(|o| o == f);
    let styled = |ist: &str, input: &str, made: &str, log: &str| {
        let d = external::read(&out.join(format!("{jn}.{input}")))?;
        Some(Rule {
            tool: "makeindex",
            file: format!("{jn}.{input}"),
            state: sha256(&d),
            outputs: vec![format!("{jn}.{made}")],
            log: format!("{jn}.{log}"),
            missing: vec![],
            argv: vec![
                format!("{jn}.{input}"),
                "-s".into(),
                ist.into(),
                "-o".into(),
                format!("{jn}.{made}"),
                "-t".into(),
                format!("{jn}.{log}"),
            ],
            refused: None,
        })
    };
    if changes {
        v.extend(styled("gglo.ist", "glo", "gls", "glg"));
    }
    v.extend(gls);
    if doc && !glossary_makes(&format!("{jn}.ind")) {
        v.extend(styled("gind.ist", "idx", "ind", "ilg"));
    } else if let Some(d) = external::read(&out.join(format!("{jn}.idx")))
        .filter(|_| !glossary_makes(&format!("{jn}.ind")))
    {
        v.push(Rule {
            tool: "makeindex",
            file: format!("{jn}.idx"),
            state: sha256(&d),
            outputs: vec![format!("{jn}.ind")],
            log: format!("{jn}.ilg"),
            missing: vec![],
            argv: vec!["-o".into(), format!("{jn}.ind"), format!("{jn}.idx")],
            refused: None,
        });
    }
    // nomencl, as latexmk's `nomenclature_latexmkrc` makes it
    if !glossary_makes(&format!("{jn}.nls")) {
        v.extend(styled("nomencl.ist", "nlo", "nls", "nlg"));
    }
    v
}

fn program<'a>(p: &'a Programs, tool: &str) -> Option<&'a PathBuf> {
    match tool {
        "biber" => p.biber.as_ref(),
        "bibtex" => p.bibtex.as_ref(),
        "makeglossaries" => None, // `makeglossaries`
        _ => p.makeindex.as_ref(),
    }
}

/// TeX Live's makeglossaries, beside its other programs.
fn makeglossaries(p: &Programs) -> Option<PathBuf> {
    p.bin
        .as_ref()
        .map(|b| b.join(flashtex_engine::os::exe_name("makeglossaries")))
        .filter(|p| p.is_file())
}

/// Run a program with a timeout, in a process group a cancel kills
/// (`proc.rs`); its exit code (`None`: timed out, cancelled or did not
/// start) and how long it took.
fn run(
    prog: &Path,
    argv: &[OsString],
    dir: &Path,
    env: &[(&str, String)],
    timeout: Duration,
    children: &Children,
    running: &Arc<Mutex<Running>>,
) -> (Option<i32>, f64) {
    let t = Instant::now();
    let mut c = children.tool(prog);
    c.args(argv)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (k, v) in env {
        c.env(k, v);
    }
    let mut child = {
        let mut r = running.lock().unwrap();
        if r.cancelled {
            return (None, 0.0);
        }
        let Ok(child) = c.spawn() else {
            return (None, 0.0);
        };
        r.group = Some(child.id());
        child
    };
    let code = loop {
        if let Ok(Some(s)) = child.try_wait() {
            break s.code();
        }
        if t.elapsed() > timeout {
            kill_group(child.id());
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    // reaped (a cancel killed the group already, and the wait ended)
    let mut r = running.lock().unwrap();
    r.group = None;
    let code = if r.cancelled { None } else { code };
    (code, t.elapsed().as_secs_f64() * 1e3)
}

/// After a compile: run what is due (policy `auto`) or say what would have
/// run (`off`). True when an output changed (a follow-up compile is due).
#[allow(clippy::too_many_arguments)]
pub fn after_compile(
    job: &Job,
    auto: bool,
    programs: &Programs,
    memory: &mut Memory,
    out: &Out,
    timeout: Duration,
    children: &Children,
    running: &Arc<Mutex<Running>>,
) -> (bool, bool) {
    let (mut ran, mut changed) = (false, false);
    let mut now = HashMap::new();
    for r in rules(job) {
        if running.lock().unwrap().cancelled {
            break;
        }
        let key = r.key();
        now.insert(key.clone(), r.state);
        // Through the capped, handle-checked reader: a `.bbl` that is a
        // FIFO, a device or a link out of the project is missing, never
        // opened blocking or read without limit (REVIEW-SEC2 on #2403).
        let have = outputs_state(job, &r.outputs);
        let Some(reason) = reason(&r, memory, have.is_some()) else {
            continue;
        };
        let skip = |why: &str, memory: &mut Memory| {
            if memory.said.get(&key) == Some(&r.state) {
                return;
            }
            memory.said.insert(key.clone(), r.state);
            send_json(
                out,
                kind::TOOL,
                &obj([
                    ("id", Json::Int(job.id)),
                    ("event", js("skip")),
                    ("tool", js(r.tool)),
                    ("file", js(r.file.clone())),
                    ("reason", js(why)),
                ]),
            );
        };
        if let Some(why) = r.refused {
            skip(why, memory);
            continue;
        }
        if !auto {
            skip("external tools are off for this project", memory);
            continue;
        }
        if !r.missing.is_empty() {
            skip(&format!("{} not found", r.missing.join(", ")), memory);
            continue;
        }
        let builtin = super::proc::builtin(r.tool)
            .then(|| PathBuf::from(format!("{}{}", super::proc::BUILTIN, r.tool)));
        // With no TeX Live biber: the pinned one (`bundle::biber`), fetched
        // now if the user agreed, else why not.
        let mut missing_why = format!("{} is not installed", r.tool);
        let fetched =
            if builtin.is_none() && r.tool == "biber" && program(programs, r.tool).is_none() {
                match flashtex_engine::bundle::biber::ensure() {
                    Ok(p) => Some(p),
                    Err(e) => {
                        missing_why = e;
                        None
                    }
                }
            } else {
                None
            };
        let mg = (r.tool == "makeglossaries")
            .then(|| makeglossaries(programs))
            .flatten();
        let Some(prog) = builtin
            .as_ref()
            .or_else(|| program(programs, r.tool))
            .or(fetched.as_ref())
            .or(mg.as_ref())
        else {
            skip(&missing_why, memory);
            continue;
        };
        now.remove(&key); // (it runs: no skip of it holds)
        send_json(
            out,
            kind::TOOL,
            &obj([
                ("id", Json::Int(job.id)),
                ("event", js("run")),
                ("tool", js(r.tool)),
                ("file", js(r.file.clone())),
                ("reason", js(reason)),
            ]),
        );
        let root = job.root.to_string_lossy().into_owned();
        let dir = job.output_dir.to_string_lossy().into_owned();
        let mut env = vec![
            ("BIBINPUTS", format!("{root}:{dir}:")),
            ("BSTINPUTS", format!("{root}:{dir}:")),
            ("INDEXSTYLE", format!("{root}:{dir}:")),
        ];
        // TeX Live's universal biber cannot unpack itself on macOS 26: run
        // this machine's slice of it (`flashtex_engine::host::macho`).
        let thin;
        let prog = if r.tool == "biber" {
            thin = flashtex_engine::host::macho::thin_program(
                prog,
                &flashtex_engine::host::macho::default_cache(),
            );
            &thin
        } else {
            prog
        };
        // makeglossaries runs makeindex or xindy through PATH, and an app
        // started from the Finder has launchd's PATH, without TeX Live's
        // bin: TeX Live's programs first, as the pdfTeX host runs a tool
        // (`host::external`'s `run_program`)
        if let Some(bin) = &programs.bin {
            let old = std::env::var("PATH").unwrap_or_default();
            env.push(("PATH", format!("{}:{old}", bin.display())));
        }
        // biber runs with limited access: it writes its outputs and a scratch
        // directory (`flashtex_engine::host::contain`)
        let mut argv: Vec<OsString> = vec![];
        let mut scratch = None;
        // why it did not start
        let mut failed: Option<String> = None;
        let program;
        let prog = if r.tool == "biber" {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("flashtex-biber-{}-{n}", std::process::id());
            let temp = std::env::temp_dir().join(name);
            // (`.bcf`: rewritten as UTF-8 when it is not; `.rng`: the schema
            // of a biblatexml source)
            let writes = ["bbl", "blg", "bcf", "rng"]
                .map(|e| job.output_dir.join(format!("{}.{e}", job.jobname)));
            let c = std::fs::create_dir_all(&temp)
                .map_err(|e| format!("{}: {e}", temp.display()))
                .and_then(|()| Contained::biber(prog, &writes, &temp));
            scratch = Some(temp);
            match c {
                Ok(c) => {
                    argv.extend(c.args);
                    let c_env = c.env.into_iter();
                    env.extend(c_env.map(|(k, v)| (k, v.to_string_lossy().into_owned())));
                    program = c.program;
                    &program
                }
                Err(e) => {
                    failed = Some(e);
                    prog
                }
            }
        } else {
            prog
        };
        argv.extend(r.argv.iter().map(OsString::from));
        let (code, ms) = if failed.is_some() {
            (None, 0.0)
        } else {
            run(
                prog,
                &argv,
                &job.output_dir,
                &env,
                timeout,
                children,
                running,
            )
        };
        if let Some(d) = scratch {
            let _ = std::fs::remove_dir_all(d);
            failed = failed.or_else(|| contain::refused(code).map(String::from));
        }
        if running.lock().unwrap().cancelled {
            // stopped part way: its output is not the run's, nor remembered
            break;
        }
        ran = true;
        memory.last.insert(key.clone(), r.state);
        let now = outputs_state(job, &r.outputs);
        let ch = now.is_some() && now != have;
        changed |= ch && code.is_some();
        let log_name = r.log.clone();
        let log_path = job.output_dir.join(&log_name);
        // (one that did not start left the last run's log)
        let log = (failed.is_none().then(|| read_output(job, &log_name)))
            .flatten()
            .map(|d| String::from_utf8_lossy(&d).into_owned())
            .unwrap_or_default();
        let msgs = match r.tool {
            "biber" => external::biber_messages(&log),
            "bibtex" => external::bibtex_messages(&log),
            _ => external::makeindex_messages(&log),
        };
        let errors = msgs.iter().filter(|m| m.error).count();
        let warnings = msgs.len() - errors;
        let status = match code {
            _ if failed.is_some() => "failed",
            None => "timeout",
            Some(_) if errors > 0 => "errors",
            Some(0) if warnings > 0 => "warnings",
            Some(0) => "ok",
            Some(_) => "error",
        };
        for m in &msgs {
            let mut j = vec![
                ("id".to_string(), Json::Int(job.id)),
                (
                    "severity".to_string(),
                    js(if m.error { "error" } else { "warning" }),
                ),
                ("message".to_string(), js(m.message.clone())),
                ("source".to_string(), js(r.tool)),
            ];
            if let Some(f) = &m.file {
                j.push(("file".into(), js(f.clone())));
            }
            if let Some(l) = m.line {
                j.push(("line".into(), Json::Int(l)));
            }
            send_json(out, kind::DIAGNOSTIC, &Json::Obj(j));
        }
        let mut done = vec![
            ("id", Json::Int(job.id)),
            ("event", js("done")),
            ("tool", js(r.tool)),
            ("file", js(r.file.clone())),
            ("status", js(status)),
            (
                "exit_code",
                code.map_or(Json::Null, |c| Json::Int(c as i64)),
            ),
            ("ms", Json::Num(ms)),
            ("changed", Json::Bool(ch)),
            ("warnings", Json::Int(warnings as i64)),
            ("errors", Json::Int(errors as i64)),
            ("log", js(log_path.to_string_lossy().into_owned())),
        ];
        if let Some(why) = failed {
            done.push(("message", js(why)));
        }
        let done = done.into_iter().map(|(k, v)| (k.to_string(), v));
        send_json(out, kind::TOOL, &Json::Obj(done.collect()));
    }
    // a skip that no longer holds is said again when it comes back
    if !running.lock().unwrap().cancelled {
        memory.said.retain(|k, s| now.get(k) == Some(s));
    }
    (ran, changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bibtex_reads_its_lines_of_the_aux() {
        let (rel, bibs) = aux_lines(
            "\\relax\n\\citation{a}\n\\newlabel{x}{{1}{1}}\n\\bibstyle{plain}\n\\bibdata{refs,more.bib}\n",
        );
        assert_eq!(
            rel,
            "\\citation{a}\n\\bibstyle{plain}\n\\bibdata{refs,more.bib}\n"
        );
        assert_eq!(bibs, ["refs", "more.bib"]);
    }

    /// A scratch project (`p/`, output `p/out/`) whose `.aux` names a
    /// project `.bib`, sentinel `.bib` files outside it (by absolute path,
    /// through `..`, through a link in the project) and a project `.bib`
    /// over the 64 MiB limit (sparse). Returns the job and the scratch
    /// directory.
    fn sentinel_job(tag: &str) -> (Job, PathBuf) {
        let base =
            std::env::temp_dir().join(format!("ft-xetex-tools-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (p, out, outside) = (base.join("p"), base.join("p/out"), base.join("outside"));
        std::fs::create_dir_all(&out).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let secret = outside.join("secret.bib");
        std::fs::write(&secret, "SECRET-OUTSIDE-READ").unwrap();
        std::fs::write(p.join("refs.bib"), "@misc{a}").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&secret, p.join("link.bib")).unwrap();
        std::fs::File::create(p.join("huge.bib"))
            .unwrap()
            .set_len((64 << 20) + 1)
            .unwrap();
        std::fs::write(
            out.join("main.aux"),
            format!(
                "\\bibdata{{refs,{},../outside/secret,link,huge}}\n",
                outside.join("secret").display()
            ),
        )
        .unwrap();
        let j = Json::parse(&format!(
            r#"{{"id": 1, "root": "{}", "main": "main.tex", "output_dir": "{}"}}"#,
            p.display(),
            out.display()
        ))
        .unwrap();
        (Job::parse(&j, &out).unwrap(), base)
    }

    /// #2649's review: a biber document gets the glossaries rule too, and
    /// glossaries' `numbers` glossary (JOB.nlo -> JOB.nls) is
    /// makeglossaries', not nomencl's makeindex rule's.
    #[test]
    fn glossaries_with_biber_and_numbers() {
        let base = std::env::temp_dir().join(format!("ft-xetex-glsnum-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let out = base.join("out");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("main.bcf"), "<bcf:controlfile/>\n").unwrap();
        std::fs::write(
            out.join("main.aux"),
            "\\relax\n\\@newglossary{main}{glg}{gls}{glo}\n\\@newglossary{numbers}{nlg}{nls}{nlo}\n\\@istfilename{main.ist}\n",
        )
        .unwrap();
        std::fs::write(out.join("main.glo"), "\\glossaryentry{a}{1}\n").unwrap();
        std::fs::write(out.join("main.nlo"), "\\glossaryentry{one}{1}\n").unwrap();
        let j = Json::parse(&format!(
            r#"{{"id": 1, "root": "{}", "main": "main.tex", "output_dir": "{}"}}"#,
            base.display(),
            out.display()
        ))
        .unwrap();
        let job = Job::parse(&j, &out).unwrap();
        let r = rules(&job);
        assert!(r.iter().any(|r| r.tool == "biber"));
        let gls = r
            .iter()
            .find(|r| r.tool == "makeglossaries")
            .expect("a glossaries rule beside biber's");
        assert_eq!(gls.outputs, ["main.gls", "main.nls"]);
        assert!(
            !r.iter().any(|r| r.file == "main.nlo"),
            "no nomencl makeindex on the numbers glossary"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// latexmk's nomencl and glossaries rules (its `nomenclature_latexmkrc`
    /// and `glossaries_latexmkrc`), as the pdfTeX host applies them:
    /// makeindex with `nomencl.ist` on `main.nlo`, and makeglossaries for
    /// every glossary `main.aux` names, its state each glossary's input.
    #[test]
    fn nomencl_and_glossaries_have_rules() {
        let base = std::env::temp_dir().join(format!("ft-xetex-gls-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let out = base.join("out");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("main.nlo"), "\\nomenclatureentry{v}{1}\n").unwrap();
        std::fs::write(
            out.join("main.aux"),
            "\\relax\n\\@newglossary{main}{glg}{gls}{glo}\n\\@newglossary{acronym}{alg}{acr}{acn}\n\\@istfilename{main.ist}\n\\@glsorder{word}\n",
        )
        .unwrap();
        std::fs::write(out.join("main.glo"), "\\glossaryentry{a}{1}\n").unwrap();
        std::fs::write(out.join("main.ist"), "% style\n").unwrap();
        let j = Json::parse(&format!(
            r#"{{"id": 1, "root": "{}", "main": "main.tex", "output_dir": "{}"}}"#,
            base.display(),
            out.display()
        ))
        .unwrap();
        let job = Job::parse(&j, &out).unwrap();
        let r = rules(&job);
        let nom = r
            .iter()
            .find(|r| r.file == "main.nlo")
            .expect("a nomencl rule");
        assert_eq!(nom.tool, "makeindex");
        assert_eq!(
            nom.argv,
            [
                "main.nlo",
                "-s",
                "nomencl.ist",
                "-o",
                "main.nls",
                "-t",
                "main.nlg"
            ]
        );
        assert_eq!(
            (nom.outputs.as_slice(), nom.log.as_str()),
            (&["main.nls".to_string()][..], "main.nlg")
        );
        let gls = r
            .iter()
            .find(|r| r.tool == "makeglossaries")
            .expect("a glossaries rule");
        assert_eq!(gls.argv, ["main"]);
        assert_eq!(gls.outputs, ["main.gls", "main.acr"]);
        // a new glossary entry changes its state
        let before = gls.state;
        std::fs::write(
            out.join("main.glo"),
            "\\glossaryentry{a}{1}\n\\glossaryentry{b}{2}\n",
        )
        .unwrap();
        let r = rules(&job);
        let gls = r.iter().find(|r| r.tool == "makeglossaries").unwrap();
        assert_ne!(gls.state, before);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A TeX Live program may run TeX Live's others through PATH (TeX
    /// Live's makeglossaries, with `FLASHTEX_MAKEINDEX=external`, runs
    /// `makeindex` or `xindy`; biber's wrapper may run its own), and an app
    /// started from the Finder or the Dock has launchd's PATH, without TeX
    /// Live's bin: the tool's PATH starts with the TeX Live programs'
    /// directory (as the pdfTeX host's `run_program` does). A fake biber
    /// calls a program found only in its own directory.
    #[test]
    fn tex_lives_programs_find_each_other_on_path() {
        let base = std::env::temp_dir().join(format!("ft-xetex-glspath-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (bin, out) = (base.join("bin"), base.join("out"));
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        let script = |p: &Path, body: &str| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(p, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        script(&bin.join("biber"), "ft-glspath-sentinel-program");
        script(
            &bin.join("ft-glspath-sentinel-program"),
            "echo made > main.bbl",
        );
        // the host's `--run-tool PROGRAM ARG...`, without the host
        let exe = base.join("exe");
        script(&exe, "shift; exec \"$@\"");
        std::fs::write(out.join("main.bcf"), "<bcf:controlfile/>\n").unwrap();
        let j = Json::parse(&format!(
            r#"{{"id": 1, "root": "{}", "main": "main.tex", "output_dir": "{}"}}"#,
            base.display(),
            out.display()
        ))
        .unwrap();
        let job = Job::parse(&j, &out).unwrap();
        let programs = Programs {
            bin: Some(bin.clone()),
            biber: Some(bin.join("biber")),
            ..Default::default()
        };
        let output: Out = Arc::new(Mutex::new(Box::new(std::io::sink())));
        let children = Children::new(&exe).unwrap();
        let running = Arc::new(Mutex::new(Running::default()));
        let r = after_compile(
            &job,
            true,
            &programs,
            &mut Memory::default(),
            &output,
            Duration::from_secs(20),
            &children,
            &running,
        );
        let made = std::fs::read_to_string(out.join("main.bbl")).ok();
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(made.as_deref(), Some("made\n"), "biber found its program");
        assert_eq!(r, (true, true));
    }

    /// A glossary made with xindy (`\@istfilename{JOB.xdy}`): its style is
    /// a program the document writes, so the rule is refused, and said.
    #[test]
    fn a_xindy_glossary_is_refused() {
        let base = std::env::temp_dir().join(format!("ft-xetex-glsxdy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let out = base.join("out");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(
            out.join("main.aux"),
            "\\relax\n\\@newglossary{main}{glg}{gls}{glo}\n\\@istfilename{main.xdy}\n",
        )
        .unwrap();
        std::fs::write(out.join("main.glo"), "(indexentry)\n").unwrap();
        let j = Json::parse(&format!(
            r#"{{"id": 1, "root": "{}", "main": "main.tex", "output_dir": "{}"}}"#,
            base.display(),
            out.display()
        ))
        .unwrap();
        let job = Job::parse(&j, &out).unwrap();
        let r = rules(&job);
        let gls = r.iter().find(|r| r.tool == "makeglossaries").unwrap();
        assert!(gls.refused.is_some_and(|w| w.contains("xindy")));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// makeglossaries' work is the engine's own (#2704), as bibtex's and
    /// makeindex's: the host runs `--run-tool flashtex:makeglossaries JOB` in
    /// the output directory (`flashtex_engine::makeglossaries`), with no TeX
    /// Live at all.
    #[test]
    fn makeglossaries_is_built_in() {
        if !super::super::proc::builtin("makeglossaries") {
            eprintln!("skipped: FLASHTEX_MAKEINDEX=external");
            return;
        }
        let base = std::env::temp_dir().join(format!("ft-xetex-glsbuiltin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let out = base.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let exe = base.join("exe");
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(
                &exe,
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > ran.txt\necho made > main.gls\n",
            )
            .unwrap();
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::write(
            out.join("main.aux"),
            "\\relax\n\\@newglossary{main}{glg}{gls}{glo}\n\\@istfilename{main.ist}\n",
        )
        .unwrap();
        std::fs::write(out.join("main.glo"), "\\glossaryentry{a}{1}\n").unwrap();
        let j = Json::parse(&format!(
            r#"{{"id": 1, "root": "{}", "main": "main.tex", "output_dir": "{}"}}"#,
            base.display(),
            out.display()
        ))
        .unwrap();
        let job = Job::parse(&j, &out).unwrap();
        let output: Out = Arc::new(Mutex::new(Box::new(std::io::sink())));
        let children = Children::new(&exe).unwrap();
        let running = Arc::new(Mutex::new(Running::default()));
        let r = after_compile(
            &job,
            true,
            &Programs::default(),
            &mut Memory::default(),
            &output,
            Duration::from_secs(20),
            &children,
            &running,
        );
        let ran = std::fs::read_to_string(out.join("ran.txt")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(ran, "--run-tool\nflashtex:makeglossaries\nmain\n");
        assert_eq!(r, (true, true));
    }

    /// With `-output-directory` (the app's DIR/out layout) TeX logs a read
    /// `.bbl` under that directory, and wraps the log at 79 characters,
    /// splitting a long path's name in place. TL2026 xelatex with
    /// `-output-directory=<abs>/My Dir/out[/aaaaaaaaaaaaaa]` logs exactly
    /// these lines (the wrapped one is 79 characters; `é` counts once).
    #[test]
    fn bbls_of_log_finds_output_directory_and_wrapped_names() {
        let wrapped =
            "(/Users/kubar/.cache/flashtex-agents/xe-fix-b/or2/My Dir/out/aaaaaaaaaaaaaa/bu1";
        assert_eq!(wrapped.chars().count(), 79);
        let log = format!(
            "(/Users/kubar/.cache/flashtex-agents/xe-fix-b/or2/My Dir/out/main.bbl)\n\
             (/Users/kubar/.cache/flashtex-agents/xe-fix-b/or2/My Dir/out/own.bbl) [1\n\
             (out/rel.bbl)\n\
             {wrapped}\n.bbl)\n\
             éééééxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx(./bu\n\
             2.bbl [2])\n"
        );
        assert_eq!(bbls_of_log(&log), ["main", "own", "rel", "bu1", "bu2"]);
        // not a file name's end, not inside `(`, or a closed `(`
        assert!(bbls_of_log("x.bbl.\n(./main.aux) y.bbl\nz.bblx)\n").is_empty());
    }

    /// multibib and bibunits: a bibtex rule for each other `.bbl` the log
    /// says the run read or looked for, whose `.aux` names `\bibdata`.
    #[test]
    fn multibib_and_bibunits_get_a_bibtex_rule_each() {
        assert_eq!(
            bbls_of_log(
                "No file own.bbl.\n(./main.aux) (./bu1.bbl [1]) (./bu2.bbl)\nNo file main.bbl.\n"
            ),
            ["own", "bu1", "bu2", "main"]
        );
        let base = std::env::temp_dir().join(format!("ft-xetex-mbib-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let out = base.join("out");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(base.join("refs.bib"), "@misc{a, title={A}}\n").unwrap();
        std::fs::write(
            out.join("main.aux"),
            "\\relax\n\\citation{a}\n\\bibstyle{plain}\n\\bibdata{refs}\n",
        )
        .unwrap();
        std::fs::write(
            out.join("own.aux"),
            "\\relax\n\\citation{a}\n\\bibstyle{plain}\n\\bibdata{refs}\n",
        )
        .unwrap();
        // looked for, but its .aux names no database: no rule
        std::fs::write(out.join("sw.aux"), "\\relax\n").unwrap();
        // an .aux the run did not look for the .bbl of: no rule
        std::fs::write(out.join("old.aux"), "\\relax\n\\bibdata{refs}\n").unwrap();
        std::fs::write(
            out.join("main.log"),
            "No file own.bbl.\nNo file sw.bbl.\n(./main.bbl)\n",
        )
        .unwrap();
        let j = Json::parse(&format!(
            r#"{{"id": 1, "root": "{}", "main": "main.tex", "output_dir": "{}"}}"#,
            base.display(),
            out.display()
        ))
        .unwrap();
        let job = Job::parse(&j, &out).unwrap();
        let bib: Vec<Vec<String>> = rules(&job)
            .into_iter()
            .filter(|r| r.tool == "bibtex")
            .map(|r| r.argv)
            .collect();
        assert_eq!(bib, [vec!["main".to_string()], vec!["own".to_string()]]);
        let _ = std::fs::remove_dir_all(&base);
    }

    fn missing_bibs(job: &Job) -> Vec<String> {
        let r = rules(job);
        assert_eq!(r.len(), 1, "one bibtex rule");
        assert_eq!(r[0].tool, "bibtex");
        r[0].missing.clone()
    }

    /// REVIEW-SEC (#2324, #2026): the rules read and hashed `.bib` files
    /// outside the project after every compile, tools on or off, with no
    /// size limit. Confined, only the project's own `.bib` is read; the
    /// sentinels outside count as missing. Runs in a child process, because
    /// confinement is read from the environment once per process.
    #[test]
    fn confined_rules_read_no_bib_outside_the_project() {
        const CHILD: &str = "FLASHTEX_TEST_TOOLS_CONFINED_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let (job, base) = sentinel_job("confined");
            let missing = missing_bibs(&job);
            let _ = std::fs::remove_dir_all(&base);
            assert_eq!(
                missing,
                [
                    format!("{}.bib", base.join("outside/secret").display()),
                    "../outside/secret.bib".into(),
                    "link.bib".into(),
                    "huge.bib".into(),
                ]
            );
            println!("CONFINED-CHILD-CHECKED");
            return;
        }
        let refused =
            std::env::temp_dir().join(format!("ft-xetex-tools-refused-{}", std::process::id()));
        let _ = std::fs::remove_file(&refused);
        let o = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "host::tools::tests::confined_rules_read_no_bib_outside_the_project",
                "--test-threads=1",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("FLASHTEX_CONFINE_READS", "1")
            .env("FLASHTEX_CONFINE_REFUSED", &refused)
            .env_remove("FLASHTEX_CONFINE_ROOTS")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&o.stdout);
        assert!(
            o.status.success() && text.contains("CONFINED-CHILD-CHECKED"),
            "confined child failed: {text}{}",
            String::from_utf8_lossy(&o.stderr)
        );
        // Each refusal is listed for the app's Problems rows, the link with
        // where it leads (`host_tool_read_ok` notes it, as the pdfTeX host's
        // `tool_input_ok` does); the over-limit file is not a refusal.
        let lines = std::fs::read_to_string(&refused).unwrap_or_default();
        let _ = std::fs::remove_file(&refused);
        let lines: Vec<&str> = lines.lines().collect();
        assert_eq!(lines.len(), if cfg!(unix) { 3 } else { 2 }, "{lines:?}");
        assert!(lines[0].ends_with("/outside/secret.bib"), "{lines:?}");
        assert_eq!(lines[1], "../outside/secret.bib");
        if cfg!(unix) {
            assert!(
                lines[2].starts_with("link.bib\t") && lines[2].ends_with("/outside/secret.bib"),
                "{lines:?}"
            );
        }
    }

    /// The control: unconfined (pdfTeX's own rules), every sentinel is
    /// found, so the confined test above can see a read. The over-limit
    /// file is missing either way.
    #[test]
    fn unconfined_rules_find_every_bib_but_the_huge_one() {
        if std::env::var_os("FLASHTEX_CONFINE_READS").is_some() {
            return;
        }
        let (job, base) = sentinel_job("open");
        let missing = missing_bibs(&job);
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(missing, ["huge.bib"]);
    }

    /// REVIEW-SEC2 on #2403: `after_compile` read the `.bbl` with
    /// `std::fs::read` before the `auto` check, so a `main.bbl` FIFO blocked
    /// the host on `open` with tools off, and a link to `/dev/zero` read
    /// without limit. Now it is missing, and the call returns at once.
    #[cfg(unix)]
    #[test]
    fn a_fifo_or_device_bbl_does_not_block_or_flood_after_compile() {
        for (tag, device) in [("fifo", false), ("zero", true)] {
            let (job, base) = sentinel_job(&format!("bbl-{tag}"));
            let bbl = job.output_dir.join("main.bbl");
            if device {
                std::os::unix::fs::symlink("/dev/zero", &bbl).unwrap();
            } else {
                let c = std::ffi::CString::new(bbl.as_os_str().as_encoded_bytes()).unwrap();
                assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
            }
            assert_eq!(read_output(&job, "main.bbl"), None);
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let out: Out = Arc::new(Mutex::new(Box::new(std::io::sink())));
                let programs = Programs {
                    bin: None,
                    bibtex: None,
                    biber: None,
                    makeindex: None,
                    makeglossaries: None,
                    kpsewhich: None,
                };
                let children = Children::new(Path::new("/nonexistent/flashtex-sentinel")).unwrap();
                let running = Arc::new(Mutex::new(Running::default()));
                let r = after_compile(
                    &job,
                    false,
                    &programs,
                    &mut Memory::default(),
                    &out,
                    Duration::from_secs(1),
                    &children,
                    &running,
                );
                let _ = tx.send(r);
            });
            let r = rx.recv_timeout(Duration::from_secs(5));
            let _ = std::fs::remove_dir_all(&base);
            assert_eq!(r, Ok((false, false)), "after_compile with a {tag} main.bbl");
        }
    }

    /// REVIEW-SEC2 on #2403: biber reads the `.bcf`'s data sources itself,
    /// unconfined. Confined, a source outside the project, through a link,
    /// or remote is missing, so biber does not run; the project's own is not.
    #[test]
    fn confined_biber_rule_checks_the_bcf_data_sources() {
        const CHILD: &str = "FLASHTEX_TEST_TOOLS_BCF_CHILD";
        let bcf = |job: &Job, base: &Path| {
            let src = |s: &str| {
                format!("<bcf:datasource type=\"file\" datatype=\"bibtex\" glob=\"false\">{s}</bcf:datasource>\n")
            };
            let d = format!(
                "<bcf:bibdata section=\"0\">\n{}{}{}{}<bcf:datasource type=\"url\" datatype=\"bibtex\">https://example.invalid/x.bib</bcf:datasource>\n</bcf:bibdata>\n",
                src("refs.bib"),
                src(&base.join("outside/secret.bib").display().to_string()),
                src("../outside/secret.bib"),
                src("link.bib"),
            );
            std::fs::write(job.output_dir.join("main.bcf"), d).unwrap();
            let r = rules(job);
            assert_eq!(r[0].tool, "biber");
            r[0].missing.clone()
        };
        if std::env::var_os(CHILD).is_some() {
            let (job, base) = sentinel_job("bcf-confined");
            let missing = bcf(&job, &base);
            let _ = std::fs::remove_dir_all(&base);
            assert_eq!(
                missing,
                [
                    base.join("outside/secret.bib").display().to_string(),
                    "../outside/secret.bib".into(),
                    "link.bib".into(),
                    "https://example.invalid/x.bib".into(),
                ]
            );
            println!("BCF-CHILD-CHECKED");
            return;
        }
        if std::env::var_os("FLASHTEX_CONFINE_READS").is_none() {
            // The control: unconfined, biber resolves its sources itself.
            let (job, base) = sentinel_job("bcf-open");
            let missing = bcf(&job, &base);
            let _ = std::fs::remove_dir_all(&base);
            assert!(missing.is_empty(), "{missing:?}");
        }
        let o = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "host::tools::tests::confined_biber_rule_checks_the_bcf_data_sources",
                "--test-threads=1",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("FLASHTEX_CONFINE_READS", "1")
            .env_remove("FLASHTEX_CONFINE_ROOTS")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&o.stdout);
        assert!(
            o.status.success() && text.contains("BCF-CHILD-CHECKED"),
            "confined child failed: {text}{}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
}
