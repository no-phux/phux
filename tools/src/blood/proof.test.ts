import { expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { lanes } from "./lanes.ts";
import {
  counts,
  enginesOf,
  NOTHING,
  proved,
  proofs,
  sum,
  underWay,
  without,
  type Proof,
} from "./proof.ts";

const own = { id: 1 };
const run = {
  path: ".github/workflows/blood.yml",
  event: "workflow_dispatch",
  status: "completed",
  conclusion: "success",
  display_title: "blood",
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
    { status: "in_progress" },
    { status: null },
    { event: "pull_request" },
    { head_commit: { tree_id: "others" } },
    { path: ".github/workflows/ci.yml" },
    { head_repository: { id: 2 } },
    { head_repository: null },
    { head_repository: null, repository: null },
    { head_repository: { id: null }, repository: { id: null } },
    { head_repository: { id: 0 }, repository: { id: 0 } },
  ]) {
    expect(counts({ ...run, ...other }, "files")).toBe(false);
  }
});

test("a failed run of this workflow on these files may prove its green jobs, unless it was partial", () => {
  expect(proved(run, "files")).toBe(true);
  expect(proved({ ...run, conclusion: "failure" }, "files")).toBe(true);
  expect(counts({ ...run, conclusion: "failure" }, "files")).toBe(false);
  // A partial green run still proved the jobs it ran; a partial failed one says nothing reliable.
  expect(proved({ ...run, conclusion: "success", display_title: "only pool" }, "files")).toBe(true);
  expect(proved({ ...run, conclusion: "failure", display_title: "only pool" }, "files")).toBe(
    false,
  );
  expect(proved({ ...run, conclusion: "failure", display_title: undefined }, "files")).toBe(false);
  for (const other of [
    { conclusion: "cancelled" },
    { conclusion: null },
    { status: "queued" },
    { event: "pull_request" },
    { head_commit: { tree_id: "others" } },
    { path: ".github/workflows/ci.yml" },
    { head_repository: { id: 2 } },
    { head_repository: null },
    { head_repository: null, repository: null },
    { head_repository: { id: null }, repository: { id: null } },
  ]) {
    expect(proved({ ...run, ...other }, "files")).toBe(false);
  }
});

const green = { result: "success" };
const proof = (jobs: object, unit_mode = "workspace", unit_targets = "", more = {}): Proof => ({
  run: "7",
  sha: "a".repeat(40),
  needs: {
    plan: { ...green, outputs: { unit_mode, unit_targets, e2e: "true", ...more } },
    lint: green,
    ...jobs,
  },
  engines: {},
});
const left = (...proofs: Proof[]): string =>
  Object.entries(without(lanes(undefined, false), proofs))
    .flatMap(([name, value]) => (value === true ? [name] : []))
    .join(" ");

test("a job that was skipped, or tried less, is run again", () => {
  const rest = "pool pool_x86 client judge desktop windows rune counts e2e engine";
  expect(left()).toBe(rest);
  expect(left(proof({ tests: { result: "skipped" }, client: green }))).toBe(rest);
  expect(left(proof({ tests: green }, "narrow", "phux:far_links"))).toBe(rest);
  expect(left(proof({ tests: green, client: green, terminal: green }))).toBe(
    "pool_x86 judge desktop windows rune counts e2e engine",
  );
  // Two runs together.
  expect(
    left(proof({ tests: green }), proof({ "tests-x86": green, rune: green, counts: green })),
  ).toBe("client judge desktop windows engine");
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
  expect(rest("integrations native server-mac")).toBe("");
  expect(rest("native")).toBe(all.rest);
  expect(rest("integrations native", "native")).toBe("");
});

