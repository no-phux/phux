#!/usr/bin/env bash
# A plugin whose agent can fork a conversation. It prints what it was started with.
set -eu
plugin=$HOME/fork-plugin
mkdir -p "$plugin/integrations" "$XDG_CONFIG_HOME/phux"
cat > "$plugin/phux-plugin.toml" <<'END'
id = "test.fork"
name = "Fork test"
version = "1.0.0"
min_phux_version = "0.0.2"
END
cat > "$plugin/integrations/forking.toml" <<'END'
schema_version = 1
id = "forking"
kind = "terminal-agent"

[session_identity]
mode = "native-or-phux"
native_env = "PHUX_FAKE_SESSION_ID"
restore = "external-cli"
resume_args = ["--resume", "${PHUX_AGENT_SESSION_ID}"]
fork_args = ["--fork", "${PHUX_AGENT_SESSION_ID}"]

[launch]
command = ["${PHUX_PLUGIN_ROOT}/agent.sh"]
working_directory = "workspace"
END
printf '#!/bin/sh\necho "began with $*"\nexec sleep 600\n' > "$plugin/agent.sh"
chmod +x "$plugin/agent.sh"
printf '\n[[plugins]]\nmanifest = "%s"\nenabled = true\n' "$plugin/phux-plugin.toml" >> "$XDG_CONFIG_HOME/phux/config.toml"
