#!/usr/bin/env bash
# Make what a person installs out of the built app.
#
#   bundle.sh mac PROGRAM VERSION BUILD OUT_DIR          OUT_DIR/Phux Blood.app, sealed ad hoc
#   bundle.sh linux PROGRAM WGPU BUILD OUT_DIR           OUT_DIR/phux-blood
#   bundle.sh pack APP_OR_DIRECTORY ID TARGET OUT_DIR    phux-desktop-ID-TARGET.tar.gz and its .sha256
#   bundle.sh name BUILD FILE                            FILE says which build it is, as in the two above
#
# VERSION is phux's (X.Y.Z). WGPU is the folder that .github/actions/wgpu-native filled. BUILD says which build this is, blood.<commit> or vX.Y.Z; it is written into
# the bundle, where `phux update` reads it. The installer and `phux update` take the archives, which
# hold one directory named like the archive.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
APP="Phux Blood.app"
die() { echo "bundle.sh: $*" >&2; exit 1; }
usage() { sed -n '4,7p' "$0" >&2; exit 2; }

# PROGRAM INTO PART...: what the licences of its parts ask for. build.sh wrote the program's own list.
legal() {
  local program=$1 into=$2 name
  shift 2
  for name in 'Blood is released under the MIT License' 'Ghostty' "$@"; do
    grep -qF -- "$name" "$program-notices.md" || die "the notices do not name $name"
  done
  cp "$program-notices.md" "$into/PHUX-BLOOD-NOTICES.md"
  cp "$root/LICENSE" "$root/NOTICE" "$root/THIRD-PARTY-NOTICES.md" "$into/"
}

# INTO: the font of the icons, which the program looks for there, and its licence.
icon_font() {
  local fonts="$root/clients/rune/assets/fonts" name=JetBrainsMonoNLNerdFontMono-Regular.ttf
  LC_ALL=C grep -aqF "$name" "$program" || die "the program does not ask for $name"
  install -m 644 "$fonts/$name" "$fonts/JetBrainsMono-OFL.txt" "$1/"
  install -m 644 "$here/PhuxMarks.ttf" "$1/"
  install -m 644 "$root/clients/rune/assets/identity/LICENSE" "$1/PhuxMarks-LICENSE.txt"
}

# FILE MACOS: every Mac that runs that macOS has what the program links.
fits_mac() {
  local oldest
  oldest="$(otool -l "$1" | awk '$1 == "minos" { print $2; exit }')"
  [ "$oldest" = "$2" ] || die "$(basename "$1") is built for macOS $oldest, not $2"
  if otool -L "$1" | tail -n +2 | grep -vE '^[[:space:]]*(/usr/lib/|/System/)' >&2; then die "links a library that macOS lacks"; fi
}

# Ubuntu 22.04 is the oldest system the app supports, as for the phux command. A desktop has these libraries.
fits_linux() {
  local file=$1 name newest
  while read -r name; do
    case "$name" in
      libc.so.6 | libm.so.6 | libgcc_s.so.1 | libdl.so.2 | libpthread.so.0 | librt.so.1 | ld-linux-*) ;;
      libwayland-client.so.0 | libxkbcommon.so.0 | libxkbcommon-x11.so.0 | libxcb.so.1 | libxcb-*.so.*) ;;
      libharfbuzz.so.0 | libfontconfig.so.1 | libfreetype.so.6) ;;
      libwgpu_native.so) ;;
      *) die "$(basename "$file") needs $name" ;;
    esac
  done < <(readelf -d "$file" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p')
  newest="$(objdump -T "$file" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)"
  [ "$(printf '%s\nGLIBC_2.35\n' "$newest" | sort -V | tail -1)" = GLIBC_2.35 ] || die "$(basename "$file") needs $newest"
}

# The window kit leaves out what it finds no headers for, and says nothing.
whole_linux() {
  local program=$1 name
  for name in wayland-client xkbcommon xcb xcb-randr harfbuzz fontconfig freetype wgpu_native; do
    readelf -d "$program" | grep -qE "NEEDED.*\[lib$name\.so" || die "built without lib$name"
  done
  # Input methods: a library that is opened when it runs on X11, and a protocol on Wayland. Then what
  # needs D-Bus: that library, screen readers, notices and file dialogs. And the name that readers say.
  for name in libxcb-imdkit.so.1 zwp_text_input_manager_v3 libdbus-1.so.3 org.a11y.atspi \
    org.freedesktop.Notifications org.freedesktop.portal.FileChooser 'Phux Blood'; do
    LC_ALL=C grep -aqF "$name" "$program" || die "built without $name"
  done
}

# The same on a Mac, where all of it comes from the system.
whole_mac() {
  local program=$1 name
  for name in AppKit Metal UserNotifications UniformTypeIdentifiers; do
    otool -L "$program" | grep -qF "/$name.framework/" || die "built without $name"
  done
  for name in accessibilityChildren phuxService NSOpenPanel; do
    LC_ALL=C grep -aqF "$name" "$program" || die "built without $name"
  done
}

# It runs here, and says whether the voice model is on this computer. A builder has none, and that is an answer too.
starts() {
  local status=0
  "$1" has || status=$?
  [ "$status" -le 1 ] || die "$(basename "$1") does not start: $status"
}

