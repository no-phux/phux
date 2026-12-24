#!/usr/bin/env bash
# Fetch the pinned wgpu-native (wgpu.json) into DIR for a Linux build of Blood's `ui`, and print a C
# compiler for BLOOD_CC that finds it. The program will look for the library in `lib` beside itself.
#
# usage: BLOOD_CC=$(wgpu.sh DIR)     CC names the clang behind it, or BLOOD_CC as it was.
set -euo pipefail
[ "$#" -eq 1 ] || { sed -n '5p' "$0" >&2; exit 2; }
here="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$1"
dir="$(cd "$1" && pwd)"
arch="$(uname -m)"
version="$(jq -r .version "$here/wgpu.json")"
digest="$(jq -er ".sha256[\"$arch\"]" "$here/wgpu.json")"
zip="$dir/wgpu.zip"
url="https://github.com/gfx-rs/wgpu-native/releases/download/$version/wgpu-linux-$arch-release.zip"
curl -fsSL --retry 3 -o "$zip" "$url"
echo "$digest  $zip" | sha256sum --check --quiet >&2
unzip -qo "$zip" -d "$dir"
rm "$zip"
# The static archive would be linked instead and is four times the size.
rm -f "$dir/lib/libwgpu_native.a"
cat >"$dir/cc" <<CC
#!/bin/sh
exec ${CC:-${BLOOD_CC:-clang}} -DUI_LINUX_HAS_WGPU=1 -I"$dir/include" -L"$dir/lib" '-Wl,-rpath,\$ORIGIN/lib' "\$@"
CC
chmod +x "$dir/cc"
echo "$dir/cc"
