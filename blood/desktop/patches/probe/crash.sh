# For whole.sh: the app that crashes starts again in the same process, and one that crashes at once again stays closed.
in_dock() { osascript -e 'tell application "System Events" to tell process "Dock" to get name of UI elements of list 1' | tr ',' '\n' | grep -c "$name"; }
reports() { find "$real_home/Library/Logs/DiagnosticReports" -maxdepth 1 -name 'phux-desk*' 2>/dev/null | wc -l | tr -d ' '; }
same() { if [ "$2" = "$3" ]; then result 0 "$1 ($3)"; else result 1 "$1: $3, not $2"; fi; }
told() { osascript -e 'tell application "System Events" to tell process "UserNotificationCenter" to get value of static texts of windows' 2>/dev/null; }
# Only the alert of this app is put away.
put_away() {
  osascript -e 'tell application "System Events" to tell process "UserNotificationCenter"
    repeat with w in windows
      if (value of static texts of w as text) contains "phux crashed" then click button 1 of w
    end repeat
  end tell' >/dev/null 2>&1
}
ended() { for _ in $(seq 40); do kill -0 "$pid" 2>/dev/null || return 0; sleep 0.2; done; return 1; }
unexpected="phux ended unexpectedly last time"
stays_closed() { if pgrep -f "^$app/Contents/MacOS/phux-desk" >/dev/null; then result 1 "$1, it stays closed"; else result 0 "$1, it stays closed"; fi; }
# After an end that somebody asked for: no socket is left, and the next start says nothing of it.
went_well() {
  sleep 3
  stays_closed "$1"
  if find "$home" -name desktop.json.sock | grep -q .; then result 1 "after $1 its socket is gone"; else result 0 "after $1 its socket is gone"; fi
  begin
  reads "after $1 it starts again" work
  if act tree | grep -F "$unexpected" >/dev/null; then result 1 "after $1 it does not say that it ended unexpectedly"; else result 0 "after $1 it does not say that it ended unexpectedly"; fi
}
# What it had before SIGNAL is there after it. The system knows it by its new number.
survives() {
  local signal=$1 had panes_had
  had="$(act windows)" panes_had="$(panes)"
  sleep 3
  kill "-$signal" "$pid"
  sleep 4
  pid="$(pgrep -nf "^$app/Contents/MacOS/phux-desk")"; result $? "after $signal it runs"
  same "after $signal it runs once" 1 "$(pgrep -f "^$app/Contents/MacOS/phux-desk" | wc -l | tr -d ' ')"
  osascript -e 'tell application "System Events" to get name of first process whose unix id is '"$pid" >/dev/null; result $? "after $signal the system knows it"
  reads "after $signal it says that it crashed" "phux crashed and was started again."
  same "after $signal it has its windows" "$had" "$(act windows)"
  same "after $signal the server has its panes" "$panes_had" "$(panes)"
  same "after $signal it is in the Dock once" 1 "$(in_dock)"
  osascript -e 'tell application "System Events" to set frontmost of (first process whose unix id is '"$pid"') to true'
  sleep 1
  act type "echo back-$signal"
  act chord return
  local pane found=1
  for _ in $(seq 25); do
    for pane in $("$phux" ls --json | jq -r '.terminals[]'); do "$phux" snapshot "$pane" 2>/dev/null | grep -E "^back-$signal" >/dev/null && found=0; done
    [ "$found" = 0 ] && break; sleep 0.2
  done
  result "$found" "after $signal keys arrive"
  find "$home" -name crashes.txt -size +0 2>/dev/null | grep -q . ; result $? "after $signal crashes.txt has it"
  shot "after-$signal"
}
crash() {
  local before; before="$(reports)"
  act chord cmd-d
  sleep 1
  act chord cmd-n
  finds "windows 2" windows; result $? "it has two windows"
  survives SEGV
  local had; had="$(panes)"
  open -a "$app" "$home/a folder"
  sleep 3
  [ "$had" != "$(panes)" ]; result $? "a folder that is opened still arrives"
  sleep 31
  survives ABRT
  kill -SEGV "$pid"
  ended; result $? "a second crash within 30 seconds ends it"
  sleep 1
  told | grep -F "phux crashed again" >/dev/null; result $? "and the system says so"
  put_away
  sleep 1
  pid=''
  told | grep -F "phux crashed" >/dev/null && result 1 "the alert is put away"
  same "it is not in the Dock any more" 0 "$(in_dock)"
  begin
  kill -KILL "$pid"
  ended; sleep 3
  stays_closed "killed"
  begin
  reads "started after a kill it says so" "$unexpected"
  asked_to_quit "asked to quit after all that"
  went_well "quit"
  kill -TERM "$pid"
  ended; result $? "TERM ends it"
  went_well "TERM"
  asked_to_quit "asked to quit at the end"
  find "$home" -name crashes.txt -exec cat {} + | cut -c1-160 | sed -n 1,30p
  echo "crash reports of the system: $(($(reports) - before))"
}
