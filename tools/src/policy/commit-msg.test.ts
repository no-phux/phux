import { expect, test } from "bun:test";
import { git } from "../lib/git.ts";
import { ROOT } from "../lib/repo.ts";
import { commitMsgProblems } from "./commit-msg.ts";

test("conventional lower-case headers pass", () => {
  for (const header of [
    "fix(cli): keep the pane",
    "feat!: drop the old flag",
    "refactor(rune,config): share theme slots",
    "chore: iOS bundle id",
    "docs: say why",
  ]) {
    expect(commitMsgProblems(`${header}\n\nBody. Long line ${"x".repeat(200)}\n`)).toEqual([]);
  }
});

test("merges, reverts, autosquash, comments and git scissors are skipped", () => {
  for (const message of [
    "Merge branch 'main' into x",
    'Revert "fix: a"',
    "fixup! fix: a",
    "squash! fix: a",
    "# Please enter the commit message\nfix: real header",
    "fix(cli): ok\n# comment right after header\n\nBody after blank line\n",
    "fix(cli): ok\n# ------------------------ >8 ------------------------\ndiff --git a/x b/x\n+line\n",
  ]) {
    expect(commitMsgProblems(message)).toEqual([]);
  }
});

test("each broken rule is named", () => {
  expect(commitMsgProblems("fix(cli): Keep the pane")).toEqual([
    "subject must start lower case (no sentence case or leading acronym)",
  ]);
  expect(commitMsgProblems("feat: ACME support")).toHaveLength(1);
  expect(commitMsgProblems("fix: done.")).toEqual(["subject must not end with a period"]);
  expect(commitMsgProblems("fix(CLI): a")).toEqual(["scope `CLI` must be lower case"]);
  expect(commitMsgProblems("fix(): a")).toEqual(["scope must not be empty"]);
  expect(commitMsgProblems("fix( ): a")).toEqual(["scope must not be empty"]);
  expect(commitMsgProblems("fix(my scope): a")).toEqual([
    "scope `my scope` must not contain whitespace",
  ]);
  expect(commitMsgProblems("feature: a")[0]).toStartWith("type `feature` is not one of");
  expect(commitMsgProblems("Add the thing")).toEqual([
    "header must be `type(scope): subject`, e.g. `fix(cli): ...`",
  ]);
  expect(commitMsgProblems(`fix: ${"a".repeat(120)}`)[0]).toStartWith("header is 125 characters");
  expect(commitMsgProblems("fix(cli): ok\nBody without blank line")).toEqual([
    "body and footer must be separated from the header by a blank line",
  ]);
  expect(commitMsgProblems("fix(cli): ok\n# comment\nBody without blank line")).toEqual([
    "body and footer must be separated from the header by a blank line",
  ]);
});

test("CRLF line endings are handled without false positives or misses", () => {
  expect(commitMsgProblems("fix(cli): ok\r\n\r\nBody line 1\r\nBody line 2\r\n")).toEqual([]);
  expect(commitMsgProblems("fix(cli): ok\r\nBody without blank\r\n")).toEqual([
    "body and footer must be separated from the header by a blank line",
  ]);
  expect(commitMsgProblems("fix(cli): ok.\r\n")).toEqual(["subject must not end with a period"]);
});

test("the local rules accept recent history on main", () => {
  // On another branch HEAD has its own commits too, which no pull request has checked.
  const main = git(
    ["for-each-ref", "--format=%(refname)", "refs/remotes/origin/main"],
    ROOT,
  ).trim();
  const from = main === "" ? "HEAD" : main;
  const subjects = git(["log", "--no-merges", "--format=%s", "-500", from], ROOT)
    .split("\n")
    .filter(Boolean);
  // ba518ad3c was pushed without commitlint, and history on main is not rewritten.
  const pushed = "film: make The Interval, a procedural study of one keystroke";
  const refused = subjects.filter((s) => s !== pushed && commitMsgProblems(s).length > 0);
  expect(refused).toEqual([]);
});