test("a failed or skipped candidate lint keeps the pool, and an older green lint cannot hide it", () => {
  const all = lanes(undefined, false);
  const jobs = {
    tests: green,
    "tests-x86": green,
    client: green,
    terminal: green,
    "app-tests": green,
    desktop: green,
    windows: green,
    rune: green,
    rest: green,
    counts: green,
  };
  const failed = proof({ ...jobs, lint: { result: "failure" } });
  const skipped = proof({ ...jobs, lint: { result: "skipped" } });
  const passed = proof(jobs);
  const none = (): typeof NOTHING => NOTHING;
  expect(without(all, [failed], none, true).pool).toBe(true);
  expect(without(all, [skipped], none, true).pool).toBe(true);
  expect(without(all, [passed], none, true).pool).toBe(false);
  expect(without(all, [passed, failed], none, true).pool).toBe(true);
  // On main the candidate's lint is not a job.
  expect(without(all, [failed], none, false).pool).toBe(false);
});

// Run 52176891840 was green except `lint`. Run 52180107665 changed one doc comment in
// crates/phux-window/src/linux/keys.rs and repeated every lane instead of reusing the unaffected ones.
const failedLint = (): Proof => ({
  run: "52176891840",
  sha: "5f6f7d0d894849f9d3d4044b2555159e4d667bfa",
  needs: {
    plan: {
      ...green,
      outputs: {
        unit_mode: "workspace",
        unit_targets: "",
        e2e: "true",
        rest: "integrations native",
      },
    },
    engine: green,
    lint: { result: "failure" },
    tests: green,
    "tests-x86": green,
    client: green,
    terminal: green,
    "app-tests": green,
    desktop: green,
    windows: { result: "skipped" },
    rune: green,
    rest: green,
    counts: { result: "skipped" },
  },
  engines: {},
});

test("the real doc comment follow-up reuses only the failed run's unaffected lanes and tries lint again", () => {
  const needed = {
    ...lanes(undefined, false),
    windows: false,
    counts: false,
    rest: "integrations native",
  };
  const stale = lanes(["crates/phux-window/src/linux/keys.rs"], false);
  expect(stale).toMatchObject({ pool: true, client: true, e2e: true, desktop: false });
  const left = without(needed, [failedLint()], () => stale, true);
  expect(left).toMatchObject({
    pool: true,
    pool_x86: false,
    client: true,
    desktop: false,
    windows: false,
    rune: false,
    rest: "",
    counts: false,
    engine: true,
    e2e: true,
  });
  // No proof suppressed the pool, so blood.yml's lint job runs for this candidate.
  expect(stale.pool).toBe(true);
});

test("a docs-only follow-up still reruns lint that failed before, and nothing else it does not need", () => {
  const needed = {
    ...lanes(undefined, false),
    windows: false,
    counts: false,
    rest: "integrations native",
  };
  const stale = lanes(["docs/install.md"], false);
  expect(Object.values(stale).some((value) => value === true)).toBe(false);
  const left = without(needed, [failedLint()], () => stale, true);
  expect(left).toMatchObject({ pool: true, pool_x86: false, client: false, desktop: false });
});

test("a Rust source or documentation-input edit never reuses the lanes it can break", () => {
  const needed = {
    ...lanes(undefined, false),
    windows: false,
    counts: false,
    rest: "integrations native",
  };
  const leftFor = (path: string): ReturnType<typeof without> =>
    without(needed, [failedLint()], () => lanes([path], false), true);
  expect(leftFor("crates/phux-window/src/linux/keys.rs")).toMatchObject({
    pool: true,
    client: true,
  });
  expect(leftFor("crates/phux-protocol/src/lib.rs")).toMatchObject({
    pool: true,
    client: true,
    rune: true,
    e2e: true,
  });
  expect(leftFor("crates/phux/tests/far_links.rs")).toMatchObject({ pool: true });
  expect(leftFor("docs/building.md")).toMatchObject({ pool: true, client: true });
  expect(leftFor("docs/spec/wire-schema-2.json")).toMatchObject({ pool: true, client: true });
  // Any uncertainty about what changed reruns every needed lane.
  const unsure = without(needed, [failedLint()], () => lanes(undefined, false), true);
  expect(unsure).toMatchObject({
    pool: true,
    pool_x86: true,
    client: true,
    desktop: true,
    rune: true,
    e2e: true,
    engine: true,
  });
});

