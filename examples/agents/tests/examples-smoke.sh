#!/usr/bin/env bash
# Execute every introductory example using the caller's same-checkout binary.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
export PHUX="${PHUX:-$ROOT/target/debug/phux}"
if [[ ! -x "$PHUX" ]]; then
    echo "build this checkout first (just build), or set PHUX=/absolute/path/to/phux" >&2
    exit 2
fi
echo "examples smoke: 03-send-keys-and-wait.sh"
scratch="$(mktemp -d)"
trap 'rm -rf -- "$scratch"' EXIT
cat > "$scratch/delay-wait" <<'EOF'
#!/bin/sh
set -eu
if [ "$1" = wait ] && [ ! -f "$EXAMPLE_WAIT_STARTED" ]; then
    touch "$EXAMPLE_WAIT_STARTED"
    sleep 4
fi
exec "$EXAMPLE_PHUX_BIN" "$@"
EOF
chmod +x "$scratch/delay-wait"
# A late watcher must still see a timeout: the producer is behind a file latch.
(
    export EXAMPLE_PHUX_BIN="$PHUX" EXAMPLE_WAIT_STARTED="$scratch/started"
    PHUX="$scratch/delay-wait" bash "$ROOT/examples/agents/03-send-keys-and-wait.sh"
)
[[ -f "$scratch/started" ]]
echo "examples smoke: 06-client.sh"
bash "$ROOT/examples/agents/06-client.sh"
echo "examples smoke: external worktree composition"
export PYTHONDONTWRITEBYTECODE=1
python3 "$ROOT/examples/composition/smoke.py" --phux "$PHUX"
echo "examples smoke: signed fleet scheduling"
python3 -m unittest discover -s "$ROOT/examples/agents/tests" -p 'test_fleet_schedule.py'

# Example 03 proves an early wait misses the echoed command and a later wait
# sees actual output. Also check a real target failure is not called a timeout.
(
    # shellcheck source=examples/agents/lib.sh
    source "$ROOT/examples/agents/lib.sh"
    phux_start_server
    rc=0
    phux_expect_timeout --until missing --timeout 1 @999999 || rc=$?
    [[ "$rc" -ne 0 && "$rc" -ne 124 ]]
)
echo "examples smoke: output-only wait, question handling, and composition verified"
