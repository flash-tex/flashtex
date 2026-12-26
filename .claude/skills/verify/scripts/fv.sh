#!/usr/bin/env bash
# shellcheck disable=SC2154  # variables come from the sourced run.env
# fv.sh: launch, check, capture and stop an isolated FlashTeX Mac app instance for verification.
#
#   fv.sh build [--unicode]             build flashtex-host, the bridge, project-files and edit-ledger
#                                       helpers, the flashtex command line and the app (release);
#                                       --unicode adds flashtex-host-unicode
#   fv.sh launch [--doc PATH|demo|recovery] [--entry FILE] [--frame x,y,w,h] [--capture PAGES]
#                [--keep-cache DIR] [--keep-project DIR]
#                                       --entry: the file of a folder --doc to open, relative to it;
#                                       --keep-project: keep the copy at DIR (reused by later launches)
#                                       start the instance; prints RUN=<id> and waits until the first
#                                       compile is DONE (exit 3 after FV_READY_S seconds, default 120)
#   fv.sh doctor RUN                    read-only: is this instance worth driving?
#   fv.sh log RUN [N]                   the last N (default 40) lines of the app's log
#   fv.sh dones RUN                     how many compiles have finished (DONE lines) so far
#   fv.sh wait-done RUN AFTER [TIMEOUT_S]
#                                       wait until more than AFTER compiles have finished; prints the count
#   fv.sh evidence RUN NAME             copy the log, the project's files (with a diff against the launch
#                                       copy) and any page captures into the evidence folder; prints it
#   fv.sh stop RUN                      stop the instance (by pid) and delete its scratch, keeping evidence
#   fv.sh list                          runs on disk and whether each is alive
#
# Isolation (why each one exists):
#   The app runs from a wrapper, ~/.cache/flashtex-agents/verify/FlashTeX Verify.app, with bundle id
#   tech.jay3332.flashtex.verify: computer use grants and drives apps by bundle id, and its settings
#   live in that defaults domain, never in yours (tech.jay3332.flashtex.mac, FlashTeXMac). The wrapper
#   claims no file types or URL schemes, so it never becomes the app that opens your .tex files.
#   `stop` deletes its defaults domain. One instance at a time (they would share that domain).
#   FV_NAME=Speed makes that a second app, "FlashTeX Speed", tech.jay3332.flashtex.speed in
#   ~/.cache/flashtex-agents/verify-speed: one name per agent, so that agents working at the same
#   time never drive, stop or reset each other's. Set it on every command of the run.
#   CFFIXED_USER_HOME=<run>/home moves Application Support and Caches (snapshots, review history).
#   FLASHTEX_V3_CACHE=<run>/cache is the engine's cache; FLASHTEX_KEYCHAIN_OFF=1 keeps it off the Keychain.
#   FLASHTEX_NO_ACTIVATE=1: the window never takes keyboard focus from you.
#   The document is a copy in <run>/project; your files are never opened.
#
# Paths (FV_NAME unset): runs in ~/.cache/flashtex-agents/verify/runs/RUN, evidence in
# ~/.cache/flashtex-agents/verify/evidence/RUN (kept by `stop`).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../../.." && pwd)"
# FV_NAME (default Verify): one app copy per agent, "FlashTeX $FV_NAME" with its own bundle id,
# settings, runs and window, so two agents never drive the same one. `mac` is the owner's app.
NAME="${FV_NAME:-Verify}"
SLUG="$(tr '[:upper:]' '[:lower:]' <<<"$NAME")"
[[ "$SLUG" =~ ^[a-z0-9]+$ && "$SLUG" != mac ]] || { echo "fv.sh: FV_NAME must be letters and digits, and not 'mac'" >&2; exit 1; }
DIR=verify; [[ "$SLUG" == verify ]] || DIR="verify-$SLUG"
BASE="${FV_BASE:-$HOME/.cache/flashtex-agents/$DIR}"
RUNS="$BASE/runs"
EVID="$BASE/evidence"
BUILT="$ROOT/apps/mac/.build/release/FlashTeXMac"
HOST="$ROOT/target/release/flashtex-host"
BRIDGE="$ROOT/target/release/flashtex-bridge"
BUNDLE_ID="tech.jay3332.flashtex.$SLUG"
WRAP="$BASE/FlashTeX $NAME.app"
EXE="$WRAP/Contents/MacOS/FlashTeXMac"

