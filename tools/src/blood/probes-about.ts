// The actions about phux itself: what it can do, how its plugins are, and what went wrong.
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { ready, type Probe } from "./probe.ts";
import { expect, until } from "./rig.ts";

const F1 = "\x1bOP";
const bound = (action: string): string => `[keybindings.global]\n"F1" = ${action}\n`;

/** Parity takes these into its run when it next records. */
export const ABOUT: Record<string, Probe> = {
  "getting-started": {
    covers: ["action:getting-started"],
    config: bound('"getting-started"'),
    async run(c) {
      await ready(c);
      // The first attach shows it by itself.
      const hint = "This session stays alive";
      if ((await c.screen()).includes(hint)) c.type("\x1b");
      await c.loses(hint);
      c.type(F1);
      await c.sees("Your session is live", hint, "commands");
    },
  },
  "extension-health": {
    covers: ["action:extension-health"],
    config: `${bound('"extension-health"')}\n[[plugins]]\nmanifest = "/nowhere/wizardry.toml"\nenabled = true\n`,
    async run(c) {
      await ready(c);
      c.type(F1);
      await c.sees("wizardry");
    },
  },
  "report-bug": {
    covers: ["action:report-bug"],
    config: bound('{ action = "report-bug", note = "it hangs" }'),
    async run(c) {
      const pane = await ready(c);
      await c.resize(100, 20);
      c.line("seq 200 | sed s/^/gone-/; printf '\\033[?1000h'");
      await c.sees("gone-200");
      c.type(F1);
      await c.sees("Bug report", "Saved; path copied:");
      const folder = join(c.glass.folder, "state/phux/reports");
      const made = readdirSync(folder).filter((name) => name.startsWith("r-"));
      expect(made.length === 1, `one report, not ${made.join(" ")}`);
      const path = join(folder, made[0] ?? "");
      const copied = Buffer.from(path).toString("base64");
      await until(() => c.wrote().includes(copied), "the path on the clipboard");
      const meta: unknown = JSON.parse(readFileSync(join(path, "meta.json"), "utf8"));
      expect(typeof meta === "object" && meta !== null, "an object");
      for (const [key, want] of Object.entries({
        note: "it hangs",
        session: c.session,
        pane,
        window: 0,
        viewport: { cols: 100, rows: 20 },
        alt_screen: false,
        mouse_tracking: true,
      })) {
        const got: unknown = Reflect.get(Object(meta), key);
        expect(
          Bun.deepEquals(got, want),
          `${key} to be ${JSON.stringify(want)}, not ${JSON.stringify(got)}`,
        );
      }
      const screen = readFileSync(join(path, "screen.txt"), "utf8");
      expect(screen.includes("gone-1\n") && screen.includes("gone-200"), "all of the pane's text");
    },
  },
  "mark-a-recording": {
    covers: ["action:rec-mark"],
    config: bound('{ action = "rec-mark", label = "here" }'),
    async run(c) {
      await ready(c);
      const file = join(c.folder, "a.cast");
      const recorded = c.glass.run("rec", c.name, "-o", file, "--duration", "6");
      const marks = (): string[] => {
        const text = readFileSync(file, "utf8");
        return text.split("\n").filter((line) => line.includes(', "m", '));
      };
      await Bun.sleep(3000);
      c.type(F1);
      await recorded;
      expect(marks().length === 1 && marks()[0]?.includes('"here"') === true, "one mark");
    },
  },
};
