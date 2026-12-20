// macOS runner budget and the cancel-in-progress guards for release runs.
// Split from workflows.test.ts so that file stays under the token ratchet.
import { expect, test } from "bun:test";
import { runInNewContext } from "node:vm";
import { list, str, strings, table, type Table } from "../lib/value.ts";
import { job, jobs, uses, workflow, workflowNames } from "../policy/workflows.ts";
import { runnerAxes, runnerLabels } from "./runner-labels.ts";

// One line per way a macos-* or xcode-* leg enters the five-slot pool.
// workflow_call does not start a run, so reusable workflows count through each caller.
const MACOS_BUDGET = [
  "cache-warm.yml rune → rune-build.yml macos (macos-arm64) on macos-26 | schedule 10 0 * * * 17 6 * * *, workflow_dispatch",
  "cache-warm.yml rune → rune-build.yml macos-motion (macos-motion-budget) on macos-26 | schedule 10 0 * * * 17 6 * * *, workflow_dispatch",
  "cache-warm.yml rune → rune-build.yml ios-native (ios-native-simulator) on macos-26 | schedule 10 0 * * * 17 6 * * *, workflow_dispatch",
  "cache-warm.yml rune → rune-build.yml ios-qualify quic on macos-26 | schedule 10 0 * * * 17 6 * * *, workflow_dispatch",
  "cache-warm.yml rune → rune-build.yml ios-qualify wss on macos-26 | schedule 10 0 * * * 17 6 * * *, workflow_dispatch",
  "cache-warm.yml rune → rune-build.yml ios-qualify opencode-quic on macos-26 | schedule 10 0 * * * 17 6 * * *, workflow_dispatch",
  "cache-warm.yml rune → rune-build.yml ios-qualify opencode-wss on macos-26 | schedule 10 0 * * * 17 6 * * *, workflow_dispatch",
  "cache-warm.yml rune → rune-build.yml ios-device on macos-26 | schedule 10 0 * * * 17 6 * * *, workflow_dispatch",
  "ci.yml queue-apple → rune-build.yml macos (macos-arm64) on macos-26 | merge_group, pull_request",
  "ci.yml queue-apple → rune-build.yml macos-motion (macos-motion-budget) on macos-26 | merge_group, pull_request",
  "ci.yml queue-apple → rune-build.yml ios-native (ios-native-simulator) on macos-26 | merge_group, pull_request",
  "ci.yml queue-apple → rune-build.yml ios-qualify quic on macos-26 | merge_group, pull_request",
  "ci.yml queue-apple → rune-build.yml ios-qualify wss on macos-26 | merge_group, pull_request",
  "ci.yml queue-apple → rune-build.yml ios-qualify opencode-quic on macos-26 | merge_group, pull_request",
  "ci.yml queue-apple → rune-build.yml ios-qualify opencode-wss on macos-26 | merge_group, pull_request",
  "ci.yml queue-apple → rune-build.yml ios-device on macos-26 | merge_group, pull_request",
  "ffi-xcframework.yml build on xcode-27 | workflow_dispatch",
  "install-smoke.yml install on macos-26 | pull_request, schedule 29 4 * * *, workflow_dispatch",
  "next.yml cli → build-cli.yml build aarch64-apple-darwin on xcode-27 | schedule 17 */4 * * *, workflow_dispatch",
  "release.yml cli-build → build-cli.yml build aarch64-apple-darwin on xcode-27 | schedule 5 15 * * *, workflow_dispatch, workflow_run ci rune-macos",
  "rune-client.yml build → rune-build.yml macos (macos-arm64) on macos-26 | push tags rune-v*",
  "rune-client.yml build → rune-build.yml macos-motion (macos-motion-budget) on macos-26 | push tags rune-v*",
  "rune-macos.yml build → rune-build.yml macos (macos-arm64) on macos-26 | push branches main, schedule 47 11 * * *, workflow_dispatch",
  "rune-macos.yml build → rune-build.yml macos-motion (macos-motion-budget) on macos-26 | push branches main, schedule 47 11 * * *, workflow_dispatch",
  "rune-macos.yml build → rune-build.yml ios-native (ios-native-simulator) on macos-26 | push branches main, schedule 47 11 * * *, workflow_dispatch",
  "rune-macos.yml build → rune-build.yml ios-qualify quic on macos-26 | push branches main, schedule 47 11 * * *, workflow_dispatch",
  "rune-macos.yml build → rune-build.yml ios-qualify wss on macos-26 | push branches main, schedule 47 11 * * *, workflow_dispatch",
  "rune-macos.yml build → rune-build.yml ios-qualify opencode-quic on macos-26 | push branches main, schedule 47 11 * * *, workflow_dispatch",
  "rune-macos.yml build → rune-build.yml ios-qualify opencode-wss on macos-26 | push branches main, schedule 47 11 * * *, workflow_dispatch",
  "rune-macos.yml build → rune-build.yml ios-device on macos-26 | push branches main, schedule 47 11 * * *, workflow_dispatch",
];

