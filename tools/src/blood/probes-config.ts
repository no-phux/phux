// The settings a client reads, and what it draws around the panes.
import { focused, has, ready, width, type Probe } from "./probe.ts";
import { expect, until } from "./rig.ts";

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
      await c.leader(":");
      await Bun.sleep(300);
      c.type("split right");
      await Bun.sleep(500);
      c.type("\r");
      await has(c, 2);
    },
  },
  "bar-at-the-bottom": {
    covers: ["config:[status]", "config:status.position"],
    config: '[status]\nposition = "bottom"\n[sidebar]\nenabled = false\nrail = false\n',
    async run(c) {
      await ready(c);
      const lines = await c.lines();
      expect((lines.at(-1) ?? "").includes("work"), "the session's name on the last row");
      expect(!(lines[0] ?? "").includes("work"), "nothing of the bar on the first row");
    },
  },
  "sidebar-off": {
    covers: ["config:[sidebar]", "config:sidebar.enabled", "config:sidebar.rail"],
    config: "[sidebar]\nenabled = false\nrail = false\n",
    async run(c) {
      await width(c, await ready(c), (cols) => cols >= 98, "the pane to have the whole width");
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
      await c.server.run("ask", pane, "--suggest", "yes", "--suggest", "no", "Paint it?");
      await Bun.sleep(300);
      await c.leader("q");
      await c.sees("Paint it?", "yes");
      c.type("\x1b");
      await Bun.sleep(200);
      expect((await focused(c, "asked")) === pane, "typing to go back to the pane");
    },
  },
};
