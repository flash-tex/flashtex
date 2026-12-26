#!/usr/bin/env bash
# FlashTeX local gates -- the local half of the tiered CI (DESIGN.md §9.1).
#
#   scripts/gate.sh quick     fmt + clippy + tests, scoped to what you changed
#   scripts/gate.sh pr        quick + parity fixtures + the licence boundary
#   scripts/gate.sh full      the whole workspace in both profiles + the Mac app
#
# Each tier runs exactly the steps .github/workflows/ci.yml runs for the same
# tier, so `scripts/gate.sh pr` before pushing means CI only confirms. See
# docs/ci-cd.md ("Tiers") for what each one is for and how long it takes.
#
# Scoping: `quick` derives the crates it touches from
#   git diff --name-only <base>...HEAD
# (base defaults to origin/main) plus, unless --committed-only, your uncommitted
# edits -- because the point of a local gate is to catch a problem before the
# commit, not after. A change to the root Cargo.toml or Cargo.lock adds one
# workspace-wide `cargo check` and one workspace-wide clippy run, not a test
# run per crate: the workspace's tests run after the merge (ci.yml, push to main).
#
# Exit status is 1 if any step FAILED. WARN and SKIP do not fail the run; the
# summary table at the end says which is which and why.
set -euo pipefail
set -o pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

BASE="${FLASHTEX_GATE_BASE:-origin/main}"
COMMITTED_ONLY=0
LIST_ONLY=0
JOBS="${FLASHTEX_GATE_JOBS:-}"
TIER=""

# Print this file's leading comment block (everything after the shebang, up to
# the first line that is not a comment). A line range would go stale the moment
# a paragraph is added -- which it did.
header() {
  awk 'NR == 1 { next } /^#/ { sub(/^# ?/, ""); print; next } { exit }' "${BASH_SOURCE[0]}"
}

usage() {
  header
  cat <<'EOF'

Options:
  --base <ref>        compare against <ref> instead of origin/main
  --committed-only    ignore uncommitted edits when deciding what changed
  --jobs <n>          parallelism for the parity scoreboard (default: cores/2)
  --list              print the steps this tier would run, then exit
  -h, --help          this text

Environment:
  FLASHTEX_GATE_BASE  same as --base
  FLASHTEX_GATE_JOBS  same as --jobs
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    quick|pr|full) TIER="$1"; shift ;;
    --base) BASE="${2:?--base needs a ref}"; shift 2 ;;
    --committed-only) COMMITTED_ONLY=1; shift ;;
    --jobs) JOBS="${2:?--jobs needs a number}"; shift 2 ;;
    --list) LIST_ONLY=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "gate.sh: unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
done

if [[ -z "$TIER" ]]; then
  echo "gate.sh: name a tier: quick | pr | full" >&2
  usage >&2
  exit 2
fi

