#!/usr/bin/env bash
# Downloads the newest build of next that is out and comes before a commit, which may be out itself by now.
# Prints its file name, or nothing when there is none. The file comes here, with its checksum.
#
# usage: earlier.sh phux|phux-desktop COMMIT TARGET     (needs gh and jq)
set -euo pipefail
[ "$#" -eq 3 ] || { sed -n '5p' "$0" >&2; exit 2; }
start="$1-next." ref=$2 end="-$3.tar.gz"
again="$(cd "$(dirname "$0")/../.." && pwd)/.github/again.sh"
repo="${GITHUB_REPOSITORY:-no-phux/phux}"
names="$(gh release view next -R "$repo" --json assets --jq '.assets | sort_by(.createdAt) | reverse[].name')"
while read -r name; do
  [[ $name == "$start"*"$end" ]] || continue
  sha="${name#"$start"}"
  sha="${sha%"$end"}"
  [ "$(gh api "repos/$repo/compare/$sha...$ref" --jq .status)" = ahead ] || continue
  "$again" gh release download --clobber next -R "$repo" --pattern "$name" --pattern "$name.sha256"
  shasum -a 256 --check "$name.sha256" >&2
  echo "$name"
  break
done <<<"$names"
