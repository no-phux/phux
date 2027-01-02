// Execute the press's real shell with local gh/bun fixtures. No GitHub writes.
import { expect, test } from "bun:test";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { job, run, steps, uses, withInput, workflow, workflowText } from "../policy/workflows.ts";

const HEAD = "3bbef2bd820c1c16118c96d0d2e6fa2c216149c6";
const OTHER = "e2f9f3d69e3dd5a45105761c55b23de160dfbef8";
const READY = {
  number: 42,
  isDraft: false,
  headRefOid: HEAD,
  labels: [{ name: "autorelease: pending" }],
};
const CURRENT = { state: "OPEN", isDraft: false, headRefOid: HEAD };
const PRESS = steps(job(workflow("phux-auto-release.yml"), "press")).find((step) =>
  run(step).includes("pr-ready-ci"),
);
if (PRESS === undefined) throw new Error("missing release press");
const SCRIPT = run(PRESS);

interface Fixture {
  pr?: typeof READY | null;
  current?: typeof CURRENT;
  guard?: number;
  armed?: boolean;
  last?: string;
  releaseEpoch?: number;
  fails?: "list" | "view" | "compare";
  moved?: string;
  armedAt?: string;
  mainRuns?: { conclusion: string; url: string }[];
  /** The newest releases, and the push runs of the first one's commit. */
  releases?: { tagName: string; isDraft: boolean; createdAt: string }[];
  ownRuns?: { workflowName: string; status: string; conclusion: string }[];
}

// Functions of the press's own shell, as programs would take longer to start than the rest of
// the test takes. Each writes down its call: 0x1f after each word, 0x1e after the last one.
const MOCK = String.raw`
traced() { printf '%s\037' "$@" >>"$TRACE"; printf '\036' >>"$TRACE"; }
says() { [ "$FAILS" != "$1" ] && printf '%s\n' "$2"; }
gh() {
  traced gh "$@"
  case "$1 $2" in
    "pr list") says list "$PR_LIST" ;;
    "pr view") says view "$PR_VIEW" ;;
    "pr ready" | "pr merge") ;;
    "run list" | "release list")
      answer="$MAIN_RUNS"
      case "$*" in
        *--exclude-drafts*) printf '%s\n' "$LAST_RELEASE"; return ;;
        "release list"*) answer="$RELEASES" ;;
        *--commit*) answer="$OWN_RUNS" ;;
      esac
      while [ "$1" != --jq ]; do shift; done
      jq -r "$2" <<<"$answer" ;;
    "api "*/timeline) printf '%s\n' "$ARMED_AT" ;;
    "api "*) says compare "$MOVED" ;;
    *) echo "unexpected gh command $*" >&2; return 1 ;;
  esac
}
bun() { traced bun "$@"; return "$GUARD"; }
date() { traced date "$@"; if [ "$1" = +%s ]; then echo 20000; else echo "$RELEASE_EPOCH"; fi; }
`;

function pullRequests({ armed, pr = READY }: Fixture): string {
  if (armed !== undefined) return String(armed);
  return pr === null ? "" : JSON.stringify(pr);
}

