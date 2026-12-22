import assert from "node:assert/strict";
import test from "node:test";

import { PhuxError } from "../src/errors.js";
import { MailInbox, parseMailWait, releaseMail, settleMail, waitForMail, type MailDelivery } from "../src/mail.js";
import type { ProcessRunner, RunRequest } from "../src/runner.js";

const TAKEN = JSON.stringify({
  schema: "phux.coord/v1",
  reader: "@730",
  mail: [{ id: "0123456789abcdef0123456789abcdef", thread: "pr-1", from: "pi@749", body: "rebased" }],
  text: "[phux mail] A message from other agents.",
});

test("a wait is bound to this process, honours PHUX_BIN, and outlasts the keeper's deadline", async () => {
  const requests: RunRequest[] = [];
  const runner: ProcessRunner = async (request) => {
    requests.push(request);
    return { termination: "completed", exitCode: 0, stdout: TAKEN, stderr: "" };
  };
  const delivery = await waitForMail(
    { runner, timeoutSeconds: 60, env: { PHUX_BIN: "/opt/phux" } },
    new AbortController().signal,
  );
  assert.deepEqual(delivery, {
    text: "[phux mail] A message from other agents.",
    ids: ["0123456789abcdef0123456789abcdef"],
    reader: "@730",
  });
  assert.equal(requests[0]?.executable, "/opt/phux");
  assert.deepEqual(requests[0]?.args, ["mail", "wait", "--json", "--until-stdin-closes", "--timeout", "60"]);
  assert.equal(requests[0]?.lifeline, true);
  assert.equal(requests[0]?.timeoutMs, 75_000);

  await releaseMail({ runner }, ["a", "b"]);
  assert.equal(requests[1]?.executable, "phux");
  assert.deepEqual(requests[1]?.args, ["mail", "release", "--json", "--", "a", "b"]);
});

test("a wait that takes nothing is null and a malformed document is an error", () => {
  assert.equal(parseMailWait(JSON.stringify({ schema: "phux.coord/v1", reader: "@1", mail: [], text: null })), null);
  assert.throws(() => parseMailWait("not json"), (error: unknown) =>
    error instanceof PhuxError && error.code === "malformed_json");
  assert.throws(() => parseMailWait(JSON.stringify({ schema: "other", mail: [] })), (error: unknown) =>
    error instanceof PhuxError && error.code === "invalid_response");
  assert.throws(() => parseMailWait(JSON.stringify({ schema: "phux.coord/v1", mail: [{ id: "a" }], text: null })),
    (error: unknown) => error instanceof PhuxError && error.code === "invalid_response");
});

test("a failed wait carries the CLI's stderr", async () => {
  const runner: ProcessRunner = async () =>
    ({ termination: "completed", exitCode: 1, stdout: "", stderr: "keeper unavailable" });
  await assert.rejects(waitForMail({ runner }, new AbortController().signal), (error: unknown) =>
    error instanceof PhuxError && error.code === "command_failed" && error.message.includes("keeper unavailable"));
});

/** A wait that answers from `script` in order, then parks until aborted. */
function scripted(script: readonly (MailDelivery | null | Error)[]) {
  let calls = 0;
  const wait = (signal: AbortSignal): Promise<MailDelivery | null> => {
    const next = script[calls];
    calls += 1;
    if (next === undefined) {
      return new Promise((_, reject) => signal.addEventListener("abort", () => reject(new Error("aborted"))));
    }
    return next instanceof Error ? Promise.reject(next) : Promise.resolve(next);
  };
  return { wait, calls: () => calls };
}