test("macOS jobs stay on the budget", () => {
  // The five-slot macos-26/xcode-27 pool saturated on 13 Nov 2026.
  const found = macJobs().map(budgetLine).toSorted();
  const extra = found.filter((line) => !MACOS_BUDGET.includes(line));
  expect(extra.map((line) => `add a budget entry for ${line}`)).toEqual([]);
  expect(found).toEqual([...MACOS_BUDGET].toSorted());
});

test("the budget counts each Apple matrix row regardless of how the runner is selected", () => {
  const include = [
    { lane: "first", os: "macos-26" },
    { lane: "second", os: "ubuntu-24.04" },
  ];
  const legs = (runner: string) =>
    appleLegs("test", { "runs-on": runner, strategy: { matrix: { include } } });
  expect(legs("macos-26").map((leg) => leg.leg)).toEqual(["first", "second"]);
  expect(legs("${{ matrix.os }}").map((leg) => leg.leg)).toEqual(["first"]);
  expect(legs("${{ matrix['os'] }}").map((leg) => leg.leg)).toEqual(["first"]);
  expect(legs("ubuntu-24.04")).toEqual([]);
});

test("grouped runners count matrix legs by label, ignoring the group name", () => {
  const matrix = { os: ["macos-26", "ubuntu-24.04"] };
  const legs = (labels: string) =>
    appleLegs("build", {
      "runs-on": { group: "macos-builders", labels },
      strategy: { matrix },
    }).map((leg) => leg.runsOn);
  expect(legs("xcode-27")).toEqual(["xcode-27", "xcode-27"]);
  expect(legs("${{ matrix.os }}")).toEqual(["macos-26"]);
  expect(legs("${{matrix[ 'os' ]}}")).toEqual(["macos-26"]);
  expect(legs("ubuntu-24.04")).toEqual([]);
});

test("the budget follows the runner axis even when os describes the target", () => {
  const include = [
    { os: "ubuntu-24.04", runner: "macos-26" },
    { os: "macos-26", runner: "ubuntu-24.04" },
    { os: "linux", runner: "xcode-27" },
  ];
  const lane = { "runs-on": "${{matrix.runner}}", strategy: { matrix: { include } } };
  expect(appleLegs("build", lane).map((leg) => leg.runsOn)).toEqual(["macos-26", "xcode-27"]);
});

test("the budget counts shards on fixed and matrix-selected Apple runners", () => {
  const legs = (runner: string, matrix: Table) =>
    appleLegs("test", { "runs-on": runner, strategy: { matrix } }).map((leg) => leg.runsOn);
  const shard = [1, 2, 3];
  expect(legs("macos-26", { shard })).toEqual(["macos-26", "macos-26", "macos-26"]);
  expect(legs("ubuntu-24.04", { shard })).toEqual([]);
  expect(() => legs("macos-26", { shard, include: [{ shard: 4 }] })).toThrow("mixed include");
  expect(
    legs("${{ matrix.os }}", {
      os: ["ubuntu-24.04", "xcode-27"],
      shard,
      exclude: [{ os: "xcode-27", shard: 2 }],
    }),
  ).toEqual(["xcode-27", "xcode-27"]);
});

test("dynamic matrices cannot silently reduce the Apple budget", () => {
  const expression = "${{ fromJSON(needs.plan.outputs.shards) }}";
  for (const matrix of [
    expression,
    { include: expression },
    { shard: [1, 2], exclude: expression },
  ]) {
    const legs = (runner: string) =>
      appleLegs("build", { "runs-on": runner, strategy: { matrix } });
    expect(() => legs("macos-26")).toThrow("dynamic matrix");
    expect(() => legs("${{ matrix.os }}")).toThrow("dynamic matrix");
    expect(legs("ubuntu-24.04")).toEqual([]);
  }
});

