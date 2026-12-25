import { expect, test } from "bun:test";
import { Classifier } from "./classify.ts";
import { LINUX_QUALIFY, plan, planOutputs, reused, triggerFor } from "./plan.ts";
import {
  action,
  evaluate,
  job,
  needs,
  run,
  steps,
  uses,
  withInput,
  workflow,
} from "../policy/workflows.ts";
import { str, table } from "../lib/value.ts";

const classifier = new Classifier();

test("qualifying Linux CI and tags lint, test and package in parallel", () => {
  const build = workflow("rune-build.yml");
  const tests = job(build, "linux-checks");
  const inputs = { hosts: "linux", qualify: true, split: true };
  expect(evaluate(tests["if"], { inputs })).toBe(true);
  expect(evaluate(tests["if"], { inputs: { ...inputs, hosts: "macos" } })).toBe(false);
  expect(evaluate(tests["if"], { inputs: { ...inputs, qualify: false } })).toBe(false);
  const host = (id: string) =>
    steps(job(build, id)).find((step) => uses(step) === "./.github/actions/rune-host") ?? {};
  expect(withInput(job(workflow("rune-client.yml"), "build"), "split")).toBe(true);
  expect(withInput(host("linux-checks"), "phase")).toBe("${{ matrix.phase }}");
  expect(withInput(host("linux-checks"), "qualify")).toBe(false);
  const hosts = ["linux-x86_64", "linux-aarch64"].map((id) => {
    expect(evaluate(withInput(host(id), "phase"), { inputs })).toBe("package");
    expect(evaluate(withInput(host(id), "phase"), { inputs: { ...inputs, split: false } })).toBe(
      "all",
    );
    expect(evaluate(withInput(host(id), "qualify"), { inputs })).toBe(true);
    return id;
  });
  expect(hosts).toHaveLength(2);
  expect(table(table(tests["strategy"])["matrix"])["include"]).toEqual([
    { phase: "test", shard: "1/2" },
    { phase: "test", shard: "2/2" },
    { phase: "lint" },
  ]);
});

test.each([
  "clients/rune/src/main.rs",
  "crates/phux-protocol/src/lib.rs",
  "Cargo.toml",
  ".cargo/config.toml",
])("%s has partial PR coverage and full queue/main Linux qualification", (path) => {
  const c = classifier.classify([path]);
  const options = { pullRequestFast: true, scope: { kind: "diff" as const, paths: [path] } };
  const pr = plan(c, "pull_request", options);
  expect(pr.lanes.has("rune")).toBe(true);
  expect(pr.runeQualify).toBe(false);
  for (const token of LINUX_QUALIFY) expect(pr.coverage.split(",")).not.toContain(token);
  for (const event of ["push", "merge_group"]) {
    const full = plan(c, triggerFor(event), options);
    expect(full.coverage).toBe(`${pr.coverage},linux-aarch64,packaging`);
    expect(planOutputs(full, c)).toMatchObject({ rune: true, rune_qualify: true });
    expect(full).toMatchObject({ unitMode: "workspace", testFilterset: "" });
    const output = planOutputs(reused(full), c);
    expect(output).toMatchObject({ native: true, icount: true, rune: false, rune_qualify: false });
  }
});

test("main packages Rune as it ships only when its packaging changed", () => {
  const release = (paths: string[], event: string, fast = true) => {
    const c = classifier.classify(paths);
    const scope = { kind: "diff" as const, paths };
    const p = plan(c, triggerFor(event), { pullRequestFast: fast, scope });
    return planOutputs(p, c)["rune_release"];
  };
  const code = "clients/rune/src/main.rs";
  expect(release([code], "push")).toBe(false);
  expect(release([code, "clients/rune/Cargo.lock"], "push")).toBe(true);
  expect(release([".github/workflows/rune-build.yml"], "push")).toBe(true);
  // A pull request packages nothing, except the one that releases.
  expect(release(["clients/rune/Cargo.lock"], "pull_request")).toBe(false);
  expect(release([code], "pull_request", false)).toBe(true);
  // Without a known diff the package is the one that ships.
  const full = plan(classifier.classify([code]), "push", { scope: { kind: "full" } });
  expect(full.runeRelease).toBe(true);
  // A tag builds what it publishes, whatever main built before.
  const inputs = table(table(table(workflow("rune-build.yml")["on"])["workflow_call"])["inputs"]);
  expect(table(inputs["release"])).toMatchObject({ type: "boolean", default: true });
  expect(withInput(job(workflow("rune-client.yml"), "build"), "release")).toBeUndefined();
});

test("Linux mode is an explicit option, never the legacy queue boolean", () => {
  const paths = ["clients/rune/src/main.rs"];
  const c = classifier.classify(paths);
  const scope = { kind: "diff" as const, paths };
  const pr = plan(c, "pull_request", { scope, pullRequestFast: true });
  const dispatch = plan(c, "pull_request", { scope, pullRequestFast: true, runeQualify: true });
  expect(dispatch.coverage).toBe(`${pr.coverage},linux-aarch64,packaging`);
  expect([...dispatch.lanes]).toEqual([...pr.lanes]);
  for (const legacy of [true, false]) {
    expect(plan(c, "pull_request", legacy).runeQualify).toBe(true);
    expect(plan(c, "push", legacy).runeQualify).toBe(true);
  }
  const docs = plan(classifier.classify(["docs/development.md"]), "push");
  expect(docs.runeQualify).toBe(false);
  for (const token of LINUX_QUALIFY) expect(docs.coverage.split(",")).not.toContain(token);
});

test("Linux qualification uses the existing host action and defaults on for tags and nightly", () => {
  const build = workflow("rune-build.yml");
  const inputs = table(table(table(build["on"])["workflow_call"])["inputs"]);
  expect(table(inputs["qualify"])).toMatchObject({ type: "boolean", default: true });
  const ci = workflow("ci.yml");
  expect(withInput(job(ci, "rune"), "qualify")).toBe(
    "${{ needs.plan.outputs.rune_qualify == 'true' }}",
  );
  expect(needs(job(ci, "ci"))).toContain("queue-apple");
  for (const id of ["linux-x86_64", "linux-aarch64"]) {
    const host = steps(job(build, id)).find((step) => uses(step) === "./.github/actions/rune-host");
    expect(withInput(host ?? {}, "qualify")).toBe("${{ inputs.qualify }}");
  }
  expect(str(job(build, "linux-aarch64")["if"])).toContain("inputs.qualify");
  for (const [file, id] of [
    ["rune-client.yml", "build"],
    ["rune-macos.yml", "build"],
  ]) {
    expect(withInput(job(workflow(file ?? ""), id ?? ""), "qualify")).toBeUndefined();
  }
  const host = steps(action("rune-host"));
  expect(host.map(run).join("\n")).toContain("cargo test --locked --all-features");
  const packaged = host.filter((step) =>
    ["Package", "Launch the packaged app against a same-source server"].includes(
      str(step["name"]) ?? "",
    ),
  );
  expect(packaged).toHaveLength(2);
  for (const step of packaged) expect(step["if"]).toBe("inputs.qualify == 'true'");
});
