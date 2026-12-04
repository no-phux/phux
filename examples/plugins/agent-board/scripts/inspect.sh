#!/bin/sh
set -eu

# What a press on the board passed this action: the plugin, the action and
# the pane the window showed. `phux plugin log` prints it.
printf 'plugin_id=%s\n' "${PHUX_PLUGIN_ID:-}"
printf 'action_id=%s\n' "${PHUX_PLUGIN_ACTION_ID:-}"
printf 'context=%s\n' "${PHUX_ACTION_CONTEXT:-null}"
