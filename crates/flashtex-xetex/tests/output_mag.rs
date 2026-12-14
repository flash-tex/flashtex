//! `\mag` in PDF mode, as xdvipdfmx applies it: DVI positions are read
//! without it and the whole page is magnified by the content's first `cm`
//! (`pdf_doc_begin_page(dvi_tell_mag(), ...)`), so glyphs, rules and
//! pictures all scale; `pdf:pagesize` lengths are magnified; an
//! annotation's `width`/`height`/`depth` is magnified once by the special
//! and once more by the page. TeX Live 2026's xetex + xdvipdfmx on this
//! input writes `/MediaBox [0 0 597.76 398.51]`, `q 2 0 0 2 72 326.506 cm
//! ... q 10.461 -13.27 19.925 8.13 re f Q q 29.88792 0 0 29.88792 30.386
//! -10.122 cm /Im0 Do Q Q` and `/Rect [132.772 302.276 172.623 326.187]`.
//! The writer magnified positions only: the picture came out half its
//! size, the page unmagnified (powerdot-tuliplab, `\mag 2000`).

use flashtex_pdf::reader::{Obj, PdfFile};
use std::path::PathBuf;
use std::process::Command;

const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\mag=2000
\font\x="[lmmono10-regular.otf]" at 10pt
\shipout\vbox{\special{pdf:pagesize width 300pt height 200pt}\hbox{\x AB\vrule width 20pt height 5pt\special{pdf:image width 30pt (p.png)}\special{pdf:ann width 10pt height 5pt depth 1pt <</Type/Annot/Subtype/Link/Border[0 0 0]/A<</S/URI/URI(y)>>>>}}}
\end
"#;

fn crc32(b: &[u8]) -> u32 {
    let mut c = !0u32;
    for &x in b {
        c ^= x as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

/// A 2x2 RGB PNG.
fn png() -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], body: &[u8]| {
        out.extend_from_slice(&(body.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&2u32.to_be_bytes());
    ihdr.extend_from_slice(&2u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    let row = [0u8, 255, 0, 0, 0, 0, 255];
    chunk(
        b"IDAT",
        &flashtex_pdf::deflate::zlib_compress(&[row, row].concat()),
    );
    chunk(b"IEND", b"");
    out
}

/// The CTM at the first `Do`, and every `re f` rectangle in page space.
fn scan(content: &str) -> (Option<[f64; 6]>, Vec<[f64; 4]>) {
    let mul = |m: [f64; 6], n: [f64; 6]| {
        [
            m[0] * n[0] + m[1] * n[2],
            m[0] * n[1] + m[1] * n[3],
            m[2] * n[0] + m[3] * n[2],
            m[2] * n[1] + m[3] * n[3],
            m[4] * n[0] + m[5] * n[2] + n[4],
            m[4] * n[1] + m[5] * n[3] + n[5],
        ]
    };
    let mut ctm = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut stack = Vec::new();
    let mut nums: Vec<f64> = Vec::new();
    let mut at_do = None;
    let mut rects = Vec::new();
    let mut last_re: Option<[f64; 4]> = None;
    for w in content.split_whitespace() {
        match w {
            "q" => stack.push(ctm),
            "Q" => ctm = stack.pop().unwrap_or(ctm),
            "cm" if nums.len() >= 6 => {
                let n = &nums[nums.len() - 6..];
                ctm = mul([n[0], n[1], n[2], n[3], n[4], n[5]], ctm);
            }
            "re" if nums.len() >= 4 => {
                let n = &nums[nums.len() - 4..];
                // corners through the CTM (no rotation here)
                last_re = Some([
                    ctm[0] * n[0] + ctm[4],
                    ctm[3] * n[1] + ctm[5],
                    ctm[0] * n[2],
                    ctm[3] * n[3],
                ]);
            }
            "f" => rects.extend(last_re.take()),
            "Do" if at_do.is_none() => at_do = Some(ctm),
            _ => {}
        }
        match w.parse::<f64>() {
            Ok(v) => nums.push(v),
            Err(_) => nums.clear(),
        }
    }
    (at_do, rects)
}

fn near(a: &[f64], b: &[f64], tol: f64) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tol)
}

#[test]
fn mag_magnifies_the_page_as_xdvipdfmx_does() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-mag-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let font =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/mac/Fonts/lmmono10-regular.otf");
    std::fs::copy(&font, dir.join("lmmono10-regular.otf")).unwrap();
    std::fs::write(dir.join("p.png"), png()).unwrap();
    std::fs::write(dir.join("m.tex"), INPUT).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .args(["-ini", "-interaction=nonstopmode", "m.tex"])
        .output()
        .expect("run flashtex-xetex");
    let bytes = std::fs::read(dir.join("m.pdf")).unwrap_or_else(|_| {
        panic!("no PDF: {}", String::from_utf8_lossy(&out.stdout));
    });
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    let nums = |o: &Obj| -> Vec<f64> {
        match pdf.resolve(o) {
            Obj::Array(a) => a
                .iter()
                .filter_map(|x| pdf.resolve(x).as_number()?.parse().ok())
                .collect(),
            _ => vec![],
        }
    };
    let media = nums(pdf.page_attr(pages[0], "MediaBox").expect("MediaBox"));
    assert!(
        near(&media, &[0.0, 0.0, 597.76, 398.51], 0.005),
        "MediaBox {media:?}"
    );
    let content = String::from_utf8(pdf.page_content(pages[0]).unwrap()).unwrap();
    let (at_do, rects) = scan(&content);
    let m = at_do.expect("the picture");
    assert!(
        near(&m, &[59.77584, 0.0, 0.0, 59.77584, 132.772, 306.262], 0.002),
        "picture at {m:?}\n{content}"
    );
    // the rule: [92.922 299.966] 39.85 x 16.26
    assert!(
        rects
            .iter()
            .any(|r| near(r, &[92.922, 299.966, 39.85, 16.26], 0.005)),
        "rule {rects:?}\n{content}"
    );
    let rect = pdf
        .objects
        .values()
        .find_map(|o| o.as_dict()?.get("Rect").cloned())
        .map(|r| nums(&r))
        .expect("the annotation");
    assert!(
        near(&rect, &[132.772, 302.276, 172.623, 326.187], 0.005),
        "Rect {rect:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A `true` length in `pdf:pagesize` is divided by `\mag` before the
/// special's lengths are magnified (dvi.c's `scan_special`:
/// `dpx_util_read_length(&tmp, dvi_tell_mag(), ..)`, then `tmp *
/// dvi_tell_mag()`), so it is the size it says. TeX Live 2026's xetex +
/// xdvipdfmx at `\mag=2000` on `width 300truept height 400truept`:
/// `/MediaBox [0 0 298.88 398.51]`.
#[test]
fn a_true_pagesize_is_not_magnified() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-magtrue-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        "\\catcode`\\{=1 \\catcode`\\}=2\n\\mag=2000\n\\shipout\\hbox{\\special{pdf:pagesize width 300truept height 400truept}\\vrule width 10pt height 10pt}\n\\end\n",
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let pdf = PdfFile::parse(&std::fs::read(dir.join("t.pdf")).expect("a PDF")).unwrap();
    let pages = pdf.pages().unwrap();
    let media: Vec<f64> = match pdf.resolve(pdf.page_attr(pages[0], "MediaBox").unwrap()) {
        Obj::Array(a) => a
            .iter()
            .filter_map(|x| pdf.resolve(x).as_number()?.parse().ok())
            .collect(),
        _ => vec![],
    };
    assert!(
        near(&media, &[0.0, 0.0, 298.88, 398.51], 0.005),
        "MediaBox {media:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
