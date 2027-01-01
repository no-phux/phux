// What a client does to panes, tabs and sessions. A probe reads the server
// back, or the pane that got the typing, before it looks at the screen: what
// the client draws around the panes is its own affair.
import {
  answered,
  cleanEnd,
  focused,
  has,
  reaches,
  ready,
  secondTab,
  split,
  width,
  type Probe,
} from "./probe.ts";
import { eventually, expect, Missed, until } from "./rig.ts";

export const PANES: Record<string, Probe> = {
  "split-right": {
    covers: ["action:split-pane", "frame:RESOURCE_SPAWNED"],
    async run(c) {
      const [first, second] = await split(c, "%");
      await width(c, first, (cols) => cols < 60, "the first pane to get narrower");
      await eventually(async () => {
        const [one, two] = [await c.server.screen(first), await c.server.screen(second)];
        expect(
          one.rows === two.rows && Math.abs(one.cols - two.cols) <= 1,
          `halves side by side, not ${one.cols}x${one.rows} and ${two.cols}x${two.rows}`,
        );
      });
      await reaches(c, "right", second, "the new pane to have the focus");
      const { cols } = await c.server.screen(first);
      await eventually(async () => {
        const [left, right] = [await c.find("ready"), await c.find("right")];
        expect(right.x > left.x + cols, "the new pane to be drawn on the right");
      });
    },
  },
  "split-below": {
    covers: ["action:split-pane"],
    async run(c) {
      const [first, second] = await split(c, '"');
      await until(async () => (await c.server.screen(first)).rows < 20, "the first pane to shrink");
      await eventually(async () => {
        const [one, two] = [await c.server.screen(first), await c.server.screen(second)];
        expect(
          one.cols === two.cols && Math.abs(one.rows - two.rows) <= 1,
          `stacked halves, not ${one.cols}x${one.rows} and ${two.cols}x${two.rows}`,
        );
      });
      await reaches(c, "below", second, "the new pane to have the focus");
    },
  },
  "focus-direction": {
    covers: ["action:focus-direction"],
    async run(c) {
      const [first, second] = await split(c, "%");
      await c.leader("h");
      await reaches(c, "left", first, "C-a h to focus the pane on the left");
      await c.leader("l");
      await reaches(c, "back", second, "C-a l to focus the pane on the right");
    },
  },
  "cycle-panes": {
    covers: ["action:next-pane", "action:previous-pane", "action:last-pane"],
    async run(c) {
      const [first, second] = await split(c, "%");
      let step = 0;
      for (const [key, want] of [
        ["o", first],
        [";", second],
        ["=", first],
      ] as const) {
        await c.leader(key);
        await reaches(c, `at-${step++}`, want, `C-a ${key} to focus the other pane`);
      }
    },
  },
  "resize-pane": {
    covers: ["action:resize-pane"],
    async run(c) {
      const [first] = await split(c, "%");
      await width(c, first, (cols) => cols < 60, "the split to be sized");
      const before = (await c.server.screen(first)).cols;
      await c.leader("H");
      await width(c, first, (cols) => cols < before, "C-a H to move the divider left");
    },
  },
  zoom: {
    covers: ["action:toggle-zoom"],
    async run(c) {
      const [, second] = await split(c, "%");
      await focused(c, "zoomed");
      await c.leader("z");
      await c.loses("ready");
      await width(c, second, (cols) => cols > 60, "the zoomed pane to get the width");
      await c.leader("z");
      await c.sees("ready", "zoomed");
    },
  },
  "kill-pane": {
    covers: ["action:kill-pane", "frame:RESOURCE_CLOSED", "overlay:ConfirmOverlay"],
    async run(c) {
      const [first] = await split(c, "%");
      await answered(c, async () => c.leader("x"));
      await has(c, 2);
      c.type("y");
      await has(c, 1);
      await width(c, first, (cols) => cols > 60, "the other pane to take the room");
      await reaches(c, "after", first, "the focus to move to it");
      await c.server.run("reopen");
      await has(c, 2);
      await width(c, first, (cols) => cols < 60, "the killed pane to be back in its split");
    },
  },
  "program-exits": {
    covers: ["frame:RESOURCE_CLOSED"],
    async run(c) {
      const [first] = await split(c, "%");
      c.line("exit");
      await width(c, first, (cols) => cols > 60, "the other pane to take the room");
      await reaches(c, "after", first, "the focus to move to it");
    },
  },
  "another-client-splits": {
    covers: ["frame:METADATA_CHANGED"],
    async run(c) {
      const first = await ready(c);
      const program = ["/bin/sh", "-c", "echo elsewhere; exec sh"];
      await c.server.run("spawn", "--split", "vertical", "--target", first, "--", ...program);
      await c.sees("ready", "elsewhere");
      await width(c, first, (cols) => cols < 60, "the panes to share the width");
    },
  },
  tabs: {
    covers: [
      "action:new-tab",
      "action:next-tab",
      "action:previous-tab",
      "action:last-tab",
      "action:select-tab",
    ],
    async run(c) {
      const first = await ready(c);
      const second = await secondTab(c);
      expect(second !== first, "the new tab to have a pane of its own");
      let step = 0;
      const keys = [
        ["n", first],
        ["p", second],
        ["t", first],
        ["1", second],
        ["0", first],
      ] as const;
      for (const [key, want] of keys) {
        await c.leader(key);
        await c.sees(want === first ? "ready" : "tab-two");
        await reaches(c, `by-${step++}`, want, `C-a ${key} to show the other tab`);
      }
    },
  },
  "close-tab": {
    covers: ["action:close-tab"],
    async run(c) {
      const first = await ready(c);
      await secondTab(c);
      await answered(c, async () => c.leader("X"));
      c.type("y");
      await has(c, 1);
      await c.sees("ready");
      await reaches(c, "after", first, "the first tab to be back");
    },
  },
  "rename-tab": {
    covers: ["action:rename-tab", "overlay:PromptOverlay", "widget:windows"],
    async run(c) {
      await ready(c);
      await c.leader(",");
      c.type("\x15");
      c.type("plumbing\r");
      await c.sees("plumbing");
      // Still there from another tab, so it is the tab's name and not typing.
      await secondTab(c);
      await c.sees("plumbing");
    },
  },
  "detach-and-return": {
    covers: ["action:detach", "frame:DETACHED", "frame:ATTACHED", "frame:ATTACH_READY"],
    async run(c) {
      const first = await ready(c);
      await c.leader("d");
      await cleanEnd(c);
      const again = await c.another();
      await again.sees("ready");
      await reaches(again, "again", first, "typing to reach the same pane");
    },
  },
  "cycle-sessions": {
    covers: ["action:next-session", "action:previous-session", "action:last-session"],
    async run(c) {
      await ready(c);
      await c.leader("N");
      await c.loses("ready");
      await c.leader(")");
      await c.sees("ready");
      await c.leader("P");
      await c.loses("ready");
    },
  },
  "pick-session": {
    covers: ["action:session-picker", "action:switch-session", "overlay:SelectList"],
    async run(c) {
      await ready(c);
      await c.server.create("other", ["/bin/sh", "-c", "echo over-here; exec sh"]);
      await c.sees("other");
      await answered(c, async () => c.leader("s"));
      await answered(c, () => c.type("other"));
      c.type("\r");
      await c.sees("over-here");
      await c.loses("ready");
    },
  },
  "new-session": {
    covers: ["action:new-session"],
    async run(c) {
      await ready(c);
      await c.leader("C");
      c.type("\x15");
      c.type("made\r");
      await until(async () => (await c.server.sessions()).includes("made"), "the new session", {
        show: c.screen,
      });
      await c.loses("ready");
    },
  },
  "rename-session": {
    covers: ["action:rename-session", "widget:session-name"],
    async run(c) {
      await ready(c);
      await c.leader("$");
      c.type("\x15");
      c.type("renamed\r");
      await until(async () => (await c.server.sessions()).includes("renamed"), "the new name", {
        show: c.screen,
      });
      c.session = "renamed";
      await c.sees("renamed");
    },
  },
  "last-pane-exits": {
    covers: ["frame:DETACHED"],
    async run(c) {
      await ready(c);
      c.line("exit");
      try {
        await c.ended(4);
      } catch (error) {
        if (!(error instanceof Missed)) throw error;
        // A client may stay to show the empty session; the prefix must then still work.
        await c.leader("d");
      }
      await cleanEnd(c);
    },
  },
};
