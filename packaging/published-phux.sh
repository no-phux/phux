#!/usr/bin/env bash
# Installs the phux that people have on a channel. HOME is its home, and the program is HOME/bin/phux.
#
# usage: published-phux.sh CHANNEL HOME
set -euo pipefail
channel=$1 home=$2
root="$(cd "$(dirname "$0")/.." && pwd)"
mkdir "$home"
unset "${!XDG_@}"
HOME="$home" "$root/.github/again.sh" sh "$root/scripts/install.sh" --channel "$channel" \
  --no-service --no-repo --no-modify-path --install-dir "$home/bin"
