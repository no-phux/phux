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

# Then next has a later commit: the same phux and app under its name.
later=0123456701234567012345670123456701234567
mkdir -p "$work/later"
LATER=$later LC_ALL=C perl -0777 -pe 's{(phux says which build it is here)blood\n(.*?)(\0+)}{my $n = "next\n$ENV{LATER}\n$2"; $1 . $n . "\0" x (length("blood\n$2$3") - length $n)}es' "$work/new/phux" >"$work/later/phux"
chmod 755 "$work/later/phux"
[ "$mac" -eq 0 ] || codesign --force --sign - "$work/later/phux" 2>/dev/null
channel=next
bash "$root/packaging/pack-release.sh" --id "next.$later" --target "$target" --bin-dir "$work/later" --out-dir "$SERVED" >"$work/pack.log" 2>&1 ||
  say "FAIL  pack the later phux: $(tail -2 "$work/pack.log")"
if [ "$mac" -eq 1 ]; then
  { bash "$root/packaging/make-server-app.sh" "$work/later/phux" "$work/server-later" 2.0.0 &&
    bash "$root/packaging/make-server-app.sh" --pack "$work/server-later/phux Server.app" "$SERVED" "next.$later" "$target"; } >"$work/pack.log" 2>&1 ||
    say "FAIL  pack the later server of phux: $(tail -2 "$work/pack.log")"
fi
later_app=$later
if [ "$mac" -eq 1 ] && [ "${SIGNED:-0}" = 1 ]; then
  later_app=
  say "      not shown here: that the app goes on to next too, as another name in it breaks Apple's seal"
else
  echo "next.$later" >"$work/app/$app/$build"
  [ "$mac" -eq 0 ] || codesign --force --deep --options runtime --sign - "$work/app/$app" 2>/dev/null
  bash "$here/bundle.sh" pack "$work/app/$app" "next.$later" "$target" "$SERVED" >/dev/null
fi
for file in "$SERVED"/phux*-next.*.sha256; do minisign -S -s "$kit/key" -m "$file" -x "$file.minisig" </dev/null >/dev/null; done
publish "$later" "$later_app"
check "blood's last phux starts a server" two new --json -s last -- /bin/sh
check "a command runs in it" says last runs
counted() { two snapshot --scrollback more | sed 's/ *$//' | grep -xE '[0-9]+'; }
check "a program counts in it" two new --json -s more -- /bin/sh -c 'i=0; while :; do i=$((i+1)); echo $i; sleep 0.02; done'
two="$(two_pid)"
rm -f "$work/count"
check "it has lost no number before the update" until_ok no_gap
updates to-next.txt
check "one phux update brings phux from blood to next" bash -c 'case "$("$1" --version)" in *"+next.0123456"*) ;; *) "$1" --version; exit 1 ;; esac' _ "$bin/phux"
if [ -n "$later_app" ]; then check "and the app with it" is "$later"; fi
check "its server is of next too" until_ok serves
check "it is the same server" test "$(two_pid)" = "${two:-none}"
check "what counts in it has lost no number" until_ok no_gap
check "its sessions go on" says last still
check "and so does the session of before" goes_on
check "it stays on next" grep -qx next "$bin/.phux-channel"
if grep -q '^FAIL' "$results"; then exit 1; fi
exit 0
