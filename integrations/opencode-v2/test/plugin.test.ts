import { afterEach, expect, mock, spyOn, test } from "bun:test";
import type { Plugin } from "@opencode/plugin";
import type { Info, ToolContext } from "@opencode/plugin/promise/tool";

import plugin from "../src/index.js";
import { PhuxCli } from "../../runtime/src/adapter.js";

// The pane check asks this phux: none answers, so the pane named here stands.
process.env.PHUX_BIN = "/missing/phux";

const savedParent = process.env.PHUX_TERMINAL_ID;
const savedTarget = process.env.PHUX_TARGET;
afterEach(() => {
  mock.restore();
  restoreEnvironment("PHUX_TERMINAL_ID", savedParent);
  restoreEnvironment("PHUX_TARGET", savedTarget);
});

test("selection is session-local, deletion forgets it, and spawning never moves identity", async () => {
  process.env.PHUX_TERMINAL_ID = "7";
  process.env.PHUX_TARGET = "@9";
  const calls = fakeCli();
  const host = await setupHost();
  try {
    await host.execute("phux_spawn", {}, "a");
    await host.execute("phux_snapshot", {}, "a");
    await host.execute("phux_snapshot", {}, "b");
    await host.execute("phux_spawn", {}, "b");
    await host.execute("phux_snapshot", {}, "a");
    await host.execute("phux_snapshot", {}, "b");
    expect(calls.snapshots).toEqual(["@10", "@9", "@10", "@11"]);

    await host.before({ sessionID: "a", tool: "phux_snapshot", id: "call" });
    await host.before({ sessionID: "b", tool: "phux_snapshot", id: "call" });
    expect(calls.identities).toEqual([["@7", "opencode:a"]]);
    expect(calls.sessionWrites.length).toBeGreaterThan(0);
    expect(calls.sessionWrites.every((target) => target === "@70")).toBe(true);
    await host.event({ type: "session.deleted", data: { sessionID: "a" } });
    await host.execute("phux_snapshot", {}, "a");
    await host.execute("phux_snapshot", {}, "b");
    expect(calls.snapshots.slice(-2)).toEqual(["@9", "@11"]);
    await host.before({ sessionID: "b", tool: "phux_snapshot", id: "next" });
    expect(calls.identities).toEqual([["@7", "opencode:a"], ["@7", "opencode:b"]]);
  } finally {
    await host.close();
  }
});

test("standalone explicit target remains identity when another target is selected", async () => {
  delete process.env.PHUX_TERMINAL_ID;
  process.env.PHUX_TARGET = "host/@9";
  const calls = fakeCli();
  const host = await setupHost();
  try {
    await host.execute("phux_spawn", {}, "a");
    await host.before({ sessionID: "a", tool: "phux_snapshot", id: "call" });
    expect(calls.identities).toEqual([["host/@9", "opencode:a"]]);
    await host.execute("phux_snapshot", {}, "a");
    expect(calls.snapshots).toEqual(["@10"]);
  } finally {
    await host.close();
  }
});

test("the built-in shell is never rewritten or refused", async () => {
  process.env.PHUX_TERMINAL_ID = "7";
  fakeCli();
  const host = await setupHost();
  try {
    expect(host.shellHookCount()).toBe(0);
  } finally {
    await host.close();
  }
});

test("document reads register and a surface frame reaches OpenCode as a file part", async () => {
  delete process.env.PHUX_TERMINAL_ID;
  fakeCli();
  const png = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");
  spyOn(PhuxCli.prototype, "surfaceSnapshot").mockImplementation(async (_target, out) => {
    await Bun.write(out, png);
    return { schema_version: 1, seq: 2, bytes: png.length, format: "png", width: 1, height: 1, content_type: null, out };
  });
  const host = await setupHost(false);
  try {
    const result = await host.execute("phux_surface_snapshot", { target: "@3" }, "a") as { content: unknown[] };
    expect(result.content[1]).toEqual({
      type: "file", uri: `data:image/png;base64,${png.toString("base64")}`, mime: "image/png", name: "frame-1.png",
    });
    expect("images" in result).toBe(false);
  } finally {
    await host.close();
  }
});

