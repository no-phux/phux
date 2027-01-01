// phux's own end-to-end tests that attach.
import { readFileSync } from "node:fs";
import { describe, Failure } from "../lib/command.ts";
import { repoPath, ROOT } from "../lib/repo.ts";
import { str, strings, table } from "../lib/value.ts";

export interface Suites {
  /** `binary::module::test` */
  readonly judges: readonly string[];
  readonly notApplicable: ReadonlyMap<string, string>;
}

export function readSuites(): Suites {
  const document = table(
    Bun.TOML.parse(readFileSync(repoPath("tools/src/blood/suites.toml"), "utf8")),
  );
  const reasons = Object.entries(table(document["not-applicable"]));
  return {
    judges: strings(document["judges"]),
    notApplicable: new Map(reasons.map(([name, reason]) => [name, str(reason) ?? ""])),
  };
}

/** The nextest filterset that selects exactly these tests. */
export function filterset(tests: readonly string[]): string {
  return tests
    .map((test) => {
      const [binary = "", ...path] = test.split("::");
      return `(binary(=${binary}) & test(=${path.join("::")}))`;
    })
    .join(" + ");
}

/**
 * Each test's outcome in nextest's output: true for a pass, by `binary::module::test`. One that leaves a program
 * behind is a LEAK when it passed, and a FAIL + LEAK when not.
 */
export function outcomes(text: string): Map<string, boolean> {
  const found = new Map<string, boolean>();
  const line =
    /^\s*(PASS|LEAK|FAIL|LEAK-FAIL|SIG[A-Z]+|TIMEOUT|ABORT)(?: \+ LEAK)?\s+\[[^\]]*\]\s+(?:\([^)]*\)\s+)?phux::(\S+)\s+(\S+)/gm;
  for (const [, outcome, binary, test] of text.matchAll(line)) {
    found.set(`${binary ?? ""}::${test ?? ""}`, outcome === "PASS" || outcome === "LEAK");
  }
  return found;
}

/** The tests in nextest's output after which a program was still there. */
export function leftBehind(text: string): readonly string[] {
  const line = /^\s*(?:LEAK|[A-Z-]+ \+ LEAK)\s+\[[^\]]*\]\s+(?:\([^)]*\)\s+)?phux::(\S+)\s+(\S+)/gm;
  return [...text.matchAll(line)].map(([, binary = "", test = ""]) => `${binary}::${test}`);
}

/** The programs that have the judging tests. */
export const BINARIES = ["automation_e2e", "lifecycle_e2e", "server", "terminal_e2e"];

/**
 * Run the tests of crates/phux that `choose` selects. Gives each outcome, and prints what failed. `left` gets those
 * that left a program behind.
 */
export async function runTests(
  build: readonly string[],
  choose: readonly string[],
  add: Record<string, string>,
  left?: Set<string>,
): Promise<Map<string, boolean>> {
  const archive = process.env["PHUX_TEST_ARCHIVE"];
  const from =
    archive === undefined
      ? ["--locked", "-p", "phux", ...build]
      : ["--archive-file", archive, "--workspace-remap", ROOT];
  const argv = ["cargo", "nextest", "run", ...from];
  argv.push("--run-ignored", "all", "--no-fail-fast", "--color", "never");
  argv.push("--status-level", "pass", "--final-status-level", "none", ...choose);
  const env: Record<string, string | undefined> = { ...process.env };
  delete env["PHUX_BLOOD_TUI"];
  env["PHUX_AUTO_SPAWN_EXIT_AFTER_IDLE"] = "600";
  Object.assign(env, add);
  let ran;
  // phux takes no socket in a folder that others may write to, and no such test would reach it.
  const mask = process.umask(0o022);
  try {
    ran = Bun.spawn(argv, { cwd: ROOT, env, stdin: "ignore", stdout: "inherit", stderr: "pipe" });
  } catch (error) {
    throw new Failure(`could not run cargo: ${describe(error)}`);
  } finally {
    process.umask(mask);
  }
  const text = await ran.stderr.text();
  await ran.exited;
  const found = outcomes(text);
  for (const test of leftBehind(text)) left?.add(test);
  if (found.size === 0) throw new Failure(`no test ran:\n${text.slice(-4000)}`);
  const count = Number(/^\s*Summary \[[^\]]*\]\s+(\d+)/m.exec(text)?.[1] ?? 0);
  // Failing output, for whoever has to find out why. The program exits soon, and would cut it off.
  await new Promise((written) => process.stderr.write(text, written));
  // A second try has lines of its own. The judges have none.
  if (found.size !== count && !/^\s*TRY \d/m.test(text))
    throw new Failure(`${count} tests ran, and ${found.size} outcomes were read`);
  return found;
}

/** Whether each judging test passed with this phux and client. One that did not run has not. */
export async function runSuites(subject: {
  readonly phux: string;
  readonly blood: string;
}): Promise<ReadonlyMap<string, boolean>> {
  const { judges } = readSuites();
  const targets = BINARIES.flatMap((name) => ["--test", name]);
  const found = await runTests(targets, ["-E", filterset(judges)], {
    PHUX_TEST_BLOOD_TUI: subject.blood,
    PHUX_TEST_CLI: subject.phux,
    PHUX_TEST_SERVER: subject.phux,
  });
  return new Map(judges.map((test) => [test, found.get(test) === true]));
}
