#!/bin/sh
# Fails when an entry point of an engine for this machine traps or crashes on a null that
# libghostty's header allows, or when nulls.c does not call it.
#
# usage: nulls.sh PREFIX
set -eu
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# phux's own helpers (`shim`, `wasm`) are not in the header.
missing=$(sed -n 's/^@export("\(ghostty_[a-z0-9_]*\)").*/\1/p' "$here"/*.blood | grep -vE '^ghostty_(shim|wasm)_' | sort -u |
    while read -r name; do grep -q "T($name," "$here/nulls.c" || echo "$name"; done)
[ -z "$missing" ] || { echo "nulls.c does not call: $missing" >&2; exit 1; }
${CC:-cc} -std=c11 -fno-builtin -D_DEFAULT_SOURCE -D_DARWIN_C_SOURCE -I"$1/include" "$here/nulls.c" "$1/lib/libghostty-vt.a" -lm -lpthread -o "$work/nulls"
"$work/nulls" >"$work/out" 2>&1 || { echo "the engine does not take every null its header allows:" >&2; cat "$work/out" >&2; exit 1; }
