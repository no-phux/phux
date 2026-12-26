# For whole.sh: a page that a program publishes is read as any text on a Mac: found in, marked and copied.
copied() {
  finds "$1" pbpaste
  result $? "$2"
  echo "      copied: $(pbpaste | tr '\n' '|')"
}
# TEXT WHAT: it goes from the window within 8 seconds.
lacks() {
  for _ in $(seq 40); do act tree | grep -F -- "$1" >/dev/null || { result 0 "$2"; return; }; sleep 0.2; done
  result 1 "$2"
}
# The same page as a pane beside the shell.
tile() {
  # The shell came first, and the page is the next thing that this server made.
  "$phux" insert-pane @1 @2 --split vertical
  result $? "the page is put in a split"
  sleep 1.5
  act tree >"$out/tile.txt"
  act click "The first paragraph has a few words."
  sleep 0.5
  act chord cmd-f
  sleep 1
  act type "some more"
  reads "in a split: Find finds what is there once" "1 of 1"
  act chord escape
  printf none | pbcopy
  act mark "The first paragraph has a few words." "The second paragraph has some more."
  sleep 0.5
  act chord cmd-c
  copied "first paragraph has a few words" "in a split: both paragraphs are copied: the first"
  copied "second paragraph has some more" "and the second"
  act chord cmd-return
  lacks "schema_version" "it fills the window"
  act chord cmd-return
  reads "and stands in the split again" "schema_version"
  act chord cmd-w
  lacks "second paragraph" "it closes without a question"
  act chord cmd-z
  reads "and undo brings it back" "second paragraph"
  act tree | grep -iE "denied|no terminal|error" && result 1 "nothing complains"
}
document() {
  # At the lower edge, so that a question of the system in the middle of the screen covers nothing.
  act size 1000 400
  act place 40 560
  mkfifo "$home/feed"
  act type "clear; '$phux' agent doc serve --type text/markdown --name plan <'$home/feed'"
  act chord return
  (printf '%s\n' '{"text":"# The plan\n\nThe first paragraph has a few words.\n\nThe second paragraph has some more."}'; while [ ! -e "$home/stop" ]; do sleep 0.2; done) >"$home/feed" &
  reads "the page is offered" Document
  act click Document
  reads "and opens" "second paragraph"
  act chord cmd-f
  sleep 1
  act type "some more"
  reads "and finds what is there once" "1 of 1"
  act chord escape
  printf none | pbcopy
  act tree >"$out/document.txt"
  act mark "The first paragraph has a few words." "The second paragraph has some more."
  sleep 0.5
  act chord cmd-c
  copied "first paragraph has a few words" "both paragraphs are marked and copied: the first"
  copied "second paragraph has some more" "and the second"
  act chord escape
  tile
  touch "$home/stop"
}
