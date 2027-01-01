// What an earlier commit on main compiled of the same sources is taken, in the place of compiling it again: the tests in
// Rust, which all run again, and Blood's compiler. tools/src/blood/edge-build.ts takes the edge so.
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { writeOutputs } from "../lib/actions.ts";
import { describe, Failure } from "../lib/command.ts";
import { download } from "../lib/download.ts";
import { git } from "../lib/git.ts";
import { api, type Api } from "../lib/github.ts";
import { capture, captureBytes } from "../lib/process.ts";
import { ROOT } from "../lib/repo.ts";
import { list, str, table, type Table } from "../lib/value.ts";
import { engineName } from "../dev/blood.ts";
import { pick, refusal } from "./built.ts";
import { WORKFLOW } from "./proof.ts";
import { check } from "./test-archive.ts";

const ENGINE_BUILD = "tools/src/dev/blood.ts";

/**
 * What cargo does not see of the tests. All else counts, so that a new folder makes a build too many and never one too
 * few. One of them has a file of the phone app in it, and one of our actions compiles them.
 * The engine is of blood/ and tools/. It counts by its name, which is made of its sources, and by what builds it.
 */
export const APART_OF_TESTS =
  /^(?:\.beads|\.github(?!\/actions\/)|blood|packaging\/blood-desktop|tools)\//;

/** TREE is `git ls-tree -r` of a commit, and APART what does not count of it. */
export function keyOf(tree: string, others: readonly string[], apart: RegExp): string {
  const counts = tree.split("\n").filter((line) => !apart.test(line.split("\t")[1] ?? ""));
  return new Bun.CryptoHasher("sha256")
    .update(JSON.stringify([counts, others]))
    .digest("hex")
    .slice(0, 32);
}

/** FILE of tools/ and all of ours that it imports. */
export function withImports(file: string, seen = new Set<string>()): string[] {
  if (seen.has(file)) return [];
  seen.add(file);
  const read = new Bun.Transpiler({ loader: "ts" }).scanImports(readFileSync(join(ROOT, file)));
  for (const { path } of read) {
    if (path.startsWith(".")) withImports(join(dirname(file), path), seen);
  }
  return [...seen].toSorted();
}

function engine(): string[] {
  const made = withImports(ENGINE_BUILD).map((file) => git(["rev-parse", `HEAD:${file}`]));
  return [engineName(ROOT, undefined), ...made];
}

/** Their compilers are nix's, which flake.lock names. CPU is the runner's. */
function testArtifact(cpu: string): string {
  const key = keyOf(git(["ls-tree", "-r", "HEAD"]), [cpu, ...engine()], APART_OF_TESTS);
  return `same-tests-${cpu}-${key}`;
}

/**
 * The newest run, of a push or a candidate, that passed as a whole, whose commit is on main and that left NAME.
 * One that TRUSTED knows needs no more than to have left it. FILE is the artifact of that run to take, when NAME
 * only says what is in it. It has to be older than NAME: a job that ran again may have put another in its place.
 */
export function find(
  name: string,
  github: Api,
  landed: (sha: string) => string | undefined,
  trusted: (run: Table) => boolean = () => false,
  file = name,
): { run: string; zip: string; digest: string } | undefined {
  const repository = `repos/${process.env["GITHUB_REPOSITORY"] ?? "no-phux/phux"}/actions`;
  const query = `${repository}/artifacts?name=${name}&per_page=100`;
  for (const each of list(table(github.json(query))["artifacts"])) {
    const id = String(table(table(each)["workflow_run"])["id"]);
    const run = table(github.json(`${repository}/runs/${id}`));
    const why = trusted(run) ? undefined : doubt(run, landed);
    if (why !== undefined) {
      console.error(`run ${id}: ${why}`);
      continue;
    }
    const all = `${repository}/runs/${id}/artifacts?name=${file}&per_page=100`;
    const left =
      file === name ? [each] : list(table(github.json(all))["artifacts"]).filter(isBefore(each));
    const { id: zip, digest } = pick(left, file, run);
    return { run: id, zip: `${repository}/artifacts/${zip}/zip`, digest };
  }
  return undefined;
}

