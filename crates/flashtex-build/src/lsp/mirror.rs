//! A stand-in for the project's folder, for TeX to read: the project's own
//! files through links, and the ones open in the editor as they are there,
//! saved or not. Nothing is ever written into the project.
//!
//! Only the folders that hold an open file are folders here; everything else
//! is one link, so that a large project costs nothing. The folder stands
//! under its own name in folders named as the ones above it, so that a
//! document's `../shared/macros` is found too.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Result;
use std::path::{Component, Path, PathBuf};

pub struct Mirror {
    /// The private folder all of this is in.
    base: PathBuf,
    /// The folder of the user's that `base` stands for.
    top: PathBuf,
    root: PathBuf,
    /// The main file (relative to `top`): never a link, or TeX would take
    /// the folder the link leads to for the project's.
    main: PathBuf,
    /// The folders (relative to `top`) made here, not linked.
    made: BTreeSet<PathBuf>,
    /// The open files (relative to `top`), as they are here.
    open: BTreeMap<PathBuf, String>,
    count: u64,
}

impl Mirror {
    /// `up`: how many folders above the project's the document reads from.
    pub fn new(main: &Path, up: usize, base: PathBuf) -> Result<Mirror> {
        let root = main.parent().unwrap_or(main);
        let top = root.ancestors().nth(up + 1).or(root.ancestors().last());
        let mut m = Mirror {
            base,
            top: top.unwrap_or(root).to_path_buf(),
            root: root.to_path_buf(),
            main: PathBuf::new(),
            made: BTreeSet::new(),
            open: BTreeMap::new(),
            count: 0,
        };
        m.main = m.below(main).unwrap_or_default();
        std::fs::create_dir_all(m.here(root))?;
        let folders: Vec<PathBuf> = (root.ancestors())
            .take_while(|a| *a != m.top)
            .filter_map(|a| m.below(a))
            .collect();
        for f in folders.into_iter().rev() {
            m.made.insert(f);
        }
        m.follow()?;
        Ok(m)
    }

    fn below(&self, path: &Path) -> Option<PathBuf> {
        path.strip_prefix(&self.top).ok().map(Path::to_path_buf)
    }

    /// Where TeX finds the user's `path`.
    pub fn here(&self, path: &Path) -> PathBuf {
        self.below(path)
            .map_or_else(|| path.to_path_buf(), |p| self.base.join(p))
    }

    /// The user's file for a path TeX names (absolute, or from the project).
    pub fn there(&self, path: &Path) -> PathBuf {
        let mut out = PathBuf::new();
        for c in self.here(&self.root).join(path).components() {
            match c {
                Component::ParentDir => {
                    out.pop();
                }
                Component::CurDir => {}
                c => out.push(c),
            }
        }
        match out.strip_prefix(&self.base) {
            Ok(p) => self.top.join(p),
            Err(_) => out,
        }
    }

    /// The text of an open file, as TeX is given it.
    pub fn text(&self, path: &Path) -> Option<&str> {
        self.open.get(&self.below(path)?).map(String::as_str)
    }

    /// The open files.
    pub fn open(&self) -> impl Iterator<Item = (PathBuf, &str)> {
        (self.open.iter()).map(|(p, t)| (self.top.join(p), t.as_str()))
    }