# The engines' tests expect TeX Live 2026, the oracle's release (DESIGN §8; CI's
# images and MacTeX 2026). A PATH whose kpsewhich belongs to another release (the
# NixOS PC's Nix profile has TeX Live 2025) fails 17 of flashtex-xetex's host
# tests on main (A9; REAL-DOC-GATE, 2026-10-24: they pass with TeX Live 2026
# first on PATH). So when the TeX Live on PATH is not 2026 and a TeX Live 2026
# is installed in one of the usual places, it goes first for this run.
tl_release() { # the release year of the TeX Live whose kpsewhich is first on PATH
  kpsewhich -var-value TEXMFDIST 2>/dev/null | grep -oE 'texlive[-/]20[0-9]{2}' | grep -oE '20[0-9]{2}' | head -1
}
if command -v kpsewhich >/dev/null 2>&1 && [[ "$(tl_release)" != 2026 ]]; then
  for tl_bin in "$HOME"/texlive/2026/bin/* /usr/local/texlive/2026/bin/* /opt/texlive/2026/bin/*; do
    if [[ -x "$tl_bin/kpsewhich" ]]; then
      echo "gate.sh: TeX Live $(tl_release || true) is first on PATH; using TeX Live 2026 ($tl_bin)"
      export PATH="$tl_bin:$PATH"
      break
    fi
  done
fi

# ---------------------------------------------------------------------------
# Step bookkeeping
# ---------------------------------------------------------------------------
STEP_NAMES=()
STEP_RESULTS=()
STEP_SECONDS=()
STEP_NOTES=()
FAILED=0
GATE_T0=$SECONDS

bold() { printf '\033[1m%s\033[0m\n' "$*"; }
note() { printf '  %s\n' "$*"; }

record() { # record <name> <result> <seconds> [note]
  STEP_NAMES+=("$1"); STEP_RESULTS+=("$2"); STEP_SECONDS+=("$3"); STEP_NOTES+=("${4:-}")
  [[ "$2" == FAIL ]] && FAILED=1
  return 0
}

# step <name> -- <command...>
# Runs the command, times it, and records PASS/FAIL. Output is not swallowed:
# a local gate that hides the compiler error it found is useless.
step() {
  local name="$1"; shift
  [[ "${1:-}" == "--" ]] && shift
  if (( LIST_ONLY )); then record "$name" PLAN 0 "$*"; return 0; fi
  bold "==> $name"
  local t0=$SECONDS rc=0
  # errexit inside the step (`set -e` again): with the `set +e` inherited, a
  # step's status was its LAST command's, so a failure earlier in a
  # multi-command step (workspace_profile's build, gate_parity_fixtures'
  # engine build) passed it unless the last command failed too.
  set +e
  ( set -e; "$@" )
  rc=$?
  set -e
  local el=$(( SECONDS - t0 ))
  if (( rc == 0 )); then
    record "$name" PASS "$el"
    printf '    ok (%ds)\n' "$el"
  else
    record "$name" FAIL "$el" "exit $rc"
    printf '    FAILED (exit %d, %ds)\n' "$rc" "$el"
  fi
  return 0
}

skip() { # skip <name> <why>
  if (( LIST_ONLY )); then record "$1" PLAN 0 "$2"; return 0; fi
  bold "==> $1"; note "skipped: $2"; record "$1" SKIP 0 "$2"
}

# tool_missing <name> <why>: a step whose tool is not installed. Locally that
# is a SKIP (install it and rerun). In CI it is a FAIL: every CI runner that
# runs gate.sh installs rustfmt and clippy, so a missing one is a broken
# runner, and a SKIP there let a merge group pass unformatted or unlinted
# (#2116; the NixOS PC's runner toolchain once lacked rustfmt, 2026-10-06).
tool_missing() {
  if [[ -n "${GITHUB_ACTIONS:-}" ]] && (( ! LIST_ONLY )); then
    bold "==> $1"; note "FAILED: $2 (CI runners must have it)"; record "$1" FAIL 0 "$2"
  else
    skip "$1" "$2"
  fi
}

have() { command -v "$1" >/dev/null 2>&1; }

# ---------------------------------------------------------------------------
# Shared environment: the same variables ci.yml gives the Rust jobs, so a test
# that needs the vendored Latin Modern faces (the pdf crate's) runs here exactly
# as it runs in CI instead of self-skipping. FLASHTEX_TFM_DIRS went with the old
# engine's crates in S7.
# ---------------------------------------------------------------------------
export CARGO_TERM_COLOR="${CARGO_TERM_COLOR:-always}"
export FLASHTEX_FONT_DIRS="${FLASHTEX_FONT_DIRS:-$ROOT/apps/mac/Fonts}"
export FLASHTEX_LM_DIR="${FLASHTEX_LM_DIR:-$ROOT/apps/mac/Fonts}"

# Tests never touch the user's real caches. .cargo/config.toml already points
# the format, bundle and package caches of every process cargo starts under
# target/; as a second line, `cargo test` runs here with HOME (and
# XDG_CACHE_HOME) set to an empty directory, so a test that drops those
# variables still cannot reach ~/Library/Caches/FlashTeX or ~/.cache/flashtex,
# and a FlashTeX cache that appears in that directory fails the step.
# cargo and rustup keep their real homes.
REAL_CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
REAL_RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"
# The gate's temporary directory, without a trailing slash. macOS's TMPDIR ends in
# one, so "$TMPDIR/x" has a `//`, and in a path kpathsea reads `//` as "every
# subdirectory": with HOME=$TMPDIR/flashtex-gate-home-*, TEXMFHOME's lookup walked
# all of $TMPDIR for over an hour. flashtex-xetex's hosts then never listened, and
# 19 of its host tests failed after 600 s each (REAL-DOC-GATE, 2026-10-24).
GATE_TMP="${TMPDIR:-/tmp}"
GATE_TMP="${GATE_TMP%/}"
cargo_test() { # cargo_test <cargo test args...>
  local home rc=0 leaked
  home="$(mktemp -d "$GATE_TMP/flashtex-gate-home-XXXXXX")"
  HOME="$home" XDG_CACHE_HOME="$home/.cache" \
    CARGO_HOME="$REAL_CARGO_HOME" RUSTUP_HOME="$REAL_RUSTUP_HOME" \
    cargo test "$@" || rc=$?
  leaked="$(cd "$home" && find "Library/Caches/FlashTeX" ".cache/flashtex" \
    "Library/Application Support/FlashTeX" -type f 2>/dev/null | head -20 || true)"
  if [[ -n "$leaked" ]]; then
    echo "gate.sh: a test wrote a FlashTeX cache under HOME, which outside the gate is" >&2
    echo "         the user's real cache. Give the process it starts the caches of" >&2
    echo "         .cargo/config.toml instead of clearing its environment. Files:" >&2
    sed 's/^/           /' <<< "$leaked" >&2
    rc=1
  fi
  rm -rf "$home"
  return $rc
}

# Crates whose tests are temporarily not gating. One source of truth for
# ci.yml and this script: scripts/rust-test-exclude.txt.
read_list() { # read_list <file> -> one entry per line, comments stripped
  [[ -f "$1" ]] || return 0
  sed -e 's/#.*//' "$1" | tr '[:space:]' '\n' | grep -v '^$' || true
}
TEST_EXCLUDE="$(read_list scripts/rust-test-exclude.txt | tr '\n' ' ')"
CLIPPY_DEBT="$(read_list scripts/clippy-debt.txt | tr '\n' ' ')"

