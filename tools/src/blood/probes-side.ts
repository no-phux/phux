// The sidebar from the keyboard, and going to what wants a person and back.
import { focused, ready, secondTab, type Probe } from "./probe.ts";
import { expect } from "./rig.ts";

const F1 = "\x1bOP";

/** A question or a list opens over the panes a moment after its key. */
const settle = async (): Promise<void> => Bun.sleep(300);

export const SIDE: Record<string, Probe> = {
  "choose-in-sidebar": {
    covers: ["action:focus-sidebar", "overlay:SidebarCursor"],
    async run(c) {
      const first = await ready(c);
      await secondTab(c);
      // The cursor starts on the tab in view. The one above it is the first.
      await c.leader("e");
      await settle();
      c.type("k\r");
      await c.sees("ready");
      expect((await focused(c, "chosen")) === first, "the tab above to be shown");
    },
  },
  "filter-agents": {
    covers: ["action:agents-filter"],
    async run(c) {
      const pane = await ready(c);
      await c.server.run("agent", "set", "--name", "wizard", "--state", "working", pane);
      await c.sees("wizard");
      // All of them, this session's, those that need a person.
      await c.leader("a");
      await settle();
      await c.sees("wizard");
      await c.leader("a");
      await c.sees("none need you");
      await c.leader("a");
      await c.loses("none need you");
    },
  },
  "return-from-a-question": {
    covers: ["action:next-attention", "action:return-from-attention"],
    async run(c) {
      const first = await ready(c);
      const second = await secondTab(c);
      await c.server.run("ask", first, "--suggest", "yes", "Paint it?");
      await settle();
      await c.leader("q");
      await c.sees("Paint it?", "yes");
      c.type("\x1b");
      await settle();
      expect((await focused(c, "asked")) === first, "the pane that asks");
      await c.leader("Q");
      await settle();
      expect((await focused(c, "back")) === second, "the pane it was opened from");
    },
  },
  "jump-to-a-line": {
    covers: ["action:find-jump"],
    config:
      '[keybindings.global]\n"F1" = { action = "find-jump", resource = "@2", text = "needle", nth = 1 }',
    seed: "echo ready; echo needle-old; seq 200; echo needle-new; exec sh",
    async run(c) {
      const first = await ready(c);
      expect(first === "@2", `the first pane to be @2, not ${first}`);
      await secondTab(c);
      c.type(F1);
      await c.sees("needle-old");
    },
  },
};
