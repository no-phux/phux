#!/usr/bin/env bash
# Builds the browser's terminal engine from blood/ghostty and vendors it.
#
# usage: BLOOD=COMPILER build-vt-wasm.sh [OUTPUT]
#
# OUTPUT defaults to the committed module, which only changes when the new one
# has the calls the client makes and passes the smoke test. The blood workflow
# runs this and commits the module, so its bytes come from one environment.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../.." && pwd)"
out="${1:-$repo/clients/phux-web/vendor/ghostty-vt.wasm}"
for tool in node wasm-opt; do
  command -v "$tool" >/dev/null || { echo "$tool missing; see docs/development.md#browser-client" >&2; exit 1; }
done
scratch="$(mktemp -d "${TMPDIR:-/tmp}/phux-vt-wasm.XXXXXX")"
trap 'rm -rf "$scratch"' EXIT

sh "$repo/blood/ghostty/build.sh" wasm "$scratch/built.wasm" --release --opt z
# Dropping the calls the client never makes leaves their code unused for wasm-opt to remove.
node "$here/prepare-vt-wasm.mjs" "$scratch/built.wasm"
wasm-opt --enable-simd --enable-bulk-memory --enable-sign-ext --enable-nontrapping-float-to-int \
  --enable-mutable-globals --enable-multivalue --enable-reference-types \
  -Oz "$scratch/built.wasm" -o "$scratch/engine.wasm"
node "$here/prepare-vt-wasm.mjs" "$scratch/engine.wasm"
node "$here/smoke-vt-wasm.mjs" "$scratch/engine.wasm"
cp "$scratch/engine.wasm" "$out"
echo "engine: $(wc -c <"$out" | tr -d ' ') bytes, $(gzip -9c "$out" | wc -c | tr -d ' ') gzipped -> $out"