/** Resolves once `done()` holds; fails the test after five seconds. */
async function until(done: () => boolean): Promise<void> {
  const deadline = Date.now() + 5000;
  while (!done()) {
    assert.ok(Date.now() < deadline, "condition never held");
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
}

async function settle(): Promise<void> {
  for (let turn = 0; turn < 20; turn += 1) await Promise.resolve();
}

test("the inbox delivers each taken batch and keeps waiting until stopped", async () => {
  const first = { text: "one", ids: ["a"] };
  const second = { text: "two", ids: ["b"] };
  const source = scripted([first, null, second]);
  const delivered: MailDelivery[] = [];
  const inbox = new MailInbox({
    wait: source.wait,
    deliver: (delivery) => { delivered.push(delivery); },
    release: async () => { throw new Error("nothing to release"); },
  });
  inbox.start();
  inbox.start();
  await settle();
  assert.deepEqual(delivered, [first, second]);
  assert.equal(source.calls(), 4, "one loop, parked on its fourth wait");
  assert.equal(inbox.running, true);
  inbox.stop();
  await settle();
  assert.equal(inbox.running, false);
});

test("an idle inbox reconnects after repeated failures without a lifecycle event", async () => {
  const errors: unknown[] = [];
  const source = scripted([new Error("keeper replaced"), new Error("hub down"), new Error("hub booting"), { text: "x", ids: ["a"] }]);
  const delivered: MailDelivery[] = [];
  const inbox = new MailInbox({
    wait: source.wait,
    deliver: (delivery) => { delivered.push(delivery); },
    release: async () => {},
    onError: (error) => errors.push(error),
    retryDelayMs: 5,
  });
  inbox.start();
  await until(() => delivered.length === 1);
  assert.equal(errors.length, 3);
  assert.equal(source.calls(), 5, "parked again after delivering");
  assert.equal(inbox.running, true);
  inbox.stop();
});

test("stopping during reconnect backoff cancels the next wait", async () => {
  const source = scripted([new Error("hub down")]);
  const inbox = new MailInbox({
    wait: source.wait,
    deliver: () => { throw new Error("unexpected delivery"); },
    release: async () => {},
    onError: () => inbox.stop(),
    retryDelayMs: 5,
  });
  inbox.start();
  await until(() => !inbox.running);
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(source.calls(), 1);
});

test("taken mail is settled and released as the address that took it", async () => {
  const receipt = "0123456789abcdef0123456789abcdef";
  const taken = { schema: "phux.coord/v1", reader: "@5", mail: [{ id: "a" }], text: "hi" };
  const calls: (readonly string[])[] = [];
  const runner: ProcessRunner = async (request) => {
    calls.push(request.args);
    return { termination: "completed", exitCode: 0, stdout: "{}", stderr: "" };
  };
  const leased = parseMailWait(JSON.stringify({ ...taken, receipt }))!;
  await settleMail({ runner }, leased, true);
  await settleMail({ runner }, leased, false);
  await settleMail({ runner }, parseMailWait(JSON.stringify(taken))!, false);
  assert.deepEqual(calls, [
    ["mail", "settle", "--json", "--as", "@5", receipt],
    ["mail", "settle", "--json", "--as", "@5", "--release", receipt],
    ["mail", "release", "--json", "--as", "@5", "--", "a"],
  ]);
});

test("an uncertain settlement retries the same receipt without a second admission", async () => {
  const delivery = { text: "x", ids: ["a"], receipt: "10000000000000000000000000000001" };
  const source = scripted([delivery]);
  const admitted: MailDelivery[] = [];
  const receipts: string[] = [];
  const inbox = new MailInbox({
    wait: source.wait,
    deliver: (mail) => { admitted.push(mail); },
    release: async () => { throw new Error("unexpected release"); },
    confirm: async (mail) => {
      receipts.push(mail.receipt!);
      if (receipts.length === 1) throw new Error("confirmation reply lost");
    },
    retryDelayMs: 5,
  });
  inbox.start();
  await until(() => source.calls() === 2);
  inbox.stop();
  assert.deepEqual(admitted, [delivery]);
  assert.deepEqual(receipts, [delivery.receipt, delivery.receipt]);
});

test("mail the harness cannot inject is released, and refusal counts as a failure", async () => {
  const released: MailDelivery[] = [];
  const errors: unknown[] = [];
  const first = { text: "x", ids: ["a"] };
  const source = scripted([first, first]);
  const inbox = new MailInbox({
    wait: source.wait,
    deliver: () => { throw new Error("no session"); },
    release: async (delivery) => { released.push(delivery); },
    onError: (error) => errors.push(error),
    retryDelayMs: 5,
  });
  inbox.start();
  await until(() => !inbox.running);
  assert.deepEqual(released, [first, first], "handed back each time");
  assert.equal(errors.length, 2);
  assert.equal(inbox.running, false, "a harness that keeps refusing stops the loop");
});

test("stop followed immediately by start serializes behind an in-flight delivery", async () => {
  const first = { text: "one", ids: ["a"], receipt: "10000000000000000000000000000001" };
  const second = { text: "two", ids: ["b"], receipt: "20000000000000000000000000000002" };
  const source = scripted([first, second]);
  let inFlightDelivers = 0;
  let maxConcurrentDelivers = 0;
  let finishFirst: (() => void) | undefined;
  const delivered: string[] = [];

  const inbox = new MailInbox({
    wait: source.wait,
    deliver: async (delivery) => {
      inFlightDelivers += 1;
      maxConcurrentDelivers = Math.max(maxConcurrentDelivers, inFlightDelivers);
      if (delivery.ids[0] === "a") {
        await new Promise<void>((resolve) => { finishFirst = resolve; });
      }
      delivered.push(delivery.ids[0]!);
      inFlightDelivers -= 1;
    },
    release: async () => {},
    confirm: async () => {},
  });

  inbox.start();
  await until(() => finishFirst !== undefined);

  // Rapid stop + start while the first delivery is still awaiting must not
  // start a second wait/deliver loop concurrently.
  inbox.stop();
  inbox.start();
  await settle();
  assert.equal(source.calls(), 1, "new run waits for prior run to finish before polling");
  assert.equal(maxConcurrentDelivers, 1);

  finishFirst!();
  await until(() => delivered.includes("b"));
  inbox.stop();
  assert.equal(maxConcurrentDelivers, 1);
  assert.deepEqual(delivered, ["a", "b"]);
});
