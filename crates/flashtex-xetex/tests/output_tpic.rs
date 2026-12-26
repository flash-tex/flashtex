//! TPIC specials (`pn`, `pa`, `fp`, `ip`, `da`, `dt`, `sp`, `ar`, `ia`,
//! `sh`, `wh`, `bk`) drawn as xdvipdfmx draws them (spc_tpic.c). The
//! expected page contents are TeX Live 2026's `xetex -ini -no-pdf` and
//! `xdvipdfmx -z0` on these inputs (MacTeX, 2026-12-26; the paper size
//! given, as the working directory has no dvipdfmx.cfg); the writer drew
//! nothing for them (eepic's lines and circles, ecltree's trees).

use flashtex_pdf::reader::PdfFile;
use std::process::Command;

/// Every command: lines, a filled and a blackened polygon, dashes, dots,
/// splines, ellipses, a filled circle, a whitened invisible circle, an
/// open arc; no pen (`pn 0`); the `tpic:` prefix, which draws nothing.
const FIGURES: &str = r#"\catcode`\{=1 \catcode`\}=2
\shipout\hbox{\special{papersize=8.5in,11in}\hskip 72pt\vbox to 72pt{\vfil
\special{pn 8}\special{pa 0 0}\special{pa 1000 0}\special{pa 1000 500}\special{fp}%
\special{pn 1000}\special{pa 0 0}\special{pa 300 600}\special{fp}%
\special{pn 4}\special{pa 0 0}\special{pa 500 500}\special{pa 0 500}\special{pa 0 0}\special{sh 0.3}\special{fp}%
\special{pa 0 0}\special{pa 200 0}\special{pa 200 200}\special{pa 0 200}\special{pa 0 0}\special{bk}\special{ip}%
\special{pa 0 0}\special{pa 400 100}\special{da 0.05}%
\special{pa 0 0}\special{pa 400 300}\special{dt 0.03}%
\special{pa 0 0}\special{pa 400 0}\special{pa 400 400}\special{pa 800 400}\special{sp}%
\special{pa 0 0}\special{pa 400 0}\special{pa 400 400}\special{sp 0.04}%
\special{ar 500 500 200 100 0 6.28319}%
\special{sh}\special{ar 500 500 200 200 0 6.28319}%
\special{wh}\special{ia 500 500 100 100 0 6.28319}%
\special{ar 500 500 300 300 0.5 2.5}%
\special{pn 0}\special{pa 0 0}\special{pa 10 10}\special{fp}%
\special{tpic: pn 3}\special{pa 0 0}\special{pa 10 10}\special{fp}%
\special{pa 5 5}%
}}
\end
"#;

const FIGURES_PAGE: &str =
    "q 1 0 0 1 72 720 cm 0 G 0 g q 1 0 0 -1 71.731 -71.731 cm 1 j 1.4 M .576 w 0 0 m 0 0 l 72 \
0 l 72 36 l S Q q 1 0 0 -1 71.731 -71.731 cm 1 j 1.4 M 72 w 0 0 m 0 0 l 21.6 43.2 l S Q \
q 1 0 0 -1 71.731 -71.731 cm 1 j 1.4 M .288 w 0.7 g 0 0 m 0 0 l 36 36 l 0 36 l 0 0 l b Q \
q 1 0 0 -1 71.731 -71.731 cm 0 g 0 0 m 0 0 l 14.4 0 l 14.4 14.4 l 0 14.4 l 0 0 l f Q q 1 \
0 0 -1 71.731 -71.731 cm 1 j 1.4 M .288 w [ 3.6] 0 d 0 0 m 0 0 l 28.8 7.2 l S Q q 1 0 0 \
-1 71.731 -71.731 cm 1 j 1.4 M .288 w [ .288 2.16] 0 d 1 J 0 0 m 0 0 l 28.8 21.6 l S Q q \
1 0 0 -1 71.731 -71.731 cm 1 j 1.4 M .288 w 0 0 m 14.4 0 l 24 0 28.8 4.8 28.8 14.4 c \
28.8 24 33.6 28.8 43.2 28.8 c 57.6 28.8 l S Q q 1 0 0 -1 71.731 -71.731 cm 1 j 1.4 M \
.288 w [ 2.88] 0 d 0 0 m 14.4 0 l 24 0 28.8 4.8 28.8 14.4 c 28.8 28.8 l S Q q 1 0 0 -1 \
71.731 -71.731 cm 1 j 1.4 M .288 w n 50.4 36 m 50.4 39.119 46.383 41.884 40.45 42.848 c \
34.517 43.812 28.017 42.756 24.35 40.232 c 20.683 37.709 20.683 34.291 24.35 31.768 c \
28.017 29.244 34.517 28.188 40.45 29.152 c 46.383 30.116 50.4 32.881 50.4 36 c S Q q 1 0 \
0 -1 71.731 -71.731 cm 1 j 1.4 M .288 w 0.5 g n 50.4 36 m 50.4 42.238 46.383 47.767 \
40.45 49.695 c 34.517 51.623 28.017 49.511 24.35 44.464 c 20.683 39.417 20.683 32.583 \
24.35 27.536 c 28.017 22.489 34.517 20.377 40.45 22.305 c 46.383 24.233 50.4 29.762 50.4 \
36 c b Q q 1 0 0 -1 71.731 -71.731 cm 1 g n 43.2 36 m 43.2 39.119 41.191 41.884 38.225 \
42.848 c 35.258 43.812 32.009 42.756 30.175 40.232 c 28.342 37.709 28.342 34.291 30.175 \
31.768 c 32.009 29.244 35.258 28.188 38.225 29.152 c 41.192 30.116 43.2 32.881 43.2 36 c \
f Q q 1 0 0 -1 71.731 -71.731 cm 1 j 1.4 M .288 w n 54.956 46.356 m 51.43 52.809 44.863 \
57.026 37.528 57.546 c 30.192 58.066 23.096 54.818 18.695 48.927 c S Q Q";

