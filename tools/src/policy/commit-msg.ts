// The commit-msg hook: the rules of commitlint.config.mjs that a commit
// header breaks most often, checked locally with no npm install. CI's
// commitlint job (.github/workflows/commitlint.yml) stays the authority; this
// only moves the common failures from the PR to the commit.
import { readFileSync } from "node:fs";
import { Failure } from "../lib/command.ts";

/** @commitlint/config-conventional's type-enum. */
const TYPES = [
  "build",
  "chore",
  "ci",
  "docs",
  "feat",
  "fix",
  "perf",
  "refactor",
  "revert",
  "style",
  "test",
] as const;

/** commitlint.config.mjs header-max-length. */
const MAX_HEADER = 120;

/** Headers commitlint's default ignores skip: merges, reverts, autosquash. */
const IGNORED = /^(Merge |Revert "|(fixup|squash|amend)! )/;

const HEADER = /^(?<type>[^(!:]+)(\((?<scope>[^)]*)\))?!?: (?<subject>.*)$/;

/** Every problem with a commit message's header; empty when it passes. */
export function commitMsgProblems(message: string): string[] {
  const header =
    message
      .split("\n")
      .find((line) => !line.startsWith("#"))
      ?.trimEnd() ?? "";
  if (IGNORED.test(header)) return [];
  const problems: string[] = [];
  if (header.length > MAX_HEADER) {
    problems.push(`header is ${header.length} characters; the limit is ${MAX_HEADER}`);
  }
  const parts = HEADER.exec(header)?.groups;
  if (parts === undefined) {
    return [...problems, "header must be `type(scope): subject`, e.g. `fix(cli): ...`"];
  }
  const { type = "", scope, subject = "" } = parts;
  if (!(TYPES as readonly string[]).includes(type)) {
    problems.push(`type \`${type}\` is not one of ${TYPES.join(", ")}`);
  }
  if (scope !== undefined && scope !== scope.toLowerCase()) {
    problems.push(`scope \`${scope}\` must be lower case`);
  }
  if (subject.trim() === "") problems.push("subject is empty");
  if (/^\p{Lu}/u.test(subject)) {
    problems.push("subject must start lower case (no sentence case or leading acronym)");
  }
  if (subject.endsWith(".")) problems.push("subject must not end with a period");
  return problems;
}

/** The hook entry point: fail with every problem in the message file. */
export function commitMsgCheck(file: string): number {
  const problems = commitMsgProblems(readFileSync(file, "utf8"));
  if (problems.length > 0) {
    throw new Failure(
      ["commit message refused (commitlint.config.mjs):", ...problems.map((p) => `  ${p}`)].join(
        "\n",
      ),
    );
  }
  return 0;
}
