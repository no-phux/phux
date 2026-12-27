// A fork of an agent's conversation, with a made-up agent that a plugin declares.
import { appendFileSync, chmodSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { answered, has, ready, type Probe } from "./probe.ts";
import { until, type Client } from "./rig.ts";

const AGENT = `schema_version = 1
id = "forking"
kind = "terminal-agent"

[session_identity]
mode = "native-or-phux"
native_env = "PHUX_FAKE_SESSION_ID"
restore = "external-cli"
resume_args = ["--resume", "\${PHUX_AGENT_SESSION_ID}"]
fork_args = ["--fork", "\${PHUX_AGENT_SESSION_ID}"]

[launch]
command = ["\${PHUX_PLUGIN_ROOT}/agent.sh"]
working_directory = "workspace"
`;

/** Gives the server's phux and the client's the plugin. */
export function install(c: Client): void {
  const plugin = join(c.folder, "plugin");
  mkdirSync(join(plugin, "integrations"), { recursive: true });
  const manifest = join(plugin, "phux-plugin.toml");
  writeFileSync(
    manifest,
    'id = "test.fork"\nname = "Fork test"\nversion = "1.0.0"\nmin_phux_version = "0.0.2"\n',
  );
  writeFileSync(join(plugin, "integrations/forking.toml"), AGENT);
  writeFileSync(join(plugin, "agent.sh"), '#!/bin/sh\necho "args $*"\nexec sleep 600\n');
  chmodSync(join(plugin, "agent.sh"), 0o755);
  for (const folder of [c.folder, c.server.folder]) {
    appendFileSync(
      join(folder, "config/phux/config.toml"),
      `\n[[plugins]]\nmanifest = ${JSON.stringify(manifest)}\nenabled = true\n`,
    );
  }
}

/** Parity takes these into its run when it next records. */
export const FORK: Record<string, Probe> = {
  "fork-an-agent": {
    covers: ["action:fork-agent"],
    config: '[keybindings.global]\n"F1" = "fork-agent"',
    async run(c) {
      const shell = await ready(c);
      await answered(c, () => c.type("\x1bOP"));
      await has(c, 1);
      install(c);
      const made = await c.server.json("launch", "forking", "--target", shell, "--json");
      const agent = `@${String(made["terminal_id"])}`;
      await c.sees("args");
      // What its hook would say.
      const says = ["--provider", "forking", "--native-id", "thread-42"];
      await c.server.run("agent", "session", "open", ...says, agent);
      await answered(c, async () => c.leader("o"));
      await answered(c, () => c.type("\x1bOP"));
      await has(c, 3);
      await c.sees(`forked ${agent} into @`);
      const panes = await c.server.panes(c.session);
      const fork = panes.find((pane) => pane !== shell && pane !== agent) ?? "";
      await until(
        async () => (await c.server.text(fork)).includes("args --fork thread-42"),
        "the fork to have the conversation",
        { show: c.screen },
      );
    },
  },
};
