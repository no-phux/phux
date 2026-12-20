#!/bin/sh
# Served at https://phux.sh/install-desktop: the phux installer for the desktop
# app. It passes --rune, the earlier name of --app, which every copy accepts.
set -eu
installer="$(curl -fsSL --proto =https https://phux.sh/install)" || {
  echo "phux: error: could not download https://phux.sh/install" >&2
  exit 1
}
exec sh -c "$installer" install.sh --rune "$@"
