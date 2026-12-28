- **[Engine v2 design (governing, 2026-09-29)](design/engine-v2/DESIGN.md)** — faithful pdfTeX-compatible engine; phases, gates, Commander master prompt.
# Start here: shared project memory

Read this index after startup, resumption, or compaction. Follow links relevant to
your task; do not load the entire repository history into every prompt.

| Need | Authoritative location | Writer |
|---|---|---|
| End-user guides (install, Mac app, iPad companion, CLI tools, supported LaTeX) | [docs/user/README.md](user/README.md) | mac-user-docs (parent mac-claude-a) |
| The project manifest `flashtex.toml` (S2 of the packages/fonts direction): keys, defaults, what each tool does with it | [docs/user/project-manifest.md](user/project-manifest.md) | mac-claude-a (lane-manifest) |
| Required collaboration behavior | [AGENTS.md](../AGENTS.md) | Integration owner with user direction |
| Agent onboarding: start prompt, coordination CLI, where handoffs live (formerly the root README's "Working with agents") | [docs/agents/README.md](agents/README.md) | Integration owner |
| Command, dispatch, reporting, integration | [ORCHESTRATION.md](../ORCHESTRATION.md) | Commander |
| Actual coordination commands and patch submissions | [Coordination CLI](coordination-cli.md) | Commander |
| Mac/Rust/capture message contract | [Runtime v1](contracts/runtime-v1.md) | Commander (FT-001) |
| Wire examples | `protocol/fixtures/` | Commander (FT-001) |
| Live collaboration data model and wire format: the text and file-map CRDTs, `collab-v1` frames, digests, the shared Swift/Rust fixtures (P0) | [collab-v1](contracts/collab-v1.md) | mac-claude-a (LIVE-SHARE-P0) |
| Engine ↔ app preview protocol (engine v2): display lists per page, fonts, source spans, the engine host's Unix socket and its resident incremental engine (3.1) (MIT) | [display-list-v3](protocol/display-list-v3.md); evidence [host-unify](evidence/host-unify-2026-09-29/README.md) | kabir-claude (P3-DISPLAYLIST, P3P4-HOST-UNIFY) |
| Live collaboration (adopted 2026-10-04; P0 in #1488): CRDT sync, LAN hub, presence, per-Mac compile with iPad preview relay, open questions | [live-collab/PROPOSAL.md](design/live-collab/PROPOSAL.md) | mac-claude-a (LIVE-COLLAB-DESIGN) |
| One core, per-document modes (adopted with owner rulings, 2026-10-04; Q6 open): Classic (pdflatex), Unicode (xelatex, in-engine, no xdvipdfmx), Modern (Typst), and opt-in non-portable Native (FlashTeX) mode with portable export; `[fonts]` per mode; two engine binaries (`flashtex-host`, `flashtex-host-unicode`) over one runtime crate; mode selection UX, licensing, M0–M6 roadmap, rulings, DESIGN.md amendments | [modes/PROPOSAL.md](design/modes/PROPOSAL.md) | mac-claude-a (MODES-DESIGN) |
| Structured worker records | `coordination/agents/<id>.json` on worker branch | That worker |
| Authoritative executable assignments | `coordination/assignments/<task>.json` on main | Commander |
| Latest global update and recovery state | [COMMANDER.md](../coordination/COMMANDER.md) | Commander |
| Worker identities and capabilities | [ROSTER.md](../coordination/ROSTER.md) | Commander |
| Assignments, revisions, dependencies | [TASKS.md](../coordination/TASKS.md) | Commander |
| Product requirements | Goals and phases: [DESIGN.md](design/engine-v2/DESIGN.md) §1, §12 (governing). The founders' first [master plan](../latex-master-plan.md) is historical: its from-scratch compiler was retired at P5 (S7, 2026-11-01) | Owner; Commander |
| Nightly design reviews (DESIGN.md §14): audit numbers, CI truth, red-team findings, decisions | [design/engine-v2/reviews/](design/engine-v2/reviews/) (latest [2026-11-08](design/engine-v2/reviews/2026-11-08.md)) | Commander |
| **How a key press becomes a page** (start here): what is stored, where a run restarts, when old pages stay, how it settles, what is checked, limits and switches. The pdfTeX engine, then the XeTeX one | [KEYSTROKE.md](design/engine-v2/KEYSTROKE.md), [xetex/INCREMENTAL.md](design/xetex/INCREMENTAL.md) | The lane that changes the engine |
| Single incremental mechanisms (DESIGN.md §5): what each does, why it is sound, what makes it fall back, known gaps | [BOX-MEMO.md](design/engine-v2/BOX-MEMO.md), [CONVERGENCE-RULES.md](design/engine-v2/CONVERGENCE-RULES.md), [RECONVERGE.md](design/engine-v2/RECONVERGE.md), [REVALIDATE.md](design/engine-v2/REVALIDATE.md), [READ-TRACK.md](design/engine-v2/READ-TRACK.md), [REG-SHIFT.md](design/engine-v2/REG-SHIFT.md), [OBJ-RENUMBER.md](design/engine-v2/OBJ-RENUMBER.md), [AUX-SHIFT.md](design/engine-v2/AUX-SHIFT.md), [SHELL-COMMANDS.md](design/engine-v2/SHELL-COMMANDS.md) | The lane that changes the mechanism |
| Deadline and acceptance gates | [PROJECT.md](../coordination/PROJECT.md) | Designated coordinator |
| Funding, permissions, allocations | [RESOURCES.md](../coordination/RESOURCES.md) | Designated resource owner |
| Delegation, progress, recovery procedures | [Agent operations](agent-operations.md) | Integration owner |
| Active work and blockers | `coordination/<agent-id>.md` on each task branch | That agent |
| Handoff format | [Agent template](../coordination/templates/agent.md) | Integration owner |
| Shared interfaces | `docs/contracts/<interface>.md` when created | Assigned interface owner |
| Durable decisions | `docs/decisions/<id>-<topic>.md` when created | Decision owner |
| Reproduction evidence / large outputs | Paths linked from the relevant handoff | Producing agent |
| Unicode mode from XeTeX (custom fonts, OpenType, math; FlashTeX binaries over a shared runtime, no separate TeX): plan, phases S0–S3, S0 results; the crate, its change files and its lockstep gate | [docs/design/xetex/PLAN.md](design/xetex/PLAN.md), [crates/flashtex-xetex/changes/README.md](../crates/flashtex-xetex/changes/README.md), [tools/xetex-lockstep](../tools/xetex-lockstep/README.md), PDF parity [tools/xetex-pdfparity](../tools/xetex-pdfparity/README.md) | mac-claude-a (XETEX-S0) |
| The engine on Windows: `cmd.exe` shell escape caveats, owner-only sockets, `\pdfmatch`, what CI runs there | [docs/dev/engine-windows.md](dev/engine-windows.md) | mac-claude-a (ENGINE-PORTABILITY, WIN-HARDENING) |
| Engine performance: T7, the reference run on the Q1 Mac and its baselines | [scripts/t7-reference.sh](../scripts/t7-reference.sh), [tools/incr-bench](../tools/incr-bench/) | Commander |
| CI, releases, website publication | [CI/CD](ci-cd.md) | Release lane (mac-ci-release) |
| Release v0.2.0: the checklist (the three P5 boards it waits for) and the release notes | [checklist](release/v0.2.0.md), [notes](release/v0.2.0-notes.md) | kabir-claude (RELEASE-PREP) |
| The no-TeX-Live bundle: licensing notice, contents, publishing as GitHub Release assets, the no-TeX-Live gate | [docs/distribution/texlive-bundle.md](distribution/texlive-bundle.md) | mac-claude-a (BUNDLE-PUBLISH) |
| TeXpand: Emmet-style LaTeX abbreviations for the Mac/iPad editor (spec with FlashTeX adaptations, host findings, milestones) | [PLAN](texpand/PLAN.md), [HOST](texpand/HOST.md) | mac-claude-a (TEXPAND lane) |

Some interface and decision directories will be created as implementation starts;
their listing here does not imply those designs already exist.

## Discover updates before they merge

Run `git fetch origin --prune`, list remote task branches, and inspect the relevant
branch's handoff with `git show <remote-branch>:coordination/<agent-id>.md`.
Record the peer commit you reviewed and the resulting adaptation. Main contains
integrated decisions; branch proposals remain proposals until accepted.

Every new lasting document must be linked from this index, a listed topical
index, or the producing agent's handoff. Include owner, status, date, relevant
revision, and what supersedes it. Do not create orphan knowledge files.

## Information hierarchy

Higher-priority instructions and explicit user decisions govern. Shared contracts
describe agreed interfaces; code and test results describe observed behavior.
Handoffs and plans can become stale. When evidence conflicts with a document,
report and resolve the discrepancy instead of silently choosing a convenient one.

Keep startup material short. Keep detailed findings in linked topic files, and
retain concise evidence summaries rather than huge terminal transcripts. Never
commit credentials, access tokens, login URLs, or private captures.

- [Autonomous worker startup and continuation](autonomous-workers.md): one-time
  machine launch, noninteractive permissions, quota behavior, next-task queues.
- [Machine capability evidence](resources/machines/README.md): per-machine reports;
  resource authority remains coordination/RESOURCES.md.

## Current original Rust product interfaces

Read the exact task-branch SHA in the worker report before using unpublished APIs.
Main integration does not certify full LaTeX compatibility, PDF identity or native
latency. Every consumer must retain source/project/revision and resource identity.

- `crates/edit-ledger/README.md`: authoritative durable source, receipts, history,
  background service and restart handling. Do not build a second independent undo ledger.
- `crates/project-index/README.md`: exact-revision source navigation and lexical
  bibliography/rename facilities; lexical results do not establish TeX expansion semantics.
- `crates/pdf/README.md`: FlashTeX's own font-file readers and PDF writer; Unicode
  mode (`crates/flashtex-xetex`) uses its OpenType and Type 1 readers.
- `crates/project-manifest` (`src/lib.rs` docs): the optional `flashtex.toml`, typed with
  defaults, unknown keys as warnings, `texinputs` classified lexically and never read
  there; `crates/project-files` (`README.md`, "Package inputs") lists and reads them
  through its rooted handles and serves them to the app (`manifest` helper operation).
- `crates/package-resolver/README.md`: S3 — local libraries, the per-user package cache
  and consent-gated fetches (the exact CTAN endpoints, the cache layout, the `Fetcher`
  seam); user side in `docs/user/project-manifest.md` "Packages".
  `crates/docstrip/README.md`: the docstrip interpreter that unpacks `.ins`/`.dtx`
  packages after a fetch (what of the batch language is interpreted, the stripping
  rules with docstrip.dtx line citations, the TeX Live byte-identity oracle).
- [`tests/oracles/`](../tests/oracles/README.md): the MIT crates DESIGN.md §10 keeps as
  test oracles (tex-expansion, tex-boxes, paragraph-layout with document-style and
  microtype, math-layout, page-builder), moved out of `crates/` by retirement stage S8.
  No product crate depends on them; each one's expected data comes only from pdflatex.
- `docs/contracts/runtime-v1.md` and `docs/contracts/transfer-v1.md`: production
  message contracts. [`docs/protocol/display-list-v3.md`](protocol/display-list-v3.md) is the
  engine host's page protocol.

The sole orchestrator owns global integration and task queues. Engineers own their
assigned product paths plus their own reports. Only an explicit user stop ends
improvement cycles; completed checkpoints trigger useful next work.

- [Issue #710 font metric sweep](evidence/font-metric-sweep-710.md): measured
  Latin Modern versus Computer Modern glyph metrics and gate watch list.
- [Generated data and maintainability audit](proposals/generated-data-and-maintainability.md)
  (proposal, kabir-claude ARCH-AUDIT, 2026-09-21): ranked plan for generating
  LaTeX-declared data, running real `.sty` code, removing `vendor/`, and the
  two structural rewrites (node-stream contract, generic page model).
