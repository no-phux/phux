// macOS runner budget and the cancel-in-progress guards for release runs.
// Split from workflows.test.ts so that file stays under the token ratchet.
import { expect, test } from "bun:test";
import { list, str, table, type Table } from "../lib/value.ts";
import {
  asStrings,
  events,
  jobs,
  needs,
  uses,
  workflow,
  workflowNames,
} from "../policy/workflows.ts";
import { turn } from "../blood/lanes.ts";
import { appleLegs, budgetRows, type AppleLeg } from "./runner-labels.ts";

// One line per way a macos-* or xcode-* leg enters the five-slot pool.
// workflow_call does not start a run, so reusable workflows count through each caller.
const MACOS_BUDGET = [
  "blood.yml cli-mac → build-cli.yml mac on xcode-27 | push branches main, workflow_dispatch",
  // After the one above, when it has given its Mac back.
  "blood.yml cli-mac → build-cli.yml mac-upgrade on xcode-27 | push branches main, workflow_dispatch",
  // Only when something in the desktop app has changed since the last one.
  "blood.yml desk → desk-build.yml mac on macos-26 | push branches main, workflow_dispatch",
  // Its two halves, when both builds have given their Macs back.
  "blood.yml desk-proof → desk-proof.yml mac on macos-26 | push branches main, workflow_dispatch",
  "blood.yml desk-proof → desk-proof.yml mac on macos-26 | push branches main, workflow_dispatch",
  // Instead of the two above, for a change of the app alone.
  "blood.yml desk-quick → desk-proof.yml mac on macos-26 | push branches main, workflow_dispatch",
  "blood.yml desk-quick → desk-proof.yml mac on macos-26 | push branches main, workflow_dispatch",
  // Only when Blood's newest commit has passed and is another than the pinned one.
  "blood.yml tip → blood-tip.yml compilers on xcode-27 | push branches main, workflow_dispatch",
  "claude-talk-release.yml build macos-arm64 on macos-26 | push tags claude-talk-v*",
  // Only for a new Blood.
  "desk-ui-proof.yml mac on macos-26 | push branches main, workflow_dispatch",
  "install-smoke.yml install on macos-26 | pull_request, schedule 29 4 * * *, workflow_dispatch",
  "nix-package.yml build on macos-26 | pull_request, push branches main, schedule 0 */6 * * *, workflow_dispatch",
  // The second schedule builds only when GitHub dropped the first: still one build in four hours.
  "next.yml cli → build-cli.yml mac on xcode-27 | schedule 17 */4 * * * 57 */4 * * *, workflow_dispatch",
  // Skipped for a numbered release.
  "next.yml cli → build-cli.yml mac-upgrade on xcode-27 | schedule 17 */4 * * * 57 */4 * * *, workflow_dispatch",
  // Only when something in the desktop app has changed since the last one.
  "next.yml desk → desk-build.yml mac on macos-26 | schedule 17 */4 * * * 57 */4 * * *, workflow_dispatch",
  "next.yml desk-proof → desk-proof.yml mac on macos-26 | schedule 17 */4 * * * 57 */4 * * *, workflow_dispatch",
  "next.yml desk-proof → desk-proof.yml mac on macos-26 | schedule 17 */4 * * * 57 */4 * * *, workflow_dispatch",
  // By hand, one at a time.
  "phone-proof.yml app on macos-26 | workflow_dispatch",
  "phone-proof.yml library on macos-26 | workflow_dispatch",
  "release.yml cli-build → build-cli.yml mac-upgrade on xcode-27 | schedule 5 15 * * *, workflow_dispatch, workflow_run ci blood rune-macos release-build",
  "release.yml cli-build → build-cli.yml mac on xcode-27 | schedule 5 15 * * *, workflow_dispatch, workflow_run ci blood rune-macos release-build",
  "release.yml desk-build → desk-build.yml mac on macos-26 | schedule 5 15 * * *, workflow_dispatch, workflow_run ci blood rune-macos release-build",
  "release.yml desk-install → release-install.yml install aarch64-apple-darwin on macos-26 | schedule 5 15 * * *, workflow_dispatch, workflow_run ci blood rune-macos release-build",
  // For a release commit alone, and then release.yml's four above do not run.
  "release-build.yml cli-build → build-cli.yml mac on xcode-27 | push branches main",
  "release-build.yml cli-build → build-cli.yml mac-upgrade on xcode-27 | push branches main",
  "release-build.yml desk-build → desk-build.yml mac on macos-26 | push branches main",
  "release-build.yml install → release-install.yml install aarch64-apple-darwin on macos-26 | push branches main",
  // Only when the way of a release itself has changed.
  "release-rehearsal.yml cli-build → build-cli.yml mac on xcode-27 | push branches main, workflow_dispatch",
  "release-rehearsal.yml cli-build → build-cli.yml mac-upgrade on xcode-27 | push branches main, workflow_dispatch",
  "release-rehearsal.yml desk-build → desk-build.yml mac on macos-26 | push branches main, workflow_dispatch",
  "release-rehearsal.yml install → release-install.yml install aarch64-apple-darwin on macos-26 | push branches main, workflow_dispatch",
  "rune-macos.yml build → rune-build.yml ios-native (ios-native-simulator) on macos-26 | push branches main, workflow_dispatch",
  // Beside the one above, and as a rule done before the two journeys start.
  "rune-macos.yml build → rune-build.yml ios-device on macos-26 | push branches main, workflow_dispatch",
  // One Mac for each transport, when the simulator's build has given its own back.
  "rune-macos.yml build → rune-build.yml ios-qualify on macos-26 | push branches main, workflow_dispatch",
  "rune-macos.yml build → rune-build.yml ios-qualify on macos-26 | push branches main, workflow_dispatch",
];

