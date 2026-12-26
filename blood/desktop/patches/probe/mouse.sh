# For whole.sh: the mouse reaches the panes, over which lies the clear view that takes what other apps drop.
panes() { "$phux" ls --json | jq -r '.terminals[]' | sort; }
# The pane that is there now and was not in the list $1.
newest() { comm -13 <(echo "$1") <(panes) | head -1; }
typed=0
# PANE WHAT: a word typed now arrives in this pane.
types_into() {
  typed=$((typed + 1))
  act type "echo into-$mode-$typed"
  act chord return
  prints "$2" "into-$mode-$typed" "$1"
}
# LEFT RIGHT WHERE: of two panes side by side, the one that is clicked gets what is typed.
clicks() {
  act press 0.35 0.5
  types_into "$1" "$3: a click takes the keyboard to the left pane"
  act press 0.9 0.9
  types_into "$2" "$3: and to the right one"
}
# X Y PANE WHAT: a drop there arrives in this pane.
drops() {
  typed=$((typed + 1))
  act drag "$1" "$2" "dropped-$mode-$typed"
  prints "$4" "dropped-$mode-$typed" "$3"
  act press "$1" "$2"
  act chord ctrl-c
}
sized() {
  act size "$1" "$2"
  sleep 1
  act frame | grep -F "$1 x $2" >/dev/null
  result $? "the window is $1 x $2"
}
# FIRST: the pane there was before the window was split.
mouse() {
  local first=$1 second third fourth before
  before="$(panes)"
  second="$(grep -vxF "$first" <<<"$before")"
  # The runner's screen has 1024 x 768.
  sized 800 560
  clicks "$first" "$second" "after a split"
  act press 0.35 0.5
  act type "clear; yes pick-$mode | head -60"
  act chord return
  sleep 1
  printf none | pbcopy
  act press 0.33 0.5 2
  act chord cmd-c
  finds "pick-$mode" pbpaste
  result $? "a double click selects a word"
  sized 1000 640
  clicks "$first" "$second" "in a larger window"
  drops 0.9 0.9 "$second" "in a larger window: a drop at the new edge"
  sized 800 560
  clicks "$first" "$second" "in a smaller window"
  sized 1000 640
  act chord cmd-n
  finds "windows 2" windows
  result $? "a second window opens"
  sleep 2
  third="$(newest "$before")"
  before="$(panes)"
  act chord cmd-d
  sleep 2
  fourth="$(newest "$before")"
  clicks "$third" "$fourth" "in a second window"
  drops 0.35 0.5 "$third" "in a second window: a drop"
  shot second-window-split
  act chord cmd-shift-w
  finds "windows 1" windows
  result $? "and closes"
}
