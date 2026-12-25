# New file

The user creates a new `.tex` file inside the project. It opens in the editor, and the app can
insert `\input{name}` at the caret of the current document.

## Sub-features

- `newfile-create`: File › New File… (⌘N) asks for a name and writes the file in the project folder.
- `newfile-insert`: with "insert" ticked, `\input{name}` is added at the caret, as one undoable edit.
- `newfile-refuse`: `..`, absolute paths and `main.tex` are refused.
- `newfile-missing`: an `\input` of a file that doesn't exist shows "missing — create" in the
  sidebar, and a Create button on its Problems row.

## How to get to it (user POV)

- File › New File…, or ⌘N.
- The sidebar's + button, or a project row's context menu.
- The Create button on a "File not found" Problems row.

## Driving it with computer use

Preconditions:

- `fv.sh launch --doc demo` is READY. Its project folder is the run's `project/`.

- **Open the sheet.** Click in the editor at the end of a body line. Then
  `app_menu path: ["File", "New File…"]`. The screenshot shows a sheet with the name field
  (`project.newfile.name`) and the Create button (`project.newfile.create`).
- **Create.** `app_type` the name `verify-part` into the name field, make sure the insert box
  (`project.newfile.insert`) is ticked, then `app_click` Create.
- **Result.** `ls ~/.cache/flashtex-agents/verify/runs/$RUN/project/verify-part.tex` exists. The
  editor shows the new file, and the entry document has `\input{verify-part}` at the old caret.
  Check that after autosave in `fv.sh evidence $RUN new-file`'s `project.diff`.
- **Refusal.** Open the sheet again and type `../escape`. The Create button is disabled, or an error
  is shown, and no file appears outside `project/`.
- **Proof.** Screenshots of the sheet and the result, plus the evidence folder.

## Gotchas

- The `\input` goes in the document that was active when the sheet opened, at its caret. Place the
  caret first.
- Rename and Delete (sidebar context menu) refuse the entry document and files with unsaved edits.
  That's expected, not a failure.
