import { expect, test } from "bun:test";
import { recipeBody } from "../lib/just.ts";
import { selectE2e } from "../dev/e2e.ts";
import { table } from "../lib/value.ts";
import { action, job, run, steps, workflow } from "../policy/workflows.ts";
import { Classifier } from "./classify.ts";
import { plan } from "./plan.ts";

function select(specs: string): string[] {
  const selection = selectE2e(specs);
  return [selection.filter, ...selection.targets, ...selection.partitionExtra];
}

test("a narrow archive builds exactly the e2e binaries the runner selects, plus MCP", () => {
  expect(select("phux:recording_e2e,phux-server:perf:measure")).toEqual([
    "binary_id(phux::recording_e2e) + binary_id(phux-server::perf)",
    "--test",
    "discovery",
    "--test",
    "recording_e2e",
    "--test",
    "perf",
    "--no-tests=warn",
  ]);
});

test("unknown targets preserve the full lane even when mixed with a known harness", () => {
  expect(select("phux:service")).toEqual(select(""));
  expect(select("phux:recording_e2e,phux:service")).toEqual(select(""));
  expect(select("phux:service,phux:recording_e2e")).toEqual(select(""));
  expect(select("")).not.toContain("--no-tests=warn");
});

test("shared fixtures fail closed to the complete unit and e2e suites", () => {
  const classifier = new Classifier();
  const paths = ["crates/phux-server/tests/fixtures/upgrade-blob/0001.json"];
  const selected = plan(classifier.classify(paths), "pull_request", {
    pullRequestFast: true,
    scope: { kind: "diff", paths },
  });
  expect(selected).toMatchObject({ unitMode: "workspace", unitTargets: "", testFilterset: "" });
  expect(selected.lanes.has("tests")).toBe(true);
  expect(selected.lanes.has("e2e")).toBe(true);
});

test("CI passes the same narrow specs to the archive and e2e runner", () => {
  const ci = workflow("ci.yml");
  for (const id of ["test-build", "e2e"]) {
    const recipe = id === "test-build" ? "test-archive" : "e2e";
    const step = steps(job(ci, id)).find((candidate) => run(candidate).includes(`just ${recipe}`));
    expect(table(step?.["env"])["PHUX_UNIT_TARGETS"]).toBe(
      "${{ needs.plan.outputs.unit_targets }}",
    );
  }
});

test("the archive and runner use the shared e2e selection", () => {
  for (const [recipe, selection] of [
    ["test-archive", "${e2e_targets[@]}"],
    ["e2e", '-E "$e2e_filter"'],
  ] as const) {
    const body = recipeBody(recipe);
    expect(body).toContain('selection="$(bun tools/main.ts e2e-select)"');
    expect(body).toContain('eval "$selection"');
    expect(body).toContain(selection);
  }
});

test("only archive consumers use the slim test shell", () => {
  const ci = workflow("ci.yml");
  expect(steps(job(ci, "test-build")).map(run)).toContain("nix develop -c just test-archive");
  expect(steps(job(ci, "tests")).map(run)).toContain("nix develop .#test-archive -c just test");
  expect(steps(job(ci, "e2e")).map(run)).toContain("nix develop .#test-archive -c just e2e");
  const headroom = steps(action("setup-rust-lane")).find(
    (step) => step["name"] === "runner disk headroom",
  );
  expect(headroom?.["if"]).toBe("inputs.build-cache != 'none'");
});
