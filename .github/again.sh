#!/usr/bin/env bash
# again.sh COMMAND...: runs it up to four times, for a download whose server may not answer once.
# Only for what may run twice. curl does this by itself with --retry.
set -euo pipefail
for pause in ${AGAIN_PAUSES:-5 15 40}; do
  "$@" && exit
  echo "::warning::$1 failed, once more in $pause s" >&2
  sleep "$pause"
done
"$@"
