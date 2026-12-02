#!/usr/bin/env bash
# Immutable local renderer evidence, not an app/server launch or a visual pass:
# snap.sh paints every review frame, then visual_review.py packages the
# reviewed families.
# Usage: bash clients/rune/scripts/visual-review.sh /absolute/fresh/before
set -euo pipefail
scripts="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="$(cd "$scripts/../../.." && pwd)"
if [[ $# != 1 || "$1" != /* ]]; then
    echo "usage: bash clients/rune/scripts/visual-review.sh ABS_FRESH_OUT" >&2
    exit 2
fi
out="$1"
python3 -B "$scripts/visual_review.py" "$out" --repo "$repo" --check-output || exit 2
if [[ -e "$out" || -L "$out" ]]; then
    echo "refusing existing output (use separate fresh before/after directories): $out" >&2
    exit 2
fi
# mkdir, without -p, also rejects concurrent claims of this exact output.
mkdir "$out"
bash "$scripts/snap.sh" "$out"
python3 -B "$scripts/visual_review.py" "$out" --repo "$repo" >"$out/logs/manifest.log" 2>&1 || {
    cat "$out/logs/manifest.log" >&2
    exit 1
}
echo "Evidence: $out/index.html"
echo "NOT REVIEWED: complete $out/judgments.md after inspecting before and after."
