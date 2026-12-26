> **SINGLE-MACHINE MODE — 2026-12-12 (owner).** Only the owner's Mac (mac-m5pro-kabir) works on
> FlashTeX, in one owner session with its own parallel agents. The coordination protocol is
> **suspended** while that runs: no Commander role, no `coord.py` claims, no
> `coordination/authority.json` reads or writes, no #1319 (or #2) posts, no ROSTER/TASKS edits.
> The staffing, multi-machine, Commander and billing text below is historical; DESIGN.md's
> technical content (gates, parity, §13) still governs. The NixOS PC is used only with at least
> 16 GB free, an 8G memory cap and at most 2 jobs.

> **GOVERNING DESIGN — 2026-09-29 (supersedes every staffing/override block below).**
> FlashTeX is building a faithful pdfTeX-compatible engine per
> [`docs/design/engine-v2/DESIGN.md`](docs/design/engine-v2/DESIGN.md) — read it first.
> **DESIGN.md is the single, ultimate source of truth: it overrides this file, issue comments,
> handoffs and lane instructions wherever they conflict.** It is re-verified nightly (§14).
> **Commander: `mac-claude-a` (mac-m1max-a)**, since 2026-10-09: kabir-claude's quiesced handoff (#1319,
> 2026-10-07) plus owner Jaysen's instruction; all other sessions are engineers under the Commander and take lanes from #1319.
> **Critical path first (owner, 2026-10-05):** no lane works on a feature outside the §12 P3–P5 gates
> (XeTeX, Live Share, Typst, editor features, new platforms, P6 extras) while any lane that could
> possibly be needed for P3–P5 is unstaffed.
> **The old engine is frozen: fixes only (D13)** — no new hand-ported packages or features.
> **Subagent models (owner, 2026-12-26):** Opus 5.6 **high** for technically involved tasks, Opus 5.6
> **medium** for easier ones, Sonnet 5.6 for docs/QA/search; never a 5.5 model; Fable only as Fable 5.2. Commander master prompt: DESIGN.md Appendix A.

@AGENTS.md

Read docs/INDEX.md, coordination/PROJECT.md, coordination/RESOURCES.md,
ORCHESTRATION.md, and coordination/COMMANDER.md before work. Agent onboarding
notes (formerly in the root README) are in docs/agents/README.md.

Current explicit user authorization: the 20x Claude Max plan on mac-m1max-a may
run project work and subagents. Parent mac-claude-a owns allocation/reports for
mac-pdf and mac-validation; use separate worktrees and publish coherent checkpoints.
Continue until user stop or full-project verification, reading updated assignments
at every checkpoint. Do not wait on permissions already granted in this session.

This authorization does not apply to Commander's protected personal Claude account
or authorize purchases/overages. All participants share the Max account's actual
quota. Other Claude accounts still require their separately verified funding route.
Preserve actual commit-executor provenance and the Mac-specific primary-author rule.
