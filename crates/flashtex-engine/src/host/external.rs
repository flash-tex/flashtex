//! External tools for the engine host (lane P5-EXTERNAL-TOOLS, owner
//! decision 2026-09-30 "4A"): bibtex, biber and makeindex (and nomencl's
//! makeindex and makeglossaries), run for a
//! compile when latexmk would run them, and folded into the incremental
//! compile (DESIGN.md §4.4, §4.5, §5.5). bibtex and makeindex are the
//! engine's own ports, run in-process (lane RUST-TOOLS: `crate::bibtex`,
//! `crate::makeindex`), and so is makeglossaries' makeindex mode
//! (`crate::makeglossaries`, #2704), so they need no TeX Live and work from
//! the bundle alone; biber is the user's TeX Live program.
//!
//! **When (latexmk's rules, `latexmk.pl` 4.87 `rdb_set_latex_deps`,
//! `parse_aux`, `parse_bcf`, `rdb_rerun_needed`).** After a compile:
//!
//! * **biber** when the run wrote `JOB.bcf` (biblatex): its sources are the
//!   `.bcf` and the data sources it names (`<bcf:datasource type="file"
//!   datatype="bibtex">`). No bibtex rule then.
//! * **bibtex**, otherwise, for each `.bbl` the run read or looked for
//!   (`\bibliography`: `\@input@{\jobname.bbl}`; bibunits, chapterbib) whose
//!   `.aux` the run wrote and names `\bibdata`: its sources are the `.aux`
//!   (with the `.aux` files it `\@input`s), the `.bib` files of `\bibdata`
//!   and the `.bst` of `\bibstyle`. Only the lines bibtex reads
//!   (`\citation`, `\bibdata`, `\bibstyle`, `\@input`) count: bibtex ignores
//!   the rest, so its `.bbl` is a function of them and of the files.
//! * **makeindex** for each `.idx` the run wrote: `makeindex -o X.ind X.idx`,
//!   unless the document made and read that index itself (imakeidx's
//!   `\write18`, [`made_by_the_run`]). With the doc package (a `.dtx`
//!   file) it runs with doc's style, `gind.ist`, and for its list of changes
//!   `makeindex X.glo -s gglo.ist -o X.gls` (latexmk has no rule for these;
//!   `l3build doc` runs them, [`uses_doc`]).
//! * **nomencl and glossaries**, as the custom rules latexmk ships for them
//!   (TeX Live 2026 `example_rcfiles/nomenclature_latexmkrc`,
//!   `glossaries_latexmkrc`): for each `X.nls` the run read or looked for
//!   whose `X.nlo` it wrote, `makeindex X.nlo -s nomencl.ist -o X.nls -t
//!   X.nlg`; for each `X.gls` or `X.acr` whose `X.glo` or `X.acn` it wrote,
//!   `makeglossaries X`, which makes every glossary the `.aux` names
//!   (`\@newglossary`) with makeindex: the engine's port of its makeindex
//!   mode, `makeindex [-l] -s X.ist -t X.glg -o X.gls X.glo` for each
//!   (`crate::makeglossaries`), or TeX Live's script with
//!   `FLASHTEX_MAKEINDEX=external`. A glossary of another name the run read
//!   or looked for (`\newglossary`, glossaries' `.ist` written) is
//!   makeglossaries' too, where latexmk's rule covers the main glossary and
//!   the acronyms only. makeglossaries puts what the `.aux` says into a
//!   shell command, so it gets a rebuilt one, of checked names only
//!   (`glossary_aux`); xindy's styles are programs, and refused. bib2gls
//!   (glossaries-extra's `record`) is not run, only reported.
//!
//! A rule runs when its sources' state differs from the state of its last
//! run (latexmk compares checksums the same way), or its output is missing
//! or not what that run made. Like latexmk's default (`$bibtex_use = 1`),
//! bibtex and biber are **not** run when a `.bib` file they need does not
//! exist: the document then uses the `.bbl` it has (an arXiv source ships
//! one). After the tools, the host compiles again (the changed `.bbl` or
//! `.ind` is a changed input: the resident engine restarts before its
//! first read, L3, and the `.aux` passes follow, L5), and then asks again,
//! until nothing changes or `MAX_ROUNDS` rounds.
//!
//! **How.** Never on the keystroke path: the engine thread only copies the
//! few files a rule reads (the `.aux` chain, the `.bcf`, the `.idx`: a
//! consistent snapshot, since the next compile rewrites them) after `DONE`
//! is out, and a worker thread does the rest: checksums, the run (in a
//! scratch directory, with a timeout, its terminal captured), and the
//! installation of the outputs (an atomic rename into the output directory,
//! and only when they changed). The worker reports `TOOL` messages and the
//! tools' warnings and errors as `DIAGNOSTIC`s to the client, then asks the
//! engine thread for the follow-up compile. The programs run as latexmk
//! runs them (`$bibtex_fudge`, `$makeindex_fudge`): bibtex and makeindex in
//! the directory of the `.aux`/`.idx` with `BIBINPUTS`/`BSTINPUTS` starting
//! with the project directory; biber with `--input-directory` the project.
//! The in-process ports run the same way: in the scratch directory as their
//! working directory, the project and output directories searched first
//! (`crate::bibtex::EngineHost::first`), kpathsea's path through the
//! engine's resolver. `FLASHTEX_BIBTEX=external` and
//! `FLASHTEX_MAKEINDEX=external` run TeX Live's programs instead.
//!
//! **Trust (DESIGN.md §4.5).** External programs are off unless the client
//! says `"external_tools": "auto"` in its `COMPILE` (the app does so for a
//! trusted project) or the host was started with `--external-tools auto`.
//! When off, the host says what it would have run (`TOOL` `skip`).

use super::server::{self, Conn};
use crate::persist::hash128;
use crate::system::ReadLog;
use flashtex_display_list::diag::Diag;
use flashtex_display_list::json::{obj, s as js, Json};
use flashtex_display_list::kind;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Tool rounds (tools, then a compile) after one compile of the client's,
/// at most: latexmk's `$max_repeat`.
pub const MAX_ROUNDS: usize = 5;

/// Diagnostics sent per tool run, at most.
const MAX_DIAGNOSTICS: usize = 50;

/// Whether the host may run external programs for a compile.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Policy {
    Off,
    Auto,
}

impl Policy {
    pub fn parse(s: &str) -> Option<Policy> {
        match s {
            "off" => Some(Policy::Off),
            "auto" => Some(Policy::Auto),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Policy::Off => "off",
            Policy::Auto => "auto",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tool {
    Bibtex,
    Biber,
    Makeindex,
    /// makeindex on nomencl's `X.nlo` with `nomencl.ist`.
    Nomencl,
    /// TeX Live's `makeglossaries` on the glossaries package's files.
    Makeglossaries,
    /// pythontex's `X.pytxcode`: never run (it executes the document's
    /// code, which restricted shell escape refuses too), only reported.
    Pythontex,
    /// bib2gls on glossaries-extra's `\glsxtr@resource`: not run (a Java
    /// program FlashTeX does not have), only reported.
    Bib2gls,
    /// makeindex on the index of the doc package (`.dtx` files) with its
    /// `gind.ist`.
    DocIndex,
    /// makeindex on doc's `\changes`, `X.glo`, with its `gglo.ist`.
    DocChanges,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Tool::Bibtex => "bibtex",
            Tool::Biber => "biber",
            Tool::Makeindex | Tool::Nomencl | Tool::DocIndex | Tool::DocChanges => "makeindex",
            Tool::Makeglossaries => "makeglossaries",
            Tool::Pythontex => "pythontex",
            Tool::Bib2gls => "bib2gls",
        }
    }

    /// The extension of the file the rule makes, and of its log (for
    /// makeglossaries, those of the main glossary; a rule's
    /// [`Rule::outputs`] lists every file it makes).
    fn outputs(self) -> (&'static str, &'static str) {
        match self {
            Tool::Bibtex | Tool::Biber => ("bbl", "blg"),
            Tool::Makeindex | Tool::DocIndex => ("ind", "ilg"),
            Tool::Nomencl => ("nls", "nlg"),
            Tool::Makeglossaries | Tool::DocChanges => ("gls", "glg"),
            Tool::Pythontex => ("pytxmcr", "plg"),
            Tool::Bib2gls => ("glstex", "glg"),
        }
    }
}

/// The user's TeX Live programs (found as the engine finds TeX Live,
/// without a shell environment: `crate::resolver::discover_texlive`); `bin`
/// is `None` without a TeX Live (bundle mode).
#[derive(Clone, Debug, Default)]
pub struct Programs {
    pub bin: Option<PathBuf>,
    pub bibtex: Option<PathBuf>,
    pub biber: Option<PathBuf>,
    pub makeindex: Option<PathBuf>,
    pub makeglossaries: Option<PathBuf>,
    pub kpsewhich: Option<PathBuf>,
}

impl Programs {
    pub fn discover() -> Programs {
        let Some(bin) = crate::resolver::find_texlive_bin() else {
            return Programs::default();
        };
        let get = |n: &str| Some(bin.join(crate::os::exe_name(n))).filter(|p| p.is_file());
        Programs {
            bibtex: get("bibtex"),
            biber: get("biber"),
            makeindex: get("makeindex"),
            makeglossaries: get("makeglossaries"),
            kpsewhich: get("kpsewhich"),
            bin: Some(bin),
        }
    }

    fn get(&self, t: Tool) -> Option<&PathBuf> {
        match t {
            Tool::Bibtex => self.bibtex.as_ref(),
            Tool::Biber => self.biber.as_ref(),
            Tool::Makeindex | Tool::Nomencl | Tool::DocIndex | Tool::DocChanges => {
                self.makeindex.as_ref()
            }
            Tool::Makeglossaries => self.makeglossaries.as_ref(),
            Tool::Pythontex | Tool::Bib2gls => None,
        }
    }

    /// Whether rules of `t` run in-process: makeindex (`crate::makeindex`),
    /// makeglossaries (`crate::makeglossaries`, with that makeindex) and
    /// bibtex (`crate::bibtex`) unless `FLASHTEX_MAKEINDEX=external` or
    /// `FLASHTEX_BIBTEX=external`, with or without a TeX Live.
    fn in_process(t: Tool) -> bool {
        match t {
            #[cfg(feature = "makeindex")]
            Tool::Makeindex
            | Tool::Nomencl
            | Tool::DocIndex
            | Tool::DocChanges
            | Tool::Makeglossaries => crate::makeindex::in_process(),
            #[cfg(feature = "bibtex")]
            Tool::Bibtex => crate::bibtex::in_process(),
            _ => false,
        }
    }

    /// How a rule of `t` runs: in-process ([`Programs::in_process`]), else
    /// as the TeX Live program, if there is one, else (biber) as the pinned
    /// biber already fetched (`bundle::biber`; fetching is the worker's,
    /// [`fetch_biber`]).
    fn runner(&self, t: Tool) -> Option<Runner> {
        if Self::in_process(t) {
            return Some(Runner::InProcess);
        }
        self.get(t).cloned().map(Runner::Program).or_else(|| {
            #[cfg(feature = "distribution")]
            if t == Tool::Biber {
                let spec = crate::bundle::biber::configured()?;
                let cache = crate::bundle::default_cache_dir()?;
                let exe = crate::bundle::biber::cached_path(&cache, &spec);
                return exe.is_file().then_some(Runner::Program(exe));
            }
            None
        })
    }

    /// Why no rule of `t` can run (no in-process port and no program).
    fn missing(&self, t: Tool) -> String {
        match &self.bin {
            Some(bin) => format!(
                "{} is not in the TeX Live the host found ({})",
                t.name(),
                bin.display()
            ),
            None => {
                let why = match t {
                    Tool::Biber => {
                        "FlashTeX runs bibtex and makeindex itself, but biber is \
                         TeX Live's program (install TeX Live to use biblatex with biber)"
                    }
                    Tool::Bibtex => "FLASHTEX_BIBTEX=external asks for TeX Live's bibtex",
                    Tool::Makeindex | Tool::Nomencl | Tool::DocIndex | Tool::DocChanges => {
                        "FLASHTEX_MAKEINDEX=external asks for TeX Live's makeindex"
                    }
                    Tool::Makeglossaries => {
                        "FLASHTEX_MAKEINDEX=external asks for TeX Live's makeglossaries"
                    }
                    Tool::Pythontex => PYTHONTEX_REFUSED,
                    Tool::Bib2gls => BIB2GLS_REFUSED,
                };
                format!(
                    "{} is not available: no TeX Live is installed, and {why}",
                    t.name()
                )
            }
        }
    }