// A stored zip with one DEFLATE-less entry, as GitHub stores artifacts.
const numbers = (...each: (readonly [bytes: 2 | 4, value: number])[]): Buffer =>
  Buffer.concat(
    each.map(([bytes, value]) => {
      const number = Buffer.alloc(bytes);
      number.writeUIntLE(value, 0, bytes);
      return number;
    }),
  );
const digest = (bytes: Uint8Array | string): string =>
  new Bun.CryptoHasher("sha256").update(bytes).digest("hex");

/** A zip of only FILES, as the proof artifact is uploaded. */
function zipped(files: Record<string, string>): Uint8Array {
  const all = Object.entries(files);
  const local: Buffer[] = [];
  const central: Buffer[] = [];
  let at = 0;
  for (const [name, text] of all) {
    const head = numbers([2, 20], [2, 0], [2, 0], [4, 0x210000], [4, Bun.hash.crc32(text)]);
    const sizes = numbers([4, text.length], [4, text.length], [2, name.length], [2, 0]);
    const entry = Buffer.concat([numbers([4, 0x4034b50]), head, sizes, Buffer.from(name + text)]);
    const rest = numbers([2, 0], [2, 0], [2, 0], [4, 0], [4, at]);
    central.push(numbers([4, 0x2014b50], [2, 20]), head, sizes, rest, Buffer.from(name));
    local.push(entry);
    at += entry.length;
  }
  const index = Buffer.concat(central);
  const counted = [2, all.length] as const;
  const end = numbers([4, 0x6054b50], [2, 0], [2, 0], counted, counted, [4, index.length], [4, at]);
  return Buffer.concat([...local, index, end, numbers([2, 0])]);
}

