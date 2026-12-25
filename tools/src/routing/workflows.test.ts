// ci.yml runs the plan the way plan.ts promises: one job per lane, gated on
// the plan's own output, running the recipes `just check` runs locally.
// The web lane is the exception: two jobs. web-lane.test.ts checks that split.
import { expect, test } from "bun:test";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { repoPath } from "../lib/repo.ts";
import { capture } from "../lib/process.ts";
import { list, str, table, type Table } from "../lib/value.ts";
import {
  action,
  evaluate,
  job,
  jobs,
  needs,
  run,
  steps,
  uses,
  withInput,
  workflow,
  workflowText,
} from "../policy/workflows.ts";
import { classifyEvent } from "./detect.ts";
import { LANE_RECIPES, LANES, plan, planOutputs } from "./plan.ts";
import { STRICT_AGGREGATE_STEP } from "../release/pr-ready-proof.ts";
import { executed, runsRecipe } from "./workflow-recipes.fixture.ts";

const CI = workflow("ci.yml");

const FFI = ["ffi-xcframework.yml", "ffi-android.yml"];
const AFTER_LANES = ["ci", "content", "prune-build-cache"];

/** Recipe name to its body lines, from just's own parser. */
const RECIPES: Record<string, string[]> = Object.fromEntries(
  Object.entries(
    table(
      table(
        JSON.parse(capture(["just", "--dump", "--dump-format", "json"], { cwd: repoPath(".") })),
      )["recipes"],
    ),
  ).map(([name, recipe]) => [
    name,
    list(table(recipe)["body"]).map((line) => list(line).map(String).join("")),
  ]),
);

test("ci.yml routes every event through plan, with no path filter", () => {
  const on = table(CI["on"]);
  expect(Object.keys(on).toSorted()).toEqual([
    "merge_group",
    "pull_request",
    "push",
    "workflow_dispatch",
  ]);
  for (const trigger of Object.values(on)) {
    expect(Object.keys(table(trigger)).filter((key) => key.startsWith("paths"))).toEqual([]);
  }
  expect(list(table(on["pull_request"])["types"])).toContain("closed");
  const gate = str(job(CI, "plan")["if"]) ?? "";
  expect(gate).toContain("github.event.action != 'closed'");
  expect(gate).toContain("draft != true");
  const checkout = steps(job(CI, "plan")).find((s) => uses(s).startsWith("actions/checkout@"));
  expect(withInput(checkout ?? {}, "fetch-depth")).toBe(0);
});

test("plan declares every output the planner writes, and jobs read only those", () => {
  const c = classifyEvent("workflow_dispatch", undefined);
  const written = [
    ...Object.keys(planOutputs(plan(c, "pull_request"), c)),
    "validated",
    "receipt",
    "receipt_name",
    "release_qualify",
    "release_metadata",
  ];
  const declared = Object.keys(table(job(CI, "plan")["outputs"]));
  const read = [...workflowText("ci.yml").matchAll(/needs\.plan\.outputs\.(\w+)/g)].map(
    (m) => m[1],
  );
  expect(declared.filter((key) => !written.includes(key))).toEqual([]);
  expect(read.filter((key) => !declared.includes(key ?? ""))).toEqual([]);
});

/** The lint job once for each half that its matrix names. */
function lintHalves(lane: Table): Table[] {
  const rows = list(table(table(lane["strategy"])["matrix"])["include"]).map(table);
  const parts = rows.map((row) => str(row["part"])).filter((part) => part !== undefined);
  if (parts.length === 0) return [lane];
  return parts.map((part) => {
    const text = JSON.stringify(lane).replaceAll("${{ matrix.part }}", part);
    return table(JSON.parse(text) as unknown);
  });
}

test("each lane's jobs are gated on its plan output and together run its recipes", () => {
  for (const lane of LANES) {
    const gated = Object.entries(jobs(CI)).filter(([, lane_job]) =>
      (str(lane_job["if"]) ?? "").includes(`needs.plan.outputs.${lane} == 'true'`),
    );
    const owners = gated.filter(([id]) => !["test-build", "queue-apple"].includes(id));
    expect([lane, owners.length]).toEqual([lane, lane === "web" ? 2 : 1]);
    const commands = owners.flatMap(([, laneJob]) => {
      const called = uses(laneJob).replace("./.github/workflows/", "");
      const laneJobs = called === "" ? [laneJob] : Object.values(jobs(workflow(called)));
      return laneJobs.flatMap(lintHalves).flatMap((laneJob) => executed(laneJob));
    });
    for (const argv of LANE_RECIPES[lane]) {
      const [recipe] = argv;
      expect([lane, recipe, recipe in RECIPES]).toEqual([lane, recipe, true]);
      const body = RECIPES[recipe] ?? [];
      expect([lane, recipe, runsRecipe(argv, body, commands)]).toEqual([lane, recipe, true]);
    }
  }
});