    /// For `HELLO.texmf.tools`: each program's path, `"built-in"` for the
    /// engine's own port, or null.
    pub fn json(&self) -> Json {
        let p = |t: Tool, x: &Option<PathBuf>| {
            if Self::in_process(t) {
                return js("built-in");
            }
            x.as_ref()
                .map(|p| js(p.display().to_string()))
                .unwrap_or(Json::Null)
        };
        obj([
            ("bibtex", p(Tool::Bibtex, &self.bibtex)),
            ("biber", p(Tool::Biber, &self.biber)),
            ("makeindex", p(Tool::Makeindex, &self.makeindex)),
            (
                "makeglossaries",
                p(Tool::Makeglossaries, &self.makeglossaries),
            ),
        ])
    }
}

/// With no TeX Live biber: the pinned biber, fetched now if the user agreed
/// (`bundle::biber::ensure`, on the tools' worker thread), or why not. None
/// for the other tools.
fn fetch_biber(t: Tool) -> Option<Result<PathBuf, String>> {
    #[cfg(feature = "distribution")]
    if t == Tool::Biber {
        return Some(crate::bundle::biber::ensure());
    }
    let _ = t;
    None
}

// (a snapshot crosses from a settled export's pass to the host:
// `super::passreport`)
crate::codec_enum!(Tool {
    Bibtex,
    Biber,
    Makeindex,
    Nomencl,
    Makeglossaries,
    Pythontex,
    Bib2gls,
    DocIndex,
    DocChanges,
});
crate::codec_struct!(RuleKey { tool, base });
crate::codec_struct!(Rule {
    key,
    relevant,
    files,
    bib,
    bst,
    made,
    logs,
    refused,
});

impl crate::persist::Codec for Snapshot {
    fn enc(&self, w: &mut Vec<u8>) {
        for p in [&self.root, &self.out] {
            p.as_os_str().as_encoded_bytes().to_vec().enc(w);
        }
        self.rules.enc(w);
    }
    fn dec(r: &mut crate::persist::Reader) -> Result<Snapshot, String> {
        Ok(Snapshot {
            root: crate::os::path_from_bytes(&Vec::<u8>::dec(r)?),
            out: crate::os::path_from_bytes(&Vec::<u8>::dec(r)?),
            rules: Vec::dec(r)?,
        })
    }
}

/// The host's settings for external tools.
#[derive(Clone, Debug)]
pub struct Config {
    pub programs: Programs,
    /// For a `COMPILE` that does not say (`external_tools`).
    pub default: Policy,
    /// Per tool run.
    pub timeout: Duration,
}

/// One rule: a tool and the file it runs on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RuleKey {
    pub tool: Tool,
    /// The source's base name relative to the output directory, without
    /// its extension (`main` for `main.aux`, `main.bcf`, `main.idx`).
    pub base: String,
}

impl RuleKey {
    fn source(&self) -> String {
        let ext = match self.tool {
            Tool::Bibtex => "aux",
            Tool::Biber => "bcf",
            Tool::Makeindex | Tool::DocIndex => "idx",
            Tool::Nomencl => "nlo",
            Tool::Makeglossaries | Tool::DocChanges => "glo",
            Tool::Pythontex => "pytxcode",
            Tool::Bib2gls => "aux",
        };
        format!("{}.{ext}", self.base)
    }
}

/// A rule as a compile left it: its sources, copied.
#[derive(Clone, Debug)]
struct Rule {
    key: RuleKey,
    /// What the tool reads of the files the engine writes (the lines
    /// bibtex reads of the `.aux` chain; the `.bcf`; the `.idx`).
    relevant: Vec<u8>,
    /// Files to put in the scratch directory: (path relative to the
    /// output directory, content).
    files: Vec<(String, Vec<u8>)>,
    /// Data files the tool reads, by the names the document gives
    /// (`\bibdata`, `bcf:datasource`), and the style (`\bibstyle`).
    bib: Vec<String>,
    bst: Option<String>,
    /// The files the tool makes, relative to the output directory: the
    /// ones the document reads first (`.bbl`, `.ind`, each glossary's
    /// output), then the logs.
    made: Vec<String>,
    logs: Vec<String>,
    /// Why the host never runs this rule (`TOOL` `skip`): pythontex, or a
    /// glossary makeglossaries cannot be trusted with ([`glossary_aux`]).
    refused: Option<String>,
}

impl Rule {
    /// A rule of a tool that makes one file and its log
    /// ([`Tool::outputs`]).
    fn single(key: RuleKey, relevant: Vec<u8>, files: Vec<(String, Vec<u8>)>) -> Rule {
        let (ext, log) = key.tool.outputs();
        let (made, logs) = (
            vec![format!("{}.{ext}", key.base)],
            vec![format!("{}.{log}", key.base)],
        );
        Rule {
            key,
            relevant,
            files,
            bib: vec![],
            bst: None,
            made,
            logs,
            refused: None,
        }
    }
}

/// What a compile left for the tools (taken on the engine thread).
#[derive(Clone, Debug)]
pub struct Snapshot {
    root: PathBuf,
    out: PathBuf,
    rules: Vec<Rule>,
}

impl Snapshot {
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// A compile stopped for good (`diags`, its errors) inside a file a tool
    /// made, an index say (`\index{x@\input nofile }`): that file is
    /// removed, and true returned for the document to be compiled again
    /// without it. If the tools made it of an earlier text, they run again
    /// after that compile, as from scratch: before, a corrected entry never
    /// got to makeindex, and the document had no PDF until its output folder
    /// was deleted. If they made it just now (`made_now`), the caller leaves
    /// the document without it, and the client is told. Never where the
    /// output directory is the project's own or holds it: the file may be
    /// the author's.
    pub(crate) fn drop_a_bad_file(
        &self,
        diags: impl IntoIterator<Item = Diag>,
        made_now: bool,
        conn: &Conn,
        id: i64,
    ) -> bool {
        let stop = diags.into_iter().find(|d| d.fatal).and_then(|d| d.file);
        let Some((rule, made)) = stop.and_then(|f| self.remove_made(Path::new(&f))) else {
            return false;
        };
        if made_now && conn.minor >= 2 {
            let kv = [
                ("id", Json::Int(id)),
                ("event", js("skip")),
                ("tool", js(rule.key.tool.name())),
                ("file", js(rule.key.source())),
                (
                    "reason",
                    js(format!("left out: LaTeX stopped in {made}, which it made")),
                ),
            ];
            server::send_json(&conn.out, kind::TOOL, &obj(kv));
        }
        true
    }

    /// Remove `file` if a rule makes it (`main.ind`): the rule, and the
    /// file's name.
    fn remove_made(&self, file: &Path) -> Option<(&Rule, &str)> {
        let (root, out) = (
            self.root.canonicalize().ok()?,
            self.out.canonicalize().ok()?,
        );
        if root.starts_with(&out) {
            return None;
        }
        let file = file.canonicalize().ok()?;
        let found = self.rules.iter().find_map(|r| {
            let m = r.made.iter().find(|m| out.join(m) == file)?;
            Some((r, m.as_str()))
        })?;
        std::fs::remove_file(&file).ok()?;
        Some(found)
    }

    /// Every file the snapshot read and hashes for its rules' state, as
    /// each rule names it (relative to the output directory, or as the
    /// `.aux` named it), in order (tests check what a confined host read).
    pub fn files_read(&self) -> Vec<&str> {
        self.rules
            .iter()
            .flat_map(|r| r.files.iter().map(|(n, _)| n.as_str()))
            .collect()
    }
}

/// The largest file a rule reads or hashes (an `.aux`, a `.bib`, an
/// `.idx`): the tools' own limit (`flashtex_makeindex::MAX_INPUT`,
/// `flashtex_bibtex::MAX_INPUT`).
const MAX_INPUT: u64 = 64 << 20;

/// A file's bytes, if it is a regular file (after following links) of at
/// most [`MAX_INPUT`] bytes: a `refs.bib` that is a link to `/dev/zero`, a
/// FIFO or a huge file is treated as missing, never read into memory.
///
/// The file is opened first (non-blocking on unix, so opening a FIFO with
/// no writer cannot hang the host) and the checks use the opened handle's
/// metadata (`fstat`), then the bytes are read from that same handle: a
/// swap of the name between check and read cannot substitute another file.
pub fn read(p: &Path) -> Option<Vec<u8>> {
    read_checked(p, |_| true)
}

/// [`read`], and also `ok(real)` for `real`, the canonical path of `p`,
/// which must be the very file that was opened (same device and inode), so
/// a link swapped after the check is refused rather than followed
/// (REVIEW-SEC2 on #2403).
pub fn read_checked(p: &Path, ok: impl FnOnce(&Path) -> bool) -> Option<Vec<u8>> {
    read_handle(open_nonblocking(p)?, p, ok)
}

fn open_nonblocking(p: &Path) -> Option<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(libc::O_NONBLOCK);
    }
    o.open(p).ok()
}

/// The checks of [`read_checked`] on `f`, opened from `p`.
fn read_handle(f: std::fs::File, p: &Path, ok: impl FnOnce(&Path) -> bool) -> Option<Vec<u8>> {
    use std::io::Read;
    let m = f.metadata().ok()?;
    if !m.is_file() || m.len() > MAX_INPUT {
        return None;
    }
    let real = std::fs::canonicalize(p).ok()?;
    if !ok(&real) {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let r = std::fs::metadata(&real).ok()?;
        if (r.dev(), r.ino()) != (m.dev(), m.ino()) {
            return None;
        }
    }
    let mut d = vec![];
    f.take(MAX_INPUT + 1).read_to_end(&mut d).ok()?;
    (d.len() as u64 <= MAX_INPUT).then_some(d)
}

/// `path` (as the run named it) relative to `out`, if it is there.
fn rel_to(root: &Path, out: &Path, path: &str) -> Option<String> {
    let p = Path::new(path);
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.join(path.strip_prefix("./").unwrap_or(path))
    };
    let r = abs.strip_prefix(out).ok()?;
    let s = r.to_string_lossy().into_owned();
    (!s.is_empty()).then_some(s)
}

/// The `.aux` lines bibtex reads, and the files it `\@input`s, from `out`.
/// `\@input` paths are relative to the directory bibtex runs in (the
/// output directory).
///
/// Confined (`FLASHTEX_CONFINE_READS`), each `.aux` passes the engine's
/// confinement rules for a tool's input (`system::tool_input_ok`, with the
/// project `root` and the output directory for roots) before it is read or
/// hashed: an `\@input` name that is absolute, starts with `~`, has `$` or
/// a `..` component, or resolves (links followed) outside the output
/// directory, the project and the allowed roots is not read, as if
/// missing, and is listed with the other refused reads
/// (`FLASHTEX_CONFINE_REFUSED`). So a
/// document cannot make the host read a file outside the project by
/// writing its name into the `.aux` (#2057's survey; this runs after every
/// compile, before the tools' policy is looked at). Unconfined, nothing
/// changes: bibtex itself (`openin_any = a`) reads such names.
///
/// A file is read once however it is spelled (`a.aux`, `./a.aux`, a link
/// to it: repeats are found by canonical path), and the chain reads at
/// most [`MAX_INPUT`] bytes in all: otherwise one `.aux` that `\@input`s
/// itself under many spellings would make the host hold a full copy per
/// spelling (REVIEW-SEC on #2324).
#[allow(clippy::too_many_arguments)]
fn aux_chain(
    root: &Path,
    out: &Path,
    rel: &str,
    relevant: &mut Vec<u8>,
    files: &mut Vec<(String, Vec<u8>)>,
    bib: &mut Vec<String>,
    bst: &mut Option<String>,
    depth: usize,
) {
    let mut seen = vec![];
    aux_chain_in(root, out, rel, relevant, files, &mut seen, bib, bst, depth);
}

