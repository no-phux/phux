// The iOS simulator/device split and rune-macos concurrency namespaces.
// Split from native-gates.test.ts so both files stay under the token ratchet.
import { expect, test } from "bun:test";
import { str, table, type Table } from "../lib/value.ts";
import {
  concurrencyGroup,
  evaluate as evaluateIn,
  job,
  needs,
  run,
  steps,
  uses,
  withInput,
  workflow,
} from "../policy/workflows.ts";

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

test("only ordinary native pushes share one pending slot; active proof finishes", () => {
  const build = job(workflow("rune-macos.yml"), "build");
  const key = (event_name: string, run_id: number, release = false) =>
    concurrencyGroup(
      build,
      context(
        { ...push, event_name, run_id },
        {
          needs: { plan: { outputs: { release_push: String(release) } } },
        },
      ),
    );
  expect(table(build["concurrency"])["queue"]).toBeUndefined();
  expect(table(build["concurrency"])["cancel-in-progress"]).toBe(false);
  expect(key("push", 1)).toBe(key("push", 2));
  expect(key("push", 1, true)).not.toBe(key("push", 1));
  expect(key("push", 1, true)).not.toBe(key("push", 2, true));
  expect(key("workflow_dispatch", 1)).not.toBe(key("workflow_dispatch", 2));
  expect(key("pull_request", 3, true)).toBe(key("pull_request", 3));
  expect(key("pull_request", 3)).not.toBe(key("push", 2));
  expect(key("pull_request", 3)).not.toBe(key("pull_request", 4));
});

test("the native jobs preserve real bridge, transport and signed-byte qualification", () => {
  const build = workflow("rune-build.yml");
  const simulator = steps(job(build, "ios-native")).map(run).join("\n");
  const device = steps(job(build, "ios-device")).map(run).join("\n");
  const qualifyJob = job(build, "ios-qualify");
  const qualify = steps(qualifyJob).map(run).join("\n");
  const ios = `${simulator}\n${device}`;
  for (const command of [
    "aarch64-apple-ios-sim",
    "aarch64-apple-ios",
    "--target simulator",
    "--target device",
    "swift test",
    "--force-resolved-versions",
    "cargo build --locked -p phux",
  ])
    expect(ios).toContain(command);
  expect(needs(qualifyJob)).toEqual(["ios-native"]);
  expect(qualifyJob["strategy"]).toEqual({
    "fail-fast": false,
    matrix: { transport: ["quic", "wss"] },
  });
  expect(qualify).toContain('"$bundle/xtask" ios qualify');
  expect(qualify).not.toContain("opencode");
  expect(qualify).toContain('--transport "$TRANSPORT"');
  expect(qualify).not.toContain("${{ matrix.");
});

test("both app binaries require Blood, Metal and Way and reject the Rune UI", () => {
  const build = workflow("rune-build.yml");
  const native = ["ios-native", "ios-device"].flatMap((id) => steps(job(build, id)));
  const checks = native.filter((step) => run(step).includes("xcrun nm"));
  expect(checks.map((step) => table(step["env"])["BUILD"])).toEqual([
    "ios-simulator",
    "ios-device",
  ]);
  for (const check of checks) {
    const script = run(check);
    expect(script).toContain("_phux_native_turn");
    expect(script).toContain("_ui_metal_render_frame");
    expect(script).toContain("_phux_blood_way_pipe");
    expect(script).toContain("if grep -E '^_phux_rune_ios_");
    expect(script).toContain("check-engine-notice.sh");
  }
  const proof = steps(job(workflow("phone-proof.yml"), "app"))
    .map(run)
    .join("\n");
  expect(proof).not.toContain("--features");
});

