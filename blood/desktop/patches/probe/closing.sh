# For whole.sh: after something closes, what is typed at once has to arrive in the window that is left.
windows() { act windows; }
# Types a word and finds it on the screen of a pane, whichever that is.
lands() {
  local word="after-$1" pane
  act type "echo $word"
  act chord return
  for _ in $(seq 25); do
    for pane in $("$phux" ls --json | jq -r '.terminals[]'); do
      "$phux" snapshot "$pane" 2>/dev/null | grep -E "^(echo )?$word" >/dev/null && { result 0 "typed right after $2"; return; }
    done
    sleep 0.2
  done
  result 1 "typed right after $2"
  shot "lost-$1"
}
# One more window, with a pane that nothing runs in.
another() {
  act chord cmd-n
  finds "windows 2" windows || { result 1 "a second window for $1"; return 1; }
  sleep 1
}
# The server says nothing for a moment, as a busy one does: only this one, which whole.sh started.
hold() { kill -STOP "$server"; (sleep 1; kill -CONT "$server") & }
left() { finds "windows 1" windows; result $? "one window is left after $1"; }
closings() {
  another closing && { act chord cmd-shift-w; lands window "cmd-shift-w closed the window"; left cmd-shift-w; }
  another closing && { act chord cmd-w; lands pane "cmd-w closed the only pane of the window"; }
  finds "windows 1" windows || { act chord cmd-shift-w; sleep 1; }
  another closing && { hold; act chord cmd-w; lands held "cmd-w, before the server answers"; }
  finds "windows 1" windows || { act chord cmd-shift-w; sleep 1; }
  another closing && { act red; lands red "the red button closed the window"; left "the red button"; }
  another closing && { act type exit; act chord return; sleep 0.5; lands shell "the shell of the window ended"; }
  finds "windows 1" windows || { act chord cmd-shift-w; sleep 1; }
  local one
  for one in "cmd-k finder" "cmd-, settings" "cmd-/ keys" "cmd-shift-g changes"; do
    act chord "${one%% *}"
    sleep 1
    act chord escape
    lands "${one#* }" "${one#* } closed"
  done
  # The list of questions opens only with one in it.
  act type "'$phux' ask --id last-$mode --suggest Yes . 'And now?'; cat"
  act chord return
  finds "Waiting 1" act tree
  act chord cmd-j
  finds "And now?" act tree
  act chord escape
  lands waiting "the question was put away"
  act chord ctrl-c
}
# What a pane printed while nobody saw it is there when it is shown.
unseen() {
  act type 'for i in $(seq 9); do sleep 1; seq -f "unseen-%.0f" 400; done; echo all-$((40+2))'
  act chord return cmd-t
  sleep 12
  act chord "cmd-["
  reads "a pane that printed unseen has its last line" "all-42"
  shot unseen
}
