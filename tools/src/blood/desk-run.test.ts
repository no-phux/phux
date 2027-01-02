import { expect, test } from "bun:test";
import { join } from "node:path";
import { DESKTOP } from "./desk.ts";
import { elsewhere, idleWaits, isGood, reasons, summary } from "./desk-run.ts";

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
  const allowed = reasons(["far=no ssh there"], "--may-skip");
  expect(isGood([passed, skipped], none, "here")).toBe(true);
  expect(isGood([passed, skipped], none, "ci")).toBe(false);
  expect(isGood([passed, skipped], allowed, "ci")).toBe(true);
  expect(isGood([passed, failed], none, "here")).toBe(false);
  expect(summary([skipped], allowed)[0]).toContain("(allowed: no ssh there)");
  expect(() => reasons(["far"], "--may-skip")).toThrow("--may-skip needs");
});

test("one that is red for now has to be, or it comes off the list", () => {
  const red = reasons(["rows=not written yet"], "--red");
  expect(isGood([passed, failed], none, "ci", red)).toBe(true);
  expect(isGood([passed, { ...failed, name: "other" }], none, "ci", red)).toBe(false);
  expect(isGood([{ ...passed, name: "rows" }], none, "ci", red)).toBe(false);
  expect(summary([failed], none, red)[0]).toContain("(allowed: not written yet)");
  expect(summary([{ ...passed, name: "rows" }], none, red)[0]).toContain("take it out");
});

test("a script for one system runs there alone, and says why", () => {
  const text = "# A picture.\n# only linux: a Mac takes a real one\nfocus\n";
  expect(elsewhere(text, "darwin")).toBe("only for linux: a Mac takes a real one");
  expect(elsewhere(text, "linux")).toBe("");
  expect(elsewhere("focus\n", "darwin")).toBe("");
  const other = { name: "screenshot", status: "elsewhere", why: "only for linux: x" } as const;
  expect(isGood([passed, other], none, "ci")).toBe(true);
});

test("no wait is for what the line typed before it shows", () => {
  expect(idleWaits("type echo done\nkey enter\nwait $\nwait done\n")).toEqual([
    "line 4: wait done",
  ]);
  expect(idleWaits("type echo\nlinux type  a\nkey enter\nshot a.png\nmac wait a")).toEqual([
    "line 5: mac wait a",
  ]);
  // The shell may not have shown the line yet when `gone` looks.
  expect(idleWaits("type clear; echo a\nkey enter\ngone clear\nwait a")).toEqual([
    "line 4: wait a",
  ]);
  // Not sent yet, off the screen, only in the answer, or after something else was done.
  expect(idleWaits("type a\nwait a")).toEqual([]);
  expect(idleWaits("type clear; echo a\nkey enter\ngone old\nwait a")).toEqual([]);
  expect(idleWaits("type echo a$((1+1))\nkey enter\nwait a2")).toEqual([]);
  expect(idleWaits("type a\nkey enter\nrun new-pane\nwait a")).toEqual([]);
});

test("the scripts of the app have none", async () => {
  const scripts = [...new Bun.Glob("scripts/**/*.desk").scanSync(DESKTOP)];
  expect(scripts.length).toBeGreaterThan(50);
  for (const path of scripts)
    expect([path, idleWaits(await Bun.file(join(DESKTOP, path)).text())]).toEqual([path, []]);
});
