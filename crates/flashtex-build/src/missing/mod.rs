//! `flashtex missing`: what a document loads that the TeX installation does
//! not have, and how to install it.
//!
//! ```text
//! flashtex missing [<main.tex>|<dir>] [--install] [--json] [-q]
//! ```
//!
//! TeX stops at the first file it cannot find, so on a small TeX Live
//! (BasicTeX, a Linux distribution's few packages) a paper tells what it
//! needs one file, one installation and one run at a time. This reads the
//! sources for what they load (`load`), asks the installation's `kpsewhich`
//! for all of it at once, and says which TeX Live packages have what is
//! missing (`table`) and what installs them here (`way`). If nothing the
//! sources name is missing, the document is typeset, for a package that a
//! package loads.
//!
//! The error of a missing file in `build`, `check`, `preview` and the
//! language server says the same of its one file ([`tip`]).
//!
//! Exit status: 0 nothing is missing, 1 something is, 2 trouble.

mod load;
mod table;
mod way;

use crate::{compile, is_error, progress, Keep, Opts, Progress, Session};
use flashtex_display_list::diag::Diag;
use flashtex_display_list::json::Json;
use std::path::Path;
use std::process::{Command, ExitCode};
use table::Package;
use way::Way;

pub const USAGE: &str = "flashtex missing [<main.tex>|<dir>] [--install] [--json] [--host PATH] [--mode classic|unicode] [-q]\n         (exit 0: nothing is missing, 1: something is, 2: trouble)";

/// A file that was not found, and the package that has it.
#[derive(Debug, PartialEq)]
struct Lack {
    file: String,
    package: Option<Package>,
}

impl Lack {
    fn of(file: &str) -> Lack {
        Lack {
            file: file.into(),
            package: table::owner(file),
        }
    }
}

pub fn run(args: &[String]) -> ExitCode {
    let install = args.iter().any(|a| a == "--install");
    let rest: Vec<String> = (args.iter().filter(|a| *a != "--install"))
        .cloned()
        .collect();
    let o = match Opts::parse(&rest) {
        Ok(o) if o.out.is_none() => o,
        Ok(_) => return trouble(&format!("missing writes no file\nusage: {USAGE}")),
        Err(e) => return trouble(&format!("{e}\nusage: {USAGE}")),
    };
    let p = Progress::new(progress::Mode::detect(o.progress, o.quiet));
    let r = look(&o, &p, install);
    p.end();
    match r {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => trouble(&e),
    }
}

fn trouble(e: &str) -> ExitCode {
    eprintln!("flashtex: {e}");
    ExitCode::from(2)
}

/// Whether nothing is missing (any more).
fn look(o: &Opts, p: &Progress, install: bool) -> Result<bool, String> {
    let mut before: Vec<Lack> = Vec::new();
    loop {
        // (a new host each time: one that runs does not see what was
        // installed)
        let mut s = Session::open(o, false, p)?;
        let way = Way::of(&s.client.hello);
        let lacks = lacks(&mut s, &way, p)?;
        p.end();
        // What was to be installed and is still not there would be for ever.
        let again = lacks.iter().any(|l| before.contains(l));
        let command = way.install(&lacks);
        let does = install && !again && command.is_some();
        report(o, &s.project.main, &lacks, &way, command.as_deref(), does);
        let Some(command) = command.filter(|_| does) else {
            if install && again {
                return Err("that was installed, and is still not found".into());
            }
            return Ok(lacks.is_empty());
        };
        drop(s);
        let mut run = Command::new(&command[0]);
        run.args(&command[1..]);
        if o.json {
            // (what it prints is not the answer)
            run.stdout(std::io::stderr());
        }
        let ended = run.status().map_err(|e| format!("{}: {e}", command[0]))?;
        if !ended.success() {
            return Err(format!("{} did not install it", command[0]));
        }
        before = lacks;
    }
}

