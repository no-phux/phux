#!/usr/bin/env bash
# The update that people do, with the releases that are public: real-update.sh OLD NEW INSTALLER
# A program that counts, a pane that one types in and a chat stay open while `phux update` goes from OLD to NEW, or the
# install script of the net with `script` after the three.
set -uo pipefail
way=${4:-update} old=$1 new=$2 installer=$(cd "$(dirname "$3")" && pwd)/$(basename "$3")
work="$(mktemp -d /tmp/ru.XXXXXX)"; work="$(cd "$work" && pwd -P)"
for name in $(env | sed -nE 's/^((PHUX|XDG)_[A-Z0-9_]*)=.*/\1/p'); do unset "$name"; done
export HOME="$work/home" XDG_RUNTIME_DIR="$work/run" SHELL=/bin/sh PHUX_NO_SERVICE=1 PHUX_NO_AUTO_LISTEN=1
mkdir -p "$HOME/.config/phux"; mkdir -m 700 "$XDG_RUNTIME_DIR"
printf '[defaults]\nshell = "/bin/sh"\n' >"$HOME/.config/phux/config.toml"
bin="$HOME/.local/bin"; red=0
phux() { "$bin/phux" "$@"; }
trap 'phux server stop --yes >/dev/null 2>&1; rm -rf "${work:?}"' EXIT
is() { if [ "$2" = "$3" ]; then echo "ok    $1: $2"; else echo "RED   $1: $2, and after it $3"; red=1; fi; }
sh "$installer" --version "$old" --no-repo --no-modify-path --install-dir "$bin" || exit 1
[ "$(phux --version)" = "phux $old" ] || { echo "RED   this is $(phux --version)"; exit 1; }
cat >"$work/count" <<'C'
#!/bin/sh
echo $$ >~/counter.pid
n=0
while :; do n=$((n + 1)); echo "n=$n"; echo "$n $(date +%s)" >>~/counted; sleep 0.05; done
C
chmod 755 "$work/count"
phux new --json -s counting -- "$work/count" >/dev/null || exit 1
phux new --json -s typing -- /bin/cat >/dev/null || exit 1
phux send-keys typing before-the-update Enter
phux chat new plan >/dev/null || exit 1
phux chat send plan -m said-before >/dev/null || exit 1
sleep 3
pid() { phux status --json | jq -r .pid; }
server=$(pid) child=$(cat "$HOME/counter.pid") names="$(phux ls --json | jq -c '[.. | .name? // empty] | sort')"
at=$(tail -1 "$HOME/counted" | cut -d' ' -f1)
echo "--    server $server, the counter is at $at; now the update"
if [ "$way" = script ]; then
  curl -fsSL https://phux.sh/install -o "$work/net.sh" && sh "$work/net.sh" --no-repo --no-modify-path --no-service; echo "--    the script ended with $?"
else phux update; echo "--    phux update ended with $?"; fi
is "version on disk" "phux $new" "$(phux --version)"
sleep 3
is "server process" "$server" "$(pid)"
is "version of the server" "$new" "$(phux status --json | jq -r '.version // .server_version // .server.version')"
is "counting program" "$child" "$(cat "$HOME/counter.pid")"
kill -0 "$child" 2>/dev/null || { echo "RED   the counting program is gone"; red=1; }
is "sessions" "$names" "$(phux ls --json | jq -c '[.. | .name? // empty] | sort')"
now=$(tail -1 "$HOME/counted" | cut -d' ' -f1)
[ "$now" -gt "$at" ] && echo "ok    it went on counting, from $at to $now" || { echo "RED   it stands at $now"; red=1; }
is "numbers missing or twice in its file" 0 "$(awk '$1 != NR' "$HOME/counted" | wc -l | tr -d ' ')"
echo "--    longest time between two numbers: $(awk 'NR>1 && $2-l>m {m=$2-l} {l=$2} END {print m+0}' "$HOME/counted") s"
phux snapshot --help | grep -iE 'scroll|history|lines' | head -3
seen="$(phux snapshot counting --scrollback 2>/dev/null || phux snapshot counting)"
printf '%s\n' "$seen" | sed -nE 's/^n=([0-9]+) *$/\1/p' >"$work/seen"
is "numbers missing in the pane, of $(wc -l <"$work/seen" | tr -d ' ') from $(head -1 "$work/seen")" 0 "$(awk 'NR>1 && $1 != l+1 {c++} {l=$1} END {print c+0}' "$work/seen")"
phux send-keys typing after-the-update Enter; sleep 1
is "both words in the pane that one types in, twice each" "2 2" "$(phux snapshot typing | grep -cx before-the-update) $(phux snapshot typing | grep -cx after-the-update)"
phux chat send plan -m said-after >/dev/null || red=1
is "what was said in the chat" "said-before said-after" "$(phux chat read plan | grep -oE 'said-(before|after)' | tr '\n' ' ' | sed 's/ $//')"
phux ls
[ "$red" -eq 0 ] && echo "ALL OK" || echo "SOMETHING IS RED"
exit $red
