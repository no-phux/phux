#!/usr/bin/env bash
# Downloads the newest build of a channel that is out and comes before a commit, which may be out itself by now.
# Prints its file name, or nothing when there is none. The file comes here, with its checksum.
#
# usage: earlier.sh phux|phux-desktop CHANNEL COMMIT TARGET     (needs gh and jq)
set -euo pipefail
[ "$#" -eq 4 ] || { sed -n '5p' "$0" >&2; exit 2; }
start="$1-$2." ref=$3 end="-$4.tar.gz"
again="$(cd "$(dirname "$0")/../.." && pwd)/.github/again.sh"
repo="${GITHUB_REPOSITORY:-no-phux/phux}"
order() { gh api "repos/$repo/compare/$1...$2" --jq .status; }
names="$(gh release view "$2" -R "$repo" --json assets --jq '.assets | sort_by(.createdAt) | reverse[].name')"
while read -r name; do
  [[ $name == "$start"*"$end" ]] || continue
  sha="${name#"$start"}"
  sha="${sha%"$end"}"
  way="$(order "$sha" "$ref")"
  # BLOOD was the channel's branch before main, and its builds come before main's.
  if [ "$way" = diverged ] && [[ "$(order "$sha" BLOOD)" =~ ^(ahead|identical)$ ]]; then way=ahead; fi
  [ "$way" = ahead ] || continue
  "$again" gh release download --clobber "$2" -R "$repo" --pattern "$name" --pattern "$name.sha256"
  shasum -a 256 --check "$name.sha256" >&2
  echo "$name"
  break
done <<<"$names"