test("selecting iOS adds six required Apple legs including four qualification shards", () => {
  const build = workflow("rune-build.yml");
  // Every Apple runner the five-slot pool sees for a macOS iOS call.
  const selected = (ios: boolean): string[] =>
    Object.entries(jobs(build))
      .flatMap(([id, lane]) => {
        const legs = appleLegs(id, lane);
        if (legs.length === 0) return [];
        const gate = str(lane["if"]);
        const inputs = { ios, hosts: "macos", qualify: true };
        if (gate !== undefined && runInNewContext(gate, { inputs }) !== true) return [];
        return legs.map((leg) => leg.leg ?? id);
      })
      .toSorted();
  expect(selected(false)).toEqual(["macos", "macos-motion"]);
  // ios-native builds the simulator bundle; ios-qualify shards its four journeys;
  // ios-device builds the unsigned device sibling.
  expect(selected(true)).toEqual([
    "ios-device",
    "ios-native",
    "macos",
    "macos-motion",
    "opencode-quic",
    "opencode-wss",
    "quic",
    "wss",
  ]);
  for (const id of ["ios-native", "ios-qualify", "ios-device"]) {
    const lane = job(build, id);
    expect([id, lane["continue-on-error"]]).toEqual([id, undefined]);
    expect([id, str(lane["runs-on"])]).toEqual([id, "macos-26"]);
    expect([id, str(lane["if"])]).toEqual([
      id,
      "inputs.ios && (inputs.hosts == 'all' || inputs.hosts == 'macos')",
    ]);
  }
});

test("tag, release, and workflow_run runs are not cancelled", () => {
  // Cancelling one drops that commit's publish. true, or any expression, fails.
  const held = workflowNames().filter(releaseRun);
  for (const name of [
    "agent-integration-release.yml",
    "ffi-android.yml",
    "ffi-xcframework.yml",
    "lts.yml",
    "next.yml",
    "phux-auto-release.yml",
    "release.yml",
    "rune-auto-release.yml",
    "rune-client.yml",
  ]) {
    expect(held).toContain(name);
  }
  for (const name of held) {
    const value = table(workflow(name)["concurrency"])["cancel-in-progress"];
    const problem = cancelIsOff(value)
      ? ""
      : `${name} cancel-in-progress is ${shown(value)}; a true or expression value fails`;
    expect(problem).toBe("");
  }
  expect(cancelIsOff(false)).toBe(true);
  expect(cancelIsOff(undefined)).toBe(true);
  expect(cancelIsOff(true)).toBe(false);
  expect(cancelIsOff("${{ false }}")).toBe(false);
  expect(cancelIsOff("${{ github.event_name != 'push' }}")).toBe(false);
});

test("pull request ci stays latest-wins", () => {
  // Literal true, and `${{ github.event_name != 'push' }}`: a pull_request is not a push.
  const value = table(workflow("ci.yml")["concurrency"])["cancel-in-progress"];
  expect(events(workflow("ci.yml"))["pull_request"]).not.toBeUndefined();
  expect(cancelsOnPullRequest(value)).toBe(true);
  expect(cancelsOnPullRequest(true)).toBe(true);
  expect(cancelsOnPullRequest(false)).toBe(false);
  expect(cancelsOnPullRequest("${{ github.event_name != 'push' }}")).toBe(true);
  expect(cancelsOnPullRequest("${{github.event_name!='push'}}")).toBe(true);
  expect(cancelsOnPullRequest('${{ github.event_name != "push" }}')).toBe(true);
  expect(cancelsOnPullRequest("${{ github.event_name == 'pull_request' }}")).toBe(true);
  expect(cancelsOnPullRequest("${{ github.event_name == 'push' }}")).toBe(false);
  expect(cancelsOnPullRequest("${{ github.event_name != 'pull_request' }}")).toBe(false);
});

const APPLE_RUNNER = /^(?:macos|xcode)-/;

type AppleLeg = { job: string; leg?: string; name?: string; runsOn: string };

type MacBudget = {
  workflow: string;
  job: string;
  calls?: string;
  calledJob?: string;
  leg?: string;
  name?: string;
  runsOn: string;
  triggers: string[];
};

function macJobs(): MacBudget[] {
  const scheduled: MacBudget[] = [];
  for (const file of workflowNames()) {
    if (callOnly(file)) continue;
    const triggers = triggerLabels(file);
    for (const [id, lane] of Object.entries(jobs(workflow(file)))) {
      const called = calledWorkflow(uses(lane));
      if (called !== undefined) {
        for (const leg of directApple(called, new Set(), calledHosts(lane), calledIos(lane))) {
          scheduled.push(budgetEntry(file, id, leg, poolTriggers(lane, triggers)));
        }
        continue;
      }
      for (const leg of appleLegs(id, lane)) {
        scheduled.push(budgetEntry(file, id, { ...leg, definedIn: file }, triggers));
      }
    }
  }
  const covered = new Set(scheduled.map(legKey));
  for (const file of workflowNames()) {
    for (const [id, lane] of Object.entries(jobs(workflow(file)))) {
      if (calledWorkflow(uses(lane)) !== undefined) continue;
      for (const leg of appleLegs(id, lane)) {
        const key = `${file} ${leg.job} ${leg.leg ?? ""} ${leg.runsOn}`;
        if (covered.has(key)) continue;
        scheduled.push(budgetEntry(file, id, { ...leg, definedIn: file }, triggerLabels(file)));
      }
    }
  }
  return scheduled;
}

