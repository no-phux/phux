#!/usr/bin/env bash
# Opens a Mac app that hosts a terminal and uses it as a person does: a picture of the window, typing,
# a split, a new size, the accessibility tree, and quitting. Goes on after a failure, so that one run
# says all that does not work; exits 1 if anything did not.
#
# usage: mac-proof.sh APP OUT_DIR [ARGUMENT...]   (the arguments go to the app)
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

name="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$app/Contents/Info.plist")"
binary="$app/Contents/MacOS/$name"
otool -L "$binary" >"$out/libraries.txt"
check "only the system's libraries" bash -c '! tail -n +2 "$1" | grep -vE "^[[:space:]]*(/usr/lib/|/System/)"' _ "$out/libraries.txt"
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
check "make the window smaller" "$probe" resize "$pid" 700 420
check "picture at the new size" picture 4-small
"$probe" windows "$pid" | tee "$out/windows-small.txt"
check "the window has the new size" grep -q " 700 420$" "$out/windows-small.txt"

ps -o rss=,pcpu=,time= -p "$pid" | sed 's/^/      memory in KiB, CPU, CPU time: /' | tee -a "$results"
check "still running" kill -0 "$pid"
gone() { ! kill -0 "$pid" 2>/dev/null; }
check "Cmd-Q" "$probe" key "$pid" q cmd
check "picture after Cmd-Q" screencapture -x "$out/5-quit-screen.png"
check "it quit" within 8 gone
gone || kill "$pid"
cp ~/Library/Logs/DiagnosticReports/"$name"* "$out/" 2>/dev/null && echo "FAIL  crash reports" | tee -a "$results"
rm -f "$typed"
! grep -q '^FAIL' "$results"
