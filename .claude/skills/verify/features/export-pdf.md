# Export PDF

The user exports the compiled document as a PDF file where they choose. The exported PDF matches
what pdflatex makes from the same source.

## Sub-features

- `export-toolbar`: the toolbar's Export PDF button (`toolbar.export-pdf`) opens a save panel.
- `export-menu`: File › Export PDF… opens the same panel.
- `export-shortcut`: ⇧⌘E does the same.
- `export-write`: confirming the panel writes the PDF; the log shows `export DONE`.

## How to get to it (user POV)

- The toolbar's Export PDF button.
- File › Export PDF…
- ⇧⌘E.

## Driving it with computer use

Preconditions:

- `fv.sh launch --doc demo` is READY.
- Export into the run folder (`~/.cache/flashtex-agents/verify/runs/$RUN/project`), never the
  owner's folders.

- **Open the panel.** `app_menu path: ["File", "Export PDF…"]`. `app_list_windows` shows a save
  panel (a sheet or an auxiliary window).
- **Choose the place.** In the panel, type the full run-folder path into its name field (the panel
  accepts `~/…` paths), with the name `verify-export.pdf`. Confirm with `return`.
- **Written.** `fv.sh log $RUN 10` has `export DONE`, and
  `ls -l ~/.cache/flashtex-agents/verify/runs/$RUN/project/verify-export.pdf` shows the file.
- **Matches pdflatex.** In a scratch folder, run `pdflatex demo.tex` (TeX Live 2026) on the
  launch copy (`project.orig/demo.tex`). Compare page counts and text: `pdftotext` on both, then
  `diff`.
- **Other entry points.** Repeat with the toolbar button (find `toolbar.export-pdf` in the
  `app_screenshot` summary) and with `app_key combo: "cmd+shift+e"` on the editor.
- **Proof.** `fv.sh evidence $RUN export-pdf` (it copies the project folder with the PDF), plus the
  `pdftotext` diff.

## Gotchas

- Open/Save panels hold the app's focus: `app_focus` is refused while one is open. Type into the
  panel's field by `element_index`.
- A save panel can show the owner's recent folders. Never confirm a location outside the run folder.
- Byte equality with pdflatex is not expected: the PDF `/ID` and creation date differ. Compare
  text and page geometry.
