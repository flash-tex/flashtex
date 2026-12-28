//! Files an earlier session left ending in NULs.
//!
//! Until 27 December 2026 a stopped compile could leave an auxiliary file
//! (`main.out`) lengthened with NULs (`system::write_whole`). TeX stops on
//! them ("invalid character"), before it writes the file again, so the
//! document had no pages at any later compile, in any later session. Such a
//! file is removed when the document is opened: LaTeX goes on without it
//! and writes it again.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Not written by a TeX run as text: its outputs with bytes of their own,
/// and what an author writes (`crop.dtx` and `crop.ins` of the job `crop`).
const LEFT_ALONE: &[&str] = &[
    "pdf", "gz", "synctex", "dvi", "xdv", "fmt", "tex", "ltx", "bib", "sty", "cls", "dtx", "ins",
    "clo", "def", "cfg", "fd", "bst",
];

/// Remove the damaged files of the document in `root` from its output
/// directory, and return them: only `<jobname>.*` and `*.aux` (an
/// `\include`d file's), there and in its folders. Nothing where the output
/// directory is the project's own or holds it: an author's files are there.
pub fn remove_damaged(root: &Path, out_dir: &Path, jobname: &str) -> Vec<PathBuf> {
    let out = super::export_stage::absolute_out_dir(root, out_dir);
    let (Ok(out), Ok(root)) = (out.canonicalize(), root.canonicalize()) else {
        return vec![];
    };
    if root.starts_with(&out) {
        return vec![];
    }
    let mut gone = vec![];
    let mut folders = vec![out];
    while let Some(d) = folders.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let (p, Ok(kind)) = (e.path(), e.file_type()) else {
                continue;
            };
            if kind.is_dir() {
                folders.push(p);
            } else if kind.is_file()
                && a_runs_own(&p, jobname)
                && ends_in_nul(&p).unwrap_or(false)
                && std::fs::remove_file(&p).is_ok()
            {
                eprintln!("flashtex-host: removed {}: it ended in NULs", p.display());
                gone.push(p);
            }
        }
    }
    gone
}

fn a_runs_own(p: &Path, jobname: &str) -> bool {
    let (Some(name), Some(ext)) = (
        p.file_name().and_then(|n| n.to_str()),
        p.extension().and_then(|e| e.to_str()),
    ) else {
        return false;
    };
    let the_jobs = name
        .strip_prefix(jobname)
        .is_some_and(|rest| rest.starts_with('.'));
    ext == "aux" || (the_jobs && !LEFT_ALONE.contains(&ext))
}

/// TeX writes a NUL as `^^@`, so none of its text files ends in one.
fn ends_in_nul(p: &Path) -> std::io::Result<bool> {
    let mut f = std::fs::File::open(p)?;
    if f.metadata()?.len() == 0 {
        return Ok(false);
    }
    f.seek(SeekFrom::End(-1))?;
    let mut last = [1];
    f.read_exact(&mut last)?;
    Ok(last == [0])
}

#[cfg(test)]
mod tests {
    use super::remove_damaged;

    #[test]
    fn only_the_runs_own_damaged_files_go() {
        let root = std::env::temp_dir().join(format!("flashtex-damaged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let out = root.join("out");
        std::fs::create_dir_all(out.join("chapters")).unwrap();
        let put = |p: &str, b: &[u8]| std::fs::write(root.join(p), b).unwrap();
        let bad = b"\\BOOKMARK\n\0\0\0";
        let left = [
            "main.out",
            "chapters/one.aux",
            "out/main.pdf",
            "out/main.tex",
            "out/main.dtx",
            "out/main.ins",
            "out/notes.txt",
        ];
        std::fs::create_dir_all(root.join("chapters")).unwrap();
        for p in left.iter().chain(&["out/main.out", "out/chapters/one.aux"]) {
            put(p, bad);
        }
        put("out/main.toc", b"\\contentsline\n");
        put("out/main.idx", b"");

        // the project's own folder: nothing there is taken for the run's
        assert!(remove_damaged(&root, &root, "main").is_empty());
        let mut gone = remove_damaged(&root, &out, "main");
        gone.sort();
        let out = out.canonicalize().unwrap();
        assert_eq!(gone, [out.join("chapters/one.aux"), out.join("main.out")]);
        for p in left.iter().chain(&["out/main.toc", "out/main.idx"]) {
            assert!(root.join(p).exists(), "{p}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
