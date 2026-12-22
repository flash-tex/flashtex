#!/usr/bin/env bash
# Names what failed in a `swift test` log: the assertions, the tests, a
# crash, or the compiler's errors.
#
#   scripts/ci/xctest-failures.sh swift-test.log
#   scripts/ci/xctest-failures.sh --self-test
#
# The mac jobs print only the log's last 400 lines, and a failure is usually
# far above them: the job's own log then says "1 failure" without saying
# which, and the whole log is only in an artifact. Prints to the job's log
# and, in Actions, to the step summary. It reports; it never decides: it
# exits 0 whatever the log says, the `swift test` step has already failed.
set -uo pipefail

MAX=60 # lines of each kind: a build that broke everywhere stays readable

report() {
  local log="$1" found=0
  # Not anchored: a test's buffered print can be cut mid-line around XCTest's
  # (scripts/realdoc-gate.sh has the same case).
  section() { # title, grep -oE pattern
    local out n
    out="$(grep -aoE "$2" "$log" | awk '!seen[$0]++')"
    [[ -n "$out" ]] || return 0
    found=1
    n="$(wc -l <<<"$out" | tr -d ' ')"
    echo "$1 ($n):"
    awk -v m="$MAX" 'NR <= m { print "  " substr($0, 1, 600) }' <<<"$out"
    (( n <= MAX )) || echo "  ... and $((n - MAX)) more: see the uploaded log"
  }
  if [[ ! -s "$log" ]]; then echo "no swift test log at $log"; return 0; fi
  section "Failed tests" "Test Case '-\[[^]]*\]' failed \([0-9.]+ seconds\)"
  section "Errors" "[^ ]*\.swift:[0-9]+(:[0-9]+)?: error: .*"
  section "Crashes" "(Fatal error: .*|[Ee]xited with unexpected signal.*|[^ ]*\.swift:[0-9]+: Fatal error.*)"
  (( found )) || echo "no failed test, error or crash found in $log: read the uploaded log"
}

self_test() {
  local d bad=0
  d="$(mktemp -d)"; trap 'rm -rf "$d"' RETURN
  want() { # log, text that must be in its report
    # (not piped: `grep -q` leaves early, which `pipefail` reads as a failure)
    [[ "$(report "$d/$1")" == *"$2"* ]] || { echo "xctest-failures: self-test: $1's report lacks: $2" >&2; bad=1; }
  }
  printf '%s\n' "Test Case '-[A.B testOne]' passed (0.1 seconds)." \
    "/r/T.swift:9: error: -[A.B testTwo] : XCTAssertEqual failed: (\"1\") is not equal to (\"2\") - why" \
    "Test Case '-[A.B testTwo]' failed (0.2 seconds)." > "$d/assert"
  want assert "Failed tests (1):"; want assert "-[A.B testTwo]' failed"; want assert "/r/T.swift:9: error:"
  if [[ "$(report "$d/assert")" == *testOne* ]]; then echo "xctest-failures: self-test: a passed test is listed" >&2; bad=1; fi
  printf '%s\n' "some print cut heTest Case '-[A.B testCut]' failed (0.2 seconds)." "re" > "$d/spliced"
  want spliced "-[A.B testCut]' failed"
  # (a compiler error is printed once for each target that hits it)
  printf '%s\n' "/r/S.swift:3:5: error: cannot find 'x' in scope" "/r/S.swift:3:5: error: cannot find 'x' in scope" > "$d/build"
  want build "Errors (1):"
  printf '%s\n' "/r/S.swift:7: Fatal error: Index out of range" "error: Exited with unexpected signal code 5" > "$d/crash"
  want crash "Index out of range"; want crash "unexpected signal code 5"
  printf '%s\n' "Test Case '-[A.B testOne]' passed (0.1 seconds)." > "$d/green"
  want green "no failed test"
  want absent "no swift test log"
  for i in $(seq 1 100); do echo "/r/S.swift:$i:1: error: e"; done > "$d/many"
  want many "... and 40 more"
  (( bad == 0 )) && echo "xctest-failures: self-test: ok"
  return "$bad"
}

case "${1:-}" in
  --self-test) self_test ;;
  "") echo "usage: ${0##*/} <swift-test.log> | --self-test" >&2; exit 2 ;;
  *)
    out="$(report "$1")"
    printf '%s\n' "$out"
    if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
      printf '### What failed in %s\n\n```\n%s\n```\n' "$1" "$out" >> "$GITHUB_STEP_SUMMARY"
    fi
    exit 0
    ;;
esac