mac() {
  local program=$1 version=$2 build=$3 app="$4/$APP" icons size
  [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "not a version: $version"
  fits_mac "$program" 14.4
  fits_mac "$program-voice" 15.0
  whole_mac "$program"
  mkdir -p "$4"
  rm -rf "$app"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  install -m 755 "$program" "$app/Contents/MacOS/phux-blood"
  install -m 755 "$program-voice" "$app/Contents/MacOS/phux-voice"
  # The engine looks for its Metal code there.
  install -m 644 "$program-voice-parts"/* "$app/Contents/Resources/"
  sed "s/@VERSION@/$version/; s/@BUILD@/$version/" "$here/Info.plist" >"$app/Contents/Info.plist"
  plutil -lint -s "$app/Contents/Info.plist"
  legal "$program" "$app/Contents/Resources"
  icon_font "$app/Contents/Resources"
  name_build "$build" "$app/Contents/Resources/phux-build"
  icons="$(mktemp -d)/AppIcon.iconset"
  mkdir "$icons"
  for size in 16 32 128 256; do
    sips -z "$size" "$size" "$here/icon.png" --out "$icons/icon_${size}x$size.png" >/dev/null
    sips -z "$((size * 2))" "$((size * 2))" "$here/icon.png" --out "$icons/icon_${size}x$size@2x.png" >/dev/null
  done
  cp "$here/icon.png" "$icons/icon_512x512.png"
  iconutil -c icns "$icons" -o "$app/Contents/Resources/AppIcon.icns"
  rm -rf "$(dirname "$icons")"
  bash "$root/packaging/check-engine-notice.sh" "$app/Contents/Resources/THIRD-PARTY-NOTICES.md" "$app/Contents/MacOS/phux-blood"
  # The system asks for the microphone in the name of the app, so both say that they use it.
  codesign --force --sign - --options runtime --timestamp=none --entitlements "$here/voice.entitlements" "$app/Contents/MacOS/phux-voice"
  codesign --force --sign - --options runtime --timestamp=none --entitlements "$here/voice.entitlements" "$app"
  codesign --verify --strict "$app"
  bash "$here/hears.sh" "$app"
  starts "$app/Contents/MacOS/phux-voice"
  echo "$app"
}

linux() {
  local program=$1 wgpu=$2 library="$2/lib/libwgpu_native.so" build=$3 dir="$4/phux-blood"
  fits_linux "$program"
  fits_linux "$program-voice"
  fits_linux "$library"
  whole_linux "$program"
  # shellcheck disable=SC2016
  readelf -d "$program" | grep -qF '[$ORIGIN/lib' || die "$program does not look for libraries in lib beside itself"
  rm -rf "$dir"
  mkdir -p "$dir/lib"
  install -m 755 "$program" "$dir/phux-blood"
  install -m 755 "$library" "$dir/lib/libwgpu_native.so"
  install -m 755 "$program-voice" "$dir/phux-voice"
  install -m 644 "$program-voice-parts"/* "$dir/lib/"
  starts "$dir/phux-voice"
  cp "$here/sh.phux.blood.desktop" "$dir/"
  cp "$here/icon.png" "$dir/sh.phux.blood.png"
  icon_font "$dir"
  # The kit's Wayland protocols and those of our patches.
  legal "$program" "$dir" 'xdg-shell (Wayland protocol)' 'text-input-unstable-v3 (Wayland protocol)'
  grep -q '^## .*wgpu-core ' "$wgpu/share/wgpu-native/NOTICES.md" || die "no notices of wgpu-native in $wgpu"
  cp "$wgpu/share/wgpu-native/NOTICES.md" "$dir/lib/WGPU-NATIVE-NOTICES.md"
  cp "$wgpu/share/wgpu-native/RUST-LIBRARY-COPYRIGHT.html" "$dir/lib/"
  name_build "$build" "$dir/phux-build"
  bash "$root/packaging/check-engine-notice.sh" "$dir/THIRD-PARTY-NOTICES.md" "$dir/phux-blood"
  echo "$dir"
}

# Its time is the commit's: `phux update` never replaces an app by one with an older time, and an older commit
# may be packed later than a newer one.
name_build() { # BUILD FILE
  local at commit
  # A release is built of the commit that is checked out: a try of it has no tag.
  if [[ "$1" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then commit=HEAD
  elif [[ "$1" =~ ^[a-z]+\.([0-9a-f]{40})$ ]]; then commit="${BASH_REMATCH[1]}"
  else die "neither vX.Y.Z nor CHANNEL.COMMIT: $1"; fi
  echo "$1" >"$2"
  at="$(TZ=UTC0 git -C "$root" log -1 --date=format-local:%Y%m%d%H%M.%S --format=%cd "$commit" --)" ||
    die "$1 names no commit that is here"
  TZ=UTC0 touch -t "$at" "$2"
}

pack() {
  local from=$1 id=$2 target=$3 out=$4 stage stem="phux-desktop-$2-$3"
  case "$id$target" in */* | *..*) die "ID and TARGET must not contain a path" ;; esac
  mkdir -p "$out"
  out="$(cd "$out" && pwd)"
  stage="$(mktemp -d)"
  mkdir "$stage/$stem"
  # ditto keeps the signature and the stapled ticket, and leaves AppleDouble files out.
  if command -v ditto >/dev/null; then ditto --norsrc "$from" "$stage/$stem/$(basename "$from")"
  else cp -Rp "$from" "$stage/$stem/"; fi
  [ -z "$(find "$stage" -type l -print -quit)" ] || die "$from contains a symlink"
  COPYFILE_DISABLE=1 tar -czf "$out/$stem.tar.gz" -C "$stage" "$stem"
  rm -rf "$stage"
  (cd "$out" && if command -v sha256sum >/dev/null; then sha256sum "$stem.tar.gz"; else shasum -a 256 "$stem.tar.gz"; fi >"$stem.tar.gz.sha256")
  echo "$out/$stem.tar.gz"
}

case "${1:-} $#" in
  "mac 5" | "linux 5" | "pack 5") "$@" ;;
  "name 3") name_build "$2" "$3" ;;
  *) usage ;;
esac
