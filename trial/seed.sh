#!/bin/bash
# The day's work on `main`: 8 sessions, 60 panes. Runs inside that home (d.sh sh main).
set -e
git config --global user.name ann; git config --global user.email ann@example.com; git config --global init.defaultBranch main
n=0; pane() { n=$((n+1)); }
for s in api web infra shop docs phone notes review; do
  d=$HOME/work/$s; mkdir -p $d/src $d/test; cd $d
  [ -d .git ] || { git init -q; for f in a b c; do for i in $(seq 1 60); do echo "function ${f}_$i() { return $i }"; done > src/$f.ts; done; git add .; git commit -qm first; }
  id=$(phux new --json -s $s -c $d | grep -o '"terminal_id":[^,}]*\|"id":"@[0-9]*"' | grep -o '@\?[0-9]\+' | head -1); [ "${id#@}" = "$id" ] && id=@$id; pane
  phux spawn --target $id --split v -c $d >/dev/null; pane
  # Two tabs of two, and more of one.
  for t in 1 2; do i=$(phux spawn --session $s -c $d/src); pane; case $s$t in
    api1) phux spawn --target $i --split h -c $d -- build api 5 >/dev/null;;
    infra1) phux spawn --target $i --split h -c $d -- build infra 1 >/dev/null;;
    *) phux spawn --target $i --split h -c $d/test >/dev/null;; esac; pane; done
  case $s in
    api) phux spawn --session $s -c $d -- claude "Fix the login" 25 "Run the migration on the staging database?" "Yes" "Yes, and do not ask again" "No"; pane;;
    web) phux spawn --session $s -c $d -- claude "Dark mode" 25 "Which colour for links?" "Blue" "As the text, underlined"; pane;;
    infra) phux spawn --session $s -c $d -- claude "Rotate the keys" 25 "Delete the 3 old keys?" "Yes" "No"; pane;;
    shop) phux spawn --session $s -c $d -- claude "Cart totals" 9 ""; pane;;
    docs) phux spawn --session $s -c $d -- claude "Write the guide" 9 ""; pane;;
    phone) phux spawn --session $s -c $d -- claude "Push tokens" 9 ""; pane;;
    notes) phux spawn --session $s -c $d -- vim README.md; pane;;
    review) phux spawn --session $s -c $d -- top; pane;;
  esac >/dev/null
done
while [ $n -lt 60 ]; do phux spawn --session review -c $HOME/work/review >/dev/null; pane; done
phux ls
# Twenty panes in one tab, one of which prints without end.
d=$HOME/work/wall; mkdir -p "$d"; cd "$d"
ids=("$(phux new --json -s wall -c "$d" | grep -o '"terminal_id":[^,}]*\|"id":"@[0-9]*"' | grep -o '[0-9]\+' | head -1)")
split() { ids+=("$(phux spawn --target "@$1" --split "$2" -c "$d" | grep -o '[0-9]\+' | head -1)"); }
split "${ids[0]}" v; split "${ids[0]}" v; split "${ids[1]}" v
for i in 0 1 2 3; do split "${ids[$i]}" h; split "${ids[$i]}" h; split "${ids[$((${#ids[@]} - 1))]}" h; split "${ids[$i]}" h; done
echo "wall: ${ids[*]}"; echo "${ids[0]}" > "$HOME/wall"
