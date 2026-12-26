#!/usr/bin/env bash
# swift-test-ran.sh LOG: fail unless a `swift test --filter ...` run in LOG ran
# at least one XCTest case.
#
#   swift test --filter Foo 2>&1 | tee "$LOG" | tail -n 200
#   scripts/ci/swift-test-ran.sh "$LOG"
#
# A filter that matches nothing (a renamed class or test method) makes
# `swift test` print "warning: No matching test cases were run" and exit 0, so
# the step passed with nothing tested (#2116).
set -euo pipefail
log="${1:?usage: swift-test-ran.sh LOG}"
if [[ ! -s "$log" ]]; then
  echo "::error::swift-test-ran: $log is missing or empty: the swift test run left no log"
  exit 1
fi
if grep -q 'No matching test cases were run' "$log"; then
  echo "::error::swift test --filter matched no test case (see $log): the filter names a test that no longer exists"
  exit 1
fi
if ! grep -qE 'Executed [1-9][0-9]* tests?' "$log"; then
  echo "::error::swift-test-ran: $log has no 'Executed N tests' line with N > 0: no XCTest case ran"
  exit 1
fi
grep -E 'Executed [1-9][0-9]* tests?' "$log" | tail -n 1
