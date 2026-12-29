import assert from "node:assert/strict";
import test from "node:test";

import {
  AgentSessionEmitter,
  isAgentSessionUnsupported,
  isUpgradeSealRefusal,
  PhuxCli,
  UPGRADE_RETRY_BUDGET_MS,
} from "../src/adapter.js";
import { PhuxError } from "../src/errors.js";
import type { ProcessResult, RunRequest } from "../src/runner.js";
import { completed, expectCode, fakeRunner, scriptedRunner } from "./fake-runner.js";

test("agent session open/emit/close use documented argv and parse confirmations", async () => {
  const { runner, requests } = scriptedRunner([
    completed(JSON.stringify({
      schema_version: 1, resource: "@9", parent: "@3", provider: "pi", native_id: "s-1",
    })),
    completed(JSON.stringify({
      schema_version: 1, resource: "@9", seq: 1, ts_ms: 10, type: "ask",
    })),
    completed(JSON.stringify({ schema_version: 1, resource: "@9", closed: true })),
    completed(JSON.stringify({ command: "agent session close", ok: true, lines: ["@9\tclosed"] })),
  ]);
  const cli = new PhuxCli({ runner, socket: "/tmp/p.sock" });

  assert.deepEqual(await cli.agentSessionOpen("@3", { provider: "pi", nativeId: "s-1" }), {
    schema_version: 1, resource: "@9", parent: "@3", provider: "pi", native_id: "s-1",
  });
  assert.equal((await cli.agentEmit("@3", "ask", { data: { kind: "trust" } })).type, "ask");
  assert.deepEqual(await cli.agentSessionClose("@3"), { resource: "@9", closed: true });
  assert.deepEqual(await cli.agentSessionClose("@3"), { resource: "@9", closed: true }, "phux 0.183 and older wrap the line");

  assert.deepEqual(requests.map((request) => request.args), [
    ["agent", "session", "open", "@3", "--provider", "pi", "--native-id", "s-1", "--json", "--socket", "/tmp/p.sock"],
    ["agent", "emit", "@3", "--type", "ask", "--data", "-", "--json", "--socket", "/tmp/p.sock"],
    ["agent", "session", "close", "@3", "--json", "--socket", "/tmp/p.sock"],
    ["agent", "session", "close", "@3", "--json", "--socket", "/tmp/p.sock"],
  ]);
  assert.equal(requests[1]?.stdin, "{\"kind\":\"trust\"}", "record data rides stdin");
  assert.equal(requests[0]?.stdin, undefined);
});

test("a session that is to begin is opened with what begins it", async () => {
  const { runner, requests } = scriptedRunner([completed(JSON.stringify({
    schema_version: 1, resource: "@9", parent: "@3", provider: "opencode", native_id: null,
  }))]);
  const fresh = { id: "ses_1", directory: "/work", agent: "build", model: { provider: "here", id: "m" } };
  const opened = await new PhuxCli({ runner }).agentSessionOpen("@3", { provider: "opencode", fresh });
  assert.equal(opened.native_id, null);
  assert.deepEqual(requests[0]?.args, [
    "agent", "session", "open", "@3", "--provider", "opencode", "--fresh", JSON.stringify(fresh), "--json",
  ]);
});

test("AgentSessionEmitter opens once per pane, emits ask as blocked, and fails closed without identity writes", async () => {
  const requests: RunRequest[] = [];
  const cli = new PhuxCli({
    runner: async (request) => {
      requests.push(request);
      if (request.args[1] === "session" && request.args[2] === "open") {
        return completed(JSON.stringify({
          schema_version: 1, resource: "@9", parent: "@3", provider: "pi", native_id: "s-1",
        }));
      }
      if (request.args[1] === "emit") {
        return completed(JSON.stringify({
          schema_version: 1, resource: "@9", seq: requests.length, ts_ms: 1, type: request.args[4],
        }));
      }
      if (request.args[1] === "session" && request.args[2] === "close") return completed(JSON.stringify({ schema_version: 1, resource: "@9", closed: true }));
      throw new Error(`unexpected: ${request.args.join(" ")}`);
    },
  });
  const emitter = new AgentSessionEmitter(cli, { provider: "pi" });

  await emitter.bind("@3", "s-1");
  await emitter.bind("@3", "s-1");
  await emitter.emit("ask", { kind: "trust" });
  await emitter.finish();

  assert.equal(requests.length, 5, "open once, session_start, ask, session_end, close; the second bind is a no-op");
  assert.deepEqual(requests[0]?.args.slice(0, 5), ["agent", "session", "open", "@3", "--provider"]);
  assert.equal(option(requests[0]!.args, "--provider"), "pi");
  assert.equal(option(requests[1]!.args, "--type"), "session_start");
  assert.equal(option(requests[2]!.args, "--type"), "ask");
  assert.equal(option(requests[2]!.args, "--data"), "-");
  assert.match(requests[2]!.stdin ?? "", /"kind":"trust"/);
  assert.equal(option(requests[3]!.args, "--type"), "session_end");
  assert.deepEqual(requests[4]?.args.slice(0, 4), ["agent", "session", "close", "@9"]);
  assert.equal(requests.slice(1, 4).every((request) => request.args[2] === "@9"), true,
    "all emits address the opened resource rather than whichever session later occupies its pane");
  assert.equal(requests.some((request) => request.args.includes("--state")), false);
});