in_list() { # in_list <needle> <space separated haystack>
  local n="$1" h=" $2 "
  [[ "$h" == *" $n "* ]]
}

# ---------------------------------------------------------------------------
# What changed
# ---------------------------------------------------------------------------
BASE_OK=1
if ! git rev-parse --verify --quiet "$BASE" >/dev/null; then
  BASE_OK=0
fi

CHANGED_FILES=""
if (( BASE_OK )); then
  # `A...B` is the merge-base diff: what this branch added, not what main added.
  CHANGED_FILES="$(git diff --name-only "$BASE...HEAD")"
  if (( ! COMMITTED_ONLY )); then
    CHANGED_FILES="$CHANGED_FILES
$(git diff --name-only HEAD)
$(git ls-files --others --exclude-standard)"
  fi
  CHANGED_FILES="$(printf '%s\n' "$CHANGED_FILES" | grep -v '^$' | sort -u || true)"
fi

# Map changed paths onto cargo packages.
#   crates/<dir>/...        -> that crate's [package] name
#   tests/oracles/<dir>/... -> likewise: the oracle crates DESIGN.md §10 keeps,
#                              moved there by retirement stage S8 (plan §2, RQ4)
#   Cargo.toml / Cargo.lock -> ROOT_MANIFEST=1 below, NOT a per-crate fan-out
# A crate is standalone (its own workspace) iff it has its own Cargo.lock. Since
# lane P0-RETIRE-VENDOR deleted the old pipeline's vendor/ and folded the three
# standalone lockfiles into the root one, NO member crate is standalone any more;
# the rule stays because it keeps this correct without a list to maintain.
# Output: one "<package>\t<workspace dir>\t<edition>" line per crate.
# Takes the changed-path list as its first argument (a file). NOT on stdin:
# `python3 -` reads its program from stdin, so the heredoc below already owns it,
# and a silent empty read here would scope every gate to zero crates.
crate_table() { # crate_table <file of changed paths>
  python3 - "$ROOT" "$1" <<'PY'
import os, re, sys
root = sys.argv[1]
with open(sys.argv[2], encoding="utf-8") as fh:
    changed = [l.strip() for l in fh if l.strip()]

# The roots whose subdirectories are crates of the root workspace (its
# `members` globs; tools/web2rust is the one member outside them).
CRATE_ROOTS = ("crates", "tests/oracles")

def crate_info(d):
    """d: a crate directory relative to the repository, e.g. crates/pdf."""
    m = os.path.join(root, d, "Cargo.toml")
    if not os.path.exists(m):
        return None
    txt = open(m, encoding="utf-8", errors="replace").read()
    pkg = re.search(r'^\[package\]', txt, re.M)
    if not pkg:
        return None
    tail = txt[pkg.end():]
    tail = tail.split("\n[", 1)[0]
    name = re.search(r'^\s*name\s*=\s*"([^"]+)"', tail, re.M)
    ed = re.search(r'^\s*edition\s*=\s*"([^"]+)"', tail, re.M)
    if not name:
        return None
    standalone = os.path.exists(os.path.join(root, d, "Cargo.lock"))
    ws = d if standalone else "."
    return (name.group(1), ws, ed.group(1) if ed else "2015")

dirs = set()
for p in changed:
    for r in CRATE_ROOTS:
        rest = p[len(r) + 1:].split("/") if p.startswith(r + "/") else []
        if len(rest) > 1:
            dirs.add(r + "/" + rest[0])
    # The XeTeX port (crates/flashtex-xetex, its own workspace) links the
    # pdfTeX engine's runtime and is web2rust's output: a change to either
    # must build and test it too, or an engine API change breaks it silently.
    # So must a change to another crate it path-depends on (its host links
    # the display list, the manifest, the font index, the PDF readers, and
    # the runtime it shares with the engine, crates/flashtex-runtime), and a
    # change under third_party/: it builds and embeds the vendored HarfBuzz,
    # FreeType, TECkit, xetex.web and ICU's line-break tables from there.
    if p.startswith(("crates/flashtex-engine/", "tools/web2rust/", "crates/display-list-v3/",
                     "crates/project-manifest/", "crates/font-discovery/", "crates/pdf/",
                     "crates/flashtex-runtime/", "third_party/")):
        dirs.add("crates/flashtex-xetex")

out = []
for d in sorted(dirs):
    info = crate_info(d)
    if info:
        out.append(info)
for name, ws, ed in out:
    print(f"{name}\t{ws}\t{ed}")
PY
}

CRATE_TABLE=""
if (( BASE_OK )); then
  CHANGED_LIST="$(mktemp "$GATE_TMP/flashtex-gate-changed-XXXXXX")"
  trap 'rm -f "$CHANGED_LIST"' EXIT
  printf '%s\n' "$CHANGED_FILES" > "$CHANGED_LIST"
  CRATE_TABLE="$(crate_table "$CHANGED_LIST")"
