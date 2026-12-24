#!/usr/bin/env bash
# Build the desktop app's program with BLOOD, the compiler, for the oldest system it supports.
#
# usage: build.sh OUT
#
# Beside it go OUT-notices.md, for what is compiled in, and on Linux OUT-wgpu with the wgpu-native it
# was built with, which it looks for in `lib` beside itself.
set -euo pipefail
[ "$#" -eq 1 ] || { sed -n '4p' "$0" >&2; exit 2; }
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
mkdir -p "$(dirname "$1")"
out="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
: "${BLOOD:?names the compiler}"
case "$(uname -s)" in
  Darwin) export MACOSX_DEPLOYMENT_TARGET=14.0 ;;
  Linux) BLOOD_CC="$(bash "$here/wgpu.sh" "$out-wgpu")" && export BLOOD_CC ;;
esac
cd "$root"
bun tools/main.ts desk build desk.main --release -o "$out"
# Blood's own list, from the commit that was built: it names more than the terminal engine's.
commit="$(jq -r .commit .config/blood-toolchain.json)"
theirs="${XDG_CACHE_HOME:-$HOME/.cache}/phux/blood/source-${commit:0:10}/THIRD-PARTY-NOTICES.md"
grep -q '^## wayland-protocols ' "$theirs"
{ cat "$here/NOTICES.md" && echo && sed 's/^#/##/' "$theirs"; } >"$out-notices.md"
