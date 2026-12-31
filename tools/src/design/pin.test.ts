// design-pin against local consumer repositories and a fake `gh` on PATH.
import { afterAll, afterEach, beforeAll, beforeEach, expect, spyOn, test } from "bun:test";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Failure, UsageError } from "../lib/command.ts";
import { capture } from "../lib/process.ts";
import { BRANCH, designPin } from "./pin.ts";

// Nearly all the time here goes into starting programs, and a busy Mac makes each start several
// times slower. So what the tests share is made once, and git starts no upkeep and copies no hooks.
const OLD = "1".repeat(40);
const NEW = "2bd".repeat(13) + "e";
const scratch = mkdtempSync(join(tmpdir(), "design-pin-test-"));
const bin = join(scratch, "bin");
const template = join(scratch, "consumer.git");
afterAll(() => rmSync(scratch, { recursive: true, force: true }));

// Stands in for the consumer's own pin script: writes tokens derived from the
// revision unless TOKENS_FIXED says the tokens did not change.
const FAKE_PYTHON = `#!/bin/sh
[ "$1 $2 $3 $#" = "-B scripts/phux-design.py pin 4" ] || exit 9
printf '{"rev": "%s"}' "$4" > phux-design.lock.json
[ -n "$TOKENS_FIXED" ] || printf ':root { --rev: %.4s; }\\n' "$4" > tokens.css
`;

const FAKE_GH = `#!/bin/sh
printf '%s\\n' "$*" >> "$GH_LOG"
case "$1 $2" in
  "pr list") cat "$GH_OPEN" ;;
  "pr create") echo "https://github.com/no-phux/fixture/pull/1" ;;
  *) exit 9 ;;
esac
`;

const GIT_CONFIG = `[user]
  name = t
  email = t@example.com
[maintenance]
  auto = false
[receive]
  autogc = false
`;

const FIXTURE = {
  PATH: `${bin}:${process.env["PATH"]}`,
  // Belt and braces: a real gh, if it were ever reached, cannot authenticate.
  GH_TOKEN: "fixture-invalid",
  GH_HOST: "fixture.invalid",
  GIT_CONFIG_GLOBAL: join(scratch, "gitconfig"),
  GIT_CONFIG_NOSYSTEM: "1",
  GIT_TEMPLATE_DIR: join(scratch, "no-hooks"),
};

const git = (cwd: string, ...args: string[]) =>
  capture(["git", ...args], { cwd, env: { ...process.env, ...FIXTURE } }).trim();

let dir = "";
let env: Record<string, string | undefined> = {};

/** The bare remote that each consumer is a copy of; its main pins OLD. */
beforeAll(() => {
  const work = join(scratch, "work");
  for (const made of [bin, work, FIXTURE.GIT_TEMPLATE_DIR]) mkdirSync(made);
  writeFileSync(join(bin, "gh"), FAKE_GH, { mode: 0o755 });
  writeFileSync(join(bin, "python3"), FAKE_PYTHON, { mode: 0o755 });
  writeFileSync(FIXTURE.GIT_CONFIG_GLOBAL, GIT_CONFIG);
  writeFileSync(join(work, "phux-design.lock.json"), JSON.stringify({ rev: OLD }));
  writeFileSync(join(work, "tokens.css"), ":root { --rev: 1111; }\n");
  git(work, "init", "--quiet", "--initial-branch", "main");
  git(work, "add", "-A");
  git(work, "commit", "--quiet", "-m", "init");
  git(scratch, "clone", "--quiet", "--bare", work, template);
});

const consumer = (name: string) =>
  cpSync(template, join(dir, "remotes", `${name}.git`), { recursive: true });

const remote = (repository: string) => `file://${join(dir, "remotes", `${repository}.git`)}`;