/** Whether an artifact was there when NOTE was written about it. */
function isBefore(note: unknown): (artifact: unknown) => boolean {
  const made = (each: unknown): number => Date.parse(str(table(each)["created_at"]) ?? "");
  return (artifact) => made(artifact) <= made(note);
}

function doubt(run: Table, landed: (sha: string) => string | undefined): string | undefined {
  const sha = str(run["head_sha"]) ?? "";
  const tree = landed(sha);
  return tree === undefined ? "its commit did not land" : refusal(run, sha, tree);
}

/** The tree of SHA if REF, as it is here, has that commit. */
function treeIn(ref: string, sha: string): string | undefined {
  if (!/^[0-9a-f]{40}$/.test(sha)) return undefined;
  try {
    git(["merge-base", "--is-ancestor", sha, ref], ROOT);
    return git(["rev-parse", `${sha}^{tree}`], ROOT).trim();
  } catch {
    return undefined;
  }
}

const onBranch = (branch: string, sha: string): string | undefined =>
  treeIn(`refs/remotes/origin/${branch}`, sha);

export const onMain = (sha: string): string | undefined => onBranch("main", sha);

/** Where a commit had passed before it got there, and its compiler made what was published. phux 2.0 was on BLOOD. */
const COMPILERS = ["main", "BLOOD"] as const;
const isOfCompilers = (branch: unknown): boolean => COMPILERS.some((each) => each === branch);

function onCompilers(sha: string): string | undefined {
  return COMPILERS.map((branch) => onBranch(branch, sha)).find((tree) => tree !== undefined);
}

