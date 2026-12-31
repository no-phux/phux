#!/usr/bin/env bash
# hdiutil, one at a time and with an end.
#
# usage: hdiutil.sh ARGUMENTS OF HDIUTIL...
#
# To fill an image, hdiutil opens it as a disk, and macOS now and then wants the leave of a person
# for that. While nobody answers, or an older question is still open on the screen, its helper
# newfs_hfs waits in open() for ever. So hdiutil and all its helpers are ended after
# HDIUTIL_LIMIT seconds, and also when this script is stopped or its caller is gone.
# Its turn may take three times as long to come: one that hangs before it ends in that time.
set -uo pipefail
[ "$#" -gt 0 ] || { sed -n '4p' "$0" >&2; exit 2; }
limit="${HDIUTIL_LIMIT:-600}"
all=""
began=""

tree() {
  local child
  echo "$1"
  for child in $(pgrep -P "$1"); do tree "$child"; done
}
stop() {
  [[ -n "$all" ]] || return 0
  # shellcheck disable=SC2086 # one word for each process
  { kill $all; sleep 1; kill -9 $all; } 2>/dev/null
}
trap stop EXIT
trap 'exit 143' HUP INT TERM

lockf -k "${TMPDIR:-/tmp}/phux-hdiutil.lock" hdiutil "$@" &
pid=$!
while kill -0 "$pid" 2>/dev/null; do
  # Kept, for a helper has a process group of its own, and no parent once hdiutil is gone.
  # A signal to all of them at once can cut a list short: such a one does not count.
  now="$(tree "$pid")" && all="$now"
  if ! kill -0 "$PPID" 2>/dev/null; then
    echo "hdiutil $1 is ended: its caller is gone" >&2
    exit 143
  fi
  [[ -n "$began" || "$all" != *$'\n'* ]] || began="$SECONDS"
  if [[ "$SECONDS" -ge $((${began:-limit * 2} + limit)) ]]; then
    last="$(ps -o comm= -p "${all##*$'\n'}")"
    echo "hdiutil $1 did not finish in $((SECONDS - ${began:-0}))s and is ended with its helpers. It waited for ${last##*/}." >&2
    case "${last##*/}" in
      lockf) echo "Another hdiutil.sh is still at work on this Mac." >&2 ;;
      newfs_hfs | mount_hfs)
        echo "macOS probably waits for a person to allow it. Answer every open permission dialog on" >&2
        echo "the screen of this Mac, also an old one about something else, then try again." >&2
        ;;
    esac
    exit 124
  fi
  sleep 0.2
done
wait "$pid"
status=$?
# What attached an image goes on after a success.
[[ "$status" -ne 0 ]] || all=""
exit "$status"
