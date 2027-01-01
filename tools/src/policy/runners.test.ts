// Workflows use free public compute and spend the shared cache budget only
// from main.
import { expect, test } from "bun:test";
import { str, table, type Table } from "../lib/value.ts";
import {
  action,
  actionNames,
  job,
  jobs,
  needs,
  run,
  steps,
  uses,
  withInput,
  workflow,
  workflowNames,
  workflowText,
} from "./workflows.ts";

const STANDARD = new Set([
  "ubuntu-latest",
  "ubuntu-24.04",
  "ubuntu-24.04-arm",
  "windows-2022",
  "windows-2025",
  "xcode-27",
  "macos-26",
]);
const MAIN = "github.ref == 'refs/heads/main'";
const CACHE_WRITERS = new Set([
  "actions/cache/save",
  "Swatinem/rust-cache",
  "jdx/mr-boxington-action",
]);

test("all runner selectors are standard public capacity", () => {
  for (const name of workflowNames()) {
    const body = workflowText(name);
    for (const [, selector] of body.matchAll(/^\s*(?:runs-on:|- os:) (.+)$/gm)) {
      const allowed = STANDARD.has(selector ?? "") || selector === "${{ matrix.os }}";
      expect([name, selector, allowed]).toEqual([name, selector, true]);
    }
    for (const [, axis] of body.matchAll(/^\s*os: \[(.+)\]$/gm)) {
      const others = axis?.split(", ").filter((selector) => !STANDARD.has(selector));
      expect([name, others]).toEqual([name, []]);
    }
  }
});

test.each(["guards", "integrations"])("%s uses cached jdix tools on Linux x64", (id) => {
  const lane = job(workflow("ci.yml"), id);
  expect(lane["runs-on"]).toBe("ubuntu-24.04");
  const all = steps(lane);
  const setup = all.findIndex((step) => uses(step) === "./.github/actions/setup-jdix");
  expect(setup).toBeGreaterThanOrEqual(0);
  const command = all.findIndex((step) => run(step).startsWith("jdix x --no-build "));
  expect(command).toBeGreaterThan(setup);
  expect(all[command]?.["if"]).toBe(all[setup]?.["if"]);
  expect(run(all[command] ?? {})).toContain(".#just ");
});

test("the phone client is checked on Linux and built on macOS", () => {
  const rune = workflow("rune-build.yml");
  expect(str(job(rune, "linux-checks")["runs-on"])).toBe("ubuntu-24.04");
  expect(str(job(rune, "ios-native")["runs-on"])).toBe("macos-26");
});

test("closing a pull request cancels its in-flight ci run", () => {
  // `closed` joins the PR's latest-wins group and then runs nothing.
  // Anything but a push cancels, so a close still drops the in-flight run.
  // A push leaves the running run (release-please and next need its green).
  const ci = workflow("ci.yml");
  expect(table(table(ci["on"])["pull_request"])["types"]).toContain("closed");
  expect(table(ci["concurrency"])["cancel-in-progress"]).toBe("${{ github.event_name != 'push' }}");
  for (const [id, lane] of Object.entries(jobs(ci))) {
    const gate = str(lane["if"]) ?? "";
    const reaches = needs(lane).length > 0 && !gate.includes("always()");
    expect([
      id,
      reaches ||
        gate.includes("github.event.action != 'closed'") ||
        gate.includes("event_name == 'push'"),
    ]).toEqual([id, true]);
  }
});

test("pull request lanes never write to the shared cache budget", () => {
  // The 10 GB Actions cache is LRU across every ref, and a PR entry is
  // restorable only from that PR: any PR write evicts the warm main entries.
  const triggered = workflowNames()
    .map(workflow)
    .filter((document) => "pull_request" in table(document["on"]));
  // A called workflow runs under its caller's event, so it is a PR lane too.
  const called = triggered
    .flatMap((document) => Object.values(jobs(document)).map(uses))
    .filter((ref) => ref.startsWith("./.github/workflows/"))
    .map((ref) => workflow(ref.replace("./.github/workflows/", "")));
  const pullRequest = [...triggered, ...called];
  // Enumerate every local composite, including Rune's.
  const all: Table[] = [
    ...actionNames().flatMap((name) => steps(action(name))),
    ...pullRequest.flatMap((document) => Object.values(jobs(document)).flatMap(steps)),
  ];
  let caches = 0;
  for (const step of all) {
    const name = uses(step).split("@")[0] ?? "";
    if (name === "actions/cache/save") expect(str(step["if"])).toContain(MAIN);
    if (name === "Swatinem/rust-cache") expect(str(withInput(step, "save-if"))).toContain(MAIN);
    // The only extra save mode is an explicit main dispatch opt-in. The
    // runner supplies the real source event; PRs cannot enter this mode.
    const inputs = Object.keys(table(step["with"]));
    if (name === "jdx/mr-boxington-action") {
      expect(inputs.filter((key) => key.startsWith("save-on"))).toEqual([
        "save-on-workflow-dispatch",
      ]);
      expect(withInput(step, "save-on-workflow-dispatch")).toBe(
        "${{ inputs.record-main-cache == 'true' && github.ref == 'refs/heads/main' && github.event_name == 'workflow_dispatch' }}",
      );
    }
    // actions/cache saves on every event.
    expect(name).not.toBe("actions/cache");
    if (CACHE_WRITERS.has(name)) caches++;
  }
  expect(caches).toBeGreaterThanOrEqual(2);
});

