// The settings a client reads, and what it draws around the panes.
import {
  answered,
  asked,
  focused,
  has,
  reaches,
  ready,
  secondTab,
  width,
  type Probe,
} from "./probe.ts";
import { eventually, expect, until } from "./rig.ts";

export const CONFIG: Record<string, Probe> = {
  "another-prefix": {
    covers: ["config:keybindings.prefix"],
    config: '[keybindings]\nprefix = "C-b"\n',
    async run(c) {
      await ready(c);
      c.type("\x02%");
      await has(c, 2);
    },
  },
  "bound-keys": {
    covers: ["config:[keybindings]"],
    config:
      '[keybindings.prefix-table]\n"m" = { action = "split-pane", direction = "vertical" }\n' +
      '[keybindings.global]\n"F5" = "new-tab"\n',
    async run(c) {
      await ready(c);
      await c.leader("m");
      await has(c, 2);
      c.type("\x1b[15~");
      await until(async () => (await c.server.tabs(c.session)) === 2, "F5 to open a tab", {
        show: c.screen,
      });
    },
  },
  "which-key": {
    covers: [
      "config:keybindings.which-key",
      "config:keybindings.which-key-delay-ms",
      "overlay:WhichKeyOverlay",
    ],
    async run(c) {
      await ready(c);
      expect(!(await c.screen()).includes("etach"), "no list of keys yet");
      c.type("\x01");
      await c.sees("etach");
      c.type("\x1b");
      await c.loses("etach");
    },
  },
  palette: {
    covers: ["action:command-palette", "action:show-help", "overlay:SelectList"],
    async run(c) {
      await ready(c);
      await answered(c, async () => c.leader(":"));
      await answered(c, () => c.type("split right"));
      c.type("\r");
      await has(c, 2);
    },
  },
  "bar-at-the-bottom": {
    covers: ["config:[status]", "config:status.position"],
    config: '[status]\nposition = "bottom"\n[sidebar]\nenabled = false\nrail = false\n',
    async run(c) {
      await ready(c);
      await eventually(async () => {
        const lines = await c.lines();
        expect((lines.at(-1) ?? "").includes("work"), "the session's name on the last row");
        expect(!(lines[0] ?? "").includes("work"), "nothing of the bar on the first row");
      });
    },
  },
  "sidebar-off": {
    covers: ["config:[sidebar]", "config:sidebar.enabled", "config:sidebar.rail"],
    config: "[sidebar]\nenabled = false\nrail = false\n",
    async run(c) {
      await width(c, await ready(c), (cols) => cols >= 98, "the pane to have the whole width");
    },
  },
  "new-tab-beside": {
    covers: ["config:chrome.new-tab-after-current"],
    config: "[chrome]\nnew-tab-after-current = true\n",
    async run(c) {
      const first = await ready(c);
      const last = await secondTab(c);
      await c.leader("0");
      await reaches(c, "first", first, "the first tab");
      await c.leader("c");
      await until(async () => (await c.server.tabs(c.session)) === 3, "a third tab", {
        show: c.screen,
      });
      await c.loses("first");
      const added = await focused(c, "added");
      expect(added !== first && added !== last, "a pane of its own");
      await c.leader("2");
      await reaches(c, "third", last, "the older tab in the third place");
      await c.leader("1");
      await reaches(c, "second", added, "the new tab in the second place");
    },
  },
  "icon-of-a-program": {
    covers: ["config:[[icons]]"],
    config:
      '[[icons]]\nicon = "S"\nprocess = "sleep"\n[[icons]]\nicon = "R"\ncwd = "/usr*"\n' +
      "[sidebar]\nenabled = false\nrail = false\n",
    async run(c) {
      await ready(c);
      const named = async (name: RegExp): Promise<void> => {
        await eventually(async () => {
          expect(name.test((await c.lines())[0] ?? ""), `${name}:\n${await c.screen()}`);
        });
      };
      await named(/ 0 \S\S/);
      c.line("cd /usr/bin");
      await named(/ 0 R \S/);
      // The first entry that fits, and before any the program's own.
      c.line("sleep 6");
      await named(/ 0 S \S/);
      await named(/ 0 R \S/);
      c.line(String.raw`printf '\033]1337;SetUserVar=phux_icon=%s\007' "$(printf X | base64)"`);
      await named(/ 0 X \S/);
    },
  },
  "icon-that-is-none": {
    covers: ["config:[[icons]]"],
    config: '[[icons]]\nicon = "not one"\nprocess = "sh"\n',
    async run(c) {
      // The Rust client has room for no more of it.
      await c.sees("config error:");
      await ready(c);
    },
  },
  "toggle-sidebar": {
    covers: ["action:toggle-sidebar"],
    async run(c) {
      const pane = await ready(c);
      const before = (await c.server.screen(pane)).cols;
      await c.leader("b");
      await width(c, pane, (cols) => cols !== before, "C-a b to change the room for the pane");
      await c.leader("b");
      await width(c, pane, (cols) => cols === before, "C-a b to put it back");
    },
  },
  "window-title": {
    covers: ["config:chrome.title"],
    async run(c) {
      await ready(c);
      // Between the OSC that sets a title and whatever ends it.
      const named = (): boolean =>
        ["\x1b]0;", "\x1b]2;"].some((osc) =>
          c
            .wrote()
            .split(osc)
            .slice(1)
            .some((title) => title.slice(0, 60).includes("work")),
        );
      await until(named, "the session in the title");
    },
  },
  question: {
    covers: ["action:answer-ask", "action:next-attention", "frame:EVENT"],
    async run(c) {
      const pane = await ready(c);
      await asked(c, pane);
      await answered(c, () => c.type("\x1b"));
      await reaches(c, "asked", pane, "typing to go back to the pane");
    },
  },
};
