import { describe, expect, test } from "bun:test";

import { applyServerEvent, applyV1Event, deletedSessionId, formAsk, permissionAsk } from "../src/events.js";
import type { OpenCodeLifecycle } from "../src/lifecycle.js";

describe("V2 server events", () => {
  test("busy and idle become prompt and stop", async () => {
    const lifecycle = fakeLifecycle();
    await applyServerEvent(lifecycle, { type: "session.status", data: { sessionID: "ses", status: { type: "busy" } } });
    await applyServerEvent(lifecycle, { type: "session.idle", data: { sessionID: "ses" } });
    expect(lifecycle.calls).toEqual([
      ["observeState", "ses", "working"],
      ["observeState", "ses", "idle"],
    ]);
  });

  test("permission and delete use the session id on the event", async () => {
    const lifecycle = fakeLifecycle();
    await applyServerEvent(lifecycle, {
      type: "permission.asked",
      data: { sessionID: "ses", id: "perm", action: "bash", message: "run tests" },
    });
    await applyServerEvent(lifecycle, { type: "session.deleted", data: { sessionID: "ses" } });
    expect(lifecycle.calls[0]).toEqual(["ask", "ses", { kind: "permission", id: "perm", question: "run tests" }]);
    expect(lifecycle.calls[1]).toEqual(["deleteSession", "ses"]);
    expect(deletedSessionId({ type: "session.deleted", data: { sessionID: "ses" } })).toBe("ses");
  });

  test("ignores unrelated events", async () => {
    const lifecycle = fakeLifecycle();
    await applyServerEvent(lifecycle, { type: "session.created", data: { sessionID: "ses" } });
    await applyServerEvent(lifecycle, { type: "session.deleted", data: {} });
    expect(lifecycle.calls).toEqual([]);
    expect(deletedSessionId({ type: "session.status", data: { sessionID: "ses" } })).toBeUndefined();
  });
});

describe("what 2.x asks", () => {
  const options = [{ value: "teal", label: "Teal" }, { value: "amber", label: "Amber" }];
  const field = { key: "q0", type: "string", title: "Accent", description: "Which colour?", custom: true, options };
  const form = (...fields: object[]) => ({ id: "frm_1", sessionID: "ses", title: "Questions", fields });

  test("one question has its text and choices, and an answer to it", () => {
    const ask = formAsk(form(field));
    expect(ask.data).toEqual({ kind: "question", id: "frm_1", question: "Which colour?", suggestions: ["Teal", "Amber"] });
    expect(ask.reply?.("Amber")).toEqual({ q0: "amber" });
    expect(ask.reply?.("Violet")).toEqual({ q0: "Violet" });
    expect(() => formAsk(form({ ...field, custom: false })).reply?.("Violet")).toThrow();
    expect(formAsk(form({ key: "name", type: "string", title: "Name?" })).reply?.("x")).toEqual({ name: "x" });
  });

  test("what phux cannot show whole or answer is told without an answer", () => {
    expect(formAsk(form(field, { ...field, key: "q1", description: "How large?" }))).toEqual({
      id: "frm_1", data: { kind: "question", id: "frm_1", question: "Which colour?\nHow large?" },
    });
    for (const change of [
      { type: "multiselect" }, { when: [{ key: "x", op: "eq", value: "y" }] }, { hidden: true },
      { description: "x".repeat(1_001) }, { options: [options[0], options[0]] },
      { options: [{ value: "a", label: "two\nlines" }] }, { options: Array.from({ length: 17 }, (_, n) => ({ value: `${n}`, label: `${n}` })) },
    ]) {
      expect([change, formAsk(form({ ...field, ...change })).reply]).toEqual([change, undefined]);
    }
    expect(permissionAsk({ id: "per_1", action: "bash", resources: ["ls", "pwd"] })).toEqual({
      id: "per_1", data: { kind: "permission", id: "per_1", question: "bash: ls: pwd" },
    });
  });

  test("a form is asked, and over with its reply", async () => {
    const lifecycle = fakeLifecycle();
    await applyServerEvent(lifecycle, { type: "form.created", data: { form: form(field) } });
    await applyServerEvent(lifecycle, { type: "form.replied", data: { sessionID: "ses", id: "frm_1", answer: {} } });
    expect(lifecycle.calls).toEqual([["ask", "ses", formAsk(form(field)).data], ["observeState", "ses", "working"]]);
  });
});

describe("OpenCode 1.x plugin events", () => {
  test("status, asks and delete read the 1.19 event properties", async () => {
    const lifecycle = fakeLifecycle();
    await applyV1Event(lifecycle, { type: "session.status", properties: { sessionID: "ses", status: { type: "busy" } } });
    await applyV1Event(lifecycle, {
      type: "permission.asked",
      properties: { id: "per_1", sessionID: "ses", permission: "bash", patterns: ["ls -la"], metadata: {} },
    });
    await applyV1Event(lifecycle, { type: "permission.replied", properties: { sessionID: "ses", requestID: "per_1", reply: "once" } });
    await applyV1Event(lifecycle, {
      type: "question.asked",
      properties: { id: "que_1", sessionID: "ses", questions: [{ question: "Which?", options: [{ label: "a" }, { label: "b" }] }] },
    });
    await applyV1Event(lifecycle, { type: "session.idle", properties: { sessionID: "ses" } });
    await applyV1Event(lifecycle, { type: "session.deleted", properties: { info: { id: "ses" } } });
    expect(lifecycle.calls).toEqual([
      ["observeState", "ses", "working"],
      ["ask", "ses", { kind: "permission", id: "per_1", question: "bash: ls -la" }],
      ["observeState", "ses", "working"],
      ["ask", "ses", { kind: "question", id: "que_1", question: "Which?", suggestions: ["a", "b"] }],
      ["observeState", "ses", "idle"],
      ["deleteSession", "ses"],
    ]);
  });

  test("ignores events without a session", async () => {
    const lifecycle = fakeLifecycle();
    await applyV1Event(lifecycle, { type: "session.idle", properties: {} });
    await applyV1Event(lifecycle, { type: "permission.asked" });
    expect(lifecycle.calls).toEqual([]);
  });
});

function fakeLifecycle() {
  const calls: unknown[][] = [];
  const lifecycle = {
    calls,
    observeState: (sessionId: string, state: string) => {
      calls.push(["observeState", sessionId, state]);
      return Promise.resolve();
    },
    ask: (sessionId: string, data: Readonly<Record<string, unknown>>) => {
      calls.push(["ask", sessionId, data]);
      return Promise.resolve();
    },
    deleteSession: (sessionId: string) => {
      calls.push(["deleteSession", sessionId]);
      return Promise.resolve();
    },
  };
  return lifecycle as OpenCodeLifecycle & { calls: unknown[][] };
}
