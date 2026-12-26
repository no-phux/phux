// The iOS simulator/device split and rune-macos concurrency namespaces.
// Split from native-gates.test.ts so both files stay under the token ratchet.
import { expect, test } from "bun:test";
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
} from "../policy/workflows.ts";

/** The expression context: an unqualified run with auto-release on, overridable per case. */
function context(github: Table, extra: Table): Table {
  return {
    github,
    inputs: { qualify: false },
    vars: { RUNE_AUTO_RELEASE: "true" },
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
  expect(key("merge_group", 1)).not.toBe(key("merge_group", 2));
  expect(key("pull_request", 3, true)).toBe(key("pull_request", 3));
  expect(key("pull_request", 3)).not.toBe(key("push", 2));
  expect(key("pull_request", 3)).not.toBe(key("pull_request", 4));
});

test("the native jobs preserve real bridge, transport and signed-byte qualification", () => {
  const build = workflow("rune-build.yml");
  const simulator = steps(job(build, "ios-native")).map(run).join("\n");
  const qualifyJob = job(build, "ios-qualify");
  const qualify = steps(qualifyJob).map(run).join("\n");
  const ios = `${simulator}\n${qualify}`;
  for (const command of [
    "aarch64-apple-ios-sim",
    "aarch64-apple-ios",
    "--target simulator",
    "--target device",
    "swift test",
    "--force-resolved-versions",
    "cargo build --locked -p phux",
    "pair quic opencode-quic",
    "pair wss opencode-wss",
  ])
    expect(ios).toContain(command);
  expect(needs(qualifyJob)).toEqual(["ios-native"]);
  expect(qualifyJob["strategy"]).toBeUndefined();
  expect(qualify).toContain('"$bundle/xtask" ios qualify');
  expect(qualify).toContain('[[ "$lane" != opencode-* ]]');
  expect(qualify).toContain('extra=(--opencode "$RUNNER_TEMP/rune-opencode/opencode")');
  expect(qualify).toContain('wait "$left" || status=1');
  expect(qualify).toContain('wait "$right" || status=1');
  expect(qualify).toContain('exit "$status"');
  expect(qualify).not.toContain("${{ matrix.");
  const desktop = steps(action("rune-host")).map(run).join("\n");
  for (const command of [
    "cargo test --locked --all-features",
    "cargo xtask package",
    "sign-macos-desktop.sh --check-config",
    "xcrun stapler validate",
    "spctl --assess",
    "cargo xtask qualify",
  ])
    expect(desktop).toContain(command);
  expect(withInput(job(workflow("rune-client.yml"), "build"), "hosts")).toBeUndefined();
  const inputs = table(table(table(build["on"])["workflow_call"])["inputs"]);
  expect(table(inputs["hosts"])["default"]).toBe("all");
  expect(table(inputs["ios"])["default"]).toBe(true);
  expect(table(inputs["qualify"])["default"]).toBe(true);
  const host = steps(action("rune-host"));
  const packaged = host.filter((step) => {
    const name = str(step["name"]) ?? "";
    return name === "Package" || name.startsWith("Launch the packaged app");
  });
  expect(packaged.map((step) => str(step["if"]))).toEqual([
    "inputs.qualify == 'true'",
    "inputs.qualify == 'true'",
  ]);
  const signing = host.filter((step) => run(step).includes("sign-macos-desktop.sh"));
  expect(signing.length).toBe(2);
  for (const step of signing) expect(str(step["if"])).toContain("inputs.qualify == 'true'");
  const uploads = host.filter((step) => uses(step).startsWith("actions/upload-artifact@"));
  expect(uploads.length).toBe(4);
  for (const [index, id] of ["evidence", "archive"].entries()) {
    const first = uploads[index * 2] ?? {};
    const retry = uploads[index * 2 + 1] ?? {};
    const gate = `${id === "evidence" ? "always() && " : ""}inputs.qualify == 'true'${id === "archive" ? " && inputs.release == 'true'" : ""}`;
    expect(first["id"]).toBe(id);
    expect(first["if"]).toBe(gate);
    expect(first["continue-on-error"]).toBe(true);
    expect(retry["if"]).toBe(`${gate} && steps.${id}.outcome == 'failure'`);
    expect(retry["continue-on-error"]).toBeUndefined();
    expect(retry["with"]).toEqual({ ...table(first["with"]), "if-no-files-found": "error" });
    expect(withInput(retry, "overwrite")).toBeUndefined();
  }
  const x86 = job(build, "linux-x86_64");
  const arm = job(build, "linux-aarch64");
  expect(str(x86["name"])).toBe("linux-x86_64");
  expect(steps(x86).map(run).join("\n")).not.toContain("--package xtask");
  expect(str(arm["name"])).toBe("linux-aarch64");
  expect(str(arm["runs-on"])).toBe("ubuntu-24.04-arm");
  expect(str(arm["if"])).toContain("inputs.qualify");
  expect(
    withInput(steps(x86).find((step) => uses(step).includes("rune-host")) ?? {}, "qualify"),
  ).toBe("${{ inputs.qualify }}");
  expect(withInput(job(workflow("rune-client.yml"), "build"), "qualify")).toBeUndefined();
});