fi
CHANGED_CRATES="$(printf '%s\n' "$CRATE_TABLE" | awk 'NF{print $1}' | sort -u | tr '\n' ' ')"

# A change to the root Cargo.toml or Cargo.lock can break any root-workspace
# member, but it must not fan out into per-crate clippy + tests for all ~35 of
# them: that took 41-45+ min on a hosted runner and timed out the 45-min
# `quick` job (PR #1183, run 36546401263). Instead the whole workspace is
# checked, then clippied, in one cargo invocation each (one shared build);
# tests run only for crates whose own files changed; and the workspace's tests
# run after the merge (`rust workspace` in ci.yml, on push to main; the merge
# queue runs only the gate since 2026-10-05). The standalone crates have their own lockfiles: unaffected.
ROOT_MANIFEST=0
# A here-string, not `printf | grep -q`: grep -q exits at its first match, and
# under pipefail the writer's SIGPIPE turned the hit into a miss once the list
# was long (S8's 840 changed files: Cargo.toml sorts first, so the workspace
# check silently did not run).
if grep -qxE 'Cargo\.(toml|lock)' <<< "$CHANGED_FILES"; then
  ROOT_MANIFEST=1
fi
CHANGED_RS="$(printf '%s\n' "$CHANGED_FILES" | grep -E '\.rs$' || true)"
# What web2rust's drift test covers: the translator, the WEB sources and
# change files, and the committed translations of both engines.
DRIFT_PATHS='^(tools/web2rust/|third_party/(pdftex|xetex)/|crates/flashtex-(engine|xetex)/(changes/|src/generated/|web2rust-default\.args$|pdftex\.pool$|xetex\.pool$))'
# What the trip and etrip tests build: each assembles its own scratch crate
# from crates/flashtex-engine/src (trip from a list of files, etrip from the
# whole tree) under its own feature set, which the crate's tests and clippy
# never compile. A module the scratch crate lacks fails there only (#1599:
# E0583 in CI's gate job and the Windows engine job), so quick builds and
# runs both whenever the engine's sources (with the runtime they link,
# crates/flashtex-runtime) or the harness change.
TRIP_PATHS='^(tools/web2rust/|third_party/(knuth|pdftex)/|crates/flashtex-engine/(src/|changes/|web2rust-[a-z]+\.args$)|crates/flashtex-runtime/|scripts/flashtex-e?trip\.sh$)'

# ---------------------------------------------------------------------------
# quick: fmt, clippy on changed crates, tests of changed crates
# ---------------------------------------------------------------------------

