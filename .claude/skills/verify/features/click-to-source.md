# Click to source

Clicking a typeset glyph in the preview selects the source character it came from and scrolls the
editor to it. Accented and other non-ASCII words map to the right characters.

## Sub-features

- `cts-ascii`: clicking a plain word selects it in the source.
- `cts-utf8`: clicking an accented word (`demo.tex` has some) selects the right characters, not a
  shifted range.
- `cts-other-page`: clicking text on page 2 moves the editor to the matching later line.

## How to get to it (user POV)

- Click text in the preview pane (`PDF preview`).

## Driving it with computer use

Preconditions:

- `fv.sh launch --doc demo` is READY; the preview shows page 1.

- **Pick a word.** `app_screenshot` and `app_zoom` on page 1 to read a distinctive word in the body.
- **Click it.** `app_click` the word's centre in the preview (by coordinate: the page is a drawn
  canvas, not separate elements).
- **Selection.** The next `app_screenshot` shows the editor scrolled to that word, with it (or its
  first character) selected. `app_zoom` on the editor to read it.
- **Accented word.** Repeat on an accented word. The selection covers that word exactly.
- **Page 2.** `app_scroll` the preview down by 5, click a word on page 2, and check the editor moved
  to its line.
- **Proof.** Before and after screenshots for each click, naming the clicked word and the selected
  source text.

## Gotchas

- Clicking blank space or a rule selects nothing. Pick glyphs.
- The selection comes from the engine's source map, so a stale page (one being re-typeset) can map
  to old text. Wait for `fv.sh wait-done` after any edit before clicking.
