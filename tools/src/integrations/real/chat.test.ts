import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath } from "../../lib/repo.ts";
import { type Block, type Change, type Cut, newestSession, take } from "./chat.ts";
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

test("a session that was just made has said nothing yet, and is the one of its pane", () => {
  const session = (alias: number, status: Block["status"]): Block => ({
    block: {
      key: `s${alias}`,
      alias,
      bound_to: "pane",
      made_by: { creator: "phux.agent", flavor: "session" },
    },
    asks: [],
    status,
  });
  const old = session(2, { detail: { over: true } });
  const other = { ...session(4, null), block: { ...session(4, null).block, bound_to: "other" } };
  expect(newestSession([old, session(3, null), other], "pane")?.block.key).toBe("s3");
  expect(newestSession([old], "pane")).toBeUndefined();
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
