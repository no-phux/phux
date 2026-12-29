import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath } from "../../lib/repo.ts";
import { type Change, type Cut, take } from "./chat.ts";
import { encode } from "./wire.ts";

test("a picture and what changes in it are what the server and the app make of them", () => {
  const file = repoPath("crates/phux-protocol/tests/v2/talk.json");
  const { cut, chunks, after } = JSON.parse(readFileSync(file, "utf8")) as {
    cut: Cut;
    chunks: { changes: Change[] }[];
    after: Cut;
  };
  const changes = chunks.flatMap((chunk) => chunk.changes);
  expect(changes.reduce(take, cut)).toEqual(after);
});

test("a message is written as the schema says", () => {
  const key = `${"a".repeat(25)}q`;
  // Its length and type, then fields: number, form, length, value.
  expect(encode("SESSION_READ", { request_id: 7, session: key }).toString("hex")).toBe(
    `0000001b5a01040400000007040410${"00".repeat(15)}04`,
  );
  expect(encode("VIEW_CLOSE", { stream: Buffer.alloc(8, 1) }).toString("hex")).toBe(
    `0000000c60020408${"01".repeat(8)}`,
  );
});
