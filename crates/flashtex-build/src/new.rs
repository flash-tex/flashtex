//! `flashtex new`: a paper to start from.
//!
//! ```text
//! flashtex new [TEMPLATE] FOLDER [--title TITLE] [--author NAME]
//! flashtex new [--list] [--json]
//! ```
//!
//! The templates are files under `templates/`, as they would be written by
//! hand: a paper, a talk, a letter. Each typesets without a warning, needs
//! only packages of the bundle (`tools/bundle/tl2026/packages.txt`) and is as
//! `flashtex fmt` leaves it (`tests/new.rs`). In them `{{title}}` and
//! `{{author}}` stand for what is asked for.
//!
//! TEMPLATE can be a folder too, such as a group's own: its files are copied,
//! with the same two names filled in in its sources.
//!
//! Nothing that is there is written over: when one of the files is, none is
//! written.
//!
//! Exit status: 0, 2 trouble.

use crate::usage;
use flashtex_display_list::json::{obj, s, Json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

struct Template {
    name: &'static str,
    title: &'static str,
    about: &'static str,
    files: &'static [(&'static str, &'static str)],
}

macro_rules! files {
    ($name:literal: $($file:literal),+) => {
        &[$(($file, include_str!(concat!("../templates/", $name, "/", $file)))),+]
    };
}

const TEMPLATES: &[Template] = &[
    Template {
        name: "article",
        title: "Article",
        about: "a paper with sections, a table and a bibliography",
        files: files!("article": "main.tex", "refs.bib"),
    },
    Template {
        name: "conference",
        title: "Conference paper",
        about: "two columns, in IEEE's class",
        files: files!("conference": "main.tex", "refs.bib"),
    },
    Template {
        name: "thesis",
        title: "Thesis",
        about: "a file for each chapter, with a title page, contents and an appendix",
        files: files!("thesis":
            "main.tex", "refs.bib", "chapters/abstract.tex", "chapters/introduction.tex",
            "chapters/background.tex", "chapters/results.tex", "chapters/conclusion.tex",
            "chapters/appendix.tex"),
    },
    Template {
        name: "homework",
        title: "Homework",
        about: "problems that number themselves, and their solutions",
        files: files!("homework": "main.tex"),
    },
    Template {
        name: "notes",
        title: "Lecture notes",
        about: "a section for each lecture, with theorems, definitions and examples",
        files: files!("notes": "main.tex"),
    },
    Template {
        name: "talk",
        title: "Talk",
        about: "Beamer slides, with notes for the speaker",
        files: files!("talk": "main.tex"),
    },
    Template {
        name: "poster",
        title: "Poster",
        about: "A1 upright, in two columns of boxes",
        files: files!("poster": "main.tex"),
    },
    Template {
        name: "letter",
        title: "Letter",
        about: "one page, with both addresses",
        files: files!("letter": "main.tex"),
    },
    Template {
        name: "cv",
        title: "CV",
        about: "experience, education and publications on one page",
        files: files!("cv": "main.tex"),
    },
];

/// Another folder's files: none is larger than this in all.
const MOST: u64 = 64 << 20;

#[derive(Debug, Default, PartialEq)]
struct NewOpts {
    names: Vec<String>,
    title: Option<String>,
    author: Option<String>,
    list: bool,
    json: bool,
}

impl NewOpts {
    fn parse(args: &[String]) -> Result<NewOpts, String> {
        let mut o = NewOpts::default();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            let mut said = |what: &str| {
                let v = it.next().map(|v| v.split_whitespace().collect::<Vec<_>>());
                let v = v.map(|v| v.join(" ")).filter(|v| !v.is_empty());
                v.ok_or_else(|| format!("{a} needs {what}"))
            };
            match a.as_str() {
                "--title" => o.title = Some(said("the title")?),
                "--author" => o.author = Some(said("a name")?),
                "--list" => o.list = true,
                "--json" => o.json = true,
                _ if a.starts_with('-') => return Err(format!("unknown option {a}")),
                _ => o.names.push(a.clone()),
            }
        }
        Ok(o)
    }
}