test("inline Rune recipe parity requires every ordered command and its effective directory", () => {
  const body = RECIPES["rune-check"] ?? [];
  const check = steps(action("rune-host")).find((step) => step["name"] === "Check the Rune client");
  expect(check).toBeDefined();
  const script = run(check ?? {});
  const cwd = str(check?.["working-directory"]) ?? ".";
  const commands = script.trim().split("\n");
  expect(commands).toHaveLength(10);
  expect(commands[6]).toBe("cargo test --locked --all-features");
  expect(commands[7]).toBe("bash scripts/ui-test.sh");
  expect(commands).toContain(
    "RUSTDOCFLAGS='-D warnings' cargo doc --locked --lib --no-deps --all-features",
  );
  const split = ["Check the Rune client (lint half)", "Check the Rune client (test half)"].flatMap(
    (name) =>
      run(steps(action("rune-host")).find((step) => step["name"] === name) ?? {})
        .trim()
        .split("\n"),
  );
  expect(split).toEqual(commands);
  expect(cwd).toBe("clients/rune");
  const matches = (script: string, directory = cwd) =>
    runsRecipe(["rune-check"], body, [{ script, cwd: directory }]);
  const actual = executed(job(workflow("rune-build.yml"), "linux-x86_64"));
  expect(actual).toContainEqual({ script, cwd });
  expect(runsRecipe(["rune-check"], body, actual)).toBe(true);
  expect(matches(script)).toBe(true);
  expect(matches(script, "./clients/rune/")).toBe(true);
  expect(matches(`cd ./clients/rune/\n${script}`, ".")).toBe(true);
  expect(
    matches(`#!/usr/bin/env bash\nset -euo pipefail\n# check\ncd ${cwd}\n${script}`, "."),
  ).toBe(true);
  for (let index = 0; index < commands.length; index++) {
    expect(matches(commands.filter((_, i) => i !== index).join("\n"))).toBe(false);
  }
  expect(matches(commands.toReversed().join("\n"))).toBe(false);
  expect(matches(`${script}\necho extra`)).toBe(false);
  expect(matches(`${commands[0]}\n# the remaining checks are absent`)).toBe(false);
  for (const directory of [
    ".",
    "clients/phux-web",
    "$RUNE",
    "${{ inputs.directory }}",
    "../clients/rune",
  ]) {
    expect(matches(script, directory)).toBe(false);
  }
  for (const cd of [
    'cd "$RUNE"',
    "cd -P clients/rune",
    "cd clients/rune && true",
    "cd clients/rune/..",
  ]) {
    expect(matches(`${cd}\n${script}`, ".")).toBe(false);
  }
  expect(matches(`${script}\ncd ${cwd}`)).toBe(false);
  expect(matches(`set +e\n${script}`)).toBe(false);
  expect(matches(`#!/usr/bin/env fish\n${script}`)).toBe(false);
  expect(runsRecipe(["rune-check"], [...body, "echo extra"], [{ script, cwd }])).toBe(false);
  expect(runsRecipe(["rune-check"], ["cd $RUNE", script], [{ script, cwd }])).toBe(false);
});

test("recipe parity retains job defaults, step overrides and legacy invocation paths", () => {
  const scripts = executed({
    defaults: { run: { "working-directory": "clients/rune" } },
    steps: [{ run: "first" }, { run: "second", "working-directory": "." }],
  });
  expect(scripts).toEqual([
    { script: "first", cwd: "clients/rune" },
    { script: "second", cwd: "." },
  ]);
  expect(
    runsRecipe(["test", "unit"], ["different"], [{ script: "just test unit", cwd: "." }]),
  ).toBe(true);
  expect(runsRecipe(["check"], ["bash check.sh"], [{ script: "bash check.sh", cwd: "." }])).toBe(
    true,
  );
  expect(
    runsRecipe(["check", "arg"], ["bash check.sh"], [{ script: "bash check.sh", cwd: "." }]),
  ).toBe(false);
});

