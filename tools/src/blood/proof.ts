// What has passed already on the same files, so that blood.yml does not do it again. A run says it with an
// artifact named after the tree: the results of its jobs, and the sums of the engines that it built.
import { createHash } from "node:crypto";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { writeOutputs } from "../lib/actions.ts";
import { describe } from "../lib/command.ts";
import { git } from "../lib/git.ts";
import { api, gh } from "../lib/github.ts";
import { ROOT } from "../lib/repo.ts";
import { list, str, table } from "../lib/value.ts";
import { PARTIAL, type Lanes } from "./lanes.ts";

const WORKFLOW = ".github/workflows/blood.yml";
/** The jobs of blood.yml that a lane consists of. */
const JOBS = {
  pool: ["tests"],
  pool_x86: ["tests-x86"],
  client: ["client", "terminal"],
  desktop: ["app-tests", "desktop"],
  windows: ["windows"],
  browser: ["browser"],
  rune: ["rune"],
  rest: ["rest"],
  counts: ["counts"],
} as const;
type Name = keyof typeof JOBS;
const NAMES = Object.keys(JOBS) as Name[];

export interface Proof {
  readonly run: string;
  /** GitHub's `needs`: the result of each job, and the outputs of `plan`. */
  readonly needs: unknown;
  /** Of each engine, by target. */
  readonly engines: unknown;
}

const repository = (): string => `repos/${process.env["GITHUB_REPOSITORY"] ?? "no-phux/phux"}`;
const treeOf = (sha: string): string => git(["rev-parse", `${sha}^{tree}`], ROOT).trim();

/** Whether a run is this workflow's, on TREE and a branch of this repository, and passed as a whole. */
export function counts(run: unknown, tree: string): boolean {
  const { path, event, conclusion, head_repository: head, repository: own } = table(run);
  return (
    str(path)?.split("@")[0] === WORKFLOW &&
    (event === "push" || event === "workflow_dispatch") &&
    conclusion === "success" &&
    table(table(run)["head_commit"])["tree_id"] === tree &&
    table(own)["id"] !== undefined &&
    table(head)["id"] === table(own)["id"]
  );
}

function has(proof: Proof, name: Name, needed: Lanes): boolean {
  const needs = table(proof.needs);
  // A skipped job has proven nothing.
  if (JOBS[name].some((id) => table(needs[id])["result"] !== "success")) return false;
  const ran = table(table(needs["plan"])["outputs"]);
  if (name === "rest") {
    const tried = (str(ran["rest"]) ?? "").split(" ");
    return needed.rest.split(" ").every((part) => tried.includes(part));
  }
  if (!name.startsWith("pool")) return true;
  if (needed.e2e && ran["e2e"] !== "true") return false;
  return (
    ran["unit_mode"] === "workspace" ||
    (ran["unit_mode"] === needed.unit_mode && ran["unit_targets"] === needed.unit_targets)
  );
}

/** What is left of NEEDED when what the proofs show is taken away. */
export function without(needed: Lanes, proofs: readonly Proof[]): Lanes {
  const done = NAMES.filter((name) => proofs.some((proof) => has(proof, name, needed)));
  const left: Lanes = {
    ...needed,
    ...Object.fromEntries(done.map((name) => [name, name === "rest" ? "" : false])),
  };
  return { ...left, e2e: left.e2e && (left.pool || left.pool_x86) };
}

/** What RUN built may be published. With chosen jobs it may have had any branch's compiler (blood-engine). */
export function enginesOf(run: unknown, engines: unknown): unknown {
  return str(table(run)["display_title"])?.startsWith(PARTIAL) === false ? engines : {};
}

/** Of the runs on the files of SHA. Without an answer there are none. */
export function proofs(sha: string): Proof[] {
  const work = mkdtempSync(join(tmpdir(), "phux-proof."));
  try {
    const tree = treeOf(sha);
    const name = `proof-${tree}`;
    const found = table(api.json(`${repository()}/actions/artifacts?name=${name}&per_page=20`));
    return list(found["artifacts"]).flatMap((each) => {
      const run = String(table(table(each)["workflow_run"])["id"]);
      if (table(each)["expired"] !== false || !/^\d+$/.test(run)) return [];
      const ran = api.json(`${repository()}/actions/runs/${run}`);
      if (!counts(ran, tree)) return [];
      gh(["run", "download", run, "-R", repository().slice(6), "-n", name, "-D", join(work, run)]);
      const said = table(JSON.parse(readFileSync(join(work, run, "proof.json"), "utf8")));
      return [{ run, needs: said["needs"], engines: enginesOf(ran, said["engines"]) }];
    });
  } catch (error) {
    console.error(`nothing counts as proven: ${describe(error)}`);
    return [];
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

/** One sum over the names and bytes of all files below DIRECTORY. */
export function sum(directory: string): string {
  const all = createHash("sha256");
  const files = readdirSync(directory, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => join(entry.parentPath, entry.name));
  for (const file of files.toSorted()) {
    const own = createHash("sha256").update(readFileSync(file)).digest("hex");
    all.update(`${own} ${file.slice(directory.length + 1)}\n`);
  }
  return all.digest("hex");
}

/** For the end of a run: NEEDS is what its jobs came to, ENGINES a folder with each engine by target. */
export function write(sha: string, needs: string, engines: string, file: string): number {
  const targets = existsSync(engines) ? readdirSync(engines) : [];
  const sums = Object.fromEntries(targets.map((name) => [name, sum(join(engines, name))]));
  writeFileSync(file, JSON.stringify({ needs: JSON.parse(needs) as unknown, engines: sums }));
  writeOutputs({ name: `proof-${treeOf(sha)}` });
  return 0;
}

/** Whether the push of SHA has a run that is not over: the clock leaves the commit to that one. */
export function underWay(answer: unknown): boolean {
  return list(table(answer)["workflow_runs"]).some((run) => table(run)["status"] !== "completed");
}

export function busy(sha: string): number {
  const query = `${WORKFLOW.split("/").at(-1) ?? ""}/runs?event=push&branch=BLOOD&head_sha=${sha}`;
  writeOutputs({ busy: underWay(api.json(`${repository()}/actions/workflows/${query}`)) });
  return 0;
}
