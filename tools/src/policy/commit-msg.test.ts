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

test("merges, reverts, autosquash and comment lines are skipped", () => {
  for (const message of [
    "Merge branch 'main' into x",
    'Revert "fix: a"',
    "fixup! fix: a",
    "squash! fix: a",
    "# Please enter the commit message\nfix: real header",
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
  expect(commitMsgProblems("feature: a")[0]).toStartWith("type `feature` is not one of");
  expect(commitMsgProblems("Add the thing")).toEqual([
    "header must be `type(scope): subject`, e.g. `fix(cli): ...`",
  ]);
  expect(commitMsgProblems(`fix: ${"a".repeat(120)}`)[0]).toStartWith("header is 125 characters");
});

test("the local rules accept recent history on main", () => {
  const subjects = git(["log", "--no-merges", "--format=%s", "-500", "HEAD"], ROOT)
    .split("\n")
    .filter(Boolean);
  expect(subjects.filter((s) => commitMsgProblems(s).length > 0)).toEqual([]);
});
