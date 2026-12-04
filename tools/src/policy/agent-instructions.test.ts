// Root agent instructions stay minimal. A blinded ablation (3 replicates x
// 2 real tasks x {6 KB, 0.9 KB, 0.1 KB} of AGENTS.md) scored the same at
// every size: the gates (worktree-owner refusal, commit-msg hook, docs-check,
// policy tests) carried the rules, not the prose. A rule an agent keeps
// breaking becomes a test, lint or hook; it does not go back in here.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath, ROOT } from "../lib/repo.ts";

/** Bytes. Raising it needs an ablation that shows the extra text pays. */
const BUDGET = 512;

/** Files agent harnesses load into every session on their own. */
const AUTOLOADED =
  /(^|\/)(AGENTS|CLAUDE|GEMINI)\.md$|(^|\/)\.cursorrules$|^\.cursor\/rules\/|^\.github\/copilot-instructions\.md$/;

/** Product copies under these trees are shipped to users, not loaded here. */
const SHIPPED = /^(distros|integrations|examples|packaging)\//;

test("AGENTS.md stays under its byte budget", () => {
  expect(readFileSync(repoPath("AGENTS.md")).byteLength).toBeLessThanOrEqual(BUDGET);
});

test("CLAUDE.md only imports AGENTS.md", () => {
  expect(readFileSync(repoPath("CLAUDE.md"), "utf8")).toBe("@AGENTS.md\n");
});

test("only the root carries auto-loaded agent instructions", () => {
  const listed = Bun.spawnSync(["git", "-C", ROOT, "ls-files", "-z"]).stdout.toString();
  const found = listed.split("\0").filter((path) => AUTOLOADED.test(path) && !SHIPPED.test(path));
  expect(found.toSorted()).toEqual(["AGENTS.md", "CLAUDE.md"]);
});
