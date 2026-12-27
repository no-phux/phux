// Validation reuse must fail closed for mismatched trees and run provenance.
import { beforeEach, expect, test } from "bun:test";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Table } from "../lib/value.ts";
import { Classifier } from "./classify.ts";
import { plan, planOutputs, reused } from "./plan.ts";
import { artifactName, findValidation, type Receipt, type Source } from "./receipt.ts";

const expected: Receipt = {
  schema: 2,
  tree: "a".repeat(40),
  workflow: ".github/workflows/ci.yml",
  coverage: "guards,lint",
};
let run: Table;
let artifact: Table;
let files: Record<string, string>;
let commitTree: string;
let requested: Receipt;
const source: Source = {
  json(path) {
    if (path.endsWith("/runs/3")) return run;
    if (path.includes("/git/commits/")) return { tree: { sha: commitTree } };
    return { artifacts: [artifact] };
  },
  download(runId, name, dir) {
    expect([runId, name]).toEqual(["3", artifactName(requested)]);
    for (const [file, text] of Object.entries(files)) writeFileSync(join(dir, file), text);
  },
};
const find = (receipt = expected, pushSha?: string): unknown => {
  requested = receipt;
  return findValidation(receipt, "owner/project", source, pushSha);
};

beforeEach(() => {
  run = {
    conclusion: "success",
    event: "pull_request",
    head_sha: "c".repeat(40),
    path: expected.workflow,
    head_repository: { full_name: "owner/project" },
    repository: { full_name: "owner/project" },
  };
  artifact = { id: 2, workflow_run: { id: 3 }, expired: false, size_in_bytes: 400 };
  files = { "receipt.json": JSON.stringify(expected) };
  commitTree = expected.tree;
});

test("the artifact is named for the workflow file and tree", () => {
  expect(artifactName(expected)).toBe(`validation-ci-${"a".repeat(40)}`);
});

test("a successful exact tree is reused", () => {
  expect(find()).toBe(3);
});

test("an exact-tree partial PR Linux receipt cannot replace full main qualification", () => {
  const paths = ["clients/rune/src/main.rs"];
  const c = new Classifier().classify(paths);
  const options = { pullRequestFast: true, scope: { kind: "diff" as const, paths } };
  const pr = { ...expected, coverage: plan(c, "pull_request", options).coverage };
  const full = { ...expected, coverage: plan(c, "push", options).coverage };
  files["receipt.json"] = JSON.stringify(pr);
  expect(find(pr)).toBe(3);
  expect(find(full)).toBeUndefined();
  files["receipt.json"] = JSON.stringify(full);
  expect(find(full)).toBe(3);
});

test("a ci run never attests a rune-macos receipt", () => {
  const apple = { ...expected, workflow: ".github/workflows/rune-macos.yml" };
  files["receipt.json"] = JSON.stringify(apple);
  run["referenced_workflows"] = [
    { path: `owner/project/${apple.workflow}@refs/pull/1/merge`, sha: run["head_sha"] },
  ];
  expect(find(apple)).toBeUndefined();
  run["path"] = apple.workflow;
  expect(find(apple)).toBe(3);
});

test("release qualification needs a full native receipt from the exact main push SHA", () => {
  const apple = {
    ...expected,
    workflow: ".github/workflows/rune-macos.yml",
    coverage: "macos,rune_ios",
  };
  files["receipt.json"] = JSON.stringify(apple);
  run["path"] = apple.workflow;
  run["event"] = "push";
  run["head_branch"] = "main";
  const sha = String(run["head_sha"]);
  expect(find(apple, sha)).toBe(3);
  // The normal reuse path must still reject a push: no proof chains.
  expect(find(apple)).toBeUndefined();
  expect(find(apple, "d".repeat(40))).toBeUndefined();
  run["head_branch"] = "topic";
  expect(find(apple, sha)).toBeUndefined();
  run["head_branch"] = "main";
  run["event"] = "workflow_dispatch";
  expect(find(apple, sha)).toBeUndefined();
  run["event"] = "push";
  files["receipt.json"] = JSON.stringify({ ...apple, coverage: "macos" });
  expect(find(apple, sha)).toBeUndefined();
  files["receipt.json"] = JSON.stringify(apple);
  commitTree = "f".repeat(40);
  expect(find(apple, sha)).toBeUndefined();
});

test("web receipt reuse covers both browser jobs but keeps main's mandatory lanes", () => {
  const paths = ["crates/phux-server/src/lib.rs", "clients/phux-web/src/lib.rs"];
  const c = new Classifier().classify(paths);
  const options = { pullRequestFast: true, scope: { kind: "diff" as const, paths } };
  const pr = plan(c, "pull_request", options);
  const main = plan(c, "push", options);
  const receipt = { ...expected, coverage: main.coverage };
  expect(main.coverage).toBe(pr.coverage);
  expect(pr.coverage.split(",")).toContain("web");
  expect(pr.lanes.has("icount")).toBe(false);
  expect(pr.lanes.has("native")).toBe(false);
  files["receipt.json"] = JSON.stringify({ ...receipt, coverage: "guards,web" });
  expect(find(receipt)).toBeUndefined();
  files["receipt.json"] = JSON.stringify(receipt);
  expect(find(receipt)).toBe(3);
  expect([...reused(main).lanes]).toEqual(["icount", "native"]);
  // Both browser jobs share this output; reuse may skip them, not native/icount.
  expect(planOutputs(reused(main), c)).toMatchObject({
    web: false,
    native: true,
    icount: true,
  });
});

test.each<[string, () => void]>([
  ["a changed tree", () => (files["receipt.json"] = JSON.stringify({ ...expected, tree: "b" }))],
  ["a forged receipt from another commit", () => (commitTree = "d".repeat(40))],
  ["a failed run", () => (run["conclusion"] = "failure")],
  ["an in-flight run", () => (run["conclusion"] = null)],
  ["a dispatched run", () => (run["event"] = "workflow_dispatch")],
  ["a main push run", () => (run["event"] = "push")],
  [
    "different lane coverage",
    () => (files["receipt.json"] = JSON.stringify({ ...expected, coverage: "guards" })),
  ],
  ["another workflow", () => (run["path"] = "other.yml")],
  ["a fork run", () => (run["head_repository"] = { full_name: "fork/project" })],
  ["an expired artifact", () => (artifact["expired"] = true)],
  ["an oversized artifact", () => (artifact["size_in_bytes"] = 100000)],
  ["an artifact with extra files", () => (files["unwanted.sh"] = "exit 1")],
  ["an oversized receipt", () => (files["receipt.json"] = " ".repeat(5000))],
])("%s is not reused", (_, change) => {
  change();
  expect(find()).toBeUndefined();
});

test("a failed receipt download is no proof, not a crash", () => {
  const failing: Source = {
    json: (path) => source.json(path),
    download() {
      throw new Error("HTTP 503: 503 Egress is over the account limit.");
    },
  };
  expect(findValidation(expected, "owner/project", failing)).toBeUndefined();
});
