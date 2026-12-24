#!/usr/bin/env bash
# Build the desktop app's program with BLOOD, the compiler, for the oldest system it supports.
#
# usage: build.sh OUT [bterm]
#
# `bterm` builds Blood's own terminal instead, from the pinned commit. It uses the same window kit, so
# the packages can be tried without phux's app. On Linux the program needs wgpu-native in `lib` beside
# itself; the one it was built with is left in OUT-wgpu.
set -euo pipefail
[ "$#" -ge 1 ] || { sed -n '4p' "$0" >&2; exit 2; }
root="$(cd "$(dirname "$0")/../.." && pwd)"
mkdir -p "$(dirname "$1")"
out="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
: "${BLOOD:?names the compiler}"
case "$(uname -s)" in
  Darwin) export MACOSX_DEPLOYMENT_TARGET=14.0 ;;
  Linux) BLOOD_CC="$(bash "$root/packaging/blood-desktop/wgpu.sh" "$out-wgpu")" && export BLOOD_CC ;;
esac
if [ "${2:-}" != bterm ]; then
  cd "$root"
  exec bun tools/main.ts desk build desk.main --release -o "$out"
fi
source="$out-source"
commit="$(jq -r .commit "$root/.config/blood-toolchain.json")"
git init -q "$source"
cd "$source"
git fetch -q --depth 1 https://github.com/anomalyco/blood "$commit"
git checkout -q --detach FETCH_HEAD
export BLOOD_STD_STORE=0
"$BLOOD" --db "$out-store" load --stage-only .
"$BLOOD" --db "$out-store" build bterm.main -o "$out"
