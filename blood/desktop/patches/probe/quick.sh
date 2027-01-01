# For whole.sh: the quick terminal opens on its key from any program, and goes when something else is in front.
# How many windows of the app are on the screen now, at the level of a panel.
panels() { act panels; }
opens() { finds "panels 1" panels; result $? "$1"; }
goes() { finds "panels 0" panels; result $? "$1"; }
quick_key() { act chord 'ctrl-`'; }
# A key that is typed lands in the quick terminal's own session.
types_there() {
  act type "echo $1"
  act chord return
  finds "$1" "$phux" snapshot quick
  result $? "$2"
}
quick() {
  osascript -e 'tell application "Finder" to activate'
  sleep 1
  quick_key
  opens "the key opens the quick terminal from another program"
  sleep 1
  types_there quick-one "and it has the keyboard"
  shot quick
  quick_key
  goes "the key closes it"
  quick_key
  opens "it opens again"
  sleep 1
  open -a TextEdit
  goes "it goes when another program comes to the front"
  sleep 1
  quick_key
  opens "it opens over that one"
  sleep 1
  act tap 500 700
  goes "it goes with a click beside it"
  osascript -e 'tell application "TextEdit" to quit saving no'
  osascript -e 'tell application "System Events" to set visible of (first process whose unix id is '"$pid"') to false'
  sleep 1
  quick_key
  opens "it opens while the app is hidden"
  sleep 1
  shot quick-hidden
  quick_key
  goes "and closes"
  # The system's own way to another space: a program that fills the screen gets one of its own.
  echo note >"$home/note.txt"
  open -a TextEdit "$home/note.txt"
  sleep 3
  act chord ctrl-cmd-f
  sleep 3
  finds "fills 1" act fills
  result $? "another program fills the screen"
  quick_key
  opens "it opens over a program that fills the screen, in its space"
  sleep 1
  types_there quick-two "and has the keyboard there"
  shot quick-over-full-screen
  finds "fills 1" act fills
  result $? "the space stays the same"
  quick_key
  goes "and closes there"
  act chord ctrl-cmd-f
  sleep 3
  osascript -e 'tell application "TextEdit" to quit saving no'
  sleep 1
}
# A second desktop, made in Mission Control as a person does.
quick_space() {
  open -a "Mission Control"
  sleep 2
  osascript -e 'tell application "System Events" to tell process "Dock" to click (first button of group "Spaces Bar" of group 1 of group "Mission Control")' 2>&1
  sleep 1
  act chord escape
  sleep 1
  osascript -e 'tell application "System Events" to key code 124 using control down'
  sleep 2
  if ! finds "here 0" act here; then echo "skip  $mode: no second desktop could be made here"; shot no-space; return; fi
  quick_key
  opens "it opens on the second desktop"
  sleep 1
  types_there quick-space "and has the keyboard there"
  finds "here 0" act here
  result $? "the desktop stays the same"
  shot quick-second-desktop
  quick_key
  goes "and closes there"
  osascript -e 'tell application "System Events" to key code 123 using control down'
  sleep 2
}
# With no window open the app goes on for the key, and a click on its picture in the Dock brings the window back.
quick_alone() {
  osascript -e 'tell application "System Events" to set frontmost of (first process whose unix id is '"$pid"') to true'
  sleep 1
  for _ in 1 2 3 4; do finds_now "windows 0" && break; act chord cmd-shift-w; sleep 1; done
  finds "windows 0" windows
  result $? "no window is open"
  if kill -0 "$pid"; then result 0 "the app goes on without a window"; else result 1 "the app goes on without a window"; return; fi
  osascript -e 'tell application "Finder" to activate'
  sleep 1
  quick_key
  opens "the key works with no window open"
  sleep 1
  types_there quick-three "and it has the keyboard"
  shot quick-alone
  quick_key
  goes "and closes"
  open -a "$app"
  finds "windows 1" windows
  result $? "the app opened again shows its window"
  shot quick-window-back
}
# The icon's menu is about the window, whatever is in front, and leads back to it when none is open.
quick_icon() {
  osascript -e 'tell application "Finder" to activate'
  sleep 1
  quick_key
  opens "it opens beside the icon in the menu bar"
  sleep 1
  icon_has "the icon's menu lists the sessions and not the quick terminal's"
  shot quick-icon
  act chord escape
  sleep 1
  finds "panels 1" panels && quick_key
  goes "and closes with the icon there"
  osascript -e 'tell application "System Events" to set frontmost of (first process whose unix id is '"$pid"') to true'
  sleep 1
  for _ in 1 2 3 4; do finds_now "windows 0" && break; act chord cmd-shift-w; sleep 1; done
  finds "windows 0" windows
  result $? "no window is open beside the icon"
  icon_has "the icon's menu is the same with no window open"
  shot icon-no-window
  act chord escape
  sleep 1
  act iconmenu "Show the Window"
  finds "windows 1" windows
  result $? "the icon brings the window back"
}
icon_has() {
  act iconmenu >"$out/icon.txt"
  cat "$out/icon.txt"
  if grep -q '^ *work ' "$out/icon.txt" && ! grep -q '^ *quick ' "$out/icon.txt"; then result 0 "$1"; else result 1 "$1"; fi
}
finds_now() { windows | grep -F "$1" >/dev/null; }
# Nothing asked for a right: no window of the program that asks for them.
no_prompt() {
  act prompts >"$out/prompts-$mode-$1.txt"
  if grep -q "prompt" "$out/prompts-$mode-$1.txt"; then cat "$out/prompts-$mode-$1.txt"; result 1 "no question about rights, $1"; else result 0 "no question about rights, $1"; fi
}
