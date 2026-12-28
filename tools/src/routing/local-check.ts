// `check`: the ci.yml lanes that this checkout's changes need, run here through the same recipes.
import { Failure } from "../lib/command.ts";
import { git } from "../lib/git.ts";
import { inherit } from "../lib/process.ts";
import { ROOT } from "../lib/repo.ts";
import { Classifier } from "./classify.ts";
import { checkMerge } from "./merge-check.ts";
import { CI_ONLY, LANE_RECIPES, LANES, plan, type Plan } from "./plan.ts";

type Lane = (typeof LANES)[number];
type Env = Record<string, string | undefined>;

export interface CheckOptions {
  readonly base: string | undefined;
  readonly dryRun: boolean;
  readonly preflightOnly: boolean;
}

/** Files that differ between `base` and the working tree, untracked included. */
function workingChanges(base: string): string[] {
  const tracked = git(["diff", "--no-renames", "--name-only", base, "--"]);
  const untracked = git(["ls-files", "--others", "--exclude-standard"]);
  return [...new Set(`${tracked}\n${untracked}`.split("\n").filter(Boolean))];
}

/** The env `just test` and `just e2e` read for a plan's test scope. */
function testEnv(p: Plan): Record<string, string> {
  return {
    PHUX_UNIT_MODE: p.unitMode,
    PHUX_UNIT_TARGETS: p.unitTargets,
    PHUX_NEXTEST_FILTERSET: p.testFilterset,
  };
}

function preflight(base: string, only: boolean): void {
  const result = checkMerge(base);
  if (result.resolvedMerge) {
    if (only) {
      throw new Failure(
        "The current merge is resolved and staged. Run just check to validate it before committing, then rerun --preflight after the merge commit.",
      );
    }
    console.log("resolved merge in progress; validating the working tree before the merge commit");
    return;
  }
  console.log(`committed branch merges cleanly with ${base} (${result.target.slice(0, 12)})`);
}

function runLane(lane: Lane, env: Env): void {
  for (const recipe of LANE_RECIPES[lane]) {
    const args =
      lane === "e2e" && env["NEXTEST_PROFILE"] === undefined ? [...recipe, "local"] : recipe;
    console.log(`\n== ${lane}: just ${args.join(" ")}`);
    if (inherit(["just", ...args], { cwd: ROOT, env }) !== 0) {
      throw new Failure(`lane ${lane} failed at just ${args.join(" ")}`);
    }
  }
}

function report(base: string, p: Plan, lanes: readonly Lane[]): void {
  const skipped: string[] = lanes.filter((lane) => CI_ONLY.has(lane));
  if (p.lanes.has("rune")) skipped.push("rune iOS simulator (rune-macos.yml)");
  console.log(`changes since ${base.slice(0, 12)} need: ${lanes.join(", ")}`);
  if (skipped.length > 0) console.log(`CI only, not run here: ${skipped.join(", ")}`);
}

export function localCheck({ base, dryRun, preflightOnly }: CheckOptions): number {
  if (!dryRun) preflight(base ?? "origin/main", preflightOnly);
  if (preflightOnly) return 0;
  const from = base ?? git(["merge-base", "origin/main", "HEAD"]).trim();
  const paths = workingChanges(from);
  const p = plan(new Classifier().classify(paths), "pull_request", {
    scope: { kind: "diff", paths },
  });
  const lanes = LANES.filter((lane) => p.lanes.has(lane));
  report(from, p, lanes);
  if (dryRun) return 0;
  const local = lanes.filter((lane) => !CI_ONLY.has(lane));
  const env = { ...process.env, ...testEnv(p) };
  for (const lane of local) runLane(lane, env);
  console.log(`\nall ${local.length} local lanes passed`);
  return 0;
}