/// [`aux_chain`], with `seen`: the canonical paths of `files`.
#[allow(clippy::too_many_arguments)]
fn aux_chain_in(
    root: &Path,
    out: &Path,
    rel: &str,
    relevant: &mut Vec<u8>,
    files: &mut Vec<(String, Vec<u8>)>,
    seen: &mut Vec<PathBuf>,
    bib: &mut Vec<String>,
    bst: &mut Option<String>,
    depth: usize,
) {
    if depth > 20 || files.iter().any(|(r, _)| r == rel) {
        return;
    }
    let path = out.join(rel);
    let total: u64 = files.iter().map(|(_, d)| d.len() as u64).sum();
    if total >= MAX_INPUT {
        return;
    }
    // The confinement rule and the repeat check run on the canonical path
    // of the file actually opened, and the bytes come from that handle, so
    // a link swapped between check and read is refused (REVIEW-SEC2 on
    // #2324).
    let mut checked = None;
    let Some(d) = read_checked(&path, |real| {
        if seen.iter().any(|s| s == real)
            || !crate::system::tool_input_ok(rel, real, false, &[root, out])
        {
            return false;
        }
        checked = Some(real.to_path_buf());
        true
    }) else {
        return;
    };
    let Some(real) = checked else { return };
    if total + d.len() as u64 > MAX_INPUT {
        return;
    }
    // (listed before the files it inputs: a cycle stops here)
    seen.push(real);
    files.push((rel.to_string(), d.clone()));
    for line in d.split(|&c| c == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let arg = |p: &[u8]| -> Option<String> {
            let rest = line.strip_prefix(p)?;
            let end = rest.iter().rposition(|&c| c == b'}')?;
            Some(String::from_utf8_lossy(&rest[..end]).into_owned())
        };
        if line.starts_with(b"\\citation{") {
            relevant.extend_from_slice(line);
            relevant.push(b'\n');
        } else if let Some(a) = arg(b"\\bibdata{") {
            relevant.extend_from_slice(line);
            relevant.push(b'\n');
            for n in a.split(',') {
                if !bib.iter().any(|b| b == n) {
                    bib.push(n.to_string());
                }
            }
        } else if let Some(a) = arg(b"\\bibstyle{") {
            relevant.extend_from_slice(line);
            relevant.push(b'\n');
            *bst = Some(a);
        } else if let Some(a) = arg(b"\\@input{") {
            relevant.extend_from_slice(line);
            relevant.push(b'\n');
            aux_chain_in(root, out, &a, relevant, files, seen, bib, bst, depth + 1);
        }
    }
}

/// Copy a rule's files (`Rule::files`, named as the `.aux` named them)
/// into the tool's scratch directory; the last write error, if any.
///
/// A name that is absolute or has a `..` component would place the write
/// outside `scratch` (a write `openout_any = p` refuses): it is never
/// copied, confined or not, so the tool sees it as missing (REVIEW-SEC on
/// #2324).
fn copy_to_scratch(scratch: &Path, files: &[(String, Vec<u8>)]) -> Option<String> {
    let mut problem = None;
    for (rel, d) in files {
        if !Path::new(rel)
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        {
            continue;
        }
        let p = scratch.join(rel);
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = std::fs::write(&p, d) {
            problem = Some(format!("{}: {e}", p.display()));
        }
    }
    problem
}

/// The data sources a `.bcf` names (`parse_bcf`): its local BibTeX files.
/// `confined` (a confined host, `FLASHTEX_CONFINE_READS`; #2026 review):
/// every data source, of every type (`file` or `url`, as biblatex writes
/// for `location=remote`) and data type (`biblatexml`, `ris`, ...), so
/// each must be found where confinement allows (`Job::find`) or biber does
/// not run: a `.bltxml` named outside the roots, or a URL, is missing.
pub fn bcf_sources(d: &[u8], confined: bool) -> Vec<String> {
    let t = String::from_utf8_lossy(d);
    let mut v = vec![];
    for l in t.lines() {
        let l = l.trim();
        if !l.starts_with("<bcf:datasource") {
            continue;
        }
        if !confined && (!l.contains("type=\"file\"") || !l.contains("datatype=\"bibtex\"")) {
            continue;
        }
        let (Some(a), Some(b)) = (l.find('>'), l.rfind("</bcf:datasource>")) else {
            continue;
        };
        if a < b {
            let n = l[a + 1..b].to_string();
            if !v.contains(&n) {
                v.push(n);
            }
        }
    }
    v
}

/// Whether the run's own `\write18{makeindex ...}` (imakeidx's at
/// `\printindex`) made the `X.ind` that is in `out` from the `X.idx` the
/// run left there, `idx`, and the run read it. The index it typeset is then
/// current and has the options the document gave (a style, `-r`), and the
/// rule is not due. latexmk ends with that `.ind` too: it runs its own
/// makeindex, without those options, and then the document, whose
/// `\write18` makes it again. Here the rule would find the file is not what
/// it made, and run every round.
fn made_by_the_run(j: &ReadLog, out: &Path, base: &str, idx: &[u8]) -> bool {
    let key = |ext: &str| {
        let p = out.join(format!("{base}.{ext}"));
        crate::system::file_key(&p.to_string_lossy())
    };
    let (idx_key, ind_key, idx) = (key("idx"), key("ind"), Some(hash128(idx)));
    let named = |p: &str, k: &str| crate::system::file_key(p) == k;
    crate::system::external_effects()
        .iter()
        .rev()
        .filter_map(|e| e.memo.as_ref())
        .find(|m| m.writes.iter().any(|(p, _)| named(p, &ind_key)))
        .is_some_and(|m| {
            m.status == 0
                && m.reads.iter().any(|(p, h)| *h == idx && named(p, &idx_key))
                && m.writes.iter().any(|(p, h)| {
                    named(p, &ind_key)
                        && h.is_some()
                        && *h == crate::system::disk_hash(p)
                        && j.files.iter().any(|f| {
                            f.closed_at.is_none()
                                && (Some(f.hash) == *h || f.seen == *h)
                                && named(&f.path, &ind_key)
                        })
                })
        })
}

/// Whether the document is typeset with LaTeX's doc package, as a `.dtx`
/// file is: its index and its list of changes are for makeindex with
/// `gind.ist` and `gglo.ist` (doc.sty's own instructions, and what
/// `l3build doc` runs). Its entries are `level>key=text`, which the default
/// style reads as other text: LaTeX then stops in the `.ind` (`array.dtx`).
fn uses_doc(j: &ReadLog) -> bool {
    j.files.iter().any(|f| {
        Path::new(&f.path)
            .file_name()
            .is_some_and(|n| n == "doc.sty")
    })
}

/// What the tools may need after a compile of `jobname` whose output
/// directory is `out` (relative paths are the project's), from the run's
/// journal: the files it wrote and the `.bbl` files it read or looked for.
pub fn snapshot(root: &Path, out: &Path, jobname: &str, journal: Option<&ReadLog>) -> Snapshot {
    let out = if out.is_absolute() {
        out.to_path_buf()
    } else {
        root.join(out)
    };
    let mut rules = vec![];
    let Some(j) = journal else {
        return Snapshot {
            root: root.to_path_buf(),
            out,
            rules,
        };
    };
    let written: Vec<String> = j
        .outputs
        .iter()
        .filter_map(|p| rel_to(root, &out, p))
        .collect();
    let bcf = format!("{jobname}.bcf");
    if written.contains(&bcf) {
        if let Some(d) = read(&out.join(&bcf)) {
            let bib = bcf_sources(&d, crate::system::reads_are_confined());
            let key = RuleKey {
                tool: Tool::Biber,
                base: jobname.to_string(),
            };
            rules.push(Rule {
                bib,
                ..Rule::single(key, d.clone(), vec![(bcf, d)])
            });
        }
    } else {
        // The .bbl files the run read or looked for, by base name.
        let mut bbls: Vec<String> = vec![];
        let mut note = |name: &str| {
            let n = name.strip_prefix("./").unwrap_or(name);
            let Some(b) = n.strip_suffix(".bbl") else {
                return;
            };
            let base = match rel_to(root, &out, n) {
                Some(r) => r.strip_suffix(".bbl").unwrap_or(&r).to_string(),
                None if !Path::new(n).is_absolute() => b.to_string(),
                None => return,
            };
            if !bbls.contains(&base) {
                bbls.push(base);
            }
        };
        for l in j.lookups.iter() {
            note(&l.name);
        }
        for f in j.files.iter() {
            note(&f.path);
        }
        for base in bbls {
            let aux = format!("{base}.aux");
            if !written.contains(&aux) {
                continue; // a foreign .bbl (latexmk: not this run's .aux)
            }
            let (mut relevant, mut files, mut bib, mut bst) = (vec![], vec![], vec![], None);
            aux_chain(
                root,
                &out,
                &aux,
                &mut relevant,
                &mut files,
                &mut bib,
                &mut bst,
                0,
            );
            if bib.is_empty() {
                continue; // no \bibdata: nothing for bibtex
            }
            let key = RuleKey {
                tool: Tool::Bibtex,
                base,
            };
            rules.push(Rule {
                bib,
                bst,
                ..Rule::single(key, relevant, files)
            });
        }
    }
    let doc = uses_doc(j);
    for w in &written {
        let Some(base) = w.strip_suffix(".idx") else {
            continue;
        };
        if let Some(d) = read(&out.join(w)) {
            if made_by_the_run(j, &out, base, &d) {
                continue;
            }
            let key = RuleKey {
                tool: if doc { Tool::DocIndex } else { Tool::Makeindex },
                base: base.to_string(),
            };
            rules.push(Rule::single(key, d.clone(), vec![(w.clone(), d)]));
        }
    }
    // latexmk's custom dependencies for nomencl and glossaries
    // (`example_rcfiles/nomenclature_latexmkrc`, `glossaries_latexmkrc`,
    // TeX Live 2026): a rule for each `X.nls`, `X.gls` or `X.acr` the run
    // read or looked for whose source (`X.nlo`, `X.glo`, `X.acn`) it wrote.
    let looked: Vec<String> = j
        .lookups
        .iter()
        .map(|l| l.name.as_str())
        .chain(j.files.iter().map(|f| f.path.as_str()))
        .filter_map(|n| {
            let n = n.strip_prefix("./").unwrap_or(n);
            match rel_to(root, &out, n) {
                Some(r) => Some(r),
                None if !Path::new(n).is_absolute() => Some(n.to_string()),
                None => None,
            }
        })
        .collect();
    let mut glossary_bases: Vec<String> = vec![];
    // (the glossaries package writes a style for its own, and may be loaded
    // without making any: flowfram.dtx)
    let wrote_a_style = ["ist", "xdy"]
        .iter()
        .any(|e| written.contains(&format!("{jobname}.{e}")));
    let changes_or_glossary = if doc && !wrote_a_style {
        Tool::DocChanges
    } else {
        Tool::Makeglossaries
    };
    for n in &looked {
        let (base, src_ext, tool) = if let Some(b) = n.strip_suffix(".nls") {
            (b, "nlo", Tool::Nomencl)
        } else if let Some(b) = n.strip_suffix(".gls") {
            (b, "glo", changes_or_glossary)
        } else if let Some(b) = n.strip_suffix(".acr") {
            (b, "acn", Tool::Makeglossaries)
        } else {
            continue;
        };
        let src = format!("{base}.{src_ext}");
        if !written.contains(&src) {
            continue;
        }
        if tool != Tool::Makeglossaries {
            if rules
                .iter()
                .any(|r| r.key.tool == tool && r.key.base == base)
            {
                continue;
            }
            if let Some(d) = read(&out.join(&src)) {
                let key = RuleKey {
                    tool,
                    base: base.to_string(),
                };
                rules.push(Rule::single(key, d.clone(), vec![(src, d)]));
            }
        } else if !glossary_bases.iter().any(|b| b == base) {
            glossary_bases.push(base.to_string());
        }
    }
    // A glossary of another name (`\newglossary`): latexmk's rule knows the
    // main glossary's and the acronyms' files only, makeglossaries makes
    // every glossary the .aux declares. When the run wrote glossaries' style
    // and looked for a declared glossary's output whose input it wrote,
    // makeglossaries is due as well (a refused .aux is said, as above).
    let aux = format!("{jobname}.aux");
    let wrote = |ext: &str| written.contains(&format!("{jobname}.{ext}"));
    if !glossary_bases.iter().any(|b| b == jobname)
        && written.contains(&aux)
        && (wrote("ist") || wrote("xdy"))
    {
        let due = match read(&out.join(&aux)).map(|a| glossary_aux(&a)) {
            Some(Ok(g)) => g
                .exts
                .iter()
                .any(|[_, o, i]| looked.contains(&format!("{jobname}.{o}")) && wrote(i)),
            Some(Err(_)) => true,
            None => false,
        };
        if due {
            glossary_bases.push(jobname.to_string());
        }
    }
    for base in glossary_bases {
        if let Some(r) = glossaries_rule(root, &out, &base) {
            // A glossary whose files are nomencl's or makeindex's names
            // (glossaries.sty's `numbers` glossary is X.nlo -> X.nls, its
            // `index` X.idx -> X.ind) is makeglossaries' to make: makeindex
            // with nomencl.ist (or the default style) accepts none of its
            // `\glossaryentry` lines and writes an empty file, and the two
            // rules would overwrite each other's output every round.
            rules.retain(|x| {
                !(matches!(x.key.tool, Tool::Nomencl | Tool::Makeindex | Tool::DocIndex)
                    && x.made.iter().any(|m| r.made.contains(m)))
            });
            rules.push(r);
        }
    }
    // bib2gls (glossaries-extra's `record`): said, never run, when the run
    // looked for what it makes (`\jobname.glstex`, `\jobname-1.glstex`...)
    // and the .aux asks for it (`\glsxtr@resource`)
    if written.contains(&aux) && looked.iter().any(|n| n.ends_with(".glstex")) {
        if let Some(a) = read(&out.join(&aux)) {
            let mut relevant = vec![];
            for l in a.split_inclusive(|&c| c == b'\n') {
                if l.windows(16).any(|w| w == b"\\glsxtr@resource") {
                    relevant.extend_from_slice(l);
                }
            }
            if !relevant.is_empty() {
                let key = RuleKey {
                    tool: Tool::Bib2gls,
                    base: jobname.to_string(),
                };
                rules.push(Rule {
                    refused: Some(BIB2GLS_REFUSED.to_string()),
                    ..Rule::single(key, relevant, vec![])
                });
            }
        }
    }
    // pythontex: said, never run
    for w in &written {
        let Some(base) = w.strip_suffix(".pytxcode") else {
            continue;
        };
        if let Some(d) = read(&out.join(w)) {
            let key = RuleKey {
                tool: Tool::Pythontex,
                base: base.to_string(),
            };
            rules.push(Rule {
                refused: Some(PYTHONTEX_REFUSED.to_string()),
                ..Rule::single(key, d.clone(), vec![(w.clone(), d)])
            });
        }
    }
    Snapshot {
        root: root.to_path_buf(),
        out,
        rules,
    }
}

