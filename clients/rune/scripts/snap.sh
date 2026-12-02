#!/usr/bin/env bash
# Paint review frames through Rune's real renderer: every test named
# `*_visual_review_frames` (or those matching FILTER) writes its frames under
# OUT/<family>/. `just rune-snap` and visual-review.sh both come here.
# Usage: bash clients/rune/scripts/snap.sh /absolute/out [FILTER]
set -euo pipefail
if [[ $# -lt 1 || $# -gt 2 || "$1" != /* ]]; then
    echo "usage: bash clients/rune/scripts/snap.sh ABS_OUT [FILTER]" >&2
    exit 2
fi
out="$1"
filter="${2:-visual_review_frames}"
cd "$(dirname "${BASH_SOURCE[0]}")/.."

# Do not inherit a production server address or another run's preferences.
for name in ${!PHUX_@} ${!SIMCTL_CHILD_PHUX_@}; do
    unset "$name"
done
mkdir -p "$out/logs" "$out/prefs"
export RUNE_SNAP_DIR="$out"
export RUNE_PREFS_DIR="$out/prefs"

log="$out/logs/snap.log"
echo "painting $filter into $out"
if ! cargo test --locked --lib "$filter" -- --nocapture --test-threads=1 >"$log" 2>&1; then
    cat "$log" >&2
    exit 1
fi
if grep -q 'running 0 tests' "$log"; then
    echo "test filter matched nothing: $filter (see $log)" >&2
    exit 1
fi
