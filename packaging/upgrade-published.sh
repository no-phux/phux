#!/usr/bin/env bash
# Upgrades servers to PHUX from the one that people have on each CHANNEL, as `phux update` does it. It never goes
# back, so a build that is out and not an earlier one is left out.
#
# usage: upgrade-published.sh PHUX CHANNEL...     (in a checkout of the commit that PHUX was built from)
set -euo pipefail
own=$1 root="$(cd "$(dirname "$0")/.." && pwd)"
shift
# The verb is only in a phux that has the 2.0 server.
two() { "$1" preview-upgrade --help >/dev/null 2>&1; }
label() { "$1" --version | awk '{print $2; exit}'; }
two "$own" || { echo "::error::this phux has no 2.0 server"; exit 1; }
# BLOOD was the channel's branch before main, and all of its builds come before main's.
# --depth would make a whole checkout shallow.
depth=""
[ "$(git rev-parse --is-shallow-repository)" = false ] || depth=--depth=513
"$root/.github/again.sh" git fetch -q --no-tags $depth origin main +refs/heads/BLOOD:refs/remotes/origin/BLOOD
# LABEL: VERSION+CHANNEL.COMMIT, or a numbered release, whose commit may be too far back to be here.
earlier() {
  local commit="${1##*.}" mine
  if [[ $1 != *+* ]]; then
    mine="$(label "$own")"
    [ "$(printf '%s\n' "$1" "${mine%%+*}" | sort -V | head -1)" = "$1" ]
    return
  fi
  git cat-file -e "$commit^{commit}" || { echo "::error::the history here does not reach back to $1"; exit 1; }
  git merge-base --is-ancestor "$commit" HEAD~1 ||
    { ! git merge-base --is-ancestor "$commit" HEAD && git merge-base --is-ancestor "$commit" origin/BLOOD; }
}
shown=0
for channel; do
  home="$PWD/.people-$channel"
  # A build of stable names it twice.
  [ ! -e "$home" ] || continue
  bash "$root/packaging/published-phux.sh" "$channel" "$home"
  out="$home/bin/phux"
  build="$(label "$out")"
  echo "== from $channel, $build"
  if ! earlier "$build"; then echo "::notice::$build is not of an earlier commit: no upgrade from it is shown"; continue; fi
  if ! two "$out"; then echo "::notice::$build has no 2.0 server: no upgrade is shown"; continue; fi
  bun "$root/tools/main.ts" blood-upgrades 2.0 "$out" "$own"
  bun "$root/tools/main.ts" blood-upgrades all "$out" "$own"
  shown=1
done
# Who publishes takes this for a try.
[ "$shown" = 1 ] || { echo "::error::no upgrade to this phux was shown"; exit 1; }
