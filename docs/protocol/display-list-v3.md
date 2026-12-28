# `display-list-v3`: the preview wire format and the engine-host protocol

- **Status:** version 3.3. 3.0: lane P3-DISPLAYLIST
  (2026-09-29); 3.1 (the resident, incremental host: §6): lane
  P3P4-HOST-UNIFY (2026-09-29); 3.2 (external tools: bibtex, biber,
  makeindex, §6.3–§6.4): lane P5-EXTERNAL-TOOLS (2026-09-30). Page sections
  `ORIGINS` and `RULE_GEOMETRY` (§4.2, §4.4; host capability
  `exact-geometry`): lane J1 P3-ZERO-TOLERANCE (2026-10-02), gated by that
  capability like `progress-v1`, so it takes no minor number (protocol
  owner's ruling, DESIGN.md §13, 2026-10-05). 3.3 (the Typst host's additions E1–E8, DESIGN.md §15.4:
  §11): lane TYPST-T0T1 (2026-10-04), drafted in `typst-host/` by #1303 and
  #1335. Producers: `crates/flashtex-engine` (`src/displaylist/`,
  `src/host/`) for LaTeX, `typst-host/` (`flashtex-typst-host`) for Typst.
  Reference decoder and client: `crates/display-list-v3` (Rust crate
  `flashtex-display-list`).
- **Licence:** this specification and the reference crate are **MIT**. A
  client needs nothing else: no engine code, no GPL code (DESIGN.md §3).
- **Governing design:** [DESIGN.md](../design/engine-v2/DESIGN.md) §3 (the
  licence boundary is a process boundary with a public, versioned protocol),
  §6.1 (display list), §6.2 (preview renderer).

The Mac app (MIT) never links the engine (GPL-2.0-or-later). It starts the
engine host, `flashtex-host`, and talks to it over a reliable, ordered
byte stream (§6.1: a Unix-domain socket on macOS/Linux). For each
compile the host streams one **page** message per `\shipout`, as the engine
ships the page out, plus the **fonts**, **images** and **source spans** the
pages use, **diagnostics**, and a final **done**. Everything a page shows is
in its message: positioned glyphs, rules, vector paths, images, reusable
forms, clipping, colour, link rectangles and destinations, each item tagged
with the source position that produced it.

The host keeps one **resident, incremental engine** per document (DESIGN.md
§5): after the first compile, a `COMPILE` that carries the editor's edits
re-typesets from the last page before the edit, so the edited page arrives
first, and stops once the document is the same as before from there on.

`display-list-v3` succeeds `display-list-v2`, the old engine's display list
(retired with it; its proposal is in the history before the S7 retirement): v2's glyph runs with
absolute origins, rules, paths with clips, images and links remain, now
produced by the pdfTeX-compatible engine and exact to the PDF. What changes:

| | v2 | v3 |
|---|---|---|
| producer | the old layout engine | the engine, from the page's PDF content stream |
| encoding | one JSON line per document | binary frames, one per page, streamed at ship-out |
| units | `bp_2pow20` ticks | scaled points (sp) for positions; the PDF's own numbers for matrices and paths |
| positions | the old engine's | **exactly pdflatex's PDF** (§4.2), checked on every parity fixture |
| fonts | OpenType/TrueType bytes | the Type 1 programs pdflatex embeds, plus the encoding (§5.1) |
| text/source | clusters with byte ranges | per-item source spans (file, line) and per-glyph column (§5.3) |
| caching | none | per-page content hash (§4.6) |

## 1. Conventions

- All integers are **little-endian**. `u8 u16 u32` unsigned; `i32` two's
  complement; `f64` IEEE 754 binary64.
- **Paths** are UTF-8 strings, on every OS. Absolute paths (`root`,
  `output_dir`, `IMAGE.file`, `FONT.file`, `SOURCES.files`, `DONE.pdf`) are
  in the host OS's native form. Relative paths (`main`, `buffers[].path`,
  `edits[].path`) use `/` as the only separator, never `\`, and are
  resolved against `root`. A file name that is not valid Unicode on its OS
  (non-UTF-8 bytes on Unix, an unpaired surrogate on Windows) cannot be
  carried by version 3: the engine opens and watches such a file by its
  bytes, as pdfTeX does (#2524), and the host names it with U+FFFD in
  place of what is not UTF-8, for display only.
- Strings in binary bodies are byte strings with a length prefix; in JSON,
  UTF-8.
- JSON bodies are RFC 8259 objects. A reader ignores keys it does not know.
- **sp** (scaled point): 1/65536 TeX point; 1 bp (PDF point) = 65781.76 sp
  exactly (6578176/100).
- **Stream space**: the PDF's user space of the page (or form) at the
  start of its content stream: points (bp), origin at the bottom-left corner
  of the box, y up.
- **Page space** (for positions): sp, x right, y down, origin at the
  top-left corner of the box when the box is `[0 0 w h]`; for any box, at
  stream space's x = 0 and at the box's top, `box[3]` (§4.2, §4.7).

## 2. Framing

Every message, on the socket and in a file, is one frame:

```
u32   length      bytes that follow (kind + body), 1 ..= 2^28
u8    kind
...   body        length - 1 bytes
```

A file of display lists (`FLASHTEX_DISPLAY_LIST=path`, §6.6) is the engine's
frames back to back, without `HELLO`. A frame longer than 2^28 bytes, or of
length 0, is a corrupt stream: the reader stops (§7).

| kind | name | direction | body |
|---|---|---|---|
| `0x01` | `HELLO` | client → host | JSON (§6.2) |
| `0x02` | `COMPILE` | client → host | JSON (§6.3) |
| `0x03` | `CANCEL` | client → host | JSON `{"id": n}` |
| `0x04` | `BYE` | client → host | JSON `{}` |
| `0x05` | `RESOLVE` | client → host | JSON (§11.6; 3.3, host capability `resolve-v1`) |
| `0x06` | `LOCATE` | client → host | JSON (§11.6; 3.3, host capability `resolve-v1`) |
| `0x07` | `PROFILE` | client → host | JSON (§6.9; host capability `profile-v1`) |
| `0x41` | `HELLO` | host → client | JSON (§6.2) |
| `0x42` | `STARTED` | host → client | JSON (§6.4) |
| `0x43` | `FONT` | host → client | binary (§5.1) |
| `0x44` | `IMAGE` | host → client | JSON (§5.2) |
| `0x45` | `PAGE` | host → client | binary (§4) |
| `0x46` | `FORM` | host → client | binary (§4, form) |
| `0x47` | `SOURCES` | host → client | JSON (§5.3) |
| `0x48` | `DIAGNOSTIC` | host → client | JSON (§6.4) |
| `0x49` | `DONE` | host → client | JSON (§6.4) |
| `0x4A` | `ERROR` | host → client | JSON (§7) |
| `0x4B` | `PAGES` | host → client | JSON (§6.4; 3.1) |
| `0x4C` | `TOOL` | host → client | JSON (§6.4; 3.2) |
| `0x4D` | `IMAGE_DATA` | host → client | binary (§11.5; 3.3, `accept` `image-data`) |
| `0x4E` | `RESOLVED` | host → client | JSON (§11.6; 3.3) |
| `0x4F` | `LOCATED` | host → client | JSON (§11.6; 3.3) |
| `0x50` | `PACKAGE` | host → client | JSON (§11.8; Typst host, `accept` `packages-v1`) |
| `0x51` | `PROFILE` | host → client | JSON (§6.9; the reply to a client's `PROFILE`) |
| `0x52` | `SPAN_SHIFT` | host → client | JSON (§5.3.1; `accept` `span-shift-v1`) |
| `0x60` | `DIAG` | host → client | JSON (§6.7; `diag-v1`, capability-gated) |
| `0x70` | `PROGRESS` | host → client | JSON (§6.8; `progress-v1`, capability-gated) |

## 3. Versioning

- The protocol name is `display-list-v3`; the version is `[major, minor]`,
  now `[3, 3]`. `flashtex-host` (LaTeX) implements 3.2 and answers
  `[3, 2]` to any 3.x client: 3.3 (§11) adds nothing a LaTeX host must send.
  The reference client says `[3, 3]`.
- **Major** changes break readers (a new item opcode, a changed layout).
  Peers of different majors refuse each other at `HELLO` (§6.2).
- **Minor** changes only add: new JSON keys, new page sections (§4.1), new
  message kinds. A reader skips a section tag or message kind it does not
  know, and ignores unknown JSON keys. It never guesses at an unknown item
  opcode: that is a major change.
- **3.1** adds, for a client that says `[3, 1]` in its `HELLO`: the
  `COMPILE` keys `incremental`, `viewport`, `buffers`, `edits` and
  `export` (§6.3); the `STARTED` keys `mode`, `keep` and `incremental`, the
  `DONE` keys of §6.4 and the `PAGES` message; span re-declaration in
  `SOURCES` (§5.3). A 3.0 client sees 3.0 behaviour: every compile sends
  every page, in order.
- **3.2** adds the `COMPILE` key `external_tools`, the `TOOL` message, the
  `STARTED`/`DONE` key `cause` and the host capability `external-tools`
  (§6.3, §6.4): the host runs bibtex, biber and makeindex when a document
  needs them and compiles again with what they made. `TOOL` goes only to a
  client that says `[3, 2]`; a follow-up compile (`"cause": "tools"`) only
  happens for a `COMPILE` that allowed tools, which a 3.1 client never sends.
- **`shading`** (2026-12-12, lane ph-deck): the SHADING item (§4.8),
  sent only to a client that accepts it, so it needs no minor number.
- **`alpha`** (2026-12-12, lane ph-deck): FILL_ALPHA and STROKE_ALPHA from
  the LaTeX host (§4.9), for a client that accepts them alone, without the
  rest of `color-spaces`; no minor number either.
- **`soft-mask`** (2026-12-12, lane ph-deck): the SOFT_MASK item (§4.10),
  for a client that accepts it; no minor number.
- **`pattern`** (2026-12-13, lane pv-cover): the FILL_PATTERN item
  (§4.11), for a client that accepts it; no minor number.
- **`shading-pattern`** (2026-12-13, lane pv-cover): FILL_PATTERN of a
  shading pattern whose shading is a triangle or patch mesh (pgfplots'
  `shader=interp`, §4.11), for a client that accepts it; no minor number.
- **`line-state`** from the LaTeX host (2026-12-13, lane pv-cover): the
  3.3 LINE_STATE item (§11.4) for a client that accepts it alone, as
  `alpha` is; no minor number.
- **`image-state`** (2026-12-13, lane pv-p3; the IMAGE_LINE_STATE item
  `0x17`, 2026-12-22): the IMAGE_STATE flag and IMAGE_LINE_STATE (§4.7,
  §5.2), for a client that accepts them; others never receive `0x17`, and
  get an IMAGE_STATE stream INCOMPLETE. No minor number.
- **`settled-export`** (2026-12-24): COMPILE's `settle` (§6.3), a whole
  build without the resident engine.
- **`settled-pages`** (2026-12-25): COMPILE's `pages` and `places` (§6.3),
  with `settle`: the pages of such a build, or its boxes' places.
- **`progress-v1`** (2026-10-03): the `PROGRESS` heartbeat (§6.8),
  capability-gated like `diag-v1`, so it needs no minor number: a client
  that does not accept it sees nothing new.
- **`profile-v1`** (2026-10-06, lane PERF-MODES): performance modes
  (§6.9), capability-gated like `progress-v1`, so it needs no minor number:
  the `HELLO` key `profile` in both directions and the `PROFILE` messages.
  A host without the capability ignores the client's `HELLO.profile` (an
  unknown key) and never receives a `PROFILE` from a client that checks the
  capability first.
- **Link borders** (2026-12-23): page section 11 `LINK_BORDERS` (§4.1,
  §4.5), the border a PDF viewer draws round each link. It follows the
  minor rules above and needs no capability and no minor number: every
  client gets it, and one that does not know the section skips it and
  draws no borders, as before. A page none of whose links has a border
  drawn (`colorlinks`, `hidelinks`, `pdfborder={0 0 0}`, or no links)
  carries no section and is byte for byte what it was before.
- **3.3** (§11; DESIGN.md §15.4, E1–E8) adds, all of it for the Typst
  host and none of it required of the LaTeX host: `FONT.format`
  `opentype` with glyph ids and variation coordinates (§11.1), page
  sections 8 `PAGE_META` and 10 `COLORSPACES` (§11.2, §11.3), section 7
  `ORIGINS` on every Typst page (§11.2; the section is exact geometry's,
  below, and has one layout for both hosts), item opcodes
  `0x0F`–`0x13` for colour spaces, constant alpha and the text line state
  (§11.3, §11.4), images from bytes (`IMAGE_DATA`, §11.5), on-demand
  source mapping (`RESOLVE`/`LOCATE`, §11.6) and, for a client that
  accepts `packages-v1`, the `PACKAGE` message (§11.8), plus `DIAGNOSTIC`
  keys `column` and `hints`. Sections and JSON keys follow the minor rules
  above. **The new opcodes are sent only to a client that said `[3, 3]`
  and listed the feature in its `HELLO` `accept`** (§11.7): an item opcode
  a reader does not know is otherwise a major change. A 3.1 or 3.2 client
  of the Typst host gets its glyph pages INCOMPLETE and draws `DONE.pdf`.
- **Exact geometry** (J1, 2026-10-02; gated by the `exact-geometry`
  capability like `progress-v1`, so it takes no minor number: protocol
  owner's ruling, DESIGN.md §13, 2026-10-05) adds page sections 7
  `ORIGINS` and 9 `RULE_GEOMETRY` (§4.1, §4.2, §4.4) and the host capability
  `exact-geometry`, which says every `PAGE` and `FORM` carries both. Both
  directions are handled without negotiation: a reader that does not know
  the sections skips them (§4.1) and draws from the sp positions as before;
  a reader that knows them, given a page from a writer that does not send
  them, draws from the sp positions. A section with any other count than
  one entry per GLYPH (per RULE) is refused (§7).

## 4. `PAGE` and `FORM`

One `PAGE` per `\shipout`, in ship-out order. One `FORM` per `\pdfxform`
box the engine writes (pdfTeX writes a form when it is `\immediate`, or
after the first page that uses it). Both bodies have the same layout.

### 4.1 Layout

```
u32     index        PAGE: 0-based index of the page in the document: the
                     number of pages shipped before it (pdfTeX's
                     `total_pages`), which is the ship-out index of a
                     full run
                     FORM: the form's id (pdfTeX's `/Fm<n>` number)
u32     flags        bit 0 INCOMPLETE, bit 1 NO_GEOMETRY, bit 2 INHERITS,
                     bit 3 FORM_STATE, bits 4–5 ROTATE (§4.7),
                     bit 6 GROUP (FORM: a transparency group, §4.9),
                     bit 7 IMAGE_STATE (§4.7)
i32     width        PAGE: TeX's page width (sp);  FORM: box width (sp)
i32     height       PAGE: TeX's page height (sp); FORM: height + depth (sp)
i32[10] counts       \count0 .. \count9 at ship-out (FORM: zeros)
f64[4]  box          the PDF box in bp: MediaBox (PAGE) or BBox (FORM),
                     [0 0 w h] as pdfTeX writes it, or (PAGE) the
                     MediaBox `\pdfpageattr` gives the page, its corners
                     ordered (§4.7)
