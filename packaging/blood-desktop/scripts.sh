#!/usr/bin/env bash
# Runs every script of blood/desktop/scripts on a packed app, each with a phux server of its own.
#
# usage: PHUX=PROGRAM scripts.sh APP_PROGRAM OUT_DIR     (pictures and results go to OUT_DIR)
# A script is NAME.desk (blood/desktop/README.md); NAME.toml beside it is more for the server's config.
set -uo pipefail
[ "$#" -eq 2 ] && [ -n "${PHUX:-}" ] || { sed -n '4p' "$0" >&2; exit 2; }
root="$(cd "$(dirname "$0")/../.." && pwd)"
export DESK="$1" PHUX
mkdir -p "$2"
cd "$2" || exit 1
ran=0 failed=0
for script in "$root"/blood/desktop/scripts/*.desk; do
  [ -f "$script" ] || continue
  ran=$((ran + 1))
  name="$(basename "$script" .desk)"
  with=()
  [ ! -f "${script%.desk}.toml" ] || with=("${script%.desk}.toml")
  if bun "$root/tools/main.ts" desk run "$script" ${with[@]+"${with[@]}"} >"$name.log" 2>&1; then
    echo "ok    $name"
  else
    failed=$((failed + 1))
    echo "FAIL  $name"
    tail -40 "$name.log"
  fi
done
echo "$ran scripts, $failed failed"
[ "$failed" -eq 0 ]
