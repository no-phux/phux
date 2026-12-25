// What of a commit is proven already, so that blood.yml does not do it again.
import { writeOutputs } from "../lib/actions.ts";
import { describe } from "../lib/command.ts";
import { git } from "../lib/git.ts";
import { ghLines } from "../lib/github.ts";
import { ROOT } from "../lib/repo.ts";
import { str, table } from "../lib/value.ts";
import { PARTIAL } from "./lanes.ts";

export interface Proof {
  /** An earlier run that passed on the same files, whatever branch and commit it had. */
  readonly run: string;
  /** For a run that the clock started: the push of this commit has one that is not over. */
  readonly busy: boolean;
}

const RUNS = `.workflow_runs[] | select(.head_repository.id == .repository.id) |
  {id: (.id | tostring), status, conclusion, event, title: .display_title, sha: .head_sha, tree: .head_commit.tree_id}`;

/** `runs` are of blood.yml, newest first. OWN is the run that asks. */
export function proofOf(runs: readonly unknown[], sha: string, tree: string, own: string): Proof {
  const others = runs.map(table).filter((run) => run["id"] !== own);
  const passed = others.find(
    (run) =>
      run["conclusion"] === "success" &&
      run["tree"] === tree &&
      // Somebody chose the jobs of such a run.
      str(run["title"])?.startsWith(PARTIAL) !== true,
  );
  const busy = others.some(
    (run) => run["event"] === "push" && run["sha"] === sha && run["status"] !== "completed",
  );
  return { run: str(passed?.["id"]) ?? "", busy };
}

/** For blood.yml's `plan`. Without an answer nothing counts as proven. */
export function main(sha: string, isClock: boolean): number {
  let proof: Proof = { run: "", busy: false };
  try {
    const runs = ghLines([
      "api",
      `repos/${process.env["GITHUB_REPOSITORY"] ?? "no-phux/phux"}/actions/workflows/blood.yml/runs?per_page=100`,
      "--jq",
      RUNS,
    ]);
    const tree = git(["rev-parse", `${sha}^{tree}`], ROOT).trim();
    proof = proofOf(runs, sha, tree, process.env["GITHUB_RUN_ID"] ?? "");
  } catch (error) {
    console.error(`nothing counts as proven: ${describe(error)}`);
  }
  console.error(proof);
  writeOutputs({ proven: proof.run, busy: isClock && proof.busy });
  return 0;
}
