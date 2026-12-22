//! A PNG with an alpha channel keeps its colour space: xdvipdfmx's
//! pngimage.c reads `iCCP`, `sRGB` and `cHRM`/`gAMA` whatever the colour
//! type, and puts the alpha in an `/SMask`. TeX Live 2026's xetex +
//! xdvipdfmx writes an RGBA PNG with `iCCP` as `/ColorSpace [/ICCBased n 0
//! R]` and one with `sRGB` + `gAMA` as `/ColorSpace [/CalRGB <<...>>]
//! /Intent /Perceptual`, each with its `/SMask`. The writer gave such PNGs
//! `/DeviceRGB` (xprintlen's and yazd-thesis's figures).
//!
//! The profile is a real one (a macOS screenshot's display profile, from
//! the repository's evidence images): libpng drops a stub `iCCP`, and then
//! xdvipdfmx writes `/DeviceRGB` (measured). The same profile marked
//! version 4.3 is refused at PDF 1.7 ("ICC profile format spec. version
//! 4.3.0 not supported in current PDF version setting"): `/DeviceRGB`
//! (measured; moderncv's signature).

use flashtex_pdf::deflate::zlib_compress;
use flashtex_pdf::reader::{Obj, PdfFile};
use std::path::PathBuf;
use std::process::Command;

/// The body of the first `iCCP` chunk of PNG `data`.
fn iccp_of(data: &[u8]) -> Vec<u8> {
    let mut pos = 8;
    loop {
        let len = u32::from_be_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
        if &data[pos + 4..pos + 8] == b"iCCP" {
            return data[pos + 8..pos + 8 + len].to_vec();
        }
        pos += 12 + len;
    }
}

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

fn chunk(out: &mut Vec<u8>, kind: &[u8], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// A 2x2 RGBA PNG with the given colour chunks.
fn rgba_png(colour: &[(&[u8], Vec<u8>)]) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&2u32.to_be_bytes());
    ihdr.extend_from_slice(&2u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &ihdr);
    for (k, b) in colour {
        chunk(&mut png, k, b);
    }
    let row = [0u8, 255, 0, 0, 128, 255, 0, 0, 128];
    chunk(&mut png, b"IDAT", &zlib_compress(&[row, row].concat()));
    chunk(&mut png, b"IEND", b"");
    png
}

#[test]
fn an_rgba_png_keeps_its_colour_space() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-pngcol-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let shot = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/evidence/mac-shell-math-times-2026-09-12.png");
    let iccp = iccp_of(&std::fs::read(shot).unwrap());
    std::fs::write(dir.join("a.png"), rgba_png(&[(b"iCCP", iccp.clone())])).unwrap();
    let z = iccp.iter().position(|&b| b == 0).unwrap();
    let mut prof = flashtex_pdf::inflate::inflate_zlib(&iccp[z + 2..], 1 << 20).unwrap();
    prof[8..10].copy_from_slice(&[4, 0x30]);
    prof[84..100].fill(0);
    let v43 = [b"x\0\0".as_slice(), &zlib_compress(&prof)].concat();
    std::fs::write(dir.join("c.png"), rgba_png(&[(b"iCCP", v43)])).unwrap();
    std::fs::write(
        dir.join("b.png"),
        rgba_png(&[
            (b"sRGB", vec![0]),
            (b"gAMA", 45455u32.to_be_bytes().to_vec()),
        ]),
    )
    .unwrap();
    std::fs::write(
        dir.join("t.tex"),
        "\\catcode`\\{=1 \\catcode`\\}=2\n\\shipout\\hbox{\\special{pdf:image width 20pt (a.png)}\\special{pdf:image width 20pt (b.png)}\\special{pdf:image width 20pt (c.png)}}\n\\end\n",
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
    // the two images with an /SMask: their colour space's family, /Intent
    let mut got: Vec<(String, Option<String>)> = pdf
        .objects
        .values()
        .filter_map(|o| {
            let d = match o {
                Obj::Stream { dict, .. } => dict,
                _ => return None,
            };
            d.get("SMask")?;
            let cs = match pdf.resolve(d.get("ColorSpace")?) {
                Obj::Array(a) => a.first()?.as_name()?.to_string(),
                Obj::Name(n) => n.clone(),
                _ => return None,
            };
            let intent = d.get("Intent").and_then(Obj::as_name).map(str::to_string);
            Some((cs, intent))
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            ("CalRGB".to_string(), Some("Perceptual".to_string())),
            ("DeviceRGB".to_string(), None),
            ("ICCBased".to_string(), None)
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
