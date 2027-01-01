#!/bin/sh
# show.sh PICTURE NEXT [SESSION]: a creator with a document in SESSION, else `work`, and a picture in one that is not there. Both change once ~/go is there.
as_text() { base64 | tr -d '\n'; }
flavor() {
  printf '{"name":"%s","title":"%s","opens":false,"options_format":"none/1","methods":[],"outputs":[{"name":"view","delivery":"snapshot","formats":["%s"],"watch":{"verbs":["observe"]}}],"facts":{"placeable":true,"needs_binding":false,"can_be_bound_to":false,"can_run_again":false,"controllable":false,"ends_with":"itself","holds_server":false,"converses":false}}' "$1" "$2" "$3"
}
announce() { printf '{"type":"block_announce","generation":%s,"announce":{"external":"%s","flavor":"%s","name":"%s","session":"%s","acts_for":"shared"}}\n' "$generation" "$1" "$1" "$2" "$3"; }
show() { printf '{"type":"block_output","block":"%s","run":1,"generation":%s,"output":"view","item":{"snapshot":{"format":"%s","body":"%s"}}}\n' "$1" "$generation" "$2" "$(as_text)"; }

session=${3:-work}
printf '{"type":"creator_register","declaration":{"name":"acme.show","version":"1","contract":1,"flavors":[%s,%s]}}\n' \
  "$(flavor picture Picture image/png)" "$(flavor paper Document text/markdown)"
while read -r line; do
  block=$(printf '%s\n' "$line" | sed -n 's/.*"block":"\([a-z0-9]*\)"}.*/\1/p')
  case $line in
  *creator_ready*)
    generation=$(printf '%s\n' "$line" | sed -n 's/.*"generation":\([0-9]*\).*/\1/p')
    announce picture Drawing nowhere
    announce paper Plan "$session"
    printf '{"type":"list_done","generation":%s}\n' "$generation"
    ;;
  *block_announced*'"picture"'*)
    picture=$block
    show "$picture" image/png < "$1"
    ;;
  *block_announced*'"paper"'*)
    printf '# The plan\n\n- [ ] first step\n' | show "$block" text/markdown
    until [ -e "$HOME/go" ]; do sleep 0.1; done
    show "$picture" image/png < "$2"
    printf '# The plan\n\n- [x] all done\n' | show "$block" text/markdown
    ;;
  esac
done
