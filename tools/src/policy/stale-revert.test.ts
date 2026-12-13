// stale-revert against a scratch repo replaying the #3338 shape: a branch
// rebased onto main that still carries the old copy of another PR's file.
import { afterAll, expect, test } from "bun:test";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { git } from "../lib/git.ts";
import { staleReverts, waived } from "./stale-revert.ts";

const dir = mkdtempSync(join(tmpdir(), "phux-stale-revert-"));
afterAll(() => rmSync(dir, { recursive: true, force: true }));

const g = (...args: string[]) => git(["-c", "user.name=t", "-c", "user.email=t@t", ...args], dir);
function commit(message: string, files: Record<string, string>): string {
  for (const [path, body] of Object.entries(files)) writeFileSync(join(dir, path), body);
  g("add", "-A");
  g("commit", "-q", "-m", message);
  return g("rev-parse", "HEAD").trim();
}

const old = 'fn run() {\n    eprintln!("error");\n    exit(1);\n    cleanup();\n}\n';
const fixed =
  'fn run() {\n    eprintln!("no server: run phux start");\n    exit(2);\n    cleanup_all();\n}\n';

g("init", "-q", "-b", "main");
commit("feat: run", { "run.rs": old, "other.rs": "one\n" });
const base = g("rev-parse", "HEAD").trim();
const fix = commit("fix(cli): say what to run next (#3332)", { "run.rs": fixed });

test("a branch carrying the old copy of a newer fix is caught", () => {
  g("checkout", "-q", "-b", "stale", fix);
  commit("feat(rune): paste", { "run.rs": old, "other.rs": "two\n" });
  const [finding, ...rest] = staleReverts(dir, fix, "HEAD");
  expect(rest).toEqual([]);
  expect(finding?.commit).toBe(fix);
  expect(finding?.restored).toBe(3);
  expect(finding?.files).toEqual(["run.rs"]);
});

test("editing the same lines further passes", () => {
  g("checkout", "-q", "-b", "further", fix);
  commit("fix(cli): sharper words", {
    "run.rs": fixed
      .replace("run phux start", "start it with phux start")
      .replace("exit(2)", "exit(3)"),
  });
  expect(staleReverts(dir, fix, "HEAD")).toEqual([]);
});

test("a change to other lines passes", () => {
  g("checkout", "-q", "-b", "fresh", base);
  commit("feat: other", { "other.rs": "three\n" });
  expect(staleReverts(dir, base, "HEAD")).toEqual([]);
});

test("a deliberate revert waives only what it names", () => {
  const finding = {
    commit: fix,
    subject: "fix(cli): say (#3332)",
    restored: 3,
    added: 3,
    files: [],
  };
  expect(waived("revert: put back the old errors", finding)).toBe(true);
  expect(waived('Revert "fix(cli): say"', finding)).toBe(true);
  expect(waived("feat: x\n\nReverts: #3332", finding)).toBe(true);
  expect(waived("feat: x\n\nReverts no-phux/phux#3332", finding)).toBe(true);
  expect(waived(`feat: x\n\nThis reverts commit ${fix}.`, finding)).toBe(true);
  expect(waived(`feat: x\n\nReverts: ${fix.slice(0, 9)}`, finding)).toBe(true);
  expect(waived("feat: x\n\nReverts: #3331", finding)).toBe(false);
  expect(waived("feat: revert nothing", finding)).toBe(false);
});
