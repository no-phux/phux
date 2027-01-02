#!/usr/bin/env bash
# Only for one rehearsal. The published stable, with open sessions, a program in one and a paired device that stays connected;
# then `phux update --channel next` to the build in DIST, and `phux update --channel stable` back to what is on GitHub.
#
# usage: there-and-back.sh DIST VERSION     VERSION is the stable to begin with
#
# What is not as people have it: the stable of the beginning takes a key of ours too, as the build is not signed.
set -euo pipefail
[ "$#" -eq 2 ] || { sed -n '5p' "$0" >&2; exit 2; }
# shellcheck source=packaging/blood-desktop/served.sh
source "$(dirname "$0")/served.sh"
# shellcheck source=packaging/blood-desktop/running.sh
source "$(dirname "$0")/running.sh"
dist="$(cd "$1" && pwd)" stable="$2"
work="$(mktemp -d /tmp/tb.XXXXXX)" && work="$(cd "$work" && pwd -P)"
for name in $(env | sed -nE 's/^((PHUX|XDG)_[A-Z0-9_]*)=.*/\1/p'); do unset "$name"; done
bin="$work/home/.local/bin" looks='' serves=''
trap 'cp "$work/server.log" "$work/screen" "${KEEP:-$work}/" 2>/dev/null || true; [ -z "$looks" ] || kill "$looks" 2>/dev/null || true; exec 9>&- || true; ends_all; [ -z "$serves" ] || kill "$serves" 2>/dev/null || true; rm -rf "${work:?}"' EXIT
export SERVED="$work/served" HOME="$work/home" XDG_RUNTIME_DIR="$work/run" SHELL=/bin/sh TERM=xterm-256color
export PHUX_NO_SERVICE=1 PHUX_NO_UPDATE_CHECK=1 PHUX_NO_AUTO_LISTEN=1 PHUX_REQUIRE_SIGNATURE=1
mkdir -p "$SERVED" "$work/tools" "$HOME/.config/phux" "$work/phone/.config/phux"
mkdir -m 700 "$XDG_RUNTIME_DIR" "$work/phone/run"
printf '[defaults]\nshell = "/bin/sh"\n\n[policy]\nmode = "paired"\n' >"$HOME/.config/phux/config.toml"

# The published one, as its installer puts it there.
sh "$root/scripts/install.sh" --version "v$stable" --no-repo --no-modify-path --install-dir "$bin"
[ "$(phux --version)" = "phux $stable" ] || fail "phux is $(phux --version)"
cp "$bin/phux" "$work/phone/phux"

next="$(basename "$(find "$dist" -name "phux-next.*-$target.tar.gz")" "-$target.tar.gz")" && next="${next#phux-}"
[[ $next =~ ^next\.[0-9a-f]{40}$ ]] || fail "no phux of next for $target in $dist"
find "$dist" -name "phux*-$next-$target.tar.gz*" ! -name '*.minisig' -exec cp {} "$SERVED/" \;
number="$(tar -xzOf "$SERVED/phux-$next-$target.tar.gz" "phux-$next-$target/phux" >"$work/next" && chmod 755 "$work/next" && "$work/next" --version)"
number="${number#phux }" && number="${number%%[+ ]*}"
minisign -G -E -W -f -p "$work/key.pub" -s "$work/key" >/dev/null 2>&1 || minisign -G -W -f -p "$work/key.pub" -s "$work/key" >/dev/null
jq --arg version "$number" --arg sha "${next#next.}" --arg target "$target" --arg digest "$(sum "$SERVED/phux-$next-$target.tar.gz")" '
  .channel = "next" | .products |= {phux} | .products.phux |= (.version = $version | .release = "next" | .sha = $sha |
  .artifacts |= {($target): {name: "phux-next.\($sha)-\($target).tar.gz", sha256: $digest,
    url: "https://github.com/no-phux/phux/releases/download/next/phux-next.\($sha)-\($target).tar.gz"}})' \
  "$root/packaging/release-manifest/stable.json" >"$SERVED/next.json"
