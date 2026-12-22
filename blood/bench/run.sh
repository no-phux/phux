#!/usr/bin/env bash
# Compare Blood's terminal engine with phux's pinned libghostty, natively.
# usage: BLOOD=/path/to/blood GHOSTTY=/dir/with/include+lib blood/bench/run.sh OUT_DIR
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
out=$1
mkdir -p "$out"
export BLOOD_JOBS=${BLOOD_JOBS:-4}
(cd "$here/engines" && "$BLOOD" pkg lock && "$BLOOD" build vtlab.main --release -o "$out/b") </dev/null
cc -O2 -I"$GHOSTTY/include" "$here/engines/ghostty.c" -o "$out/g" "$GHOSTTY"/lib/*.a
cd "$out"
python3 -I "$here/engines/corpus.py" "$here/../.."
echo "== throughput, MiB/s, best of 3 (blood, libghostty)"
for c in ascii sgr unicode tui gitlog; do
    echo "$c $(./b bench corpus/$c 200 60 3) $(./g bench corpus/$c 200 60 3)"
done
echo "== fuzz, 80x24, cell by cell"
for k in core wild; do
    ./b cases corpus/fuzz-$k 80 24 >b.$k & ./g cases corpus/fuzz-$k 80 24 >g.$k
    wait
    python3 -I "$here/engines/fuzz_diff.py" $k | head -2
done
echo "== scrollback and reflow"
for m in h l; do
    ./b reflow corpus/reflow-$m 80 24 50 24 120 40 80 24 >b.r & ./g reflow corpus/reflow-$m 80 24 50 24 120 40 80 24 >g.r
    wait
    python3 -I "$here/engines/reflow_diff.py" b.r g.r
done
