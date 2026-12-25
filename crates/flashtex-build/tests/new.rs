//! `flashtex new`: what it writes and refuses; and that each template
//! typesets without a word from TeX (with TeX Live and an engine host, as
//! tests/cli.rs; one whose class is not installed is said to be left out).

use flashtex_display_list::json::Json;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("flashtex-new-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

fn flashtex(d: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_flashtex"));
    let o = c.args(args).current_dir(d).output().unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap().replace('\\', "/");
    (o.status.code(), text(o.stdout), text(o.stderr))
}

fn read(d: &Dir, f: &str) -> String {
    std::fs::read_to_string(d.0.join(f)).unwrap()
}

fn names() -> Vec<String> {
    let d = dir("names");
    let (_, out, _) = flashtex(&d.0, &["new", "--json"]);
    let list = Json::parse(&out).unwrap();
    let name = |t: &Json| t.str_field("name").unwrap().to_string();
    list.as_array().unwrap().iter().map(name).collect()
}

#[test]
fn a_paper_to_start_from() {
    let d = dir("start");
    let (code, out, err) = flashtex(&d.0, &["new", "papers/my-first paper"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(out.contains("main.tex, refs.bib"), "{out}");
    assert!(
        out.contains("flashtex preview \"papers/my-first paper\" --open"),
        "{out}"
    );
    let main = read(&d, "papers/my-first paper/main.tex");
    assert!(main.contains("\\title{My first paper}"), "{main}");
    assert!(main.contains("\\author{Your Name}"), "{main}");
    assert!(!main.contains("{{title}}") && !main.contains("{{author}}"));

    // What is there stays, and nothing is added next to it.
    std::fs::write(d.0.join("papers/refs.bib"), "mine").unwrap();
    let (code, _, err) = flashtex(&d.0, &["new", "article", "papers"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("papers already has refs.bib"), "{err}");
    assert_eq!(read(&d, "papers/refs.bib"), "mine");
    assert!(!d.0.join("papers/main.tex").exists());

    let a = ["--title", "R&D at 50%", "--author", "Ada Müller"];
    let (code, _, err) = flashtex(&d.0, &[&["new", "letter", "papers"], &a[..]].concat());
    assert_eq!(code, Some(0), "{err}");
    let main = read(&d, "papers/main.tex");
    assert!(main.contains("{R\\&D at 50\\%}"), "{main}");
    assert!(main.contains("\\signature{Ada Müller}"), "{main}");
}

#[test]
fn what_is_refused() {
    let d = dir("refused");
    let no = |args: &[&str], why: &str| {
        let (code, _, err) = flashtex(&d.0, &[&["new"], args].concat());
        assert_eq!(code, Some(2), "{args:?}");
        assert!(err.contains(why), "{args:?}: {err}");
    };
    no(&["talk"], "flashtex new talk my-talk");
    no(&["slides", "x"], "neither a folder nor one of article");
    no(&["a", "b", "c"], "one template and one folder");
    no(&["x", "--title"], "--title needs the title");
    no(&["--title", "x"], "a folder to make");
    assert_eq!(std::fs::read_dir(&d.0).unwrap().count(), 0);
}

#[test]
fn a_folder_of_ones_own() {
    let d = dir("own");
    let own = d.0.join("group");
    std::fs::create_dir_all(own.join("img")).unwrap();
    std::fs::create_dir_all(own.join(".git")).unwrap();
    std::fs::write(own.join(".git/config"), "x").unwrap();
    std::fs::write(own.join("paper.tex"), "\\title{{{title}}} % {{author}}\n").unwrap();
    std::fs::write(own.join("img/logo.png"), b"\x89PNG {{title}}").unwrap();
    // (made in it, it is not copied into itself)
    for to in ["one_more", "group/drafts"] {
        let (code, out, err) = flashtex(&d.0, &["new", "group", to, "--author", "Me"]);
        assert_eq!(code, Some(0), "{err}");
        assert!(out.contains(": img/logo.png, paper.tex"), "{out}");
        assert!(!d.0.join(to).join(".git").exists());
        assert!(!d.0.join(to).join("drafts").exists());
    }
    assert_eq!(read(&d, "one_more/paper.tex"), "\\title{One more} % Me\n");
    let logo = std::fs::read(d.0.join("one_more/img/logo.png")).unwrap();
    assert_eq!(logo, b"\x89PNG {{title}}");
}

#[test]
fn the_templates_are_formatted() {
    let d = dir("formatted");
    for t in names() {
        flashtex(&d.0, &["new", &t, &t]);
    }
    let (code, out, _) = flashtex(&d.0, &["fmt", "--check"]);
    assert_eq!((code, &*out), (Some(0), ""));
}

/// `apps/mac/Sources/FlashTeXEditorCore/PaperTemplates.swift` is made from
/// the same files (scripts/gen-paper-templates.py).
#[test]
fn the_mac_app_has_the_same_templates() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let swift = here.join("../../apps/mac/Sources/FlashTeXEditorCore/PaperTemplates.swift");
    let text = |p: &Path| std::fs::read_to_string(p).unwrap().replace("\r\n", "\n");
    let swift = text(&swift);
    let mut files = 0;
    let mut folders = vec![(here.join("templates"), String::new())];
    while let Some((folder, within)) = folders.pop() {
        for f in std::fs::read_dir(folder).unwrap().flatten() {
            let name = format!("{within}{}", f.file_name().to_str().unwrap());
            if f.path().is_dir() {
                folders.push((f.path(), format!("{name}/")));
                continue;
            }
            let (_, in_it) = name.split_once('/').unwrap();
            let has = format!(
                "File(path: \"{in_it}\", text: #\"\"\"\n{}\n\"\"\"#),",
                text(&f.path())
            );
            assert!(
                swift.contains(&has),
                "{name}: run scripts/gen-paper-templates.py"
            );
            files += 1;
        }
    }
    assert_eq!(swift.matches("File(path: ").count(), files);
}

fn found(file: &str) -> bool {
    let o = Command::new("kpsewhich").arg(file).output();
    o.is_ok_and(|o| o.status.success())
}

#[test]
fn the_templates_typeset_without_a_word() {
    let host = std::env::var_os("FLASHTEX_HOST").map(PathBuf::from);
    if !host.is_some_and(|h| h.is_file()) || !found("article.cls") {
        assert!(std::env::var_os("FLASHTEX_REQUIRE_TEXLIVE").is_none_or(|v| v != "1"));
        eprintln!("SKIPPED: no $FLASHTEX_HOST or no TeX Live");
        return;
    }
    let d = dir("typeset");
    for t in names() {
        flashtex(&d.0, &["new", &t, &t, "--title", "On A & B_1"]);
        let main = read(&d, &format!("{t}/main.tex"));
        let named = |c: &str, ext: &str| {
            let parts = main.split(c).skip(1);
            let names = parts.filter_map(|p| p.split_once('{')?.1.split_once('}'));
            let files = names
                .flat_map(|(n, _)| n.split(','))
                .map(|n| format!("{n}.{ext}"));
            files.filter(|f| !found(f)).collect::<Vec<_>>()
        };
        let mut missing = named("\n\\usepackage", "sty");
        missing.extend(named("\\documentclass", "cls"));
        if !missing.is_empty() {
            eprintln!("SKIPPED {t}: no {}", missing.join(", "));
            continue;
        }
        let (code, out, err) = flashtex(&d.0, &["check", &t]);
        assert_eq!((code, &*out), (Some(0), ""), "{t}: {err}");
        let (code, out, err) = flashtex(&d.0, &["proofread", &t]);
        assert_eq!(code, Some(0), "{t}: {out}{err}");
    }
}
