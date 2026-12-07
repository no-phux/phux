#!/usr/bin/env bash
# Clean release builds of the shipped executables, LLVM vs Forge, same rustc.
# usage: forge-eval/build.sh OUT_DIR   (run from the repo root)
set -euo pipefail
out=${1:?out dir}; mkdir -p "$out"
FORGE=${FORGE:-$HOME/.forge/bin/forge}
TC=${FORGE_TC:-1.100.1}   # Forge's stable plugin; rust-toolchain.toml must name the same rustc
unset RUSTC_WRAPPER CARGO_BUILD_RUSTC_WRAPPER
# Real rustup cargo: the mise/mbx wrapper caches across builds and skews clean timings.
export PATH="$HOME/.cargo/bin:$PATH"
"$FORGE" --forge-version > "$out/forge-version.txt"
build() { # name extra-flags...
  local name=$1; shift
  local tdir="$out/target-$name"
  command rm -rf "$tdir"
  local s rc=0
  s=$(date +%s)
  CARGO_TARGET_DIR="$tdir" "$FORGE" +"$TC" build --locked --no-store --release -p phux -p phux-mcp "$@" \
    > "$out/build-$name.log" 2>&1 || rc=$?
  echo "$name rc=$rc secs=$(( $(date +%s) - s ))" | tee -a "$out/summary.txt"
  for b in phux phux-mcp; do
    [ -f "$tdir/release/$b" ] && echo "$name size $b $(/usr/bin/stat -f %z "$tdir/release/$b")" | tee -a "$out/summary.txt"
  done
  grep -c 'forge: warning' "$out/build-$name.log" | sed "s/^/$name forge-warnings /" | tee -a "$out/summary.txt" || true
}
: > "$out/summary.txt"
build llvm --llvm
build forge
