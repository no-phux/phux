import { expect, test } from "bun:test";
import { misfits } from "./schema.ts";

const pane = {
  type: "object",
  properties: {
    id: { type: "string", description: "its name" },
    size: { type: ["integer", "null"], minimum: 1, maximum: 9 },
    how: { enum: ["a", "b"] },
  },
  required: ["id"],
};
const panes = { type: "object", properties: { all: { type: "array", items: pane } } };

test("a document that fits has nothing amiss", () => {
  expect(
    misfits(panes, {
      all: [
        { id: "x", size: null },
        { id: "y", size: 9, how: "b" },
      ],
    }),
  ).toEqual([]);
  expect(misfits({ anyOf: [pane, { type: "string" }] }, "x")).toEqual([]);
  expect(misfits({}, { any: 1 })).toEqual([]);
});

test("what is missing, new, or of another kind is named with its place", () => {
  const wrong = {
    all: [
      { size: 10, how: "c", new: 1 },
      { id: 3, size: 1.5 },
    ],
  };
  expect(misfits(panes, wrong)).toEqual([
    "$.all[0].id is missing",
    "$.all[0].size: 10 > 9",
    '$.all[0].how: "c" is none of those that are named',
    "$.all[0].new is not in the schema",
    "$.all[1].id is 3, not string",
    "$.all[1].size is 1.5, not integer or null",
  ]);
  expect(misfits({ anyOf: [pane, { type: "string" }] }, {})).toEqual(["$.id is missing"]);
});

test("a rule that is not known is no silent yes", () => {
  expect(misfits({ type: "string", pattern: "^a" }, "b")).toEqual([
    "$: this check does not know pattern",
  ]);
});