test("simulator and device are built side by side, and both are required", () => {
  const build = workflow("rune-build.yml");
  const simulator = job(build, "ios-native");
  expect(simulator["name"]).toBe("ios-native-simulator");
  expect(simulator["continue-on-error"]).toBeUndefined();
  const device = job(build, "ios-device");
  expect(device["continue-on-error"]).toBeUndefined();
  const nativeSteps = [...steps(simulator), ...steps(device)];
  const sim = nativeSteps.map(run).join("\n");
  const deviceStep = nativeSteps.find(
    (step) => step["name"] === "Build and lint the unsigned device bundle",
  );
  expect(run(deviceStep ?? {})).toContain(
    'cargo xtask ios build --out "$RUNNER_TEMP/ios-device" --target device --app-group group.sh.phux.rune.ios',
  );
  expect(run(deviceStep ?? {})).not.toMatch(/ios qualify|swift test|sign-|provision|secrets\./);
  expect(sim).toContain("rustup target add aarch64-apple-ios-sim");
  expect(sim).not.toContain("cargo test --locked --package xtask");
  expect(sim).toContain('cp "$PWD/clients/rune/target/debug/xtask" "$bundle/xtask"');
  // One build compiles and lints. Without these a warning on iOS alone would pass.
  const lints = { RUSTC_WORKSPACE_WRAPPER: "clippy-driver", CARGO_BUILD_WARNINGS: "deny" };
  const builds = nativeSteps.filter((step) => run(step).includes("cargo xtask ios build --out"));
  expect(builds.map((step) => step["env"])).toEqual([lints, lints]);
  // The journeys wait for the simulator app alone, so only its job spends cache.
  const caches = (lane: Table) =>
    steps(lane).filter((step) => uses(step).startsWith("Swatinem/rust-cache@"));
  expect(caches(simulator).map((step) => withInput(step, "shared-key"))).toEqual([
    "rune-ios-native",
  ]);
  expect(caches(device)).toEqual([]);
  const uploadByName = (lane: Table, artifactName: string) =>
    steps(lane).find(
      (step) =>
        uses(step).startsWith("actions/upload-artifact@") &&
        withInput(step, "name") === artifactName,
    );
  const simUpload = uploadByName(simulator, "qualification-ios-native");
  const deviceUpload = uploadByName(device, "qualification-ios-device");
  const simPath = String(withInput(simUpload ?? {}, "path"));
  const devicePath = String(withInput(deviceUpload ?? {}, "path"));
  expect(simPath).toContain("${{ runner.temp }}/ios-simulator/Phux*.app");
  expect(simPath).not.toContain("ios-device");
  expect(devicePath).toContain("${{ runner.temp }}/ios-device/*.log");
  expect(devicePath).toContain("${{ runner.temp }}/ios-device/tailnet/*.command.json");
  expect(devicePath).not.toContain(".app");
  expect(devicePath).not.toContain("ios-simulator");
  expect(deviceUpload?.["if"]).toBe("always()");
  expect(String(withInput(deviceUpload ?? {}, "name")).startsWith("rune-")).toBe(false);
  const journeys = uploadByName(
    job(build, "ios-qualify"),
    "qualification-ios-native-journeys-${{ matrix.transport }}",
  );
  expect(journeys?.["if"]).toBe("always()");
  expect(withInput(journeys ?? {}, "path")).toBe("${{ runner.temp }}/ios-qualification");
});

test("the exact-SHA server is published before either slow native build", () => {
  const build = workflow("rune-build.yml");
  const native = steps(job(build, "ios-native"));
  const server = native.findIndex((step) => withInput(step, "name") === "ios-sim-server");
  const clippy = native.findIndex(
    (step) => str(step["name"]) === "Build and lint the native simulator app",
  );
  expect(server).toBeGreaterThan(0);
  expect(clippy).toBeGreaterThan(server);
  const script = native.map(run).join("\n");
  expect(script.match(/cargo build --locked -p phux/g)).toHaveLength(1);
  expect(script).toContain('cp "$RUNNER_TEMP/ios-sim-server/phux" "$bundle/phux"');
});

test("a rune-macos dispatch is isolated from standalone pull requests", () => {
  const file = "rune-macos.yml";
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
  // Same repository and branch still differ: a ready/sync/close of the
  // standalone pull request cannot cancel an exact-head manual run.
  expect(group(file, pr)).toBe("rune-macos-standalone:no-phux/phux:refs/heads/foo-bar");
  expect(group(file, dispatch)).toBe("rune-macos-dispatch:no-phux/phux:refs/heads/foo-bar");
  expect(group(file, pr)).not.toBe(group(file, dispatch));
  // Repeated dispatches still coalesce per ref, whatever SHA they start from.
  expect(group(file, dispatch)).toBe(group(file, { ...dispatch, sha: "c".repeat(40) }));
  expect(evaluate(table(workflow(file)["concurrency"])["cancel-in-progress"], dispatch)).toBe(true);
  // A tag cannot cancel a same-named branch, and a fork keeps its boundary.
  expect(group(file, dispatch)).not.toBe(group(file, { ...dispatch, ref: "refs/tags/foo-bar" }));
  expect(group(file, { ...dispatch, repository: "fork/phux" })).not.toBe(group(file, dispatch));
});

test("rune-macos policies never share one group", () => {
  // A collision here lets one policy cancel another policy's required jobs.
  const file = "rune-macos.yml";
  const policy = (github: Table) => group(file, github);
  const pr = policy({
    ...push,
    event_name: "pull_request",
    head_ref: "topic",
    event: { pull_request: { head: { repo: { full_name: "no-phux/phux" } } } },
  });
  const dispatch = policy({
    ...push,
    event_name: "workflow_dispatch",
    ref: "refs/heads/topic",
    ref_name: "topic",
  });
  const groups = [
    policy({ ...push, sha: "a".repeat(40) }),
    policy({ ...push, sha: "b".repeat(40) }),
    pr,
    dispatch,
  ];
  expect(new Set(groups).size).toBe(groups.length);
  // Push keeps its own SHA, and the three ref-keyed policies stay distinct.
  expect(groups[0]).toBe(`rune-macos-standalone:${"a".repeat(40)}`);
  expect(groups[1]).toBe(`rune-macos-standalone:${"b".repeat(40)}`);
  expect(groups[2]).toBe("rune-macos-standalone:no-phux/phux:refs/heads/topic");
  expect(groups[3]).toBe("rune-macos-dispatch:no-phux/phux:refs/heads/topic");
});