/// A name makeglossaries may be given: it puts names between double quotes
/// in a shell command (`run_app`, "$appname $args 2>&1 |") and opens files
/// with Perl's two-argument `open`, so nothing a shell or Perl reads as
/// more than a file's name, and no directory (makeglossaries runs in a
/// scratch directory, whose files it may rewrite).
fn plain_name(n: &str) -> bool {
    n.chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | '+' | '@' | ' '))
        && n.starts_with(|c: char| c.is_alphanumeric() || c == '_')
        && !n.ends_with(' ')
}

/// The arguments `{a}{b}...` that follow `head` on an `.aux` line, exactly
/// `n` of them and nothing after.
fn aux_args<'a>(line: &'a str, head: &str, n: usize) -> Option<Vec<&'a str>> {
    let mut rest = line.strip_prefix(head)?.trim();
    let mut args = vec![];
    while let Some(r) = rest.strip_prefix('{') {
        let (a, after) = r.split_once('}')?;
        if a.contains('{') {
            return None;
        }
        args.push(a);
        rest = after;
    }
    (rest.is_empty() && args.len() == n).then_some(args)
}

/// What makeglossaries reads of an `.aux` ([`glossary_aux`]).
#[derive(Default, Debug, PartialEq)]
struct GlossaryAux {
    /// The `.aux` to give makeglossaries: those lines alone, written again
    /// from their checked arguments.
    aux: String,
    /// Each glossary's transcript, output and input extension.
    exts: Vec<[String; 3]>,
    /// The style the run wrote.
    style: Option<String>,
}

/// The lines of an `.aux` makeglossaries 4.7 acts on (`scan_aux`), or why
/// it is not to run on this document. The `.aux` is the document's to
/// write, and makeglossaries pastes these arguments into a shell command
/// unquoted (`\@gls@extramakeindexopts`) or between double quotes, which
/// do not stop `$(...)`: a document could run any command, though TeX runs
/// with restricted shell escape. So every name must be a [`plain_name`] and
/// every option one of makeindex's that take no file. xindy is refused too:
/// its style (`.xdy`), which the document writes, is a program.
fn glossary_aux(aux: &[u8]) -> Result<GlossaryAux, String> {
    let mut g = GlossaryAux::default();
    for line in aux.split(|&c| c == b'\n') {
        const HEADS: [(&str, usize); 5] = [
            ("\\@newglossary", 4),
            ("\\@istfilename", 1),
            ("\\@glsorder", 1),
            ("\\@gls@extramakeindexopts", 1),
            ("\\glsxtr@makeglossaries", 1),
        ];
        let line = String::from_utf8_lossy(line);
        let line = line.trim_end();
        let Some((head, n)) = HEADS.into_iter().find(|(h, _)| {
            line.strip_prefix(h)
                .is_some_and(|r| r.trim_start().starts_with('{'))
        }) else {
            continue;
        };
        let refuse =
            || format!("FlashTeX does not run makeglossaries on `{line}` in the .aux file");
        let args = aux_args(line, head, n).ok_or_else(refuse)?;
        let ok = match head {
            "\\@newglossary" => {
                // {type}{log}{out}{in}
                g.exts.push([args[1], args[2], args[3]].map(String::from));
                args.iter().all(|a| plain_name(a))
            }
            "\\@istfilename" => {
                // (pdfTeX quotes a jobname with a space: `"my doc".ist`;
                // makeglossaries takes the quotes out too)
                let name = match args[0].strip_prefix('"').and_then(|a| a.split_once('"')) {
                    Some((base, ext)) => format!("{base}{ext}"),
                    None => args[0].to_string(),
                };
                if name.ends_with(".xdy") {
                    return Err(XINDY_REFUSED.to_string());
                }
                let ok = plain_name(&name);
                g.aux.push_str(&format!("{head}{{{name}}}\n"));
                g.style = Some(name);
                if ok {
                    continue;
                }
                false
            }
            "\\@glsorder" => matches!(args[0], "word" | "letter"),
            "\\@gls@extramakeindexopts" => args[0].split_whitespace().all(|o| {
                o.strip_prefix('-').is_some_and(|f| {
                    !f.is_empty() && f.chars().all(|c| matches!(c, 'c' | 'g' | 'l' | 'q' | 'r'))
                })
            }),
            // a list of types
            _ => args[0].split(',').all(plain_name),
        };
        if !ok {
            return Err(refuse());
        }
        g.aux.push_str(head);
        for a in args {
            g.aux.push_str(&format!("{{{a}}}"));
        }
        g.aux.push('\n');
    }
    Ok(g)
}

/// makeglossaries' rule for `base` (`base.aux` names the glossaries, as
/// the glossaries package writes it): what makeglossaries reads of the
/// `.aux` ([`glossary_aux`]), each glossary's input file and the style (the
/// one the run wrote, else the project's own); it makes each glossary's
/// output and transcript.
fn glossaries_rule(root: &Path, out: &Path, base: &str) -> Option<Rule> {
    let aux_rel = format!("{base}.aux");
    let aux = read(&out.join(&aux_rel))?;
    let key = RuleKey {
        tool: Tool::Makeglossaries,
        base: base.to_string(),
    };
    let g = match glossary_aux(&aux) {
        Ok(g) if plain_name(base) => g,
        Ok(_) => {
            let why = format!("FlashTeX does not run makeglossaries on a file named `{base}`");
            return Some(Rule {
                refused: Some(why),
                ..Rule::single(key, aux, vec![])
            });
        }
        Err(why) => {
            return Some(Rule {
                refused: Some(why),
                ..Rule::single(key, aux, vec![])
            })
        }
    };
    if g.exts.is_empty() {
        return None;
    }
    let mut relevant = g.aux.clone().into_bytes();
    let mut files = vec![(aux_rel, g.aux.into_bytes())];
    let (mut made, mut logs) = (vec![], vec![]);
    let mut add = |rel: String, d: Option<Vec<u8>>| {
        if let Some(d) = d.filter(|_| files.iter().all(|(r, _)| *r != rel)) {
            relevant.extend_from_slice(rel.as_bytes());
            relevant.push(0);
            relevant.extend_from_slice(&d);
            files.push((rel, d));
        }
    };
    for [log, output, input] in g.exts {
        let rel = format!("{base}.{input}");
        let d = read(&out.join(&rel));
        add(rel, d);
        made.push(format!("{base}.{output}"));
        logs.push(format!("{base}.{log}"));
    }
    if let Some(s) = g.style {
        // (`\noist` with `\setStyleFile`: the project's own style). A
        // confined host reads it only within the roots (`tool_input_ok`,
        // checked on the file opened): a project's `x.ist` that is a link
        // out of them is missing, and listed as refused, as a `.bib` is.
        let confined = |real: &Path| crate::system::tool_input_ok(&s, real, false, &[root, out]);
        let d = read_checked(&out.join(&s), confined)
            .or_else(|| read_checked(&root.join(&s), confined));
        add(s, d);
    }
    Some(Rule {
        made,
        logs,
        ..Rule::single(key, relevant, files)
    })
}

/// A biber data source `b` as biber finds it first: relative to its
/// `--input-directory` (the project `root`), or absolute. `None` when no
/// file is there (biber then asks kpathsea, `Job::find`); `Some(None)` when
/// one is there but a confined host may not read it (`system::tool_input_ok`
/// with `root` and `out` for roots, as `Job::confined_ok`: a project file
/// that is a link out of the roots, #2295's review note L1), which is
/// listed as refused; else `Some(Some(path))`.
fn biber_source_in_project(root: &Path, out: &Path, b: &str) -> Option<Option<PathBuf>> {
    let p = Path::new(b);
    let c = if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.join(p)
    };
    c.is_file()
        .then(|| Some(c).filter(|c| crate::system::tool_input_ok(b, c, false, &[root, out])))
}

/// The hash of what a rule made, or `None` when it made none of its files.
fn made_hash(out: &Path, r: &Rule) -> Option<[u64; 2]> {
    let mut h = vec![];
    let mut any = false;
    for m in &r.made {
        h.extend_from_slice(m.as_bytes());
        h.push(0);
        if let Some(d) = read(&out.join(m)) {
            any = true;
            h.extend_from_slice(&hash128(&d)[0].to_le_bytes());
            h.extend_from_slice(&hash128(&d)[1].to_le_bytes());
        }
        h.push(1);
    }
    any.then(|| hash128(&h))
}

/// What the host remembers of a document's tool runs (shared by the engine
/// thread and the worker).
#[derive(Default, Debug)]
pub struct Memory {
    /// Per rule: the state of its sources at its last run, and the hash of
    /// the output it made (or `None`: it made none).
    last: HashMap<RuleKey, ([u64; 2], Option<[u64; 2]>)>,
    /// Per rule: the state last reported as skipped (policy off, a missing
    /// `.bib`), so that each is said once.
    said: HashMap<RuleKey, [u64; 2]>,
    /// kpathsea's answers: (format, name) -> path.
    found: HashMap<(String, String), Option<PathBuf>>,
}

impl Memory {
    /// How many programs a `skip` was said of that still holds: 0 takes the
    /// client's note of one down (`settled`'s `skipped`).
    pub fn skipped(&self) -> usize {
        self.said.len()
    }

    /// Keep the skips of the rules in `now` (with their sources' state): one
    /// that no longer holds is said again when it comes back.
    fn keep_skips(&mut self, now: &HashMap<RuleKey, [u64; 2]>) {
        self.said.retain(|k, s| now.get(k) == Some(s));
    }

    /// The document needs no program any more.
    pub fn forget_skips(&mut self) {
        self.said.clear();
    }
}

/// One tool run, as the engine thread learns of it.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub key: RuleKey,
    pub status: String,
    /// The installed output differs from what was there.
    pub changed: bool,
}

/// What the worker tells the engine thread.
pub(crate) struct Report {
    pub outcomes: Vec<Outcome>,
}

static SCRATCH: AtomicU64 = AtomicU64::new(0);

/// A worker's job: one snapshot, for one client's compile.
pub(crate) struct Job {
    pub snap: Snapshot,
    pub policy: Policy,
    pub cfg: Arc<Config>,
    pub memory: Arc<Mutex<Memory>>,
    pub conn: Arc<Conn>,
    pub id: i64,
}

