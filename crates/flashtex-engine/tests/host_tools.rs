//! External tools through the engine host (protocol 3.2, lane
//! P5-EXTERNAL-TOOLS; `src/host/external.rs`): with `"external_tools":
//! "auto"` the host runs bibtex and makeindex from the user's TeX Live when
//! latexmk would, after the compile's `DONE`, and compiles again by itself
//! (`"cause": "tools"`) until the bibliography and index are current; with
//! `"off"` it runs nothing and says what it would have run.
//!
//! Each case checks the files the tools made against the same programs
//! run by hand as latexmk runs them (`bibtex main` in the output directory,
//! `makeindex -o main.ind main.idx`), and that the resident engine's final
//! `.aux` resolves every citation. The corpus-level P-T2 comparison with
//! `latexmk -pdf` is `tools/external-tools/xtools.py`.
//!
//! Skips where there is no TeX Live with bibtex and makeindex (e.g. CI).
#![cfg(feature = "kpathsea")]

mod common;

use flashtex_display_list::client::{Client, CompileRequest, Edit, Event};
use flashtex_display_list::json::Json;
use flashtex_engine::resolver::find_texlive_bin;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Host(Child, PathBuf);

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_file(&self.1);
    }
}

fn pool() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("pdftex.pool")
}

fn tex_bin() -> Option<PathBuf> {
    let b = find_texlive_bin()?;
    (b.join("bibtex").is_file() && b.join("makeindex").is_file()).then_some(b)
}

/// pdflatex.fmt made by this engine, once per test binary.
fn fmt_dir() -> PathBuf {
    static MADE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _once = MADE.lock().unwrap_or_else(|p| p.into_inner());
    // a directory of this process's own (common::fresh_dir), made once
    static DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let fmt = DIR
        .get_or_init(|| common::fresh_dir("flashtex-tools-fmt"))
        .clone();
    if fmt.join("pdflatex.fmt").is_file() {
        return fmt;
    }
    std::fs::create_dir_all(&fmt).unwrap();
    let st = Command::new(env!("CARGO_BIN_EXE_flashtex-initex"))
        .args([
            "-ini",
            "-jobname=pdflatex",
            "-progname=pdflatex",
            "-etex",
            "-translate-file=cp227.tcx",
            "pdflatex.ini",
        ])
        .current_dir(&fmt)
        .env("FLASHTEX_POOL", pool())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(st.success(), "building pdflatex.fmt failed");
    fmt
}

fn start_host(name: &str, extra: &[&str]) -> Host {
    start_host_env(name, extra, &[])
}

fn start_host_env(name: &str, extra: &[&str], env: &[(&str, &str)]) -> Host {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let sock = PathBuf::from(format!("/tmp/ftt-{}-{n}-{name}.sock", std::process::id()));
    let mut child = Command::new(env!("CARGO_BIN_EXE_flashtex-host"))
        .args(["--socket", sock.to_str().unwrap(), "--no-warm"])
        .args(extra)
        .env_remove("FLASHTEX_S0_CACHE")
        .envs(env.iter().copied())
        .env("FLASHTEX_POOL", pool())
        .env("FLASHTEX_FORMATS", fmt_dir())
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    loop {
        let mut line = String::new();
        if out.read_line(&mut line).unwrap() == 0 {
            panic!("the host exited before listening");
        }
        if line.contains("listening") {
            break;
        }
    }
    std::thread::spawn(move || for _ in out.lines() {});
    Host(child, sock)
}

/// What one compile cycle (the compile and its follow-ups) said.
#[derive(Default, Debug)]
struct Cycle {
    dones: Vec<Json>,
    tools: Vec<Json>,
    diagnostics: Vec<Json>,
    /// `diag-v1` (a client that accepted it).
    diags: Vec<flashtex_display_list::diag::Diag>,
}

impl Cycle {
    fn events(&self, event: &str) -> Vec<&Json> {
        self.tools
            .iter()
            .filter(|t| t.str_field("event") == Some(event))
            .collect()
    }
}

/// Compile and read until the cycle is `settled`.
fn cycle(c: &mut Client, req: &CompileRequest) -> Cycle {
    c.compile(req).unwrap();
    let mut cy = Cycle::default();
    loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Done(d) => cy.dones.push(d),
            Event::Diagnostic(d) => cy.diagnostics.push(d),
            Event::Diag(d) => cy.diags.push(d),
            Event::Tool(t) => {
                let settled =
                    t.str_field("event") == Some("settled") && t.int_field("id") == Some(req.id);
                cy.tools.push(t);
                if settled {
                    return cy;
                }
            }
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    }
}

fn scratch(name: &str) -> PathBuf {
    let d = common::fresh_dir(&format!("flashtex-tools-{name}"));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("out")).unwrap();
    d
}

fn req(id: i64, root: &Path, tools: &str) -> CompileRequest {
    let mut r = CompileRequest::new(id, root.to_str().unwrap(), "main.tex");
    r.output_dir = Some(root.join("out").to_str().unwrap().into());
    r.incremental = true;
    r.external_tools = Some(tools.into());
    r
}

const BIB_DOC: &str = r"\documentclass{article}
\begin{document}
Knuth wrote \cite{knuth84}; Lamport~\cite{lamport94} followed.
\bibliographystyle{plain}
\bibliography{refs}
\end{document}
";

const BIB: &str = r"@book{knuth84, author = {Donald E. Knuth}, title = {The {\TeX}book},
  publisher = {Addison-Wesley}, year = {1984}}
@book{lamport94, author = {Leslie Lamport}, title = {{\LaTeX}: A Document Preparation System},
  publisher = {Addison-Wesley}, year = {1994}}
@article{liang83, author = {Franklin M. Liang}, title = {Word Hy-phen-a-tion by Com-put-er},
  journal = {Stanford}, year = {1983}}
";

/// `bibtex main` as latexmk runs it: in the output directory, with the
/// project first on BIBINPUTS/BSTINPUTS. Returns the `.bbl`.
fn bibtex_by_hand(bin: &Path, root: &Path) -> Vec<u8> {
    let d = common::fresh_dir("flashtex-tools-hand");
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::copy(root.join("out/main.aux"), d.join("main.aux")).unwrap();
    let st = Command::new(bin.join("bibtex"))
        .arg("main")
        .current_dir(&d)
        .env("BIBINPUTS", format!("{}:", root.display()))
        .env("BSTINPUTS", format!("{}:", root.display()))
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(st.code().is_some());
    let bbl = std::fs::read(d.join("main.bbl")).unwrap();
    let _ = std::fs::remove_dir_all(&d);
    bbl
}

#[test]
fn bibtex_runs_and_the_host_compiles_again() {
    let Some(bin) = tex_bin() else {
        common::no_texlive();
        return;
    };
    let host = start_host("bib", &[]);
    let d = scratch("bib");
    std::fs::write(d.join("main.tex"), BIB_DOC).unwrap();
    std::fs::write(d.join("refs.bib"), BIB).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    let runs = cy.events("run");
    assert_eq!(runs.len(), 1, "{cy:?}");
    assert_eq!(runs[0].str_field("tool"), Some("bibtex"));
    assert_eq!(runs[0].str_field("file"), Some("main.aux"));
    let done = cy.events("done");
    assert_eq!(done[0].str_field("status"), Some("ok"), "{done:?}");
    assert_eq!(done[0].get("changed").and_then(Json::as_bool), Some(true));
    // The client's compile, then the host's own.
    assert!(cy.dones.len() >= 2, "{cy:?}");
    assert_eq!(cy.dones[0].str_field("cause"), None);
    assert_eq!(cy.dones[1].str_field("cause"), Some("tools"));
    let settled = cy.events("settled");
    assert_eq!(settled[0].get("ran").and_then(Json::as_bool), Some(true));
    // The .bbl is bibtex's, and the .aux resolves both citations.
    let bbl = std::fs::read(d.join("out/main.bbl")).unwrap();
    assert_eq!(bbl, bibtex_by_hand(&bin, &d));
    let aux = std::fs::read_to_string(d.join("out/main.aux")).unwrap();
    assert!(aux.contains("\\bibcite{knuth84}") && aux.contains("\\bibcite{lamport94}"));

    // A compile that changes nothing: bibtex is up to date.
    let cy = cycle(&mut c, &req(2, &d, "auto"));
    assert!(cy.events("run").is_empty(), "{cy:?}");
    assert_eq!(cy.dones.len(), 1);
    assert_eq!(
        cy.events("settled")[0].get("ran").and_then(Json::as_bool),
        Some(false)
    );

    // A new \cite: bibtex again, then the host's compile.
    let mut r = req(3, &d, "auto");
    r.buffers = vec![(
        "main.tex".into(),
        BIB_DOC.replace("followed.", "followed, as did Liang~\\cite{liang83}."),
    )];
    let cy = cycle(&mut c, &r);
    assert_eq!(cy.events("run").len(), 1, "{cy:?}");
    assert_eq!(cy.dones.last().unwrap().str_field("cause"), Some("tools"));
    let aux = std::fs::read_to_string(d.join("out/main.aux")).unwrap();
    assert!(aux.contains("\\bibcite{liang83}"), "{aux}");
    assert_eq!(
        std::fs::read(d.join("out/main.bbl")).unwrap(),
        bibtex_by_hand(&bin, &d)
    );

    // An edited .bib entry (the engine never reads the .bib: the compile
    // itself changes nothing, the tools see it).
    let mut r = req(4, &d, "auto");
    r.buffers = vec![(
        "refs.bib".into(),
        BIB.replace("The {\\TeX}book", "The New {\\TeX}book"),
    )];
    let cy = cycle(&mut c, &r);
    assert_eq!(cy.events("run").len(), 1, "{cy:?}");
    assert!(cy.events("run")[0]
        .str_field("reason")
        .is_some_and(|s| s.contains("changed")));
    let bbl = String::from_utf8(std::fs::read(d.join("out/main.bbl")).unwrap()).unwrap();
    assert!(bbl.contains("The New"), "{bbl}");
    assert_eq!(cy.dones.last().unwrap().str_field("cause"), Some("tools"));
    let _ = std::fs::remove_dir_all(&d);
}

/// A tool's warnings: `DIAGNOSTIC`s with `source`, or for a client that
/// accepted `diag-v1` (spec §6.7) `DIAG`s with `origin`, never both.
#[test]
fn a_tools_warnings_reach_both_kinds_of_client() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host("bibwarn", &[]);
    let bib = BIB.replace(
        "  publisher = {Addison-Wesley}, year = {1984}}",
        "  year = {1984}}",
    );
    for accept in [false, true] {
        let d = scratch(&format!("bibwarn-{accept}"));
        std::fs::write(d.join("main.tex"), BIB_DOC).unwrap();
        std::fs::write(d.join("refs.bib"), &bib).unwrap();
        let mut c = if accept {
            Client::connect_accepting(&host.1, &[flashtex_display_list::diag::CAPABILITY]).unwrap()
        } else {
            Client::connect(&host.1).unwrap()
        };
        let cy = cycle(&mut c, &req(1, &d, "auto"));
        let done = cy.events("done");
        assert_eq!(done[0].str_field("status"), Some("warnings"), "{cy:?}");
        let from_bibtex = cy
            .diagnostics
            .iter()
            .filter(|j| j.str_field("source") == Some("bibtex"))
            .count();
        let tool_diags: Vec<_> = cy.diags.iter().filter(|d| d.origin == "bibtex").collect();
        if accept {
            assert!(cy.diagnostics.is_empty(), "{cy:?}");
            assert!(!tool_diags.is_empty(), "{cy:?}");
            for (k, t) in tool_diags.iter().enumerate() {
                assert_eq!((t.id, t.seq, t.exact), (1, k as i64, false));
                assert!(t.code.starts_with("bibtex/"), "{t:?}");
                assert!(t.message.contains("publisher"), "{t:?}");
            }
        } else {
            assert!(cy.diags.is_empty(), "{cy:?}");
            assert!(from_bibtex > 0, "{cy:?}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[test]
fn off_runs_nothing_and_says_so() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host("off", &[]);
    let d = scratch("off");
    std::fs::write(d.join("main.tex"), BIB_DOC).unwrap();
    std::fs::write(d.join("refs.bib"), BIB).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    // No external_tools key: the host's default, off.
    let mut r = req(1, &d, "off");
    r.external_tools = None;
    let cy = cycle(&mut c, &r);
    assert!(cy.events("run").is_empty(), "{cy:?}");
    let skip = cy.events("skip");
    assert_eq!(skip.len(), 1, "{cy:?}");
    assert!(skip[0]
        .str_field("reason")
        .is_some_and(|s| s.contains("off for this project")));
    assert_eq!(cy.dones.len(), 1);
    assert!(!d.join("out/main.bbl").exists());
    // Said once per state: the same compile again says nothing more.
    let cy = cycle(&mut c, &req(2, &d, "off"));
    assert!(cy.events("skip").is_empty(), "{cy:?}");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_missing_bib_file_is_not_run() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host("nobib", &["--external-tools", "auto"]);
    let d = scratch("nobib");
    std::fs::write(d.join("main.tex"), BIB_DOC).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let mut r = req(1, &d, "auto");
    r.external_tools = None; // the host's default: auto
    let cy = cycle(&mut c, &r);
    assert!(cy.events("run").is_empty(), "{cy:?}");
    assert!(cy.events("skip")[0]
        .str_field("reason")
        .is_some_and(|s| s.contains("refs")));
    let skipped = |cy: &Cycle| cy.events("settled")[0].int_field("skipped");
    assert_eq!(skipped(&cy), Some(1), "{cy:?}");
    // The same state: said no more, and it still holds.
    let cy = cycle(&mut c, &req(2, &d, "auto"));
    assert_eq!((cy.events("skip").len(), skipped(&cy)), (0, Some(1)));
    // The name put right: bibtex runs and nothing is skipped; the same
    // mistake again is said again.
    let doc = BIB_DOC.replace("{refs}", "{books}");
    assert_ne!(doc, BIB_DOC);
    std::fs::write(d.join("books.bib"), BIB).unwrap();
    std::fs::write(d.join("main.tex"), doc).unwrap();
    let cy = cycle(&mut c, &req(3, &d, "auto"));
    assert_eq!((cy.events("run").len(), skipped(&cy)), (1, Some(0)));
    std::fs::write(d.join("main.tex"), BIB_DOC).unwrap();
    let cy = cycle(&mut c, &req(4, &d, "auto"));
    assert_eq!((cy.events("skip").len(), skipped(&cy)), (1, Some(1)));
    let _ = std::fs::remove_dir_all(&d);
}

const IDX_DOC: &str = r"\documentclass{article}
\usepackage{makeidx}
\makeindex
\begin{document}
Alpha\index{alpha} and beta\index{beta}.
\newpage
Gamma\index{gamma} and alpha again\index{alpha}.
\printindex
\end{document}
";

/// A document opened from its stored preamble has the `.idx` that
/// `\makeindex` opened there: an entry typed after the reopen reaches the
/// index. The opened run listed no file the preamble had written, so
/// makeindex never ran again until a full run (lane WRONG-PAGES).
#[test]
fn an_entry_typed_after_a_reopen_reaches_the_index() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    let cache = common::fresh_dir("flashtex-tools-idx-reopen-s0");
    std::fs::create_dir_all(&cache).unwrap();
    let env = [("FLASHTEX_S0_CACHE", cache.to_str().unwrap())];
    let d = scratch("idx-reopen");
    std::fs::write(d.join("main.tex"), IDX_DOC).unwrap();
    {
        let host = start_host_env("idx-reopen-1", &[], &env);
        let mut c = Client::connect(&host.1).unwrap();
        cycle(&mut c, &req(1, &d, "auto"));
        let stored = || {
            std::fs::read_dir(&cache)
                .unwrap()
                .any(|e| e.unwrap().path().extension().is_some_and(|x| x == "s0"))
        };
        let deadline = Instant::now() + Duration::from_secs(120);
        while !stored() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = c.bye();
    }
    let host = start_host_env("idx-reopen-2", &[], &env);
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    assert_eq!(cy.dones[0].str_field("mode"), Some("open"), "{cy:?}");
    let text = IDX_DOC.replace("Gamma", "Delta\\index{delta} gamma");
    std::fs::write(d.join("main.tex"), text).unwrap();
    cycle(&mut c, &req(2, &d, "auto"));
    let ind = std::fs::read_to_string(d.join("out/main.ind")).unwrap();
    assert!(ind.contains("\\item delta, 2"), "{ind}");
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn makeindex_runs_and_the_index_is_typeset() {
    let Some(bin) = tex_bin() else {
        common::no_texlive();
        return;
    };
    let host = start_host("idx", &[]);
    let d = scratch("idx");
    std::fs::write(d.join("main.tex"), IDX_DOC).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    let runs = cy.events("run");
    assert_eq!(runs.len(), 1, "{cy:?}");
    assert_eq!(runs[0].str_field("tool"), Some("makeindex"));
    assert_eq!(cy.dones.last().unwrap().str_field("cause"), Some("tools"));
    // makeindex by hand on the final .idx gives the .ind the host holds.
    let h = common::fresh_dir("flashtex-tools-idx-hand");
    let _ = std::fs::remove_dir_all(&h);
    std::fs::create_dir_all(&h).unwrap();
    std::fs::copy(d.join("out/main.idx"), h.join("main.idx")).unwrap();
    let st = Command::new(bin.join("makeindex"))
        .args(["-q", "-o", "main.ind", "main.idx"])
        .current_dir(&h)
        .status()
        .unwrap();
    assert!(st.success());
    assert_eq!(
        std::fs::read(h.join("main.ind")).unwrap(),
        std::fs::read(d.join("out/main.ind")).unwrap()
    );
    let ind = String::from_utf8(std::fs::read(d.join("out/main.ind")).unwrap()).unwrap();
    assert!(ind.contains("\\item alpha, 1, 2"), "{ind}");
    let _ = std::fs::remove_dir_all(&h);
    let _ = std::fs::remove_dir_all(&d);
}

/// What imakeidx does at `\printindex` (CI's TeX Live has no imakeidx): the
/// index file closed, makeindex run on it through `\write18` with a style
/// the document writes, and its output read back.
const IDX_WRITE18_DOC: &str = r#"\begin{filecontents}[overwrite]{dots.ist}
delim_0 " \\dotfill "
\end{filecontents}
\documentclass{article}
\usepackage{makeidx}
\makeindex
\begin{document}
Alpha\index{alpha} and beta\index{beta}.
\newpage
Gamma\index{gamma} and alpha again\index{alpha}.
\clearpage
\makeatletter\immediate\closeout\@indexfile\makeatother
\immediate\write18{makeindex -s dots.ist \jobname.idx}
\printindex
\end{document}
"#;

/// A `\write18` makeindex works on the output directory's files, as it does
/// where pdflatex runs in the project's directory (#2796): the first pass
/// already prints its own index. It used to look in the project's directory
/// only ("Input index file main.idx not found"), or index a stale `.idx`
/// there and write beside it.
#[test]
fn a_write18_makeindex_works_in_the_output_directory() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host("idxw18", &[]);
    let d = scratch("idxw18");
    std::fs::write(d.join("main.tex"), IDX_WRITE18_DOC).unwrap();
    let stale = "\\indexentry{stale}{7}\n";
    std::fs::write(d.join("main.idx"), stale).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "off"));
    let ind = std::fs::read_to_string(d.join("out/main.ind")).unwrap();
    assert!(ind.contains("\\item alpha \\dotfill 1, 2"), "{ind}");
    assert!(ind.contains("gamma") && !ind.contains("stale"), "{ind}");
    assert_eq!(std::fs::read_to_string(d.join("main.idx")).unwrap(), stale);
    for f in ["main.ind", "main.ilg", "dots.ist"] {
        assert!(!d.join(f).exists(), "{f} in the project's directory");
    }
    let log = std::fs::read_to_string(d.join("out/main.log")).unwrap();
    assert!(!log.contains("No file main.ind"), "{log}");
    assert_eq!(cy.dones[0].int_field("pages"), Some(3), "{cy:?}");

    // an edit's new entry is in that compile's own index
    std::fs::write(
        d.join("main.tex"),
        IDX_WRITE18_DOC.replace("again", "again\\index{delta}"),
    )
    .unwrap();
    cycle(&mut c, &req(2, &d, "off"));
    let ind = std::fs::read_to_string(d.join("out/main.ind")).unwrap();
    assert!(ind.contains("\\item delta \\dotfill 2"), "{ind}");
    let _ = std::fs::remove_dir_all(&d);
}

