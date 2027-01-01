#!/usr/bin/env bash
# Fail if a binary has phux's Blood engine, or Lua, and NOTICES lacks its notice.
#
# usage: check-engine-notice.sh NOTICES BINARY...
# It stands alone: the Nix build has packaging/ but not dev/.
set -euo pipefail

fail() { echo "error: $*" >&2; exit 1; }

[ "$#" -ge 2 ] || { echo "usage: check-engine-notice.sh NOTICES BINARY..." >&2; exit 2; }
notices=$1
shift
for binary in "$@"; do
  [ -f "$binary" ] || fail "no such binary: $binary"
  if LC_ALL=C grep -aqE 'Lua\.org, PUC-Rio|Lua 5\.1' "$binary"; then
    for line in '## Lua 5.1 (MIT)' 'Copyright (C) 1994-2012 Lua.org, PUC-Rio.'; do
      grep -Fqx -- "$line" "$notices" || fail "$binary has Lua, but $notices has no notice of it ($line)"
    done
  fi
  # Each program of Blood names the files of its standard library, for where it can stop. Stripping keeps that.
  LC_ALL=C grep -aqE 'std/[a-z0-9_/]+\.blood' "$binary" || continue
  for line in '## Blood (MIT)' 'Copyright (c) 2026 Anomaly' 'UNICODE LICENSE V3'; do
    grep -Fqx -- "$line" "$notices" ||
      fail "$binary has the Blood engine, but $notices has no Blood notice ($line)"
  done
done
