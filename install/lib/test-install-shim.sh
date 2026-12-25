# shellcheck shell=bash
# Sourced by test-install.sh: the website's install-desktop shim, which runs the installer with --rune.
# Its HOME is a temp dir; refuse anything else (phux-gh85y).
[[ $HOME == "$TMP"/* ]] || { echo "source this from install/test-install.sh" >&2; exit 1; }
printf '#!/bin/sh\necho "args: $*"\n' > "$SERVED/install"
out="$(PATH="$TMP/bin:/usr/bin:/bin" "$SH" "$ROOT/scripts/install-desktop.sh" --channel next)"
[[ $out == 'args: --rune --channel next' ]] || fail "shim: $out"
rm "$SERVED/install"
if PATH="$TMP/bin:/usr/bin:/bin" "$SH" "$ROOT/scripts/install-desktop.sh" 2>"$TMP/err"; then fail "shim ran without an installer"; fi
# People read it before piping it to sh: it names the product as it is now.
if grep -Eiq 'phux rune|retired' "$ROOT/scripts/install-desktop.sh"; then fail "shim names a retired product"; fi
grep -Fq 'could not download' "$TMP/err" || fail "shim failure message"
