//! `flashtex diff --overlay LIST`: the NEW version as an editor holds it,
//! unsaved edits included, without writing the user's files.
//!
//! LIST is a file of pairs, each part ended by a NUL byte: a path relative
//! to the new version's project folder (`/`-separated; on Unix any bytes
//! but NUL), then the file that holds that path's text. The new version is
//! then compiled from a private copy of its folder: a directory of symbolic
//! links to the folder's entries (and to the entries beside it, so a
//! `\input{../shared/defs}` still resolves), with real directories only
//! along the overlaid paths and the overlaid files written whole. Nothing
//! is copied but the overlaid text, nothing under the project is written,
//! and the copy goes with the run's private directory (`WorkDir`, whose
//! removal never follows a link). A path that is absolute, has a `..`, or
//! names `.git` is refused; one that does not exist on disk is created in
//! the copy (a new file the editor has not saved yet).
//!
//! On a Mac's file system names that differ in case only, or in how an
//! accent is stored, are one file, and which of them are is the file
//! system's to say. So the overlaid files and folders are made first and
//! the links after them, one whose name is taken left out; and nothing is
//! ever written through a link (`own_dir`, `write_new`).

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

/// One overlaid file: where it goes in the project, where its text is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub rel: PathBuf,
    pub from: PathBuf,
}

/// At most this many entries beside the project folder are linked (a
/// project in a crowded Downloads folder links its first ones only).
const SIBLINGS: usize = 4096;

#[cfg(unix)]
fn os(bytes: &[u8]) -> Option<OsString> {
    use std::os::unix::ffi::OsStrExt;
    Some(OsStr::from_bytes(bytes).to_os_string())
}

#[cfg(not(unix))]
fn os(bytes: &[u8]) -> Option<OsString> {
    std::str::from_utf8(bytes).ok().map(OsString::from)
}