test("spawned terminals are owned, capped, killable only by their owner, and released", async () => {
  delete process.env.PHUX_TERMINAL_ID;
  delete process.env.PHUX_TARGET;
  const calls = fakeCli();
  const host = await setupHost(false, { maxTerminals: 2 });
  try {
    await host.execute("phux_spawn", {}, "a");
    await host.execute("phux_spawn", {}, "a");
    expect(calls.tagged).toEqual(["@10", "@11"]);
    calls.live.splice(0, calls.live.length, "@10", "@11");
    await expect(host.execute("phux_spawn", {}, "a")).rejects.toThrow("already owns 2");
    // An exited pane frees its slot.
    calls.live.splice(0, calls.live.length, "@11");
    await host.execute("phux_spawn", {}, "a");
    await expect(host.execute("phux_kill", { target: "@12" }, "b")).rejects.toThrow("not spawned by this session");
    await host.execute("phux_kill", { target: "@12" }, "a");
    expect(calls.killed).toEqual(["@12"]);
    await host.execute("phux_spawn", {}, "b");
    await host.event({ type: "session.deleted", data: { sessionID: "a" } });
    expect(calls.killed).toEqual(["@12", "@11"]);
  } finally {
    await host.close();
  }
  expect(calls.killed).toEqual(["@12", "@11", "@13"]);
});

test("opt-in fleet context is a durable instruction entry, never per-request system text", async () => {
  delete process.env.PHUX_TERMINAL_ID;
  delete process.env.PHUX_CONTEXT_AWARENESS;
  fakeCli();
  const quiet = await setupHost(false, { contextAwareness: undefined });
  try {
    expect(await quiet.context("a")).toHaveLength(1);
    await quiet.prompt("a");
    expect(quiet.entries).toEqual([]);
  } finally {
    await quiet.close();
  }
  const agents = spyOn(PhuxCli.prototype, "agentList").mockResolvedValue({ schema_version: 1, agents: [] } as never);
  const aware = await setupHost(false, { contextAwareness: true });
  try {
    await aware.prompt("a");
    await aware.prompt("a");
    // The static rule is the whole system addition: fleet state never rewrites the prefix.
    expect(await aware.context("a")).toHaveLength(1);
    agents.mockResolvedValue({ schema_version: 1, agents: [fleetPane("@5")] } as never);
    await aware.prompt("a");
    const [first, unchanged, changed] = aware.entries;
    expect(aware.entries.every((entry) => entry.sessionID === "a" && entry.key === "phux-fleet")).toBe(true);
    // An unchanged fleet is the same value, so OpenCode records no change.
    expect(unchanged!.value).toBe(first!.value);
    expect(first!.value).not.toContain("seq");
    expect(first!.value).toContain("untrusted");
    expect(changed!.value).toContain('"terminal":"@5"');
  } finally {
    await aware.close();
  }
});

function fleetPane(terminal: string) {
  return {
    terminal, session: "work", window: "1", agent: { label: "claude", kind: "claude" }, state: "idle",
    confidence: 1, attention: "none", title: null, cwd: "/tmp", sources: [], explanation: "",
  };
}

test("host cancellation interrupts an in-flight CLI operation", async () => {
  delete process.env.PHUX_TERMINAL_ID;
  delete process.env.PHUX_TARGET;
  const { promise: ready, resolve: started } = Promise.withResolvers<void>();
  spyOn(PhuxCli.prototype, "wait").mockImplementation(async (options) => {
    started();
    const { promise, reject } = Promise.withResolvers<never>();
    options.signal?.addEventListener("abort", () => reject(new Error("host cancelled")), { once: true });
    return promise;
  });
  const host = await setupHost();
  try {
    const controller = new AbortController();
    const pending = host.execute("phux_wait", { target: "@8", until: "ready" }, "a", controller.signal);
    await ready;
    controller.abort();
    await expect(pending).rejects.toThrow("host cancelled");
  } finally {
    await host.close();
  }
});

