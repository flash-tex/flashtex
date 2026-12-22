//! Names in an included PDF page: dvipdfmx's `parse_pdf_name` drops a raw
//! byte 0x80-0xFF (its `pn_getc` returns it as a negative `char`) and
//! keeps a `#XX` escape. TeX Live 2026's xetex + xdvipdfmx turns
//! `/BaseFont /Ab<E7><AD>#E9Z,Bold` into `/Ab#E9Z,Bold`. The writer kept
//! the raw bytes and wrote every byte back as its UTF-8 encoding
//! (`#C3#A7#C2#AD#C3#A9`): texproposal's figure, whose fonts are named in
//! raw UTF-8 (`等线,Bold`), is `,Bold` in xdvipdfmx's output.

use flashtex_pdf::reader::{Obj, PdfFile};
use std::process::Command;

fn one_page_pdf() -> Vec<u8> {
    let content = b"0 0 1 rg 10 10 30 20 re f";
    let objs: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 50] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Ab\xe7\xad#E9Z,Bold >>".to_vec(),
        [
            format!("<< /Length {} >>\nstream\n", content.len()).as_bytes(),
            content,
            b"\nendstream",
        ]
        .concat(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

#[test]
fn raw_high_bytes_in_names_are_dropped() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-names-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("n.pdf"), one_page_pdf()).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        "\\catcode`\\{=1 \\catcode`\\}=2\n\\shipout\\hbox{\\special{pdf:image (n.pdf)}}\n\\end\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let bytes = std::fs::read(dir.join("t.pdf")).unwrap_or_else(|_| {
        panic!("no PDF: {}", String::from_utf8_lossy(&out.stdout));
    });
    let pdf = PdfFile::parse(&bytes).unwrap();
    let names: Vec<String> = pdf
        .objects
        .values()
        .filter_map(|o| o.as_dict()?.get("BaseFont").cloned())
        .filter_map(|o| match o {
            Obj::Name(n) => Some(n),
            _ => None,
        })
        .collect();
    assert_eq!(names, ["Ab\u{e9}Z,Bold"]);
    let _ = std::fs::remove_dir_all(&dir);
}
