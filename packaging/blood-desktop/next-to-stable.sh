#!/usr/bin/env bash
# Leads from a next that is not out yet to the stable that people have, while a server runs: `phux update --channel
# stable`, with what is out on GitHub. What runs in the server goes on, and stable starts one on the same files. So
# whoever tries next can go back, also if the one is in Blood and the other in Rust, and if next has the higher number.
#
# usage: next-to-stable.sh DIST     holds phux-next.SHA-TARGET.tar.gz with its .sha256 and, for a Mac, phux-server-next.SHA-TARGET
#
# UNSIGNED=true is for a try of a build that may not have the place of a phux in use. Needs jq, minisign, perl and the network.
set -euo pipefail
[ "$#" -eq 1 ] || { sed -n '6p' "$0" >&2; exit 2; }
# shellcheck source=packaging/blood-desktop/served.sh
source "$(dirname "$0")/served.sh"
# shellcheck source=packaging/blood-desktop/running.sh
source "$(dirname "$0")/running.sh"
dist="$(cd "$1" && pwd)"
if [ "${UNSIGNED:-false}" = true ]; then at=/tmp; else at=/var/tmp; fi
work="$(mktemp -d "$at/ns.XXXXXX")" && work="$(cd "$work" && pwd -P)"
for name in $(env | sed -nE 's/^((PHUX|XDG)_[A-Z0-9_]*)=.*/\1/p'); do unset "$name"; done
bin="$work/home/.local/bin"
trap 'ends_all; rm -rf "${work:?}"' EXIT
export SERVED="$work/served" HOME="$work/home" XDG_RUNTIME_DIR="$work/run" SHELL=/bin/sh
export PHUX_NO_SERVICE=1 PHUX_NO_UPDATE_CHECK=1 PHUX_NO_AUTO_LISTEN=1 PHUX_REQUIRE_SIGNATURE=1
mkdir -p "$SERVED" "$work/tools" "$HOME/.config/phux"
mkdir -m 700 "$XDG_RUNTIME_DIR"
printf '[defaults]\nshell = "/bin/sh"\n' >"$HOME/.config/phux/config.toml"

next="$(basename "$(find "$dist" -name "phux-next.*-$target.tar.gz")" "-$target.tar.gz")" && next="${next#phux-}"
[[ $next =~ ^next\.[0-9a-f]{40}$ ]] || fail "no phux of next for $target in $dist"
find "$dist" -name "phux*-$next-$target.tar.gz*" ! -name '*.minisig' -exec cp {} "$SERVED/" \;
number="$(tar -xzOf "$SERVED/phux-$next-$target.tar.gz" "phux-$next-$target/phux" >"$work/phux" && chmod 755 "$work/phux" && "$work/phux" --version)"
number="${number#phux }" && number="${number%%[+ ]*}"
minisign -G -W -f -p "$work/key.pub" -s "$work/key" >/dev/null
jq --arg version "$number" --arg sha "${next#next.}" --arg target "$target" --arg digest "$(sum "$SERVED/phux-$next-$target.tar.gz")" '
  .channel = "next" | .products |= {phux} | .products.phux |= (.version = $version | .release = "next" | .sha = $sha |
  .artifacts |= {($target): {name: "phux-next.\($sha)-\($target).tar.gz", sha256: $digest,
    url: "https://github.com/no-phux/phux/releases/download/next/phux-next.\($sha)-\($target).tar.gz"}})' \
  "$root/packaging/release-manifest/stable.json" >"$SERVED/next.json"
for file in "$SERVED"/*.sha256 "$SERVED/next.json"; do
  minisign -S -s "$work/key" -m "$file" -x "$file.minisig" </dev/null >/dev/null
done
installer_with_key "$work/key.pub" "$work/install.sh"
# Only the installer has that other curl and another key. The phux itself is as it goes out, and asks GitHub.
serving_curl "$work/tools/curl"
PATH="$work/tools:$PATH" sh "$work/install.sh" --channel next --no-repo --no-modify-path --install-dir "$bin"

begins
is_from "$next" || fail "the server runs $(runs)"
goes_on "before the update" before
echo "ok    $(phux --version) is installed, and its server runs $(runs)"

ends_well update --channel stable
stable="$(phux --version)" && stable="${stable#phux }"
[[ $stable =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "after phux update --channel stable it is phux $stable"
until_ok is_from "v$stable" || fail "after phux update --channel stable the server runs $(runs)"
goes_on "after phux update --channel stable" updated
says last
echo "ok    phux update --channel stable brought $stable, and the server went on with it"

starts_twice "v$stable" first last
echo "ok    $stable also starts a server itself, twice, with the sessions and the chat of before"
