import { expect, test } from "bun:test";
import { ActivePane, type PaneLifecycle } from "../src/active-pane.js";

test("a pane belongs only to the visible session, including idle sessions", async () => {
  const calls: string[] = [];
  const lifecycle: PaneLifecycle = {
    observeState: async (id, state) => { calls.push(`show ${id} ${state}`); },
    ask: async (id) => { calls.push(`ask ${id}`); },
    say: async (id, data) => { calls.push(`say ${id} ${data.entry.text}`); },
    deleteSession: async (id) => { calls.push(`clear ${id}`); },
    dispose: async () => { calls.push("dispose"); },
  };
  const pane = new ActivePane(lifecycle);
  pane.show("first");
  pane.status("second", "working");
  pane.ask("second");
  pane.status("first", "working");
  pane.show("second", "idle");
  const words = { provider: "opencode", schema: "phux.transcript/v1", entry: { id: "u", role: "user", text: "hi", truncated: false, final: true } } as const;
  pane.say("first", [words]);
  pane.say("second", [words]);
  pane.ask("first");
  pane.ask("second");
  pane.show(undefined);
  await pane.dispose();
  expect(calls).toEqual([
    "show first idle", "show first working", "clear first", "show second idle",
    "say second hi", "ask second", "clear second", "dispose",
  ]);
});

test("OpenCodeLifecycle coalesces superseded rapid session switches", async () => {
  const { OpenCodeLifecycle } = await import("../src/lifecycle.js");
  let releaseFirst!: () => void;
  const firstGate = new Promise<void>((resolve) => { releaseFirst = resolve; });
  let markFirstStarted!: () => void;
  const firstStarted = new Promise<void>((resolve) => { markFirstStarted = resolve; });
  const setCalls: string[] = [];
  const lifecycle = new OpenCodeLifecycle({
    target: () => "@1",
    cli: {
      agentShow: async () => ({ schema_version: 1, agents: [] }),
      agentSet: async (_target, record) => {
        setCalls.push(record.session ?? "");
        if (setCalls.length === 1) {
          markFirstStarted();
          await firstGate;
        }
        return record;
      },
      agentClear: async () => {},
    },
  });
  const pane = new ActivePane(lifecycle);
  pane.show("first");
  // Wait deterministically until "first" has entered agentSet and blocked.
  await firstStarted;
  // Rapidly flip through second (including a queued permission ask) -> third
  // while first is still running.
  pane.show("second");
  pane.ask("second");
  pane.show("third");
  releaseFirst();
  await lifecycle.settled();
  // Intermediate "second" (and its queued ask) were superseded before publishing.
  expect(setCalls).toEqual(["opencode:first", "opencode:third"]);
});
