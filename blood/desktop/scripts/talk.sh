#!/usr/bin/env bash
# Puts `~/opencode` there, which stands in for OpenCode 2 (tools/src/integrations/stand-in.ts). phux knows a program by
# its first word, so it runs under that name.
set -eu
printf '#!/usr/bin/env bash\nexec -a opencode %q %q "$@"\n' "$BUN" "$REPO/tools/src/integrations/stand-in.ts" > "$HOME/opencode"
chmod +x "$HOME/opencode"
