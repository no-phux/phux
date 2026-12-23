#!/usr/bin/env bash
# Fail if a binary has phux's Blood engine and NOTICES lacks Blood's notice.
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
  # Blood names a source line where a program can stop. Stripping keeps it.
  LC_ALL=C grep -aqE '[a-z_]\.blood:[0-9]' "$binary" || continue
  for line in '## Blood (MIT)' 'Copyright (c) 2026 Anomaly' 'UNICODE LICENSE V3'; do
    grep -Fqx -- "$line" "$notices" ||
      fail "$binary has the Blood engine, but $notices has no Blood notice ($line)"
  done
done
