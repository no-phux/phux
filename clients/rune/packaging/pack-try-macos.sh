#!/usr/bin/env bash
# Pack a Mac app and a phux server into a folder that runs beside an installed Phux (try-macos.sh).
# The app gets a name and an identifier of its own, and takes no links, files or services: macOS keeps
# preferences and permissions by identifier, and would otherwise count both as one app.
#
# usage: pack-try-macos.sh ARCHIVE PHUX OUT_DIR
# ARCHIVE is the zip of `cargo xtask package`. Fails unless both programs have the Blood engine.
set -euo pipefail
[ "$#" -eq 3 ] || { sed -n '6p' "$0" >&2; exit 2; }
archive=$1 phux=$2 out=$3
here="$(cd "$(dirname "$0")" && pwd)"
dir="$out/phux-blood-try"
app="$dir/Phux Blood.app"
mkdir -p "$dir"
ditto -x -k "$archive" "$out/unpacked"
mv "$out/unpacked/"Phux*.app "$app"
rmdir "$out/unpacked"
cp "$phux" "$dir/phux"
cp "$here/try-macos.sh" "$dir/try-phux.sh"

plist="$app/Contents/Info.plist"
edit() { /usr/libexec/PlistBuddy -c "$1" "$plist"; }
edit "Set :CFBundleIdentifier sh.phux.rune.blood-try"
edit "Set :CFBundleName Phux Blood"
edit "Set :CFBundleDisplayName Phux Blood"
edit "Delete :CFBundleURLTypes"
edit "Delete :CFBundleDocumentTypes"
edit "Delete :NSServices"
edit "Delete :NSUserActivityTypes"
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict "$app"

# Blood names a source line where a program can stop; libghostty has no such names.
pin="$(jq -r .commit "$here/../../../.config/blood-toolchain.json")"
{
  echo "phux $(git -C "$here" rev-parse HEAD), engine built with Blood $pin"
  for program in "$dir/phux" "$app/Contents/MacOS/phux-rune"; do
    lines="$(LC_ALL=C grep -aoE '[a-z_]+\.blood:[0-9]+' "$program" | sort -u)"
    [ -n "$lines" ] || { echo "error: $program has no Blood engine" >&2; exit 1; }
    echo "$(basename "$program"): $(wc -l <<<"$lines" | tr -d ' ') source lines of the Blood engine, such as $(head -3 <<<"$lines" | tr '\n' ' ')"
  done
} | tee "$dir/ENGINE.txt"
ditto -c -k --keepParent "$dir" "$out/phux-blood-try-macos-arm64.zip"
