import assert from "node:assert/strict";
import test from "node:test";

import { PhuxLifecycle, PhuxLifecycleShutdownError, type PhuxLifecycleAdapter } from "../src/lifecycle.js";
import type { AgentRecord } from "../src/schemas.js";
import { FakeAdapter, FakeTimers, projection, target, targetB } from "./lifecycle-fixture.js";

async function flush(): Promise<void> {
  await Promise.resolve();
  await Promise.resolve();
}

test("overlapping generations are serialized and end at the newest state", async () => {
  const timers = new FakeTimers();
  const calls: AgentRecord[] = [];
  let releaseFirst: (() => void) | undefined;
  const first = new Promise<void>((resolve) => { releaseFirst = resolve; });
  const adapter: PhuxLifecycleAdapter = {
    agentShow: async () => projection(null),
    agentClear: async () => {},
    agentSet: async (_selector, record) => {
      calls.push(record);
      if (calls.length === 1) await first;
      return record;
    },
  };
  const lifecycle = new PhuxLifecycle({ cli: adapter, timers, debounceMs: 5 });

  lifecycle.start("session-1", target);
  timers.runAll();
  await flush();
  assert.equal(calls.length, 1);

  lifecycle.setTarget(targetB);
  timers.runAll();
  await flush();
  assert.equal(calls.length, 1, "the second write waits for the first");
  releaseFirst?.();
  await lifecycle.settled();

  assert.equal(calls.length, 2);
  assert.deepEqual(calls[1], {
    name: "pi",
    kind: "pi",
    session: "pi:session-1",
  });
});

/**
 * phux-w7z2.38. A declared `state` outranks the server's derivation for the
 * record's whole lifetime (docs/spec/L3.md 3.7, ADR-0046 point 8), so reporting
 * one here stood `rules/pi.toml` down on every pane running this extension.
 *
 * The write count is half the assertion. Writing identity on every turn would
 * be equally wrong: SET_METADATA replaces the record wholesale, so each write
 * carries `state: "unknown"` and clobbers the derived state, publishing a
 * `working -> unknown` edge that `phux agent wait` reads as the agent departing
 * (phux-w7z2.37).
 */
test("the record is identity only, and only owner or target changes write it", async () => {
  const timers = new FakeTimers();
  const adapter = new FakeAdapter();
  const lifecycle = new PhuxLifecycle({ cli: adapter, timers });

  lifecycle.start("session-1", target);
  timers.runAll();
  await lifecycle.settled();
  assert.equal(adapter.sets.length, 1, "one write for the session");
  assert.equal(adapter.opens.length, 1, "one AgentSession open for the pane");

  for (const record of adapter.sets.map((entry) => entry.record)) {
    assert.equal(record.state, undefined, "a declared state stands the detector down");
    assert.equal(record.attention, undefined, "attention derives from state");
  }

  // Re-declaring the same identity must not produce a second write: the
  // reconciler compares bindings, and identity is the whole binding now.
  lifecycle.setTarget(target);
  timers.runAll();
  await lifecycle.settled();
  assert.equal(adapter.sets.length, 1, "an unchanged target must not rewrite");

  // A real target change is the one thing that does write again.
  lifecycle.setTarget(targetB);
  timers.runAll();
  await lifecycle.settled();
  assert.equal(adapter.sets.length, 2, "a moved pane needs the record on the new one");
  assert.equal(adapter.sets[1]?.record.state, undefined);
});

test("phux failures stay best-effort and a later transition retries", async () => {
  const timers = new FakeTimers();
  const adapter = new FakeAdapter();
  adapter.failSet = true;
  const errors: unknown[] = [];
  const lifecycle = new PhuxLifecycle({ cli: adapter, timers, onError: (error) => errors.push(error) });

  lifecycle.start("session-1", target);
  timers.runAll();
  await lifecycle.settled();
  assert.equal(errors.length, 1);

  adapter.failSet = false;
  lifecycle.setTarget(targetB);
  timers.runAll();
  await lifecycle.settled();
  assert.equal(adapter.sets.length, 2);
  assert.equal(adapter.record?.session, "pi:session-1");
});

test("every lifecycle CLI command receives the configured local timeout and signal", async () => {
  const timers = new FakeTimers();
  const adapter = new FakeAdapter();
  const lifecycle = new PhuxLifecycle({ cli: adapter, timers, timeoutMs: 321 });
  lifecycle.start("session-1", target);
  timers.runAll();
  await lifecycle.settled();
  await lifecycle.shutdown();

  assert.ok(adapter.commandOptions.length >= 3);
  assert.ok(adapter.commandOptions.every((options) => options.timeoutMs === 321));
  assert.ok(adapter.commandOptions.every((options) => options.signal instanceof AbortSignal));
});

