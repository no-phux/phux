#!/usr/bin/env bash
# check-devserver-exposure.sh — optional CI/lint check (proposal, not added to any repo).
# Fails if committed config would expose a dev server:
#   - allowedHosts: true            (vite / vitest / astro configs)
#   - host: true / "0.0.0.0" / "::" (vite / astro configs)
#   - dev/start/preview/serve scripts using bare --host, --host 0.0.0.0, --host=true
#   - dev scripts invoking ngrok, cloudflared, localtunnel, bore, tailscale funnel
# Usage: scripts/check-devserver-exposure.sh [root]   (default: repo root)
set -uo pipefail
root="${1:-$(git rev-parse --show-toplevel 2>/dev/null || pwd)}"
cd "$root" || exit 2

files=$(find . \( -name node_modules -o -name dist -o -name vendor -o -name .git \) -prune -o -type f -print | sed 's#^\./##')
configs=$(printf '%s\n' "$files" | grep -E '(^|/)(vite|vitest|astro)\.config\.(js|ts|mjs|mts|cjs)$' || true)
pkgs=$(printf '%s\n' "$files" | grep -E '(^|/)package\.json$' || true)

fail=0
report() { if [ -n "$1" ]; then printf '%s\n' "$1"; fail=1; fi; }
scan() { # scan <extended-regex> <files...>
  local pat="$1"; shift
  [ "$#" -gt 0 ] || return 0
  grep -nE "$pat" "$@" 2>/dev/null
}

if [ -n "$configs" ]; then
  report "$(scan 'allowedHosts[[:space:]]*:[[:space:]]*true' $configs | sed 's/^/[allowedHosts: true] /')"
  report "$(scan "host[[:space:]]*:[[:space:]]*(true|[\"']0\.0\.0\.0[\"']|[\"']::[\"'])" $configs | sed 's/^/[dev server bound to all interfaces] /')"
fi
if [ -n "$pkgs" ]; then
  report "$(scan '"(dev|start|preview|serve)[^"]*"[[:space:]]*:[[:space:]]*"[^"]*--host' $pkgs \
    | grep -Ev -- '--host(=|[[:space:]]+)(127\.0\.0\.1|localhost|::1)([[:space:]"]|$)' \
    | sed 's/^/[dev script binds beyond localhost] /')"
  report "$(scan '"(dev|start|preview|serve)[^"]*"[[:space:]]*:[[:space:]]*"[^"]*(ngrok|cloudflared|localtunnel|bore|tailscale funnel)' $pkgs \
    | sed 's/^/[public tunnel in dev script] /')"
fi

if [ "$fail" -ne 0 ]; then
  echo
  echo "Dev-server exposure check failed. Bind dev servers to 127.0.0.1, never set allowedHosts: true,"
  echo "and share only over Tailscale serve (tailnet only)."
  exit 1
fi
echo "Dev-server exposure check passed."