u8[32]  hash         content hash (§4.6)
u32     n            number of sections
n × {  u32 tag;  u32 len;  u8[len] data  }
```

The fixed header is 124 bytes. Section tags:

| tag | section | data |
|---|---|---|
| 1 | `MATRICES` | `u32 m`, then `m × f64[6]` (a b c d e f). Referenced as 1..m; **0 is the identity** and is not stored. |
| 2 | `PATHS` | `u32 n`, then n paths (§4.4) |
| 3 | `ITEMS` | the item stream (§4.3), to the end of the section |
| 4 | `LINKS` | `u32 n`, then n links (§4.5) |
| 5 | `DESTS` | `u32 n`, then n destinations (§4.5) |
| 6 | `UNSUPPORTED` | `u32 n`, then n × {`u16 len`, UTF-8 text}: what the page used that v3 cannot express |
| 7 | `ORIGINS` | exact geometry (§3), every 3.3 Typst page (§11.2), and `flashtex-host-unicode`'s pages and forms with glyphs (§4.4): `u32 n`, then n × `f64[2]`: each GLYPH's origin (X, Y) in stream space, in item order (§4.2); the Typst host's `ORIGINS_F64` (#1335) is this section |
| 8 | `PAGE_META` | 3.3: UTF-8 JSON, the page's metadata (§11.2) |
| 9 | `RULE_GEOMETRY` | exact geometry (§3): `u32 n`, then n × `f64[7]`: what the PDF draws each RULE with, in item order (§4.4) |
| 10 | `COLORSPACES` | 3.3: `u32 n`, then n colour spaces, referenced as 1..n (§11.3) |
| 11 | `LINK_BORDERS` | `u32 n`, then n link borders, one per `LINKS` entry in its order (§4.5); only on a page where at least one link has a border drawn |

Any other tag: skip `len` bytes (a later minor version's section).

### 4.2 Positions: exactly the PDF's

The engine does not lay anything out for the display list: it reads the
page's PDF content stream as pdfTeX's own `pdf_hlist_out`/`pdf_vlist_out`
wrote it, and interprets it as a PDF viewer does (text matrix, `Td`/`TD`/
`Tm`/`T*`, `TJ` adjustments, each glyph's advance from the font's
`/Widths`, `cm` and `q`/`Q`), in exact decimal arithmetic. A glyph origin
is then rounded **once** to page space:

```
x = round(X · 65781.76)            X, Y: the origin in stream space (bp)
y = round((H − Y) · 65781.76)      H: the box height (box[3]) in bp
round: to nearest, halves away from zero
```

So every glyph and rule in a display list is where **pdflatex's PDF** puts
it, to within half a scaled point (7.6 × 10⁻⁶ bp). This is checked on every
parity fixture against the pinned pdfTeX's PDF by an independent
implementation (`tools/displaylist/check_positions.py`, rational
arithmetic over the qpdf-normalised streams): **82/82 fixtures, 175 pages,
93,509 glyphs and 700 rules exact (0 sp)** (evidence:
`docs/evidence/display-list-v3-2026-09-29/`).

**`ORIGINS`** (section 7) carries the same origins unrounded, one `f64[2]`
per GLYPH item in item order: (X, Y) in stream space (bp, y up), **as the
reference PDF viewer computes them in binary64**, which is what a
rasteriser needs to put a glyph on the same side of every pixel edge as
the viewer's rendering of the PDF (DESIGN.md §6.2, zero tolerance). Half a
scaled point is not enough for that: a glyph whose outline meets a pixel
edge within 7.6 × 10⁻⁶ bp draws differently. Nor is the double nearest to
the exact decimal: the viewer's own arithmetic differs from it by a few
ulps, and at an edge those decide a pixel. The evaluation is the viewer's
(Core Graphics', measured on the parity fixtures):

- a number with k fraction digits (trailing zeros dropped) is its digits as
  an integer m times the double nearest to 10⁻ᵏ (`237.283` is
  `237283 × 0.001`, one ulp above the double nearest to 237.283); a `TJ`
  adjustment and a `/Widths` entry are the double nearest to the decimal;
- `cm`: CTM ← M × CTM; `Td`, `TD`, `T*`: Tlm ← [1 0 0 1 tx ty] × Tlm with
  e′ = tx·a + ty·c + e, f′ = tx·b + ty·d + f; `Tm` sets both matrices;
- after each glyph, tx = ((W / 1000) · Tfs + Tc [+ Tw for code 32]) · Tz / 100,
  and after a `TJ` number n, tx = ((−n / 1000) · Tfs) · Tz / 100; then
  Tm ← [1 0 0 1 tx 0] × Tm as above; W is the `/Widths` entry (for a
  Type 3 font, times the font's `FontMatrix` a × 1000);
- the origin is (Ts·c + e, Ts·d + f) of Tm × CTM (products row by column,
  each sum left to right, no fused multiply-add).

Rounding X and H − Y to sp as above gives the GLYPH's own x and y (to
within the few ulps). A client draws the glyph at (X, Y) in stream space
when the page has `ORIGINS`, else at its sp position.

### 4.3 Items

Items are in **painting order**: the order the PDF paints. A reader
executes them in order; the state they set is sticky:

| opcode | item | operands | meaning |
|---|---|---|---|
| `0x01` | GLYPH | `u16 font, u16 code, i32 x, i32 y, u16 col` | draw glyph `code` of font resource `font` with its origin at (x, y) (page space), with the current glyph matrix, fill/stroke colour and text render mode. `col`: source column (§5.3) |
| `0x02` | RULE | `u8 kind, i32 x, i32 y, i32 w, i32 h` | a rule: left, top, width, height (page space, sp), §4.4 |
| `0x03` | PATH | `u32 n` | paint path n of `PATHS` |
| `0x04` | CLIP | `u32 n` | intersect the clip with path n (until the matching RESTORE) |
| `0x05` | IMAGE | `u32 id, u32 matrix` | draw image resource `id`: the matrix maps the unit square to stream space |
| `0x06` | FORM | `u32 id, u32 matrix` | draw form `id`: the matrix maps the form's stream space to this stream space |
| `0x07` | SAVE | | save the graphics state (clip, fill/stroke colour, text render mode) |
| `0x08` | RESTORE | | restore it |
| `0x09` | FILL_COLOR | `u8 n, f64[n]` | n = 1 DeviceGray, 3 DeviceRGB, 4 DeviceCMYK |
| `0x0A` | STROKE_COLOR | `u8 n, f64[n]` | the same, for stroking |
| `0x0B` | MATRIX | `u32 n` | the glyph matrix for the following glyphs: entries a b c d of matrix n (§4.4) |
| `0x0C` | SPAN | `u32 span` | the source span of the following items (0: none) (§5.3) |
| `0x0D` | TEXT_RENDER | `u8 mode` | PDF text render mode: 0 fill, 1 stroke, 2 fill then stroke, 3 invisible |
| `0x0E` | UNSUPPORTED | `u32 n` | entry n of `UNSUPPORTED` was skipped here |
| `0x0F` | FILL_COLOR_CS | `u32 cs, u8 n, f64[n]` | 3.3 (`accept` `color-spaces`): the fill colour in colour space `cs` of `COLORSPACES` (§11.3) |
| `0x10` | STROKE_COLOR_CS | `u32 cs, u8 n, f64[n]` | 3.3: the same, for stroking |
| `0x11` | FILL_ALPHA | `f64 a` | 3.3 (`color-spaces` or `alpha`): constant fill alpha, the PDF's `ca` (§11.3, §4.9) |
| `0x12` | STROKE_ALPHA | `f64 a` | 3.3 (`color-spaces` or `alpha`): constant stroke alpha, the PDF's `CA` |
| `0x13` | LINE_STATE | `f64 width, u8 cap, u8 join, f64 miter, u16 k, f64[k] dash, f64 phase` | 3.3 (`accept` `line-state`): the line state stroked glyphs use (text render modes 1 and 2; §11.4), in stream space |
| `0x14` | SHADING | `u32 matrix, u32 len, u8[len] dict` | (`accept` `shading`) paint the clip with a PDF shading, as `sh` does (§4.8) |
| `0x15` | SOFT_MASK | `u32 form, u32 matrix` | (`accept` `soft-mask`) mask what is painted after it by a FORM's luminosity (§4.10) |
| `0x16` | FILL_PATTERN | `u32 len, u8[len] dict, u32 len, u8[len] content, u8 n, f64[n] color` | (`accept` `pattern`) PATHs fill with a tiling pattern (§4.11) |
| `0x17` | IMAGE_LINE_STATE | as LINE_STATE | (`accept` `image-state`) the line state an included PDF page drawn after it starts from, in user space (§5.2) |

The state at the start of every page and form: fill and stroke colour
DeviceGray 0 (black), text render mode 0, glyph matrix unset, span 0, the
clip the whole box; 3.3: fill and stroke alpha 1 (a FORM drawn by a
`FORM` item: the alphas where it is drawn, §4.9), the line state of a new
PDF graphics state (width 1, butt caps, miter joins, miter limit 10, no
dash); `image-state`: the IMAGE_LINE_STATE of a new PDF graphics state,
the same numbers. SAVE/RESTORE scope the colours, the text render mode
and the clip, as PDF's `q`/`Q` do, and in 3.3 the alphas and the line
state, and IMAGE_LINE_STATE; the glyph matrix and the span are not
graphics state and are not restored.

**Forms (`form-state`, adopted 2026-11-01, lane RENDER-AUDIT).** A PDF form
starts from the graphics state where it is drawn (`Do`), and pdfTeX writes
no colour at a form's start. A FORM flagged **INHERITS** does the same: it
starts from the fill and stroke colour and the text render mode in force
where the FORM item is drawn (the clip, the glyph matrix and the span as
above), and every colour and mode the form sets itself is an item, black
included. Both hosts flag every FORM so. A stream that draws a form in a
fill or stroke colour or a text render mode other than a new page's is
flagged **FORM_STATE**. A client lists `form-state` in `HELLO.accept` to
draw such streams; to a client that does not, the host sends a FORM_STATE
stream with INCOMPLETE (only the flags change; the hash does not cover
them), and that client starts every FORM from a new page's state. A form
drawn with a pen, text state (`Tc`, `Tw`, `Tz`, `TL`, `Ts`), alpha or
line state other than a new page's is INCOMPLETE for every client.

### 4.4 Glyphs, rules, paths

**Glyphs.** A glyph is drawn exactly as the PDF draws it. Its outline, in
glyph space, is mapped by the font's `FontMatrix` (for Type 1,
`[0.001 0 0 0.001 0 0]`, or `font_matrix` of §5.1) to text space, then by
the glyph matrix `[a b c d]` to stream space, then placed at the origin.
The glyph matrix is the linear part of PDF's text rendering matrix
`[Tfs·Th 0 0 Tfs 0 0] × Tm × CTM`: for upright text it is
`[size 0 0 size]` with `size` the `Tf` size in bp (e.g. 9.9626 for
10 pt), and it carries font expansion (`Tm`), rotation and scaling. A
client drawing in a top-left, y-down space in points draws an outline
point whose text-space coordinates (after the `FontMatrix`) are (u, w) at

```
X = x / 65781.76 + u·a + w·c
Y = y / 65781.76 − (u·b + w·d)
```

**Rules.** pdfTeX draws a rule (`pdf_set_rule`) as a filled rectangle, or,
when it is at most 1 bp thick, as a stroked line with butt caps. The item
keeps which, so that a rasteriser draws the same pixels as the PDF:

| kind | PDF | draw |
|---|---|---|
| 0 FILL | `x y w h re f` | fill the rectangle with the fill colour |
| 1 STROKE_H | `0 0 m w 0 l S`, line width = h | stroke the horizontal centre line from left to right, line width h, butt caps, stroke colour |
| 2 STROKE_V | `0 0 m 0 h l S`, line width = w | stroke the vertical centre line, line width w, butt caps, stroke colour |

A RULE is exactly one of those shapes under a CTM without rotation or
scaling, whatever drew it (pdfTeX's rules, leaders, or a `\pdfliteral`
that draws the same). Its rectangle is the area the PDF covers; each of its
four edges is rounded to sp independently (as §4.2), and `w`, `h` are the
differences.

**`RULE_GEOMETRY`** (section 9) carries, per RULE item in item order, the
numbers the PDF draws it with, read and combined as for `ORIGINS` (§4.2):
`[e, f, x, y, w, h, 0]` for FILL (`x y w h re f` under a CTM whose
translation is (e, f)), `[e, f, x0, y0, x1, y1, lw]` for STROKE_H and
STROKE_V (`x0 y0 m x1 y1 l S`, line width lw). A client draws the rule as
the PDF does: translate by (e, f), then fill that rectangle or stroke that
line with butt caps. (Drawn from the sp rectangle instead, a 0.249 bp
stroked rule's edge row differs from the PDF's by one coverage level at
5.25, 6.5 and 6.75 px/pt: measured on proof-practice-21242.)
`flashtex-host-unicode` sends `RULE_GEOMETRY` on every page and form with
a rule, and `ORIGINS` on every page and form with a glyph its PDF writer
draws (it does not claim `exact-geometry`: a form written as a special's
own bytes carries neither). Both are where FlashTeX's own PDF draws them:
the writer's content stream read back as a viewer reads it (§4.2), the
writer noting which glyph and rule each string byte and painting operator
is. Its text is placed as xdvipdfmx places it (`Td` moves of three
decimals, kerns in thousandths of an em, each glyph advanced by its PDF
font's `/W`, `/DW` or `/Widths`), not where the XDV file puts it, so a
glyph's ORIGINS entry and its (x, y), the sp rounding of the exact origin,
follow the PDF; its glyph MATRIX entries are the PDF's text rendering
matrix (exact, then binary64); a stroked glyph's LINE_STATE width is the
PDF's `w` in stream space; a rule's RULE_GEOMETRY and rectangle are the
PDF's numbers under its CTM's translation (its kind the PDF's: xdvipdfmx
strokes a rule up to 5 bp thick), and a rule under a transformation is a
path of the PDF's `re` or line under its CTM; an IMAGE's or FORM's matrix
is the CTM of its `Do`, and the matrix of a path or clip a special
paints, or of a path the writer draws under a `cm` of its own, the CTM
the PDF paints it with (a special's `q 1 0 0 1 x y cm` has xdvipdfmx's
rounded x, y). A map entry's SlantFont and ExtendFont stay in the font's
`font_matrix` (§5.1), not in the glyph matrix, though xdvipdfmx writes
them into the text matrix. So its glyphs, rules, paths and images draw as
its PDF does (lanes UNICODE-PREVIEW-QA, UNICODE-PREVIEW-POSITIONS).

A glyph of a **vertical** native font (loaded `:vertical`, #2349) is
written as xdvipdfmx writes it: an `/Identity-V` Type 0 font, the text
matrix turned (`0 1 -1 0`, with ExtendFont and SlantFont `slant 1 -extend
0`). A viewer draws such a glyph with its vertical origin at the text
position (PDF 32000-1 §9.7.4.3): the glyph's own (horizontal) origin is
the text position less its position vector v, (vx, vy) of its `/W2` entry,
or else half its `/W` width and `/DW2`'s first number, in thousandths of
the size; after it the text position moves along text space's y by w1y
(its `/W2` entry, else `/DW2`'s second number), and a `TJ` number n moves
it along y by −n/1000 · Tfs. Its ORIGINS entry and (x, y) are that
horizontal origin, `trm` applied to (−vx/1000 · Tfs · Th, Ts − vy/1000 ·
Tfs), and its glyph matrix is the turned text rendering matrix, so a
client draws it as any other glyph: at its origin, through its matrix.

**Paths** (`\pdfliteral` graphics: TikZ/pgf, `\pdfsetmatrix`, colour
boxes, …):

```
u8   paint     bits: 1 fill (nonzero), 2 fill (even-odd), 4 stroke,
               8 clip (nonzero), 16 clip (even-odd)
u32  matrix    the CTM: maps the segments' user space to stream space
if paint & 4:
  f64 width; u8 cap; u8 join; f64 miter; u16 k; f64[k] dash; f64 phase
u32  s         segments
s × { u8 op; f64 coordinates }
     0 move x y   1 line x y   2 curve x1 y1 x2 y2 x3 y3   3 close
```

Coordinates and stroke parameters are the PDF's numbers, in user space;
the client concatenates the matrix (and its own flip), then fills and/or
strokes with the current colours, exactly as the PDF paints. A CLIP item
names a path whose paint bits are the clip bits only.

### 4.5 Links and destinations

Links are pdfTeX's link annotations of the page (`\pdfstartlink`, hyperref),
as it will write them, with their final rectangles:

```
i32[4] rect     left, top, right, bottom (page space, sp; includes the link margin)
u32    span     source span of the \pdfstartlink (or \pdfannot)
u8     kind     1 goto name, 2 goto num, 3 goto page, 4 URI, 5 raw action, 6 thread
u32 fl; u8[fl]  file (`goto file(...)`), or empty
u32 dl; u8[dl]  data: the name (1), the number in decimal (2),
                "N spec" (3: page N, then the destination spec),
                the URI (4), the action dictionary as pdfTeX writes it (5),
                the thread id (6)
```

Destinations (`\pdfdest`, hyperref anchors) on the page:

```
u8     named    1: name is a name; 0: a number in decimal
u32 nl; u8[nl]  name
u8     kind     0 xyz, 1 fit, 2 fith, 3 fitv, 4 fitb, 5 fitbh, 6 fitbv, 7 fitr
i32[4] rect     left, top, right, bottom (page space, sp): the ones pdfTeX
                writes for the kind (xyz left, top; fith, fitbh top; fitv,
                fitbv left; fitr all four), the others 0
i32    zoom     xyz zoom in thousandths, 0 = keep; 0 for the other kinds
```

A `\pdfannot` whose own dictionary has `/Subtype /Link` (ocgx2's
`\toggleocgs`, l3pdf's `\pdfannot_link:nnn`, pdfcomment, a hand-written
link) is a link too: kind 4 when its dictionary holds a `/URI(...)`, as for
`\pdfstartlink`, else kind 5 with the annotation's dictionary as pdfTeX
writes it as the data, and an empty file. Its rectangle is the annotation's,
which pdfTeX writes with no margin. These come first, in the order the
page's `/Annots` lists them (the `\pdfannot`s, then the `\pdfstartlink`s).
Other `\pdfannot`s (text notes, widgets) are not links. (Before
2026-12-22 the host sent `\pdfstartlink`s only, #2589; a client reads
both the same way.)

A `goto name` link resolves to the page whose `DESTS` hold that name.

**Link borders** (section 11, `LINK_BORDERS`): the border a PDF viewer
draws round each link (plain `\usepackage{hyperref}`: a 1 bp box, red
round internal links, green round citations, cyan round URLs, from
`/Border[0 0 1]/H/I/C[1 0 0]`), one per `LINKS` entry, in its order:

```
f64    width    the line width in default user space (bp); 0: no border
u8     style    0 solid, 1 dashed, 2 underline, 3 beveled, 4 inset (/BS /S)
u16 k; f64[k]   dash: a dashed border's dash array (bp, phase 0), else k = 0
u8  c; f64[c]   colour: c = 1 DeviceGray, 3 DeviceRGB, 4 DeviceCMYK, or
                c = 0: transparent (not drawn)
```

It is read from the annotation dictionary as the engine writes it to the
PDF (`attr` and the `user` action's dictionary of `\pdfstartlink`, the
data of a `\pdfannot` link, §4.5 above), as ISO 32000-1 §12.5.2–§12.5.4
reads it:

- `/BS`, when present, overrides `/Border`: `/W` (default 1), `/S`
  (`/S`, `/D`, `/U`, `/B`, `/I`; default solid; another name: solid),
  `/D` (default `[3]`).
- Else `/Border [hr vr w [dash]]`, default `[0 0 1]`: the width is `w`; a
  dash array makes it dashed. The corner radii `hr`, `vr` are not carried
  (a client draws square corners).
- `/C` absent: black (`[0]`); `/C []`: transparent (c = 0).
- A dash array that is empty, all zero or has a negative number: solid.
- No border (written as width 0, solid, k = 0, c = 0): `/F` with Hidden
  (2) or NoView (32) set, an `/AP` appearance stream (the viewer draws that instead; v3 does not
  carry it), a `\pdfstartlink` whose `user` action makes it something
  other than a `/Subtype /Link`, or a dictionary the reader cannot parse
  (among them a `/C` of 2 or more than 4 numbers, a `/Border` of other
  than 3 or 4 elements, a `/W` or `/S` of the wrong type).
- A key given twice: the last one counts, as most viewers read it.

Where it is drawn: inside the link's rectangle (`LINKS.rect`, which
already includes pdfTeX's link margin), the stroke centred half its width
in; an underline along the bottom edge, half its width up; dashes from
phase 0; beveled and inset borders, and a style a client does not know,
as solid. A page's `/Rotate` turns them with it. The PDF the engine writes
is not changed: Core Graphics' `drawPDFPage` (the preview-parity
reference) draws no annotations, so a client draws the borders
**over** the page's raster, never into it, and that raster stays what the
gate compares. The Mac preview draws them as a layer of their own over
each page (`DL3LinkBorders`; in the dark appearance their colour is mapped
as the page's own colours are).

The section is sent only when at least one of the page's links has a
border drawn (width > 0 and c > 0); then it has exactly one entry per
link, and a section with any other count, a negative or non-finite width,
or a colour of 2 or more than 4 components is refused (§7). A page
without it has no borders drawn. `flashtex-host` sends it, and so does
`flashtex-host-unicode` (from the dictionary of each `pdf:bann`/`pdf:ann`
link, or of the named object it refers to).

### 4.6 Content hash

`hash` is SHA-256 over what the page draws, so that a client can cache a
rasterised page across compiles and sessions:

```
"display-list-v3 content\0"
u8   1 for a FORM, 0 for a PAGE
i32  width, i32 height, f64[4] box
for MATRICES, PATHS, ITEMS', UNSUPPORTED:   u64 length, then the section data
     ITEMS' = ITEMS without SPAN items and with every GLYPH's col = 0
for ORIGINS, then RULE_GEOMETRY, if the page has it:   u64 length, then the section data
3.3: for PAGE_META, then COLORSPACES, if the page has it: u64 length, then the section data
for each font id the items use, in order of first use:   u16 id, u8[32] key
for each image id the items use, in order of first use:  u32 id, u8[32] key
```

Source spans do not change the hash (editing a line above a page shifts its
spans, not its pixels); resource *keys* (§5), not ids, identify what is
drawn. `LINKS`, `DESTS` and `LINK_BORDERS` are not hashed either: they are
not in the PDF's content stream, and a client draws link borders over the
cached raster from the page it holds, so a change to a border alone (a
`\hypersetup{linkbordercolor=...}` edit) leaves the hash, and every raster
cached under it, as it was; the host still sends the page again, with its
new `LINK_BORDERS`, and a client takes the borders from each page it
receives whether or not the hash changed. Forms are referenced by id: a client caching a page that draws forms
keys it with the forms' hashes too.

### 4.7 Flags

- **INCOMPLETE**: the stream used something v3 cannot express; the
  `UNSUPPORTED` section says what (`gs` — an extended graphics state the
  engine could not read, `gs /SMask` and the like — one with a key v3 does
  not carry (§4.9), `sh` — a shading SHADING does not carry or a client did
  not accept (§4.8), `inline image`, a pattern or separation
  colour space, `Tr 4–7` — text clipping, an XObject that is not pdfTeX's
  `/Im` or `/Fm`, optional content — `/OC … BDC`, whose visibility is the
  catalog's, an unknown operator), and an `UNSUPPORTED` item marks
  where. The other items are still exact. A client that needs the page
  pixel-identical renders the PDF page instead (`DONE.pdf`).
- **The page box** (PAGE, #2473): pdfTeX writes `\pdfpageattr` into the
  page object as it is, after a `/MediaBox [0 0 w h]` of its own unless the
  text contains `/MediaBox` anywhere. `box` is the MediaBox the PDF gives
  the page: pdfTeX's, or the last top-level `/MediaBox` of `\pdfpageattr`,
  an array of four numbers, its corners ordered; positions are measured
  down from its top (`box[3]`, §4.2), links and destinations too. A page
  whose PDF has no MediaBox of its own that the engine can read (the text
  has `/MediaBox` only in a string, a comment, a nested dictionary or a
  longer name, so it inherits the `/Pages` node's or has none; an indirect
  reference; a box without area), or whose `\pdfpageattr` is not a
  sequence of entries, is INCOMPLETE (`page /MediaBox`,
  `page attributes`), with pdfTeX's `[0 0 w h]` as `box`. A `/CropBox`
  (`\pdfpageattr` or `\pdfpagesattr`) is not carried: a viewer shows the
  CropBox, the Mac client shows the MediaBox, as its PDF reference and its
  PDF fallback do (§10). Page space's x is stream space's (§1, §4.2), not
  measured from `box[0]`: where `box[0]` is not 0, a point at page-space
  x is shown x/65781.76 − `box[0]` bp from the box's left edge. (The Mac
  client's drawing does this; its links, glyph cells and sources measure
  from the left edge, so on such a page they are `box[0]` off.)
- **NO_GEOMETRY**: the page was shipped in `\pdfdraftmode` (no content
  stream exists): the header is valid, there are no items.
- **INHERITS** (FORM): the form starts from the state where it is drawn
  (§4.3, `form-state`).
- **ROTATE** (PAGE, bits 4–5, adopted 2026-11-01, lane RENDER-AUDIT): the
  page's `/Rotate` in quarter turns clockwise, 0–3: the last `/Rotate n`
  of `\pdfpageattr` at ship-out, else of `\pdfpagesattr` (the `/Pages`
  node the page inherits it from), n a multiple of 90 (another value is
  0). Only top-level entries count (not a key in a string, a comment or a
  nested dictionary), and only an integer value. pdfTeX writes
  `\pdfpagesattr` into the root `/Pages` node at the end of the document,
  so what a page inherits is the value there: a page is sent with the value
  at its ship-out, and sent again at the end of the run (only its flags
  change; a page kept from an earlier compile too) where the final value
  turns it otherwise (#2473). pdflscape's landscape pages carry 90. The items stay in the unturned
  page's space; a client shows the page turned as a viewer does
  (PDF 32000-1 §7.7.3.3): for q quarter turns of a `w × h` box, the shown
  page is `h × w` for odd q, and a point (x, y) of the unturned page (y up,
  the box's corner at the origin) is shown at (y, w − x), (w − x, h − y)
  or (h − y, x) for q = 1, 2, 3. The flags are not in the hash (§4.6): a
  raster of the unturned page stays valid. A client before this bit shows
  the page unturned.
- **FORM_STATE**: the stream draws a form in a colour or text render mode
  other than a new page's (§4.3); INCOMPLETE is added for a client that
  does not accept `form-state`.
- **IMAGE_STATE** (bit 7, adopted 2026-12-13, lane pv-p3): the stream
  draws an included PDF page in a colour, text render mode or line state
  other than a new page's, which the page reads (§5.2); a client that does
  not accept `image-state` gets the stream with INCOMPLETE added (and, as
  every stream sent to it, without IMAGE_LINE_STATE items).

### 4.8 Shadings: `SHADING` (`shading`)

pgf (TikZ's `shade`, beamer's shaded titles, blocks and balls) draws a
shading as a form whose stream is `/Sh sh`, the shading written in the
form's `\pdfxform resources`. A SHADING item is that `sh`:

```
u32 matrix         the CTM at `sh` (MATRICES): it maps the shading's space
                   to stream space