/// The host's own makeindex rule leaves an index the document's `\write18`
/// made from the same entries: it would drop the document's style, and the
/// two would make the `.ind` in turns. An index the document does not make
/// itself, or makes from an unfinished `.idx`, is still the rule's.
#[test]
fn the_makeindex_rule_leaves_an_index_the_document_makes() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host("idxrule", &[]);
    let d = scratch("idxrule");
    std::fs::write(d.join("main.tex"), IDX_WRITE18_DOC).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    assert!(cy.events("run").is_empty(), "{cy:?}");
    assert_eq!(cy.dones.len(), 1, "{cy:?}");
    let ind = std::fs::read_to_string(d.join("out/main.ind")).unwrap();
    assert!(ind.contains("\\item alpha \\dotfill 1, 2"), "{ind}");

    // makeindex run before the last entry is written: the rule's to finish
    std::fs::write(
        d.join("main.tex"),
        IDX_DOC.replace(
            "\\newpage",
            "\\newpage\n\\immediate\\write18{makeindex \\jobname.idx}",
        ),
    )
    .unwrap();
    let cy = cycle(&mut c, &req(2, &d, "auto"));
    assert!(!cy.events("run").is_empty(), "{cy:?}");

    // makeindex run after the index was printed: another pass prints it
    let last = |doc: &str| {
        doc.replace(
            "\\printindex",
            "\\printindex\n\\clearpage\\makeatletter\\immediate\\closeout\\@indexfile\n\
             \\immediate\\write18{makeindex \\jobname.idx}",
        )
    };
    let _ = std::fs::remove_file(d.join("out/main.ind"));
    let doc = last(&IDX_DOC.replace("again", "again\\index{omega}"));
    std::fs::write(d.join("main.tex"), doc).unwrap();
    let cy = cycle(&mut c, &req(3, &d, "auto"));
    let done = cy.dones.last().unwrap();
    assert!(cy.dones.len() > 1, "{cy:?}");
    assert_eq!(done.int_field("pages"), Some(3), "{cy:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// The engine run as `pdftex` keeps TeX Live's behaviour: only TeX looks
/// in `-output-directory` for its input, so makeindex does not find the
/// `.idx` there. TeX Live's own makeindex says the same.
#[test]
fn makeindex_of_the_engine_run_as_pdftex_ignores_the_output_directory() {
    let Some(bin) = tex_bin() else {
        common::no_texlive();
        return;
    };
    let d = scratch("idxcli");
    // (without the style, which makeindex does not find there either)
    let doc = IDX_WRITE18_DOC.replace("-s dots.ist ", "");
    std::fs::write(d.join("main.tex"), doc).unwrap();
    let run = |makeindex: &str| {
        let _ = std::fs::remove_file(d.join("out/main.ind"));
        let path = format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let o = Command::new(env!("CARGO_BIN_EXE_flashtex-initex"))
            .args([
                "-fmt=pdflatex",
                "-interaction=nonstopmode",
                "-output-directory=out",
                "main.tex",
            ])
            .current_dir(&d)
            .env("PATH", path)
            .env("FLASHTEX_POOL", pool())
            .env("FLASHTEX_FORMATS", fmt_dir())
            .env("FLASHTEX_MAKEINDEX", makeindex)
            .output()
            .unwrap();
        assert!(!d.join("out/main.ind").exists(), "{makeindex}");
        String::from_utf8_lossy(&o.stderr).into_owned()
    };
    for makeindex in ["in-process", "external"] {
        let e = run(makeindex);
        assert!(
            e.contains("Input index file main.idx not found."),
            "{makeindex}: {e}"
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// biblatex: the host runs the user's TeX Live biber on the `.bcf` and
/// compiles again with its `.bbl`. On macOS that biber is a universal
/// program whose loader needs `lipo -extract_family`, which macOS 26's
/// `lipo` lacks; the host runs this machine's slice of it instead
/// (`host::macho`).
#[test]
fn biber_runs_and_the_citations_resolve() {
    if !tex_bin().is_some_and(|b| b.join("biber").is_file()) {
        eprintln!("skipped: no TeX Live with biber");
        return;
    }
    let host = start_host("biber", &[]);
    let d = scratch("biber");
    std::fs::write(
        d.join("main.tex"),
        r"\documentclass{article}
\usepackage[backend=biber]{biblatex}
\addbibresource{refs.bib}
\begin{document}
Knuth wrote \cite{knuth84}.
\printbibliography
\end{document}
",
    )
    .unwrap();
    std::fs::write(d.join("refs.bib"), BIB).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    let dones = cy.events("done");
    assert_eq!(dones.len(), 1, "{cy:?}");
    assert_eq!(dones[0].str_field("tool"), Some("biber"));
    assert_eq!(dones[0].str_field("status"), Some("ok"), "{cy:?}");
    let bbl = String::from_utf8(std::fs::read(d.join("out/main.bbl")).unwrap()).unwrap();
    assert!(bbl.contains("\\entry{knuth84}{book}"), "{bbl}");
    assert_eq!(cy.dones.last().unwrap().str_field("cause"), Some("tools"));
    let _ = std::fs::remove_dir_all(&d);
}

/// A document's first compile runs a second pass for its `.aux` (DESIGN.md
/// §5.5), which typesets the pages again with the references resolved:
/// the client must end up holding those pages, not the first pass's (the
/// host's follow-up compiles after the tools rely on it too).
#[test]
fn later_passes_reach_the_client() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host("passes", &[]);
    let d = scratch("passes");
    std::fs::write(
        d.join("main.tex"),
        "\\documentclass{article}\\begin{document}\\section{One}\\label{s}See section~\\ref{s} \
         on page~\\pageref{s}.\\newpage Again \\ref{s}.\\end{document}\n",
    )
    .unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let held = |c: &mut Client, id: i64, incremental: bool| {
        let mut r = req(id, &d, "off");
        r.incremental = incremental;
        c.compile(&r).unwrap();
        let mut pages = std::collections::BTreeMap::new();
        loop {
            match c.next_event().unwrap().expect("host closed the connection") {
                Event::Page(p) => {
                    pages.insert(p.index, p.hash);
                }
                Event::Done(d) => return (pages, d),
                _ => {}
            }
        }
    };
    let (first, _) = held(&mut c, 1, true);
    // Every page again, from the host's cache (a non-incremental compile).
    let (again, done2) = held(&mut c, 2, false);
    assert_eq!(done2.str_field("mode"), Some("unchanged"), "{done2}");
    assert_eq!(first, again, "the client holds pages of an earlier pass");
    let _ = std::fs::remove_dir_all(&d);
}

/// Lane P4-MULTIPASS: a compile whose `.aux` passes stopped for the tools
/// (`DONE.deferred`) gets its follow-up even when the tools change nothing
/// (bibtex on a `\cite` of a key the `.bib` lacks leaves the `.bbl` as it
/// was), with and without a viewport (the L4 path's `finish`): the new
/// label's `\ref` is resolved by that follow-up, as latexmk's next
/// pdflatex run resolves it.
#[test]
fn deferred_passes_run_after_tools_that_change_nothing() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    for viewport in [None, Some(0)] {
        let host = start_host("deferred", &[]);
        let d = scratch("deferred");
        let doc = |extra: &str| {
            format!(
                "\\documentclass{{article}}\n\\begin{{document}}\n\\section{{One}}\\label{{s}}\
                 Knuth wrote \\cite{{knuth84}}, see \\ref{{s}}.{extra}\n\\bibliographystyle{{plain}}\n\
                 \\bibliography{{refs}}\n\\end{{document}}\n"
            )
        };
        std::fs::write(d.join("main.tex"), doc("")).unwrap();
        std::fs::write(d.join("refs.bib"), BIB).unwrap();
        let mut c = Client::connect(&host.1).unwrap();
        cycle(&mut c, &req(1, &d, "auto"));
        let bbl = std::fs::read(d.join("out/main.bbl")).unwrap();
        std::fs::write(
            d.join("main.tex"),
            doc("\n\\section{Two}\\label{t}See \\ref{t} and \\cite{nosuchkey}."),
        )
        .unwrap();
        let mut r = req(2, &d, "auto");
        r.viewport = viewport;
        let cy = cycle(&mut c, &r);
        let bib = cy
            .events("done")
            .into_iter()
            .find(|t| t.str_field("tool") == Some("bibtex"))
            .cloned();
        assert!(bib.is_some(), "{viewport:?}: bibtex did not run: {cy:?}");
        assert_eq!(std::fs::read(d.join("out/main.bbl")).unwrap(), bbl);
        assert_eq!(
            cy.dones[0].get("deferred").and_then(Json::as_bool),
            Some(true),
            "{viewport:?}: the passes did not wait for bibtex: {cy:?}"
        );
        assert!(
            cy.dones.len() >= 2,
            "{viewport:?}: no follow-up for the deferred passes: {cy:?}"
        );
        let aux = std::fs::read_to_string(d.join("out/main.aux")).unwrap();
        assert!(aux.contains("\\newlabel{t}"), "{aux}");
        let log = std::fs::read_to_string(d.join("out/main.log")).unwrap();
        assert!(
            !log.contains("Reference `t'"),
            "{viewport:?}: the new label's reference is still undefined: {log}"
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}

/// A key's compile that ends while a tool still runs for the compile before
/// it: when the tool changed its output, the host's follow-up compile and
/// `settled` carry the newest compile's id. Before, both had the older id and
/// the newest compile was never `settled` (the app's export waited for it
/// until it gave up). The typed letter is in the source once.
#[cfg(unix)]
#[test]
fn a_tools_follow_up_answers_the_newest_compile() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let Some(real) = tex_bin().map(|b| b.canonicalize().unwrap()) else {
        common::no_texlive();
        return;
    };
    // a TeX Live of links whose bibtex waits for the file `go`
    let (d, tree) = (scratch("newest"), scratch("newest-tl"));
    let bin = tree.join("bin").join(real.file_name().unwrap());
    std::fs::create_dir_all(&bin).unwrap();
    let link = |from: &Path, to: &Path, but: &str| {
        for e in std::fs::read_dir(from).unwrap().flatten() {
            if e.file_name() != but {
                symlink(e.path(), to.join(e.file_name())).unwrap();
            }
        }
    };
    link(real.parent().unwrap().parent().unwrap(), &tree, "bin");
    link(&real, &bin, "bibtex");
    let go = d.join("go");
    let slow = format!(
        "#!/bin/sh\nn=0\nwhile [ ! -f '{}' ] && [ $n -lt 600 ]; do sleep 0.1; n=$((n+1)); done\n\
         exec '{}' \"$@\"\n",
        go.display(),
        real.join("bibtex").display()
    );
    std::fs::write(bin.join("bibtex"), slow).unwrap();
    std::fs::set_permissions(bin.join("bibtex"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let host = start_host_env(
        "newest",
        &[],
        &[
            ("FLASHTEX_BIBTEX", "external"),
            ("FLASHTEX_TEXLIVE_BIN", bin.to_str().unwrap()),
        ],
    );
    std::fs::write(d.join("main.tex"), BIB_DOC).unwrap();
    std::fs::write(d.join("refs.bib"), BIB).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    c.compile(&req(1, &d, "auto")).unwrap();
    let mut text = BIB_DOC.to_string();
    let edit = Edit {
        path: "main.tex".into(),
        offset: text.find("followed").unwrap() as u64,
        delete: 0,
        insert: "q".into(),
    };
    apply(&mut text, &edit);
    let mut typed = req(2, &d, "auto");
    typed.edits = vec![edit];
    // (a `settled` for 1 after 2 ended is the fault)
    let (mut ended, mut follow_ups) = (false, vec![]);
    loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Tool(t) if t.str_field("event") == Some("run") && !ended => {
                c.compile(&typed).unwrap();
            }
            Event::Done(j) if j.str_field("cause") == Some("tools") => {
                follow_ups.push(j.int_field("id"));
            }
            Event::Done(j) if j.int_field("id") == Some(2) => {
                ended = true;
                std::fs::write(&go, "").unwrap();
            }
            Event::Tool(t) if t.str_field("event") == Some("settled") => {
                assert_eq!(t.int_field("id"), Some(2), "{t}");
                break;
            }
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    }
    assert!(!follow_ups.is_empty(), "bibtex's output was not taken up");
    assert!(follow_ups.iter().all(|i| *i == Some(2)), "{follow_ups:?}");
    assert_eq!(std::fs::read_to_string(d.join("main.tex")).unwrap(), text);
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_dir_all(&tree);
}

/// A tool that runs out of time is killed, reported (`status: timeout`),
/// and its output is not used; the cycle still settles.
#[test]
fn a_tool_out_of_time_is_reported_and_its_output_unused() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host("timeout", &["--tool-timeout", "0.000001"]);
    let d = scratch("timeout");
    std::fs::write(d.join("main.tex"), BIB_DOC).unwrap();
    std::fs::write(d.join("refs.bib"), BIB).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    let done = cy.events("done");
    assert_eq!(done.len(), 1, "{cy:?}");
    assert_eq!(done[0].str_field("status"), Some("timeout"), "{cy:?}");
    assert_eq!(done[0].get("changed").and_then(Json::as_bool), Some(false));
    assert!(!d.join("out/main.bbl").exists());
    // The only follow-up is the `.aux` passes the first compile left for
    // after the tools (lane P4-MULTIPASS, `incr::Session::set_defer`),
    // not a compile of an output the tool did not make.
    let deferred = cy.dones[0].get("deferred").and_then(Json::as_bool) == Some(true);
    assert_eq!(
        cy.dones.len(),
        1 + deferred as usize,
        "no follow-up compile but the deferred passes: {cy:?}"
    );
    if deferred {
        assert_eq!(
            cy.dones[1].get("deferred").and_then(Json::as_bool),
            Some(false)
        );
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A shell-escape command's scratch file, made, read and removed within
/// one run (minted 3: `latexminted config` writes `_<hash>.config.minted`,
/// the run `\input`s it, `latexminted cleanconfig` deletes it), is not an
/// input that changed: before, every compile of such a document ran the
/// five passes `MAX_PASSES` allows, one per keystroke too. Like latexmk,
/// which compares a source before the run with after it, the host now
/// stops when nothing else changed. A file that was there before the
/// commands and is gone after them still counts as changed.
#[test]
fn a_shell_commands_scratch_file_is_not_a_changed_input() {
    if tex_bin().is_none() || cfg!(windows) {
        eprintln!("skipped: no TeX Live (or no POSIX shell)");
        return;
    }
    let host = start_host("scratch", &[]);
    let d = scratch("scratch");
    let doc = |keep: &str| {
        format!(
            "\\documentclass{{article}}\n\\begin{{document}}\n\
             \\immediate\\write18{{printf 'made by a tool' > tool-scratch.tex}}\n\
             \\input{{tool-scratch}}\n\
             \\immediate\\write18{{rm -f tool-scratch.tex{keep}}}\n\
             Text.\n\\end{{document}}\n"
        )
    };
    std::fs::write(d.join("main.tex"), doc("")).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let mut r = req(1, &d, "auto");
    r.shell_escape = "on".into();
    let passes = |cy: &Cycle| cy.dones.last().unwrap().int_field("passes").unwrap();
    let cy = cycle(&mut c, &r);
    // the first pass writes the .aux, the second reads it back: done
    assert!(passes(&cy) <= 2, "{:?}", cy.dones);
    let mut r2 = req(2, &d, "auto");
    r2.shell_escape = "on".into();
    r2.edits = vec![Edit {
        path: "main.tex".into(),
        offset: doc("").find("Text.").unwrap() as u64,
        delete: 0,
        insert: "More ".into(),
    }];
    let cy = cycle(&mut c, &r2);
    // (no checkpoint restores with the scratch file gone: a cold pass,
    // and the `.aux` pass after it)
    assert!(passes(&cy) <= 2, "{:?}", cy.dones);
    // A file the project had before the commands ran, removed by them, is
    // not the commands' scratch: the next pass reads it missing.
    std::fs::write(d.join("kept.tex"), "kept").unwrap();
    let doc2 = "\\documentclass{article}\n\\begin{document}\n\
                \\immediate\\write18{true}\n\\InputIfFileExists{kept}{}{}\n\
                \\immediate\\write18{rm -f kept.tex}\nText.\n\\end{document}\n";
    std::fs::write(d.join("main.tex"), doc2).unwrap();
    let mut r3 = req(3, &d, "auto");
    r3.shell_escape = "on".into();
    let cy = cycle(&mut c, &r3);
    assert!(passes(&cy) >= 2, "{:?}", cy.dones);
    let _ = std::fs::remove_dir_all(&d);
}

/// An output file the run wrote and closed, which one of its own shell
/// commands then removed (minted 3 writes `_<hash>.data.minted`, and
/// `latexminted` deletes it), is gone as the run left it: an edit still
/// restores a checkpoint and stops after one pass when nothing else
/// changed (issue #2790). Before, the restore took the file as changed by
/// another program: every edit of a minted document compiled from scratch.
/// A shell command's scratch file in the output directory (where
/// `latexminted` writes with `-output-directory`) is the commands' scratch
/// as one in the working directory is: before, every pass found it changed
/// and the compile ran the five passes `MAX_PASSES` allows.
#[test]
fn an_output_a_shell_command_removed_keeps_edits_incremental() {
    if tex_bin().is_none() || cfg!(windows) {
        eprintln!("skipped: no TeX Live (or no POSIX shell)");
        return;
    }
    let host = start_host("removed", &[]);
    let d = scratch("removed");
    let doc = "\\documentclass{article}\n\\begin{document}\n\
               Page one.\n\
               \\immediate\\openout9=tool-data.txt\n\
               \\immediate\\write9{data for the tool}\n\
               \\immediate\\closeout9\n\
               \\immediate\\write18{printf 'made by a tool' > out/tool-scratch.tex}\n\
               \\InputIfFileExists{tool-scratch.tex}{}{}\n\
               \\immediate\\write18{rm -f out/tool-data.txt out/tool-scratch.tex}\n\
               \\newpage Page two.\n\\newpage Page three.\n\\end{document}\n";
    std::fs::write(d.join("main.tex"), doc).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let mut r = req(1, &d, "auto");
    r.shell_escape = "on".into();
    let cy = cycle(&mut c, &r);
    let last = |cy: &Cycle| cy.dones.last().unwrap().clone();
    assert!(
        last(&cy).int_field("passes").unwrap() <= 2,
        "{:?}",
        cy.dones
    );
    assert!(!d.join("out/tool-data.txt").exists());
    let mut text = doc.to_string();
    for (id, at, insert) in [(2, "Page three.", "More "), (3, "Page one.", "Less ")] {
        let mut r = req(id, &d, "auto");
        r.shell_escape = "on".into();
        let e = Edit {
            path: "main.tex".into(),
            offset: text.find(at).unwrap() as u64,
            delete: 0,
            insert: insert.into(),
        };
        apply(&mut text, &e);
        r.edits = vec![e];
        let done = last(&cycle(&mut c, &r));
        let modes: Vec<&str> = done
            .get("pass_modes")
            .and_then(Json::as_array)
            .unwrap_or(&[])
            .iter()
            .filter_map(Json::as_str)
            .collect();
        assert_eq!(modes, ["incremental"], "edit {insert:?}: {done}");
        assert!(!d.join("out/tool-data.txt").exists());
        assert!(!d.join("out/tool-scratch.tex").exists());
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A file the old run read with a stream still open at a convergence
/// point, which had already changed on disk when the compile began and
/// which one of the new run's commands then rewrote, holds what the
/// command wrote, not what the compile began with: the old run's later
/// pages, which read the rest of it, are no longer what it holds (review
/// on #2715). The edit computed at the start (the change on disk) said the
/// rest was as the old run read it; the convergence test now compares
/// the file with the disk at the start (`rewritten_since_read`), and the
/// rest is typeset live.
#[test]
fn a_changed_file_a_command_rewrote_is_not_kept_from_the_old_run() {
    if tex_bin().is_none() || cfg!(windows) {
        eprintln!("skipped: no TeX Live (or no POSIX shell)");
        return;
    }
    let host = start_host("rewritten", &[]);
    let d = scratch("rewritten");
    // gen.tex: 28 paragraphs, a page break, then a last paragraph with the
    // word on the command line, which it also writes to said.txt
    std::fs::write(
        d.join("mk.sh"),
        "{ i=1; while [ $i -le 28 ]; do\n\
         printf 'Paragraph %s: alpha beta gamma delta epsilon zeta eta theta iota kappa \
         lambda mu nu xi omicron pi rho sigma tau upsilon phi chi psi omega.\\n\\n' $i; i=$((i+1)); done\n\
         printf '%s\\n' '\\clearpage' \"Last: $1.\" \
         \"\\\\immediate\\\\openout7=said.txt\\\\immediate\\\\write7{$1}\\\\immediate\\\\closeout7\"\n\
         } > gen.tex\n",
    )
    .unwrap();
    let doc = "\\documentclass{article}\n\\begin{document}\n\
               \\immediate\\write18{sh mk.sh one}\n\
               \\input{gen}\n\\end{document}\n";
    std::fs::write(d.join("main.tex"), doc).unwrap();
    let said = || std::fs::read_to_string(d.join("out/said.txt")).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let mut r = req(1, &d, "auto");
    r.shell_escape = "on".into();
    cycle(&mut c, &r);
    assert_eq!(said().trim(), "one");
    // Another program changes gen.tex (paragraph 27, the same length).
    let g = std::fs::read_to_string(d.join("gen.tex")).unwrap();
    std::fs::write(
        d.join("gen.tex"),
        g.replace("Paragraph 27: alpha", "Paragraph 27: ALPHA"),
    )
    .unwrap();
    // The edit changes the command, which rewrites gen.tex.
    let mut r = req(2, &d, "auto");
    r.shell_escape = "on".into();
    r.edits = vec![Edit {
        path: "main.tex".into(),
        offset: doc.find("one}").unwrap() as u64,
        delete: 3,
        insert: "two".into(),
    }];
    cycle(&mut c, &r);
    assert_eq!(said().trim(), "two");
    let _ = std::fs::remove_dir_all(&d);
}

/// A `latexminted` run whose inputs repeat is replayed from its record
/// (`shellmemo`): the files it wrote and removed, its exit status, without
/// starting it. minted 3 runs `latexminted config` and `cleanconfig` at a
/// document's first `minted` block; an edit before that block restarts the
/// run before both, and they ran again live (about 200 ms each) on
/// exactly the same inputs. A stand-in `latexminted` on `PATH` that does
/// what those two do with minted's files, and counts its runs, shows the
/// edit before the commands runs none of them, and an edit of what they
/// read runs both, with the new result.
#[test]
fn a_latexminted_run_whose_inputs_repeat_is_replayed() {
    if tex_bin().is_none() || cfg!(windows) {
        eprintln!("skipped: no TeX Live (or no POSIX shell)");
        return;
    }
    let d = scratch("replay");
    // (outside the project: the stand-in's own log is no file of its)
    let bin = common::fresh_dir("flashtex-tools-replay-bin");
    std::fs::create_dir_all(&bin).unwrap();
    // (nor beside it: the program's directory is part of its state)
    let logs = common::fresh_dir("flashtex-tools-replay-log");
    let runs = logs.join("runs.log");
    let fake = bin.join("latexminted");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\nd=\"${{TEXMF_OUTPUT_DIRECTORY:-.}}\"\n\
             [ -f '{0}' ] || echo other > \"$d/_other.data.minted\"\n\
             echo \"$1\" >> '{0}'\n\
             case \"$1\" in\n\
             config) {{ printf '\\\\def\\\\toolsaid{{'; cat \"$d/_$4.data.minted\"; printf '}}'; }} \
             > \"$d/_$4.config.minted\"; rm -f \"$d/_$4.data.minted\";;\n\
             cleanconfig) rm -f \"$d/_$4.config.minted\";;\nesac\n",
            runs.display()
        ),
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let host = start_host_env("replay", &[], &[("PATH", &path)]);
    let doc = "\\documentclass{article}\n\\begin{document}\n\
               Page one.\n\
               \\immediate\\openout9=_abc.data.minted\n\
               \\immediate\\write9{data one}\n\
               \\immediate\\closeout9\n\
               \\immediate\\write18{latexminted config --timestamp 1 abc}\n\
               \\input{_abc.config.minted}\n\
               \\immediate\\write18{latexminted cleanconfig --timestamp 1 abc}\n\
               \\immediate\\openout8=said.txt\\immediate\\write8{\\toolsaid}\\immediate\\closeout8\n\
               \\newpage Page two.\n\\newpage Page three.\n\\end{document}\n";
    std::fs::write(d.join("main.tex"), doc).unwrap();
    let count = || {
        std::fs::read_to_string(&runs)
            .unwrap_or_default()
            .lines()
            .count()
    };
    let said = || std::fs::read_to_string(d.join("out/said.txt")).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let mut r = req(1, &d, "auto");
    r.shell_escape = "on".into();
    cycle(&mut c, &r);
    let first = count();
    assert!(first >= 2, "{first} runs");
    assert_eq!(said().trim(), "data one");
    // Another job sharing the output directory wrote its own minted file
    // while the first run ran (the stand-in's first run does it), and
    // removes it: no replay may put it back.
    std::fs::remove_file(d.join("out/_other.data.minted")).unwrap();
    let mut text = doc.to_string();
    for (id, at, insert, live) in [
        // (the first run, which saw the other job's write, is not kept)
        (2, "Page one.", "Less ", None),
        (3, "Page one.", "Even ", Some(0)),
        (4, "data one", "new ", Some(2)),
        (5, "Page one.", "More ", Some(0)),
        // (after the commands: a checkpoint after them is restored, what
        // they read the same, `shellmemo::inputs_key`)
        (6, "Page three.", "Late ", Some(0)),
    ] {
        let mut r = req(id, &d, "auto");
        r.shell_escape = "on".into();
        let e = Edit {
            path: "main.tex".into(),
            offset: text.find(at).unwrap() as u64,
            delete: 0,
            insert: insert.into(),
        };
        apply(&mut text, &e);
        r.edits = vec![e];
        let before = count();
        let cy = cycle(&mut c, &r);
        if id == 6 {
            let done = cy.dones.last().unwrap();
            assert!(done.int_field("restart_page").unwrap() >= 1, "{done}");
            assert_eq!(done.int_field("passes"), Some(1), "{done}");
        }
        if let Some(live) = live {
            assert_eq!(count() - before, live, "edit {insert:?}: live runs");
        }
        assert!(
            !d.join("out/_other.data.minted").exists(),
            "edit {insert:?}"
        );
        let want = if id >= 4 { "new data one" } else { "data one" };
        assert_eq!(said().trim(), want, "edit {insert:?}");
        assert!(!d.join("out/_abc.data.minted").exists());
        assert!(!d.join("out/_abc.config.minted").exists());
    }
    // A configuration file `latexminted` loads appears in the project: an
    // edit after the commands may not keep what they did without it (they
    // run again, from before them).
    std::fs::write(d.join(".latexminted_config"), "{}\n").unwrap();
    let mut r = req(7, &d, "auto");
    r.shell_escape = "on".into();
    let e = Edit {
        path: "main.tex".into(),
        offset: text.find("Page three.").unwrap() as u64,
        delete: 0,
        insert: "Later ".into(),
    };
    apply(&mut text, &e);
    r.edits = vec![e];
    let before = count();
    cycle(&mut c, &r);
    assert_eq!(count() - before, 2, "a new configuration: live runs");
    assert_eq!(said().trim(), "new data one");
    let _ = std::fs::remove_dir_all(&d);
    let _ = std::fs::remove_dir_all(&bin);
    let _ = std::fs::remove_dir_all(&logs);
}

/// minted writes `_<hash>.data.minted` for each command it runs, and
/// `latexminted config` on the first listing's page removes it. A key in a
/// listing on page eight, typed while the last one's is still the text on
/// disk, goes on from just before that listing: the pages between the two
/// listings are as the run left them, the file gone
/// (`system::Instance::Gone`), and are not typeset again from page two.
#[cfg(unix)]
#[test]
fn a_file_a_command_removed_is_gone_at_the_pages_after_it() {
    if tex_bin().is_none() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let d = scratch("removed-instance");
    let bin = common::fresh_dir("flashtex-tools-removed-instance-bin");
    let fake = bin.join("latexminted");
    std::fs::write(
        &fake,
        "#!/bin/sh\nd=\"$TEXMF_OUTPUT_DIRECTORY\"\ncase \"$1\" in\n\
         config) rm -f \"$d/_$4.data.minted\";;\n\
         highlight) cp \"$d/_$4.data.minted\" \"$d/_$4.highlight.minted\";;\nesac\n",
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let host = start_host_env("removed-instance", &[], &[("PATH", &path)]);
    let run = |command: &str, data: &str| {
        format!(
            "\\immediate\\openout9=_abc.data.minted\n\\immediate\\write9{{{data}}}\n\
             \\immediate\\closeout9\n\
             \\immediate\\write18{{latexminted {command} --timestamp 1 abc}}\n"
        )
    };
    let mut text =
        String::from("\\documentclass{article}\n\\begin{document}\nPage one.\\newpage\n");
    text.push_str(&run("config", "settings"));
    for p in 2..8 {
        text.push_str(&format!("Page {p}.\\newpage\n"));
    }
    text.push_str(&run("highlight", "code"));
    text.push_str("\\input{_abc.highlight.minted}\n\\end{document}\n");
    std::fs::write(d.join("main.tex"), &text).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let mut code = "code".to_string();
    for id in 1..5 {
        let mut r = req(id, &d, "auto");
        r.shell_escape = "on".into();
        if id > 1 {
            let e = Edit {
                path: "main.tex".into(),
                offset: (text.find(&code).unwrap() + code.len()) as u64,
                delete: 0,
                insert: "x".into(),
            };
            apply(&mut text, &e);
            code.push('x');
            r.edits = vec![e];
        }
        let cy = cycle(&mut c, &r);
        let done = cy.dones.last().unwrap();
        let shown = std::fs::read_to_string(d.join("out/_abc.highlight.minted")).unwrap();
        assert_eq!(shown.trim(), code, "compile {id}");
        if id > 1 {
            let from = done.int_field("restart_page").unwrap();
            assert!(from >= 6, "compile {id} went back to page {from}: {done}");
        }
    }
    drop(host);
    for d in [&d, &bin] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// The commands minted runs for each key in a listing are run by one
/// `latexminted` the host keeps ready (`latexminted`), each on the files of
/// its moment, not by a new Python each; a project whose shell is off runs
/// nothing. A stand-in laid out as TeX Live has its own logs each start of
/// Python and each command.
#[cfg(unix)]
#[test]
fn a_key_in_a_listing_starts_no_python() {
    let python = Command::new("python3").arg("-c").arg("pass").status();
    if tex_bin().is_none() || !python.is_ok_and(|s| s.success()) {
        eprintln!("skipped: no TeX Live or no python3");
        return;
    }
    let d = scratch("ready");
    let bin = common::fresh_dir("flashtex-tools-ready-bin");
    let logs = common::fresh_dir("flashtex-tools-ready-log");
    let log = logs.join("log");
    let package = bin.join("latexminted-0-py3-none-any.whl/latexminted");
    std::fs::create_dir_all(&package).unwrap();
    for m in ["batch", "clean", "highlight", "styledef"] {
        std::fs::write(package.join(format!("command_{m}.py")), "").unwrap();
    }
    std::fs::write(
        package.join("__init__.py"),
        format!(
            "import os, sys\n\
             def log(w):\n    with open({:?}, 'a') as f: f.write(w + '\\n')\n\
             log('start')\n\
             def main():\n\
             \x20   if sys.argv[1] == '--version': sys.exit()\n\
             \x20   log(' '.join(sys.argv[1:]))\n\
             \x20   out = os.environ['TEXMF_OUTPUT_DIRECTORY']\n\
             \x20   data = open(out + '/_abc.data.minted').read().strip()\n\
             \x20   open(out + '/_abc.highlight.minted', 'w').write('\\\\def\\\\toolsaid{{' + data + '}}')\n",
            log.to_str().unwrap()
        ),
    )
    .unwrap();
    let launcher = bin.join("latexminted.py");
    std::fs::write(
        &launcher,
        "#!/usr/bin/env python3\nimport pathlib, sys\n\
         here = pathlib.Path(__file__).resolve().parent\n\
         sys.path.insert(0, str(next(here.glob('*.whl'))))\n\
         from latexminted import main\nmain()\n",
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::os::unix::fs::symlink(&launcher, bin.join("latexminted")).unwrap();
    // (a module of the project's is not the launcher's)
    std::fs::write(d.join("pathlib.py"), "raise SystemExit(9)\n").unwrap();
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let host = start_host_env("ready", &[], &[("PATH", &path)]);
    let mut text = "\\documentclass{article}\n\\begin{document}\nPage one.\n\\newpage\n\
                    \\immediate\\openout9=_abc.data.minted\n\
                    \\immediate\\write9{code}\n\
                    \\immediate\\closeout9\n\
                    \\immediate\\write18{latexminted highlight --timestamp 1 abc}\n\
                    \\input{_abc.highlight.minted}\n\
                    \\immediate\\openout8=said.txt\\immediate\\write8{\\toolsaid}\\immediate\\closeout8\n\
                    Page two.\n\\end{document}\n"
        .to_string();
    std::fs::write(d.join("main.tex"), &text).unwrap();
    let logged = |what: &str| {
        let l = std::fs::read_to_string(&log).unwrap_or_default();
        l.lines().filter(|l| *l == what).count()
    };
    let mut c = Client::connect(&host.1).unwrap();
    let mut code = "code".to_string();
    for id in 1..5 {
        let mut r = req(id, &d, "auto");
        r.shell_escape = "on".into();
        if id > 1 {
            let e = Edit {
                path: "main.tex".into(),
                offset: (text.find(&code).unwrap() + code.len()) as u64,
                delete: 0,
                insert: "x".into(),
            };
            apply(&mut text, &e);
            code.push('x');
            r.edits = vec![e];
        }
        cycle(&mut c, &r);
        let said = std::fs::read_to_string(d.join("out/said.txt")).unwrap();
        assert_eq!(said.trim(), code, "compile {id}");
    }
    let commands = logged("highlight --timestamp 1 abc");
    assert!(commands >= 4, "{commands} commands");
    assert_eq!(logged("start"), 1, "starts of Python");
    let mut r = req(9, &d, "auto");
    r.shell_escape = "off".into();
    cycle(&mut c, &r);
    assert_eq!(logged("highlight --timestamp 1 abc"), commands, "shell off");
    drop(host);
    for d in [&d, &bin, &logs] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// The stress document: two tables of contents (LaTeX opens the `.toc`
/// twice, issue #1294), sections with labels, references and citations
/// over a dozen pages, and a bibliography bibtex makes.
fn stress_doc() -> String {
    const WORDS: &[&str] = &[
        "lorem",
        "ipsum",
        "dolor",
        "sit",
        "amet",
        "consectetur",
        "adipiscing",
        "elit",
        "sed",
        "eiusmod",
        "tempor",
        "incididunt",
        "labore",
        "dolore",
        "magna",
        "aliqua",
        "veniam",
    ];
    let mut x: u64 = 7;
    let mut word = move || {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        WORDS[(x >> 33) as usize % WORDS.len()]
    };
    let mut s = String::from(
        "\\documentclass{article}\n\\begin{document}\n\\tableofcontents\n\\tableofcontents\n",
    );
    let keys = ["knuth84", "lamport94"];
    for k in 0..8 {
        s.push_str(&format!("\\section{{Part {k}}}\\label{{sec:{k}}}\n"));
        // a line the second `.toc` stream writes, not yet flushed at the
        // restart point the `\\relax` line after it makes
        s.push_str(&format!(
            "\\makeatletter\\relax\\immediate\\write\\tf@toc{{\\string\\contentsline{{section}}{{Note {k}}}{{{k}}}{{}}}}\\makeatother\n\\relax\n"
        ));
        for p in 0..5 {
            let words: Vec<&str> = (0..70).map(|_| word()).collect();
            s.push_str(&format!("Paragraph {k}.{p}: {}.\n\n", words.join(" ")));
        }
        s.push_str(&format!(
            "See Section~\\ref{{sec:{}}} and \\cite{{{}}}.\n\n",
            (k + 3) % 8,
            keys[k % 2]
        ));
    }
    s.push_str("\\bibliographystyle{plain}\n\\bibliography{refs}\n\\end{document}\n");
    s
}

/// An edit of `text` (deterministic in `n`): a citation added, a letter
/// changed, a sentence added, or a section inserted.
fn stress_edit(text: &str, n: u64) -> Edit {
    let k = (n * 5 + 3) % 8;
    let para = format!("Paragraph {k}.{}: ", n % 5);
    let at = text.find(&para).map(|i| i + para.len()).unwrap_or(0);
    let (delete, insert, at) = match n % 4 {
        0 => (0, format!("See also \\cite{{liang83}} ({n}). "), at),
        1 => (1, "Q".to_string(), at),
        2 => (0, format!("A new sentence {n} moves the text. "), at),
        _ => {
            let s = format!("\\section{{Part {k}}}");
            let at = text.find(&s).unwrap_or(at);
            (0, format!("\\section{{Inserted {n}}}\nWords {n}.\n\n"), at)
        }
    };
    Edit {
        path: "main.tex".into(),
        offset: at as u64,
        delete,
        insert,
    }
}

fn apply(text: &mut String, e: &Edit) {
    let a = e.offset as usize;
    text.replace_range(a..a + e.delete as usize, &e.insert);
}

/// Interleaved compiles, external tools and preemption (issue #1294): each
/// round sends an edit and, right behind it, another (which preempts the
/// first compile, its `.aux` passes or the tools' follow-up), with restart
/// points between most pages (`FLASHTEX_SEGMENT_S`). After every round the
/// output files -- `.toc` (written by two streams), `.aux`, `.bbl` -- must
/// hold no NUL and equal a fresh host's on a copy of the sources.
#[test]
fn edits_tools_and_preemption_leave_the_output_files_exact() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host_env(
        "stress",
        &[],
        &[
            ("FLASHTEX_SEGMENT_S", "0.0005"),
            ("FLASHTEX_TIMED_S", "0.0000001"),
        ],
    );
    let fresh = start_host("stress-fresh", &[]);
    let d = scratch("stress");
    let mut text = stress_doc();
    std::fs::write(d.join("main.tex"), &text).unwrap();
    std::fs::write(d.join("refs.bib"), BIB).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let mut f = Client::connect(&fresh.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    assert!(!cy.events("done").is_empty(), "bibtex did not run: {cy:?}");
    let mut id = 1;
    for round in 0..8u64 {
        let e1 = stress_edit(&text, 2 * round);
        apply(&mut text, &e1);
        let e2 = stress_edit(&text, 2 * round + 1);
        apply(&mut text, &e2);
        let mut r1 = req(id + 1, &d, "auto");
        r1.edits = vec![e1];
        let mut r2 = req(id + 2, &d, "auto");
        r2.edits = vec![e2];
        id += 2;
        // the second right behind the first, as typing sends them
        c.compile(&r1).unwrap();
        let cy = cycle(&mut c, &r2);
        for done in &cy.dones {
            let st = done.str_field("status");
            assert!(
                matches!(st, Some("ok") | Some("cancelled")),
                "round {round}: {done}"
            );
        }
        assert_eq!(
            std::fs::read(d.join("main.tex")).unwrap(),
            text.as_bytes(),
            "round {round}: the edits"
        );
        // a fresh host on a copy of the sources
        let fd = scratch(&format!("stress-fresh-{round}"));
        std::fs::write(fd.join("main.tex"), &text).unwrap();
        std::fs::write(fd.join("refs.bib"), BIB).unwrap();
        cycle(&mut f, &req(1000 + round as i64, &fd, "auto"));
        for ext in ["toc", "aux", "bbl"] {
            let name = format!("out/main.{ext}");
            let got = std::fs::read(d.join(&name)).unwrap_or_default();
            assert!(
                !got.contains(&0),
                "round {round}: main.{ext} holds NUL bytes"
            );
            let want = std::fs::read(fd.join(&name)).unwrap_or_default();
            assert!(
                got == want,
                "round {round}: main.{ext} differs from a fresh host's:\n{}\n---\n{}",
                String::from_utf8_lossy(&got),
                String::from_utf8_lossy(&want)
            );
        }
        let _ = std::fs::remove_dir_all(&fd);
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A book-like document: a table of contents, labelled sections with
/// references, index entries and the index at the end, over `sections`
/// sections of five paragraphs; the last section's paragraph starts with
/// `LATE`.
fn provisional_doc(sections: usize) -> String {
    let mut s = String::from(
        "\\documentclass{article}\n\\usepackage{makeidx}\n\\makeindex\n\\begin{document}\n\\tableofcontents\n\\newpage\n",
    );
    let mut x: u64 = 11;
    let mut word = move || {
        x = x
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        [
            "lorem", "ipsum", "dolor", "sit", "amet", "magna", "aliqua", "veniam",
        ][(x >> 33) as usize % 8]
    };
    for k in 0..sections {
        s.push_str(&format!("\\section{{Part {k}}}\\label{{sec:{k}}}\n"));
        if k + 1 == sections {
            s.push_str("LATE ");
        }
        for p in 0..5 {
            let words: Vec<&str> = (0..90).map(|_| word()).collect();
            s.push_str(&format!(
                "Paragraph {k}.{p}\\index{{word{}}}: {}.\n\n",
                (k + p) % 7,
                words.join(" ")
            ));
        }
        s.push_str(&format!(
            "See Section~\\ref{{sec:{}}} on page~\\pageref{{sec:{}}}.\n\n",
            (k + 5) % sections,
            (k + 5) % sections
        ));
    }
    s.push_str("\\printindex\n\\end{document}\n");
    s
}

/// Lane COLD-TYPE (DESIGN.md §5.4, "provisional page"): an edit typed right
/// after a document's first compile, before it has converged. That compile
/// ran one pass and left its `.aux` and `.toc` for the next pass, after the
/// tools (`DONE` `deferred`), and the next pass re-typesets from the start.
/// Taking those changes up in the edit's own pass made the edited page wait
/// for every page before it (*Infinite Descent ×2*, page 887: 35 s per key,
/// host level). The edit's first pass now takes the last run's own outputs
/// as that run read them and restarts at the edit: the edited page is the
/// compile's first page, sent at once and marked stale (`PAGES`), and the
/// passes after it replace it. A second key, which stops that compile in its
/// provisional pass or in the background pass after it (one that has not read
/// the edited file yet sees nothing new, and went on), gets the same. The end
/// result equals a fresh host's.
#[test]
fn an_edit_before_the_document_converged_gets_its_page_first_marked_provisional() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host("prov", &[]);
    let fresh = start_host("prov-fresh", &[]);
    let d = scratch("prov");
    let mut text = provisional_doc(24);
    std::fs::write(d.join("main.tex"), &text).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    // The first compile: its first DONE, the tools due.
    c.compile(&req(1, &d, "auto")).unwrap();
    let first = loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Done(j) => break j,
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    };
    assert_eq!(
        first.get("deferred").and_then(Json::as_bool),
        Some(true),
        "the first compile did not leave its passes to the tools: {first}"
    );
    let pages = first.int_field("pages").unwrap_or(0) as u32;
    assert!(pages > 20, "{first}");
    // The key at once, in the last section; a second one there as soon as
    // the first one's page is out and its PAGES came (it stops that compile,
    // in its provisional pass or in the background pass after it). Not on the
    // page itself: once a newer compile is queued the host sends the older
    // one's PAGES no more (`pages_status`), and there was a race for it.
    let at = text.find("LATE ").unwrap() + 2;
    let key = |text: &mut String, id: i64, letter: &str| {
        let edit = Edit {
            path: "main.tex".into(),
            offset: at as u64,
            delete: 0,
            insert: letter.into(),
        };
        apply(text, &edit);
        let mut r = req(id, &d, "auto");
        r.edits = vec![edit];
        r
    };
    c.compile(&key(&mut text, 2, "q")).unwrap();
    // Until the last key's cycle has settled: each key's first page,
    // whether the PAGES after it marked it stale, its DONEs.
    let mut first_page: std::collections::HashMap<i64, u32> = Default::default();
    let mut marked: std::collections::HashMap<i64, bool> = Default::default();
    let (mut cur, mut dones) = (0i64, vec![]);
    loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Started(j) => cur = j.int_field("id").unwrap_or(0),
            Event::Page(p) if cur >= 2 && !first_page.contains_key(&cur) => {
                first_page.insert(cur, p.index);
            }
            Event::Pages(j) if cur >= 2 && !marked.contains_key(&cur) => {
                if let Some(&f) = first_page.get(&cur) {
                    let stale = j
                        .get("stale")
                        .and_then(Json::as_array)
                        .map(<[Json]>::to_vec)
                        .unwrap_or_default();
                    marked.insert(
                        cur,
                        stale.iter().any(|r| {
                            let r = r.as_array().map(<[Json]>::to_vec).unwrap_or_default();
                            let n = |i: usize| r.get(i).and_then(Json::as_i64).unwrap_or(-1);
                            n(0) <= f as i64 && f as i64 <= n(1)
                        }),
                    );
                    if cur == 2 {
                        c.compile(&key(&mut text, 3, "z")).unwrap();
                    }
                }
            }
            Event::Done(j) if j.int_field("id").is_some_and(|i| i >= 2) => dones.push(j),
            Event::Tool(t)
                if t.int_field("id") == Some(3) && t.str_field("event") == Some("settled") =>
            {
                break
            }
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    }
    for id in [2, 3] {
        let f = *first_page
            .get(&id)
            .unwrap_or_else(|| panic!("key {id}'s compile sent no page: {dones:?}"));
        assert!(
            f + 4 >= pages,
            "key {id}'s compile sent page {f} of {pages} first, not the edited page \
             (re-typesetting every page before it): {dones:?}"
        );
        assert_eq!(
            marked.get(&id),
            Some(&true),
            "key {id}'s edited page was not sent stale: {dones:?}"
        );
    }
    let done3 = dones
        .iter()
        .find(|d| d.int_field("id") == Some(3))
        .expect("no DONE for the second key");
    assert_eq!(done3.str_field("status"), Some("ok"), "{done3}");
    assert_eq!(
        done3.get("provisional").and_then(Json::as_bool),
        Some(true),
        "{done3}"
    );
    // Converged: a compile with nothing new changes nothing.
    let cy = cycle(&mut c, &req(4, &d, "auto"));
    assert_eq!(cy.dones[0].str_field("mode"), Some("unchanged"), "{cy:?}");
    // The output equals a fresh host's on a copy of the source.
    let fd = scratch("prov-copy");
    std::fs::write(fd.join("main.tex"), &text).unwrap();
    cycle(
        &mut Client::connect(&fresh.1).unwrap(),
        &req(1, &fd, "auto"),
    );
    // (pdfTeX's `/ID` hashes the output file's path, which differs)
    let no_id = |mut b: Vec<u8>| {
        if let Some(i) = b.windows(6).rposition(|w| w == b"/ID [<") {
            let end = (i + 76).min(b.len());
            b[i..end].fill(b'.');
        }
        b
    };
    for ext in ["pdf", "aux", "toc", "idx", "ind"] {
        let name = format!("out/main.{ext}");
        let got = no_id(std::fs::read(d.join(&name)).unwrap_or_default());
        let want = no_id(std::fs::read(fd.join(&name)).unwrap_or_default());
        assert!(!want.is_empty(), "the fresh host made no main.{ext}");
        assert!(got == want, "main.{ext} differs from a fresh host's");
    }
    let _ = std::fs::remove_dir_all(&fd);
    let _ = std::fs::remove_dir_all(&d);
}

/// DESIGN.md §5.4 (the tools' follow-up after a first open): a key typed
/// while that follow-up pass runs. The pass restarts at the anchor because
/// an `.aux` appeared, so it cannot converge; it used to keep nothing of the
/// complete run it replaces (`restore_discard`), so the key could not abandon
/// it, only settle it (while `paused_how` said "abandoned"), and the key's
/// compile restarted from that pass's last page, re-typesetting every page
/// before the edit (the first test above failed so about one run in 22, when
/// its key came after the follow-up had started). The pass now holds the old
/// run (`incr::Session::hold_old`): the key here comes once the follow-up has
/// sent a page, abandons it, and its compile's first page is the edited
/// page, provisional. The end result equals a fresh host's.
#[test]
fn a_key_during_the_tools_follow_up_abandons_it_and_gets_its_page_first() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host("hold", &[]);
    let fresh = start_host("hold-fresh", &[]);
    let d = scratch("hold");
    // (long enough that the follow-up pass is still running when the key,
    // sent after its first page, reaches the host)
    let mut text = provisional_doc(80);
    std::fs::write(d.join("main.tex"), &text).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    c.compile(&req(1, &d, "auto")).unwrap();
    let first = loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Done(j) => break j,
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    };
    assert_eq!(
        first.get("deferred").and_then(Json::as_bool),
        Some(true),
        "the first compile did not leave its passes to the tools: {first}"
    );
    let pages = first.int_field("pages").unwrap_or(0) as u32;
    assert!(pages > 60, "{first}");
    // The tools run, then their follow-up compile: the key once it has sent
    // a page (the pass from the anchor, under way).
    loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Page(_) => break,
            Event::Done(j) => panic!("the follow-up ended before it sent a page: {j}"),
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    }
    let at = text.find("LATE ").unwrap() + 2;
    let edit = Edit {
        path: "main.tex".into(),
        offset: at as u64,
        delete: 0,
        insert: "q".into(),
    };
    apply(&mut text, &edit);
    let mut r = req(2, &d, "auto");
    r.edits = vec![edit];
    c.compile(&r).unwrap();
    let (mut cur, mut first_page, mut marked, mut dones) = (0i64, None, None, vec![]);
    loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Started(j) => cur = j.int_field("id").unwrap_or(0),
            Event::Page(p) if cur == 2 && first_page.is_none() => first_page = Some(p.index),
            Event::Pages(j) if cur == 2 && marked.is_none() => {
                if let Some(f) = first_page {
                    let stale = j
                        .get("stale")
                        .and_then(Json::as_array)
                        .map(<[Json]>::to_vec)
                        .unwrap_or_default();
                    marked = Some(stale.iter().any(|r| {
                        let r = r.as_array().map(<[Json]>::to_vec).unwrap_or_default();
                        let n = |i: usize| r.get(i).and_then(Json::as_i64).unwrap_or(-1);
                        n(0) <= f as i64 && f as i64 <= n(1)
                    }));
                }
            }
            Event::Done(j) if j.int_field("id") == Some(2) => dones.push(j),
            Event::Tool(t)
                if t.int_field("id") == Some(2) && t.str_field("event") == Some("settled") =>
            {
                break
            }
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    }
    let done = dones.first().expect("no DONE for the key");
    let how = done
        .get("stages")
        .and_then(|s| s.str_field("paused_how"))
        .map(str::to_string);
    assert_eq!(
        how.as_deref(),
        Some("abandoned"),
        "the key did not abandon the follow-up pass it stopped: {dones:?}"
    );
    let f = first_page.unwrap_or_else(|| panic!("the key's compile sent no page: {dones:?}"));
    assert!(
        f + 4 >= pages,
        "the key's compile sent page {f} of {pages} first, not the edited page \
         (re-typesetting every page before it): {dones:?}"
    );
    assert_eq!(
        marked,
        Some(true),
        "the key's edited page was not sent stale: {dones:?}"
    );
    assert_eq!(done.str_field("status"), Some("ok"), "{done}");
    assert_eq!(
        done.get("provisional").and_then(Json::as_bool),
        Some(true),
        "{done}"
    );
    // Converged: a compile with nothing new changes nothing.
    let cy = cycle(&mut c, &req(3, &d, "auto"));
    assert_eq!(cy.dones[0].str_field("mode"), Some("unchanged"), "{cy:?}");
    // The output equals a fresh host's on a copy of the source.
    let fd = scratch("hold-copy");
    std::fs::write(fd.join("main.tex"), &text).unwrap();
    cycle(
        &mut Client::connect(&fresh.1).unwrap(),
        &req(1, &fd, "auto"),
    );
    // (pdfTeX's `/ID` hashes the output file's path, which differs)
    let no_id = |mut b: Vec<u8>| {
        if let Some(i) = b.windows(6).rposition(|w| w == b"/ID [<") {
            let end = (i + 76).min(b.len());
            b[i..end].fill(b'.');
        }
        b
    };
    for ext in ["pdf", "aux", "toc", "idx", "ind"] {
        let name = format!("out/main.{ext}");
        let got = no_id(std::fs::read(d.join(&name)).unwrap_or_default());
        let want = no_id(std::fs::read(fd.join(&name)).unwrap_or_default());
        assert!(!want.is_empty(), "the fresh host made no main.{ext}");
        assert!(got == want, "main.{ext} differs from a fresh host's");
    }
    let _ = std::fs::remove_dir_all(&fd);
    let _ = std::fs::remove_dir_all(&d);
}

/// DESIGN.md §5.4 (the open's own next pass): with no tools due (here they
/// are off), a first open's compile runs its pass from the anchor, because
/// the `.aux` appeared, right after the first; a key typed while it runs (a
/// user at a page of a long document that is still converging) used to wait
/// for that pass to reach the edited page, since it kept nothing of the
/// first pass (`restore_discard`, `incr::Session::hold_old`: on Infinite
/// Descent x2's page 887, 32 s). That pass now holds the old run too: the key
/// abandons it, and its compile's first page is the edited page,
/// provisional. The end result equals a fresh host's.
#[test]
fn a_key_during_the_opens_own_next_pass_abandons_it_and_gets_its_page_first() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host("hold-open", &[]);
    let fresh = start_host("hold-open-fresh", &[]);
    let d = scratch("hold-open");
    let mut text = provisional_doc(80);
    std::fs::write(d.join("main.tex"), &text).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    c.compile(&req(1, &d, "off")).unwrap();
    // The key once the open's next pass has sent a page (one before the
    // furthest page the first pass sent).
    let mut furthest = 0;
    loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Page(p) if furthest > 40 && p.index + 20 < furthest => break,
            Event::Page(p) => furthest = furthest.max(p.index),
            Event::Done(j) => panic!("the open ended before its next pass sent a page: {j}"),
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    }
    let pages = furthest + 1;
    let at = text.find("LATE ").unwrap() + 2;
    let edit = Edit {
        path: "main.tex".into(),
        offset: at as u64,
        delete: 0,
        insert: "q".into(),
    };
    apply(&mut text, &edit);
    let mut r = req(2, &d, "off");
    r.edits = vec![edit];
    c.compile(&r).unwrap();
    let (mut cur, mut first_page, mut marked) = (0i64, None, None);
    let done = loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Started(j) => cur = j.int_field("id").unwrap_or(0),
            Event::Page(p) if cur == 2 && first_page.is_none() => first_page = Some(p.index),
            Event::Pages(j) if cur == 2 && marked.is_none() => {
                if let Some(f) = first_page {
                    let stale = j
                        .get("stale")
                        .and_then(Json::as_array)
                        .map(<[Json]>::to_vec)
                        .unwrap_or_default();
                    marked = Some(stale.iter().any(|r| {
                        let r = r.as_array().map(<[Json]>::to_vec).unwrap_or_default();
                        let n = |i: usize| r.get(i).and_then(Json::as_i64).unwrap_or(-1);
                        n(0) <= f as i64 && f as i64 <= n(1)
                    }));
                }
            }
            Event::Done(j) if j.int_field("id") == Some(2) => break j,
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    };
    let how = done
        .get("stages")
        .and_then(|s| s.str_field("paused_how"))
        .map(str::to_string);
    assert_eq!(
        how.as_deref(),
        Some("abandoned"),
        "the key did not abandon the open's pass it stopped: {done}"
    );
    let f = first_page.unwrap_or_else(|| panic!("the key's compile sent no page: {done}"));
    assert!(
        f + 4 >= pages,
        "the key's compile sent page {f} of {pages} first, not the edited page \
         (re-typesetting every page before it): {done}"
    );
    assert_eq!(
        marked,
        Some(true),
        "the key's edited page was not sent stale: {done}"
    );
    assert_eq!(done.str_field("status"), Some("ok"), "{done}");
    assert_eq!(
        done.get("provisional").and_then(Json::as_bool),
        Some(true),
        "{done}"
    );
    // Converged: a compile with nothing new changes nothing.
    let cy = cycle(&mut c, &req(3, &d, "off"));
    assert_eq!(cy.dones[0].str_field("mode"), Some("unchanged"), "{cy:?}");
    // The output equals a fresh host's on a copy of the source.
    let fd = scratch("hold-open-copy");
    std::fs::write(fd.join("main.tex"), &text).unwrap();
    cycle(&mut Client::connect(&fresh.1).unwrap(), &req(1, &fd, "off"));
    // (pdfTeX's `/ID` hashes the output file's path, which differs)
    let no_id = |mut b: Vec<u8>| {
        if let Some(i) = b.windows(6).rposition(|w| w == b"/ID [<") {
            let end = (i + 76).min(b.len());
            b[i..end].fill(b'.');
        }
        b
    };
    for ext in ["pdf", "aux", "toc", "idx"] {
        let name = format!("out/main.{ext}");
        let got = no_id(std::fs::read(d.join(&name)).unwrap_or_default());
        let want = no_id(std::fs::read(fd.join(&name)).unwrap_or_default());
        assert!(!want.is_empty(), "the fresh host made no main.{ext}");
        assert!(got == want, "main.{ext} differs from a fresh host's");
    }
    let _ = std::fs::remove_dir_all(&fd);
    let _ = std::fs::remove_dir_all(&d);
}

/// Issue #2867 (found by lane x-review-5): page one writes and closes
/// `tool-data.txt`; a shell command on page two reads it and removes it.
/// An edit on page two restores a checkpoint after page one, where the
/// file was there: the command must find it, as in a run from scratch, so
/// that checkpoint cannot be restored (the command removed what the run
/// had written by then) and the restart walks back past the `\openout`.
/// An edit after the command still restores a checkpoint after it. The
/// same when page one's file is made by a shell command, not the engine.
#[test]
fn a_restore_sees_an_output_a_later_command_removed() {
    if tex_bin().is_none() || cfg!(windows) {
        eprintln!("skipped: no TeX Live (or no POSIX shell)");
        return;
    }
    let host = start_host("cmdremoved", &[]);
    let mut c = Client::connect(&host.1).unwrap();
    for (n, made) in [
        "\\immediate\\openout9=tool-data.txt\n\
         \\immediate\\write9{data}\n\
         \\immediate\\closeout9\n",
        "\\immediate\\write18{printf data > out/tool-data.txt}\n",
    ]
    .into_iter()
    .enumerate()
    {
        restore_after_a_command_removed(
            &mut c,
            &format!("cmdremoved{n}"),
            100 * n as i64,
            made,
            "out/tool-data.txt",
        );
    }
}

/// #2867 for a file in a subfolder of the output directory, which a shell
/// command on page one makes (minted's `_minted-*` folders, an
/// `\include`'s outputs in a subfolder): the folder's tree is watched too.
#[test]
fn a_restore_sees_a_file_in_a_subfolder_a_later_command_removed() {
    if tex_bin().is_none() || cfg!(windows) {
        eprintln!("skipped: no TeX Live (or no POSIX shell)");
        return;
    }
    let host = start_host("cmdsubdir", &[]);
    let mut c = Client::connect(&host.1).unwrap();
    restore_after_a_command_removed(
        &mut c,
        "cmdsubdir",
        0,
        "\\immediate\\write18{mkdir -p out/sub/deeper && printf data > out/sub/deeper/tool-data.txt}\n",
        "out/sub/deeper/tool-data.txt",
    );
}

/// #2867 for a file a pipe's command makes (`\\openout|"cmd"`,
/// `\\input|"cmd"`): what a pipe's command changes is watched as a
/// `\\write18`'s is. (A restore after an `\\input|` already restarts before
/// it: the journal finds no such file.)
#[test]
fn a_restore_sees_a_file_a_pipe_made_that_a_later_command_removed() {
    if tex_bin().is_none() || cfg!(windows) {
        eprintln!("skipped: no TeX Live (or no POSIX shell)");
        return;
    }
    let host = start_host("cmdpipe", &[]);
    let mut c = Client::connect(&host.1).unwrap();
    for (n, made) in [
        "\\immediate\\openout5=|\"cat > out/tool-data.txt\"\n\
         \\immediate\\write5{data}\\immediate\\closeout5\n",
        "\\makeatletter\\@@input|\"printf data > out/tool-data.txt\" \\makeatother\n",
    ]
    .into_iter()
    .enumerate()
    {
        restore_after_a_command_removed(
            &mut c,
            &format!("cmdpipe{n}"),
            100 * n as i64,
            made,
            "out/tool-data.txt",
        );
    }
}

fn restore_after_a_command_removed(c: &mut Client, name: &str, ids: i64, made: &str, file: &str) {
    let d = scratch(name);
    let doc = format!(
        "\\documentclass{{article}}\n\\begin{{document}}\n\
         Page one.\n{made}\
         \\newpage Page two.\n\
         \\immediate\\write18{{if test -f {file}; then printf found > out/flag.tex; else printf missing > out/flag.tex; fi; rm -f {file}}}\n\
         \\makeatletter\\everyeof{{\\noexpand}}\\edef\\flag{{\\@@input flag.tex }}\\everyeof{{}}\\makeatother\n\
         \\typeout{{FLAG=[\\flag]}}\\flag\n\
         \\newpage Page three.\n\n\\newpage Page four.\n\\end{{document}}\n"
    );
    let doc = doc.as_str();
    std::fs::write(d.join("main.tex"), doc).unwrap();
    let mut r = req(ids + 1, &d, "off");
    r.shell_escape = "on".into();
    let cy = cycle(c, &r);
    eprintln!("first: {:?}", cy.dones);
    let flag = || {
        let log = std::fs::read_to_string(d.join("out/main.log")).unwrap();
        log.lines()
            .find(|l| l.starts_with("FLAG="))
            .unwrap_or("none")
            .to_string()
    };
    // (`\@@input`'s end of line is a space)
    assert_eq!(flag(), "FLAG=[found ]", "{name}");
    let mut text = doc.to_string();
    for (id, at, insert) in [
        (2, "Page two.", "More "),
        (3, "Page three.", "Less "),
        (4, "Page four.", "Last "),
    ] {
        let mut r = req(ids + id, &d, "off");
        r.shell_escape = "on".into();
        let e = Edit {
            path: "main.tex".into(),
            offset: text.find(at).unwrap() as u64,
            delete: 0,
            insert: insert.into(),
        };
        apply(&mut text, &e);
        r.edits = vec![e];
        let cy = cycle(c, &r);
        eprintln!("edit {insert:?}: {:?}", cy.dones);
        // (after the command, a checkpoint after it is restored; before it,
        // the restart is before page one's `\openout`, where on main
        // `changed_outside` refuses the file the command removed, and the
        // compile is cold: #2848 keeps it incremental)
        if id == 4 {
            let done = cy.dones.first().unwrap().to_string();
            assert!(done.contains("\"pass_modes\":[\"incremental\"]"), "{done}");
        }
        assert_eq!(flag(), "FLAG=[found ]", "{name}: edit {insert:?}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// #2867 for a file in a subfolder that a command rewrites in place
/// (`printf ... > sub/val.tex`: the folder's stamp does not change). Page
/// one's command writes `one`, page two reads it and a second command
/// writes `two`. An edit on page two must not restore the checkpoint after
/// page one, where the file held `one`: the restore would read `two`.
/// (Review lane x-review-6: the kept listing of an unchanged subfolder
/// hid both commands' changes.)
#[test]
fn a_restore_sees_a_subfolder_file_a_command_rewrote_in_place() {
    if tex_bin().is_none() || cfg!(windows) {
        eprintln!("skipped: no TeX Live (or no POSIX shell)");
        return;
    }
    let host = start_host("cmdinplace", &[]);
    let mut c = Client::connect(&host.1).unwrap();
    let d = scratch("cmdinplace");
    std::fs::create_dir_all(d.join("sub")).unwrap();
    std::fs::write(d.join("sub/val.tex"), "zero").unwrap();
    let doc = "\\documentclass{article}\n\\begin{document}\n\
         Page one.\n\\immediate\\write18{printf one > sub/val.tex}\n\
         \\newpage Page two.\n\
         \\makeatletter\\everyeof{\\noexpand}\\edef\\val{\\@@input sub/val.tex }\\everyeof{}\\makeatother\n\
         \\typeout{VAL=[\\val]}\\val\n\
         \\immediate\\write18{printf two > sub/val.tex}\n\
         \\newpage Page three.\n\n\\newpage Page four.\n\\end{document}\n";
    std::fs::write(d.join("main.tex"), doc).unwrap();
    let val = || {
        let log = std::fs::read_to_string(d.join("out/main.log")).unwrap();
        log.lines()
            .find(|l| l.starts_with("VAL="))
            .unwrap_or("none")
            .to_string()
    };
    let mut r = req(1, &d, "off");
    r.shell_escape = "on".into();
    let cy = cycle(&mut c, &r);
    eprintln!("first: {:?}", cy.dones);
    assert_eq!(val(), "VAL=[one ]");
    let mut text = doc.to_string();
    for (id, at, insert) in [(2, "Page two.", "More "), (3, "Page three.", "Less ")] {
        let mut r = req(id, &d, "off");
        r.shell_escape = "on".into();
        let e = Edit {
            path: "main.tex".into(),
            offset: text.find(at).unwrap() as u64,
            delete: 0,
            insert: insert.into(),
        };
        apply(&mut text, &e);
        r.edits = vec![e];
        let cy = cycle(&mut c, &r);
        eprintln!("edit {insert:?}: {:?}", cy.dones);
        assert_eq!(val(), "VAL=[one ]", "edit {insert:?}");
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// #2877 review (lane x-review-6): a pipe opened by `\openin|"cmd"`. Its
/// command removes the file page one wrote, after page two's `\write18`
/// read it; an edit on page two restores the checkpoint after page one,
/// where the command must find the file. The pdfTeX engine dropped an
/// `\openin|` pipe's process at the open, so it was never waited for and
/// what its command changed was never noted, closed by `\closein` or not.
/// A pipe whose file is dropped unclosed (opened again for another file)
/// is never waited for: its changes are unknown, and no checkpoint before
/// it is restored.
#[test]
fn a_restore_sees_an_output_an_openin_pipe_removed() {
    if tex_bin().is_none() || cfg!(windows) {
        eprintln!("skipped: no TeX Live (or no POSIX shell)");
        return;
    }
    let host = start_host("cmdopenin", &[]);
    let mut c = Client::connect(&host.1).unwrap();
    for (n, after) in ["\\closein5", "\\openin5=flag.tex \\closein5"]
        .into_iter()
        .enumerate()
    {
        let d = scratch(&format!("cmdopenin{n}"));
        let doc = format!(
            "\\documentclass{{article}}\n\\begin{{document}}\n\
             Page one.\n\
             \\immediate\\openout9=tool-data.txt\n\
             \\immediate\\write9{{data}}\\immediate\\closeout9\n\
             \\newpage Page two.\n\
             \\immediate\\write18{{if test -f out/tool-data.txt; then printf found > out/flag.tex; else printf missing > out/flag.tex; fi}}\n\
             \\makeatletter\\everyeof{{\\noexpand}}\\edef\\flag{{\\@@input flag.tex }}\\everyeof{{}}\\makeatother\n\
             \\typeout{{FLAG=[\\flag]}}\\flag\n\
             \\openin5=|\"rm -f out/tool-data.txt\" {after}\n\
             \\newpage Page three.\n\\end{{document}}\n"
        );
        std::fs::write(d.join("main.tex"), &doc).unwrap();
        let flag = || {
            let log = std::fs::read_to_string(d.join("out/main.log")).unwrap();
            log.lines()
                .find(|l| l.starts_with("FLAG="))
                .unwrap_or("none")
                .to_string()
        };
        let ids = 100 * n as i64;
        let mut r = req(ids + 1, &d, "off");
        r.shell_escape = "on".into();
        cycle(&mut c, &r);
        assert_eq!(flag(), "FLAG=[found ]", "{after}");
        assert!(!d.join("out/tool-data.txt").exists(), "{after}");
        let mut text = doc.clone();
        for (id, at, insert) in [(2, "Page three.", "Less "), (3, "Page two.", "More ")] {
            let mut r = req(ids + id, &d, "off");
            r.shell_escape = "on".into();
            let e = Edit {
                path: "main.tex".into(),
                offset: text.find(at).unwrap() as u64,
                delete: 0,
                insert: insert.into(),
            };
            apply(&mut text, &e);
            r.edits = vec![e];
            let cy = cycle(&mut c, &r);
            eprintln!("{after}: edit {insert:?}: {:?}", cy.dones);
            assert_eq!(flag(), "FLAG=[found ]", "{after}: edit {insert:?}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}

/// nomencl, as latexmk's `nomenclature_latexmkrc` makes it: makeindex on
/// `main.nlo` with `nomencl.ist`, then a compile that prints the list.
#[test]
fn nomencl_runs_makeindex_with_its_style() {
    if tex_bin().is_none() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let host = start_host("nomencl", &[]);
    let d = scratch("nomencl");
    std::fs::write(
        d.join("main.tex"),
        r"\documentclass{article}
\usepackage{nomencl}
\makenomenclature
\begin{document}
Speed $v$\nomenclature{$v$}{speed} and time $t$\nomenclature{$t$}{time}.
\printnomenclature
\end{document}
",
    )
    .unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    let runs = cy.events("run");
    assert_eq!(runs.len(), 1, "{cy:?}");
    assert_eq!(runs[0].str_field("tool"), Some("makeindex"));
    assert_eq!(runs[0].str_field("file"), Some("main.nlo"));
    let nls = String::from_utf8(std::fs::read(d.join("out/main.nls")).unwrap()).unwrap();
    assert!(nls.contains("\\begin{thenomenclature}"), "{nls}");
    assert!(nls.contains("\\item [{$t$}]\\begingroup time"), "{nls}");
    assert!(d.join("out/main.nlg").is_file());
    assert_eq!(cy.dones.last().unwrap().str_field("cause"), Some("tools"));
    // an unchanged compile runs nothing
    let cy = cycle(&mut c, &req(2, &d, "auto"));
    assert!(cy.events("run").is_empty(), "{cy:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// LaTeX's doc package (every `.dtx` file): its index and list of changes
/// are made with its own styles, as `l3build doc` runs makeindex. The
/// default style read `level>key=text` as other text, and LaTeX stopped in
/// the index it made of `array.dtx`: no PDF.
#[test]
fn a_dtx_files_index_and_changes_have_docs_styles() {
    let Some(bin) = tex_bin() else {
        eprintln!("skipped: no TeX Live");
        return;
    };
    let host = start_host("docindex", &[]);
    let d = scratch("docindex");
    std::fs::write(
        d.join("main.tex"),
        r"\documentclass{ltxdoc}
\EnableCrossrefs\CodelineIndex\RecordChanges
\begin{document}
\changes{v1.0}{2026/01/01}{First version}
\DescribeMacro{\one} \DescribeEnv{two} Text \verb|x&y|\SpecialUsageIndex{\three}.
\begin{macro}{\four}\changes{v1.1}{2026/02/01}{New}
\end{macro}
\PrintChanges
\PrintIndex
\end{document}
",
    )
    .unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    let ran = |f: &str| {
        cy.events("run")
            .iter()
            .any(|r| r.str_field("file") == Some(f))
    };
    assert!(ran("main.idx") && ran("main.glo"), "{cy:?}");
    let out = d.join("out");
    for (ist, input, made) in [("gind.ist", "idx", "ind"), ("gglo.ist", "glo", "gls")] {
        let by_hand = format!("by-hand.{made}");
        let ok = Command::new(bin.join("makeindex"))
            .args(["-q", "-s", ist, "-o", &by_hand, "-t", "by-hand.log"])
            .arg(format!("main.{input}"))
            .current_dir(&out)
            .status()
            .unwrap();
        assert!(ok.success());
        let ours = std::fs::read(out.join(format!("main.{made}"))).unwrap();
        assert_eq!(
            ours,
            std::fs::read(out.join(&by_hand)).unwrap(),
            "main.{made}"
        );
        assert!(ours.len() > 200, "main.{made}");
    }
    // an unchanged compile runs nothing
    let cy = cycle(&mut c, &req(2, &d, "auto"));
    assert!(cy.events("run").is_empty(), "{cy:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// An index TeX stops in for good (an entry inputs a file there isn't):
/// the document is typeset without it, and the client told. Corrected, the
/// entry reaches makeindex and the index is there: the bad `.ind` used to
/// stop every later compile before that, until the output folder was
/// deleted.
#[test]
fn a_bad_index_costs_the_index_alone() {
    let Some(bin) = tex_bin() else {
        eprintln!("skipped: no TeX Live");
        return;
    };
    let host = start_host("badindex", &[]);
    let d = scratch("badindex");
    let bad = r"bad@\input nofile ";
    let doc = format!(
        "\\documentclass{{article}}\n\\usepackage{{makeidx}}\\makeindex\n\\begin{{document}}\n\
         One\\index{{alpha}}.\\newpage Two\\index{{{bad}}}.\n\\printindex\n\
         \\section{{Last}}\\label{{last}}\n\\end{{document}}\n"
    );
    std::fs::write(d.join("main.tex"), &doc).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let out = |f: &str| std::fs::read_to_string(d.join("out").join(f)).unwrap_or_default();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    assert!(out("main.aux").contains("\\newlabel{last}"), "{cy:?}");
    assert!(!d.join("out/main.ind").exists());
    let skips = cy.events("skip");
    let why = skips.last().unwrap().str_field("reason").unwrap();
    assert_eq!(why, "left out: LaTeX stopped in main.ind, which it made");

    // a build in one request makes the same PDF, and says so too
    let e = scratch("badindex-export");
    std::fs::write(e.join("main.tex"), &doc).unwrap();
    let (done, cy) = settled_export(&mut c, req(3, &e, "auto"));
    assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    assert!(cy
        .events("skip")
        .iter()
        .any(|t| t.str_field("reason") == Some(why)));
    let settled = std::fs::read(e.join("out/main.pdf")).unwrap();
    assert!(no_id(&settled) == no_id(&two_step_pdf(&mut c, &e)));
    let _ = std::fs::remove_dir_all(&e);

    // the bad index of an earlier session, and the entry corrected
    std::fs::copy(d.join("out/main.idx"), d.join("out/by-hand.idx")).unwrap();
    let by_hand = || {
        let ok = Command::new(bin.join("makeindex"))
            .args(["-q", "by-hand.idx"])
            .current_dir(d.join("out"))
            .status();
        assert!(ok.unwrap().success());
        out("by-hand.ind")
    };
    std::fs::write(d.join("out/main.ind"), by_hand()).unwrap();
    let mut r = req(950, &d, "auto");
    r.edits = vec![Edit {
        path: "main.tex".into(),
        offset: doc.find(bad).unwrap() as u64,
        delete: bad.len() as u64,
        insert: "good".into(),
    }];
    let cy = cycle(&mut c, &r);
    std::fs::copy(d.join("out/main.idx"), d.join("out/by-hand.idx")).unwrap();
    assert!(out("main.ind").contains("\\item good, 2"), "{cy:?}");
    assert_eq!(out("main.ind"), by_hand());
    assert!(out("main.aux").contains("\\newlabel{last}"), "{cy:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// The glossaries package, as latexmk's `glossaries_latexmkrc` makes it:
/// TeX Live's makeglossaries makes every glossary (here the main one and
/// the acronyms) in one run, then a compile prints them.
#[test]
fn makeglossaries_makes_every_glossary() {
    if !tex_bin().is_some_and(|b| b.join("makeglossaries").is_file()) {
        eprintln!("skipped: no TeX Live with makeglossaries");
        return;
    }
    let host = start_host("gls", &[]);
    let d = scratch("gls");
    std::fs::write(
        d.join("main.tex"),
        r"\documentclass{article}
\usepackage[acronym]{glossaries}
\makeglossaries
\newglossaryentry{tex}{name=TeX,description={a typesetting program}}
\newacronym{pdf}{PDF}{Portable Document Format}
\begin{document}
\Gls{tex} writes a \gls{pdf}.
\printglossaries
\end{document}
",
    )
    .unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    let runs = cy.events("run");
    assert_eq!(runs.len(), 1, "{cy:?}");
    assert_eq!(runs[0].str_field("tool"), Some("makeglossaries"));
    let dones = cy.events("done");
    assert_eq!(dones[0].str_field("status"), Some("ok"), "{cy:?}");
    assert_eq!(
        dones[0].get("changed").and_then(Json::as_bool),
        Some(true),
        "{cy:?}"
    );
    let gls = String::from_utf8(std::fs::read(d.join("out/main.gls")).unwrap()).unwrap();
    assert!(gls.contains("\\glossentry{tex}"), "{gls}");
    let acr = String::from_utf8(std::fs::read(d.join("out/main.acr")).unwrap()).unwrap();
    assert!(acr.contains("\\glossentry{pdf}"), "{acr}");
    assert!(d.join("out/main.glg").is_file() && d.join("out/main.alg").is_file());
    assert_eq!(cy.dones.last().unwrap().str_field("cause"), Some("tools"));
    // an unchanged compile runs nothing
    let cy = cycle(&mut c, &req(2, &d, "auto"));
    assert!(cy.events("run").is_empty(), "{cy:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// makeglossaries pastes what it reads of the `.aux` into a shell command,
/// so a document could run any command through it (options written with
/// `\@gls@extramakeindexopts`, a style's name). The host refuses such a
/// document, saying why, and hands makeglossaries a rebuilt `.aux`.
#[test]
fn a_glossary_cannot_run_a_command() {
    if !tex_bin().is_some_and(|b| b.join("makeglossaries").is_file()) {
        eprintln!("skipped: no TeX Live with makeglossaries");
        return;
    }
    let host = start_host("glssh", &[]);
    let d = scratch("glssh");
    let mark = d.join("ran");
    let doc = |line: &str| {
        format!(
            r"\documentclass{{article}}
\usepackage{{glossaries}}
\makeglossaries
\newglossaryentry{{tex}}{{name=TeX,description={{typesetting}}}}
\begin{{document}}
\makeatletter\immediate\write\@auxout{{{line}}}\makeatother
\gls{{tex}}.
\printglossaries
\end{{document}}
"
        )
    };
    let hostile = format!(
        r"\string\@gls@extramakeindexopts{{; touch {} ;}}",
        mark.display()
    );
    std::fs::write(d.join("main.tex"), doc(&hostile)).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    assert!(cy.events("run").is_empty(), "{cy:?}");
    let skips = cy.events("skip");
    assert_eq!(skips.len(), 1, "{cy:?}");
    assert_eq!(skips[0].str_field("tool"), Some("makeglossaries"));
    assert!(!mark.exists());
    // the same where only makeglossaries would see the line (not at its
    // start): it runs, on an .aux without it
    let hidden = format!("x{hostile}");
    std::fs::write(d.join("main.tex"), doc(&hidden)).unwrap();
    let cy = cycle(&mut c, &req(2, &d, "auto"));
    assert_eq!(cy.events("run").len(), 1, "{cy:?}");
    assert_eq!(
        cy.events("done")[0].str_field("status"),
        Some("ok"),
        "{cy:?}"
    );
    assert!(d.join("out/main.gls").is_file());
    assert!(!mark.exists());
    let _ = std::fs::remove_dir_all(&d);
}

/// glossaries' `numbers` glossary is `main.nlo` -> `main.nls`, nomencl's
/// names: makeglossaries makes it, and no makeindex with nomencl.ist runs
/// on it (it would write an empty `main.nls`, and the two rules would take
/// turns until the round limit, #2640's review).
#[test]
fn a_glossaries_numbers_glossary_is_not_nomencls() {
    if !tex_bin().is_some_and(|b| b.join("makeglossaries").is_file()) {
        eprintln!("skipped: no TeX Live with makeglossaries");
        return;
    }
    let host = start_host("glsnum", &[]);
    let d = scratch("glsnum");
    std::fs::write(
        d.join("main.tex"),
        r"\documentclass{article}
\usepackage[numbers]{glossaries}
\makeglossaries
\newglossaryentry{tex}{name=TeX,description={typesetting}}
\newglossaryentry{one}{type=numbers,name=1,description={unity}}
\begin{document}
\gls{tex} and \gls{one}.
\printglossaries
\end{document}
",
    )
    .unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    let runs = cy.events("run");
    assert_eq!(runs.len(), 1, "{cy:?}");
    assert_eq!(runs[0].str_field("tool"), Some("makeglossaries"));
    let nls = String::from_utf8(std::fs::read(d.join("out/main.nls")).unwrap()).unwrap();
    assert!(nls.contains("\\glossentry{one}"), "{nls}");
    // an unchanged compile runs nothing
    let cy = cycle(&mut c, &req(2, &d, "auto"));
    assert!(cy.events("run").is_empty(), "{cy:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// A project's own `nomencl.ist` (nomencl's manual, §5.2) is the one
/// makeindex uses, as latexmk runs it in the document's directory; kpathsea
/// finds it as `./nomencl.ist`, relative to the host's directory, not the
/// scratch directory makeindex runs in (#2640's review).
#[test]
fn a_projects_own_nomencl_ist_is_used() {
    let Some(bin) = tex_bin() else {
        eprintln!("skipped: no TeX Live");
        return;
    };
    let host = start_host("nomist", &[]);
    let d = scratch("nomist");
    let ist = std::process::Command::new(bin.join("kpsewhich"))
        .arg("nomencl.ist")
        .output()
        .unwrap();
    let ist = String::from_utf8(ist.stdout).unwrap();
    let mut style = std::fs::read_to_string(ist.trim()).unwrap();
    style.push_str("\npreamble \"\\\\begin{thenomenclature}%local style\\n\"\n");
    std::fs::write(d.join("nomencl.ist"), style).unwrap();
    std::fs::write(
        d.join("main.tex"),
        r"\documentclass{article}
\usepackage{nomencl}
\makenomenclature
\begin{document}
Speed $v$\nomenclature{$v$}{speed}.
\printnomenclature
\end{document}
",
    )
    .unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    let dones = cy.events("done");
    assert_eq!(dones[0].str_field("status"), Some("ok"), "{cy:?}");
    let nls = String::from_utf8(std::fs::read(d.join("out/main.nls")).unwrap()).unwrap();
    assert!(nls.contains("%local style"), "{nls}");
    let _ = std::fs::remove_dir_all(&d);
}

/// pythontex runs the document's Python code: the host never runs it, and
/// says so once (`TOOL` `skip`), with external tools on or off.
#[test]
fn pythontex_is_refused_and_said_once() {
    if tex_bin().is_none() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let host = start_host("pytx", &[]);
    let d = scratch("pytx");
    std::fs::write(
        d.join("main.tex"),
        r"\documentclass{article}
\usepackage{pythontex}
\begin{document}
Two and two make \py{2+2}.
\end{document}
",
    )
    .unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    assert!(cy.events("run").is_empty(), "{cy:?}");
    let skips = cy.events("skip");
    assert_eq!(skips.len(), 1, "{cy:?}");
    assert_eq!(skips[0].str_field("tool"), Some("pythontex"));
    assert_eq!(skips[0].str_field("file"), Some("main.pytxcode"));
    assert!(skips[0]
        .str_field("reason")
        .is_some_and(|r| r.contains("does not run pythontex")));
    let cy = cycle(&mut c, &req(2, &d, "auto"));
    assert!(cy.events("skip").is_empty(), "{cy:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// A document whose `.aux` names `bib` as its database and that looks for
/// its `.bbl` (which makes the `.aux` a bibtex rule's), made without a
/// class (so a confined compile reads nothing from the TeX tree).
#[cfg(unix)]
fn aux_only_doc(bib: &str) -> String {
    format!(
        "\\makeatletter\\openin2=\\jobname.bbl \\closein2\n\
         \\immediate\\openout1=\\jobname.aux\n\
         \\immediate\\write1{{\\string\\citation{{knuth84}}}}\n\
         \\immediate\\write1{{\\string\\bibstyle{{plain}}}}\n\
         \\immediate\\write1{{\\string\\bibdata{{{bib}}}}}\n\
         \\immediate\\closeout1 \\@@end\n"
    )
}

/// A confined host (`FLASHTEX_CONFINE_READS`, a Live Share session or an
/// untrusted project) neither reads nor hashes nor gives bibtex a `.bib`
/// file outside the allowed roots (#2057): an absolute `\bibdata` outside
/// is missing, as one that does not exist is. Unconfined, the same
/// document runs bibtex. (Unix: the path is written into TeX as it is.)
#[cfg(unix)]
#[test]
fn a_confined_host_does_not_read_an_outside_bib_file() {
    if tex_bin().is_none() {
        eprintln!("skipped: no TeX Live with bibtex");
        return;
    }
    let d = scratch("confined-bib");
    let outside = d.join("outside");
    let proj = d.join("proj");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("refs.bib"), BIB).unwrap();
    let bib = outside.join("refs");
    let bib = bib.to_str().unwrap();
    let refused = d.join("refused");
    for confine in [false, true] {
        let _ = std::fs::remove_dir_all(&proj);
        std::fs::create_dir_all(proj.join("out")).unwrap();
        std::fs::write(proj.join("main.tex"), aux_only_doc(bib)).unwrap();
        let env: Vec<(&str, &str)> = if confine {
            vec![
                ("FLASHTEX_CONFINE_READS", "1"),
                ("FLASHTEX_CONFINE_ROOTS", proj.to_str().unwrap()),
                ("FLASHTEX_CONFINE_REFUSED", refused.to_str().unwrap()),
            ]
        } else {
            vec![]
        };
        let host = start_host_env("confined-bib", &[], &env);
        let mut c = Client::connect(&host.1).unwrap();
        let cy = cycle(&mut c, &req(1, &proj, "auto"));
        if confine {
            assert!(cy.events("run").is_empty(), "{cy:?}");
            assert!(
                cy.events("skip").iter().any(|s| s
                    .str_field("reason")
                    .is_some_and(|r| r.contains("not found") && r.contains(bib))),
                "{cy:?}"
            );
            let lines = std::fs::read_to_string(&refused).unwrap_or_default();
            assert!(
                lines.lines().any(|l| l == bib),
                "the refusal is noted: {lines:?}"
            );
        } else {
            let runs = cy.events("run");
            assert_eq!(runs.len(), 1, "{cy:?}");
            assert_eq!(runs[0].str_field("tool"), Some("bibtex"));
        }
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// A project `.bib` that is a symbolic link to a file outside the allowed
/// roots is outside too (#2163's review): a confined host follows the link
/// (`system::tool_input_ok` canonicalizes) and neither reads nor hashes
/// nor gives bibtex the file, as for an absolute `\bibdata` outside, and
/// notes the refusal with the file's real place. The name rule passes
/// (`refs`, in the project), so only the path rule can refuse it.
/// Unconfined, the same document runs bibtex. (Unix: symbolic links.)
#[cfg(unix)]
#[test]
fn a_confined_host_does_not_follow_a_project_bib_link_outside() {
    if tex_bin().is_none() {
        eprintln!("skipped: no TeX Live with bibtex");
        return;
    }
    let d = scratch("confined-bib-link");
    let outside = d.join("outside");
    let proj = d.join("proj");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("refs.bib"), BIB).unwrap();
    let real = std::fs::canonicalize(outside.join("refs.bib")).unwrap();
    let refused = d.join("refused");
    for confine in [false, true] {
        let _ = std::fs::remove_dir_all(&proj);
        std::fs::create_dir_all(proj.join("out")).unwrap();
        std::os::unix::fs::symlink(&real, proj.join("refs.bib")).unwrap();
        std::fs::write(proj.join("main.tex"), aux_only_doc("refs")).unwrap();
        let env: Vec<(&str, &str)> = if confine {
            vec![
                ("FLASHTEX_CONFINE_READS", "1"),
                ("FLASHTEX_CONFINE_ROOTS", proj.to_str().unwrap()),
                ("FLASHTEX_CONFINE_REFUSED", refused.to_str().unwrap()),
            ]
        } else {
            vec![]
        };
        let host = start_host_env("confined-bib-link", &[], &env);
        let mut c = Client::connect(&host.1).unwrap();
        let cy = cycle(&mut c, &req(1, &proj, "auto"));
        if confine {
            assert!(cy.events("run").is_empty(), "{cy:?}");
            assert!(
                cy.events("skip").iter().any(|s| s
                    .str_field("reason")
                    .is_some_and(|r| r.contains("not found") && r.contains("refs"))),
                "{cy:?}"
            );
            let lines = std::fs::read_to_string(&refused).unwrap_or_default();
            let want = format!("refs\t{}", real.display());
            assert!(
                lines.lines().any(|l| l == want),
                "the refusal is noted with the real place: {lines:?}"
            );
        } else {
            let runs = cy.events("run");
            assert_eq!(runs.len(), 1, "{cy:?}");
            assert_eq!(runs[0].str_field("tool"), Some("bibtex"));
        }
    }
    let _ = std::fs::remove_dir_all(&d);
}

/// `makeglossaries main` as latexmk's `glossaries_latexmkrc` runs it, in a
/// directory of its own holding a copy of `names` from the output
/// directory: the files in `made`, as TeX Live's makeglossaries makes them.
fn makeglossaries_by_hand(bin: &Path, out: &Path, names: &[&str], made: &[&str]) -> Vec<Vec<u8>> {
    let d = common::fresh_dir("flashtex-tools-glshand");
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    for n in names {
        if out.join(n).is_file() {
            std::fs::copy(out.join(n), d.join(n)).unwrap();
        }
    }
    let st = Command::new(bin.join("makeglossaries"))
        .arg("main")
        .current_dir(&d)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .unwrap();
    assert!(st.success(), "makeglossaries by hand: {st}");
    let v = made
        .iter()
        .map(|m| std::fs::read(d.join(m)).unwrap_or_else(|e| panic!("{m}: {e}")))
        .collect();
    let _ = std::fs::remove_dir_all(&d);
    v
}

const GLS_DOC: &str = r"\documentclass{article}
\usepackage[acronym]{glossaries}
\newglossary[nlg]{notation}{not}{ntn}{Notation}
\newglossary[slg]{symbols}{sym}{sbl}{Symbols}
\makeglossaries
\newglossaryentry{tex}{name=TeX,description={a typesetting program}}
\newglossaryentry{latex}{name=LaTeX,description={a macro package}}
\newglossaryentry{pi}{type=notation,name={$\pi$},sort=pi,description={a circle's ratio}}
\newacronym{pdf}{PDF}{Portable Document Format}
\newacronym{gpu}{GPU}{Graphics Processing Unit}
\begin{document}
\Gls{tex} writes a \gls{pdf}; \gls[format=textbf]{tex} and \gls{latex} too, and \gls{pi}.
\newpage
Again \gls{tex} and \glspl{gpu}.
\printglossaries
\end{document}
";

/// What [`GLS_DOC`]'s glossaries read and make.
const GLS_FILES: [&str; 6] = [
    "main.aux", "main.ist", "main.glo", "main.acn", "main.ntn", "main.sbl",
];
const GLS_MADE: [&str; 8] = [
    "main.gls", "main.acr", "main.not", "main.sym", "main.glg", "main.alg", "main.nlg", "main.slg",
];

/// makeglossaries' work is the host's own (#2704): makeindex, in-process,
/// once per glossary the `.aux` declares (here the main one, the acronyms,
/// a `notation` glossary and an empty `symbols` one), with the style the
/// package wrote, as TeX Live's makeglossaries 4.53 runs it, its repair of
/// clashing formats included, so no Perl and no TeX Live program is needed
/// (the host runs with TeX Live's directory alone on `PATH`, where its
/// makeglossaries cannot find Perl). Every glossary and transcript is
/// byte-identical to what makeglossaries makes from the final run's files.
/// A keystroke in an entry's description or in the text runs nothing; a new
/// use of an entry runs it again; an undefined entry and removing
/// `\makeglossaries` run nothing and settle.
#[test]
fn glossaries_are_made_in_process_as_makeglossaries_makes_them() {
    let Some(bin) = tex_bin().filter(|b| b.join("makeglossaries").is_file()) else {
        eprintln!("skipped: no TeX Live with makeglossaries");
        return;
    };
    let path = bin.display().to_string();
    let host = start_host_env("glsip", &[], &[("PATH", &path)]);
    let d = scratch("glsip");
    let out = d.join("out");
    let mut text = GLS_DOC.to_string();
    std::fs::write(d.join("main.tex"), &text).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    assert_eq!(
        c.hello
            .get("texmf")
            .and_then(|t| t.get("tools"))
            .and_then(|t| t.str_field("makeglossaries")),
        Some("built-in"),
        "{:?}",
        c.hello
    );
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    let runs = cy.events("run");
    assert_eq!(runs.len(), 1, "{cy:?}");
    assert_eq!(runs[0].str_field("tool"), Some("makeglossaries"));
    let dones = cy.events("done");
    assert_eq!(dones[0].str_field("status"), Some("ok"), "{cy:?}");
    assert_eq!(dones[0].get("changed").and_then(Json::as_bool), Some(true));
    assert_eq!(cy.dones.last().unwrap().str_field("cause"), Some("tools"));
    let same_as_by_hand = |what: &str| {
        let want = makeglossaries_by_hand(&bin, &out, &GLS_FILES, &GLS_MADE);
        for (m, w) in GLS_MADE.iter().zip(want) {
            let have = std::fs::read(out.join(m)).unwrap_or_default();
            assert_eq!(
                String::from_utf8_lossy(&have),
                String::from_utf8_lossy(&w),
                "{what}: {m}"
            );
        }
    };
    same_as_by_hand("first compile");
    let gls = String::from_utf8(std::fs::read(out.join("main.gls")).unwrap()).unwrap();
    // the clash of \gls and \gls[format=textbf] on page 1, repaired
    assert!(gls.contains("\\textbf{1}"), "{gls}");
    assert!(
        std::fs::read(out.join("main.not")).is_ok_and(|n| n.windows(9).any(|w| w == b"glossentr"))
    );
    assert_eq!(std::fs::read(out.join("main.sym")).unwrap(), b"\\null\n");
    let mut id = 1;
    let mut edit = |c: &mut Client, text: &mut String, at: &str, delete: usize, insert: &str| {
        id += 1;
        let e = Edit {
            path: "main.tex".into(),
            offset: text.find(at).unwrap_or_else(|| panic!("{at}")) as u64,
            delete: delete as u64,
            insert: insert.into(),
        };
        apply(text, &e);
        let mut r = req(id, &d, "auto");
        r.edits = vec![e];
        cycle(c, &r)
    };
    // a keystroke in an entry's description, and one in the text: the
    // glossaries' input does not change, nothing runs
    for (at, insert) in [("typesetting program", "fine "), ("Again", "And ")] {
        let cy = edit(&mut c, &mut text, at, 0, insert);
        assert!(cy.events("run").is_empty(), "{insert:?}: {cy:?}");
        assert!(cy.events("skip").is_empty(), "{insert:?}: {cy:?}");
    }
    // a new use of an entry: the main glossary's input changed
    let cy = edit(
        &mut c,
        &mut text,
        "\\printglossaries",
        0,
        "Here \\gls{latex}.\n",
    );
    assert_eq!(cy.events("run").len(), 1, "{cy:?}");
    same_as_by_hand("a new use");
    // an undefined entry (an error in the document): nothing to run
    let cy = edit(&mut c, &mut text, "\\printglossaries", 0, "\\gls{nosuch}\n");
    assert!(cy.events("run").is_empty(), "{cy:?}");
    let cy = edit(&mut c, &mut text, "\\gls{nosuch}\n", 13, "");
    assert!(cy.events("run").is_empty(), "{cy:?}");
    same_as_by_hand("undefined entry removed");
    // without \makeglossaries no glossary is written: nothing runs
    let cy = edit(&mut c, &mut text, "\\makeglossaries\n", 16, "");
    assert!(cy.events("run").is_empty(), "{cy:?}");
    assert!(cy.events("skip").is_empty(), "{cy:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// `order=letter` (`\@glsorder{letter}` in the `.aux`): makeglossaries
/// passes makeindex `-l`.
#[test]
fn glossaries_in_letter_order_pass_makeindex_l() {
    let Some(bin) = tex_bin().filter(|b| b.join("makeglossaries").is_file()) else {
        eprintln!("skipped: no TeX Live with makeglossaries");
        return;
    };
    let path = bin.display().to_string();
    let host = start_host_env("glsl", &[], &[("PATH", &path)]);
    let d = scratch("glsl");
    std::fs::write(
        d.join("main.tex"),
        r"\documentclass{article}
\usepackage[order=letter]{glossaries}
\makeglossaries
\newglossaryentry{sea lion}{name={sea lion},description={an animal}}
\newglossaryentry{seal}{name={seal},description={another}}
\begin{document}
\gls{sea lion}, \gls{seal}.
\printglossaries
\end{document}
",
    )
    .unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    assert_eq!(cy.events("run").len(), 1, "{cy:?}");
    assert_eq!(
        cy.events("done")[0].str_field("status"),
        Some("ok"),
        "{cy:?}"
    );
    let out = d.join("out");
    let want = makeglossaries_by_hand(
        &bin,
        &out,
        &["main.aux", "main.ist", "main.glo"],
        &["main.gls", "main.glg"],
    );
    let gls = std::fs::read(out.join("main.gls")).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&gls),
        String::from_utf8_lossy(&want[0])
    );
    assert_eq!(std::fs::read(out.join("main.glg")).unwrap(), want[1]);
    // letter order: "seal" before "sea lion"
    let s = String::from_utf8_lossy(&gls);
    assert!(
        s.find("{seal}").unwrap() < s.find("{sea lion}").unwrap(),
        "{s}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// A document that writes what the glossaries package writes for one entry
/// used on page 1 (its `.aux` declarations, a style `main.<style>` and
/// `main.glo`) and reads `main.gls` back. It needs no package, so it runs
/// where the TeX Live has no glossaries (CI's image).
fn gls_doc_by_hand(style: &str) -> String {
    r#"\documentclass{article}
\makeatletter
\providecommand\@newglossary[4]{}
\providecommand\@istfilename[1]{}
\providecommand\@glsorder[1]{}
\begin{document}
\immediate\write\@auxout{\string\@newglossary{main}{glg}{gls}{glo}}
\immediate\write\@auxout{\string\@istfilename{\jobname.STYLE}}
\immediate\write\@auxout{\string\@glsorder{word}}
\makeatother
\newwrite\gls
\immediate\openout\gls=\jobname.STYLE
\immediate\write\gls{keyword "\string\\glossaryentry"}
\immediate\closeout\gls
\immediate\openout\gls=\jobname.glo
\immediate\write\gls{\string\glossaryentry{TeX}{1}}
\immediate\closeout\gls
TeX.
\InputIfFileExists{\jobname.gls}{}{No glossary yet.}
\end{document}
"#
    .replace("STYLE", style)
}

/// makeglossaries' work done in-process on a document that needs no
/// glossaries package ([`gls_doc_by_hand`]), with nothing on `PATH` but
/// TeX Live's own directory: one run, the glossary made and typeset, then
/// nothing more to run.
#[test]
fn a_glossary_is_made_without_the_package_installed() {
    let Some(bin) = tex_bin() else {
        eprintln!("skipped: no TeX Live");
        return;
    };
    let path = bin.display().to_string();
    let host = start_host_env("glshand", &[], &[("PATH", &path)]);
    let d = scratch("glshand");
    std::fs::write(d.join("main.tex"), gls_doc_by_hand("ist")).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    let runs = cy.events("run");
    assert_eq!(runs.len(), 1, "{cy:?}");
    assert_eq!(runs[0].str_field("tool"), Some("makeglossaries"));
    let dones = cy.events("done");
    assert_eq!(dones[0].str_field("status"), Some("ok"), "{cy:?}");
    assert_eq!(cy.dones.last().unwrap().str_field("cause"), Some("tools"));
    assert_eq!(cy.dones.last().unwrap().str_field("status"), Some("ok"));
    let gls = std::fs::read_to_string(d.join("out/main.gls")).unwrap();
    assert!(gls.contains("\\item TeX, 1"), "{gls}");
    let log = std::fs::read_to_string(d.join("out/main.log")).unwrap();
    assert!(log.contains("main.gls"), "the glossary is read: {log}");
    let cy = cycle(&mut c, &req(2, &d, "auto"));
    assert!(cy.events("run").is_empty(), "{cy:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// glossaries' `xindy` option and glossaries-extra's `record` option
/// (bib2gls) need programs FlashTeX does not run: the host says so once
/// (`TOOL` `skip`), so a missing glossary is not silent.
#[test]
fn xindy_and_bib2gls_glossaries_are_said_not_made() {
    if tex_bin().is_none() {
        eprintln!("skipped: no TeX Live");
        return;
    }
    let host = start_host("glsx", &[]);
    let d = scratch("glsx");
    std::fs::write(d.join("main.tex"), gls_doc_by_hand("xdy")).unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "auto"));
    assert!(cy.events("run").is_empty(), "{cy:?}");
    let skips = cy.events("skip");
    assert_eq!(skips.len(), 1, "{cy:?}");
    assert_eq!(skips[0].str_field("tool"), Some("makeglossaries"));
    assert!(skips[0]
        .str_field("reason")
        .is_some_and(|r| r.contains("xindy")));
    let cy = cycle(&mut c, &req(2, &d, "auto"));
    assert!(cy.events("skip").is_empty(), "{cy:?}");
    // what glossaries-extra's `record` option writes and reads
    std::fs::write(
        d.join("main.tex"),
        r"\documentclass{article}
\begin{document}
\makeatletter
\immediate\write\@auxout{\string\glsxtr@resource{src={terms}}{\jobname}}
\IfFileExists{\jobname.glstex}{\input{\jobname.glstex}}{No glossary yet.}
\makeatother
\end{document}
",
    )
    .unwrap();
    let cy = cycle(&mut c, &req(3, &d, "auto"));
    assert!(cy.events("run").is_empty(), "{cy:?}");
    let skips = cy.events("skip");
    assert_eq!(skips.len(), 1, "{cy:?}");
    assert_eq!(skips[0].str_field("tool"), Some("bib2gls"));
    assert!(skips[0]
        .str_field("reason")
        .is_some_and(|r| r.contains("bib2gls")));
    let _ = std::fs::remove_dir_all(&d);
}

/// A document with glossaries of its own names only (`nomain`, a
/// `\newglossary`): latexmk's rule, which knows `.glo` and `.acn`, would
/// not run makeglossaries; the host does, as the `.aux` declares the
/// glossary, and what it makes is what makeglossaries makes. With external
/// tools off it says what it would have run.
#[test]
fn a_glossary_of_its_own_name_is_made() {
    let Some(bin) = tex_bin().filter(|b| b.join("makeglossaries").is_file()) else {
        eprintln!("skipped: no TeX Live with makeglossaries");
        return;
    };
    let host = start_host("glsown", &[]);
    let d = scratch("glsown");
    std::fs::write(
        d.join("main.tex"),
        r"\documentclass{article}
\usepackage[nomain]{glossaries}
\newglossary[nlg]{notation}{not}{ntn}{Notation}
\makeglossaries
\newglossaryentry{pi}{type=notation,name={$\pi$},sort=pi,description={a ratio}}
\newglossaryentry{e}{type=notation,name={$e$},sort=e,description={a base}}
\begin{document}
\gls{pi} and \gls{e}.
\printglossaries
\end{document}
",
    )
    .unwrap();
    let mut c = Client::connect(&host.1).unwrap();
    let cy = cycle(&mut c, &req(1, &d, "off"));
    assert!(cy.events("run").is_empty(), "{cy:?}");
    let skips = cy.events("skip");
    assert_eq!(skips.len(), 1, "{cy:?}");
    assert_eq!(skips[0].str_field("tool"), Some("makeglossaries"));
    assert!(skips[0]
        .str_field("reason")
        .is_some_and(|r| r.contains("external tools are off")));
    assert!(!d.join("out/main.not").exists());
    let cy = cycle(&mut c, &req(2, &d, "auto"));
    assert_eq!(cy.events("run").len(), 1, "{cy:?}");
    assert_eq!(
        cy.events("done")[0].str_field("status"),
        Some("ok"),
        "{cy:?}"
    );
    let out = d.join("out");
    let want = makeglossaries_by_hand(
        &bin,
        &out,
        &["main.aux", "main.ist", "main.ntn"],
        &["main.not", "main.nlg"],
    );
    assert_eq!(std::fs::read(out.join("main.not")).unwrap(), want[0]);
    assert_eq!(std::fs::read(out.join("main.nlg")).unwrap(), want[1]);
    let cy = cycle(&mut c, &req(3, &d, "auto"));
    assert!(cy.events("run").is_empty(), "{cy:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// A settled export (spec §6.3, `settle`): everything up to its `DONE`.
fn settled_export(c: &mut Client, mut r: CompileRequest) -> (Json, Cycle) {
    (r.export, r.settle) = (true, true);
    c.compile(&r).unwrap();
    let mut cy = Cycle::default();
    loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            Event::Done(d) => return (d, cy),
            Event::Diagnostic(d) => cy.diagnostics.push(d),
            Event::Diag(d) => cy.diags.push(d),
            Event::Tool(t) => cy.tools.push(t),
            Event::Error(e) => panic!("host error: {e}"),
            _ => {}
        }
    }
}

/// The PDF of `root/out` by the way a settled export replaces: the resident
/// compile to its `settled`, then an export.
fn two_step_pdf(c: &mut Client, root: &Path) -> Vec<u8> {
    cycle(c, &req(900, root, "auto"));
    let mut r = req(901, root, "off");
    (r.export, r.external_tools) = (true, None);
    c.compile(&r).unwrap();
    loop {
        if let Event::Done(d) = c.next_event().unwrap().unwrap() {
            assert_eq!(d.str_field("status"), Some("ok"), "{d:?}");
            return std::fs::read(d.str_field("pdf").unwrap()).unwrap();
        }
    }
}

/// A PDF without its `/ID`, which hashes the path it was written to (an
/// export's is a directory of its own).
fn no_id(pdf: &[u8]) -> Vec<u8> {
    let at = pdf.windows(4).rposition(|w| w == b"/ID ").expect("an /ID");
    let end = at + pdf[at..].iter().position(|&b| b == b']').unwrap();
    [&pdf[..at], &pdf[end..]].concat()
}

const REFS_DOC: &str = r"\documentclass{article}
\begin{document}
\tableofcontents
\section{One}
See \ref{end} on page \pageref{end}, and \cite{knuth84}.
\newpage
\section{Two}\label{end}
\bibliographystyle{plain}
\bibliography{refs}
\end{document}
";

/// The passes and bibtex of a build in one request: the PDF is byte for
/// byte the two-step way's, and only what the last pass said is told.
#[test]
fn a_settled_export_is_the_two_step_build() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host("settle", &[]);
    let mut c =
        Client::connect_accepting(&host.1, &[flashtex_display_list::diag::CAPABILITY]).unwrap();
    let d = scratch("settle");
    let write = || {
        std::fs::write(d.join("main.tex"), REFS_DOC).unwrap();
        std::fs::write(d.join("refs.bib"), BIB).unwrap();
    };
    write();
    let (done, cy) = settled_export(&mut c, req(1, &d, "auto"));
    assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    // The first pass, bibtex, the one that reads its .bbl, and the one that
    // reads the .aux that one wrote.
    assert_eq!(done.int_field("passes"), Some(3), "{done:?} {cy:?}");
    assert_eq!(cy.events("run").len(), 1, "{cy:?}");
    assert_eq!(done.int_field("pages"), Some(2));
    // (the first pass's undefined references are not the document's)
    assert!(cy.diags.is_empty(), "{cy:?}");
    let settled = std::fs::read(d.join("out/main.pdf")).unwrap();

    // Again: nothing changed, one pass, no tool.
    let (done, cy) = settled_export(&mut c, req(2, &d, "auto"));
    assert_eq!(done.int_field("passes"), Some(1), "{cy:?}");
    assert!(cy.events("run").is_empty(), "{cy:?}");
    assert!(std::fs::read(d.join("out/main.pdf")).unwrap() == settled);

    std::fs::remove_dir_all(&d).unwrap();
    std::fs::create_dir_all(d.join("out")).unwrap();
    write();
    let two = two_step_pdf(&mut c, &d);
    assert!(no_id(&two) == no_id(&settled), "the PDFs differ");
    let _ = std::fs::remove_dir_all(&d);
}

/// An `.aux` that no pass leaves alone ends the build all the same, with a
/// PDF; errors do not stop the passes, and a missing `.bib` is said.
#[test]
fn a_settled_export_ends_and_tells_what_is_wrong() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host("settle-ends", &[]);
    let d = scratch("settle-ends");
    let mut c =
        Client::connect_accepting(&host.1, &[flashtex_display_list::diag::CAPABILITY]).unwrap();
    // The page of `x` is what the last pass did not say.
    std::fs::write(
        d.join("main.tex"),
        r"\documentclass{article}\begin{document}\makeatletter
\@ifundefined{r@x}{\count@=1\relax}{\count@=\expandafter\expandafter\expandafter\@secondoftwo\csname r@x\endcsname\relax}%
\number\count@
\advance\count@ 1 \ifnum\count@>2 \count@=1 \fi
\immediate\write\@auxout{\string\newlabel{x}{{}{\number\count@}}}
\end{document}
",
    )
    .unwrap();
    let (done, _) = settled_export(&mut c, req(1, &d, "auto"));
    assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    // (the third pass leaves the files the second read, so the fourth is the
    // last; without that it would take the limit of five and one more)
    assert_eq!(done.int_field("passes"), Some(4), "{done:?}");
    assert!(d.join("out/main.pdf").is_file());

    std::fs::write(
        d.join("main.tex"),
        r"\documentclass{article}\begin{document}
\nosuchcommand See \ref{b}.\section{B}\label{b}\cite{q}
\bibliographystyle{plain}\bibliography{absent}
\end{document}
",
    )
    .unwrap();
    let (done, cy) = settled_export(&mut c, req(2, &d, "auto"));
    assert_eq!(done.str_field("status"), Some("error"), "{done:?}");
    assert_eq!(done.int_field("exit_code"), Some(1));
    assert_eq!(done.int_field("diagnostics"), Some(cy.diags.len() as i64));
    let errors = cy.diags.iter().filter(|x| x.message.contains("Undefined"));
    assert_eq!(errors.count(), 1, "{cy:?}");
    assert!(cy.diags.iter().all(|x| x.id == 2), "{cy:?}");
    assert!(cy.events("skip")[0]
        .str_field("reason")
        .is_some_and(|s| s.contains("absent")));
    // `b` resolved: a later pass read the .aux of the one with the error.
    let log = std::fs::read_to_string(d.join("out/main.log")).unwrap();
    assert!(!log.contains("Reference `b'"), "{log}");
    let _ = std::fs::remove_dir_all(&d);
}

/// `pages`: the finished document's pages come once, as an export's, and
/// `places`: the boxes' diagnostics name their places as a compile's do.
/// The build is the same one.
#[test]
fn a_settled_export_sends_its_pages_and_its_boxes_places() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host("settle-pages", &[]);
    let mut c =
        Client::connect_accepting(&host.1, &[flashtex_display_list::diag::CAPABILITY]).unwrap();
    let caps = c.hello.get("capabilities").and_then(Json::as_array);
    assert!(caps.is_some_and(|c| c.iter().any(|c| c.as_str() == Some("settled-pages"))));
    let d = scratch("settle-pages");
    let doc = r"\documentclass{article}
\begin{document}
\ref{x}. Some words before the one
Incomprehensibilities\mbox{\hskip 400pt wide} and after.\newpage
Two\label{x}.
\end{document}
";
    let fresh = || {
        let _ = std::fs::remove_dir_all(d.join("out"));
        std::fs::create_dir_all(d.join("out")).unwrap();
        std::fs::write(d.join("main.tex"), doc).unwrap();
    };
    // What an export of the same document sends, and what a compile says.
    fresh();
    let compiled = cycle(&mut c, &req(1, &d, "auto")).diags;
    assert!(compiled.iter().any(|x| x.code == "tex/overfull-hbox"));
    let read = |c: &mut Client, r: &CompileRequest| {
        let (mut pages, mut diags) = (vec![], vec![]);
        c.compile(r).unwrap();
        loop {
            match c.next_event().unwrap().expect("host closed the connection") {
                Event::Page(p) => pages.push((p.index, p.items.len(), p.hash)),
                Event::Diag(x) => diags.push(x),
                Event::Done(done) => return (done, pages, diags),
                Event::Error(e) => panic!("host error: {e}"),
                _ => {}
            }
        }
    };
    let mut r = req(2, &d, "off");
    (r.export, r.external_tools) = (true, None);
    let (_, exported, _) = read(&mut c, &r);
    assert_eq!(exported.len(), 2);

    let place = |x: &flashtex_display_list::diag::Diag| {
        let end = x.end.as_ref().map(|e| (e.line, e.col));
        (x.message.clone(), x.line, x.col, end)
    };
    for (id, pages) in [(3, true), (4, false)] {
        fresh();
        let mut r = req(id, &d, "auto");
        (r.export, r.settle) = (true, true);
        (r.pages, r.places) = (pages, !pages);
        let (done, got, diags) = read(&mut c, &r);
        assert_eq!(done.int_field("passes"), Some(2), "{done:?}");
        assert_eq!(got, if pages { exported.clone() } else { vec![] });
        let want: Vec<_> = compiled.iter().map(place).collect();
        assert_eq!(diags.iter().map(place).collect::<Vec<_>>(), want);
        assert!(diags.iter().all(|x| x.span.is_none()), "{diags:?}");
        // Settled already: the first pass is the last, and has them.
        r.id += 10;
        let (done, again, _) = read(&mut c, &r);
        assert_eq!(done.int_field("passes"), Some(1), "{done:?}");
        assert_eq!(again, got);
    }

    // One pass is enough for a document without an `.aux`, whose first pass
    // keeps nothing: another one follows.
    std::fs::write(
        d.join("main.tex"),
        "\\documentclass{article}\\nofiles\n\\begin{document}One.\\end{document}\n",
    )
    .unwrap();
    let _ = std::fs::remove_dir_all(d.join("out"));
    std::fs::create_dir_all(d.join("out")).unwrap();
    let mut r = req(20, &d, "auto");
    (r.export, r.settle, r.pages) = (true, true, true);
    let (done, got, _) = read(&mut c, &r);
    assert_eq!(
        (done.int_field("passes"), got.len()),
        (Some(2), 1),
        "{done:?}"
    );
    // (for the places only when there are boxes to place)
    let _ = std::fs::remove_dir_all(d.join("out"));
    std::fs::create_dir_all(d.join("out")).unwrap();
    (r.id, r.pages, r.places) = (21, false, true);
    let (done, ..) = read(&mut c, &r);
    assert_eq!(done.int_field("passes"), Some(1), "{done:?}");
    let _ = std::fs::remove_dir_all(&d);
}

/// `CANCEL` stops a settled export in whichever pass it is.
#[test]
fn a_settled_export_is_cancelled() {
    if tex_bin().is_none() {
        common::no_texlive();
        return;
    }
    let host = start_host("settle-cancel", &[]);
    let d = scratch("settle-cancel");
    // A run that does not end by itself.
    std::fs::write(
        d.join("main.tex"),
        r"\documentclass{article}\begin{document}\loop x\newpage\iftrue\repeat\end{document}",
    )
    .unwrap();
    let mut c =
        Client::connect_accepting(&host.1, &[flashtex_display_list::PROGRESS_CAPABILITY]).unwrap();
    let mut r = req(1, &d, "auto");
    (r.export, r.settle) = (true, true);
    c.compile(&r).unwrap();
    let mut cancelled = false;
    let done = loop {
        match c.next_event().unwrap().expect("host closed the connection") {
            // (a pass's own heartbeat, so it runs)
            Event::Other(flashtex_display_list::kind::PROGRESS, b) if !cancelled => {
                let p = Json::parse(std::str::from_utf8(&b).unwrap()).unwrap();
                if p.int_field("page").is_some_and(|n| n > 0) {
                    assert_eq!(p.int_field("pass"), Some(1));
                    c.cancel(1).unwrap();
                    cancelled = true;
                }
            }
            Event::Done(d) => break d,
            _ => {}
        }
    };
    assert!(cancelled, "{done:?}");
    assert_eq!(done.str_field("status"), Some("cancelled"), "{done:?}");
    // The connection goes on.
    std::fs::write(d.join("main.tex"), IDX_DOC).unwrap();
    let (done, _) = settled_export(&mut c, req(2, &d, "off"));
    assert_eq!(done.str_field("status"), Some("ok"), "{done:?}");
    let _ = std::fs::remove_dir_all(&d);
}
