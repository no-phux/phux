// Going somewhere by name: a pane, a line that was found, back to where one was; and clicking what
// covers the panes. Keys that phux ships unbound are bound by each probe's own config.
import {
  answered,
  focused,
  has,
  reaches,
  ready,
  secondTab,
  split,
  width,
  type Probe,
} from "./probe.ts";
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
      await reaches(c, "one", first, "the first pane of the first tab");
      c.type(F2);
      await reaches(c, "two", second, "its second pane");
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
      await answered(c, async () => c.leader("U"));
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
      await answered(c, async () => c.leader("x"));
      await click(c, "Cancel");
      await c.loses("Cancel");
      await has(c, 2);
      await answered(c, async () => c.leader("x"));
      await click(c, "Kill pane");
      await has(c, 1);
      // Typing before the client has let go of the pane would be lost with it.
      await width(c, first, (cols) => cols > 60, "the other pane to take the room");
      await reaches(c, "after", first, "the other pane to be left");
    },
  },
  "move-pane": {
    covers: ["action:move-pane"],
    config: bind({ F1: '"move-pane"' }),
    async run(c) {
      await ready(c);
      await secondTab(c);
      await answered(c, () => c.type(F1));
      c.type("\r");
      // By the server, not by what the screen shows of it.
      await until(async () => (await c.server.tabs(c.session)) === 1, "one tab", {
        show: c.screen,
      });
      await c.sees("ready", "tab-two");
    },
  },
  "move-to-a-session": {
    covers: ["action:move-pane", "action:move-tab-to-session"],
    config: bind({ F1: '"move-pane"', F2: '"move-tab-to-session"' }),
    async run(c) {
      await ready(c);
      await secondTab(c);
      const [first, second] = await c.server.panes(c.session);
      // A pane into a session that is made for it.
      await answered(c, () => c.type(F1));
      c.type("new sess\r");
      await c.sees("Move pane to a new session");
      c.type("api\r");
      const holds = (n: number) => async (): Promise<boolean> =>
        (await c.server.sessions()).includes("api") && (await c.server.tabs("api")) === n;
      await until(holds(1), "a tab in the new session", { show: c.screen });
      expect((await c.server.panes("api")).includes(second!), "the same pane to run on there");
      // The tab that is left into one that is there. The view stays, though nothing is left in it.
      await answered(c, () => c.type(F2));
      c.type("api\r");
      await until(holds(2), "a second tab there", { show: c.screen });
      expect((await c.server.panes("api")).includes(first!), "the first pane to run on there");
      await c.loses("ready");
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
      await reaches(c, "left", first, "the pane that is left to have the focus");
      expect((await c.server.panes(c.session)).includes(second), "the hidden program to run on");
      await answered(c, () => c.type(F2));
      await c.sees("hidden");
      await reaches(c, "back", second, "the pane to be back, with the focus");
      expect((await c.server.tabs(c.session)) === 1, "it to stand in its split, not in a new tab");
    },
  },
  "find-in-a-hidden-pane": {
    covers: ["action:close-view", "action:find-in-panes", "action:find-jump"],
    config: bind({ F1: '"close-view"', F2: '"find-in-panes"' }),
    async run(c) {
      const [first, second] = await split(c, "%");
      await focused(c, "a needle here");
      c.type(F1);
      await c.loses("a needle here");
      await reaches(c, "left", first, "the pane that is left to have the focus");
      await answered(c, () => c.type(F2));
      c.type("needle\r");
      await c.sees("a needle here", " up");
      c.type("\r");
      await c.loses(" up");
      await c.sees("a needle here");
      expect((await c.server.tabs(c.session)) === 1, "it to stand in its split, not in a new tab");
      // Copy mode has the match selected: y copies it.
      await answered(c, () => c.type("y"));
      await copies(c, "needle");
      await reaches(c, "back", second, "the pane to have the focus");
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
      await answered(c, () => c.type(F1));
      c.type("needle\r");
      await c.sees("a needle here", " up");
      c.type("\r");
      await c.loses("ready");
      await c.sees("a needle here");
      // Copy mode has the match selected: y copies it.
      await answered(c, () => c.type("y"));
      await copies(c, "needle");
      await answered(c, () => c.type("q"));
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
      await answered(c, async () => c.leader("s"));
      await answered(c, () => c.type("other"));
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
        // What is typed in the other session would reach none of these.
        await c.loses("over-here");
        step += 1;
        await reaches(c, `at-${step}`, want, `step ${step} to reach ${want}`);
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
      await answered(c, async () => c.leader("s"));
      await answered(c, () => c.type("other"));
      c.type("\r");
      await c.sees("over-here");
      await answered(c, () => c.type(F1));
      await c.leader(")");
      await c.sees("ready");
    },
  },
};
