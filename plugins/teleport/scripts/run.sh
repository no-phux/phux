#!/bin/sh
# shellcheck shell=sh
# Launch phux-teleport with resolved phux and python3 binaries.
set -eu

phux_bin=${PHUX_BIN:-}
if [ -z "$phux_bin" ]; then
    for candidate in phux "$HOME/.local/bin/phux" "$HOME/bin/phux" /opt/homebrew/bin/phux /usr/local/bin/phux /opt/phux/bin/phux; do
        if command -v "$candidate" >/dev/null 2>&1; then
            phux_bin=$candidate
            break
        fi
    done
fi
phux_bin=${phux_bin:-phux}
PHUX_BIN=$phux_bin
export PHUX_BIN

if [ -n "${TELEPORT_PHUX_SOCKET:-}" ]; then
    PHUX_SOCKET=$TELEPORT_PHUX_SOCKET
    export PHUX_SOCKET
elif [ "${PHUX_SOCKET:-}" = "/dev/null/phux-action.sock" ]; then
    unset PHUX_SOCKET
fi

if [ -z "${USER:-}" ]; then
    USER=$(id -un)
    export USER
fi

if [ -z "${XDG_RUNTIME_DIR:-}" ]; then
    uid=$(id -u)
    if [ -d "/run/user/$uid" ]; then
        XDG_RUNTIME_DIR="/run/user/$uid"
        export XDG_RUNTIME_DIR
    fi
fi

root=${PHUX_PLUGIN_ROOT:-$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)}

python_bin=${PYTHON3:-}
if [ -z "$python_bin" ]; then
    for candidate in python3 /opt/homebrew/bin/python3 /usr/local/bin/python3 /usr/bin/python3; do
        if command -v "$candidate" >/dev/null 2>&1; then
            python_bin=$candidate
            break
        fi
    done
fi
if [ -z "$python_bin" ]; then
    echo "phux-teleport: python3 not found on PATH" >&2
    exit 1
fi

exec "$python_bin" "$root/scripts/teleport.py" "$@"