# rustfmt, scoped to the .rs files this branch changed.
#
# A repo-wide `cargo fmt --all --check` cannot be a gate yet: at 7a1ed08aa it
# reports 288 unformatted files across 22 crates (measured 2026-09-29), and
# reformatting them belongs to its own lane, not to every PR. So this gate is a
# REGRESSION gate. A changed file fails only if it is unformatted now AND was
# formatted (or did not exist) at the base -- i.e. only if this branch made it
# worse. Pre-existing debt is reported as a warning with the fix command.
#
# The check is `rustfmt --edition <crate edition> --emit stdout` over stdin,
# compared with the file. Verified against `cargo fmt --all --check` on a
# 60-file sample: identical verdicts for every root-workspace file (the only
# divergences were files of a crate then outside the root workspace, which
# `cargo fmt --all` never visits).
gate_fmt() {
  local dirty_new=() dirty_old=() f ed crate rc=0 was renames
  local list
  list="$(printf '%s\n' "$CHANGED_RS" | grep -v '^$' || true)"
  if [[ -z "$list" ]]; then
    echo "no .rs files changed against $BASE"
    return 0
  fi
  # A renamed file's base is its old path: a crate moved as it was (S8 moved
  # the oracle crates to tests/oracles/) keeps its rustfmt debt as debt, not
  # as new. "R<score>\t<old>\t<new>" lines, merge base to the working tree.
  renames="$(git diff -M --name-status --diff-filter=R "$(git merge-base "$BASE" HEAD)" -- '*.rs' 2>/dev/null || true)"
  while IFS= read -r f; do
    [[ -f "$f" ]] || continue
    # tools/web2rust's output (the engines' src/generated/) is never edited
    # and never formatted: its drift test, not rustfmt, says what it must be.
    # Both the place and the header must say so, so that a hand-written file
    # cannot opt out with the header line.
    if [[ "$f" == crates/*/src/generated/*.rs &&
          "$(head -n 1 "$f")" == "// GENERATED FILE -- DO NOT EDIT." ]]; then
      continue
    fi
    ed=2021
    crate="$(printf '%s\n' "$f" | awk -F/ '$1=="crates" {print $1"/"$2} $1=="tests" && $2=="oracles" {print $1"/"$2"/"$3}')"
    if [[ -n "$crate" && -f "$crate/Cargo.toml" ]]; then
      ed="$(sed -n '/^\[package\]/,/^\[/p' "$crate/Cargo.toml" \
            | sed -n 's/^edition *= *"\([0-9]*\)".*/\1/p' | head -1)"
      [[ -n "$ed" ]] || ed=2021
    fi
    # Both sides only READ $f; SC2094 is about read-and-write in one pipeline.
    # shellcheck disable=SC2094
    if rustfmt --edition "$ed" --emit stdout --quiet < "$f" 2>/dev/null | diff -q - "$f" >/dev/null 2>&1; then
      continue
    fi
    # Unformatted now. Was it unformatted at the base too?
    was="$(awk -F'\t' -v f="$f" '$3 == f { print $2; exit }' <<< "$renames")"
    was="${was:-$f}"
    if git cat-file -e "$BASE:$was" 2>/dev/null &&
       ! git show "$BASE:$was" | rustfmt --edition "$ed" --emit stdout --quiet 2>/dev/null \
         | diff -q - <(git show "$BASE:$was") >/dev/null 2>&1; then
      dirty_old+=("$f")
    else
      dirty_new+=("$f")
    fi
  done <<< "$list"

  if (( ${#dirty_old[@]} )); then
    echo "pre-existing rustfmt debt in files you touched (not gating):"
    printf '  %s\n' "${dirty_old[@]}"
  fi
  if (( ${#dirty_new[@]} )); then
    echo "rustfmt: these are unformatted and were clean at $BASE:"
    printf '  %s\n' "${dirty_new[@]}"
    echo "fix: rustfmt --edition <crate edition> ${dirty_new[0]}"
    rc=1
  fi
  if (( ${#dirty_old[@]} + ${#dirty_new[@]} == 0 )); then
    echo "all $(printf '%s\n' "$list" | grep -c .) changed .rs files are formatted"
  fi
  return $rc
}

# Root Cargo.toml/Cargo.lock changed (ROOT_MANIFEST): `cargo check --workspace
# --all-targets`, then clippy over the workspace in ONE invocation; the two
# share one dependency build. Root-workspace crates in scripts/clippy-debt.txt
# are --exclude'd from the clippy run (they are not gating anyway, and
# --no-deps keeps every other crate answerable only for itself); the check
# step still compiles every target of theirs.
gate_workspace_check() {
  cargo check --workspace --all-targets --locked
}

gate_workspace_clippy() {
  local excludes=() d name
  for d in crates/*/ tests/oracles/*/; do
    d="${d%/}"
    [[ -f "$d/Cargo.toml" && ! -f "$d/Cargo.lock" ]] || continue  # root members only
    name="$(sed -n '/^\[package\]/,/^\[/p' "$d/Cargo.toml" \
            | sed -n 's/^name *= *"\([^"]*\)".*/\1/p' | head -1)"
    [[ -n "$name" ]] && in_list "$name" "$CLIPPY_DEBT" && excludes+=(--exclude "$name")
  done
  echo "not gating (scripts/clippy-debt.txt), excluded: ${excludes[*]:-none}"
  cargo clippy --workspace --all-targets --no-deps --locked \
    ${excludes[@]+"${excludes[@]}"} -- -D warnings
}

# `cargo clippy -p <crate> --all-targets --no-deps -- -D warnings`.
#
# --no-deps matters: without it clippy lints every path dependency too, so one
# crate's debt fails every crate downstream of it. With it, a crate is
# answerable only for itself.
#
# scripts/clippy-debt.txt lists the crates that do not pass today (measured
# per-crate at 7a1ed08aa: 18 of what are now 38 workspace members -- 15 plus the
# three that were standalone until vendor/ was retired). Those run non-gating and
# warn once they pass, exactly like scripts/rust-test-exclude.txt. The list may
# only shrink.
gate_clippy() {
  if [[ -z "${CHANGED_CRATES// /}" ]]; then
    echo "no crates changed against $BASE"
    return 0
  fi
  local rc=0 pkg ws ok el t0
  while IFS=$'\t' read -r pkg ws _ed; do
    [[ -n "$pkg" ]] || continue
    if (( ROOT_MANIFEST )) && [[ "$ws" == "." ]] && ! in_list "$pkg" "$CLIPPY_DEBT"; then
      echo "  ok    clippy $pkg: covered by the workspace clippy step"
      continue
    fi
    t0=$SECONDS; ok=0
    if [[ "$ws" == "." ]]; then
      cargo clippy -p "$pkg" --all-targets --no-deps --locked -- -D warnings && ok=1 || ok=0
    else
      ( cd "$ws" && cargo clippy --all-targets --no-deps --locked -- -D warnings ) && ok=1 || ok=0
    fi
    el=$(( SECONDS - t0 ))
    if in_list "$pkg" "$CLIPPY_DEBT"; then
      if (( ok )); then
        echo "  NOTE  clippy now passes for $pkg (${el}s): delete its line from scripts/clippy-debt.txt"
        echo "::warning::clippy now passes for $pkg; delete its line from scripts/clippy-debt.txt"
      else
        echo "  WARN  clippy debt in $pkg (${el}s), listed in scripts/clippy-debt.txt: not gating"
      fi
    elif (( ok )); then
      echo "  ok    clippy $pkg (${el}s)"
    else
      echo "  FAIL  clippy $pkg (${el}s): -D warnings"
      rc=1
    fi
  done <<< "$CRATE_TABLE"
  return $rc
}

# Test threads for a workspace whose tests each start an engine host, or ""
# for cargo's default (one a core). flashtex-xetex's tests/host.rs has 21
# tests, each a debug flashtex-host-unicode that makes its format ready before
# it listens; started all at once under load (gate.sh at nice 19 with a
# runner's jobs on a Mac) 7 of 21 failed after 600 s with "the host did not
# listen", and with --test-threads=3 all 21 passed in 76 s (lane
# FSWATCH-FLAKE, #1912). A third of the cores, 2 to 8; RUST_TEST_THREADS,
# when set, wins.
host_test_threads() { # host_test_threads <workspace dir>
  [[ "$1" == crates/flashtex-xetex ]] || return 0
  local n
  n="$(getconf _NPROCESSORS_ONLN 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 6)"
  n=$(( n / 3 ))
  (( n < 2 )) && n=2
  (( n > 8 )) && n=8
  echo "${RUST_TEST_THREADS:-$n}"
}

gate_tests_touched() {
  if [[ -z "${CHANGED_CRATES// /}" ]]; then
    echo "no crates changed against $BASE"
    return 0
  fi
  local rc=0 pkg ws ok el t0 what th
  while IFS=$'\t' read -r pkg ws _ed; do
    [[ -n "$pkg" ]] || continue
    t0=$SECONDS; ok=0
    if in_list "$pkg" "$TEST_EXCLUDE"; then
      # Same rule as ci.yml: an excluded crate still has to BUILD; only its
      # tests are not gating (scripts/rust-test-exclude.txt names the issue).
      what="build $pkg (tests excluded)"
      if [[ "$ws" == "." ]]; then
        cargo build -p "$pkg" --all-targets --locked && ok=1 || ok=0
      else
        ( cd "$ws" && cargo build --all-targets --locked ) && ok=1 || ok=0
      fi
    else
      what="test $pkg"
      if [[ "$ws" == "." ]]; then
        cargo_test -p "$pkg" --locked --no-fail-fast && ok=1 || ok=0
      else
        th="$(host_test_threads "$ws")"
        [[ -n "$th" ]] && what="$what (test threads: $th)"
        ( cd "$ws" && { [[ -z "$th" ]] || export RUST_TEST_THREADS="$th"; } && cargo_test --locked --no-fail-fast ) && ok=1 || ok=0
      fi
    fi
    el=$(( SECONDS - t0 ))
    if (( ok )); then
      echo "  ok    $what (${el}s)"
    else
      echo "  FAIL  $what (${el}s)"
      rc=1
    fi
  done <<< "$CRATE_TABLE"
  return $rc
}

# ---------------------------------------------------------------------------
# pr: + parity fixtures, + the licence boundary
# ---------------------------------------------------------------------------

# The fixtures tier of the parity scoreboard (tools/parity/README.md): the
# committed fixtures against their committed pdflatex references, through the
# CLI just built. No TeX needed, ~3 s, and no document may drop below the level
# recorded in tools/parity/baseline-fixtures.json.
# Since S5 the engine under test is the new one (flashtex-initex and its
# formats, scripts/engine-parity.sh build; needs TeX Live 2026 first on PATH).
gate_parity_fixtures() {
  local work out ew
  work="$GATE_TMP/flashtex-gate-parity-work"
  out="$GATE_TMP/flashtex-gate-parity"
  ew="$GATE_TMP/flashtex-gate-engine"
  scripts/engine-parity.sh --work "$ew" build
  rm -rf "$work" "$out"
  # ${a[@]+"${a[@]}"}: expanding an EMPTY array under `set -u` is an error on
  # bash 3.2, which is the /bin/bash on macOS runners.
  local jflag=()
  [[ -n "$JOBS" ]] && jflag=(-j "$JOBS")
  python3 tools/parity/parity.py --tier fixtures --raster none ${jflag[@]+"${jflag[@]}"} \
    --engine "$ew/eng/flashtex-initex" \
    --engine-env "FLASHTEX_FORMATS=$ew/fmt" --engine-env "FLASHTEX_POOL=$ew/eng/pdftex.pool" \
    --out "$out" --work "$work" \
    --check-baseline tools/parity/baseline-fixtures.json
}

gate_parity_selftest() {
  python3 -m unittest discover -s tools/parity -p 'test_*.py'
  # tools/lockstep's own tests (cases that need pdftex skip without it)
  python3 -m unittest discover -s tools/lockstep -p 'test_*.py'
  # package-smoke's runner and the P5 board's T4 pick (ci.yml's gate job runs the same)
  python3 -m unittest discover -s tools/package-smoke -p 'test_*.py'
  # the Python tools that CI, a gate or a nightly workflow runs: their pure-logic unit tests
  python3 -m unittest discover -s tools/displaylist -p 'test_*.py'
  python3 -m unittest discover -s tools/xetex-lockstep -p 'test_*.py'
  python3 -m unittest discover -s tools/unicode-m3 -p 'test_*.py'
  python3 -m unittest discover -s tools/web2rust -p 'test_*.py'
  python3 -m unittest discover -s tools/font-census -p 'test_*.py'
  python3 -m unittest discover -s tools/rewrite -p 'test_*.py'
  scripts/tests/p5-pick-t4.test.sh
}

# ---------------------------------------------------------------------------
# full: the whole workspace in both profiles, the standalone crates, the Mac app
# ---------------------------------------------------------------------------
workspace_profile() { # workspace_profile <debug|release>
  local profile="$1" flag=()
  [[ "$profile" == release ]] && flag=(--release)
  cargo build --workspace --all-targets --locked ${flag[@]+"${flag[@]}"}
  local excludes=()
  local p
  for p in $TEST_EXCLUDE; do excludes+=(--exclude "$p"); done
  cargo_test --workspace --locked --no-fail-fast ${flag[@]+"${flag[@]}"} ${excludes[@]+"${excludes[@]}"}
}

# The standalone crates, built and tested in their own directories, as ci.yml's
# `rust-standalone` does. flashtex-xetex is the one left (its own Cargo.lock and
# target/, excluded from the root workspace), so this is the only place `full`
# builds it. (Until S7 this also ran the old pipeline and its CLI.)
standalone_profile() { # standalone_profile <debug|release>
  local profile="$1" flag=() c rc=0 th
  [[ "$profile" == release ]] && flag=(--release)
  for c in flashtex-xetex; do
    [[ -f "crates/$c/Cargo.toml" ]] || continue
    th="$(host_test_threads "crates/$c")"
    ( cd "crates/$c" && cargo build --locked ${flag[@]+"${flag[@]}"} \
        && { [[ -z "$th" ]] || export RUST_TEST_THREADS="$th"; } && cargo_test --locked --no-fail-fast ${flag[@]+"${flag[@]}"} ) || rc=1
  done
  return $rc
}

gate_mac_app() {
  local helpers
  helpers="$GATE_TMP/flashtex-gate-helpers.env"
  scripts/ci/build-helpers.sh > "$helpers"
  set -a; # shellcheck disable=SC1090
  source "$helpers"; set +a
  CI=1 FLASHTEX_NO_ACTIVATE=1 FLASHTEX_KEYCHAIN_OFF=1 FLASHTEX_REVIEW_HISTORY_DIR=off \
    bash -c 'cd apps/mac && swift build && swift test'
}

# ---------------------------------------------------------------------------
# Run the tier
# ---------------------------------------------------------------------------
bold "FlashTeX gate: $TIER"
note "repository: $ROOT"
note "base:       $BASE $( (( BASE_OK )) || echo '(MISSING -- see below)')"
if (( BASE_OK )); then
  note "changed:    $(printf '%s\n' "$CHANGED_FILES" | grep -c . || true) files"
  note "crates:     ${CHANGED_CRATES:-(none)}"
  if (( ROOT_MANIFEST )); then
    note "root:       Cargo.toml/Cargo.lock changed -> workspace check + clippy;"
    note "            the workspace's tests run after the merge (rust workspace)"
  fi
fi
echo

if (( ! BASE_OK )); then
  echo "gate.sh: '$BASE' does not exist in this checkout, so nothing can be scoped" >&2
  echo "         to your change. Run: git fetch origin main   (or pass --base <ref>)" >&2
  exit 2
fi

# A stale build directory for a deleted crate makes every `cargo` command in the
# repository fail with "failed to load manifest for workspace member", because
# the root workspace globs crates/* and tests/oracles/*. Say so once, up front,
# instead of letting each step die with the same opaque error.
# (crates/assistant-context was removed in 39118b9f0, and S8 moved the oracle
# crates from crates/ to tests/oracles/; a local target/ can outlive either.)
STRAY=()
for d in crates/*/ tests/oracles/*/; do
  [[ -d "$d" ]] || continue
  [[ -f "$d/Cargo.toml" ]] && continue
  [[ -f "$d/Cargo.lock" ]] && continue
  STRAY+=("${d%/}")
done
if (( ${#STRAY[@]} )); then
  echo "gate.sh: these directories are inside a root workspace glob (crates/*, tests/oracles/*) but" >&2
  echo "         have no Cargo.toml, so every cargo command here will fail:" >&2
  printf '           %s\n' "${STRAY[@]}" >&2
  echo "         They are leftover build output for crates that were deleted. Remove them:" >&2
  printf '           rm -rf %s\n' "${STRAY[@]}" >&2
  (( LIST_ONLY )) || exit 2
fi

case "$TIER" in
  quick|pr|full)
    # `rustfmt --version`, not `have rustfmt`: rustup's proxy is on PATH even
    # where the component is not installed, and then every rustfmt call fails,
    # so an existing file passed unchecked (its base "failed" too) and a new
    # one failed as unformatted (the NixOS PC's runner toolchain, 2026-10-06).
    if rustfmt --version >/dev/null 2>&1; then step "rustfmt (changed files)" -- gate_fmt
    else tool_missing "rustfmt (changed files)" "rustfmt is not installed (rustup component add rustfmt)"; fi
    if (( ROOT_MANIFEST )); then
      step "workspace check (root manifest changed)" -- gate_workspace_check
      if cargo clippy --version >/dev/null 2>&1; then
        step "clippy (workspace, root manifest changed)" -- gate_workspace_clippy
      else
        tool_missing "clippy (workspace, root manifest changed)" "clippy is not installed (rustup component add clippy)"
      fi
    fi
    if cargo clippy --version >/dev/null 2>&1; then step "clippy (changed crates)" -- gate_clippy
    else tool_missing "clippy (changed crates)" "clippy is not installed (rustup component add clippy)"; fi
    step "tests (changed crates)" -- gate_tests_touched
    # A here-string, not `printf | grep -q`: under pipefail the writer's
    # SIGPIPE would turn a hit into a miss.
    if grep -qE "$DRIFT_PATHS" <<< "$CHANGED_FILES"; then
      step "web2rust drift (pdfTeX engine and XeTeX port)" -- \
        cargo_test --release --locked -p web2rust --test drift
    fi
    # In CI the gate job runs both already (ci.yml, "trip:"/"etrip:" steps);
    # the `quick` job does not repeat them.
    if ! grep -qE "$TRIP_PATHS" <<< "$CHANGED_FILES"; then :
    elif [[ -n "${GITHUB_ACTIONS:-}" ]]; then
      skip "trip and etrip tests" "CI's gate job runs them"
    else
      step "trip test (scripts/flashtex-trip.sh)" -- \
        env TRIP_WORK="$ROOT/target/gate-trip" scripts/flashtex-trip.sh
      step "etrip test (scripts/flashtex-etrip.sh)" -- \
        env ETRIP_WORK="$ROOT/target/gate-etrip" scripts/flashtex-etrip.sh
    fi
    ;;
esac

case "$TIER" in
  pr|full)
    if [[ -x scripts/check-license-boundary.sh ]]; then
      step "licence boundary (DESIGN §3)" -- scripts/check-license-boundary.sh
      step "licence boundary self-test (poppler/MuPDF fire)" -- scripts/tests/check-license-boundary.test.sh
      step "licence boundary self-test (apps/mac links no GPL)" -- scripts/tests/check-license-boundary-mac.test.sh
    else
      skip "licence boundary (DESIGN §3)" "scripts/check-license-boundary.sh is not in this checkout"
    fi
    step "CLI packaging self-test (flashtex and flashtex-host ship; app-parity D5)" -- scripts/tests/package-cli.test.sh
    step "parity scoreboard and lockstep self-tests" -- gate_parity_selftest
    step "retired code is not named outside the allowlist (retirement plan §4.6)" -- \
      python3 tools/parity/retirement_refs.py
    step "every app-parity row names tests that exist (retirement plan §4.4)" -- \
      python3 tools/parity/app_parity_rows.py check
    if [[ "$(uname -s)" == Darwin ]]; then
      step "parity fixtures hold their baseline" -- gate_parity_fixtures
    else
      skip "parity fixtures hold their baseline" "baseline-fixtures.json was recorded on macOS (tools/parity/README.md); it is not comparable here"
    fi
    step "generated vocabulary matches its inputs and the bundled copies (RQ5)" -- python3 apps/mac/scripts/gen-supported-latex.py check --installed
    ;;
esac

case "$TIER" in
  full)
    step "generated tables match the manifest" -- python3 scripts/check-generated.py
    step "workspace, debug profile" -- workspace_profile debug
    step "workspace, release profile" -- workspace_profile release
    step "standalone crates, debug profile" -- standalone_profile debug
    step "standalone crates, release profile" -- standalone_profile release
    if [[ "$(uname -s)" == Darwin ]] && have swift; then
      step "mac app (swift build + swift test)" -- gate_mac_app
    else
      skip "mac app (swift build + swift test)" "needs macOS and a Swift toolchain"
    fi
    ;;
esac

# ---------------------------------------------------------------------------
# Summary
# ---------------------------------------------------------------------------
echo
bold "gate.sh $TIER -- summary"
for i in "${!STEP_NAMES[@]}"; do
  printf '  %-6s %5ss  %s%s\n' "${STEP_RESULTS[$i]}" "${STEP_SECONDS[$i]}" \
    "${STEP_NAMES[$i]}" "$([[ -n "${STEP_NOTES[$i]}" ]] && printf '  [%s]' "${STEP_NOTES[$i]}")"
done
printf '  total %5ss\n' "$(( SECONDS - GATE_T0 ))"

if (( LIST_ONLY )); then exit 0; fi
if (( FAILED )); then
  bold "gate.sh $TIER: FAILED"
  exit 1
fi
bold "gate.sh $TIER: passed"