fn lacks(s: &mut Session, way: &Way, p: &Progress) -> Result<Vec<Lack>, String> {
    if let Some(bin) = &way.bin {
        let loads = load::of(&s.project.root, &s.project.main);
        let gone = not_found(bin, s.mode.format, &s.project.root, &loads)?;
        if !gone.is_empty() {
            return Ok(gone);
        }
    }
    let r = s.request(true, false);
    let made = if s.settles() {
        s.typeset(r, p)?
    } else {
        compile(&mut s.client, &r, p, Keep::Nothing)?
    };
    if let Some(d) = made.diags.iter().find(|d| d.code == "engine/not-started") {
        return Err(d.message.clone());
    }
    let mut out: Vec<Lack> = Vec::new();
    for d in made.diags.iter().filter(|d| is_error(d)) {
        if let Some(lack) = file_of(d).map(|f| Lack::of(&f)) {
            if !out.contains(&lack) {
                out.push(lack);
            }
        }
    }
    Ok(out)
}

/// Which of these the installation does not have, for the program `prog`.
fn not_found(
    bin: &Path,
    prog: &str,
    root: &Path,
    loads: &[load::Load],
) -> Result<Vec<Lack>, String> {
    let mut found: Vec<String> = Vec::new();
    for (format, bst) in [("tex", false), ("bst", true)] {
        let names = loads.iter().flat_map(|l| &l.names);
        let names: Vec<&String> = names.filter(|n| n.ends_with(".bst") == bst).collect();
        if names.is_empty() {
            continue;
        }
        let exe = bin.join(format!("kpsewhich{}", std::env::consts::EXE_SUFFIX));
        let mut c = Command::new(&exe);
        c.args([
            format!("-progname={prog}").as_str(),
            &format!("-format={format}"),
        ]);
        let out = c.arg("--").args(names).current_dir(root).output();
        let out = out.map_err(|e| format!("{}: {e}", exe.display()))?;
        found.extend(
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(|l| l.trim_end().replace('\\', "/")),
        );
    }
    let has = |n: &str| {
        let below = |f: &String| f.strip_suffix(n).is_some_and(|d| d.ends_with('/'));
        found.iter().any(|f| f == n || below(f))
    };
    Ok((loads.iter())
        .filter(|l| !l.names.iter().any(|n| has(n)))
        .filter_map(|l| {
            let known = l.names.iter().map(|n| Lack::of(n));
            let first = Lack::of(l.names.first()?);
            Some(known.fold(first, |a, b| if a.package.is_some() { a } else { b }))
        })
        .collect())
}

/// The file that this error says is not there, as TeX looks for it.
fn file_of(d: &Diag) -> Option<String> {
    let m = &d.message;
    let quoted = |after: &str| {
        let rest = m.split_once(after)?.1;
        Some(rest.split_once('\'')?.0.trim().to_string())
    };
    let name = if m.contains("Metric (TFM) file") {
        // Font T1/xyz/m/n/10=xyzr8t at 10.0pt not loadable: ...
        let name = m.split_once('=')?.1.split_whitespace().next()?;
        format!("{name}.tfm")
    } else if d.code == "latex/file-not-found" {
        quoted("File `")?
    } else if let Some(style) = m.strip_prefix("I couldn't open style file ") {
        style.trim().to_string()
    } else if d.package.as_deref() == Some("tikz") {
        let library = quoted("I did not find the tikz library '")?;
        format!("tikzlibrary{library}.code.tex")
    } else if d.package.as_deref() == Some("biblatex") {
        format!("{}.bbx", quoted("Style '")?)
    } else if d.package.as_deref() == Some("babel") {
        let rest = m
            .split_once("the language definition file ")
            .or_else(|| {
                d.detail
                    .as_ref()?
                    .split_once("the language definition file ")
            })?
            .1;
        rest.split_whitespace().next()?.to_string()
    } else {
        return None;
    };
    (!name.is_empty()).then_some(name)
}

/// In every [`tip`], and in no message of TeX's.
pub const TIP: &str = " is in TeX Live's ";

