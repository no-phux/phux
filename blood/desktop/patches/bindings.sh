#!/bin/sh
# bindings.sh UI: writes what C needs for the Wayland protocols of the patches into UI/linux/third_party.
set -eu
# It comes with Wayland's headers. Without them `ui` is built without windows, and needs none.
command -v wayland-scanner >/dev/null || exit 0
from="$(pkg-config --variable=pkgdatadir wayland-protocols)" || {
  echo "bindings.sh: install wayland-protocols" >&2
  exit 1
}
for xml in stable/viewporter/viewporter staging/fractional-scale/fractional-scale-v1 \
  unstable/text-input/text-input-unstable-v3 unstable/primary-selection/primary-selection-unstable-v1; do
  to="$1/linux/third_party/$(basename "$xml")"
  wayland-scanner client-header "$from/$xml.xml" "$to-client-protocol.h"
  wayland-scanner private-code "$from/$xml.xml" "$to-protocol.c"
done
