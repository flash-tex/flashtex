# FlashTeX verification map

This folder is the maintained source for verifying what a FlashTeX user sees and does in the Mac app.
Read this index, then use the matching feature file as the recipe.

## Baseline preconditions

- A release build of this checkout: `fv.sh build` (`.claude/skills/verify/scripts/fv.sh`).
- One instance started by this run: `fv.sh launch --doc <doc> --frame 80,80,1400,900`, `RUN=<id>`.
- `fv.sh doctor $RUN` ends with `VERDICT: drivable`.
- A computer-use grant for `tech.jay3332.flashtex.verify` in this session.
- TeX Live 2026 on `PATH` (`kpsewhich pdflatex.ini` answers). Without it the app waits for the TeX
  bundle download consent (`tex.missing.download`) instead of compiling.

## Driving conventions

- Only `app_*` computer-use tools, with `app: "tech.jay3332.flashtex.verify"`, so the window stays
  in the background.
- Take a fresh `app_screenshot` before each action, and use the handles the feature file names:
  accessibility labels and ids, menu titles. Don't reuse coordinates from an earlier screenshot.
- Wait on the engine: `n=$(fv.sh dones $RUN)` before the action, `fv.sh wait-done $RUN $n 60` after.
- Start each recipe from a fresh launch unless it says otherwise. Recipes edit only the copy in
  the run folder.

## Proof and skip reporting

- Record the action and the result: a screenshot before, the action, a screenshot after, and the
  log lines (`fv.sh log`).
- Record side effects with `fv.sh evidence $RUN <feature-id>`: `project.diff` for saved text, the
  written PDF for exports.
- Typesetting claims are checked against TeX Live 2026's pdflatex output of the same source, never
  against FlashTeX's own earlier output.
- Report an entry point you could not reach with the attempted action and the unmet precondition.
  Never count it as verified through a different path.

## Feature entry contract

Each feature file starts with an H1 and one paragraph on the user-visible behaviour, then four H2s
in this order: `Sub-features`, `How to get to it (user POV)`, `Driving it with computer use`
(starting with `Preconditions:`), `Gotchas`.

## Features

- [Edit with live preview](./edit-live-preview.md): typing updates the preview, autosave writes the file.
- [Problems](./problems.md): TeX errors appear as rows and inline marks; a row jumps to its line.
- [Click to source](./click-to-source.md): clicking text in the preview selects its source.
- [Export PDF](./export-pdf.md): the toolbar, menu and shortcut write the PDF where the user chooses.
- [New file](./new-file.md): ⌘N creates a `.tex` file in the project and can insert its `\input`.