test("AgentSessionEmitter only adopts a matching exact resource and never closes its replacement", async () => {
  const calls: string[] = [];
  const cli = {
    async agentSessionOpen() { throw new Error("adoption must not open"); },
    async agentEmit(target: string, type: string) { calls.push(`${type}:${target}`); return {} as never; },
    async agentSessionClose(target: string) { calls.push(`close:${target}`); return {} as never; },
  };
  const identity = { schema_version: 1 as const, parent: "@3", resource: "@9", provider: "pi", native_id: "s-1" };
  for (const invalid of [
    { ...identity, provider: "claude" }, { ...identity, native_id: "s-2" },
    { ...identity, parent: "@4" }, { ...identity, resource: "@3" }, { ...identity, resource: "all" },
  ]) {
    const emitter = new AgentSessionEmitter(cli, { provider: "pi" });
    assert.throws(() => emitter.adopt("@3", "s-1", invalid), /AgentSession identity/);
    await emitter.emit("prompt", undefined);
    await emitter.finish();
    assert.equal(emitter.isOpen, false);
  }
  assert.deepEqual(calls, []);
  const emitter = new AgentSessionEmitter(cli, { provider: "pi" });
  emitter.adopt("@3", "s-1", identity);
  await emitter.bind("@3", "s-1");
  await emitter.emit("prompt", undefined);
  await emitter.finish();
  await emitter.finish();
  assert.deepEqual(calls, ["prompt:@9", "session_end:@9", "close:@9"]);
});

test("changing native sessions on the same pane finishes only the prior exact child", async () => {
  const calls: string[] = [];
  let next = 9;
  const emitter = new AgentSessionEmitter({
    async agentSessionOpen(target: string, options: { provider: string; nativeId: string }) {
      calls.push(`open:${target}:${options.nativeId}`);
      return { schema_version: 1, resource: `@${next++}`, parent: target, provider: options.provider, native_id: options.nativeId };
    },
    async agentEmit(target: string, type: string) { calls.push(`${type}:${target}`); },
    async agentSessionClose(target: string) { calls.push(`close:${target}`); },
  }, { provider: "pi" });
  await emitter.bind("@3", "s-1");
  await emitter.bind("@3", "s-2");
  await emitter.emit("prompt", undefined);
  await emitter.finish();
  assert.deepEqual(calls, [
    "open:@3:s-1", "session_start:@9", "session_end:@9", "close:@9",
    "open:@3:s-2", "session_start:@10", "prompt:@10", "session_end:@10", "close:@10",
  ]);
});

test("mismatched open receipts never authorize session events or cleanup", async () => {
  const writes: string[] = [];
  const errors: unknown[] = [];
  const emitter = new AgentSessionEmitter({
    async agentSessionOpen() {
      return { schema_version: 1, resource: "@9", parent: "@3", provider: "claude", native_id: "foreign" };
    },
    async agentEmit(target: string) { writes.push(target); },
    async agentSessionClose(target: string) { writes.push(target); },
  }, { provider: "pi", onError: (error) => errors.push(error) });
  await emitter.bind("@3", "s-1");
  await emitter.emit("prompt", undefined);
  await emitter.finish();
  assert.equal(errors.length, 1);
  assert.deepEqual(writes, []);
});

function option(args: readonly string[], name: string): string | undefined {
  const at = args.indexOf(name);
  return at === -1 ? undefined : args[at + 1];
}

test("AgentSessionEmitter fails closed when session open is unsupported and never emits", async () => {
  const requests: RunRequest[] = [];
  const cli = new PhuxCli({
    runner: async (request) => {
      requests.push(request);
      return {
        termination: "completed",
        exitCode: 2,
        stdout: "",
        stderr: JSON.stringify({
          schema_version: 1,
          error: { code: "unsupported_server", message: "no resource kinds" },
        }),
      };
    },
  });
  const errors: unknown[] = [];
  const emitter = new AgentSessionEmitter(cli, { provider: "pi", onError: (error) => errors.push(error) });

  await emitter.bind("@3", "s-1");
  await emitter.emit("ask", { kind: "permission" });
  await emitter.finish();

  assert.equal(emitter.isUnavailable, true);
  assert.equal(emitter.isOpen, false);
  assert.equal(requests.length, 1);
  assert.equal(requests[0]?.args[2], "open");
  assert.equal(errors.length, 0);
  assert.equal(isAgentSessionUnsupported(new PhuxError("command_failed", "x", {
    stderr: "unsupported_server",
  })), true);
});