test("simulator and device proof share one required uncached native job", () => {
  const build = workflow("rune-build.yml");
  const simulator = job(build, "ios-native");
  expect(simulator["name"]).toBe("ios-native-simulator");
  expect(simulator["continue-on-error"]).toBeUndefined();
  const nativeSteps = steps(simulator);
  const sim = nativeSteps.map(run).join("\n");
  const deviceStep = nativeSteps.find(
    (step) => step["name"] === "Build and lint the unsigned device bundle",
  );
  expect(run(deviceStep ?? {})).toContain(
    'cargo xtask ios build --out "$RUNNER_TEMP/ios-device" --target device --app-group group.sh.phux.rune.ios',
  );
  expect(run(deviceStep ?? {})).not.toMatch(/ios qualify|swift test|sign-|provision|secrets\./);
  expect(sim).toContain("rustup target add aarch64-apple-ios-sim aarch64-apple-ios");
  expect(sim).not.toContain("cargo test --locked --package xtask");
  expect(sim).toContain('cp "$PWD/clients/rune/target/debug/xtask" "$bundle/xtask"');
  // One build compiles and lints. Without these a warning on iOS alone would pass.
  const lints = { RUSTC_WORKSPACE_WRAPPER: "clippy-driver", CARGO_BUILD_WARNINGS: "deny" };
  const builds = nativeSteps.filter((step) => run(step).includes("cargo xtask ios build --out"));
  expect(builds.map((step) => step["env"])).toEqual([lints, lints]);
  expect(nativeSteps.some((step) => uses(step).startsWith("Swatinem/rust-cache@"))).toBe(false);
  // Desktop runs the same driver tests, and lints what only a Mac compiles in the same build.
  const desktop = job(build, "macos");
  expect(desktop["runs-on"]).toBe(simulator["runs-on"]);
  expect(desktop["continue-on-error"]).toBeUndefined();
  expect(withInput(steps(desktop)[1] ?? {}, "phase")).toBe("test");
  const driver = steps(action("rune-host")).find(
    (step) => step["if"] === "inputs.phase == 'test' && inputs.shard == ''",
  );
  expect(run(driver ?? {})).toContain("cargo test --locked --package xtask");
  for (const [os, wrapper, warnings] of [
    ["macOS", "clippy-driver", "deny"],
    ["Linux", "", "warn"],
  ]) {
    const env = table(driver?.["env"]);
    const at = { runner: { os } };
    expect(evaluateIn(env["RUSTC_WORKSPACE_WRAPPER"], at)).toBe(wrapper);
    expect(evaluateIn(env["CARGO_BUILD_WARNINGS"], at)).toBe(warnings);
  }
  const uploadByName = (lane: Table, artifactName: string) =>
    steps(lane).find(
      (step) =>
        uses(step).startsWith("actions/upload-artifact@") &&
        withInput(step, "name") === artifactName,
    );
  const simUpload = uploadByName(simulator, "qualification-ios-native");
  const deviceUpload = uploadByName(simulator, "qualification-ios-device");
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
  const journeys = uploadByName(job(build, "ios-qualify"), "qualification-ios-native-journeys");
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
  const download = steps(action("rune-host")).find(
    (step) => str(step["name"]) === "Find the same-run simulator server on macOS",
  );
  expect(withInput(download ?? {}, "pattern")).toBe("ios-sim-server");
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
  const policy = (github: Table, extra: Table = {}) => group(file, github, extra);
  const pr = (qualify: boolean, head = "topic") =>
    policy(
      {
        ...push,
        event_name: "pull_request",
        head_ref: head,
        event: { pull_request: { head: { repo: { full_name: "no-phux/phux" } } } },
      },
      { inputs: { qualify } },
    );
  const dispatch = policy({
    ...push,
    event_name: "workflow_dispatch",
    ref: "refs/heads/topic",
    ref_name: "topic",
  });
  const groups = [
    policy({ ...push, sha: "a".repeat(40) }),
    policy({ ...push, sha: "b".repeat(40) }),
    pr(false),
    pr(true),
    dispatch,
  ];
  expect(new Set(groups).size).toBe(groups.length);
  // Push keeps its own SHA, and the three ref-keyed policies stay distinct.
  expect(groups[0]).toBe(`rune-macos-standalone:${"a".repeat(40)}`);
  expect(groups[1]).toBe(`rune-macos-standalone:${"b".repeat(40)}`);
  expect(groups[2]).toBe("rune-macos-standalone:no-phux/phux:refs/heads/topic");
  expect(groups[3]).toBe("rune-macos-required:no-phux/phux:refs/heads/topic");
  expect(groups[4]).toBe("rune-macos-dispatch:no-phux/phux:refs/heads/topic");
});
