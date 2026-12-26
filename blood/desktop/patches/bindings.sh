#!/bin/sh
# bindings.sh UI NATIVE: writes what C needs for the Wayland protocols that the two packages speak into their linux/third_party.
set -eu
# It comes with Wayland's headers. Without them `ui` is built without windows, and needs none.
command -v wayland-scanner >/dev/null || exit 0
from="$(pkg-config --variable=pkgdatadir wayland-protocols)" || {
  echo "bindings.sh: install wayland-protocols" >&2
  exit 1
}
bind() { # PACKAGE XML
  to="$1/linux/third_party/$(basename "$2")"
  mkdir -p "$1/linux/third_party"
  wayland-scanner client-header "$from/$2.xml" "$to-client-protocol.h"
  wayland-scanner private-code "$from/$2.xml" "$to-protocol.c"
}
bind "$1" stable/viewporter/viewporter
bind "$1" staging/fractional-scale/fractional-scale-v1
bind "$1" unstable/text-input/text-input-unstable-v3
[ -z "${2:-}" ] || bind "$2" unstable/primary-selection/primary-selection-unstable-v1
