// The commit-msg hook: the rules of commitlint.config.mjs that a commit
// message breaks most often, checked locally with no npm install. CI's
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

/** Standard `git commit -v` scissors line; everything from here onward is ignored. */
const SCISSORS = /^# -+ >8 -+$/;

/** Strip CRLF, truncate at git scissors, and drop `#` comment lines. */
function messageLines(message: string): string[] {
  const kept: string[] = [];
  for (const raw of message.split(/\r?\n/)) {
    if (SCISSORS.test(raw)) break;
    if (raw.startsWith("#")) continue;
    kept.push(raw);
  }
  return kept;
}

function scopeProblems(scope: string | undefined): string[] {
  if (scope === undefined) return [];
  if (scope.trim() === "") return ["scope must not be empty"];
  const problems: string[] = [];
  if (/\s/.test(scope)) problems.push(`scope \`${scope}\` must not contain whitespace`);
  if (scope !== scope.toLowerCase()) problems.push(`scope \`${scope}\` must be lower case`);
  return problems;
}

/** Check `body-leading-blank` / `footer-leading-blank` over non-comment lines after the header. */
function bodyLeadingBlankProblem(afterHeader: readonly string[]): string | undefined {
  const firstNonBlank = afterHeader.findIndex((line) => line.trim() !== "");
  if (firstNonBlank === 0) {
    return "body and footer must be separated from the header by a blank line";
  }
  return undefined;
}

/** Every problem with a commit message; empty when it passes. */
export function commitMsgProblems(message: string): string[] {
  const lines = messageLines(message);
  const header = (lines[0] ?? "").trimEnd();
  if (IGNORED.test(header)) return [];
  const problems: string[] = [];
  if (header.length > MAX_HEADER) {
    problems.push(`header is ${header.length} characters; the limit is ${MAX_HEADER}`);
  }
  const parts = HEADER.exec(header)?.groups;
  if (parts === undefined) {
    problems.push("header must be `type(scope): subject`, e.g. `fix(cli): ...`");
  } else {
    const { type = "", scope, subject = "" } = parts;
    if (!(TYPES as readonly string[]).includes(type)) {
      problems.push(`type \`${type}\` is not one of ${TYPES.join(", ")}`);
    }
    problems.push(...scopeProblems(scope));
    if (subject.trim() === "") problems.push("subject is empty");
    if (/^\p{Lu}/u.test(subject)) {
      problems.push("subject must start lower case (no sentence case or leading acronym)");
    }
    if (subject.endsWith(".")) problems.push("subject must not end with a period");
  }
  const bodyProblem = bodyLeadingBlankProblem(lines.slice(1));
  if (bodyProblem !== undefined) problems.push(bodyProblem);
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