test("recipe parity never inherits job run defaults inside a composite action", () => {
  const body = RECIPES["rune-check"] ?? [];
  const check = steps(action("rune-host")).find((step) => step["name"] === "Check the Rune client");
  const script = run(check ?? {});
  const lane = {
    defaults: { run: { "working-directory": "clients/rune" } },
    steps: [{ uses: "./.github/actions/rune-host" }],
  };
  const composite = executed(lane, (name) => {
    expect(name).toBe("rune-host");
    return { runs: { steps: [{ run: script }] } };
  });
  expect(composite).toEqual([{ script, cwd: "." }]);
  expect(runsRecipe(["rune-check"], body, composite)).toBe(false);
  const direct = executed({ ...lane, steps: [{ run: script }] });
  expect(direct).toEqual([{ script, cwd: "clients/rune" }]);
  expect(runsRecipe(["rune-check"], body, direct)).toBe(true);
  const explicit = executed(lane, () => ({
    runs: { steps: [{ run: script, "working-directory": "clients/rune" }] },
  }));
  expect(explicit).toEqual([{ script, cwd: "clients/rune" }]);
  expect(runsRecipe(["rune-check"], body, explicit)).toBe(true);
});

test("the strict ci aggregate needs every lane and rejects missing plan evidence", () => {
  const aggregate = job(CI, "ci");
  const lanes = Object.keys(jobs(CI)).filter((id) => !AFTER_LANES.includes(id));
  expect(needs(aggregate).toSorted()).toEqual(lanes.toSorted());
  const script = run(
    steps(aggregate).find((step) => run(step).includes("tools/main.ts ci-aggregate")) ?? {},
  );
  expect(script).toBe("bun tools/main.ts ci-aggregate");
  const baseline: Record<string, { result: string; outputs?: Record<string, string> }> =
    Object.fromEntries(lanes.map((id) => [id, { result: "skipped" }]));
  const flags = [...LANES, "rune_qualify", "release_qualify"];
  baseline["plan"] = {
    result: "success",
    outputs: Object.fromEntries(flags.map((flag) => [flag, "false"])),
  };
  expect(steps(aggregate).find((step) => run(step) === script)?.["name"]).toBe(
    STRICT_AGGREGATE_STEP,
  );
  for (const [id, result, code, draft] of [
    ["lint", "skipped", 0],
    ["lint", "success", 0],
    ["integrations", "failure", 1],
    ["tests", "cancelled", 1],
    ["guards", "failure", 1],
    ["plan", "skipped", 1],
    ["plan", "skipped", 0, "true"],
    ["plan", "failure", 1],
  ] as [string, string, number, string?][]) {
    const results = JSON.stringify({
      ...baseline,
      [id]: { ...baseline[id], result },
      ...(draft ? { plan: { result: "skipped" } } : {}),
    });
    const exit = Bun.spawnSync(["bash", "-euo", "pipefail", "-c", script], {
      cwd: repoPath("."),
      env: { ...process.env, RESULTS: results, EVENT_NAME: "pull_request", DRAFT: draft ?? "" },
      stdout: "ignore",
    }).exitCode;
    expect([id, result, draft, exit]).toEqual([id, result, draft, code]);
  }
});

test("every draft skips qualification and reports only a draft notice, including release heads", () => {
  expect(list(table(table(CI["on"])["pull_request"])["types"])).toContain("converted_to_draft");
  for (const head of ["topic", "release-please--branches--main", "rune-release/next"]) {
    for (const draft of [false, true]) {
      const context = {
        github: { head_ref: head, event: { action: "synchronize", pull_request: { draft } } },
      };
      expect([head, draft, evaluate(job(CI, "plan")["if"], context)]).toEqual([
        head,
        draft,
        !draft,
      ]);
      expect(evaluate(job(CI, "ci")["name"], context)).toBe(draft ? "ci (draft)" : "ci");
    }
  }
});

