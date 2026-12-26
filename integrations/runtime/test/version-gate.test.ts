import assert from "node:assert/strict";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test, { type TestContext } from "node:test";

import { PhuxCli } from "../src/adapter.js";
import { waitForMail } from "../src/mail.js";
import { confirmOwnPane } from "../src/own-pane.js";
import type { ProcessRunner } from "../src/runner.js";
import { reportOnce, setIntegrationUpdate, VersionGate } from "../src/version-gate.js";
import { completed, expectCode } from "./fake-runner.js";

/** A real `phux` on disk that speaks `major` and writes down what it is asked. */
function phux(t: TestContext, major: number): { executable: string; asked: () => string[] } {
  const dir = mkdtempSync(join(tmpdir(), "phux-version-gate-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const executable = join(dir, "phux");
  writeFileSync(executable, `#!/bin/sh
printf '%s\\n' "$*" >> '${dir}/asked'
[ "$1" = runtime-info ] && printf '{"protocol":{"major":${major},"minor":0,"patch":0}}'
[ "$1" = send-keys ] || exit 1
`);
  chmodSync(executable, 0o755);
  return { executable, asked: () => readFileSync(join(dir, "asked"), "utf8").trim().split("\n") };
}

test("a phux with another protocol major is refused with an update message", async (t) => {
  setIntegrationUpdate("pi update npm:@phux/pi");
  for (const [major, says] of [[3, /integration needs updating.*`pi update npm:@phux\/pi`/], [0, /phux needs updating.*`phux update`/]] as const) {
    const { executable, asked } = phux(t, major);
    const refused = (error: unknown) => {
      assert.match((error as Error).message, says);
      return expectCode("incompatible_version")(error);
    };
    await assert.rejects(new PhuxCli({ executable }).sendKeys("@1", ["x"]), refused);
    await assert.rejects(waitForMail({ executable, env: {} }, new AbortController().signal), refused);
    assert.ok(asked().every((line) => line === "runtime-info --json"), "no command reaches it");
  }
  const { executable, asked } = phux(t, 1);
  await new PhuxCli({ executable }).sendKeys("@1", ["x"]);
  await new PhuxCli({ executable }).sendKeys("@1", ["y"]);
  assert.deepEqual(asked(), ["runtime-info --json", "send-keys @1 x", "send-keys @1 y"]);
  await new PhuxCli({ executable: phux(t, 2).executable }).sendKeys("@1", ["x"]);
});

test("a phux updated under a running agent is noticed", async () => {
  let major = 1;
  let now = 0;
  const runner: ProcessRunner = async ({ args }) => completed(
    args[0] === "runtime-info" ? JSON.stringify({ protocol: { major } }) : "not the document of 1.x",
  );
  const cli = () => new PhuxCli({ gate: new VersionGate(runner, () => now) });

  // It answers, and the answer makes no sense: that is the version's fault.
  await assert.rejects(cli().ls(), expectCode("malformed_json"));
  const parsing = cli();
  await parsing.sendKeys("@1", ["x"]);
  major = 3;
  await assert.rejects(parsing.ls(), expectCode("incompatible_version"));

  major = 1;
  const typing = cli();
  await typing.sendKeys("@1", ["x"]);
  major = 3;
  now += 30_000;
  await assert.rejects(typing.sendKeys("@1", ["x"]), expectCode("incompatible_version"));
  major = 1;
  now += 30_000;
  await typing.sendKeys("@1", ["x"]);
});

test("reporting is off from the start under another major, and people are told once", (t) => {
  const { executable } = phux(t, 3);
  const problems: string[] = [];
  const env = confirmOwnPane({ PATH: "/usr/bin:/bin", PHUX_TERMINAL_ID: "7" }, { executable, onProblem: (problem) => problems.push(problem) });
  assert.equal(env.PHUX_AGENT_REPORTING, "0");
  assert.equal(env.PHUX_TERMINAL_ID, "7", "the hosting pane stays guarded");
  assert.equal(problems.length, 1);
  assert.match(problems[0]!, /needs updating/);
});

test("a refused phux is reported once and other errors every time", async () => {
  const gate = new VersionGate(async () => completed('{"protocol":{"major":3}}'));
  const refused = await gate.check({ executable: "phux" }).catch((error: unknown) => error);
  const seen: unknown[] = [];
  const report = reportOnce((error) => seen.push(error));
  const other = new Error("other");
  for (const error of [refused, other, refused, other]) report(error);
  assert.deepEqual(seen, [refused, other, other]);
});
