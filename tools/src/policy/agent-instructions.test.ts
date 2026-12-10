// Root agent instructions stay minimal. A blinded ablation (3 replicates x
// 2 real tasks x {6 KB, 0.9 KB, 0.1 KB} of AGENTS.md) scored the same at
// every size: the gates (worktree-owner refusal, commit-msg hook, docs-check,
// policy tests) carried the rules, not the prose. A rule an agent keeps
// breaking becomes a test, lint or hook; it does not go back in here.
import { expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { repoPath, ROOT } from "../lib/repo.ts";

/** Bytes. Raising it needs an ablation that shows the extra text pays. */
const BUDGET = 512;

/** Bytes. `.opencode/agents/rune-upstream.md` stays concise; enforceable rules live in permissions/tests. */
const RUNE_UPSTREAM_AGENT_BUDGET = 8192;

/** Completed-epic specs and pure code-restatement docs deleted after audit + ablation. */
const RETIRED_AGENT_DOCS = [
  "docs/architecture-end-state.md",
  "docs/architecture-materialization.md",
  "docs/architecture-qualification.md",
  "docs/architecture-qualification-evidence.md",
  "docs/extension-platform.md",
  "clients/rune/END_STATE.md",
  "clients/rune/FEATURES.md",
  "clients/rune/MOBILE_NAVIGATION.md",
  "clients/rune/ios/COMPOSER_QUALIFICATION.md",
  "crates/phux-server-testkit/README.md",
  "tools/README.md",
] as const;

/** Files agent harnesses load into every session on their own (case-insensitive for APFS). */
const AUTOLOADED =
  /(^|\/)(agents|claude|gemini)\.md$|(^|\/)\.cursorrules$|^\.cursor\/rules\/|^\.github\/copilot-instructions\.md$/i;

/** Product copies under these trees are shipped to users, not loaded here. */
const SHIPPED = /^(distros|integrations|examples|packaging)\//;

/**
 * Published user guide whose filename collides case-insensitively with
 * AGENTS.md on macOS APFS (docs.phux.sh/agents). Tracked explicitly so no
 * other lowercase agents.md / claude.md / gemini.md slips into the tree.
 */
const CASE_COLLISION_ALLOWLIST = new Set(["docs/agents.md"]);

test("AGENTS.md stays under its byte budget", () => {
  expect(readFileSync(repoPath("AGENTS.md")).byteLength).toBeLessThanOrEqual(BUDGET);
});

test("CLAUDE.md only imports AGENTS.md", () => {
  expect(readFileSync(repoPath("CLAUDE.md"), "utf8")).toBe("@AGENTS.md\n");
});

test("only the root carries auto-loaded agent instructions", () => {
  const listed = Bun.spawnSync(["git", "-C", ROOT, "ls-files", "-z"]).stdout.toString();
  const found = listed
    .split("\0")
    .filter(
      (path) => AUTOLOADED.test(path) && !SHIPPED.test(path) && !CASE_COLLISION_ALLOWLIST.has(path),
    );
  expect(found.toSorted()).toEqual(["AGENTS.md", "CLAUDE.md"]);
});

test("rune-upstream agent prompt stays under its byte budget", () => {
  expect(
    readFileSync(repoPath(".opencode/agents/rune-upstream.md")).byteLength,
  ).toBeLessThanOrEqual(RUNE_UPSTREAM_AGENT_BUDGET);
});

test("retired epic and restatement docs do not return", () => {
  const present = RETIRED_AGENT_DOCS.filter((rel) => existsSync(repoPath(rel)));
  expect(present).toEqual([]);
});
