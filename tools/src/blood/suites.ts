// phux's own end-to-end tests with the Blood client in the terminal UI's place.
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
    Bun.TOML.parse(readFileSync(repoPath("blood/parity/suites.toml"), "utf8")),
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

/** Each test's outcome in nextest's output: true for a pass, by `binary::module::test`. */
export function outcomes(text: string): Map<string, boolean> {
  const found = new Map<string, boolean>();
  const line =
    /^\s*(PASS|FAIL|SIGN?[A-Z]*|TIMEOUT|ABORT)\s+\[[^\]]*\]\s+(?:\([^)]*\)\s+)?phux::(\S+)\s+(\S+)/gm;
  for (const [, outcome, binary, test] of text.matchAll(line)) {
    found.set(`${binary ?? ""}::${test ?? ""}`, outcome === "PASS");
  }
  return found;
}

const BUILD = ["-p", "phux", "--features", "phux/blood-tui"];
for (const test of ["terminal_e2e", "automation_e2e", "lifecycle_e2e"]) {
  BUILD.push("--test", test);
}

/** Runs the judging tests, against the Blood client or without one. Undefined: it did not run. */
export async function runSuites(
  blood: string | undefined,
): Promise<ReadonlyMap<string, boolean | undefined>> {
  const { judges } = readSuites();
  const archive = process.env["PHUX_TEST_ARCHIVE"];
  const from =
    archive === undefined
      ? ["--locked", ...BUILD]
      : ["--archive-file", archive, "--workspace-remap", ROOT];
  const argv = ["cargo", "nextest", "run", ...from];
  argv.push("--run-ignored", "all", "--no-fail-fast", "--color", "never");
  argv.push("--status-level", "all", "--final-status-level", "none", "-E", filterset(judges));
  const env: Record<string, string | undefined> = { ...process.env };
  delete env["PHUX_BLOOD_TUI"];
  env["PHUX_AUTO_SPAWN_EXIT_AFTER_IDLE"] = "600";
  if (blood !== undefined) env["PHUX_TEST_BLOOD_TUI"] = blood;
  let ran;
  try {
    ran = Bun.spawn(argv, { cwd: ROOT, env, stdin: "ignore", stdout: "inherit", stderr: "pipe" });
  } catch (error) {
    throw new Failure(`could not run cargo: ${describe(error)}`);
  }
  const text = await ran.stderr.text();
  await ran.exited;
  const found = outcomes(text);
  if (found.size === 0) throw new Failure(`no test ran:\n${text.slice(-4000)}`);
  // Failing output, for whoever has to find out why.
  process.stderr.write(text);
  return new Map(judges.map((test) => [test, found.get(test)]));
}
