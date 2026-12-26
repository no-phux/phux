# For whole.sh: Quit keeps every window, one in the Dock too, and what was typed last.
by_key() { act chord cmd-q; }
# What the Dock sends, and a log out: the system goes on only when the answer is no error.
by_system() { osascript -e 'tell application "'"$app"'" to quit' 2>&1; }
# At the end of a line, in any pane. The line may have what an earlier round typed before it.
waits_in_shell() {
  local pane
  for _ in $(seq 25); do
    for pane in $("$phux" ls --json | jq -r '.terminals[]'); do
      "$phux" snapshot "$pane" 2>/dev/null | grep -E "$1 *\$" >/dev/null && return
    done
    sleep 0.2
  done
  return 1
}
# One more window, with a text of its own.
window_with() {
  act type "echo window-$1"
  act chord return
  act size "$2" "$3"
  act place "$4" "$5"
  reads "window $1 is there" "window-$1"
}
three_windows() {
  window_with one 900 600 60 60
  act chord cmd-n
  finds "windows 2" windows; result $? "a second window"
  sleep 1
  window_with two 700 500 300 200
  act chord cmd-n
  finds "windows 3" windows; result $? "a third window"
  sleep 1
  window_with three 800 450 120 220
}
# COMMAND ends it right after the last letter. The next start has all of it.
quits() {
  local how=$1 had one
  act yellow
  finds "docked 1" act docked; result $? "$how: one window is in the Dock"
  had="$(act places)"
  act type "last-$how"
  "$how"; result $? "$how: it says yes"
  ended; result $? "$how: it ends"
  waits_in_shell "last-$how"; result $? "$how: what was typed last is in the shell"
  begin
  finds "windows 3" windows; result $? "$how: three windows are back"
  same "$how: they are as large and where they were" "$had" "$(act places)"
  for one in one two three; do reads "$how: window $one shows what it did" "window-$one"; done
  echo "      $how: $(act docked) after the start"
  shot "$how"
}