u32 len; u8[len]   the shading dictionary, `<< … >>`, byte for byte as the
                   PDF has it in the stream's resources
```

The client paints the current clip with the shading, as PDF 32000-1
§8.7.4.2 `sh` does: the reference client draws a one-page PDF whose content
is `/Sh sh` and whose resources hold the dictionary, under the matrix, so
Core Graphics evaluates the shading as it does in the PDF.

The LaTeX host sends a SHADING for a `sh` whose shading the stream's
resources (a form's `\pdfxform resources`, a page's `\pdfpageresources`)
hold as a dictionary, not by reference, of ShadingType 2 (axial) or 3
(radial), in DeviceGray, DeviceRGB or DeviceCMYK, whose `/Function` is a
Type 2 (exponential) function or a Type 3 (stitching) one of Type 2
functions, all of them written in place, with no keys but `ShadingType`,
`ColorSpace`, `Coords`, `Domain`, `Function`, `Extend` (no `Background`,
`BBox` or `AntiAlias`). Any other `sh` is UNSUPPORTED `sh`.

**Negotiation.** The host lists `shading` in its `capabilities`; a client
that draws SHADING lists it in its `HELLO` `accept`, like the other
capability-gated features (`exact-geometry`, `progress-v1`), so it takes no
minor number. A client that does not list it never receives the opcode: in
the streams it is sent each SHADING is an UNSUPPORTED item for `sh` and the
stream is INCOMPLETE, as before; the header's `hash` is the full stream's
(a function of it). A display-list file (`FLASHTEX_DISPLAY_LIST`) carries
SHADING unless `FLASHTEX_DISPLAY_LIST_ACCEPT` is set and does not list it.

### 4.9 Constant alpha from the LaTeX host (`alpha`)

pgf (TikZ's `opacity`, beamer's transparent overlays) sets a constant alpha
with `gs`: `/pgf@ca0.5 gs` selects an entry of the ExtGState dictionary the
stream's resources name. The LaTeX host reads that entry and sends what it
sets as §11.3's FILL_ALPHA (`ca`) and STROKE_ALPHA (`CA`), before the first
item that paints with it: a glyph, rule or path with the fill or stroke
colour, an IMAGE or a SHADING with the fill alpha. They are graphics state:
SAVE/RESTORE scope them, and a page starts at 1. A FORM starts with the
alphas where its `FORM` item is drawn, as the PDF's form XObject does
(pgf draws its shadings as forms under `opacity`): the host tells the
alphas before the `FORM` item, and a form that sets an alpha tells it,
even 1. (A SOFT_MASK's FORM starts at 1, §4.10.)

A FORM whose header has GROUP is a transparency group: its `\pdfxform
attr` gives it `/Group` with `/S /Transparency` (pgf's `transparency
group`). PDF composites such a form's content, which starts from alphas 1,
and paints the result with the fill alpha, and under the soft mask, where
it is drawn (PDF 32000-1 §11.6.6); painting its items with that alpha one by
one differs wherever they overlap. A client that accepts `alpha` paints a
GROUP form so: Core Graphics' transparency layer at the fill alpha, begun
before the box clip, and the FORM inside it from alphas 1.

An IMAGE that is an included PDF page is a form XObject too: with a group
(§5.2's `group`) it is painted as a GROUP form is; without one, PDF paints
each of its objects with `ca` or `CA`. The Unicode engine's PDFs have such
pages (xdvipdfmx gives the form a group only where the file's page has
one): it flags a stream that draws one under
an alpha other than 1, or a FORM that draws one with an alpha it inherits,
IMAGE_STATE, and a client with `image-state` starts the page from the
alphas too (2026-12-27). From the LaTeX host such an image is UNSUPPORTED.

Of an ExtGState entry, v3 carries `ca` and `CA`, a luminosity `SMask`
(§4.10), and the defaults of `Type`, `BM` (`/Normal`, `/Compatible`) and
`AIS` (`false`). An entry with any other key or value (a blend mode, a line
width, an alpha soft mask, ...) is UNSUPPORTED `gs /<key>`; an entry the
host cannot read is `gs`.

pgf writes its ExtGState dictionary as one `\pdfobj` at the end of the
document (`/ExtGState n 0 R` in every page's resources), after the pages
that use it. The host keeps the bytes of each raw object pdfTeX writes; a
page or form shipped before its ExtGState object was written in that run is
sent as the host can read it then (from the object as an earlier compile
wrote it, else UNSUPPORTED `gs`), and **sent again when pdfTeX writes the
object**, if that changes it (§6.4: a page that arrives again replaces the
earlier one), before `DONE`. A compile stopped before the end of the
document leaves its pages as first sent.

**Negotiation.** The host lists `alpha` in its `capabilities`. A client
that draws FILL_ALPHA and STROKE_ALPHA lists `alpha` (or `color-spaces`)
in its `HELLO` `accept`; one that lists neither never receives the opcodes:
each is an UNSUPPORTED item for `gs` and the stream is INCOMPLETE; the
header's `hash` is the full stream's. A display-list file carries them
unless `FLASHTEX_DISPLAY_LIST_ACCEPT` is set and lists neither.

### 4.10 Soft masks: `SOFT_MASK` (`soft-mask`)

pgf's fadings (TikZ `path fading`, `scope fading`) and beamer's shadowed
blocks set a soft mask: an ExtGState entry `/SMask << /S /Luminosity /G n 0
R >>` whose group, object `n`, is a form XObject (`\pdfxform`) that draws a
grey shading. What is painted after that `gs` is masked by the luminosity
of the group, drawn in the CTM of the `gs` on black (PDF 11.6.5.2).

| Op | Name | Payload | Meaning |
|---|---|---|---|
| `0x15` | SOFT_MASK | `u32 form`, `u32 matrix` | from here on, what is painted is masked by the luminosity of FORM `form` drawn under `matrix` |

SOFT_MASK is graphics state: RESTORE ends it. `form` is the group's FORM
id (its `/Fm` number, as for `FORM` items), sent before `DONE` like any
FORM a stream draws (§5); `matrix` the CTM at the `gs`. The FORM starts
from a new page's state, as at `FORM`: a group that paints with what
differs there (alpha apart: a group starts at alpha 1) is UNSUPPORTED
`gs /SMask`. So are a mask set while another is in effect, `/SMask /None`
under a mask (a client's mask is a clip it cannot widen), a group pdfTeX
has not written, and an `/S /Alpha` mask or one with `/BC` or `/TR`
(`gs /SMask /<key>`). The ExtGState is pgf's end-of-document `\pdfobj`
(§4.9): pages are sent again with their masks when it is written.

**Drawing.** The client draws the FORM into a device-pixel DeviceGray
bitmap that starts black, under the device transform, `matrix`, and a clip
to the FORM's box drawn without antialiasing; the bitmap is then a clip
mask of the page in device space. That is how Core Graphics renders the
PDF's soft mask (measured on pgf's fadings at 1, 2, 3.25, 4 and 4.25 px/pt).
A page with a SOFT_MASK is not tiled by translation.

**Negotiation.** The host lists `soft-mask` in its `capabilities`; a client
that draws SOFT_MASK lists it in its `HELLO` `accept`. One that does not
gets each as an UNSUPPORTED item for `gs /SMask`, the stream INCOMPLETE,
the header's `hash` the full stream's. A display-list file carries them
unless `FLASHTEX_DISPLAY_LIST_ACCEPT` is set without `soft-mask`.

### 4.11 Tiling patterns: `FILL_PATTERN` (`pattern`)

pgf's `pattern=` (and so any TikZ pattern fill: beautybook's page
backgrounds, hatched regions in figures) fills a path in an uncoloured
tiling pattern: `/pgfprgb cs r g b /pgfpatN scn` then the path and `f`,
where `/pgfprgb` is `[/Pattern /DeviceRGB]` in the page's `/ColorSpace`
resources and `/pgfpatN` an `\immediate\pdfobj stream` with `/PatternType
1`, its resources `<< /Pattern << >> >>`. Both resource dictionaries are
pgf's end-of-document `\pdfobj`s (§4.9): pages are sent again once they
are written.

| Op | Name | Payload | Meaning |
|---|---|---|---|
| `0x16` | FILL_PATTERN | `u32 len, u8[len] dict, u32 len, u8[len] content, u8 n, f64[n] color` | from here on, PATHs fill with the tiling pattern whose stream dictionary is `dict` and cell content stream `content`, in colour `color` |

`dict` is the pattern stream's dictionary as the PDF has it, without
`/Length` and `/Filter` (`<< /Type /Pattern /PatternType 1 … >>`);
`content` the cell's content stream, unfiltered. `n` is 1, 3 or 4 for an
uncoloured pattern (`/PaintType 2`: `color` is DeviceGray, DeviceRGB or
DeviceCMYK, the pattern space's base) and 0 for a coloured one
(`/Pattern cs /P scn`). FILL_PATTERN is fill-colour state: it lasts until
a FILL_COLOR (or FILL_COLOR_CS) and RESTORE ends it. The pattern's space
is the stream's default space, PDF 8.7.3.1: a page's, or a FORM's space
where it is drawn (the CTM after the FORM item's matrix). The Mac preview
follows Core Graphics' drawing of the PDF: in a FORM that is a transparency
group (§4.9), the pattern's space is that of the stream that draws it.

Only a pattern whose dictionary has no keys but `/Type`, `/PatternType 1`,
`/PaintType`, `/TilingType`, `/BBox`, `/XStep`, `/YStep`, `/Matrix` and
`/Resources`, the resources naming nothing, is sent: its cell draws the
same wherever it is carried. Any other pattern, a glyph or rule filled in
a pattern and a stroke in a pattern space stay UNSUPPORTED `fill colour
space`; a FORM that fills with the pattern it would inherit is unsupported
as for any fill colour it reads that differs from a new page's.

**Drawing.** The client fills the PATH as the PDF does, with the pattern
in the stream's default space, keeping the clip and the fill alpha. The
Mac preview draws a one-page PDF of the fill (`q /A0 gs /CS0 cs c… /P0 scn
<matrix> cm <path> f Q`, the pattern as `/P0`, `[/Pattern /DeviceRGB]` or
the like as `/CS0`, an ExtGState `/ca` as `/A0`) with the default space as
that page's: Core Graphics' own pattern code then tiles the cell at the
phase and resolution it does for the PDF (measured: 0 px apart at 1, 2,
2.86, 4 and 4.25 px/pt, on the page, under a `cm`, in a form, at half
alpha, coloured with its own `/Matrix`). A page with a FILL_PATTERN is not
tiled by translation.

**Negotiation.** The host lists `pattern` in its `capabilities`; a client
that draws FILL_PATTERN lists it in its `HELLO` `accept`. One that does not
gets each as an UNSUPPORTED item for `fill colour space`, the stream
INCOMPLETE, the header's `hash` the full stream's. A display-list file
carries them unless `FLASHTEX_DISPLAY_LIST_ACCEPT` is set without
`pattern`.

**Shading patterns (`shading-pattern`).** pgfplots draws a `surf` or
`patch` plot with `shader=interp` (and its colour bars) as a form that
fills a rectangle with `/Pattern cs /pgfpatPlotsurfaceN scn`: the pattern
an `\immediate\pdfobj` dictionary `<< /Type /Pattern /PatternType 2
/Matrix […] /Shading n 0 R >>`, the shading an `\immediate\pdfobj
stream` of a lattice-form (type 5) or free-form (type 4) triangle mesh,
binary, with pgfplots' colour map as its `/Function`. To a client that
lists `shading-pattern` (with `pattern`) in its `accept`, the host sends
that fill as FILL_PATTERN with `n` 0, `dict` written by the host as `<<
/PatternType 2 /Matrix [a b c d e f] /Shading 6 0 R >>` (it starts `<<
/PatternType 2 `; the matrix the identity when the pattern has none) and
`content` the shading as an object, `<<attr /Length l >>\nstream\n` then
its data (as pdfTeX was given it, before any compression) then
`\nendstream`. The client draws it as a tiling FILL_PATTERN, with `dict`
as the one-page PDF's object 5 (`/P0`) and `content` as its object 6. The
host sends only a pattern with no keys but `/Type`, `/PatternType 2`,
`/Matrix` and `/Shading`, whose shading is a stream with no keys but
`/ShadingType` 4 to 7, `/ColorSpace` DeviceGray, DeviceRGB or DeviceCMYK,
`/BitsPerCoordinate`, `/BitsPerComponent`, `/BitsPerFlag` (not type 5) or
`/VerticesPerRow` (type 5), `/Decode`, a `/Function` as SHADING takes it
(§4.8) and an `/ASCIIHexDecode` `/Filter`. A client that does not list
`shading-pattern` gets such a FILL_PATTERN as an UNSUPPORTED item for
`fill colour space`, the stream INCOMPLETE; tiling ones stay. The Mac
preview's drawing is 0 px apart from Core Graphics' rendering of the PDF
at 1, 2, 2.86, 4 and 4.25 px/pt, for lattices of 6 × 4 and 15 × 15
vertices and free triangles, in a moved and a scaled form.

## 5. Resources

Ids are valid for **one compile**, or, for an incremental client (§6.3),
for the connection until a `STARTED` says `"keep": false`. Every resource
a `PAGE` uses is sent before that `PAGE`: a `FONT` or `IMAGE` for an id
the client has not been sent, or that stood for another resource (a
later `FONT` for an id **rebinds** it). A client resolves a page's ids
when the page arrives, so a rebinding never changes a page it holds. A
`FORM` a page uses may come after the page (pdfTeX writes forms after the
page that first uses them) but before the next `PAGE` or `DONE`.

### 5.1 `FONT`

One per PDF font object (`/F<n>`) a page or form uses, before its first use:

```
u32     id       glyphs' `font` (pdfTeX's internal font number n of /F<n>)
u8[32]  key      identifies program + encoding + transform across compiles
u32 jl; u8[jl]   JSON (below)
u32 pl; u8[pl]   the font program (empty: see "held" below)
```

| JSON key | meaning |
|---|---|
| `pdf_name` | the PDF resource name, e.g. `F41` |
| `tex_name`, `tex_size` | the TFM name and its size in sp (the font that owns `/F<n>`; other sizes of it share the resource, their size is in the glyph matrix) |
| `ps_name` | PostScript name from the font map |
| `format` | `type1`: the program is a Type 1 font file (PFB if it starts with 0x80, else PFA); `none`: not embedded (a base-14 font the viewer supplies: draw with the named font); `truetype`: the program is the TrueType file (`.ttf`, or a `.ttc` collection whose first font pdfTeX uses); `opentype`: the program is the OpenType (CFF) file (`.otf`) (3.3: with `glyph_ids`, a Typst font instance whose codes are glyph ids, §11.1); `type3`: a bitmap (PK) font pdfTeX writes as Type 3, the program is its glyphs as bitmaps (§5.1.1). The last three are sent only to a client that lists them in `COMPILE.font_formats` (§6.3); to another the `FONT` comes with an empty program, as if held |
| `file` | the font file the engine read |
| `program_sha256`, `program_bytes` | of the complete program |
| `encoding` | 256 glyph names: code → glyph. From the font map's `.enc` file when the font is re-encoded, else the program's built-in `/Encoding` |
| `slant`, `extend` | the map entry's SlantFont/ExtendFont ×1000 (0 = none) |
| `font_matrix` | when slanted or extended: the `/FontMatrix` pdfTeX writes into the embedded font, as the PDF's text ("a b c d e f"); use it instead of the program's. For `type3`: the Type 3 font's `/FontMatrix` ("s 0 0 s 0 0"), which maps the bitmaps' pixels to text space |
| `dpi` | `type3`: the resolution of the PK file (`\pdfpkresolution`, scaled with the font's size) |
| `subfont`, `cmap` | `truetype` subfont entries (`name@sfd@`): the Unicode (or other) character code of each of the 256 codes (-1: none), and the `[platform, encoding]` of the font's `cmap` subtable that maps those codes to glyphs |
| `problem` | the glyphs cannot be drawn from the display list (e.g. `type3` without its PK file on a document's first compile, before mktexpk made it, or a `.pgc` Type 3 font): the pages using the font are flagged INCOMPLETE (§4.7) |

**Drawing a glyph:** `name = encoding[code]`; draw the program's charstring
of that name. The PDF embeds a *subset* of this program (writet1) whose
charstrings, for every glyph the document uses, are the program's own: the
outlines, and so the pixels, are the same. `truetype`/`opentype`: the glyph
named `encoding[code]` in the font (its `post` table or CFF charset; pdfTeX
also resolves names `uniXXXX` through the font's Unicode `cmap` and
`indexN` as glyph index N); a subfont: the glyph the `cmap` subtable maps
`subfont[code]` to; a TrueType font without `encoding` (whole, `<<`): the
PDF's TrueType rules (pdfTeX writes no `/Encoding`). `type3`: §5.1.1.

#### 5.1.1 `type3` programs: glyph bitmaps

pdfTeX writes a font without a map entry (or with a bitmap entry: no
PostScript name, no font file) as a Type 3 font whose glyph procedures
each draw one 1-bit image mask from the font's PK file (writet3.c). The
program carries those masks, bit for bit:

```
u8[4]  "T3B1"
u32    n                  glyphs, in ascending code
n × {  u8   code          the character code (the glyph items' `code`)
       i32  llx, lly      the mask's lower-left corner, in glyph space
       u32  width, height the mask's size in pixels (0, 0: no ink)
       u8[height × ⌈width/8⌉] rows, top row first, most significant bit
                          first; a 1 bit is ink }
```

Glyph space is the bitmap's pixel grid, y up; the mask fills the rectangle
from (`llx`, `lly`) to (`llx+width`, `lly+height`) (the PDF's `width 0 0
height llx lly cm` and `/ImageMask true /Decode [1 0]`). `font_matrix` maps
glyph space to text space; the glyph matrix of the item (§4.4) maps text
space to the page, as for any font. The Rust crate decodes these programs
(`resource::Type3Bitmaps`). `key` covers the program, the encoding and
`font_matrix`.

**Held programs:** `COMPILE.have_fonts` lists keys the client already has;
for those the host sends the `FONT` frame with an empty program
(`program_bytes` still gives the real length). Measured: 2.5 MB of fonts
for a first compile of `hyperref-toc`, 116 kB per compile after.

`key` = SHA-256(`"display-list-v3 font\0"`, format, `0x00`,
SHA-256(program), each of the 256 names followed by `0x00` (when there is an
encoding), `i32 slant`, `i32 extend`, and, where present,
`"\0matrix\0"` + `font_matrix` (`type3`), `"\0subfont\0"` + the 256
codes as `i32` + `pid`, `eid` as `i16`, `"\0problem\0"` + `problem`).

### 5.2 `IMAGE`

JSON, before the first `PAGE` that draws it:

| key | meaning |
|---|---|
| `id` | the IMAGE item's id (pdfTeX's `/Im<n>` number) |
| `key` | hex; changes when the file (path, size, mtime, ctime, inode, device: a rewrite in place that keeps size and mtime changes the ctime, #2444) or the selection changes |
| `type` | `png`, `jpeg`, `jbig2`, `pdf` |
| `file` | absolute path of the image file the engine read |
| `width`, `height` | pixels (PDF: the box, in bp) |
| `rotate`, `x_res`, `y_res` | as pdfTeX read them |
| `page`, `page_box`, `orig_x`, `orig_y` | PDF only: the page included, the box (`media`, `crop`, `bleed`, `trim`, `art`) and its origin |
| `group` | optional, PDF only: `true` when pdfTeX's Form XObject has a `/Group`, from `\pdfximage`'s `attr` (LaTeX's `pdftex.def` gives every included page `/Group <</S/Transparency/K false/I false>>`) or the page's own; absent otherwise. A viewer paints such a form through a transparency group (Core Graphics: a transparency layer) |
| `color_space` | optional, PNG and JPEG: the colour space the host's PDF gives the samples when it is not their Device space (below) |
| `interpolate` | optional, PNG, JPEG and JBIG2: `true` when the host's PDF gives the image `/Interpolate true` (graphicx's `interpolate=true`) |

`color_space` (optional; absent: DeviceGray, DeviceRGB or DeviceCMYK by the
samples, as pdfTeX writes PNG and JPEG data, so older clients are unaffected)
is an object: `{"type": "icc"}`, the ICC profile the file itself embeds (a
PNG's `iCCP`, a JPEG's `ICC_PROFILE` segments; the PDF's `ICCBased` stream is
that profile); or `{"type": "calgray", "gamma", "white_point"}` /
`{"type": "calrgb", "gamma", "white_point", "matrix"}`, the PDF's `CalGray` /
`CalRGB` with exactly the numbers it writes (`gamma` applies to each
component; `white_point` is `[X Y Z]`, `matrix` the nine `/Matrix` entries;
the black point is zero). `intent`, when present, is the image's `/Intent`
(`Perceptual`, `RelativeColorimetric`, `Saturation`, `AbsoluteColorimetric`).
`flashtex-host-unicode` sends it: its PDF writes images as xdvipdfmx does
(a PNG's `sRGB` or `gAMA`/`cHRM` as `CalGray`/`CalRGB`, embedded profiles as
`ICCBased`), and a client that drew those samples as Device colours showed
every such image lighter or darker than the PDF.

`interpolate` (optional; absent: false, so older clients are unaffected)
says the PDF asks a viewer to smooth the image (PDF 8.9.5.3). Core Graphics
does so where it draws the image smaller than its samples, and point-samples
without it: a client drawing for parity with the PDF smooths exactly when the
key is true (drawn small, TeX Live's images probe was 17,271 px apart at
1 px/pt without it). The LaTeX host reads it from `\pdfximage`'s
`attr {…}`, as pdfTeX writes it into the XObject.

The IMAGE item's matrix is exactly the PDF's `cm` before `/Im Do`. For a
PNG, JPEG or JBIG2 image (an Image XObject) it maps the unit square to stream
space. For a PDF image (a Form XObject, as pdfTeX writes it) it maps the
form's space to stream space, and the form's space is **the included page's
own coordinates**, in bp: the form's /BBox is the selected page box as the
file has it, [`orig_x`, `orig_y`, `orig_x`+`width`, `orig_y`+`height`], and
the `cm` already carries the scaled −origin (−s·`orig_x`, −s·`orig_y`). A
page with `/Rotate` 90, 180 or 270 also has pdfTeX's form `/Matrix` (the page
turned clockwise about its box, the turned box keeping its lower-left
corner). So: apply the matrix, then the form matrix if rotated, clip to the
box, and draw the page's content stream as it is. All four values are bp.
`group` is `true` when the form has a `/Group`: the `\pdfximage attr` gives
it one (graphicx gives every included PDF `/Group <</S /Transparency /K
false /I false>>`) or the page has one, which pdfTeX copies. Core Graphics
paints such a form as a transparency layer, begun before the box clip;
drawn without one, an included page's shadings and antialiased edges came
out up to 4 levels off (beamer's lecture example's logo, on every page).

**Included pages and the state (`image-state`, adopted 2026-12-13, lane
pv-p3).** That Form XObject starts from the graphics state of its `Do`: a
page without colour or line operators drawn in `\color{red}` or after
`\pdfliteral{4 w}` paints red, with a 4 bp pen. A client that lists
`image-state` in `HELLO.accept` draws a `pdf` IMAGE from the fill and
stroke colour, the text render mode and the IMAGE_LINE_STATE in force at
the IMAGE item. What a page reads is what its content paints with before
it sets it (the LaTeX host reads that from the file, §10); a page that
reads the text render mode, drawn in mode 1 or 2, reads the stroke colour
and the line state too. The LaTeX host tells what the page reads right
before the IMAGE, as it stands there (a new page's state included, where
the client's last told one differs: the client draws every `pdf` IMAGE of
an IMAGE_STATE stream from the told state), and tells nothing it does not
read; it flags a stream that draws a page in a state other than a new
page's, where the page reads what differs, IMAGE_STATE (§4.7). A page
whose state differs only in what it does not read is drawn as it is, and
its stream is not flagged. The text state (`Tc`, `Tw`, `Tz`, `TL`, `Ts`),
a text clipping mode, a colour space v3 cannot express and a pattern fill
(FILL_PATTERN is for PATHs, §4.11) are not told: a stream that draws a
page reading one of those where it differs is INCOMPLETE. So is a form
that draws a page reading a colour or the mode the form inherits, where
it is drawn in another than a new page's (the IMAGE in the FORM is drawn
from the FORM's state, which the form's stream cannot flag). The Mac
client draws the page from a one-page copy whose content sets the state
first. The Unicode engine does not read the file: it flags every stream
that draws a page in a state other than a new page's.

**IMAGE_LINE_STATE** (`0x17`, LINE_STATE's operands, adopted 2026-12-22)
is the PDF's line state as `w`, `J`, `j`, `M` and `d` set it: the content
stream's own numbers, in user space. The included page is drawn in user
space under the IMAGE item's matrix, so its content applies those numbers
exactly as the PDF's form does, under any matrix (a scale, a turn, a
skew). It is graphics state: SAVE/RESTORE scope it; a page and every FORM
start from a new graphics state's (width 1, butt caps, miter joins, miter
limit 10, no dash), a FORM whatever it is drawn in (a form that reads a
pen other than a new page's is INCOMPLETE, §4.3). It is not LINE_STATE
(§11.4), the pen stroked glyphs use, which is in stream space (the width
times the CTM's scale): a stream may carry both, each for its own use,
and neither stands for the other. A client that does not accept
`image-state` never receives IMAGE_LINE_STATE: the host leaves the items
out of every stream it sends it (that client draws an included page from
a new page's state, which a stream it gets INCOMPLETE says it may not
be).
*Note (2026-10-03, lane INFDESC-APP):* `flashtex-host` currently sends
`width`, `height`, `orig_x` and `orig_y` of a PDF image in scaled points
(pdfTeX's `bp2int`), not bp; the Mac client reads a box no PDF page can have
(beyond 14,400 bp) from the file instead, and the host is to send bp. The
engine copies PNG and JPEG data
unchanged where pdfTeX does, so decoding the file gives the PDF's pixels.

### 5.3 `SOURCES`: SyncTeX-equivalent source mapping

```json
{"files": [[1, "/abs/path/main.tex"], ...], "spans": [[7, 1, 42], ...]}
```

`files`: id → absolute path. `spans`: `[span, file, line]`, 1-based lines.
Each entry is sent once per compile (per connection, for an incremental
client), before the first page that uses it. Span ids are names that
outlive compiles: after an edit that moves lines, the next compile's
`SOURCES` **re-declares** the spans the client holds that moved (a later
entry for a span id replaces the earlier one), so pages kept from before
the edit point at their lines.

Every item carries the span of the SPAN item before it; a GLYPH also
carries `col`, the 0-based byte column. What they mean — the engine records,
for every node it allocates, where it was reading at that moment:

- a character typed in the file: its line and column;
- a character from a macro (`\section{Title}`, `\LaTeX`, inputenc's UTF-8):
  the line and column where the macro call ended;
- a word the hyphenator rebuilt: the position of its first letter;
- a `\copy`: the original's position;
- material the output routine makes (running heads, page numbers, the
  page's own boxes): **no span** (0), rather than a wrong one;
- `col = 0xFFFF`: no column is known.

`flashtex-host-unicode` (XeTeX) records the same, with two differences: a
native (OpenType) word is one node made once the word is read, so every
glyph of it carries the column of the word's first character (found in the
line; the word's end when it is not there, as for text a macro made); and
columns are UTF-8 bytes of the line TeX read as Unicode scalars. Each
engine run of a compile starts its span ids afresh and declares them again.

**Forward search** (source → page): find the glyphs whose span is
(file, line) and whose `col` is nearest the caret. **Inverse search**
(click → source): the glyph under the point gives (file, line, col).
Spans are ids, not byte offsets: an edit shifts lines, and the next
compile's `SOURCES` say where every span now is.

#### 5.3.1 `SPAN_SHIFT`: moved lines in one message (`span-shift-v1`)

Kind `0x52`, host to client, accept-gated: the host sends it only to a
client whose `HELLO.accept` lists `span-shift-v1` (the LaTeX host lists it
in `capabilities`); any other client gets the `SOURCES` re-declarations of
§5.3, unchanged. An edit that turns a file's old lines `from..old_end` into
`from..new_end` moves every span on a later line by `new_end - old_end`
lines; a line inserted near the top of a long source moves every later
span, and re-declaring them all was one `SOURCES` entry per span (60,000
for a long book), applied span by span on the client's main thread. The
shift says it once:

```json
{"shifts": [[1, 13, 1], [1, 40, -2]]}
```

Each entry is `[file, from, delta]`. Applied in order, it moves every span
the client holds in `file` whose line is `>= from` to line `+ delta`; the
host sends only entries with `from + delta >= 1`, so no line goes below 1
(a client refuses one that does not). Spans on other lines and files stay.

It comes where the re-declaring `SOURCES` came: after an incremental
compile's `STARTED`, before its first page, and it says where the spans
went since the client's last compile (all its edits, in order, across
files). A `SOURCES` may follow it, re-declaring the spans the shifts do not
place (one that moved some other way, or that was sent where it already
was); a client applies the `SPAN_SHIFT` first, then the `SOURCES`. The two
together leave the client exactly the spans the `SOURCES` of every moved
span would: the host checks each span the client holds against where the
shifts put it, and re-declares any that differ. Spans of the edited lines
themselves (retired, §5.3: they keep their line) are not moved: their lines
are below `from` (the `from` of a shift is the edit's `old_end`).

Lines only: spans carry no byte offsets (a GLYPH's `col` is a column within
its line, which a shift of whole lines leaves alone), so there is no byte
delta. A host that keeps too few shifts to describe a client's (it keeps
the last few thousand) re-declares the moved spans in `SOURCES` instead.

The macOS app applies a shift lazily (`DL3SourceMap`): it records it, and a
lookup carries a span's line forward through the shifts since the span was
declared, or a line backward through them to find its spans; the shifts are
folded into the table off the main thread.

## 6. The engine host and its socket

### 6.1 Transport

The protocol needs nothing from its transport but **a reliable, ordered
byte stream (Unix-domain socket on macOS/Linux; AF_UNIX or a named pipe on
Windows)**: frames (§2) carry their own lengths, and no message depends on
descriptor passing, datagram boundaries or credentials. The reference host
below listens on a Unix-domain stream socket; a Windows host would listen
on AF_UNIX (Windows 10 1803+, stream sockets only) or a named pipe.

`flashtex-host --socket PATH [--engine PATH] [--format NAME]... [--no-warm]
[--s0-cache DIR] [--profile MODE] [--budget BYTES] [--timed SECONDS] [--external-tools off|auto]
[--tool-timeout SECONDS]` first finds the TeX
Live the engine will read (without a shell environment: the app's PATH is
launchd's) or the bundle, and makes each format ready (default
`pdflatex`): the engine loads it once, exactly as a compile will, from
`FLASHTEX_FORMATS` or else the format cache, which builds it from that TeX
Live as fmtutil does the first time (about 4 s) and validates it after
(about 0.1 s including the load). It prints one JSON line saying what it
chose, then (unless `--no-warm`) warms the resident engine up on a
one-page document (kpathsea, the font map, the format: `{"warm_ms": …}`),
then listens on a Unix-domain stream socket at `PATH` (mode 0600) and
prints `flashtex-host: listening on PATH` when ready.

The host runs **one resident engine**, on one thread, for one document at
a time (the job: `root`, `main`, `format`, `output_dir`, `jobname`,
`shell_escape`); a `COMPILE` for another job replaces it. The app starts
one host per open document, as a separate process (the licence boundary is
this process boundary). Compiles run one at a time, in the order they
arrive. With `--s0-cache DIR` (or `FLASHTEX_S0_CACHE`), each document's
begin-document snapshot S₀ is saved there after a full run, and the first
compile of the document in a new host starts from it when nothing it read
has changed (DESIGN.md §1.2's reopen target); each save prints one line,
`flashtex-host: {"saved_s0": PATH, "bytes": N, "ms": T}`. `--profile` is the
performance mode the host starts in (§6.9; default `balanced`, or
`FLASHTEX_PROFILE`). `--budget` and `--timed` are
the checkpoints' memory budget (default 1 GiB, the Balanced mode's) and timed interval (default
0.02 s); given, they hold in every mode. `--engine` names the engine program that `export` compiles and
the format preparation run (default: `flashtex-host` itself, which runs as
the engine when invoked as `pdftex`).

### 6.2 `HELLO`

The client speaks first:

```json
{"protocol": "display-list-v3", "version": [3, 2], "client": "FlashTeX 1.2"}
```

The host answers with its own `HELLO`, or with `ERROR` `{"code":
"version"}` and closes if the major differs:

```json
{"protocol": "display-list-v3", "version": [3, 2], "server": "flashtex-host 0.1.0",
 "engine": "pdfTeX 3.141592653-2.6-1.40.29 (FlashTeX engine)",
 "capabilities": ["compile", "cancel", "diagnostics", "font-programs", "font-formats", "have-fonts",
                  "resident", "incremental", "buffers", "edits", "viewport",
                  "pages-status", "export", "recorder", "settled-export", "external-tools", "exact-geometry", "halt-on-error", "includeonly", "diag-v1"],
 "texmf": {"texlive": "/Library/TeX/texbin (PATH) -> /usr/local/texlive/2026/bin/universal-darwin",
           "resolver": "kpathsea (/Library/TeX/texbin)",
           "bundle": null,
           "formats": [{"name": "pdflatex", "status": "ready", "ms": 93.8}],
           "tools": {"bibtex": "built-in", "biber": "/Library/TeX/texbin/biber",
                     "makeindex": "built-in",
                     "makeglossaries": "built-in"},
           "external_tools": "off"}}
```

A client may add `"accept": [...]` to its `HELLO`: the optional message
families it wants, of those the host lists in `capabilities` (`diag-v1`,
§6.7; `progress-v1`, §6.8; `span-shift-v1`, §5.3.1; `shading`, §4.8;
`alpha`, §4.9; `soft-mask`, §4.10; `pattern` and `shading-pattern`,
§4.11; `line-state`, §11.4; 3.3's features, §11.7). The host ignores names
it does not know.

`texmf.texlive` is null when no TeX Live was found (the resolver is then
the bundle, if one is configured); a format whose `status` is `failed`
carries `error`, and compiles with it will fail: the app says so before
the user compiles.

`texmf.tools` says how the host runs each external tool (§6.4, "External
tools"): `"built-in"` for its own port, run in-process with or without a TeX
Live (bibtex and makeindex, lane RUST-TOOLS, and makeglossaries' makeindex
mode, #2704; `FLASHTEX_BIBTEX=external` or `FLASHTEX_MAKEINDEX=external`
makes it TeX Live's program instead), else the path of TeX Live's program,
else null (biber without a TeX Live).

`texmf.bundle` is the configured bundle (DESIGN.md §4.4), null when none
is: `FLASHTEX_BUNDLE_URL` and `FLASHTEX_BUNDLE_DIGEST`, else the first
`flashtex-bundle.lock` found (`FLASHTEX_BUNDLE_LOCK`; the per-user
configuration directory, `~/Library/Application Support/FlashTeX/` on
macOS; beside the host; the app bundle's `Contents/Resources/engine/`):

```json
"bundle": {"digest": "f7ed93…", "url": "https://…/core.ttb", "origin": "environment",
           "offline": false, "active": true}
```

`active` says the engine reads it (then `texmf.resolver` is `bundle
<digest>`): there is no TeX Live, or `FLASHTEX_RESOLVER=bundle`. `origin` is
`environment` or the lock file's path. A lock file's bundle is `offline`
(nothing fetched; only the cache is read) unless `FLASHTEX_BUNDLE_ALLOW_FETCH`
is `1` or `<digest>@<url>` naming that bundle and the URL it is fetched
from, which the app passes only after its user agreed to the download (a
bare digest, or another URL, is refused); `FLASHTEX_BUNDLE_OFFLINE=1` makes any bundle offline.
A lock file that does not parse (format: docs/contracts/bundle-lock-vectors.json)
gives `{"error": "…"}`. While a bundle's files are fetched (its index and
core on a cold cache, before the start-up line; a file or small package on
demand later) the host prints progress lines
`flashtex-host: {"bundle_progress": {"what": "index"|"core"|"file", "name":
…, "done": BYTES, "total": BYTES}}`; a step ends with `done` = `total`.

### 6.3 `COMPILE`

```json
{"id": 12, "root": "/Users/me/paper", "main": "main.tex",
 "format": "pdflatex", "shell_escape": "default",
 "output_dir": "/Users/me/Library/Caches/FlashTeX/paper", "jobname": "main",
 "have_fonts": ["3f0c…", "…"]}
```

| key | required | meaning |
|---|---|---|
| `id` | yes | the client's number for this compile; every reply carries it |
| `root` | yes | the project directory (absolute); the engine runs there |
| `main` | yes | the main file, relative to `root` (no `..`) |
| `format` | no | format name, default `pdflatex` |
| `shell_escape` | no | `\write18`: `default` (texmf.cnf's: restricted in TeX Live), `off`, `restricted`, `on` |
| `halt_on_error` | no | (capability `halt-on-error`; an older host ignores the field) `true`: `-halt-on-error`, TeX stops at the first error (a client's strict mode); default `false`: nonstopmode, recovering as pdflatex does. Another job: the resident document is replaced |
| `includeonly` | no | (capability `includeonly`; an older host ignores the field) `["chapters/03", …]`: LaTeX's own `\includeonly`, a chapter focus. The first line becomes `\AtBeginDocument{\includeonly{chapters/03,…}}\input MAIN` (MAIN quoted when it holds a space): `\includeonly` runs in the `begindocument` hook, after the `.aux` is read and before any `\include`, which gives what it gives in the preamble (the same pages, content streams and `.aux` under pdflatex) while its file-name lookup (the chapter's `\pdffilesize`) stays out of S₀'s key, so an edit in the focused chapter restarts at S₀, not from the format; `\input` without a brace is the primitive, so MAIN is read as a bare first line reads it. Only the named `\include`s are typeset; the others' page numbers and references come from their `.aux` files in `output_dir`. Each name is as the document's `\include` writes it: relative, inside `root`, without `,` `{` `}` `\` `%` `#` `"` or a control character; an empty array is refused. Another job: the resident document is replaced, with its own stored S₀. Clients give a focused job its own `output_dir`, started from the whole document's auxiliary files, so the whole document's `.aux` is not rewritten by focused runs |
| `output_dir` | no | where the PDF, log and auxiliary files go (default: a per-connection temporary directory). A client creates the folders `\include`d files sit in (`chapters/` for `\include{chapters/03}`) here, as latexmk does: pdfTeX cannot create them |
| `jobname` | no | default: the main file's name without its extension, as `pdflatex MAIN` has it (`job_name`, `crates/display-list-v3/src/job.rs`) |
| `have_fonts` | no | font keys (hex) the client holds (§5.1) |
| `font_formats` | no | host capability `font-formats`: the font formats beyond `type1` and `none` whose programs the client takes: any of `truetype`, `opentype`, `type3` (§5.1); default none |
| `incremental` | no | 3.1: `true` keeps the pages and resource ids of this connection's earlier compiles of the document: the host sends only pages that changed, and `PAGES` (default `false`: every page, every compile, as in 3.0) |
| `viewport` | no | 3.1: the page (0-based) the client shows; the run stops there first, says so (`PAGES`), then typesets the rest |
| `buffers` | no | 3.1: `[{"path", "text"}]`: files as the editor has them (path relative to `root`, `/`-separated, §1); the host writes each to its file, as saving would, before compiling |
| `edits` | no | 3.1: `[{"path", "offset", "delete", "insert"}]`: byte splices of files under `root` (path relative to `root`, `/`-separated, §1), applied in order, before compiling |
| `export` | no | `true`: a one-shot run of the engine as a child process instead of the resident engine: `DONE.pdf` is the compressed PDF pdflatex would write (P-T2), not the preview's |
| `recorder` | no | (capability `recorder`; an older host ignores the field) with `export`: `true` runs the engine with `-recorder`: `JOBNAME.fls`, beside the log (`DONE.log`), lists every file the run read (`INPUT`) and wrote (`OUTPUT`). Without `export` it does nothing |
| `settle` | no | (capability `settled-export`; an older host ignores the field) with `export`: `true` makes it the whole build (below, "A settled export"). Without `export` it does nothing |
| `pages`, `places` | no | (capability `settled-pages`) with `settle`: `true` sends the finished document's pages too, or only gives its boxes' diagnostics their places |
| `external_tools` | no | 3.2: `auto`: after the compile, run bibtex, biber and makeindex when latexmk would (`HELLO.texmf.tools`), then compile again (§6.4, "External tools"); `off`: never. Default: the host's `--external-tools` (`off` unless the host was started with `auto`). The app sends `auto` only for a **trusted** project (DESIGN.md §4.5): an untrusted project runs no external program |

The engine runs as pdflatex would:
`pdftex -fmt=FORMAT -interaction=nonstopmode -file-line-error -output-directory=DIR -jobname=JOB [shell flag] MAIN`
(with `includeonly`, `'\AtBeginDocument{\includeonly{NAMES}}\input MAIN'` in place of `MAIN`)
(without `-output-directory` when `output_dir` is `root` itself, as a
plain `pdflatex MAIN` or latexmk runs it),
in the resident engine: the first compile of a document is a full run; a
later one restarts from the last checkpoint before what changed (the
edits, or any file the run read) and stops once the engine state equals
the previous run's (DESIGN.md §5.3), so a keystroke re-typesets a page or
two. The PDF (`DONE.pdf`) is the preview's: its streams are stored, not
compressed; `export` makes the compressed one.
The compile makes the further passes itself: another run follows, up to 5,
while a file the last one read has changed (the `.aux` after a `\label`
edit; DESIGN.md §5.5). `DONE.mode` is `unchanged` when nothing changed.
With `"external_tools": "auto"` the client needs no second `COMPILE` for
a bibliography or an index: see "External tools" in §6.4.
**A settled export** (`export` and `settle`) is a build from start to
finish without the resident engine: runs of the engine as `export` makes
them, one after the other, each writing the PDF, until a run read nothing
that changed since (the `.aux` files) and, with `external_tools`, no tool has
anything to do. The passes and the tools' rounds have the resident
compile's limits, and a state that repeats ends them. It keeps no
checkpoints and sends no pages, so it is the quicker way to a PDF for a
client that does not show the document or edit it (`flashtex build`). The
host sends `STARTED` (`mode` `settled-export`), `PROGRESS` for each run
(§6.8), `TOOL` for the tools as in §6.4 but no `settled`, the last run's
diagnostics (positions as `export`'s), and one `DONE`, which also carries
`passes`, the runs made. `status` is `ok` when the last run exited 0,
`error` when it exited otherwise and `failed` when it died.
With `pages` it also sends the finished document's pages before the
diagnostics (`FONT`, `IMAGE`, `SOURCES`, `PAGE`, `FORM`, as an export sends
them), once, whatever the passes; with `pages` or `places` the overfull and
underfull boxes' diagnostics have the exact places a compile's have, else
TeX's line range. No diagnostic names a `span`. Keeping them makes a pass
slower, so the first one of a build from nothing does not; where that one
settled the document (it writes no `.aux`), one more pass follows, for
`places` only when it told of such a box.
**A `COMPILE` while one is running supersedes it**: the running compile
stops at the engine's next command, in mid-page too, and sends nothing
more, its `DONE` says
`cancelled`, and the next compile sends what is current; a compile
superseded before it started only applies its edits. One exception keeps
fast typing visible: an incremental compile is not stopped before the page
typed on has shipped (or three pages have, none changed), and it sends
that page (with the forms it draws) even when superseded, so every
keystroke's edit reaches the screen however fast the next one comes (lane
LIVE-30MS). That `PAGE` comes after the newer `COMPILE` was sent and before
the superseded compile's `DONE`; a client takes it like any other page. An `export` compile
is killed as in 3.0.

### 6.4 Replies

For one compile the host sends, in this order: `STARTED`; then, interleaved
as the engine produces them, `FONT`, `IMAGE`, `SOURCES`, `PAGE`, `FORM`,
`PAGES` and `DIAGNOSTIC`; then exactly one `DONE`. Pages arrive while the
engine is still typesetting later ones, **in page order**: the first page
the compile re-typesets (the edited one) first; pages it did not
re-typeset (before the restart point, or after convergence) are sent from
the host's cache in their place, unless the client holds them already
(`incremental`: those before the restart point that it lacks come right
after that first page). When the run's `.aux` (or a file it reads again) changed, the
compile runs further passes (DESIGN.md §5.5) before `DONE`; each pass sends
the pages it typesets again, in page order, from where it restarts, which may
be before pages already sent: **a page that arrives again replaces the earlier
one** (the pages of the last pass are the document's).

`STARTED`: `{"id", "pid", "argv", "output_dir", "mode", "keep",
"incremental"}`. `mode`: `resident`, `export` or `settled-export`. `keep` (3.1): `true` when
the client's pages and resource ids from earlier compiles on this
connection stay valid; `false`: drop them first.

`PAGES` (3.1, incremental clients):
`{"id", "count", "complete", "current": [[first, last], ...], "stale": [[first, last], ...]}`
— which of the pages the client holds are current and which are left from
an earlier compile, still to be re-typeset (show them marked stale). Sent
after the first re-typeset page, after a `viewport` stop, and before
`DONE` (`complete: true`, all `count` pages current; a client drops pages
at or past `count`). Also sent, without a page of its own, when the compile
finds nothing new against a run newer work stopped and continues that run
as its own (fast typing: a letter typed, deleted and typed again): the
pages the stopped run had shipped are this compile's at once, so the host
sends those the client lacks from its cache and then `PAGES` with them
current, before the run ships its next page. A **provisional** first pass
(an edit before the document has converged, DESIGN.md §5.4: it ran on the
last run's `.aux` and other outputs as that run read them, and they have
changed since) sends its pages at once but lists them, from its first page
on, as `stale`; the passes after it send them again. When no later pass
runs before `DONE` (the tools are due first), the last `PAGES` keeps them
stale (`complete: false`) and `DONE` says `"provisional": true`; the
tools' follow-up compile sends them again.

`DIAGNOSTIC`: `{"id", "severity": "error"|"warning", "message", "file"?, "line"?}`
(3.3 adds `column` and `hints`, §11.7)
— TeX errors (`file:line: message` or `! message`) and LaTeX/package
warnings from the engine's terminal output. A client that accepted
`diag-v1` gets `DIAG`s (§6.7) instead: the column, the byte range, the
macro trace, the help and a stable code.

`DONE`:

```json
{"id": 12, "status": "ok", "exit_code": 0, "pages": 3, "bytes": 116038,
 "diagnostics": 2, "elapsed_ms": 244.1, "first_page_ms": 207.2,
 "pdf": "/…/main.pdf", "log": "/…/main.log"}
```

`status`: `ok` (exit 0), `error` (TeX reported errors; pages that shipped
out are valid), `cancelled`, `failed` (the engine died). For `export`,
`pdf` is the exported PDF, byte-identical to pdflatex's for the parity
fixtures (P-T2); for the resident engine, the preview's PDF. 3.1 adds, for
the resident engine: `mode` (`cold`, `incremental`, `unchanged`, `open`:
from a persisted S₀), `restart_page` (pages before the restart point),
`converged_at` (the page after which the previous run's pages were kept, or
null), `typeset_pages` (pages this compile shipped), `first_page_ms`
(`COMPILE` to the first re-typeset page on the socket), `viewport_ms`,
`run_ms`, `keep`, and `cold_reason` when a full run was needed.

The resident engine's `DONE` may also carry `stages`, an object of
**optional diagnostics** for benchmarks (`tools/incr-bench`): a client must
not depend on any of its keys, which may change without a protocol version.
Times are in ms (`queue`, `apply`, `move_spans`, `find`, `key`, `changes`, `restore`,
`first_page`, `first_page_cpu`, `first_page_dl`, `first_page_send`,
`edited_wall`, `edited_cpu`, `test`, `dl`, `send`, `cpu`; `tests` and
`edited_page` are counts and a page index). `queue_by` splits `queue` (the
request's wait for the engine thread) by what the engine thread did
meanwhile, in ms per part (`restore`, `typeset`, `test`, `jump`, `paused`,
`done`, `prepare`, `request`, `idle`, `other`). When the compile found a
run that newer work had stopped (typing: the previous compile's background
work), `paused_how` says what it did with it first (`continued`,
`went back`, `settled`, `abandoned`) and `paused` (ms) and `paused_instr_k` what that
took, inside `key` and `find`. `old_kept` and
`old_rewound` count, since the host started, the old checkpoints' chunks
the convergence comparisons took from their cache and rewound. On macOS and
Linux the engine thread's counter readings are added, in thousands
(`os::thread_counts`: macOS's fixed counters; Linux's `perf_event_open`,
user space only; absent where the system does not give them): `instr_k` and
`cycles_k` for the whole compile, `first_page_instr_k` to the first page,
`restore_instr_k` for the restore, `edited_instr_k` from just before the
restore to the edited page's shipout, `typeset_instr_k` and
`typeset_cycles_k` from the engine's resumption after the restore to the
edited page's shipout (the typesetting alone), `test_instr_k` for the
convergence tests, and two absolute cycle marks of the engine thread,
`arrival_mark_kc` (when the `COMPILE` arrived; also on a `DONE` cancelled
before its compile started) and `first_page_mark_kc` (its first page): a
keystroke's latency in engine cycles is the second mark of the compile that
painted it less the first of its own (`dl3-keys --interval-ms`,
`docs/evidence/live-30ms-2026-10-04/scripts/interval.py`).

**External tools (3.2).** For a `COMPILE` with `"external_tools":
"auto"`, once its `DONE` is out (never before: the edited page is not
delayed), the host decides as latexmk 4.87 does
(`rdb_set_latex_deps`, `parse_aux`, `parse_bcf`) which programs the
document needs, and runs them as `HELLO.texmf.tools` says: bibtex,
makeindex and makeglossaries are the host's own ports (in-process, so they
need no TeX Live: in bundle mode their `.bst`, `.bib` and `.ist` files come
from the bundle), biber is the user's TeX Live program;
on a worker thread, one at a time, each with a timeout (`--tool-timeout`,
default 120 s):

| program | when | sources compared with its last run |
|---|---|---|
| `biber JOB.bcf` | the run wrote `JOB.bcf` (biblatex) | the `.bcf`, the data sources it names |
| `bibtex BASE` | otherwise, for each `BASE.bbl` the run read or looked for whose `BASE.aux` the run wrote and names `\bibdata` | the `.aux` lines bibtex reads (`\citation`, `\bibdata`, `\bibstyle`, `\@input` and the `.aux` files it inputs), the `.bib` files, the `.bst` |
| `makeindex -o X.ind X.idx` | for each `X.idx` the run wrote | the `.idx` |
| `makeindex X.nlo -s nomencl.ist -o X.nls -t X.nlg` | for each `X.nls` the run read or looked for whose `X.nlo` it wrote (nomencl; latexmk's `nomenclature_latexmkrc`) | the `.nlo` |
| `makeglossaries X` | for each `X.gls` or `X.acr` the run read or looked for whose `X.glo` or `X.acn` it wrote (glossaries; latexmk's `glossaries_latexmkrc`), and for a glossary of another name (`\newglossary`) whose output the run read or looked for and whose input it wrote, when it wrote glossaries' style | what makeglossaries reads of `X.aux` (`\@newglossary`, `\@istfilename`, `\@glsorder`, `\@gls@extramakeindexopts`, `\glsxtr@makeglossaries`), each glossary's input file, the style the run wrote |

makeglossaries is the host's port of TeX Live 2026's script (4.53) in its
makeindex mode (`crate::makeglossaries`): for each glossary the `.aux`
declares, `makeindex [-l] -s X.ist -t X.glg -o X.gls X.glo` (`-l` for
`\@glsorder{letter}`, then the `\@gls@extramakeindexopts`; the log, output
and input extensions are the `\@newglossary`'s) with the built-in makeindex;
an input that does not exist is skipped and an empty one gets `\null` and a
transcript saying so; after makeindex warns, the script's repair of clashing
formats, illegal page numbers and commands in a location, and makeindex
again; its transcript additions and exit statuses after a failure. On the
host tests' documents (`tests/host_tools.rs`) its outputs and transcripts
are byte-identical to the script's.
`FLASHTEX_MAKEINDEX=external` runs TeX Live's script instead. A glossary
made with xindy (`\@istfilename` naming an `.xdy`), and bib2gls
(glossaries-extra's `record`: a `\glsxtr@resource` in the `.aux` and a
`.glstex` looked for), are not run: each is a `TOOL` `skip` saying why,
once per change of what the `.aux` says.

A program runs when its sources differ from its last run's, or when its
output is missing or not what that run made; bibtex and biber do not run
while a `.bib` file they need is missing (latexmk's default: the document
keeps the `.bbl` it has). bibtex and makeindex run in the directory of the
`.aux`/`.idx` with `BIBINPUTS` and `BSTINPUTS` starting with the project
and output directories; biber with `--input-directory` the project. Their
outputs (`.bbl` and `.blg`, `.ind` and `.ilg`) are written into the output
directory atomically, and only when they changed. When a `.bbl` or `.ind`
changed, the host compiles again **by itself**: a follow-up compile with
the same `id` (or a newer compile's, if one ended while the tools ran), reported like any compile (`STARTED`, pages, `PAGES`,
`DIAGNOSTIC`s, `DONE`) with `"cause": "tools"`; the resident engine
restarts before the first read of the changed file, and its `.aux` passes
follow (DESIGN.md §5.3, §5.5). Then the host asks again, up to 5 rounds.
A newer `COMPILE` from the client supersedes the cycle (it reads what the
tools made, and asks again when it is done).

`TOOL` (3.2): `{"id", "event", ...}` about the compile `id`'s tools:

- `"event": "run"`: `{"tool", "file", "reason"}` — a program starts
  (`file`: its source, relative to the output directory).
- `"event": "done"`: `{"tool", "file", "status", "exit_code", "ms",
  "changed", "warnings", "errors", "log", "message"?}` — `status`: `ok`,
  `warnings`, `errors`, `error` (exit status, nothing in the log), `timeout`
  (killed; its outputs are not used) or `failed` (could not start);
  `changed`: its output differed; `log`: the `.blg`/`.ilg`. Its warnings and
  errors also arrive as `DIAGNOSTIC`s with `"source": "bibtex"` (`biber`,
  `makeindex`), with `file` and `line` when the log names them (a `.bib`
  syntax error); a client that accepted `diag-v1` gets them as `DIAG`s
  instead (§6.7).
- `"event": "skip"`: `{"tool", "file", "reason"}` — a program that would run
  does not: the compile has `external_tools` `off` ("…external tools are
  off for this project": the app can offer to trust it), a `.bib` file is
  missing, or the program is not available (biber with no TeX Live:
  "biber is not available: no TeX Live is installed, …"). Said once per state of its
  sources.
- `"event": "settled"`: `{"ran", "rounds", "skipped"?, "limit"?}` — the client's
  compile and its follow-ups are done as far as tools go (sent once per
  cycle, also when no tool was needed): `ran`, whether any program ran;
  `rounds`, the follow-up compiles; `skipped`, how many programs a `skip` was
  said of that still holds (0: take its note down); `limit`, stopped after 5
  rounds.

### 6.5 `CANCEL`, `BYE`

`CANCEL {"id"}` stops that compile: an `export` process is killed (a settled
export starts no other); the resident engine finishes the page it is on and
the rest of the run without sending (its checkpoints stay valid for the next compile). Its `DONE` says
`cancelled`. A `CANCEL` for an id that is not running is ignored. `BYE`
(or closing the socket) ends the connection and cancels a running compile.

### 6.6 Without the host

The engine writes the same frames when run directly:
`FLASHTEX_DISPLAY_LIST=file.dl3 pdftex -fmt=pdflatex main.tex`, and
`FLASHTEX_DISPLAY_LIST_HAVE_FONTS=key,key` for held fonts. `dl3-dump
file.dl3` prints such a file as JSON lines. `FLASHTEX_DISPLAY_LIST` takes:

| value | the engine writes to |
|---|---|
| `fd:N` | inherited descriptor `N` (Unix; how the host runs an `export`) |
| `socket:PATH` | a Unix-domain stream socket listening at `PATH`, which the engine connects to (macOS/Linux) |
| `pipe:NAME` | the named pipe `\\.\pipe\NAME` (Windows; elsewhere the engine reports it unsupported and writes nothing) |
| anything else | a file at that path, created or truncated (write `./fd:x` for a file whose name starts with a prefix above) |

The named forms exist because Windows has neither `socketpair` nor
numbered-descriptor inheritance: a launcher there listens on a name and
passes the name. One parser, `flashtex_display_list::endpoint`, defines
this grammar for the engine and for launchers.

### 6.7 `DIAG`: structured diagnostics (`diag-v1`)

A separate, capability-gated message family (lane P5-DIAGNOSTICS),
independent of the 3.x page protocol's minor versions: it never changes a
page item, a section or a 3.1 message, and its kinds have a range of their
own (`0x60`..`0x6F`; `0x60` is `DIAG`), so a later minor version's page
messages (DESIGN.md §15's Typst proposals) and this family cannot meet.

**Negotiation.** The host lists `"diag-v1"` in `HELLO.capabilities`. A
client that wants it says so in its `HELLO`:

```json
{"protocol": "display-list-v3", "version": [3, 1], "client": "FlashTeX 1.3",
 "accept": ["diag-v1"]}
```

Such a client gets, for every compile, one `DIAG` per error or warning
**instead of** the `DIAGNOSTIC`s of §6.4 (never both), in the order the
engine reported them, after the compile's last `PAGE`/`PAGES` and before
`DONE`; `DONE.diagnostics` counts them. A client that does not accept
`diag-v1` (every 3.0 and 3.1 client) sees exactly what it saw before.

**What a `DIAG` knows.** The engine records, at the moment TeX reports
something, what TeX itself knows then (`changes/diagnostics.ch`,
`src/diag.rs`): TeX's `error`, `pdf_warning`, the overfull/underfull box
reports of `hpack`/`vpackage`, `\write`s to the terminal (LaTeX's, packages'
and classes' warnings are `\immediate\write`s), `\def` (definition
sites), and a source line too long for TeX's buffer (texmfmp.c's
`input_line`, which prints to stderr, not the terminal: an `error` at the
file and line being read, with no `col`). The hooks only read TeX's
variables and never print: the terminal and the log are byte-identical with and without them (P-T1). The record
travels with the engine's checkpoints, so an incremental compile reports
every diagnostic of the document — those of pages it kept too — exactly as
a run from scratch does, and a persisted S₀ carries the preamble's.

```json
{"id": 12, "seq": 1, "severity": "error",
 "code": "tex/undefined-control-sequence", "origin": "tex",
 "message": "Undefined control sequence.",
 "file": "/Users/me/paper/main.tex", "line": 6, "col": 19, "range": [10, 19],
 "offset": 133, "span": 593,
 "trace": [
   {"kind": "argument", "text": ["x \\undefinedthing ", ""]},
   {"kind": "macro", "name": "\\textbf",
    "text": ["#1->\\ifmmode \\nfss@text {\\bfseries #1}...", "\\check@icr ..."]},
   {"kind": "macro", "name": "\\mycmd", "text": ["#1->\\textbf {#1 \\undefinedthing }", ""],
    "def": {"file": "/Users/me/paper/main.tex", "line": 2}},
   {"kind": "file", "file": "/Users/me/paper/main.tex", "line": 6, "col": 19,
    "text": ["Some text \\mycmd{x}", " more."]}],
 "help": ["The control sequence at the end of the top line",
          "of your error message was never \\def'ed. ..."],
 "exact": true}
```

| key | always | meaning |
|---|---|---|
| `id`, `seq` | yes | the compile's id; 0-based order within the compile |
| `severity` | yes | `error`, `warning`, `info` (a `\show`; a tight or loose box) |
| `code` | yes | stable, below |
| `origin` | yes | `tex`, `latex`, `latex3`, `package`, `class`, `pdftex`; `bibtex`, `biber`, `makeindex` (external tools, below) |
| `package` | no | the package or class that reported it (`origin` `package`/`class`) |
| `message` | yes | the report's first line as TeX printed it (`Undefined control sequence.`, `LaTeX Error: File `x.sty' not found.`, `LaTeX Warning: Reference `a' on page 1 undefined on input line 8.`, `Overfull \hbox (3.2pt too wide) in paragraph at lines 5--7`) |
| `detail` | no | the rest of the message (LaTeX's "See the LaTeX manual…"; a box report's second line) |
| `file` | no | absolute path of the file TeX was reading (the innermost *file* level of the input stack: the level TeX's own context display ends with) |
| `line` | no | 1-based line: TeX's `l.<n>` |
| `col` | no | 0-based **byte** column in `line` where TeX's context display splits the line (`l.6 Some text \mycmd{x}` / `more.`): what TeX had read |
| `range` | no | byte columns `[from, to)` in `line`, `to` = `col`: the command before the split with its arguments (`\mycmd{x}`, `\ref{a}`), else the token before it (`\foo`, `^`, a UTF-8 character) |
| `offset` | no | byte offset of `col` in the file as the host read it after the compile |
| `span` | no | the display-list span (§5.3) of (`file`, `line`), declared in a `SOURCES` before the `DIAG` if the client lacks it; it moves with its line across edits like the pages' spans |
| `end` | no | `{"file","line","col","span"}`: where the material ends (box reports: the box's last character) |
| `lines` | no | TeX's line range (box reports: "at lines a--b"; "detected at line n" is `[n, n]`) |
| `trace` | no | the input stack when TeX reported it, **innermost level first**, every level up to 24 (the innermost 23 and the file level; TeX shows only `\errorcontextlines` of them, and LaTeX sets that to −1): `kind` (`macro`, `argument`, `template`, `backed_up`, `recently_read`, `inserted`, `output`, `everypar`, `everymath`, `everydisplay`, `everyhbox`, `everyvbox`, `everyjob`, `everycr`, `mark`, `everyeof`, `write`, `file`, `scantokens`, `terminal`, `insert`, `read`; a client shows an unknown kind as its name), `name` (a macro's), `text` (`[read, still to read]`, as TeX shows the level; each side at most 240 bytes), a file level's `file`/`line`/`col`, a macro's `def` (`file`, `line`: where this run defined it, when it saw the definition; macros of the format have none). After the compile's first 1,000 reports, a report's `trace` keeps only its file level |
| `help` | no | TeX's help lines (the log has them; the terminal does not), or the `\errhelp` text of `\errmessage` (LaTeX's `\PackageError` help) |
| `fatal` | no | `true`: TeX stopped (emergency stop, capacity exceeded, `==> Fatal error occurred`) |
| `output` | no | `true`: reported while `\output` was active (a box report then has no line range) |
| `exact` | yes | `true`: from the engine's record; `false`: read from the terminal text only (§6.4's rules: `file`/`line` at best) — what pdfTeX's C parts print, and every `DIAG` of an `export` compile (another process) |

**External tools (3.2).** A tool's warnings and errors (§6.4, `TOOL`) reach
a `diag-v1` client as `DIAG`s too, never as `DIAGNOSTIC`s. They come after
the compile's `DONE`, before that program's `TOOL` `done`, with the
compile's `id`; `seq` counts within that program's run; `origin` is the
program, `code` is `<program>/<slug>` (the slug as in **Codes** below),
`message` is the line as the program wrote it, `file`/`line` are set when its
log names them, and `exact` is `false`. `DONE.diagnostics` does not count
them (the `TOOL` `done` has `warnings` and `errors`).

**Where a box report points.** TeX says only "in paragraph at lines a--b".
The display list's side table knows where each character came from (§5.3),
so a box report's `file`/`line`/`col`/`span` are its **first character's**
and `end` its last's; `lines` keeps TeX's range. Without a display list the
place is line `a` of the file TeX was reading.

**Codes.** `origin/slug` or `origin/package/slug`: `tex/…`
(`undefined-control-sequence`, `missing-dollar`, `missing-left-brace`,
`missing-right-brace`, `extra-right-brace-or-forgotten-dollar`,
`extra-right-brace-or-forgotten-endgroup`, `too-many-right-braces`,
`display-math-should-end-with-dollars`, `missing-number`, `illegal-unit`,
`paragraph-ended-before-argument-complete`, `file-ended-while-scanning`,
`emergency-stop`, `capacity-exceeded`, `file-not-found`,
`cannot-use-in-this-mode`, `misplaced-alignment-tab`, `extra-alignment-tab`,
`double-superscript`, `double-subscript`, `missing-right-delimiter`,
`extra-right-delimiter`, `missing-character`, `fatal-error-no-output`, `show`, `overfull-hbox`,
`underfull-hbox`, `tight-hbox`, `loose-hbox`, the same for `vbox`),
`latex/…` (`file-not-found`, `environment-undefined`,
`environment-mismatch`, `missing-begin-document`, `missing-item`,
`lonely-item`, `verb-ended-by-end-of-line`, `option-clash`,
`unknown-option`, `command-already-defined`, `undefined-reference`,
`undefined-citation`, `multiply-defined-label`, `rerun`, `float-too-large`,
`unicode-not-set-up`, `caption-outside-float`, `no-file`),
`latex-font/font-shape-undefined`, `package/<name>/…`, `class/<name>/…`,
`pdftex/<category>` (`pdftex/dest`). Every other message's slug is its text
with quoted names (`` `x' ``), control sequence names, arguments in braces,
numbers and "on input line N" left out, lower case, words joined by `-`
(`Undefined color `x'.` → `undefined-color`), at most 60 characters. A code
names the kind of problem, never its instance.

*Added 2026-10-05 (lane DIAG-PARITY, #1592).*
- **Two codes are new reports** that a `diag-v1` client did not get before. Both are
  read from the terminal (`exact: false`), and neither has a place:
  - `latex/no-file`: "No file X.tex.", LaTeX's `\typeout` for an `\include` or
    `\InputIfFileExists` of a missing `.tex` file. The `.aux` and `.toc` files of a
    first run are not reported.
  - `tex/missing-character`: "Missing character: There is no X in font Y!", shown
    on the terminal when `\tracinglostchars` > 1.
- **A third, 2026-12-28:** `tex/group-never-closed`, "This { is never closed.", a
  warning on a `{` of the project still open as TeX ends. TeX itself only lists it
  ("### simple group (level 1) entered at line 13 ({)").
- **Five codes replace slugs** the rule above used to produce:

  | Before | Now |
  |---|---|
  | `tex/missing-inserted` | `tex/missing-right-delimiter` |
  | `tex/extra` | `tex/extra-right-delimiter` |
  | `latex/unicode-character-u` | `latex/unicode-not-set-up` |
  | `latex/outside-float` | `latex/caption-outside-float` |
  | `latex/float-too-large-for-page-by-pt` | `latex/float-too-large` |

- **Why the renames need no alias or gate:**
  - Two of the old codes broke the rule that a code names a kind. `tex/extra` was
    also the slug of "Extra \else", "Extra \fi" and "Extra \or". `tex/missing-inserted`
    was also the slug of "Missing \endcsname inserted".
  - `diag-v1` is capability-gated, and codes are not listed in HELLO.
  - The only consumers of codes are:
    - the app (`EngineV3Explain`, `EngineV3Fixes`, `EngineV3ErrorPolicy`,
      `EngineV3DiagPresent`);
    - the engine's `tests/diagnostics.rs`;
    - `tools/diag-oracle`.
  - On #1592's tree none of them names an old code: a search for them in `apps/`, `crates/` and
    `tools/` finds nothing.
  - A client that keyed on an old slug falls back, as for any unknown code, to the
    message.

**Precision** (measured, lane P5-DIAGNOSTICS: `crates/flashtex-engine/tests/diagnostics/`,
docs/evidence/p5-diagnostics-2026-09-30/): on an 80-document corpus of
common errors, `line` and `col` equal the position pdflatex's own error
context shows (`l.<n>` and the split) for every report that has one; for
LaTeX and package warnings, which pdflatex prints without context, `col` is
checked against the split of an oracle run that turns `\GenericWarning` into
an error.

**Decoding.** `crates/display-list-v3/src/diag.rs` (`flashtex_display_list::diag::Diag`,
MIT) is the reference decoder; `client::Event::Diag` carries it. In Swift:

```swift
struct DiagLoc: Decodable { var file: String?; var line: Int?; var col: Int?; var span: Int? }
struct DiagFrame: Decodable {
    var kind: String; var name: String?
    var file: String?; var line: Int?; var col: Int?
    var text: [String]?; var def: DiagLoc?
}
struct Diag: Decodable {
    var id: Int; var seq: Int; var severity: String; var code: String; var origin: String
    var package: String?; var message: String; var detail: String?
    var file: String?; var line: Int?; var col: Int?; var range: [Int]?; var offset: Int?
    var span: Int?; var end: DiagLoc?; var lines: [Int]?
    var trace: [DiagFrame]?; var help: [String]?
    var fatal: Bool?; var output: Bool?; var exact: Bool
}
// kind 0x60: let d = try JSONDecoder().decode(Diag.self, from: body)
```

A Problems panel row: `severity` icon, `message`, `file:line:col+1`; the
underline is `range` on `line` (byte columns: convert to the editor's
string index), or `line` alone; the macro rows of `trace`
(`kind == "macro"`: "in `\name`", with `def` as a link) and `help` as
expandable sub-rows; `span` keeps the row on its line across edits
(`SOURCES` re-declarations).

### 6.8 `PROGRESS`: a typesetting heartbeat (`progress-v1`)

An additive, capability-gated message, like `diag-v1` (§6.7): it changes no
page item, section or earlier message, and the protocol version stays as it
is. Its kinds have a range of their own (`0x70`..`0x7F`; `0x70` is
`PROGRESS`). A client that does not accept it never receives it, so an older
app sees no difference.

**Why.** A compile can be silent for a long time while it works: a later
`.aux` pass re-typesets every page but sends only the pages that changed
(§6.4), and on a long document such a pass is silent for tens of seconds.
A client that bounds a compile that never finishes (the app's stall bound:
an endless macro loop before the first page holds the engine thread, and a
newer compile only preempts it at a page or segment checkpoint) needs to
tell such a pass from a loop.

**Negotiation.** The host lists `"progress-v1"` in `HELLO.capabilities`; a
client adds `"progress-v1"` to its `HELLO.accept`. A host may send it for a
settled export (§6.3) only: the Unicode host does, to a client that accepts
it, and does not list the capability, which speaks for every compile.

**Message** (`0x70`, JSON): `{"id", "pass", "page", "file"?}`. `id` is the compile;
`pass` is the run's pass (1, then 2, ... for further `.aux` passes); `page`
is the number of pages that run has shipped; `file` (added 2026-10-06, for
`flashtex`'s progress line; absent at the terminal level) is the
innermost file TeX is reading, as TeX opened it (`./chapters/a.tex`, a
TeX Live path), the name `-file-line-error` gives. A client that does not
know a key ignores it. The host sends one at the
first page or segment checkpoint of each pass and then at most every 250 ms
while the pass reaches checkpoints, in every run (cold or incremental, the
first pass and the `.aux` passes behind it), whether or not those pages are
sent. Nothing is sent between checkpoints: an endless loop that reaches
none sends none, which is what a client's bound detects. A client treats
any `PROGRESS` as the compile making progress and otherwise ignores it.

### 6.9 `PROFILE`: performance modes (`profile-v1`)

An additive, capability-gated feature like `progress-v1` (§6.8): no page,
section or earlier message changes, and the protocol version stays as it
is. DESIGN.md §1.2 ("Performance modes"), lane PERF-MODES.

**What a mode is.** A named set of the host's knobs: how much memory the
checkpoints may hold, how densely they are kept near the cursor, how long
the engine stays warm after a compile, whether it works out the next
restore while it waits, and how soon it gives freed memory back. **A mode
never changes what a compile produces**: every page, the PDF and the log
are identical in every mode; only latency and memory differ.

| mode | for |
|---|---|
| `low-memory` | the least memory: a small checkpoint budget, few checkpoints far from the cursor, memory given back soon after typing stops; edits far from the last one take longer |
| `balanced` | the default: the latency and memory targets of DESIGN.md §1.2 and §5.2 |
| `high-performance` | the lowest latency: a large checkpoint budget (a quarter of the machine's memory, 1–4 GiB), checkpoints dense near the cursor, a longer keep-warm window, nothing trimmed |

**Negotiation.** The host lists `"profile-v1"` in `HELLO.capabilities`. A
client may add `"profile": MODE` to its `HELLO`; a mode the host does not
know is ignored. Either way the host's `HELLO` carries `profile`, the knobs
in effect for this connection's compiles:

```json
"profile": {"mode": "balanced", "budget": 1073741824, "dense": 16,
            "segment_ms": 0.5, "timed_ms": 20.0, "keep_warm_ms": 2000,
            "prepare": true, "trim_after_ms": 2000}
```

`budget` is bytes; `segment_ms` and `trim_after_ms` are null when off
(High Performance never trims). The keys are informative: a client shows or
logs them and does not depend on any one. A knob the host's command line
fixed (`--budget`, `--timed`, `--keep-warm`) keeps its value in every mode.

`allocator_returns_free_pages` (added 2026-10-09, lane MEM-MODES) says
whether the host's allocator gives freed memory back to the system at once.
It is fixed when the host starts: on macOS a host started in Low Memory
(`--profile low-memory` or `FLASHTEX_PROFILE`) sets it, which halves its
footprint for a few percent of CPU time, and a later switch neither sets nor
clears it. A client that wants it for a host it starts passes the mode on
the command line.

**Message** (`0x07`, client → host, JSON): `{"profile": MODE}` switches the
mode live. The host applies it between compiles, in the order requests
arrive (a running compile finishes under the old mode), and answers with
`PROFILE` (`0x51`, host → client, JSON) `{"profile": {...}}`, the knobs now
in effect, as in `HELLO`. A smaller budget or dense window thins the
resident document's checkpoints at once and gives the freed memory back
before the reply. An unknown mode gets `ERROR` (`request`) and changes
nothing. The mode is the host's: with one host per document, it is that
document's.

### 6.10 `ATTEND`: where the user is (`attend-v1`)

An additive, capability-gated feature like `profile-v1` (§6.9). DESIGN.md
§1.2's edit row holds for the first key at a new place too, and until a
`COMPILE` the host does not know which place that is: a user clicks or
jumps somewhere and types a moment later.

**Message** (`0x09`, client → host, JSON), no reply:

```json
{"viewport": 445, "path": "book/probability-theory/discrete-random-variables.tex", "offset": 36497}
```

- `viewport`: the first page (0-based) on screen, always there.
- `path`, `offset`: the caret, as a `COMPILE` edit gives them: the path
  relative to `root`, and the byte offset in the file as every `COMPILE`
  sent before left it. Both or neither: a client leaves them out while the
  caret is in no file the host has, or in text it has not sent.

The latest `ATTEND` or `COMPILE` says where the user is. A client sends one
when a click, a jump, a search hit or an opened file puts the caret at a new
place, and once the caret has settled after arrow keys or a drag, never per
key: a keystroke's `COMPILE` carries its own place. A newer `ATTEND` replaces
the one before, which the host may still be working on. A `COMPILE` without
`edits` or `buffers` leaves it standing, and the host goes back to it
afterwards; one with either drops it, so a client that sends such a
`COMPILE` for something other than a key sends `ATTEND` again after it.
Only to a host that lists `"attend-v1"` in `HELLO.capabilities`.

It is **a hint**: it never changes what a compile produces and it starts no
compile. An idle host may use it to make the restart that a key at the
caret (first) or on the visible page needs, once per `ATTEND`; it leaves
that work at once for a `COMPILE`, unless the `COMPILE` is that key and
finishing the work first is quicker, and is idle again when it is done. A
client that never sends one loses only that head start. A place the host
cannot use (an unknown file, an offset or a page out of range) is ignored.

## 7. Errors

- **Decoding fails closed.** A frame of bad length, a body shorter than its
  layout, an unknown item opcode, an item that names a path, matrix,
  unsupported entry or colour space that does not exist, a colour of other
  than 1, 3 or 4 components (or, 3.3, of other than its colour space's
  count): the reader rejects the message and treats the connection as
  broken (reconnect and recompile). It never draws a partial page it could
  not decode.
- **Unknown** message kinds, section tags and JSON keys are skipped.
- `ERROR` `{"id"?, "code", "message"}`, codes: `version` (major mismatch;
  the host closes), `protocol` (not a frame, or not `HELLO` first; the host
  closes), `request` (a `COMPILE` it refuses: missing or bad field, `root`
  not an absolute directory, `main` outside it, the engine cannot start;
  the connection stays usable).
- **TeX errors are not protocol errors**: they arrive as `DIAGNOSTIC`s and
  `DONE.status = "error"`; the pages shipped before and after the error are
  valid.
- A page the engine could not express fully is flagged INCOMPLETE (§4.7),
  never silently approximated.

## 8. Swift decoding sketch

What the app lane needs is small: a byte reader, the frame loop, the page
decoder, and a Unix socket. No engine code is involved. This sketch
type-checks with `swiftc` (Swift 6, macOS 26) and, driven by a five-line
loop over a file of frames, decodes the display lists of all 82 parity
fixtures to the same 175 pages, 102,151 items and 93,509 glyphs as the Rust
reference decoder.

```swift
import Foundation

struct DLReader {
    let data: Data
    var i = 0
    init(_ d: Data) { data = d }
    mutating func take(_ n: Int) throws -> Data {
        guard i + n <= data.count else { throw DLError.truncated }
        defer { i += n }
        return data.subdata(in: data.startIndex + i ..< data.startIndex + i + n)
    }
    mutating func u8() throws -> UInt8 { try take(1).first! }
    mutating func u16() throws -> UInt16 { try le(UInt16.self) }
    mutating func u32() throws -> UInt32 { try le(UInt32.self) }
    mutating func i32() throws -> Int32 { Int32(bitPattern: try u32()) }
    mutating func f64() throws -> Double { Double(bitPattern: try le(UInt64.self)) }
    private mutating func le<T: FixedWidthInteger>(_: T.Type) throws -> T {
        let d = try take(MemoryLayout<T>.size)
        return T(littleEndian: d.withUnsafeBytes { $0.loadUnaligned(as: T.self) })
    }
}

enum DLError: Error { case truncated, badOpcode(UInt8), badReference, badColor }

enum DLItem {
    case glyph(font: UInt16, code: UInt16, x: Int32, y: Int32, col: UInt16)
    case rule(kind: UInt8, x: Int32, y: Int32, w: Int32, h: Int32)
    case path(Int), clip(Int), image(id: UInt32, matrix: Int), form(id: UInt32, matrix: Int)
    case save, restore, fill([Double]), stroke([Double]), matrix(Int), span(UInt32)
    case textRender(UInt8), unsupported(Int)
}

struct DLPage {
    var index: UInt32 = 0, flags: UInt32 = 0, width: Int32 = 0, height: Int32 = 0
    var counts = [Int32](repeating: 0, count: 10)
    var box = [Double](repeating: 0, count: 4)
    var hash = Data()
    var matrices: [[Double]] = []          // 1-based on the wire; 0 = identity
    var items: [DLItem] = []
    // paths, links, dests, unsupported: same pattern (spec §4.4, §4.5)
}

func decodePage(_ body: Data) throws -> DLPage {
    var r = DLReader(body), p = DLPage()
    p.index = try r.u32(); p.flags = try r.u32()
    p.width = try r.i32(); p.height = try r.i32()
    for k in 0..<10 { p.counts[k] = try r.i32() }
    for k in 0..<4 { p.box[k] = try r.f64() }
    p.hash = try r.take(32)
    for _ in 0..<(try r.u32()) {
        let tag = try r.u32(), len = Int(try r.u32())
        var s = DLReader(try r.take(len))
        switch tag {
        case 1:  // MATRICES
            for _ in 0..<(try s.u32()) { p.matrices.append(try (0..<6).map { _ in try s.f64() }) }
        case 3:  // ITEMS
            while s.i < len {
                let op = try s.u8()
                switch op {
                case 0x01: p.items.append(.glyph(font: try s.u16(), code: try s.u16(),
                                                 x: try s.i32(), y: try s.i32(), col: try s.u16()))
                case 0x02: p.items.append(.rule(kind: try s.u8(), x: try s.i32(), y: try s.i32(),
                                                w: try s.i32(), h: try s.i32()))
                case 0x03: p.items.append(.path(Int(try s.u32())))
                case 0x04: p.items.append(.clip(Int(try s.u32())))
                case 0x05: p.items.append(.image(id: try s.u32(), matrix: Int(try s.u32())))
                case 0x06: p.items.append(.form(id: try s.u32(), matrix: Int(try s.u32())))
                case 0x07: p.items.append(.save)
                case 0x08: p.items.append(.restore)
                case 0x09, 0x0A:
                    let n = Int(try s.u8())
                    guard [1, 3, 4].contains(n) else { throw DLError.badColor }
                    let c = try (0..<n).map { _ in try s.f64() }
                    p.items.append(op == 0x09 ? .fill(c) : .stroke(c))
                case 0x0B: p.items.append(.matrix(Int(try s.u32())))
                case 0x0C: p.items.append(.span(try s.u32()))
                case 0x0D: p.items.append(.textRender(try s.u8()))
                case 0x0E: p.items.append(.unsupported(Int(try s.u32())))
                default: throw DLError.badOpcode(op)
                }
            }
        default: break  // PATHS, LINKS, DESTS, UNSUPPORTED as §4; unknown tags skipped
        }
    }
    return p
}

/// Frames from the host socket: 4-byte length, kind, body.
func readFrame(_ fd: Int32) throws -> (UInt8, Data)? {
    func readExactly(_ n: Int) throws -> Data? {
        var buf = Data(count: n), got = 0
        while got < n {
            let r = buf.withUnsafeMutableBytes { read(fd, $0.baseAddress! + got, n - got) }
            if r == 0 { if got == 0 { return nil }; throw DLError.truncated }
            if r < 0 { throw POSIXError(.init(rawValue: errno)!) }
            got += r
        }
        return buf
    }
    guard let head = try readExactly(4) else { return nil }
    let len = Int(head.withUnsafeBytes { UInt32(littleEndian: $0.loadUnaligned(as: UInt32.self)) })
    guard len >= 1, len <= 1 << 28, let rest = try readExactly(len) else { throw DLError.truncated }
    return (rest.first!, rest.dropFirst())
}

func connect(to path: String) throws -> Int32 {
    let fd = socket(AF_UNIX, SOCK_STREAM, 0)
    var addr = sockaddr_un(); addr.sun_family = sa_family_t(AF_UNIX)
    withUnsafeMutableBytes(of: &addr.sun_path) { raw in
        path.utf8CString.withUnsafeBytes { src in
            raw.copyMemory(from: UnsafeRawBufferPointer(rebasing: src.prefix(raw.count - 1)))
        }
    }
    let ok = withUnsafePointer(to: &addr) {
        $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
            Darwin.connect(fd, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
        }
    }
    guard ok == 0 else { throw POSIXError(.init(rawValue: errno)!) }
    return fd
}
```

Drawing a decoded page into a `CGContext` whose space is top-left, y-down
points (as `GlyphRunRenderer` draws v2): flip once with
`ctx.concatenate(CGAffineTransform(a: 1, b: 0, c: 0, d: -1, tx: 0, ty: H))`
for stream-space items (paths, images, forms, glyph matrices), and place
glyph origins at `(x / 65781.76, y / 65781.76)` in the unflipped space; map
SAVE/RESTORE to `saveGState`/`restoreGState` and CLIP to `addPath` + `clip`.

## 9. What the app lane needs (checklist)

1. Start `flashtex-host --socket <per-document path> --s0-cache <app cache>/s0`
   (from the app bundle's helper directory, as a separate process) with
   `FLASHTEX_POOL` in its environment when a document opens; wait for its
   "listening" line; show `HELLO.texmf` (which TeX Live, whether the format
   is ready) in the app.
2. Say `[3, 2]` and compile with `"incremental": true` (and, for a
   trusted project, `"external_tools": "auto"`; show `TOOL` `run`/`done` as
   a status line and treat `settled` as "bibliography and index current"): on each keystroke
   (debounced as the app likes) send `COMPILE` with the changed file's
   `edits` (or its `buffers`) and the shown page as `viewport`; replace the
   pages that arrive, mark the `PAGES` stale ranges, drop pages past
   `count`, and apply re-declared spans from `SOURCES`.
3. Decode §2 frames and §4 pages (sketch above; the Rust crate is the
   reference, `crates/display-list-v3/src/page.rs`), resources (§5) and
   control messages; keep a font store keyed by `key`, send its keys as
   `have_fonts`.
4. Type 1 glyphs (DESIGN §6.2): Core Text cannot load Type 1 since
   Ventura, so the renderer converts each program once (to an in-memory
   CFF/OpenType font) or rasterises through FreeType, and draws
   `encoding[code]` with the glyph matrix; the gate is zero pixel
   difference against Core Graphics' rendering of `DONE.pdf`.
5. Rules by kind (§4.4), paths and clips, images from `file` (and PDF pages
   through `CGPDFDocument`), forms as cached sub-lists.
6. Pages flagged INCOMPLETE: render `DONE.pdf`'s page instead, or overlay.
7. Cache rasters by `hash` (§4.6), links from `LINKS`/`DESTS`, SyncTeX from
   `SOURCES` + SPAN/`col`; draw `LINK_BORDERS` over the raster, from the
   page last received (§4.5).
8. Keep this behind a flag next to v2 until the preview parity gate passes.
9. Fonts beyond Type 1 (lane P3-FONTS-2): send `"font_formats": ["type3",
   "truetype", "opentype"]` in `COMPILE` once each is drawn. `type3`:
   decode §5.1.1 (`resource::Type3Bitmaps` in Rust) and draw each glyph's
   mask as an image mask in the current fill colour with the matrix
   [`width` 0 0 `height` `llx` `lly`] × `font_matrix` × the glyph matrix;
   `truetype`/`opentype`: Core Text loads both from the program's bytes
   (`CTFontManagerCreateFontDescriptorFromData`); draw the glyph named
   `encoding[code]` (`CGFontGetGlyphWithGlyphName`), or for a subfont the
   glyph `cmap` gives `subfont[code]`. Pages whose fonts carry `problem`
   are INCOMPLETE: draw them from `DONE.pdf`.
10. Accept `diag-v1` (§6.7) and feed the Problems panel from `DIAG`s:
    `file`/`line`/`col`/`range` for the underline, `trace` and `help` as
    sub-rows, `span` to keep a row on its line across edits.

## 10. Limits of version 3.3

- Extended graphics state (`gs`) other than constant alpha (§4.9) and
  luminosity soft masks (§4.10), function shadings, patterns, separation
  colour spaces, inline images and text clipping are flagged INCOMPLETE,
  not expressed.
- The LaTeX host also flags INCOMPLETE (lane RENDER-AUDIT,
  `fixtures/preview-probes`): a form drawn with a pen or text state other
  than a new page's, and for a client without `form-state` a form drawn in
  another colour or text render mode (§4.3), when the form reads what
  differs there. What a form reads is known once pdfTeX writes it, which
  for a non-immediate `\pdfxform` is after the first page that draws it:
  that page is sent as the host can tell then (as an earlier compile built
  the form, else INCOMPLETE) and sent again when the form is written, if
  that changes it (§6.4). It flags an included PDF page drawn in a colour,
  text render mode, pen or text state other than a new page's (pdfTeX
  writes it as a form: the `IMAGE` is drawn from §4.3's state), when the
  page's content paints with what differs before it sets it (read from the
  file; pdfTeX's own pages begin `0 g 0 G`): for a client without
  `image-state`, and for one with it where that state cannot be told
  (§5.2). It also flags stroked text (modes 1, 2) whose pen is not a new
  graphics state's or whose CTM scales or turns it, for a client without
  `line-state` (§11.4); and a glyph a `\pdfliteral` shows in a code TeX has
  not typeset in that font (it is not in the PDF's font subset, and past
  `/LastChar` its width is 0).
- TrueType, OpenType and Type 3 (PK) fonts reach a display list (§5.1,
  §5.1.1) for a client that asks for them; a Type 3 font from a `.pgc`
  file, and a PK font on the compile that first makes its PK file, are
  flagged INCOMPLETE (`problem`).
- DVI mode (`\pdfoutput=0`) and `\pdfdraftmode` pages carry no geometry.
- A `/CropBox` from `\pdfpageattr` or `\pdfpagesattr` is not carried
  (§4.7): the Mac client shows the page's MediaBox where a viewer shows the
  CropBox, in the display list's drawing and in its PDF fallback and
  reference alike. Showing it needs a client change and a field for it.
  A MediaBox that `\pdfpagesattr` alone gives a page (its `\pdfpageattr`
  names `/MediaBox` without giving one) makes the page INCOMPLETE.
- One resident engine per host process, for one document at a time (the
  app runs a host per open document); an `export` runs its own process.
- The resident engine is not interrupted inside a page: a newer `COMPILE`
  waits for the running one's page (and, today, for the rest of its run,
  which the next compile then starts from).
- External tools (3.2): bibtex, biber and makeindex (latexmk's defaults),
  and nomencl's makeindex and makeglossaries (the custom rules latexmk ships
  for them; makeglossaries in its makeindex mode, built in); xindy (its
  style is a program; a glossary made with it is a `skip`), bib2gls (a
  `skip`), splitindex, pythontex and
  other custom latexmk rules are not run. What a tool made is remembered per host process: a new host runs
  each needed tool once more (its unchanged output is not re-installed, so
  no recompile follows).
- S₀ persisted with `--s0-cache` does not carry source spans: after a
  reopen, material made before `\begin{document}` (none that a page shows,
  in practice) has no span.
- Typst (3.3, §11): the Typst host produces E1–E7 (E3–E6 for a client
  that accepts them) and answers `RESOLVE`/`LOCATE` (E8).

## 11. Version 3.3: the Typst host's additions

3.3 carries what a Typst document draws and v3.2 cannot express (DESIGN.md
§15.1, §15.4: E1–E8). Its producer is `flashtex-typst-host` (`typst-host/`,
MIT, its own workspace), which speaks this protocol (§6) for one open
`.typ` document per process. The LaTeX host is never required to send any
of it. Everything here is additive: JSON keys, section tags and message
kinds a 3.2 reader skips (§3), and item opcodes sent only to a client that
asked for them (§11.7).

What the Typst host sends today is marked **produced**; the rest is
specified, decoded by the reference crate, and not yet produced. Produced
or not, a class of items needs its 2×/3× pixel gate row in DESIGN.md §15.5
(the app's renderer against typst-pdf's PDF) before a page using it is
drawn rather than flagged INCOMPLETE: until then the Typst host sends the
items **and** flags the page INCOMPLETE, with an UNSUPPORTED entry
"…: pixel gate row pending (DESIGN.md §15.5)", so the client shows
`DONE.pdf`. The host's `--draw-ungated` drops that flag, for measuring the
rows only. Pending today: ICCBased and Separation colours
(`FILL_COLOR_CS`, `STROKE_COLOR_CS`), alpha other than 1, stroked glyphs,
raster images (`IMAGE` with `data`), PDF islands (§11.5). Colour glyphs
(drawn by typst-pdf as Type 3 procedures) are neither islanded nor drawn
yet: a page with one is INCOMPLETE whatever the client accepts.

For a Typst document **the PDF** of §4.2 and §4.4 is typst-pdf's export of
the same compile (`DONE.pdf`; the host's per-page positions come from a
one-page export of the page, whose content stream draws the same).
Positions, colours and paths are the numbers that PDF draws with, read as
§4.2 says.

### 11.1 `FONT.format` `opentype` with glyph ids (E1; produced)

A Typst font resource is one **font instance**: a font file, a face in it,
and variation coordinates. Its `FONT` has `format` `opentype` (whatever the
outlines: `outlines` says which) and these JSON keys instead of the TeX
ones:

| key | meaning |
|---|---|
| `glyph_ids` | `true`: a GLYPH's `code` is the **glyph id** in the face (no `encoding`) |
| `face_index` | the face in a collection (`.ttc`/`.otc`), else 0 |
| `units_per_em` | the face's units per em |
| `font_matrix` | `"1/upm 0 0 1/upm 0 0"`: glyph space to text space |
| `outlines` | `cff` (CFF or CFF2) or `truetype` (`glyf`) |
| `variations` | `[[tag, value], ...]`: the variation coordinates (`wght` 700, …), in the font's axis units; `[]` for the default instance |
| `family`, `ps_name` | the family and PostScript name, for display and font-list checks |
| `file` | the font file the host read (absolute path) |
| `program_sha256`, `program_bytes` | of the whole file |
| `program_from` | `accept` `font-program-refs`: the id of an earlier `FONT` on this connection that carried this program (another instance of the same file); the program is then empty |

The program is the **whole font file** (a collection included): Core Text
and FreeType load it from the bytes and select `face_index`, then apply
`variations`. The PDF embeds a CFF or TrueType subset of the same outlines
(an instanced one for a variable font) whose hints and outlines are the
file's (DESIGN.md §15.5), so the pixels are the same.

The program is sent once per connection: in the first `FONT` that takes it,
and, to a client that accepts `font-program-refs`, never again
(`program_from`); to any other client it is sent whole in every `FONT`,
bounded per compile by the host (`--font-program-budget`; past it the
compile fails with a diagnostic rather than silently dropping a font). A
client that accepts `font-files` may receive an empty program with `file`
and `program_sha256` for any font: it reads the file itself and must refuse
it (and reconnect without `font-files`) when the file's SHA-256 differs.
This keeps 20 MB CJK collections off the socket.

`key` = SHA-256(`"display-list-v3 font\0"`, `"opentype"`, `0x00`,
SHA-256(file), `"\0face\0"`, `u32 face_index`, then for each variation
coordinate in order `"\0var\0"`, the tag's four bytes, `f32 value`)
(`resource::opentype_font_key`). It depends on neither the id, the path
nor the font's names.

A 3.1 or 3.2 client, or one that does not list `opentype` in
`COMPILE.font_formats`, gets every Typst page with glyphs INCOMPLETE (the
fonts' programs empty) and draws `DONE.pdf`.

### 11.2 `ORIGINS` and `PAGE_META` for Typst pages (E2, E7; produced)

**`ORIGINS`** (section 7, §4.2) carries every GLYPH's origin as the
reference viewer computes it from the PDF's content stream (typst-pdf's,
§11): one `f64[2]` per GLYPH, in item order. A Typst page always has it.
Typst's own frame positions are not enough: typst-pdf (krilla) writes
positions in f32, so the frame positions miss the PDF's by up to 6 × 10⁻⁵
bp, which moves 31–5,324 pixels at 2× and 3× (DESIGN.md §15.5). The GLYPH's
own x and y are those origins rounded to sp (§4.2), its glyph matrix (MATRIX)
is the linear part of the PDF's text rendering matrix as the viewer computes
it, and every PATH and CLIP of a Typst page carries the PDF's own path: its
CTM, segments and line state as the content stream writes them (§4.4), not
Typst's frame numbers (the frame's rules miss the PDF's by up to 4.8 × 10⁻⁵
bp, enough for 408 pixels at 3×: `docs/evidence/typst-t0-2026-10-04/`).

**`PAGE_META`** (section 8) is a UTF-8 JSON object:

| key | meaning |
|---|---|
| `engine` | `"typst"` (a LaTeX page has no `PAGE_META`) |
| `number` | the page's logical number (Typst's page counter at the page) |
| `label` | the page label the PDF gives the page (`/PageLabels`), when there is one |
| `bleed` | `[left, top, right, bottom]` in bp: the page's bleed; `box` (the MediaBox) includes it |
| `trim` | `[x0, y0, x1, y1]` in bp, stream space: the TrimBox, when the page has bleed |

`counts` stay TeX's and are zero on a Typst page.

### 11.3 Colour spaces and constant alpha (E3; produced)

Every page of a plain Typst document paints in **ICCBased** colour spaces
(sRGB, and a grey profile), and Typst also has spot colours and constant
alpha. A client that accepts `color-spaces` may receive:

**`COLORSPACES`** (section 10): `u32 n`, then n colour spaces, numbered
1..n in order:

```
u8 kind
kind 1, ICCBased:   u8 n (components: 1, 3 or 4); u32 len; u8[len] profile
                    (the ICC profile bytes as the PDF's stream decodes them)
kind 2, Separation: u16 len; u8[len] colorant (the name, decoded from the PDF name);
                    u32 alternate: 0x80000001 DeviceGray, 0x80000003 DeviceRGB,
                       0x80000004 DeviceCMYK, else the number of an
                       earlier ICCBased entry of this section;
                    u8 m; f64[m] c0; f64[m] c1; f64 e
                    (the tint transform, a PDF Type 2 function over [0, 1]:
                     alternate = c0 + t^e × (c1 − c0))
```

**`FILL_COLOR_CS`** / **`STROKE_COLOR_CS`** (`0x0F`, `0x10`): `u32 cs` (1..n
of `COLORSPACES`), `u8 n`, then the n components the PDF's `scn`/`SCN`
writes (for a Separation, n = 1: the tint), read as §4.2 reads a number. A
component count other than the space's is a corrupt page (§7).
`FILL_COLOR`/`STROKE_COLOR` (`0x09`, `0x0A`) remain the Device spaces.

**`FILL_ALPHA`** / **`STROKE_ALPHA`** (`0x11`, `0x12`): `f64`, the PDF's
`ca` / `CA` from the `ExtGState` the content stream selects with `gs`. Both
are graphics state: SAVE/RESTORE scope them. Of an `ExtGState`, v3.3
carries `ca`, `CA` and `LW` only (`/SMask /None`, `/BM /Normal` or
`/Compatible` and `/AIS false` are their defaults): a glyph, path or image
painted while any other key is in effect (a soft mask, a blend mode,
overprint, a transfer function, ...) makes the page INCOMPLETE.

**Colours are the PDF's** (spec §4.2's reading of each `scn`/`SCN`, `g`,
`rg`, `k` operand, and each `ca`/`CA`), for every glyph and path, whichever
space carries them: the Typst host reads them from typst-pdf's export with
the positions (§11.2). ICCBased spaces carry the PDF's profile bytes.

A Separation's tint transform is read as PDF 32000-1 §7.10.3 defines a
Type 2 function: `C0` defaults to `[0]` and `C1` to `[1]`, `/Domain` must
be `[0 1]`, and `C0`/`C1` must have the alternate space's component count;
anything else fails the page's derivation (INCOMPLETE).

Without `color-spaces` the Typst host draws ICCBased sRGB and grey as
DeviceRGB and DeviceGray with the same components and flags a page that
uses alpha or a spot colour INCOMPLETE; it sends no `COLORSPACES` and none
of `0x0F`–`0x13`. (Whether that is pixel-exact for non-black colour is a
gate row, DESIGN.md §15.5.)

### 11.4 Stroked glyphs: `LINE_STATE` (E4; produced)

**`LINE_STATE`** (`0x13`, `accept` `line-state`): the line width, cap, join,
miter limit, dash array and phase (the same encoding and meaning as a
path's stroke, §4.4) for glyphs drawn with text render mode 1 (stroke) or 2
(fill, then stroke), as the PDF's `w`, `J`, `j`, `M`, `d` set them before
the text object. It is graphics state (SAVE/RESTORE scope it). Without
`line-state` a page with stroked text is INCOMPLETE.

**For glyphs the width, dash array and phase are in stream space**, because
a GLYPH carries only the glyph matrix, not the CTM the PDF strokes under.
The PDF's `w` and `d` are user space; under a CTM whose linear part is a
similarity, `[a b −b a]` or `[a b b −a]`, a circular pen of width `w` in
user space is one of width `w × s` in stream space, with
`s = sqrt(a·a + b·b)` in binary64 (each product, the sum and the square root
correctly rounded). The Typst host sends the width, the dashes and the phase
multiplied by `s`; the cap, join and miter limit are unchanged. A client
strokes the glyph's outline, mapped by the glyph matrix, with that pen in
stream space. Under a CTM that is not a similarity (a non-uniform scale, a
skew) the pen is no circle and has no one width: the page is INCOMPLETE.

The LaTeX host sends LINE_STATE too (pdfrender's and bookcover's outlined
text: `1 j 1 J 1 Tr 1.99252 w` under a scale), to a client that lists
`line-state` in `accept`, 3.3 or not, as for `alpha` (§4.9). It reads
the CTM as the viewer does (the ORIGINS reading, §4.2) and sends a pen
only before stroked glyphs whose pen differs from the one the client has;
a FORM starts with a new graphics state's. It sends only an undashed pen
of width above 0 under a CTM whose linear part is a scale turned by a
multiple of 90°, `[s 0 0 ±s]` or `[0 s ±s 0]`: Core Graphics dashes a
PDF's stroked text otherwise than a context's stroked glyphs (up to 835 px
apart in the Mac preview's test), and strokes it under other turns up to 9
levels apart, so such pages stay INCOMPLETE. A client that does not accept `line-state` gets each
LINE_STATE as an UNSUPPORTED item, the stream INCOMPLETE, as before.
LINE_STATE is the glyphs' pen only: the line state an included PDF page
starts from is IMAGE_LINE_STATE (§5.2), in user space. The
Mac preview strokes with the pen in the stream's space (measured: 0 px
apart from Core Graphics' rendering of the PDF at 1, 2, 2.86 and 4 px/pt
for round, bevel and miter pens, mode 1 and 2, upright and a quarter
turned).

### 11.5 Images from bytes and PDF islands (E5, E6; produced)

Typst images come from bytes as often as from files (`image(bytes)`,
packages), and typst-pdf re-encodes them. For a client that accepts
`image-data`, an `IMAGE` (§5.2) may say `"data": true` instead of naming a
`file`: its bytes follow in an **`IMAGE_DATA`** frame (`0x4D`) sent right
after it:

```
u32 id                 the IMAGE's id
u32 n                  parts, then n × { u32 len; u8[len] }:
                       the image data;
                       then, when the IMAGE says "smask": true, the soft mask
                         samples, 8 bits per pixel, rows top first;
                       then, when the IMAGE says "icc": true, the ICC profile
```

The parts present follow in that order (`n` is 1, 2 or 3): an image with a
profile and no soft mask has the profile as its second part. `raw` samples
are rows top first, each row `width × components × bits / 8` bytes rounded
up (16-bit samples big-endian, as the PDF has them).

**The Typst host (E6).** For a raster image the host sends what typst-pdf's
export draws: the image XObject's samples after Flate (`type` `raw`;
typst-pdf has already converted the file to 8-bit grey or RGB, or CMYK),
or the JPEG it passes through (`type` `jpeg`), its `/SMask` samples and
the ICC profile of its `ICCBased` space, drawn by an IMAGE item whose
matrix is the CTM at the PDF's `Do`. An image is sent once per connection
(its `key` is the SHA-256 of these keys and its streams), and the walk
finds each `Do` where the frame puts the image (the unit square's corners
within 0.01 bp; a JPEG's EXIF orientation as typst-pdf draws it). What a
v3.3 IMAGE cannot carry -- a `/Decode` array (an inverted CMYK JPEG), an
image mask, a colour-key mask, a soft mask of another size, an image under
constant alpha or any other ExtGState key (§11.3) -- flags the page
INCOMPLETE. So does an image past the per-compile budget of IMAGE_DATA
bytes (`--image-budget`, default 128 MiB, counted before anything is
decoded), or one whose IMAGE_DATA would pass the frame limit (§2), so that
no image can end the connection. Streams are inflated to at most their
expected size (an image's samples) or 256 MiB, and an ICC profile is read
up to 4 MiB; past that the page is INCOMPLETE. Measured on Typst's test
suite: every raster image of the 2,622 snippets that compile (71) is the
PDF's bit for bit, CTM and pixels (`examples/positions_suite.rs`).

3.3 `IMAGE` keys:

| key | meaning |
|---|---|
| `data` | `true`: the bytes are in `IMAGE_DATA`, not in `file` |
| `type` | besides §5.2's: `gif`, `webp` (the file's bytes), and `raw`: the samples of the PDF's image XObject |
| `components`, `bits` | `raw`: components per pixel (1, 3, 4) and bits per component |
| `interpolate` | the PDF's `/Interpolate` (Typst's `smooth` scaling) |
| `smask`, `icc` | parts 1 and 2 are present |
| `island` | `true`: a **PDF island** (E5), below |

For parity a client draws **the pixels the PDF has**: the host sends `raw`
samples (what typst-pdf wrote, after its decoding and colour conversion)
unless the PDF carries the file's own bytes (a JPEG it passes through), when
`type` is `jpeg` and the data is the file.

**PDF islands (E5).** What v3 cannot draw item by item — gradients
(conic included), tilings, SVG and PDF images, gradient-filled or
gradient-stroked text, a gradient page fill — the Typst host sends as a
one-page PDF: an `IMAGE` with `"type": "pdf"`, `"island": true`,
`"data": true`, `page` 1, `page_box` `media`, `width`/`height` and
`orig_x`/`orig_y` (bp) of its box, drawn by an IMAGE item whose matrix maps
the island's page space to stream space (§5.2); its one part is the PDF.

The Typst host exports, untagged, a page **of the page's own size and
bleed** holding only that construct, inside the same chain of frames
(sizes, hard or soft), groups, transforms and clips as on the page (a page
fill: an empty page with that fill). typst-pdf then composes the same
transforms in the same order, so the island's content stream carries the
page's own numbers, the island's box is the page's, and the IMAGE item's
matrix is the identity. A client draws it clipped as the display list's
clip stack says (the island repeats its groups' clips). An island is sent
once per connection while a page the client holds uses it; an image or
island id no held page uses is released after the compile and rebound by
a later one (§5), so moving an island on every edit does not grow the
client's store. A page that would need an island but whose client does
not accept `image-data` is INCOMPLETE.

*Measured (2026-10-04, `examples/positions_suite.rs`):* on Typst's test
suite, the 828 islands of the 2,622 snippets that compile all have the
page's box, and every glyph (1,466), path (754) and XObject their content
streams show is, in order, one the page's content stream shows bit for bit
(the independent checker's `check_island`); with `--draw-ungated` (no
pixel gate yet, §11), the only pages INCOMPLETE for a client that accepts
`color-spaces`, `line-state` and `image-data` are the 26 with colour
glyphs. An island export took 10 ms on average (at most 177 ms) and 15 kB
(at most 236 kB), under load. That the
client's drawing of an island equals the page's pixels at 2× and 3× is a
**belief** until its gate row passes (DESIGN.md §15.4).

### 11.6 On-demand source mapping: `RESOLVE`, `LOCATE` (E8; produced)

Re-declaring every span of a long Typst document after each edit costs
about 0.5 s at 300 pages (DESIGN.md §15.4), so a host that lists
`resolve-v1` in its `HELLO` capabilities also answers queries:

- `RESOLVE` (`0x05`): `{"id", "compile", "page", "x", "y"}` — click →
  source: the point (x, y) in page space (sp) of page `page` (0-based) of
  compile `compile`. Reply `RESOLVED` (`0x4E`): `{"id", "file", "line",
  "column", "byte"}` (1-based line, 0-based byte column, byte offset in the
  file), or `{"id", "none": true}`.
- `LOCATE` (`0x06`): `{"id", "compile", "file", "byte"}` — source → page:
  reply `LOCATED` (`0x4F`): `{"id", "positions": [[page, x, y], ...]}` (page
  space, sp), empty when nothing is drawn from there.

`compile` names the compile whose pages the client shows; a host that has
compiled since answers `{"id", "stale": true}` and the client asks again.
The ids are the client's, separate from compile ids. The replies may
interleave with a compile's frames.

**The Typst host** answers with typst-ide's `jump_from_click` and
`jump_from_cursor` over the document of the compile whose pages it last
sent (a follow-up compile, §11.9, keeps the id). Page space is §4.1's: sp
from the top-left corner of the page box, bleed included, y down; Typst's
frame begins inside the bleed, which the host subtracts from a click and
adds to a position. `RESOLVED`'s `byte` is where the clicked glyph's text
node starts in the file, as Typst records it. A click on a link (a jump,
not a source position) and a click on nothing answer `"none": true`.
`LOCATED` gives, for each place the source position is drawn, the origin
(on the baseline) of the first glyph of the text node holding it, so a
client scrolls to the run. Only a project file the shown compile read
has positions (packages, other roots and paths no compile read have none):
the host looks the path up among the sources it holds and never makes a
new file id for a client's path (ids are global and finite). The host answers between compiles: a RESOLVE or
LOCATE sent during a compile is answered after its `DONE`, from its pages.
A request without `id` is an `ERROR` (`request`).

### 11.7 Negotiation

The client says `[3, 3]` in `HELLO` and lists in `accept` (§6.2) what it
draws: `color-spaces` (§11.3), `line-state` (§11.4), `image-data` (§11.5),
`font-program-refs` and `font-files` (§11.1). The host lists in
`capabilities` what it can send: the Typst host says `opentype-glyphs`,
`origins-f64`, `page-meta`, `font-program-refs`, `color-spaces`,
`line-state`, `image-data` and `resolve-v1` (§11.6). An item opcode or message the client did not accept
is never sent: the host flags the page INCOMPLETE instead (§4.7). A host may
send sections 8 and 10 to any 3.x client; a reader that does not know them
skips them.

`DIAGNOSTIC` (§6.4) gains, in 3.3, `column` (the 0-based byte column of the
diagnostic's start, with `line`) and `hints` (an array of strings).

### 11.8 Packages and the project's lock (Typst host; produced)

The Typst host resolves `#import "@ns/name:version"` from, in order, the
project (`typst-packages/<ns>/<name>/<version>/`, vendored), the host's
read-only package paths (`--package-path`), its package cache
(`--package-cache`) and, for `@preview` only, the Universe or a mirror
(`--package-mirror`). It reads a package's files only inside that package's
canonical root, as it reads the project's only inside the project root;
it opens each file by walking from that root with `O_NOFOLLOW`, so a
symlink swapped in after the check is not followed. A mirror must be
`https://` (redirects only to https) or a local `file://` directory;
`http://` is refused.
**It never fetches unless the compile allows it**: offline is the default,
and `--offline` overrides any client. The app allows it after its first-use
consent sheet (DESIGN.md §15.2). Each project's **lock**,
`flashtex-typst.lock` in `root` (a TOML subset the host writes, meant to be
committed), records the SHA-256 of each fetched package's tarball and of
each font file the document's text uses. The host writes it under an
exclusive `flock` on the project root, re-reading it first (so two hosts
of one project lose nothing), to a new file renamed over it (never through
a symlink); tables and keys of a later version are kept verbatim. Its
first line is a stamp, the SHA-256 of the rest as the host wrote it: a lock
changed outside FlashTeX since (no stamp, or a stamp that does not match) is
never overwritten — a `DIAGNOSTIC` with `"kind": "lock"` says so — until a
`COMPILE` says `"lock": "update"`. A project whose directory or lock is not
writable, or whose root another host keeps locked for more than 2 s (the
host never waits longer), is not written: what the host records is kept in
memory for the session, checked from there and merged with the file when
it is re-read, and one `DIAGNOSTIC` with `"kind": "lock"` says so.

`COMPILE` keys:

| key | meaning |
|---|---|
| `packages` | `offline` (default): use only what is on disk; `online`: this compile may fetch a missing `@preview` package |
| `lock` | `record` (default): check the lock and add what it lacks; `update`: also re-record the fonts as the document uses them now (accepting changed fonts; a package's hash is never replaced); `off`: record nothing and write nothing, report nothing about fonts, but still refuse a package tarball whose hash the lock knows otherwise |

A missing package never makes a compile wait for the network: the host
starts the fetch on its own thread; the compile that started it waits at
most 200 ms, any other compile not at all, and otherwise fails with a
located `DIAGNOSTIC` at the import ("downloading @preview/x:1.2.3 …"). A
fetched tarball, or a cached package's tarball, whose SHA-256 differs from
the lock's entry is refused with a located error and never unpacked or
used; the lock is never changed to accept it. A tarball is unpacked only
if every entry is a regular file or directory inside the package (no `..`,
no absolute path, no link or device) and there are at most 20,000 entries
and 256 MiB in all; otherwise it is refused with a located error, not kept
and not recorded. A cached package's unpacked
files are checked against its tarball once per host process (same files,
same bytes, nothing more); a tree that differs is replaced by a fresh
unpack of the tarball before any file is read. A failed fetch is retried
after 5 s, doubling up to 5 minutes; until then a compile that needs the
package reports the failure without fetching.

**`PACKAGE`** (`0x50`, host → client, JSON; only to a client whose `HELLO`
`accept` lists `packages-v1`, a capability the Typst host lists): what
happened to a package, outside any compile's frames (between compiles, or
interleaved with one like a diagnostic):

```json
{"package": "@preview/cetz:0.3.1", "event": "ready", "sha256": "…", "bytes": 123456}
```

`event`: `needed` (a compile needed it offline: the app may ask the user
for consent, then compile with `"packages": "online"`), `fetching`, `ready`
(compile again), `failed` (with `message`). The reference decoder reads it
as `Event::Package`. The fetch uses the system `curl` (an absolute path,
without the user's `.curlrc`) with a FlashTeX User-Agent, restricted to the
mirror's URL scheme and to 64 MiB, counted while reading.

**Font notes.** After each compile's `DONE` (never before its pages: it may
hash font files) the host records new fonts and checks the lock's fonts
against the installed ones; what it finds goes with **the next compile**
(a `DIAGNOSTIC` after `DONE` would fall outside the compile's frames), and
with every compile after until it is fixed, as a
`DIAGNOSTIC` `{"severity": "warning", "kind": "font", "file": <the lock>,
"message"}` for a recorded font that is missing, replaced by another
variant, or a different file (another SHA-256): an unknown family is only a
quiet warning in Typst, and a different file reflows the document. `kind`
`lock` reports a lock that cannot be read or written (a symlink, a newer
version); such a lock is never overwritten. `HELLO.typst.packages`
describes the host's setup: `{"lock", "vendor", "cache", "mirror",
"offline"}`.

### 11.9 The Typst host's seeded compiles and their check

For an incremental `COMPILE` (not `export`), the Typst host runs Typst's
layout loop seeded with the previous compile's introspection (DESIGN.md
§15.3): usually one layout iteration instead of about four. `DONE` says
how each compile ran:

| key | meaning |
|---|---|
| `seeded` | `true`: the seeded loop produced the pages; `false`: Typst's standard compile did (the first compile, an export, an error, or the seeded loop declined) |
| `iterations` | the seeded loop's layout iterations (0 when `seeded` is false) |
| `verified` | `true`/`false`: the pages were checked against the standard compile and were equal/different; `null`: not checked yet |
| `verify_ms` | what the check cost |
| `stages` | where the time to the first page went, in ms (informative; keys may be added): `prev_lock_ms` and `prev_evict_ms`, what the previous compile did after its `DONE` (the lock's check, `comemo::evict`); `queued_ms`, how long this `COMPILE` waited for the host; `apply_ms` (writing `buffers`/`edits`), `typst_ms` (the compile), `hash_ms` (every page's hash); and for the first page sent, `first_positions_ms` (its export, `first_export_ms`, and reading it, `first_pdf_read_ms`), `first_convert_ms`, `first_span_ms` (resolving its source spans) and `first_write_ms` (its frames on the socket) |

The host checks a seeded compile against the standard one, either before
sending its pages (`--verify every`: the standard pages are sent when
they differ) or **when idle** (the default: after a second without a
message from the client). When the idle check finds different pages, the
host compiles again by itself, as for external tools (§6.4): a follow-up
compile with the last compile's `id` and `"cause": "verify"` (`STARTED`,
the pages that differ, `PAGES`, `DONE`), which a client treats like any
compile. A newer `COMPILE` comes first: the check runs only while the
client is quiet.

### 11.10 The Typst host's watchdog

A Typst compile cannot be cancelled (a WASM plugin runs without a fuel or
memory limit; a `for` over a huge range is unbounded), so the Typst host
watches its own compiles (the first of two layers; the app, the second,
restarts a host on any exit): when **the compile itself** (not the socket
writes, the export, font hashing or eviction after it, so that a slow
client never gets a healthy host killed) runs longer than its wall-time budget
(`--watchdog-secs`, default 10 s; `--watchdog-cold-secs`, default 180 s, for
the first compile of a document and for the idle check of §11.9, both standard
compiles; a 722-page document took 73 s cold to its first page on a loaded
machine, so the app should raise it from a document's last cold time), or the
process's resident memory passes
its ceiling (`--rss-ceiling-mb`, default 8192, since a healthy 1,000-page
document passes 4 GB during an incremental compile; 0: none), it writes one line
to stderr, `flashtex-typst-host: {"watchdog": "wall"|"rss", "id", ...}`
(with `over_ms`, how long after the budget ended, or `since_under_ms`, how
long after memory was last seen under the ceiling), kills its children
(package downloads), removes its private temporary directory (mode 0700;
under `$XDG_RUNTIME_DIR` on Linux when set) and **`_exit`s with status 86**;
a host starting up removes this user's temporary directories of hosts that
no longer run, and partial package downloads they left in the cache. The client sees the socket close during a compile
(no `DONE`): it starts a new host, marks the pages it shows stale and
compiles cold; a client may also kill a host it cannot reach, by `pid`.
`HELLO.watchdog` is `{"wall_ms", "wall_cold_ms", "rss_mb", "exit_code"}`.