test("a numbered release compiles everything, and a commit's build takes only what main stored", () => {
  const all = ["build-cli.yml", "build-edge.yml"].flatMap((file) =>
    Object.values(jobs(workflow(file))).flatMap(steps),
  );
  const caches = all.filter((step) => uses(step).startsWith("Swatinem/rust-cache@"));
  expect(caches.length).toBe(3);
  for (const step of caches) {
    expect(withInput(step, "cache-targets")).toBe("${{ inputs.channel != 'stable' }}");
    expect(withInput(step, "shared-key")).toBe(
      "${{ inputs.channel == 'stable' && 'release' || 'commit' }}-edge-${{ env.TARGET }}",
    );
    expect(withInput(step, "save-if")).toBe(`\${{ ${MAIN} }}`);
  }
});

test("a numbered release takes no edge, page or compiled test of another run", () => {
  const release = Object.values(jobs(workflow("release.yml"))).filter(
    (each) => str(each["uses"]) === "./.github/workflows/build-cli.yml",
  );
  expect(release.map((each) => table(each["with"])["channel"])).toEqual(
    release.map(() => "stable"),
  );
  expect(release.length).toBeGreaterThan(0);
  const build = jobs(workflow("build-cli.yml"));
  expect(table(job(workflow("build-cli.yml"), "edge")["with"])["channel"]).toBe(
    "${{ inputs.channel }}",
  );
  const all = [build, jobs(workflow("build-edge.yml"))].flatMap((each) =>
    Object.values(each).flatMap(steps),
  );
  for (const step of all) {
    expect(run(step)).not.toMatch(/blood-same-rust|blood-ready|gh run download/);
    // Without one of these a download is of this run.
    for (const other of ["run-id", "kept-run"]) expect(withInput(step, other)).toBeUndefined();
  }
  // edge-build.test.ts has what `stable` means to them.
  const edge = all.filter((step) => /blood-edge (?:plan|take)/.test(run(step)));
  expect(edge.length).toBe(3);
  for (const step of edge) expect(run(step)).toMatch(/blood-edge (?:plan|take) .*"\$CHANNEL"$/m);
});

test("only main prunes the build cache", () => {
  const prune = job(workflow("ci.yml"), "prune-build-cache");
  expect(str(prune["if"])).toContain(`github.event_name == 'push' && ${MAIN}`);
  expect(table(prune["permissions"])["actions"]).toBe("write");
  const warm = job(workflow("cache-warm.yml"), "prune-build-cache");
  const gate = str(warm["if"]) ?? "";
  expect(gate).toContain(MAIN);
  expect(gate).toContain("github.event_name == 'workflow_dispatch'");
  expect(table(warm["permissions"])["actions"]).toBe("write");
});

test("the mbx warm stays on Linux and only main dispatches opt into saves", () => {
  const warm = workflow("cache-warm.yml");
  for (const id of ["rust-lint", "rust-test", "rust-icount"]) {
    const lane = job(warm, id);
    expect(str(lane["runs-on"]) ?? "").toMatch(/^ubuntu-/);
    const gate = str(lane["if"]) ?? "";
    expect(gate).toBe("github.event_name == 'workflow_dispatch'");
  }
  const setup = action("setup-rust-lane");
  expect(str(table(table(setup["inputs"])["record-main-cache"])["default"])).toBe("false");
  const mbx = steps(setup).find((step) => uses(step).startsWith("jdx/mr-boxington-action"));
  expect(table(mbx?.["env"])["GITHUB_EVENT_NAME"]).toBeUndefined();
  const saveDispatch = str(withInput(mbx ?? {}, "save-on-workflow-dispatch")) ?? "";
  expect(saveDispatch).toContain("inputs.record-main-cache == 'true'");
  expect(saveDispatch).toContain(MAIN);
  expect(saveDispatch).toContain("github.event_name == 'workflow_dispatch'");
  const opted = workflowNames().flatMap((name) =>
    Object.values(jobs(workflow(name)))
      .flatMap(steps)
      .filter((step) => uses(step) === "./.github/actions/setup-rust-lane")
      .filter((step) => str(withInput(step, "record-main-cache")) === "true")
      .map(() => name),
  );
  expect(opted).toEqual(["cache-warm.yml", "cache-warm.yml", "cache-warm.yml"]);
});

test("a pull request or push builds the Nix package on a Mac only when it changes the Nix files", () => {
  const nix = workflow("nix-package.yml");
  const plan = job(nix, "plan");
  expect(plan["if"]).toContain(
    "github.event_name == 'pull_request' || github.event_name == 'push'",
  );
  const pattern = /grep -Eq '([^']+)'/.exec(steps(plan).map(run).join("\n"))?.[1] ?? "";
  const files = {
    "flake.nix": true,
    "flake.lock": true,
    "nix/package.nix": true,
    ".github/workflows/nix-package.yml": true,
    "crates/phux/src/nix/a.rs": false,
    "docs/flake.nix.md": false,
  };
  const found = Object.keys(files).map((file) => [file, new RegExp(pattern).test(file)]);
  expect(Object.fromEntries(found)).toEqual(files);
  const build = job(nix, "build");
  expect([needs(build), build["if"]]).toEqual([
    ["plan"],
    "${{ !cancelled() && github.event.action != 'closed' }}",
  ]);
  const matrix = JSON.stringify(table(build["strategy"])["matrix"]);
  expect(matrix).toContain("needs.plan.result != 'skipped' && needs.plan.outputs.nix != 'true'");
});
