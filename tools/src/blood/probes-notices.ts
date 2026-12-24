// What a client says when an agent in another tab needs somebody or is done.
import { answered, ready, secondTab, type Probe } from "./probe.ts";
import { expect, until, type Client } from "./rig.ts";

type State = "working" | "blocked" | "done";

const set = async (c: Client, pane: string, state: State): Promise<void> => {
  await c.server.run("agent", "set", "--name", "wizard", "--state", state, pane);
};

/** An agent the client knows to be at work, in the tab that is not in view. */
async function elsewhere(c: Client): Promise<string> {
  const pane = await ready(c);
  await secondTab(c);
  await works(c, pane);
  return pane;
}

/** A finish or a question only counts after work that the client has seen. */
async function works(c: Client, pane: string): Promise<void> {
  await answered(c, async () => set(c, pane, "working"));
  await c.sees("wizard");
}

/** What the client wrote, taken apart: each OSC's text, and the BELs that do not end one. */
function written(c: Client): { oscs: string[]; bells: number } {
  const [plain = "", ...rest] = c.wrote().split("\x1b]");
  let bells = plain.split("\x07").length - 1;
  const oscs = rest.map((text) => {
    const [bel, st] = [text.indexOf("\x07"), text.indexOf("\x1b\\")];
    const end = bel < 0 || (st >= 0 && st < bel) ? st : bel;
    if (end < 0) return text;
    bells += text.slice(end + 1).split("\x07").length - 1;
    return text.slice(0, end);
  });
  return { oscs, bells };
}

/** The notifications sent to the terminal, by the number of their OSC. */
const notes = (c: Client, osc: number): string[] =>
  written(c).oscs.filter((text) => text.startsWith(`${osc};`));

const notified = async (c: Client, text: string, osc = 9): Promise<void> => {
  await until(() => notes(c, osc).some((note) => note.includes(text)), `OSC ${osc}: ${text}`, {
    show: c.screen,
  });
};

/** Long enough for a note to have come: one waits a second for others to join it. */
const time = async (): Promise<void> => Bun.sleep(2500);

export const NOTICES: Record<string, Probe> = {
  "agent-needs-you": {
    covers: ["config:[notifications]", "config:notifications.blocked"],
    config: '[notifications]\nterminal-protocol = "osc9"\n',
    async run(c) {
      await set(c, await elsewhere(c), "blocked");
      await notified(c, "wizard needs you");
    },
  },
  "agent-is-done": {
    covers: ["config:[notifications]", "config:notifications.done"],
    config: '[notifications]\nterminal-protocol = "osc9"\n',
    async run(c) {
      await set(c, await elsewhere(c), "done");
      await notified(c, "wizard done");
    },
  },
  "blocked-turned-off": {
    covers: ["config:notifications.blocked"],
    config: '[notifications]\nterminal-protocol = "osc9"\nblocked = false\n',
    async run(c) {
      const pane = await elsewhere(c);
      await set(c, pane, "blocked");
      await time();
      await works(c, pane);
      await set(c, pane, "done");
      await notified(c, "wizard done");
      expect(!notes(c, 9).some((note) => note.includes("needs you")), "nothing about the question");
    },
  },
  "done-turned-off": {
    covers: ["config:notifications.done"],
    config: '[notifications]\nterminal-protocol = "osc9"\ndone = false\n',
    async run(c) {
      const pane = await elsewhere(c);
      await set(c, pane, "done");
      await time();
      await works(c, pane);
      await set(c, pane, "blocked");
      await notified(c, "wizard needs you");
      expect(!notes(c, 9).some((note) => note.includes("done")), "nothing about the finish");
    },
  },
  "notify-with-a-bell": {
    covers: ["config:notifications.mode"],
    config: '[notifications]\nmode = "bell"\nterminal-protocol = "osc9"\n',
    async run(c) {
      const pane = await elsewhere(c);
      const before = written(c).bells;
      await set(c, pane, "blocked");
      await until(() => written(c).bells > before, "a bell", { show: c.screen });
      expect(notes(c, 9).length === 0, "no other notification");
    },
  },
  "notify-osc-777": {
    covers: ["config:notifications.terminal-protocol"],
    config: '[notifications]\nterminal-protocol = "osc777"\n',
    async run(c) {
      await set(c, await elsewhere(c), "blocked");
      await notified(c, "notify;wizard needs you", 777);
      expect(notes(c, 9).length === 0, "no OSC 9 as well");
    },
  },
  "notify-osc-99": {
    covers: ["config:notifications.terminal-protocol"],
    config: '[notifications]\nterminal-protocol = "osc99"\n',
    async run(c) {
      await set(c, await elsewhere(c), "blocked");
      // Its title is in base64, after its own list of settings.
      const title = Buffer.from("wizard needs you").toString("base64");
      await notified(c, `;${title}`, 99);
      expect(notes(c, 9).length === 0, "no OSC 9 as well");
    },
  },
  "quiet-in-view": {
    covers: ["config:notifications.suppress-focused"],
    config: '[notifications]\nterminal-protocol = "osc9"\n',
    async run(c) {
      const pane = await ready(c);
      await works(c, pane);
      await set(c, pane, "blocked");
      await time();
      expect(notes(c, 9).length === 0, "nothing about the pane in view");
      await works(c, pane);
      await secondTab(c);
      await set(c, pane, "done");
      await notified(c, "wizard done");
    },
  },
  "loud-in-view": {
    covers: ["config:notifications.suppress-focused"],
    config: '[notifications]\nterminal-protocol = "osc9"\nsuppress-focused = false\n',
    async run(c) {
      const pane = await ready(c);
      await works(c, pane);
      await set(c, pane, "blocked");
      await notified(c, "wizard needs you");
    },
  },
  "program-notifies": {
    covers: ["config:notifications.from-programs", "overlay:ToastOverlay"],
    config: '[notifications]\nterminal-protocol = "osc9"\n',
    async run(c) {
      const pane = await ready(c);
      await secondTab(c);
      const line = String.raw`printf '\033]9;%s is over\007' build`;
      await c.server.run("send-keys", pane, line, "Enter");
      await notified(c, "build is over");
      await c.sees("build is over");
    },
  },
  "programs-say-nothing": {
    covers: ["config:notifications.from-programs"],
    server: '[notifications]\nfrom-programs = "off"\n',
    config: '[notifications]\nterminal-protocol = "osc9"\n',
    async run(c) {
      const pane = await ready(c);
      await secondTab(c);
      const line = String.raw`printf '\033]9;%s is over\007' build; echo said`;
      await c.server.run("send-keys", pane, line, "Enter");
      await until(async () => /^said$/m.test(await c.server.text(pane)), "the program to be done");
      await time();
      // Another kind of note still comes, so notes do work.
      await works(c, pane);
      await set(c, pane, "done");
      await notified(c, "wizard done");
      expect(!c.wrote().includes("build is over"), "nothing of what the program said");
    },
  },
};
