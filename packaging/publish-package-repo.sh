#!/usr/bin/env bash
# Put the metadata that build-package-repo.sh made in SITE on the public `repodata` release.
#
#   GH_REPO=no-phux/phux bash packaging/publish-package-repo.sh SITE
#   bash packaging/publish-package-repo.sh --order SITE   # only name the files, in the order they go out
#
# People install from it at any moment. What an index names goes out under names that the index before it does
# not have, then the indexes change, each signature beside what it signs. What the index before named stays
# until the next time, as GitHub may still hand that index out for a while.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# apt reads InRelease, and Release with Release.gpg only when that is away: so they go first.
order() {
  (cd "$1" && printf '%s\n' *.xml.gz Packages.?z phux.asc phux.repo Release Release.gpg InRelease repomd.xml repomd.xml.asc)
}
if [[ $1 == --order ]]; then
  order "$2/repodata"
  exit
fi

site="$1/repodata"
mapfile -t files < <(order "$site")
before="$(mktemp)"
trap 'rm -f "$before"' EXIT
curl -fsSL --retry 5 --retry-all-errors "https://github.com/$GH_REPO/releases/download/repodata/repomd.xml" -o "$before"
bun "$ROOT/tools/main.ts" replace-assets repodata "${files[@]/#/$site/}"
gh release view repodata --json assets --jq '.assets[].name' | while read -r asset; do
  if [[ -f $site/$asset || $asset == Packages.?z ]] || grep -qF "repodata/$asset\"" "$before"; then continue; fi
  "$ROOT/.github/again.sh" gh release delete-asset repodata "$asset" --yes
done
