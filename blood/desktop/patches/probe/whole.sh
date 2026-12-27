#!/usr/bin/env bash
# Uses the whole app on a Mac as a person does, against a server and a home of its own, in the dark and in the
# light, with a picture of each step. usage: whole.sh DESK PHUX OUT_DIR
set -uo pipefail
desk=$1 phux=$2 out=$3
here="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$out"
# Not the name of the app itself, which a person may have open.
name="Phux Proof"
app="$out/$name.app"
mkdir -p "$app/Contents/MacOS"
cp "$desk" "$app/Contents/MacOS/phux-desk"
cat >"$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>sh.phux.desk-proof</string>
<key>CFBundleName</key><string>Phux Proof</string>
<key>CFBundleExecutable</key><string>phux-desk</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.0.1</string>
<key>NSHighResolutionCapable</key><true/>
<key>CFBundleDocumentTypes</key><array><dict><key>CFBundleTypeName</key><string>Folder</string>
<key>CFBundleTypeRole</key><string>Viewer</string><key>LSHandlerRank</key><string>Alternate</string>
<key>LSItemContentTypes</key><array><string>public.folder</string></array></dict></array>
</dict></plist>
PLIST
codesign --force --sign - "$app"
xcrun swiftc -swift-version 5 -o "$out/mac" "$here/mac.swift" || exit 1
real_home=$HOME home='' server='' pid='' failed=0 mode='' n=0
trap 'kill $server $pid; rm -rf "$home"' EXIT
# A server and a home that nobody used. A short path: the name of a socket has little room.
settle_in() {
  home="$(mktemp -d /tmp/whole.XXXX)"
  mkdir -p "$home/.config/phux" "$home/a folder"
  printf '[defaults]\nshell = "/bin/bash"\n' >"$home/.config/phux/config.toml"
  printf 'quick-key = "ctrl-`"\n' >"$home/.config/phux/desktop.toml"
  export HOME="$home" PHUX_SOCKET="$home/s" SHELL=/bin/bash PS1='$ ' BASH_SILENCE_DEPRECATION_WARNING=1
  unset XDG_CONFIG_HOME XDG_STATE_HOME
  "$phux" server --session work --socket "$PHUX_SOCKET" >"$out/server-$mode.log" 2>&1 &
  server=$!
  for _ in $(seq 50); do [ -S "$PHUX_SOCKET" ] && break; sleep 0.2; done
}
leave() {
  kill "$server"
  wait "$server"
  rm -rf "$home"
  server='' pid=''
}
# NO_SHOTS=1 for a computer where taking a picture makes the system ask somebody for the right to.
shot() { [ -n "${NO_SHOTS:-}" ] && return; n=$((n + 1)); screencapture -x "$out/$mode-$(printf %02d "$n")-$1.png"; }
act() { "$out/mac" "$1" "$pid" "${@:2}" 2>&1; }
result() { if [ "$1" = 0 ]; then echo "ok    $mode: $2"; else echo "FAIL  $mode: $2"; failed=1; fi; }
# TEXT within 8 seconds: in what a screen reader gets, on the pane's screen, or in what COMMAND prints.
finds() { for _ in $(seq 40); do "${@:2}" 2>&1 | grep -F -- "$1" >/dev/null && return; sleep 0.2; done; return 1; }
reads() { finds "$2" act tree; result $? "$1"; }
prints() { finds "$2" "$phux" snapshot "${3:-work}"; result $? "$1"; }
# The system's own look, which the app follows as nobody chose another.
system_is() { osascript -e 'tell application "System Events" to tell appearance preferences to set dark mode to '"$([ "$1" = dark ] && echo true || echo false)"; }
looks() {
  for _ in $(seq 20); do screencapture -x "$out/now.png"; act shade "$out/now.png" | grep "shade $1" >/dev/null && { result 0 "$2"; return; }; sleep 0.2; done
  result 1 "$2: $(act shade "$out/now.png")"
}
. "$here/closing.sh"
. "$here/mouse.sh"
. "$here/document.sh"
. "$here/quick.sh"
. "$here/keys-mac.sh"
. "$here/crash.sh"
. "$here/quit.sh"
begin() {
  open --stdout "$out/$mode.log" --stderr "$out/$mode.log" --env HOME="$HOME" --env PHUX_SOCKET="$PHUX_SOCKET" --env PHUX_BIN="$phux" -a "$app"
  for _ in $(seq 50); do pid="$(pgrep -nf "^$app/Contents/MacOS/phux-desk")" && break; sleep 0.2; done
  [ -n "$pid" ] || { echo "FAIL  $mode: the app did not start"; cat "$out/$mode.log"; exit 1; }
  sleep 2
  osascript -e 'tell application "System Events" to set frontmost of (first process whose unix id is '"$pid"') to true'
}

