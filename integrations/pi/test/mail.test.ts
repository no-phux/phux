import assert from "node:assert/strict";
import test from "node:test";

import type { ExtensionAPI } from "@earendil-works/pi-coding-agent";
import type { MailDelivery } from "@phux/integration-runtime/mail";

import { PHUX_MAIL_CUSTOM_TYPE, registerPhuxMail } from "../src/mail.js";

type Handler = (event: unknown, context: unknown) => void;

function fakePi() {
  const handlers = new Map<string, Handler[]>();
  const sent: Array<{ message: unknown; options: unknown }> = [];
  const api = {
    on: (name: string, handler: Handler) => handlers.set(name, [...(handlers.get(name) ?? []), handler]),
    sendMessage: (message: unknown, options: unknown) => { sent.push({ message, options }); },
  } as unknown as ExtensionAPI;
  const fire = (name: string, context?: unknown) => {
    for (const handler of handlers.get(name) ?? []) handler(undefined, context);
  };
  return { api, sent, fire };
}

/** Answers `script` in order, then parks until aborted. */
function scripted(script: readonly (MailDelivery | null)[]) {
  let calls = 0;
  const wait = (signal: AbortSignal): Promise<MailDelivery | null> => {
    const next = script[calls];
    calls += 1;
    if (next !== undefined) return Promise.resolve(next);
    return new Promise((_, reject) => signal.addEventListener("abort", () => reject(new Error("aborted"))));
  };
  return { wait, calls: () => calls };
}

async function settle(): Promise<void> {
  for (let turn = 0; turn < 20; turn += 1) await Promise.resolve();
}

for (const env of [
  { PHUX_TERMINAL_ID: "749" },
  { PHUX_AGENT_ADDRESS: "ordinary-address" },
  { PHUX_CHAT_RECORD: "/private/chat record" },
  { PHUX_CHAT_RECORD: "/private/chat record", PHUX_AGENT_ADDRESS: "claim-holder" },
]) {
  test(`mail reaches the conversation as a follow-up for ${JSON.stringify(env)}`, async () => {
    const pi = fakePi();
    const source = scripted([{ text: "[phux mail] A message", ids: ["a"] }]);
    const inbox = registerPhuxMail(pi.api, {
      env,
      wait: source.wait,
      release: async () => { throw new Error("nothing to release"); },
    });
    assert.notEqual(inbox, null);
    pi.fire("session_start");
    await settle();
    assert.deepEqual(pi.sent, [{
      message: { customType: PHUX_MAIL_CUSTOM_TYPE, content: "[phux mail] A message", display: true, details: { ids: ["a"] } },
      options: { triggerTurn: true, deliverAs: "followUp" },
    }]);
    pi.fire("session_shutdown");
    await settle();
    assert.equal(inbox?.running, false);
  });
}

test("outside a pane nothing waits for mail", async () => {
  const pi = fakePi();
  const source = scripted([]);
  assert.equal(registerPhuxMail(pi.api, { env: {}, wait: source.wait }), null);
  pi.fire("session_start");
  await settle();
  assert.equal(source.calls(), 0);
});

test("leased mail is confirmed from the session record and replay skips a second injection", async () => {
  const first = { text: "mail", ids: ["message"], receipt: "10000000000000000000000000000001" };
  const replay = { ...first, receipt: "10000000000000000000000000000002" };
  const entries: Array<{ type: string; customType: string; details: unknown }> = [];
  const context = {
    sessionManager: {
      getSessionId: () => "resumed-session",
      getSessionFile: () => undefined,
      getEntries: () => entries,
    },
  };
  const pi = fakePi();
  const confirmed: MailDelivery[] = [];
  registerPhuxMail(pi.api, {
    env: { PHUX_TERMINAL_ID: "7" },
    wait: scripted([first, replay]).wait,
    confirm: async (delivery) => { confirmed.push(delivery); },
  });
  try {
    pi.fire("session_start", context);
    await settle();
    assert.equal(pi.sent.length, 1);
    assert.deepEqual(confirmed, [], "the follow-up queue is not a session record");
    entries.push({ type: "custom_message", customType: PHUX_MAIL_CUSTOM_TYPE, details: { ids: first.ids } });
    const deadline = Date.now() + 3000;
    while (confirmed.length < 2) {
      assert.ok(Date.now() < deadline, "the recorded message was not confirmed");
      await new Promise((resolve) => setTimeout(resolve, 5));
    }
    assert.deepEqual(confirmed, [first, replay]);
    assert.equal(pi.sent.length, 1);
  } finally {
    pi.fire("session_shutdown");
  }
});
