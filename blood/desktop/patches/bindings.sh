#!/bin/sh
# bindings.sh NATIVE: writes what its C needs for the Wayland protocol that it speaks into linux/third_party.
set -eu
# It comes with Wayland's headers. Without them `ui` is built without windows, and needs none.
command -v wayland-scanner >/dev/null || exit 0
from="$(pkg-config --variable=pkgdatadir wayland-protocols)" || {
  echo "bindings.sh: install wayland-protocols" >&2
  exit 1
}
xml="$from/unstable/primary-selection/primary-selection-unstable-v1.xml"
to="$1/linux/third_party/primary-selection-unstable-v1"
mkdir -p "$1/linux/third_party"
wayland-scanner client-header "$xml" "$to-client-protocol.h"
wayland-scanner private-code "$xml" "$to-protocol.c"
