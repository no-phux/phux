#!/usr/bin/env bash
# Make the disk image that a person downloads: the app, an arrow, and a link to Applications.
#
# usage: image.sh APP OUT.dmg
#
# image.py made the picture and the places of the icons. Signing is a step of sign-macos-desktop.sh.
set -euo pipefail
[ "$#" -eq 2 ] || { sed -n '4p' "$0" >&2; exit 2; }
here="$(cd "$(dirname "$0")" && pwd)"
# The image names the app by its bundle name, not by the directory it was
# signed in: the updater's zip keeps the app's former directory name,
# and a download should not.
name="$(plutil -extract CFBundleName raw "$1/Contents/Info.plist")"
[[ -n "$name" && "$name" != */* && "$name" != .* ]]
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
trap 'exit 143' HUP INT TERM
ditto "$1" "$stage/$name.app"
ln -s /Applications "$stage/Applications"
install -m 644 "$here/image.tiff" "$stage/.background.tiff"
install -m 644 "$here/image.DS_Store" "$stage/.DS_Store"
# In the background, for a shell hears no signal while it waits for a command in front.
"$here/hdiutil.sh" create -volname "$name" -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$2" &
wait "$!"
"$here/hdiutil.sh" verify "$2" &
wait "$!"