# As a log out asks it: the system goes on only when the answer is no error, and the app then ends.
asked_to_quit() {
  local said
  said="$(osascript -e 'tell application "'"$app"'" to quit' 2>&1)"
  result $? "$1: it says yes $said"
  for _ in $(seq 25); do kill -0 "$pid" 2>/dev/null || break; sleep 0.2; done
  if kill -0 "$pid" 2>/dev/null; then result 1 "$1: it ends"; else result 0 "$1: it ends"; fi
}

no_window_quits() {
  for _ in 1 2 3 4; do finds_now "windows 0" && break; act chord cmd-shift-w; sleep 1; done
  finds "windows 0" windows
  result $? "it stays without a window"
  asked_to_quit "asked to quit without a window"
}

if [ "${ONLY:-}" = quit ]; then
  mode=quit
  settle_in
  begin
  reads "the window shows the session" work
  three_windows
  quits by_key
  quits by_system
  no_window_quits
  tail -n 20 "$out/$mode.log"
  exit "$failed"
fi

if [ "${ONLY:-}" = keys ]; then
  mode=keys
  settle_in
  begin
  reads "the window shows the session" work
  keys
  shot keys
  act chord cmd-q
  tail -n 20 "$out/$mode.log"
  exit "$failed"
fi

if [ "${ONLY:-}" = crash ]; then
  mode=crash
  settle_in
  begin
  reads "the window shows the session" work
  crash
  tail -n 20 "$out/$mode.log"
  exit "$failed"
fi

if [ "${ONLY:-}" = mouse ]; then
  mode=mouse
  settle_in
  begin
  reads "the window shows the session" work
  first="$(panes)"
  act chord cmd-d
  sleep 1
  mouse "$first"
  act chord cmd-q
  tail -n 20 "$out/$mode.log"
  exit "$failed"
fi

if [ "${ONLY:-}" = document ]; then
  mode=document
  settle_in
  begin
  reads "the window shows the session" work
  document
  act chord cmd-q
  tail -n 20 "$out/$mode.log"
  exit "$failed"
fi

# What is typed right after something closes, ten times over.
if [ "${ONLY:-}" = closing ]; then
  mode=closing
  settle_in
  begin
  reads "the window shows the session" work
  for round in $(seq 10); do mode="closing-$round"; closings; done
  act chord cmd-q
  tail -n 20 "$out/closing.log"
  exit "$failed"
fi

if [ "${ONLY:-}" = quick ]; then
  mode=quick
  settle_in
  begin
  reads "the window shows the session" work
  export PROBE_ANYWHERE=1
  quick
  quick_space
  quick_alone
  no_prompt after
  unset PROBE_ANYWHERE
  act chord cmd-q
  for _ in $(seq 25); do kill -0 "$pid" 2>/dev/null || break; sleep 0.2; done
  if kill -0 "$pid" 2>/dev/null; then result 1 "it quits"; else result 0 "it quits"; fi
  tail -n 20 "$out/$mode.log"
  exit "$failed"
fi

