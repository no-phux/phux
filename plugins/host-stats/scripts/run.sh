#!/bin/sh
# The sidecar samples for the server that started it. The show action only
# prints the local profile's default socket's document.
set -eu

phux_bin=${PHUX_BIN:-}
# A server started from the GUI (launchd) or systemd may not have phux on PATH; try the usual
# install dirs before giving up.
if [ -z "$phux_bin" ]; then
    for candidate in phux "$HOME/.local/bin/phux" "$HOME/bin/phux" /opt/homebrew/bin/phux /usr/local/bin/phux /opt/phux/bin/phux; do
        if command -v "$candidate" >/dev/null 2>&1; then phux_bin=$candidate; break; fi
    done
fi
phux_bin=${phux_bin:-phux}
if [ "${1:-}" = show ]; then
    unset PHUX_SOCKET
    exec "$phux_bin" host-stats-worker
fi
if [ -n "${PHUX_SOCKET:-}" ]; then
    exec "$phux_bin" --socket "$PHUX_SOCKET" host-stats-worker --run
fi
exec "$phux_bin" host-stats-worker --run
