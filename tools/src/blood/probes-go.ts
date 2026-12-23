// Going somewhere by name: a pane, a line that was found, back to where one was; and clicking what
// covers the panes. Keys that phux ships unbound are bound by each probe's own config.
import { focused, has, ready, secondTab, split, width, type Probe } from "./probe.ts";
import { expect, until, type Client } from "./rig.ts";

const F1 = "\x1bOP";
const F2 = "\x1bOQ";

const bind = (rows: Record<string, string>): string =>
  [
    "[keybindings.global]",
    ...Object.entries(rows).map(([key, action]) => `"${key}" = ${action}`),
  ].join("\n");

/** What the client put on the clipboard, oldest first. */
const clips = (c: Client): string[] =>
  // oxlint-disable-next-line no-control-regex
  [...c.wrote().matchAll(/\x1b\]52;[a-z]*;([A-Za-z0-9+/=]+)(?:\x07|\x1b\\)/g)].map((found) =>
    Buffer.from(found[1] ?? "", "base64").toString(),
  );

const copies = async (c: Client, text: string): Promise<void> => {
  await until(() => clips(c).includes(text), `${text} on the clipboard`, { show: c.screen });
};

/** Clicks the last place `text` is drawn. */
async function click(c: Client, text: string): Promise<void> {
  const { x, y } = await c.find(text);
  c.type(`\x1b[<0;${x + 2};${y + 1}M\x1b[<0;${x + 2};${y + 1}m`);
}

/** A list or a dialog opens over the panes a moment after its key. */
const settle = async (): Promise<void> => Bun.sleep(500);

const OVER_HERE = ["/bin/sh", "-c", "echo over-here; exec sh"];

export const GO: Record<string, Probe> = {
  "focus-pane": {
    covers: ["action:focus-pane"],
    config: bind({
      F1: '{ action = "focus-pane", tab = 0, pane = 0 }',
      F2: '{ action = "focus-pane", tab = 0, pane = 1 }',
    }),
    async run(c) {
      const [first, second] = await split(c, "%");
      await secondTab(c);
      c.type(F1);
      await c.sees("ready");
      expect((await focused(c, "one")) === first, "the first pane of the first tab");
      c.type(F2);
      await Bun.sleep(200);
      expect((await focused(c, "two")) === second, "its second pane");
    },
  },
  "copy-pane-address": {
    covers: ["action:copy-pane-link", "action:copy-pane-id"],
    config: bind({ F1: '"copy-pane-link"', F2: '"copy-pane-id"' }),
    async run(c) {
      const pane = await ready(c);
      c.type(F1);
      await copies(c, `phux://pane/${pane}`);
      c.type(F2);
      await copies(c, pane);
    },
  },
  "click-menu-row": {
    covers: ["overlay:SelectList"],
    seed: "echo https://a.example/one https://b.example/two; exec sh",
    async run(c) {
      await ready(c);
      await c.leader("U");
      await settle();
      // The newest link is first, so this is not the row that Enter takes.
      await click(c, "https://a.example/one");
      await copies(c, "https://a.example/one");
      expect(!clips(c).includes("https://b.example/two"), "only the row clicked");
    },
  },
  "click-dialog-button": {
    covers: ["overlay:ConfirmOverlay"],
    async run(c) {
      const [first] = await split(c, "%");
      await c.leader("x");
      await settle();
      await click(c, "Cancel");
      await c.loses("Cancel");
      await has(c, 2);
      await c.leader("x");
      await settle();
      await click(c, "Kill pane");
      await has(c, 1);
      // Typing before the client has let go of the pane would be lost with it.
      await width(c, first, (cols) => cols > 60, "the other pane to take the room");
      expect((await focused(c, "after")) === first, "the other pane to be left");
    },
  },
  "move-pane": {
    covers: ["action:move-pane"],
    config: bind({ F1: '"move-pane"' }),
    async run(c) {
      await ready(c);
      await secondTab(c);
      c.type(F1);
      await settle();
      c.type("\r");
      // Not by the panes' widths: the Rust UI leaves the one beside at its old size on the server.
      await until(async () => (await c.server.tabs(c.session)) === 1, "one tab", {
        show: c.screen,
      });
      await c.sees("ready", "tab-two");
    },
  },
  "hide-and-reopen": {
    covers: ["action:close-view", "action:reopen-views"],
    config: bind({ F1: '"close-view"', F2: '"reopen-views"' }),
    async run(c) {
      const [first, second] = await split(c, "%");
      await focused(c, "hidden");
      c.type(F1);
      await c.loses("hidden");
      expect((await focused(c, "left")) === first, "the pane that is left to have the focus");
      expect((await c.server.panes(c.session)).includes(second), "the hidden program to run on");
      c.type(F2);
      await c.sees("hidden");
      expect((await focused(c, "back")) === second, "the pane to be back, with the focus");
    },
  },
  "find-in-another-session": {
    covers: ["action:find-in-panes", "action:find-jump"],
    config: bind({ F1: '"find-in-panes"' }),
    async run(c) {
      await ready(c);
      const program = ["/bin/sh", "-c", "echo a needle here; exec sh"];
      const pane = await c.server.create("other", program);
      await c.sees("other");
      c.type(F1);
      await settle();
      c.type("needle\r");
      await c.sees("a needle here", " up");
      c.type("\r");
      await c.loses("ready");
      await c.sees("a needle here");
      // Copy mode has the match selected: y copies it.
      await settle();
      c.type("y");
      await copies(c, "needle");
      c.type("q");
      await Bun.sleep(300);
      c.session = "other";
      c.line("echo there");
      await until(async () => (await c.server.text(pane)).includes("there"), "typing to reach it", {
        show: c.screen,
      });
    },
  },
  "search-without-a-match": {
    covers: ["action:copy-mode"],
    async run(c) {
      await ready(c);
      await c.leader("[");
      c.type("/nowhere-to-be-seen\r");
      await c.sees("no match");
    },
  },
  "back-and-forward": {
    covers: ["action:navigate-back", "action:navigate-forward"],
    config: bind({ F1: '"navigate-back"', F2: '"navigate-forward"' }),
    async run(c) {
      const [first, second] = await split(c, "%");
      const third = await secondTab(c);
      await c.server.create("other", OVER_HERE);
      await c.sees("other");
      await c.leader("s");
      await settle();
      c.type("other");
      await settle();
      c.type("\r");
      await c.sees("over-here");
      let step = 0;
      for (const [key, want] of [
        [F1, third],
        [F1, second],
        [F1, first],
        [F2, second],
        [F2, third],
      ] as const) {
        c.type(key);
        await Bun.sleep(1200);
        step += 1;
        expect((await focused(c, `at-${step}`)) === want, `step ${step} to reach ${want}`);
      }
      c.type(F2);
      await c.sees("over-here");
    },
  },
  "session-before-a-reload": {
    covers: ["action:last-session", "action:reload-config"],
    config: bind({ F1: '"reload-config"' }),
    async run(c) {
      await ready(c);
      await c.server.create("other", OVER_HERE);
      await c.sees("other");
      await c.leader("s");
      await settle();
      c.type("other");
      await settle();
      c.type("\r");
      await c.sees("over-here");
      c.type(F1);
      await Bun.sleep(800);
      await c.leader(")");
      await c.sees("ready");
    },
  },
};
