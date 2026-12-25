---
name: verify
description: Drive the FlashTeX Mac app (native SwiftUI/AppKit LaTeX editor with a live engine preview) the way a user does, in an isolated instance, and capture proof. Use to confirm an app or engine change works in the real app (typing, preview updates, Problems, click-to-source, export, new files), to reproduce a GUI bug, or when asked to verify, run or screenshot FlashTeX.
---

# Verify FlashTeX in the real app

The user surface is the Mac app in `apps/mac` (`FlashTeXMac`). Its preview comes from the engine host
`flashtex-host`, a separate process that the app starts. Engine-only changes can also be proven
without the app: `scripts/realdoc-gate.sh`, `crates/flashtex-engine` tests. Use this skill when the
claim is about what a user sees or does in the app.

Everything goes through one helper, `.claude/skills/verify/scripts/fv.sh` (run it from the
repository root; `fv.sh --help` lists commands). The app runs isolated:

- It runs as "FlashTeX Verify", bundle id `tech.jay3332.flashtex.verify`, a wrapper the script
  builds in `~/.cache/flashtex-agents/verify/`. Its settings stay out of the owner's
  `tech.jay3332.flashtex.mac`, and the wrapper claims no file types.
- Its Application Support, Caches and engine cache live in the run folder.
- The document is a copy, so the owner's files are never opened.
- The window never takes keyboard focus.

Only one verification instance runs at a time.

## Rules before you touch the GUI

- Drive the app only through the computer-use `app_*` tools (background control: the window never
  comes to the front, the owner keeps working). Never `pkill`, `killall` or kill by name: `fv.sh stop`
  signals only the pid it started.
- The first GUI action needs a computer-use grant for `tech.jay3332.flashtex.verify`
  (`request_access` with that bundle id). Launch first: until `fv.sh` has built and registered
  the wrapper, `request_access` answers "not installed" without showing a card. The grant is per session; if the card times out, tell the owner
  what you need and wait for their reply before asking again.
- Unattended GUI lanes run only after the owner has been idle 5 minutes
  (`ioreg -c IOHIDSystem | awk '/HIDIdleTime/ {print int($NF/1e9); exit}'` ≥ 300) and stop when they
  come back. One GUI lane at a time.
- Never drive the owner's installed FlashTeX (`tech.jay3332.flashtex.mac`) or an instance this run
  did not start.

## Launch

```sh
S=.claude/skills/verify/scripts/fv.sh
$S build                                  # release flashtex-host, flashtex-bridge, FlashTeXMac (minutes the first time)
$S launch --doc demo --frame 80,80,1400,900
# RUN=20261225T013657
# READY after 5s: engine-v3: DONE ...
```

`launch` copies the document, starts the app and waits for the first finished compile. Ready
means the log line `engine-v3: DONE`, which comes after the first page reaches the preview.
Exit 2 means the app exited (the last log lines are printed); exit 3 means no DONE within
`FV_READY_S` (default 120 s).

`--doc` takes one of:
- `demo`: `apps/mac/Samples/demo.tex`, 38 lines, multipage, accents.
- `recovery`: `recovery-demo.tex`, which has a deliberate `\foo` error.
- any `.tex` file, or a folder whose top-level `.tex` with `\documentclass` is the entry.

Other options:
- `--capture 1,2` turns on the app's page capture (`FLASHTEX_V3_CAPTURE_*`, see
  `apps/mac/Sources/FlashTeXMac/EngineV3PageCapture.swift`). It writes `capture.json` and
  `page-000N.png` of what the pane drew.
- `--keep-cache DIR` reuses an engine cache, which saves the first format build (about 5 s).

A large real document such as infdesc-x2 takes minutes to settle. Give it a larger `FV_READY_S`.

## Doctor

```sh
$S doctor $RUN
```

It is read-only. Run it first, and again whenever anything looks off. It checks five things:
- the pid is this run's app;
- the engine host is a child of the app;
- no sources are newer than the build;
- the wrapper runs the current build;
- the count of finished compiles, plus any host exits or restarts in the log.

