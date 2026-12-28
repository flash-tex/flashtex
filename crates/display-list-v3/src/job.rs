//! The name TeX gives the run of a main file (`\jobname`), and so its
//! output files: the client that asks for a run and the host that makes it
//! must agree on it. The Mac app's copy is `DL3CompileRequest.jobName`.

use std::path::Path;

/// `\jobname` for the main file `main` (relative to `root`), as `pdflatex
/// main` has it (web2c's `start_input`): the name of the file it opens
/// without its last extension. For a name that does not end in `.tex` TeX
/// opens `<name>.tex` when there is one: `crop.dtx` is the job `crop`, and
/// `crop.dtx` where `crop.dtx.tex` lies beside it. A name that is all
/// extension (`.tex`) stays whole: no file could be named after nothing.
pub fn job_name(root: &Path, main: &str) -> String {
    let name = main.rsplit('/').next().unwrap_or(main);
    if !name.ends_with(".tex") && root.join(format!("{main}.tex")).is_file() {
        return name.to_string();
    }
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].to_string(),
        _ => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::job_name;

    /// What TeX Live 2026's `pdflatex <file>` typed for `\jobname` (without
    /// the quotes it puts round a space) and called its files; the last two
    /// it stops on (it writes no dotfile). The app's test has the same list.
    #[test]
    fn a_job_is_named_as_pdflatex_names_it() {
        let dir = std::env::temp_dir().join(format!("flashtex-job-name-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for (beside, main, job) in [
            ("", "crop.dtx", "crop"),
            ("", "notes.txt", "notes"),
            ("", "a.b.tex", "a.b"),
            ("a.b.tex", "a.b", "a.b"),
            ("", "a.b", "a"),
            ("crop.dtx.tex", "crop.dtx", "crop.dtx"),
            ("", "my doc.tex", "my doc"),
            ("", "my doc.v1.dtx", "my doc.v1"),
            ("", "plain", "plain"),
            ("plain.tex", "plain", "plain"),
            ("", "x.", "x"),
            ("", "X.TEX", "X"),
            ("", "my.textbook.tex", "my.textbook"),
            ("", "sub/crop.v2.dtx", "crop.v2"),
            ("", ".hid.tex", ".hid"),
            ("", ".tex", ".tex"),
        ] {
            if !beside.is_empty() {
                std::fs::write(dir.join(beside), "").unwrap();
            }
            assert_eq!(job_name(&dir, main), job, "{main} beside {beside:?}");
            if !beside.is_empty() {
                std::fs::remove_file(dir.join(beside)).unwrap();
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
