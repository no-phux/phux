# For whole.sh: a page that a program publishes is read as any text on a Mac: found in, marked and copied.
copied() {
  finds "$1" pbpaste
  result $? "$2"
  echo "      copied: $(pbpaste | tr '\n' '|')"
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
  touch "$home/stop"
}
