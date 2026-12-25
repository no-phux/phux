#!/usr/bin/env bash
# Opens a Mac app that hosts a terminal and uses it as a person does: a picture of the window, typing,
# a split, a new size, the accessibility tree, and quitting. Goes on after a failure, so that one run
# says all that does not work; exits 1 if anything did not.
#
# usage: mac-proof.sh APP OUT_DIR [ARGUMENT...]   (the arguments go to the app, such as the
# `--socket` of phux-server.sh)
set -uo pipefail
[ "$#" -ge 2 ] || { sed -n '6p' "$0" >&2; exit 2; }
app=$1 out=$2
shift 2
here="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$out"
results="$out/results.txt"
: >"$results"
check() {
  local name=$1 said
  shift
  if said="$("$@" 2>&1)"; then
    echo "ok    $name${said:+: $(tail -1 <<<"$said" | cut -c1-200)}"
  else
    echo "FAIL  $name: $(tail -3 <<<"$said" | tr '\n' ' ' | cut -c1-400)"
  fi | tee -a "$results"
}
within() { # SECONDS COMMAND...: until it succeeds
  local end=$((SECONDS + $1))
  shift
  until "$@"; do [ "$SECONDS" -lt "$end" ] || return 1; sleep 0.2; done
}
probe="$out/mac-probe"
check "compile the probe" xcrun swiftc -O -swift-version 5 -o "$probe" "$here/mac-probe.swift"
check "the probe may control the Mac" "$probe" trusted

echo "      macOS $(sw_vers -productVersion)" | tee -a "$results"
# Stays while the mode is wanted; without one the pictures have a pixel to a point.
"$probe" retina 600 >"$out/retina.txt" 2>&1 &
display=$!
trap 'kill "$display" 2>/dev/null' EXIT
sleep 3
sed 's/^/      display: /' "$out/retina.txt" | tee -a "$results"
name="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$app/Contents/Info.plist")"
binary="$app/Contents/MacOS/$name"
otool -L "$binary" >"$out/libraries.txt"
check "only the system's libraries" bash -c '! tail -n +2 "$1" | grep -vE "^[[:space:]]*(/usr/lib/|/System/)"' _ "$out/libraries.txt"
echo "      built for macOS $(otool -l "$binary" | awk '$1 == "minos" { print $2; exit }')" | tee -a "$results"
check "signature" codesign --verify --deep --strict "$app"

start=$(date +%s)
check "open through Launch Services" open -n --stdout "$out/app.log" --stderr "$out/app.log" "$app" --args "$@"
running() { pid="$(pgrep -nf "^$binary")" && [ -n "$pid" ]; }
pid=
within 20 running || true
[ -n "$pid" ] || { echo "FAIL  no process" | tee -a "$results"; cat "$out/app.log"; exit 1; }
shown() { "$probe" windows "$pid" >"$out/windows.txt"; }
check "a window is on the screen" within 20 shown
echo "      $(( $(date +%s) - start )) s after the start" | tee -a "$results"
picture() {
  local window
  sleep 1.5
  screencapture -x "$out/$1-screen.png"
  window="$("$probe" windows "$pid" | head -1 | cut -d' ' -f1)"
  [ -n "$window" ] && screencapture -x -o -l "$window" "$out/$1.png" && [ -s "$out/$1.png" ]
}
tree() { "$probe" tree "$pid" >"$out/$1.txt" && wc -l <"$out/$1.txt" | tr -d ' '; }
check "picture of the window" picture 1-open
check "accessibility tree" tree tree-open

typed="$(mktemp -u /tmp/typed.XXXXXX | tr '[:upper:]' '[:lower:]')"
check "type a command" "$probe" type "$pid" "echo TYPED_in_\$((40+2)) | tee $typed"
check "press Return" "$probe" key "$pid" return
check "the shell got it" within 10 grep -qx TYPED_in_42 "$typed"
check "picture after typing" picture 2-typed
check "accessibility tree after typing" tree tree-typed
check "a screen reader can read the terminal" grep -q TYPED_in_42 "$out/tree-typed.txt"

