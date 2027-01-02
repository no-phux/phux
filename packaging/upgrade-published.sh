#!/usr/bin/env bash
# Upgrades servers to PHUX from the one that people have on each CHANNEL, as `phux update` does it. It never goes
# back. What is out and not of an earlier commit, or has no 2.0 server, fails: a build that takes the place of another
# without an upgrade from it shown goes to nobody.
#
# usage: upgrade-published.sh PHUX CHANNEL...     (in a checkout of the commit that PHUX was built from)
set -euo pipefail
[ $# -ge 2 ] || { sed -n '6p' "$0" >&2; exit 2; }
own=$1 root="$(cd "$(dirname "$0")/.." && pwd)"
shift
# The verb is only in a phux that has the 2.0 server.
two() { "$1" preview-upgrade --help >/dev/null 2>&1; }
label() { "$1" --version | awk '{print $2; exit}'; }
two "$own" || { echo "::error::this phux has no 2.0 server"; exit 1; }
# --depth would make a whole checkout shallow.
depth=""
[ "$(git rev-parse --is-shallow-repository)" = false ] || depth=--depth=513
"$root/.github/again.sh" git fetch -q --no-tags $depth origin main
# LABEL: VERSION+CHANNEL.COMMIT, or a numbered release, whose commit may be too far back to be here.
earlier() {
  local commit="${1##*.}" mine
  if [[ $1 != *+* ]]; then
    mine="$(label "$own")"
    [ "$(printf '%s\n' "$1" "${mine%%+*}" | sort -V | head -1)" = "$1" ]
    return
  fi
  git cat-file -e "$commit^{commit}" || { echo "::error::the history here does not reach back to $1"; exit 1; }
  # By any parent: a merge has its branch first, and what is out on the other side.
  [ "$(git rev-parse "$commit^{commit}")" != "$(git rev-parse HEAD)" ] && git merge-base --is-ancestor "$commit" HEAD
}
for channel; do
  home="$PWD/.people-$channel"
  # A build of stable names it twice.
  [ ! -e "$home" ] || continue
  bash "$root/packaging/published-phux.sh" "$channel" "$home"
  out="$home/bin/phux"
  build="$(label "$out")"
  echo "== from $channel, $build"
  if ! earlier "$build"; then echo "::error::$build is out, and not of an earlier commit: no upgrade from it can be shown"; exit 1; fi
  if ! two "$out"; then echo "::error::$build is out, and has no 2.0 server: no upgrade from it can be shown"; exit 1; fi
  bun "$root/tools/main.ts" blood-upgrades 2.0 "$out" "$own"
  bun "$root/tools/main.ts" blood-upgrades all "$out" "$own"
  # One that can't take over, and the old one goes on.
  bun "$root/tools/main.ts" blood-upgrades back "$out" "$own"
done
