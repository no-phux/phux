#!/usr/bin/env bash
# Measures on a Mac how soon each app shows a session of a server that runs already, in turns.
# usage: start.sh OUT_DIR PHUX NAME=PROGRAM...
set -euo pipefail
out=$1 phux=$2
shift 2
here="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$out"
cp "$here/start.swift" "$out/main.swift"
xcrun swiftc -O -swift-version 5 -o "$out/start" "$out/main.swift"
# A home of their own, and a short path: the name of a socket has little room.
home="$(mktemp -d /tmp/start.XXXX)"
export HOME="$home" PHUX_SOCKET="$home/s"
"$phux" server --socket "$PHUX_SOCKET" >"$out/server.log" 2>&1 &
server=$!
trap 'kill "$server"; rm -rf "$home"' EXIT
for _ in $(seq 50); do [ -S "$PHUX_SOCKET" ] && break; sleep 0.2; done
"$phux" new -d -s default
for round in 1 2 3 4 5 6; do
  for one in "$@"; do
    echo -n "${one%%=*} $round: "
    PICTURE="$out/${one%%=*}.png" "$out/start" 6 "${one#*=}" 2>>"$out/${one%%=*}.log" || echo failed
    sleep 1
  done
done
