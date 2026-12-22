//! "SyncTeX written on ..." in batch mode: TeX Live's `xetex` prints it in
//! every interaction mode, where pdfTeX's prints it only above batch mode. The port took the mode as
//! pdfTeX's does and said nothing under `-interaction=batchmode` (review
//! of #2617). Measured with TeX Live 2023's xetex on this INITEX job:
//! "SyncTeX written on u.synctex.gz." in batch and nonstop mode alike. No
//! TeX installation needed.

use std::process::{Command, Stdio};

#[test]
fn batch_mode_says_where_synctex_was_written() {
    let dir = std::env::temp_dir().join(format!(
        "flashtex-xetex-synctex-batch-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("u.tex"),
        "\\catcode`\\{=1 \\catcode`\\}=2 \\shipout\\hbox{\\vrule}\\end\n",
    )
    .unwrap();
    for mode in ["batchmode", "nonstopmode"] {
        let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
            .args([
                "-ini",
                "-synctex=1",
                &format!("-interaction={mode}"),
                "u.tex",
            ])
            .current_dir(&dir)
            .env("FLASHTEX_RESOLVER", "cwd")
            .stdin(Stdio::null())
            .output()
            .expect("run flashtex-xetex");
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            text.contains("SyncTeX written on u.synctex.gz."),
            "{mode}: {text}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(dir.join("u.synctex.gz").exists(), "{mode}: no u.synctex.gz");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
