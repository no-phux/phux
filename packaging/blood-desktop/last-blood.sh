# shellcheck shell=bash disable=SC2154
# What only the last build of blood has to show: it follows next. Sourced by install-proof.sh, and ends it.
# This phux follows next. The commit before its own stands there, as when next comes later.
parent="$(OWN=$new LC_ALL=C perl -0777 -ne 'print $1 if /blood\n$ENV{OWN}\n([0-9a-f]{40})\n/' "$work/new/phux")"
check "phux knows the commit before its own" test "${#parent}" -eq 40
jq --arg sha "$parent" '.products.phux.sha = $sha | .products["phux-blood"].sha = $sha' "$root/packaging/release-manifest/next.json" >"$SERVED/next.json"
minisign -S -s "$kit/key" -m "$SERVED/next.json" -x "$SERVED/next.json.minisig" </dev/null >/dev/null
check "it does not go back to an older build on next" bash -c '! "$1" update' _ "$bin/phux"
check "and leaves both as they are" is "$new"
check "it follows next" grep -qx next "$bin/.phux-channel"
if grep -q '^FAIL' "$results"; then exit 1; fi
exit 0
