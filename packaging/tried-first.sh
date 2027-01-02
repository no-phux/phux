#!/usr/bin/env bash
# Sees that the Mac's files in DIST are those that took over the servers people have (`mac-upgrade` in build-cli.yml).
# That job leaves their sums only when it is green. None are there when it was red, left out or cancelled.
#
# usage: tried-first.sh ID DIST     (vX.Y.Z, or CHANNEL.COMMIT)
set -euo pipefail
[ $# -eq 2 ] || { sed -n '5p' "$0" >&2; exit 2; }
id=$1 mac=aarch64-apple-darwin
cd "$2"
[ -s "tried-$mac.sha256" ] || { echo "::error::nobody has tried the Mac's phux of $id: nothing is published"; exit 1; }
shasum -a 256 "phux-$id-$mac.tar.gz" "phux-server-$id-$mac.tar.gz" | cmp - "tried-$mac.sha256" ||
  { echo "::error::the Mac's phux of $id is not the one that was tried: nothing is published"; exit 1; }
