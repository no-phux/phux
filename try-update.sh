#!/usr/bin/env bash
# CHANNEL...: the published blood, with the app and open panes, updated from the network to each channel in turn.
set -euo pipefail
for name in $(env | sed -nE 's/^((PHUX|XDG)_[A-Z0-9_]*)=.*/\1/p'); do unset "$name"; done
work="$(mktemp -d /tmp/up.XXXXXX)"; work="$(cd "$work" && pwd -P)"
export HOME="$work/h" SHELL=/bin/sh TERM=xterm-256color PHUX_NO_SERVICE=1 PHUX_REQUIRE_SIGNATURE=1 XDG_RUNTIME_DIR="$work/r"
mkdir -p "$HOME/.config/phux" "$work/apps"; mkdir -m 700 "$work/r"
printf '[defaults]\nshell = "/bin/sh"\n' >"$HOME/.config/phux/config.toml"
bin="$HOME/.local/bin" mac=0; [ "$(uname -s)" != Darwin ] || mac=1
if [ $mac = 1 ]; then build="$work/apps/Phux Blood.app/Contents/Resources/phux-build"; else build="$work/apps/phux-blood/phux-build"; fi
export PATH="$bin:${TOOLS:-/opt/homebrew/bin}:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin"
phux() { "$bin/phux" "$@"; }
trap 'phux server stop --yes >/dev/null 2>&1 || true; rm -rf "${work:?}"' EXIT
fail() { echo "not ok  $*"; exit 1; }
curl -fsSL --retry 5 https://phux.sh/install -o "$work/install.sh"
sh "$work/install.sh" --app --channel blood --applications-dir "$work/apps" --no-repo --no-modify-path --install-dir "$bin" 2>&1 | tail -3
count='i=0; while :; do i=$((i+1)); echo "n$i"; sleep 0.05; done'
phux new --json -s one -- /bin/sh -c "$count" >/dev/null; sleep 1
phux spawn --target @1 --split vertical -- /bin/sh >"$work/two"
phux spawn --session one -- /bin/sh -c "$count" >"$work/three"
two="$(cat "$work/two")" three="$(cat "$work/three")"
pid="$(phux status --json | jq -er .pid)"
at() { phux snapshot "$1" | grep -o '^n[0-9]*' | tail -1 | tr -d n; }
gapless() { phux snapshot "$1" | grep -o '^n[0-9]*$' | tr -d n | awk 'NR>1 && $1!=p+1 {exit 1} {p=$1}'; }
phux ls --json | jq -c ".sessions|map({name,windows,members})"
sleep 2
for channel; do
  a="$(at @1)" c="$(at "$three")" from="$(phux --version)"
  phux update --channel "$channel" 2>&1 | sed 's/^/   /'
  sleep 2
  echo "-- $from, now $(phux --version), app $(cat "$build")"
  [ "$(phux status --json | jq -er .pid)" = "$pid" ] || fail "another server"
  [ "$(at @1)" -gt "$a" ] && [ "$(at "$three")" -gt "$c" ] || fail "a program stands still"
  gapless @1 && gapless "$three" || fail "a line is lost"
  phux send-keys "$two" "echo is-$channel-\$((6*7))" Enter; sleep 1
  phux snapshot "$two" | grep -qx "is-$channel-42" || fail "the shell does not answer: $(phux snapshot "$two")"
  want="$(curl -fsSL "https://github.com/no-phux/phux/releases/download/channels/$channel.json" | jq -r --arg c "$channel" '.products["phux-blood"] | if $c == "stable" then "v\(.version)" else "\($c).\(.sha)" end')"
  [ "$(cat "$build")" = "$want" ] || fail "the app is $(cat "$build"), the channel's is $want"
  [ "$mac" = 0 ] || codesign --verify --strict "$work/apps/Phux Blood.app" || fail "signature"
  echo "ok  $channel: same server, three panes go on, app and phux from it"
done
