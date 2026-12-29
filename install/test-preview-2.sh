#!/usr/bin/env bash
# scripts/preview-2.sh, which https://phux.sh/preview-2 serves: before phux 2.0
# is out it says so, asks the network for nothing, writes nothing and exits 1.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
sh "$ROOT/install/generate.sh" --check
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
SH="$(command -v dash || echo /bin/sh)"
SCRIPT="$ROOT/scripts/preview-2.sh"
export HOME="$TMP/home" TMPDIR="$TMP/tmp" CALLS="$TMP/calls"
mkdir -p "$HOME" "$TMPDIR" "$TMP/bin"
: > "$CALLS"
# Any tool that could fetch, unpack or write is recorded instead of run.
# shellcheck disable=SC2016 # the stub expands these when it runs
for tool in curl wget tar mktemp mkdir cp mv rm phux; do
  printf '#!/bin/sh\necho "%s $*" >> "$CALLS"\n' "$tool" > "$TMP/bin/$tool"
done
chmod 755 "$TMP/bin/"*

fail() { echo "FAIL: $*" >&2; exit 1; }
# As the card runs it: piped to sh, any flags after `-s --`.
piped() { PATH="$TMP/bin" "$SH" -s -- "$@" >"$TMP/out" 2>"$TMP/err"; }

for args in "" "--json" "--from /tmp/copy"; do
  code=0
  # shellcheck disable=SC2086 # each word is one argument
  piped $args < "$SCRIPT" || code=$?
  [ "$code" -eq 1 ] || fail "'$args' exited $code, not 1"
  [ ! -s "$TMP/out" ] || fail "'$args' wrote to stdout: $(cat "$TMP/out")"
  grep -Fxq 'phux: phux 2.0 is not out yet. Nothing was downloaded or changed.' "$TMP/err" \
    || fail "'$args' said: $(cat "$TMP/err")"
done

# A download that is cut off runs nothing: no prefix short of the last line's
# call gets as far as saying anything.
text="$(cat "$SCRIPT")"
call='main "$@"'
[ "${text##*$'\n'}" = "$call" ] || fail "the last line must be only: $call"
body=$((${#text} - ${#call}))
for ((length = 0; length < body + 4; length++)); do
  printf '%s' "${text:0:length}" | piped 2>/dev/null || true
  # At the start of a line: bash as sh quotes the source line in a syntax error.
  ! grep -q '^phux: phux 2\.0 is not out yet\.' "$TMP/err" || fail "the first $length characters already ran"
done

[ ! -s "$CALLS" ] || fail "it ran: $(cat "$CALLS")"
[ -z "$(find "$HOME" "$TMPDIR" -mindepth 1)" ] || fail "it wrote a file"
echo "preview-2 checks passed"