die() { echo "fv.sh: $*" >&2; exit 1; }
rundir() { [[ -n "${1:-}" ]] || die "missing RUN"; local d="$RUNS/$1"; [[ -d "$d" ]] || die "no run $1 (fv.sh list)"; echo "$d"; }
ours() { [[ "$(ps -p "$1" -o comm= 2>/dev/null || true)" == "$EXE" ]]; }
alive() { local d="$1"; [[ -f "$d/pid" ]] && ours "$(cat "$d/pid")"; }
dones() { grep -c 'engine-v3: DONE' "$1/app.log" 2>/dev/null || true; }

cmd_build() {
  local unicode=0
  [[ "${1:-}" == "--unicode" ]] && unicode=1
  # The helpers the shipped app bundles (make-app.sh), found by the app at <repo>/target/release:
  # without flashtex-project-files there is no flashtex.toml and no conflict check, without
  # flashtex-edit-ledger no edit history. The `flashtex` command line runs File › Compare With…,
  # Export Accessible PDF…, Export as Web Page or E-Book…, Package for Submission… and Check Before
  # Submitting… (EngineV3.locateCLI finds it at <repo>/target/release/flashtex).
  (cd "$ROOT" && export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-6}" \
    && nice -n 10 cargo build --release -p flashtex-engine --bin flashtex-host \
    && nice -n 10 cargo build --release -p flashtex-bridge -p flashtex-project-files -p flashtex-edit-ledger \
    && nice -n 10 cargo build --release -p flashtex-build --bin flashtex)
  # XeTeX documents (fontspec, xeCJK, flashtex.toml mode = "unicode") need the Unicode host, a
  # separate workspace with its own target directory; it takes a long first build, so it is opt-in.
  if (( unicode )); then
    (cd "$ROOT/crates/flashtex-xetex" && nice -n 10 env CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-6}" \
      cargo build --release --bin flashtex-host-unicode)
  fi
  (cd "$ROOT/apps/mac" && nice -n 10 swift build -c release --product FlashTeXMac)
}

# The wrapper: an Info.plist of our own (not the product's template, which declares document and URL
# types) and a copy of this checkout's built executable. The SwiftPM resource bundles are found at their
# build path (SwiftPM's Bundle.module fallback), so they are not copied.
make_wrapper() {
  mkdir -p "$WRAP/Contents/MacOS" "$WRAP/Contents/Resources"
  cat > "$WRAP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>$BUNDLE_ID</string>
  <key>CFBundleExecutable</key><string>FlashTeXMac</string>
  <key>CFBundleName</key><string>FlashTeX $NAME</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.0.0</string>
  <key>CFBundleVersion</key><string>0</string>
  <key>NSPrincipalClass</key><string>NSApplication</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
</dict></plist>
EOF
  plutil -lint "$WRAP/Contents/Info.plist" >/dev/null
  cp -f "$BUILT" "$EXE.new" && mv -f "$EXE.new" "$EXE"
  # The SwiftPM resource bundle (supported-latex.json for completion, the fonts): the app looks for
  # it next to its executable and in Contents/Resources, not at the build path.
  local res="$ROOT/apps/mac/.build/release/FlashTeXMac_FlashTeXMac.bundle"
  if [[ -d "$res" ]]; then rm -rf "$WRAP/Contents/Resources/FlashTeXMac_FlashTeXMac.bundle"; cp -R "$res" "$WRAP/Contents/Resources/"; fi
  # register with LaunchServices: request_access answers "not installed" for an unregistered bundle id
  /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$WRAP" || true
}

