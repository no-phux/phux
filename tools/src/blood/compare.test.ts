import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";
import { changes, page, parseRecorded } from "./compare.ts";

test("only what passed before can be lost", () => {
  const before = { probes: { a: true, b: false }, suites: { s: true } };
  const now = { probes: { a: false, b: true, c: false }, suites: { s: true } };
  expect(changes(before, now)).toEqual({ lost: ["a"], gained: ["b"] });
});

test("the page is the one the recorded results give", () => {
  const recorded = parseRecorded(readFileSync(repoPath("blood/parity/results.json"), "utf8"));
  expect(readFileSync(repoPath("blood/parity/README.md"), "utf8")).toBe(page(recorded));
});
