#!/usr/bin/env bash
# Exercise only the retention decision, never the scheduler or a live home.
set -euo pipefail
RUNE_UPSTREAM_HOME="$(mktemp -d "${TMPDIR:-/tmp}/retention.XXXXXXXX")"
export RUNE_UPSTREAM_REPO="$RUNE_UPSTREAM_HOME"
export RUNE_UPSTREAM_SCRATCH_KEEP_HOURS=24
trap 'rm -rf -- "$RUNE_UPSTREAM_HOME"' EXIT
# shellcheck source=clients/rune/upstream/tick.sh
source "$(dirname "$0")/tick.sh"

old="$scratch/tick-old/audit"
new="$scratch/tick-new"
builds="$scratch/.disposable-builds"
mkdir -p "$old" "$new" "$builds"/{stale,busy,recent}
printf 'original input\n' >"$old/algorithm"
chmod 444 "$old/algorithm"
shasum -a 256 "$old/algorithm" >"$new/inputs"
find "$scratch" -exec touch -t 200001010000 {} +
touch "$new"
touch "$builds/recent/output"
touch -t 200001010000 "$builds/recent"
ln -s "$old" "$builds/link"
touch -h -t 200001010000 "$builds/link"

# lsof can report a holder even on a nonzero exit.
lsof() {
    if [[ "$2" == "$builds/busy" ]]; then printf 'holder\n'; fi
    return 1
}
prune_scratch
shasum -a 256 -c "$new/inputs"
[[ ! -e "$builds/stale" && -d "$builds/busy" && -d "$builds/recent" && -L "$builds/link" ]]

# A redirected cache root must never make retained inputs eligible.
mv "$builds" "$RUNE_UPSTREAM_HOME/caches"
ln -s "$scratch/tick-old" "$builds"
prune_scratch
shasum -a 256 -c "$new/inputs"
