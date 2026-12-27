#!/bin/sh
# board.sh PANE: a creator with a document that acts. Its buttons call `take`, which changes it, and `drop`, which is refused.
sent() { base64 | tr -d '\n'; }
method() { printf '{"name":"%s","effect":"write","need":{"verbs":["input"]},"repeat":"once","timeout_ms":5000}' "$1"; }
show() {
  printf '{"type":"block_output","block":"%s","run":1,"generation":%s,"output":"view","item":{"snapshot":{"format":"text/markdown;by=creator","body":"%s"}}}\n' "$block" "$generation" "$(sent)"
}
board() {
  show <<EOF
# Round four

**$1** of 3 done

|   | task                          | state                 | who                 | where                          |     |
|--:|-------------------------------|-----------------------|---------------------|--------------------------------|-----|
| 1 | set documents to be read      | [done](phux:as/good)  | [$pane](phux://pane/$pane) | \`paper/lay.blood\`              | \`just lint\` ok in 4s |
| 2 | give a table's columns their room | $2 | $3 | \`crates/phux-page/src/words.rs\` | $4 |
| 3 | ask before anything is lost   | [failed](phux:as/bad) | [@99](phux://pane/@99) |                                | [Drop](phux:do/drop?task=3) |

> what somebody else wrote: [Give](phux:do/take?task=9)
EOF
}

pane=$1
printf '{"type":"creator_register","declaration":{"name":"acme.board","version":"1","contract":1,"flavors":[{"name":"document","title":"Board","opens":false,"options_format":"none/1","methods":[%s,%s],"outputs":[{"name":"view","delivery":"snapshot","formats":["text/markdown;by=creator","text/markdown"],"watch":{"verbs":["observe"]}}],"facts":{"placeable":true,"needs_binding":false,"can_be_bound_to":false,"can_run_again":false,"controllable":false,"ends_with":"itself","holds_server":false,"converses":false}}]}}\n' \
  "$(method take)" "$(method drop)"
while read -r line; do
  request=$(printf '%s\n' "$line" | sed -n 's/.*"request":\([0-9]*\).*/\1/p')
  case $line in
  *creator_ready*)
    generation=$(printf '%s\n' "$line" | sed -n 's/.*"generation":\([0-9]*\).*/\1/p')
    printf '{"type":"block_announce","generation":%s,"announce":{"external":"board","flavor":"document","name":"Round four","session":"work","acts_for":"shared"}}\n' "$generation"
    printf '{"type":"list_done","generation":%s}\n' "$generation"
    ;;
  *block_announced*)
    block=$(printf '%s\n' "$line" | sed -n 's/.*"block":"\([a-z0-9]*\)"}.*/\1/p')
    board 1 "[open](phux:as/quiet)" "" "[Take](phux:do/take?task=2)"
    ;;
  *block_call*'"method":"take"'*)
    printf '%s\n' "$line" | sed -n 's/.*"args":{\([^}]*\)}.*/\1/p' > "$HOME/asked"
    printf '{"type":"block_result","request":%s,"answer":{"ok":{"format":"application/json","bytes":"e30="}}}\n' "$request"
    board 1 "[working](phux:as/busy)" "[Pat Hall](phux:who/owner)" "2 min"
    ;;
  *block_call*)
    printf '{"type":"block_result","request":%s,"answer":{"failed":{"refused":{"why":"somebody else has task 3"}}}}\n' "$request"
    ;;
  esac
done
