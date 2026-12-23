// The sidebar from the keyboard, and going to what wants a person and back.
import { answered, asked, reaches, ready, secondTab, type Probe } from "./probe.ts";
import { expect } from "./rig.ts";

const F1 = "\x1bOP";

export const SIDE: Record<string, Probe> = {
  "choose-in-sidebar": {
    covers: ["action:focus-sidebar", "overlay:SidebarCursor"],
    async run(c) {
      const first = await ready(c);
      await secondTab(c);
      // The cursor starts on the tab in view. The one above it is the first.
      await answered(c, async () => c.leader("e"));
      c.type("k\r");
      await c.sees("ready");
      await reaches(c, "chosen", first, "the tab above to be shown");
    },
  },
  "filter-agents": {
    covers: ["action:agents-filter"],
    async run(c) {
      const pane = await ready(c);
      await c.server.run("agent", "set", "--name", "wizard", "--state", "working", pane);
      await c.sees("wizard");
      // All of them, this session's, those that need a person.
      await answered(c, async () => c.leader("a"));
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
      await asked(c, first);
      await answered(c, () => c.type("\x1b"));
      await reaches(c, "asked", first, "the pane that asks");
      await c.leader("Q");
      await reaches(c, "back", second, "the pane it was opened from");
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
