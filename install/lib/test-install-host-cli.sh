# shellcheck shell=bash
# A copy of scripts/install.sh for a test on a machine that has phux.

# DEST: the installer, whose has_cli sees only the test's own directories. It also looks at fixed paths
# (Homebrew, /usr/local, /usr/bin) and on PATH, where a developer's phux would be taken for the test's.
installer_without_host_cli() {
  sed '/^has_cli() {/,/^}/ {
    s| /opt/homebrew/bin/phux /usr/local/bin/phux /usr/bin/phux; do|; do|
    s|^  command -v phux .*|  return 1|
  }' "$ROOT/scripts/install.sh" > "$1"
  local body
  body="$(sed -n '/^has_cli() {/,/^}/p' "$1")"
  if [[ "$body" != *'.cargo/bin/phux"; do'*'return 1'* || "$body" == *'command -v'* ]]; then
    echo "FAIL: has_cli changed; update install/lib/test-install-host-cli.sh" >&2
    exit 1
  fi
}