const refusal = (code: string, message: string): ProcessResult => ({
  termination: "completed",
  exitCode: 2,
  stdout: "",
  stderr: JSON.stringify({ schema_version: 1, error: { code, message }, remedy: "", exit_code: 2 }),
});
const UPGRADING = "agent emit: overflow: the server is upgrading; retry the append";
const emitted = completed(JSON.stringify({ schema_version: 1, resource: "@9", seq: 4, ts_ms: 1, type: "stop" }));

test("agentEmit retries the upgrade seal refusal until the resumed server accepts", async () => {
  const replies = [refusal("overflow", UPGRADING), refusal("overflow", UPGRADING), emitted];
  const requests: RunRequest[] = [];
  const cli = new PhuxCli({
    runner: async (request) => {
      requests.push(request);
      return replies.shift() ?? emitted;
    },
  });
  assert.equal((await cli.agentEmit("@9", "stop")).seq, 4);
  assert.equal(requests.length, 3, "the same record is resent until accepted");
  assert.deepEqual(requests[2]?.args, requests[0]?.args);
});

test("agentEmit never retries any other overflow, and gives up on a seal past its budget", async () => {
  const lane = fakeRunner(refusal("overflow", "agent emit: overflow: the session's append queue is full"));
  await assert.rejects(new PhuxCli({ runner: lane.runner }).agentEmit("@9", "stop"), expectCode("command_failed"));
  assert.equal(lane.requests.length, 1, "a full lane is the caller's to back off from");

  const sealed = fakeRunner(refusal("overflow", UPGRADING));
  const started = Date.now();
  await assert.rejects(new PhuxCli({ runner: sealed.runner }).agentEmit("@9", "stop"), (error: unknown) =>
    isUpgradeSealRefusal(error));
  const elapsed = Date.now() - started;
  assert.ok(elapsed <= UPGRADE_RETRY_BUDGET_MS + 500, `bounded by the budget: ${String(elapsed)}ms`);
  assert.ok(sealed.requests.length > 2 && sealed.requests.length < 12, String(sealed.requests.length));
});

test("an abort ends the upgrade retry wait", async () => {
  const controller = new AbortController();
  const sealed = fakeRunner(refusal("overflow", UPGRADING));
  const pending = new PhuxCli({ runner: sealed.runner }).agentEmit("@9", "stop", { signal: controller.signal });
  setTimeout(() => controller.abort(), 20);
  await assert.rejects(pending, expectCode("aborted"));
});

test("agent session open and emit reject unconfirmed responses", async () => {
  const open = new PhuxCli({ runner: fakeRunner(completed("not json")).runner });
  await assert.rejects(
    open.agentSessionOpen("@3", { provider: "pi" }),
    expectCode("malformed_json"),
  );
  for (const reply of [{ schema_version: 1, resource: "@9", closed: false }, { command: "agent session close", ok: true, lines: ["@3\t-"] }]) {
    const closed = new PhuxCli({ runner: fakeRunner(completed(JSON.stringify(reply))).runner });
    await assert.rejects(closed.agentSessionClose("@3"), expectCode("invalid_response"));
  }
});
test("agentEmit keeps record data off argv and sends well-formed JSON on stdin", async () => {
  const fake = fakeRunner(completed(JSON.stringify({
    schema_version: 1, resource: "@9", seq: 1, ts_ms: 1, type: "provider_raw",
  })));
  const secret = "SECRET-MARKER \"quoted\" 😀 lone:\ud800 tail:\udc00";
  await new PhuxCli({ runner: fake.runner }).agentEmit("@9", "provider_raw", {
    data: { schema: "phux.transcript/v1", entry: { text: secret } },
  });
  const [request] = fake.requests;
  assert.ok(request !== undefined);
  assert.ok(request.args.every((arg) => !arg.includes("SECRET")), `argv leaked: ${request.args.join(" ")}`);
  assert.deepEqual(request.args.slice(0, 7), ["agent", "emit", "@9", "--type", "provider_raw", "--data", "-"]);
  const stdin = request.stdin ?? "";
  assert.doesNotMatch(stdin, /\\ud[89a-f][0-9a-f]{2}/i, "no surrogate escape a strict parser would refuse");
  assert.equal(
    (JSON.parse(stdin) as { entry: { text: string } }).entry.text,
    "SECRET-MARKER \"quoted\" 😀 lone:� tail:�",
  );

  const bare = fakeRunner(completed(JSON.stringify({
    schema_version: 1, resource: "@9", seq: 2, ts_ms: 1, type: "stop",
  })));
  await new PhuxCli({ runner: bare.runner }).agentEmit("@9", "stop");
  assert.equal(bare.requests[0]?.stdin, undefined);
  assert.ok(!bare.requests[0]?.args.includes("--data"));
});
