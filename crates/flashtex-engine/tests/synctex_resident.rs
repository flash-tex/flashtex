//! SyncTeX in a resident host (src/synctex.rs: no file is opened there).
//! A document that sets `\synctex=1` got "SyncTeX warning: Synchronization
//! was disabled from the command line with -synctex=0" in the host's
//! terminal: the first page's attempt to open the file failed and turned the
//! controller off, and an off controller warns at the next page once
//! `\synctex` is not 0 (review of #2617). No `-synctex=0` was given. An
//! INITEX job, compiled twice in one `flashtex-host iserve` (the
//! controller's state is the host thread's); no TeX installation needed.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

#[test]
fn a_resident_run_does_not_say_synctex_was_disabled() {
    let dir =
        std::env::temp_dir().join(format!("flashtex-synctex-resident-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\pdfoutput=1 \\synctex=1\n\
         \\shipout\\hbox{\\vrule}\\shipout\\hbox{\\vrule}\\end\n",
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_flashtex-host"))
        .args(["iserve", "--", "-ini", "-interaction=nonstopmode", "t.tex"])
        .current_dir(&dir)
        .env(
            "FLASHTEX_POOL",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("pdftex.pool"),
        )
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("run flashtex-host");
    let mut stdin = child.stdin.take().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |cmd: &str| {
        writeln!(stdin, "{cmd}").unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        line
    };
    for k in 0..2 {
        let r = ask("compile");
        assert!(r.contains("\"status\":0"), "compile {k}: {r}");
        let term = ask("terminal");
        assert!(term.contains("t.pdf (2 pages"), "compile {k}: {term}");
        assert!(!term.contains("SyncTeX warning"), "compile {k}: {term}");
    }
    writeln!(stdin, "quit").unwrap();
    drop(stdin);
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
}
