import { afterAll, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { git } from "../lib/git.ts";
import { detect } from "./detect.ts";
import { lastGreen } from "./last-green.ts";

const repo = mkdtempSync(join(tmpdir(), "phux-last-green-"));
afterAll(() => rmSync(repo, { recursive: true, force: true }));
git(["init", "--quiet"], repo);

function commit(path: string): string {
  mkdirSync(dirname(join(repo, path)), { recursive: true });
  writeFileSync(join(repo, path), path);
  git(["add", "--all"], repo);
  const who = ["-c", "user.email=routing@example.invalid", "-c", "user.name=Routing Test"];
  git([...who, "-c", "commit.gpgsign=false", "commit", "--quiet", "--no-verify", "-m", path], repo);
  return git(["rev-parse", "HEAD"], repo).trim();
}

const old = commit("old");
const first = commit("tools/src/routing/last-green.ts");
const phone = commit("clients/rune/src/main.rs");
const docs = commit("docs/a.md");
const head = commit("docs/b.md");

const passed = (...shas: string[]) => ({
  json(path: string) {
    expect(path).toStartWith("repos/no-phux/phux/actions/workflows/rune-macos.yml/runs?");
    expect(path).toContain("branch=main&event=push&status=success");
    return { workflow_runs: shas.map((head_sha) => ({ head_sha })) };
  },
});
const since = (...shas: string[]) =>
  lastGreen("rune-macos.yml", "no-phux/phux", docs, passed(...shas), repo);

function changed(...shas: string[]) {
  const event = join(repo, ".git/event.json");
  writeFileSync(event, JSON.stringify({ before: docs, after: head }));
  return detect("push", event, repo, () => since(...shas));
}

test("a run that gave way leaves no hole: the next push looks at its changes too", () => {
  expect(changed(first)).toEqual({
    kind: "paths",
    paths: ["clients/rune/src/main.rs", "docs/a.md", "docs/b.md"],
  });
  expect(changed(docs)).toEqual({ kind: "paths", paths: ["docs/b.md"] });
});

test("the newest green commit before the push counts, in whatever order they come", () => {
  expect(since(first, phone)).toBe(phone);
  expect(since(phone, first)).toBe(phone);
  // A rerun of the push itself, or a later one, is not before it.
  expect(since(head, first)).toBe(first);
});

test("without a green commit that can be trusted everything is tried", () => {
  // Planned from its own push alone.
  expect(since(old)).toBeUndefined();
  expect(since("no commit")).toBeUndefined();
  expect(changed()).toMatchObject({ kind: "full" });
});
