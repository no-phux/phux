#!/usr/bin/env bash
# Drives the built plugin through a throwaway phux server on its own socket:
# windows become panes, buffers are shared, and closing works both ways.
# Usage: tests/e2e.sh [path to phux [phux2.sock]]. The socket's name asks for a
# 2.0 server. Needs nvim and a release build.
# shellcheck disable=SC2329 # helpers are invoked via check, other helpers or trap
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
phux_bin=${1:-$(command -v phux)}
# Resolve before isolating XDG config: tool-manager shims may use its trust DB.
python_bin=$(python3 -c 'import sys; print(sys.executable)')
bin=${PHUX_NVIM_BIN:-$here/bin/phux-nvim}
for name in "${!PHUX_@}"; do unset "$name"; done
export SHELL=/bin/sh ENV=/dev/null TMPDIR=/tmp
dir=$(mktemp -d /tmp/pn.XXXXXX)
sock=$dir/${2:-s}
fails=0

mkdir "$dir/shim"
ln -s "$phux_bin" "$dir/shim/phux"
export PATH=$dir/shim:$PATH
export XDG_RUNTIME_DIR=$dir PHUX_SOCKET=$sock
export XDG_CONFIG_HOME=$dir/config XDG_DATA_HOME=$dir/data XDG_STATE_HOME=$dir/state
# What a person's own shell shows at first is no concern of this.
for name in phux phux-dev; do
  mkdir -p "$dir/config/$name"
  printf '[defaults]\nshell = "/bin/sh"\n' >"$dir/config/$name/config.toml"
done
phux server --socket "$sock" --session e2e >"$dir/server.log" 2>&1 &
server=$!
echo "recorded e2e server PID $server"
cleanup() {
  if [ "$fails" != 0 ] || [ -z "${finished:-}" ]; then
    tail -n 60 "$dir/server.log" >&2 || true
    phux snapshot "${first:-@1}" >&2 || true
  fi
  kill "$server" 2>/dev/null || true
  wait "$server" 2>/dev/null || true
  rm -rf "$dir"
}
trap cleanup EXIT

for _ in $(seq 100); do [ -S "$sock" ] && break; sleep 0.05; done

check() { # name, command...
  local name=$1; shift
  if "$@"; then echo "ok   $name"; else echo "FAIL $name"; fails=$((fails + 1)); fi
}
live() { phux ls --json | "$python_bin" -c '
import json, sys
said = json.load(sys.stdin)
for r in said.get("resources", []):
    if r["lifecycle"] == "running": print(r["id"])
for b in said.get("blocks", []):
    if b["state"] == "running": print(b["at"])'; }
panes() { live | wc -l | tr -d ' '; }
await() { # text, pane
  for _ in $(seq 100); do
    phux snapshot "$2" 2>/dev/null | grep -q -- "$1" && return 0
    sleep 0.05
  done
  phux snapshot "$2" >&2 || true
  return 1
}
await_panes() { # count
  for _ in $(seq 100); do [ "$(panes)" = "$1" ] && return 0; sleep 0.05; done
  echo "panes: $(panes), wanted $1" >&2
  return 1
}
await_status() { # pane, row (1-based) the statusline should sit on
  for _ in $(seq 100); do
    phux snapshot "$1" 2>/dev/null | sed -n "${2}p" | grep -Fq 'b.txt' && return 0
    sleep 0.05
  done
  phux snapshot "$1" >&2 || true
  return 1
}
keys() { local t=$1; shift; phux send-keys "$t" "$@"; }

printf 'first line\n' >"$dir/a.txt"
says() { phux ls --json | "$python_bin" -c 'import json, sys; sys.exit(sys.argv[1] not in json.load(sys.stdin))' "$1"; }
case $sock in
  */phux2.sock) check "the server is one of 2.0" says blocks ;;
  *) check "the server is one of 1.x" says resources ;;
esac
first=$(live | head -1)
# Wait for a real shell before sending the launch command.
check "private shell is ready" await '[#$%>] *$' "$first"
keys "$first" "cd '$dir' && '$bin' --clean --listen '$dir/nvim' a.txt" Enter
check "the file opens in the launcher's pane" await 'first line' "$first"

keys "$first" $':vsplit\r'
check ":vsplit opens a real pane" await_panes 2
new=$(live | grep -vx "$first")
check "the new pane shows the same buffer" await 'first line' "$new"

keys "$first" gg O 'shared edit' Escape
check "an edit shows in both panes" await 'shared edit' "$new"
check "and in the first" await 'shared edit' "$first"

keys "$new" $':split\r'
check ":split from the other pane opens a third" await_panes 3
third=$(live | grep -vx "$first" | grep -vx "$new")
check "the third shows the buffer" await 'shared edit' "$third"
keys "$third" $':close\r'
check ":close closes its pane" await_panes 2

phux kill --yes "$new" >/dev/null
check "closing a pane leaves the other" await_panes 1
check "the editor keeps running" await 'shared edit' "$first"

printf 'other file\n' >"$dir/b.txt"
keys "$first" $':vsplit b.txt\r'
check ":vsplit FILE opens a pane" await_panes 2
new=$(live | grep -vx "$first")
check "showing that file" await 'other file' "$new"
keys "$first" $'Oafter split\033'
check "keys from the old physical pane select its own window" await 'after split' "$first"
keys "$first" $'\027w'
keys "$first" $'Owindow motion\033'
check "<C-w>w grants no physical-pane input authority" await 'window motion' "$first"
keys "$new" $'Ofrom new pane\033'
check "typing in another pane selects its window" await 'from new pane' "$new"

phux resize "$new" 50x15 >/dev/null
check "a resized pane refits its window" await_status "$new" 14
phux kill --yes "$first" >/dev/null 2>&1 || true
check "closing the launcher's pane keeps the editor" await_panes 1
keys "$new" $'Ostill alive\033'
check "and it still edits" await 'still alive' "$new"
first=$new

keys "$first" $':qa!\r'
check "quitting closes the last pane's editor" await_panes 0
for _ in $(seq 60); do [ ! -S "$dir/nvim" ] && break; sleep 0.05; done
check "Neovim exits and removes its listener" test ! -S "$dir/nvim"

finished=1
[ "$fails" = 0 ] && echo "all passed"
exit "$fails"