impl Job {
    fn tool_msg(&self, kv: Vec<(&str, Json)>) {
        if self.conn.minor < 2 {
            return; // a 3.2 message
        }
        let mut v = vec![("id".to_string(), Json::Int(self.id))];
        v.extend(kv.into_iter().map(|(k, j)| (k.to_string(), j)));
        server::send_json(&self.conn.out, kind::TOOL, &Json::Obj(v));
    }

    /// Where a data file the document names is found, as the tool would
    /// find it: the project directory, then the output directory (latexmk
    /// runs bibtex there with `BIBINPUTS` starting with the project), then
    /// kpathsea's path for `format`, through the engine's resolver (the
    /// bundle's without a TeX Live).
    ///
    /// A confined host (`FLASHTEX_CONFINE_READS`) finds only what read
    /// confinement allows (`system::tool_input_ok`, #2057): a refused file is
    /// missing, so it is neither read for the rule's state nor given to the
    /// tool.
    fn find(&self, name: &str, ext: &str, format: &str) -> Option<PathBuf> {
        let (p, searched) = self.find_any(name, ext, format)?;
        self.confined_ok(name, &p, searched).then_some(p)
    }

    /// `system::tool_input_ok` with the project and the output directory
    /// for roots.
    fn confined_ok(&self, name: &str, p: &Path, searched: bool) -> bool {
        crate::system::tool_input_ok(name, p, searched, &[&self.snap.root, &self.snap.out])
    }

    /// `find` before confinement; whether the answer is kpathsea's.
    fn find_any(&self, name: &str, ext: &str, format: &str) -> Option<(PathBuf, bool)> {
        let with = if name.ends_with(&format!(".{ext}")) {
            name.to_string()
        } else {
            format!("{name}.{ext}")
        };
        let p = Path::new(&with);
        if p.is_absolute() {
            return Some((p.to_path_buf(), false)).filter(|(p, _)| p.is_file());
        }
        for d in [&self.snap.root, &self.snap.out] {
            let c = d.join(p);
            if c.is_file() {
                return Some((c, false));
            }
        }
        let key = (format.to_string(), with.clone());
        if let Some(r) = self
            .memory
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .found
            .get(&key)
        {
            if r.as_ref().is_none_or(|p| p.is_file()) {
                return r.clone().map(|p| (p, true));
            }
        }
        let fmt = match format {
            "bst" => crate::resolver::Format::Bst,
            _ => crate::resolver::Format::Bib,
        };
        // kpathsea's `.` is the project, searched above; an answer relative
        // to the host process's own directory is not the tool's.
        let r = crate::system::with_resolver(|r| r.find_ex(&with, fmt, true).0)
            .filter(|p| p.is_absolute());
        self.memory
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .found
            .insert(key, r.clone());
        r.map(|p| (p, true))
    }

    /// The state of a rule's sources, and the `.bib` files that are
    /// missing.
    fn state(&self, r: &Rule) -> ([u64; 2], Vec<String>) {
        let mut h = r.relevant.clone();
        let mut missing = vec![];
        let mut add = |name: &str, found: Option<PathBuf>| {
            h.extend_from_slice(name.as_bytes());
            h.push(0);
            match found.and_then(|p| read(&p).map(|d| (p, d))) {
                Some((p, d)) => {
                    h.extend_from_slice(p.to_string_lossy().as_bytes());
                    h.extend_from_slice(&hash128(&d)[0].to_le_bytes());
                    h.extend_from_slice(&hash128(&d)[1].to_le_bytes());
                }
                None => missing.push(name.to_string()),
            }
        };
        for b in &r.bib {
            let found = if r.key.tool == Tool::Biber {
                // biber: relative to --input-directory (the project), then
                // kpathsea
                match biber_source_in_project(&self.snap.root, &self.snap.out, b) {
                    Some(found) => found,
                    None => self.find(b, "bib", "bib"),
                }
            } else {
                self.find(b, "bib", "bib")
            };
            add(b, found);
        }
        if let Some(s) = &r.bst {
            let found = self.find(s, "bst", "bst");
            let n = format!("\u{1}{s}");
            add(&n, found);
            // A missing style is bibtex's error to report, not a veto.
            missing.retain(|m| m != &n);
        }
        (hash128(&h), missing)
    }

    /// Why rule `r` is to run (latexmk's `rdb_rerun_needed`), given the
    /// state of its sources: `None` when it is up to date.
    fn reason(&self, r: &Rule, state: [u64; 2]) -> Option<String> {
        let out_file = self.snap.out.join(&r.made[0]);
        let have = made_hash(&self.snap.out, r);
        let last = self
            .memory
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last
            .get(&r.key)
            .cloned();
        match last {
            None => Some("first run".to_string()),
            Some((s, _)) if s != state => Some("its sources changed".to_string()),
            Some((_, made)) if made.is_some() && made != have => {
                Some(format!("{} changed or is missing", out_file.display()))
            }
            Some(_) => None, // up to date
        }
    }

    /// Whether `run` would run a program now (a rule is due, the policy
    /// allows it, its `.bib` files exist and the program is there), without
    /// running or reporting anything: a compile's `.aux` passes wait for it
    /// (`crate::incr::Session::set_defer`, lane P4-MULTIPASS).
    pub fn due(&self) -> bool {
        if self.policy == Policy::Off {
            return false;
        }
        self.snap.rules.iter().any(|r| {
            let (state, missing) = self.state(r);
            r.refused.is_none()
                && missing.is_empty()
                && self.cfg.programs.runner(r.key.tool).is_some()
                && self.reason(r, state).is_some()
        })
    }

    /// Plan and run the snapshot's rules; report to the client as they go.
    pub fn run(self) -> Report {
        let mut outcomes = vec![];
        let mut now = HashMap::new();

        for r in &self.snap.rules {
            let (state, missing) = self.state(r);
            now.insert(r.key.clone(), state);
            let Some(reason) = self.reason(r, state) else {
                continue; // up to date
            };

            let file = js(r.key.source());
            let tool = js(r.key.tool.name());
            let skip = |why: String| {
                let mut m = self.memory.lock().unwrap_or_else(|e| e.into_inner());
                if m.said.get(&r.key) == Some(&state) {
                    return;
                }
                m.said.insert(r.key.clone(), state);
                drop(m);
                self.tool_msg(vec![
                    ("event", js("skip")),
                    ("tool", tool.clone()),
                    ("file", file.clone()),
                    ("reason", js(why)),
                ]);
            };
            if let Some(why) = &r.refused {
                skip(why.clone());
                self.memory
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .last
                    .insert(r.key.clone(), (state, None));
                continue;
            }
            if self.policy == Policy::Off {
                skip(format!(
                    "{} would run ({reason}), but external tools are off for this project",
                    r.key.tool.name()
                ));
                continue;
            }
            if !missing.is_empty() {
                // latexmk's $bibtex_use = 1: not while a .bib file is missing
                skip(format!("not found: {}", missing.join(", ")));
                continue;
            }
            let prog = self.cfg.programs.runner(r.key.tool);
            let (prog, why) = match prog {
                Some(p) => (Some(p), None),
                None => match fetch_biber(r.key.tool) {
                    Some(Ok(p)) => (Some(Runner::Program(p)), None),
                    Some(Err(e)) => (None, Some(e)),
                    None => (None, None),
                },
            };
            let Some(prog) = prog else {
                skip(why.unwrap_or_else(|| self.cfg.programs.missing(r.key.tool)));
                // remembered: not retried until the sources change
                self.memory
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .last
                    .insert(r.key.clone(), (state, None));
                continue;
            };
            self.tool_msg(vec![
                ("event", js("run")),
                ("tool", tool.clone()),
                ("file", file.clone()),
                ("reason", js(reason)),
            ]);
            now.remove(&r.key); // (it runs: no skip of it holds)
            let o = self.run_one(r, &prog);
            let made = made_hash(&self.snap.out, r);
            self.memory
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .last
                .insert(r.key.clone(), (state, made));
            outcomes.push(o);
        }
        self.memory
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keep_skips(&now);
        Report { outcomes }
    }

