#!/usr/bin/env bash
# there-and-back.sh OLD NEW: two computers run OLD, and go on with NEW, and with OLD again. A program that counts, a pane
# that one types in, a chat and a command that watches the linked computer stay open all the while.
set -uo pipefail
old=$(cd "$(dirname "$1")" && pwd)/$(basename "$1") new=$(cd "$(dirname "$2")" && pwd)/$(basename "$2") red=0
for it in "$old" "$new"; do "$it" --version >/dev/null || { echo "RED   $it is no phux"; exit 2; }; done
cmp -s "$old" "$new" && { echo "RED   both are the same program"; exit 2; }
for name in $(env | sed -nE 's/^((PHUX|XDG)_[A-Z0-9_]*)=.*/\1/p'); do unset "$name"; done
work="$(mktemp -d /tmp/tb.XXXXXX)"; work="$(cd "$work" && pwd -P)"; chmod 755 "$work"
tools="$(dirname "$(command -v jq)"):/usr/bin:/bin:/usr/sbin"
on() { # COMPUTER ARGUMENT...
  local at="$work/$1"; shift
  env -i HOME="$at" PATH="$at/bin:$tools" SHELL=/bin/sh XDG_RUNTIME_DIR="$at/run" PHUX_SSH="$at/ssh" PHUX_NO_SERVICE=1 \
    PHUX_NO_AUTO_LISTEN=1 PHUX_NO_UPDATE_CHECK=1 "$at/bin/phux" "$@"
}
watching=
ends() {
  [ -z "$watching" ] || kill "$watching" 2>/dev/null
  on near server stop --yes >/dev/null 2>&1; on far server stop --yes >/dev/null 2>&1
  rm -rf "${work:?}"
}
trap ends EXIT
is() { if [ "$2" = "$3" ]; then echo "ok    $1: $2"; else echo "RED   $1: not $2 but $3"; red=1; fi; }
soon() { # WHAT COMMAND...
  local what="$1" n=0; shift
  until "$@" >/dev/null 2>&1; do n=$((n + 1)); [ "$n" -lt 100 ] || { echo "RED   $what"; red=1; return; }; sleep 0.2; done
  echo "ok    $what"
}
for at in near far; do
  mkdir -p "$work/$at/bin" "$work/$at/.config/phux"; mkdir -m 700 "$work/$at/run"
  cp "$old" "$work/$at/bin/phux"
  printf '[defaults]\nshell = "/bin/sh"\n' >"$work/$at/.config/phux/config.toml"
done
printf '\n[[satellites]]\nname = "box"\nendpoint = "ssh://box"\n' >>"$work/near/.config/phux/config.toml"
f="$work/far"
cat >"$work/near/ssh" <<S
#!/bin/sh
while [ \$# -gt 0 ] && [ "\$1" != -- ]; do shift; done
[ \$# -gt 2 ] || exit 0
shift 2
exec env -i HOME='$f' PATH='$f/bin:$tools' SHELL=/bin/sh XDG_RUNTIME_DIR='$f/run' PHUX_NO_SERVICE=1 PHUX_NO_AUTO_LISTEN=1 /bin/sh -c "\$*"
S
chmod 700 "$work/near/ssh"
cat >"$work/count" <<'C'
#!/bin/sh
echo $$ >"$HOME/counter.pid"
n=0
while :; do n=$((n + 1)); echo "n=$n"; echo "$n" >>"$HOME/counted"; sleep 0.05; done
C
chmod 755 "$work/count"
on far new --json -s work -- /bin/cat >/dev/null || exit 1
on near new --json -s counting -- "$work/count" >/dev/null || exit 1
on near new --json -s typing -- /bin/cat >/dev/null || exit 1
on near chat new plan >/dev/null || exit 1
there="box/$(on far ls --json | jq -r '[.. | .id? // empty | select(type=="string" and startswith("@"))][0] // "@1"')"
server() { on "$1" status --json | jq -r .pid; }
said() { on near chat read plan | grep -oE 'said-[a-z]+' | tr '\n' ' '; }
twice() { [ "$(on "$1" snapshot "$2" | grep -cx "$3")" -eq 2 ]; }
watched() { grep -q "$1" "$work/watched"; }
near=$(server near) far=$(server far) child=$(cat "$work/near/counter.pid") words=
works() { # WORD
  on near send-keys typing "$1" Enter; soon "the pane answers $1" twice near typing "$1"
  on near send-keys "$there" "far-$1" Enter; soon "the linked computer answers $1" twice far work "far-$1"
  on near snapshot "$there" | grep -qx "far-$1" && echo "ok    and is seen from here" || { echo "RED   not seen from here"; red=1; }
  on near chat send plan -m "said-$1" >/dev/null || red=1
  words="${words}said-$1 "; is "chat" "$words" "$(said)"
  is "servers" "$near $far" "$(server near) $(server far)"
  is "counting program" "$child" "$(cat "$work/near/counter.pid")"; kill -0 "$child" || red=1
  kill -0 "$watching" 2>/dev/null && echo "ok    who watches the linked computer is still there" || { echo "RED   the watch has ended: $(tail -3 "$work/watch.err")"; red=1; }
}
on near watch --json "$there" >"$work/watched" 2>"$work/watch.err" & watching=$!
sleep 2
echo "== $(on near --version), linked: $there"; works before
goes() { # PHUX WORD
  for at in far near; do
    cp "$1" "$work/$at/bin/phux.new" && mv -f "$work/$at/bin/phux.new" "$work/$at/bin/phux" || exit 2
    on "$at" upgrade >"$work/said" 2>&1; is "upgrade of $at ended with" 0 "$?"; cat "$work/said"
    is "version that $at runs" "$("$1" --version)" "phux $(on "$at" status --json | jq -r .server_version)"
    if [ "$(uname)" = Darwin ]; then # the file that it runs
      lsof -a -p "$(server "$at")" -d txt -Fin | grep -B1 "^n.*phux" ; ls -i "$work/$at/bin/phux"
    fi
    [ ! -e /proc/self/exe ] || { cmp -s "$1" "/proc/$(server "$at")/exe" && echo "ok    $at runs that program" || { echo "RED   $at runs another program"; red=1; }; }
  done
  echo "== $(on near --version)"; sleep 2; works "$2"
}
goes "$new" there
goes "$old" back
goes "$new" again
is "numbers missing or twice" 0 "$(awk '$1 != NR' "$work/near/counted" | wc -l | tr -d ' ')"
[ "$red" -eq 0 ] && echo "ALL OK" || echo "SOMETHING IS RED"
exit "$red"
