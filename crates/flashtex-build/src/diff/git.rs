//! `flashtex diff --git REV`: the project as it was at a revision, copied
//! into a private directory without touching the user's repository, index
//! or working tree.
//!
//! Only read-only plumbing runs in the repository: `rev-parse` (the
//! repository's top and the revision, which must name a commit),
//! `ls-tree -r -z` (the commit's files) and `cat-file --batch` (their
//! bytes). The revision is resolved to a commit id first, and a revision
//! that starts with `-` is refused, so it can never be read as an option.
//! The files are written as Git stores them (no export filters or
//! attributes apply); symbolic links are recreated on Unix; submodules
//! are not included.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

fn git(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.arg("-C").arg(dir);
    // No pager, no prompts, no locks: this only reads.
    c.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null());
    c
}

fn run(mut c: Command) -> Result<(bool, Vec<u8>, String), String> {
    let out = c.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            "git not found (--git needs Git on PATH)".to_string()
        } else {
            format!("git: {e}")
        }
    })?;
    Ok((
        out.status.success(),
        out.stdout,
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    ))
}

/// Writes the files of `rev` in the repository holding `root` into `into`,
/// and returns the project's root there (`root`'s place in the repository).
pub fn checkout(rev: &str, root: &Path, into: &Path) -> Result<PathBuf, String> {
    if rev.is_empty() || rev.starts_with('-') || rev.contains('\0') {
        return Err(format!("{rev:?} is not a revision"));
    }
    let mut c = git(root);
    c.args(["rev-parse", "--show-toplevel"]);
    let (ok, out, err) = run(c)?;
    if !ok {
        return Err(format!(
            "{} is not in a Git repository{}",
            root.display(),
            if err.is_empty() {
                String::new()
            } else {
                format!(" ({err})")
            }
        ));
    }
    let top = PathBuf::from(String::from_utf8_lossy(&out).trim().to_string());
    let top_c = std::fs::canonicalize(&top).unwrap_or(top.clone());
    let root_c = std::fs::canonicalize(root).unwrap_or(root.to_path_buf());
    let prefix = root_c
        .strip_prefix(&top_c)
        .map(Path::to_path_buf)
        .map_err(|_| format!("{} is not inside {}", root.display(), top.display()))?;
    let mut c = git(&top_c);
    c.args(["rev-parse", "--verify", "--quiet"])
        .arg(format!("{rev}^{{commit}}"));
    let (ok, out, _) = run(c)?;
    let sha = String::from_utf8_lossy(&out).trim().to_string();
    if !ok || sha.is_empty() || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!(
            "unknown revision {rev:?} (not a commit in {})",
            top.display()
        ));
    }
    let mut c = git(&top_c);
    c.args(["ls-tree", "-r", "-z", "--full-tree", &sha]);
    let (ok, out, err) = run(c)?;
    if !ok {
        return Err(format!("git ls-tree {sha}: {err}"));
    }
    // mode SP type SP object TAB path NUL
    let mut blobs: Vec<(String, PathBuf, bool)> = Vec::new(); // object, path, executable
    let mut links: Vec<(String, PathBuf)> = Vec::new();
    for e in out.split(|&b| b == 0).filter(|e| !e.is_empty()) {
        let Some(tab) = e.iter().position(|&b| b == b'\t') else {
            continue;
        };
        let head = String::from_utf8_lossy(&e[..tab]);
        let mut f = head.split(' ');
        let (Some(mode), Some(kind), Some(obj)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        if kind != "blob" {
            continue; // a submodule
        }
        let Some(path) = safe_path(&e[tab + 1..]) else {
            continue;
        };
        match mode {
            "120000" => links.push((obj.to_string(), path)),
            m => blobs.push((obj.to_string(), path, m == "100755")),
        }
    }
    let all: Vec<(String, PathBuf, bool, bool)> = blobs
        .into_iter()
        .map(|(o, p, x)| (o, p, x, false))
        .chain(links.into_iter().map(|(o, p)| (o, p, false, true)))
        .collect();
    let mut child = git(&top_c)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("git cat-file: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("git cat-file: no stdin")?;
    let requests: Vec<String> = all.iter().map(|(o, ..)| format!("{o}\n")).collect();
    let writer = std::thread::spawn(move || {
        for r in requests {
            if stdin.write_all(r.as_bytes()).is_err() {
                break;
            }
        }
    });
    let mut r = BufReader::with_capacity(
        1 << 16,
        child.stdout.take().ok_or("git cat-file: no stdout")?,
    );
    let mut result = Ok(());
    for (obj, path, exec, link) in &all {
        let mut head = String::new();
        if r.read_line(&mut head).map_err(|e| e.to_string())? == 0 {
            result = Err(format!("git cat-file ended before {obj}"));
            break;
        }
        let mut f = head.trim_end().split(' ');
        let (Some(_), Some(kind), Some(size)) = (f.next(), f.next(), f.next()) else {
            result = Err(format!("git cat-file: {}", head.trim_end()));
            break;
        };
        let size: usize = size
            .parse()
            .map_err(|_| format!("git cat-file: {}", head.trim_end()))?;
        let mut data = vec![0u8; size];
        r.read_exact(&mut data)
            .map_err(|e| format!("git cat-file: {e}"))?;
        let mut nl = [0u8; 1];
        r.read_exact(&mut nl)
            .map_err(|e| format!("git cat-file: {e}"))?;
        if kind != "blob" {
            continue;
        }
        let dest = into.join(path);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        if *link {
            #[cfg(unix)]
            {
                let target = PathBuf::from(String::from_utf8_lossy(&data).into_owned());
                let _ = std::os::unix::fs::symlink(&target, &dest);
            }
            continue;
        }
        std::fs::write(&dest, &data).map_err(|e| format!("{}: {e}", dest.display()))?;
        #[cfg(unix)]
        if *exec {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755));
        }
        #[cfg(not(unix))]
        let _ = exec;
    }
    drop(r);
    let _ = writer.join();
    let _ = child.kill();
    let _ = child.wait();
    result?;
    Ok(into.join(prefix))
}

/// A repository path as a relative path with ordinary components only
/// (Git never stores `..` or an absolute path; a `.git` is skipped too).
fn safe_path(raw: &[u8]) -> Option<PathBuf> {
    let s = std::str::from_utf8(raw).ok()?;
    let p = Path::new(s);
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(n) if n != ".git" => out.push(n),
            _ => return None,
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_kept_inside() {
        assert_eq!(safe_path(b"a/b.tex"), Some(PathBuf::from("a/b.tex")));
        assert_eq!(safe_path(b"../x"), None);
        assert_eq!(safe_path(b"/etc/passwd"), None);
        assert_eq!(safe_path(b"sub/.git/config"), None);
    }

    #[test]
    fn a_revision_is_never_an_option() {
        let e = checkout("--output=/tmp/x", Path::new("."), Path::new("/nonexistent")).unwrap_err();
        assert!(e.contains("is not a revision"), "{e}");
    }
}
