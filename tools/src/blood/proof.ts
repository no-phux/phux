// What has passed already on the same files, so that blood.yml does not do it again. A run says it with an
// artifact named after the tree: the results of its jobs, and the sums of the engines that it built.
import { createHash } from "node:crypto";
import {
  existsSync,
  lstatSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { writeOutputs } from "../lib/actions.ts";
import { describe } from "../lib/command.ts";
import { git } from "../lib/git.ts";
import { api, type Api } from "../lib/github.ts";
import { capture } from "../lib/process.ts";
import { ROOT } from "../lib/repo.ts";
import { isTable, list, str, table, type Table } from "../lib/value.ts";
import type { Lanes } from "./lanes.ts";
import { PARTIAL } from "./past-runs.ts";

export const WORKFLOW = ".github/workflows/blood.yml";
/** The jobs of blood.yml that a lane consists of. */
const JOBS = {
  pool: ["tests"],
  pool_x86: ["tests-x86"],
  client: ["client", "terminal"],
  judge: ["judge"],
  desktop: ["app-tests", "desktop"],
  windows: ["windows"],
  rune: ["rune"],
  rest: ["rest"],
  counts: ["counts"],
} as const;
type Name = keyof typeof JOBS;
const NAMES = Object.keys(JOBS) as Name[];

export interface Proof {
  readonly run: string;
  /** The commit whose files the proof's run tried. */
  readonly sha: string;
  /** GitHub's `needs`: the result of each job, and the outputs of `plan`. */
  readonly needs: unknown;
  /** Of each engine, by target; empty unless a run passed as a whole. */
  readonly engines: unknown;
  /** Whether somebody chose the run's jobs, so it says nothing of the jobs it left out. */
  readonly partial?: boolean;
}

/** No lane has to run again. */
export const NOTHING: Lanes = Object.freeze({
  pool: false,
  pool_x86: false,
  client: false,
  judge: false,
  desktop: false,
  windows: false,
  rune: false,
  rest: "",
  counts: false,
  engine: false,
  e2e: false,
  unit_mode: "skip",
  unit_targets: "",
});

const repository = (): string => `repos/${process.env["GITHUB_REPOSITORY"] ?? "no-phux/phux"}`;
const treeOf = (sha: string): string => git(["rev-parse", `${sha}^{tree}`], ROOT).trim();
const partial = (run: Table): boolean => str(run["display_title"])?.startsWith(PARTIAL) === true;

function sameTree(run: unknown, tree: string, verdicts: readonly string[]): boolean {
  const each = table(run);
  const { path, event, conclusion, status, head_repository: head, repository: own } = each;
  const id = table(own)["id"];
  return (
    str(path)?.split("@")[0] === WORKFLOW &&
    (event === "push" || event === "workflow_dispatch") &&
    status === "completed" &&
    verdicts.includes(str(conclusion) ?? "") &&
    table(each["head_commit"])["tree_id"] === tree &&
    typeof id === "number" &&
    Number.isSafeInteger(id) &&
    id > 0 &&
    table(head)["id"] === id
  );
}

/** Whether a run is this workflow's, on TREE and a branch of this repository, and passed as a whole. */
export function counts(run: unknown, tree: string): boolean {
  return sameTree(run, tree, ["success"]);
}

/** Whether a run is this workflow's on TREE and a branch of this repository, green or red. A run for
 * chosen jobs may prove its green jobs when green, but a failed one may have failed because it left
 * out the job that would have caught the fault. */
export function proved(run: unknown, tree: string): boolean {
  const each = table(run);
  if (
    each["conclusion"] === "failure" &&
    (typeof each["display_title"] !== "string" || partial(each))
  ) {
    return false;
  }
  return sameTree(run, tree, ["success", "failure"]);
}

function needsAgain(since: Lanes, name: Name): boolean {
  return name === "rest" ? since.rest !== "" : since[name];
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

/**
 * What is left of NEEDED when what the proofs show is taken away. A proof from another commit counts
 * only for lanes that CHANGED since it did not need, and an empty CHANGED does not skip any lane.
 * With NEEDS_LINT, a pool proof also has to have passed the candidate's `lint`, and a failed or
 * skipped lint on an unbroken lane keeps the pool so that the candidate's lint runs again.
 */
export function without(
  needed: Lanes,
  proofs: readonly Proof[],
  changed: (proof: Proof) => Lanes = () => NOTHING,
  needsLint = false,
): Lanes {
  const stale = proofs.map((proof) => [proof, changed(proof)] as const);
  const lintBlocked =
    needsLint &&
    stale.some(
      ([proof, since]) =>
        !needsAgain(since, "pool") && table(table(proof.needs)["lint"])["result"] !== "success",
    );
  const done = NAMES.filter(
    (name) =>
      !(name === "pool" && lintBlocked) &&
      stale.some(([proof, since]) => !needsAgain(since, name) && has(proof, name, needed)),
  );
  const left: Lanes = {
    ...needed,
    ...Object.fromEntries(done.map((name) => [name, name === "rest" ? "" : false])),
  };
  return { ...left, e2e: left.e2e && (left.pool || left.pool_x86) };
}

/** What RUN built may be published. With chosen jobs it may have had any branch's compiler (blood-engine). */
export function enginesOf(run: unknown, engines: unknown): unknown {
  const each = table(run);
  return each["conclusion"] === "success" &&
    str(each["display_title"])?.startsWith(PARTIAL) === false
    ? engines
    : {};
}

export interface ProofLookup {
  /** Only candidates may reuse jobs from a failed run. */
  readonly includeFailed?: boolean;
  readonly api?: Api;
  readonly treeOf?: (sha: string) => string;
}

function strictNeeds(value: unknown): value is Table {
  if (!isTable(value)) return false;
  const plan = value["plan"];
  if (!isTable(plan) || plan["result"] !== "success" || !isTable(plan["outputs"])) {
    return false;
  }
  if (!Object.values(plan["outputs"]).every((output) => typeof output === "string")) {
    return false;
  }
  return Object.values(value).every(
    (entry) =>
      isTable(entry) &&
      typeof entry["result"] === "string" &&
      (entry["outputs"] === undefined || isTable(entry["outputs"])),
  );
}

/** What the proof artifact's bytes hold, or undefined when they are not exactly what `write` writes. */
function fromArtifact(bytes: Uint8Array, digest: string, into: string): Table | undefined {
  if (new Bun.CryptoHasher("sha256").update(bytes).digest("hex") !== digest) return undefined;
  const archive = `${into}.zip`;
  writeFileSync(archive, bytes);
  const names = capture(["unzip", "-Z1", archive]).split("\n").filter(Boolean);
  if (names.join("\n") !== "proof.json") return undefined;
  capture(["unzip", "-q", archive, "proof.json", "-d", into]);
  const file = join(into, "proof.json");
  if (!lstatSync(file).isFile()) return undefined;
  const said: unknown = JSON.parse(readFileSync(file, "utf8"));
  if (!isTable(said)) return undefined;
  if (Object.keys(said).toSorted().join(",") !== "engines,needs") return undefined;
  const { needs, engines } = said;
  if (!strictNeeds(needs) || !isTable(engines)) return undefined;
  if (
    !Object.entries(engines).every(
      ([target, value]) =>
        target !== "" && typeof value === "string" && /^[0-9a-f]{64}$/.test(value),
    )
  ) {
    return undefined;
  }
  return { needs, engines };
}

/**
 * Of the runs on the files of SHA, including the green jobs of a failed run. Without an answer, or
 * for an artifact whose identity is uncertain, nothing counts as proven.
 */
export function proofs(sha: string, lookup: ProofLookup = {}): Proof[] {
  const work = mkdtempSync(join(tmpdir(), "phux-proof."));
  try {
    const github = lookup.api ?? api;
    const tree = (lookup.treeOf ?? treeOf)(sha);
    const name = `proof-${tree}`;
    const found = table(github.json(`${repository()}/actions/artifacts?name=${name}&per_page=100`));
    return list(found["artifacts"]).flatMap((each) => {
      const artifact = table(each);
      const from = table(artifact["workflow_run"]);
      const run = String(from["id"]);
      const id = artifact["id"];
      const digest = /^sha256:([0-9a-f]{64})$/.exec(str(artifact["digest"]) ?? "")?.[1];
      if (
        artifact["expired"] !== false ||
        artifact["name"] !== name ||
        !/^\d+$/.test(run) ||
        typeof id !== "number" ||
        !Number.isSafeInteger(id) ||
        id <= 0 ||
        digest === undefined
      ) {
        return [];
      }
      const ran = table(github.json(`${repository()}/actions/runs/${run}`));
      const ranId = ran["id"];
      if (
        (typeof ranId !== "number" && typeof ranId !== "string") ||
        String(ranId) !== run ||
        ran["status"] !== "completed" ||
        !(lookup.includeFailed ? proved(ran, tree) : counts(ran, tree))
      ) {
        return [];
      }
      const commit = str(ran["head_sha"]) ?? "";
      if (!/^[0-9a-f]{40}$/.test(commit) || str(from["head_sha"]) !== commit) return [];
      if (
        !(Date.parse(str(artifact["created_at"]) ?? "") >= Date.parse(str(ran["created_at"]) ?? ""))
      )
        return [];
      const bytes = github.bytes(`${repository()}/actions/artifacts/${id}/zip`);
      const said = fromArtifact(bytes, digest, join(work, `${run}-${id}`));
      if (said === undefined) return [];
      return [
        {
          run,
          sha: commit,
          needs: said["needs"],
          engines: enginesOf(ran, said["engines"]),
          partial: partial(ran),
        },
      ];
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
  const query = `${WORKFLOW.split("/").at(-1) ?? ""}/runs?event=push&branch=main&head_sha=${sha}`;
  writeOutputs({ busy: underWay(api.json(`${repository()}/actions/workflows/${query}`)) });
  return 0;
}