pub fn run(args: &[String]) -> ExitCode {
    let o = match NewOpts::parse(args) {
        Ok(o) => o,
        Err(e) => return usage(&format!("new: {e}")),
    };
    if o.list || o.names.is_empty() {
        if o.title.is_some() || o.author.is_some() || !o.names.is_empty() {
            return usage("new: a folder to make");
        }
        print!("{}", list(o.json));
        return ExitCode::SUCCESS;
    }
    if o.json {
        return usage("new: --json is for the list");
    }
    match make(&o) {
        Ok((folder, files)) => {
            println!("made {}: {}", folder.display(), files.join(", "));
            println!("next: flashtex preview {} --open", shell(&folder));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("flashtex: new: {e}");
            ExitCode::from(2)
        }
    }
}

fn list(json: bool) -> String {
    if json {
        let of = |t: &Template| {
            obj([
                ("name", s(t.name)),
                ("title", s(t.title)),
                ("about", s(t.about)),
            ])
        };
        return format!("{}\n", Json::Arr(TEMPLATES.iter().map(of).collect()));
    }
    let mut out = String::from("flashtex new TEMPLATE FOLDER, with one of\n\n");
    for t in TEMPLATES {
        out += &format!("  {:<11} {}\n", t.name, t.about);
    }
    out + "\nor with a folder of your own, whose files are copied.\n"
}

/// A folder as it is typed to a shell.
fn shell(folder: &Path) -> String {
    let f = folder.to_string_lossy();
    let plain = |c: char| c.is_alphanumeric() || "/._-+~:\\".contains(c);
    match f.chars().all(plain) {
        true => f.into_owned(),
        false => format!("\"{f}\""),
    }
}

/// The folder, and the files that were written in it.
fn make(o: &NewOpts) -> Result<(PathBuf, Vec<String>), String> {
    let built_in = |n: &str| TEMPLATES.iter().find(|t| t.name == n);
    let (template, folder) = match o.names.as_slice() {
        // (a folder called `talk` is more likely the template without one)
        [one] if built_in(one).is_some() => {
            return Err(format!(
                "{one} into which folder? flashtex new {one} my-{one}"
            ))
        }
        [folder] => ("article", folder),
        [template, folder] => (template.as_str(), folder),
        _ => return Err("one template and one folder".into()),
    };
    let to = PathBuf::from(folder);
    let whole = std::path::absolute(&to).map_err(|e| format!("{folder}: {e}"))?;
    let title = o.title.clone().unwrap_or_else(|| named_after(&whole));
    let author = o.author.as_deref().unwrap_or("Your Name");
    let fill = |t: &str| {
        t.replace("{{title}}", &escaped(&title))
            .replace("{{author}}", &escaped(author))
    };
    let files: Vec<(PathBuf, Vec<u8>)> = match built_in(template) {
        Some(t) => (t.files.iter())
            .map(|(name, text)| {
                // (a checkout on Windows may have given them its line ends)
                let text = fill(&text.replace("\r\n", "\n"));
                (name.into(), text.into_bytes())
            })
            .collect(),
        None => {
            let from = Path::new(template);
            if !from.is_dir() {
                let names: Vec<_> = TEMPLATES.iter().map(|t| t.name).collect();
                return Err(format!(
                    "{template} is neither a folder nor one of {}",
                    names.join(", ")
                ));
            }
            let mut files = Vec::new();
            copied(from, Path::new(""), &whole, &mut MOST.clone(), &mut files)?;
            if files.is_empty() {
                return Err(format!("{template} has no files"));
            }
            for (name, bytes) in &mut files {
                let source = name.extension().and_then(|e| e.to_str());
                if matches!(source, Some("tex" | "ltx" | "bib" | "sty" | "cls")) {
                    if let Ok(t) = std::str::from_utf8(bytes) {
                        *bytes = fill(t).into_bytes();
                    }
                }
            }
            files.sort();
            files
        }
    };
    let there: Vec<_> = (files.iter())
        .map(|(f, _)| f)
        .filter(|f| to.join(f).symlink_metadata().is_ok())
        .map(|f| f.display().to_string())
        .collect();
    if !there.is_empty() {
        return Err(format!(
            "{} already has {}: nothing was written",
            to.display(),
            there.join(", ")
        ));
    }
    for (name, bytes) in &files {
        let at = to.join(name);
        write(&at, bytes).map_err(|e| format!("{}: {e}", at.display()))?;
    }
    let names = files.iter().map(|(f, _)| f.display().to_string());
    Ok((to, names.collect()))
}