test("shutdown aborts a hanging command and returns at its bounded deadline", async () => {
  const timers = new FakeTimers();
  const errors: unknown[] = [];
  let commandSignal: AbortSignal | undefined;
  const never = new Promise<AgentRecord>(() => {});
  const adapter: PhuxLifecycleAdapter = {
    agentShow: async () => projection(null),
    agentClear: async () => {},
    agentSet: async (_selector, _record, options) => {
      commandSignal = options.signal;
      return never;
    },
  };
  const lifecycle = new PhuxLifecycle({
    cli: adapter,
    timers,
    timeoutMs: 50,
    onError: (error) => errors.push(error),
  });
  lifecycle.start("session-1", target);
  timers.runAll();
  await flush();

  const shutdown = lifecycle.shutdown();
  assert.equal(commandSignal?.aborted, true);
  timers.runAll();
  await shutdown;

  assert.ok(errors.some((error) => error instanceof PhuxLifecycleShutdownError));
});

test("partial foreign provenance is released so a target switch can continue", async () => {
  const timers = new FakeTimers();
  const order: string[] = [];
  const adapter: PhuxLifecycleAdapter = {
    agentSet: async (selector, record) => {
      order.push(`set:${selector}`);
      return record;
    },
    agentShow: async () => {
      order.push("show:@3");
      const base = projection(null);
      const pane = base.agents[0];
      assert.ok(pane !== undefined);
      return {
        schema_version: 1,
        agents: [{
          ...pane,
          sources: [{
            kind: "agent_record",
            signal: "phux.agent/v1 metadata record",
            confidence: 0.98,
            observed: JSON.stringify({ name: "pi", kind: "pi" }),
          }],
        }],
      };
    },
    agentClear: async (selector) => {
      order.push(`clear:${selector}`);
    },
  };
  const lifecycle = new PhuxLifecycle({ cli: adapter, timers });
  lifecycle.start("session-1", target);
  timers.runAll();
  await lifecycle.settled();

  lifecycle.setTarget(targetB);
  timers.runAll();
  await lifecycle.settled();

  assert.deepEqual(order, ["show:@3", "set:@3", "show:@3", "show:@3", "set:@4"]);
});

test("shutdown reads provenance and does not clear another owner's record", async () => {
  const timers = new FakeTimers();
  const adapter = new FakeAdapter();
  const lifecycle = new PhuxLifecycle({ cli: adapter, timers });
  lifecycle.start("ours", target);
  timers.runAll();
  await lifecycle.settled();
  adapter.record = {
    name: "pi",
    kind: "pi",
    state: "idle",
    attention: "low",
    session: "pi:someone-else",
  };

  await lifecycle.shutdown();

  assert.deepEqual(adapter.shows, ["@3", "@3"]);
  assert.deepEqual(adapter.clears, []);
});

test("a name that a person gave stays when Pi comes, reloads and goes", async () => {
  const adapter = new FakeAdapter();
  const named = { name: "reviewer", attention: "high" } as const;
  const ours = { ...named, kind: "pi", session: "pi:ours" };
  // An agent of another kind was killed in the pane.
  adapter.record = { ...named, kind: "claude", session: "gone" };
  for (const reload of [false, true]) {
    const timers = new FakeTimers();
    const lifecycle = new PhuxLifecycle({ cli: adapter, timers });
    lifecycle.start("ours", target, reload);
    timers.runAll();
    await lifecycle.settled();
    assert.deepEqual(adapter.record, ours);
    await lifecycle.shutdown(!reload);
    // Named once more, which replaces the whole record.
    if (!reload) adapter.record = named;
  }
  assert.deepEqual(adapter.record, named);
  assert.deepEqual(adapter.clears, []);
});

async function failedOpen(): Promise<{ adapter: FakeAdapter; lifecycle: PhuxLifecycle }> {
  const timers = new FakeTimers();
  const adapter = new FakeAdapter();
  adapter.failOpen = new Error("lost response");
  const lifecycle = new PhuxLifecycle({ cli: adapter, timers });
  lifecycle.start("ours", target);
  timers.runAll();
  await lifecycle.settled();
  assert.equal(adapter.opens.length, 1);
  return { adapter, lifecycle };
}

test("a prompt repairs a transient open failure once for the verified host", async () => {
  const { adapter, lifecycle } = await failedOpen();
  adapter.failOpen = null;
  lifecycle.emit("prompt");
  lifecycle.emit("prompt");
  await lifecycle.settled();
  assert.deepEqual(adapter.opens.map((open) => open.target), ["@3", "@3"]);
  assert.deepEqual(adapter.emits.map((event) => event.type), ["session_start", "prompt", "prompt"]);
});

test("a lost open response adopts the existing child instead of duplicating it", async () => {
  const { adapter, lifecycle } = await failedOpen();
  adapter.sessionIdentity = { resource: "@71", provider: "pi", native_id: "ours" };
  lifecycle.emit("prompt");
  await lifecycle.settled();
  assert.equal(adapter.opens.length, 1);
  assert.deepEqual(adapter.emits, [{ target: "@71", type: "prompt" }]);
});

test("open recovery is bounded and never writes through a lost declaration", async () => {
  for (const owned of [false, true]) {
    const { adapter, lifecycle } = await failedOpen();
    if (!owned) adapter.record = null;
    lifecycle.emit("prompt");
    lifecycle.emit("prompt");
    await lifecycle.settled();
    assert.equal(adapter.opens.length, owned ? 2 : 1);
    assert.deepEqual(adapter.shows, ["@3", "@3"]);
    assert.deepEqual(adapter.emits, []);
  }
});