/// Shading in the current RGB and CMYK colour (`pdf_color_brighten_color`),
/// a half circle (not shaded), a spline refused for too few points (the
/// points kept), dotted splines, a pen of nearly 1 bp, `sh` out of range.
const COLOURS: &str = r#"\catcode`\{=1 \catcode`\}=2
\shipout\hbox{\special{papersize=8.5in,11in}\hskip 72pt\vbox to 72pt{\vfil
\special{color push rgb 1 0 0}%
\special{pn 8}\special{pa 0 0}\special{pa 500 500}\special{pa 0 500}\special{pa 0 0}\special{sh 0.3}\special{fp}%
\special{color pop}\special{color push cmyk 0 1 0 0.2}%
\special{pa 0 0}\special{pa 500 500}\special{pa 0 500}\special{pa 0 0}\special{sh 0.8}\special{fp}%
\special{sh}\special{ia 500 500 200 200 0 3.14159}\special{sh}\special{ar 500 500 200 200 -3 3.3}%
\special{color pop}%
\special{pa 0 0}\special{pa 100 0}\special{sp -0.04}\special{pa 0 0}\special{pa 100 0}\special{pa 100 100}\special{sp -0.04}%
\special{pn 13.8888888888889}\special{pa 0 0}\special{pa 100 100}\special{fp}%
\special{sh 1.5}\special{pa 0 0}\special{pa 100 100}\special{pa 0 0}\special{fp}%
}}
\shipout\hbox{\vbox to 72pt{\vfil\special{pa 0 0}\special{pa 100 100}\special{fp}H}}
\end
"#;

const COLOURS_PAGE: &str =
    "q 1 0 0 1 72 720 cm 0 G 0 g 1 0 0 RG 1 0 0 rg q 1 0 0 -1 71.731 -71.731 cm 1 j 1.4 M \
.576 w 1 0.7 0.7 rg 0 0 m 0 0 l 36 36 l 0 36 l 0 0 l b Q 0 G 0 g 0 1 0 0.2 K 0 1 0 0.2 k \
q 1 0 0 -1 71.731 -71.731 cm 1 j 1.4 M .576 w 0 0.8 0 0.16 k 0 0 m 0 0 l 36 36 l 0 36 l \
0 0 l b Q q 1 0 0 -1 71.731 -71.731 cm 1 j 1.4 M .576 w 0 0.5 0 0.1 k n 21.744 33.968 m \
22.627 27.774 27.408 22.859 33.575 21.806 c 39.742 20.752 45.884 23.801 48.773 29.35 c \
51.662 34.9 50.637 41.68 46.237 46.127 c 41.837 50.575 35.069 51.673 29.489 48.844 c \
23.908 46.015 20.793 39.906 21.78 33.728 c b Q 0 G 0 g q 1 0 0 -1 71.731 -71.731 cm 1 j \
1.4 M .576 w [ .576 2.88] 0 d 1 J 0 0 m 3.6 0 l 6 0 6 0 3.6 0 c 1.2 0 1.2 0 3.6 0 c 6 0 \
7.2 1.2 7.2 3.6 c 7.2 7.2 l S Q q 1 0 0 -1 71.731 -71.731 cm 1 j 1.4 M 1 w 0 0 m 0 0 l \
7.2 7.2 l S Q q 1 0 0 -1 71.731 -71.731 cm 1 j 1.4 M 1 w 0.5 g 0 0 m 0 0 l 7.2 7.2 l 0 0 \
l b Q Q";

fn page_content(name: &str, input: &str) -> String {
    let dir =
        std::env::temp_dir().join(format!("flashtex-xetex-tpic-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.tex"), input).unwrap();
    Command::new(env!("CARGO_BIN_EXE_flashtex-xetex"))
        .current_dir(&dir)
        .env("SOURCE_DATE_EPOCH", "0")
        .env("FORCE_SOURCE_DATE", "1")
        .env("FLASHTEX_RESOLVER", "cwd")
        .args(["-ini", "-interaction=nonstopmode", "t.tex"])
        .output()
        .expect("run flashtex-xetex");
    let pdf = PdfFile::parse(&std::fs::read(dir.join("t.pdf")).unwrap()).unwrap();
    let pages = pdf.pages().unwrap();
    let content = String::from_utf8(pdf.page_content(pages[0]).unwrap()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    content.trim().to_string()
}

#[test]
fn tpic_figures_are_drawn_as_xdvipdfmx_draws_them() {
    assert_eq!(page_content("figures", FIGURES), FIGURES_PAGE);
}

#[test]
fn tpic_shading_brightens_the_current_colour() {
    assert_eq!(page_content("colours", COLOURS), COLOURS_PAGE);
}
