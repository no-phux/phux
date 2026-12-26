import { expect, test } from "bun:test";
import { allowedSkips, elsewhere, isGood, summary } from "./desk-run.ts";

const passed = { name: "tabs", status: "passed" } as const;
const skipped = { name: "far", status: "skipped", why: "phux has no `host-pipe`" } as const;
const failed = { name: "rows", status: "failed", why: "exit 1" } as const;
const none = new Map<string, string>();

test("a skipped script is named with its reason and never counted as passed", () => {
  expect(summary([passed, skipped], none)).toEqual([
    "skipped: far: phux has no `host-pipe`",
    "1 passed, 1 skipped, 0 elsewhere, 0 failed",
  ]);
});

test("in CI a skip fails, unless the workflow says why it may be", () => {
  const allowed = allowedSkips(["far=no ssh there"]);
  expect(isGood([passed, skipped], none, "here")).toBe(true);
  expect(isGood([passed, skipped], none, "ci")).toBe(false);
  expect(isGood([passed, skipped], allowed, "ci")).toBe(true);
  expect(isGood([passed, failed], none, "here")).toBe(false);
  expect(summary([skipped], allowed)[0]).toContain("(allowed: no ssh there)");
  expect(() => allowedSkips(["far"])).toThrow();
});

test("a script for one system runs there alone, and says why", () => {
  const text = "# A picture.\n# only linux: a Mac takes a real one\nfocus\n";
  expect(elsewhere(text, "darwin")).toBe("only for linux: a Mac takes a real one");
  expect(elsewhere(text, "linux")).toBe("");
  expect(elsewhere("focus\n", "darwin")).toBe("");
  const newer = "# only 2.0: a creator\nfocus\n";
  expect(elsewhere(newer, "linux")).toBe("only for 2.0: a creator");
  expect(elsewhere(newer, "linux", "2.0")).toBe("");
  const other = { name: "screenshot", status: "elsewhere", why: "only for linux: x" } as const;
  expect(isGood([passed, other], none, "ci")).toBe(true);
});
