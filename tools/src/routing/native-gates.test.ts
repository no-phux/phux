// Exercise the actual admission/gate expressions, not a parallel policy model.
import { expect, test } from "bun:test";
import { str, table, type Table } from "../lib/value.ts";
import {
  concurrencyGroup,
  evaluate as evaluateIn,
  job,
  jobs,
  run,
  steps,
  uses,
  workflow,
  workflowNames,
} from "../policy/workflows.ts";
import { Classifier } from "./classify.ts";
import { runeMacosPlan } from "./rune-macos.ts";

/** The expression context: a run, overridable per case. */
function context(github: Table, extra: Table): Table {
  return {
    github,
    cancelled: () => false,
    ...extra,
  };
}

const evaluate = (value: unknown, github: Table, extra: Table = {}): unknown =>
  evaluateIn(value, context(github, extra));

const group = (file: string, github: Table, extra: Table = {}): string =>
  concurrencyGroup(workflow(file), context(github, extra));

const push: Table = {
  event_name: "push",
  actor: "maintainer",
  repository: "no-phux/phux",
  ref: "refs/heads/main",
  ref_name: "main",
  sha: "a".repeat(40),
  event: {},
};

test("throwaway qualification CLIs skip interactive dev optimization", () => {
  expect(job(workflow("ci.yml"), "native")["env"]).toMatchObject({
    CARGO_PROFILE_DEV_OPT_LEVEL: "0",
  });
  const rune = workflow("rune-build.yml");
  expect(rune["env"]).toMatchObject({
    CARGO_INCREMENTAL: "0",
    CARGO_PROFILE_DEV_DEBUG: "0",
    CARGO_PROFILE_DEV_OPT_LEVEL: "0",
  });
  for (const name of ["linux-checks", "ios-native", "ios-device", "ios-qualify"]) {
    expect(job(rune, name)["env"]).toBeUndefined();
  }
});

test.each(["ci.yml", "rune-macos.yml"])(
  "%s cannot replace pending native A with docs-only B",
  (file) => {
    const classifier = new Classifier();
    const a = runeMacosPlan(
      classifier.classify(["clients/rune/xtask/src/ios/build/tailnet/mod.rs"]),
      "push",
    );
    const b = runeMacosPlan(classifier.classify(["docs/install.md"]), "push");
    const newer = { ...push, sha: "b".repeat(40) };
    const admitted = new Map([
      [group(file, push), a],
      [group(file, newer), b],
    ]);
    expect(admitted.size).toBe(2);
    expect(admitted.get(group(file, push))).toMatchObject({ ios: true });
    expect(admitted.get(group(file, newer))).toMatchObject({ ios: false });
    expect(evaluate(table(workflow(file)["concurrency"])["cancel-in-progress"], push)).toBe(false);
  },
);

test("ci keys preserve repository and full-ref boundaries", () => {
  const file = "ci.yml";
  const dispatch = {
    ...push,
    event_name: "workflow_dispatch",
    ref: "refs/heads/foo-bar",
    ref_name: "foo-bar",
  };
  const pr = {
    ...push,
    event_name: "pull_request",
    head_ref: "foo-bar",
    event: { pull_request: { head: { repo: { full_name: "no-phux/phux" } } } },
  };
  // ci deliberately shares one ref group with pull request updates/dispatches.
  expect(group(file, pr)).toBe(group(file, dispatch));
  expect(group(file, pr)).not.toBe(group(file, { ...dispatch, ref: "refs/tags/foo-bar" }));
  const fork = {
    ...pr,
    head_ref: "bar",
    event: { pull_request: { head: { repo: { full_name: "no-phux/phux-foo" } } } },
  };
  expect(group(file, fork)).not.toBe(group(file, dispatch));
});

test("only rune-macos.yml publishes a check named rune-macos", () => {
  // GitHub uses a job's name, or its id when name is absent. A skipped caller
  // with either set to rune-macos posts that exact check and can mask the
  // real one. An unevaluated ${{ }} name is not a substitute for a real name.
  const found: string[] = [];
  for (const file of workflowNames()) {
    for (const [id, lane] of Object.entries(jobs(workflow(file)))) {
      const display = str(lane["name"]);
      const published = display === undefined || display.includes("${{") ? id : display;
      const exact = published === "rune-macos" || id === "rune-macos" || display === "rune-macos";
      if (!exact) continue;
      if (file === "rune-macos.yml" && id === "rune-macos" && display === "rune-macos") continue;
      found.push(`${file} ${id} → ${display ?? id}`);
    }
  }
  expect(found).toEqual([]);
});

test("rune-macos runs on its own events, never as a job of ci", () => {
  const mac = workflow("rune-macos.yml");
  expect(Object.keys(table(mac["on"])).toSorted()).toEqual([
    "pull_request",
    "push",
    "workflow_dispatch",
  ]);
  expect(Object.values(jobs(workflow("ci.yml"))).map(uses)).not.toContain(
    "./.github/workflows/rune-macos.yml",
  );
});