cmd_launch() {
  local doc="demo" frame="" capture="" keepcache="" entry="" keepproject=""
  while [[ $# -gt 0 ]]; do
    case "$1" in
      --doc) doc="$2"; shift 2 ;;
      --frame) frame="$2"; shift 2 ;;
      --capture) capture="$2"; shift 2 ;;
      --keep-cache) keepcache="$2"; shift 2 ;;
      --entry) entry="$2"; shift 2 ;;
      --keep-project) keepproject="$2"; shift 2 ;;
      *) die "launch: unknown argument $1" ;;
    esac
  done
  for f in "$BUILT" "$HOST" "$BRIDGE"; do [[ -x "$f" ]] || die "$f is not built (fv.sh build)"; done
  if [[ -d "$RUNS" ]]; then
    for r in "$RUNS"/*/; do [[ -d "$r" ]] && alive "${r%/}" && die "run $(basename "$r") is still alive; stop it first (one instance at a time)"; done
  fi
  case "$doc" in
    demo) doc="$ROOT/apps/mac/Samples/demo.tex" ;;
    recovery) doc="$ROOT/apps/mac/Samples/recovery-demo.tex" ;;
  esac
  [[ -e "$doc" ]] || die "launch: $doc does not exist"
  local id; id="$(date -u +%Y%m%dT%H%M%S)"
  local d="$RUNS/$id"
  mkdir -p "$d/home" "$d/project.orig"
  # --keep-project DIR: the copy lives at a fixed path outside the run (and survives `stop`), so a
  # second launch reopens the same project, as a user reopening a folder does; the engine cache keys
  # its per-project state by path. Copied from --doc only when DIR does not exist yet.
  local fresh=1
  if [[ -n "$keepproject" ]]; then
    [[ -d "$keepproject" ]] && fresh=0
    mkdir -p "$keepproject"
    keepproject="$(cd "$keepproject" && pwd -P)"
    ln -s "$keepproject" "$d/project"
  else
    mkdir -p "$d/project"
  fi
  local open
  if [[ -d "$doc" ]]; then
    (( fresh )) && cp -R "$doc/." "$d/project/"
    local main="$entry"
    [[ -n "$main" ]] || main="$(cd "$d/project" && { grep -l '\\documentclass' ./*.tex 2>/dev/null | head -n 1; } || true)"
    [[ -z "$entry" || -f "$d/project/$entry" ]] || die "launch: --entry $entry is not a file in $doc"
    [[ -n "$main" ]] || die "launch: no top-level .tex with \\documentclass in $doc"
    open="$d/project/${main#./}"
  else
    (( fresh )) && cp "$doc" "$d/project/"
    open="$d/project/$(basename "$doc")"
  fi
  # A copy made on this Mac carries no quarantine attribute, so the app trusts it (EngineV3Trust.swift).
  xattr -dr com.apple.quarantine "$d/project/" 2>/dev/null || true
  cp -R "$d/project/." "$d/project.orig/"
  [[ -z "$keepproject" ]] || open="$keepproject/${open#"$d/project/"}"
  local cache="$d/cache"; [[ -n "$keepcache" ]] && cache="$keepcache"
  mkdir -p "$cache"
  make_wrapper
  {
    echo "id=$id"; echo "open='$open'"; echo "cache='$cache'"; echo "repo='$ROOT'"
    echo "head=$(git -C "$ROOT" rev-parse --short HEAD)"
    echo "app_built=$(stat -f %Sm -t %FT%T "$BUILT")"; echo "launched=$(date -u +%FT%TZ)"
  } > "$d/run.env"
  local -a env=(
    FLASHTEX_ENGINE_V3=1 FLASHTEX_HOST="$HOST" FLASHTEX_POOL="$ROOT/crates/flashtex-engine/pdftex.pool"
    FLASHTEX_BRIDGE="$BRIDGE" FLASHTEX_REPO="$ROOT" FLASHTEX_OPEN="$open"
    FLASHTEX_V3_CACHE="$cache" CFFIXED_USER_HOME="$d/home" FLASHTEX_KEYCHAIN_OFF=1
    FLASHTEX_INSTANCE="$SLUG-$id" FLASHTEX_NO_ACTIVATE=1
    FLASHTEX_LOG="$d/app.log" FLASHTEX_V3_LOG_DONE=1
  )
  [[ -n "$frame" ]] && env+=(FLASHTEX_WINDOW_FRAME="$frame")
  if [[ -n "$capture" ]]; then
    mkdir -p "$d/capture"
    env+=(FLASHTEX_V3_CAPTURE_OUT="$d/capture" FLASHTEX_V3_CAPTURE_PAGES="$capture")
  fi
  : > "$d/app.log"
  nohup env "${env[@]}" "$EXE" > "$d/stdout.log" 2>&1 &
  echo $! > "$d/pid"
  echo "RUN=$id"
  echo "pid $(cat "$d/pid"), bundle id $BUNDLE_ID, document $open"
  # The pid is nohup's until it execs env and then the app: under load that takes a moment, and an
  # early `alive` read it as an exit (the script then returned, and the shell's cleanup ended the app).
  local pid w=0; pid="$(cat "$d/pid")"
  while ! alive "$d" && kill -0 "$pid" 2>/dev/null && (( w < 100 )); do sleep 0.1; w=$((w + 1)); done
  local limit="${FV_READY_S:-120}" t=0
  while (( t < limit )); do
    alive "$d" || { echo "fv.sh: the app exited during launch; last lines:" >&2; tail -n 20 "$d/app.log" "$d/stdout.log" >&2; exit 2; }
    if [[ "$(dones "$d")" -ge 1 ]]; then
      echo "READY after ${t}s: $(grep 'engine-v3: DONE' "$d/app.log" | head -n 1 | cut -f2 | cut -c1-200)"
      return 0
    fi
    sleep 1; t=$((t + 1))
  done
  echo "fv.sh: no DONE within ${limit}s; the instance is still running (fv.sh doctor $id; fv.sh stop $id)" >&2
  exit 3
}

cmd_doctor() {
  local d; d="$(rundir "${1:-}")"; local ok=1
  # shellcheck disable=SC1091
  source "$d/run.env"
  echo "run $id: launched $launched from $repo at $head (app built $app_built)"
  if alive "$d"; then
    local pid; pid="$(cat "$d/pid")"
    echo "app: pid $pid alive, running $EXE"
    local host; host="$(pgrep -P "$pid" -f flashtex-host | tr '\n' ' ' || true)"
    if [[ -n "$host" ]]; then echo "engine host: pid ${host% }"; else echo "engine host: NOT running (starting, or crashed: fv.sh log $id)"; ok=0; fi
  else
    echo "app: NOT running"; ok=0
  fi
  local now; now="$(git -C "$repo" rev-parse --short HEAD)"
  [[ "$now" == "$head" ]] || echo "note: HEAD is $now now, $head at launch"
  local newer
  # The app against the Swift sources, the engine host against the Rust ones (a Rust-only change
  # rebuilds the host and leaves the app binary's date alone).
  newer="$(find "$repo/apps/mac/Sources" -name '*.swift' -newer "$BUILT" 2>/dev/null | head -n 3 || true)"
  local nl=$'\n'
  newer+="${newer:+$nl}$(find "$repo/crates" -name '*.rs' -newer "$HOST" -not -path '*/target/*' -not -path '*/flashtex-xetex/*' 2>/dev/null | head -n 3 || true)"
  [[ -z "$newer" ]] || { echo "STALE: sources changed after the build, e.g. ${newer//$'\n'/, } (fv.sh build, then relaunch)"; ok=0; }
  cmp -s "$BUILT" "$EXE" || { echo "STALE: the wrapper runs an older build than apps/mac/.build (relaunch)"; ok=0; }
  echo "compiles finished: $(dones "$d"); last: $(grep 'engine-v3: DONE' "$d/app.log" | tail -n 1 | cut -f2 | cut -c1-160)"
  grep -E 'engine-v3: (host [0-9]+ exited|restarting the host|connection closed|no output from the host)' "$d/app.log" | tail -n 3 | sed 's/^/warning: /' || true
  if (( ok )); then echo "VERDICT: drivable"; else echo "VERDICT: not drivable"; return 1; fi
}

cmd_log() { local d; d="$(rundir "${1:-}")"; tail -n "${2:-40}" "$d/app.log"; }
cmd_dones() { local d; d="$(rundir "${1:-}")"; dones "$d"; }

cmd_wait_done() {
  local d; d="$(rundir "${1:-}")"; local after="${2:?wait-done RUN AFTER [TIMEOUT_S]}" limit="${3:-120}" t=0
  while (( t < limit )); do
    local n; n="$(dones "$d")"
    if (( n > after )); then echo "$n"; return 0; fi
    sleep 1; t=$((t + 1))
  done
  die "wait-done: still $(dones "$d") DONE line(s) after ${limit}s"
}

cmd_evidence() {
  local d; d="$(rundir "${1:-}")"; local name="${2:-}"; [[ -n "$name" ]] || die "evidence: missing NAME"
  local out; out="$EVID/$(basename "$d")/$name"
  mkdir -p "$out"
  cp "$d/app.log" "$d/run.env" "$out/"
  rm -rf "$out/project"; mkdir -p "$out/project"; cp -R "$d/project/." "$out/project/"
  diff -ru -x '*.aux' -x '*.log' -x '*.pdf' -x '*.synctex*' -x '*.out' -x '*.toc' "$d/project.orig" "$d/project/" > "$out/project.diff" || true
  [[ -d "$d/capture" ]] && { rm -rf "$out/capture"; cp -R "$d/capture" "$out/capture"; }
  echo "$out"
}

cmd_stop() {
  local d; d="$(rundir "${1:-}")"
  # shellcheck disable=SC1091
  source "$d/run.env"
  if alive "$d"; then
    local pid; pid="$(cat "$d/pid")"
    local kids; kids="$(pgrep -P "$pid" || true)"
    kill -TERM "$pid" 2>/dev/null || true
    for _ in 1 2 3 4 5 6 7 8 9 10; do ours "$pid" || break; sleep 0.5; done
    if ours "$pid"; then kill -KILL "$pid" 2>/dev/null || true; fi
    # The children this app started (engine host, bridge), by pid; normally they exit with it.
    for k in $kids; do kill -0 "$k" 2>/dev/null && kill -TERM "$k" 2>/dev/null || true; done
  fi
  defaults delete "$BUNDLE_ID" >/dev/null 2>&1 || true
  case "$d" in "$RUNS"/?*) rm -rf "$d" ;; *) die "refusing to delete $d" ;; esac
  if [[ -d "$EVID/$id" ]]; then echo "stopped $id; evidence kept in $EVID/$id"; else echo "stopped $id (no evidence taken)"; fi
}

cmd_list() {
  [[ -d "$RUNS" ]] || { echo "no runs"; return 0; }
  local any=0
  for d in "$RUNS"/*/; do
    [[ -d "$d" ]] || continue; any=1; d="${d%/}"
    if alive "$d"; then echo "$(basename "$d")  alive (pid $(cat "$d/pid"))"; else echo "$(basename "$d")  not running (fv.sh stop $(basename "$d") cleans it up)"; fi
  done
  (( any )) || echo "no runs"
}

sub="${1:-}"; shift || true
case "$sub" in
  build) cmd_build "$@" ;;
  launch) cmd_launch "$@" ;;
  doctor) cmd_doctor "$@" ;;
  log) cmd_log "$@" ;;
  dones) cmd_dones "$@" ;;
  wait-done) cmd_wait_done "$@" ;;
  evidence) cmd_evidence "$@" ;;
  stop) cmd_stop "$@" ;;
  list) cmd_list ;;
  -h|--help|"") sed -n '3,39p' "${BASH_SOURCE[0]}" ;;
  *) die "unknown command $sub (fv.sh --help)" ;;
esac
