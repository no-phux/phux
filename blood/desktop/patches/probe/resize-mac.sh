# For whole.sh: what a pane with the Mac's own sh (bash 3.2) keeps when it gets other sizes. Prints the app's lines
# beside the server's, with the history, after each step.
window_size() { osascript -e 'tell application "System Events" to set size of window 1 of (first process whose unix id is '"$pid"') to {'"$1, $2"'}'; }
panes() { "$phux" ls --json | grep -oE '"@[0-9]+"' | tr -d '"' | sort -u; }
state() { # STEP
  local p
  sleep 1.5
  shot "$1"
  {
    for p in $(panes); do echo "[$p] server, with history"; "$phux" snapshot --scrollback "$p" | cat -e | grep -v '^\$$'; done
    echo "[app]"; act tree | grep -E 'sh-3|KEEP|echo|value=".*[0-9]x[0-9]'
  } >"$out/$mode-state-$1.txt" 2>&1
  echo "== $1: KEEP is $("$phux" snapshot --scrollback "$typed_in" | grep -c '^KEEP_42') times in the server's lines, $("$phux" snapshot "$typed_in" | grep -c '^KEEP_42') on its screen, $(act tree | grep -c 'value="KEEP_42"') in the app"
}
steps() {
  act chord cmd-d; state split
  act chord ctrl-cmd-f; state full
  act chord ctrl-cmd-f; state full-back
  window_size 1000 640; state larger
  window_size 700 420; state smaller
  act chord cmd-b; state no-list
  act chord cmd-b; state list
}
resizes() {
  "$phux" snapshot work | head -3
  /usr/bin/python3 "$here/pty-bytes.py" /bin/sh >"$out/bytes.txt" 2>&1
  cat "$out/bytes.txt"
  window_size 700 420
  sleep 1
  act chord cmd-d
  sleep 2
  act type 'echo TERM=$TERM; echo KEEP_$((40+2)) | tee /tmp/typed.5gpnzi'
  act chord return
  sleep 1
  typed_in=''
  for p in $(panes); do "$phux" snapshot "$p" | grep -q '^KEEP_42' && typed_in=$p; done
  echo "typed in $typed_in"
  state typed
  steps
  act chord cmd-q
  sleep 3
  n=50
  begin
  window_size 700 420
  state reopened
  steps
}