function budgetEntry(
  file: string,
  callerJob: string,
  leg: AppleLeg & { definedIn: string },
  triggers: string[],
): MacBudget {
  const entry: MacBudget = { workflow: file, job: callerJob, runsOn: leg.runsOn, triggers };
  if (leg.definedIn !== file) {
    entry.calls = leg.definedIn;
    entry.calledJob = leg.job;
  }
  if (leg.leg !== undefined) entry.leg = leg.leg;
  if (leg.name !== undefined) entry.name = leg.name;
  return entry;
}

function budgetLine(entry: MacBudget): string {
  const where =
    entry.calls !== undefined
      ? `${entry.workflow} ${entry.job} → ${entry.calls} ${entry.calledJob ?? ""}`
      : `${entry.workflow} ${entry.job}`;
  const leg = entry.leg !== undefined ? ` ${entry.leg}` : "";
  const name = entry.name !== undefined ? ` (${entry.name})` : "";
  return `${where}${leg}${name} on ${entry.runsOn} | ${entry.triggers.join(", ")}`;
}

function legKey(entry: MacBudget): string {
  const file = entry.calls ?? entry.workflow;
  const id = entry.calledJob ?? entry.job;
  return `${file} ${id} ${entry.leg ?? ""} ${entry.runsOn}`;
}

function calledHosts(lane: Table): "all" | "linux" | "macos" {
  const value = str(table(lane["with"])["hosts"]);
  if (value === "linux" || value === "macos") return value;
  return "all";
}

function calledIos(lane: Table): boolean {
  return table(lane["with"])["ios"] !== false;
}

/** A caller that refuses pull_request does not put that event in the pool. */
function poolTriggers(lane: Table, triggers: string[]): string[] {
  const gate = str(lane["if"]) ?? "";
  if (gate.includes("needs.plan.outputs.release_qualify")) {
    return triggers.filter((label) => label === "merge_group" || label === "pull_request");
  }
  if (gate === "github.event_name == 'merge_group'") {
    return triggers.filter((label) => label === "merge_group");
  }
  if (gate.includes("github.event_name != 'pull_request'")) {
    return triggers.filter((label) => label !== "pull_request");
  }
  return triggers;
}

function directApple(
  file: string,
  seen: Set<string>,
  hosts: "all" | "linux" | "macos" = "all",
  ios = true,
): Array<AppleLeg & { definedIn: string }> {
  // linux calls of rune-build.yml do not take an Apple runner.
  if (hosts === "linux" || seen.has(file)) return [];
  seen.add(file);
  const legs: Array<AppleLeg & { definedIn: string }> = [];
  for (const [id, lane] of Object.entries(jobs(workflow(file)))) {
    if (!ios && (str(lane["if"]) ?? "").includes("inputs.ios")) continue;
    const called = calledWorkflow(uses(lane));
    if (called !== undefined) {
      legs.push(...directApple(called, seen, calledHosts(lane), ios && calledIos(lane)));
      continue;
    }
    for (const leg of appleLegs(id, lane)) legs.push({ ...leg, definedIn: file });
  }
  return legs;
}

// Actions schedules the product of the axes, minus partial row exclusions.
// Include-only matrices instead schedule one job per explicit row.
function budgetRows(matrix: unknown): Table[] {
  const { include, exclude, ...axes } = table(matrix);
  if ([matrix, include, exclude].some((value) => typeof value === "string"))
    throw new Error("Review Apple budget for dynamic matrix");
  if (include !== undefined) {
    if (Object.keys(axes).length > 0)
      throw new Error("Review Apple budget for mixed include and axes");
    return list(include).map(table);
  }
  let rows: Table[] = [{}];
  for (const [key, values] of Object.entries(axes)) {
    if (!Array.isArray(values)) throw new Error(`Unknown Apple matrix axis: ${key}`);
    rows = rows.flatMap((row) => values.map((value: unknown) => ({ ...row, [key]: value })));
  }
  const exclusions = list(exclude).map((item) => Object.entries(table(item)));
  return rows.filter((row) => !exclusions.some((pairs) => pairs.every(([k, v]) => row[k] === v)));
}

