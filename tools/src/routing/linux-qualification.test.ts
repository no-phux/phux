import { expect, test } from "bun:test";
import { Classifier } from "./classify.ts";
import { plan, planOutputs, reused } from "./plan.ts";
import {
  action,
  evaluate,
  job,
  run,
  steps,
  uses,
  withInput,
  workflow,
} from "../policy/workflows.ts";
import { table } from "../lib/value.ts";

const classifier = new Classifier();

test("Linux CI lints and tests the phone client in parallel", () => {
  const checks = job(workflow("rune-build.yml"), "linux-checks");
  expect(evaluate(checks["if"], { inputs: { hosts: "linux" } })).toBe(true);
  expect(evaluate(checks["if"], { inputs: { hosts: "macos" } })).toBe(false);
  const host = steps(checks).find((step) => uses(step) === "./.github/actions/rune-host") ?? {};
  expect(withInput(host, "phase")).toBe("${{ matrix.phase }}");
  expect(table(table(checks["strategy"])["matrix"])["phase"]).toEqual(["test", "lint"]);
  expect(steps(action("rune-host")).map(run).join("\n")).toContain(
    "cargo test --locked --package phux-rune-ios",
  );
});

test.each([
  "clients/rune/src/main.rs",
  "crates/phux-protocol/src/lib.rs",
  "Cargo.toml",
  ".cargo/config.toml",
])("%s runs the phone client's checks on a pull request and on main", (path) => {
  const c = classifier.classify([path]);
  const options = { pullRequestFast: true, scope: { kind: "diff" as const, paths: [path] } };
  expect(plan(c, "pull_request", options).lanes.has("rune")).toBe(true);
  const main = plan(c, "push", options);
  expect(main.lanes.has("rune")).toBe(true);
  expect(main).toMatchObject({ unitMode: "workspace", testFilterset: "" });
  // A push whose exact tree a pull request proved runs them no second time.
  const output = planOutputs(reused(main), c);
  expect(output).toMatchObject({ native: true, icount: true, rune: false });
});