function execute(
  fixture: Fixture,
  environment: Record<string, string> = {},
  script = SCRIPT,
): { calls: string[][]; stdout: string; output: string; code: number } {
  const dir = mkdtempSync(join(tmpdir(), "release-press-"));
  try {
    const trace = join(dir, "trace");
    const output = join(dir, "output");
    writeFileSync(trace, "");
    writeFileSync(output, "");
    const result = Bun.spawnSync(["bash", "-c", MOCK + script], {
      env: {
        ...process.env,
        GH_TOKEN: "fixture",
        GH_REPO: "no-phux/phux",
        EVENT: "workflow_dispatch",
        RUN_EVENT: "",
        RUN_CONCLUSION: "",
        RUN_BRANCH: "",
        CADENCE_SECONDS: "7200",
        STALE_SECONDS: "10800",
        GITHUB_OUTPUT: output,
        PR_LIST: pullRequests(fixture),
        PR_VIEW: JSON.stringify(
          fixture.current ?? { ...CURRENT, isDraft: fixture.pr?.isDraft ?? false },
        ),
        MAIN_RUNS: JSON.stringify(fixture.mainRuns ?? [{ conclusion: "success", url: "green" }]),
        LAST_RELEASE: fixture.last ?? "",
        RELEASES: JSON.stringify(fixture.releases ?? []),
        OWN_RUNS: JSON.stringify(fixture.ownRuns ?? []),
        ARMED_AT: fixture.armedAt ?? "",
        MOVED: fixture.moved ?? "",
        RELEASE_EPOCH: String(fixture.releaseEpoch ?? ""),
        GUARD: String(fixture.guard ?? 0),
        FAILS: fixture.fails ?? "",
        TRACE: trace,
        ...environment,
      },
    });
    if (result.stderr.length > 0) throw new Error(result.stderr.toString());
    return {
      calls: readFileSync(trace, "utf8")
        .split("\x1e")
        .slice(0, -1)
        .map((call) => call.split("\x1f").slice(0, -1)),
      stdout: result.stdout.toString(),
      output: readFileSync(output, "utf8"),
      code: result.exitCode ?? -1,
    };
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

function mutations(calls: string[][]): string[][] {
  return calls.filter(
    ([command, resource, verb]) =>
      command === "gh" && resource === "pr" && (verb === "ready" || verb === "merge"),
  );
}

test("a draft is armed once, never granted auto-merge in the arming run", () => {
  const result = execute({ pr: { ...READY, isDraft: true } });
  expect(result.code).toBe(0);
  expect(mutations(result.calls)).toEqual([["gh", "pr", "ready", "42"]]);
  expect(result.calls.slice(3)).toEqual([
    ["bun", "tools/main.ts", "stale-revert-check", "--base", "origin/main", "--head", HEAD],
    ["gh", "pr", "view", "42", "--json", "state,isDraft,headRefOid"],
    ["gh", "pr", "ready", "42"],
  ]);
  expect(result.stdout).toContain("waiting for genuine post-ready ci");
});

test("a draft that reverts its own base or changes during inspection stays unarmed", () => {
  const pr = { ...READY, isDraft: true };
  const stale = execute({ pr, guard: 1 });
  expect(stale.code).not.toBe(0);
  expect(mutations(stale.calls)).toEqual([]);
  const changed = execute({
    pr,
    current: { ...CURRENT, isDraft: true, headRefOid: OTHER },
  });
  expect(changed.code).toBe(0);
  expect(mutations(changed.calls)).toEqual([]);
});

test("a draft built before main's lockfile change waits for Release Please to rebuild it", () => {
  const draft = { pr: { ...READY, isDraft: true } };
  const stale = execute({ ...draft, moved: "clients/rune/Cargo.lock" });
  expect(stale.code).toBe(0);
  expect(mutations(stale.calls)).toEqual([]);
  expect(
    stale.calls.some((call) => call.includes(`repos/no-phux/phux/compare/${HEAD}...main`)),
  ).toBe(true);
  expect(stale.stdout).toContain("predates main's change to clients/rune/Cargo.lock");
  const unreadable = execute({ ...draft, fails: "compare" });
  expect(unreadable.code).not.toBe(0);
  expect(mutations(unreadable.calls)).toEqual([]);
});

const UNDO = [["gh", "pr", "ready", "42", "--undo"]];

test("an armed PR whose lockfile main has since changed returns to draft, never merged", () => {
  const stale = execute({ moved: "Cargo.lock" });
  expect(stale.code).toBe(0);
  expect(mutations(stale.calls)).toEqual(UNDO);
  expect(
    mutations(
      execute({
        moved: "Cargo.lock",
        current: { ...CURRENT, headRefOid: OTHER },
      }).calls,
    ),
  ).toEqual([]);
  expect(stale.calls.some(([command]) => command === "bun")).toBe(false);
  expect(stale.stdout).toContain("predates main's change to Cargo.lock; not merging");
  const unreadable = execute({ fails: "compare" });
  expect(unreadable.code).not.toBe(0);
  expect(mutations(unreadable.calls)).toEqual([]);
});

test("the label hold keeps a draft unarmed and takes an armed PR back", () => {
  const held = { ...READY, labels: [...READY.labels, { name: "hold" }] };
  const draft = execute({ pr: { ...held, isDraft: true } });
  expect(draft.code).toBe(0);
  expect(mutations(draft.calls)).toEqual([]);
  expect(draft.stdout).toContain("has the label hold; it stays a draft");
  const armed = execute({ pr: held });
  expect(armed.code).toBe(0);
  expect(mutations(armed.calls)).toEqual(UNDO);
});

test("guard pending, failed and unreadable outcomes leave the armed head alone", () => {
  for (const guard of [1, 2, 3]) {
    const result = execute({ guard });
    expect(result.code).toBe(0);
    expect(mutations(result.calls)).toEqual([]);
    expect(result.calls).toContainEqual(["bun", "tools/main.ts", "pr-ready-ci", "42", HEAD]);
    expect(result.stdout).toContain("guard did not authorize auto-merge");
  }
});

test("a refusal that outlives three hours returns the PR to draft and fails the run", () => {
  // The fixture clock reads 20000.
  const young = execute({
    guard: 1,
    armedAt: "armed",
    releaseEpoch: 20000 - 10800,
  });
  expect(young.code).toBe(0);
  expect(mutations(young.calls)).toEqual([]);
  const stale = execute({
    guard: 1,
    armedAt: "armed",
    releaseEpoch: 20000 - 10801,
  });
  expect(stale.code).toBe(1);
  expect(mutations(stale.calls)).toEqual(UNDO);
  expect(stale.stdout).toContain(
    "has been armed 3h and its checks or main's never passed; returned it to draft",
  );
});

test("a red main holds the release until its newest finished ci is green", () => {
  const ended = (conclusion: string) => ({ conclusion, url: `run-${conclusion}` });
  const green = ended("success");
  const draft = { ...READY, isDraft: true };
  for (const mainRuns of [[ended("failure"), green], [ended("timed_out"), green], []]) {
    for (const pr of [READY, draft]) {
      const held = execute({ pr, mainRuns });
      expect(held.code).toBe(0);
      expect(mutations(held.calls)).toEqual([]);
      expect(held.stdout).toContain("main's newest ci is not green");
    }
  }
  // Nothing was decided by a run that was cancelled.
  const mainRuns = [ended("cancelled"), green, ended("failure")];
  expect(mutations(execute({ pr: draft, mainRuns }).calls)).toEqual([["gh", "pr", "ready", "42"]]);
  // A PR held for long goes back to draft, to be rebuilt with the mend.
  const stale = execute({
    mainRuns: [ended("failure")],
    armedAt: "armed",
    releaseEpoch: 20000 - 10801,
  });
  expect(stale.code).toBe(1);
  expect(mutations(stale.calls)).toEqual(UNDO);
});

test("success is requeried before auto-merge and both commands bind the full head", () => {
  const result = execute({});
  expect(result.code).toBe(0);
  expect(result.calls.slice(3)).toEqual([
    ["bun", "tools/main.ts", "pr-ready-ci", "42", HEAD],
    ["gh", "pr", "view", "42", "--json", "state,isDraft,headRefOid"],
    ["gh", "pr", "merge", "42", "--auto", "--squash", "--match-head-commit", HEAD],
  ]);
  expect(mutations(result.calls)).toHaveLength(1);
});

test("a newer head, current draft, or closed PR invalidates even a successful guard", () => {
  for (const current of [
    { ...CURRENT, headRefOid: OTHER },
    { ...CURRENT, isDraft: true },
    { ...CURRENT, state: "CLOSED" },
    { ...CURRENT, state: "MERGED" },
  ]) {
    const result = execute({ current });
    expect(result.code).toBe(0);
    expect(mutations(result.calls)).toEqual([]);
    expect(result.stdout).toContain("changed after the guard");
  }
});

test("no pending PR is a no-op, but unreadable state fails closed", () => {
  const absent = execute({ pr: null });
  expect(absent.code).toBe(0);
  expect(mutations(absent.calls)).toEqual([]);
  for (const fixture of [{ fails: "list" }, { fails: "view" }] as const) {
    const result = execute(fixture);
    expect(result.code).not.toBe(0);
    expect(mutations(result.calls)).toEqual([]);
  }
});

test("a draft's own ci completion never arms it", () => {
  const result = execute(
    { pr: { ...READY, isDraft: true } },
    {
      EVENT: "workflow_run",
      RUN_EVENT: "pull_request",
      RUN_CONCLUSION: "success",
      RUN_BRANCH: "release-please--branches--main",
    },
  );
  expect(result.code).toBe(0);
  expect(mutations(result.calls)).toEqual([]);
});

test("only a green main push may arm on a completion wake-up", () => {
  const event = {
    EVENT: "workflow_run",
    RUN_EVENT: "push",
    RUN_CONCLUSION: "success",
    RUN_BRANCH: "main",
  };
  const draft = { pr: { ...READY, isDraft: true } };
  expect(mutations(execute(draft, event).calls)).toEqual([["gh", "pr", "ready", "42"]]);
  for (const change of [
    { RUN_EVENT: "workflow_dispatch" },
    { RUN_CONCLUSION: "failure" },
    { RUN_BRANCH: "topic" },
  ]) {
    expect(mutations(execute(draft, { ...event, ...change }).calls)).toEqual([]);
  }
});

test("the schedule respects cadence; dispatch bypasses it, not the CI guard", () => {
  const fixture = {
    pr: { ...READY, isDraft: true },
    last: "2026-11-22T00:00:00Z",
    releaseEpoch: 19000,
  };
  const waiting = execute(fixture, { EVENT: "schedule" });
  expect(waiting.code).toBe(0);
  expect(mutations(waiting.calls)).toEqual([]);
  expect(waiting.stdout).toContain("last stable release was 1000s ago");
  expect(
    mutations(execute({ ...fixture, releaseEpoch: 10000 }, { EVENT: "schedule" }).calls),
  ).toEqual([["gh", "pr", "ready", "42"]]);
  const dispatch = execute(fixture);
  expect(mutations(dispatch.calls)).toEqual([["gh", "pr", "ready", "42"]]);
  expect(dispatch.calls.some((args) => args[1] === "release")).toBe(false);
  expect(mutations(execute({ guard: 1 }).calls)).toEqual([]);
});

test("the timer arms nothing while the last release may still come out, dispatch does", () => {
  const old = new Date(Date.now() - 4 * 3_600_000).toISOString().replace(/\.\d+/, "");
  const now = new Date().toISOString().replace(/\.\d+/, "");
  const draft = { tagName: "v2.2.1", isDraft: true, createdAt: now };
  const plugin = { ...draft, tagName: "claude-plugin-v0.10.1" };
  const going = { workflowName: "blood", status: "in_progress", conclusion: "" };
  const green = { workflowName: "ci", status: "completed", conclusion: "success" };
  const red = { ...green, workflowName: "blood", conclusion: "failure" };
  const pr = { ...READY, isDraft: true };
  const arms = (fixture: Fixture, event = "schedule"): boolean =>
    mutations(execute({ pr, ...fixture }, { EVENT: event }).calls).length > 0;
  const waiting = execute(
    { pr, releases: [plugin, draft], ownRuns: [going, green] },
    { EVENT: "schedule" },
  );
  expect(mutations(waiting.calls)).toEqual([]);
  expect(waiting.stdout).toContain("v2.2.1 is not public yet; release PR #42 waits");
  // All green: it is being published.
  expect(arms({ releases: [draft], ownRuns: [green] })).toBe(false);
  expect(arms({ releases: [draft], ownRuns: [going, green] }, "workflow_dispatch")).toBe(true);
  // A red one never goes out, and the runs of other things say nothing of it.
  expect(arms({ releases: [draft], ownRuns: [green, red] })).toBe(true);
  expect(arms({ releases: [draft], ownRuns: [going, { ...red, workflowName: "port" }] })).toBe(
    false,
  );
  expect(arms({ releases: [{ ...draft, createdAt: old }], ownRuns: [going] })).toBe(true);
  expect(arms({ releases: [{ ...draft, isDraft: false }], ownRuns: [] })).toBe(true);
});

test("Release Please and the press take turns changing the same release PR", () => {
  const train = workflow("release.yml");
  const press = workflow("phux-auto-release.yml");
  // Each workflow runs once at a time, so at most one job waits for the other. Of the train no run that waits is
  // dropped: a run after blood would take the place of the one after ci, which rewrites the release PR.
  expect(train["concurrency"]).toEqual({ group: "release", queue: "max" });
  expect(press["concurrency"]).toEqual({ group: "phux-auto-release", "cancel-in-progress": false });
  expect(job(train, "release-please")["concurrency"]).toBe("phux-release-pr");
  expect(job(press, "press")["concurrency"]).toBe("phux-release-pr");
});

test("the integrations of a train wait until its phux is public", () => {
  const integrations = job(workflow("release.yml"), "integrations");
  expect(integrations["needs"]).toEqual(["plan", "cli"]);
  expect(integrations["if"]).toContain(
    "(needs.plan.outputs.phux_tag == '' || needs.cli.result == 'success')",
  );
});

test("Release Please freezes PR rewriting only, keeps tag creation and fails closed", () => {
  const release = job(workflow("release.yml"), "release-please");
  const armed = steps(release).find((step) => step["id"] === "armed");
  if (armed === undefined) throw new Error("missing armed check");
  const action = steps(release).find((step) => uses(step).startsWith("googleapis/release-please"));
  if (action === undefined) throw new Error("missing Release Please action");
  expect(steps(release).indexOf(armed)).toBeLessThan(steps(release).indexOf(action));
  expect(action["if"]).toBeUndefined();
  expect(withInput(action, "skip-github-pull-request")).toBe(
    "${{ steps.armed.outputs.armed == 'true' }}",
  );
  expect(withInput(action, "skip-github-release")).toBeUndefined();
  for (const value of [true, false]) {
    const result = execute({ armed: value }, {}, run(armed));
    expect(result.code).toBe(0);
    expect(result.output).toBe(`armed=${value}\n`);
  }
  expect(execute({ fails: "list" }, {}, run(armed)).code).not.toBe(0);
  expect(run(armed)).toContain("(.isCrossRepository | not) and (.isDraft | not)");
});

test("the train uses pinned Bun from a main checkout, without blind reruns", () => {
  const all = steps(job(workflow("phux-auto-release.yml"), "press"));
  const checkout = all.find((step) => uses(step).startsWith("actions/checkout@"));
  expect(checkout).toBeDefined();
  expect(withInput(checkout ?? {}, "ref")).toBe("main");
  expect(withInput(checkout ?? {}, "fetch-depth")).toBe(0);
  const setup = all.findIndex((step) => uses(step) === "./.github/actions/setup-bun");
  expect(setup).toBeGreaterThanOrEqual(0);
  expect(all.findIndex((step) => run(step).includes("pr-ready-ci"))).toBeGreaterThan(setup);
  expect(workflowText("phux-auto-release.yml")).not.toMatch(/gh run rerun|actions: write/);
  expect(SCRIPT).toContain("select(.isCrossRepository | not)");
});