    /// `path` is `text` in the editor. A file above the ones mirrored is not
    /// followed until it is saved.
    pub fn put(&mut self, path: &Path, text: &str) -> Result<()> {
        let Some(p) = self.below(path) else {
            return Ok(());
        };
        if self.open.get(&p).is_some_and(|t| t == text) {
            return Ok(());
        }
        let folders: Vec<PathBuf> = p.ancestors().skip(1).map(Path::to_path_buf).collect();
        for f in folders.into_iter().rev() {
            if !f.as_os_str().is_empty() && !self.made.contains(&f) {
                let at = self.base.join(&f);
                remove(&at)?;
                std::fs::create_dir_all(&at)?;
                self.made.insert(f.clone());
                self.fill(&f)?;
            }
        }
        // (put in place whole: TeX may be reading the one before)
        self.count += 1;
        let new = self.base.join(format!(".flashtex-{}", self.count));
        std::fs::write(&new, text)?;
        let at = self.base.join(&p);
        if cfg!(windows) || at.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            remove(&at)?;
        }
        std::fs::rename(&new, &at)?;
        self.open.insert(p, text.to_string());
        Ok(())
    }

    /// `path` is closed: TeX reads the file itself again.
    pub fn close(&mut self, path: &Path) -> Result<()> {
        let Some(p) = self.below(path) else {
            return Ok(());
        };
        if self.open.remove(&p).is_some() {
            remove(&self.base.join(&p))?;
            if path.symlink_metadata().is_ok() {
                self.give(&p)?;
            }
        }
        Ok(())
    }

    /// Follows files that were made, moved and deleted in the project.
    pub fn follow(&mut self) -> Result<()> {
        for f in self.made.clone() {
            self.fill(&f)?;
        }
        Ok(())
    }

    /// Has the user's `p` where TeX looks for it.
    fn give(&self, p: &Path) -> Result<()> {
        let (from, at) = (self.top.join(p), self.base.join(p));
        if p != self.main {
            return link(&from, &at);
        }
        std::fs::write(&at, std::fs::read(&from)?)?;
        // (by its time `current` knows it)
        let when = from.metadata()?.modified()?;
        std::fs::File::options()
            .write(true)
            .open(&at)?
            .set_modified(when)
    }

    /// Makes the links of one of the folders made here.
    fn fill(&mut self, folder: &Path) -> Result<()> {
        let (from, to) = (self.top.join(folder), self.base.join(folder));
        let mut names = BTreeSet::new();
        // (a folder that was deleted since is an empty one)
        for e in std::fs::read_dir(&from).into_iter().flatten().flatten() {
            names.insert(e.file_name());
        }
        let ours = |p: &Path| self.made.contains(p) || self.open.contains_key(p);
        for e in std::fs::read_dir(&to)?.flatten() {
            let name = e.file_name();
            if !ours(&folder.join(&name)) && !names.contains(&name) {
                remove(&e.path())?;
            }
        }
        for name in names {
            let at = to.join(&name);
            if ours(&folder.join(&name)) || current(&from.join(&name), &at) {
                continue;
            }
            remove(&at)?;
            // (one that cannot be linked is one TeX does not find)
            let _ = self.give(&folder.join(&name));
        }
        Ok(())
    }
}

/// Whether `at` still gives what is at `from`: a link does; a copy of a file
/// (where links are not to be had) while the times agree.
fn current(from: &Path, at: &Path) -> bool {
    let Ok(m) = at.symlink_metadata() else {
        return false;
    };
    if m.is_symlink() {
        return true;
    }
    let of = |p: &Path| {
        p.metadata()
            .ok()
            .and_then(|m| Some((m.len(), m.modified().ok()?)))
    };
    m.is_file() && of(from) == of(at)
}

fn remove(at: &Path) -> Result<()> {
    match at.symlink_metadata() {
        Err(_) => Ok(()),
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(at),
        Ok(_) => std::fs::remove_file(at).or_else(|e| {
            // (Windows: a link to a folder is removed as one)
            if cfg!(windows) {
                std::fs::remove_dir(at)
            } else {
                Err(e)
            }
        }),
    }
}

#[cfg(unix)]
fn link(from: &Path, at: &Path) -> Result<()> {
    std::os::unix::fs::symlink(from, at)
}

