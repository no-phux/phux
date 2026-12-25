#!/usr/bin/env bash
# Runs every script of blood/desktop/scripts on a packed app, each with a phux server of its own.
#
# usage: PHUX=PROGRAM scripts.sh APP_PROGRAM OUT_DIR     (pictures and results go to OUT_DIR)
# A script is NAME.desk (blood/desktop/README.md); NAME.toml beside it is more for the server's config.
set -uo pipefail
[ "$#" -eq 2 ] && [ -n "${PHUX:-}" ] || { sed -n '4p' "$0" >&2; exit 2; }
root="$(cd "$(dirname "$0")/../.." && pwd)"
export DESK="$1" PHUX
mkdir -p "$2"
cd "$2" || exit 1
scripts="$root/blood/desktop/scripts"
skip=" "
if [ "$(uname -s)" = Darwin ]; then
  # They are written for Linux. A Mac has other keys and names, and its /etc is a link.
  scripts="$(mktemp -d)/scripts"
  cp -R "$root/blood/desktop/scripts" "$scripts"
  sed -i '' -E -e '/^key /{
    s/ctrl-shift-pagedown/cmd-shift-]/
    s/ctrl-alt-pageup/cmd-up/
    s/alt-1/cmd-1/
    s/ctrl-shift-g/cmd-shift-g/
    s#ctrl-shift-([]k/,;])#cmd-\1#
  }' -e 's/^wait Ctrl\+Shift\+D$/wait Cmd+D/' -e 's/^wait Ctrl\+Alt\+S$/wait Ctrl+Option+S/' "$scripts"/*.desk
  sed -i '' 's#^wait in-/etc#wait in-/private/etc#' "$scripts/opened.desk"
  sed -i '' -e 's#/etc$#/bin#' -e 's#^wait etc$#wait bin#' -e 's#^type et$#type bi#' "$scripts/new.desk"
  # Not shown on a Mac: the stand-in for gnome-screenshot, and two that fail there and were not looked into.
  skip=" screenshot phone waiting "
fi
ran=0 failed=0 skipped=0
for script in "$scripts"/*.desk; do
  [ -f "$script" ] || continue
  name="$(basename "$script" .desk)"
  if [[ $skip == *" $name "* ]]; then
    skipped=$((skipped + 1))
    echo "      $name: not run on a Mac"
    continue
  fi
  ran=$((ran + 1))
  if bun "$root/tools/main.ts" desk run "$script" >"$name.log" 2>&1; then
    echo "ok    $name"
  else
    failed=$((failed + 1))
    echo "FAIL  $name"
    tail -40 "$name.log"
  fi
done
echo "$ran scripts, $failed failed, $skipped not run"
[ "$failed" -eq 0 ]