beforeEach(() => {
  dir = mkdtempSync(join(scratch, "case-"));
  writeFileSync(join(dir, "open.json"), "[]");
  writeFileSync(join(dir, "gh.log"), "");
  const set = { ...FIXTURE, GH_LOG: join(dir, "gh.log"), GH_OPEN: join(dir, "open.json") };
  env = Object.fromEntries(Object.keys(set).map((key) => [key, process.env[key]]));
  Object.assign(process.env, set);
  delete process.env["TOKENS_FIXED"];
  // Prove the fake is the one found before any test drives it.
  expect(Bun.which("gh", { PATH: FIXTURE.PATH })).toBe(join(bin, "gh"));
});

afterEach(() => {
  for (const [key, value] of Object.entries(env)) {
    if (value === undefined) delete process.env[key];
    else process.env[key] = value;
  }
  delete process.env["TOKENS_FIXED"];
});

function pin(repositories: string[]): string[] {
  const lines: string[] = [];
  const log = spyOn(console, "log").mockImplementation((line: string) => void lines.push(line));
  try {
    designPin(NEW, repositories, remote);
  } finally {
    log.mockRestore();
  }
  return lines;
}

const ghCalls = () => readFileSync(join(dir, "gh.log"), "utf8").trim().split("\n").filter(Boolean);
const pushed = (name: string) =>
  git(join(dir, "remotes", `${name}.git`), "branch", "--list", BRANCH);

test("a token change pushes the pin branch and opens a PR", () => {
  consumer("website");
  expect(pin(["website"])).toEqual(["https://github.com/no-phux/fixture/pull/1"]);
  expect(pushed("website")).toContain(BRANCH);
  const message = git(join(dir, "remotes", "website.git"), "log", "-1", "--format=%an|%s", BRANCH);
  expect(message).toBe(
    `PHUX Design Bot|chore(design): pin phux design tokens to ${NEW.slice(0, 12)}`,
  );
  const [list, create] = ghCalls();
  expect(list).toBe(`pr list --repo no-phux/website --head ${BRANCH} --json url`);
  expect(create).toContain(`pr create --repo no-phux/website --base main --head ${BRANCH}`);
  expect(create).toContain(
    `Pin phux design tokens to no-phux/phux@${NEW} (was ${OLD.slice(0, 12)}).`,
  );
});

test("an open pin PR is updated in place, not duplicated", () => {
  consumer("ops");
  writeFileSync(join(dir, "open.json"), '[{"url":"https://example.test/pull/9"}]');
  expect(pin(["ops"])).toEqual([`ops: updated the open pin PR to ${NEW.slice(0, 12)}`]);
  expect(ghCalls()).toHaveLength(1);
});

test("a consumer whose tokens already match is left alone", () => {
  consumer("phux-hud");
  process.env["TOKENS_FIXED"] = "1";
  expect(pin(["phux-hud"])).toEqual([`phux-hud: tokens unchanged since ${OLD.slice(0, 12)}`]);
  expect(pushed("phux-hud")).toBe("");
  expect(ghCalls()).toEqual([]);
});

test("one consumer's failure does not stop the others, and fails the run", () => {
  consumer("website");
  process.env["TOKENS_FIXED"] = "1";
  const lines: string[] = [];
  const log = spyOn(console, "log").mockImplementation((line: string) => void lines.push(line));
  let failure: unknown;
  try {
    designPin(NEW, ["missing", "website"], remote);
  } catch (error) {
    failure = error;
  } finally {
    log.mockRestore();
  }
  expect(failure).toBeInstanceOf(Failure);
  expect(String(failure)).toContain("missing: ");
  expect(String(failure)).not.toContain("website: ");
  expect(lines).toEqual([`website: tokens unchanged since ${OLD.slice(0, 12)}`]);
});

test("only a full 40-hex revision is accepted", () => {
  for (const revision of [undefined, "", "abc", NEW.toUpperCase(), `${NEW}0`, "../../main"]) {
    expect(() => designPin(revision, [], remote)).toThrow(UsageError);
  }
});
