#!/usr/bin/env bash
# Make what a person installs out of the built app.
#
#   bundle.sh mac PROGRAM VERSION BUILD OUT_DIR          OUT_DIR/Phux Blood.app, sealed ad hoc
#   bundle.sh linux PROGRAM LIBRARY BUILD OUT_DIR        OUT_DIR/phux-blood
#   bundle.sh pack APP_OR_DIRECTORY ID TARGET OUT_DIR    phux-desktop-ID-TARGET.tar.gz and its .sha256
#
# VERSION is phux's (X.Y.Z). BUILD says which build this is, such as blood.<commit>; it is written into
# the bundle, where `phux update` reads it. The installer and `phux update` take the archives, which
# hold one directory named like the archive.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
APP="Phux Blood.app"
die() { echo "bundle.sh: $*" >&2; exit 1; }
usage() { sed -n '4,6p' "$0" >&2; exit 2; }

# PROGRAM INTO: what the licences of its parts ask for. build.sh wrote the program's own list.
legal() {
  local program=$1 into=$2
  cp "$program-notices.md" "$into/PHUX-BLOOD-NOTICES.md"
  cp "$root/LICENSE" "$root/NOTICE" "$root/THIRD-PARTY-NOTICES.md" "$into/"
}

# Every Mac that runs macOS 14.4 has what the program links.
fits_mac() {
  local oldest
  oldest="$(otool -l "$1" | awk '$1 == "minos" { print $2; exit }')"
  [ "$oldest" = 14.4 ] || die "built for macOS $oldest, not 14.4"
  if otool -L "$1" | tail -n +2 | grep -vE '^[[:space:]]*(/usr/lib/|/System/)' >&2; then die "links a library that macOS lacks"; fi
}

# Ubuntu 24.04 is the oldest system the app supports. A desktop has these libraries.
fits_linux() {
  local file=$1 name newest
  while read -r name; do
    case "$name" in
      libc.so.6 | libm.so.6 | libgcc_s.so.1 | libdl.so.2 | libpthread.so.0 | librt.so.1 | ld-linux-*) ;;
      libwayland-client.so.0 | libxkbcommon.so.0 | libxkbcommon-x11.so.0 | libxcb.so.1 | libxcb-*.so.*) ;;
      libharfbuzz.so.0 | libfontconfig.so.1 | libfreetype.so.6 | libdbus-1.so.3) ;;
      libwgpu_native.so) ;;
      *) die "$(basename "$file") needs $name" ;;
    esac
  done < <(readelf -d "$file" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p')
  newest="$(objdump -T "$file" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)"
  [ "$(printf '%s\nGLIBC_2.39\n' "$newest" | sort -V | tail -1)" = GLIBC_2.39 ] || die "$(basename "$file") needs $newest"
}

# The window kit leaves out what it finds no headers for, and says nothing.
whole_linux() {
  local program=$1 name bus=()
  # Notifications and file dialogs, once the app uses that package.
  ! grep -q '"native"' "$root/blood/desktop/package.blood" || bus=(dbus-1)
  for name in wayland-client xkbcommon xcb xcb-randr harfbuzz fontconfig freetype wgpu_native "${bus[@]}"; do
    readelf -d "$program" | grep -qE "NEEDED.*\[lib$name\.so" || die "built without lib$name"
  done
  # Input methods: opened by name when it runs on X11, and a protocol on Wayland.
  for name in libxcb-imdkit.so.1 zwp_text_input_manager_v3; do
    LC_ALL=C grep -aqF "$name" "$program" || die "built without $name"
  done
}

mac() {
  local program=$1 version=$2 build=$3 app="$4/$APP" icons size
  [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || die "not a version: $version"
  fits_mac "$program"
  mkdir -p "$4"
  rm -rf "$app"
  mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  install -m 755 "$program" "$app/Contents/MacOS/phux-blood"
  sed "s/@VERSION@/$version/; s/@BUILD@/$version/" "$here/Info.plist" >"$app/Contents/Info.plist"
  plutil -lint -s "$app/Contents/Info.plist"
  legal "$program" "$app/Contents/Resources"
  echo "$build" >"$app/Contents/Resources/phux-build"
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
  codesign --force --sign - --options runtime --timestamp=none "$app"
  codesign --verify --strict "$app"
  echo "$app"
}

linux() {
  local program=$1 library=$2 build=$3 dir="$4/phux-blood"
  fits_linux "$program"
  fits_linux "$library"
  whole_linux "$program"
  # shellcheck disable=SC2016
  readelf -d "$program" | grep -qF '[$ORIGIN/lib' || die "$program does not look for libraries in lib beside itself"
  rm -rf "$dir"
  mkdir -p "$dir/lib"
  install -m 755 "$program" "$dir/phux-blood"
  install -m 755 "$library" "$dir/lib/libwgpu_native.so"
  cp "$here/sh.phux.blood.desktop" "$dir/"
  cp "$here/icon.png" "$dir/sh.phux.blood.png"
  legal "$program" "$dir"
  echo "$build" >"$dir/phux-build"
  bash "$root/packaging/check-engine-notice.sh" "$dir/THIRD-PARTY-NOTICES.md" "$dir/phux-blood"
  echo "$dir"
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
  else cp -R "$from" "$stage/$stem/"; fi
  [ -z "$(find "$stage" -type l -print -quit)" ] || die "$from contains a symlink"
  COPYFILE_DISABLE=1 tar -czf "$out/$stem.tar.gz" -C "$stage" "$stem"
  rm -rf "$stage"
  (cd "$out" && if command -v sha256sum >/dev/null; then sha256sum "$stem.tar.gz"; else shasum -a 256 "$stem.tar.gz"; fi >"$stem.tar.gz.sha256")
  echo "$out/$stem.tar.gz"
}

[ "$#" -eq 5 ] || usage
command=$1
shift
case "$command" in mac | linux | pack) "$command" "$@" ;; *) usage ;; esac