for mode in dark light; do
  n=0
  system_is "$mode"
  settle_in
  begin
  looks "$mode" "it starts as the system looks"
  reads "the window shows the session" work
  shot start
  act type "echo hello-$mode"
  act chord return
  prints "what is typed runs" "hello-$mode"
  first="$(panes)"
  act chord cmd-d
  sleep 1
  act type "ls -la / | head -20"
  act chord return
  sleep 1
  shot split
  second="$(newest "$first")"
  mouse "$first"
  act press 0.9 0.9
  act chord cmd-k
  sleep 1
  act type set
  reads "the finder finds" Settings
  shot finder
  act chord escape cmd-,
  reads "the settings open" "Motion smoothing"
  act click Terminal
  reads "terminal typography opens" "Text size"
  act click Cursor
  reads "the cursor preview opens" "Move the preview cursor"
  reads "cursor motion is configurable" "Cursor motion"
  act click Input
  reads "terminal input opens" "Copy on select"
  reads "holding a letter is configurable" "Hold a letter"
  act click Appearance
  reads "appearance settings open" "Motion smoothing"
  sleep 1
  shot settings
  act click Theme
  reads "the themes open" "Dracula"
  shot themes
  act chord escape
  sleep 1
  act tree | grep -F "Motion smoothing" >/dev/null || act chord cmd-,
  reads "the settings return" "Motion smoothing"
  act click General
  reads "daily checks open with General" "Automatic update checks"
  reads "the update channel is beside daily checks" "Update channel"
  act tree | grep -E 'Check now|View update' >/dev/null
  result $? "manual updates are available"
  act chord down down down down down down
  reads "the menu bar setting is visible" "Menu bar icon"
  act click "Menu bar icon"
  sleep 1
  act iconmenu "Show the Window"
  shot menu-bar-icon
  act chord escape
  sleep 1
  other=$([ "$mode" = dark ] && echo light || echo dark)
  system_is "$other"
  looks "$other" "the system changes, and the app with it"
  shot "system-$other"
  system_is "$mode"
  looks "$mode" "and back"
  # From inside the pane: a question from outside, of a shell at its prompt, is none.
  act type "clear; answer=\$('$phux' ask --wait --id q-$mode --suggest Yes --suggest No . 'Ship it to the $mode side?') && echo heard-\$answer"
  act chord return
  reads "a question is counted" "Waiting 1"
  shot question
  act chord cmd-j
  reads "and opens" "Ship it to the $mode side?"
  sleep 1
  shot waiting
  act click Yes
  prints "the answer arrives" "heard-Yes" "$second"
  act tree >"$out/tree-$mode.txt"
  act menus >"$out/menus-$mode.txt"
  act picture "$out/$mode-01-start.png"
  act chord cmd-v
  sleep 2
  # Its name goes over two rows.
  finds "phux-upload-" bash -c '"$1" snapshot "$2" | tr -d "\n"' - "$phux" "$second"
  result $? "a picture is pasted as a file"
  shot picture
  act chord ctrl-c 2>/dev/null
  act type 'read -s -p "Password: " x; echo; echo got-${#x}'
  act chord return
  sleep 2
  finds "secure true" act secure
  result $? "no other app reads a password"
  shot password
  act type secret
  act chord return
  finds "got-6" "$phux" snapshot "$second"
  result $? "the password arrives"
  finds "secure false" act secure
  result $? "and the keyboard is free again"
  act drag 0.32 0.31 "$home/a folder"
  prints "a dropped folder is its path, quoted" "a folder'" "$first"
  act drag 0.32 0.31 "dropped-$mode"
  prints "dropped text is typed" "dropped-$mode" "$first"
  open -a "$app" "$home/a folder"
  sleep 2
  shot folder
  act chord cmd-n
  sleep 2
  shot second-window
  act chord cmd-shift-w
  sleep 1
  if kill -0 "$pid" 2>/dev/null; then result 0 "one window closed leaves the other"; else result 1 "one window closed leaves the other"; fi
  [ "$mode" = dark ] && keys
  closings
  unseen
  [ "$mode" = dark ] && { export PROBE_ANYWHERE=1; quick; quick_alone; quick_icon; no_prompt after; unset PROBE_ANYWHERE; }
  shot closed
  osascript -e 'tell application "Finder" to activate'
  act dockmenu "$name" "New Window"
  sleep 2
  shot dock-menu
  act chord cmd-q
  for _ in $(seq 25); do kill -0 "$pid" 2>/dev/null || break; sleep 0.2; done
  if kill -0 "$pid" 2>/dev/null; then result 1 "it quits"; else result 0 "it quits"; fi
  begin
  sleep 1
  shot opened-again
  prints "the panes went on" "dropped-$mode" "$first"
  if [ "$mode" = dark ]; then asked_to_quit "asked to quit"; else no_window_quits; fi
  leave
  echo "--- the app said"; tail -n 20 "$out/$mode.log"
done
exit "$failed"
