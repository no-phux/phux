#!/usr/bin/env bash
# Run the agent example using the caller's same-checkout binary.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
export PHUX="${PHUX:-$ROOT/target/debug/phux}"
if [[ ! -x "$PHUX" ]]; then
    echo "build this checkout first (just build), or set PHUX=/absolute/path/to/phux" >&2
    exit 2
fi
echo "examples smoke: 06-client.sh"
bash "$ROOT/examples/agents/06-client.sh"
echo "examples smoke: watch cursor and question handling verified"