test("macOS jobs stay on the budget", () => {
  // The five-slot macos-26/xcode-27 pool saturated on 13 Nov 2026.
  const found = macJobs().map(budgetLine).toSorted();
  const extra = found.filter((line) => !MACOS_BUDGET.includes(line));
  expect(extra.map((line) => `add a budget entry for ${line}`)).toEqual([]);
  expect(found).toEqual([...MACOS_BUDGET].toSorted());
});

test("side branches share two of the five Macs, and main waits behind none of them", () => {
  // These run on main or a tag alone. Whoever starts build-cli.yml on a branch holds it to it.
  const own = new Set(["release.yml", "next.yml", "blood-tip.yml", "claude-talk-release.yml"]);
  const groups = (lane: Table) => {
    const limit = table(lane["concurrency"]);
    const group = str(limit["group"]) ?? "";
    const takesTurns = /(outputs|inputs)\.turn/.test(group);
    // With one place, a third run that waits cancels the second. That is for main's ordinary commits alone.
    const queue = takesTurns
      ? "${{ github.ref == 'refs/heads/main' && 'single' || 'max' }}"
      : "max";
    expect(limit["queue"]).toBe(queue);
    expect(group).toMatch(
      /^\$\{\{ \(?github\.ref == 'refs\/heads\/main' .*(github\.run_id|outputs\.turn)/,
    );
    // Which of the two it is depends on the commit, so that neither is full while the other is empty.
    expect(group).toContain("github.sha < '8'");
    const places = group.match(/mac-side-\d/g) ?? [];
    expect(places.toSorted()).toEqual(["mac-side-1", "mac-side-2"]);
    return places;
  };
  const shared = new Set([
    ...groups(jobs(workflow("blood.yml"))["cli-mac"] ?? {}),
    ...groups(jobs(workflow("release-rehearsal.yml"))["cli-build"] ?? {}),
  ]);
  for (const file of workflowNames().filter((name) => !own.has(name) && name !== "build-cli.yml")) {
    for (const [id, lane] of Object.entries(jobs(workflow(file)))) {
      if (calledWorkflow(uses(lane)) !== undefined || appleLegs(id, lane).length === 0) continue;
      const found = groups(lane);
      expect(found).not.toEqual([]);
      for (const group of found) shared.add(group);
    }
  }
  expect([...shared].toSorted()).toEqual(["mac-side-1", "mac-side-2"]);
});

test("a side branch's two Mac jobs that start together take both places", () => {
  const first = (file: string, id: string) =>
    /mac-side-\d/.exec(
      str(table(table(jobs(workflow(file))[id])["concurrency"])["group"]) ?? "",
    )?.[0];
  expect(first("blood.yml", "cli-mac")).not.toBe(first("desk-build.yml", "mac"));
  expect(first("release-rehearsal.yml", "cli-build")).not.toBe(first("desk-build.yml", "mac"));
  expect(first("rune-build.yml", "ios-native")).not.toBe(first("rune-build.yml", "ios-device"));
});

test("main's older commits give way on the Macs, and a release never does", () => {
  expect(turn("main", "push", "fix(server): a thing")).toBe("main");
  for (const own of [
    turn("main", "push", "chore: release main (#4412)"),
    turn("main", "workflow_dispatch", "fix(server): a thing"),
    turn("fix/a-thing", "workflow_dispatch", "fix(server): a thing"),
  ]) {
    expect(own).not.toBe("main");
  }
  // What is being built is finished.
  const limits = [
    jobs(workflow("blood.yml"))["cli-mac"],
    jobs(workflow("desk-build.yml"))["mac"],
    jobs(workflow("desk-proof.yml"))["mac"],
  ].map((lane) => table(table(lane)["concurrency"]));
  for (const limit of limits) expect(limit["cancel-in-progress"]).toBeUndefined();
  for (const id of ["desk", "desk-proof"]) {
    const given = table(table(jobs(workflow("blood.yml"))[id])["with"])["turn"];
    expect(given).toBe("${{ needs.plan.outputs.turn }}");
  }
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

test("Apple runner labels match case-insensitively across shards", () => {
  const strategy = { matrix: { runner: ["Xcode-27", "Ubuntu-24.04"], shard: [1, 2] } };
  const legs = (label: string) =>
    appleLegs("build", { "runs-on": ["self-hosted", label], strategy }).map((leg) => leg.runsOn);
  expect(legs("macOS-26")).toEqual(["macOS-26", "macOS-26", "macOS-26", "macOS-26"]);
  expect(legs("${{ matrix.runner }}")).toEqual(["Xcode-27", "Xcode-27"]);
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

test("object matrix axes count only the selected runner across shards", () => {
  const target = [
    { os: "macos-26", build: "ubuntu-24.04" },
    { os: "ubuntu-24.04", build: "xcode-27" },
  ];
  const strategy = { matrix: { target, shard: [1, 2] } };
  const legs = (runner: string) =>
    appleLegs("test", { "runs-on": runner, strategy }).map((leg) => leg.runsOn);
  expect(legs("${{ matrix.target.os }}")).toEqual(["macos-26", "macos-26"]);
  expect(legs("${{ matrix['target'].build }}")).toEqual(["xcode-27", "xcode-27"]);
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

test("each caller shard schedules the reusable workflow's Apple legs", () => {
  const strategy = { matrix: { shard: [1, 2, 3], exclude: [{ shard: 2 }] } };
  const legs = calledApple("build-cli.yml", { strategy });
  // The build and the upgrade after it, for each of the caller's two shards.
  expect(legs.map((leg) => leg.runsOn)).toEqual(["xcode-27", "xcode-27", "xcode-27", "xcode-27"]);
  expect(calledApple("rune-build.yml", { strategy, with: { hosts: "linux" } })).toEqual([]);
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

test("a run of rune-build starts on two of the five Mac runners, and no job of it is advisory", () => {
  const build = workflow("rune-build.yml");
  const mac = Object.entries(jobs(build)).filter(([id, lane]) => appleLegs(id, lane).length > 0);
  expect(mac.map(([id, lane]) => [id, needs(lane)])).toEqual([
    ["ios-native", []],
    ["ios-device", []],
    ["ios-qualify", ["ios-native"]],
  ]);
  for (const [, lane] of mac) expect(lane["continue-on-error"]).toBeUndefined();
});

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
        for (const leg of calledApple(called, lane)) {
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
  if (gate.includes("github.event_name != 'pull_request'")) {
    return triggers.filter((label) => label !== "pull_request");
  }
  return triggers;
}

function calledApple(
  file: string,
  caller: Table,
  ancestors = new Set<string>(),
  parentIos = true,
): Array<AppleLeg & { definedIn: string }> {
  // linux calls of build-cli.yml and rune-build.yml do not take an Apple runner.
  if (calledHosts(caller) === "linux" || ancestors.has(file)) return [];
  const seen = new Set(ancestors).add(file);
  const ios = parentIos && calledIos(caller);
  const legs: Array<AppleLeg & { definedIn: string }> = [];
  for (const [id, lane] of Object.entries(jobs(workflow(file)))) {
    if (!ios && (str(lane["if"]) ?? "").includes("inputs.ios")) continue;
    const called = calledWorkflow(uses(lane));
    if (called !== undefined) {
      legs.push(...calledApple(called, lane, seen, ios));
      continue;
    }
    for (const leg of appleLegs(id, lane)) legs.push({ ...leg, definedIn: file });
  }
  if (legs.length === 0) return [];
  return budgetRows(table(caller["strategy"])["matrix"]).flatMap(() => legs);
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
