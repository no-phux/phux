import { expect, test } from "bun:test";

import { OpenCodeTranscript, type OpenCodeMessage } from "../src/transcript.js";

const user: OpenCodeMessage = { type: "user", id: "u", text: "mend it" };

function assistant(content: OpenCodeMessage["content"], completed?: number): OpenCodeMessage {
  return { type: "assistant", id: "a", content, time: completed === undefined ? {} : { completed } };
}

test("a reply is told as it grows, and each state of it once", () => {
  let at = 0;
  const transcript = new OpenCodeTranscript("default", () => at);
  expect(transcript.look([user]).map((data) => data.entry)).toEqual([
    { id: "u", role: "user", text: "mend it", truncated: false, final: true },
  ]);
  expect(transcript.look([user, assistant([{ type: "text", text: "I" }])]).map((data) => data.entry.final)).toEqual([false]);
  at = 100;
  expect(transcript.look([user, assistant([{ type: "text", text: "I lo" }])])).toEqual([]);
  at = 400;
  expect(transcript.look([user, assistant([{ type: "text", text: "I look" }])]).map((data) => data.entry.text)).toEqual(["I look"]);
  const done = [user, assistant([{ type: "text", text: "I looked." }], 1)];
  expect(transcript.look(done).map((data) => [data.entry.id, data.entry.text, data.entry.final])).toEqual([["a-0", "I looked.", true]]);
  expect(transcript.look(done)).toEqual([]);
});

test("a tool has its name, one line and how it went, and what it wrote only when all is asked for", () => {
  const messages = (status: string): OpenCodeMessage[] => [assistant([{
    type: "tool", id: "t", name: "bash",
    state: { status, input: { command: "just test" }, content: [{ type: "text", text: "SECRET" }] },
  }])];
  const plain = new OpenCodeTranscript("default");
  expect(plain.look(messages("streaming"))).toEqual([]);
  expect(plain.look(messages("running"))[0]?.entry.tool).toEqual({ name: "bash", call_id: "t", summary: "just test", status: "running", output: "" });
  const [ended] = plain.look(messages("completed"));
  expect([ended?.entry.tool?.status, ended?.entry.tool?.output, ended?.entry.final]).toEqual(["ok", "", true]);
  expect(new OpenCodeTranscript("full").look(messages("completed"))[0]?.entry.tool?.output).toBe("SECRET");
});

test("a patch and what was written into a file are not told", () => {
  const input = { patchText: "PATCH", content: "BODY", dry: true };
  const told = new OpenCodeTranscript("default").look([assistant([{ type: "tool", id: "t", name: "patch", state: { status: "completed", input } }], 1)]);
  expect(told[0]?.entry.tool?.summary).toBe("dry=true");
});

test("a long session begins with its last messages, and nothing of it is told twice", () => {
  const transcript = new OpenCodeTranscript("default");
  const messages = Array.from({ length: 400 }, (_, index): OpenCodeMessage => ({ type: "user", id: `u${index}`, text: `${index}` }));
  const told = transcript.look(messages);
  expect(told.length).toBeLessThan(100);
  expect(told.at(-1)?.entry.text).toBe("399");
  expect(transcript.look(messages)).toEqual([]);
});
