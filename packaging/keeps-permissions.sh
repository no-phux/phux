#!/usr/bin/env bash
# packaging/keeps-permissions.sh APP|PROGRAM...: whether a Mac takes what was just signed for the phux that people have.
#
# A permission (Screen Recording, Accessibility, the microphone) belongs to whatever meets the designated requirement
# of the app that got it. An update that does not meet it is somebody else, and has to ask again. So each app or
# program here, and each helper in an app, is held against the one in the last stable release. Nothing that is
# downloaded is run.
set -euo pipefail

releases=https://github.com/no-phux/phux/releases/download
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
get() { curl -fsSL --retry 5 --retry-all-errors "$releases/$1" -o "$work/$2"; }
says() { codesign -dv "$2" 2>&1 | sed -n "s/^$1=//p"; }

# keeps OLD NEW
keeps() {
  local field was now wants
  for field in Identifier TeamIdentifier; do
    was="$(says "$field" "$1")" now="$(says "$field" "$2")"
    if [[ -z "$was" || "$was" != "$now" ]]; then
      echo "$(basename "$2"): $field is '$now', and '$was' in $release" >&2
      return 1
    fi
  done
  wants="$(codesign -d -r- "$1" 2>/dev/null | sed -n 's/^#* *designated => //p')"
  if [[ -z "$wants" ]] || ! codesign --verify "-R=$wants" "$2"; then
    echo "$(basename "$2") does not meet what $release asks: $wants" >&2
    return 1
  fi
  echo "$(basename "$2") is to a Mac what it was in $release"
}

get channels/stable.json stable.json
release="$(jq -er .products.phux.release "$work/stable.json")"
[[ "$release" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "not a release: $release" >&2; exit 1; }
for new in "$@"; do
  new="${new%/}"
  case "$(basename "$new")" in
    "phux Server.app") asset=phux-server ;;
    *.app) asset=phux-desktop ;;
    phux) asset=phux ;;
    # Inside phux, and nobody gives it a permission of its own.
    *) continue ;;
  esac
  archive="$asset-$release-aarch64-apple-darwin.tar.gz"
  get "$release/$archive" "$archive"
  get "$release/$archive.sha256" "$archive.sha256"
  (cd "$work" && shasum -a 256 -c "$archive.sha256" >/dev/null)
  mkdir "$work/$asset"
  tar -xzf "$work/$archive" -C "$work/$asset" --strip-components 1
  if [[ "$asset" == phux ]]; then
    keeps "$work/phux/phux" "$new"
    continue
  fi
  old=("$work/$asset"/*.app)
  [[ ${#old[@]} -eq 1 && -d "${old[0]}" ]] || { echo "$archive has no one app" >&2; exit 1; }
  keeps "${old[0]}" "$new"
  for helper in "${old[0]}"/Contents/MacOS/*; do
    now="$new/Contents/MacOS/$(basename "$helper")"
    [[ ! -e "$now" ]] || keeps "$helper" "$now"
  done
done
