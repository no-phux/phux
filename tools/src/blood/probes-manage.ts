// Names typed over what a prompt opens with, and which mouse reports the terminal is asked for.
import { reaches, ready, secondTab, type Probe } from "./probe.ts";
import { eventually, until, type Client } from "./rig.ts";

const F1 = "\x1bOP";

/** The last thing the client told the terminal of a mouse mode. */
async function mouse(c: Client, mode: number, on: boolean): Promise<void> {
  const text = `\x1b[?${mode}`;
  await until(
    async () => {
      const all = c.wrote();
      const at = Math.max(all.lastIndexOf(`${text}h`), all.lastIndexOf(`${text}l`));
      return at >= 0 && all.startsWith(on ? "h" : "l", at + text.length);
    },
    `mouse mode ${mode} to be ${on ? "on" : "off"}`,
    { show: c.screen },
  );
}

/** Parity takes these into its run when it next records. */
export const MANAGE: Record<string, Probe> = {
  "type-over-a-name": {
    covers: ["overlay:PromptOverlay"],
    async run(c) {
      await ready(c);
      await c.leader("$");
      c.type("fresh\r");
      await until(async () => (await c.server.sessions()).includes("fresh"), "only the new name", {
        show: c.screen,
      });
      c.session = "fresh";
    },
  },
  "leave-the-mouse": {
    covers: ["action:set-pane"],
    config: '[keybindings.global]\n"F1" = { action = "set-pane", mouse = "toggle" }',
    async run(c) {
      const first = await ready(c);
      await mouse(c, 1002, true);
      c.type(F1);
      await mouse(c, 1002, false);
      // It is that pane's choice only.
      await secondTab(c);
      await mouse(c, 1002, true);
      await c.leader("p");
      await reaches(c, "back", first, "the first tab to be back");
      await mouse(c, 1002, false);
      c.type(F1);
      await mouse(c, 1002, true);
    },
  },
  "go-to-what-printed": {
    covers: ["action:next-unseen"],
    async run(c) {
      const first = await ready(c);
      await secondTab(c);
      await c.server.run("send-keys", first, "echo from-below", "Enter");
      // The other session's shell printed its prompt before that, and the oldest comes first.
      await eventually(async () => {
        await c.leader("v");
        await until(
          async () => (await c.screen()).includes("from-below"),
          "the pane that printed",
          {
            within: 1,
            show: c.screen,
          },
        );
      });
      await reaches(c, "arrived", first, "the pane that printed");
    },
  },
  "run-in-a-popup": {
    covers: ["action:popup"],
    config: '[keybindings.global]\n"F1" = "popup"\n"F2" = "copy-pane-id"',
    async run(c) {
      await ready(c);
      c.type(F1);
      await c.sees("Shell command");
      c.type("echo in-the-box; read line; exit 3\r");
      await c.sees("in-the-box");
      // It has the keyboard, and stays after a failure until a key.
      c.type("\r");
      await Bun.sleep(300);
      await c.sees("in-the-box");
      c.type("x");
      await c.loses("in-the-box");
      await reaches(c, "beneath", "@2", "the pane beneath");
    },
  },
  "report-all-movement": {
    covers: ["frame:INPUT_MOUSE"],
    async run(c) {
      await ready(c);
      c.line("printf '\\033[?1003h'; sleep 1; printf '\\033[?1003l'");
      await mouse(c, 1003, true);
      await mouse(c, 1003, false);
      await mouse(c, 1002, true);
    },
  },
};
