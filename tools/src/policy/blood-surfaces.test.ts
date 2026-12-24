// Every shipped build links phux's Blood engine, or says why it cannot (blood/README.md).
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { repoPath } from "../lib/repo.ts";
import { str, table } from "../lib/value.ts";
import { action, job, run, steps, uses, workflow } from "./workflows.ts";

const ENGINE = "./.github/actions/blood-engine";
const read = (path: string): string => readFileSync(repoPath(path), "utf8");

test("the desktop and iOS jobs have the engine before they compile the app", () => {
  const build = workflow("rune-build.yml");
  for (const [name, body] of [
    ["rune-host", steps(action("rune-host"))],
    ["ios-native", steps(job(build, "ios-native"))],
    ["ios-device", steps(job(build, "ios-device"))],
  ] as const) {
    const engine = body.findIndex((step) => uses(step) === ENGINE);
    // The Linux dependency step compiles only the xtask, which has no engine.
    const compiles = body.findIndex((step) =>
      /cargo (clippy|check|test|xtask|build --locked -p phux)/.test(run(step)),
    );
    expect([name, engine >= 0, engine < compiles]).toEqual([name, true, true]);
    expect([name, body[engine]?.["if"]]).toEqual([name, undefined]);
    expect([name, body[engine]?.["continue-on-error"]]).toEqual([name, undefined]);
  }
});

test("every caller of the desktop build may find an earlier run's compiler", () => {
  const granted = { actions: "read", contents: "read" };
  expect(workflow("rune-build.yml")["permissions"]).toEqual(granted);
  for (const [file, id] of [
    ["ci.yml", "rune"],
    ["rune-macos.yml", "build"],
    ["rune-client.yml", "build"],
    ["cache-warm.yml", "rune"],
  ] as const) {
    const caller = workflow(file);
    const permissions = job(caller, id)["permissions"] ?? caller["permissions"];
    expect([file, str(table(permissions)["actions"])]).toEqual([file, "read"]);
  }
});

test("Android links libghostty by name, never an engine meant for the host", () => {
  const script = read("packaging/build-mobile-ffi-android.sh");
  expect(script).toContain("unset GHOSTTY_DIR GHOSTTY_LIB_DIR GHOSTTY_INCLUDE_DIR");
  expect(script).toContain('echo "engine=libghostty"');
  expect(read("clients/rune/xtask/src/android.rs")).toContain(".env_remove(crate::engine::PREFIX)");
});

test("Blood's newest commit holds nothing back, and moves the pin only when all of it passed", () => {
  const blood = workflow("blood.yml");
  const tip = job(blood, "tip");
  expect(tip["continue-on-error"]).toBe(true);
  // Every other job counts, and none but the last waits for the tip.
  for (const [id, needs] of [
    ["engine", undefined],
    ["browser", undefined],
    ["tui", undefined],
    ["rune", undefined],
    ["release", "engine"],
    ["roll", ["engine", "tip", "browser", "rune", "release"]],
  ] as const) {
    expect([id, job(blood, id)["needs"]]).toEqual([id, needs as unknown]);
    expect([id, job(blood, id)["continue-on-error"]]).toEqual([id, undefined]);
  }
  // A failure is hidden from `needs`, so the commit has to come from the last step.
  expect(table(tip["outputs"])["tip"]).toBe("${{ steps.passed.outputs.commit }}");
  const body = steps(tip);
  expect(body.at(-1)?.["id"]).toBe("passed");
  expect(body.at(-1)?.["if"]).toBeUndefined();
  expect(str(job(blood, "roll")["if"])).toContain("needs.tip.outputs.tip != ''");
  // A job that ran out of time would turn the run red, so the steps give up first.
  const limits = body.map((step) => Number(step["timeout-minutes"] ?? 0));
  expect(limits.reduce((sum, each) => sum + each, 0)).toBeLessThan(Number(tip["timeout-minutes"]));
});
