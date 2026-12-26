//! dvips's `PSfile=` special (graphicx's `xetex.def` writes it for an
//! `.eps` file): xdvipdfmx converts the EPS file to PDF with
//! `dvipdfmx.cfg`'s `D` command (Ghostscript) and places the converted
//! page as the special's `llx lly urx ury rwi` say. TeX Live 2026's xetex +
//! xdvipdfmx on this input draws the converted page as a form under
//! `1 0 0 1 72 720 cm` then `2 0 0 2 -20 -40 cm` (measured): the 20 bp
//! wide box scaled to 40 bp, its corner (10, 20) at the reference point.
//! The writer had reported the special as unknown and drawn nothing.
//!
//! Needs Ghostscript (`gs`); without it the test says so and passes (the
//! MetaPost picture's test needs none).

use flashtex_pdf::reader::PdfFile;
use std::process::Command;

const INPUT: &str = r#"\catcode`\{=1 \catcode`\}=2
\pdfpagewidth=612bp \pdfpageheight=792bp
\shipout\hbox{\special{PSfile="r.eps" llx=10 lly=20 urx=30 ury=30 rwi=400}}
\end
"#;

const EPS: &str = "%!PS-Adobe-3.0 EPSF-3.0
%%BoundingBox: 10 20 30 30
%%EndComments
1 0 0 setrgbcolor
10 20 20 10 rectfill
showpage
%%EOF
";

/// TeX Live 2026's `dvipdfmx.cfg` `D` line.
const CFG: &str = "D  \"rungs -q -dSAFER -dNOPAUSE -dBATCH -dEPSCrop -sPAPERSIZE=a0 -sDEVICE=pdfwrite -dCompatibilityLevel=%v -dAutoFilterGrayImages=false -dGrayImageFilter=/FlateEncode -dAutoFilterColorImages=false -dColorImageFilter=/FlateEncode -dAutoRotatePages=/None -sOutputFile='%o' -- '%i'\"\n";

fn have_gs() -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|d| d.join("gs"))
        .chain(["/usr/local/bin/gs", "/opt/homebrew/bin/gs"].map(std::path::PathBuf::from))
        .any(|p| p.is_file())
}

/// The CTM at the content's first `Do`, through `q`, `Q` and `cm`.
fn ctm_at_do(content: &str) -> Option<[f64; 6]> {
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
    for w in content.split_whitespace() {
        match w {
            "q" => stack.push(ctm),
            "Q" => ctm = stack.pop()?,
            "cm" if nums.len() >= 6 => {
                let n = &nums[nums.len() - 6..];
                ctm = mul([n[0], n[1], n[2], n[3], n[4], n[5]], ctm);
            }
            "Do" => return Some(ctm),
            _ => {}
        }
        match w.parse::<f64>() {
            Ok(v) => nums.push(v),
            Err(_) => nums.clear(),
        }
    }
    None
}