    fn run_one(&self, r: &Rule, prog: &Runner) -> Outcome {
        let t0 = Instant::now();
        let n = SCRATCH.fetch_add(1, Ordering::Relaxed);
        let scratch =
            std::env::temp_dir().join(format!("flashtex-tools-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        let problem = copy_to_scratch(&scratch, &r.files);
        let (result, terminal) = match prog {
            Runner::Program(prog) => self.run_program(r, prog, &scratch, problem),
            Runner::InProcess => self.run_in_process(r, &scratch, problem),
        };
        let (status, exit_code) = match &result {
            Ok(Some(c)) => (if *c == 0 { "ok" } else { "error" }, Some(*c)),
            Ok(None) => ("timeout", None),
            Err(_) => ("failed", None),
        };
        self.finish_one(r, t0, &scratch, result, terminal, status, exit_code)
    }

    /// Run the TeX Live program `prog` for `r` in `scratch`, with a
    /// timeout: its result and terminal output.
    fn run_program(
        &self,
        r: &Rule,
        prog: &Path,
        scratch: &Path,
        problem: Option<String>,
    ) -> (Result<Option<i32>, String>, String) {
        let base = &r.key.base;
        let scratch = scratch.to_path_buf();
        // TeX Live's universal biber cannot unpack itself on macOS 26
        // (`super::macho`): run this machine's slice of it.
        let prog = match r.key.tool {
            Tool::Biber => super::macho::thin_program(prog, &super::macho::default_cache()),
            _ => prog.to_path_buf(),
        };
        let mut cmd = match r.key.tool {
            Tool::Biber if problem.is_none() => {
                // (with limited access: `super::contain`)
                match super::contain::Contained::biber(&prog, &[], &scratch) {
                    Ok(c) => {
                        let mut cmd = Command::new(&c.program);
                        cmd.args(&c.args).envs(c.env);
                        cmd
                    }
                    Err(e) => return (Err(e), String::new()),
                }
            }
            _ => Command::new(&prog),
        };
        match r.key.tool {
            Tool::Bibtex => {
                cmd.arg(base);
                let root = self.snap.root.display().to_string();
                let out = self.snap.out.display().to_string();
                for var in ["BIBINPUTS", "BSTINPUTS"] {
                    // latexmk's path_fudge: the document's directory first,
                    // then the default path (a trailing separator)
                    let old = std::env::var(var).unwrap_or_default();
                    cmd.env(var, format!("{root}:{out}:{old}"));
                }
            }
            Tool::Biber => {
                cmd.arg("--input-directory")
                    .arg(&self.snap.root)
                    .arg("--output-directory")
                    .arg(&scratch)
                    .arg(scratch.join(r.key.source()));
            }
            Tool::Makeindex | Tool::Nomencl | Tool::DocIndex | Tool::DocChanges => {
                cmd.args(makeindex_args(r.key.tool, base));
            }
            Tool::Pythontex | Tool::Bib2gls => {} // never run (`PYTHONTEX_REFUSED`)
            Tool::Makeglossaries => {
                // as latexmk's glossaries_latexmkrc runs it, in the
                // directory of the .aux; a style in the project is found
                // through INDEXSTYLE (makeindex) as bibtex's .bst is
                cmd.arg(base);
                let root = self.snap.root.display().to_string();
                let out = self.snap.out.display().to_string();
                let old = std::env::var("INDEXSTYLE").unwrap_or_default();
                cmd.env("INDEXSTYLE", format!("{root}:{out}:{old}"));
            }
        }
        if let Some(bin) = &self.cfg.programs.bin {
            let old = std::env::var("PATH").unwrap_or_default();
            cmd.env("PATH", format!("{}:{old}", bin.display()));
        }
        let term = scratch.join(".terminal");
        let result = match (problem, std::fs::File::create(&term)) {
            (Some(p), _) => Err(p),
            (None, Err(e)) => Err(e.to_string()),
            (None, Ok(f)) => {
                let f2 = f.try_clone().ok();
                cmd.current_dir(&scratch)
                    .stdin(Stdio::null())
                    .stdout(Stdio::from(f));
                if let Some(f2) = f2 {
                    cmd.stderr(Stdio::from(f2));
                }
                run_with_timeout(&mut cmd, self.cfg.timeout)
            }
        };
        let terminal = std::fs::read_to_string(&term).unwrap_or_default();
        let result = match (r.key.tool, result) {
            (Tool::Biber, Ok(code)) => match super::contain::refused(code) {
                Some(why) => Err(why.into()),
                None => Ok(code),
            },
            (_, result) => result,
        };
        (result, terminal)
    }

    /// Install what the run of `r` made, report it, and clean up.
    #[allow(clippy::too_many_arguments)]
    fn finish_one(
        &self,
        r: &Rule,
        t0: Instant,
        scratch: &Path,
        result: Result<Option<i32>, String>,
        terminal: String,
        status: &str,
        exit_code: Option<i32>,
    ) -> Outcome {
        // Install what it made (not after a timeout: it may be partial).
        let mut changed = false;
        let log_path = self.snap.out.join(&r.logs[0]);
        let mut log_text = String::new();
        if status != "timeout" {
            for (rel, is_log) in r
                .made
                .iter()
                .map(|m| (m, false))
                .chain(r.logs.iter().map(|l| (l, true)))
            {
                let Some(d) = read(&scratch.join(rel)) else {
                    continue;
                };
                if is_log {
                    log_text.push_str(&String::from_utf8_lossy(&d));
                }
                let dest = self.snap.out.join(rel);
                if read(&dest).as_deref() == Some(&d[..]) {
                    continue;
                }
                if install(&dest, &d).is_ok() && !is_log {
                    changed = true;
                }
            }
        }
        let _ = std::fs::remove_dir_all(scratch);
        let diags = match r.key.tool {
            Tool::Bibtex => bibtex_messages(&log_text),
            Tool::Biber => biber_messages(&log_text),
            Tool::Makeindex
            | Tool::Nomencl
            | Tool::DocIndex
            | Tool::DocChanges
            | Tool::Makeglossaries
            | Tool::Pythontex
            | Tool::Bib2gls => makeindex_messages(&log_text),
        };
        let (mut warnings, mut errors) = (0, 0);
        for d in &diags {
            if d.error {
                errors += 1;
            } else {
                warnings += 1;
            }
        }
        for (k, d) in diags.iter().take(MAX_DIAGNOSTICS).enumerate() {
            if self.conn.diag {
                // diag-v1 (spec §6.7): a client that accepted it gets
                // `DIAG`s, never `DIAGNOSTIC`s; a tool's say where the
                // program said, at best (`exact: false`)
                let tool = r.key.tool.name();
                let file = d.file.as_ref().map(|f| {
                    let p = Path::new(f);
                    if p.is_absolute() {
                        p.display().to_string()
                    } else {
                        self.snap.root.join(p).display().to_string()
                    }
                });
                let v = flashtex_display_list::diag::Diag {
                    id: self.id,
                    seq: k as i64,
                    severity: Some(if d.error {
                        flashtex_display_list::diag::Severity::Error
                    } else {
                        flashtex_display_list::diag::Severity::Warning
                    }),
                    code: format!("{tool}/{}", super::diag::slug(&d.message)),
                    origin: tool.to_string(),
                    message: d.message.clone(),
                    file,
                    line: d.line,
                    exact: false,
                    ..Default::default()
                };
                server::send(&self.conn.out, kind::DIAG, &v.encode());
                continue;
            }
            let mut kv = vec![
                ("id".to_string(), Json::Int(self.id)),
                (
                    "severity".to_string(),
                    js(if d.error { "error" } else { "warning" }),
                ),
                (
                    "message".to_string(),
                    js(format!("{}: {}", r.key.tool.name(), d.message)),
                ),
                ("source".to_string(), js(r.key.tool.name())),
            ];
            if let Some(f) = &d.file {
                let p = Path::new(f);
                let abs = if p.is_absolute() {
                    p.to_path_buf()
                } else {
                    self.snap.root.join(p)
                };
                kv.push(("file".into(), js(abs.display().to_string())));
            }
            if let Some(l) = d.line {
                kv.push(("line".into(), Json::Int(l)));
            }
            server::send_json(&self.conn.out, kind::DIAGNOSTIC, &Json::Obj(kv));
        }
        let status = match status {
            "ok" if errors > 0 => "errors",
            "ok" if warnings > 0 => "warnings",
            "error" if errors == 0 && diags.is_empty() => "error",
            "error" => "errors",
            s => s,
        };
        let mut kv = vec![
            ("event", js("done")),
            ("tool", js(r.key.tool.name())),
            ("file", js(r.key.source())),
            ("status", js(status)),
            (
                "exit_code",
                exit_code.map(|c| Json::Int(c as i64)).unwrap_or(Json::Null),
            ),
            (
                "ms",
                Json::Num((t0.elapsed().as_secs_f64() * 1e4).round() / 10.0),
            ),
            ("changed", Json::Bool(changed)),
            ("warnings", Json::Int(warnings)),
            ("errors", Json::Int(errors)),
            (
                "log",
                if log_path.is_file() {
                    js(log_path.display().to_string())
                } else {
                    Json::Null
                },
            ),
        ];
        match &result {
            Err(e) => kv.push(("message", js(e.as_str()))),
            Ok(None) => kv.push((
                "message",
                js(format!(
                    "stopped after {} s",
                    self.cfg.timeout.as_secs_f64()
                )),
            )),
            Ok(Some(c)) if *c != 0 && log_text.is_empty() => kv.push((
                "message",
                js(terminal
                    .chars()
                    .rev()
                    .take(600)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<String>()),
            )),
            _ => {}
        }
        self.tool_msg(kv);
        Outcome {
            key: r.key.clone(),
            status: status.to_string(),
            changed,
        }
    }
}

/// Write `data` to `dest` atomically (a file beside it, renamed over it).
fn install(dest: &Path, data: &[u8]) -> std::io::Result<()> {
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dest.with_file_name(format!(".{name}.flashtex-{}", std::process::id()));
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, dest).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// How a tool runs.
#[derive(Clone, Debug)]
enum Runner {
    /// The TeX Live program.
    Program(PathBuf),
    /// The engine's own port (makeindex, bibtex).
    #[cfg_attr(not(any(feature = "makeindex", feature = "bibtex")), allow(dead_code))]
    InProcess,
}

impl Job {
    /// A rule's run in-process, as the program would run in `scratch`
    /// (`makeindex -o X.ind X.idx` or `bibtex X`, standard input empty,
    /// standard output and error captured together): `Ok(Some(status))`,
    /// -1 where the C program's behaviour is undefined (it would have died
    /// of a signal), `Ok(None)` (a timeout) where it would never have ended
    /// or ran out of time.
    #[allow(unused_variables)]
    fn run_in_process(
        &self,
        r: &Rule,
        scratch: &Path,
        problem: Option<String>,
    ) -> (Result<Option<i32>, String>, String) {
        if let Some(p) = problem {
            return (Err(p), String::new());
        }
        let base = &r.key.base;
        match r.key.tool {
            #[cfg(feature = "makeindex")]
            Tool::Makeindex | Tool::Nomencl | Tool::DocIndex | Tool::DocChanges => {
                let args: Vec<Vec<u8>> = makeindex_args(r.key.tool, base)
                    .into_iter()
                    .map(String::into_bytes)
                    .collect();
                // One buffer for both streams, as the program's share one file.
                let mut term = vec![];
                let status = crate::makeindex::run_captured(Some(scratch), &args, &mut term);
                let result = match status {
                    flashtex_makeindex::LOOPS_FOREVER => Ok(None),
                    s if s < 0 => Ok(Some(-1)),
                    s => Ok(Some(s)),
                };
                (result, String::from_utf8_lossy(&term).into_owned())
            }
            #[cfg(feature = "makeindex")]
            Tool::Makeglossaries => {
                // `makeglossaries X` in the directory of the .aux, as
                // latexmk's glossaries_latexmkrc runs it (`-d DIR X`), on
                // the rebuilt .aux, each glossary's input and the style
                let mut host = crate::makeglossaries::DirHost {
                    dir: Some(scratch.to_path_buf()),
                };
                let (status, term) =
                    crate::makeglossaries::run(std::slice::from_ref(base), &mut host);
                let result = match status {
                    crate::makeglossaries::LOOPS_FOREVER => Ok(None),
                    s if s < 0 => Ok(Some(-1)),
                    s => Ok(Some(s)),
                };
                (result, String::from_utf8_lossy(&term).into_owned())
            }
            #[cfg(feature = "bibtex")]
            Tool::Bibtex => {
                // latexmk's $bibtex_fudge: run where the .aux is, with
                // BIBINPUTS and BSTINPUTS starting with the project and the
                // output directory.
                let host = crate::bibtex::EngineHost {
                    cwd: Some(scratch.to_path_buf()),
                    first: vec![self.snap.root.clone(), self.snap.out.clone()],
                    stream_stdout: false,
                };
                let deadline = Instant::now().checked_add(self.cfg.timeout);
                let o = flashtex_bibtex::run_with_deadline(
                    &[base.clone().into_bytes()],
                    Box::new(host),
                    deadline,
                );
                let result = match o.status {
                    flashtex_bibtex::TIMED_OUT => Ok(None),
                    s if s < 0 => Ok(Some(-1)),
                    s => Ok(Some(s)),
                };
                let mut term = o.stdout;
                term.extend_from_slice(&o.stderr);
                (result, String::from_utf8_lossy(&term).into_owned())
            }
            t => (Err(format!("{} is not built in", t.name())), String::new()),
        }
    }
}

/// Why pythontex is not run (a `TOOL` `skip`).
const PYTHONTEX_REFUSED: &str = "FlashTeX does not run pythontex: it executes the \
     document's Python code, which pdflatex's restricted shell escape refuses as well, \
     so the pythontex output stays missing (??)";

/// Why bib2gls is not run (a `TOOL` `skip`).
const BIB2GLS_REFUSED: &str = "FlashTeX does not run bib2gls (glossaries-extra's `record` \
     option), a Java program, so the glossaries it would make stay empty (without \
     `record`, \\makeglossaries' glossaries are made)";

/// Why a glossary made with xindy is not (a `TOOL` `skip`; the Unicode
/// host's too).
pub const XINDY_REFUSED: &str = "FlashTeX does not run xindy for a glossary: its style file, \
     which the document writes, is a program, and pdflatex's restricted shell escape \
     does not allow xindy either (without the package's xindy option, makeindex makes \
     the glossary)";

/// makeindex's arguments for a rule on `base`: `-o X.ind X.idx` as latexmk
/// runs it, or nomencl's `X.nlo -s nomencl.ist -o X.nls -t X.nlg`
/// (latexmk's `nomenclature_latexmkrc`), and the same way with doc's styles
/// ([`uses_doc`]).
fn makeindex_args(tool: Tool, base: &str) -> Vec<String> {
    let styled = |ist: &str, input: &str, made: &str, log: &str| {
        vec![
            format!("{base}.{input}"),
            "-s".into(),
            ist.into(),
            "-o".into(),
            format!("{base}.{made}"),
            "-t".into(),
            format!("{base}.{log}"),
        ]
    };
    match tool {
        Tool::Nomencl => styled("nomencl.ist", "nlo", "nls", "nlg"),
        Tool::DocIndex => styled("gind.ist", "idx", "ind", "ilg"),
        Tool::DocChanges => styled("gglo.ist", "glo", "gls", "glg"),
        _ => vec!["-o".into(), format!("{base}.ind"), format!("{base}.idx")],
    }
}

/// Run `cmd`; `Ok(Some(code))` when it exits (-1 when killed by a signal),
/// `Ok(None)` when it ran out of time (it is killed then, and only it).
pub(super) fn run_with_timeout(
    cmd: &mut Command,
    timeout: Duration,
) -> Result<Option<i32>, String> {
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let t0 = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return Ok(Some(st.code().unwrap_or(-1))),
            Ok(None) => {}
            Err(e) => return Err(e.to_string()),
        }
        if t0.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// One message of a tool's log.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub error: bool,
    pub message: String,
    pub file: Option<String>,
    pub line: Option<i64>,
}

/// bibtex's `.blg`: `Warning--...` lines (with the `--line N of file F`
/// that may follow), and errors: a message followed by
/// `---line N of file F` (or `---this can't happen`), or `I couldn't
/// open ...`, `I found no ...`.
pub fn bibtex_messages(log: &str) -> Vec<Message> {
    let mut v: Vec<Message> = vec![];
    let lines: Vec<&str> = log.lines().collect();
    let where_ = |l: &str| -> Option<(i64, String)> {
        let p = l.find("line ")?;
        let rest = &l[p + 5..];
        let (n, rest) = rest.split_once(" of file ")?;
        Some((n.trim().parse().ok()?, rest.trim().to_string()))
    };
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        if let Some(m) = l.strip_prefix("Warning--") {
            let mut msg = Message {
                error: false,
                message: m.to_string(),
                file: None,
                line: None,
            };
            if let Some(n) = lines.get(i + 1) {
                if n.starts_with("--line ") {
                    if let Some((ln, f)) = where_(n) {
                        msg.line = Some(ln);
                        msg.file = Some(f);
                    }
                    i += 1;
                }
            }
            v.push(msg);
        } else if l.starts_with("I couldn't open")
            || l.starts_with("I found no")
            || l.starts_with("Illegal, another \\bib")
            || l.starts_with("Sorry---you've exceeded")
        {
            let mut msg = l.to_string();
            let mut line = None;
            let mut file = None;
            if let Some(n) = lines.get(i + 1) {
                if n.starts_with("---") {
                    if let Some((ln, f)) = where_(n) {
                        line = Some(ln);
                        file = Some(f);
                    } else {
                        msg.push(' ');
                        msg.push_str(n.trim_start_matches('-'));
                    }
                    i += 1;
                }
            }
            v.push(Message {
                error: true,
                message: msg,
                file,
                line,
            });
        } else if let Some(n) = lines.get(i + 1) {
            // "<message>---line N of file F", split over two lines when
            // long, then the offending line: an error.
            if let Some(p) = l.find("---line ") {
                if let Some((ln, f)) = where_(&l[p..]) {
                    v.push(Message {
                        error: true,
                        message: l[..p].to_string(),
                        file: Some(f),
                        line: Some(ln),
                    });
                }
            } else if n.starts_with("---line ") && !l.starts_with("Warning--") {
                if let Some((ln, f)) = where_(n) {
                    v.push(Message {
                        error: true,
                        message: l.to_string(),
                        file: Some(f),
                        line: Some(ln),
                    });
                    i += 1;
                }
            }
        }
        i += 1;
    }
    v
}

