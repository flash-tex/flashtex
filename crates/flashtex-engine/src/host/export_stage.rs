//! Where an export runs (#2700): a copy of the output directory, so that
//! the export's `.log`, `.aux` and PDF never overwrite the files the
//! resident engine's checkpoints hold. Writing over them (#1294) made the
//! next compile after every export a cold one from page 1 in Classic (23 s
//! for one character in a 1152-page book), and one from S₀ in Unicode mode
//! ("main.log was changed by another program").
//!
//! Shared by both hosts: Classic's `server::start_export` and Unicode
//! mode's (`flashtex-host-unicode`, crates/flashtex-xetex/src/host).

use std::path::{Path, PathBuf};

/// `out_dir`, absolute: relative to `root` when it is relative.
pub fn absolute_out_dir(root: &Path, out_dir: &Path) -> PathBuf {
    if out_dir.is_absolute() {
        out_dir.to_path_buf()
    } else {
        root.join(out_dir)
    }
}

/// The output directory is the project directory itself (`root`), compared
/// as the file system resolves them.
pub fn out_is_root(root: &Path, out_dir: &Path) -> bool {
    let canon = |p: &Path| std::fs::canonicalize(p).ok();
    let out = canon(&absolute_out_dir(root, out_dir));
    out.is_some() && out == canon(root)
}

/// The export's directory for the output directory `out_dir` of a project
/// in `root`: its sibling `<out>.export`. None when the output directory is
/// the project itself (the copy would copy the project): that export runs
/// in place, as before #2700.
pub fn staging_dir(root: &Path, out_dir: &Path) -> Option<PathBuf> {
    if out_is_root(root, out_dir) {
        return None;
    }
    let out = absolute_out_dir(root, out_dir);
    let name = out.file_name()?.to_str()?;
    Some(out.with_file_name(format!("{name}.export")))
}

/// Makes `staging` a copy of `out` without the job's own run outputs
/// (`<job>.pdf`, `.log`, `.synctex.gz`): the export reads the `.aux`,
/// `.toc`, `.bbl` and every other file the resident runs wrote, as it did
/// in `out`, and writes its own. What an earlier export left is removed
/// first (a chapter's `.aux` the document no longer includes). Copies, not
/// links: the export truncates the files it writes, and a link would write
/// through to the resident's.
pub fn stage(out: &Path, staging: &Path, jobname: &str) -> std::io::Result<()> {
    if staging.exists() {
        for e in std::fs::read_dir(staging)? {
            let p = e?.path();
            if p.is_dir() && !p.is_symlink() {
                std::fs::remove_dir_all(&p)?;
            } else {
                std::fs::remove_file(&p)?;
            }
        }
    } else {
        std::fs::create_dir_all(staging)?;
    }
    let skip: Vec<String> = ["pdf", "log", "synctex.gz", "synctex"]
        .iter()
        .map(|ext| format!("{jobname}.{ext}"))
        .collect();
    fn copy_tree(from: &Path, to: &Path, skip: &[String], top: bool) -> std::io::Result<()> {
        for e in std::fs::read_dir(from)? {
            let e = e?;
            let name = e.file_name();
            if top && skip.iter().any(|s| name.to_str() == Some(s.as_str())) {
                continue;
            }
            let (src, dst) = (e.path(), to.join(&name));
            let ty = e.file_type()?;
            if ty.is_dir() {
                std::fs::create_dir_all(&dst)?;
                copy_tree(&src, &dst, skip, false)?;
            } else if ty.is_file() {
                std::fs::copy(&src, &dst)?;
            }
        }
        Ok(())
    }
    copy_tree(out, staging, &skip, true)
}

/// The PDF an export wrote at `pdf`, if it is there to its end (`%%EOF`).
/// The engine writes it page by page, so one that crashed, was killed or met
/// a full disk leaves the first part of a PDF: a client given that would put
/// it in place of the user's last good one.
pub fn whole_pdf(pdf: PathBuf) -> Option<PathBuf> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(&pdf).ok()?;
    let len = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(len.saturating_sub(1024))).ok()?;
    let mut end = Vec::new();
    f.read_to_end(&mut end).ok()?;
    end.windows(5).any(|w| w == b"%%EOF").then_some(pdf)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Half a PDF (the engine was killed) is no PDF.
    #[test]
    fn half_a_pdf_is_not_an_exports_pdf() {
        let dir = std::env::temp_dir().join(format!("flashtex-whole-pdf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pdf = dir.join("main.pdf");
        let mut whole = b"%PDF-1.7\n".to_vec();
        whole.resize(5000, b'x');
        whole.extend(b"\nstartxref\n4000\n%%EOF\n");
        assert_eq!(whole_pdf(pdf.clone()), None); // none written
        for (bytes, ok) in [(&whole[..], true), (&whole[..4000], false), (&[], false)] {
            std::fs::write(&pdf, bytes).unwrap();
            assert_eq!(whole_pdf(pdf.clone()).is_some(), ok);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The staging directory is `<out>.export` beside the output directory
    /// (a relative one taken from the project), none for the project
    /// itself; the copy leaves out the job's PDF, log and SyncTeX at the
    /// top only, and drops what an earlier export left.
    #[test]
    fn stages_a_copy_beside_the_output_directory() {
        let base =
            std::env::temp_dir().join(format!("flashtex-export-stage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (root, out) = (base.join("proj"), base.join("proj/out"));
        std::fs::create_dir_all(out.join("chapters")).unwrap();
        assert_eq!(staging_dir(&root, &root), None);
        assert_eq!(staging_dir(&root, &root.join(".")), None);
        assert_eq!(staging_dir(&root, &out), Some(base.join("proj/out.export")));
        assert_eq!(
            staging_dir(&root, Path::new("out")),
            Some(base.join("proj/out.export"))
        );
        for f in [
            "main.aux",
            "main.toc",
            "main.pdf",
            "main.log",
            "main.synctex.gz",
            "other.log",
        ] {
            std::fs::write(out.join(f), f).unwrap();
        }
        std::fs::write(out.join("chapters/main.pdf"), "x").unwrap();
        let staging = staging_dir(&root, &out).unwrap();
        std::fs::create_dir_all(staging.join("gone")).unwrap();
        std::fs::write(staging.join("gone.aux"), "").unwrap();
        stage(&out, &staging, "main").unwrap();
        let mut names: Vec<String> = std::fs::read_dir(&staging)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["chapters", "main.aux", "main.toc", "other.log"]);
        assert!(staging.join("chapters/main.pdf").is_file());
        assert_eq!(
            std::fs::read(staging.join("main.aux")).unwrap(),
            b"main.aux"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