#[test]
fn psfile_is_converted_and_placed_as_xdvipdfmx_places_it() {
    if !have_gs() {
        eprintln!("skipped: no Ghostscript (gs)");
        return;
    }
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-psfile-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("cfg/dvipdfmx")).unwrap();
    std::fs::write(dir.join("t.tex"), INPUT).unwrap();
    std::fs::write(dir.join("r.eps"), EPS).unwrap();
    std::fs::write(dir.join("cfg/dvipdfmx/dvipdfmx.cfg"), CFG).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .env("TEXMFDIST", dir.join("cfg"))
        .env_remove("TEXMFCONFIG")
        .env_remove("TEXMFSYSCONFIG")
        .args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!stdout.contains("unknown special"), "{stdout}");
    let bytes = std::fs::read(dir.join("t.pdf")).unwrap();
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    let content = String::from_utf8(pdf.page_content(pages[0]).unwrap()).unwrap();
    let m = ctm_at_do(&content).unwrap_or_else(|| panic!("no form drawn: {content}\n{stdout}"));
    let want = [2.0, 0.0, 0.0, 2.0, 52.0, 680.0];
    assert!(
        m.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3),
        "{m:?} vs {want:?}: {content}"
    );
    assert!(
        bytes.windows(5).any(|w| w == b"/Form"),
        "the page is a form"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A MetaPost picture (`.mps`: xetex.def writes `PSfile=` for it too) is
/// one xdvipdfmx draws itself (pdfximage.c's `check_for_mp`, mpost.c's
/// `mps_include_page`), in the picture's own coordinates, not converted by
/// Ghostscript (whose `-dEPSCrop` would move it to the origin). TeX Live
/// 2026's xetex + xdvipdfmx (`-z 0`, MacTeX 2026, 2026-12-25) on this
/// input: the form `/BBox [10 20 30 30]`, its stream ` 0 G 0 g 1 0 0 RG 1 0
/// 0 rg n 10 20 20 10 re f`, drawn under `1 0 0 1 72 720 cm` then `2 0 0 2
/// -20 -40 cm`. The writer used to refuse the picture and draw nothing.
#[test]
fn a_metapost_picture_is_drawn_as_xdvipdfmx_draws_it() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-mps-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.tex"), INPUT.replace("r.eps", "r.mps")).unwrap();
    std::fs::write(
        dir.join("r.mps"),
        "%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 10 20 30 30\n%%Creator: MetaPost 2.02\n\
         %%EndComments\n1 0 0 setrgbcolor\n\
         newpath 10 20 moveto 30 20 lineto 30 30 lineto 10 30 lineto closepath fill\n\
         showpage\n%%EOF\n",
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
    let stdout = String::from_utf8_lossy(&out.stdout);
    let bytes = std::fs::read(dir.join("t.pdf")).unwrap();
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    let content = String::from_utf8(pdf.page_content(pages[0]).unwrap()).unwrap();
    assert_eq!(
        ctm_at_do(&content),
        Some([2.0, 0.0, 0.0, 2.0, 52.0, 680.0]),
        "{content}\n{stdout}"
    );
    let res = pdf
        .page_attr(pages[0], "Resources")
        .and_then(|o| o.as_dict())
        .expect("resources");
    let xo = pdf
        .get(res, "XObject")
        .and_then(|o| o.as_dict())
        .expect("XObject");
    let f = xo.values().next().expect("the form");
    let d = pdf.resolve(f).as_dict().unwrap();
    let bbox: Vec<f64> = pdf
        .get(d, "BBox")
        .and_then(|o| o.as_array())
        .unwrap()
        .iter()
        .map(|v| v.as_number().unwrap().parse().unwrap())
        .collect();
    assert_eq!(bbox, [10.0, 20.0, 30.0, 30.0]);
    let data = String::from_utf8(pdf.decode_stream(f).unwrap()).unwrap();
    assert_eq!(
        data.trim_end(),
        " 0 G 0 g 1 0 0 RG 1 0 0 rg n 10 20 20 10 re f"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The PDF version is the first page's, read before the page (dvi.c's
/// prescan of page 0), for the writer and for Ghostscript alike: a
/// `pdf:minorversion 4` after the picture on page 1 is the
/// `-dCompatibilityLevel` of its conversion, and page 2's
/// `pdf:minorversion 5` changes nothing. TeX Live 2026 (xetex -ini +
/// xdvipdfmx, gs 10.08.1, 2026-12-25) writes `%PDF-1.4`, and the form's
/// content names Ghostscript's PDF 1.4 resources, `/R7 cs /R10 scn` (at
/// 1.7, `/R8 cs /R11 scn`). The writer set the version special by special,
/// so the picture was converted at 1.7 and page 2 made the file 1.5.
#[test]
fn the_first_pages_version_is_ghostscripts_and_the_files() {
    if !have_gs() {
        eprintln!("skipped: no Ghostscript (gs)");
        return;
    }
    const SHADED: &str = "%!PS-Adobe-3.0 EPSF-3.0
%%BoundingBox: 0 0 20 10
%%EndComments
<< /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 20 0] /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> shfill
showpage
%%EOF
";
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-psver-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("cfg/dvipdfmx")).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        r#"\catcode`\{=1 \catcode`\}=2
\pdfpagewidth=612bp \pdfpageheight=792bp
\shipout\hbox{\special{PSfile="r.eps" llx=0 lly=0 urx=20 ury=10 rwi=200}\special{pdf:minorversion 4}}
\shipout\hbox{\special{pdf:minorversion 5}}
\end
"#,
    )
    .unwrap();
    std::fs::write(dir.join("r.eps"), SHADED).unwrap();
    std::fs::write(dir.join("cfg/dvipdfmx/dvipdfmx.cfg"), CFG).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .env("TEXMFDIST", dir.join("cfg"))
        .env_remove("TEXMFCONFIG")
        .env_remove("TEXMFSYSCONFIG")
        .args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let bytes = std::fs::read(dir.join("t.pdf")).unwrap();
    assert!(bytes.starts_with(b"%PDF-1.4\n"), "{stdout}");
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    let forms: Vec<String> = pdf
        .page_attr(pages[0], "Resources")
        .and_then(|r| r.as_dict())
        .and_then(|r| pdf.get(r, "XObject"))
        .and_then(|x| x.as_dict())
        .map(|x| {
            x.values()
                .map(|o| String::from_utf8_lossy(&pdf.decode_stream(o).unwrap()).into_owned())
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(forms.len(), 1, "{stdout}");
    assert!(forms[0].contains("/R7 cs\n/R10 scn\n"), "{}", forms[0]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A MetaPost picture is one form for each name, page and box, as
/// `pdf_ximage_findresource` finds it, drawn in the colour its first load
/// grabbed: `mps_include_page` runs once, between `pdf_doc_begin_grabbing`
/// and `pdf_doc_end_grabbing`, which writes the colour stack's top into
/// the page again before the picture is placed. TeX Live 2026's xetex +
/// xdvipdfmx (`-z 0`, MacTeX 2026, 2026-12-25) on this input: one form,
/// blue, drawn three times (the `pdf:image` of the same name too). The
/// writer converted the picture at each load in the colour of the moment:
/// a second form, black, and no write after the first load.
#[test]
fn a_metapost_picture_is_one_form_in_its_first_loads_colour() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-mps1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        r#"\catcode`\{=1 \catcode`\}=2
\pdfpagewidth=612bp \pdfpageheight=792bp
\shipout\hbox{\special{color push rgb 0 0 1}\special{PSfile="r.mps" llx=10 lly=20 urx=30 ury=30 rwi=400}\special{color pop}\special{PSfile="r.mps" llx=10 lly=20 urx=30 ury=30 rwi=200}\special{pdf:image width 20bp (r.mps)}}
\end
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("r.mps"),
        "%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 10 20 30 30\n%%Creator: MetaPost 2.02\n\
         %%EndComments\n\
         newpath 10 20 moveto 30 20 lineto 30 30 lineto 10 30 lineto closepath fill\n\
         showpage\n%%EOF\n",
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
    let stdout = String::from_utf8_lossy(&out.stdout);
    let bytes = std::fs::read(dir.join("t.pdf")).unwrap();
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    let content = String::from_utf8(pdf.page_content(pages[0]).unwrap()).unwrap();
    assert_eq!(
        content,
        concat!(
            " q 1 0 0 1 72 720 cm 0 G 0 g 0 0 1 RG 0 0 1 rg 0 0 1 RG 0 0 1 rg",
            " q 2 0 0 2 -20 -40 cm /Fm0 Do Q 0 G 0 g q 1 0 0 1 -10 -20 cm /Fm0 Do Q",
            " q /Fm0 Do Q Q\n"
        ),
        "{stdout}"
    );
    let res = pdf
        .page_attr(pages[0], "Resources")
        .and_then(|o| o.as_dict())
        .expect("resources");
    let xo = pdf
        .get(res, "XObject")
        .and_then(|o| o.as_dict())
        .expect("XObject");
    assert_eq!(xo.len(), 1, "one form");
    let f = xo.values().next().expect("the form");
    let data = String::from_utf8(pdf.decode_stream(f).unwrap()).unwrap();
    assert_eq!(data.trim_end(), " 0 0 1 RG 0 0 1 rg n 10 20 20 10 re f");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `skip_prolog` skips the picture's prolog only up to `%%EndProlog`: a
/// `%%Page:` before any stops the search and the whole file is read
/// (`*start = save`). TeX Live 2026's xetex + xdvipdfmx (`-z 0`, MacTeX
/// 2026, 2026-12-25) on this input: both triangles in the form. The writer
/// skipped to the `%%Page:` line and drew only the second.
#[test]
fn a_metapost_picture_without_endprolog_is_read_from_its_start() {
    let dir = std::env::temp_dir().join(format!("flashtex-xetex-mps2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("t.tex"),
        r#"\catcode`\{=1 \catcode`\}=2
\pdfpagewidth=612bp \pdfpageheight=792bp
\shipout\hbox{\special{PSfile="r.mps" llx=0 lly=0 urx=10 ury=10 rwi=100}}
\end
"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("r.mps"),
        "%!PS\n%%BoundingBox: 0 0 10 10\n%%Creator: MetaPost\n\
         newpath 0 0 moveto 5 0 lineto 5 5 lineto closepath fill\n\
         %%Page: 1 1\n\
         newpath 0 0 moveto 10 0 lineto 10 10 lineto closepath fill\n\
         showpage\n%%EOF\n",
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
    let stdout = String::from_utf8_lossy(&out.stdout);
    let bytes = std::fs::read(dir.join("t.pdf")).unwrap();
    let pdf = PdfFile::parse(&bytes).unwrap();
    let pages = pdf.pages().unwrap();
    let res = pdf
        .page_attr(pages[0], "Resources")
        .and_then(|o| o.as_dict())
        .expect("resources");
    let xo = pdf
        .get(res, "XObject")
        .and_then(|o| o.as_dict())
        .expect("XObject");
    let f = xo.values().next().expect("the form");
    let data = String::from_utf8(pdf.decode_stream(f).unwrap()).unwrap();
    assert_eq!(
        data.trim_end(),
        " 0 G 0 g n 0 0 m 5 0 l 5 5 l h f n 0 0 m 10 0 l 10 10 l h f",
        "{stdout}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
