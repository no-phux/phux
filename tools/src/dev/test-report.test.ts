// `test-report` end to end against a fake `cargo` that writes a nextest JUnit
// report: a fixture checkout (the tools, the Cargo runner and a nextest
// config) so the report directory is the fixture's, never this checkout's.
import { afterAll, beforeAll, expect, setDefaultTimeout, test } from "bun:test";
import {
  chmodSync,
  copyFileSync,
  cpSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { capture } from "../lib/process.ts";
import { ROOT } from "../lib/repo.ts";
import { failedTests } from "./test-report.ts";

// Each case spawns git, just or the command itself; a loaded runner is slow.
setDefaultTimeout(60_000);

const JUNIT = `<?xml version="1.0" encoding="UTF-8"?>
<testsuites name="report" tests="5" failures="2" errors="1">
  <testsuite name="phux-core::lib" tests="3">
    <testcase name="ok_case" classname="phux-core::lib" time="0.1"/>
    <testcase name="breaks &amp; &lt;bends&gt;" classname="phux-core::lib">
      <failure type="test failure">assertion failed</failure>
    </testcase>
    <testcase name="also_ok" classname="phux-core::lib"><system-out>fine</system-out></testcase>
  </testsuite>
  <testsuite name="phux::cli" tests="2">
    <testcase name="crashed" classname="phux::cli"><error type="SIGSEGV"/></testcase>
    <testcase name="flaky_then_ok" classname="phux::cli"><flakyFailure/></testcase>
  </testsuite>
</testsuites>
`;

test("a JUnit report yields its failed and errored tests, sorted, entities decoded", () => {
  expect(failedTests(JUNIT)).toEqual(["phux-core::lib breaks & <bends>", "phux::cli crashed"]);
  expect(failedTests('<testsuites><testsuite name="x"/></testsuites>')).toEqual([]);
});

let repo = "";
let bin = "";

/** A fake cargo: writes FAKE_JUNIT_<where> (main or base) into the run's report. */
const CARGO = `#!/bin/sh
case "$PWD" in "$FAKE_MAIN") which=MAIN ;; *) which=BASE ;; esac
echo "args: $*"
echo "        Summary [   1.000s] fixture"
eval "report=\\$FAKE_JUNIT_$which"
eval "code=\\$FAKE_EXIT_$which"
if [ -n "$report" ]; then
  mkdir -p target/nextest/report
  cp "$report" target/nextest/report/junit.xml
fi
exit "\${code:-0}"
`;

function report(args: string[], env: Record<string, string>): { code: number; out: string } {
  const result = Bun.spawnSync(
    [process.execPath, join(repo, "tools/main.ts"), "test-report", ...args],
    {
      cwd: repo,
      env: { PATH: `${bin}:${process.env["PATH"] ?? ""}`, HOME: repo, FAKE_MAIN: repo, ...env },
      stdout: "pipe",
      stderr: "pipe",
    },
  );
  return { code: result.exitCode ?? 1, out: result.stdout.toString() + result.stderr.toString() };
}

beforeAll(() => {
  const scratch = realpathSync(
    mkdtempSync(join(process.env["TMPDIR"] ?? tmpdir(), "test-report.")),
  );
  repo = join(scratch, "repo");
  bin = join(scratch, "bin");
  mkdirSync(join(repo, "tools"), { recursive: true });
  mkdirSync(join(repo, "dev"), { recursive: true });
  mkdirSync(join(repo, ".config"), { recursive: true });
  mkdirSync(bin);
  cpSync(join(ROOT, "tools/main.ts"), join(repo, "tools/main.ts"));
  cpSync(join(ROOT, "tools/src"), join(repo, "tools/src"), { recursive: true });
  copyFileSync(join(ROOT, "dev/test-env-runner.sh"), join(repo, "dev/test-env-runner.sh"));
  writeFileSync(join(repo, ".config/nextest.toml"), "# fixture\n");
  writeFileSync(join(repo, ".gitignore"), "target/\n");
  writeFileSync(join(bin, "cargo"), CARGO);
  chmodSync(join(bin, "cargo"), 0o755);
  for (const args of [
    ["init", "-q", "-b", "main"],
    ["add", "-A"],
    ["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "fixture"],
  ]) {
    capture(["git", ...args], { cwd: repo });
  }
  writeFileSync(join(scratch, "main.xml"), JUNIT);
  writeFileSync(
    join(scratch, "base.xml"),
    '<testsuites><testsuite name="phux::cli"><testcase name="crashed"><failure/></testcase></testsuite></testsuites>',
  );
});

afterAll(() => {
  rmSync(join(repo, ".."), { recursive: true, force: true });
});

test("every failure is unexplained without --base, and the pool runs to the end", () => {
  const junit = join(repo, "../main.xml");
  const outcome = report([], { FAKE_JUNIT_MAIN: junit, FAKE_EXIT_MAIN: "100" });
  expect(outcome.code).toBe(1);
  expect(outcome.out).toContain("        Summary [");
  expect(outcome.out).toContain(
    "Failed, UNEXPLAINED:\n  phux-core::lib breaks & <bends>\n  phux::cli crashed",
  );
  expect(outcome.out).toContain("test-report: 2 unexplained failure(s).");
  const log = readFileSync(join(repo, "target/nextest/report/run.log"), "utf8");
  expect(log).toContain(
    "args: nextest run --profile report --no-fail-fast --no-tests=warn --workspace --features phux-server/measure",
  );
});

test("--base reruns the failures there and reports only the new ones", () => {
  const outcome = report(["--base", "main"], {
    FAKE_JUNIT_MAIN: join(repo, "../main.xml"),
    FAKE_EXIT_MAIN: "100",
    FAKE_JUNIT_BASE: join(repo, "../base.xml"),
    FAKE_EXIT_BASE: "100",
  });
  expect(outcome.code).toBe(1);
  expect(outcome.out).toContain("rerunning 2 failure(s) on main");
  expect(outcome.out).toContain("Failed, also failing on main:\n  phux::cli crashed");
  expect(outcome.out).toContain("Failed, UNEXPLAINED:\n  phux-core::lib breaks & <bends>");
  const base = readFileSync(join(repo, "target/nextest/report/base.log"), "utf8");
  expect(base).toContain(
    "-E (binary_id(=phux-core::lib) & test(=breaks & <bends>)) + (binary_id(=phux::cli) & test(=crashed))",
  );
  // The throwaway base worktree is gone.
  expect(capture(["git", "worktree", "list"], { cwd: repo }).trim().split("\n")).toHaveLength(1);
});

test("a clean run passes; a failing run with no failing test and no report do not", () => {
  const clean = join(repo, "../clean.xml");
  writeFileSync(
    clean,
    '<testsuites><testsuite name="a"><testcase name="b"/></testsuite></testsuites>',
  );
  const passed = report(["-p", "phux-core"], { FAKE_JUNIT_MAIN: clean });
  expect(passed.code).toBe(0);
  expect(passed.out).toContain("test-report: nothing unexplained failed.");
  expect(readFileSync(join(repo, "target/nextest/report/run.log"), "utf8")).toContain(
    "--no-tests=warn -p phux-core",
  );
  const crashed = report([], { FAKE_JUNIT_MAIN: clean, FAKE_EXIT_MAIN: "101" });
  expect(crashed.code).toBe(1);
  expect(crashed.out).toContain("nextest failed (exit 101) with no failing test");
  const missing = report([], { FAKE_EXIT_MAIN: "101" });
  expect(missing.code).toBe(1);
  expect(missing.out).toContain("test-report: nextest wrote no report (exit 101)");
  expect(report(["--base"], {}).code).toBe(2);
});