test("every selected lane, archive build and web half must succeed, not skip", () => {
  const script = run(
    steps(job(CI, "ci")).find((step) => run(step).includes("tools/main.ts ci-aggregate")) ?? {},
  );
  const flags = [...LANES, "rune_qualify", "release_qualify"];
  const selected: Record<string, string[]> = {
    guards: ["guards"],
    lint: ["lint"],
    tests: ["test-build", "tests"],
    e2e: ["test-build", "e2e"],
    ffi: ["ffi"],
    integrations: ["integrations"],
    web: ["web-vt", "web-client"],
    native: ["native"],
    icount: ["icount"],
    rune: ["rune"],
  };
  const laneIds = needs(job(CI, "ci")).filter((id) => id !== "plan");
  for (const [flag, requiredJobs] of Object.entries(selected)) {
    const outputs = Object.fromEntries(flags.map((key) => [key, String(key === flag)]));
    const baseline = {
      ...Object.fromEntries(
        laneIds.map((id) => [id, { result: requiredJobs.includes(id) ? "success" : "skipped" }]),
      ),
      plan: { result: "success", outputs },
    };
    const execute = (results: unknown) =>
      Bun.spawnSync(["bash", "-c", script], {
        cwd: repoPath("."),
        env: { ...process.env, EVENT_NAME: "pull_request", RESULTS: JSON.stringify(results) },
        stdout: "ignore",
        stderr: "ignore",
      }).exitCode;
    expect([flag, execute(baseline)]).toEqual([flag, 0]);
    for (const id of requiredJobs) {
      for (const result of ["skipped", "failure", "cancelled", "missing"]) {
        expect([flag, id, result, execute({ ...baseline, [id]: { result } })]).toEqual([
          flag,
          id,
          result,
          1,
        ]);
      }
    }
    expect(execute({ ...baseline, plan: { result: "success", outputs: {} } })).toBe(1);
  }
}, 15_000);

test("pull requests and merge groups write receipts; content publishes after a green push", () => {
  const ciSteps = steps(job(CI, "ci"));
  const gateAt = ciSteps.findIndex((step) => run(step).includes("tools/main.ts ci-aggregate"));
  expect(gateAt).toBeGreaterThan(0);
  expect(ciSteps.slice(0, gateAt).some((step) => uses(step).startsWith("actions/checkout@"))).toBe(
    true,
  );
  for (const step of ciSteps.slice(gateAt + 1)) {
    expect(str(step["if"])).toBe(
      "needs.plan.result == 'success' && (github.event_name == 'pull_request' || github.event_name == 'merge_group')",
    );
  }
  const content = job(CI, "content");
  expect(needs(content)).toContain("ci");
  expect(str(content["if"])).toContain("needs.ci.result == 'success'");
  expect(str(content["if"])).toContain("github.event_name == 'push'");
});

test("strict plan checks retain mandatory native, queue Apple and release packaging", () => {
  const flags = [...LANES, "rune_qualify", "release_qualify"];
  for (const event of ["push", "merge_group", "pull_request"]) {
    const release = event === "pull_request";
    const outputs = Object.fromEntries(flags.map((key) => [key, "false"]));
    if (release)
      Object.assign(outputs, { release_qualify: "true", rune: "true", rune_qualify: "true" });
    const baseline = {
      ...Object.fromEntries(needs(job(CI, "ci")).map((id) => [id, { result: "success" }])),
      plan: { result: "success", outputs },
    };
    const execute = (results: unknown) =>
      Bun.spawnSync(["bun", "tools/main.ts", "ci-aggregate"], {
        cwd: repoPath("."),
        env: { ...process.env, EVENT_NAME: event, RESULTS: JSON.stringify(results) },
        stdout: "ignore",
        stderr: "ignore",
      }).exitCode;
    expect([event, execute(baseline)]).toEqual([event, 0]);
    const mandatory = ["native", "icount"];
    if (event === "merge_group") mandatory.push("queue-apple");
    if (release) mandatory.push("rune");
    for (const id of mandatory) {
      expect([event, id, execute({ ...baseline, [id]: { result: "skipped" } })]).toEqual([
        event,
        id,
        1,
      ]);
    }
    if (release) {
      expect(
        execute({
          ...baseline,
          plan: { result: "success", outputs: { ...outputs, rune_qualify: "false" } },
        }),
      ).toBe(1);
    }
  }
});

