// The iOS simulator/device split and rune-macos concurrency namespaces.
// Split from native-gates.test.ts so both files stay under the token ratchet.
import { expect, test } from "bun:test";
import { list, str, table, type Table } from "../lib/value.ts";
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

test("the split preserves real native, trust, transport and signed-byte qualification", () => {
  const build = workflow("rune-build.yml");
  const simulator = steps(job(build, "ios-native")).map(run).join("\n");
  const qualifyJob = job(build, "ios-qualify");
  const qualify = steps(qualifyJob).map(run).join("\n");
  const device = steps(job(build, "ios-device")).map(run).join("\n");
  const ios = `${simulator}\n${qualify}\n${device}`;
  for (const command of [
    "aarch64-apple-ios-sim",
    "aarch64-apple-ios",
    "--target simulator",
    "--target device",
    "swift test",
    "--force-resolved-versions",
    "cargo build --locked -p phux",
    '"$RUNNER_TEMP/ios-qualify-bundle/xtask" ios qualify',
  ])
    expect(ios).toContain(command);
  expect(needs(qualifyJob)).toEqual(["ios-native"]);
  expect(table(qualifyJob["strategy"])["fail-fast"]).toBe(false);
  const matrix = list(table(table(qualifyJob["strategy"])["matrix"])["include"]).map(table);
  expect(matrix).toEqual([
    { lane: "quic", transport: "quic", opencode: false },
    { lane: "wss", transport: "wss", opencode: false },
    { lane: "opencode-quic", transport: "quic", opencode: true },
    { lane: "opencode-wss", transport: "wss", opencode: true },
  ]);
  expect(simulator).not.toContain("--target device");
  expect(device).not.toContain("--target simulator");
  expect(device).not.toContain("ios qualify");
  expect(device).not.toContain("swift test");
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
  // Tags still select all hosts and iOS by default, not the PR Linux subset.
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
    const gate = `${id === "evidence" ? "always() && " : ""}inputs.qualify == 'true'`;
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
  // A tag and the nightly call pass no qualify input, so the default stays on.
  expect(withInput(job(workflow("rune-client.yml"), "build"), "qualify")).toBeUndefined();
  expect(withInput(job(workflow("cache-warm.yml"), "rune"), "qualify")).toBeUndefined();
});

test("the device bundle is a required sibling with its own cache and forensic artifact", () => {
  const build = workflow("rune-build.yml");
  const simulator = job(build, "ios-native");
  const device = job(build, "ios-device");
  // Both legs are required: same host selection and no advisory waiver.
  expect(str(device["name"])).toBe("ios-device");
  expect(device["runs-on"]).toBe(simulator["runs-on"]);
  expect(device["if"]).toBe(simulator["if"]);
  expect(device["continue-on-error"]).toBeUndefined();
  expect(device["timeout-minutes"]).toBe(simulator["timeout-minutes"]);
  const sim = steps(simulator).map(run).join("\n");
  const body = steps(device).map(run).join("\n");
  expect(body).toContain(
    'cargo xtask ios build --out "$RUNNER_TEMP/ios-device" --target device --app-group group.sh.phux.rune.ios',
  );
  // Unsigned evidence only: no qualification, signing, CLI or secrets.
  expect(body).not.toMatch(
    /cargo xtask ios qualify|swift test|--opencode|sign-|provision|secrets\./,
  );
  // The desktop job runs the same driver suite once on the same Mac image.
  const desktop = job(build, "macos");
  expect(desktop["runs-on"]).toBe(simulator["runs-on"]);
  expect(desktop["continue-on-error"]).toBeUndefined();
  expect(withInput(steps(desktop)[1] ?? {}, "phase")).toBe("test");
  const driver = steps(action("rune-host")).find((step) => step["if"] === "inputs.phase == 'test'");
  expect(run(driver ?? {})).toContain("cargo test --locked --package xtask");
  expect(sim).not.toContain("cargo test --locked --package xtask");
  expect(sim).toContain('cp "$PWD/clients/rune/target/debug/xtask" "$bundle/xtask"');
  for (const command of [
    "--target aarch64-apple-ios-sim -- -D warnings",
    "--target aarch64-apple-ios-sim --features opencode-view -- -D warnings",
  ])
    expect(sim).toContain(command);
  // Independent cache series, and only main writes either.
  const cache = (lane: Table) =>
    steps(lane).filter((step) => uses(step).startsWith("Swatinem/rust-cache@"));
  const [simCache, deviceCache] = [cache(simulator), cache(device)];
  expect(simCache.length).toBe(1);
  expect(deviceCache.length).toBe(1);
  expect(withInput(simCache[0] ?? {}, "shared-key")).toBe("rune-ios-native");
  expect(withInput(deviceCache[0] ?? {}, "shared-key")).toBe("rune-ios-device");
  for (const step of [...simCache, ...deviceCache]) {
    expect(withInput(step, "save-if")).toBe("${{ github.ref == 'refs/heads/main' }}");
    expect(withInput(step, "cache-on-failure")).toBe("false");
  }
  // The simulator keeps its app forensics; the sharded qualify job uploads each
  // lane's evidence; the device uploads only JSON/log forensics under a non-rune name.
  const uploadByName = (lane: Table, artifactName: string) =>
    steps(lane).find(
      (step) =>
        uses(step).startsWith("actions/upload-artifact@") &&
        withInput(step, "name") === artifactName,
    );
  const simUpload = uploadByName(simulator, "qualification-ios-native");
  const deviceUpload = uploadByName(device, "qualification-ios-device");
  const qualifyUpload = uploadByName(
    job(build, "ios-qualify"),
    "qualification-ios-native-${{ matrix.lane }}",
  );
  const simPath = String(withInput(simUpload ?? {}, "path"));
  const devicePath = String(withInput(deviceUpload ?? {}, "path"));
  expect(simPath).toContain("${{ runner.temp }}/ios-simulator/Phux*.app");
  expect(simPath).not.toContain("ios-device");
  expect(devicePath).toContain("${{ runner.temp }}/ios-device/*.log");
  expect(devicePath).toContain("${{ runner.temp }}/ios-device/tailnet/*.command.json");
  expect(devicePath).not.toContain(".app");
  expect(devicePath).not.toContain("ios-simulator");
  expect(withInput(deviceUpload ?? {}, "name")).toBe("qualification-ios-device");
  expect(String(withInput(deviceUpload ?? {}, "name")).startsWith("rune-")).toBe(false);
  expect(deviceUpload?.["if"]).toBe("always()");
  expect(qualifyUpload?.["if"]).toBe("always()");
  expect(String(withInput(qualifyUpload ?? {}, "name")).startsWith("rune-")).toBe(false);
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
