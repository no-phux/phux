// The pull-request exception for native setup and rust icount, and the
// scripts that job actually runs. workflows.test.ts keeps the shared
// success-or-skip cases; this file is the event split.
import { expect, test } from "bun:test";
import { repoPath } from "../lib/repo.ts";
import { job, jobs, run, steps, workflow } from "../policy/workflows.ts";
import { LANES, NATIVE_SETUP_PATHS, plan, planOutputs, reused } from "./plan.ts";
import { classifyDetection } from "./detect.ts";

const CI = workflow("ci.yml");
const AFTER = ["ci", "content", "prune-build-cache"];
const script = run(
  steps(job(CI, "ci")).find((step) => run(step).includes("tools/main.ts ci-aggregate")) ?? {},
);
const lanes = Object.keys(jobs(CI)).filter((id) => !AFTER.includes(id));
const baseline = {
  ...Object.fromEntries(lanes.map((id) => [id, { result: "skipped" }])),
  plan: {
    result: "success",
    outputs: Object.fromEntries(
      [...LANES, "rune_qualify", "rune_release", "release_qualify"].map((key) => [key, "false"]),
    ),
  },
};
const aggregate = (results: unknown, event: string, draft = ""): number =>
  Bun.spawnSync(["bash", "-euo", "pipefail", "-c", script], {
    cwd: repoPath("."),
    env: { ...process.env, RESULTS: JSON.stringify(results), EVENT_NAME: event, DRAFT: draft },
    stdout: "ignore",
  }).exitCode ?? -1;

test("a deliberate native or icount skip passes on a pull request and fails on main", () => {
  const required = {
    ...baseline,
    native: { result: "success" },
    icount: { result: "success" },
  };
  expect(aggregate(baseline, "pull_request")).toBe(0);
  expect(aggregate(baseline, "workflow_dispatch")).toBe(0);
  expect(aggregate(baseline, "push")).toBe(1);
  expect(aggregate({ ...baseline, native: { result: "success" } }, "push")).toBe(1);
  expect(aggregate({ ...baseline, icount: { result: "success" } }, "push")).toBe(1);
  expect(aggregate({ ...baseline, native: { result: "failure" } }, "pull_request")).toBe(1);
  expect(aggregate({ ...baseline, icount: { result: "cancelled" } }, "pull_request")).toBe(1);
  expect(aggregate(required, "push")).toBe(0);
  expect(aggregate({ ...required, lint: { result: "failure" } }, "push")).toBe(1);
});

test("a push rejects either mandatory lane's non-success", () => {
  for (const id of ["native", "icount"]) {
    for (const result of ["failure", "cancelled", "skipped"]) {
      const results = {
        ...baseline,
        native: { result: "success" },
        icount: { result: "success" },
        "web-vt": { result: "success" },
        "web-client": { result: "success" },
        [id]: { result },
      };
      expect([id, result, aggregate(results, "push")]).toEqual([id, result, 1]);
    }
  }
});

test("push receipt reuse keeps all mandatory native proofs", () => {
  const c = classifyDetection({ kind: "release-metadata" });
  const p = reused(plan(c, "push", { scope: { kind: "none" } }));
  const output = planOutputs(p, c);
  expect(output).toMatchObject({ native: true, icount: true, web: false, rune: false });
  const results = {
    ...baseline,
    native: { result: output["native"] ? "success" : "skipped" },
    icount: { result: output["icount"] ? "success" : "skipped" },
  };
  expect(aggregate(results, "push")).toBe(0);
  for (const lane of ["native", "icount"]) {
    expect(aggregate({ ...results, [lane]: { result: "skipped" } }, "push")).toBe(1);
  }
});

test.each(["pull_request", "push"])(
  "%s checks both browser jobs even when native and icount pass",
  (event) => {
    for (const id of ["web-vt", "web-client"]) {
      for (const result of ["success", "failure", "cancelled", "skipped"]) {
        const results = {
          ...baseline,
          plan: { result: "success", outputs: { ...baseline.plan.outputs, web: "true" } },
          native: { result: "success" },
          icount: { result: "success" },
          "web-vt": { result: "success" },
          "web-client": { result: "success" },
          [id]: { result },
        };
        const expected = result === "success" ? 0 : 1;
        expect([id, result, aggregate(results, event)]).toEqual([id, result, expected]);
      }
    }
  },
);

test("a skipped plan passes only as a draft, which never reports the required ci", () => {
  // GitHub counts a skipped required check as passing, so the job always runs
  // and a draft reports under another name.
  expect(String(job(CI, "ci")["if"])).not.toContain("draft");
  expect(String(job(CI, "ci")["name"])).toContain("'ci (draft)' || 'ci'");
  const draft = { ...baseline, plan: { result: "skipped" } };
  expect(aggregate(draft, "pull_request")).toBe(1);
  expect(aggregate(draft, "pull_request", "false")).toBe(1);
  expect(aggregate(draft, "pull_request", "true")).toBe(0);
});

test("native setup's path list covers every tools command and test that job runs", () => {
  const commands = steps(job(CI, "native")).map(run).join("\n");
  const invoked = [...commands.matchAll(/bun (?:tools\/main\.ts [a-z-]+|test \S+)/g)].map(
    (match) => match[0],
  );
  expect(invoked).toEqual([
    "bun test ./src/dev/setup.test.ts",
    "bun tools/main.ts setup-rust",
    "bun tools/main.ts install-zig",
    "bun tools/main.ts native-smoke",
  ]);
  const inputs: readonly string[] = NATIVE_SETUP_PATHS;
  for (const path of ["tools/main.ts", "tools/src/dev/**", "tools/src/lib/**"]) {
    expect(inputs).toContain(path);
  }
});
