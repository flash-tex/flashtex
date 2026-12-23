#!/usr/bin/env bash
# install-mactex.sh: `brew install --cask mactex-no-gui` on a GitHub-hosted Mac,
# giving up on a CTAN mirror that stands still.
#
# The cask's URL is CTAN's redirector, which names another mirror at each
# request; Homebrew resolves it once and then waits on that mirror for ever.
# On 2026-12-22 two runs spent their whole 30 minutes there (51174853292,
# 51191802050), where the download takes about 90 s. So the package is fetched
# first (`brew fetch`), with curl told to stop below 8 MB/s for 45 s and the
# whole fetch bounded, and a failed one is asked for again. The last attempt,
# the install itself, has no bound of its own but the job's. Homebrew checks
# the package's SHA-256 whichever mirror it came from.
set -euo pipefail

cask=mactex-no-gui
bound=${MACTEX_FETCH_SECONDS:-420}
tries=${MACTEX_FETCH_TRIES:-3}

rc=$(mktemp)
trap 'rm -f "$rc"' EXIT
printf 'connect-timeout = 20\nspeed-limit = 8000000\nspeed-time = 45\n' > "$rc"

# (macOS has no timeout(1). The command runs in a process group of its own, so
# that its curl ends with it.)
bounded() {
  perl -e '
    my $t = shift; my $p = fork;
    if (!$p) { setpgrp; exec @ARGV; exit 127 }
    $SIG{ALRM} = sub { kill "TERM", -$p; waitpid $p, 0; exit 124 };
    alarm $t; waitpid $p, 0; exit($? & 127 ? 1 : $? >> 8);' "$@"
}

for ((i = 1; i <= tries; i++)); do
  start=$SECONDS
  if HOMEBREW_CURLRC=$rc HOMEBREW_CURL_RETRIES=1 bounded "$bound" brew fetch --cask "$cask" > /dev/null; then
    echo "$cask fetched in $((SECONDS - start)) s (attempt $i)"
    break
  fi
  echo "$cask: attempt $i of $tries gave up after $((SECONDS - start)) s"
done
brew install --cask "$cask" > /dev/null
