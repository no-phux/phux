#!/usr/bin/env bash
# Endless output in a pane on a Mac: what it costs, how often it is drawn, and whether keys stay quick.
# usage: flood.sh OUT_DIR PHUX OURS OTHER   (OUT_DIR/mac is mac.swift, built)
set -uo pipefail
out=$1 phux=$2 ours=$3 other=$4
here="$(cd "$(dirname "$0")" && pwd)"
cp "$here/flood.swift" "$out/main.swift"
xcrun swiftc -O -swift-version 5 -o "$out/flood" "$out/main.swift" || exit 1
loop='i=0; while :; do i=$((i+1)); echo line $i; done'
"$out/flood" screen 1600 1000
home='' server='' pid=''
trap 'kill $server $pid; rm -rf "$home"' EXIT
eye() { "$out/flood" "$@"; }
act() { "$out/mac" "$1" "$pid" "${@:2}"; }
says() { echo "$app: $1: $2"; }
begin() {
  app=$1
  home="$(mktemp -d /tmp/flood.XXXX)"
  mkdir -p "$home/.config/phux"
  printf '[defaults]\nshell = "/bin/bash"\n' >"$home/.config/phux/config.toml"
  export HOME="$home" PHUX_SOCKET="$home/s" PHUX_BIN="$phux" SHELL=/bin/bash PS1='$ ' BASH_SILENCE_DEPRECATION_WARNING=1
  "$phux" server --session work --socket "$PHUX_SOCKET" >"$out/$app-server.log" 2>&1 &
  server=$!
  for _ in $(seq 50); do [ -S "$PHUX_SOCKET" ] && break; sleep 0.2; done
  BLOOD_UI_METAL_TRACE=60 "$2" >"$out/$app.log" 2>&1 &
  pid=$!
  sleep 4
  osascript -e 'tell application "System Events"
    set p to first process whose unix id is '"$pid"'
    set frontmost of p to true
    set position of window 1 of p to {20, 40}
    set size of window 1 of p to {1500, 900}
    get {position, size} of window 1 of p
  end tell'
  sleep 1
}
leave() {
  kill "$pid"
  wait "$pid"
  kill "$server"
  wait "$server"
  rm -rf "$home"
  server='' pid=''
}
# Lines that say how the last 60 pictures went.
drawn() { grep -c 'ui metal trace' "$out/$app.log"; }
costs() { says "$1, app and server" "$(eye use 5 "$pid" "$server")"; }

# The last line of what a program printed must be in the window soon after it, with nothing else to wake the app:
# the cursor does not blink, and only the screen is looked at. Every second time more is printed than can be sent.
last_lines() {
  local good=0 i name code heavy seen
  "$phux" send-keys work:0.0 "printf '\\e[2 q'" Enter
  for i in $(seq 30); do
    case $((i % 3)) in 0) name=red code='255;0;0' ;; 1) name=green code='0;255;0' ;; *) name=blue code='0;0;255' ;; esac
    heavy=$((i % 2 * 300))
    awk -v heavy="$heavy" -v code="$code" 'BEGIN {
      for (j = 0; j < heavy; j++) e = e "\033[m"
      for (n = 1; n <= 5000; n++) print "line " n " " e "of many"
      printf "\033[48;2;%sm%60s\033[m", code, ""
    }' >"$home/last"
    rm -f "$home/over"
    "$phux" send-keys work:0.0 "clear; cat $home/last; touch $home/over; sleep 2.5" Enter
    for _ in $(seq 100); do [ -e "$home/over" ] && break; sleep 0.1; done
    sleep 1
    screencapture -x "$out/last-line.png"
    seen="$(eye colour "$out/last-line.png" 260 700 500 240)"
    if [ "$seen" = "$name" ]; then good=$((good + 1)); else
      echo "FAIL  $app: time $i, the last line is $name and the window shows $seen"
      cp "$out/last-line.png" "$out/last-line-$i.png"
      failed=1
    fi
    sleep 2
  done
  says "the last line is there after output ended" "$good of 30"
}

failed=0
for one in "ours $ours" "other $other"; do
  begin "${one%% *}" "${one#* }"
  costs "a pane that does nothing"
  # A cursor that blinks is a change too.
  act type "printf '\\e[2 q'; clear"
  act chord return
  sleep 1
  says "keys while nothing prints" "$(eye keys 20 260 70 600 400)"
  act chord ctrl-c
  [ "$app" = other ] || last_lines
  "$phux" send-keys work:0.0 "$loop" Enter
  sleep 2
  before=$(drawn)
  costs "one pane that prints"
  [ "$app" = other ] || says "pictures the app drew in those 5 s, about" "$((($(drawn) - before) * 60))"
  says "seen" "$(eye frames 3 260 300 300 300)"
  screencapture -x "$out/$app-flood.png"
  act chord cmd-d
  sleep 1
  # The new pane is the right one and has the keyboard. Its cursor must not blink, as that is a change too.
  act type "printf '\\e[2 q'; clear"
  act chord return
  sleep 1
  says "keys in the pane beside it" "$(eye keys 20 900 80 600 400)"
  screencapture -x "$out/$app-beside.png"
  if [ "$app" = other ]; then leave; continue; fi
  act chord cmd-n
  sleep 3
  costs "two windows on it"
  screencapture -x "$out/$app-two.png"
  act chord cmd-shift-w
  sleep 1
  act chord cmd-t
  sleep 2
  costs "it is not in view"
  screencapture -x "$out/$app-hidden.png"
  act chord cmd-shift-]
  sleep 2
  act wheel 400 500 40
  sleep 1
  says "scrolled up, seen" "$(eye frames 3 300 100 300 400)"
  costs "scrolled up"
  screencapture -x "$out/$app-scrolled.png"
  act tap 400 500
  sleep 1
  act wheel 400 500 -4000
  sleep 1
  says "keys in it" "$(eye stop 300 100 300 400)"
  screencapture -x "$out/$app-stopped.png"
  "$phux" send-keys work:0.0 "$loop" Enter
  sleep 60
  costs "after another minute"
  leave
done
exit "$failed"