test("shared service does not claim a pane without explicit server lifecycle opt-in", async () => {
  process.env.PHUX_TERMINAL_ID = "7";
  const calls = fakeCli();
  const host = await setupHost(false);
  try {
    await host.event({ type: "session.status", data: { sessionID: "a", status: { type: "busy" } } });
    expect(calls.identities).toEqual([]);
    expect(calls.sessionWrites).toEqual([]);
  } finally {
    await host.close();
  }
});

/** What phux is told has gone out: nothing waits for it. */
const reported = () => new Promise((resolve) => setImmediate(resolve));

/** Both halves are told of a prompt, and what a subagent gets is one too. */
async function writesInTwo(prompt: (sessionID: string) => Promise<void>, busy: (sessionID: string) => Promise<void>) {
  for (const sessionID of ["a", "sub-of-a", "b"]) {
    await prompt(sessionID);
    await busy(sessionID);
    await reported();
  }
  // Work that was left running in the first does not take the pane back.
  await busy("a");
  await reported();
}

test("the pane is for the session that the person writes in, on 2.x", async () => {
  process.env.PHUX_TERMINAL_ID = "7";
  const calls = fakeCli();
  const host = await setupHost();
  try {
    await writesInTwo(host.prompt, (sessionID) => host.event({ type: "session.status", data: { sessionID, status: { type: "busy" } } }));
    expect(calls.sessions).toEqual(["open a", "close", "open b"]);
  } finally {
    await host.close();
  }
});

test("the pane is for the session that the person writes in, on 1.x", async () => {
  process.env.PHUX_TERMINAL_ID = "7";
  const calls = fakeCli();
  const client = { session: { get: async ({ path }: { path: { id: string } }) => ({ data: ofSession(path.id) }) } };
  const hooks = await plugin.server({ client });
  await writesInTwo(
    (sessionID) => hooks["chat.message"]!({ sessionID }),
    (sessionID) => hooks.event!({ event: { type: "session.status", properties: { sessionID, status: { type: "busy" } } } }),
  );
  await hooks.dispose!();
  expect(calls.sessions).toEqual(["open a", "close", "open b", "close"]);
});

test("nothing waits for a phux that hangs, and leaving not for long", async () => {
  process.env.PHUX_TERMINAL_ID = "7";
  fakeCli();
  const asked = spyOn(PhuxCli.prototype, "agentSessionOpen").mockImplementation(() => new Promise<never>(() => {}));
  const hooks = await plugin.server({ client: { session: { get: async () => ({ data: {} }) } } }, { lifecycleTimeoutMs: 20 });
  await hooks["chat.message"]!({ sessionID: "a" });
  await hooks.event!({ event: { type: "session.status", properties: { sessionID: "a", status: { type: "busy" } } } });
  await hooks["tool.execute.before"]!({ sessionID: "a", tool: "bash", callID: "1" });
  await hooks["tool.execute.after"]!({ sessionID: "a", tool: "bash", callID: "1" });
  await reported();
  expect(asked).toHaveBeenCalled();
  await hooks.dispose!();
});

