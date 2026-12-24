// The sidebar from the keyboard, and going to what wants a person and back.
import { answered, asked, reaches, ready, secondTab, type Probe } from "./probe.ts";
import { eventually, expect, type Client } from "./rig.ts";
import { setServerMetadata } from "./server-metadata.ts";

const F1 = "\x1bOP";

/** The sessions as the sidebar lists them, out of `names`. */
async function listed(c: Client, names: readonly string[]): Promise<string> {
  const rows = (await c.lines()).map((line) => line.slice(0, 20));
  const found = rows.map((row) => names.find((name) => row.includes(name)));
  return found.filter((name) => name !== undefined).join(" ");
}

/** Waits for the sidebar to list exactly `want`. */
async function lists(c: Client, want: string): Promise<void> {
  await eventually(async () => {
    const now = await listed(c, want.split(" "));
    expect(now === want, `${want}, not ${now}:\n${await c.screen()}`);
  });
}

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
  "session-used-last-on-top": {
    covers: ["config:sidebar.recent-first"],
    config: "[sidebar]\nrecent-first = true\n",
    async run(c) {
      await ready(c);
      // Nobody has been in these.
      await c.server.create("aardvark");
      await c.server.create("zebra");
      await lists(c, "work aardvark zebra");
      await c.leader("s");
      c.type("zebra\r");
      await lists(c, "zebra work aardvark");
    },
  },
  "sessions-in-the-order-dragged": {
    covers: ["config:[sidebar]"],
    async run(c) {
      await ready(c);
      for (const name of ["aardvark", "zebra"]) await c.server.create(name);
      await lists(c, "work aardvark zebra");
      const { sessions } = (await c.server.json("ls", "--json")) as {
        sessions: { name: string; key: string }[];
      };
      const order = ["zebra", "work"].map((name) => sessions.find((s) => s.name === name)?.key);
      await setServerMetadata(
        `${c.server.folder}/s`,
        "phux.session-order/v1",
        JSON.stringify(order),
      );
      await lists(c, "zebra work aardvark");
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