/// What to do about the error `d`, if it is of a file that a TeX Live package
/// has: which one, and the command that installs it here. `hello` is the
/// host's, which says what TeX Live there is.
pub fn tip(hello: &Json, d: &Diag) -> Option<String> {
    let lack = Lack::of(&file_of(d)?);
    let package = lack.package.as_ref()?;
    let way = Way::of(hello);
    let what = format!("{}{TIP}{} package", lack.file, package.name);
    let more = match way.install(std::slice::from_ref(&lack)) {
        Some(c) => format!(": {}", way::shown(&c)),
        None => way
            .advice(package)
            .map_or(String::new(), |a| format!("; {a}")),
    };
    Some(what + &more)
}

fn report(o: &Opts, main: &str, lacks: &[Lack], way: &Way, command: Option<&[String]>, does: bool) {
    if o.json {
        let text = |t: &str| Json::Str(t.into());
        let all = lacks.iter().map(|l| {
            let package = |f: fn(&Package) -> &str| {
                (l.package.as_ref()).map_or(Json::Null, |p| Json::Str(f(p).into()))
            };
            Json::Obj(vec![
                ("file".into(), text(&l.file)),
                ("package".into(), package(|p| p.name)),
                ("collection".into(), package(|p| p.collection)),
            ])
        });
        let command = command.map_or(Json::Null, |c| {
            Json::Arr(c.iter().map(|a| text(a)).collect())
        });
        let answer = Json::Obj(vec![
            ("missing".into(), Json::Arr(all.collect())),
            ("install".into(), command),
        ]);
        println!("{answer}");
        return;
    }
    if lacks.is_empty() {
        if !o.quiet {
            println!("Nothing is missing: this TeX has all that {main} loads.");
        }
        return;
    }
    let files = match lacks.len() {
        1 => "a file".into(),
        n => format!("{n} files"),
    };
    println!("{main} needs {files} that this TeX does not have:\n");
    let wide = lacks.iter().map(|l| l.file.chars().count()).max();
    let wide = wide.unwrap_or(0).min(40);
    for l in lacks {
        match &l.package {
            Some(p) => println!("  {:wide$}  {}", l.file, p.name),
            None => println!("  {:wide$}  (of no TeX Live package)", l.file),
        }
    }
    if let Some(c) = command {
        let what = if does {
            "Installing them"
        } else {
            "To install them"
        };
        println!("\n{what}:\n\n  {}", way::shown(c));
    } else {
        let mut said = Vec::new();
        for a in lacks.iter().filter_map(|l| way.advice(l.package.as_ref()?)) {
            if !said.contains(&a) {
                println!("{}{a}", if said.is_empty() { "\n" } else { "" });
                said.push(a);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(code: &str, package: Option<&str>, message: &str) -> Diag {
        Diag {
            code: code.into(),
            package: package.map(String::from),
            message: message.into(),
            ..Diag::default()
        }
    }

    #[test]
    fn the_file_an_error_is_of() {
        for (code, package, message, file) in [
            (
                "latex/file-not-found",
                None,
                "LaTeX Error: File `siunitx.sty' not found.",
                Some("siunitx.sty"),
            ),
            (
                "tex/font",
                None,
                "Font \\x=ptmr8t at 10.0pt not loadable: Metric (TFM) file not found.",
                Some("ptmr8t.tfm"),
            ),
            (
                "bibtex/error",
                None,
                "I couldn't open style file apacite.bst",
                Some("apacite.bst"),
            ),
            (
                "package/tikz/x",
                Some("tikz"),
                "Package tikz Error: I did not find the tikz library 'cd'. I looked for files",
                Some("tikzlibrarycd.code.tex"),
            ),
            (
                "latex/x",
                None,
                "LaTeX Error: Missing \\begin{document}.",
                None,
            ),
        ] {
            assert_eq!(file_of(&error(code, package, message)).as_deref(), file);
        }
    }

    #[test]
    fn a_tip_names_the_package() {
        let hello = Json::Obj(Vec::new());
        let of = |f: &str| {
            let m = format!("LaTeX Error: File `{f}' not found.");
            tip(&hello, &error("latex/file-not-found", None, &m))
        };
        let said = of("siunitx.sty").unwrap();
        assert!(said.starts_with("siunitx.sty is in TeX Live's siunitx package"));
        assert_eq!(of("my-own-macros.sty"), None);
    }
}