test("a name that a person gave stays", async () => {
  process.env.PHUX_TERMINAL_ID = "7";
  fakeCli();
  let record: object = { name: "reviewer", kind: "claude", attention: "high" };
  spyOn(PhuxCli.prototype, "agentShow").mockImplementation(async () => ({
    schema_version: 1, agents: [{ terminal: "@7", sources: [{ kind: "agent_record", observed: JSON.stringify(record) }] }],
  }) as never);
  spyOn(PhuxCli.prototype, "agentSet").mockImplementation(async (_target, next) => { record = next; return next; });
  const cleared = spyOn(PhuxCli.prototype, "agentClear").mockImplementation(async () => {});
  const hooks = await plugin.server({ client: { session: { get: async () => ({ data: {} }) } } });
  for (const sessionID of ["a", "b"]) {
    await hooks["chat.message"]!({ sessionID });
    await reported();
    expect(record).toEqual({ name: "reviewer", kind: "opencode", attention: "high", session: `opencode:${sessionID}` });
  }
  await hooks.dispose!();
  expect(record).toEqual({ name: "reviewer", attention: "high" });
  expect(cleared).not.toHaveBeenCalled();
});

test("a title that the server made a name of is not a person's name", async () => {
  process.env.PHUX_TERMINAL_ID = "7";
  fakeCli();
  let record: object = { name: "Mend the tests", kind: "opencode", state: "idle" };
  spyOn(PhuxCli.prototype, "agentShow").mockImplementation(async () => ({
    schema_version: 1, agents: [{ terminal: "@7", sources: [{ kind: "agent_record", observed: JSON.stringify(record) }] }],
  }) as never);
  const sets = spyOn(PhuxCli.prototype, "agentSet").mockImplementation(async (_target, next) => { record = next; return next; });
  for (const [had, name] of [[record, "opencode"], [{ name: "my reviewer" }, "my reviewer"]] as const) {
    record = had;
    const hooks = await plugin.server({ client: { session: { get: async () => ({ data: {} }) } } });
    await hooks["chat.message"]!({ sessionID: "a" });
    await reported();
    expect(sets).toHaveBeenLastCalledWith("@7", { name, kind: "opencode", session: "opencode:a" }, expect.anything());
    await hooks.dispose!();
  }
});

test("a prompt waits for no answer about its session", async () => {
  process.env.PHUX_TERMINAL_ID = "7";
  const calls = fakeCli();
  let failed: (why: Error) => void = () => {};
  const get = () => new Promise<never>((_, reject) => { failed = reject; });
  const said = spyOn(console, "error").mockImplementation(() => {});
  const hooks = await plugin.server({ client: { session: { get } } });
  await hooks["chat.message"]!({ sessionID: "a" });
  await reported();
  expect(calls.sessions).toEqual([]);
  failed(new Error("no such session"));
  await hooks.dispose!();
  expect(said).toHaveBeenCalled();
});

const ofSession = (sessionID: string) => sessionID.startsWith("sub-") ? { parentID: sessionID.slice(-1) } : {};

function fakeCli() {
  let next = 10;
  const snapshots: string[] = [];
  const identities: unknown[][] = [];
  const sessionWrites: string[] = [];
  const sessions: string[] = [];
  const tagged: string[] = [];
  const killed: string[] = [];
  const live: string[] = [];
  spyOn(PhuxCli.prototype, "spawn").mockImplementation(async () => ({ terminal_id: next++, satellite: null }));
  spyOn(PhuxCli.prototype, "tag").mockImplementation(async (_action, target) => {
    tagged.push(target);
    return [];
  });
  spyOn(PhuxCli.prototype, "kill").mockImplementation(async (target) => { killed.push(target); });
  spyOn(PhuxCli.prototype, "ls").mockImplementation(async () => ({ terminals: [...live] }) as never);
  spyOn(PhuxCli.prototype, "snapshot").mockImplementation(async (options) => {
    snapshots.push(options.target!);
    return { pane: 7, cols: 80, rows: 24, lines: [], scrollback: [], cursor: { x: 0, y: 0, visible: true } };
  });
  spyOn(PhuxCli.prototype, "agentSet").mockImplementation(async (target, record) => {
    identities.push([target, record.session]);
    return record;
  });
  spyOn(PhuxCli.prototype, "agentShow").mockResolvedValue({ schema_version: 1, agents: [] });
  spyOn(PhuxCli.prototype, "agentClear").mockResolvedValue();
  spyOn(PhuxCli.prototype, "agentSessionOpen").mockImplementation(async (target, options) => {
    sessions.push(`open ${options.nativeId}`);
    return { schema_version: 1, resource: "@70", parent: target, provider: options.provider, native_id: options.nativeId ?? null };
  });
  spyOn(PhuxCli.prototype, "agentEmit").mockImplementation(async (target, type) => {
    sessionWrites.push(target);
    return { schema_version: 1, resource: target, type, seq: 1, ts_ms: 0 };
  });
  spyOn(PhuxCli.prototype, "agentSessionClose").mockImplementation(async (target) => {
    sessionWrites.push(target);
    sessions.push("close");
    return { resource: target, closed: true };
  });
  return { snapshots, identities, sessionWrites, sessions, tagged, killed, live };
}

