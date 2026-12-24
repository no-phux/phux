#!/usr/bin/env bash
# A phux server for the tests of the desktop app, with a home and a socket of its own.
#
# usage: phux-server.sh DIR     then the app gets `--socket DIR/socket`
# Installs the blood channel's phux into DIR, or takes the one that PHUX names. DIR/pid is the server's.
set -euo pipefail
[ "$#" -eq 1 ] || { sed -n '4p' "$0" >&2; exit 2; }
root="$(cd "$(dirname "$0")/../.." && pwd)"
umask 077
mkdir -p "$1"
chmod 700 "$1"
dir="$(cd "$1" && pwd)"
own=(env -i "PATH=$PATH" "HOME=$dir/home" "XDG_RUNTIME_DIR=$dir/run" "XDG_STATE_HOME=$dir/state" "XDG_CONFIG_HOME=$dir/config"
  "XDG_DATA_HOME=$dir/data" "XDG_CACHE_HOME=$dir/cache" "PHUX_SOCKET=$dir/socket" SHELL=/bin/sh TERM=xterm-256color LANG=C.UTF-8)
mkdir -p "$dir/home" "$dir/run" "$dir/state" "$dir/config/phux" "$dir/data" "$dir/cache"
printf '[defaults]\nshell = "/bin/sh"\n' >"$dir/config/phux/config.toml"
phux="${PHUX:-}"
if [ -z "$phux" ]; then
  "${own[@]}" PHUX_NO_SERVICE=1 PHUX_NO_REPO=1 PHUX_NO_MODIFY_PATH=1 \
    sh "$root/scripts/install.sh" --channel blood --install-dir "$dir/bin" >&2
  phux="$dir/bin/phux"
fi
"${own[@]}" "$phux" --socket "$dir/socket" server >"$dir/server.log" 2>&1 &
echo $! >"$dir/pid"
for _ in $(seq 100); do
  if "${own[@]}" "$phux" --socket "$dir/socket" ls >/dev/null 2>&1; then
    "${own[@]}" "$phux" --socket "$dir/socket" new --json -s desk -- /bin/sh >&2
    exit 0
  fi
  sleep 0.1
done
cat "$dir/server.log" >&2
exit 1
