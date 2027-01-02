#!/bin/sh
# This pane's unread mail as the hook's one JSON reply, from
# `phux mail hook-context`. Registered as its own hook beside the lifecycle
# hook, so its timeout is spent on taking the mail alone, never behind the
# lifecycle work. The take happens once, and output that cannot be written
# is released for the next hook. Nothing is typed into the pane. An agent
# idle at its prompt runs no hook, so its mail waits for the next one.
# SessionStart, UserPromptSubmit and the PostToolUse pair carry it as
# context; Stop carries it as a block, so the agent goes on and handles it.
set -u

[ "$#" -eq 1 ] || exit 2
# Grok also runs installed Claude plugins. Leave its mail to the Grok plugin.
[ -z "${GROK_HOOK_EVENT+x}${GROK_PLUGIN_ROOT+x}" ] || exit 0
[ "${PHUX_AGENT_REPORTING:-1}" != 0 ] || exit 0
# An ordinary address is not pane authority.
[ -n "${PHUX_TERMINAL_ID:-}" ] || exit 0

# A server that hangs is asked once a minute: see `phux-hook.sh`.
export PHUX_TIMEOUT="${PHUX_TIMEOUT:-1}"
hangs=${CLAUDE_PLUGIN_DATA:+$CLAUDE_PLUGIN_DATA/hangs}
[ -z "$hangs" ] || [ -z "$(find "$hangs" ! -mmin +1 2>/dev/null)" ] || exit 0
"${PHUX_AGENT_PHUX_BIN:-phux}" mail hook-context --event "$1" 2>/dev/null
exit 0