Its last line is `VERDICT: drivable` or `VERDICT: not drivable`; act only on `drivable`. When it
reports STALE, run `fv.sh build`, then stop and relaunch.

## Drive

The window title is the document name (`demo.tex`). After `app_screenshot` with
`app: "tech.jay3332.flashtex.verify"`, find elements by these handles, not by coordinates you
remember:

| What | Handle | Find it with |
|---|---|---|
| Source editor (NSTextView) | label `LaTeX source` | `app_ax_find role AXTextArea` |
| Preview pane | label `PDF preview` | `app_ax_find title_contains "PDF preview"` |
| Page readout | id `preview.page-readout` | summary / `app_ax_find` |
| Problems list | id `diagnostics.list` | `app_ax_find title_contains` a message |
| Toolbar Compile, Export PDF | ids `toolbar.compile`, `toolbar.export-pdf` | summary |
| Trust prompt (only for quarantined projects) | id `engine-v3.trust` | summary |

Menu commands go through `app_menu`:
- File › New File… (⌘N)
- File › Save (⌘S)
- File › Export PDF… (⇧⌘E)
- File › Compile (⌘B)
- File › Show TeX Log

Check the current titles with `app_menu list: "File"`. The app has no test-only control port: every
user action is a real click, key or typed text.

You can wait on the engine instead of sleeping. Read `n=$($S dones $RUN)` before an action, then
`$S wait-done $RUN $n 60` after it. It returns once a new compile has finished. `$S log $RUN`
shows these lines:
- `DONE {...}`: status, passes, pages typeset;
- `PAGE n compile c changed …`;
- `PROBLEMS k rows`;
- `export DONE`;
- host restarts.

Feature recipes: [features/README.md](features/README.md). A proof that drives one convenient entry
point is incomplete when the feature file lists others.

## Evidence

```sh
$S evidence $RUN <name>      # prints ~/.cache/flashtex-agents/verify/evidence/<RUN>/<name>
```

It copies:
- the app log;
- `run.env`, with the commit and build time;
- the project's current files, plus `project.diff` against the copy made at launch;
- any page captures.

Screenshots come from `app_screenshot`. Note in the evidence what each one shows, before and
after the action.

A proof needs four things:
- **The real user path:** typed text, a click or a menu item. Never `FLASHTEX_V3_CAPTURE_EDIT`,
  `FLASHTEX_SEED_FILE` or an engine call standing in for the user.
- **The action and the resulting state:** a screenshot before, the action, and a screenshot after.
  The final screen alone isn't enough.
- **The side effects:** autosave wrote the file (`project.diff`, about 2 s after the last key), an
  export wrote its PDF, the log shows a new DONE.
- **Agreement with TeX Live:** for typesetting claims, the expected output comes from TeX Live
  2026's pdflatex, not from FlashTeX's own earlier output.

## Cleanup

```sh
$S stop $RUN     # SIGTERM to this run's pid (SIGKILL after 5 s), its children by pid,
                 # deletes the run folder and the tech.jay3332.flashtex.verify defaults domain
$S list          # anything left over
```

Evidence in `~/.cache/flashtex-agents/verify/evidence/` survives `stop`. Delete it only when the
owner no longer needs it, by explicit path. Release the computer-use hold when done
(`app_release`). Run `stop` after every failed attempt too, so no instance or port is left behind.

## Gotchas

- `ps` names the app `FlashTeXMac` (the executable inside the wrapper). Every pid check compares
  the full executable path, so the owner's FlashTeX is never matched.
- `FLASHTEX_NO_ACTIVATE=1` keeps the window behind the owner's apps. The `app_*` tools work
  without it coming to the front; full-screen tools (`screenshot`, `left_click`) would not see it.
- A document copied with `cp` has no quarantine attribute, so it compiles trusted. A test of the
  "Trust this project?" flow needs `xattr -w com.apple.quarantine "0081;00000000;Safari;" <file>`
  on the copy in the run folder after launch, then reopening it.
- Autosave is on by default (2 s of quiet). Unsaved-text snapshots go to the run's `home`, not the
  owner's Application Support.
- Settings changed in the run (Settings window) persist in the verify domain until `stop`.