async function setupHost(serverLifecycle = true, extra: Record<string, unknown> = {}) {
  const tools: Record<string, Info> = {};
  const hooks: Record<string, (event: unknown) => Promise<void>> = {};
  const shellHooks: Record<string, (event: { command: string }) => Promise<void>> = {};
  const sessionHooks: Record<string, (event: unknown) => Promise<void>> = {};
  const entries: { sessionID: string; key: string; value: string }[] = [];
  let deliver!: (entry: { event: unknown; done: () => void } | undefined) => void;
  const context = {
    options: { contextAwareness: false, serverLifecycle, ...extra },
    tool: {
      transform: async (transform: (editor: unknown) => void) => transform({ add: (tool: Info) => { tools[tool.name] = tool; } }),
      hook: async (name: string, hook: (event: unknown) => Promise<void>) => { hooks[name] = hook; },
    },
    session: {
      get: async ({ sessionID }: { sessionID: string }) => ofSession(sessionID),
      hook: async (name: string, hook: (event: unknown) => Promise<void>) => { sessionHooks[name] = hook; },
      instructions: { entry: { put: async (entry: (typeof entries)[number]) => { entries.push(entry); } } },
    },
    shell: {
      hook: async (name: string, hook: (event: { command: string }) => Promise<void>) => {
        shellHooks[name] = hook;
      },
    },
    event: {
      async *subscribe({ signal }: { signal: AbortSignal }) {
        while (!signal.aborted) {
          const { promise, resolve } = Promise.withResolvers<{ event: unknown; done: () => void } | undefined>();
          deliver = resolve;
          const abort = () => resolve(undefined);
          signal.addEventListener("abort", abort, { once: true });
          const entry = await promise;
          signal.removeEventListener("abort", abort);
          if (entry === undefined) return;
          yield entry.event;
          entry.done();
        }
      },
    },
  } as unknown as Plugin.Context;
  const cleanup = await plugin.setup(context);
  return {
    before: async (event: unknown) => {
      await hooks["execute.before"]!(event);
      await reported();
    },
    shellHookCount: () => Object.keys(shellHooks).length,
    toolNames: () => Object.keys(tools),
    entries,
    prompt: async (sessionID: string) => {
      await sessionHooks.prompt?.({ sessionID, messageID: "message", prompt: { text: "hi" }, delivery: "steer" });
    },
    context: async (sessionID: string) => {
      const event = { sessionID, system: [] as { text: string }[] };
      await sessionHooks.context!(event);
      return event.system.map((part) => part.text);
    },
    execute: (name: string, input: unknown, sessionID: string, signal = new AbortController().signal) => tools[name]!.execute(input, {
      sessionID, agent: "build", messageID: "message", id: "call", signal, progress: async () => {},
    } as ToolContext),
    event: (event: unknown) => {
      const { promise, resolve: done } = Promise.withResolvers<void>();
      deliver({ event, done });
      return promise.then(reported);
    },
    close: async () => { if (cleanup !== undefined) await cleanup(); },
  };
}

function restoreEnvironment(name: string, value: string | undefined): void {
  if (value === undefined) delete process.env[name];
  else process.env[name] = value;
}
