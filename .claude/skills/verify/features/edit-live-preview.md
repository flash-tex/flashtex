# Edit with live preview

The user types in the source editor and the preview redraws the changed page without a manual
compile. About two seconds after the last key, autosave writes the file to disk.

## Sub-features

- `edit-type`: typed text lands in the editor at the caret.
- `edit-preview`: the edited page in the preview shows the new text after the compile that follows.
- `edit-autosave`: the file on disk matches the editor after 2 s of quiet.
- `edit-save`: File › Save (⌘S) writes immediately.
- `edit-compile`: File › Compile (⌘B) or the toolbar Compile button runs a compile on demand.

## How to get to it (user POV)

- Click in the editor (left pane) and type.
- File › Save, or ⌘S.
- File › Compile, ⌘B, or the toolbar's Compile button (`toolbar.compile`).

## Driving it with computer use

Preconditions:

- `fv.sh launch --doc demo` is READY and `fv.sh doctor` says drivable. For the visual preview
  check, launch with `--doc PATH` on a real LaTeX file instead (see Gotchas: the demo's lines run
  off the page).
- The preview shows page 1 of `demo.tex`.

- **See the start.** Run `app_screenshot`, then `app_ax_find role: "AXTextArea"`: one element,
  labelled `LaTeX source`. Note what page 1 of the preview shows.
- **Type.** Record `n=$(fv.sh dones $RUN)`. `app_click` the editor at the end of a body line in the
  first paragraph, then `app_type` the text ` VERIFYMARK`. The screenshot after shows ` VERIFYMARK`
  in the editor.
- **Preview updates.** `fv.sh wait-done $RUN $n 60` prints a larger count. `fv.sh log $RUN 20` has a
  `PAGE 0 compile … changed true` line. Then `app_screenshot` and `app_zoom` on page 1: `VERIFYMARK`
  is typeset in that paragraph.
- **Autosave.** Wait 3 s, then `fv.sh evidence $RUN edit-live-preview`. Its `project.diff` shows the
  line with ` VERIFYMARK` added in `demo.tex`.
- **Save and compile on demand.** `app_menu path: ["File", "Save"]`, then
  `app_menu path: ["File", "Compile"]`. A new DONE follows the Compile, and the file is unchanged by
  Save (already saved).
- **Proof.** Keep the before and after screenshots, the `wait-done` count and the evidence folder.

## Gotchas

- `app_type` replaces a selection. Click to place a caret first; never type with text selected.
- An edit inside the preamble re-typesets every page. Use a body line, so the claim ("the edited
  page") is checkable.
- The first compile after launch can still be settling (a second DONE for `\ref`s). Take `n` right
  before typing.
- Autosave is suppressed while a save is in flight. If the diff is empty after 3 s, check
  `fv.sh log` for `files:` lines before calling it a failure.
- `apps/mac/Samples/demo.tex` has no `\documentclass`, so it is typeset without LaTeX's page
  layout: lines do not wrap and run past the page edge, and the Problems pane shows
  `\normalsize is not defined`. Text added at a paragraph's end lands off the visible page, so the
  `app_zoom` check cannot see it. The log's `PAGE n … changed true` line and `project.diff` still
  prove the edit (proved this way on 2026-12-25, evidence `evidence/20261225T174247/edit-live-preview`).
- `app_type` sets the text through accessibility in one write: the app sees one edit and runs one
  compile, not one per key. It proves edit → preview → disk, not per-keystroke typing latency.
- Confirmed handles (2026-12-25): editor `AXTextArea` "LaTeX source"; toolbar buttons "Compile",
  "Command palette", "Fit width", "Fit page", "Zoom in preview", "Zoom out preview", "Export PDF";
  sidebar "Project", "Outline", "Problems". The status line under the preview reads
  `demo.tex · recovered · incremental · 1 page · 12 ms` after an edit.
