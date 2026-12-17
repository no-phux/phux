import assert from "node:assert/strict";
import test from "node:test";

import type { AgentSettledEvent, ExtensionAPI } from "@earendil-works/pi-coding-agent";
import { registerPhuxLifecycle, type PhuxLifecycleOptions } from "../src/lifecycle.js";
import type { AgentPane } from "../src/schemas.js";
import { PhuxTargetStore } from "../src/target-store.js";
import { FakeAdapter, FakeTimers, projection } from "./lifecycle-fixture.js";

/**
 * A Pi host whose inventory holds the one projected pane. `selected` picks a
 * control target before the lifecycle registers; `fire` delivers a Pi event.
 */
async function hostedPi(
  options: Omit<PhuxLifecycleOptions, "cli" | "timers">,
  selected?: (pane: AgentPane) => AgentPane,
) {
  const timers = new FakeTimers();
  const adapter = new FakeAdapter();
  const handlers = new Map<string, (event: unknown, ctx: unknown) => unknown>();
  const pi = {
    on: (name: string, handler: (event: unknown, ctx: unknown) => unknown) => handlers.set(name, handler),
  } as unknown as ExtensionAPI;
  const pane = projection(null).agents[0] as AgentPane;
  const store = new PhuxTargetStore({ appendEntry: () => {} }, { agentList: async () => ({ agents: [pane] }) });
  await store.refresh();
  if (selected !== undefined) store.select(selected(pane));
  const { lifecycle } = registerPhuxLifecycle(pi, store, { cli: adapter, timers, ...options });
  const ctx = { sessionManager: { getSessionId: () => "session-1" } };
  const fire = (name: string, event: unknown = {}): unknown => handlers.get(name)?.(event, ctx);
  return { timers, adapter, pane, store, lifecycle, fire };
}

test("per-turn events emit on the AgentSession stream and never rewrite identity", async () => {
  const { timers, adapter, pane, store, lifecycle, fire } = await hostedPi(
    { hostTerminal: "3" },
    (pane) => ({ ...pane, terminal: "@4", session: "other", window: "window-1" }),
  );

  fire("session_start", { type: "session_start", reason: "startup" });
  timers.runAll();
  await lifecycle.settled();
  const afterStart = adapter.sets.length;
  assert.equal(afterStart, 1, "session start declares identity once");
  assert.equal(adapter.sets.at(-1)?.record.state, undefined);
  assert.equal(adapter.opens.length, 1);
  assert.equal(adapter.sets[0]?.target, "@3", "identity belongs to host, not selected @4");
  assert.equal(adapter.opens[0]?.target, "@3");
  store.select({ ...pane, terminal: "@5" });
  timers.runAll();
  await lifecycle.settled();
  assert.equal(adapter.opens.length, 1, "control selection must not rebind AgentSession");

  fire("agent_start", { type: "agent_start" });
  fire("project_trust", { type: "project_trust", cwd: "/repo" });
  fire("agent_settled", { type: "agent_settled", aborted: false } satisfies AgentSettledEvent);
  await lifecycle.settled();

  assert.equal(adapter.sets.length, afterStart, "a turn must not rewrite the identity record");
  assert.deepEqual(adapter.emits.map((entry) => entry.type), [
    "session_start",
    "prompt",
    "ask",
    "stop",
  ]);
  assert.equal(adapter.emits.every((entry) => entry.target === "@99"), true);
  assert.equal(adapter.emits.find((entry) => entry.type === "ask")?.data?.kind, "trust");
  assert.equal(adapter.sets.at(-1)?.record.state, undefined);

  await Promise.resolve(fire("session_shutdown", { type: "session_shutdown", reason: "reload" }));
  const writesAtShutdown = adapter.sets.length;
  store.select({ ...pane, terminal: "@4", session: "other", window: "window-1" });
  timers.runAll();
  await lifecycle.settled();
  assert.equal(adapter.sets.length, writesAtShutdown, "control changes never write identity");
  assert.equal(adapter.clears.length, 0, "reload preserves the hosting declaration");
  assert.equal(adapter.sessionCloses.length, 0, "reload preserves AgentSession");
});