/// A project path as normal components only (`./` dropped).
fn relative(raw: &OsStr) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in Path::new(raw).components() {
        match c {
            Component::CurDir => {}
            Component::Normal(n) if n != ".git" => out.push(n),
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// The entries of a LIST file's bytes.
pub fn parse(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    let mut parts: Vec<&[u8]> = bytes.split(|&b| b == 0).collect();
    // The last part ended with a NUL: an empty piece after it.
    if parts.last().is_some_and(|p| p.is_empty()) {
        parts.pop();
    }
    if !parts.len().is_multiple_of(2) {
        return Err(
            "the overlay list must hold pairs: a project path and a file, each ended by NUL".into(),
        );
    }
    let mut out: Vec<Entry> = Vec::new();
    for pair in parts.chunks(2) {
        let shown = String::from_utf8_lossy(pair[0]);
        let rel = os(pair[0])
            .and_then(|p| relative(&p))
            .ok_or_else(|| format!("overlay: {shown:?} is not a path inside the project"))?;
        let from = os(pair[1])
            .filter(|f| !f.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| format!("overlay: no file for {shown:?}"))?;
        if out.iter().any(|e| e.rel == rel) {
            return Err(format!("overlay: {shown:?} is listed twice"));
        }
        out.push(Entry { rel, from });
    }
    Ok(out)
}

/// What to make in one directory of the copy: the overlaid files here and
/// the directories with overlaid files below.
#[derive(Default)]
struct Tree {
    files: BTreeMap<OsString, PathBuf>,
    dirs: BTreeMap<OsString, Tree>,
}

impl Tree {
    fn build(entries: &[Entry]) -> Result<Tree, String> {
        let mut t = Tree::default();
        for e in entries {
            let names: Vec<&OsStr> = e.rel.iter().collect();
            let (last, dirs) = names.split_last().ok_or("overlay: an empty path")?;
            let mut at = &mut t;
            for d in dirs {
                if at.files.contains_key(*d) {
                    return Err(format!(
                        "overlay: {} is both a file and a folder",
                        e.rel.display()
                    ));
                }
                at = at.dirs.entry(d.to_os_string()).or_default();
            }
            if at.dirs.contains_key(*last) {
                return Err(format!(
                    "overlay: {} is both a file and a folder",
                    e.rel.display()
                ));
            }
            at.files.insert(last.to_os_string(), e.from.clone());
        }
        Ok(t)
    }
}

#[cfg(unix)]
fn link(real: &Path, at: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(real, at)
}

/// Without symbolic links (Windows needs a privilege for them): a copy,
/// but not of `.git`, nor over what is there.
#[cfg(not(unix))]
fn link(real: &Path, at: &Path) -> std::io::Result<()> {
    if real.file_name() == Some(OsStr::new(".git")) {
        return Ok(());
    }
    if at.exists() {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    if real.is_dir() {
        std::fs::create_dir_all(at)?;
        for e in std::fs::read_dir(real)? {
            let e = e?;
            link(&e.path(), &at.join(e.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(real, at).map(|_| ())
    }
}

/// The directory `at`, made unless it is there already; a link to one (or
/// anything else) in its place is an error, never followed.
fn own_dir(at: &Path) -> Result<(), String> {
    match std::fs::create_dir(at) {
        Err(e)
            if e.kind() == std::io::ErrorKind::AlreadyExists
                && std::fs::symlink_metadata(at).is_ok_and(|m| m.is_dir()) =>
        {
            Ok(())
        }
        r => r.map_err(|e| format!("{}: {e}", at.display())),
    }
}

/// `text` as the file `at`. What has its name (a link, or an overlaid file
/// whose name is the same to the file system) is removed first and the file
/// made anew, so a link is never written through.
fn write_new(at: &Path, text: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    match std::fs::remove_file(at) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(at)?
        .write_all(text)
}

/// `shadow` (a new directory) as `real`, with `tree`'s files in place of
/// its own. `real` may not exist (a folder only the overlay has).
fn mirror(real: &Path, shadow: &Path, tree: &Tree) -> Result<(), String> {
    own_dir(shadow)?;
    for (name, from) in &tree.files {
        let at = shadow.join(name);
        let text = std::fs::read(from).map_err(|e| format!("overlay: {}: {e}", from.display()))?;
        write_new(&at, &text).map_err(|e| format!("{}: {e}", at.display()))?;
    }
    for (name, sub) in &tree.dirs {
        let r = real.join(name);
        if r.exists() && !r.is_dir() {
            return Err(format!("overlay: {} is not a folder", r.display()));
        }
        mirror(&r, &shadow.join(name), sub)?;
    }
    if let Ok(rd) = std::fs::read_dir(real) {
        for e in rd.flatten() {
            let at = shadow.join(e.file_name());
            match link(&e.path(), &at) {
                Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
                    return Err(format!("{}: {e}", at.display()));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Makes the copy of the project folder `root` with `entries` overlaid,
/// inside `into` (a private directory), and returns the copy's folder.
pub fn shadow(root: &Path, entries: &[Entry], into: &Path) -> Result<PathBuf, String> {
    let tree = Tree::build(entries)?;
    let name = root
        .file_name()
        .map(OsStr::to_os_string)
        .unwrap_or_else(|| OsString::from("project"));
    let copy = into.join(&name);
    own_dir(into)?;
    mirror(root, &copy, &tree)?;
    // The folder's neighbours, for `../` names; the folder's own name is
    // taken. Not where a link is a copy: they can be anything, of any size.
    if cfg!(unix) {
        if let Some(rd) = root.parent().and_then(|p| std::fs::read_dir(p).ok()) {
            for e in rd.flatten().take(SIBLINGS) {
                // Best effort: a neighbour that cannot be linked is left out.
                let _ = link(&e.path(), &into.join(e.file_name()));
            }
        }
    }
    Ok(copy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    struct Dir(PathBuf);
    #[cfg(unix)]
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(unix)]
    fn dir(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!(
            "flashtex-overlay-{name}-{}-{}",
            std::process::id(),
            crate::nanos()
        ));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn list(pairs: &[(&str, &str)]) -> Vec<u8> {
        let mut v = Vec::new();
        for (a, b) in pairs {
            v.extend_from_slice(a.as_bytes());
            v.push(0);
            v.extend_from_slice(b.as_bytes());
            v.push(0);
        }
        v
    }

    #[test]
    fn the_list_is_pairs_of_safe_paths() {
        let e = parse(&list(&[("main.tex", "/t/a"), ("./ch/-x y.tex", "/t/b")])).unwrap();
        assert_eq!(e[0].rel, PathBuf::from("main.tex"));
        assert_eq!(e[1].rel, PathBuf::from("ch/-x y.tex"));
        assert_eq!(e[1].from, PathBuf::from("/t/b"));
        assert!(parse(b"").unwrap().is_empty());
        for bad in [
            "../x.tex",
            "/etc/passwd",
            "a/../../b",
            ".git/config",
            "ch/.git/x",
            "",
            ".",
        ] {
            assert!(parse(&list(&[(bad, "/t/a")])).is_err(), "{bad:?} accepted");
        }
        assert!(parse(b"main.tex\0").is_err(), "a path without its file");
        assert!(parse(&list(&[("a.tex", "")])).is_err());
        assert!(parse(&list(&[("a.tex", "/x"), ("./a.tex", "/y")])).is_err());
        assert!(Tree::build(&parse(&list(&[("a", "/x"), ("a/b", "/y")])).unwrap()).is_err());
        assert!(Tree::build(&parse(&list(&[("a/b", "/y"), ("a", "/x")])).unwrap()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_name_need_not_be_utf8() {
        let mut v = b"caf\xe9.tex".to_vec();
        v.push(0);
        v.extend_from_slice(b"/t/\xff");
        v.push(0);
        let e = parse(&v).unwrap();
        use std::os::unix::ffi::OsStrExt;
        assert_eq!(e[0].rel.as_os_str().as_bytes(), b"caf\xe9.tex");
        assert_eq!(e[0].from.as_os_str().as_bytes(), b"/t/\xff");
    }

    #[cfg(unix)]
    #[test]
    fn the_copy_links_the_project_and_holds_the_overlay() {
        let d = dir("copy");
        let root = d.0.join("paper");
        std::fs::create_dir_all(root.join("ch/sub")).unwrap();
        std::fs::create_dir_all(d.0.join("shared")).unwrap();
        std::fs::write(d.0.join("shared/defs.tex"), "defs").unwrap();
        std::fs::write(root.join("main.tex"), "saved main").unwrap();
        std::fs::write(root.join("fig.png"), "png").unwrap();
        std::fs::write(root.join("ch/a.tex"), "saved a").unwrap();
        std::fs::write(root.join("ch/b.tex"), "saved b").unwrap();
        std::fs::write(root.join("ch/sub/c.tex"), "c").unwrap();
        let buf = d.0.join("buffers");
        std::fs::create_dir_all(&buf).unwrap();
        std::fs::write(buf.join("1"), "edited main").unwrap();
        std::fs::write(buf.join("2"), "edited a").unwrap();
        std::fs::write(buf.join("3"), "new file").unwrap();
        let entries = parse(&list(&[
            ("main.tex", &buf.join("1").to_string_lossy()),
            ("ch/a.tex", &buf.join("2").to_string_lossy()),
            ("new/n.tex", &buf.join("3").to_string_lossy()),
        ]))
        .unwrap();
        let work = d.0.join("work");
        let copy = shadow(&root, &entries, &work).unwrap();
        assert_eq!(copy, work.join("paper"));
        let read = |p: &str| std::fs::read_to_string(copy.join(p)).unwrap();
        assert_eq!(read("main.tex"), "edited main");
        assert_eq!(read("ch/a.tex"), "edited a");
        assert_eq!(read("ch/b.tex"), "saved b");
        assert_eq!(read("ch/sub/c.tex"), "c");
        assert_eq!(read("new/n.tex"), "new file");
        assert_eq!(read("../shared/defs.tex"), "defs");
        // Links, not copies; real directories only along the overlay.
        assert!(std::fs::symlink_metadata(copy.join("fig.png"))
            .unwrap()
            .file_type()
            .is_symlink());
        assert!(std::fs::symlink_metadata(copy.join("ch/sub"))
            .unwrap()
            .file_type()
            .is_symlink());
        assert!(std::fs::symlink_metadata(copy.join("ch")).unwrap().is_dir());
        assert!(!std::fs::symlink_metadata(copy.join("main.tex"))
            .unwrap()
            .file_type()
            .is_symlink());
        // The project is untouched, and removing the copy keeps it.
        std::fs::remove_dir_all(&work).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("main.tex")).unwrap(),
            "saved main"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("ch/a.tex")).unwrap(),
            "saved a"
        );
        assert!(root.join("ch/sub/c.tex").is_file());
        assert!(d.0.join("shared/defs.tex").is_file());
        assert!(!root.join("new").exists());
    }

    /// What a file system that takes `Main.tex` and `main.tex` for one file
    /// (a Mac's) would meet: a link already where an overlaid file or folder
    /// goes. The user's file behind it is never written.
    #[cfg(unix)]
    #[test]
    fn nothing_is_written_through_a_link() {
        let d = dir("link");
        let real = d.0.join("real");
        std::fs::create_dir_all(real.join("ch")).unwrap();
        std::fs::write(real.join("main.tex"), "saved").unwrap();
        let at = d.0.join("copy");
        own_dir(&at).unwrap();
        own_dir(&at).unwrap();
        link(&real.join("main.tex"), &at.join("main.tex")).unwrap();
        link(&real.join("ch"), &at.join("ch")).unwrap();
        write_new(&at.join("main.tex"), b"edited").unwrap();
        assert_eq!(
            std::fs::read_to_string(at.join("main.tex")).unwrap(),
            "edited"
        );
        assert_eq!(
            std::fs::read_to_string(real.join("main.tex")).unwrap(),
            "saved"
        );
        assert!(own_dir(&at.join("ch")).is_err(), "a link to a folder");
        // A link whose name is taken is left out.
        assert_eq!(
            link(&real.join("main.tex"), &at.join("main.tex"))
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::AlreadyExists
        );
    }

    /// The overlaid name differs from the disk's in case, and in how its
    /// accent is stored: one file on a Mac (then the copy holds the edited
    /// text under either name), two elsewhere; the project keeps its own.
    #[cfg(unix)]
    #[test]
    fn a_name_the_file_system_takes_for_another() {
        let d = dir("names");
        let root = d.0.join("Paper");
        std::fs::create_dir_all(root.join("Teil")).unwrap();
        for f in ["main.tex", "cafe\u{301}.tex", "Teil/a.tex"] {
            std::fs::write(root.join(f), "saved").unwrap();
        }
        std::fs::write(d.0.join("t"), "edited").unwrap();
        let t = d.0.join("t").to_string_lossy().into_owned();
        let names = ["Main.tex", "caf\u{e9}.tex", "teil/A.tex"];
        let entries = parse(&list(&names.map(|n| (n, t.as_str())))).unwrap();
        // The folder itself by another case, where that is one folder.
        let by = d.0.join("paper");
        let given = if by.is_dir() { by } else { root.clone() };
        let copy = shadow(&given, &entries, &d.0.join("work")).unwrap();
        for f in names {
            assert_eq!(std::fs::read_to_string(copy.join(f)).unwrap(), "edited");
        }
        for f in ["main.tex", "cafe\u{301}.tex", "Teil/a.tex"] {
            assert_eq!(std::fs::read_to_string(root.join(f)).unwrap(), "saved");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_in_the_way_of_a_folder_is_refused() {
        let d = dir("inway");
        let root = d.0.join("p");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("ch"), "a file").unwrap();
        std::fs::write(d.0.join("t"), "x").unwrap();
        let entries = parse(&list(&[("ch/a.tex", &d.0.join("t").to_string_lossy())])).unwrap();
        let e = shadow(&root, &entries, &d.0.join("work")).unwrap_err();
        assert!(e.contains("not a folder"), "{e}");
    }
}