check "Cmd-D" "$probe" key "$pid" d cmd
check "picture of the split" picture 3-split
check "accessibility tree of the split" tree tree-split
# The rows of one pane follow each other in the tree. Put together, a word that a narrow pane wraps is whole.
rows() {
  awk '/AXStaticText/ { sub(/.* value="/, ""); sub(/" focused="[01]"$/, ""); printf "%s", $0; next } { print "" } END { print "" }' \
    "$out/$1.txt" | grep -o TYPED_in_42 | wc -l | tr -d ' '
}
check "the split keeps the lines of both panes: $(rows tree-typed), then $(rows tree-split)" [ "$(rows tree-typed)" = "$(rows tree-split)" ]
# Where the terminal says its cursor is, for comparison with the one in the pictures.
size="$(mktemp -u /tmp/size.XXXXXX | tr '[:upper:]' '[:lower:]')"
"$probe" type "$pid" "stty size > $size" && "$probe" key "$pid" return
check "picture after a command in the new pane" picture 3a-split-command
"$probe" type "$pid" abc
check "picture after typing in the new pane" picture 3b-split-typed
"$probe" key "$pid" u ctrl
sed 's/^/      the new pane has rows and columns: /' "$size" | tee -a "$results"
rm -f "$size"
check "make the window smaller" "$probe" resize "$pid" 700 420
check "picture at the new size" picture 4-small
"$probe" windows "$pid" | tee "$out/windows-small.txt"
check "the window has the new size" grep -q " 700 420$" "$out/windows-small.txt"

# The top of the window. AppKit and the app both know of a double-click there, and two zooms are none.
bounds() { "$probe" windows "$pid" | head -1 | cut -d' ' -f2-; }
moved() { # COMMAND...: the window is elsewhere or has another size afterwards, for good
  local before
  before="$(bounds)"
  "$@" || return 1
  sleep 2
  echo "$before, then $(bounds)"
  [ "$(bounds)" != "$before" ]
}
check "nothing under the window's buttons" "$probe" clear "$pid"
check "drag the window by the top of the list" moved "$probe" drag "$pid" 150 12 60 40
check "zoom it with a double-click there" moved "$probe" double "$pid" 150 12
check "picture of the zoomed window" picture 5-zoomed
check "and back with another" moved "$probe" double "$pid" 150 12
check "hide the list" "$probe" key "$pid" b cmd
check "picture without the list" picture 6-no-list
check "nothing under the buttons without the list" "$probe" clear "$pid"
check "show the list" "$probe" key "$pid" b cmd
check "full screen" "$probe" fullscreen "$pid" on
sleep 2
check "picture in full screen" picture 7-full
check "nothing under the buttons in full screen" "$probe" clear "$pid"
check "out of full screen" "$probe" fullscreen "$pid" off
sleep 2
check "nothing under the buttons after it" "$probe" clear "$pid"

ps -o rss=,pcpu=,time= -p "$pid" | sed 's/^/      memory in KiB, CPU, CPU time: /' | tee -a "$results"
check "still running" kill -0 "$pid"
gone() { ! kill -0 "$pid" 2>/dev/null; }
check "Cmd-Q" "$probe" key "$pid" q cmd
# The app may ask first, as shells are running.
if ! within 3 gone; then
  check "picture after Cmd-Q" picture 8-quit
  check "accessibility tree after Cmd-Q" tree tree-quit
  "$probe" press "$pid" Quit || "$probe" key "$pid" return
fi
check "it quit" within 8 gone
gone || kill "$pid"
cp ~/Library/Logs/DiagnosticReports/"$name"* "$out/" 2>/dev/null && echo "FAIL  crash reports" | tee -a "$results"
rm -f "$typed"
! grep -q '^FAIL' "$results"
