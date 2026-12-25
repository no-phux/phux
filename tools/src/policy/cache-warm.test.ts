import { expect, test } from "bun:test";
import { capture } from "../lib/process.ts";
import { str, table, type Table } from "../lib/value.ts";
import {
  action,
  concurrencyGroup,
  evaluate as evaluateIn,
  job,
  needs,
  run,
  steps,
  uses,
  withInput,
  workflow,
} from "./workflows.ts";

const evaluate = (value: unknown, github: Table, inputs: Table = {}): unknown =>
  evaluateIn(value, { github, inputs });

const LINUX = ["rust-lint", "rust-test", "rust-uniffi", "rust-icount"];
const WARM = workflow("cache-warm.yml");
const CI = workflow("ci.yml");

test("the nightly schedule dispatches the warms, and a dispatch runs them", () => {
  const on = (event_name: string) => ({ event_name, ref: "refs/heads/main", event: {} });
  for (const [event, dispatches] of [
    ["schedule", true],
    ["workflow_dispatch", false],
  ] as const) {
    expect(evaluate(job(WARM, "dispatch-linux")["if"], on(event))).toBe(dispatches);
    for (const id of LINUX) expect(evaluate(job(WARM, id)["if"], on(event))).toBe(!dispatches);
  }
  const key = (event: string) => concurrencyGroup(WARM, { github: on(event) });
  expect(key("schedule")).not.toBe(key("workflow_dispatch"));
  expect(table(WARM["concurrency"])["cancel-in-progress"]).toBe(false);
});

test("only an explicit main dispatch enables the action's supported dispatch-save input", () => {
  const mbx =
    steps(action("setup-rust-lane")).find((step) =>
      uses(step).startsWith("jdx/mr-boxington-action@"),
    ) ?? {};
  // NodeScriptActionHandler restores GITHUB_* from GitHub's context before
  // invoking an action. A step env override cannot change context.eventName.
  expect(table(mbx["env"])["GITHUB_EVENT_NAME"]).toBeUndefined();
  const expression = withInput(mbx, "save-on-workflow-dispatch");
  const deps =
    steps(action("setup-rust-lane")).find((step) =>
      uses(step).startsWith("Swatinem/rust-cache@"),
    ) ?? {};
  for (const event of ["push", "pull_request", "merge_group", "schedule", "workflow_dispatch"]) {
    for (const ref of ["refs/heads/main", "refs/heads/topic", "refs/pull/1/merge"]) {
      for (const opted of ["true", "false"]) {
        const mayWarm =
          ref === "refs/heads/main" && opted === "true" && event === "workflow_dispatch";
        expect(
          evaluate(expression, { event_name: event, ref }, { "record-main-cache": opted }),
        ).toBe(mayWarm);
        expect(
          evaluate(
            withInput(deps, "save-if"),
            { event_name: event, ref },
            { "record-main-cache": opted },
          ),
        ).toBe(ref === "refs/heads/main" && (event === "push" || mayWarm));
      }
    }
  }
});

test("mbx export headroom uses the real action eligibility output", () => {
  const setup = action("setup-rust-lane");
  expect(table(table(setup["outputs"])["cache-save-eligible"])["value"]).toBe(
    "${{ steps.mbx.outputs.cache-save-eligible }}",
  );
  for (const id of ["rust-lint", "rust-test", "rust-icount"]) {
    const headroom = steps(job(WARM, id)).find((step) => run(step).includes("mbx-export-headroom"));
    expect(headroom?.["if"]).toBe(
      "steps.lane.outputs.cache-save-eligible == 'true' && steps.lane.outputs.cache-hit != 'true'",
    );
  }
  for (const id of ["lint", "test-build", "icount"]) {
    const jobSteps = steps(job(CI, id));
    const headroom = jobSteps.find((step) => run(step).includes("mbx-export-headroom"));
    expect(headroom?.["if"]).toBe(
      "steps.lane.outputs.cache-save-eligible == 'true' && steps.lane.outputs.cache-hit != 'true'",
    );
    expect(
      jobSteps.find((step) => uses(step) === "./.github/actions/setup-rust-lane")?.["id"],
    ).toBe("lane");
  }
});

test("the nightly dispatcher targets only this repository's main Linux warm", () => {
  const dispatch = job(WARM, "dispatch-linux");
  expect(table(dispatch["permissions"])["actions"]).toBe("write");
  const script = run(steps(dispatch)[0] ?? {});
  const output = capture(
    ["bash", "-euo", "pipefail", "-c", `gh() { printf '%s\\n' "$@"; }\n${script}`],
    {
      env: { ...process.env, GH_TOKEN: "", GH_REPO: "fixture/repo" },
    },
  );
  expect(output.trim().split("\n")).toEqual([
    "workflow",
    "run",
    "cache-warm.yml",
    "--repo",
    "fixture/repo",
    "--ref",
    "main",
    "-f",
    "linux-only=true",
  ]);
});

test("cache eviction happens only after post-step uploads, never on save eligibility", () => {
  for (const id of LINUX) {
    const commands = steps(job(WARM, id)).map(run).join("\n");
    expect(commands).not.toContain("prune-build-cache");
    expect(commands).not.toContain("--replace-prefix");
  }
  expect(needs(job(WARM, "prune-build-cache")).toSorted()).toEqual(
    [...LINUX, "web-vt", "web-client"].toSorted(),
  );
});

test("dependency cache invalidation includes flake in shared-key, not the ignored key input", () => {
  const deps =
    steps(action("setup-rust-lane")).find((step) =>
      uses(step).startsWith("Swatinem/rust-cache@"),
    ) ?? {};
  expect(str(withInput(deps, "shared-key"))).toContain("steps.deps-env.outputs.flake");
  expect(withInput(deps, "key")).toBeUndefined();
});
