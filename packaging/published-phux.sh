#!/usr/bin/env bash
# Installs the phux that people have on a channel. HOME is its home, and the program is HOME/bin/phux.
#
# usage: published-phux.sh CHANNEL HOME
set -euo pipefail
channel=$1 home=$2
root="$(cd "$(dirname "$0")/.." && pwd)"
# By its commit, as the installer takes next for blood.
was=""
if [ "$channel" = blood ]; then
  was="$(curl -fsSL --retry 5 https://github.com/no-phux/phux/releases/download/channels/blood.json | jq -er .products.phux.sha)"
fi
mkdir "$home"
unset "${!XDG_@}"
HOME="$home" "$root/.github/again.sh" sh "$root/scripts/install.sh" --channel "$channel" ${was:+--revision "$was"} \
  --no-service --no-repo --no-modify-path --install-dir "$home/bin"
