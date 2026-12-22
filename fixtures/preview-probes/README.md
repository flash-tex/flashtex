# Preview probes: constructs the parity fixtures do not draw

Owner: lane RENDER-AUDIT (Claude Code, mac-m5pro-kabir), 2026-11-01.

Each directory is a small document for one area where the Mac preview's
`DL3Renderer` could draw something other than pdfTeX's PDF: `\pdfliteral`
modes, colour stacks, `\pdfsetmatrix`, forms, raster images, PDF
inclusions, annotations, fonts, page attributes. Each case is on its own
page, so a failing page names the case.

They are **not** in the parity scoreboard's fixtures tier
(`tools/parity/parity.py`'s `FIXTURE_ROOTS`). The preview-parity workflow
(`.github/workflows/preview-parity.yml`) passes this directory to
`tools/displaylist/check_positions.py` as a third `--root`, so CI checks every
glyph and rule position (0 sp) and P-T2 against the pinned oracle, and the
zero-tolerance sweep renders each page against Core Graphics' rendering of
**pdflatex's own PDF**. There is no committed reference: every expected pixel
comes from the oracle in CI. A page flagged INCOMPLETE falls back to the PDF
and is reported as a fallback, not compared.

Locally (needs TeX Live 2026, the engine and its formats:
`scripts/engine-parity.sh --work W build`):

```sh
python3 tools/displaylist/check_positions.py --pt2 --root fixtures/preview-probes \
  --engine W/eng/flashtex-initex --formats W/fmt --pool W/eng/pdftex.pool
```

Measured on mac-m5pro-kabir with TeX Live 2026 (pdfTeX 1.40.29), 2026-11-01:
positions 10/10 exact, P-T2 10/10 (`pv-rotate`, added later: 1/1).

| probe | what it draws | what the display list does |
|---|---|---|
| `pv-form-state` | `\pdfxform` forms (immediate, nested, explicit black) drawn in red, blue, CMYK, a literal colour, `1 Tr`, `3 Tr`, a 0.2 bp pen | a PDF form inherits the state it is drawn in. Pages 1–8 drawn for a client that accepts `form-state` (FORMs flagged INHERITS, spec §4.3); to one that does not, pages 2–8 come INCOMPLETE (FORM_STATE). Page 9 (a pen) INCOMPLETE for both |
| `pv-stroke-text` | text render modes 0–3 (page 1); then a pen width, round/bevel joins, a miter limit, a dash, a scaled and a stretched CTM, mode 7 | page 1 drawn; pages 2–6 and 8 (pen width, joins, miter limit, the scaled CTM) drawn with `LINE_STATE` for a client that accepts `line-state` (spec §11.4), INCOMPLETE for one that does not; pages 7 (a dash), 9 (the stretched CTM) and 10 (mode 7 is text clipping) INCOMPLETE |
| `pv-literal-modes` | `page` and `direct` literals, colour and `Tc`/`Tz`/`Ts` inside text, balanced and unbalanced `q`/`Q`, a `q` left open at a page end, a clip; a string a literal shows in letters TeX typesets nowhere in the font | drawn; the literal's string INCOMPLETE (not in the font subset) |
| `pv-colorstack-pages` | xcolor red, CMYK and grey running across page breaks and a footnote, `\pagecolor`, a `\pdfcolorstackinit page direct` stack | drawn |
| `pv-matrix` | `\rotatebox`, mirroring, non-uniform `\scalebox`/`\resizebox`, raw and nested `\pdfsetmatrix` with skew, ink beyond every page edge, far-off ink brought back by a 0.001 matrix | drawn |
| `pv-form-reads` | forms that set what they paint with drawn under a 3 bp red pen and a red fill (`\color`); forms that stroke with the inherited pen or fill with the inherited colour | page 1 drawn; page 2 INCOMPLETE (a form read a state a new page's does not have) |
| `pv-form-later` | non-immediate `\pdfxform` forms first drawn under `\color` (written after the page): one that sets its colour, one that inherits it, one drawing a nested form | pages 1 and 3 first sent relying on `form-state` (FORM_STATE: INCOMPLETE for a client without it), then again without it once pdfTeX writes the forms; page 2 drawn relying on `form-state` both times (INHERITS, §4.3) |
| `pv-images` | palette PNGs (8 and 4 bit, with gAMA 1.0, with tRNS), 1-bit and 8-bit grey, grey+alpha, RGB 8 (copied, and with gAMA), RGB 16, RGBA 16 (SMask at 8 bpc), RGBA 8; RGB, grey and CMYK JPEGs; `interpolate=true`; one `\pdfximage` drawn scaled, mirrored, squashed, rotated | drawn. **On main (2026-12-12) pages 5, 11 and 16 differ** (#2214) until #2224 lands |
| `pv-jpeg-transform` | 400×300 RGB, grey and CMYK JPEGs at four widths, rotated 30°, 90° and −17.5°, mirrored and slanted (`\pdfsetmatrix`) | drawn (each JPEG through Core Graphics' PDF image path, so the reduced size its DCT decode picks is the PDF's) |
| `pv-pdf-inclusion` | included PDF pages with `/Rotate` 0/90/180/270, a CropBox off the MediaBox origin (crop and media), `/UserUnit 2`, and a page without colour operators drawn in black, red, blue and under a 4 bp pen; graphicx's transparency group (`group`, §5.2) on all of them, and a `\pdfximage` without and with `attr{/Group ...}` | drawn, but page 9 INCOMPLETE (the page without colour operators reads the red, blue and pen it is drawn in, §10). **On main (2026-12-12) pages 1–9 differ** (#2214) until #2224 lands |
| `pv-shading` | pgf shadings (`\pgfuseshading`: axial, stitched, radial; RGB, grey, CMYK) upright, rotated, scaled and mirrored; TikZ `\shade` with `left/right color`, `ball color`, `shading angle`, `inner/outer color` | drawn as SHADING items (§4.8) where the forms are drawn in a state they do not read |
| `pv-alpha` | TikZ `opacity`, `fill opacity`, `draw opacity`, `text opacity` on paths, nested scopes and glyphs; a shading under `opacity`; a `path fading` | every page drawn with FILL_ALPHA/STROKE_ALPHA (§4.9), sent again when pgf writes its ExtGState at the end; page 3's shading is a form that inherits the alpha, its fading a SOFT_MASK (§4.10) |
| `pv-smask` | TikZ `path fading` (east, north, a fuzzy ring) and `scope fading` over fills, text and a stroke; a fading under `opacity`; fadings in a row | every page drawn with SOFT_MASK (§4.10), sent again when pgf writes its ExtGState at the end |
| `pv-annots` | `\pdfstartlink` without and with `/Border`, hyperref's default link boxes, a `/Square` annotation with an `/AP` stream | drawn (annotations are not content; a Core Graphics reference draws none) |
| `pv-fonts` | Times through its T1 VF (ligatures, kerns), italic, SlantFont and ExtendFont from the map, small caps, microtype expansion and letter spacing, Latin Modern T1 accents | drawn. **On main (2026-12-12) page 1 differs at 2× and 4×** (#2214) until #2224 lands |
| `pv-page-attrs` | a page with a `\pdfpageattr` transparency `/Group`, and a pdflscape `/Rotate 90` page | drawn; the landscape page turned (PAGE flags ROTATE, spec §4.7), and so is the sweep's reference |
| `pv-rotate` | `/Rotate` 90, 180, −90 from `\pdfpageattr`, after another key, inherited 270 from `\pdfpagesattr`, a pdflscape page, an own 0 over the inherited 270 | drawn turned; the reference renders the PDF page turned by the same transform (`DL3Renderer.turn`) |
| `pv-optional-content` | optional content written with pdfTeX's primitives (`/OC /name BDC … EMC`, the groups in the catalog's `/OCProperties`, as ocgx2, ocg-p and animate write it): a group off by default holding a fill and a `cm` outside q/Q, and a group that is on | INCOMPLETE (whether a group shows is the catalog's; Core Graphics skips a hidden group's `cm` and keeps a shown group's colour from the text after it) |

Inputs: `make_inputs.py` writes the PNGs and `pv-pdf-inclusion/pages.pdf`
(plain zlib and hand-written PDF, deterministic). The JPEGs were made once on
macOS from `pv-images/rgb8.png` and are kept as made:

```sh
sips -s format jpeg -s formatOptions 90 rgb8.png --out rgb.jpg
sips -s format jpeg --matchTo "/System/Library/ColorSync/Profiles/Generic CMYK Profile.icc" rgb8.png --out cmyk.jpg
sips -s format jpeg --matchTo "/System/Library/ColorSync/Profiles/Generic Gray Profile.icc" rgb8.png --out gray.jpg
```

`pv-jpeg-transform`'s JPEGs were made the same way on 2026-12-12 from
`make_inputs.py --jpeg-source lines.png` (macOS 26 sips; the RGB one comes
out byte-identical when made again):

```sh
sips -s format jpeg -s formatOptions 80 lines.png --out rgb.jpg
sips -s format jpeg -s formatOptions 80 --matchTo "/System/Library/ColorSync/Profiles/Generic Gray Profile.icc" lines.png --out gray.jpg
sips -s format jpeg -s formatOptions 80 --matchTo "/System/Library/ColorSync/Profiles/Generic CMYK Profile.icc" lines.png --out cmyk.jpg
```