/** Take the one file NAME out of an artifact. */
export function fetched(zip: string, digest: string, name: string, into: string): void {
  const bytes = captureBytes(["gh", "api", zip], { timeoutMs: 180_000 });
  if (new Bun.CryptoHasher("sha256").update(bytes).digest("hex") !== digest) {
    throw new Failure("the bytes are not those GitHub recorded");
  }
  const work = mkdtempSync(join(tmpdir(), "phux-same."));
  try {
    const archive = join(work, "phux.zip");
    writeFileSync(archive, bytes);
    capture(["unzip", "-q", archive, name, "-d", work]);
    mkdirSync(dirname(into), { recursive: true });
    copyFileSync(join(work, name), into);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

function fetchBranch(branch: string): void {
  const ref = `+refs/heads/${branch}:refs/remotes/origin/${branch}`;
  download(["git", "fetch", "-q", "--no-tags", "--depth=513", "origin", ref], { cwd: ROOT });
}

/** What is checked out in CI is one commit. */
function fetchHistory(): void {
  const head = git(["rev-parse", "HEAD"], ROOT).trim();
  download(["git", "fetch", "-q", "--no-tags", "--depth=513", "origin", head], { cwd: ROOT });
}

export const fetchMain = (): void => fetchBranch("main");

/** One that is gone has no commits that count. */
function fetchCompilers(): void {
  for (const branch of COMPILERS) {
    try {
      fetchBranch(branch);
    } catch (error) {
      console.error(describe(error));
    }
  }
}

/**
 * Whose compiler counts, but for a green run on main's or BLOOD's commits and a push that tried its own: this run's. A TRIAL, which nothing is published
 * from, takes that of any run of this repository, so that a new pin is compiled once and not in each trial.
 */
export function compilerFrom(own: string, isTrial: boolean): (run: Table) => boolean {
  return (run) => {
    const [head, here] = [run["head_repository"], run["repository"]].map(
      (each) => table(each)["id"],
    );
    if (here === undefined || head !== here) return false;
    return isTrial || String(run["id"]) === own;
  };
}

/** A commit that whoever builds HEAD has the code of anyway. */
const isKnown = (sha: string): boolean => (onMain(sha) ?? treeIn("HEAD", sha)) !== undefined;

/**
 * Whether RUN is this repository's, of a commit on main or in the history of HEAD. Whoever can push a branch can leave
 * any program there under any name, and it may not get to people who never took that branch.
 */
export function isOfHistory(run: Table, known = isKnown): boolean {
  return compilerFrom("", true)(run) && known(str(run["head_sha"]) ?? "");
}

/** The jobs that built with the compilers of a push, and ran all of our Blood's own tests. */
export const TRIED_COMPILER = [
  "engine aarch64-unknown-linux-gnu",
  "engine x86_64-unknown-linux-gnu",
  "desk / mac",
  "client / engine, terminal client and models, their own tests",
  "desktop / app, tests",
] as const;

/**
 * Whether RUN, of a push to main or BLOOD, tried its compiler: what is red elsewhere in it says nothing of that, as the
 * compiler is made of the pin alone. Never of a candidate, whose branch may have been anybody's.
 */
export function triedCompiler(
  run: Table,
  github: Api,
  landed: (sha: string) => string | undefined,
): boolean {
  const { id, path, event, head_branch: branch, head_sha: sha } = run;
  const [head, here] = [run["head_repository"], run["repository"]].map((each) => table(each)["id"]);
  if (here === undefined || head !== here || event !== "push") return false;
  if (!isOfCompilers(branch)) return false;
  if (str(path)?.split("@")[0] !== WORKFLOW || landed(str(sha) ?? "") === undefined) return false;
  const repository = process.env["GITHUB_REPOSITORY"] ?? "no-phux/phux";
  const said = github.json(`repos/${repository}/actions/runs/${String(id)}/jobs?per_page=100`);
  const jobs = list(table(said)["jobs"]).map(table);
  return TRIED_COMPILER.every((name) => {
    const own = jobs.filter((job) => job["name"] === name);
    return own.length === 1 && own[0]?.["conclusion"] === "success";
  });
}

/** Take the packed Blood compiler NAME, an artifact, to FILE. Output `run` is empty when it is to be compiled. */
export function takeCompiler(name: string, file: string, isTrial: boolean): number {
  let run = "";
  try {
    if (!isTrial) fetchCompilers();
    const known = compilerFrom(process.env["GITHUB_RUN_ID"] ?? "", isTrial);
    const trusted = (from: Table): boolean => known(from) || triedCompiler(from, api, onCompilers);
    const found = find(name, api, onCompilers, trusted);
    if (found !== undefined) {
      fetched(found.zip, found.digest, "toolchain.tar", file);
      run = found.run;
    }
  } catch (error) {
    rmSync(file, { force: true });
    console.error(describe(error));
  }
  console.error(run === "" ? "Blood is compiled here" : `the compiler is of run ${run}`);
  writeOutputs({ run });
  return 0;
}

/**
 * Take the archive of all tests, compiled for CPU from the same Rust, to FILE. Output `run` is empty when they are to
 * be compiled, as also when TARGETS or the end-to-end tests are not among them, and `name` is what to call a note
 * about them, for the next run. A TRIAL, which nothing is published from, takes those of any run of a commit before it or on main.
 */
export function takeTests(
  cpu: string,
  file: string,
  targets: string,
  e2e: boolean,
  isTrial: boolean,
): number {
  const name = testArtifact(cpu);
  let run = "";
  try {
    fetchMain();
    if (isTrial) fetchHistory();
    const trusted = isTrial ? isOfHistory : undefined;
    const found = find(name, api, onMain, trusted, `phux-tests-${cpu}`);
    if (found !== undefined) {
      fetched(found.zip, found.digest, "phux-tests.tar.zst", file);
      check(file, targets, e2e);
      run = found.run;
    }
  } catch (error) {
    rmSync(file, { force: true });
    console.error(describe(error));
  }
  console.error(
    run === ""
      ? "the tests are compiled here"
      : `the tests are of run ${run}, which had the same Rust`,
  );
  writeOutputs({ run, name });
  return 0;
}
