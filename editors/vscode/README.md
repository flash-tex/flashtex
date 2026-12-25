# FlashTeX for VS Code

LaTeX typeset as you type, by [FlashTeX](https://github.com/flash-tex/flashtex)'s engine.

- **TeX's own errors and warnings** on the lines they are about, before you save.
- **A live preview** beside the source, a moment behind your typing. Double-click a word on the page to go to its source.
- **Completion** of labels, citation keys (with author, year and title), commands, environments, packages and files.
- **Format Document**, which changes only white space that TeX does not read, so the PDF stays the same.
- **Quick fixes** that load the package a command is of, or change a misspelled command, label or citation key to the one you meant. When TeX Live lacks a package, one installs all that the paper is missing, in a terminal.
- **Proofreading as you write**: a word written twice, a label before its caption, quotation marks that print the wrong way round, figures the text never mentions, notes left in. Most are put right with a click.
- **The printed numbers in the source**: a small 3 after `\ref{fig:growth}`, [4] after `\cite{knuth}`, up to date as you type.
- **Hover over a formula**, or a reference to one, to see it typeset; over a picture's file name, or a reference to its figure, to see the picture and its size.
- **Hover, go to definition, find references and rename** for labels and citation keys across the whole document, an outline of its sections (with their words), figures, tables and slides, folding, and links to the files it names.

## What it needs

- The `flashtex` command line, from the [releases](https://github.com/flash-tex/flashtex/releases) or [built from source](https://github.com/flash-tex/flashtex/blob/main/docs/user/compiler.md#building-from-source). If it is not on your `PATH`, set `flashtex.path`.
- A TeX Live (MacTeX on a Mac) for the packages and fonts.

## Commands

| Command | Keys |
| --- | --- |
| **New Paper…** | an article, a conference paper, a thesis, a talk, a poster, a letter… to start from, or a copy of a folder of your own |
| **Open Preview to the Side** | <kbd>Ctrl/⌘</kbd> <kbd>K</kbd>, <kbd>V</kbd>, or the button above the editor |
| **Show This Place in the Preview** | <kbd>Ctrl/⌘</kbd> <kbd>Alt/⌥</kbd> <kbd>J</kbd> |
| **Open Preview in the Browser** | where **Present** gives a talk full screen, with the next slide, a clock and your notes in a window of their own |
| **Build PDF** | writes it next to the main file |
| **Export as a Web Page** | text that fits a phone or a wide window, light or dark, in one file |
| **Export as an E-Book** | an EPUB, for an e-reader or a books app |
| **Export the Pages as a Web Page** | the pages as in the PDF; slides can be shown from it full screen |
| **Export an Accessible PDF** | a tagged PDF for screen readers, and a list of what only you can add, such as descriptions of the pictures |
| **Compare With an Earlier Version…** | a commit or another file: the PDF with what changed marked, and a list that goes to each change in the source |
| **Package for Submission** | a `.zip` of exactly the files the paper needs, proven by typesetting it |
| **Restart** | after installing packages, for instance |

The main file is the one with `\documentclass`: the file itself, or one in its folder or the four above it. If the wrong one is taken, start the file with a line such as `% !TEX root = ../main.tex`.

The exports, the comparison and the package take the text as it is in the editor, saved or not, and are written next to the main file too.

Nothing is written into your project except these files, when you ask for one. The extension sends nothing anywhere: the preview is served to this computer only.

## Settings

- `flashtex.path`: where the `flashtex` program is.
- `flashtex.mode`: `auto`, `classic` (like pdfLaTeX) or `unicode` (like XeLaTeX).
- `flashtex.tools`: whether BibTeX, Biber and MakeIndex are run.
- `flashtex.proofread`: whether the text is proofread as you write.
- `flashtex.numbers`: whether the printed numbers are shown after references, citations and labels.

## Building it

```sh
cd editors/vscode
npm ci
npm run package        # flashtex-<version>.vsix
code --install-extension flashtex-*.vsix
```
