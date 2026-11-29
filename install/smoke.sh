#!/usr/bin/env bash
# Run a stable archive install and first launch in a private home and socket.
set -euo pipefail

installer="${1:?usage: bash install/smoke.sh scripts/install.sh|https://phux.sh/install}"
work="$(mktemp -d)"
phux="$work/home/.local/bin/phux"

for name in "${!PHUX_@}"; do unset "$name"; done
unset ENV BASH_ENV ZDOTDIR
export HOME="$work/home" SHELL=/bin/sh
export XDG_CONFIG_HOME="$HOME/.config" XDG_STATE_HOME="$HOME/.local/state"
export XDG_DATA_HOME="$HOME/.local/share" XDG_CACHE_HOME="$HOME/.cache"
export XDG_RUNTIME_DIR="$work/run" PHUX_SOCKET="$work/phux.sock" PHUX_NO_UPDATE_CHECK=1
mkdir -p "$HOME" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"

cleanup() {
    if [[ -x "$phux" && -S "$PHUX_SOCKET" ]]; then
        "$phux" kill --server --yes >/dev/null 2>&1 || true
    fi
    rm -rf -- "$work"
}
trap cleanup EXIT

case "$installer" in
    https://phux.sh/install) curl -fsSL "$installer" | sh -s -- --no-repo --no-service ;;
    *) sh "$installer" --no-repo --no-service ;;
esac
export PATH="$HOME/.local/bin:$PATH"
"$phux" --version
"$phux" doctor
"$phux" server --ensure

cat > "$work/claude" <<'EOF'
#!/bin/sh
echo 'phux-stub-agent ready'
while true; do sleep 30; done
EOF
chmod +x "$work/claude"
created="$("$phux" new --json -s first-agent -c "$work" -- "$work/claude")"
terminal="$(jq -er '.terminal_id' <<<"$created")"

deadline=$((SECONDS + 20))
inventory=""
while (( SECONDS < deadline )); do
    inventory="$("$phux" agent list --json)"
    if jq -e --arg pane "@$terminal" \
        '.agents[] | select(.terminal == $pane and .agent.kind == "claude") | .state | type == "string" and length > 0' \
        <<<"$inventory" >/dev/null; then
        printf 'installed phux detected Claude in @%s\n' "$terminal"
        exit 0
    fi
    sleep 0.2
done

printf 'installed phux did not detect the stub agent in @%s\n%s\n' "$terminal" "$inventory" >&2
"$phux" snapshot "@$terminal" >&2 || true
exit 1
