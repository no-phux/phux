import { expect, test } from "bun:test";
import { differences, lost, unexpected } from "./beside-stable.ts";

const stable = { both: null, icon: null, old: "no", neither: "no" };
const next = { both: null, icon: "no icon", old: null, neither: "no" };

test("only what the phux that is out does is asked of the next", () => {
  expect(lost(stable, next)).toEqual(["icon"]);
  expect(lost(stable, {})).toEqual(["both", "icon"]);
});

test("the phux that is out fails only what it is known to fail", () => {
  expect(unexpected({ both: null }, {})).toEqual([]);
  expect(unexpected(stable, {})).toEqual(["old", "neither"]);
  expect(unexpected(stable, { old: "why", neither: "why" })).toEqual([]);
  expect(unexpected(stable, { old: "why", neither: "why", both: "why" })).toEqual(["both"]);
  expect(unexpected({}, { gone: "why" })).toEqual(["gone"]);
});

test("the table names what fails with either", () => {
  const table = differences(stable, next);
  expect(table).toContain("| icon | passes | fails |");
  expect(table).toContain("| old | fails | passes |");
  expect(table).not.toContain("| both |");
  expect(differences({ both: null }, { both: null })).toContain("all pass with both");
});
