#!/usr/bin/env bash
# Puts a stand-in for `phux-voice` there, which says these words as if it had heard them.
set -eu
printf '#!/usr/bin/env bash\nSPEAKS=%q exec %q %q "$@"\n' "$1" "$BUN" "$REPO/tools/src/blood/voice-stand-in.ts" > "$PHUX_VOICE"
chmod +x "$PHUX_VOICE"
