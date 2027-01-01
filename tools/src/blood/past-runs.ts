// What earlier runs of blood.yml came to, for its plan (lanes.ts): the last green commit, and the green jobs of the
// failed runs after it.
import { describe } from "../lib/command.ts";
import { ghLines } from "../lib/github.ts";
import { git } from "../lib/git.ts";
import { ROOT } from "../lib/repo.ts";
import { str, table } from "../lib/value.ts";
import { proofs, type Proof } from "./proof.ts";

/** How blood.yml names a run in which somebody chose the jobs. */
export const PARTIAL = "only ";

/** The commits that the workflow passed, newest first. RUNS are of one branch, as `gh run list` tells them. */
export function greens(runs: readonly unknown[]): string[] {
  const all = runs.map(table);
  const pushed = new Set(all.flatMap((run) => (run["event"] === "push" ? [run["headSha"]] : [])));
  return all.flatMap((run) => {
    const sha = str(run["headSha"]) ?? "";
    if (run["conclusion"] !== "success" || !/^[0-9a-f]{40}$/.test(sha)) return [];
    // It says nothing about the jobs that somebody left out.
    if (str(run["displayTitle"])?.startsWith(PARTIAL) === true) return [];
    // The clock may leave nearly all of a pushed commit to the run of its push, so only that one counts.
    return run["event"] === "push" || !pushed.has(sha) ? [sha] : [];
  });
}

export interface BranchRuns {
  readonly name: string;
  readonly runs: readonly unknown[];
}

/** The workflow's runs on this branch and on main, newest first. */
export function listed(branch: string): BranchRuns[] {
  return [...new Set([branch, "main"])].map((name) => {
    const query = ["run", "list", "--workflow", "blood.yml", "--branch", name, "--limit", "200"];
    const fields = ["--json", "conclusion,event,headSha,displayTitle,status", "--jq", ".[]"];
    return { name, runs: ghLines([...query, ...fields]) };
  });
}

/** The newest commit below HEAD that the workflow passed, looked for on this branch first, and the runs there. */
export function lastGreen(
  lists: readonly BranchRuns[],
): { on: string; base: string; runs: readonly unknown[] } | undefined {
  for (const { name, runs } of lists) {
    const base = greens(runs).find(isBelow);
    if (base !== undefined) return { on: name, base, runs };
  }
  return undefined;
}

export function isBelow(sha: string): boolean {
  try {
    git(["merge-base", "--is-ancestor", sha, "HEAD"], ROOT);
    return true;
  } catch {
    return false;
  }
}

function descends(base: string, sha: string): boolean {
  try {
    git(["merge-base", "--is-ancestor", base, sha], ROOT);
    return true;
  } catch {
    return false;
  }
}

export function treeOf(sha: string): string {
  return git(["rev-parse", `${sha}^{tree}`], ROOT).trim();
}

/**
 * A failed run whose commit is below HEAD, after the last green commit, and which is not a run for
 * chosen jobs. Its green jobs may stand for lanes that the commits after it cannot break.
 */
export function failedRun(
  run: unknown,
  base: string | undefined,
  below: (sha: string) => boolean,
  after: (base: string, sha: string) => boolean,
): string | undefined {
  if (base === undefined || !/^[0-9a-f]{40}$/.test(base)) return undefined;
  const each = table(run);
  const sha = str(each["headSha"]) ?? "";
  if (each["conclusion"] !== "failure" || each["status"] !== "completed") return undefined;
  if (str(each["displayTitle"])?.startsWith(PARTIAL) === true) return undefined;
  if (each["event"] !== "push" && each["event"] !== "workflow_dispatch") return undefined;
  if (!/^[0-9a-f]{40}$/.test(sha) || !below(sha) || sha === base) return undefined;
  if (!after(base, sha)) return undefined;
  return sha;
}

const LOOKED_BACK = 20;

export interface FailedLookup {
  readonly below?: (sha: string) => boolean;
  readonly after?: (base: string, sha: string) => boolean;
  readonly treeOf?: (sha: string) => string;
  readonly proofs?: (sha: string) => Proof[];
}

/**
 * Proofs of the failed runs after BASE whose commits are below HEAD. A proof counts only when its
 * own run's commit is in that same line of ancestry, so its changes to HEAD are known.
 */
export function failedProofs(
  lists: readonly BranchRuns[],
  base: string | undefined,
  headTree: string,
  lookup: FailedLookup = {},
): Proof[] {
  if (base === undefined || !/^[0-9a-f]{40}$/.test(base) || !/^[0-9a-f]{40}$/.test(headTree)) {
    return [];
  }
  const below = lookup.below ?? isBelow;
  const after = lookup.after ?? descends;
  const tree = lookup.treeOf ?? treeOf;
  const read = lookup.proofs ?? ((sha: string) => proofs(sha, { includeFailed: true }));
  const found: Proof[] = [];
  const seenRuns = new Set<string>();
  const seenProofs = new Set<string>();
  const trees = new Set([headTree]);
  let looked = 0;
  for (const { runs } of lists) {
    for (const each of runs) {
      const sha = failedRun(each, base, below, after);
      if (sha === undefined || seenRuns.has(sha)) continue;
      seenRuns.add(sha);
      let files: string;
      try {
        files = tree(sha);
      } catch {
        continue;
      }
      if (trees.has(files)) continue;
      trees.add(files);
      if (looked >= LOOKED_BACK) {
        console.error(`failed runs before ${sha} are not looked at, so their jobs run again`);
        return found;
      }
      looked++;
      let proofList: Proof[];
      try {
        proofList = read(sha);
      } catch (error) {
        console.error(`failed run ${sha}: cannot read its proof: ${describe(error)}`);
        continue;
      }
      for (const proof of proofList) {
        // An `only` run says nothing of the jobs that it left out.
        if (proof.partial === true) continue;
        if (!/^[0-9a-f]{40}$/.test(proof.sha)) continue;
        if (proof.sha !== base && !after(base, proof.sha)) continue;
        if (!below(proof.sha)) continue;
        let provedTree: string;
        try {
          provedTree = tree(proof.sha);
        } catch {
          continue;
        }
        if (provedTree !== files) continue;
        const key = `${proof.run}:${proof.sha}`;
        if (seenProofs.has(key)) continue;
        seenProofs.add(key);
        found.push(proof);
      }
    }
  }
  return found;
}
