// The actions about phux itself: what it can do, how its plugins are, and what went wrong.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { ready, type Probe } from "./probe.ts";
import { install } from "./probes-fork.ts";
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
    config: `${bound('"extension-health"')}"F2" = "reload-config"\n`,
    async run(c) {
      await ready(c);
      install(c);
      c.type("\x1bOQ");
      // The Rust client does not say that it has.
      await Bun.sleep(500);
      c.type(F1);
      await c.sees("test.fork");
    },
  },
  "report-bug": {
    covers: ["action:report-bug"],
    config: bound('{ action = "report-bug", note = "it hangs" }'),
    async run(c) {
      const pane = await ready(c);
      await c.resize(100, 20);
      c.line("printf '\\033[?1000h'; seq 200 | sed s/^/gone-/");
      await c.sees("gone-200");
      c.type(F1);
      await c.sees("Bug report", "Saved; path copied:");
      const copy = /\]52;c;([A-Za-z0-9+/=]+)/;
      const copied = await until(() => copy.exec(c.wrote())?.[1], "the path on the clipboard");
      const path = Buffer.from(copied, "base64").toString();
      expect(existsSync(path), `a report at ${path}`);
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
      // Where a recorder that runs listens, by its process id.
      const marks = join(c.glass.folder, "run/phux-rec-marks");
      mkdirSync(marks, { recursive: true });
      const inbox = join(marks, `${String(process.pid)}.marks`);
      writeFileSync(inbox, "");
      c.type(F1);
      await until(() => readFileSync(inbox, "utf8") === "here\n", "the mark");
    },
  },
};