test("a failed run's proof counts only with its own run, tree, artifact digest and shape", () => {
  const tree = "files";
  const sha = "a".repeat(40);
  const engineSum = "c".repeat(64);
  const said = {
    needs: { plan: { ...green, outputs: {} }, lint: { result: "failure" }, tests: green },
    engines: { "engine-x": engineSum },
  };
  const good = {
    id: 7,
    path: run.path,
    event: "workflow_dispatch",
    status: "completed",
    conclusion: "failure",
    display_title: "blood",
    head_sha: sha,
    head_repository: own,
    repository: own,
    head_commit: { tree_id: tree },
    created_at: "2026-12-27T21:51:44Z",
  };
  const lookup = (
    ran: object = good,
    zip: Uint8Array = zipped({ "proof.json": JSON.stringify(said) }),
    over: object = {},
  ): {
    includeFailed: boolean;
    api: { json: (path: string) => unknown; bytes: () => Uint8Array };
    treeOf: () => string;
  } => {
    const artifact = {
      id: 9,
      name: `proof-${tree}`,
      expired: false,
      digest: `sha256:${digest(zip)}`,
      created_at: "2026-12-27T21:55:00Z",
      workflow_run: { id: 7, head_sha: sha },
      ...over,
    };
    return {
      includeFailed: true,
      api: {
        json: (path: string) => (path.includes("/artifacts?") ? { artifacts: [artifact] } : ran),
        bytes: () => zip,
      },
      treeOf: () => tree,
    };
  };
  const { api, treeOf } = lookup();
  expect(proofs(sha, { api, treeOf })).toEqual([]);
  const found = proofs(sha, lookup());
  expect(found).toHaveLength(1);
  expect(found[0]).toMatchObject({ run: "7", sha, engines: {} });
  expect(proofs(sha, lookup({ ...good, conclusion: "success" }))[0]?.engines).toEqual({
    "engine-x": engineSum,
  });
  // A failed partial run proves nothing, even when its artifact carries successful jobs.
  expect(
    proofs(sha, lookup({ ...good, conclusion: "failure", display_title: "only pool" })),
  ).toEqual([]);
  // A green partial run may still prove the jobs it ran, but not an engine for publishing.
  const chosen = proofs(
    sha,
    lookup({ ...good, conclusion: "success", display_title: "only pool" }),
  );
  expect(chosen[0]?.partial).toBe(true);
  expect(chosen[0]?.engines).toEqual({});
  const failedProof = (needs: object, engines = {}) =>
    zipped({ "proof.json": JSON.stringify({ needs, engines }) });
  const plainPlan = { ...green, outputs: {} };
  for (const other of [
    [{ ...good, status: "in_progress" }, undefined, {}],
    [{ ...good, status: undefined }, undefined, {}],
    [{ ...good, conclusion: "cancelled" }, undefined, {}],
    [{ ...good, path: ".github/workflows/ci.yml" }, undefined, {}],
    [{ ...good, event: "pull_request" }, undefined, {}],
    [{ ...good, head_commit: { tree_id: "other" } }, undefined, {}],
    [{ ...good, head_repository: { id: 2 } }, undefined, {}],
    [{ ...good, head_repository: { id: null }, repository: { id: null } }, undefined, {}],
    [{ ...good, head_sha: "b".repeat(40) }, undefined, {}],
    [{ ...good, head_sha: "short" }, undefined, {}],
    [{ ...good, id: 8 }, undefined, {}],
    [{ ...good, created_at: "2026-12-27T22:00:00Z" }, undefined, {}],
    [{ ...good, display_title: undefined }, undefined, {}],
    [good, undefined, { digest: `sha256:${"0".repeat(64)}` }],
    [good, undefined, { expired: true }],
    [good, undefined, { expired: null }],
    [good, undefined, { name: "proof-other" }],
    [good, undefined, { id: 0 }],
    [good, undefined, { created_at: "2026-12-27T21:50:00Z" }],
    [good, undefined, { created_at: "not-a-time" }],
    [good, undefined, { workflow_run: { id: 7, head_sha: "b".repeat(40) } }],
    [good, zipped({ "proof.json": JSON.stringify(said), other: "x" }), {}],
    [good, zipped({}), {}],
    [good, zipped({ "proof.json": "null" }), {}],
    [good, failedProof({}, {}), {}],
    [good, failedProof({ plan: { ...green, outputs: [] } }, {}), {}],
    [good, failedProof({ plan: { ...green, outputs: { e2e: true } } }, {}), {}],
    [good, failedProof({ plan: { result: 1, outputs: {} } }, {}), {}],
    [good, failedProof({ plan: plainPlan, tests: { result: 1 } }, {}), {}],
    [good, failedProof({ plan: plainPlan, tests: { result: "success", outputs: [] } }, {}), {}],
    [good, failedProof({ plan: plainPlan }, { "engine-x": 7 }), {}],
    [good, failedProof({ plan: plainPlan }, { "engine-x": "sum" }), {}],
    [good, failedProof({ plan: plainPlan }, { "": "c".repeat(64) }), {}],
    [
      good,
      zipped({
        "proof.json": JSON.stringify({ needs: { plan: plainPlan }, engines: {}, extra: true }),
      }),
      {},
    ],
  ] as const) {
    expect(proofs(sha, lookup(other[0], other[1], other[2]))).toEqual([]);
  }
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

test("a run with chosen jobs, or a failed one, leaves no engine for one that publishes", () => {
  const engines = { "engine-x": "sum" };
  expect(enginesOf({ conclusion: "success", display_title: "blood" }, engines)).toBe(engines);
  expect(enginesOf({ conclusion: "failure", display_title: "blood" }, engines)).toEqual({});
  expect(enginesOf({ conclusion: "success", display_title: "only pool" }, engines)).toEqual({});
  expect(enginesOf({}, engines)).toEqual({});
});

test("the clock leaves a commit to the run of its push while that goes on", () => {
  const runs = (...all: string[]): boolean =>
    underWay({ workflow_runs: all.map((status) => ({ status })) });
  expect([runs(), runs("completed"), runs("completed", "queued")]).toEqual([false, false, true]);
});