function appleLegs(jobId: string, lane: Table): AppleLeg[] {
  const labels = runnerLabels(lane["runs-on"]);
  const matrix = table(lane["strategy"])["matrix"];
  const axes = runnerAxes(labels);
  const fixed = labels.find(isAppleRunner);
  if (fixed === undefined && axes.length === 0) return [];
  return budgetRows(matrix).flatMap((row) => {
    const runner = fixed ?? axes.flatMap((key) => runnerLabels(row[key])).find(isAppleRunner);
    if (runner === undefined) return [];
    const leg = str(row["name"]) ?? str(row["target"]) ?? str(row["lane"]);
    return [namedLeg(jobId, lane, runner, leg)];
  });
}

function namedLeg(jobId: string, lane: Table, runsOn: string, leg?: string): AppleLeg {
  const entry: AppleLeg = { job: jobId, runsOn };
  if (leg !== undefined && leg !== jobId) entry.leg = leg;
  const name = str(lane["name"]);
  if (name !== undefined && !name.includes("${{") && !/\s/.test(name) && name !== jobId) {
    entry.name = name;
  }
  return entry;
}

function isAppleRunner(label: string): boolean {
  return APPLE_RUNNER.test(label);
}

function calledWorkflow(ref: string): string | undefined {
  return /^\.\/\.github\/workflows\/([^/]+\.ya?ml)$/.exec(ref)?.[1];
}

function callOnly(file: string): boolean {
  const keys = Object.keys(events(workflow(file)));
  return keys.length === 1 && keys[0] === "workflow_call";
}

function triggerLabels(file: string): string[] {
  const on = events(workflow(file));
  return Object.keys(on)
    .filter((event) => event !== "workflow_call")
    .map((event) => formatTrigger(event, on[event]))
    .toSorted();
}

function formatTrigger(event: string, spec: unknown): string {
  if (event === "push") {
    const push = table(spec);
    const parts: string[] = [];
    const branches = asStrings(push["branches"]);
    const tags = asStrings(push["tags"]);
    if (branches.length > 0) parts.push(`branches ${branches.join(" ")}`);
    if (tags.length > 0) parts.push(`tags ${tags.join(" ")}`);
    return parts.length > 0 ? `push ${parts.join(" ")}` : "push";
  }
  if (event === "schedule") {
    const crons = list(spec)
      .map((item) => str(table(item)["cron"]))
      .filter((cron): cron is string => cron !== undefined);
    return crons.length > 0 ? `schedule ${crons.join(" ")}` : "schedule";
  }
  if (event === "workflow_run") {
    const watched = asStrings(table(spec)["workflows"]);
    return watched.length > 0 ? `workflow_run ${watched.join(" ")}` : "workflow_run";
  }
  if (event === "release") {
    const types = asStrings(table(spec)["types"]);
    return types.length > 0 ? `release ${types.join(" ")}` : "release";
  }
  return event;
}

function events(document: Table): Table {
  const on = document["on"];
  if (typeof on === "string") return { [on]: {} };
  if (Array.isArray(on)) return Object.fromEntries(on.map((event) => [String(event), {}]));
  return table(on);
}

function asStrings(value: unknown): string[] {
  return typeof value === "string" ? [value] : strings(value);
}

function releaseRun(name: string): boolean {
  // Dispatch-only publishers join the tag, release, and workflow_run runs.
  const base = name.replace(/\.ya?ml$/, "");
  const named =
    base === "release" ||
    base === "next" ||
    base === "rune-client" ||
    base === "lts" ||
    base === "agent-integration-release" ||
    base.startsWith("ffi-") ||
    base.includes("auto-release");
  if (named) return true;
  const on = events(workflow(name));
  if ("workflow_run" in on || "release" in on) return true;
  return asStrings(table(on["push"])["tags"]).length > 0;
}

function cancelIsOff(value: unknown): boolean {
  return value === false || value === undefined;
}

function shown(value: unknown): string {
  if (value === undefined) return "absent";
  return typeof value === "string" ? value : JSON.stringify(value);
}

function cancelsOnPullRequest(value: unknown): boolean {
  if (value === true) return true;
  if (typeof value !== "string") return false;
  const expr = value.replace(/\s+/g, "");
  return (
    expr === "${{github.event_name!='push'}}" ||
    expr === '${{github.event_name!="push"}}' ||
    expr === "${{github.event_name=='pull_request'}}" ||
    expr === '${{github.event_name=="pull_request"}}'
  );
}
