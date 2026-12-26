//! Images whose ICC profiles have the same checksum share one profile
//! stream: pdfcolor.c's `iccp_load_profile` finds a profile it has defined
//! (`compare_iccbased` on `iccp_get_checksum`, the MD5 with the device
//! attributes, rendering intent and profile ID zero) and uses it again.
//! TeX Live 2026's `xetex -ini -no-pdf` + xdvipdfmx (MacTeX, 2026-12-26) on
//! three PNGs, `a` with a real display profile, `b` with the same profile
//! but another rendering intent, `c` with one body byte changed, writes
//! one `[/ICCBased n 0 R]` for `a` and `b` and another for `c`. The writer
//! wrote a profile stream per image (beamertheme-detlevcm's pictures).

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

/// A 2x2 RGBA PNG with `iCCP` chunk body `iccp`.
fn rgba_png(iccp: &[u8]) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&2u32.to_be_bytes());
    ihdr.extend_from_slice(&2u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"iCCP", iccp);
    let row = [0u8, 255, 0, 0, 128, 255, 0, 0, 128];
    chunk(&mut png, b"IDAT", &zlib_compress(&[row, row].concat()));
    chunk(&mut png, b"IEND", b"");
    png
}

#[test]
fn profiles_with_one_checksum_share_a_stream() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-iccshared-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let shot = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs/evidence/mac-shell-math-times-2026-09-12.png");
    let iccp = iccp_of(&std::fs::read(shot).unwrap());
    let z = iccp.iter().position(|&b| b == 0).unwrap();
    let prof = flashtex_pdf::inflate::inflate_zlib(&iccp[z + 2..], 1 << 20).unwrap();
    let pack = |p: &[u8]| [b"x\0\0".as_slice(), &zlib_compress(p)].concat();
    let mut intent = prof.clone();
    intent[67] ^= 1;
    let mut body = prof.clone();
    body[84..100].fill(0);
    *body.last_mut().unwrap() ^= 1;
    std::fs::write(dir.join("a.png"), rgba_png(&iccp)).unwrap();
    std::fs::write(dir.join("b.png"), rgba_png(&pack(&intent))).unwrap();
    std::fs::write(dir.join("c.png"), rgba_png(&pack(&body))).unwrap();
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
    // each image (with its /SMask), in object order: its profile stream
    let profiles: Vec<u32> = pdf
        .objects
        .values()
        .filter_map(|o| {
            let Obj::Stream { dict, .. } = o else {
                return None;
            };
            dict.get("SMask")?;
            match pdf.resolve(dict.get("ColorSpace")?) {
                Obj::Array(a) => match a.as_slice() {
                    [Obj::Name(n), Obj::Ref(r, _)] if n == "ICCBased" => Some(*r),
                    _ => None,
                },
                _ => None,
            }
        })
        .collect();
    assert_eq!(profiles.len(), 3, "{profiles:?}");
    assert_eq!(profiles[0], profiles[1], "{profiles:?}");
    assert_ne!(profiles[0], profiles[2], "{profiles:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
