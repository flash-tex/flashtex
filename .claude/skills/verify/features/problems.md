# Problems

TeX errors and warnings from a compile appear as rows in the Problems panel and as dotted
underlines in the editor. Clicking a row moves the editor's caret to the source of the problem.

## Sub-features

- `problems-row`: an error becomes a row, with TeX's message (for example `Undefined control sequence`).
- `problems-inline`: the same error is underlined in the editor (red dotted), with the message on hover.
- `problems-jump`: clicking the row selects the offending line in the editor.
- `problems-clear`: fixing the source removes the row after the next compile.

## How to get to it (user POV)

- The Problems panel under the editor (the list `diagnostics.list`).
- Hovering the underline in the editor.
- File › Show TeX Log, for the raw log.

## Driving it with computer use

Preconditions:

- `fv.sh launch --doc recovery` is READY (`recovery-demo.tex` uses an undefined `\foo`).
- `fv.sh log $RUN` has a `PROBLEMS` line with at least 1 row.

- **See the row.** `app_screenshot`, then `app_ax_find title_contains: "Undefined control sequence"`.
  A row is found inside the Problems list.
- **Jump.** `app_click` that row's `element_index`. The next `app_screenshot` shows the editor's
  selection on the line holding `\foo`.
- **Fix.** Record `n=$(fv.sh dones $RUN)`. Double-click `\foo` in the editor so it is selected, then
  `app_type` with `overwrite_existing: true` and the text `foo`. `fv.sh wait-done $RUN $n 60`.
- **Cleared.** `fv.sh log $RUN 10` shows `PROBLEMS 0 rows` or a smaller count, and the
  `app_screenshot` has no such row.
- **Proof.** `fv.sh evidence $RUN problems`: the log has both PROBLEMS lines, and `project.diff`
  shows `\foo` replaced.

## Gotchas

- Identical diagnostics are grouped into one row with a count. Match on the message, not the row count.
- The row's message is TeX's own, so compare with `pdflatex recovery-demo.tex` from TeX Live 2026.
- Diagnostics with no source location appear only in the panel, not inline.
- In a multi-file project (2026-12-25, thesis-multi) the rows were not in the accessibility walk:
  `app_ax_find` found none. Click a row by its screenshot position: one click expands its notes,
  a double-click jumps to the source (status bar "This item has no source mapping." when it can't).