/// Windows lets not everyone make links: then a file is linked hard, else
/// copied, and a folder is made of such files.
#[cfg(not(unix))]
fn link(from: &Path, at: &Path) -> Result<()> {
    let folder = from.is_dir();
    #[cfg(windows)]
    {
        use std::os::windows::fs::{symlink_dir, symlink_file};
        let made = if folder {
            symlink_dir(from, at)
        } else {
            symlink_file(from, at)
        };
        if made.is_ok() {
            return made;
        }
    }
    if !folder {
        return std::fs::hard_link(from, at).or_else(|_| std::fs::copy(from, at).map(|_| ()));
    }
    std::fs::create_dir(at)?;
    for e in std::fs::read_dir(from)?.flatten() {
        if e.file_name() != ".git" {
            let _ = link(&e.path(), &at.join(e.file_name()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorkDir;
    use std::fs::{create_dir_all, read_to_string, write};

    /// A project in a folder, and an empty folder for its mirror.
    fn folders() -> (WorkDir, WorkDir, PathBuf) {
        let (a, b) = (WorkDir::new().unwrap(), WorkDir::new().unwrap());
        let root = a.0.join("work/paper");
        create_dir_all(root.join("ch/deep")).unwrap();
        create_dir_all(a.0.join("work/shared")).unwrap();
        write(root.join("main.tex"), "main").unwrap();
        write(root.join("ch/deep/one.tex"), "one").unwrap();
        write(root.join("ch/two.tex"), "two").unwrap();
        write(a.0.join("work/shared/m.tex"), "macros").unwrap();
        (a, b, root)
    }

    #[test]
    fn it_reads_as_the_project_with_what_is_open() {
        let (a, b, root) = folders();
        let mut m = Mirror::new(&root.join("main.tex"), 1, b.0.clone()).unwrap();
        let here = m.here(&root);
        let read = |p: &str| read_to_string(here.join(p)).ok();
        assert_eq!(read("main.tex").as_deref(), Some("main"));
        assert_eq!(read("../shared/m.tex").as_deref(), Some("macros"));
        let one = root.join("ch/deep/one.tex");
        m.put(&one, "typed").unwrap();
        assert_eq!(read("ch/deep/one.tex").as_deref(), Some("typed"));
        assert_eq!(read("ch/two.tex").as_deref(), Some("two"));
        m.put(&a.0.join("work/shared/m.tex"), "mine").unwrap();
        assert_eq!(read("../shared/m.tex").as_deref(), Some("mine"));
        // A file that is only in the editor.
        m.put(&root.join("new.tex"), "new").unwrap();
        m.follow().unwrap();
        assert_eq!(read("new.tex").as_deref(), Some("new"));
        // The user's files are as they were.
        assert_eq!(read_to_string(&one).unwrap(), "one");
        assert_eq!(
            read_to_string(a.0.join("work/shared/m.tex")).unwrap(),
            "macros"
        );
        assert!(!root.join("new.tex").exists());
        m.close(&one).unwrap();
        m.close(&root.join("new.tex")).unwrap();
        assert_eq!(read("ch/deep/one.tex").as_deref(), Some("one"));
        assert_eq!(read("new.tex"), None);
    }

    #[test]
    fn it_follows_the_folders() {
        let (_a, b, root) = folders();
        let mut m = Mirror::new(&root.join("main.tex"), 0, b.0.clone()).unwrap();
        m.put(&root.join("ch/two.tex"), "typed").unwrap();
        let here = m.here(&root);
        write(root.join("ch/late.tex"), "late").unwrap();
        std::fs::remove_dir_all(root.join("ch/deep")).unwrap();
        std::fs::remove_file(root.join("main.tex")).unwrap();
        m.follow().unwrap();
        assert_eq!(read_to_string(here.join("ch/late.tex")).unwrap(), "late");
        assert_eq!(read_to_string(here.join("ch/two.tex")).unwrap(), "typed");
        assert!(here.join("ch/deep").symlink_metadata().is_err());
        assert!(here.join("main.tex").symlink_metadata().is_err());
        // The folder of an open file is gone: the file is still open.
        std::fs::remove_dir_all(root.join("ch")).unwrap();
        m.follow().unwrap();
        assert_eq!(read_to_string(here.join("ch/two.tex")).unwrap(), "typed");
        assert!(here.join("ch/late.tex").symlink_metadata().is_err());
    }

    #[test]
    fn the_main_file_is_no_link_and_is_followed() {
        let (_a, b, root) = folders();
        let main = root.join("main.tex");
        let mut m = Mirror::new(&main, 0, b.0.clone()).unwrap();
        let here = m.here(&main);
        assert!(!here.is_symlink());
        write(&main, "saved").unwrap();
        m.follow().unwrap();
        assert_eq!(read_to_string(&here).unwrap(), "saved");
        m.put(&main, "typed").unwrap();
        m.follow().unwrap();
        assert_eq!(read_to_string(&here).unwrap(), "typed");
        m.close(&main).unwrap();
        assert!(!here.is_symlink());
        assert_eq!(read_to_string(&here).unwrap(), "saved");
    }

    #[test]
    fn names_go_both_ways() {
        let (a, b, root) = folders();
        let m = Mirror::new(&root.join("main.tex"), 1, b.0.clone()).unwrap();
        let shared = a.0.join("work/shared/m.tex");
        assert_eq!(m.there(Path::new("ch/two.tex")), root.join("ch/two.tex"));
        assert_eq!(m.there(Path::new("./../shared/m.tex")), shared);
        assert_eq!(m.there(&m.here(&shared)), shared);
        let other = Path::new("/usr/share/x.sty");
        assert_eq!(m.there(other), other);
        assert_eq!(m.here(other), other);
    }
}