/// biber's `.blg`: `[N] Module:line> WARN - message` and `ERROR - `;
/// a BibTeX-parse message names `file.bib_NNNN.utf8, line L`.
pub fn biber_messages(log: &str) -> Vec<Message> {
    let mut v = vec![];
    for l in log.lines() {
        let (error, m) = if let Some(p) = l.find("> WARN - ") {
            (false, &l[p + 9..])
        } else if let Some(p) = l.find("> ERROR - ") {
            (true, &l[p + 10..])
        } else {
            continue;
        };
        let mut msg = Message {
            error,
            message: m.to_string(),
            file: None,
            line: None,
        };
        // "... from file 'refs.bib' ..." or "refs.bib_1234.utf8, line 5, ..."
        if let Some(p) = m.find(".bib_") {
            let start = m[..p].rfind([' ', '\'', '/', '\\']).map_or(0, |s| s + 1);
            msg.file = Some(format!("{}.bib", &m[start..p]));
            if let Some(q) = m[p..].find(", line ") {
                let rest = &m[p + q + 7..];
                let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                msg.line = n.parse().ok();
            }
        }
        v.push(msg);
    }
    v
}

/// makeindex's `.ilg`: `## Warning (input = F, line = N; ...):` and `!!
/// Input index error (file = F, line = N):`, each followed by `   -- message`.
///
/// Both are warnings. An input index error (scanid.c's `IDX_ERROR`) rejects
/// one entry and makeindex goes on: it writes the `.ind` and exits 0, which
/// latexmk takes as a success. TeX Live's makeindex says the same of the
/// `.idx` pdflatex writes (Infinite Descent's `latex.idx`: `\index` keys
/// holding a second `!` or `@`, 12 of 222 entries rejected by both). What
/// says makeindex failed is its exit status (`status: error`).
pub fn makeindex_messages(log: &str) -> Vec<Message> {
    let mut v = vec![];
    let lines: Vec<&str> = log.lines().collect();
    for (i, l) in lines.iter().enumerate() {
        let rejected = if l.starts_with("## Warning") {
            false
        } else if l.starts_with("!! ") {
            true
        } else {
            continue;
        };
        let field = |k: &str| -> Option<String> {
            let p = l.find(k)?;
            let rest = &l[p + k.len()..];
            let end = rest.find([',', ';', ')']).unwrap_or(rest.len());
            Some(rest[..end].trim().to_string())
        };
        let file = field("input = ").or_else(|| field("file = "));
        let line = field("line = ").and_then(|n| n.parse().ok());
        let mut message = lines
            .get(i + 1)
            .map(|n| n.trim().trim_start_matches("-- ").to_string())
            .unwrap_or_else(|| l.to_string());
        if rejected {
            message.push_str(" (entry left out of the index)");
        }
        v.push(Message {
            error: false,
            message,
            file,
            line,
        });
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The child of [`in_confined_child`]: the scratch directory.
    #[cfg(unix)]
    const CONFINED_CHILD: &str = "FLASHTEX_TEST_EXTERNAL_CONFINED_CHILD";

    /// Read confinement is settled once per process, so a case runs this
    /// test binary again: test `name` in a child, confined to `base/proj`
    /// or not, its refusals listed in `base/refused`. The refusals file's
    /// lines (empty when it was not written).
    #[cfg(unix)]
    fn in_confined_child(name: &str, base: &Path, confine: bool) -> Vec<String> {
        let refused = base.join("refused");
        let _ = std::fs::remove_file(&refused);
        let mut c = std::process::Command::new(std::env::current_exe().unwrap());
        c.args([name, "--exact", "--nocapture", "--test-threads=1"])
            .env(CONFINED_CHILD, base)
            .env("FLASHTEX_CONFINE_REFUSED", &refused)
            .env_remove("FLASHTEX_CONFINE_SEARCH");
        if confine {
            c.env("FLASHTEX_CONFINE_READS", "1")
                .env("FLASHTEX_CONFINE_ROOTS", base.join("proj"));
        } else {
            c.env_remove("FLASHTEX_CONFINE_READS")
                .env_remove("FLASHTEX_CONFINE_ROOTS");
        }
        let o = c.output().unwrap();
        let text = String::from_utf8_lossy(&o.stdout).into_owned();
        assert!(
            o.status.success() && text.contains("CONFINED-CHILD-CHECKED"),
            "{name} (confined: {confine}): {text}{}",
            String::from_utf8_lossy(&o.stderr)
        );
        std::fs::read_to_string(&refused)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    /// A scratch project `base/proj` (output directory `proj/out`) and
    /// `base/outside`, holding `file` (`SECRET-OUTSIDE`), which the
    /// project's `link` leads to. The canonical path of the outside file.
    #[cfg(unix)]
    fn linked_out(base: &Path, link: &str, file: &str) -> PathBuf {
        let _ = std::fs::remove_dir_all(base);
        std::fs::create_dir_all(base.join("proj/out")).unwrap();
        std::fs::create_dir_all(base.join("outside")).unwrap();
        std::fs::write(base.join("outside").join(file), "SECRET-OUTSIDE\n").unwrap();
        std::os::unix::fs::symlink(
            base.join("outside").join(file),
            base.join("proj").join(link),
        )
        .unwrap();
        std::fs::canonicalize(base.join("outside").join(file)).unwrap()
    }

    /// makeglossaries' style from the project (`\@istfilename` of a file
    /// that is not in the output directory, `\noist` with `\setStyleFile`):
    /// a confined host neither reads nor hashes nor copies a project
    /// `my.ist` that is a link out of the roots, and lists the refusal.
    /// Unconfined it is read (the negative control). Scratch files only.
    #[cfg(unix)]
    #[test]
    fn a_confined_glossaries_rule_reads_no_style_linked_outside() {
        const NAME: &str =
            "host::external::tests::a_confined_glossaries_rule_reads_no_style_linked_outside";
        if let Some(base) = std::env::var_os(CONFINED_CHILD) {
            let proj = PathBuf::from(base).join("proj");
            let r = glossaries_rule(&proj, &proj.join("out"), "doc").expect("a rule");
            let names: Vec<&str> = r.files.iter().map(|(n, _)| n.as_str()).collect();
            let secret = r.relevant.windows(14).any(|w| w == b"SECRET-OUTSIDE");
            if std::env::var_os("FLASHTEX_CONFINE_READS").is_some() {
                assert_eq!(names, vec!["doc.aux", "doc.glo"]);
                assert!(!secret);
            } else {
                assert_eq!(names, vec!["doc.aux", "doc.glo", "my.ist"]);
                assert!(secret);
            }
            println!("CONFINED-CHILD-CHECKED");
            return;
        }
        let base = std::env::temp_dir().join(format!("ext-gls-ist-{}", std::process::id()));
        let real = linked_out(&base, "my.ist", "secret.ist");
        let out = base.join("proj/out");
        std::fs::write(
            out.join("doc.aux"),
            "\\@newglossary{main}{glg}{gls}{glo}\n\\@istfilename{my.ist}\n",
        )
        .unwrap();
        std::fs::write(out.join("doc.glo"), "\\glossaryentry{x}{1}\n").unwrap();
        assert_eq!(in_confined_child(NAME, &base, false), Vec::<String>::new());
        let refused = in_confined_child(NAME, &base, true);
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(refused, vec![format!("my.ist\t{}", real.display())]);
    }

    /// #2295's review note L1: biber's data source found in the project
    /// (`--input-directory`) is checked as `Job::find`'s are. A project
    /// `refs.bib` that is a link out of the roots is refused (missing, so
    /// biber does not run) and listed; the project's own file and a name
    /// that is not there (kpathsea's to find) are as before. Unconfined the
    /// link is followed, as biber follows it. Scratch files only.
    #[cfg(unix)]
    #[test]
    fn a_confined_biber_source_linked_out_of_the_project_is_refused() {
        const NAME: &str =
            "host::external::tests::a_confined_biber_source_linked_out_of_the_project_is_refused";
        if let Some(base) = std::env::var_os(CONFINED_CHILD) {
            let proj = PathBuf::from(base).join("proj");
            let out = proj.join("out");
            let confined = std::env::var_os("FLASHTEX_CONFINE_READS").is_some();
            let linked = biber_source_in_project(&proj, &out, "refs.bib");
            if confined {
                assert_eq!(linked, Some(None));
            } else {
                assert_eq!(linked, Some(Some(proj.join("refs.bib"))));
            }
            assert_eq!(
                biber_source_in_project(&proj, &out, "own.bib"),
                Some(Some(proj.join("own.bib")))
            );
            assert_eq!(biber_source_in_project(&proj, &out, "none.bib"), None);
            println!("CONFINED-CHILD-CHECKED");
            return;
        }
        let base = std::env::temp_dir().join(format!("ext-biber-src-{}", std::process::id()));
        let real = linked_out(&base, "refs.bib", "refs.bib");
        std::fs::write(base.join("proj/own.bib"), "@misc{a}\n").unwrap();
        assert_eq!(in_confined_child(NAME, &base, false), Vec::<String>::new());
        let refused = in_confined_child(NAME, &base, true);
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(refused, vec![format!("refs.bib\t{}", real.display())]);
    }

    /// The lines glossaries.sty writes pass, written again as they were;
    /// anything a shell, Perl's `open` or xindy could run is refused.
    #[test]
    fn makeglossaries_gets_checked_names_only() {
        let doc = "\\relax \n\
            \\providecommand\\@newglossary[4]{}\n\
            \\@newglossary{main}{glg}{gls}{glo}\n\
            \\@newglossary{acronym}{alg}{acr}{acn}\n\
            \\providecommand\\@glsorder[1]{}\n\
            \\@istfilename{\"my doc\".ist}\n\
            \\@glsorder{word}\n\
            \\@gls@extramakeindexopts{-g -l}\n\
            x\\@gls@extramakeindexopts{; touch ran}\n\
            \\@input{other.aux}\n\
            \\gdef \\@abspage@last{1}\n";
        let g = glossary_aux(doc.as_bytes()).unwrap();
        assert_eq!(
            g.aux,
            "\\@newglossary{main}{glg}{gls}{glo}\n\
             \\@newglossary{acronym}{alg}{acr}{acn}\n\
             \\@istfilename{my doc.ist}\n\
             \\@glsorder{word}\n\
             \\@gls@extramakeindexopts{-g -l}\n"
        );
        assert_eq!(g.style.as_deref(), Some("my doc.ist"));
        assert_eq!(g.exts.len(), 2);
        assert_eq!(g.exts[1], ["alg", "acr", "acn"]);
        for bad in [
            r"\@gls@extramakeindexopts{; touch ran}",
            r"\@gls@extramakeindexopts{-s /etc/passwd}",
            r"\@gls@extramakeindexopts{-o x}",
            r"\@gls@extramakeindexopts {-g $(touch ran)}",
            r"\@istfilename{$(touch ran).ist}",
            r"\@istfilename{`touch ran`.ist}",
            r"\@istfilename{touch ran |}",
            r"\@istfilename{>main.tex}",
            r"\@istfilename{../main.ist}",
            r"\@istfilename{/tmp/main.ist}",
            r"\@istfilename{-x.ist}",
            r#"\@istfilename{"a";"touch ran}"#,
            r"\@istfilename{main.ist}{x}",
            r"\@istfilename{main.xdy}",
            r"\@newglossary{main}{glg}{gls}{glo; touch ran}",
            r"\@newglossary{main}{glg}{../gls}{glo}",
            r"\@newglossary{main}{glg}{gls}",
            r"\@newglossary{main}{g{l}g}{gls}{glo}",
            r"\@glsorder{$(touch ran)}",
            r"\glsxtr@makeglossaries{main,$(touch ran)}",
        ] {
            assert!(glossary_aux(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn aux_lines_and_inputs() {
        let d = std::env::temp_dir().join(format!("ext-aux-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("ch")).unwrap();
        std::fs::write(
            d.join("main.aux"),
            "\\relax\n\\citation{a}\n\\@input{ch/one.aux}\n\\newlabel{x}{{1}{1}}\n\\bibstyle{plain}\n\\bibdata{refs,more}\n",
        )
        .unwrap();
        std::fs::write(
            d.join("ch/one.aux"),
            "\\citation{b}\n\\newlabel{y}{{2}{1}}\n",
        )
        .unwrap();
        let (mut rel, mut files, mut bib, mut bst) = (vec![], vec![], vec![], None);
        aux_chain(
            &d, &d, "main.aux", &mut rel, &mut files, &mut bib, &mut bst, 0,
        );
        assert_eq!(
            String::from_utf8(rel).unwrap(),
            "\\citation{a}\n\\@input{ch/one.aux}\n\\citation{b}\n\\bibstyle{plain}\n\\bibdata{refs,more}\n"
        );
        assert_eq!(bib, vec!["refs", "more"]);
        assert_eq!(bst.as_deref(), Some("plain"));
        let names: Vec<&str> = files.iter().map(|(r, _)| r.as_str()).collect();
        assert_eq!(names, vec!["main.aux", "ch/one.aux"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// REVIEW-SEC on #2324: a `.aux` that `\@input`s itself under many
    /// spellings is read once (repeats by canonical path, not spelling),
    /// and a chain holds at most `MAX_INPUT` bytes in all. Scratch files
    /// only.
    #[test]
    fn aux_chain_reads_each_file_once_and_caps_its_bytes() {
        let d = std::env::temp_dir().join(format!("ext-aux-once-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("ch")).unwrap();
        std::fs::write(
            d.join("main.aux"),
            "\\@input{main.aux}\n\\@input{./main.aux}\n\\@input{.//main.aux}\n\
             \\@input{ch/../main.aux}\n\\@input{self.aux}\n\\@input{ch/one.aux}\n\
             \\@input{./ch/one.aux}\n\\@input{big1.aux}\n\\@input{big2.aux}\n\
             \\bibdata{refs}\n",
        )
        .unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(d.join("main.aux"), d.join("self.aux")).unwrap();
        std::fs::write(d.join("ch/one.aux"), "\\citation{b}\n").unwrap();
        // two files of 40 MiB each (sparse): the second would pass the cap
        for n in ["big1.aux", "big2.aux"] {
            std::fs::File::create(d.join(n))
                .unwrap()
                .set_len(40 << 20)
                .unwrap();
        }
        let (mut rel, mut files, mut bib, mut bst) = (vec![], vec![], vec![], None);
        aux_chain(
            &d, &d, "main.aux", &mut rel, &mut files, &mut bib, &mut bst, 0,
        );
        let _ = std::fs::remove_dir_all(&d);
        let names: Vec<&str> = files.iter().map(|(r, _)| r.as_str()).collect();
        assert_eq!(names, vec!["main.aux", "ch/one.aux", "big1.aux"]);
        let total: usize = files.iter().map(|(_, d)| d.len()).sum();
        assert!(total as u64 <= MAX_INPUT, "{total}");
        assert_eq!(bib, vec!["refs"]);
    }

    /// REVIEW-SEC on #2324: an absolute or `..` name from the `.aux` is
    /// never copied into the tool's scratch directory, so the copy cannot
    /// write outside it. Scratch files only.
    #[test]
    fn copy_to_scratch_writes_nothing_outside_scratch() {
        let base = std::env::temp_dir().join(format!("ext-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let scratch = base.join("scratch");
        std::fs::create_dir_all(&scratch).unwrap();
        let abs = base.join("abs-SENTINEL.aux");
        let files = vec![
            ("main.aux".to_string(), b"m".to_vec()),
            ("./ch/one.aux".to_string(), b"o".to_vec()),
            ("../dots-SENTINEL.aux".to_string(), b"x".to_vec()),
            ("ch/../../dots2-SENTINEL.aux".to_string(), b"x".to_vec()),
            (abs.to_string_lossy().into_owned(), b"x".to_vec()),
        ];
        assert_eq!(copy_to_scratch(&scratch, &files), None);
        let made = |p: &Path| p.exists();
        assert!(made(&scratch.join("main.aux")));
        assert!(made(&scratch.join("ch/one.aux")));
        assert!(!made(&base.join("dots-SENTINEL.aux")));
        assert!(!made(&base.join("dots2-SENTINEL.aux")));
        assert!(!made(&abs));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn bcf_datasources() {
        let bcf = br#"<?xml version="1.0" encoding="UTF-8"?>
  <bcf:bibdata section="0">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
    <bcf:datasource type="file" datatype="bibtex" glob="false">sub/more.bib</bcf:datasource>
  </bcf:bibdata>
"#;
        assert_eq!(bcf_sources(bcf, false), vec!["refs.bib", "sub/more.bib"]);
        assert_eq!(bcf_sources(bcf, true), vec!["refs.bib", "sub/more.bib"]);
    }

    /// A confined host counts every data source biber would read (#2026
    /// review): the other data types and remote ones too. The negative
    /// control: unconfined, only the local BibTeX files, as before.
    #[test]
    fn bcf_datasources_of_every_type_when_confined() {
        let bcf = br#"  <bcf:bibdata section="0">
    <bcf:datasource type="file" datatype="bibtex" glob="false">refs.bib</bcf:datasource>
    <bcf:datasource type="file" datatype="biblatexml" glob="false">/outside/secret.bltxml</bcf:datasource>
    <bcf:datasource type="file" datatype="ris" glob="false">more.ris</bcf:datasource>
    <bcf:datasource type="url" datatype="bibtex">https://example.invalid/r.bib</bcf:datasource>
  </bcf:bibdata>
"#;
        assert_eq!(bcf_sources(bcf, false), vec!["refs.bib"]);
        assert_eq!(
            bcf_sources(bcf, true),
            vec![
                "refs.bib",
                "/outside/secret.bltxml",
                "more.ris",
                "https://example.invalid/r.bib"
            ]
        );
    }

    #[test]
    fn bibtex_log() {
        let blg = "This is BibTeX, Version 0.99d\n\
Database file #1: refs.bib\n\
Warning--I didn't find a database entry for \"nope\"\n\
Warning--empty journal in knuth84\n\
I was expecting a `,' or a `}'---line 7 of file refs.bib\n\
 : \n\
 :        title = {x}\n\
I'm skipping whatever remains of this entry\n\
(There was 1 error message)\n";
        let m = bibtex_messages(blg);
        assert_eq!(m.len(), 3, "{m:?}");
        assert!(!m[0].error && m[0].message.contains("nope"));
        assert!(m[2].error);
        assert_eq!(m[2].file.as_deref(), Some("refs.bib"));
        assert_eq!(m[2].line, Some(7));
    }

    #[test]
    fn makeindex_log() {
        let ilg = "This is makeindex, version 2.17\n\
Scanning input file main.idx...\n\
!! Input index error (file = main.idx, line = 3):\n\
   -- Extra `@' at position 4 of first argument.\n\
## Warning (input = main.idx, line = 5; output = main.ind, line = 9):\n\
   -- Unmatched range closing operator ).\n";
        let m = makeindex_messages(ilg);
        assert_eq!(m.len(), 2);
        // a rejected entry: makeindex goes on and exits 0, a warning
        assert!(!m[0].error && !m[1].error, "{m:?}");
        assert!(
            m[0].message.ends_with("(entry left out of the index)"),
            "{m:?}"
        );
        assert_eq!(m[0].line, Some(3));
        assert_eq!(m[0].file.as_deref(), Some("main.idx"));
        assert!(m[1].message.starts_with("Unmatched"));
    }

    #[test]
    fn biber_log() {
        let blg = "[0] Config.pm:311> INFO - This is Biber 2.22\n\
[12] Utils.pm:410> WARN - I didn't find a database entry for 'nope' (section 0)\n\
[20] Utils.pm:410> ERROR - BibTeX subsystem: /tmp/x/refs.bib_1234.utf8, line 4, syntax error: found \"}\"\n";
        let m = biber_messages(blg);
        assert_eq!(m.len(), 2);
        assert!(!m[0].error);
        assert!(m[1].error);
        assert_eq!(m[1].file.as_deref(), Some("refs.bib"));
        assert_eq!(m[1].line, Some(4));
    }

    #[test]
    fn relative_to_out() {
        let root = Path::new("/p");
        assert_eq!(
            rel_to(root, Path::new("/p"), "./main.bcf").as_deref(),
            Some("main.bcf")
        );
        assert_eq!(
            rel_to(root, Path::new("/o"), "/o/main.idx").as_deref(),
            Some("main.idx")
        );
        assert_eq!(rel_to(root, Path::new("/o"), "main.idx"), None);
    }
}

#[cfg(test)]
mod read_tests {
    use super::{open_nonblocking, read, read_checked, read_handle, MAX_INPUT};

    /// A rule's inputs are read only when they are regular files within the
    /// limit: a `.bib` that links to `/dev/zero` must not fill the host's
    /// memory while the rule's state is hashed.
    #[test]
    fn devices_and_huge_files_read_as_missing() {
        let d = std::env::temp_dir().join(format!("flashtex-ext-read-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("ok.bib"), "@misc{a}\n").unwrap();
        assert_eq!(read(&d.join("ok.bib")).as_deref(), Some(&b"@misc{a}\n"[..]));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/dev/zero", d.join("zero.bib")).unwrap();
            assert_eq!(read(&d.join("zero.bib")), None);
        }
        let f = std::fs::File::create(d.join("big.bib")).unwrap();
        f.set_len(MAX_INPUT + 1).unwrap();
        drop(f);
        assert_eq!(read(&d.join("big.bib")), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// REVIEW-SEC2 on #2403/#2324: the check and the read used the name
    /// separately, so a link swapped in between was followed, and a FIFO
    /// swapped in blocked `open`. Now the file is opened first (non-blocking),
    /// checked on the handle, and the checked path must be that same file.
    #[cfg(unix)]
    #[test]
    fn a_link_swapped_after_the_open_is_refused_and_fifos_never_block() {
        let d = std::env::temp_dir().join(format!("flashtex-ext-toctou-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("inside.bib"), "INSIDE").unwrap();
        std::fs::write(d.join("outside-sentinel.bib"), "SENTINEL-OUTSIDE").unwrap();
        let link = d.join("link.bib");
        std::os::unix::fs::symlink(d.join("inside.bib"), &link).unwrap();
        // The control: no swap, the checked file is read.
        assert_eq!(
            read_checked(&link, |real| real.ends_with("inside.bib")).as_deref(),
            Some(&b"INSIDE"[..])
        );
        // The race: the link pointed out of the project when it was opened
        // and is swapped back inside before the check resolves it. The check
        // passes on `inside.bib`, but that is not the file the handle holds.
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(d.join("outside-sentinel.bib"), &link).unwrap();
        let f = open_nonblocking(&link).unwrap();
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(d.join("inside.bib"), &link).unwrap();
        let swapped = read_handle(f, &link, |real| real.ends_with("inside.bib"));
        assert_eq!(swapped, None, "read the swapped-in sentinel");
        // A FIFO with no writer: refused at once, not a blocked `open`.
        let fifo = d.join("fifo.bib");
        let c = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(read_checked(&fifo, |_| true));
        });
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(5)), Ok(None));
        let _ = std::fs::remove_dir_all(&d);
    }
}
