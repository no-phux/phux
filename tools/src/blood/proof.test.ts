import { expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { lanes } from "./lanes.ts";
import { counts, enginesOf, sum, underWay, without, type Proof } from "./proof.ts";

const own = { id: 1 };
const run = {
  path: ".github/workflows/blood.yml",
  event: "workflow_dispatch",
  conclusion: "success",
  head_repository: own,
  repository: own,
  head_commit: { tree_id: "files" },
};

test("only a green run of this workflow on a branch of our own counts", () => {
  expect(counts(run, "files")).toBe(true);
  expect(counts({ ...run, event: "push", path: `${run.path}@refs/heads/x` }, "files")).toBe(true);
  for (const other of [
    { conclusion: "failure" },
    { conclusion: null },
    { event: "pull_request" },
    { head_commit: { tree_id: "others" } },
    { path: ".github/workflows/ci.yml" },
    { head_repository: { id: 2 } },
    { head_repository: null },
    { head_repository: null, repository: null },
  ]) {
    expect(counts({ ...run, ...other }, "files")).toBe(false);
  }
});

const green = { result: "success" };
const proof = (jobs: object, unit_mode = "workspace", unit_targets = "", more = {}): Proof => ({
  run: "7",
  needs: {
    plan: { ...green, outputs: { unit_mode, unit_targets, e2e: "true", ...more } },
    ...jobs,
  },
  engines: {},
});
const left = (...proofs: Proof[]): string =>
  Object.entries(without(lanes(undefined, false), proofs))
    .flatMap(([name, value]) => (value === true ? [name] : []))
    .join(" ");

test("a job that was skipped, or tried less, is run again", () => {
  const rest = "pool pool_x86 client desktop windows browser rune counts e2e engine";
  expect(left()).toBe(rest);
  expect(left(proof({ tests: { result: "skipped" }, client: green }))).toBe(rest);
  expect(left(proof({ tests: green }, "narrow", "phux:far_links"))).toBe(rest);
  expect(left(proof({ tests: green, client: green, terminal: green }))).toBe(
    "pool_x86 desktop windows browser rune counts e2e engine",
  );
  // Two runs together.
  expect(
    left(proof({ tests: green }), proof({ "tests-x86": green, rune: green, counts: green })),
  ).toBe("client desktop windows browser engine");
});

test("the same few tests count for the same few", () => {
  const needed = lanes(["crates/phux/tests/far_links.rs"], false);
  const same = proof({ tests: green }, needed.unit_mode, needed.unit_targets);
  expect(without(needed, [same]).pool).toBe(false);
  expect(without(needed, [proof({ tests: green }, "narrow", "phux:other")]).pool).toBe(true);
});

test("a run that says it tried the whole has tried all of phux's programs", () => {
  // The client is judged by this test, so the archive is the whole one.
  const one = lanes(["crates/phux/tests/terminal_e2e/far_links_e2e.rs"], false);
  expect(one).toMatchObject({ unit_mode: "workspace", unit_targets: "", e2e: true });
  // Nothing is left to start an engine for.
  const all = proof({ tests: green }, one.unit_mode, one.unit_targets);
  expect(without({ ...one, client: false }, [all])).toMatchObject({ pool: false, e2e: false });
});

test("tests without phux's programs, or a part of the rest, do not stand for all of it", () => {
  const all = lanes(undefined, false);
  const pool = (e2e: string): boolean =>
    without(all, [proof({ tests: green }, "workspace", "", { e2e })]).pool;
  expect([pool("true"), pool("false"), pool("")]).toEqual([false, true, true]);
  const rest = (tried: string, needed = all.rest): string =>
    without({ ...all, rest: needed }, [proof({ rest: green }, "workspace", "", { rest: tried })])
      .rest;
  expect(rest("ffi integrations native")).toBe("");
  expect(rest("native")).toBe(all.rest);
  expect(rest("ffi native", "native")).toBe("");
});

test("an engine with another byte or another name has another sum", () => {
  const root = mkdtempSync(join(tmpdir(), "phux-proof-test."));
  try {
    const engine = (name: string, bytes: string): string => {
      const at = mkdtempSync(join(root, "engine."));
      mkdirSync(join(at, "lib"));
      writeFileSync(join(at, "lib", name), bytes);
      return sum(at);
    };
    expect(engine("a", "1")).toBe(engine("a", "1"));
    expect(new Set([engine("a", "1"), engine("a", "2"), engine("b", "1")]).size).toBe(3);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("a run with chosen jobs leaves no engine for one that publishes", () => {
  const engines = { "engine-x": "sum" };
  expect(enginesOf({ display_title: "blood" }, engines)).toBe(engines);
  expect(enginesOf({ display_title: "only pool" }, engines)).toEqual({});
  expect(enginesOf({}, engines)).toEqual({});
});

test("the clock leaves a commit to the run of its push while that goes on", () => {
  const runs = (...all: string[]): boolean =>
    underWay({ workflow_runs: all.map((status) => ({ status })) });
  expect([runs(), runs("completed"), runs("completed", "queued")]).toEqual([false, false, true]);
});