test("a draft can only report a no-work notice and never writes a receipt", () => {
  const dir = mkdtempSync(join(tmpdir(), "draft-aggregate-"));
  try {
    const execute = (results: unknown) =>
      Bun.spawnSync(["bun", "tools/main.ts", "ci-aggregate"], {
        cwd: repoPath("."),
        env: {
          ...process.env,
          DRAFT: "true",
          EVENT_NAME: "pull_request",
          RESULTS: JSON.stringify(results),
          RECEIPT: "not-proof",
          RUNNER_TEMP: dir,
        },
        stdout: "ignore",
        stderr: "ignore",
      }).exitCode;
    expect(execute({ plan: { result: "skipped" }, native: { result: "skipped" } })).toBe(0);
    expect(execute({ plan: { result: "success" } })).toBe(1);
    expect(execute({ plan: { result: "skipped" }, native: { result: "success" } })).toBe(1);
    expect(existsSync(join(dir, "receipt/receipt.json"))).toBe(false);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("both FFI workflows build only on dispatch and tell mobile only about releases", () => {
  // phux-mobile pins a release (release.yml dispatches both with the tag) or,
  // for an override, one commit it dispatches both for. A main push building
  // them cost 45 macOS minutes a time for archives mobile mostly never pinned.
  for (const name of FFI) {
    const document = workflow(name);
    expect(Object.keys(table(document["on"]))).toEqual(["workflow_dispatch"]);
    expect(Object.keys(jobs(document))).not.toContain("changes");
    expect(str(job(document, "notify-mobile")["if"])).toContain("inputs.tag != ''");
  }
  expect(workflowText("release.yml")).toContain(
    "for workflow in ffi-xcframework.yml ffi-android.yml",
  );
});

test("the merge queue gets both required checks", () => {
  // A queue that never sees `ci` and `commitlint` on its commit waits forever.
  for (const name of ["ci.yml", "commitlint.yml"]) {
    const trigger = table(table(workflow(name)["on"])["merge_group"]);
    expect([name, trigger["types"]]).toEqual([name, ["checks_requested"]]);
  }
  const lint = workflowText("commitlint.yml");
  expect(lint).toContain("github.event.merge_group.base_sha");
  expect(lint).toContain("github.event.merge_group.head_sha");
});

test("ci runs Rune's Linux hosts, and rune-macos owns the Apple legs", () => {
  const rune = job(CI, "rune");
  expect(withInput(rune, "hosts")).toBe("linux");
  expect(withInput(rune, "ios")).toBe(false);
  expect(workflowText("ci.yml")).not.toContain("rune_ios");
  const mac = workflow("rune-macos.yml");
  const build = job(mac, "build");
  expect(withInput(build, "hosts")).toBe(
    "${{ github.event_name == 'schedule' && 'motion' || 'macos' }}",
  );
  expect(withInput(build, "ios")).toBe(
    "${{ github.event_name != 'schedule' && needs.plan.outputs.ios == 'true' }}",
  );
  expect(str(build["if"])).toContain("github.event_name != 'pull_request' || inputs.qualify");
  expect(str(job(mac, "rune-macos")["name"])).toBe("rune-macos");
  expect(steps(job(mac, "plan")).map(run).join("\n")).toContain("rune-macos-plan");
  expect(uses(job(CI, "queue-apple"))).toBe("./.github/workflows/rune-macos.yml");
  expect(table(mac["on"])["workflow_call"]).toBeDefined();
  const reusable = workflow("rune-build.yml");
  const input = table(table(table(table(reusable["on"])["workflow_call"])["inputs"])["ios"]);
  // rune-client.yml calls it for a tag without inputs: the release keeps iOS.
  expect(input).toMatchObject({ type: "boolean", default: true });
  // All required Apple iOS legs share the same selection, and none is advisory.
  for (const id of ["ios-native", "ios-qualify", "ios-device"] as const) {
    expect(str(job(reusable, id)["if"])).toContain(
      "inputs.ios && (inputs.hosts == 'all' || inputs.hosts == 'macos')",
    );
    expect([id, job(reusable, id)["continue-on-error"]]).toEqual([id, undefined]);
  }
  expect(str(job(reusable, "ios-device")["name"])).toBe("ios-device");
  expect(table(mac["concurrency"])["cancel-in-progress"]).toBe(
    table(CI["concurrency"])["cancel-in-progress"],
  );
  const group = str(table(mac["concurrency"])["group"]) ?? "";
  expect(group).toContain("github.event_name == 'push' && github.sha");
  expect(group.endsWith(" || github.ref }}")).toBe(true);
  expect(group).not.toContain("merge_group");
});

test("post-merge workflows follow ci on main pushes only", () => {
  // A merge group's run is on gh-readonly-queue/main/*, never `main`.
  for (const name of ["release.yml", "rune-auto-release.yml"]) {
    const trigger = table(table(workflow(name)["on"])["workflow_run"]);
    expect(trigger["workflows"]).toEqual(["ci", "rune-macos"]);
    expect(trigger["branches"]).toEqual(["main"]);
    expect(workflowText(name)).toContain("github.event.workflow_run.event == 'push'");
  }
});