test("the cheap check builds nothing and shares no group with ci or a dispatch", () => {
  const pr = {
    ...push,
    event_name: "pull_request",
    head_ref: "topic",
    event: { pull_request: { head: { repo: { full_name: "no-phux/phux" } } } },
  };
  const mac = workflow("rune-macos.yml");
  const selected = { needs: { plan: { outputs: { ios: "true" } } } };
  expect(evaluate(job(mac, "build")["if"], pr, selected)).toBe(false);
  expect(group("rune-macos.yml", pr)).not.toBe(group("ci.yml", pr));
  const prefixedFork = {
    ...pr,
    event: { pull_request: { head: { repo: { full_name: "dispatch-no-phux/phux" } } } },
  };
  expect(group("rune-macos.yml", pr)).not.toBe(group("rune-macos.yml", prefixedFork));
  const forkDispatch = {
    ...pr,
    event_name: "workflow_dispatch",
    repository: "dispatch-no-phux/phux",
    ref: "refs/heads/topic",
  };
  // The dispatch namespace keeps the same repository/ref suffix but never
  // shares a group with the fork's standalone pull request.
  expect(group("rune-macos.yml", forkDispatch)).toBe(
    "rune-macos-dispatch:dispatch-no-phux/phux:refs/heads/topic",
  );
  expect(group("rune-macos.yml", prefixedFork)).toBe(
    "rune-macos-standalone:dispatch-no-phux/phux:refs/heads/topic",
  );
  expect(group("rune-macos.yml", forkDispatch)).not.toBe(group("rune-macos.yml", prefixedFork));
});

test("Apple qualification grants no signing, release or provisioning authority", () => {
  const ci = workflow("ci.yml");
  const mac = workflow("rune-macos.yml");
  expect(ci["permissions"]).toEqual({ actions: "read", contents: "read" });
  expect(mac["permissions"]).toEqual({ actions: "read", contents: "read" });
  const caller = job(mac, "build");
  expect(caller["secrets"]).toBeUndefined();
  expect(caller["permissions"]).toBeUndefined();
  const ios = ["ios-native", "ios-device", "ios-qualify"]
    .map((id) =>
      steps(job(workflow("rune-build.yml"), id))
        .map(run)
        .join("\n"),
    )
    .join("\n");
  expect(ios).not.toContain("package_ota.py");
  expect(ios).not.toContain("secrets.");
  expect(ios).not.toContain("--provision");
});

test("the native aggregate cannot waive a selected build as skipped", () => {
  const script = run(steps(job(workflow("rune-macos.yml"), "rune-macos"))[0] ?? {});
  for (const [selected, state, exit] of [
    ["true", "success", 0],
    ["true", "skipped", 1],
    ["true", "failure", 1],
    ["true", "cancelled", 1],
    ["false", "skipped", 0],
  ] as const) {
    const proc = Bun.spawnSync(["bash", "-euo", "pipefail", "-c", script], {
      env: {
        ...process.env,
        RESULTS: JSON.stringify({
          plan: { result: "success", outputs: { ios: selected } },
          build: { result: state },
        }),
      },
      stdout: "ignore",
      stderr: "ignore",
    });
    expect([selected, state, proc.exitCode]).toEqual([selected, state, exit]);
  }
});

test("native completion reconciles drafts without running release-please a second time", () => {
  const release = workflow("release.yml");
  expect(table(table(release["on"])["workflow_run"])["workflows"]).toEqual([
    "ci",
    "blood",
    "rune-macos",
    "release-build",
  ]);
  const completed = {
    ...push,
    event_name: "workflow_run",
    event: {
      workflow_run: {
        name: "rune-macos",
        event: "push",
        head_branch: "main",
        conclusion: "success",
        head_repository: { full_name: "no-phux/phux" },
      },
    },
  };
  expect(evaluate(job(release, "plan")["if"], completed)).toBe(true);
  expect(evaluate(job(release, "release-please")["if"], completed)).toBe(false);
  const ciCompleted = {
    ...completed,
    event: {
      workflow_run: {
        ...table(table(completed.event).workflow_run),
        name: "ci",
      },
    },
  };
  expect(evaluate(job(release, "release-please")["if"], ciCompleted)).toBe(true);
  // blood.yml comes to its end after ci as a rule, and a draft waits for both.
  const run = { ...table(table(completed.event).workflow_run), name: "blood" };
  const bloodCompleted = { ...completed, event: { workflow_run: run } };
  expect(evaluate(job(release, "plan")["if"], bloodCompleted)).toBe(true);
  expect(evaluate(job(release, "release-please")["if"], bloodCompleted)).toBe(false);
  for (const changed of [
    { event: "pull_request" },
    { head_branch: "topic" },
    { name: "unrelated" },
    { head_repository: { full_name: "fork/phux" } },
  ]) {
    const event = table(completed.event);
    const untrusted = {
      ...completed,
      event: {
        workflow_run: { ...table(event.workflow_run), ...changed },
      },
    };
    expect(evaluate(job(release, "plan")["if"], untrusted)).toBe(false);
    expect(evaluate(job(release, "release-please")["if"], untrusted)).toBe(false);
  }
});