test("Pi 1.1 settled events preserve cancellation metadata without rewriting identity", async () => {
  const { timers, adapter, lifecycle, fire } = await hostedPi({ hostTerminal: "3" });
  fire("session_start", { reason: "startup" });
  timers.runAll();
  await lifecycle.settled();

  for (const aborted of [false, true]) {
    fire("agent_start", { type: "agent_start" });
    fire("agent_settled", { type: "agent_settled", aborted } satisfies AgentSettledEvent);
  }
  await lifecycle.settled();
  assert.deepEqual(adapter.emits.filter((entry) => entry.type === "stop"), [
    { target: "@99", type: "stop", data: { aborted: false } },
    { target: "@99", type: "stop", data: { aborted: true } },
  ]);
  assert.equal(adapter.sets.length, 1, "completion and cancellation must not rewrite identity");
  assert.equal(adapter.sets[0]?.record.state, undefined);
  assert.equal(adapter.sessionCloses.length, 0, "cancellation settles a run, not the native session");
});

test("hosting identity never falls back to selected control target", async () => {
  for (const hostTerminal of [undefined, "", "all", "@999"]) {
    const { timers, adapter, lifecycle, fire } = await hostedPi(
      hostTerminal === undefined ? {} : { hostTerminal },
      (pane) => pane,
    );
    fire("session_start", { reason: "startup" });
    timers.runAll();
    fire("agent_start");
    await lifecycle.settled();
    await fire("session_shutdown", { reason: "quit" });
    assert.deepEqual(adapter.sets, []);
    assert.deepEqual(adapter.opens, []);
    assert.deepEqual(adapter.emits, []);
    assert.deepEqual(adapter.clears, []);
  }
});

test("hosting identity works with no selected control target and quits on its own pane", async () => {
  const { timers, adapter, store, lifecycle, fire } = await hostedPi({ hostTerminal: "@3" });
  fire("session_start", { reason: "startup" });
  timers.runAll();
  await lifecycle.settled();
  assert.equal(store.snapshot.selection, null);
  assert.equal(adapter.sets[0]?.target, "@3");
  await fire("session_shutdown", { reason: "quit" });
  assert.deepEqual(adapter.clears, ["@3"]);
  assert.deepEqual(adapter.sessionCloses, ["@99"]);
});

test("transcript entries ride provider_raw beside the typed records, and transcript:false silences them", async () => {
  for (const enabled of [true, false]) {
    const { timers, adapter, lifecycle, fire } = await hostedPi({
      hostTerminal: "3", ...(enabled ? {} : { transcript: false }),
    });
    fire("session_start", { reason: "startup" });
    timers.runAll();
    fire("agent_start");
    fire("message_end", { message: { role: "user", content: "hi", timestamp: 1 } });
    fire("tool_execution_start", { toolCallId: "c1", toolName: "bash", args: { command: "ls" } });
    fire("tool_execution_end", { toolCallId: "c1", toolName: "bash", isError: false, result: { content: [] } });
    fire("message_end", { message: { role: "assistant", content: [{ type: "text", text: "ok" }], timestamp: 2 } });
    fire("agent_settled", { type: "agent_settled", aborted: false } satisfies AgentSettledEvent);
    await lifecycle.settled();

    const summary = adapter.emits.map((emit) => {
      if (emit.type !== "provider_raw") return emit.type;
      const entry = emit.data?.entry as { id: string; final: boolean };
      assert.equal(emit.data?.schema, "phux.transcript/v1");
      assert.equal(emit.data?.provider, "pi");
      return `raw:${entry.id}:${entry.final ? "final" : "partial"}`;
    });
    assert.deepEqual(summary, enabled
      ? ["session_start", "prompt", "raw:user-1:final", "tool_start", "raw:c1:partial", "tool_end",
        "raw:c1:final", "raw:assistant-2:final", "stop"]
      : ["session_start", "prompt", "tool_start", "tool_end", "stop"]);
  }
});
