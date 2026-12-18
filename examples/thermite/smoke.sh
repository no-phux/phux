#!/usr/bin/env bash
# Linux: bash smoke.sh /path/to/generated/phux-ops
set -euo pipefail

startup=$(realpath "${1:?expected generated phux-ops path}")
command -v phux >/dev/null
command -v watch >/dev/null
root=$(mktemp -d /tmp/phux-ops.XXXXXXXX)
server=
cleanup() {
  if [[ -n ${server:-} ]]; then
    kill "$server" 2>/dev/null || true
    wait "$server" || true
  fi
  rm -rf "$root"
}
trap cleanup EXIT

cd "$root"
unset "${!PHUX_@}" "${!XDG_@}"
export HOME="$root" PHUX_SOCKET="$root/server.sock" PATH="$root:$PATH" SHELL=/bin/sh TERM=xterm
cat >systemctl <<'SH'
#!/bin/sh
[ "$#" = 3 ] && [ "$1 $2" = "--no-pager status" ] || exit 1
echo "STATUS_OK $3"
SH
cat >journalctl <<'SH'
#!/bin/sh
[ "$#" = 6 ] && [ "$1 $2 $3 $4 $5" = "--no-pager -n 50 -f -u" ] || exit 1
echo "JOURNAL_OK $6"
exec sleep 60
SH
chmod +x systemctl journalctl

phux server --no-seed &
server=$!
timeout 30 sh "$startup"
[[ -S $PHUX_SOCKET ]]
# Every socket owned by this server must appear in Linux's Unix socket table.
for fd in /proc/"$server"/fd/*; do
  [[ -S $fd ]] || continue
  inode=$(stat -Lc %i "$fd")
  awk -v inode="$inode" '$7 == inode { found=1 } END { exit !found }' /proc/net/unix || {
    echo "Unexpected non-Unix socket: $fd" >&2
    exit 1
  }
done
[[ $(phux ls -q) == ops ]]
[[ $(phux ls -q ops | wc -l) -eq 6 ]]
services=(auth auth-logs app-auth)
for tab in "${!services[@]}"; do
  unit=${services[tab]}.service
  phux ls -l ops | grep -wF "status-${services[tab]}" >/dev/null
  phux ls -l ops | grep -wF "logs-${services[tab]}" >/dev/null
  phux wait --timeout 5 --until "STATUS_OK $unit" "ops:$tab.0"
  phux wait --timeout 5 --until "JOURNAL_OK $unit" "ops:$tab.1"
  echo "ops:$tab: status and journal for $unit"
done