for file in "$SERVED"/*.sha256 "$SERVED/next.json"; do
  minisign -S -s "$work/key" -m "$file" -x "$file.minisig" </dev/null >/dev/null
done
serving_curl "$work/tools/curl"
takes_key "$bin/phux" "$(tail -n 1 "$work/key.pub")"

# A server that others reach over QUIC, and a device that is paired with it and has a phux and a home of its own.
at="127.0.0.1:$((20000 + RANDOM % 20000))"
# On a Mac the server is the program in its own app, as phux itself starts it.
serving="$bin/phux"
[ "$mac" -eq 0 ] || serving="$HOME/Library/Application Support/sh.phux/Server/Versions/v$stable/phux Server.app/Contents/MacOS/phux"
PHUX_WS_SECURE=1 PHUX_SSH="$HOME.box/ssh" "$serving" server --session first --quic "$at" >"$work/server.log" 2>&1 &
serves=$!
until_ok phux status --json >/dev/null 2>&1 || fail "no server: $(cat "$work/server.log")"
begins
phux new --json -s counts -- /bin/sh -c 'n=0; while :; do n=$((n+1)); echo "count $n"; sleep 1; done' >/dev/null
on_phone() { env -i HOME="$work/phone" XDG_RUNTIME_DIR="$work/phone/run" PATH=/usr/bin:/bin TERM=xterm-256color LANG=en_US.UTF-8 PHUX_NO_SERVICE=1 PHUX_NO_AUTO_LISTEN=1 PHUX_NO_UPDATE_CHECK=1 "$@"; }
printf '[defaults]\nshell = "/bin/sh"\n' >"$work/phone/.config/phux/config.toml"
phux pair --json --reusable >"$work/pair.json"
jq -r .token "$work/pair.json" >"$work/phone/token" && chmod 600 "$work/phone/token"
openssl ecparam -name prime256v1 -genkey -noout -out "$work/phone/key" && chmod 600 "$work/phone/key"
openssl req -new -key "$work/phone/key" -subj /CN=phone -out "$work/phone/request"
phux workload authority --init >/dev/null
phux workload add-key --file "$work/phone/request" --cert-out "$work/phone/certificate" --scope '*@global' >/dev/null
printf '\n[[remote]]\nname = "mine"\nendpoint = "quic://%s"\nclient-cert = "%s"\nclient-key = "%s"\ntoken-file = "%s"\ncert-fingerprint = "%s"\n' \
  "$at" "$work/phone/certificate" "$work/phone/key" "$work/phone/token" "$(jq -r .cert_fingerprint "$work/pair.json")" >>"$work/phone/.config/phux/config.toml"
mkfifo "$work/keys"
bun="$(command -v bun)"
on_phone "$bun" "$here/in-a-terminal.ts" "$work/phone/phux" attach mine <"$work/keys" >"$work/screen" 2>&1 &
looks=$!
exec 9>"$work/keys"
bad=0
sees() { ( "$@" ) || { echo "NOT   $*"; bad=1; }; } # One run shows all that is wrong.
same() { cmp "$work/phone/phux" "$bin/phux" || fail "phux is not the published one again"; }
serves_from() { until_ok is_from "$1" || fail "$2, the server runs $(runs)"; }
came() { { phux snapshot proof; phux snapshot first; phux snapshot counts; } | grep -q "$1"; } # It shows one of them.
reaches() { # WHEN WORD: what is typed on the device that stayed connected arrives, and it also gets in anew
  kill -0 "$looks" 2>/dev/null || fail "$1, the paired device that was connected has ended: $(tail -c 600 "$work/screen")"
  printf '%s\r' "$2" >&9
  until_ok came "$2" || fail "$1, what is typed on the paired device does not arrive. It shows: $(tail -c 1500 "$work/screen" | tr -d "\033")"
  on_phone "$work/phone/phux" ls --remote mine | grep -q '^counts ' || fail "$1, the paired device does not get in anew"
  until_ok counts_on || fail "$1, the program that counts stands still: $(phux snapshot counts | tail -3)"
}
counted() { phux snapshot counts | sed -n 's/^count \([0-9]*\)$/\1/p' | tail -1; }
counts_on() { local was; was="$(counted)"; sleep 1.5; [ "$(counted)" -gt "$was" ]; }
all_there() { # WHEN
  for name in first proof plan counts; do phux ls | grep -q "^$name " || fail "$1, the session $name is gone: $(phux ls)"; done
}

sees serves_from "v$stable" before
sees goes_on "before" before
sleep 2
sees reaches "before" phone-before
[ "$bad" -ne 0 ] || echo "ok    the published $stable runs, with sessions, a program, a chat, a question, a linked computer and a paired device"

PATH="$work/tools:$PATH" ends_well update --channel next
cmp -s "$work/next" "$bin/phux" || fail "phux is $(phux --version), not the build of next"
sees serves_from "$next" "after phux update --channel next"
sees goes_on "on next" there
sees reaches "on next" phone-there
sees all_there "on next"
sees says there
[ "$bad" -ne 0 ] || echo "ok    phux update --channel next brought $next, and everything went on"

ends_well update --channel stable
[ "$(phux --version)" = "phux $stable" ] || fail "after phux update --channel stable it is $(phux --version)"
sees serves_from "v$stable" "after the way back"
sees same
sees goes_on "back on stable" back
sees reaches "back on stable" phone-back
sees all_there "back on stable"
sees says back
[ "$bad" -ne 0 ] || echo "ok    phux update --channel stable brought the published $stable back, and everything went on"
exit "$bad"