fn write(at: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = at.parent() {
        fs::create_dir_all(folder)?;
    }
    // (one that came since is not written over either)
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(at)?;
    f.write_all(bytes)
}

/// The files under `from`, by their names in it: those that start with a
/// point are not part of it (`.git`), nor is what is made there now.
fn copied(
    from: &Path,
    within: &Path,
    made: &Path,
    left: &mut u64,
    files: &mut Vec<(PathBuf, Vec<u8>)>,
) -> Result<(), String> {
    let at = from.join(within);
    let trouble = |e: std::io::Error| format!("{}: {e}", at.display());
    for entry in fs::read_dir(&at).map_err(trouble)? {
        let entry = entry.map_err(trouble)?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let (path, name) = (entry.path(), within.join(name));
        let kind = entry.file_type().map_err(trouble)?;
        if kind.is_symlink() {
            return Err(format!("{} is a link, which is not copied", path.display()));
        }
        if kind.is_dir() {
            if std::path::absolute(&path).is_ok_and(|p| p == made) {
                continue;
            }
            copied(from, &name, made, left, files)?;
        } else if kind.is_file() {
            let size = entry.metadata().map_err(trouble)?.len();
            *left = left
                .checked_sub(size)
                .ok_or_else(|| format!("{} has more than {} MB", from.display(), MOST >> 20))?;
            files.push((name, fs::read(&path).map_err(trouble)?));
        }
    }
    Ok(())
}

/// `my-first_paper` is "My first paper".
fn named_after(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let words: Vec<_> = (name.split(['-', '_', ' ']))
        .filter(|w| !w.is_empty())
        .collect();
    let mut t = words.join(" ").chars().collect::<Vec<_>>().into_iter();
    match t.next() {
        Some(c) => c.to_uppercase().chain(t).collect(),
        None => "Title".into(),
    }
}

/// What TeX would read as its own, as text.
fn escaped(t: &str) -> String {
    let mut out = String::new();
    for c in t.chars() {
        match c {
            '\\' => out += "\\textbackslash{}",
            '~' => out += "\\textasciitilde{}",
            '^' => out += "\\textasciicircum{}",
            '{' | '}' | '$' | '&' | '#' | '_' | '%' => out.extend(['\\', c]),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::USAGE;

    #[test]
    fn titles() {
        let of = |f: &str| named_after(Path::new(f));
        assert_eq!(of("/a/my-first_paper"), "My first paper");
        assert_eq!(of("/a/ICML 2027"), "ICML 2027");
        assert_eq!(of("/"), "Title");
        assert_eq!(
            escaped(r"A & B_1 \ {50%}"),
            r"A \& B\_1 \textbackslash{} \{50\%\}"
        );
    }

    #[test]
    fn what_is_asked_for() {
        let of = |a: &str| NewOpts::parse(&a.split('|').map(String::from).collect::<Vec<_>>());
        let o = of("talk|a b|--title| On  x |--author|Me").unwrap();
        assert_eq!(o.names, ["talk", "a b"]);
        assert_eq!(o.title.as_deref(), Some("On x"));
        assert_eq!(o.author.as_deref(), Some("Me"));
        assert!(of("a|--title").is_err());
        assert!(of("a|--title| ").is_err());
        assert!(of("a|--open").is_err());
    }

    #[test]
    fn a_shell_reads_the_folder_back() {
        assert_eq!(shell(Path::new("../my-paper")), "../my-paper");
        assert_eq!(shell(Path::new("my paper")), "\"my paper\"");
    }

    /// Every template says something of itself, and asks for its title.
    #[test]
    fn the_templates() {
        for t in TEMPLATES {
            assert_eq!(t.files[0].0, "main.tex");
            assert!(USAGE.contains(t.name));
            let all: String = t.files.iter().map(|f| f.1).collect();
            assert!(all.contains("{{author}}"), "{}", t.name);
            // (a CV's title is its author)
            assert!(all.contains("{{title}}") || t.name == "cv", "{}", t.name);
        }
    }
}
