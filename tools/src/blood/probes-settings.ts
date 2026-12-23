// The settings page: what it writes to the config file, and that the client then does it.
import { appendFileSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { answered, ready, type Probe } from "./probe.ts";
import { expect, until, type Client } from "./rig.ts";

const configOf = (c: Client): string =>
  readFileSync(join(c.server.folder, "config/phux/config.toml"), "utf8");

async function holds(c: Client, text: string, what: string): Promise<void> {
  await until(() => configOf(c).includes(text), what, { show: () => configOf(c) });
}

/** Parity takes these into its run when it next records. */
export const SETTINGS: Record<string, Probe> = {
  "change-settings": {
    covers: ["action:settings"],
    config: '[keybindings.global]\n"F1" = "settings"',
    async run(c) {
      await ready(c);
      appendFileSync(
        join(c.server.folder, "config/phux/config.toml"),
        "\n# mine\n[sidebar]\nwidth = 24 # narrow\n",
      );
      // Typed in one go: what follows the key is for the page, not for the shell.
      c.type("\x1bOPsidebar.width");
      await c.sees("Settings", "> sidebar.width", "you");
      const before = configOf(c);
      c.type("\x1b[C\x1b[C");
      await holds(c, "width = 26 # narrow", "two steps to be written");
      expect(
        configOf(c) === before.replace("width = 24", "width = 26"),
        `nothing else to change:\n${configOf(c)}`,
      );
      await c.sees("saved [sidebar] width = 26 # narrow");

      // A value that does not fit is not written, and can be mended.
      await answered(c, () => c.type("\r\x15wide\r"));
      await c.sees("expected an integer between");
      expect(configOf(c).includes("width = 26"), "a refused value to change nothing");
      c.type("\x1530\r");
      await holds(c, "width = 30 # narrow", "the mended value to be written");

      await answered(c, () => c.type("\x1a"));
      await holds(c, "width = 26 # narrow", "undo to put the value back");
      await answered(c, () => c.type("\x1b[3~"));
      await until(() => !configOf(c).includes("width ="), "Delete to take the value out");
      expect(configOf(c).includes("# mine"), "the person's own words to stay");

      // The client does at once what was written.
      await answered(c, () => c.type("\x15sidebar.position"));
      await answered(c, () => c.type("\x1b[C"));
      await holds(c, 'position = "right"', "the side to be written");
      c.type("\x1b\x1b");
      await c.loses("> sidebar.position");
      const at = await c.find("Sessions");
      expect(at.x > 50, `the sidebar on the right, not at ${String(at.x)}`);
    },
  },
};
