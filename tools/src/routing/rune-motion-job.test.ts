// Keep cold packaging and the frame timing on separate clocks, and the timing in the nightly run only.
import { expect, test } from "bun:test";
import { runInNewContext } from "node:vm";
import { str } from "../lib/value.ts";
import {
  action,
  evaluate,
  job,
  jobs,
  needs,
  run,
  steps,
  uses,
  workflow,
} from "../policy/workflows.ts";

const TIMING = "Motion gate frame budget";

test("the complete optimized timing runs in one place, apart from packaging, and can fail", () => {
  const build = workflow("rune-build.yml");
  const host = job(build, "macos");
  const motion = job(build, "macos-motion");
  expect(motion["name"]).toBe("macos-motion-budget");
  expect(motion["runs-on"]).toBe(host["runs-on"]);
  expect(motion["timeout-minutes"]).toBe(60);
  expect(host["timeout-minutes"]).toBe(90);
  expect(motion["continue-on-error"]).toBeUndefined();
  expect(motion["env"]).toBeUndefined();
  expect(needs(motion)).toEqual(["macos"]);
  expect(needs(host)).toEqual([]);
  expect(steps(action("rune-host")).some((step) => run(step).includes("motion-budget"))).toBe(
    false,
  );
  const allPasses = Object.values(jobs(build))
    .flatMap(steps)
    .filter((step) => run(step).includes("--profile motion-budget"));
  expect(allPasses.length).toBe(1);
  const passes = steps(motion).filter((step) => step["name"] === TIMING);
  expect(passes.length).toBe(1);
  const [pass] = passes;
  expect(pass).toMatchObject({ shell: "bash", "working-directory": "clients/rune" });
  expect(pass?.["continue-on-error"]).toBeUndefined();
  expect(run(pass ?? {})).toContain("MOTION_GATE_TIMES=strict");
  expect(steps(motion).map(uses)).toEqual([
    "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
    "./.github/actions/rune-host",
    "",
  ]);
  expect(steps(motion)[0]?.["with"]).toEqual({ "persist-credentials": false });
  const lint = steps(motion)[1];
  expect(lint?.["with"]).toEqual({ name: "macos-arm64", phase: "lint", qualify: false });
  expect(lint?.["continue-on-error"]).toBeUndefined();
  expect(lint?.["if"]).toBeUndefined();
  expect(steps(host)[1]?.["with"]).toMatchObject({ name: "macos-arm64", phase: "test" });
  // No signing secrets or publish/upload operations.
  expect(steps(motion).map(run).join("\n")).not.toMatch(/secrets\.|sign-|upload|publish/);
  expect(JSON.stringify(motion)).not.toContain("secrets.");
});

test("the job runs with the macOS hosts, and alone at night", () => {
  const expression = job(workflow("rune-build.yml"), "macos-motion")["if"];
  const cases = { all: true, macos: true, motion: true, linux: false };
  for (const [hosts, runs] of Object.entries(cases)) {
    const inputs = { hosts, ios: true, qualify: true };
    expect(evaluate(expression, { inputs, cancelled: () => false })).toBe(runs);
  }
});

test("only the nightly rune-macos run and one by hand measure the frames, and a failure is told", () => {
  const motion = steps(job(workflow("rune-build.yml"), "macos-motion"));
  const conditions = motion.map((step) => str(step["if"])).filter((text) => text !== undefined);
  expect(conditions.length).toBe(1);
  const bare = (text: string): string => text.replace(/^\$\{\{|\}\}$/g, "");
  const runs: [string, string, boolean][] = [
    ["rune-macos", "schedule", true],
    ["rune-macos", "workflow_dispatch", true],
    ["rune-macos", "push", false],
    ["ci", "pull_request", false],
    ["cache-warm", "schedule", false],
    ["Rune client", "push", false],
  ];
  for (const [name, event, measured] of runs) {
    const github = { workflow: name, event_name: event };
    const selected = conditions.map((text): unknown => runInNewContext(bare(text), { github }));
    expect([name, event, ...selected]).toEqual([name, event, measured]);
  }
  const alert = workflow("train-alert.yml");
  const told = str(job(alert, "alert")["if"]) ?? "";
  for (const [event, isTold] of [
    ["schedule", true],
    ["push", false],
  ] as const) {
    const workflow_run = { conclusion: "failure", event, head_repository: { full_name: "x" } };
    const github = { event: { workflow: { name: "rune-macos" }, workflow_run }, repository: "x" };
    const answer: unknown = runInNewContext(told, { github });
    expect(answer).toBe(isTold);
  }
  expect(JSON.stringify(alert["on"])).toContain('"rune-macos"');
});

test("a failed blood run opens an issue on the branch BLOOD only", () => {
  const alert = workflow("train-alert.yml");
  const told = str(job(alert, "alert")["if"]) ?? "";
  for (const [head_branch, isTold] of [
    ["BLOOD", true],
    ["blooddesk/main", false],
  ] as const) {
    // A side branch's run-name is "only ...", which is what `workflow_run.name` holds.
    const run = { conclusion: "failure", event: "push", name: "only desktop", head_branch };
    const workflow_run = { ...run, head_repository: { full_name: "x" } };
    const github = { event: { workflow: { name: "blood" }, workflow_run }, repository: "x" };
    const answer: unknown = runInNewContext(told, { github });
    expect(answer).toBe(isTold);
  }
  expect(JSON.stringify(alert["on"])).toContain('"blood"');
});
