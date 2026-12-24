import { expect, test } from "bun:test";
import { outdated } from "./desk-store.ts";

const files = [1, 2, 3, 4].map((written) => ({ path: `f${written}`, bytes: 10, written }));

test("a store within its limit is left alone", () => {
  expect(outdated(files, 40, 10)).toEqual([]);
});

test("above it only the newest objects stay", () => {
  expect(outdated(files, 39, 20)).toEqual(["f2", "f1"]);
});