test("reload verifies and preserves its own declaration and exact AgentSession", async () => {
  const adapter = new FakeAdapter();
  adapter.record = { name: "pi", kind: "pi", session: "pi:session-1" };
  adapter.sessionIdentity = { resource: "@71", provider: "pi", native_id: "session-1" };
  const lifecycle = new PhuxLifecycle({ cli: adapter, timers: new FakeTimers() });
  lifecycle.start("session-1", target, true);
  lifecycle.emit("prompt");
  await lifecycle.settled();
  assert.deepEqual(adapter.sets, []);
  assert.deepEqual(adapter.opens, []);
  assert.deepEqual(adapter.emits, [{ target: "@71", type: "prompt" }]);
  // A new session has replaced the adopted child. Neither subsequent events
  // nor cleanup may resolve the pane's new child by accident.
  adapter.sessionIdentity = { resource: "@72", provider: "claude", native_id: "foreign" };
  lifecycle.emit("stop");
  await lifecycle.settled();
  await lifecycle.shutdown();
  assert.equal(adapter.emits.every((event) => event.target === "@71"), true);
  assert.deepEqual(adapter.sessionCloses, ["@71"]);
  assert.equal(adapter.sessionIdentity.resource, "@72");
});

test("reload establishes missing host identity without touching the old selected sibling", async () => {
  for (const hasOwnRecord of [false, true]) {
    const adapter = new FakeAdapter();
    if (hasOwnRecord) adapter.record = { name: "pi", kind: "pi", session: "pi:session-1" };
    const lifecycle = new PhuxLifecycle({ cli: adapter, timers: new FakeTimers() });
    lifecycle.start("session-1", target, true);
    await lifecycle.settled();
    assert.equal(adapter.sets.length, hasOwnRecord ? 0 : 1);
    assert.deepEqual(adapter.opens.map((open) => open.target), ["@3"]);
    lifecycle.emit("prompt");
    await lifecycle.settled();
    await lifecycle.shutdown();
    assert.equal(adapter.emits.every((event) => event.target === "@99"), true);
    assert.deepEqual(adapter.clears, ["@3"]);
    assert.deepEqual(adapter.sessionCloses, ["@99"]);
  }
});

test("reload refuses absent, foreign, mismatched or unverifiable ownership without any session writes", async () => {
  const own = { name: "pi", kind: "pi", session: "pi:session-1" };
  const ownSession = { resource: "@71", provider: "pi", native_id: "session-1" };
  const ownership = [
    { record: null, session: ownSession },
    { record: own, session: { ...ownSession, provider: "claude" } },
    { record: own, session: { ...ownSession, native_id: "other-session" } },
    { record: { ...own, session: "pi:other-session" }, session: ownSession },
    { record: { ...own, name: "claude" }, session: null },
  ];
  const setups: Array<(adapter: FakeAdapter) => void> = [
    ...ownership.map(({ record, session }) => (adapter: FakeAdapter) => {
      adapter.record = record;
      adapter.sessionIdentity = session;
    }),
    // An inventory without the target, or one that cannot prove ownership.
    ...[[], projection(null).agents].map((agents) => (adapter: FakeAdapter) => {
      adapter.agentShow = async () => ({ schema_version: 1, agents });
    }),
  ];
  for (const setup of setups) {
    const adapter = new FakeAdapter();
    setup(adapter);
    const errors: unknown[] = [];
    const lifecycle = new PhuxLifecycle({ cli: adapter, timers: new FakeTimers(), onError: (error) => errors.push(error) });
    lifecycle.start("session-1", target, true);
    lifecycle.emit("prompt");
    await lifecycle.settled();
    await lifecycle.shutdown();
    assert.equal(errors.length, 1);
    assert.deepEqual(adapter.sets, []);
    assert.deepEqual(adapter.opens, []);
    assert.deepEqual(adapter.emits, []);
    assert.deepEqual(adapter.clears, []);
    assert.deepEqual(adapter.sessionCloses, []);
  }
});

test("reload cancels resources without clear or re-set flicker", async () => {
  const timers = new FakeTimers();
  const adapter = new FakeAdapter();
  const lifecycle = new PhuxLifecycle({ cli: adapter, timers });

  lifecycle.start("session-1", target, true);
  timers.runAll();
  await lifecycle.shutdown(true);

  assert.equal(adapter.sets.length, 0);
  assert.equal(adapter.shows.length, 0);
  assert.equal(adapter.clears.length, 0);
});

test("true target departure and quit clear only the owned declaration", async () => {
  const timers = new FakeTimers();
  const adapter = new FakeAdapter();
  const lifecycle = new PhuxLifecycle({ cli: adapter, timers });
  lifecycle.start("session-1", target);
  timers.runAll();
  await lifecycle.settled();

  lifecycle.setTarget(null);
  timers.runAll();
  await lifecycle.settled();

  assert.deepEqual(adapter.clears, ["@3"]);
  assert.equal(adapter.record, null);
  await lifecycle.shutdown();
  assert.deepEqual(adapter.clears, ["@3"]);
});
